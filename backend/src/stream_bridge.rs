//! Stream bridge: manages FFmpeg process for WebM→RTMP audio streaming.
//!
//! Recording is tee'd to a **second, independent** FFmpeg process that writes
//! crash-safe MPEG-TS segments (`-f segment`). A recorder crash then loses at
//! most one ~10s segment instead of the whole show; the segments are
//! joined into a single artifact at stop. The live RTMP stream is never
//! affected by a recording failure.

use crate::recording_finalizer::FINALIZE_GRACE;
use crate::recording_parts::run_list_name;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, Mutex};

/// Length of each recording segment, in seconds. A crash loses at most one.
const SEGMENT_SECONDS: u32 = 10;

/// Bounded queue between the stream write path and the recording writer task.
/// Decouples recording from the live stream: if the recorder/disk falls behind,
/// the queue fills and chunks are dropped (archive degrades, surfaced via
/// `recording_failed`) instead of blocking the live broadcast. ~1024 small
/// WebM/Opus fragments ≈ tens of seconds of slack.
const RECORDING_CHANNEL_CAP: usize = 1024;

/// Max time one audio chunk may wait on the live producer's stdin. The caller
/// holds the stream lock during the write, so a stalled ffmpeg must end the
/// stream instead of blocking status, stop and go-live forever.
const PRODUCER_WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// A live producer without audio for this long no longer feeds `/live`, so
/// its host may soundcheck again. The browser sends a chunk every 250 ms; a
/// dropped socket can stay open on the server for minutes (nginx: 300 s idle).
const LIVE_AUDIO_STALE: std::time::Duration = std::time::Duration::from_secs(2);

/// Max time the prerecorded ffmpeg waits for data from its input URL. A stalled
/// R2 download otherwise hangs ffmpeg for good, and the slot stays "on air".
/// Only a read with no data at all counts: a long show plays to its end.
/// Liquidsoap drops a silent source after 30 s too.
#[cfg(not(test))]
const PRERECORDED_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
#[cfg(test)]
const PRERECORDED_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Where the live producer ffmpeg pushes the encoded audio.
///
/// This selects only the **output** leg of the live-stream ffmpeg (encoder +
/// muxer + destination). The recording tee is a separate ffmpeg
/// ([`StreamState::start_recording`]) and is unaffected by the push target, so
/// switching `Rtmp` ↔ `Icecast` never disturbs the archive.
#[derive(Clone, Debug)]
pub enum PushTarget {
    /// RTMP/FLV ingest (NodeMediaServer). `destination` includes the stream key,
    /// e.g. `rtmp://stream.moafunk.de/live/stream-io`.
    Rtmp { destination: String },
    /// Icecast SOURCE / Liquidsoap harbor mount. The browser's Opus is pushed
    /// through *without re-encoding* (`-c:a copy` into Ogg): the harbor hop is
    /// localhost and Liquidsoap re-encodes to the public MP3 mount anyway, so
    /// transcoding here would only add a second lossy stage. The single lossy
    /// MP3 encode (the iOS-safe public codec) lives in `moafunk.liq`'s `enc`.
    /// `url` is the full source URL incl. credentials + mount, e.g.
    /// `icecast://source:pw@127.0.0.1:8005/live`.
    Icecast { url: String },
}

impl PushTarget {
    /// FFmpeg output args (encoder + muxer + destination) for this target. The
    /// caller prepends the input args (`-f webm -i pipe:0`, or `-re -i <url>`).
    ///
    /// `transcode_audio`: the Icecast/Ogg leg can only skip re-encoding
    /// (`-c:a copy`) when the source is *known* to already be Opus/Vorbis/FLAC
    /// — true for the live browser path (MediaRecorder always emits WebM/Opus),
    /// but not for a pre-recorded upload, which can be any codec the host
    /// uploaded (MP3, AAC, WAV, ...). Muxing an incompatible codec straight into
    /// Ogg fails outright, so pass `true` there to force a real encode. The RTMP
    /// leg always transcodes to AAC regardless, so this only affects Icecast.
    fn output_args(&self, transcode_audio: bool) -> Vec<String> {
        match self {
            PushTarget::Rtmp { destination } => vec![
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "192k".into(),
                "-ar".into(),
                "48000".into(),
                "-ac".into(),
                "2".into(),
                "-f".into(),
                "flv".into(),
                destination.clone(),
            ],
            PushTarget::Icecast { url } => {
                let mut args: Vec<String> = if transcode_audio {
                    // Source codec isn't guaranteed Opus/Vorbis/FLAC (pre-recorded
                    // upload) — re-encode to Opus so the Ogg mux is always valid.
                    vec![
                        "-c:a".into(),
                        "libopus".into(),
                        "-b:a".into(),
                        "128k".into(),
                    ]
                } else {
                    // No re-encode: copy the browser's Opus straight through and
                    // rewrap it into Ogg for the Icecast SOURCE (harbor) protocol.
                    // Liquidsoap owns the single lossy MP3 encode downstream, so
                    // the internal leg stays lossless — one fewer transcode than
                    // before.
                    //
                    // Fallback if `-c:a copy` ever streams unclean Ogg to the
                    // harbor (granulepos/timestamp issues on a live WebM/Opus
                    // source): encode lossless FLAC instead — still one lossy
                    // stage total — "-c:a", "flac", "-content_type", "audio/ogg",
                    // "-f", "ogg".
                    vec!["-c:a".into(), "copy".into()]
                };
                // Drop any video track and tag the harbor content-type as Ogg.
                args.extend([
                    "-vn".into(),
                    "-content_type".into(),
                    "audio/ogg".into(),
                    "-f".into(),
                    "ogg".into(),
                    url.clone(),
                ]);
                args
            }
        }
    }

    /// Destination string safe to log — the Icecast URL's password is redacted.
    pub fn redacted(&self) -> String {
        match self {
            PushTarget::Rtmp { destination } => destination.clone(),
            PushTarget::Icecast { url } => redact_icecast_password(url),
        }
    }

    /// The password in the destination URL, so ffmpeg's log lines can hide it
    /// whatever characters it contains.
    fn password(&self) -> Option<String> {
        match self {
            PushTarget::Rtmp { .. } => None,
            PushTarget::Icecast { url } => {
                let (_, rest) = url.split_once("://")?;
                // The mount never contains '@', so the last '@' ends the userinfo.
                let (userinfo, _) = rest.rsplit_once('@')?;
                let (_, pass) = userinfo.split_once(':')?;
                (!pass.is_empty()).then(|| pass.to_string())
            }
        }
    }
}

/// Redact the password in an `icecast://user:pass@host:port/mount` URL for logs.
/// Returns the input unchanged if it doesn't match that shape. The last '@'
/// ends the userinfo, so the password may contain '@'.
fn redact_icecast_password(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let Some((creds, host)) = rest.rsplit_once('@') else {
        return url.to_string();
    };
    match creds.split_once(':') {
        Some((user, _pass)) => format!("{scheme}://{user}:***@{host}"),
        None => url.to_string(),
    }
}

/// Hide the password of a `scheme://user:pass@host/...` URL. Like ffmpeg, the
/// userinfo ends at the last '@' before the path.
fn redact_url_token(token: &str) -> String {
    let Some((scheme, rest)) = token.split_once("://") else {
        return token.to_string();
    };
    let authority_end = rest.find(&['/', '?', '#'][..]).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    match authority.rsplit_once('@') {
        Some((userinfo, host)) => match userinfo.split_once(':') {
            Some((user, _pass)) => format!("{scheme}://{user}:***@{host}{path}"),
            None => token.to_string(),
        },
        None => token.to_string(),
    }
}

/// Make an ffmpeg stderr line safe to log: hide the known `secret` wherever it
/// appears, then the password of any other URL in the line. ffmpeg prints its
/// full output URL on errors, and the Icecast URL holds the harbor password.
fn clean_ffmpeg_line(line: &[u8], secret: Option<&str>) -> String {
    let mut text = String::from_utf8_lossy(line).into_owned();
    if let Some(secret) = secret.filter(|s| !s.is_empty()) {
        text = text.replace(secret, "***");
    }
    text.split(' ')
        .map(redact_url_token)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Log an ffmpeg child's stderr line by line. Every piped stderr must be read:
/// once the pipe buffer (about 64 KB) is full, ffmpeg blocks and stops reading
/// its input. `secret` is the password in the ffmpeg command line, if any.
fn log_ffmpeg_stderr(child: &mut Child, label: String, secret: Option<String>) {
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, BufReader};
            // Split on raw bytes so a non-UTF-8 line can't end the loop early.
            let mut lines = BufReader::new(stderr).split(b'\n');
            while let Ok(Some(line)) = lines.next_segment().await {
                let line = clean_ffmpeg_line(&line, secret.as_deref());
                tracing::warn!("ffmpeg ({}): {}", label, line);
            }
        });
    }
}

/// Write to an ffmpeg stdin, failing after `limit` instead of waiting forever.
async fn write_stdin_with_timeout(
    stdin: &mut ChildStdin,
    data: &[u8],
    limit: std::time::Duration,
) -> Result<(), StreamError> {
    match tokio::time::timeout(limit, stdin.write_all(data)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(StreamError::WriteFailed(e.to_string())),
        Err(_) => Err(StreamError::WriteFailed(format!(
            "ffmpeg did not accept audio for {}s",
            limit.as_secs()
        ))),
    }
}

/// Current state of the audio stream.
pub struct StreamState {
    /// Username of the currently streaming user (if any).
    pub current_user: Option<String>,
    /// Handle to the FFmpeg stdin for writing audio chunks.
    ffmpeg_stdin: Option<ChildStdin>,
    /// Handle to the FFmpeg child process.
    ffmpeg_handle: Option<Child>,
    /// Bounded sender to the recording writer task (which owns the recorder
    /// FFmpeg's stdin). `try_send` is used so the live path never blocks on the
    /// recorder. When Some, audio chunks are tee'd to the recorder.
    recording_tx: Option<mpsc::Sender<Vec<u8>>>,
    /// Join handle for the recording writer task, awaited at stop so queued
    /// chunks are flushed before the recorder is finalized.
    recording_writer: Option<tokio::task::JoinHandle<()>>,
    /// Handle to the recording FFmpeg child process.
    recording_handle: Option<Child>,
    /// Directory holding the in-progress MPEG-TS segments for this session.
    recording_seg_dir: Option<PathBuf>,
    /// Final concat target — the single artifact stop produces from the segments
    /// (also used for status reporting).
    recording_path: Option<PathBuf>,
    /// Set when a recording tee write fails (e.g. disk full, or the recorder
    /// FFmpeg died). The recording is abandoned but the live stream keeps
    /// running. Surfaced via [`StreamStatus`] so it's never silently swallowed.
    recording_failed: Option<String>,
    /// The browser's WebM stream the recorder process is reading (one per
    /// MediaRecorder start), so a reconnect that continues it keeps the same
    /// recorder process.
    webm_stream: Option<String>,
    /// Bytes of `webm_stream` received so far. A reconnect tells from where
    /// it re-sends (`at:`), so no byte is lost or recorded twice.
    webm_offset: u64,
    /// True once the recorder process got audio. A new WebM stream then needs
    /// a new recorder process: ffmpeg breaks on a second WebM header.
    recorder_fed: bool,
    /// True while this is a *test* broadcast (pushing to the private `/test`
    /// mount, no recording). The public on-air signal ([`StreamStatus::active`])
    /// excludes it, so a rehearsal never flips listeners onto a silent `/live`.
    is_test: bool,
    /// Identity of the current producer. Every start, live or prerecorded,
    /// takes the next value, so a replaced producer can tell that the stream
    /// is no longer its own (see [`StreamState::is_superseded`]).
    generation: u64,
    /// When the live producer started or last got audio (see
    /// [`LIVE_AUDIO_STALE`]).
    last_audio: Option<std::time::Instant>,
    /// Show of the live browser stream, also when it is not recorded.
    live_show: Option<i64>,
    /// Show of a live stream that dropped without "stop", and when. It counts
    /// as on air for [`FINALIZE_GRACE`], the time a reconnect has to resume it.
    dropped_show: Option<(i64, std::time::Instant)>,
}

impl Default for StreamState {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamState {
    pub fn new() -> Self {
        Self {
            current_user: None,
            ffmpeg_stdin: None,
            ffmpeg_handle: None,
            recording_tx: None,
            recording_writer: None,
            recording_handle: None,
            recording_seg_dir: None,
            recording_path: None,
            recording_failed: None,
            webm_stream: None,
            webm_offset: 0,
            recorder_fed: false,
            is_test: false,
            generation: 0,
            last_audio: None,
            live_show: None,
            dropped_show: None,
        }
    }

    /// Sets the show of the live browser stream that just started. A test
    /// broadcast passes None.
    pub fn set_live_show(&mut self, show_id: Option<i64>) {
        self.live_show = show_id;
        self.dropped_show = None;
    }

    /// The live stream of `show_id` dropped without "stop".
    pub fn note_dropped_show(&mut self, show_id: i64) {
        self.dropped_show = Some((show_id, std::time::Instant::now()));
    }

    /// The show this stream puts on air: the live browser stream's show, or
    /// one that dropped less than [`FINALIZE_GRACE`] ago. It covers a live
    /// stream with "Record this show" off, which has no recording session.
    pub fn on_air_show_id(&self) -> Option<i64> {
        if self.is_active() {
            return self.live_show;
        }
        self.dropped_show
            .filter(|(_, at)| at.elapsed() < FINALIZE_GRACE)
            .map(|(show_id, _)| show_id)
    }

    /// Returns true if a stream is currently active.
    /// For live streams, `ffmpeg_stdin` is set. For prerecorded streams, only `ffmpeg_handle`.
    pub fn is_active(&self) -> bool {
        self.current_user.is_some() && (self.ffmpeg_stdin.is_some() || self.ffmpeg_handle.is_some())
    }

    /// True when a later start has replaced the producer started as
    /// `generation` (a reconnect, a forced takeover or a prerecorded start).
    /// The replaced producer must then leave the stream and its recording
    /// alone instead of stopping or finalizing them. This holds after its
    /// successor has stopped too: that successor's own disconnect decides the
    /// recording (an explicit stop, or a grace wait a reconnect can resume).
    pub fn is_superseded(&self, generation: u64) -> bool {
        self.generation != generation
    }

    /// Test stand-in for another producer: `child` plays its FFmpeg process.
    #[cfg(test)]
    pub(crate) fn set_active_for_test(&mut self, user: &str, child: Child) {
        self.current_user = Some(user.to_string());
        self.ffmpeg_handle = Some(child);
    }

    /// True while `user` is on air here: pre-recorded, or live and still
    /// getting audio. That user's soundcheck is then refused; after a drop
    /// (no audio for [`LIVE_AUDIO_STALE`]) it is allowed again.
    pub fn is_on_air_by(&self, user: &str) -> bool {
        self.is_active()
            && !self.is_test
            && self.current_user.as_deref() == Some(user)
            && (self.ffmpeg_stdin.is_none()
                || self
                    .last_audio
                    .is_some_and(|at| at.elapsed() < LIVE_AUDIO_STALE))
    }

    /// Test stand-in for a live socket that died unnoticed: its last audio
    /// is [`LIVE_AUDIO_STALE`] old.
    #[cfg(test)]
    pub(crate) fn age_audio_for_test(&mut self) {
        self.last_audio = self
            .last_audio
            .and_then(|at| at.checked_sub(LIVE_AUDIO_STALE));
    }

    /// Returns true if recording to file is active.
    pub fn is_recording(&self) -> bool {
        self.recording_tx.is_some()
    }

    /// Returns the recording write-failure message, if a tee write has failed
    /// since recording started. Used to mark the archive as incomplete.
    pub fn recording_failure(&self) -> Option<&str> {
        self.recording_failed.as_deref()
    }

    /// Start streaming for the given user to the specified push target.
    ///
    /// # Arguments
    /// * `user` - Username of the streamer
    /// * `target` - Where to push the encoded audio (RTMP/FLV or Icecast/MP3)
    /// * `is_test` - True for a rehearsal to the private `/test` mount; kept out
    ///   of the public on-air signal (see [`StreamState::is_test`]).
    ///
    /// Returns the new stream's generation, which the producer passes to
    /// [`StreamState::write_chunk`] and [`StreamState::is_superseded`].
    pub async fn start_stream(
        &mut self,
        user: String,
        target: &PushTarget,
        is_test: bool,
    ) -> Result<u64, StreamError> {
        // Clean up any existing stream first
        if self.is_active() {
            self.stop_stream().await?;
        }

        tracing::info!(
            "Starting stream for user '{}' to {}",
            user,
            target.redacted()
        );

        // Spawn FFmpeg process:
        // - Input: WebM/Opus from stdin
        // - Output: encoder + muxer + destination per the configured push target
        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "warning",
                "-f",
                "webm",
                "-i",
                "pipe:0",
            ])
            // Live browser capture is always WebM/Opus, so the Icecast leg can
            // skip re-encoding.
            .args(target.output_args(false))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| StreamError::FfmpegSpawn(e.to_string()))?;

        log_ffmpeg_stderr(
            &mut child,
            format!("live, user '{}'", user),
            target.password(),
        );
        let stdin = child.stdin.take().ok_or(StreamError::NoStdin)?;

        self.current_user = Some(user);
        self.ffmpeg_stdin = Some(stdin);
        self.ffmpeg_handle = Some(child);
        self.is_test = is_test;
        self.generation += 1;
        self.last_audio = Some(std::time::Instant::now());

        Ok(self.generation)
    }

    /// Stop the current stream gracefully.
    ///
    /// For live streams (stdin-based), closes stdin to signal EOF then waits.
    /// For prerecorded streams (no stdin), kills the FFmpeg process directly.
    pub async fn stop_stream(&mut self) -> Result<(), StreamError> {
        let user = self.current_user.take();
        let had_stdin = self.ffmpeg_stdin.is_some();
        self.is_test = false;
        self.live_show = None;
        self.dropped_show = None;

        // Close stdin to signal EOF to FFmpeg (live streams only)
        if let Some(mut stdin) = self.ffmpeg_stdin.take() {
            let _ = stdin.shutdown().await;
        }

        // Wait for FFmpeg to finish (with timeout), or kill immediately for prerecorded
        if let Some(mut handle) = self.ffmpeg_handle.take() {
            if !had_stdin {
                // Prerecorded stream: no stdin to close, kill directly
                tracing::info!("Killing prerecorded FFmpeg process");
                let _ = handle.kill().await;
            } else {
                // Live stream: wait for graceful exit after stdin close
                match tokio::time::timeout(std::time::Duration::from_secs(5), handle.wait()).await {
                    Ok(Ok(status)) => {
                        tracing::info!("FFmpeg exited with status: {}", status);
                    }
                    Ok(Err(e)) => {
                        tracing::warn!("FFmpeg wait error: {}", e);
                    }
                    Err(_) => {
                        tracing::warn!("FFmpeg did not exit in time, killing...");
                        let _ = handle.kill().await;
                    }
                }
            }
        }

        if let Some(u) = user {
            tracing::info!("Stream stopped for user '{}'", u);
        }

        Ok(())
    }

    /// Write audio chunk data to FFmpeg stdin and optionally to recording file.
    ///
    /// If recording is active, chunks are tee'd to the recording file alongside FFmpeg.
    /// Recording file write errors are logged but don't fail the stream.
    ///
    /// `generation` is the producer's own stream (from
    /// [`StreamState::start_stream`]); a replaced producer gets
    /// [`StreamError::Superseded`] instead of writing into its successor.
    /// With `tee` false the chunk only goes to the producer (a re-sent WebM
    /// header the recorder already has).
    pub async fn write_chunk(
        &mut self,
        generation: u64,
        data: &[u8],
        tee: bool,
    ) -> Result<(), StreamError> {
        if self.is_superseded(generation) {
            return Err(StreamError::Superseded);
        }
        if self.ffmpeg_stdin.is_none() {
            return Err(StreamError::NotStreaming);
        }
        self.last_audio = Some(std::time::Instant::now());

        // Tee to the recording writer task via a bounded, NON-BLOCKING send, so a
        // slow/stuck recorder can never stall the live broadcast. If the queue is
        // full (recorder/disk too slow) or the writer has stopped, the archive is
        // marked incomplete and surfaced via `recording_failed` — but the live
        // stream keeps running. Completed segments already on disk survive.
        // This runs before the producer write: a chunk counted as received
        // (`webm_offset`) is recorded even if the producer has died.
        // A rehearsal is never recorded; a live show's recording may wait
        // for its reconnect meanwhile.
        let tee = tee && !self.is_test;
        if tee {
            self.webm_offset += data.len() as u64;
        }
        if let Some(tx) = self.recording_tx.as_ref().filter(|_| tee) {
            match tx.try_send(data.to_vec()) {
                Ok(()) => self.recorder_fed = true,
                Err(mpsc::error::TrySendError::Full(_)) => {
                    tracing::error!(
                        "Recording tee queue full — dropping chunk (recorder/disk too slow); archive will be incomplete"
                    );
                    crate::metrics::inc_recording_tee_dropped();
                    self.recording_failed.get_or_insert_with(|| {
                        "recording queue overflow (recorder/disk too slow)".to_string()
                    });
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    tracing::error!("Recording writer task stopped — recording abandoned");
                    crate::metrics::inc_recording_writer_stopped();
                    self.recording_failed
                        .get_or_insert_with(|| "recording writer stopped".to_string());
                    self.recording_tx = None;
                }
            }
        }

        // Write to FFmpeg (required for streaming)
        if let Some(ref mut stdin) = self.ffmpeg_stdin {
            write_stdin_with_timeout(stdin, data, PRODUCER_WRITE_TIMEOUT)
                .await
                .inspect_err(|e| tracing::error!("Failed to write to FFmpeg stdin: {}", e))?;
        }

        Ok(())
    }

    /// Start recording by spawning a segment-muxer FFmpeg.
    ///
    /// Audio chunks tee'd via [`write_chunk`] are written to a second, independent
    /// FFmpeg process that emits ~[`SEGMENT_SECONDS`]s MPEG-TS segments into a
    /// sibling `.segs/` directory. At [`stop_recording`] the segments are
    /// concat-demuxed into `path`. A crash loses at most the in-progress segment.
    ///
    /// # Arguments
    /// * `path` - Final artifact path (e.g. ".../recording_1_2026-01-28T19-30-00.webm").
    ///   The concatenated artifact is MPEG-TS; the extension is kept for
    ///   backward compatibility with the existing R2 layout (FFmpeg probes
    ///   content, not the name).
    pub async fn start_recording(&mut self, path: PathBuf) -> Result<(), StreamError> {
        // Close any existing recording first. A failed join keeps its segments
        // for boot recovery and must not block this recording.
        if self.is_recording() {
            if let Err(e) = self.stop_recording().await {
                tracing::error!("Previous recording did not finish: {}", e);
            }
        }

        // Per-session segment directory: ".../recording_<id>_<ts>.segs/"
        let seg_dir = path.with_extension("segs");
        tokio::fs::create_dir_all(&seg_dir).await.map_err(|e| {
            StreamError::RecordingError(format!("Failed to create segment directory: {}", e))
        })?;

        // A session that goes on after a restart numbers on after the
        // segments its recording already has, so the join keeps them all.
        let next = list_segments(&seg_dir)
            .await
            .map_err(|e| {
                StreamError::RecordingError(format!("Failed to list recording segments: {}", e))
            })?
            .len();
        let (tx, writer, child) = spawn_recorder(&seg_dir, next)?;

        tracing::info!(
            "Started crash-safe segment recording to {:?} (final artifact {:?})",
            seg_dir,
            path
        );

        self.recording_tx = Some(tx);
        self.recording_writer = Some(writer);
        self.recording_handle = Some(child);
        self.recording_seg_dir = Some(seg_dir);
        self.recording_path = Some(path);
        self.recording_failed = None;
        self.webm_stream = None;
        self.recorder_fed = false;

        Ok(())
    }

    /// A producer starts sending the browser's WebM stream `id`, from its
    /// start or (after a reconnect) from where it left off. Returns true when
    /// the recorder needs that stream's header: it has not read this stream
    /// yet. A recorder that already got audio of another stream is replaced
    /// by a new process that writes on into the same segment directory.
    pub async fn begin_webm_stream(&mut self, id: &str) -> bool {
        if self.is_test || self.webm_stream.as_deref() == Some(id) {
            return false;
        }
        self.webm_stream = Some(id.to_string());
        self.webm_offset = 0;
        if self.recorder_fed {
            self.restart_recorder().await;
        }
        true
    }

    /// A reconnect re-sends the current WebM stream from byte `offset`.
    /// Returns how many of those bytes were received already and must be
    /// skipped. Bytes lost before `offset` leave a gap; the count goes on
    /// from there.
    pub fn resume_webm_at(&mut self, offset: u64) -> u64 {
        if self.is_test {
            return 0;
        }
        if offset > self.webm_offset {
            tracing::warn!(
                "WebM stream resumes at byte {} after byte {}: audio is missing",
                offset,
                self.webm_offset
            );
            self.webm_offset = offset;
        }
        self.webm_offset - offset
    }

    /// The current WebM stream and how many of its bytes arrived.
    pub fn webm_received(&self) -> (Option<&str>, u64) {
        (self.webm_stream.as_deref(), self.webm_offset)
    }

    /// Replace the recorder process; its segments stay and the new one
    /// numbers on after them, so the join keeps one recording.
    async fn restart_recorder(&mut self) {
        let Some(seg_dir) = self.recording_seg_dir.clone() else {
            return;
        };
        self.close_recorder().await;
        self.recorder_fed = false;
        let next = match list_segments(&seg_dir).await {
            Ok(segments) => segments.len(),
            Err(e) => {
                tracing::error!("Failed to list recording segments: {}", e);
                self.recording_failed
                    .get_or_insert_with(|| format!("recorder restart failed: {}", e));
                return;
            }
        };
        match spawn_recorder(&seg_dir, next) {
            Ok((tx, writer, child)) => {
                tracing::info!(
                    "New WebM stream: recorder restarted at segment {} in {:?}",
                    next,
                    seg_dir
                );
                self.recording_tx = Some(tx);
                self.recording_writer = Some(writer);
                self.recording_handle = Some(child);
            }
            Err(e) => {
                tracing::error!("Failed to restart the recorder: {}", e);
                self.recording_failed
                    .get_or_insert_with(|| format!("recorder restart failed: {}", e));
            }
        }
    }

    /// Signal EOF to the recorder process and wait until it has written its
    /// last segment.
    async fn close_recorder(&mut self) {
        // Drop the sender to close the channel; the writer task then drains any
        // queued chunks, writes them, and shuts down the recorder stdin (EOF).
        self.recording_tx = None;

        // Wait for the writer to finish flushing queued chunks before we wait on
        // the recorder, so the last segment includes everything that was queued.
        if let Some(writer) = self.recording_writer.take() {
            if tokio::time::timeout(std::time::Duration::from_secs(10), writer)
                .await
                .is_err()
            {
                tracing::warn!("Recording writer did not drain in time");
            }
        }

        // Wait for the recorder to exit (it may already be dead, e.g. crash).
        if let Some(mut handle) = self.recording_handle.take() {
            match tokio::time::timeout(std::time::Duration::from_secs(10), handle.wait()).await {
                Ok(Ok(status)) => tracing::info!("Recording FFmpeg exited with status: {}", status),
                Ok(Err(e)) => tracing::warn!("Recording FFmpeg wait error: {}", e),
                Err(_) => {
                    tracing::warn!("Recording FFmpeg did not exit in time, killing...");
                    let _ = handle.kill().await;
                }
            }
        }
    }

    /// Stop recording: signal EOF to the recorder, wait for it to flush the last
    /// segment, then join all segments into the final artifact path.
    ///
    /// Returns the path to the concatenated artifact if a recording was active.
    /// Errors when the join fails or is shorter than the segments. The segment
    /// dir always stays on disk, until its parts are in R2 (see
    /// [`crate::recording_parts`]).
    pub async fn stop_recording(&mut self) -> Result<Option<PathBuf>, StreamError> {
        let path = self.recording_path.take();
        let seg_dir = self.recording_seg_dir.take();

        self.close_recorder().await;
        self.webm_stream = None;
        self.recorder_fed = false;

        // Concat the surviving segments into the final artifact. After a failed
        // join the segments are the only full copy: keep them for boot recovery.
        if let (Some(ref dir), Some(ref out)) = (&seg_dir, &path) {
            if let Err(e) = concat_segments(dir, out).await {
                tracing::error!(
                    "Failed to concat recording segments: {} — keeping {:?} for recovery",
                    e,
                    dir
                );
                crate::metrics::inc_recording_segment_concat_failure();
                self.recording_failed = Some(format!("Segment concat failed: {}", e));
                return Err(StreamError::RecordingError(format!(
                    "segment join failed, segments kept in {:?}: {}",
                    dir, e
                )));
            }
            tracing::info!("Concatenated recording segments into {:?}", out);
        }

        Ok(path)
    }

    /// Get status information about the current stream.
    ///
    /// `active` is the *public* on-air signal and deliberately excludes a test
    /// broadcast: a rehearsal pushes only to the private `/test` mount, so the
    /// public player must stay off-air rather than connect to a silent `/live`.
    pub fn get_status(&self) -> StreamStatus {
        StreamStatus {
            active: self.is_active() && !self.is_test,
            user: self.current_user.clone(),
            recording: self.is_recording(),
        }
    }
}

/// The recorder's queue sender, its writer task and its ffmpeg process.
type Recorder = (mpsc::Sender<Vec<u8>>, tokio::task::JoinHandle<()>, Child);

/// Spawn a recorder ffmpeg that writes MPEG-TS segments into `seg_dir`,
/// numbered from `start_number`.
fn spawn_recorder(seg_dir: &Path, start_number: usize) -> Result<Recorder, StreamError> {
    let seg_pattern = seg_dir.join("seg_%05d.ts");

    // Recording FFmpeg: WebM/Opus on stdin → AAC → MPEG-TS segments.
    // Audio-only means every frame is effectively a keyframe, so there is no
    // segment-alignment caveat.
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "warning",
            "-f",
            "webm",
            "-i",
            "pipe:0",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-f",
            "segment",
            "-segment_time",
            &SEGMENT_SECONDS.to_string(),
            "-segment_start_number",
            &start_number.to_string(),
            "-segment_format",
            "mpegts",
            // Write each packet at once: a killed recorder (API restart)
            // then leaves its current segment with the audio it got, not
            // empty.
            "-segment_format_options",
            "flush_packets=1",
            "-reset_timestamps",
            "1",
            // Start and end of each segment, to find gaps later.
            "-segment_list_type",
            "csv",
            "-segment_list",
        ])
        .arg(seg_dir.join(run_list_name(start_number, chrono::Utc::now())))
        .arg(&seg_pattern)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| StreamError::FfmpegSpawn(e.to_string()))?;

    log_ffmpeg_stderr(&mut child, "recorder".to_string(), None);
    let mut stdin = child.stdin.take().ok_or(StreamError::NoStdin)?;

    // Dedicated writer task owns the recorder stdin and drains the bounded
    // queue. Keeping it off the stream write path means a slow recorder backs
    // up the queue (→ dropped chunks) rather than blocking the live stream.
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(RECORDING_CHANNEL_CAP);
    let writer = tokio::spawn(async move {
        while let Some(chunk) = rx.recv().await {
            if let Err(e) = stdin.write_all(&chunk).await {
                tracing::error!("Recording writer: failed to write to recorder stdin: {}", e);
                break;
            }
        }
        // Channel closed (stop) or write failed: flush + close stdin so the
        // recorder sees EOF and finalizes its last segment.
        let _ = stdin.shutdown().await;
    });
    Ok((tx, writer, child))
}

/// The producer name of a rerun (`crate::reruns`). A live show or a premiere
/// stops a rerun instead of being refused.
pub const RERUN_USER: &str = "rerun";

/// Shared stream state wrapped in a Mutex for concurrent access.
pub type SharedStreamState = std::sync::Arc<Mutex<StreamState>>;

/// Create a new shared stream state.
pub fn new_shared_state() -> SharedStreamState {
    std::sync::Arc::new(Mutex::new(StreamState::new()))
}

/// Start a prerecorded stream: FFmpeg reads from a URL and outputs to the
/// configured push target.
///
/// Unlike live streaming (where audio chunks are piped via stdin), this spawns
/// FFmpeg with `-re` (real-time playback) reading directly from the presigned
/// URL. A background task monitors when FFmpeg exits and cleans up the state.
///
/// Refuses with [`StreamError::ProducerBusy`] while another producer (live
/// broadcast or prerecorded) is active. It never stops the active producer.
pub async fn start_prerecorded_stream(
    stream_state: &SharedStreamState,
    user: String,
    input_url: &str,
    target: &PushTarget,
) -> Result<(), StreamError> {
    let generation = {
        let mut state = stream_state.lock().await;

        // Never silently replace the active producer (B1.1.6), except a
        // rerun: a premiere goes first.
        if state.is_active() {
            let rerun = state.current_user.as_deref() == Some(RERUN_USER);
            if !rerun || user == RERUN_USER {
                return Err(StreamError::ProducerBusy(
                    state.current_user.clone().unwrap_or_default(),
                ));
            }
            state.stop_stream().await?;
        }

        tracing::info!(
            "Starting prerecorded stream for user '{}' to {}",
            user,
            target.redacted()
        );

        // Spawn FFmpeg with file/URL input:
        // -re: read at native frame rate (essential for streaming prerecorded content)
        // -rw_timeout (microseconds): end on a stalled input instead of hanging.
        let read_timeout_us = PRERECORDED_READ_TIMEOUT.as_micros().to_string();
        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "warning",
                "-rw_timeout",
                read_timeout_us.as_str(),
                "-re",
                "-i",
                input_url,
            ])
            // Uploaded file's codec is arbitrary — force a real encode instead
            // of the live path's `-c:a copy` (which requires a known Opus source).
            .args(target.output_args(true))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| StreamError::FfmpegSpawn(e.to_string()))?;

        // Surface FFmpeg's warnings/errors (bad URL, unreachable Icecast, bad
        // codec, ...) to the logs instead of silently discarding them — a failed
        // prerecorded stream previously exited with no visible reason.
        log_ffmpeg_stderr(
            &mut child,
            format!("prerecorded, user '{}'", user),
            target.password(),
        );

        state.current_user = Some(user.clone());
        state.ffmpeg_handle = Some(child);
        // No ffmpeg_stdin for prerecorded streams.
        // Not a test broadcast: make sure a stale `is_test = true` from an
        // earlier rehearsal never leaks in and flips the public status off.
        state.is_test = false;
        state.set_live_show(None);
        state.generation += 1;
        state.generation
    };

    // Spawn a background task to monitor when FFmpeg exits
    let monitor_state = stream_state.clone();
    let monitor_user = user.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            let mut state = monitor_state.lock().await;
            let should_break = if state.generation != generation {
                // A later start replaced this stream; its process is not ours.
                true
            } else if let Some(ref mut handle) = state.ffmpeg_handle {
                match handle.try_wait() {
                    Ok(Some(status)) => {
                        tracing::info!(
                            "Prerecorded stream FFmpeg exited with status: {} (user '{}')",
                            status,
                            monitor_user
                        );
                        state.current_user = None;
                        state.ffmpeg_handle = None;
                        state.is_test = false;
                        true
                    }
                    Ok(None) => false, // still running
                    Err(e) => {
                        tracing::error!(
                            "Error checking prerecorded FFmpeg status: {} (user '{}')",
                            e,
                            monitor_user
                        );
                        state.current_user = None;
                        state.ffmpeg_handle = None;
                        state.is_test = false;
                        true
                    }
                }
            } else {
                // Handle was taken by stop_stream
                true
            };
            drop(state);
            if should_break {
                break;
            }
        }
        tracing::info!("Prerecorded stream for '{}' has ended", monitor_user);
    });

    Ok(())
}

/// True if `path` names a recording segment (`seg_*.ts`).
pub(crate) fn is_segment_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with("seg_") && n.ends_with(".ts"))
        .unwrap_or(false)
}

/// Build an FFmpeg concat-demuxer list from ordered segment paths.
///
/// Entries are written as **basenames**, not full paths. The list file is created
/// inside the same `.segs/` directory as the segments, and FFmpeg's concat demuxer
/// resolves relative entries against the *list file's own directory* — not the
/// process CWD. Emitting a full relative path (e.g. `./data/…/x.segs/seg_0.ts`)
/// therefore doubles the prefix (`./data/…/x.segs/./data/…/x.segs/seg_0.ts`) and
/// fails with "No such file or directory" whenever the recordings dir is relative
/// — which it is in production (`./data/recordings-temp`). Basenames resolve
/// correctly whether the segment dir is absolute or relative.
///
/// Segment names are app-controlled (`seg_%05d.ts`), so no quote-escaping is needed.
pub(crate) fn build_concat_list(segments: &[PathBuf]) -> String {
    let mut list = String::new();
    for seg in segments {
        let name = seg
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_else(|| seg.to_string_lossy());
        list.push_str(&format!("file '{}'\n", name));
    }
    list
}

/// The segment files in `seg_dir`, in recording order.
pub(crate) async fn list_segments(seg_dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut segments = Vec::new();
    let mut entries = tokio::fs::read_dir(seg_dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        if is_segment_file(&entry.path()) {
            segments.push(entry.path());
        }
    }
    segments.sort();
    Ok(segments)
}

/// A join may differ this much from the audio in its files.
pub(crate) const JOIN_TOLERANCE_MS: u64 = 1_000;

/// Join the MPEG-TS segments in `seg_dir` into a single `output` file, in
/// order (`seg_00000.ts`, …). See [`join_ts`].
///
/// `pub(crate)` so startup orphan recovery (see
/// [`crate::handlers::recording::recover_orphaned_recordings`]) can reuse it for
/// segment dirs left behind by a crash mid-show.
pub(crate) async fn concat_segments(seg_dir: &Path, output: &Path) -> Result<(), StreamError> {
    let segments = list_segments(seg_dir)
        .await
        .map_err(|e| StreamError::RecordingError(format!("read segment dir: {}", e)))?;
    if segments.is_empty() {
        return Err(StreamError::RecordingError(
            "no recording segments were produced".to_string(),
        ));
    }
    join_ts(&segments, output).await?;
    tracing::info!(
        "Concatenated {} segment(s) from {:?}",
        segments.len(),
        seg_dir
    );
    Ok(())
}

/// Join MPEG-TS files into `output` without a re-encode, and check that no
/// audio got lost: the output must be as long as the audio in the files.
///
/// The files go to ffmpeg as one byte stream. Its concat demuxer stops at a
/// file it cannot open (a recorder killed after its first bytes), drops every
/// file after it and still exits 0; that cut show 86 from 3:19 h to 36 min.
/// MPEG-TS is made for joining by bytes: a broken file costs only itself.
///
/// `-f mpegts` is forced because the output path keeps a legacy `.webm`
/// extension for R2-layout compatibility.
pub(crate) async fn join_ts(files: &[PathBuf], output: &Path) -> Result<(), StreamError> {
    let error = |what: &str, e: &dyn std::fmt::Display| {
        StreamError::RecordingError(format!("{}: {}", what, e))
    };
    let mut child = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f", "mpegts", "-i", "pipe:0", "-map", "0:a:0", "-c", "copy",
        ])
        // Each file starts its timestamps again. Number them by AAC frame
        // (1024 samples each) instead.
        .args(["-bsf:a", "setts=ts=N*1024/(SR*TB)"])
        .args(["-f", "mpegts"])
        .arg(output)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| error("spawn join ffmpeg", &e))?;
    let mut stdin = child.stdin.take().ok_or(StreamError::NoStdin)?;

    let feed = async move {
        let mut seconds = 0.0;
        for file in files {
            let mut data = tokio::fs::read(file).await?;
            // A file cut off inside a packet must not shift the next one.
            data.truncate(data.len() - data.len() % crate::audio::TS_PACKET);
            let length = crate::audio::ts_audio_seconds(&data);
            if length == 0.0 {
                tracing::warn!("Recording file {:?} holds no audio", file);
            }
            seconds += length;
            stdin.write_all(&data).await?;
        }
        Ok::<f64, std::io::Error>(seconds)
    };
    let (fed, run) = tokio::join!(feed, child.wait_with_output());
    let run = run.map_err(|e| error("run join ffmpeg", &e))?;
    if !run.status.success() {
        let stderr = String::from_utf8_lossy(&run.stderr);
        return Err(error(
            "join ffmpeg failed",
            &stderr.lines().last().unwrap_or("unknown error"),
        ));
    }
    let expected = (fed.map_err(|e| error("feed the join", &e))? * 1000.0).round() as u64;
    check_joined_length(output, expected).await
}

/// An error when the joined file `output` is shorter than `expected` ms.
pub(crate) async fn check_joined_length(output: &Path, expected: u64) -> Result<(), StreamError> {
    let joined = crate::audio::get_duration(output)
        .await
        .map_err(|e| StreamError::RecordingError(format!("read the joined length: {e}")))?;
    if joined + JOIN_TOLERANCE_MS < expected {
        return Err(StreamError::RecordingError(format!(
            "the joined recording is {} s long, but its parts hold {} s of audio",
            joined / 1000,
            expected / 1000
        )));
    }
    Ok(())
}

/// Status information for API responses.
///
/// Served anonymously on `/api/stream/status`, so it must never carry a
/// filesystem path or error text. Recording failures stay internal (see
/// [`StreamState::recording_failure`]).
#[derive(serde::Serialize)]
pub struct StreamStatus {
    pub active: bool,
    pub user: Option<String>,
    pub recording: bool,
}

/// Errors that can occur during streaming.
#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    #[error("Failed to spawn FFmpeg: {0}")]
    FfmpegSpawn(String),

    #[error("FFmpeg stdin not available")]
    NoStdin,

    #[error("Not currently streaming")]
    NotStreaming,

    #[error("Another connection took over the stream")]
    Superseded,

    #[error("Failed to write audio data: {0}")]
    WriteFailed(String),

    #[error("Recording error: {0}")]
    RecordingError(String),

    #[error("Another producer is live ({0})")]
    ProducerBusy(String),

    #[error("Soundcheck not started: you are on air right now")]
    OnAir,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// B5.2.6: the anonymous status JSON must not leak a recording path or
    /// failure text, even while both are set internally.
    #[test]
    fn status_json_has_no_recording_path_or_failure_text() {
        let mut state = StreamState::new();
        state.current_user = Some("host".to_string());
        state.recording_path = Some(PathBuf::from("/srv/data/recordings/secret.mp3"));
        state.recording_failed = Some("Segment concat failed: disk full".to_string());

        let json = serde_json::to_value(state.get_status()).expect("serialize status");
        let keys: Vec<&str> = json
            .as_object()
            .expect("status is an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys.len(), 3, "unexpected keys: {keys:?}");
        for key in ["active", "user", "recording"] {
            assert!(keys.contains(&key), "missing {key}: {keys:?}");
        }
        let body = json.to_string();
        assert!(!body.contains("/srv/data"), "path leaked: {body}");
        assert!(!body.contains("disk full"), "error text leaked: {body}");
    }

    /// A pre-recorded show counts as on air for the user who started it only.
    #[tokio::test]
    async fn a_prerecorded_show_is_on_air_by_its_user_only() {
        let mut state = StreamState::new();
        // Stand-in for the pre-recorded FFmpeg process (no stdin).
        let child = Command::new("sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .expect("spawn sleep");
        state.set_active_for_test("admin", child);

        assert!(state.is_on_air_by("admin"));
        assert!(!state.is_on_air_by("host"));
    }

    /// B1.1.6: a prerecorded start must refuse, not replace, an active producer.
    #[tokio::test]
    async fn prerecorded_start_refuses_while_another_producer_is_live() {
        let shared = new_shared_state();
        {
            let mut state = shared.lock().await;
            // Stand-in for the live producer's FFmpeg process.
            let child = Command::new("sleep")
                .arg("30")
                .kill_on_drop(true)
                .spawn()
                .expect("spawn sleep");
            state.current_user = Some("live-host".to_string());
            state.ffmpeg_handle = Some(child);
        }
        let target = PushTarget::Rtmp {
            destination: "rtmp://127.0.0.1:1/live/test".to_string(),
        };

        let result = start_prerecorded_stream(
            &shared,
            "prerec-host".to_string(),
            "http://x/a.mp3",
            &target,
        )
        .await;

        assert!(matches!(result, Err(StreamError::ProducerBusy(ref u)) if u == "live-host"));
        let state = shared.lock().await;
        assert_eq!(state.current_user.as_deref(), Some("live-host"));
        assert!(state.is_active(), "the live producer must keep running");
    }

    /// A premiere goes first: a pre-recorded start stops a rerun. A second
    /// rerun is refused like any other start.
    #[tokio::test]
    async fn prerecorded_start_stops_a_rerun() {
        let shared = new_shared_state();
        let target = PushTarget::Rtmp {
            destination: "rtmp://127.0.0.1:1/live/test".to_string(),
        };
        {
            let mut state = shared.lock().await;
            let child = Command::new("sleep")
                .arg("30")
                .kill_on_drop(true)
                .spawn()
                .expect("spawn sleep");
            state.current_user = Some(RERUN_USER.to_string());
            state.ffmpeg_handle = Some(child);
        }
        let again =
            start_prerecorded_stream(&shared, RERUN_USER.to_string(), "http://x/a.mp3", &target)
                .await;
        assert!(matches!(again, Err(StreamError::ProducerBusy(ref u)) if u == RERUN_USER));

        let result = start_prerecorded_stream(
            &shared,
            "prerec-host".to_string(),
            "http://x/a.mp3",
            &target,
        )
        .await;
        // Without ffmpeg on this machine the start fails after the stop.
        assert!(matches!(result, Ok(()) | Err(StreamError::FfmpegSpawn(_))));
        let state = shared.lock().await;
        assert_ne!(state.current_user.as_deref(), Some(RERUN_USER));
    }

    #[test]
    fn segment_files_are_recognized() {
        assert!(is_segment_file(Path::new("/tmp/x.segs/seg_00000.ts")));
        assert!(is_segment_file(Path::new("/tmp/x.segs/seg_00042.ts")));
        assert!(!is_segment_file(Path::new("/tmp/x.segs/concat_list.txt")));
        assert!(!is_segment_file(Path::new("/tmp/x.segs/seg_00000.tmp")));
        assert!(!is_segment_file(Path::new("/tmp/x.segs/raw.webm")));
    }

    #[test]
    fn concat_list_is_ordered_and_quoted() {
        let segs = vec![
            PathBuf::from("/r/seg_00000.ts"),
            PathBuf::from("/r/seg_00001.ts"),
            PathBuf::from("/r/seg_00002.ts"),
        ];
        let list = build_concat_list(&segs);
        // Entries are basenames (resolved against the list file's own dir), ordered + quoted.
        assert_eq!(
            list,
            "file 'seg_00000.ts'\nfile 'seg_00001.ts'\nfile 'seg_00002.ts'\n"
        );
    }

    /// Regression for the lost recording on the Hetzner box (2026-06-19): ffmpeg's
    /// concat demuxer resolves relative entries against the list file's directory.
    /// With the production-relative recordings dir (`./data/recordings-temp`),
    /// emitting full paths doubled the prefix → concat failed "No such file or
    /// directory" → the recording (system of record) was lost. Entries MUST be bare
    /// basenames regardless of how deep or relative the segment dir is.
    #[test]
    fn concat_list_entries_are_basenames_for_relative_dirs() {
        let segs = vec![
            PathBuf::from(
                "./data/recordings-temp/recording_23_2026-06-19T20-53-03.segs/seg_00000.ts",
            ),
            PathBuf::from(
                "./data/recordings-temp/recording_23_2026-06-19T20-53-03.segs/seg_00001.ts",
            ),
        ];
        let list = build_concat_list(&segs);
        assert_eq!(list, "file 'seg_00000.ts'\nfile 'seg_00001.ts'\n");
        // No path separators — else ffmpeg doubles the path against the list dir.
        assert!(
            !list.contains('/'),
            "concat entries must be basenames, got: {list:?}"
        );
    }

    #[test]
    fn rtmp_target_emits_flv_output_args() {
        let t = PushTarget::Rtmp {
            destination: "rtmp://host/live/key".to_string(),
        };
        // transcode_audio is a no-op for RTMP — always transcodes to AAC.
        let args = t.output_args(false);
        // Ends with the FLV muxer + destination.
        assert_eq!(
            &args[args.len() - 3..],
            &[
                "-f".to_string(),
                "flv".to_string(),
                "rtmp://host/live/key".to_string()
            ]
        );
        assert!(args.iter().any(|a| a == "aac"));
    }

    #[test]
    fn icecast_target_copies_opus_to_ogg() {
        let t = PushTarget::Icecast {
            url: "icecast://source:pw@127.0.0.1:8005/live".to_string(),
        };
        let args = t.output_args(false);
        // No re-encode on the harbor leg — Liquidsoap owns the final MP3.
        assert!(args.windows(2).any(|w| w == ["-c:a", "copy"]));
        assert!(!args.iter().any(|a| a == "libmp3lame"));
        assert!(args.windows(2).any(|w| w == ["-content_type", "audio/ogg"]));
        // Ogg muxer + Icecast URL last.
        assert_eq!(
            &args[args.len() - 3..],
            &[
                "-f".to_string(),
                "ogg".to_string(),
                "icecast://source:pw@127.0.0.1:8005/live".to_string()
            ]
        );
    }

    #[test]
    fn icecast_target_transcodes_arbitrary_prerecorded_codec_to_opus() {
        let t = PushTarget::Icecast {
            url: "icecast://source:pw@127.0.0.1:8005/live".to_string(),
        };
        let args = t.output_args(true);
        // A pre-recorded upload's codec isn't guaranteed Opus/Vorbis/FLAC, so
        // this must never fall back to a raw copy into the Ogg container.
        assert!(!args.windows(2).any(|w| w == ["-c:a", "copy"]));
        assert!(args.windows(2).any(|w| w == ["-c:a", "libopus"]));
        assert!(args.windows(2).any(|w| w == ["-content_type", "audio/ogg"]));
        assert_eq!(
            &args[args.len() - 3..],
            &[
                "-f".to_string(),
                "ogg".to_string(),
                "icecast://source:pw@127.0.0.1:8005/live".to_string()
            ]
        );
    }

    #[test]
    fn icecast_password_is_redacted_for_logs() {
        let t = PushTarget::Icecast {
            url: "icecast://source:s3cret@127.0.0.1:8005/live".to_string(),
        };
        let r = t.redacted();
        assert_eq!(r, "icecast://source:***@127.0.0.1:8005/live");
        assert!(!r.contains("s3cret"));
        // RTMP has no secret to redact.
        assert_eq!(
            PushTarget::Rtmp {
                destination: "rtmp://host/live/key".to_string()
            }
            .redacted(),
            "rtmp://host/live/key"
        );
    }

    #[test]
    fn redact_passthrough_on_non_icecast_shapes() {
        assert_eq!(redact_icecast_password("not a url"), "not a url");
        assert_eq!(
            redact_icecast_password("icecast://host:8010/m"),
            "icecast://host:8010/m"
        );
    }

    #[tokio::test]
    async fn concat_errors_when_no_segments_survive() {
        // Simulates a crash before any segment was flushed: stop must surface an
        // error rather than silently producing an empty artifact.
        let dir = tempfile::TempDir::new().unwrap();
        let out = dir.path().join("raw.webm");
        let err = concat_segments(dir.path(), &out).await.unwrap_err();
        assert!(matches!(err, StreamError::RecordingError(_)));
        assert!(!out.exists());
    }

    /// Needs ffmpeg, as the recorder does. Each join used to lose about 58 ms
    /// of the stored length: a 90-minute show read 31 s too short.
    #[tokio::test]
    async fn a_joined_recording_is_as_long_as_its_audio() {
        let dir = tempfile::TempDir::new().unwrap();
        // 20 s of audio in 20 segments, written as the recorder writes them.
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi"])
            .args(["-i", "sine=frequency=440:duration=20"])
            .args(["-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-ac", "2"])
            .args(["-f", "segment", "-segment_time", "1"])
            .args(["-segment_format", "mpegts", "-reset_timestamps", "1"])
            .arg(dir.path().join("seg_%05d.ts"))
            .status()
            .await
            .expect("spawn ffmpeg");
        assert!(status.success());
        let out = dir.path().join("raw.webm");

        concat_segments(dir.path(), &out).await.unwrap();

        let ms = crate::audio::get_duration(&out).await.unwrap();
        assert!(ms.abs_diff(20_000) < 150, "joined length is {ms} ms");
    }

    /// `secs` seconds of tone in 5 s segments, numbered from `start`, as the
    /// recorder writes them. Needs ffmpeg.
    pub(crate) async fn tone_segments(dir: &Path, secs: u32, start: usize) {
        tone_segments_with(dir, secs, start, "flush_packets=1").await;
    }

    async fn tone_segments_with(dir: &Path, secs: u32, start: usize, options: &str) {
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi"])
            .arg("-i")
            .arg(format!(
                "sine=frequency=440:sample_rate=48000:duration={secs}"
            ))
            .args(["-c:a", "aac", "-b:a", "192k", "-ac", "2"])
            .args(["-f", "segment", "-segment_time", "5"])
            .arg("-segment_start_number")
            .arg(start.to_string())
            .args(["-segment_format", "mpegts", "-reset_timestamps", "1"])
            .args(["-segment_format_options", options])
            .arg(dir.join("seg_%05d.ts"))
            .status()
            .await
            .expect("spawn ffmpeg");
        assert!(status.success());
    }

    /// Ticket 1098: an API restart killed the recorder and left its current
    /// segment empty. The join used to stop there without an error and drop
    /// the audio after the restart. Needs ffmpeg.
    #[tokio::test]
    async fn an_empty_segment_does_not_end_the_join() {
        let dir = tempfile::TempDir::new().unwrap();
        tone_segments(dir.path(), 10, 0).await;
        let next = list_segments(dir.path()).await.unwrap().len();
        std::fs::write(dir.path().join(format!("seg_{next:05}.ts")), b"").unwrap();
        tone_segments(dir.path(), 10, next + 1).await;
        let out = dir.path().join("raw.webm");

        concat_segments(dir.path(), &out).await.unwrap();

        let ms = crate::audio::get_duration(&out).await.unwrap();
        assert!(ms.abs_diff(20_000) < 300, "joined length is {ms} ms");
    }

    /// Show 86: a recorder killed after its first bytes left a segment that
    /// ffmpeg cannot open. The join ended there, without an error, and the
    /// recording lost everything after it. Needs ffmpeg.
    #[tokio::test]
    async fn a_broken_segment_does_not_end_the_join() {
        for broken in [&[0x47u8; 188][..], b"no audio at all"] {
            let dir = tempfile::TempDir::new().unwrap();
            tone_segments(dir.path(), 10, 0).await;
            let next = list_segments(dir.path()).await.unwrap().len();
            std::fs::write(dir.path().join(format!("seg_{next:05}.ts")), broken).unwrap();
            tone_segments(dir.path(), 10, next + 1).await;
            let out = dir.path().join("raw.webm");

            concat_segments(dir.path(), &out).await.unwrap();

            let ms = crate::audio::get_duration(&out).await.unwrap();
            assert!(ms.abs_diff(20_000) < 300, "joined length is {ms} ms");
        }
    }

    /// 10 s of segments whose join holds only the first 5 s: the second run
    /// uses another stream id, and the join takes one stream. Needs ffmpeg.
    pub(crate) async fn short_join_segments(dir: &Path) {
        tone_segments(dir, 5, 0).await;
        tone_segments_with(dir, 5, 1, "mpegts_start_pid=0x120").await;
    }

    /// The join must never pass off a part of the audio as all of it.
    /// Needs ffmpeg.
    #[tokio::test]
    async fn a_join_shorter_than_its_segments_fails() {
        let dir = tempfile::TempDir::new().unwrap();
        short_join_segments(dir.path()).await;
        let out = dir.path().join("raw.webm");

        let err = concat_segments(dir.path(), &out).await.unwrap_err();

        assert!(
            err.to_string().contains("its parts hold 10 s of audio"),
            "{err}"
        );
    }

    /// A killed recorder (an API restart) keeps the audio of its current
    /// segment on disk. Needs ffmpeg.
    #[tokio::test]
    async fn a_killed_recorder_leaves_its_audio_in_the_segment() {
        let dir = tempfile::TempDir::new().unwrap();
        let webm = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi"])
            .args(["-i", "sine=frequency=440:sample_rate=48000:duration=4"])
            .args(["-ac", "2", "-c:a", "libopus", "-f", "webm", "pipe:1"])
            .output()
            .await
            .expect("run ffmpeg")
            .stdout;
        let (tx, _writer, mut child) = spawn_recorder(dir.path(), 0).unwrap();
        tx.send(webm).await.unwrap();
        let segment = dir.path().join("seg_00000.ts");
        // Less than one segment of audio: without flushing, nothing reaches
        // the file before the segment ends.
        let mut ms = 0;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            ms = crate::audio::get_duration(&segment).await.unwrap_or(0);
            if ms > 3_500 {
                break;
            }
        }

        child.kill().await.unwrap();

        assert!(ms > 3_500, "the killed recorder left {ms} ms");
        drop(tx);
    }

    #[test]
    fn ffmpeg_log_lines_hide_url_passwords() {
        let clean = |line: &str, secret: Option<&str>| clean_ffmpeg_line(line.as_bytes(), secret);
        // Any URL: the userinfo ends at the last '@' before the path, like in ffmpeg.
        assert_eq!(
            clean(
                "Error opening output icecast://source:s3cret@127.0.0.1:8005/live: Connection refused",
                None
            ),
            "Error opening output icecast://source:***@127.0.0.1:8005/live: Connection refused"
        );
        assert_eq!(
            clean("'icecast://source:pa@ss@127.0.0.1:1/live'", None),
            "'icecast://source:***@127.0.0.1:1/live'"
        );
        // The configured password is hidden even where URL parsing can't find it.
        let cleaned = clean(
            "Error opening output icecast://source:a/b@c@127.0.0.1:1/live",
            Some("a/b@c"),
        );
        assert_eq!(
            cleaned,
            "Error opening output icecast://source:***@127.0.0.1:1/live"
        );
        // Lines without credentials stay as they are.
        let plain = "Opening 'icecast://127.0.0.1:8005/live' and http://host:8000/a@b";
        assert_eq!(clean(plain, None), plain);
    }

    #[test]
    fn icecast_password_may_contain_at_and_slash() {
        let t = PushTarget::Icecast {
            url: "icecast://source:a/b@c@127.0.0.1:8005/live".to_string(),
        };
        assert_eq!(t.password().as_deref(), Some("a/b@c"));
        assert_eq!(t.redacted(), "icecast://source:***@127.0.0.1:8005/live");
        assert_eq!(
            PushTarget::Rtmp {
                destination: "rtmp://host/live/key".to_string()
            }
            .password(),
            None
        );
    }

    #[tokio::test]
    async fn logged_stderr_never_blocks_the_child() {
        // Writes far more than one pipe buffer to stderr. Without the reader the
        // child blocks on the full pipe, like the producer ffmpeg did.
        let mut child = Command::new("sh")
            .args(["-c", "yes 'ffmpeg warning line' | head -n 20000 >&2"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        log_ffmpeg_stderr(&mut child, "test".to_string(), None);
        let status = tokio::time::timeout(std::time::Duration::from_secs(10), child.wait())
            .await
            .expect("child blocked on a full stderr pipe")
            .unwrap();
        assert!(status.success());
    }

    /// A prerecorded input that stops sending must end the stream, so the slot
    /// does not stay "on air" (a stalled R2 download did that on staging).
    #[tokio::test]
    async fn prerecorded_stream_ends_when_its_input_stalls() {
        use tokio::io::AsyncReadExt;
        // An HTTP source that sends its header, then nothing.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/set.mp3", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 4096];
            let _ = socket.read(&mut request).await;
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: 1000000\r\n\r\n")
                .await
                .unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        });
        let shared = new_shared_state();
        let target = PushTarget::Rtmp {
            destination: "pipe:1".to_string(),
        };
        start_prerecorded_stream(&shared, "host".into(), &url, &target)
            .await
            .unwrap();
        assert!(shared.lock().await.is_active());

        // The read timeout (2 s in tests) and one watcher tick (2 s) free the slot.
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while shared.lock().await.is_active() {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        })
        .await
        .expect("the stalled prerecorded stream still holds the slot");
    }

    #[tokio::test]
    async fn prerecorded_watcher_leaves_its_replacement_alone() {
        let shared = new_shared_state();
        let target = PushTarget::Rtmp {
            destination: "pipe:1".to_string(),
        };
        // The prerecorded input is missing, so its ffmpeg exits at once.
        start_prerecorded_stream(&shared, "host".into(), "/nonexistent.mp3", &target)
            .await
            .unwrap();
        // The host goes live over the prerecorded show, as the stream socket
        // allows for the same user.
        let mut state = shared.lock().await;
        state
            .start_stream("host".into(), &target, false)
            .await
            .unwrap();
        // The live producer exits too; handling that is its connection's job.
        state.ffmpeg_handle.as_mut().unwrap().start_kill().unwrap();
        drop(state);

        // One watcher tick (2 s) later the live stream is still the host's.
        tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
        let state = shared.lock().await;
        assert_eq!(state.current_user.as_deref(), Some("host"));
        assert!(state.ffmpeg_handle.is_some(), "the live handle stays");
    }

    #[tokio::test]
    async fn stdin_write_fails_when_the_reader_stalls() {
        // A child that never reads stdin stands in for a stalled producer.
        let mut child = Command::new("sleep")
            .arg("30")
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let data = vec![0u8; 1024 * 1024];
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            write_stdin_with_timeout(&mut stdin, &data, std::time::Duration::from_millis(200)),
        )
        .await
        .expect("write waited past its own timeout");
        assert!(matches!(result, Err(StreamError::WriteFailed(_))));
    }

    /// A stopped recording with its segment dir and joined file in `dir`.
    fn stopped_recording(dir: &Path) -> (StreamState, PathBuf, PathBuf) {
        let seg_dir = dir.join("recording_1_2026-06-01T20-00-00.segs");
        let out = dir.join("recording_1_2026-06-01T20-00-00.webm");
        std::fs::create_dir(&seg_dir).unwrap();
        let mut state = StreamState::new();
        state.recording_path = Some(out.clone());
        state.recording_seg_dir = Some(seg_dir.clone());
        (state, seg_dir, out)
    }

    #[tokio::test]
    async fn a_failed_join_keeps_the_segments() {
        let temp = tempfile::tempdir().unwrap();
        let (mut state, seg_dir, out) = stopped_recording(temp.path());
        std::fs::write(seg_dir.join("seg_00000.ts"), b"audio").unwrap();
        // A dir at the output path makes the join fail.
        std::fs::create_dir(&out).unwrap();

        let result = state.stop_recording().await;

        assert!(matches!(result, Err(StreamError::RecordingError(_))));
        assert!(seg_dir.join("seg_00000.ts").exists());
        assert!(state.recording_failure().is_some());
    }

    /// Needs ffmpeg, as the recorder does.
    #[tokio::test]
    async fn a_good_join_keeps_the_segments_too() {
        let temp = tempfile::tempdir().unwrap();
        let (mut state, seg_dir, out) = stopped_recording(temp.path());
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi"])
            .args([
                "-i",
                "sine=frequency=440:duration=1",
                "-c:a",
                "aac",
                "-f",
                "mpegts",
            ])
            .arg(seg_dir.join("seg_00000.ts"))
            .status()
            .await
            .expect("spawn ffmpeg");
        assert!(status.success());

        let result = state.stop_recording().await;

        assert_eq!(result.unwrap(), Some(out.clone()));
        assert!(std::fs::metadata(&out).unwrap().len() > 0);
        assert!(seg_dir.join("seg_00000.ts").exists(), "not in R2 yet");
        assert!(state.recording_failure().is_none());
    }
}

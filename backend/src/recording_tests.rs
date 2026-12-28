//! The recording pipeline with real ffmpeg, real handlers, SQLite and the
//! fake R2: a live show from its WebM chunks to the archive mp3, the finalize
//! merge with its checkpoint resume, and what an R2 or ffmpeg failure leaves.
//! Needs ffmpeg and ffprobe, as the backend does.

use super::*;
use crate::broadcast_tests::{
    add_user, connect_producer, headers, serve_stream_socket_with, state_with, Producer,
};
use crate::fake_r2::FakeR2;
use crate::recording_finalizer::FINALIZE_GRACE;
use axum::{
    body::to_bytes, extract::Path as UrlPath, http::StatusCode, routing::get, Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use handlers::recording::{self, AddMarkerRequest, StartRecordingRequest};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message as WsMessage};

/// Long enough to pass the "essentially empty" check, so the show is published.
const SHOW_SECS: u32 = 65;
const VERSION: &str = "2026-06-01T20-00-00";
const TRACK_KEY: &str = "artists/1/track1/song.mp3";

/// A 440 Hz tone of `secs` seconds from ffmpeg, encoded with `codec` into
/// the container `format`.
pub(crate) async fn tone(secs: u32, codec: &[&str], format: &str) -> Vec<u8> {
    let output = tokio::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
        .arg(format!(
            "sine=frequency=440:sample_rate=48000:duration={secs}"
        ))
        .args(["-ac", "2"])
        .args(codec)
        .args(["-f", format, "pipe:1"])
        .output()
        .await
        .expect("run ffmpeg");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// The length of `data` in seconds, as ffprobe reads it.
pub(crate) async fn seconds(data: &[u8]) -> f64 {
    let file = tempfile::NamedTempFile::new().unwrap();
    tokio::fs::write(file.path(), data).await.unwrap();
    audio::get_duration(file.path()).await.unwrap() as f64 / 1000.0
}

async fn add_show(state: &Arc<AppState>, id: i64) {
    sqlx::query("INSERT INTO shows (id, title, date) VALUES (?, 'Night Shift', '2026-06-01')")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
}

async fn row(state: &Arc<AppState>, id: i64, version: &str) -> Option<models::RecordingVersion> {
    db::get_recording_version(&state.db, id, version)
        .await
        .unwrap()
}

/// Recording files and segment dirs left in `dir`.
fn leftovers(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("recording_"))
        .collect();
    names.sort();
    names
}

async fn json_body(response: axum::response::Response) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap()).unwrap()
}

// ── Live shows: the stream WebSocket, the recorder and the stop ────────────

/// The real stream WebSocket with a fake R2, an admin and show `id`.
async fn live_setup(id: i64) -> (Arc<AppState>, tempfile::TempDir, SocketAddr, FakeR2, i64) {
    let (r2, endpoint) = FakeR2::serve().await;
    let (state, temp, addr) = serve_stream_socket_with(json!({
        "stream_output": "icecast", "icecast_url": "pipe:1", "icecast_test_url": "pipe:1",
        "r2_endpoint": endpoint,
    }))
    .await;
    let admin = add_user(&state, "admin", "admin").await;
    add_show(&state, id).await;
    (state, temp, addr, r2, admin)
}

/// Sends `secs` seconds of WebM/Opus in chunks, as the panel's recorder does.
async fn send_audio(producer: &mut Producer, secs: u32) {
    let webm = tone(secs, &["-c:a", "libopus", "-b:a", "32k"], "webm").await;
    for chunk in webm.chunks(16 * 1024) {
        producer
            .send(WsMessage::Binary(chunk.to_vec()))
            .await
            .unwrap();
    }
}

/// Waits until the server has taken every chunk sent so far: it answers a
/// ping only after the frames before it.
async fn received(producer: &mut Producer) {
    producer
        .send(WsMessage::Text("ping:1".into()))
        .await
        .unwrap();
    let pong = async {
        while let Some(Ok(message)) = producer.next().await {
            if matches!(message, WsMessage::Text(ref text) if text.starts_with("pong:")) {
                return;
            }
        }
        panic!("socket closed before the pong");
    };
    tokio::time::timeout(Duration::from_secs(30), pong)
        .await
        .expect("no pong");
}

/// Ends the episode as the panel's Stop does. The server closes the socket
/// after the finalize, so this returns once the recording is stored.
async fn stop(mut producer: Producer) {
    producer.send(WsMessage::Text("stop".into())).await.unwrap();
    let drained = async { while let Some(Ok(_)) = producer.next().await {} };
    tokio::time::timeout(Duration::from_secs(120), drained)
        .await
        .expect("server kept the socket open after stop");
}

/// Start segment and length in seconds of each stored part of show `id`. Each
/// one must be in R2 with the size and the audio the database names.
async fn parts(state: &Arc<AppState>, r2: &FakeR2, id: i64) -> Vec<(i64, i64)> {
    let rows: Vec<(i64, i64, String, i64)> = sqlx::query_as(
        "SELECT first_segment, duration_ms, key, size_bytes FROM recording_parts \
         WHERE show_id = ? ORDER BY version, first_segment",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .unwrap();
    rows.into_iter()
        .map(|(first, ms, key, size)| {
            let data = r2.object(state, &key).expect("the part in R2");
            assert_eq!(data.len() as i64, size);
            assert_eq!((audio::ts_audio_seconds(&data) * 1000.0).round() as i64, ms);
            (first, (ms as f64 / 1000.0).round() as i64)
        })
        .collect()
}

/// The version and file of the running recording.
async fn session(state: &Arc<AppState>) -> (String, PathBuf) {
    let manager = state.recording_manager.lock().await;
    (
        manager.get_status().version.unwrap(),
        manager.get_temp_file_path().unwrap(),
    )
}

/// The main path: a live show sends WebM/Opus chunks and stops. The real
/// recorder, join, R2 upload and mp3 transcode leave the raw recording, its
/// markers, a row and the archive mp3, and nothing on disk.
#[tokio::test]
async fn a_stopped_live_show_lands_in_r2_and_the_shows_archive() {
    let (state, temp, addr, r2, admin) = live_setup(31).await;
    let mut producer = connect_producer(&state, addr, admin, "show_id=31").await;
    let (version, _) = session(&state).await;
    send_audio(&mut producer, SHOW_SECS).await;

    // The panel marks a track while the show runs.
    let marker = recording_marker_handler(
        State(state.clone()),
        headers(&state, admin).await,
        Json(AddMarkerRequest {
            artist_id: 1,
            track_type: "track1".to_string(),
            track_key: TRACK_KEY.to_string(),
            duration_ms: 3000,
            offset_ms: 2000,
            volume: 100,
        }),
    )
    .await
    .into_response();
    assert_eq!(marker.status(), StatusCode::OK);
    let status = json_body(
        recording_status_handler(State(state.clone()))
            .await
            .into_response(),
    )
    .await;
    assert_eq!(status["active"], true);
    assert_eq!(status["show_id"], 31);
    assert_eq!(status["marker_count"], 1);

    stop(producer).await;

    let row = row(&state, 31, &version).await.expect("a recording row");
    assert_eq!(row.status, "raw", "{:?}", row.error_message);
    assert_eq!(row.marker_count, 1);
    let ms = row.duration_ms.unwrap();
    assert!((64_000..=66_500).contains(&ms), "duration {ms} ms");

    let raw = r2
        .object(&state, &format!("recordings/31/{version}/raw.webm"))
        .expect("the raw recording in R2");
    assert!((seconds(&raw).await - SHOW_SECS as f64).abs() < 1.5);
    let markers: Value = serde_json::from_slice(
        &r2.object(&state, &format!("recordings/31/{version}/markers.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(markers[0]["track_key"], TRACK_KEY);
    assert_eq!(markers[0]["offset_ms"], 2000);

    let archive_key = row.archive_key.expect("the archive key on the row");
    assert!(archive_key.starts_with("shows/"), "{archive_key}");
    let mp3 = r2
        .object_in(&state.config.r2_shows_bucket_name, &archive_key)
        .expect("the archive mp3");
    assert!(mp3.starts_with(b"ID3"), "an mp3 file");
    assert!((seconds(&mp3).await - SHOW_SECS as f64).abs() < 1.5);

    assert_eq!(parts(&state, &r2, 31).await, [(0, SHOW_SECS as i64)]);
    assert_eq!(leftovers(temp.path()), Vec::<String>::new());
}

/// The host reloads the page in the middle: the recorder starts again in the
/// same recording. Both stretches are kept as parts.
#[tokio::test]
async fn a_page_reload_keeps_both_parts_in_r2() {
    let (state, temp, addr, r2, admin) = live_setup(41).await;
    let mut before = connect_producer(&state, addr, admin, "show_id=41").await;
    let (version, _) = session(&state).await;
    before
        .send(WsMessage::Text("stream:a".into()))
        .await
        .unwrap();
    send_audio(&mut before, 35).await;
    received(&mut before).await;
    drop(before);

    let mut after = connect_producer(&state, addr, admin, "show_id=41").await;
    after
        .send(WsMessage::Text("stream:b".into()))
        .await
        .unwrap();
    send_audio(&mut after, 45).await;
    received(&mut after).await;
    stop(after).await;

    assert_eq!(parts(&state, &r2, 41).await, [(0, 35), (4, 45)]);
    assert_eq!(
        r2.keys_in(&state.config.r2_bucket_name, "recordings/41/parts/"),
        [
            format!("recordings/41/parts/{version}_00000.ts"),
            format!("recordings/41/parts/{version}_00004.ts")
        ],
        "next to each other in one folder"
    );
    assert!(
        recording_parts::waits_for_pick(&state, &show(&state, 41).await)
            .await
            .unwrap(),
        "nothing goes to SoundCloud before the host picks"
    );
    let row = row(&state, 41, &version).await.expect("a recording row");
    assert_eq!(row.status, "raw", "{:?}", row.error_message);
    let ms = row.duration_ms.unwrap();
    assert!(ms.abs_diff(80_000) < 1_500, "duration {ms} ms");
    assert_eq!(leftovers(temp.path()), Vec::<String>::new());
}

/// R2 takes the recording but not its part. The segments stay on disk until
/// the next boot has stored the part.
#[tokio::test]
async fn a_part_that_r2_refused_keeps_its_segments_until_the_next_boot() {
    let (state, temp, addr, r2, admin) = live_setup(42).await;
    let mut producer = connect_producer(&state, addr, admin, "show_id=42").await;
    let (version, artifact) = session(&state).await;
    let key = format!("recordings/42/parts/{version}_00000.ts");
    r2.refuse_writes_to(&state, Some(&key));
    send_audio(&mut producer, SHOW_SECS).await;
    stop(producer).await;

    let saved = row(&state, 42, &version).await.expect("a recording row");
    assert_eq!(saved.status, "raw", "{:?}", saved.error_message);
    assert_eq!(parts(&state, &r2, 42).await, []);
    let seg_dir = artifact.with_extension("segs");
    assert!(stream_bridge::list_segments(&seg_dir).await.unwrap().len() >= 6);

    r2.refuse_writes_to(&state, None);
    let counts = recording::recover_once(&state, temp.path(), Duration::ZERO).await;

    assert_eq!((counts.skipped, counts.recovered), (1, 0), "no second row");
    assert_eq!(parts(&state, &r2, 42).await, [(0, SHOW_SECS as i64)]);
    assert_eq!(leftovers(temp.path()), Vec::<String>::new());
}

/// The API restarts during a live show (ticket 1098): the old process left
/// its recorder's segments and the empty file of the session start. Boot
/// recovery leaves them to the producer, which reconnects and goes on in the
/// same version. Stop then saves one recording with the audio from before
/// and after the restart.
#[tokio::test]
async fn an_api_restart_mid_show_keeps_one_recording() {
    const BEFORE_SECS: u32 = 30;
    let (state, temp, addr, r2, admin) = live_setup(34).await;
    // What the killed recorder wrote, as it writes it.
    let artifact = temp.path().join(format!("recording_34_{VERSION}.webm"));
    let seg_dir = artifact.with_extension("segs");
    std::fs::create_dir(&seg_dir).unwrap();
    let status = tokio::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
        .arg(format!(
            "sine=frequency=440:sample_rate=48000:duration={BEFORE_SECS}"
        ))
        .args(["-ac", "2", "-c:a", "aac", "-b:a", "192k"])
        .args(["-f", "segment", "-segment_time", "10"])
        .args(["-segment_format", "mpegts", "-reset_timestamps", "1"])
        .arg(seg_dir.join("seg_%05d.ts"))
        .status()
        .await
        .unwrap();
    assert!(status.success());
    // The kill can leave the segment it was writing empty.
    std::fs::write(seg_dir.join("seg_00003.ts"), b"").unwrap();
    std::fs::write(&artifact, b"").unwrap();

    let counts = recording::recover_once(&state, temp.path(), FINALIZE_GRACE).await;
    assert_eq!(counts.deferred, 1);

    let mut producer = connect_producer(&state, addr, admin, "show_id=34").await;
    assert_eq!(
        session(&state).await.0,
        VERSION,
        "the producer goes on in it"
    );
    send_audio(&mut producer, SHOW_SECS).await;
    received(&mut producer).await;
    stop(producer).await;

    let rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM recording_versions WHERE show_id = 34")
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(rows, 1, "one recording");
    let row = row(&state, 34, VERSION).await.expect("the cut-off version");
    assert_eq!(row.status, "raw", "{:?}", row.error_message);
    let total = (BEFORE_SECS + SHOW_SECS) as f64;
    let mp3 = r2
        .object_in(
            &state.config.r2_shows_bucket_name,
            &row.archive_key.expect("published"),
        )
        .unwrap();
    assert!(
        (seconds(&mp3).await - total).abs() < 2.0,
        "the archive has the audio from before and after the restart"
    );
    assert_eq!(
        parts(&state, &r2, 34).await,
        [(0, BEFORE_SECS as i64), (4, SHOW_SECS as i64)]
    );
    assert_eq!(leftovers(temp.path()), Vec::<String>::new());

    // The pass after the grace finds nothing left to do.
    let counts = recording::recover_once(&state, temp.path(), Duration::ZERO).await;
    assert_eq!(counts, Default::default());
}

/// The join ffmpeg fails at stop (a directory blocks its output file). The
/// finalize marks the row failed, keeps the segments and stores the markers and
/// a finalize note that no audio was lost. The next boot joins the segments
/// again and, with that note, publishes the show.
#[tokio::test]
async fn a_failed_join_keeps_the_segments_and_the_next_boot_publishes_them() {
    let (state, temp, addr, r2, admin) = live_setup(32).await;
    let mut producer = connect_producer(&state, addr, admin, "show_id=32").await;
    let (version, artifact) = session(&state).await;
    send_audio(&mut producer, SHOW_SECS).await;
    let _ = tokio::fs::remove_file(&artifact).await;
    tokio::fs::create_dir(&artifact).await.unwrap();

    stop(producer).await;

    let failed = row(&state, 32, &version).await.expect("a failed row");
    assert_eq!((failed.status.as_str(), failed.raw_key), ("failed", None));
    let prefix = format!("recordings/32/{version}/");
    let note: Value = serde_json::from_slice(
        &r2.object(&state, &format!("{prefix}finalize.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(note, json!({ "write_failure": null }));
    assert_eq!(
        r2.keys_in(&state.config.r2_bucket_name, "recordings/32/"),
        [
            format!("{prefix}finalize.json"),
            format!("{prefix}markers.json"),
            format!("recordings/32/parts/{version}_00000.ts")
        ],
        "the part is safe, no raw upload"
    );
    let seg_dir = artifact.with_extension("segs");
    let segments = std::fs::read_dir(&seg_dir)
        .unwrap()
        .filter(|entry| stream_bridge::is_segment_file(&entry.as_ref().unwrap().path()))
        .count();
    assert!(segments >= 6, "{segments} segments kept");

    // The disk is fixed and the server restarts.
    tokio::fs::remove_dir(&artifact).await.unwrap();
    recording::recover_orphaned_recordings(&state, temp.path()).await;

    let row = row(&state, 32, &version)
        .await
        .expect("recovery writes the row");
    assert_eq!(row.status, "raw", "{:?}", row.error_message);
    let mp3 = r2
        .object_in(
            &state.config.r2_shows_bucket_name,
            &row.archive_key.expect("published"),
        )
        .unwrap();
    assert!((seconds(&mp3).await - SHOW_SECS as f64).abs() < 1.5);
    assert_eq!(leftovers(temp.path()), Vec::<String>::new());
}

/// Show 86 (2026-12-27): the joined file held 36 minutes of a 3:19 h show, and
/// went to the archive and SoundCloud as the whole show, while the segments
/// were deleted. A join that is too short keeps every segment, marks the
/// recording failed and publishes nothing.
#[tokio::test]
async fn a_join_that_is_too_short_keeps_all_segments_and_publishes_nothing() {
    let (state, temp, addr, r2, admin) = live_setup(86).await;
    let mut producer = connect_producer(&state, addr, admin, "show_id=86&record=false").await;
    let start = recording_start_handler(
        State(state.clone()),
        headers(&state, admin).await,
        Json(StartRecordingRequest { show_id: 86 }),
    )
    .await
    .into_response();
    assert_eq!(start.status(), StatusCode::OK);
    let (version, artifact) = session(&state).await;
    let seg_dir = artifact.with_extension("segs");
    received(&mut producer).await;
    stream_bridge::tests::short_join_segments(&seg_dir).await;
    let segments = stream_bridge::list_segments(&seg_dir).await.unwrap();

    stop(producer).await;

    let row = row(&state, 86, &version).await.expect("a failed row");
    assert_eq!(row.status, "failed");
    assert_eq!((row.raw_key, row.archive_key), (None, None));
    let kept = stream_bridge::list_segments(&seg_dir).await.unwrap();
    assert!(segments.iter().all(|segment| kept.contains(segment)));
    assert!(r2
        .object(&state, &format!("recordings/86/{version}/raw.webm"))
        .is_none());
    assert_eq!(
        r2.keys_in(&state.config.r2_shows_bucket_name, ""),
        Vec::<String>::new(),
        "nothing in the archive"
    );

    // The next boot does not publish the short join either.
    recording::recover_orphaned_recordings(&state, temp.path()).await;
    let row = crate::recording_tests::row(&state, 86, &version)
        .await
        .unwrap();
    assert_eq!((row.status.as_str(), row.raw_key), ("failed", None));
    assert_eq!(stream_bridge::list_segments(&seg_dir).await.unwrap(), kept);
}

/// R2 refuses writes when the show is stopped. The joined file stays on disk
/// and no row is written. R2 cannot take a finalize note either, so the next
/// boot uploads the file as possibly incomplete: failed, not published. The
/// admin's re-export then publishes it, stores the archive key and clears
/// the failure.
#[tokio::test]
async fn with_r2_down_at_stop_the_recording_waits_for_recovery_and_re_export() {
    let (state, temp, addr, r2, admin) = live_setup(33).await;
    // The show streams unrecorded; the admin starts the recording by hand.
    let mut producer = connect_producer(&state, addr, admin, "show_id=33&record=false").await;
    let start = recording_start_handler(
        State(state.clone()),
        headers(&state, admin).await,
        Json(StartRecordingRequest { show_id: 33 }),
    )
    .await
    .into_response();
    assert_eq!(start.status(), StatusCode::OK);
    let (version, artifact) = session(&state).await;
    send_audio(&mut producer, SHOW_SECS).await;
    received(&mut producer).await;

    r2.refuse_writes(true);
    let stopped = recording_stop_handler(State(state.clone()), headers(&state, admin).await)
        .await
        .into_response();

    assert_eq!(stopped.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert!(row(&state, 33, &version).await.is_none(), "no row");
    let size = std::fs::metadata(&artifact)
        .expect("the joined file stays")
        .len();
    assert!(size > 0);
    assert!(artifact.with_extension("segs").exists(), "the only copy");
    assert!(r2
        .keys_in(&state.config.r2_bucket_name, "recordings/33/")
        .is_empty());
    stop(producer).await;

    // R2 is back and the server restarts.
    r2.refuse_writes(false);
    recording::recover_orphaned_recordings(&state, temp.path()).await;

    let recovered = row(&state, 33, &version)
        .await
        .expect("recovery writes the row");
    assert_eq!(recovered.status, "failed");
    assert!(
        recovered
            .error_message
            .as_deref()
            .unwrap()
            .contains("without a finalize note"),
        "{:?}",
        recovered.error_message
    );
    assert_eq!(
        recovered.archive_key, None,
        "a failed recording is not published"
    );
    let raw_key = format!("recordings/33/{version}/raw.webm");
    assert_eq!(r2.object(&state, &raw_key).unwrap().len() as u64, size);
    assert_eq!(leftovers(temp.path()), Vec::<String>::new());

    let reexport = reexport_recording_handler(
        State(state.clone()),
        headers(&state, admin).await,
        UrlPath(33),
        None,
    )
    .await
    .into_response();

    assert_eq!(reexport.status(), StatusCode::OK);
    let archive_key = json_body(reexport).await["archive_key"]
        .as_str()
        .unwrap()
        .to_string();
    let row = row(&state, 33, &version).await.unwrap();
    assert_eq!(row.status, "raw");
    assert_eq!(row.archive_key.as_deref(), Some(archive_key.as_str()));
    let mp3 = r2
        .object_in(&state.config.r2_shows_bucket_name, &archive_key)
        .unwrap();
    assert!((seconds(&mp3).await - SHOW_SECS as f64).abs() < 1.5);
}

// ── Finalize: the merge of the raw recording with its tracks ────────────────

/// The real finalize WebSocket with a fake R2, an admin, show `id` and a
/// row for its recording.
async fn finalize_setup(id: i64) -> (Arc<AppState>, tempfile::TempDir, SocketAddr, FakeR2, i64) {
    let (r2, endpoint) = FakeR2::serve().await;
    let (state, temp) = state_with(json!({ "r2_endpoint": endpoint })).await;
    let router = Router::new()
        .route(
            "/ws/recording/finalize",
            get(recording::finalize_ws_handler),
        )
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let admin = add_user(&state, "admin", "admin").await;
    add_show(&state, id).await;
    db::create_recording_version(&state.db, id, VERSION, &raw_key(id), &markers_key(id), 1)
        .await
        .unwrap();
    // The finalize works in the server's own dir; an aborted earlier test
    // run may have left this show's files there.
    let _ = tokio::fs::remove_dir_all(session_dir(id)).await;
    (state, temp, addr, r2, admin)
}

fn raw_key(id: i64) -> String {
    format!("recordings/{id}/{VERSION}/raw.webm")
}

fn markers_key(id: i64) -> String {
    format!("recordings/{id}/{VERSION}/markers.json")
}

fn final_key(id: i64) -> String {
    format!("recordings/{id}/{VERSION}/final.mp3")
}

fn checkpoint_key(id: i64) -> String {
    format!("recordings/{id}/{VERSION}/checkpoint.json")
}

fn session_dir(id: i64) -> PathBuf {
    PathBuf::from("./data/finalize-temp").join(format!("{id}_{VERSION}"))
}

/// Stores an 8 s raw recording (MPEG-TS, as the recorder's join writes it),
/// `track` and a marker that plays the track for 3 s from second 2.
async fn seed(state: &Arc<AppState>, r2: &FakeR2, id: i64, track: &[u8]) {
    let raw = tone(8, &["-c:a", "aac", "-b:a", "128k"], "mpegts").await;
    r2.insert(state, &raw_key(id), &raw);
    r2.insert(state, TRACK_KEY, track);
    let markers = json!([{
        "offset_ms": 2000, "duration_ms": 3000, "artist_id": 1,
        "track_type": "track1", "track_key": TRACK_KEY, "volume": 100
    }]);
    r2.insert(state, &markers_key(id), markers.to_string().as_bytes());
}

/// Runs the finalize WebSocket to its end and returns its progress messages.
async fn finalize(state: &Arc<AppState>, addr: SocketAddr, admin: i64, id: i64) -> Vec<Value> {
    let mut request = format!("ws://{addr}/ws/recording/finalize?show_id={id}&version={VERSION}")
        .into_client_request()
        .unwrap();
    request.headers_mut().extend(headers(state, admin).await);
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let mut messages = Vec::new();
    let read = async {
        while let Some(Ok(message)) = socket.next().await {
            if let WsMessage::Text(text) = message {
                messages.push(serde_json::from_str(&text).unwrap());
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), read)
        .await
        .expect("the finalize did not end");
    messages
}

fn checkpoint(state: &Arc<AppState>, r2: &FakeR2, id: i64) -> Value {
    serde_json::from_slice(&r2.object(state, &checkpoint_key(id)).expect("a checkpoint")).unwrap()
}

/// A finalize stops after the merge (R2 refuses the final.mp3 upload, as if
/// the server died before it). The row is failed and the checkpoint keeps
/// what is done. The next run resumes: it reuses the downloaded raw recording
/// and the merged mp3, uploads that mp3 and marks the row finalized.
#[tokio::test]
async fn an_interrupted_finalize_resumes_from_its_checkpoint() {
    let id = 41;
    let (state, _temp, addr, r2, admin) = finalize_setup(id).await;
    let track = tone(4, &["-c:a", "libmp3lame", "-b:a", "128k"], "mp3").await;
    seed(&state, &r2, id, &track).await;
    r2.refuse_writes_to(&state, Some(&final_key(id)));

    let first = finalize(&state, addr, admin, id).await;

    assert_eq!(first.last().unwrap()["phase"], "error", "{first:?}");
    let failed = row(&state, id, VERSION).await.unwrap();
    assert_eq!(failed.status, "failed");
    assert!(
        failed
            .error_message
            .as_deref()
            .unwrap()
            .contains("final.mp3"),
        "{:?}",
        failed.error_message
    );
    let saved = checkpoint(&state, &r2, id);
    assert_eq!(saved["phase"], "uploading");
    assert_eq!(saved["raw_downloaded"], true);
    assert_eq!(saved["merge_complete"], true);
    let merged = tokio::fs::read(session_dir(id).join("final.mp3"))
        .await
        .unwrap();
    // The raw recording is 8 s; the track ends at second 5, inside it.
    assert!((seconds(&merged).await - 8.0).abs() < 0.5);

    r2.refuse_writes_to(&state, None);
    let second = finalize(&state, addr, admin, id).await;

    assert_eq!(second[0]["resumed"], true, "{second:?}");
    let details: Vec<&str> = second
        .iter()
        .map(|message| message["detail"].as_str().unwrap())
        .collect();
    assert!(details.contains(&"Raw recording cached"), "{details:?}");
    assert!(details.contains(&"Merge cached"), "{details:?}");
    assert_eq!(second.last().unwrap()["phase"], "complete");
    assert_eq!(
        r2.object(&state, &final_key(id)).unwrap(),
        merged,
        "the first run's merge"
    );
    assert_eq!(r2.count(&state, "GET", &raw_key(id)), 1, "one raw download");
    assert_eq!(r2.count(&state, "GET", TRACK_KEY), 1, "one track download");
    let finalized = row(&state, id, VERSION).await.unwrap();
    assert_eq!(finalized.status, "finalized");
    assert_eq!(finalized.final_key, Some(final_key(id)));
    assert!(
        r2.object(&state, &checkpoint_key(id)).is_none(),
        "no checkpoint"
    );
    assert!(!session_dir(id).exists(), "no local files");
}

/// The merge ffmpeg fails (the track is not audio). The finalize ends with
/// an error, the row is failed with ffmpeg's reason, and the raw recording
/// stays in R2 and on disk, with a checkpoint at the merge.
#[tokio::test]
async fn a_failing_merge_marks_the_row_failed_and_keeps_the_recording() {
    let id = 43;
    let (state, _temp, addr, r2, admin) = finalize_setup(id).await;
    seed(&state, &r2, id, b"not audio").await;
    let raw = r2.object(&state, &raw_key(id)).unwrap();

    let messages = finalize(&state, addr, admin, id).await;

    let last = messages.last().unwrap();
    assert_eq!(last["phase"], "error");
    assert!(
        last["detail"]
            .as_str()
            .unwrap()
            .contains("FFmpeg merge failed"),
        "{last}"
    );
    let failed = row(&state, id, VERSION).await.unwrap();
    assert_eq!(failed.status, "failed");
    assert!(failed
        .error_message
        .as_deref()
        .unwrap()
        .contains("FFmpeg merge failed"));
    assert_eq!(r2.object(&state, &raw_key(id)).unwrap(), raw, "raw kept");
    assert!(r2.object(&state, &final_key(id)).is_none());
    let saved = checkpoint(&state, &r2, id);
    assert_eq!(saved["phase"], "merging");
    assert_eq!(saved["merge_complete"], false);
    assert!(session_dir(id).join("raw.webm").exists(), "kept to resume");

    tokio::fs::remove_dir_all(session_dir(id)).await.unwrap();
}

// ── The parts on the episode page: list, play, edit, use ───────────────────

async fn show(state: &Arc<AppState>, id: i64) -> models::Show {
    sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .unwrap()
}

/// `GET …/recording/parts` as `user`.
async fn get_parts(state: &Arc<AppState>, id: i64, user: i64) -> Value {
    let reply = recording_parts::api_get_parts(
        State(state.clone()),
        UrlPath(id),
        headers(state, user).await,
    )
    .await
    .into_response();
    assert_eq!(reply.status(), StatusCode::OK);
    json_body(reply).await
}

/// "Use this recording" with `parts`.
async fn use_parts(state: &Arc<AppState>, id: i64, user: i64, parts: &[&str]) -> StatusCode {
    recording_parts::api_use_parts(
        State(state.clone()),
        UrlPath(id),
        headers(state, user).await,
        Json(serde_json::from_value(json!({ "parts": parts })).unwrap()),
    )
    .await
    .into_response()
    .status()
}

/// The parts once the join has ended.
async fn joined(state: &Arc<AppState>, id: i64, user: i64) -> Value {
    for _ in 0..240 {
        let view = get_parts(state, id, user).await;
        if view["join"]["status"] != "joining" {
            return view;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("the join did not end");
}

/// Length of what "Upload to SoundCloud" would send.
async fn upload_seconds(state: &Arc<AppState>, r2: &FakeR2, id: i64) -> f64 {
    let upload = recording_edit::prepare_upload(state, &show(state, id).await)
        .await
        .unwrap()
        .unwrap();
    seconds(&r2.object_in(&upload.file.bucket, &upload.file.key).unwrap()).await
}

fn covered(view: &Value) -> Vec<bool> {
    let parts = view["parts"].as_array().unwrap();
    parts.iter().map(|p| p["covered"] == true).collect()
}

/// The first recording of a show is fine, the join of the second one fails.
/// The host sees that it is missing and uses both. Until then nothing may go to
/// SoundCloud by itself.
#[tokio::test]
async fn the_host_uses_both_recordings_after_one_got_lost() {
    let (state, _temp, addr, r2, admin) = live_setup(51).await;
    let mut producer = connect_producer(&state, addr, admin, "show_id=51").await;
    let (first, _) = session(&state).await;
    send_audio(&mut producer, SHOW_SECS).await;
    stop(producer).await;
    assert!(
        !recording_parts::waits_for_pick(&state, &show(&state, 51).await)
            .await
            .unwrap()
    );

    // Versions are named by the second.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let mut producer = connect_producer(&state, addr, admin, "show_id=51").await;
    let (second, artifact) = session(&state).await;
    send_audio(&mut producer, SHOW_SECS + 5).await;
    let _ = tokio::fs::remove_file(&artifact).await;
    tokio::fs::create_dir(&artifact).await.unwrap();
    stop(producer).await;

    let view = get_parts(&state, 51, admin).await;
    let ids = [format!("{first}_00000"), format!("{second}_00000")];
    assert_eq!(
        (&view["join"], &view["picked"]),
        (&Value::Null, &json!(false))
    );
    let listed: Vec<_> = view["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let secs = (p["duration_ms"].as_f64().unwrap() / 1000.0).round();
            (p["id"].as_str().unwrap(), secs)
        })
        .collect();
    assert_eq!(
        listed,
        [
            (ids[0].as_str(), SHOW_SECS as f64),
            (ids[1].as_str(), (SHOW_SECS + 5) as f64)
        ]
    );
    assert_eq!(covered(&view), [true, false]);
    assert!(
        recording_parts::waits_for_pick(&state, &show(&state, 51).await)
            .await
            .unwrap()
    );

    let keys = r2.keys_in(&state.config.r2_bucket_name, "recordings/51/");
    let before: Vec<_> = keys.iter().map(|k| r2.object(&state, k)).collect();
    // The order of the request does not matter, unknown parts do.
    for bad in [&[ids[0].as_str(), "x_00000"][..], &[]] {
        assert_eq!(
            use_parts(&state, 51, admin, bad).await,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        use_parts(&state, 51, admin, &[&ids[1], &ids[0]]).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        use_parts(&state, 51, admin, &[&ids[0]]).await,
        StatusCode::CONFLICT,
        "one join at a time"
    );

    // It is the show recording as soon as it is made.
    let view = joined(&state, 51, admin).await;
    // One recording fades into the next one for 2 s.
    let total = (2 * SHOW_SECS + 5 - 2) as f64;
    assert_eq!(view["join"]["status"], "ready", "{view}");
    assert_eq!(view["picked"], true);
    assert_eq!(covered(&view), [true, true]);
    assert!((upload_seconds(&state, &r2, 51).await - total).abs() < 1.0);
    let picked = show(&state, 51).await;
    assert!(!recording_parts::waits_for_pick(&state, &picked)
        .await
        .unwrap());
    let after: Vec<_> = keys.iter().map(|k| r2.object(&state, k)).collect();
    assert!(before == after, "the recordings are untouched");
    let detail = handlers::api::api_show_detail(
        State(state.clone()),
        UrlPath(51),
        headers(&state, admin).await,
    )
    .await
    .into_response();
    let detail = json_body(detail).await;
    assert_eq!(
        detail["latest_recording"]["id"],
        json!(picked.recording_version_id)
    );
    assert_eq!(detail["latest_recording"]["status"], "raw");

    // Only the first one, and back to both: that file is there already.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(
        use_parts(&state, 51, admin, &[&ids[0]]).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(covered(&joined(&state, 51, admin).await), [true, false]);
    assert_eq!(
        use_parts(&state, 51, admin, &[&ids[0], &ids[1]]).await,
        StatusCode::OK
    );
    assert_eq!(
        show(&state, 51).await.recording_version_id,
        picked.recording_version_id
    );
}

/// A show with a page reload: one saved recording with both parts in it. Each
/// part has its own waveform and its own edit, and the full recording takes the
/// edit.
#[tokio::test]
async fn each_recording_of_a_show_has_its_own_edit() {
    let (state, _temp, _addr, r2, admin) = live_setup(55).await;
    let admin_headers = headers(&state, admin).await;
    let ts = tone(61, &["-c:a", "aac", "-b:a", "64k"], "mpegts").await;
    let ids = [format!("{VERSION}_00000"), format!("{VERSION}_00007")];
    for (id, first, start) in [(&ids[0], 0, "20:00:00"), (&ids[1], 7, "20:01:30")] {
        let key = format!("recordings/55/parts/{id}.ts");
        r2.insert(&state, &key, &ts);
        sqlx::query(
            "INSERT INTO recording_parts (show_id, version, first_segment, started_at, \
                 duration_ms, key, size_bytes) VALUES (55, ?, ?, ?, 61000, ?, 1)",
        )
        .bind(VERSION)
        .bind(first)
        .bind(format!("2026-06-01T{start}.000Z"))
        .bind(&key)
        .execute(&state.db)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO recording_versions (show_id, version, status, archive_key, duration_ms) \
         VALUES (55, ?, 'raw', 'shows/55.mp3', 122000)",
    )
    .bind(VERSION)
    .execute(&state.db)
    .await
    .unwrap();

    // Both are in the saved recording, but with a hard cut between them: they
    // are joined again.
    let both = [ids[0].as_str(), ids[1].as_str()];
    assert_eq!(
        use_parts(&state, 55, admin, &both).await,
        StatusCode::ACCEPTED
    );
    let view = joined(&state, 55, admin).await;
    assert_eq!(
        (&view["join"]["status"], &view["picked"]),
        (&json!("ready"), &json!(true)),
        "{view}"
    );
    assert_eq!(covered(&view), [true, true]);
    let secs = upload_seconds(&state, &r2, 55).await;
    assert!((secs - 120.0).abs() < 0.3, "a 2 s crossfade: {secs}");
    // Versions are named by the second.
    tokio::time::sleep(Duration::from_millis(1100)).await;

    // The waveform of the second one. The browser plays its m4a.
    let query = |part: Option<&str>| {
        axum::extract::Query(recording_edit::FileQuery {
            part: part.map(str::to_string),
        })
    };
    let second = || query(Some(&ids[1]));
    let peaks = loop {
        let reply = recording_edit::api_get_recording_peaks(
            State(state.clone()),
            UrlPath(55),
            second(),
            admin_headers.clone(),
        )
        .await
        .into_response();
        match reply.status() {
            StatusCode::ACCEPTED => tokio::time::sleep(Duration::from_millis(100)).await,
            status => {
                assert_eq!(status, StatusCode::OK);
                break json_body(reply).await;
            }
        }
    };
    assert!((peaks["duration"].as_f64().unwrap() - 61.0).abs() < 0.2);
    let m4a = format!("recordings/55/parts/{}.m4a", ids[1]);
    assert_eq!(&r2.object(&state, &m4a).unwrap()[4..8], b"ftyp");

    let edit = |query| {
        let (state, headers) = (state.clone(), admin_headers.clone());
        async move {
            let reply =
                recording_edit::api_get_recording_edit(State(state), UrlPath(55), query, headers)
                    .await
                    .into_response();
            assert_eq!(reply.status(), StatusCode::OK);
            json_body(reply).await
        }
    };
    let opened = edit(second()).await;
    assert_eq!(
        (&opened["recording"], &opened["status"]),
        (&json!(2), &json!("none"))
    );
    assert!(opened["source"]["url"].as_str().unwrap().contains(&m4a));

    // Cut the second one to 30 s.
    let body = json!({ "start": 10, "end": 40, "gainDb": 0 }).to_string();
    let saved = recording_edit::api_put_recording_edit(
        State(state.clone()),
        UrlPath(55),
        second(),
        admin_headers.clone(),
        body.into(),
    )
    .await
    .into_response();
    assert_eq!(saved.status(), StatusCode::OK);
    let applied = recording_edit::api_apply_recording_edit(
        State(state.clone()),
        UrlPath(55),
        second(),
        admin_headers.clone(),
    )
    .await
    .into_response();
    assert_eq!(applied.status(), StatusCode::ACCEPTED);
    let mut tries = 0;
    let view = loop {
        let view = get_parts(&state, 55, admin).await;
        if view["parts"][1]["edit_status"] != "rendering" {
            break view;
        }
        tries += 1;
        assert!(tries < 240, "the render did not end");
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    assert_eq!(view["parts"][1]["edit_status"], "done", "{view}");
    assert_eq!(view["parts"][1]["edit"]["start"], 10.0);
    assert_eq!(view["parts"][1]["edited_seconds"], 30.0);
    assert_eq!(view["parts"][0]["edit"], Value::Null);
    assert_eq!(edit(query(None)).await["status"], "none");
    let audio = recording_parts::api_get_part_audio(
        State(state.clone()),
        UrlPath((55, ids[1].clone())),
        admin_headers.clone(),
    )
    .await
    .into_response();
    let audio = json_body(audio).await;
    assert!(audio["url"].as_str().unwrap().contains("/edited/"));
    assert!(audio["download_url"]
        .as_str()
        .unwrap()
        .contains("-edited.mp3"));

    // The full recording takes the edit, but not while it is being made.
    let set_status = |status: &'static str| {
        sqlx::query("UPDATE recording_edits SET status = ?")
            .bind(status)
            .execute(&state.db)
    };
    set_status("rendering").await.unwrap();
    assert_eq!(
        use_parts(&state, 55, admin, &both).await,
        StatusCode::CONFLICT
    );
    set_status("done").await.unwrap();
    assert_eq!(
        use_parts(&state, 55, admin, &both).await,
        StatusCode::ACCEPTED
    );
    let view = joined(&state, 55, admin).await;
    assert_eq!(view["join"]["status"], "ready", "{view}");
    let secs = upload_seconds(&state, &r2, 55).await;
    assert!((secs - 89.0).abs() < 0.3, "61 s and 30 s: {secs}");
}

/// A recording from before the parts were kept is one part. It is WebM, so it
/// is encoded once to be played and joined.
#[tokio::test]
async fn an_old_recording_is_one_part_that_plays_and_joins() {
    let (state, _temp, _addr, r2, admin) = live_setup(52).await;
    let raw = tone(SHOW_SECS, &["-c:a", "libopus", "-b:a", "32k"], "webm").await;
    let raw_key = format!("recordings/52/{VERSION}/raw.webm");
    r2.insert(&state, &raw_key, &raw);
    db::create_recording_version(&state.db, 52, VERSION, &raw_key, "m", 0)
        .await
        .unwrap();
    let part = format!("{VERSION}_00000");

    let view = get_parts(&state, 52, admin).await;
    assert_eq!(view["parts"][0]["id"], json!(part));
    assert_eq!(view["parts"][0]["started_at"], "2026-06-01T20:00:00.000Z");

    let audio = recording_parts::api_get_part_audio(
        State(state.clone()),
        UrlPath((52, part.clone())),
        headers(&state, admin).await,
    )
    .await
    .into_response();
    assert_eq!(audio.status(), StatusCode::OK);
    let url = json_body(audio).await["url"].as_str().unwrap().to_string();
    let m4a_key = format!("recordings/52/{VERSION}/raw.m4a");
    assert!(url.contains(&m4a_key), "{url}");
    let m4a = r2.object(&state, &m4a_key).unwrap();
    assert_eq!(&m4a[4..8], b"ftyp", "an mp4 file");
    assert!((seconds(&m4a).await - SHOW_SECS as f64).abs() < 0.5);
    assert_eq!(r2.object(&state, &raw_key).unwrap(), raw);

    assert_eq!(
        use_parts(&state, 52, admin, &[&part]).await,
        StatusCode::ACCEPTED
    );
    let view = joined(&state, 52, admin).await;
    assert_eq!(view["join"]["status"], "ready", "{view}");
    assert!((upload_seconds(&state, &r2, 52).await - SHOW_SECS as f64).abs() < 0.5);
}

/// A join that fails says why and leaves the show recording alone. A join
/// that a restart cut off counts as failed, so the host can try again.
#[tokio::test]
async fn a_failed_or_interrupted_join_can_be_started_again() {
    let (state, _temp, _addr, _r2, admin) = live_setup(53).await;
    // The row is there, its file is not.
    db::create_recording_version(&state.db, 53, VERSION, "recordings/53/gone.webm", "m", 0)
        .await
        .unwrap();
    let part = format!("{VERSION}_00000");
    let error = |view: &Value| view["join"]["error"].as_str().unwrap().to_string();

    assert_eq!(
        use_parts(&state, 53, admin, &[&part]).await,
        StatusCode::ACCEPTED
    );
    let view = joined(&state, 53, admin).await;
    assert_eq!(view["join"]["status"], "failed");
    assert_eq!(view["picked"], false);
    assert!(error(&view).contains("download"), "{view}");

    sqlx::query("UPDATE recording_versions SET status = 'joining' WHERE joined_parts NOT NULL")
        .execute(&state.db)
        .await
        .unwrap();
    db::run_migrations(&state.db).await.unwrap();
    let view = get_parts(&state, 53, admin).await;
    assert_eq!(view["join"]["status"], "failed");
    assert!(error(&view).contains("restarted"), "{view}");

    // Versions are named by the second.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(
        use_parts(&state, 53, admin, &[&part]).await,
        StatusCode::ACCEPTED
    );
}

/// Only who may edit the episode sees, plays, edits and uses its parts.
#[tokio::test]
async fn the_parts_are_only_for_the_hosts_of_the_show_and_admins() {
    let (state, _temp, _addr, _r2, _admin) = live_setup(54).await;
    let host = add_user(&state, "host", "host").await;
    let other = add_user(&state, "other", "host").await;
    sqlx::query("UPDATE shows SET host_user_id = ? WHERE id = 54")
        .bind(host)
        .execute(&state.db)
        .await
        .unwrap();
    db::create_recording_version(&state.db, 54, VERSION, "recordings/54/gone.webm", "m", 0)
        .await
        .unwrap();

    for (user, list, change) in [
        (
            HeaderMap::new(),
            StatusCode::UNAUTHORIZED,
            StatusCode::UNAUTHORIZED,
        ),
        (
            headers(&state, other).await,
            StatusCode::FORBIDDEN,
            StatusCode::FORBIDDEN,
        ),
        // The host gets in; these requests name nothing that exists.
        (
            headers(&state, host).await,
            StatusCode::OK,
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let s = || State(state.clone());
        let parts = recording_parts::api_get_parts(s(), UrlPath(54), user.clone()).await;
        assert_eq!(parts.into_response().status(), list);
        let audio = recording_parts::api_get_part_audio(
            s(),
            UrlPath((54, "nope".to_string())),
            user.clone(),
        )
        .await
        .into_response()
        .status();
        let missing = change == StatusCode::BAD_REQUEST;
        assert_eq!(
            audio,
            if missing {
                StatusCode::NOT_FOUND
            } else {
                change
            }
        );
        let query = || {
            axum::extract::Query(recording_edit::FileQuery {
                part: Some("nope".to_string()),
            })
        };
        let edit =
            recording_edit::api_get_recording_edit(s(), UrlPath(54), query(), user.clone()).await;
        assert_eq!(edit.into_response().status(), audio);
        let peaks =
            recording_edit::api_get_recording_peaks(s(), UrlPath(54), query(), user.clone()).await;
        assert_eq!(peaks.into_response().status(), audio);
        let used = recording_parts::api_use_parts(
            s(),
            UrlPath(54),
            user,
            Json(serde_json::from_value(json!({ "parts": ["nope"] })).unwrap()),
        )
        .await;
        assert_eq!(used.into_response().status(), change);
    }
}

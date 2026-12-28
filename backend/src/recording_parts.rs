//! The parts of a show recording, kept in R2 for good.
//!
//! The recorder writes 10 s segments. A part is a run of segments without a
//! gap: a page reload, an API restart or lost audio starts a new one. Each part
//! is stored as the recorder wrote it, before its segments leave the disk, and
//! nothing deletes it in R2. So a bad join or a bad upload never costs audio.

use std::collections::BTreeMap;
use std::path::{Path as FsPath, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, NaiveDateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::handlers::api::require_show_editor;
use crate::handlers::recording::{
    upload_artifact_and_record, Markers, R2Store, RecordingStore, MIN_RECORDING_SECS,
};
use crate::recording_edit::{self, ffmpeg_error, job_dir, PartEdit, Source, FFMPEG_TIMEOUT};
use crate::{audio, db, models, storage, stream_bridge, AppError, AppState, Result};

/// Less missing audio than this between two segments is no gap.
const GAP_SECS: f64 = 1.0;

pub async fn migrate(pool: &sqlx::SqlitePool) -> std::result::Result<(), sqlx::Error> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS recording_parts (
            show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
            -- The recording it belongs to, as in recording_versions.
            version TEXT NOT NULL,
            first_segment INTEGER NOT NULL,
            started_at TEXT NOT NULL,
            duration_ms INTEGER NOT NULL,
            key TEXT NOT NULL,
            size_bytes INTEGER NOT NULL,
            PRIMARY KEY (show_id, version, first_segment)
        )",
    )
    .execute(pool)
    .await?;
    // A join does not survive a restart; its parts are still there.
    sqlx::query(
        "UPDATE recording_versions SET status = 'failed', \
             error_message = 'The server restarted while it made the recording. Try again.' \
         WHERE joined_parts IS NOT NULL AND status != 'failed' AND archive_key IS NULL",
    )
    .execute(pool)
    .await?;
    Ok(())
}

// ============================================================================
// From segments to parts
// ============================================================================

/// Name of the list a recorder process writes next to its segments: its first
/// segment and when it started. ffmpeg adds a line `file,start,end` for each
/// finished segment, in seconds since that start.
pub(crate) fn run_list_name(first_segment: usize, started_at: DateTime<Utc>) -> String {
    format!(
        "run_{first_segment:05}_{}.csv",
        started_at.timestamp_millis()
    )
}

/// One recorder process, from its list.
struct Run {
    first: u32,
    started_at: DateTime<Utc>,
    /// Start and end of its finished segments.
    times: BTreeMap<u32, (f64, f64)>,
}

/// Segments that follow each other without a gap.
#[derive(Debug, PartialEq)]
struct Stretch {
    first: u32,
    started_at: DateTime<Utc>,
    seconds: f64,
    files: Vec<PathBuf>,
}

fn segment_number(name: &str) -> Option<u32> {
    name.strip_prefix("seg_")?.strip_suffix(".ts")?.parse().ok()
}

fn parse_run(name: &str, list: &str) -> Option<Run> {
    let (first, millis) = name
        .strip_prefix("run_")?
        .strip_suffix(".csv")?
        .split_once('_')?;
    // A killed recorder can leave the last line cut off: skip it.
    let times = list.lines().filter_map(|line| {
        let mut fields = line.split(',');
        let name = fields.next()?.rsplit('/').next()?;
        let (start, end) = (fields.next()?, fields.next()?);
        Some((
            segment_number(name)?,
            (start.parse().ok()?, end.parse().ok()?),
        ))
    });
    Some(Run {
        first: first.parse().ok()?,
        started_at: DateTime::from_timestamp_millis(millis.parse().ok()?)?,
        times: times.collect(),
    })
}

/// When the recording `version` started: its name is that time.
pub(crate) fn version_start(version: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(version, "%Y-%m-%dT%H-%M-%S")
        .ok()
        .map(|start| start.and_utc())
}

/// Read a segment without the cut-off packet a killed recorder can leave.
async fn read_segment(path: &FsPath) -> std::io::Result<Vec<u8>> {
    let mut data = tokio::fs::read(path).await?;
    data.truncate(data.len() - data.len() % audio::TS_PACKET);
    Ok(data)
}

/// The stretches of the segments in `seg_dir`, in order. Segments without any
/// audio stay with their neighbours; a stretch of only those is left out.
async fn stretches(seg_dir: &FsPath, version: &str) -> std::io::Result<Vec<Stretch>> {
    let mut runs = Vec::new();
    let mut entries = tokio::fs::read_dir(seg_dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("run_") {
            let list = tokio::fs::read_to_string(entry.path()).await?;
            runs.extend(parse_run(&name, &list));
        }
    }
    // Segments from before the lists existed count as one run.
    runs.push(Run {
        first: 0,
        started_at: version_start(version).unwrap_or_default(),
        times: BTreeMap::new(),
    });
    runs.sort_by_key(|run| (run.first, run.started_at));

    let mut stretches: Vec<Stretch> = Vec::new();
    // The run of the last segment and where that segment ended in it.
    let mut last: Option<(DateTime<Utc>, f64)> = None;
    for path in stream_bridge::list_segments(seg_dir).await? {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let Some(number) = segment_number(&name) else {
            continue;
        };
        let seconds = audio::ts_audio_seconds(&read_segment(&path).await?);
        // The last run that starts at or before it. Runs that share a first
        // segment: only the newest one wrote it.
        let run = &runs[runs.partition_point(|run| run.first <= number) - 1];
        let follows = last
            .filter(|(started_at, _)| *started_at == run.started_at)
            .map(|(_, end)| end);
        // A segment that was not finished is not in the list.
        let (start, end) = run.times.get(&number).copied().unwrap_or_else(|| {
            let start = follows.unwrap_or(0.0);
            (start, start + seconds)
        });
        last = Some((run.started_at, end));
        match stretches.last_mut() {
            Some(stretch) if follows.is_some_and(|end| start - end < GAP_SECS) => {
                stretch.seconds += seconds;
                stretch.files.push(path);
            }
            _ => stretches.push(Stretch {
                first: number,
                started_at: run.started_at
                    + chrono::Duration::milliseconds((start * 1000.0).round() as i64),
                seconds,
                files: vec![path],
            }),
        }
    }
    stretches.retain(|stretch| stretch.seconds > 0.0);
    Ok(stretches)
}

// ============================================================================
// Keeping them
// ============================================================================

/// Store every part in `seg_dir` in R2 and in the database. `Ok` means that R2
/// has confirmed the full size of each part, so the segments may go.
///
/// Runs again after a failure or a restart: a part that R2 has already is not
/// sent again, and a shorter one never replaces it.
pub(crate) async fn keep(
    state: &Arc<AppState>,
    store: &dyn RecordingStore,
    show_id: i64,
    version: &str,
    seg_dir: &FsPath,
) -> Result<()> {
    let read_error = |e| AppError::Internal(format!("Failed to read {:?}: {}", seg_dir, e));
    let stretches = match stretches(seg_dir, version).await {
        // Nothing was recorded, or its segments are gone already.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        result => result.map_err(read_error)?,
    };
    for stretch in &stretches {
        // One folder per show, so its parts sit next to each other in time order.
        let id = part_id(version, stretch.first.into());
        let key = format!("recordings/{show_id}/parts/{id}.ts");
        let mut data = Vec::new();
        for file in &stretch.files {
            data.extend(read_segment(file).await.map_err(read_error)?);
        }
        let size = data.len() as u64;
        if store.size(&key).await?.is_none_or(|stored| stored < size) {
            store.upload_raw(&key, data).await?;
            let stored = store.size(&key).await?;
            if stored != Some(size) {
                return Err(AppError::Storage(format!(
                    "R2 holds {stored:?} bytes of {key}, not {size}"
                )));
            }
        }
        sqlx::query(
            "INSERT INTO recording_parts \
                 (show_id, version, first_segment, started_at, duration_ms, key, size_bytes) \
             VALUES (?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT (show_id, version, first_segment) DO UPDATE SET \
                 duration_ms = excluded.duration_ms, size_bytes = excluded.size_bytes \
             WHERE excluded.size_bytes > recording_parts.size_bytes",
        )
        .bind(show_id)
        .bind(version)
        .bind(stretch.first)
        .bind(
            stretch
                .started_at
                .to_rfc3339_opts(SecondsFormat::Millis, true),
        )
        .bind((stretch.seconds * 1000.0).round() as i64)
        .bind(&key)
        .bind(size as i64)
        .execute(&state.db)
        .await?;
    }
    tracing::info!(
        show_id,
        version,
        parts = stretches.len(),
        "Recording parts are in R2"
    );
    Ok(())
}

/// Remove a segment dir whose parts [`keep`] has stored. It is renamed first,
/// so a crash in the middle never leaves half of the segments to recovery; the
/// daily cleanup removes what stays.
pub(crate) async fn discard(seg_dir: &FsPath) {
    let name = seg_dir.file_stem().unwrap_or_default().to_string_lossy();
    let trash = seg_dir.with_file_name(format!("kept_{name}"));
    let removed = match tokio::fs::rename(seg_dir, &trash).await {
        Ok(()) => tokio::fs::remove_dir_all(&trash).await,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    };
    if let Err(e) = removed {
        tracing::warn!("Failed to remove the segment dir {:?}: {}", seg_dir, e);
    }
}

// ============================================================================
// Which parts there are, and what the show recording holds
// ============================================================================

/// One part, as the episode page shows it.
#[derive(Debug, Clone, Serialize)]
pub struct Part {
    pub id: String,
    /// RFC 3339.
    started_at: String,
    pub duration_ms: Option<i64>,
    /// Whether its audio is in the show recording.
    covered: bool,
    #[serde(flatten)]
    edit: PartEdit,
    #[serde(skip)]
    version: String,
    #[serde(skip)]
    key: String,
}

impl Part {
    /// Where [`make_playable`] puts it: next to the part.
    pub fn playable_key(&self) -> String {
        let stem = self
            .key
            .rsplit_once('.')
            .map_or(&*self.key, |(stem, _)| stem);
        format!("{stem}.m4a")
    }

    /// Too short to be part of the show by itself.
    fn is_short(&self) -> bool {
        self.duration_ms
            .is_some_and(|ms| ms < MIN_RECORDING_SECS as i64 * 1000)
    }

    /// What goes into the full recording: the edited file, else the part.
    fn file_key(&self) -> &str {
        self.edit.edited_key.as_deref().unwrap_or(&self.key)
    }
}

fn part_id(version: &str, first_segment: i64) -> String {
    format!("{version}_{first_segment:05}")
}

/// All parts of the show, in time order. A recording from before the parts were
/// kept is one part: its raw file.
pub async fn list(state: &Arc<AppState>, show: &models::Show) -> Result<Vec<Part>> {
    let rows: Vec<(String, i64, String, i64, String)> = sqlx::query_as(
        "SELECT version, first_segment, started_at, duration_ms, key FROM recording_parts \
         WHERE show_id = ?",
    )
    .bind(show.id)
    .fetch_all(&state.db)
    .await?;
    let mut parts: Vec<Part> = rows
        .into_iter()
        .map(|(version, first, started_at, duration_ms, key)| Part {
            id: part_id(&version, first),
            started_at,
            duration_ms: Some(duration_ms),
            covered: false,
            edit: PartEdit::default(),
            version,
            key,
        })
        .collect();
    for v in db::list_recording_versions(&state.db, show.id).await? {
        let Some(key) = v.raw_key.filter(|_| v.joined_parts.is_none()) else {
            continue;
        };
        if parts.iter().any(|part| part.version == v.version) {
            continue;
        }
        parts.push(Part {
            id: part_id(&v.version, 0),
            started_at: rfc3339(&v.version),
            duration_ms: v.duration_ms,
            covered: false,
            edit: PartEdit::default(),
            version: v.version,
            key,
        });
    }
    parts.sort_by(|a, b| a.started_at.cmp(&b.started_at));
    let mut edits = recording_edit::part_edits(&state.db, show.id).await?;
    for part in &mut parts {
        part.edit = edits.remove(&part.id).unwrap_or_default();
    }

    if let Some(joined) = recording_edit::picked_join(state, show).await? {
        let ids = joined_ids(&joined);
        for part in &mut parts {
            part.covered = ids.contains(&part.id);
        }
        return Ok(parts);
    }
    for v in recording_edit::shown_versions(state, show).await? {
        // A finalize with tracks changes the length, so it is no measure there.
        let length = v.duration_ms.filter(|_| v.status != "finalized");
        let mut end = 0;
        for part in parts.iter_mut().filter(|part| part.version == v.version) {
            end += part.duration_ms.unwrap_or(0);
            part.covered =
                length.is_none_or(|ms| end <= ms + stream_bridge::JOIN_TOLERANCE_MS as i64);
        }
    }
    Ok(parts)
}

/// The part `id` and its number, from 1.
pub async fn find(state: &Arc<AppState>, show: &models::Show, id: &str) -> Result<(usize, Part)> {
    list(state, show)
        .await?
        .into_iter()
        .zip(1..)
        .find(|(part, _)| part.id == id)
        .map(|(part, number)| (number, part))
        .ok_or_else(|| AppError::NotFound("There is no such recording.".to_string()))
}

/// Whether nothing may go out as the whole show by itself: the show has several
/// recordings and the host has not picked yet, or one with real audio is not in
/// the show recording. An admin who finalized a recording has picked it.
pub async fn waits_for_pick(state: &Arc<AppState>, show: &models::Show) -> Result<bool> {
    let parts = list(state, show).await?;
    if parts.iter().any(|part| !part.covered && !part.is_short()) {
        return Ok(true);
    }
    Ok(parts.len() > 1
        && recording_edit::picked_join(state, show).await?.is_none()
        && !recording_edit::shown_versions(state, show)
            .await?
            .iter()
            .any(|v| v.status == "finalized"))
}

fn rfc3339(version: &str) -> String {
    version_start(version)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// One entry of `recording_versions.joined_parts`.
#[derive(Serialize, Deserialize)]
struct Joined {
    id: String,
    /// The file that went in: a new edit makes a new one.
    file: String,
}

/// The parts a joined version was made from.
fn joined_ids(version: &models::RecordingVersion) -> Vec<String> {
    let joined: Vec<Joined> = version
        .joined_parts
        .as_deref()
        .and_then(|parts| serde_json::from_str(parts).ok())
        .unwrap_or_default();
    joined.into_iter().map(|part| part.id).collect()
}

// ============================================================================
// Handlers
// ============================================================================

/// `GET /api/shows/:id/recording/parts` — the parts, whether the host picked
/// the show recording from them, and how the last join went.
pub async fn api_get_parts(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>> {
    let (_user, show) = require_show_editor(&state, &headers, id).await?;
    let picked = recording_edit::picked_join(&state, &show).await?.is_some();
    let versions = db::list_recording_versions(&state.db, id).await?;
    let last = versions
        .iter()
        .filter(|v| v.joined_parts.is_some())
        .max_by_key(|v| v.id);
    let join = last.map(|v| {
        let status = match v.status.as_str() {
            "failed" => "failed",
            // The mp3 comes last.
            _ if v.archive_key.is_none() => "joining",
            _ => "ready",
        };
        json!({ "status": status, "error": v.error_message })
    });
    Ok(Json(
        json!({ "parts": list(&state, &show).await?, "picked": picked, "join": join }),
    ))
}

/// `GET /api/shows/:id/recording/parts/:part/audio` — URLs to play and to
/// download the part: its edited file when there is one.
pub async fn api_get_part_audio(
    State(state): State<Arc<AppState>>,
    Path((id, part)): Path<(i64, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>> {
    let (_user, show) = require_show_editor(&state, &headers, id).await?;
    let (_, part) = find(&state, &show, &part).await?;
    let (key, filename) = match &part.edit.edited_key {
        Some(key) => (key.clone(), format!("{}-edited.mp3", part.id)),
        None => (
            make_playable(&state, &part).await?,
            format!("{}.m4a", part.id),
        ),
    };
    let bucket = &state.config.r2_bucket_name;
    let download = storage::get_download_url(&state, bucket, &key, &filename, 3600).await?;
    let url = storage::get_presigned_url(&state, &key, 3600).await?;
    Ok(Json(json!({ "url": url, "download_url": download })))
}

/// Browsers do not play MPEG-TS, so the first call puts the same audio into an
/// m4a next to the part. Returns its key.
pub async fn make_playable(state: &Arc<AppState>, part: &Part) -> Result<String> {
    let key = part.playable_key();
    let bucket = &state.config.r2_bucket_name;
    if storage::object_size(&state.s3_client, bucket, &key)
        .await?
        .is_some()
    {
        return Ok(key);
    }
    let dir = job_dir("recording_part_audio").await?;
    let made = async {
        let joined = dir.join("joined.ts");
        join_files(state, &[&part.key], &dir, &joined).await?;
        let output = dir.join("part.m4a");
        ffmpeg(
            Command::new("ffmpeg")
                .arg("-i")
                .arg(&joined)
                .args(["-c", "copy", "-movflags", "+faststart"])
                .arg(&output),
        )
        .await?;
        let body = aws_sdk_s3::primitives::ByteStream::from_path(&output)
            .await
            .map_err(|e| AppError::Internal(format!("Failed to open the m4a: {e}")))?;
        state
            .s3_client
            .put_object()
            .bucket(bucket)
            .key(&key)
            .body(body)
            .content_type("audio/mp4")
            .send()
            .await
            .map_err(|e| AppError::Storage(format!("Failed to upload {key}: {e}")))?;
        Ok::<(), AppError>(())
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&dir).await;
    made.map(|()| key)
}

#[derive(Debug, Deserialize)]
pub struct UseBody {
    parts: Vec<String>,
}

/// `POST /api/shows/:id/recording/parts/use` — make the named parts, each with
/// its edit, the show recording: joined in time order into one new file. The
/// parts stay as they are. 200 `ready` when that file is there already, else
/// 202 `joining`; the new file is then picked once it is made.
pub async fn api_use_parts(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<UseBody>,
) -> Result<(StatusCode, Json<serde_json::Value>)> {
    let (_user, mut show) = require_show_editor(&state, &headers, id).await?;
    // From here on `show` is as if nothing was picked: what was recorded.
    show.recording_version_id = None;
    show.recording_source = Some(Source::Show.as_str().to_string());
    let all = list(&state, &show).await?;
    let (parts, left): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|part| body.parts.contains(&part.id));
    if parts.is_empty() || parts.len() != body.parts.len() {
        return Err(AppError::BadRequest(
            "Pick the recordings from the list.".to_string(),
        ));
    }
    if parts
        .iter()
        .any(|part| part.edit.edit_status.as_deref() == Some("rendering"))
    {
        return Err(AppError::Conflict(
            "The edit of a recording is not ready yet. Wait until it is done.".to_string(),
        ));
    }

    // What was recorded may hold this part and nothing else already. Several
    // parts are always joined: what was recorded has no crossfade between them.
    let as_recorded = matches!(&parts[..], [part]
        if part.covered && !part.is_short() && part.edit.edited_key.is_none())
        && !left.iter().any(|part| part.covered || !part.is_short())
        && recording_edit::upload_source(&state, &show)
            .await?
            .is_some_and(|upload| !upload.edited);
    let joined: Vec<_> = parts
        .iter()
        .map(|part| Joined {
            id: part.id.clone(),
            file: part.file_key().to_string(),
        })
        .collect();
    let joined = json!(joined).to_string();
    let made: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM recording_versions WHERE show_id = ? AND joined_parts = ? \
             AND status != 'failed' AND archive_key IS NOT NULL ORDER BY id DESC LIMIT 1",
    )
    .bind(id)
    .bind(&joined)
    .fetch_optional(&state.db)
    .await?;

    // A failed join has nothing that the parts do not have.
    sqlx::query(
        "DELETE FROM recording_versions \
         WHERE show_id = ? AND joined_parts IS NOT NULL AND status = 'failed'",
    )
    .bind(id)
    .execute(&state.db)
    .await?;
    if as_recorded || made.is_some() {
        sqlx::query(
            "UPDATE shows SET recording_version_id = ?, recording_source = 'show' WHERE id = ?",
        )
        .bind(made.filter(|_| !as_recorded))
        .bind(id)
        .execute(&state.db)
        .await?;
        return Ok((StatusCode::OK, Json(json!({ "status": "ready" }))));
    }

    let version = Utc::now().format("%Y-%m-%dT%H-%M-%S").to_string();
    let started = sqlx::query(
        "INSERT INTO recording_versions (show_id, version, status, joined_parts) \
         SELECT ?1, ?2, 'joining', ?3 WHERE NOT EXISTS ( \
             SELECT 1 FROM recording_versions WHERE show_id = ?1 \
                 AND (version = ?2 OR joined_parts IS NOT NULL AND archive_key IS NULL))",
    )
    .bind(id)
    .bind(&version)
    .bind(&joined)
    .execute(&state.db)
    .await?;
    if started.rows_affected() == 0 {
        return Err(AppError::Conflict(
            "The server makes a recording already. Wait until it is done.".to_string(),
        ));
    }
    sqlx::query("UPDATE shows SET recording_source = 'show' WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    let files = parts.iter().map(|part| part.file_key().to_string());
    tokio::spawn(join_task(state, id, version, files.collect()));
    Ok((StatusCode::ACCEPTED, Json(json!({ "status": "joining" }))))
}

// ============================================================================
// Joining
// ============================================================================

/// Join `files` into the version `version` and make it the show recording.
async fn join_task(state: Arc<AppState>, show_id: i64, version: String, files: Vec<String>) {
    let _busy = crate::metrics::busy(crate::metrics::Work::Finalize);
    let result = async {
        let dir = job_dir("recording_parts_join").await?;
        let joined = dir.join("joined");
        let saved = async {
            join_files(&state, &files, &dir, &joined).await?;
            upload_artifact_and_record(
                &state,
                &R2Store(&state),
                show_id,
                &version,
                &joined,
                Markers::Session {
                    json: "[]".to_string(),
                    count: 0,
                },
                None,
            )
            .await
        }
        .await;
        let _ = tokio::fs::remove_dir_all(&dir).await;
        saved?;
        let row = match db::get_recording_version(&state.db, show_id, &version).await? {
            // Its own reason is in the row.
            Some(row) if row.status == "failed" => return Ok(None),
            Some(row) if row.archive_key.is_none() => {
                return Err(AppError::Internal(
                    "The joined file could not be saved as mp3.".to_string(),
                ))
            }
            Some(row) => row,
            None => return Ok(None),
        };
        sqlx::query("UPDATE shows SET recording_version_id = ? WHERE id = ?")
            .bind(row.id)
            .bind(show_id)
            .execute(&state.db)
            .await?;
        Ok(Some(row))
    }
    .await;
    match result {
        Ok(Some(row)) => {
            tracing::info!(
                show_id,
                version = version.as_str(),
                parts = files.len(),
                duration_ms = row.duration_ms,
                "Joined the picked recording parts"
            );
        }
        Ok(None) => {}
        Err(e) => {
            tracing::error!(show_id, version = version.as_str(), error = %e, "Failed to join the picked recording parts");
            let failed = sqlx::query(
                "UPDATE recording_versions SET status = 'failed', error_message = ?, \
                     updated_at = datetime('now') WHERE show_id = ? AND version = ?",
            )
            .bind(e.to_string())
            .bind(show_id)
            .bind(&version)
            .execute(&state.db)
            .await;
            if let Err(e) = failed {
                tracing::error!(show_id, error = %e, "Failed to store the join result");
            }
        }
    }
}

/// How long one recording fades into the next one in the full recording.
const CROSSFADE_SECS: f64 = 2.0;

/// Download the files `keys` into `dir` and join them into `output`. A single
/// file is not encoded again, except an edited file or an old WebM recording.
/// Several get a crossfade from each one to the next.
async fn join_files(
    state: &Arc<AppState>,
    keys: &[impl AsRef<str>],
    dir: &FsPath,
    output: &FsPath,
) -> Result<()> {
    let mut files = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let path = dir.join(format!("part_{i:05}"));
        let bucket = &state.config.r2_bucket_name;
        storage::download_to_file(state, bucket, key.as_ref(), &path).await?;
        files.push(path);
    }
    let internal = |e: stream_bridge::StreamError| AppError::Internal(e.to_string());
    if files.len() == 1 {
        let file = as_ts(files.remove(0)).await?;
        return stream_bridge::join_ts(&[file], output)
            .await
            .map_err(internal);
    }
    for file in &mut files {
        // The recorder starts the timestamps again every 10 s, which a filter
        // cannot read. This numbers them through.
        if is_ts(file).await? {
            let whole = file.with_extension("ts");
            stream_bridge::join_ts(std::slice::from_ref(file), &whole)
                .await
                .map_err(internal)?;
            *file = whole;
        }
    }
    let expected = crossfade(&files, output).await?;
    stream_bridge::check_joined_length(output, expected)
        .await
        .map_err(internal)
}

/// Join `files` into `output` with a crossfade from each one to the next.
/// Returns how long that must be, in ms. It is mp3, because ffmpeg takes five
/// times as long to encode AAC.
async fn crossfade(files: &[PathBuf], output: &FsPath) -> Result<u64> {
    let mut command = Command::new("ffmpeg");
    let mut lengths = Vec::new();
    for file in files {
        command.arg("-i").arg(file);
        lengths.push(audio::get_duration(file).await? as f64 / 1000.0);
    }
    let mut expected: f64 = lengths.iter().sum();
    let mut filter = "[0:a]anull[x0]".to_string();
    for (i, pair) in lengths.windows(2).enumerate() {
        // A third, so that a short recording has room for one at each end.
        let secs = CROSSFADE_SECS.min(pair[0].min(pair[1]) / 3.0);
        filter += &format!(";[x{i}][{0}:a]acrossfade=d={secs:.3}[x{0}]", i + 1);
        expected -= secs;
    }
    ffmpeg(
        command
            .args(["-filter_complex", &filter, "-map"])
            .arg(format!("[x{}]", files.len() - 1))
            .args(["-c:a", "libmp3lame", "-b:a", "320k", "-f", "mp3"])
            .arg(output),
    )
    .await?;
    Ok((expected * 1000.0).round() as u64)
}

/// Whether `path` is in the format the recorder writes.
async fn is_ts(path: &FsPath) -> Result<bool> {
    let mut first = [0; 1];
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| AppError::Internal(format!("Failed to open {path:?}: {e}")))?;
    file.read_exact(&mut first)
        .await
        .map_err(|e| AppError::Internal(format!("Failed to read {path:?}: {e}")))?;
    Ok(first[0] == audio::TS_SYNC)
}

/// `path` in the format the recorder writes. Old recordings are WebM, edited
/// files are mp3.
async fn as_ts(path: PathBuf) -> Result<PathBuf> {
    if is_ts(&path).await? {
        return Ok(path);
    }
    let ts = path.with_extension("ts");
    ffmpeg(
        Command::new("ffmpeg")
            .arg("-i")
            .arg(&path)
            .args(["-vn", "-c:a", "aac", "-b:a", "192k", "-ar", "48000"])
            .args(["-ac", "2", "-f", "mpegts"])
            .arg(&ts),
    )
    .await?;
    Ok(ts)
}

async fn ffmpeg(command: &mut Command) -> Result<()> {
    let run = command
        .args(["-hide_banner", "-loglevel", "error"])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(FFMPEG_TIMEOUT, run)
        .await
        .map_err(|_| AppError::Internal("ffmpeg timed out".to_string()))?
        .map_err(|e| AppError::Internal(format!("Failed to run ffmpeg: {e}")))?;
    if !out.status.success() {
        return Err(AppError::Internal(ffmpeg_error(&out.stderr)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = "2026-12-27T13-00-00";

    fn at(time: &str) -> DateTime<Utc> {
        format!("2026-12-27T{time}Z").parse().unwrap()
    }

    /// A page reload, lost audio and a killed recorder in one recording.
    /// Needs ffmpeg.
    #[tokio::test]
    async fn segments_are_grouped_into_stretches_with_their_real_start() {
        let dir = tempfile::tempdir().unwrap();
        let segs = dir.path();
        stream_bridge::tests::tone_segments(segs, 34, 0).await;
        // Run 1: seg 0 and 1, then 20 s of audio got lost, then seg 2 and 3.
        std::fs::write(
            segs.join(run_list_name(0, at("13:00:02"))),
            "seg_00000.ts,0.0,5.0\nseg_00001.ts,5.0,10.0\n\
             seg_00002.ts,30.0,35.0\nseg_00003.ts,35.0,40.0\n",
        )
        .unwrap();
        // Run 2 was killed: seg 5 has no line, and its line for it is cut off.
        std::fs::write(
            segs.join(run_list_name(4, at("13:01:00"))),
            "seg_00004.ts,0.0,5.0\nseg_00005.ts,5",
        )
        .unwrap();
        // A run that never wrote a segment, then the one that wrote seg 6.
        std::fs::write(segs.join(run_list_name(6, at("13:02:00"))), "").unwrap();
        std::fs::write(segs.join(run_list_name(6, at("13:03:00"))), "").unwrap();

        let stretches = stretches(segs, VERSION).await.unwrap();

        let got: Vec<_> = stretches
            .iter()
            .map(|s| (s.first, s.started_at, s.seconds.round(), s.files.len()))
            .collect();
        assert_eq!(
            got,
            [
                (0, at("13:00:02"), 10.0, 2),
                (2, at("13:00:32"), 10.0, 2),
                (4, at("13:01:00"), 10.0, 2),
                (6, at("13:03:00"), 4.0, 1),
            ]
        );
    }

    /// Segments of a recorder from before the lists. Needs ffmpeg.
    #[tokio::test]
    async fn segments_without_a_list_are_one_stretch_from_the_version_start() {
        let dir = tempfile::tempdir().unwrap();
        stream_bridge::tests::tone_segments(dir.path(), 15, 0).await;
        std::fs::write(dir.path().join("seg_00001.ts"), b"").unwrap();

        let stretches = stretches(dir.path(), VERSION).await.unwrap();

        assert_eq!(stretches.len(), 1);
        assert_eq!(stretches[0].started_at, at("13:00:00"));
        assert_eq!(stretches[0].seconds.round(), 10.0);
    }

    /// A tone, a short silence and a tone. Each one fades into the next one, and
    /// the short one has room for both fades. Needs ffmpeg.
    #[tokio::test]
    async fn one_recording_fades_into_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let sine = "sine=frequency=440:sample_rate=48000";
        let mut files = Vec::new();
        for (name, source, secs) in [
            ("a.ts", sine, "6"),
            ("b.mp3", "anullsrc=r=44100", "1.5"),
            ("c.mp3", sine, "6"),
        ] {
            let path = dir.path().join(name);
            let make = ["-f", "lavfi", "-i", source, "-t", secs, "-ac", "2"];
            ffmpeg(Command::new("ffmpeg").args(make).arg(&path))
                .await
                .unwrap();
            files.push(path);
        }
        let output = dir.path().join("joined");
        let expected = crossfade(&files, &output).await.unwrap();
        // 13.5 s of audio with two fades of 0.5 s.
        assert!(expected.abs_diff(12_500) < 100, "{expected}");
        let length = audio::get_duration(&output).await.unwrap();
        assert!(length.abs_diff(expected) < 100, "{length}");

        let pcm = dir.path().join("pcm");
        ffmpeg(
            Command::new("ffmpeg")
                .arg("-i")
                .arg(&output)
                .args(["-ac", "1", "-ar", "8000", "-f", "s16le"])
                .arg(&pcm),
        )
        .await
        .unwrap();
        let pcm = std::fs::read(pcm).unwrap();
        // Peak of 40 ms, as a share of the tone.
        let peak = |at: f64| {
            let from = (at * 8000.0) as usize * 2;
            let samples = pcm[from..from + 640].as_chunks::<2>().0;
            let loudest = samples.iter().map(|s| i16::from_le_bytes(*s).abs()).max();
            f64::from(loudest.unwrap())
        };
        let tone = peak(3.0);
        for (at, share) in [
            (5.3, 1.0),
            (5.75, 0.5),
            (6.25, 0.0),
            (6.75, 0.5),
            (7.2, 1.0),
        ] {
            let heard = peak(at) / tone;
            assert!(
                (heard - share).abs() < 0.2,
                "{heard:.2} at {at} s, not {share}"
            );
        }
    }
}

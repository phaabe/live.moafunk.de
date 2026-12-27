//! The parts of a show recording, kept in R2 for good.
//!
//! The recorder writes 10 s segments. A part is a run of segments without a
//! gap: a page reload, an API restart or lost audio starts a new one. Each part
//! is stored as the recorder wrote it, before its segments leave the disk, and
//! nothing deletes it in R2. So a bad join or a bad upload never costs audio.

use std::collections::BTreeMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, NaiveDateTime, Utc};

use crate::handlers::recording::RecordingStore;
use crate::{audio, stream_bridge, AppError, AppState, Result};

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
        let key = format!(
            "recordings/{show_id}/{version}/parts/{:05}.ts",
            stretch.first
        );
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
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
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
}

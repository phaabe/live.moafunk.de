//! Booking API for host episodes: Book Slot, the upload-first pre-recorded
//! set, Replace file, Cancel booking and Publish.
//!
//! Series routes take the slug and allow the series owner, its co-hosts or
//! an admin. Episode routes take the show id and allow its hosts or an admin
//! (`require_show_editor`). Cancel booking also refuses an episode
//! co-host (`require_show_manager`). Everyone else gets 403.

use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    extract::{Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::{
    DateTime, Datelike, Duration, Months, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc,
    Weekday,
};
use chrono_tz::Europe::Berlin;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::api::{self, require_show_creator, require_show_editor};
use super::series::{load_series_by_slug, load_series_for_editor, SeriesRow};
use crate::series::{self as model, EpisodeStatus};
use crate::{audio, scheduler, storage, AppError, AppState, Result};

// ============================================================================
// Slots
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Slot {
    date: String,
    start_time: String,
    end_time: String,
}

/// The date of the series' latest episode: "Every 2 weeks" counts from it.
async fn latest_episode_date(state: &AppState, series_id: i64) -> Result<Option<NaiveDate>> {
    let date: Option<String> =
        sqlx::query_scalar("SELECT MAX(date) FROM shows WHERE template_id = ?")
            .bind(series_id)
            .fetch_one(&state.db)
            .await?;
    Ok(date.and_then(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok()))
}

/// Rhythm slots for the next weeks whose start is still ahead, free or not.
async fn rhythm_slots(
    state: &AppState,
    series: &SeriesRow,
    now: DateTime<Utc>,
) -> Result<Vec<Slot>> {
    let Some(rhythm) = series.rhythm() else {
        return Ok(Vec::new());
    };
    let today = now.with_timezone(&Berlin).date_naive();
    let anchor = latest_episode_date(state, series.id).await?;
    Ok(
        model::rhythm_dates(&rhythm, anchor, today, model::SLOT_WEEKS)
            .into_iter()
            .map(|d| d.format("%Y-%m-%d").to_string())
            .filter(|date| {
                scheduler::show_start_utc(date, &rhythm.start_time).is_some_and(|start| start > now)
            })
            .map(|date| Slot {
                date,
                start_time: rhythm.start_time.clone(),
                end_time: rhythm.end_time.clone(),
            })
            .collect(),
    )
}

/// True when another show overlaps the slot (the same rule as
/// `ensure_no_show_conflict`, also across midnight).
async fn is_taken(state: &AppState, slot: &Slot) -> Result<bool> {
    let (Ok(day), Some(window)) = (
        NaiveDate::parse_from_str(&slot.date, "%Y-%m-%d"),
        api::show_window(&slot.date, &slot.start_time, Some(&slot.end_time)),
    ) else {
        return Ok(false);
    };
    Ok(api::clashing_show(state, day, window, None)
        .await?
        .is_some())
}

/// The series whose slots Book Slot shows: for its editors, and for an
/// episode co-host too (they may move their episode).
async fn series_for_slots(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    slug: &str,
) -> Result<SeriesRow> {
    let user = require_show_creator(state, headers).await?;
    match load_series_for_editor(state, &user, slug).await {
        Err(AppError::Forbidden(message)) => {
            let series = load_series_by_slug(state, slug).await?;
            if !crate::hosts::cohosts_an_episode_of(&state.db, series.id, user.id).await? {
                return Err(AppError::Forbidden(message));
            }
            Ok(series)
        }
        other => other,
    }
}

/// GET /api/series/:slug/slots — free slots of the rhythm for the next
/// 12 weeks. Empty for a series without a rhythm: it books a free date and
/// time instead. An episode co-host sees them too: they may move their episode.
pub async fn api_series_slots(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let series = series_for_slots(&state, &headers, &slug).await?;
    let mut free = Vec::new();
    for slot in rhythm_slots(&state, &series, Utc::now()).await? {
        if !is_taken(&state, &slot).await? {
            free.push(slot);
        }
    }
    Ok(Json(json!({ "slots": free })))
}

// ============================================================================
// Proposals
// ============================================================================

// First guesses for the proposal score: tune them with real data.
/// Weight of each older own episode against the next newer one.
const OWN_DECAY: f64 = 0.8;
/// Own episodes at which the series' history counts as much as Moafunk's.
/// Also the fewest own episodes for "Your usual".
const TRUST_EPISODES: f64 = 3.0;
/// History slots are proposed from today up to this many days ahead.
const PROPOSAL_DAYS: i64 = 21;
/// Moafunk-wide history: shows of the last this many months.
const GLOBAL_MONTHS: u32 = 6;
/// "Your usual": at least this share of the own history at a weekday and hour.
const USUAL_SHARE: f64 = 0.4;

/// How many rhythm dates Book Slot proposes.
const RHYTHM_PROPOSALS: usize = 3;
/// A taken rhythm start moves in these steps, the same day.
const SHIFT_STEP_MINUTES: i64 = 15;
/// Slot length without own history and without a rhythm.
const DEFAULT_LENGTH_MINUTES: i64 = 120;
const TAG_RHYTHM: &str = "Rhythm";
const TAG_USUAL: &str = "Your usual";
const TAG_OFTEN: &str = "Often on air";

/// A show's time window in Berlin wall-clock time (see `api::show_window`).
pub(crate) type Window = (NaiveDateTime, NaiveDateTime);

/// What the proposals are made from. Times are Berlin wall-clock time.
pub(crate) struct ProposalInput {
    pub now: DateTime<Utc>,
    /// The next rhythm slots whose start is ahead, free or not. Empty for a
    /// series without a rhythm.
    pub rhythm: Vec<Window>,
    /// Past episodes of this series, newest first.
    pub own: Vec<Window>,
    /// Starts of all shows on air in the last `GLOBAL_MONTHS`.
    pub global: Vec<NaiveDateTime>,
    /// Booked shows on and around the proposed days.
    pub taken: Vec<Window>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Proposal {
    pub date: String,
    pub start_time: String,
    pub end_time: String,
    pub tag: String,
    pub picked: bool,
}

/// Book Slot's proposals, sorted by start, each free and ahead of now.
///
/// With a rhythm: the next 3 rhythm dates ("Rhythm"; a taken one moves to the
/// nearest free start that day, "12:00 taken", or is left out), then at most
/// one history slot on another date. The first rhythm date is picked.
///
/// Without a rhythm: 3 history slots on different dates. "Your usual" is
/// picked, else the best score.
///
/// History score per weekday and full hour: the own episodes (newer ones
/// weigh more) mixed with all of Moafunk's, trusting the own history more the
/// more episodes it has, and lower the further away the day is.
pub(crate) fn proposals(input: &ProposalInput) -> Vec<Proposal> {
    let now = input.now;
    let free = |w: Window| {
        // Same start check as booking (`scheduler::show_start_utc`).
        Berlin
            .from_local_datetime(&w.0)
            .single()
            .is_some_and(|start| start > now)
            && !input.taken.iter().any(|t| api::windows_overlap(w, *t))
    };

    let mut picks: Vec<(Window, String)> = Vec::new();
    for &(start, end) in input.rhythm.iter().take(RHYTHM_PROPOSALS) {
        if free((start, end)) {
            picks.push(((start, end), TAG_RHYTHM.to_string()));
            continue;
        }
        // Nearest free start that day; on a tie the later one (+ before -).
        let length = end - start;
        let shifted = (1..=24 * 60 / SHIFT_STEP_MINUTES)
            .flat_map(|k| [k, -k])
            .map(|k| start + Duration::minutes(k * SHIFT_STEP_MINUTES))
            .filter(|s| s.date() == start.date())
            .map(|s| (s, s + length))
            .find(|&w| free(w));
        if let Some(window) = shifted {
            picks.push((window, format!("{} taken", start.format("%H:%M"))));
        }
    }
    let rhythm_picks = picks.len();

    // History slots.
    let n = input.own.len() as f64;
    let mut own: HashMap<(Weekday, u32), f64> = HashMap::new();
    let mut weight = 1.0;
    for (start, _) in &input.own {
        *own.entry((start.weekday(), start.hour())).or_default() += weight;
        weight *= OWN_DECAY;
    }
    let own_total: f64 = own.values().sum();
    let mut global: HashMap<(Weekday, u32), f64> = HashMap::new();
    for start in &input.global {
        *global.entry((start.weekday(), start.hour())).or_default() += 1.0;
    }
    let global_total = input.global.len() as f64;
    let share = |map: &HashMap<(Weekday, u32), f64>, total: f64, key| {
        if total > 0.0 {
            map.get(&key).copied().unwrap_or(0.0) / total
        } else {
            0.0
        }
    };
    let trust = n / (n + TRUST_EPISODES);

    let mut lengths: Vec<Duration> = input
        .own
        .iter()
        .map(|(start, end)| *end - *start)
        .filter(|l| *l > Duration::zero())
        .collect();
    lengths.sort();
    let length = lengths
        .get(lengths.len() / 2)
        .copied()
        .or_else(|| input.rhythm.first().map(|(start, end)| *end - *start))
        .unwrap_or(Duration::minutes(DEFAULT_LENGTH_MINUTES))
        .clamp(
            Duration::minutes(api::MIN_SHOW_MINUTES),
            Duration::hours(api::MAX_SHOW_HOURS),
        );

    let today = now.with_timezone(&Berlin).date_naive();
    let mut candidates: Vec<(f64, f64, Window)> = Vec::new();
    for day in 0..=PROPOSAL_DAYS {
        let date = today + Duration::days(day);
        for hour in 0..24 {
            let Some(start) = date.and_hms_opt(hour, 0, 0) else {
                continue;
            };
            let window = (start, start + length);
            if !free(window) {
                continue;
            }
            let key = (date.weekday(), hour);
            let own_share = share(&own, own_total, key);
            let mix = trust * own_share + (1.0 - trust) * share(&global, global_total, key);
            let score = mix / (1.0 + day as f64 / 7.0);
            if score > 0.0 {
                candidates.push((score, own_share, window));
            }
        }
    }
    let history = if input.rhythm.is_empty() { 3 } else { 1 };
    for _ in 0..history {
        let best = candidates
            .iter()
            .filter(|(_, _, w)| {
                !picks
                    .iter()
                    .any(|(p, _)| p.0.date() == w.0.date() || api::windows_overlap(*p, *w))
            })
            // Best score; on a tie the earlier start.
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.2 .0.cmp(&a.2 .0)));
        let Some(&(_, own_share, window)) = best else {
            break;
        };
        let usual = n >= TRUST_EPISODES && own_share >= USUAL_SHARE;
        picks.push((
            window,
            if usual { TAG_USUAL } else { TAG_OFTEN }.to_string(),
        ));
    }

    // Rhythm picks come first, by date; history picks follow, best first.
    let picked = if rhythm_picks > 0 {
        0
    } else {
        picks
            .iter()
            .position(|(_, tag)| tag == TAG_USUAL)
            .unwrap_or(0)
    };
    let mut list: Vec<(Window, String, bool)> = picks
        .into_iter()
        .enumerate()
        .map(|(i, (window, tag))| (window, tag, i == picked))
        .collect();
    list.sort_by_key(|(window, _, _)| window.0);
    list.into_iter()
        .map(|((start, end), tag, picked)| Proposal {
            date: start.format("%Y-%m-%d").to_string(),
            start_time: start.format("%H:%M").to_string(),
            end_time: end.format("%H:%M").to_string(),
            tag,
            picked,
        })
        .collect()
}

/// Time windows of `(date, start_time, end_time)` rows; bad rows are skipped.
fn show_windows(rows: Vec<(String, String, Option<String>)>) -> Vec<Window> {
    rows.iter()
        .filter_map(|(date, start, end)| api::show_window(date, start, end.as_deref()))
        .collect()
}

/// GET /api/series/:slug/proposals — up to 4 free slots ahead for Book Slot,
/// one of them picked (see [`proposals`]). The same access as the slots.
pub async fn api_series_proposals(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let series = series_for_slots(&state, &headers, &slug).await?;
    let now = Utc::now();
    let today = now.with_timezone(&Berlin).date_naive();
    let day = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
    let rhythm: Vec<Window> = rhythm_slots(&state, &series, now)
        .await?
        .iter()
        .take(RHYTHM_PROPOSALS)
        .filter_map(|s| api::show_window(&s.date, &s.start_time, Some(&s.end_time)))
        .collect();
    let last = rhythm
        .iter()
        .map(|(start, _)| start.date())
        .fold(today + Duration::days(PROPOSAL_DAYS), NaiveDate::max);

    // An overnight show the day before reaches in; a slot may pass midnight.
    let taken = show_windows(
        sqlx::query_as(
            "SELECT date, start_time, end_time FROM shows \
             WHERE date BETWEEN ? AND ? AND start_time IS NOT NULL",
        )
        .bind(day(today - Duration::days(1)))
        .bind(day(last + Duration::days(1)))
        .fetch_all(&state.db)
        .await?,
    );
    // A past show counts as on air: a cancelled one is deleted, and the
    // on-air columns are too new to cover older shows.
    let own = show_windows(
        sqlx::query_as(
            "SELECT date, start_time, end_time FROM shows \
             WHERE template_id = ? AND date < ? AND start_time IS NOT NULL \
             ORDER BY date DESC, start_time DESC",
        )
        .bind(series.id)
        .bind(day(today))
        .fetch_all(&state.db)
        .await?,
    );
    let since = today
        .checked_sub_months(Months::new(GLOBAL_MONTHS))
        .unwrap_or(today);
    let global = show_windows(
        sqlx::query_as(
            "SELECT date, start_time, end_time FROM shows \
             WHERE date >= ? AND date < ? AND start_time IS NOT NULL",
        )
        .bind(day(since))
        .bind(day(today))
        .fetch_all(&state.db)
        .await?,
    )
    .into_iter()
    .map(|(start, _)| start)
    .collect();

    let list = proposals(&ProposalInput {
        now,
        rhythm,
        own,
        global,
        taken,
    });
    Ok(Json(json!({ "proposals": list })))
}

// ============================================================================
// Book
// ============================================================================

#[derive(Debug, Deserialize)]
pub struct BookRequest {
    date: String,
    start_time: String,
    end_time: String,
    /// "live" | "prerecorded"
    mode: String,
    /// A finished upload of this series for "prerecorded". Without it the
    /// host uploads the set later (PUT /api/shows/:id/prerecorded).
    upload_id: Option<String>,
    /// The host confirmed to book over idle shows (`api::can_take_over`).
    #[serde(default)]
    take_over: bool,
}

#[derive(sqlx::FromRow)]
struct FinishedUpload {
    session_id: String,
    filename: String,
    file_key: String,
    duration_secs: Option<i64>,
}

async fn finished_upload(
    conn: &mut sqlx::SqliteConnection,
    series_id: i64,
    upload_id: &str,
) -> Result<FinishedUpload> {
    sqlx::query_as(
        "SELECT session_id, filename, file_key, duration_secs FROM series_uploads \
         WHERE session_id = ? AND series_id = ? AND file_key IS NOT NULL \
           AND expires_at > datetime('now')",
    )
    .bind(upload_id)
    .bind(series_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| {
        AppError::BadRequest(
            "The upload is not finished or has expired. Upload the set again.".to_string(),
        )
    })
}

/// "Start show now" sends the current minute: a start up to this far back
/// still counts as now.
const NOW_GRACE_MINUTES: i64 = 5;

/// A date and time to book: "YYYY-MM-DD", "HH:MM" start and end (an end at
/// or before the start is on the next day, 15 minutes to 12 hours), and a
/// start that is still ahead or at most `NOW_GRACE_MINUTES` back.
fn check_free_choice(slot: &Slot, now: DateTime<Utc>) -> Result<()> {
    if NaiveDate::parse_from_str(&slot.date, "%Y-%m-%d").is_err() {
        return Err(AppError::BadRequest("Pick a date".to_string()));
    }
    api::check_show_times(&slot.start_time, &slot.end_time)?;
    match scheduler::show_start_utc(&slot.date, &slot.start_time) {
        None => Err(AppError::BadRequest(
            "This time does not exist that day: the clocks change. Pick another time.".to_string(),
        )),
        Some(start) if start <= now - chrono::Duration::minutes(NOW_GRACE_MINUTES) => Err(
            AppError::BadRequest("Pick a date and time that is still ahead".to_string()),
        ),
        Some(_) => Ok(()),
    }
}

/// The shows this booking books over. A clash with a show that is not idle
/// is a 409, as before. A clash with idle shows only (`api::can_take_over`)
/// is a 409 too, unless the host confirmed `take_over`.
async fn shows_to_take_over(
    state: &AppState,
    slot: &Slot,
    take_over: bool,
    now: DateTime<Utc>,
) -> Result<Vec<api::BookedShow>> {
    let (Ok(day), Some(window)) = (
        NaiveDate::parse_from_str(&slot.date, "%Y-%m-%d"),
        api::show_window(&slot.date, &slot.start_time, Some(&slot.end_time)),
    ) else {
        return Ok(Vec::new());
    };
    let clashes = api::clashing_shows(state, day, window, None).await?;
    for show in &clashes {
        if !api::can_take_over(state, show.id, &show.date, &show.start_time, now).await? {
            return Err(AppError::Conflict(format!(
                "This time overlaps an existing show \"{}\" on {}",
                show.title, show.date
            )));
        }
    }
    if let (Some(show), false) = (clashes.first(), take_over) {
        return Err(AppError::Conflict(format!(
            "The show booked on {} at {} has not been on air for {} min. Confirm to book over it.",
            show.date,
            show.start_time,
            api::TAKE_OVER_IDLE_MINUTES
        )));
    }
    Ok(clashes)
}

/// POST /api/series/:slug/episodes — book a free date and time as a live or
/// a pre-recorded episode. Returns the new episode. A pre-recorded episode
/// takes a finished upload, or none: then it waits for its first file
/// (PUT /api/shows/:id/prerecorded). Any free time ahead
/// works, also for a series with a rhythm (its slots are only the preset),
/// and also one that starts now or passes midnight. With `take_over` it may
/// book over idle shows: each one then ends where the new episode starts.
pub async fn api_book_episode(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(req): Json<BookRequest>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let series = load_series_for_editor(&state, &user, &slug).await?;

    let slot = Slot {
        date: req.date,
        start_time: req.start_time,
        end_time: req.end_time,
    };
    let now = Utc::now();
    check_free_choice(&slot, now)?;
    // Someone may have taken the time since the page loaded, or an idle show
    // came on air: 409.
    let idle = shows_to_take_over(&state, &slot, req.take_over, now).await?;
    let prerecorded = match req.mode.as_str() {
        "live" => false,
        "prerecorded" => true,
        _ => {
            return Err(AppError::BadRequest(
                "Mode must be 'live' or 'prerecorded'".to_string(),
            ))
        }
    };

    let mut tx = state.db.begin().await?;
    let upload = match req.upload_id.as_deref() {
        Some(upload_id) if prerecorded => {
            Some(finished_upload(&mut tx, series.id, upload_id).await?)
        }
        _ => None,
    };
    // An idle show started earlier, so it now ends where this one starts
    // (an end at or before its start reads as the next day).
    for show in &idle {
        sqlx::query("UPDATE shows SET end_time = ? WHERE id = ?")
            .bind(&slot.start_time)
            .bind(show.id)
            .execute(&mut *tx)
            .await?;
        tracing::info!(
            "Booking over idle show {} ({} {}): it now ends at {}",
            show.id,
            show.date,
            show.start_time,
            slot.start_time
        );
    }
    let number: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shows WHERE template_id = ?")
        .bind(series.id)
        .fetch_one(&mut *tx)
        .await?;
    let title = format!("{} #{}", series.name, number + 1);
    let stream_mode = if prerecorded { "prerecorded" } else { "live" };
    let confirmed_at = upload.as_ref().map(|_| Utc::now().to_rfc3339());

    let id = sqlx::query(
        "INSERT INTO shows (title, date, status, show_type, start_time, end_time, \
         host_user_id, created_by, stream_mode, template_id, \
         prerecorded_key, prerecorded_filename, prerecorded_confirmed_at, \
         prerecorded_duration_secs) \
         VALUES (?, ?, 'scheduled', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&title)
    .bind(&slot.date)
    .bind(api::HOST_DEFAULT_SHOW_TYPE)
    .bind(&slot.start_time)
    .bind(&slot.end_time)
    // The series owner hosts; an admin booking for a host stays the creator.
    .bind(series.owner_user_id)
    .bind(user.id)
    .bind(stream_mode)
    .bind(series.id)
    .bind(upload.as_ref().map(|u| u.file_key.as_str()))
    .bind(upload.as_ref().map(|u| u.filename.as_str()))
    .bind(&confirmed_at)
    .bind(upload.as_ref().and_then(|u| u.duration_secs))
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    // No announcement is set up at booking: every slot waits for the host.
    if let Some(upload) = &upload {
        // One file plays in one episode.
        sqlx::query("DELETE FROM series_uploads WHERE session_id = ?")
            .bind(&upload.session_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;

    // Seed the cover like POST /api/shows: the series cover, else the default.
    let cover = match &series.cover_key {
        Some(key) => api::copy_template_cover_to_show(&state, key, id).await,
        None => None,
    };
    if cover.is_none() {
        api::copy_default_cover_to_show(&state, id).await;
    }

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id,
            "title": title,
            "date": slot.date,
            "start_time": slot.start_time,
            "end_time": slot.end_time,
            "mode": stream_mode,
            "prerecorded_filename": upload.as_ref().map(|u| &u.filename),
            "duration": upload.as_ref().and_then(|u| u.duration_secs),
        })),
    ))
}

// ============================================================================
// Upload first: chunked upload of a pre-recorded set for a series
// ============================================================================

/// Upload sessions and finished, unbooked files expire after this.
const UPLOAD_TTL: &str = "+24 hours";

fn audio_content_type(filename: &str) -> Option<&'static str> {
    let ext = filename.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        _ => None,
    }
}

async fn delete_object(state: &AppState, key: &str) {
    if let Err(e) = state
        .s3_client
        .delete_object()
        .bucket(&state.config.r2_bucket_name)
        .key(key)
        .send()
        .await
    {
        tracing::warn!("Could not delete upload object {key}: {e}");
    }
}

/// Drop expired upload sessions with their chunks and files. Runs before a
/// new upload starts; a failed delete leaves an object behind, not a row.
async fn sweep_expired_uploads(state: &AppState) {
    let expired: Vec<(String, Option<String>)> = match sqlx::query_as(
        "SELECT session_id, file_key FROM series_uploads WHERE expires_at <= datetime('now')",
    )
    .fetch_all(&state.db)
    .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!("Could not list expired series uploads: {e}");
            return;
        }
    };
    for (session_id, file_key) in expired {
        let chunks: Vec<String> =
            sqlx::query_scalar("SELECT chunk_key FROM series_upload_chunks WHERE session_id = ?")
                .bind(&session_id)
                .fetch_all(&state.db)
                .await
                .unwrap_or_default();
        for key in chunks.iter().chain(file_key.iter()) {
            delete_object(state, key).await;
        }
        if let Err(e) = sqlx::query("DELETE FROM series_uploads WHERE session_id = ?")
            .bind(&session_id)
            .execute(&state.db)
            .await
        {
            tracing::warn!("Could not delete expired series upload {session_id}: {e}");
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct UploadInitRequest {
    filename: String,
    total_chunks: u32,
}

/// POST /api/series/:slug/upload/init — start a chunked MP3 or WAV upload.
pub async fn api_series_upload_init(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(req): Json<UploadInitRequest>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let series = load_series_for_editor(&state, &user, &slug).await?;
    let filename = req.filename.trim();
    if audio_content_type(filename).is_none() {
        return Err(AppError::BadRequest(
            "Upload an MP3 or WAV file".to_string(),
        ));
    }
    if req.total_chunks == 0 {
        return Err(AppError::BadRequest(
            "An upload needs at least one chunk".to_string(),
        ));
    }
    sweep_expired_uploads(&state).await;

    let session_id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO series_uploads (session_id, series_id, user_id, filename, total_chunks, expires_at) \
         VALUES (?, ?, ?, ?, ?, datetime('now', ?))",
    )
    .bind(&session_id)
    .bind(series.id)
    .bind(user.id)
    .bind(filename)
    .bind(i64::from(req.total_chunks))
    .bind(UPLOAD_TTL)
    .execute(&state.db)
    .await?;

    Ok(Json(json!({ "session_id": session_id })))
}

#[derive(sqlx::FromRow)]
struct OpenUpload {
    filename: String,
    total_chunks: i64,
    file_key: Option<String>,
    duration_secs: Option<i64>,
}

async fn open_upload(state: &AppState, series_id: i64, session_id: &str) -> Result<OpenUpload> {
    sqlx::query_as(
        "SELECT filename, total_chunks, file_key, duration_secs FROM series_uploads \
         WHERE session_id = ? AND series_id = ? AND expires_at > datetime('now')",
    )
    .bind(session_id)
    .bind(series_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| {
        AppError::BadRequest("Upload not found or expired. Please start over.".to_string())
    })
}

#[derive(Debug, Deserialize)]
pub struct ChunkQuery {
    index: u32,
}

/// POST /api/series/:slug/upload/chunk/:session_id?index=N — one chunk
/// (multipart field `chunk`).
pub async fn api_series_upload_chunk(
    State(state): State<Arc<AppState>>,
    Path((slug, session_id)): Path<(String, String)>,
    Query(query): Query<ChunkQuery>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let series = load_series_for_editor(&state, &user, &slug).await?;
    let upload = open_upload(&state, series.id, &session_id).await?;
    if upload.file_key.is_some() {
        return Err(AppError::BadRequest(
            "This upload is already finished".to_string(),
        ));
    }
    if i64::from(query.index) >= upload.total_chunks {
        return Err(AppError::BadRequest(format!(
            "Chunk index {} exceeds total chunks {}",
            query.index, upload.total_chunks
        )));
    }

    let mut data: Option<Vec<u8>> = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart: {e}")))?
    {
        if matches!(field.name(), Some("chunk" | "file")) {
            let bytes = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(format!("Failed to read chunk: {e}")))?;
            data = Some(bytes.to_vec());
        }
    }
    let data = data.ok_or_else(|| AppError::BadRequest("No chunk data provided".to_string()))?;
    let size = data.len();

    let chunk_key = format!(
        "series-uploads/{}/{}/chunk-{:04}",
        series.id, session_id, query.index
    );
    state
        .s3_client
        .put_object()
        .bucket(&state.config.r2_bucket_name)
        .key(&chunk_key)
        .body(aws_sdk_s3::primitives::ByteStream::from(data))
        .content_type("application/octet-stream")
        .send()
        .await
        .map_err(|e| AppError::Storage(format!("Failed to upload chunk: {e}")))?;
    sqlx::query(
        "INSERT OR REPLACE INTO series_upload_chunks (session_id, chunk_index, chunk_key, size_bytes) \
         VALUES (?, ?, ?, ?)",
    )
    .bind(&session_id)
    .bind(i64::from(query.index))
    .bind(&chunk_key)
    .bind(size as i64)
    .execute(&state.db)
    .await?;

    Ok(Json(
        json!({ "index": query.index, "received_bytes": size }),
    ))
}

/// Duration in whole seconds, read with ffprobe from a temporary copy.
async fn probe_duration_secs(data: &[u8], filename: &str, session_id: &str) -> Result<i64> {
    let ext = filename.rsplit_once('.').map(|(_, e)| e).unwrap_or("bin");
    let path = std::env::temp_dir().join(format!("series-upload-{session_id}.{ext}"));
    tokio::fs::write(&path, data)
        .await
        .map_err(|e| AppError::Internal(format!("Failed to write temp upload: {e}")))?;
    let duration = audio::get_duration(&path).await;
    let _ = tokio::fs::remove_file(&path).await;
    let ms = duration.map_err(|e| {
        tracing::warn!("ffprobe could not read upload {session_id}: {e}");
        AppError::BadRequest("This file is not a readable MP3 or WAV".to_string())
    })?;
    Ok(((ms + 500) / 1000) as i64)
}

/// POST /api/series/:slug/upload/finalize/:session_id — join the chunks,
/// store the set and return its file name and duration in seconds. Safe to
/// call again after it succeeded.
pub async fn api_series_upload_finalize(
    State(state): State<Arc<AppState>>,
    Path((slug, session_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let _busy = crate::metrics::busy(crate::metrics::Work::SetUpload);
    let series = load_series_for_editor(&state, &user, &slug).await?;
    let upload = open_upload(&state, series.id, &session_id).await?;
    if upload.file_key.is_some() {
        return Ok(Json(json!({
            "upload_id": session_id,
            "filename": upload.filename,
            "duration": upload.duration_secs,
        })));
    }

    let chunks: Vec<String> = sqlx::query_scalar(
        "SELECT chunk_key FROM series_upload_chunks WHERE session_id = ? ORDER BY chunk_index",
    )
    .bind(&session_id)
    .fetch_all(&state.db)
    .await?;
    if chunks.len() as i64 != upload.total_chunks {
        return Err(AppError::BadRequest(format!(
            "Missing chunks: received {} of {}",
            chunks.len(),
            upload.total_chunks
        )));
    }

    let mut data = Vec::new();
    for key in &chunks {
        let object = state
            .s3_client
            .get_object()
            .bucket(&state.config.r2_bucket_name)
            .key(key)
            .send()
            .await
            .map_err(|e| AppError::Storage(format!("Failed to fetch chunk {key}: {e}")))?;
        let bytes = object
            .body
            .collect()
            .await
            .map_err(|e| AppError::Storage(format!("Failed to read chunk {key}: {e}")))?
            .into_bytes();
        data.extend_from_slice(&bytes);
    }

    let duration = probe_duration_secs(&data, &upload.filename, &session_id).await?;
    let content_type = audio_content_type(&upload.filename).unwrap_or("application/octet-stream");
    let file_key = format!(
        "series-uploads/{}/{}/{}",
        series.id,
        session_id,
        storage::sanitize_object_name(&upload.filename)
    );
    state
        .s3_client
        .put_object()
        .bucket(&state.config.r2_bucket_name)
        .key(&file_key)
        .body(aws_sdk_s3::primitives::ByteStream::from(data))
        .content_type(content_type)
        .send()
        .await
        .map_err(|e| AppError::Storage(format!("Failed to store the set: {e}")))?;

    sqlx::query(
        "UPDATE series_uploads SET file_key = ?, duration_secs = ?, expires_at = datetime('now', ?) \
         WHERE session_id = ?",
    )
    .bind(&file_key)
    .bind(duration)
    .bind(UPLOAD_TTL)
    .bind(&session_id)
    .execute(&state.db)
    .await?;
    sqlx::query("DELETE FROM series_upload_chunks WHERE session_id = ?")
        .bind(&session_id)
        .execute(&state.db)
        .await?;
    for key in &chunks {
        delete_object(&state, key).await;
    }

    Ok(Json(json!({
        "upload_id": session_id,
        "filename": upload.filename,
        "duration": duration,
    })))
}

// ============================================================================
// Episode: replace file, cancel, publish
// ============================================================================

async fn series_id_of(state: &AppState, show_id: i64) -> Result<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT template_id FROM shows WHERE id = ?")
            .bind(show_id)
            .fetch_one(&state.db)
            .await?,
    )
}

#[derive(Debug, Deserialize)]
pub struct ReplaceFileRequest {
    upload_id: String,
}

/// PUT /api/shows/:id/prerecorded — swap the set of a booked pre-recorded
/// episode for a finished upload, or give one that was switched to
/// Pre-recorded its first file. The date, time and mode stay as they are.
pub async fn api_replace_prerecorded(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<ReplaceFileRequest>,
) -> Result<impl IntoResponse> {
    let (_user, show) = require_show_editor(&state, &headers, id).await?;
    if show.stream_mode.as_deref() != Some("prerecorded") {
        return Err(AppError::BadRequest(
            "Only a pre-recorded episode has a file to replace".to_string(),
        ));
    }
    if show.prerecorded_started_at.is_some() {
        return Err(AppError::Conflict("The set is already playing".to_string()));
    }
    let series_id = series_id_of(&state, id).await?.ok_or_else(|| {
        AppError::BadRequest("This episode does not belong to a show".to_string())
    })?;

    let mut tx = state.db.begin().await?;
    let upload = finished_upload(&mut tx, series_id, &req.upload_id).await?;
    sqlx::query(
        "UPDATE shows SET prerecorded_key = ?, prerecorded_filename = ?, \
         prerecorded_duration_secs = ?, \
         prerecorded_confirmed_at = COALESCE(prerecorded_confirmed_at, ?) WHERE id = ?",
    )
    .bind(&upload.file_key)
    .bind(&upload.filename)
    .bind(upload.duration_secs)
    // The first file confirms the set, so the scheduler plays it at air time.
    .bind(Utc::now().to_rfc3339())
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM series_uploads WHERE session_id = ?")
        .bind(&upload.session_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(Json(json!({
        "id": id,
        "prerecorded_filename": upload.filename,
        "duration": upload.duration_secs,
    })))
}

/// DELETE /api/shows/:id/booking — cancel an episode before it starts. The
/// slot is free again afterwards.
pub async fn api_cancel_booking(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let (_user, show) = api::require_show_manager(&state, &headers, id).await?;
    let start = show
        .start_time
        .as_deref()
        .and_then(|t| scheduler::show_start_utc(&show.date, t));
    if start.is_none_or(|start| Utc::now() >= start) {
        return Err(AppError::BadRequest(
            "Only an episode that has not started yet can be cancelled".to_string(),
        ));
    }
    let slug: Option<String> = sqlx::query_scalar(
        "SELECT t.slug FROM shows s JOIN show_templates t ON t.id = s.template_id WHERE s.id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .flatten();

    sqlx::query("DELETE FROM shows WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    let _ = storage::delete_show_cover(&state, id).await;

    Ok(Json(json!({ "success": true, "series_slug": slug })))
}

/// POST /api/shows/:id/publish — close the wrap-up of an ended episode:
/// "Finished · wrap-up open" becomes "Finished". Before the end: 400.
/// Already published: 409.
pub async fn api_publish_episode(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let (_user, show) = require_show_editor(&state, &headers, id).await?;
    let (published_at, rhythm_end, live_ended_at): (
        Option<String>,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT s.wrapup_published_at, t.end_time, s.live_ended_at FROM shows s \
             LEFT JOIN show_templates t ON t.id = s.template_id WHERE s.id = ?",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await?;
    let end = model::ended_by_host(
        model::episode_end_utc(
            &show.date,
            show.start_time.as_deref(),
            show.end_time.as_deref(),
            rhythm_end.as_deref(),
        ),
        live_ended_at.as_deref(),
    );
    let on_air = super::series::on_air_show_id(&state).await == Some(id);
    match model::episode_status(end, published_at.is_some(), on_air, Utc::now()) {
        EpisodeStatus::Upcoming => {
            return Err(AppError::BadRequest(
                "The episode has not ended yet".to_string(),
            ))
        }
        EpisodeStatus::Finished => {
            return Err(AppError::Conflict(
                "This episode is already published".to_string(),
            ))
        }
        EpisodeStatus::WrapupOpen => {}
    }
    let done = sqlx::query(
        "UPDATE shows SET wrapup_published_at = datetime('now') \
         WHERE id = ? AND wrapup_published_at IS NULL",
    )
    .bind(id)
    .execute(&state.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::Conflict(
            "This episode is already published".to_string(),
        ));
    }

    let status = EpisodeStatus::Finished;
    Ok(Json(json!({
        "id": id,
        "status": status,
        "status_label": status.label(),
    })))
}

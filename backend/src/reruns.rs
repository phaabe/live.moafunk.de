//! Reruns: the app plays a finished episode again at rerun times.
//!
//! Admins set the rerun times (`rerun_times`): days and hours in Berlin time.
//! Once an episode's premiere ran (it was on air and its end passed), the app
//! plans 2 reruns of it (`episode_airings`):
//! rerun 1 in the first free rerun time at least 12 hours after the show ends,
//! rerun 2 in the first free rerun time of the other kind (day or night) at
//! least 2 days after rerun 1. Free means no premiere and no other rerun then.
//! Only the next 14 days count. A rerun is as long as its episode.
//!
//! A rerun is a new airing of the same episode, not a copy of the show: it
//! plays like a pre-recorded show, through the harbor, as the producer
//! [`RERUN_USER`], but starts no recording, go-live, SoundCloud, Instagram or
//! Telegram. A live show or a premiere stops it.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Timelike, Utc};
use chrono_tz::Europe::Berlin;
use serde::Serialize;
use sqlx::SqlitePool;

use crate::stream_bridge::RERUN_USER;
use crate::{AppState, Result};

/// Rerun 1 starts at least this long after the show ends.
const AFTER_SHOW_HOURS: i64 = 12;
/// Rerun 2 starts at least this long after rerun 1.
const BETWEEN_DAYS: i64 = 2;
/// Reruns are planned at most this far after the show.
pub const LOOKAHEAD_DAYS: i64 = 14;
/// A rerun that cannot start this long after its time is missed.
pub const LATE_MINUTES: i64 = 15;
/// Reruns per episode.
pub const RERUNS: i64 = 2;
/// An aired episode gets its reruns planned within this long after its end.
const PLAN_HOURS: i64 = 24;

pub async fn migrate(pool: &SqlitePool) -> std::result::Result<(), sqlx::Error> {
    let new: bool = sqlx::query_scalar(
        "SELECT COUNT(*) = 0 FROM sqlite_master WHERE type = 'table' AND name = 'rerun_times'",
    )
    .fetch_one(pool)
    .await?;
    for table in [
        // `days`: ISO weekdays, 1 = Monday. An end at or before the start is on the next day.
        "CREATE TABLE IF NOT EXISTS rerun_times (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            days TEXT NOT NULL,
            start_time TEXT NOT NULL,
            end_time TEXT NOT NULL
        )",
        // Times in UTC (RFC 3339, `Z`). `status`: planned | aired | missed | removed.
        // `reason` of a missed one: no_file | late. `set_by`: the host who set
        // the time, NULL when the app planned it.
        "CREATE TABLE IF NOT EXISTS episode_airings (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
            number INTEGER NOT NULL,
            starts_at TEXT NOT NULL,
            ends_at TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'planned',
            reason TEXT,
            set_by INTEGER,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            UNIQUE (show_id, number)
        )",
        "CREATE INDEX IF NOT EXISTS episode_airings_starts ON episode_airings (starts_at)",
    ] {
        sqlx::query(table).execute(pool).await?;
    }
    if new {
        // The start: every day 13:00–17:00, Monday to Friday 00:00–02:00.
        sqlx::query(
            "INSERT INTO rerun_times (days, start_time, end_time) VALUES \
             ('1,2,3,4,5,6,7', '13:00', '17:00'), ('1,2,3,4,5', '00:00', '02:00')",
        )
        .execute(pool)
        .await?;
    }
    // Reruns used to be planned at booking: the app's reruns of an episode
    // that never was on air go. They come again after its premiere.
    sqlx::query(
        "DELETE FROM episode_airings WHERE status = 'planned' AND set_by IS NULL \
         AND show_id IN (SELECT id FROM shows WHERE on_air_at IS NULL AND live_ended_at IS NULL)",
    )
    .execute(pool)
    .await?;
    Ok(())
}

// ── Times ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Day,
    Night,
}

impl Kind {
    fn other(self) -> Kind {
        match self {
            Kind::Day => Kind::Night,
            Kind::Night => Kind::Day,
        }
    }
}

/// A rerun starting from 06:00 to 21:59 Berlin time is a day rerun, else a night one.
pub fn kind_at(at: DateTime<Utc>) -> Kind {
    if (6..22).contains(&at.with_timezone(&Berlin).hour()) {
        Kind::Day
    } else {
        Kind::Night
    }
}

/// UTC as stored: `2026-10-26T12:00:00Z`.
pub fn ts(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn parse_ts(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

fn berlin_date(at: DateTime<Utc>) -> NaiveDate {
    at.with_timezone(&Berlin).date_naive()
}

/// Up to the next quarter hour.
fn ceil_quarter(at: DateTime<Utc>) -> DateTime<Utc> {
    let secs = at.timestamp();
    let rest = secs.rem_euclid(900);
    if rest == 0 && at.timestamp_subsec_nanos() == 0 {
        return at;
    }
    DateTime::from_timestamp(secs - rest + 900, 0).unwrap_or(at)
}

/// One rerun time: days and hours in Berlin time.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RerunTime {
    pub id: i64,
    /// ISO weekdays, 1 = Monday.
    pub days: Vec<u32>,
    pub start: String,
    /// At or before `start`: on the next day.
    pub end: String,
}

impl RerunTime {
    /// This time on Berlin date `day`, in UTC, if it plays that day.
    fn window(&self, day: NaiveDate) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        if !self.days.contains(&day.weekday().number_from_monday()) {
            return None;
        }
        let start = crate::series::parse_hhmm(&self.start)?;
        let end = crate::series::parse_hhmm(&self.end)?;
        let mut end_local = day.and_time(end);
        if end <= start {
            end_local += Duration::days(1);
        }
        let from = Berlin
            .from_local_datetime(&day.and_time(start))
            .earliest()?;
        let to = Berlin.from_local_datetime(&end_local).earliest()?;
        Some((from.with_timezone(&Utc), to.with_timezone(&Utc)))
    }
}

/// The first `n` starts in a rerun time, from `after` and before `until`,
/// where a rerun of `len` fits without overlapping `busy`; of `kind` if
/// given. A start is a rerun time's start, the end of something busy or
/// `after`, each up to the quarter hour.
pub fn free_starts(
    times: &[RerunTime],
    busy: &[(DateTime<Utc>, DateTime<Utc>)],
    after: DateTime<Utc>,
    until: DateTime<Utc>,
    len: Duration,
    kind: Option<Kind>,
    n: usize,
) -> Vec<DateTime<Utc>> {
    let mut out = BTreeSet::new();
    let mut day = berlin_date(after).pred_opt().unwrap_or(berlin_date(after));
    let last = berlin_date(until);
    while day <= last {
        for time in times {
            let Some((from, to)) = time.window(day) else {
                continue;
            };
            let starts = [from, ceil_quarter(after)]
                .into_iter()
                .chain(busy.iter().map(|b| ceil_quarter(b.1)));
            for at in starts {
                let fits = at >= from && at >= after && at < until && at + len <= to;
                if !fits || kind.is_some_and(|k| kind_at(at) != k) {
                    continue;
                }
                if busy.iter().any(|&(s, e)| s < at + len && at < e) {
                    continue;
                }
                out.insert(at);
            }
        }
        let Some(next) = day.succ_opt() else { break };
        day = next;
    }
    out.into_iter().take(n).collect()
}

/// Where rerun `number` goes after the show `end`, given the rerun before it.
fn rule(
    end: DateTime<Utc>,
    before: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> (DateTime<Utc>, Option<Kind>) {
    let (after, kind) = match before {
        Some(at) => (at + Duration::days(BETWEEN_DAYS), Some(kind_at(at).other())),
        None => (end + Duration::hours(AFTER_SHOW_HOURS), None),
    };
    (after.max(now), kind)
}

// ── Database ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Airing {
    pub id: i64,
    pub show_id: i64,
    pub number: i64,
    pub starts_at: String,
    pub ends_at: String,
    pub status: String,
    pub reason: Option<String>,
    pub set_by: Option<i64>,
}

impl Airing {
    pub fn start(&self) -> Option<DateTime<Utc>> {
        parse_ts(&self.starts_at)
    }
    pub fn end(&self) -> Option<DateTime<Utc>> {
        parse_ts(&self.ends_at)
    }
    /// planned | waits | onair | aired | missed | removed
    pub fn state(&self, now: DateTime<Utc>) -> &'static str {
        match self.status.as_str() {
            "planned" if self.start().is_some_and(|s| s <= now) => "waits",
            "planned" => "planned",
            "aired" if self.end().is_some_and(|e| now < e) => "onair",
            "aired" => "aired",
            "missed" => "missed",
            _ => "removed",
        }
    }
}

const AIRING: &str =
    "SELECT a.id, a.show_id, a.number, a.starts_at, a.ends_at, a.status, a.reason, a.set_by \
     FROM episode_airings a JOIN shows s ON s.id = a.show_id";

pub async fn load_times(db: &SqlitePool) -> Result<Vec<RerunTime>> {
    let rows: Vec<(i64, String, String, String)> = sqlx::query_as(
        "SELECT id, days, start_time, end_time FROM rerun_times ORDER BY start_time, id",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, days, start, end)| RerunTime {
            id,
            days: days.split(',').filter_map(|d| d.parse().ok()).collect(),
            start,
            end,
        })
        .collect())
}

pub async fn airings_of(db: &SqlitePool, show_id: i64) -> Result<Vec<Airing>> {
    Ok(
        sqlx::query_as(&format!("{AIRING} WHERE a.show_id = ? ORDER BY a.number"))
            .bind(show_id)
            .fetch_all(db)
            .await?,
    )
}

/// The episode's scheduled start and end in UTC. Start and end fall back to
/// the Show's rhythm.
pub async fn episode_interval(
    db: &SqlitePool,
    show_id: i64,
) -> Result<Option<(DateTime<Utc>, DateTime<Utc>)>> {
    let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT s.date, COALESCE(s.start_time, t.start_time), COALESCE(s.end_time, t.end_time) \
         FROM shows s LEFT JOIN show_templates t ON t.id = s.template_id WHERE s.id = ?",
    )
    .bind(show_id)
    .fetch_optional(db)
    .await?;
    Ok(row.and_then(|(date, start, end)| interval(&date, start.as_deref(), end.as_deref())))
}

pub fn interval(
    date: &str,
    start: Option<&str>,
    end: Option<&str>,
) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let from = crate::scheduler::show_start_utc(date, start?)?;
    let to = crate::series::episode_end_utc(date, start, end, None)?;
    Some((from, to))
}

/// Premieres and planned or aired reruns around a time.
pub struct Busy {
    premieres: Vec<(DateTime<Utc>, DateTime<Utc>)>,
    airings: Vec<Airing>,
}

impl Busy {
    /// What plays between `from` and `to`.
    pub async fn load(db: &SqlitePool, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Self> {
        let first = berlin_date(from).pred_opt().unwrap_or(berlin_date(from));
        let shows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT s.date, COALESCE(s.start_time, t.start_time), COALESCE(s.end_time, t.end_time) \
             FROM shows s LEFT JOIN show_templates t ON t.id = s.template_id \
             WHERE s.date BETWEEN ? AND ?",
        )
        .bind(first.format("%Y-%m-%d").to_string())
        .bind(berlin_date(to).format("%Y-%m-%d").to_string())
        .fetch_all(db)
        .await?;
        let airings: Vec<Airing> = sqlx::query_as(&format!(
            "{AIRING} WHERE a.status IN ('planned', 'aired') AND a.ends_at > ? AND a.starts_at < ?"
        ))
        .bind(ts(from))
        .bind(ts(to))
        .fetch_all(db)
        .await?;
        Ok(Self {
            premieres: shows
                .iter()
                .filter_map(|(d, s, e)| interval(d, s.as_deref(), e.as_deref()))
                .collect(),
            airings,
        })
    }

    /// Every busy time, without the airing `except`.
    fn times(&self, except: Option<i64>) -> Vec<(DateTime<Utc>, DateTime<Utc>)> {
        let mut out = self.premieres.clone();
        out.extend(
            self.airings
                .iter()
                .filter(|a| Some(a.id) != except)
                .filter_map(|a| Some((a.start()?, a.end()?))),
        );
        out
    }

    /// Where a rerun set by hand at `at` ends: after `len`, or where a
    /// premiere starts, as a premiere stops a rerun. `None` when a premiere
    /// or another rerun (not `except`) has that time.
    pub fn fit(
        &self,
        at: DateTime<Utc>,
        len: Duration,
        except: Option<i64>,
    ) -> Option<DateTime<Utc>> {
        if self.premieres.iter().any(|&(s, e)| s <= at && at < e) {
            return None;
        }
        let end = self
            .premieres
            .iter()
            .map(|&(s, _)| s)
            .filter(|&s| at < s && s < at + len)
            .min()
            .unwrap_or(at + len);
        let clash = self
            .airings
            .iter()
            .filter(|a| Some(a.id) != except)
            .any(|a| a.start().is_some_and(|s| s < end) && a.end().is_some_and(|e| at < e));
        (!clash).then_some(end)
    }
}

/// Premieres and reruns between `from` and `to`, without the airing `except`.
async fn busy(
    db: &SqlitePool,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    except: Option<i64>,
) -> Result<Vec<(DateTime<Utc>, DateTime<Utc>)>> {
    Ok(Busy::load(db, from, to).await?.times(except))
}

/// The next `n` free starts for a rerun of `show_id` from `after`, within
/// [`LOOKAHEAD_DAYS`]. `except` is the rerun that moves.
pub async fn free_for(
    db: &SqlitePool,
    show_id: i64,
    after: DateTime<Utc>,
    except: Option<i64>,
    n: usize,
) -> Result<Vec<DateTime<Utc>>> {
    let Some((start, end)) = episode_interval(db, show_id).await? else {
        return Ok(Vec::new());
    };
    let after = after.max(end);
    let until = after + Duration::days(LOOKAHEAD_DAYS);
    let times = load_times(db).await?;
    let busy = busy(db, after - Duration::days(1), until, except).await?;
    Ok(free_starts(
        &times,
        &busy,
        after,
        until,
        end - start,
        None,
        n,
    ))
}

/// Plans the reruns of `show_id` that it does not have yet. Removed reruns
/// stay removed.
pub async fn plan_episode(db: &SqlitePool, show_id: i64, now: DateTime<Utc>) -> Result<()> {
    let Some((start, end)) = episode_interval(db, show_id).await? else {
        return Ok(());
    };
    let times = load_times(db).await?;
    if times.is_empty() {
        return Ok(());
    }
    let until = end + Duration::days(LOOKAHEAD_DAYS);
    let mut rows = airings_of(db, show_id).await?;
    for number in 1..=RERUNS {
        if rows.iter().any(|a| a.number == number) {
            continue;
        }
        let before = rows
            .iter()
            .filter(|a| a.number < number && a.status != "removed")
            .max_by_key(|a| a.number)
            .and_then(Airing::start);
        let (after, kind) = rule(end, before, now);
        let busy = busy(db, after - Duration::days(1), until, None).await?;
        let Some(&at) = free_starts(&times, &busy, after, until, end - start, kind, 1).first()
        else {
            continue;
        };
        let id = sqlx::query(
            "INSERT INTO episode_airings (show_id, number, starts_at, ends_at) VALUES (?, ?, ?, ?)",
        )
        .bind(show_id)
        .bind(number)
        .bind(ts(at))
        .bind(ts(at + (end - start)))
        .execute(db)
        .await?
        .last_insert_rowid();
        rows.push(Airing {
            id,
            show_id,
            number,
            starts_at: ts(at),
            ends_at: ts(at + (end - start)),
            status: "planned".to_string(),
            reason: None,
            set_by: None,
        });
    }
    Ok(())
}

/// The episode got another date or time: the reruns the app planned go (it
/// plans them again after the premiere), a host's stays unless it is now
/// before the show.
async fn drop_moved_reruns(db: &SqlitePool, show_id: i64, now: DateTime<Utc>) -> Result<()> {
    let rows = airings_of(db, show_id).await?;
    let Some((_, end)) = episode_interval(db, show_id).await? else {
        return Ok(());
    };
    for a in &rows {
        let ahead = a.status == "planned" && a.start().is_some_and(|s| s > now);
        if ahead && (a.set_by.is_none() || a.start().is_some_and(|s| s < end)) {
            delete(db, a.id).await?;
        }
    }
    Ok(())
}

/// Plans the reruns of each episode whose premiere ran: it was on air, is not
/// on air now, and its end passed less than [`PLAN_HOURS`] ago. Before its
/// premiere an episode gets none, and one that never went on air gets none.
async fn plan_aired(state: &AppState, now: DateTime<Utc>) -> Result<()> {
    // Berlin dates: an episode may end the day after its date.
    let from = berlin_date(now - Duration::hours(PLAN_HOURS))
        .pred_opt()
        .unwrap_or(berlin_date(now));
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT s.id FROM shows s \
         WHERE (s.on_air_at IS NOT NULL OR s.live_ended_at IS NOT NULL) \
         AND s.date >= ? AND s.date <= ? \
         AND (SELECT COUNT(*) FROM episode_airings a WHERE a.show_id = s.id) < ?",
    )
    .bind(from.format("%Y-%m-%d").to_string())
    .bind(berlin_date(now).format("%Y-%m-%d").to_string())
    .bind(RERUNS)
    .fetch_all(&state.db)
    .await?;
    if ids.is_empty() {
        return Ok(());
    }
    let on_air = crate::handlers::series::on_air_show_id(state).await;
    for id in ids {
        let Some((_, end)) = episode_interval(&state.db, id).await? else {
            continue;
        };
        if on_air == Some(id) || now < end || now >= end + Duration::hours(PLAN_HOURS) {
            continue;
        }
        plan_episode(&state.db, id, now).await?;
    }
    Ok(())
}

/// A premiere on a planned rerun's time moves that rerun, also one a host set.
async fn make_room(db: &SqlitePool, show_id: i64, now: DateTime<Utc>) -> Result<()> {
    let Some((start, end)) = episode_interval(db, show_id).await? else {
        return Ok(());
    };
    let hit: Vec<Airing> = sqlx::query_as(&format!(
        "{AIRING} WHERE a.status = 'planned' AND a.show_id <> ? AND a.starts_at > ? \
         AND a.starts_at < ? AND a.ends_at > ?"
    ))
    .bind(show_id)
    .bind(ts(now))
    .bind(ts(end))
    .bind(ts(start))
    .fetch_all(db)
    .await?;
    for a in &hit {
        delete(db, a.id).await?;
    }
    for a in &hit {
        plan_episode(db, a.show_id, now).await?;
    }
    Ok(())
}

async fn delete(db: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM episode_airings WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// After an episode is booked: reruns on its time move. Its own reruns come
/// after its premiere ([`tick`]). A failure is logged; the booking stands.
pub async fn after_booking(db: &SqlitePool, show_id: i64) {
    let now = Utc::now();
    if let Err(e) = make_room(db, show_id, now).await {
        tracing::error!(show_id, "Reruns: moving reruns after booking failed: {e}");
    }
}

/// After an episode got another date or time.
pub async fn after_move(db: &SqlitePool, show_id: i64) {
    let now = Utc::now();
    let result = async {
        make_room(db, show_id, now).await?;
        drop_moved_reruns(db, show_id, now).await
    }
    .await;
    if let Err(e) = result {
        tracing::error!(show_id, "Reruns: planning after a move failed: {e}");
    }
}

/// What the episode rows show of each episode's reruns (not removed ones),
/// by show id.
#[derive(Debug, Clone, Serialize)]
pub struct Brief {
    /// Berlin date and start, "2026-10-26", "13:00".
    pub date: String,
    pub start_time: String,
    pub state: &'static str,
    pub reason: Option<String>,
}

/// Every rerun that is not removed, by show and number.
// shortcut: loads every rerun; fine for a few hundred rows, filter by show ids when it grows.
pub async fn all_airings(db: &SqlitePool) -> Result<Vec<Airing>> {
    Ok(sqlx::query_as(&format!(
        "{AIRING} WHERE a.status <> 'removed' ORDER BY a.show_id, a.number"
    ))
    .fetch_all(db)
    .await?)
}

pub async fn briefs(db: &SqlitePool, now: DateTime<Utc>) -> Result<HashMap<i64, Vec<Brief>>> {
    let rows = all_airings(db).await?;
    let mut out: HashMap<i64, Vec<Brief>> = HashMap::new();
    for a in rows {
        let Some(start) = a.start() else { continue };
        let local = start.with_timezone(&Berlin);
        out.entry(a.show_id).or_default().push(Brief {
            date: local.format("%Y-%m-%d").to_string(),
            start_time: local.format("%H:%M").to_string(),
            state: a.state(now),
            reason: a.reason.clone(),
        });
    }
    Ok(out)
}

// ── Player ──────────────────────────────────────────────────────────────────

/// Plans the reruns of episodes whose premiere just ran. Starts a due rerun
/// when nothing else is on air and its file is ready; marks one missed that
/// could not start within [`LATE_MINUTES`].
pub async fn tick(state: &Arc<AppState>, now: DateTime<Utc>) {
    if let Err(e) = plan_aired(state, now).await {
        tracing::error!("Reruns: planning after the premiere failed: {e}");
    }
    if let Err(e) = play_due(state, now).await {
        tracing::error!("Reruns: {e}");
    }
}

async fn play_due(state: &Arc<AppState>, now: DateTime<Utc>) -> Result<()> {
    let due: Vec<Airing> = sqlx::query_as(&format!(
        "{AIRING} WHERE a.status = 'planned' AND a.starts_at <= ? ORDER BY a.starts_at"
    ))
    .bind(ts(now))
    .fetch_all(&state.db)
    .await?;
    for a in due {
        let Some(start) = a.start() else { continue };
        let show: crate::models::Show = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
            .bind(a.show_id)
            .fetch_one(&state.db)
            .await?;
        if now >= start + Duration::minutes(LATE_MINUTES) {
            let has_file = crate::recording_edit::upload_source(state, &show)
                .await
                .ok()
                .flatten()
                .is_some();
            let reason = if has_file { "late" } else { "no_file" };
            sqlx::query("UPDATE episode_airings SET status = 'missed', reason = ? WHERE id = ?")
                .bind(reason)
                .bind(a.id)
                .execute(&state.db)
                .await?;
            tracing::warn!(
                show_id = a.show_id,
                number = a.number,
                reason,
                "Rerun missed"
            );
            continue;
        }
        // The premiere itself still on air, or another show: wait.
        if crate::handlers::series::on_air_show_id(state)
            .await
            .is_some()
            || state.stream_state.lock().await.is_active()
        {
            return Ok(());
        }
        let upload = match crate::recording_edit::prepare_upload(state, &show).await {
            Ok(Some(upload)) => upload,
            Ok(None) => continue, // waits for the recording
            Err(e) => {
                tracing::warn!(show_id = a.show_id, "Rerun: no file yet: {e}");
                continue;
            }
        };
        let planned = a.end().map_or(Duration::hours(2), |end| end - start);
        let len = upload
            .file
            .duration_ms
            .map_or(planned, Duration::milliseconds);
        let expires = (len.num_seconds().max(0) as u64 + 3600).max(4 * 3600);
        let url = crate::storage::get_presigned_url_from_bucket(
            state,
            &upload.file.bucket,
            &upload.file.key,
            expires,
        )
        .await?;
        match crate::stream_bridge::start_prerecorded_stream(
            &state.stream_state,
            RERUN_USER.to_string(),
            &url,
            &state.config.producer_target(),
        )
        .await
        {
            Ok(()) => {
                sqlx::query(
                    "UPDATE episode_airings SET status = 'aired', ends_at = ? WHERE id = ?",
                )
                .bind(ts(now + len))
                .bind(a.id)
                .execute(&state.db)
                .await?;
                tracing::info!(show_id = a.show_id, number = a.number, "Rerun started");
            }
            Err(e) => tracing::warn!(show_id = a.show_id, "Rerun not started: {e}"),
        }
        // One rerun at a time.
        return Ok(());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        parse_ts(s).unwrap()
    }

    /// Every day 13:00–17:00 and Monday to Friday 00:00–02:00 (Berlin).
    fn times() -> Vec<RerunTime> {
        vec![
            RerunTime {
                id: 1,
                days: vec![1, 2, 3, 4, 5, 6, 7],
                start: "13:00".into(),
                end: "17:00".into(),
            },
            RerunTime {
                id: 2,
                days: vec![1, 2, 3, 4, 5],
                start: "00:00".into(),
                end: "02:00".into(),
            },
        ]
    }

    fn first(busy: &[(DateTime<Utc>, DateTime<Utc>)], after: &str, kind: Option<Kind>) -> String {
        let after = at(after);
        let got = free_starts(
            &times(),
            busy,
            after,
            after + Duration::days(LOOKAHEAD_DAYS),
            Duration::hours(2),
            kind,
            1,
        );
        got.first().map(|t| ts(*t)).unwrap_or_default()
    }

    #[test]
    fn rerun_1_takes_the_first_rerun_time_12_hours_after_the_show() {
        // So 25.10.2026 12:00–14:00 CET ends 13:00Z; + 12 h = Mo 26.10. 01:00Z
        // (02:00 local): too late for the night time, so Mo 13:00 local.
        assert_eq!(
            first(&[], "2026-10-26T01:00:00Z", None),
            "2026-10-26T12:00:00Z"
        );
    }

    #[test]
    fn rerun_2_takes_the_other_kind_two_days_later() {
        // Rerun 1 Mo 26.10. 13:00 local (day) → night from Mi 28.10. 13:00:
        // Do 29.10. 00:00 local = Mi 28.10. 23:00Z.
        let (after, kind) = rule(
            at("2026-10-25T13:00:00Z"),
            Some(at("2026-10-26T12:00:00Z")),
            at("2026-10-01T00:00:00Z"),
        );
        assert_eq!(kind, Some(Kind::Night));
        assert_eq!(first(&[], &ts(after), kind), "2026-10-28T23:00:00Z");
    }

    #[test]
    fn a_busy_time_pushes_the_rerun_to_its_end() {
        // A premiere Mo 13:00–14:00 local: the rerun starts at 14:00 local.
        let busy = [(at("2026-10-26T12:00:00Z"), at("2026-10-26T13:00:00Z"))];
        assert_eq!(
            first(&busy, "2026-10-26T01:00:00Z", None),
            "2026-10-26T13:00:00Z"
        );
    }

    #[test]
    fn a_rerun_must_fit_into_its_rerun_time() {
        // From 15:30 local only 1:30 h are left of the day time: next day.
        assert_eq!(
            first(&[], "2026-10-26T14:30:00Z", Some(Kind::Day)),
            "2026-10-27T12:00:00Z"
        );
    }

    #[test]
    fn nothing_fits_in_14_days_without_rerun_times() {
        let got = free_starts(
            &[],
            &[],
            at("2026-10-26T00:00:00Z"),
            at("2026-11-09T00:00:00Z"),
            Duration::hours(2),
            None,
            1,
        );
        assert!(got.is_empty());
    }

    #[test]
    fn starts_round_up_to_the_quarter_hour() {
        // A rerun that ended 13:58:40 local leaves the next start at 14:00.
        let busy = [(at("2026-10-26T12:00:00Z"), at("2026-10-26T12:58:40Z"))];
        assert_eq!(
            first(&busy, "2026-10-26T01:00:00Z", None),
            "2026-10-26T13:00:00Z"
        );
    }

    #[test]
    fn states_follow_the_clock() {
        let a = Airing {
            id: 1,
            show_id: 1,
            number: 1,
            starts_at: "2026-10-26T12:00:00Z".into(),
            ends_at: "2026-10-26T14:00:00Z".into(),
            status: "planned".into(),
            reason: None,
            set_by: None,
        };
        assert_eq!(a.state(at("2026-10-26T11:00:00Z")), "planned");
        assert_eq!(a.state(at("2026-10-26T12:05:00Z")), "waits");
        let aired = Airing {
            status: "aired".into(),
            ..a
        };
        assert_eq!(aired.state(at("2026-10-26T13:00:00Z")), "onair");
        assert_eq!(aired.state(at("2026-10-26T15:00:00Z")), "aired");
    }

    #[test]
    fn kind_follows_berlin_time() {
        assert_eq!(kind_at(at("2026-10-26T12:00:00Z")), Kind::Day);
        assert_eq!(kind_at(at("2026-10-25T23:00:00Z")), Kind::Night);
    }
}

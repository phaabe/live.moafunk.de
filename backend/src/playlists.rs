//! The music when no show is live. AzuraCast plays it; our database holds the
//! plan and this module keeps AzuraCast in step with it.
//!
//! Exactly one playlist plays at a time: the one that the week plan has for
//! this time, else the standard playlist. Without a standard, nothing plays
//! then and the station is off air. AzuraCast gets the planned times as
//! schedule items, so the plan also goes on while this server restarts. The
//! standard playlist has no schedule items, which AzuraCast plays only when no
//! scheduled playlist is due.
//!
//! Every audio file is stored once, in the track library (`library_tracks`).
//! A playlist points at library tracks. AzuraCast gets one playlist per target
//! (`az_targets`), which is what the plan plays. Our playlist ids are not
//! AzuraCast's.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Timelike, Utc};
use chrono_tz::Europe::Berlin;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::{AppError, AppState, Result};

/// AzuraCast's name of the playlist that holds all jingles. It never plays.
pub const JINGLES_NAME: &str = "Moafunk jingles";
/// AzuraCast's name of the playlist that plays them: it gets the jingles and the
/// minutes of the playlist that is on now. Hosts cannot use both names.
pub const JINGLES_ON_AIR: &str = "Moafunk jingles on air";
/// AzuraCast's folder of the track library: one folder per file, named by its sha256.
pub const LIBRARY: &str = "moafunk/library";
/// A track that is in no playlist is deleted after this many days.
const UNUSED_DAYS: i64 = 30;
/// An upload that got no part for this long is forgotten.
const UPLOAD_SECS: u64 = 3600;
/// Our AzuraCast playlists from before the track library, to delete once.
const RESET: &str = "playlists_reset";
/// Where [`sync`] remembers the sound settings it sent.
const SOUND: i64 = 0;
const WEEK: i64 = 7 * 24 * 60;
const POLL_SECS: u64 = 5;
/// The playlists count as down after this many failed polls in a row.
const DOWN_AFTER: u32 = 2;
/// The same until AzuraCast has answered once: it needs a moment to start, 2 minutes at most.
pub(crate) const START_POLLS: u32 = 24;
/// Once the playlists are off, AzuraCast must be stopped after this many polls: 2 minutes.
pub(crate) const STOPPED_AFTER: u32 = 24;
/// Until AzuraCast has really skipped a track.
const SKIP_SECS: i64 = 2;
/// AzuraCast reports a new track within this time. Later, it plays its own
/// filler: no playlist plays, the station is off air.
const REPORT_SECS: i64 = 30;

// ── Plan ────────────────────────────────────────────────────────────────────

/// What a week plan entry plays.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The whole playlist.
    #[default]
    All,
    /// One or more of its variants, all their tracks together.
    Variants,
    /// One of its variants, picked for each occurrence.
    Random,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::All => "all",
            Mode::Variants => "variants",
            Mode::Random => "random",
        }
    }
}

/// One entry of the week plan: one or more days with the same time.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Slot {
    pub id: i64,
    pub playlist_id: i64,
    /// ISO weekdays, 1 = Monday.
    pub days: Vec<u32>,
    pub start: String,
    /// Before or at `start`: ends on the next day.
    pub end: String,
    /// Monday of the one week it plays in, or of the first week for every 2
    /// or 4 weeks. `None` = every week.
    pub week: Option<NaiveDate>,
    /// 0 = once, else every 1, 2 or 4 weeks. The rarer entry plays first.
    pub every: u32,
    /// Starts on time and cuts the current track.
    pub cut: bool,
    pub target: Mode,
    /// Variants of the playlist: none for `All`, 1+ for `Variants`, 2+ for `Random`.
    pub variant_ids: Vec<i64>,
    /// `Random`: the variant picked for the occurrence that starts on this
    /// Berlin date, made 7 days ahead.
    pub picks: BTreeMap<NaiveDate, i64>,
}

#[derive(sqlx::FromRow)]
struct SlotRow {
    id: i64,
    playlist_id: i64,
    days: String,
    start_time: String,
    end_time: String,
    week: Option<String>,
    cut: bool,
    target: String,
    /// `None` in rows from before the rhythm: once with a week, else every week.
    every: Option<i64>,
}

impl From<SlotRow> for Slot {
    fn from(r: SlotRow) -> Self {
        let week: Option<NaiveDate> = r.week.and_then(|w| w.parse().ok());
        let every = r.every.map_or(u32::from(week.is_none()), |e| e as u32);
        Slot {
            id: r.id,
            playlist_id: r.playlist_id,
            days: r.days.split(',').filter_map(|d| d.parse().ok()).collect(),
            start: r.start_time,
            end: r.end_time,
            week: week.filter(|_| every != 1),
            every,
            cut: r.cut,
            target: match r.target.as_str() {
                "variants" => Mode::Variants,
                "random" => Mode::Random,
                _ => Mode::All,
            },
            variant_ids: Vec::new(),
            picks: BTreeMap::new(),
        }
    }
}

fn minutes(hhmm: &str) -> i64 {
    crate::series::parse_hhmm(hhmm).map_or(0, |t| i64::from(t.num_seconds_from_midnight() / 60))
}

/// Minutes since 0001-01-01, which is a Monday: modulo [`WEEK`] it is the
/// minute of the week.
fn absolute(at: NaiveDateTime) -> i64 {
    i64::from(at.num_days_from_ce() - 1) * 24 * 60 + i64::from(at.num_seconds_from_midnight() / 60)
}

impl Slot {
    fn length(&self) -> i64 {
        match (minutes(&self.end) - minutes(&self.start)).rem_euclid(24 * 60) {
            0 => 24 * 60,
            m => m,
        }
    }

    /// Minutes until it plays again, `None` = only once.
    fn cycle(&self) -> Option<i64> {
        (self.every > 0).then(|| i64::from(self.every) * WEEK)
    }

    /// Of two entries at the same time, the higher one plays: once, then every
    /// 4, 2 and 1 weeks.
    pub fn rarity(&self) -> u32 {
        if self.every == 0 {
            u32::MAX
        } else {
            self.every
        }
    }

    /// (day, start, end) per day of its first week in [`absolute`] minutes;
    /// every week counts from the week of 0001-01-01.
    fn windows(&self) -> impl Iterator<Item = (u32, i64, i64)> + '_ {
        let length = self.length();
        let week = self.week.map_or(0, |w| absolute(w.into()));
        self.days.iter().map(move |day| {
            let start = week + i64::from(day - 1) * 24 * 60 + minutes(&self.start);
            (*day, start, start + length)
        })
    }

    /// The day of this entry that `other` overlaps, `None` = no overlap.
    /// Only entries with the same rhythm can: else the rarer one plays.
    pub fn taken_by(&self, other: &Slot) -> Option<u32> {
        if self.every != other.every {
            return None;
        }
        for (_, start, end) in self.windows() {
            for (day, o_start, o_end) in other.windows() {
                let hit = match self.cycle() {
                    None => start < o_end && o_start < end,
                    Some(c) => {
                        let (s, o) = (start.rem_euclid(c), o_start.rem_euclid(c));
                        let (e, o_e) = (s + end - start, o + o_end - o_start);
                        [-c, 0, c].iter().any(|w| s < o_e + w && o + w < e)
                    }
                };
                if hit {
                    return Some(day);
                }
            }
        }
        None
    }

    /// When the running window began, `None` = it does not play at `now`.
    /// Rarer entries are not looked at here, see [`running`].
    pub fn running_since(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        let at = absolute(now);
        let since = self.windows().find_map(|(_, start, end)| {
            // Before its first week it does not play.
            let since = match self.cycle() {
                Some(c) if at >= start => (at - start).rem_euclid(c),
                _ => at - start,
            };
            (0..end - start).contains(&since).then_some(since)
        })?;
        let minute = now.with_second(0)?.with_nanosecond(0)?;
        Some(minute - Duration::minutes(since))
    }

    /// Only once, and the last window is over.
    fn is_over(&self, now: NaiveDateTime) -> bool {
        let at = absolute(now);
        self.every == 0 && self.windows().all(|(_, _, end)| end <= at)
    }

    /// AzuraCast's form of this entry. Times are in the station's time zone.
    fn schedule_items(&self) -> Vec<Value> {
        let hhmm = |m: i64| (m / 60) * 100 + m % 60;
        let (start, end) = (minutes(&self.start), minutes(&self.end));
        let item = |start: i64, end: i64, next_day: bool| {
            let days: Vec<u32> = self
                .days
                .iter()
                .map(|d| if next_day { d % 7 + 1 } else { *d })
                .collect();
            let shift = Duration::days(i64::from(next_day));
            json!({
                "start_time": hhmm(start), "end_time": hhmm(end), "days": days,
                "start_date": self.week.map(|w| (w + shift).to_string()),
                "end_date": self.week.map(|w| (w + Duration::days(6) + shift).to_string()),
                "loop_once": false,
            })
        };
        if start != end {
            return vec![item(start, end, false)];
        }
        // 24 hours: AzuraCast reads an equal start and end as "play once".
        let half = (start + 12 * 60) % (24 * 60);
        let second_is_next_day = half < start;
        vec![
            item(start, half, false),
            item(half, end, second_is_next_day),
        ]
    }
}

pub fn berlin(now: DateTime<Utc>) -> NaiveDateTime {
    now.with_timezone(&Berlin).naive_local()
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub created_by: Option<i64>,
    pub created_by_name: Option<String>,
    pub shuffle: bool,
    pub jingles: bool,
    /// One jingle after this many minutes.
    pub jingle_minutes: i64,
    /// The ids of the jingles it plays as JSON, `None` = all.
    jingle_picks: Option<String>,
    /// A new jingle is ticked here by itself. Always true with all jingles.
    pub jingle_new: bool,
    pub is_standard: bool,
    /// The last change to its tracks, variants, links or settings (SQLite, UTC).
    pub updated: String,
}

impl Playlist {
    /// The jingles it plays, `None` = all.
    pub fn picks(&self) -> Option<Vec<i64>> {
        serde_json::from_str(self.jingle_picks.as_deref()?).ok()
    }

    /// Jingles on, and at least one of them ticked.
    pub fn plays_jingles(&self) -> bool {
        self.jingles && self.picks().is_none_or(|picks| !picks.is_empty())
    }
}

/// In `order`, the rest after it by age.
fn sort_by(order: &[i64], tracks: &mut [Track]) {
    let place = |id: i64| order.iter().position(|o| *o == id).unwrap_or(usize::MAX);
    tracks.sort_by_key(|t| (place(t.id), t.id));
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Jingles {
    /// AzuraCast's playlist with all jingles; `None` until the first upload.
    pub id: Option<i64>,
    /// AzuraCast's playlist that plays them, see [`JINGLES_ON_AIR`].
    on_air: Option<i64>,
    /// The hosts' order, for playlists that do not shuffle.
    pub order: Vec<i64>,
}

impl Jingles {
    pub fn sort(&self, jingles: &mut [Track]) {
        sort_by(&self.order, jingles);
    }
}

/// What admins set for the whole station.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    /// A new playlist starts with these three.
    pub shuffle: bool,
    pub jingles: bool,
    pub jingle_minutes: i64,
    /// Seconds one track runs into the next, 0 = not at all.
    pub fade: i64,
    pub same_loudness: bool,
    /// Minutes until the same artist plays again, 0 = any time.
    pub artist_minutes: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            shuffle: true,
            jingles: true,
            jingle_minutes: 20,
            fade: 2,
            same_loudness: true,
            artist_minutes: 60,
        }
    }
}

pub async fn migrate(pool: &sqlx::SqlitePool) -> std::result::Result<(), sqlx::Error> {
    for table in [
        "CREATE TABLE IF NOT EXISTS playlists (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE COLLATE NOCASE,
            created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
            shuffle INTEGER NOT NULL DEFAULT 1,
            jingles INTEGER NOT NULL DEFAULT 1,
            jingle_minutes INTEGER NOT NULL DEFAULT 20,
            jingle_picks TEXT,
            is_standard INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        )",
        "CREATE TABLE IF NOT EXISTS playlist_slots (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            days TEXT NOT NULL,
            start_time TEXT NOT NULL,
            end_time TEXT NOT NULL,
            week TEXT,
            cut INTEGER NOT NULL DEFAULT 0
        )",
        // `id` is AzuraCast's media id. `sha256` is of the bytes as uploaded:
        // AzuraCast writes tags into the file later.
        "CREATE TABLE IF NOT EXISTS library_tracks (
            id INTEGER PRIMARY KEY,
            sha256 TEXT NOT NULL UNIQUE,
            size INTEGER NOT NULL,
            path TEXT NOT NULL UNIQUE,
            title TEXT,
            artist TEXT,
            length REAL NOT NULL,
            song_id TEXT NOT NULL,
            added_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
            added_at TEXT NOT NULL DEFAULT (datetime('now')),
            az_playlists TEXT NOT NULL DEFAULT '[]',
            unused_since TEXT
        )",
        // AzuraCast's history names the song, not the file.
        "CREATE TABLE IF NOT EXISTS track_plays (
            song_id TEXT PRIMARY KEY,
            plays INTEGER NOT NULL
        )",
        // A jingle's starts per playlist: the one whose track played before it.
        "CREATE TABLE IF NOT EXISTS jingle_plays (
            song_id TEXT NOT NULL,
            playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            plays INTEGER NOT NULL,
            PRIMARY KEY (song_id, playlist_id)
        )",
        "CREATE TABLE IF NOT EXISTS playlist_tracks (
            playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            track_id INTEGER NOT NULL REFERENCES library_tracks(id),
            position INTEGER NOT NULL,
            added_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
            added_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (playlist_id, track_id)
        )",
        "CREATE TABLE IF NOT EXISTS playlist_variants (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            name TEXT NOT NULL COLLATE NOCASE,
            created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            UNIQUE (playlist_id, name),
            UNIQUE (id, playlist_id)
        )",
        "CREATE TABLE IF NOT EXISTS variant_tracks (
            variant_id INTEGER NOT NULL REFERENCES playlist_variants(id) ON DELETE CASCADE,
            track_id INTEGER NOT NULL REFERENCES library_tracks(id),
            PRIMARY KEY (variant_id, track_id)
        )",
        // `playlist_id` includes the source playlist, or one of its variants.
        // Without ON DELETE: a source that is linked cannot be deleted.
        "CREATE TABLE IF NOT EXISTS playlist_links (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            source_playlist_id INTEGER NOT NULL REFERENCES playlists(id),
            source_variant_id INTEGER,
            position INTEGER NOT NULL,
            added_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
            added_at TEXT NOT NULL DEFAULT (datetime('now')),
            CHECK (playlist_id <> source_playlist_id),
            FOREIGN KEY (source_variant_id, source_playlist_id)
                REFERENCES playlist_variants(id, playlist_id)
        )",
        // NULLs are distinct in UNIQUE, so the whole-playlist link needs an expression.
        "CREATE UNIQUE INDEX IF NOT EXISTS playlist_links_once \
         ON playlist_links (playlist_id, source_playlist_id, IFNULL(source_variant_id, 0))",
        "CREATE TABLE IF NOT EXISTS playlist_slot_variants (
            slot_id INTEGER NOT NULL REFERENCES playlist_slots(id) ON DELETE CASCADE,
            playlist_id INTEGER NOT NULL,
            variant_id INTEGER NOT NULL,
            PRIMARY KEY (slot_id, variant_id),
            FOREIGN KEY (variant_id, playlist_id) REFERENCES playlist_variants(id, playlist_id)
        )",
        // Random entries: the variant picked per occurrence, 7 days ahead.
        // `starts_on` is the Berlin date its window starts.
        "CREATE TABLE IF NOT EXISTS playlist_slot_picks (
            slot_id INTEGER NOT NULL REFERENCES playlist_slots(id) ON DELETE CASCADE,
            starts_on TEXT NOT NULL,
            variant_id INTEGER NOT NULL REFERENCES playlist_variants(id) ON DELETE CASCADE,
            PRIMARY KEY (slot_id, starts_on)
        )",
        // The standard as a variant set. No rows = the whole playlist.
        "CREATE TABLE IF NOT EXISTS standard_variants (
            playlist_id INTEGER NOT NULL,
            variant_id INTEGER NOT NULL PRIMARY KEY,
            FOREIGN KEY (variant_id, playlist_id) REFERENCES playlist_variants(id, playlist_id)
        )",
        "CREATE TABLE IF NOT EXISTS az_targets (
            az_id INTEGER PRIMARY KEY,
            key TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL UNIQUE
        )",
    ] {
        sqlx::query(table).execute(pool).await?;
    }
    let has_target: bool = sqlx::query_scalar(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('playlist_slots') WHERE name = 'target'",
    )
    .fetch_one(pool)
    .await?;
    if !has_target {
        sqlx::query(
            "ALTER TABLE playlist_slots ADD COLUMN target TEXT NOT NULL DEFAULT 'all' \
             CHECK (target IN ('all', 'variants', 'random'))",
        )
        .execute(pool)
        .await?;
    }
    if !has_column(pool, "playlist_slots", "every").await? {
        let mut tx = pool.begin().await?;
        for step in [
            "ALTER TABLE playlist_slots ADD COLUMN every INTEGER CHECK (every IN (0, 1, 2, 4))",
            "UPDATE playlist_slots SET every = CASE WHEN week IS NULL THEN 1 ELSE 0 END",
        ] {
            sqlx::query(step).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    if !has_column(pool, "track_plays", "last_played_at").await? {
        let mut tx = pool.begin().await?;
        for step in [
            // RFC 3339, UTC.
            "ALTER TABLE track_plays ADD COLUMN last_played_at TEXT",
            // Our playlist; for a variant target the variant's playlist.
            "ALTER TABLE track_plays ADD COLUMN last_playlist_id INTEGER",
        ] {
            sqlx::query(step).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    if !has_column(pool, "playlists", "updated_at").await? {
        let mut tx = pool.begin().await?;
        for step in [
            // SQLite's datetime('now'), UTC. NULL until the first change: then `created_at`.
            "ALTER TABLE playlists ADD COLUMN updated_at TEXT",
            // Removals before this column have no time: the newest addition we know.
            "UPDATE playlists SET updated_at = MAX(created_at, \
             IFNULL((SELECT MAX(added_at) FROM playlist_tracks WHERE playlist_id = playlists.id), ''), \
             IFNULL((SELECT MAX(added_at) FROM playlist_links WHERE playlist_id = playlists.id), ''), \
             IFNULL((SELECT MAX(created_at) FROM playlist_variants WHERE playlist_id = playlists.id), ''))",
        ] {
            sqlx::query(step).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    if !has_column(pool, "playlist_variants", "shuffle").await? {
        let mut tx = pool.begin().await?;
        for step in [
            "ALTER TABLE playlist_variants ADD COLUMN shuffle INTEGER NOT NULL DEFAULT 1",
            // Variants played with the playlist's Shuffle before.
            "UPDATE playlist_variants SET shuffle = \
             (SELECT shuffle FROM playlists WHERE id = playlist_variants.playlist_id)",
        ] {
            sqlx::query(step).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    if !has_column(pool, "playlists", "jingle_new").await? {
        let mut tx = pool.begin().await?;
        for step in [
            "ALTER TABLE playlists ADD COLUMN jingle_new INTEGER NOT NULL DEFAULT 1",
            // "Only some" ticked a new jingle only where it was uploaded.
            "UPDATE playlists SET jingle_new = (jingle_picks IS NULL)",
        ] {
            sqlx::query(step).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    // `updated_at` moves on every change to the tracks, their order, the
    // variants, the links or the settings, whichever handler makes it.
    // Planning a time does not count.
    for (name, on, id) in [
        ("tracks_add", "INSERT ON playlist_tracks", "NEW.playlist_id"),
        (
            "tracks_remove",
            "DELETE ON playlist_tracks",
            "OLD.playlist_id",
        ),
        (
            "tracks_move",
            "UPDATE OF position ON playlist_tracks WHEN OLD.position IS NOT NEW.position",
            "NEW.playlist_id",
        ),
        ("links_add", "INSERT ON playlist_links", "NEW.playlist_id"),
        (
            "links_remove",
            "DELETE ON playlist_links",
            "OLD.playlist_id",
        ),
        (
            "links_move",
            "UPDATE OF position ON playlist_links WHEN OLD.position IS NOT NEW.position",
            "NEW.playlist_id",
        ),
        (
            "variants_add",
            "INSERT ON playlist_variants",
            "NEW.playlist_id",
        ),
        (
            "variants_remove",
            "DELETE ON playlist_variants",
            "OLD.playlist_id",
        ),
        (
            "variants_rename",
            "UPDATE OF name ON playlist_variants WHEN OLD.name IS NOT NEW.name",
            "NEW.playlist_id",
        ),
        (
            "variants_shuffle",
            "UPDATE OF shuffle ON playlist_variants WHEN OLD.shuffle IS NOT NEW.shuffle",
            "NEW.playlist_id",
        ),
        (
            "variant_tracks_add",
            "INSERT ON variant_tracks",
            "(SELECT playlist_id FROM playlist_variants WHERE id = NEW.variant_id)",
        ),
        (
            "variant_tracks_remove",
            "DELETE ON variant_tracks",
            "(SELECT playlist_id FROM playlist_variants WHERE id = OLD.variant_id)",
        ),
        (
            "settings",
            "UPDATE OF name, shuffle, jingles, jingle_minutes, jingle_picks ON playlists \
             WHEN OLD.name IS NOT NEW.name OR OLD.shuffle IS NOT NEW.shuffle \
             OR OLD.jingles IS NOT NEW.jingles OR OLD.jingle_minutes IS NOT NEW.jingle_minutes \
             OR OLD.jingle_picks IS NOT NEW.jingle_picks",
            "NEW.id",
        ),
        (
            "jingle_new",
            "UPDATE OF jingle_new ON playlists WHEN OLD.jingle_new IS NOT NEW.jingle_new",
            "NEW.id",
        ),
    ] {
        let trigger = format!(
            "CREATE TRIGGER IF NOT EXISTS playlist_touch_{name} AFTER {on} BEGIN \
             UPDATE playlists SET updated_at = datetime('now') WHERE id = {id}; END"
        );
        sqlx::query(&trigger).execute(pool).await?;
    }
    reset_old(pool).await
}

async fn has_column(
    pool: &sqlx::SqlitePool,
    table: &str,
    column: &str,
) -> std::result::Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) > 0 FROM pragma_table_info(?) WHERE name = ?")
        .bind(table)
        .bind(column)
        .fetch_one(pool)
        .await
}

/// Before the track library, our playlist ids were AzuraCast's and each
/// playlist had its own folder of files. Only staging had such playlists: they
/// start again empty. The poller deletes them in AzuraCast, see [`finish_reset`].
async fn reset_old(pool: &sqlx::SqlitePool) -> std::result::Result<(), sqlx::Error> {
    let old: bool = sqlx::query_scalar(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('playlists') WHERE name = 'track_order'",
    )
    .fetch_one(pool)
    .await?;
    if !old {
        return Ok(());
    }
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM playlists")
        .fetch_all(pool)
        .await?;
    tracing::warn!("Playlists: deleting the playlists from before the track library");
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO app_settings (key, value) VALUES (?, ?)")
        .bind(RESET)
        .bind(json!(ids).to_string())
        .execute(&mut *tx)
        .await?;
    for step in [
        "DELETE FROM playlist_slots",
        "DELETE FROM playlists",
        "ALTER TABLE playlists DROP COLUMN track_order",
        "DROP TABLE IF EXISTS playlist_plays",
    ] {
        sqlx::query(step).execute(&mut *tx).await?;
    }
    tx.commit().await
}

pub async fn all(state: &AppState) -> Result<Vec<Playlist>> {
    Ok(sqlx::query_as(
        "SELECT p.*, u.username AS created_by_name, \
         COALESCE(p.updated_at, p.created_at) AS updated FROM playlists p \
         LEFT JOIN users u ON u.id = p.created_by ORDER BY p.created_at, p.id",
    )
    .fetch_all(&state.db)
    .await?)
}

pub async fn slots(state: &AppState) -> Result<Vec<Slot>> {
    let rows: Vec<SlotRow> =
        sqlx::query_as("SELECT * FROM playlist_slots ORDER BY days, start_time, id")
            .fetch_all(&state.db)
            .await?;
    let mut slots: Vec<Slot> = rows.into_iter().map(Slot::from).collect();
    let variants: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT slot_id, variant_id FROM playlist_slot_variants ORDER BY slot_id, variant_id",
    )
    .fetch_all(&state.db)
    .await?;
    let picks: Vec<(i64, String, i64)> =
        sqlx::query_as("SELECT slot_id, starts_on, variant_id FROM playlist_slot_picks")
            .fetch_all(&state.db)
            .await?;
    for slot in &mut slots {
        let mine = variants.iter().filter(|(s, _)| *s == slot.id);
        slot.variant_ids = mine.map(|(_, v)| *v).collect();
        let mine = picks.iter().filter(|(s, _, _)| *s == slot.id);
        slot.picks = mine
            .filter_map(|(_, on, v)| Some((on.parse().ok()?, *v)))
            .collect();
    }
    Ok(slots)
}

async fn load<T: serde::de::DeserializeOwned>(state: &AppState, key: &str) -> Result<Option<T>> {
    let value = crate::db::get_setting(&state.db, key).await?;
    Ok(value.and_then(|v| serde_json::from_str(&v).ok()))
}

async fn save<T: Serialize>(state: &AppState, key: &str, value: &T) -> Result<()> {
    let value = serde_json::to_string(value).expect("plain data");
    Ok(crate::db::set_setting(&state.db, key, &value).await?)
}

pub async fn jingles(state: &AppState) -> Result<Jingles> {
    Ok(load(state, "playlist_jingles").await?.unwrap_or_default())
}

pub async fn save_jingles(state: &AppState, jingles: &Jingles) -> Result<()> {
    save(state, "playlist_jingles", jingles).await
}

pub async fn settings(state: &AppState) -> Result<Settings> {
    Ok(load(state, "playlist_settings").await?.unwrap_or_default())
}

pub async fn save_settings(state: &AppState, settings: &Settings) -> Result<()> {
    save(state, "playlist_settings", settings).await
}

/// How often each song played, in all playlists together, see [`count_plays`].
/// Starts of each jingle per playlist: song id, then playlist id.
pub async fn jingle_plays(state: &AppState) -> Result<HashMap<String, HashMap<i64, i64>>> {
    let rows: Vec<(String, i64, i64)> =
        sqlx::query_as("SELECT song_id, playlist_id, plays FROM jingle_plays")
            .fetch_all(&state.db)
            .await?;
    let mut plays: HashMap<String, HashMap<i64, i64>> = HashMap::new();
    for (song, playlist, n) in rows {
        plays.entry(song).or_default().insert(playlist, n);
    }
    Ok(plays)
}

pub async fn plays(state: &AppState) -> Result<HashMap<String, i64>> {
    let rows: Vec<(String, i64)> = sqlx::query_as("SELECT song_id, plays FROM track_plays")
        .fetch_all(&state.db)
        .await?;
    Ok(rows.into_iter().collect())
}

/// When each song last played (RFC 3339, UTC) and in which of our playlists,
/// see [`count_plays`]. Songs that never played since then are missing.
pub async fn last_played(state: &AppState) -> Result<HashMap<String, (String, Option<i64>)>> {
    let rows: Vec<(String, String, Option<i64>)> = sqlx::query_as(
        "SELECT song_id, last_played_at, last_playlist_id FROM track_plays \
         WHERE last_played_at IS NOT NULL",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(rows.into_iter().map(|(s, at, p)| (s, (at, p))).collect())
}

// ── Track library ───────────────────────────────────────────────────────────

/// One audio file on the station.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct LibraryTrack {
    pub id: i64,
    pub path: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub length: f64,
    pub song_id: String,
    /// Who uploaded it.
    pub added_by: Option<i64>,
    /// UTC, `YYYY-MM-DD HH:MM:SS`.
    pub added_at: String,
    /// Since then in no playlist; deleted after [`UNUSED_DAYS`].
    pub unused_since: Option<String>,
    /// AzuraCast's playlists it was last put into, sorted.
    az_playlists: String,
}

impl LibraryTrack {
    fn az_playlists(&self) -> Vec<i64> {
        serde_json::from_str(&self.az_playlists).unwrap_or_default()
    }
}

/// What AzuraCast plays from one playlist of ours. Entries with the same
/// target share one AzuraCast playlist.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Target {
    /// All tracks of the playlist.
    Playlist(i64),
    /// The tracks of these variants of one playlist together, sorted ids.
    Variants(Vec<i64>),
}

impl Target {
    /// The same variants in any order are the same target.
    pub fn variants(mut ids: Vec<i64>) -> Self {
        ids.sort_unstable();
        ids.dedup();
        Target::Variants(ids)
    }

    pub fn key(&self) -> String {
        match self {
            Target::Playlist(id) => format!("playlist:{id}"),
            Target::Variants(ids) => format!("variants:{}", join(ids)),
        }
    }

    fn parse(key: &str) -> Option<Self> {
        let (kind, ids) = key.split_once(':')?;
        match kind {
            "playlist" => Some(Target::Playlist(ids.parse().ok()?)),
            "variants" => {
                let ids: Option<Vec<i64>> = ids.split(',').map(|i| i.parse().ok()).collect();
                Some(Target::Variants(ids?))
            }
            _ => None,
        }
    }
}

fn join(ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    ids.join(",")
}

impl Slot {
    /// What the occurrence that starts on `starts_on` plays. `None` = a random
    /// entry without a pick: AzuraCast plays the standard then.
    pub fn target(&self, starts_on: NaiveDate) -> Option<Target> {
        match self.target {
            Mode::All => Some(Target::Playlist(self.playlist_id)),
            Mode::Variants => Some(Target::variants(self.variant_ids.clone())),
            Mode::Random => self
                .picks
                .get(&starts_on)
                .map(|v| Target::Variants(vec![*v])),
        }
    }

    /// The Berlin dates of the windows that run at `from` or start before `to`.
    pub fn occurrences(&self, from: NaiveDateTime, to: NaiveDateTime) -> Vec<NaiveDate> {
        let mut dates = Vec::new();
        let mut day = from.date() - Duration::days(1);
        while day <= to.date() {
            let in_week = match self.week.filter(|_| self.every != 1) {
                None => true,
                Some(w) => {
                    let weeks = (day - w).num_days().div_euclid(7);
                    match self.every {
                        0 => weeks == 0,
                        n => weeks >= 0 && weeks % i64::from(n) == 0,
                    }
                }
            };
            let weekday = day.weekday().number_from_monday();
            if in_week && self.days.contains(&weekday) {
                let (start, end) = self.window_on(day);
                if end > from && start < to {
                    dates.push(day);
                }
            }
            day += Duration::days(1);
        }
        dates
    }

    /// Start and end of the window that starts on `date`.
    fn window_on(&self, date: NaiveDate) -> (NaiveDateTime, NaiveDateTime) {
        let start = date.and_time(chrono::NaiveTime::MIN) + Duration::minutes(minutes(&self.start));
        (start, start + Duration::minutes(self.length()))
    }

    /// The parts of the window that starts on `date` that no rarer entry of
    /// `plan` takes: it plays before and after them.
    pub fn pieces(&self, date: NaiveDate, plan: &[Slot]) -> Vec<(NaiveDateTime, NaiveDateTime)> {
        let (start, end) = self.window_on(date);
        let mut pieces = vec![(start, end)];
        for rarer in plan.iter().filter(|s| s.rarity() > self.rarity()) {
            for on in rarer.occurrences(start, end) {
                let (cut_start, cut_end) = rarer.window_on(on);
                pieces = pieces
                    .into_iter()
                    .flat_map(|(s, e)| [(s, e.min(cut_start)), (s.max(cut_end), e)])
                    .filter(|(s, e)| s < e)
                    .collect();
            }
        }
        pieces
    }

    /// AzuraCast's items for the window that starts on `date`, without what
    /// rarer entries of `plan` take.
    pub fn cut_items(&self, date: NaiveDate, plan: &[Slot]) -> Vec<Value> {
        let hhmm = |t: NaiveDateTime| t.format("%H:%M").to_string();
        let pieces = self.pieces(date, plan).into_iter().map(|(start, end)| {
            let piece = Slot {
                start: hhmm(start),
                end: hhmm(end),
                ..self.clone()
            };
            piece.dated_items(start.date())
        });
        pieces.flatten().collect()
    }

    /// AzuraCast's items for the one occurrence that starts on `date`. AzuraCast
    /// checks the date on the day a window starts.
    pub fn dated_items(&self, date: NaiveDate) -> Vec<Value> {
        let day = date.weekday().number_from_monday();
        let one = Slot {
            days: vec![day],
            week: None,
            ..self.clone()
        };
        let items = one.schedule_items().into_iter().map(|mut item| {
            // The second half of 24 hours starts on the next day.
            let on = if item["days"][0] == day {
                date
            } else {
                date + Duration::days(1)
            };
            item["start_date"] = json!(on.to_string());
            item["end_date"] = json!(on.to_string());
            item
        });
        items.collect()
    }
}

/// A random variant for one occurrence: never one without tracks (not in
/// `choices`), and not `previous` again while there are two or more.
pub fn pick(choices: &[i64], previous: Option<i64>, rng: &mut impl rand::Rng) -> Option<i64> {
    use rand::seq::SliceRandom;
    let others: Vec<i64> = choices
        .iter()
        .copied()
        .filter(|c| Some(*c) != previous)
        .collect();
    let pool = if choices.len() >= 2 && !others.is_empty() {
        others
    } else {
        choices.to_vec()
    };
    pool.choose(rng).copied()
}

/// A named subset of one playlist's All tracks.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Variant {
    pub id: i64,
    pub playlist_id: i64,
    pub name: String,
    pub created_by: Option<i64>,
    /// Every variant has its own Shuffle; All tracks has the playlist's.
    pub shuffle: bool,
}

/// A playlist includes another playlist, or one of its variants, read-only.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Link {
    pub id: i64,
    pub playlist_id: i64,
    pub source_playlist_id: i64,
    /// `None` = the whole playlist.
    pub source_variant_id: Option<i64>,
    pub added_by: Option<i64>,
}

/// Playlists and their tracks, as the database has them now.
#[derive(Clone)]
pub struct Library {
    pub playlists: Vec<Playlist>,
    pub tracks: HashMap<i64, LibraryTrack>,
    /// Own tracks per playlist in the host's order: (track, who added it).
    own: HashMap<i64, Vec<(i64, Option<i64>)>>,
    pub variants: Vec<Variant>,
    variant_tracks: HashMap<i64, HashSet<i64>>,
    /// In the order of their blocks.
    pub links: Vec<Link>,
    /// The standard plays these variants together; none = the whole playlist.
    pub standard_variants: Vec<i64>,
}

impl Library {
    pub async fn load(state: &AppState) -> Result<Self> {
        let playlists = all(state).await?;
        let tracks: Vec<LibraryTrack> = sqlx::query_as(
            "SELECT id, path, title, artist, length, song_id, added_by, added_at, unused_since, \
             az_playlists \
             FROM library_tracks",
        )
        .fetch_all(&state.db)
        .await?;
        let rows: Vec<(i64, i64, Option<i64>)> = sqlx::query_as(
            "SELECT playlist_id, track_id, added_by FROM playlist_tracks \
             ORDER BY playlist_id, position, added_at",
        )
        .fetch_all(&state.db)
        .await?;
        let mut own: HashMap<i64, Vec<(i64, Option<i64>)>> = HashMap::new();
        for (playlist, track, by) in rows {
            own.entry(playlist).or_default().push((track, by));
        }
        let variants = sqlx::query_as(
            "SELECT id, playlist_id, name, created_by, shuffle FROM playlist_variants \
             ORDER BY name, id",
        )
        .fetch_all(&state.db)
        .await?;
        let rows: Vec<(i64, i64)> =
            sqlx::query_as("SELECT variant_id, track_id FROM variant_tracks")
                .fetch_all(&state.db)
                .await?;
        let mut variant_tracks: HashMap<i64, HashSet<i64>> = HashMap::new();
        for (variant, track) in rows {
            variant_tracks.entry(variant).or_default().insert(track);
        }
        let links = sqlx::query_as(
            "SELECT id, playlist_id, source_playlist_id, source_variant_id, added_by \
             FROM playlist_links ORDER BY playlist_id, position, id",
        )
        .fetch_all(&state.db)
        .await?;
        let standard_variants =
            sqlx::query_scalar("SELECT variant_id FROM standard_variants ORDER BY variant_id")
                .fetch_all(&state.db)
                .await?;
        Ok(Library {
            playlists,
            tracks: tracks.into_iter().map(|t| (t.id, t)).collect(),
            own,
            variants,
            variant_tracks,
            links,
            standard_variants,
        })
    }

    pub fn variant(&self, id: i64) -> Option<&Variant> {
        self.variants.iter().find(|v| v.id == id)
    }

    /// "Dub" or "Dub · Night": what a link includes.
    pub fn label(&self, link: &Link) -> String {
        let name = |id: i64| self.playlist(id).map_or("", |p| p.name.as_str());
        match link.source_variant_id.and_then(|v| self.variant(v)) {
            Some(v) => format!("{} · {}", name(v.playlist_id), v.name),
            None => name(link.source_playlist_id).to_string(),
        }
    }

    /// All tracks with the link each came through, `None` = own. Own tracks
    /// first, then each link block in its order. The first place wins.
    pub fn sourced(&self, playlist: i64) -> Vec<(i64, Option<i64>)> {
        self.resolve(playlist, &mut Vec::new())
    }

    /// `path`: the playlists on the way here; links never loop, this only guards.
    fn resolve(&self, playlist: i64, path: &mut Vec<i64>) -> Vec<(i64, Option<i64>)> {
        let mut seen = HashSet::new();
        let mut out: Vec<(i64, Option<i64>)> = Vec::new();
        for (track, _) in self.own(playlist) {
            if seen.insert(*track) {
                out.push((*track, None));
            }
        }
        path.push(playlist);
        for link in self.links.iter().filter(|l| l.playlist_id == playlist) {
            if path.contains(&link.source_playlist_id) {
                continue;
            }
            let tracks = match link.source_variant_id {
                Some(variant) => self.variant_tracks_in(variant, path),
                None => self.resolve(link.source_playlist_id, path),
            };
            for (track, _) in tracks {
                if seen.insert(track) {
                    out.push((track, Some(link.id)));
                }
            }
        }
        path.pop();
        out
    }

    fn variant_tracks_in(&self, variant: i64, path: &mut Vec<i64>) -> Vec<(i64, Option<i64>)> {
        let (Some(v), Some(set)) = (self.variant(variant), self.variant_tracks.get(&variant))
        else {
            return Vec::new();
        };
        let mut tracks = self.resolve(v.playlist_id, path);
        tracks.retain(|(t, _)| set.contains(t));
        tracks
    }

    /// A variant's tracks in the order of its playlist's All tracks.
    pub fn variant_tracks(&self, variant: i64) -> Vec<i64> {
        let tracks = self.variant_tracks_in(variant, &mut Vec::new());
        tracks.into_iter().map(|(t, _)| t).collect()
    }

    /// The variants of a playlist that have this track.
    pub fn variants_with(&self, playlist: i64, track: i64) -> Vec<i64> {
        let has = |v: &&Variant| {
            self.variant_tracks
                .get(&v.id)
                .is_some_and(|s| s.contains(&track))
        };
        let of = self.variants.iter().filter(|v| v.playlist_id == playlist);
        of.filter(has).map(|v| v.id).collect()
    }

    /// True = `from` is `playlist` or includes it through links.
    pub fn includes(&self, from: i64, playlist: i64) -> bool {
        let mut todo = vec![from];
        let mut seen = HashSet::new();
        while let Some(at) = todo.pop() {
            if at == playlist {
                return true;
            }
            if seen.insert(at) {
                let next = self.links.iter().filter(|l| l.playlist_id == at);
                todo.extend(next.map(|l| l.source_playlist_id));
            }
        }
        false
    }

    /// Takes an own track out of a playlist, as the database will have it.
    pub fn without_own(&self, playlist: i64, track: i64) -> Library {
        let mut lib = self.clone();
        if let Some(own) = lib.own.get_mut(&playlist) {
            own.retain(|(t, _)| *t != track);
        }
        lib
    }

    pub fn playlist(&self, id: i64) -> Option<&Playlist> {
        self.playlists.iter().find(|p| p.id == id)
    }

    /// Own tracks in the host's order, with who added them.
    pub fn own(&self, playlist: i64) -> &[(i64, Option<i64>)] {
        self.own.get(&playlist).map_or(&[], Vec::as_slice)
    }

    /// All tracks of a playlist, each once: own and linked.
    pub fn all_tracks(&self, playlist: i64) -> Vec<i64> {
        let tracks = self.sourced(playlist);
        tracks.into_iter().map(|(t, _)| t).collect()
    }

    /// The tracks AzuraCast plays for a target, each once, in the order of
    /// the playlist's All tracks.
    pub fn tracks(&self, target: &Target) -> Vec<i64> {
        match target {
            Target::Playlist(id) => self.all_tracks(*id),
            Target::Variants(ids) => {
                let Some(playlist) = self.owner(target) else {
                    return Vec::new();
                };
                let set = ids.iter().filter_map(|v| self.variant_tracks.get(v));
                let set: HashSet<i64> = set.flatten().copied().collect();
                let mut tracks = self.all_tracks(playlist.id);
                tracks.retain(|t| set.contains(t));
                tracks
            }
        }
    }

    /// The playlist a target belongs to: its shuffle and jingles count.
    /// `None` = it is gone.
    pub fn owner(&self, target: &Target) -> Option<&Playlist> {
        match target {
            Target::Playlist(id) => self.playlist(*id),
            Target::Variants(ids) => {
                let of: Option<Vec<i64>> = ids
                    .iter()
                    .map(|v| Some(self.variant(*v)?.playlist_id))
                    .collect();
                let of = of?;
                let first = *of.first()?;
                of.iter()
                    .all(|p| *p == first)
                    .then(|| self.playlist(first))?
            }
        }
    }

    /// Whether a target shuffles, `None` = it is gone: the whole playlist with
    /// the Shuffle of All tracks, variants with their own. Several variants
    /// together shuffle if one of them does.
    pub fn shuffles(&self, target: &Target) -> Option<bool> {
        let owner = self.owner(target)?;
        match target {
            Target::Playlist(_) => Some(owner.shuffle),
            Target::Variants(ids) => Some(
                ids.iter()
                    .any(|v| self.variant(*v).is_some_and(|v| v.shuffle)),
            ),
        }
    }

    /// AzuraCast's name of a target, `None` = it is gone. Now playing reports
    /// it, so it must be unique: playlist names cannot have " · ".
    pub fn name(&self, target: &Target) -> Option<String> {
        let playlist = self.owner(target)?;
        match target {
            Target::Playlist(_) => Some(playlist.name.clone()),
            Target::Variants(ids) => Some(format!("{} · v{}", playlist.name, join(ids))),
        }
    }

    /// What listeners and admins see for a target: the playlist's id and
    /// name, and the variants' names for admins.
    pub fn shown(&self, target: &Target) -> Option<Shown> {
        let owner = self.owner(target)?;
        let playlist = (owner.id, owner.name.clone());
        let Target::Variants(ids) = target else {
            return Some((playlist.0, playlist.1, None));
        };
        let names: Vec<&str> = ids
            .iter()
            .filter_map(|v| Some(self.variant(*v)?.name.as_str()))
            .collect();
        Some((playlist.0, playlist.1, Some(names.join(", "))))
    }

    /// The target of the standard: its variants, else the whole playlist.
    pub fn standard(&self) -> Option<Target> {
        let standard = self.playlists.iter().find(|p| p.is_standard)?;
        if self.standard_variants.is_empty() {
            return Some(Target::Playlist(standard.id));
        }
        Some(Target::variants(self.standard_variants.clone()))
    }

    /// Track count and seconds.
    pub fn size(&self, tracks: &[i64]) -> (i64, f64) {
        let length = tracks.iter().filter_map(|t| self.tracks.get(t));
        (tracks.len() as i64, length.map(|t| t.length).sum())
    }

    /// The names of the playlists that have this track.
    pub fn users(&self, track: i64) -> Vec<String> {
        let has = |p: &&Playlist| self.all_tracks(p.id).contains(&track);
        self.playlists
            .iter()
            .filter(has)
            .map(|p| p.name.clone())
            .collect()
    }
}

/// One of AzuraCast's playlists that we made for a target.
#[derive(Debug, Clone, sqlx::FromRow)]
struct AzTarget {
    az_id: i64,
    key: String,
    name: String,
}

async fn az_targets(state: &AppState) -> Result<Vec<AzTarget>> {
    Ok(
        sqlx::query_as("SELECT az_id, key, name FROM az_targets ORDER BY az_id")
            .fetch_all(&state.db)
            .await?,
    )
}

/// The library track with these bytes.
pub async fn by_sha(state: &AppState, sha256: &str) -> Result<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT id FROM library_tracks WHERE sha256 = ?")
            .bind(sha256)
            .fetch_optional(&state.db)
            .await?,
    )
}

/// Puts a library track at the end of a playlist's own tracks. Nothing
/// happens when it is there already.
pub async fn add_own(state: &AppState, playlist: i64, track: i64, user: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_by) \
         SELECT ?, ?, COALESCE(MAX(position), 0) + 1, ? FROM playlist_tracks WHERE playlist_id = ? \
         ON CONFLICT DO NOTHING",
    )
    .bind(playlist)
    .bind(track)
    .bind(user)
    .bind(playlist)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// What the last part of an upload did.
pub struct Added {
    pub track_id: i64,
    /// The library had the file already: it was not stored again.
    pub reused: bool,
}

/// One upload on its way: the parts come one after another.
struct Upload {
    next: u32,
    hash: Sha256,
    user: i64,
    last: std::time::Instant,
}

impl Playlists {
    /// The hash with this part, if it is the next part of its upload.
    fn hash_part(&self, part: &Part<'_>) -> Result<Sha256> {
        let mut uploads = self.uploads.lock().unwrap();
        let limit = std::time::Duration::from_secs(UPLOAD_SECS);
        uploads.retain(|_, u| u.last.elapsed() < limit);
        let mut hash = match uploads.get(&part.upload) {
            _ if part.number == 1 => Sha256::new(),
            Some(u) if u.next == part.number && u.user == part.user => u.hash.clone(),
            // A part is missing, or this server restarted in between.
            _ => return Err(AppError::Conflict("Upload again".to_string())),
        };
        hash.update(&part.data);
        Ok(hash)
    }

    fn part_sent(&self, part: &Part<'_>, hash: Sha256) {
        let upload = Upload {
            next: part.number + 1,
            hash,
            user: part.user,
            last: std::time::Instant::now(),
        };
        self.uploads.lock().unwrap().insert(part.upload, upload);
    }
}

/// Passes one part of an upload into the track library. The last part adds the
/// file to the playlist. A file the library has already is not stored again.
pub async fn upload(state: &AppState, playlist: i64, part: Part<'_>) -> Result<Option<Added>> {
    let station = station(state)?;
    let hash = state.playlists.hash_part(&part)?;
    if part.number < part.count {
        // AzuraCast reads the folder only with the last part.
        station.send_part(LIBRARY, None, &part).await?;
        state.playlists.part_sent(&part, hash);
        return Ok(None);
    }
    state.playlists.uploads.lock().unwrap().remove(&part.upload);
    let sha256 = format!("{:x}", hash.finalize());
    let (id, reused) = match by_sha(state, &sha256).await? {
        // The parts sent before stay in AzuraCast's temp folder, which it empties.
        Some(id) => (id, true),
        None => store(state, &station, &sha256, &part).await?,
    };
    add_own(state, playlist, id, part.user).await?;
    sync_now(state, &mut *state.playlists.lock().await).await;
    Ok(Some(Added {
        track_id: id,
        reused,
    }))
}

/// Sends the last part and puts the new file into the library. True = another
/// upload of the same file came first.
async fn store(
    state: &AppState,
    station: &Station<'_>,
    sha256: &str,
    part: &Part<'_>,
) -> Result<(i64, bool)> {
    let dir = format!("{LIBRARY}/{sha256}");
    let found = match station.send_part(&dir, None, part).await {
        Ok(()) => station.uploaded(&dir).await?,
        // "200 OK" with an error is AzuraCast's answer for an unreadable file.
        Err(e) if e.to_string().contains("200 OK") => None,
        Err(e) => return Err(e),
    };
    // AzuraCast keeps a file without music, with the length 0.
    let Some(mut track) = found.filter(|t| t.length > 0.0) else {
        if let Err(e) = station.delete_dir(&dir).await {
            tracing::warn!("Playlists: could not delete a refused upload: {e}");
        }
        return Err(AppError::BadRequest(format!(
            "{} has no music we can play. It was not added.",
            part.filename
        )));
    };
    station.keep_capitals(&mut track, part.filename).await;
    let added: Option<i64> = sqlx::query_scalar(
        "INSERT INTO library_tracks (id, sha256, size, path, title, artist, length, song_id, added_by) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(track.id)
    .bind(sha256)
    .bind(part.size as i64)
    .bind(&track.path)
    .bind(&track.title)
    .bind(&track.artist)
    .bind(track.length)
    .bind(&track.song_id)
    .bind(part.user)
    .fetch_optional(&state.db)
    .await?;
    if let Some(id) = added {
        return Ok((id, false));
    }
    let first = by_sha(state, sha256).await?.ok_or_else(|| {
        AppError::Conflict("The same file was uploaded at the same time. Upload again".to_string())
    })?;
    // Same name: AzuraCast wrote over the first one's record, nothing to delete.
    if first != track.id {
        station.delete_file(track.id).await?;
    }
    Ok((first, true))
}

/// Deletes a track from the library with its file. It leaves every playlist.
/// Hold [`Playlists::lock`].
pub async fn delete_from_library(state: &AppState, track: &LibraryTrack) -> Result<()> {
    let station = station(state)?;
    let prefix = format!("{LIBRARY}/");
    match track.path.rsplit_once('/') {
        Some((dir, _)) if dir.starts_with(&prefix) => station.delete_dir(dir).await?,
        _ => station.delete_file(track.id).await?,
    }
    let mut tx = state.db.begin().await?;
    for step in [
        "DELETE FROM variant_tracks WHERE track_id = ?",
        "DELETE FROM playlist_tracks WHERE track_id = ?",
        "DELETE FROM library_tracks WHERE id = ?",
    ] {
        sqlx::query(step).bind(track.id).execute(&mut *tx).await?;
    }
    Ok(tx.commit().await?)
}

/// Deletes variant tracks that left their playlist's All tracks, also through
/// a link. A variant that loses a track can change what links it, so it runs
/// until nothing changes.
pub async fn prune_variants(state: &AppState) -> Result<()> {
    loop {
        let lib = Library::load(state).await?;
        let mut gone = Vec::new();
        for v in &lib.variants {
            let all: HashSet<i64> = lib.all_tracks(v.playlist_id).into_iter().collect();
            let set = lib.variant_tracks.get(&v.id).into_iter().flatten();
            gone.extend(set.filter(|t| !all.contains(t)).map(|t| (v.id, *t)));
        }
        if gone.is_empty() {
            return Ok(());
        }
        let mut tx = state.db.begin().await?;
        for (variant, track) in gone {
            sqlx::query("DELETE FROM variant_tracks WHERE variant_id = ? AND track_id = ?")
                .bind(variant)
                .bind(track)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
    }
}

/// Deletes tracks that have been in no playlist for [`UNUSED_DAYS`].
async fn drop_unused(state: &AppState) -> Result<()> {
    for step in [
        "UPDATE library_tracks SET unused_since = datetime('now') WHERE unused_since IS NULL \
         AND id NOT IN (SELECT track_id FROM playlist_tracks)",
        "UPDATE library_tracks SET unused_since = NULL WHERE unused_since IS NOT NULL \
         AND id IN (SELECT track_id FROM playlist_tracks)",
    ] {
        sqlx::query(step).execute(&state.db).await?;
    }
    let old: Vec<LibraryTrack> = sqlx::query_as(
        "SELECT id, path, title, artist, length, song_id, added_by, added_at, unused_since, \
             az_playlists \
         FROM library_tracks WHERE unused_since < datetime('now', ?)",
    )
    .bind(format!("-{UNUSED_DAYS} days"))
    .fetch_all(&state.db)
    .await?;
    for track in old {
        tracing::info!("Playlists: deleting unused track {}", track.path);
        delete_from_library(state, &track).await?;
    }
    Ok(())
}

/// Deletes our AzuraCast playlists from before the track library, see [`reset_old`].
async fn finish_reset(state: &AppState) -> Result<()> {
    let Some(ids) = load::<Vec<i64>>(state, RESET).await? else {
        return Ok(());
    };
    let station = station(state)?;
    for id in ids {
        station.delete_playlist(id).await?;
        if let Err(e) = station.delete_dir(&format!("moafunk/{id}")).await {
            tracing::warn!("Playlists: old folder moafunk/{id}: {e}");
        }
    }
    sqlx::query("DELETE FROM app_settings WHERE key = ?")
        .bind(RESET)
        .execute(&state.db)
        .await?;
    Ok(())
}

// ── AzuraCast ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub id: i64,
    pub song_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    pub length: f64,
    pub path: String,
}

impl Track {
    /// Who uploaded it, from the folder we chose: `moafunk/<playlist>/<user>-<uuid>/…`.
    pub fn added_by(&self) -> Option<i64> {
        let folder = self.path.strip_prefix("moafunk/")?.split('/').nth(1)?;
        folder.split_once('-')?.0.parse().ok()
    }
}

pub struct Azuracast<'a> {
    client: &'a reqwest::Client,
    base: String,
    key: &'a str,
}

/// The connection, `None` when this server has no playlists or an admin turned
/// them off.
pub fn azuracast(state: &AppState) -> Option<Azuracast<'_>> {
    connection(state).filter(|_| state.playlists.is_on())
}

/// [`azuracast`], also while the playlists are off.
fn connection(state: &AppState) -> Option<Azuracast<'_>> {
    let set = |v: &'_ Option<String>| v.as_deref().is_some_and(|v| !v.trim().is_empty());
    let config = &state.config;
    if !set(&config.azuracast_url) || !set(&config.azuracast_api_key) {
        return None;
    }
    Some(Azuracast {
        client: &state.playlists.client,
        base: format!(
            "{}/api",
            config.azuracast_url.as_deref()?.trim_end_matches('/')
        ),
        key: config.azuracast_api_key.as_deref()?,
    })
}

impl Azuracast<'_> {
    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Value> {
        let failed = |e: String| AppError::External(format!("Playlist server: {e}"));
        let response = request
            .header("X-API-Key", self.key)
            .send()
            .await
            .map_err(|e| failed(e.without_url().to_string()))?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|e| failed(e.without_url().to_string()))?;
        let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        // AzuraCast also answers 200 with `success: false`.
        if !status.is_success() || body["success"] == false {
            let message = body["message"].as_str().unwrap_or("no details");
            return Err(failed(format!("{status}: {message}")));
        }
        Ok(body)
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("{}{path}", self.base))
            .timeout(std::time::Duration::from_secs(10))
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        let mut request = self.request(method, path);
        if let Some(body) = body {
            request = request.json(body);
        }
        self.send(request).await
    }
}

/// [`Azuracast`] with the station's path.
pub struct Station<'a> {
    api: Azuracast<'a>,
    name: &'a str,
}

pub fn station(state: &AppState) -> Result<Station<'_>> {
    let api = azuracast(state).ok_or_else(|| {
        let why = match switched_on(state) {
            Some(_) => "Playlists are turned off",
            None => "This server has no playlists",
        };
        AppError::NotFound(why.to_string())
    })?;
    Ok(Station {
        api,
        name: &state.config.azuracast_station,
    })
}

use reqwest::Method;

impl Station<'_> {
    fn path(&self, path: &str) -> String {
        format!("/station/{}{path}", self.name)
    }

    async fn call(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Value> {
        self.api.call(method, &self.path(path), body).await
    }

    async fn playlists(&self) -> Result<Vec<RemotePlaylist>> {
        let list = self.call(Method::GET, "/playlists", None).await?;
        serde_json::from_value(list).map_err(|e| AppError::External(format!("Playlists: {e}")))
    }

    /// A new, disabled playlist. The next sync turns it on.
    pub async fn create(&self, name: &str) -> Result<i64> {
        let body = json!({"name": name, "type": "default", "is_enabled": false, "weight": 3});
        let made = self.call(Method::POST, "/playlists", Some(&body)).await?;
        made["id"]
            .as_i64()
            .ok_or_else(|| AppError::External("The playlist server made no playlist".to_string()))
    }

    /// Deletes the playlist, not its files: they belong to the library.
    pub async fn delete_playlist(&self, id: i64) -> Result<()> {
        match self
            .call(Method::DELETE, &format!("/playlist/{id}"), None)
            .await
        {
            Err(e) if e.to_string().contains("404") => Ok(()),
            done => done.map(drop),
        }
    }

    async fn delete_file(&self, media: i64) -> Result<()> {
        self.call(Method::DELETE, &format!("/file/{media}"), None)
            .await
            .map(drop)
    }

    async fn delete_dir(&self, dir: &str) -> Result<()> {
        let body = json!({"do": "delete", "files": [], "dirs": [dir]});
        self.call(Method::PUT, "/files/batch", Some(&body))
            .await
            .map(drop)
    }

    pub async fn skip(&self) -> Result<()> {
        self.call(Method::POST, "/backend/skip", None)
            .await
            .map(drop)
    }

    /// Skips the track and drops the tracks AzuraCast's player has loaded
    /// ahead. [`Self::skip`] keeps those: after a change of the plan they are
    /// from the old playlist. Needs an API key with all rights.
    pub async fn flush(&self) -> Result<()> {
        self.telnet("next_song.flush_and_skip").await.map(drop)
    }

    /// Puts a file into the player's request queue: it plays when the track
    /// that plays now ends. Returns its request id.
    pub async fn request(&self, file: &str) -> Result<String> {
        // Jingle mode keeps the metadata of the track before: no new now playing.
        // shortcut: AzuraCast's default station folder; read it from the
        // station's storage if a station ever uses another one.
        let uri = format!(
            "annotate:jingle_mode=\"true\":/var/azuracast/stations/{}/{file}",
            self.name
        );
        let lines = self.telnet(&format!("requests.push {uri}")).await?;
        let rid = lines.first().filter(|l| l.trim().parse::<u64>().is_ok());
        rid.map(|l| l.trim().to_string())
            .ok_or_else(|| AppError::External(format!("Playlist player: push: {lines:?}")))
    }

    /// Whether the request still waits in the queue; a playing one does not.
    pub async fn is_queued(&self, rid: &str) -> Result<bool> {
        let lines = self.telnet("requests.queue").await?;
        Ok(lines
            .iter()
            .flat_map(|l| l.split_whitespace())
            .any(|r| r == rid))
    }

    /// A command to AzuraCast's player. Needs an API key with all rights.
    async fn telnet(&self, command: &str) -> Result<Vec<String>> {
        let path = format!("/admin/debug/station/{}/telnet", self.name);
        let body = json!({"command": command});
        let reply = self.api.call(Method::PUT, &path, Some(&body)).await?;
        let lines = reply["logs"].as_array().into_iter().flatten();
        let lines: Vec<String> = lines
            .filter_map(|l| l["context"]["response"].as_array())
            .flatten()
            .filter_map(|l| l.as_str().map(String::from))
            .collect();
        // AzuraCast answers 200 also when the player does not know the command.
        if let Some(error) = lines.iter().find(|l| l.starts_with("ERROR")) {
            return Err(AppError::External(format!("Playlist player: {error}")));
        }
        Ok(lines)
    }

    pub async fn tracks(&self, playlist: i64) -> Result<Vec<Track>> {
        let mut tracks = Vec::new();
        for page in 1.. {
            let query =
                format!("/files/list?rowCount=500&page={page}&flushCache=true&searchPhrase=playlist:{playlist}");
            let list = self.call(Method::GET, &query, None).await?;
            for row in list["rows"].as_array().into_iter().flatten() {
                let track = serde_json::from_value(row["media"].clone())
                    .map_err(|e| AppError::External(format!("Track list: {e}")))?;
                tracks.push(track);
            }
            if page >= list["total_pages"].as_i64().unwrap_or(1) {
                break;
            }
        }
        Ok(tracks)
    }

    /// Deletes one track with the folder it was uploaded into.
    pub async fn delete_track(&self, track: &Track) -> Result<()> {
        match track.path.rsplit_once('/') {
            Some((dir, _)) if track.added_by().is_some() => self.delete_dir(dir).await,
            _ => self.delete_file(track.id).await,
        }
    }

    /// The file of a track, for listening in the browser. `range` is the
    /// browser's header, so it can jump inside the track.
    pub async fn audio(
        &self,
        track: i64,
        range: Option<&axum::http::HeaderValue>,
    ) -> Result<reqwest::Response> {
        let failed = |e: String| AppError::External(format!("Playlist server: {e}"));
        let mut request = self
            .api
            .request(Method::GET, &self.path(&format!("/file/{track}/play")))
            .timeout(std::time::Duration::from_secs(600))
            .header("X-API-Key", self.api.key);
        if let Some(range) = range {
            request = request.header("Range", range);
        }
        let response = request.send().await;
        let response = response.map_err(|e| failed(e.without_url().to_string()))?;
        match response.status() {
            status if status.is_success() => Ok(response),
            reqwest::StatusCode::NOT_FOUND => {
                Err(AppError::NotFound("This track is gone".to_string()))
            }
            status => Err(failed(status.to_string())),
        }
    }

    /// Puts these files into exactly these playlists. An empty list takes them
    /// out of all.
    async fn set_playlists(&self, files: &[&str], playlists: &[i64]) -> Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        let body = json!({"do": "playlist", "playlists": playlists, "files": files, "dirs": []});
        self.call(Method::PUT, "/files/batch", Some(&body))
            .await
            .map(drop)
    }

    /// Puts AzuraCast's order of a playlist that does not shuffle. `tracks` are media ids.
    pub async fn set_order(&self, playlist: i64, tracks: &[i64]) -> Result<()> {
        let path = format!("/playlist/{playlist}/order");
        let rows = self.call(Method::GET, &path, None).await?;
        let place = |media: i64| tracks.iter().position(|t| *t == media);
        let order: serde_json::Map<String, Value> = rows
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let at = place(row["media"]["id"].as_i64()?).unwrap_or(tracks.len());
                Some((row["id"].as_i64()?.to_string(), json!(at + 1)))
            })
            .collect();
        self.call(Method::PUT, &path, Some(&json!({ "order": order })))
            .await
            .map(drop)
    }

    /// Passes one part of an upload on, into `dir`. With `playlist` AzuraCast
    /// adds the file to it.
    async fn send_part(&self, dir: &str, playlist: Option<i64>, part: &Part<'_>) -> Result<()> {
        let text = |v: String| reqwest::multipart::Part::text(v);
        let mut form = reqwest::multipart::Form::new()
            .part("flowIdentifier", text(part.upload.to_string()))
            .part("flowChunkNumber", text(part.number.to_string()))
            .part("flowTotalChunks", text(part.count.to_string()))
            .part("flowTotalSize", text(part.size.to_string()))
            .part("flowCurrentChunkSize", text(part.data.len().to_string()))
            .part("flowFilename", text(part.filename.to_string()))
            .part("currentDirectory", text(dir.to_string()));
        if let Some(playlist) = playlist {
            form = form.part("searchPhrase", text(format!("playlist:{playlist}")));
        }
        let form = form.part(
            "file_data",
            reqwest::multipart::Part::stream(part.data.clone())
                .file_name(part.filename.to_string()),
        );
        let request = self
            .api
            .request(Method::POST, &self.path("/files/upload"))
            // The last part also reads the tags and moves the file.
            .timeout(std::time::Duration::from_secs(180))
            .multipart(form);
        self.api.send(request).await.map(drop)
    }

    /// The newest file in a folder of the library. The upload answer has no id.
    async fn uploaded(&self, dir: &str) -> Result<Option<Track>> {
        let query = format!("/files/list?currentDirectory={dir}&flushCache=true&rowCount=500");
        let list = self.call(Method::GET, &query, None).await?;
        let inside = format!("{dir}/");
        let rows = list["rows"].as_array().into_iter().flatten();
        let tracks = rows.filter_map(|r| serde_json::from_value::<Track>(r["media"].clone()).ok());
        Ok(tracks
            .filter(|t| t.path.starts_with(&inside))
            .max_by_key(|t| t.id))
    }

    /// Passes one part of a jingle on. The last part answers with all
    /// jingles and the id of the new one.
    pub async fn upload(&self, playlist: i64, part: Part<'_>) -> Result<Option<(Vec<Track>, i64)>> {
        let dir = format!("moafunk/{playlist}/{}-{}", part.user, part.upload);
        let sent = self.send_part(&dir, Some(playlist), &part).await;
        if part.number < part.count {
            return sent.map(|_| None);
        }
        let mut tracks = match sent {
            Ok(_) => self.tracks(playlist).await?,
            // "200 OK" with an error is AzuraCast's answer for an unreadable file.
            Err(e) if e.to_string().contains("200 OK") => Vec::new(),
            Err(e) => return Err(e),
        };
        // AzuraCast keeps a file without music, with the length 0.
        let dir = format!("{dir}/");
        let added = tracks
            .iter()
            .position(|t| t.path.starts_with(&dir) && t.length > 0.0);
        if let Some(at) = added {
            self.keep_capitals(&mut tracks[at], part.filename).await;
            let id = tracks[at].id;
            return Ok(Some((tracks, id)));
        }
        if let Err(e) = self.delete_dir(dir.trim_end_matches('/')).await {
            tracing::warn!("Playlists: could not delete a refused upload: {e}");
        }
        Err(AppError::BadRequest(format!(
            "{} has no music we can play. It was not added.",
            part.filename
        )))
    }

    /// Without tags AzuraCast takes the file name as the title, in lower case.
    async fn keep_capitals(&self, track: &mut Track, filename: &str) {
        let stem = filename.rsplit_once('.').map_or(filename, |(stem, _)| stem);
        let title = track.title.as_deref().unwrap_or_default();
        if title == stem || title.to_lowercase() != stem.to_lowercase() {
            return;
        }
        let path = format!("/file/{}", track.id);
        let body = json!({ "title": stem });
        match self.call(Method::PUT, &path, Some(&body)).await {
            Ok(_) => track.title = Some(stem.to_string()),
            Err(e) => tracing::warn!("Playlists: could not set a title: {e}"),
        }
    }

    /// Throws the planned next tracks away, so a changed plan works at once.
    async fn clear_queue(&self) -> Result<()> {
        for row in self.queue().await? {
            if let Some(id) = row.links.self_.rsplit('/').next() {
                self.call(Method::DELETE, &format!("/queue/{id}"), None)
                    .await?;
            }
        }
        Ok(())
    }

    async fn queue(&self) -> Result<Vec<QueueRow>> {
        parse_queue(self.call(Method::GET, "/queue", None).await?)
    }

    /// Whether the station's player (Liquidsoap) and its Icecast run.
    async fn running(&self) -> Result<bool> {
        let status = self.call(Method::GET, "/status", None).await?;
        let status: Services = serde_json::from_value(status)
            .map_err(|e| AppError::External(format!("Station status: {e}")))?;
        Ok(status.backend_running && status.frontend_running)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Services {
    backend_running: bool,
    frontend_running: bool,
}

/// One part of a file on its way to AzuraCast.
pub struct Part<'a> {
    pub user: i64,
    pub upload: uuid::Uuid,
    pub filename: &'a str,
    /// From 1.
    pub number: u32,
    pub count: u32,
    pub size: u64,
    pub data: axum::body::Bytes,
}

#[derive(Debug, Deserialize)]
struct RemotePlaylist {
    id: i64,
    is_enabled: bool,
    #[serde(default)]
    num_songs: i64,
    #[serde(default)]
    total_length: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct Song {
    id: String,
    title: Option<String>,
    artist: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Play {
    played_at: i64,
    duration: f64,
    playlist: Option<String>,
    song: Song,
}

#[derive(Debug, Clone, Deserialize)]
struct NowPlaying {
    is_online: bool,
    now_playing: Option<Play>,
    playing_next: Option<Play>,
}

#[derive(Debug, Clone)]
struct QueueRow {
    /// `None` = AzuraCast sent the row without a time, as for one it is cueing.
    play: Option<Play>,
    links: QueueLinks,
}

/// AzuraCast's queue. One odd row must not fail the whole read: a row without
/// a time has no `play`, a row without a link is left out.
fn parse_queue(rows: Value) -> Result<Vec<QueueRow>> {
    let rows: Vec<Value> =
        serde_json::from_value(rows).map_err(|e| AppError::External(format!("Queue: {e}")))?;
    let rows = rows.into_iter().filter_map(|row| {
        let links: Option<QueueLinks> = serde_json::from_value(row["links"].clone()).ok();
        let Some(links) = links else {
            tracing::warn!("Playlists: queue row without a link: {row}");
            return None;
        };
        let play = serde_json::from_value(row).ok();
        Some(QueueRow { play, links })
    });
    Ok(rows.collect())
}

#[derive(Debug, Clone, Deserialize)]
struct QueueLinks {
    #[serde(rename = "self")]
    self_: String,
}

// ── Now playing ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Title {
    pub title: String,
    pub artist: String,
}

impl From<&Song> for Title {
    fn from(song: &Song) -> Self {
        Title {
            title: song.title.clone().unwrap_or_default(),
            artist: song.artist.clone().unwrap_or_default(),
        }
    }
}

/// A target as shown: playlist id, playlist name, variant names for admins.
pub type Shown = (i64, String, Option<String>);

/// What listeners hear while no show is live.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OnStream {
    #[serde(flatten)]
    pub track: Title,
    pub song_id: String,
    /// The name of our playlist.
    pub playlist: String,
    /// Its id, for the pattern cover; `None` for a name AzuraCast sent that we
    /// do not know.
    pub playlist_id: Option<i64>,
    /// The variants that play, for admins; listeners see only the playlist.
    pub variant: Option<String>,
    /// The variant was picked at random for this time, see [`random_on_air`].
    pub random: bool,
    /// AzuraCast's name of the playlist that gave the track.
    #[serde(skip)]
    pub source: String,
    pub elapsed: i64,
    pub duration: i64,
    /// A jingle plays; the track above is then the last one.
    pub jingle: Option<String>,
    pub next: Option<Title>,
}

#[derive(Debug, Clone, Serialize, PartialEq, sqlx::FromRow)]
pub struct NextShow {
    pub name: String,
    pub date: String,
    pub start_time: String,
}

/// What the poller last saw.
#[derive(Default)]
struct Seen {
    now: Option<NowPlaying>,
    failed: u32,
    /// Track count and seconds by playlist.
    sizes: HashMap<i64, (i64, f64)>,
    /// Jingles from the queue, by its link: now playing never shows them.
    jingles: HashMap<String, Play>,
    /// `played_at` of a skipped track and when it was skipped.
    skipped: Option<(i64, i64)>,
    next_show: Option<NextShow>,
    /// AzuraCast's names of our targets: playlist and variants as shown.
    shown: HashMap<String, Shown>,
    /// AzuraCast's names of what is on now and soon, see [`follow_plan`].
    fits: Option<[Option<String>; 2]>,
    /// Since when they are on, 0 = since before the first poll.
    since: i64,
    closing: Option<Closing>,
}

impl Seen {
    fn down_after(&self) -> u32 {
        if self.now.is_none() {
            START_POLLS
        } else {
            DOWN_AFTER
        }
    }
}

/// The last track of a playlist after a change of the plan, see [`follow_plan`].
#[derive(Clone)]
struct Closing {
    /// `played_at` of the last track.
    of: i64,
    /// The request that plays after it, `None` = nothing.
    rid: Option<String>,
    /// The tracks the player loaded ahead are dropped.
    flushed: bool,
}

#[derive(Default)]
pub struct Playlists {
    client: reqwest::Client,
    seen: std::sync::RwLock<Seen>,
    /// What AzuraCast has, by playlist. The lock also keeps changes in order.
    pushed: tokio::sync::Mutex<HashMap<i64, Value>>,
    /// Uploads into the library on their way, by the app's upload id.
    uploads: std::sync::Mutex<HashMap<uuid::Uuid, Upload>>,
    /// An admin turned the playlists off, see [`switch`].
    off: AtomicBool,
    /// See [`load_switch`].
    switch_file: std::sync::OnceLock<PathBuf>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Health {
    /// No answer yet, see [`START_POLLS`].
    Starting,
    Ok,
    Down,
}

fn on_stream(seen: &Seen, now: i64) -> Option<OnStream> {
    let np = seen.now.as_ref()?;
    let play = np.now_playing.as_ref()?;
    let show = |play: &Play, from: i64, jingle: Option<String>, next: Option<&Play>| {
        let source = play.playlist.clone().unwrap_or_default();
        let (playlist_id, playlist, variant) = match seen.shown.get(&source).cloned() {
            Some((id, name, variant)) => (Some(id), name, variant),
            None => (None, source.clone(), None),
        };
        OnStream {
            track: Title::from(&play.song),
            song_id: play.song.id.clone(),
            playlist,
            playlist_id,
            variant,
            random: false,
            source,
            elapsed: (now - from).clamp(0, play.duration as i64),
            duration: play.duration as i64,
            jingle,
            next: next.map(|n| Title::from(&n.song)),
        }
    };
    // AzuraCast can keep reporting a next track that started already: it is
    // only the next one if it was planned after this one started.
    // After the last track of a playlist, the next one was loaded before the
    // plan changed: it never plays.
    let last = seen
        .closing
        .as_ref()
        .is_some_and(|c| c.of == play.played_at);
    let next = np
        .playing_next
        .as_ref()
        .filter(|n| n.played_at > play.played_at && !last);
    let mut end = play.played_at + play.duration as i64;
    let skipped = seen.skipped.filter(|(of, _)| *of == play.played_at);
    if let Some((_, at)) = skipped {
        end = end.min(at + SKIP_SECS);
    }
    if now < end || play.duration <= 0.0 {
        return Some(show(play, play.played_at, None, next));
    }
    // The track is over and AzuraCast has not reported the next one yet: it
    // looks only every 15 seconds. A jingle comes first, if one was queued.
    let jingle = seen
        .jingles
        .values()
        .filter(|j| (j.played_at - end).abs() <= 30)
        .min_by_key(|j| (j.played_at - end).abs());
    if let Some(jingle) = jingle {
        if now < end + jingle.duration as i64 {
            let name = jingle.song.title.clone().unwrap_or_default();
            return Some(show(play, play.played_at, Some(name), next));
        }
        end += jingle.duration as i64;
    }
    match next {
        Some(next) if now < end + next.duration as i64 + REPORT_SECS => {
            Some(show(next, end, None, None))
        }
        // A skipped track is over: it is not shown while nothing new is reported.
        None if now < end + REPORT_SECS && skipped.is_none() => {
            Some(show(play, play.played_at, None, None))
        }
        _ => None,
    }
}

impl Playlists {
    fn is_on(&self) -> bool {
        !self.off.load(Ordering::Relaxed)
    }

    pub fn health(&self) -> Health {
        let seen = self.seen.read().unwrap();
        if seen.failed >= seen.down_after() {
            Health::Down
        } else if seen.now.is_none() {
            Health::Starting
        } else {
            Health::Ok
        }
    }

    pub fn on_stream(&self, now: DateTime<Utc>) -> Option<OnStream> {
        if self.health() != Health::Ok {
            return None;
        }
        // A track of no playlist is AzuraCast's own filler.
        on_stream(&self.seen.read().unwrap(), now.timestamp()).filter(|s| !s.source.is_empty())
    }

    pub fn next_show(&self) -> Option<NextShow> {
        self.seen.read().unwrap().next_show.clone()
    }

    /// Track count and seconds.
    pub fn size(&self, playlist: i64) -> (i64, f64) {
        let seen = self.seen.read().unwrap();
        seen.sizes.get(&playlist).copied().unwrap_or_default()
    }

    pub fn set_size(&self, playlist: i64, tracks: &[Track]) {
        let size = (tracks.len() as i64, tracks.iter().map(|t| t.length).sum());
        self.seen.write().unwrap().sizes.insert(playlist, size);
    }

    pub fn mark_skipped(&self, now: DateTime<Utc>) {
        let mut seen = self.seen.write().unwrap();
        let play = seen.now.as_ref().and_then(|n| n.now_playing.as_ref());
        seen.skipped = play.map(|p| (p.played_at, now.timestamp()));
    }

    /// AzuraCast still reports the track that was skipped.
    fn is_skipping(&self) -> bool {
        let seen = self.seen.read().unwrap();
        let play = seen.now.as_ref().and_then(|n| n.now_playing.as_ref());
        play.is_some() && seen.skipped.map(|s| s.0) == play.map(|p| p.played_at)
    }

    /// Changes of playlists in AzuraCast run one after another.
    pub async fn lock(&self) -> tokio::sync::MutexGuard<'_, HashMap<i64, Value>> {
        self.pushed.lock().await
    }
}

/// Part of `GET /api/stream/status`, which everybody can read.
#[derive(Serialize)]
pub struct PublicPlaylist {
    state: Health,
    #[serde(flatten)]
    now: Option<OnStream>,
}

/// `None` while a show is live or without playlists.
pub fn public(state: &AppState, live: bool) -> (Option<PublicPlaylist>, Option<NextShow>) {
    if live || azuracast(state).is_none() {
        return (None, None);
    }
    let health = state.playlists.health();
    // Listeners see the playlist, not its variants.
    let now = state.playlists.on_stream(Utc::now()).map(|now| OnStream {
        variant: None,
        random: false,
        ..now
    });
    let next = state.playlists.next_show();
    // Starting is told apart from silence: nobody should stop listening because
    // the API restarts.
    if now.is_none() && health == Health::Ok {
        return (None, next);
    }
    (Some(PublicPlaylist { state: health, now }), next)
}

// ── The admin switch ────────────────────────────────────────────────────────

/// Whether the playlists are on, `None` when this server has none.
pub fn switched_on(state: &AppState) -> Option<bool> {
    connection(state).map(|_| state.playlists.is_on())
}

/// Reads the switch at the start. `file` is in the data folder: this app cannot
/// stop AzuraCast itself, so it writes `on` or `off` there, and the server stops
/// or starts AzuraCast on each change (`azuracast_switch` in staging.sh).
pub async fn load_switch(state: &AppState, file: PathBuf) {
    if connection(state).is_none() {
        return;
    }
    let on = crate::db::is_service_enabled(&state.db, crate::db::PLAYLISTS_ENABLED).await;
    state.playlists.off.store(!on, Ordering::Relaxed);
    let _ = state.playlists.switch_file.set(file);
    // The file can differ from a database that was put back.
    if let Err(e) = tell_server(state, on) {
        tracing::error!("{e}");
    }
}

/// Turns the playlists on or off for everybody. The plan and the music stay.
pub async fn switch(state: &AppState, on: bool) -> Result<()> {
    if switched_on(state).is_none_or(|was| was == on) {
        return Ok(());
    }
    tell_server(state, on)?;
    let value = if on { "true" } else { "false" };
    crate::db::set_setting(&state.db, crate::db::PLAYLISTS_ENABLED, value).await?;
    if on {
        // What the poller saw before it stopped is old.
        *state.playlists.seen.write().unwrap() = Seen::default();
    }
    state.playlists.off.store(!on, Ordering::Relaxed);
    Ok(())
}

fn tell_server(state: &AppState, on: bool) -> Result<()> {
    let Some(file) = state.playlists.switch_file.get() else {
        return Ok(());
    };
    let want = if on { "on" } else { "off" };
    // The server reacts to every write.
    if std::fs::read_to_string(file).is_ok_and(|now| now == want) {
        return Ok(());
    }
    std::fs::write(file, want).map_err(|e| AppError::Internal(format!("Playlists switch: {e}")))
}

/// While the playlists are off: tells the admins once if AzuraCast still runs,
/// because the stream then goes on with its music.
pub(crate) async fn check_stopped(state: &Arc<AppState>, still_up: &mut u32) {
    let Some(azuracast) = connection(state) else {
        return;
    };
    if azuracast.call(Method::GET, "/status", None).await.is_err() {
        *still_up = 0;
        return;
    }
    *still_up += 1;
    if *still_up == STOPPED_AFTER {
        tracing::error!("Playlists are off, but AzuraCast still runs");
        let text = "⚠️ Playlists are off, but the playlist server still runs. The stream can still play its music.";
        crate::telegram_notify::notify(state, text).await;
    }
}

// ── Keeping AzuraCast in step ───────────────────────────────────────────────

/// The entry that plays at `now` (Berlin time) and since when its window
/// runs: of the entries that run, the rarest. Entries with the same rhythm
/// never overlap.
pub fn running(slots: &[Slot], now: NaiveDateTime) -> Option<(&Slot, NaiveDateTime)> {
    slots
        .iter()
        .filter_map(|s| s.running_since(now).map(|since| (s, since)))
        .max_by_key(|(s, _)| s.rarity())
}

/// The running entry is random and its pick gives `source`, AzuraCast's name
/// of the playlist that plays.
pub fn random_on_air(lib: &Library, slots: &[Slot], now: NaiveDateTime, source: &str) -> bool {
    running(slots, now).is_some_and(|(slot, since)| {
        let target = slot.target(since.date());
        slot.target == Mode::Random && target.and_then(|t| lib.name(&t)).as_deref() == Some(source)
    })
}

/// What plays at `now` (Berlin time): the target of the running occurrence,
/// else the standard. `None` = off air.
fn on_now(lib: &Library, slots: &[Slot], now: NaiveDateTime) -> Option<Target> {
    let planned = running(slots, now).and_then(|(slot, since)| slot.target(since.date()));
    planned.or_else(|| lib.standard())
}

/// How far ahead random entries are picked, and so how long the plan runs on
/// without this server.
const PICK_DAYS: i64 = 7;

/// Picks a variant for each occurrence of a random entry that runs now or
/// starts in the next [`PICK_DAYS`]. A pick stays unless its variant left the
/// entry or has no tracks left. Picks of other entries go.
async fn fill_picks(
    state: &AppState,
    lib: &Library,
    slots: &mut [Slot],
    now: NaiveDateTime,
) -> Result<()> {
    let mut changes: Vec<(i64, NaiveDate, Option<i64>)> = Vec::new();
    {
        let mut rng = rand::thread_rng();
        for slot in slots.iter_mut() {
            if slot.target != Mode::Random {
                changes.extend(slot.picks.keys().map(|on| (slot.id, *on, None)));
                slot.picks.clear();
                continue;
            }
            let choices: Vec<i64> = slot
                .variant_ids
                .iter()
                .copied()
                .filter(|v| !lib.tracks(&Target::Variants(vec![*v])).is_empty())
                .collect();
            for on in slot.occurrences(now, now + Duration::days(PICK_DAYS)) {
                let previous = slot.picks.range(..on).next_back().map(|(_, v)| *v);
                // A pick before this one can have changed: twice in a row picks again.
                let repeats = |v: &i64| choices.len() >= 2 && Some(*v) == previous;
                if slot
                    .picks
                    .get(&on)
                    .is_some_and(|v| choices.contains(v) && !repeats(v))
                {
                    continue;
                }
                let picked = pick(&choices, previous, &mut rng);
                match picked {
                    Some(v) => slot.picks.insert(on, v),
                    None => slot.picks.remove(&on),
                };
                changes.push((slot.id, on, picked));
            }
        }
    }
    if changes.is_empty() {
        return Ok(());
    }
    let mut tx = state.db.begin().await?;
    for (slot, on, picked) in changes {
        sqlx::query("DELETE FROM playlist_slot_picks WHERE slot_id = ? AND starts_on = ?")
            .bind(slot)
            .bind(on.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(variant) = picked {
            sqlx::query(
                "INSERT INTO playlist_slot_picks (slot_id, starts_on, variant_id) VALUES (?, ?, ?)",
            )
            .bind(slot)
            .bind(on.to_string())
            .bind(variant)
            .execute(&mut *tx)
            .await?;
        }
    }
    Ok(tx.commit().await?)
}

fn order(shuffle: bool) -> &'static str {
    if shuffle {
        "shuffle"
    } else {
        "sequential"
    }
}

/// What AzuraCast should have for the targets the plan uses. The others are
/// off. The jingles: [`sync_jingles`].
///
/// AzuraCast has no "every 2 weeks" and no order between items. So entries
/// with a rhythm, and every-week entries that a rarer entry cuts into, get
/// dated items for the next [`PICK_DAYS`], without the rarer times. Once and
/// every week without a cut keep plain items, which go on without this server.
fn wanted(lib: &Library, slots: &[Slot], now: NaiveDateTime) -> BTreeMap<Target, Value> {
    let standard = lib.standard();
    let mut items: BTreeMap<Target, Vec<Value>> = BTreeMap::new();
    items.extend(standard.clone().map(|t| (t, Vec::new())));
    let mut add = |target: Target, new: Vec<Value>| {
        // The standard fills every gap, so its own times need no schedule
        // items: it must stay without any to play when nothing is due. Any
        // other playlist without items would play then too: it stays off.
        if Some(&target) != standard.as_ref() && !new.is_empty() {
            items.entry(target).or_default().extend(new);
        }
    };
    for slot in slots {
        let dates = slot.occurrences(now, now + Duration::days(PICK_DAYS));
        let target = match slot.target {
            Mode::All => Target::Playlist(slot.playlist_id),
            Mode::Variants => Target::variants(slot.variant_ids.clone()),
            Mode::Random => {
                // Only picks of occurrences: an edit can leave others behind.
                for on in dates {
                    if let Some(target) = slot.target(on) {
                        add(target, slot.cut_items(on, slots));
                    }
                }
                continue;
            }
        };
        let uncut = |on: &NaiveDate| slot.pieces(*on, slots) == [slot.window_on(*on)];
        let plain = slot.every == 0 || (slot.every == 1 && dates.iter().all(uncut));
        let items = if plain {
            slot.schedule_items()
        } else {
            let items = dates.iter().map(|on| slot.cut_items(*on, slots));
            items.flatten().collect()
        };
        add(target, items);
    }
    items
        .into_iter()
        .filter_map(|(target, items)| {
            let name = lib.name(&target)?;
            let shuffle = lib.shuffles(&target)?;
            let want = json!({
                "name": name, "type": "default", "order": order(shuffle),
                "is_enabled": true, "schedule_items": items,
            });
            Some((target, want))
        })
        .collect()
}

/// Makes AzuraCast's target playlists match `want`: deletes those of deleted
/// playlists, makes new ones and keeps the names in step.
async fn keep_targets(
    state: &AppState,
    station: &Station<'_>,
    lib: &Library,
    want: &BTreeMap<Target, Value>,
    pushed: &mut HashMap<i64, Value>,
) -> Result<Vec<(AzTarget, Target)>> {
    let mut targets = Vec::new();
    for t in az_targets(state).await? {
        match Target::parse(&t.key).filter(|target| lib.name(target).is_some()) {
            Some(target) => targets.push((t, target)),
            None => {
                // Its files stay: they belong to the library.
                station.delete_playlist(t.az_id).await?;
                sqlx::query("DELETE FROM az_targets WHERE az_id = ?")
                    .bind(t.az_id)
                    .execute(&state.db)
                    .await?;
                pushed.remove(&t.az_id);
            }
        }
    }
    let renamed: Vec<(i64, String)> = targets
        .iter()
        .filter_map(|(t, target)| Some((t.az_id, lib.name(target)?)))
        .filter(|(az, name)| {
            targets
                .iter()
                .any(|(t, _)| t.az_id == *az && t.name != *name)
        })
        .collect();
    if !renamed.is_empty() {
        // Names are unique: two playlists can swap theirs.
        let mut tx = state.db.begin().await?;
        for (az, _) in &renamed {
            sqlx::query("UPDATE az_targets SET name = key WHERE az_id = ?")
                .bind(az)
                .execute(&mut *tx)
                .await?;
        }
        for (az, name) in &renamed {
            sqlx::query("UPDATE az_targets SET name = ? WHERE az_id = ?")
                .bind(name)
                .bind(az)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        for (t, _) in &mut targets {
            if let Some((_, name)) = renamed.iter().find(|(az, _)| *az == t.az_id) {
                t.name = name.clone();
            }
        }
    }
    for (target, value) in want {
        let key = target.key();
        if targets.iter().any(|(t, _)| t.key == key) {
            continue;
        }
        let name = value["name"].as_str().unwrap_or_default().to_string();
        let az_id = station.create(&name).await?;
        sqlx::query("INSERT INTO az_targets (az_id, key, name) VALUES (?, ?, ?)")
            .bind(az_id)
            .bind(&key)
            .bind(&name)
            .execute(&state.db)
            .await?;
        targets.push((AzTarget { az_id, key, name }, target.clone()));
    }
    Ok(targets)
}

/// Puts every library file into exactly the targets that are on and have it:
/// one call per set of AzuraCast playlists. `on`: AzuraCast's id and the
/// tracks of each target that is on. Jingles are no library files.
async fn sync_members(
    state: &AppState,
    station: &Station<'_>,
    lib: &Library,
    on: &[(i64, Vec<i64>)],
) -> Result<()> {
    let mut sets: HashMap<i64, BTreeSet<i64>> = HashMap::new();
    for (az, tracks) in on {
        for track in tracks {
            sets.entry(*track).or_default().insert(*az);
        }
    }
    let mut tracks: Vec<&LibraryTrack> = lib.tracks.values().collect();
    tracks.sort_by_key(|t| t.id);
    let mut groups: BTreeMap<Vec<i64>, Vec<&LibraryTrack>> = BTreeMap::new();
    for track in tracks {
        let want: Vec<i64> = sets
            .remove(&track.id)
            .unwrap_or_default()
            .into_iter()
            .collect();
        if track.az_playlists() != want {
            groups.entry(want).or_default().push(track);
        }
    }
    for (set, tracks) in groups {
        let files: Vec<&str> = tracks.iter().map(|t| t.path.as_str()).collect();
        station.set_playlists(&files, &set).await?;
        let mut tx = state.db.begin().await?;
        for track in tracks {
            sqlx::query("UPDATE library_tracks SET az_playlists = ? WHERE id = ?")
                .bind(json!(set).to_string())
                .bind(track.id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

/// Sends AzuraCast what changed. The poller calls it too, so a change that
/// failed is sent again and jingles follow the plan.
pub async fn sync(state: &AppState, pushed: &mut HashMap<i64, Value>) -> Result<()> {
    let station = station(state)?;
    let (lib, mut slots) = (Library::load(state).await?, slots(state).await?);
    let now = berlin(Utc::now());
    fill_picks(state, &lib, &mut slots, now).await?;
    let want = wanted(&lib, &slots, now);
    let targets = keep_targets(state, &station, &lib, &want, pushed).await?;
    let shown = targets
        .iter()
        .filter_map(|(t, target)| Some((t.name.clone(), lib.shown(target)?)));
    state.playlists.seen.write().unwrap().shown = shown.collect();
    let mut plan_changed = Vec::new();
    for (t, target) in &targets {
        let playlist = want.get(target).cloned().unwrap_or_else(|| {
            let shuffle = lib.shuffles(target).unwrap_or(true);
            json!({"name": t.name, "type": "default", "order": order(shuffle),
                   "is_enabled": false, "schedule_items": []})
        });
        let had = pushed.get(&t.az_id).cloned().unwrap_or(Value::Null);
        if had["playlist"] == playlist {
            continue;
        }
        let path = format!("/playlist/{}", t.az_id);
        station.call(Method::PUT, &path, Some(&playlist)).await?;
        plan_changed.push(t.az_id);
        pushed.insert(
            t.az_id,
            json!({"playlist": playlist, "tracks": had["tracks"]}),
        );
    }
    let on_targets: Vec<(i64, Vec<i64>)> = targets
        .iter()
        .filter(|(_, target)| want.contains_key(target))
        .map(|(t, target)| (t.az_id, lib.tracks(target)))
        .collect();
    sync_members(state, &station, &lib, &on_targets).await?;
    let on = on_now(&lib, &slots, berlin(Utc::now()));
    let mut lost = false;
    for (t, target) in &targets {
        let tracks = on_targets.iter().find(|(az, _)| *az == t.az_id);
        let tracks = tracks.map_or(&[][..], |(_, tracks)| tracks.as_slice());
        let had = pushed.get(&t.az_id).map_or(&Value::Null, |p| &p["tracks"]);
        if *had == json!(tracks) && !plan_changed.contains(&t.az_id) {
            continue;
        }
        // AzuraCast keeps a planned track whose file only left the playlist.
        let had: Vec<i64> = serde_json::from_value(had.clone()).unwrap_or_default();
        lost |= on.as_ref() == Some(target) && had.iter().any(|h| !tracks.contains(h));
        let shuffle = lib.shuffles(target).unwrap_or(true);
        if !shuffle && !tracks.is_empty() {
            station.set_order(t.az_id, tracks).await?;
        }
        if let Some(sent) = pushed.get_mut(&t.az_id) {
            sent["tracks"] = json!(tracks);
        }
    }
    let on = on.and_then(|t| Some((lib.owner(&t)?, lib.shuffles(&t)?)));
    let jingles_changed = sync_jingles(state, &station, pushed, on).await?;
    if !plan_changed.is_empty() || lost || jingles_changed {
        station.clear_queue().await?;
    }
    // The music must go on as planned, also when this fails.
    if let Err(e) = sync_sound(&station, pushed, &settings(state).await?).await {
        tracing::warn!("Playlists: sound settings: {e}");
    }
    Ok(())
}

/// Gives [`JINGLES_ON_AIR`] the jingles and the minutes of the playlist that is
/// on now, with the Shuffle of what it plays. One playlist for all of them, so
/// the minutes since the last jingle go on when the next playlist starts.
/// True = changed.
async fn sync_jingles(
    state: &AppState,
    station: &Station<'_>,
    pushed: &mut HashMap<i64, Value>,
    on: Option<(&Playlist, bool)>,
) -> Result<bool> {
    let mut jingles = jingles(state).await?;
    let Some(library) = jingles.id else {
        return Ok(false);
    };
    let on_air = match jingles.on_air {
        Some(id) => id,
        None => {
            let id = station.create(JINGLES_ON_AIR).await?;
            jingles.on_air = Some(id);
            save_jingles(state, &jingles).await?;
            id
        }
    };
    let on = on.filter(|(p, _)| p.plays_jingles());
    let want = match on {
        Some((p, shuffle)) => json!({
            "name": JINGLES_ON_AIR, "type": "once_per_x_minutes", "play_per_minutes": p.jingle_minutes,
            "is_jingle": true, "order": order(shuffle), "is_enabled": true,
        }),
        None => json!({"name": JINGLES_ON_AIR, "is_enabled": false}),
    };
    let picks = on.and_then(|(p, _)| p.picks());
    let sorted = on.filter(|(_, shuffle)| !shuffle).map(|_| &jingles.order);
    let all = json!({"playlist": want, "picks": picks, "sorted": sorted});
    if pushed.get(&on_air) == Some(&all) {
        return Ok(false);
    }
    if on.is_some() {
        let mut tracks = station.tracks(library).await?;
        jingles.sort(&mut tracks);
        let has: Vec<i64> = station.tracks(on_air).await?.iter().map(|t| t.id).collect();
        let wants = |t: &Track| picks.as_ref().is_none_or(|picks| picks.contains(&t.id));
        let (new, old): (Vec<&Track>, Vec<&Track>) = tracks
            .iter()
            .filter(|t| wants(t) != has.contains(&t.id))
            .partition(|t| wants(t));
        let new: Vec<&str> = new.iter().map(|t| t.path.as_str()).collect();
        let old: Vec<&str> = old.iter().map(|t| t.path.as_str()).collect();
        station.set_playlists(&new, &[library, on_air]).await?;
        station.set_playlists(&old, &[library]).await?;
        let path = format!("/playlist/{on_air}");
        station.call(Method::PUT, &path, Some(&want)).await?;
        if sorted.is_some() {
            let ids: Vec<i64> = tracks.iter().map(|t| t.id).collect();
            station.set_order(on_air, &ids).await?;
        }
    } else {
        let path = format!("/playlist/{on_air}");
        station.call(Method::PUT, &path, Some(&want)).await?;
    }
    pushed.insert(on_air, all);
    Ok(true)
}

/// Forgets what plays the jingles got, so the next [`sync`] looks at the files again.
pub fn jingles_changed(jingles: &Jingles, pushed: &mut HashMap<i64, Value>) {
    if let Some(id) = jingles.on_air {
        pushed.remove(&id);
    }
}

/// Fade, loudness and "same artist" are settings of AzuraCast's station. The
/// first two work only after a restart of its player.
async fn sync_sound(
    station: &Station<'_>,
    pushed: &mut HashMap<i64, Value>,
    settings: &Settings,
) -> Result<()> {
    const PATH: &str = "/profile/edit";
    let want = json!({
        "crossfade_type": if settings.fade > 0 { "normal" } else { "none" },
        "crossfade": settings.fade,
        "enable_replaygain_metadata": settings.same_loudness,
        "duplicate_prevention_artist_time_range": settings.artist_minutes,
    });
    if pushed.get(&SOUND) == Some(&want) {
        return Ok(());
    }
    let has = station.call(Method::GET, PATH, None).await?["backend_config"].take();
    let differs = |key: &str| match (has[key].as_f64(), want[key].as_f64()) {
        (Some(has), Some(want)) => has != want,
        _ => has[key] != want[key],
    };
    let restart = ["crossfade_type", "crossfade", "enable_replaygain_metadata"]
        .into_iter()
        .any(differs);
    if restart || differs("duplicate_prevention_artist_time_range") {
        let body = json!({ "backend_config": want });
        station.call(Method::PUT, PATH, Some(&body)).await?;
    }
    // Before the restart: it must never be tried again and again.
    pushed.insert(SOUND, want);
    if restart {
        tracing::info!("Playlists: restarting AzuraCast's player for new sound settings");
        let request = station
            .api
            .request(Method::POST, &station.path("/backend/restart"))
            .timeout(std::time::Duration::from_secs(60));
        station.api.send(request).await?;
    }
    Ok(())
}

/// [`sync`] after a change of a host. The change is saved already; if this
/// fails, the poller tries again.
pub async fn sync_now(state: &AppState, pushed: &mut HashMap<i64, Value>) {
    if let Err(e) = sync(state, pushed).await {
        tracing::warn!("Playlists: not sent yet, the next poll tries again: {e}");
    }
}

async fn poll_now_playing(state: &AppState) -> Result<()> {
    let station = station(state)?;
    let path = format!("/nowplaying/{}", station.name);
    let now = station.api.call(Method::GET, &path, None).await?;
    let now: NowPlaying =
        serde_json::from_value(now).map_err(|e| AppError::External(format!("Now playing: {e}")))?;
    // AzuraCast says offline whenever nothing played since its player started:
    // a new station, or off air after a restart. Only a stopped player is down.
    if !now.is_online && !station.running().await? {
        return Err(AppError::External("The playlist player is off".to_string()));
    }
    let queue = station.queue().await?;
    let mut seen = state.playlists.seen.write().unwrap();
    // A jingle leaves the queue when it starts, or when the plan changes.
    let time = Utc::now().timestamp();
    seen.jingles
        .retain(|_, j| (time - 600..=time + POLL_SECS as i64).contains(&j.played_at));
    // A row without a time cannot bridge a gap yet; the next poll sees its time.
    for row in queue {
        let Some(play) = row.play else { continue };
        if play.playlist.as_deref() == Some(JINGLES_ON_AIR) {
            seen.jingles.insert(row.links.self_, play);
        }
    }
    seen.now = Some(now);
    seen.failed = 0;
    Ok(())
}

/// A row of AzuraCast's history: one start of a track or a jingle.
#[derive(Debug, Deserialize)]
struct HistoryRow {
    sh_id: i64,
    #[serde(flatten)]
    play: Play,
}

/// Counts the starts since the last call per song, in all playlists together,
/// and keeps when and in which playlist each song played last.
/// The very first call counts nothing: numbers begin when this goes live.
async fn count_plays(state: &AppState, now: DateTime<Utc>) -> Result<()> {
    const KEY: &str = "playlist_history";
    let station = station(state)?;
    // Start and id of the last counted row. AzuraCast keeps 14 days.
    let last: Option<(i64, i64)> = load(state, KEY).await?;
    let time = |t: i64| {
        let t = DateTime::from_timestamp(t, 0).unwrap_or(now);
        t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    };
    let (from, to) = (
        time(last.map_or(now.timestamp() - 3600, |(at, _)| at)),
        time(now.timestamp() + 60),
    );
    let mut rows: HashMap<(i64, i64), Play> = HashMap::new();
    for page in 1.. {
        let query = format!("/history?start={from}&end={to}&rowCount=500&page={page}");
        let list = station.call(Method::GET, &query, None).await?;
        let found: Vec<HistoryRow> = serde_json::from_value(list["rows"].clone())
            .map_err(|e| AppError::External(format!("History: {e}")))?;
        rows.extend(
            found
                .into_iter()
                .map(|r| ((r.play.played_at, r.sh_id), r.play)),
        );
        if page >= list["total_pages"].as_i64().unwrap_or(1) {
            break;
        }
    }
    let newest = rows.keys().copied().max();
    let Some(seen) = last else {
        return save(state, KEY, &newest.unwrap_or((now.timestamp(), 0))).await;
    };
    let Some(newest) = newest.filter(|newest| *newest > seen) else {
        return Ok(());
    };
    // Our playlist by AzuraCast's name of a target; jingles have none.
    let lib = Library::load(state).await?;
    let ours: HashMap<String, i64> = az_targets(state)
        .await?
        .into_iter()
        .filter_map(|t| Some((t.name, lib.owner(&Target::parse(&t.key)?)?.id)))
        .collect();
    // Oldest first: the last one played is saved last. The rows counted
    // before only say which playlist played before the first new jingle.
    let mut all: Vec<(&(i64, i64), &Play)> = rows.iter().collect();
    all.sort_by_key(|(row, _)| **row);
    let mut here: Option<i64> = None;
    let mut tx = state.db.begin().await?;
    for (row, play) in all {
        // A row without a playlist is AzuraCast's own filler.
        let Some(name) = play.playlist.as_deref().filter(|n| !n.is_empty()) else {
            continue;
        };
        let jingle = name == JINGLES_ON_AIR;
        if !jingle {
            here = ours.get(name).copied();
        }
        if *row <= seen {
            continue;
        }
        let at = DateTime::from_timestamp(play.played_at, 0)
            .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        sqlx::query(
            "INSERT INTO track_plays (song_id, plays, last_played_at, last_playlist_id) \
             VALUES (?, 1, ?, ?) ON CONFLICT (song_id) DO UPDATE SET plays = plays + 1, \
             last_played_at = excluded.last_played_at, last_playlist_id = excluded.last_playlist_id",
        )
        .bind(&play.song.id)
        .bind(at)
        .bind(ours.get(name))
        .execute(&mut *tx)
        .await?;
        if let (true, Some(playlist)) = (jingle, here) {
            sqlx::query(
                "INSERT INTO jingle_plays (song_id, playlist_id, plays) VALUES (?, ?, 1) \
                 ON CONFLICT (song_id, playlist_id) DO UPDATE SET plays = plays + 1",
            )
            .bind(&play.song.id)
            .bind(playlist)
            .execute(&mut *tx)
            .await?;
        }
    }
    // In the same transaction: no row is counted twice or lost.
    sqlx::query("UPDATE app_settings SET value = ? WHERE key = ?")
        .bind(json!(newest).to_string())
        .bind(KEY)
        .execute(&mut *tx)
        .await?;
    Ok(tx.commit().await?)
}

/// Reads track counts and turns off playlists we do not know (an older
/// database): they would mix with the standard playlist. The one that holds all
/// jingles is off too.
async fn poll_playlists(state: &AppState) -> Result<()> {
    let station = station(state)?;
    let _changes = state.playlists.lock().await;
    let remote = station.playlists().await?;
    let mut known: Vec<i64> = az_targets(state).await?.iter().map(|t| t.az_id).collect();
    known.extend(jingles(state).await?.on_air);
    for p in remote.iter().filter(|p| p.is_enabled) {
        if !known.contains(&p.id) {
            tracing::warn!("Playlists: turning off unknown playlist {}", p.id);
            let off = json!({"is_enabled": false});
            station
                .call(Method::PUT, &format!("/playlist/{}", p.id), Some(&off))
                .await?;
        }
    }
    state.playlists.seen.write().unwrap().sizes = remote
        .iter()
        .map(|p| (p.id, (p.num_songs, p.total_length)))
        .collect();
    Ok(())
}

async fn poll_next_show(state: &AppState, now: DateTime<Utc>) -> Result<()> {
    let local = berlin(now);
    let next: Option<NextShow> = sqlx::query_as(
        "SELECT COALESCE(t.name, s.title) AS name, s.date, s.start_time FROM shows s \
         LEFT JOIN show_templates t ON t.id = s.template_id \
         WHERE s.start_time IS NOT NULL AND s.date || ' ' || s.start_time > ? \
         ORDER BY s.date, s.start_time LIMIT 1",
    )
    .bind(local.format("%Y-%m-%d %H:%M").to_string())
    .fetch_optional(&state.db)
    .await?;
    state.playlists.seen.write().unwrap().next_show = next;
    Ok(())
}

async fn is_live(state: &AppState) -> bool {
    state.stream_state.lock().await.get_status().active
}

/// The entry that started "On time" last, and how often it skipped a track.
pub(crate) type Cut = Option<(i64, NaiveDateTime, u8)>;

/// Starts an entry marked "On time" by skipping the track that still plays,
/// together with the tracks AzuraCast's player has loaded ahead. If an old
/// track still comes after that, it is skipped as soon as AzuraCast reports it.
async fn cut_on_time(state: &AppState, now: DateTime<Utc>, done: &mut Cut) -> Result<()> {
    let local = berlin(now);
    let slots = slots(state).await?;
    let Some((slot, since)) = running(&slots, local).filter(|(s, _)| s.cut) else {
        return Ok(());
    };
    let skips = match *done {
        Some((id, at, skips)) if (id, at) == (slot.id, since) => skips,
        _ => 0,
    };
    if skips == 2 || local - since > Duration::minutes(1) || state.playlists.is_skipping() {
        return Ok(());
    }
    // A random entry without a pick: the standard plays, nothing to cut.
    let Some(target) = slot.target(since.date()) else {
        return Ok(());
    };
    let lib = Library::load(state).await?;
    let playing = state.playlists.on_stream(now).map(|s| s.source);
    if playing == lib.name(&target) || lib.tracks(&target).is_empty() || is_live(state).await {
        return Ok(());
    }
    *done = Some((slot.id, since, skips + 1));
    station(state)?.flush().await?;
    state.playlists.mark_skipped(now);
    Ok(())
}

/// A track that AzuraCast's player loaded before the plan changed: it is from
/// another playlist than the ones in `on`, or plays while off air, and it has
/// only just started.
fn is_left_over(play: &Play, on: [Option<&str>; 2], now: i64) -> bool {
    is_old(play, on) && (0..=REPORT_SECS).contains(&(now - play.played_at))
}

/// A track of a playlist that is not on, see [`is_left_over`]. A track of no
/// playlist is AzuraCast's own filler.
fn is_old(play: &Play, on: [Option<&str>; 2]) -> bool {
    let Some(name) = play.playlist.as_deref().filter(|n| !n.is_empty()) else {
        return false;
    };
    let fits = on
        .iter()
        .flatten()
        .any(|on| name == *on || name == JINGLES_ON_AIR);
    !fits
}

/// After a change of the plan, the track that plays now is the last one of
/// its playlist. A closing item plays right after it, see [`close`]. When it
/// starts, the tracks the player loaded ahead are dropped. A track that the
/// player started after the change is dropped at once.
async fn follow_plan(state: &AppState, now: DateTime<Utc>) -> Result<()> {
    let (lib, slots) = (Library::load(state).await?, slots(state).await?);
    let on = on_now(&lib, &slots, berlin(now));
    // AzuraCast plays the standard in the times of an empty playlist.
    if on.as_ref().is_some_and(|t| lib.tracks(t).is_empty()) {
        return Ok(());
    }
    // AzuraCast starts a playlist a little early: it plans by the time a track
    // will start. So the one that is on soon fits too.
    let soon = on_now(&lib, &slots, berlin(now + Duration::seconds(REPORT_SECS)));
    let fits = [on, soon].map(|t| t.and_then(|t| lib.name(&t)));
    let (play, since, closing) = {
        let mut seen = state.playlists.seen.write().unwrap();
        if seen.fits.as_ref() != Some(&fits) {
            // Before the first poll nothing changed: what plays may end.
            seen.since = if seen.fits.is_some() {
                now.timestamp()
            } else {
                0
            };
            seen.fits = Some(fits.clone());
        }
        let play = seen.now.as_ref().and_then(|n| n.now_playing.clone());
        (play, seen.since, seen.closing.clone())
    };
    if is_live(state).await {
        return Ok(());
    }
    let station = station(state)?;
    if let Some(Closing {
        rid: Some(rid),
        flushed: false,
        ..
    }) = &closing
    {
        if !station.is_queued(rid).await? {
            station.flush().await?;
            state.playlists.mark_skipped(Utc::now());
            let mut seen = state.playlists.seen.write().unwrap();
            if let Some(c) = seen.closing.as_mut() {
                c.flushed = true;
            }
        }
        return Ok(());
    }
    let Some(play) = play.filter(|_| !state.playlists.is_skipping()) else {
        return Ok(());
    };
    let on = [fits[0].as_deref(), fits[1].as_deref()];
    // AzuraCast reports a start some seconds late: a track that started just
    // before the change may count as one after it.
    if play.played_at > since && is_left_over(&play, on, now.timestamp()) {
        station.flush().await?;
        state.playlists.mark_skipped(now);
        return Ok(());
    }
    // A reported track whose time is over is not the one that plays.
    let plays = play.played_at as f64 + play.duration > now.timestamp() as f64;
    let closed = closing.is_some_and(|c| c.of == play.played_at);
    if !is_old(&play, on) || !plays || closed {
        return Ok(());
    }
    let off = fits.iter().all(Option::is_none);
    let closer = close(state, &station, &lib, &play, off).await?;
    let mut seen = state.playlists.seen.write().unwrap();
    if let Some((_, jingle)) = &closer {
        let end = play.played_at + play.duration as i64;
        let jingle = Play {
            played_at: end,
            ..jingle.clone()
        };
        seen.jingles.insert(format!("closing {end}"), jingle);
    }
    seen.closing = Some(Closing {
        of: play.played_at,
        rid: closer.map(|(rid, _)| rid),
        flushed: false,
    });
    Ok(())
}

/// Puts what plays after the last track of a playlist into the player's
/// request queue: one of the playlist's jingles, if it plays jingles. Off air
/// without one, AzuraCast's silent filler, so the loaded tracks can go before
/// they start. `None` = nothing: the next playlist follows its last track.
async fn close(
    state: &AppState,
    station: &Station<'_>,
    lib: &Library,
    play: &Play,
    off: bool,
) -> Result<Option<(String, Play)>> {
    use rand::seq::SliceRandom;
    // A variant's name is "<playlist> · v<ids>".
    let name = play.playlist.as_deref().unwrap_or_default();
    let name = name.split(" · ").next().unwrap_or(name);
    let ending = lib.playlists.iter().find(|p| p.name == name && p.jingles);
    let mut jingle = None;
    if let (Some(ending), Some(all)) = (ending, jingles(state).await?.id) {
        let picks = ending.picks();
        let tracks = station.tracks(all).await?;
        let wanted: Vec<&Track> = tracks
            .iter()
            .filter(|t| picks.as_ref().is_none_or(|p| p.contains(&t.id)))
            .collect();
        jingle = wanted.choose(&mut rand::thread_rng()).map(|t| (*t).clone());
    }
    let file = match &jingle {
        Some(t) => format!("media/{}", t.path),
        None if off => "config/fallback.flac".to_string(),
        None => return Ok(None),
    };
    let rid = station.request(&file).await?;
    Ok(Some((
        rid,
        Play {
            played_at: 0,
            duration: jingle.as_ref().map_or(0.0, |t| t.length),
            playlist: Some(JINGLES_ON_AIR.to_string()),
            song: Song {
                id: jingle
                    .as_ref()
                    .map(|t| t.song_id.clone())
                    .unwrap_or_default(),
                title: jingle.and_then(|t| t.title),
                artist: None,
            },
        },
    )))
}

/// One round of the poller. `round` counts up from 0.
pub(crate) async fn poll(state: &AppState, round: u64, cut_done: &mut Cut) {
    let now = Utc::now();
    if let Err(e) = poll_next_show(state, now).await {
        tracing::warn!("Playlists: next show: {e}");
    }
    if let Err(e) = poll_now_playing(state).await {
        let mut seen = state.playlists.seen.write().unwrap();
        seen.failed += 1;
        if seen.failed == seen.down_after() {
            tracing::warn!("Playlists are down: {e}");
        }
        return;
    }
    let local = berlin(now);
    let rest = async {
        if round.is_multiple_of(6) {
            poll_playlists(state).await?;
            count_plays(state, now).await?;
        }
        let mut pushed = state.playlists.lock().await;
        if round.is_multiple_of(6) {
            finish_reset(state).await?;
            drop_unused(state).await?;
        }
        // A window is at most 24 hours: one that started before yesterday is over.
        sqlx::query("DELETE FROM playlist_slot_picks WHERE starts_on < ?")
            .bind((local.date() - Duration::days(1)).to_string())
            .execute(&state.db)
            .await?;
        for slot in slots(state).await?.iter().filter(|s| s.is_over(local)) {
            sqlx::query("DELETE FROM playlist_slots WHERE id = ?")
                .bind(slot.id)
                .execute(&state.db)
                .await?;
        }
        sync(state, &mut pushed).await?;
        drop(pushed);
        cut_on_time(state, now, cut_done).await?;
        follow_plan(state, now).await
    };
    if let Err(e) = rest.await {
        tracing::warn!("Playlists: {e}");
    }
}

pub fn spawn_poller(state: Arc<AppState>) {
    if connection(&state).is_none() {
        tracing::info!("Playlists disabled (no AZURACAST_URL and AZURACAST_API_KEY)");
        return;
    }
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(POLL_SECS));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut cut_done = None;
        let mut round: u64 = 0;
        let mut still_up = 0;
        loop {
            interval.tick().await;
            if !state.playlists.is_on() {
                // Turned on again, everything is read anew.
                (round, cut_done) = (0, None);
                check_stopped(&state, &mut still_up).await;
                continue;
            }
            still_up = 0;
            poll(&state, round, &mut cut_done).await;
            round = round.wrapping_add(1);
        }
    });
}

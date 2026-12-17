//! The music when no show is live. AzuraCast plays it; our database holds the
//! plan and this module keeps AzuraCast in step with it.
//!
//! Exactly one playlist plays at a time: the one that the week plan has for
//! this time, else the standard playlist. Without a standard, nothing plays
//! then and the station is off air. AzuraCast gets the planned times as
//! schedule items, so the plan also goes on while this server restarts. The
//! standard playlist has no schedule items, which AzuraCast plays only when no
//! scheduled playlist is due.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Timelike, Utc};
use chrono_tz::Europe::Berlin;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

use crate::{AppError, AppState, Result};

/// AzuraCast's name of the playlist that holds all jingles. It never plays.
pub const JINGLES_NAME: &str = "Moafunk jingles";
/// AzuraCast's name of the playlist that plays them: it gets the jingles and the
/// minutes of the playlist that is on now. Hosts cannot use both names.
pub const JINGLES_ON_AIR: &str = "Moafunk jingles on air";
/// `playlist_plays` has the jingles under this id.
pub const JINGLES: i64 = 0;
/// Where [`sync`] remembers the sound settings it sent.
const SOUND: i64 = 0;
const WEEK: i64 = 7 * 24 * 60;
const POLL_SECS: u64 = 5;
/// The playlists count as down after this many failed polls in a row.
const DOWN_AFTER: u32 = 2;
/// Until AzuraCast has really skipped a track.
const SKIP_SECS: i64 = 2;
/// AzuraCast reports a new track within this time. Later, it plays its own
/// filler: no playlist plays, the station is off air.
const REPORT_SECS: i64 = 30;

// ── Plan ────────────────────────────────────────────────────────────────────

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
    /// Monday of the one week it plays in, `None` = every week.
    pub week: Option<NaiveDate>,
    /// Starts on time and cuts the current track.
    pub cut: bool,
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
}

impl From<SlotRow> for Slot {
    fn from(r: SlotRow) -> Self {
        Slot {
            id: r.id,
            playlist_id: r.playlist_id,
            days: r.days.split(',').filter_map(|d| d.parse().ok()).collect(),
            start: r.start_time,
            end: r.end_time,
            week: r.week.and_then(|w| w.parse().ok()),
            cut: r.cut,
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

    /// (day, start, end) per day in minutes: [`absolute`] for "only once",
    /// else of the week.
    fn windows(&self) -> impl Iterator<Item = (u32, i64, i64)> + '_ {
        let length = self.length();
        let week = self.week.map_or(0, |w| absolute(w.into()));
        self.days.iter().map(move |day| {
            let start = week + i64::from(day - 1) * 24 * 60 + minutes(&self.start);
            (*day, start, start + length)
        })
    }

    /// The day of this entry that `other` overlaps, `None` = no overlap.
    pub fn taken_by(&self, other: &Slot) -> Option<u32> {
        let once = self.week.is_some() && other.week.is_some();
        for (_, start, end) in self.windows() {
            for (day, o_start, o_end) in other.windows() {
                let hit = if once {
                    start < o_end && o_start < end
                } else {
                    let (s, o) = (start.rem_euclid(WEEK), o_start.rem_euclid(WEEK));
                    let (e, o_e) = (s + end - start, o + o_end - o_start);
                    [-WEEK, 0, WEEK].iter().any(|w| s < o_e + w && o + w < e)
                };
                if hit {
                    return Some(day);
                }
            }
        }
        None
    }

    /// When the running window began, `None` = it does not play at `now`.
    pub fn running_since(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        let at = absolute(now);
        let since = self.windows().find_map(|(_, start, end)| {
            let since = if self.week.is_some() {
                at - start
            } else {
                (at - start).rem_euclid(WEEK)
            };
            (0..end - start).contains(&since).then_some(since)
        })?;
        let minute = now.with_second(0)?.with_nanosecond(0)?;
        Some(minute - Duration::minutes(since))
    }

    /// Only once, and the last window is over.
    fn is_over(&self, now: NaiveDateTime) -> bool {
        let at = absolute(now);
        self.week.is_some() && self.windows().all(|(_, _, end)| end <= at)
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
    pub is_standard: bool,
    track_order: String,
}

impl Playlist {
    /// Tracks in the host's order, new ones at the end. AzuraCast loses the
    /// order while it shuffles, so we keep it.
    pub fn sort_tracks(&self, tracks: &mut [Track]) {
        sort_by(
            &serde_json::from_str::<Vec<i64>>(&self.track_order).unwrap_or_default(),
            tracks,
        );
    }

    /// The jingles it plays, `None` = all.
    pub fn picks(&self) -> Option<Vec<i64>> {
        serde_json::from_str(self.jingle_picks.as_deref()?).ok()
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
        // `id` is AzuraCast's id.
        "CREATE TABLE IF NOT EXISTS playlists (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE COLLATE NOCASE,
            created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
            shuffle INTEGER NOT NULL DEFAULT 1,
            jingles INTEGER NOT NULL DEFAULT 1,
            jingle_minutes INTEGER NOT NULL DEFAULT 20,
            jingle_picks TEXT,
            is_standard INTEGER NOT NULL DEFAULT 0,
            track_order TEXT NOT NULL DEFAULT '[]',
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
        "CREATE TABLE IF NOT EXISTS playlist_plays (
            playlist_id INTEGER NOT NULL,
            song_id TEXT NOT NULL,
            plays INTEGER NOT NULL,
            PRIMARY KEY (playlist_id, song_id)
        )",
    ] {
        sqlx::query(table).execute(pool).await?;
    }
    Ok(())
}

pub async fn all(state: &AppState) -> Result<Vec<Playlist>> {
    Ok(sqlx::query_as(
        "SELECT p.*, u.username AS created_by_name FROM playlists p \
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
    Ok(rows.into_iter().map(Slot::from).collect())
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

/// How often each song played in this playlist, see [`count_plays`].
pub async fn plays(state: &AppState, playlist: i64) -> Result<HashMap<String, i64>> {
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT song_id, plays FROM playlist_plays WHERE playlist_id = ?")
            .bind(playlist)
            .fetch_all(&state.db)
            .await?;
    Ok(rows.into_iter().collect())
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

/// The connection, `None` when this server has no playlists.
pub fn azuracast(state: &AppState) -> Option<Azuracast<'_>> {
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
    let api = azuracast(state)
        .ok_or_else(|| AppError::NotFound("This server has no playlists".to_string()))?;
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

    /// Deletes the playlist and its files.
    pub async fn delete(&self, id: i64) -> Result<()> {
        self.call(Method::DELETE, &format!("/playlist/{id}"), None)
            .await?;
        self.delete_dir(&format!("moafunk/{id}")).await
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
        let path = format!("/admin/debug/station/{}/telnet", self.name);
        let body = json!({"command": "next_song.flush_and_skip"});
        let reply = self.api.call(Method::PUT, &path, Some(&body)).await?;
        // AzuraCast answers 200 also when the player does not know the command.
        let lines = reply["logs"].as_array().into_iter().flatten();
        let lines = lines
            .filter_map(|l| l["context"]["response"].as_array())
            .flatten();
        if let Some(error) = lines
            .filter_map(Value::as_str)
            .find(|l| l.starts_with("ERROR"))
        {
            return Err(AppError::External(format!("Playlist player: {error}")));
        }
        Ok(())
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
            _ => self
                .call(Method::DELETE, &format!("/file/{}", track.id), None)
                .await
                .map(drop),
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

    /// Puts these files into exactly these playlists.
    async fn set_playlists(&self, tracks: &[&Track], playlists: &[i64]) -> Result<()> {
        if tracks.is_empty() {
            return Ok(());
        }
        let files: Vec<&str> = tracks.iter().map(|t| t.path.as_str()).collect();
        let body = json!({"do": "playlist", "playlists": playlists, "files": files, "dirs": []});
        self.call(Method::PUT, "/files/batch", Some(&body))
            .await
            .map(drop)
    }

    /// Puts AzuraCast's order of a playlist that does not shuffle.
    pub async fn set_order(&self, playlist: i64, tracks: &[Track]) -> Result<()> {
        let path = format!("/playlist/{playlist}/order");
        let rows = self.call(Method::GET, &path, None).await?;
        let place = |media: i64| tracks.iter().position(|t| t.id == media);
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

    /// Passes one part of an upload on. The last part answers
    /// with all tracks of the playlist, the new one included.
    pub async fn upload(&self, playlist: i64, part: Part<'_>) -> Result<Option<Vec<Track>>> {
        let dir = format!("moafunk/{playlist}/{}-{}", part.user, part.upload);
        let len = part.data.len();
        let text = |v: String| reqwest::multipart::Part::text(v);
        let form = reqwest::multipart::Form::new()
            .part("flowIdentifier", text(part.upload.to_string()))
            .part("flowChunkNumber", text(part.number.to_string()))
            .part("flowTotalChunks", text(part.count.to_string()))
            .part("flowTotalSize", text(part.size.to_string()))
            .part("flowCurrentChunkSize", text(len.to_string()))
            .part("flowFilename", text(part.filename.to_string()))
            .part("currentDirectory", text(dir.clone()))
            .part("searchPhrase", text(format!("playlist:{playlist}")))
            .part(
                "file_data",
                reqwest::multipart::Part::stream(part.data).file_name(part.filename.to_string()),
            );
        let request = self
            .api
            .request(Method::POST, &self.path("/files/upload"))
            // The last part also reads the tags and moves the file.
            .timeout(std::time::Duration::from_secs(180))
            .multipart(form);
        let sent = self.api.send(request).await;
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
            return Ok(Some(tracks));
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
        let rows = self.call(Method::GET, "/queue", None).await?;
        serde_json::from_value(rows).map_err(|e| AppError::External(format!("Queue: {e}")))
    }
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
    #[serde(default)]
    song_history: Vec<Value>,
}

#[derive(Debug, Clone, Deserialize)]
struct QueueRow {
    #[serde(flatten)]
    play: Play,
    links: QueueLinks,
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

/// What listeners hear while no show is live.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OnStream {
    #[serde(flatten)]
    pub track: Title,
    pub song_id: String,
    pub playlist: String,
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
}

#[derive(Default)]
pub struct Playlists {
    client: reqwest::Client,
    seen: std::sync::RwLock<Seen>,
    /// What AzuraCast has, by playlist. The lock also keeps changes in order.
    pushed: tokio::sync::Mutex<HashMap<i64, Value>>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Health {
    /// Not polled yet.
    Starting,
    Ok,
    Down,
}

fn on_stream(seen: &Seen, now: i64) -> Option<OnStream> {
    let np = seen.now.as_ref()?;
    let play = np.now_playing.as_ref()?;
    let show = |play: &Play, from: i64, jingle: Option<String>, next: Option<&Play>| OnStream {
        track: Title::from(&play.song),
        song_id: play.song.id.clone(),
        playlist: play.playlist.clone().unwrap_or_default(),
        elapsed: (now - from).clamp(0, play.duration as i64),
        duration: play.duration as i64,
        jingle,
        next: next.map(|n| Title::from(&n.song)),
    };
    // AzuraCast can keep reporting a next track that started already: it is
    // only the next one if it was planned after this one started.
    let next = np
        .playing_next
        .as_ref()
        .filter(|n| n.played_at > play.played_at);
    let mut end = play.played_at + play.duration as i64;
    if let Some((_, at)) = seen.skipped.filter(|(of, _)| *of == play.played_at) {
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
        None if now < end + REPORT_SECS => Some(show(play, play.played_at, None, None)),
        _ => None,
    }
}

impl Playlists {
    pub fn health(&self) -> Health {
        let seen = self.seen.read().unwrap();
        if seen.failed >= DOWN_AFTER {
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
        on_stream(&self.seen.read().unwrap(), now.timestamp()).filter(|s| !s.playlist.is_empty())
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
    let now = state.playlists.on_stream(Utc::now());
    let next = state.playlists.next_show();
    // Starting is told apart from silence: nobody should stop listening because
    // the API restarts.
    if now.is_none() && health == Health::Ok {
        return (None, next);
    }
    (Some(PublicPlaylist { state: health, now }), next)
}

// ── Keeping AzuraCast in step ───────────────────────────────────────────────

/// The entry that plays at `now` (Berlin time) and since when.
pub fn running(slots: &[Slot], now: NaiveDateTime) -> Option<(&Slot, NaiveDateTime)> {
    slots
        .iter()
        .find_map(|s| s.running_since(now).map(|since| (s, since)))
}

/// The playlist that plays at `now` (Berlin time): the planned one, else the
/// standard. `None` = off air.
fn on_now<'a>(
    playlists: &'a [Playlist],
    slots: &[Slot],
    now: NaiveDateTime,
) -> Option<&'a Playlist> {
    let planned = running(slots, now).map(|(s, _)| s.playlist_id);
    playlists
        .iter()
        .find(|p| planned.map_or(p.is_standard, |id| id == p.id))
}

fn order(shuffle: bool) -> &'static str {
    if shuffle {
        "shuffle"
    } else {
        "sequential"
    }
}

/// What AzuraCast should have, by playlist. The jingles: [`sync_jingles`].
fn wanted(playlists: &[Playlist], slots: &[Slot]) -> Vec<(i64, Value)> {
    playlists
        .iter()
        .map(|p| {
            // The standard playlist fills every gap, so its own times need no
            // schedule items: it must stay without any to play when nothing is due.
            let items: Vec<Value> = slots
                .iter()
                .filter(|s| s.playlist_id == p.id && !p.is_standard)
                .flat_map(Slot::schedule_items)
                .collect();
            (
                p.id,
                json!({
                    "name": p.name, "type": "default", "order": order(p.shuffle),
                    "is_enabled": p.is_standard || !items.is_empty(), "schedule_items": items,
                }),
            )
        })
        .collect()
}

/// Sends AzuraCast what changed. The poller calls it too, so a change that
/// failed is sent again and jingles follow the plan.
pub async fn sync(state: &AppState, pushed: &mut HashMap<i64, Value>) -> Result<()> {
    let station = station(state)?;
    let (playlists, slots) = (all(state).await?, slots(state).await?);
    let mut plan_changed = false;
    for (id, want) in wanted(&playlists, &slots) {
        if pushed.get(&id) == Some(&want) {
            continue;
        }
        station
            .call(Method::PUT, &format!("/playlist/{id}"), Some(&want))
            .await?;
        plan_changed = true;
        pushed.insert(id, want);
    }
    let on = on_now(&playlists, &slots, berlin(Utc::now()));
    plan_changed |= sync_jingles(state, &station, pushed, on).await?;
    if plan_changed {
        station.clear_queue().await?;
    }
    // The music must go on as planned, also when this fails.
    if let Err(e) = sync_sound(&station, pushed, &settings(state).await?).await {
        tracing::warn!("Playlists: sound settings: {e}");
    }
    Ok(())
}

/// Gives [`JINGLES_ON_AIR`] the jingles, the minutes and the order of the
/// playlist that is on now. One playlist for all of them, so the minutes since
/// the last jingle go on when the next playlist starts. True = changed.
async fn sync_jingles(
    state: &AppState,
    station: &Station<'_>,
    pushed: &mut HashMap<i64, Value>,
    on: Option<&Playlist>,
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
    let on = on.filter(|p| p.jingles);
    let want = match on {
        Some(p) => json!({
            "name": JINGLES_ON_AIR, "type": "once_per_x_minutes", "play_per_minutes": p.jingle_minutes,
            "is_jingle": true, "order": order(p.shuffle), "is_enabled": true,
        }),
        None => json!({"name": JINGLES_ON_AIR, "is_enabled": false}),
    };
    let picks = on.and_then(Playlist::picks);
    let sorted = on.filter(|p| !p.shuffle).map(|_| &jingles.order);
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
        station.set_playlists(&new, &[library, on_air]).await?;
        station.set_playlists(&old, &[library]).await?;
        let path = format!("/playlist/{on_air}");
        station.call(Method::PUT, &path, Some(&want)).await?;
        if sorted.is_some() {
            station.set_order(on_air, &tracks).await?;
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
    // A new station that never played a track says offline, too: then nothing
    // plays yet, and hosts must still be able to make the first playlist.
    if !now.is_online && !now.song_history.is_empty() {
        return Err(AppError::External("The playlist player is off".to_string()));
    }
    let queue = station.queue().await?;
    let mut seen = state.playlists.seen.write().unwrap();
    // A jingle leaves the queue when it starts, or when the plan changes.
    let time = Utc::now().timestamp();
    seen.jingles
        .retain(|_, j| (time - 600..=time + POLL_SECS as i64).contains(&j.played_at));
    for row in queue {
        if row.play.playlist.as_deref() == Some(JINGLES_ON_AIR) {
            seen.jingles.insert(row.links.self_, row.play);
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

/// Counts the starts since the last call per playlist and song. The very first
/// call counts nothing: numbers begin when this goes live.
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
    let playlists: HashMap<String, i64> = all(state)
        .await?
        .into_iter()
        .map(|p| (p.name, p.id))
        .chain([(JINGLES_ON_AIR.to_string(), JINGLES)])
        .collect();
    let mut tx = state.db.begin().await?;
    for (_, play) in rows.iter().filter(|(row, _)| **row > seen) {
        let Some(playlist) = play.playlist.as_ref().and_then(|name| playlists.get(name)) else {
            continue;
        };
        sqlx::query(
            "INSERT INTO playlist_plays (playlist_id, song_id, plays) VALUES (?, ?, 1) \
             ON CONFLICT (playlist_id, song_id) DO UPDATE SET plays = plays + 1",
        )
        .bind(playlist)
        .bind(&play.song.id)
        .execute(&mut *tx)
        .await?;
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
    let mut known: Vec<i64> = all(state).await?.iter().map(|p| p.id).collect();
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
    let name = all(state)
        .await?
        .into_iter()
        .find(|p| p.id == slot.playlist_id)
        .map(|p| p.name);
    let playing = state.playlists.on_stream(now).map(|s| s.playlist);
    if playing == name || state.playlists.size(slot.playlist_id).0 == 0 || is_live(state).await {
        return Ok(());
    }
    *done = Some((slot.id, since, skips + 1));
    station(state)?.flush().await?;
    state.playlists.mark_skipped(now);
    Ok(())
}

/// A track that AzuraCast's player loaded before the plan changed: it is from
/// another playlist than the ones in `on`, or plays while off air, and it has
/// only just started. A track that played already before the change may end.
fn is_left_over(play: &Play, on: [Option<&str>; 2], now: i64) -> bool {
    // A track of no playlist is AzuraCast's own filler.
    let Some(name) = play.playlist.as_deref().filter(|n| !n.is_empty()) else {
        return false;
    };
    let fits = on
        .iter()
        .flatten()
        .any(|on| name == *on || name == JINGLES_ON_AIR);
    !fits && (0..=REPORT_SECS).contains(&(now - play.played_at))
}

/// Drops the old playlist's tracks that AzuraCast's player loaded ahead, so a
/// change of the plan works once the track that plays now ends.
async fn drop_left_over(state: &AppState, now: DateTime<Utc>) -> Result<()> {
    let (playlists, slots) = (all(state).await?, slots(state).await?);
    let on = on_now(&playlists, &slots, berlin(now));
    // AzuraCast starts a playlist a little early: it plans by the time a track
    // will start. So the one that is on soon fits too.
    let soon = Duration::seconds(REPORT_SECS);
    let soon = on_now(&playlists, &slots, berlin(now + soon));
    // AzuraCast plays the standard in the times of an empty playlist.
    if on.is_some_and(|p| state.playlists.size(p.id).0 == 0) || state.playlists.is_skipping() {
        return Ok(());
    }
    let play = {
        let seen = state.playlists.seen.read().unwrap();
        seen.now.as_ref().and_then(|n| n.now_playing.clone())
    };
    let on = [on, soon].map(|p| p.map(|p| p.name.as_str()));
    if !play.is_some_and(|p| is_left_over(&p, on, now.timestamp())) || is_live(state).await {
        return Ok(());
    }
    station(state)?.flush().await?;
    state.playlists.mark_skipped(now);
    Ok(())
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
        if seen.failed == DOWN_AFTER {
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
        for slot in slots(state).await?.iter().filter(|s| s.is_over(local)) {
            sqlx::query("DELETE FROM playlist_slots WHERE id = ?")
                .bind(slot.id)
                .execute(&state.db)
                .await?;
        }
        sync(state, &mut pushed).await?;
        drop(pushed);
        cut_on_time(state, now, cut_done).await?;
        drop_left_over(state, now).await
    };
    if let Err(e) = rest.await {
        tracing::warn!("Playlists: {e}");
    }
}

pub fn spawn_poller(state: Arc<AppState>) {
    if azuracast(&state).is_none() {
        tracing::info!("Playlists disabled (no AZURACAST_URL and AZURACAST_API_KEY)");
        return;
    }
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(POLL_SECS));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut cut_done = None;
        let mut round: u64 = 0;
        loop {
            interval.tick().await;
            poll(&state, round, &mut cut_done).await;
            round = round.wrapping_add(1);
        }
    });
}

//! The Playlists pages: playlists, their tracks, the week plan and jingles.
//! Every host and admin may use them. Removing a track is for who added it,
//! deleting a playlist for who made it, both also for admins. The settings for
//! the whole station are for admins only.

use axum::{
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::{Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

use super::api::{require_admin, require_show_creator};
use crate::playlists::{self, Health, Jingles, Playlist, Settings, Slot, Track};
use crate::{models::User, AppError, AppState, Result};

const NAME_MAX: usize = 60;
/// The app sends files in parts of 5 MB; AzuraCast takes up to 50 MB.
const PART_MAX: usize = 16 * 1024 * 1024;

/// The caller, when they may use the playlists of this server.
async fn host(state: &Arc<AppState>, headers: &HeaderMap) -> Result<User> {
    let user = require_show_creator(state, headers).await?;
    playlists::station(state)?;
    Ok(user)
}

/// [`host`] for a change: refused while AzuraCast is down.
async fn editor(state: &Arc<AppState>, headers: &HeaderMap) -> Result<User> {
    let user = host(state, headers).await?;
    works(state)?;
    Ok(user)
}

fn works(state: &AppState) -> Result<()> {
    if state.playlists.health() == Health::Down {
        return Err(AppError::ServiceUnavailable(
            "The playlists are down. You can change them when they work again.".to_string(),
        ));
    }
    Ok(())
}

async fn find(state: &AppState, id: i64) -> Result<Playlist> {
    let all = playlists::all(state).await?;
    all.into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::NotFound("This playlist does not exist".to_string()))
}

fn may_delete(user: &User, playlist: &Playlist) -> bool {
    user.role_enum().can_access_admin() || playlist.created_by == Some(user.id)
}

#[derive(Serialize)]
struct PlaylistItem {
    id: i64,
    name: String,
    created_by: Option<String>,
    tracks: i64,
    seconds: f64,
    shuffle: bool,
    jingles: bool,
    #[serde(flatten)]
    jingle_set: JingleSet,
    standard: bool,
    can_delete: bool,
}

/// How the jingles play in one playlist.
#[derive(Serialize, Deserialize)]
struct JingleSet {
    /// One jingle after this many minutes.
    jingle_minutes: i64,
    /// The ids of the jingles, `None` = all.
    jingle_picks: Option<Vec<i64>>,
}

fn check_minutes(minutes: i64) -> Result<()> {
    if (5..=120).contains(&minutes) {
        return Ok(());
    }
    Err(AppError::BadRequest(
        "One jingle after 5 to 120 minutes".to_string(),
    ))
}

/// GET /api/playlists: everything the Playlists pages show, without tracks.
pub async fn list(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let user = host(&state, &headers).await?;
    let items: Vec<PlaylistItem> = playlists::all(&state)
        .await?
        .into_iter()
        .map(|p| {
            let (tracks, seconds) = state.playlists.size(p.id);
            PlaylistItem {
                tracks,
                seconds,
                can_delete: may_delete(&user, &p),
                jingle_set: JingleSet {
                    jingle_minutes: p.jingle_minutes,
                    jingle_picks: p.picks(),
                },
                id: p.id,
                name: p.name,
                created_by: p.created_by_name,
                shuffle: p.shuffle,
                jingles: p.jingles,
                standard: p.is_standard,
            }
        })
        .collect();
    let jingles = playlists::jingles(&state).await?;
    let (count, seconds) = jingles.id.map_or((0, 0.0), |id| state.playlists.size(id));
    let live = state.stream_state.lock().await.get_status().active;
    Ok(Json(json!({
        "state": state.playlists.health(),
        "now": state.playlists.on_stream(Utc::now()),
        "live": if live { Some(json!({ "name": live_name(&state).await? })) } else { None },
        "next_show": state.playlists.next_show(),
        "playlists": items,
        "slots": playlists::slots(&state).await?,
        "jingles": { "tracks": count, "seconds": seconds },
    })))
}

/// The name of the Show on air, `None` when the stream has no episode.
async fn live_name(state: &AppState) -> Result<Option<String>> {
    let Some(id) = super::series::on_air_show_id(state).await else {
        return Ok(None);
    };
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(t.name, s.title) FROM shows s \
         LEFT JOIN show_templates t ON t.id = s.template_id WHERE s.id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?)
}

#[derive(Deserialize)]
pub struct NewPlaylist {
    name: String,
}

/// A free name, trimmed. `own` is the playlist that is renamed.
async fn free_name(state: &AppState, name: &str, own: Option<i64>) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX {
        return Err(AppError::BadRequest(format!(
            "The name must have 1 to {NAME_MAX} characters"
        )));
    }
    let same = |other: &str| other.to_lowercase() == name.to_lowercase();
    let all = playlists::all(state).await?;
    let ours = [playlists::JINGLES_NAME, playlists::JINGLES_ON_AIR];
    if ours.into_iter().any(same) || all.iter().any(|p| Some(p.id) != own && same(&p.name)) {
        return Err(AppError::Conflict(format!(
            "There is already a playlist “{name}”"
        )));
    }
    Ok(name.to_string())
}

pub async fn create(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(new): Json<NewPlaylist>,
) -> Result<impl IntoResponse> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let name = free_name(&state, &new.name, None).await?;
    let id = playlists::station(&state)?.create(&name).await?;
    let start = playlists::settings(&state).await?;
    // The first playlist fills every hour until there is a plan. Later ones never
    // do by themselves: without a standard, the station is off air when nothing is planned.
    sqlx::query(
        "INSERT INTO playlists (id, name, created_by, shuffle, jingles, jingle_minutes, is_standard) \
         VALUES (?, ?, ?, ?, ?, ?, NOT EXISTS (SELECT 1 FROM playlists))",
    )
    .bind(id)
    .bind(&name)
    .bind(user.id)
    .bind(start.shuffle)
    .bind(start.jingles)
    .bind(start.jingle_minutes)
    .execute(&state.db)
    .await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

#[derive(Deserialize)]
pub struct PlaylistChange {
    name: Option<String>,
    shuffle: Option<bool>,
    jingles: Option<bool>,
    jingle_set: Option<JingleSet>,
}

pub async fn update(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(change): Json<PlaylistChange>,
) -> Result<impl IntoResponse> {
    editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let old = find(&state, id).await?;
    let set = change.jingle_set.unwrap_or(JingleSet {
        jingle_minutes: old.jingle_minutes,
        jingle_picks: old.picks(),
    });
    check_minutes(set.jingle_minutes)?;
    if set.jingle_picks.as_ref().is_some_and(Vec::is_empty) {
        return Err(AppError::BadRequest("Pick a jingle".to_string()));
    }
    let name = match &change.name {
        Some(name) => free_name(&state, name, Some(id)).await?,
        None => old.name.clone(),
    };
    sqlx::query(
        "UPDATE playlists SET name = ?, shuffle = ?, jingles = ?, jingle_minutes = ?, \
         jingle_picks = ? WHERE id = ?",
    )
    .bind(name)
    .bind(change.shuffle.unwrap_or(old.shuffle))
    .bind(change.jingles.unwrap_or(old.jingles))
    .bind(set.jingle_minutes)
    .bind(set.jingle_picks.map(|picks| json!(picks).to_string()))
    .bind(id)
    .execute(&state.db)
    .await?;
    playlists::sync_now(&state, &mut pushed).await;
    if old.shuffle && change.shuffle == Some(false) {
        let station = playlists::station(&state)?;
        let mut tracks = station.tracks(id).await?;
        old.sort_tracks(&mut tracks);
        station.set_order(id, &tracks).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let playlist = find(&state, id).await?;
    if !may_delete(&user, &playlist) {
        return Err(AppError::Forbidden(
            "Only the host who made this playlist and admins can delete it".to_string(),
        ));
    }
    if playlist.is_standard && playlists::all(&state).await?.len() > 1 {
        return Err(AppError::Conflict(
            "An admin must make another playlist the standard first".to_string(),
        ));
    }
    playlists::station(&state)?.delete(id).await?;
    for table in [
        "DELETE FROM playlists WHERE id = ?",
        "DELETE FROM playlist_plays WHERE playlist_id = ?",
    ] {
        sqlx::query(table).bind(id).execute(&state.db).await?;
    }
    pushed.remove(&id);
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT)
}

// ── Tracks ──────────────────────────────────────────────────────────────────

/// Whose tracks: one playlist, or the jingles (`jingles` in the URL).
enum Owner {
    Playlist(Box<Playlist>),
    Jingles(Jingles),
}

impl Owner {
    async fn find(state: &AppState, id: &str) -> Result<Self> {
        if id == "jingles" {
            return Ok(Owner::Jingles(playlists::jingles(state).await?));
        }
        let id = id
            .parse()
            .map_err(|_| AppError::NotFound("This playlist does not exist".to_string()))?;
        Ok(Owner::Playlist(Box::new(find(state, id).await?)))
    }

    /// AzuraCast's playlist; the jingles have none before their first upload.
    fn id(&self) -> Option<i64> {
        match self {
            Owner::Playlist(p) => Some(p.id),
            Owner::Jingles(j) => j.id,
        }
    }

    fn may_remove(&self, user: &User, track: &Track) -> bool {
        user.role_enum().can_access_admin()
            || track.added_by() == Some(user.id)
            || matches!(self, Owner::Playlist(p) if p.created_by == Some(user.id))
    }

    async fn tracks(&self, state: &AppState) -> Result<Vec<Track>> {
        let Some(id) = self.id() else {
            return Ok(Vec::new());
        };
        let mut tracks = playlists::station(state)?.tracks(id).await?;
        match self {
            Owner::Playlist(p) => p.sort_tracks(&mut tracks),
            Owner::Jingles(j) => j.sort(&mut tracks),
        }
        state.playlists.set_size(id, &tracks);
        Ok(tracks)
    }
}

pub async fn tracks(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse> {
    let user = host(&state, &headers).await?;
    let owner = Owner::find(&state, &id).await?;
    let names: HashMap<i64, String> = sqlx::query_as("SELECT id, username FROM users")
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .collect();
    let plays = match &owner {
        Owner::Playlist(p) => playlists::plays(&state, p.id).await?,
        Owner::Jingles(_) => playlists::plays(&state, playlists::JINGLES).await?,
    };
    let tracks: Vec<Value> = owner
        .tracks(&state)
        .await?
        .iter()
        .map(|t| {
            json!({
                "id": t.id, "song_id": t.song_id, "title": t.title, "artist": t.artist,
                "length": t.length, "added_by": t.added_by().and_then(|id| names.get(&id)),
                "plays": plays.get(&t.song_id).unwrap_or(&0),
                "can_remove": owner.may_remove(&user, t),
            })
        })
        .collect();
    Ok(Json(json!({ "tracks": tracks })))
}

#[derive(Deserialize)]
pub struct UploadPart {
    /// A UUID, made by the app, one per file.
    upload: String,
    filename: String,
    /// From 1.
    part: u32,
    parts: u32,
    size: u64,
}

/// A name without folders and characters that file systems refuse.
fn clean_filename(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !r#":*?"<>|"#.contains(*c))
        .collect();
    clean.trim_start_matches('.').trim().to_string()
}

/// POST /api/playlists/:id/tracks: one part of a file. The last part answers
/// when the track is in the playlist.
pub async fn upload_track(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<UploadPart>,
    data: Bytes,
) -> Result<impl IntoResponse> {
    let user = editor(&state, &headers).await?;
    let filename = clean_filename(&q.filename);
    if !crate::audio::is_supported_audio_format(&filename) {
        return Err(AppError::BadRequest(format!(
            "{filename} is not an audio file we can play. It was not added."
        )));
    }
    if q.size > state.config.max_file_size_bytes() {
        return Err(AppError::FileTooLarge(state.config.max_file_size_mb));
    }
    let sent = u64::from(q.parts) * PART_MAX as u64;
    if data.is_empty() || data.len() > PART_MAX || q.part < 1 || q.part > q.parts || q.size > sent {
        return Err(AppError::BadRequest("Bad upload part".to_string()));
    }
    let upload = uuid::Uuid::parse_str(&q.upload)
        .map_err(|_| AppError::BadRequest("Bad upload id".to_string()))?;
    let station = playlists::station(&state)?;
    let is_jingle = id == "jingles";
    let playlist = match Owner::find(&state, &id).await? {
        Owner::Playlist(p) => p.id,
        Owner::Jingles(_) => jingles_playlist(&state).await?,
    };
    let part = playlists::Part {
        user: user.id,
        upload,
        filename: &filename,
        number: q.part,
        count: q.parts,
        size: q.size,
        data,
    };
    let tracks = station.upload(playlist, part).await?;
    if let Some(tracks) = &tracks {
        state.playlists.set_size(playlist, tracks);
        if is_jingle {
            send_jingles(&state).await?;
        }
    }
    Ok(Json(json!({ "added": tracks.is_some() })))
}

/// AzuraCast's playlist of the jingles, made on the first upload.
async fn jingles_playlist(state: &AppState) -> Result<i64> {
    let _changes = state.playlists.lock().await;
    let mut jingles = playlists::jingles(state).await?;
    if let Some(id) = jingles.id {
        return Ok(id);
    }
    let id = playlists::station(state)?
        .create(playlists::JINGLES_NAME)
        .await?;
    jingles.id = Some(id);
    playlists::save_jingles(state, &jingles).await?;
    Ok(id)
}

/// After a jingle came or went: the playlist that is on now gets it or loses it.
async fn send_jingles(state: &AppState) -> Result<()> {
    let mut pushed = state.playlists.lock().await;
    playlists::jingles_changed(&playlists::jingles(state).await?, &mut pushed);
    playlists::sync_now(state, &mut pushed).await;
    Ok(())
}

/// Takes a deleted jingle out of the picks. A playlist that only had this one
/// plays no jingles then; it must not start with all the others.
async fn forget_jingle(state: &AppState, jingle: i64) -> Result<()> {
    for p in playlists::all(state).await? {
        let Some(mut picks) = p.picks().filter(|picks| picks.contains(&jingle)) else {
            continue;
        };
        picks.retain(|id| *id != jingle);
        let left = (!picks.is_empty()).then(|| json!(picks).to_string());
        sqlx::query("UPDATE playlists SET jingles = ?, jingle_picks = ? WHERE id = ?")
            .bind(p.jingles && left.is_some())
            .bind(left)
            .bind(p.id)
            .execute(&state.db)
            .await?;
    }
    send_jingles(state).await
}

pub async fn delete_track(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, track)): Path<(String, i64)>,
) -> Result<impl IntoResponse> {
    let user = editor(&state, &headers).await?;
    let owner = Owner::find(&state, &id).await?;
    let mut tracks = owner.tracks(&state).await?;
    let at = tracks
        .iter()
        .position(|t| t.id == track)
        .ok_or_else(|| AppError::NotFound("This track is not in the playlist".to_string()))?;
    let track = tracks.remove(at);
    if !owner.may_remove(&user, &track) {
        return Err(AppError::Forbidden(
            "Only the host who added this track, the host of the playlist and admins can remove it"
                .to_string(),
        ));
    }
    playlists::station(&state)?.delete_track(&track).await?;
    if let Some(id) = owner.id() {
        state.playlists.set_size(id, &tracks);
    }
    if let Owner::Jingles(_) = owner {
        forget_jingle(&state, track.id).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// GET /api/playlist-tracks/:track/audio: a track or jingle for the listen
/// button. Only this browser plays it.
pub async fn audio(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(track): Path<i64>,
) -> Result<impl IntoResponse> {
    host(&state, &headers).await?;
    let file = playlists::station(&state)?
        .audio(track, headers.get(header::RANGE))
        .await?;
    let mut answer = HeaderMap::new();
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
    ] {
        if let Some(value) = file.headers().get(&name) {
            answer.insert(name, value.clone());
        }
    }
    answer.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    answer.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    Ok((
        file.status(),
        answer,
        Body::from_stream(file.bytes_stream()),
    ))
}

#[derive(Deserialize)]
pub struct TrackOrder {
    tracks: Vec<i64>,
}

/// PUT /api/playlists/:id/order: the track ids from top to bottom.
pub async fn set_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(order): Json<TrackOrder>,
) -> Result<impl IntoResponse> {
    editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let id = match Owner::find(&state, &id).await? {
        Owner::Playlist(p) => p.id,
        Owner::Jingles(mut jingles) => {
            jingles.order = order.tracks;
            playlists::save_jingles(&state, &jingles).await?;
            playlists::sync_now(&state, &mut pushed).await;
            return Ok(StatusCode::NO_CONTENT);
        }
    };
    sqlx::query("UPDATE playlists SET track_order = ? WHERE id = ?")
        .bind(json!(order.tracks).to_string())
        .bind(id)
        .execute(&state.db)
        .await?;
    let playlist = find(&state, id).await?;
    if !playlist.shuffle {
        let station = playlists::station(&state)?;
        let mut tracks = station.tracks(id).await?;
        playlist.sort_tracks(&mut tracks);
        station.set_order(id, &tracks).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn skip(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    editor(&state, &headers).await?;
    if state.stream_state.lock().await.get_status().active {
        return Err(AppError::Conflict("A show is live".to_string()));
    }
    playlists::station(&state)?.skip().await?;
    state.playlists.mark_skipped(Utc::now());
    Ok(StatusCode::NO_CONTENT)
}

// ── Settings ────────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize)]
pub struct StationSettings {
    /// Plays when nothing is planned; `None` = nothing plays then, off air.
    standard: Option<i64>,
    #[serde(flatten)]
    rest: Settings,
}

/// GET /api/playlists/settings, admins only.
pub async fn settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;
    playlists::station(&state)?;
    let all = playlists::all(&state).await?;
    Ok(Json(StationSettings {
        standard: all.iter().find(|p| p.is_standard).map(|p| p.id),
        rest: playlists::settings(&state).await?,
    }))
}

/// PUT /api/playlists/settings, admins only.
pub async fn update_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(new): Json<StationSettings>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;
    playlists::station(&state)?;
    works(&state)?;
    check_minutes(new.rest.jingle_minutes)?;
    if !(0..=10).contains(&new.rest.fade) || !(0..=240).contains(&new.rest.artist_minutes) {
        return Err(AppError::BadRequest(
            "Fade: 0 to 10 seconds. Same artist: 0 to 240 minutes.".to_string(),
        ));
    }
    let mut pushed = state.playlists.lock().await;
    if let Some(standard) = new.standard {
        find(&state, standard).await?;
    }
    sqlx::query("UPDATE playlists SET is_standard = (id IS ?)")
        .bind(new.standard)
        .execute(&state.db)
        .await?;
    playlists::save_settings(&state, &new.rest).await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT)
}

// ── Week plan ───────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct SlotInput {
    playlist_id: i64,
    days: Vec<u32>,
    start: String,
    end: String,
    /// Any day of the one week it plays in, `None` = every week.
    week: Option<NaiveDate>,
    #[serde(default)]
    cut: bool,
}

const DAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

/// Checks the entry against the rest of the plan. `id` 0 = a new one.
async fn checked(state: &AppState, id: i64, input: SlotInput) -> Result<Slot> {
    let bad = |m: &str| Err(AppError::BadRequest(m.to_string()));
    find(state, input.playlist_id).await?;
    let mut days = input.days;
    days.sort_unstable();
    days.dedup();
    if days.is_empty() || days.iter().any(|d| !(1..=7).contains(d)) {
        return bad("Pick at least one day");
    }
    for time in [&input.start, &input.end] {
        if crate::series::parse_hhmm(time).is_none() {
            return bad("From and To must be a time like 18:00");
        }
    }
    let slot = Slot {
        id,
        playlist_id: input.playlist_id,
        days,
        start: input.start,
        end: input.end,
        week: input.week.map(|d| d.week(chrono::Weekday::Mon).first_day()),
        cut: input.cut,
    };
    // Days next to each other can overlap too, when one passes midnight.
    for day in &slot.days {
        let one = |d: &u32| Slot {
            days: vec![*d],
            ..slot.clone()
        };
        if slot
            .days
            .iter()
            .any(|other| other != day && one(day).taken_by(&one(other)).is_some())
        {
            return bad("These days overlap each other");
        }
    }
    for other in playlists::slots(state).await? {
        if other.id == id {
            continue;
        }
        if let Some(day) = slot.taken_by(&other) {
            let name = find(state, other.playlist_id).await?.name;
            return Err(AppError::Conflict(format!(
                "{} {}–{} is taken by {name}. Only one playlist can play at a time.",
                DAYS[day as usize - 1],
                other.start,
                other.end
            )));
        }
    }
    if slot.week.is_some_and(|w| {
        w + chrono::Duration::days(7) < playlists::berlin(Utc::now()).date()
            || w.year() > Utc::now().year() + 2
    }) {
        return bad("This week is over");
    }
    Ok(slot)
}

async fn save_slot(
    state: Arc<AppState>,
    headers: HeaderMap,
    id: Option<i64>,
    input: SlotInput,
) -> Result<impl IntoResponse> {
    editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let slot = checked(&state, id.unwrap_or(0), input).await?;
    let days: Vec<String> = slot.days.iter().map(u32::to_string).collect();
    let saved: Option<i64> = sqlx::query_scalar(if id.is_some() {
        "UPDATE playlist_slots SET playlist_id = ?, days = ?, start_time = ?, end_time = ?, \
         week = ?, cut = ? WHERE id = ? RETURNING id"
    } else {
        "INSERT INTO playlist_slots (playlist_id, days, start_time, end_time, week, cut) \
         VALUES (?, ?, ?, ?, ?, ?) RETURNING id"
    })
    .bind(slot.playlist_id)
    .bind(days.join(","))
    .bind(&slot.start)
    .bind(&slot.end)
    .bind(slot.week.map(|w| w.to_string()))
    .bind(slot.cut)
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let saved = saved.ok_or_else(|| AppError::NotFound("This time is gone".to_string()))?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(Json(json!({ "id": saved })))
}

pub async fn add_slot(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<SlotInput>,
) -> Result<impl IntoResponse> {
    save_slot(state, headers, None, input).await
}

pub async fn update_slot(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<SlotInput>,
) -> Result<impl IntoResponse> {
    save_slot(state, headers, Some(id), input).await
}

pub async fn delete_slot(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse> {
    editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    sqlx::query("DELETE FROM playlist_slots WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::clean_filename;

    #[test]
    fn filenames_lose_folders_and_special_characters() {
        assert_eq!(clean_filename("../../etc/Grüße?.mp3"), "Grüße.mp3");
        assert_eq!(clean_filename("C:\\music\\..a:b.flac"), "ab.flac");
    }
}

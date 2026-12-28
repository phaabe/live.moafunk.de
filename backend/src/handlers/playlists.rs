//! The Playlists pages: playlists, their tracks, the week plan and jingles.
//! Every host and admin may use them. Removing a track is for who added it,
//! deleting a playlist for who made it, both also for admins. Deleting a track
//! from the library is for who uploaded it and admins. The settings for the
//! whole station are for admins only.

use axum::{
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::api::{require_admin, require_show_creator};
use crate::playlists::{self, Health, Jingles, Library, Mode, Playlist, Settings, Slot, Track};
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

fn is_admin(user: &User) -> bool {
    user.role_enum().can_access_admin()
}

fn may_delete(user: &User, playlist: &Playlist) -> bool {
    is_admin(user) || playlist.created_by == Some(user.id)
}

/// Who made or added a thing, the host of its playlist and admins may change
/// or remove it.
fn may_edit(user: &User, playlist: &Playlist, by: Option<i64>) -> bool {
    may_delete(user, playlist) || by == Some(user.id)
}

async fn usernames(state: &AppState) -> Result<HashMap<i64, String>> {
    let rows: Vec<(i64, String)> = sqlx::query_as("SELECT id, username FROM users")
        .fetch_all(&state.db)
        .await?;
    Ok(rows.into_iter().collect())
}

/// The tracks a link brings, before the playlist's own tracks win.
fn link_tracks(lib: &Library, link: &playlists::Link) -> Vec<i64> {
    match link.source_variant_id {
        Some(v) => lib.variant_tracks(v),
        None => lib.all_tracks(link.source_playlist_id),
    }
}

/// 409 with a list of names for the app to show.
fn conflict(error: String, key: &str, names: Vec<String>) -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({ "error": error, key: names })),
    )
        .into_response()
}

/// A 409 for something in use: `used_by` names the users, `uses` adds what
/// kind of use each is (`link`, `time`, `random` or `standard`).
fn used_conflict(error: String, uses: Vec<(&str, String)>) -> Response {
    let names: Vec<&String> = uses.iter().map(|(_, name)| name).collect();
    let kinds: Vec<Value> = uses
        .iter()
        .map(|(kind, name)| json!({ "kind": kind, "name": name }))
        .collect();
    let body = json!({ "error": error, "used_by": names, "uses": kinds });
    (StatusCode::CONFLICT, Json(body)).into_response()
}

/// A variant as the list shows it.
#[derive(Serialize)]
struct VariantItem {
    id: i64,
    name: String,
    tracks: i64,
    seconds: f64,
    created_by: Option<String>,
    shuffle: bool,
    /// Rename and delete.
    can_edit: bool,
}

/// A link block as the list shows it.
#[derive(Serialize)]
struct LinkItem {
    id: i64,
    source_playlist_id: i64,
    source_variant_id: Option<i64>,
    /// "Dub" or "Dub · Night".
    name: String,
    tracks: i64,
    can_remove: bool,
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
    /// A new jingle is ticked here by itself.
    jingle_new: bool,
    standard: bool,
    /// SQLite's "2026-12-15 23:30:00", UTC.
    updated_at: String,
    can_delete: bool,
    variants: Vec<VariantItem>,
    /// In their order, after the own tracks.
    links: Vec<LinkItem>,
}

/// How the jingles play in one playlist.
#[derive(Serialize, Deserialize)]
struct JingleSet {
    /// One jingle after this many minutes.
    jingle_minutes: i64,
    /// The ids of the jingles, `None` = all. Empty: no jingle plays.
    jingle_picks: Option<Vec<i64>>,
    /// Tick new jingles here by themselves; `None` keeps it. The list sends
    /// it on its own, as `jingle_new`.
    #[serde(default, skip_serializing)]
    jingle_new: Option<bool>,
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
    let lib = Library::load(&state).await?;
    let names = usernames(&state).await?;
    let items: Vec<PlaylistItem> = lib
        .playlists
        .iter()
        .cloned()
        .map(|p| {
            let (tracks, seconds) = lib.size(&lib.all_tracks(p.id));
            let variants = lib.variants.iter().filter(|v| v.playlist_id == p.id);
            let variants = variants
                .map(|v| {
                    let (tracks, seconds) = lib.size(&lib.variant_tracks(v.id));
                    VariantItem {
                        id: v.id,
                        name: v.name.clone(),
                        tracks,
                        seconds,
                        created_by: v.created_by.and_then(|id| names.get(&id).cloned()),
                        shuffle: v.shuffle,
                        can_edit: may_edit(&user, &p, v.created_by),
                    }
                })
                .collect();
            let links = lib.links.iter().filter(|l| l.playlist_id == p.id);
            let links = links
                .map(|l| LinkItem {
                    id: l.id,
                    source_playlist_id: l.source_playlist_id,
                    source_variant_id: l.source_variant_id,
                    name: lib.label(l),
                    tracks: link_tracks(&lib, l).len() as i64,
                    can_remove: may_edit(&user, &p, l.added_by),
                })
                .collect();
            PlaylistItem {
                tracks,
                seconds,
                variants,
                links,
                can_delete: may_delete(&user, &p),
                jingle_set: JingleSet {
                    jingle_minutes: p.jingle_minutes,
                    jingle_picks: p.picks(),
                    jingle_new: None,
                },
                jingle_new: p.jingle_new || p.picks().is_none(),
                id: p.id,
                name: p.name,
                created_by: p.created_by_name,
                shuffle: p.shuffle,
                jingles: p.jingles,
                standard: p.is_standard,
                updated_at: p.updated,
            }
        })
        .collect();
    let jingles = playlists::jingles(&state).await?;
    let (count, seconds) = jingles.id.map_or((0, 0.0), |id| state.playlists.size(id));
    let live = state.stream_state.lock().await.get_status().active;
    let slots = playlists::slots(&state).await?;
    let mut now = state.playlists.on_stream(Utc::now());
    if let Some(now) = now.as_mut() {
        let at = playlists::berlin(Utc::now());
        now.random = playlists::random_on_air(&lib, &slots, at, &now.source);
    }
    Ok(Json(json!({
        "state": state.playlists.health(),
        "now": now,
        "live": if live { Some(json!({ "name": live_name(&state).await? })) } else { None },
        "next_show": state.playlists.next_show(),
        "playlists": items,
        "slots": slots,
        // Hosts see what the standard plays, to warn before a variant is deleted.
        "standard_variants": lib.standard_variants,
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
    // AzuraCast names variant sets "<playlist> · v<ids>".
    if name.contains('·') {
        return Err(AppError::BadRequest("The name cannot have “·”".to_string()));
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
    let start = playlists::settings(&state).await?;
    // Never the standard by itself: until an admin picks one, the station is off
    // air when nothing is planned.
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO playlists (name, created_by, shuffle, jingles, jingle_minutes) \
         VALUES (?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&name)
    .bind(user.id)
    .bind(start.shuffle)
    .bind(start.jingles)
    .bind(start.jingle_minutes)
    .fetch_one(&state.db)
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
        jingle_new: None,
    });
    check_minutes(set.jingle_minutes)?;
    // All jingles: new ones are in by themselves.
    let jingle_new = set.jingle_picks.is_none() || set.jingle_new.unwrap_or(old.jingle_new);
    let name = match &change.name {
        Some(name) => free_name(&state, name, Some(id)).await?,
        None => old.name.clone(),
    };
    sqlx::query(
        "UPDATE playlists SET name = ?, shuffle = ?, jingles = ?, jingle_minutes = ?, \
         jingle_picks = ?, jingle_new = ? WHERE id = ?",
    )
    .bind(name)
    .bind(change.shuffle.unwrap_or(old.shuffle))
    .bind(change.jingles.unwrap_or(old.jingles))
    .bind(set.jingle_minutes)
    .bind(set.jingle_picks.map(|picks| json!(picks).to_string()))
    .bind(jingle_new)
    .bind(id)
    .execute(&state.db)
    .await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Response> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let playlist = find(&state, id).await?;
    if !may_delete(&user, &playlist) {
        return Err(AppError::Forbidden(
            "Only the host who made this playlist and admins can delete it".to_string(),
        ));
    }
    if playlist.is_standard && playlists::all(&state).await?.len() > 1 {
        let error = "An admin must make another playlist the standard first".to_string();
        return Ok(used_conflict(
            error,
            vec![("standard", "Standard".to_string())],
        ));
    }
    let lib = Library::load(&state).await?;
    let linked = lib.links.iter().filter(|l| l.source_playlist_id == id);
    let mut by: Vec<String> = linked
        .filter_map(|l| Some(lib.playlist(l.playlist_id)?.name.clone()))
        .collect();
    by.dedup();
    if !by.is_empty() {
        let error = format!(
            "{} include this playlist. Remove the links first.",
            by.join(", ")
        );
        let uses = by.into_iter().map(|name| ("link", name)).collect();
        return Ok(used_conflict(error, uses));
    }
    // Its tracks stay in the library. The sync deletes its AzuraCast playlist.
    let mut tx = state.db.begin().await?;
    for step in [
        "DELETE FROM standard_variants WHERE playlist_id = ?",
        "DELETE FROM playlists WHERE id = ?",
    ] {
        sqlx::query(step).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT.into_response())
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
}

/// The jingles in the hosts' order. They are not in the library: AzuraCast
/// has them in their own playlist.
async fn jingle_tracks(state: &AppState, jingles: &Jingles) -> Result<Vec<Track>> {
    let Some(id) = jingles.id else {
        return Ok(Vec::new());
    };
    let mut tracks = playlists::station(state)?.tracks(id).await?;
    jingles.sort(&mut tracks);
    state.playlists.set_size(id, &tracks);
    Ok(tracks)
}

fn may_remove_jingle(user: &User, track: &Track) -> bool {
    is_admin(user) || track.added_by() == Some(user.id)
}

/// Who added an own track, the host of the playlist and admins may remove it.
fn may_remove(user: &User, playlist: &Playlist, added_by: Option<i64>) -> bool {
    is_admin(user) || added_by == Some(user.id) || playlist.created_by == Some(user.id)
}

/// GET /api/playlists/:id/tracks: all tracks of a playlist, from our
/// database, or the jingles.
pub async fn tracks(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse> {
    let user = host(&state, &headers).await?;
    let owner = Owner::find(&state, &id).await?;
    let names = usernames(&state).await?;
    let name = |id: Option<i64>| id.and_then(|id| names.get(&id));
    let plays = playlists::plays(&state).await?;
    let plays = |song: &str| *plays.get(song).unwrap_or(&0);
    let tracks: Vec<Value> = match owner {
        Owner::Jingles(jingles) => {
            let plays_in = playlists::jingle_plays(&state).await?;
            jingle_tracks(&state, &jingles)
                .await?
                .iter()
                .map(|t| {
                    json!({
                        "id": t.id, "song_id": t.song_id, "title": t.title, "artist": t.artist,
                        "length": t.length, "added_by": name(t.added_by()), "plays": plays(&t.song_id),
                        // Starts per playlist id, for "Plays here".
                        "plays_in": plays_in.get(&t.song_id).cloned().unwrap_or_default(),
                        "can_remove": may_remove_jingle(&user, t),
                    })
                })
                .collect()
        }
        Owner::Playlist(playlist) => {
            let lib = Library::load(&state).await?;
            let own = lib.own(playlist.id);
            let last = playlists::last_played(&state).await?;
            // When each own track and each link came into this playlist.
            let own_added: HashMap<i64, String> = sqlx::query_as(
                "SELECT track_id, added_at FROM playlist_tracks WHERE playlist_id = ?",
            )
            .bind(playlist.id)
            .fetch_all(&state.db)
            .await?
            .into_iter()
            .collect();
            let link_added: HashMap<i64, String> =
                sqlx::query_as("SELECT id, added_at FROM playlist_links WHERE playlist_id = ?")
                    .bind(playlist.id)
                    .fetch_all(&state.db)
                    .await?
                    .into_iter()
                    .collect();
            let mut others: Vec<(&Playlist, HashSet<i64>)> = lib
                .playlists
                .iter()
                .filter(|p| p.id != playlist.id)
                .map(|p| (p, lib.all_tracks(p.id).into_iter().collect()))
                .collect();
            others.sort_by_key(|(p, _)| p.name.to_lowercase());
            let named = |p: &Playlist| json!({ "id": p.id, "name": p.name });
            lib.sourced(playlist.id)
                .into_iter()
                .filter_map(|(id, link)| Some((lib.tracks.get(&id)?, link)))
                .map(|(t, link)| {
                    let added_at = match link {
                        None => own_added.get(&t.id),
                        Some(link) => link_added.get(&link),
                    };
                    let also_in: Vec<Value> = others
                        .iter()
                        .filter(|(_, has)| has.contains(&t.id))
                        .map(|(p, _)| named(p))
                        .collect();
                    let (last_at, last_playlist) = match last.get(&t.song_id) {
                        Some((at, p)) => (Some(at), p.and_then(|p| lib.playlist(p)).map(named)),
                        None => (None, None),
                    };
                    let (by, can_remove, source) = match link {
                        None => {
                            let by = own.iter().find(|(o, _)| *o == t.id).and_then(|o| o.1);
                            let can_remove = may_remove(&user, &playlist, by);
                            let source =
                                json!({"own": true, "added_by": name(by), "can_remove": can_remove});
                            (by, can_remove, source)
                        }
                        Some(link) => {
                            let link = lib.links.iter().find(|l| l.id == link);
                            let from = link.map(|l| lib.label(l));
                            let source = json!({"link_id": link.map(|l| l.id), "from": from});
                            (None, false, source)
                        }
                    };
                    json!({
                        "id": t.id, "song_id": t.song_id, "title": t.title, "artist": t.artist,
                        "length": t.length, "added_by": name(by), "plays": plays(&t.song_id),
                        "can_remove": can_remove, "source": source,
                        "variants": lib.variants_with(playlist.id, t.id),
                        "added_at": added_at, "also_in": also_in,
                        "last_played_at": last_at, "last_playlist": last_playlist,
                    })
                })
                .collect()
        }
    };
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

/// POST /api/playlists/:id/tracks: one part of a file. Parts come one after
/// another. The last part answers when the track is in the playlist.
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
    let owner = Owner::find(&state, &id).await?;
    let part = playlists::Part {
        user: user.id,
        upload,
        filename: &filename,
        number: q.part,
        count: q.parts,
        size: q.size,
        data,
    };
    if let Owner::Playlist(playlist) = owner {
        return Ok(Json(
            match playlists::upload(&state, playlist.id, part).await? {
                None => json!({ "added": false }),
                Some(added) => {
                    json!({ "added": true, "reused": added.reused, "track_id": added.track_id })
                }
            },
        ));
    }
    let playlist = jingles_playlist(&state).await?;
    let Some((tracks, added)) = playlists::station(&state)?.upload(playlist, part).await? else {
        return Ok(Json(json!({ "added": false })));
    };
    state.playlists.set_size(playlist, &tracks);
    tick_new_jingle(&state, added).await?;
    send_jingles(&state).await?;
    Ok(Json(json!({ "added": true, "track_id": added })))
}

/// Playlists with "Tick new jingles here by themselves" and a list of picks get
/// a new jingle. With all jingles it is in already.
async fn tick_new_jingle(state: &AppState, jingle: i64) -> Result<()> {
    for p in playlists::all(state).await?.iter().filter(|p| p.jingle_new) {
        let Some(mut picks) = p.picks().filter(|picks| !picks.contains(&jingle)) else {
            continue;
        };
        picks.push(jingle);
        sqlx::query("UPDATE playlists SET jingle_picks = ? WHERE id = ?")
            .bind(json!(picks).to_string())
            .bind(p.id)
            .execute(&state.db)
            .await?;
    }
    Ok(())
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
/// gets Jingles off, with no picks left: it must not start with all the others.
async fn forget_jingle(state: &AppState, jingle: i64) -> Result<()> {
    for p in playlists::all(state).await? {
        let Some(mut picks) = p.picks().filter(|picks| picks.contains(&jingle)) else {
            continue;
        };
        picks.retain(|id| *id != jingle);
        sqlx::query("UPDATE playlists SET jingles = ?, jingle_picks = ? WHERE id = ?")
            .bind(p.jingles && !picks.is_empty())
            .bind(json!(picks).to_string())
            .bind(p.id)
            .execute(&state.db)
            .await?;
    }
    send_jingles(state).await
}

/// DELETE /api/playlists/:id/tracks/:track?force=: takes an own track out
/// of the playlist. The file stays in the library. Playlists that link this
/// one lose it too: without `force` the answer is 409 with their names. A
/// jingle is deleted.
pub async fn delete_track(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, track)): Path<(String, i64)>,
    Query(q): Query<Force>,
) -> Result<Response> {
    let user = editor(&state, &headers).await?;
    let not_there = || AppError::NotFound("This track is not in the playlist".to_string());
    let playlist = match Owner::find(&state, &id).await? {
        Owner::Jingles(jingles) => {
            let mut tracks = jingle_tracks(&state, &jingles).await?;
            let at = tracks
                .iter()
                .position(|t| t.id == track)
                .ok_or_else(not_there)?;
            let jingle = tracks.remove(at);
            if !may_remove_jingle(&user, &jingle) {
                return Err(AppError::Forbidden(
                    "Only the host who added this jingle and admins can remove it".to_string(),
                ));
            }
            playlists::station(&state)?.delete_track(&jingle).await?;
            if let Some(id) = jingles.id {
                state.playlists.set_size(id, &tracks);
            }
            forget_jingle(&state, jingle.id).await?;
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        Owner::Playlist(playlist) => playlist,
    };
    let mut pushed = state.playlists.lock().await;
    let lib = Library::load(&state).await?;
    let own = lib.own(playlist.id).iter().find(|(t, _)| *t == track);
    let Some((_, added_by)) = own else {
        let sourced = lib.sourced(playlist.id);
        let link = sourced
            .iter()
            .find(|(t, _)| *t == track)
            .ok_or_else(not_there)?
            .1;
        let link = lib.links.iter().find(|l| Some(l.id) == link);
        let from = link.map(|l| lib.label(l)).unwrap_or_default();
        return Err(AppError::Conflict(format!(
            "Comes from {from}. Remove the link."
        )));
    };
    if !may_remove(&user, &playlist, *added_by) {
        return Err(AppError::Forbidden(
            "Only the host who added this track, the host of the playlist and admins can remove it"
                .to_string(),
        ));
    }
    let keeps = lib.without_own(playlist.id, track).users(track);
    let losers: Vec<String> = lib
        .users(track)
        .into_iter()
        .filter(|name| *name != playlist.name && !keeps.contains(name))
        .collect();
    if !losers.is_empty() && !q.force {
        let error = format!("{} lose this track too.", losers.join(", "));
        return Ok(conflict(error, "playlists", losers));
    }
    sqlx::query("DELETE FROM playlist_tracks WHERE playlist_id = ? AND track_id = ?")
        .bind(playlist.id)
        .bind(track)
        .execute(&state.db)
        .await?;
    playlists::prune_variants(&state).await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Deserialize)]
pub struct Force {
    #[serde(default)]
    force: bool,
}

/// DELETE /api/library/tracks/:id?force=: deletes a track and its file from
/// the library, for admins and who uploaded it. While playlists have it, the
/// answer is 409 with their names, unless `force`: then it leaves them.
pub async fn delete_library_track(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<Force>,
) -> Result<Response> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let lib = Library::load(&state).await?;
    let track = lib
        .tracks
        .get(&id)
        .ok_or_else(|| AppError::NotFound("This track is not in the library".to_string()))?;
    if !is_admin(&user) && track.added_by != Some(user.id) {
        return Err(AppError::Forbidden(
            "Only the host who uploaded this track and admins can delete it".to_string(),
        ));
    }
    let users = lib.users(id);
    if !users.is_empty() && !q.force {
        let error = format!("This track is in {}. It leaves them too.", users.join(", "));
        return Ok(conflict(error, "playlists", users));
    }
    playlists::delete_from_library(&state, track).await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT.into_response())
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

/// PUT /api/playlists/:id/order: the own track ids from top to bottom. The
/// others follow in their old order.
pub async fn set_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(order): Json<TrackOrder>,
) -> Result<impl IntoResponse> {
    editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let playlist = match Owner::find(&state, &id).await? {
        Owner::Playlist(p) => p,
        Owner::Jingles(mut jingles) => {
            jingles.order = order.tracks;
            playlists::save_jingles(&state, &jingles).await?;
            playlists::sync_now(&state, &mut pushed).await;
            return Ok(StatusCode::NO_CONTENT);
        }
    };
    let lib = Library::load(&state).await?;
    let own: Vec<i64> = lib.own(playlist.id).iter().map(|(t, _)| *t).collect();
    let place = |t: &i64| {
        order
            .tracks
            .iter()
            .position(|o| o == t)
            .unwrap_or(usize::MAX)
    };
    let mut sorted = own.clone();
    sorted.sort_by_key(|t| (place(t), own.iter().position(|o| o == t)));
    let mut tx = state.db.begin().await?;
    for (at, track) in sorted.iter().enumerate() {
        sqlx::query(
            "UPDATE playlist_tracks SET position = ? WHERE playlist_id = ? AND track_id = ?",
        )
        .bind(at as i64 + 1)
        .bind(playlist.id)
        .bind(track)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    playlists::sync_now(&state, &mut pushed).await;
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

// ── Library, links, variants ────────────────────────────────────────────────

const PAGE: usize = 50;

#[derive(Deserialize)]
pub struct LibrarySearch {
    /// Words in title, artist or file name.
    q: Option<String>,
    /// Only tracks that are in no playlist.
    #[serde(default)]
    in_no_playlist: bool,
    /// From 1.
    page: Option<usize>,
}

/// GET /api/library/tracks?q=&in_no_playlist=&page=: the track library, the
/// newest first, 50 per page.
pub async fn library(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<LibrarySearch>,
) -> Result<impl IntoResponse> {
    let user = host(&state, &headers).await?;
    let lib = Library::load(&state).await?;
    let names = usernames(&state).await?;
    let plays = playlists::plays(&state).await?;
    let words: Vec<String> =
        q.q.unwrap_or_default()
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
    let mut found: Vec<(&playlists::LibraryTrack, Vec<String>)> = lib
        .tracks
        .values()
        .filter(|t| {
            let file = t.path.rsplit('/').next().unwrap_or_default();
            let text = [t.title.as_deref(), t.artist.as_deref(), Some(file)];
            let text = text.into_iter().flatten().collect::<Vec<_>>().join(" ");
            let text = text.to_lowercase();
            words.iter().all(|w| text.contains(w))
        })
        .map(|t| (t, lib.users(t.id)))
        .filter(|(_, users)| !q.in_no_playlist || users.is_empty())
        .collect();
    found.sort_by_key(|(t, _)| std::cmp::Reverse(t.id));
    let pages = found.len().div_ceil(PAGE).max(1);
    let page = q.page.unwrap_or(1).clamp(1, pages);
    let tracks: Vec<Value> = found
        .iter()
        .skip((page - 1) * PAGE)
        .take(PAGE)
        .map(|(t, _)| library_row(&lib, &names, &plays, &user, t))
        .collect();
    Ok(Json(json!({
        "tracks": tracks, "page": page, "pages": pages, "total": found.len(),
    })))
}

/// One track of the library as the app shows it. `playlists` names the
/// playlists that have it; `used_in` adds, per playlist, the variants with it.
fn library_row(
    lib: &Library,
    names: &HashMap<i64, String>,
    plays: &HashMap<String, i64>,
    user: &User,
    t: &playlists::LibraryTrack,
) -> Value {
    let used_in: Vec<Value> = lib
        .playlists
        .iter()
        .filter(|p| lib.all_tracks(p.id).contains(&t.id))
        .map(|p| {
            let variants = lib.variants_with(p.id, t.id);
            let variants: Vec<&str> = variants
                .iter()
                .filter_map(|v| Some(lib.variant(*v)?.name.as_str()))
                .collect();
            json!({ "playlist_id": p.id, "playlist": p.name, "variants": variants })
        })
        .collect();
    json!({
        "id": t.id, "song_id": t.song_id, "title": t.title, "artist": t.artist,
        "length": t.length, "file": t.path.rsplit('/').next(),
        "added_by": t.added_by.and_then(|id| names.get(&id)),
        "added_at": t.added_at, "unused_since": t.unused_since,
        "playlists": lib.users(t.id), "used_in": used_in,
        "plays": plays.get(&t.song_id).unwrap_or(&0),
        "can_delete": is_admin(user) || t.added_by == Some(user.id),
    })
}

/// GET /api/library/tracks/by-sha256/:sha: is a file with these bytes in the
/// library already? Lets the app skip the upload. `{track: null}` if not.
pub async fn library_by_sha256(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(sha): Path<String>,
) -> Result<impl IntoResponse> {
    let user = host(&state, &headers).await?;
    let sha = sha.to_lowercase();
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::BadRequest("Not a sha256 in hex".to_string()));
    }
    let Some(id) = playlists::by_sha(&state, &sha).await? else {
        return Ok(Json(json!({ "track": null })));
    };
    let lib = Library::load(&state).await?;
    let names = usernames(&state).await?;
    let plays = playlists::plays(&state).await?;
    let track = lib
        .tracks
        .get(&id)
        .map(|t| library_row(&lib, &names, &plays, &user, t));
    Ok(Json(json!({ "track": track })))
}

#[derive(Deserialize)]
pub struct TrackIds {
    track_ids: Vec<i64>,
}

/// POST /api/playlists/:id/library-tracks: adds library tracks as own
/// tracks. Tracks it has already, also through a link, are skipped.
pub async fn add_from_library(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(add): Json<TrackIds>,
) -> Result<impl IntoResponse> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let playlist = find(&state, id).await?;
    let lib = Library::load(&state).await?;
    let unknown: Vec<String> = add
        .track_ids
        .iter()
        .filter(|t| !lib.tracks.contains_key(t))
        .map(i64::to_string)
        .collect();
    if !unknown.is_empty() {
        return Err(AppError::NotFound(format!(
            "Not in the library: {}",
            unknown.join(", ")
        )));
    }
    let has = lib.all_tracks(playlist.id);
    let (mut added, mut skipped) = (Vec::new(), Vec::new());
    for track in add.track_ids {
        if has.contains(&track) || added.contains(&track) {
            skipped.push(track);
            continue;
        }
        playlists::add_own(&state, playlist.id, track, user.id).await?;
        added.push(track);
    }
    playlists::sync_now(&state, &mut pushed).await;
    Ok(Json(json!({ "added": added, "skipped": skipped })))
}

#[derive(Deserialize)]
pub struct NewLink {
    source_playlist_id: i64,
    source_variant_id: Option<i64>,
}

/// POST /api/playlists/:id/links: includes another playlist, or one of its
/// variants, after the own tracks and the other links.
pub async fn add_link(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(new): Json<NewLink>,
) -> Result<impl IntoResponse> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let playlist = find(&state, id).await?;
    let source = find(&state, new.source_playlist_id).await?;
    let lib = Library::load(&state).await?;
    if let Some(variant) = new.source_variant_id {
        let of_source = lib.variant(variant).filter(|v| v.playlist_id == source.id);
        of_source.ok_or_else(|| AppError::NotFound("This variant does not exist".to_string()))?;
    }
    if source.id == playlist.id {
        return Err(AppError::Conflict(
            "A playlist cannot include itself".to_string(),
        ));
    }
    if lib.includes(source.id, playlist.id) {
        return Err(AppError::Conflict(format!(
            "{} already includes this playlist",
            source.name
        )));
    }
    let same = |l: &&playlists::Link| {
        l.playlist_id == playlist.id
            && l.source_playlist_id == source.id
            && l.source_variant_id == new.source_variant_id
    };
    if lib.links.iter().any(|l| same(&l)) {
        return Err(AppError::Conflict(
            "This playlist includes it already".to_string(),
        ));
    }
    let made: i64 = sqlx::query_scalar(
        "INSERT INTO playlist_links (playlist_id, source_playlist_id, source_variant_id, position, added_by) \
         SELECT ?, ?, ?, COALESCE(MAX(position), 0) + 1, ? FROM playlist_links WHERE playlist_id = ? \
         RETURNING id",
    )
    .bind(playlist.id)
    .bind(source.id)
    .bind(new.source_variant_id)
    .bind(user.id)
    .bind(playlist.id)
    .fetch_one(&state.db)
    .await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok((StatusCode::CREATED, Json(json!({ "id": made }))))
}

#[derive(Deserialize)]
pub struct LinkOrder {
    links: Vec<i64>,
}

/// PUT /api/playlists/:id/links/order: the link ids from top to bottom.
pub async fn order_links(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(order): Json<LinkOrder>,
) -> Result<impl IntoResponse> {
    editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let playlist = find(&state, id).await?;
    let lib = Library::load(&state).await?;
    let mut links: Vec<i64> = lib
        .links
        .iter()
        .filter(|l| l.playlist_id == playlist.id)
        .map(|l| l.id)
        .collect();
    let old = links.clone();
    let place = |l: &i64| {
        order
            .links
            .iter()
            .position(|o| o == l)
            .unwrap_or(usize::MAX)
    };
    links.sort_by_key(|l| (place(l), old.iter().position(|o| o == l)));
    let mut tx = state.db.begin().await?;
    for (at, link) in links.iter().enumerate() {
        sqlx::query("UPDATE playlist_links SET position = ? WHERE id = ?")
            .bind(at as i64 + 1)
            .bind(link)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /api/playlists/:id/links/:link: for who added it, the host of the
/// playlist and admins. Its tracks leave the playlist and its variants.
pub async fn delete_link(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, link)): Path<(i64, i64)>,
) -> Result<impl IntoResponse> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let playlist = find(&state, id).await?;
    let lib = Library::load(&state).await?;
    let link = lib
        .links
        .iter()
        .find(|l| l.id == link && l.playlist_id == playlist.id)
        .ok_or_else(|| AppError::NotFound("This link does not exist".to_string()))?;
    if !may_edit(&user, &playlist, link.added_by) {
        return Err(AppError::Forbidden(
            "Only the host who added this link, the host of the playlist and admins can remove it"
                .to_string(),
        ));
    }
    sqlx::query("DELETE FROM playlist_links WHERE id = ?")
        .bind(link.id)
        .execute(&state.db)
        .await?;
    playlists::prune_variants(&state).await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT)
}

fn variant_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX {
        return Err(AppError::BadRequest(format!(
            "The name must have 1 to {NAME_MAX} characters"
        )));
    }
    Ok(name.to_string())
}

fn name_taken(lib: &Library, playlist: i64, name: &str, own: Option<i64>) -> Result<()> {
    let same = |v: &&playlists::Variant| {
        v.playlist_id == playlist
            && Some(v.id) != own
            && v.name.to_lowercase() == name.to_lowercase()
    };
    if lib.variants.iter().any(|v| same(&v)) {
        return Err(AppError::Conflict(format!(
            "There is already a variant “{name}”"
        )));
    }
    Ok(())
}

/// Every track must be in the playlist's All tracks, also through a link.
fn check_tracks(lib: &Library, playlist: i64, tracks: &[i64]) -> Result<()> {
    let all = lib.all_tracks(playlist);
    let bad: Vec<String> = tracks
        .iter()
        .filter(|t| !all.contains(t))
        .map(i64::to_string)
        .collect();
    if bad.is_empty() {
        return Ok(());
    }
    Err(AppError::BadRequest(format!(
        "Not in this playlist: {}",
        bad.join(", ")
    )))
}

async fn set_variant_tracks(state: &AppState, variant: i64, tracks: &[i64]) -> Result<()> {
    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM variant_tracks WHERE variant_id = ?")
        .bind(variant)
        .execute(&mut *tx)
        .await?;
    for track in tracks {
        sqlx::query("INSERT OR IGNORE INTO variant_tracks (variant_id, track_id) VALUES (?, ?)")
            .bind(variant)
            .bind(track)
            .execute(&mut *tx)
            .await?;
    }
    Ok(tx.commit().await?)
}

#[derive(Deserialize)]
pub struct NewVariant {
    name: String,
    #[serde(default)]
    track_ids: Vec<i64>,
}

/// POST /api/playlists/:id/variants: a named subset of its All tracks.
pub async fn add_variant(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(new): Json<NewVariant>,
) -> Result<impl IntoResponse> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let playlist = find(&state, id).await?;
    let lib = Library::load(&state).await?;
    let name = variant_name(&new.name)?;
    name_taken(&lib, playlist.id, &name, None)?;
    check_tracks(&lib, playlist.id, &new.track_ids)?;
    // A new variant starts with the Shuffle of All tracks.
    let made: i64 = sqlx::query_scalar(
        "INSERT INTO playlist_variants (playlist_id, name, created_by, shuffle) \
         VALUES (?, ?, ?, ?) RETURNING id",
    )
    .bind(playlist.id)
    .bind(&name)
    .bind(user.id)
    .bind(playlist.shuffle)
    .fetch_one(&state.db)
    .await?;
    set_variant_tracks(&state, made, &new.track_ids).await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok((StatusCode::CREATED, Json(json!({ "id": made }))))
}

/// The variant and its playlist.
async fn find_variant(
    state: &AppState,
    id: i64,
) -> Result<(Library, playlists::Variant, Playlist)> {
    let lib = Library::load(state).await?;
    let gone = || AppError::NotFound("This variant does not exist".to_string());
    let variant = lib.variant(id).cloned().ok_or_else(gone)?;
    let playlist = lib
        .playlist(variant.playlist_id)
        .cloned()
        .ok_or_else(gone)?;
    Ok((lib, variant, playlist))
}

fn may_edit_variant(user: &User, playlist: &Playlist, variant: &playlists::Variant) -> Result<()> {
    if may_edit(user, playlist, variant.created_by) {
        return Ok(());
    }
    Err(AppError::Forbidden(
        "Only the host who made this variant, the host of the playlist and admins can change it"
            .to_string(),
    ))
}

#[derive(Deserialize)]
pub struct VariantChange {
    name: Option<String>,
    shuffle: Option<bool>,
}

/// PUT /api/playlist-variants/:id: renames it or sets its Shuffle. Shuffle is
/// how it plays, so every host may change it, as on the playlist.
pub async fn rename_variant(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(change): Json<VariantChange>,
) -> Result<impl IntoResponse> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let (lib, variant, playlist) = find_variant(&state, id).await?;
    let name = match &change.name {
        Some(name) => {
            may_edit_variant(&user, &playlist, &variant)?;
            let name = variant_name(name)?;
            name_taken(&lib, playlist.id, &name, Some(id))?;
            name
        }
        None => variant.name.clone(),
    };
    sqlx::query("UPDATE playlist_variants SET name = ?, shuffle = ? WHERE id = ?")
        .bind(&name)
        .bind(change.shuffle.unwrap_or(variant.shuffle))
        .bind(id)
        .execute(&state.db)
        .await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT)
}

/// PUT /api/playlist-variants/:id/tracks: replaces its tracks.
pub async fn variant_tracks(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(set): Json<TrackIds>,
) -> Result<impl IntoResponse> {
    editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let (lib, variant, _) = find_variant(&state, id).await?;
    check_tracks(&lib, variant.playlist_id, &set.track_ids)?;
    set_variant_tracks(&state, id, &set.track_ids).await?;
    // Playlists that link this variant lose tracks, and so their variants.
    playlists::prune_variants(&state).await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Who uses a variant: the playlists that link it, week plan entries and the standard.
/// (kind, name) per use: `link`, `time` (a variant set entry), `random` (in the
/// pool of a random entry) or `standard`.
fn variant_users(lib: &Library, slots: &[Slot], variant: i64) -> Vec<(&'static str, String)> {
    let links = lib
        .links
        .iter()
        .filter(|l| l.source_variant_id == Some(variant));
    let mut uses: Vec<(&str, String)> = links
        .filter_map(|l| Some(("link", lib.playlist(l.playlist_id)?.name.clone())))
        .collect();
    // A pick alone does not count: it is picked again.
    for slot in slots.iter().filter(|s| s.variant_ids.contains(&variant)) {
        let days: Vec<&str> = slot.days.iter().map(|d| DAYS[*d as usize - 1]).collect();
        let kind = if slot.target == Mode::Random {
            "random"
        } else {
            "time"
        };
        let name = format!("Week plan {} {}–{}", days.join(", "), slot.start, slot.end);
        uses.push((kind, name));
    }
    if lib.standard_variants.contains(&variant) {
        uses.push(("standard", "Standard".to_string()));
    }
    uses
}

/// DELETE /api/playlist-variants/:id: refused while something uses it; the
/// answer is 409 with their names.
pub async fn delete_variant(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Response> {
    let user = editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let (lib, variant, playlist) = find_variant(&state, id).await?;
    may_edit_variant(&user, &playlist, &variant)?;
    let users = variant_users(&lib, &playlists::slots(&state).await?, id);
    if !users.is_empty() {
        let names: Vec<&str> = users.iter().map(|(_, name)| name.as_str()).collect();
        let error = format!("{} use this variant. It stays.", names.join(", "));
        return Ok(used_conflict(error, users));
    }
    sqlx::query("DELETE FROM playlist_variants WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ── Settings ────────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize)]
pub struct StationSettings {
    /// Plays when nothing is planned; `None` = nothing plays then, off air.
    standard: Option<i64>,
    /// Variants of the standard that play together; none = the whole playlist.
    #[serde(default)]
    standard_variants: Vec<i64>,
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
    let lib = Library::load(&state).await?;
    Ok(Json(StationSettings {
        standard: lib.playlists.iter().find(|p| p.is_standard).map(|p| p.id),
        standard_variants: lib.standard_variants,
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
    let lib = Library::load(&state).await?;
    let mut variants = new.standard_variants;
    variants.sort_unstable();
    variants.dedup();
    let foreign = |v: &i64| {
        lib.variant(*v)
            .is_none_or(|v| Some(v.playlist_id) != new.standard)
    };
    if variants.iter().any(foreign) {
        return Err(AppError::BadRequest(
            "The variants must be of the standard playlist".to_string(),
        ));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE playlists SET is_standard = (id IS ?)")
        .bind(new.standard)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM standard_variants")
        .execute(&mut *tx)
        .await?;
    for variant in &variants {
        sqlx::query("INSERT INTO standard_variants (playlist_id, variant_id) VALUES (?, ?)")
            .bind(new.standard)
            .bind(variant)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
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
    /// Any day of the one week it plays in, or of the first week for every 2
    /// or 4 weeks. `None` = every week.
    week: Option<NaiveDate>,
    /// 0 = once, 1, 2 or 4 = every so many weeks. Missing: once with a
    /// `week`, else every week.
    every: Option<i64>,
    #[serde(default)]
    cut: bool,
    /// `all` (default), `variants` or `random`.
    #[serde(default)]
    target: Mode,
    /// Variants of `playlist_id`: none for `all`, 1+ for `variants`, 2+ for `random`.
    #[serde(default)]
    variant_ids: Vec<i64>,
}

const DAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

/// Checks the entry against the rest of the plan, `plan`. `id` 0 = a new one.
async fn checked(state: &AppState, id: i64, input: SlotInput, plan: &[Slot]) -> Result<Slot> {
    let bad = |m: &str| Err(AppError::BadRequest(m.to_string()));
    find(state, input.playlist_id).await?;
    let every = match (input.every, input.week) {
        (None, week) => u32::from(week.is_none()),
        (Some(1), _) => 1,
        (Some(0 | 2 | 4), None) => return bad("Pick the week it plays first"),
        (Some(e @ (0 | 2 | 4)), Some(_)) => e as u32,
        _ => return bad("It plays once, or every 1, 2 or 4 weeks"),
    };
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
    let mut variant_ids = input.variant_ids;
    variant_ids.sort_unstable();
    variant_ids.dedup();
    match (input.target, variant_ids.len()) {
        (Mode::All, n) if n > 0 => return bad("The whole playlist needs no variants"),
        (Mode::Variants, 0) => return bad("Pick at least one variant"),
        (Mode::Random, 0 | 1) => return bad("Pick at least two variants for a random one"),
        _ => {}
    }
    let lib = Library::load(state).await?;
    let foreign = |v: &i64| {
        lib.variant(*v)
            .is_none_or(|v| v.playlist_id != input.playlist_id)
    };
    if variant_ids.iter().any(foreign) {
        return bad("The variants must be of this playlist");
    }
    let slot = Slot {
        id,
        playlist_id: input.playlist_id,
        days,
        start: input.start,
        end: input.end,
        week: input
            .week
            .filter(|_| every != 1)
            .map(|d| d.week(chrono::Weekday::Mon).first_day()),
        every,
        cut: input.cut,
        target: input.target,
        variant_ids,
        picks: Default::default(),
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
    for other in plan {
        if other.id == id {
            continue;
        }
        if let Some(day) = slot.taken_by(other) {
            let name = find(state, other.playlist_id).await?.name;
            return Err(AppError::Conflict(format!(
                "{} {}–{} is taken by {name}. Only one playlist can play at a time.",
                DAYS[day as usize - 1],
                other.start,
                other.end
            )));
        }
    }
    // A rhythm may have started long ago: only a single week can be over.
    if slot.week.is_some_and(|w| {
        (slot.every == 0 && w + chrono::Duration::days(7) < playlists::berlin(Utc::now()).date())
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
    let plan = playlists::slots(&state).await?;
    let slot = checked(&state, id.unwrap_or(0), input, &plan).await?;
    let mut tx = state.db.begin().await?;
    let saved = write_slot(&mut tx, id, &slot).await?;
    tx.commit().await?;
    // The sync makes the picks for the next 7 days.
    playlists::sync_now(&state, &mut pushed).await;
    Ok(Json(json!({ "id": saved })))
}

/// Saves an entry with its variants, `id` `None` = a new one. Returns its id.
async fn write_slot(tx: &mut sqlx::SqliteConnection, id: Option<i64>, slot: &Slot) -> Result<i64> {
    let days: Vec<String> = slot.days.iter().map(u32::to_string).collect();
    let saved: Option<i64> = sqlx::query_scalar(if id.is_some() {
        "UPDATE playlist_slots SET playlist_id = ?, days = ?, start_time = ?, end_time = ?, \
         week = ?, cut = ?, target = ?, every = ? WHERE id = ? RETURNING id"
    } else {
        "INSERT INTO playlist_slots (playlist_id, days, start_time, end_time, week, cut, target, every) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id"
    })
    .bind(slot.playlist_id)
    .bind(days.join(","))
    .bind(&slot.start)
    .bind(&slot.end)
    .bind(slot.week.map(|w| w.to_string()))
    .bind(slot.cut)
    .bind(slot.target.as_str())
    .bind(slot.every)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let saved = saved.ok_or_else(|| AppError::NotFound("This time is gone".to_string()))?;
    sqlx::query("DELETE FROM playlist_slot_variants WHERE slot_id = ?")
        .bind(saved)
        .execute(&mut *tx)
        .await?;
    for variant in &slot.variant_ids {
        sqlx::query(
            "INSERT INTO playlist_slot_variants (slot_id, playlist_id, variant_id) VALUES (?, ?, ?)",
        )
        .bind(saved)
        .bind(slot.playlist_id)
        .bind(variant)
        .execute(&mut *tx)
        .await?;
    }
    Ok(saved)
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

#[derive(Deserialize)]
pub struct ShareInput {
    /// ISO weekday of the time, 1 = Monday.
    day: u32,
    /// 2 or 4: the other playlist plays only every so many weeks.
    every: i64,
    /// The playlist that gets the time every week.
    playlist_id: i64,
    #[serde(default)]
    target: Mode,
    #[serde(default)]
    variant_ids: Vec<i64>,
    #[serde(default)]
    cut: bool,
}

/// POST /api/playlist-slots/:id/share: entry `id` of another playlist plays
/// on `day` only every 2 or 4 weeks from its next time on, and `playlist_id`
/// gets that time every week. The rarer one plays first, so they take turns.
/// If the entry has more days, `day` becomes its own entry.
pub async fn share(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(share): Json<ShareInput>,
) -> Result<impl IntoResponse> {
    editor(&state, &headers).await?;
    let mut pushed = state.playlists.lock().await;
    let bad = |m: &str| Err(AppError::BadRequest(m.to_string()));
    let plan = playlists::slots(&state).await?;
    let gone = || AppError::NotFound("This time is gone".to_string());
    let old = plan.iter().find(|s| s.id == id).cloned().ok_or_else(gone)?;
    if ![2, 4].contains(&share.every) {
        return bad("A time can be shared every 2 or 4 weeks");
    }
    if old.every != 1 || !old.days.contains(&share.day) {
        return bad("Only a time that plays every week on this day can be shared");
    }
    if old.playlist_id == share.playlist_id {
        return bad("This playlist has this time already");
    }
    let now = playlists::berlin(Utc::now());
    let day = Slot {
        days: vec![share.day],
        ..old.clone()
    };
    let next = day.occurrences(now, now + chrono::Duration::days(7));
    let next = *next.first().ok_or_else(gone)?;
    // The plan without that day of the entry.
    let rest_days: Vec<u32> = old
        .days
        .iter()
        .copied()
        .filter(|d| *d != share.day)
        .collect();
    let mut rest: Vec<Slot> = plan.iter().filter(|s| s.id != id).cloned().collect();
    if !rest_days.is_empty() {
        rest.push(Slot {
            days: rest_days.clone(),
            ..old.clone()
        });
    }
    let moved = SlotInput {
        playlist_id: old.playlist_id,
        days: vec![share.day],
        start: old.start.clone(),
        end: old.end.clone(),
        week: Some(next),
        every: Some(share.every),
        cut: old.cut,
        target: old.target,
        variant_ids: old.variant_ids.clone(),
    };
    let moved = checked(&state, 0, moved, &rest).await?;
    let new = SlotInput {
        playlist_id: share.playlist_id,
        days: vec![share.day],
        start: old.start.clone(),
        end: old.end.clone(),
        week: None,
        every: Some(1),
        cut: share.cut,
        target: share.target,
        variant_ids: share.variant_ids,
    };
    // Every week never clashes with the moved day, which has a rhythm.
    let new = checked(&state, 0, new, &rest).await?;
    let mut tx = state.db.begin().await?;
    let moved_id = if rest_days.is_empty() {
        write_slot(&mut tx, Some(id), &moved).await?
    } else {
        let rest = Slot {
            days: rest_days,
            ..old.clone()
        };
        write_slot(&mut tx, Some(id), &rest).await?;
        write_slot(&mut tx, None, &moved).await?
    };
    // Random picks of that day go with it, as far as it still plays then.
    let keep = moved.occurrences(now, now + chrono::Duration::days(8));
    let of_day = old.picks.keys();
    for on in of_day.filter(|on| on.weekday().number_from_monday() == share.day) {
        let query = if keep.contains(on) {
            sqlx::query(
                "UPDATE playlist_slot_picks SET slot_id = ? WHERE slot_id = ? AND starts_on = ?",
            )
            .bind(moved_id)
        } else {
            sqlx::query("DELETE FROM playlist_slot_picks WHERE slot_id = ? AND starts_on = ?")
        };
        query
            .bind(id)
            .bind(on.to_string())
            .execute(&mut *tx)
            .await?;
    }
    let made = write_slot(&mut tx, None, &new).await?;
    tx.commit().await?;
    playlists::sync_now(&state, &mut pushed).await;
    Ok((StatusCode::CREATED, Json(json!({ "id": made }))))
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

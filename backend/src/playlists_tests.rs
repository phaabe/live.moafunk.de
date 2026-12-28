//! Playlists against real handlers, SQLite and a small fake AzuraCast.

use super::*;
use crate::broadcast_tests::{add_user, headers, state_with};
use crate::playlists::{self, Mode, Slot, Target};
use axum::{
    body::to_bytes,
    extract::{Multipart, Path, Query, Request},
    http::{Method, StatusCode},
    Json,
};
use chrono::{Datelike, NaiveDate, NaiveDateTime, Utc};
use handlers::playlists as api;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Mutex};

// ── Fake AzuraCast ──────────────────────────────────────────────────────────

#[derive(Default)]
struct Remote {
    calls: Vec<(String, Value)>,
    playlists: Vec<Value>,
    /// (playlist, media)
    media: Vec<(i64, Value)>,
    now: Value,
    queue: Vec<Value>,
    history: Vec<Value>,
    sound: Value,
    next_id: i64,
    down: bool,
    /// The station's player is stopped; AzuraCast itself still answers.
    player_off: bool,
    /// Lines the player answers to a command.
    telnet: Vec<String>,
    /// Request ids that wait in the player's request queue.
    queued: Vec<String>,
}

type Fake = Arc<Mutex<Remote>>;

async fn fake_azuracast(
    axum::extract::State(fake): axum::extract::State<Fake>,
    request: Request,
) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().replace("/api", "");
    let query = request.uri().query().unwrap_or_default().to_string();
    assert_eq!(request.headers()["x-api-key"], "test-key");
    if fake.lock().unwrap().down {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let range = request.headers().get("range");
    let range = range.map(|r| r.to_str().unwrap().to_string());
    let bytes = if path.ends_with("/files/upload") {
        return fake_upload(
            &fake,
            <Multipart as axum::extract::FromRequest<()>>::from_request(request, &())
                .await
                .unwrap(),
        )
        .await;
    } else {
        to_bytes(request.into_body(), usize::MAX).await.unwrap()
    };
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let mut f = fake.lock().unwrap();
    f.calls.push((format!("{method} {path}"), body.clone()));
    let id = path
        .split('/')
        .find_map(|p| p.parse::<i64>().ok())
        .unwrap_or_default();
    let answer = match (
        &method,
        path.trim_start_matches("/station/moafunk_playlist"),
    ) {
        (&Method::GET, "/nowplaying/moafunk_playlist") => f.now.clone(),
        (&Method::GET, "/queue") => json!(f.queue),
        (&Method::GET, "/status") => {
            json!({"backendRunning": !f.player_off, "frontendRunning": true})
        }
        (&Method::GET, "/playlists") => json!(f.playlists),
        (&Method::POST, "/playlists") => {
            f.next_id += 1;
            let mut made = body;
            made["id"] = json!(f.next_id);
            f.playlists.push(made.clone());
            made
        }
        (&Method::GET, "/files/list") if query.contains("currentDirectory=") => {
            let dir = query.split("currentDirectory=").nth(1).unwrap();
            let dir = format!("{}/", dir.split('&').next().unwrap());
            let mut rows: Vec<Value> = Vec::new();
            for (_, m) in &f.media {
                let inside = m["path"].as_str().unwrap().starts_with(&dir);
                if inside && !rows.iter().any(|r| r["media"]["id"] == m["id"]) {
                    rows.push(json!({"path": m["path"], "media": m}));
                }
            }
            json!({"rows": rows, "total_pages": 1})
        }
        (&Method::GET, "/files/list") => {
            let of: i64 = query.rsplit(':').next().unwrap().parse().unwrap();
            let rows: Vec<Value> = f
                .media
                .iter()
                .filter(|(p, _)| *p == of)
                .map(|(_, m)| json!({ "media": m }))
                .collect();
            json!({"rows": rows, "total_pages": 1})
        }
        (&Method::GET, "/history") => json!({"rows": f.history, "total_pages": 1}),
        (&Method::GET, "/profile/edit") => json!({"backend_config": f.sound}),
        (&Method::PUT, "/profile/edit") => {
            f.sound = body["backend_config"].clone();
            json!({"success": true})
        }
        (&Method::GET, "/file/7/play") => {
            let range = range.as_deref().unwrap_or("all").to_string();
            return (
                StatusCode::PARTIAL_CONTENT,
                [
                    ("content-type", "audio/mpeg"),
                    ("content-range", "bytes 0-3/9"),
                ],
                range,
            )
                .into_response();
        }
        (&Method::GET, p) if p.ends_with("/play") => return StatusCode::NOT_FOUND.into_response(),
        (&Method::PUT, "/files/batch") if body["do"] == "playlist" => {
            // Sets the playlists of these files, like AzuraCast. 0 = in none.
            for path in body["files"].as_array().unwrap() {
                let media = f.media.iter().find(|(_, m)| m["path"] == *path);
                let media = media.unwrap().1.clone();
                f.media.retain(|(_, m)| m["path"] != *path);
                let ids = body["playlists"].as_array().unwrap();
                for id in ids {
                    f.media.push((id.as_i64().unwrap(), media.clone()));
                }
                if ids.is_empty() {
                    f.media.push((0, media));
                }
            }
            json!({"success": true})
        }
        (&Method::PUT, "/files/batch") => {
            let dir = format!("{}/", body["dirs"][0].as_str().unwrap());
            f.media
                .retain(|(_, m)| !m["path"].as_str().unwrap().starts_with(&dir));
            json!({"success": true})
        }
        (&Method::GET, p) if p.ends_with("/order") => {
            let rows: Vec<Value> = f
                .media
                .iter()
                .filter(|(p, _)| *p == id)
                .map(|(_, m)| json!({"id": m["id"].as_i64().unwrap() + 100, "media": m}))
                .collect();
            json!(rows)
        }
        (&Method::PUT, p) if p.starts_with("/playlist/") && !p.ends_with("/order") => {
            let Some(playlist) = f.playlists.iter_mut().find(|p| p["id"] == id) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            playlist
                .as_object_mut()
                .unwrap()
                .extend(body.as_object().unwrap().clone());
            json!({"success": true})
        }
        (&Method::DELETE, p) if p.starts_with("/file/") => {
            f.media.retain(|(_, m)| m["id"] != id);
            json!({"success": true})
        }
        (&Method::DELETE, p) if p.starts_with("/playlist/") => {
            f.playlists.retain(|p| p["id"] != id);
            json!({"success": true})
        }
        (&Method::PUT, "/admin/debug/station/moafunk_playlist/telnet") => {
            let command = body["command"].as_str().unwrap_or_default();
            let response = match command {
                "requests.queue" => vec![f.queued.join(" ")],
                c if c.starts_with("requests.push ") => vec!["7".to_string()],
                _ => f.telnet.clone(),
            };
            json!({"logs": [{"message": "Telnet Command Response", "context": {"response": response}}]})
        }
        (&Method::DELETE, p) if p.starts_with("/queue/") => {
            f.queue.clear();
            json!({"success": true})
        }
        _ => json!({"success": true}),
    };
    Json(answer).into_response()
}

/// Files named "broken…" have no music: AzuraCast keeps them with length 0.
/// Without `searchPhrase` the file goes into no playlist (0).
async fn fake_upload(fake: &Fake, mut form: Multipart) -> Response {
    let mut fields: HashMap<String, String> = HashMap::new();
    while let Some(field) = form.next_field().await.unwrap() {
        let name = field.name().unwrap().to_string();
        let data = field.bytes().await.unwrap();
        fields.insert(name, String::from_utf8_lossy(&data).to_string());
    }
    let mut f = fake.lock().unwrap();
    f.calls
        .push(("POST upload".to_string(), json!(fields.clone())));
    if fields["flowChunkNumber"] == fields["flowTotalChunks"] {
        f.next_id += 1;
        let (id, file) = (f.next_id, &fields["flowFilename"]);
        let media = json!({
            "id": id, "song_id": format!("song{id}"), "title": file, "artist": "A",
            "length": if file.starts_with("broken") { 0.0 } else { 200.0 },
            "path": format!("{}/{file}", fields["currentDirectory"]),
        });
        let playlist = fields
            .get("searchPhrase")
            .map(|p| p.rsplit(':').next().unwrap());
        f.media
            .push((playlist.map_or(0, |p| p.parse().unwrap()), media));
    }
    Json(json!({"success": true})).into_response()
}

async fn setup() -> (Arc<AppState>, Fake, tempfile::TempDir) {
    let fake = Fake::default();
    let app = Router::new()
        .fallback(fake_azuracast)
        .layer(DefaultBodyLimit::disable())
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    fake.lock().unwrap().now =
        json!({"is_online": true, "now_playing": null, "playing_next": null});
    let (state, temp) =
        state_with(json!({"azuracast_url": url, "azuracast_api_key": "test-key"})).await;
    (state, fake, temp)
}

// ── Helpers ─────────────────────────────────────────────────────────────────

async fn reply(result: Result<impl IntoResponse>) -> (StatusCode, Value) {
    let response = result.into_response();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn body<T: serde::de::DeserializeOwned>(value: Value) -> Json<T> {
    Json(serde_json::from_value(value).unwrap())
}

/// A host with login headers and a playlist per name; the first is the standard.
async fn with_playlists(state: &Arc<AppState>, names: &[&str]) -> (HeaderMap, Vec<i64>) {
    let host = add_user(state, "jens", "host").await;
    let h = headers(state, host).await;
    let mut ids = Vec::new();
    for name in names {
        let new = body(json!({ "name": name }));
        let (status, made) = reply(api::create(State(state.clone()), h.clone(), new).await).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        ids.push(made["id"].as_i64().unwrap());
    }
    // A new playlist is never the standard; these tests start with one.
    if let Some(first) = ids.first() {
        sqlx::query("UPDATE playlists SET is_standard = 1 WHERE id = ?")
            .bind(first)
            .execute(&state.db)
            .await
            .unwrap();
    }
    (h, ids)
}

async fn listed(state: &Arc<AppState>, h: &HeaderMap) -> Value {
    let (status, list) = reply(api::list(State(state.clone()), h.clone()).await).await;
    assert_eq!(status, StatusCode::OK);
    list
}

async fn plan(state: &Arc<AppState>, h: &HeaderMap, slot: Value) -> (StatusCode, Value) {
    reply(api::add_slot(State(state.clone()), h.clone(), body(slot)).await).await
}

/// A file in one part; its bytes are its name.
async fn upload(
    state: &Arc<AppState>,
    h: &HeaderMap,
    playlist: &str,
    filename: &str,
) -> (StatusCode, Value) {
    let data = filename.as_bytes().to_vec();
    let id = uuid::Uuid::new_v4();
    upload_part(state, h, playlist, filename, id, (1, 1), data).await
}

/// One part of an upload: (part, parts).
async fn upload_part(
    state: &Arc<AppState>,
    h: &HeaderMap,
    playlist: &str,
    filename: &str,
    id: uuid::Uuid,
    (part, parts): (u32, u32),
    data: Vec<u8>,
) -> (StatusCode, Value) {
    let q = serde_json::from_value(json!({
        "upload": id.to_string(), "filename": filename,
        "part": part, "parts": parts, "size": data.len() as u64 * u64::from(parts),
    }));
    reply(
        api::upload_track(
            State(state.clone()),
            h.clone(),
            Path(playlist.to_string()),
            Query(q.unwrap()),
            axum::body::Bytes::from(data),
        )
        .await,
    )
    .await
}

/// Saves the settings as an admin, with `change` on top of the old ones.
async fn save_settings(state: &Arc<AppState>, change: Value) {
    let admin = add_user(state, &uuid::Uuid::new_v4().to_string(), "admin").await;
    let h = headers(state, admin).await;
    let (_, mut new) = reply(api::settings(State(state.clone()), h.clone()).await).await;
    new.as_object_mut()
        .unwrap()
        .extend(change.as_object().unwrap().clone());
    let saved = api::update_settings(State(state.clone()), h, body(new)).await;
    assert_eq!(reply(saved).await.0, StatusCode::NO_CONTENT);
}

async fn change(state: &Arc<AppState>, h: &HeaderMap, id: i64, change: Value) -> StatusCode {
    reply(api::update(State(state.clone()), h.clone(), Path(id), body(change)).await)
        .await
        .0
}

async fn track_list(state: &Arc<AppState>, h: &HeaderMap, playlist: &str) -> Value {
    let path = Path(playlist.to_string());
    reply(api::tracks(State(state.clone()), h.clone(), path).await)
        .await
        .1["tracks"]
        .clone()
}

/// AzuraCast's playlist with this name.
fn named(fake: &Fake, name: &str) -> Option<Value> {
    let f = fake.lock().unwrap();
    f.playlists.iter().find(|p| p["name"] == name).cloned()
}

fn az_id(fake: &Fake, name: &str) -> i64 {
    named(fake, name).unwrap()["id"].as_i64().unwrap()
}

/// AzuraCast's playlists of a file, sorted; 0 = in none.
fn playlists_of(fake: &Fake, file: &str) -> Vec<i64> {
    let f = fake.lock().unwrap();
    let has = f
        .media
        .iter()
        .filter(|(_, m)| m["path"].as_str().unwrap().ends_with(file));
    let mut ids: Vec<i64> = has.map(|(p, _)| *p).collect();
    ids.sort_unstable();
    ids
}

fn force(on: bool) -> Query<api::Force> {
    Query(serde_json::from_value(json!({ "force": on })).unwrap())
}

fn remote(fake: &Fake, id: i64) -> Value {
    let f = fake.lock().unwrap();
    let found = f.playlists.iter().find(|p| p["id"] == id);
    found.unwrap().clone()
}

fn calls(fake: &Fake, start: &str) -> Vec<Value> {
    let f = fake.lock().unwrap();
    let hits = f.calls.iter().filter(|(c, _)| c.starts_with(start));
    hits.map(|(_, body)| body.clone()).collect()
}

fn slot(days: &[u32], start: &str, end: &str, week: Option<&str>) -> Slot {
    Slot {
        id: 1,
        playlist_id: 1,
        days: days.to_vec(),
        start: start.into(),
        end: end.into(),
        week: week.map(|w| w.parse().unwrap()),
        every: u32::from(week.is_none()),
        cut: false,
        target: Mode::All,
        variant_ids: vec![],
        picks: Default::default(),
    }
}

fn at(value: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M").unwrap()
}

// ── Plan rules ──────────────────────────────────────────────────────────────

#[test]
fn entries_overlap_by_the_minute_also_over_midnight_and_the_week_end() {
    let dub = slot(&[3], "18:00", "22:00", None);
    assert_eq!(slot(&[3], "22:00", "23:00", None).taken_by(&dub), None);
    assert_eq!(
        slot(&[2, 3], "21:59", "23:00", None).taken_by(&dub),
        Some(3)
    );
    assert_eq!(slot(&[4], "18:00", "22:00", None).taken_by(&dub), None);
    // Sunday night reaches into Monday.
    let night = slot(&[7], "23:00", "02:00", None);
    assert_eq!(slot(&[1], "01:00", "03:00", None).taken_by(&night), Some(7));
    assert_eq!(night.taken_by(&slot(&[1], "01:00", "03:00", None)), Some(1));
    assert_eq!(slot(&[1], "02:00", "03:00", None).taken_by(&night), None);
    // 24 hours.
    let day = slot(&[1], "08:00", "08:00", None);
    assert_eq!(slot(&[2], "07:00", "09:00", None).taken_by(&day), Some(1));
    assert_eq!(slot(&[2], "08:00", "09:00", None).taken_by(&day), None);
}

#[test]
fn an_entry_for_one_week_clashes_only_where_it_really_plays() {
    let weekly = slot(&[3], "18:00", "22:00", None);
    let once = slot(&[3], "20:00", "21:00", Some("2026-12-14"));
    // Once goes first: it cuts into the weekly entry, it does not clash.
    assert_eq!(once.taken_by(&weekly), None);
    assert_eq!(weekly.taken_by(&once), None);
    let same_week = slot(&[3], "20:30", "22:00", Some("2026-12-14"));
    assert_eq!(same_week.taken_by(&once), Some(3));
    let later = slot(&[3], "20:00", "21:00", Some("2026-12-21"));
    assert_eq!(once.taken_by(&later), None);
    // Sunday night of one week against Monday of the next.
    let night = slot(&[7], "23:00", "02:00", Some("2026-12-14"));
    let monday = slot(&[1], "01:00", "03:00", Some("2026-12-21"));
    assert_eq!(monday.taken_by(&night), Some(7));
}

#[test]
fn running_since_knows_the_start_of_the_window() {
    let night = slot(&[7], "23:00", "02:00", None);
    // 2026-12-20 is a Sunday.
    let since = Some(at("2026-12-20 23:00"));
    assert_eq!(night.running_since(at("2026-12-20 23:00")), since);
    assert_eq!(night.running_since(at("2026-12-21 01:59")), since);
    assert_eq!(night.running_since(at("2026-12-21 02:00")), None);
    assert_eq!(night.running_since(at("2026-12-20 22:59")), None);
    let once = slot(&[7], "23:00", "02:00", Some("2026-12-14"));
    assert_eq!(once.running_since(at("2026-12-21 01:00")), since);
    assert_eq!(once.running_since(at("2026-12-28 01:00")), None);
}

/// An entry every `n` weeks from `week`; 0 = once in `week`.
fn every(n: u32, days: &[u32], start: &str, end: &str, week: Option<&str>) -> Slot {
    Slot {
        every: n,
        ..slot(days, start, end, week)
    }
}

#[test]
fn only_entries_with_the_same_rhythm_clash() {
    // 2026-12-14 is a Monday.
    let weekly = slot(&[3], "18:00", "22:00", None);
    let once = slot(&[3], "20:00", "21:00", Some("2026-12-14"));
    let two = every(2, &[3], "19:00", "20:00", Some("2026-12-14"));
    let four = every(4, &[3], "18:00", "19:00", Some("2026-12-14"));
    for (a, b) in [
        (&weekly, &once),
        (&weekly, &two),
        (&weekly, &four),
        (&once, &two),
        (&once, &four),
        (&two, &four),
    ] {
        assert_eq!(
            (a.taken_by(b), b.taken_by(a)),
            (None, None),
            "the rarer one goes first"
        );
    }
    // Every 2 weeks: the same weeks clash, the weeks in between do not.
    let wed = |every_n: u32, week: &str| every(every_n, &[3], "19:30", "21:00", Some(week));
    assert_eq!(wed(2, "2026-12-28").taken_by(&two), Some(3));
    assert_eq!(
        wed(2, "2026-11-30").taken_by(&two),
        Some(3),
        "a first week before"
    );
    assert_eq!(wed(2, "2026-12-21").taken_by(&two), None);
    // Every 4 weeks: 2 weeks apart is free, 4 weeks apart is not.
    let four_between = every(4, &[3], "18:30", "19:00", Some("2026-12-28"));
    assert_eq!(four_between.taken_by(&four), None);
    let four_later = every(4, &[3], "18:30", "19:00", Some("2027-01-11"));
    assert_eq!(four_later.taken_by(&four), Some(3));
    // Sunday night of its week runs into Monday of the week after.
    let night = every(2, &[7], "23:00", "02:00", Some("2026-12-14"));
    let monday_after = every(2, &[1], "01:00", "03:00", Some("2026-12-21"));
    let monday_same = every(2, &[1], "01:00", "03:00", Some("2026-12-14"));
    assert_eq!(monday_after.taken_by(&night), Some(7));
    assert_eq!(monday_same.taken_by(&night), None);
}

#[test]
fn every_2_and_4_weeks_play_from_their_first_week_on_also_over_the_year_end() {
    let dates = |s: &Slot| -> Vec<String> {
        let dates = s.occurrences(at("2026-12-07 00:00"), at("2027-02-01 00:00"));
        dates.iter().map(|d| d.to_string()).collect()
    };
    // The first week is 2026-12-21: 2026-12-07 and 2026-12-14 are before it.
    let two = every(2, &[1], "10:00", "12:00", Some("2026-12-21"));
    let four = every(4, &[1], "10:00", "12:00", Some("2026-12-21"));
    let once = every(0, &[1], "10:00", "12:00", Some("2026-12-21"));
    assert_eq!(dates(&two), ["2026-12-21", "2027-01-04", "2027-01-18"]);
    assert_eq!(dates(&four), ["2026-12-21", "2027-01-18"]);
    assert_eq!(dates(&once), ["2026-12-21"]);
    assert_eq!(two.running_since(at("2026-12-14 11:00")), None, "before");
    assert_eq!(
        two.running_since(at("2026-12-21 11:00")),
        Some(at("2026-12-21 10:00"))
    );
    assert_eq!(two.running_since(at("2026-12-28 11:00")), None);
    assert_eq!(
        two.running_since(at("2027-01-04 11:59")),
        Some(at("2027-01-04 10:00"))
    );
    // Thursday 2026-12-31 23:00 into the new year.
    let night = every(4, &[4], "23:00", "02:00", Some("2026-12-28"));
    assert_eq!(
        night.running_since(at("2027-01-01 01:00")),
        Some(at("2026-12-31 23:00"))
    );
    assert_eq!(night.running_since(at("2027-01-08 01:00")), None);
    assert_eq!(
        night.running_since(at("2027-01-29 01:00")),
        Some(at("2027-01-28 23:00"))
    );
    assert_eq!(dates(&night), ["2026-12-31", "2027-01-28"]);
}

#[test]
fn a_rarer_entry_cuts_its_time_out_of_the_others() {
    let day = |d: &str| -> NaiveDate { d.parse().unwrap() };
    let weekly = slot(&[3], "18:00", "22:00", None);
    let once = slot(&[3], "20:00", "21:00", Some("2026-12-14"));
    let plan = [weekly.clone(), once.clone()];
    assert_eq!(
        weekly.pieces(day("2026-12-16"), &plan),
        [
            (at("2026-12-16 18:00"), at("2026-12-16 20:00")),
            (at("2026-12-16 21:00"), at("2026-12-16 22:00"))
        ]
    );
    assert_eq!(
        weekly.pieces(day("2026-12-23"), &plan),
        [(at("2026-12-23 18:00"), at("2026-12-23 22:00"))]
    );
    assert_eq!(
        once.pieces(day("2026-12-16"), &plan),
        [(at("2026-12-16 20:00"), at("2026-12-16 21:00"))],
        "once is never cut"
    );

    // Tuesday 22:00 to Wednesday 04:00, the rarer time on Wednesday 01:00–02:00.
    let night = slot(&[2], "22:00", "04:00", None);
    let two = every(2, &[3], "01:00", "02:00", Some("2026-12-14"));
    let plan = [night.clone(), two.clone()];
    assert_eq!(
        night.pieces(day("2026-12-15"), &plan),
        [
            (at("2026-12-15 22:00"), at("2026-12-16 01:00")),
            (at("2026-12-16 02:00"), at("2026-12-16 04:00"))
        ]
    );
    assert_eq!(
        night.pieces(day("2026-12-22"), &plan).len(),
        1,
        "not its week"
    );
    assert_eq!(
        night.cut_items(day("2026-12-15"), &plan),
        [
            json!({"start_time": 2200, "end_time": 100, "days": [2], "loop_once": false,
                   "start_date": "2026-12-15", "end_date": "2026-12-15"}),
            json!({"start_time": 200, "end_time": 400, "days": [3], "loop_once": false,
                   "start_date": "2026-12-16", "end_date": "2026-12-16"}),
        ]
    );

    // Every 4 weeks cuts every 2, not the other way round; a cut can take all.
    let four = every(4, &[3], "00:00", "06:00", Some("2026-12-14"));
    let plan = [night.clone(), two.clone(), four.clone()];
    assert_eq!(two.pieces(day("2026-12-16"), &plan), []);
    assert_eq!(
        four.pieces(day("2026-12-16"), &plan),
        [(at("2026-12-16 00:00"), at("2026-12-16 06:00"))]
    );
    assert_eq!(
        night.pieces(day("2026-12-15"), &plan),
        [(at("2026-12-15 22:00"), at("2026-12-16 00:00"))]
    );
}

#[test]
fn the_rarer_entry_is_on_air_and_the_other_one_before_and_after_it() {
    let weekly = Slot {
        id: 1,
        ..slot(&[3], "18:00", "22:00", None)
    };
    let once = Slot {
        id: 2,
        ..slot(&[3], "20:00", "21:00", Some("2026-12-14"))
    };
    let two = Slot {
        id: 3,
        ..every(2, &[3], "19:00", "20:30", Some("2026-12-14"))
    };
    let on =
        |plan: &[Slot], t: &str| playlists::running(plan, at(t)).map(|(s, since)| (s.id, since));
    for plan in [
        vec![weekly.clone(), once.clone(), two.clone()],
        vec![two.clone(), once.clone(), weekly.clone()],
    ] {
        assert_eq!(
            on(&plan, "2026-12-16 18:30"),
            Some((1, at("2026-12-16 18:00")))
        );
        assert_eq!(
            on(&plan, "2026-12-16 19:30"),
            Some((3, at("2026-12-16 19:00")))
        );
        assert_eq!(
            on(&plan, "2026-12-16 20:15"),
            Some((2, at("2026-12-16 20:00")))
        );
        assert_eq!(
            on(&plan, "2026-12-16 21:30"),
            Some((1, at("2026-12-16 18:00"))),
            "after it, since its own start"
        );
        assert_eq!(
            on(&plan, "2026-12-23 19:30"),
            Some((1, at("2026-12-23 18:00")))
        );
        assert_eq!(
            on(&plan, "2026-12-30 20:15"),
            Some((3, at("2026-12-30 19:00")))
        );
        assert_eq!(on(&plan, "2026-12-30 22:00"), None);
    }
}

// ── Playlists ───────────────────────────────────────────────────────────────

#[tokio::test]
async fn without_azuracast_there_are_no_playlists() {
    let (state, _temp) = state_with(json!({})).await;
    let host = add_user(&state, "jens", "host").await;
    let h = headers(&state, host).await;
    let (status, _) = reply(api::list(State(state.clone()), h).await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (now, next) = playlists::public(&state, false);
    assert!(now.is_none() && next.is_none());
}

/// PUT /api/settings/services as an admin.
async fn set_services(state: &Arc<AppState>, h: &HeaderMap, new: Value) -> (StatusCode, Value) {
    let set = handlers::settings::set_services(State(state.clone()), h.clone(), body(new));
    reply(set.await).await
}

#[tokio::test]
async fn an_admin_turns_the_playlists_off_and_on() {
    let (state, fake, temp) = setup().await;
    let file = temp.path().join("azuracast.switch");
    let server = || std::fs::read_to_string(&file).unwrap();
    playlists::load_switch(&state, file.clone()).await;
    assert_eq!(server(), "on");
    let (host, _) = with_playlists(&state, &["House"]).await;
    poll(&state, 0).await;
    let admin = add_user(&state, "anton", "admin").await;
    let admin = headers(&state, admin).await;
    let list = || async {
        let list = api::list(State(state.clone()), host.clone()).await;
        reply(list).await
    };
    let services = |on: bool| json!({"soundcloud": true, "instagram": true, "playlists": on});
    assert_eq!(list().await.0, StatusCode::OK);

    let changed = set_services(&state, &admin, services(false)).await;
    assert_eq!(changed, (StatusCode::OK, services(false)));
    assert_eq!(server(), "off");
    let (status, answer) = list().await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(answer.to_string().contains("turned off"), "{answer}");
    let (now, next) = playlists::public(&state, false);
    assert!(now.is_none() && next.is_none());

    // A page that does not know the switch leaves it.
    let old = json!({"soundcloud": true, "instagram": false});
    let (_, kept) = set_services(&state, &admin, old).await;
    assert_eq!(kept["playlists"], false);

    // A restart keeps it, also when the file is gone.
    std::fs::remove_file(&file).unwrap();
    playlists::load_switch(&state, file.clone()).await;
    assert_eq!(server(), "off");
    assert_eq!(playlists::switched_on(&state), Some(false));

    fake.lock().unwrap().down = true;
    set_services(&state, &admin, services(true)).await;
    assert_eq!(server(), "on");
    // AzuraCast needs a moment: that is starting, not what was on before.
    let shown = || json!(playlists::public(&state, false).0);
    assert_eq!(shown(), json!({"state": "starting"}));
    for round in 1..playlists::START_POLLS {
        poll(&state, round.into()).await;
        assert_eq!(shown(), json!({"state": "starting"}));
    }
    // It never came.
    poll(&state, 0).await;
    assert_eq!(shown(), json!({"state": "down"}));
    fake.lock().unwrap().down = false;
    poll(&state, 0).await;
    let (status, answer) = list().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["playlists"][0]["name"], "House");
}

#[tokio::test]
async fn a_switch_the_server_cannot_get_changes_nothing() {
    let (state, _fake, temp) = setup().await;
    playlists::load_switch(&state, temp.path().join("gone/azuracast.switch")).await;
    assert!(playlists::switch(&state, false).await.is_err());
    assert_eq!(playlists::switched_on(&state), Some(true));
    assert!(crate::db::is_service_enabled(&state.db, crate::db::PLAYLISTS_ENABLED).await);
}

#[tokio::test]
async fn azuracast_that_still_runs_while_off_is_noticed() {
    let (state, fake, _temp) = setup().await;
    playlists::switch(&state, false).await.unwrap();
    let mut still_up = 0;
    for _ in 0..playlists::STOPPED_AFTER {
        playlists::check_stopped(&state, &mut still_up).await;
    }
    assert_eq!(still_up, playlists::STOPPED_AFTER);
    fake.lock().unwrap().down = true;
    playlists::check_stopped(&state, &mut still_up).await;
    assert_eq!(still_up, 0);
}

#[tokio::test]
async fn a_server_without_azuracast_has_no_playlists_switch() {
    let (state, _temp) = state_with(json!({})).await;
    let admin = add_user(&state, "anton", "admin").await;
    let h = headers(&state, admin).await;
    let new = json!({"soundcloud": true, "instagram": true, "playlists": false});
    let (status, services) = set_services(&state, &h, new).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(services, json!({"soundcloud": true, "instagram": true}));
    assert!(crate::db::is_service_enabled(&state.db, crate::db::PLAYLISTS_ENABLED).await);
}

#[tokio::test]
async fn the_public_status_says_starting_until_azuracast_answers() {
    let (state, _fake, _temp) = setup().await;
    let (now, _) = playlists::public(&state, false);
    assert_eq!(json!(now), json!({"state": "starting"}));
}

#[tokio::test]
async fn only_hosts_and_admins_may_use_playlists() {
    let (state, _fake, _temp) = setup().await;
    let guest = add_user(&state, "guest", "guest").await;
    for (h, want) in [
        (HeaderMap::new(), StatusCode::UNAUTHORIZED),
        (headers(&state, guest).await, StatusCode::FORBIDDEN),
    ] {
        let s = || State(state.clone());
        let name = || body(json!({"name": "House"}));
        assert_eq!(reply(api::list(s(), h.clone()).await).await.0, want);
        assert_eq!(
            reply(api::create(s(), h.clone(), name()).await).await.0,
            want
        );
        assert_eq!(reply(api::skip(s(), h.clone()).await).await.0, want);
        assert_eq!(
            reply(api::delete(s(), h.clone(), Path(1)).await).await.0,
            want
        );
        assert_eq!(
            reply(api::delete_slot(s(), h.clone(), Path(1)).await)
                .await
                .0,
            want
        );
        assert_eq!(upload(&state, &h, "jingles", "a.mp3").await.0, want);
    }
}

#[tokio::test]
async fn one_playlist_plays_at_a_time() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub", "Disco"]).await;
    let slot = json!({"playlist_id": ids[1], "days": [5, 3], "start": "18:00", "end": "22:00", "week": null});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);

    // The standard playlist has no schedule, the planned one has, the rest has
    // no AzuraCast playlist at all.
    let (house, dub) = (named(&fake, "House").unwrap(), named(&fake, "Dub").unwrap());
    assert_eq!(
        (&house["is_enabled"], &house["schedule_items"]),
        (&json!(true), &json!([]))
    );
    assert_eq!(dub["is_enabled"], true);
    assert_eq!(
        dub["schedule_items"],
        json!([{"start_time": 1800, "end_time": 2200, "days": [3, 5],
                "start_date": null, "end_date": null, "loop_once": false}])
    );
    assert!(named(&fake, "Disco").is_none());

    // The standard moves: House is off now, Dub plays in every gap.
    save_settings(&state, json!({"standard": ids[1]})).await;
    assert_eq!(named(&fake, "House").unwrap()["is_enabled"], false);
    let dub = named(&fake, "Dub").unwrap();
    assert_eq!(
        (&dub["is_enabled"], &dub["schedule_items"]),
        (&json!(true), &json!([]))
    );
    let standards: Vec<Value> = listed(&state, &h).await["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["standard"].clone())
        .collect();
    assert_eq!(standards, [json!(false), json!(true), json!(false)]);
}

#[tokio::test]
async fn a_new_playlist_is_not_the_standard() {
    let (state, _fake, _temp) = setup().await;
    let host = add_user(&state, "jens", "host").await;
    let h = headers(&state, host).await;
    let new = body(json!({ "name": "House" }));
    let (status, made) = reply(api::create(State(state.clone()), h.clone(), new).await).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let list = listed(&state, &h).await;
    assert_eq!(
        list["playlists"][0]["standard"], false,
        "off air until an admin picks one"
    );
}

#[tokio::test]
async fn without_a_standard_nothing_plays_when_nothing_is_planned() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let slot =
        json!({"playlist_id": ids[1], "days": [1], "start": "18:00", "end": "22:00", "week": null});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);

    // Off air: only the planned one is on, and only at its times.
    save_settings(&state, json!({"standard": null})).await;
    assert_eq!(named(&fake, "House").unwrap()["is_enabled"], false);
    assert_eq!(named(&fake, "Dub").unwrap()["is_enabled"], true);
    assert_ne!(named(&fake, "Dub").unwrap()["schedule_items"], json!([]));

    // A new playlist does not end it; picking a standard does.
    let name = body(json!({"name": "Disco"}));
    api::create(State(state.clone()), h.clone(), name)
        .await
        .unwrap();
    let standards = |list: Value| -> Vec<Value> {
        list["playlists"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["standard"].clone())
            .collect()
    };
    assert_eq!(
        standards(listed(&state, &h).await),
        [json!(false), json!(false), json!(false)]
    );
    save_settings(&state, json!({"standard": ids[0]})).await;
    assert_eq!(named(&fake, "House").unwrap()["is_enabled"], true);
    assert_eq!(
        standards(listed(&state, &h).await),
        [json!(true), json!(false), json!(false)]
    );
}

#[tokio::test]
async fn a_taken_time_is_refused_and_an_edit_does_not_clash_with_itself() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub", "Jazz"]).await;
    let dub =
        json!({"playlist_id": ids[1], "days": [3], "start": "18:00", "end": "22:00", "week": null});
    let (_, made) = plan(&state, &h, dub).await;
    let jazz = json!({"playlist_id": ids[2], "days": [3, 4], "start": "21:00", "end": "23:00", "week": null});
    let (status, error) = plan(&state, &h, jazz).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        error["error"],
        "Mi 18:00–22:00 is taken by Dub. Only one playlist can play at a time."
    );
    let longer = json!({"playlist_id": ids[1], "days": [3], "start": "17:00", "end": "22:00", "week": null, "cut": true});
    let id = Path(made["id"].as_i64().unwrap());
    let (status, _) =
        reply(api::update_slot(State(state.clone()), h.clone(), id, body(longer)).await).await;
    assert_eq!(status, StatusCode::OK);
    let slots = listed(&state, &h).await["slots"].clone();
    assert_eq!(slots.as_array().unwrap().len(), 1);
    assert_eq!(
        (&slots[0]["start"], &slots[0]["cut"]),
        (&json!("17:00"), &json!(true))
    );

    for bad in [
        json!({"playlist_id": ids[1], "days": [], "start": "01:00", "end": "02:00", "week": null}),
        json!({"playlist_id": ids[1], "days": [8], "start": "01:00", "end": "02:00", "week": null}),
        json!({"playlist_id": ids[1], "days": [1], "start": "1:00", "end": "02:00", "week": null}),
        // Monday runs into Tuesday, which starts again at the same time.
        json!({"playlist_id": ids[1], "days": [1, 2], "start": "08:00", "end": "08:00", "week": "2020-01-01"}),
    ] {
        assert_eq!(plan(&state, &h, bad).await.0, StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn a_whole_day_goes_to_azuracast_in_two_halves() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let week = playlists::berlin(Utc::now()).date() + chrono::Duration::days(7);
    let monday: NaiveDate = week.week(chrono::Weekday::Mon).first_day();
    let slot =
        json!({"playlist_id": ids[1], "days": [7], "start": "18:00", "end": "18:00", "week": week});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);
    let day = |d: i64| json!(monday + chrono::Duration::days(d));
    assert_eq!(
        named(&fake, "Dub").unwrap()["schedule_items"],
        json!([
            {"start_time": 1800, "end_time": 600, "days": [7],
             "start_date": day(0), "end_date": day(6), "loop_once": false},
            {"start_time": 600, "end_time": 1800, "days": [1],
             "start_date": day(1), "end_date": day(7), "loop_once": false},
        ])
    );
}

#[tokio::test]
async fn names_are_used_once() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    for (name, want) in [
        (" house ", StatusCode::CONFLICT),
        ("Moafunk jingles", StatusCode::CONFLICT),
        ("moafunk jingles on air", StatusCode::CONFLICT),
        ("  ", StatusCode::BAD_REQUEST),
    ] {
        let new = body(json!({ "name": name }));
        let made = api::create(State(state.clone()), h.clone(), new).await;
        assert_eq!(reply(made).await.0, want, "{name}");
    }
    let same = body(json!({"name": "HOUSE"}));
    let renamed = api::update(State(state.clone()), h.clone(), Path(ids[0]), same).await;
    assert_eq!(reply(renamed).await.0, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn deleting_a_playlist_takes_its_times_along_and_keeps_its_files() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let slot =
        json!({"playlist_id": ids[1], "days": [3], "start": "18:00", "end": "22:00", "week": null});
    plan(&state, &h, slot).await;
    upload(&state, &h, &ids[1].to_string(), "a.mp3").await;
    assert_eq!(playlists_of(&fake, "a.mp3"), [az_id(&fake, "Dub")]);
    let delete = |id: i64, h: &HeaderMap| api::delete(State(state.clone()), h.clone(), Path(id));

    let other = add_user(&state, "mira", "host").await;
    let mira = headers(&state, other).await;
    assert_eq!(
        reply(delete(ids[1], &mira).await).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        reply(delete(ids[0], &h).await).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        reply(delete(ids[1], &h).await).await.0,
        StatusCode::NO_CONTENT
    );
    let list = listed(&state, &h).await;
    assert_eq!(list["playlists"].as_array().unwrap().len(), 1);
    assert_eq!(list["slots"], json!([]));
    assert!(named(&fake, "Dub").is_none());
    // The file stays in the library, in no playlist.
    assert_eq!(playlists_of(&fake, "a.mp3"), [0]);
    assert!(calls(&fake, "PUT /station/moafunk_playlist/files/batch")
        .iter()
        .all(|c| c["do"] == "playlist"));
    // The last one may go, although it is the standard.
    assert_eq!(
        reply(delete(ids[0], &h).await).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(fake.lock().unwrap().playlists.is_empty());
}

// ── Tracks ──────────────────────────────────────────────────────────────────

#[tokio::test]
async fn tracks_say_who_added_them_and_who_may_remove_them() {
    let (state, _fake, _temp) = setup().await;
    let (jens, ids) = with_playlists(&state, &["House"]).await;
    let house = ids[0].to_string();
    let mira_id = add_user(&state, "mira", "host").await;
    let mira = headers(&state, mira_id).await;
    let admin_id = add_user(&state, "boss", "admin").await;
    let admin = headers(&state, admin_id).await;
    assert_eq!(
        upload(&state, &jens, &house, "a.mp3").await.0,
        StatusCode::OK
    );
    assert_eq!(
        upload(&state, &mira, &house, "b.flac").await.0,
        StatusCode::OK
    );

    let seen = |list: Value| -> Vec<(String, bool)> {
        let rows = list.as_array().unwrap().iter();
        rows.map(|t| {
            (
                t["added_by"].as_str().unwrap().to_string(),
                t["can_remove"].as_bool().unwrap(),
            )
        })
        .collect()
    };
    let who = |a: bool, b: bool| vec![("jens".to_string(), a), ("mira".to_string(), b)];
    assert_eq!(
        seen(track_list(&state, &jens, &house).await),
        who(true, true)
    );
    assert_eq!(
        seen(track_list(&state, &mira, &house).await),
        who(false, true)
    );
    assert_eq!(
        seen(track_list(&state, &admin, &house).await),
        who(true, true)
    );

    let tracks = track_list(&state, &jens, &house).await;
    let first = tracks[0]["id"].as_i64().unwrap();
    let remove = |h: &HeaderMap, id: i64| {
        api::delete_track(
            State(state.clone()),
            h.clone(),
            Path((house.clone(), id)),
            force(false),
        )
    };
    assert_eq!(
        reply(remove(&mira, first).await).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        reply(remove(&jens, first).await).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        reply(remove(&jens, first).await).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        track_list(&state, &jens, &house)
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(listed(&state, &jens).await["playlists"][0]["tracks"], 1);
}

#[tokio::test]
async fn a_file_without_music_is_not_added() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House"]).await;
    let house = ids[0].to_string();
    let (status, error) = upload(&state, &h, &house, "broken.mp3").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        error["error"],
        "broken.mp3 has no music we can play. It was not added."
    );
    assert!(fake.lock().unwrap().media.is_empty());
    assert_eq!(
        upload(&state, &h, &house, "notes.txt").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        calls(&fake, "POST upload").len(),
        1,
        "a text file is not sent"
    );
}

#[tokio::test]
async fn turning_shuffle_off_brings_the_hosts_order_back() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House"]).await;
    let house = ids[0].to_string();
    for file in ["a.mp3", "b.mp3", "c.mp3"] {
        upload(&state, &h, &house, file).await;
    }
    let set =
        |change: Value| api::update(State(state.clone()), h.clone(), Path(ids[0]), body(change));
    set(json!({"shuffle": false})).await.unwrap();
    assert_eq!(named(&fake, "House").unwrap()["order"], "sequential");
    let list = track_list(&state, &h, &house).await;
    let id = |i: usize| list[i]["id"].as_i64().unwrap();
    let order = body(json!({"tracks": [id(2), id(0)]}));
    api::set_order(State(state.clone()), h.clone(), Path(house.clone()), order)
        .await
        .unwrap();
    set(json!({"shuffle": true})).await.unwrap();
    assert_eq!(named(&fake, "House").unwrap()["order"], "shuffle");
    set(json!({"shuffle": false})).await.unwrap();

    let order = calls(
        &fake,
        &format!(
            "PUT /station/moafunk_playlist/playlist/{}/order",
            az_id(&fake, "House")
        ),
    );
    let key = |i: usize| (id(i) + 100).to_string();
    let want = json!({ "order": {key(2): 1, key(0): 2, key(1): 3} });
    assert_eq!(order[1..], [want.clone(), want]);
    let titles: Vec<Value> = track_list(&state, &h, &house)
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].clone())
        .collect();
    assert_eq!(titles, ["c.mp3", "a.mp3", "b.mp3"]);
}

// ── Track library ───────────────────────────────────────────────────────────

fn sha256(data: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(data))
}

fn files_batches(fake: &Fake, what: &str) -> Vec<Value> {
    let all = calls(fake, "PUT /station/moafunk_playlist/files/batch");
    all.into_iter().filter(|c| c["do"] == what).collect()
}

#[tokio::test]
async fn the_same_file_is_stored_once_and_sits_in_every_target_that_has_it() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let (house, dub) = (ids[0].to_string(), ids[1].to_string());
    let (_, a) = upload(&state, &h, &house, "a.mp3").await;
    let (_, b) = upload(&state, &h, &house, "b.mp3").await;
    assert_eq!((&a["added"], &a["reused"]), (&json!(true), &json!(false)));
    let path = format!("moafunk/library/{}/a.mp3", sha256(b"a.mp3"));
    assert_eq!(fake.lock().unwrap().media[0].1["path"], path);

    // The same bytes under another name: not sent again.
    for (name, data) in [("copy.mp3", b"a.mp3"), ("b.mp3", b"b.mp3")] {
        let id = uuid::Uuid::new_v4();
        let (_, again) = upload_part(&state, &h, &dub, name, id, (1, 1), data.to_vec()).await;
        assert_eq!(again["reused"], true);
    }
    assert_eq!(calls(&fake, "POST upload").len(), 2);
    let titles = |list: Value| -> Vec<Value> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].clone())
            .collect()
    };
    assert_eq!(
        titles(track_list(&state, &h, &dub).await),
        [a["track_id"].clone(), b["track_id"].clone()]
    );

    // Dub is planned: both files go into House and Dub, in one call.
    let before = files_batches(&fake, "playlist").len();
    let slot =
        json!({"playlist_id": ids[1], "days": [3], "start": "18:00", "end": "22:00", "week": null});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);
    let sent = files_batches(&fake, "playlist")[before..].to_vec();
    let both = [az_id(&fake, "House"), az_id(&fake, "Dub")];
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["playlists"], json!(both));
    assert_eq!(sent[0]["files"].as_array().unwrap().len(), 2);
    assert_eq!(playlists_of(&fake, "a.mp3"), both);
    assert_eq!(listed(&state, &h).await["playlists"][1]["tracks"], 2);
}

#[tokio::test]
async fn parts_must_come_in_order_and_the_hash_covers_all_of_them() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House"]).await;
    let house = ids[0].to_string();
    let send =
        |id, at, data: &[u8]| upload_part(&state, &h, &house, "long.mp3", id, at, data.to_vec());
    let id = uuid::Uuid::new_v4();
    assert_eq!(send(id, (2, 2), b"two").await.0, StatusCode::CONFLICT);
    assert_eq!(send(id, (1, 2), b"one").await.1, json!({"added": false}));
    assert_eq!(
        send(uuid::Uuid::new_v4(), (2, 2), b"two").await.0,
        StatusCode::CONFLICT
    );
    let (status, done) = send(id, (2, 2), b"two").await;
    assert_eq!((status, &done["reused"]), (StatusCode::OK, &json!(false)));
    let dirs: Vec<Value> = calls(&fake, "POST upload")
        .iter()
        .map(|c| c["currentDirectory"].clone())
        .collect();
    let dir = format!("moafunk/library/{}", sha256(b"onetwo"));
    assert_eq!(dirs, [json!("moafunk/library"), json!(dir)]);

    // The same bytes in one part are the same file.
    let one = uuid::Uuid::new_v4();
    let (_, again) = send(one, (1, 1), b"onetwo").await;
    assert_eq!(
        (&again["reused"], &again["track_id"]),
        (&json!(true), &done["track_id"])
    );
}

#[tokio::test]
async fn removing_a_track_keeps_the_file_until_the_library_deletes_it() {
    let (state, fake, _temp) = setup().await;
    let (jens, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let (house, dub) = (ids[0].to_string(), ids[1].to_string());
    let (_, a) = upload(&state, &jens, &house, "a.mp3").await;
    let track = a["track_id"].as_i64().unwrap();
    upload(&state, &jens, &dub, "a.mp3").await;
    let remove = api::delete_track(
        State(state.clone()),
        jens.clone(),
        Path((house.clone(), track)),
        force(false),
    );
    assert_eq!(reply(remove.await).await.0, StatusCode::NO_CONTENT);
    assert_eq!(track_list(&state, &jens, &house).await, json!([]));
    assert_eq!(
        playlists_of(&fake, "a.mp3"),
        [0],
        "House was the only target"
    );

    let delete = |h: &HeaderMap, on: bool| {
        api::delete_library_track(State(state.clone()), h.clone(), Path(track), force(on))
    };
    let mira_id = add_user(&state, "mira", "host").await;
    let mira = headers(&state, mira_id).await;
    assert_eq!(
        reply(delete(&mira, true).await).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, warning) = reply(delete(&jens, false).await).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(warning["playlists"], json!(["Dub"]));
    assert!(files_batches(&fake, "delete").is_empty());

    let admin_id = add_user(&state, "boss", "admin").await;
    let admin = headers(&state, admin_id).await;
    assert_eq!(
        reply(delete(&admin, true).await).await.0,
        StatusCode::NO_CONTENT
    );
    let dir = format!("moafunk/library/{}", sha256(b"a.mp3"));
    assert_eq!(files_batches(&fake, "delete")[0]["dirs"], json!([dir]));
    assert_eq!(track_list(&state, &jens, &dub).await, json!([]));
    assert!(fake.lock().unwrap().media.is_empty());
    assert_eq!(
        reply(delete(&admin, true).await).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_track_in_no_playlist_is_deleted_after_30_days() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House"]).await;
    let house = ids[0].to_string();
    let (_, a) = upload(&state, &h, &house, "a.mp3").await;
    let (_, b) = upload(&state, &h, &house, "b.mp3").await;
    for track in [&a, &b] {
        let path = Path((house.clone(), track["track_id"].as_i64().unwrap()));
        api::delete_track(State(state.clone()), h.clone(), path, force(false))
            .await
            .unwrap();
    }
    poll(&state, 0).await;
    let count = || async {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM library_tracks")
            .fetch_one(&state.db)
            .await
            .unwrap();
        n
    };
    assert_eq!(count().await, 2, "not yet");
    sqlx::query(
        "UPDATE library_tracks SET unused_since = datetime('now', '-31 days') WHERE id = ?",
    )
    .bind(a["track_id"].as_i64())
    .execute(&state.db)
    .await
    .unwrap();
    // b is used again: its 30 days start anew next time.
    upload(&state, &h, &house, "b.mp3").await;
    poll(&state, 6).await;
    assert_eq!(count().await, 1);
    let dir = format!("moafunk/library/{}", sha256(b"a.mp3"));
    assert_eq!(files_batches(&fake, "delete")[0]["dirs"], json!([dir]));
    let since: Option<String> = sqlx::query_scalar("SELECT unused_since FROM library_tracks")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(since, None);
}

#[tokio::test]
async fn the_target_on_air_that_loses_a_track_drops_the_planned_tracks() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House"]).await;
    let house = ids[0].to_string();
    upload(&state, &h, &house, "a.mp3").await;
    let (_, b) = upload(&state, &h, &house, "b.mp3").await;
    let queued = || calls(&fake, "DELETE /station/moafunk_playlist/queue").len();
    let mut next = play("a", "House", Utc::now().timestamp() + 100, 200);
    next["links"] = json!({"self": "http://x/queue/3"});
    fake.lock().unwrap().queue = vec![next];
    let gone = Path((house.clone(), b["track_id"].as_i64().unwrap()));
    api::delete_track(State(state.clone()), h.clone(), gone, force(false))
        .await
        .unwrap();
    assert_eq!(queued(), 1);
    assert!(flushes(&fake).is_empty(), "the track that plays may end");
}

#[tokio::test]
async fn playlists_from_before_the_library_start_again_empty() {
    let (state, fake, _temp) = setup().await;
    sqlx::query("ALTER TABLE playlists ADD COLUMN track_order TEXT NOT NULL DEFAULT '[]'")
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO playlists (id, name) VALUES (41, 'Old')")
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO playlist_slots (playlist_id, days, start_time, end_time) VALUES (41, '1', '10:00', '12:00')")
        .execute(&state.db)
        .await
        .unwrap();
    playlists::migrate(&state.db).await.unwrap();
    playlists::migrate(&state.db).await.unwrap();
    assert!(playlists::all(&state).await.unwrap().is_empty());
    assert!(playlists::slots(&state).await.unwrap().is_empty());

    poll(&state, 0).await;
    assert_eq!(
        calls(&fake, "DELETE /station/moafunk_playlist/playlist/41").len(),
        1
    );
    assert_eq!(
        files_batches(&fake, "delete")[0]["dirs"],
        json!(["moafunk/41"])
    );
    poll(&state, 6).await;
    assert_eq!(files_batches(&fake, "delete").len(), 1, "once");
}

// ── Links and variants ──────────────────────────────────────────────────────

async fn link(state: &Arc<AppState>, h: &HeaderMap, to: i64, source: Value) -> (StatusCode, Value) {
    reply(api::add_link(State(state.clone()), h.clone(), Path(to), body(source)).await).await
}

async fn variant(
    state: &Arc<AppState>,
    h: &HeaderMap,
    of: i64,
    name: &str,
    tracks: &[i64],
) -> (StatusCode, Value) {
    let new = body(json!({ "name": name, "track_ids": tracks }));
    reply(api::add_variant(State(state.clone()), h.clone(), Path(of), new).await).await
}

/// Uploads files into a playlist; their track ids.
async fn uploads(state: &Arc<AppState>, h: &HeaderMap, playlist: i64, files: &[&str]) -> Vec<i64> {
    let mut ids = Vec::new();
    for file in files {
        let (_, added) = upload(state, h, &playlist.to_string(), file).await;
        ids.push(added["track_id"].as_i64().unwrap());
    }
    ids
}

/// (title, where from) of each track.
async fn sources(state: &Arc<AppState>, h: &HeaderMap, playlist: i64) -> Vec<(String, String)> {
    let list = track_list(state, h, &playlist.to_string()).await;
    let rows = list.as_array().unwrap().iter();
    rows.map(|t| {
        let from = t["source"]["from"].as_str().unwrap_or("own").to_string();
        (
            t["title"]
                .as_str()
                .unwrap()
                .trim_end_matches(".mp3")
                .to_string(),
            from,
        )
    })
    .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[tokio::test]
async fn all_tracks_are_own_then_linked_and_links_follow_their_source() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub", "Mix", "Jazz"]).await;
    let (house, dub, mix) = (ids[0], ids[1], ids[2]);
    let ha = uploads(&state, &h, house, &["a.mp3", "b.mp3"]).await;
    uploads(&state, &h, dub, &["c.mp3"]).await;
    uploads(&state, &h, mix, &["m.mp3"]).await;
    assert_eq!(
        link(&state, &h, mix, json!({"source_playlist_id": dub}))
            .await
            .0,
        StatusCode::CREATED
    );
    let (_, house_link) = link(&state, &h, mix, json!({"source_playlist_id": house})).await;
    assert_eq!(
        sources(&state, &h, mix).await,
        pairs(&[("m", "own"), ("c", "Dub"), ("a", "House"), ("b", "House")])
    );

    // Live: a new track of Dub shows up. A track in All tracks already is
    // skipped; an own copy of a linked one shows once, as own.
    uploads(&state, &h, dub, &["e.mp3"]).await;
    let jazz = uploads(&state, &h, ids[3], &["j.mp3"]).await;
    let add = |tracks: Value| {
        let add = body(json!({ "track_ids": tracks }));
        api::add_from_library(State(state.clone()), h.clone(), Path(mix), add)
    };
    assert_eq!(
        reply(add(json!([jazz[0], 999])).await).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, added) = reply(add(json!([ha[1], jazz[0], jazz[0]])).await).await;
    assert_eq!(
        added,
        json!({"added": [jazz[0]], "skipped": [ha[1], jazz[0]]})
    );
    assert_eq!(
        upload(&state, &h, &mix.to_string(), "a.mp3").await.1["reused"],
        true
    );
    assert_eq!(
        sources(&state, &h, mix).await,
        pairs(&[
            ("m", "own"),
            ("j", "own"),
            ("a", "own"),
            ("c", "Dub"),
            ("e", "Dub"),
            ("b", "House")
        ])
    );

    // The link blocks move; a linked track is removed only with its link.
    let order = body(json!({"links": [house_link["id"]]}));
    api::order_links(State(state.clone()), h.clone(), Path(mix), order)
        .await
        .unwrap();
    assert_eq!(
        sources(&state, &h, mix).await[3],
        ("b".into(), "House".into())
    );
    let gone = Path((mix.to_string(), ha[1]));
    let (status, error) =
        reply(api::delete_track(State(state.clone()), h.clone(), gone, force(true)).await).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"], "Comes from House. Remove the link.");

    // Planned, Mix plays all of them, in one AzuraCast playlist.
    let slot =
        json!({"playlist_id": mix, "days": [3], "start": "18:00", "end": "22:00", "week": null});
    plan(&state, &h, slot).await;
    let mix_az = az_id(&fake, "Mix");
    let mut has: Vec<i64> = {
        let f = fake.lock().unwrap();
        let of = f.media.iter().filter(|(p, _)| *p == mix_az);
        of.map(|(_, m)| m["id"].as_i64().unwrap()).collect()
    };
    has.sort_unstable();
    assert_eq!(has.len(), 6);
    assert_eq!(listed(&state, &h).await["playlists"][2]["tracks"], 6);
}

#[tokio::test]
async fn links_never_loop_or_repeat() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub", "Mix"]).await;
    let (house, dub, mix) = (ids[0], ids[1], ids[2]);
    let (_, night) = variant(&state, &h, dub, "Night", &[]).await;
    let night = night["id"].as_i64().unwrap();
    assert_eq!(
        link(&state, &h, mix, json!({"source_playlist_id": dub}))
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(
        link(&state, &h, dub, json!({"source_playlist_id": house}))
            .await
            .0,
        StatusCode::CREATED
    );
    for (to, source, want, error) in [
        (
            house,
            json!({"source_playlist_id": mix}),
            StatusCode::CONFLICT,
            "Mix already includes this playlist",
        ),
        (
            dub,
            json!({"source_playlist_id": dub}),
            StatusCode::CONFLICT,
            "A playlist cannot include itself",
        ),
        (
            dub,
            json!({"source_playlist_id": dub, "source_variant_id": night}),
            StatusCode::CONFLICT,
            "A playlist cannot include itself",
        ),
        (
            mix,
            json!({"source_playlist_id": dub}),
            StatusCode::CONFLICT,
            "This playlist includes it already",
        ),
        (
            mix,
            json!({"source_playlist_id": house, "source_variant_id": night}),
            StatusCode::NOT_FOUND,
            "This variant does not exist",
        ),
    ] {
        let (status, reply) = link(&state, &h, to, source).await;
        assert_eq!((status, reply["error"].as_str().unwrap()), (want, error));
    }
    // The whole playlist and one of its variants are two links.
    let night_link = json!({"source_playlist_id": dub, "source_variant_id": night});
    assert_eq!(
        link(&state, &h, mix, night_link).await.0,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn variants_hold_only_all_tracks_and_lose_what_leaves_them() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["Dub", "Mix"]).await;
    let (dub, mix) = (ids[0], ids[1]);
    let d = uploads(&state, &h, dub, &["a.mp3", "b.mp3"]).await;
    let m = uploads(&state, &h, mix, &["m.mp3"]).await;
    let outside = uploads(&state, &h, dub, &["x.mp3"]).await[0];
    link(&state, &h, mix, json!({"source_playlist_id": dub})).await;
    let (status, error) = variant(&state, &h, mix, "Night", &[m[0], 12345]).await;
    assert_eq!(
        (status, &error["error"]),
        (
            StatusCode::BAD_REQUEST,
            &json!("Not in this playlist: 12345")
        )
    );
    let (status, night) = variant(&state, &h, mix, "Night", &[d[1], m[0], d[0]]).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        variant(&state, &h, mix, " night ", &[]).await.0,
        StatusCode::CONFLICT
    );
    let night = night["id"].as_i64().unwrap();
    let variants_of = |list: Value| -> Vec<(String, Value)> {
        let rows = list.as_array().unwrap().iter();
        rows.map(|t| {
            (
                t["title"].as_str().unwrap().to_string(),
                t["variants"].clone(),
            )
        })
        .collect()
    };
    let list = variants_of(track_list(&state, &h, &mix.to_string()).await);
    assert_eq!(list[0], ("m.mp3".to_string(), json!([night])));
    assert_eq!(list[3], ("x.mp3".to_string(), json!([])));
    let mix_item = listed(&state, &h).await["playlists"][1].clone();
    assert_eq!(mix_item["variants"][0]["name"], "Night");
    assert_eq!(mix_item["variants"][0]["tracks"], 3);
    assert_eq!(mix_item["links"][0]["name"], "Dub");

    // Dub removes a: Mix loses it, after a warning, and so does Night.
    let remove = |force_it: bool| {
        let gone = Path((dub.to_string(), d[0]));
        api::delete_track(State(state.clone()), h.clone(), gone, force(force_it))
    };
    let (status, warning) = reply(remove(false).await).await;
    assert_eq!(
        (status, &warning["playlists"]),
        (StatusCode::CONFLICT, &json!(["Mix"]))
    );
    assert_eq!(reply(remove(true).await).await.0, StatusCode::NO_CONTENT);
    let set = body(json!({"track_ids": [outside]}));
    api::variant_tracks(State(state.clone()), h.clone(), Path(night), set)
        .await
        .unwrap();
    assert_eq!(
        listed(&state, &h).await["playlists"][1]["variants"][0]["tracks"],
        1
    );

    // The link goes: x leaves Night.
    let other = add_user(&state, "mira", "host").await;
    let mira = headers(&state, other).await;
    let link_id = listed(&state, &h).await["playlists"][1]["links"][0]["id"]
        .as_i64()
        .unwrap();
    let unlink =
        |h: &HeaderMap| api::delete_link(State(state.clone()), h.clone(), Path((mix, link_id)));
    assert_eq!(reply(unlink(&mira).await).await.0, StatusCode::FORBIDDEN);
    assert_eq!(reply(unlink(&h).await).await.0, StatusCode::NO_CONTENT);
    assert_eq!(
        listed(&state, &h).await["playlists"][1]["variants"][0]["tracks"],
        0
    );
}

const OLD: &str = "2020-01-01 00:00:00";

/// Puts every playlist's Last updated back to `OLD`.
async fn age(state: &Arc<AppState>) {
    sqlx::query("UPDATE playlists SET updated_at = ?")
        .bind(OLD)
        .execute(&state.db)
        .await
        .unwrap();
}

/// Per playlist: did Last updated move since `age`?
async fn moved(state: &Arc<AppState>, h: &HeaderMap) -> Vec<bool> {
    let list = listed(state, h).await;
    let all = list["playlists"].as_array().unwrap().iter();
    all.map(|p| p["updated_at"] != OLD).collect()
}

#[tokio::test]
async fn last_updated_moves_with_tracks_variants_links_and_settings_not_with_times() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["Dub", "Mix"]).await;
    let (dub, mix) = (ids[0], ids[1]);
    let new = listed(&state, &h).await["playlists"][0]["updated_at"].clone();
    assert!(new.as_str().is_some_and(|at| at.len() == 19), "{new}");

    age(&state).await;
    assert_eq!(
        change(&state, &h, dub, json!({"shuffle": false})).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(moved(&state, &h).await, [true, false], "a setting");
    age(&state).await;
    assert_eq!(
        change(&state, &h, dub, json!({"shuffle": false})).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        moved(&state, &h).await,
        [false, false],
        "the same setting again"
    );

    age(&state).await;
    let d = uploads(&state, &h, dub, &["a.mp3", "b.mp3"]).await;
    assert_eq!(moved(&state, &h).await, [true, false], "tracks added");
    age(&state).await;
    let order = body(json!({"tracks": [d[1], d[0]]}));
    api::set_order(
        State(state.clone()),
        h.clone(),
        Path(dub.to_string()),
        order,
    )
    .await
    .unwrap();
    assert_eq!(moved(&state, &h).await, [true, false], "the order");

    age(&state).await;
    assert_eq!(
        variant(&state, &h, dub, "Night", &[d[0]]).await.0,
        StatusCode::CREATED
    );
    assert_eq!(moved(&state, &h).await, [true, false], "a variant");
    age(&state).await;
    assert_eq!(
        link(&state, &h, mix, json!({"source_playlist_id": dub}))
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(moved(&state, &h).await, [false, true], "a link");

    age(&state).await;
    let slot =
        json!({"playlist_id": mix, "days": [5], "start": "18:00", "end": "22:00", "week": null});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);
    assert_eq!(moved(&state, &h).await, [false, false], "a planned time");

    age(&state).await;
    let gone = Path((dub.to_string(), d[1]));
    let removed = api::delete_track(State(state.clone()), h.clone(), gone, force(true)).await;
    assert_eq!(reply(removed).await.0, StatusCode::NO_CONTENT);
    assert_eq!(moved(&state, &h).await, [true, false], "a track removed");
}

#[tokio::test]
async fn last_updated_of_older_playlists_starts_at_their_newest_addition() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["Dub", "Mix"]).await;
    uploads(&state, &h, ids[0], &["a.mp3"]).await;
    let triggers: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'playlist_touch_%'",
    )
    .fetch_all(&state.db)
    .await
    .unwrap();
    assert_eq!(triggers.len(), 14);
    // The database before Last updated.
    let drops = triggers.iter().map(|t| format!("DROP TRIGGER {t}"));
    for step in drops.chain([
        "ALTER TABLE playlists DROP COLUMN updated_at".to_string(),
        // Back in the same order: cached statements know the old columns.
        "ALTER TABLE playlists DROP COLUMN jingle_new".to_string(),
        "UPDATE playlists SET created_at = '2026-01-01 10:00:00'".to_string(),
        "UPDATE playlist_tracks SET added_at = '2026-03-04 05:06:07'".to_string(),
    ]) {
        sqlx::query(&step).execute(&state.db).await.unwrap();
    }
    playlists::migrate(&state.db).await.unwrap();
    playlists::migrate(&state.db).await.unwrap();
    let list = listed(&state, &h).await;
    assert_eq!(list["playlists"][0]["updated_at"], "2026-03-04 05:06:07");
    assert_eq!(list["playlists"][1]["updated_at"], "2026-01-01 10:00:00");
}

#[tokio::test]
async fn a_linked_variant_follows_live_and_what_is_used_stays() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub", "Mix"]).await;
    let (dub, mix) = (ids[1], ids[2]);
    let d = uploads(&state, &h, dub, &["a.mp3", "b.mp3"]).await;
    let (_, night) = variant(&state, &h, dub, "Night", &[d[0]]).await;
    let night = night["id"].as_i64().unwrap();
    link(
        &state,
        &h,
        mix,
        json!({"source_playlist_id": dub, "source_variant_id": night}),
    )
    .await;
    assert_eq!(
        sources(&state, &h, mix).await,
        pairs(&[("a", "Dub · Night")])
    );
    let set = body(json!({"track_ids": [d[1], d[0]]}));
    api::variant_tracks(State(state.clone()), h.clone(), Path(night), set)
        .await
        .unwrap();
    assert_eq!(
        sources(&state, &h, mix).await,
        pairs(&[("a", "Dub · Night"), ("b", "Dub · Night")]),
        "in the order of Dub"
    );

    let other = add_user(&state, "mira", "host").await;
    let mira = headers(&state, other).await;
    let rename = |h: &HeaderMap, name: &str| {
        let new = body(json!({ "name": name }));
        api::rename_variant(State(state.clone()), h.clone(), Path(night), new)
    };
    assert_eq!(
        reply(rename(&mira, "Late").await).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        reply(rename(&h, "Late").await).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(sources(&state, &h, mix).await[0].1, "Dub · Late");

    let delete_variant = || api::delete_variant(State(state.clone()), h.clone(), Path(night));
    let (status, used) = reply(delete_variant().await).await;
    assert_eq!(
        (status, &used["used_by"]),
        (StatusCode::CONFLICT, &json!(["Mix"]))
    );
    assert_eq!(used["uses"], json!([{"kind": "link", "name": "Mix"}]));
    let (status, used) = reply(api::delete(State(state.clone()), h.clone(), Path(dub)).await).await;
    assert_eq!(
        (status, &used["used_by"]),
        (StatusCode::CONFLICT, &json!(["Mix"]))
    );
    assert_eq!(used["uses"], json!([{"kind": "link", "name": "Mix"}]));
    let link_id = listed(&state, &h).await["playlists"][2]["links"][0]["id"]
        .as_i64()
        .unwrap();
    api::delete_link(State(state.clone()), h.clone(), Path((mix, link_id)))
        .await
        .unwrap();
    assert_eq!(
        reply(delete_variant().await).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        reply(api::delete(State(state.clone()), h.clone(), Path(dub)).await)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn the_library_search_finds_words_and_tracks_in_no_playlist() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House"]).await;
    let t = uploads(
        &state,
        &h,
        ids[0],
        &["Night Bus.mp3", "Slow Tide.mp3", "Night Owl.mp3"],
    )
    .await;
    let gone = Path((ids[0].to_string(), t[1]));
    api::delete_track(State(state.clone()), h.clone(), gone, force(false))
        .await
        .unwrap();
    let search = |q: Value| {
        let (state, h) = (state.clone(), h.clone());
        async move {
            let q = Query(serde_json::from_value(q).unwrap());
            reply(api::library(State(state), h, q).await).await.1
        }
    };
    let found = search(json!({"q": "night  BUS"})).await;
    assert_eq!(found["total"], 1);
    assert_eq!(found["tracks"][0]["playlists"], json!(["House"]));
    assert_eq!(found["tracks"][0]["can_delete"], true);
    let unused = search(json!({"in_no_playlist": true})).await;
    assert_eq!(unused["tracks"][0]["title"], "Slow Tide.mp3");
    assert_eq!(unused["total"], 1);
    let all = search(json!({"page": 9})).await;
    assert_eq!(
        (&all["total"], &all["page"], &all["pages"]),
        (&json!(3), &json!(1), &json!(1))
    );
    assert_eq!(all["tracks"][0]["id"], t[2], "newest first");
}

// ── Jingles ─────────────────────────────────────────────────────────────────

/// The jingle playlist that is on air, and the titles in it.
fn on_air(fake: &Fake) -> (Value, Vec<String>) {
    let f = fake.lock().unwrap();
    let named = |p: &&Value| p["name"] == playlists::JINGLES_ON_AIR;
    let playlist = f.playlists.iter().find(named).unwrap().clone();
    let id = playlist["id"].as_i64().unwrap();
    let mine = f.media.iter().filter(|(p, _)| *p == id);
    let mut titles: Vec<String> = mine
        .map(|(_, m)| m["title"].as_str().unwrap().to_string())
        .collect();
    titles.sort();
    (playlist, titles)
}

const ALL_WEEK: [u32; 7] = [1, 2, 3, 4, 5, 6, 7];

#[tokio::test]
async fn each_playlist_has_its_own_jingles_and_minutes() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    for file in ["id1.mp3", "id2.mp3"] {
        upload(&state, &h, "jingles", file).await;
    }
    let (jingles, titles) = on_air(&fake);
    assert_eq!(jingles["type"], "once_per_x_minutes");
    assert_eq!(jingles["play_per_minutes"], 20);
    assert_eq!(
        (&jingles["is_jingle"], &jingles["is_enabled"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(titles, ["id1.mp3", "id2.mp3"], "all, also the later one");
    let library = playlists::jingles(&state).await.unwrap().id.unwrap();
    assert_eq!(remote(&fake, library)["is_enabled"], false);

    // Dub: only one of them, every 45 minutes. House is on, so nothing is sent.
    let list = track_list(&state, &h, "jingles").await;
    let (id1, id2) = (list[0]["id"].clone(), list[1]["id"].as_i64().unwrap());
    let set = json!({"jingle_set": {"jingle_minutes": 45, "jingle_picks": [id2]}});
    assert_eq!(
        change(&state, &h, ids[1], set).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(on_air(&fake).0["play_per_minutes"], 20);
    let seen = listed(&state, &h).await["playlists"].clone();
    assert_eq!(
        (&seen[0]["jingle_picks"], &seen[1]["jingle_picks"]),
        (&Value::Null, &json!([id2]))
    );

    // Dub plays all week now.
    let slot = json!({"playlist_id": ids[1], "days": ALL_WEEK, "start": "00:00", "end": "00:00", "week": null});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);
    let (jingles, titles) = on_air(&fake);
    assert_eq!(jingles["play_per_minutes"], 45);
    assert_eq!(titles, ["id2.mp3"]);
    assert_eq!(listed(&state, &h).await["jingles"]["tracks"], 2);

    let off = json!({"jingles": false});
    assert_eq!(
        change(&state, &h, ids[1], off).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(on_air(&fake).0["is_enabled"], false);
    let on = json!({"jingles": true});
    change(&state, &h, ids[1], on).await;
    assert_eq!(on_air(&fake).0["is_enabled"], true);

    // Its only jingle is deleted: no jingles, not all the others.
    let gone = Path(("jingles".to_string(), id2));
    api::delete_track(State(state.clone()), h.clone(), gone, force(false))
        .await
        .unwrap();
    let dub = listed(&state, &h).await["playlists"][1].clone();
    assert_eq!(
        (&dub["jingles"], &dub["jingle_picks"]),
        (&json!(false), &json!([]))
    );
    assert_eq!(on_air(&fake).0["is_enabled"], false);
    assert_eq!(track_list(&state, &h, "jingles").await[0]["id"], id1);

    for bad in [
        json!({"jingle_minutes": 4, "jingle_picks": null}),
        json!({"jingle_minutes": 121, "jingle_picks": null}),
    ] {
        let bad = json!({ "jingle_set": bad });
        assert_eq!(
            change(&state, &h, ids[0], bad).await,
            StatusCode::BAD_REQUEST
        );
    }
}

#[tokio::test]
async fn shuffle_of_a_playlist_counts_for_its_jingles_too() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House"]).await;
    for file in ["id1.mp3", "id2.mp3"] {
        upload(&state, &h, "jingles", file).await;
    }
    assert_eq!(on_air(&fake).0["order"], "shuffle");
    let id = |list: &Value, i: usize| list[i]["id"].as_i64().unwrap();
    let list = track_list(&state, &h, "jingles").await;
    let order = body(json!({"tracks": [id(&list, 1), id(&list, 0)]}));
    api::set_order(
        State(state.clone()),
        h.clone(),
        Path("jingles".into()),
        order,
    )
    .await
    .unwrap();
    assert_eq!(
        id(&track_list(&state, &h, "jingles").await, 0),
        id(&list, 1)
    );

    change(&state, &h, ids[0], json!({"shuffle": false})).await;
    let (jingles, _) = on_air(&fake);
    assert_eq!(jingles["order"], "sequential");
    let path = format!("/playlist/{}/order", jingles["id"]);
    let sent = calls(&fake, &format!("PUT /station/moafunk_playlist{path}"));
    let key = |i: usize| (id(&list, i) + 100).to_string();
    assert_eq!(sent, [json!({ "order": {key(1): 1, key(0): 2} })]);
}

#[tokio::test]
async fn jingles_are_ticked_one_by_one_and_new_ones_by_themselves() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub", "Jazz"]).await;
    let added = |reply: (StatusCode, Value)| reply.1["track_id"].as_i64().unwrap();
    let id1 = added(upload(&state, &h, "jingles", "id1.mp3").await);
    let set = |picks: Value, new: bool| json!({"jingle_set": {"jingle_minutes": 20, "jingle_picks": picks, "jingle_new": new}});
    for (playlist, new) in [(ids[1], true), (ids[2], false)] {
        let status = change(&state, &h, playlist, set(json!([id1]), new)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let id2 = added(upload(&state, &h, "jingles", "id2.mp3").await);
    let list = listed(&state, &h).await["playlists"].clone();
    let ticks = |i: usize| {
        (
            list[i]["jingle_picks"].clone(),
            list[i]["jingle_new"].clone(),
        )
    };
    assert_eq!(ticks(0), (Value::Null, json!(true)), "House: all jingles");
    assert_eq!(
        ticks(1),
        (json!([id1, id2]), json!(true)),
        "Dub ticks new ones"
    );
    assert_eq!(
        ticks(2),
        (json!([id1]), json!(false)),
        "Jazz keeps its ticks"
    );

    // Nothing ticked: House, which is on, plays no jingles, with Jingles still on.
    let status = change(&state, &h, ids[0], set(json!([]), false)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let house = listed(&state, &h).await["playlists"][0].clone();
    assert_eq!(
        (&house["jingles"], &house["jingle_picks"]),
        (&json!(true), &json!([]))
    );
    assert_eq!(on_air(&fake).0["is_enabled"], false);
}

#[tokio::test]
async fn every_variant_has_its_own_shuffle() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let dub = ids[1];
    let t = uploads(&state, &h, dub, &["a.mp3", "b.mp3", "c.mp3"]).await;
    change(&state, &h, dub, json!({"shuffle": false})).await;
    let id = |reply: (StatusCode, Value)| reply.1["id"].as_i64().unwrap();
    let night = id(variant(&state, &h, dub, "Night", &[t[0], t[1]]).await);
    let day = id(variant(&state, &h, dub, "Day", &[t[2]]).await);
    let shown = listed(&state, &h).await["playlists"][1]["variants"].clone();
    assert_eq!(
        (&shown[0]["shuffle"], &shown[1]["shuffle"]),
        (&json!(false), &json!(false)),
        "a new variant starts with the Shuffle of All tracks"
    );
    let on = body(json!({"shuffle": true}));
    let set = api::rename_variant(State(state.clone()), h.clone(), Path(night), on).await;
    assert_eq!(reply(set).await.0, StatusCode::NO_CONTENT);
    for (day_of_week, target, set) in [
        (1, "variants", vec![night]),
        (2, "variants", vec![day]),
        (3, "variants", vec![night, day]),
        (4, "all", vec![]),
    ] {
        let entry = json!({"playlist_id": dub, "days": [day_of_week], "start": "18:00",
                           "end": "20:00", "week": null, "target": target, "variant_ids": set});
        assert_eq!(plan(&state, &h, entry).await.0, StatusCode::OK);
    }
    let order = |name: String| named(&fake, &name).unwrap()["order"].clone();
    assert_eq!(order(format!("Dub · v{night}")), "shuffle");
    assert_eq!(order(format!("Dub · v{day}")), "sequential");
    let both = format!("Dub · v{},{}", night.min(day), night.max(day));
    assert_eq!(order(both), "shuffle", "one of them shuffles");
    assert_eq!(order("Dub".to_string()), "sequential", "All tracks");
    let names = listed(&state, &h).await["playlists"][1]["variants"].clone();
    assert_eq!(names[1]["name"], "Night", "Shuffle alone keeps the name");
}

#[tokio::test]
async fn old_playlists_keep_how_their_jingles_and_variants_played() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    variant(&state, &h, ids[1], "Night", &[]).await;
    for step in [
        "UPDATE playlists SET shuffle = 0, jingle_picks = '[5]' WHERE name = 'Dub'",
        "DROP TRIGGER playlist_touch_jingle_new",
        "DROP TRIGGER playlist_touch_variants_shuffle",
        "ALTER TABLE playlists DROP COLUMN jingle_new",
        "ALTER TABLE playlist_variants DROP COLUMN shuffle",
    ] {
        sqlx::query(step).execute(&state.db).await.unwrap();
    }
    playlists::migrate(&state.db).await.unwrap();
    playlists::migrate(&state.db).await.unwrap();
    let list = listed(&state, &h).await["playlists"].clone();
    assert_eq!(
        (&list[0]["jingle_new"], &list[1]["jingle_new"]),
        (&json!(true), &json!(false)),
        "all jingles: new ones in; only some: not"
    );
    assert_eq!(list[1]["variants"][0]["shuffle"], false, "as its playlist");
}

// ── Settings, play counts, listening ────────────────────────────────────────

#[tokio::test]
async fn only_admins_see_and_change_the_settings() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House"]).await;
    let (status, _) = reply(api::settings(State(state.clone()), h.clone()).await).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let new = json!({"standard": null, "shuffle": true, "jingles": true, "jingle_minutes": 20,
                     "fade": 2, "same_loudness": true, "artist_minutes": 60});
    let refused = api::update_settings(State(state.clone()), h.clone(), body(new.clone())).await;
    assert_eq!(reply(refused).await.0, StatusCode::FORBIDDEN);

    let admin = add_user(&state, "boss", "admin").await;
    let admin = headers(&state, admin).await;
    for (key, value) in [("jingle_minutes", 4), ("fade", 11), ("artist_minutes", 241)] {
        let mut bad = new.clone();
        bad[key] = json!(value);
        let refused = api::update_settings(State(state.clone()), admin.clone(), body(bad)).await;
        assert_eq!(reply(refused).await.0, StatusCode::BAD_REQUEST, "{key}");
    }

    // They are how a new playlist starts; the old ones stay as they are.
    let change = json!({"shuffle": false, "jingles": false, "jingle_minutes": 30});
    save_settings(&state, change).await;
    let name = body(json!({"name": "Dub"}));
    api::create(State(state.clone()), h.clone(), name)
        .await
        .unwrap();
    let list = listed(&state, &h).await["playlists"].clone();
    let start = |i: usize| {
        (
            list[i]["shuffle"] == true,
            list[i]["jingles"] == true,
            list[i]["jingle_minutes"].as_i64().unwrap(),
        )
    };
    assert_eq!((start(0), start(1)), ((true, true, 20), (false, false, 30)));
    assert_eq!(list[0]["id"], ids[0]);
    assert_eq!(list[0]["standard"], true, "the first one keeps it");
    assert!(!calls(&fake, "PUT /station/moafunk_playlist/profile/edit").is_empty());
}

#[tokio::test]
async fn only_fade_and_loudness_restart_the_player() {
    let (state, fake, _temp) = setup().await;
    with_playlists(&state, &["House"]).await;
    let restarts = || calls(&fake, "POST /station/moafunk_playlist/backend/restart").len();
    let sound = || fake.lock().unwrap().sound.clone();
    // The first sync brings AzuraCast to our settings.
    assert_eq!(
        sound(),
        json!({"crossfade_type": "normal", "crossfade": 2, "enable_replaygain_metadata": true,
               "duplicate_prevention_artist_time_range": 60})
    );
    let before = restarts();
    save_settings(&state, json!({"artist_minutes": 90})).await;
    assert_eq!(sound()["duplicate_prevention_artist_time_range"], 90);
    assert_eq!(restarts(), before);
    save_settings(&state, json!({"fade": 0})).await;
    assert_eq!(sound()["crossfade_type"], "none");
    assert_eq!(restarts(), before + 1);
    poll(&state, 1).await;
    assert_eq!(restarts(), before + 1, "once");
}

#[tokio::test]
async fn plays_are_counted_per_track_from_the_first_poll_on() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let house = ids[0].to_string();
    upload(&state, &h, &house, "a.mp3").await;
    upload(&state, &h, "jingles", "id.mp3").await;
    let song = |list: &Value| list[0]["song_id"].clone();
    let track = song(&track_list(&state, &h, &house).await);
    let jingle = song(&track_list(&state, &h, "jingles").await);
    let now = Utc::now().timestamp();
    let started = |id: i64, playlist: &str, song: &Value| {
        let mut row = play("x", playlist, now - 100 + id, 5);
        row["sh_id"] = json!(id);
        row["song"]["id"] = song.clone();
        fake.lock().unwrap().history.push(row);
    };
    started(1, "House", &track);
    poll(&state, 0).await;
    let plays = || async {
        (
            track_list(&state, &h, &house).await[0]["plays"].clone(),
            track_list(&state, &h, "jingles").await[0]["plays"].clone(),
        )
    };
    assert_eq!(plays().await, (json!(0), json!(0)), "from now on only");

    started(2, "House", &track);
    started(3, playlists::JINGLES_ON_AIR, &jingle);
    started(4, "Dub", &track);
    started(5, "House", &track);
    poll(&state, 6).await;
    poll(&state, 12).await;
    assert_eq!(
        plays().await,
        (json!(3), json!(1)),
        "each start once, in any playlist"
    );
}

#[tokio::test]
async fn a_jingle_counts_for_the_playlist_that_played_before_it() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let house = ids[0].to_string();
    upload(&state, &h, &house, "a.mp3").await;
    upload(&state, &h, "jingles", "id.mp3").await;
    // Only a planned playlist has its own playlist in AzuraCast.
    let slot =
        json!({"playlist_id": ids[1], "days": [1], "start": "18:00", "end": "20:00", "week": null});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);
    let song = |list: &Value| list[0]["song_id"].clone();
    let track = song(&track_list(&state, &h, &house).await);
    let jingle = song(&track_list(&state, &h, "jingles").await);
    let now = Utc::now().timestamp();
    let started = |id: i64, playlist: &str, song: &Value| {
        let mut row = play("x", playlist, now - 100 + id, 5);
        row["sh_id"] = json!(id);
        row["song"]["id"] = song.clone();
        fake.lock().unwrap().history.push(row);
    };
    started(1, "House", &track);
    poll(&state, 0).await;
    // The first jingle follows the House track counted before.
    started(2, playlists::JINGLES_ON_AIR, &jingle);
    started(3, "Dub", &track);
    started(4, playlists::JINGLES_ON_AIR, &jingle);
    started(5, playlists::JINGLES_ON_AIR, &jingle);
    poll(&state, 6).await;
    poll(&state, 12).await;
    let list = track_list(&state, &h, "jingles").await;
    let (house, dub) = (ids[0].to_string(), ids[1].to_string());
    assert_eq!(list[0]["plays_in"], json!({ house: 1, dub: 2 }));
    assert_eq!(list[0]["plays"], 3);
}

#[tokio::test]
async fn hosts_listen_to_a_track_and_can_jump_in_it() {
    let (state, _fake, _temp) = setup().await;
    let (mut h, _) = with_playlists(&state, &[]).await;
    let listen = |h: &HeaderMap, id: i64| api::audio(State(state.clone()), h.clone(), Path(id));
    h.insert("range", "bytes=0-3".parse().unwrap());
    let file = listen(&h, 7).await.into_response();
    assert_eq!(file.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(file.headers()["content-type"], "audio/mpeg");
    assert_eq!(file.headers()["content-range"], "bytes 0-3/9");
    assert_eq!(
        to_bytes(file.into_body(), 99).await.unwrap(),
        "bytes=0-3",
        "the range goes to AzuraCast"
    );
    assert_eq!(reply(listen(&h, 8).await).await.0, StatusCode::NOT_FOUND);
    let nobody = listen(&HeaderMap::new(), 7).await;
    assert_eq!(reply(nobody).await.0, StatusCode::UNAUTHORIZED);
}

// ── Now playing and the poller ──────────────────────────────────────────────

fn play(title: &str, playlist: &str, played_at: i64, duration: i64) -> Value {
    json!({
        "played_at": played_at, "duration": duration, "playlist": playlist,
        "song": {"id": format!("id {title}"), "title": title, "artist": "Artist"},
    })
}

async fn poll(state: &Arc<AppState>, round: u64) {
    playlists::poll(state, round, &mut None).await;
}

#[tokio::test]
async fn now_playing_bridges_the_gap_until_azuracast_reports_the_next_track() {
    let (state, fake, _temp) = setup().await;
    with_playlists(&state, &["Dub"]).await;
    let start = Utc::now().timestamp() - 90;
    let mut jingle = play("ID 1", playlists::JINGLES_ON_AIR, start + 103, 10);
    jingle["links"] = json!({"self": "http://x/queue/7"});
    {
        let mut f = fake.lock().unwrap();
        f.now = json!({
            "is_online": true,
            "now_playing": play("Night Bus", "Dub", start, 100),
            "playing_next": play("Slow Tide", "Dub", start + 110, 200),
        });
        f.queue = vec![jingle];
    }
    poll(&state, 1).await;
    let seen = |after: i64| {
        let now = chrono::DateTime::from_timestamp(start + after, 0).unwrap();
        let s = state.playlists.on_stream(now).unwrap();
        (s.track.title, s.elapsed, s.jingle, s.next.map(|n| n.title))
    };
    let next = Some("Slow Tide".to_string());
    assert_eq!(seen(90), ("Night Bus".into(), 90, None, next.clone()));
    assert_eq!(
        seen(105),
        ("Night Bus".into(), 100, Some("ID 1".into()), next.clone())
    );
    assert_eq!(seen(115), ("Slow Tide".into(), 5, None, None));
    assert_eq!(seen(330), ("Slow Tide".into(), 200, None, None));
    // No new report for so long: AzuraCast plays its filler, nothing is on.
    let at = |after: i64| chrono::DateTime::from_timestamp(start + after, 0).unwrap();
    assert!(state.playlists.on_stream(at(345)).is_none());

    state
        .playlists
        .mark_skipped(chrono::DateTime::from_timestamp(start + 20, 0).unwrap());
    assert_eq!(seen(25).0, "Slow Tide");

    // Nothing comes next, as in the empty hours when off air.
    fake.lock().unwrap().now = json!({
        "is_online": true,
        "now_playing": play("Haus 2", "Dub", start + 200, 100),
        "playing_next": null,
    });
    poll(&state, 2).await;
    assert_eq!(seen(325), ("Haus 2".into(), 100, None, None));
    assert!(state.playlists.on_stream(at(335)).is_none());

    // AzuraCast still reports the next track of before, which played already.
    fake.lock().unwrap().now["playing_next"] = play("Haus 1", "Dub", start + 150, 300);
    poll(&state, 3).await;
    assert_eq!(seen(250), ("Haus 2".into(), 50, None, None));
    assert!(state.playlists.on_stream(at(335)).is_none());
}

#[tokio::test]
async fn everybody_sees_the_track_but_not_during_a_show() {
    let (state, fake, _temp) = setup().await;
    let now = Utc::now().timestamp();
    fake.lock().unwrap().now = json!({
        "is_online": true, "now_playing": play("Night Bus", "Dub", now, 300), "playing_next": null,
    });
    sqlx::query("INSERT INTO shows (title, date, start_time, show_type) VALUES ('Work Life Balance', '2099-01-04', '10:00', 'external')")
        .execute(&state.db).await.unwrap();
    poll(&state, 1).await;
    let (_, status) = reply(Ok(stream_status_handler(State(state.clone())).await)).await;
    assert_eq!(status["active"], false);
    assert_eq!(status["playlist"]["state"], "ok");
    assert_eq!(status["playlist"]["title"], "Night Bus");
    assert_eq!(
        status["next_show"],
        json!({"name": "Work Life Balance", "date": "2099-01-04", "start_time": "10:00"})
    );
    let (playlist, next) = playlists::public(&state, true);
    assert!(playlist.is_none() && next.is_none());
}

#[tokio::test]
async fn two_failed_polls_mean_down_and_changes_are_refused() {
    let (state, fake, _temp) = setup().await;
    let (h, _) = with_playlists(&state, &["House"]).await;
    poll(&state, 0).await;
    fake.lock().unwrap().down = true;
    poll(&state, 1).await;
    assert_eq!(listed(&state, &h).await["state"], "ok");
    poll(&state, 2).await;
    let list = listed(&state, &h).await;
    assert_eq!(
        (&list["state"], &list["now"]),
        (&json!("down"), &Value::Null)
    );
    assert_eq!(list["playlists"][0]["name"], "House", "still readable");
    let new = body(json!({"name": "Dub"}));
    let refused = api::create(State(state.clone()), h.clone(), new).await;
    assert_eq!(reply(refused).await.0, StatusCode::SERVICE_UNAVAILABLE);
    let (_, status) = reply(Ok(stream_status_handler(State(state.clone())).await)).await;
    assert_eq!(status["playlist"], json!({"state": "down"}));
    fake.lock().unwrap().down = false;
    poll(&state, 3).await;
    assert_eq!(listed(&state, &h).await["state"], "ok");
}

#[tokio::test]
async fn offline_with_its_player_running_is_not_down() {
    let (state, fake, _temp) = setup().await;
    let (h, _) = with_playlists(&state, &["House"]).await;
    // AzuraCast says offline when nothing played since its start: a new
    // station, or off air after a restart (it has played before).
    fake.lock().unwrap().now = json!({
        "is_online": false, "now_playing": play("Station Offline", "", 0, 0),
        "playing_next": null, "song_history": [play("Night Bus", "House", 0, 100)],
    });
    for round in 0..3 {
        poll(&state, round).await;
    }
    let list = listed(&state, &h).await;
    assert_eq!((&list["state"], &list["now"]), (&json!("ok"), &Value::Null));
    let new = body(json!({"name": "Dub"}));
    let made = api::create(State(state.clone()), h.clone(), new).await;
    assert_eq!(reply(made).await.0, StatusCode::CREATED);

    // Its player stopped: that is down.
    fake.lock().unwrap().player_off = true;
    for round in 3..5 {
        poll(&state, round).await;
    }
    assert_eq!(listed(&state, &h).await["state"], "down");
}

#[tokio::test]
async fn the_poller_repairs_azuracast_and_drops_old_entries() {
    let (state, fake, _temp) = setup().await;
    let (_, ids) = with_playlists(&state, &["House"]).await;
    // From an older database: it would mix with House.
    fake.lock()
        .unwrap()
        .playlists
        .push(json!({"id": 99, "is_enabled": true, "name": "Old"}));
    sqlx::query("INSERT INTO playlist_slots (playlist_id, days, start_time, end_time, week) VALUES (?, '1', '10:00', '12:00', '2026-01-05')")
        .bind(ids[0]).execute(&state.db).await.unwrap();
    poll(&state, 0).await;
    assert_eq!(remote(&fake, 99)["is_enabled"], false);
    assert!(playlists::slots(&state).await.unwrap().is_empty());
    let before = calls(&fake, "PUT").len();
    poll(&state, 1).await;
    assert_eq!(
        calls(&fake, "PUT").len(),
        before,
        "nothing changed, nothing sent"
    );
}

#[tokio::test]
async fn an_entry_on_time_skips_the_old_track_and_one_loaded_ahead() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    upload(&state, &h, &ids[1].to_string(), "a.mp3").await;
    let now = Utc::now().timestamp();
    fake.lock().unwrap().now = json!({
        "is_online": true, "now_playing": play("Old", "House", now, 300), "playing_next": null,
    });
    let minute = playlists::berlin(Utc::now()).format("%H:%M").to_string();
    let slot = json!({"playlist_id": ids[1], "days": [1, 2, 3, 4, 5, 6, 7], "start": minute, "end": minute, "week": null, "cut": true});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);
    let mut done = None;
    for (round, playing, skips) in [
        (1, None, 1),
        (2, None, 1),
        (3, Some("House"), 2),
        (4, Some("Dub"), 2),
    ] {
        if let Some(playlist) = playing {
            let track = play("Next", playlist, now + round, 300);
            fake.lock().unwrap().now["now_playing"] = track;
        }
        playlists::poll(&state, round as u64, &mut done).await;
        assert_eq!(flushes(&fake).len(), skips, "round {round}");
    }
}

/// Calls that skip the track and drop the ones AzuraCast's player loaded ahead.
fn flushes(fake: &Fake) -> Vec<Value> {
    let flushes = calls(fake, "PUT /admin/debug/station/moafunk_playlist/telnet");
    let flushes = flushes.into_iter();
    flushes
        .filter(|b| b["command"] == "next_song.flush_and_skip")
        .collect()
}

/// Files put into the player's request queue.
fn requests(fake: &Fake) -> Vec<String> {
    let calls = calls(fake, "PUT /admin/debug/station/moafunk_playlist/telnet");
    let calls = calls.iter().filter_map(|b| b["command"].as_str());
    calls
        .filter_map(|c| c.strip_prefix("requests.push "))
        .map(String::from)
        .collect()
}

/// The poller notices a change of the plan in one round: a track the player
/// starts 2 seconds later came after it.
async fn after_change(state: &Arc<AppState>, round: u64) -> i64 {
    poll(state, round).await;
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    Utc::now().timestamp()
}

#[tokio::test]
async fn tracks_loaded_ahead_from_the_old_playlist_are_dropped() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    upload(&state, &h, &ids[0].to_string(), "a.mp3").await;
    let now = Utc::now().timestamp();
    // House is the standard and nothing is planned.
    for (round, playing, flushed) in [
        (1, play("Old", "Dub", now - 100, 300), 0), // played before the change: may end
        (2, play("Loaded", "Dub", now - 5, 300), 1),
        (3, play("Loaded", "Dub", now - 5, 300), 1), // still reported: skipping
        (4, play("Right", "House", now, 300), 1),
        (5, play("ID 1", playlists::JINGLES_ON_AIR, now, 10), 1),
    ] {
        fake.lock().unwrap().now =
            json!({"is_online": true, "now_playing": playing, "playing_next": null});
        poll(&state, round).await;
        assert_eq!(flushes(&fake).len(), flushed, "round {round}");
    }

    // A skipped track is over: it is not shown until AzuraCast reports the next.
    fake.lock().unwrap().now["now_playing"] = play("Loaded", "Dub", now - 5, 300);
    poll(&state, 6).await;
    let later = Utc::now() + chrono::Duration::seconds(10);
    assert!(state.playlists.on_stream(later).is_none());

    // Off air: every track that starts now is left over, AzuraCast's filler not.
    save_settings(&state, json!({"standard": null})).await;
    fake.lock().unwrap().now["now_playing"] = play("Silence", "", now - 3, 30);
    let now = after_change(&state, 6).await;
    for (round, playing, flushed) in [
        (7, play("Next", "House", now - 1, 300), 2),
        (8, play("ID 2", playlists::JINGLES_ON_AIR, now, 10), 3),
        (9, play("Silence", "", now, 30), 3),
    ] {
        fake.lock().unwrap().now =
            json!({"is_online": true, "now_playing": playing, "playing_next": null});
        poll(&state, round).await;
        assert_eq!(flushes(&fake).len(), flushed, "round {round}");
    }

    // AzuraCast starts a planned playlist a little early: its track fits.
    upload(&state, &h, &ids[1].to_string(), "b.mp3").await;
    let soon = playlists::berlin(Utc::now() + chrono::Duration::seconds(30));
    let minute = soon.format("%H:%M").to_string();
    let slot = json!({"playlist_id": ids[1], "days": [chrono::Datelike::weekday(&soon).number_from_monday()], "start": minute, "end": minute, "week": null});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);
    fake.lock().unwrap().now["now_playing"] = play("Early", "Dub", now + 1, 300);
    poll(&state, 10).await;
    assert_eq!(flushes(&fake).len(), 3);
}

#[tokio::test]
async fn after_the_last_track_a_jingle_plays_then_the_loaded_tracks_go() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House"]).await;
    upload(&state, &h, &ids[0].to_string(), "a.mp3").await;
    upload(&state, &h, "jingles", "id1.mp3").await;
    let now = Utc::now().timestamp();
    // The switch comes 10 seconds into the track: it still may end.
    let last = play("Last", "House", now - 10, 300);
    let next = play("Loaded", "House", now + 290, 300);
    fake.lock().unwrap().now =
        json!({"is_online": true, "now_playing": last, "playing_next": next});
    poll(&state, 1).await;

    save_settings(&state, json!({"standard": null})).await;
    fake.lock().unwrap().queued = vec!["7".into()];
    poll(&state, 2).await;
    let pushed = requests(&fake);
    assert_eq!(pushed.len(), 1);
    assert!(
        pushed[0].starts_with(
            "annotate:jingle_mode=\"true\":/var/azuracast/stations/moafunk_playlist/media/"
        ),
        "{}",
        pushed[0]
    );
    assert!(pushed[0].ends_with("id1.mp3"), "{}", pushed[0]);
    assert_eq!(flushes(&fake).len(), 0, "the last track plays to its end");
    let shown = listed(&state, &h).await["now"].clone();
    assert_eq!(
        (&shown["title"], &shown["next"]),
        (&json!("Last"), &Value::Null)
    );

    // The jingle waits in the queue, then plays: the loaded tracks go once.
    poll(&state, 3).await;
    assert_eq!(flushes(&fake).len(), 0);
    fake.lock().unwrap().queued.clear();
    poll(&state, 4).await;
    poll(&state, 5).await;
    assert_eq!((flushes(&fake).len(), requests(&fake).len()), (1, 1));
}

#[tokio::test]
async fn off_air_without_jingles_the_filler_closes() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    for (id, file) in [(ids[0], "a.mp3"), (ids[1], "b.mp3")] {
        upload(&state, &h, &id.to_string(), file).await;
    }
    let now = Utc::now().timestamp();
    let last = |name: &str| play("Last", name, now - 100, 300);
    fake.lock().unwrap().now =
        json!({"is_online": true, "now_playing": last("House"), "playing_next": null});
    poll(&state, 1).await;

    // To another playlist: it follows the last track, nothing in between.
    save_settings(&state, json!({"standard": ids[1]})).await;
    poll(&state, 2).await;
    assert_eq!(requests(&fake).len(), 0);

    // Off air: the silent filler, so the loaded tracks can go before they start.
    fake.lock().unwrap().now["now_playing"] = play("Last", "Dub", now - 90, 300);
    save_settings(&state, json!({"standard": null})).await;
    poll(&state, 3).await;
    let pushed = requests(&fake);
    assert_eq!(pushed.len(), 1);
    assert!(
        pushed[0].ends_with("/moafunk_playlist/config/fallback.flac"),
        "{}",
        pushed[0]
    );
}

#[tokio::test]
async fn a_failed_flush_is_reported() {
    let (state, fake, _temp) = setup().await;
    fake.lock().unwrap().telnet = vec!["ERROR: unknown command".into()];
    let station = playlists::station(&state).unwrap();
    let error = station.flush().await.unwrap_err().to_string();
    assert!(error.contains("ERROR: unknown command"), "{error}");
    fake.lock().unwrap().telnet = vec!["Done".into()];
    station.flush().await.unwrap();
}

// ── Week plan targets (ticket 1242) ─────────────────────────────────────────

#[test]
fn the_same_variants_in_any_order_are_one_target() {
    let target = Target::variants(vec![3, 1, 3]);
    assert_eq!(target, Target::Variants(vec![1, 3]));
    assert_eq!(target.key(), "variants:1,3");
    assert_eq!(Target::Playlist(4).key(), "playlist:4");
}

#[test]
fn a_pick_is_never_empty_and_not_twice_in_a_row() {
    let mut rng = rand::thread_rng();
    assert_eq!(playlists::pick(&[], Some(1), &mut rng), None);
    assert_eq!(
        playlists::pick(&[5], Some(5), &mut rng),
        Some(5),
        "one is always picked"
    );
    for _ in 0..50 {
        assert_eq!(playlists::pick(&[1, 2], Some(1), &mut rng), Some(2));
        let picked = playlists::pick(&[1, 2, 3], Some(2), &mut rng).unwrap();
        assert!([1, 3].contains(&picked));
    }
}

#[test]
fn a_random_entry_is_dated_once_per_occurrence() {
    // 2026-12-14 is a Monday.
    let night = slot(&[1, 2, 3], "22:00", "02:00", None);
    let from = at("2026-12-14 23:00");
    let dates: Vec<String> = night
        .occurrences(from, from + chrono::Duration::days(7))
        .iter()
        .map(|d| d.to_string())
        .collect();
    assert_eq!(
        dates,
        ["2026-12-14", "2026-12-15", "2026-12-16", "2026-12-21"]
    );
    let day: NaiveDate = "2026-12-15".parse().unwrap();
    assert_eq!(
        night.dated_items(day),
        [
            json!({"start_time": 2200, "end_time": 200, "days": [2], "loop_once": false,
                "start_date": "2026-12-15", "end_date": "2026-12-15"})
        ],
        "an overnight window is one item"
    );
    // 24 hours from 18:00: the second half starts on the next day.
    let whole = slot(&[4], "18:00", "18:00", None);
    let thursday: NaiveDate = "2026-12-17".parse().unwrap();
    let items = whole.dated_items(thursday);
    let dated: Vec<(Value, Value, Value)> = items
        .iter()
        .map(|i| {
            (
                i["start_time"].clone(),
                i["days"].clone(),
                i["start_date"].clone(),
            )
        })
        .collect();
    assert_eq!(
        dated,
        [
            (json!(1800), json!([4]), json!("2026-12-17")),
            (json!(600), json!([5]), json!("2026-12-18")),
        ]
    );
}

/// AzuraCast's playlist ids of each file, by file name.
fn files_in(fake: &Fake, files: &[&str]) -> Vec<Vec<i64>> {
    files.iter().map(|f| playlists_of(fake, f)).collect()
}

#[tokio::test]
async fn entries_with_the_same_variants_share_one_target_with_their_union() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let dub = ids[1];
    let t = uploads(&state, &h, dub, &["a.mp3", "b.mp3", "c.mp3", "d.mp3"]).await;
    let night = variant(&state, &h, dub, "Night", &[t[0], t[1]]).await.1["id"]
        .as_i64()
        .unwrap();
    let day = variant(&state, &h, dub, "Day", &[t[1], t[2]]).await.1["id"]
        .as_i64()
        .unwrap();
    for (days, set) in [([1], [day, night]), ([2], [night, day])] {
        let entry = json!({"playlist_id": dub, "days": days, "start": "18:00", "end": "20:00",
                           "week": null, "target": "variants", "variant_ids": set});
        assert_eq!(plan(&state, &h, entry).await.0, StatusCode::OK);
    }
    let name = format!("Dub · v{},{}", night.min(day), night.max(day));
    let target = named(&fake, &name).expect("one target for both entries");
    assert_eq!(target["schedule_items"].as_array().unwrap().len(), 2);
    let az = target["id"].as_i64().unwrap();
    let union: Vec<bool> = files_in(&fake, &["a.mp3", "b.mp3", "c.mp3", "d.mp3"])
        .iter()
        .map(|p| p.contains(&az))
        .collect();
    assert_eq!(union, [true, true, true, false], "the union, b once");
    let shown = listed(&state, &h).await["slots"][0].clone();
    assert_eq!(
        (&shown["target"], &shown["variant_ids"]),
        (&json!("variants"), &json!([night.min(day), night.max(day)]))
    );

    // What an entry may hold.
    let other = variant(&state, &h, ids[0], "Late", &[]).await.1["id"]
        .as_i64()
        .unwrap();
    for (target, set) in [
        ("all", vec![night]),
        ("variants", vec![]),
        ("random", vec![night, night]),
        ("variants", vec![other]),
    ] {
        let entry = json!({"playlist_id": dub, "days": [3], "start": "18:00", "end": "20:00",
                           "week": null, "target": target, "variant_ids": set});
        assert_eq!(
            plan(&state, &h, entry).await.0,
            StatusCode::BAD_REQUEST,
            "{target}"
        );
    }

    // A used variant stays; the playlist goes with its entries.
    let (status, used) =
        reply(api::delete_variant(State(state.clone()), h.clone(), Path(night)).await).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        used["used_by"],
        json!(["Week plan Mo 18:00–20:00", "Week plan Di 18:00–20:00"])
    );
    assert_eq!(used["uses"][0]["kind"], "time");
    let gone = api::delete(State(state.clone()), h.clone(), Path(dub)).await;
    assert_eq!(reply(gone).await.0, StatusCode::NO_CONTENT);
    assert!(named(&fake, &name).is_none());
    assert_eq!(listed(&state, &h).await["slots"], json!([]));
}

/// The picks of the first entry, by date.
async fn picks(state: &Arc<AppState>, h: &HeaderMap) -> BTreeMap<String, i64> {
    let slot = listed(state, h).await["slots"][0]["picks"].clone();
    serde_json::from_value(slot).unwrap()
}

/// AzuraCast does not play this playlist: there is none, or it is off.
fn off(fake: &Fake, name: &str) -> bool {
    named(fake, name).is_none_or(|p| p["is_enabled"] == false)
}

/// Dates of the dated items in AzuraCast's playlist of one variant.
fn dated(fake: &Fake, name: &str) -> Vec<String> {
    let Some(target) = named(fake, name) else {
        return Vec::new();
    };
    let items = target["schedule_items"].as_array().unwrap().iter();
    items
        .map(|i| {
            assert_eq!(i["start_date"], i["end_date"]);
            i["start_date"].as_str().unwrap().to_string()
        })
        .collect()
}

#[tokio::test]
async fn a_random_entry_plays_one_picked_variant_per_occurrence() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let dub = ids[1];
    let t = uploads(&state, &h, dub, &["a.mp3", "b.mp3", "c.mp3"]).await;
    let mut v = Vec::new();
    for (name, tracks) in [
        ("A", vec![t[0]]),
        ("B", vec![t[1]]),
        ("Empty", vec![]),
        ("C", vec![t[2]]),
    ] {
        v.push(
            variant(&state, &h, dub, name, &tracks).await.1["id"]
                .as_i64()
                .unwrap(),
        );
    }
    let (a, b, empty, c) = (v[0], v[1], v[2], v[3]);
    let entry = |set: Vec<i64>| {
        json!({"playlist_id": dub, "days": ALL_WEEK, "start": "22:00", "end": "02:00",
               "week": null, "target": "random", "variant_ids": set})
    };
    let (status, saved) = plan(&state, &h, entry(vec![a, b, empty])).await;
    assert_eq!(status, StatusCode::OK);
    let first = picks(&state, &h).await;
    assert!((7..=8).contains(&first.len()), "the next 7 days: {first:?}");
    let chosen: Vec<i64> = first.values().copied().collect();
    assert!(
        chosen.iter().all(|p| [a, b].contains(p)),
        "never the empty one"
    );
    assert!(
        chosen.windows(2).all(|w| w[0] != w[1]),
        "never twice in a row"
    );
    let mut for_a: Vec<String> = first
        .iter()
        .filter(|(_, p)| **p == a)
        .map(|(d, _)| d.clone())
        .collect();
    for_a.sort();
    let mut seen_a = dated(&fake, &format!("Dub · v{a}"));
    seen_a.sort();
    assert_eq!(seen_a, for_a, "one dated item per occurrence of A");
    assert!(named(&fake, &format!("Dub · v{empty}")).is_none());
    assert!(off(&fake, "Dub"), "All tracks is not planned");

    // A restart keeps the picks: AzuraCast gets the same plan again.
    let plan_now = || fake.lock().unwrap().playlists.clone();
    let before = plan_now();
    state.playlists.lock().await.clear();
    playlists::sync_now(&state, &mut *state.playlists.lock().await).await;
    assert_eq!(picks(&state, &h).await, first);
    assert_eq!(plan_now(), before);

    // The window rolls on: a new pick, no flush and no skip.
    let last = first.keys().next_back().unwrap().clone();
    sqlx::query("DELETE FROM playlist_slot_picks WHERE starts_on = ?")
        .bind(&last)
        .execute(&state.db)
        .await
        .unwrap();
    playlists::sync_now(&state, &mut *state.playlists.lock().await).await;
    assert!(picks(&state, &h).await.contains_key(&last));
    assert!(flushes(&fake).is_empty());

    // A goes out of the entry: its occurrences are picked again.
    let id = saved["id"].as_i64().unwrap();
    let edit = api::update_slot(
        State(state.clone()),
        h.clone(),
        Path(id),
        body(entry(vec![b, c])),
    );
    assert_eq!(reply(edit.await).await.0, StatusCode::OK);
    let second = picks(&state, &h).await;
    let chosen: Vec<i64> = second.values().copied().collect();
    assert!(chosen.iter().all(|p| [b, c].contains(p)));
    assert!(chosen.windows(2).all(|w| w[0] != w[1]));
    assert!(dated(&fake, &format!("Dub · v{a}")).is_empty());
    assert!(off(&fake, &format!("Dub · v{a}")));

    // A random pick does not block a delete; the entry does.
    let delete = |id: i64| api::delete_variant(State(state.clone()), h.clone(), Path(id));
    assert_eq!(reply(delete(a).await).await.0, StatusCode::NO_CONTENT);
    let (status, used) = reply(delete(b).await).await;
    assert_eq!(
        (status, &used["used_by"]),
        (
            StatusCode::CONFLICT,
            &json!(["Week plan Mo, Di, Mi, Do, Fr, Sa, So 22:00–02:00"])
        )
    );
    assert_eq!(used["uses"][0]["kind"], "random");
}

#[tokio::test]
async fn the_standard_can_be_a_set_of_its_variants() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let house = ids[0];
    let t = uploads(&state, &h, house, &["a.mp3", "b.mp3", "c.mp3"]).await;
    let soft = variant(&state, &h, house, "Soft", &[t[0], t[1]]).await.1["id"]
        .as_i64()
        .unwrap();
    let late = variant(&state, &h, house, "Late", &[t[1]]).await.1["id"]
        .as_i64()
        .unwrap();
    let dub_only = variant(&state, &h, ids[1], "Dubby", &[]).await.1["id"]
        .as_i64()
        .unwrap();
    assert!(named(&fake, "House").is_some());

    save_settings(
        &state,
        json!({"standard": house, "standard_variants": [soft, late]}),
    )
    .await;
    let name = format!("House · v{},{}", soft.min(late), soft.max(late));
    let target = named(&fake, &name).expect("the standard's target");
    assert_eq!(
        (&target["is_enabled"], &target["schedule_items"]),
        (&json!(true), &json!([])),
        "on, with no times"
    );
    assert!(off(&fake, "House"), "All tracks is not planned");
    let az = target["id"].as_i64().unwrap();
    let union: Vec<bool> = files_in(&fake, &["a.mp3", "b.mp3", "c.mp3"])
        .iter()
        .map(|p| p.contains(&az))
        .collect();
    assert_eq!(union, [true, true, false]);

    let admin = add_user(&state, "root", "admin").await;
    let ah = headers(&state, admin).await;
    let (_, shown) = reply(api::settings(State(state.clone()), ah.clone()).await).await;
    assert_eq!(
        shown["standard_variants"],
        json!([soft.min(late), soft.max(late)])
    );
    let mut bad = shown.clone();
    bad["standard_variants"] = json!([dub_only]);
    let saved = api::update_settings(State(state.clone()), ah.clone(), body(bad));
    assert_eq!(reply(saved.await).await.0, StatusCode::BAD_REQUEST);

    let (status, used) =
        reply(api::delete_variant(State(state.clone()), h.clone(), Path(soft)).await).await;
    assert_eq!(
        (status, &used["used_by"]),
        (StatusCode::CONFLICT, &json!(["Standard"]))
    );
    assert_eq!(
        used["uses"],
        json!([{"kind": "standard", "name": "Standard"}])
    );
    // Hosts see the standard's variants too, to warn before a delete.
    assert_eq!(
        listed(&state, &h).await["standard_variants"],
        json!([soft.min(late), soft.max(late)])
    );
    let (status, used) =
        reply(api::delete(State(state.clone()), h.clone(), Path(house)).await).await;
    assert_eq!(
        (status, &used["uses"]),
        (
            StatusCode::CONFLICT,
            &json!([{"kind": "standard", "name": "Standard"}])
        )
    );

    // Deleting the playlist takes the standard along: off air. The standard
    // goes only as the last playlist.
    for id in [ids[1], house] {
        let gone = api::delete(State(state.clone()), h.clone(), Path(id)).await;
        assert_eq!(reply(gone).await.0, StatusCode::NO_CONTENT);
    }
    let (_, shown) = reply(api::settings(State(state.clone()), ah).await).await;
    assert_eq!(
        (&shown["standard"], &shown["standard_variants"]),
        (&Value::Null, &json!([]))
    );
    assert!(named(&fake, &name).is_none());
}

#[tokio::test]
async fn admins_see_the_variant_on_air_and_listeners_only_the_playlist() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let dub = ids[1];
    let t = uploads(&state, &h, dub, &["a.mp3"]).await;
    let night = variant(&state, &h, dub, "Night", &t).await.1["id"]
        .as_i64()
        .unwrap();
    let entry = json!({"playlist_id": dub, "days": ALL_WEEK, "start": "00:00", "end": "00:00",
                       "week": null, "target": "variants", "variant_ids": [night]});
    assert_eq!(plan(&state, &h, entry).await.0, StatusCode::OK);
    let now = Utc::now().timestamp();
    let source = format!("Dub · v{night}");
    fake.lock().unwrap().now = json!({
        "is_online": true, "now_playing": play("a", &source, now, 300), "playing_next": null,
    });
    poll(&state, 1).await;
    let on = state.playlists.on_stream(Utc::now()).unwrap();
    assert_eq!(
        (on.playlist.as_str(), on.playlist_id, on.variant.as_deref()),
        ("Dub", Some(dub), Some("Night"))
    );
    assert_eq!(listed(&state, &h).await["now"]["variant"], "Night");
    assert_eq!(listed(&state, &h).await["now"]["playlist_id"], dub);
    let (_, status) = reply(Ok(stream_status_handler(State(state.clone())).await)).await;
    assert_eq!(status["playlist"]["playlist"], "Dub");
    assert_eq!(status["playlist"]["variant"], Value::Null);
    assert_eq!(
        listed(&state, &h).await["now"]["random"],
        false,
        "a set, not a pick"
    );
    assert!(flushes(&fake).is_empty(), "the planned target plays");
}

#[tokio::test]
async fn a_random_entry_on_time_skips_until_its_pick_plays() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let dub = ids[1];
    let t = uploads(&state, &h, dub, &["a.mp3", "b.mp3"]).await;
    let a = variant(&state, &h, dub, "A", &[t[0]]).await.1["id"]
        .as_i64()
        .unwrap();
    let b = variant(&state, &h, dub, "B", &[t[1]]).await.1["id"]
        .as_i64()
        .unwrap();
    let now = Utc::now().timestamp();
    fake.lock().unwrap().now = json!({
        "is_online": true, "now_playing": play("Old", "House", now, 300), "playing_next": null,
    });
    let minute = playlists::berlin(Utc::now()).format("%H:%M").to_string();
    let entry = json!({"playlist_id": dub, "days": ALL_WEEK, "start": minute, "end": minute,
                       "week": null, "cut": true, "target": "random", "variant_ids": [a, b]});
    assert_eq!(plan(&state, &h, entry).await.0, StatusCode::OK);
    let today = playlists::berlin(Utc::now()).date().to_string();
    let picked = picks(&state, &h).await[&today];
    let other = if picked == a { b } else { a };
    let mut done = None;
    for (round, playing, skips) in [
        (1, None, 1),
        (2, None, 1),
        (3, Some(format!("Dub · v{other}")), 2),
        (4, Some(format!("Dub · v{picked}")), 2),
    ] {
        if let Some(playlist) = playing {
            fake.lock().unwrap().now["now_playing"] = play("Next", &playlist, now + round, 300);
        }
        playlists::poll(&state, round as u64, &mut done).await;
        assert_eq!(flushes(&fake).len(), skips, "round {round}");
    }
    let shown = listed(&state, &h).await["now"].clone();
    assert_eq!(
        (&shown["variant"], &shown["random"]),
        (&json!(if picked == a { "A" } else { "B" }), &json!(true))
    );
}

#[tokio::test]
async fn library_rows_say_where_and_since_when_and_the_bytes_are_found_before_upload() {
    let (state, _fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let dub = ids[1];
    let t = uploads(&state, &h, dub, &["a.mp3", "b.mp3"]).await;
    upload(&state, &h, &ids[0].to_string(), "a.mp3").await;
    variant(&state, &h, dub, "Late night", &[t[0]]).await;
    let gone = Path((dub.to_string(), t[1]));
    api::delete_track(State(state.clone()), h.clone(), gone, force(false))
        .await
        .unwrap();
    poll(&state, 0).await;
    let q = Query(serde_json::from_value(json!({})).unwrap());
    let rows = reply(api::library(State(state.clone()), h.clone(), q).await)
        .await
        .1["tracks"]
        .clone();
    let (b, a) = (&rows[0], &rows[1]);
    assert_eq!(a["playlists"], json!(["House", "Dub"]));
    assert_eq!(
        a["used_in"],
        json!([
            {"playlist_id": ids[0], "playlist": "House", "variants": []},
            {"playlist_id": dub, "playlist": "Dub", "variants": ["Late night"]},
        ])
    );
    let added = a["added_at"].as_str().unwrap();
    assert!(
        chrono::NaiveDateTime::parse_from_str(added, "%Y-%m-%d %H:%M:%S").is_ok(),
        "{added}"
    );
    assert_eq!(a["unused_since"], Value::Null);
    assert_eq!(b["used_in"], json!([]));
    assert!(b["unused_since"].is_string(), "deleted 30 days after this");

    let check = |sha: String| api::library_by_sha256(State(state.clone()), h.clone(), Path(sha));
    let (status, found) = reply(check(sha256(b"a.mp3").to_uppercase()).await).await;
    assert_eq!(
        (status, &found["track"]["id"]),
        (StatusCode::OK, &json!(t[0]))
    );
    assert_eq!(found["track"]["playlists"], json!(["House", "Dub"]));
    let (status, found) = reply(check(sha256(b"new.mp3")).await).await;
    assert_eq!((status, &found), (StatusCode::OK, &json!({"track": null})));
    assert_eq!(
        reply(check("abc".into()).await).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_queue_row_without_a_time_stops_neither_the_poll_nor_the_sync() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    upload(&state, &h, &ids[1].to_string(), "a.mp3").await;
    let start = Utc::now().timestamp() - 90;
    // AzuraCast 0.24.1 sends a row it is cueing with no times.
    let cueing = json!({
        "played_at": null, "duration": null, "playlist": "House",
        "song": {"id": "id x", "title": "x", "artist": "Artist"},
        "links": {"self": "http://x/queue/8"},
    });
    let mut jingle = play("ID 1", playlists::JINGLES_ON_AIR, start + 103, 10);
    jingle["links"] = json!({"self": "http://x/queue/7"});
    {
        let mut f = fake.lock().unwrap();
        f.now = json!({
            "is_online": true, "now_playing": play("Night Bus", "House", start, 100),
            "playing_next": null,
        });
        f.queue = vec![cueing, jingle];
    }
    poll(&state, 1).await;
    assert_eq!(state.playlists.health(), playlists::Health::Ok);
    let at = chrono::DateTime::from_timestamp(start + 105, 0).unwrap();
    let jingle = state.playlists.on_stream(at).unwrap().jingle;
    assert_eq!(
        jingle.as_deref(),
        Some("ID 1"),
        "the timed row still counts"
    );

    // A plan change clears the whole queue, the row without a time too.
    let slot =
        json!({"playlist_id": ids[1], "days": [1], "start": "18:00", "end": "20:00", "week": null});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);
    let deleted = calls(&fake, "DELETE /station/moafunk_playlist/queue/");
    assert_eq!(deleted.len(), 2);
}

// ── Rhythm, last played, sharing ────────────────────────────────────────────

fn weekday(date: NaiveDate) -> u32 {
    date.weekday().number_from_monday()
}

fn monday(date: NaiveDate) -> NaiveDate {
    date.week(chrono::Weekday::Mon).first_day()
}

/// (start, end) of AzuraCast's items of one playlist that start on `date`.
fn items_on(fake: &Fake, name: &str, date: NaiveDate) -> Vec<(i64, i64)> {
    let target = named(fake, name).unwrap();
    let items = target["schedule_items"].as_array().unwrap().iter();
    items
        .filter(|i| i["start_date"] == json!(date.to_string()))
        .map(|i| {
            (
                i["start_time"].as_i64().unwrap(),
                i["end_time"].as_i64().unwrap(),
            )
        })
        .collect()
}

/// `entry` with the fields of `extra` on top.
fn with(mut entry: Value, extra: Value) -> Value {
    let extra = extra.as_object().unwrap().clone();
    entry.as_object_mut().unwrap().extend(extra);
    entry
}

/// The listed entry with this id.
fn entry_of(slots: &Value, id: i64) -> Value {
    let found = slots.as_array().unwrap().iter().find(|s| s["id"] == id);
    found.unwrap().clone()
}

#[tokio::test]
async fn a_time_has_a_rhythm_and_azuracast_gets_the_rarer_times_cut_out() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub", "Jazz", "Soul"]).await;
    let (dub, jazz, soul) = (ids[1], ids[2], ids[3]);
    let days = chrono::Duration::days;
    let today = playlists::berlin(Utc::now()).date();
    let (in3, in5) = (today + days(3), today + days(5));
    let entry = |playlist: i64, day: NaiveDate, start: &str, end: &str| json!({"playlist_id": playlist, "days": [weekday(day)], "start": start, "end": end});
    let saved = |made: &Value| made["id"].as_i64().unwrap();
    let rhythm = |slots: &Value, id: i64| {
        let s = entry_of(slots, id);
        (s["every"].clone(), s["week"].clone())
    };

    // Old clients: a week means once, none every week. Once inside the
    // weekly time is no clash: it goes first.
    let weekly = json!({"playlist_id": dub, "days": ALL_WEEK, "start": "18:00", "end": "22:00", "week": null});
    let (_, made) = plan(&state, &h, weekly).await;
    let weekly = saved(&made);
    let (status, made) = plan(
        &state,
        &h,
        with(entry(jazz, in3, "20:00", "21:00"), json!({"week": in3})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made}");
    let once = saved(&made);
    let slots = listed(&state, &h).await["slots"].clone();
    assert_eq!(rhythm(&slots, weekly), (json!(1), Value::Null));
    assert_eq!(rhythm(&slots, once), (json!(0), json!(monday(in3))));

    // The weekly time goes as dated items, without the once time.
    assert_eq!(items_on(&fake, "Dub", in3), [(1800, 2000), (2100, 2200)]);
    assert_eq!(items_on(&fake, "Dub", in3 + days(1)), [(1800, 2200)]);
    let dub_items = named(&fake, "Dub").unwrap()["schedule_items"].clone();
    let dub_items = dub_items.as_array().unwrap();
    assert!((7..=8).contains(&(dub_items.len() - 1)), "{dub_items:?}");
    assert!(dub_items
        .iter()
        .all(|i| i["start_date"].is_string() && i["start_date"] == i["end_date"]));
    let jazz_items = named(&fake, "Jazz").unwrap()["schedule_items"].clone();
    assert_eq!(
        jazz_items[0]["start_date"],
        json!(monday(in3)),
        "once as before"
    );

    for bad in [
        json!({"every": 3, "week": in5}),
        json!({"every": -1, "week": in5}),
        json!({"every": 2, "week": null}),
        json!({"every": 0}),
        // A single week in the past.
        json!({"week": today - days(14)}),
    ] {
        let (status, error) = plan(
            &state,
            &h,
            with(entry(soul, in5, "10:00", "12:00"), bad.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad} {error}");
    }

    // Every 2 weeks from the week of in5: dated, only in its weeks.
    let two = with(
        entry(soul, in5, "10:00", "12:00"),
        json!({"every": 2, "week": in5}),
    );
    let (_, made) = plan(&state, &h, two).await;
    let two = saved(&made);
    let slots = listed(&state, &h).await["slots"].clone();
    assert_eq!(rhythm(&slots, two), (json!(2), json!(monday(in5))));
    assert_eq!(items_on(&fake, "Soul", in5), [(1000, 1200)]);
    let soul_items = named(&fake, "Soul").unwrap()["schedule_items"].clone();
    assert_eq!(soul_items.as_array().unwrap().len(), 1);

    // The weeks in between are free; the same weeks are taken.
    let between = with(
        entry(jazz, in5, "10:30", "11:00"),
        json!({"every": 2, "week": in5 + days(7)}),
    );
    assert_eq!(plan(&state, &h, between).await.0, StatusCode::OK);
    let same = with(
        entry(jazz, in5, "10:30", "11:00"),
        json!({"every": 2, "week": in5 + days(14)}),
    );
    let (status, error) = plan(&state, &h, same).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("10:00–12:00 is taken by Soul"),
        "{error}"
    );

    // Every week ignores a week; a rhythm may have started long ago and is
    // never over.
    let (_, made) = plan(
        &state,
        &h,
        with(
            entry(soul, in3, "01:00", "02:00"),
            json!({"every": 1, "week": in3}),
        ),
    )
    .await;
    let plain = saved(&made);
    let (_, made) = plan(
        &state,
        &h,
        with(
            entry(soul, today, "06:00", "07:00"),
            json!({"every": 4, "week": today - days(28)}),
        ),
    )
    .await;
    let old = saved(&made);
    poll(&state, 1).await;
    let slots = listed(&state, &h).await["slots"].clone();
    assert_eq!(rhythm(&slots, plain), (json!(1), Value::Null));
    assert_eq!(
        rhythm(&slots, old),
        (json!(4), json!(monday(today - days(28))))
    );

    // An edit changes the rhythm.
    let four = with(
        entry(soul, in5, "10:00", "12:00"),
        json!({"every": 4, "week": in5}),
    );
    let edit = api::update_slot(State(state.clone()), h.clone(), Path(two), body(four));
    assert_eq!(reply(edit.await).await.0, StatusCode::OK);
    let slots = listed(&state, &h).await["slots"].clone();
    assert_eq!(rhythm(&slots, two), (json!(4), json!(monday(in5))));

    // Without the once time the weekly one is plain again.
    let gone = api::delete_slot(State(state.clone()), h.clone(), Path(once)).await;
    assert_eq!(reply(gone).await.0, StatusCode::NO_CONTENT);
    assert_eq!(
        named(&fake, "Dub").unwrap()["schedule_items"],
        json!([{"start_time": 1800, "end_time": 2200, "days": ALL_WEEK,
                "start_date": null, "end_date": null, "loop_once": false}])
    );
}

#[tokio::test]
async fn the_track_list_says_since_when_where_else_and_when_it_last_played() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub", "Ambient", "Mix", "Soul"]).await;
    let (dub, ambient, mix, soul) = (ids[1], ids[2], ids[3], ids[4]);
    let a = uploads(&state, &h, dub, &["a.mp3"]).await[0];
    let b = uploads(&state, &h, mix, &["b.mp3"]).await[0];
    let add = body(json!({ "track_ids": [a] }));
    let added = api::add_from_library(State(state.clone()), h.clone(), Path(ambient), add);
    assert_eq!(reply(added.await).await.0, StatusCode::OK);
    let linked = link(&state, &h, mix, json!({"source_playlist_id": dub})).await;
    assert_eq!(linked.0, StatusCode::CREATED);
    let night = variant(&state, &h, dub, "Night", &[a]).await.1["id"]
        .as_i64()
        .unwrap();
    for sql in [
        "UPDATE playlist_tracks SET added_at = '2026-12-01 10:00:00' WHERE playlist_id = ?",
        "UPDATE playlist_links SET added_at = '2026-12-02 11:00:00' WHERE playlist_id = ?",
    ] {
        sqlx::query(sql).bind(mix).execute(&state.db).await.unwrap();
    }
    // AzuraCast's names of the targets tell which playlist played.
    for entry in [
        json!({"playlist_id": dub, "days": [1], "start": "10:00", "end": "12:00",
               "target": "variants", "variant_ids": [night]}),
        json!({"playlist_id": soul, "days": [2], "start": "10:00", "end": "12:00"}),
    ] {
        assert_eq!(plan(&state, &h, entry).await.0, StatusCode::OK);
    }
    let tracks = || async {
        let list = track_list(&state, &h, &mix.to_string()).await;
        let of = |id: i64| {
            list.as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"] == id)
                .unwrap()
                .clone()
        };
        (of(a), of(b))
    };
    let (ta, tb) = tracks().await;
    assert_eq!(tb["added_at"], "2026-12-01 10:00:00");
    assert_eq!(tb["also_in"], json!([]));
    assert_eq!(ta["added_at"], "2026-12-02 11:00:00", "since the link");
    assert_eq!(
        ta["also_in"],
        json!([{"id": ambient, "name": "Ambient"}, {"id": dub, "name": "Dub"}])
    );
    assert_eq!(
        (&ta["last_played_at"], &ta["last_playlist"]),
        (&Value::Null, &Value::Null)
    );

    let now = Utc::now().timestamp();
    let started = |id: i64, playlist: &str, song: &Value, at: i64| {
        let mut row = play("x", playlist, at, 5);
        row["sh_id"] = json!(id);
        row["song"]["id"] = song.clone();
        fake.lock().unwrap().history.push(row);
    };
    started(1, "Soul", &ta["song_id"], now - 100);
    poll(&state, 0).await;
    // Newest first in AzuraCast's answer: the newest still wins.
    started(3, &format!("Dub · v{night}"), &ta["song_id"], now - 50);
    started(2, "Soul", &ta["song_id"], now - 60);
    started(4, "Soul", &tb["song_id"], now - 40);
    poll(&state, 6).await;
    let rfc = |t: i64| {
        let t = chrono::DateTime::from_timestamp(t, 0).unwrap();
        json!(t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
    };
    let (ta, tb) = tracks().await;
    assert_eq!(ta["plays"], 2);
    assert_eq!(ta["last_played_at"], rfc(now - 50));
    assert_eq!(
        ta["last_playlist"],
        json!({"id": dub, "name": "Dub"}),
        "a variant counts for its playlist"
    );
    assert_eq!(tb["last_playlist"], json!({"id": soul, "name": "Soul"}));

    // The playlist is gone, the time stays.
    let gone = api::delete(State(state.clone()), h.clone(), Path(soul)).await;
    assert_eq!(reply(gone).await.0, StatusCode::NO_CONTENT);
    let (_, tb) = tracks().await;
    assert_eq!(
        (&tb["last_played_at"], &tb["last_playlist"]),
        (&rfc(now - 40), &Value::Null)
    );
}

#[tokio::test]
async fn sharing_a_time_makes_the_other_one_rarer_and_they_take_turns() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub", "Jazz", "Soul"]).await;
    let (dub, jazz, soul) = (ids[1], ids[2], ids[3]);
    let days = chrono::Duration::days;
    let today = playlists::berlin(Utc::now()).date();
    let (in2, in4) = (today + days(2), today + days(4));
    let (d2, d4) = (weekday(in2), weekday(in4));
    let weekly = json!({"playlist_id": dub, "days": [d2, d4], "start": "18:00", "end": "22:00", "cut": true});
    let (_, made) = plan(&state, &h, weekly).await;
    let id = made["id"].as_i64().unwrap();
    let soul_two = json!({"playlist_id": soul, "days": [d2], "start": "20:00", "end": "21:00",
                          "every": 2, "week": in2});
    assert_eq!(plan(&state, &h, soul_two).await.0, StatusCode::OK);
    let share =
        |id: i64, input: Value| api::share(State(state.clone()), h.clone(), Path(id), body(input));

    // What cannot be shared: nothing changes then.
    let before = listed(&state, &h).await["slots"].clone();
    for (on, bad, want) in [
        (
            id,
            json!({"day": d2, "every": 3, "playlist_id": jazz}),
            StatusCode::BAD_REQUEST,
        ),
        (
            id,
            json!({"day": weekday(today + days(1)), "every": 2, "playlist_id": jazz}),
            StatusCode::BAD_REQUEST,
        ),
        (
            id,
            json!({"day": d2, "every": 2, "playlist_id": dub}),
            StatusCode::BAD_REQUEST,
        ),
        (
            id,
            json!({"day": d2, "every": 4, "playlist_id": jazz, "target": "variants"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            id,
            json!({"day": d2, "every": 4, "playlist_id": 999}),
            StatusCode::NOT_FOUND,
        ),
        (
            id + 100,
            json!({"day": d2, "every": 2, "playlist_id": jazz}),
            StatusCode::NOT_FOUND,
        ),
        // Every 2 weeks from in2 is Soul's time already.
        (
            id,
            json!({"day": d2, "every": 2, "playlist_id": jazz}),
            StatusCode::CONFLICT,
        ),
    ] {
        let (status, error) = reply(share(on, bad.clone()).await).await;
        assert_eq!(status, want, "{bad} {error}");
    }
    assert_eq!(listed(&state, &h).await["slots"], before);

    // The day becomes its own entry every 4 weeks from its next time; the
    // new playlist gets it every week.
    let (status, made) =
        reply(share(id, json!({"day": d2, "every": 4, "playlist_id": jazz})).await).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let new = made["id"].as_i64().unwrap();
    let slots = listed(&state, &h).await["slots"].clone();
    assert_eq!(slots.as_array().unwrap().len(), 4);
    let rest = entry_of(&slots, id);
    assert_eq!(
        (&rest["days"], &rest["every"], &rest["week"], &rest["cut"]),
        (&json!([d4]), &json!(1), &Value::Null, &json!(true))
    );
    let moved = slots
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["playlist_id"] == dub && s["id"] != id);
    let moved = moved.unwrap();
    assert_eq!(
        (
            &moved["days"],
            &moved["every"],
            &moved["week"],
            &moved["cut"],
            &moved["start"],
            &moved["end"]
        ),
        (
            &json!([d2]),
            &json!(4),
            &json!(monday(in2)),
            &json!(true),
            &json!("18:00"),
            &json!("22:00")
        )
    );
    let shared = entry_of(&slots, new);
    assert_eq!(
        (
            &shared["playlist_id"],
            &shared["days"],
            &shared["every"],
            &shared["week"],
            &shared["cut"]
        ),
        (
            &json!(jazz),
            &json!([d2]),
            &json!(1),
            &Value::Null,
            &json!(false)
        )
    );
    assert_eq!(
        (&shared["start"], &shared["end"]),
        (&json!("18:00"), &json!("22:00"))
    );

    // Dub keeps in2; Jazz and Soul's every 2 weeks are cut out of it, and
    // Jazz plays first in a week, beyond what AzuraCast gets.
    assert_eq!(items_on(&fake, "Dub", in2), [(1800, 2200)]);
    assert!(off(&fake, "Jazz"));
    assert!(off(&fake, "Soul"));

    // An entry with one day keeps its id.
    let (status, made) = reply(
        share(
            id,
            json!({"day": d4, "every": 2, "playlist_id": soul, "cut": true}),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let slots = listed(&state, &h).await["slots"].clone();
    assert_eq!(slots.as_array().unwrap().len(), 5);
    let rest = entry_of(&slots, id);
    assert_eq!(
        (&rest["days"], &rest["every"], &rest["week"]),
        (&json!([d4]), &json!(2), &json!(monday(in4)))
    );
    let shared = entry_of(&slots, made["id"].as_i64().unwrap());
    assert_eq!(
        (&shared["playlist_id"], &shared["every"], &shared["cut"]),
        (&json!(soul), &json!(1), &json!(true))
    );
}

#[tokio::test]
async fn old_entries_get_their_rhythm_and_plays_room_for_the_last_time() {
    let (state, _fake, _temp) = setup().await;
    let (_, ids) = with_playlists(&state, &["House"]).await;
    for step in [
        "ALTER TABLE playlist_slots DROP COLUMN every",
        "ALTER TABLE track_plays DROP COLUMN last_played_at",
        "ALTER TABLE track_plays DROP COLUMN last_playlist_id",
    ] {
        sqlx::query(step).execute(&state.db).await.unwrap();
    }
    sqlx::query(
        "INSERT INTO playlist_slots (playlist_id, days, start_time, end_time, week) \
         VALUES (?, '1', '10:00', '12:00', NULL), (?, '2', '10:00', '12:00', '2026-12-14')",
    )
    .bind(ids[0])
    .bind(ids[0])
    .execute(&state.db)
    .await
    .unwrap();
    playlists::migrate(&state.db).await.unwrap();
    playlists::migrate(&state.db).await.unwrap();
    let rows: Vec<(Option<String>, i64)> =
        sqlx::query_as("SELECT week, every FROM playlist_slots ORDER BY id")
            .fetch_all(&state.db)
            .await
            .unwrap();
    assert_eq!(rows, [(None, 1), (Some("2026-12-14".to_string()), 0)]);
    sqlx::query("SELECT last_played_at, last_playlist_id FROM track_plays")
        .fetch_all(&state.db)
        .await
        .unwrap();
}

//! Playlists against real handlers, SQLite and a small fake AzuraCast.

use super::*;
use crate::broadcast_tests::{add_user, headers, state_with};
use crate::playlists::{self, Slot};
use axum::{
    body::to_bytes,
    extract::{Multipart, Path, Query, Request},
    http::{Method, StatusCode},
    Json,
};
use chrono::{NaiveDate, NaiveDateTime, Utc};
use handlers::playlists as api;
use serde_json::{json, Value};
use std::sync::Mutex;

// ── Fake AzuraCast ──────────────────────────────────────────────────────────

#[derive(Default)]
struct Remote {
    calls: Vec<(String, Value)>,
    playlists: Vec<Value>,
    /// (playlist, media)
    media: Vec<(i64, Value)>,
    now: Value,
    queue: Vec<Value>,
    next_id: i64,
    down: bool,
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
        (&Method::GET, "/playlists") => json!(f.playlists),
        (&Method::POST, "/playlists") => {
            f.next_id += 1;
            let mut made = body;
            made["id"] = json!(f.next_id);
            f.playlists.push(made.clone());
            made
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
        (&Method::DELETE, p) if p.starts_with("/playlist/") => {
            f.playlists.retain(|p| p["id"] != id);
            json!({"success": true})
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
        let playlist = fields["searchPhrase"].rsplit(':').next().unwrap();
        f.media.push((playlist.parse().unwrap(), media));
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

async fn upload(
    state: &Arc<AppState>,
    h: &HeaderMap,
    playlist: &str,
    filename: &str,
) -> (StatusCode, Value) {
    let q = serde_json::from_value(json!({
        "upload": uuid::Uuid::new_v4().to_string(), "filename": filename,
        "part": 1, "parts": 1, "size": 4,
    }));
    reply(
        api::upload_track(
            State(state.clone()),
            h.clone(),
            Path(playlist.to_string()),
            Query(q.unwrap()),
            axum::body::Bytes::from_static(b"data"),
        )
        .await,
    )
    .await
}

async fn track_list(state: &Arc<AppState>, h: &HeaderMap, playlist: &str) -> Value {
    let path = Path(playlist.to_string());
    reply(api::tracks(State(state.clone()), h.clone(), path).await)
        .await
        .1["tracks"]
        .clone()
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
        cut: false,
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
    assert_eq!(once.taken_by(&weekly), Some(3));
    assert_eq!(weekly.taken_by(&once), Some(3));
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

    // The standard playlist has no schedule, the planned one has, the rest is off.
    let (house, dub, disco) = (
        remote(&fake, ids[0]),
        remote(&fake, ids[1]),
        remote(&fake, ids[2]),
    );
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
    assert_eq!(disco["is_enabled"], false);

    // The standard moves: House is off now, Dub plays in every gap.
    let change = body(json!({"standard": true}));
    api::update(State(state.clone()), h.clone(), Path(ids[1]), change)
        .await
        .unwrap();
    assert_eq!(remote(&fake, ids[0])["is_enabled"], false);
    let dub = remote(&fake, ids[1]);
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
        remote(&fake, ids[1])["schedule_items"],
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
async fn deleting_a_playlist_takes_its_files_and_times_along() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    let slot =
        json!({"playlist_id": ids[1], "days": [3], "start": "18:00", "end": "22:00", "week": null});
    plan(&state, &h, slot).await;
    upload(&state, &h, &ids[1].to_string(), "a.mp3").await;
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
    assert!(fake.lock().unwrap().media.is_empty());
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
        api::delete_track(State(state.clone()), h.clone(), Path((house.clone(), id)))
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
    assert_eq!(remote(&fake, ids[0])["order"], "sequential");
    let list = track_list(&state, &h, &house).await;
    let id = |i: usize| list[i]["id"].as_i64().unwrap();
    let order = body(json!({"tracks": [id(2), id(0)]}));
    api::set_order(State(state.clone()), h.clone(), Path(ids[0]), order)
        .await
        .unwrap();
    set(json!({"shuffle": true})).await.unwrap();
    assert_eq!(remote(&fake, ids[0])["order"], "shuffle");
    set(json!({"shuffle": false})).await.unwrap();

    let order = calls(
        &fake,
        &format!("PUT /station/moafunk_playlist/playlist/{house}/order"),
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

// ── Jingles ─────────────────────────────────────────────────────────────────

#[tokio::test]
async fn jingles_play_only_in_playlists_that_want_them() {
    let (state, fake, _temp) = setup().await;
    let (h, ids) = with_playlists(&state, &["House", "Dub"]).await;
    upload(&state, &h, "jingles", "id.mp3").await;
    let id = playlists::jingles(&state).await.unwrap().id.unwrap();
    let jingles = remote(&fake, id);
    assert_eq!(jingles["type"], "once_per_x_songs");
    assert_eq!(jingles["play_per_songs"], 4);
    assert_eq!(
        (&jingles["is_jingle"], &jingles["is_enabled"]),
        (&json!(true), &json!(true))
    );

    let every = body(json!({"every": 2, "shuffle": false}));
    api::update_jingles(State(state.clone()), h.clone(), every)
        .await
        .unwrap();
    assert_eq!(remote(&fake, id)["play_per_songs"], 2);
    assert_eq!(remote(&fake, id)["order"], "sequential");
    let none = body(json!({"every": 11}));
    let refused = api::update_jingles(State(state.clone()), h.clone(), none).await;
    assert_eq!(reply(refused).await.0, StatusCode::BAD_REQUEST);

    // House is on now (nothing is planned) and does not want any.
    let off = body(json!({"jingles": false}));
    api::update(State(state.clone()), h.clone(), Path(ids[0]), off)
        .await
        .unwrap();
    assert_eq!(remote(&fake, id)["is_enabled"], false);
    // Dub wants them and plays all week.
    let slot = json!({"playlist_id": ids[1], "days": [1, 2, 3, 4, 5, 6, 7], "start": "00:00", "end": "00:00", "week": null});
    assert_eq!(plan(&state, &h, slot).await.0, StatusCode::OK);
    assert_eq!(remote(&fake, id)["is_enabled"], true);
    assert_eq!(listed(&state, &h).await["jingles"]["tracks"], 1);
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
    let start = Utc::now().timestamp() - 90;
    let mut jingle = play("ID 1", playlists::JINGLES_NAME, start + 103, 10);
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
    assert_eq!(seen(900), ("Night Bus".into(), 100, None, next));

    state
        .playlists
        .mark_skipped(chrono::DateTime::from_timestamp(start + 20, 0).unwrap());
    assert_eq!(seen(25).0, "Slow Tide");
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
        let calls = calls(&fake, "POST /station/moafunk_playlist/backend/skip");
        assert_eq!(calls.len(), skips, "round {round}");
    }
}

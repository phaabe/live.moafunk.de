//! SoundCloud against a fake API, a fake R2 and real SQLite: tokens, the
//! upload request, playlists and error paths. These pin today's behavior
//! before the refresh-token and multi-part upload work.

use super::*;
use crate::fake_r2::FakeR2;
use axum::{
    body::Body,
    extract::{FromRequest, Multipart, Request, State},
    http::{header, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

thread_local! {
    /// API base of this test thread. The default is a dead local port, so a
    /// test can never reach the real SoundCloud.
    pub(super) static API_BASE: RefCell<String> = RefCell::new("http://127.0.0.1:1".to_string());
}

/// One API call: `METHOD /path`, the auth header and the body. Multipart text
/// fields are strings; a file part is `{"file": name, "len": n}`.
#[derive(Debug, Clone)]
struct ScCall {
    route: String,
    auth: Option<String>,
    body: Value,
}

/// The secret token of every fake track.
const SECRET: &str = "s-Secret1";

/// A playlist as `(id, title, track ids)`. A negative track id stands for a
/// track the API lists with neither id nor URN.
type Playlist = (i64, String, Vec<i64>);

#[derive(Clone, Default)]
struct FakeSoundCloud {
    calls: Arc<Mutex<Vec<ScCall>>>,
    /// The caller's playlists.
    playlists: Arc<Mutex<Vec<Playlist>>>,
    /// Routes that fail with this status.
    failing: Arc<Mutex<HashMap<String, u16>>>,
    /// `permalink_url` of an uploaded track; `None` leaves it out.
    permalink: Arc<Mutex<Option<String>>>,
    /// Permalink of the logged-in account (`GET /me`).
    me: Arc<Mutex<String>>,
    /// Track ids of the account (`GET /me/tracks`), in SoundCloud's order.
    /// Each track is one minute long.
    tracks: Arc<Mutex<Vec<i64>>>,
    /// `quota.upload_seconds_left` of `GET /me`; `None` leaves the quota out.
    seconds_left: Arc<Mutex<Option<i64>>>,
    /// Tracks that `GET /tracks/:id` reports as public; others are private.
    public: Arc<Mutex<Vec<i64>>>,
}

impl FakeSoundCloud {
    async fn serve() -> Self {
        let fake = Self::default();
        *fake.permalink.lock().unwrap() = Some("https://soundcloud.com/radio-moafunk/new".into());
        *fake.me.lock().unwrap() = "moafunk-test".into();
        let app = axum::Router::new()
            .fallback(fake_request)
            .with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        API_BASE.with(|b| *b.borrow_mut() = base);
        fake
    }

    fn routes(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.route.clone())
            .collect()
    }

    fn call(&self, route: &str) -> ScCall {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.route == route)
            .cloned()
            .unwrap_or_else(|| panic!("no call {route}: {:?}", self.routes()))
    }

    fn fail(&self, route: &str, status: u16) {
        self.failing
            .lock()
            .unwrap()
            .insert(route.to_string(), status);
    }
}

async fn fake_request(
    State(fake): State<FakeSoundCloud>,
    method: Method,
    uri: Uri,
    request: Request,
) -> Response {
    let route = format!("{method} {}", uri.path());
    let auth = request
        .headers()
        .get(header::AUTHORIZATION)
        .map(|v| v.to_str().unwrap().to_string());
    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default();
    let body = if content_type.starts_with("multipart/form-data") {
        let mut form = Multipart::from_request(request.map(Body::new), &())
            .await
            .unwrap();
        let mut fields = serde_json::Map::new();
        while let Some(field) = form.next_field().await.unwrap() {
            let name = field.name().unwrap().to_string();
            let value = match field.file_name().map(str::to_string) {
                Some(file) => json!({"file": file, "len": field.bytes().await.unwrap().len()}),
                None => json!(field.text().await.unwrap()),
            };
            fields.insert(name, value);
        }
        Value::Object(fields)
    } else {
        let bytes = axum::body::to_bytes(request.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            // A form body (the OAuth token exchange).
            let pairs: Vec<(String, String)> = serde_urlencoded::from_bytes(&bytes).unwrap();
            json!(pairs.into_iter().collect::<HashMap<_, _>>())
        })
    };
    fake.calls.lock().unwrap().push(ScCall {
        route: route.clone(),
        auth,
        body: body.clone(),
    });

    if let Some(status) = fake.failing.lock().unwrap().get(&route) {
        return (StatusCode::from_u16(*status).unwrap(), "nope").into_response();
    }
    let path: Vec<&str> = uri.path().trim_start_matches('/').split('/').collect();
    let mut playlists = fake.playlists.lock().unwrap();
    match (method.as_str(), path.as_slice()) {
        ("POST", ["oauth", "token"]) if body["grant_type"] == "refresh_token" => Json(json!({
            "access_token": "refreshed-access", "refresh_token": "refreshed-refresh",
            "expires_in": 3600, "token_type": "bearer"
        }))
        .into_response(),
        ("POST", ["oauth", "token"]) => Json(json!({
            "access_token": "new-access", "refresh_token": "new-refresh",
            "expires_in": 3600, "token_type": "bearer"
        }))
        .into_response(),
        ("POST", ["tracks"]) => {
            let mut track = json!({ "id": 555, "sharing": "private", "secret_token": SECRET });
            if let Some(url) = fake.permalink.lock().unwrap().clone() {
                track["permalink_url"] = json!(url);
            }
            (StatusCode::CREATED, Json(track)).into_response()
        }
        ("DELETE", ["tracks", _]) => Json(json!({})).into_response(),
        // A track as its owner sees it: with the secret token, public or not.
        ("PUT", ["tracks", id]) => Json(json!({
            "id": id.parse::<i64>().unwrap(), "sharing": body["track"]["sharing"],
            "permalink_url": format!("https://soundcloud.com/radio-moafunk/t{id}"), "secret_token": SECRET,
            "artwork_url": format!("https://i1.sndcdn.com/artworks-{id}-new-large.jpg")
        }))
        .into_response(),
        ("GET", ["tracks", id]) => {
            let id: i64 = id.parse().unwrap();
            let sharing = if fake.public.lock().unwrap().contains(&id) {
                "public"
            } else {
                "private"
            };
            Json(json!({
                "id": id, "sharing": sharing,
                "permalink_url": format!("https://soundcloud.com/radio-moafunk/t{id}"), "secret_token": SECRET,
                "title": format!("Track {id}"), "description": "Bio\nLinks",
                "genre": "House", "tag_list": "moafunk radio \"deep house\"",
                "artwork_url": format!("https://i1.sndcdn.com/artworks-{id}-large.jpg")
            }))
            .into_response()
        }
        ("GET", ["me"]) => {
            let mut me = json!({ "id": 1, "permalink": *fake.me.lock().unwrap() });
            if let Some(left) = *fake.seconds_left.lock().unwrap() {
                me["quota"] =
                    json!({ "unlimited_upload_quota": false, "upload_seconds_left": left });
            }
            Json(me).into_response()
        }
        ("GET", ["me", "tracks"]) => list_answer(
            &uri,
            fake.tracks
                .lock()
                .unwrap()
                .iter()
                .map(|id| json!({ "id": id, "duration": 60_000 }))
                .collect(),
        ),
        ("GET", ["me", "playlists"]) => list_answer(
            &uri,
            playlists
                .iter()
                .map(|(id, title, _)| json!({"urn": playlist_urn(*id), "title": title}))
                .collect(),
        ),
        ("GET", ["playlists", urn]) => {
            let Some(id) = playlist_id(urn) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let (_, _, tracks) = playlists.iter().find(|p| p.0 == id).unwrap();
            let tracks: Vec<Value> = tracks
                .iter()
                .map(|&t| {
                    if t < 0 {
                        json!({ "kind": "track" })
                    } else {
                        json!({ "urn": format!("soundcloud:tracks:{t}") })
                    }
                })
                .collect();
            Json(json!({ "urn": urn, "tracks": tracks })).into_response()
        }
        ("PUT", ["playlists", urn]) => {
            let Some(tracks) = playlist_track_ids(&body) else {
                return unparseable_body();
            };
            let Some(id) = playlist_id(urn) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            if let Some(playlist) = playlists.iter_mut().find(|p| p.0 == id) {
                playlist.2 = tracks;
            }
            Json(json!({})).into_response()
        }
        ("POST", ["playlists"]) => {
            let Some(tracks) = playlist_track_ids(&body) else {
                return unparseable_body();
            };
            let title = body["playlist"]["title"].as_str().unwrap().to_string();
            playlists.push((900, title.clone(), tracks));
            (
                StatusCode::CREATED,
                Json(json!({ "urn": playlist_urn(900), "title": title })),
            )
                .into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Playlists answer with URNs only, as in SoundCloud's spec.
fn playlist_urn(id: i64) -> String {
    format!("soundcloud:playlists:{id}")
}

/// The id in a playlist URN path segment; `None` for a bare numeric id.
fn playlist_id(segment: &str) -> Option<i64> {
    segment.strip_prefix("soundcloud:playlists:")?.parse().ok()
}

/// Track ids of a playlist write. `None` when a track has no
/// `soundcloud:tracks:` URN: the live API then fails the whole body.
fn playlist_track_ids(body: &Value) -> Option<Vec<i64>> {
    body["playlist"]["tracks"]
        .as_array()?
        .iter()
        .map(|t| {
            t["urn"]
                .as_str()?
                .strip_prefix("soundcloud:tracks:")?
                .parse()
                .ok()
        })
        .collect()
}

/// SoundCloud's answer to a playlist body it cannot read (seen live on
/// 2026-12-12 for tracks sent as `{"id": n}`).
fn unparseable_body() -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({"code": 422, "message": "Could not parse JSON request body."})),
    )
        .into_response()
}

/// A list as SoundCloud answers it: wrapped in `collection` for a paginated
/// request, a plain array without `linked_partitioning=true`.
fn list_answer(uri: &Uri, items: Vec<Value>) -> Response {
    if uri
        .query()
        .unwrap_or_default()
        .contains("linked_partitioning=true")
    {
        Json(json!({ "collection": items, "next_href": null })).into_response()
    } else {
        Json(items).into_response()
    }
}

/// A fake SoundCloud, a fake R2 and a state with a static token.
async fn setup(overrides: Value) -> (Arc<AppState>, tempfile::TempDir, FakeSoundCloud, FakeR2) {
    let (r2, endpoint) = FakeR2::serve().await;
    let mut config = json!({ "soundcloud_access_token": "static-token", "r2_endpoint": endpoint });
    config
        .as_object_mut()
        .unwrap()
        .extend(overrides.as_object().unwrap().clone());
    let (state, temp) = crate::broadcast_tests::state_with(config).await;
    let fake = FakeSoundCloud::serve().await;
    (state, temp, fake, r2)
}

async fn add_show(state: &Arc<AppState>, title: &str, bio: Option<&str>) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO shows (title, date, ai_bio) VALUES (?, '2099-01-02', ?) RETURNING id",
    )
    .bind(title)
    .bind(bio)
    .fetch_one(&state.db)
    .await
    .unwrap()
}

async fn add_artist(
    state: &Arc<AppState>,
    show: i64,
    name: &str,
    sc: Option<&str>,
    ig: Option<&str>,
) {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO artists (name, pronouns, track1_name, track2_name, soundcloud, instagram) \
         VALUES (?, 'they/them', 'One', 'Two', ?, ?) RETURNING id",
    )
    .bind(name)
    .bind(sc)
    .bind(ig)
    .fetch_one(&state.db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO artist_show_assignments (artist_id, show_id) VALUES (?, ?)")
        .bind(id)
        .bind(show)
        .execute(&state.db)
        .await
        .unwrap();
}

async fn show(state: &Arc<AppState>, id: i64) -> models::Show {
    sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .unwrap()
}

/// Value of a query parameter in a URL.
fn query_param(url: &str, key: &str) -> String {
    let prefix = format!("{key}=");
    url.split(['?', '&'])
        .find_map(|part| part.strip_prefix(prefix.as_str()))
        .unwrap_or_else(|| panic!("no {key} in {url}"))
        .to_string()
}

/// Open a login like the Connect button and return its OAuth state.
fn login_state(state: &Arc<AppState>) -> String {
    query_param(&get_auth_url(state).unwrap(), "state")
}

async fn stored_token(state: &Arc<AppState>) -> Option<String> {
    get_stored_token(state).await.unwrap().map(|t| t.access)
}

async fn stored_refresh(state: &Arc<AppState>) -> Option<String> {
    get_stored_token(state)
        .await
        .unwrap()
        .and_then(|t| t.refresh)
}

/// Seconds until the stored access token expires.
async fn stored_expires_in(state: &Arc<AppState>) -> Option<i64> {
    let at = get_stored_token(state).await.unwrap()?.expires_at?;
    Some(at - chrono::Utc::now().timestamp())
}

/// Move the stored expiry to `secs` from now (negative: already expired).
async fn set_expires_in(state: &Arc<AppState>, secs: i64) {
    sqlx::query("UPDATE app_settings SET value = ? WHERE key = 'soundcloud_token_expires_at'")
        .bind((chrono::Utc::now().timestamp() + secs).to_string())
        .execute(&state.db)
        .await
        .unwrap();
}

/// A state with client credentials and no static token, connected through the
/// code exchange (access "new-access", refresh "new-refresh", 1 h).
async fn connected() -> (Arc<AppState>, tempfile::TempDir, FakeSoundCloud, FakeR2) {
    let (state, temp, fake, r2) = setup(json!({
        "soundcloud_access_token": null,
        "soundcloud_client_id": "cid",
        "soundcloud_client_secret": "secret",
        "soundcloud_redirect_uri": "https://live.test/cb"
    }))
    .await;
    exchange_code(&state, "the-code", &login_state(&state))
        .await
        .unwrap();
    fake.calls.lock().unwrap().clear();
    (state, temp, fake, r2)
}

/// A show with a manually attached recording in R2.
async fn show_with_recording(state: &Arc<AppState>, r2: &FakeR2) -> i64 {
    let id = add_show(state, "Late Night", Some("Show bio")).await;
    sqlx::query("UPDATE shows SET recording_key = 'shows/rec.mp3', recording_filename = 'set.mp3' WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    r2.insert(state, "shows/rec.mp3", b"recording");
    id
}

/// Make `episode` an episode of a new Show called `name`.
async fn put_in_show(state: &Arc<AppState>, episode: i64, name: &str) {
    let owner = crate::broadcast_tests::add_user(state, name, "host").await;
    let show: i64 = sqlx::query_scalar(
        "INSERT INTO show_templates (owner_user_id, name) VALUES (?, ?) RETURNING id",
    )
    .bind(owner)
    .bind(name)
    .fetch_one(&state.db)
    .await
    .unwrap();
    sqlx::query("UPDATE shows SET template_id = ? WHERE id = ?")
        .bind(show)
        .bind(episode)
        .execute(&state.db)
        .await
        .unwrap();
}

/// A show with a finalized live take in R2 and no own file.
async fn show_with_take(state: &Arc<AppState>, r2: &FakeR2) -> i64 {
    let id = add_show(state, "Late Night", Some("Show bio")).await;
    sqlx::query(
        "INSERT INTO recording_versions (show_id, version, status, final_key) \
         VALUES (?, 'v1', 'finalized', 'final/v1.mp3')",
    )
    .bind(id)
    .execute(&state.db)
    .await
    .unwrap();
    r2.insert(state, "final/v1.mp3", b"take");
    id
}

#[test]
fn auto_upload_only_when_enabled_and_configured() {
    // Happy path: on + configured (a show with a track is skipped later, in
    // `auto_upload_on_finalize`).
    assert!(should_auto_upload(true, true));

    // Either blocker prevents the upload.
    assert!(!should_auto_upload(false, true)); // kill-switch off
    assert!(!should_auto_upload(true, false)); // not configured
    assert!(!should_auto_upload(false, false));
}

// ── Tokens ──────────────────────────────────────────────────────────────────

/// The static token wins, then the stored one; without both the admin is
/// sent to the auth flow.
#[tokio::test]
async fn access_token_prefers_config_then_database() {
    let (state, _temp) = crate::broadcast_tests::state().await;
    assert!(!is_configured(&state));
    assert!(!has_token(&state).await);
    let err = get_access_token(&state).await.unwrap_err().to_string();
    assert!(err.contains("Visit /api/soundcloud/auth"), "{err}");

    store_token(&state, "first", None, None).await.unwrap();
    store_token(&state, "second", None, None).await.unwrap();
    assert_eq!(get_access_token(&state).await.unwrap(), "second");
    assert!(has_token(&state).await);

    delete_stored_token(&state).await.unwrap();
    assert!(!has_token(&state).await);

    let (state, _temp, _fake, _r2) = setup(json!({})).await;
    store_token(&state, "stored", None, None).await.unwrap();
    assert_eq!(get_access_token(&state).await.unwrap(), "static-token");
    assert!(is_configured(&state));
}

#[tokio::test]
async fn auth_url_and_status() {
    let (state, _temp) = crate::broadcast_tests::state_with(json!({
        "soundcloud_client_id": "cid",
        "soundcloud_redirect_uri": "https://live.test/api/soundcloud/callback"
    }))
    .await;
    let url = get_auth_url(&state).unwrap();
    assert!(
        url.starts_with(
            "https://secure.soundcloud.com/authorize?response_type=code&client_id=cid\
             &redirect_uri=https%3A%2F%2Flive.test%2Fapi%2Fsoundcloud%2Fcallback\
             &code_challenge="
        ),
        "{url}"
    );
    assert_eq!(query_param(&url, "code_challenge_method"), "S256");
    // RFC 7636 appendix B.
    assert_eq!(
        pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    assert_eq!(query_param(&url, "code_challenge").len(), 43);
    // The state names the server, so production can forward staging logins.
    let oauth_state = query_param(&url, "state");
    assert!(oauth_state.starts_with("production."), "{oauth_state}");
    assert_eq!(oauth_state.len(), "production.".len() + 43);
    let again = get_auth_url(&state).unwrap();
    assert_ne!(query_param(&url, "state"), query_param(&again, "state"));
    let status = get_status(&state).await;
    assert!(status.configured && !status.authorized);
    assert!(status.auth_url.is_some());

    let (state, _temp) = crate::broadcast_tests::state().await;
    assert!(get_auth_url(&state).is_err());
    let status = get_status(&state).await;
    assert!(!status.configured && !status.authorized && status.auth_url.is_none());
}

/// The code exchange stores the access token, the refresh token and the expiry.
#[tokio::test]
async fn code_exchange_stores_the_tokens() {
    let (state, _temp, fake, _r2) = setup(json!({
        "soundcloud_access_token": null,
        "soundcloud_client_id": "cid",
        "soundcloud_client_secret": "secret",
        "soundcloud_redirect_uri": "https://live.test/cb"
    }))
    .await;

    let url = get_auth_url(&state).unwrap();
    assert_eq!(
        exchange_code(&state, "the-code", &query_param(&url, "state"))
            .await
            .unwrap(),
        "new-access"
    );
    let mut body = fake.call("POST /oauth/token").body;
    let verifier = body
        .as_object_mut()
        .unwrap()
        .remove("code_verifier")
        .unwrap();
    assert_eq!(
        pkce_challenge(verifier.as_str().unwrap()),
        query_param(&url, "code_challenge")
    );
    assert_eq!(
        body,
        json!({
            "grant_type": "authorization_code", "code": "the-code",
            "client_id": "cid", "client_secret": "secret", "redirect_uri": "https://live.test/cb"
        })
    );
    assert_eq!(stored_token(&state).await.as_deref(), Some("new-access"));
    assert_eq!(stored_refresh(&state).await.as_deref(), Some("new-refresh"));
    let expires_in = stored_expires_in(&state).await.unwrap();
    assert!((3590..=3600).contains(&expires_in), "{expires_in}");
    assert_eq!(get_access_token(&state).await.unwrap(), "new-access");
    assert_eq!(fake.routes().len(), 1, "a fresh token is not refreshed");

    // A refused code keeps the old tokens.
    fake.fail("POST /oauth/token", 401);
    let err = exchange_code(&state, "bad", &login_state(&state))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("401") && err.contains("nope"), "{err}");
    assert_eq!(stored_token(&state).await.as_deref(), Some("new-access"));
    assert_eq!(stored_refresh(&state).await.as_deref(), Some("new-refresh"));

    // A new access token without refresh token or expiry drops the old ones.
    store_token(&state, "manual", None, None).await.unwrap();
    assert_eq!(stored_refresh(&state).await, None);
    assert_eq!(stored_expires_in(&state).await, None);

    // Disconnect removes all three.
    store_token(&state, "a", Some("r"), Some(60)).await.unwrap();
    delete_stored_token(&state).await.unwrap();
    let left: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM app_settings WHERE key LIKE 'soundcloud%'")
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(left, 0);
}

/// A token that expires within 5 minutes is refreshed before the upload; the
/// new tokens are stored and used, and the next call needs no refresh.
#[tokio::test]
async fn expiring_token_is_refreshed_before_the_upload() {
    let (state, _temp, fake, r2) = connected().await;
    let id = show_with_recording(&state, &r2).await;
    set_expires_in(&state, 120).await;

    let result = upload_track(&state, id).await.unwrap();
    assert!(result.success, "{:?}", result.error);
    assert_eq!(
        fake.call("POST /oauth/token").body,
        json!({
            "grant_type": "refresh_token", "refresh_token": "new-refresh",
            "client_id": "cid", "client_secret": "secret"
        })
    );
    assert_eq!(
        fake.call("POST /tracks").auth.as_deref(),
        Some("OAuth refreshed-access")
    );
    assert_eq!(
        stored_token(&state).await.as_deref(),
        Some("refreshed-access")
    );
    assert_eq!(
        stored_refresh(&state).await.as_deref(),
        Some("refreshed-refresh")
    );
    assert!(stored_expires_in(&state).await.unwrap() > 3000);

    fake.calls.lock().unwrap().clear();
    assert_eq!(get_access_token(&state).await.unwrap(), "refreshed-access");
    assert!(fake.routes().is_empty());
}

/// A finalize after the token expired uploads without a manual reconnect.
#[tokio::test]
async fn finalize_after_expiry_refreshes_and_uploads() {
    let (state, _temp, fake, r2) = setup(json!({
        "soundcloud_access_token": null,
        "soundcloud_client_id": "cid",
        "soundcloud_client_secret": "secret",
        "soundcloud_auto_upload": true
    }))
    .await;
    exchange_code(&state, "the-code", &login_state(&state))
        .await
        .unwrap();
    let id = show_with_take(&state, &r2).await;
    set_expires_in(&state, -3600).await;
    assert!(
        has_token(&state).await,
        "a refresh token keeps it connected"
    );

    auto_upload_on_finalize(&state, id).await;
    assert_eq!(
        fake.call("POST /tracks").auth.as_deref(),
        Some("OAuth refreshed-access")
    );
    assert_eq!(
        show(&state, id).await.soundcloud_track_id.as_deref(),
        Some("555")
    );
}

/// Parallel callers refresh once: the second waits and uses the new token.
#[tokio::test]
async fn parallel_callers_refresh_once() {
    let (state, _temp, fake, _r2) = connected().await;
    set_expires_in(&state, -1).await;
    let (a, b) = tokio::join!(get_access_token(&state), get_access_token(&state));
    assert_eq!(a.unwrap(), "refreshed-access");
    assert_eq!(b.unwrap(), "refreshed-access");
    assert_eq!(fake.routes(), vec!["POST /oauth/token"]);
}

/// Without a refresh token, an expired token is not connected anymore: the
/// status asks to reconnect and nothing is sent to SoundCloud.
#[tokio::test]
async fn expired_token_without_refresh_token_needs_a_reconnect() {
    let (state, _temp, fake, _r2) = connected().await;
    store_token(&state, "old", None, Some(120)).await.unwrap();
    // Still valid for 2 minutes: used as it is.
    assert_eq!(get_access_token(&state).await.unwrap(), "old");
    assert!(has_token(&state).await);

    set_expires_in(&state, -1).await;
    assert!(!has_token(&state).await);
    assert!(!get_status(&state).await.authorized);
    let err = get_access_token(&state).await.unwrap_err().to_string();
    assert!(err.contains("Visit /api/soundcloud/auth"), "{err}");
    assert!(fake.routes().is_empty());
}

/// SoundCloud refusing the refresh token removes the stored tokens, so the
/// status shows "not connected". A server error keeps them for a retry.
#[tokio::test]
async fn refused_refresh_clears_the_tokens() {
    let (state, _temp, fake, _r2) = connected().await;
    set_expires_in(&state, -1).await;

    fake.fail("POST /oauth/token", 500);
    let err = get_access_token(&state).await.unwrap_err().to_string();
    assert!(err.contains("refresh failed (500"), "{err}");
    assert_eq!(stored_refresh(&state).await.as_deref(), Some("new-refresh"));
    assert!(has_token(&state).await);

    fake.fail("POST /oauth/token", 400);
    let err = get_access_token(&state).await.unwrap_err().to_string();
    assert!(err.contains("refresh failed (400"), "{err}");
    assert_eq!(stored_token(&state).await, None);
    assert!(!has_token(&state).await);
}

#[tokio::test]
async fn code_exchange_needs_client_credentials() {
    let (state, _temp, fake, _r2) = setup(json!({ "soundcloud_client_id": "cid" })).await;
    let err = exchange_code(&state, "c", &login_state(&state))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("SOUNDCLOUD_CLIENT_SECRET not configured"),
        "{err}"
    );
    assert!(fake.routes().is_empty());
}

/// With SOUNDCLOUD_ACCOUNT set, only a login of that account is stored.
#[tokio::test]
async fn code_exchange_refuses_another_account() {
    let (state, _temp, fake, _r2) = setup(json!({
        "soundcloud_access_token": null,
        "soundcloud_client_id": "cid",
        "soundcloud_client_secret": "secret",
        "soundcloud_account": "radio-moafunk"
    }))
    .await;
    let err = exchange_code(&state, "c", &login_state(&state))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("account 'radio-moafunk', but you logged in as 'moafunk-test'"),
        "{err}"
    );
    assert_eq!(
        fake.call("GET /me").auth.as_deref(),
        Some("OAuth new-access")
    );
    assert_eq!(stored_token(&state).await, None);
    assert!(!has_token(&state).await);

    // The right account (in any case) is stored.
    *fake.me.lock().unwrap() = "Radio-Moafunk".into();
    exchange_code(&state, "c", &login_state(&state))
        .await
        .unwrap();
    assert_eq!(stored_token(&state).await.as_deref(), Some("new-access"));
}

/// The check asks SoundCloud for the account with the current token, and
/// refreshes an expiring token first, like an upload would.
#[tokio::test]
async fn connection_check_returns_the_account() {
    let (state, _temp, fake, _r2) = connected().await;
    assert_eq!(check_connection(&state).await.unwrap(), "moafunk-test");
    assert_eq!(
        fake.call("GET /me").auth.as_deref(),
        Some("OAuth new-access")
    );

    set_expires_in(&state, -1).await;
    fake.calls.lock().unwrap().clear();
    assert_eq!(check_connection(&state).await.unwrap(), "moafunk-test");
    assert_eq!(fake.routes(), vec!["POST /oauth/token", "GET /me"]);

    delete_stored_token(&state).await.unwrap();
    let err = check_connection(&state).await.unwrap_err().to_string();
    assert!(err.contains("Visit /api/soundcloud/auth"), "{err}");
}

/// SoundCloud wraps a paginated list in `collection`. The old code read only
/// a plain array, so the staging cleanup and the show playlists failed live.
#[test]
fn list_items_reads_paginated_and_plain_lists() {
    let ids = |body: &str| -> Vec<i64> {
        list_items::<TrackSummary>(body)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect()
    };
    assert_eq!(
        ids(r#"{"collection":[{"id":2},{"id":1}],"next_href":null}"#),
        vec![2, 1]
    );
    assert_eq!(ids(r#"[{"id":3}]"#), vec![3]);
    let err = list_items::<TrackSummary>(r#"{"errors":[]}"#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("expected a sequence"), "{err}");
}

// ── Staging cleanup ─────────────────────────────────────────────────────────

/// The routes from the first `DELETE` to the upload (`POST /tracks`).
fn deletes_before_the_upload(fake: &FakeSoundCloud) -> Vec<String> {
    let routes = fake.routes();
    let upload = routes.iter().position(|r| r == "POST /tracks").unwrap();
    routes[..upload]
        .iter()
        .filter(|r| r.starts_with("DELETE"))
        .cloned()
        .collect()
}

/// On staging, an upload first deletes old tracks of the test account, so
/// that with the new track the newest SOUNDCLOUD_KEEP_TRACKS tracks stay.
#[tokio::test]
async fn staging_upload_keeps_the_newest_tracks() {
    let (state, _temp, fake, r2) = setup(json!({
        "app_env": "staging",
        "soundcloud_account": "moafunk-test",
        "soundcloud_keep_tracks": 2
    }))
    .await;
    *fake.tracks.lock().unwrap() = vec![300, 100, 200];
    let id = show_with_recording(&state, &r2).await;

    assert!(upload_track(&state, id).await.unwrap().success);
    assert_eq!(
        deletes_before_the_upload(&fake),
        vec!["DELETE /tracks/200", "DELETE /tracks/100"]
    );
    assert_eq!(
        fake.routes()
            .iter()
            .filter(|r| r.starts_with("DELETE"))
            .count(),
        2
    );
}

/// SoundCloud refuses every upload while the account has no upload time left.
/// So the oldest tracks go before the upload, until there is time again.
#[tokio::test]
async fn staging_upload_makes_room_on_an_account_over_its_upload_time() {
    let (state, _temp, fake, r2) = setup(json!({
        "app_env": "staging",
        "soundcloud_account": "moafunk-test",
        "soundcloud_keep_tracks": 10
    }))
    .await;
    *fake.tracks.lock().unwrap() = vec![300, 100, 200];
    // 90 s over: two tracks of one minute must go.
    *fake.seconds_left.lock().unwrap() = Some(-90);
    let id = show_with_recording(&state, &r2).await;

    assert!(upload_track(&state, id).await.unwrap().success);
    assert_eq!(
        deletes_before_the_upload(&fake),
        vec!["DELETE /tracks/200", "DELETE /tracks/100"]
    );
}

#[test]
fn tracks_to_keep_counts_tracks_and_upload_time() {
    // Newest first, lengths in minutes.
    let tracks = |minutes: &[i64]| -> Vec<TrackSummary> {
        minutes
            .iter()
            .enumerate()
            .map(|(i, m)| TrackSummary {
                id: 100 - i as i64,
                duration: Some(m * 60_000),
            })
            .collect()
    };
    let soak = tracks(&[92, 1, 1, 92]);
    // The upload adds one track: 2 of "keep 3" stay.
    assert_eq!(tracks_to_keep(&soak, 3, None, 0), 2);
    assert_eq!(tracks_to_keep(&soak, 1, None, 0), 0);
    // Time left: nothing more goes.
    assert_eq!(tracks_to_keep(&soak, 10, Some(1), 0), 4);
    // 66 minutes over: only the old soak track (92 min) goes.
    assert_eq!(tracks_to_keep(&soak, 10, Some(-66 * 60), 0), 3);
    // Exactly 0 left is still refused: one more track goes.
    assert_eq!(tracks_to_keep(&soak, 10, Some(-92 * 60), 0), 2);
    // Far over: everything goes.
    assert_eq!(tracks_to_keep(&soak, 10, Some(-100_000), 0), 0);
    // The tracks cut by the count already free time.
    assert_eq!(tracks_to_keep(&soak, 4, Some(-66 * 60), 0), 3);
    assert_eq!(tracks_to_keep(&[], 10, Some(-5), 0), 0);
    // The new track needs its time too: with 30 minutes left, a 92-minute
    // soak track first frees the old soak track (92 min).
    assert_eq!(tracks_to_keep(&soak, 10, Some(30 * 60), 92 * 60), 3);
    // A short track fits in the time left: nothing goes.
    assert_eq!(tracks_to_keep(&soak, 10, Some(30 * 60), 60), 4);
    // More than the account can ever hold: everything goes.
    assert_eq!(tracks_to_keep(&soak, 10, Some(0), 100_000), 0);
}

#[test]
fn upload_seconds_for_counts_an_mp3_never_shorter_than_it_is() {
    // 92 minutes at 64 kbit/s: exactly its length.
    assert_eq!(upload_seconds_for(92 * 60 * 8_000), 92 * 60);
    // The same at 320 kbit/s counts five times as long.
    assert_eq!(upload_seconds_for(92 * 60 * 40_000), 5 * 92 * 60);
    assert_eq!(upload_seconds_for(0), 0);
}

/// A long recording gets its upload time before the upload: the oldest tracks
/// go until more time is left than the new track takes.
#[tokio::test]
async fn staging_upload_frees_the_time_a_long_recording_takes() {
    let (state, _temp, fake, r2) = setup(json!({
        "app_env": "staging",
        "soundcloud_account": "moafunk-test",
        "soundcloud_keep_tracks": 10
    }))
    .await;
    *fake.tracks.lock().unwrap() = vec![300, 100, 200];
    // One minute left, the recording counts 150 s: two tracks of one minute go.
    *fake.seconds_left.lock().unwrap() = Some(60);
    let id = show_with_recording(&state, &r2).await;
    r2.insert(&state, "shows/rec.mp3", &vec![0u8; 150 * 8_000]);

    assert!(upload_track(&state, id).await.unwrap().success);
    assert_eq!(
        deletes_before_the_upload(&fake),
        vec!["DELETE /tracks/200", "DELETE /tracks/100"]
    );
}

/// The cleanup deletes nothing outside staging, without an account pin, or
/// with a token of another account. The upload itself still succeeds.
#[tokio::test]
async fn cleanup_never_touches_other_accounts() {
    for (overrides, me) in [
        (
            json!({ "app_env": "production", "soundcloud_account": "moafunk-test" }),
            "moafunk-test",
        ),
        (json!({ "app_env": "staging" }), "moafunk-test"),
        (
            json!({ "app_env": "staging", "soundcloud_account": "moafunk-test" }),
            "radio-moafunk",
        ),
        // A wrong pin on the station account itself.
        (
            json!({ "app_env": "staging", "soundcloud_account": "Radio-Moafunk" }),
            "radio-moafunk",
        ),
    ] {
        let mut config = json!({ "soundcloud_keep_tracks": 1 });
        config
            .as_object_mut()
            .unwrap()
            .extend(overrides.as_object().unwrap().clone());
        let (state, _temp, fake, r2) = setup(config).await;
        *fake.me.lock().unwrap() = me.into();
        *fake.tracks.lock().unwrap() = vec![555, 100, 200];
        let id = show_with_recording(&state, &r2).await;

        assert!(upload_track(&state, id).await.unwrap().success);
        let routes = fake.routes();
        assert!(
            !routes.iter().any(|r| r.starts_with("DELETE")),
            "{overrides} as {me}: {routes:?}"
        );
    }
}

/// A login state works once and for 10 minutes. Without one, nothing is sent
/// to SoundCloud and the admin is asked to click Connect again.
#[tokio::test]
async fn login_state_works_once_and_for_ten_minutes() {
    let (state, _temp, fake, _r2) = setup(json!({
        "soundcloud_access_token": null,
        "soundcloud_client_id": "cid",
        "soundcloud_client_secret": "secret"
    }))
    .await;
    let refused = |oauth_state: String| {
        let state = state.clone();
        async move {
            exchange_code(&state, "c", &oauth_state)
                .await
                .unwrap_err()
                .to_string()
        }
    };

    for oauth_state in ["", "made-up"] {
        let err = refused(oauth_state.to_string()).await;
        assert!(err.contains("Click Connect again"), "{err}");
    }
    assert!(fake.routes().is_empty());

    let used = login_state(&state);
    exchange_code(&state, "c", &used).await.unwrap();
    assert!(refused(used).await.contains("Click Connect again"));

    let old = login_state(&state);
    for login in PENDING_LOGINS.lock().unwrap().iter_mut() {
        if login.state == old {
            login.created -= LOGIN_TTL_SECS;
        }
    }
    assert!(refused(old).await.contains("Click Connect again"));
    assert_eq!(fake.routes(), vec!["POST /oauth/token"]);
}

/// SoundCloud has one redirect URI per app (production's). Production sends a
/// login started on staging on to SOUNDCLOUD_FORWARD_URL with the same code
/// and state; its own logins and anything without the setting stay here.
#[tokio::test]
async fn production_forwards_staging_logins() {
    let forward =
        json!({ "soundcloud_forward_url": "https://staging.test/api/soundcloud/callback" });
    let (prod, _temp) = crate::broadcast_tests::state_with(forward.clone()).await;
    assert_eq!(
        forward_login(&prod, "a b&c", "staging.xyz").as_deref(),
        Some("https://staging.test/api/soundcloud/callback?code=a+b%26c&state=staging.xyz")
    );
    assert_eq!(forward_login(&prod, "c", "production.xyz"), None);
    assert_eq!(forward_login(&prod, "c", ""), None);

    // Staging never forwards (no loop), and without the setting nothing is sent on.
    let mut on_staging = forward.clone();
    on_staging["app_env"] = json!("staging");
    let (staging, _temp) = crate::broadcast_tests::state_with(on_staging).await;
    assert_eq!(forward_login(&staging, "c", "staging.xyz"), None);
    let (plain, _temp) = crate::broadcast_tests::state().await;
    assert_eq!(forward_login(&plain, "c", "staging.xyz"), None);

    // Staging's own login states carry the prefix production looks for.
    let mut staging_app = json!({ "app_env": "staging", "soundcloud_client_id": "cid" });
    staging_app["soundcloud_redirect_uri"] = json!("https://admin.test/api/soundcloud/callback");
    let (staging, _temp) = crate::broadcast_tests::state_with(staging_app).await;
    let url = get_auth_url(&staging).unwrap();
    assert!(query_param(&url, "state").starts_with("staging."), "{url}");
    assert!(url.contains("redirect_uri=https%3A%2F%2Fadmin.test%2Fapi%2Fsoundcloud%2Fcallback"));
}

// ── Title and description ───────────────────────────────────────────────────

#[tokio::test]
async fn title_lists_artists_by_name() {
    let (state, _temp) = crate::broadcast_tests::state().await;
    let id = add_show(&state, "Late Night", None).await;
    assert_eq!(
        build_title(&state, &show(&state, id).await).await.unwrap(),
        "Late Night"
    );
    add_artist(&state, id, "zoe", None, None).await;
    add_artist(&state, id, "Adam", None, None).await;
    assert_eq!(
        build_title(&state, &show(&state, id).await).await.unwrap(),
        "Late Night — Adam, zoe"
    );
}

#[tokio::test]
async fn description_has_bio_and_artist_links() {
    let (state, _temp) = crate::broadcast_tests::state().await;
    let id = add_show(&state, "Late Night", Some("Show bio")).await;
    assert_eq!(build_description(&state, id).await.unwrap(), "Show bio");

    add_artist(&state, id, "Nova", Some("@nova"), Some("@nova.ig")).await;
    add_artist(
        &state,
        id,
        "Kai",
        Some("https://soundcloud.com/kai"),
        Some("https://www.instagram.com/kai/"),
    )
    .await;
    add_artist(&state, id, "Mute", Some(""), Some("")).await;
    assert_eq!(
        build_description(&state, id).await.unwrap(),
        "Show bio\n\n\n\n\
         Kai\nSoundCloud: https://soundcloud.com/kai\nInstagram: https://www.instagram.com/kai/\n\n\
         Nova\nSoundCloud: https://soundcloud.com/nova\nInstagram: https://instagram.com/nova.ig"
    );

    let none = add_show(&state, "Empty", None).await;
    assert_eq!(build_description(&state, none).await.unwrap(), "");
    assert!(build_description(&state, 999).await.is_err());
}

// ── Upload ──────────────────────────────────────────────────────────────────

/// The upload is a private track with title, description, tags, the audio
/// and the show cover; the result lands on the show and in its playlist.
#[tokio::test]
async fn upload_sends_a_private_track_and_stores_it() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = show_with_recording(&state, &r2).await;
    put_in_show(&state, id, "Night Shift").await;
    add_artist(&state, id, "Nova", None, None).await;
    r2.insert(&state, &format!("shows/{id}/cover.png"), b"cover");

    let result = upload_track(&state, id).await.unwrap();
    assert!(result.success);
    assert_eq!(result.track_id.as_deref(), Some("555"));
    // A private track opens only with its secret link.
    assert_eq!(
        result.track_url.as_deref(),
        Some("https://soundcloud.com/radio-moafunk/new/s-Secret1")
    );

    let upload = fake.call("POST /tracks");
    assert_eq!(upload.auth.as_deref(), Some("OAuth static-token"));
    assert_eq!(
        upload.body,
        json!({
            "track[title]": "Late Night — Nova",
            // An artist without socials leaves the blank separator.
            "track[description]": "Show bio\n\n",
            "track[sharing]": "private",
            "track[tag_list]": "moafunk radio live",
            "track[asset_data]": {"file": "set.mp3", "len": 9},
            "track[artwork_data]": {"file": "cover.png", "len": 5},
        })
    );

    let stored = show(&state, id).await;
    assert_eq!(stored.soundcloud_track_id.as_deref(), Some("555"));
    assert_eq!(
        stored.soundcloud_url.as_deref(),
        Some("https://soundcloud.com/radio-moafunk/new/s-Secret1")
    );
    assert!(stored.soundcloud_uploaded_at.is_some());
    assert_eq!(stored.soundcloud_public, Some(false));
    // Which file went up.
    assert_eq!(
        (
            stored.soundcloud_source.as_deref(),
            stored.soundcloud_source_key.as_deref(),
            stored.soundcloud_edited
        ),
        (Some("own"), Some("shows/rec.mp3"), Some(false))
    );

    // A new playlist named like the Show, not the episode, holding the track.
    let create = fake.call("POST /playlists");
    assert_eq!(
        create.body,
        json!({"playlist": {
            "title": "Night Shift",
            "sharing": "private",
            "tracks": [{"urn": "soundcloud:tracks:555"}]
        }})
    );
    assert_eq!(
        fake.playlists.lock().unwrap().clone(),
        vec![(900, "Night Shift".to_string(), vec![555])]
    );
}

/// Without a manual recording, a part's finalized mp3 wins over its streamed
/// archive; the archive comes from the shows bucket.
#[tokio::test]
async fn upload_source_order() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = add_show(&state, "Late Night", None).await;

    let err = upload_track(&state, id).await.unwrap_err().to_string();
    assert!(err.contains("Show has no recording to upload"), "{err}");

    sqlx::query(
        "INSERT INTO recording_versions (show_id, version, status, archive_key) \
         VALUES (?, 'v1', 'raw', 'archive/v1.mp3')",
    )
    .bind(id)
    .execute(&state.db)
    .await
    .unwrap();
    r2.objects.lock().unwrap().insert(
        format!("{}/archive/v1.mp3", state.config.r2_shows_bucket_name),
        b"archived".to_vec(),
    );
    upload_track(&state, id).await.unwrap();
    assert_eq!(
        fake.call("POST /tracks").body["track[asset_data]"],
        json!({"file": "v1.mp3", "len": 8})
    );
    // No cover in R2: the upload goes out without artwork.
    assert!(fake
        .call("POST /tracks")
        .body
        .get("track[artwork_data]")
        .is_none());

    sqlx::query(
        "UPDATE recording_versions SET status = 'finalized', final_key = 'final/v1.mp3' \
         WHERE show_id = ?",
    )
    .bind(id)
    .execute(&state.db)
    .await
    .unwrap();
    r2.insert(&state, "final/v1.mp3", b"final");
    fake.calls.lock().unwrap().clear();
    upload_track(&state, id).await.unwrap();
    assert_eq!(
        fake.call("POST /tracks").body["track[asset_data]"],
        json!({"file": "v1.mp3", "len": 5})
    );
}

/// Two parts of a show recording go up as one track that holds both, joined
/// in time order. A failed part is left out.
#[tokio::test]
async fn two_parts_go_up_as_one_track() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = add_show(&state, "Late Night", None).await;
    let mp3 = ["-c:a", "libmp3lame", "-b:a", "128k"];
    let parts = [("v1", "raw", 3), ("v2", "failed", 2), ("v3", "raw", 2)];
    for (version, status, secs) in parts {
        let key = format!("shows/late-night-{version}.mp3");
        sqlx::query(
            "INSERT INTO recording_versions (show_id, version, status, archive_key, duration_ms) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(version)
        .bind(status)
        .bind(&key)
        .bind(secs * 1000)
        .execute(&state.db)
        .await
        .unwrap();
        let data = crate::recording_tests::tone(secs as u32, &mp3, "mp3").await;
        r2.objects
            .lock()
            .unwrap()
            .insert(format!("{}/{key}", state.config.r2_shows_bucket_name), data);
    }

    assert!(upload_track(&state, id).await.unwrap().success);
    let stored = show(&state, id).await;
    let key = stored.soundcloud_source_key.unwrap();
    assert!(
        key.starts_with(&format!("recordings/{id}/joined/")),
        "{key}"
    );
    let joined = r2.object(&state, &key).unwrap();
    // v1 + v3; the failed v2 is not in it.
    let secs = crate::recording_tests::seconds(&joined).await;
    assert!((secs - 5.0).abs() < 0.2, "{secs}");
    assert_eq!(
        fake.call("POST /tracks").body["track[asset_data]"],
        json!({"file": "v1.mp3", "len": joined.len()})
    );
}

/// Parts that cannot be joined send nothing: SoundCloud never gets one part
/// as the whole show.
#[tokio::test]
async fn parts_that_cannot_be_joined_upload_nothing() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = add_show(&state, "Late Night", None).await;
    for version in ["v1", "v2"] {
        let key = format!("final/{version}.mp3");
        sqlx::query(
            "INSERT INTO recording_versions (show_id, version, status, final_key) \
             VALUES (?, ?, 'finalized', ?)",
        )
        .bind(id)
        .bind(version)
        .bind(&key)
        .execute(&state.db)
        .await
        .unwrap();
        r2.insert(&state, &key, b"not audio");
    }
    let err = upload_track(&state, id).await.unwrap_err().to_string();
    assert!(err.contains("ffmpeg failed"), "{err}");
    assert!(fake.routes().is_empty(), "{:?}", fake.routes());
}

/// The auto-upload after a new part never touches a track the show has:
/// nothing deletes it by itself.
#[tokio::test]
async fn auto_upload_keeps_an_existing_track() {
    let (state, _temp, fake, r2) = setup(json!({ "soundcloud_auto_upload": true })).await;
    let id = show_with_take(&state, &r2).await;
    sqlx::query("UPDATE shows SET soundcloud_track_id = '111' WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();

    auto_upload_on_finalize(&state, id).await;
    assert!(fake.routes().is_empty(), "{:?}", fake.routes());
    assert_eq!(
        show(&state, id).await.soundcloud_track_id.as_deref(),
        Some("111")
    );
}

/// A rendered edit of the current recording goes up instead of it, named
/// after it; an edit of an older recording does not.
#[tokio::test]
async fn upload_prefers_the_edited_recording() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = show_with_recording(&state, &r2).await;
    sqlx::query(
        "INSERT INTO recording_edits (show_id, source, edit_json, status, edited_key, source_key) \
         VALUES (?, 'own', '{}', 'done', 'recordings/1/edited/a.mp3', 'shows/rec.mp3')",
    )
    .bind(id)
    .execute(&state.db)
    .await
    .unwrap();
    r2.insert(&state, "recordings/1/edited/a.mp3", b"edited!");
    upload_track(&state, id).await.unwrap();
    assert_eq!(
        fake.call("POST /tracks").body["track[asset_data]"],
        json!({"file": "set-edited.mp3", "len": 7})
    );
    let stored = show(&state, id).await;
    assert_eq!(
        (
            stored.soundcloud_source_key.as_deref(),
            stored.soundcloud_edited
        ),
        (Some("recordings/1/edited/a.mp3"), Some(true))
    );

    sqlx::query("UPDATE recording_edits SET source_key = 'shows/older.mp3' WHERE show_id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    fake.calls.lock().unwrap().clear();
    upload_track(&state, id).await.unwrap();
    assert_eq!(
        fake.call("POST /tracks").body["track[asset_data]"],
        json!({"file": "set.mp3", "len": 9})
    );
}

#[tokio::test]
async fn upload_errors() {
    let (state, _temp, fake, r2) = setup(json!({ "soundcloud_access_token": null })).await;
    let id = show_with_recording(&state, &r2).await;
    // No token: nothing is sent.
    assert!(upload_track(&state, id).await.is_err());
    assert!(fake.routes().is_empty());

    store_token(&state, "stored", None, None).await.unwrap();
    assert!(upload_track(&state, 999).await.is_err());

    // The recording is missing in R2.
    r2.objects.lock().unwrap().clear();
    assert!(upload_track(&state, id).await.is_err());
    assert!(fake.routes().is_empty());

    // SoundCloud refuses the upload: a failed result, the show is unchanged.
    r2.insert(&state, "shows/rec.mp3", b"recording");
    fake.fail("POST /tracks", 500);
    let result = upload_track(&state, id).await.unwrap();
    assert!(!result.success);
    assert_eq!(
        result.error.as_deref(),
        Some("SoundCloud API error (500 Internal Server Error): nope")
    );
    assert_eq!(
        fake.call("POST /tracks").auth.as_deref(),
        Some("OAuth stored")
    );
    assert_eq!(show(&state, id).await.soundcloud_track_id, None);
    assert!(!fake.routes().iter().any(|r| r.contains("playlists")));
}

/// A new recording replaces the show's track: delete the old one first. A
/// failed delete does not stop the new upload.
#[tokio::test]
async fn reupload_deletes_the_old_track_first() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = show_with_recording(&state, &r2).await;
    sqlx::query("UPDATE shows SET soundcloud_track_id = '111', soundcloud_public = 1, soundcloud_details_saved_at = datetime('now') WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    *fake.permalink.lock().unwrap() = None;

    upload_track(&state, id).await.unwrap();
    // A new track: the host checks its details again.
    assert!(!track_preview(&state, id).await.unwrap().unwrap().saved);
    let routes = fake.routes();
    assert_eq!(&routes[..2], &["DELETE /tracks/111", "POST /tracks"]);
    let stored = show(&state, id).await;
    assert_eq!(stored.soundcloud_track_id.as_deref(), Some("555"));
    // Without a permalink in the answer, the URL is built from the id.
    assert_eq!(
        stored.soundcloud_url.as_deref(),
        Some("https://soundcloud.com/radio-moafunk/555")
    );
    // The new track starts private.
    assert_eq!(stored.soundcloud_public, Some(false));

    sqlx::query("UPDATE shows SET soundcloud_track_id = '222' WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    fake.fail("DELETE /tracks/222", 500);
    assert!(upload_track(&state, id).await.unwrap().success);
}

// ── Playlists ───────────────────────────────────────────────────────────────

/// An existing playlist (title matched without case or spaces) gets the
/// union of its tracks and the new one; a track already in it is not sent.
#[tokio::test]
async fn upload_adds_the_track_to_the_show_playlist() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = show_with_recording(&state, &r2).await;
    put_in_show(&state, id, "Night Shift").await;
    fake.playlists.lock().unwrap().extend([
        (700, "Late Night".to_string(), vec![1]),
        (701, " night shift ".to_string(), vec![1, 2]),
    ]);

    upload_track(&state, id).await.unwrap();
    assert_eq!(
        fake.call("GET /me/playlists").auth.as_deref(),
        Some("OAuth static-token")
    );
    assert_eq!(
        fake.call("PUT /playlists/soundcloud:playlists:701").body,
        json!({"playlist": {"tracks": [
            {"urn": "soundcloud:tracks:1"},
            {"urn": "soundcloud:tracks:2"},
            {"urn": "soundcloud:tracks:555"}
        ]}})
    );
    assert!(!fake.routes().contains(&"POST /playlists".to_string()));
    assert_eq!(fake.playlists.lock().unwrap()[1].2, vec![1, 2, 555]);

    fake.calls.lock().unwrap().clear();
    upload_track(&state, id).await.unwrap();
    let routes = fake.routes();
    assert!(routes.contains(&"GET /playlists/soundcloud:playlists:701".to_string()));
    assert!(!routes.contains(&"PUT /playlists/soundcloud:playlists:701".to_string()));
}

/// A re-upload leaves one track per episode, also when SoundCloud did not
/// delete the old track.
#[tokio::test]
async fn reupload_replaces_the_track_in_the_playlist() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = show_with_recording(&state, &r2).await;
    put_in_show(&state, id, "Night Shift").await;
    sqlx::query("UPDATE shows SET soundcloud_track_id = '2' WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    fake.playlists
        .lock()
        .unwrap()
        .push((701, "Night Shift".to_string(), vec![1, 2, 3]));
    fake.fail("DELETE /tracks/2", 500);

    assert!(upload_track(&state, id).await.unwrap().success);
    assert_eq!(fake.playlists.lock().unwrap()[0].2, vec![1, 3, 555]);
}

/// Without a Show there is no name for a playlist: the track stands alone.
#[tokio::test]
async fn an_episode_without_a_show_gets_no_playlist() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = show_with_recording(&state, &r2).await;
    assert!(upload_track(&state, id).await.unwrap().success);
    assert!(!fake.routes().iter().any(|r| r.contains("playlists")));
}

/// Playlist objects may carry a URN, an id or both. A track with neither
/// stops the update: re-sending the list without it would drop it.
#[tokio::test]
async fn playlist_refs_read_urn_or_id() {
    let parse = |v: Value| serde_json::from_value::<ScRef>(v).unwrap();
    assert_eq!(
        parse(json!({"urn": "soundcloud:playlists:7", "id": 8})).urn("playlists"),
        Some("soundcloud:playlists:7".to_string())
    );
    assert_eq!(
        parse(json!({"id": 8})).urn("tracks"),
        Some("soundcloud:tracks:8".to_string())
    );
    assert_eq!(parse(json!({"kind": "track"})).urn("tracks"), None);

    let fake = FakeSoundCloud::serve().await;
    fake.playlists
        .lock()
        .unwrap()
        .push((5, "Late Night".to_string(), vec![1, -1]));
    let err = ensure_track_in_show_playlist("t", "Late Night", 555, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Playlist track without id or urn"), "{err}");
    assert!(!fake.routes().iter().any(|r| r.starts_with("PUT")));
    assert_eq!(fake.playlists.lock().unwrap()[0].2, vec![1, -1]);
}

/// The playlist step is best effort: the upload still counts.
#[tokio::test]
async fn playlist_errors_do_not_fail_the_upload() {
    let (state, _temp, fake, r2) = setup(json!({})).await;
    let id = show_with_recording(&state, &r2).await;
    put_in_show(&state, id, "Night Shift").await;
    fake.fail("GET /me/playlists", 500);
    assert!(upload_track(&state, id).await.unwrap().success);
    assert!(fake.routes().contains(&"GET /me/playlists".to_string()));
    assert_eq!(
        show(&state, id).await.soundcloud_track_id.as_deref(),
        Some("555")
    );

    // The helpers report each failing step.
    let client = reqwest::Client::new();
    let err = find_playlist_by_title(&client, "t", "x")
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("List playlists failed (500"), "{err}");
    fake.fail("POST /playlists", 403);
    let err = create_playlist(&client, "t", "x", "soundcloud:tracks:1")
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Create playlist failed (403"), "{err}");
    fake.playlists
        .lock()
        .unwrap()
        .push((5, "x".to_string(), vec![]));
    fake.fail("PUT /playlists/soundcloud:playlists:5", 422);
    let track = ["soundcloud:tracks:1".to_string()];
    let err = set_playlist_tracks(&client, "t", "soundcloud:playlists:5", &track)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Update playlist failed (422"), "{err}");
    fake.fail("GET /playlists/soundcloud:playlists:5", 404);
    assert!(
        get_playlist_track_ids(&client, "t", "soundcloud:playlists:5")
            .await
            .is_err()
    );
    // A track that is already gone counts as deleted.
    fake.fail("DELETE /tracks/9", 404);
    assert!(delete_track(&client, "t", "9").await.is_ok());
    fake.fail("DELETE /tracks/9", 403);
    assert!(delete_track(&client, "t", "9").await.is_err());
}

// ── Privacy and auto-upload ─────────────────────────────────────────────────

#[tokio::test]
async fn privacy_toggle_updates_the_track() {
    let (state, _temp, fake, _r2) = setup(json!({})).await;
    let id = add_show(&state, "Late Night", None).await;
    let err = set_track_privacy(&state, id, true)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("has not been uploaded"), "{err}");

    sqlx::query("UPDATE shows SET soundcloud_track_id = '555', soundcloud_url = 'u', soundcloud_public = 0 WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    let result = set_track_privacy(&state, id, true).await.unwrap();
    assert!(result.success);
    // Public: the plain link.
    let public = "https://soundcloud.com/radio-moafunk/t555";
    assert_eq!(result.track_url.as_deref(), Some(public));
    assert_eq!(
        fake.call("PUT /tracks/555").body,
        json!({"track": {"sharing": "public"}})
    );
    let stored = show(&state, id).await;
    assert_eq!(
        (stored.soundcloud_public, stored.soundcloud_url.as_deref()),
        (Some(true), Some(public))
    );

    // Private again: the secret link.
    let private = "https://soundcloud.com/radio-moafunk/t555/s-Secret1";
    let result = set_track_privacy(&state, id, false).await.unwrap();
    assert_eq!(result.track_url.as_deref(), Some(private));
    let stored = show(&state, id).await;
    assert_eq!(
        (stored.soundcloud_public, stored.soundcloud_url.as_deref()),
        (Some(false), Some(private))
    );
    set_track_privacy(&state, id, true).await.unwrap();

    fake.fail("PUT /tracks/555", 500);
    let result = set_track_privacy(&state, id, false).await.unwrap();
    assert!(!result.success);
    assert!(result.error.unwrap().contains("500"));
    assert_eq!(show(&state, id).await.soundcloud_public, Some(true));
}

/// Edit mode on the Recording tab: title, description, genre and tags go to
/// the track, and the track counts as saved.
#[tokio::test]
async fn track_details_go_to_soundcloud_and_count_as_saved() {
    let (state, _temp, fake, _r2) = setup(json!({})).await;
    let id = add_show(&state, "Late Night", None).await;
    let details = |title: &str| TrackDetails {
        title: title.to_string(),
        description: "Line 1\nLine 2\n\n".to_string(),
        genre: " House ".to_string(),
        tag_list: "moafunk \"deep house\" ".to_string(),
    };
    let err = set_track_details(&state, id, &details("New"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("has not been uploaded"), "{err}");

    sqlx::query("UPDATE shows SET soundcloud_track_id = '555' WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    let err = set_track_details(&state, id, &details("  "))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::BadRequest(_)), "{err}");
    assert!(!fake.routes().contains(&"PUT /tracks/555".to_string()));
    assert!(!track_preview(&state, id).await.unwrap().unwrap().saved);

    set_track_details(&state, id, &details("  Late Night #2  "))
        .await
        .unwrap();
    assert_eq!(
        fake.call("PUT /tracks/555").body,
        json!({"track": {
            "title": "Late Night #2",
            "description": "Line 1\nLine 2",
            "genre": "House",
            "tag_list": "moafunk \"deep house\""
        }})
    );
    assert!(track_preview(&state, id).await.unwrap().unwrap().saved);

    // Refused: an error, and nothing else changes.
    sqlx::query("UPDATE shows SET soundcloud_details_saved_at = NULL WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    fake.fail("PUT /tracks/555", 422);
    let err = set_track_details(&state, id, &details("Late Night"))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::ServiceUnavailable(_)), "{err}");
    assert!(err.to_string().contains("422"), "{err}");
    assert!(!track_preview(&state, id).await.unwrap().unwrap().saved);
}

/// Replace image on the Recording tab: only the track's cover changes.
#[tokio::test]
async fn track_artwork_goes_to_soundcloud() {
    let (state, _temp, fake, _r2) = setup(json!({})).await;
    let id = add_show(&state, "Late Night", None).await;
    let err = set_track_artwork(&state, id, vec![1, 2, 3], "image/png")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("has not been uploaded"), "{err}");

    sqlx::query("UPDATE shows SET soundcloud_track_id = '555' WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    let err = set_track_artwork(&state, id, vec![1, 2, 3], "image/gif")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::BadRequest(_)), "{err}");
    let err = set_track_artwork(&state, id, vec![], "image/jpeg")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::BadRequest(_)), "{err}");
    assert!(!fake.routes().contains(&"PUT /tracks/555".to_string()));

    let artwork = set_track_artwork(&state, id, vec![1, 2, 3], "image/jpeg")
        .await
        .unwrap();
    assert_eq!(
        artwork.as_deref(),
        Some("https://i1.sndcdn.com/artworks-555-new-t500x500.jpg")
    );
    assert_eq!(
        fake.call("PUT /tracks/555").body,
        json!({"track[artwork_data]": {"file": "cover.jpg", "len": 3}})
    );

    fake.fail("PUT /tracks/555", 403);
    let err = set_track_artwork(&state, id, vec![1], "image/png")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("403"), "{err}");
}

/// The preview shows the track as SoundCloud has it: the big cover and the
/// link that opens it.
#[tokio::test]
async fn track_preview_reads_the_track_from_soundcloud() {
    let (state, _temp, fake, _r2) = setup(json!({})).await;
    let id = add_show(&state, "Late Night", None).await;
    assert!(track_preview(&state, id).await.unwrap().is_none());

    sqlx::query("UPDATE shows SET soundcloud_track_id = '555' WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    let preview = track_preview(&state, id).await.unwrap().unwrap();
    assert_eq!(preview.title.as_deref(), Some("Track 555"));
    assert_eq!(preview.description.as_deref(), Some("Bio\nLinks"));
    assert_eq!(preview.genre.as_deref(), Some("House"));
    assert_eq!(
        preview.tag_list.as_deref(),
        Some("moafunk radio \"deep house\"")
    );
    assert!(!preview.saved);
    assert_eq!(
        preview.artwork_url.as_deref(),
        Some("https://i1.sndcdn.com/artworks-555-t500x500.jpg")
    );
    assert_eq!(
        preview.link.as_deref(),
        Some("https://soundcloud.com/radio-moafunk/t555/s-Secret1")
    );
    assert!(!preview.public);
    fake.public.lock().unwrap().push(555);
    let preview = track_preview(&state, id).await.unwrap().unwrap();
    assert!(preview.public);
    assert_eq!(
        preview.link.as_deref(),
        Some("https://soundcloud.com/radio-moafunk/t555")
    );

    fake.fail("GET /tracks/555", 500);
    let err = track_preview(&state, id).await.unwrap_err();
    assert!(matches!(err, AppError::ServiceUnavailable(_)), "{err}");
}

/// The booking stays; the announcement tick unsets it only if the track is
/// still private at the booked time.
#[tokio::test]
async fn back_to_private_keeps_the_booked_post_time() {
    let (state, _temp, _fake, _r2) = setup(json!({})).await;
    let id = add_show(&state, "Late Night", None).await;
    sqlx::query("UPDATE shows SET soundcloud_track_id = '555', soundcloud_public = 1 WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO announcements (show_id, slot, state, scheduled_at) \
         VALUES (?, 'post', 'scheduled', '2026-11-22T17:00:00Z'), (?, 'pre', 'scheduled', '2026-11-20T17:00:00Z')",
    )
    .bind(id)
    .bind(id)
    .execute(&state.db)
    .await
    .unwrap();

    assert!(set_track_privacy(&state, id, false).await.unwrap().success);
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT slot, state, scheduled_at FROM announcements WHERE show_id = ? ORDER BY slot",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            (
                "post".into(),
                "scheduled".into(),
                Some("2026-11-22T17:00:00Z".into())
            ),
            (
                "pre".into(),
                "scheduled".into(),
                Some("2026-11-20T17:00:00Z".into())
            ),
        ]
    );
}

#[tokio::test]
async fn a_track_made_public_on_soundcloud_is_marked_for_an_unsent_post() {
    let (state, _temp, fake, _r2) = setup(json!({})).await;
    let waiting = add_show(&state, "Late Night", None).await;
    let no_post = add_show(&state, "Early Bird", None).await;
    for (id, track) in [(waiting, "555"), (no_post, "556")] {
        sqlx::query("UPDATE shows SET soundcloud_track_id = ?, soundcloud_public = 0 WHERE id = ?")
            .bind(track)
            .bind(id)
            .execute(&state.db)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO announcements (show_id, slot, state) VALUES (?, 'post', 'waiting_soundcloud')",
    )
    .bind(waiting)
    .execute(&state.db)
    .await
    .unwrap();

    // Still private on SoundCloud: nothing changes.
    assert!(sync_public_tracks(&state).await.unwrap().is_empty());
    assert_eq!(
        fake.routes(),
        ["GET /tracks/555"],
        "only episodes with a waiting post"
    );
    assert_eq!(
        fake.call("GET /tracks/555").auth.as_deref(),
        Some("OAuth static-token")
    );

    fake.public.lock().unwrap().extend([555, 556]);
    assert_eq!(sync_public_tracks(&state).await.unwrap(), [waiting]);
    let stored = show(&state, waiting).await;
    assert_eq!(stored.soundcloud_public, Some(true));
    assert_eq!(
        stored.soundcloud_url.as_deref(),
        Some("https://soundcloud.com/radio-moafunk/t555"),
        "public: the plain link"
    );
    assert_eq!(show(&state, no_post).await.soundcloud_public, Some(false));

    // Marked public: not asked again.
    fake.calls.lock().unwrap().clear();
    assert!(sync_public_tracks(&state).await.unwrap().is_empty());
    assert!(fake.routes().is_empty());

    // A failed check leaves the track private and asks again next time.
    sqlx::query("UPDATE shows SET soundcloud_public = 0 WHERE id = ?")
        .bind(waiting)
        .execute(&state.db)
        .await
        .unwrap();
    fake.fail("GET /tracks/555", 500);
    assert!(sync_public_tracks(&state).await.unwrap().is_empty());
    assert_eq!(show(&state, waiting).await.soundcloud_public, Some(false));
}

/// SoundCloud sends the secret link with `?utm_…` as the permalink. The
/// stored link has no query and the token only once.
#[test]
fn link_drops_the_query_and_adds_the_token_once() {
    let track = |permalink: &str, token: Option<&str>| SoundCloudTrack {
        id: 1,
        permalink_url: Some(permalink.to_string()),
        sharing: Some("private".to_string()),
        secret_token: token.map(str::to_string),
        title: None,
        description: None,
        genre: None,
        tag_list: None,
        artwork_url: None,
    };
    let secret = "https://soundcloud.com/moafunk-test/e2e/s-Ab1";
    let tracked =
        format!("{secret}?utm_medium=api&utm_campaign=social_sharing&utm_source=id_318014");
    assert_eq!(track(&tracked, None).link().as_deref(), Some(secret));
    assert_eq!(
        track(&tracked, Some("s-Ab1")).link().as_deref(),
        Some(secret)
    );
    let plain = "https://soundcloud.com/moafunk-test/e2e?utm_medium=api";
    assert_eq!(track(plain, Some("s-Ab1")).link().as_deref(), Some(secret));
}

/// Private tracks stored with a plain link get their secret link once.
#[tokio::test]
async fn private_tracks_get_their_secret_link_once() {
    let (state, _temp, fake, _r2) = setup(json!({})).await;
    let plain = add_show(&state, "Late Night", None).await;
    let secret = add_show(&state, "Early Bird", None).await;
    let public = add_show(&state, "Noon", None).await;
    let gone = add_show(&state, "Gone", None).await;
    for (id, track, url, is_public) in [
        (plain, "555", "https://soundcloud.com/radio-moafunk/t555", 0),
        (
            secret,
            "556",
            "https://soundcloud.com/radio-moafunk/t556/s-Old",
            0,
        ),
        (
            public,
            "557",
            "https://soundcloud.com/radio-moafunk/t557",
            1,
        ),
        (gone, "558", "https://soundcloud.com/radio-moafunk/t558", 0),
    ] {
        sqlx::query(
            "UPDATE shows SET soundcloud_track_id = ?, soundcloud_url = ?, soundcloud_public = ? WHERE id = ?",
        )
        .bind(track)
        .bind(url)
        .bind(is_public)
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    }
    fake.fail("GET /tracks/558", 404);

    assert_eq!(repair_private_links(&state).await.unwrap(), [plain]);
    assert_eq!(fake.routes(), ["GET /tracks/555", "GET /tracks/558"]);
    let url = |id| {
        let state = state.clone();
        async move { show(&state, id).await.soundcloud_url.unwrap() }
    };
    assert_eq!(
        url(plain).await,
        "https://soundcloud.com/radio-moafunk/t555/s-Secret1"
    );
    assert_eq!(
        url(secret).await,
        "https://soundcloud.com/radio-moafunk/t556/s-Old"
    );
    assert_eq!(url(gone).await, "https://soundcloud.com/radio-moafunk/t558");

    // Fixed: not asked again.
    fake.calls.lock().unwrap().clear();
    repair_private_links(&state).await.unwrap();
    assert_eq!(fake.routes(), ["GET /tracks/558"]);
}

#[tokio::test]
async fn auto_upload_runs_only_when_switched_on() {
    let (state, _temp, fake, r2) = setup(json!({ "soundcloud_auto_upload": false })).await;
    let id = show_with_take(&state, &r2).await;
    auto_upload_on_finalize(&state, id).await;
    assert!(fake.routes().is_empty());

    let (state, _temp, fake, r2) = setup(json!({ "soundcloud_auto_upload": true })).await;
    // A new take leaves a picked own file alone.
    let own = show_with_recording(&state, &r2).await;
    auto_upload_on_finalize(&state, own).await;
    assert!(fake.routes().is_empty());

    let id = show_with_take(&state, &r2).await;
    auto_upload_on_finalize(&state, 999).await;
    assert!(fake.routes().is_empty());
    auto_upload_on_finalize(&state, id).await;
    assert!(fake.routes().contains(&"POST /tracks".to_string()));
    let stored = show(&state, id).await;
    assert_eq!(stored.soundcloud_track_id.as_deref(), Some("555"));
    assert_eq!(
        (
            stored.soundcloud_source.as_deref(),
            stored.soundcloud_source_key.as_deref()
        ),
        (Some("show"), Some("final/v1.mp3"))
    );
}

/// Show 66 (12.12.2026): part 1 was saved after the grace while the host was
/// on air again, and SoundCloud got only part 1. Now the part waits; the last
/// part uploads the whole show.
#[tokio::test]
async fn auto_upload_waits_while_the_show_is_on_air_again() {
    let (state, _temp, fake, r2) = setup(json!({ "soundcloud_auto_upload": true })).await;
    let id = show_with_take(&state, &r2).await;
    let other = show_with_take(&state, &r2).await;

    state.stream_state.lock().await.note_dropped_show(id);
    auto_upload_on_finalize(&state, id).await;
    assert!(fake.routes().is_empty(), "{:?}", fake.routes());
    assert!(show(&state, id).await.soundcloud_track_id.is_none());

    // Another show on air holds nothing back.
    auto_upload_on_finalize(&state, other).await;
    assert!(fake.routes().contains(&"POST /tracks".to_string()));
}

/// A show with a break: all of it is in the show recording, but the host picks
/// first. A recording that an admin finalized goes up like before.
#[tokio::test]
async fn auto_upload_waits_for_the_pick_after_a_break() {
    let (state, _temp, fake, r2) = setup(json!({ "soundcloud_auto_upload": true })).await;
    let id = show_with_take(&state, &r2).await;
    for (first, start) in [(0, "14:00:00"), (12, "14:02:00")] {
        sqlx::query(
            "INSERT INTO recording_parts (show_id, version, first_segment, started_at, \
                 duration_ms, key, size_bytes) VALUES (?, 'v1', ?, ?, 61000, ?, 1)",
        )
        .bind(id)
        .bind(first)
        .bind(format!("2026-06-01T{start}.000Z"))
        .bind(format!("recordings/{id}/parts/v1_{first:05}.ts"))
        .execute(&state.db)
        .await
        .unwrap();
    }
    let status = |sql: &'static str| sqlx::query(sql).bind(id).execute(&state.db);
    status(
        "UPDATE recording_versions SET status = 'raw', archive_key = 'v1.mp3', \
         final_key = NULL, duration_ms = 122000 WHERE show_id = ?",
    )
    .await
    .unwrap();
    auto_upload_on_finalize(&state, id).await;
    assert!(fake.routes().is_empty(), "{:?}", fake.routes());

    status(
        "UPDATE recording_versions SET status = 'finalized', final_key = 'final/v1.mp3' \
         WHERE show_id = ?",
    )
    .await
    .unwrap();
    auto_upload_on_finalize(&state, id).await;
    assert!(fake.routes().contains(&"POST /tracks".to_string()));
}

/// SoundCloud turned off by an admin: uploads and privacy changes are refused,
/// auto-upload is skipped, and nothing reaches SoundCloud.
#[tokio::test]
async fn turned_off_refuses_every_write() {
    let (state, _temp, fake, r2) = setup(json!({ "soundcloud_auto_upload": true })).await;
    let id = show_with_take(&state, &r2).await;
    crate::db::set_setting(&state.db, crate::db::SOUNDCLOUD_ENABLED, "false")
        .await
        .unwrap();

    let err = upload_track(&state, id).await.unwrap_err();
    assert!(
        matches!(err, AppError::ServiceUnavailable(ref m) if m == "SoundCloud is temporarily not available."),
        "{err}"
    );
    assert!(matches!(
        set_track_privacy(&state, id, true).await,
        Err(AppError::ServiceUnavailable(_))
    ));
    let details = TrackDetails {
        title: "Title".to_string(),
        description: String::new(),
        genre: String::new(),
        tag_list: String::new(),
    };
    assert!(matches!(
        set_track_details(&state, id, &details).await,
        Err(AppError::ServiceUnavailable(_))
    ));
    assert!(matches!(
        set_track_artwork(&state, id, vec![1], "image/png").await,
        Err(AppError::ServiceUnavailable(_))
    ));
    auto_upload_on_finalize(&state, id).await;
    assert!(fake.calls.lock().unwrap().is_empty(), "{:?}", fake.routes());

    // Back on: the upload goes through.
    crate::db::set_setting(&state.db, crate::db::SOUNDCLOUD_ENABLED, "true")
        .await
        .unwrap();
    assert!(upload_track(&state, id).await.unwrap().success);
}

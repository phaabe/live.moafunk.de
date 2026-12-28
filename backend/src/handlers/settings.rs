use std::{collections::BTreeMap, sync::Arc};

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::{auth, db, playlists, telegram_notify, AppError, AppState, Result};

/// The Moafunkbot switches on the Config page.
#[derive(Serialize)]
pub struct NotificationSettingsResponse {
    /// Technical alerts: bot messages to the admin group.
    pub enabled: bool,
    /// The live chat between the Telegram live chat group and On Air.
    pub live_chat: bool,
    /// The on-air message to the Moafunk channel.
    pub onair_message: bool,
}

/// Each field is optional, so one switch never resets another.
#[derive(Deserialize)]
pub struct UpdateNotificationSettings {
    pub enabled: Option<bool>,
    pub live_chat: Option<bool>,
    pub onair_message: Option<bool>,
}

async fn load_notifications(state: &AppState) -> NotificationSettingsResponse {
    NotificationSettingsResponse {
        enabled: db::is_notifications_enabled(&state.db).await,
        live_chat: db::is_service_enabled(&state.db, db::TELEGRAM_LIVE_CHAT_ENABLED).await,
        onair_message: db::is_service_enabled(&state.db, db::TELEGRAM_ONAIR_ENABLED).await,
    }
}

/// GET /api/settings/notifications — returns the Moafunkbot switches.
///
/// Requires admin or superadmin role.
pub async fn get_notifications(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;

    if !user.role_enum().can_access_admin() {
        return Err(AppError::Forbidden("Admin access required".to_string()));
    }

    Ok(Json(load_notifications(&state).await))
}

/// PUT /api/settings/notifications — sets the Moafunkbot switches it is given.
///
/// Requires admin or superadmin role.
pub async fn set_notifications(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<UpdateNotificationSettings>,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;

    if !user.role_enum().can_access_admin() {
        return Err(AppError::Forbidden("Admin access required".to_string()));
    }

    for (key, name, on) in [
        ("notifications_enabled", "Notifications", req.enabled),
        (db::TELEGRAM_LIVE_CHAT_ENABLED, "Live chat", req.live_chat),
        (
            db::TELEGRAM_ONAIR_ENABLED,
            "On-air message",
            req.onair_message,
        ),
    ] {
        let Some(on) = on else { continue };
        let value = if on { "true" } else { "false" };
        db::set_setting(&state.db, key, value)
            .await
            .map_err(AppError::Database)?;

        tracing::info!(
            user = %user.username,
            switch = name,
            enabled = on,
            "Notification toggle updated"
        );

        // Always report via Telegram (bypasses the guard so "disabled" messages still send)
        let emoji = if on { "🔔" } else { "🔕" };
        let status = if on { "ENABLED" } else { "DISABLED" };
        let msg = format!("{emoji} {name} {status} by {user}", user = user.username);
        telegram_notify::notify_unconditional(&state, &msg).await;
    }

    Ok(Json(load_notifications(&state).await))
}

/// The admin switches for the outside services. Off means hosts see
/// "temporarily not available" and every post or upload there is refused.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceSettings {
    pub soundcloud: bool,
    pub instagram: bool,
    /// Off hides the playlists and stops AzuraCast. Missing: this server has
    /// none, or a change that leaves them as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlists: Option<bool>,
}

pub async fn load_services(state: &AppState) -> ServiceSettings {
    ServiceSettings {
        soundcloud: db::is_service_enabled(&state.db, db::SOUNDCLOUD_ENABLED).await,
        instagram: db::is_service_enabled(&state.db, db::INSTAGRAM_ENABLED).await,
        playlists: playlists::switched_on(state),
    }
}

/// GET /api/settings/services — any signed-in user; hosts need it to show
/// "temporarily not available".
pub async fn get_services(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    Ok(Json(load_services(&state).await))
}

/// PUT /api/settings/services — admin only; sets the switches.
pub async fn set_services(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<ServiceSettings>,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    if !user.role_enum().can_access_admin() {
        return Err(AppError::Forbidden("Admin access required".to_string()));
    }

    let before = load_services(&state).await;
    for (key, on) in [
        (db::SOUNDCLOUD_ENABLED, req.soundcloud),
        (db::INSTAGRAM_ENABLED, req.instagram),
    ] {
        db::set_setting(&state.db, key, if on { "true" } else { "false" })
            .await
            .map_err(AppError::Database)?;
    }
    if let Some(on) = req.playlists {
        playlists::switch(&state, on).await?;
    }

    let after = load_services(&state).await;
    for (name, was, now) in [
        ("SoundCloud", before.soundcloud, after.soundcloud),
        ("Instagram", before.instagram, after.instagram),
        (
            "Playlists",
            before.playlists != Some(false),
            after.playlists != Some(false),
        ),
    ] {
        if was != now {
            let status = if now { "turned ON" } else { "turned OFF" };
            tracing::info!(user = %user.username, service = name, on = now, "Service switch changed");
            let msg = format!("{name} {status} by {}", user.username);
            telegram_notify::notify_unconditional(&state, &msg).await;
        }
    }

    Ok(Json(after))
}

/// Admin edits of the page help tours, stored as one JSON value. The default
/// texts live in the app (`tour/tours.ts`); this only holds what an admin
/// changed. Tours are keyed like the app keys them (route name or
/// `<route>:<variant>`), steps by their target (`intro` for the first box).
const TOUR_TEXTS: &str = "tour_texts";
const MAX_TITLE: usize = 200;
const MAX_TEXT: usize = 1000;
/// Caps the stored value: unknown tour or step keys are kept, so this bounds them too.
const MAX_TOUR_TEXTS_BYTES: usize = 256 * 1024;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct StepText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Inactive: the tour skips this step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct TourText {
    /// Inactive: the page has no tour and no "?".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub steps: BTreeMap<String, StepText>,
}

pub type TourTexts = BTreeMap<String, TourText>;

/// Stored admin edits (tour texts, start message). Missing or unreadable means
/// none: the app shows its defaults.
async fn load_edits<T: DeserializeOwned + Default>(state: &AppState, key: &str) -> T {
    match db::get_setting(&state.db, key).await {
        Ok(Some(raw)) => serde_json::from_str(&raw).unwrap_or_else(|e| {
            tracing::warn!(key, error = %e, "Stored edits unreadable, using defaults");
            T::default()
        }),
        Ok(None) => T::default(),
        Err(e) => {
            tracing::warn!(key, error = %e, "Edits not loaded, using defaults");
            T::default()
        }
    }
}

async fn load_tour_texts(state: &AppState) -> TourTexts {
    load_edits(state, TOUR_TEXTS).await
}

/// GET /api/settings/tours — any signed-in user; the tours use it.
pub async fn get_tour_texts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    Ok(Json(load_tour_texts(&state).await))
}

/// PUT /api/settings/tours — admin only; replaces all edits.
pub async fn set_tour_texts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<TourTexts>,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    if !user.role_enum().can_access_admin() {
        return Err(AppError::Forbidden("Admin access required".to_string()));
    }

    for (tour, t) in &req {
        for (step, s) in &t.steps {
            let long = |v: &Option<String>, max: usize| {
                v.as_ref().is_some_and(|v| v.chars().count() > max)
            };
            if long(&s.title, MAX_TITLE) || long(&s.text, MAX_TEXT) {
                return Err(AppError::BadRequest(format!(
                    "{tour} / {step}: title max {MAX_TITLE}, text max {MAX_TEXT} characters"
                )));
            }
        }
    }
    let raw =
        serde_json::to_string(&req).map_err(|e| AppError::Internal(format!("tour texts: {e}")))?;
    if raw.len() > MAX_TOUR_TEXTS_BYTES {
        return Err(AppError::BadRequest("Tour texts too long".to_string()));
    }
    db::set_setting(&state.db, TOUR_TEXTS, &raw)
        .await
        .map_err(AppError::Database)?;
    tracing::info!(user = %user.username, tours = req.len(), "Tour texts updated");

    Ok(Json(load_tour_texts(&state).await))
}

/// The app's tour keys are short (`show-detail:soundcheck`); these bound what a caller can store.
const MAX_TOUR_KEY: usize = 100;
const MAX_SEEN_KEYS: usize = 100;

/// GET /api/tours/seen — the help tours the signed-in user opened once.
pub async fn get_tours_seen(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    let keys: Vec<String> =
        sqlx::query_scalar("SELECT tour_key FROM tour_seen WHERE user_id = ? ORDER BY tour_key")
            .bind(user.id)
            .fetch_all(&state.db)
            .await?;
    Ok(Json(keys))
}

/// POST /api/tours/seen — adds tours to the signed-in user's seen list; known keys stay.
pub async fn mark_tours_seen(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(keys): Json<Vec<String>>,
) -> Result<StatusCode> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    if keys.len() > MAX_SEEN_KEYS
        || keys
            .iter()
            .any(|k| k.is_empty() || k.chars().count() > MAX_TOUR_KEY)
    {
        return Err(AppError::BadRequest(format!(
            "At most {MAX_SEEN_KEYS} tour keys of 1 to {MAX_TOUR_KEY} characters"
        )));
    }
    let mut tx = state.db.begin().await?;
    for key in &keys {
        sqlx::query("INSERT OR IGNORE INTO tour_seen (user_id, tour_key) VALUES (?, ?)")
            .bind(user.id)
            .bind(key)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /api/settings/tours/seen/:key — admin only: every user gets the
/// tour again on their next visit to its page.
pub async fn reset_tour_seen(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    if !user.role_enum().can_access_admin() {
        return Err(AppError::Forbidden("Admin access required".to_string()));
    }
    let reset = sqlx::query("DELETE FROM tour_seen WHERE tour_key = ?")
        .bind(&key)
        .execute(&state.db)
        .await?
        .rows_affected();
    tracing::info!(user = %user.username, tour = %key, reset, "Help tour shown again");
    Ok(Json(serde_json::json!({ "reset": reset })))
}

/// Admin edit of the start message: the box a host gets on their first
/// Dashboard visit. Only changes are stored; the default lives in the app
/// (`tour/tours.ts`).
const WELCOME_TEXT: &str = "welcome_text";
const MAX_EMOJI: usize = 16;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct WelcomeText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Raised by an admin: users who saw the box get it again on their next login.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub version: u32,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// GET /api/settings/welcome — any signed-in user; the start message uses it.
pub async fn get_welcome_text(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    Ok(Json(load_edits::<WelcomeText>(&state, WELCOME_TEXT).await))
}

/// PUT /api/settings/welcome — admin only; replaces the edit.
pub async fn set_welcome_text(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<WelcomeText>,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    if !user.role_enum().can_access_admin() {
        return Err(AppError::Forbidden("Admin access required".to_string()));
    }

    let long = |v: &Option<String>, max: usize| v.as_ref().is_some_and(|v| v.chars().count() > max);
    if long(&req.emoji, MAX_EMOJI) || long(&req.title, MAX_TITLE) || long(&req.text, MAX_TEXT) {
        return Err(AppError::BadRequest(format!(
            "Start message: emoji max {MAX_EMOJI}, title max {MAX_TITLE}, text max {MAX_TEXT} characters"
        )));
    }
    let raw = serde_json::to_string(&req)
        .map_err(|e| AppError::Internal(format!("welcome text: {e}")))?;
    db::set_setting(&state.db, WELCOME_TEXT, &raw)
        .await
        .map_err(AppError::Database)?;
    tracing::info!(user = %user.username, version = req.version, "Start message updated");

    Ok(Json(load_edits::<WelcomeText>(&state, WELCOME_TEXT).await))
}

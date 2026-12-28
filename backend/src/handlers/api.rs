//! JSON API handlers for the admin SPA
//!
//! These endpoints mirror the functionality of the template-based handlers
//! but return JSON responses for the Vue 3 admin panel.

use crate::{ai, auth, hosts, models, storage, telegram_notify, video, AppError, AppState, Result};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const MAX_ARTISTS_PER_SHOW: i64 = 4;

/// Derive the peaks JSON key from an audio file key.
/// Peaks are stored alongside the audio file with `.peaks.json` extension:
///   `artists/5/track1/ursi murps.mp3` → `artists/5/track1/ursi murps.peaks.json`
fn derive_peaks_key(audio_key: &str) -> String {
    if let Some((base, _ext)) = audio_key.rsplit_once('.') {
        format!("{}.peaks.json", base)
    } else {
        format!("{}.peaks.json", audio_key)
    }
}

// ============================================================================
// Auth API
// ============================================================================

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    username: String,
    password: String,
}

#[derive(Debug, Serialize)]
pub struct UserResponse {
    id: i64,
    username: String,
    role: String,
    artist_id: Option<i64>,
    artist_name: Option<String>,
    has_show: bool,
    must_change_password: bool,
    /// Show the one-time welcome form after the first password.
    welcome_pending: bool,
    /// The profile photo for the nav bar (#1117), see `thumbs::srcset`.
    photo_srcset: Option<String>,
    /// This server plays playlists when no show is live.
    playlists: bool,
}

#[derive(Debug, Serialize)]
pub struct LoginResponse {
    user: UserResponse,
    redirect_url: String,
}

pub async fn api_login(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LoginRequest>,
) -> Result<impl IntoResponse> {
    // Look up user by username
    let user: Option<models::User> = sqlx::query_as("SELECT * FROM users WHERE username = ?")
        .bind(&req.username)
        .fetch_optional(&state.db)
        .await?;

    let user = match user {
        Some(u) => u,
        None => {
            return Err(AppError::Unauthorized(
                "Invalid username or password".to_string(),
            ))
        }
    };

    // Verify password
    if !auth::verify_password(&req.password, &user.password_hash) {
        return Err(AppError::Unauthorized(
            "Invalid username or password".to_string(),
        ));
    }

    // Check if account is expired
    if user.is_expired() {
        return Err(AppError::Unauthorized(
            "Your account has expired. Please contact an administrator.".to_string(),
        ));
    }

    // Guests may only sign in on their show's date.
    if !user.is_login_allowed_today() {
        return Err(AppError::Unauthorized(
            "Guest login is only available on the day of the show.".to_string(),
        ));
    }

    // Create session
    let token = auth::create_session(&state, user.id).await?;
    super::hosts::mark_seen(&state, user.id).await;

    // Look up linked artist and show assignment for the user
    let artist_info: Option<(i64, String)> =
        sqlx::query_as("SELECT a.id, a.name FROM artists a WHERE a.user_id = ?")
            .bind(user.id)
            .fetch_optional(&state.db)
            .await?;

    let (artist_id, artist_name) = match &artist_info {
        Some((id, name)) => (Some(*id), Some(name.clone())),
        None => (None, None),
    };

    let has_show = if let Some((aid, _)) = &artist_info {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM artist_show_assignments WHERE artist_id = ?",
        )
        .bind(aid)
        .fetch_one(&state.db)
        .await
        .unwrap_or(0)
            > 0
    } else {
        false
    };

    // Determine redirect based on role
    let redirect_url = match user.role_enum() {
        models::UserRole::Host | models::UserRole::Guest => "/#/stream",
        models::UserRole::Admin | models::UserRole::Superadmin => "/#/artists",
    };

    let cookie = format!(
        "session={}; HttpOnly; Secure; SameSite=Strict; Max-Age={}; Path=/",
        token,
        60 * 60 * 24 * 7 // 7 days
    );

    let photo_srcset = super::profile::photo_srcset(&state, user.id).await?;
    let response = LoginResponse {
        user: UserResponse {
            playlists: crate::playlists::azuracast(&state).is_some(),
            photo_srcset,
            welcome_pending: user.welcome_open(),
            id: user.id,
            username: user.username,
            role: user.role,
            artist_id,
            artist_name,
            has_show,
            must_change_password: user.must_change_password,
        },
        redirect_url: redirect_url.to_string(),
    };

    Ok((
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(response),
    ))
}

pub async fn api_logout() -> impl IntoResponse {
    let cookie = "session=; HttpOnly; Secure; SameSite=Strict; Max-Age=0; Path=/";

    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie.to_string())],
        Json(serde_json::json!({ "success": true })),
    )
}

pub async fn api_me(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref()).await;

    match user {
        Some(u) => {
            super::hosts::mark_seen(&state, u.id).await;
            // Look up linked artist and show assignment
            let artist_info: Option<(i64, String)> =
                sqlx::query_as("SELECT a.id, a.name FROM artists a WHERE a.user_id = ?")
                    .bind(u.id)
                    .fetch_optional(&state.db)
                    .await?;

            let (artist_id, artist_name) = match &artist_info {
                Some((id, name)) => (Some(*id), Some(name.clone())),
                None => (None, None),
            };

            let has_show = if let Some((aid, _)) = &artist_info {
                sqlx::query_scalar::<_, i64>(
                    "SELECT COUNT(*) FROM artist_show_assignments WHERE artist_id = ?",
                )
                .bind(aid)
                .fetch_one(&state.db)
                .await
                .unwrap_or(0)
                    > 0
            } else {
                false
            };

            Ok(Json(UserResponse {
                playlists: crate::playlists::azuracast(&state).is_some(),
                photo_srcset: super::profile::photo_srcset(&state, u.id).await?,
                welcome_pending: u.welcome_open(),
                id: u.id,
                username: u.username,
                role: u.role,
                artist_id,
                artist_name,
                has_show,
                must_change_password: u.must_change_password,
            }))
        }
        None => Err(AppError::Unauthorized("Not authenticated".to_string())),
    }
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    current_password: String,
    new_password: String,
}

pub async fn api_change_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<ChangePasswordRequest>,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;

    // Check role permission
    if !user.role_enum().can_change_password() {
        return Err(AppError::Forbidden(
            "You don't have permission to change passwords".to_string(),
        ));
    }

    // Verify current password
    if !auth::verify_password(&req.current_password, &user.password_hash) {
        return Err(AppError::BadRequest(
            "Current password is incorrect".to_string(),
        ));
    }

    // Validate new password
    if req.new_password.len() < 8 {
        return Err(AppError::BadRequest(
            "New password must be at least 8 characters".to_string(),
        ));
    }

    // Hash and update password, clearing any forced-change flag
    let new_hash = auth::hash_password(&req.new_password)?;
    let mut tx = crate::recovery::begin(&state.db).await?;
    let current: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
        .bind(user.id)
        .fetch_one(&mut *tx)
        .await?;
    if current != user.password_hash {
        return Err(AppError::Conflict(
            "Your password changed. Please sign in again.".into(),
        ));
    }
    crate::recovery::update_password(&mut tx, user.id, &new_hash, false).await?;
    tx.commit().await.map_err(crate::recovery::database_error)?;

    Ok(Json(serde_json::json!({ "success": true })))
}

#[derive(Debug, Deserialize)]
pub struct SetInitialPasswordRequest {
    new_password: String,
}

/// Set a self-chosen password on first login, replacing the admin-generated
/// bootstrap password. Unlike `api_change_password`, this does not require the
/// current password — the session proves identity — but it is only usable while
/// `must_change_password` is set, so it cannot bypass verification afterwards.
pub async fn api_set_initial_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SetInitialPasswordRequest>,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;

    // Only usable while a forced password change is pending.
    if !user.must_change_password {
        return Err(AppError::Forbidden(
            "Password change is not required for this account".to_string(),
        ));
    }

    // Validate new password
    if req.new_password.len() < 8 {
        return Err(AppError::BadRequest(
            "New password must be at least 8 characters".to_string(),
        ));
    }

    // Hash and update password, clearing the forced-change flag
    let new_hash = auth::hash_password(&req.new_password)?;
    let mut tx = crate::recovery::begin(&state.db).await?;
    let still_required: bool =
        sqlx::query_scalar("SELECT must_change_password FROM users WHERE id = ?")
            .bind(user.id)
            .fetch_one(&mut *tx)
            .await?;
    if !still_required {
        return Err(AppError::Forbidden(
            "Password change is not required for this account".into(),
        ));
    }
    crate::recovery::update_password(&mut tx, user.id, &new_hash, false).await?;
    tx.commit().await.map_err(crate::recovery::database_error)?;

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Artists API
// ============================================================================

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ArtistListItem {
    pub id: i64,
    pub name: String,
    pub status: String,
    pub created_at: String,
    pub show_titles: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ArtistsListResponse {
    artists: Vec<ArtistListItem>,
    total: usize,
}

#[derive(Debug, Deserialize)]
pub struct ArtistsQuery {
    filter: Option<String>,
    sort: Option<String>,
    dir: Option<String>,
    /// When true, return only artists not linked to any user account
    unlinked: Option<bool>,
}

pub async fn api_artists_list(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<ArtistsQuery>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let assignment_filter = query
        .filter
        .filter(|s| !s.is_empty())
        .and_then(|s| match s.as_str() {
            "assigned" | "unassigned" => Some(s),
            _ => None,
        });

    let sort = query.sort.as_deref().unwrap_or("submitted");
    let dir = query.dir.as_deref().unwrap_or("desc");
    let dir = if dir.eq_ignore_ascii_case("asc") {
        "ASC"
    } else {
        "DESC"
    };
    let order_by = match sort {
        "name" => "a.name COLLATE NOCASE",
        "status" => "CASE WHEN asa.show_id IS NULL THEN 0 ELSE 1 END",
        "submitted" => "a.created_at",
        _ => "a.created_at",
    };

    let mut where_clauses: Vec<&str> = Vec::new();
    if let Some(af) = assignment_filter.as_deref() {
        match af {
            "assigned" => where_clauses.push("asa.show_id IS NOT NULL"),
            "unassigned" => where_clauses.push("asa.show_id IS NULL"),
            _ => {}
        }
    }
    if query.unlinked == Some(true) {
        where_clauses.push("a.user_id IS NULL");
    }

    let where_sql = if where_clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", where_clauses.join(" AND "))
    };

    let query_str = format!(
        r#"
        SELECT
            a.id,
            a.name,
            CASE WHEN asa.show_id IS NULL THEN 'unassigned' ELSE 'assigned' END AS status,
            a.created_at,
            group_concat(s.title, ', ') AS show_titles
        FROM artists a
        LEFT JOIN artist_show_assignments asa ON asa.artist_id = a.id
        LEFT JOIN shows s ON s.id = asa.show_id
        {}
        GROUP BY a.id
        ORDER BY {} {}, a.id DESC
        "#,
        where_sql, order_by, dir
    );

    let artists: Vec<ArtistListItem> = sqlx::query_as(&query_str).fetch_all(&state.db).await?;

    let total = artists.len();

    Ok(Json(ArtistsListResponse { artists, total }))
}

#[derive(Debug, Serialize)]
pub struct ShowBrief {
    id: i64,
    title: String,
    date: String,
    cover_url: Option<String>,
    /// Small copies of the cover, see `thumbs::srcset`.
    cover_srcset: Option<String>,
    cover_generated_at: Option<String>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct AvailableShow {
    id: i64,
    title: String,
    date: String,
    artists_left: i64,
}

#[derive(Debug, Serialize)]
pub struct ArtistDetailResponse {
    id: i64,
    name: String,
    pronouns: String,
    status: String,
    created_at: String,
    mentions: Option<String>,
    upcoming_events: Option<String>,
    music_description: Option<String>,
    ai_bio: Option<String>,
    instagram_caption: Option<String>,
    instagram_posted_at: Option<String>,
    soundcloud: Option<String>,
    instagram: Option<String>,
    bandcamp: Option<String>,
    spotify: Option<String>,
    other_social: Option<String>,
    track1_name: String,
    track2_name: String,
    file_urls: std::collections::HashMap<String, String>,
    shows: Vec<ShowBrief>,
    available_shows: Vec<AvailableShow>,
    active_overlay_preset_id: Option<i64>,
}

pub async fn api_artist_detail(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let artist: Option<models::Artist> = sqlx::query_as("SELECT * FROM artists WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;

    let artist = artist.ok_or_else(|| AppError::NotFound("Artist not found".to_string()))?;

    // Get shows for this artist
    let shows: Vec<models::Show> = sqlx::query_as(
        r#"
        SELECT s.* FROM shows s
        INNER JOIN artist_show_assignments asa ON s.id = asa.show_id
        WHERE asa.artist_id = ?
        ORDER BY s.date DESC
        "#,
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;

    // Generate presigned URLs for files
    let mut file_urls = std::collections::HashMap::new();
    let pic_key = artist
        .pic_overlay_key
        .as_ref()
        .or(artist.pic_cropped_key.as_ref())
        .or(artist.pic_key.as_ref());
    if let Some(key) = pic_key {
        if let Ok(url) = storage::get_presigned_url(&state, key, 3600).await {
            file_urls.insert("pic".to_string(), url);
            file_urls.insert("pic_srcset".to_string(), crate::thumbs::srcset(&state, key));
        }
    }
    // Expose the untouched original image separately (for overlay editor)
    if let Some(key) = &artist.pic_key {
        if let Ok(url) = storage::get_presigned_url(&state, key, 3600).await {
            file_urls.insert("pic_original".to_string(), url);
        }
    }
    if let Some(key) = &artist.voice_message_key {
        if let Ok(url) = storage::get_presigned_url(&state, key, 3600).await {
            file_urls.insert("voice".to_string(), url);
        }
        // Try to get peaks
        let peaks_key = derive_peaks_key(key);
        if let Ok(url) = storage::get_presigned_url(&state, &peaks_key, 3600).await {
            file_urls.insert("voice_peaks".to_string(), url);
        }
    }
    if let Some(key) = &artist.track1_key {
        if let Ok(url) = storage::get_presigned_url(&state, key, 3600).await {
            file_urls.insert("track1".to_string(), url);
        }
        // Try to get peaks
        let peaks_key = derive_peaks_key(key);
        if let Ok(url) = storage::get_presigned_url(&state, &peaks_key, 3600).await {
            file_urls.insert("track1_peaks".to_string(), url);
        }
    }
    if let Some(key) = &artist.track2_key {
        if let Ok(url) = storage::get_presigned_url(&state, key, 3600).await {
            file_urls.insert("track2".to_string(), url);
        }
        // Try to get peaks
        let peaks_key = derive_peaks_key(key);
        if let Ok(url) = storage::get_presigned_url(&state, &peaks_key, 3600).await {
            file_urls.insert("track2_peaks".to_string(), url);
        }
    }
    if let Some(key) = &artist.track1_video_key {
        if let Ok(url) = storage::get_presigned_url(&state, key, 3600).await {
            file_urls.insert("track1_video".to_string(), url);
        }
    }
    if let Some(key) = &artist.track2_video_key {
        if let Ok(url) = storage::get_presigned_url(&state, key, 3600).await {
            file_urls.insert("track2_video".to_string(), url);
        }
    }

    // Get available shows for assignment
    let available_shows: Vec<AvailableShow> = sqlx::query_as(
        r#"
        SELECT
            s.id,
            s.title,
            s.date,
            (? - COUNT(asa.artist_id)) AS artists_left
        FROM shows s
        LEFT JOIN artist_show_assignments asa ON asa.show_id = s.id
        WHERE s.date >= date('now')
          AND s.id NOT IN (
              SELECT show_id FROM artist_show_assignments WHERE artist_id = ?
          )
        GROUP BY s.id
        HAVING COUNT(asa.artist_id) < ?
        ORDER BY s.date ASC
        "#,
    )
    .bind(MAX_ARTISTS_PER_SHOW)
    .bind(id)
    .bind(MAX_ARTISTS_PER_SHOW)
    .fetch_all(&state.db)
    .await?;

    // Determine status
    let status = if shows.is_empty() {
        "unassigned".to_string()
    } else {
        "assigned".to_string()
    };

    Ok(Json(ArtistDetailResponse {
        id: artist.id,
        name: artist.name,
        pronouns: artist.pronouns,
        status,
        created_at: artist.created_at,
        mentions: artist.mentions,
        upcoming_events: artist.upcoming_events,
        music_description: artist.music_description,
        ai_bio: artist.ai_bio,
        instagram_caption: artist.instagram_caption,
        instagram_posted_at: artist.instagram_posted_at,
        soundcloud: artist.soundcloud,
        instagram: artist.instagram,
        bandcamp: artist.bandcamp,
        spotify: artist.spotify,
        other_social: artist.other_social,
        track1_name: artist.track1_name,
        track2_name: artist.track2_name,
        file_urls,
        shows: {
            let mut show_briefs = Vec::new();
            for s in shows {
                let cover_key = format!("shows/{}/cover.png", s.id);
                let cover_url = if s.cover_generated_at.is_some() {
                    storage::get_presigned_url(&state, &cover_key, 3600)
                        .await
                        .ok()
                } else {
                    None
                };
                let cover_srcset = cover_url
                    .as_ref()
                    .map(|_| crate::thumbs::srcset(&state, &cover_key));
                show_briefs.push(ShowBrief {
                    id: s.id,
                    title: s.title,
                    date: s.date,
                    cover_url,
                    cover_srcset,
                    cover_generated_at: s.cover_generated_at,
                });
            }
            show_briefs
        },
        available_shows,
        active_overlay_preset_id: artist.active_overlay_preset_id,
    }))
}

pub async fn api_delete_artist(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Delete artist (cascades to assignments)
    sqlx::query("DELETE FROM artists WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;

    Ok(Json(serde_json::json!({ "success": true })))
}

/// Manually regenerate waveform preview videos for an artist.
/// Runs synchronously so the admin can confirm success before previewing.
pub async fn api_generate_artist_videos(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Validate artist exists and has required assets
    let artist: models::Artist = sqlx::query_as("SELECT * FROM artists WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Artist {id} not found")))?;

    let has_image = artist.pic_overlay_key.is_some()
        || artist.pic_cropped_key.is_some()
        || artist.pic_key.is_some();
    let has_tracks = artist.track1_key.is_some() || artist.track2_key.is_some();

    if !has_image || !has_tracks {
        return Err(AppError::BadRequest(
            "Artist must have a picture and at least one track to generate videos".to_string(),
        ));
    }

    // Run synchronously — admin waits for completion
    video::generate_and_store_artist_videos(state.clone(), id).await?;

    // Reload artist to get new video keys
    let updated: models::Artist = sqlx::query_as("SELECT * FROM artists WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;

    Ok(Json(serde_json::json!({
        "success": true,
        "track1_video_key": updated.track1_video_key,
        "track2_video_key": updated.track2_video_key,
    })))
}

#[derive(Debug, Deserialize)]
pub struct AssignShowRequest {
    show_id: i64,
}

pub async fn api_assign_artist_to_show(
    State(state): State<Arc<AppState>>,
    Path(artist_id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<AssignShowRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Fetch artist name for notification
    let artist_name: String = sqlx::query_scalar("SELECT name FROM artists WHERE id = ?")
        .bind(artist_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Artist {artist_id} not found")))?;

    sqlx::query(
        "INSERT OR IGNORE INTO artist_show_assignments (artist_id, show_id, sort_order) \
         VALUES (?, ?, (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM artist_show_assignments WHERE show_id = ?))",
    )
    .bind(artist_id)
    .bind(req.show_id)
    .bind(req.show_id)
    .execute(&state.db)
    .await?;

    // Regenerate show cover image with the new artist
    let state_for_bio = state.clone();
    let show_id = req.show_id;
    schedule_cover_regeneration(state.clone(), req.show_id);

    // Generate AI show bio from assigned artists' bios (background)
    tokio::spawn(async move {
        if let Err(e) = ai::generate_and_store_show_bio(&state_for_bio, show_id).await {
            tracing::error!("Failed to generate show bio for show {}: {}", show_id, e);
        }
    });

    // Schedule Telegram notification (30-second debounced)
    telegram_notify::schedule_show_update_notification(
        &state,
        req.show_id,
        artist_name,
        telegram_notify::ShowUpdateAction::Added,
    );

    Ok(Json(serde_json::json!({ "success": true })))
}

pub async fn api_unassign_artist_from_show(
    State(state): State<Arc<AppState>>,
    Path((artist_id, show_id)): Path<(i64, i64)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Fetch artist name for notification
    let artist_name: String = sqlx::query_scalar("SELECT name FROM artists WHERE id = ?")
        .bind(artist_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Artist {artist_id} not found")))?;

    sqlx::query("DELETE FROM artist_show_assignments WHERE artist_id = ? AND show_id = ?")
        .bind(artist_id)
        .bind(show_id)
        .execute(&state.db)
        .await?;

    // Regenerate show cover image without the removed artist
    let state_for_bio = state.clone();
    schedule_cover_regeneration(state.clone(), show_id);

    // Regenerate AI show bio from remaining artists' bios (background)
    tokio::spawn(async move {
        if let Err(e) = ai::generate_and_store_show_bio(&state_for_bio, show_id).await {
            tracing::error!("Failed to generate show bio for show {}: {}", show_id, e);
        }
    });

    // Schedule Telegram notification (30-second debounced)
    telegram_notify::schedule_show_update_notification(
        &state,
        show_id,
        artist_name,
        telegram_notify::ShowUpdateAction::Removed,
    );

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Artist Active Overlay Preset
// ============================================================================

#[derive(Debug, Deserialize)]
pub struct SetActivePresetRequest {
    preset_id: Option<i64>,
}

pub async fn api_set_artist_active_preset(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<SetActivePresetRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Verify artist exists
    let artist_exists: bool = sqlx::query_scalar("SELECT COUNT(*) > 0 FROM artists WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    if !artist_exists {
        return Err(AppError::NotFound("Artist not found".to_string()));
    }

    // Validate preset exists if setting one
    if let Some(preset_id) = req.preset_id {
        let preset_exists: bool =
            sqlx::query_scalar("SELECT COUNT(*) > 0 FROM overlay_presets WHERE id = ?")
                .bind(preset_id)
                .fetch_one(&state.db)
                .await?;
        if !preset_exists {
            return Err(AppError::BadRequest("Overlay preset not found".to_string()));
        }
    }

    sqlx::query(
        "UPDATE artists SET active_overlay_preset_id = ?, updated_at = datetime('now') WHERE id = ?",
    )
    .bind(req.preset_id)
    .bind(id)
    .execute(&state.db)
    .await?;

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Artist Update API
// ============================================================================

#[derive(Debug, Deserialize)]
pub struct UpdateArtistDetailsRequest {
    mentions: Option<String>,
    upcoming_events: Option<String>,
    music_description: Option<String>,
    soundcloud: Option<String>,
    instagram: Option<String>,
    bandcamp: Option<String>,
    spotify: Option<String>,
    other_social: Option<String>,
}

pub async fn api_update_artist_details(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<UpdateArtistDetailsRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    sqlx::query(
        r#"
        UPDATE artists SET
            mentions = ?,
            upcoming_events = ?,
            music_description = ?,
            soundcloud = ?,
            instagram = ?,
            bandcamp = ?,
            spotify = ?,
            other_social = ?,
            updated_at = datetime('now')
        WHERE id = ?
        "#,
    )
    .bind(&req.mentions)
    .bind(&req.upcoming_events)
    .bind(&req.music_description)
    .bind(&req.soundcloud)
    .bind(&req.instagram)
    .bind(&req.bandcamp)
    .bind(&req.spotify)
    .bind(&req.other_social)
    .bind(id)
    .execute(&state.db)
    .await?;

    // Auto-generate AI bio when music_description is provided
    if req
        .music_description
        .as_ref()
        .is_some_and(|d| !d.is_empty())
    {
        let ai_state = state.clone();
        tokio::spawn(async move {
            match crate::ai::generate_and_store_artist_bio(&ai_state, id).await {
                Ok(bio) => tracing::info!(
                    id,
                    len = bio.len(),
                    "AI bio auto-generated on details update"
                ),
                Err(e) => tracing::error!(id, "Background AI bio generation failed: {e:#}"),
            }
        });
    }

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Artist AI Bio Generation
// ============================================================================

pub async fn api_generate_artist_bio(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let bio = crate::ai::generate_and_store_artist_bio(&state, id).await?;

    Ok(Json(serde_json::json!({ "success": true, "ai_bio": bio })))
}

// ============================================================================
// Show AI Bio Regeneration
// ============================================================================

pub async fn api_regenerate_show_bio(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let bio = crate::ai::generate_and_store_show_bio(&state, id).await?;

    Ok(Json(serde_json::json!({ "success": true, "ai_bio": bio })))
}

// ============================================================================
// Artist Instagram Caption Generation
// ============================================================================

pub async fn api_generate_instagram_caption(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let caption = crate::ai::generate_and_store_instagram_caption(&state, id).await?;

    Ok(Json(
        serde_json::json!({ "success": true, "instagram_caption": caption }),
    ))
}

// ============================================================================
// Artist Instagram Caption Update
// ============================================================================

pub async fn api_update_instagram_caption(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<serde_json::Value>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let caption = req["instagram_caption"]
        .as_str()
        .ok_or_else(|| AppError::BadRequest("instagram_caption is required".to_string()))?;

    sqlx::query(
        "UPDATE artists SET instagram_caption = ?, updated_at = datetime('now') WHERE id = ?",
    )
    .bind(caption)
    .bind(id)
    .execute(&state.db)
    .await?;

    Ok(Json(
        serde_json::json!({ "success": true, "instagram_caption": caption }),
    ))
}

// ============================================================================
// Artist Instagram Posting
// ============================================================================

pub async fn api_post_artist_to_instagram(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<InstagramPostRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let artist: models::Artist = sqlx::query_as("SELECT * FROM artists WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Artist not found".to_string()))?;

    // Check if already posted (unless force=true)
    if artist.instagram_posted_at.is_some() && !req.force {
        return Ok(Json(InstagramPostResponse {
            success: false,
            media_id: None,
            permalink: None,
            error: Some(
                "This artist was already posted to Instagram. Use force=true to post again."
                    .to_string(),
            ),
            already_posted: true,
        }));
    }

    // Post to Instagram
    let result = crate::instagram::post_artist_to_instagram(&state, &artist, &req.account).await?;

    if result.success {
        // Update instagram_posted_at timestamp
        sqlx::query("UPDATE artists SET instagram_posted_at = datetime('now'), updated_at = datetime('now') WHERE id = ?")
            .bind(id)
            .execute(&state.db)
            .await?;

        tracing::info!(
            "Posted artist {} to Instagram (account={}): {:?}",
            id,
            req.account,
            result.media_id
        );
    }

    Ok(Json(InstagramPostResponse {
        success: result.success,
        media_id: result.media_id,
        permalink: result.permalink,
        error: result.error,
        already_posted: false,
    }))
}

/// POST /api/artists/:id/telegram-preview — Send artist preview to Telegram
pub async fn api_send_artist_telegram_preview(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let artist: models::Artist = sqlx::query_as("SELECT * FROM artists WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Artist not found".to_string()))?;

    // Require instagram_caption
    if artist.instagram_caption.is_none() {
        return Err(AppError::BadRequest(
            "Artist has no Instagram caption. Generate one first.".to_string(),
        ));
    }

    crate::telegram_notify::send_artist_instagram_preview(&state, &artist)
        .await
        .map_err(|e| AppError::Internal(format!("Telegram preview failed: {e}")))?;

    Ok(Json(serde_json::json!({ "success": true })))
}

pub async fn api_update_artist_picture(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Get artist name for file naming
    let artist: Option<models::Artist> = sqlx::query_as("SELECT * FROM artists WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    let artist = artist.ok_or_else(|| AppError::NotFound("Artist not found".to_string()))?;

    let mut new_pic_key: Option<String> = None;
    let mut new_pic_cropped_key: Option<String> = None;
    let mut new_pic_overlay_key: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart field: {}", e)))?
    {
        let field_name = field.name().unwrap_or("").to_string();
        let filename = field.file_name().unwrap_or("image.jpg").to_string();
        let content_type = field.content_type().unwrap_or("image/jpeg").to_string();
        let data = field
            .bytes()
            .await
            .map_err(|e| AppError::BadRequest(format!("Failed to read file data: {}", e)))?;

        if data.is_empty() {
            continue;
        }

        match field_name.as_str() {
            "original" => {
                let key = storage::upload_file_named(
                    &state,
                    id,
                    "pic",
                    &artist.name,
                    &filename,
                    data.to_vec(),
                    &content_type,
                )
                .await?;
                new_pic_key = Some(key);
            }
            "cropped" => {
                let key = storage::upload_file_named(
                    &state,
                    id,
                    "pic-cropped",
                    &format!("{}-cropped", artist.name),
                    &filename,
                    data.to_vec(),
                    &content_type,
                )
                .await?;
                new_pic_cropped_key = Some(key);
            }
            "branded" => {
                let key = storage::upload_file_named(
                    &state,
                    id,
                    "pic-overlay",
                    &format!("{}-overlay", artist.name),
                    &filename,
                    data.to_vec(),
                    &content_type,
                )
                .await?;
                new_pic_overlay_key = Some(key);
            }
            _ => {}
        }
    }

    // Update database with all three keys
    if new_pic_key.is_some() || new_pic_cropped_key.is_some() || new_pic_overlay_key.is_some() {
        sqlx::query(
            r#"
            UPDATE artists SET
                pic_key = COALESCE(?, pic_key),
                pic_cropped_key = COALESCE(?, pic_cropped_key),
                pic_overlay_key = COALESCE(?, pic_overlay_key),
                updated_at = datetime('now')
            WHERE id = ?
            "#,
        )
        .bind(&new_pic_key)
        .bind(&new_pic_cropped_key)
        .bind(&new_pic_overlay_key)
        .bind(id)
        .execute(&state.db)
        .await?;

        // Regenerate waveform preview videos with the new picture
        let video_state = state.clone();
        tokio::spawn(async move {
            if let Err(e) = video::generate_and_store_artist_videos(video_state, id).await {
                tracing::error!(
                    artist_id = id,
                    "Video regeneration after picture update failed: {e:#}"
                );
            }
        });

        // Trigger backup workflow (fire-and-forget)
        super::backup_trigger::trigger_backup(&state.config, id, "profile-picture-update");
    }

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Overlay Presets API
// ============================================================================

#[derive(Debug, Deserialize)]
pub struct CreatePresetRequest {
    name: String,
    params: serde_json::Value,
    /// 'artist' or 'show' — defaults to 'artist' when omitted
    preset_type: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdatePresetRequest {
    name: Option<String>,
    params: Option<serde_json::Value>,
}

/// GET /api/overlay-presets?type=artist|show  (optional filter)
pub async fn api_list_overlay_presets(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(qs): Query<std::collections::HashMap<String, String>>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let presets: Vec<models::OverlayPreset> = if let Some(ptype) = qs.get("type") {
        sqlx::query_as("SELECT * FROM overlay_presets WHERE preset_type = ? ORDER BY name ASC")
            .bind(ptype)
            .fetch_all(&state.db)
            .await?
    } else {
        sqlx::query_as("SELECT * FROM overlay_presets ORDER BY name ASC")
            .fetch_all(&state.db)
            .await?
    };

    // Parse the params JSON string back into serde_json::Value for the response
    let items: Vec<serde_json::Value> = presets
        .iter()
        .map(|p| {
            let params_val: serde_json::Value =
                serde_json::from_str(&p.params).unwrap_or(serde_json::Value::Null);
            serde_json::json!({
                "id": p.id,
                "name": p.name,
                "params": params_val,
                "preset_type": p.preset_type,
                "created_at": p.created_at,
                "updated_at": p.updated_at,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({ "presets": items })))
}

pub async fn api_create_overlay_preset(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreatePresetRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    if req.name.trim().is_empty() {
        return Err(AppError::BadRequest("Preset name is required".to_string()));
    }

    let params_str = serde_json::to_string(&req.params)
        .map_err(|e| AppError::BadRequest(format!("Invalid params JSON: {}", e)))?;

    let preset_type = req.preset_type.as_deref().unwrap_or("artist");
    if preset_type != "artist" && preset_type != "show" {
        return Err(AppError::BadRequest(
            "preset_type must be 'artist' or 'show'".to_string(),
        ));
    }

    let result =
        sqlx::query("INSERT INTO overlay_presets (name, params, preset_type) VALUES (?, ?, ?)")
            .bind(req.name.trim())
            .bind(&params_str)
            .bind(preset_type)
            .execute(&state.db)
            .await
            .map_err(|e| match e {
                sqlx::Error::Database(ref db_err) if db_err.message().contains("UNIQUE") => {
                    AppError::BadRequest("A preset with that name already exists".to_string())
                }
                other => AppError::Database(other),
            })?;

    let id = result.last_insert_rowid();
    let params_val: serde_json::Value =
        serde_json::from_str(&params_str).unwrap_or(serde_json::Value::Null);

    // Fetch created_at/updated_at from DB
    let created: Option<models::OverlayPreset> =
        sqlx::query_as("SELECT * FROM overlay_presets WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let ts = created.as_ref();

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({
            "id": id,
            "name": req.name.trim(),
            "params": params_val,
            "preset_type": preset_type,
            "created_at": ts.map(|p| &p.created_at),
            "updated_at": ts.map(|p| &p.updated_at),
        })),
    ))
}

pub async fn api_update_overlay_preset(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<UpdatePresetRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Verify preset exists
    let existing: Option<models::OverlayPreset> =
        sqlx::query_as("SELECT * FROM overlay_presets WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let existing = existing.ok_or_else(|| AppError::NotFound("Preset not found".to_string()))?;

    let new_name = req
        .name
        .as_deref()
        .map(|n| n.trim())
        .unwrap_or(&existing.name);
    let new_params = match &req.params {
        Some(p) => serde_json::to_string(p)
            .map_err(|e| AppError::BadRequest(format!("Invalid params JSON: {}", e)))?,
        None => existing.params.clone(),
    };

    sqlx::query(
        "UPDATE overlay_presets SET name = ?, params = ?, updated_at = datetime('now') WHERE id = ?",
    )
    .bind(new_name)
    .bind(&new_params)
    .bind(id)
    .execute(&state.db)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(ref db_err) if db_err.message().contains("UNIQUE") => {
            AppError::BadRequest("A preset with that name already exists".to_string())
        }
        other => AppError::Database(other),
    })?;

    // Return the full updated preset
    let updated: Option<models::OverlayPreset> =
        sqlx::query_as("SELECT * FROM overlay_presets WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let updated =
        updated.ok_or_else(|| AppError::NotFound("Preset not found after update".to_string()))?;
    let params_val: serde_json::Value =
        serde_json::from_str(&updated.params).unwrap_or(serde_json::Value::Null);

    Ok(Json(serde_json::json!({
        "id": updated.id,
        "name": updated.name,
        "params": params_val,
        "preset_type": updated.preset_type,
        "created_at": updated.created_at,
        "updated_at": updated.updated_at,
    })))
}

pub async fn api_delete_overlay_preset(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let result = sqlx::query("DELETE FROM overlay_presets WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;

    if result.rows_affected() == 0 {
        return Err(AppError::NotFound("Preset not found".to_string()));
    }

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Image Proxy (serves R2 images to avoid CORS issues with presigned URLs)
// ============================================================================

/// Proxy an artist image from R2 so the frontend can load it from same-origin.
/// GET /api/artists/:id/image-proxy?type=original|cropped|overlay
pub async fn api_artist_image_proxy(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<impl IntoResponse> {
    let image_type = params.get("type").map(|s| s.as_str()).unwrap_or("original");

    let artist: Option<models::Artist> = sqlx::query_as("SELECT * FROM artists WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;

    let artist = artist.ok_or_else(|| AppError::NotFound("Artist not found".to_string()))?;

    let key = match image_type {
        "original" => artist.pic_key.clone(),
        "cropped" => artist.pic_cropped_key.clone().or(artist.pic_key.clone()),
        "overlay" => artist
            .pic_overlay_key
            .clone()
            .or(artist.pic_cropped_key.clone())
            .or(artist.pic_key.clone()),
        _ => artist.pic_key.clone(),
    };

    let key =
        key.ok_or_else(|| AppError::NotFound("No image found for this artist".to_string()))?;

    let (data, content_type) = storage::download_file(&state, &key).await?;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "private, max-age=300".to_string()),
        ],
        data,
    ))
}

/// Proxy a show cover image from R2 so the frontend can load it from same-origin.
/// GET /api/shows/:id/image-proxy?type=cover|collage
///
/// `type` defaults to `cover` for backwards compatibility.
/// `collage` serves the plain 2×2 image without overlay — used by the overlay editor.
pub async fn api_show_image_proxy(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<impl IntoResponse> {
    let show: Option<models::Show> = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;

    let _show = show.ok_or_else(|| AppError::NotFound("Show not found".to_string()))?;

    let image_type = params.get("type").map(|s| s.as_str()).unwrap_or("cover");
    let key = match image_type {
        "collage" => format!("shows/{}/collage.png", id),
        _ => format!("shows/{}/cover.png", id),
    };

    let (data, content_type) = storage::download_file(&state, &key).await?;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "private, max-age=300".to_string()),
        ],
        data,
    ))
}

/// List all overlay images saved for a show in R2.
/// GET /api/shows/:id/overlays
pub async fn api_list_show_overlays(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let _show: models::Show = sqlx::query_as::<_, models::Show>("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Show not found".to_string()))?;

    let prefix = format!("shows/{}/overlay/", id);
    let objects = storage::list_objects(&state, &prefix).await?;

    let mut items = Vec::new();
    for obj in &objects {
        let url = storage::get_presigned_url(&state, &obj.key, 3600)
            .await
            .unwrap_or_default();
        items.push(serde_json::json!({
            "key": obj.key,
            "url": url,
            "last_modified": obj.last_modified,
            "size": obj.size,
        }));
    }

    Ok(Json(serde_json::json!({
        "overlays": items,
        "active_key": serde_json::Value::Null,
    })))
}

// ============================================================================
// Overlay Gallery API
// ============================================================================

/// List all overlay images saved for an artist in R2 (pic_overlay/ prefix).
pub async fn api_list_artist_overlays(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Verify artist exists
    let artist: Option<models::Artist> = sqlx::query_as("SELECT * FROM artists WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    let artist = artist.ok_or_else(|| AppError::NotFound("Artist not found".to_string()))?;

    let prefix = format!("artists/{}/pic_overlay/", id);
    let objects = storage::list_objects(&state, &prefix).await?;

    let mut items = Vec::new();
    for obj in &objects {
        let url = storage::get_presigned_url(&state, &obj.key, 3600)
            .await
            .unwrap_or_default();
        items.push(serde_json::json!({
            "key": obj.key,
            "url": url,
            "last_modified": obj.last_modified,
            "size": obj.size,
        }));
    }

    // Also include the legacy pic-overlay/ directory (used by the admin picture update)
    let legacy_prefix = format!("artists/{}/pic-overlay/", id);
    let legacy_objects = storage::list_objects(&state, &legacy_prefix).await?;
    for obj in &legacy_objects {
        let url = storage::get_presigned_url(&state, &obj.key, 3600)
            .await
            .unwrap_or_default();
        items.push(serde_json::json!({
            "key": obj.key,
            "url": url,
            "last_modified": obj.last_modified,
            "size": obj.size,
        }));
    }

    Ok(Json(serde_json::json!({
        "artist_id": id,
        "artist_name": artist.name,
        "active_key": artist.pic_overlay_key,
        "overlays": items,
    })))
}

/// Save a new overlay image to R2 without updating the active overlay key.
pub async fn api_save_artist_overlay(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Verify artist exists
    let _artist: models::Artist =
        sqlx::query_as::<_, models::Artist>("SELECT * FROM artists WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound("Artist not found".to_string()))?;

    let mut image_data: Option<Vec<u8>> = None;
    let mut content_type = "image/jpeg".to_string();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart field: {}", e)))?
    {
        let field_name = field.name().unwrap_or("").to_string();
        if field_name == "image" {
            content_type = field.content_type().unwrap_or("image/jpeg").to_string();
            let data = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(format!("Failed to read image data: {}", e)))?;
            if !data.is_empty() {
                image_data = Some(data.to_vec());
            }
        }
    }

    let data = image_data.ok_or_else(|| AppError::BadRequest("No image provided".to_string()))?;

    // Generate a timestamped unique filename so older images are never replaced
    let timestamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let uuid_short = &uuid::Uuid::new_v4().to_string()[..8];
    let ext = if content_type.contains("png") {
        "png"
    } else {
        "jpg"
    };
    let key = format!(
        "artists/{}/pic_overlay/{}-{}.{}",
        id, timestamp, uuid_short, ext
    );

    state
        .s3_client
        .put_object()
        .bucket(&state.config.r2_bucket_name)
        .key(&key)
        .body(aws_sdk_s3::primitives::ByteStream::from(data))
        .content_type(&content_type)
        .send()
        .await
        .map_err(|e| AppError::Storage(format!("Failed to upload overlay: {}", e)))?;

    let url = storage::get_presigned_url(&state, &key, 3600).await?;

    Ok(Json(serde_json::json!({
        "key": key,
        "url": url,
    })))
}

#[derive(Debug, Deserialize)]
pub struct SetActiveOverlayRequest {
    key: String,
}

/// Set a specific overlay image as the active pic_overlay_key for the artist.
pub async fn api_set_active_overlay(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<SetActiveOverlayRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Verify artist exists
    let _artist: models::Artist =
        sqlx::query_as::<_, models::Artist>("SELECT * FROM artists WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound("Artist not found".to_string()))?;

    // Verify the key actually belongs to this artist (security check)
    let expected_prefix = format!("artists/{}/", id);
    if !req.key.starts_with(&expected_prefix) {
        return Err(AppError::BadRequest(
            "Invalid overlay key for this artist".to_string(),
        ));
    }

    sqlx::query(
        "UPDATE artists SET pic_overlay_key = ?, updated_at = datetime('now') WHERE id = ?",
    )
    .bind(&req.key)
    .bind(id)
    .execute(&state.db)
    .await?;

    Ok(Json(serde_json::json!({ "success": true })))
}

pub async fn api_update_artist_audio(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Get artist name for file naming
    let artist: Option<models::Artist> = sqlx::query_as("SELECT * FROM artists WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    let artist = artist.ok_or_else(|| AppError::NotFound("Artist not found".to_string()))?;

    let mut new_voice_key: Option<String> = None;
    let mut new_track1_key: Option<String> = None;
    let mut new_track2_key: Option<String> = None;
    let mut track1_name: Option<String> = None;
    let mut track2_name: Option<String> = None;

    // Peaks data
    let mut voice_peaks: Option<String> = None;
    let mut track1_peaks: Option<String> = None;
    let mut track2_peaks: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart field: {}", e)))?
    {
        let field_name = field.name().unwrap_or("").to_string();

        match field_name.as_str() {
            "track1_name" => {
                let value = field
                    .text()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("Failed to read field: {}", e)))?;
                if !value.is_empty() {
                    track1_name = Some(value);
                }
            }
            "track2_name" => {
                let value = field
                    .text()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("Failed to read field: {}", e)))?;
                if !value.is_empty() {
                    track2_name = Some(value);
                }
            }
            "voice_peaks" => {
                voice_peaks =
                    Some(field.text().await.map_err(|e| {
                        AppError::BadRequest(format!("Failed to read peaks: {}", e))
                    })?);
            }
            "track1_peaks" => {
                track1_peaks =
                    Some(field.text().await.map_err(|e| {
                        AppError::BadRequest(format!("Failed to read peaks: {}", e))
                    })?);
            }
            "track2_peaks" => {
                track2_peaks =
                    Some(field.text().await.map_err(|e| {
                        AppError::BadRequest(format!("Failed to read peaks: {}", e))
                    })?);
            }
            "voice" => {
                let filename = field.file_name().unwrap_or("voice.mp3").to_string();
                let content_type = field.content_type().unwrap_or("audio/mpeg").to_string();
                let data = field.bytes().await.map_err(|e| {
                    AppError::BadRequest(format!("Failed to read file data: {}", e))
                })?;

                if !data.is_empty() {
                    let key = storage::upload_file_named(
                        &state,
                        id,
                        "voice",
                        &format!("{}-voice", artist.name),
                        &filename,
                        data.to_vec(),
                        &content_type,
                    )
                    .await?;
                    new_voice_key = Some(key);
                }
            }
            "track1" => {
                let filename = field.file_name().unwrap_or("track1.mp3").to_string();
                let content_type = field.content_type().unwrap_or("audio/mpeg").to_string();
                let data = field.bytes().await.map_err(|e| {
                    AppError::BadRequest(format!("Failed to read file data: {}", e))
                })?;

                if !data.is_empty() {
                    let desired_name = track1_name
                        .clone()
                        .unwrap_or_else(|| format!("{}-track1", artist.name));
                    let key = storage::upload_file_named(
                        &state,
                        id,
                        "track1",
                        &desired_name,
                        &filename,
                        data.to_vec(),
                        &content_type,
                    )
                    .await?;
                    new_track1_key = Some(key);
                }
            }
            "track2" => {
                let filename = field.file_name().unwrap_or("track2.mp3").to_string();
                let content_type = field.content_type().unwrap_or("audio/mpeg").to_string();
                let data = field.bytes().await.map_err(|e| {
                    AppError::BadRequest(format!("Failed to read file data: {}", e))
                })?;

                if !data.is_empty() {
                    let desired_name = track2_name
                        .clone()
                        .unwrap_or_else(|| format!("{}-track2", artist.name));
                    let key = storage::upload_file_named(
                        &state,
                        id,
                        "track2",
                        &desired_name,
                        &filename,
                        data.to_vec(),
                        &content_type,
                    )
                    .await?;
                    new_track2_key = Some(key);
                }
            }
            _ => {}
        }
    }

    // Upload peaks files alongside audio files
    if let (Some(ref key), Some(peaks_json)) = (&new_voice_key, voice_peaks) {
        let peaks_key = format!(
            "{}.peaks.json",
            key.rsplit_once('.').map(|(base, _)| base).unwrap_or(key)
        );
        state
            .s3_client
            .put_object()
            .bucket(&state.config.r2_bucket_name)
            .key(&peaks_key)
            .body(aws_sdk_s3::primitives::ByteStream::from(
                peaks_json.into_bytes(),
            ))
            .content_type("application/json")
            .send()
            .await
            .map_err(|e| AppError::Storage(format!("Failed to upload peaks: {}", e)))?;
    }
    if let (Some(ref key), Some(peaks_json)) = (&new_track1_key, track1_peaks) {
        let peaks_key = format!(
            "{}.peaks.json",
            key.rsplit_once('.').map(|(base, _)| base).unwrap_or(key)
        );
        state
            .s3_client
            .put_object()
            .bucket(&state.config.r2_bucket_name)
            .key(&peaks_key)
            .body(aws_sdk_s3::primitives::ByteStream::from(
                peaks_json.into_bytes(),
            ))
            .content_type("application/json")
            .send()
            .await
            .map_err(|e| AppError::Storage(format!("Failed to upload peaks: {}", e)))?;
    }
    if let (Some(ref key), Some(peaks_json)) = (&new_track2_key, track2_peaks) {
        let peaks_key = format!(
            "{}.peaks.json",
            key.rsplit_once('.').map(|(base, _)| base).unwrap_or(key)
        );
        state
            .s3_client
            .put_object()
            .bucket(&state.config.r2_bucket_name)
            .key(&peaks_key)
            .body(aws_sdk_s3::primitives::ByteStream::from(
                peaks_json.into_bytes(),
            ))
            .content_type("application/json")
            .send()
            .await
            .map_err(|e| AppError::Storage(format!("Failed to upload peaks: {}", e)))?;
    }

    // Build dynamic update query
    let mut updates = Vec::new();

    if new_voice_key.is_some() {
        updates.push("voice_message_key = ?");
    }
    if new_track1_key.is_some() {
        updates.push("track1_key = ?");
    }
    if new_track2_key.is_some() {
        updates.push("track2_key = ?");
    }
    if track1_name.is_some() {
        updates.push("track1_name = ?");
    }
    if track2_name.is_some() {
        updates.push("track2_name = ?");
    }

    if !updates.is_empty() {
        updates.push("updated_at = datetime('now')");
        let sql = format!("UPDATE artists SET {} WHERE id = ?", updates.join(", "));

        let mut query = sqlx::query(&sql);

        if let Some(ref key) = new_voice_key {
            query = query.bind(key);
        }
        if let Some(ref key) = new_track1_key {
            query = query.bind(key);
        }
        if let Some(ref key) = new_track2_key {
            query = query.bind(key);
        }
        if let Some(ref name) = track1_name {
            query = query.bind(name);
        }
        if let Some(ref name) = track2_name {
            query = query.bind(name);
        }

        query.bind(id).execute(&state.db).await?;

        // Regenerate waveform preview videos if tracks changed
        if new_track1_key.is_some() || new_track2_key.is_some() {
            let video_state = state.clone();
            tokio::spawn(async move {
                if let Err(e) = video::generate_and_store_artist_videos(video_state, id).await {
                    tracing::error!(
                        artist_id = id,
                        "Video regeneration after audio update failed: {e:#}"
                    );
                }
            });
        }

        // Trigger backup workflow (fire-and-forget)
        super::backup_trigger::trigger_backup(&state.config, id, "profile-audio-update");
    }

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Shows API
// ============================================================================

/// Fetch host identity and login history together for show responses.
async fn show_host_info(
    pool: &sqlx::SqlitePool,
    host_id: Option<i64>,
) -> Result<(Option<String>, Option<bool>)> {
    let Some(host_id) = host_id else {
        return Ok((None, None));
    };
    let host: Option<(String, bool)> =
        sqlx::query_as("SELECT username, first_login_at IS NOT NULL FROM users WHERE id = ?")
            .bind(host_id)
            .fetch_optional(pool)
            .await?;
    Ok(match host {
        Some((name, logged_in)) => (Some(name), Some(logged_in)),
        None => (None, None),
    })
}

#[derive(Debug, Serialize)]
pub struct ShowListItem {
    id: i64,
    title: String,
    date: String,
    start_time: Option<String>,
    end_time: Option<String>,
    description: Option<String>,
    status: String,
    show_type: String,
    /// Username of the assigned host (external/brunchtime shows), if any.
    host_username: Option<String>,
    host_has_logged_in: Option<bool>,
    artists: Vec<ArtistBrief>,
    /// Status of the show's most recent live-stream recording
    /// (`raw`|`finalizing`|`finalized`|`failed`), or `None` if never recorded.
    /// Lets the list badge a recording without a per-row R2/round-trip.
    recording_status: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ShowDetailResponse {
    id: i64,
    title: String,
    date: String,
    start_time: Option<String>,
    end_time: Option<String>,
    description: Option<String>,
    ai_bio: Option<String>,
    status: String,
    show_type: String,
    created_at: String,
    updated_at: Option<String>,
    artists: Vec<AssignedArtistInfo>,
    available_artists: Vec<ArtistWithPronouns>,
    artists_left: i32,
    cover_url: Option<String>,
    /// Small copies of the cover, see `thumbs::srcset`.
    cover_srcset: Option<String>,
    /// The cover is the episode's own, not a copy of the Show's or the default one.
    own_cover: bool,
    collage_url: Option<String>,
    cover_generated_at: Option<String>,
    active_overlay_preset_id: Option<i64>,
    recording_url: Option<String>,
    recording_peaks_url: Option<String>,
    recording_filename: Option<String>,
    instagram_posted_at: Option<String>,
    instagram_post_url: Option<String>,
    soundcloud_track_id: Option<String>,
    soundcloud_url: Option<String>,
    soundcloud_uploaded_at: Option<String>,
    soundcloud_public: Option<bool>,
    // Prerecorded media (external/brunchtime shows): present => "upload" mode, absent => "live"
    prerecorded_key: Option<String>,
    prerecorded_filename: Option<String>,
    prerecorded_confirmed_at: Option<String>,
    prerecorded_url: Option<String>,
    // Host assignment (external/brunchtime shows)
    host_user_id: Option<i64>,
    host_username: Option<String>,
    host_has_logged_in: Option<bool>,
    available_hosts: Vec<AvailableHost>,
    /// Intended delivery: "live" or "prerecorded" (changeable after creation).
    stream_mode: Option<String>,
    /// The user who created the show (may differ from the assigned host).
    created_by: Option<i64>,
    /// Who hosts this episode: the Show's owner and co-hosts, then the
    /// episode's own co-hosts.
    hosts: Vec<hosts::Host>,
    /// The viewer may edit this episode and go live with it (one of its hosts
    /// or an admin).
    can_edit: bool,
    /// The viewer may also cancel it and change who hosts it (not an episode
    /// co-host).
    can_manage: bool,
    /// The most recent live-stream recording (from `recording_versions`), distinct
    /// from the manual `recording_*`/`prerecorded_*` uploads above. `None` when the
    /// show was never recorded. See [`LatestRecordingInfo`]. With several parts,
    /// its length and download are those of the joined file.
    latest_recording: Option<LatestRecordingInfo>,
    /// The Show (series) this episode belongs to, if linked.
    series_slug: Option<String>,
    series_name: Option<String>,
    /// The Show's Instagram handles (Social media card).
    series_instagram_handles: Vec<String>,
    /// The Show's cover, for hosts who view another host's episode.
    series_cover_url: Option<String>,
    series_cover_srcset: Option<String>,
    /// "upcoming" | "finished", the same rule as the Show page.
    episode_status: crate::series::EpisodeStatus,
    /// "Upcoming" | "Finished"
    episode_status_label: &'static str,
    /// True while this episode is on air: its recording session is open (live
    /// or in the reconnect grace), or it streams with "Record this show" off.
    on_air: bool,
    /// Length of the pre-recorded set, when it was uploaded through Book Slot.
    prerecorded_duration_secs: Option<i64>,
    /// When the host ended the live broadcast with End Episode (RFC 3339).
    /// None until one ended. The episode ends here when it is before the
    /// scheduled end.
    live_ended_at: Option<String>,
    /// Whether the live broadcast the host ended with End Episode was
    /// recorded. None until one ended.
    live_recorded: Option<bool>,
    /// What the host's browser saved in the Studio (`soundcheck`, at Go Live)
    /// and the live panel (`on_air`, every 15 s while on air). See `studio_log`.
    studio_log: Option<serde_json::Value>,
    /// Listener counts the server took while this episode was on air, oldest first.
    listener_samples: Vec<crate::studio_log::ListenerSample>,
    /// Recording editor: `draft` | `rendering` | `done` | `failed`; None without an edit.
    recording_edit_status: Option<String>,
    /// When the current edited file was rendered.
    recording_edited_at: Option<String>,
    /// Presigned edited file, what "Upload to SoundCloud" sends.
    edited_recording_url: Option<String>,
    /// Length of the current edited file in seconds (end − start of its edit).
    recording_edited_seconds: Option<f64>,
    /// The file picked for SoundCloud: "show" (recorded on air) or "own".
    /// The edit fields above describe this file.
    recording_source: crate::recording_edit::Source,
    /// The picked file as SoundCloud gets it (its current edit, else the
    /// file), as a 24 h download link.
    recording_download_url: Option<String>,
    /// The picked file without its edit; only set when a current edit exists.
    recording_original_download_url: Option<String>,
    /// The file the SoundCloud track was made from: "show" | "own".
    soundcloud_source: Option<String>,
    /// Whether the SoundCloud track was a rendered edit.
    soundcloud_edited: bool,
    /// Whether the SoundCloud track is what an upload would send now. None
    /// without a track, or when the sent file is not known.
    soundcloud_current: Option<bool>,
}

/// The most recent live-stream recording for a show, surfaced on the detail page so
/// the frontend can show capture status and a download. `download_url` is a
/// presigned URL, present as soon as the archive MP3 exists (right after stop) — no
/// manual finalize required.
#[derive(Debug, Serialize)]
pub struct LatestRecordingInfo {
    id: i64,
    version: String,
    /// One of `raw` | `finalizing` | `finalized` | `failed`.
    status: String,
    duration_ms: Option<i64>,
    finalized_at: Option<String>,
    error_message: Option<String>,
    download_url: Option<String>,
}

/// Which bucket a recording's downloadable audio lives in — they differ: the
/// finalized merge sits in the default recordings bucket, the auto-published
/// archive MP3 in the shows bucket.
enum RecordingBucket {
    /// Default recordings bucket (`r2_bucket_name`).
    Default,
    /// Shows archive bucket (`r2_shows_bucket_name`).
    Shows,
}

/// The download to offer for a recording version, if any. Prefers the finalized
/// `final.mp3` (the merged/mastered take) when present, else the auto-published
/// archive MP3 — so a plain streamed show is downloadable right after stop, with
/// no manual finalize. Pure so the selection is unit-testable; the caller presigns
/// the key against the returned bucket.
fn recording_download(v: &models::RecordingVersion) -> Option<(RecordingBucket, &str)> {
    if v.status == "finalized" {
        if let Some(key) = v.final_key.as_deref() {
            return Some((RecordingBucket::Default, key));
        }
    }
    v.archive_key
        .as_deref()
        .map(|key| (RecordingBucket::Shows, key))
}

/// Rich artist info for show detail page (includes pic_url and audio URLs)
#[derive(Debug, Serialize)]
pub struct AssignedArtistInfo {
    id: i64,
    name: String,
    pronouns: String,
    pic_url: Option<String>,
    /// Small copies of the picture, see `thumbs::srcset`.
    pic_srcset: Option<String>,
    voice_url: Option<String>,
    track1_url: Option<String>,
    track2_url: Option<String>,
    track1_peaks_url: Option<String>,
    track2_peaks_url: Option<String>,
    voice_peaks_url: Option<String>,
    has_pic: bool,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ArtistBrief {
    id: i64,
    name: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct AvailableHost {
    id: i64,
    username: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ArtistWithPronouns {
    id: i64,
    name: String,
    pronouns: String,
}

#[derive(Debug, Serialize)]
pub struct ShowsListResponse {
    shows: Vec<ShowListItem>,
    artists: Vec<ArtistBrief>,
}

/// Read-only schedule entry returned to any authenticated user (hosts included).
#[derive(Debug, Serialize)]
pub struct ShowOverviewItem {
    id: i64,
    title: String,
    date: String,
    start_time: Option<String>,
    end_time: Option<String>,
    description: Option<String>,
    status: String,
    show_type: String,
    /// Username of the assigned host (external/brunchtime shows), if any.
    host_username: Option<String>,
    host_has_logged_in: Option<bool>,
    artists: Vec<ArtistBrief>,
}

#[derive(Debug, Serialize)]
pub struct ShowsOverviewResponse {
    shows: Vec<ShowOverviewItem>,
}

/// GET /api/shows-overview — read-only list of **all** shows for any authenticated
/// user. Lets hosts see the full schedule (including other users' shows) without
/// the admin-only assignment data exposed by [`api_shows_list`].
pub async fn api_shows_overview(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;

    let shows: Vec<models::Show> =
        sqlx::query_as("SELECT * FROM shows ORDER BY date DESC, id DESC")
            .fetch_all(&state.db)
            .await?;

    let mut items = Vec::new();
    for show in shows {
        let artists: Vec<ArtistBrief> = sqlx::query_as(
            "SELECT a.id, a.name FROM artists a \
             INNER JOIN artist_show_assignments asa ON a.id = asa.artist_id \
             WHERE asa.show_id = ? \
             ORDER BY asa.sort_order, a.name",
        )
        .bind(show.id)
        .fetch_all(&state.db)
        .await?;

        let (host_username, host_has_logged_in) =
            show_host_info(&state.db, show.host_user_id).await?;

        items.push(ShowOverviewItem {
            id: show.id,
            title: show.title,
            date: show.date,
            start_time: show.start_time,
            end_time: show.end_time,
            description: show.description,
            status: show.status,
            show_type: show.show_type,
            host_username,
            host_has_logged_in,
            artists,
        });
    }

    Ok(Json(ShowsOverviewResponse { shows: items }))
}

pub async fn api_shows_list(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let shows: Vec<models::Show> =
        sqlx::query_as("SELECT * FROM shows ORDER BY date DESC, id DESC")
            .fetch_all(&state.db)
            .await?;

    // Latest recording status per show, fetched in one query (avoids an N+1 over
    // the list). A load failure degrades to "no badge" rather than failing the list.
    let recording_statuses = crate::db::latest_recording_status_by_show(&state.db)
        .await
        .unwrap_or_default();

    // Get artists for each show
    let mut show_items = Vec::new();
    for show in shows {
        let artists: Vec<ArtistBrief> = sqlx::query_as(
            r#"
            SELECT a.id, a.name FROM artists a
            INNER JOIN artist_show_assignments asa ON a.id = asa.artist_id
            WHERE asa.show_id = ?
            "#,
        )
        .bind(show.id)
        .fetch_all(&state.db)
        .await?;

        let (host_username, host_has_logged_in) =
            show_host_info(&state.db, show.host_user_id).await?;

        let recording_status = recording_statuses.get(&show.id).cloned();
        show_items.push(ShowListItem {
            id: show.id,
            title: show.title,
            date: show.date,
            start_time: show.start_time,
            end_time: show.end_time,
            description: show.description,
            status: show.status,
            show_type: show.show_type,
            host_username,
            host_has_logged_in,
            artists,
            recording_status,
        });
    }

    // Get all artists for assignment dropdown
    let all_artists: Vec<ArtistBrief> =
        sqlx::query_as("SELECT id, name FROM artists ORDER BY name COLLATE NOCASE")
            .fetch_all(&state.db)
            .await?;

    Ok(Json(ShowsListResponse {
        shows: show_items,
        artists: all_artists,
    }))
}

/// Helper struct to fetch artist with pic and audio keys
#[derive(Debug, sqlx::FromRow)]
struct ArtistWithFileKeys {
    id: i64,
    name: String,
    pronouns: String,
    pic_key: Option<String>,
    pic_cropped_key: Option<String>,
    pic_overlay_key: Option<String>,
    voice_message_key: Option<String>,
    track1_key: Option<String>,
    track2_key: Option<String>,
}

/// Debounce delay before regenerating show cover (5 seconds)
const COVER_DEBOUNCE_DELAY: std::time::Duration = std::time::Duration::from_secs(5);

/// Schedule debounced cover regeneration for a show.
/// This spawns a background task that waits for COVER_DEBOUNCE_DELAY before
/// actually regenerating. If another request comes in during that time,
/// the timer resets.
fn schedule_cover_regeneration(state: Arc<AppState>, show_id: i64) {
    tokio::spawn(async move {
        let request_time = tokio::time::Instant::now();

        // Record this request time
        {
            let mut debounce = state.cover_debounce.write().await;
            debounce.insert(show_id, request_time);
        }

        // Wait for debounce delay
        tokio::time::sleep(COVER_DEBOUNCE_DELAY).await;

        // Check if our request is still the latest one
        let should_proceed = {
            let debounce = state.cover_debounce.read().await;
            debounce
                .get(&show_id)
                .map(|t| *t == request_time)
                .unwrap_or(false)
        };

        if !should_proceed {
            // A newer request came in, skip this one
            tracing::debug!(
                "Skipping cover regeneration for show {} - superseded by newer request",
                show_id
            );
            return;
        }

        // Clean up debounce entry
        {
            let mut debounce = state.cover_debounce.write().await;
            if debounce
                .get(&show_id)
                .map(|t| *t == request_time)
                .unwrap_or(false)
            {
                debounce.remove(&show_id);
            }
        }

        // Actually regenerate the cover
        tracing::info!("Regenerating cover for show {}", show_id);
        let _ = do_regenerate_show_cover(&state, show_id).await;
    });
}

/// S3 key for the default cover template
const DEFAULT_COVER_KEY: &str = "shows/_default/cover.png";

/// Ensure the default cover exists in S3 (called at startup)
pub async fn ensure_default_cover_exists(state: &Arc<AppState>) -> crate::Result<()> {
    // Check if default cover already exists in S3
    let exists = state
        .s3_client
        .head_object()
        .bucket(&state.config.r2_bucket_name)
        .key(DEFAULT_COVER_KEY)
        .send()
        .await
        .is_ok();

    if exists {
        tracing::info!("Default cover already exists in S3");
        return Ok(());
    }

    tracing::info!("Generating and uploading default cover to S3...");

    // Generate cover with empty items (all black tiles)
    let cover_data = crate::image_overlay::build_plain_collage(Vec::new())
        .await
        .ok_or_else(|| crate::AppError::Internal("Failed to generate default cover".to_string()))?;

    // Upload to S3 at default location
    state
        .s3_client
        .put_object()
        .bucket(&state.config.r2_bucket_name)
        .key(DEFAULT_COVER_KEY)
        .body(aws_sdk_s3::primitives::ByteStream::from(cover_data.clone()))
        .content_type("image/png")
        .send()
        .await
        .map_err(|e| crate::AppError::Storage(format!("Failed to upload default cover: {}", e)))?;

    // Also cache in memory
    let _ = state.default_cover.set(cover_data);

    tracing::info!("Default cover uploaded to S3: {}", DEFAULT_COVER_KEY);
    Ok(())
}

/// Copy the default cover from S3 to a new show's location
pub(crate) async fn copy_default_cover_to_show(
    state: &Arc<AppState>,
    show_id: i64,
) -> Option<String> {
    let dest_key = format!("shows/{}/cover.png", show_id);
    let source = format!("{}/{}", state.config.r2_bucket_name, DEFAULT_COVER_KEY);

    // Use S3 copy operation (faster than download + upload)
    let result = state
        .s3_client
        .copy_object()
        .bucket(&state.config.r2_bucket_name)
        .copy_source(&source)
        .key(&dest_key)
        .content_type("image/png")
        .send()
        .await;

    if let Err(e) = result {
        tracing::warn!("Failed to copy default cover for show {}: {}", show_id, e);
        return None;
    }

    // Update cover_generated_at timestamp
    let now = chrono::Utc::now().to_rfc3339();
    let _ =
        sqlx::query("UPDATE shows SET cover_generated_at = ?1, cover_copied_at = ?1 WHERE id = ?2")
            .bind(&now)
            .bind(show_id)
            .execute(&state.db)
            .await;

    tracing::info!("Default cover copied to show {}: {}", show_id, dest_key);
    Some(dest_key)
}

/// Copy a show template's cover into a show's cover slot (S3-to-S3) and stamp
/// `cover_generated_at`. Mirrors `copy_default_cover_to_show` but sources the
/// template cover instead of the global default.
pub(crate) async fn copy_template_cover_to_show(
    state: &Arc<AppState>,
    template_cover_key: &str,
    show_id: i64,
) -> Option<String> {
    let dest_key = format!("shows/{}/cover.png", show_id);
    let source = format!("{}/{}", state.config.r2_bucket_name, template_cover_key);

    let result = state
        .s3_client
        .copy_object()
        .bucket(&state.config.r2_bucket_name)
        .copy_source(&source)
        .key(&dest_key)
        .content_type("image/png")
        .send()
        .await;

    if let Err(e) = result {
        tracing::warn!(
            "Failed to copy template cover {} to show {}: {}",
            template_cover_key,
            show_id,
            e
        );
        return None;
    }

    let now = chrono::Utc::now().to_rfc3339();
    let _ =
        sqlx::query("UPDATE shows SET cover_generated_at = ?1, cover_copied_at = ?1 WHERE id = ?2")
            .bind(&now)
            .bind(show_id)
            .execute(&state.db)
            .await;

    tracing::info!("Template cover copied to show {}: {}", show_id, dest_key);
    Some(dest_key)
}

/// Marks episode covers that are only a copy of their Show's cover or of the
/// default one (`cover_copied_at`), for copies made before that column. A copy
/// has the ETag of its original, so running it again at every start is safe.
pub async fn mark_copied_covers(state: &Arc<AppState>) -> Result<()> {
    let covers: Vec<(i64, String, Option<String>)> = sqlx::query_as(
        "SELECT s.id, s.cover_generated_at, t.cover_key \
         FROM shows s JOIN show_templates t ON t.id = s.template_id \
         WHERE s.cover_generated_at IS NOT s.cover_copied_at",
    )
    .fetch_all(&state.db)
    .await?;
    let bucket = &state.config.r2_bucket_name;
    let default = storage::object_etag(&state.s3_client, bucket, DEFAULT_COVER_KEY).await;
    let mut originals = std::collections::HashMap::new();
    for (id, generated_at, show_cover) in covers {
        let key = format!("shows/{id}/cover.png");
        let Some(etag) = storage::object_etag(&state.s3_client, bucket, &key).await else {
            continue;
        };
        let mut copied = default.as_ref() == Some(&etag);
        if let Some(key) = show_cover {
            if !originals.contains_key(&key) {
                let original = storage::object_etag(&state.s3_client, bucket, &key).await;
                originals.insert(key.clone(), original);
            }
            copied |= originals[&key].as_ref() == Some(&etag);
        }
        if copied {
            // The time in the WHERE: a cover uploaded meanwhile stays an own one.
            sqlx::query(
                "UPDATE shows SET cover_copied_at = cover_generated_at \
                 WHERE id = ? AND cover_generated_at = ?",
            )
            .bind(id)
            .bind(&generated_at)
            .execute(&state.db)
            .await?;
        }
    }
    Ok(())
}

/// Actually performs the cover regeneration (called after debounce).
///
/// 1. Builds a plain 2×2 collage (no text/branding) and uploads to `shows/{id}/collage.png`.
/// 2. If the show has an active overlay preset, applies it and uploads the branded
///    result to `shows/{id}/cover.png`. Otherwise, copies the plain collage as cover.
async fn do_regenerate_show_cover(state: &Arc<AppState>, show_id: i64) -> Option<String> {
    // Fetch the show (need title + active_overlay_preset_id)
    let show: models::Show = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(show_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()?;

    // Get assigned artists with their pic keys
    let artists: Vec<ArtistWithFileKeys> = sqlx::query_as(
        r#"
        SELECT a.id, a.name, a.pronouns, a.pic_key, a.pic_cropped_key, a.pic_overlay_key,
               a.voice_message_key, a.track1_key, a.track2_key
        FROM artists a
        INNER JOIN artist_show_assignments asa ON a.id = asa.artist_id
        WHERE asa.show_id = ?
        ORDER BY asa.sort_order, a.name COLLATE NOCASE
        LIMIT 4
        "#,
    )
    .bind(show_id)
    .fetch_all(&state.db)
    .await
    .ok()?;

    // Collect artist images for plain collage (empty vec = all black tiles)
    let mut collage_items: Vec<(Vec<u8>, String)> = Vec::new();
    for artist in &artists {
        let pic_key = artist
            .pic_cropped_key
            .as_ref()
            .or(artist.pic_key.as_ref())
            .or(artist.pic_overlay_key.as_ref());

        if let Some(key) = pic_key {
            if let Ok((data, _)) = storage::download_file(state, key).await {
                let ext = std::path::Path::new(key)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("jpg")
                    .to_string();
                collage_items.push((data, ext));
            }
        }
    }

    // 1. Generate plain 2×2 collage (no text, no branding)
    let collage_png = crate::image_overlay::build_plain_collage(collage_items).await?;

    // Upload plain collage to R2
    if let Err(e) = storage::upload_show_collage(state, show_id, collage_png.clone()).await {
        tracing::warn!("Failed to upload plain collage for show {}: {}", show_id, e);
    }

    // 2. Determine cover: apply overlay preset if one is active, else use plain collage
    let cover_png = if let Some(preset_id) = show.active_overlay_preset_id {
        // Fetch preset params JSON
        let preset_params: Option<String> =
            sqlx::query_scalar("SELECT params FROM overlay_presets WHERE id = ?")
                .bind(preset_id)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten();

        if let Some(params_json) = preset_params {
            match serde_json::from_str::<crate::image_overlay::OverlayParams>(&params_json) {
                Ok(params) => {
                    // Collect artist names for tile labels
                    let tile_names: Vec<String> = artists.iter().map(|a| a.name.clone()).collect();
                    // Apply overlay preset to the plain collage
                    match crate::image_overlay::apply_overlay_preset(
                        collage_png.clone(),
                        params,
                        show.title.clone(),
                        Some(tile_names),
                    )
                    .await
                    {
                        Some(branded) => branded,
                        None => {
                            tracing::warn!(
                                "Failed to apply overlay preset {} to show {}, using plain collage",
                                preset_id,
                                show_id
                            );
                            collage_png
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        "Failed to deserialize overlay preset {} params for show {}: {}",
                        preset_id,
                        show_id,
                        e
                    );
                    collage_png
                }
            }
        } else {
            tracing::warn!(
                "Active overlay preset {} not found for show {}, using plain collage",
                preset_id,
                show_id
            );
            collage_png
        }
    } else {
        // No active preset — cover is just the plain collage
        collage_png
    };

    // Upload cover to R2
    let key = storage::upload_show_cover(state, show_id, cover_png)
        .await
        .ok()?;

    // Update cover_generated_at timestamp
    let now = chrono::Utc::now().to_rfc3339();
    let _ = sqlx::query("UPDATE shows SET cover_generated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(show_id)
        .execute(&state.db)
        .await;

    tracing::info!("Cover regenerated for show {}: {}", show_id, key);
    Some(key)
}

pub async fn api_show_detail(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    // Any authenticated user may VIEW a show's detail. Hosts can open shows from
    // the "All Shows" overview; write access is enforced per-endpoint (see
    // require_show_editor) and edit controls are role-gated in the UI.
    let token = auth::get_session_from_headers(&headers);
    let viewer = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    let viewer_is_admin = viewer.role_enum().can_access_admin();

    let show: Option<models::Show> = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;

    let show = show.ok_or_else(|| AppError::NotFound("Show not found".to_string()))?;
    let access = hosts::page_access(&state.db, &viewer, &show).await?;
    let episode_hosts = hosts::episode_hosts(&state.db, &show).await?;

    // Get assigned artists with file keys for URL generation and audio availability
    let assigned_artists_raw: Vec<ArtistWithFileKeys> = sqlx::query_as(
        r#"
        SELECT a.id, a.name, a.pronouns, a.pic_key, a.pic_cropped_key, a.pic_overlay_key,
               a.voice_message_key, a.track1_key, a.track2_key
        FROM artists a
        INNER JOIN artist_show_assignments asa ON a.id = asa.artist_id
        WHERE asa.show_id = ?
        ORDER BY asa.sort_order, a.name COLLATE NOCASE
        "#,
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;

    // Generate presigned URLs for artist pictures and audio files
    let mut artists = Vec::new();
    for a in assigned_artists_raw {
        let pic_key = a
            .pic_overlay_key
            .as_ref()
            .or(a.pic_cropped_key.as_ref())
            .or(a.pic_key.as_ref());
        let pic_url = if let Some(key) = pic_key {
            storage::get_presigned_url(&state, key, 3600).await.ok()
        } else {
            None
        };
        let pic_srcset = pic_key.map(|key| crate::thumbs::srcset(&state, key));
        let voice_url = if let Some(key) = &a.voice_message_key {
            storage::get_presigned_url(&state, key, 3600).await.ok()
        } else {
            None
        };
        let track1_url = if let Some(key) = &a.track1_key {
            storage::get_presigned_url(&state, key, 3600).await.ok()
        } else {
            None
        };
        let track2_url = if let Some(key) = &a.track2_key {
            storage::get_presigned_url(&state, key, 3600).await.ok()
        } else {
            None
        };
        // Try to get peaks URLs (stored alongside audio files with .peaks.json suffix)
        let track1_peaks_url = if let Some(key) = &a.track1_key {
            let peaks_key = derive_peaks_key(key);
            storage::get_presigned_url(&state, &peaks_key, 3600)
                .await
                .ok()
        } else {
            None
        };
        let track2_peaks_url = if let Some(key) = &a.track2_key {
            let peaks_key = derive_peaks_key(key);
            storage::get_presigned_url(&state, &peaks_key, 3600)
                .await
                .ok()
        } else {
            None
        };
        let voice_peaks_url = if let Some(key) = &a.voice_message_key {
            let peaks_key = derive_peaks_key(key);
            storage::get_presigned_url(&state, &peaks_key, 3600)
                .await
                .ok()
        } else {
            None
        };
        artists.push(AssignedArtistInfo {
            id: a.id,
            name: a.name,
            pronouns: a.pronouns,
            has_pic: pic_key.is_some(),
            pic_url,
            pic_srcset,
            voice_url,
            track1_url,
            track2_url,
            track1_peaks_url,
            track2_peaks_url,
            voice_peaks_url,
        });
    }

    // Calculate artists left (max 4) — only for UNHEARD shows
    let is_unheard = show.show_type == "unheard";
    let artists_left = if is_unheard {
        (4 - artists.len() as i32).max(0)
    } else {
        0
    };

    // Get available artists (NOT assigned to ANY show - truly unassigned) — only for
    // UNHEARD shows, and only for admins (the assignment dropdown is admin-only).
    let available_artists: Vec<ArtistWithPronouns> =
        if viewer_is_admin && is_unheard && artists_left > 0 {
            sqlx::query_as(
                r#"
            SELECT a.id, a.name, a.pronouns FROM artists a
            WHERE a.id NOT IN (
                SELECT DISTINCT artist_id FROM artist_show_assignments
            )
            ORDER BY a.name COLLATE NOCASE
            "#,
            )
            .fetch_all(&state.db)
            .await?
        } else {
            Vec::new()
        };

    // Resolve host user for non-UNHEARD shows
    let (host_user_id, host_username, host_has_logged_in, available_hosts) = if !is_unheard {
        let (host_username, host_has_logged_in) =
            show_host_info(&state.db, show.host_user_id).await?;

        // Available hosts depend on who's viewing:
        //  - admins may assign any host/admin user;
        //  - the show's creator may toggle between themselves and a guest they
        //    created (one show has exactly one host);
        //  - everyone else gets an empty list (no reassignment UI).
        let hosts: Vec<AvailableHost> = if viewer_is_admin {
            sqlx::query_as(
                r#"
            SELECT u.id, u.username FROM users u
            WHERE u.role IN ('host', 'admin')
            ORDER BY u.username COLLATE NOCASE
            "#,
            )
            .fetch_all(&state.db)
            .await?
        } else if show.created_by == Some(viewer.id) {
            sqlx::query_as(
                r#"
            SELECT u.id, u.username FROM users u
            WHERE u.id = ? OR (u.role = 'guest' AND u.created_by = ?)
            ORDER BY u.username COLLATE NOCASE
            "#,
            )
            .bind(viewer.id)
            .bind(viewer.id)
            .fetch_all(&state.db)
            .await?
        } else {
            Vec::new()
        };

        (show.host_user_id, host_username, host_has_logged_in, hosts)
    } else {
        (None, None, None, Vec::new())
    };

    // Only return cover URL if cover was actually generated
    let cover_key = format!("shows/{}/cover.png", id);
    let cover_url = if show.cover_generated_at.is_some() {
        storage::get_presigned_url(&state, &cover_key, 3600)
            .await
            .ok()
    } else {
        None
    };
    let cover_srcset = cover_url
        .as_ref()
        .map(|_| crate::thumbs::srcset(&state, &cover_key));

    // Presigned URL for the plain collage (may not exist for legacy shows)
    let collage_url = if show.cover_generated_at.is_some() {
        let collage_key = format!("shows/{}/collage.png", id);
        storage::get_presigned_url(&state, &collage_key, 3600)
            .await
            .ok()
    } else {
        None
    };

    // Generate presigned URL for recording if it exists
    let recording_url = if let Some(ref key) = show.recording_key {
        storage::get_presigned_url(&state, key, 3600).await.ok()
    } else {
        None
    };

    // Generate presigned URL for recording peaks if they exist
    let recording_peaks_url = if let Some(ref key) = show.recording_key {
        let peaks_key = format!(
            "{}.peaks.json",
            key.rsplit_once('.').map(|(base, _)| base).unwrap_or(key)
        );
        storage::get_presigned_url(&state, &peaks_key, 3600)
            .await
            .ok()
    } else {
        None
    };

    // Generate presigned URL for the prerecorded file if it exists (external/brunchtime upload mode)
    let prerecorded_url = if let Some(ref key) = show.prerecorded_key {
        storage::get_presigned_url(&state, key, 3600).await.ok()
    } else {
        None
    };

    // Latest live-stream recording (distinct from the manual `recording_key` upload
    // above): surfaced so the show page can show capture status and a download. The
    // download comes from the finalized mp3 when present, else the auto-published
    // archive mp3 (a different bucket). A load failure must not break the page.
    // A recording the host joined from parts and picked comes before it.
    let picked_join = match crate::recording_edit::picked_join(&state, &show).await {
        Ok(picked) => picked,
        Err(e) => {
            tracing::error!("Failed to load the picked recording for show {id}: {e}");
            None
        }
    };
    let is_picked_join = picked_join.is_some();
    let latest = match picked_join {
        Some(version) => Ok(Some(version)),
        None => crate::db::get_latest_recording_version(&state.db, id).await,
    };
    let mut latest_recording = match latest {
        Ok(Some(v)) => {
            let download_url = match recording_download(&v) {
                Some((RecordingBucket::Default, key)) => {
                    storage::get_presigned_url(&state, key, 3600 * 24)
                        .await
                        .ok()
                }
                Some((RecordingBucket::Shows, key)) => storage::get_presigned_url_from_bucket(
                    &state,
                    &state.config.r2_shows_bucket_name,
                    key,
                    3600 * 24,
                )
                .await
                .ok(),
                None => None,
            };
            Some(LatestRecordingInfo {
                id: v.id,
                version: v.version,
                status: v.status,
                duration_ms: v.duration_ms,
                finalized_at: v.finalized_at,
                error_message: v.error_message,
                download_url,
            })
        }
        Ok(None) => None,
        Err(e) => {
            tracing::error!("Failed to load latest recording for show {}: {e}", id);
            None
        }
    };
    // Several parts: the show recording is their joined file, so its length
    // and download replace the latest part's.
    if let Some(info) = latest_recording.as_mut().filter(|_| !is_picked_join) {
        match crate::recording_edit::joined_show_file(&state, id).await {
            Ok(Some(joined)) => {
                info.duration_ms = joined.duration_ms;
                info.download_url = storage::get_presigned_url(&state, &joined.key, 3600 * 24)
                    .await
                    .ok();
            }
            Ok(None) => {}
            Err(e) => tracing::error!("Failed to load the joined recording for show {id}: {e}"),
        }
    }

    // The recording editor's state. A load failure must not break the page.
    let edit = match crate::recording_edit::view(&state, &show).await {
        Ok(edit) if edit.status != "none" => Some(edit),
        Ok(_) => None,
        Err(e) => {
            tracing::error!("Failed to load the recording edit for show {}: {e}", id);
            None
        }
    };

    // The picked file as SoundCloud gets it. A failure must not break the page.
    let recording_source = crate::recording_edit::picked_source(&show);
    let upload = match crate::recording_edit::upload_source(&state, &show).await {
        Ok(upload) => Some(upload),
        Err(e) => {
            tracing::error!("Failed to load the upload file for show {}: {e}", id);
            None
        }
    };
    let soundcloud_current = match (&show.soundcloud_track_id, &show.soundcloud_source_key) {
        (Some(_), Some(sent)) => upload
            .as_ref()
            .map(|now| now.as_ref().is_some_and(|u| &u.file.key == sent)),
        _ => None,
    };
    let (mut recording_download_url, mut recording_original_download_url) = (None, None);
    if let Some(Some(upload)) = &upload {
        let file = &upload.file;
        recording_download_url =
            storage::get_download_url(&state, &file.bucket, &file.key, &file.filename, 3600 * 24)
                .await
                .ok();
        if upload.edited {
            if let Ok(Some(f)) =
                crate::recording_edit::resolve_file(&state, &show, upload.source).await
            {
                recording_original_download_url =
                    storage::get_download_url(&state, &f.bucket, &f.key, &f.filename, 3600 * 24)
                        .await
                        .ok();
            }
        }
    }

    // Episode view of the host flow: its Show, status and set length.
    let view: EpisodeViewRow = sqlx::query_as(
        "SELECT t.slug AS series_slug, t.name AS series_name, t.end_time AS rhythm_end, \
                t.cover_key AS series_cover_key, \
                t.instagram_handles AS series_instagram_handles, \
                s.prerecorded_duration_secs, s.live_ended_at, \
                s.live_recorded, s.studio_log, \
                s.cover_generated_at IS NOT s.cover_copied_at AS own_cover \
         FROM shows s LEFT JOIN show_templates t ON t.id = s.template_id WHERE s.id = ?",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await?;
    let on_air = super::series::on_air_show_id(&state).await == Some(id);
    let episode_end = crate::series::ended_by_host(
        crate::series::episode_end_utc(
            &show.date,
            show.start_time.as_deref(),
            show.end_time.as_deref(),
            view.rhythm_end.as_deref(),
        ),
        view.live_ended_at.as_deref(),
    );
    let episode_status = crate::series::episode_status(
        episode_end,
        crate::series::on_air_for_status(on_air, view.live_ended_at.as_deref()),
        chrono::Utc::now(),
    );
    let series_cover_url = match &view.series_cover_key {
        Some(key) => storage::get_presigned_url(&state, key, 3600).await.ok(),
        None => None,
    };
    let series_cover_srcset = view
        .series_cover_key
        .as_deref()
        .map(|key| crate::thumbs::srcset(&state, key));

    Ok(Json(ShowDetailResponse {
        id: show.id,
        title: show.title,
        date: show.date,
        start_time: show.start_time,
        end_time: show.end_time,
        description: show.description,
        ai_bio: show.ai_bio,
        status: show.status,
        show_type: show.show_type,
        created_at: show.created_at,
        updated_at: show.updated_at,
        artists,
        available_artists,
        artists_left,
        cover_url,
        cover_srcset,
        own_cover: view.own_cover,
        collage_url,
        cover_generated_at: show.cover_generated_at,
        active_overlay_preset_id: show.active_overlay_preset_id,
        recording_url,
        recording_peaks_url,
        recording_filename: show.recording_filename,
        instagram_posted_at: show.instagram_posted_at,
        instagram_post_url: show.instagram_post_url,
        soundcloud_track_id: show.soundcloud_track_id,
        soundcloud_url: show.soundcloud_url,
        soundcloud_uploaded_at: show.soundcloud_uploaded_at,
        soundcloud_public: show.soundcloud_public,
        prerecorded_key: show.prerecorded_key,
        prerecorded_filename: show.prerecorded_filename,
        prerecorded_confirmed_at: show.prerecorded_confirmed_at,
        prerecorded_url,
        host_user_id,
        host_username,
        host_has_logged_in,
        available_hosts,
        stream_mode: show.stream_mode,
        created_by: show.created_by,
        hosts: episode_hosts,
        can_edit: access.is_some(),
        can_manage: access == Some(hosts::EpisodeAccess::Manage),
        latest_recording,
        series_slug: view.series_slug,
        series_name: view.series_name,
        series_instagram_handles: crate::announcements::handles(
            view.series_instagram_handles.as_deref().unwrap_or_default(),
        ),
        series_cover_url,
        series_cover_srcset,
        episode_status,
        episode_status_label: episode_status.label(),
        on_air,
        prerecorded_duration_secs: view.prerecorded_duration_secs,
        live_ended_at: view.live_ended_at,
        live_recorded: view.live_recorded,
        studio_log: crate::studio_log::parse(view.studio_log.as_deref()),
        listener_samples: crate::studio_log::listener_samples(&state.db, id).await?,
        recording_edited_at: edit.as_ref().and_then(|e| e.rendered_at.clone()),
        edited_recording_url: edit.as_ref().and_then(|e| e.edited_url.clone()),
        recording_edited_seconds: edit.as_ref().and_then(|e| e.edited_seconds),
        recording_edit_status: edit.map(|e| e.status),
        recording_source,
        recording_download_url,
        recording_original_download_url,
        soundcloud_source: show.soundcloud_source,
        soundcloud_edited: show.soundcloud_edited.unwrap_or(false),
        soundcloud_current,
    }))
}

/// The host-flow part of a show's detail: its Show, published state and set length.
#[derive(sqlx::FromRow)]
struct EpisodeViewRow {
    series_slug: Option<String>,
    series_name: Option<String>,
    series_instagram_handles: Option<String>,
    series_cover_key: Option<String>,
    rhythm_end: Option<String>,
    prerecorded_duration_secs: Option<i64>,
    live_ended_at: Option<String>,
    live_recorded: Option<bool>,
    studio_log: Option<String>,
    own_cover: bool,
}

/// A show's time window in local (Berlin) wall-clock time. An end at or
/// before the start is on the next day, as the scheduler reads it; a missing
/// end makes the window a point at its start. `None` for a bad date or time.
pub(crate) fn show_window(
    date: &str,
    start_time: &str,
    end_time: Option<&str>,
) -> Option<(chrono::NaiveDateTime, chrono::NaiveDateTime)> {
    let day = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let start = crate::series::parse_hhmm(start_time)?;
    let from = day.and_time(start);
    let to = match end_time.and_then(crate::series::parse_hhmm) {
        Some(end) if end > start => day.and_time(end),
        Some(end) => day.succ_opt()?.and_time(end),
        None => from,
    };
    Some((from, to))
}

/// Whether two show windows clash: half-open overlap, and equal starts always
/// clash (two shows booked at the same time, also without end times).
pub(crate) fn windows_overlap(
    a: (chrono::NaiveDateTime, chrono::NaiveDateTime),
    b: (chrono::NaiveDateTime, chrono::NaiveDateTime),
) -> bool {
    (a.0 < b.1 && b.0 < a.1) || a.0 == b.0
}

/// The shortest and the longest show a host can book or set as a rhythm.
pub(crate) const MIN_SHOW_MINUTES: i64 = 15;
pub(crate) const MAX_SHOW_HOURS: i64 = 12;

/// Start and end as "HH:MM". An end at or before the start is on the next
/// day, so a show can pass midnight. It runs 15 minutes to 12 hours.
pub(crate) fn check_show_times(start_time: &str, end_time: &str) -> Result<()> {
    let (Some(start), Some(end)) = (
        crate::series::parse_hhmm(start_time),
        crate::series::parse_hhmm(end_time),
    ) else {
        return Err(AppError::BadRequest(
            "Start and end time must be HH:MM".to_string(),
        ));
    };
    let mut length = end - start;
    if length <= chrono::Duration::zero() {
        length += chrono::Duration::days(1);
    }
    if length < chrono::Duration::minutes(MIN_SHOW_MINUTES) {
        return Err(AppError::BadRequest(
            "The end must be at least 15 minutes after the start".to_string(),
        ));
    }
    if length > chrono::Duration::hours(MAX_SHOW_HOURS) {
        return Err(AppError::BadRequest(
            "A show can be 12 h at most".to_string(),
        ));
    }
    Ok(())
}

/// A booked show with a start time, as the clash checks read it.
#[derive(Debug, sqlx::FromRow)]
pub(crate) struct BookedShow {
    pub id: i64,
    pub title: String,
    pub date: String,
    pub start_time: String,
    pub end_time: Option<String>,
}

/// Every other show whose window clashes with `window`. It looks at the day
/// before (an overnight show reaches into `date`), `date` and the day after
/// (this window may pass midnight). `exclude_id` skips the show being edited.
pub(crate) async fn clashing_shows(
    state: &AppState,
    date: chrono::NaiveDate,
    window: (chrono::NaiveDateTime, chrono::NaiveDateTime),
    exclude_id: Option<i64>,
) -> Result<Vec<BookedShow>> {
    let day = |d: Option<chrono::NaiveDate>| d.unwrap_or(date).format("%Y-%m-%d").to_string();
    let others: Vec<BookedShow> = sqlx::query_as(
        "SELECT id, title, date, start_time, end_time FROM shows \
         WHERE date BETWEEN ? AND ? AND id != ? AND start_time IS NOT NULL",
    )
    .bind(day(date.pred_opt()))
    .bind(day(date.succ_opt()))
    .bind(exclude_id.unwrap_or(-1))
    .fetch_all(&state.db)
    .await?;
    Ok(others
        .into_iter()
        .filter(|other| {
            show_window(&other.date, &other.start_time, other.end_time.as_deref())
                .is_some_and(|w| windows_overlap(window, w))
        })
        .collect())
}

/// The first other show whose window clashes with `window` (title, date).
/// See [`clashing_shows`].
pub(crate) async fn clashing_show(
    state: &AppState,
    date: chrono::NaiveDate,
    window: (chrono::NaiveDateTime, chrono::NaiveDateTime),
    exclude_id: Option<i64>,
) -> Result<Option<(String, String)>> {
    Ok(clashing_shows(state, date, window, exclude_id)
        .await?
        .into_iter()
        .next()
        .map(|show| (show.title, show.date)))
}

/// Book Slot may book over a show that started at least this long ago and
/// has not been on air for this long: it was booked, but nobody came.
pub(crate) const TAKE_OVER_IDLE_MINUTES: i64 = 10;

/// The scheduler loop (every 30 s): note the episode on air in
/// `shows.on_air_at`, so [`can_take_over`] knows when it was last on air,
/// with or without listeners.
pub(crate) async fn note_on_air(state: &AppState, now: chrono::DateTime<chrono::Utc>) {
    let Some(show_id) = super::series::on_air_show_id(state).await else {
        return;
    };
    let result = sqlx::query("UPDATE shows SET on_air_at = ? WHERE id = ?")
        .bind(now.to_rfc3339())
        .bind(show_id)
        .execute(&state.db)
        .await;
    if let Err(e) = result {
        tracing::warn!("Could not note show {show_id} as on air: {e}");
    }
}

/// Whether another host may book over this show: it started at least
/// [`TAKE_OVER_IDLE_MINUTES`] ago, it is not on air (a dropped stream counts
/// as on air for the reconnect grace), and it was not on air in that time
/// (`on_air_at`, see [`note_on_air`]).
pub(crate) async fn can_take_over(
    state: &AppState,
    show_id: i64,
    date: &str,
    start_time: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<bool> {
    let idle_since = now - chrono::Duration::minutes(TAKE_OVER_IDLE_MINUTES);
    if crate::scheduler::show_start_utc(date, start_time).is_none_or(|start| start > idle_since) {
        return Ok(false);
    }
    if super::series::on_air_show_id(state).await == Some(show_id) {
        return Ok(false);
    }
    let on_air_at: Option<String> = sqlx::query_scalar("SELECT on_air_at FROM shows WHERE id = ?")
        .bind(show_id)
        .fetch_optional(&state.db)
        .await?
        .flatten();
    let on_air_lately = on_air_at
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(&at).ok())
        .is_some_and(|at| at > idle_since);
    Ok(!on_air_lately)
}

/// Reject if the proposed window overlaps another show, also one that passes
/// midnight. `exclude_id` skips the show being edited (so it never clashes
/// with itself). No start time or a bad date → nothing to check.
pub(crate) async fn ensure_no_show_conflict(
    state: &AppState,
    date: &str,
    start_time: Option<&str>,
    end_time: Option<&str>,
    exclude_id: Option<i64>,
) -> Result<()> {
    let Some(start) = start_time else {
        return Ok(());
    };
    let (Ok(day), Some(window)) = (
        chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d"),
        show_window(date, start, end_time),
    ) else {
        return Ok(());
    };
    if let Some((title, other_date)) = clashing_show(state, day, window, exclude_id).await? {
        return Err(AppError::Conflict(format!(
            "This time overlaps an existing show \"{}\" on {}",
            title, other_date
        )));
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct BookedRow {
    id: i64,
    date: String,
    start_time: String,
    end_time: Option<String>,
    name: String,
    title: String,
    stream_mode: Option<String>,
    series_id: Option<i64>,
    owner: Option<String>,
    host: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BookedTimesQuery {
    from: String,
    to: String,
}

/// The longest range `GET /api/booked-times` answers.
const BOOKED_TIMES_MAX_DAYS: i64 = 62;

/// GET /api/booked-times?from=YYYY-MM-DD&to=YYYY-MM-DD — the date, start and
/// end of every booked show from the day before `from` (an overnight show
/// reaches into `from`) to `to`, so Book Slot can mark taken times. `name`
/// is the Show's name, else the show's own title. `take_over` marks a show
/// another host may book over ([`can_take_over`]). Hosts and admins.
pub async fn api_booked_times(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<BookedTimesQuery>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let parse = |v: &str| {
        chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d")
            .map_err(|_| AppError::BadRequest("from and to must be YYYY-MM-DD".to_string()))
    };
    let (from, to) = (parse(&query.from)?, parse(&query.to)?);
    if to < from || (to - from).num_days() > BOOKED_TIMES_MAX_DAYS {
        return Err(AppError::BadRequest(format!(
            "to must be after from, at most {BOOKED_TIMES_MAX_DAYS} days"
        )));
    }
    let first = from.pred_opt().unwrap_or(from);
    let rows: Vec<BookedRow> = sqlx::query_as(
        "SELECT s.id, s.date, s.start_time, s.end_time, COALESCE(t.name, s.title) AS name, \
                s.title, s.stream_mode, t.id AS series_id, o.username AS owner, h.username AS host \
         FROM shows s LEFT JOIN show_templates t ON t.id = s.template_id \
         LEFT JOIN users o ON o.id = t.owner_user_id LEFT JOIN users h ON h.id = s.host_user_id \
         WHERE s.date BETWEEN ? AND ? AND s.start_time IS NOT NULL ORDER BY s.date, s.start_time",
    )
    .bind(first.format("%Y-%m-%d").to_string())
    .bind(to.format("%Y-%m-%d").to_string())
    .fetch_all(&state.db)
    .await?;
    let now = chrono::Utc::now();
    let names = hosts::HostNames::load(&state.db).await?;
    let mut times = Vec::with_capacity(rows.len());
    for r in rows {
        let take_over = can_take_over(&state, r.id, &r.date, &r.start_time, now).await?;
        let hosts = match (&r.owner, r.series_id) {
            (Some(owner), Some(series)) => names.of_episode(owner, series, r.id),
            _ => r.host.iter().cloned().collect(),
        };
        let (mode, mode_label) = crate::series::mode_of(r.stream_mode.as_deref());
        times.push(serde_json::json!({
            "id": r.id, "date": r.date, "start_time": r.start_time, "end_time": r.end_time,
            "name": r.name, "take_over": take_over,
            // For the Schedule: the episode, its mode and hosts, and whether it is the caller's.
            "title": r.title, "mode": mode, "mode_label": mode_label,
            "mine": hosts.contains(&user.username), "hosts": hosts,
        }));
    }
    Ok(Json(serde_json::json!({ "times": times })))
}

#[derive(Debug, Deserialize)]
pub struct CreateShowRequest {
    title: String,
    date: String,
    description: Option<String>,
    show_type: Option<String>,
    start_time: Option<String>,
    end_time: Option<String>,
    /// Optional show template (owned by the caller) to seed the cover from.
    template_id: Option<i64>,
    /// Optional user to present the show. Admins only; ignored for hosts (who
    /// always self-assign).
    host_user_id: Option<i64>,
    /// Intended delivery: "live" or "prerecorded". Defaults to "live".
    stream_mode: Option<String>,
}

/// Default show type for host-created shows. Hosts can't pick a type, and host
/// assignment is reserved for non-UNHEARD shows (see `api_show_assign_host`).
pub(crate) const HOST_DEFAULT_SHOW_TYPE: &str = "external";

pub async fn api_create_show(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateShowRequest>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let is_admin = user.role_enum().can_access_admin();

    // If a template is referenced, it must exist and be owned by the caller.
    // We use its cover (if any) for the new show.
    let template_cover_key: Option<String> = if let Some(template_id) = req.template_id {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "SELECT cover_key FROM show_templates WHERE id = ? AND owner_user_id = ?",
        )
        .bind(template_id)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await?;
        match row {
            Some((cover_key,)) => cover_key,
            None => return Err(AppError::NotFound("Template not found".to_string())),
        }
    } else {
        None
    };

    // Hosts get a constrained show: forced type, no description / end time. They
    // host the show themselves or assign a guest they created. Admins get full
    // control over every field.
    let (show_type, description, end_time, host_user_id) = if is_admin {
        let show_type = req.show_type.as_deref().unwrap_or("unheard");
        if !matches!(show_type, "unheard" | "brunchtime" | "external") {
            return Err(AppError::BadRequest(format!(
                "Invalid show_type: '{}'. Must be 'unheard', 'brunchtime', or 'external'",
                show_type
            )));
        }
        // Validate the assignee exists, if one was provided.
        if let Some(host_user_id) = req.host_user_id {
            let exists: Option<(i64,)> = sqlx::query_as("SELECT id FROM users WHERE id = ?")
                .bind(host_user_id)
                .fetch_optional(&state.db)
                .await?;
            if exists.is_none() {
                return Err(AppError::BadRequest("Assignee user not found".to_string()));
            }
        }
        (
            show_type.to_string(),
            req.description.clone(),
            req.end_time.clone(),
            req.host_user_id,
        )
    } else {
        // A host may host the show themselves (default) or hand it to a guest
        // they created. Any other assignee is rejected.
        let host_user_id = match req.host_user_id {
            None => user.id,
            Some(hid) if hid == user.id => user.id,
            Some(hid) => {
                let is_own_guest: Option<(i64,)> = sqlx::query_as(
                    "SELECT id FROM users WHERE id = ? AND role = 'guest' AND created_by = ?",
                )
                .bind(hid)
                .bind(user.id)
                .fetch_optional(&state.db)
                .await?;
                if is_own_guest.is_none() {
                    return Err(AppError::Forbidden(
                        "You can only assign yourself or a guest you created as host".to_string(),
                    ));
                }
                hid
            }
        };
        (
            HOST_DEFAULT_SHOW_TYPE.to_string(),
            None,
            None,
            Some(host_user_id),
        )
    };

    // Delivery mode: accept only the two known values, default to "live".
    let stream_mode = match req.stream_mode.as_deref() {
        Some("prerecorded") => "prerecorded",
        _ => "live",
    };

    // Refuse to double-book a slot: the new window must not overlap another show
    // on the same date.
    ensure_no_show_conflict(
        &state,
        &req.date,
        req.start_time.as_deref(),
        end_time.as_deref(),
        None,
    )
    .await?;

    let result = sqlx::query(
        "INSERT INTO shows (title, date, description, status, show_type, start_time, end_time, host_user_id, stream_mode, created_by, template_id) VALUES (?, ?, ?, 'scheduled', ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&req.title)
    .bind(&req.date)
    .bind(&description)
    .bind(&show_type)
    .bind(&req.start_time)
    .bind(&end_time)
    .bind(host_user_id)
    .bind(stream_mode)
    .bind(user.id)
    // Validated above: the template exists and belongs to the caller.
    .bind(req.template_id)
    .execute(&state.db)
    .await?;

    let show_id = result.last_insert_rowid();
    crate::reruns::after_booking(&state.db, show_id).await;

    // Seed the cover synchronously so it's ready when the frontend loads: prefer
    // the chosen template's cover, otherwise fall back to the default cover.
    let copied_key = match &template_cover_key {
        Some(tpl_key) => copy_template_cover_to_show(&state, tpl_key, show_id).await,
        None => None,
    };
    let copied_key = match copied_key {
        Some(key) => Some(key),
        None => copy_default_cover_to_show(&state, show_id).await,
    };
    let cover_url = if let Some(key) = copied_key {
        storage::get_presigned_url(&state, &key, 3600).await.ok()
    } else {
        None
    };

    // Fetch the cover_generated_at timestamp we just set
    let cover_generated_at: Option<String> =
        sqlx::query_scalar("SELECT cover_generated_at FROM shows WHERE id = ?")
            .bind(show_id)
            .fetch_optional(&state.db)
            .await?
            .flatten();

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({
            "id": show_id,
            "title": req.title,
            "date": req.date,
            "description": description,
            "status": "scheduled",
            "show_type": show_type,
            "start_time": req.start_time,
            "end_time": end_time,
            "host_user_id": host_user_id,
            "stream_mode": stream_mode,
            "cover_url": cover_url,
            "cover_generated_at": cover_generated_at,
        })),
    ))
}

// ============================================================================
// Show Templates — reusable (name + cover + description) bundles, per user
// ============================================================================

#[derive(Debug, Serialize)]
pub struct ShowTemplateItem {
    id: i64,
    name: String,
    description: Option<String>,
    cover_url: Option<String>,
    created_at: String,
}

/// GET /api/show-templates — list the current user's templates (with presigned covers).
pub async fn api_list_show_templates(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;

    let templates: Vec<models::ShowTemplate> = sqlx::query_as(
        "SELECT * FROM show_templates WHERE owner_user_id = ? ORDER BY created_at DESC, id DESC",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;

    let mut items = Vec::with_capacity(templates.len());
    for t in templates {
        let cover_url = match &t.cover_key {
            Some(key) => storage::get_presigned_url(&state, key, 3600).await.ok(),
            None => None,
        };
        items.push(ShowTemplateItem {
            id: t.id,
            name: t.name,
            description: t.description,
            cover_url,
            created_at: t.created_at,
        });
    }

    Ok(Json(serde_json::json!({ "templates": items })))
}

#[derive(Debug, Deserialize)]
pub struct CreateShowTemplateRequest {
    name: String,
    description: Option<String>,
}

/// POST /api/show-templates — create a template owned by the current user.
pub async fn api_create_show_template(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateShowTemplateRequest>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;

    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest(
            "Template name is required".to_string(),
        ));
    }

    // Every template is a show series, so it gets a slug like one.
    let (id, slug) =
        crate::series::insert_series(&state.db, user.id, name, req.description.as_deref(), None)
            .await?;

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({
            "id": id,
            "slug": slug,
            "name": name,
            "description": req.description,
        })),
    ))
}

/// POST /api/show-templates/:id/cover — upload a cover image for a template.
pub async fn api_upload_template_cover(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;

    // Template must exist and be owned by the caller.
    let owned: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM show_templates WHERE id = ? AND owner_user_id = ?")
            .bind(id)
            .bind(user.id)
            .fetch_optional(&state.db)
            .await?;
    if owned.is_none() {
        return Err(AppError::NotFound("Template not found".to_string()));
    }

    let mut file_data: Option<Vec<u8>> = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart field: {}", e)))?
    {
        if field.name().unwrap_or("") == "file" {
            file_data = Some(
                field
                    .bytes()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("Failed to read file: {}", e)))?
                    .to_vec(),
            );
        }
    }

    let data = file_data.ok_or_else(|| AppError::BadRequest("No file provided".to_string()))?;

    let key = storage::upload_template_cover(&state, id, data).await?;
    sqlx::query(
        "UPDATE show_templates SET cover_key = ?, updated_at = datetime('now') WHERE id = ?",
    )
    .bind(&key)
    .bind(id)
    .execute(&state.db)
    .await?;

    let cover_url = storage::get_presigned_url(&state, &key, 3600).await.ok();

    Ok(Json(serde_json::json!({
        "success": true,
        "cover_url": cover_url,
    })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateShowRequest {
    title: Option<String>,
    date: Option<String>,
    description: Option<String>,
    ai_bio: Option<String>,
    show_type: Option<String>,
    start_time: Option<String>,
    end_time: Option<String>,
    stream_mode: Option<String>,
}

pub async fn api_update_show(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<UpdateShowRequest>,
) -> Result<impl IntoResponse> {
    // Admins (any show) or the assigned host (their own show) may update.
    let (user, existing) = require_show_editor(&state, &headers, id).await?;

    // show_type and ai_bio are admin-only fields; hosts have no UI for them.
    if !user.role_enum().can_access_admin() && (req.show_type.is_some() || req.ai_bio.is_some()) {
        return Err(AppError::Forbidden(
            "Only admins can change show type or AI bio".to_string(),
        ));
    }

    // A host moves or switches an episode only before it starts.
    let moves = req.date.is_some()
        || req.start_time.is_some()
        || req.end_time.is_some()
        || req.stream_mode.is_some();
    if moves && !user.role_enum().can_access_admin() {
        let start = existing
            .start_time
            .as_deref()
            .and_then(|t| crate::scheduler::show_start_utc(&existing.date, t));
        if start.is_some_and(|start| chrono::Utc::now() >= start) {
            return Err(AppError::BadRequest(
                "Date, time and mode can only change before the episode starts".to_string(),
            ));
        }
    }

    // Build dynamic update query
    let mut updates = Vec::new();
    let mut binds: Vec<String> = Vec::new();

    if let Some(title) = &req.title {
        updates.push("title = ?");
        binds.push(title.clone());
    }
    if let Some(date) = &req.date {
        updates.push("date = ?");
        binds.push(date.clone());
    }
    if let Some(description) = &req.description {
        updates.push("description = ?");
        binds.push(description.clone());
    }
    if let Some(ai_bio) = &req.ai_bio {
        updates.push("ai_bio = ?");
        binds.push(ai_bio.clone());
    }
    if let Some(show_type) = &req.show_type {
        if !matches!(show_type.as_str(), "unheard" | "brunchtime" | "external") {
            return Err(AppError::BadRequest(format!(
                "Invalid show_type: '{}'. Must be 'unheard', 'brunchtime', or 'external'",
                show_type
            )));
        }
        updates.push("show_type = ?");
        binds.push(show_type.clone());
    }
    if let Some(start_time) = &req.start_time {
        updates.push("start_time = ?");
        binds.push(start_time.clone());
    }
    if let Some(end_time) = &req.end_time {
        updates.push("end_time = ?");
        binds.push(end_time.clone());
    }
    if let Some(stream_mode) = &req.stream_mode {
        if !matches!(stream_mode.as_str(), "live" | "prerecorded") {
            return Err(AppError::BadRequest(format!(
                "Invalid stream_mode: '{}'. Must be 'live' or 'prerecorded'",
                stream_mode
            )));
        }
        updates.push("stream_mode = ?");
        binds.push(stream_mode.clone());
        // "Confirmed" means "plays the file at air time". Live keeps the file
        // unconfirmed; switching back to Pre-recorded confirms a kept file.
        let was = existing.stream_mode.as_deref();
        if stream_mode == "live" && was == Some("prerecorded") {
            updates.push("prerecorded_confirmed_at = NULL");
        } else if stream_mode == "prerecorded"
            && was != Some("prerecorded")
            && existing.prerecorded_key.is_some()
        {
            updates.push("prerecorded_confirmed_at = ?");
            binds.push(chrono::Utc::now().to_rfc3339());
        }
    }

    if updates.is_empty() {
        return Err(AppError::BadRequest("No fields to update".to_string()));
    }

    // If the schedule window is being touched, make sure it doesn't collide with
    // another show. Fall back to the show's current values for fields left unset.
    if req.date.is_some() || req.start_time.is_some() || req.end_time.is_some() {
        let date = req.date.as_deref().unwrap_or(&existing.date);
        let start_time = req.start_time.as_deref().or(existing.start_time.as_deref());
        let end_time = req.end_time.as_deref().or(existing.end_time.as_deref());
        ensure_no_show_conflict(&state, date, start_time, end_time, Some(id)).await?;
    }

    let query_str = format!("UPDATE shows SET {} WHERE id = ?", updates.join(", "));
    let mut query = sqlx::query(&query_str);
    for bind in &binds {
        query = query.bind(bind);
    }
    query = query.bind(id);
    query.execute(&state.db).await?;
    if req.date.is_some() || req.start_time.is_some() || req.end_time.is_some() {
        crate::reruns::after_move(&state.db, id).await;
    }
    // A new date or start: the booked post times no longer fit. A new end keeps them.
    let start_moved = req.date.as_deref().is_some_and(|d| d != existing.date)
        || req
            .start_time
            .as_deref()
            .is_some_and(|t| Some(t) != existing.start_time.as_deref());
    if start_moved {
        crate::announcement_send::unset_after_move(&state.db, id).await?;
    }

    // Return updated show
    let show: models::Show = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;

    Ok(Json(serde_json::json!({
        "id": show.id,
        "title": show.title,
        "date": show.date,
        "description": show.description,
        "status": show.status,
    })))
}

pub async fn api_delete_show(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    // Admins (any show), or the host/creator of this show, may delete it;
    // an episode co-host may not.
    require_show_manager(&state, &headers, id).await?;

    // Delete the show from database
    sqlx::query("DELETE FROM shows WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;

    // Delete cover from S3 (ignore errors - cover may not exist)
    let _ = storage::delete_show_cover(&state, id).await;

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Show Active Overlay Preset
// ============================================================================

pub async fn api_set_show_active_preset(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<SetActivePresetRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Verify show exists
    let show_exists: bool = sqlx::query_scalar("SELECT COUNT(*) > 0 FROM shows WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    if !show_exists {
        return Err(AppError::NotFound("Show not found".to_string()));
    }

    // Validate preset exists if setting one
    if let Some(preset_id) = req.preset_id {
        let preset_exists: bool =
            sqlx::query_scalar("SELECT COUNT(*) > 0 FROM overlay_presets WHERE id = ?")
                .bind(preset_id)
                .fetch_one(&state.db)
                .await?;
        if !preset_exists {
            return Err(AppError::BadRequest("Overlay preset not found".to_string()));
        }
    }

    // Update the active preset
    sqlx::query(
        "UPDATE shows SET active_overlay_preset_id = ?, updated_at = datetime('now') WHERE id = ?",
    )
    .bind(req.preset_id)
    .bind(id)
    .execute(&state.db)
    .await?;

    // Re-render the cover with the new preset (or plain collage if cleared)
    let _ = do_regenerate_show_cover(&state, id).await;

    Ok(Json(serde_json::json!({ "success": true })))
}

/// POST /api/shows/:id/regenerate-cover
/// Explicitly trigger cover regeneration (plain collage + overlay if preset is set).
/// Used by the Overlay Editor when the collage image doesn't exist yet.
pub async fn api_regenerate_show_cover(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Verify show exists
    let show_exists: bool = sqlx::query_scalar("SELECT COUNT(*) > 0 FROM shows WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    if !show_exists {
        return Err(AppError::NotFound("Show not found".to_string()));
    }

    let cover_url = do_regenerate_show_cover(&state, id).await;

    Ok(Json(serde_json::json!({
        "success": true,
        "cover_url": cover_url
    })))
}

#[derive(Debug, Deserialize)]
pub struct AssignArtistToShowRequest {
    artist_id: i64,
}

/// Assign an artist to a show (from the show's perspective)
pub async fn api_show_assign_artist(
    State(state): State<Arc<AppState>>,
    Path(show_id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<AssignArtistToShowRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Check current assignment count
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM artist_show_assignments WHERE show_id = ?")
            .bind(show_id)
            .fetch_one(&state.db)
            .await?;

    if count >= 4 {
        return Err(AppError::BadRequest(
            "Show already has 4 artists assigned".to_string(),
        ));
    }

    sqlx::query(
        "INSERT OR IGNORE INTO artist_show_assignments (artist_id, show_id, sort_order) \
         VALUES (?, ?, (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM artist_show_assignments WHERE show_id = ?))",
    )
    .bind(req.artist_id)
    .bind(show_id)
    .bind(show_id)
    .execute(&state.db)
    .await?;

    // Fetch the artist with file keys to return
    let artist: ArtistWithFileKeys = sqlx::query_as(
        "SELECT id, name, pronouns, pic_key, pic_cropped_key, pic_overlay_key, voice_message_key, track1_key, track2_key FROM artists WHERE id = ?"
    )
    .bind(req.artist_id)
    .fetch_one(&state.db)
    .await?;

    // Generate presigned URLs
    let pic_url = if let Some(ref key) = artist.pic_cropped_key {
        storage::get_presigned_url(&state, key, 3600).await.ok()
    } else {
        None
    };
    let voice_url = if let Some(ref key) = artist.voice_message_key {
        storage::get_presigned_url(&state, key, 3600).await.ok()
    } else {
        None
    };
    let track1_url = if let Some(ref key) = artist.track1_key {
        storage::get_presigned_url(&state, key, 3600).await.ok()
    } else {
        None
    };
    let track2_url = if let Some(ref key) = artist.track2_key {
        storage::get_presigned_url(&state, key, 3600).await.ok()
    } else {
        None
    };
    // Try to get peaks URLs
    let track1_peaks_url = if let Some(ref key) = artist.track1_key {
        let peaks_key = derive_peaks_key(key);
        storage::get_presigned_url(&state, &peaks_key, 3600)
            .await
            .ok()
    } else {
        None
    };
    let track2_peaks_url = if let Some(ref key) = artist.track2_key {
        let peaks_key = derive_peaks_key(key);
        storage::get_presigned_url(&state, &peaks_key, 3600)
            .await
            .ok()
    } else {
        None
    };
    let voice_peaks_url = if let Some(ref key) = artist.voice_message_key {
        let peaks_key = derive_peaks_key(key);
        storage::get_presigned_url(&state, &peaks_key, 3600)
            .await
            .ok()
    } else {
        None
    };

    let assigned_artist = AssignedArtistInfo {
        id: artist.id,
        name: artist.name,
        pronouns: artist.pronouns,
        pic_url,
        pic_srcset: artist
            .pic_cropped_key
            .as_deref()
            .map(|key| crate::thumbs::srcset(&state, key)),
        voice_url,
        track1_url,
        track2_url,
        track1_peaks_url,
        track2_peaks_url,
        voice_peaks_url,
        has_pic: artist.pic_key.is_some(),
    };

    // Schedule debounced cover regeneration (async, non-blocking)
    let state_for_bio = state.clone();
    schedule_cover_regeneration(state, show_id);

    // Generate AI show bio from assigned artists' bios (background)
    tokio::spawn(async move {
        if let Err(e) = ai::generate_and_store_show_bio(&state_for_bio, show_id).await {
            tracing::error!("Failed to generate show bio for show {}: {}", show_id, e);
        }
    });

    Ok(Json(
        serde_json::json!({ "success": true, "artist": assigned_artist }),
    ))
}

/// Unassign an artist from a show (from the show's perspective)
pub async fn api_show_unassign_artist(
    State(state): State<Arc<AppState>>,
    Path((show_id, artist_id)): Path<(i64, i64)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    sqlx::query("DELETE FROM artist_show_assignments WHERE show_id = ? AND artist_id = ?")
        .bind(show_id)
        .bind(artist_id)
        .execute(&state.db)
        .await?;

    // Schedule debounced cover regeneration (async, non-blocking)
    let state_for_bio = state.clone();
    schedule_cover_regeneration(state, show_id);

    // Regenerate AI show bio from remaining artists' bios (background)
    tokio::spawn(async move {
        if let Err(e) = ai::generate_and_store_show_bio(&state_for_bio, show_id).await {
            tracing::error!("Failed to generate show bio for show {}: {}", show_id, e);
        }
    });

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Show Host Assignment (external/brunchtime shows)
// ============================================================================

#[derive(Debug, Deserialize)]
pub struct AssignHostRequest {
    user_id: i64,
}

/// Assign a host user to a show (for external/brunchtime shows)
pub async fn api_show_assign_host(
    State(state): State<Arc<AppState>>,
    Path(show_id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<AssignHostRequest>,
) -> Result<impl IntoResponse> {
    // Admins, or the show's creator, may (re)assign the host.
    let (editor, show) = require_show_manager(&state, &headers, show_id).await?;
    let editor_is_admin = editor.role_enum().can_access_admin();

    if show.show_type == "unheard" {
        return Err(AppError::BadRequest(
            "UNHEARD shows use artist assignments, not host assignments".to_string(),
        ));
    }

    // Verify the target user exists.
    let user: models::User = sqlx::query_as("SELECT * FROM users WHERE id = ?")
        .bind(req.user_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("User not found".to_string()))?;

    if editor_is_admin {
        // Admins may assign any host/admin user.
        if user.role != "host" && user.role != "admin" {
            return Err(AppError::BadRequest(
                "Only users with role 'host' or 'admin' can be assigned to shows".to_string(),
            ));
        }
    } else {
        // A host creator may only toggle the host between themselves and a guest
        // they created for this show.
        let is_self = user.id == editor.id;
        let is_own_guest = user.role == "guest" && user.created_by == Some(editor.id);
        if !is_self && !is_own_guest {
            return Err(AppError::Forbidden(
                "You can only assign yourself or a guest you created as host".to_string(),
            ));
        }
    }

    sqlx::query("UPDATE shows SET host_user_id = ?, updated_at = datetime('now') WHERE id = ?")
        .bind(req.user_id)
        .bind(show_id)
        .execute(&state.db)
        .await?;

    Ok(Json(serde_json::json!({
        "success": true,
        "host_user_id": req.user_id,
        "host_username": user.username,
    })))
}

/// Unassign the host from a show
pub async fn api_show_unassign_host(
    State(state): State<Arc<AppState>>,
    Path(show_id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    // Admins or the show's creator may clear the host.
    require_show_manager(&state, &headers, show_id).await?;

    sqlx::query("UPDATE shows SET host_user_id = NULL, updated_at = datetime('now') WHERE id = ?")
        .bind(show_id)
        .execute(&state.db)
        .await?;

    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Users API
// ============================================================================

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct UserListItem {
    id: i64,
    username: String,
    role: String,
    expires_at: Option<String>,
    created_at: String,
    /// UTC. `None`: never logged in.
    last_online_at: Option<String>,
    linked_artist_id: Option<i64>,
    linked_artist_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct UsersListResponse {
    users: Vec<UserListItem>,
}

pub async fn api_users_list(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let users: Vec<UserListItem> = sqlx::query_as(
        "SELECT u.id, u.username, u.role, u.expires_at, u.created_at, u.last_online_at, \
         a.id AS linked_artist_id, a.name AS linked_artist_name \
         FROM users u LEFT JOIN artists a ON a.user_id = u.id \
         ORDER BY u.created_at DESC",
    )
    .fetch_all(&state.db)
    .await?;

    Ok(Json(UsersListResponse { users }))
}

#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    username: String,
    role: String,
}

#[derive(Debug, Serialize)]
pub struct CreateUserResponse {
    user: UserListItem,
    password: String,
}

pub async fn api_create_user(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateUserRequest>,
) -> Result<impl IntoResponse> {
    let current_user = require_admin(&state, &headers).await?;

    // Only superadmin can create superadmin users
    if req.role == "superadmin" && current_user.role != "superadmin" {
        return Err(AppError::Forbidden(
            "Only superadmins can create superadmin users".to_string(),
        ));
    }

    let existing: Option<(i64,)> = sqlx::query_as("SELECT id FROM users WHERE username = ?")
        .bind(&req.username)
        .fetch_optional(&state.db)
        .await?;
    if existing.is_some() {
        return Err(AppError::BadRequest(
            "A user with this username already exists".to_string(),
        ));
    }

    // Generate random password
    let password = auth::generate_session_token()[..16].to_string();
    let password_hash = auth::hash_password(&password)?;

    let result = sqlx::query(
        "INSERT INTO users (username, password_hash, role, must_change_password, welcome_pending) \
         VALUES (?, ?, ?, 1, ?)",
    )
    .bind(&req.username)
    .bind(&password_hash)
    .bind(&req.role)
    .bind(matches!(req.role.as_str(), "host" | "admin"))
    .execute(&state.db)
    .await?;

    let user_id = result.last_insert_rowid();

    // Fetch the created user
    let user: UserListItem = sqlx::query_as(
        "SELECT u.id, u.username, u.role, u.expires_at, u.created_at, u.last_online_at, \
             a.id AS linked_artist_id, a.name AS linked_artist_name \
             FROM users u LEFT JOIN artists a ON a.user_id = u.id \
             WHERE u.id = ?",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateUserResponse { user, password }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct CreateGuestRequest {
    username: String,
    /// The date (YYYY-MM-DD) on which the guest may log in — the show's date.
    login_date: String,
}

#[derive(Debug, Serialize)]
pub struct CreateGuestResponse {
    user_id: i64,
    username: String,
    /// One-time bootstrap password; the guest must replace it on first login.
    password: String,
    login_date: String,
}

/// Create a date-restricted guest account during show setup.
///
/// Available to any show creator (host or admin). The guest may only log in on
/// `login_date` (the show date) and is auto-removed after it expires.
pub async fn api_create_guest(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateGuestRequest>,
) -> Result<impl IntoResponse> {
    let current_user = require_show_creator(&state, &headers).await?;

    let username = req.username.trim();
    if username.is_empty() {
        return Err(AppError::BadRequest("Username is required".to_string()));
    }

    // Validate login_date is a plausible YYYY-MM-DD.
    if chrono::NaiveDate::parse_from_str(&req.login_date, "%Y-%m-%d").is_err() {
        return Err(AppError::BadRequest(
            "login_date must be a valid YYYY-MM-DD date".to_string(),
        ));
    }

    // Reject duplicate usernames up front for a clean error message.
    let existing: Option<(i64,)> = sqlx::query_as("SELECT id FROM users WHERE username = ?")
        .bind(username)
        .fetch_optional(&state.db)
        .await?;
    if existing.is_some() {
        return Err(AppError::BadRequest(
            "A user with this username already exists".to_string(),
        ));
    }

    // Generate a one-time bootstrap password (replaced on first login).
    let password = auth::generate_session_token()[..16].to_string();
    let password_hash = auth::hash_password(&password)?;

    // Expire at the end of the show day so the weekly cleanup removes the guest.
    let expires_at = format!("{}T23:59:59", req.login_date);

    let result = sqlx::query(
        "INSERT INTO users (username, password_hash, role, created_by, expires_at, must_change_password, login_date) \
         VALUES (?, ?, 'guest', ?, ?, 1, ?)",
    )
    .bind(username)
    .bind(&password_hash)
    .bind(current_user.id)
    .bind(&expires_at)
    .bind(&req.login_date)
    .execute(&state.db)
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateGuestResponse {
            user_id: result.last_insert_rowid(),
            username: username.to_string(),
            password,
            login_date: req.login_date,
        }),
    ))
}

pub async fn api_delete_user(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let current_user = require_admin(&state, &headers).await?;

    // Can't delete yourself
    if current_user.id == id {
        return Err(AppError::BadRequest(
            "Cannot delete your own account".to_string(),
        ));
    }

    // Only superadmin can delete superadmin users
    let target_user: Option<models::User> = sqlx::query_as("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;

    if let Some(target) = target_user {
        // Only superadmin can delete admin or superadmin users
        if (target.role == "superadmin" || target.role == "admin")
            && current_user.role != "superadmin"
        {
            return Err(AppError::Forbidden(
                "Only superadmins can delete admin users".to_string(),
            ));
        }
    }

    if let crate::db::UserDeletion::OwnsSeries(series) =
        crate::db::delete_user(&state.db, id).await?
    {
        let names = series
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(AppError::Conflict(format!(
            "This user owns the series {names}. Delete the series first."
        )));
    }

    Ok(Json(serde_json::json!({ "success": true })))
}

#[derive(Deserialize)]
pub struct UpdateUserRequest {
    role: Option<String>,
    expires_at: Option<String>,
    /// Missing: keep the link. `null`: unlink. A number: link that artist.
    #[serde(default, deserialize_with = "sent_value")]
    artist_id: Option<serde_json::Value>,
}

/// Keeps a JSON `null` as `Some(Value::Null)`. Plain serde reads it as `None`.
fn sent_value<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(deserializer).map(Some)
}

pub async fn api_update_user(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<UpdateUserRequest>,
) -> Result<impl IntoResponse> {
    let current_user = require_admin(&state, &headers).await?;

    // Get target user
    let target_user: Option<models::User> = sqlx::query_as("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;

    let target = target_user.ok_or_else(|| AppError::NotFound("User not found".to_string()))?;

    // Check role hierarchy - can only edit users below your level
    let role_level = |role: &str| match role {
        "host" => 1,
        "admin" => 2,
        "superadmin" => 3,
        _ => 0,
    };

    if role_level(&target.role) >= role_level(&current_user.role) {
        return Err(AppError::Forbidden(
            "Cannot edit users at or above your role level".to_string(),
        ));
    }

    // If changing role, check if new role is below current user's level
    if let Some(ref new_role) = req.role {
        if role_level(new_role) >= role_level(&current_user.role) {
            return Err(AppError::Forbidden(
                "Cannot assign a role at or above your level".to_string(),
            ));
        }
    }

    // Check a new artist link before writing, so a refused request changes nothing.
    let new_artist_id = req.artist_id.as_ref().and_then(|v| v.as_i64());
    if let Some(artist_id) = new_artist_id {
        let linked: Option<(Option<i64>,)> =
            sqlx::query_as("SELECT user_id FROM artists WHERE id = ?")
                .bind(artist_id)
                .fetch_optional(&state.db)
                .await?;
        match linked {
            None => return Err(AppError::NotFound("Artist not found".to_string())),
            Some((Some(linked_uid),)) if linked_uid != id => {
                return Err(AppError::BadRequest(
                    "Artist is already linked to another user".to_string(),
                ));
            }
            _ => {}
        }
    }

    // Update user
    if let Some(role) = &req.role {
        sqlx::query("UPDATE users SET role = ? WHERE id = ?")
            .bind(role)
            .bind(id)
            .execute(&state.db)
            .await?;
    }

    if let Some(expires_at) = &req.expires_at {
        sqlx::query("UPDATE users SET expires_at = ? WHERE id = ?")
            .bind(expires_at)
            .bind(id)
            .execute(&state.db)
            .await?;
    }

    // Handle artist linking: null to unlink, number to link (checked above)
    if req.artist_id.is_some() {
        // First, unlink any currently linked artist
        sqlx::query("UPDATE artists SET user_id = NULL WHERE user_id = ?")
            .bind(id)
            .execute(&state.db)
            .await?;

        if let Some(artist_id) = new_artist_id {
            sqlx::query("UPDATE artists SET user_id = ? WHERE id = ?")
                .bind(id)
                .bind(artist_id)
                .execute(&state.db)
                .await?;
        }
    }

    // Fetch updated user
    let user: UserListItem = sqlx::query_as(
        "SELECT u.id, u.username, u.role, u.expires_at, u.created_at, u.last_online_at, \
             a.id AS linked_artist_id, a.name AS linked_artist_name \
             FROM users u LEFT JOIN artists a ON a.user_id = u.id \
             WHERE u.id = ?",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await?;

    Ok(Json(serde_json::json!({ "user": user })))
}

#[derive(Serialize)]
pub struct ResetPasswordResponse {
    password: String,
}

pub async fn api_reset_password(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let current_user = require_admin(&state, &headers).await?;

    // Get target user
    let target_user: Option<models::User> = sqlx::query_as("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;

    let target = target_user.ok_or_else(|| AppError::NotFound("User not found".to_string()))?;

    // Check role hierarchy
    let role_level = |role: &str| match role {
        "host" => 1,
        "admin" => 2,
        "superadmin" => 3,
        _ => 0,
    };

    if role_level(&target.role) >= role_level(&current_user.role) {
        return Err(AppError::Forbidden(
            "Cannot reset password for users at or above your role level".to_string(),
        ));
    }

    // Generate new bootstrap password; force the user to choose their own on next login
    let password = auth::generate_session_token()[..16].to_string();
    let password_hash = auth::hash_password(&password)?;

    let mut tx = crate::recovery::begin(&state.db).await?;
    crate::recovery::update_password(&mut tx, id, &password_hash, true).await?;
    tx.commit().await.map_err(crate::recovery::database_error)?;

    Ok(Json(ResetPasswordResponse { password }))
}

// ============================================================================
// Show Recording Upload
// ============================================================================

pub async fn api_upload_show_recording(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Result<impl IntoResponse> {
    // The show's host (or its creator, or an admin) may upload its recording.
    let (user, show) = require_show_editor(&state, &headers, id).await?;
    let _busy = crate::metrics::busy(crate::metrics::Work::RecordingUpload);

    // Process uploaded file
    let mut file_data: Option<(String, Vec<u8>, String)> = None;
    let mut peaks_data: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart: {}", e)))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" {
            let filename = field.file_name().unwrap_or("recording").to_string();
            let content_type = field
                .content_type()
                .unwrap_or("application/octet-stream")
                .to_string();
            let data = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(format!("Failed to read file: {}", e)))?
                .to_vec();
            file_data = Some((filename, data, content_type));
        } else if name == "peaks" {
            peaks_data = Some(
                field
                    .text()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("Failed to read peaks: {}", e)))?,
            );
        }
    }

    let (filename, data, content_type) =
        file_data.ok_or_else(|| AppError::BadRequest("No file provided".to_string()))?;

    // Upload to recordings/DATE-TITLE.ext
    let key = storage::upload_show_recording(
        &state,
        &show.date,
        &show.title,
        &filename,
        data,
        &content_type,
    )
    .await?;

    // Store peaks JSON alongside the recording if provided
    let mut recording_peaks_url: Option<String> = None;
    if let Some(peaks_json) = peaks_data {
        let peaks_key = format!(
            "{}.peaks.json",
            key.rsplit_once('.').map(|(base, _)| base).unwrap_or(&key)
        );
        state
            .s3_client
            .put_object()
            .bucket(&state.config.r2_bucket_name)
            .key(&peaks_key)
            .body(aws_sdk_s3::primitives::ByteStream::from(
                peaks_json.into_bytes(),
            ))
            .content_type("application/json")
            .send()
            .await
            .map_err(|e| AppError::Storage(format!("Failed to upload peaks: {}", e)))?;

        recording_peaks_url = storage::get_presigned_url(&state, &peaks_key, 3600)
            .await
            .ok();
        tracing::debug!("Uploaded recording peaks at {}", peaks_key);
    }

    // Save recording_key and original filename; uploading picks the own file.
    sqlx::query(
        "UPDATE shows SET recording_key = ?, recording_filename = ?, recording_source = 'own' \
         WHERE id = ?",
    )
    .bind(&key)
    .bind(&filename)
    .bind(id)
    .execute(&state.db)
    .await?;

    // Auto-upload to SoundCloud in background (fire-and-forget). Only for an
    // admin upload: the host page has its own Upload to SoundCloud button, and
    // upload_track makes a new track on every call.
    if user.role_enum().can_access_admin() && crate::soundcloud::has_token(&state).await {
        let sc_state = state.clone();
        let sc_show_id = id;
        tokio::spawn(async move {
            tracing::info!(
                show_id = sc_show_id,
                "Auto-uploading recording to SoundCloud"
            );
            match crate::soundcloud::upload_track(&sc_state, sc_show_id).await {
                Ok(result) if result.success => {
                    tracing::info!(
                        show_id = sc_show_id,
                        track_id = ?result.track_id,
                        "SoundCloud auto-upload succeeded"
                    );
                    // Notify admin via Telegram
                    if let Some(ref url) = result.track_url {
                        let title = match sqlx::query_as::<_, crate::models::Show>(
                            "SELECT * FROM shows WHERE id = ?",
                        )
                        .bind(sc_show_id)
                        .fetch_one(&sc_state.db)
                        .await
                        {
                            Ok(show) => crate::soundcloud::build_title(&sc_state, &show)
                                .await
                                .unwrap_or_else(|_| format!("Show #{sc_show_id}")),
                            Err(_) => format!("Show #{sc_show_id}"),
                        };
                        telegram_notify::notify_soundcloud_upload(
                            &sc_state, sc_show_id, &title, url,
                        );
                    }
                }
                Ok(result) => {
                    tracing::warn!(
                        show_id = sc_show_id,
                        error = ?result.error,
                        "SoundCloud auto-upload failed"
                    );
                }
                Err(e) => {
                    tracing::error!(
                        show_id = sc_show_id,
                        error = %e,
                        "SoundCloud auto-upload error"
                    );
                }
            }
        });
    }

    // Generate presigned URL for the uploaded file
    let recording_url = storage::get_presigned_url(&state, &key, 3600).await.ok();

    Ok(Json(serde_json::json!({
        "success": true,
        "key": key,
        "recording_url": recording_url,
        "recording_peaks_url": recording_peaks_url,
    })))
}

// ============================================================================
// Show Recording Delete
// ============================================================================

pub async fn api_delete_show_recording(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Fetch show to get recording_key
    let show: models::Show = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Show not found".to_string()))?;

    // Check if there's a recording to delete
    let recording_key = show
        .recording_key
        .ok_or_else(|| AppError::BadRequest("No recording exists for this show".to_string()))?;

    // Delete recording file from S3
    state
        .s3_client
        .delete_object()
        .bucket(&state.config.r2_bucket_name)
        .key(&recording_key)
        .send()
        .await
        .map_err(|e| AppError::Storage(format!("Failed to delete recording: {}", e)))?;

    // Also try to delete peaks file if it exists
    let peaks_key = format!(
        "{}.peaks.json",
        recording_key
            .rsplit_once('.')
            .map(|(base, _)| base)
            .unwrap_or(&recording_key)
    );
    let _ = state
        .s3_client
        .delete_object()
        .bucket(&state.config.r2_bucket_name)
        .key(&peaks_key)
        .send()
        .await;

    // Clear the own file; the show recording is picked again.
    sqlx::query(
        "UPDATE shows SET recording_key = NULL, recording_filename = NULL, \
             recording_source = NULL WHERE id = ?",
    )
    .bind(id)
    .execute(&state.db)
    .await?;

    tracing::info!("Deleted recording for show {}: {}", id, recording_key);

    Ok(Json(serde_json::json!({
        "success": true,
    })))
}

// ============================================================================
// Instagram Post
// ============================================================================

#[derive(Debug, Deserialize)]
pub struct InstagramPostRequest {
    /// If true, post even if already posted before
    #[serde(default)]
    force: bool,
    /// Instagram account to post to: "dev" (moafunk_tester) or "prod" (moafunk_radio)
    #[serde(default = "default_instagram_account")]
    account: String,
}

fn default_instagram_account() -> String {
    "dev".to_string()
}

#[derive(Debug, Serialize)]
pub struct InstagramPostResponse {
    success: bool,
    media_id: Option<String>,
    permalink: Option<String>,
    error: Option<String>,
    already_posted: bool,
}

pub async fn api_post_show_to_instagram(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<InstagramPostRequest>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Fetch show
    let show: models::Show = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Show not found".to_string()))?;

    // Check if already posted (unless force=true)
    if show.instagram_posted_at.is_some() && !req.force {
        return Ok(Json(InstagramPostResponse {
            success: false,
            media_id: None,
            permalink: None,
            error: Some(
                "This show was already posted to Instagram. Use force=true to post again."
                    .to_string(),
            ),
            already_posted: true,
        }));
    }

    // Post to Instagram
    let result = crate::instagram::post_show_to_instagram(&state, &show, &req.account).await?;

    if result.success {
        // Update instagram_posted_at timestamp and store permalink
        sqlx::query("UPDATE shows SET instagram_posted_at = datetime('now'), instagram_post_url = ? WHERE id = ?")
            .bind(&result.permalink)
            .bind(id)
            .execute(&state.db)
            .await?;

        tracing::info!(
            "Posted show {} to Instagram (account={}): {:?}",
            id,
            req.account,
            result.media_id
        );

        // Notify via Telegram
        crate::telegram_notify::notify_instagram_published(
            &state,
            show.id,
            &show.title,
            result.permalink.as_deref(),
        );
    }

    Ok(Json(InstagramPostResponse {
        success: result.success,
        media_id: result.media_id,
        permalink: result.permalink,
        error: result.error,
        already_posted: false,
    }))
}

// ============================================================================
// Telegram Preview
// ============================================================================

/// Send an Instagram post preview to Telegram with inline Publish/Edit buttons.
pub async fn api_send_telegram_preview(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    // Validate show exists and has a cover
    let show: models::Show = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Show not found".to_string()))?;

    if show.cover_generated_at.is_none() {
        return Ok(Json(serde_json::json!({
            "success": false,
            "error": "Show has no cover image. Assign artists first."
        })));
    }

    match crate::telegram_notify::send_show_instagram_preview(&state, id).await {
        Ok(()) => Ok(Json(serde_json::json!({ "success": true }))),
        Err(e) => Ok(Json(serde_json::json!({
            "success": false,
            "error": e
        }))),
    }
}

// ============================================================================
// Show with Artists for Recording Page
// ============================================================================

/// Artist info for recording page with track URLs
#[derive(Debug, Serialize)]
pub struct RecordingArtistInfo {
    pub id: i64,
    pub name: String,
    pub pronouns: String,
    pub pic_url: Option<String>,
    /// Small copies of the picture, see `thumbs::srcset`.
    pub pic_srcset: Option<String>,
    pub voice_url: Option<String>,
    pub voice_key: Option<String>,
    pub track1_url: Option<String>,
    pub track1_key: Option<String>,
    pub track1_name: String,
    pub track2_url: Option<String>,
    pub track2_key: Option<String>,
    pub track2_name: String,
}

/// Response for show with artists endpoint (for recording page)
#[derive(Debug, Serialize)]
pub struct ShowWithArtistsResponse {
    pub id: i64,
    pub title: String,
    pub date: String,
    pub description: Option<String>,
    pub status: String,
    pub artists: Vec<RecordingArtistInfo>,
}

/// Helper struct to fetch artist data for recording
#[derive(Debug, sqlx::FromRow)]
struct RecordingArtistRow {
    id: i64,
    name: String,
    pronouns: String,
    pic_key: Option<String>,
    voice_message_key: Option<String>,
    track1_key: Option<String>,
    track1_name: String,
    track2_key: Option<String>,
    track2_name: String,
}

/// GET /api/shows/:id/with-artists
/// Returns show with assigned artists and their track URLs for the recording page
pub async fn api_show_with_artists(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;

    let show: Option<models::Show> = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;

    let show = show.ok_or_else(|| AppError::NotFound("Show not found".to_string()))?;

    // Get assigned artists with their track keys
    let assigned_artists_raw: Vec<RecordingArtistRow> = sqlx::query_as(
        r#"
        SELECT a.id, a.name, a.pronouns, a.pic_key, a.voice_message_key,
               a.track1_key, a.track1_name, a.track2_key, a.track2_name
        FROM artists a
        INNER JOIN artist_show_assignments asa ON a.id = asa.artist_id
        WHERE asa.show_id = ?
        ORDER BY asa.sort_order, a.name COLLATE NOCASE
        "#,
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;

    // Generate presigned URLs for audio files and profile picture
    let mut artists = Vec::new();
    for a in assigned_artists_raw {
        let pic_url = if let Some(key) = &a.pic_key {
            storage::get_presigned_url(&state, key, 3600).await.ok()
        } else {
            None
        };
        let pic_srcset = a
            .pic_key
            .as_deref()
            .map(|key| crate::thumbs::srcset(&state, key));
        let voice_url = if let Some(key) = &a.voice_message_key {
            storage::get_presigned_url(&state, key, 3600).await.ok()
        } else {
            None
        };
        let track1_url = if let Some(key) = &a.track1_key {
            storage::get_presigned_url(&state, key, 3600).await.ok()
        } else {
            None
        };
        let track2_url = if let Some(key) = &a.track2_key {
            storage::get_presigned_url(&state, key, 3600).await.ok()
        } else {
            None
        };
        artists.push(RecordingArtistInfo {
            id: a.id,
            name: a.name,
            pronouns: a.pronouns,
            pic_url,
            pic_srcset,
            voice_url,
            voice_key: a.voice_message_key.clone(),
            track1_url,
            track1_key: a.track1_key.clone(),
            track1_name: a.track1_name,
            track2_url,
            track2_key: a.track2_key.clone(),
            track2_name: a.track2_name,
        });
    }

    Ok(Json(ShowWithArtistsResponse {
        id: show.id,
        title: show.title,
        date: show.date,
        description: show.description,
        status: show.status,
        artists,
    }))
}

// ============================================================================
// SoundCloud Upload
// ============================================================================

#[derive(Debug, Deserialize)]
pub struct SoundCloudPrivacyRequest {
    public: bool,
}

/// GET /api/soundcloud/status
/// Returns SoundCloud configuration and authorization status.
pub async fn api_soundcloud_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    // Hosts and admins can view SoundCloud status (needed to render the card on
    // their show's detail page).
    require_show_creator(&state, &headers).await?;
    let status = crate::soundcloud::get_status(&state).await;
    Ok(Json(status))
}

/// GET /api/soundcloud/check
/// Asks SoundCloud which account the stored token belongs to (refreshing it
/// first when it expires soon). The nightly e2e test checks staging with it.
pub async fn api_soundcloud_check(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_show_creator(&state, &headers).await?;
    let account = crate::soundcloud::check_connection(&state).await?;
    Ok(Json(serde_json::json!({ "account": account })))
}

/// GET /api/soundcloud/auth
/// Redirects the admin to SoundCloud's OAuth authorization page.
pub async fn api_soundcloud_auth(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    // Hosts may connect the station's SoundCloud account too.
    require_show_creator(&state, &headers).await?;
    let url = crate::soundcloud::get_auth_url(&state)?;
    Ok(axum::response::Redirect::temporary(&url))
}

/// GET /api/soundcloud/callback?code=xxx&state=yyy
/// OAuth callback — exchanges the code for an access token and stores it.
#[derive(Debug, Deserialize)]
pub struct SoundCloudCallbackQuery {
    code: String,
    /// Missing state gives the "click Connect again" page, not a bare 400.
    #[serde(default)]
    state: String,
}

pub async fn api_soundcloud_callback(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SoundCloudCallbackQuery>,
) -> axum::response::Response {
    // A login started on staging: staging exchanges the code with its verifier.
    if let Some(url) = crate::soundcloud::forward_login(&state, &query.code, &query.state) {
        return axum::response::Redirect::to(&url).into_response();
    }
    match crate::soundcloud::exchange_code(&state, &query.code, &query.state).await {
        Ok(_) => axum::response::Html(
            r#"<!DOCTYPE html><html><body style="font-family:sans-serif;text-align:center;padding:40px">
            <h2>✅ SoundCloud Connected</h2>
            <p>You can close this tab and return to the admin panel.</p>
            <script>setTimeout(()=>window.close(),3000)</script>
            </body></html>"#
                .to_string(),
        )
        .into_response(),
        Err(e) => axum::response::Html(format!(
            r#"<!DOCTYPE html><html><body style="font-family:sans-serif;text-align:center;padding:40px">
            <h2>❌ SoundCloud Authorization Failed</h2>
            <p>{}</p>
            </body></html>"#,
            e
        ))
        .into_response(),
    }
}

/// POST /api/shows/:id/soundcloud/upload
/// Manually trigger (or re-trigger) SoundCloud upload for a show's recording.
pub async fn api_upload_to_soundcloud(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    // The show's host (or its creator, or an admin) may upload its recording.
    require_show_editor(&state, &headers, id).await?;

    if !crate::soundcloud::is_configured(&state) {
        return Err(AppError::BadRequest(
            "SoundCloud is not configured".to_string(),
        ));
    }

    let result = crate::soundcloud::upload_track(&state, id).await?;

    // Notify admin via Telegram on success
    if result.success {
        if let Some(ref url) = result.track_url {
            let title = crate::soundcloud::build_title(
                &state,
                &sqlx::query_as::<_, crate::models::Show>("SELECT * FROM shows WHERE id = ?")
                    .bind(id)
                    .fetch_one(&state.db)
                    .await
                    .map_err(AppError::Database)?,
            )
            .await
            .unwrap_or_else(|_| format!("Show #{id}"));
            telegram_notify::notify_soundcloud_upload(&state, id, &title, url);
        }
    }

    Ok(Json(result))
}

/// POST /api/shows/:id/soundcloud/privacy
/// Toggle a SoundCloud track between public and private.
pub async fn api_set_soundcloud_privacy(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<SoundCloudPrivacyRequest>,
) -> Result<impl IntoResponse> {
    // The show's host (or its creator, or an admin) may toggle its track privacy.
    require_show_editor(&state, &headers, id).await?;

    if !crate::soundcloud::is_configured(&state) {
        return Err(AppError::BadRequest(
            "SoundCloud is not configured".to_string(),
        ));
    }

    let result = crate::soundcloud::set_track_privacy(&state, id, req.public).await?;

    Ok(Json(result))
}

/// GET /api/shows/:id/soundcloud/track
/// The show's track as it is on SoundCloud now: the preview on the Recording tab.
pub async fn api_soundcloud_track(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_show_editor(&state, &headers, id).await?;
    if !crate::soundcloud::is_configured(&state) {
        return Err(AppError::BadRequest(
            "SoundCloud is not configured".to_string(),
        ));
    }
    crate::soundcloud::track_preview(&state, id)
        .await?
        .map(Json)
        .ok_or_else(|| AppError::NotFound("The show has no SoundCloud track".to_string()))
}

/// PUT /api/shows/:id/soundcloud/track
/// Change title, genre, tags and description of the show's track on SoundCloud.
pub async fn api_update_soundcloud_track(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<crate::soundcloud::TrackDetails>,
) -> Result<impl IntoResponse> {
    require_show_editor(&state, &headers, id).await?;
    if !crate::soundcloud::is_configured(&state) {
        return Err(AppError::BadRequest(
            "SoundCloud is not configured".to_string(),
        ));
    }
    crate::soundcloud::set_track_details(&state, id, &req).await?;
    Ok(Json(serde_json::json!({ "success": true })))
}

/// POST /api/shows/:id/soundcloud/artwork
/// Replace the cover of the show's SoundCloud track (field `file`, PNG or JPEG).
pub async fn api_soundcloud_artwork(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Result<impl IntoResponse> {
    require_show_editor(&state, &headers, id).await?;
    if !crate::soundcloud::is_configured(&state) {
        return Err(AppError::BadRequest(
            "SoundCloud is not configured".to_string(),
        ));
    }
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart field: {}", e)))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let content_type = field.content_type().unwrap_or("").to_string();
        let bytes = field
            .bytes()
            .await
            .map_err(|e| AppError::BadRequest(format!("Failed to read file: {}", e)))?
            .to_vec();
        let artwork_url =
            crate::soundcloud::set_track_artwork(&state, id, bytes, &content_type).await?;
        return Ok(Json(
            serde_json::json!({ "success": true, "artwork_url": artwork_url }),
        ));
    }
    Err(AppError::BadRequest("No file provided".to_string()))
}

/// POST /api/soundcloud/disconnect
/// Clear the stored SoundCloud OAuth token, forcing re-authorization.
pub async fn api_soundcloud_disconnect(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    // Hosts and admins can reset the station's SoundCloud connection (used by the
    // reconnect flow).
    require_show_creator(&state, &headers).await?;
    crate::soundcloud::delete_stored_token(&state).await?;
    Ok(Json(serde_json::json!({ "success": true })))
}

// ============================================================================
// Manual Cover Upload (for non-UNHEARD show types)
// ============================================================================

pub async fn api_upload_show_cover(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Result<impl IntoResponse> {
    // Admins (any show) or the assigned host (their own show) may replace the cover.
    let (_user, _show) = require_show_editor(&state, &headers, id).await?;

    // Process uploaded file
    let mut file_data: Option<Vec<u8>> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart field: {}", e)))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" {
            let data = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(format!("Failed to read file: {}", e)))?
                .to_vec();
            file_data = Some(data);
        }
    }

    let data = file_data.ok_or_else(|| AppError::BadRequest("No file provided".to_string()))?;

    // Upload cover to S3
    let key = storage::upload_show_cover(&state, id, data).await?;

    // Update cover_generated_at timestamp
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query("UPDATE shows SET cover_generated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(id)
        .execute(&state.db)
        .await?;

    // Return presigned URL
    let cover_url = storage::get_presigned_url(&state, &key, 3600).await.ok();

    Ok(Json(serde_json::json!({
        "success": true,
        "cover_url": cover_url,
        "cover_generated_at": now,
    })))
}

// ============================================================================
// Artist Flow — My Show
// ============================================================================

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct MyShowArtist {
    id: i64,
    name: String,
    pronouns: String,
}

#[derive(Debug, Serialize)]
pub struct MyShowInfo {
    id: i64,
    title: String,
    date: String,
    start_time: Option<String>,
    end_time: Option<String>,
    description: Option<String>,
    show_type: String,
    artists: Vec<MyShowArtist>,
    cover_url: Option<String>,
    prerecorded_key: Option<String>,
    prerecorded_filename: Option<String>,
    prerecorded_url: Option<String>,
    prerecorded_confirmed_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MyShowResponse {
    assigned: bool,
    shows: Vec<MyShowInfo>,
}

/// Resolve shows the user can broadcast, including every show for admins.
async fn resolve_user_shows(
    state: &Arc<AppState>,
    user: &models::User,
) -> Result<Vec<models::Show>> {
    auth::broadcast_shows(&state.db, user).await
}

pub async fn api_my_show(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = auth::get_session_from_headers(&headers);
    let user = auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;

    let all_shows = resolve_user_shows(&state, &user).await?;

    if all_shows.is_empty() {
        return Ok(Json(MyShowResponse {
            assigned: false,
            shows: vec![],
        }));
    }

    let mut show_infos = Vec::new();
    for show in all_shows {
        // Fetch all artists assigned to this show
        let artists: Vec<MyShowArtist> = sqlx::query_as(
            "SELECT a.id, a.name, a.pronouns FROM artists a \
             INNER JOIN artist_show_assignments asa ON asa.artist_id = a.id \
             WHERE asa.show_id = ? \
             ORDER BY asa.sort_order, a.name",
        )
        .bind(show.id)
        .fetch_all(&state.db)
        .await?;

        // Generate presigned URL for prerecorded file if it exists
        let prerecorded_url = if let Some(ref key) = show.prerecorded_key {
            storage::get_presigned_url(&state, key, 3600).await.ok()
        } else {
            None
        };

        // Generate presigned URL for cover image if it was generated
        let cover_url = if show.cover_generated_at.is_some() {
            let cover_key = format!("shows/{}/cover.png", show.id);
            storage::get_presigned_url(&state, &cover_key, 3600)
                .await
                .ok()
        } else {
            None
        };

        show_infos.push(MyShowInfo {
            id: show.id,
            title: show.title,
            date: show.date,
            start_time: show.start_time,
            end_time: show.end_time,
            description: show.description,
            show_type: show.show_type,
            artists,
            cover_url,
            prerecorded_key: show.prerecorded_key,
            prerecorded_filename: show.prerecorded_filename,
            prerecorded_url,
            prerecorded_confirmed_at: show.prerecorded_confirmed_at,
        });
    }

    Ok(Json(MyShowResponse {
        assigned: true,
        shows: show_infos,
    }))
}

#[derive(Debug, Deserialize)]
pub struct ShowIdQuery {
    pub show_id: i64,
}

/// Helper: authenticate user and resolve a specific show they're assigned to.
/// Requires `show_id` query parameter.
async fn require_user_show(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    show_id: i64,
) -> Result<(models::User, models::Show)> {
    let token = auth::get_session_from_headers(headers);
    let user = auth::get_current_user(state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;

    // Verify the user is assigned to this show
    let all_shows = resolve_user_shows(state, &user).await?;
    let show = all_shows
        .into_iter()
        .find(|s| s.id == show_id)
        .ok_or_else(|| AppError::BadRequest("You are not assigned to this show".to_string()))?;

    Ok((user, show))
}

// ─────────────────────────────────────────────────────────────────────────────
// Prerecorded upload — small file (≤50MB)
// ─────────────────────────────────────────────────────────────────────────────

pub async fn api_my_show_upload(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ShowIdQuery>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Result<impl IntoResponse> {
    let (_user, show) = require_user_show(&state, &headers, query.show_id).await?;
    let _busy = crate::metrics::busy(crate::metrics::Work::SetUpload);

    let mut file_data: Option<(String, Vec<u8>, String)> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart: {}", e)))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" {
            let filename = field.file_name().unwrap_or("prerecorded").to_string();
            let content_type = field
                .content_type()
                .unwrap_or("application/octet-stream")
                .to_string();
            let data = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(format!("Failed to read file: {}", e)))?
                .to_vec();
            file_data = Some((filename, data, content_type));
        }
    }

    let (filename, data, content_type) =
        file_data.ok_or_else(|| AppError::BadRequest("No file provided".to_string()))?;

    let key = upload_prerecorded_to_r2(&state, show.id, &filename, data, &content_type).await?;

    // Update show
    sqlx::query(
        "UPDATE shows SET prerecorded_key = ?, prerecorded_filename = ?, prerecorded_confirmed_at = NULL WHERE id = ?",
    )
    .bind(&key)
    .bind(&filename)
    .bind(show.id)
    .execute(&state.db)
    .await?;

    let prerecorded_url = storage::get_presigned_url(&state, &key, 3600).await.ok();

    Ok(Json(serde_json::json!({
        "success": true,
        "key": key,
        "prerecorded_url": prerecorded_url,
        "filename": filename,
    })))
}

// ─────────────────────────────────────────────────────────────────────────────
// Prerecorded upload — chunked: init
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct PrerecordedInitRequest {
    pub filename: String,
    pub total_size: u64,
    pub total_chunks: u32,
}

pub async fn api_my_show_upload_init(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ShowIdQuery>,
    headers: HeaderMap,
    Json(req): Json<PrerecordedInitRequest>,
) -> Result<impl IntoResponse> {
    let (_user, show) = require_user_show(&state, &headers, query.show_id).await?;

    tracing::info!(
        "Prerecorded upload init: show_id={}, filename={}, total_size={}, total_chunks={}",
        show.id,
        req.filename,
        req.total_size,
        req.total_chunks
    );

    let session_id = uuid::Uuid::new_v4().to_string();
    let expires_at = chrono::Utc::now() + chrono::Duration::hours(2);

    sqlx::query(
        r#"
        INSERT INTO pending_recording_uploads (
            session_id, show_id, filename, total_size, total_chunks, expires_at
        ) VALUES (?, ?, ?, ?, ?, ?)
        "#,
    )
    .bind(&session_id)
    .bind(show.id)
    .bind(&req.filename)
    .bind(req.total_size as i64)
    .bind(req.total_chunks as i32)
    // SQLite's own format, so `expires_at > datetime('now')` compares right.
    .bind(expires_at.format("%Y-%m-%d %H:%M:%S").to_string())
    .execute(&state.db)
    .await?;

    Ok(Json(serde_json::json!({
        "success": true,
        "session_id": session_id,
        "message": format!("Upload initialized. Send {} chunks next.", req.total_chunks),
    })))
}

// ─────────────────────────────────────────────────────────────────────────────
// Prerecorded upload — chunked: chunk
// ─────────────────────────────────────────────────────────────────────────────

pub async fn api_my_show_upload_chunk(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    Query(query): Query<super::upload_recording_chunked::ChunkQueryWithShowId>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Result<impl IntoResponse> {
    let (_user, show) = require_user_show(&state, &headers, query.show_id).await?;

    let chunk_index = query.index;
    tracing::info!(
        "Prerecorded upload chunk {} for session_id={}, show_id={}",
        chunk_index,
        session_id,
        show.id
    );

    // Verify session exists and matches
    let row = sqlx::query(
        "SELECT show_id, total_chunks FROM pending_recording_uploads WHERE session_id = ? AND expires_at > datetime('now')",
    )
    .bind(&session_id)
    .fetch_optional(&state.db)
    .await?;

    let row = row.ok_or_else(|| {
        AppError::BadRequest("Upload session not found or expired. Please start over.".to_string())
    })?;

    let db_show_id: i64 = sqlx::Row::get(&row, "show_id");
    let total_chunks: i32 = sqlx::Row::get(&row, "total_chunks");

    if db_show_id != show.id {
        return Err(AppError::BadRequest(
            "Session does not match your show".to_string(),
        ));
    }

    if chunk_index >= total_chunks as u32 {
        return Err(AppError::BadRequest(format!(
            "Chunk index {} exceeds total chunks {}",
            chunk_index, total_chunks
        )));
    }

    // Read chunk data
    let mut chunk_data: Option<Vec<u8>> = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to read multipart: {}", e)))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "chunk" || name == "file" {
            let data = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(format!("Failed to read chunk: {}", e)))?
                .to_vec();
            chunk_data = Some(data);
        }
    }

    let data =
        chunk_data.ok_or_else(|| AppError::BadRequest("No chunk data provided".to_string()))?;
    let received_bytes = data.len();

    // Store chunk in R2
    let chunk_key = format!(
        "pending-prerecorded/{}/chunk-{:04}",
        session_id, chunk_index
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
        .map_err(|e| AppError::Storage(format!("Failed to upload chunk: {}", e)))?;

    sqlx::query(
        "INSERT OR REPLACE INTO pending_recording_chunks (session_id, chunk_index, chunk_key, size_bytes) VALUES (?, ?, ?, ?)",
    )
    .bind(&session_id)
    .bind(chunk_index as i32)
    .bind(&chunk_key)
    .bind(received_bytes as i64)
    .execute(&state.db)
    .await?;

    Ok(Json(serde_json::json!({
        "success": true,
        "index": chunk_index,
        "received_bytes": received_bytes,
    })))
}

// ─────────────────────────────────────────────────────────────────────────────
// Prerecorded upload — chunked: finalize
// ─────────────────────────────────────────────────────────────────────────────

pub async fn api_my_show_upload_finalize(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    Query(query): Query<ShowIdQuery>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let (_user, show) = require_user_show(&state, &headers, query.show_id).await?;
    let _busy = crate::metrics::busy(crate::metrics::Work::SetUpload);

    tracing::info!(
        "Prerecorded upload finalize for session_id={}, show_id={}",
        session_id,
        show.id
    );

    // Fetch session metadata
    let upload_row = sqlx::query(
        "SELECT show_id, filename, total_chunks FROM pending_recording_uploads WHERE session_id = ? AND expires_at > datetime('now')",
    )
    .bind(&session_id)
    .fetch_optional(&state.db)
    .await?;

    let upload_row = upload_row.ok_or_else(|| {
        AppError::BadRequest("Upload session not found or expired. Please start over.".to_string())
    })?;

    let db_show_id: i64 = sqlx::Row::get(&upload_row, "show_id");
    let filename: String = sqlx::Row::get(&upload_row, "filename");
    let total_chunks: i32 = sqlx::Row::get(&upload_row, "total_chunks");

    if db_show_id != show.id {
        return Err(AppError::BadRequest(
            "Session does not match your show".to_string(),
        ));
    }

    // Verify all chunks received
    let received_chunks: i32 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pending_recording_chunks WHERE session_id = ?")
            .bind(&session_id)
            .fetch_one(&state.db)
            .await?;

    if received_chunks != total_chunks {
        return Err(AppError::BadRequest(format!(
            "Missing chunks: received {} of {} expected",
            received_chunks, total_chunks
        )));
    }

    // Fetch all chunk keys in order
    let chunk_rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT chunk_key, size_bytes FROM pending_recording_chunks WHERE session_id = ? ORDER BY chunk_index ASC",
    )
    .bind(&session_id)
    .fetch_all(&state.db)
    .await?;

    // Assemble chunks
    let mut assembled_data = Vec::new();
    for (chunk_key, _size) in &chunk_rows {
        let get_result = state
            .s3_client
            .get_object()
            .bucket(&state.config.r2_bucket_name)
            .key(chunk_key)
            .send()
            .await
            .map_err(|e| {
                AppError::Storage(format!("Failed to fetch chunk {}: {}", chunk_key, e))
            })?;

        let chunk_bytes = get_result
            .body
            .collect()
            .await
            .map_err(|e| AppError::Storage(format!("Failed to read chunk body: {}", e)))?
            .into_bytes();

        assembled_data.extend_from_slice(&chunk_bytes);
    }

    tracing::info!(
        "Assembled {} bytes from {} chunks",
        assembled_data.len(),
        chunk_rows.len()
    );

    // Determine content type
    let content_type = match filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "m4a" | "aac" => "audio/mp4",
        _ => "application/octet-stream",
    };

    let key =
        upload_prerecorded_to_r2(&state, show.id, &filename, assembled_data, content_type).await?;

    // Update show
    sqlx::query(
        "UPDATE shows SET prerecorded_key = ?, prerecorded_filename = ?, prerecorded_confirmed_at = NULL WHERE id = ?",
    )
    .bind(&key)
    .bind(&filename)
    .bind(show.id)
    .execute(&state.db)
    .await?;

    // Clean up chunks
    for (chunk_key, _) in &chunk_rows {
        let _ = state
            .s3_client
            .delete_object()
            .bucket(&state.config.r2_bucket_name)
            .key(chunk_key)
            .send()
            .await;
    }

    sqlx::query("DELETE FROM pending_recording_chunks WHERE session_id = ?")
        .bind(&session_id)
        .execute(&state.db)
        .await?;

    sqlx::query("DELETE FROM pending_recording_uploads WHERE session_id = ?")
        .bind(&session_id)
        .execute(&state.db)
        .await?;

    let prerecorded_url = storage::get_presigned_url(&state, &key, 3600).await.ok();

    Ok(Json(serde_json::json!({
        "success": true,
        "key": key,
        "prerecorded_url": prerecorded_url,
        "filename": filename,
    })))
}

// ─────────────────────────────────────────────────────────────────────────────
// Prerecorded — confirm
// ─────────────────────────────────────────────────────────────────────────────

pub async fn api_my_show_confirm(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ShowIdQuery>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let (_user, show) = require_user_show(&state, &headers, query.show_id).await?;

    if show.prerecorded_key.is_none() {
        return Err(AppError::BadRequest(
            "No prerecorded file uploaded yet".to_string(),
        ));
    }

    let now = chrono::Utc::now().to_rfc3339();
    // The show page switches between live and prerecorded only in the browser,
    // so a show created as live can reach here. The scheduler starts only
    // `stream_mode = 'prerecorded'` shows at air time.
    sqlx::query(
        "UPDATE shows SET prerecorded_confirmed_at = ?, stream_mode = 'prerecorded' WHERE id = ?",
    )
    .bind(&now)
    .bind(show.id)
    .execute(&state.db)
    .await?;

    tracing::info!("Prerecorded confirmed for show_id={}", show.id);

    Ok(Json(serde_json::json!({
        "success": true,
        "confirmed_at": now,
    })))
}

// ─────────────────────────────────────────────────────────────────────────────
// Prerecorded — go live (start streaming the uploaded file)
// ─────────────────────────────────────────────────────────────────────────────

/// Query for Go Live. `retry=true` marks an explicit operator retry of a
/// missed scheduled occurrence; without it the call is automatic admission.
#[derive(Debug, Deserialize)]
pub struct GoLiveQuery {
    pub show_id: i64,
    #[serde(default)]
    pub retry: bool,
}

pub async fn api_my_show_go_live(
    State(state): State<Arc<AppState>>,
    Query(query): Query<GoLiveQuery>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let (user, show) = require_user_show(&state, &headers, query.show_id).await?;

    let scheduled_start = show
        .start_time
        .as_deref()
        .and_then(|t| crate::scheduler::show_start_utc(&show.date, t));
    let Some(scheduled_start) = scheduled_start else {
        start_prerecorded_show_stream(&state, &show, &user.username).await?;
        return Ok(go_live_started());
    };
    let key = scheduled_start.to_rfc3339();

    // An explicit retry of a missed occurrence records itself; the occurrence
    // stays 'missed' (B1.1.6).
    let retry = if query.retry {
        crate::db::record_prerecorded_retry(&state.db, show.id, &key, &user.username).await?
    } else {
        None
    };
    if let Some(retry_id) = retry {
        tracing::info!(
            "Prerecorded manual retry {}: show {} occurrence {} by '{}'",
            retry_id,
            show.id,
            key,
            user.username
        );
        let result = start_prerecorded_show_stream(&state, &show, &user.username).await;
        let outcome = match &result {
            Ok(true) => "started".to_string(),
            Ok(false) => "skipped: already started elsewhere".to_string(),
            Err(e) => format!("failed: {e}"),
        };
        crate::db::finish_prerecorded_retry(&state.db, retry_id, &outcome).await?;
        result?;
        return Ok(go_live_started());
    }

    // Anything else (the waiting room's countdown, a reload, a plain click) is
    // automatic admission and shares the scheduler's occurrence claim.
    match start_scheduled_prerecorded_occurrence(&state, &show, &user.username, scheduled_start)
        .await?
    {
        Admission::Started | Admission::Skipped => Ok(go_live_started()),
        Admission::Missed(reason) => Err(AppError::Conflict(reason)),
        Admission::AlreadyMissed => Err(AppError::Conflict(
            "This scheduled start was missed and will not start automatically. \
             Retry explicitly with retry=true."
                .to_string(),
        )),
    }
}

fn go_live_started() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "success": true,
        "message": "Prerecorded stream started",
    }))
}

/// Start a show's pre-recorded stream: presign the uploaded file, push it
/// through FFmpeg via the stream bridge, and stamp `prerecorded_started_at` so
/// it's never auto-started twice. Shared by the manual "Go Live" button
/// (`api_my_show_go_live`) and [`crate::scheduler::check_prerecorded_show_start`].
///
/// The two callers can race (the client-side countdown in `FlowWaiting.vue`
/// firing at the same moment the scheduler's poll picks up the same show), so
/// the `prerecorded_started_at` claim is an atomic `UPDATE ... WHERE
/// prerecorded_started_at IS NULL` done *before* FFmpeg is spawned, not after.
/// Whoever affects the row wins; the loser no-ops instead of starting a second
/// FFmpeg process (which previously produced a doubled/looped playback).
/// Atomically claim a show's pre-recorded go-live: sets `prerecorded_started_at`
/// only if it's still NULL, returning whether *this* call won the claim. Used to
/// serialize the manual "Go Live" button against the auto-start scheduler, which
/// can otherwise both observe `NULL` and both start FFmpeg for the same show.
async fn claim_prerecorded_start(db: &sqlx::SqlitePool, show_id: i64) -> Result<bool> {
    let claim = sqlx::query(
        "UPDATE shows SET prerecorded_started_at = datetime('now') \
         WHERE id = ? AND prerecorded_started_at IS NULL",
    )
    .bind(show_id)
    .execute(db)
    .await?;
    Ok(claim.rows_affected() > 0)
}

///
/// Returns `Ok(true)` only when this call won the claim and started FFmpeg;
/// `Ok(false)` when another attempt holds the claim (it may still fail).
pub async fn start_prerecorded_show_stream(
    state: &Arc<AppState>,
    show: &models::Show,
    username: &str,
) -> Result<bool> {
    // Must have a confirmed prerecorded file
    let key = show
        .prerecorded_key
        .as_ref()
        .ok_or_else(|| AppError::BadRequest("No prerecorded file uploaded".to_string()))?;
    if show.prerecorded_confirmed_at.is_none() {
        return Err(AppError::BadRequest(
            "Prerecorded file not confirmed yet".to_string(),
        ));
    }

    if !claim_prerecorded_start(&state.db, show.id).await? {
        tracing::info!(
            "Prerecorded stream for show_id={} already started elsewhere; skipping",
            show.id
        );
        return Ok(false);
    }

    // From here on, any failure must release the claim so a later retry
    // (manual button or next scheduler tick) isn't permanently locked out.
    if let Err(e) = start_claimed_prerecorded_stream(state, show, username, key).await {
        sqlx::query("UPDATE shows SET prerecorded_started_at = NULL WHERE id = ?")
            .bind(show.id)
            .execute(&state.db)
            .await
            .ok();
        return Err(e);
    }

    // The episode's Telegram on-air message and on-air story, if set up.
    let (state, show_id) = (state.clone(), show.id);
    tokio::spawn(async move {
        crate::telegram_onair::on_air(&state, show_id, chrono::Utc::now()).await;
        crate::announcement_send::announce_on_air(&state, show_id, chrono::Utc::now()).await
    });

    Ok(true)
}

/// What a scheduled start attempt means for its occurrence record.
#[derive(Debug, PartialEq)]
enum OccurrenceOutcome {
    /// This attempt started playback: record 'started'.
    Started,
    /// Refused because another producer is live: keep it consumed, alert once.
    Missed(String),
    /// Transient failure, or another attempt holds the show claim and may still
    /// fail: release the claim so a later tick records the real result.
    Release,
}

fn occurrence_outcome(result: &Result<bool>) -> OccurrenceOutcome {
    match result {
        Ok(true) => OccurrenceOutcome::Started,
        Ok(false) => OccurrenceOutcome::Release,
        Err(AppError::Conflict(msg)) => OccurrenceOutcome::Missed(msg.clone()),
        Err(_) => OccurrenceOutcome::Release,
    }
}

/// Result of one automatic admission of a scheduled occurrence.
#[derive(Debug, PartialEq)]
pub enum Admission {
    /// This attempt started playback.
    Started,
    /// Nothing done: the occurrence is claimed or started, or another attempt
    /// holds the show claim.
    Skipped,
    /// This attempt was refused (producer busy). The occurrence is now 'missed'
    /// and the one alert was sent.
    Missed(String),
    /// The occurrence was missed earlier. Only an explicit retry may start it.
    AlreadyMissed,
}

/// Automatic admission (scheduler or Go Live without retry): start one
/// scheduled occurrence at most once.
///
/// The occurrence (show + scheduled start in UTC) is claimed first. If another
/// producer is live the start is refused, the occurrence stays consumed and one
/// alert is sent, so no later tick, catch-up, restart or page load starts it
/// again. An operator can still retry with Go Live `retry=true`, which records
/// itself as a retry.
pub async fn start_scheduled_prerecorded_occurrence(
    state: &Arc<AppState>,
    show: &models::Show,
    username: &str,
    scheduled_start: chrono::DateTime<chrono::Utc>,
) -> Result<Admission> {
    let key = scheduled_start.to_rfc3339();
    if !crate::db::claim_prerecorded_occurrence(&state.db, show.id, &key).await? {
        // Already claimed, started or missed: never again automatically.
        let status = crate::db::prerecorded_occurrence_status(&state.db, show.id, &key).await?;
        return Ok(if status.as_deref() == Some("missed") {
            Admission::AlreadyMissed
        } else {
            Admission::Skipped
        });
    }
    tracing::info!(
        "Prerecorded auto-start: starting show {} ('{}') for user '{}'",
        show.id,
        show.title,
        username
    );

    let result = start_prerecorded_show_stream(state, show, username).await;
    match occurrence_outcome(&result) {
        OccurrenceOutcome::Started => {
            crate::db::finish_prerecorded_occurrence(&state.db, show.id, &key, "started", None)
                .await?;
            Ok(Admission::Started)
        }
        OccurrenceOutcome::Missed(reason) => {
            crate::db::finish_prerecorded_occurrence(
                &state.db,
                show.id,
                &key,
                "missed",
                Some(&reason),
            )
            .await?;
            tracing::warn!(
                "Prerecorded auto-start: show {} occurrence {} missed: {}",
                show.id,
                key,
                reason
            );
            telegram_notify::notify_prerecorded_missed(state, show.id, &show.title, &key, &reason);
            Ok(Admission::Missed(reason))
        }
        OccurrenceOutcome::Release => {
            crate::db::release_prerecorded_occurrence(&state.db, show.id, &key).await?;
            result.map(|_| Admission::Skipped)
        }
    }
}

async fn start_claimed_prerecorded_stream(
    state: &Arc<AppState>,
    show: &models::Show,
    username: &str,
    key: &str,
) -> Result<()> {
    // Generate a long-lived presigned URL for FFmpeg to read from (4 hours)
    let presigned_url = storage::get_presigned_url(state, key, 4 * 3600).await?;
    let push_target = state.config.producer_target();

    tracing::info!(
        "Starting prerecorded stream for show_id={}, user='{}', key='{}'",
        show.id,
        username,
        key
    );

    // Start the prerecorded stream via stream bridge
    crate::stream_bridge::start_prerecorded_stream(
        &state.stream_state,
        username.to_string(),
        &presigned_url,
        &push_target,
    )
    .await
    .map_err(|e| match e {
        crate::stream_bridge::StreamError::ProducerBusy(_) => AppError::Conflict(format!(
            "Prerecorded stream not started: {e}. Stop it first or retry later."
        )),
        other => AppError::Internal(format!("Failed to start prerecorded stream: {}", other)),
    })?;

    // A live recording may still wait in its grace period for a reconnect. The
    // grace end sees this stream as live and would keep waiting, so finalize it
    // now. No show, as for a rehearsal: with this show's id, a drop of the same
    // show would resume a recording that no audio reaches.
    state
        .recording_finalizer
        .go_live(crate::handlers::recording::LiveFinalize::new(state), None)
        .await;

    // Notify via Telegram
    telegram_notify::notify_stream_start(state, username);

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Prerecorded — delete (re-upload)
// ─────────────────────────────────────────────────────────────────────────────

pub async fn api_my_show_delete_upload(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ShowIdQuery>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let (_user, show) = require_user_show(&state, &headers, query.show_id).await?;

    // Delete from R2 if exists
    if let Some(ref key) = show.prerecorded_key {
        let _ = state
            .s3_client
            .delete_object()
            .bucket(&state.config.r2_bucket_name)
            .key(key)
            .send()
            .await;
    }

    // Clear DB fields
    sqlx::query(
        "UPDATE shows SET prerecorded_key = NULL, prerecorded_filename = NULL, prerecorded_confirmed_at = NULL WHERE id = ?",
    )
    .bind(show.id)
    .execute(&state.db)
    .await?;

    tracing::info!("Prerecorded upload deleted for show_id={}", show.id);

    Ok(Json(serde_json::json!({ "success": true })))
}

/// Upload prerecorded file to R2 under the prerecorded/ prefix.
async fn upload_prerecorded_to_r2(
    state: &Arc<AppState>,
    show_id: i64,
    filename: &str,
    data: Vec<u8>,
    content_type: &str,
) -> Result<String> {
    let safe_filename = storage::sanitize_object_name(filename);
    let key = format!("prerecorded/{}/{}", show_id, safe_filename);

    state
        .s3_client
        .put_object()
        .bucket(&state.config.r2_bucket_name)
        .key(&key)
        .body(aws_sdk_s3::primitives::ByteStream::from(data))
        .content_type(content_type)
        .send()
        .await
        .map_err(|e| AppError::Storage(format!("Failed to upload prerecorded file: {}", e)))?;

    Ok(key)
}

// ============================================================================
// Helpers
// ============================================================================

pub async fn require_admin(state: &Arc<AppState>, headers: &HeaderMap) -> Result<models::User> {
    let token = auth::get_session_from_headers(headers);
    let user = auth::get_current_user(state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;

    if !user.role_enum().can_access_admin() {
        return Err(AppError::Forbidden("Admin access required".to_string()));
    }

    Ok(user)
}

/// Require an authenticated user allowed to create shows (host or admin).
///
/// Unlike [`require_admin`], hosts pass this check — they create a constrained,
/// self-assigned show (see [`api_create_show`]).
pub async fn require_show_creator(
    state: &Arc<AppState>,
    headers: &HeaderMap,
) -> Result<models::User> {
    let token = auth::get_session_from_headers(headers);
    let user = auth::get_current_user(state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;

    if !user.role_enum().can_create_show() {
        return Err(AppError::Forbidden(
            "Host or admin access required to create shows".to_string(),
        ));
    }

    Ok(user)
}

/// The signed-in user, the show and what the user may do on it
/// (`hosts::episode_access`). 403 when they do not host it.
pub(super) async fn require_episode_access(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    show_id: i64,
) -> Result<(models::User, models::Show, hosts::EpisodeAccess)> {
    let (user, show) = require_show_viewer(state, headers, show_id).await?;
    let access = hosts::episode_access(&state.db, &user, &show)
        .await?
        .ok_or_else(|| {
            AppError::Forbidden("You can only edit shows you host or created".to_string())
        })?;
    Ok((user, show, access))
}

/// Require a user allowed to EDIT a specific show: admins/superadmins (any
/// show), its hosts (the assigned host, the Show's owner and co-hosts, episode
/// co-hosts), or the creator of a show without a Show. Returns the
/// authenticated user and the loaded show so the caller can reuse it.
pub async fn require_show_editor(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    show_id: i64,
) -> Result<(models::User, models::Show)> {
    let (user, show, _) = require_episode_access(state, headers, show_id).await?;
    Ok((user, show))
}

/// Any signed-in user and the show, for reading what the show detail already
/// gives every viewer (its recording): another host's episode page plays it.
pub async fn require_show_viewer(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    show_id: i64,
) -> Result<(models::User, models::Show)> {
    let token = auth::get_session_from_headers(headers);
    let user = auth::get_current_user(state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    let show: models::Show = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(show_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Show not found".to_string()))?;
    Ok((user, show))
}

/// Like [`require_show_editor`], but for cancelling or deleting the show and
/// changing who hosts it: an episode co-host gets 403.
pub async fn require_show_manager(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    show_id: i64,
) -> Result<(models::User, models::Show)> {
    let (user, show, access) = require_episode_access(state, headers, show_id).await?;
    if access != hosts::EpisodeAccess::Manage {
        return Err(AppError::Forbidden(
            "Only the Show's owner and co-hosts can do this".to_string(),
        ));
    }
    Ok((user, show))
}

#[cfg(test)]
mod tests {
    use super::{
        check_show_times, claim_prerecorded_start, occurrence_outcome, show_window,
        windows_overlap, OccurrenceOutcome,
    };
    use crate::AppError;

    #[test]
    fn producer_busy_marks_the_occurrence_missed() {
        let busy: crate::Result<bool> = Err(AppError::Conflict("Another producer is live".into()));
        assert_eq!(
            occurrence_outcome(&busy),
            OccurrenceOutcome::Missed("Another producer is live".into())
        );
    }

    #[test]
    fn transient_errors_release_and_success_starts() {
        let transient: crate::Result<bool> = Err(AppError::Internal("presign failed".into()));
        assert_eq!(occurrence_outcome(&transient), OccurrenceOutcome::Release);
        assert_eq!(occurrence_outcome(&Ok(true)), OccurrenceOutcome::Started);
    }

    /// A lost show claim is not confirmed playback: the other attempt may fail.
    #[test]
    fn losing_the_show_claim_releases_instead_of_starting() {
        assert_eq!(occurrence_outcome(&Ok(false)), OccurrenceOutcome::Release);
    }

    async fn shows_test_pool() -> sqlx::SqlitePool {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE shows (id INTEGER PRIMARY KEY, prerecorded_started_at TEXT)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO shows (id, prerecorded_started_at) VALUES (1, NULL)")
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    #[tokio::test]
    async fn only_one_of_two_racing_claims_wins() {
        let pool = shows_test_pool().await;

        // Simulates the manual "Go Live" button and the scheduler tick both
        // observing `prerecorded_started_at IS NULL` and racing to claim it.
        let first = claim_prerecorded_start(&pool, 1).await.unwrap();
        let second = claim_prerecorded_start(&pool, 1).await.unwrap();

        assert!(first, "the first caller should win the claim");
        assert!(!second, "the second caller must not also start the stream");
    }

    #[tokio::test]
    async fn claim_fails_gracefully_for_unknown_show() {
        let pool = shows_test_pool().await;
        assert!(!claim_prerecorded_start(&pool, 999).await.unwrap());
    }

    /// Two windows on one date, as the old same-day check compared them.
    fn same_day(start_a: &str, end_a: Option<&str>, start_b: &str, end_b: Option<&str>) -> bool {
        let window = |start, end| show_window("2026-11-28", start, end).unwrap();
        windows_overlap(window(start_a, end_a), window(start_b, end_b))
    }

    #[test]
    fn distinct_windows_do_not_overlap() {
        // 20:00–22:00 vs 22:00–23:00: touch at the boundary, half-open → no clash.
        assert!(!same_day("20:00", Some("22:00"), "22:00", Some("23:00")));
        // Fully separate.
        assert!(!same_day("18:00", Some("19:00"), "20:00", Some("21:00")));
    }

    #[test]
    fn partially_overlapping_windows_clash() {
        assert!(same_day("20:00", Some("22:00"), "21:00", Some("23:00")));
        // Containment.
        assert!(same_day("20:00", Some("23:00"), "21:00", Some("22:00")));
    }

    #[test]
    fn identical_start_always_clashes() {
        // Same start, even with no end times recorded.
        assert!(same_day("20:00", None, "20:00", None));
        assert!(same_day("20:00", Some("22:00"), "20:00", Some("21:00")));
    }

    #[test]
    fn missing_end_is_a_point_inside_another_window() {
        // A start-only show at 21:00 falls inside 20:00–22:00.
        assert!(same_day("21:00", None, "20:00", Some("22:00")));
        // ...but a point at 22:00 is outside the half-open [20:00, 22:00).
        assert!(!same_day("22:00", None, "20:00", Some("22:00")));
    }

    #[test]
    fn an_end_before_the_start_is_on_the_next_day() {
        let (from, to) = show_window("2026-11-28", "23:00", Some("01:00")).unwrap();
        assert_eq!(from.to_string(), "2026-11-28 23:00:00");
        assert_eq!(to.to_string(), "2026-11-29 01:00:00");
        // Over the year end too.
        let (_, to) = show_window("2026-12-31", "22:00", Some("00:30")).unwrap();
        assert_eq!(to.to_string(), "2027-01-01 00:30:00");
        assert!(show_window("2026-11-28", "8:00", Some("10:00")).is_none());
        assert!(show_window("soon", "20:00", Some("22:00")).is_none());
    }

    #[test]
    fn overnight_windows_clash_with_the_next_day() {
        let sat = show_window("2026-11-28", "23:00", Some("01:00")).unwrap();
        // Sunday 00:30–02:00 starts inside Saturday's show.
        let sun = show_window("2026-11-29", "00:30", Some("02:00")).unwrap();
        assert!(windows_overlap(sat, sun));
        assert!(windows_overlap(sun, sat));
        // Sunday 01:00 starts when Saturday's show ends: no clash.
        let after = show_window("2026-11-29", "01:00", Some("03:00")).unwrap();
        assert!(!windows_overlap(sat, after));
        // Saturday 21:00–23:00 ends when the overnight show starts.
        let before = show_window("2026-11-28", "21:00", Some("23:00")).unwrap();
        assert!(!windows_overlap(sat, before));
    }

    #[test]
    fn show_times_pass_midnight_and_run_15_minutes_to_12_hours() {
        for (start, end) in [
            ("20:00", "22:00"),
            ("23:00", "01:00"),
            ("22:13", "00:13"),
            ("18:00", "06:00"),
        ] {
            assert!(check_show_times(start, end).is_ok(), "{start}–{end}");
        }
        let message = |start, end| match check_show_times(start, end) {
            Err(AppError::BadRequest(m)) => m,
            other => panic!("{start}–{end}: {other:?}"),
        };
        assert_eq!(
            message("20:00", "20:10"),
            "The end must be at least 15 minutes after the start"
        );
        assert_eq!(message("18:00", "06:15"), "A show can be 12 h at most");
        // Same start and end = 24 h.
        assert_eq!(message("20:00", "20:00"), "A show can be 12 h at most");
        assert_eq!(message("8:00", "10:00"), "Start and end time must be HH:MM");
    }

    fn recording_version(
        status: &str,
        final_key: Option<&str>,
        archive_key: Option<&str>,
    ) -> crate::models::RecordingVersion {
        crate::models::RecordingVersion {
            id: 15,
            show_id: 27,
            version: "2026-07-01T18-32-48".to_string(),
            status: status.to_string(),
            duration_ms: None,
            marker_count: 0,
            raw_key: Some("recordings/27/2026-07-01T18-32-48/raw.webm".to_string()),
            markers_key: None,
            final_key: final_key.map(str::to_string),
            archive_key: archive_key.map(str::to_string),
            joined_parts: None,
            error_message: None,
            created_at: "2026-07-01T18:32:48".to_string(),
            updated_at: None,
            finalized_at: None,
        }
    }

    // Collapse the download selection to a comparable tag for assertions.
    fn download_tag(v: &crate::models::RecordingVersion) -> Option<(&'static str, String)> {
        super::recording_download(v).map(|(bucket, key)| {
            let tag = match bucket {
                super::RecordingBucket::Default => "default",
                super::RecordingBucket::Shows => "shows",
            };
            (tag, key.to_string())
        })
    }

    #[test]
    fn download_prefers_finalized_then_archive() {
        // Finalized with a final_key → the merged mp3 in the default bucket wins.
        assert_eq!(
            download_tag(&recording_version(
                "finalized",
                Some("recordings/27/v/final.mp3"),
                Some("shows/external/2026-07-01-x/x.mp3")
            )),
            Some(("default", "recordings/27/v/final.mp3".to_string()))
        );
        // Plain streamed take (raw) with an archive mp3 → downloadable from the
        // shows bucket, no finalize needed. This is the #239 fix.
        assert_eq!(
            download_tag(&recording_version(
                "raw",
                None,
                Some("shows/external/2026-07-01-x/x.mp3")
            )),
            Some(("shows", "shows/external/2026-07-01-x/x.mp3".to_string()))
        );
        // Finalized but no final_key yet → fall back to the archive mp3.
        assert_eq!(
            download_tag(&recording_version("finalized", None, Some("shows/x.mp3"))),
            Some(("shows", "shows/x.mp3".to_string()))
        );
        // Nothing published yet (archive upload failed / in flight) → no download.
        assert_eq!(download_tag(&recording_version("raw", None, None)), None);
        // Failed capture with no archive → nothing to offer.
        assert_eq!(download_tag(&recording_version("failed", None, None)), None);
    }
}

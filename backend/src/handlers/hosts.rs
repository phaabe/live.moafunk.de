//! Add, remove and leave the co-hosts of a Show (series) and of one episode.
//!
//! - Only the Show's owner (or an admin) changes the Show's co-hosts. A
//!   co-host may leave. The owner leaves by handing the Show to a co-host.
//! - The owner, a Show co-host (or an admin) changes an episode's co-hosts.
//!   An episode co-host may leave.
//! - Only host accounts can be added: no guests, no admins.
//! - A Show host's profile Instagram handles join the Show's list and leave
//!   it with them; episode co-hosts do not change it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::api::{require_episode_access, require_show_creator, require_show_manager};
use super::profile;
use super::series::{load_series_by_slug, on_air_show_id, MAX_SHOW_HANDLES};
use crate::hosts::{self, EpisodeAccess, Host};
use crate::{announcements, models, AppError, AppState, Result};

#[derive(Serialize)]
pub struct HostAccount {
    id: i64,
    username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    photo_srcset: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    online: bool,
}

/// When each user's app last called `GET /api/auth/me`, by user id. The app
/// calls it once a minute. Memory only: after a restart everyone is offline
/// until their next call. `users.last_online_at` keeps the time for the admin
/// user list.
pub type LastSeen = std::sync::Mutex<HashMap<i64, Instant>>;

/// A minute between calls, plus slack for a background tab's late timer.
pub const ONLINE_FOR: Duration = Duration::from_secs(150);

pub async fn mark_seen(state: &AppState, user_id: i64) {
    state
        .last_seen
        .lock()
        .unwrap()
        .insert(user_id, Instant::now());
    // A failed write must not fail the login or check-in it belongs to.
    if let Err(e) = sqlx::query("UPDATE users SET last_online_at = datetime('now') WHERE id = ?")
        .bind(user_id)
        .execute(&state.db)
        .await
    {
        tracing::warn!("Failed to save last online of user {user_id}: {e}");
    }
}

pub fn is_online(state: &AppState, user_id: i64) -> bool {
    state
        .last_seen
        .lock()
        .unwrap()
        .get(&user_id)
        .is_some_and(|seen| seen.elapsed() < ONLINE_FOR)
}

/// The Show's hosts with their profile photos.
pub async fn series_hosts_with_photos(state: &AppState, series_id: i64) -> Result<Vec<Host>> {
    let mut hosts = hosts::series_hosts(&state.db, series_id).await?;
    for host in &mut hosts {
        host.photo_srcset = profile::photo_srcset(state, host.user_id).await?;
    }
    Ok(hosts)
}

#[derive(Deserialize)]
pub struct HostsQuery {
    #[serde(default)]
    pub admins: bool,
}

/// GET /api/hosts — every active host account by name. With `?admins=true`
/// the admins join the list: whom Add host offers, and the Dashboard's Hosts card.
/// `online` is set for each account whose app checked in lately.
pub async fn api_list_hosts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<HostsQuery>,
) -> Result<impl IntoResponse> {
    require_show_creator(&state, &headers).await?;
    let users: Vec<models::User> = sqlx::query_as(
        "SELECT * FROM users WHERE role = 'host' OR (?1 AND role = 'admin') \
         ORDER BY username COLLATE NOCASE",
    )
    .bind(query.admins)
    .fetch_all(&state.db)
    .await?;
    let mut hosts = Vec::new();
    for u in users.into_iter().filter(|u| !u.is_expired()) {
        hosts.push(HostAccount {
            online: is_online(&state, u.id),
            photo_srcset: profile::photo_srcset(&state, u.id).await?,
            id: u.id,
            username: u.username,
        });
    }
    Ok(Json(hosts))
}

/// An Instagram handle the station knows, from a host's profile (`username`)
/// or from a Show (`show`). The Social media card offers them.
#[derive(Serialize)]
pub struct KnownHandle {
    handle: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    show: Option<String>,
}

/// GET /api/instagram-handles — every Instagram handle on a profile or a Show:
/// the hosts' first (by username), then the Shows' (by name). Each handle
/// once. A profile link Instagram would refuse (a dash, say) is left out.
pub async fn api_list_instagram_handles(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_show_creator(&state, &headers).await?;
    let links: Vec<(String, String)> = sqlx::query_as(
        "SELECT l.value, u.username FROM user_links l JOIN users u ON u.id = l.user_id \
         WHERE l.platform = 'instagram' ORDER BY u.username COLLATE NOCASE, l.position",
    )
    .fetch_all(&state.db)
    .await?;
    let shows: Vec<(String, String)> = sqlx::query_as(
        "SELECT name, instagram_handles FROM show_templates \
         WHERE instagram_handles IS NOT NULL ORDER BY name COLLATE NOCASE",
    )
    .fetch_all(&state.db)
    .await?;
    let from_hosts = links.into_iter().map(|(h, u)| (h, Some(u), None));
    let from_shows = shows.into_iter().flat_map(|(name, raw)| {
        announcements::handles(&raw)
            .into_iter()
            .map(move |h| (h, None, Some(name.clone())))
    });
    let mut list: Vec<KnownHandle> = Vec::new();
    for (raw, username, show) in from_hosts.chain(from_shows) {
        let Some(handle) = announcements::clean_handles(&[raw])
            .ok()
            .and_then(|mut l| l.pop())
        else {
            continue;
        };
        if !list.iter().any(|k| k.handle == handle) {
            list.push(KnownHandle {
                handle,
                username,
                show,
            });
        }
    }
    Ok(Json(list))
}

/// Adds a host's profile Instagram handles to the Show's list (`add`), or
/// takes them off when the host leaves. A host without handles changes
/// nothing; the list keeps at most [`MAX_SHOW_HANDLES`].
pub(super) async fn follow_host_handles(
    db: &SqlitePool,
    series_id: i64,
    user_id: i64,
    add: bool,
) -> Result<()> {
    let links: Vec<String> = sqlx::query_scalar(
        "SELECT value FROM user_links WHERE user_id = ? AND platform = 'instagram' \
         ORDER BY position",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    // A link Instagram would refuse (a dash, say) is left out.
    let theirs: Vec<String> = links
        .into_iter()
        .filter_map(|l| announcements::clean_handles(&[l]).ok()?.pop())
        .collect();
    if theirs.is_empty() {
        return Ok(());
    }
    let raw: Option<String> =
        sqlx::query_scalar("SELECT instagram_handles FROM show_templates WHERE id = ?")
            .bind(series_id)
            .fetch_one(db)
            .await?;
    let mut list = announcements::handles(raw.as_deref().unwrap_or_default());
    if add {
        for h in theirs {
            if !list.contains(&h) {
                list.push(h);
            }
        }
        list.truncate(MAX_SHOW_HANDLES);
    } else {
        list.retain(|h| !theirs.contains(h));
    }
    sqlx::query("UPDATE show_templates SET instagram_handles = ? WHERE id = ?")
        .bind(serde_json::to_string(&list).unwrap_or_default())
        .bind(series_id)
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct AddHostRequest {
    user_id: i64,
}

/// The user to add, or 400 when it is not an active host account.
async fn host_to_add(state: &AppState, user_id: i64) -> Result<models::User> {
    hosts::find_host_account(&state.db, user_id)
        .await?
        .filter(|u| !u.is_expired())
        .ok_or_else(|| {
            AppError::BadRequest("Only host and admin accounts can be added as hosts".to_string())
        })
}

/// POST /api/series/:slug/hosts — the owner adds a co-host to the Show.
pub async fn api_add_series_host(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(req): Json<AddHostRequest>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let row = load_series_by_slug(&state, &slug).await?;
    if !user.role_enum().can_access_admin() && row.owner_user_id != user.id {
        return Err(AppError::Forbidden(
            "Only the Show's owner can change its co-hosts".to_string(),
        ));
    }
    let host = host_to_add(&state, req.user_id).await?;
    if host.id == row.owner_user_id {
        return Err(AppError::Conflict(format!(
            "{} already hosts this Show",
            host.username
        )));
    }
    let added = sqlx::query(
        "INSERT OR IGNORE INTO series_hosts (series_id, user_id, added_by) VALUES (?, ?, ?)",
    )
    .bind(row.id)
    .bind(host.id)
    .bind(user.id)
    .execute(&state.db)
    .await?;
    if added.rows_affected() == 0 {
        return Err(AppError::Conflict(format!(
            "{} already hosts this Show",
            host.username
        )));
    }
    follow_host_handles(&state.db, row.id, host.id, true).await?;
    Ok(Json(series_hosts_with_photos(&state, row.id).await?))
}

/// DELETE /api/series/:slug/hosts/:user_id — the owner removes a co-host, or
/// a co-host leaves the Show.
pub async fn api_remove_series_host(
    State(state): State<Arc<AppState>>,
    Path((slug, user_id)): Path<(String, i64)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let row = load_series_by_slug(&state, &slug).await?;
    let may =
        user.role_enum().can_access_admin() || row.owner_user_id == user.id || user_id == user.id;
    if !may {
        return Err(AppError::Forbidden(
            "Only the Show's owner can change its co-hosts".to_string(),
        ));
    }
    let removed = sqlx::query("DELETE FROM series_hosts WHERE series_id = ? AND user_id = ?")
        .bind(row.id)
        .bind(user_id)
        .execute(&state.db)
        .await?;
    if removed.rows_affected() == 0 {
        return Err(AppError::NotFound("Not a co-host of this Show".to_string()));
    }
    follow_host_handles(&state.db, row.id, user_id, false).await?;
    Ok(Json(series_hosts_with_photos(&state, row.id).await?))
}

/// PUT /api/series/:slug/owner — the owner or an admin hands the Show to one
/// of its co-hosts. The old owner leaves the Show, and the new owner takes
/// over every episode the old owner hosted. Refused while an episode of the
/// Show is on air.
pub async fn api_set_series_owner(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(req): Json<AddHostRequest>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let row = load_series_by_slug(&state, &slug).await?;
    if !user.role_enum().can_access_admin() && row.owner_user_id != user.id {
        return Err(AppError::Forbidden(
            "Only the Show's owner can hand it over".to_string(),
        ));
    }
    if hosts::find_host_account(&state.db, req.user_id)
        .await?
        .filter(|u| !u.is_expired())
        .is_none()
    {
        return Err(AppError::BadRequest(
            "The new owner must be an active host or admin account".to_string(),
        ));
    }
    if let Some(on_air) = on_air_show_id(&state).await {
        let template: Option<i64> =
            sqlx::query_scalar("SELECT template_id FROM shows WHERE id = ?")
                .bind(on_air)
                .fetch_optional(&state.db)
                .await?
                .flatten();
        if template == Some(row.id) {
            return Err(AppError::Conflict(
                "An episode of this Show is on air.".to_string(),
            ));
        }
    }

    let old = row.owner_user_id;
    let mut tx = state.db.begin().await?;
    let cohost = sqlx::query("DELETE FROM series_hosts WHERE series_id = ? AND user_id = ?")
        .bind(row.id)
        .bind(req.user_id)
        .execute(&mut *tx)
        .await?;
    if cohost.rows_affected() == 0 {
        return Err(AppError::BadRequest(
            "The new owner must be a co-host of this Show".to_string(),
        ));
    }
    sqlx::query("UPDATE show_templates SET owner_user_id = ? WHERE id = ?")
        .bind(req.user_id)
        .bind(row.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE shows SET host_user_id = ? WHERE template_id = ? AND host_user_id = ?")
        .bind(req.user_id)
        .bind(row.id)
        .bind(old)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    follow_host_handles(&state.db, row.id, old, false).await?;
    Ok(Json(series_hosts_with_photos(&state, row.id).await?))
}

/// POST /api/shows/:id/hosts — the owner or a Show co-host adds a co-host to
/// one episode.
pub async fn api_add_episode_host(
    State(state): State<Arc<AppState>>,
    Path(show_id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<AddHostRequest>,
) -> Result<impl IntoResponse> {
    let (user, show) = require_show_manager(&state, &headers, show_id).await?;
    let host = host_to_add(&state, req.user_id).await?;
    let current = hosts::episode_hosts(&state.db, &show).await?;
    if current.iter().any(|h| h.user_id == host.id) {
        return Err(AppError::Conflict(format!(
            "{} already hosts this episode",
            host.username
        )));
    }
    sqlx::query("INSERT INTO episode_hosts (show_id, user_id, added_by) VALUES (?, ?, ?)")
        .bind(show.id)
        .bind(host.id)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    Ok(Json(hosts::episode_hosts(&state.db, &show).await?))
}

/// DELETE /api/shows/:id/hosts/:user_id — the owner or a Show co-host removes
/// an episode co-host, or an episode co-host leaves the episode.
pub async fn api_remove_episode_host(
    State(state): State<Arc<AppState>>,
    Path((show_id, user_id)): Path<(i64, i64)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let (user, show, access) = require_episode_access(&state, &headers, show_id).await?;
    if access != EpisodeAccess::Manage && user_id != user.id {
        return Err(AppError::Forbidden(
            "Only the Show's owner and co-hosts can do this".to_string(),
        ));
    }
    let removed = sqlx::query("DELETE FROM episode_hosts WHERE show_id = ? AND user_id = ?")
        .bind(show.id)
        .bind(user_id)
        .execute(&state.db)
        .await?;
    if removed.rows_affected() == 0 {
        return Err(AppError::NotFound(
            "Not a co-host of this episode".to_string(),
        ));
    }
    Ok(Json(hosts::episode_hosts(&state.db, &show).await?))
}

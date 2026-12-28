//! Host API for show series ("Shows" in the host flow). Every host may view a
//! series and its episodes (GET /api/series/:slug); its owner and co-hosts
//! edit it, and they or an admin book its episodes. The list and the edit
//! route only see the series the caller hosts; another slug is a 404 there.

use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    extract::{Multipart, Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use super::api::require_show_creator;
use crate::hosts::{self, HostNames};
use crate::series::{self, EpisodeStatus, RepeatRule, Rhythm};
use crate::{announcements, storage, AppError, AppState, Result};

#[derive(sqlx::FromRow)]
pub(super) struct SeriesRow {
    pub(super) id: i64,
    slug: String,
    pub(super) name: String,
    pub(super) cover_key: Option<String>,
    pub(super) owner_user_id: i64,
    repeat_rule: Option<String>,
    weekday: Option<i64>,
    start_time: Option<String>,
    end_time: Option<String>,
    /// A JSON list of handles, see `announcements::handles`.
    instagram_handles: Option<String>,
}

const SERIES_COLUMNS: &str = "id, slug, name, cover_key, owner_user_id, \
                              repeat_rule, weekday, start_time, end_time, instagram_handles";

/// The most Instagram accounts a Show may list.
pub(super) const MAX_SHOW_HANDLES: usize = 10;

/// A series by slug, whoever owns it. An unknown slug is 404.
pub(super) async fn load_series_by_slug(state: &Arc<AppState>, slug: &str) -> Result<SeriesRow> {
    sqlx::query_as(&format!(
        "SELECT {SERIES_COLUMNS} FROM show_templates WHERE slug = ?"
    ))
    .bind(slug)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Show not found".to_string()))
}

/// Only the owner or a co-host may book and manage the episodes of a series.
/// An admin who does not host it adds themselves as a co-host first.
async fn may_book(state: &AppState, row: &SeriesRow, user: &crate::models::User) -> Result<bool> {
    Ok(
        hosts::series_role(&state.db, row.id, row.owner_user_id, user.id)
            .await?
            .is_some(),
    )
}

/// The owner, a co-host or an admin may edit the series itself.
async fn may_edit(state: &AppState, row: &SeriesRow, user: &crate::models::User) -> Result<bool> {
    Ok(user.role_enum().can_access_admin() || may_book(state, row, user).await?)
}

/// A series by slug for its owner, a co-host or an admin (series edit).
/// Another host gets 403; an unknown slug is 404.
pub(super) async fn load_series_for_editor(
    state: &Arc<AppState>,
    user: &crate::models::User,
    slug: &str,
) -> Result<SeriesRow> {
    let row = load_series_by_slug(state, slug).await?;
    if !may_edit(state, &row, user).await? {
        return Err(AppError::Forbidden(
            "You can only edit your own shows".to_string(),
        ));
    }
    Ok(row)
}

/// A series by slug for its owner, a co-host or an admin (booking
/// endpoints): admins plan every Show on the Timetable. Another host gets
/// 403; an unknown slug is 404.
pub(super) async fn load_series_for_booker(
    state: &Arc<AppState>,
    user: &crate::models::User,
    slug: &str,
) -> Result<SeriesRow> {
    let row = load_series_by_slug(state, slug).await?;
    if !user.role_enum().can_access_admin() && !may_book(state, &row, user).await? {
        return Err(AppError::Forbidden(
            "You can only book episodes of shows you host".to_string(),
        ));
    }
    Ok(row)
}

impl SeriesRow {
    pub(super) fn rhythm(&self) -> Option<Rhythm> {
        Rhythm::from_columns(
            self.repeat_rule.as_deref(),
            self.weekday,
            self.start_time.as_deref(),
            self.end_time.as_deref(),
        )
    }
}

#[derive(Debug, Serialize)]
pub struct SeriesItem {
    id: i64,
    slug: String,
    name: String,
    cover_url: Option<String>,
    /// Small copies of the cover, see `thumbs::srcset`.
    cover_srcset: Option<String>,
    rhythm: Option<Rhythm>,
    /// e.g. "Sundays · 12:00–14:00"; null while the series has no rhythm.
    rhythm_line: Option<String>,
    /// The Show's Instagram accounts, without '@'. Its posts start with them
    /// as collaborators.
    instagram_handles: Vec<String>,
    /// The owner first, then the co-hosts.
    hosts: Vec<hosts::Host>,
}

async fn series_item(state: &Arc<AppState>, row: SeriesRow) -> Result<SeriesItem> {
    let rhythm = row.rhythm();
    let cover_url = match &row.cover_key {
        Some(key) => storage::get_presigned_url(state, key, 3600).await.ok(),
        None => None,
    };
    let cover_srcset = row
        .cover_key
        .as_deref()
        .map(|key| crate::thumbs::srcset(state, key));
    Ok(SeriesItem {
        hosts: super::hosts::series_hosts_with_photos(state, row.id).await?,
        id: row.id,
        rhythm_line: rhythm.as_ref().map(Rhythm::line),
        rhythm,
        slug: row.slug,
        name: row.name,
        instagram_handles: announcements::handles(
            row.instagram_handles.as_deref().unwrap_or_default(),
        ),
        cover_url,
        cover_srcset,
    })
}

/// GET /api/series — the series the caller owns or co-hosts, by name.
pub async fn api_list_series(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let rows: Vec<SeriesRow> = sqlx::query_as(&format!(
        "SELECT {SERIES_COLUMNS} FROM show_templates \
         WHERE slug IS NOT NULL AND (owner_user_id = ?1 OR id IN \
               (SELECT series_id FROM series_hosts WHERE user_id = ?1)) \
         ORDER BY name COLLATE NOCASE, id"
    ))
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        items.push(series_item(&state, row).await?);
    }
    Ok(Json(serde_json::json!({ "series": items })))
}

#[derive(Default)]
struct CreateSeriesForm {
    name: Option<String>,
    repeat_rule: Option<String>,
    weekday: Option<String>,
    start_time: Option<String>,
    end_time: Option<String>,
    cover: Option<Vec<u8>>,
}

impl CreateSeriesForm {
    async fn read(mut multipart: Multipart) -> Result<Self> {
        let mut form = Self::default();
        while let Some(field) = multipart
            .next_field()
            .await
            .map_err(|e| AppError::BadRequest(format!("Failed to read multipart field: {e}")))?
        {
            let name = field.name().unwrap_or("").to_string();
            if name == "cover" {
                let data = field
                    .bytes()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("Failed to read cover: {e}")))?;
                if !data.is_empty() {
                    form.cover = Some(data.to_vec());
                }
                continue;
            }
            let slot = match name.as_str() {
                "name" => &mut form.name,
                "repeat_rule" => &mut form.repeat_rule,
                "weekday" => &mut form.weekday,
                "start_time" => &mut form.start_time,
                "end_time" => &mut form.end_time,
                _ => continue,
            };
            let text = field
                .text()
                .await
                .map_err(|e| AppError::BadRequest(format!("Failed to read {name}: {e}")))?;
            *slot = Some(text);
        }
        Ok(form)
    }

    /// The rhythm, or `None` for "No fixed rhythm" (`repeat_rule=none`).
    fn rhythm(&self) -> Result<Option<Rhythm>> {
        if self.repeat_rule.as_deref().map(str::trim) == Some("none") {
            return Ok(None);
        }
        let repeat_rule = self
            .repeat_rule
            .as_deref()
            .and_then(RepeatRule::parse)
            .ok_or_else(|| {
                AppError::BadRequest(
                    "Repeats must be 'weekly', 'biweekly', 'fourweekly' or 'none'".to_string(),
                )
            })?;
        let weekday = self
            .weekday
            .as_deref()
            .and_then(|d| d.trim().parse::<i64>().ok())
            .filter(|d| (1..=7).contains(d))
            .ok_or_else(|| {
                AppError::BadRequest("Day must be 1 (Monday) to 7 (Sunday)".to_string())
            })?;
        let start = self.start_time.as_deref().unwrap_or("");
        let end = self.end_time.as_deref().unwrap_or("");
        // An end at or before the start is on the next day (23:00–01:00).
        super::api::check_show_times(start, end)?;
        Ok(Some(Rhythm {
            repeat_rule,
            weekday,
            start_time: start.to_string(),
            end_time: end.to_string(),
        }))
    }
}

/// POST /api/series — multipart: `name`, `repeat_rule`
/// (`weekly` | `biweekly` | `fourweekly` | `none`), `weekday` (1-7, Monday first),
/// `start_time`, `end_time` ("HH:MM") and a `cover` image file (required).
/// The Show starts with the owner's profile Instagram handles. A Show has no
/// description (flow rev 57); old ones stay in the column, unused.
/// With `none` (No fixed rhythm) the day and times are not needed: each
/// episode is booked on a free date and time.
pub async fn api_create_series(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    multipart: Multipart,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let form = CreateSeriesForm::read(multipart).await?;

    let name = form.name.as_deref().map(str::trim).unwrap_or("");
    if name.is_empty() {
        return Err(AppError::BadRequest("Name is required".to_string()));
    }
    let rhythm = form.rhythm()?;
    let Some(cover) = form.cover else {
        return Err(AppError::BadRequest(
            "A cover image is required".to_string(),
        ));
    };

    let (id, slug) = series::insert_series(&state.db, user.id, name, None, rhythm.as_ref()).await?;
    super::hosts::follow_host_handles(&state.db, id, user.id, true).await?;

    // Same storage as template covers. No series without its cover:
    // remove the row again if the upload fails.
    match storage::upload_template_cover(&state, id, cover).await {
        Ok(key) => {
            sqlx::query("UPDATE show_templates SET cover_key = ? WHERE id = ?")
                .bind(key)
                .bind(id)
                .execute(&state.db)
                .await?;
        }
        Err(e) => {
            sqlx::query("DELETE FROM show_templates WHERE id = ?")
                .bind(id)
                .execute(&state.db)
                .await?;
            return Err(e);
        }
    }

    let row = load_hosted_series(&state, user.id, &slug).await?;
    Ok((StatusCode::CREATED, Json(series_item(&state, row).await?)))
}

/// PUT /api/series/:slug — the owner, a co-host or an admin edits a series. Same multipart
/// fields as POST /api/series; `cover` is optional and kept when left out. The slug
/// stays, so links keep working. Booked episodes keep their date and time.
pub async fn api_update_series(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    multipart: Multipart,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let row = load_series_for_editor(&state, &user, &slug).await?;
    let form = CreateSeriesForm::read(multipart).await?;

    let name = form.name.as_deref().map(str::trim).unwrap_or("");
    if name.is_empty() {
        return Err(AppError::BadRequest("Name is required".to_string()));
    }
    let rhythm = form.rhythm()?;
    let cover_key = match form.cover {
        Some(cover) => Some(storage::upload_template_cover(&state, row.id, cover).await?),
        None => row.cover_key.clone(),
    };

    sqlx::query(
        "UPDATE show_templates SET name = ?, cover_key = ?, repeat_rule = ?, \
         weekday = ?, start_time = ?, end_time = ? WHERE id = ?",
    )
    .bind(name)
    .bind(cover_key)
    .bind(rhythm.as_ref().map(|r| r.repeat_rule.as_str()))
    .bind(rhythm.as_ref().map(|r| r.weekday))
    .bind(rhythm.as_ref().map(|r| r.start_time.as_str()))
    .bind(rhythm.as_ref().map(|r| r.end_time.as_str()))
    .bind(row.id)
    .execute(&state.db)
    .await?;

    let row = load_series_by_slug(&state, &slug).await?;
    Ok(Json(series_item(&state, row).await?))
}

#[derive(Deserialize)]
pub struct InstagramRequest {
    handles: Vec<String>,
}

/// PUT /api/series/:slug/instagram — the owner, a co-host or an admin sets the
/// Show's Instagram handles (Social media card of its episodes). "@", spaces
/// and duplicates are dropped; at most [`MAX_SHOW_HANDLES`]. Returns the list.
pub async fn api_set_series_instagram(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(req): Json<InstagramRequest>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let row = load_series_by_slug(&state, &slug).await?;
    if !may_edit(&state, &row, &user).await? {
        return Err(AppError::Forbidden(
            "Only the Show's hosts can change its Instagram handles".to_string(),
        ));
    }
    let list = announcements::clean_handles(&req.handles).map_err(AppError::BadRequest)?;
    if list.len() > MAX_SHOW_HANDLES {
        return Err(AppError::BadRequest(format!(
            "A Show can have at most {MAX_SHOW_HANDLES} Instagram handles"
        )));
    }
    sqlx::query("UPDATE show_templates SET instagram_handles = ? WHERE id = ?")
        .bind(serde_json::to_string(&list).unwrap_or_default())
        .bind(row.id)
        .execute(&state.db)
        .await?;
    Ok(Json(list))
}

/// DELETE /api/series/:slug — the owner (or an admin) deletes a Show with all
/// its episodes, past ones too. Refused while one of them is on air. Recording
/// files in R2 and tracks on SoundCloud stay.
pub async fn api_delete_series(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let row = load_series_by_slug(&state, &slug).await?;
    if !(user.role_enum().can_access_admin() || row.owner_user_id == user.id) {
        return Err(AppError::Forbidden(
            "Only the Show's owner can delete it".to_string(),
        ));
    }
    let episodes: Vec<i64> = sqlx::query_scalar("SELECT id FROM shows WHERE template_id = ?")
        .bind(row.id)
        .fetch_all(&state.db)
        .await?;
    if on_air_show_id(&state)
        .await
        .is_some_and(|id| episodes.contains(&id))
    {
        return Err(AppError::Conflict(
            "An episode of this Show is on air.".to_string(),
        ));
    }

    // Episodes first: `shows.template_id` is ON DELETE SET NULL, so deleting
    // only the series would leave its episodes behind without a Show.
    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM shows WHERE template_id = ?")
        .bind(row.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM show_templates WHERE id = ?")
        .bind(row.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    // Covers may not exist; a failed delete only leaves an unused image.
    // shortcut: the Show's own cover (`templates/<id>/cover.png`) stays in R2;
    // delete it too when unused R2 objects start to matter.
    for id in episodes {
        let _ = storage::delete_show_cover(&state, id).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// A series by slug that `user_id` owns or co-hosts; any other is 404.
async fn load_hosted_series(state: &Arc<AppState>, user_id: i64, slug: &str) -> Result<SeriesRow> {
    sqlx::query_as(&format!(
        "SELECT {SERIES_COLUMNS} FROM show_templates WHERE slug = ?1 AND (owner_user_id = ?2 \
         OR id IN (SELECT series_id FROM series_hosts WHERE user_id = ?2))"
    ))
    .bind(slug)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Show not found".to_string()))
}

/// The episode on air, so its end time does not end it: the one being
/// recorded (the session lasts through the reconnect grace after a drop), else
/// the live stream's show, which has no session when "Record this show" is off.
pub(crate) async fn on_air_show_id(state: &AppState) -> Option<i64> {
    let recorded = state.recording_manager.lock().await.current_show_id();
    if recorded.is_some() {
        return recorded;
    }
    state.stream_state.lock().await.on_air_show_id()
}

#[derive(sqlx::FromRow)]
struct EpisodeRow {
    id: i64,
    title: String,
    date: String,
    start_time: Option<String>,
    end_time: Option<String>,
    stream_mode: Option<String>,
    live_ended_at: Option<String>,
    has_file: bool,
    on_soundcloud: bool,
    soundcloud_public: bool,
    own_cover: bool,
}

/// The episode's own cover in a row: its link and its small copies.
type RowCover = (String, String);

/// The covers of the episodes `ids`, each `shows/<id>/cover.png`.
async fn own_covers(
    state: &Arc<AppState>,
    ids: impl Iterator<Item = i64>,
) -> HashMap<i64, RowCover> {
    let mut covers = HashMap::new();
    for id in ids {
        let key = format!("shows/{id}/cover.png");
        if let Ok(url) = storage::get_presigned_url(state, &key, 3600).await {
            covers.insert(id, (url, crate::thumbs::srcset(state, &key)));
        }
    }
    covers
}

#[derive(Debug, Serialize)]
pub struct EpisodeItem {
    id: i64,
    title: String,
    date: String,
    start_time: Option<String>,
    end_time: Option<String>,
    /// "live" | "prerecorded"
    mode: &'static str,
    /// "Live" | "Pre-recorded"
    mode_label: &'static str,
    status: EpisodeStatus,
    /// "Upcoming" | "Finished"
    status_label: &'static str,
    /// A pre-recorded episode has its set file.
    has_file: bool,
    /// "public" | "private" once the recording is on SoundCloud, else null.
    soundcloud: Option<&'static str>,
    /// Where its Instagram posts are (no drafts), pre → onair → post.
    instagram: Vec<PostReading>,
    /// Its reruns, not removed ones, by number. Left out when it has none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reruns: Vec<crate::reruns::Brief>,
    /// Its own cover. Left out when it has the Show's.
    #[serde(skip_serializing_if = "Option::is_none")]
    cover_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cover_srcset: Option<String>,
}

/// One Instagram post of an episode, without text, image or error: what every
/// host may see (like GET /api/shows/:id/announcements/status).
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct PostReading {
    #[serde(skip)]
    show_id: i64,
    slot: String,
    state: String,
    scheduled_at: Option<String>,
    sent_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SeriesDetail {
    #[serde(flatten)]
    series: SeriesItem,
    /// The caller may book and manage its episodes: its owner or a co-host.
    /// An admin who does not host it gets false; they may still edit the
    /// series itself (PUT) and add themselves as a co-host.
    can_edit: bool,
    /// Newest first.
    episodes: Vec<EpisodeItem>,
}

/// GET /api/series/:slug — a series with its episodes. Every host may view
/// it; `can_edit` says whether the caller may manage it.
pub async fn api_get_series(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let row = load_series_by_slug(&state, &slug).await?;
    let can_edit = may_book(&state, &row, &user).await?;
    let rhythm_end = row.rhythm().map(|r| r.end_time);

    let rows: Vec<EpisodeRow> = sqlx::query_as(
        "SELECT id, title, date, start_time, end_time, stream_mode, \
                live_ended_at, prerecorded_filename IS NOT NULL AS has_file, \
                soundcloud_url IS NOT NULL AS on_soundcloud, \
                COALESCE(soundcloud_public, 0) != 0 AS soundcloud_public, \
                cover_generated_at IS NOT cover_copied_at AS own_cover \
         FROM shows WHERE template_id = ? \
         ORDER BY date DESC, start_time DESC, id DESC",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;

    let mut posts: HashMap<i64, Vec<PostReading>> = HashMap::new();
    let readings: Vec<PostReading> = sqlx::query_as(
        "SELECT a.show_id, a.slot, a.state, a.scheduled_at, a.sent_at \
         FROM announcements a JOIN shows s ON s.id = a.show_id \
         WHERE s.template_id = ? AND a.channel = 'instagram' AND a.state <> 'draft' \
         ORDER BY CASE a.slot WHEN 'pre' THEN 0 WHEN 'onair' THEN 1 ELSE 2 END",
    )
    .bind(row.id)
    .fetch_all(&state.db)
    .await?;
    for reading in readings {
        posts.entry(reading.show_id).or_default().push(reading);
    }

    let on_air = on_air_show_id(&state).await;
    let now = Utc::now();
    let mut reruns = crate::reruns::briefs(&state.db, now).await?;
    let mut covers = own_covers(&state, rows.iter().filter(|e| e.own_cover).map(|e| e.id)).await;
    let episodes = rows
        .into_iter()
        .map(|e| {
            let end = series::ended_by_host(
                series::episode_end_utc(
                    &e.date,
                    e.start_time.as_deref(),
                    e.end_time.as_deref(),
                    rhythm_end.as_deref(),
                ),
                e.live_ended_at.as_deref(),
            );
            let on_air =
                series::on_air_for_status(on_air == Some(e.id), e.live_ended_at.as_deref());
            let status = series::episode_status(end, on_air, now);
            let (mode, mode_label) = series::mode_of(e.stream_mode.as_deref());
            let (cover_url, cover_srcset) = covers.remove(&e.id).unzip();
            EpisodeItem {
                id: e.id,
                title: e.title,
                date: e.date,
                start_time: e.start_time,
                end_time: e.end_time,
                mode,
                mode_label,
                status,
                status_label: status.label(),
                has_file: e.has_file,
                soundcloud: soundcloud_state(e.on_soundcloud, e.soundcloud_public),
                instagram: posts.remove(&e.id).unwrap_or_default(),
                reruns: reruns.remove(&e.id).unwrap_or_default(),
                cover_url,
                cover_srcset,
            }
        })
        .collect();

    Ok(Json(SeriesDetail {
        series: series_item(&state, row).await?,
        can_edit,
        episodes,
    }))
}

/// "public" | "private" once the recording is on SoundCloud, else None.
fn soundcloud_state(on_soundcloud: bool, public: bool) -> Option<&'static str> {
    match (on_soundcloud, public) {
        (false, _) => None,
        (true, true) => Some("public"),
        (true, false) => Some("private"),
    }
}

#[derive(sqlx::FromRow)]
struct UpcomingRow {
    id: i64,
    title: String,
    date: String,
    start_time: Option<String>,
    end_time: Option<String>,
    stream_mode: Option<String>,
    live_ended_at: Option<String>,
    show_name: String,
    series_id: i64,
    series_slug: String,
    host_username: String,
    soundcloud_url: Option<String>,
    soundcloud_public: bool,
    own_cover: bool,
}

impl UpcomingRow {
    /// Upcoming until its end (or while on air), then finished.
    fn status(&self, on_air: Option<i64>, now: chrono::DateTime<Utc>) -> EpisodeStatus {
        let end = series::ended_by_host(
            series::episode_end_utc(
                &self.date,
                self.start_time.as_deref(),
                self.end_time.as_deref(),
                None,
            ),
            self.live_ended_at.as_deref(),
        );
        let on_air =
            series::on_air_for_status(on_air == Some(self.id), self.live_ended_at.as_deref());
        series::episode_status(end, on_air, now)
    }

    fn into_item(self, names: &HostNames, cover: Option<RowCover>) -> UpcomingEpisode {
        let (cover_url, cover_srcset) = cover.unzip();
        let (mode, mode_label) = series::mode_of(self.stream_mode.as_deref());
        UpcomingEpisode {
            hosts: names.of_episode(&self.host_username, self.series_id, self.id),
            id: self.id,
            title: self.title,
            date: self.date,
            start_time: self.start_time,
            end_time: self.end_time,
            show_name: self.show_name,
            series_slug: self.series_slug,
            host_username: self.host_username,
            mode,
            mode_label,
            reruns: Vec::new(),
            cover_url,
            cover_srcset,
        }
    }
}

/// The episodes of all hosts' series, for `AND …` date filters and an
/// `ORDER BY`. Start and end fall back to the series rhythm.
const HOST_EPISODES_SQL: &str = "SELECT s.id, s.title, s.date, \
            COALESCE(s.start_time, t.start_time) AS start_time, \
            COALESCE(s.end_time, t.end_time) AS end_time, s.stream_mode, \
            s.live_ended_at, t.name AS show_name, \
            t.id AS series_id, t.slug AS series_slug, u.username AS host_username, \
            s.soundcloud_url, \
            COALESCE(s.soundcloud_public, 0) != 0 AS soundcloud_public, \
            s.cover_generated_at IS NOT s.cover_copied_at AS own_cover \
     FROM shows s \
     JOIN show_templates t ON t.id = s.template_id \
     JOIN users u ON u.id = t.owner_user_id \
     WHERE t.slug IS NOT NULL";

/// One row of the host Dashboard.
#[derive(Debug, Serialize)]
pub struct UpcomingEpisode {
    id: i64,
    /// The episode's own title, e.g. "Brunchtime #31".
    title: String,
    date: String,
    start_time: Option<String>,
    end_time: Option<String>,
    show_name: String,
    /// The Show's slug: its page and its cover on the Dashboard.
    series_slug: String,
    /// The Show's owner.
    host_username: String,
    /// The owner, the Show's co-hosts, then the episode's co-hosts.
    hosts: Vec<String>,
    /// "live" | "prerecorded"
    mode: &'static str,
    /// "Live" | "Pre-recorded"
    mode_label: &'static str,
    /// Its reruns, not removed ones, by number. Left out when it has none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reruns: Vec<crate::reruns::Brief>,
    /// Its own cover. Left out when it has the Show's.
    #[serde(skip_serializing_if = "Option::is_none")]
    cover_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cover_srcset: Option<String>,
}

/// GET /api/upcoming-episodes — the upcoming episodes of all hosts' series,
/// by date and start time.
pub async fn api_upcoming_episodes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_show_creator(&state, &headers).await?;
    // An episode ends at most a day after its date, so older dates are over.
    let rows: Vec<UpcomingRow> = sqlx::query_as(&format!(
        "{HOST_EPISODES_SQL} AND s.date >= date('now', '-2 days') \
         ORDER BY s.date, start_time, s.id"
    ))
    .fetch_all(&state.db)
    .await?;

    let on_air = on_air_show_id(&state).await;
    let now = Utc::now();
    let names = HostNames::load(&state.db).await?;
    let mut reruns = crate::reruns::briefs(&state.db, now).await?;
    let mut covers = own_covers(&state, rows.iter().filter(|e| e.own_cover).map(|e| e.id)).await;
    let episodes: Vec<UpcomingEpisode> = rows
        .into_iter()
        .filter(|e| e.status(on_air, now) == EpisodeStatus::Upcoming)
        .map(|e| {
            let id = e.id;
            let mut item = e.into_item(&names, covers.remove(&id));
            item.reruns = reruns.remove(&id).unwrap_or_default();
            item
        })
        .collect();

    Ok(Json(serde_json::json!({ "episodes": episodes })))
}

/// How many past episodes the Dashboard lists. Each Show's page has them all.
const PAST_EPISODES_LIMIT: usize = 50;

/// One past row of the host Dashboard: an upcoming row plus its status.
#[derive(Debug, Serialize)]
pub struct PastEpisode {
    #[serde(flatten)]
    episode: UpcomingEpisode,
    /// "finished"
    status: EpisodeStatus,
    /// "Finished"
    status_label: &'static str,
    /// "public" | "private" once the recording is on SoundCloud, else null.
    soundcloud: Option<&'static str>,
    /// The track's link (a secret link while private), else null.
    soundcloud_url: Option<String>,
}

/// All hosts' episodes whose broadcast is over, newest first.
async fn past_host_episodes(state: &Arc<AppState>) -> Result<Vec<(UpcomingRow, EpisodeStatus)>> {
    // An episode starts on its date (Berlin), so later dates are not over.
    let rows: Vec<UpcomingRow> = sqlx::query_as(&format!(
        "{HOST_EPISODES_SQL} AND s.date <= date('now', '+1 day') \
         ORDER BY s.date DESC, start_time DESC, s.id DESC"
    ))
    .fetch_all(&state.db)
    .await?;

    let on_air = on_air_show_id(state).await;
    let now = Utc::now();
    Ok(rows
        .into_iter()
        .map(|e| {
            let status = e.status(on_air, now);
            (e, status)
        })
        .filter(|(_, status)| *status != EpisodeStatus::Upcoming)
        .collect())
}

/// GET /api/past-episodes — the Dashboard's Past tab: the latest past
/// episodes of all hosts' series, newest first.
pub async fn api_past_episodes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_show_creator(&state, &headers).await?;
    let names = HostNames::load(&state.db).await?;
    let mut reruns = crate::reruns::briefs(&state.db, Utc::now()).await?;
    let mut past = past_host_episodes(&state).await?;
    past.truncate(PAST_EPISODES_LIMIT);
    let own = past.iter().filter(|(e, _)| e.own_cover).map(|(e, _)| e.id);
    let mut covers = own_covers(&state, own).await;
    let episodes: Vec<PastEpisode> = past
        .into_iter()
        .map(|(mut e, status)| {
            let id = e.id;
            let soundcloud = soundcloud_state(e.soundcloud_url.is_some(), e.soundcloud_public);
            let soundcloud_url = e.soundcloud_url.take();
            let mut episode = e.into_item(&names, covers.remove(&id));
            episode.reruns = reruns.remove(&id).unwrap_or_default();
            PastEpisode {
                soundcloud,
                soundcloud_url,
                episode,
                status,
                status_label: status.label(),
            }
        })
        .collect();
    Ok(Json(serde_json::json!({ "episodes": episodes })))
}

#[derive(sqlx::FromRow)]
struct OverviewRow {
    id: i64,
    slug: String,
    name: String,
    cover_key: Option<String>,
    host_username: String,
}

/// One tile of the Dashboard's Shows grid.
#[derive(Debug, Serialize)]
pub struct SeriesOverviewItem {
    id: i64,
    slug: String,
    name: String,
    cover_url: Option<String>,
    /// Small copies of the cover, see `thumbs::srcset`.
    cover_srcset: Option<String>,
    host_username: String,
    /// The owner, then the co-hosts.
    hosts: Vec<String>,
    /// Episodes whose broadcast is over.
    finished_episodes: usize,
}

/// GET /api/series-overview — every host's Show with its cover, host and
/// number of finished episodes: most episodes first, then by name.
pub async fn api_series_overview(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_show_creator(&state, &headers).await?;
    let rows: Vec<OverviewRow> = sqlx::query_as(
        "SELECT t.id, t.slug, t.name, t.cover_key, u.username AS host_username \
         FROM show_templates t JOIN users u ON u.id = t.owner_user_id \
         WHERE t.slug IS NOT NULL ORDER BY t.name COLLATE NOCASE, t.id",
    )
    .fetch_all(&state.db)
    .await?;

    let mut finished = std::collections::HashMap::<String, usize>::new();
    for (episode, _) in past_host_episodes(&state).await? {
        *finished.entry(episode.series_slug).or_default() += 1;
    }
    let names = HostNames::load(&state.db).await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let cover_url = match &row.cover_key {
            Some(key) => storage::get_presigned_url(&state, key, 3600).await.ok(),
            None => None,
        };
        let cover_srcset = row
            .cover_key
            .as_deref()
            .map(|key| crate::thumbs::srcset(&state, key));
        items.push(SeriesOverviewItem {
            finished_episodes: finished.get(&row.slug).copied().unwrap_or(0),
            id: row.id,
            slug: row.slug,
            name: row.name,
            cover_url,
            cover_srcset,
            hosts: names.of_series(&row.host_username, row.id),
            host_username: row.host_username,
        });
    }
    // A stable sort: equal counts keep the name order of the query.
    items.sort_by_key(|item| std::cmp::Reverse(item.finished_episodes));
    Ok(Json(serde_json::json!({ "series": items })))
}

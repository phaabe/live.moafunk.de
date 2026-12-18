//! Reruns of an episode, the reruns of a week and the rerun times.

use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Europe::Berlin;
use serde::Deserialize;
use serde_json::{json, Value};

use super::api::{require_admin, require_show_creator, require_show_editor, require_show_viewer};
use crate::reruns::{self, Airing, RerunTime};
use crate::{hosts, AppError, AppState, Result};

/// Free rerun times the Change box offers.
const FREE_TILES: usize = 4;

fn local(at: DateTime<Utc>) -> (String, String) {
    let at = at.with_timezone(&Berlin);
    (
        at.format("%Y-%m-%d").to_string(),
        at.format("%H:%M").to_string(),
    )
}

fn airing_json(a: &Airing, now: DateTime<Utc>) -> Value {
    let (start, end) = (a.start().unwrap_or(now), a.end().unwrap_or(now));
    let (date, start_time) = local(start);
    json!({
        "id": a.id,
        "number": a.number,
        "starts_at": a.starts_at,
        "ends_at": a.ends_at,
        "date": date,
        "start_time": start_time,
        "end_time": local(end).1,
        "state": a.state(now),
        "kind": reruns::kind_at(start),
        "set_by_host": a.set_by.is_some(),
        "reason": a.reason,
    })
}

fn free_json(at: DateTime<Utc>) -> Value {
    let (date, start_time) = local(at);
    json!({ "starts_at": reruns::ts(at), "date": date, "start_time": start_time, "kind": reruns::kind_at(at) })
}

/// Planned or aired: counts toward the 2 reruns of an episode.
fn active(a: &Airing) -> bool {
    a.status == "planned" || a.status == "aired"
}

async fn episode_reruns(state: &AppState, show_id: i64, can_edit: bool) -> Result<Value> {
    let now = Utc::now();
    let rows = reruns::airings_of(&state.db, show_id).await?;
    let free = if can_edit {
        reruns::free_for(&state.db, show_id, now, None, FREE_TILES).await?
    } else {
        Vec::new()
    };
    let can_add = can_edit && rows.iter().filter(|a| active(a)).count() < reruns::RERUNS as usize;
    Ok(json!({
        "can_edit": can_edit,
        "can_add": can_add,
        "reruns": rows.iter().map(|a| airing_json(a, now)).collect::<Vec<_>>(),
        "free": free.into_iter().map(free_json).collect::<Vec<_>>(),
    }))
}

/// GET /api/shows/:id/reruns — the episode's reruns. Every host may read
/// them; its hosts and admins also get free times to move one to.
pub async fn api_episode_reruns(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let (user, show) = require_show_viewer(&state, &headers, id).await?;
    let can_edit = hosts::episode_access(&state.db, &user, &show)
        .await?
        .is_some();
    Ok(Json(episode_reruns(&state, id, can_edit).await?))
}

async fn editable(state: &AppState, show_id: i64, rerun_id: i64) -> Result<Airing> {
    let a = reruns::airings_of(&state.db, show_id)
        .await?
        .into_iter()
        .find(|a| a.id == rerun_id)
        .ok_or_else(|| AppError::NotFound("Rerun not found".to_string()))?;
    if a.state(Utc::now()) != "planned" {
        return Err(AppError::Conflict(
            "Only a planned rerun that has not started can change.".to_string(),
        ));
    }
    Ok(a)
}

#[derive(Debug, Deserialize)]
pub struct RerunTimeRequest {
    /// Berlin date and start: "2026-10-26", "13:00".
    date: String,
    start_time: String,
}

/// PUT /api/shows/:id/reruns/:rid — a host moves a planned rerun. Any time
/// after the show that no premiere or other rerun uses.
pub async fn api_change_rerun(
    State(state): State<Arc<AppState>>,
    Path((id, rerun_id)): Path<(i64, i64)>,
    headers: HeaderMap,
    Json(req): Json<RerunTimeRequest>,
) -> Result<impl IntoResponse> {
    let (user, _) = require_show_editor(&state, &headers, id).await?;
    let a = editable(&state, id, rerun_id).await?;
    let at = crate::scheduler::show_start_utc(&req.date, &req.start_time).ok_or_else(|| {
        AppError::BadRequest("date and start_time must be YYYY-MM-DD and HH:MM".into())
    })?;
    let (start, end) = reruns::episode_interval(&state.db, id)
        .await?
        .ok_or_else(|| AppError::BadRequest("The episode has no time".to_string()))?;
    if at < end || at <= Utc::now() {
        return Err(AppError::BadRequest(
            "A rerun starts after the show and in the future.".to_string(),
        ));
    }
    let len = end - start;
    if !reruns::is_free(&state.db, at, len, Some(a.id)).await? {
        return Err(AppError::Conflict(
            "That time is taken by another episode or rerun.".to_string(),
        ));
    }
    sqlx::query("UPDATE episode_airings SET starts_at = ?, ends_at = ?, set_by = ? WHERE id = ?")
        .bind(reruns::ts(at))
        .bind(reruns::ts(at + len))
        .bind(user.id)
        .bind(a.id)
        .execute(&state.db)
        .await?;
    Ok(Json(episode_reruns(&state, id, true).await?))
}

/// DELETE /api/shows/:id/reruns/:rid — the rerun is removed. It stays, so
/// the app does not plan it again.
pub async fn api_remove_rerun(
    State(state): State<Arc<AppState>>,
    Path((id, rerun_id)): Path<(i64, i64)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_show_editor(&state, &headers, id).await?;
    let a = editable(&state, id, rerun_id).await?;
    sqlx::query("UPDATE episode_airings SET status = 'removed' WHERE id = ?")
        .bind(a.id)
        .execute(&state.db)
        .await?;
    Ok(Json(episode_reruns(&state, id, true).await?))
}

/// POST /api/shows/:id/reruns — "Add a rerun": the next free rerun time, at
/// least 12 hours after the show, while fewer than 2 are planned or aired.
pub async fn api_add_rerun(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_show_editor(&state, &headers, id).await?;
    let rows = reruns::airings_of(&state.db, id).await?;
    if rows.iter().filter(|a| active(a)).count() >= reruns::RERUNS as usize {
        return Err(AppError::Conflict(
            "This episode already has 2 reruns.".to_string(),
        ));
    }
    let (start, end) = reruns::episode_interval(&state.db, id)
        .await?
        .ok_or_else(|| AppError::BadRequest("The episode has no time".to_string()))?;
    let after = (end + Duration::hours(12)).max(Utc::now());
    let at = *reruns::free_for(&state.db, id, after, None, 1)
        .await?
        .first()
        .ok_or_else(|| {
            AppError::Conflict("No rerun time is free in the next 14 days.".to_string())
        })?;
    let number = rows.iter().map(|a| a.number).max().unwrap_or(0) + 1;
    sqlx::query(
        "INSERT INTO episode_airings (show_id, number, starts_at, ends_at) VALUES (?, ?, ?, ?)",
    )
    .bind(id)
    .bind(number)
    .bind(reruns::ts(at))
    .bind(reruns::ts(at + (end - start)))
    .execute(&state.db)
    .await?;
    Ok(Json(episode_reruns(&state, id, true).await?))
}

#[derive(Debug, Deserialize)]
pub struct WeekQuery {
    from: String,
    to: String,
}

#[derive(sqlx::FromRow)]
struct WeekRow {
    id: i64,
    show_id: i64,
    number: i64,
    starts_at: String,
    ends_at: String,
    status: String,
    reason: Option<String>,
    set_by: Option<i64>,
    name: String,
    title: String,
    date: String,
    start_time: Option<String>,
    end_time: Option<String>,
    stream_mode: Option<String>,
    series_id: Option<i64>,
    owner: Option<String>,
    host: Option<String>,
}

fn times_json(times: &[RerunTime]) -> Vec<Value> {
    times
        .iter()
        .map(|t| json!({ "id": t.id, "days": t.days, "start": t.start, "end": t.end, "kind": t.kind() }))
        .collect()
}

/// GET /api/reruns?from=YYYY-MM-DD&to=YYYY-MM-DD — the reruns that play in
/// these Berlin days (not removed ones) and the rerun times, for the Schedule.
pub async fn api_week_reruns(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<WeekQuery>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let parse = |v: &str| {
        NaiveDate::parse_from_str(v, "%Y-%m-%d")
            .map_err(|_| AppError::BadRequest("from and to must be YYYY-MM-DD".to_string()))
    };
    let (from, to) = (parse(&query.from)?, parse(&query.to)?);
    if to < from || (to - from).num_days() > 62 {
        return Err(AppError::BadRequest(
            "to must be after from, at most 62 days".into(),
        ));
    }
    let day_start =
        |d: NaiveDate| crate::scheduler::show_start_utc(&d.format("%Y-%m-%d").to_string(), "00:00");
    let (Some(first), Some(last)) = (day_start(from), to.succ_opt().and_then(day_start)) else {
        return Err(AppError::BadRequest("Invalid dates".to_string()));
    };
    let rows: Vec<WeekRow> = sqlx::query_as(
        "SELECT a.id, a.show_id, a.number, a.starts_at, a.ends_at, a.status, a.reason, a.set_by, \
                COALESCE(t.name, s.title) AS name, s.title, s.date, s.start_time, s.end_time, \
                s.stream_mode, t.id AS series_id, o.username AS owner, h.username AS host \
         FROM episode_airings a JOIN shows s ON s.id = a.show_id \
         LEFT JOIN show_templates t ON t.id = s.template_id \
         LEFT JOIN users o ON o.id = t.owner_user_id \
         LEFT JOIN users h ON h.id = s.host_user_id \
         WHERE a.status <> 'removed' AND a.ends_at > ? AND a.starts_at < ? ORDER BY a.starts_at",
    )
    .bind(reruns::ts(first))
    .bind(reruns::ts(last))
    .fetch_all(&state.db)
    .await?;
    let counts: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT show_id, COUNT(*) FROM episode_airings WHERE status <> 'removed' GROUP BY show_id",
    )
    .fetch_all(&state.db)
    .await?;
    let names = hosts::HostNames::load(&state.db).await?;
    let now = Utc::now();
    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let hosts = match (&r.owner, r.series_id) {
                (Some(owner), Some(series)) => names.of_episode(owner, series, r.show_id),
                _ => r.host.iter().cloned().collect(),
            };
            let total = counts.iter().find(|c| c.0 == r.show_id).map_or(0, |c| c.1);
            let a = Airing {
                id: r.id,
                show_id: r.show_id,
                number: r.number,
                starts_at: r.starts_at,
                ends_at: r.ends_at,
                status: r.status,
                reason: r.reason,
                set_by: r.set_by,
            };
            let mut item = airing_json(&a, now);
            let (mode, mode_label) = crate::series::mode_of(r.stream_mode.as_deref());
            item["show_id"] = json!(r.show_id);
            item["total"] = json!(total);
            item["name"] = json!(r.name);
            item["title"] = json!(r.title);
            item["mine"] = json!(hosts.contains(&user.username));
            item["first"] = json!({
                "date": r.date, "start_time": r.start_time, "end_time": r.end_time,
                "mode": mode, "mode_label": mode_label,
            });
            item
        })
        .collect();
    let times = reruns::load_times(&state.db).await?;
    Ok(Json(
        json!({ "reruns": items, "times": times_json(&times) }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct RerunTimeBody {
    /// ISO weekdays, 1 = Monday.
    days: Vec<u32>,
    start: String,
    end: String,
}

fn valid_time(body: &RerunTimeBody) -> Result<(String, String, String)> {
    let quarter = |v: &str| {
        crate::series::parse_hhmm(v)
            .filter(|t| chrono::Timelike::minute(t) % 15 == 0)
            .ok_or_else(|| AppError::BadRequest("Times are HH:MM in quarter hours".to_string()))
    };
    let (start, end) = (quarter(&body.start)?, quarter(&body.end)?);
    let mut days = body.days.clone();
    days.sort_unstable();
    days.dedup();
    if days.is_empty() || days.iter().any(|d| !(1..=7).contains(d)) {
        return Err(AppError::BadRequest("Pick at least one day".to_string()));
    }
    let mut len = (end - start).num_minutes();
    if len <= 0 {
        len += 24 * 60;
    }
    if len < 30 {
        return Err(AppError::BadRequest(
            "A rerun time lasts 30 minutes or more".to_string(),
        ));
    }
    let days = days
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    Ok((days, body.start.clone(), body.end.clone()))
}

async fn times_reply(state: &AppState) -> Result<Json<Value>> {
    let times = reruns::load_times(&state.db).await?;
    Ok(Json(json!({ "times": times_json(&times) })))
}

/// POST /api/rerun-times — admins add a rerun time. Planned reruns stay.
pub async fn api_add_rerun_time(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RerunTimeBody>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;
    let (days, start, end) = valid_time(&body)?;
    sqlx::query("INSERT INTO rerun_times (days, start_time, end_time) VALUES (?, ?, ?)")
        .bind(days)
        .bind(start)
        .bind(end)
        .execute(&state.db)
        .await?;
    times_reply(&state).await
}

/// PUT /api/rerun-times/:id — admins change a rerun time.
pub async fn api_change_rerun_time(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<RerunTimeBody>,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;
    let (days, start, end) = valid_time(&body)?;
    let done =
        sqlx::query("UPDATE rerun_times SET days = ?, start_time = ?, end_time = ? WHERE id = ?")
            .bind(days)
            .bind(start)
            .bind(end)
            .bind(id)
            .execute(&state.db)
            .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound("Rerun time not found".to_string()));
    }
    times_reply(&state).await
}

/// DELETE /api/rerun-times/:id — admins remove a rerun time. Planned reruns stay.
pub async fn api_remove_rerun_time(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    require_admin(&state, &headers).await?;
    sqlx::query("DELETE FROM rerun_times WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    times_reply(&state).await
}

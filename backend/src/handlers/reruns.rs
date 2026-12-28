//! Reruns of an episode and the reruns of a week.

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

use super::api::{require_show_creator, require_show_viewer};
use crate::reruns::{self, Airing};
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
/// them; its hosts also get free times to move one to.
pub async fn api_episode_reruns(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let (user, show) = require_show_viewer(&state, &headers, id).await?;
    let can_edit = hosts::host_access(&state.db, &user, &show).await?.is_some();
    Ok(Json(episode_reruns(&state, id, can_edit).await?))
}

/// Only the episode's hosts set its reruns, admins too: to set a rerun of
/// another host's episode, an admin adds themselves as a host first.
async fn require_rerun_host(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    id: i64,
) -> Result<crate::models::User> {
    let (user, show) = require_show_viewer(state, headers, id).await?;
    if hosts::host_access(&state.db, &user, &show).await?.is_none() {
        return Err(AppError::Forbidden(
            "Only the episode's hosts can set its replays. Add yourself as a host first."
                .to_string(),
        ));
    }
    Ok(user)
}

async fn editable(state: &AppState, show_id: i64, rerun_id: i64) -> Result<Airing> {
    let a = reruns::airings_of(&state.db, show_id)
        .await?
        .into_iter()
        .find(|a| a.id == rerun_id)
        .ok_or_else(|| AppError::NotFound("Replay not found".to_string()))?;
    if a.state(Utc::now()) != "planned" {
        return Err(AppError::Conflict(
            "Only a planned replay that has not started can change.".to_string(),
        ));
    }
    Ok(a)
}

#[derive(Debug, Deserialize)]
pub struct RerunTimeRequest {
    /// Berlin date and start: "2026-10-26", "13:00".
    date: String,
    start_time: String,
    /// A premiere after it may cut it short (Timetable): it then ends there.
    #[serde(default)]
    cut: bool,
}

/// Start and end of a rerun of `show_id` set by hand at `req`: after the
/// show, in the future, on a time no premiere or other rerun (not `except`)
/// has. Its end is the episode's length later, or with `cut` where a premiere
/// starts.
async fn hand_time(
    state: &AppState,
    show_id: i64,
    req: &RerunTimeRequest,
    except: Option<i64>,
) -> Result<(DateTime<Utc>, DateTime<Utc>)> {
    let at = crate::scheduler::show_start_utc(&req.date, &req.start_time).ok_or_else(|| {
        AppError::BadRequest("date and start_time must be YYYY-MM-DD and HH:MM".into())
    })?;
    let (start, end) = reruns::episode_interval(&state.db, show_id)
        .await?
        .ok_or_else(|| AppError::BadRequest("The episode has no time".to_string()))?;
    if at < end || at <= Utc::now() {
        return Err(AppError::BadRequest(
            "A replay starts after the show and in the future.".to_string(),
        ));
    }
    let len = end - start;
    let busy = reruns::Busy::load(
        &state.db,
        at - Duration::days(1),
        at + len + Duration::days(1),
    )
    .await?;
    busy.fit(at, len, except)
        .filter(|&ends| req.cut || ends == at + len)
        .map(|ends| (at, ends))
        .ok_or_else(|| {
            AppError::Conflict("That time is taken by another episode or replay.".to_string())
        })
}

/// PUT /api/shows/:id/reruns/:rid — a host moves a planned rerun. Any time
/// after the show that no premiere or other rerun uses.
pub async fn api_change_rerun(
    State(state): State<Arc<AppState>>,
    Path((id, rerun_id)): Path<(i64, i64)>,
    headers: HeaderMap,
    Json(req): Json<RerunTimeRequest>,
) -> Result<impl IntoResponse> {
    let user = require_rerun_host(&state, &headers, id).await?;
    let a = editable(&state, id, rerun_id).await?;
    let (at, ends) = hand_time(&state, id, &req, Some(a.id)).await?;
    sqlx::query("UPDATE episode_airings SET starts_at = ?, ends_at = ?, set_by = ? WHERE id = ?")
        .bind(reruns::ts(at))
        .bind(reruns::ts(ends))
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
    require_rerun_host(&state, &headers, id).await?;
    let a = editable(&state, id, rerun_id).await?;
    sqlx::query("UPDATE episode_airings SET status = 'removed' WHERE id = ?")
        .bind(a.id)
        .execute(&state.db)
        .await?;
    Ok(Json(episode_reruns(&state, id, true).await?))
}

/// POST /api/shows/:id/reruns — "Add a replay": the next free rerun time, at
/// least 12 hours after the show, while fewer than 2 are planned or aired.
/// With a date and start (Timetable) it plays then, set by the host.
pub async fn api_add_rerun(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    time: Option<Json<RerunTimeRequest>>,
) -> Result<impl IntoResponse> {
    let user = require_rerun_host(&state, &headers, id).await?;
    let rows = reruns::airings_of(&state.db, id).await?;
    if rows.iter().filter(|a| active(a)).count() >= reruns::RERUNS as usize {
        return Err(AppError::Conflict(
            "This episode already has 2 replays.".to_string(),
        ));
    }
    let (at, ends, set_by) = match time {
        Some(Json(req)) => {
            let (at, ends) = hand_time(&state, id, &req, None).await?;
            (at, ends, Some(user.id))
        }
        None => {
            let (start, end) = reruns::episode_interval(&state.db, id)
                .await?
                .ok_or_else(|| AppError::BadRequest("The episode has no time".to_string()))?;
            let after = (end + Duration::hours(12)).max(Utc::now());
            let at = *reruns::free_for(&state.db, id, after, None, 1)
                .await?
                .first()
                .ok_or_else(|| {
                    AppError::Conflict("No replay time is free in the next 14 days.".to_string())
                })?;
            (at, at + (end - start), None)
        }
    };
    let number = rows.iter().map(|a| a.number).max().unwrap_or(0) + 1;
    sqlx::query(
        "INSERT INTO episode_airings (show_id, number, starts_at, ends_at, set_by) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(number)
    .bind(reruns::ts(at))
    .bind(reruns::ts(ends))
    .bind(set_by)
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

/// GET /api/reruns?from=YYYY-MM-DD&to=YYYY-MM-DD — the reruns that play in
/// these Berlin days (not removed ones), for the Schedule.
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
    Ok(Json(json!({ "reruns": items })))
}

#[derive(Debug, Deserialize)]
pub struct HourQuery {
    /// Berlin date and start: "2026-12-17", "18:00".
    date: String,
    start_time: String,
}

#[derive(sqlx::FromRow)]
struct CandidateRow {
    #[sqlx(flatten)]
    show: crate::models::Show,
    name: String,
    start: Option<String>,
    end: Option<String>,
}

/// Where a rerun at `at` would end, if it can play there.
fn fit_json(busy: &reruns::Busy, at: DateTime<Utc>, len: Duration, except: Option<i64>) -> Value {
    busy.fit(at, len, except).map_or(
        Value::Null,
        |ends| json!({ "end_time": local(ends).1, "cut": ends < at + len }),
    )
}

/// GET /api/reruns/candidates?date=YYYY-MM-DD&start_time=HH:MM — the episodes
/// the caller may set a rerun of at this hour (Timetable · Rerun): the ones
/// they host, also for admins, newest first. Each says if its premiere is after the hour,
/// its reruns, and where a new or moved rerun would end (`fit`, null when the
/// time is taken; `cut` when a premiere stops it early).
pub async fn api_rerun_candidates(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<HourQuery>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    let at = crate::scheduler::show_start_utc(&query.date, &query.start_time).ok_or_else(|| {
        AppError::BadRequest("date and start_time must be YYYY-MM-DD and HH:MM".into())
    })?;
    // Later premieres cannot rerun in reach of this hour anyway.
    let last = (at + Duration::days(reruns::LOOKAHEAD_DAYS))
        .with_timezone(&Berlin)
        .format("%Y-%m-%d")
        .to_string();
    let rows: Vec<CandidateRow> = sqlx::query_as(
        "SELECT s.*, COALESCE(t.name, s.title) AS name, COALESCE(s.start_time, t.start_time) AS start, \
                COALESCE(s.end_time, t.end_time) AS end \
         FROM shows s LEFT JOIN show_templates t ON t.id = s.template_id \
         WHERE s.date <= ? ORDER BY s.date DESC, start DESC",
    )
    .bind(last)
    .fetch_all(&state.db)
    .await?;
    let airings = reruns::all_airings(&state.db).await?;
    let now = Utc::now();
    let mut episodes = Vec::new();
    for row in rows {
        // shortcut: one access check per episode; fine for a few hundred episodes.
        if hosts::host_access(&state.db, &user, &row.show)
            .await?
            .is_none()
        {
            continue;
        }
        let Some((start, end)) =
            reruns::interval(&row.show.date, row.start.as_deref(), row.end.as_deref())
        else {
            continue;
        };
        episodes.push((row, start, end));
    }
    let longest = episodes
        .iter()
        .map(|(_, s, e)| *e - *s)
        .max()
        .unwrap_or_default();
    let busy = reruns::Busy::load(
        &state.db,
        at - Duration::days(1),
        at + longest + Duration::days(1),
    )
    .await?;
    let items: Vec<Value> = episodes
        .into_iter()
        .map(|(row, start, end)| {
            let len = end - start;
            let after = at < end;
            let own: Vec<&Airing> = airings
                .iter()
                .filter(|a| a.show_id == row.show.id)
                .collect();
            let reruns: Vec<Value> = own
                .iter()
                .map(|a| {
                    let mut item = airing_json(a, now);
                    if !after && a.state(now) == "planned" {
                        item["fit"] = fit_json(&busy, at, len, Some(a.id));
                    }
                    item
                })
                .collect();
            let can_add = own.iter().filter(|a| active(a)).count() < reruns::RERUNS as usize;
            let cover = format!("shows/{}/cover.png", row.show.id);
            json!({
                "show_id": row.show.id,
                "name": row.name,
                "title": row.show.title,
                "date": row.show.date,
                "start_time": local(start).1,
                "end_time": local(end).1,
                "minutes": len.num_minutes(),
                "cover_srcset": row
                    .show
                    .cover_generated_at
                    .as_ref()
                    .map(|_| crate::thumbs::srcset(&state, &cover)),
                "after": after,
                "can_add": can_add,
                "fit": if after || !can_add { Value::Null } else { fit_json(&busy, at, len, None) },
                "reruns": reruns,
            })
        })
        .collect();
    Ok(Json(json!({ "episodes": items })))
}

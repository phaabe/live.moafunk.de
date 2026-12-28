//! Episodes in the host's own calendar (flow rev 112–115): one episode as an
//! .ics file, and a private feed with every episode a host hosts, for
//! calendar apps to subscribe to.
//!
//! Calendar apps cannot sign in, so the feed URL carries a random token. The
//! host can reset it; the old link then stops at once.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::api::require_show_creator;
use crate::{auth, hosts, models, scheduler, series, AppError, AppState, Result};

/// The feed keeps ended episodes this many days.
const FEED_DAYS_BACK: i64 = 30;
/// A feed read this recently means the host subscribed: no dialog after Book.
const SUBSCRIBED_DAYS: i64 = 14;

pub async fn migrate(pool: &SqlitePool) -> std::result::Result<(), sqlx::Error> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS calendar_feeds (\
             user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE, \
             token TEXT NOT NULL UNIQUE, \
             read_at TEXT, \
             ask_after_booking INTEGER NOT NULL DEFAULT 1)",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/calendar", get(settings))
        .route("/api/calendar/reset", post(reset))
        .route("/api/calendar/ask", put(set_ask))
        .route("/api/calendar/feed/:file", get(feed))
        .route("/api/shows/:id/calendar.ics", get(episode_file))
}

#[derive(Debug, Serialize)]
struct Settings {
    /// The subscribe link (https). Calendar apps take it as is or as webcal://.
    feed_url: String,
    /// Show "Save this episode to your calendar?" after Book: not turned off,
    /// and the feed was not read in the last [`SUBSCRIBED_DAYS`].
    ask_after_booking: bool,
}

/// The user's feed row, made on first use.
async fn settings_of(state: &AppState, user_id: i64) -> Result<Settings> {
    sqlx::query("INSERT OR IGNORE INTO calendar_feeds (user_id, token) VALUES (?, ?)")
        .bind(user_id)
        .bind(auth::generate_session_token())
        .execute(&state.db)
        .await?;
    let (token, ask_after_booking): (String, bool) = sqlx::query_as(
        "SELECT token, ask_after_booking = 1 AND (read_at IS NULL OR read_at < datetime('now', ?)) \
         FROM calendar_feeds WHERE user_id = ?",
    )
    .bind(format!("-{SUBSCRIBED_DAYS} days"))
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;
    Ok(Settings {
        feed_url: format!("{}/api/calendar/feed/{token}.ics", base(state)),
        ask_after_booking,
    })
}

/// GET /api/calendar — the signed-in host's feed link and dialog setting.
async fn settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    Ok(Json(settings_of(&state, user.id).await?))
}

/// POST /api/calendar/reset — a new feed link; the old one stops at once.
async fn reset(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    settings_of(&state, user.id).await?;
    // Nobody reads the new link yet, so the dialog after Book comes back.
    sqlx::query("UPDATE calendar_feeds SET token = ?, read_at = NULL WHERE user_id = ?")
        .bind(auth::generate_session_token())
        .bind(user.id)
        .execute(&state.db)
        .await?;
    Ok(Json(settings_of(&state, user.id).await?))
}

#[derive(Debug, Deserialize)]
struct AskIn {
    ask: bool,
}

/// PUT /api/calendar/ask — "Don't ask again" after Book (`ask: false`).
async fn set_ask(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AskIn>,
) -> Result<impl IntoResponse> {
    let user = require_show_creator(&state, &headers).await?;
    settings_of(&state, user.id).await?;
    sqlx::query("UPDATE calendar_feeds SET ask_after_booking = ? WHERE user_id = ?")
        .bind(body.ask)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    Ok(Json(settings_of(&state, user.id).await?))
}

/// GET /api/calendar/feed/<token>.ics — no sign-in: the token is the key.
/// Every episode the token's user hosts, from [`FEED_DAYS_BACK`] days ago on.
/// A cancelled booking is deleted, so it leaves the calendar on the next read.
async fn feed(State(state): State<Arc<AppState>>, Path(file): Path<String>) -> Result<Response> {
    let not_found = || AppError::NotFound("Calendar not found".to_string());
    let token = file.strip_suffix(".ics").ok_or_else(not_found)?;
    let user_id: i64 = sqlx::query_scalar("SELECT user_id FROM calendar_feeds WHERE token = ?")
        .bind(token)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(not_found)?;
    sqlx::query("UPDATE calendar_feeds SET read_at = datetime('now') WHERE user_id = ?")
        .bind(user_id)
        .execute(&state.db)
        .await?;
    let since = (Utc::now() - Duration::days(FEED_DAYS_BACK))
        .format("%Y-%m-%d")
        .to_string();
    let shows: Vec<models::Show> = sqlx::query_as(&format!(
        "SELECT * FROM shows s WHERE s.date >= ?1 AND {} ORDER BY s.date, s.start_time, s.id",
        hosts::HOSTS_EPISODE_SQL
    ))
    .bind(since)
    .bind(user_id)
    .fetch_all(&state.db)
    .await?;
    let mut events = Vec::with_capacity(shows.len());
    for show in &shows {
        events.extend(event(&state, show).await?);
    }
    let body = ics(Some("Moafunk · your episodes"), &events, Utc::now());
    Ok((
        [
            (header::CONTENT_TYPE, "text/calendar; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response())
}

/// GET /api/shows/:id/calendar.ics — one episode as a file, for everyone who
/// may open the episode page. A copy: later changes do not reach it.
async fn episode_file(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<Response> {
    let token = auth::get_session_from_headers(&headers);
    auth::get_current_user(&state, token.as_deref())
        .await
        .ok_or_else(|| AppError::Unauthorized("Not authenticated".to_string()))?;
    let show: models::Show = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Show not found".to_string()))?;
    let event = event(&state, &show)
        .await?
        .ok_or_else(|| AppError::Validation("This episode has no time yet.".to_string()))?;
    let disposition = format!(
        "attachment; filename=\"{}.ics\"",
        series::slug_base(&show.title)
    );
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "text/calendar; charset=utf-8".to_string(),
            ),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        ics(None, &[event], Utc::now()),
    )
        .into_response())
}

fn base(state: &AppState) -> &str {
    state.config.admin_base_url.trim_end_matches('/')
}

#[derive(Debug)]
struct Event {
    uid: String,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    summary: String,
    description: String,
    url: String,
}

/// The calendar event of one episode, or `None` while it has no valid time.
async fn event(state: &AppState, show: &models::Show) -> Result<Option<Event>> {
    let (Some(start_time), Some(end_time)) = (show.start_time.as_deref(), show.end_time.as_deref())
    else {
        return Ok(None);
    };
    let (Some(start), Some(end)) = (
        scheduler::show_start_utc(&show.date, start_time),
        scheduler::show_end_utc(&show.date, Some(start_time), end_time),
    ) else {
        return Ok(None);
    };
    let names: Vec<String> = hosts::episode_hosts(&state.db, show)
        .await?
        .into_iter()
        .map(|h| h.username)
        .collect();
    let base = base(state);
    let url = format!("{base}/#/shows/{}", show.id);
    let mode = match show.stream_mode.as_deref() {
        Some("prerecorded") => "Pre-recorded",
        _ => "Live",
    };
    let mut description = mode.to_string();
    if !names.is_empty() {
        description.push_str(&format!("\nHosts: {}", names.join(", ")));
    }
    description.push('\n');
    description.push_str(&url);
    // The host part keeps staging and production events apart.
    let host = base.split("://").last().unwrap_or(base);
    Ok(Some(Event {
        uid: format!("show-{}@{host}", show.id),
        start,
        end,
        summary: format!("{} · Moafunk", show.title),
        description,
        url,
    }))
}

/// An iCalendar document (RFC 5545). `feed_name` marks a subscribed feed.
fn ics(feed_name: Option<&str>, events: &[Event], now: DateTime<Utc>) -> String {
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//Moafunk//Episodes//EN".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        "METHOD:PUBLISH".to_string(),
    ];
    if let Some(name) = feed_name {
        lines.push(format!("X-WR-CALNAME:{}", text(name)));
        // Apple and Outlook take these; Google keeps its own pace (12–24 h).
        lines.push("REFRESH-INTERVAL;VALUE=DURATION:PT1H".to_string());
        lines.push("X-PUBLISHED-TTL:PT1H".to_string());
    }
    for e in events {
        lines.extend([
            "BEGIN:VEVENT".to_string(),
            format!("UID:{}", e.uid),
            format!("DTSTAMP:{}", utc(now)),
            format!("DTSTART:{}", utc(e.start)),
            format!("DTEND:{}", utc(e.end)),
            format!("SUMMARY:{}", text(&e.summary)),
            format!("DESCRIPTION:{}", text(&e.description)),
            format!("URL:{}", e.url),
            "END:VEVENT".to_string(),
        ]);
    }
    lines.push("END:VCALENDAR".to_string());
    let mut out = String::new();
    for line in &lines {
        out.push_str(&fold(line));
        out.push_str("\r\n");
    }
    out
}

fn utc(t: DateTime<Utc>) -> String {
    t.format("%Y%m%dT%H%M%SZ").to_string()
}

/// A TEXT value: backslash, semicolon, comma and line breaks escaped.
fn text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
}

/// Lines over 75 octets go on after CRLF and a space, never inside a UTF-8 character.
fn fold(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + line.len() / 25);
    let mut octets = 0;
    for c in line.chars() {
        if octets + c.len_utf8() > 75 {
            out.push_str("\r\n ");
            octets = 1;
        }
        out.push(c);
        octets += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broadcast_tests::{add_user, headers, state_with};
    use axum::{body::to_bytes, http::StatusCode};
    use chrono::TimeZone;
    use serde_json::{json, Value};

    async fn setup() -> (Arc<AppState>, tempfile::TempDir) {
        state_with(json!({ "admin_base_url": "https://admin.test/" })).await
    }

    async fn add_show(state: &Arc<AppState>, id: i64, host: i64, date: &str, times: (&str, &str)) {
        sqlx::query(
            "INSERT INTO shows (id, title, date, show_type, host_user_id, start_time, end_time) \
             VALUES (?, ?, ?, 'external', ?, ?, ?)",
        )
        .bind(id)
        .bind(format!("Brunchtime #{id}"))
        .bind(date)
        .bind(host)
        .bind(times.0)
        .bind(times.1)
        .execute(&state.db)
        .await
        .unwrap();
    }

    fn day(offset: i64) -> String {
        (Utc::now() + Duration::days(offset))
            .format("%Y-%m-%d")
            .to_string()
    }

    async fn body(response: Response) -> (StatusCode, String, Option<String>) {
        let status = response.status();
        let kind = response
            .headers()
            .get(header::CONTENT_TYPE)
            .map(|v| v.to_str().unwrap().to_string());
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap(), kind)
    }

    async fn own(state: &Arc<AppState>, user: i64) -> Value {
        let response = settings(State(state.clone()), headers(state, user).await)
            .await
            .unwrap()
            .into_response();
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn read_feed(state: &Arc<AppState>, url: &str) -> Result<String> {
        let file = url.rsplit('/').next().unwrap().to_string();
        let (status, text, kind) = body(feed(State(state.clone()), Path(file)).await?).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(kind.as_deref(), Some("text/calendar; charset=utf-8"));
        Ok(text)
    }

    /// Unfolded lines, as a calendar app reads them.
    fn lines(ics: &str) -> Vec<String> {
        ics.replace("\r\n ", "")
            .split("\r\n")
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn writes_escaped_folded_crlf_lines() {
        let at = Utc.with_ymd_and_hms(2026, 7, 5, 10, 0, 0).unwrap();
        let event = Event {
            uid: "show-1@admin.test".into(),
            start: at,
            end: at + Duration::hours(2),
            summary: "Soul; disco, house · Moafunk".into(),
            description: format!("Live\nHosts: lena\\jonas\n{}", "ü".repeat(60)),
            url: "https://admin.test/#/shows/1".into(),
        };
        let out = ics(None, &[event], at);
        assert!(out.ends_with("END:VCALENDAR\r\n"));
        assert!(
            !out.replace("\r\n", "").contains('\n'),
            "only CRLF line ends"
        );
        for line in out.split("\r\n") {
            assert!(line.len() <= 75, "folded: {line}");
        }
        let all = lines(&out);
        assert!(all.contains(&"SUMMARY:Soul\\; disco\\, house · Moafunk".to_string()));
        assert!(all.contains(&format!(
            "DESCRIPTION:Live\\nHosts: lena\\\\jonas\\n{}",
            "ü".repeat(60)
        )));
        assert!(all.contains(&"DTSTART:20260705T100000Z".to_string()));
        assert!(all.contains(&"DTEND:20260705T120000Z".to_string()));
        assert!(!out.contains("X-WR-CALNAME"), "one file is no feed");
    }

    #[tokio::test]
    async fn one_episode_file_in_utc_with_hosts_and_link() {
        let (state, _temp) = setup().await;
        let lena = add_user(&state, "lena", "host").await;
        let jonas = add_user(&state, "jonas", "host").await;
        // Summer time: 12:00 in Berlin is 10:00 UTC. 23:00–01:00 ends the next day.
        add_show(&state, 31, lena, "2026-07-05", ("12:00", "14:00")).await;
        add_show(&state, 32, lena, "2026-07-05", ("23:00", "01:00")).await;

        let response = episode_file(State(state.clone()), Path(31), headers(&state, jonas).await)
            .await
            .unwrap();
        assert_eq!(
            response.headers()[header::CONTENT_DISPOSITION],
            "attachment; filename=\"brunchtime-31.ics\""
        );
        let (_, text, kind) = body(response).await;
        assert_eq!(kind.as_deref(), Some("text/calendar; charset=utf-8"));
        let all = lines(&text);
        for want in [
            "UID:show-31@admin.test",
            "DTSTART:20260705T100000Z",
            "DTEND:20260705T120000Z",
            "SUMMARY:Brunchtime #31 · Moafunk",
            "DESCRIPTION:Live\\nHosts: lena\\nhttps://admin.test/#/shows/31",
            "URL:https://admin.test/#/shows/31",
        ] {
            assert!(all.contains(&want.to_string()), "{want} in {all:?}");
        }

        let (_, text, _) = body(
            episode_file(State(state.clone()), Path(32), headers(&state, lena).await)
                .await
                .unwrap(),
        )
        .await;
        assert!(lines(&text).contains(&"DTEND:20260705T230000Z".to_string()));
    }

    #[tokio::test]
    async fn episode_file_needs_a_session_and_a_time() {
        let (state, _temp) = setup().await;
        let lena = add_user(&state, "lena", "host").await;
        add_show(&state, 31, lena, "2026-07-05", ("12:00", "14:00")).await;
        sqlx::query("UPDATE shows SET start_time = NULL WHERE id = 31")
            .execute(&state.db)
            .await
            .unwrap();
        let no_time =
            episode_file(State(state.clone()), Path(31), headers(&state, lena).await).await;
        assert!(matches!(no_time, Err(AppError::Validation(_))));
        let no_session = episode_file(State(state.clone()), Path(31), HeaderMap::new()).await;
        assert!(matches!(no_session, Err(AppError::Unauthorized(_))));
    }

    #[tokio::test]
    async fn feed_lists_own_episodes_from_30_days_back() {
        let (state, _temp) = setup().await;
        let lena = add_user(&state, "lena", "host").await;
        let jonas = add_user(&state, "jonas", "host").await;
        add_show(&state, 1, lena, &day(-40), ("12:00", "14:00")).await;
        add_show(&state, 2, lena, &day(-3), ("12:00", "14:00")).await;
        add_show(&state, 3, lena, &day(7), ("12:00", "14:00")).await;
        add_show(&state, 4, jonas, &day(7), ("20:00", "22:00")).await;
        // An episode co-host gets the episode too.
        add_show(&state, 5, jonas, &day(9), ("20:00", "22:00")).await;
        sqlx::query("INSERT INTO episode_hosts (show_id, user_id) VALUES (5, ?)")
            .bind(lena)
            .execute(&state.db)
            .await
            .unwrap();

        let url = own(&state, lena).await["feed_url"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(url.starts_with("https://admin.test/api/calendar/feed/"));
        assert!(url.ends_with(".ics"));
        let text = read_feed(&state, &url).await.unwrap();
        let uids: Vec<String> = lines(&text)
            .into_iter()
            .filter(|l| l.starts_with("UID:"))
            .collect();
        assert_eq!(
            uids,
            [
                "UID:show-2@admin.test",
                "UID:show-3@admin.test",
                "UID:show-5@admin.test"
            ]
        );
        assert!(lines(&text).contains(&"X-WR-CALNAME:Moafunk · your episodes".to_string()));
        assert!(text.contains("REFRESH-INTERVAL;VALUE=DURATION:PT1H\r\n"));

        // A cancelled booking leaves the feed.
        sqlx::query("DELETE FROM shows WHERE id = 3")
            .execute(&state.db)
            .await
            .unwrap();
        assert!(!read_feed(&state, &url).await.unwrap().contains("show-3@"));
    }

    #[tokio::test]
    async fn reading_the_feed_ends_the_dialog_and_reset_brings_it_back() {
        let (state, _temp) = setup().await;
        let lena = add_user(&state, "lena", "host").await;
        let first = own(&state, lena).await;
        assert_eq!(first["ask_after_booking"], true);
        // The link stays the same until it is reset.
        assert_eq!(own(&state, lena).await["feed_url"], first["feed_url"]);

        read_feed(&state, first["feed_url"].as_str().unwrap())
            .await
            .unwrap();
        assert_eq!(own(&state, lena).await["ask_after_booking"], false);

        // Read 15 days ago: no longer subscribed.
        sqlx::query("UPDATE calendar_feeds SET read_at = datetime('now', '-15 days')")
            .execute(&state.db)
            .await
            .unwrap();
        assert_eq!(own(&state, lena).await["ask_after_booking"], true);

        let response = reset(State(state.clone()), headers(&state, lena).await)
            .await
            .unwrap()
            .into_response();
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let after: Value = serde_json::from_slice(&bytes).unwrap();
        assert_ne!(after["feed_url"], first["feed_url"]);
        assert_eq!(after["ask_after_booking"], true);
        let old = first["feed_url"]
            .as_str()
            .unwrap()
            .rsplit('/')
            .next()
            .unwrap();
        let gone = feed(State(state.clone()), Path(old.to_string())).await;
        assert!(matches!(gone, Err(AppError::NotFound(_))));
        let no_suffix = feed(State(state.clone()), Path("abc".to_string())).await;
        assert!(matches!(no_suffix, Err(AppError::NotFound(_))));
    }

    #[tokio::test]
    async fn dont_ask_again_turns_the_dialog_off() {
        let (state, _temp) = setup().await;
        let lena = add_user(&state, "lena", "host").await;
        let guest = add_user(&state, "juno", "guest").await;
        set_ask(
            State(state.clone()),
            headers(&state, lena).await,
            Json(AskIn { ask: false }),
        )
        .await
        .unwrap();
        assert_eq!(own(&state, lena).await["ask_after_booking"], false);
        // Guests have no feed.
        let refused = settings(State(state.clone()), headers(&state, guest).await).await;
        assert!(matches!(refused, Err(AppError::Forbidden(_))));
    }
}

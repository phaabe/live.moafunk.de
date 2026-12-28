//! Booking API against real handlers, SQLite and a small fake R2.

use super::*;
use crate::broadcast_tests::{add_user, headers, state_with};
use crate::fake_r2::FakeR2;
use crate::series::{RepeatRule, Rhythm};
use axum::{
    body::{to_bytes, Body},
    extract::{FromRequest, Multipart, Path, Query},
    http::{HeaderMap, Request, StatusCode},
};
use chrono::Datelike;
use handlers::booking;
use serde_json::{json, Value};

async fn booking_state() -> (Arc<AppState>, tempfile::TempDir, FakeR2) {
    let (r2, endpoint) = FakeR2::serve().await;
    let (state, temp) = state_with(json!({ "r2_endpoint": endpoint })).await;
    (state, temp, r2)
}

// ── Helpers ─────────────────────────────────────────────────────────────────

fn sundays() -> Rhythm {
    Rhythm {
        repeat_rule: RepeatRule::Weekly,
        weekday: 7,
        start_time: "12:00".to_string(),
        end_time: "14:00".to_string(),
    }
}

/// A series of `owner` with the Sunday 12:00–14:00 rhythm. Returns (id, slug).
async fn series(state: &Arc<AppState>, owner: i64) -> (i64, String) {
    crate::series::insert_series(&state.db, owner, "Brunchtime", None, Some(&sundays()))
        .await
        .unwrap()
}

async fn json_of(response: impl IntoResponse) -> (StatusCode, Value) {
    let response = response.into_response();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn slots(state: &Arc<AppState>, user: i64, slug: &str) -> Result<Vec<Value>> {
    let response = booking::api_series_slots(
        State(state.clone()),
        Path(slug.to_string()),
        headers(state, user).await,
    )
    .await?;
    Ok(json_of(response).await.1["slots"]
        .as_array()
        .unwrap()
        .clone())
}

async fn book(
    state: &Arc<AppState>,
    user: i64,
    slug: &str,
    slot: &Value,
    mode: &str,
    upload_id: Option<&str>,
) -> Result<Value> {
    let request = serde_json::from_value(json!({
        "date": slot["date"], "start_time": slot["start_time"], "end_time": slot["end_time"],
        "mode": mode, "upload_id": upload_id
    }))
    .unwrap();
    let response = booking::api_book_episode(
        State(state.clone()),
        Path(slug.to_string()),
        headers(state, user).await,
        axum::Json(request),
    )
    .await?;
    let (status, body) = json_of(response).await;
    assert_eq!(status, StatusCode::CREATED);
    Ok(body)
}

/// One second of 8 kHz mono silence.
fn wav_one_second() -> Vec<u8> {
    let rate: u32 = 8000;
    let data_len = rate * 2;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(wav.len() + data_len as usize, 0);
    wav
}

const BOUNDARY: &str = "booking-test-boundary";

async fn chunk_form(data: &[u8]) -> Multipart {
    let mut body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"chunk\"; filename=\"blob\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    let request = Request::builder()
        .header(
            "content-type",
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(body))
        .unwrap();
    Multipart::from_request(request, &()).await.unwrap()
}

async fn upload_init(
    state: &Arc<AppState>,
    user: i64,
    slug: &str,
    filename: &str,
    chunks: u32,
) -> Result<String> {
    let request =
        serde_json::from_value(json!({"filename": filename, "total_chunks": chunks})).unwrap();
    let response = booking::api_series_upload_init(
        State(state.clone()),
        Path(slug.to_string()),
        headers(state, user).await,
        axum::Json(request),
    )
    .await?;
    Ok(json_of(response).await.1["session_id"]
        .as_str()
        .unwrap()
        .to_string())
}

async fn upload_chunk(
    state: &Arc<AppState>,
    user: i64,
    slug: &str,
    session: &str,
    index: u32,
    data: &[u8],
) -> Result<()> {
    booking::api_series_upload_chunk(
        State(state.clone()),
        Path((slug.to_string(), session.to_string())),
        Query(serde_json::from_value(json!({ "index": index })).unwrap()),
        headers(state, user).await,
        chunk_form(data).await,
    )
    .await
    .map(|_| ())
}

async fn upload_finalize(
    state: &Arc<AppState>,
    user: i64,
    slug: &str,
    session: &str,
) -> Result<Value> {
    let response = booking::api_series_upload_finalize(
        State(state.clone()),
        Path((slug.to_string(), session.to_string())),
        headers(state, user).await,
    )
    .await?;
    Ok(json_of(response).await.1)
}

/// The full upload: two chunks of a one-second WAV. Returns the upload id.
async fn upload_set(state: &Arc<AppState>, user: i64, slug: &str, filename: &str) -> String {
    let wav = wav_one_second();
    let (first, second) = wav.split_at(wav.len() / 2);
    let session = upload_init(state, user, slug, filename, 2).await.unwrap();
    upload_chunk(state, user, slug, &session, 0, first)
        .await
        .unwrap();
    upload_chunk(state, user, slug, &session, 1, second)
        .await
        .unwrap();
    let done = upload_finalize(state, user, slug, &session).await.unwrap();
    assert_eq!(done["filename"], filename);
    assert_eq!(done["duration"], 1, "duration in seconds from ffprobe");
    done["upload_id"].as_str().unwrap().to_string()
}

#[derive(sqlx::FromRow, Debug)]
struct Episode {
    title: String,
    template_id: Option<i64>,
    host_user_id: Option<i64>,
    created_by: Option<i64>,
    show_type: String,
    stream_mode: Option<String>,
    prerecorded_key: Option<String>,
    prerecorded_filename: Option<String>,
    prerecorded_confirmed_at: Option<String>,
}

async fn episode(state: &Arc<AppState>, id: i64) -> Option<Episode> {
    sqlx::query_as(
        "SELECT title, template_id, host_user_id, created_by, show_type, stream_mode, \
         prerecorded_key, prerecorded_filename, prerecorded_confirmed_at \
         FROM shows WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .unwrap()
}

/// An episode of the series inserted directly (e.g. one in the past).
async fn insert_episode(state: &Arc<AppState>, series_id: i64, host: i64, date: &str) -> i64 {
    sqlx::query(
        "INSERT INTO shows (title, date, start_time, end_time, show_type, host_user_id, \
         created_by, stream_mode, template_id) \
         VALUES ('Brunchtime', ?, '12:00', '14:00', 'external', ?, ?, 'live', ?)",
    )
    .bind(date)
    .bind(host)
    .bind(host)
    .bind(series_id)
    .execute(&state.db)
    .await
    .unwrap()
    .last_insert_rowid()
}

async fn cancel(state: &Arc<AppState>, user: i64, id: i64) -> Result<()> {
    booking::api_cancel_booking(State(state.clone()), Path(id), headers(state, user).await)
        .await
        .map(|_| ())
}

async fn replace_file(state: &Arc<AppState>, user: i64, id: i64, upload_id: &str) -> Result<()> {
    let request = serde_json::from_value(json!({ "upload_id": upload_id })).unwrap();
    booking::api_replace_prerecorded(
        State(state.clone()),
        Path(id),
        headers(state, user).await,
        axum::Json(request),
    )
    .await
    .map(|_| ())
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[tokio::test]
async fn slots_follow_the_rhythm_and_leave_out_taken_times() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;

    let free = slots(&state, host, &slug).await.unwrap();
    assert!((11..=12).contains(&free.len()), "12 weeks of Sundays");
    let today = chrono::Utc::now()
        .with_timezone(&chrono_tz::Europe::Berlin)
        .date_naive();
    for slot in &free {
        let date =
            chrono::NaiveDate::parse_from_str(slot["date"].as_str().unwrap(), "%Y-%m-%d").unwrap();
        assert_eq!(date.weekday(), chrono::Weekday::Sun);
        assert!(date >= today && date < today + chrono::Duration::weeks(12));
        assert_eq!(
            (&slot["start_time"], &slot["end_time"]),
            (&json!("12:00"), &json!("14:00"))
        );
    }

    // Any show on that date that overlaps the slot takes it.
    sqlx::query(
        "INSERT INTO shows (title, date, start_time, end_time) VALUES ('Other', ?, '13:00', '15:00')",
    )
    .bind(free[0]["date"].as_str().unwrap())
    .execute(&state.db)
    .await
    .unwrap();
    let after = slots(&state, host, &slug).await.unwrap();
    assert_eq!(after, free[1..]);

    // A series without a rhythm has no slots.
    let (_, bare) = crate::series::insert_series(&state.db, host, "Bare", None, None)
        .await
        .unwrap();
    assert!(slots(&state, host, &bare).await.unwrap().is_empty());
}

#[tokio::test]
async fn booking_a_live_slot_creates_one_linked_episode() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (series_id, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();

    let booked = book(&state, host, &slug, &free[0], "live", None)
        .await
        .unwrap();
    let id = booked["id"].as_i64().unwrap();
    let row = episode(&state, id).await.unwrap();
    assert_eq!(row.title, "Brunchtime #1");
    assert_eq!(row.template_id, Some(series_id));
    assert_eq!((row.host_user_id, row.created_by), (Some(host), Some(host)));
    assert_eq!(row.show_type, "external");
    assert_eq!(row.stream_mode.as_deref(), Some("live"));
    assert!(row.prerecorded_key.is_none());
    assert!(!slots(&state, host, &slug).await.unwrap().contains(&free[0]));

    // The slot is taken now: 409 and no second row.
    let count = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM shows")
            .fetch_one(&state.db)
            .await
            .unwrap()
    };
    let before = count().await;
    assert!(matches!(
        book(&state, host, &slug, &free[0], "live", None).await,
        Err(AppError::Conflict(_))
    ));
    assert_eq!(count().await, before);

    // The past cannot be booked.
    let past = json!({"date": "2020-01-05", "start_time": "12:00", "end_time": "14:00"});
    assert!(matches!(
        book(&state, host, &slug, &past, "live", None).await,
        Err(AppError::BadRequest(_))
    ));
    assert_eq!(count().await, before);

    // The rhythm is only the preset: any free time ahead works too.
    let mut off_rhythm = free[1].clone();
    off_rhythm["start_time"] = json!("15:00");
    off_rhythm["end_time"] = json!("16:30");
    book(&state, host, &slug, &off_rhythm, "live", None)
        .await
        .unwrap();
    assert_eq!(count().await, before + 1);
}

/// The next number follows the highest one, not the episode count: some
/// numbers have no episode here. Unnumbered episodes are counted.
#[tokio::test]
async fn a_booking_takes_the_highest_number_plus_one() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (series_id, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let old_episode = |title: &'static str| {
        sqlx::query("INSERT INTO shows (title, date, template_id) VALUES (?, '2020-01-05', ?)")
            .bind(title)
            .bind(series_id)
            .execute(&state.db)
    };
    let booked_title = |slot: usize| {
        let (state, slug, free) = (&state, &slug, &free);
        async move {
            let booked = book(state, host, slug, &free[slot], "live", None)
                .await
                .unwrap();
            let id = booked["id"].as_i64().unwrap();
            episode(state, id).await.unwrap().title
        }
    };

    old_episode("Brunchtime with friends").await.unwrap();
    assert_eq!(booked_title(0).await, "Brunchtime #2");
    // The first number counts, also after a gap.
    old_episode("Brunchtime #28 - Gang #76").await.unwrap();
    old_episode("Brunchtime #9").await.unwrap();
    assert_eq!(booked_title(1).await, "Brunchtime #29");
    assert_eq!(booked_title(2).await, "Brunchtime #30");
}

/// "No fixed rhythm": the host picks any free date and time ahead, live or
/// pre-recorded.
#[tokio::test]
async fn a_series_without_a_rhythm_books_a_free_date_and_time() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (series_id, slug) = crate::series::insert_series(&state.db, host, "Bare", None, None)
        .await
        .unwrap();
    let day = |days: i64| {
        (chrono::Utc::now() + chrono::Duration::days(days))
            .with_timezone(&chrono_tz::Europe::Berlin)
            .format("%Y-%m-%d")
            .to_string()
    };
    let free = json!({"date": day(3), "start_time": "20:00", "end_time": "22:00"});

    let booked = book(&state, host, &slug, &free, "live", None)
        .await
        .unwrap();
    let row = episode(&state, booked["id"].as_i64().unwrap())
        .await
        .unwrap();
    assert_eq!(row.title, "Bare #1");
    assert_eq!(row.template_id, Some(series_id));

    let upload = upload_set(&state, host, &slug, "set.wav").await;
    let later = json!({"date": day(10), "start_time": "18:30", "end_time": "19:45"});
    let pre = book(&state, host, &slug, &later, "prerecorded", Some(&upload))
        .await
        .unwrap();
    assert_eq!(pre["mode"], "prerecorded");

    // The same time again overlaps the first episode: 409.
    assert!(matches!(
        book(&state, host, &slug, &free, "live", None).await,
        Err(AppError::Conflict(_))
    ));
    // In the past, shorter than 15 min, longer than 12 h (22:00 to 20:00 the
    // next day is 22 h), or not HH:MM: 400.
    let past = json!({"date": "2020-01-05", "start_time": "20:00", "end_time": "22:00"});
    let short = json!({"date": day(4), "start_time": "20:00", "end_time": "20:10"});
    let long = json!({"date": day(4), "start_time": "22:00", "end_time": "20:00"});
    let sloppy = json!({"date": day(4), "start_time": "8:00", "end_time": "10:00"});
    let no_date = json!({"date": "soon", "start_time": "20:00", "end_time": "22:00"});
    for slot in [past, short, long, sloppy, no_date] {
        assert!(
            matches!(
                book(&state, host, &slug, &slot, "live", None).await,
                Err(AppError::BadRequest(_))
            ),
            "{slot}"
        );
    }
}

/// Today's date in Berlin plus `days`, as "YYYY-MM-DD".
fn berlin_day(days: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::days(days))
        .with_timezone(&chrono_tz::Europe::Berlin)
        .format("%Y-%m-%d")
        .to_string()
}

/// 23:00–01:00 ends on the next day, and clashes are found across midnight.
#[tokio::test]
async fn a_show_passes_midnight_and_clashes_across_it() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = crate::series::insert_series(&state.db, host, "Bare", None, None)
        .await
        .unwrap();
    let (sat, sun) = (berlin_day(3), berlin_day(4));
    let night = json!({"date": sat, "start_time": "23:00", "end_time": "01:00"});
    let booked = book(&state, host, &slug, &night, "live", None)
        .await
        .unwrap();
    let row: (String, String, String) =
        sqlx::query_as("SELECT date, start_time, end_time FROM shows WHERE id = ?")
            .bind(booked["id"].as_i64().unwrap())
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(row, (sat.clone(), "23:00".to_string(), "01:00".to_string()));

    // The next day 00:30 starts inside it; 22:00–23:30 the same day ends inside it.
    let early = json!({"date": sun, "start_time": "00:30", "end_time": "02:00"});
    let before = json!({"date": sat, "start_time": "22:00", "end_time": "23:30"});
    for slot in [early, before] {
        assert!(
            matches!(
                book(&state, host, &slug, &slot, "live", None).await,
                Err(AppError::Conflict(_))
            ),
            "{slot}"
        );
    }
    // 01:00 the next day starts when it ends: free.
    let after = json!({"date": sun, "start_time": "01:00", "end_time": "02:00"});
    book(&state, host, &slug, &after, "live", None)
        .await
        .unwrap();
}

/// "Start show now" sends the current minute; ten minutes back is the past.
#[tokio::test]
async fn start_show_now_books_the_current_minute() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = crate::series::insert_series(&state.db, host, "Bare", None, None)
        .await
        .unwrap();
    let at = |minutes: i64| {
        let t = (chrono::Utc::now() + chrono::Duration::minutes(minutes))
            .with_timezone(&chrono_tz::Europe::Berlin);
        (
            t.format("%Y-%m-%d").to_string(),
            t.format("%H:%M").to_string(),
        )
    };
    let ((date, start), (_, end)) = (at(0), at(120));
    let now = json!({"date": date, "start_time": start, "end_time": end});
    let booked = book(&state, host, &slug, &now, "live", None).await.unwrap();
    assert_eq!(booked["start_time"], start);

    let ((date, start), (_, end)) = (at(-10), at(-5));
    let gone = json!({"date": date, "start_time": start, "end_time": end});
    assert!(matches!(
        book(&state, host, &slug, &gone, "live", None).await,
        Err(AppError::BadRequest(_))
    ));
}

/// A show booked 30 min ago that nobody brought on air: after a confirm
/// (`take_over`) another host books over it and it ends where they start.
/// A show on air in the last 10 min, or one that started less than 10 min
/// ago, still blocks its time.
#[tokio::test]
async fn an_idle_show_is_booked_over_after_a_confirm() {
    let (state, _temp, _r2) = booking_state().await;
    let idle_host = add_user(&state, "idle", "host").await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = crate::series::insert_series(&state.db, host, "Bare", None, None)
        .await
        .unwrap();
    let at = |minutes: i64| {
        let t = (chrono::Utc::now() + chrono::Duration::minutes(minutes))
            .with_timezone(&chrono_tz::Europe::Berlin);
        (
            t.format("%Y-%m-%d").to_string(),
            t.format("%H:%M").to_string(),
        )
    };
    let ((idle_date, idle_start), (_, idle_end)) = (at(-30), at(90));
    let idle = sqlx::query(
        "INSERT INTO shows (title, date, status, start_time, end_time, host_user_id) \
         VALUES ('Idle', ?, 'scheduled', ?, ?, ?)",
    )
    .bind(&idle_date)
    .bind(&idle_start)
    .bind(&idle_end)
    .bind(idle_host)
    .execute(&state.db)
    .await
    .unwrap()
    .last_insert_rowid();
    let ((date, start), (_, end)) = (at(0), at(60));
    let now = json!({"date": date, "start_time": start, "end_time": end});
    let take_over = |value: bool| {
        let mut slot = now.clone();
        slot["take_over"] = json!(value);
        slot
    };
    let listed = |times: Value| times["times"][0]["take_over"].clone();
    let (today, tomorrow) = (berlin_day(0), berlin_day(1));

    // Started 10 min ago or more: idle. Less: not yet.
    let started = crate::scheduler::show_start_utc(&idle_date, &idle_start).unwrap();
    for (minutes, idle_now) in [(9, false), (10, true)] {
        let then = started + chrono::Duration::minutes(minutes);
        assert_eq!(
            handlers::api::can_take_over(&state, idle, &idle_date, &idle_start, then)
                .await
                .unwrap(),
            idle_now,
            "{minutes} min after the start"
        );
    }

    // Seen on air 5 min ago: it still blocks, also with the confirm.
    let seen_on_air = |minutes_ago: i64| {
        let at = chrono::Utc::now() - chrono::Duration::minutes(minutes_ago);
        sqlx::query("UPDATE shows SET on_air_at = ? WHERE id = ?")
            .bind(at.to_rfc3339())
            .bind(idle)
            .execute(&state.db)
    };
    seen_on_air(5).await.unwrap();
    let times = booked_times(&state, headers(&state, host).await, &today, &tomorrow)
        .await
        .unwrap();
    assert_eq!(listed(times), json!(false));
    assert!(matches!(
        book_with(&state, host, &slug, &take_over(true)).await,
        Err(AppError::Conflict(_))
    ));
    // Off air for 11 min: idle again.
    seen_on_air(11).await.unwrap();

    // Idle: Book Slot sees it, but booking still needs the confirm.
    let times = booked_times(&state, headers(&state, host).await, &today, &tomorrow)
        .await
        .unwrap();
    assert_eq!(listed(times), json!(true));
    assert!(matches!(
        book_with(&state, host, &slug, &now).await,
        Err(AppError::Conflict(_))
    ));
    let ended: Option<String> = sqlx::query_scalar("SELECT end_time FROM shows WHERE id = ?")
        .bind(idle)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(ended.as_deref(), Some(idle_end.as_str()));

    // Confirmed: booked, and the idle show now ends where the new one starts.
    let booked = book_with(&state, host, &slug, &take_over(true))
        .await
        .unwrap();
    assert_eq!(booked["start_time"], start);
    let ended: Option<String> = sqlx::query_scalar("SELECT end_time FROM shows WHERE id = ?")
        .bind(idle)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(ended.as_deref(), Some(start.as_str()));
    let window = handlers::api::show_window(&idle_date, &idle_start, ended.as_deref()).unwrap();
    let new = handlers::api::show_window(&date, &start, Some(&end)).unwrap();
    assert!(!handlers::api::windows_overlap(window, new));
}

/// Book with the slot JSON as the request body (it may carry `take_over`).
async fn book_with(state: &Arc<AppState>, user: i64, slug: &str, body: &Value) -> Result<Value> {
    let request = serde_json::from_value(json!({
        "mode": "live",
        "date": body["date"], "start_time": body["start_time"], "end_time": body["end_time"],
        "take_over": body.get("take_over").cloned().unwrap_or(json!(false)),
    }))
    .unwrap();
    let response = booking::api_book_episode(
        State(state.clone()),
        Path(slug.to_string()),
        headers(state, user).await,
        axum::Json(request),
    )
    .await?;
    let (status, body) = json_of(response).await;
    assert_eq!(status, StatusCode::CREATED);
    Ok(body)
}

async fn booked_times(
    state: &Arc<AppState>,
    headers: HeaderMap,
    from: &str,
    to: &str,
) -> Result<Value> {
    let query = serde_json::from_value(json!({"from": from, "to": to})).unwrap();
    let response =
        handlers::api::api_booked_times(State(state.clone()), headers, Query(query)).await?;
    Ok(json_of(response).await.1)
}

/// Book Slot marks taken times with the show's name, from the day before `from`.
#[tokio::test]
async fn booked_times_list_times_and_show_names() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = crate::series::insert_series(&state.db, host, "Bare", None, None)
        .await
        .unwrap();
    let night = json!({"date": berlin_day(3), "start_time": "23:00", "end_time": "01:00"});
    book(&state, host, &slug, &night, "live", None)
        .await
        .unwrap();

    // From the next day: the overnight show still reaches in.
    let times = booked_times(
        &state,
        headers(&state, host).await,
        &berlin_day(4),
        &berlin_day(10),
    )
    .await
    .unwrap();
    let mut listed = night.clone();
    listed["take_over"] = json!(false);
    listed["name"] = json!("Bare");
    listed["title"] = json!("Bare #1");
    listed["mode"] = json!("live");
    listed["mode_label"] = json!("Live");
    listed["mine"] = json!(true);
    listed["hosts"] = json!(["host"]);
    listed["id"] = times["times"][0]["id"].clone();
    assert!(listed["id"].is_i64());
    assert_eq!(times["times"], json!([listed]), "the Show's name");
    let none = booked_times(
        &state,
        headers(&state, host).await,
        &berlin_day(5),
        &berlin_day(10),
    )
    .await
    .unwrap();
    assert_eq!(none["times"], json!([]));

    // A show without a Show lists its own title.
    sqlx::query(
        "INSERT INTO shows (title, date, start_time, end_time) VALUES ('Loose', ?, '10:00', '11:00')",
    )
    .bind(berlin_day(6))
    .execute(&state.db)
    .await
    .unwrap();
    let loose = booked_times(
        &state,
        headers(&state, host).await,
        &berlin_day(6),
        &berlin_day(6),
    )
    .await
    .unwrap();
    assert_eq!(loose["times"][0]["name"], "Loose");

    // A bad or too long range: 400. Not signed in: 401.
    for (from, to) in [
        ("soon", "later"),
        ("2026-12-10", "2026-12-01"),
        ("2026-01-01", "2026-12-31"),
    ] {
        assert!(
            matches!(
                booked_times(&state, headers(&state, host).await, from, to).await,
                Err(AppError::BadRequest(_))
            ),
            "{from}–{to}"
        );
    }
    assert!(matches!(
        booked_times(&state, HeaderMap::new(), &berlin_day(1), &berlin_day(2)).await,
        Err(AppError::Unauthorized(_))
    ));
}

#[tokio::test]
async fn a_set_is_uploaded_first_then_booked_as_prerecorded() {
    let (state, _temp, r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();

    assert!(matches!(
        upload_init(&state, host, &slug, "set.flac", 1).await,
        Err(AppError::BadRequest(_))
    ));
    // Not all chunks: finalize refuses.
    let partial = upload_init(&state, host, &slug, "part.wav", 2)
        .await
        .unwrap();
    upload_chunk(&state, host, &slug, &partial, 0, b"half")
        .await
        .unwrap();
    assert!(matches!(
        upload_finalize(&state, host, &slug, &partial).await,
        Err(AppError::BadRequest(_))
    ));

    // An unfinished upload cannot be booked.
    assert!(matches!(
        book(&state, host, &slug, &free[0], "prerecorded", Some(&partial)).await,
        Err(AppError::BadRequest(_))
    ));

    let upload = upload_set(&state, host, &slug, "set.wav").await;
    // Finalize is safe to repeat.
    let again = upload_finalize(&state, host, &slug, &upload).await.unwrap();
    assert_eq!(
        (&again["filename"], &again["duration"]),
        (&json!("set.wav"), &json!(1))
    );

    let booked = book(&state, host, &slug, &free[0], "prerecorded", Some(&upload))
        .await
        .unwrap();
    assert_eq!(booked["mode"], "prerecorded");
    let row = episode(&state, booked["id"].as_i64().unwrap())
        .await
        .unwrap();
    let key = row.prerecorded_key.expect("the set is linked");
    assert_eq!(row.prerecorded_filename.as_deref(), Some("set.wav"));
    assert_eq!(row.stream_mode.as_deref(), Some("prerecorded"));
    assert!(row.prerecorded_confirmed_at.is_some());
    {
        let objects = r2.objects.lock().unwrap();
        let stored = &objects[&format!("{}/{key}", state.config.r2_bucket_name)];
        assert_eq!(stored, &wav_one_second(), "the joined chunks are the file");
        assert!(
            !objects
                .keys()
                .any(|k| k.contains("/chunk-") && k.contains(&upload)),
            "the chunks are removed"
        );
    }

    // One file plays in one episode.
    assert!(matches!(
        book(&state, host, &slug, &free[1], "prerecorded", Some(&upload)).await,
        Err(AppError::BadRequest(_))
    ));
}

/// A pre-recorded episode may be booked before its set exists. The first
/// file comes later through Replace file and confirms the set.
#[tokio::test]
async fn a_prerecorded_episode_is_booked_without_a_file_and_gets_it_later() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();

    let booked = book(&state, host, &slug, &free[0], "prerecorded", None)
        .await
        .unwrap();
    assert_eq!(booked["mode"], "prerecorded");
    assert_eq!(booked["prerecorded_filename"], Value::Null);
    let id = booked["id"].as_i64().unwrap();
    let row = episode(&state, id).await.unwrap();
    assert_eq!(row.stream_mode.as_deref(), Some("prerecorded"));
    assert_eq!(row.prerecorded_key, None);
    assert_eq!(row.prerecorded_filename, None);
    assert_eq!(row.prerecorded_confirmed_at, None);

    let set = upload_set(&state, host, &slug, "set.wav").await;
    replace_file(&state, host, id, &set).await.unwrap();
    let uploaded = episode(&state, id).await.unwrap();
    assert!(uploaded.prerecorded_key.is_some());
    assert_eq!(uploaded.prerecorded_filename.as_deref(), Some("set.wav"));
    assert!(uploaded.prerecorded_confirmed_at.is_some());
}

#[tokio::test]
async fn replacing_the_file_keeps_the_booking() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let first = upload_set(&state, host, &slug, "first.wav").await;
    let id = book(&state, host, &slug, &free[0], "prerecorded", Some(&first))
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let before = episode(&state, id).await.unwrap();

    let second = upload_set(&state, host, &slug, "second.wav").await;
    replace_file(&state, host, id, &second).await.unwrap();
    let after = episode(&state, id).await.unwrap();
    assert_eq!(after.prerecorded_filename.as_deref(), Some("second.wav"));
    assert_ne!(after.prerecorded_key, before.prerecorded_key);
    assert_eq!(after.stream_mode.as_deref(), Some("prerecorded"));
    assert_eq!(
        after.prerecorded_confirmed_at,
        before.prerecorded_confirmed_at
    );
    assert!(
        slots(&state, host, &slug).await.unwrap()[0] != free[0],
        "still booked"
    );

    // Once the set plays, it stays.
    sqlx::query("UPDATE shows SET prerecorded_started_at = ? WHERE id = ?")
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    let late = upload_set(&state, host, &slug, "late.wav").await;
    assert!(matches!(
        replace_file(&state, host, id, &late).await,
        Err(AppError::Conflict(_))
    ));
    assert_eq!(
        episode(&state, id)
            .await
            .unwrap()
            .prerecorded_filename
            .as_deref(),
        Some("second.wav")
    );

    // A live episode has no file to replace.
    let live = book(&state, host, &slug, &free[1], "live", None)
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let third = upload_set(&state, host, &slug, "third.wav").await;
    assert!(matches!(
        replace_file(&state, host, live, &third).await,
        Err(AppError::BadRequest(_))
    ));
}

/// The R2 key of a finished upload, or None while it is unfinished.
async fn file_key(state: &Arc<AppState>, upload_id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT file_key FROM series_uploads WHERE session_id = ?")
        .bind(upload_id)
        .fetch_one(&state.db)
        .await
        .unwrap()
}

/// Chunks may arrive in any order. A chunk sent again (a retry) replaces the
/// first copy.
#[tokio::test]
async fn chunks_may_arrive_out_of_order_and_be_sent_again() {
    let (state, _temp, r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;
    let wav = wav_one_second();
    let parts: Vec<&[u8]> = wav.chunks(wav.len().div_ceil(3)).collect();
    assert_eq!(parts.len(), 3);

    assert!(
        matches!(
            upload_init(&state, host, &slug, "set.wav", 0).await,
            Err(AppError::BadRequest(_))
        ),
        "an upload needs at least one chunk"
    );
    let session = upload_init(&state, host, &slug, "set.wav", 3)
        .await
        .unwrap();
    for (index, data) in [
        (2, parts[2]),
        (0, &b"broken copy"[..]),
        (1, parts[1]),
        (0, parts[0]),
    ] {
        upload_chunk(&state, host, &slug, &session, index, data)
            .await
            .unwrap();
    }
    assert!(
        matches!(
            upload_chunk(&state, host, &slug, &session, 3, b"extra").await,
            Err(AppError::BadRequest(_))
        ),
        "no index past the last chunk"
    );

    let done = upload_finalize(&state, host, &slug, &session)
        .await
        .unwrap();
    assert_eq!(done["duration"], 1);
    let key = file_key(&state, &session).await.expect("finished");
    assert_eq!(
        r2.object(&state, &key),
        Some(wav.clone()),
        "joined by index"
    );

    // A finished upload takes no more chunks.
    assert!(matches!(
        upload_chunk(&state, host, &slug, &session, 0, parts[0]).await,
        Err(AppError::BadRequest(_))
    ));
}

/// The upload carries no file size, so a short or broken file shows up as
/// audio ffprobe cannot read. It stays unfinished and cannot be booked.
#[tokio::test]
async fn a_file_that_is_not_audio_stays_unfinished() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();

    let session = upload_init(&state, host, &slug, "set.mp3", 1)
        .await
        .unwrap();
    upload_chunk(&state, host, &slug, &session, 0, b"not audio at all")
        .await
        .unwrap();
    assert!(matches!(
        upload_finalize(&state, host, &slug, &session).await,
        Err(AppError::BadRequest(_))
    ));
    assert!(file_key(&state, &session).await.is_none());
    assert!(matches!(
        book(&state, host, &slug, &free[0], "prerecorded", Some(&session)).await,
        Err(AppError::BadRequest(_))
    ));
}

/// R2 refuses writes: nothing is stored, the upload stays unfinished, no
/// episode is booked with it and a booked episode keeps its set. Once R2 is
/// back, the same upload can be finished.
#[tokio::test]
async fn an_r2_failure_leaves_the_upload_unfinished_and_the_episode_unchanged() {
    let (state, _temp, r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let first = upload_set(&state, host, &slug, "first.wav").await;
    let id = book(&state, host, &slug, &free[0], "prerecorded", Some(&first))
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let before = episode(&state, id).await.unwrap();
    let wav = wav_one_second();
    let session = upload_init(&state, host, &slug, "second.wav", 1)
        .await
        .unwrap();

    // The chunk is not stored, so it does not count.
    r2.refuse_writes(true);
    assert!(matches!(
        upload_chunk(&state, host, &slug, &session, 0, &wav).await,
        Err(AppError::Storage(_))
    ));
    r2.refuse_writes(false);
    assert!(matches!(
        upload_finalize(&state, host, &slug, &session).await,
        Err(AppError::BadRequest(_))
    ));

    // The chunk is stored, the joined set is not.
    upload_chunk(&state, host, &slug, &session, 0, &wav)
        .await
        .unwrap();
    r2.refuse_writes(true);
    assert!(matches!(
        upload_finalize(&state, host, &slug, &session).await,
        Err(AppError::Storage(_))
    ));
    assert!(file_key(&state, &session).await.is_none());

    let shows = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM shows")
            .fetch_one(&state.db)
            .await
            .unwrap()
    };
    let count = shows().await;
    assert!(matches!(
        book(&state, host, &slug, &free[1], "prerecorded", Some(&session)).await,
        Err(AppError::BadRequest(_))
    ));
    assert!(matches!(
        replace_file(&state, host, id, &session).await,
        Err(AppError::BadRequest(_))
    ));
    assert_eq!(shows().await, count, "nothing booked");
    let after = episode(&state, id).await.unwrap();
    assert_eq!(after.prerecorded_key, before.prerecorded_key);
    assert_eq!(after.prerecorded_filename.as_deref(), Some("first.wav"));
    assert_eq!(
        after.prerecorded_confirmed_at,
        before.prerecorded_confirmed_at
    );

    // R2 is back: the chunk is still there, so finalize works now.
    r2.refuse_writes(false);
    upload_finalize(&state, host, &slug, &session)
        .await
        .unwrap();
    replace_file(&state, host, id, &session).await.unwrap();
    assert_eq!(
        episode(&state, id)
            .await
            .unwrap()
            .prerecorded_filename
            .as_deref(),
        Some("second.wav")
    );
}

/// Uploads expire after a day: an expired one takes no chunk and cannot be
/// booked. The next upload start removes expired uploads with their chunks
/// and files.
#[tokio::test]
async fn expired_uploads_are_removed_with_their_files() {
    let (state, _temp, r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let finished = upload_set(&state, host, &slug, "old.wav").await;
    let partial = upload_init(&state, host, &slug, "part.wav", 2)
        .await
        .unwrap();
    upload_chunk(&state, host, &slug, &partial, 0, b"half")
        .await
        .unwrap();
    let stored = |id: &str| {
        r2.objects
            .lock()
            .unwrap()
            .keys()
            .filter(|key| key.contains(id))
            .count()
    };
    assert_eq!((stored(&finished), stored(&partial)), (1, 1));

    sqlx::query("UPDATE series_uploads SET expires_at = datetime('now', '-1 minute')")
        .execute(&state.db)
        .await
        .unwrap();
    assert!(matches!(
        upload_chunk(&state, host, &slug, &partial, 1, b"rest").await,
        Err(AppError::BadRequest(_))
    ));
    assert!(matches!(
        upload_finalize(&state, host, &slug, &partial).await,
        Err(AppError::BadRequest(_))
    ));
    assert!(matches!(
        book(
            &state,
            host,
            &slug,
            &free[0],
            "prerecorded",
            Some(&finished)
        )
        .await,
        Err(AppError::BadRequest(_))
    ));

    upload_init(&state, host, &slug, "new.wav", 1)
        .await
        .unwrap();
    let rows: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM series_uploads WHERE session_id IN (?, ?)) \
         + (SELECT COUNT(*) FROM series_upload_chunks WHERE session_id = ?)",
    )
    .bind(&finished)
    .bind(&partial)
    .bind(&partial)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(rows, 0, "rows and chunk rows are gone");
    assert_eq!(
        (stored(&finished), stored(&partial)),
        (0, 0),
        "files are gone"
    );
}

#[tokio::test]
async fn delete_episode_works_in_every_phase_but_not_on_air() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (series_id, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let id = book(&state, host, &slug, &free[0], "live", None)
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    // Before the start: the slot is free again.
    cancel(&state, host, id).await.unwrap();
    assert!(episode(&state, id).await.is_none());
    assert_eq!(slots(&state, host, &slug).await.unwrap(), free);

    // After the end, with a recording: the recording rows go with it. No
    // on-air mark, so a finalize elsewhere in the test run can't block it.
    let past = insert_episode(&state, series_id, host, "2020-01-05").await;
    sqlx::query("INSERT INTO recording_versions (show_id, version) VALUES (?, 'v1')")
        .bind(past)
        .execute(&state.db)
        .await
        .unwrap();
    cancel(&state, host, past).await.unwrap();
    assert!(episode(&state, past).await.is_none());
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recording_versions WHERE show_id = ?")
        .bind(past)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(rows, 0);

    // On air: refused.
    let live = insert_episode(&state, series_id, host, "2020-01-12").await;
    state
        .recording_manager
        .lock()
        .await
        .start(live)
        .await
        .unwrap();
    assert!(matches!(
        cancel(&state, host, live).await,
        Err(AppError::Conflict(_))
    ));
    assert!(episode(&state, live).await.is_some());
}

#[tokio::test]
async fn an_aired_episode_is_not_deleted_while_a_recording_is_saved() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (series_id, _) = series(&state, host).await;
    let aired = insert_episode(&state, series_id, host, "2020-01-05").await;
    sqlx::query("UPDATE shows SET live_ended_at = '2020-01-05T12:40:00+00:00' WHERE id = ?")
        .bind(aired)
        .execute(&state.db)
        .await
        .unwrap();

    let _saving = crate::metrics::busy(crate::metrics::Work::Finalize);
    assert!(matches!(
        cancel(&state, host, aired).await,
        Err(AppError::Conflict(_))
    ));
    assert!(episode(&state, aired).await.is_some());
}

#[tokio::test]
async fn an_ended_episode_is_finished() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (series_id, slug) = series(&state, host).await;
    insert_episode(&state, series_id, host, "2020-01-05").await;

    let detail = handlers::series::api_get_series(
        State(state.clone()),
        Path(slug.clone()),
        headers(&state, host).await,
    )
    .await
    .unwrap();
    let (_, detail) = json_of(detail).await;
    assert_eq!(detail["episodes"][0]["status"], "finished");
    assert_eq!(detail["episodes"][0]["status_label"], "Finished");
}

/// End Episode before the scheduled end ends the episode: it is Finished at
/// once.
#[tokio::test]
async fn an_episode_ended_early_is_finished() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_series_id, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let id = book(&state, host, &slug, &free[0], "live", None)
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let ended_at = chrono::Utc::now().to_rfc3339();
    sqlx::query("UPDATE shows SET live_ended_at = ? WHERE id = ?")
        .bind(&ended_at)
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();

    let view = detail(&state, host, id).await;
    assert_eq!(view["episode_status"], "finished");
    assert_eq!(view["live_ended_at"], ended_at.as_str());
}

#[tokio::test]
async fn other_hosts_get_403_and_admins_book_every_show() {
    let (state, _temp, _r2) = booking_state().await;
    let alice = add_user(&state, "alice", "host").await;
    let bob = add_user(&state, "bob", "host").await;
    let admin = add_user(&state, "admin", "admin").await;
    let (_series_id, slug) = series(&state, alice).await;
    let free = slots(&state, alice, &slug).await.unwrap();
    let booked = book(&state, alice, &slug, &free[0], "live", None)
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let upload = upload_set(&state, alice, &slug, "set.wav").await;

    let forbidden = |result: Result<()>| matches!(result, Err(AppError::Forbidden(_)));
    assert!(forbidden(slots(&state, bob, &slug).await.map(|_| ())));
    assert!(forbidden(
        book(&state, bob, &slug, &free[1], "live", None)
            .await
            .map(|_| ())
    ));
    assert!(forbidden(
        upload_init(&state, bob, &slug, "set.wav", 1)
            .await
            .map(|_| ())
    ));
    assert!(forbidden(cancel(&state, bob, booked).await));
    assert!(forbidden(replace_file(&state, bob, booked, &upload).await));
    assert!(episode(&state, booked).await.is_some());

    // An admin plans every Show (Timetable) without hosting it: Alice hosts,
    // the admin is the creator.
    assert_eq!(
        slots(&state, admin, &slug).await.unwrap().len(),
        free.len() - 1
    );
    let by_admin = book(&state, admin, &slug, &free[1], "live", None)
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let row = episode(&state, by_admin).await.unwrap();
    assert_eq!(
        (row.host_user_id, row.created_by),
        (Some(alice), Some(admin))
    );
    cancel(&state, admin, by_admin).await.unwrap();
}

async fn detail(state: &Arc<AppState>, user: i64, id: i64) -> Value {
    let response =
        handlers::api::api_show_detail(State(state.clone()), Path(id), headers(state, user).await)
            .await
            .unwrap();
    json_of(response).await.1
}

/// The episode screens read their Show, status and set length from the show
/// detail.
#[tokio::test]
async fn show_detail_carries_the_episode_view() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (series_id, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let upload = upload_set(&state, host, &slug, "set.wav").await;
    let id = book(&state, host, &slug, &free[0], "prerecorded", Some(&upload))
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    let view = detail(&state, host, id).await;
    assert_eq!(view["series_slug"], "brunchtime");
    assert_eq!(view["series_name"], "Brunchtime");
    assert_eq!(view["episode_status"], "upcoming");
    assert_eq!(view["on_air"], false);
    assert_eq!(view["prerecorded_duration_secs"], 1);

    let ended = insert_episode(&state, series_id, host, "2020-01-05").await;
    assert_eq!(
        detail(&state, host, ended).await["episode_status"],
        "finished"
    );

    // Recording now: the ended episode counts as on air again.
    state
        .recording_manager
        .lock()
        .await
        .start(ended)
        .await
        .unwrap();
    let on_air = detail(&state, host, ended).await;
    assert_eq!(on_air["on_air"], true);

    // A date without a Show has no series fields.
    let loose = sqlx::query("INSERT INTO shows (title, date) VALUES ('Loose', '2099-01-04')")
        .execute(&state.db)
        .await
        .unwrap()
        .last_insert_rowid();
    let loose = detail(&state, host, loose).await;
    assert_eq!(loose["series_slug"], Value::Null);
    assert_eq!(loose["episode_status"], "upcoming");
}

async fn update(state: &Arc<AppState>, user: i64, id: i64, body: Value) -> Result<()> {
    handlers::api::api_update_show(
        State(state.clone()),
        Path(id),
        headers(state, user).await,
        axum::Json(serde_json::from_value(body).unwrap()),
    )
    .await
    .map(|_| ())
}

/// Live to Pre-recorded switches at once; the first file confirms the set.
/// Back to Live keeps the file.
#[tokio::test]
async fn a_live_episode_switches_to_prerecorded_and_gets_its_file_later() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let id = book(&state, host, &slug, &free[0], "live", None)
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    update(&state, host, id, json!({ "stream_mode": "prerecorded" }))
        .await
        .unwrap();
    let switched = episode(&state, id).await.unwrap();
    assert_eq!(switched.stream_mode.as_deref(), Some("prerecorded"));
    assert_eq!(switched.prerecorded_key, None);
    assert_eq!(switched.prerecorded_confirmed_at, None);

    let set = upload_set(&state, host, &slug, "set.wav").await;
    replace_file(&state, host, id, &set).await.unwrap();
    let uploaded = episode(&state, id).await.unwrap();
    assert_eq!(uploaded.prerecorded_filename.as_deref(), Some("set.wav"));
    assert!(uploaded.prerecorded_confirmed_at.is_some());

    // Live keeps the file but does not play it; back to Pre-recorded plays it again.
    update(&state, host, id, json!({ "stream_mode": "live" }))
        .await
        .unwrap();
    let back = episode(&state, id).await.unwrap();
    assert_eq!(back.stream_mode.as_deref(), Some("live"));
    assert_eq!(back.prerecorded_filename.as_deref(), Some("set.wav"));
    assert_eq!(back.prerecorded_confirmed_at, None);
    update(&state, host, id, json!({ "stream_mode": "prerecorded" }))
        .await
        .unwrap();
    assert!(episode(&state, id)
        .await
        .unwrap()
        .prerecorded_confirmed_at
        .is_some());
}

/// A host moves an episode only before it starts; the title can still change.
#[tokio::test]
async fn a_host_moves_an_episode_only_before_it_starts() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let admin = add_user(&state, "admin", "admin").await;
    let (series_id, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let id = book(&state, host, &slug, &free[0], "live", None)
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let date = free[1]["date"].as_str().unwrap();
    update(
        &state,
        host,
        id,
        json!({ "date": date, "description": "Guest mix" }),
    )
    .await
    .unwrap();

    let started = insert_episode(&state, series_id, host, "2020-01-05").await;
    assert!(matches!(
        update(&state, host, started, json!({ "date": "2099-01-04" })).await,
        Err(AppError::BadRequest(_))
    ));
    assert!(matches!(
        update(
            &state,
            host,
            started,
            json!({ "stream_mode": "prerecorded" })
        )
        .await,
        Err(AppError::BadRequest(_))
    ));
    update(&state, host, started, json!({ "title": "Renamed" }))
        .await
        .unwrap();
    update(&state, admin, started, json!({ "date": "2099-01-11" }))
        .await
        .unwrap();
}

async fn post_times(
    state: &Arc<AppState>,
    id: i64,
) -> Vec<(String, String, Option<String>, Option<String>)> {
    sqlx::query_as(
        "SELECT slot, state, scheduled_at, requested_at FROM announcements \
         WHERE show_id = ? ORDER BY slot",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .unwrap()
}

/// A new date or start unsets the booked pre- and post-announcement times;
/// the posts stay. A sent post, the on-air story and a new end keep theirs.
#[tokio::test]
async fn a_moved_episode_loses_its_booked_post_times_and_keeps_the_posts() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (_, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let id = book(&state, host, &slug, &free[0], "live", None)
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    for (slot, row_state, at) in [
        ("onair", "armed", "2099-01-04T11:00:00Z"),
        ("post", "sent", "2099-01-09T11:00:00Z"),
        ("pre", "scheduled", "2099-01-01T17:00:00Z"),
    ] {
        sqlx::query(
            "INSERT INTO announcements (show_id, slot, state, scheduled_at, anchor_offset_minutes) \
             VALUES (?, ?, ?, ?, -60)",
        )
        .bind(id)
        .bind(slot)
        .bind(row_state)
        .bind(at)
        .execute(&state.db)
        .await
        .unwrap();
    }
    let before = post_times(&state, id).await;

    // The same date and a new end leave the times as they are.
    update(&state, host, id, json!({ "date": free[0]["date"] }))
        .await
        .unwrap();
    update(&state, host, id, json!({ "end_time": free[0]["end_time"] }))
        .await
        .unwrap();
    assert_eq!(post_times(&state, id).await, before);

    update(&state, host, id, json!({ "date": free[1]["date"] }))
        .await
        .unwrap();
    let at = |s: &str| Some(s.to_string());
    assert_eq!(
        post_times(&state, id).await,
        vec![
            (
                "onair".into(),
                "armed".into(),
                at("2099-01-04T11:00:00Z"),
                None
            ),
            (
                "post".into(),
                "sent".into(),
                at("2099-01-09T11:00:00Z"),
                None
            ),
            (
                "pre".into(),
                "waiting_soundcloud".into(),
                None,
                at("2099-01-01T17:00:00Z")
            ),
        ]
    );
}

// ── Proposals ───────────────────────────────────────────────────────────────

async fn proposals(state: &Arc<AppState>, user: i64, slug: &str) -> Result<Vec<Value>> {
    let response = booking::api_series_proposals(
        State(state.clone()),
        Path(slug.to_string()),
        headers(state, user).await,
    )
    .await?;
    Ok(json_of(response).await.1["proposals"]
        .as_array()
        .unwrap()
        .clone())
}

/// A taken rhythm date moves to the nearest free start that day. On a tie
/// (3 h earlier or 3 h later) the later start wins.
#[tokio::test]
async fn proposals_move_a_taken_rhythm_date() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let bob = add_user(&state, "bob", "host").await;
    let (_, slug) = series(&state, host).await;
    let free = slots(&state, host, &slug).await.unwrap();
    let first = free[0]["date"].as_str().unwrap();
    sqlx::query(
        "INSERT INTO shows (title, date, start_time, end_time) VALUES ('Other', ?, '11:00', '15:00')",
    )
    .bind(first)
    .execute(&state.db)
    .await
    .unwrap();

    let list = proposals(&state, host, &slug).await.unwrap();
    assert_eq!(
        list[0],
        json!({"date": first, "start_time": "15:00", "end_time": "17:00",
               "tag": "12:00 taken", "picked": true})
    );
    assert_eq!(list.len(), 3, "no history yet: rhythm dates only");
    for (proposal, slot) in list[1..].iter().zip(&free[1..]) {
        assert_eq!(proposal["date"], slot["date"]);
        assert_eq!(proposal["start_time"], "12:00");
        assert_eq!(
            (&proposal["tag"], &proposal["picked"]),
            (&json!("Rhythm"), &json!(false))
        );
    }
    assert!(matches!(
        proposals(&state, bob, &slug).await,
        Err(AppError::Forbidden(_))
    ));
}

/// Three past episodes at one weekday and hour: that time is "Your usual"
/// and picked. A fresh install without history and rhythm proposes nothing.
#[tokio::test]
async fn proposals_without_a_rhythm_follow_the_history() {
    let (state, _temp, _r2) = booking_state().await;
    let host = add_user(&state, "host", "host").await;
    let (series_id, slug) = crate::series::insert_series(&state.db, host, "Bare", None, None)
        .await
        .unwrap();
    assert!(proposals(&state, host, &slug).await.unwrap().is_empty());

    for weeks in [1, 2, 3] {
        sqlx::query(
            "INSERT INTO shows (title, date, start_time, end_time, template_id) \
             VALUES ('Bare', ?, '20:00', '22:00', ?)",
        )
        .bind(berlin_day(3 - 7 * weeks))
        .bind(series_id)
        .execute(&state.db)
        .await
        .unwrap();
    }
    let list = proposals(&state, host, &slug).await.unwrap();
    let dates: Vec<String> = [3, 10, 17].map(berlin_day).to_vec();
    assert_eq!(
        list.iter()
            .map(|p| p["date"].as_str().unwrap().to_string())
            .collect::<Vec<_>>(),
        dates
    );
    for (i, proposal) in list.iter().enumerate() {
        assert_eq!(
            (&proposal["start_time"], &proposal["end_time"]),
            (&json!("20:00"), &json!("22:00"))
        );
        assert_eq!(proposal["tag"], "Your usual");
        assert_eq!(proposal["picked"], i == 0);
    }
}

/// 2026-12-14 (a Monday) plus `days`, at `time`, in Berlin wall-clock time.
fn at(days: i64, time: &str) -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 12, 14)
        .unwrap()
        .and_time(crate::series::parse_hhmm(time).unwrap())
        + chrono::Duration::days(days)
}

fn input(now: chrono::NaiveDateTime) -> booking::ProposalInput {
    booking::ProposalInput {
        now: crate::series::berlin_to_utc(now).unwrap(),
        rhythm: Vec::new(),
        own: Vec::new(),
        global: Vec::new(),
        taken: Vec::new(),
    }
}

fn row(p: &booking::Proposal) -> (&str, &str, &str, &str, bool) {
    (
        p.date.as_str(),
        p.start_time.as_str(),
        p.end_time.as_str(),
        p.tag.as_str(),
        p.picked,
    )
}

/// Rhythm dates first: a taken one moves (tie: later), a day with no free
/// start is left out, one history slot goes on another date. The earliest
/// rhythm date is picked, also when the history slot comes before it.
#[test]
fn proposals_with_a_rhythm_add_one_history_slot() {
    let mut data = input(at(0, "10:00"));
    data.rhythm = [6, 13, 20]
        .iter()
        .map(|&d| (at(d, "12:00"), at(d, "14:00")))
        .collect();
    data.taken = vec![
        (at(6, "11:00"), at(6, "15:00")),
        (at(13, "00:00"), at(14, "00:00")),
    ];
    // Wednesdays 18:00 are busy across Moafunk.
    data.global = vec![at(-5, "18:00"), at(-12, "18:00"), at(-19, "18:00")];

    let list = booking::proposals(&data);
    let rows: Vec<_> = list.iter().map(row).collect();
    assert_eq!(
        rows,
        vec![
            ("2026-12-16", "18:00", "20:00", "Often on air", false),
            ("2026-12-20", "15:00", "17:00", "12:00 taken", true),
            ("2027-01-03", "12:00", "14:00", "Rhythm", false),
        ]
    );
}

/// "Your usual" is picked even when a busy Moafunk slot scores higher.
#[test]
fn your_usual_is_picked_over_a_higher_score() {
    let mut data = input(at(0, "10:00"));
    // Own: Sundays 19:00, newest first.
    data.own = [-1, -8, -15]
        .iter()
        .map(|&d| (at(d, "19:00"), at(d, "21:00")))
        .collect();
    data.global = data.own.iter().map(|w| w.0).collect();
    // Tuesdays 20:00 hold most of Moafunk's history.
    data.global
        .extend((1..=27).map(|i| at(1 - 7 * (i % 4 + 1), "20:00")));

    let list = booking::proposals(&data);
    assert_eq!(list.len(), 3);
    let usual = list
        .iter()
        .find(|p| p.tag == "Your usual")
        .expect("own slot");
    assert_eq!(
        (usual.date.as_str(), usual.start_time.as_str()),
        ("2026-12-20", "19:00")
    );
    assert!(usual.picked);
    assert_eq!(list.iter().filter(|p| p.picked).count(), 1);
    assert_eq!(
        list[0].date, "2026-12-15",
        "Tuesday 20:00 comes first by date"
    );
}

/// Three history slots on three different dates, each free and ahead of now.
#[test]
fn history_slots_spread_over_free_days_ahead() {
    // Friday 21:30: today's 20:00 has started already.
    let mut data = input(at(4, "21:30"));
    for weeks in 1..=5 {
        data.global.push(at(4 - 7 * weeks, "20:00"));
    }
    for weeks in 1..=4 {
        data.global.push(at(4 - 7 * weeks, "21:00"));
    }
    // The next Friday 20:00 is booked.
    data.taken = vec![(at(11, "19:00"), at(11, "21:00"))];

    let list = booking::proposals(&data);
    let rows: Vec<_> = list.iter().map(row).collect();
    assert_eq!(
        rows,
        vec![
            ("2026-12-25", "21:00", "23:00", "Often on air", true),
            ("2027-01-01", "20:00", "22:00", "Often on air", false),
            ("2027-01-08", "20:00", "22:00", "Often on air", false),
        ]
    );
}

#[test]
fn no_history_and_no_rhythm_propose_nothing() {
    assert!(booking::proposals(&input(at(0, "10:00"))).is_empty());
}

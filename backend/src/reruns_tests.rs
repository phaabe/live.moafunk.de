//! Reruns against real handlers and SQLite: planning after the premiere ran,
//! a moved episode, a premiere over a rerun, and what hosts may change.

use super::*;
use crate::broadcast_tests::{add_user, headers, state_with};
use axum::{
    body::to_bytes,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{Datelike, Duration, NaiveDate, TimeZone, Utc};
use chrono_tz::Europe::Berlin;
use handlers::reruns as api;
use serde_json::{json, Value};

async fn json_of(response: impl IntoResponse) -> Value {
    let response = response.into_response();
    assert_eq!(response.status(), StatusCode::OK);
    serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap()).unwrap()
}

/// A Sunday at least two weeks ahead, so every rerun is in the future.
fn sunday() -> NaiveDate {
    let mut day = Utc::now().with_timezone(&Berlin).date_naive() + Duration::days(14);
    while day.weekday() != chrono::Weekday::Sun {
        day = day.succ_opt().unwrap();
    }
    day
}

fn ymd(day: NaiveDate) -> String {
    day.format("%Y-%m-%d").to_string()
}

/// A show of `host` on `day` from `start` to `end` (Berlin).
async fn show(state: &Arc<AppState>, host: i64, day: NaiveDate, start: &str, end: &str) -> i64 {
    sqlx::query(
        "INSERT INTO shows (title, date, start_time, end_time, host_user_id, created_by, show_type) \
         VALUES ('Brunchtime #31', ?, ?, ?, ?, ?, 'external')",
    )
    .bind(ymd(day))
    .bind(start)
    .bind(end)
    .bind(host)
    .bind(host)
    .execute(&state.db)
    .await
    .unwrap()
    .last_insert_rowid()
}

/// The episode was on air; the tick after its end plans its reruns.
async fn premiere_ran(state: &Arc<AppState>, id: i64) {
    let (start, end) = reruns::episode_interval(&state.db, id)
        .await
        .unwrap()
        .unwrap();
    sqlx::query("UPDATE shows SET on_air_at = ? WHERE id = ?")
        .bind(start.to_rfc3339())
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    reruns::tick(state, end + Duration::minutes(1)).await;
}

/// (number, Berlin date, start, status) of each rerun.
async fn reruns_of(state: &Arc<AppState>, id: i64) -> Vec<(i64, String, String, String)> {
    reruns::airings_of(&state.db, id)
        .await
        .unwrap()
        .into_iter()
        .map(|a| {
            let at = a.start().unwrap().with_timezone(&Berlin);
            (
                a.number,
                at.format("%Y-%m-%d").to_string(),
                at.format("%H:%M").to_string(),
                a.status,
            )
        })
        .collect()
}

#[tokio::test]
async fn reruns_are_planned_by_the_rule_once_the_premiere_ran() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let day = sunday();
    let id = show(&state, host, day, "12:00", "14:00").await;
    reruns::after_booking(&state.db, id).await;
    assert!(reruns_of(&state, id).await.is_empty(), "none at booking");
    let (_, end) = reruns::episode_interval(&state.db, id)
        .await
        .unwrap()
        .unwrap();
    reruns::tick(&state, end + Duration::minutes(1)).await;
    assert!(
        reruns_of(&state, id).await.is_empty(),
        "none when it never was on air"
    );
    sqlx::query("UPDATE shows SET on_air_at = ? WHERE id = ?")
        .bind(reruns::ts(end - Duration::minutes(5)))
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    reruns::tick(&state, end - Duration::minutes(1)).await;
    assert!(
        reruns_of(&state, id).await.is_empty(),
        "none before its end"
    );
    reruns::tick(&state, end + Duration::hours(25)).await;
    assert!(
        reruns_of(&state, id).await.is_empty(),
        "none a day after its end"
    );
    reruns::tick(&state, end + Duration::minutes(1)).await;
    // Ends So 14:00, + 12 h = Mo 02:00: past the night time, so Mo 13:00 (day).
    // Then the night kind from We 13:00: Th 00:00.
    assert_eq!(
        reruns_of(&state, id).await,
        vec![
            (
                1,
                ymd(day + Duration::days(1)),
                "13:00".into(),
                "planned".into()
            ),
            (
                2,
                ymd(day + Duration::days(4)),
                "00:00".into(),
                "planned".into()
            ),
        ]
    );
    let a = &reruns::airings_of(&state.db, id).await.unwrap()[0];
    assert_eq!(a.end().unwrap() - a.start().unwrap(), Duration::hours(2));
}

#[tokio::test]
async fn no_rerun_times_no_reruns() {
    let (state, _t) = state_with(json!({})).await;
    sqlx::query("DELETE FROM rerun_times")
        .execute(&state.db)
        .await
        .unwrap();
    let host = add_user(&state, "lena", "host").await;
    let id = show(&state, host, sunday(), "12:00", "14:00").await;
    premiere_ran(&state, id).await;
    assert!(reruns_of(&state, id).await.is_empty());
}

#[tokio::test]
async fn old_app_reruns_of_an_episode_never_on_air_go_at_start() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let id = show(&state, host, sunday(), "12:00", "14:00").await;
    reruns::plan_episode(&state.db, id, Utc::now())
        .await
        .unwrap();
    sqlx::query("UPDATE episode_airings SET set_by = ? WHERE number = 2")
        .bind(host)
        .execute(&state.db)
        .await
        .unwrap();
    reruns::migrate(&state.db).await.unwrap();
    let left: Vec<i64> = reruns_of(&state, id).await.iter().map(|r| r.0).collect();
    assert_eq!(left, vec![2], "the host's rerun stays");
}

#[tokio::test]
async fn a_premiere_on_a_rerun_moves_it() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let day = sunday();
    let id = show(&state, host, day, "12:00", "14:00").await;
    premiere_ran(&state, id).await;
    let other = show(&state, host, day + Duration::days(1), "13:00", "15:00").await;
    reruns::after_booking(&state.db, other).await;
    let mine = reruns_of(&state, id).await;
    assert_eq!(mine[0].1, ymd(day + Duration::days(1)));
    assert_eq!(mine[0].2, "15:00", "rerun 1 moves behind the premiere");
    assert_eq!(mine[1].2, "00:00", "rerun 2 stays");
}

#[tokio::test]
async fn a_moved_episode_drops_the_apps_reruns_and_keeps_a_hosts() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let day = sunday();
    let id = show(&state, host, day, "12:00", "14:00").await;
    premiere_ran(&state, id).await;
    // The host set rerun 2 to a time well after the new date.
    let late = Berlin
        .from_local_datetime(&(day + Duration::days(12)).and_hms_opt(13, 0, 0).unwrap())
        .unwrap()
        .with_timezone(&Utc);
    sqlx::query(
        "UPDATE episode_airings SET starts_at = ?, ends_at = ?, set_by = ? WHERE number = 2",
    )
    .bind(reruns::ts(late))
    .bind(reruns::ts(late + Duration::hours(2)))
    .bind(host)
    .execute(&state.db)
    .await
    .unwrap();
    sqlx::query("UPDATE shows SET date = ? WHERE id = ?")
        .bind(ymd(day + Duration::days(7)))
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    reruns::after_move(&state.db, id).await;
    let got = reruns_of(&state, id).await;
    assert_eq!(got.len(), 1, "the app's rerun goes");
    assert_eq!(
        (got[0].0, got[0].1.clone()),
        (2, ymd(day + Duration::days(12))),
        "the host's rerun stays"
    );
}

#[tokio::test]
async fn hosts_change_remove_and_add_reruns() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let day = sunday();
    let id = show(&state, host, day, "12:00", "14:00").await;
    premiere_ran(&state, id).await;
    let h = || headers(&state, host);
    let list = json_of(
        api::api_episode_reruns(State(state.clone()), Path(id), h().await)
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(list["can_edit"], true);
    assert_eq!(list["free"].as_array().unwrap().len(), 4);
    let first = list["reruns"][0]["id"].as_i64().unwrap();
    let second = list["reruns"][1]["id"].as_i64().unwrap();

    // Onto rerun 1's time: taken.
    let taken = api::api_change_rerun(
        State(state.clone()),
        Path((id, second)),
        h().await,
        axum::Json(
            serde_json::from_value(
                json!({ "date": ymd(day + Duration::days(1)), "start_time": "13:00" }),
            )
            .unwrap(),
        ),
    )
    .await;
    assert!(matches!(taken, Err(AppError::Conflict(_))));

    let moved = json_of(
        api::api_change_rerun(
            State(state.clone()),
            Path((id, second)),
            h().await,
            axum::Json(
                serde_json::from_value(
                    json!({ "date": ymd(day + Duration::days(5)), "start_time": "20:00" }),
                )
                .unwrap(),
            ),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(moved["reruns"][1]["start_time"], "20:00");
    assert_eq!(moved["reruns"][1]["set_by_host"], true);

    let removed = json_of(
        api::api_remove_rerun(State(state.clone()), Path((id, first)), h().await)
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(removed["reruns"][0]["state"], "removed");
    assert_eq!(removed["can_add"], true);

    let added = json_of(
        api::api_add_rerun(State(state.clone()), Path(id), h().await, None)
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(added["reruns"].as_array().unwrap().len(), 3);
    assert_eq!(added["reruns"][2]["number"], 3);
    assert_eq!(added["can_add"], false);
    let full = api::api_add_rerun(State(state.clone()), Path(id), h().await, None).await;
    assert!(matches!(full, Err(AppError::Conflict(_))));
}

#[tokio::test]
async fn a_rerun_set_on_the_timetable_plays_then_and_a_premiere_cuts_it() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let other = add_user(&state, "jonas", "host").await;
    let admin = add_user(&state, "admin", "admin").await;
    let day = sunday();
    let id = show(&state, host, day, "12:00", "14:00").await;
    premiere_ran(&state, id).await;
    let later = day + Duration::days(3);
    let premiere = show(&state, other, later, "21:00", "23:00").await;
    let h = || headers(&state, host);
    let list = json_of(
        api::api_episode_reruns(State(state.clone()), Path(id), h().await)
            .await
            .unwrap(),
    )
    .await;
    let second = list["reruns"][1]["id"].as_i64().unwrap();
    api::api_remove_rerun(State(state.clone()), Path((id, second)), h().await)
        .await
        .unwrap();

    let candidates = |user: i64| {
        let state = state.clone();
        async move {
            let query =
                serde_json::from_value(json!({ "date": ymd(later), "start_time": "20:00" }))
                    .unwrap();
            json_of(
                api::api_rerun_candidates(
                    State(state.clone()),
                    headers(&state, user).await,
                    Query(query),
                )
                .await
                .unwrap(),
            )
            .await["episodes"]
                .clone()
        }
    };
    // Everyone sees the episodes they host, newest first; admins too.
    let mine = candidates(host).await;
    assert_eq!(mine.as_array().unwrap().len(), 1);
    assert_eq!(mine[0]["show_id"], id);
    assert_eq!(mine[0]["after"], false);
    assert_eq!(mine[0]["can_add"], true);
    assert_eq!(mine[0]["minutes"], 120);
    assert_eq!(mine[0]["fit"], json!({ "end_time": "21:00", "cut": true }));
    assert_eq!(mine[0]["reruns"][0]["fit"]["cut"], true);
    let theirs = candidates(other).await;
    assert_eq!(theirs.as_array().unwrap().len(), 1);
    assert_eq!(theirs[0]["show_id"], premiere);
    assert_eq!(theirs[0]["after"], true);
    assert!(theirs[0]["fit"].is_null());
    assert!(candidates(admin).await.as_array().unwrap().is_empty());
    sqlx::query("INSERT INTO episode_hosts (show_id, user_id) VALUES (?, ?)")
        .bind(premiere)
        .bind(admin)
        .execute(&state.db)
        .await
        .unwrap();
    let all = candidates(admin).await;
    assert_eq!(all.as_array().unwrap().len(), 1);
    assert_eq!(all[0]["show_id"], premiere);

    let at = |cut: bool| {
        Some(axum::Json(
            serde_json::from_value(
                json!({ "date": ymd(later), "start_time": "20:00", "cut": cut }),
            )
            .unwrap(),
        ))
    };
    // The premiere at 21:00 would stop it: only with cut.
    let refused = api::api_add_rerun(State(state.clone()), Path(id), h().await, at(false)).await;
    assert!(matches!(refused, Err(AppError::Conflict(_))));
    let added = json_of(
        api::api_add_rerun(State(state.clone()), Path(id), h().await, at(true))
            .await
            .unwrap(),
    )
    .await;
    let new = &added["reruns"][2];
    assert_eq!(
        (&new["date"], &new["start_time"], &new["end_time"]),
        (&json!(ymd(later)), &json!("20:00"), &json!("21:00"))
    );
    assert_eq!(new["set_by_host"], true);
    assert_eq!(added["can_add"], false);
    // Its time is taken now.
    let again = candidates(host).await;
    assert!(again[0]["fit"].is_null());
    assert!(again[0]["reruns"][0]["fit"].is_null());
}

#[tokio::test]
async fn other_hosts_only_read_reruns() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let other = add_user(&state, "jonas", "host").await;
    let id = show(&state, host, sunday(), "12:00", "14:00").await;
    premiere_ran(&state, id).await;
    let list = json_of(
        api::api_episode_reruns(State(state.clone()), Path(id), headers(&state, other).await)
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(list["can_edit"], false);
    assert!(list["free"].as_array().unwrap().is_empty());
    let rid = list["reruns"][0]["id"].as_i64().unwrap();
    let refused = api::api_remove_rerun(
        State(state.clone()),
        Path((id, rid)),
        headers(&state, other).await,
    )
    .await;
    assert!(matches!(refused, Err(AppError::Forbidden(_))));
}

#[tokio::test]
async fn admins_set_reruns_only_of_episodes_they_host() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let admin = add_user(&state, "admin", "admin").await;
    let id = show(&state, host, sunday(), "12:00", "14:00").await;
    let h = || headers(&state, admin);
    let list = json_of(
        api::api_episode_reruns(State(state.clone()), Path(id), h().await)
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(list["can_edit"], false);
    let refused = api::api_add_rerun(State(state.clone()), Path(id), h().await, None).await;
    assert!(matches!(refused, Err(AppError::Forbidden(_))));
    // Assigned as a host, the admin can.
    sqlx::query("INSERT INTO episode_hosts (show_id, user_id) VALUES (?, ?)")
        .bind(id)
        .bind(admin)
        .execute(&state.db)
        .await
        .unwrap();
    let added = json_of(
        api::api_add_rerun(State(state.clone()), Path(id), h().await, None)
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(added["reruns"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn the_week_lists_reruns() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let other = add_user(&state, "jonas", "host").await;
    let day = sunday();
    let id = show(&state, host, day, "12:00", "14:00").await;
    premiere_ran(&state, id).await;
    let week = |user: i64| {
        let state = state.clone();
        async move {
            let query = serde_json::from_value(
                json!({ "from": ymd(day + Duration::days(1)), "to": ymd(day + Duration::days(7)) }),
            )
            .unwrap();
            json_of(
                api::api_week_reruns(
                    State(state.clone()),
                    headers(&state, user).await,
                    Query(query),
                )
                .await
                .unwrap(),
            )
            .await
        }
    };
    let mine = week(host).await;
    assert_eq!(mine["reruns"].as_array().unwrap().len(), 2);
    assert_eq!(mine["reruns"][0]["mine"], true);
    assert_eq!(mine["reruns"][0]["total"], 2);
    assert_eq!(mine["reruns"][0]["first"]["start_time"], "12:00");
    assert_eq!(week(other).await["reruns"][0]["mine"], false);
}

#[tokio::test]
async fn a_rerun_without_a_file_is_missed_after_15_minutes() {
    let (state, _t) = state_with(json!({})).await;
    let host = add_user(&state, "lena", "host").await;
    let id = show(&state, host, sunday(), "12:00", "14:00").await;
    premiere_ran(&state, id).await;
    let start = reruns::airings_of(&state.db, id).await.unwrap()[0]
        .start()
        .unwrap();
    reruns::tick(&state, start + Duration::minutes(5)).await;
    assert_eq!(
        reruns_of(&state, id).await[0].3,
        "planned",
        "it waits for the file"
    );
    reruns::tick(&state, start + Duration::minutes(16)).await;
    let a = &reruns::airings_of(&state.db, id).await.unwrap()[0];
    assert_eq!(
        (a.status.as_str(), a.reason.as_deref()),
        ("missed", Some("no_file"))
    );
}

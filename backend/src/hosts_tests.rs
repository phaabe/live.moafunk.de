//! Co-hosts of a Show and of one episode, against real handlers and SQLite.

use super::*;
use crate::broadcast_tests::{add_user, headers};
use crate::series_tests::{create, episode, form, get, json_of, list, state, BRUNCHTIME};
use axum::{extract::Path, Json};
use serde_json::{json, Value};

async fn user(state: &Arc<AppState>, id: i64) -> models::User {
    sqlx::query_as("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .unwrap()
}

/// May the user go live with this episode?
async fn may_broadcast(state: &Arc<AppState>, user_id: i64, show: i64) -> bool {
    auth::authorize_broadcast(&state.db, &user(state, user_id).await, Some(show), false)
        .await
        .is_ok()
}

async fn list_hosts(state: &Arc<AppState>, by: i64, admins: bool) -> Value {
    let response = handlers::hosts::api_list_hosts(
        State(state.clone()),
        headers(state, by).await,
        axum::extract::Query(handlers::hosts::HostsQuery { admins }),
    )
    .await
    .unwrap();
    json_of(response).await.1
}

fn body(user_id: i64) -> Json<handlers::hosts::AddHostRequest> {
    Json(serde_json::from_value(json!({ "user_id": user_id })).unwrap())
}

async fn add_series_host(state: &Arc<AppState>, by: i64, user_id: i64) -> Result<Value> {
    let response = handlers::hosts::api_add_series_host(
        State(state.clone()),
        Path("brunchtime".to_string()),
        headers(state, by).await,
        body(user_id),
    )
    .await?;
    Ok(json_of(response).await.1)
}

async fn remove_series_host(state: &Arc<AppState>, by: i64, user_id: i64) -> Result<Value> {
    let response = handlers::hosts::api_remove_series_host(
        State(state.clone()),
        Path(("brunchtime".to_string(), user_id)),
        headers(state, by).await,
    )
    .await?;
    Ok(json_of(response).await.1)
}

async fn add_episode_host(
    state: &Arc<AppState>,
    by: i64,
    show: i64,
    user_id: i64,
) -> Result<Value> {
    let response = handlers::hosts::api_add_episode_host(
        State(state.clone()),
        Path(show),
        headers(state, by).await,
        body(user_id),
    )
    .await?;
    Ok(json_of(response).await.1)
}

async fn remove_episode_host(
    state: &Arc<AppState>,
    by: i64,
    show: i64,
    user_id: i64,
) -> Result<Value> {
    let response = handlers::hosts::api_remove_episode_host(
        State(state.clone()),
        Path((show, user_id)),
        headers(state, by).await,
    )
    .await?;
    Ok(json_of(response).await.1)
}

async fn show_detail(state: &Arc<AppState>, by: i64, show: i64) -> Value {
    let response =
        handlers::api::api_show_detail(State(state.clone()), Path(show), headers(state, by).await)
            .await
            .unwrap();
    json_of(response).await.1
}

/// (username, role) of each host, in order.
fn names(hosts: &Value) -> Vec<(String, String)> {
    hosts
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                h["username"].as_str().unwrap().to_string(),
                h["role"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(u, r)| (u.to_string(), r.to_string()))
        .collect()
}

async fn count(state: &Arc<AppState>, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&state.db).await.unwrap()
}

/// A Show co-host runs the Show and its episodes like the owner, but only the
/// owner changes who hosts it. A co-host may leave.
#[tokio::test]
async fn show_cohost_has_the_owners_rights_except_the_host_list() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let mira = add_user(&state, "mira", "host").await;
    let series = create(&state, lena, BRUNCHTIME).await.unwrap()["id"]
        .as_i64()
        .unwrap();
    let ep = episode(&state, series, "2099-01-04", "live").await;

    assert!(!may_broadcast(&state, jonas, ep).await);
    assert!(matches!(
        add_series_host(&state, jonas, jonas).await,
        Err(AppError::Forbidden(_))
    ));

    let hosts = add_series_host(&state, lena, jonas).await.unwrap();
    assert_eq!(
        hosts,
        json!([
            {"user_id": lena, "username": "lena", "role": "owner"},
            {"user_id": jonas, "username": "jonas", "role": "cohost"},
        ])
    );

    // Jonas runs the Show now: list, edit, book, cancel, go live.
    assert!(may_broadcast(&state, jonas, ep).await);
    assert_eq!(list(&state, jonas).await["series"][0]["slug"], "brunchtime");
    let shown = get(&state, jonas, "brunchtime").await.unwrap();
    assert_eq!(shown["can_edit"], true);
    assert_eq!(
        names(&shown["hosts"]),
        pairs(&[("lena", "owner"), ("jonas", "cohost")])
    );
    handlers::series::api_update_series(
        State(state.clone()),
        Path("brunchtime".to_string()),
        headers(&state, jonas).await,
        form(&[("name", "Brunch Club"), ("repeat_rule", "none")]).await,
    )
    .await
    .unwrap();
    let jonas_headers = headers(&state, jonas).await;
    assert!(
        handlers::api::require_show_manager(&state, &jonas_headers, ep)
            .await
            .is_ok()
    );

    // Only the owner changes who hosts the Show.
    assert!(matches!(
        add_series_host(&state, jonas, mira).await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        remove_series_host(&state, mira, jonas).await,
        Err(AppError::Forbidden(_))
    ));
    assert!(!may_broadcast(&state, mira, ep).await);

    // Jonas leaves: he is a viewer again.
    let hosts = remove_series_host(&state, jonas, jonas).await.unwrap();
    assert_eq!(names(&hosts), pairs(&[("lena", "owner")]));
    assert!(!may_broadcast(&state, jonas, ep).await);
    assert_eq!(
        get(&state, jonas, "brunchtime").await.unwrap()["can_edit"],
        false
    );
    assert_eq!(list(&state, jonas).await["series"], json!([]));
}

/// An episode co-host runs that one episode, but cannot cancel it or change
/// who hosts it, and the Show stays read-only. They may leave.
#[tokio::test]
async fn episode_cohost_runs_one_episode_but_does_not_manage_it() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let mira = add_user(&state, "mira", "host").await;
    let kai = add_user(&state, "kai", "host").await;
    let series = create(&state, lena, BRUNCHTIME).await.unwrap()["id"]
        .as_i64()
        .unwrap();
    let ep = episode(&state, series, "2099-01-04", "live").await;
    let other_ep = episode(&state, series, "2099-01-11", "live").await;
    add_series_host(&state, lena, jonas).await.unwrap();

    // A Show co-host may add an episode co-host.
    let hosts = add_episode_host(&state, jonas, ep, mira).await.unwrap();
    assert_eq!(
        names(&hosts),
        pairs(&[("lena", "owner"), ("jonas", "cohost"), ("mira", "episode")])
    );

    assert!(may_broadcast(&state, mira, ep).await);
    assert!(!may_broadcast(&state, mira, other_ep).await);
    let mira_headers = headers(&state, mira).await;
    assert!(
        handlers::api::require_show_editor(&state, &mira_headers, ep)
            .await
            .is_ok()
    );
    assert!(matches!(
        handlers::booking::api_cancel_booking(State(state.clone()), Path(ep), mira_headers).await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        add_episode_host(&state, mira, ep, kai).await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        remove_episode_host(&state, kai, ep, mira).await,
        Err(AppError::Forbidden(_))
    ));
    assert_eq!(
        get(&state, mira, "brunchtime").await.unwrap()["can_edit"],
        false
    );
    // Mira may move her episode, so she sees the free slots; Kai does not.
    for (user, allowed) in [(mira, true), (kai, false)] {
        let result = handlers::booking::api_series_slots(
            State(state.clone()),
            Path("brunchtime".to_string()),
            headers(&state, user).await,
        )
        .await;
        assert_eq!(result.is_ok(), allowed);
    }

    // The episode detail tells each viewer what they may do.
    let detail = show_detail(&state, mira, ep).await;
    assert_eq!(
        (detail["can_edit"].clone(), detail["can_manage"].clone()),
        (json!(true), json!(false))
    );
    assert_eq!(names(&detail["hosts"]), names(&hosts));
    let detail = show_detail(&state, jonas, ep).await;
    assert_eq!(
        (detail["can_edit"].clone(), detail["can_manage"].clone()),
        (json!(true), json!(true))
    );
    let detail = show_detail(&state, kai, ep).await;
    assert_eq!(
        (detail["can_edit"].clone(), detail["can_manage"].clone()),
        (json!(false), json!(false))
    );

    // Mira leaves the episode.
    let hosts = remove_episode_host(&state, mira, ep, mira).await.unwrap();
    assert_eq!(
        names(&hosts),
        pairs(&[("lena", "owner"), ("jonas", "cohost")])
    );
    assert!(!may_broadcast(&state, mira, ep).await);
}

/// Add host takes active host accounts only, and nobody hosts twice.
#[tokio::test]
async fn only_host_and_admin_accounts_are_added_and_only_once() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let guest = add_user(&state, "guest", "guest").await;
    let admin = add_user(&state, "admin", "admin").await;
    let root = add_user(&state, "root", "superadmin").await;
    let old = add_user(&state, "old", "host").await;
    sqlx::query("UPDATE users SET expires_at = '2020-01-01T00:00:00' WHERE id = ?")
        .bind(old)
        .execute(&state.db)
        .await
        .unwrap();
    let series = create(&state, lena, BRUNCHTIME).await.unwrap()["id"]
        .as_i64()
        .unwrap();
    let ep = episode(&state, series, "2099-01-04", "live").await;

    assert_eq!(
        list_hosts(&state, lena, false).await,
        json!([
            {"id": jonas, "username": "jonas"},
            {"id": lena, "username": "lena"}
        ])
    );
    // Add host and the Dashboard's Hosts card ask for the admins too; guests,
    // superadmins and expired accounts stay out.
    assert_eq!(
        list_hosts(&state, lena, true).await,
        json!([
            {"id": admin, "username": "admin"},
            {"id": jonas, "username": "jonas"},
            {"id": lena, "username": "lena"}
        ])
    );

    for id in [guest, root, old] {
        assert!(matches!(
            add_series_host(&state, lena, id).await,
            Err(AppError::BadRequest(_))
        ));
        assert!(matches!(
            add_episode_host(&state, lena, ep, id).await,
            Err(AppError::BadRequest(_))
        ));
    }

    // An admin added as an episode co-host gets that episode's host view.
    assert_eq!(show_detail(&state, admin, ep).await["can_edit"], false);
    add_episode_host(&state, lena, ep, admin).await.unwrap();
    assert_eq!(show_detail(&state, admin, ep).await["can_edit"], true);
    add_series_host(&state, lena, admin).await.unwrap();

    assert!(matches!(
        add_series_host(&state, lena, lena).await,
        Err(AppError::Conflict(_))
    ));
    add_series_host(&state, lena, jonas).await.unwrap();
    assert!(matches!(
        add_series_host(&state, lena, jonas).await,
        Err(AppError::Conflict(_))
    ));
    // A Show co-host already hosts every episode.
    assert!(matches!(
        add_episode_host(&state, lena, ep, jonas).await,
        Err(AppError::Conflict(_))
    ));
    // The owner is not a co-host and cannot leave.
    assert!(matches!(
        remove_series_host(&state, lena, lena).await,
        Err(AppError::NotFound(_))
    ));
}

/// Booking an episode gives no rights of its own: a removed co-host loses the
/// episodes they booked.
#[tokio::test]
async fn a_removed_cohost_loses_the_episodes_they_booked() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let series = create(&state, lena, BRUNCHTIME).await.unwrap()["id"]
        .as_i64()
        .unwrap();
    add_series_host(&state, lena, jonas).await.unwrap();
    // How a booking stores it: the owner hosts, the booker created it.
    let ep = episode(&state, series, "2099-01-04", "live").await;
    sqlx::query("UPDATE shows SET host_user_id = ?, created_by = ? WHERE id = ?")
        .bind(lena)
        .bind(jonas)
        .bind(ep)
        .execute(&state.db)
        .await
        .unwrap();
    assert!(may_broadcast(&state, jonas, ep).await);

    remove_series_host(&state, lena, jonas).await.unwrap();
    assert!(!may_broadcast(&state, jonas, ep).await);
    let jonas_headers = headers(&state, jonas).await;
    assert!(matches!(
        handlers::api::require_show_editor(&state, &jonas_headers, ep).await,
        Err(AppError::Forbidden(_))
    ));
}

async fn set_owner(state: &Arc<AppState>, by: i64, user_id: i64) -> Result<Value> {
    let response = handlers::hosts::api_set_series_owner(
        State(state.clone()),
        Path("brunchtime".to_string()),
        headers(state, by).await,
        body(user_id),
    )
    .await?;
    Ok(json_of(response).await.1)
}

async fn rename(state: &Arc<AppState>, by: i64, name: &str) -> Result<()> {
    handlers::series::api_update_series(
        State(state.clone()),
        Path("brunchtime".to_string()),
        headers(state, by).await,
        form(&[("name", name), ("repeat_rule", "none")]).await,
    )
    .await
    .map(|_| ())
}

/// The owner hands the Show to a co-host and leaves it. The new owner takes
/// over the episodes the old owner hosted; the old owner keeps no rights.
#[tokio::test]
async fn the_owner_hands_the_show_to_a_cohost_and_leaves_it() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let mira = add_user(&state, "mira", "host").await;
    let kurt = add_user(&state, "kurt", "host").await;
    let series = create(&state, lena, BRUNCHTIME).await.unwrap()["id"]
        .as_i64()
        .unwrap();
    // How a booking stores it: the owner hosts the episode.
    let ep = episode(&state, series, "2099-01-04", "live").await;
    sqlx::query("UPDATE shows SET host_user_id = ? WHERE id = ?")
        .bind(lena)
        .bind(ep)
        .execute(&state.db)
        .await
        .unwrap();
    add_series_host(&state, lena, jonas).await.unwrap();
    add_series_host(&state, lena, mira).await.unwrap();

    // Only the owner hands it over, and only to a co-host.
    assert!(matches!(
        set_owner(&state, jonas, jonas).await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        set_owner(&state, lena, kurt).await,
        Err(AppError::BadRequest(_))
    ));

    let hosts = set_owner(&state, lena, mira).await.unwrap();
    assert_eq!(
        names(&hosts),
        pairs(&[("mira", "owner"), ("jonas", "cohost")])
    );
    let host: Option<i64> = sqlx::query_scalar("SELECT host_user_id FROM shows WHERE id = ?")
        .bind(ep)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(host, Some(mira));
    assert!(may_broadcast(&state, mira, ep).await);

    // Lena left: no rights on the Show or its episode, and she owns no Show.
    assert!(!may_broadcast(&state, lena, ep).await);
    assert_eq!(
        get(&state, lena, "brunchtime").await.unwrap()["can_edit"],
        false
    );
    assert_eq!(list(&state, lena).await["series"], json!([]));
    assert!(matches!(
        rename(&state, lena, "Lena's").await,
        Err(AppError::Forbidden(_))
    ));
    assert!(matches!(
        set_owner(&state, lena, jonas).await,
        Err(AppError::Forbidden(_))
    ));
    assert_eq!(
        crate::db::delete_user(&state.db, lena).await.unwrap(),
        crate::db::UserDeletion::Deleted
    );
}

/// An admin edits a Show they do not host and hands it to a co-host; another
/// host may not edit it.
#[tokio::test]
async fn an_admin_edits_any_show_and_hands_it_over() {
    let (state, _temp) = state().await;
    let ada = add_user(&state, "ada", "admin").await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let mira = add_user(&state, "mira", "host").await;
    create(&state, lena, BRUNCHTIME).await.unwrap();
    add_series_host(&state, lena, jonas).await.unwrap();

    rename(&state, ada, "Brunch Club").await.unwrap();
    assert_eq!(
        get(&state, lena, "brunchtime").await.unwrap()["name"],
        "Brunch Club"
    );
    assert!(matches!(
        rename(&state, mira, "Mira's").await,
        Err(AppError::Forbidden(_))
    ));

    let hosts = set_owner(&state, ada, jonas).await.unwrap();
    assert_eq!(names(&hosts), pairs(&[("jonas", "owner")]));
}

/// The episode page's host view is for the episode's hosts and superadmins.
/// An admin who does not host the episode gets the read-only page.
#[tokio::test]
async fn only_hosts_and_superadmins_get_the_episode_host_view() {
    let (state, _temp) = state().await;
    let root = add_user(&state, "root", "superadmin").await;
    let ada = add_user(&state, "ada", "admin").await;
    let lena = add_user(&state, "lena", "host").await;
    let kai = add_user(&state, "kai", "host").await;
    let series = create(&state, lena, BRUNCHTIME).await.unwrap()["id"]
        .as_i64()
        .unwrap();
    let ep = episode(&state, series, "2099-01-04", "live").await;

    for (user, expected) in [(root, true), (lena, true), (ada, false), (kai, false)] {
        let detail = show_detail(&state, user, ep).await;
        assert_eq!(
            (detail["can_edit"].clone(), detail["can_manage"].clone()),
            (json!(expected), json!(expected)),
            "user {user}"
        );
    }

    // An admin who is the episode's assigned host gets the host view.
    sqlx::query("UPDATE shows SET host_user_id = ? WHERE id = ?")
        .bind(ada)
        .bind(ep)
        .execute(&state.db)
        .await
        .unwrap();
    assert_eq!(show_detail(&state, ada, ep).await["can_edit"], true);
}

/// Host rows go with their user, their episode and their Show.
#[tokio::test]
async fn host_rows_go_with_their_user_episode_and_show() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let mira = add_user(&state, "mira", "host").await;
    let kai = add_user(&state, "kai", "host").await;
    let series = create(&state, lena, BRUNCHTIME).await.unwrap()["id"]
        .as_i64()
        .unwrap();
    let ep = episode(&state, series, "2099-01-04", "live").await;
    add_series_host(&state, lena, jonas).await.unwrap();
    add_episode_host(&state, lena, ep, mira).await.unwrap();

    sqlx::query("DELETE FROM users WHERE id IN (?, ?)")
        .bind(jonas)
        .bind(mira)
        .execute(&state.db)
        .await
        .unwrap();
    assert_eq!(count(&state, "SELECT COUNT(*) FROM series_hosts").await, 0);
    assert_eq!(count(&state, "SELECT COUNT(*) FROM episode_hosts").await, 0);

    add_episode_host(&state, lena, ep, kai).await.unwrap();
    sqlx::query("DELETE FROM shows WHERE id = ?")
        .bind(ep)
        .execute(&state.db)
        .await
        .unwrap();
    assert_eq!(count(&state, "SELECT COUNT(*) FROM episode_hosts").await, 0);

    add_series_host(&state, lena, kai).await.unwrap();
    sqlx::query("DELETE FROM show_templates WHERE id = ?")
        .bind(series)
        .execute(&state.db)
        .await
        .unwrap();
    assert_eq!(count(&state, "SELECT COUNT(*) FROM series_hosts").await, 0);
}

/// The Dashboard names every host of an episode and of a Show.
#[tokio::test]
async fn dashboard_names_all_hosts() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let mira = add_user(&state, "mira", "host").await;
    let series = create(&state, lena, BRUNCHTIME).await.unwrap()["id"]
        .as_i64()
        .unwrap();
    let ep = episode(&state, series, "2099-01-04", "live").await;
    episode(&state, series, "2099-01-11", "live").await;
    add_series_host(&state, lena, jonas).await.unwrap();
    add_episode_host(&state, lena, ep, mira).await.unwrap();

    let response =
        handlers::series::api_upcoming_episodes(State(state.clone()), headers(&state, mira).await)
            .await
            .unwrap();
    let episodes = json_of(response).await.1["episodes"].clone();
    assert_eq!(episodes[0]["hosts"], json!(["lena", "jonas", "mira"]));
    assert_eq!(episodes[1]["hosts"], json!(["lena", "jonas"]));

    let response =
        handlers::series::api_series_overview(State(state.clone()), headers(&state, mira).await)
            .await
            .unwrap();
    assert_eq!(
        json_of(response).await.1["series"][0]["hosts"],
        json!(["lena", "jonas"])
    );
}

/// The Show form offers every known Instagram handle: profile links first
/// (by username), then the Shows' handles. Each once; a handle Instagram
/// would refuse is left out. Guests get none.
#[tokio::test]
async fn instagram_handles_come_from_profiles_and_shows() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let guest = add_user(&state, "guest", "guest").await;
    for (user, position, value) in [
        (lena, 0, "lena.brunch"),
        (lena, 1, "Lena.Second"),
        (jonas, 0, "jonas-dj"),
        (jonas, 1, "jonas.dj"),
    ] {
        sqlx::query(
            "INSERT INTO user_links (user_id, position, platform, value) \
             VALUES (?, ?, 'instagram', ?)",
        )
        .bind(user)
        .bind(position)
        .bind(value)
        .execute(&state.db)
        .await
        .unwrap();
    }
    create(&state, lena, BRUNCHTIME).await.unwrap();
    sqlx::query("UPDATE show_templates SET instagram_handles = '[\"brunchtime\",\"lena.brunch\"]'")
        .execute(&state.db)
        .await
        .unwrap();

    let response = handlers::hosts::api_list_instagram_handles(
        State(state.clone()),
        headers(&state, jonas).await,
    )
    .await
    .unwrap();
    assert_eq!(
        json_of(response).await.1,
        json!([
            { "handle": "jonas.dj", "username": "jonas" },
            { "handle": "lena.brunch", "username": "lena" },
            { "handle": "lena.second", "username": "lena" },
            { "handle": "brunchtime", "show": "Brunchtime" },
        ])
    );
    let refused = handlers::hosts::api_list_instagram_handles(
        State(state.clone()),
        headers(&state, guest).await,
    )
    .await;
    assert!(refused.is_err());
}

async fn link_instagram(state: &Arc<AppState>, user: i64, values: &[&str]) {
    for (position, value) in values.iter().enumerate() {
        sqlx::query(
            "INSERT INTO user_links (user_id, position, platform, value) \
             VALUES (?, ?, 'instagram', ?)",
        )
        .bind(user)
        .bind(position as i64)
        .bind(value)
        .execute(&state.db)
        .await
        .unwrap();
    }
}

async fn set_show_handles(state: &Arc<AppState>, by: i64, list: Value) -> Result<Value> {
    let response = handlers::series::api_set_series_instagram(
        State(state.clone()),
        Path("brunchtime".to_string()),
        headers(state, by).await,
        Json(serde_json::from_value(json!({ "handles": list })).unwrap()),
    )
    .await?;
    Ok(json_of(response).await.1)
}

async fn show_handles(state: &Arc<AppState>) -> Value {
    let raw: String = sqlx::query_scalar("SELECT instagram_handles FROM show_templates")
        .fetch_one(&state.db)
        .await
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}

/// The Show's Instagram list follows its hosts: the owner's profile handles at
/// start, a co-host's join and leave with them. Taking a host's handle off
/// keeps the host. Episode co-hosts do not change the list.
#[tokio::test]
async fn show_handles_follow_the_show_hosts() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let mira = add_user(&state, "mira", "host").await;
    link_instagram(&state, lena, &["lena.brunch", "Lena.Second"]).await;
    link_instagram(&state, jonas, &["jonas-dj", "jonas.dj"]).await;
    link_instagram(&state, mira, &["mira.sounds"]).await;
    let series = create(&state, lena, BRUNCHTIME).await.unwrap()["id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        show_handles(&state).await,
        json!(["lena.brunch", "lena.second"])
    );

    let list = set_show_handles(&state, lena, json!(["@BrunchTime", "lena.brunch"]))
        .await
        .unwrap();
    assert_eq!(list, json!(["brunchtime", "lena.brunch"]));

    // A co-host's handles join; a bad one ("jonas-dj") is left out.
    add_series_host(&state, lena, jonas).await.unwrap();
    assert_eq!(
        show_handles(&state).await,
        json!(["brunchtime", "lena.brunch", "jonas.dj"])
    );
    // Taking jonas.dj off keeps Jonas as a host.
    set_show_handles(&state, jonas, json!(["brunchtime", "lena.brunch"]))
        .await
        .unwrap();
    let shown = get(&state, lena, "brunchtime").await.unwrap();
    assert_eq!(
        names(&shown["hosts"]),
        pairs(&[("lena", "owner"), ("jonas", "cohost")])
    );
    assert_eq!(
        shown["instagram_handles"],
        json!(["brunchtime", "lena.brunch"])
    );
    // Saving the Show form keeps the list.
    handlers::series::api_update_series(
        State(state.clone()),
        Path("brunchtime".to_string()),
        headers(&state, lena).await,
        form(&[("name", "Brunchtime"), ("repeat_rule", "none")]).await,
    )
    .await
    .unwrap();
    assert_eq!(
        show_handles(&state).await,
        json!(["brunchtime", "lena.brunch"])
    );

    // An episode co-host changes nothing, and may not edit the list.
    let ep = episode(&state, series, "2099-01-04", "live").await;
    add_episode_host(&state, lena, ep, mira).await.unwrap();
    assert_eq!(
        show_handles(&state).await,
        json!(["brunchtime", "lena.brunch"])
    );
    assert!(matches!(
        set_show_handles(&state, mira, json!([])).await,
        Err(AppError::Forbidden(_))
    ));
    assert_eq!(
        show_detail(&state, mira, ep).await["series_instagram_handles"],
        json!(["brunchtime", "lena.brunch"])
    );

    // A leaving co-host takes their handles along.
    add_series_host(&state, lena, mira).await.unwrap();
    assert_eq!(
        show_handles(&state).await,
        json!(["brunchtime", "lena.brunch", "mira.sounds"])
    );
    remove_series_host(&state, mira, mira).await.unwrap();
    assert_eq!(
        show_handles(&state).await,
        json!(["brunchtime", "lena.brunch"])
    );
}

/// The list takes handles Instagram accepts, at most 10.
#[tokio::test]
async fn show_handles_are_checked() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    create(&state, lena, BRUNCHTIME).await.unwrap();
    let eleven: Vec<String> = (0..11).map(|i| format!("h{i}")).collect();
    for bad in [
        json!(["bad handle!"]),
        json!(["a".repeat(31)]),
        json!(eleven),
    ] {
        assert!(
            matches!(
                set_show_handles(&state, lena, bad.clone()).await,
                Err(AppError::BadRequest(_))
            ),
            "{bad}"
        );
    }
    assert_eq!(
        set_show_handles(&state, lena, json!([])).await.unwrap(),
        json!([])
    );
}

/// Host rows and the Add host list carry the profile photo when there is one.
#[tokio::test]
async fn hosts_come_with_their_profile_photo() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    sqlx::query("INSERT INTO user_profiles (user_id, photo_key) VALUES (?, 'users/1/photo')")
        .bind(jonas)
        .execute(&state.db)
        .await
        .unwrap();
    create(&state, lena, BRUNCHTIME).await.unwrap();

    let hosts = add_series_host(&state, lena, jonas).await.unwrap();
    assert!(hosts[0].get("photo_srcset").is_none());
    assert!(hosts[1]["photo_srcset"]
        .as_str()
        .unwrap()
        .contains("/api/img?k=users%2F1%2Fphoto"));
    let shown = get(&state, lena, "brunchtime").await.unwrap();
    assert_eq!(shown["hosts"], hosts);

    let accounts = list_hosts(&state, lena, false).await;
    assert_eq!(accounts[0]["username"], "jonas");
    assert_eq!(accounts[0]["photo_srcset"], hosts[1]["photo_srcset"]);
    assert!(accounts[1].get("photo_srcset").is_none());
}

fn online(accounts: &Value) -> Vec<String> {
    accounts
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["online"] == true)
        .map(|a| a["username"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn the_hosts_card_shows_whose_app_checked_in_lately() {
    let (state, _temp) = state().await;
    let lena = add_user(&state, "lena", "host").await;
    let jonas = add_user(&state, "jonas", "host").await;
    let admin = add_user(&state, "admin", "admin").await;
    // Asking for the list is no check-in, so lena stays offline.
    assert!(online(&list_hosts(&state, lena, true).await).is_empty());

    for id in [jonas, admin] {
        handlers::api::api_me(State(state.clone()), headers(&state, id).await)
            .await
            .unwrap();
    }
    assert_eq!(
        online(&list_hosts(&state, lena, true).await),
        ["admin", "jonas"]
    );

    // A check-in older than the online window is offline again.
    let late = std::time::Instant::now()
        .checked_sub(handlers::hosts::ONLINE_FOR)
        .unwrap();
    state.last_seen.lock().unwrap().insert(jonas, late);
    assert_eq!(online(&list_hosts(&state, lena, true).await), ["admin"]);
}

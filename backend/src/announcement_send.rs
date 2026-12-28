//! Sends Instagram announcements: the booked pre story and post from the
//! scheduler tick, and the on-air story when its episode goes live. A booked
//! announcement that can't go out at its time loses the booking; the host
//! books a new time.
//!
//! Each send claims its row first (`send_claimed_at`), so a row is posted at
//! most once, also across a restart. A claim older than [`STALE_CLAIM`] means
//! the process died while sending: the row becomes `failed`, and an admin
//! checks Instagram before a retry.
//!
//! Rows in `pending_approval` are never sent. When their time passes they stay
//! pending, so the admin still sees them; approving moves a feed post to the
//! next free slot.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use chrono_tz::Europe::Berlin;

use crate::announcement_image::{
    render_jpeg, row_render_input, store_announcement_jpeg, AnnouncementKind,
};
use crate::announcements::{self, to_db_time, Announcement, AnnouncementSettings};
use crate::instagram::{is_quota_used_up, InstagramClient, PublishedMedia};
use crate::{models, recording_edit, storage, telegram_notify, AppError, AppState, Result};

/// A send takes a few minutes at most (quota, snippet clips, container poll,
/// publish).
const STALE_CLAIM: Duration = Duration::minutes(15);

/// The scheduler tick (every 60 s).
pub async fn check_due_announcements(state: &Arc<AppState>, now: DateTime<Utc>) {
    let settings = announcements::get_settings(&state.db).await;
    // Instagram turned off works like a pause: posts keep their slot and wait.
    if settings.paused || crate::instagram::ensure_enabled(state).await.is_err() {
        return;
    }
    if let Err(e) = unset_unready_bookings(state, now).await {
        tracing::error!("Announcements: unset of unready bookings failed: {e}");
    }
    if let Err(e) = fail_interrupted_sends(state, now).await {
        tracing::error!("Announcements: stale claim check failed: {e}");
    }
    if let Err(e) = expire_missed_stories(state, now).await {
        tracing::error!("Announcements: missed story check failed: {e}");
    }
    let due: Vec<i64> = match sqlx::query_scalar(
        "SELECT id FROM announcements WHERE channel = 'instagram' AND state = 'scheduled' \
           AND scheduled_at <= ? AND send_claimed_at IS NULL ORDER BY scheduled_at, id",
    )
    .bind(to_db_time(now))
    .fetch_all(&state.db)
    .await
    {
        Ok(ids) => ids,
        Err(e) => {
            tracing::error!("Announcements: failed to query due rows: {e}");
            return;
        }
    };
    for id in due {
        send(state, &settings, id, "scheduled", now).await;
    }
    // In case the go-live hook missed it.
    if let Some(show_id) = crate::handlers::series::on_air_show_id(state).await {
        announce_on_air(state, show_id, now).await;
    }
}

/// The episode went live: send its on-air story if the host left it armed.
pub async fn announce_on_air(state: &Arc<AppState>, show_id: i64, now: DateTime<Utc>) {
    let settings = announcements::get_settings(&state.db).await;
    if settings.paused || crate::instagram::ensure_enabled(state).await.is_err() {
        return;
    }
    let id: Option<i64> = match sqlx::query_scalar(
        "SELECT id FROM announcements WHERE show_id = ? AND slot = 'onair' \
           AND channel = 'instagram' AND state = 'armed' AND send_claimed_at IS NULL",
    )
    .bind(show_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(id) => id,
        Err(e) => {
            tracing::error!("Announcements: failed to load on-air story of show {show_id}: {e}");
            return;
        }
    };
    if let Some(id) = id {
        send(state, &settings, id, "armed", now).await;
    }
}

/// A booked feed post that can't go out at its time loses the booking: a
/// time booked before the post was set up (`draft`), and a post-announcement
/// whose SoundCloud track is still private. The post itself stays (a set-up
/// one as `waiting_soundcloud`: set up, no time); `requested_at` keeps the
/// lost time so the card can name it. Nothing is booked again by itself.
pub async fn unset_unready_bookings(state: &Arc<AppState>, now: DateTime<Utc>) -> Result<()> {
    sqlx::query(
        "UPDATE announcements SET requested_at = scheduled_at, scheduled_at = NULL, \
           anchor_offset_minutes = NULL, \
           state = CASE WHEN state = 'draft' THEN 'draft' ELSE 'waiting_soundcloud' END, \
           updated_at = CURRENT_TIMESTAMP \
         WHERE channel = 'instagram' AND send_claimed_at IS NULL AND scheduled_at <= ? \
           AND (state = 'draft' OR (slot = 'post' AND state = 'scheduled' AND show_id IN \
             (SELECT id FROM shows WHERE COALESCE(soundcloud_public, 0) = 0)))",
    )
    .bind(to_db_time(now))
    .execute(&state.db)
    .await?;
    Ok(())
}

/// An episode got another date or start, so the booked pre- and
/// post-announcement times no longer fit it. They are unset as in
/// [`unset_unready_bookings`]: the posts stay, `requested_at` keeps the lost
/// time, and the host books new times. A sent or claimed post and the on-air
/// story keep theirs. Returns how many times were unset.
pub async fn unset_after_move(db: &sqlx::SqlitePool, show_id: i64) -> Result<u64> {
    let done = sqlx::query(
        "UPDATE announcements SET requested_at = scheduled_at, scheduled_at = NULL, \
           anchor_offset_minutes = NULL, send_now = 0, \
           state = CASE WHEN state = 'draft' THEN 'draft' ELSE 'waiting_soundcloud' END, \
           updated_at = CURRENT_TIMESTAMP \
         WHERE show_id = ? AND channel = 'instagram' AND slot IN ('pre', 'post') \
           AND scheduled_at IS NOT NULL AND send_claimed_at IS NULL \
           AND state IN ('draft', 'scheduled', 'pending_approval')",
    )
    .bind(show_id)
    .execute(db)
    .await?;
    Ok(done.rows_affected())
}

/// An on-air story still armed this long after the booked start: the episode
/// never went live (or was cancelled), so a late go-live must not post it.
const MISSED_STORY: Duration = Duration::hours(12);

/// Cancel armed on-air stories whose episode never went live.
pub async fn expire_missed_stories(state: &Arc<AppState>, now: DateTime<Utc>) -> Result<()> {
    sqlx::query(
        "UPDATE announcements SET state = 'cancelled', \
           error = 'The episode did not go live, so the story was not sent', \
           updated_at = CURRENT_TIMESTAMP \
         WHERE slot = 'onair' AND state = 'armed' AND send_claimed_at IS NULL \
           AND scheduled_at IS NOT NULL AND scheduled_at < ?",
    )
    .bind(to_db_time(now - MISSED_STORY))
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Claims older than [`STALE_CLAIM`] belong to a send that a crash or
/// restart cut off. It may have posted, so it is never sent again on its own.
async fn fail_interrupted_sends(state: &Arc<AppState>, now: DateTime<Utc>) -> Result<()> {
    let stale: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM announcements WHERE send_claimed_at IS NOT NULL AND send_claimed_at < ?",
    )
    .bind(to_db_time(now - STALE_CLAIM))
    .fetch_all(&state.db)
    .await?;
    for id in stale {
        let error = "The send was interrupted (restart?). Check Instagram before you retry.";
        finish(state, id, "failed", None, Some(error), now).await?;
        notify_result(state, id).await;
    }
    Ok(())
}

/// Claim row `id` in state `from`, publish it and store the result.
async fn send(
    state: &Arc<AppState>,
    settings: &AnnouncementSettings,
    id: i64,
    from: &str,
    now: DateTime<Utc>,
) {
    let claimed = sqlx::query(
        "UPDATE announcements SET send_claimed_at = ? \
         WHERE id = ? AND state = ? AND send_claimed_at IS NULL",
    )
    .bind(to_db_time(now))
    .bind(id)
    .bind(from)
    .execute(&state.db)
    .await;
    match claimed {
        Ok(r) if r.rows_affected() == 1 => {}
        Ok(_) => return, // another tick or the go-live hook has it
        Err(e) => {
            tracing::error!("Announcements: failed to claim {id}: {e}");
            return;
        }
    }

    let result = match load(state, id).await {
        Ok(row) => publish(state, settings, &row).await,
        Err(e) => Err(e),
    };
    let stored = match result {
        Ok(media) => finish(state, id, "sent", Some(&media), None, now).await,
        Err(e) if is_quota_used_up(&e) => {
            tracing::warn!("Announcements: {e}; {id} waits for the next tick");
            quota_notice(state, now, &e).await;
            release(state, id).await
        }
        Err(e) => {
            tracing::error!("Announcements: send of {id} failed: {e}");
            finish(state, id, "failed", None, Some(&e.to_string()), now).await
        }
    };
    match stored {
        Ok(()) => notify_result(state, id).await,
        // The claim stays; the stale-claim check marks it failed later.
        Err(e) => tracing::error!("Announcements: failed to store the result of {id}: {e}"),
    }
}

async fn load(state: &Arc<AppState>, id: i64) -> Result<Announcement> {
    sqlx::query_as("SELECT * FROM announcements WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Announcement {id} not found")))
}

async fn release(state: &Arc<AppState>, id: i64) -> Result<()> {
    sqlx::query("UPDATE announcements SET send_claimed_at = NULL WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(())
}

async fn finish(
    state: &Arc<AppState>,
    id: i64,
    new_state: &str,
    media: Option<&PublishedMedia>,
    error: Option<&str>,
    now: DateTime<Utc>,
) -> Result<()> {
    sqlx::query(
        "UPDATE announcements SET state = ?, sent_at = ?, permalink = ?, media_id = ?, \
           error = ?, send_claimed_at = NULL, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(new_state)
    .bind(media.map(|_| to_db_time(now)))
    .bind(media.and_then(|m| m.permalink.clone()))
    .bind(media.map(|m| m.media_id.clone()))
    .bind(error)
    .bind(id)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Render the image now (current cover or upload), store it and publish it.
async fn publish(
    state: &Arc<AppState>,
    settings: &AnnouncementSettings,
    row: &Announcement,
) -> Result<PublishedMedia> {
    let show: models::Show = sqlx::query_as("SELECT * FROM shows WHERE id = ?")
        .bind(row.show_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Show {} not found", row.show_id)))?;
    let handle = announcements::show_handle(&state.db, row.show_id).await?;

    let input = row_render_input(state, &show, row).await?;
    let kind = input.kind;
    let show_name = input.show_name.clone();
    let headline = row.headline.clone().unwrap_or_default();
    let jpeg = render_jpeg(input).await?;
    let key = store_announcement_jpeg(state, row.show_id, kind, jpeg.clone()).await?;
    let url = storage::get_presigned_url(state, &key, 3600).await?;

    let client = InstagramClient::for_environment(&state.config, &state.db).await?;
    // Only the post-announcement is a feed post; pre and on-air are stories.
    if kind != AnnouncementKind::Post {
        return client.publish_story_image(&url, handle.as_deref()).await;
    }
    let caption = feed_caption(row.caption.as_deref(), &settings.hashtags);
    let alt_text = format!("{headline} – {show_name}");
    let collaborators = announcements::collaborators_of(row, handle.as_deref());
    let tags = announcements::handles(&row.user_tags);
    // The snippets placed for the post go out as video slides.
    let carousel = async {
        let Some(snippets) = recording_edit::post_snippets(state, &show).await? else {
            return Ok(None);
        };
        // Before the render, so a used-up quota costs no clips.
        client.ensure_quota_available().await?;
        let clips = recording_edit::snippet_clips(state, show.id, &snippets, &jpeg).await?;
        client
            .prepare_feed_carousel(
                &url,
                &clips,
                &caption,
                Some(&alt_text),
                &collaborators,
                &tags,
            )
            .await
            .map(Some)
    }
    .await;
    match carousel {
        Ok(Some(container)) => return client.publish_carousel(&container).await,
        Ok(None) => {}
        Err(e) if is_quota_used_up(&e) => return Err(e),
        // Nothing is published yet: the post still goes out on time, as one image.
        Err(e) => snippet_notice(state, &show, &e).await,
    }
    client
        .publish_feed_image(&url, &caption, Some(&alt_text), &collaborators, &tags)
        .await
}

/// The snippet clips failed and the post goes out as one image: tell the admin.
async fn snippet_notice(state: &Arc<AppState>, show: &models::Show, e: &AppError) {
    tracing::error!(
        "Announcements: snippet clips of show {} failed: {e}",
        show.id
    );
    let msg = format!(
        "⚠️ Post-announcement of {}: the snippet clips failed, so it goes out as one image. {e}",
        show.title
    );
    telegram_notify::notify(state, &msg).await;
}

/// The host's caption plus the station hashtags.
fn feed_caption(caption: Option<&str>, hashtags: &str) -> String {
    let parts: Vec<&str> = [caption.unwrap_or("").trim(), hashtags.trim()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
    parts.join("\n\n")
}

/// One admin notice per Berlin day while the quota is used up.
async fn quota_notice(state: &Arc<AppState>, now: DateTime<Utc>, e: &AppError) {
    const KEY: &str = "announce_quota_notice_day";
    let today = now.with_timezone(&Berlin).date_naive().to_string();
    if crate::db::get_setting(&state.db, KEY).await.ok().flatten() == Some(today.clone()) {
        return;
    }
    if let Err(err) = crate::db::set_setting(&state.db, KEY, &today).await {
        tracing::error!("Announcements: failed to save quota notice day: {err}");
        return;
    }
    let msg = format!("⏳ Instagram announcements wait: {e}. They go out when the quota frees up.");
    telegram_notify::notify(state, &msg).await;
}

/// Admin notice for a sent or failed row.
async fn notify_result(state: &Arc<AppState>, id: i64) {
    let Ok(row) = load(state, id).await else {
        return;
    };
    let title: String = sqlx::query_scalar("SELECT title FROM shows WHERE id = ?")
        .bind(row.show_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    let slot = &row.slot;
    let msg = match row.state.as_str() {
        "sent" => format!(
            "📸 Instagram {slot} announcement sent: {title}\n{}",
            row.permalink.as_deref().unwrap_or("(no link)")
        ),
        "failed" => format!(
            "⚠️ Instagram {slot} announcement failed: {title}\n{}",
            row.error.as_deref().unwrap_or_default()
        ),
        _ => return,
    };
    telegram_notify::notify(state, &msg).await;
}

#[cfg(test)]
#[path = "announcement_send_tests.rs"]
mod tests;

use crate::config::Config;
use sqlx::Row;
use sqlx::SqlitePool;

async fn add_column_if_missing(
    pool: &SqlitePool,
    table: &str,
    column: &str,
    decl: &str,
) -> Result<(), sqlx::Error> {
    let pragma = format!("PRAGMA table_info({})", table);
    let rows = sqlx::query(&pragma).fetch_all(pool).await?;

    let exists = rows.iter().any(|row| {
        let name: String = row.get("name");
        name == column
    });

    if exists {
        return Ok(());
    }

    let alter = format!("ALTER TABLE {} ADD COLUMN {} {}", table, column, decl);
    sqlx::query(&alter).execute(pool).await?;
    Ok(())
}

pub async fn run_migrations(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS artists (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            pronouns TEXT NOT NULL,
            
            pic_key TEXT,
            pic_cropped_key TEXT,
            pic_overlay_key TEXT,
            voice_message_key TEXT,
            no_voice_message INTEGER NOT NULL DEFAULT 0,
            
            track1_name TEXT NOT NULL,
            track1_key TEXT,
            track2_name TEXT NOT NULL,
            track2_key TEXT,
            
            instagram TEXT,
            soundcloud TEXT,
            bandcamp TEXT,
            spotify TEXT,
            other_social TEXT,
            
            upcoming_events TEXT,
            mentions TEXT,
            
            status TEXT NOT NULL DEFAULT 'unassigned',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Normalize legacy artist statuses (pending/approved/rejected) to the new model.
    sqlx::query(
        "UPDATE artists SET status = 'unassigned' WHERE status NOT IN ('assigned', 'unassigned')",
    )
    .execute(pool)
    .await?;

    // Backfill schema for existing DBs created before columns were added.
    add_column_if_missing(pool, "artists", "pic_cropped_key", "TEXT").await?;
    add_column_if_missing(pool, "artists", "pic_overlay_key", "TEXT").await?;

    // Original audio file keys (stored separately from mp3 conversions)
    add_column_if_missing(pool, "artists", "track1_original_key", "TEXT").await?;
    add_column_if_missing(pool, "artists", "track2_original_key", "TEXT").await?;
    add_column_if_missing(pool, "artists", "voice_original_key", "TEXT").await?;

    // Music description (required on new submissions) and AI-generated bio
    add_column_if_missing(pool, "artists", "music_description", "TEXT").await?;
    add_column_if_missing(pool, "artists", "ai_bio", "TEXT").await?;
    add_column_if_missing(pool, "artists", "instagram_caption", "TEXT").await?;
    add_column_if_missing(pool, "artists", "instagram_posted_at", "TEXT").await?;

    // Pre-generated waveform preview video keys (MP4 in R2)
    add_column_if_missing(pool, "artists", "track1_video_key", "TEXT").await?;
    add_column_if_missing(pool, "artists", "track2_video_key", "TEXT").await?;

    // Telegram artist preview tracking
    add_column_if_missing(pool, "artists", "telegram_preview_message_id", "INTEGER").await?;
    add_column_if_missing(pool, "artists", "telegram_video1_message_id", "INTEGER").await?;
    add_column_if_missing(pool, "artists", "telegram_video2_message_id", "INTEGER").await?;
    add_column_if_missing(pool, "artists", "telegram_artist_preview_sent_at", "TEXT").await?;

    // Active overlay preset (references overlay_presets.id)
    add_column_if_missing(pool, "artists", "active_overlay_preset_id", "INTEGER").await?;

    // Link artist profile to a login user account
    add_column_if_missing(pool, "artists", "user_id", "INTEGER REFERENCES users(id)").await?;

    // Ensure each artist links to at most one user (partial unique index, NULL excluded)
    sqlx::query(
        r#"
        CREATE UNIQUE INDEX IF NOT EXISTS idx_artist_user_id
        ON artists(user_id) WHERE user_id IS NOT NULL
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS shows (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            date TEXT NOT NULL,
            description TEXT,
            status TEXT NOT NULL DEFAULT 'scheduled',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Add cover_generated_at column for tracking cover regeneration
    add_column_if_missing(pool, "shows", "cover_generated_at", "TEXT").await?;

    // Add recording_key column for storing final show recording
    add_column_if_missing(pool, "shows", "recording_key", "TEXT").await?;

    // Add recording_filename column to store original filename
    add_column_if_missing(pool, "shows", "recording_filename", "TEXT").await?;

    // Add instagram_posted_at column to track when show was posted to Instagram
    add_column_if_missing(pool, "shows", "instagram_posted_at", "TEXT").await?;

    // Store the permalink URL of the published Instagram post
    add_column_if_missing(pool, "shows", "instagram_post_url", "TEXT").await?;

    // Add ai_bio column for AI-generated show bio (combined from assigned artists' bios)
    add_column_if_missing(pool, "shows", "ai_bio", "TEXT").await?;

    // Telegram preview tracking
    add_column_if_missing(pool, "shows", "telegram_preview_sent_at", "TEXT").await?;

    // SoundCloud integration columns
    add_column_if_missing(pool, "shows", "soundcloud_track_id", "TEXT").await?;
    add_column_if_missing(pool, "shows", "soundcloud_url", "TEXT").await?;
    add_column_if_missing(pool, "shows", "soundcloud_uploaded_at", "TEXT").await?;
    add_column_if_missing(pool, "shows", "soundcloud_public", "INTEGER DEFAULT 0").await?;
    // The host saved the track's details once (Recording tab edit mode).
    add_column_if_missing(pool, "shows", "soundcloud_details_saved_at", "TEXT").await?;

    // Active overlay preset for server-side cover rendering
    add_column_if_missing(pool, "shows", "active_overlay_preset_id", "INTEGER").await?;

    // Scheduled start time (HH:MM format)
    add_column_if_missing(pool, "shows", "start_time", "TEXT").await?;

    // Scheduled end time (HH:MM format)
    add_column_if_missing(pool, "shows", "end_time", "TEXT").await?;

    // Pre-recorded upload fields for artist show flow
    add_column_if_missing(pool, "shows", "prerecorded_key", "TEXT").await?;
    add_column_if_missing(pool, "shows", "prerecorded_filename", "TEXT").await?;
    add_column_if_missing(pool, "shows", "prerecorded_confirmed_at", "TEXT").await?;

    // Show type: unheard, brunchtime, external
    add_column_if_missing(
        pool,
        "shows",
        "show_type",
        "TEXT NOT NULL DEFAULT 'unheard'",
    )
    .await?;

    // Host user assigned to external/brunchtime shows (1:1 relationship)
    add_column_if_missing(
        pool,
        "shows",
        "host_user_id",
        "INTEGER REFERENCES users(id)",
    )
    .await?;

    // Intended delivery mode chosen at creation: 'live' or 'prerecorded'
    // (non-binding default — can be switched later).
    add_column_if_missing(pool, "shows", "stream_mode", "TEXT DEFAULT 'live'").await?;

    // When the recording dead-man's-switch fired a "no recording" alert for this
    // show. Ensures the alert is sent exactly once.
    add_column_if_missing(pool, "shows", "recording_alert_sent_at", "TEXT").await?;

    // The user who created the show. Kept separate from host_user_id so a host
    // who assigns a guest as the host still retains edit rights over the show.
    add_column_if_missing(pool, "shows", "created_by", "INTEGER REFERENCES users(id)").await?;

    // When the pre-recorded-show auto-start scheduler fired go-live for this
    // show. Ensures it starts exactly once (a manual "Go Live" click also stamps
    // this so the scheduler doesn't restart an already-running stream).
    add_column_if_missing(pool, "shows", "prerecorded_started_at", "TEXT").await?;

    // One row per scheduled prerecorded start (show + scheduled start in UTC).
    // The scheduler claims the row before starting, so a refused start stays
    // consumed across ticks, catch-up and API restarts (B1.1.6). `status` is
    // the automatic outcome ('claimed', 'started', 'missed'); a manual retry is
    // recorded separately and never turns 'missed' into 'started'.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS prerecorded_occurrences (
            show_id INTEGER NOT NULL,
            scheduled_start_utc TEXT NOT NULL,
            status TEXT NOT NULL,
            reason TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            manual_retries INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (show_id, scheduled_start_utc)
        )
        "#,
    )
    .execute(pool)
    .await?;

    // One row per manual retry of a missed occurrence. Each attempt keeps its
    // own operator and result, so concurrent retries never overwrite each other.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS prerecorded_retries (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            show_id INTEGER NOT NULL,
            scheduled_start_utc TEXT NOT NULL,
            retried_by TEXT NOT NULL,
            result TEXT NOT NULL DEFAULT 'pending',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            finished_at TEXT
        )
        "#,
    )
    .execute(pool)
    .await?;

    // App settings table for storing OAuth tokens and other key-value config
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Seed default notification toggle (enabled) if it doesn't exist yet
    sqlx::query(
        "INSERT OR IGNORE INTO app_settings (key, value, updated_at) VALUES ('notifications_enabled', 'true', datetime('now'))",
    )
    .execute(pool)
    .await?;

    // Normalize legacy datetime-local values (e.g. 2026-01-04T20:00) into YYYY-MM-DD.
    // We keep the column type as TEXT, but only store the date portion going forward.
    sqlx::query(
        r#"
        UPDATE shows
        SET date = substr(date, 1, 10)
        WHERE length(date) > 10
          AND date GLOB '????-??-??*'
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS artist_show_assignments (
            artist_id INTEGER NOT NULL,
            show_id INTEGER NOT NULL,
            PRIMARY KEY (artist_id, show_id),
            FOREIGN KEY (artist_id) REFERENCES artists(id) ON DELETE CASCADE,
            FOREIGN KEY (show_id) REFERENCES shows(id) ON DELETE CASCADE
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Sort order for artist posting schedule
    add_column_if_missing(
        pool,
        "artist_show_assignments",
        "sort_order",
        "INTEGER DEFAULT 0",
    )
    .await?;

    // Enforce: a show can have at most 4 assigned artists.
    // This protects all code paths and avoids race conditions.
    sqlx::query(
        r#"
        CREATE TRIGGER IF NOT EXISTS trg_max_artists_per_show
        BEFORE INSERT ON artist_show_assignments
        BEGIN
            SELECT CASE
                WHEN (SELECT COUNT(*) FROM artist_show_assignments WHERE show_id = NEW.show_id) >= 4
                THEN RAISE(ABORT, 'show has maximum number of artists (4)')
            END;
        END;
        "#,
    )
    .execute(pool)
    .await?;

    // Enforce: an artist can be assigned to at most 1 show.
    // If a DB already contains multiple assignments per artist, keep the most recent one.
    sqlx::query(
        r#"
        DELETE FROM artist_show_assignments
        WHERE rowid NOT IN (
            SELECT MAX(rowid)
            FROM artist_show_assignments
            GROUP BY artist_id
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE UNIQUE INDEX IF NOT EXISTS idx_one_show_per_artist
        ON artist_show_assignments(artist_id)
        "#,
    )
    .execute(pool)
    .await?;

    // Keep artist.status consistent with assignment table (must run after table exists)
    sqlx::query(
        "UPDATE artists SET status = 'assigned' WHERE id IN (SELECT artist_id FROM artist_show_assignments)",
    )
    .execute(pool)
    .await?;

    // Users table for role-based authentication
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            username TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'host',
            created_by INTEGER,
            expires_at TEXT,
            must_change_password INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT,
            FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE SET NULL
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Migration: force a self-chosen password after the admin-generated bootstrap
    // password (set on create/reset, cleared once the user picks their own).
    add_column_if_missing(
        pool,
        "users",
        "must_change_password",
        "INTEGER NOT NULL DEFAULT 0",
    )
    .await?;

    // Migration: one-time welcome form after the first password (hosts and
    // admins created from now on). Existing users keep 0 and never see it.
    add_column_if_missing(
        pool,
        "users",
        "welcome_pending",
        "INTEGER NOT NULL DEFAULT 0",
    )
    .await?;

    // Migration: guest accounts may only log in on a single date (the show's
    // date, YYYY-MM-DD). NULL for non-guest accounts.
    add_column_if_missing(pool, "users", "login_date", "TEXT").await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS sessions (
            token TEXT PRIMARY KEY,
            user_id INTEGER NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            expires_at TEXT NOT NULL,
            FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Migration: add user_id column to existing sessions table if missing
    add_column_if_missing(pool, "sessions", "user_id", "INTEGER").await?;

    // Keep login history after logout or session expiry. Older deleted sessions
    // cannot be recovered; only backfill logins for which evidence remains.
    add_column_if_missing(pool, "users", "first_login_at", "TEXT").await?;
    sqlx::query(
        "UPDATE users SET first_login_at = (SELECT MIN(created_at) FROM sessions WHERE user_id = users.id) \
         WHERE first_login_at IS NULL AND EXISTS (SELECT 1 FROM sessions WHERE user_id = users.id)",
    )
    .execute(pool)
    .await?;

    // When the user's app last checked in (login or `GET /api/auth/me`), for the
    // admin user list. Starts with the last login we still have a session for.
    add_column_if_missing(pool, "users", "last_online_at", "TEXT").await?;
    sqlx::query(
        "UPDATE users SET last_online_at = (SELECT MAX(created_at) FROM sessions WHERE user_id = users.id) \
         WHERE last_online_at IS NULL",
    )
    .execute(pool)
    .await?;

    // Reusable show templates (name + cover + description) owned by a user.
    // A show can be created from a template, copying its content into the show.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS show_templates (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            owner_user_id INTEGER NOT NULL,
            name TEXT NOT NULL,
            description TEXT,
            cover_key TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT,
            FOREIGN KEY (owner_user_id) REFERENCES users(id) ON DELETE CASCADE
        )
        "#,
    )
    .execute(pool)
    .await?;

    // A template is a show series: URL slug plus rhythm (repeat rule, ISO
    // weekday 1-7, start and end "HH:MM"). Each date links to its series.
    add_column_if_missing(pool, "show_templates", "slug", "TEXT").await?;
    add_column_if_missing(pool, "show_templates", "repeat_rule", "TEXT").await?;
    add_column_if_missing(pool, "show_templates", "weekday", "INTEGER").await?;
    add_column_if_missing(pool, "show_templates", "start_time", "TEXT").await?;
    add_column_if_missing(pool, "show_templates", "end_time", "TEXT").await?;
    add_column_if_missing(
        pool,
        "shows",
        "template_id",
        "INTEGER REFERENCES show_templates(id) ON DELETE SET NULL",
    )
    .await?;
    // When the host ended the live episode with End Episode (RFC 3339).
    add_column_if_missing(pool, "shows", "live_ended_at", "TEXT").await?;
    // Whether that broadcast was recorded ("Record this show"): 1 or 0.
    add_column_if_missing(pool, "shows", "live_recorded", "INTEGER").await?;
    // Length of a pre-recorded set booked through Book Slot (from ffprobe).
    add_column_if_missing(pool, "shows", "prerecorded_duration_secs", "INTEGER").await?;
    // What the host's browser measured in the Studio and the live panel (JSON).
    add_column_if_missing(pool, "shows", "studio_log", "TEXT").await?;
    // Last time the server saw the episode on air (RFC 3339, every 30 s):
    // Book Slot may book over a show that was not on air for 10 min.
    add_column_if_missing(pool, "shows", "on_air_at", "TEXT").await?;
    // The file the host picked for SoundCloud: 'show' (recorded on air) or
    // 'own' (`recording_key`). NULL: the own file when there is one, else 'show'.
    add_column_if_missing(pool, "shows", "recording_source", "TEXT").await?;
    // The joined recording the host picked (recording_versions.id).
    add_column_if_missing(pool, "shows", "recording_version_id", "INTEGER").await?;
    // What the SoundCloud track was made from: the file, the R2 key that was
    // sent, and whether it was a rendered edit.
    add_column_if_missing(pool, "shows", "soundcloud_source", "TEXT").await?;
    add_column_if_missing(pool, "shows", "soundcloud_source_key", "TEXT").await?;
    add_column_if_missing(pool, "shows", "soundcloud_edited", "INTEGER DEFAULT 0").await?;
    // The `cover_generated_at` of a cover that is only a copy of the Show's or
    // the default one. An episode has its own cover when the two differ.
    add_column_if_missing(pool, "shows", "cover_copied_at", "TEXT").await?;
    // Listener counts the server takes while an episode is on air (unix ms).
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS show_listener_samples (\
             show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE, \
             at INTEGER NOT NULL, \
             count INTEGER NOT NULL)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_show_listener_samples_show \
         ON show_listener_samples(show_id, at)",
    )
    .execute(pool)
    .await?;
    crate::series::migrate(pool).await?;
    // Co-hosts of a Show and of one episode.
    crate::hosts::migrate(pool).await?;
    // The host's own Instagram account, without '@'.
    add_column_if_missing(pool, "show_templates", "instagram_handle", "TEXT").await?;
    // The Show's Instagram accounts: a JSON list of handles without '@'. The
    // single handle above moves over once and is not written any more; it
    // stays for a rollback.
    add_column_if_missing(pool, "show_templates", "instagram_handles", "TEXT").await?;
    sqlx::query(
        "UPDATE show_templates SET instagram_handles = json_array(instagram_handle) \
         WHERE instagram_handles IS NULL AND COALESCE(instagram_handle, '') != ''",
    )
    .execute(pool)
    .await?;
    // Announcements of an episode: one per (episode, slot, channel).
    // scheduled_at is UTC RFC 3339; anchor_offset_minutes is relative to the
    // episode start.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS announcements (
            id INTEGER PRIMARY KEY,
            show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
            slot TEXT NOT NULL CHECK (slot IN ('pre', 'onair', 'post')),
            channel TEXT NOT NULL DEFAULT 'instagram',
            state TEXT NOT NULL CHECK (state IN ('draft', 'pending_approval', 'scheduled',
                'armed', 'waiting_soundcloud', 'sent', 'failed', 'cancelled', 'rejected')),
            anchor_offset_minutes INTEGER,
            scheduled_at TEXT,
            headline TEXT,
            caption TEXT,
            image_source TEXT NOT NULL DEFAULT 'cover'
                CHECK (image_source IN ('cover', 'upload', 'guest')),
            image_key TEXT,
            layout TEXT NOT NULL DEFAULT 'band' CHECK (layout IN ('band', 'split')),
            collaborator INTEGER NOT NULL DEFAULT 1,
            created_by INTEGER,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            sent_at TEXT,
            permalink TEXT,
            media_id TEXT,
            error TEXT,
            UNIQUE (show_id, slot, channel)
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Set while the scheduler sends the row, so a restart never posts twice.
    add_column_if_missing(pool, "announcements", "send_claimed_at", "TEXT").await?;
    // The host's time before the backend moved the post (approve, unlock,
    // retry); NULL while the post goes out at the host's time.
    add_column_if_missing(pool, "announcements", "requested_at", "TEXT").await?;

    // The Telegram on-air message of an episode (telegram_onair.rs), apart
    // from the Instagram announcements.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS telegram_onair_messages (
            id INTEGER PRIMARY KEY,
            show_id INTEGER NOT NULL UNIQUE REFERENCES shows(id) ON DELETE CASCADE,
            state TEXT NOT NULL CHECK (state IN ('scheduled', 'sent', 'failed', 'cancelled')),
            text TEXT NOT NULL,
            image_source TEXT NOT NULL DEFAULT 'cover'
                CHECK (image_source IN ('cover', 'upload', 'none')),
            image_key TEXT,
            silent INTEGER NOT NULL DEFAULT 0,
            pin INTEGER NOT NULL DEFAULT 1,
            scheduled_at TEXT,
            sent_at TEXT,
            chat_id INTEGER,
            message_id INTEGER,
            permalink TEXT,
            pinned INTEGER NOT NULL DEFAULT 0,
            error TEXT,
            send_claimed_at TEXT,
            created_by INTEGER,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        )
        "#,
    )
    .execute(pool)
    .await?;
    // More collaborators and tagged accounts of a feed post (JSON lists).
    add_column_if_missing(
        pool,
        "announcements",
        "extra_collaborators",
        "TEXT NOT NULL DEFAULT '[]'",
    )
    .await?;
    add_column_if_missing(
        pool,
        "announcements",
        "user_tags",
        "TEXT NOT NULL DEFAULT '[]'",
    )
    .await?;
    // The host chose "Post now" for the pre post.
    add_column_if_missing(
        pool,
        "announcements",
        "send_now",
        "INTEGER NOT NULL DEFAULT 0",
    )
    .await?;

    // Pending submissions for chunked uploads (each file sent separately to stay under 100MB)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS pending_submissions (
            session_id TEXT PRIMARY KEY,
            artist_name TEXT NOT NULL,
            pronouns TEXT NOT NULL,
            track1_name TEXT NOT NULL,
            track2_name TEXT NOT NULL,
            no_voice_message INTEGER NOT NULL DEFAULT 0,
            instagram TEXT,
            soundcloud TEXT,
            bandcamp TEXT,
            spotify TEXT,
            other_social TEXT,
            upcoming_events TEXT,
            mentions TEXT,
            pic_key TEXT,
            pic_cropped_key TEXT,
            pic_overlay_key TEXT,
            track1_key TEXT,
            track2_key TEXT,
            voice_key TEXT,
            track1_original_key TEXT,
            track2_original_key TEXT,
            voice_original_key TEXT,
            track1_conversion_status TEXT DEFAULT 'none',
            track2_conversion_status TEXT DEFAULT 'none',
            voice_conversion_status TEXT DEFAULT 'none',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            expires_at TEXT NOT NULL
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Music description for pending submissions
    add_column_if_missing(pool, "pending_submissions", "music_description", "TEXT").await?;

    // Add original audio key columns for pending submissions if missing
    add_column_if_missing(pool, "pending_submissions", "track1_original_key", "TEXT").await?;
    add_column_if_missing(pool, "pending_submissions", "track2_original_key", "TEXT").await?;
    add_column_if_missing(pool, "pending_submissions", "voice_original_key", "TEXT").await?;

    // Add conversion status columns (none, pending, completed, failed)
    add_column_if_missing(
        pool,
        "pending_submissions",
        "track1_conversion_status",
        "TEXT DEFAULT 'none'",
    )
    .await?;
    add_column_if_missing(
        pool,
        "pending_submissions",
        "track2_conversion_status",
        "TEXT DEFAULT 'none'",
    )
    .await?;
    add_column_if_missing(
        pool,
        "pending_submissions",
        "voice_conversion_status",
        "TEXT DEFAULT 'none'",
    )
    .await?;

    // Clean up expired pending submissions (older than 1 hour)
    sqlx::query("DELETE FROM pending_submissions WHERE expires_at < datetime('now')")
        .execute(pool)
        .await?;

    // Pending recording uploads for chunked uploads (to bypass Cloudflare 100MB limit)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS pending_recording_uploads (
            session_id TEXT PRIMARY KEY,
            show_id INTEGER NOT NULL,
            filename TEXT NOT NULL,
            total_size INTEGER NOT NULL,
            total_chunks INTEGER NOT NULL,
            peaks_json TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            expires_at TEXT NOT NULL,
            FOREIGN KEY (show_id) REFERENCES shows(id) ON DELETE CASCADE
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Pending recording chunks (tracks which chunks have been uploaded)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS pending_recording_chunks (
            session_id TEXT NOT NULL,
            chunk_index INTEGER NOT NULL,
            chunk_key TEXT NOT NULL,
            size_bytes INTEGER NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (session_id, chunk_index),
            FOREIGN KEY (session_id) REFERENCES pending_recording_uploads(session_id) ON DELETE CASCADE
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Clean up expired pending recording uploads
    sqlx::query("DELETE FROM pending_recording_uploads WHERE expires_at < datetime('now')")
        .execute(pool)
        .await?;

    // Pre-recorded sets uploaded for a show series before an episode exists
    // (Book Slot is upload-first). A finished upload has `file_key`; booking
    // or replacing a file consumes the row. `expires_at` is in SQLite
    // datetime format.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS series_uploads (
            session_id TEXT PRIMARY KEY,
            series_id INTEGER NOT NULL REFERENCES show_templates(id) ON DELETE CASCADE,
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            filename TEXT NOT NULL,
            total_chunks INTEGER NOT NULL,
            file_key TEXT,
            duration_secs INTEGER,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            expires_at TEXT NOT NULL
        )
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS series_upload_chunks (
            session_id TEXT NOT NULL REFERENCES series_uploads(session_id) ON DELETE CASCADE,
            chunk_index INTEGER NOT NULL,
            chunk_key TEXT NOT NULL,
            size_bytes INTEGER NOT NULL,
            PRIMARY KEY (session_id, chunk_index)
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Pending file uploads for chunked submit form uploads (to bypass Cloudflare 100MB limit per file)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS pending_file_uploads (
            file_session_id TEXT PRIMARY KEY,
            parent_session_id TEXT NOT NULL,
            field TEXT NOT NULL,
            filename TEXT NOT NULL,
            total_size INTEGER NOT NULL,
            total_chunks INTEGER NOT NULL,
            peaks_json TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            expires_at TEXT NOT NULL,
            FOREIGN KEY (parent_session_id) REFERENCES pending_submissions(session_id) ON DELETE CASCADE
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Add peaks_json columns to pending_submissions for each file type
    add_column_if_missing(pool, "pending_submissions", "peaks_json_track1", "TEXT").await?;
    add_column_if_missing(pool, "pending_submissions", "peaks_json_track2", "TEXT").await?;
    add_column_if_missing(pool, "pending_submissions", "peaks_json_voice", "TEXT").await?;
    // The artist a finalize created, so a second finalize creates none.
    add_column_if_missing(pool, "pending_submissions", "artist_id", "INTEGER").await?;

    // Clean up expired pending file uploads
    sqlx::query("DELETE FROM pending_file_uploads WHERE expires_at < datetime('now')")
        .execute(pool)
        .await?;

    // Recording versions table - tracks each recording session for a show
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS recording_versions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            show_id INTEGER NOT NULL,
            version TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'raw',
            duration_ms INTEGER,
            marker_count INTEGER NOT NULL DEFAULT 0,
            raw_key TEXT,
            markers_key TEXT,
            final_key TEXT,
            error_message TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT,
            finalized_at TEXT,
            FOREIGN KEY (show_id) REFERENCES shows(id) ON DELETE CASCADE,
            UNIQUE (show_id, version)
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Index for efficient lookups by show_id
    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_recording_versions_show_id
        ON recording_versions(show_id)
        "#,
    )
    .execute(pool)
    .await?;

    // Overlay parameter presets (shared across all admin users)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS overlay_presets (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            params TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Typed presets: 'artist' or 'show'
    add_column_if_missing(
        pool,
        "overlay_presets",
        "preset_type",
        "TEXT NOT NULL DEFAULT 'artist'",
    )
    .await?;

    // Migrate user role 'artist' → 'host' (idempotent)
    sqlx::query("UPDATE users SET role = 'host' WHERE role = 'artist'")
        .execute(pool)
        .await?;

    // Key of the auto-published archive MP3 in the shows bucket
    // (`r2_shows_bucket_name`), set on stream-end for every captured broadcast.
    // Lets the API offer a download immediately, without a manual finalize.
    add_column_if_missing(pool, "recording_versions", "archive_key", "TEXT").await?;
    // Ids (JSON) of the parts a host joined into this version; NULL: recorded.
    add_column_if_missing(pool, "recording_versions", "joined_parts", "TEXT").await?;

    // Refreshed Instagram tokens, one row per account (`dev` / `prod`), so a
    // staging refresh never touches the prod token.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS instagram_tokens (
            account TEXT PRIMARY KEY,
            access_token TEXT NOT NULL,
            expires_at TEXT,
            refreshed_at TEXT
        )",
    )
    .execute(pool)
    .await?;

    // Dashboard chalkboard: notes every host and admin can read and write.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS chalkboard_notes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL,
            text TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
        )",
    )
    .execute(pool)
    .await?;

    // Profiles (#1117): one row per user, links in the order of the edit form.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS user_profiles (
            user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
            display_name TEXT,
            about TEXT,
            photo_key TEXT,
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS user_links (
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            platform TEXT NOT NULL,
            value TEXT NOT NULL,
            label TEXT,
            PRIMARY KEY (user_id, position)
        )",
    )
    .execute(pool)
    .await?;
    // Profile fields of the side-column layout; `tags` is a JSON list.
    for column in ["aka", "tagline", "tags", "crew", "city"] {
        add_column_if_missing(pool, "user_profiles", column, "TEXT").await?;
    }

    // Help tours a user opened once, keyed like the app keys them (route name
    // or `<route>:<variant>`): a tour opens by itself only on the first visit,
    // in any browser. An admin deletes a tour's rows to show it again.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS tour_seen (
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            tour_key TEXT NOT NULL,
            seen_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (user_id, tour_key)
        )",
    )
    .execute(pool)
    .await?;

    // Recording editor: one edit per show and file (`source`: 'show' or 'own').
    // `edited_key` is the last good render (default bucket); it stays while a
    // new render runs or fails. `source_key` is the file it was made from, so a
    // new recording makes it stale.
    const RECORDING_EDITS: &str = "(
            show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
            source TEXT NOT NULL DEFAULT 'show',
            edit_json TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'draft',
            error_message TEXT,
            edited_key TEXT,
            source_key TEXT,
            edited_seconds REAL,
            rendered_at TEXT,
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (show_id, source)
        )";
    sqlx::query(&format!(
        "CREATE TABLE IF NOT EXISTS recording_edits {RECORDING_EDITS}"
    ))
    .execute(pool)
    .await?;
    // A table from before the two files is keyed by show only: rebuild it. An
    // old edit was of the own file when the show has one (it came first then).
    let has_source: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('recording_edits') WHERE name = 'source'",
    )
    .fetch_one(pool)
    .await?;
    if has_source == 0 {
        let mut tx = pool.begin().await?;
        sqlx::query(&format!(
            "CREATE TABLE recording_edits_new {RECORDING_EDITS}"
        ))
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO recording_edits_new (show_id, source, edit_json, status, error_message, \
                 edited_key, source_key, edited_seconds, rendered_at, updated_at) \
             SELECT e.show_id, \
                 CASE WHEN s.recording_key IS NOT NULL THEN 'own' ELSE 'show' END, \
                 e.edit_json, e.status, e.error_message, e.edited_key, e.source_key, \
                 e.edited_seconds, e.rendered_at, e.updated_at \
             FROM recording_edits e LEFT JOIN shows s ON s.id = e.show_id",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query("DROP TABLE recording_edits")
            .execute(&mut *tx)
            .await?;
        sqlx::query("ALTER TABLE recording_edits_new RENAME TO recording_edits")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    }
    // Snippets for the post-announcement, per file. They used to sit in the
    // edit; the copy keeps those (once: a row that exists is kept).
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS recording_snippets (
            show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
            source TEXT NOT NULL,
            snippets_json TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (show_id, source)
        )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT OR IGNORE INTO recording_snippets (show_id, source, snippets_json) \
         SELECT show_id, source, json_extract(edit_json, '$.snippets') FROM recording_edits \
         WHERE json_valid(edit_json) AND json_array_length(edit_json, '$.snippets') > 0",
    )
    .execute(pool)
    .await?;
    // A render does not survive a restart; free its lock so Apply works again.
    sqlx::query(
        "UPDATE recording_edits SET status = 'failed', \
             error_message = 'The server restarted during the render. Apply the edit again.' \
         WHERE status = 'rendering'",
    )
    .execute(pool)
    .await?;

    crate::recording_parts::migrate(pool).await?;
    crate::recovery::migrate(pool).await?;
    crate::handlers::calendar::migrate(pool).await?;
    crate::playlists::migrate(pool).await?;
    crate::reruns::migrate(pool).await?;

    tracing::info!("Database migrations completed");
    Ok(())
}

/// Seed the superadmin user if no users exist
pub async fn seed_superadmin(pool: &SqlitePool, config: &Config) -> Result<(), sqlx::Error> {
    // Check if any users exist
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;

    if count == 0 {
        tracing::info!(
            "No users found, seeding superadmin user: {}",
            config.superadmin_username
        );

        sqlx::query(
            "INSERT INTO users (username, password_hash, role) VALUES (?, ?, 'superadmin')",
        )
        .bind(&config.superadmin_username)
        .bind(&config.superadmin_password_hash)
        .execute(pool)
        .await?;

        tracing::info!("Superadmin user created successfully");
    }

    Ok(())
}

/// Username/password for the development-only convenience login.
const DEV_USERNAME: &str = "dev";
const DEV_PASSWORD: &str = "dev";

/// Keep the always-available `dev` login in sync with the environment.
///
/// When `is_dev` is true (from `Config::is_dev()`) this upserts a
/// `dev` / `dev` superadmin on **every** startup, so the account is always usable
/// regardless of any prior password drift (unlike [`seed_superadmin`], which only
/// inserts when the table is empty). Outside development it actively deletes any
/// stray `dev` user — so a production DB cloned from a dev one can never carry the
/// backdoor — making the account strictly dev-only.
pub async fn seed_dev_user(pool: &SqlitePool, is_dev: bool) -> Result<(), sqlx::Error> {
    if !is_dev {
        let stray: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE username = ?")
            .bind(DEV_USERNAME)
            .fetch_optional(pool)
            .await?;
        if let Some(id) = stray {
            // Fail closed: a kept `dev` login would be a backdoor.
            if let UserDeletion::OwnsSeries(series) = delete_user(pool, id).await? {
                return Err(sqlx::Error::Protocol(format!(
                    "stray '{DEV_USERNAME}' user owns the series {series:?}; delete them first"
                )));
            }
            tracing::warn!("Removed stray '{DEV_USERNAME}' user: APP_ENV is not development");
        }
        return Ok(());
    }

    let password_hash = crate::auth::hash_password(DEV_PASSWORD)
        .map_err(|_| sqlx::Error::Protocol("failed to hash dev password".into()))?;

    // Upsert so the dev login is always present and never drifts. Reset the
    // mutable bits a prior session might have changed (role/expiry/forced change).
    sqlx::query(
        "INSERT INTO users (username, password_hash, role) VALUES (?, ?, 'superadmin') \
         ON CONFLICT(username) DO UPDATE SET \
         password_hash = excluded.password_hash, \
         role = 'superadmin', \
         must_change_password = 0, \
         expires_at = NULL",
    )
    .bind(DEV_USERNAME)
    .bind(&password_hash)
    .execute(pool)
    .await?;

    tracing::warn!(
        "DEV MODE: '{DEV_USERNAME}' / '{DEV_PASSWORD}' login is enabled (APP_ENV=development)"
    );
    Ok(())
}

/// What [`delete_user`] did.
#[derive(Debug, PartialEq)]
pub enum UserDeletion {
    Deleted,
    /// Nothing changed: the user owns these series (names). A series has no
    /// other owner, so it would go with the user.
    OwnsSeries(Vec<String>),
}

/// Delete a user in one transaction. Used by the admin delete, the expired
/// account cleanup and the stray dev-user removal.
///
/// A user who owns a series is kept (see [`UserDeletion::OwnsSeries`]).
/// Shows, artists and posts stay; the user is cleared from them. The schema's
/// ON DELETE handles the rest: it removes the user's profile, links,
/// chalkboard notes, co-host seats, recovery rows and series uploads, and
/// clears `added_by` and `users.created_by`. The profile photo in R2
/// (`users/<id>/photo`) stays.
pub async fn delete_user(pool: &SqlitePool, id: i64) -> Result<UserDeletion, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let series: Vec<String> =
        sqlx::query_scalar("SELECT name FROM show_templates WHERE owner_user_id = ? ORDER BY name")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
    if !series.is_empty() {
        return Ok(UserDeletion::OwnsSeries(series));
    }
    for sql in [
        // Foreign keys without ON DELETE: they block the delete.
        "UPDATE shows SET host_user_id = NULL WHERE host_user_id = ?",
        "UPDATE shows SET created_by = NULL WHERE created_by = ?",
        "UPDATE artists SET user_id = NULL WHERE user_id = ?",
        // No foreign key, but they name the user.
        "UPDATE announcements SET created_by = NULL WHERE created_by = ?",
        "UPDATE telegram_onair_messages SET created_by = NULL WHERE created_by = ?",
        // Older databases have `sessions.user_id` without a foreign key.
        "DELETE FROM sessions WHERE user_id = ?",
        "DELETE FROM users WHERE id = ?",
    ] {
        sqlx::query(sql).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(UserDeletion::Deleted)
}

/// Delete every expired account, each in its own transaction, so one user
/// that fails does not keep the others. A user who owns a series is kept.
/// Returns how many were deleted.
pub async fn delete_expired_users(pool: &SqlitePool) -> Result<u64, sqlx::Error> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE expires_at IS NOT NULL AND expires_at < datetime('now')",
    )
    .fetch_all(pool)
    .await?;
    let mut deleted = 0;
    for id in ids {
        match delete_user(pool, id).await {
            Ok(UserDeletion::Deleted) => deleted += 1,
            Ok(UserDeletion::OwnsSeries(series)) => {
                tracing::warn!("Kept expired user {id}: owns the series {series:?}")
            }
            Err(e) => tracing::error!("Failed to delete expired user {id}: {e}"),
        }
    }
    Ok(deleted)
}

// ============================================================================
// Recording Versions CRUD
// ============================================================================

use crate::models::RecordingVersion;

/// Create a new recording version entry. A row without a raw file (its parts
/// could not be joined, see [`fail_recording_join`]) becomes this recording.
pub async fn create_recording_version(
    pool: &SqlitePool,
    show_id: i64,
    version: &str,
    raw_key: &str,
    markers_key: &str,
    marker_count: i64,
) -> Result<RecordingVersion, sqlx::Error> {
    sqlx::query_as::<_, RecordingVersion>(
        r#"
        INSERT INTO recording_versions (show_id, version, raw_key, markers_key, marker_count)
        VALUES (?, ?, ?, ?, ?)
        ON CONFLICT (show_id, version) DO UPDATE SET
            status = 'raw', error_message = NULL, raw_key = excluded.raw_key,
            markers_key = excluded.markers_key, marker_count = excluded.marker_count,
            updated_at = datetime('now')
        WHERE recording_versions.raw_key IS NULL
        RETURNING *
        "#,
    )
    .bind(show_id)
    .bind(version)
    .bind(raw_key)
    .bind(markers_key)
    .bind(marker_count)
    .fetch_one(pool)
    .await
}

/// Note that the parts of a recording could not be joined: a `failed` row
/// without a raw file. Never touches a recording that has one.
pub async fn fail_recording_join(
    pool: &SqlitePool,
    show_id: i64,
    version: &str,
    error_message: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO recording_versions (show_id, version, status, error_message) \
         VALUES (?, ?, 'failed', ?) \
         ON CONFLICT (show_id, version) DO UPDATE SET \
             status = 'failed', error_message = excluded.error_message, \
             updated_at = datetime('now') \
         WHERE recording_versions.raw_key IS NULL",
    )
    .bind(show_id)
    .bind(version)
    .bind(error_message)
    .execute(pool)
    .await?;
    Ok(())
}

/// Get a recording version by show_id and version string
pub async fn get_recording_version(
    pool: &SqlitePool,
    show_id: i64,
    version: &str,
) -> Result<Option<RecordingVersion>, sqlx::Error> {
    sqlx::query_as::<_, RecordingVersion>(
        "SELECT * FROM recording_versions WHERE show_id = ? AND version = ?",
    )
    .bind(show_id)
    .bind(version)
    .fetch_optional(pool)
    .await
}

/// List all recording versions for a show (ordered by created_at descending)
pub async fn list_recording_versions(
    pool: &SqlitePool,
    show_id: i64,
) -> Result<Vec<RecordingVersion>, sqlx::Error> {
    sqlx::query_as::<_, RecordingVersion>(
        "SELECT * FROM recording_versions WHERE show_id = ? ORDER BY created_at DESC",
    )
    .bind(show_id)
    .fetch_all(pool)
    .await
}

/// SQL: which of a show's versions `v` stands for its recording. The newest `id`
/// (`created_at` has 1s resolution), but a failed one never hides an older usable
/// one. Usable means the same as in `recording_edit::part_file`.
const REPORTED_VERSION_ID: &str = "CASE MAX(v.id) \
     WHEN MAX(v.id) FILTER (WHERE v.status = 'failed') \
     THEN COALESCE(MAX(v.id) FILTER (WHERE \
         (v.status = 'finalized' AND v.final_key IS NOT NULL) \
         OR (v.status != 'failed' AND v.archive_key IS NOT NULL)), MAX(v.id)) \
     ELSE MAX(v.id) END";

/// Get the most recent recording made on air for a show, or `None`. It is a
/// `failed` one only when the show has no usable recording.
pub async fn get_latest_recording_version(
    pool: &SqlitePool,
    show_id: i64,
) -> Result<Option<RecordingVersion>, sqlx::Error> {
    sqlx::query_as::<_, RecordingVersion>(&format!(
        "SELECT * FROM recording_versions WHERE id = \
         (SELECT {REPORTED_VERSION_ID} FROM recording_versions v \
          WHERE v.show_id = ? AND v.joined_parts IS NULL)"
    ))
    .bind(show_id)
    .fetch_optional(pool)
    .await
}

/// Latest *finalized* recording version for a show (status `finalized` with a
/// `final_key`), newest first. This is the curated take the SoundCloud upload
/// falls back to when a show has no manually attached `recording_key`.
pub async fn get_latest_finalized_recording_version(
    pool: &SqlitePool,
    show_id: i64,
) -> Result<Option<RecordingVersion>, sqlx::Error> {
    sqlx::query_as::<_, RecordingVersion>(
        "SELECT * FROM recording_versions \
         WHERE show_id = ? AND status = 'finalized' AND final_key IS NOT NULL \
           AND joined_parts IS NULL \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(show_id)
    .fetch_optional(pool)
    .await
}

/// Latest recording version for a show that has a shows-archive MP3
/// (`archive_key`, set on stream-end) and isn't marked `failed`, newest first.
/// Streamed shows stay `raw` with only an `archive_key` (no `final_key`), so this
/// is the SoundCloud source when a show was never manually finalized.
pub async fn get_latest_archived_recording_version(
    pool: &SqlitePool,
    show_id: i64,
) -> Result<Option<RecordingVersion>, sqlx::Error> {
    sqlx::query_as::<_, RecordingVersion>(
        "SELECT * FROM recording_versions \
         WHERE show_id = ? AND archive_key IS NOT NULL AND status != 'failed' \
           AND joined_parts IS NULL \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(show_id)
    .fetch_optional(pool)
    .await
}

/// Map each show to the `status` of its picked recording version, else of the one
/// [`get_latest_recording_version`] returns, in a single query (avoids an N+1 over
/// the shows list). Shows with no recording are absent from the map.
pub async fn latest_recording_status_by_show(
    pool: &SqlitePool,
) -> Result<std::collections::HashMap<i64, String>, sqlx::Error> {
    let rows: Vec<(i64, String)> = sqlx::query_as(&format!(
        "SELECT show_id, status FROM recording_versions \
         WHERE id IN (SELECT COALESCE(s.recording_version_id, {REPORTED_VERSION_ID}) \
                      FROM recording_versions v JOIN shows s ON s.id = v.show_id \
                      WHERE v.joined_parts IS NULL GROUP BY v.show_id)"
    ))
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Record the shows-bucket archive key for a recording version (set on stream-end,
/// so a streamed show is downloadable without a manual finalize).
pub async fn set_recording_archive_key(
    pool: &SqlitePool,
    id: i64,
    archive_key: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE recording_versions SET archive_key = ?, updated_at = datetime('now') WHERE id = ?",
    )
    .bind(archive_key)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Update recording version status
pub async fn update_recording_version_status(
    pool: &SqlitePool,
    id: i64,
    status: &str,
    error_message: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        UPDATE recording_versions
        SET status = ?, error_message = ?, updated_at = datetime('now')
        WHERE id = ?
        "#,
    )
    .bind(status)
    .bind(error_message)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Store the probed duration (ms) on a recording version. Best-effort, called
/// after finalize so the dashboard can render the show length — including for
/// `failed`/short captures, whose length is the whole point of the alert.
pub async fn set_recording_duration(
    pool: &SqlitePool,
    id: i64,
    duration_ms: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        UPDATE recording_versions
        SET duration_ms = ?, updated_at = datetime('now')
        WHERE id = ?
        "#,
    )
    .bind(duration_ms)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Mark a recording version as finalized
pub async fn finalize_recording_version(
    pool: &SqlitePool,
    id: i64,
    final_key: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        UPDATE recording_versions
        SET status = 'finalized', final_key = ?, finalized_at = datetime('now'), updated_at = datetime('now')
        WHERE id = ?
        "#,
    )
    .bind(final_key)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

// ============================================================================
// Artist Sort Order
// ============================================================================

/// Update the sort_order of an artist within a show assignment.
pub async fn set_artist_sort_order(
    pool: &SqlitePool,
    show_id: i64,
    artist_id: i64,
    new_order: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE artist_show_assignments SET sort_order = ? WHERE show_id = ? AND artist_id = ?",
    )
    .bind(new_order)
    .bind(show_id)
    .bind(artist_id)
    .execute(pool)
    .await?;
    Ok(())
}

// ============================================================================
// App Settings (key-value store)
// ============================================================================

/// Get a setting value by key. Returns None if the key doesn't exist.
pub async fn get_setting(pool: &SqlitePool, key: &str) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> = sqlx::query_as("SELECT value FROM app_settings WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|(v,)| v))
}

/// Set a setting value (upsert). Creates the key if it doesn't exist.
pub async fn set_setting(pool: &SqlitePool, key: &str, value: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO app_settings (key, value, updated_at) VALUES (?, ?, datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

/// Check if notifications are enabled. Defaults to true if not set or on DB error.
pub async fn is_notifications_enabled(pool: &SqlitePool) -> bool {
    match get_setting(pool, "notifications_enabled").await {
        Ok(Some(val)) => val != "false",
        _ => true, // fail-open: default to enabled
    }
}

/// Admin switches for the outside services (ticket 1012).
pub const SOUNDCLOUD_ENABLED: &str = "soundcloud_enabled";
pub const INSTAGRAM_ENABLED: &str = "instagram_enabled";
/// Admin switch for the playlists; off also stops AzuraCast.
pub const PLAYLISTS_ENABLED: &str = "playlists_enabled";
/// Admin switch for the Telegram live chat in On Air (ticket 1056).
pub const TELEGRAM_LIVE_CHAT_ENABLED: &str = "telegram_live_chat_enabled";
/// Admin switch for the Telegram on-air message (ticket 1056).
pub const TELEGRAM_ONAIR_ENABLED: &str = "telegram_onair_enabled";

/// Whether the service switch `key` is on. Missing or unreadable means on.
pub async fn is_service_enabled(pool: &SqlitePool, key: &str) -> bool {
    !matches!(get_setting(pool, key).await, Ok(Some(v)) if v == "false")
}

/// Claim a scheduled prerecorded start. Returns true only for the first caller;
/// every later tick, catch-up or restart gets false and must not start or alert.
pub async fn claim_prerecorded_occurrence(
    pool: &SqlitePool,
    show_id: i64,
    scheduled_start_utc: &str,
) -> Result<bool, sqlx::Error> {
    let res = sqlx::query(
        "INSERT OR IGNORE INTO prerecorded_occurrences (show_id, scheduled_start_utc, status) \
         VALUES (?, ?, 'claimed')",
    )
    .bind(show_id)
    .bind(scheduled_start_utc)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Record the automatic outcome of a claimed occurrence ('started' or 'missed').
pub async fn finish_prerecorded_occurrence(
    pool: &SqlitePool,
    show_id: i64,
    scheduled_start_utc: &str,
    status: &str,
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE prerecorded_occurrences SET status = ?, reason = ?, updated_at = datetime('now') \
         WHERE show_id = ? AND scheduled_start_utc = ?",
    )
    .bind(status)
    .bind(reason)
    .bind(show_id)
    .bind(scheduled_start_utc)
    .execute(pool)
    .await?;
    Ok(())
}

/// Drop a claim after a transient failure (not a refusal), so a later tick may
/// try again. Only an unfinished claim is removed.
pub async fn release_prerecorded_occurrence(
    pool: &SqlitePool,
    show_id: i64,
    scheduled_start_utc: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM prerecorded_occurrences \
         WHERE show_id = ? AND scheduled_start_utc = ? AND status = 'claimed'",
    )
    .bind(show_id)
    .bind(scheduled_start_utc)
    .execute(pool)
    .await?;
    Ok(())
}

/// Status of a scheduled prerecorded start ('claimed', 'started', 'missed').
pub async fn prerecorded_occurrence_status(
    pool: &SqlitePool,
    show_id: i64,
    scheduled_start_utc: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT status FROM prerecorded_occurrences \
         WHERE show_id = ? AND scheduled_start_utc = ?",
    )
    .bind(show_id)
    .bind(scheduled_start_utc)
    .fetch_optional(pool)
    .await
}

/// Record an operator's manual retry of a missed occurrence. Returns the
/// retry attempt ID if the occurrence was missed (so this start is a retry),
/// else None. `status` stays 'missed'.
pub async fn record_prerecorded_retry(
    pool: &SqlitePool,
    show_id: i64,
    scheduled_start_utc: &str,
    username: &str,
) -> Result<Option<i64>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let res = sqlx::query(
        "UPDATE prerecorded_occurrences \
         SET manual_retries = manual_retries + 1, updated_at = datetime('now') \
         WHERE show_id = ? AND scheduled_start_utc = ? AND status = 'missed'",
    )
    .bind(show_id)
    .bind(scheduled_start_utc)
    .execute(&mut *tx)
    .await?;
    if res.rows_affected() == 0 {
        return Ok(None);
    }
    let id = sqlx::query(
        "INSERT INTO prerecorded_retries (show_id, scheduled_start_utc, retried_by) \
         VALUES (?, ?, ?)",
    )
    .bind(show_id)
    .bind(scheduled_start_utc)
    .bind(username)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    tx.commit().await?;
    Ok(Some(id))
}

/// Store the result of one retry attempt ('started', 'skipped: …' or 'failed: …').
pub async fn finish_prerecorded_retry(
    pool: &SqlitePool,
    retry_id: i64,
    result: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE prerecorded_retries SET result = ?, finished_at = datetime('now') WHERE id = ?",
    )
    .bind(result)
    .bind(retry_id)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn occurrence(pool: &SqlitePool) -> (String, Option<String>, i64) {
        sqlx::query_as(
            "SELECT status, reason, manual_retries \
             FROM prerecorded_occurrences WHERE show_id = 7 AND scheduled_start_utc = 'S'",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    /// (retried_by, result) per retry attempt, oldest first.
    async fn retries(pool: &SqlitePool) -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT retried_by, result FROM prerecorded_retries \
             WHERE show_id = 7 AND scheduled_start_utc = 'S' ORDER BY id",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    async fn missed_occurrence(pool: &SqlitePool) {
        assert!(claim_prerecorded_occurrence(pool, 7, "S").await.unwrap());
        finish_prerecorded_occurrence(pool, 7, "S", "missed", Some("producer_busy: live"))
            .await
            .unwrap();
    }

    /// B1.1.6 scenario: live producer busy → scheduled start refused → API
    /// restart → later ticks inside the window never start or alert again →
    /// an authorized manual retry is recorded as a retry, not as playback.
    #[tokio::test]
    async fn refused_occurrence_stays_consumed_and_retry_is_recorded() {
        let pool = mem_db().await;
        missed_occurrence(&pool).await;
        // A refusal is not released: that is what keeps the claim consumed.
        release_prerecorded_occurrence(&pool, 7, "S").await.unwrap();

        // "Restart": migrations run again on the same database.
        run_migrations(&pool).await.unwrap();
        for _ in 0..3 {
            assert!(
                !claim_prerecorded_occurrence(&pool, 7, "S").await.unwrap(),
                "a later tick must not start or alert again"
            );
        }

        let retry = record_prerecorded_retry(&pool, 7, "S", "admin")
            .await
            .unwrap()
            .expect("a missed occurrence accepts a retry");
        finish_prerecorded_retry(&pool, retry, "started")
            .await
            .unwrap();
        let (status, reason, count) = occurrence(&pool).await;
        assert_eq!(
            status, "missed",
            "missed playback is never recorded as played"
        );
        assert_eq!(reason.as_deref(), Some("producer_busy: live"));
        assert_eq!(count, 1);
        assert_eq!(
            retries(&pool).await,
            vec![("admin".to_string(), "started".to_string())]
        );
    }

    /// Review finding: two concurrent retries must each keep their own
    /// operator and result, whatever order they finish in.
    #[tokio::test]
    async fn concurrent_retries_keep_operator_and_result_paired() {
        for a_finishes_last in [true, false] {
            let pool = mem_db().await;
            missed_occurrence(&pool).await;

            // A registers and wins the show claim; B registers and loses it.
            let a = record_prerecorded_retry(&pool, 7, "S", "host-A")
                .await
                .unwrap()
                .unwrap();
            let b = record_prerecorded_retry(&pool, 7, "S", "admin-B")
                .await
                .unwrap()
                .unwrap();
            let finish_a = finish_prerecorded_retry(&pool, a, "started");
            let finish_b = finish_prerecorded_retry(&pool, b, "skipped: already started elsewhere");
            if a_finishes_last {
                finish_b.await.unwrap();
                finish_a.await.unwrap();
            } else {
                finish_a.await.unwrap();
                finish_b.await.unwrap();
            }

            let (status, _, count) = occurrence(&pool).await;
            assert_eq!(status, "missed");
            assert_eq!(count, 2);
            assert_eq!(
                retries(&pool).await,
                vec![
                    ("host-A".to_string(), "started".to_string()),
                    (
                        "admin-B".to_string(),
                        "skipped: already started elsewhere".to_string()
                    ),
                ],
                "a_finishes_last={a_finishes_last}"
            );
        }
    }

    #[tokio::test]
    async fn transient_failure_releases_the_claim() {
        let pool = mem_db().await;
        assert!(claim_prerecorded_occurrence(&pool, 7, "S").await.unwrap());
        release_prerecorded_occurrence(&pool, 7, "S").await.unwrap();
        assert!(claim_prerecorded_occurrence(&pool, 7, "S").await.unwrap());
    }

    #[tokio::test]
    async fn manual_start_of_a_normal_show_is_not_a_retry() {
        let pool = mem_db().await;
        assert!(record_prerecorded_retry(&pool, 7, "S", "host")
            .await
            .unwrap()
            .is_none());
        assert!(claim_prerecorded_occurrence(&pool, 7, "S").await.unwrap());
        finish_prerecorded_occurrence(&pool, 7, "S", "started", None)
            .await
            .unwrap();
        assert!(record_prerecorded_retry(&pool, 7, "S", "host")
            .await
            .unwrap()
            .is_none());
    }

    async fn mem_db() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        run_migrations(&pool).await.unwrap();
        pool
    }

    async fn insert_user(pool: &SqlitePool, username: &str) -> i64 {
        sqlx::query("INSERT INTO users (username, password_hash, role) VALUES (?, 'x', 'host')")
            .bind(username)
            .execute(pool)
            .await
            .unwrap()
            .last_insert_rowid()
    }

    async fn count_user(pool: &SqlitePool, username: &str) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE username = ?")
            .bind(username)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    /// In development the `dev` login is created (and re-created idempotently on
    /// every startup) as a superadmin.
    #[tokio::test]
    async fn seed_dev_user_creates_dev_login_in_development() {
        let pool = mem_db().await;
        seed_dev_user(&pool, true).await.unwrap();
        assert_eq!(count_user(&pool, DEV_USERNAME).await, 1);

        let role: String = sqlx::query_scalar("SELECT role FROM users WHERE username = ?")
            .bind(DEV_USERNAME)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(role, "superadmin");

        // Idempotent: a second run does not duplicate the account.
        seed_dev_user(&pool, true).await.unwrap();
        assert_eq!(count_user(&pool, DEV_USERNAME).await, 1);
    }

    /// Outside development the `dev` login is actively removed — so a prod DB
    /// cloned from a dev one can never carry the backdoor.
    #[tokio::test]
    async fn seed_dev_user_removes_dev_login_outside_development() {
        let pool = mem_db().await;
        insert_user(&pool, DEV_USERNAME).await; // simulate a stray dev account
        assert_eq!(count_user(&pool, DEV_USERNAME).await, 1);

        seed_dev_user(&pool, false).await.unwrap();
        assert_eq!(count_user(&pool, DEV_USERNAME).await, 0);

        // Idempotent when already absent.
        seed_dev_user(&pool, false).await.unwrap();
        assert_eq!(count_user(&pool, DEV_USERNAME).await, 0);
    }

    /// A stray `dev` user who owns a series stops the start instead of
    /// staying as a login or taking the series with it.
    #[tokio::test]
    async fn seed_dev_user_refuses_a_dev_login_that_owns_a_series() {
        let pool = mem_db().await;
        let dev = insert_user(&pool, DEV_USERNAME).await;
        insert_template(&pool, dev, "Late Night").await;

        assert!(seed_dev_user(&pool, false).await.is_err());
        assert_eq!(count_user(&pool, DEV_USERNAME).await, 1);
    }

    /// A foreign key to `users` without ON DELETE blocks `delete_user` unless
    /// `delete_user` clears it. A new one must be added there.
    #[tokio::test]
    async fn delete_user_clears_every_foreign_key_without_on_delete() {
        let pool = mem_db().await;
        let blocking: Vec<(String, String)> = sqlx::query_as(
            "SELECT m.name, f.\"from\" FROM sqlite_master m, pragma_foreign_key_list(m.name) f \
             WHERE m.type = 'table' AND f.\"table\" = 'users' AND f.on_delete = 'NO ACTION' \
             ORDER BY 1, 2",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let cleared = [
            ("artists", "user_id"),
            ("shows", "created_by"),
            ("shows", "host_user_id"),
        ]
        .map(|(t, c)| (t.to_string(), c.to_string()));
        assert_eq!(blocking, cleared);
    }

    async fn insert_template(pool: &SqlitePool, owner: i64, name: &str) -> i64 {
        sqlx::query("INSERT INTO show_templates (owner_user_id, name) VALUES (?, ?)")
            .bind(owner)
            .bind(name)
            .execute(pool)
            .await
            .unwrap()
            .last_insert_rowid()
    }

    /// The show_templates table is created by the migrations and lists are
    /// scoped to the owning user — the contract the handlers rely on.
    #[tokio::test]
    async fn show_templates_are_owner_scoped() {
        let pool = mem_db().await;
        let alice = insert_user(&pool, "alice").await;
        let bob = insert_user(&pool, "bob").await;
        insert_template(&pool, alice, "Alice Weekly").await;
        insert_template(&pool, alice, "Alice Special").await;
        insert_template(&pool, bob, "Bob Show").await;

        let alice_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM show_templates WHERE owner_user_id = ?")
                .bind(alice)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(alice_count, 2);

        let bob_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM show_templates WHERE owner_user_id = ?")
                .bind(bob)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(bob_count, 1);
    }

    /// Owner-scoped delete: a user cannot delete another user's template.
    #[tokio::test]
    async fn delete_template_is_owner_scoped() {
        let pool = mem_db().await;
        let alice = insert_user(&pool, "alice").await;
        let bob = insert_user(&pool, "bob").await;
        let alice_tpl = insert_template(&pool, alice, "Alice Weekly").await;

        // Bob's delete touches nothing.
        let bob_attempt =
            sqlx::query("DELETE FROM show_templates WHERE id = ? AND owner_user_id = ?")
                .bind(alice_tpl)
                .bind(bob)
                .execute(&pool)
                .await
                .unwrap();
        assert_eq!(bob_attempt.rows_affected(), 0);

        // Owner can delete.
        let alice_attempt =
            sqlx::query("DELETE FROM show_templates WHERE id = ? AND owner_user_id = ?")
                .bind(alice_tpl)
                .bind(alice)
                .execute(&pool)
                .await
                .unwrap();
        assert_eq!(alice_attempt.rows_affected(), 1);
    }

    /// Creating a show from a template only resolves the cover for templates the
    /// caller owns — mirrors the lookup in `api_create_show`.
    #[tokio::test]
    async fn template_cover_lookup_requires_ownership() {
        let pool = mem_db().await;
        let alice = insert_user(&pool, "alice").await;
        let bob = insert_user(&pool, "bob").await;
        let tpl = insert_template(&pool, alice, "Alice Weekly").await;
        sqlx::query("UPDATE show_templates SET cover_key = ? WHERE id = ?")
            .bind("templates/1/cover.png")
            .bind(tpl)
            .execute(&pool)
            .await
            .unwrap();

        let owner_row: Option<(Option<String>,)> = sqlx::query_as(
            "SELECT cover_key FROM show_templates WHERE id = ? AND owner_user_id = ?",
        )
        .bind(tpl)
        .bind(alice)
        .fetch_optional(&pool)
        .await
        .unwrap();
        assert_eq!(
            owner_row,
            Some((Some("templates/1/cover.png".to_string()),))
        );

        let other_row: Option<(Option<String>,)> = sqlx::query_as(
            "SELECT cover_key FROM show_templates WHERE id = ? AND owner_user_id = ?",
        )
        .bind(tpl)
        .bind(bob)
        .fetch_optional(&pool)
        .await
        .unwrap();
        assert!(other_row.is_none());
    }

    async fn insert_show(pool: &SqlitePool, title: &str) -> i64 {
        sqlx::query("INSERT INTO shows (title, date) VALUES (?, '2026-01-01')")
            .bind(title)
            .execute(pool)
            .await
            .unwrap()
            .last_insert_rowid()
    }

    async fn insert_recording_version(
        pool: &SqlitePool,
        show_id: i64,
        version: &str,
        status: &str,
        final_key: Option<&str>,
    ) {
        sqlx::query(
            "INSERT INTO recording_versions (show_id, version, status, final_key) VALUES (?, ?, ?, ?)",
        )
        .bind(show_id)
        .bind(version)
        .bind(status)
        .bind(final_key)
        .execute(pool)
        .await
        .unwrap();
    }

    /// The SoundCloud fallback picks the newest *finalized* take with a `final_key`,
    /// skipping raw/failed versions and finalized rows that never got a file.
    #[tokio::test]
    async fn latest_finalized_recording_version_skips_non_finalized() {
        let pool = mem_db().await;
        let show = insert_show(&pool, "Live Show").await;

        insert_recording_version(&pool, show, "v1", "raw", None).await;
        insert_recording_version(&pool, show, "v2", "finalized", Some("shows/1/v2.mp3")).await;
        insert_recording_version(&pool, show, "v3", "finalized", Some("shows/1/v3.mp3")).await;
        // A newer raw take must not shadow the finalized one.
        insert_recording_version(&pool, show, "v4", "raw", None).await;
        // A finalized row without a file is not a valid source.
        insert_recording_version(&pool, show, "v5", "finalized", None).await;

        let picked = get_latest_finalized_recording_version(&pool, show)
            .await
            .unwrap()
            .expect("a finalized version with a final_key exists");
        assert_eq!(picked.version, "v3");
        assert_eq!(picked.final_key.as_deref(), Some("shows/1/v3.mp3"));
    }

    /// A show whose only takes are raw has no SoundCloud-eligible recording.
    #[tokio::test]
    async fn latest_finalized_recording_version_none_when_only_raw() {
        let pool = mem_db().await;
        let show = insert_show(&pool, "Unfinalized Show").await;
        insert_recording_version(&pool, show, "v1", "raw", None).await;

        assert!(get_latest_finalized_recording_version(&pool, show)
            .await
            .unwrap()
            .is_none());
    }

    async fn insert_archived_version(pool: &SqlitePool, show_id: i64, version: &str, status: &str) {
        sqlx::query(
            "INSERT INTO recording_versions (show_id, version, status, archive_key) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(show_id)
        .bind(version)
        .bind(status)
        .bind(format!("shows/{show_id}/{version}.mp3"))
        .execute(pool)
        .await
        .unwrap();
    }

    /// Streamed shows keep only an `archive_key` (status `raw`); the archive
    /// fallback picks the newest such take and ignores `failed` ones.
    #[tokio::test]
    async fn latest_archived_recording_version_prefers_newest_non_failed() {
        let pool = mem_db().await;
        let show = insert_show(&pool, "Streamed Show").await;

        insert_archived_version(&pool, show, "v1", "raw").await;
        insert_archived_version(&pool, show, "v2", "raw").await; // newest good → wins
        insert_archived_version(&pool, show, "v3", "failed").await; // newer but failed → ignored

        let picked = get_latest_archived_recording_version(&pool, show)
            .await
            .unwrap()
            .expect("an archived take exists");
        assert_eq!(picked.version, "v2");
        assert_eq!(picked.archive_key, Some(format!("shows/{show}/v2.mp3")));

        // A show whose only take is raw-without-archive has no archived source.
        let other = insert_show(&pool, "No Archive").await;
        insert_recording_version(&pool, other, "v1", "raw", None).await;
        assert!(get_latest_archived_recording_version(&pool, other)
            .await
            .unwrap()
            .is_none());
    }
}

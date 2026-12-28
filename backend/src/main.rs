mod ai;
mod announcement_image;
mod announcement_send;
mod announcements;
mod audio;
mod auth;
mod chat_bridge;
mod config;
mod db;
mod error;
mod handlers;
mod hosts;
mod image_overlay;
mod instagram;
mod metrics;
mod models;
mod pdf;
mod playlists;
mod recording;
mod recording_edit;
mod recording_finalizer;
mod recording_parts;
mod recovery;
mod recovery_mail;
mod reruns;
mod scheduler;
mod series;
mod soundcloud;
mod storage;
mod stream_bridge;
mod stream_metrics;
mod studio_log;
mod telegram;
mod telegram_notify;
mod telegram_onair;
mod thumbs;
mod video;

#[cfg(test)]
mod announcements_tests;
#[cfg(test)]
mod api_tests;
#[cfg(test)]
mod booking_tests;
#[cfg(test)]
mod broadcast_tests;
#[cfg(test)]
mod fake_instagram;
#[cfg(test)]
mod fake_r2;
#[cfg(test)]
mod fake_telegram;
#[cfg(test)]
mod hosts_tests;
#[cfg(test)]
mod playlists_tests;
#[cfg(test)]
mod recording_tests;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod reruns_tests;
#[cfg(test)]
mod scheduler_tests;
#[cfg(test)]
mod series_tests;
#[cfg(test)]
mod stream_system_tests;
#[cfg(test)]
mod submit_download_tests;

use axum::{
    extract::{DefaultBodyLimit, Query, State, WebSocketUpgrade},
    http::HeaderMap,
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Router,
};
use sqlx::sqlite::SqlitePoolOptions;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

pub use config::Config;
pub use error::{AppError, Result};

use recording::SharedRecordingManager;
use stream_bridge::SharedStreamState;

/// Tracks pending cover regeneration requests with debounce
pub type CoverDebounceMap = Arc<RwLock<HashMap<i64, tokio::time::Instant>>>;

/// Tracks pending show update notifications with debounce (show_id -> task handle)
pub type PendingShowNotifications =
    Arc<tokio::sync::Mutex<HashMap<i64, tokio::task::JoinHandle<()>>>>;

/// Active Telegram edit sessions keyed by chat_id (only one edit at a time per chat)
pub type TelegramEditSessions = Arc<tokio::sync::Mutex<HashMap<i64, models::TelegramEditSession>>>;

pub struct AppState {
    pub recovery_mail: recovery_mail::RecoveryMailer,
    pub recovery_controls: handlers::recovery::RecoveryControls,
    pub db: sqlx::SqlitePool,
    pub config: Config,
    pub s3_client: aws_sdk_s3::Client,
    pub stream_state: SharedStreamState,
    /// Soundchecks (`/ws/stream?test=true`) run here, apart from the on-air
    /// stream, so a soundcheck never stops a show.
    pub soundcheck_state: SharedStreamState,
    /// Cached Icecast listener/quality telemetry, refreshed by the metrics
    /// poller (`stream_metrics`) and served at `GET /api/stream/metrics`.
    pub stream_metrics: stream_metrics::SharedStreamMetrics,
    /// Recording session manager for show recordings
    pub recording_manager: SharedRecordingManager,
    /// When live recordings are finalized: the grace wait after a dropped
    /// stream and every running finalize. See `recording_finalizer`.
    pub recording_finalizer: Arc<recording_finalizer::Finalizer>,
    /// Debounce tracker for show cover regeneration (show_id -> last_request_time)
    pub cover_debounce: CoverDebounceMap,
    /// Cached default cover image (4 black tiles with UN/HEARD branding)
    pub default_cover: tokio::sync::OnceCell<Vec<u8>>,
    /// Telegram bot instance (None if TELEGRAM_BOT_TOKEN not set)
    pub telegram_bot: Option<teloxide::Bot>,
    /// Pending show update notifications (debounced to avoid spam)
    pub pending_show_notifications: PendingShowNotifications,
    /// Active Telegram edit sessions (chat_id -> session)
    pub telegram_edit_sessions: TelegramEditSessions,
    /// Live-chat bridge hub: Telegram discussion group ⇄ panel WS (#278)
    pub chat_hub: Arc<chat_bridge::ChatHub>,
    /// Running and failed waveform jobs of the recording editor, by show.
    pub peaks_jobs: recording_edit::PeaksJobs,
    /// When each user's app last checked in: who is online on the Hosts card.
    pub last_seen: handlers::hosts::LastSeen,
    /// What plays when no show is live, see `playlists`.
    pub playlists: playlists::Playlists,
}

// Stream handler wrappers that extract stream_state from AppState
async fn stream_ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    Query(query): Query<handlers::stream_ws::StreamQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    handlers::stream_ws::stream_ws_handler(
        ws,
        State(state.clone()),
        State(state.stream_state.clone()),
        Query(query),
        headers,
    )
    .await
}

/// The public on-air signal, and what plays when no show is live.
#[derive(serde::Serialize)]
struct PublicStatus {
    #[serde(flatten)]
    stream: stream_bridge::StreamStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    playlist: Option<playlists::PublicPlaylist>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_show: Option<playlists::NextShow>,
}

async fn stream_status_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let stream = state.stream_state.lock().await.get_status();
    let (playlist, next_show) = playlists::public(&state, stream.active);
    axum::Json(PublicStatus {
        stream,
        playlist,
        next_show,
    })
}

/// Latest cached Icecast listener/quality telemetry (#177). Read-only snapshot;
/// the poller refreshes the cache in the background.
async fn stream_metrics_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let metrics = state.stream_metrics.read().await.clone();
    axum::Json(metrics)
}

/// Prometheus text-format metrics (#178). Exposes backend-internal recording/
/// upload durability counters plus live stream/recording state and the cached
/// Icecast snapshot. Unauthenticated by design — scraped only over the box's
/// loopback by the local Prometheus; never expose this port publicly.
async fn metrics_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let snapshot = state.stream_metrics.read().await.clone();
    let stream_active = state.stream_state.lock().await.is_active();
    let recording_active = state.recording_manager.lock().await.is_recording();
    let body = metrics::render(
        &snapshot,
        &metrics::Gauges {
            stream_active,
            recording_active,
        },
        chrono::Utc::now().timestamp_millis(),
    );
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
}

async fn stream_stop_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    handlers::stream_ws::stream_stop(
        State(state.clone()),
        State(state.stream_state.clone()),
        headers,
    )
    .await
}

// Recording handler wrappers that extract recording_manager from AppState
async fn recording_start_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: axum::Json<handlers::recording::StartRecordingRequest>,
) -> Result<impl IntoResponse> {
    handlers::recording::start_recording(
        State(state.clone()),
        State(state.recording_manager.clone()),
        State(state.stream_state.clone()),
        headers,
        body,
    )
    .await
}

async fn recording_status_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    handlers::recording::recording_status(State(state.recording_manager.clone())).await
}

async fn recording_marker_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: axum::Json<handlers::recording::AddMarkerRequest>,
) -> Result<impl IntoResponse> {
    handlers::recording::add_marker(
        State(state.clone()),
        State(state.recording_manager.clone()),
        headers,
        body,
    )
    .await
}

async fn recording_stop_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    handlers::recording::stop_recording(
        State(state.clone()),
        State(state.recording_manager.clone()),
        State(state.stream_state.clone()),
        headers,
    )
    .await
}

async fn list_recording_versions_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    path: axum::extract::Path<i64>,
) -> Result<impl IntoResponse> {
    handlers::recording::list_recording_versions(State(state), headers, path).await
}

async fn reexport_recording_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    path: axum::extract::Path<i64>,
    body: Option<axum::Json<handlers::recording::ReexportRequest>>,
) -> Result<impl IntoResponse> {
    handlers::recording::reexport_recording_to_archive(State(state), headers, path, body).await
}

// Recording finalize WebSocket handler wrapper
async fn recording_finalize_ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    query: Query<handlers::recording::FinalizeQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    handlers::recording::finalize_ws_handler(ws, State(state), query, headers).await
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Load environment variables
    dotenvy::dotenv().ok();

    // Initialize tracing
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info,tower_http=debug".into()),
        ))
        .with(tracing_subscriber::fmt::layer())
        .init();

    // Load config
    let config = Config::from_env()?;
    tracing::info!(
        "Instagram account for announcements: {}",
        config.instagram_account
    );

    // Initialize database
    let db = SqlitePoolOptions::new()
        .max_connections(5)
        .connect(&config.database_url)
        .await?;

    // Run migrations
    db::run_migrations(&db).await?;

    // Seed superadmin if no users exist
    db::seed_superadmin(&db, &config).await?;

    // Keep the dev-only `dev` login in sync: created in development, removed
    // otherwise (see `seed_dev_user`).
    db::seed_dev_user(&db, config.is_dev()).await?;

    // Initialize S3 client for R2 (avoid aws-config to reduce dependencies/compile time).
    // Client construction (incl. the R2 checksum-behavior fix) lives in storage.rs
    // so it's shared with integration tests.
    let s3_client = storage::build_s3_client(&config);

    // Ensure a lifecycle rule auto-aborts stale incomplete multipart uploads,
    // so interrupted recording uploads don't accumulate storage cost.
    storage::ensure_multipart_abort_lifecycle(&s3_client, &config.r2_bucket_name).await;

    // Initialize stream state
    let stream_state = stream_bridge::new_shared_state();

    // Initialize recording manager (temp files in ./data/recordings-temp)
    let recording_temp_dir = std::path::PathBuf::from("./data/recordings-temp");
    let recording_manager = recording::new_shared_manager(recording_temp_dir);

    // Initialize cover regeneration debounce tracker
    let cover_debounce = Arc::new(RwLock::new(HashMap::new()));

    // Initialize Telegram bot (only when enabled and configured).
    // `telegram_enabled` is the master kill-switch (default off): when the bot is
    // inactive we leave `telegram_bot` as `None`, which no-ops the long-polling
    // dispatcher and every send site — the single choke point for the whole
    // integration.
    let telegram_bot = if config::telegram_bot_active(
        config.telegram_enabled,
        config.telegram_bot_token.is_some(),
    ) {
        let token = config
            .telegram_bot_token
            .as_ref()
            .expect("active implies a configured token");
        tracing::info!(
            chat_id = ?config.telegram_admin_chat_id,
            topic_id = ?config.telegram_topic_id,
            "Telegram bot configured"
        );
        Some(teloxide::Bot::new(token))
    } else {
        tracing::info!("Telegram bot disabled (set TELEGRAM_ENABLED=true to enable)");
        None
    };

    // Initialize pending show notifications tracker (for debouncing)
    let pending_show_notifications = Arc::new(tokio::sync::Mutex::new(HashMap::new()));

    // Initialize Telegram edit sessions tracker
    let telegram_edit_sessions: TelegramEditSessions =
        Arc::new(tokio::sync::Mutex::new(HashMap::new()));

    let state = Arc::new(AppState {
        recovery_mail: recovery_mail::RecoveryMailer::from_env()?,
        recovery_controls: handlers::recovery::RecoveryControls::from_env()?,
        db,
        config: config.clone(),
        s3_client,
        stream_state,
        soundcheck_state: stream_bridge::new_shared_state(),
        stream_metrics: stream_metrics::new_shared(),
        recording_manager,
        recording_finalizer: Arc::default(),
        cover_debounce,
        default_cover: tokio::sync::OnceCell::new(),
        telegram_bot,
        pending_show_notifications,
        telegram_edit_sessions,
        chat_hub: Arc::new(chat_bridge::ChatHub::new()),
        peaks_jobs: Default::default(),
        last_seen: Default::default(),
        playlists: Default::default(),
    });

    // One-shot admin subcommands: run against the same config/db/R2 as the server,
    // then exit before any background tasks or the listener start. Invoked locally
    // on the box (e.g. `docker exec unheard-api ./unheard-backend reexport-archive 18`),
    // so they carry no HTTP auth. No args → fall through and serve normally.
    let cli_args: Vec<String> = std::env::args().collect();
    if let Some(subcommand) = cli_args.get(1) {
        match subcommand.as_str() {
            "reexport-archive" => {
                let show_id: i64 = cli_args
                    .get(2)
                    .and_then(|s| s.parse().ok())
                    .expect("usage: unheard-backend reexport-archive <show_id> [version]");
                let version = cli_args.get(3).cloned();
                match handlers::recording::reexport_to_archive(&state, show_id, version).await {
                    Ok(r) => {
                        println!(
                            "re-exported show {} (version {}) -> {}",
                            r.show_id, r.version, r.archive_key
                        );
                        return Ok(());
                    }
                    Err(e) => {
                        eprintln!("re-export failed: {}", e);
                        std::process::exit(1);
                    }
                }
            }
            other => {
                eprintln!("unknown subcommand: {}", other);
                std::process::exit(2);
            }
        }
    }

    // Pre-generate and upload default cover to S3 at startup
    {
        let state_clone = state.clone();
        tokio::spawn(async move {
            if let Err(e) = handlers::api::ensure_default_cover_exists(&state_clone).await {
                tracing::warn!("Failed to generate default cover at startup: {}", e);
            }
            if let Err(e) = handlers::api::mark_copied_covers(&state_clone).await {
                tracing::warn!("Failed to mark copied episode covers at startup: {}", e);
            }
        });
    }

    // Build CORS layer (permissive for same-origin setup)
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    // Build router
    // Admin SPA static files with fallback for SPA routing
    let admin_spa =
        ServeDir::new("static/admin").not_found_service(ServeFile::new("static/admin/index.html"));

    let app = Router::new()
        // Admin SPA assets (JS, CSS, etc.) - must come before catch-all
        .nest_service("/assets", ServeDir::new("static/admin/assets"))
        // Static assets (brand)
        .nest_service("/assets/brand", ServeDir::new("assets/brand"))
        // Health check
        .route("/health", get(handlers::health_check))
        // Chunked upload API (multi-request, stays under Cloudflare 100MB limit)
        .route(
            "/api/submit/init",
            post(handlers::submit_chunked::submit_init),
        )
        .route(
            "/api/submit/file/:session_id",
            post(handlers::submit_chunked::submit_file),
        )
        // Chunked file upload endpoints (for individual files >100MB)
        .route(
            "/api/submit/file-chunk/init/:session_id",
            post(handlers::submit_chunked::submit_file_chunk_init),
        )
        .route(
            "/api/submit/file-chunk/:session_id",
            post(handlers::submit_chunked::submit_file_chunk),
        )
        .route(
            "/api/submit/file-chunk/finalize/:session_id",
            post(handlers::submit_chunked::submit_file_chunk_finalize),
        )
        .route(
            "/api/submit/finalize/:session_id",
            post(handlers::submit_chunked::submit_finalize),
        )
        // JSON API for admin SPA
        .route("/api/auth/login", post(handlers::api::api_login))
        .route("/api/auth/logout", post(handlers::api::api_logout))
        .route("/api/auth/me", get(handlers::api::api_me))
        .route(
            "/api/auth/change-password",
            post(handlers::api::api_change_password),
        )
        .route(
            "/api/auth/set-initial-password",
            post(handlers::api::api_set_initial_password),
        )
        .merge(handlers::recovery::routes())
        .merge(handlers::calendar::routes())
        // Artist flow — my show
        .route("/api/my-show", get(handlers::api::api_my_show))
        .route(
            "/api/my-show/upload",
            post(handlers::api::api_my_show_upload),
        )
        .route(
            "/api/my-show/upload/init",
            post(handlers::api::api_my_show_upload_init),
        )
        .route(
            "/api/my-show/upload/chunk/:session_id",
            post(handlers::api::api_my_show_upload_chunk),
        )
        .route(
            "/api/my-show/upload/finalize/:session_id",
            post(handlers::api::api_my_show_upload_finalize),
        )
        .route(
            "/api/my-show/confirm",
            post(handlers::api::api_my_show_confirm),
        )
        .route(
            "/api/my-show/go-live",
            post(handlers::api::api_my_show_go_live),
        )
        .route(
            "/api/my-show/upload",
            axum::routing::delete(handlers::api::api_my_show_delete_upload),
        )
        .route("/api/artists", get(handlers::api::api_artists_list))
        .route("/api/artists/:id", get(handlers::api::api_artist_detail))
        .route(
            "/api/artists/:id",
            axum::routing::delete(handlers::api::api_delete_artist),
        )
        .route(
            "/api/artists/:id/details",
            axum::routing::put(handlers::api::api_update_artist_details),
        )
        .route(
            "/api/artists/:id/generate-bio",
            post(handlers::api::api_generate_artist_bio),
        )
        .route(
            "/api/artists/:id/generate-videos",
            post(handlers::api::api_generate_artist_videos),
        )
        .route(
            "/api/artists/:id/generate-instagram-caption",
            post(handlers::api::api_generate_instagram_caption),
        )
        .route(
            "/api/artists/:id/instagram-caption",
            axum::routing::put(handlers::api::api_update_instagram_caption),
        )
        .route(
            "/api/artists/:id/instagram",
            post(handlers::api::api_post_artist_to_instagram),
        )
        .route(
            "/api/artists/:id/telegram-preview",
            post(handlers::api::api_send_artist_telegram_preview),
        )
        .route(
            "/api/artists/:id/picture",
            axum::routing::put(handlers::api::api_update_artist_picture),
        )
        .route(
            "/api/artists/:id/audio",
            axum::routing::put(handlers::api::api_update_artist_audio),
        )
        // Artist overlay gallery (list, save, set active)
        .route(
            "/api/artists/:id/image-proxy",
            get(handlers::api::api_artist_image_proxy),
        )
        .route(
            "/api/artists/:id/overlays",
            get(handlers::api::api_list_artist_overlays),
        )
        .route(
            "/api/artists/:id/overlays",
            post(handlers::api::api_save_artist_overlay),
        )
        .route(
            "/api/artists/:id/overlays/active",
            axum::routing::put(handlers::api::api_set_active_overlay),
        )
        .route(
            "/api/artists/:id/active-preset",
            axum::routing::put(handlers::api::api_set_artist_active_preset),
        )
        // Overlay parameter presets (CRUD)
        .route(
            "/api/overlay-presets",
            get(handlers::api::api_list_overlay_presets),
        )
        .route(
            "/api/overlay-presets",
            post(handlers::api::api_create_overlay_preset),
        )
        .route(
            "/api/overlay-presets/:id",
            axum::routing::put(handlers::api::api_update_overlay_preset),
        )
        .route(
            "/api/overlay-presets/:id",
            axum::routing::delete(handlers::api::api_delete_overlay_preset),
        )
        .route(
            "/api/artists/:id/shows",
            post(handlers::api::api_assign_artist_to_show),
        )
        .route(
            "/api/artists/:id/shows/:show_id",
            axum::routing::delete(handlers::api::api_unassign_artist_from_show),
        )
        .route("/api/shows", get(handlers::api::api_shows_list))
        .route("/api/shows", post(handlers::api::api_create_show))
        // Show templates (per-user reusable name + cover + description)
        .route(
            "/api/show-templates",
            get(handlers::api::api_list_show_templates)
                .post(handlers::api::api_create_show_template),
        )
        .route(
            "/api/show-templates/:id/cover",
            post(handlers::api::api_upload_template_cover),
        )
        // Show series (the host flow's "Shows"), scoped to their owner
        .route(
            "/api/series",
            get(handlers::series::api_list_series).post(handlers::series::api_create_series),
        )
        .route(
            "/api/series/:slug",
            get(handlers::series::api_get_series)
                .put(handlers::series::api_update_series)
                .delete(handlers::series::api_delete_series),
        )
        // Co-hosts of a Show and of one episode; the host accounts to add
        .route("/api/hosts", get(handlers::hosts::api_list_hosts))
        .route(
            "/api/instagram-handles",
            get(handlers::hosts::api_list_instagram_handles),
        )
        .route(
            "/api/series/:slug/instagram",
            axum::routing::put(handlers::series::api_set_series_instagram),
        )
        .route(
            "/api/series/:slug/hosts",
            post(handlers::hosts::api_add_series_host),
        )
        .route(
            "/api/series/:slug/hosts/:user_id",
            axum::routing::delete(handlers::hosts::api_remove_series_host),
        )
        .route(
            "/api/series/:slug/owner",
            axum::routing::put(handlers::hosts::api_set_series_owner),
        )
        .route(
            "/api/shows/:id/hosts",
            post(handlers::hosts::api_add_episode_host),
        )
        .route(
            "/api/shows/:id/hosts/:user_id",
            axum::routing::delete(handlers::hosts::api_remove_episode_host),
        )
        // Host Dashboard: all hosts' upcoming episodes
        .route(
            "/api/upcoming-episodes",
            get(handlers::series::api_upcoming_episodes),
        )
        // Host Dashboard: all hosts' past episodes and all Shows
        .route(
            "/api/past-episodes",
            get(handlers::series::api_past_episodes),
        )
        .route(
            "/api/series-overview",
            get(handlers::series::api_series_overview),
        )
        // Host Dashboard: the hosts' and admins' chalkboard
        .route(
            "/api/chalkboard",
            get(handlers::chalkboard::api_list_chalkboard)
                .post(handlers::chalkboard::api_add_chalkboard_note),
        )
        // Profiles (#1117): own profile and photo, other hosts' read-only
        .route(
            "/api/profile",
            get(handlers::profile::api_get_profile).put(handlers::profile::api_save_profile),
        )
        .route(
            "/api/profile/photo",
            post(handlers::profile::api_upload_photo).delete(handlers::profile::api_remove_photo),
        )
        .route(
            "/api/profiles/:username",
            get(handlers::profile::api_get_user_profile),
        )
        // Booking: slots, upload-first sets, episodes (owner or admin)
        .route(
            "/api/series/:slug/slots",
            get(handlers::booking::api_series_slots),
        )
        .route(
            "/api/series/:slug/proposals",
            get(handlers::booking::api_series_proposals),
        )
        .route("/api/booked-times", get(handlers::api::api_booked_times))
        .route(
            "/api/shows/:id/reruns",
            get(handlers::reruns::api_episode_reruns).post(handlers::reruns::api_add_rerun),
        )
        .route(
            "/api/shows/:id/reruns/:rid",
            put(handlers::reruns::api_change_rerun).delete(handlers::reruns::api_remove_rerun),
        )
        .route("/api/reruns", get(handlers::reruns::api_week_reruns))
        .route(
            "/api/reruns/candidates",
            get(handlers::reruns::api_rerun_candidates),
        )
        .route(
            "/api/series/:slug/episodes",
            post(handlers::booking::api_book_episode),
        )
        .route(
            "/api/series/:slug/upload/init",
            post(handlers::booking::api_series_upload_init),
        )
        .route(
            "/api/series/:slug/upload/chunk/:session_id",
            post(handlers::booking::api_series_upload_chunk),
        )
        .route(
            "/api/series/:slug/upload/finalize/:session_id",
            post(handlers::booking::api_series_upload_finalize),
        )
        .route(
            "/api/shows/:id/prerecorded",
            axum::routing::put(handlers::booking::api_replace_prerecorded),
        )
        .route(
            "/api/shows/:id/booking",
            axum::routing::delete(handlers::booking::api_cancel_booking),
        )
        // Note: distinct literal (not /api/shows/overview) to avoid a matchit
        // 0.7 static-vs-:id sibling conflict with the route below.
        .route(
            "/api/shows-overview",
            get(handlers::api::api_shows_overview),
        )
        .route("/api/shows/:id", get(handlers::api::api_show_detail))
        .route(
            "/api/shows/:id/announcements",
            get(handlers::announcements::api_list_announcements),
        )
        .route(
            "/api/shows/:id/announcements/slots",
            get(handlers::announcements::api_announcement_slots),
        )
        .route(
            "/api/shows/:id/announcements/meta",
            get(handlers::announcements::api_announcement_meta),
        )
        .route(
            "/api/shows/:id/announcements/status",
            get(handlers::announcements::api_announcement_status),
        )
        .route(
            "/api/shows/:id/announcements/uploads",
            post(handlers::announcements::api_upload_announcement_image),
        )
        .route(
            "/api/shows/:id/announcements/:slot",
            axum::routing::put(handlers::announcements::api_put_announcement)
                .delete(handlers::announcements::api_cancel_announcement),
        )
        .route(
            "/api/shows/:id/telegram/onair",
            get(telegram_onair::api_get_onair_message)
                .put(telegram_onair::api_put_onair_message)
                .delete(telegram_onair::api_cancel_onair_message),
        )
        .route(
            "/api/shows/:id/image-proxy",
            get(handlers::api::api_show_image_proxy),
        )
        .route(
            "/api/shows/:id/announcements/:slot/time",
            axum::routing::put(handlers::announcements::api_book_announcement_time),
        )
        .route(
            "/api/shows/:id/announcements/:slot/preview.jpg",
            get(announcement_image::api_announcement_preview),
        )
        .route(
            "/api/shows/:id/announcements/:slot/image.jpg",
            get(announcement_image::api_announcement_image),
        )
        // Small copies of stored images (signed links, see thumbs.rs)
        .route("/api/img", get(thumbs::api_image))
        .route(
            "/api/shows/:id/overlays",
            get(handlers::api::api_list_show_overlays),
        )
        .route(
            "/api/shows/:id/with-artists",
            get(handlers::api::api_show_with_artists),
        )
        .route(
            "/api/shows/:id",
            axum::routing::put(handlers::api::api_update_show),
        )
        .route(
            "/api/shows/:id",
            axum::routing::delete(handlers::api::api_delete_show),
        )
        .route(
            "/api/shows/:id/studio-log",
            axum::routing::put(studio_log::api_save_studio_log),
        )
        .route(
            "/api/shows/:id/active-preset",
            axum::routing::put(handlers::api::api_set_show_active_preset),
        )
        .route(
            "/api/shows/:id/artists",
            post(handlers::api::api_show_assign_artist),
        )
        .route(
            "/api/shows/:id/artists/:artist_id",
            axum::routing::delete(handlers::api::api_show_unassign_artist),
        )
        .route(
            "/api/shows/:id/host",
            post(handlers::api::api_show_assign_host).delete(handlers::api::api_show_unassign_host),
        )
        .route(
            "/api/shows/:id/regenerate-bio",
            post(handlers::api::api_regenerate_show_bio),
        )
        .route(
            "/api/shows/:id/upload-recording",
            post(handlers::api::api_upload_show_recording),
        )
        // Chunked recording upload (for large files > 100MB to bypass Cloudflare limit)
        .route(
            "/api/shows/:id/upload-recording/init",
            post(handlers::upload_recording_chunked::init_recording_upload),
        )
        .route(
            "/api/shows/:id/upload-recording/chunk/:session_id",
            post(handlers::upload_recording_chunked::upload_recording_chunk),
        )
        .route(
            "/api/shows/:id/upload-recording/finalize/:session_id",
            post(handlers::upload_recording_chunked::finalize_recording_upload),
        )
        .route(
            "/api/shows/:id/regenerate-cover",
            post(handlers::api::api_regenerate_show_cover),
        )
        .route(
            "/api/shows/:id/upload-cover",
            post(handlers::api::api_upload_show_cover),
        )
        .route(
            "/api/shows/:id/recording",
            axum::routing::delete(handlers::api::api_delete_show_recording),
        )
        // Recording editor: cut and volume; renders a new mp3
        .route(
            "/api/shows/:id/recording/edit",
            get(recording_edit::api_get_recording_edit).put(recording_edit::api_put_recording_edit),
        )
        .route(
            "/api/shows/:id/recording/snippets",
            axum::routing::put(recording_edit::api_put_recording_snippets),
        )
        .route(
            "/api/shows/:id/recording/edit/apply",
            post(recording_edit::api_apply_recording_edit),
        )
        .route(
            "/api/shows/:id/recording/peaks",
            get(recording_edit::api_get_recording_peaks),
        )
        .route(
            "/api/shows/:id/recording/source",
            axum::routing::put(recording_edit::api_put_recording_source),
        )
        .route(
            "/api/shows/:id/recording/parts",
            get(recording_parts::api_get_parts),
        )
        .route(
            "/api/shows/:id/recording/parts/use",
            post(recording_parts::api_use_parts),
        )
        .route(
            "/api/shows/:id/recording/parts/:part/audio",
            get(recording_parts::api_get_part_audio),
        )
        .route(
            "/api/shows/:id/instagram",
            post(handlers::api::api_post_show_to_instagram),
        )
        .route(
            "/api/shows/:id/telegram-preview",
            post(handlers::api::api_send_telegram_preview),
        )
        .route(
            "/api/shows/:id/soundcloud/upload",
            post(handlers::api::api_upload_to_soundcloud),
        )
        .route(
            "/api/shows/:id/soundcloud/privacy",
            post(handlers::api::api_set_soundcloud_privacy),
        )
        .route(
            "/api/shows/:id/soundcloud/track",
            get(handlers::api::api_soundcloud_track)
                .put(handlers::api::api_update_soundcloud_track),
        )
        .route(
            "/api/shows/:id/soundcloud/artwork",
            post(handlers::api::api_soundcloud_artwork),
        )
        .route(
            "/api/soundcloud/status",
            get(handlers::api::api_soundcloud_status),
        )
        .route(
            "/api/soundcloud/check",
            get(handlers::api::api_soundcloud_check),
        )
        .route(
            "/api/soundcloud/auth",
            get(handlers::api::api_soundcloud_auth),
        )
        .route(
            "/api/soundcloud/callback",
            get(handlers::api::api_soundcloud_callback),
        )
        .route(
            "/api/soundcloud/disconnect",
            post(handlers::api::api_soundcloud_disconnect),
        )
        .route("/api/users", get(handlers::api::api_users_list))
        .route("/api/users", post(handlers::api::api_create_user))
        // Guest accounts (date-restricted) — creatable by any show creator.
        .route("/api/guests", post(handlers::api::api_create_guest))
        .route(
            "/api/users/:id",
            axum::routing::put(handlers::api::api_update_user),
        )
        .route(
            "/api/users/:id",
            axum::routing::delete(handlers::api::api_delete_user),
        )
        .route(
            "/api/users/:id/reset-password",
            post(handlers::api::api_reset_password),
        ) // Settings API (notification toggle)
        .route(
            "/api/admin/announcements",
            get(handlers::announcements::api_admin_list_announcements),
        )
        .route(
            "/api/admin/announcements/:id/approve",
            post(handlers::announcements::api_admin_approve_announcement),
        )
        .route(
            "/api/admin/announcements/:id/reject",
            post(handlers::announcements::api_admin_reject_announcement),
        )
        .route(
            "/api/admin/announcements/:id/retry",
            post(handlers::announcements::api_admin_retry_announcement),
        )
        .route(
            "/api/admin/instagram/status",
            get(handlers::announcements::api_admin_instagram_status),
        )
        .route(
            "/api/settings/announcements",
            get(handlers::announcements::api_get_announcement_settings)
                .put(handlers::announcements::api_put_announcement_settings),
        )
        .route(
            "/api/settings/notifications",
            get(handlers::settings::get_notifications).put(handlers::settings::set_notifications),
        )
        .route(
            "/api/settings/services",
            get(handlers::settings::get_services).put(handlers::settings::set_services),
        )
        .route(
            "/api/settings/tours",
            get(handlers::settings::get_tour_texts).put(handlers::settings::set_tour_texts),
        )
        .route(
            "/api/settings/tours/seen/:key",
            axum::routing::delete(handlers::settings::reset_tour_seen),
        )
        .route(
            "/api/tours/seen",
            get(handlers::settings::get_tours_seen).post(handlers::settings::mark_tours_seen),
        )
        .route(
            "/api/settings/welcome",
            get(handlers::settings::get_welcome_text).put(handlers::settings::set_welcome_text),
        ) // Download routes (needed by SPA)
        .route(
            "/artists/:id/download",
            get(handlers::download::download_artist),
        )
        .route(
            "/artists/:id/download/audio",
            get(handlers::download::download_artist_audio),
        )
        .route(
            "/artists/:id/download/images",
            get(handlers::download::download_artist_images),
        )
        .route(
            "/artists/:id/download/pdf",
            get(handlers::download::download_artist_pdf),
        )
        .route(
            "/shows/:id/download/:package",
            get(handlers::download::download_show_package),
        )
        // Stream WebSocket and API
        .route("/ws/stream", get(stream_ws_handler))
        .route("/ws/chat", get(handlers::chat_ws::chat_ws_handler))
        .route("/api/stream/status", get(stream_status_handler))
        .route("/api/stream/metrics", get(stream_metrics_handler))
        // Playlists when no show is live
        .route(
            "/api/playlists",
            get(handlers::playlists::list).post(handlers::playlists::create),
        )
        .route("/api/playlists/skip", post(handlers::playlists::skip))
        .route(
            "/api/playlists/settings",
            get(handlers::playlists::settings).put(handlers::playlists::update_settings),
        )
        .route(
            "/api/playlists/:id",
            put(handlers::playlists::update).delete(handlers::playlists::delete),
        )
        .route(
            "/api/playlists/:id/order",
            put(handlers::playlists::set_order),
        )
        .route(
            "/api/playlists/:id/tracks",
            get(handlers::playlists::tracks).post(handlers::playlists::upload_track),
        )
        .route(
            "/api/playlists/:id/tracks/:track",
            axum::routing::delete(handlers::playlists::delete_track),
        )
        .route("/api/library/tracks", get(handlers::playlists::library))
        .route(
            "/api/library/tracks/by-sha256/:sha",
            get(handlers::playlists::library_by_sha256),
        )
        .route(
            "/api/library/tracks/:id",
            axum::routing::delete(handlers::playlists::delete_library_track),
        )
        .route(
            "/api/playlists/:id/library-tracks",
            post(handlers::playlists::add_from_library),
        )
        .route(
            "/api/playlists/:id/links",
            post(handlers::playlists::add_link),
        )
        .route(
            "/api/playlists/:id/links/order",
            put(handlers::playlists::order_links),
        )
        .route(
            "/api/playlists/:id/links/:link",
            axum::routing::delete(handlers::playlists::delete_link),
        )
        .route(
            "/api/playlists/:id/variants",
            post(handlers::playlists::add_variant),
        )
        .route(
            "/api/playlist-variants/:id",
            put(handlers::playlists::rename_variant).delete(handlers::playlists::delete_variant),
        )
        .route(
            "/api/playlist-variants/:id/tracks",
            put(handlers::playlists::variant_tracks),
        )
        .route(
            "/api/playlist-tracks/:track/audio",
            get(handlers::playlists::audio),
        )
        .route("/api/playlist-slots", post(handlers::playlists::add_slot))
        .route(
            "/api/playlist-slots/:id",
            put(handlers::playlists::update_slot).delete(handlers::playlists::delete_slot),
        )
        .route(
            "/api/playlist-slots/:id/share",
            post(handlers::playlists::share),
        )
        .route("/metrics", get(metrics_handler))
        .route("/api/stream/stop", post(stream_stop_handler))
        // Recording API for show recording with timecoded track markers
        .route("/api/recording/start", post(recording_start_handler))
        .route("/api/recording/status", get(recording_status_handler))
        .route("/api/recording/marker", post(recording_marker_handler))
        .route("/api/recording/stop", post(recording_stop_handler))
        .route(
            "/api/shows/:id/recordings",
            get(list_recording_versions_handler),
        )
        .route(
            "/api/shows/:id/recordings/reexport",
            post(reexport_recording_handler),
        )
        // Recording finalize WebSocket for merging tracks with progress
        .route("/ws/recording/finalize", get(recording_finalize_ws_handler))
        // Admin SPA fallback - serves index.html for client-side routing
        .fallback_service(admin_spa)
        .layer(DefaultBodyLimit::max(config.max_request_body_bytes()))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state.clone());

    // Spawn background task to clean up expired user accounts. Runs daily so
    // date-restricted guests are removed promptly once their show date passes.
    let cleanup_db = state.db.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(24 * 60 * 60)); // 1 day
        loop {
            interval.tick().await;
            tracing::info!("Running expired user cleanup...");
            match db::delete_expired_users(&cleanup_db).await {
                Ok(deleted) => {
                    if deleted > 0 {
                        tracing::info!("Cleaned up {} expired user accounts", deleted);
                    }
                }
                Err(e) => tracing::error!("Failed to clean up expired users: {}", e),
            }
        }
    });

    // Refresh the long-lived Instagram tokens weekly (first tick at boot; an
    // account refreshed in the last day is skipped).
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(std::time::Duration::from_secs(7 * 24 * 60 * 60));
            loop {
                interval.tick().await;
                instagram::refresh_tokens(&state).await;
            }
        });
    }

    // Recover recordings that a restart or failed finalize left on disk: join
    // and upload `*.segs/` segment dirs, and upload `recording_*.webm` files,
    // when they have no `recording_versions` row (the daily cleanup never
    // deletes them). Idempotent; only touches files present at boot, never the
    // live session's, so it's safe to run concurrently with startup.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let dir = std::path::PathBuf::from("./data/recordings-temp");
            handlers::recording::recover_orphaned_recordings(&state, &dir).await;
        });
    }

    // Spawn background task to clean up stale temp files older than ~1 day.
    // Runs daily (first tick at boot). Recording artifacts (`recording_*` and
    // `*.segs/`) are never deleted here: they may hold the only copy of an
    // unverified show, so the boot tick cannot race orphan recovery. Watch disk
    // use until verified cleanup (B3.3.1) exists.
    tokio::spawn(async move {
        let dir = std::path::PathBuf::from("./data/recordings-temp");
        let max_age = std::time::Duration::from_secs(24 * 60 * 60);
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(24 * 60 * 60));
        loop {
            interval.tick().await;
            match storage::cleanup_stale_files(&dir, max_age).await {
                Ok(0) => {}
                Ok(n) => tracing::info!("Recording temp cleanup removed {n} stale entr(y/ies)"),
                Err(e) => tracing::error!("Recording temp cleanup failed: {e}"),
            }
        }
    });

    // Spawn the recording dead-man's-switch: alert (once) if a finished live show
    // produced no recording. Checks every 5 minutes; self-guards via the
    // `recording_alert_sent_at` column.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(5 * 60));
            loop {
                interval.tick().await;
                if state.telegram_bot.is_none() {
                    continue;
                }
                scheduler::check_missing_recordings(state.clone(), chrono::Utc::now()).await;
            }
        });
    }

    // Spawn the pre-recorded show auto-start scheduler: fires go-live once a
    // confirmed pre-recorded show reaches its scheduled start, so it doesn't
    // depend on an admin having the waiting-room page open (issue #240). Runs
    // every 30s; self-guards via the `prerecorded_started_at` column. It also
    // notes the episode on air, for booking over idle shows.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
            loop {
                interval.tick().await;
                scheduler::check_prerecorded_show_start(state.clone(), chrono::Utc::now()).await;
                handlers::api::note_on_air(&state, chrono::Utc::now()).await;
                reruns::tick(&state, chrono::Utc::now()).await;
            }
        });
    }

    // Send due Instagram announcements (feed posts, missed on-air stories)
    // and set post times once a SoundCloud track is public.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                interval.tick().await;
                announcement_send::check_due_announcements(&state, chrono::Utc::now()).await;
                telegram_onair::tick(&state, chrono::Utc::now()).await;
            }
        });
    }

    // Notice tracks made public on soundcloud.com, so their booked
    // post-announcements can go out.
    {
        let state = state.clone();
        tokio::spawn(async move {
            match soundcloud::repair_private_links(&state).await {
                Ok(fixed) if !fixed.is_empty() => {
                    tracing::info!(?fixed, "SoundCloud: stored secret links of private tracks")
                }
                Ok(_) => {}
                Err(e) => tracing::error!("SoundCloud private link repair failed: {e}"),
            }
            let every = soundcloud::PUBLIC_CHECK_EVERY.to_std().expect("positive");
            let mut interval = tokio::time::interval(every);
            loop {
                interval.tick().await;
                if let Err(e) = soundcloud::sync_public_tracks(&state).await {
                    tracing::error!("SoundCloud public track check failed: {e}");
                }
            }
        });
    }

    // Spawn the Icecast listener/quality telemetry poller (#177). No-op if no
    // status URL is configured (or derivable from icecast_url).
    stream_metrics::spawn_poller(state.clone());
    playlists::load_switch(&state, "./data/azuracast.switch".into()).await;
    playlists::spawn_poller(state.clone());

    let addr = format!("{}:{}", config.host, config.port);
    tracing::info!("Starting server on {}", addr);

    // Spawn Telegram bot (long-polling, runs alongside HTTP server)
    tokio::spawn(telegram::run(state.clone()));

    // Spawn scheduled show preview task (sends Telegram preview at 19:00 Berlin time)
    {
        let state = state.clone();
        tokio::spawn(async move {
            use chrono::Timelike;

            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            let mut last_check_date = String::new();

            loop {
                interval.tick().await;

                // Only run if Telegram is configured
                if state.telegram_bot.is_none() {
                    continue;
                }

                let berlin_now = chrono::Utc::now().with_timezone(&chrono_tz::Europe::Berlin);

                // Trigger during the first 5 minutes of 19:00 (19:00-19:04) Berlin time
                if berlin_now.hour() != 19 || berlin_now.minute() >= 5 {
                    continue;
                }

                let today = berlin_now.format("%Y-%m-%d").to_string();

                // Only run once per day (skip if already processed today)
                if today == last_check_date {
                    continue;
                }

                // Mark as processed BEFORE running to prevent double-execution
                last_check_date = today.clone();

                tracing::info!("Show preview scheduler: checking for shows on {today}");

                // Find shows today with covers that haven't been previewed today
                let shows: Vec<crate::models::Show> = match sqlx::query_as(
                    "SELECT * FROM shows WHERE date = ? AND cover_generated_at IS NOT NULL \
                     AND (telegram_preview_sent_at IS NULL OR telegram_preview_sent_at < ?)",
                )
                .bind(&today)
                .bind(format!("{today}T00:00:00"))
                .fetch_all(&state.db)
                .await
                {
                    Ok(shows) => shows,
                    Err(e) => {
                        tracing::error!("Show preview scheduler DB query failed: {e}");
                        continue;
                    }
                };

                for show in &shows {
                    tracing::info!(
                        "Sending scheduled Telegram preview for show {} ('{}')",
                        show.id,
                        show.title
                    );
                    if let Err(e) =
                        crate::telegram_notify::send_show_instagram_preview(&state, show.id).await
                    {
                        tracing::warn!(
                            "Scheduled Telegram preview failed for show {}: {e}",
                            show.id
                        );
                    }
                }
            }
        });
    }

    // Spawn artist preview scheduler (sends Telegram artist previews at 16:00 Berlin time)
    {
        let state = state.clone();
        tokio::spawn(async move {
            use chrono::Timelike;

            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            let mut last_check_date = String::new();

            loop {
                interval.tick().await;

                // Only run if Telegram is configured
                if state.telegram_bot.is_none() {
                    continue;
                }

                let berlin_now = chrono::Utc::now().with_timezone(&chrono_tz::Europe::Berlin);

                // Trigger during the first 5 minutes of the configured hour (default 16:00-16:04) Berlin time
                if berlin_now.hour() != state.config.telegram_artist_preview_hour
                    || berlin_now.minute() >= 5
                {
                    continue;
                }

                let today = berlin_now.format("%Y-%m-%d").to_string();

                // Only run once per day (skip if already processed today)
                if today == last_check_date {
                    continue;
                }

                // Mark as processed BEFORE running to prevent double-execution
                last_check_date = today.clone();

                tracing::info!("Artist preview scheduler: running daily check for {today}");
                scheduler::check_artist_preview_schedule(state.clone()).await;
            }
        });
    }

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;

    Ok(())
}

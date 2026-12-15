//! WebSocket handler for audio streaming.

use crate::auth::get_current_user;
use crate::handlers::recording::LiveFinalize;
use crate::recording_finalizer::FINALIZE_GRACE;
use crate::stream_bridge::{SharedStreamState, StreamError};
use crate::{AppState, Result};
use axum::extract::ws::{close_code, CloseFrame, Message, WebSocket};
use axum::{
    extract::{Query, State, WebSocketUpgrade},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
pub struct StreamQuery {
    /// If true, forcefully take over an existing stream
    #[serde(default)]
    pub force: bool,
    /// Show being broadcast. When present, recording auto-starts for this show
    /// on go-live (no separate frontend call) and finalizes when the stream ends.
    pub show_id: Option<i64>,
    /// Rehearsal mode: push to the private `/test` Icecast mount instead of
    /// `/live`. No recording, no Telegram, and excluded from the public on-air
    /// signal — the broadcaster can hear exactly what listeners would, privately,
    /// before going live. Requires `ICECAST_TEST_URL` to be configured.
    #[serde(default)]
    pub test: bool,
    /// "Record this show". False streams `show_id` without recording it.
    /// The browser re-sends it on every reconnect. Default true.
    #[serde(default = "record_by_default")]
    pub record: bool,
    /// The browser's WebM stream this connection continues after a drop. Its
    /// first binary frame re-sends that stream's header for the new producer.
    pub resume: Option<String>,
}

fn record_by_default() -> bool {
    true
}

/// Inter-chunk cadence gap above which a chunk counts as "late" (#277).
/// The browser's MediaRecorder emits every 250 ms. Note this measures the
/// receive cadence as seen by this task — network stall AND server-side
/// processing (relay write / lock contention) both widen it — so treat it
/// as "delivery fell behind", not as a pure network metric.
const LATE_CHUNK_GAP: std::time::Duration = std::time::Duration::from_millis(1000);

/// Sent when a connection's first audio chunk does not arrive in time.
pub(crate) const NO_AUDIO_ERROR: &str =
    "error: No audio arrived from your browser. Check your audio input, then go live again.";

/// WebSocket upgrade handler for streaming.
///
/// Authentication is done via session cookie.
/// If another user is streaming, the connection is rejected unless `?force=true`.
pub async fn stream_ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    State(stream_state): State<SharedStreamState>,
    Query(query): Query<StreamQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Response> {
    // Extract session token from cookie header
    let token = headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|cookies| {
            cookies.split(';').find_map(|cookie| {
                cookie
                    .trim()
                    .strip_prefix("session=")
                    .map(|token| token.to_string())
            })
        });

    // Authenticate user
    let user = get_current_user(&state, token.as_deref()).await;
    let user = match user {
        Some(u) => u,
        None => {
            return Ok((StatusCode::UNAUTHORIZED, "Not authenticated").into_response());
        }
    };

    let username = user.username.clone();

    crate::auth::authorize_broadcast(&state.db, &user, query.show_id, query.test).await?;

    // A soundcheck has its own slot, so it never stops a show on air.
    let stream_state = if query.test {
        state.soundcheck_state.clone()
    } else {
        stream_state
    };

    // Check if someone else is streaming
    {
        let stream = stream_state.lock().await;
        if stream.is_active() {
            if let Some(ref current_user) = stream.current_user {
                if current_user != &username
                    && (!query.force || !crate::auth::can_control_stream(&user, Some(current_user)))
                {
                    return Ok((
                        StatusCode::CONFLICT,
                        format!("Stream already active by user '{}'", current_user),
                    )
                        .into_response());
                }
            }
        }
    }

    // Which browser a host streams with: logged at the start, to see which
    // versions are in use and to explain a stream that does not work.
    let browser = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .chars()
        .take(200)
        .collect::<String>();

    // Upgrade to WebSocket
    Ok(ws.on_upgrade(move |socket| {
        handle_stream_socket(socket, state, stream_state, username, query, browser)
    }))
}

/// A live producer dropped: finalize its show's recording after
/// [`FINALIZE_GRACE`] unless a producer goes live first, so a reconnect
/// resumes the same archive.
async fn defer_finalize(state: &Arc<AppState>) {
    let active_show = state.recording_manager.lock().await.current_show_id();
    if let Some(sid) = active_show {
        tracing::info!(
            "Stream for show {} dropped; deferring finalize for {}s in case of reconnect",
            sid,
            FINALIZE_GRACE.as_secs()
        );
        state
            .recording_finalizer
            .schedule(LiveFinalize::new(state), sid);
    }
}

/// The live episode ended (End Episode, or a drop after its end time): from
/// now on it counts as ended, also before its scheduled end. `recorded` says whether the
/// broadcast was recorded.
async fn note_episode_ended(state: &AppState, show_id: i64, recorded: bool) {
    let result = sqlx::query("UPDATE shows SET live_ended_at = ?, live_recorded = ? WHERE id = ?")
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(recorded)
        .bind(show_id)
        .execute(&state.db)
        .await;
    if let Err(e) = result {
        tracing::error!("Failed to save the end of show {}: {}", show_id, e);
    }
}

/// Another show went live over this one: it ends now, unless it ended before.
async fn note_episode_replaced(state: &AppState, show_id: i64) {
    let result =
        sqlx::query("UPDATE shows SET live_ended_at = COALESCE(live_ended_at, ?) WHERE id = ?")
            .bind(chrono::Utc::now().to_rfc3339())
            .bind(show_id)
            .execute(&state.db)
            .await;
    if let Err(e) = result {
        tracing::error!("Failed to save the end of replaced show {}: {}", show_id, e);
    }
}

/// The episode goes live again: it is no longer ended.
async fn reopen_episode(state: &AppState, show_id: i64) {
    let result = sqlx::query(
        "UPDATE shows SET live_ended_at = NULL, live_recorded = NULL \
         WHERE id = ? AND live_ended_at IS NOT NULL",
    )
    .bind(show_id)
    .execute(&state.db)
    .await;
    if let Err(e) = result {
        tracing::error!("Failed to reopen show {}: {}", show_id, e);
    }
}

/// Whether the episode's scheduled end has passed. An end that can't be
/// computed counts as not reached yet.
async fn past_scheduled_end(state: &AppState, show_id: i64) -> bool {
    #[derive(sqlx::FromRow)]
    struct Schedule {
        date: String,
        start_time: Option<String>,
        end_time: Option<String>,
        rhythm_end: Option<String>,
    }
    let row: Option<Schedule> = sqlx::query_as(
        "SELECT s.date, s.start_time, s.end_time, t.end_time AS rhythm_end \
         FROM shows s LEFT JOIN show_templates t ON t.id = s.template_id WHERE s.id = ?",
    )
    .bind(show_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or_else(|e| {
        tracing::error!("Failed to read the end time of show {}: {}", show_id, e);
        None
    });
    row.and_then(|s| {
        crate::series::episode_end_utc(
            &s.date,
            s.start_time.as_deref(),
            s.end_time.as_deref(),
            s.rhythm_end.as_deref(),
        )
    })
    .is_some_and(|end| end <= chrono::Utc::now())
}

/// Stop the stream this connection started as `generation`, unless a
/// reconnect or takeover has replaced it. Returns true when it was replaced:
/// that stream and its recording then belong to the newer connection.
async fn stop_own_stream(stream_state: &SharedStreamState, generation: u64) -> bool {
    let mut stream = stream_state.lock().await;
    if stream.is_superseded(generation) {
        return true;
    }
    if let Err(e) = stream.stop_stream().await {
        tracing::error!("Failed to stop stream: {}", e);
    }
    false
}

/// Handle the WebSocket connection for streaming.
///
/// `show_id` (when present) drives automatic recording: it starts when the
/// stream goes live and is finalized when the stream truly ends. A transient
/// disconnect defers finalize for a grace period so a reconnect resumes the
/// same archive rather than fragmenting it. With `record` false the show
/// streams without a recording.
async fn handle_stream_socket(
    socket: WebSocket,
    state: Arc<AppState>,
    stream_state: SharedStreamState,
    username: String,
    query: StreamQuery,
    browser: String,
) {
    // A test broadcast never records, so it ignores show_id entirely.
    let test = query.test;
    let show_id = if test { None } else { query.show_id };
    let record = query.record;
    let (mut sender, mut receiver) = socket.split();

    // Pick the producer target. A test broadcast pushes to the private `/test`
    // mount; if no test mount is configured, reject rather than leak the
    // rehearsal onto the public `/live`.
    let push_target = if test {
        match state.config.test_producer_target() {
            Some(t) => t,
            None => {
                tracing::warn!("Rejected test broadcast: ICECAST_TEST_URL not configured");
                let _ = sender
                    .send(Message::Text(
                        "error: test stream is not configured on this server".into(),
                    ))
                    .await;
                let _ = sender.close().await;
                return;
            }
        }
    } else {
        state.config.producer_target()
    };

    // The host who is on air gets no soundcheck (a second tab). Once their
    // live socket sends no audio (a drop), the soundcheck before going live
    // again works.
    if test && state.stream_state.lock().await.is_on_air_by(&username) {
        tracing::info!("Refused soundcheck of '{}': on air", username);
        let _ = sender
            .send(Message::Text(format!("error: {}", StreamError::OnAir)))
            .await;
        let _ = sender.close().await;
        return;
    }

    // The show on air before this go-live: another show going live ends it.
    let on_air_before = if test {
        None
    } else {
        super::series::on_air_show_id(&state).await
    };

    // Start the stream. `generation` identifies this connection's stream, so a
    // later reconnect or takeover can replace it without this connection
    // stopping its successor on the way out.
    let generation = {
        let mut stream = stream_state.lock().await;
        match stream
            .start_stream(username.clone(), &push_target, test)
            .await
        {
            Ok(generation) => {
                stream.set_live_show(show_id);
                generation
            }
            Err(e) => {
                tracing::error!("Failed to start stream: {}", e);
                let _ = sender.send(Message::Text(format!("error: {}", e))).await;
                let _ = sender.close().await;
                return;
            }
        }
    };

    if !test {
        if let Some(replaced) = on_air_before.filter(|&old| Some(old) != show_id) {
            note_episode_replaced(&state, replaced).await;
        }
        if let Some(sid) = show_id {
            reopen_episode(&state, sid).await;
        }
    }

    // Auto-record on go-live. A reconnect of the same show ends the grace wait
    // and resumes the existing recording (ensure_recording_started is a no-op
    // when already recording this show). A wait of another show, or a rehearsal
    // during it, finalizes that show first, so this producer's audio never
    // reaches its file. A finalize that has started is never aborted. A
    // recording failure here must not kill the live broadcast. Without
    // "Record this show" the producer records nothing, like a rehearsal.
    let recorded_show = if record { show_id } else { None };
    // A rehearsal (the Studio's test after a reload) leaves a live show's
    // recording alone: a wait for its reconnect goes on, and the rehearsal's
    // audio never reaches it (see StreamState::write_chunk).
    if !test {
        state
            .recording_finalizer
            .go_live(LiveFinalize::new(&state), recorded_show)
            .await;
    }
    // The episode's Telegram on-air message and on-air story, if set up.
    if let Some(sid) = show_id {
        let state = state.clone();
        tokio::spawn(async move {
            crate::telegram_onair::on_air(&state, sid, chrono::Utc::now()).await;
            crate::announcement_send::announce_on_air(&state, sid, chrono::Utc::now()).await
        });
    }
    if let Some(sid) = recorded_show {
        if let Err(e) = crate::handlers::recording::ensure_recording_started(&state, sid).await {
            tracing::error!("Failed to auto-start recording for show {}: {}", sid, e);
        }
    }

    // A reconnect continues the browser's WebM stream. Its re-sent header goes
    // to the recorder only if the recorder has not read that stream yet.
    // Bytes a reconnect re-sends that arrived already (`at:`).
    let mut skip: u64 = 0;
    let mut header_tee = match query.resume {
        Some(ref id) => Some(stream_state.lock().await.begin_webm_stream(id).await),
        None => None,
    };

    // Send confirmation
    if let Err(e) = sender.send(Message::Text("connected".into())).await {
        tracing::error!("Failed to send connected message: {}", e);
        if !stop_own_stream(&stream_state, generation).await && !test {
            defer_finalize(&state).await;
        }
        return;
    }

    tracing::info!(
        "Stream started for user '{}'{}, browser {:?}",
        username,
        if test { " (test)" } else { "" },
        browser
    );

    // Notify admin via Telegram (fire-and-forget). A test broadcast stays silent
    // — no point pinging the group for a private rehearsal.
    if !test {
        crate::telegram_notify::notify_stream_start(&state, &username);
    }

    // Process incoming messages (audio chunks). `explicit_stop` distinguishes a
    // deliberate end (finalize immediately) from a network drop (grace period).
    //
    // Per-connection delivery telemetry (#277): browsers can't send protocol
    // pings from JS, so the panel sends `ping:<client-timestamp>` text frames
    // and we echo `pong:{...}` with the counters piggybacked — that both
    // measures RTT and confirms how much audio actually arrived.
    let mut explicit_stop = false;
    let mut chunks_received: u64 = 0;
    let mut bytes_received: u64 = 0;
    let mut late_chunks: u64 = 0;
    let mut dropped_chunks: u64 = 0;
    let mut last_chunk_at: Option<std::time::Instant> = None;
    // Pings keep a socket open without audio, so wait for the first chunk
    // only so long: until then the public stream plays silence.
    let first_audio_deadline = tokio::time::Instant::now()
        + std::time::Duration::from_secs(state.config.stream_first_audio_timeout_secs);
    loop {
        let next = if chunks_received == 0 {
            match tokio::time::timeout_at(first_audio_deadline, receiver.next()).await {
                Ok(next) => next,
                Err(_) => {
                    tracing::warn!(
                        "No audio from '{}' within {}s; ending the stream",
                        username,
                        state.config.stream_first_audio_timeout_secs
                    );
                    let _ = sender.send(Message::Text(NO_AUDIO_ERROR.into())).await;
                    break;
                }
            }
        } else {
            receiver.next().await
        };
        let Some(msg) = next else { break };
        match msg {
            Ok(Message::Binary(data)) => {
                let now = std::time::Instant::now();
                if let Some(prev) = last_chunk_at {
                    if now.duration_since(prev) > LATE_CHUNK_GAP {
                        late_chunks += 1;
                    }
                }
                last_chunk_at = Some(now);
                chunks_received += 1;
                bytes_received += data.len() as u64;

                let tee = header_tee.take().unwrap_or(true);
                let mut data = &data[..];
                if tee && skip > 0 {
                    let cut = data.len().min(skip as usize);
                    skip -= cut as u64;
                    data = &data[cut..];
                    if data.is_empty() {
                        continue;
                    }
                }
                let mut stream = stream_state.lock().await;
                if let Err(e) = stream.write_chunk(generation, data, tee).await {
                    dropped_chunks += 1;
                    tracing::error!("Failed to write audio chunk: {}", e);
                    // A dead producer (e.g. Liquidsoap restarted) is no reason
                    // to stop: the browser reconnects to a new producer. An
                    // error frame tells it not to.
                    let frame = if matches!(e, StreamError::WriteFailed(_)) {
                        Message::Close(Some(CloseFrame {
                            code: close_code::ERROR,
                            reason: "producer failed".into(),
                        }))
                    } else {
                        Message::Text(format!("error: {}", e))
                    };
                    let _ = sender.send(frame).await;
                    break;
                }
            }
            Ok(Message::Text(text)) => {
                // Handle control messages
                if text.as_str() == "stop" {
                    tracing::info!("Received stop command from '{}'", username);
                    explicit_stop = true;
                    break;
                } else if let Some(id) = text.as_str().strip_prefix("stream:") {
                    // The browser's recorder starts a new WebM stream with the
                    // next chunk (a reload, or a recorder restart).
                    let mut stream = stream_state.lock().await;
                    if !stream.is_superseded(generation) {
                        stream.begin_webm_stream(id).await;
                    }
                    // The new stream brings its own header.
                    header_tee = None;
                    skip = 0;
                } else if let Some(offset) = text
                    .as_str()
                    .strip_prefix("at:")
                    .and_then(|n| n.parse::<u64>().ok())
                {
                    // A reconnect re-sends the audio the server may not have.
                    let mut stream = stream_state.lock().await;
                    if !stream.is_superseded(generation) {
                        skip = stream.resume_webm_at(offset);
                    }
                } else if let Some(echo) = text.as_str().strip_prefix("ping:") {
                    // Parse-and-reformat instead of echoing raw text so a
                    // malformed payload can't inject into the JSON reply.
                    if let Ok(echo_ms) = echo.parse::<f64>() {
                        // No `dropped` here: a write error breaks the loop, so
                        // a live pong could only ever report 0. It surfaces in
                        // the end-of-stream log instead.
                        // `stream` + `offset`: how much of the browser's WebM
                        // stream arrived, so it can let go of those chunks.
                        let (webm, offset) = {
                            let stream = stream_state.lock().await;
                            let (webm, offset) = stream.webm_received();
                            (webm.map(str::to_owned), offset)
                        };
                        let payload = serde_json::json!({
                            "echo": echo_ms,
                            "chunks": chunks_received,
                            "bytes": bytes_received,
                            "late": late_chunks,
                            "stream": webm,
                            "offset": offset,
                        });
                        if sender
                            .send(Message::Text(format!("pong:{}", payload)))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            Ok(Message::Close(_)) => {
                tracing::info!("WebSocket closed by client '{}'", username);
                break;
            }
            Ok(Message::Ping(data)) => {
                if sender.send(Message::Pong(data)).await.is_err() {
                    break;
                }
            }
            Ok(_) => {}
            Err(e) => {
                tracing::error!("WebSocket error: {}", e);
                break;
            }
        }
    }

    // Stop the FFmpeg stream on disconnect, unless a reconnect or takeover has
    // replaced it meanwhile. A stale socket can close long after its
    // replacement went live (nginx drops idle upgrades after 300 s).
    let superseded = stop_own_stream(&stream_state, generation).await;

    // Decide the recording's fate, decoupled from the browser tab:
    // - replaced       → leave it to the connection that replaced this one.
    // - explicit stop  → finalize + upload now.
    // - network drop    → defer finalize so a reconnect can resume the archive.
    //   After the end time the episode counts as ended; a reconnect reopens it.
    // - soundcheck     → nothing: it runs in its own slot, apart from any
    //   live show and its recording.
    if superseded {
        tracing::info!(
            "Stream connection of '{}' was replaced; the current stream keeps running",
            username
        );
    } else if explicit_stop && !test {
        if let Some(sid) = show_id {
            note_episode_ended(&state, sid, record).await;
        }
        let finalized = state
            .recording_finalizer
            .finalize_now(LiveFinalize::new(&state))
            .await;
        match finalized {
            Ok(Some(r)) => tracing::info!(
                "Finalized recording for show {} on explicit stop (version {}, incomplete={})",
                r.show_id,
                r.version,
                r.incomplete
            ),
            Ok(None) => {}
            Err(e) => tracing::error!("Finalize on explicit stop failed: {}", e),
        }
    } else if !test {
        if let Some(sid) = show_id {
            stream_state.lock().await.note_dropped_show(sid);
            if past_scheduled_end(&state, sid).await {
                note_episode_ended(&state, sid, record).await;
            }
        }
        defer_finalize(&state).await;
    }

    tracing::info!(
        "Stream ended for user '{}': {} chunks / {} bytes received, {} late, {} dropped",
        username,
        chunks_received,
        bytes_received,
        late_chunks,
        dropped_chunks
    );

    // Notify admin via Telegram (fire-and-forget). Suppressed for a test, and
    // for a replaced connection: the broadcast itself is still on air.
    if !test && !superseded {
        crate::telegram_notify::notify_stream_stop(&state, &username);
    }
}

/// Get current stream status.
pub async fn stream_status(State(stream_state): State<SharedStreamState>) -> impl IntoResponse {
    let stream = stream_state.lock().await;
    let status = stream.get_status();
    axum::Json(status)
}

/// Stop the current stream (admin endpoint).
pub async fn stream_stop(
    State(state): State<Arc<AppState>>,
    State(stream_state): State<SharedStreamState>,
    headers: axum::http::HeaderMap,
) -> Result<impl IntoResponse> {
    // Extract session token from cookie header
    let token = headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|cookies| {
            cookies.split(';').find_map(|cookie| {
                cookie
                    .trim()
                    .strip_prefix("session=")
                    .map(|token| token.to_string())
            })
        });

    // Authenticate user
    let user = get_current_user(&state, token.as_deref()).await;
    let Some(user) = user else {
        return Ok((StatusCode::UNAUTHORIZED, "Not authenticated").into_response());
    };

    let (was_active, live_show) = {
        let mut stream = stream_state.lock().await;
        if stream.is_active() {
            if !crate::auth::can_control_stream(&user, stream.current_user.as_deref()) {
                return Err(crate::AppError::Forbidden(
                    "You cannot stop another user's stream".into(),
                ));
            }
            let live_show = stream
                .on_air_show_id()
                .map(|sid| (sid, stream.is_recording()));
            if let Err(e) = stream.stop_stream().await {
                tracing::error!("Failed to stop stream: {}", e);
                return Ok((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Failed to stop: {}", e),
                )
                    .into_response());
            }
            (true, live_show)
        } else {
            (false, None)
        }
    };
    if let Some((sid, recorded)) = live_show {
        note_episode_ended(&state, sid, recorded).await;
    }

    if was_active || user.role_enum().can_access_admin() {
        // Admin stop is a deliberate end: finalize the recording immediately
        // rather than waiting for the grace period.
        let finalized = state
            .recording_finalizer
            .finalize_now(LiveFinalize::new(&state))
            .await;
        if let Err(e) = finalized {
            tracing::error!("Finalize on admin stop failed: {}", e);
        }
        Ok(
            axum::Json(serde_json::json!({"success": true, "message": "Stream stopped"}))
                .into_response(),
        )
    } else {
        Ok(
            axum::Json(serde_json::json!({"success": true, "message": "No active stream"}))
                .into_response(),
        )
    }
}

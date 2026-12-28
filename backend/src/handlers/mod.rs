pub mod announcements;
pub mod api;
pub mod backup_trigger;
pub mod booking;
pub mod calendar;
pub mod chalkboard;
pub mod chat_ws;
pub mod download;
pub mod hosts;
pub mod playlists;
pub mod profile;
pub mod recording;
pub mod recovery;
pub mod reruns;
pub mod series;
pub mod settings;
pub mod stream_ws;
pub mod submit_chunked;
pub mod upload_recording_chunked;

use axum::Json;
use serde_json::{json, Value};

pub async fn health_check() -> Json<Value> {
    Json(json!({
        "status": "healthy",
        "app": "unheard-backend"
    }))
}

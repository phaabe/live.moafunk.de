use serde::{Deserialize, Serialize};
use sqlx::FromRow;

/// What field is being edited in a Telegram Instagram preview session.
#[derive(Debug, Clone)]
pub enum TelegramEditField {
    Caption,
    Image,
    Timecode,
}

/// In-memory session tracking an active edit on a Telegram preview message.
#[derive(Debug, Clone)]
pub struct TelegramEditSession {
    pub show_id: i64,
    /// Optional artist ID (for artist-level previews)
    pub artist_id: Option<i64>,
    /// Chat ID where the preview message lives
    pub preview_chat_id: i64,
    /// Message ID of the preview message (photo + caption)
    pub preview_message_id: i32,
    /// Which field the user is editing
    pub field: TelegramEditField,
    /// Track number (1 or 2) for Timecode sessions
    pub track_number: Option<u8>,
    /// Message ID of the video message being re-generated
    pub video_msg_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Artist {
    pub id: i64,
    pub name: String,
    pub pronouns: String,

    pub pic_key: Option<String>,
    pub pic_cropped_key: Option<String>,
    pub pic_overlay_key: Option<String>,
    pub voice_message_key: Option<String>,
    pub no_voice_message: bool,

    pub track1_name: String,
    pub track1_key: Option<String>,
    pub track2_name: String,
    pub track2_key: Option<String>,

    // Original audio file keys (before mp3 conversion)
    pub track1_original_key: Option<String>,
    pub track2_original_key: Option<String>,
    pub voice_original_key: Option<String>,

    // Pre-generated waveform preview video keys (MP4 in R2)
    pub track1_video_key: Option<String>,
    pub track2_video_key: Option<String>,

    pub instagram: Option<String>,
    pub soundcloud: Option<String>,
    pub bandcamp: Option<String>,
    pub spotify: Option<String>,
    pub other_social: Option<String>,

    pub upcoming_events: Option<String>,
    pub mentions: Option<String>,

    pub music_description: Option<String>,
    pub ai_bio: Option<String>,
    pub instagram_caption: Option<String>,
    pub instagram_posted_at: Option<String>,

    // Telegram artist preview tracking
    pub telegram_preview_message_id: Option<i64>,
    pub telegram_video1_message_id: Option<i64>,
    pub telegram_video2_message_id: Option<i64>,
    pub telegram_artist_preview_sent_at: Option<String>,

    // Active overlay preset (references overlay_presets.id)
    pub active_overlay_preset_id: Option<i64>,

    // Linked login user account
    pub user_id: Option<i64>,

    pub status: String,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Show {
    pub id: i64,
    pub title: String,
    pub date: String,
    pub description: Option<String>,
    pub status: String,
    pub show_type: String,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub cover_generated_at: Option<String>,
    pub recording_key: Option<String>,
    pub recording_filename: Option<String>,
    pub instagram_posted_at: Option<String>,
    pub instagram_post_url: Option<String>,
    pub ai_bio: Option<String>,
    pub soundcloud_track_id: Option<String>,
    pub soundcloud_url: Option<String>,
    pub soundcloud_uploaded_at: Option<String>,
    pub soundcloud_public: Option<bool>,
    pub telegram_preview_sent_at: Option<String>,
    pub active_overlay_preset_id: Option<i64>,
    pub start_time: Option<String>,
    pub end_time: Option<String>,
    pub prerecorded_key: Option<String>,
    pub prerecorded_filename: Option<String>,
    pub prerecorded_confirmed_at: Option<String>,
    pub host_user_id: Option<i64>,
    /// Intended delivery: "live" (host streams in-browser) or "prerecorded"
    /// (host uploads a set). Defaults to "live"; can be changed after creation.
    pub stream_mode: Option<String>,
    /// The user who created this show. Distinct from `host_user_id`: a host who
    /// creates a show may assign a guest they created as the host, yet retains
    /// edit rights over the show via this field.
    pub created_by: Option<i64>,
    /// When go-live was triggered for this show's pre-recorded stream (manual
    /// button or the auto-start scheduler). Guards against the scheduler
    /// re-starting an already-started show.
    pub prerecorded_started_at: Option<String>,
    /// 'show' | 'own' | NULL, see `recording_edit::picked_source`.
    pub recording_source: Option<String>,
    /// The joined recording the host picked as the show recording, see
    /// `recording_edit::picked_join`. NULL: what was recorded on air.
    pub recording_version_id: Option<i64>,
    /// The file the SoundCloud track was made from: 'show' | 'own'.
    pub soundcloud_source: Option<String>,
    /// The R2 key that was sent to SoundCloud.
    pub soundcloud_source_key: Option<String>,
    /// Whether the SoundCloud track was a rendered edit.
    pub soundcloud_edited: Option<bool>,
}

/// Reusable show template: a per-user bundle of presentation content
/// (name, description, optional cover) used to spin up shows quickly.
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct ShowTemplate {
    pub id: i64,
    pub owner_user_id: i64,
    pub name: String,
    pub description: Option<String>,
    pub cover_key: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

// User roles for the admin dashboard
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UserRole {
    Superadmin,
    Admin,
    Host,
    /// A show guest: a temporary account created during show setup that may
    /// only log in on the show's date (see `login_date` / `User::is_login_allowed_today`).
    Guest,
}

impl UserRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            UserRole::Superadmin => "superadmin",
            UserRole::Admin => "admin",
            UserRole::Host => "host",
            UserRole::Guest => "guest",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "superadmin" => Some(UserRole::Superadmin),
            "admin" => Some(UserRole::Admin),
            "host" => Some(UserRole::Host),
            "guest" => Some(UserRole::Guest),
            _ => None,
        }
    }

    /// Check if this role can access admin pages (artists, shows, users)
    pub fn can_access_admin(&self) -> bool {
        matches!(self, UserRole::Superadmin | UserRole::Admin)
    }

    /// Check if this role can change their own password
    pub fn can_change_password(&self) -> bool {
        matches!(
            self,
            UserRole::Superadmin | UserRole::Admin | UserRole::Host | UserRole::Guest
        )
    }

    /// Check if this role may create shows.
    ///
    /// Hosts may create shows too, but get a constrained form: the show is
    /// self-assigned (`host_user_id`) with a forced show type and no
    /// description/end time. Admins get the full form. Guests cannot create shows.
    pub fn can_create_show(&self) -> bool {
        matches!(
            self,
            UserRole::Superadmin | UserRole::Admin | UserRole::Host
        )
    }
}

impl std::fmt::Display for UserRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub password_hash: String,
    pub role: String,
    pub created_by: Option<i64>,
    pub expires_at: Option<String>,
    /// True while the user must replace an admin-generated bootstrap password
    /// with one they chose (set on create/reset, cleared on change).
    pub must_change_password: bool,
    /// For guest accounts: the single date (YYYY-MM-DD) on which login is
    /// permitted (the show's date). `None` for non-guest roles.
    pub login_date: Option<String>,
    /// True until the user finishes or skips the one-time welcome form.
    pub welcome_pending: bool,
    pub created_at: String,
    pub updated_at: Option<String>,
}

impl User {
    pub fn role_enum(&self) -> UserRole {
        UserRole::from_str(&self.role).unwrap_or(UserRole::Host)
    }

    /// The welcome form is for hosts and admins only (they can set an email).
    pub fn welcome_open(&self) -> bool {
        self.welcome_pending && matches!(self.role_enum(), UserRole::Host | UserRole::Admin)
    }

    pub fn is_expired(&self) -> bool {
        if let Some(ref expires_at) = self.expires_at {
            // Compare with current time (ISO 8601 format allows string comparison)
            let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S").to_string();
            expires_at < &now
        } else {
            false
        }
    }

    /// Whether this account is allowed to log in today.
    ///
    /// Guests bound to a `login_date` may only sign in on that exact day
    /// (evaluated in Europe/Berlin, the show timezone). All other accounts —
    /// and guests without a bound date — are unrestricted by this check.
    pub fn is_login_allowed_today(&self) -> bool {
        if self.role_enum() != UserRole::Guest {
            return true;
        }
        match self.login_date {
            Some(ref login_date) => {
                let today = chrono::Utc::now()
                    .with_timezone(&chrono_tz::Europe::Berlin)
                    .format("%Y-%m-%d")
                    .to_string();
                login_date == &today
            }
            None => true,
        }
    }
}

/// A versioned recording for a show (each recording session creates a new version)
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct RecordingVersion {
    pub id: i64,
    pub show_id: i64,
    /// Version identifier (timestamp string like "20260128-143052")
    pub version: String,
    /// Status: raw, finalizing, finalized, failed
    pub status: String,
    /// Duration in milliseconds (populated after recording stops)
    pub duration_ms: Option<i64>,
    /// Number of track markers in this recording
    pub marker_count: i64,
    /// R2 key for raw.webm file
    pub raw_key: Option<String>,
    /// R2 key for markers.json file
    pub markers_key: Option<String>,
    /// R2 key for final.mp3 file (after finalize)
    pub final_key: Option<String>,
    /// Key of the auto-published archive MP3 in the shows bucket
    /// (`r2_shows_bucket_name`), set on stream-end. Downloadable without a manual
    /// finalize; lives in a different bucket than `final_key`/`raw_key`.
    pub archive_key: Option<String>,
    /// JSON array of the parts the host joined into this version, see
    /// `recording_parts`. NULL for a recording made on air.
    pub joined_parts: Option<String>,
    /// Error message if finalize failed
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub finalized_at: Option<String>,
}

/// Overlay parameter preset (shared across all admin users)
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct OverlayPreset {
    pub id: i64,
    pub name: String,
    /// JSON blob storing all overlay parameters (positions, sizes, colors, filters)
    pub params: String,
    pub created_at: String,
    pub updated_at: String,
    /// 'artist' or 'show'
    pub preset_type: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_parsing_round_trips() {
        for role in [UserRole::Superadmin, UserRole::Admin, UserRole::Host] {
            assert_eq!(UserRole::from_str(role.as_str()), Some(role.clone()));
        }
        assert_eq!(UserRole::from_str("ADMIN"), Some(UserRole::Admin));
        assert_eq!(UserRole::from_str("nope"), None);
    }

    #[test]
    fn only_admins_can_access_admin() {
        assert!(UserRole::Superadmin.can_access_admin());
        assert!(UserRole::Admin.can_access_admin());
        assert!(!UserRole::Host.can_access_admin());
    }

    #[test]
    fn hosts_and_admins_can_create_shows() {
        assert!(UserRole::Superadmin.can_create_show());
        assert!(UserRole::Admin.can_create_show());
        assert!(UserRole::Host.can_create_show());
    }
}

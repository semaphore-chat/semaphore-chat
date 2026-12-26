//! W3's sessions and appearance settings.

use crate::SemaphoreCore;
use semaphore_core::CoreError;
use semaphore_core::model::{
    AccentColor, Appearance, AppearancePatch, AppearanceView, CustomLook, CustomPick,
    InstancePermissionsView, LoadState, PendingOff, PrivacyView, ReplayVoiceSetting, Rgb,
    SessionRow, SessionsView, SignInMethodsView, ThemeIntensity, ThemeMode, ThemePick,
    ThemeSettings,
};

#[uniffi::remote(Record)]
pub struct SessionRow {
    pub id: String,
    pub device_name: Option<String>,
    pub ip_address: Option<String>,
    pub created_at_ms: i64,
    pub last_used_at_ms: i64,
    pub expires_at_ms: i64,
    pub is_current: bool,
    pub busy: bool,
}

#[uniffi::remote(Record)]
pub struct SessionsView {
    pub state: LoadState,
    pub sessions: Vec<SessionRow>,
    pub revoking_others: bool,
}

#[uniffi::remote(Record)]
pub struct SignInMethodsView {
    pub shown: bool,
    pub state: LoadState,
    pub password_line: String,
    pub provider_line: String,
    pub connected: bool,
    pub note: Option<String>,
    pub change_url: Option<String>,
}

#[uniffi::remote(Record)]
pub struct InstancePermissionsView {
    pub state: LoadState,
    pub can_create_community: bool,
    pub can_create_invite: bool,
    pub can_delete_invite: bool,
    pub admin: semaphore_core::model::InstanceAdminCaps,
}

#[uniffi::remote(Enum)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[uniffi::remote(Enum)]
pub enum AccentColor {
    Teal,
    Blue,
    Indigo,
    Purple,
    Rose,
    Red,
    Orange,
    Amber,
    Lime,
    Emerald,
    Cyan,
    Slate,
}

#[uniffi::remote(Enum)]
pub enum ThemeIntensity {
    Minimal,
    Balanced,
    Vibrant,
}

#[uniffi::remote(Record)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[uniffi::remote(Record)]
pub struct Appearance {
    pub mode: ThemeMode,
    pub accent: AccentColor,
    pub intensity: ThemeIntensity,
    pub base: Rgb,
    pub match_system: bool,
    pub load_remote_content: bool,
    #[uniffi(default = None)]
    pub themes: Option<ThemeSettings>,
}

#[uniffi::remote(Record)]
pub struct CustomLook {
    pub base: Rgb,
    pub accent: Rgb,
    pub tint_hundredths: u16,
    pub shade: String,
}

#[uniffi::remote(Record)]
pub struct ThemeSettings {
    pub dark: Option<String>,
    pub light: Option<String>,
    pub custom_base: Rgb,
    pub custom_intensity: ThemeIntensity,
    pub custom_dark: Option<CustomLook>,
    pub custom_light: Option<CustomLook>,
    #[uniffi(default = None)]
    pub served_mode: Option<ThemeMode>,
}

#[uniffi::remote(Enum)]
pub enum ThemePick {
    Custom,
    Named { id: String },
}

#[uniffi::remote(Enum)]
pub enum CustomPick {
    Reset,
    Look { look: CustomLook },
}

#[uniffi::remote(Record)]
pub struct AppearancePatch {
    pub mode: Option<ThemeMode>,
    pub accent: Option<AccentColor>,
    pub intensity: Option<ThemeIntensity>,
    pub base: Option<Rgb>,
    pub match_system: Option<bool>,
    pub load_remote_content: Option<bool>,
    #[uniffi(default = None)]
    pub dark_theme: Option<ThemePick>,
    #[uniffi(default = None)]
    pub light_theme: Option<ThemePick>,
    #[uniffi(default = None)]
    pub custom_dark: Option<CustomPick>,
    #[uniffi(default = None)]
    pub custom_light: Option<CustomPick>,
}

#[uniffi::remote(Record)]
pub struct AppearanceView {
    pub state: LoadState,
    pub appearance: Appearance,
    #[uniffi(default = false)]
    pub save_failed: bool,
    #[uniffi(default = false)]
    pub saving: bool,
}

#[uniffi::remote(Record)]
pub struct PrivacyView {
    pub state: LoadState,
    pub load_remote_content: bool,
    pub saving: bool,
    pub save_failed: bool,
    pub held_off: bool,
}

#[uniffi::remote(Record)]
pub struct ReplayVoiceSetting {
    pub state: LoadState,
    pub available: bool,
    pub on: bool,
    pub saving: bool,
    pub label: String,
    pub note: String,
    pub problem: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum PendingOff {
    Wait,
    Resend,
    Done,
}

/// `semaphore_core::model::remote_content_allowed`: whether pictures from other sites may load
/// now. `pending_off`: a refused "off" for this server and user waits on the device.
#[uniffi::export]
pub fn remote_content_allowed(view: AppearanceView, pending_off: bool) -> bool {
    semaphore_core::model::remote_content_allowed(&view, pending_off)
}

/// `semaphore_core::model::pending_off_step`: what to do about a refused "off" kept on the
/// device, once per session (`resent`: it was already saved again this session).
#[uniffi::export]
pub fn pending_off_step(view: PrivacyView, resent: bool) -> PendingOff {
    semaphore_core::model::pending_off_step(&view, resent)
}

/// `semaphore_core::commands::account::SESSIONS_STALE_MS`.
#[uniffi::export]
pub fn sessions_stale_ms() -> u64 {
    semaphore_core::commands::account::SESSIONS_STALE_MS
}

#[uniffi::export]
impl SemaphoreCore {
    pub fn sign_in_methods(&self) -> SignInMethodsView {
        self.sync(move |core| core.sign_in_methods())
    }

    pub fn sessions(&self) -> SessionsView {
        self.sync(move |core| core.sessions())
    }

    pub async fn revoke_session(&self, session_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.revoke_session(session_id).await })
            .await
    }

    pub async fn revoke_other_sessions(&self) -> Result<u32, CoreError> {
        self.run(move |core| async move { core.revoke_other_sessions().await })
            .await
    }

    pub fn instance_permissions(&self) -> InstancePermissionsView {
        self.sync(move |core| core.instance_permissions())
    }

    pub fn appearance(&self) -> AppearanceView {
        self.sync(move |core| core.appearance())
    }

    pub fn privacy(&self) -> PrivacyView {
        self.sync(move |core| core.privacy())
    }

    pub fn replay_voice_setting(&self) -> ReplayVoiceSetting {
        self.sync(move |core| core.replay_voice_setting())
    }

    pub async fn set_keep_voice_out_of_replays(&self, on: bool) -> Result<(), CoreError> {
        // Core takes the choice as `run` calls this, on the caller's thread: press order holds.
        self.run(move |core| core.set_keep_voice_out_of_replays(on))
            .await
    }

    pub fn refresh_replay_voice_setting(&self) {
        self.sync(move |core| core.refresh_replay_voice_setting())
    }

    pub fn set_shows_replay_notice(&self, shows: bool) {
        self.sync(move |core| core.set_shows_replay_notice(shows))
    }

    pub fn dismiss_replay_notices(&self, user_ids: Vec<String>) {
        self.sync(move |core| core.dismiss_replay_notices(user_ids))
    }

    pub async fn update_appearance(&self, patch: AppearancePatch) -> Result<(), CoreError> {
        self.run(move |core| async move { core.update_appearance(patch).await })
            .await
    }

    pub async fn retry_appearance_save(&self) -> Result<(), CoreError> {
        self.run(move |core| async move { core.retry_appearance_save().await })
            .await
    }
}

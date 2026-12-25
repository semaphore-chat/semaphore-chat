//! W3's sessions and appearance settings.

use crate::SemaphoreCore;
use semaphore_core::CoreError;
use semaphore_core::model::{
    AccentColor, Appearance, AppearancePatch, AppearanceView, InstancePermissionsView, LoadState,
    PendingOff, PrivacyView, RemoteContentSave, Rgb, SessionRow, SessionsView, SignInMethodsView,
    ThemeIntensity, ThemeMode,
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
    pub base_colour_settings: bool,
    pub load_remote_content: bool,
    pub remote_content_setting: bool,
}

#[uniffi::remote(Record)]
pub struct AppearancePatch {
    pub mode: Option<ThemeMode>,
    pub accent: Option<AccentColor>,
    pub intensity: Option<ThemeIntensity>,
    pub base: Option<Rgb>,
    pub match_system: Option<bool>,
    pub load_remote_content: Option<bool>,
}

#[uniffi::remote(Record)]
pub struct AppearanceView {
    pub state: LoadState,
    pub appearance: Appearance,
}

#[uniffi::remote(Record)]
pub struct PrivacyView {
    pub state: LoadState,
    pub load_remote_content: bool,
    pub synced: bool,
    pub saving: bool,
    pub save_failed: bool,
    pub held_off: bool,
}

#[uniffi::remote(Enum)]
pub enum RemoteContentSave {
    Server,
    Device,
    Unknown,
}

#[uniffi::remote(Enum)]
pub enum PendingOff {
    Wait,
    Resend,
    Done,
}

/// `semaphore_core::model::remote_content_allowed`: whether pictures from other sites may load
/// now. `local` is the device's own switch (used only on a server older than the setting) and
/// `pending_off` whether a refused "off" for this server and user waits on the device.
#[uniffi::export]
pub fn remote_content_allowed(view: AppearanceView, local: bool, pending_off: bool) -> bool {
    semaphore_core::model::remote_content_allowed(&view, local, pending_off)
}

/// `semaphore_core::model::remote_content_save`: where a move of the switch is saved.
#[uniffi::export]
pub fn remote_content_save(view: AppearanceView) -> RemoteContentSave {
    semaphore_core::model::remote_content_save(&view)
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

    pub async fn update_appearance(&self, patch: AppearancePatch) -> Result<(), CoreError> {
        self.run(move |core| async move { core.update_appearance(patch).await })
            .await
    }
}

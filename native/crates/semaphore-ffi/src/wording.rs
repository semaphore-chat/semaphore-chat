//! Core's shared words and formats (`semaphore_core::wording`).

use semaphore_core::model::{ErrorView, MentionCandidate};
use semaphore_core::platform::CoreError;
use semaphore_core::wording::{self, SuggestionText};

#[uniffi::remote(Record)]
pub struct SuggestionText {
    pub name: String,
    pub detail: String,
}

/// A file over a size limit, by name, with the limit in words ("256 MB").
#[uniffi::export]
pub fn file_too_large(name: String, limit: String) -> String {
    semaphore_core::wording::file_too_large(&name, &limit)
}

/// The browser sign-in button's words: the server's own for its provider, else ours.
#[uniffi::export]
pub fn browser_sign_in_label(provider_button_text: Option<String>) -> String {
    semaphore_core::wording::browser_sign_in_label(provider_button_text.as_deref())
}

/// What the sign-in screen says when passwords are off and there is no other way in.
#[uniffi::export]
pub fn no_way_to_sign_in_text() -> String {
    semaphore_core::wording::NO_WAY_TO_SIGN_IN.to_owned()
}

/// The fixed words of the sign-in settings pages, as the desktop writes them.
#[derive(uniffi::Record)]
pub struct SignInWords {
    pub methods_title: String,
    pub methods_failed: String,
    pub provider_label: String,
    pub connected: String,
    pub change_in_browser: String,
    pub settings_caption: String,
    pub settings_failed: String,
    pub remove_provider_link: String,
    pub code_switch: String,
    pub code_switch_hint: String,
}

#[uniffi::export]
pub fn sign_in_words() -> SignInWords {
    SignInWords {
        methods_title: wording::SIGN_IN_METHODS.to_owned(),
        methods_failed: wording::SIGN_IN_METHODS_FAILED.to_owned(),
        provider_label: wording::SIGN_IN_PROVIDER.to_owned(),
        connected: wording::CONNECTED.to_owned(),
        change_in_browser: wording::CHANGE_IN_BROWSER.to_owned(),
        settings_caption: wording::SIGN_IN_SETTINGS_CAPTION.to_owned(),
        settings_failed: wording::SIGN_IN_SETTINGS_FAILED.to_owned(),
        remove_provider_link: wording::REMOVE_PROVIDER_LINK.to_owned(),
        code_switch: wording::CODE_SWITCH.to_owned(),
        code_switch_hint: wording::CODE_SWITCH_HINT.to_owned(),
    }
}

/// What is at an address that isn't a server to sign in to, on the connect screens.
#[derive(uniffi::Record)]
pub struct ServerTroubleWords {
    pub tls_title: String,
    pub tls_body: String,
    pub not_semaphore_title: String,
    pub not_semaphore_body: String,
}

#[uniffi::export]
pub fn server_trouble_words() -> ServerTroubleWords {
    ServerTroubleWords {
        tls_title: wording::TLS_TITLE.to_owned(),
        tls_body: wording::tls_body("device"),
        not_semaphore_title: wording::NOT_SEMAPHORE_TITLE.to_owned(),
        not_semaphore_body: wording::NOT_SEMAPHORE_BODY.to_owned(),
    }
}

/// The fixed words of the update settings and the call's options, as the desktop writes them.
#[derive(uniffi::Record)]
pub struct DeviceWords {
    pub automatic_update_checks: String,
    pub update_not_checked: String,
    pub only_show_sharing: String,
    pub voice_and_video_settings: String,
}

#[uniffi::export]
pub fn device_words() -> DeviceWords {
    DeviceWords {
        automatic_update_checks: wording::AUTOMATIC_UPDATE_CHECKS.to_owned(),
        update_not_checked: wording::UPDATE_NOT_CHECKED.to_owned(),
        only_show_sharing: wording::ONLY_SHOW_SHARING.to_owned(),
        voice_and_video_settings: wording::VOICE_AND_VIDEO_SETTINGS.to_owned(),
    }
}

/// How a mention suggestion reads.
#[uniffi::export]
pub fn mention_suggestion_text(candidate: MentionCandidate) -> SuggestionText {
    wording::mention_suggestion_text(&candidate)
}

/// The line the user may see about a failure (`CoreError::shown`); null for the caller's own.
#[uniffi::export]
pub fn shown_error(error: CoreError) -> Option<String> {
    error.shown().map(str::to_owned)
}

/// The line for a failed read or change (`ErrorView::line`).
#[uniffi::export]
pub fn error_line(error: ErrorView) -> String {
    error.line().to_owned()
}

/// `wording::SERVER_ERROR`.
#[uniffi::export]
pub fn server_error_text() -> String {
    wording::SERVER_ERROR.into()
}

#[uniffi::export]
pub fn count_label(count: u64) -> String {
    wording::count_label(count)
}

#[uniffi::export]
pub fn used_up_label() -> String {
    wording::USED_UP.into()
}

/// The players' speeds.
#[uniffi::export]
pub fn playback_speeds() -> Vec<f32> {
    wording::PLAYBACK_SPEEDS.to_vec()
}

#[uniffi::export]
pub fn speed_label(speed: f32) -> String {
    wording::speed_label(speed)
}

/// The one-line form of a call's replay notices (core's `replay_notice_line`).
#[uniffi::export]
pub fn replay_notice_line(notices: Vec<semaphore_core::model::ReplayNotice>) -> String {
    semaphore_core::model::replay_notice_line(&notices)
}

/// The warning that this account was signed in to on another device, or that a sign-in provider
/// was connected to it.
#[uniffi::export]
pub fn new_sign_in_warning(ip_address: Option<String>, provider_linked: bool) -> String {
    wording::new_sign_in(ip_address.as_deref(), provider_linked)
}

/// Who removed a message and why; null when neither is known.
#[uniffi::export]
pub fn removed_line(by: Option<String>, reason: Option<String>) -> Option<String> {
    wording::removed_line(by.as_deref(), reason.as_deref())
}

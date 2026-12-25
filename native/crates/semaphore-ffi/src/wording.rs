//! Core's shared words and formats (`semaphore_core::wording`).

use semaphore_core::model::{ErrorView, MentionCandidate};
use semaphore_core::platform::CoreError;
use semaphore_core::wording::{self, SuggestionText};

#[uniffi::remote(Record)]
pub struct SuggestionText {
    pub name: String,
    pub detail: String,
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

/// The warning that this account was signed in to on another device.
#[uniffi::export]
pub fn new_sign_in_warning(ip_address: Option<String>) -> String {
    wording::new_sign_in(ip_address.as_deref())
}

/// Who removed a message and why; null when neither is known.
#[uniffi::export]
pub fn removed_line(by: Option<String>, reason: Option<String>) -> Option<String> {
    wording::removed_line(by.as_deref(), reason.as_deref())
}

//! Core's shared words and formats (`semaphore_core::wording`).

use semaphore_core::model::ErrorView;
use semaphore_core::platform::CoreError;
use semaphore_core::wording;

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

/// The warning that a desktop app signed in to this account.
#[uniffi::export]
pub fn desktop_sign_in_warning(ip_address: Option<String>) -> String {
    wording::desktop_sign_in(ip_address.as_deref())
}

/// Who removed a message and why; null when neither is known.
#[uniffi::export]
pub fn removed_line(by: Option<String>, reason: Option<String>) -> Option<String> {
    wording::removed_line(by.as_deref(), reason.as_deref())
}

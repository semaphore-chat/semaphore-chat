//! Core's shared words and formats (`semaphore_core::wording`).

use semaphore_core::model::ErrorView;
use semaphore_core::wording;

/// What of a `CoreError::Failed` message may be shown; null for the caller's own line.
#[uniffi::export]
pub fn shown_failure(message: String) -> Option<String> {
    wording::shown_failure(&message).map(str::to_owned)
}

/// A failed read's view with the code and status taken off its message.
#[uniffi::export]
pub fn explained_error(view: ErrorView) -> ErrorView {
    wording::explained(view)
}

#[uniffi::export]
pub fn count_label(count: u64) -> String {
    wording::count_label(count)
}

#[uniffi::export]
pub fn used_up_label() -> String {
    wording::USED_UP.into()
}

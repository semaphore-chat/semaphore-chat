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

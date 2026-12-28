//! REST, as core sees it. `semaphore-net` implements this over the generated `semaphore-api`
//! client, so core never depends on reqwest. Single-flight token refresh lives in that
//! implementation, which also keeps the tokens: core sees them only to learn when they expire.
//!
//! Every method is named after its `operationId` in snake case, so a generated trait can replace
//! this one later, and takes the generated client's arguments as owned values. Everything else
//! core calls goes through them.
//!
//! The methods are grouped by area, one supertrait each in its own file, so endpoints for different
//! areas are added without touching the same lines. Callers hold `dyn Backend`; an implementor
//! implements each area trait, and gets `Backend` from the blanket impl.

mod account;
mod admin_content;
mod admin_storage;
mod admin_users;
mod communities;
mod community_admin;
mod dms;
mod e2ee;
mod files;
mod gifs;
mod instance_admin;
mod instance_roles;
mod messages;
mod moderation;
mod notify;
mod onboarding;
mod replay;
mod roles;
mod search;
mod session;
mod social;
mod soundboard;
mod threads;
mod voice;

pub use account::AccountBackend;
pub use admin_content::AdminContentBackend;
pub use admin_storage::AdminStorageBackend;
pub use admin_users::AdminUsersBackend;
pub use communities::CommunitiesBackend;
pub use community_admin::CommunityAdminBackend;
pub use dms::DmsBackend;
pub use e2ee::{E2eeBackend, E2eeCallError, E2eeSession};
pub use files::{DownloadPause, FileDownloadError, FileWriteError, FileWriter, FilesBackend};
pub use gifs::GifsBackend;
pub use instance_admin::InstanceAdminBackend;
pub use instance_roles::InstanceRolesBackend;
pub use messages::MessagesBackend;
pub use moderation::ModerationBackend;
pub use notify::NotifyBackend;
pub use onboarding::OnboardingBackend;
pub use replay::ReplayBackend;
pub use roles::RolesBackend;
pub use search::{SearchBackend, SearchPage};
pub use session::SessionBackend;
pub use social::SocialBackend;
pub use soundboard::SoundboardBackend;
pub use threads::ThreadsBackend;
pub use voice::VoiceBackend;

use semaphore_wire::enums::ErrorCode;

use crate::model::{ErrorView, FileBody};
use std::path::PathBuf;
use std::sync::Arc;

/// Where an upload reads its bytes. Shared, so a failed upload can be tried again without a copy,
/// and freed (the file deleted, if it is ours) when the last holder lets go.
#[derive(Clone)]
pub enum UploadSource {
    Bytes(Arc<Vec<u8>>),
    File(Arc<LocalFile>),
}

impl UploadSource {
    pub fn new(body: FileBody) -> Self {
        match body {
            FileBody::Bytes(bytes) => Self::Bytes(Arc::new(bytes)),
            FileBody::Path {
                path,
                delete_when_done,
            } => Self::File(Arc::new(LocalFile {
                path,
                delete_when_done,
            })),
        }
    }
}

/// A file on disk to upload.
pub struct LocalFile {
    pub path: PathBuf,
    delete_when_done: bool,
}

impl Drop for LocalFile {
    fn drop(&mut self) {
        if self.delete_when_done
            && let Err(error) = std::fs::remove_file(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            // The path is the user's own business: the kind of failure is enough.
            log::warn!("deleting a sent file's copy failed: {}", error.kind());
        }
    }
}

/// One file for [`FilesBackend::file_upload_controller_upload_file`].
#[derive(Clone)]
pub struct FileUpload {
    pub filename: String,
    pub mime_type: String,
    pub source: UploadSource,
    pub resource_type: semaphore_wire::enums::ResourceType,
    pub resource_id: Option<String>,
}

/// Told how many bytes of an upload have gone so far.
pub type UploadProgress = Arc<dyn Fn(u64) + Send + Sync>;

/// A failed REST call, whether the server answered or not. `semaphore_api::ApiError` field for
/// field, because core can't name that crate: it pulls in reqwest.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{} ({status}): {message}", code.as_str())]
pub struct BackendError {
    /// The HTTP status, or 0 when the request never got a response.
    pub status: u16,
    /// The server's code, kept verbatim even when this build hasn't heard of it.
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    pub retry_after_ms: Option<u64>,
}

impl BackendError {
    /// The server's words, where they may be shown (`platform::server_words`).
    pub(crate) fn words(&self) -> &str {
        crate::platform::server_words(&self.code.as_str(), self.status, &self.message)
    }

    /// Core's own words in place of the answer's, shown whatever the answer was. A server code
    /// that is shown as it is stays, for a UI that reads it (`CONFLICT`).
    pub(crate) fn say(&mut self, words: String) {
        self.message = words;
        if self.words().is_empty() {
            self.code = ErrorCode::Unknown("FAILED".into());
        }
    }

    /// As [`crate::platform::CoreError::view`] shows the same failure.
    pub fn view(&self) -> ErrorView {
        crate::resync::failed(self.clone()).view()
    }
}

/// Whether the secret store holds the session, as far as it has been tried (`Core::session_storage`).
/// A store that has nothing for this server is not at fault: that reads `Stored`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SessionStorage {
    /// Not read or written yet, or no store.
    #[default]
    Unknown,
    /// The last read or write worked.
    Stored,
    /// The last read or write failed. A write is tried again.
    Unavailable,
}

pub type BackendResult<T> = Result<T, BackendError>;

/// Client-side codes for a status-0 [`BackendError`]: `semaphore_api::error`'s constants of the
/// same names, which core can't name (semaphore-net's tests check they match).
pub mod client_codes {
    /// The TLS handshake failed.
    pub const CLIENT_TLS: &str = "CLIENT_TLS";
    /// The server was never reached.
    pub const CLIENT_UNREACHABLE: &str = "CLIENT_UNREACHABLE";
    /// A success response that wasn't the JSON the contract describes.
    pub const CLIENT_INVALID_RESPONSE: &str = "CLIENT_INVALID_RESPONSE";
    /// The server ignored `Range` for a file too large to take whole.
    pub const CLIENT_NO_RANGE: &str = "CLIENT_NO_RANGE";
    /// The server is older than this app works with (`crate::compat`).
    pub const CLIENT_SERVER_TOO_OLD: &str = "CLIENT_SERVER_TOO_OLD";
}

/// REST, as core sees it: every area's calls, behind one object-safe trait.
pub trait Backend:
    Send
    + Sync
    + SessionBackend
    + CommunitiesBackend
    + MessagesBackend
    + VoiceBackend
    + FilesBackend
    + ModerationBackend
    + ThreadsBackend
    + SearchBackend
    + DmsBackend
    + E2eeBackend
    + SocialBackend
    + NotifyBackend
    + AccountBackend
    + OnboardingBackend
    + ReplayBackend
    + SoundboardBackend
    + CommunityAdminBackend
    + RolesBackend
    + InstanceAdminBackend
    + AdminUsersBackend
    + AdminStorageBackend
    + AdminContentBackend
    + InstanceRolesBackend
    + GifsBackend
{
}

impl<T> Backend for T where
    T: ?Sized
        + Send
        + Sync
        + SessionBackend
        + CommunitiesBackend
        + MessagesBackend
        + VoiceBackend
        + FilesBackend
        + ModerationBackend
        + ThreadsBackend
        + SearchBackend
        + DmsBackend
        + E2eeBackend
        + SocialBackend
        + NotifyBackend
        + AccountBackend
        + OnboardingBackend
        + ReplayBackend
        + SoundboardBackend
        + CommunityAdminBackend
        + RolesBackend
        + InstanceAdminBackend
        + AdminUsersBackend
        + AdminStorageBackend
        + AdminContentBackend
        + InstanceRolesBackend
        + GifsBackend
{
}

fn unsupported(what: &str) -> BackendError {
    BackendError {
        status: 0,
        code: ErrorCode::Unknown("UNSUPPORTED".into()),
        message: format!("this backend can't do this: {what}"),
        retryable: false,
        retry_after_ms: None,
    }
}

#[cfg(test)]
mod error_tests {
    use super::*;

    fn error(status: u16, code: &str, message: &str) -> BackendError {
        BackendError {
            status,
            code: ErrorCode::Unknown(code.into()),
            message: message.into(),
            retryable: false,
            retry_after_ms: None,
        }
    }

    #[test]
    fn a_view_follows_the_same_rule_as_core_errors() {
        for (status, code) in [(413, "UNKNOWN"), (500, "INTERNAL"), (0, "CLIENT_TLS")] {
            let view = error(status, code, "<html></html>").view();
            assert_eq!((view.code.as_str(), view.message.as_str()), (code, ""));
        }
        assert_eq!(error(403, "FORBIDDEN", "No").view().message, "No");
    }

    #[test]
    fn cores_own_words_are_shown_whatever_the_answer_was() {
        for (status, code, kept) in [
            (502, "UNKNOWN", "FAILED"),
            (500, "INTERNAL", "FAILED"),
            (409, "CONFLICT", "CONFLICT"),
        ] {
            let mut answer = error(status, code, "<html></html>");
            answer.say("Saved the channel, not permissions.".into());
            let view = answer.view();
            assert_eq!(view.code, kept);
            assert_eq!(view.message, "Saved the channel, not permissions.");
        }
    }
}

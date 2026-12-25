//! Files on their way to a message.

use super::{ErrorView, MessageLink};
use std::path::PathBuf;

/// A file to send with a message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftFile {
    pub name: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

/// `Core::outgoing`: what this client has sent and the server doesn't fully have yet, in every
/// conversation, loaded or not. `ViewKey::Outgoing` says when to read it again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutgoingView {
    /// Messages the server hasn't acknowledged yet, failed ones left out.
    pub pending_sends: u32,
    /// Files not attached to their message yet, in the order they were sent.
    pub files: Vec<OutgoingFileView>,
}

/// One file of [`OutgoingView`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingFileView {
    pub client_nonce: String,
    /// [`super::UploadView::id`], for `Core::retry_upload` and `Core::remove_upload`.
    pub upload_id: u64,
    /// Where its message is: a channel or DM, with the message's id once the server has it. A
    /// thread reply's is the thread itself only when core never learnt where the thread is.
    pub link: MessageLink,
    /// Set for a thread reply: opening it opens this thread.
    pub parent_message_id: Option<String>,
    pub name: String,
    pub size_bytes: u64,
    pub sent_bytes: u64,
    pub state: OutgoingState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum OutgoingState {
    /// Not started: its message isn't acknowledged, an earlier file is going up, or it waits for
    /// the network to try again by itself.
    #[default]
    Waiting,
    Sending,
    /// Uploaded, being attached to the message: it can't be removed now.
    Attaching,
    /// It, or its message's send, failed.
    Failed {
        error: ErrorView,
    },
}

/// A file to send with a message. Unlike [`DraftFile`] it can be read from disk as it uploads, so
/// a large file is never held in memory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutgoingFile {
    pub name: String,
    pub mime_type: String,
    pub body: FileBody,
}

/// Where an [`OutgoingFile`]'s bytes are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileBody {
    Bytes(Vec<u8>),
    /// A file, opened and measured again at each upload attempt.
    Path {
        path: PathBuf,
        /// The file is the sender's own copy: core deletes it once it is attached, removed or the
        /// session ends. Core takes it over only for a send it accepts, so a refused one leaves it.
        delete_when_done: bool,
    },
}

impl FileBody {
    /// The size now, for what the row shows; 0 for a file that can't be read, which the upload
    /// then says. An attempt measures the file again itself. Asks the disk, which can block.
    pub(crate) fn size(&self) -> u64 {
        match self {
            Self::Bytes(bytes) => bytes.len() as u64,
            Self::Path { path, .. } => std::fs::metadata(path).map_or(0, |meta| meta.len()),
        }
    }
}

impl Default for FileBody {
    fn default() -> Self {
        Self::Bytes(Vec::new())
    }
}

impl From<DraftFile> for OutgoingFile {
    fn from(file: DraftFile) -> Self {
        Self {
            name: file.name,
            mime_type: file.mime_type,
            body: FileBody::Bytes(file.bytes),
        }
    }
}

/// A MIME type from a file name's extension: the common ones, and octet-stream for the rest.
pub fn mime_for(name: &str) -> String {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "log" | "md" => "text/plain",
        "json" => "application/json",
        "zip" => "application/zip",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "ogv" => "video/ogg",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
    .to_owned()
}

/// A file of this client's on its way to a message it sent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UploadView {
    /// Stable while the others come and go, so Retry and Remove name this file, not a place.
    pub id: u64,
    pub name: String,
    pub size_bytes: u64,
    pub sent_bytes: u64,
    /// Why it stopped, until it's retried or removed.
    pub failed: Option<ErrorView>,
}

/// Part of a file, and the whole file's size when the server said it: enough for a client to write
/// an opened file without holding all of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileRange {
    pub bytes: Vec<u8>,
    pub size: Option<u64>,
}

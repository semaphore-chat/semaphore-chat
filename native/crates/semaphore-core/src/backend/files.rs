//! Files: downloads, uploads and attachments.

use async_trait::async_trait;
use semaphore_wire::types as wire;
use std::sync::Arc;

use super::{BackendError, BackendResult, FileUpload, UploadProgress, unsupported};
use crate::model::FileRange;

/// Why a streaming download's writer stopped before the file was complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileWriteError {
    /// The user cancelled, or the session ended.
    Cancelled,
    /// Writing where the user chose failed: no permission.
    Permission,
    /// The disk is full.
    Full,
    /// Any other write failure.
    Other,
}

/// Where a streamed file's bytes go as they arrive: a file on disk, or a test's buffer.
#[async_trait]
pub trait FileWriter: Send + Sync {
    /// The whole file's length in bytes, when the server says; `None` when it doesn't.
    async fn set_length(&self, length: Option<u64>) -> Result<(), FileWriteError>;
    /// Appends `bytes` at the end of what has been written so far.
    async fn write(&self, bytes: &[u8]) -> Result<(), FileWriteError>;
    /// Throws away what was written, to start again from the file's first byte.
    async fn restart(&self) -> Result<(), FileWriteError>;
    /// The download is waiting before another try. The next call to a method above ends it.
    fn paused(&self, _why: DownloadPause) {}
}

/// Why a download isn't receiving bytes for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadPause {
    /// The server asked to be asked again later.
    Waiting,
    /// The connection broke or couldn't be made.
    Reconnecting,
}

/// Why a streamed file didn't arrive whole.
#[derive(Debug, Clone, PartialEq)]
pub enum FileDownloadError {
    /// The server or the connection failed.
    Backend(BackendError),
    /// The writer stopped: the user cancelled, or writing failed.
    Write(FileWriteError),
}

impl From<BackendError> for FileDownloadError {
    fn from(error: BackendError) -> Self {
        Self::Backend(error)
    }
}

/// Part of [`Backend`](super::Backend).
#[async_trait]
pub trait FilesBackend: Send + Sync {
    // Files
    async fn file_controller_get_file(&self, id: String) -> BackendResult<Vec<u8>>;
    async fn file_controller_get_file_thumbnail(&self, id: String) -> BackendResult<Vec<u8>>;

    /// Bytes `start..=end` of `id` (`GET /api/file/{id}` with `Range`), for a client that writes
    /// an opened file as it arrives instead of holding all of it.
    async fn file_controller_get_file_range(
        &self,
        _id: String,
        _start: u64,
        _end: u64,
    ) -> BackendResult<FileRange> {
        Err(unsupported("ranged file reads"))
    }

    /// Streams `id`'s bytes to `writer` as they arrive (`GET /api/file/{id}`), resuming with a
    /// `Range` request after a break, and checking the whole length at the end.
    async fn file_controller_stream_file(
        &self,
        _id: String,
        _writer: Arc<dyn FileWriter>,
    ) -> Result<(), FileDownloadError> {
        Err(unsupported("streaming file downloads").into())
    }

    /// `POST /api/file-upload`, multipart. `progress` hears the bytes sent so far.
    async fn file_upload_controller_upload_file(
        &self,
        _file: FileUpload,
        _progress: UploadProgress,
    ) -> BackendResult<wire::FileUploadResponseDto> {
        Err(unsupported("uploading files"))
    }

    /// `POST /api/messages/{id}/attachments`: attaches an uploaded file, or with no file releases
    /// one of the message's pending slots.
    async fn messages_controller_add_attachment(
        &self,
        _id: String,
        _body: wire::AddAttachmentDto,
    ) -> BackendResult<wire::MessageDto> {
        Err(unsupported("attaching files"))
    }
}

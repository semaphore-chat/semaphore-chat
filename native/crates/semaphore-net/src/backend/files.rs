//! [`HttpBackend`] for [`FilesBackend`].

use async_trait::async_trait;
use semaphore_api::{Client, ResponseValue};
use semaphore_core::backend::{BackendResult, FilesBackend};
use semaphore_wire::types as wire;

use super::*;

impl HttpBackend {
    /// Bytes `start..=end` of file `id` (`GET /api/file/{id}` with `Range`), for the attachment
    /// player's range reader. Bearer token, retried once after a refresh like every call; other
    /// retries are the caller's, which knows whether the bytes are still wanted.
    pub async fn file_range(
        &self,
        id: &str,
        start: u64,
        end: u64,
    ) -> BackendResult<semaphore_api::FileRange> {
        rpc!(self, c => c.file_controller_get_file_range(id, start, end))
    }
}

#[async_trait]
impl FilesBackend for HttpBackend {
    async fn file_controller_get_file(&self, id: String) -> BackendResult<Vec<u8>> {
        let id = id.as_str();
        bytes(rpc!(self, c => c.file_controller_get_file(id))?).await
    }

    async fn file_controller_get_file_thumbnail(&self, id: String) -> BackendResult<Vec<u8>> {
        let id = id.as_str();
        bytes(rpc!(self, c => c.file_controller_get_file_thumbnail(id))?).await
    }

    async fn file_controller_get_file_range(
        &self,
        id: String,
        start: u64,
        end: u64,
    ) -> BackendResult<semaphore_core::model::FileRange> {
        let range = self.file_range(&id, start, end).await?;
        Ok(semaphore_core::model::FileRange {
            bytes: range.bytes,
            size: range.size,
        })
    }

    async fn file_controller_stream_file(
        &self,
        id: String,
        writer: std::sync::Arc<dyn semaphore_core::backend::FileWriter>,
    ) -> Result<(), semaphore_core::backend::FileDownloadError> {
        self.stream_file(&id, writer).await
    }

    /// On a client of its own, with no read deadline: `upload::send` watches that the file keeps
    /// moving instead. Retried once after a refresh, as other calls are, reading the file again.
    async fn file_upload_controller_upload_file(
        &self,
        file: semaphore_core::backend::FileUpload,
        progress: semaphore_core::backend::UploadProgress,
    ) -> BackendResult<wire::FileUploadResponseDto> {
        let mut refreshed = false;
        loop {
            let (client, seen, can_refresh) = {
                let state = self.inner.lock();
                let url = state
                    .server_url
                    .clone()
                    .ok_or_else(|| failure("no server URL is set"))?;
                let client = self
                    .inner
                    .build_uploader(&url, state.access.as_ref())
                    .ok_or_else(|| failure("cannot build the HTTP client"))?;
                (client, state.seen(), state.refresh.is_some())
            };
            let error =
                match upload::send(&client, &file, progress.clone(), self.inner.timeouts).await {
                    Ok(value) => return Ok(value),
                    Err(error) => error,
                };
            if refreshed || !can_refresh || !is_unauthenticated(&error) {
                return Err(error);
            }
            refreshed = true;
            self.refresh_shared(seen, None).await?;
            // The file starts over.
            progress(0);
        }
    }

    async fn messages_controller_add_attachment(
        &self,
        id: String,
        body: wire::AddAttachmentDto,
    ) -> BackendResult<wire::MessageDto> {
        let (id, body) = (id.as_str(), &body);
        rpc!(self, c => c.messages_controller_add_attachment(id, body))
    }
}

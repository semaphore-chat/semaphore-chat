//! `POST /api/file-upload`, which progenitor cannot generate because the contract declares
//! it as `multipart/form-data`.

use progenitor_client::{ClientInfo, Error};
use semaphore_wire::{enums::ResourceType, types::FileUploadResponseDto};

use crate::{
    Client,
    error::{ApiError, from_progenitor},
};

/// One file to upload.
pub struct UploadFile<'a> {
    pub filename: &'a str,
    pub mime_type: &'a str,
    pub bytes: &'a [u8],
}

impl Client {
    /// Uploads one file and returns the record the server stored.
    pub async fn upload_file(
        &self,
        file: UploadFile<'_>,
        resource_type: &ResourceType,
        resource_id: Option<&str>,
    ) -> Result<FileUploadResponseDto, ApiError> {
        let part = reqwest::multipart::Part::bytes(file.bytes.to_vec())
            .file_name(file.filename.to_owned())
            .mime_str(file.mime_type)
            .map_err(|error| local_error(error.to_string()))?;
        let mut form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("resourceType", resource_type.as_str().into_owned());
        if let Some(resource_id) = resource_id {
            form = form.text("resourceId", resource_id.to_owned());
        }

        let started = std::time::Instant::now();
        let response = self
            .client()
            .post(format!("{}/api/file-upload", self.baseurl()))
            .header("api-version", Self::api_version())
            .multipart(form)
            .send()
            .await;
        let status = response
            .as_ref()
            .map_or(0, |response| response.status().as_u16());
        crate::log_request(
            "POST",
            "/api/file-upload",
            status,
            started.elapsed().as_millis(),
        );

        let response = match response {
            Ok(response) if response.status().is_success() => response,
            Ok(response) => return Err(from_progenitor(Error::UnexpectedResponse(response)).await),
            Err(error) => return Err(from_progenitor(Error::CommunicationError(error)).await),
        };

        match response.json().await {
            Ok(file) => Ok(file),
            Err(error) => Err(from_progenitor(Error::ResponseBodyError(error)).await),
        }
    }
}

impl Client {
    /// [`upload_file`](Self::upload_file) with the file's bytes as a stream of exactly `length`
    /// bytes, so the caller can read them as they go. Fails as the generated calls do, so a caller
    /// can refresh and retry the same way.
    // The generated calls' error type, so `HttpBackend` refreshes and retries this the same way.
    #[allow(clippy::result_large_err)]
    pub async fn upload_file_streamed<S>(
        &self,
        filename: &str,
        mime_type: &str,
        length: u64,
        chunks: S,
        resource_type: &ResourceType,
        resource_id: Option<&str>,
    ) -> Result<progenitor_client::ResponseValue<FileUploadResponseDto>, Error<()>>
    where
        S: futures_util::Stream<Item = std::io::Result<Vec<u8>>> + Send + 'static,
    {
        // reqwest wants a `Sync` stream; a mutex that is only ever locked by the one reader is.
        let chunks = std::sync::Mutex::new(Box::pin(chunks));
        let chunks = futures_util::stream::poll_fn(move |context| {
            chunks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .as_mut()
                .poll_next(context)
        });
        let part = reqwest::multipart::Part::stream_with_length(
            reqwest::Body::wrap_stream(chunks),
            length,
        )
        .file_name(filename.to_owned())
        .mime_str(mime_type)
        .map_err(|error| Error::InvalidRequest(error.to_string()))?;
        let mut form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("resourceType", resource_type.as_str().into_owned());
        if let Some(resource_id) = resource_id {
            form = form.text("resourceId", resource_id.to_owned());
        }
        let started = std::time::Instant::now();
        let response = self
            .client()
            .post(format!("{}/api/file-upload", self.baseurl()))
            .header("api-version", Self::api_version())
            .multipart(form)
            .send()
            .await;
        let status = response
            .as_ref()
            .map_or(0, |response| response.status().as_u16());
        crate::log_request(
            "POST",
            "/api/file-upload",
            status,
            started.elapsed().as_millis(),
        );
        let response = response.map_err(Error::CommunicationError)?;
        if response.status().is_success() {
            progenitor_client::ResponseValue::from_response(response).await
        } else {
            Err(Error::UnexpectedResponse(response))
        }
    }
}

/// A failure before any request went out: no status, and nothing to retry.
fn local_error(message: String) -> ApiError {
    ApiError {
        status: 0,
        code: semaphore_wire::enums::ErrorCode::Unknown(String::from("UNKNOWN")),
        message,
        retryable: false,
        retry_after_ms: None,
    }
}

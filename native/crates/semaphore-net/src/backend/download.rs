//! Streaming one file download: written as the bytes arrive, resumed with `Range` after a break.
//!
//! One request has no total deadline: only the client's read deadline (`Timeouts::read`, 30 s by
//! default), which starts over with every byte that arrives. A connection that breaks midway
//! resumes from the bytes already written, at most [`MAX_TRIES_WITHOUT_PROGRESS`] tries in a row
//! that add nothing. A server that ignores `Range` (answers 200) starts over from the first byte,
//! as does one whose `Range` answer is for another file (a different ETag or length). A 429 is
//! retried after its `Retry-After`. The whole length is checked at the end.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{CONTENT_RANGE, ETAG, RANGE};
use semaphore_api::ClientInfo as _;
use semaphore_core::backend::{BackendError, FileDownloadError, FileWriter};
use semaphore_wire::enums::ErrorCode;

use super::{HttpBackend, failure, is_unauthenticated, session_changed};

/// Tries in a row that write no new bytes before a download gives up.
const MAX_TRIES_WITHOUT_PROGRESS: u32 = 5;
/// The longest a server's `Retry-After` is honored.
const MAX_RETRY_AFTER_MS: u64 = 15 * 60_000;
/// Wait before retrying a transient failure that gave no `Retry-After`.
const RETRY_PAUSE: Duration = Duration::from_millis(250);

impl HttpBackend {
    /// Streams `/api/file/{id}` into `writer`.
    pub(super) async fn stream_file(
        &self,
        id: &str,
        writer: Arc<dyn FileWriter>,
    ) -> Result<(), FileDownloadError> {
        let path = format!("/api/file/{}", encode_segment(id));
        self.stream_path(path, writer, true).await.map(|_| ())
    }

    /// `GET` `path`, writing its body as it arrives; returns the response's `Content-Type`. A 503
    /// is tried again here only when `retry_busy` says so: the replay download handles a busy
    /// server itself, with its busy notice.
    pub(super) async fn stream_path(
        &self,
        path: String,
        writer: Arc<dyn FileWriter>,
        retry_busy: bool,
    ) -> Result<Option<String>, FileDownloadError> {
        let mut progress = Progress::default();
        loop {
            let (client, seen) = self.snapshot().map_err(FileDownloadError::Backend)?;
            match progress.generation {
                None => progress.generation = Some(seen.generation),
                Some(generation) if generation != seen.generation => {
                    return Err(FileDownloadError::Backend(session_changed()));
                }
                Some(_) => {}
            }
            let url = format!("{}{}", client.baseurl(), path);
            let start = progress.written;
            let mut restarted = false;
            let mut request = client.client().get(&url);
            if progress.written > 0 {
                request = request.header(RANGE, format!("bytes={}-", progress.written));
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(error) => {
                    let error = transport_error(error);
                    retry_after(&mut progress, start, restarted, error, Some(RETRY_PAUSE)).await?;
                    continue;
                }
            };
            match response.status().as_u16() {
                200 => {
                    let total = response.content_length();
                    let etag = response_etag(&response);
                    if let Some(content_type) = response_content_type(&response) {
                        progress.content_type = Some(content_type);
                    }
                    if progress.written > 0 {
                        // The server ignored Range: the whole file starts again.
                        writer.restart().await.map_err(FileDownloadError::Write)?;
                        progress.start_over();
                        restarted = true;
                    }
                    progress.total = total;
                    progress.etag = etag;
                    writer
                        .set_length(progress.total)
                        .await
                        .map_err(FileDownloadError::Write)?;
                    match write_body(response, &writer, &mut progress).await {
                        Ok(()) => return Ok(progress.content_type.clone()),
                        Err(FileDownloadError::Write(reason)) => {
                            return Err(FileDownloadError::Write(reason));
                        }
                        Err(FileDownloadError::Backend(error)) => {
                            if !retryable(&error, retry_busy) {
                                return Err(FileDownloadError::Backend(error));
                            }
                            retry_after(&mut progress, start, restarted, error, Some(RETRY_PAUSE))
                                .await?;
                            continue;
                        }
                    }
                }
                206 => {
                    let Some(range) = response
                        .headers()
                        .get(CONTENT_RANGE)
                        .and_then(|value| value.to_str().ok())
                        .and_then(parse_content_range)
                    else {
                        let mut error = failure("the server sent an invalid Content-Range");
                        error.retryable = false;
                        return Err(FileDownloadError::Backend(error));
                    };
                    let etag = response_etag(&response);
                    if let Some(content_type) = response_content_type(&response) {
                        progress.content_type = Some(content_type);
                    }
                    let changed = range.start != progress.written
                        || another_file(
                            progress.etag.as_deref(),
                            etag.as_deref(),
                            progress.total,
                            range.total,
                        );
                    if changed {
                        writer.restart().await.map_err(FileDownloadError::Write)?;
                        progress.start_over();
                        restarted = true;
                        let error = failure("the file changed while it was downloading");
                        retry_after(&mut progress, start, restarted, error, None).await?;
                        continue;
                    }
                    if progress.total.is_none() {
                        progress.total = range.total;
                    }
                    if progress.etag.is_none() {
                        progress.etag = etag;
                    }
                    writer
                        .set_length(progress.total)
                        .await
                        .map_err(FileDownloadError::Write)?;
                    match write_body(response, &writer, &mut progress).await {
                        Ok(()) => return Ok(progress.content_type.clone()),
                        Err(FileDownloadError::Write(reason)) => {
                            return Err(FileDownloadError::Write(reason));
                        }
                        Err(FileDownloadError::Backend(error)) => {
                            if !retryable(&error, retry_busy) {
                                return Err(FileDownloadError::Backend(error));
                            }
                            retry_after(&mut progress, start, restarted, error, Some(RETRY_PAUSE))
                                .await?;
                            continue;
                        }
                    }
                }
                416 => {
                    if progress.written > 0 {
                        // A range past the end: the file is shorter now, so it changed.
                        writer.restart().await.map_err(FileDownloadError::Write)?;
                        progress.start_over();
                        restarted = true;
                        let error = failure("the file changed while it was downloading");
                        retry_after(&mut progress, start, restarted, error, None).await?;
                        continue;
                    }
                    return Err(FileDownloadError::Backend(refused(response).await));
                }
                _ => {
                    let error = refused(response).await;
                    if is_unauthenticated(&error) && !progress.refreshed {
                        let can_refresh = {
                            let state = self.inner.lock();
                            if state.generation != seen.generation {
                                return Err(FileDownloadError::Backend(session_changed()));
                            }
                            state.refresh.is_some()
                        };
                        if can_refresh {
                            progress.refreshed = true;
                            self.refresh_shared(seen, None)
                                .await
                                .map_err(FileDownloadError::Backend)?;
                            continue;
                        }
                    }
                    if retryable(&error, retry_busy) {
                        let wait = retry_wait(&error);
                        retry_after(&mut progress, start, restarted, error, Some(wait)).await?;
                        continue;
                    }
                    return Err(FileDownloadError::Backend(error));
                }
            }
        }
    }
}

#[derive(Default)]
struct Progress {
    written: u64,
    total: Option<u64>,
    etag: Option<String>,
    /// Tries in a row that added no bytes.
    no_progress: u32,
    refreshed: bool,
    generation: Option<u64>,
    content_type: Option<String>,
}

impl Progress {
    /// Starts again from the file's first byte, throwing away what was written.
    fn start_over(&mut self) {
        self.written = 0;
        self.total = None;
        self.etag = None;
        self.content_type = None;
    }

    /// Whether another try is allowed after a failed attempt that started at `start`.
    fn may_try_again(&mut self, start: u64, restarted: bool) -> bool {
        if self.written > start && !restarted {
            self.no_progress = 0;
        } else {
            self.no_progress += 1;
        }
        self.no_progress < MAX_TRIES_WITHOUT_PROGRESS
    }
}

/// Decides whether to try again after a failure, waiting first when asked.
async fn retry_after(
    progress: &mut Progress,
    start: u64,
    restarted: bool,
    error: BackendError,
    wait: Option<Duration>,
) -> Result<(), FileDownloadError> {
    if !progress.may_try_again(start, restarted) {
        return Err(FileDownloadError::Backend(error));
    }
    if let Some(wait) = wait {
        tokio::time::sleep(wait).await;
    }
    Ok(())
}

/// Writes the response's body to `writer`, checking the whole length at the end.
async fn write_body(
    mut response: reqwest::Response,
    writer: &Arc<dyn FileWriter>,
    progress: &mut Progress,
) -> Result<(), FileDownloadError> {
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if let Some(total) = progress.total
                    && chunk.len() as u64 > total.saturating_sub(progress.written)
                {
                    let mut error = failure("the server sent more than the file's length");
                    error.retryable = false;
                    return Err(FileDownloadError::Backend(error));
                }
                writer
                    .write(&chunk)
                    .await
                    .map_err(FileDownloadError::Write)?;
                progress.written += chunk.len() as u64;
            }
            Ok(None) => break,
            Err(error) => return Err(FileDownloadError::Backend(transport_error(error))),
        }
    }
    if let Some(total) = progress.total
        && progress.written < total
    {
        return Err(FileDownloadError::Backend(BackendError {
            status: 0,
            code: ErrorCode::Unknown("UNKNOWN".into()),
            message: "the download was cut short".into(),
            retryable: true,
            retry_after_ms: None,
        }));
    }
    Ok(())
}

/// Whether a failed attempt is worth trying again.
fn retryable(error: &BackendError, retry_busy: bool) -> bool {
    error.status == 0
        || error.retryable
        || matches!(error.status, 408 | 429 | 502 | 504)
        || (retry_busy && error.status == 503)
}

/// How long to wait before another try.
fn retry_wait(error: &BackendError) -> Duration {
    match error.retry_after_ms {
        Some(ms) => Duration::from_millis(ms.min(MAX_RETRY_AFTER_MS)),
        None if error.status == 429 || error.status == 503 => Duration::from_secs(1),
        None => RETRY_PAUSE,
    }
}

/// A failed transport: retryable, and a timeout as a stall.
fn transport_error(error: reqwest::Error) -> BackendError {
    BackendError {
        status: 0,
        code: ErrorCode::Unknown("UNKNOWN".into()),
        message: if error.is_timeout() {
            "the download stalled".into()
        } else {
            error.to_string()
        },
        retryable: true,
        retry_after_ms: None,
    }
}

/// The server's refusal, its body read as the contract's error.
async fn refused(response: reqwest::Response) -> BackendError {
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let body = response.text().await.unwrap_or_default();
    let error = semaphore_api::error::from_response(status, &headers, &body);
    BackendError {
        status: error.status,
        code: error.code,
        message: error.message,
        retryable: error.retryable,
        retry_after_ms: error.retry_after_ms,
    }
}

fn response_etag(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn response_content_type(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ContentRange {
    start: u64,
    end: u64,
    total: Option<u64>,
}

fn parse_content_range(value: &str) -> Option<ContentRange> {
    let rest = value.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let total = match total.trim() {
        "*" => None,
        total => Some(total.parse().ok()?),
    };
    let (start, end) = range.trim().split_once('-')?;
    Some(ContentRange {
        start: start.trim().parse().ok()?,
        end: end.trim().parse().ok()?,
        total,
    })
}

/// Whether a `Range` answer is for another file: a different ETag, or a different length when
/// neither or only one side gave one.
fn another_file(
    old_etag: Option<&str>,
    new_etag: Option<&str>,
    old_total: Option<u64>,
    new_total: Option<u64>,
) -> bool {
    if let (Some(old), Some(new)) = (old_etag, new_etag)
        && old != new
    {
        return true;
    }
    if let (Some(old), Some(new)) = (old_total, new_total)
        && old != new
    {
        return true;
    }
    false
}

/// Percent-encodes one path segment, as the generated client's `encode_path` does.
fn encode_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_is_read_with_or_without_a_total() {
        assert_eq!(
            parse_content_range("bytes 10-19/100"),
            Some(ContentRange {
                start: 10,
                end: 19,
                total: Some(100)
            })
        );
        assert_eq!(
            parse_content_range("bytes 0-0/*"),
            Some(ContentRange {
                start: 0,
                end: 0,
                total: None
            })
        );
        for bad in ["", "items 0-1/2", "bytes 1/2", "bytes a-b/2", "bytes 0-1/x"] {
            assert_eq!(parse_content_range(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_changed_etag_or_length_is_another_file() {
        assert!(another_file(Some("\"a\""), Some("\"b\""), None, None));
        assert!(another_file(None, None, Some(10), Some(11)));
        assert!(!another_file(
            Some("\"a\""),
            Some("\"a\""),
            Some(10),
            Some(10)
        ));
        assert!(!another_file(None, Some("\"a\""), Some(10), Some(10)));
    }
}

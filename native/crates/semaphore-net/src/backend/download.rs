//! Streaming one file download: written as the bytes arrive, resumed with `Range` after a break.
//!
//! One request has no total deadline: only the client's read deadline (`Timeouts::read`, 30 s by
//! default), which starts over with every byte that arrives. A connection that breaks midway
//! resumes from the bytes already written. Tries that add nothing are spaced 1, 2, 4, 8, 16 and
//! 30 s apart, and give up after about two minutes ([`Backoff`]). A server that ignores `Range`
//! (answers 200) starts over from the first byte, as does one whose `Range` answer is for another
//! file (a different ETag or length). A `Retry-After` of up to a minute is waited out; a longer
//! one fails the download. The writer is told while it waits ([`FileWriter::paused`]). The whole
//! length is checked at the end.

use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::{CONTENT_RANGE, ETAG, RANGE};
use semaphore_api::ClientInfo as _;
use semaphore_core::backend::{BackendError, DownloadPause, FileDownloadError, FileWriter};
use semaphore_wire::enums::ErrorCode;

use super::{HttpBackend, failure, is_unauthenticated, session_changed};

/// The pauses between tries that add no bytes, in `Timeouts::download_step`s; the last repeats.
const PAUSES: [u32; 6] = [1, 2, 4, 8, 16, 30];
/// Steps without progress after which a download gives up: about two minutes.
const GIVE_UP_AFTER: u32 = 120;
/// The most one failed try counts towards [`GIVE_UP_AFTER`]: a machine that slept through a
/// request doesn't come back to a download already given up.
const MOST_PER_TRY: u32 = 30;
/// The longest a server's `Retry-After` is waited out.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
/// Wait before resuming a connection that broke after adding bytes.
const RESUME_PAUSE: Duration = Duration::from_millis(250);

/// How long a download has gone without progress, counted in tries and pauses rather than clock
/// time, so sleep isn't counted.
struct Backoff {
    step: Duration,
    failures: usize,
    spent: Duration,
}

impl Backoff {
    fn new(step: Duration) -> Self {
        Self {
            step,
            failures: 0,
            spent: Duration::ZERO,
        }
    }

    /// The pause before another try, after one that `took` this long, or `None` to give up.
    fn after_failure(
        &mut self,
        progressed: bool,
        took: Duration,
        retry_after: Option<Duration>,
    ) -> Option<Duration> {
        if progressed {
            *self = Self::new(self.step);
            return Some(retry_after.unwrap_or(RESUME_PAUSE));
        }
        self.spent += took.min(self.step * MOST_PER_TRY);
        if self.spent >= self.step * GIVE_UP_AFTER {
            return None;
        }
        let step = self.step * PAUSES[self.failures.min(PAUSES.len() - 1)];
        let pause = step.max(retry_after.unwrap_or_default());
        self.failures += 1;
        self.spent += pause;
        Some(pause)
    }
}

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
        let mut progress = Progress::new(self.inner.timeouts.download_step);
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
            let tried = Instant::now();
            let mut restarted = false;
            let mut request = client.client().get(&url);
            if progress.written > 0 {
                request = request.header(RANGE, format!("bytes={}-", progress.written));
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(error) => {
                    let error = transport_error(error);
                    let attempt = Attempt {
                        start,
                        tried,
                        restarted,
                    };
                    retry_after(&mut progress, attempt, error, &writer).await?;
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
                            let attempt = Attempt {
                                start,
                                tried,
                                restarted,
                            };
                            retry_after(&mut progress, attempt, error, &writer).await?;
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
                        let attempt = Attempt {
                            start,
                            tried,
                            restarted,
                        };
                        retry_after(&mut progress, attempt, error, &writer).await?;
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
                            let attempt = Attempt {
                                start,
                                tried,
                                restarted,
                            };
                            retry_after(&mut progress, attempt, error, &writer).await?;
                            continue;
                        }
                    }
                }
                416 => {
                    // Every byte had arrived before the connection broke.
                    if progress.written > 0 && past_the_end(&response) == Some(progress.written) {
                        return Ok(progress.content_type.clone());
                    }
                    if progress.written > 0 {
                        // A range past the end: the file is shorter now, so it changed.
                        writer.restart().await.map_err(FileDownloadError::Write)?;
                        progress.start_over();
                        restarted = true;
                        let error = failure("the file changed while it was downloading");
                        let attempt = Attempt {
                            start,
                            tried,
                            restarted,
                        };
                        retry_after(&mut progress, attempt, error, &writer).await?;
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
                            match self.refresh_shared(seen, None).await {
                                Ok(_) => progress.refreshed = true,
                                Err(error) if retryable(&error, true) => {
                                    let attempt = Attempt {
                                        start,
                                        tried,
                                        restarted,
                                    };
                                    retry_after(&mut progress, attempt, error, &writer).await?;
                                }
                                Err(error) => return Err(FileDownloadError::Backend(error)),
                            }
                            continue;
                        }
                    }
                    if retryable(&error, retry_busy) {
                        let attempt = Attempt {
                            start,
                            tried,
                            restarted,
                        };
                        retry_after(&mut progress, attempt, error, &writer).await?;
                        continue;
                    }
                    return Err(FileDownloadError::Backend(error));
                }
            }
        }
    }
}

struct Progress {
    written: u64,
    total: Option<u64>,
    etag: Option<String>,
    backoff: Backoff,
    refreshed: bool,
    generation: Option<u64>,
    content_type: Option<String>,
}

impl Progress {
    fn new(step: Duration) -> Self {
        Self {
            written: 0,
            total: None,
            etag: None,
            backoff: Backoff::new(step),
            refreshed: false,
            generation: None,
            content_type: None,
        }
    }

    /// Starts again from the file's first byte, throwing away what was written.
    fn start_over(&mut self) {
        self.written = 0;
        self.total = None;
        self.etag = None;
        self.content_type = None;
    }
}

/// One try: where it started, when, and whether it threw away what was written.
#[derive(Clone, Copy)]
struct Attempt {
    start: u64,
    tried: Instant,
    restarted: bool,
}

/// Decides whether to try again after a failure, and waits first, telling the writer why.
async fn retry_after(
    progress: &mut Progress,
    attempt: Attempt,
    error: BackendError,
    writer: &Arc<dyn FileWriter>,
) -> Result<(), FileDownloadError> {
    let asked = error.retry_after_ms.map(Duration::from_millis);
    if asked.is_some_and(|wait| wait > MAX_RETRY_AFTER) {
        return Err(FileDownloadError::Backend(error));
    }
    let progressed = progress.written > attempt.start && !attempt.restarted;
    let Some(pause) = progress
        .backoff
        .after_failure(progressed, attempt.tried.elapsed(), asked)
    else {
        return Err(FileDownloadError::Backend(error));
    };
    let why = if asked.is_some() || matches!(error.status, 429 | 503) {
        DownloadPause::Waiting
    } else {
        DownloadPause::Reconnecting
    };
    // A quick resume after bytes arrived is not worth saying.
    if pause > RESUME_PAUSE {
        writer.paused(why);
    }
    tokio::time::sleep(pause).await;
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
                // Progress: a token that expires later may be refreshed again.
                progress.refreshed = false;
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
    // A busy replay is core's to ask again, with its busy notice.
    if error.status == 503 && !retry_busy {
        return false;
    }
    error.status == 0
        || error.retryable
        || matches!(error.status, 408 | 429 | 502 | 504)
        || error.status == 503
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

/// The file's length, as a 416 gives it (`Content-Range: bytes */N`).
fn past_the_end(response: &reqwest::Response) -> Option<u64> {
    let value = response.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    let rest = value.trim().strip_prefix("bytes")?.trim_start();
    rest.strip_prefix("*/")?.trim().parse().ok()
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

    /// Tries that fail at once are paused 1, 2, 4, 8, 16 then 30 s, and end after two minutes.
    #[test]
    fn tries_without_progress_back_off_and_give_up_after_two_minutes() {
        let mut backoff = Backoff::new(Duration::from_secs(1));
        let pauses: Vec<u64> = std::iter::from_fn(|| {
            backoff
                .after_failure(false, Duration::ZERO, None)
                .map(|pause| pause.as_secs())
        })
        .collect();
        assert_eq!(pauses, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn progress_starts_the_pauses_again_and_sleep_is_not_counted() {
        let mut backoff = Backoff::new(Duration::from_secs(1));
        for _ in 0..5 {
            backoff.after_failure(false, Duration::ZERO, None).unwrap();
        }
        backoff
            .after_failure(true, Duration::from_secs(1), None)
            .unwrap();
        // A try the machine slept through counts as half a minute, not as hours.
        let night = Duration::from_secs(8 * 60 * 60);
        assert_eq!(
            backoff.after_failure(false, night, None),
            Some(Duration::from_secs(1))
        );
    }

    #[test]
    fn a_retry_after_is_the_pause() {
        let mut backoff = Backoff::new(Duration::from_secs(1));
        let asked = Some(Duration::from_secs(60));
        assert_eq!(backoff.after_failure(false, Duration::ZERO, asked), asked);
        assert_eq!(backoff.after_failure(false, Duration::ZERO, asked), asked);
        assert_eq!(backoff.after_failure(false, Duration::ZERO, asked), None);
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

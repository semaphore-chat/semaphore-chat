//! `GET /api/file/{id}` and `GET /api/livekit/replay/preview/snapshot/{id}` with a `Range`
//! header, by hand: the contract has no way to describe a 206 body, so the generated calls read
//! the whole file. The backend's `FileController.getFile` and Express's `sendFile` (the snapshot)
//! answer a range with 206 and `Content-Range: bytes start-end/size`.

use crate::Client;
use progenitor_client::{ClientInfo, Error, ResponseValue, encode_path};
use reqwest::header::{CONTENT_RANGE, RANGE};

/// The largest file taken from a server that ignores `Range` (200). Readers ask for 256 KiB or
/// 2 MiB at a time and each such answer starts at the file's first byte, so the cost grows with
/// the square of the size: at this size, at most 16 answers and 64 MiB for a whole file.
pub const MAX_WHOLE_FILE: u64 = 4 << 20;

/// What a ranged read says of a larger one; fit to show. [`crate::from_progenitor`] gives the
/// error it comes in the code [`crate::error::CLIENT_NO_RANGE`].
pub const NO_RANGE_MESSAGE: &str = "This server doesn't support partial downloads";

/// The wanted bytes of a body read as a stream: `skip` passed over, then at most `take` kept.
struct Window {
    skip: u64,
    take: u64,
    bytes: Vec<u8>,
}

impl Window {
    fn new(start: u64, end: u64) -> Self {
        Self {
            skip: start,
            take: end
                .checked_sub(start)
                .map_or(0, |span| span.saturating_add(1)),
            bytes: Vec::new(),
        }
    }

    fn full(&self) -> bool {
        self.bytes.len() as u64 == self.take
    }

    /// Takes the next chunk; true when it ran on past the window.
    fn push(&mut self, chunk: &[u8]) -> bool {
        let skipped = self.skip.min(chunk.len() as u64);
        self.skip -= skipped;
        let chunk = &chunk[skipped as usize..];
        let kept = (self.take - self.bytes.len() as u64).min(chunk.len() as u64) as usize;
        self.bytes.extend_from_slice(&chunk[..kept]);
        kept < chunk.len()
    }
}

/// Part of a file, and the whole file's size when the server said it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRange {
    pub bytes: Vec<u8>,
    pub size: Option<u64>,
}

/// The size in `Content-Range: bytes 0-99/1234`.
fn range_size(value: &str) -> Option<u64> {
    value.rsplit_once('/')?.1.trim().parse().ok()
}

/// The first byte in `Content-Range: bytes 0-99/1234`, if it says.
fn range_start(value: &str) -> Option<u64> {
    let range = value.trim().strip_prefix("bytes")?.trim_start();
    range.split_once('-')?.0.trim().parse().ok()
}

impl Client {
    /// Bytes `start..=end` of file `id`. A server that ignores `Range` (200) still yields just
    /// those bytes if the file is at most [`MAX_WHOLE_FILE`], and [`NO_RANGE_MESSAGE`] if it is
    /// larger; any other status is an error.
    // The generated calls' error type, so `rpc!` and `from_progenitor` take it as they are.
    #[allow(clippy::result_large_err)]
    pub async fn file_controller_get_file_range(
        &self,
        id: &str,
        start: u64,
        end: u64,
    ) -> Result<ResponseValue<FileRange>, Error<()>> {
        let url = format!("{}/api/file/{}", self.baseurl(), encode_path(id));
        let started = std::time::Instant::now();
        let result = self.get_range(url, start, end).await;
        crate::log_request(
            "GET",
            "/api/file/:id",
            response_status(&result),
            started.elapsed().as_millis(),
        );
        result
    }

    /// Bytes `start..=end` of a passthrough replay's preview snapshot (WebM for a VP8 share, MP4
    /// for an H.264 one), as [`Self::file_controller_get_file_range`] reads a file.
    #[allow(clippy::result_large_err)]
    pub async fn livekit_controller_get_preview_snapshot_range(
        &self,
        snapshot_id: &str,
        start: u64,
        end: u64,
    ) -> Result<ResponseValue<FileRange>, Error<()>> {
        let url = format!(
            "{}/api/livekit/replay/preview/snapshot/{}",
            self.baseurl(),
            encode_path(snapshot_id)
        );
        let started = std::time::Instant::now();
        let result = self.get_range(url, start, end).await;
        crate::log_request(
            "GET",
            "/api/livekit/replay/preview/snapshot/:id",
            response_status(&result),
            started.elapsed().as_millis(),
        );
        result
    }

    #[allow(clippy::result_large_err)]
    async fn get_range(
        &self,
        url: String,
        start: u64,
        end: u64,
    ) -> Result<ResponseValue<FileRange>, Error<()>> {
        let mut response = self
            .client()
            .get(url)
            .header(RANGE, format!("bytes={start}-{end}"))
            .send()
            .await
            .map_err(Error::CommunicationError)?;
        let status = response.status();
        let headers = response.headers().clone();
        match status.as_u16() {
            206 => {
                let content_range = headers.get(CONTENT_RANGE).and_then(|v| v.to_str().ok());
                let size = content_range.and_then(range_size);
                // Bytes from somewhere else are not the ones asked for, whatever their length.
                if let Some(sent) = content_range.and_then(range_start)
                    && sent != start
                {
                    return Err(Error::Custom(format!(
                        "asked for bytes from {start}, the server sent them from {sent}"
                    )));
                }
                // More than asked for is not read: a caller places these bytes by its range.
                let mut window = Window::new(start, end);
                window.skip = 0;
                while let Some(chunk) = response.chunk().await.map_err(Error::ResponseBodyError)? {
                    if window.push(&chunk) {
                        break;
                    }
                }
                let range = FileRange {
                    bytes: window.bytes,
                    size,
                };
                Ok(ResponseValue::new(range, status, headers))
            }
            200 => {
                let no_range = || Error::Custom(NO_RANGE_MESSAGE.to_owned());
                let length = response.content_length();
                if length.is_some_and(|length| length > MAX_WHOLE_FILE) {
                    return Err(no_range());
                }
                let mut window = Window::new(start, end);
                let mut read = 0;
                // With no length, the body is read to its end to learn the size.
                let size = loop {
                    let Some(chunk) = response.chunk().await.map_err(Error::ResponseBodyError)?
                    else {
                        break read;
                    };
                    read += chunk.len() as u64;
                    if read > MAX_WHOLE_FILE {
                        return Err(no_range());
                    }
                    window.push(&chunk);
                    if let Some(length) = length
                        && window.full()
                    {
                        break length;
                    }
                };
                let range = FileRange {
                    bytes: window.bytes,
                    size: Some(size),
                };
                Ok(ResponseValue::new(range, status, headers))
            }
            _ => Err(Error::UnexpectedResponse(response)),
        }
    }
}

fn response_status<T>(result: &Result<ResponseValue<T>, Error<()>>) -> u16 {
    result.as_ref().map_or_else(
        |error| error.status().map_or(0, |status| status.as_u16()),
        |response| response.status().as_u16(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_gives_the_size() {
        assert_eq!(range_size("bytes 0-99/1234"), Some(1234));
        assert_eq!(range_size("bytes */1234"), Some(1234));
        assert_eq!(range_size("bytes 0-99/*"), None);
    }

    #[test]
    fn a_content_range_that_is_not_one_has_no_size() {
        for value in [
            "",
            "/",
            "bytes 0-99/",
            "bytes 0-99/abc",
            "bytes 0-99/-5",
            "bytes 0-99/1e3",
            "bytes 0-99/99999999999999999999999",
        ] {
            assert_eq!(range_size(value), None, "{value:?}");
        }
        assert_eq!(range_size("bytes 0-99/ 1234 "), Some(1234));
    }

    #[test]
    fn content_range_gives_the_first_byte() {
        assert_eq!(range_start("bytes 0-99/1234"), Some(0));
        assert_eq!(range_start(" bytes 500-999/1234"), Some(500));
        for value in [
            "",
            "bytes */1234",
            "items 0-1/2",
            "bytes x-1/2",
            "bytes -5/10",
        ] {
            assert_eq!(range_start(value), None, "{value:?}");
        }
    }

    /// Answers one request with `status`, `headers` and `body`, and returns its base URL.
    async fn answer_once(status: &str, headers: &str, body: &'static [u8]) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let head = format!(
            "HTTP/1.1 {status}\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).await.unwrap();
                if read == 0 {
                    return;
                }
                request.extend_from_slice(&chunk[..read]);
            }
            stream.write_all(head.as_bytes()).await.unwrap();
            stream.write_all(body).await.unwrap();
        });
        url
    }

    async fn get(url: &str, start: u64, end: u64) -> Result<FileRange, String> {
        // See the dev-dependency: the workspace build leaves reqwest without a provider.
        let _ = rustls::crypto::ring::default_provider().install_default();
        Client::new(url)
            .file_controller_get_file_range("f", start, end)
            .await
            .map(ResponseValue::into_inner)
            .map_err(|error| error.to_string())
    }

    const TEN: &[u8] = b"0123456789";

    #[tokio::test]
    async fn a_partial_answer_gives_its_bytes_and_the_size() {
        let url = answer_once("206 Partial", "content-range: bytes 2-5/10\r\n", b"2345").await;
        assert_eq!(
            get(&url, 2, 5).await,
            Ok(FileRange {
                bytes: b"2345".to_vec(),
                size: Some(10)
            })
        );
    }

    #[tokio::test]
    async fn a_whole_file_answer_is_cut_to_the_range() {
        for (start, end, want) in [
            (0, 9, TEN),
            (2, 5, &b"2345"[..]),
            (8, 50, &b"89"[..]),
            (10, 20, &b""[..]),
            (40, 50, &b""[..]),
        ] {
            let url = answer_once("200 OK", "", TEN).await;
            assert_eq!(
                get(&url, start, end).await,
                Ok(FileRange {
                    bytes: want.to_vec(),
                    size: Some(10)
                }),
                "{start}-{end}"
            );
        }
    }

    #[tokio::test]
    async fn a_range_past_the_end_or_an_error_status_fails() {
        for status in [
            "416 Range Not Satisfiable",
            "404 Not Found",
            "500 Oops",
            "302 Found",
        ] {
            let url = answer_once(status, "", b"").await;
            assert!(get(&url, 0, 9).await.is_err(), "{status}");
        }
    }

    #[tokio::test]
    async fn a_partial_answer_for_another_range_fails() {
        // Asked for 5-9, sent 0-4: those bytes are not the ones asked for.
        let url = answer_once("206 Partial", "content-range: bytes 0-4/10\r\n", b"01234").await;
        assert!(get(&url, 5, 9).await.is_err());
    }

    #[tokio::test]
    async fn a_partial_answer_longer_than_asked_is_cut_to_the_range() {
        let url = answer_once(
            "206 Partial",
            "content-range: bytes 2-9/10\r\n",
            b"23456789",
        )
        .await;
        assert_eq!(
            get(&url, 2, 5).await,
            Ok(FileRange {
                bytes: b"2345".to_vec(),
                size: Some(10)
            })
        );
    }

    /// Answers one request 200, ignoring `Range`, with `total` bytes (`i % 251`), and counts
    /// the bytes written until the client hangs up.
    async fn ignores_range(total: usize, sized: bool) -> (String, Served) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let length = if sized {
            format!("content-length: {total}\r\n")
        } else {
            String::new()
        };
        let head = format!("HTTP/1.1 200 OK\r\n{length}connection: close\r\n\r\n");
        let served = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request).await.unwrap();
            stream.write_all(head.as_bytes()).await.unwrap();
            let body: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();
            let mut written = 0;
            for chunk in body.chunks(64 * 1024) {
                if stream.write_all(chunk).await.is_err() {
                    break;
                }
                written += chunk.len();
            }
            written
        });
        (url, served)
    }

    type Served = tokio::task::JoinHandle<usize>;

    const LARGE: usize = 64 << 20;
    const NO_RANGE: &str = "This server doesn't support partial downloads";

    #[tokio::test]
    async fn a_large_whole_file_answer_fails_without_being_read() {
        for sized in [true, false] {
            let (url, served) = ignores_range(LARGE, sized).await;
            let error = get(&url, 0, 9).await.unwrap_err();
            assert!(error.contains(NO_RANGE), "{error}");
            // What the sockets' buffers took is all that was sent.
            let served = served.await.unwrap();
            assert!(served < LARGE / 2, "{served} bytes served, sized: {sized}");
        }
    }

    #[tokio::test]
    async fn the_refusal_has_a_code_of_its_own_and_no_retry() {
        let (url, _served) = ignores_range(LARGE, true).await;
        let _ = rustls::crypto::ring::default_provider().install_default();
        let error = Client::new(&url)
            .file_controller_get_file_range("f", 0, 9)
            .await
            .unwrap_err();
        let error = crate::from_progenitor(error).await;
        assert_eq!(error.code.as_str(), crate::error::CLIENT_NO_RANGE);
        assert_eq!(error.message, NO_RANGE);
        assert!(!error.retryable);
    }

    #[tokio::test]
    async fn a_small_whole_file_answer_with_no_length_has_its_size() {
        let (url, _served) = ignores_range(1 << 20, false).await;
        let range = get(&url, 1000, 1009).await.unwrap();
        assert_eq!(range.size, Some(1 << 20));
        assert_eq!(range.bytes[0], (1000 % 251) as u8);
        assert_eq!(range.bytes.len(), 10);
    }

    #[tokio::test]
    async fn the_limit_is_the_largest_whole_file_answer_taken() {
        for sized in [true, false] {
            let (url, _served) = ignores_range(4 << 20, sized).await;
            assert_eq!(get(&url, 0, 9).await.unwrap().size, Some(4 << 20));
            let (url, _served) = ignores_range((4 << 20) + 1, sized).await;
            assert!(get(&url, 0, 9).await.is_err());
        }
    }

    #[tokio::test]
    async fn a_partial_answer_far_longer_than_asked_is_not_read_to_its_end() {
        let (url, served) = answer_long_partial(LARGE).await;
        assert_eq!(get(&url, 0, 9).await.unwrap().bytes.len(), 10);
        assert!(served.await.unwrap() < LARGE / 2);
    }

    async fn answer_long_partial(total: usize) -> (String, Served) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let head = format!(
            "HTTP/1.1 206 Partial\r\ncontent-range: bytes 0-9/{total}\r\ncontent-length: {total}\r\nconnection: close\r\n\r\n"
        );
        let served = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request).await.unwrap();
            stream.write_all(head.as_bytes()).await.unwrap();
            let chunk = vec![7u8; 64 * 1024];
            let mut written = 0;
            while written < total && stream.write_all(&chunk).await.is_ok() {
                written += chunk.len();
            }
            written
        });
        (url, served)
    }
}

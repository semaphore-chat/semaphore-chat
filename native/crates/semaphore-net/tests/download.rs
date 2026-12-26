//! Streaming a file download: written as it arrives, resumed after a break, and never held.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use semaphore_core::backend::ReplayBackend;
use semaphore_core::backend::{
    BackendError, FileDownloadError, FileWriteError, FileWriter, FilesBackend, SessionBackend,
};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource};
use semaphore_net::{ClientInfo, HttpBackend, Timeouts};
use semaphore_wire::enums::ReplayDurationMinutes;
use semaphore_wire::types as wire;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

mod common;
use common::Secrets;

const MB: u64 = 1024 * 1024;

fn pattern(size: usize, seed: u8) -> Vec<u8> {
    (0..size)
        .map(|i| ((i as u64 + u64::from(seed)) % 251) as u8)
        .collect()
}

async fn signed_in(timeouts: Timeouts) -> (FakeServer, HttpBackend) {
    semaphore_net::install_crypto_provider();
    let server = FakeServer::start(ScenarioSource::Named("big-community"))
        .await
        .expect("the scenario loads");
    let backend = HttpBackend::with_timeouts(
        Arc::new(Secrets::default()),
        timeouts,
        ClientInfo::desktop(),
    );
    backend.set_server_url(server.base_url());
    backend
        .auth_controller_login(wire::LoginRequestDto {
            username: "me".into(),
            password: "pw".into(),
        })
        .await
        .expect("signs in");
    (server, backend)
}

fn put(server: &FakeServer, id: &str, bytes: Vec<u8>) {
    server.put_file(
        id,
        "clip.bin",
        "application/octet-stream",
        "USER_AVATAR",
        bytes,
    );
}

fn file_statuses(server: &FakeServer, id: &str) -> Vec<u16> {
    let path = format!("/api/file/{id}");
    server
        .requests()
        .into_iter()
        .filter_map(|record| match record {
            Record::Http {
                path: recorded,
                status,
                ..
            } if recorded == path => Some(status),
            _ => None,
        })
        .collect()
}

async fn download(
    backend: &HttpBackend,
    id: &str,
    writer: Arc<dyn FileWriter>,
) -> Result<(), FileDownloadError> {
    tokio::time::timeout(
        Duration::from_secs(60),
        backend.file_controller_stream_file(id.to_owned(), writer),
    )
    .await
    .expect("the download settles")
}

type WriteHook = Box<dyn FnOnce(u64) + Send>;

#[derive(Default)]
struct BufferWriter {
    bytes: Mutex<Vec<u8>>,
    restarts: AtomicUsize,
    lengths: Mutex<Vec<Option<u64>>>,
    hook: Mutex<Option<WriteHook>>,
}

impl BufferWriter {
    fn new() -> Self {
        Self::default()
    }

    fn with_hook(hook: impl FnOnce(u64) + Send + 'static) -> Self {
        Self {
            hook: Mutex::new(Some(Box::new(hook))),
            ..Self::default()
        }
    }

    fn bytes(&self) -> Vec<u8> {
        self.bytes.lock().unwrap().clone()
    }

    fn restarts(&self) -> usize {
        self.restarts.load(Ordering::SeqCst)
    }

    fn lengths(&self) -> Vec<Option<u64>> {
        self.lengths.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl FileWriter for BufferWriter {
    async fn set_length(&self, length: Option<u64>) -> Result<(), FileWriteError> {
        self.lengths.lock().unwrap().push(length);
        Ok(())
    }

    async fn write(&self, bytes: &[u8]) -> Result<(), FileWriteError> {
        let total = {
            let mut all = self.bytes.lock().unwrap();
            all.extend_from_slice(bytes);
            all.len() as u64
        };
        let hook = self.hook.lock().unwrap().take();
        if let Some(hook) = hook {
            hook(total);
        }
        Ok(())
    }

    async fn restart(&self) -> Result<(), FileWriteError> {
        self.bytes.lock().unwrap().clear();
        self.restarts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn streamed_files_match_the_source() {
    let (server, backend) = signed_in(Timeouts::default()).await;
    for (id, bytes) in [
        ("empty", Vec::new()),
        ("single", vec![7u8]),
        ("large", pattern(40 * MB as usize, 0)),
    ] {
        put(&server, id, bytes.clone());
        let writer = Arc::new(BufferWriter::new());
        let target: Arc<dyn FileWriter> = writer.clone();
        download(&backend, id, target).await.expect("downloads");
        assert_eq!(writer.bytes(), bytes, "{id}");
        assert_eq!(writer.restarts(), 0, "{id}");
        assert_eq!(writer.lengths().last(), Some(&Some(bytes.len() as u64)));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_connection_resumes_with_range() {
    let (server, backend) = signed_in(Timeouts::default()).await;
    let bytes = pattern(2 * MB as usize, 1);
    put(&server, "cut", bytes.clone());
    server.cut_file_download(700 * 1024);
    let writer = Arc::new(BufferWriter::new());
    let target: Arc<dyn FileWriter> = writer.clone();
    download(&backend, "cut", target).await.expect("downloads");
    assert_eq!(writer.bytes(), bytes);
    assert_eq!(writer.restarts(), 0);
    let statuses = file_statuses(&server, "cut");
    assert!(statuses.contains(&200), "{statuses:?}");
    assert!(
        statuses.contains(&206),
        "the retry asked for a range: {statuses:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_ignores_range_starts_over() {
    let (server, backend) = signed_in(Timeouts::default()).await;
    let bytes = pattern(2 * MB as usize, 2);
    put(&server, "no-range", bytes.clone());
    server.cut_file_download(700 * 1024);
    server.ignore_file_range(true);
    let writer = Arc::new(BufferWriter::new());
    let target: Arc<dyn FileWriter> = writer.clone();
    download(&backend, "no-range", target)
        .await
        .expect("downloads");
    assert_eq!(writer.bytes(), bytes);
    assert_eq!(writer.restarts(), 1);
    assert_eq!(file_statuses(&server, "no-range"), [200, 200]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_file_starts_over() {
    let (server, backend) = signed_in(Timeouts::default()).await;
    let server = Arc::new(server);
    let original = pattern(2 * MB as usize, 3);
    let changed = pattern(2 * MB as usize, 4);
    put(&server, "changed", original.clone());
    server.cut_file_download(700 * 1024);
    let replacing = server.clone();
    let changed_for_hook = changed.clone();
    let replaced = Arc::new(AtomicBool::new(false));
    let writer = Arc::new(BufferWriter::with_hook(move |_written| {
        if !replaced.swap(true, Ordering::SeqCst) {
            assert!(replacing.replace_file("changed", changed_for_hook.clone()));
        }
    }));
    let target: Arc<dyn FileWriter> = writer.clone();
    download(&backend, "changed", target)
        .await
        .expect("downloads");
    assert_eq!(writer.bytes(), changed);
    assert_eq!(writer.restarts(), 1);
    let statuses = file_statuses(&server, "changed");
    assert!(statuses.contains(&206), "{statuses:?}");
    assert_eq!(statuses.last(), Some(&200));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_429_waits_for_retry_after_and_retries() {
    let (server, backend) = signed_in(Timeouts::default()).await;
    let bytes = pattern(1024, 5);
    put(&server, "limited", bytes.clone());
    server.fail_route_with_retry_after("FileController_getFile", 429, "RATE_LIMITED", 200);
    let writer = Arc::new(BufferWriter::new());
    let target: Arc<dyn FileWriter> = writer.clone();
    let started = Instant::now();
    download(&backend, "limited", target)
        .await
        .expect("downloads after the wait");
    assert!(
        started.elapsed() >= Duration::from_millis(180),
        "Retry-After was not honored: {:?}",
        started.elapsed()
    );
    assert_eq!(writer.bytes(), bytes);
    assert_eq!(file_statuses(&server, "limited"), [429, 200]);
}

/// A server that sends a few bytes and then stops, never finishing the response.
async fn stalling_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = vec![0u8; 4096];
                let _ = stream.read(&mut request).await;
                let head = "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncontent-length: 1000\r\nconnection: close\r\n\r\n";
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(b"ten bytes!").await;
                let _ = stream.flush().await;
                tokio::time::sleep(Duration::from_secs(60)).await;
            });
        }
    });
    url
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stalled_connection_fails_after_the_stall_deadline() {
    let url = stalling_server().await;
    semaphore_net::install_crypto_provider();
    let backend = HttpBackend::with_timeouts(
        Arc::new(Secrets::default()),
        Timeouts {
            read: Duration::from_millis(150),
            download_step: Duration::from_millis(1),
            ..Timeouts::default()
        },
        ClientInfo::desktop(),
    );
    backend.set_server_url(url);
    let writer = Arc::new(BufferWriter::new());
    let target: Arc<dyn FileWriter> = writer.clone();
    let started = Instant::now();
    let error = download(&backend, "stalled", target)
        .await
        .expect_err("stalls");
    assert!(
        started.elapsed() >= Duration::from_millis(150),
        "{:?}",
        started.elapsed()
    );
    let FileDownloadError::Backend(BackendError {
        status,
        message,
        retryable,
        ..
    }) = error
    else {
        panic!("expected a backend stall: {error:?}");
    };
    assert_eq!(status, 0);
    assert_eq!(message, "the download stalled");
    assert!(retryable);
    assert!(!writer.bytes().is_empty());
}

#[derive(Default)]
struct CountingWriter {
    total: AtomicU64,
    largest: AtomicUsize,
}

#[async_trait::async_trait]
impl FileWriter for CountingWriter {
    async fn set_length(&self, _length: Option<u64>) -> Result<(), FileWriteError> {
        Ok(())
    }

    async fn write(&self, bytes: &[u8]) -> Result<(), FileWriteError> {
        self.total.fetch_add(bytes.len() as u64, Ordering::SeqCst);
        self.largest.fetch_max(bytes.len(), Ordering::SeqCst);
        Ok(())
    }

    async fn restart(&self) -> Result<(), FileWriteError> {
        self.total.store(0, Ordering::SeqCst);
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_streamed_file_is_not_buffered_in_memory() {
    const SIZE: u64 = 40 * MB;
    let (server, backend) = signed_in(Timeouts::default()).await;
    put(&server, "huge", pattern(SIZE as usize, 6));
    let writer = Arc::new(CountingWriter::default());
    let target: Arc<dyn FileWriter> = writer.clone();
    download(&backend, "huge", target).await.expect("downloads");
    let largest = writer.largest.load(Ordering::SeqCst);
    assert_eq!(writer.total.load(Ordering::SeqCst), SIZE);
    assert!(
        largest < 4 * 1024 * 1024,
        "the writer was handed {largest} bytes at once for a {SIZE} byte file"
    );
}

/// Answers each connection with the next script entry (the last repeats); counts requests.
async fn scripted(answers: Vec<Vec<u8>>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = vec![0u8; 8192];
            let _ = stream.read(&mut request).await;
            let at = count.fetch_add(1, Ordering::SeqCst);
            let _ = stream.write_all(&answers[at.min(answers.len() - 1)]).await;
            let _ = stream.shutdown().await;
        }
    });
    (url, seen)
}

fn plain_backend(url: String) -> HttpBackend {
    semaphore_net::install_crypto_provider();
    let backend = HttpBackend::with_timeouts(
        Arc::new(Secrets::default()),
        Timeouts::default(),
        ClientInfo::desktop(),
    );
    backend.set_server_url(url);
    backend
}

fn answer(status: &str, headers: &str, body: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\n{headers}connection: close\r\n\r\n{body}").into_bytes()
}

/// What the server's busy answer to a replay request is: it says `retryable`.
fn busy() -> Vec<u8> {
    let body = r#"{"statusCode":503,"message":"Replay is busy","errorCode":"UNAVAILABLE","retryable":true}"#;
    let headers = format!(
        "content-type: application/json\r\nretry-after: 1\r\ncontent-length: {}\r\n",
        body.len()
    );
    answer("503 Service Unavailable", &headers, body)
}

async fn replay(
    backend: &HttpBackend,
    writer: Arc<BufferWriter>,
) -> Result<Option<String>, FileDownloadError> {
    tokio::time::timeout(
        Duration::from_secs(40),
        backend.livekit_controller_stream_replay_to(
            Some(ReplayDurationMinutes::M1),
            None,
            None,
            None,
            writer,
        ),
    )
    .await
    .expect("settles")
}

/// Core shows its busy notice after the first 503, so the download doesn't retry it itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_busy_replay_is_left_to_core() {
    let (url, seen) = scripted(vec![busy()]).await;
    let result = replay(&plain_backend(url), Arc::new(BufferWriter::new())).await;
    assert!(matches!(result, Err(FileDownloadError::Backend(_))));
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_outage_is_survived() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = vec![0u8; 8192];
        let _ = stream.read(&mut request).await;
        let _ = stream
            .write_all(&answer("200 OK", "content-length: 10\r\n", "0123"))
            .await;
        drop(stream);
        // The server restarts: connections are refused for a while.
        drop(listener);
        tokio::time::sleep(Duration::from_secs(5)).await;
        let listener = TcpListener::bind(address).await.unwrap();
        while let Ok((mut stream, _)) = listener.accept().await {
            let _ = stream.read(&mut request).await;
            let headers = "content-range: bytes 4-9/10\r\ncontent-length: 6\r\n";
            let _ = stream
                .write_all(&answer("206 Partial Content", headers, "456789"))
                .await;
        }
    });
    let writer = Arc::new(BufferWriter::new());
    download(
        &plain_backend(format!("http://{address}")),
        "x",
        writer.clone(),
    )
    .await
    .expect("survives the outage");
    assert_eq!(writer.bytes(), b"0123456789");
}

/// A long download outlives two access tokens.
#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_expires_twice_is_refreshed_twice() {
    let (server, backend) = signed_in(Timeouts::default()).await;
    let bytes = pattern(3_000_000, 9);
    put(&server, "long", bytes.clone());
    server.expire_access_token();
    server.cut_file_download(700 * 1024);
    let expiring = Arc::new(server);
    let again = expiring.clone();
    let writer = Arc::new(BufferWriter::with_hook(move |_| {
        again.expire_access_token()
    }));
    download(&backend, "long", writer.clone())
        .await
        .expect("refreshes again");
    assert!(writer.bytes() == bytes);
}

/// Every byte arrived, but the connection broke before the end of the response.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_is_already_whole_is_not_fetched_again() {
    let first = answer(
        "200 OK",
        "transfer-encoding: chunked\r\n",
        "a\r\n0123456789\r\n",
    );
    let past = answer(
        "416 Range Not Satisfiable",
        "content-range: bytes */10\r\ncontent-length: 0\r\n",
        "",
    );
    let (url, seen) = scripted(vec![first, past]).await;
    let writer = Arc::new(BufferWriter::new());
    download(&plain_backend(url), "x", writer.clone())
        .await
        .expect("is complete");
    assert_eq!(writer.restarts(), 0);
    assert_eq!(seen.load(Ordering::SeqCst), 2);
}

/// A wait over a minute fails at once, with the wait in the error.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_retry_after_fails_at_once() {
    let (server, backend) = signed_in(Timeouts::default()).await;
    put(&server, "later", pattern(16, 1));
    server.fail_route_with_retry_after("FileController_getFile", 429, "RATE_LIMITED", 61_000);
    let error = download(&backend, "later", Arc::new(BufferWriter::new()))
        .await
        .expect_err("too long to wait");
    assert!(
        matches!(&error, FileDownloadError::Backend(error) if error.retry_after_ms > Some(60_000)),
        "{error:?}"
    );
    assert_eq!(file_statuses(&server, "later"), [429]);
}

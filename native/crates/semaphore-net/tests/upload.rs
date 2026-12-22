//! Uploading a file from disk: what arrives, and what happens when the link, the server or the
//! file lets down halfway.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use semaphore_core::backend::{
    BackendResult, FileUpload, FilesBackend, SessionBackend, UploadProgress, UploadSource,
};
use semaphore_core::model::FileBody;
use semaphore_fake_server::{FakeServer, Record, ScenarioSource};
use semaphore_net::{ClientInfo, HttpBackend, Timeouts};
use semaphore_wire::types as wire;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

mod common;
use common::Secrets;

const MB: u64 = 1024 * 1024;

/// A file in the temp directory, removed when the test is done with it.
struct OnDisk(PathBuf);

impl OnDisk {
    fn new(bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!("semaphore-net-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, bytes).unwrap();
        Self(path)
    }

    /// All zeros, without writing them.
    fn sparse(size: u64) -> Self {
        let file = Self::new(&[]);
        std::fs::File::options()
            .write(true)
            .open(&file.0)
            .unwrap()
            .set_len(size)
            .unwrap();
        file
    }
}

impl Drop for OnDisk {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn upload_of(path: &Path) -> FileUpload {
    FileUpload {
        filename: "clip.mp4".into(),
        mime_type: "video/mp4".into(),
        source: UploadSource::new(FileBody::Path {
            path: path.to_owned(),
            delete_when_done: false,
        }),
        resource_type: semaphore_wire::enums::ResourceType::MessageAttachment,
        resource_id: Some("msg-14".into()),
    }
}

fn quiet() -> UploadProgress {
    Arc::new(|_| {})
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
    server.set_count_uploads(true);
    (server, backend)
}

fn refreshes(server: &FakeServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|r| matches!(r, Record::Http { path, .. } if path == "/api/auth/refresh"))
        .count()
}

/// A server that reads an upload as a test says, and then answers or doesn't.
#[derive(Clone, Copy)]
enum Server {
    /// Takes the connection and reads nothing.
    Deaf,
    /// Reads everything and never answers.
    Mute,
    /// Reads at a crawl, then answers.
    Slow { pause: Duration },
}

/// Its URL, and how many bytes it has read.
async fn serve(kind: Server) -> (String, Arc<AtomicU64>, tokio::task::JoinHandle<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let read = Arc::new(AtomicU64::new(0));
    let counter = read.clone();
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        match kind {
            Server::Deaf => std::future::pending().await,
            Server::Mute => drain(&mut stream, &counter, Duration::ZERO, None).await,
            Server::Slow { pause } => drain(&mut stream, &counter, pause, Some(b"\r\n--")).await,
        }
    });
    (url, read, task)
}

/// Reads until the client goes away (true), or, with `end`, until the request's last boundary,
/// which is then answered (false).
async fn drain(
    stream: &mut TcpStream,
    read: &AtomicU64,
    pause: Duration,
    end: Option<&[u8]>,
) -> bool {
    let mut buffer = vec![0; 256 * 1024];
    let mut tail: Vec<u8> = Vec::new();
    loop {
        let got = stream.read(&mut buffer).await.unwrap_or(0);
        if got == 0 {
            return true;
        }
        read.fetch_add(got as u64, Ordering::SeqCst);
        if end.is_some() {
            tail.extend_from_slice(&buffer[got.saturating_sub(64)..got]);
            tail.drain(..tail.len().saturating_sub(64));
            // The closing boundary ends `--\r\n`.
            if tail.ends_with(b"--\r\n") {
                break;
            }
        }
        tokio::time::sleep(pause).await;
    }
    let body = json_record();
    let answer = format!(
        "HTTP/1.1 201 Created\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(answer.as_bytes()).await.unwrap();
    false
}

fn json_record() -> String {
    serde_json::json!({
        "id": "0000f11e-0000-4000-8000-000000000001", "checksum": "c", "deletedAt": null,
        "fileCommunityId": null, "fileMessageId": "m", "fileType": "VIDEO", "fileUserId": null,
        "filename": "clip.mp4", "mimeType": "video/mp4", "resourceType": "MESSAGE_ATTACHMENT",
        "size": 1, "hasThumbnail": false, "storagePath": "s", "storageType": "LOCAL",
        "thumbnailPath": null, "uploadedAt": "2026-09-22T18:00:00.000Z", "uploadedById": null,
    })
    .to_string()
}

async fn upload_to(
    url: &str,
    timeouts: Timeouts,
    upload: FileUpload,
    progress: UploadProgress,
) -> BackendResult<wire::FileUploadResponseDto> {
    semaphore_net::install_crypto_provider();
    let backend = HttpBackend::with_timeouts(
        Arc::new(Secrets::default()),
        timeouts,
        ClientInfo::desktop(),
    );
    backend.set_server_url(url.to_owned());
    tokio::time::timeout(
        Duration::from_secs(60),
        backend.file_upload_controller_upload_file(upload, progress),
    )
    .await
    .expect("the upload settles")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_from_disk_arrives_whole() {
    let bytes: Vec<u8> = (0..3 * MB + 17).map(|n| (n % 251) as u8).collect();
    let file = OnDisk::new(&bytes);
    let (server, backend) = signed_in(Timeouts::default()).await;
    let sent = Arc::new(AtomicU64::new(0));
    let heard = sent.clone();
    backend
        .file_upload_controller_upload_file(
            upload_of(&file.0),
            Arc::new(move |bytes| heard.store(bytes, Ordering::SeqCst)),
        )
        .await
        .expect("uploads");
    let digests = server.upload_digests();
    assert_eq!(digests.len(), 1);
    assert_eq!(digests[0].size, bytes.len() as u64);
    assert_eq!(digests[0].sha256, <[u8; 32]>::from(Sha256::digest(&bytes)));
    assert_eq!(sent.load(Ordering::SeqCst), bytes.len() as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_file_arrives() {
    let file = OnDisk::new(&[]);
    let (server, backend) = signed_in(Timeouts::default()).await;
    backend
        .file_upload_controller_upload_file(upload_of(&file.0), quiet())
        .await
        .expect("uploads");
    assert_eq!(server.upload_digests()[0].size, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expired_token_is_refreshed_and_the_file_read_again() {
    let bytes = vec![9; (2 * MB) as usize];
    let file = OnDisk::new(&bytes);
    let (server, backend) = signed_in(Timeouts::default()).await;
    server.expire_access_token();
    backend
        .file_upload_controller_upload_file(upload_of(&file.0), quiet())
        .await
        .expect("uploads after a refresh");
    assert_eq!(refreshes(&server), 1);
    let digests = server.upload_digests();
    assert_eq!(
        digests.len(),
        1,
        "the refused attempt never reached the handler"
    );
    assert_eq!(digests[0].sha256, <[u8; 32]>::from(Sha256::digest(&bytes)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_is_gone_says_so() {
    let (server, backend) = signed_in(Timeouts::default()).await;
    let error = backend
        .file_upload_controller_upload_file(upload_of(Path::new("/nonexistent/clip.mp4")), quiet())
        .await
        .expect_err("nothing to send");
    assert!(
        error.message.starts_with("couldn't read clip.mp4:"),
        "{error}"
    );
    assert!(server.upload_digests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_cut_short_mid_upload_fails_it() {
    let file = OnDisk::sparse(64 * MB);
    let (server, backend) = signed_in(Timeouts::default()).await;
    let path = file.0.clone();
    // At the first piece taken, the file loses everything after it.
    let error = backend
        .file_upload_controller_upload_file(
            upload_of(&file.0),
            Arc::new(move |sent| {
                std::fs::File::options()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_len(sent)
                    .unwrap();
            }),
        )
        .await
        .expect_err("the file ran out");
    assert_eq!(
        error.message,
        "couldn't read clip.mp4: the file changed while it was uploading"
    );
    assert!(server.upload_digests().is_empty());
}

fn watchdog(stall: Duration, reply: Duration) -> Timeouts {
    Timeouts {
        upload_stall: stall,
        upload_reply: reply,
        ..Timeouts::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_that_stops_taking_the_file_fails_retryably() {
    let file = OnDisk::sparse(128 * MB);
    let (url, _, _server) = serve(Server::Deaf).await;
    let timeouts = watchdog(Duration::from_millis(500), Duration::from_secs(60));
    let error = upload_to(&url, timeouts, upload_of(&file.0), quiet())
        .await
        .expect_err("stalls");
    assert_eq!(error.message, "the upload stalled");
    assert!(error.retryable);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_never_answers_fails_after_the_reply_deadline() {
    let file = OnDisk::new(&[1; 1000]);
    let (url, _, _server) = serve(Server::Mute).await;
    let timeouts = watchdog(Duration::from_millis(100), Duration::from_millis(600));
    let started = Instant::now();
    let error = upload_to(&url, timeouts, upload_of(&file.0), quiet())
        .await
        .expect_err("no answer");
    assert_eq!(error.message, "the server didn't answer the upload");
    assert!(started.elapsed() >= Duration::from_millis(600));
}

/// Longer in all than any one limit, and never still for long: only a stall or a missing answer
/// ends an upload.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_upload_that_keeps_moving_outlasts_every_deadline() {
    let file = OnDisk::sparse(32 * MB);
    let (url, read, _server) = serve(Server::Slow {
        pause: Duration::from_millis(20),
    })
    .await;
    let timeouts = Timeouts {
        read: Duration::from_millis(500),
        ..watchdog(Duration::from_millis(1500), Duration::from_secs(30))
    };
    let started = Instant::now();
    upload_to(&url, timeouts, upload_of(&file.0), quiet())
        .await
        .expect("a slow upload finishes");
    assert!(
        started.elapsed() > Duration::from_millis(1500),
        "not slow enough to prove anything"
    );
    assert!(read.load(Ordering::SeqCst) > 32 * MB);
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_the_call_stops_the_upload() {
    let file = OnDisk::sparse(128 * MB);
    let (url, read, server) = serve(Server::Slow {
        pause: Duration::from_millis(20),
    })
    .await;
    let path = file.0.clone();
    let upload = tokio::spawn(async move {
        upload_to(&url, Timeouts::default(), upload_of(&path), quiet()).await
    });
    common::until("some of the file to arrive", || {
        read.load(Ordering::SeqCst) > MB
    })
    .await;
    upload.abort();
    let gone = tokio::time::timeout(Duration::from_secs(30), server)
        .await
        .expect("the server sees the connection close")
        .unwrap();
    assert!(gone);
    assert!(read.load(Ordering::SeqCst) < 128 * MB);
}

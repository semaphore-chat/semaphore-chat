//! The range reader: blocks, read-ahead, retries, cancellation and the cache's caps over an
//! in-memory file; then the real `HttpBackend` against the fake server's Range route, a refused
//! token refreshed once, and a fixture played over HTTP to its end.

use semaphore_core::backend::{FileUpload, FilesBackend, SessionBackend};
use semaphore_core::platform::{CoreError, SecretStore};
use semaphore_core::player::{
    AttachmentSource, MediaPlayer, PlaybackSource, PlaybackState, PlayerError, PlayerEvent,
};
use semaphore_core::servers::ServerId;
use semaphore_fake_server::{FakeServer, Record, ScenarioSource};
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_player::range::{
    BLOCK, BlockCache, FetchError, FetchFuture, Fetched, HttpFile, NO_PARTIAL, RangeFetch,
    RangeSource, cache_key, http_opener,
};
use semaphore_player::{Cancel, DesktopPlayers, Frame, Media, Opened, Opener};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

struct MemoryFile {
    bytes: Vec<u8>,
    calls: Mutex<Vec<(u64, u64)>>,
    failures: Mutex<VecDeque<FetchError>>,
    hang: AtomicBool,
    /// Asks on the snapshot's route.
    snapshot: AtomicBool,
}

impl MemoryFile {
    fn new(len: usize) -> Arc<Self> {
        Arc::new(Self {
            bytes: (0..len).map(|i| (i * 7 % 253) as u8).collect(),
            calls: Mutex::new(Vec::new()),
            failures: Mutex::new(VecDeque::new()),
            hang: AtomicBool::new(false),
            snapshot: AtomicBool::new(false),
        })
    }

    fn fail(&self, times: usize, retryable: bool) {
        let mut failures = self.failures.lock().unwrap();
        for _ in 0..times {
            failures.push_back(FetchError {
                retry_after: None,
                retryable,
                message: "boom".into(),
            });
        }
    }

    fn calls_for(&self, start: u64) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(s, _)| *s == start)
            .count()
    }
}

impl RangeFetch for MemoryFile {
    fn snapshot(&self) -> bool {
        self.snapshot.load(Ordering::SeqCst)
    }

    fn fetch(&self, start: u64, end: u64) -> FetchFuture {
        self.calls.lock().unwrap().push((start, end));
        if self.hang.load(Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        let result = match self.failures.lock().unwrap().pop_front() {
            Some(error) => Err(error),
            None => Ok(Fetched {
                bytes: self.bytes[start as usize..=end as usize].to_vec(),
                size: Some(self.bytes.len() as u64),
            }),
        };
        Box::pin(async move { result })
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn source(
    file: &Arc<MemoryFile>,
    cache: &Arc<BlockCache>,
    rt: &tokio::runtime::Runtime,
    cancel: Cancel,
) -> RangeSource {
    let size = Some(file.bytes.len() as u64);
    RangeSource::open(
        file.clone(),
        "file",
        size,
        cache.clone(),
        rt.handle().clone(),
        cancel,
    )
    .unwrap()
}

#[test]
fn reads_the_whole_file_in_aligned_blocks_once_each() {
    let rt = runtime();
    let file = MemoryFile::new(5 * BLOCK + BLOCK / 2);
    let cache = Arc::new(BlockCache::default());
    let mut range = source(&file, &cache, &rt, Cancel::default());
    let mut out = Vec::new();
    range.read_to_end(&mut out).unwrap();
    assert!(out == file.bytes, "the bytes differ");
    let calls = file.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 6, "{calls:?}");
    for (start, end) in calls {
        assert_eq!(start % BLOCK as u64, 0);
        assert!(end == start + BLOCK as u64 - 1 || end == file.bytes.len() as u64 - 1);
    }
}

#[test]
fn seeks_read_the_right_bytes() {
    let rt = runtime();
    let file = MemoryFile::new(4 * BLOCK);
    let cache = Arc::new(BlockCache::default());
    let mut range = source(&file, &cache, &rt, Cancel::default());
    let at = 3 * BLOCK as u64 - 50;
    range.seek(SeekFrom::Start(at)).unwrap();
    let mut buf = [0u8; 100];
    range.read_exact(&mut buf).unwrap();
    assert_eq!(buf[..], file.bytes[at as usize..at as usize + 100]);
    assert_eq!(
        range.seek(SeekFrom::End(-10)).unwrap(),
        4 * BLOCK as u64 - 10
    );
}

#[test]
fn a_retryable_failure_is_retried_and_three_retries_is_the_limit() {
    let rt = runtime();
    let file = MemoryFile::new(BLOCK);
    file.fail(2, true);
    let cache = Arc::new(BlockCache::default());
    let mut buf = [0u8; 10];
    source(&file, &cache, &rt, Cancel::default())
        .read_exact(&mut buf)
        .expect("third time lucky");
    assert_eq!(file.calls_for(0), 3);

    let file = MemoryFile::new(BLOCK);
    file.fail(4, true);
    let cache = Arc::new(BlockCache::default());
    // One read: the failure it meets is kept for the rest of it, so it cannot start a second
    // round of retries (a read after it is a fresh attempt, as `range_edges` expects).
    let error = source(&file, &cache, &rt, Cancel::default()).read(&mut buf);
    assert!(error.is_err());
    assert_eq!(
        file.calls_for(0),
        4,
        "one try and three retries, in one read"
    );
}

#[test]
fn a_failure_that_is_not_retryable_fails_at_once() {
    let rt = runtime();
    let file = MemoryFile::new(BLOCK);
    file.fail(1, false);
    let cache = Arc::new(BlockCache::default());
    let mut buf = [0u8; 10];
    assert!(
        source(&file, &cache, &rt, Cancel::default())
            .read(&mut buf)
            .is_err()
    );
    assert_eq!(file.calls_for(0), 1);
}

#[test]
fn cancelling_ends_a_read_that_is_waiting() {
    let rt = runtime();
    let file = MemoryFile::new(BLOCK);
    file.hang.store(true, Ordering::SeqCst);
    let cache = Arc::new(BlockCache::default());
    let cancel = Cancel::default();
    let mut range = source(&file, &cache, &rt, cancel.clone());
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0u8; 10];
        let _ = done.send(range.read(&mut buf).is_err());
    });
    assert!(
        finished.recv_timeout(Duration::from_millis(200)).is_err(),
        "it waits"
    );
    cancel.cancel();
    assert_eq!(finished.recv_timeout(Duration::from_secs(2)), Ok(true));
}

#[test]
fn the_cache_keeps_its_caps_and_dropping_a_source_frees_its_blocks() {
    let rt = runtime();
    let cache = Arc::new(BlockCache::new(4 * BLOCK, 6 * BLOCK));
    let first = MemoryFile::new(10 * BLOCK);
    let mut a = source(&first, &cache, &rt, Cancel::default());
    let mut sink = Vec::new();
    a.read_to_end(&mut sink).unwrap();
    assert!(cache.bytes_of(a.owner()) <= 4 * BLOCK, "per player");

    let second = MemoryFile::new(10 * BLOCK);
    let mut b = source(&second, &cache, &rt, Cancel::default());
    sink.clear();
    b.read_to_end(&mut sink).unwrap();
    assert!(cache.bytes_of(b.owner()) <= 4 * BLOCK);
    assert!(cache.bytes() <= 6 * BLOCK, "in all: {}", cache.bytes());

    drop(a);
    drop(b);
    // Read-ahead tasks were aborted; anything they had inserted went with the owner.
    assert_eq!(cache.bytes(), 0);
}

fn coverage(ranges: &[std::ops::Range<f32>]) -> f32 {
    ranges.iter().map(|r| r.end - r.start).sum()
}

/// Buffered reports until one matches `done`, or panics after a deadline.
fn buffered_until(
    rx: &mpsc::Receiver<PlayerEvent>,
    done: impl Fn(&[std::ops::Range<f32>]) -> bool,
) -> Vec<Vec<std::ops::Range<f32>>> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(PlayerEvent::Buffered(ranges)) => {
                let finished = done(&ranges);
                seen.push(ranges);
                if finished {
                    return seen;
                }
            }
            Ok(_) => {}
            Err(_) => panic!("no matching Buffered report; saw {seen:?}"),
        }
    }
}

#[test]
fn buffered_ranges_grow_as_blocks_arrive_and_shrink_on_eviction() {
    let rt = runtime();
    let cache = Arc::new(BlockCache::new(100 * BLOCK, 4 * BLOCK));
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let report = semaphore_player::BufferedReport::new(Arc::new(move |event| {
        let _ = tx.lock().unwrap().send(event);
    }));
    let first = MemoryFile::new(10 * BLOCK);
    let mut a = RangeSource::open(
        first.clone(),
        "first",
        Some(10 * BLOCK as u64),
        cache.clone(),
        rt.handle().clone(),
        Cancel::default(),
    )
    .unwrap()
    .with_buffered(report);

    // One byte: block 0 and three blocks of read-ahead.
    a.read_exact(&mut [0u8; 1]).unwrap();
    let growing = buffered_until(&rx, |r| r == [0.0..0.4]);
    assert_eq!(growing[0], [], "reported once on open, before any block");
    for pair in growing.windows(2) {
        assert!(coverage(&pair[1]) >= coverage(&pair[0]), "{growing:?}");
        assert!(pair[1].windows(2).all(|w| w[0].end < w[1].start), "merged");
    }
    assert!(
        growing.len() <= 5,
        "at most one report per change: {growing:?}"
    );
    assert_eq!(cache.ranges("first", 10 * BLOCK as u64), [0.0..0.4]);

    // Another file's blocks push the first file's out of the 4-block cache.
    let second = MemoryFile::new(10 * BLOCK);
    let mut b = RangeSource::open(
        second,
        "second",
        Some(10 * BLOCK as u64),
        cache.clone(),
        rt.handle().clone(),
        Cancel::default(),
    )
    .unwrap();
    b.read_exact(&mut [0u8; 1]).unwrap();
    let shrinking = buffered_until(&rx, |r| r.is_empty());
    for pair in shrinking.windows(2) {
        assert!(coverage(&pair[1]) <= coverage(&pair[0]), "{shrinking:?}");
    }
    drop(a);
    drop(b);
}

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemSecrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn save(&self, key: String, value: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn delete(&self, key: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// A signed-in backend on a fake server, with `file` uploaded: its id and size.
async fn served(file: &str) -> (FakeServer, HttpBackend, String, u64) {
    semaphore_net::install_crypto_provider();
    let server = FakeServer::start(ScenarioSource::Named("big-community"))
        .await
        .expect("the scenario loads");
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), ClientInfo::desktop());
    backend.set_server_url(server.base_url());
    backend
        .auth_controller_login(semaphore_wire::types::LoginRequestDto {
            username: "me".into(),
            password: "pw".into(),
        })
        .await
        .expect("signs in");
    let bytes = fixture(file);
    let size = bytes.len() as u64;
    let uploaded = backend
        .file_upload_controller_upload_file(
            FileUpload {
                filename: file.into(),
                mime_type: "video/webm".into(),
                source: semaphore_core::backend::UploadSource::Bytes(Arc::new(bytes)),
                resource_type: semaphore_wire::enums::ResourceType::MessageAttachment,
                // As the app uploads an attachment: for the message it belongs to, which is what
                // the file routes' access check reads.
                resource_id: Some("msg-14".into()),
            },
            Arc::new(|_| {}),
        )
        .await
        .expect("uploads");
    (server, backend, uploaded.id.to_string(), size)
}

fn file_requests(server: &FakeServer) -> Vec<u16> {
    server
        .requests()
        .iter()
        .filter_map(|record| match record {
            Record::Http {
                operation: Some("FileController_getFile"),
                status,
                ..
            } => Some(*status),
            _ => None,
        })
        .collect()
}

fn refreshes(server: &FakeServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|r| matches!(r, Record::Http { path, .. } if path == "/api/auth/refresh"))
        .count()
}

#[test]
fn the_fake_server_serves_a_fixture_by_range_and_it_decodes() {
    let rt = runtime();
    let (server, backend, id, size) = rt.block_on(served("vp9-opus.webm"));
    let cache = Arc::new(BlockCache::default());
    let fetch = Arc::new(HttpFile::new(backend.clone(), id.clone()));
    // Size unknown: learned from the first block's Content-Range.
    let range = RangeSource::open(
        fetch,
        &id,
        None,
        cache,
        rt.handle().clone(),
        Cancel::default(),
    )
    .expect("opens");
    assert_eq!(range.size(), size);
    let mut media = Media::open(range).expect("demuxes over HTTP");
    media.enable(0).expect("vp9");
    let mut frames = 0;
    while let Some(frame) = media.next_frame().expect("decodes") {
        if matches!(frame, Frame::Video(_)) {
            frames += 1;
        }
    }
    assert_eq!(frames, 20);
    let statuses = file_requests(&server);
    assert!(
        !statuses.is_empty() && statuses.iter().all(|s| *s == 206),
        "{statuses:?}"
    );

    // The access token runs out: one refresh, and reading goes on.
    server.expire_access_token();
    let before = refreshes(&server);
    let fetch = Arc::new(HttpFile::new(backend, id.clone()));
    let mut range = RangeSource::open(
        fetch,
        &id,
        Some(size),
        Arc::new(BlockCache::default()),
        rt.handle().clone(),
        Cancel::default(),
    )
    .unwrap();
    let mut bytes = Vec::new();
    range
        .read_to_end(&mut bytes)
        .expect("reads after a refresh");
    assert!(bytes == fixture("vp9-opus.webm"), "the bytes differ");
    assert_eq!(refreshes(&server) - before, 1);
    drop(server);
}

#[test]
fn a_fixture_plays_to_its_end_over_http() {
    let rt = runtime();
    let (server, backend, id, size) = rt.block_on(served("vp9-opus.webm"));
    let cache = Arc::new(BlockCache::default());
    let players = DesktopPlayers::new(
        Arc::new(VirtualIo::new()),
        http_opener(server_a(), backend, cache.clone(), rt.handle().clone()),
    );
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let player = players.open_with_sink(
        PlaybackSource::Attachment(AttachmentSource {
            file_id: id.clone(),
            filename: "vp9-opus.webm".into(),
            mime_type: "video/webm".into(),
            size,
            has_thumbnail: false,
        }),
        Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }),
        None,
    );
    player.play();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left).expect("events until the end") {
            PlayerEvent::State(PlaybackState::Ended) => break,
            PlayerEvent::State(PlaybackState::Failed(error)) => panic!("failed: {error:?}"),
            _ => {}
        }
    }
    assert!(
        cache.bytes() > 0 && cache.bytes() <= BLOCK,
        "{} bytes cached",
        cache.bytes()
    );
    // Kept under the server too: another server's file of the same id gets none of these.
    let b = ServerId::try_from("00000000000000b0".to_owned()).unwrap();
    assert!(!cache.ranges(&cache_key(&server_a(), &id), size).is_empty());
    assert_eq!(cache.ranges(&cache_key(&b, &id), size), []);
    assert_eq!(cache.ranges(&id, size), []);
    drop(player);
    let deadline = Instant::now() + Duration::from_secs(5);
    while cache.bytes() > 0 {
        assert!(
            Instant::now() < deadline,
            "the player's blocks were never freed"
        );
        std::thread::yield_now();
    }
    drop(server);
}

fn server_a() -> ServerId {
    ServerId::try_from("00000000000000a0".to_owned()).unwrap()
}

/// A server that ignores `Range` for a file of 5 MiB: it says so and sends nothing more.
fn ignores_range(rt: &tokio::runtime::Runtime) -> (HttpBackend, Arc<AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    semaphore_net::install_crypto_provider();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let counted = requests.clone();
    rt.spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            counted.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request).await;
                let head =
                    "HTTP/1.1 200 OK\r\ncontent-length: 5242880\r\nconnection: close\r\n\r\n";
                let _ = stream.write_all(head.as_bytes()).await;
            });
        }
    });
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), ClientInfo::desktop());
    backend.set_server_url(url);
    (backend, requests)
}

fn first_failure(rt: &tokio::runtime::Runtime, opener: Opener, size: u64) -> PlayerError {
    let _enter = rt.enter();
    let players = DesktopPlayers::new(Arc::new(VirtualIo::new()), opener);
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let player = players.open_with_sink(
        PlaybackSource::Attachment(AttachmentSource {
            file_id: "f".into(),
            filename: "big.webm".into(),
            mime_type: "video/webm".into(),
            size,
            has_thumbnail: false,
        }),
        Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }),
        None,
    );
    player.play();
    loop {
        let event = rx.recv_timeout(Duration::from_secs(15)).expect("a failure");
        if let PlayerEvent::State(PlaybackState::Failed(error)) = event {
            return error;
        }
    }
}

#[test]
fn a_server_that_ignores_range_fails_the_player_with_its_own_error() {
    let rt = runtime();
    // With the size from the attachment (the read fails in the demuxer), and without it (the
    // first block, fetched to learn the size, fails).
    for size in [5 << 20, 0] {
        let cache = Arc::new(BlockCache::default());
        let (backend, requests) = ignores_range(&rt);
        let opener = http_opener(server_a(), backend, cache, rt.handle().clone());
        assert_eq!(
            first_failure(&rt, opener, size),
            PlayerError::NoPartialDownloads,
            "size {size}"
        );
        // Neither retried nor read ahead: the refusal is the first answer, and the last asked.
        assert_eq!(requests.load(Ordering::SeqCst), 1, "size {size}");
    }
}

#[test]
fn a_refused_fetch_is_not_retried() {
    let rt = runtime();
    let file = MemoryFile::new(BLOCK);
    file.fail(1, false);
    file.failures.lock().unwrap()[0].message = NO_PARTIAL.into();
    let cache = Arc::new(BlockCache::default());
    let fetch = file.clone();
    let handle = rt.handle().clone();
    let opener: Opener = Arc::new(move |_, cancel, buffered| {
        let range = RangeSource::open(
            fetch.clone(),
            "file",
            Some(BLOCK as u64),
            cache.clone(),
            handle.clone(),
            cancel.clone(),
        )
        .unwrap();
        Ok(Opened::Bytes(Box::new(
            range.with_buffered(buffered.clone()),
        )))
    });
    assert_eq!(
        first_failure(&rt, opener, BLOCK as u64),
        PlayerError::NoPartialDownloads
    );
    assert_eq!(file.calls_for(0), 1);
}

/// The server's short throttle: more than 20 requests in a second are answered 429, with the
/// wait it asks for.
struct Throttled {
    file: Arc<MemoryFile>,
    starts: Mutex<Vec<Instant>>,
    refused: AtomicUsize,
}

impl RangeFetch for Throttled {
    fn fetch(&self, start: u64, end: u64) -> FetchFuture {
        let now = Instant::now();
        let mut starts = self.starts.lock().unwrap();
        starts.retain(|at| now - *at < Duration::from_secs(1));
        if starts.len() >= 20 {
            self.refused.fetch_add(1, Ordering::SeqCst);
            return Box::pin(async {
                Err(FetchError {
                    retryable: true,
                    message: "429".into(),
                    retry_after: Some(Duration::from_secs(1)),
                })
            });
        }
        starts.push(now);
        self.file.fetch(start, end)
    }
}

#[test]
fn a_fast_read_stays_under_the_servers_rate_limit() {
    let rt = runtime();
    let file = MemoryFile::new(30 * BLOCK);
    let server = Arc::new(Throttled {
        file: file.clone(),
        starts: Mutex::new(Vec::new()),
        refused: AtomicUsize::new(0),
    });
    let mut source = RangeSource::open(
        server.clone(),
        "throttled",
        Some(file.bytes.len() as u64),
        Arc::new(BlockCache::default()),
        rt.handle().clone(),
        Cancel::default(),
    )
    .unwrap();
    let mut out = Vec::new();
    source.read_to_end(&mut out).unwrap();
    assert!(out == file.bytes);
    assert_eq!(server.refused.load(Ordering::SeqCst), 0);
}

#[test]
fn a_refusals_retry_after_is_waited_for() {
    let rt = runtime();
    let file = MemoryFile::new(BLOCK);
    file.failures.lock().unwrap().push_back(FetchError {
        retryable: true,
        message: "429".into(),
        retry_after: Some(Duration::from_millis(900)),
    });
    let mut source = source(
        &file,
        &Arc::new(BlockCache::default()),
        &rt,
        Cancel::default(),
    );
    let started = Instant::now();
    let mut byte = [0u8; 1];
    source.read_exact(&mut byte).unwrap();
    assert!(started.elapsed() >= Duration::from_millis(900));
    assert_eq!(file.calls_for(0), 2);
}

/// Reads nine blocks at once: each read asks for three more, so a second's twelve turns are
/// taken once the last of them has started. The source is kept, so that they do start.
fn use_up_a_seconds_turns(file: &Arc<MemoryFile>, range: &mut RangeSource) {
    let mut buf = vec![0u8; 9 * BLOCK];
    range.read_exact(&mut buf).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while file.calls.lock().unwrap().len() < 12 {
        assert!(Instant::now() < deadline, "the read-ahead never started");
        std::thread::yield_now();
    }
}

#[test]
fn the_snapshot_and_the_files_are_paced_apart() {
    let rt = runtime();
    let cache = Arc::new(BlockCache::default());
    let files = MemoryFile::new(20 * BLOCK);
    let mut used = source(&files, &cache, &rt, Cancel::default());
    use_up_a_seconds_turns(&files, &mut used);
    let snapshot = MemoryFile::new(BLOCK);
    snapshot.snapshot.store(true, Ordering::SeqCst);
    let started = Instant::now();
    let mut byte = [0u8; 1];
    source(&snapshot, &cache, &rt, Cancel::default())
        .read_exact(&mut byte)
        .unwrap();
    assert!(started.elapsed() < Duration::from_millis(500));
}

#[test]
fn a_seek_drops_the_read_ahead_still_waiting_for_its_turn() {
    let rt = runtime();
    let file = MemoryFile::new(40 * BLOCK);
    let cache = Arc::new(BlockCache::default());
    let mut range = source(&file, &cache, &rt, Cancel::default());
    use_up_a_seconds_turns(&file, &mut range);
    // Block 9 is here; its read-ahead (12) waits for a turn.
    let mut byte = [0u8; 1];
    range.read_exact(&mut byte).unwrap();
    range.seek(SeekFrom::Start(30 * BLOCK as u64)).unwrap();
    range.read_exact(&mut byte).unwrap();
    assert_eq!(byte[0], file.bytes[30 * BLOCK]);
    // A turn that came free for block 30 was free for 12 as well, had it still been asking.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(file.calls_for(12 * BLOCK as u64), 0);
}

/// Opens a source that has to ask for the file's size, and closes it 100 ms later.
fn open_and_close(
    file: &Arc<MemoryFile>,
    cache: &Arc<BlockCache>,
    rt: &tokio::runtime::Runtime,
) -> Duration {
    let cancel = Cancel::default();
    let close = cancel.clone();
    let closer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        close.cancel();
    });
    let started = Instant::now();
    let opened = RangeSource::open(
        file.clone(),
        "closing",
        None,
        cache.clone(),
        rt.handle().clone(),
        cancel,
    );
    assert!(opened.is_err());
    closer.join().unwrap();
    started.elapsed()
}

#[test]
fn closing_ends_the_wait_for_a_turn_and_takes_none() {
    let rt = runtime();
    let cache = Arc::new(BlockCache::default());
    let files = MemoryFile::new(20 * BLOCK);
    let mut used = source(&files, &cache, &rt, Cancel::default());
    use_up_a_seconds_turns(&files, &mut used);
    let file = MemoryFile::new(BLOCK);
    let took = open_and_close(&file, &cache, &rt);
    assert!(took < Duration::from_millis(600), "{took:?}");
    assert!(file.calls.lock().unwrap().is_empty(), "nothing was asked");
}

#[test]
fn closing_ends_the_wait_a_retry_after_asked_for() {
    let rt = runtime();
    let file = MemoryFile::new(BLOCK);
    file.failures.lock().unwrap().push_back(FetchError {
        retryable: true,
        message: "429".into(),
        retry_after: Some(Duration::from_secs(30)),
    });
    let took = open_and_close(&file, &Arc::new(BlockCache::default()), &rt);
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert_eq!(file.calls_for(0), 1);
}

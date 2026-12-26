//! Attachment bytes over HTTP range requests, for a player's decode thread.
//!
//! - **Blocks.** The file is read in 2 MiB blocks (`GET /api/file/{id}` with `Range`, bearer
//!   token; `semaphore-net` refreshes a refused token once). Reading a block also asks for the
//!   next [`READ_AHEAD`] in the background, on the app's tokio runtime.
//! - **Rate.** All players together start at most [`PACE`] requests, under the server's limits,
//!   so a seek's burst waits here instead of being refused there.
//! - **Retries.** A retryable failure (network, 5xx, 429) is retried 3 times with backoff
//!   (250, 500, 1000 ms, or the server's `Retry-After` when that is longer); anything else fails the read at once, and the player reports a
//!   network error. A block that used up its retries has failed the read that was waiting for it:
//!   that read fails without fetching it again, and a later read is a fresh attempt at it.
//! - **Memory only.** Blocks live in a [`BlockCache`]: at most 16 MiB per player and 32 MiB in
//!   all, least recently used out first, apart from the 64 MiB image cache so a long video can't
//!   evict avatars. Nothing is written to disk.
//! - **Cancellation.** [`Cancel`] (held by the player) ends a read that is waiting and aborts
//!   the fetches in flight; dropping the source does too, and frees its blocks.

use crate::buffered::{BufferedReport, merged_ranges};
use crate::engine::{Cancel, Opened, Opener};
use semaphore_core::backend::client_codes;
use semaphore_core::player::{PlaybackSource, PlayerError};
use semaphore_core::servers::ServerId;
use semaphore_net::HttpBackend;
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use tokio::time::Instant;

pub const BLOCK: usize = 2 << 20;
pub const PER_PLAYER: usize = 16 << 20;
pub const TOTAL: usize = 32 << 20;
pub const READ_AHEAD: u64 = 3;
pub const RETRIES: u32 = 3;
/// At most so many range requests start within each window on one route, over all players. The
/// server counts each route (files, preview snapshots) on its own: 20 a second, 100 in 10 s and
/// 500 a minute, which the app's other requests for that route share.
pub const PACE: [(Duration, usize); 3] = [
    (Duration::from_secs(1), 12),
    (Duration::from_secs(10), 60),
    (Duration::from_secs(60), 400),
];
/// The longest a `Retry-After` is waited for.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
// A read and its read-ahead never evict each other.
const _: () = assert!((READ_AHEAD as usize + 1) * BLOCK <= PER_PLAYER / 2);
/// The [`FetchError::message`] of a server that ignores `Range` for a file too large to take
/// whole: the player fails with [`PlayerError::NoPartialDownloads`].
pub const NO_PARTIAL: &str = "the server doesn't support partial downloads";
const BACKOFF: Duration = Duration::from_millis(250);
/// How often a waiting read looks at its cancel flag.
const CANCEL_CHECK: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchError {
    pub retryable: bool,
    pub message: String,
    /// How long the server said to wait before asking again.
    pub retry_after: Option<Duration>,
}

/// One range's bytes and, when the server said, the whole file's size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub bytes: Vec<u8>,
    pub size: Option<u64>,
}

pub type FetchFuture = Pin<Box<dyn Future<Output = Result<Fetched, FetchError>> + Send>>;

/// Reads bytes `start..=end` of one file.
pub trait RangeFetch: Send + Sync + 'static {
    /// Whether these are the preview snapshot's requests, which the server counts apart from
    /// the files'.
    fn snapshot(&self) -> bool {
        false
    }

    fn fetch(&self, start: u64, end: u64) -> FetchFuture;
}

/// A backend file, through `HttpBackend::file_range`, or a replay preview snapshot, through
/// `HttpBackend::snapshot_range`.
pub struct HttpFile {
    backend: HttpBackend,
    file_id: String,
    snapshot: bool,
}

impl HttpFile {
    pub fn new(backend: HttpBackend, file_id: impl Into<String>) -> Self {
        Self {
            backend,
            file_id: file_id.into(),
            snapshot: false,
        }
    }

    /// The preview snapshot `snapshot_id`: WebM for a VP8 share, MP4 for an H.264 one.
    pub fn snapshot(backend: HttpBackend, snapshot_id: impl Into<String>) -> Self {
        Self {
            backend,
            file_id: snapshot_id.into(),
            snapshot: true,
        }
    }
}

impl RangeFetch for HttpFile {
    fn snapshot(&self) -> bool {
        self.snapshot
    }

    fn fetch(&self, start: u64, end: u64) -> FetchFuture {
        let backend = self.backend.clone();
        let id = self.file_id.clone();
        let snapshot = self.snapshot;
        Box::pin(async move {
            let range = if snapshot {
                backend.snapshot_range(&id, start, end).await
            } else {
                backend.file_range(&id, start, end).await
            };
            match range {
                Ok(range) => Ok(Fetched {
                    bytes: range.bytes,
                    size: range.size,
                }),
                Err(error) if error.code.as_str() == client_codes::CLIENT_NO_RANGE => {
                    Err(FetchError {
                        retryable: false,
                        message: NO_PARTIAL.into(),
                        retry_after: None,
                    })
                }
                Err(error) => Err(FetchError {
                    retryable: error.retryable
                        || error.status == 0
                        || error.status == 429
                        || error.status >= 500,
                    message: format!("{} {}", error.status, error.message),
                    retry_after: error.retry_after_ms.map(Duration::from_millis),
                }),
            }
        })
    }
}

struct Listener {
    file: Arc<str>,
    size: u64,
    report: BufferedReport,
    runtime: Option<Handle>,
}

/// Reports owed after a change, sent once the cache's lock is released.
type Owed = Vec<(BufferedReport, Vec<Range<f32>>, Option<Handle>)>;

struct Entry {
    data: Arc<Vec<u8>>,
    owner: u64,
    used: u64,
}

#[derive(Default)]
struct CacheInner {
    blocks: HashMap<(Arc<str>, u64), Entry>,
    owned: HashMap<u64, usize>,
    /// Released owners: a fetch of theirs that finishes late inserts nothing.
    gone: HashSet<u64>,
    /// Sources that report their file's fetched ranges, by owner.
    listeners: HashMap<u64, Listener>,
    total: usize,
    tick: u64,
}

/// When the latest requests started, to keep within [`PACE`].
#[derive(Default)]
struct Pacer(Mutex<VecDeque<Instant>>);

impl Pacer {
    /// How long until one more may start at `now`; taken (counted) when zero.
    fn take(&self, now: Instant) -> Option<Duration> {
        let mut starts = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let longest = PACE[PACE.len() - 1].0;
        while starts.front().is_some_and(|at| now - *at >= longest) {
            starts.pop_front();
        }
        let wait = PACE
            .iter()
            .filter_map(|&(window, most)| {
                let free = starts[starts.len().checked_sub(most)?] + window;
                (free > now).then(|| free - now)
            })
            .max();
        if wait.is_none() {
            starts.push_back(now);
        }
        wait
    }

    /// Waits for a slot and takes it. `false`, taking none, once `cancel` is set.
    async fn turn(&self, cancel: &Cancel) -> bool {
        loop {
            if cancel.is_cancelled() {
                return false;
            }
            let Some(wait) = self.take(Instant::now()) else {
                return true;
            };
            tokio::time::sleep(wait.min(CANCEL_CHECK)).await;
        }
    }
}

/// Sleeps for `wait`, or until `cancel` is set.
async fn pause(wait: Duration, cancel: &Cancel) {
    let until = Instant::now() + wait;
    while !cancel.is_cancelled() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        tokio::time::sleep(left.min(CANCEL_CHECK)).await;
    }
}

/// Blocks of attachments being played, in memory, shared by every player.
pub struct BlockCache {
    per_owner: usize,
    total: usize,
    inner: Mutex<CacheInner>,
    /// Every player's requests are paced together (the cache is what they share), the files'
    /// and the snapshots' apart.
    files: Pacer,
    snapshots: Pacer,
}

impl Default for BlockCache {
    fn default() -> Self {
        Self::new(PER_PLAYER, TOTAL)
    }
}

impl BlockCache {
    pub fn new(per_owner: usize, total: usize) -> Self {
        Self {
            per_owner,
            total,
            inner: Mutex::new(CacheInner::default()),
            files: Pacer::default(),
            snapshots: Pacer::default(),
        }
    }

    fn pacer(&self, fetch: &dyn RangeFetch) -> &Pacer {
        if fetch.snapshot() {
            &self.snapshots
        } else {
            &self.files
        }
    }

    fn lock(&self) -> MutexGuard<'_, CacheInner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn get(&self, file: &Arc<str>, index: u64) -> Option<Arc<Vec<u8>>> {
        let mut inner = self.lock();
        inner.tick += 1;
        let tick = inner.tick;
        let entry = inner.blocks.get_mut(&(file.clone(), index))?;
        entry.used = tick;
        Some(entry.data.clone())
    }

    fn insert(&self, owner: u64, file: Arc<str>, index: u64, data: Arc<Vec<u8>>) {
        let owed = self.insert_locked(owner, file, index, data);
        Self::pay(owed);
    }

    fn insert_locked(&self, owner: u64, file: Arc<str>, index: u64, data: Arc<Vec<u8>>) -> Owed {
        let mut inner = self.lock();
        if inner.gone.contains(&owner) {
            return Vec::new();
        }
        let mut changed: HashSet<Arc<str>> = HashSet::from([file.clone()]);
        inner.tick += 1;
        let used = inner.tick;
        let key = (file, index);
        let len = data.len();
        if let Some(old) = inner
            .blocks
            .insert(key.clone(), Entry { data, owner, used })
        {
            inner.total -= old.data.len();
            *inner.owned.entry(old.owner).or_default() -= old.data.len();
        }
        inner.total += len;
        *inner.owned.entry(owner).or_default() += len;
        // The owner's oldest first, then anyone's, never the block just added.
        while inner.owned.get(&owner).copied().unwrap_or(0) > self.per_owner {
            match Self::evict(&mut inner, Some(owner), &key) {
                Some(file) => changed.insert(file),
                None => break,
            };
        }
        while inner.total > self.total {
            match Self::evict(&mut inner, None, &key) {
                Some(file) => changed.insert(file),
                None => break,
            };
        }
        Self::owed(&inner, &changed)
    }

    /// What each listener on a `changed` file now holds.
    fn owed(inner: &CacheInner, changed: &HashSet<Arc<str>>) -> Owed {
        inner
            .listeners
            .values()
            .filter(|l| changed.contains(&l.file))
            .map(|l| {
                (
                    l.report.clone(),
                    Self::ranges_locked(inner, &l.file, l.size),
                    l.runtime.clone(),
                )
            })
            .collect()
    }

    fn pay(owed: Owed) {
        for (report, ranges, runtime) in owed {
            report.report(ranges, runtime.as_ref());
        }
    }

    fn ranges_locked(inner: &CacheInner, file: &Arc<str>, size: u64) -> Vec<Range<f32>> {
        let indices = inner
            .blocks
            .keys()
            .filter(|(f, _)| f == file)
            .map(|(_, index)| *index)
            .collect();
        merged_ranges(indices, BLOCK as u64, size)
    }

    /// The fetched parts of `file` (`size` bytes), as fractions of it.
    pub fn ranges(&self, file: &str, size: u64) -> Vec<Range<f32>> {
        Self::ranges_locked(&self.lock(), &Arc::from(file), size)
    }

    /// `owner` reports `file`'s ranges from now on (and once now), until released.
    fn listen(&self, owner: u64, listener: Listener) {
        let owed = {
            let mut inner = self.lock();
            if inner.gone.contains(&owner) {
                return;
            }
            let now = (
                listener.report.clone(),
                Self::ranges_locked(&inner, &listener.file, listener.size),
                listener.runtime.clone(),
            );
            inner.listeners.insert(owner, listener);
            vec![now]
        };
        Self::pay(owed);
    }

    /// Removes a block and returns its file, or `None` when nothing may go.
    fn evict(
        inner: &mut CacheInner,
        owner: Option<u64>,
        keep: &(Arc<str>, u64),
    ) -> Option<Arc<str>> {
        let victim = inner
            .blocks
            .iter()
            .filter(|(key, entry)| *key != keep && owner.is_none_or(|o| entry.owner == o))
            .min_by_key(|(_, entry)| entry.used)
            .map(|(key, _)| key.clone());
        let victim = victim?;
        if let Some(entry) = inner.blocks.remove(&victim) {
            inner.total -= entry.data.len();
            *inner.owned.entry(entry.owner).or_default() -= entry.data.len();
        }
        Some(victim.0)
    }

    /// Frees every block `owner` fetched (its player went away).
    pub fn release(&self, owner: u64) {
        let owed = {
            let mut inner = self.lock();
            let changed: HashSet<Arc<str>> = inner
                .blocks
                .iter()
                .filter(|(_, entry)| entry.owner == owner)
                .map(|((file, _), _)| file.clone())
                .collect();
            inner.blocks.retain(|_, entry| entry.owner != owner);
            inner.owned.remove(&owner);
            inner.listeners.remove(&owner);
            inner.gone.insert(owner);
            inner.total = inner.blocks.values().map(|e| e.data.len()).sum();
            Self::owed(&inner, &changed)
        };
        Self::pay(owed);
    }

    /// Bytes held in all.
    pub fn bytes(&self) -> usize {
        self.lock().total
    }

    /// Bytes held for `owner`.
    pub fn bytes_of(&self, owner: u64) -> usize {
        self.lock().owned.get(&owner).copied().unwrap_or(0)
    }
}

#[derive(Default)]
struct Flight {
    pending: HashSet<u64>,
    failed: HashMap<u64, FetchError>,
}

struct Shared {
    flight: Mutex<Flight>,
    done: Condvar,
}

impl Shared {
    fn flight(&self) -> MutexGuard<'_, Flight> {
        self.flight.lock().unwrap_or_else(|p| p.into_inner())
    }
}

static OWNERS: AtomicU64 = AtomicU64::new(1);

/// A file as `Read + Seek`, block by block over [`RangeFetch`]. Blocking: for the decode thread.
pub struct RangeSource {
    file: Arc<str>,
    size: u64,
    position: u64,
    /// A block has come: reads ahead from now on. Before, a server that refuses ranges would be
    /// asked for five blocks at once.
    arrived: bool,
    fetch: Arc<dyn RangeFetch>,
    cache: Arc<BlockCache>,
    owner: u64,
    runtime: Handle,
    cancel: Cancel,
    shared: Arc<Shared>,
    tasks: Vec<Task>,
    report: Option<BufferedReport>,
}

impl RangeSource {
    /// `size` from the attachment's metadata; `None` learns it from the first block's
    /// `Content-Range`, fetched here (so this blocks).
    pub fn open(
        fetch: Arc<dyn RangeFetch>,
        file_id: &str,
        size: Option<u64>,
        cache: Arc<BlockCache>,
        runtime: Handle,
        cancel: Cancel,
    ) -> io::Result<Self> {
        let mut source = Self {
            file: Arc::from(file_id),
            size: size.unwrap_or(u64::MAX),
            position: 0,
            arrived: false,
            fetch,
            cache,
            owner: OWNERS.fetch_add(1, Ordering::Relaxed),
            runtime,
            cancel,
            shared: Arc::new(Shared {
                flight: Mutex::new(Flight::default()),
                done: Condvar::new(),
            }),
            tasks: Vec::new(),
            report: None,
        };
        if size.is_none() {
            let learned = source.learn_size()?;
            source.size = learned;
            source.arrived = true;
        }
        Ok(source)
    }

    /// Reports this file's fetched ranges to `report` (now, and after each block lands or is
    /// evicted) until the source is dropped.
    pub fn with_buffered(mut self, report: BufferedReport) -> Self {
        self.report = Some(report.clone());
        self.cache.listen(
            self.owner,
            Listener {
                file: self.file.clone(),
                size: self.size,
                report,
                runtime: Some(self.runtime.clone()),
            },
        );
        self
    }

    /// This source's share of the cache.
    pub fn owner(&self) -> u64 {
        self.owner
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    fn learn_size(&mut self) -> io::Result<u64> {
        let fetch = self.fetch.clone();
        let cancel = self.cancel.clone();
        let cache = self.cache.clone();
        let fetched = self
            .runtime
            .block_on(async move {
                let pacer = cache.pacer(&*fetch);
                let sent = AtomicBool::new(false);
                fetch_with_retries(&*fetch, pacer, &sent, 0, BLOCK as u64 - 1, &cancel).await
            })
            .map_err(|e| io::Error::other(e.message))?;
        let size = fetched
            .size
            .ok_or_else(|| io::Error::other("the server didn't say the file's size"))?;
        self.cache
            .insert(self.owner, self.file.clone(), 0, Arc::new(fetched.bytes));
        Ok(size)
    }

    fn blocks(&self) -> u64 {
        self.size.div_ceil(BLOCK as u64)
    }

    /// Starts fetching `index` unless it is cached, already on its way, or has already failed for
    /// the read that is waiting: a block that used up its retries failed that read, so a read which
    /// finds the failure a moment too late (just before the fetch recorded it) can't start a
    /// second round of them.
    fn request(&mut self, index: u64) {
        if index >= self.blocks() || self.cache.get(&self.file, index).is_some() {
            return;
        }
        {
            let mut flight = self.shared.flight();
            if flight.failed.contains_key(&index) || !flight.pending.insert(index) {
                return;
            }
        }
        let start = index * BLOCK as u64;
        let end = (start + BLOCK as u64).min(self.size) - 1;
        let (fetch, cache, shared, cancel) = (
            self.fetch.clone(),
            self.cache.clone(),
            self.shared.clone(),
            self.cancel.clone(),
        );
        let (file, owner) = (self.file.clone(), self.owner);
        let report = self.report.clone();
        self.tasks.retain(|task| !task.handle.is_finished());
        let sent = Arc::new(AtomicBool::new(false));
        let queued = sent.clone();
        let handle = self.runtime.spawn(async move {
            let pacer = cache.pacer(&*fetch);
            let result = fetch_with_retries(&*fetch, pacer, &sent, start, end, &cancel).await;
            // Cached before it stops being pending, so a reader never asks for it twice.
            match result {
                Ok(fetched) => {
                    cache.insert(owner, file, index, Arc::new(fetched.bytes));
                    shared.flight().pending.remove(&index);
                }
                Err(error) => {
                    if error.message == NO_PARTIAL
                        && let Some(report) = report
                    {
                        report.refuse();
                    }
                    let mut flight = shared.flight();
                    flight.pending.remove(&index);
                    flight.failed.insert(index, error);
                }
            }
            shared.done.notify_all();
        });
        self.tasks.push(Task {
            index,
            sent: queued,
            handle,
        });
    }

    /// Drops the requests still waiting for their turn that a read at `index` has no use for
    /// (a seek moved on), so that its own go first.
    fn drop_outdated(&mut self, index: u64) {
        let shared = self.shared.clone();
        self.tasks.retain(|task| {
            let wanted = (index..=index + READ_AHEAD).contains(&task.index);
            if wanted || task.sent.load(Ordering::SeqCst) {
                return true;
            }
            task.handle.abort();
            shared.flight().pending.remove(&task.index);
            false
        });
    }

    fn read_ahead(&mut self, index: u64) {
        for ahead in index + 1..=index + READ_AHEAD {
            self.request(ahead);
        }
    }

    fn block(&mut self, index: u64) -> io::Result<Arc<Vec<u8>>> {
        loop {
            if self.cancel.is_cancelled() {
                return Err(io::Error::other("cancelled"));
            }
            if let Some(block) = self.cache.get(&self.file, index) {
                return Ok(block);
            }
            if let Some(error) = self.shared.flight().failed.get(&index).cloned() {
                return Err(io::Error::other(error.message));
            }
            self.request(index);
            let flight = self.shared.flight();
            if flight.pending.contains(&index) {
                // Woken by the fetch finishing; the timeout is only to see a cancel.
                let _ = self.shared.done.wait_timeout(flight, CANCEL_CHECK);
            }
        }
    }
}

/// A block being fetched: whether it is asking the server now, or waiting for its turn.
struct Task {
    index: u64,
    sent: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

async fn fetch_with_retries(
    fetch: &dyn RangeFetch,
    pacer: &Pacer,
    sent: &AtomicBool,
    start: u64,
    end: u64,
    cancel: &Cancel,
) -> Result<Fetched, FetchError> {
    let mut attempt = 0;
    loop {
        sent.store(false, Ordering::SeqCst);
        if !pacer.turn(cancel).await {
            return Err(FetchError {
                retryable: false,
                message: "cancelled".into(),
                retry_after: None,
            });
        }
        sent.store(true, Ordering::SeqCst);
        let result = fetch
            .fetch(start, end)
            .await
            .and_then(|fetched| whole(fetched, start, end));
        match result {
            Ok(fetched) => return Ok(fetched),
            Err(error) if error.retryable && attempt < RETRIES => {
                // A bounded retry's backoff, not a wait for something to happen.
                let asked = error.retry_after.unwrap_or_default();
                let backoff = BACKOFF * 2u32.pow(attempt);
                let wait = asked.min(MAX_RETRY_AFTER).max(backoff);
                log::warn!(
                    "player: a range request failed ({}); trying again in {wait:?}",
                    loggable(&error.message)
                );
                sent.store(false, Ordering::SeqCst);
                pause(wait, cancel).await;
                attempt += 1;
            }
            Err(error) => {
                if !cancel.is_cancelled() {
                    log::warn!(
                        "player: a range request failed for good ({})",
                        loggable(&error.message)
                    );
                }
                return Err(error);
            }
        }
    }
}

/// What of a [`FetchError::message`] goes in the log: the status, or our own words. A network
/// error's text can name the server and the file's address.
fn loggable(message: &str) -> &str {
    let status = message.split(' ').next().unwrap_or_default();
    if message == NO_PARTIAL || message.starts_with("a short range") {
        message
    } else if status.parse::<u16>().is_ok_and(|status| status > 0) {
        status
    } else {
        "no answer"
    }
}

/// A block as asked for: `start..=end`, or up to the file's end when the answer says the file
/// stops sooner. Fewer bytes (a dropped connection, a proxy) would be kept as the block and fail
/// every read past them, so they are a retryable failure; more are cut.
fn whole(mut fetched: Fetched, start: u64, end: u64) -> Result<Fetched, FetchError> {
    let last = fetched
        .size
        .map_or(end, |size| end.min(size.saturating_sub(1)));
    let wanted = (last + 1).saturating_sub(start);
    let got = fetched.bytes.len() as u64;
    if got < wanted {
        return Err(FetchError {
            retryable: true,
            message: format!("a short range: {got} of {wanted} bytes from {start}"),
            retry_after: None,
        });
    }
    fetched
        .bytes
        .truncate(usize::try_from(end - start + 1).unwrap_or(usize::MAX));
    Ok(fetched)
}

impl Read for RangeSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.position >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let index = self.position / BLOCK as u64;
        // A read is a fresh attempt at the block it needs: a fetch that used up its retries failed
        // that read, not the source (the server may answer in full now, as `range_edges` expects).
        // Kept for the rest of this read: `request` won't fetch a block that has failed and `block`
        // returns the error, so one read never starts a second round of retries.
        self.shared.flight().failed.remove(&index);
        self.drop_outdated(index);
        if self.arrived {
            // The block wanted first, so that it is first in line for a turn.
            self.request(index);
            self.read_ahead(index);
        }
        let block = self.block(index)?;
        if !self.arrived {
            self.arrived = true;
            self.read_ahead(index);
        }
        let offset = (self.position - index * BLOCK as u64) as usize;
        if offset >= block.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "a short range",
            ));
        }
        let n = buf.len().min(block.len() - offset);
        buf[..n].copy_from_slice(&block[offset..offset + n]);
        self.position += n as u64;
        Ok(n)
    }
}

impl Seek for RangeSource {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.position.checked_add_signed(by),
            SeekFrom::End(by) => self.size.checked_add_signed(by),
        };
        let target = target
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek out of range"))?;
        self.position = target;
        Ok(target)
    }
}

impl Drop for RangeSource {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.handle.abort();
        }
        self.cache.release(self.owner);
    }
}

/// What [`BlockCache`] holds a file's blocks under: two servers may hand out the same file id.
pub fn cache_key(server: &ServerId, file_id: &str) -> String {
    format!("{server}/{file_id}")
}

/// Opens attachments from the backend: a [`RangeSource`] over [`HttpFile`], sharing `cache`. A
/// replay preview snapshot opens the same way, its size learnt from the first answer.
pub fn http_opener(
    server: ServerId,
    backend: HttpBackend,
    cache: Arc<BlockCache>,
    runtime: Handle,
) -> Opener {
    Arc::new(
        move |source: &PlaybackSource, cancel: &Cancel, buffered: &BufferedReport| {
            let (fetch, key, size) = match source {
                PlaybackSource::Attachment(file) => (
                    HttpFile::new(backend.clone(), file.file_id.clone()),
                    cache_key(&server, &file.file_id),
                    (file.size > 0).then_some(file.size),
                ),
                PlaybackSource::ReplaySnapshot { snapshot_id, .. } => (
                    HttpFile::snapshot(backend.clone(), snapshot_id.clone()),
                    cache_key(&server, &source.id()),
                    None,
                ),
            };
            RangeSource::open(
                Arc::new(fetch),
                &key,
                size,
                cache.clone(),
                runtime.clone(),
                cancel.clone(),
            )
            .map(|range| Opened::Bytes(Box::new(range.with_buffered(buffered.clone()))))
            .map_err(|error| {
                log::warn!(
                    "player: cannot open {key}: {}",
                    loggable(&error.to_string())
                );
                if error.to_string() == NO_PARTIAL {
                    PlayerError::NoPartialDownloads
                } else {
                    PlayerError::Network
                }
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_gets_a_status_and_never_an_address() {
        assert_eq!(loggable("429 ThrottlerException: Too Many Requests"), "429");
        assert_eq!(
            loggable("0 error sending request for url (https://chat.example/api/file/x)"),
            "no answer"
        );
        assert_eq!(
            loggable("the server didn't say the file's size"),
            "no answer"
        );
        assert_eq!(loggable(NO_PARTIAL), NO_PARTIAL);
    }

    #[test]
    fn requests_wait_for_the_window_to_move() {
        let pacer = Pacer::default();
        let start = Instant::now();
        for _ in 0..12 {
            assert_eq!(pacer.take(start), None);
        }
        assert_eq!(pacer.take(start), Some(Duration::from_secs(1)));
        let later = start + Duration::from_millis(400);
        assert_eq!(pacer.take(later), Some(Duration::from_millis(600)));
        assert_eq!(pacer.take(start + Duration::from_secs(1)), None);
    }

    #[test]
    fn the_longer_windows_hold_too() {
        let pacer = Pacer::default();
        let start = Instant::now();
        // As fast as the one-second window allows: the ten-second one fills.
        let mut at = start;
        let mut taken = 0;
        while taken < 60 {
            match pacer.take(at) {
                None => taken += 1,
                Some(wait) => at += wait,
            }
        }
        assert_eq!(at - start, Duration::from_secs(4));
        assert_eq!(pacer.take(at), Some(Duration::from_secs(6)));
    }
}

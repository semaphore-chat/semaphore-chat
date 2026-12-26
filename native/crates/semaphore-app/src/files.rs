//! Files the UI draws: attachments, avatars, custom emoji and, when allowed, link-preview images.
//!
//! - **Fetching** goes through `Core::file` (the session's auth and refresh) on the net runtime, or
//!   for preview images through [`PreviewFetcher`], never on the UI thread.
//! - **Encoded bytes** live in one in-memory LRU, [`FileStore`], bounded at [`STORE_BUDGET_BYTES`].
//!   Nothing is written to disk. Every path names its server (`semaphore-file/<ServerId>/…`): two
//!   servers may hand out the same file id, and one's sign-out clears only its own.
//! - **Decoding** is GPUI's: [`AppAssets`] serves the store's bytes under `semaphore-file/`, and
//!   `ImageCacheItem` loads them on its background executor into the list's bounded caches.
//! - **Untrusted images are checked before anyone decodes them**: past [`MAX_IMAGE_BYTES`] or
//!   [`MAX_IMAGE_PIXELS`] (less for animated formats, whose frames multiply) they're refused, and
//!   the UI draws the file row or the initials instead.
//! - **Pictures from other sites** (link-preview images, GIFs and the GIF picker's previews) go
//!   through one entry point, [`third_party`], which refuses while the server's "Load pictures and
//!   previews from other sites" setting is off before it looks anywhere: no request, nothing served
//!   from the store. Turning the setting off drops what was kept ([`set_third_party`]) and any fetch
//!   still on its way.
//! - **Every image passes the frame budget** ([`budget`]) in [`FileStore::finish`] before it's
//!   kept: GPUI decodes every frame of a GIF or WebP up front, whoever sent it.
//! - **Video posters** are the server's thumbnails, through the same store ([`poster_resolver`]).
//! - **Saving** a download asks where with the system's save dialog ([`ask_save_path`]), then
//!   streams the bytes off the UI thread into a temporary file ([`PendingDownload`]), fsynced
//!   and renamed into place. Temporary files left by a crash are removed at the next start
//!   ([`clean_partial_downloads`]). The rigs' headless platform never answers that dialog, so nothing
//!   is saved, or shown, on the machine running them.

pub mod budget;

// The fetcher for pictures from other sites, its destination guard and its caps are shared with
// the mobile hosts (`semaphore_net::third_party`); the store and the one entry point stay here.
pub use semaphore_net::third_party::{
    FetchReport, GIF_MAX_BYTES, PREVIEW_MAX_BYTES, PREVIEW_MAX_REDIRECTS, PREVIEW_TIMEOUT,
    PreviewFetcher, ThirdPartyKind, destinations, fetchable, fetchable_url,
};
const _: () = assert!(
    GIF_MAX_BYTES <= MAX_IMAGE_BYTES,
    "a GIF fetched must be decodable"
);

use crate::runtime::Exec;
use gpui_kit::{AssetSource, RenderImage, Resource, SharedString};
use semaphore_core::Core;
use semaphore_core::backend::DownloadPause;
use semaphore_core::model::{AttachmentKind, AttachmentView, ShareVideoCodec};
use semaphore_core::servers::ServerId;
use semaphore_ui::kit::UiAssets;
use semaphore_ui::messages::{MediaRef, MediaSource};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
// The fetcher's tests below count requests.
#[cfg(test)]
use std::sync::atomic::AtomicUsize;

/// Encoded bytes kept, across every kind of file. Pictures are drawn from the decoded caches, which
/// now hold them at about their drawn size, so the store mostly serves a decode once and the
/// viewer; still twice [`MAX_IMAGE_BYTES`], so the largest image fits beside another.
pub const STORE_BUDGET_BYTES: usize = 32 * 1024 * 1024;
const _: () = assert!(
    STORE_BUDGET_BYTES >= 2 * MAX_IMAGE_BYTES,
    "the largest image must fit beside another"
);
/// An image file bigger than this isn't decoded at all.
pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// Pixels in one frame of a still image, past which it isn't decoded: 64 megapixels is about
/// 256 MB of RGBA, twice the decoded cache's whole budget.
pub const MAX_IMAGE_PIXELS: u64 = 64_000_000;
/// For GIF and WebP, which GPUI decodes every frame of up front.
pub const MAX_ANIMATED_PIXELS: u64 = 4_000_000;
/// The prefix `AppAssets` serves from the store.
pub const ASSET_PREFIX: &str = "semaphore-file/";

/// Why an image won't be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    TooManyBytes(usize),
    TooManyPixels(u64),
    NotAnImage,
}

/// Whether bytes are an image small enough to decode, from the header alone.
pub fn decodable(bytes: &[u8]) -> Result<(), Refusal> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(Refusal::TooManyBytes(bytes.len()));
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| Refusal::NotAnImage)?;
    let format = reader.format().ok_or(Refusal::NotAnImage)?;
    let (width, height) = reader.into_dimensions().map_err(|_| Refusal::NotAnImage)?;
    let pixels = u64::from(width) * u64::from(height);
    let limit = match format {
        image::ImageFormat::Gif | image::ImageFormat::WebP => MAX_ANIMATED_PIXELS,
        _ => MAX_IMAGE_PIXELS,
    };
    if pixels > limit {
        return Err(Refusal::TooManyPixels(pixels));
    }
    Ok(())
}

enum Slot {
    /// On its way, after this many failures (`strikes` of them of a `limited` kind).
    Fetching {
        failures: u32,
        strikes: u32,
    },
    Ready {
        bytes: Arc<Vec<u8>>,
        used: u64,
    },
    /// Refused: not asked for again until the store is cleared.
    Unavailable,
    /// Failed for now: may be asked for again from `retry_at`, or once the connection is back.
    Failed {
        failures: u32,
        strikes: u32,
        retry_at: Instant,
    },
}

/// How long after a first failure a file may be asked for again; doubled for each one after.
const RETRY_FIRST: Duration = Duration::from_secs(5);
/// The longest of those waits.
const RETRY_LONGEST: Duration = Duration::from_secs(300);
/// The longest a server's `Retry-After` is taken at its word.
const RETRY_AFTER_LONGEST: Duration = Duration::from_secs(3600);
/// How many times a [`FetchFailure::limited`] file is asked for before that is remembered.
const ATTEMPTS_LIMITED: u32 = 3;
/// Files that failed before, being asked for again at one time.
const RETRIES_AT_ONCE: usize = 4;

/// Why a fetch brought nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchFailure {
    reason: String,
    /// The answer won't change.
    refused: bool,
    /// May pass, but only [`ATTEMPTS_LIMITED`] attempts are made.
    limited: bool,
    retry_after: Option<Duration>,
}

impl FetchFailure {
    pub fn refused(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            refused: true,
            limited: false,
            retry_after: None,
        }
    }

    /// The network, a busy or a failing server: worth asking again, no sooner than `retry_after`.
    pub fn passing(reason: impl Into<String>, retry_after: Option<Duration>) -> Self {
        Self {
            reason: reason.into(),
            refused: false,
            limited: false,
            retry_after,
        }
    }

    pub fn limited(mut self) -> Self {
        self.limited = true;
        self
    }
}

/// The encoded bytes of everything drawn, by asset path, least recently used first out.
#[derive(Default)]
pub struct FileStore {
    inner: Mutex<StoreInner>,
}

#[derive(Default)]
struct StoreInner {
    slots: HashMap<String, Slot>,
    bytes: usize,
    tick: u64,
    /// How often each server was cleared, by [`server_prefix`].
    cleared: HashMap<String, u64>,
}

/// What the store has for a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Have {
    Ready,
    Fetching,
    Unavailable,
    Nothing,
}

/// What [`FileStore::finish`] did with a fetch's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stored {
    /// Kept as it came: a still, or an animation inside the frame budget.
    Kept,
    /// Over the frame budget: frame 0 alone was kept, as a PNG.
    FirstFrame,
    /// Not kept, and why: the fetch failed, or the image is too big or not one we decode.
    Unavailable(String),
}

impl Stored {
    /// The budget path, as a log line says it.
    pub fn label(&self) -> String {
        match self {
            Self::Kept => "kept".into(),
            Self::FirstFrame => "first frame only (over the frame budget)".into(),
            Self::Unavailable(reason) => format!("not drawn: {reason}"),
        }
    }
}

impl FileStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, StoreInner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn have(&self, path: &str) -> Have {
        self.have_at(path, Instant::now())
    }

    fn have_at(&self, path: &str, now: Instant) -> Have {
        match self.lock().slots.get(path) {
            Some(Slot::Ready { .. }) => Have::Ready,
            Some(Slot::Fetching { failures: 0, .. }) => Have::Fetching,
            Some(Slot::Failed { retry_at, .. }) if now >= *retry_at => Have::Nothing,
            // A retry reads as the failure it follows, so what is drawn doesn't change until
            // it has an answer.
            Some(Slot::Unavailable | Slot::Failed { .. } | Slot::Fetching { .. }) => {
                Have::Unavailable
            }
            None => Have::Nothing,
        }
    }

    /// What to draw for a path that was just asked for: a placeholder the first time, else what
    /// stood after the last failure.
    fn waiting(&self, path: &str) -> MediaRef {
        match self.lock().slots.get(path) {
            Some(Slot::Failed { .. }) => MediaRef::Missing,
            Some(Slot::Fetching { failures, .. }) if *failures > 0 => MediaRef::Missing,
            _ => MediaRef::Pending,
        }
    }

    /// Marks a path as being fetched. False if it's already here or on its way, or if it failed
    /// before and [`RETRIES_AT_ONCE`] such are on their way (a landed one redraws, which asks
    /// again).
    pub fn begin(&self, path: &str) -> bool {
        self.begin_at(path, Instant::now())
    }

    fn begin_at(&self, path: &str, now: Instant) -> bool {
        let mut inner = self.lock();
        let (failures, strikes) = match inner.slots.get(path) {
            None => (0, 0),
            Some(Slot::Failed {
                failures,
                strikes,
                retry_at,
            }) if now >= *retry_at => (*failures, *strikes),
            Some(_) => return false,
        };
        let retrying = inner
            .slots
            .values()
            .filter(|slot| matches!(slot, Slot::Fetching { failures, .. } if *failures > 0))
            .count();
        if failures > 0 && retrying >= RETRIES_AT_ONCE {
            return false;
        }
        inner
            .slots
            .insert(path.to_owned(), Slot::Fetching { failures, strikes });
        true
    }

    /// Takes a fetch's answer, refusing an image that's too big to decode and passing every image
    /// (avatars, custom emoji, attachments, pictures from other sites) through the frame budget
    /// ([`budget::within_budget`]): kept, frame 0 alone, or refused. Reads headers only, unless
    /// frame 0 must be re-encoded: call it off the async workers. Says what it did, for the
    /// caller's one log line; it logs nothing itself.
    pub fn finish(&self, path: &str, fetched: Result<Vec<u8>, FetchFailure>) -> Stored {
        self.finish_at(path, fetched, Instant::now())
    }

    fn finish_at(
        &self,
        path: &str,
        fetched: Result<Vec<u8>, FetchFailure>,
        now: Instant,
    ) -> Stored {
        let accepted = Self::accept(fetched);
        Self::put(&mut self.lock(), path, accepted, now)
    }

    /// How often `server` was cleared: a fetch takes it along, for [`Self::finish_since`].
    pub fn generation(&self, server: &ServerId) -> u64 {
        let of = server_prefix(server);
        self.lock().cleared.get(&of).copied().unwrap_or(0)
    }

    /// [`Self::finish`] for a fetch begun at `generation`. `None`: the server was cleared since,
    /// and the answer is dropped, leaving a later fetch of the same path as it is.
    pub fn finish_since(
        &self,
        server: &ServerId,
        generation: u64,
        path: &str,
        fetched: Result<Vec<u8>, FetchFailure>,
    ) -> Option<Stored> {
        let accepted = Self::accept(fetched);
        let of = server_prefix(server);
        let mut inner = self.lock();
        (inner.cleared.get(&of).copied().unwrap_or(0) == generation)
            .then(|| Self::put(&mut inner, path, accepted, Instant::now()))
    }

    fn accept(
        fetched: Result<Vec<u8>, FetchFailure>,
    ) -> Result<(Vec<u8>, budget::Plan), FetchFailure> {
        // Bytes that arrived and can't be drawn are a refusal: they'd be the same next time.
        fetched
            .and_then(|bytes| {
                decodable(&bytes)
                    .map_err(|refusal| format!("{refusal:?}"))
                    .and_then(|()| budget::within_budget(bytes))
                    .map_err(FetchFailure::refused)
            })
            .map(|(mut bytes, plan)| {
                // A download's buffer grew by doubling: up to as much again, held as long as the
                // file and not counted by the budget.
                bytes.shrink_to_fit();
                (bytes, plan)
            })
    }

    fn put(
        inner: &mut StoreInner,
        path: &str,
        accepted: Result<(Vec<u8>, budget::Plan), FetchFailure>,
        now: Instant,
    ) -> Stored {
        match accepted {
            Ok((bytes, plan)) => {
                inner.tick += 1;
                inner.bytes += bytes.len();
                let used = inner.tick;
                let previous = inner.slots.insert(
                    path.to_owned(),
                    Slot::Ready {
                        bytes: Arc::new(bytes),
                        used,
                    },
                );
                if let Some(Slot::Ready { bytes, .. }) = previous {
                    inner.bytes -= bytes.len();
                }
                Self::evict(inner, path);
                match plan {
                    budget::Plan::FirstFrame => Stored::FirstFrame,
                    _ => Stored::Kept,
                }
            }
            Err(failure) => {
                let (failures, strikes) = match inner.slots.get(path) {
                    Some(Slot::Fetching { failures, strikes }) => (*failures, *strikes),
                    _ => (0, 0),
                };
                let strikes = strikes + u32::from(failure.limited);
                let slot = if failure.refused || (failure.limited && strikes >= ATTEMPTS_LIMITED) {
                    Slot::Unavailable
                } else {
                    let asked = failure.retry_after.unwrap_or_default();
                    let wait = RETRY_FIRST
                        .saturating_mul(1 << failures.min(16))
                        .min(RETRY_LONGEST)
                        .max(asked.min(RETRY_AFTER_LONGEST));
                    Slot::Failed {
                        failures: failures.saturating_add(1),
                        strikes,
                        retry_at: now + wait,
                    }
                };
                inner.slots.insert(path.to_owned(), slot);
                Stored::Unavailable(failure.reason)
            }
        }
    }

    /// Drops the least recently used until the budget holds, never `keep`.
    fn evict(inner: &mut StoreInner, keep: &str) {
        while inner.bytes > STORE_BUDGET_BYTES {
            let victim = inner
                .slots
                .iter()
                .filter(|(path, _)| path.as_str() != keep)
                .filter_map(|(path, slot)| match slot {
                    Slot::Ready { used, .. } => Some((*used, path.clone())),
                    _ => None,
                })
                .min();
            let Some((_, victim)) = victim else {
                return;
            };
            if let Some(Slot::Ready { bytes, .. }) = inner.slots.remove(&victim) {
                inner.bytes -= bytes.len();
            }
        }
    }

    pub fn get(&self, path: &str) -> Option<Arc<Vec<u8>>> {
        let mut inner = self.lock();
        inner.tick += 1;
        let tick = inner.tick;
        match inner.slots.get_mut(path) {
            Some(Slot::Ready { bytes, used }) => {
                *used = tick;
                Some(bytes.clone())
            }
            _ => None,
        }
    }

    pub fn bytes(&self) -> usize {
        self.lock().bytes
    }

    /// Fetches still on their way: the rig waits for none before a screenshot.
    pub fn fetching(&self) -> usize {
        self.lock()
            .slots
            .values()
            .filter(|slot| matches!(slot, Slot::Fetching { .. }))
            .count()
    }

    /// How long until a failed path may be asked for again.
    fn retry_in(&self, path: &str) -> Option<Duration> {
        match self.lock().slots.get(path) {
            Some(Slot::Failed { retry_at, .. }) => {
                Some(retry_at.saturating_duration_since(Instant::now()))
            }
            _ => None,
        }
    }

    /// The connection is back: what failed for want of it may be asked for now.
    /// The attempts already made at a limited one still count.
    pub fn retry_failed(&self) {
        let now = Instant::now();
        for slot in self.lock().slots.values_mut() {
            if let Slot::Failed {
                failures, retry_at, ..
            } = slot
            {
                // The waits start over; more than none, so it still reads as failed.
                *failures = (*failures).min(1);
                *retry_at = now;
            }
        }
    }

    /// Redraws once a fetch has landed, and again when a failed one may be tried: only what is
    /// still on screen then asks for it.
    async fn landed(&self, path: &str, arrived: &async_channel::Sender<()>) {
        let _ = arrived.try_send(());
        if let Some(wait) = self.retry_in(path) {
            tokio::time::sleep(wait).await;
            let _ = arrived.try_send(());
        }
    }

    /// Forgets one path, whatever state it's in: a fetch whose answer is no longer wanted.
    pub fn forget(&self, path: &str) {
        let mut inner = self.lock();
        if let Some(Slot::Ready { bytes, .. }) = inner.slots.remove(path) {
            inner.bytes -= bytes.len();
        }
    }

    /// Drops every third-party picture kept or refused, leaving fetches on their way to drop
    /// themselves when they land (see [`third_party`]).
    pub fn purge_third_party(&self, server: &ServerId) {
        let of = server_prefix(server);
        let mut inner = self.lock();
        let gone: Vec<String> = inner
            .slots
            .iter()
            .filter(|(path, slot)| {
                path.starts_with(&of)
                    && is_third_party_path(path)
                    && !matches!(slot, Slot::Fetching { .. })
            })
            .map(|(path, _)| path.clone())
            .collect();
        for path in gone {
            if let Some(Slot::Ready { bytes, .. }) = inner.slots.remove(&path) {
                inner.bytes -= bytes.len();
            }
        }
    }

    /// Everything of one server goes: a sign-out must not leave the last session's files in
    /// memory.
    pub fn clear(&self, server: &ServerId) {
        let of = server_prefix(server);
        let mut inner = self.lock();
        *inner.cleared.entry(of.clone()).or_default() += 1;
        inner.slots.retain(|path, _| !path.starts_with(&of));
        let kept = inner
            .slots
            .values()
            .map(|slot| match slot {
                Slot::Ready { bytes, .. } => bytes.len(),
                _ => 0,
            })
            .sum();
        inner.bytes = kept;
    }
}

/// The one store, which the asset source GPUI was built with reads.
pub fn store() -> Arc<FileStore> {
    static STORE: OnceLock<Arc<FileStore>> = OnceLock::new();
    STORE.get_or_init(Arc::default).clone()
}

/// `UiAssets`, plus the store's files under [`ASSET_PREFIX`].
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if path.starts_with(ASSET_PREFIX) {
            // GPUI calls this from its background executor: a debug log shows which thread.
            log::trace!(
                "serving {path} on {:?}",
                std::thread::current().name().unwrap_or("unnamed")
            );
            return Ok(store().get(path).map(|bytes| Cow::Owned((*bytes).clone())));
        }
        UiAssets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        UiAssets.list(path)
    }
}

/// What every path of one server's files starts with.
fn server_prefix(server: &ServerId) -> String {
    format!("{ASSET_PREFIX}{server}/")
}

pub fn file_path(server: &ServerId, file_id: &str, thumbnail: bool) -> String {
    format!(
        "{}{}/{file_id}",
        server_prefix(server),
        if thumbnail { "thumbnail" } else { "file" }
    )
}

/// Where `server`'s files are written for the OS to open ([`open_externally_name`]).
pub fn open_directory(data_dir: &std::path::Path, server: &ServerId) -> std::path::PathBuf {
    data_dir.join("open").join(server.as_str())
}

fn third_party_path(server: &ServerId, kind: ThirdPartyKind, url: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut hasher);
    format!(
        "{}{}/{:016x}",
        server_prefix(server),
        kind.folder(),
        hasher.finish()
    )
}

fn is_third_party_path(path: &str) -> bool {
    [ThirdPartyKind::LinkImage, ThirdPartyKind::Gif]
        .iter()
        .any(|kind| {
            path.strip_prefix(ASSET_PREFIX)
                .and_then(|rest| rest.split_once('/'))
                .and_then(|(_, rest)| rest.strip_prefix(kind.folder()))
                .is_some_and(|rest| rest.starts_with('/'))
        })
}

/// THE entry point for pictures from other sites. While the setting is off it answers `Missing`
/// before looking anywhere: no request, and nothing kept from before is served. While it is on,
/// only http(s) URLs are fetched, once, under the kind's byte cap; animated ones pass the frame
/// budget; an answer that lands after the setting went off is dropped, not kept.
pub fn third_party(
    previews: &Arc<PreviewFetcher>,
    store: &Arc<FileStore>,
    exec: &Exec,
    arrived: &async_channel::Sender<()>,
    server: &ServerId,
    kind: ThirdPartyKind,
    url: &str,
) -> MediaRef {
    if !previews.allowed() || !fetchable(url) {
        return MediaRef::Missing;
    }
    let path = third_party_path(server, kind, url);
    match store.have(&path) {
        Have::Ready => return resource(path),
        Have::Unavailable => return MediaRef::Missing,
        Have::Fetching => return MediaRef::Pending,
        Have::Nothing => {}
    }
    let started = store.begin(&path);
    // Read before the fetch runs, which may settle the slot at once.
    let look = store.waiting(&path);
    if started {
        let (previews, store, arrived) = (previews.clone(), store.clone(), arrived.clone());
        let handle = exec.handle().clone();
        let url = url.to_owned();
        let (server, generation) = (server.clone(), store.generation(server));
        exec.fire(async move {
            let report = previews.fetch_report(&url, kind.max_bytes()).await;
            let (kept, fetched_path) = (store.clone(), path.clone());
            let _ = handle
                .spawn_blocking(move || {
                    let mut report = report;
                    let result = third_party_answer(&mut report);
                    let outcome = if store.generation(&server) != generation {
                        "dropped: signed out meanwhile".into()
                    } else if previews.allowed() {
                        // The budget reads the header, and may decode one frame: off the workers.
                        // A failed fetch comes back as "not drawn: <why>".
                        store
                            .finish_since(&server, generation, &path, result)
                            .map_or_else(|| "dropped: signed out meanwhile".into(), |s| s.label())
                    } else {
                        store.forget(&path);
                        "dropped: images from other sites were turned off meanwhile".into()
                    };
                    log::info!("{}", report.log_line(kind, &outcome));
                })
                .await;
            kept.landed(&fetched_path, &arrived).await;
        });
    }
    look
}

/// A third-party fetch's answer, as the store takes it.
fn third_party_answer(
    report: &mut semaphore_net::third_party::FetchReport,
) -> Result<Vec<u8>, FetchFailure> {
    // Every attempt tells the other site who is reading and when: only a few are made.
    std::mem::replace(&mut report.result, Ok(Vec::new())).map_err(|reason| FetchFailure {
        reason,
        refused: report.refused,
        limited: true,
        retry_after: report.retry_after,
    })
}

/// The switch changed: the fetcher follows it, and turning it off drops every picture from another
/// site kept so far.
pub fn set_third_party(previews: &PreviewFetcher, store: &FileStore, server: &ServerId, on: bool) {
    previews.set_allowed(on);
    if !on {
        store.purge_third_party(server);
    }
}

fn resource(path: String) -> MediaRef {
    MediaRef::Resource(Resource::Embedded(path.into()))
}

/// The list's `MediaSource` over the store: what's here is a resource GPUI decodes off the UI
/// thread; what isn't is fetched once, and `Pending` until then.
pub struct AppMedia {
    /// Whose files these are: `core`'s server.
    pub server: ServerId,
    pub core: Arc<Core>,
    pub exec: Exec,
    pub store: Arc<FileStore>,
    pub previews: Arc<PreviewFetcher>,
    /// Redraw once a fetch lands.
    pub arrived: async_channel::Sender<()>,
    /// The community whose custom emoji the list shows.
    pub community: RefCell<Option<String>>,
    /// The composer's previews of pictures just sent, for their rows while they upload.
    pub upload_previews: RefCell<UploadPreviews>,
}

/// How many sent pictures keep their preview.
const UPLOAD_PREVIEWS_KEPT: usize = 32;

/// Small previews of sent pictures, newest last, by name and size.
#[derive(Default)]
pub struct UploadPreviews(Vec<(String, u64, Arc<RenderImage>)>);

impl UploadPreviews {
    /// Keeps one, and gives back the one it pushed out, for its texture to be dropped.
    pub fn keep(
        &mut self,
        name: String,
        size_bytes: u64,
        image: Arc<RenderImage>,
    ) -> Option<Arc<RenderImage>> {
        self.0.push((name, size_bytes, image));
        (self.0.len() > UPLOAD_PREVIEWS_KEPT).then(|| self.0.remove(0).2)
    }

    /// The newest of that name and size.
    pub fn get(&self, name: &str, size_bytes: u64) -> Option<Arc<RenderImage>> {
        self.0
            .iter()
            .rev()
            .find(|(kept, size, _)| *size == size_bytes && kept == name)
            .map(|(_, _, image)| image.clone())
    }
}

impl AppMedia {
    fn fetch_file(&self, path: String, file_id: String, thumbnail: bool) -> MediaRef {
        match self.store.have(&path) {
            Have::Ready => return resource(path),
            Have::Unavailable => return MediaRef::Missing,
            Have::Fetching => return MediaRef::Pending,
            Have::Nothing => {}
        }
        let started = self.store.begin(&path);
        let look = self.store.waiting(&path);
        if started {
            let (core, store, arrived) =
                (self.core.clone(), self.store.clone(), self.arrived.clone());
            let handle = self.exec.handle().clone();
            let (server, generation) = (self.server.clone(), store.generation(&self.server));
            self.exec.fire(async move {
                let fetched = core
                    .file_or_failure(file_id, thumbnail)
                    .await
                    .map_err(|failure| FetchFailure {
                        reason: failure.error.to_string(),
                        refused: failure.refused,
                        limited: failure.missing,
                        retry_after: failure.retry_after_ms.map(Duration::from_millis),
                    });
                let (kept, fetched_path) = (store.clone(), path.clone());
                // The header check reads a little of the image: off the async workers.
                let _ = handle
                    .spawn_blocking(move || {
                        if let Some(stored) =
                            store.finish_since(&server, generation, &path, fetched)
                            && stored != Stored::Kept
                        {
                            log::info!("{path}: {}", stored.label());
                        }
                    })
                    .await;
                kept.landed(&fetched_path, &arrived).await;
            });
        }
        look
    }

    /// An image attachment at full size, for the viewer.
    pub fn full_image(&self, attachment: &AttachmentView) -> MediaRef {
        if too_large_to_draw(attachment) {
            return MediaRef::Missing;
        }
        self.fetch_file(
            file_path(&self.server, &attachment.file_id, false),
            attachment.file_id.clone(),
            false,
        )
    }

    /// The "Load images from other sites" switch: see [`set_third_party`].
    pub fn set_third_party(&self, on: bool) {
        set_third_party(&self.previews, &self.store, &self.server, on);
    }

    fn third_party(&self, kind: ThirdPartyKind, url: &str) -> MediaRef {
        third_party(
            &self.previews,
            &self.store,
            &self.exec,
            &self.arrived,
            &self.server,
            kind,
            url,
        )
    }

    /// For avatars drawn outside the list: a resource once the bytes are here, fetching them if not.
    pub fn avatar_resource(&self, file_id: &str) -> Option<Resource> {
        match self.avatar(file_id) {
            MediaRef::Resource(resource) => Some(resource),
            _ => None,
        }
    }
}

impl MediaSource for AppMedia {
    fn attachment(&self, attachment: &AttachmentView) -> MediaRef {
        if attachment.kind != AttachmentKind::Image {
            return MediaRef::Missing;
        }
        let thumbnail = attachment.has_thumbnail;
        if !thumbnail && too_large_to_draw(attachment) {
            return MediaRef::Missing;
        }
        self.fetch_file(
            file_path(&self.server, &attachment.file_id, thumbnail),
            attachment.file_id.clone(),
            thumbnail,
        )
    }

    fn emoji(&self, emoji_id: &str) -> MediaRef {
        let Some(community) = self.community.borrow().clone() else {
            return MediaRef::Missing;
        };
        let file_id = self
            .core
            .custom_emoji_by_id(community.clone(), emoji_id.to_owned())
            .map(|emoji| emoji.file_id);
        match file_id {
            Some(file_id) => {
                self.fetch_file(file_path(&self.server, &file_id, false), file_id, false)
            }
            // Unknown only once the list is here: until then a row keeps the emoji's room rather
            // than flickering through its `:name:`.
            None if !self.core.custom_emojis_loaded(community) => MediaRef::Pending,
            None => MediaRef::Missing,
        }
    }

    fn video_still(&self, attachment: &AttachmentView) -> MediaRef {
        if !attachment.has_thumbnail {
            return MediaRef::Missing;
        }
        self.fetch_file(
            file_path(&self.server, &attachment.file_id, true),
            attachment.file_id.clone(),
            true,
        )
    }

    fn upload_preview(&self, name: &str, size_bytes: u64) -> Option<Arc<RenderImage>> {
        self.upload_previews.borrow().get(name, size_bytes)
    }

    fn emoji_name(&self, emoji_id: &str) -> Option<String> {
        let community = self.community.borrow().clone()?;
        self.core
            .custom_emoji_by_id(community, emoji_id.to_owned())
            .map(|emoji| emoji.name)
    }

    fn avatar(&self, file_id: &str) -> MediaRef {
        self.fetch_file(
            file_path(&self.server, file_id, false),
            file_id.to_owned(),
            false,
        )
    }

    fn link_image(&self, url: &str) -> MediaRef {
        self.third_party(ThirdPartyKind::LinkImage, url)
    }

    fn gif(&self, url: &str) -> MediaRef {
        self.third_party(ThirdPartyKind::Gif, url)
    }
}

/// Whether the file itself is over what is decoded ([`MAX_IMAGE_BYTES`]), so it isn't fetched
/// to be drawn.
fn too_large_to_draw(attachment: &AttachmentView) -> bool {
    attachment.size_bytes > MAX_IMAGE_BYTES as u64
}

/// Creates `directory` (and its parents) for this user only: mode 0700 on Unix. Used for files
/// the app writes on the user's behalf outside a save dialog.
pub fn create_private_dir(directory: &std::path::Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(directory)
}

/// What `Players::set_posters` takes: a video with a server thumbnail gets it as its poster,
/// fetched into the store on its first draw and drawn once it's there.
pub fn poster_resolver(media: &std::rc::Rc<AppMedia>) -> semaphore_ui::player::PosterResolver {
    let media = media.clone();
    std::rc::Rc::new(move |attachment: &AttachmentView| {
        if !attachment.has_thumbnail {
            return None;
        }
        let (media, file_id) = (media.clone(), attachment.file_id.clone());
        Some(gpui_kit::ImageSource::from(
            move |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| match media.fetch_file(
                file_path(&media.server, &file_id, true),
                file_id.clone(),
                true,
            ) {
                MediaRef::Resource(resource) => {
                    window.use_asset::<gpui_kit::ImgResourceLoader>(&resource, cx)
                }
                // Drawn again when the fetch lands (`AppMedia::arrived`).
                MediaRef::Pending => None,
                _ => Some(Err(gpui_kit::ImageCacheError::Asset(
                    "the thumbnail isn't available".into(),
                ))),
            },
        ))
    })
}

/// Asks where to save a download called `name`: the save dialog the config chose
/// (`crate::ask_save_path`; the system's, or the rig's queue). `Ok(None)` when cancelled.
pub fn ask_save_path(
    name: &str,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Task<Result<Option<std::path::PathBuf>, String>> {
    crate::ask_save_path(name, cx)
}

/// The extension a replay is saved under, from the share's codec: MP4 for an H.264 share, WebM
/// for a VP8 one. Picked before the save dialog, so the name the user confirms is the one written.
pub fn replay_extension(codec: ShareVideoCodec) -> &'static str {
    match codec {
        ShareVideoCodec::H264 => "mp4",
        ShareVideoCodec::Vp8 => "webm",
    }
}

/// Whether a replay's `content_type` agrees with `path`'s extension. A type we don't know, and a
/// name we can't read, agree: only MP4-against-WebM is a disagreement, and the user's confirmed
/// name is kept either way.
pub fn replay_content_type_matches(path: &std::path::Path, content_type: &str) -> bool {
    let mime = content_type.split(';').next().unwrap_or_default().trim();
    let extension = path.extension().and_then(|value| value.to_str());
    let named =
        |expected: &str| extension.is_some_and(|value| value.eq_ignore_ascii_case(expected));
    if mime.eq_ignore_ascii_case("video/mp4") {
        named("mp4")
    } else if mime.eq_ignore_ascii_case("video/webm") {
        named("webm")
    } else {
        true
    }
}

/// Why a download couldn't be written: the toast's reason (`semaphore_ui::downloads`).
pub use semaphore_ui::downloads::SaveReason as WriteError;

/// The reason an I/O error reads as. Only its kind is used: the text has paths in it.
fn write_error(error: &std::io::Error) -> WriteError {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => WriteError::Permission,
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => WriteError::Full,
        _ => WriteError::Other,
    }
}

/// Called as a streamed save writes bytes, from the runtime thread: bytes written so far, the
/// whole length when the server has said, and why it is waiting, when it is.
pub type SaveProgress = Arc<dyn Fn(u64, Option<u64>, Option<DownloadPause>) + Send + Sync>;

/// Why a streamed write stopped.
fn file_write_error(error: &std::io::Error) -> semaphore_core::backend::FileWriteError {
    use semaphore_core::backend::FileWriteError;
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => FileWriteError::Permission,
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => FileWriteError::Full,
        _ => FileWriteError::Other,
    }
}

/// Whether a save may still be cancelled: not once it has started putting the file in place.
#[derive(Debug, Default)]
pub struct CommitGate(AtomicU8);

const OPEN: u8 = 0;
const COMMITTING: u8 = 1;
const CANCELLED: u8 = 2;

impl CommitGate {
    /// Cancels the save, unless its file is already going into place.
    pub fn cancel(&self) -> bool {
        self.turn(CANCELLED)
    }

    pub(crate) fn start_commit(&self) -> bool {
        self.turn(COMMITTING)
    }

    fn turn(&self, to: u8) -> bool {
        match self
            .0
            .compare_exchange(OPEN, to, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => true,
            Err(now) => now == to,
        }
    }
}

/// How a save is made.
#[derive(Clone)]
pub struct SaveOptions {
    pub progress: Option<SaveProgress>,
    /// Where temporary files in progress are written down, for [`clean_partial_downloads`].
    pub data_dir: Option<PathBuf>,
    /// Refuse to keep a file that can't carry the downloaded mark: it is going to be opened.
    pub require_mark: bool,
    pub mark: fn(&Path) -> std::io::Result<()>,
    pub gate: Arc<CommitGate>,
}

impl Default for SaveOptions {
    fn default() -> Self {
        Self {
            progress: None,
            data_dir: None,
            require_mark: false,
            mark: semaphore_platform_desktop::download_mark::mark_downloaded,
            gate: Arc::default(),
        }
    }
}

/// A download being written to a temporary file beside its final name. Dropping it before
/// [`Self::commit`] removes the temporary file, so a failure, cancel or sign-out leaves nothing
/// behind.
pub struct PendingDownload {
    inner: tokio::sync::Mutex<PendingInner>,
    options: SaveOptions,
    destination: Destination,
    cleanup: Arc<Cleanup>,
}

/// The name the finished file takes.
#[derive(Clone)]
enum Destination {
    /// The path the user confirmed.
    At(PathBuf),
    /// A free name for this one in the folder, taken when the file is complete.
    New { dir: PathBuf, name: String },
}

struct PendingInner {
    file: Option<tokio::fs::File>,
    written: u64,
    length: Option<u64>,
}

struct Cleanup {
    temp: PathBuf,
    /// The note of `temp` in the app's data folder.
    record: Option<PathBuf>,
    armed: AtomicBool,
}

impl Cleanup {
    /// Makes the temporary file in `dir`, noted down first. The guard exists as soon as the file
    /// does, so a caller dropped meanwhile leaves nothing.
    fn create(dir: &Path, data_dir: Option<&Path>) -> std::io::Result<(Self, std::fs::File)> {
        for _ in 0..8 {
            let id = uuid::Uuid::new_v4();
            let temp = dir.join(partial_name(&id));
            let record = data_dir.and_then(|data| record_partial(data, &id, &temp));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
            {
                Ok(file) => {
                    let armed = AtomicBool::new(true);
                    return Ok((
                        Self {
                            temp,
                            record,
                            armed,
                        },
                        file,
                    ));
                }
                Err(error) => {
                    if let Some(record) = record {
                        let _ = std::fs::remove_file(record);
                    }
                    if error.kind() != std::io::ErrorKind::AlreadyExists {
                        return Err(error);
                    }
                }
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }

    /// Gives the temporary file its name.
    fn place(&self, destination: &Destination) -> std::io::Result<PathBuf> {
        let (path, reserved) = match destination {
            Destination::At(path) => (path.clone(), false),
            Destination::New { dir, name } => (reserve_name(dir, name)?, true),
        };
        if let Err(error) = std::fs::rename(&self.temp, &path) {
            if reserved {
                let _ = std::fs::remove_file(&path);
            }
            return Err(error);
        }
        self.armed.store(false, Ordering::SeqCst);
        if let Some(record) = &self.record {
            let _ = std::fs::remove_file(record);
        }
        Ok(path)
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if !self.armed.load(Ordering::SeqCst) {
            return;
        }
        let gone = match std::fs::remove_file(&self.temp) {
            Ok(()) => true,
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        };
        // A file that couldn't be removed stays noted, for the next start.
        if gone && let Some(record) = &self.record {
            let _ = std::fs::remove_file(record);
        }
    }
}

/// The folder in the app's data folder that notes the temporary files in progress.
const PARTIALS: &str = "partial-downloads";

fn partial_name(id: &uuid::Uuid) -> String {
    format!(".semaphore-{id}.part")
}

fn record_partial(data_dir: &Path, id: &uuid::Uuid, temp: &Path) -> Option<PathBuf> {
    if data_dir.as_os_str().is_empty() {
        return None;
    }
    let text = temp.to_str()?;
    let folder = data_dir.join(PARTIALS);
    let record = folder.join(id.to_string());
    match create_private_dir(&folder).and_then(|()| std::fs::write(&record, text)) {
        Ok(()) => Some(record),
        Err(error) => {
            log::warn!("noting a download in progress: {:?}", error.kind());
            None
        }
    }
}

/// Removes the temporary files a crash or a kill left behind: only paths written down here, and
/// only under the name this app gives them. Call it before any download starts.
pub fn clean_partial_downloads(data_dir: &Path) {
    if data_dir.as_os_str().is_empty() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(data_dir.join(PARTIALS)) else {
        return;
    };
    for entry in entries.flatten() {
        let record = entry.path();
        let id = entry
            .file_name()
            .to_str()
            .and_then(|name| uuid::Uuid::parse_str(name).ok());
        let Some(id) = id else {
            continue;
        };
        let partial = std::fs::read_to_string(&record).ok().map(PathBuf::from);
        if let Some(partial) = partial
            && partial.file_name() == Some(std::ffi::OsStr::new(&partial_name(&id)))
            && let Err(error) = std::fs::remove_file(&partial)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            // Perhaps a drive that isn't there now: kept for a later start.
            log::warn!("removing an unfinished download: {:?}", error.kind());
            continue;
        }
        let _ = std::fs::remove_file(&record);
    }
}

impl PendingDownload {
    /// Starts a save at `path`, replacing what is there once the whole file is written. `path`'s
    /// folder must exist.
    pub async fn begin_at(path: PathBuf, options: SaveOptions) -> Result<Self, WriteError> {
        let dir = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_owned();
        Self::begin_in(dir, Destination::At(path), options).await
    }

    /// Starts a "Save to Downloads" save under a free name for `name` in `dir`: never replaces a
    /// file.
    pub async fn begin_new(
        dir: PathBuf,
        name: String,
        options: SaveOptions,
    ) -> Result<Self, WriteError> {
        Self::begin_in(dir.clone(), Destination::New { dir, name }, options).await
    }

    async fn begin_in(
        dir: PathBuf,
        destination: Destination,
        options: SaveOptions,
    ) -> Result<Self, WriteError> {
        let data_dir = options.data_dir.clone();
        let (cleanup, file) =
            tokio::task::spawn_blocking(move || Cleanup::create(&dir, data_dir.as_deref()))
                .await
                .unwrap_or_else(|_| Err(std::io::ErrorKind::Other.into()))
                .map_err(|error| {
                    log::warn!("saving a download: {:?}", error.kind());
                    write_error(&error)
                })?;
        Ok(Self {
            inner: tokio::sync::Mutex::new(PendingInner {
                file: Some(tokio::fs::File::from_std(file)),
                written: 0,
                length: None,
            }),
            options,
            destination,
            cleanup: Arc::new(cleanup),
        })
    }

    fn report(&self, written: u64, length: Option<u64>) {
        if let Some(progress) = &self.options.progress {
            progress(written, length, None);
        }
    }

    /// Makes `source`, a finished file, what this save holds, by moving it: `false` when it
    /// can't be moved there (another disk), and it is to be written as usual.
    pub async fn take_over(&self, source: &Path) -> Result<bool, WriteError> {
        let mut inner = self.inner.lock().await;
        // Closed for the move: Windows replaces no open file.
        if inner.file.take().is_none() {
            return Err(WriteError::Other);
        }
        // The guard goes along, so a save dropped meanwhile removes the file after the move.
        let (source, cleanup) = (source.to_owned(), self.cleanup.clone());
        let (moved, file) = tokio::task::spawn_blocking(move || {
            let moved = std::fs::rename(&source, &cleanup.temp).is_ok();
            let file = std::fs::OpenOptions::new().write(true).open(&cleanup.temp);
            (moved, file)
        })
        .await
        .map_err(|_| WriteError::Other)?;
        let file = file.map_err(|error| write_error(&error))?;
        inner.file = Some(tokio::fs::File::from_std(file));
        Ok(moved)
    }

    /// Finishes the file: flushes and fsyncs it, marks it as downloaded, and renames it into place.
    pub async fn commit(&self) -> Result<PathBuf, WriteError> {
        use tokio::io::AsyncWriteExt as _;
        let mut inner = self.inner.lock().await;
        let Some(mut file) = inner.file.take() else {
            return Err(WriteError::Other);
        };
        drop(inner);
        if let Err(error) = file.flush().await {
            log::warn!("saving a download: {:?}", error.kind());
            return Err(write_error(&error));
        }
        if let Err(error) = file.sync_all().await {
            log::warn!("saving a download: {:?}", error.kind());
            return Err(write_error(&error));
        }
        drop(file);
        let (mark, temp) = (self.options.mark, self.cleanup.temp.clone());
        let marked = tokio::task::spawn_blocking(move || mark(&temp))
            .await
            .unwrap_or_else(|_| Err(std::io::ErrorKind::Other.into()));
        if let Err(error) = marked {
            if self.options.require_mark {
                log::warn!("not keeping a download without its downloaded mark: {error}");
                return Err(write_error(&error));
            }
            log::warn!("a download is saved without its downloaded mark: {error}");
        }
        if !self.options.gate.start_commit() {
            return Err(WriteError::Other);
        }
        let (cleanup, destination) = (self.cleanup.clone(), self.destination.clone());
        tokio::task::spawn_blocking(move || cleanup.place(&destination))
            .await
            .unwrap_or_else(|_| Err(std::io::ErrorKind::Other.into()))
            .map_err(|error| {
                log::warn!("saving a download: {:?}", error.kind());
                write_error(&error)
            })
    }
}

#[async_trait::async_trait]
impl semaphore_core::backend::FileWriter for PendingDownload {
    async fn set_length(
        &self,
        length: Option<u64>,
    ) -> Result<(), semaphore_core::backend::FileWriteError> {
        let (written, length) = {
            let mut inner = self.inner.lock().await;
            inner.length = length;
            (inner.written, inner.length)
        };
        self.report(written, length);
        Ok(())
    }

    async fn write(&self, bytes: &[u8]) -> Result<(), semaphore_core::backend::FileWriteError> {
        use tokio::io::AsyncWriteExt as _;
        let (written, length) = {
            let mut inner = self.inner.lock().await;
            let file = inner
                .file
                .as_mut()
                .ok_or(semaphore_core::backend::FileWriteError::Other)?;
            file.write_all(bytes)
                .await
                .map_err(|error| file_write_error(&error))?;
            inner.written += bytes.len() as u64;
            (inner.written, inner.length)
        };
        self.report(written, length);
        Ok(())
    }

    fn paused(&self, why: DownloadPause) {
        // Nothing is writing while the download waits.
        let Ok((written, length)) = self
            .inner
            .try_lock()
            .map(|inner| (inner.written, inner.length))
        else {
            return;
        };
        if let Some(progress) = &self.options.progress {
            progress(written, length, Some(why));
        }
    }

    async fn restart(&self) -> Result<(), semaphore_core::backend::FileWriteError> {
        use tokio::io::{AsyncSeekExt as _, AsyncWriteExt as _};
        let (written, length) = {
            let mut inner = self.inner.lock().await;
            let file = inner
                .file
                .as_mut()
                .ok_or(semaphore_core::backend::FileWriteError::Other)?;
            file.flush()
                .await
                .map_err(|error| file_write_error(&error))?;
            file.set_len(0)
                .await
                .map_err(|error| file_write_error(&error))?;
            file.seek(std::io::SeekFrom::Start(0))
                .await
                .map_err(|error| file_write_error(&error))?;
            inner.written = 0;
            (inner.written, inner.length)
        };
        self.report(written, length);
        Ok(())
    }
}

/// The folder a save starts in, and "Save to Downloads" writes to: the user's Downloads, or their
/// home folder when there is no Downloads folder. No last-used folder: the system's dialog often
/// remembers it.
pub fn downloads_dir() -> std::path::PathBuf {
    let Some(user) = directories::UserDirs::new() else {
        return std::env::temp_dir();
    };
    match user.download_dir() {
        Some(downloads) if downloads.is_dir() => downloads.to_path_buf(),
        _ => user.home_dir().to_path_buf(),
    }
}

/// Takes the first free name for `name` in `dir`: `name`, then `name (1).ext`, `name (2).ext`...
/// The file is created empty with `create_new`, so a name that exists is never taken and two saves
/// at once never pick the same one. `name` is cleaned first ([`safe_file_name`]).
fn reserve_name(dir: &std::path::Path, name: &str) -> std::io::Result<std::path::PathBuf> {
    let safe = safe_file_name(name);
    let (stem, extension) = match safe.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (safe.as_str(), String::new()),
    };
    for number in 0..1000 {
        let candidate = if number == 0 {
            safe.clone()
        } else {
            format!("{stem} ({number}){extension}")
        };
        let path = dir.join(candidate);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// What "Open externally" may hand to the OS's default app: audio and video, the only kinds the
/// player offers it for. An allowlist, not a denylist: Windows runs, loads or follows far more
/// kinds of file on "open" than any list of them stays complete for (`.cpl`, `.chm`, `.msc`,
/// `.appref-ms`, `.rdp`, `.iso`, `.search-ms` ...). Anything else is saved instead.
pub const MEDIA_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "ogv", "ogg", "oga", "opus",
    "mp3", "m4a", "aac", "wav", "flac",
];

/// The file name "Open externally" writes under the app's `open` folder for an attachment:
/// `<id>-<name>`, both made safe. [`may_open_with_the_os`] judges this name, the one the OS sees.
pub fn open_externally_name(file_id: &str, filename: &str) -> String {
    format!("{}-{}", safe_file_name(file_id), safe_file_name(filename))
}

/// Whether a file called `name` may go to the OS's default app: only audio and video
/// ([`MEDIA_EXTENSIONS`]). Judged on the name as it would be written ([`safe_file_name`]), so
/// trailing dots, stream names and direction marks can't hide the real extension; callers pass
/// the name actually written to disk ([`open_externally_name`]).
pub fn may_open_with_the_os(name: &str) -> bool {
    let safe = safe_file_name(name);
    match safe.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
            let extension = extension.to_ascii_lowercase();
            MEDIA_EXTENSIONS.contains(&extension.as_str())
        }
        _ => false,
    }
}

/// Characters that change how a name reads without being seen: direction overrides and
/// isolates (which can make `fdp.exe` read as `exe.pdf`), marks, zero-width spaces, BOMs. Not
/// the zero-width joiner and non-joiner: emoji and several scripts need them.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2028}' | '\u{2029}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
}

/// Names Windows keeps for devices, whatever their extension: `NUL.txt` is the null device.
fn is_device_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

/// At most `most` graphemes, keeping a short extension: `long-name….pdf` stays a PDF, and no
/// character made of several code points is split.
fn bounded(name: &str, most: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if name.graphemes(true).count() <= most {
        return name.to_owned();
    }
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .filter(|extension| !extension.is_empty() && extension.graphemes(true).count() <= 16);
    match extension {
        Some(extension) => {
            let keep = most - extension.graphemes(true).count() - 1;
            let stem: String = name.graphemes(true).take(keep).collect();
            format!("{stem}.{extension}")
        }
        None => name.graphemes(true).take(most).collect(),
    }
}

/// A server's file name, made safe to suggest in a save dialog or write: the last path component
/// only, no leading dots, no trailing dots or spaces (Windows drops them, so `a.exe.` is
/// `a.exe`), no control or invisible characters, not a Windows device name, at most 100
/// graphemes with its extension kept.
pub fn safe_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = last
        .chars()
        .filter(|c| {
            !c.is_control()
                && !is_invisible(*c)
                && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    let trimmed = cleaned
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .trim();
    let named = if is_device_name(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    };
    let bounded = bounded(&named, 100);
    if bounded.is_empty() {
        "download".into()
    } else {
        bounded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    fn here() -> ServerId {
        semaphore_ui::kit::story_server()
    }

    fn there() -> ServerId {
        ServerId::try_from("00000000000000b0".to_owned()).unwrap()
    }

    /// A PNG's signature and IHDR claiming `width` x `height`: enough for a header read.
    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(&ihdr);
        bytes.extend_from_slice(&crc32(&ihdr).to_be_bytes());
        // An empty IDAT, so a reader that looks for the image data before answering finds it.
        for chunk in [b"IDAT", b"IEND"] {
            bytes.extend_from_slice(&0u32.to_be_bytes());
            bytes.extend_from_slice(chunk);
            bytes.extend_from_slice(&crc32(chunk).to_be_bytes());
        }
        bytes
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn an_image_claiming_too_many_pixels_is_refused_before_decoding() {
        assert_eq!(decodable(&png_header(64, 64)), Ok(()));
        assert_eq!(
            decodable(&png_header(10_000, 10_000)),
            Err(Refusal::TooManyPixels(100_000_000))
        );
        assert_eq!(decodable(b"not an image at all"), Err(Refusal::NotAnImage));
        let huge = vec![0u8; MAX_IMAGE_BYTES + 1];
        assert_eq!(
            decodable(&huge),
            Err(Refusal::TooManyBytes(MAX_IMAGE_BYTES + 1))
        );
    }

    #[test]
    fn a_picture_over_the_decode_limit_is_not_fetched() {
        struct Stopped;
        impl semaphore_core::platform::Clock for Stopped {
            fn now_ms(&self) -> u64 {
                0
            }
        }
        impl semaphore_core::platform::EventSink for Stopped {
            fn on_event(&self, _: semaphore_core::CoreEvent) {}
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let media = AppMedia {
            server: semaphore_ui::kit::story_server(),
            core: Arc::new(Core::new(Arc::new(Stopped), Arc::new(Stopped))),
            exec: Exec::new(runtime.handle().clone(), Arc::default()),
            store: Arc::default(),
            previews: Arc::new(PreviewFetcher::new(false)),
            arrived: async_channel::unbounded().0,
            community: RefCell::new(None),
            upload_previews: Default::default(),
        };
        let picture = |file_id: &str, size_bytes, has_thumbnail| AttachmentView {
            file_id: file_id.into(),
            filename: "a.png".into(),
            mime_type: "image/png".into(),
            size_bytes,
            kind: AttachmentKind::Image,
            has_thumbnail,
            width: None,
            height: None,
        };
        let over = MAX_IMAGE_BYTES as u64 + 1;

        let large = picture("large", over, false);
        assert!(matches!(media.attachment(&large), MediaRef::Missing));
        assert!(matches!(media.full_image(&large), MediaRef::Missing));
        assert!(matches!(
            media.store.have(&file_path(&media.server, "large", false)),
            Have::Nothing
        ));

        let with_thumbnail = picture("thumbed", over, true);
        assert!(matches!(
            media.attachment(&with_thumbnail),
            MediaRef::Pending
        ));
        assert!(matches!(
            media.full_image(&with_thumbnail),
            MediaRef::Missing
        ));

        let fits = picture("fits", over - 1, false);
        assert!(matches!(media.full_image(&fits), MediaRef::Pending));
    }

    fn passing() -> Result<Vec<u8>, FetchFailure> {
        Err(FetchFailure::passing("the network is down", None))
    }

    #[test]
    fn a_failed_fetch_may_be_tried_again_after_a_wait_that_doubles() {
        let store = FileStore::default();
        let mut now = Instant::now();
        let mut waits = Vec::new();
        assert!(store.begin_at("a", now));
        for _ in 0..9 {
            store.finish_at("a", passing(), now);
            assert_eq!(store.have_at("a", now), Have::Unavailable);
            let mut wait = Duration::ZERO;
            while !store.begin_at("a", now + wait) {
                wait += Duration::from_secs(1);
                assert!(wait <= Duration::from_secs(600), "never asked again");
            }
            waits.push(wait.as_secs());
            now += wait;
        }
        assert_eq!(waits, [5, 10, 20, 40, 80, 160, 300, 300, 300]);
    }

    #[test]
    fn a_server_that_asks_for_longer_gets_it() {
        let store = FileStore::default();
        let now = Instant::now();
        assert!(store.begin_at("a", now));
        let busy = FetchFailure::passing("busy", Some(Duration::from_secs(60)));
        store.finish_at("a", Err(busy), now);
        assert!(!store.begin_at("a", now + Duration::from_secs(59)));
        assert_eq!(
            store.have_at("a", now + Duration::from_secs(60)),
            Have::Nothing
        );
        assert!(store.begin_at("a", now + Duration::from_secs(60)));
    }

    #[test]
    fn a_refusal_is_remembered() {
        use budget::tests::gif_shape;
        let store = FileStore::default();
        let later = Instant::now() + Duration::from_secs(86_400);
        let cases = [
            ("junk", Ok(b"<html>not a picture</html>".to_vec())),
            ("huge", Ok(png_header(10_000, 10_000))),
            ("frames", Ok(gif_shape(2000, 2000, 10_000, false))),
            ("gone", Err(FetchFailure::refused("404"))),
        ];
        for (path, fetched) in cases {
            assert!(store.begin(path));
            store.finish(path, fetched);
            store.retry_failed();
            assert!(!store.begin_at(path, later), "{path}");
            assert_eq!(store.have_at(path, later), Have::Unavailable, "{path}");
        }
    }

    #[test]
    fn a_reconnect_lets_failed_fetches_be_tried_at_once() {
        let store = FileStore::default();
        for path in ["failed", "ready", "coming"] {
            assert!(store.begin(path));
        }
        store.finish("failed", passing());
        store.finish("ready", Ok(png_header(2, 2)));

        store.retry_failed();

        assert!(store.begin("failed"));
        assert_eq!(store.have("ready"), Have::Ready);
        assert_eq!(store.have("coming"), Have::Fetching);
    }

    fn missing_from_the_server() -> Result<Vec<u8>, FetchFailure> {
        Err(FetchFailure::passing("404", None).limited())
    }

    #[test]
    fn a_limited_failure_is_remembered_after_three_attempts() {
        let store = FileStore::default();
        let later = Instant::now() + Duration::from_secs(86_400);
        assert!(store.begin_at("a", later));
        for attempt in 1..=3 {
            store.finish("a", missing_from_the_server());
            // A reconnect doesn't give the attempts back.
            store.retry_failed();
            assert_eq!(store.begin_at("a", later), attempt < 3, "{attempt}");
        }
        assert_eq!(store.have_at("a", later), Have::Unavailable);
    }

    #[test]
    fn a_retry_keeps_the_failed_look_while_it_runs() {
        let store = FileStore::default();
        assert!(store.begin("a"));
        assert!(matches!(store.waiting("a"), MediaRef::Pending));
        store.finish("a", passing());
        store.retry_failed();
        assert_eq!(store.have("a"), Have::Nothing);
        assert!(store.begin("a"));
        assert_eq!(store.have("a"), Have::Unavailable);
        assert!(matches!(store.waiting("a"), MediaRef::Missing));
    }

    #[test]
    fn only_a_few_failed_files_are_asked_for_at_once() {
        let store = FileStore::default();
        let paths = ["a", "b", "c", "d", "e"];
        for path in paths {
            assert!(store.begin(path), "a first fetch is never held back");
            store.finish(path, passing());
        }
        store.retry_failed();

        let begun: Vec<bool> = paths.iter().map(|path| store.begin(path)).collect();
        assert_eq!(begun, [true, true, true, true, false]);
        assert!(matches!(store.waiting("e"), MediaRef::Missing));
        assert!(store.begin("new"), "nor is one while retries run");

        store.finish("a", Ok(png_header(2, 2)));
        assert!(store.begin("e"));
    }

    #[test]
    fn a_retry_after_beyond_an_hour_is_cut_to_it() {
        let store = FileStore::default();
        let now = Instant::now();
        assert!(store.begin_at("a", now));
        let busy = FetchFailure::passing("busy", Some(Duration::from_secs(u64::MAX)));
        store.finish_at("a", Err(busy), now);
        assert!(!store.begin_at("a", now + Duration::from_secs(3599)));
        assert!(store.begin_at("a", now + Duration::from_secs(3600)));
    }

    #[tokio::test]
    async fn a_failed_fetch_redraws_again_when_it_may_be_retried() {
        let store = FileStore::default();
        let (arrived, redraws) = async_channel::unbounded();
        assert!(store.begin("a"));
        // Failed long enough ago that the retry is due shortly.
        let then = Instant::now() - (RETRY_FIRST - Duration::from_millis(200));
        store.finish_at("a", passing(), then);

        let started = Instant::now();
        tokio::time::timeout(Duration::from_secs(10), store.landed("a", &arrived))
            .await
            .expect("landed returns");
        assert!(started.elapsed() >= Duration::from_millis(100), "it waited");
        assert_eq!(redraws.len(), 2, "once landed, once due");
        assert_eq!(store.have("a"), Have::Nothing);
    }

    #[tokio::test]
    async fn another_site_s_picture_is_given_up_on_and_its_refusals_are_final() {
        semaphore_net::install_crypto_provider();
        let fetcher = local_fetcher(true);
        for (status, refused) in [
            ("400 Bad Request", true),
            ("401 Unauthorized", true),
            ("410 Gone", true),
            ("408 Request Timeout", false),
            ("429 Too Many Requests", false),
            ("503 Service Unavailable", false),
        ] {
            let (base, _) = serve_bytes(vec![
                format!(
                    "HTTP/1.1 {status}\r\nRetry-After: 120\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .into_bytes(),
            ])
            .await;
            let mut report = fetcher
                .fetch_report(&format!("{base}/a.gif"), GIF_MAX_BYTES)
                .await;
            let failure = third_party_answer(&mut report).expect_err("failed");
            assert_eq!(failure.refused, refused, "{status}");
            assert!(failure.limited, "{status}");
            assert_eq!(failure.retry_after, Some(Duration::from_secs(120)));
        }
    }

    #[tokio::test]
    async fn broken_pictures_are_not_asked_for_on_every_draw() {
        semaphore_net::install_crypto_provider();
        let (base, _) = serve_bytes(vec![
            answer("503 Service Unavailable", "text/html", "busy").into_bytes(),
            answer("404 Not Found", "text/html", "gone").into_bytes(),
        ])
        .await;
        let parts = Parts::new(true);
        let (busy, gone) = (format!("{base}/busy.gif"), format!("{base}/gone.gif"));
        for url in [&busy, &gone] {
            assert!(is_missing(&parts.fetched(ThirdPartyKind::Gif, url).await));
        }
        for _ in 0..20 {
            for url in [&busy, &gone] {
                assert!(is_missing(&parts.get(ThirdPartyKind::Gif, url)));
            }
        }
        assert_eq!(parts.requests(), 2);

        // The connection is back: only the one that might work now is asked for again, and it
        // looks as it did while that runs.
        parts.store.retry_failed();
        let path = third_party_path(&here(), ThirdPartyKind::Gif, &busy);
        assert_eq!(parts.store.have(&path), Have::Nothing);
        assert!(is_missing(&parts.get(ThirdPartyKind::Gif, &busy)));
        assert!(!parts.store.begin(&path), "asked for again");
        assert!(is_missing(&parts.get(ThirdPartyKind::Gif, &gone)));
    }

    #[test]
    fn an_answer_from_before_a_clear_is_dropped_and_leaves_the_next_fetch_alone() {
        let store = FileStore::default();
        let path = file_path(&here(), "f", false);
        let other = file_path(&there(), "f", false);
        assert!(store.begin(&path) && store.begin(&other));
        let (before, theirs) = (store.generation(&here()), store.generation(&there()));
        store.clear(&here());
        assert!(store.begin(&path), "the next session asks again");
        let late = store.finish_since(&here(), before, &path, Ok(png_header(2, 2)));
        assert_eq!(late, None);
        assert_eq!(store.have(&path), Have::Fetching);
        assert_eq!(store.bytes(), 0);
        let now = store.generation(&here());
        let landed = store.finish_since(&here(), now, &path, Ok(png_header(2, 2)));
        assert_eq!(landed, Some(Stored::Kept));
        // Another server's fetch is its own.
        let landed = store.finish_since(&there(), theirs, &other, Ok(png_header(2, 2)));
        assert_eq!(landed, Some(Stored::Kept));
    }

    #[tokio::test]
    async fn a_picture_from_another_site_that_lands_after_a_clear_is_dropped() {
        semaphore_net::install_crypto_provider();
        let (base, _) = serve_bytes(vec![answer("200 OK", "image/png", "x").into_bytes()]).await;
        let parts = Parts::new(true);
        for kind in KINDS {
            let url = format!("{base}/{}.png", kind.folder());
            assert!(matches!(parts.get(kind, &url), MediaRef::Pending));
            parts.store.clear(&here());
            parts.landed.recv().await.unwrap();
            let path = third_party_path(&here(), kind, &url);
            assert_eq!(parts.store.have(&path), Have::Nothing);
        }
    }

    #[test]
    fn the_store_refuses_oversized_images_and_stays_within_its_budget() {
        let store = FileStore::default();
        assert!(store.begin("a"));
        assert!(!store.begin("a"), "once per path");
        store.finish("a", Ok(png_header(10_000, 10_000)));
        assert_eq!(store.have("a"), Have::Unavailable);
        assert!(store.get("a").is_none());

        // Real PNGs aren't needed for the budget: the header passes, the rest is padding.
        let mut big = png_header(100, 100);
        big.resize(MAX_IMAGE_BYTES - 1024, 0);
        for name in ["p", "q", "r", "s", "t"] {
            store.begin(name);
            store.finish(name, Ok(big.clone()));
        }
        assert!(store.bytes() <= STORE_BUDGET_BYTES);
        assert_eq!(store.have("p"), Have::Nothing, "the oldest went first");
        assert_eq!(store.have("t"), Have::Ready);
    }

    #[test]
    fn two_servers_with_the_same_file_id_keep_their_own_and_one_clears_alone() {
        let store = FileStore::default();
        let (mine, theirs) = (png_header(2, 2), png_header(3, 3));
        for thumbnail in [false, true] {
            for (server, bytes) in [(here(), &mine), (there(), &theirs)] {
                let path = file_path(&server, "f", thumbnail);
                store.begin(&path);
                store.finish(&path, Ok(bytes.clone()));
            }
        }
        let kept = |server| store.get(&file_path(&server, "f", false));
        assert_eq!(kept(here()).as_deref(), Some(&mine));
        assert_eq!(kept(there()).as_deref(), Some(&theirs));

        // Pictures from other sites go for the server that turned them off, and no other.
        let url = "http://a/x.gif";
        let gif = |server| third_party_path(&server, ThirdPartyKind::Gif, url);
        for server in [here(), there()] {
            store.begin(&gif(server.clone()));
            store.finish(&gif(server), Ok(png_header(2, 2)));
        }
        store.purge_third_party(&here());
        assert_eq!(store.have(&gif(here())), Have::Nothing);
        assert_eq!(store.have(&gif(there())), Have::Ready);

        // Signing out of one.
        store.clear(&here());
        assert!(kept(here()).is_none());
        assert_eq!(kept(there()).as_deref(), Some(&theirs));
        assert_eq!(store.bytes(), 2 * theirs.len() + png_header(2, 2).len());

        let data = std::path::Path::new("/data");
        assert_ne!(
            open_directory(data, &here()),
            open_directory(data, &there())
        );
    }

    #[test]
    fn a_kept_file_holds_no_spare_room() {
        let mut bytes = Vec::with_capacity(1 << 20);
        bytes.extend_from_slice(&png_header(64, 64));
        let store = FileStore::default();
        store.begin("a");
        assert_eq!(store.finish("a", Ok(bytes)), Stored::Kept);
        let kept = store.get("a").unwrap();
        assert!(kept.capacity() < 1 << 16, "{}", kept.capacity());
    }

    /// NAT-2: avatars, custom emoji and full-size attachments pass the frame budget as well,
    /// not only pictures from other sites.
    #[test]
    fn every_image_the_store_keeps_passes_the_frame_budget() {
        use budget::tests::{gif_frames, gif_shape, real_gif};
        let store = FileStore::default();
        for path in [
            "semaphore-file/f/avatar",
            "semaphore-file/f/emoji",
            "semaphore-file/t/thumb",
        ] {
            // 2000x2000 x 10,000 frames: 160 GB decoded from a quarter of a megabyte. Not even
            // one frame of it is drawn from filler data, so nothing is kept.
            store.begin(path);
            store.finish(path, Ok(gif_shape(2000, 2000, 10_000, true)));
            match store.get(path) {
                None => assert_eq!(store.have(path), Have::Unavailable, "{path}"),
                Some(kept) => assert_eq!(
                    budget::animation_cost(&kept).unwrap().frames,
                    1,
                    "{path} kept every frame"
                ),
            }
        }

        // Over the budget but drawable: frame 0 alone, as a PNG.
        store.begin("semaphore-file/f/long");
        store.finish("semaphore-file/f/long", Ok(real_gif(600, 600, 30)));
        let kept = store
            .get("semaphore-file/f/long")
            .expect("first frame kept");
        assert_eq!(image::guess_format(&kept).unwrap(), image::ImageFormat::Png);
        assert_eq!(budget::animation_cost(&kept).unwrap().frames, 1);

        // Inside the budget: kept as sent, and still animated.
        let small = real_gif(32, 32, 5);
        store.begin("semaphore-file/f/small");
        store.finish("semaphore-file/f/small", Ok(small.clone()));
        assert_eq!(
            store.get("semaphore-file/f/small").unwrap().as_slice(),
            small
        );

        // A frame bigger than its screen: refused.
        store.begin("semaphore-file/f/wide");
        store.finish(
            "semaphore-file/f/wide",
            Ok(gif_frames(10, 10, &[(0, 0, 65535, 65535)])),
        );
        assert_eq!(store.have("semaphore-file/f/wide"), Have::Unavailable);
    }

    #[test]
    fn save_names_lose_paths_dots_and_length() {
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("C:\\x\\report.pdf"), "report.pdf");
        assert_eq!(safe_file_name(".bashrc"), "bashrc");
        assert_eq!(safe_file_name("..."), "download");
        assert_eq!(safe_file_name("a\u{0}b?.txt"), "ab.txt");
        assert_eq!(safe_file_name(&"x".repeat(300)).chars().count(), 100);
    }

    #[test]
    fn windows_device_names_are_not_saved_as_themselves() {
        for (name, safe) in [
            ("CON", "_CON"),
            ("nul.txt", "_nul.txt"),
            ("Com1.tar.gz", "_Com1.tar.gz"),
            ("lpt9", "_lpt9"),
            ("AUX ", "_AUX"),
            ("prn .txt", "_prn .txt"),
            ("COM10.txt", "COM10.txt"),
            ("console.txt", "console.txt"),
            ("nullable", "nullable"),
        ] {
            assert_eq!(safe_file_name(name), safe, "{name:?}");
        }
    }

    #[test]
    fn trailing_dots_and_spaces_go_as_windows_would_drop_them() {
        for (name, safe) in [
            ("report.pdf.", "report.pdf"),
            ("report.pdf .  ", "report.pdf"),
            ("a.exe. . .", "a.exe"),
            ("   spaced name.txt  ", "spaced name.txt"),
        ] {
            assert_eq!(safe_file_name(name), safe, "{name:?}");
        }
    }

    #[test]
    fn invisible_and_direction_marks_are_stripped() {
        for (name, safe) in [
            ("invoice\u{202E}fdp.exe", "invoicefdp.exe"),
            ("\u{2066}a\u{2069}.txt", "a.txt"),
            ("\u{2067}\u{2068}b.txt", "b.txt"),
            ("a\u{200E}\u{200F}b", "ab"),
            ("a\u{200B}b\u{FEFF}", "ab"),
            ("\u{061C}c\u{202A}\u{202B}\u{202C}\u{202D}", "c"),
        ] {
            assert_eq!(safe_file_name(name), safe, "{name:?}");
        }
    }

    #[test]
    fn a_long_name_is_cut_before_its_extension_and_between_characters() {
        let long = format!("{}.pdf", "x".repeat(300));
        let safe = safe_file_name(&long);
        assert_eq!(safe.chars().count(), 100);
        assert!(safe.ends_with(".pdf"), "{safe}");

        // A grapheme of several code points is kept whole or not at all.
        let coder = "\u{1F469}\u{200D}\u{1F4BB}";
        assert_eq!(safe_file_name(&coder.repeat(150)), coder.repeat(100));
        let accented = "e\u{301}";
        assert_eq!(safe_file_name(&accented.repeat(150)), accented.repeat(100));

        // An "extension" too long to be one is cut like the rest of the name.
        let odd = format!("a.{}", "b".repeat(300));
        assert_eq!(safe_file_name(&odd).chars().count(), 100);
    }

    /// A folder of its own under the temp directory, removed when the test ends.
    struct SaveDir(std::path::PathBuf);

    impl SaveDir {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "semaphore-files-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for SaveDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_name_from_a_server_is_one_plain_component() {
        for (name, safe) in [
            ("", "download"),
            (".", "download"),
            ("..", "download"),
            ("../x", "x"),
            ("..\\..\\x.txt", "x.txt"),
            ("C:\\x", "x"),
            ("/etc/cron.d/job", "job"),
            ("dir/", "download"),
            ("invoice\u{202E}fdp.exe", "invoicefdp.exe"),
            ("a\u{2028}b\r\nc.txt", "abc.txt"),
            ("CON", "_CON"),
            ("NUL.txt", "_NUL.txt"),
            ("COM1", "_COM1"),
        ] {
            let got = safe_file_name(name);
            assert_eq!(got, safe, "{name:?}");
            assert!(!got.contains(['/', '\\']), "{got:?}");
            assert!(!got.chars().any(char::is_control), "{got:?}");
        }
        assert!(safe_file_name(&"y".repeat(500)).chars().count() <= 100);
    }

    fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    async fn save(pending: PendingDownload, bytes: &[u8]) -> Result<PathBuf, WriteError> {
        use semaphore_core::backend::FileWriter as _;
        pending.write(bytes).await.unwrap();
        pending.commit().await
    }

    #[test]
    fn a_save_that_fails_keeps_the_old_file_and_leaves_no_temp_file() {
        let dir = SaveDir::new();
        let target = dir.0.join("report.pdf");
        std::fs::write(&target, b"the old file").unwrap();
        run(async {
            use semaphore_core::backend::FileWriter as _;
            let pending = PendingDownload::begin_at(target.clone(), SaveOptions::default())
                .await
                .unwrap();
            pending.write(b"half of the new file").await.unwrap();
        });
        assert_eq!(std::fs::read(&target).unwrap(), b"the old file");
        assert_eq!(dir.names(), ["report.pdf"], "no half file is left");
    }

    #[test]
    fn a_good_save_replaces_the_file_whole() {
        let dir = SaveDir::new();
        let target = dir.0.join("report.pdf");
        std::fs::write(&target, b"old and longer than the new one").unwrap();
        run(async {
            let pending = PendingDownload::begin_at(target.clone(), SaveOptions::default())
                .await
                .unwrap();
            save(pending, b"new").await.unwrap();
        });
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert_eq!(dir.names(), ["report.pdf"]);
    }

    /// A real write that fails: `/dev/full` answers every write with "no space left".
    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_disk_is_named_and_the_temp_file_removed() {
        let dir = SaveDir::new();
        let written = run(async {
            use semaphore_core::backend::FileWriter as _;
            let pending = PendingDownload::begin_at(dir.0.join("a.bin"), SaveOptions::default())
                .await
                .unwrap();
            let full = std::fs::OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .unwrap();
            pending.inner.lock().await.file = Some(tokio::fs::File::from_std(full));
            // Tokio reports a failed write at the next one.
            let first = pending.write(&[1; 4096]).await;
            first.and(pending.write(&[1; 4096]).await)
        });
        assert_eq!(written, Err(semaphore_core::backend::FileWriteError::Full));
        assert!(dir.names().is_empty(), "{:?}", dir.names());
    }

    /// A file that is going to be opened is not kept without its downloaded mark.
    #[test]
    fn a_save_that_needs_the_mark_fails_without_it() {
        fn no_mark(_: &Path) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        let dir = SaveDir::new();
        for (require_mark, kept) in [(true, false), (false, true)] {
            let target = dir.0.join(format!("{require_mark}.mp4"));
            let saved = run(async {
                let options = SaveOptions {
                    require_mark,
                    mark: no_mark,
                    ..SaveOptions::default()
                };
                let pending = PendingDownload::begin_at(target.clone(), options)
                    .await
                    .unwrap();
                save(pending, b"video").await
            });
            assert_eq!(saved.is_ok(), kept);
            assert_eq!(target.exists(), kept);
        }
        assert_eq!(dir.names(), ["false.mp4"]);
    }

    #[test]
    fn a_save_that_cannot_start_says_why_by_kind() {
        let dir = SaveDir::new();
        let missing = dir.0.join("no-such-folder").join("a.txt");
        assert_eq!(
            run(PendingDownload::begin_at(missing, SaveOptions::default())).err(),
            Some(WriteError::Other)
        );
        for (kind, reason) in [
            (std::io::ErrorKind::PermissionDenied, WriteError::Permission),
            (
                std::io::ErrorKind::ReadOnlyFilesystem,
                WriteError::Permission,
            ),
            (std::io::ErrorKind::StorageFull, WriteError::Full),
            (std::io::ErrorKind::QuotaExceeded, WriteError::Full),
            (std::io::ErrorKind::NotFound, WriteError::Other),
            (std::io::ErrorKind::Other, WriteError::Other),
        ] {
            assert_eq!(write_error(&kind.into()), reason, "{kind:?}");
        }
    }

    #[test]
    fn cancel_and_commit_cannot_both_win() {
        let gate = CommitGate::default();
        assert!(gate.cancel());
        assert!(!gate.start_commit());
        let gate = CommitGate::default();
        assert!(gate.start_commit());
        assert!(!gate.cancel(), "the file is already going into place");
    }

    #[test]
    fn a_cancelled_save_is_not_put_in_place() {
        let dir = SaveDir::new();
        let target = dir.0.join("a.pdf");
        std::fs::write(&target, b"mine").unwrap();
        run(async {
            let options = SaveOptions::default();
            let gate = options.gate.clone();
            let pending = PendingDownload::begin_at(target.clone(), options)
                .await
                .unwrap();
            gate.cancel();
            assert!(save(pending, b"theirs").await.is_err());
        });
        assert_eq!(std::fs::read(&target).unwrap(), b"mine");
        assert_eq!(dir.names(), ["a.pdf"]);
    }

    /// A kill leaves the temporary file and its note; the next start removes both.
    #[test]
    fn the_next_start_removes_an_unfinished_download() {
        let data = SaveDir::new();
        let user = SaveDir::new();
        run(async {
            let options = SaveOptions {
                data_dir: Some(data.0.clone()),
                ..SaveOptions::default()
            };
            let pending = PendingDownload::begin_new(user.0.clone(), "a.bin".into(), options)
                .await
                .unwrap();
            std::mem::forget(pending);
        });
        assert_eq!(
            user.names().len(),
            1,
            "only the temporary file, no empty name"
        );
        clean_partial_downloads(&data.0);
        assert!(user.names().is_empty(), "{:?}", user.names());
        assert_eq!(std::fs::read_dir(data.0.join(PARTIALS)).unwrap().count(), 0);
    }

    #[test]
    fn cleaning_never_removes_a_file_of_another_name() {
        let data = SaveDir::new();
        let user = SaveDir::new();
        let folder = data.0.join(PARTIALS);
        std::fs::create_dir_all(&folder).unwrap();
        let mine = user.0.join("thesis.docx");
        let other = user.0.join(partial_name(&uuid::Uuid::new_v4()));
        for path in [&mine, &other] {
            std::fs::write(path, b"keep").unwrap();
            // Noted under an id that isn't the file's.
            let record = folder.join(uuid::Uuid::new_v4().to_string());
            std::fs::write(record, path.to_str().unwrap()).unwrap();
        }
        clean_partial_downloads(&data.0);
        assert_eq!(user.names().len(), 2);
    }

    #[test]
    fn a_finished_save_leaves_no_note() {
        let data = SaveDir::new();
        let user = SaveDir::new();
        run(async {
            let options = SaveOptions {
                data_dir: Some(data.0.clone()),
                ..SaveOptions::default()
            };
            let pending = PendingDownload::begin_at(user.0.join("a.bin"), options)
                .await
                .unwrap();
            save(pending, b"all").await.unwrap();
        });
        assert_eq!(std::fs::read_dir(data.0.join(PARTIALS)).unwrap().count(), 0);
    }

    #[test]
    fn a_taken_name_gets_a_number_and_the_taken_file_is_untouched() {
        let dir = SaveDir::new();
        std::fs::write(dir.0.join("a.pdf"), b"mine").unwrap();
        let first = reserve_name(&dir.0, "a.pdf").unwrap();
        let second = reserve_name(&dir.0, "../a.pdf").unwrap();
        assert_eq!(first.file_name().unwrap(), "a (1).pdf");
        assert_eq!(second.file_name().unwrap(), "a (2).pdf");
        assert_eq!(std::fs::read(dir.0.join("a.pdf")).unwrap(), b"mine");
        let plain = reserve_name(&dir.0, "notes").unwrap();
        let again = reserve_name(&dir.0, "notes").unwrap();
        assert_eq!(plain.file_name().unwrap(), "notes");
        assert_eq!(again.file_name().unwrap(), "notes (1)");
    }

    #[test]
    fn save_to_downloads_never_overwrites() {
        let dir = SaveDir::new();
        std::fs::write(dir.0.join("clip.mp4"), b"mine").unwrap();
        let saved = run(async {
            let options = SaveOptions::default();
            let pending = PendingDownload::begin_new(dir.0.clone(), "clip.mp4".into(), options)
                .await
                .unwrap();
            save(pending, b"theirs").await.unwrap()
        });
        assert_eq!(saved.file_name().unwrap(), "clip (1).mp4");
        assert_eq!(std::fs::read(&saved).unwrap(), b"theirs");
        assert_eq!(std::fs::read(dir.0.join("clip.mp4")).unwrap(), b"mine");
        assert_eq!(dir.names(), ["clip (1).mp4", "clip.mp4"]);
    }

    #[test]
    fn only_media_open_with_the_os() {
        for name in [
            "song.mp3",
            "clip.webm",
            "CLIP.MP4",
            "a.exe.mp4",
            "film.mkv",
            "film.Mov",
            "voice.opus",
            "track.flac",
        ] {
            assert!(may_open_with_the_os(name), "{name:?} was refused");
        }
        for extension in MEDIA_EXTENSIONS {
            assert!(may_open_with_the_os(&format!("x.{extension}")));
            assert!(may_open_with_the_os(&format!(
                "x.{}",
                extension.to_ascii_uppercase()
            )));
        }
        for name in [
            // Documents and pictures: the button is only offered for audio and video.
            "report.pdf",
            "photo.JPG",
            "notes.txt",
            "setup.exe",
            "SETUP.EXE",
            "a.pdf.exe",
            "a.mp4.exe",
            "installer.msi",
            "x.bat",
            "x.cmd",
            "x.com",
            "x.scr",
            "x.pif",
            "x.ps1",
            "x.vbs",
            "x.js",
            "x.JSE",
            "x.wsf",
            "x.hta",
            "evil.lnk",
            "x.url",
            "x.reg",
            "x.jar",
            "run.Sh",
            "x.run",
            "x.bin",
            "x.AppImage",
            "app.desktop",
            "pkg.deb",
            "pkg.rpm",
            "noextension",
            "mp4",
            ".mp4",
            ".exe",
            "x.",
            "trailing.exe.",
            "trailing.exe .",
            "trailing.mp4.exe.",
            "invoice\u{202E}4pm.exe",
            "invoice\u{202E}fdp.exe",
            "CON.exe",
            "clip.mp4:Zone.Identifier",
            "clip.mp4:evil.exe",
        ] {
            assert!(!may_open_with_the_os(name), "{name:?} would be opened");
        }
    }

    /// NAT-1: every kind of file Windows runs, loads or follows on "open" that the old denylist
    /// missed.
    #[test]
    fn programs_the_denylist_missed_are_not_opened() {
        for ext in [
            "cpl",
            "vbe",
            "wsh",
            "chm",
            "msc",
            "appref-ms",
            "application",
            "py",
            "pyw",
            "rdp",
            "search-ms",
            "library-ms",
            "iso",
            "img",
            "vhd",
            "vhdx",
            "xll",
            "msp",
            "msix",
            "appx",
            "appinstaller",
            "diagcab",
            "jnlp",
            "settingcontent-ms",
            "website",
            "theme",
        ] {
            assert!(!may_open_with_the_os(&format!("clip.{ext}")), "{ext}");
            assert!(!may_open_with_the_os(&format!("clip.mp4.{ext}")), "{ext}");
        }
    }

    /// The check runs on the name written to disk, which is what the OS sees.
    #[test]
    fn the_name_on_disk_is_the_one_judged() {
        assert_eq!(open_externally_name("f1", "clip.mp4"), "f1-clip.mp4");
        assert!(may_open_with_the_os(&open_externally_name(
            "f1", "clip.mp4"
        )));
        // A path in the name is cut to its last part; what's left decides.
        assert_eq!(
            open_externally_name("f1", "clip.mp4/evil.cpl"),
            "f1-evil.cpl"
        );
        assert!(!may_open_with_the_os(&open_externally_name(
            "f1",
            "clip.mp4/evil.cpl"
        )));
        assert!(!may_open_with_the_os(&open_externally_name(
            "f1",
            "a.mp4\\b.cpl"
        )));
        // Trailing dots and spaces are dropped as Windows would.
        assert!(!may_open_with_the_os(&open_externally_name(
            "f1",
            "a.mp4.cpl. . "
        )));
        // A name with no extension can't borrow one from the id.
        assert!(!may_open_with_the_os(&open_externally_name(
            "x.mp4", "noext"
        )));
        // A server id can't smuggle a separator or a stream name.
        assert_eq!(open_externally_name("../x:y", "a.mp4"), "xy-a.mp4");
        // An extension too long to keep is cut with the rest: never opened.
        let long = format!("clip.mp4{}", "4".repeat(300));
        assert!(!may_open_with_the_os(&open_externally_name("f", &long)));
    }

    /// One canned HTTP answer per connection, for the fetcher's limits.
    async fn serve(answers: Vec<String>) -> (String, Arc<AtomicUsize>) {
        serve_bytes(answers.into_iter().map(String::into_bytes).collect()).await
    }

    async fn serve_bytes(answers: Vec<Vec<u8>>) -> (String, Arc<AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        tokio::spawn(async move {
            for answer in answers {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                counted.fetch_add(1, Ordering::SeqCst);
                let mut buffer = [0u8; 4096];
                let _ = stream.read(&mut buffer).await;
                let _ = stream.write_all(&answer).await;
            }
        });
        (format!("http://{address}"), hits)
    }

    /// The same, listening on another loopback address (Linux routes all of 127/8).
    async fn serve_at(ip: &str, answers: Vec<String>) -> (String, Arc<AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind((ip, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        tokio::spawn(async move {
            for answer in answers {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                counted.fetch_add(1, Ordering::SeqCst);
                let mut buffer = [0u8; 4096];
                let _ = stream.read(&mut buffer).await;
                let _ = stream.write_all(answer.as_bytes()).await;
            }
        });
        (format!("http://{address}"), hits)
    }

    /// A fetcher that may also reach the tests' own server on 127.0.0.1, and nothing else
    /// private.
    fn local_fetcher(allowed: bool) -> PreviewFetcher {
        PreviewFetcher::with_destinations(
            allowed,
            destinations::Destinations::PublicAnd(vec!["127.0.0.1".parse().unwrap()]),
        )
    }

    /// NAT-6: with the switch on, nothing on the viewer's own machine or network is asked for:
    /// not by literal address, not by a name that resolves there.
    #[tokio::test]
    async fn the_fetcher_never_reaches_loopback_or_private_addresses() {
        semaphore_net::install_crypto_provider();
        let (url, hits) = serve(vec![answer("200 OK", "image/png", "x"); 4]).await;
        let port = url.rsplit(':').next().unwrap().to_owned();
        let fetcher = PreviewFetcher::new(true);
        for target in [
            format!("{url}/a.png"),
            format!("http://localhost:{port}/a.png"),
            format!("http://[::ffff:127.0.0.1]:{port}/a.png"),
            format!("http://2130706433:{port}/a.png"),
        ] {
            assert!(fetcher.fetch(&target).await.is_err(), "{target}");
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    /// Every redirect hop is checked: an allowed server can't send the fetch on to a private one.
    #[tokio::test]
    async fn a_redirect_into_a_private_address_is_not_followed() {
        semaphore_net::install_crypto_provider();
        let (private, private_hits) =
            serve_at("127.0.0.2", vec![answer("200 OK", "image/png", "x"); 2]).await;
        let redirect = format!(
            "HTTP/1.1 302 Found\r\nLocation: {private}/a.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let (allowed, allowed_hits) = serve(vec![redirect]).await;
        let fetcher = local_fetcher(true);
        assert!(
            fetcher
                .fetch(&format!("{allowed}/start.png"))
                .await
                .is_err()
        );
        assert_eq!(
            allowed_hits.load(Ordering::SeqCst),
            1,
            "the first hop was asked"
        );
        assert_eq!(
            private_hits.load(Ordering::SeqCst),
            0,
            "the second never was"
        );
    }

    fn answer(status: &str, content_type: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[tokio::test]
    async fn with_the_switch_off_no_request_is_made() {
        let (url, hits) = serve(vec![answer("200 OK", "image/png", "x")]).await;
        let fetcher = PreviewFetcher::new(false);
        assert!(fetcher.fetch(&format!("{url}/a.png")).await.is_err());
        assert_eq!(fetcher.requests.load(Ordering::SeqCst), 0);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn only_http_images_under_the_cap_come_back() {
        semaphore_net::install_crypto_provider();
        let fetcher = local_fetcher(true);
        assert!(fetcher.fetch("data:image/png;base64,AAAA").await.is_err());
        assert!(fetcher.fetch("file:///etc/passwd").await.is_err());
        assert_eq!(
            fetcher.requests.load(Ordering::SeqCst),
            0,
            "no request for those"
        );

        let (url, _) = serve(vec![answer("200 OK", "image/png", "pixels")]).await;
        assert_eq!(
            fetcher.fetch(&format!("{url}/a.png")).await.unwrap(),
            b"pixels"
        );

        let (url, _) = serve(vec![answer("200 OK", "text/html", "<html>")]).await;
        assert!(fetcher.fetch(&format!("{url}/page")).await.is_err());

        let big = "x".repeat(PREVIEW_MAX_BYTES + 1);
        let (url, _) = serve(vec![answer("200 OK", "image/png", &big)]).await;
        assert!(fetcher.fetch(&format!("{url}/big.png")).await.is_err());
    }

    #[tokio::test]
    async fn redirects_stop_after_three() {
        semaphore_net::install_crypto_provider();
        let (url, hits) = serve(vec![]).await;
        drop(hits);
        let redirect = |to: &str| {
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
        };
        let _ = url;
        // Five hops, each to the same server: the fourth redirect is refused.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let base = format!("http://{address}");
        let answers: Vec<String> = (0..5).map(|n| redirect(&format!("{base}/{n}"))).collect();
        let hops = Arc::new(AtomicUsize::new(0));
        let counted = hops.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            for answer in answers {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                counted.fetch_add(1, Ordering::SeqCst);
                let mut buffer = [0u8; 4096];
                let _ = stream.read(&mut buffer).await;
                let _ = stream.write_all(answer.as_bytes()).await;
            }
        });
        let fetcher = local_fetcher(true);
        assert!(fetcher.fetch(&format!("{base}/start")).await.is_err());
        assert_eq!(hops.load(Ordering::SeqCst), PREVIEW_MAX_REDIRECTS + 1);
    }

    // ---- WM: the third-party entry point. ----

    fn binary_answer(content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        answer.extend_from_slice(body);
        answer
    }

    fn animated_gif(width: u32, height: u32, frames: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            encoder
                .encode_frames((0..frames).map(|index| {
                    image::Frame::new(image::RgbaImage::from_pixel(
                        width,
                        height,
                        image::Rgba([(index * 50 % 256) as u8, 0, 0, 255]),
                    ))
                }))
                .unwrap();
        }
        bytes
    }

    /// The entry point's parts: its own store, so tests don't share the process's.
    struct Parts {
        previews: Arc<PreviewFetcher>,
        store: Arc<FileStore>,
        exec: Exec,
        arrived: async_channel::Sender<()>,
        landed: async_channel::Receiver<()>,
    }

    impl Parts {
        fn new(on: bool) -> Self {
            semaphore_net::install_crypto_provider();
            let (arrived, landed) = async_channel::unbounded();
            Self {
                previews: Arc::new(local_fetcher(on)),
                store: Arc::default(),
                exec: Exec::new(tokio::runtime::Handle::current(), Arc::default()),
                arrived,
                landed,
            }
        }

        fn get(&self, kind: ThirdPartyKind, url: &str) -> MediaRef {
            third_party(
                &self.previews,
                &self.store,
                &self.exec,
                &self.arrived,
                &here(),
                kind,
                url,
            )
        }

        /// Asks, waits for the fetch to land, and asks again.
        async fn fetched(&self, kind: ThirdPartyKind, url: &str) -> MediaRef {
            assert!(matches!(self.get(kind, url), MediaRef::Pending));
            self.landed.recv().await.unwrap();
            self.get(kind, url)
        }

        fn set(&self, on: bool) {
            set_third_party(&self.previews, &self.store, &here(), on);
        }

        fn requests(&self) -> usize {
            self.previews.requests.load(Ordering::SeqCst)
        }
    }

    const KINDS: [ThirdPartyKind; 2] = [ThirdPartyKind::LinkImage, ThirdPartyKind::Gif];

    fn is_missing(media: &MediaRef) -> bool {
        matches!(media, MediaRef::Missing)
    }

    fn is_resource(media: &MediaRef) -> bool {
        matches!(media, MediaRef::Resource(_))
    }

    #[tokio::test]
    async fn third_party_off_makes_no_request_for_any_kind() {
        let (base, hits) = serve_bytes(vec![]).await;
        let parts = Parts::new(false);
        let urls = [
            format!("{base}/gif-1.gif"),
            format!("{base}/gif-1-preview.gif"),
            format!("{base}/preview.png"),
            "https://media.gifs.example/a.gif".to_owned(),
            "data:image/gif;base64,R0lGODlhAQABAAAAACw=".to_owned(),
            "file:///etc/passwd".to_owned(),
            "javascript:alert(1)".to_owned(),
            "ftp://example.invalid/a.gif".to_owned(),
            "not a url".to_owned(),
            String::new(),
        ];
        for kind in KINDS {
            for url in &urls {
                assert!(is_missing(&parts.get(kind, url)), "{kind:?} {url}");
            }
        }
        tokio::task::yield_now().await;
        assert_eq!(parts.requests(), 0);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert_eq!(parts.store.fetching(), 0, "nothing was even begun");
        assert_eq!(parts.store.bytes(), 0);
    }

    #[tokio::test]
    async fn third_party_on_fetches_once_then_serves_from_the_store() {
        let gif = animated_gif(4, 4, 3);
        let (base, hits) = serve_bytes(vec![
            binary_answer("image/gif", &gif),
            binary_answer("image/png", &png_header(2, 2)),
        ])
        .await;
        let parts = Parts::new(true);
        let gif_url = format!("{base}/gif-1.gif");
        assert!(is_resource(
            &parts.fetched(ThirdPartyKind::Gif, &gif_url).await
        ));
        let link_url = format!("{base}/preview.png");
        assert!(is_resource(
            &parts.fetched(ThirdPartyKind::LinkImage, &link_url).await
        ));
        for _ in 0..5 {
            assert!(is_resource(&parts.get(ThirdPartyKind::Gif, &gif_url)));
            assert!(is_resource(
                &parts.get(ThirdPartyKind::LinkImage, &link_url)
            ));
        }
        assert_eq!(hits.load(Ordering::SeqCst), 2, "each asked once");
        assert_eq!(parts.requests(), 2);
        // The same URL as the other kind is kept apart.
        assert_ne!(
            third_party_path(&here(), ThirdPartyKind::Gif, &gif_url),
            third_party_path(&here(), ThirdPartyKind::LinkImage, &gif_url)
        );
    }

    #[tokio::test]
    async fn turning_off_serves_nothing_and_requests_nothing() {
        let gif = animated_gif(4, 4, 2);
        let (base, hits) = serve_bytes(vec![
            binary_answer("image/gif", &gif),
            binary_answer("image/gif", &gif),
        ])
        .await;
        let parts = Parts::new(true);
        let url = format!("{base}/gif-2.gif");
        assert!(is_resource(&parts.fetched(ThirdPartyKind::Gif, &url).await));
        let path = third_party_path(&here(), ThirdPartyKind::Gif, &url);

        parts.set(false);
        for _ in 0..5 {
            assert!(is_missing(&parts.get(ThirdPartyKind::Gif, &url)));
        }
        assert_eq!(parts.store.have(&path), Have::Nothing, "purged");
        assert!(
            parts.store.get(&path).is_none(),
            "the asset source has nothing to serve"
        );
        assert_eq!(parts.store.bytes(), 0);
        tokio::task::yield_now().await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // On again: fetched afresh, since nothing was kept.
        parts.set(true);
        assert!(is_resource(&parts.fetched(ThirdPartyKind::Gif, &url).await));
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn turning_off_purges_third_party_pictures_but_keeps_files() {
        let store = FileStore::default();
        let previews = local_fetcher(true);
        let file = file_path(&here(), "abc", false);
        let gif = third_party_path(&here(), ThirdPartyKind::Gif, "http://a/x.gif");
        let link = third_party_path(&here(), ThirdPartyKind::LinkImage, "http://a/x.png");
        let refused = third_party_path(&here(), ThirdPartyKind::Gif, "http://a/bad.gif");
        let fetching = third_party_path(&here(), ThirdPartyKind::Gif, "http://a/slow.gif");
        for path in [&file, &gif, &link] {
            assert!(store.begin(path));
            store.finish(path, Ok(png_header(2, 2)));
        }
        assert!(store.begin(&refused));
        store.finish(&refused, Err(FetchFailure::refused("no")));
        assert!(store.begin(&fetching));

        set_third_party(&previews, &store, &here(), false);
        assert!(!previews.allowed());
        assert_eq!(store.have(&file), Have::Ready, "the server's files stay");
        assert_eq!(store.have(&gif), Have::Nothing);
        assert_eq!(store.have(&link), Have::Nothing);
        assert_eq!(store.have(&refused), Have::Nothing, "asked again when on");
        assert_eq!(
            store.have(&fetching),
            Have::Fetching,
            "drops itself on landing"
        );
        assert_eq!(store.bytes(), png_header(2, 2).len());

        // Turning it on keeps everything.
        set_third_party(&previews, &store, &here(), true);
        assert_eq!(store.have(&file), Have::Ready);
        assert!(is_third_party_path(&gif) && is_third_party_path(&link));
        assert!(!is_third_party_path(&file));
        assert!(!is_third_party_path(&format!("{ASSET_PREFIX}gifs/x")));
    }

    #[tokio::test]
    async fn a_fetch_landing_after_turning_off_is_not_kept() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let release = Arc::new(tokio::sync::Notify::new());
        let asked = Arc::new(tokio::sync::Notify::new());
        let (release_server, asked_server) = (release.clone(), asked.clone());
        let gif = animated_gif(4, 4, 2);
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer).await;
            asked_server.notify_one();
            release_server.notified().await;
            let _ = stream.write_all(&binary_answer("image/gif", &gif)).await;
        });
        let parts = Parts::new(true);
        let url = format!("{base}/slow.gif");
        assert!(matches!(
            parts.get(ThirdPartyKind::Gif, &url),
            MediaRef::Pending
        ));
        asked.notified().await;
        parts.set(false);
        release.notify_one();
        parts.landed.recv().await.unwrap();
        let path = third_party_path(&here(), ThirdPartyKind::Gif, &url);
        assert_eq!(parts.store.have(&path), Have::Nothing);
        assert_eq!(parts.store.bytes(), 0);
        assert!(is_missing(&parts.get(ThirdPartyKind::Gif, &url)));
    }

    #[tokio::test]
    async fn only_http_urls_are_fetched_while_on() {
        let parts = Parts::new(true);
        for kind in KINDS {
            for url in [
                "data:image/gif;base64,R0lGODlhAQABAAAAACw=",
                "file:///etc/passwd",
                "javascript:alert(1)",
                "ftp://example.invalid/a.gif",
                "semaphore-file/gif/0000",
                "//example.invalid/a.gif",
                "https://media.gifs.example/a.gif",
                "http://site.invalid/a.png",
                "http://a.TEST./a.png",
                "",
            ] {
                assert!(is_missing(&parts.get(kind, url)), "{kind:?} {url}");
            }
        }
        assert_eq!(parts.requests(), 0);
        assert_eq!(parts.store.fetching(), 0);
    }

    #[test]
    fn names_that_can_never_resolve_are_not_asked_for() {
        for url in [
            "https://media.gifs.example/a.gif",
            "https://EXAMPLE/a.gif",
            "http://x.invalid/",
            "http://x.test./a",
        ] {
            assert!(!fetchable(url), "{url}");
        }
        for url in [
            "https://media.giphy.com/media/x/giphy.gif",
            "http://127.0.0.1:3999/__fixtures/gif-1.gif",
            "http://[::1]/a.gif",
            "https://example.com/a.png",
            "https://testing.org/a.png",
        ] {
            assert!(fetchable(url), "{url}");
        }
    }

    #[tokio::test]
    async fn wrong_type_oversized_or_junk_gifs_are_missing() {
        let six_mib = vec![b'x'; 6 * 1024 * 1024];
        let (base, _) = serve_bytes(vec![
            binary_answer("text/html", &animated_gif(2, 2, 2)),
            binary_answer("image/gif", &vec![0u8; GIF_MAX_BYTES + 1]),
            binary_answer("image/gif", b"<html>a page, not a gif</html>"),
            binary_answer("image/png", &six_mib),
        ])
        .await;
        let parts = Parts::new(true);
        for name in ["typed.gif", "huge.gif", "junk.gif"] {
            let url = format!("{base}/{name}");
            assert!(
                is_missing(&parts.fetched(ThirdPartyKind::Gif, &url).await),
                "{name}"
            );
        }
        // A link preview's cap is 5 MiB.
        let url = format!("{base}/six.png");
        assert!(is_missing(
            &parts.fetched(ThirdPartyKind::LinkImage, &url).await
        ));
        assert_eq!(parts.requests(), 4);
    }

    #[tokio::test]
    async fn gifs_have_their_own_byte_cap() {
        semaphore_net::install_crypto_provider();
        let six_mib = vec![b'x'; 6 * 1024 * 1024];
        let (base, _) = serve_bytes(vec![
            binary_answer("image/gif", &six_mib),
            binary_answer("image/gif", &six_mib),
        ])
        .await;
        let fetcher = local_fetcher(true);
        let url = format!("{base}/big.gif");
        assert!(
            fetcher.fetch(&url).await.is_err(),
            "over a link preview's cap"
        );
        assert_eq!(
            fetcher
                .fetch_limited(&url, GIF_MAX_BYTES)
                .await
                .unwrap()
                .len(),
            six_mib.len()
        );
    }

    /// The per-fetch log line names the host, never the path or the query, and redaction has
    /// nothing left to take out of it.
    #[tokio::test]
    async fn a_fetch_s_log_line_names_the_host_only() {
        semaphore_net::install_crypto_provider();
        let (base, _) = serve_bytes(vec![
            binary_answer("image/gif", &animated_gif(4, 3, 2)),
            answer("404 Not Found", "text/html", "gone").into_bytes(),
        ])
        .await;
        let fetcher = local_fetcher(true);
        let url = format!("{base}/media/abc/giphy.gif?cid=s3cr3t&access_token=t0k3n");
        let assert_clean = |line: &str| {
            for leak in ["s3cr3t", "t0k3n", "/media", "giphy.gif", "://"] {
                assert!(!line.contains(leak), "{leak} in {line}");
            }
            assert_eq!(semaphore_core::redact::redact(line), line);
        };

        let mut report = fetcher.fetch_report(&url, GIF_MAX_BYTES).await;
        let bytes = std::mem::replace(&mut report.result, Ok(Vec::new())).unwrap();
        let store = FileStore::default();
        let stored = store.finish("semaphore-file/gif/a", Ok(bytes.clone()));
        assert_eq!(stored, Stored::Kept);
        let line = report.log_line(ThirdPartyKind::Gif, &stored.label());
        assert_eq!(
            line,
            format!(
                "third-party gif from 127.0.0.1: status 200, image/gif, {} bytes, kept",
                bytes.len()
            )
        );
        assert_clean(&line);

        let mut report = fetcher.fetch_report(&url, GIF_MAX_BYTES).await;
        let stored = store.finish("semaphore-file/gif/b", third_party_answer(&mut report));
        let line = report.log_line(ThirdPartyKind::Gif, &stored.label());
        assert_eq!(
            line,
            "third-party gif from 127.0.0.1: status 404, text/html, not drawn: status 404 Not Found"
        );
        assert_clean(&line);

        // Nothing listens there: reqwest's error would name the whole URL, query and all.
        let closed = "http://127.0.0.1:9/media/x.gif?access_token=t0k3n&cid=s3cr3t";
        let mut report = fetcher.fetch_report(closed, GIF_MAX_BYTES).await;
        let stored = store.finish("semaphore-file/gif/c", third_party_answer(&mut report));
        let line = report.log_line(ThirdPartyKind::Gif, &stored.label());
        assert!(
            line.starts_with(
                "third-party gif from 127.0.0.1: no response, no content type, not drawn: "
            ),
            "{line}"
        );
        assert_clean(&line);
    }

    #[tokio::test]
    async fn webp_is_accepted_and_big_animations_keep_one_frame() {
        let mut webp = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
            .encode(&[200u8; 4 * 4 * 4], 4, 4, image::ExtendedColorType::Rgba8)
            .unwrap();
        // 600x600 x 30 frames is 43 MB decoded: over the animation budget.
        let big = animated_gif(600, 600, 30);
        let (base, _) = serve_bytes(vec![
            binary_answer("image/webp", &webp),
            binary_answer("image/gif", &big),
        ])
        .await;
        let parts = Parts::new(true);
        let webp_url = format!("{base}/a.webp");
        assert!(is_resource(
            &parts.fetched(ThirdPartyKind::Gif, &webp_url).await
        ));
        let big_url = format!("{base}/big.gif");
        assert!(is_resource(
            &parts.fetched(ThirdPartyKind::Gif, &big_url).await
        ));
        let kept = parts
            .store
            .get(&third_party_path(&here(), ThirdPartyKind::Gif, &big_url))
            .unwrap();
        assert!(
            kept.starts_with(&[0x89, b'P', b'N', b'G']),
            "frame 0 as a PNG"
        );
        assert_eq!(
            budget::animation_cost(&kept).unwrap().frames,
            1,
            "a single frame"
        );
    }

    #[test]
    fn a_replays_extension_follows_the_shares_codec() {
        assert_eq!(replay_extension(ShareVideoCodec::H264), "mp4");
        assert_eq!(replay_extension(ShareVideoCodec::Vp8), "webm");
    }

    #[test]
    fn a_download_whose_type_disagrees_with_the_name_is_kept() {
        let named = |path: &str, content_type: &str| {
            replay_content_type_matches(std::path::Path::new(path), content_type)
        };
        assert!(named("/tmp/replay-1.mp4", "video/mp4"));
        assert!(named("/tmp/replay-1.webm", "video/webm"));
        assert!(named("/tmp/replay-1.webm", "video/webm; codecs=vp8"));
        assert!(!named("/tmp/replay-1.webm", "video/mp4"));
        assert!(!named("/tmp/replay-1.mp4", "video/webm"));
        assert!(named("/tmp/replay-1.mp4", "application/octet-stream"));
        assert!(
            !named("/tmp/replay-1", "video/webm"),
            "no extension to agree with"
        );
    }
}

#[cfg(test)]
mod upload_preview_tests {
    use super::{UPLOAD_PREVIEWS_KEPT, UploadPreviews};
    use gpui_kit::RenderImage;
    use std::sync::Arc;

    fn image() -> Arc<RenderImage> {
        Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]))
    }

    #[test]
    fn previews_are_found_by_name_and_size_and_the_oldest_is_dropped() {
        let mut previews = UploadPreviews::default();
        let (first, newer) = (image(), image());
        assert!(previews.keep("a.png".into(), 10, first.clone()).is_none());
        assert!(previews.get("a.png", 11).is_none());
        assert!(previews.keep("a.png".into(), 10, newer.clone()).is_none());
        assert_eq!(
            previews.get("a.png", 10).map(|kept| kept.id),
            Some(newer.id)
        );
        for n in 2..UPLOAD_PREVIEWS_KEPT {
            assert!(previews.keep(format!("{n}.png"), 1, image()).is_none());
        }
        let dropped = previews.keep("last.png".into(), 1, image());
        assert_eq!(dropped.map(|dropped| dropped.id), Some(first.id));
    }
}

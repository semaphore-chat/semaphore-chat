//! Images: where they come from, a bounded decode cache, animation timing, and the allocator setting
//! that makes the bound real.

use gpui_kit::*;
use semaphore_core::model::AttachmentView;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Decoded attachments. T2 held a 100k-row fling at about 370 MB with this much, and 642 MB without
/// the allocator setting below. Attachments decode at about their drawn size
/// ([`SizeHint::ATTACHMENT`]: at most 400 x 300 device pixels at scale 1, 470 KB), so stills alone
/// stay far below this; the ceiling stays for GIFs, which keep every frame at full size: the
/// store's `ANIMATED_IMAGE_BUDGET` (32 MiB) must fit four times over.
pub const IMAGE_BUDGET_BYTES: usize = 128 * 1024 * 1024;
/// Emoji and avatars, which are small and come back constantly, so the attachments' churn must not
/// evict them. Decoded at about their drawn size ([`SizeHint::AVATAR`], [`SizeHint::EMOJI`]), so
/// each is tens of KB whatever was uploaded. Not lower: `AvatarImages` uses this budget and also
/// holds banners, which a page draws 900 px wide and cropped to fill, so a square 2000 px banner is
/// needed whole at scale 2 (16 MB). With 16 MiB that banner pushed the cache over budget and it
/// evicted pictures on screen, which reload at once: W28 hung redrawing.
pub const SMALL_BUDGET_BYTES: usize = 32 * 1024 * 1024;
/// A cap on entries, because a failed or pending load holds no bytes but does hold an entry.
const MAX_ENTRIES: usize = 4096;
/// The newest entries, kept whatever the budget says: rows on screen re-enter on every layout, and
/// evicting one of those would reload it forever.
const KEEP_NEWEST: usize = 16;

/// How the list gets an image. Files need the session's auth, so the app supplies this over its own
/// loader; stories and rigs hand over images they built.
pub trait MediaSource: 'static {
    fn attachment(&self, attachment: &AttachmentView) -> MediaRef;
    fn emoji(&self, emoji_id: &str) -> MediaRef;
    fn avatar(&self, file_id: &str) -> MediaRef;
    /// A link preview's image: a third-party URL. Nothing unless the app allows it, because
    /// loading one tells that site the viewer's address.
    fn link_image(&self, _url: &str) -> MediaRef {
        MediaRef::Missing
    }
    /// UI freeze (UG, UM, WM): a GIF from the GIF service (a picker preview or a GIF message): a
    /// third-party URL, so nothing unless the app allows it, as `link_image`.
    fn gif(&self, _url: &str) -> MediaRef {
        MediaRef::Missing
    }
}

/// The box a picture is drawn in, in logical pixels, carried on its resource's path as `#WxH` so
/// the size travels with the request: one cache (`AvatarImages`) holds avatars and banners, each at
/// about its own drawn size. [`LruImageCache`] reads it, decodes the file as GPUI always does, and
/// shrinks a still picture larger than the box (at the window's scale, with a margin) before it is
/// cached; the full-size decode is dropped at once. GIFs and the viewer ask without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeHint {
    pub width: u32,
    pub height: u32,
}

/// How much bigger than its drawn size a shrunk picture stays. GPUI then always scales it down a
/// little, never up: an image GPUI scales up can sample its atlas neighbour's edge (the fake
/// server's `png.rs`), and a little extra keeps a resized row or a fractional scale sharp.
const SHRINK_MARGIN: f32 = 1.25;

impl SizeHint {
    /// Avatars everywhere: `Avatar` tops out at `AVATAR_XL` (64), the community settings picture
    /// is 88. One size for all of them, so a person's avatar is one entry whatever draws it.
    pub const AVATAR: Self = Self::square(88);
    /// Custom emoji: in text and reactions (about a line high) and the picker (24 at most).
    pub const EMOJI: Self = Self::square(48);
    /// An attachment in the list: `IMAGE_MAX`.
    pub const ATTACHMENT: Self = Self {
        width: semaphore_design::chat::IMAGE_MAX.width as u32,
        height: semaphore_design::chat::IMAGE_MAX.height as u32,
    };
    /// A profile or community banner: the profile page's 900 px column, 200 tall at most.
    pub const BANNER: Self = Self {
        width: 900,
        height: 200,
    };

    pub const fn square(side: u32) -> Self {
        Self {
            width: side,
            height: side,
        }
    }

    /// `resource` asking to be decoded at about this size. Only embedded (stored) files carry a
    /// hint; a path or URL is left alone, and so is one already sized.
    pub fn apply(self, resource: Resource) -> Resource {
        match resource {
            Resource::Embedded(path) if split_hint(&path).is_none() => {
                Resource::Embedded(format!("{path}#{}x{}", self.width, self.height).into())
            }
            other => other,
        }
    }

    /// The size, in device pixels, to shrink a `width` x `height` picture to for this box at
    /// `scale`: `None` when it is no bigger than that already (never upscaled). The picture keeps
    /// its shape and covers the box (times the margin), so it is never below its drawn size
    /// whether it is drawn contained (attachments) or cropped to fill (avatars, banners).
    pub fn target(self, width: u32, height: u32, scale: f32) -> Option<(u32, u32)> {
        if width == 0 || height == 0 || !scale.is_finite() || scale <= 0. {
            return None;
        }
        let factor = SHRINK_MARGIN * scale;
        let ratio = (self.width as f32 * factor / width as f32)
            .max(self.height as f32 * factor / height as f32);
        if ratio >= 1. {
            return None;
        }
        // Rounded up: never a pixel under the drawn size.
        let side = |side: u32| ((side as f32 * ratio).ceil() as u32).clamp(1, side);
        let (new_width, new_height) = (side(width), side(height));
        (new_width < width || new_height < height).then_some((new_width, new_height))
    }
}

/// A path's `#WxH` hint, and the path without it.
fn split_hint(path: &str) -> Option<(&str, SizeHint)> {
    let (base, hint) = path.rsplit_once('#')?;
    let (width, height) = hint.split_once('x')?;
    let parse = |side: &str| {
        side.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| side.parse::<u32>().ok())
            .flatten()
            .filter(|side| *side > 0)
    };
    Some((
        base,
        SizeHint {
            width: parse(width)?,
            height: parse(height)?,
        },
    ))
}

/// A sized resource's hint, and the resource GPUI loads (the path without it).
fn sized(resource: &Resource) -> Option<(Resource, SizeHint)> {
    let Resource::Embedded(path) = resource else {
        return None;
    };
    let (base, hint) = split_hint(path)?;
    Some((
        Resource::Embedded(SharedString::from(base.to_owned())),
        hint,
    ))
}

/// A still picture shrunk to `hint`'s box at `scale`, or the same picture when it is animated or
/// small enough already. Runs in the load, on GPUI's background executor.
fn shrink(image: Arc<RenderImage>, hint: SizeHint, scale: f32) -> Arc<RenderImage> {
    if image.frame_count() != 1 {
        return image;
    }
    let size = image.size(0);
    let (width, height) = (size.width.0.max(0) as u32, size.height.0.max(0) as u32);
    let Some((new_width, new_height)) = hint.target(width, height, scale) else {
        return image;
    };
    match shrink_frame(image.as_bytes(0), width, height, new_width, new_height) {
        Some(frame) => Arc::new(RenderImage::new(vec![frame])),
        None => image,
    }
}

/// One frame of 4-byte pixels (GPUI's BGRA: the resize treats each channel alike) resized.
fn shrink_frame(
    bytes: Option<&[u8]>,
    width: u32,
    height: u32,
    new_width: u32,
    new_height: u32,
) -> Option<image::Frame> {
    let view = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(width, height, bytes?)?;
    let small = image::imageops::resize(
        &view,
        new_width,
        new_height,
        image::imageops::FilterType::Triangle,
    );
    Some(image::Frame::new(small))
}

/// Decoded bytes held by every [`LruImageCache`] alive, for the rig's `expect image-cache` check.
static DECODED_BYTES: AtomicUsize = AtomicUsize::new(0);

/// What every image cache holds decoded right now, in bytes.
pub fn decoded_image_bytes() -> usize {
    DECODED_BYTES.load(Ordering::Relaxed)
}

#[derive(Clone)]
pub enum MediaRef {
    /// Already decoded, and not counted against the budget.
    Ready(Arc<RenderImage>),
    /// Loaded through the bounded cache, by whatever `AssetSource` or path this names.
    Resource(Resource),
    /// On its way: drawn as a placeholder until the source has it.
    Pending,
    /// This source has nothing for it, or won't decode it.
    Missing,
}

impl MediaRef {
    #[cfg(test)]
    fn resource(&self) -> Option<Resource> {
        match self {
            MediaRef::Resource(resource) => Some(resource.clone()),
            _ => None,
        }
    }

    /// The same picture, decoded at about `hint`'s size once it is a resource.
    pub fn sized(self, hint: SizeHint) -> Self {
        match self {
            MediaRef::Resource(resource) => MediaRef::Resource(hint.apply(resource)),
            other => other,
        }
    }
}

/// No images: every attachment stays a placeholder.
pub struct NoMedia;

impl MediaSource for NoMedia {
    fn attachment(&self, _: &AttachmentView) -> MediaRef {
        MediaRef::Missing
    }
    fn emoji(&self, _: &str) -> MediaRef {
        MediaRef::Missing
    }
    fn avatar(&self, _: &str) -> MediaRef {
        MediaRef::Missing
    }
}

#[derive(Clone)]
pub enum MediaState {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

/// A source and its two caches.
pub struct Media {
    pub source: Rc<dyn MediaSource>,
    pub images: Entity<LruImageCache>,
    pub small: Entity<LruImageCache>,
}

#[derive(Clone, Copy)]
pub enum CacheKind {
    Images,
    Small,
}

impl Media {
    pub fn new(source: Rc<dyn MediaSource>, cx: &mut App) -> Self {
        Self {
            source,
            images: LruImageCache::new(IMAGE_BUDGET_BYTES, cx),
            small: LruImageCache::new(SMALL_BUDGET_BYTES, cx),
        }
    }

    /// Where the image is now. Called while laying out a row, so when a load finishes the view that
    /// asked is notified and redraws.
    pub fn resolve(
        &self,
        media: MediaRef,
        kind: CacheKind,
        window: &mut Window,
        cx: &mut App,
    ) -> MediaState {
        match media {
            MediaRef::Ready(image) => MediaState::Ready(image),
            MediaRef::Pending => MediaState::Loading,
            MediaRef::Missing => MediaState::Failed,
            MediaRef::Resource(resource) => {
                let cache = match kind {
                    CacheKind::Images => &self.images,
                    CacheKind::Small => &self.small,
                };
                match cache.update(cx, |cache, cx| cache.load(&resource, window, cx)) {
                    None => MediaState::Loading,
                    Some(Ok(image)) => MediaState::Ready(image),
                    Some(Err(_)) => MediaState::Failed,
                }
            }
        }
    }
}

/// Which entries to drop, separate from GPUI so the policy can be tested. Least recently used first,
/// by a tick rather than a list, because `load` runs for every image in view on every frame and the
/// common case must not walk anything.
pub(crate) struct Ledger<K> {
    max_bytes: usize,
    bytes: usize,
    tick: u64,
    entries: HashMap<K, (u64, usize)>,
}

impl<K: Clone + Eq + Hash> Ledger<K> {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            bytes: 0,
            tick: 0,
            entries: HashMap::new(),
        }
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn touch(&mut self, key: &K) {
        self.tick += 1;
        match self.entries.get_mut(key) {
            Some(entry) => entry.0 = self.tick,
            None => {
                self.entries.insert(key.clone(), (self.tick, 0));
            }
        }
    }

    /// Records a decoded size, once.
    pub fn set_bytes(&mut self, key: &K, bytes: usize) {
        if let Some(entry) = self.entries.get_mut(key)
            && entry.1 == 0
        {
            entry.1 = bytes;
            self.bytes += bytes;
        }
    }

    /// The next entry to evict, if over budget, removed from the ledger.
    pub fn pop_victim(&mut self) -> Option<K> {
        let over = self.bytes > self.max_bytes || self.entries.len() > MAX_ENTRIES;
        if !over || self.entries.len() <= KEEP_NEWEST {
            return None;
        }
        let victim = self
            .entries
            .iter()
            .min_by_key(|(_, (tick, _))| *tick)
            .map(|(key, _)| key.clone())?;
        let (_, bytes) = self.entries.remove(&victim)?;
        self.bytes -= bytes;
        Some(victim)
    }
}

/// A bounded image cache. GPUI's `RetainAllImageCache` and the global asset cache never let go of a
/// decoded image or its atlas tile, so a long scroll grows without limit.
pub struct LruImageCache {
    ledger: Ledger<Resource>,
    items: HashMap<Resource, ImageCacheItem>,
    pub evicted: usize,
}

impl LruImageCache {
    pub fn new(max_bytes: usize, cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self {
            ledger: Ledger::new(max_bytes),
            items: HashMap::new(),
            evicted: 0,
        })
    }

    pub fn bytes(&self) -> usize {
        self.ledger.bytes()
    }
}

fn image_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .map(|frame| image.as_bytes(frame).map_or(0, <[u8]>::len))
        .sum()
}

impl ImageCache for LruImageCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let held = self.ledger.bytes();
        if !self.items.contains_key(resource) {
            let item = match sized(resource) {
                Some((source, hint)) => {
                    let scale = window.scale_factor();
                    let load = AssetLogger::<ImageAssetLoader>::load(source, cx);
                    ImageCacheItem::from_future(
                        async move { load.await.map(|image| shrink(image, hint, scale)) },
                        cx,
                    )
                }
                None => ImageCacheItem::new(resource, cx),
            };
            self.items.insert(resource.clone(), item);
        }
        self.ledger.touch(resource);
        let result = self.items.get(resource)?.use_image(window);
        if let Some(Ok(image)) = &result {
            self.ledger.set_bytes(resource, image_bytes(image));
        }
        while let Some(victim) = self.ledger.pop_victim() {
            self.evicted += 1;
            if let Some(item) = self.items.remove(&victim)
                && let Some(Ok(image)) = item.get()
            {
                cx.drop_image(image, Some(window));
            }
        }
        let now = self.ledger.bytes();
        if now >= held {
            DECODED_BYTES.fetch_add(now - held, Ordering::Relaxed);
        } else {
            DECODED_BYTES.fetch_sub(held - now, Ordering::Relaxed);
        }
        result
    }
}

impl Drop for LruImageCache {
    fn drop(&mut self) {
        DECODED_BYTES.fetch_sub(self.ledger.bytes(), Ordering::Relaxed);
    }
}

/// Gives freed image decodes back to the OS, in-process instead of `MALLOC_MMAP_THRESHOLD_=262144`
/// in the environment, which a desktop launcher wouldn't set.
///
/// T2's soak with the bounded cache alone reached 642 MB: the cache held 126 MB, and glibc kept the
/// rest in its arenas. Any allocation this big now gets its own mapping, returned on free. The
/// setting also turns off glibc's dynamic threshold, which is what lets the arenas fill up.
///
/// It also caps glibc at [`ARENA_MAX`] arenas. By default every thread that allocates gets its own,
/// up to eight per CPU, and each keeps what its thread freed: a 0.1.0 app that had been in a call
/// held 230 MB across 56 of them. A thread's arena is picked at its first allocation, so the app
/// calls this before it starts any (`semaphore-app`'s `main`), and the list's `init` again for rigs.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn tune_allocator() -> bool {
    const MMAP_THRESHOLD: i32 = 256 * 1024;
    // SAFETY: `mallopt` only changes allocator parameters. It's safe to call at any time on glibc,
    // which takes the arena lock itself.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD) == 1
            && libc::mallopt(libc::M_ARENA_MAX, ARENA_MAX) == 1
    }
}

/// Other allocators have no such setting, and T2 only measured glibc.
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn tune_allocator() -> bool {
    false
}

/// glibc arenas at most (`M_ARENA_MAX`). Four kept the list's decode throughput in the footprint
/// measurements and took 6 MB off a fresh session; the gain is in long ones.
pub const ARENA_MAX: i32 = 4;

/// Hands freed memory in every arena back to the OS (`malloc_trim(0)`): glibc only returns the top
/// of an arena by itself. For quiet moments (a call ended, the window hid, a minute idle): it walks
/// every arena under its lock, a few milliseconds. Returns whether anything was released.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn trim_allocator() -> bool {
    // SAFETY: `malloc_trim` takes each arena's lock itself and only releases free pages.
    unsafe { libc::malloc_trim(0) == 1 }
}

/// Other allocators return memory on their own terms.
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn trim_allocator() -> bool {
    false
}

/// A GIF asking for less than this means "as fast as you can", which browsers read as 100 ms. Same
/// here, so a badly encoded emoji can't drive the window at 60 fps.
const SHORTEST_FRAME: Duration = Duration::from_millis(20);
const DEFAULT_FRAME: Duration = Duration::from_millis(100);

fn frame_delay(image: &RenderImage, frame: usize) -> Duration {
    let (numer, denom) = image.delay(frame).numer_denom_ms();
    let delay = Duration::from_millis(u64::from(numer) / u64::from(denom.max(1)));
    if delay < SHORTEST_FRAME {
        DEFAULT_FRAME
    } else {
        delay
    }
}

/// Which frame an animation shows after running for `elapsed`, and for how much longer. `None` for a
/// still image. The clock is shared, so copies of an emoji stay in step.
pub fn animation_frame(image: &RenderImage, elapsed: Duration) -> Option<(usize, Duration)> {
    let frames = image.frame_count();
    if frames <= 1 {
        return None;
    }
    let total: Duration = (0..frames).map(|frame| frame_delay(image, frame)).sum();
    let mut left = Duration::from_nanos((elapsed.as_nanos() % total.as_nanos().max(1)) as u64);
    for frame in 0..frames {
        let delay = frame_delay(image, frame);
        if left < delay {
            return Some((frame, delay - left));
        }
        left -= delay;
    }
    Some((0, frame_delay(image, 0)))
}

/// Fits an image of `size` inside `bounds`, centred, keeping its shape.
pub fn contain(bounds: Bounds<Pixels>, size: Size<DevicePixels>) -> Bounds<Pixels> {
    let (width, height) = (size.width.0 as f32, size.height.0 as f32);
    if width <= 0. || height <= 0. {
        return bounds;
    }
    let scale = (f32::from(bounds.size.width) / width).min(f32::from(bounds.size.height) / height);
    let fitted = gpui_kit::size(px(width * scale), px(height * scale));
    Bounds::new(
        point(
            bounds.left() + (bounds.size.width - fitted.width) / 2.,
            bounds.top() + (bounds.size.height - fitted.height) / 2.,
        ),
        fitted,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` exports the `test` attribute, and the macro's own `#[test]` would resolve to it.
    use std::prelude::v1::test;

    #[test]
    fn the_ledger_evicts_oldest_first_down_to_the_budget() {
        let mut ledger = Ledger::new(100);
        for key in 0..20 {
            ledger.touch(&key);
            ledger.set_bytes(&key, 10);
        }
        // 200 bytes held against a budget of 100.
        ledger.touch(&0);
        let mut evicted = Vec::new();
        while let Some(victim) = ledger.pop_victim() {
            evicted.push(victim);
        }
        assert!(ledger.bytes() <= 100 || ledger.len() <= KEEP_NEWEST);
        assert_eq!(evicted.first(), Some(&1), "key 0 was used last");
        assert!(!evicted.contains(&0));
    }

    #[test]
    fn the_ledger_keeps_the_newest_entries_whatever_the_budget() {
        let mut ledger = Ledger::new(1);
        for key in 0..KEEP_NEWEST + 4 {
            ledger.touch(&key);
            ledger.set_bytes(&key, 10_000);
        }
        let mut count = 0;
        while ledger.pop_victim().is_some() {
            count += 1;
        }
        assert_eq!(count, 4);
        assert_eq!(ledger.len(), KEEP_NEWEST);
    }

    #[test]
    fn a_size_is_counted_once_and_entries_with_no_bytes_are_still_capped() {
        let mut ledger = Ledger::new(100);
        ledger.touch(&"a");
        ledger.set_bytes(&"a", 10);
        ledger.set_bytes(&"a", 10);
        assert_eq!(ledger.bytes(), 10);

        let mut ledger = Ledger::new(100);
        for key in 0..MAX_ENTRIES + 3 {
            ledger.touch(&key);
        }
        let mut count = 0;
        while ledger.pop_victim().is_some() {
            count += 1;
        }
        assert_eq!(count, 3);
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn the_allocator_accepts_the_setting() {
        assert!(tune_allocator());
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn a_trim_after_freeing_a_lot_releases_memory() {
        // Small blocks (under the mmap threshold) freed below a live one stay in the arena: glibc
        // only gives back the top by itself. A trim releases their pages.
        let blocks: Vec<Vec<u8>> = (0..4096).map(|i| vec![i as u8; 16 * 1024]).collect();
        let fence = vec![1u8; 1024];
        drop(blocks);
        assert!(trim_allocator(), "64 MiB freed in the middle of an arena");
        drop(fence);
    }

    #[test]
    fn contain_centres_and_keeps_the_shape() {
        let bounds = Bounds::new(point(px(10.), px(10.)), size(px(100.), px(100.)));
        let fitted = contain(bounds, size(DevicePixels(200), DevicePixels(100)));
        assert_eq!(fitted.size, size(px(100.), px(50.)));
        assert_eq!(fitted.origin, point(px(10.), px(35.)));
    }

    fn embedded(path: &str) -> Resource {
        Resource::Embedded(SharedString::from(path.to_owned()))
    }

    #[test]
    fn a_hint_rides_on_an_embedded_path_and_comes_off_again() {
        let sized_avatar = SizeHint::AVATAR.apply(embedded("semaphore-file/file/a1"));
        assert_eq!(sized_avatar, embedded("semaphore-file/file/a1#88x88"));
        assert_eq!(
            sized(&sized_avatar),
            Some((embedded("semaphore-file/file/a1"), SizeHint::AVATAR))
        );
        // Once only: a second hint doesn't stack.
        assert_eq!(SizeHint::EMOJI.apply(sized_avatar.clone()), sized_avatar);
        // Paths and URLs, which GPUI reads itself, are left alone.
        let uri = Resource::Uri(SharedUri::from("https://example.com/a.png#frag".to_owned()));
        assert_eq!(SizeHint::AVATAR.apply(uri.clone()), uri);
        assert_eq!(sized(&uri), None);
        assert_eq!(sized(&embedded("semaphore-file/file/a1")), None);
        assert_eq!(
            MediaRef::Resource(embedded("x"))
                .sized(SizeHint::ATTACHMENT)
                .resource(),
            Some(embedded("x#320x240"))
        );
    }

    #[test]
    fn only_a_well_formed_hint_is_read() {
        assert_eq!(
            split_hint("a#12x34"),
            Some((
                "a",
                SizeHint {
                    width: 12,
                    height: 34
                }
            ))
        );
        assert_eq!(split_hint("a#b#5x6").map(|(base, _)| base), Some("a#b"));
        for path in [
            "a", "a#", "a#12", "a#x34", "a#12x", "a#0x5", "a#+5x5", "a#5x-1", "a#5x5x5",
        ] {
            assert_eq!(split_hint(path), None, "{path}");
        }
    }

    #[test]
    fn the_target_covers_the_box_at_the_window_scale_with_a_margin() {
        // 88 x 1.25 = 110 at scale 1, 220 at scale 2.
        assert_eq!(SizeHint::AVATAR.target(2000, 2000, 1.), Some((110, 110)));
        assert_eq!(SizeHint::AVATAR.target(2000, 2000, 2.), Some((220, 220)));
        // Keeps the shape, covering the box: the short side meets it.
        assert_eq!(SizeHint::AVATAR.target(4000, 2000, 1.), Some((220, 110)));
        assert_eq!(
            SizeHint::ATTACHMENT.target(2000, 2000, 1.),
            Some((400, 400))
        );
        assert_eq!(
            SizeHint::ATTACHMENT.target(4000, 1000, 1.),
            Some((1200, 300))
        );
        // Rounded up, never under the drawn size: 1000 x (110 / 999) = 110.11.
        assert_eq!(SizeHint::AVATAR.target(999, 1000, 1.), Some((110, 111)));
        // Fractional scales round up too: 88 x 1.25 x 1.5 = 165.
        assert_eq!(SizeHint::AVATAR.target(1000, 1000, 1.5), Some((165, 165)));
    }

    #[test]
    fn a_picture_no_bigger_than_its_box_is_never_upscaled() {
        assert_eq!(SizeHint::AVATAR.target(110, 110, 1.), None);
        assert_eq!(SizeHint::AVATAR.target(64, 64, 1.), None);
        assert_eq!(SizeHint::AVATAR.target(200, 200, 2.), None);
        // A strip whose short side is under the box keeps its size.
        assert_eq!(SizeHint::ATTACHMENT.target(4000, 10, 1.), None);
        assert_eq!(SizeHint::AVATAR.target(0, 10, 1.), None);
        assert_eq!(SizeHint::AVATAR.target(1000, 1000, 0.), None);
        assert_eq!(SizeHint::AVATAR.target(1000, 1000, f32::NAN), None);
    }

    fn solid(width: u32, height: u32, pixel: [u8; 4]) -> image::Frame {
        image::Frame::new(image::RgbaImage::from_pixel(
            width,
            height,
            image::Rgba(pixel),
        ))
    }

    #[test]
    fn a_large_still_is_shrunk_keeping_its_pixels() {
        let big = Arc::new(RenderImage::new(vec![solid(1000, 500, [10, 20, 30, 255])]));
        let small = shrink(big, SizeHint::AVATAR, 1.);
        assert_eq!(small.frame_count(), 1);
        assert_eq!(small.size(0), size(DevicePixels(220), DevicePixels(110)));
        let bytes = small.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 220 * 110 * 4);
        // Channel for channel (BGRA stays BGRA): a flat colour stays that colour.
        let (pixels, rest) = bytes.as_chunks::<4>();
        assert!(rest.is_empty());
        assert!(pixels.iter().all(|pixel| *pixel == [10, 20, 30, 255]));
        assert_eq!(image_bytes(&small), 220 * 110 * 4);
    }

    #[test]
    fn small_and_animated_pictures_are_kept_as_they_are() {
        let little = Arc::new(RenderImage::new(vec![solid(50, 50, [1, 2, 3, 255])]));
        let kept = shrink(little.clone(), SizeHint::AVATAR, 2.);
        assert!(Arc::ptr_eq(&kept, &little));
        let animated = Arc::new(RenderImage::new(vec![
            solid(1000, 1000, [1, 2, 3, 255]),
            solid(1000, 1000, [4, 5, 6, 255]),
        ]));
        let kept = shrink(animated.clone(), SizeHint::AVATAR, 1.);
        assert!(Arc::ptr_eq(&kept, &animated));
    }

    #[test]
    fn a_frame_that_does_not_match_its_size_is_not_resized() {
        assert!(shrink_frame(Some(&[0; 12]), 2, 2, 1, 1).is_none());
        assert!(shrink_frame(None, 2, 2, 1, 1).is_none());
    }
}

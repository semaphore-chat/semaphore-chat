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
/// evict them. Decoded at about their drawn size ([`SizeHint::AVATAR`], [`SizeHint::EMOJI`]): an
/// avatar is 48 KB at scale 1, 190 KB at scale 2, whatever was uploaded. `AvatarImages` uses this
/// budget too and also holds banners, shrunk whole and capped at 8 MiB
/// (`MAX_SIZED_PIXELS`), so no one picture can push the cache over and evict what is on screen
/// (which reloads at once and redraws forever: W28 hung so while a banner could be 16 MB in a
/// 16 MiB cache). Not lowered: a banner and a screen of avatars at scale 2 come near 16 MiB.
/// A webhook's picture is asked with [`SizeHint::AVATAR_STILL`], so only its first frame is kept
/// when cached: the list draws it still, and an animation would otherwise hold every frame.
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
    /// The small picture of a file this client is uploading, as the composer drew it: the server
    /// has nothing to show until the upload lands. Named by the file's name and size.
    fn upload_preview(&self, _name: &str, _size_bytes: u64) -> Option<Arc<RenderImage>> {
        None
    }
    /// A video's server still, for a small preview.
    fn video_still(&self, _attachment: &AttachmentView) -> MediaRef {
        MediaRef::Missing
    }
    /// A custom emoji's name (without colons), for a reaction chip's label and tooltip; `None`
    /// when unknown.
    fn emoji_name(&self, _emoji_id: &str) -> Option<String> {
        None
    }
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

/// How a picture is drawn in its box, which decides how small it may be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Whole, inside the box (`ObjectFit::Contain`): attachments, emoji.
    Contain,
    /// Cropped to fill the box, centred (`ObjectFit::Cover`), in boxes no wider and no taller than
    /// the hint's. With `min_aspect`, every such box is at least that many times as wide as tall:
    /// rows of a taller picture beyond that never show anywhere, so they are cropped away before
    /// the shrink. Without, the whole picture is kept (only shrunk).
    Cover { min_aspect: Option<u32> },
}

/// The largest box a picture is drawn in, in logical pixels, and how it is drawn there. It rides
/// on its resource's path (`#WxH` to contain, `#WxHc` to cover, `#WxHcN` to cover cropped to N:1), so the size travels with the
/// request: one cache (`AvatarImages`) holds avatars and banners, each at about its own drawn
/// size. [`LruImageCache`] adds the window's scale to the key (`@S`), decodes the file as GPUI
/// always does, and shrinks a still picture bigger than needed before it is cached; the full-size
/// decode is dropped at once. GIFs and the viewer ask without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeHint {
    pub width: u32,
    pub height: u32,
    pub fit: Fit,
    /// Keep only the first frame of an animated picture before it is cached.
    pub first_frame: bool,
}

/// How much bigger than its drawn size a shrunk picture stays. GPUI then always scales it down a
/// little, never up: an image GPUI scales up can sample its atlas neighbour's edge (the fake
/// server's `png.rs`), and a little extra keeps a resized row or a fractional scale sharp.
const SHRINK_MARGIN: f32 = 1.25;

/// The most pixels a sized picture keeps: 8 MiB decoded, a quarter of the small cache, so one
/// picture can never push the cache over its budget and evict what is on screen. Banners (never
/// cropped) reach it at scale 2 unless they are wide; such a banner then draws a little scaled up.
const MAX_SIZED_PIXELS: f32 = (2 * 1024 * 1024) as f32;

/// What to do to a decoded picture: keep the `crop` (x, y, width, height), then resize it to
/// `size`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shrink {
    pub crop: (u32, u32, u32, u32),
    pub size: (u32, u32),
}

impl SizeHint {
    /// Avatars everywhere, drawn in squares: `Avatar` tops out at `AVATAR_XL` (64), the community
    /// settings picture is 88. One size for all of them, so a person's avatar is one entry
    /// whatever draws it.
    pub const AVATAR: Self = Self::cover(88, 88, Some(1));
    /// A webhook's picture in an avatar's box, drawn still: only its first frame is cached.
    pub const AVATAR_STILL: Self = Self {
        width: 88,
        height: 88,
        fit: Fit::Cover {
            min_aspect: Some(1),
        },
        first_frame: true,
    };
    /// Custom emoji: in text and reactions (about a line high) and the picker (24 at most).
    pub const EMOJI: Self = Self::contain(48, 48);
    /// An attachment in the list: fitted inside `IMAGE_MAX`.
    pub const ATTACHMENT: Self = Self::contain(
        semaphore_design::chat::IMAGE_MAX.width as u32,
        semaphore_design::chat::IMAGE_MAX.height as u32,
    );
    /// A profile or community banner, cropped to fill: at most the profile page's 900 px column
    /// and 200 tall. Not cropped: its box's shape depends on the column it is in (a page squeezed
    /// by docked panels can be narrower than any fixed ratio), so the whole picture is kept and
    /// [`MAX_SIZED_PIXELS`] bounds it; a square or tall banner on the page at scale 2 then draws a
    /// little scaled up.
    pub const BANNER: Self = Self::cover(900, 200, None);
    /// A banner behind a card in the left column (the community's header): the column's width, a
    /// line of content tall, and always over three times as wide as tall, so the rows it never
    /// shows aren't kept. The cache holds one for every community visited, and at
    /// [`Self::BANNER`]'s size each may be 8 MiB. On a phone-width window, where the card is wider,
    /// it draws scaled up, under the card's veil.
    pub const CARD_BACKDROP: Self = Self::cover(
        semaphore_design::lounge::LAYOUT_LEFT_COLUMN as u32,
        72,
        Some(3),
    );

    pub const fn contain(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            fit: Fit::Contain,
            first_frame: false,
        }
    }

    pub const fn cover(width: u32, height: u32, min_aspect: Option<u32>) -> Self {
        Self {
            width,
            height,
            fit: Fit::Cover { min_aspect },
            first_frame: false,
        }
    }

    /// `resource` asking to be decoded at about this size. Only embedded (stored) files carry a
    /// hint; a path or URL is left alone, and so is one already sized.
    pub fn apply(self, resource: Resource) -> Resource {
        match resource {
            Resource::Embedded(path) if split_hint(&path).is_none() => {
                let fit = match self.fit {
                    Fit::Contain => String::new(),
                    Fit::Cover { min_aspect: None } => "c".to_owned(),
                    Fit::Cover {
                        min_aspect: Some(min_aspect),
                    } => format!("c{min_aspect}"),
                };
                let first = if self.first_frame { "!" } else { "" };
                Resource::Embedded(
                    format!("{path}#{}x{}{fit}{first}", self.width, self.height).into(),
                )
            }
            other => other,
        }
    }

    /// What to do to a `width` x `height` picture for this box at `scale`: `None` to keep it as it
    /// is. Never upscaled, and never below its drawn size (rounded up, plus the margin) unless
    /// it would pass [`MAX_SIZED_PIXELS`]. Contained, it fits inside the box; covering, it covers
    /// the box, after the rows no box shows are cropped when the hint has a `min_aspect`.
    pub fn plan(self, width: u32, height: u32, scale: f32) -> Option<Shrink> {
        if width == 0 || height == 0 || !scale.is_finite() || scale <= 0. {
            return None;
        }
        let crop = match self.fit {
            Fit::Cover {
                min_aspect: Some(min_aspect),
            } if min_aspect > 0 => {
                let tallest = width.div_ceil(min_aspect);
                if height > tallest {
                    (0, (height - tallest) / 2, width, tallest)
                } else {
                    (0, 0, width, height)
                }
            }
            _ => (0, 0, width, height),
        };
        let (crop_width, crop_height) = (crop.2 as f32, crop.3 as f32);
        let factor = SHRINK_MARGIN * scale;
        let (across, down) = (
            self.width as f32 * factor / crop_width,
            self.height as f32 * factor / crop_height,
        );
        let mut ratio = match self.fit {
            Fit::Contain => across.min(down),
            Fit::Cover { .. } => across.max(down),
        }
        .min(1.);
        let pixels = crop_width * crop_height * ratio * ratio;
        if pixels > MAX_SIZED_PIXELS {
            ratio *= (MAX_SIZED_PIXELS / pixels).sqrt();
        }
        // Rounded up: never a pixel under the drawn size.
        let side = |side: u32| ((side as f32 * ratio).ceil() as u32).clamp(1, side);
        let size = (side(crop.2), side(crop.3));
        (crop != (0, 0, width, height) || size != (width, height)).then_some(Shrink { crop, size })
    }
}

/// A path's hint, the window scale the cache added (if it has), and the path without them.
fn split_hint(path: &str) -> Option<(&str, SizeHint, Option<f32>)> {
    let (base, hint) = path.rsplit_once('#')?;
    let (hint, scale) = match hint.split_once('@') {
        Some((hint, scale)) => {
            let scale = scale
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.')
                .then(|| scale.parse::<f32>().ok())
                .flatten()
                .filter(|scale| scale.is_finite() && *scale > 0.)?;
            (hint, Some(scale))
        }
        None => (hint, None),
    };
    let (width, rest) = hint.split_once('x')?;
    let (rest, first_frame) = match rest.strip_suffix('!') {
        Some(rest) => (rest, true),
        None => (rest, false),
    };
    let (height, fit) = match rest.split_once('c') {
        Some((height, min_aspect)) => (
            height,
            Fit::Cover {
                min_aspect: if min_aspect.is_empty() {
                    None
                } else {
                    Some(number(min_aspect)?)
                },
            },
        ),
        None => (rest, Fit::Contain),
    };
    Some((
        base,
        SizeHint {
            width: number(width)?,
            height: number(height)?,
            fit,
            first_frame,
        },
        scale,
    ))
}

/// A positive whole number of plain digits.
fn number(text: &str) -> Option<u32> {
    text.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| text.parse::<u32>().ok())
        .flatten()
        .filter(|number| *number > 0)
}

/// A sized resource's hint and scale, and the resource GPUI loads (the path without them).
fn sized(resource: &Resource) -> Option<(Resource, SizeHint, Option<f32>)> {
    let Resource::Embedded(path) = resource else {
        return None;
    };
    let (base, hint, scale) = split_hint(path)?;
    Some((
        Resource::Embedded(SharedString::from(base.to_owned())),
        hint,
        scale,
    ))
}

/// The cache's key for `resource` drawn at `scale`: a sized resource gets the scale, so a window on
/// a screen of another scale (or one moved there) decodes its own copy at the right size.
fn scaled_key(resource: &Resource, scale: f32) -> Resource {
    match (resource, sized(resource)) {
        (Resource::Embedded(path), Some((_, _, None))) => {
            Resource::Embedded(format!("{path}@{scale}").into())
        }
        _ => resource.clone(),
    }
}

/// The biggest picture the composer decodes for a preview; a larger file keeps the paperclip.
pub const PREVIEW_MAX_BYTES: u64 = 25 * 1024 * 1024;
/// The most pixels a preview may decode; beyond this the paperclip stays.
const PREVIEW_MAX_PIXELS: u64 = 50_000_000;
/// The decoder's allocation ceiling for one preview, with working-buffer headroom.
const PREVIEW_MAX_ALLOC: u64 = PREVIEW_MAX_PIXELS * 8;

/// A queued picture's preview: decoded once on the background executor and shrunk to cover a
/// `side_px` square at `scale`, so only the small copy is kept (GPUI's global cache would keep the
/// full-size decode of every photo). `None` when it can't be decoded or is over
/// [`PREVIEW_MAX_BYTES`] or [`PREVIEW_MAX_PIXELS`]. An animated picture gives its first frame.
pub fn thumbnail(
    source: &crate::composer::AttachmentSource,
    side_px: u32,
    scale: f32,
    cx: &mut App,
) -> Task<Option<Arc<RenderImage>>> {
    use crate::composer::AttachmentSource;
    let hint = SizeHint::cover(side_px, side_px, None);
    match source {
        AttachmentSource::Path(path) if !is_svg(path) => {
            let path = path.clone();
            cx.background_spawn(async move {
                let small =
                    std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= PREVIEW_MAX_BYTES);
                if !small {
                    return None;
                }
                let file = std::fs::File::open(&path).ok()?;
                let reader = image::ImageReader::new(std::io::BufReader::new(file))
                    .with_guessed_format()
                    .ok()?;
                let image = decode_raster_reader(reader).ok().flatten()?;
                Some(shrink(image, hint, scale))
            })
        }
        AttachmentSource::Path(path) => {
            let load = ImageAssetLoader::load(Resource::Path(path.as_path().into()), cx);
            let path = path.clone();
            cx.background_spawn(async move {
                let small =
                    std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= PREVIEW_MAX_BYTES);
                if !small {
                    return None;
                }
                let image = load.await.ok()?;
                Some(shrink(first_frame(image)?, hint, scale))
            })
        }
        AttachmentSource::Image(image) if image.format == ImageFormat::Svg => {
            let (image, renderer) = (image.clone(), cx.svg_renderer());
            cx.background_spawn(async move {
                if image.bytes.len() as u64 > PREVIEW_MAX_BYTES {
                    return None;
                }
                let image = image.to_image_data(renderer).ok()?;
                Some(shrink(first_frame(image)?, hint, scale))
            })
        }
        AttachmentSource::Image(image) => {
            let image = image.clone();
            cx.background_spawn(async move {
                if image.bytes.len() as u64 > PREVIEW_MAX_BYTES {
                    return None;
                }
                let format = raster_format(image.format)?;
                let reader = image::ImageReader::with_format(
                    std::io::Cursor::new(image.bytes.as_slice()),
                    format,
                );
                let image = decode_raster_reader(reader).ok().flatten()?;
                Some(shrink(image, hint, scale))
            })
        }
    }
}

fn is_svg(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
}

fn raster_format(format: ImageFormat) -> Option<image::ImageFormat> {
    Some(match format {
        ImageFormat::Png => image::ImageFormat::Png,
        ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ImageFormat::Webp => image::ImageFormat::WebP,
        ImageFormat::Gif => image::ImageFormat::Gif,
        ImageFormat::Bmp => image::ImageFormat::Bmp,
        ImageFormat::Tiff => image::ImageFormat::Tiff,
        ImageFormat::Ico => image::ImageFormat::Ico,
        ImageFormat::Pnm => image::ImageFormat::Pnm,
        ImageFormat::Svg => return None,
    })
}

/// Decodes the first frame of a raster picture after checking its pixel count, in BGRA with
/// straight alpha as `RenderImage` expects. `Ok(None)` means over [`PREVIEW_MAX_PIXELS`].
fn decode_raster_reader<R: std::io::BufRead + std::io::Seek>(
    mut reader: image::ImageReader<R>,
) -> image::ImageResult<Option<Arc<RenderImage>>> {
    use image::ImageDecoder as _;

    let mut limits = image::Limits::default();
    limits.max_alloc = Some(PREVIEW_MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width).saturating_mul(u64::from(height)) > PREVIEW_MAX_PIXELS {
        return Ok(None);
    }
    let orientation = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let mut rgba = image.into_rgba8();
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Some(Arc::new(RenderImage::new(vec![image::Frame::new(
        rgba,
    )]))))
}

/// `image` itself when it is still, else a picture of only its first frame (the others dropped).
fn first_frame(image: Arc<RenderImage>) -> Option<Arc<RenderImage>> {
    if image.frame_count() <= 1 {
        return Some(image);
    }
    let size = image.size(0);
    let bytes = image.as_bytes(0)?.to_vec();
    let frame = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(frame)])))
}

/// A picture shrunk for `hint`'s box at `scale`, or the same picture when it is animated and the
/// hint doesn't ask for one frame. Runs in the load, on GPUI's background executor.
fn shrink(image: Arc<RenderImage>, hint: SizeHint, scale: f32) -> Arc<RenderImage> {
    let image = if image.frame_count() == 1 {
        image
    } else if !hint.first_frame {
        return image;
    } else {
        // Before the cache holds it: a still is all this box draws.
        match first_frame(image.clone()) {
            Some(still) => still,
            None => return image,
        }
    };
    let size = image.size(0);
    let (width, height) = (size.width.0.max(0) as u32, size.height.0.max(0) as u32);
    let Some(plan) = hint.plan(width, height, scale) else {
        return image;
    };
    match shrink_frame(image.as_bytes(0), width, height, plan) {
        Some(frame) => Arc::new(RenderImage::new(vec![frame])),
        None => image,
    }
}

/// One frame of 4-byte pixels (GPUI's BGRA, straight alpha) cropped and resized. The resize is
/// done premultiplied, as `imageops::resize` assumes: on straight alpha a transparent pixel's
/// colour (often black) bleeds into its opaque neighbours, a dark fringe round every logo.
fn shrink_frame(
    bytes: Option<&[u8]>,
    width: u32,
    height: u32,
    plan: Shrink,
) -> Option<image::Frame> {
    let bytes = bytes?;
    let (x, y, crop_width, crop_height) = plan.crop;
    if bytes.len() != width as usize * height as usize * 4
        || x.checked_add(crop_width)? > width
        || y.checked_add(crop_height)? > height
    {
        return None;
    }
    let row = width as usize * 4;
    let (start, span) = (x as usize * 4, crop_width as usize * 4);
    let cropped: Vec<u8> = bytes
        .chunks_exact(row)
        .skip(y as usize)
        .take(crop_height as usize)
        .flat_map(|line| &line[start..start + span])
        .copied()
        .collect();
    let mut picture = image::RgbaImage::from_raw(crop_width, crop_height, cropped)?;
    if plan.size != (crop_width, crop_height) {
        premultiply(&mut picture);
        picture = image::imageops::resize(
            &picture,
            plan.size.0,
            plan.size.1,
            image::imageops::FilterType::Triangle,
        );
        unpremultiply(&mut picture);
    }
    Some(image::Frame::new(picture))
}

fn premultiply(picture: &mut image::RgbaImage) {
    for pixel in picture.pixels_mut() {
        let alpha = u32::from(pixel.0[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
}

fn unpremultiply(picture: &mut image::RgbaImage) {
    for pixel in picture.pixels_mut() {
        let alpha = u32::from(pixel.0[3]);
        for channel in &mut pixel.0[..3] {
            // Fully transparent: no colour to recover.
            *channel = (u32::from(*channel) * 255 + alpha / 2)
                .checked_div(alpha)
                .map_or(0, |value| value.min(255) as u8);
        }
    }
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
    /// Entries kept at most, and the newest never evicted: [`MAX_ENTRIES`] and [`KEEP_NEWEST`]
    /// unless a small cache (the picture viewer's) narrows both.
    max_entries: usize,
    keep: usize,
    bytes: usize,
    tick: u64,
    entries: HashMap<K, (u64, usize)>,
}

impl<K: Clone + Eq + Hash> Ledger<K> {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            max_entries: MAX_ENTRIES,
            keep: KEEP_NEWEST,
            bytes: 0,
            tick: 0,
            entries: HashMap::new(),
        }
    }

    /// A ledger that holds at most `max_entries`, whatever they weigh.
    pub fn with_entries(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            max_entries,
            keep: max_entries.min(KEEP_NEWEST),
            ..Self::new(max_bytes)
        }
    }

    /// Forgets every entry, keeping the limits.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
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

    /// Forgets one entry.
    pub fn remove(&mut self, key: &K) {
        if let Some((_, bytes)) = self.entries.remove(key) {
            self.bytes -= bytes;
        }
    }

    /// The next entry to evict, if over budget, removed from the ledger.
    pub fn pop_victim(&mut self) -> Option<K> {
        let over = self.bytes > self.max_bytes || self.entries.len() > self.max_entries;
        if !over || self.entries.len() <= self.keep {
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
    /// The zoom of the last load: its copies are shrunk for it (`drop_scaled`).
    ui_zoom: Option<f32>,
}

impl LruImageCache {
    pub fn new(max_bytes: usize, cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self {
            ledger: Ledger::new(max_bytes),
            items: HashMap::new(),
            evicted: 0,
            ui_zoom: None,
        })
    }

    /// A cache that keeps at most `max_entries` pictures, pending ones included (the viewer's).
    pub fn with_entries(max_bytes: usize, max_entries: usize, cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self {
            ledger: Ledger::with_entries(max_bytes, max_entries),
            items: HashMap::new(),
            evicted: 0,
            ui_zoom: None,
        })
    }

    pub fn bytes(&self) -> usize {
        self.ledger.bytes()
    }

    /// How many pictures it holds, decoded or on their way.
    pub fn entries(&self) -> usize {
        self.items.len()
    }

    /// What it holds or is loading, by key.
    #[cfg(test)]
    pub fn keys(&self) -> Vec<Resource> {
        self.items.keys().cloned().collect()
    }

    /// Lets go of every picture and its GPU copy (a closed viewer, a sign-out).
    pub fn release(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        DECODED_BYTES.fetch_sub(self.ledger.bytes(), Ordering::Relaxed);
        self.ledger.clear();
        for (_, item) in self.items.drain() {
            if let Some(Ok(image)) = item.get() {
                cx.drop_image(image, window.as_deref_mut());
            }
        }
    }

    /// Lets go of the copies shrunk for a scale, and their GPU copies: after a zoom they are
    /// never drawn again, and would hold the budget until it filled.
    fn drop_scaled(&mut self, window: &mut Window, cx: &mut App) {
        let held = self.ledger.bytes();
        let scaled: Vec<Resource> = self
            .items
            .keys()
            .filter(|resource| sized(resource).is_some_and(|(_, _, scale)| scale.is_some()))
            .cloned()
            .collect();
        for resource in scaled {
            self.ledger.remove(&resource);
            if let Some(item) = self.items.remove(&resource)
                && let Some(Ok(image)) = item.get()
            {
                cx.drop_image(image, Some(window));
            }
        }
        DECODED_BYTES.fetch_sub(held - self.ledger.bytes(), Ordering::Relaxed);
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
        // The window's zoom, not its scale factor: a cache is shared by windows on monitors of
        // different scales, which would empty it in turns.
        if crate::zoom::changed(&mut self.ui_zoom, window) {
            self.drop_scaled(window, cx);
        }
        let held = self.ledger.bytes();
        let key = scaled_key(resource, window.scale_factor());
        let resource = &key;
        if !self.items.contains_key(resource) {
            let item = match sized(resource) {
                Some((source, hint, scale)) => {
                    let scale = scale.unwrap_or_else(|| window.scale_factor());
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
    fn a_ledger_with_an_entry_cap_keeps_that_many_and_the_default_keeps_sixteen() {
        let mut small = Ledger::with_entries(usize::MAX, 2);
        for key in 0..5 {
            small.touch(&key);
        }
        let mut evicted = Vec::new();
        while let Some(victim) = small.pop_victim() {
            evicted.push(victim);
        }
        evicted.sort();
        assert_eq!(evicted, [0, 1, 2], "the newest two stay, pending or not");
        let mut list = Ledger::new(usize::MAX);
        for key in 0..KEEP_NEWEST {
            list.touch(&key);
        }
        assert_eq!(list.pop_victim(), None, "the list's rule is unchanged");
    }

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

    fn plan(crop: (u32, u32, u32, u32), size: (u32, u32)) -> Option<Shrink> {
        Some(Shrink { crop, size })
    }

    #[test]
    fn a_hint_rides_on_an_embedded_path_and_comes_off_again() {
        let avatar = SizeHint::AVATAR.apply(embedded("semaphore-file/file/a1"));
        assert_eq!(avatar, embedded("semaphore-file/file/a1#88x88c1"));
        assert_eq!(
            sized(&avatar),
            Some((embedded("semaphore-file/file/a1"), SizeHint::AVATAR, None))
        );
        let attachment = SizeHint::ATTACHMENT.apply(embedded("f"));
        assert_eq!(attachment, embedded("f#320x240"));
        assert_eq!(
            sized(&attachment),
            Some((embedded("f"), SizeHint::ATTACHMENT, None))
        );
        // Once only: a second hint doesn't stack.
        assert_eq!(SizeHint::EMOJI.apply(avatar.clone()), avatar);
        // Paths and URLs, which GPUI reads itself, are left alone.
        let uri = Resource::Uri(SharedUri::from("https://example.com/a.png#frag".to_owned()));
        assert_eq!(SizeHint::AVATAR.apply(uri.clone()), uri);
        assert_eq!(sized(&uri), None);
        assert_eq!(sized(&embedded("semaphore-file/file/a1")), None);
        assert_eq!(
            MediaRef::Resource(embedded("x"))
                .sized(SizeHint::BANNER)
                .resource(),
            Some(embedded("x#900x200c"))
        );
        let still = SizeHint::AVATAR_STILL.apply(embedded("hook"));
        assert_eq!(still, embedded("hook#88x88c1!"));
        assert_eq!(
            sized(&still),
            Some((embedded("hook"), SizeHint::AVATAR_STILL, None))
        );
    }

    #[test]
    fn the_cache_key_carries_the_window_scale() {
        let avatar = SizeHint::AVATAR.apply(embedded("a"));
        let at_one = scaled_key(&avatar, 1.);
        let at_two = scaled_key(&avatar, 2.);
        assert_eq!(at_one, embedded("a#88x88c1@1"));
        assert_eq!(at_two, embedded("a#88x88c1@2"));
        assert_ne!(at_one, at_two, "another scale is another entry");
        assert_eq!(
            sized(&scaled_key(&avatar, 1.5)),
            Some((embedded("a"), SizeHint::AVATAR, Some(1.5)))
        );
        // Added once, and only to sized resources.
        assert_eq!(scaled_key(&at_two, 1.), at_two);
        assert_eq!(scaled_key(&embedded("a"), 2.), embedded("a"));
    }

    #[test]
    fn only_a_well_formed_hint_is_read() {
        assert_eq!(
            split_hint("a#12x34"),
            Some(("a", SizeHint::contain(12, 34), None))
        );
        assert_eq!(
            split_hint("a#12x34c3@2"),
            Some(("a", SizeHint::cover(12, 34, Some(3)), Some(2.)))
        );
        assert_eq!(
            split_hint("a#12x34c"),
            Some(("a", SizeHint::cover(12, 34, None), None))
        );
        assert_eq!(split_hint("a#b#5x6").map(|(base, ..)| base), Some("a#b"));
        for path in [
            "a",
            "a#",
            "a#12",
            "a#x34",
            "a#12x",
            "a#0x5",
            "a#+5x5",
            "a#5x-1",
            "a#5x5x5",
            "a#5x5cc",
            "a#5x5c0",
            "a#5x5@",
            "a#5x5@0",
            "a#5x5@-1",
            "a#5x5@inf",
            "a#5x5@nan",
        ] {
            assert_eq!(split_hint(path), None, "{path}");
        }
    }

    #[test]
    fn a_covering_picture_covers_the_box_at_the_window_scale_with_a_margin() {
        // 88 x 1.25 = 110 at scale 1, 220 at scale 2.
        assert_eq!(
            SizeHint::AVATAR.plan(2000, 2000, 1.),
            plan((0, 0, 2000, 2000), (110, 110))
        );
        assert_eq!(
            SizeHint::AVATAR.plan(2000, 2000, 2.),
            plan((0, 0, 2000, 2000), (220, 220))
        );
        // Wider than the box: the short side meets it.
        assert_eq!(
            SizeHint::AVATAR.plan(4000, 2000, 1.),
            plan((0, 0, 4000, 2000), (220, 110))
        );
        // Rounded up, never under the drawn size: 1001 x 0.11 = 110.11.
        assert_eq!(
            SizeHint::AVATAR.plan(1001, 1000, 1.),
            plan((0, 0, 1001, 1000), (111, 110))
        );
        // Fractional scales round up too: 88 x 1.25 x 1.5 = 165.
        assert_eq!(
            SizeHint::AVATAR.plan(1000, 1000, 1.5),
            plan((0, 0, 1000, 1000), (165, 165))
        );
    }

    #[test]
    fn a_covering_picture_loses_the_rows_no_box_shows() {
        // A portrait avatar in a square: only the middle square ever shows.
        assert_eq!(
            SizeHint::AVATAR.plan(1000, 3000, 1.),
            plan((0, 1000, 1000, 1000), (110, 110))
        );
        // Banners are never cropped (their box can be any shape): covering 900 x 200 x 2.5 at
        // scale 2 a phone photo would be 2250 x 3000, so the pixel cap shrinks it, whole.
        for (width, height) in [(3024, 4032), (2000, 2000), (2000, 8000), (3000, 9000)] {
            let banner = SizeHint::BANNER.plan(width, height, 2.).unwrap();
            assert_eq!(banner.crop, (0, 0, width, height), "{width}x{height}");
            let (w, h) = banner.size;
            assert!(
                (w as f32) * (h as f32) <= MAX_SIZED_PIXELS * 1.01,
                "{width}x{height} -> {w}x{h}"
            );
            let (shape, kept) = (width as f32 / height as f32, w as f32 / h as f32);
            assert!(
                (kept / shape - 1.).abs() < 0.01,
                "{width}x{height} -> {w}x{h}"
            );
        }
        // A wide one under the cap covers the box: 2250 x 500, rounded up.
        assert_eq!(
            SizeHint::BANNER.plan(4500, 1500, 2.),
            plan((0, 0, 4500, 1500), (2250, 750))
        );
    }

    #[test]
    fn a_cards_backdrop_keeps_only_what_the_card_shows() {
        // The card's width x 1.25 at scale 2 is 720; rows past 3:1 are cropped away.
        for (width, height) in [(3000, 1000), (3024, 4032), (2000, 2000)] {
            let kept = SizeHint::CARD_BACKDROP.plan(width, height, 2.).unwrap();
            let (w, h) = kept.size;
            assert!(
                (720..=721).contains(&w) && (240..=241).contains(&h),
                "{width}x{height} -> {w}x{h}"
            );
        }
    }

    #[test]
    fn a_contained_picture_fits_inside_the_box() {
        // 320 x 240 x 1.25 = 400 x 300.
        assert_eq!(
            SizeHint::ATTACHMENT.plan(2000, 2000, 1.),
            plan((0, 0, 2000, 2000), (300, 300))
        );
        assert_eq!(
            SizeHint::ATTACHMENT.plan(4000, 1000, 1.),
            plan((0, 0, 4000, 1000), (400, 100))
        );
        // A tall strip: 12 x 240 drawn, so about 15 x 300 kept, not 400 x 8000.
        assert_eq!(
            SizeHint::ATTACHMENT.plan(1000, 20000, 1.),
            plan((0, 0, 1000, 20000), (15, 300))
        );
        assert_eq!(
            SizeHint::ATTACHMENT.plan(2000, 2000, 2.),
            plan((0, 0, 2000, 2000), (600, 600))
        );
    }

    #[test]
    fn a_picture_no_bigger_than_its_box_is_kept() {
        assert_eq!(SizeHint::AVATAR.plan(110, 110, 1.), None);
        assert_eq!(SizeHint::AVATAR.plan(64, 64, 1.), None);
        assert_eq!(SizeHint::AVATAR.plan(200, 200, 2.), None);
        assert_eq!(SizeHint::ATTACHMENT.plan(400, 10, 1.), None);
        assert_eq!(SizeHint::ATTACHMENT.plan(300, 300, 1.), None);
        // A small tall avatar is cropped but never upscaled.
        assert_eq!(
            SizeHint::AVATAR.plan(50, 100, 1.),
            plan((0, 25, 50, 50), (50, 50))
        );
        assert_eq!(SizeHint::AVATAR.plan(0, 10, 1.), None);
        assert_eq!(SizeHint::AVATAR.plan(1000, 1000, 0.), None);
        assert_eq!(SizeHint::AVATAR.plan(1000, 1000, f32::NAN), None);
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
    fn a_transparent_edge_keeps_its_colour() {
        // White on the left, transparent black on the right, as exporters often store
        // transparency. Shrunk straight, the edge would come out grey.
        let mut picture = image::RgbaImage::from_pixel(200, 100, image::Rgba([0, 0, 0, 0]));
        for (x, _, pixel) in picture.enumerate_pixels_mut() {
            if x < 100 {
                *pixel = image::Rgba([255, 255, 255, 255]);
            }
        }
        let bytes = picture.into_raw();
        let frame = shrink_frame(
            Some(&bytes),
            200,
            100,
            Shrink {
                crop: (0, 0, 200, 100),
                size: (20, 10),
            },
        )
        .unwrap();
        let mut partial = 0;
        for pixel in frame.buffer().pixels() {
            let [b, g, r, a] = pixel.0;
            if a > 0 {
                assert!(
                    r >= 250 && g >= 250 && b >= 250,
                    "{:?} is not white",
                    pixel.0
                );
            }
            if a > 0 && a < 255 {
                partial += 1;
            }
        }
        assert!(partial > 0, "the edge is partly transparent");
    }

    #[test]
    fn an_animated_webhook_picture_is_cached_as_its_first_frame() {
        let first = solid(50, 50, [1, 2, 3, 255]);
        let animated = Arc::new(RenderImage::new(vec![
            solid(50, 50, [1, 2, 3, 255]),
            solid(50, 50, [4, 5, 6, 255]),
        ]));
        let still = shrink(animated.clone(), SizeHint::AVATAR_STILL, 1.);
        assert_eq!(still.frame_count(), 1);
        assert_eq!(still.size(0), animated.size(0));
        assert_eq!(still.as_bytes(0), Some(first.buffer().as_raw().as_slice()));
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
    fn a_frame_that_does_not_match_its_plan_is_not_resized() {
        let whole = Shrink {
            crop: (0, 0, 2, 2),
            size: (1, 1),
        };
        assert!(shrink_frame(Some(&[0; 12]), 2, 2, whole).is_none());
        assert!(shrink_frame(None, 2, 2, whole).is_none());
        let outside = Shrink {
            crop: (1, 1, 2, 2),
            size: (1, 1),
        };
        assert!(shrink_frame(Some(&[0; 16]), 2, 2, outside).is_none());
    }

    fn decode_bytes(bytes: &[u8], format: image::ImageFormat) -> Option<Arc<RenderImage>> {
        decode_raster_reader(image::ImageReader::with_format(
            std::io::Cursor::new(bytes),
            format,
        ))
        .expect("decoder")
    }

    fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(data);
        let mut crc = !0u32;
        for byte in kind.iter().chain(data) {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        out.extend((!crc).to_be_bytes());
        out
    }

    fn huge_png_header(width: u32, height: u32) -> Vec<u8> {
        let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut ihdr = Vec::new();
        ihdr.extend(width.to_be_bytes());
        ihdr.extend(height.to_be_bytes());
        ihdr.extend([8, 6, 0, 0, 0]);
        out.extend(png_chunk(b"IHDR", &ihdr));
        out.extend(png_chunk(
            b"IDAT",
            &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x01],
        ));
        out.extend(png_chunk(b"IEND", &[]));
        out
    }

    #[test]
    fn a_picture_over_the_pixel_cap_is_rejected_before_decoding() {
        // 20,000 x 3,000 is 60 million pixels: over PREVIEW_MAX_PIXELS, and a valid header only.
        let bytes = huge_png_header(20_000, 3_000);
        let reader =
            image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
        assert!(
            matches!(decode_raster_reader(reader), Ok(None)),
            "rejected before decoding"
        );
    }

    #[test]
    fn a_rotated_exif_jpeg_comes_out_upright() {
        let bytes = include_bytes!(
            "../../../../third_party/vendor/gpui-pre/examples/image/exif-orientation-rotate-180.jpg"
        );
        let image = decode_bytes(bytes, image::ImageFormat::Jpeg).expect("decoded");
        assert_eq!(image.size(0), size(DevicePixels(16), DevicePixels(32)));
        let bytes = image.as_bytes(0).unwrap();
        assert_eq!(&bytes[..4], &[255, 255, 255, 255]);
        assert_eq!(&bytes[(16 * 32 - 1) * 4..], &[0, 0, 0, 255]);
    }

    #[test]
    fn red_stays_red_and_blue_stays_blue() {
        let png = |pixel: [u8; 4]| {
            let mut bytes = Vec::new();
            let mut cursor = std::io::Cursor::new(&mut bytes);
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(2, 2, image::Rgba(pixel)))
                .write_to(&mut cursor, image::ImageFormat::Png)
                .unwrap();
            bytes
        };
        // RenderImage is BGRA: red and blue keep their channels in the right order.
        let red = decode_bytes(&png([255, 0, 0, 255]), image::ImageFormat::Png).unwrap();
        assert_eq!(&red.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
        let blue = decode_bytes(&png([0, 0, 255, 255]), image::ImageFormat::Png).unwrap();
        assert_eq!(&blue.as_bytes(0).unwrap()[..4], &[255, 0, 0, 255]);
    }
}

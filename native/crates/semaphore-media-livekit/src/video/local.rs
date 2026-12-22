//! Sending video: a capture source's frames, scaled to what is sent, into a `NativeVideoSource`,
//! with a copy sized to our own preview tile.
//!
//! A source is anything that hands over frames on its own thread: libwebrtc's screen capturers and
//! camera module (`video::platform`), or `testing::FakeVideoSource`. No LiveKit type appears in
//! the source API, so a test or a rig can bring its own.

use crate::{ShownAt, VideoFrameRef, VideoSink};
use livekit::webrtc::native::yuv_helper;
use livekit::webrtc::video_frame::{I420Buffer, VideoBuffer as _, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::VideoResolution;
use livekit::webrtc::video_source::native::NativeVideoSource;
use semaphore_core::model::ScreenShareRequest;
use std::any::Any;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One frame from a source, borrowed for the length of the call.
pub enum SourceFrame<'a> {
    /// B, G, R, A bytes (libyuv's "ARGB"), rows `stride` bytes apart: what screens give.
    Bgra {
        width: u32,
        height: u32,
        stride: u32,
        data: &'a [u8],
    },
    /// Planar 4:2:0: what cameras give once libwebrtc has converted them.
    I420 {
        width: u32,
        height: u32,
        y: &'a [u8],
        stride_y: u32,
        u: &'a [u8],
        stride_u: u32,
        v: &'a [u8],
        stride_v: u32,
    },
}

impl SourceFrame<'_> {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Self::Bgra { width, height, .. } | Self::I420 { width, height, .. } => {
                (*width, *height)
            }
        }
    }
}

/// Called on the source's thread for every frame.
pub type OnFrame = Box<dyn FnMut(SourceFrame<'_>) + Send>;
/// Why a source stopped on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The user closed the system's picker before anything was shared: not a failure.
    Cancelled,
    /// It went away (a window closed, a camera unplugged), and why.
    Lost(String),
}

impl std::fmt::Display for Ended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ended::Cancelled => f.write_str("the picker was closed"),
            Ended::Lost(why) => f.write_str(why),
        }
    }
}

/// The source stopped on its own (a window closed, a camera unplugged, its picker closed).
pub type OnEnded = Box<dyn FnOnce(Ended) + Send>;

/// A running capture. Dropping it stops the source.
pub struct Capturing {
    _keep: Box<dyn Any + Send>,
}

impl Capturing {
    pub fn new(keep: impl Any + Send) -> Self {
        Self {
            _keep: Box::new(keep),
        }
    }
}

pub trait VideoCaptureSource: Send {
    /// Starts it. Frames may take a while to come: a system picker is open until the user picks.
    fn start(self: Box<Self>, on_frame: OnFrame, on_ended: OnEnded) -> Result<Capturing, String>;
}

/// Where the engine gets its cameras and screens.
pub trait VideoSources: Send + Sync {
    /// The camera with this unique id, or the first one.
    fn camera(&self, device: Option<&str>) -> Result<Box<dyn VideoCaptureSource>, String>;
    fn screen(&self, request: &ScreenShareRequest) -> Result<Box<dyn VideoCaptureSource>, String>;
    /// Cameras for a settings list: unique id and name.
    fn cameras(&self) -> Vec<(String, String)> {
        Vec::new()
    }
}

/// None: every start fails, saying so.
pub struct NoVideoSources;

impl VideoSources for NoVideoSources {
    fn camera(&self, _device: Option<&str>) -> Result<Box<dyn VideoCaptureSource>, String> {
        Err("no camera support in this build".into())
    }
    fn screen(&self, _request: &ScreenShareRequest) -> Result<Box<dyn VideoCaptureSource>, String> {
        Err("no screen capture in this build".into())
    }
}

/// The preview's width when its tile's size isn't known, and the narrowest it is scaled to.
const PREVIEW_MAX_WIDTH: u32 = 640;
const PREVIEW_INTERVAL: Duration = Duration::from_millis(1000 / 15);
const PREVIEW_FOCUSED_INTERVAL: Duration = Duration::from_millis(1000 / 30);
/// A 30 fps source's frames can come a little early; don't drop them down to 15.
const PREVIEW_JITTER: Duration = Duration::from_millis(5);

/// The NV12 picture our own tile draws: up to 15 a second, 30 while focused, sized to the tile.
/// Shared by a published camera or screen (under the publication's sid) and the settings page's
/// camera test (under `CAMERA_TEST_TRACK_SID`), so both reach a tile the same way.
pub(crate) struct PreviewFrame {
    last: Option<Instant>,
    y: Vec<u8>,
    uv: Vec<u8>,
}

impl PreviewFrame {
    pub(crate) fn new() -> Self {
        Self {
            last: None,
            y: Vec::new(),
            uv: Vec::new(),
        }
    }

    /// Whether a frame now would be sent rather than dropped: a caller that converts its frames
    /// first (the camera test) skips the work for frames `send` would drop.
    pub(crate) fn due(&self) -> bool {
        self.due_at(Instant::now())
    }

    pub(crate) fn due_at(&self, now: Instant) -> bool {
        self.last
            .is_none_or(|last| now.saturating_duration_since(last) >= preview_interval(None))
    }

    /// Sends `buffer` to `sink` as `sid`, scaled and converted to NV12. False when the frame came
    /// too soon after the last one, or nothing shows `sid` (`VideoSink::wants`), and was dropped.
    /// `buffer` is only read; `scale` wants it `&mut`.
    pub(crate) fn send(
        &mut self,
        sink: &dyn VideoSink,
        sid: &str,
        buffer: &mut I420Buffer,
    ) -> bool {
        self.send_at(sink, sid, buffer, Instant::now())
    }

    pub(crate) fn send_at(
        &mut self,
        sink: &dyn VideoSink,
        sid: &str,
        buffer: &mut I420Buffer,
        now: Instant,
    ) -> bool {
        // Nothing shows it (the call view closed, the window hidden): don't make it.
        if !sink.wants(sid) {
            return false;
        }
        let shown = sink.shown_at(sid);
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < preview_interval(shown))
        {
            return false;
        }
        self.last = Some(now);
        let (width, height) = preview_size(buffer.width(), buffer.height(), shown);
        let scaled;
        let small: &I420Buffer = if (width, height) == (buffer.width(), buffer.height()) {
            buffer
        } else {
            scaled = buffer.scale(width as i32, height as i32);
            &scaled
        };
        let (y, u, v) = small.data();
        let (stride_y, stride_u, stride_v) = small.strides();
        let uv_stride = width.div_ceil(2) * 2;
        self.y.resize((width * height) as usize, 0);
        self.uv.resize((uv_stride * height.div_ceil(2)) as usize, 0);
        yuv_helper::i420_to_nv12(
            y,
            stride_y,
            u,
            stride_u,
            v,
            stride_v,
            &mut self.y,
            width,
            &mut self.uv,
            uv_stride,
            width as i32,
            height as i32,
        );
        sink.on_frame(
            sid,
            &VideoFrameRef {
                width,
                height,
                y: &self.y,
                y_stride: width,
                uv: &self.uv,
                uv_stride,
            },
        );
        true
    }
}

/// Turns frames into what is sent, at `target` (even, never larger than the frame).
pub(crate) struct FramePipeline {
    target: (u32, u32),
    source: NativeVideoSource,
    preview: Option<Arc<dyn VideoSink>>,
    /// Our publication's sid once published: the preview goes to the sink under it.
    sid: Arc<Mutex<Option<String>>>,
    epoch: Instant,
    preview_picture: PreviewFrame,
}

impl FramePipeline {
    pub(crate) fn new(
        target: (u32, u32),
        is_screencast: bool,
        preview: Option<Arc<dyn VideoSink>>,
        sid: Arc<Mutex<Option<String>>>,
    ) -> Self {
        let source = NativeVideoSource::new(
            VideoResolution {
                width: target.0,
                height: target.1,
            },
            is_screencast,
        );
        Self {
            target,
            source,
            preview,
            sid,
            epoch: Instant::now(),
            preview_picture: PreviewFrame::new(),
        }
    }

    pub(crate) fn source(&self) -> NativeVideoSource {
        self.source.clone()
    }

    pub(crate) fn push(&mut self, frame: SourceFrame<'_>) {
        let Some(buffer) = to_i420(&frame, self.target) else {
            return;
        };
        let mut frame = VideoFrame {
            rotation: VideoRotation::VideoRotation0,
            timestamp_us: self.epoch.elapsed().as_micros() as i64,
            frame_metadata: None,
            buffer,
        };
        // The others first: a large preview takes a while to make, and must not delay the frame
        // or shift its timestamp.
        self.source.capture_frame(&frame);
        self.preview(&mut frame.buffer);
    }

    fn preview(&mut self, buffer: &mut I420Buffer) {
        let Some(sink) = &self.preview else {
            return;
        };
        let Some(sid) = self.sid.lock().unwrap_or_else(|p| p.into_inner()).clone() else {
            return;
        };
        self.preview_picture.send(sink.as_ref(), &sid, buffer);
    }
}

/// How long after the last preview frame the next is due.
fn preview_interval(shown: Option<ShownAt>) -> Duration {
    let interval = if shown.is_some_and(|shown| shown.focused) {
        PREVIEW_FOCUSED_INTERVAL
    } else {
        PREVIEW_INTERVAL
    };
    interval.saturating_sub(PREVIEW_JITTER)
}

/// The preview's size: scaled to the tile (`shown`), never larger than the frame and never narrower
/// than `PREVIEW_MAX_WIDTH` (or the frame), same shape, even. The main view is drawn whole inside
/// its tile, any other may be cropped to fill it, so the one fits the tile and the other covers it.
pub(crate) fn preview_size(width: u32, height: u32, shown: Option<ShownAt>) -> (u32, u32) {
    if width < 2 || height < 2 {
        return (width, height);
    }
    let (w, h) = (width as u64, height as u64);
    let tile_width = shown.map_or(0, |shown| {
        let by_width = shown.width_px as u64;
        let by_height = (shown.height_px as u64 * w).div_ceil(h);
        if shown.focused {
            by_width.min(by_height)
        } else {
            by_width.max(by_height)
        }
    });
    // Rounded up, so the picture is never stretched to reach the tile's edge.
    let target_w = tile_width.max(PREVIEW_MAX_WIDTH as u64).next_multiple_of(2);
    if target_w >= w {
        return (width, height);
    }
    let target_h = (h * target_w).div_ceil(w).next_multiple_of(2).min(h);
    (target_w as u32, target_h as u32)
}

fn copy_planes(
    dst: &mut I420Buffer,
    y: (&[u8], u32),
    u: (&[u8], u32),
    v: (&[u8], u32),
    width: u32,
    height: u32,
) {
    let (dst_stride_y, dst_stride_u, dst_stride_v) = dst.strides();
    let (dst_y, dst_u, dst_v) = dst.data_mut();
    let (chroma_w, chroma_h) = (width.div_ceil(2), height.div_ceil(2));
    copy_plane(dst_y, dst_stride_y, y.0, y.1, width, height);
    copy_plane(dst_u, dst_stride_u, u.0, u.1, chroma_w, chroma_h);
    copy_plane(dst_v, dst_stride_v, v.0, v.1, chroma_w, chroma_h);
}

fn copy_plane(dst: &mut [u8], dst_stride: u32, src: &[u8], src_stride: u32, w: u32, h: u32) {
    for row in 0..h as usize {
        let from = row * src_stride as usize;
        let to = row * dst_stride as usize;
        dst[to..to + w as usize].copy_from_slice(&src[from..from + w as usize]);
    }
}

/// The frame as I420 at `target`. `None` for a frame too small to hold its own size (a source
/// bug), which is dropped rather than crashing the capture thread.
pub(crate) fn to_i420(frame: &SourceFrame<'_>, target: (u32, u32)) -> Option<I420Buffer> {
    let (width, height) = frame.size();
    if width < 2 || height < 2 {
        return None;
    }
    let mut full = I420Buffer::new(width, height);
    match *frame {
        SourceFrame::Bgra {
            stride, data: bgra, ..
        } => {
            if stride < width * 4 || bgra.len() < (stride * (height - 1) + width * 4) as usize {
                return None;
            }
            let (stride_y, stride_u, stride_v) = full.strides();
            let (y, u, v) = full.data_mut();
            yuv_helper::argb_to_i420(
                bgra,
                stride,
                y,
                stride_y,
                u,
                stride_u,
                v,
                stride_v,
                width as i32,
                height as i32,
            );
        }
        SourceFrame::I420 {
            y,
            stride_y,
            u,
            stride_u,
            v,
            stride_v,
            ..
        } => {
            let (chroma_w, chroma_h) = (width.div_ceil(2), height.div_ceil(2));
            let fits = |plane: &[u8], stride: u32, w: u32, h: u32| {
                stride >= w && plane.len() >= (stride * (h - 1) + w) as usize
            };
            if !fits(y, stride_y, width, height)
                || !fits(u, stride_u, chroma_w, chroma_h)
                || !fits(v, stride_v, chroma_w, chroma_h)
            {
                return None;
            }
            copy_planes(
                &mut full,
                (y, stride_y),
                (u, stride_u),
                (v, stride_v),
                width,
                height,
            );
        }
    }
    if target == (width, height) || target.0 == 0 || target.1 == 0 {
        Some(full)
    } else {
        Some(full.scale(target.0 as i32, target.1 as i32))
    }
}

/// Livekit's permission sources: `true` when the room lets us publish this source.
pub(crate) fn may_publish(
    permission: Option<&livekit_protocol::ParticipantPermission>,
    source: livekit_protocol::TrackSource,
) -> bool {
    match permission {
        // Before the server has said, LiveKit's default is "everything": the join itself said
        // nothing else. A token can't grant less than this without a permission object.
        None => true,
        Some(permission) => {
            permission.can_publish
                && (permission.can_publish_sources.is_empty()
                    || permission.can_publish_sources.contains(&(source as i32)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use livekit_protocol::{ParticipantPermission, TrackSource};

    fn bgra(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
        pixel.repeat((width * height) as usize)
    }

    #[test]
    fn a_white_screen_becomes_white_i420_at_its_size() {
        let data = bgra(64, 32, [255, 255, 255, 255]);
        let frame = SourceFrame::Bgra {
            width: 64,
            height: 32,
            stride: 64 * 4,
            data: &data,
        };
        let out = to_i420(&frame, (64, 32)).unwrap();
        assert_eq!((out.width(), out.height()), (64, 32));
        let (y, u, v) = out.data();
        // BT.601 limited range: white is Y 235, U and V 128.
        assert!(y.iter().all(|&value| value >= 234), "{:?}", &y[..4]);
        assert!(u.iter().chain(v).all(|&value| (127..=129).contains(&value)));
    }

    #[test]
    fn a_preview_frame_is_due_first_and_not_again_until_its_interval() {
        struct Counting(std::sync::atomic::AtomicU32);
        impl VideoSink for Counting {
            fn on_frame(&self, _: &str, _: &crate::VideoFrameRef<'_>) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            fn on_track_ended(&self, _: &str) {}
        }
        let sink = Counting(Default::default());
        let mut preview = PreviewFrame::new();
        assert!(preview.due());
        let mut buffer = I420Buffer::new(64, 36);
        assert!(preview.send(&sink, "sid", &mut buffer));
        // Right after a send, `due` says what `send` would do: drop it.
        assert!(!preview.due());
        assert!(!preview.send(&sink, "sid", &mut buffer));
        assert_eq!(sink.0.load(std::sync::atomic::Ordering::Relaxed), 1);
        preview.last = Some(Instant::now() - PREVIEW_INTERVAL);
        assert!(preview.due());
    }

    #[test]
    fn a_preview_nothing_shows_is_not_made() {
        struct Shown(std::sync::atomic::AtomicBool, std::sync::atomic::AtomicU32);
        impl VideoSink for Shown {
            fn on_frame(&self, _: &str, _: &crate::VideoFrameRef<'_>) {
                self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            fn on_track_ended(&self, _: &str) {}
            fn wants(&self, _: &str) -> bool {
                self.0.load(std::sync::atomic::Ordering::Relaxed)
            }
        }
        let sink = Shown(Default::default(), Default::default());
        let mut preview = PreviewFrame::new();
        let mut buffer = I420Buffer::new(64, 36);
        assert!(
            !preview.send(&sink, "sid", &mut buffer),
            "no tile asked for it"
        );
        assert_eq!(sink.1.load(std::sync::atomic::Ordering::Relaxed), 0);
        // Skipping one doesn't hold back the next once a tile shows it.
        assert!(preview.due());
        sink.0.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(preview.send(&sink, "sid", &mut buffer));
        assert_eq!(sink.1.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[test]
    fn a_frame_is_scaled_to_the_target() {
        let data = bgra(128, 64, [0, 0, 255, 255]);
        let frame = SourceFrame::Bgra {
            width: 128,
            height: 64,
            stride: 128 * 4,
            data: &data,
        };
        let out = to_i420(&frame, (64, 32)).unwrap();
        assert_eq!((out.width(), out.height()), (64, 32));
    }

    #[test]
    fn padded_i420_rows_are_read_by_stride() {
        let (width, height) = (8, 4);
        let y = [16u8; 16 * 4];
        let uv = [128u8; 8 * 2];
        let frame = SourceFrame::I420 {
            width,
            height,
            y: &y,
            stride_y: 16,
            u: &uv,
            stride_u: 8,
            v: &uv,
            stride_v: 8,
        };
        let out = to_i420(&frame, (width, height)).unwrap();
        assert!(out.data().0.iter().all(|&value| value == 16));
    }

    #[test]
    fn a_short_buffer_is_dropped_not_read_past() {
        let data = vec![0u8; 10];
        let frame = SourceFrame::Bgra {
            width: 64,
            height: 32,
            stride: 256,
            data: &data,
        };
        assert!(to_i420(&frame, (64, 32)).is_none());
    }

    #[test]
    fn the_preview_size_follows_the_tile() {
        let tile = |width_px, height_px, focused| {
            Some(ShownAt {
                width_px,
                height_px,
                focused,
            })
        };
        // Unknown tile: at most 640 wide, as before.
        assert_eq!(preview_size(1920, 1080, None), (640, 360));
        assert_eq!(preview_size(640, 480, None), (640, 480));
        assert_eq!(preview_size(3440, 1440, None), (640, 268));
        // A small tile still gets at least 640 wide.
        assert_eq!(preview_size(2560, 1440, tile(320, 180, false)), (640, 360));
        // A tile fitted by the frame's own size, and a larger tile that can't enlarge it.
        assert_eq!(
            preview_size(2560, 1440, tile(1280, 720, false)),
            (1280, 720)
        );
        assert_eq!(
            preview_size(2560, 1440, tile(2560, 1440, false)),
            (2560, 1440)
        );
        assert_eq!(
            preview_size(2560, 1440, tile(3840, 2160, true)),
            (2560, 1440)
        );
        // Covers the tile and keeps its shape.
        let (width, height) = preview_size(3440, 1440, tile(1920, 1080, false));
        assert!(width >= 1920 && height >= 1080);
        assert_eq!(width * 1440, height * 3440);
        assert_eq!((width, height), (2580, 1080));
        // An odd tile gets a pixel more, not less.
        assert_eq!(
            preview_size(2560, 1440, tile(1279, 719, false)),
            (1280, 720)
        );
        // The main view is drawn whole: only what fits is made.
        assert_eq!(
            preview_size(5120, 1440, tile(2560, 1440, true)),
            (2560, 720)
        );
        assert_eq!(
            preview_size(5120, 1440, tile(2560, 1440, false)),
            (5120, 1440)
        );
        // A small frame is never enlarged.
        assert_eq!(preview_size(320, 180, tile(1280, 720, true)), (320, 180));
        // A 0x0 tile is like an unknown one; a 0x0 frame is left alone.
        assert_eq!(preview_size(1920, 1080, tile(0, 0, false)), (640, 360));
        assert_eq!(preview_size(0, 0, tile(1280, 720, false)), (0, 0));
    }

    struct ShownSink {
        shown: Mutex<Option<ShownAt>>,
        frames: std::sync::atomic::AtomicU32,
    }

    impl VideoSink for ShownSink {
        fn on_frame(&self, _: &str, _: &crate::VideoFrameRef<'_>) {
            self.frames
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        fn on_track_ended(&self, _: &str) {}
        fn shown_at(&self, _: &str) -> Option<ShownAt> {
            *self.shown.lock().unwrap_or_else(|p| p.into_inner())
        }
    }

    #[test]
    fn a_focused_preview_runs_at_30_fps_and_an_unfocused_one_at_15() {
        let sink = ShownSink {
            shown: Mutex::new(Some(ShownAt {
                width_px: 640,
                height_px: 360,
                focused: false,
            })),
            frames: Default::default(),
        };
        let mut buffer = I420Buffer::new(64, 36);
        let start = Instant::now();
        let mut preview = PreviewFrame::new();
        // Unfocused: 33 ms apart is too soon, 67 ms is due.
        assert!(preview.send_at(&sink, "sid", &mut buffer, start));
        assert!(!preview.send_at(&sink, "sid", &mut buffer, start + Duration::from_millis(33)));
        assert!(preview.send_at(&sink, "sid", &mut buffer, start + Duration::from_millis(67)));
        // Focused: 33 ms is enough even a little early, 16 ms is not.
        *sink.shown.lock().unwrap() = Some(ShownAt {
            width_px: 640,
            height_px: 360,
            focused: true,
        });
        let start = start + Duration::from_secs(1);
        let mut preview = PreviewFrame::new();
        assert!(preview.send_at(&sink, "sid", &mut buffer, start));
        assert!(!preview.send_at(&sink, "sid", &mut buffer, start + Duration::from_millis(16)));
        assert!(preview.send_at(&sink, "sid", &mut buffer, start + Duration::from_millis(30)));
        assert!(preview.send_at(&sink, "sid", &mut buffer, start + Duration::from_millis(63)));
        // A 60 fps source gives about 30.
        let mut preview = PreviewFrame::new();
        let mut sent = 0;
        for frame in 0..61u64 {
            if preview.send_at(
                &sink,
                "sid",
                &mut buffer,
                start + Duration::from_millis(frame * 16),
            ) {
                sent += 1;
            }
        }
        assert!((28..=32).contains(&sent), "{sent} frames");
    }

    #[test]
    fn the_preview_follows_a_tile_from_small_to_full_and_back() {
        let (width, height) = (1280u32, 720u32);
        let mut buffer = I420Buffer::new(width, height);
        {
            let (y, u, v) = buffer.data_mut();
            for (i, value) in y.iter_mut().enumerate() {
                *value = (i % 251) as u8;
            }
            for value in u.iter_mut() {
                *value = 0x40;
            }
            for value in v.iter_mut() {
                *value = 0x80;
            }
        }
        type CapturedFrame = (u32, u32, Vec<u8>, Vec<u8>);
        struct Captured {
            frames: Mutex<Vec<CapturedFrame>>,
            shown: Mutex<Option<ShownAt>>,
        }
        impl VideoSink for Captured {
            fn on_frame(&self, _: &str, frame: &crate::VideoFrameRef<'_>) {
                self.frames.lock().unwrap().push((
                    frame.width,
                    frame.height,
                    frame.y.to_vec(),
                    frame.uv.to_vec(),
                ));
            }
            fn on_track_ended(&self, _: &str) {}
            fn shown_at(&self, _: &str) -> Option<ShownAt> {
                *self.shown.lock().unwrap()
            }
        }
        let sink = Captured {
            frames: Mutex::new(Vec::new()),
            shown: Mutex::new(Some(ShownAt {
                width_px: 320,
                height_px: 180,
                focused: false,
            })),
        };
        let small = ShownAt {
            width_px: 320,
            height_px: 180,
            focused: false,
        };
        let large = ShownAt {
            width_px: 1280,
            height_px: 720,
            focused: false,
        };
        let mut preview = PreviewFrame::new();
        let start = Instant::now();
        let step = Duration::from_millis(100);
        assert!(preview.send_at(&sink, "sid", &mut buffer, start));
        *sink.shown.lock().unwrap() = Some(large);
        assert!(preview.send_at(&sink, "sid", &mut buffer, start + step));
        *sink.shown.lock().unwrap() = Some(small);
        assert!(preview.send_at(&sink, "sid", &mut buffer, start + step * 2));
        let frames = sink.frames.lock().unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!((frames[0].0, frames[0].1), (640, 360));
        assert_eq!((frames[1].0, frames[1].1), (width, height));
        assert_eq!((frames[2].0, frames[2].1), (640, 360));
        // The full-size frame's pixels are the buffer's own, not a resampled copy.
        let (_, _, y, uv) = &frames[1];
        let (src_y, src_u, src_v) = buffer.data();
        let (stride_y, _, _) = buffer.strides();
        for row in 0..height as usize {
            assert_eq!(
                &y[row * width as usize..(row + 1) * width as usize],
                &src_y[row * stride_y as usize..row * stride_y as usize + width as usize],
                "row {row}"
            );
        }
        let (u_value, v_value) = (src_u[0], src_v[0]);
        assert_eq!(uv.len(), (width * height / 2) as usize);
        assert!(uv.as_chunks::<2>().0.iter().all(|pair| {
            (pair[0] == u_value && pair[1] == v_value) || (pair[0] == v_value && pair[1] == u_value)
        }));
        assert_eq!(uv.iter().filter(|&&b| b == u_value).count(), uv.len() / 2);
        assert_eq!(uv.iter().filter(|&&b| b == v_value).count(), uv.len() / 2);
    }

    #[test]
    fn permissions_follow_livekits_rules() {
        let grant = |can_publish, sources: &[TrackSource]| ParticipantPermission {
            can_publish,
            can_publish_sources: sources.iter().map(|s| *s as i32).collect(),
            ..Default::default()
        };
        // An empty list means every source.
        assert!(may_publish(Some(&grant(true, &[])), TrackSource::Camera));
        assert!(!may_publish(Some(&grant(false, &[])), TrackSource::Camera));
        let mic_only = grant(true, &[TrackSource::Microphone]);
        assert!(!may_publish(Some(&mic_only), TrackSource::Camera));
        assert!(!may_publish(Some(&mic_only), TrackSource::ScreenShare));
        let share = grant(
            true,
            &[TrackSource::ScreenShare, TrackSource::ScreenShareAudio],
        );
        assert!(may_publish(Some(&share), TrackSource::ScreenShare));
        assert!(!may_publish(Some(&share), TrackSource::Camera));
    }
}

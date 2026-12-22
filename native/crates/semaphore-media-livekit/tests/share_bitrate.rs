//! A screen share's bitrate ramps up to what its layers may send (#1156), through a real SFU and
//! real libwebrtc.
//!
//!   OPENH264=1 NVENC=1 native/crates/semaphore-media-livekit/proof/test-video.sh
//!
//! Without a maximum on the publisher connection, libwebrtc never probed above 5 Mbps, so a
//! high-resolution share whose encoders sent less than their targets kept an estimate of about
//! 1.5x what it sent: a 3440x1440@60 share's top layer stayed near 2 Mbps and macroblocked. The
//! engine now caps the publisher at `PUBLISHER_MAX_BITRATE_BPS`, which lifts that ceiling.
//!
//! The content is screen-like: a static "desktop" with a moving window of noise (a video playing).
//! The 1080p tests keep that window tiny, so their encoders send less than their targets, which is
//! what left the estimate stuck; all three tests fail without the cap.
//!
//! - NVENC at 3440x1440@60, through the engine, started 10 s after joining as in the app and
//!   watched by a viewer (dynacast pauses unwatched layers): the top layer sends over 10 Mbps
//!   within 15 s. Needs an NVIDIA GPU (`--gpus all`); skips without one
//!   unless `SEMAPHORE_NVENC_REQUIRED=1`.
//! - Any H.264 encoder (OpenH264 in the image) at 1080p60, through the engine:
//!   `availableOutgoingBitrate` passes 8 Mbps within 15 s.
//! - The SDK option is applied again to a full reconnect's new publisher connection: the same
//!   1080p60 share passes 8 Mbps before and after one.
//!
//! Needs `LK_URL`; the OpenH264 tests also take `SEMAPHORE_OPENH264_PATH` and skip without it,
//! unless `SEMAPHORE_OPENH264_REQUIRED=1`.

#[path = "../examples/common/token.rs"]
mod token;

use livekit::options::TrackPublishOptions;
use livekit::rtc_engine::SimulateScenario;
use livekit::track::{LocalTrack, LocalVideoTrack};
use livekit::webrtc::native::nvenc;
use livekit::webrtc::prelude::{RtcVideoSource, VideoResolution};
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use livekit::webrtc::stats::RtcStats;
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::{Room, RoomEvent, RoomOptions};
use semaphore_core::model::{ScreenShareRequest, ShareResolution, ShareVideoCodec};
use semaphore_core::platform::MediaEngine;
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::publish::{PUBLISHER_MAX_BITRATE_BPS, ScreenSharePublish};
use semaphore_media_livekit::{
    Capturing, EngineOptions, LiveKitEngine, OnEnded, OnFrame, SourceFrame, VideoCaptureSource,
    VideoDemand, VideoSources, openh264,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long a share may take to reach its rate.
const RAMP: Duration = Duration::from_secs(15);
/// The same for the 1080p60 test, whose share sends less than its estimate (#1284): libwebrtc
/// then probes on a 5 s timer that starts when sending drops below it, and the estimate can keep
/// climbing on its own until about 14 s, so the jump that passes comes at about 20 s.
const RAMP_PROBE_TIMER: Duration = Duration::from_secs(30);
/// How many 1 s samples in a row the reconnect test wants above 8 Mbps.
const HELD_SAMPLES: u32 = 3;

macro_rules! server {
    () => {{
        let Ok(url) = std::env::var("LK_URL") else {
            eprintln!("SKIPPED: no LK_URL");
            return;
        };
        url
    }};
}

/// `LK_URL` and the pinned OpenH264, loaded.
macro_rules! openh264_server {
    () => {{
        let url = server!();
        let Some(path) = std::env::var_os(openh264::PATH_ENV).filter(|p| !p.is_empty()) else {
            assert!(
                std::env::var("SEMAPHORE_OPENH264_REQUIRED").as_deref() != Ok("1"),
                "{} is not set, and SEMAPHORE_OPENH264_REQUIRED=1",
                openh264::PATH_ENV
            );
            eprintln!("SKIPPED: {} is not set", openh264::PATH_ENV);
            return;
        };
        openh264::load(std::path::Path::new(&path)).expect("load the pinned OpenH264");
        url
    }};
}

fn room_name(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!("bitrate-{test}-{nanos}")
}

fn mbps(bps: f64) -> f64 {
    bps / 1_000_000.0
}

/// A screen-like picture: a static desktop of glyphs, with a `window` of noise that moves 8 px a
/// frame. The noise comes from a pool made once and is copied from a different offset each row and
/// frame, so it never repeats and is cheap to make at 60 fps even in a debug build.
struct ScreenPicture {
    width: u32,
    height: u32,
    window: (u32, u32),
    buffer: I420Buffer,
    pool: Vec<u8>,
    seed: u64,
    index: u32,
}

impl ScreenPicture {
    fn new(width: u32, height: u32, window: (u32, u32)) -> Self {
        let mut buffer = I420Buffer::new(width, height);
        let (stride_y, _, _) = buffer.strides();
        let (y, u, v) = buffer.data_mut();
        for row in 0..height as usize {
            for column in 0..width as usize {
                let glyph = ((column / 7) * 31 + (row / 12) * 17) % 5 == 0
                    && row % 12 < 9
                    && column % 7 < 5;
                y[row * stride_y as usize + column] = if glyph { 30 } else { 220 };
            }
        }
        u.fill(128);
        v.fill(128);
        let mut picture = Self {
            width,
            height,
            window,
            buffer,
            pool: vec![0; (width * height) as usize * 2],
            seed: 0x9E37_79B9_7F4A_7C15,
            index: 0,
        };
        let mut pool = std::mem::take(&mut picture.pool);
        for chunk in pool.chunks_mut(8) {
            let bytes = picture.random().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        picture.pool = pool;
        picture
    }

    fn random(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    /// The next frame's buffer.
    fn next(&mut self) -> &I420Buffer {
        let (window_width, window_height) = self.window;
        let travel = (self.width - window_width) as usize;
        let left = (self.index as usize * 8) % travel.max(1);
        let top = ((self.height - window_height) / 2) as usize;
        let span = (self.width * self.height) as usize;
        let (stride_y, _, _) = self.buffer.strides();
        for row in top..top + window_height as usize {
            let offset = (self.random() as usize) % span;
            let start = row * stride_y as usize + left;
            let (y, _, _) = self.buffer.data_mut();
            y[start..start + window_width as usize]
                .copy_from_slice(&self.pool[offset..offset + window_width as usize]);
        }
        self.index += 1;
        &self.buffer
    }
}

/// Calls `frame` `fps` times a second on its own thread until `running` turns false.
fn paced(fps: u32, running: Arc<AtomicBool>, mut frame: impl FnMut(u32) + Send + 'static) {
    std::thread::spawn(move || {
        let period = Duration::from_secs_f64(1.0 / f64::from(fps));
        let mut next = Instant::now();
        let mut index = 0;
        while running.load(Ordering::Relaxed) {
            frame(index);
            index += 1;
            // Pacing a capture clock.
            next += period;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else {
                next = now;
            }
        }
    });
}

/// Screens of `size` showing [`ScreenPicture`] at the requested frame rate; no cameras.
struct ScreenLikeSources {
    size: (u32, u32),
    window: (u32, u32),
}

struct ScreenLikeSource {
    size: (u32, u32),
    window: (u32, u32),
    fps: u32,
}

struct Running(Arc<AtomicBool>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

impl VideoCaptureSource for ScreenLikeSource {
    fn start(
        self: Box<Self>,
        mut on_frame: OnFrame,
        on_ended: OnEnded,
    ) -> Result<Capturing, String> {
        let running = Arc::new(AtomicBool::new(true));
        let (width, height) = self.size;
        let mut picture = ScreenPicture::new(width, height, self.window);
        paced(self.fps, running.clone(), move |_| {
            let buffer = picture.next();
            let (stride_y, stride_u, stride_v) = buffer.strides();
            let (y, u, v) = buffer.data();
            on_frame(SourceFrame::I420 {
                width,
                height,
                y,
                stride_y,
                u,
                stride_u,
                v,
                stride_v,
            });
        });
        // A screen that never ends on its own.
        std::mem::forget(on_ended);
        Ok(Capturing::new(Running(running)))
    }
}

impl VideoSources for ScreenLikeSources {
    fn camera(&self, _device: Option<&str>) -> Result<Box<dyn VideoCaptureSource>, String> {
        Err("no camera here".into())
    }

    fn screen(&self, request: &ScreenShareRequest) -> Result<Box<dyn VideoCaptureSource>, String> {
        Ok(Box::new(ScreenLikeSource {
            size: self.size,
            window: self.window,
            fps: request.fps,
        }))
    }
}

/// Joins `room` as `identity` with a virtual mic, as the app does before anyone shares.
async fn join(
    url: &str,
    room: &str,
    identity: &str,
    size: (u32, u32),
    window: (u32, u32),
) -> LiveKitEngine {
    let engine = LiveKitEngine::new(EngineOptions {
        audio_io: Arc::new(VirtualIo::new()),
        video_sources: Arc::new(ScreenLikeSources { size, window }),
        ..EngineOptions::default()
    });
    let token = token::dev_token(room, identity, identity);
    engine
        .connect(url.to_owned(), token, 1)
        .await
        .expect("joins");
    engine
}

/// A viewer in `room` watching the sharer's screen at its top layer, as a focused tile does. The
/// engine publishes with dynacast, so layers nobody watches are paused: a share needs a viewer.
async fn watch_share(url: &str, room: &str) -> LiveKitEngine {
    let viewer = join(url, room, "viewer", (2, 2), (2, 2)).await;
    let deadline = Instant::now() + Duration::from_secs(20);
    let sid = loop {
        let sid = viewer
            .snapshot()
            .voice
            .participants
            .into_iter()
            .find(|person| person.identity == "sharer")
            .and_then(|person| person.screen_share)
            .map(|share| share.track_sid);
        if let Some(sid) = sid {
            break sid;
        }
        assert!(Instant::now() < deadline, "the viewer never saw the share");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    viewer.set_video_demands(vec![VideoDemand {
        track_sid: sid,
        width_px: 1920,
        height_px: 1080,
        focused: true,
    }]);
    viewer
}

fn native_share() -> ScreenShareRequest {
    ScreenShareRequest {
        source_id: Some("screen:1".into()),
        resolution: ShareResolution::Native,
        fps: 60,
        audio: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_nvenc_share_at_3440x1440_60_sends_its_top_layer_above_10_mbps() {
    let url = server!();
    if !nvenc::probe().available {
        assert!(
            std::env::var("SEMAPHORE_NVENC_REQUIRED").as_deref() != Ok("1"),
            "no NVENC, and SEMAPHORE_NVENC_REQUIRED=1"
        );
        eprintln!("SKIPPED: no NVENC on this machine");
        return;
    }
    let room = room_name("nvenc");
    let engine = join(&url, &room, "sharer", (3440, 1440), (1280, 720)).await;
    // The app's publisher connection has carried the mic for a while before a share starts, so
    // its first probes never saw video.
    tokio::time::sleep(Duration::from_secs(10)).await;
    engine
        .start_screen_share(native_share())
        .await
        .expect("the share starts");
    let started = Instant::now();
    let viewer = watch_share(&url, &room).await;

    let mut last: Option<(Instant, u64)> = None;
    let mut best = 0.0f64;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(
            started.elapsed() < RAMP,
            "the top layer never passed 10 Mbps within {RAMP:?} (best {:.1} Mbps)",
            mbps(best)
        );
        let stats = engine.share_send_stats().await.expect("share stats");
        let Some(top) = stats.layers.iter().max_by_key(|layer| layer.width) else {
            continue;
        };
        let now = Instant::now();
        let rate = last.map(|(at, bytes)| {
            top.bytes_sent.saturating_sub(bytes) as f64 * 8.0 / (now - at).as_secs_f64()
        });
        last = Some((now, top.bytes_sent));
        eprintln!(
            "t={:>4.1}s top {}x{} target={:.1} Mbps sent={} Mbps estimate={:.1} Mbps ({})",
            started.elapsed().as_secs_f64(),
            top.width,
            top.height,
            mbps(top.target_bps),
            rate.map_or("?".into(), |rate| format!("{:.1}", mbps(rate))),
            mbps(stats.available_outgoing_bps),
            top.encoder,
        );
        assert!(
            top.encoder.contains("NVIDIA"),
            "the share should be on NVENC, not {}",
            top.encoder
        );
        if let Some(rate) = rate {
            best = best.max(rate);
            if (top.width, top.height) == (3440, 1440) && rate > 10_000_000.0 {
                break;
            }
        }
    }
    engine.stop_screen_share().await;
    viewer.disconnect().await;
    engine.disconnect().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_1080p60_share_gets_an_estimate_above_8_mbps() {
    let url = openh264_server!();
    let room = room_name("1080p");
    // Mostly static, so the encoders send less than their targets: without the cap the estimate
    // stays near 1.5x what they send.
    let engine = join(&url, &room, "sharer", (1920, 1080), (64, 64)).await;
    tokio::time::sleep(Duration::from_secs(10)).await;
    engine
        .start_screen_share(native_share())
        .await
        .expect("the share starts");
    let started = Instant::now();
    let viewer = watch_share(&url, &room).await;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let stats = engine.share_send_stats().await.expect("share stats");
        let encoder = stats
            .layers
            .first()
            .map(|layer| layer.encoder.clone())
            .unwrap_or_default();
        eprintln!(
            "t={:>4.1}s estimate={:.1} Mbps targets={:?} ({encoder})",
            started.elapsed().as_secs_f64(),
            mbps(stats.available_outgoing_bps),
            stats
                .layers
                .iter()
                .map(|layer| format!("{}:{:.1}", layer.rid, mbps(layer.target_bps)))
                .collect::<Vec<_>>(),
        );
        if stats.available_outgoing_bps > 8_000_000.0 {
            break;
        }
        assert!(
            started.elapsed() < RAMP_PROBE_TIMER,
            "the estimate never passed 8 Mbps within {RAMP_PROBE_TIMER:?}"
        );
    }
    engine.stop_screen_share().await;
    viewer.disconnect().await;
    engine.disconnect().await;
}

/// The publisher's estimate, from its selected (or best) candidate pair.
async fn estimate(room: &Room) -> f64 {
    room.get_stats()
        .await
        .expect("publisher stats")
        .publisher_stats
        .iter()
        .filter_map(|stat| match stat {
            RtcStats::CandidatePair(pair) => Some(pair.candidate_pair.available_outgoing_bitrate),
            _ => None,
        })
        .fold(0.0, f64::max)
}

/// Waits up to [`RAMP`] for the estimate to stay above 8 Mbps for [`HELD_SAMPLES`] samples.
async fn ramps(room: &Room, what: &str) {
    let started = Instant::now();
    let mut above = 0;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let estimate = estimate(room).await;
        eprintln!(
            "{what}: t={:>4.1}s estimate={:.1} Mbps",
            started.elapsed().as_secs_f64(),
            mbps(estimate)
        );
        // Several samples in a row, not one: a new connection starts from the SDK's
        // x-google-start-bitrate hint (0.9x the layers' sum, ~20 Mbps here) until the first probe
        // result replaces it, so one early sample can pass without a cap on the connection.
        above = if estimate > 8_000_000.0 { above + 1 } else { 0 };
        if above >= HELD_SAMPLES {
            return;
        }
        assert!(
            started.elapsed() < RAMP,
            "{what}: the estimate never stayed above 8 Mbps for {HELD_SAMPLES} samples in a row \
             within {RAMP:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_publisher_cap_comes_back_after_a_full_reconnect() {
    let url = openh264_server!();
    let room_name = room_name("reconnect");
    let token = token::dev_token(&room_name, "sharer", "Sharer");
    let mut options = RoomOptions::default();
    options.auto_subscribe = false;
    options.publisher_max_bitrate_bps = Some(PUBLISHER_MAX_BITRATE_BPS);
    let (room, mut events) = Room::connect(&url, &token, options)
        .await
        .expect("connects");

    let (width, height) = (1920, 1080);
    let source = NativeVideoSource::new(VideoResolution { width, height }, true);
    let track =
        LocalVideoTrack::create_video_track("screen", RtcVideoSource::Native(source.clone()));
    let publish: TrackPublishOptions = ScreenSharePublish::new(width, height, 60)
        .track_publish_options_for(ShareVideoCodec::H264, VideoEncoderBackend::Auto);
    room.local_participant()
        .publish_track(LocalTrack::Video(track.clone()), publish)
        .await
        .expect("publishes");
    let running = Arc::new(AtomicBool::new(true));
    // Mostly static, so the encoders send less than their targets: without the cap the estimate
    // stays near 1.5x what they send.
    let mut picture = ScreenPicture::new(width, height, (64, 64));
    paced(60, running.clone(), move |index| {
        let frame = VideoFrame {
            rotation: VideoRotation::VideoRotation0,
            timestamp_us: i64::from(index) * 16_667,
            frame_metadata: None,
            buffer: picture.next(),
        };
        source.capture_frame(&frame);
    });

    ramps(&room, "before").await;
    let before = track.sid();
    room.simulate_scenario(SimulateScenario::FullReconnect)
        .await
        .expect("full reconnect");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let event = tokio::time::timeout_at(deadline.into(), events.recv())
            .await
            .expect("reconnects within 30 s")
            .expect("room events");
        if matches!(event, RoomEvent::Reconnected) {
            break;
        }
    }
    // The share is published again, under a new sid, on the new connection.
    let deadline = Instant::now() + Duration::from_secs(20);
    while track.sid() == before {
        assert!(Instant::now() < deadline, "the share was never republished");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    ramps(&room, "after a full reconnect").await;

    running.store(false, Ordering::Relaxed);
    room.close().await.expect("closes");
}

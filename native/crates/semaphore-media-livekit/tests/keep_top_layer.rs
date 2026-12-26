//! A recorded screen share against a real SFU with dynacast and nobody watching (our livekit and
//! webrtc-sys patches): with `set_keep_top_layer` the encoder tap goes on getting the top layer at
//! full size, also after a renegotiation and a full reconnect, and without it dynacast switches
//! the share off and the tap gets nothing. The camera is never tapped.
//!
//!   native/crates/semaphore-media-livekit/proof/test-encoder-tap.sh
//!
//! Needs `LK_URL` and the pinned OpenH264 (`SEMAPHORE_OPENH264_PATH`); skips, loudly, without.

#[path = "../examples/common/token.rs"]
mod token;

use livekit::options::{EncodedFrame, EncoderTap, TrackPublishOptions, VideoCodec, VideoEncoding};
use livekit::rtc_engine::SimulateScenario;
use livekit::track::{LocalTrack, LocalVideoTrack, TrackSource};
use livekit::webrtc::prelude::{RtcVideoSource, VideoResolution};
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::{Room, RoomOptions};
use semaphore_media_livekit::openh264;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const SHARE: (u32, u32) = (1280, 720);
const CAMERA: (u32, u32) = (640, 480);
const WAIT: Duration = Duration::from_secs(60);
const LIMIT: Duration = Duration::from_secs(300);

/// A moving picture, fed to a source until dropped.
struct Feeder(Arc<AtomicBool>);

impl Drop for Feeder {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

fn feed(source: NativeVideoSource, (width, height): (u32, u32)) -> Feeder {
    let running = Arc::new(AtomicBool::new(true));
    let feeder = Feeder(running.clone());
    std::thread::spawn(move || {
        let start = Instant::now();
        let mut buffer = I420Buffer::new(width, height);
        let mut index = 0u32;
        while running.load(Ordering::Relaxed) {
            let (y, u, v) = buffer.data_mut();
            for (row, line) in y.chunks_mut(width as usize).enumerate() {
                for (column, value) in line.iter_mut().enumerate() {
                    *value = (row + column + index as usize * 4) as u8;
                }
            }
            u.fill(128);
            v.fill(128);
            let frame = VideoFrame {
                rotation: VideoRotation::VideoRotation0,
                timestamp_us: start.elapsed().as_micros() as i64,
                frame_metadata: None,
                buffer,
            };
            source.capture_frame(&frame);
            buffer = frame.buffer;
            index += 1;
            // Pacing a capture clock.
            std::thread::sleep(Duration::from_millis(66));
        }
    });
    feeder
}

async fn publish(
    room: &Room,
    source: TrackSource,
    size: (u32, u32),
    tap: &EncoderTap,
) -> (LocalVideoTrack, Feeder) {
    let video = NativeVideoSource::new(
        VideoResolution {
            width: size.0,
            height: size.1,
        },
        source == TrackSource::Screenshare,
    );
    let track = LocalVideoTrack::create_video_track("video", RtcVideoSource::Native(video.clone()));
    let options = TrackPublishOptions {
        source,
        video_codec: VideoCodec::H264,
        simulcast: true,
        video_encoding: Some(VideoEncoding {
            max_bitrate: 2_500_000,
            max_framerate: 15.0,
        }),
        // On the camera too: it must be ignored there.
        encoder_tap: Some(tap.clone()),
        ..Default::default()
    };
    room.local_participant()
        .publish_track(LocalTrack::Video(track.clone()), options)
        .await
        .expect("publish");
    (track, feed(video, size))
}

/// The rids of the layers being sent. The top one is "h" at 720p (two layers).
fn active(track: &LocalVideoTrack) -> Vec<String> {
    let layers = track.publishing_layers();
    layers
        .into_iter()
        .filter(|l| l.active)
        .map(|l| l.rid)
        .collect()
}

async fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !holds() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Everything the tap delivers during `window`, without what was already queued.
async fn during(frames: &Receiver<EncodedFrame>, window: Duration) -> Vec<EncodedFrame> {
    frames.try_iter().for_each(drop);
    tokio::time::sleep(window).await;
    frames.try_iter().collect()
}

/// Nine seconds of the share at full size, with a keyframe at least every 4 s (5 s of slack).
async fn assert_full_share(frames: &Receiver<EncodedFrame>, when: &str) {
    let got = during(frames, Duration::from_secs(9)).await;
    eprintln!(
        "{when}: {} frames, {} keyframes",
        got.len(),
        got.iter().filter(|f| f.keyframe).count()
    );
    assert!(got.len() > 45, "{when}: {} frames", got.len());
    for frame in &got {
        assert_eq!((frame.width, frame.height), SHARE, "{when}");
        assert_eq!(frame.codec, "H264", "{when}");
    }
    let keys: Vec<i64> = got
        .iter()
        .filter(|f| f.keyframe)
        .map(|f| f.capture_time_us)
        .collect();
    assert!(keys.len() >= 2, "{when}: keyframes at {keys:?}");
    assert!(
        keys.windows(2).all(|pair| pair[1] - pair[0] < 5_000_000),
        "{when}: keyframes at {keys:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_kept_top_layer_is_tapped_at_full_size_with_nobody_watching() {
    let Ok(url) = std::env::var("LK_URL") else {
        eprintln!("SKIPPED: no LK_URL");
        return;
    };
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
    tokio::time::timeout(LIMIT, run(url))
        .await
        .expect("in time");
}

async fn run(url: String) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let token = token::dev_token(&format!("tap-{nanos}"), "sharer", "Sharer");
    let mut options = RoomOptions::default();
    options.dynacast = true;
    let (room, _events) = Room::connect(&url, &token, options).await.expect("connect");

    let tap = EncoderTap::new();
    let frames = tap.attach(4096);
    let (share, _share_feeder) = publish(&room, TrackSource::Screenshare, SHARE, &tap).await;
    assert!(!share.keeps_top_layer(), "off by default");

    // Without the flag: dynacast switches every layer off, and the tap goes quiet.
    eventually("dynacast pauses the unwatched share", || {
        active(&share).is_empty()
    })
    .await;
    // What the encoder still held when it was paused.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let paused = during(&frames, Duration::from_secs(5)).await;
    assert_eq!(paused.len(), 0, "frames from a paused share");

    share.set_keep_top_layer(true).expect("keep the top layer");
    assert_eq!(active(&share), ["h"]);
    assert_full_share(&frames, "kept").await;

    // Publishing renegotiates, and the camera is never tapped even though it carries the tap.
    // Keeping its top layer does nothing: it is no screen share.
    let (camera, _camera_feeder) = publish(&room, TrackSource::Camera, CAMERA, &tap).await;
    camera.set_keep_top_layer(true).expect("ignored");
    assert!(!camera.keeps_top_layer(), "a camera's layer is not kept");
    assert_full_share(&frames, "after publishing the camera").await;
    eventually("dynacast pauses the unwatched camera", || {
        active(&camera).is_empty()
    })
    .await;
    assert_eq!(active(&share), ["h"]);

    let before = share.sid();
    room.simulate_scenario(SimulateScenario::FullReconnect)
        .await
        .expect("full reconnect");
    eventually("the share is published again", || share.sid() != before).await;
    // Past the SFU's dynacast delay, so its "all off" has arrived for the new publication.
    eventually("dynacast pauses the low layers again", || {
        active(&share) == ["h"]
    })
    .await;
    assert_full_share(&frames, "after a full reconnect").await;

    share.set_keep_top_layer(false).expect("stop keeping it");
    assert_eq!(active(&share), [""; 0]);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let stopped = during(&frames, Duration::from_secs(5)).await;
    assert_eq!(stopped.len(), 0, "frames after the flag went off");

    room.close().await.expect("leave");
}

//! An H.264 share with a VP8 backup codec, through a real SFU and real libwebrtc.
//!
//!   native/crates/semaphore-media-livekit/proof/test-backup-codec.sh
//!
//! Needs `LK_URL` and the pinned OpenH264 (`SEMAPHORE_OPENH264_PATH`); each test skips, loudly,
//! without them.
//!
//! A viewer that doesn't offer to receive H.264 (`receive_codec_filter`, a test hook) stands in for
//! one that can't decode it. The SFU then asks the publisher for the VP8 backup, the publisher adds
//! a VP8 sender for the same source, and that viewer decodes VP8, under either backup policy. A
//! viewer that decodes H.264 gets H.264, and the backup is never sent. Unpublishing removes the
//! backup's sender, a full reconnect brings the backup back under the new sid, and the VP8
//! encodings pause when the last viewer that needs them leaves.
//!
//! The filter is process-wide, so the tests run one at a time (the proof script passes
//! `--test-threads=1`), and it is on only while such a viewer connects (`Viewer::join`): the
//! client adds its receive sections, filtered, when it connects, and the SFU settles that
//! connection's video codecs from them. Left on while the sharer connects (or reconnects), it takes
//! H.264 from the sharer's connection too: the primary sender falls back to VP8 next to the VP8
//! backup, the SFU rejects the second stream's layers ("duplicate layer"), and the viewer's VP8
//! stalls after a few frames (#1272).

#[path = "../examples/common/token.rs"]
mod token;

use livekit::options::{
    BackupCodecPolicy, TrackPublishOptions, VideoCodec, VideoEncoding, VideoPreset,
};
use livekit::prelude::{RemoteTrackPublication, TrackSid};
use livekit::rtc_engine::SimulateScenario;
use livekit::rtc_engine::receive_codec_filter;
use livekit::track::{
    LocalTrack, LocalVideoTrack, RemoteTrack, RemoteVideoTrack, TrackSource, VideoQuality,
};
use livekit::webrtc::prelude::{RtcVideoSource, VideoResolution};
use livekit::webrtc::stats::RtcStats;
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::{Room, RoomEvent, RoomOptions};
use semaphore_media_livekit::openh264;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const WAIT: Duration = Duration::from_secs(30);

/// The SDK's backup and dynacast decisions on stderr, for a failing run.
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) && record.target().starts_with("livekit") {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }
    fn flush(&self) {}
}

macro_rules! needs {
    () => {{
        let _ = log::set_logger(&StderrLog);
        log::set_max_level(log::LevelFilter::Info);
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
        url
    }};
}

fn room_name(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!("backup-{test}-{nanos}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_viewer_without_h264_gets_the_vp8_backup() {
    let url = needs!();
    let room = room_name("no-h264");
    let share = Share::start(&url, &room, BackupCodecPolicy::Simulcast).await;
    assert_eq!(
        share.track.backup_codec(),
        None,
        "no backup before anyone needs it"
    );
    let (codec, frames) = watch(&url, &room, WITHOUT_H264, "vp8").await;
    assert_eq!(codec, "vp8");
    assert!(frames > 0);
    assert_eq!(share.track.backup_codec(), Some(VideoCodec::VP8));
    share.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn regression_moves_a_viewer_without_h264_to_the_backup() {
    let url = needs!();
    let room = room_name("regression");
    let share = Share::start(&url, &room, BackupCodecPolicy::Regression).await;
    let (codec, frames) = watch(&url, &room, WITHOUT_H264, "vp8").await;
    assert_eq!(codec, "vp8");
    assert!(frames > 0);
    assert_eq!(share.track.backup_codec(), Some(VideoCodec::VP8));
    share.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_viewer_that_decodes_h264_gets_the_primary() {
    let url = needs!();
    let room = room_name("h264");
    let share = Share::start(&url, &room, BackupCodecPolicy::Simulcast).await;
    let (codec, frames) = watch(&url, &room, &[], "h264").await;
    assert_eq!(codec, "h264");
    assert!(frames > 0);
    assert_eq!(share.track.backup_codec(), None, "nobody needed the backup");
    share.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unpublishing_removes_the_backup_sender() {
    let url = needs!();
    let room = room_name("unpublish");
    let share = Share::start(&url, &room, BackupCodecPolicy::Simulcast).await;
    let viewer = Viewer::join(&url, &room, WITHOUT_H264).await;
    viewer.decodes("vp8").await;
    assert!(vp8_flowing(&share.room).await, "VP8 goes out while watched");

    let sid = share.publication_sid();
    share
        .room
        .local_participant()
        .unpublish_track(&sid)
        .await
        .expect("unpublish");
    assert_eq!(share.track.backup_codec(), None);
    assert!(share.track.backup_sender_stats_target().is_none());
    eventually("VP8 stops after the unpublish", || async {
        !vp8_flowing(&share.room).await
    })
    .await;
    viewer.room.close().await.expect("viewer leaves");
    share.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_backup_comes_back_after_a_full_reconnect() {
    let url = needs!();
    let room = room_name("reconnect");
    let share = Share::start(&url, &room, BackupCodecPolicy::Simulcast).await;
    // The viewer's connection keeps the codecs it joined with. The filter is off again by the
    // time the sharer reconnects, so the sharer's new connection still sends H.264.
    let mut viewer = Viewer::join(&url, &room, WITHOUT_H264).await;
    viewer.decodes("vp8").await;
    let before = share.publication_sid();

    share
        .room
        .simulate_scenario(SimulateScenario::FullReconnect)
        .await
        .expect("full reconnect");
    viewer.follow_republish().await;
    let (codec, _) = viewer.decodes("vp8").await;
    assert_eq!(codec, "vp8");
    assert_ne!(
        share.publication_sid(),
        before,
        "republished under a new sid"
    );
    assert_eq!(share.track.backup_codec(), Some(VideoCodec::VP8));
    viewer.room.close().await.expect("viewer leaves");
    share.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vp8_pauses_when_its_last_viewer_leaves() {
    let url = needs!();
    let room = room_name("pause");
    let share = Share::start(&url, &room, BackupCodecPolicy::Simulcast).await;
    let viewer = Viewer::join(&url, &room, WITHOUT_H264).await;
    viewer.decodes("vp8").await;
    assert!(vp8_flowing(&share.room).await, "VP8 goes out while watched");

    viewer.room.close().await.expect("viewer leaves");
    eventually("every VP8 layer paused", || async {
        share
            .track
            .backup_sender_stats_target()
            .is_some_and(|sender| sender.parameters().encodings.iter().all(|e| !e.active))
    })
    .await;
    eventually("VP8 stops going out", || async {
        !vp8_flowing(&share.room).await
    })
    .await;
    assert_eq!(
        share.track.backup_codec(),
        Some(VideoCodec::VP8),
        "paused, not removed"
    );
    share.stop().await;
}

/// The layers under the 720p one in a two-layer share.
const TWO_LAYERS: &[(u32, u64)] = &[(2, 700_000)];
/// And in a three-layer share: quarter and half size.
const THREE_LAYERS: &[(u32, u64)] = &[(4, 200_000), (2, 700_000)];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_viewer_without_h264_chooses_among_three_layers() {
    let url = needs!();
    let room = room_name("three-layers");
    let share = Share::with_layers(&url, &room, BackupCodecPolicy::Simulcast, THREE_LAYERS).await;
    let viewer = Viewer::join(&url, &room, WITHOUT_H264).await;
    viewer.decodes("vp8").await;
    viewer.receives_width(WIDTH).await;
    for (quality, width) in [
        (VideoQuality::Low, WIDTH / 4),
        (VideoQuality::Medium, WIDTH / 2),
        (VideoQuality::High, WIDTH),
    ] {
        viewer.publication().set_video_quality(quality);
        viewer.receives_width(width).await;
    }
    viewer.room.close().await.expect("viewer leaves");
    share.stop().await;
}

/// A 720p screen share, H.264 with a VP8 backup, fed generated frames at 15 fps.
struct Share {
    room: Room,
    track: LocalVideoTrack,
    running: Arc<AtomicBool>,
    feeder: Option<std::thread::JoinHandle<()>>,
}

impl Share {
    /// A two-layer share.
    async fn start(url: &str, room: &str, policy: BackupCodecPolicy) -> Self {
        Self::with_layers(url, room, policy, TWO_LAYERS).await
    }

    /// A share with `lower` layers under the 720p one, as (scale down, max bitrate).
    async fn with_layers(
        url: &str,
        room: &str,
        policy: BackupCodecPolicy,
        lower: &[(u32, u64)],
    ) -> Self {
        let token = token::dev_token(room, "sharer", "Sharer");
        let mut options = RoomOptions::default();
        options.auto_subscribe = false;
        options.dynacast = true;
        let (room, _events) = Room::connect(url, &token, options)
            .await
            .expect("publisher connects");
        let source = NativeVideoSource::new(
            VideoResolution {
                width: WIDTH,
                height: HEIGHT,
            },
            true,
        );
        let track =
            LocalVideoTrack::create_video_track("screen", RtcVideoSource::Native(source.clone()));
        let publish = TrackPublishOptions {
            source: TrackSource::Screenshare,
            video_codec: VideoCodec::H264,
            backup_codec: Some(VideoCodec::VP8),
            backup_codec_policy: policy,
            simulcast: true,
            video_encoding: Some(VideoEncoding {
                max_bitrate: 2_500_000,
                max_framerate: 15.0,
            }),
            simulcast_layers: Some(
                lower
                    .iter()
                    .map(|&(by, bitrate)| VideoPreset::new(WIDTH / by, HEIGHT / by, bitrate, 15.0))
                    .collect(),
            ),
            ..Default::default()
        };
        room.local_participant()
            .publish_track(LocalTrack::Video(track.clone()), publish)
            .await
            .expect("publish the share");

        let running = Arc::new(AtomicBool::new(true));
        let feeder = std::thread::spawn({
            let running = running.clone();
            move || {
                let period = Duration::from_millis(66);
                let mut next = Instant::now();
                let mut buffer = I420Buffer::new(WIDTH, HEIGHT);
                let mut index = 0u32;
                while running.load(Ordering::Relaxed) {
                    fill(&mut buffer, index);
                    let frame = VideoFrame {
                        rotation: VideoRotation::VideoRotation0,
                        timestamp_us: i64::from(index) * 66_000,
                        frame_metadata: None,
                        buffer,
                    };
                    source.capture_frame(&frame);
                    buffer = frame.buffer;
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
            }
        });
        Self {
            room,
            track,
            running,
            feeder: Some(feeder),
        }
    }

    /// The share's current sid (it changes when a full reconnect republishes it).
    fn publication_sid(&self) -> TrackSid {
        self.track.sid()
    }

    async fn stop(mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(feeder) = self.feeder.take() {
            let _ = feeder.join();
        }
        self.room.close().await.expect("publisher leaves");
    }
}

/// A failed test drops its share without `stop`: the feeder still ends, rather than encode frames
/// for the rest of the run.
impl Drop for Share {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

/// Joins as a viewer that won't receive `excluded` and polls the share's inbound stats until
/// `want` frames are decoded. Returns the codec and the frame count.
async fn watch(url: &str, room: &str, excluded: &[&str], want: &str) -> (String, u32) {
    let viewer = Viewer::join(url, room, excluded).await;
    let seen = viewer.decodes(want).await;
    viewer.room.close().await.expect("viewer leaves");
    seen
}

struct Viewer {
    room: Room,
    events: tokio::sync::mpsc::UnboundedReceiver<RoomEvent>,
    track: RemoteVideoTrack,
}

impl Viewer {
    /// Joins as a viewer whose connection won't receive `excluded` (for its whole life: the filter
    /// is only on while it connects, and cleared even if connecting panics).
    async fn join(url: &str, room: &str, excluded: &[&str]) -> Self {
        let token = token::dev_token(room, "viewer", "Viewer");
        let (room, mut events) = {
            let _filter = CodecFilter::excluding(excluded);
            Room::connect(url, &token, RoomOptions::default())
                .await
                .expect("viewer connects")
        };
        let track = next_video_track(&mut events).await;
        Self {
            room,
            events,
            track,
        }
    }

    /// The share's publication, as this viewer sees it.
    fn publication(&self) -> RemoteTrackPublication {
        self.room
            .remote_participants()
            .values()
            .find_map(|participant| participant.track_publications().remove(&self.track.sid()))
            .expect("the share's publication")
    }

    /// Waits until the frames decoded are `width` wide.
    async fn receives_width(&self, width: u32) {
        eventually(&format!("frames {width} wide"), || async {
            let stats = self.track.get_stats().await.expect("inbound stats");
            stats.iter().any(|stat| {
                matches!(stat, RtcStats::InboundRtp(inbound)
                    if inbound.stream.kind == "video" && inbound.inbound.frame_width == width)
            })
        })
        .await;
    }

    /// Waits for the share to be published again (a new sid) and watches that.
    async fn follow_republish(&mut self) {
        let old = self.track.sid();
        loop {
            let track = next_video_track(&mut self.events).await;
            if track.sid() != old {
                self.track = track;
                return;
            }
        }
    }

    /// Polls the inbound stats until 15 `want` frames are decoded.
    async fn decodes(&self, want: &str) -> (String, u32) {
        let deadline = tokio::time::Instant::now() + WAIT;
        let mut last = (String::new(), 0);
        while tokio::time::Instant::now() < deadline {
            let stats = self.track.get_stats().await.expect("inbound stats");
            if let Some(seen) = decoded(&stats) {
                if seen.0 == want && seen.1 >= 15 {
                    return seen;
                }
                last = seen;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        panic!("no {want} frames decoded within {WAIT:?}; last seen {last:?}");
    }
}

/// What a viewer that can't decode H.264 won't receive.
const WITHOUT_H264: &[&str] = &["h264"];

/// The process-wide receive codec filter, cleared when dropped (a panic included), so it never
/// outlives the connect it was set for.
struct CodecFilter;

impl CodecFilter {
    fn excluding(codecs: &[&str]) -> Self {
        receive_codec_filter::set(codecs);
        Self
    }
}

impl Drop for CodecFilter {
    fn drop(&mut self) {
        receive_codec_filter::set(&[]);
    }
}

async fn next_video_track(
    events: &mut tokio::sync::mpsc::UnboundedReceiver<RoomEvent>,
) -> RemoteVideoTrack {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let event = tokio::time::timeout_at(deadline, events.recv())
            .await
            .expect("the share reaches the viewer")
            .expect("room events");
        if let RoomEvent::TrackSubscribed {
            track: RemoteTrack::Video(track),
            ..
        } = event
        {
            return track;
        }
    }
}

/// Bytes the publisher has sent as VP8, over every outbound stream.
async fn vp8_bytes_sent(room: &Room) -> u64 {
    let stats = room
        .get_stats()
        .await
        .expect("publisher stats")
        .publisher_stats;
    stats
        .iter()
        .filter_map(|stat| match stat {
            RtcStats::OutboundRtp(outbound) if outbound.stream.kind == "video" => {
                let vp8 = stats.iter().any(|codec| {
                    matches!(codec, RtcStats::Codec(codec)
                        if codec.rtc.id == outbound.stream.codec_id
                            && codec.codec.mime_type.eq_ignore_ascii_case("video/vp8"))
                });
                vp8.then_some(outbound.sent.bytes_sent)
            }
            _ => None,
        })
        .sum()
}

/// Polls `condition` every 250 ms until it holds or `WAIT` runs out.
async fn eventually<F, Fut>(what: &str, mut condition: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + WAIT;
    while tokio::time::Instant::now() < deadline {
        if condition().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("{what}: not within {WAIT:?}");
}

/// Whether VP8 is still going out: more bytes 1.5 s later.
async fn vp8_flowing(room: &Room) -> bool {
    let before = vp8_bytes_sent(room).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    vp8_bytes_sent(room).await > before
}

fn decoded(stats: &[RtcStats]) -> Option<(String, u32)> {
    stats.iter().find_map(|stat| match stat {
        RtcStats::InboundRtp(inbound) if inbound.stream.kind == "video" => {
            let codec = stats.iter().find_map(|codec| match codec {
                RtcStats::Codec(codec) if codec.rtc.id == inbound.stream.codec_id => Some(
                    codec
                        .codec
                        .mime_type
                        .split_once('/')
                        .map_or(codec.codec.mime_type.as_str(), |(_, name)| name)
                        .to_lowercase(),
                ),
                _ => None,
            })?;
            Some((codec, inbound.inbound.frames_decoded))
        }
        _ => None,
    })
}

/// Moving text-like detail, so the encoder has work every frame.
fn fill(buffer: &mut I420Buffer, index: u32) {
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y, u, v) = buffer.data_mut();
    let index = index as usize;
    for row in 0..HEIGHT as usize {
        for column in 0..WIDTH as usize {
            let glyph = (column / 6 + row / 10 + index).is_multiple_of(7) && row % 10 < 7;
            y[row * stride_y as usize + column] = if glyph {
                16
            } else {
                ((column + row + index * 4) & 0xff) as u8
            };
        }
    }
    for row in 0..HEIGHT as usize / 2 {
        for column in 0..WIDTH as usize / 2 {
            u[row * stride_u as usize + column] = 128;
            v[row * stride_v as usize + column] = 128;
        }
    }
}

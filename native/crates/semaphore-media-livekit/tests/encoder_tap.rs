//! The encoded-frame tap (our webrtc-sys patch, `src/encoder_tap.rs`) through the encoder factory
//! the peer connections use, with no server: only the top simulcast layer reaches the sink, a
//! keyframe comes every 4 s, a slow or vanishing sink never holds the encoder up, and the tag
//! that marks a tapped encoder stays out of the SDP. `keep_top_layer.rs` covers a real SFU.
//!
//! Needs the pinned OpenH264 (`SEMAPHORE_OPENH264_PATH`) and skips, loudly, without it, unless
//! `SEMAPHORE_OPENH264_REQUIRED=1`.

use livekit::webrtc::media_stream_track::MediaStreamTrack;
use livekit::webrtc::native::encoder_tap::{EncodedFrame, EncoderTap};
use livekit::webrtc::native::video_encoder_probe::{
    self, EncoderProbe, EncoderProbeFrame, EncoderProbeLayer, EncoderProbeResult,
};
use livekit::webrtc::peer_connection::{AnswerOptions, OfferOptions, PeerConnection};
use livekit::webrtc::peer_connection_factory::native::PeerConnectionFactoryExt;
use livekit::webrtc::peer_connection_factory::{PeerConnectionFactory, RtcConfiguration};
use livekit::webrtc::rtp_parameters::RtpEncodingParameters;
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use livekit::webrtc::rtp_transceiver::{RtpTransceiverDirection, RtpTransceiverInit};
use livekit::webrtc::session_description::{SdpType, SessionDescription};
use livekit::webrtc::video_codec::VideoCodec;
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::VideoResolution;
use livekit::webrtc::video_source::native::NativeVideoSource;
use semaphore_media_livekit::openh264;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

mod common;
use common::h264::layer;

/// Every encode runs on its own thread, so a tap that blocks the encoder fails the test instead
/// of hanging it.
const ENCODE_LIMIT: Duration = Duration::from_secs(120);
/// Low enough that a few dozen frames span several keyframe intervals.
const FPS: u32 = 5;
const FRAMES: u32 = 45;
const TOP: (u32, u32) = (1280, 720);

fn ready() -> bool {
    let Some(path) = std::env::var_os(openh264::PATH_ENV).filter(|p| !p.is_empty()) else {
        assert!(
            std::env::var("SEMAPHORE_OPENH264_REQUIRED").as_deref() != Ok("1"),
            "{} is not set, and SEMAPHORE_OPENH264_REQUIRED=1",
            openh264::PATH_ENV
        );
        eprintln!("SKIPPED: {} is not set", openh264::PATH_ENV);
        return false;
    };
    openh264::load(std::path::Path::new(&path)).expect("load the pinned OpenH264");
    true
}

fn layers() -> Vec<EncoderProbeLayer> {
    vec![
        layer(320, 180, FPS, 150_000),
        layer(640, 360, FPS, 500_000),
        layer(TOP.0, TOP.1, FPS, 2_000_000),
    ]
}

fn three_layers(frames: u32) -> EncoderProbe {
    EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Software,
        screenshare: true,
        layers: layers(),
        frames,
        keyframe_requests: Vec::new(),
        profile_level_id: String::new(),
    }
}

fn encode(probe: EncoderProbe, tap: &EncoderTap, inactive: &'static [u32]) -> EncoderProbeResult {
    let (done, result) = mpsc::channel();
    let tap = tap.clone();
    std::thread::spawn(move || {
        let _ = done.send(video_encoder_probe::encode_tapped(&probe, &tap, inactive));
    });
    result
        .recv_timeout(ENCODE_LIMIT)
        .expect("the encoder was held up")
        .expect("encode")
}

fn of_layer(result: &EncoderProbeResult, index: u32) -> Vec<&EncoderProbeFrame> {
    result
        .frames
        .iter()
        .filter(|f| f.simulcast_index == index)
        .collect()
}

/// The tap's frames must be exactly the probe's frames of layer `index`.
fn assert_is_layer(tapped: &[EncodedFrame], result: &EncoderProbeResult, index: u32) {
    assert_codec_layer(tapped, result, index, "H264");
}

fn assert_codec_layer(
    tapped: &[EncodedFrame],
    result: &EncoderProbeResult,
    index: u32,
    codec: &str,
) {
    let layer = of_layer(result, index);
    assert_eq!(
        tapped.len(),
        layer.len(),
        "one tapped frame per encoded one"
    );
    for (got, sent) in tapped.iter().zip(&layer) {
        assert_eq!((got.width, got.height), (sent.width, sent.height));
        assert_eq!(got.data, sent.data, "frame {}", sent.frame_index);
        assert_eq!(got.keyframe, sent.keyframe);
        assert_eq!(got.codec, codec);
        assert!(!got.after_gap);
        // The probe stamps frame i at 1 s + i / fps.
        assert_eq!(
            got.capture_time_us,
            1_000_000 + i64::from(sent.frame_index) * 1_000_000 / i64::from(FPS)
        );
    }
}

#[test]
fn only_the_top_layer_is_tapped_with_a_keyframe_every_four_seconds() {
    if !ready() {
        return;
    }
    let tap = EncoderTap::new();
    let frames = tap.attach(1000);
    let result = encode(three_layers(FRAMES), &tap, &[]);
    let tapped: Vec<EncodedFrame> = frames.try_iter().collect();
    assert_is_layer(&tapped, &result, 2);
    assert!(tapped.iter().all(|f| (f.width, f.height) == TOP));

    let keyframes: Vec<i64> = tapped
        .iter()
        .filter(|f| f.keyframe)
        .map(|f| f.capture_time_us)
        .collect();
    // 9 s of frames: the first, then 4 s and 8 s later.
    assert_eq!(keyframes, [1_000_000, 5_000_000, 9_000_000]);
    for index in 0..3 {
        eprintln!(
            "layer {index} keyframes at frames {:?}",
            of_layer(&result, index)
                .iter()
                .filter(|f| f.keyframe)
                .map(|f| f.frame_index)
                .collect::<Vec<_>>()
        );
    }
}

/// The same through NVENC, where a GPU has it (in the build image:
/// `NATIVE_DOCKER_ARGS="--gpus all -e NVIDIA_DRIVER_CAPABILITIES=compute,video,utility"`).
/// `SEMAPHORE_NVENC_REQUIRED=1` fails rather than skips without one.
/// With a GPU attached, run it on its own (`cargo test --test encoder_tap nvenc`): the loopback
/// test below passes there, but the test process then doesn't exit.
#[test]
fn nvenc_layers_are_tapped_the_same_way() {
    if !ready() {
        return;
    }
    let producible =
        PeerConnectionFactory::default().video_encoder_codecs(VideoEncoderBackend::Nvenc);
    if !producible.contains(&VideoCodec::H264) {
        assert!(
            std::env::var("SEMAPHORE_NVENC_REQUIRED").as_deref() != Ok("1"),
            "no NVENC H.264 encoder"
        );
        eprintln!("SKIPPED: no NVENC H.264 encoder");
        return;
    }
    // In the SDK's order (largest first), all layers and the top alone; and the top alone as the
    // last stream, where NVENC's own index of 0 would be wrong.
    let cases: [(bool, &'static [u32], u32); 3] =
        [(true, &[], 0), (true, &[1, 2], 0), (false, &[0, 1], 2)];
    for (largest_first, inactive, top) in cases {
        let tap = EncoderTap::new();
        let frames = tap.attach(1000);
        let mut probe = three_layers(FRAMES);
        probe.backend = VideoEncoderBackend::Nvenc;
        if largest_first {
            probe.layers.reverse();
        }
        let result = encode(probe, &tap, inactive);
        eprintln!("implementation: {}", result.implementation);
        assert!(
            !result.implementation.contains("OpenH264"),
            "fell back to software: {}",
            result.implementation
        );
        let tapped: Vec<EncodedFrame> = frames.try_iter().collect();
        assert!(tapped.iter().all(|f| (f.width, f.height) == TOP));
        assert_is_layer(&tapped, &result, top);
        let keyframes = tapped.iter().filter(|f| f.keyframe);
        assert_eq!(
            keyframes.map(|f| f.capture_time_us).collect::<Vec<_>>(),
            [1_000_000, 5_000_000, 9_000_000]
        );
    }
}

/// The order livekit's SDK configures a real share in: the largest layer first.
#[test]
fn the_largest_layer_is_tapped_when_it_comes_first() {
    if !ready() {
        return;
    }
    for inactive in [&[][..], &[1, 2][..]] {
        let tap = EncoderTap::new();
        let frames = tap.attach(1000);
        let mut probe = three_layers(FRAMES);
        probe.layers.reverse();
        let result = encode(probe, &tap, inactive);
        let tapped: Vec<EncodedFrame> = frames.try_iter().collect();
        assert!(!tapped.is_empty());
        assert!(tapped.iter().all(|f| (f.width, f.height) == TOP));
        assert_is_layer(&tapped, &result, 0);
    }
}

/// What dynacast leaves of a kept top layer with nobody watching.
#[test]
fn the_top_layer_alone_is_still_the_top_layer() {
    if !ready() {
        return;
    }
    let tap = EncoderTap::new();
    let frames = tap.attach(1000);
    let result = encode(three_layers(FRAMES), &tap, &[0, 1]);
    assert!(of_layer(&result, 0).is_empty() && of_layer(&result, 1).is_empty());
    let tapped: Vec<EncodedFrame> = frames.try_iter().collect();
    assert!(!tapped.is_empty());
    assert_is_layer(&tapped, &result, 2);
}

#[test]
fn a_switched_off_top_layer_gives_the_tap_nothing() {
    if !ready() {
        return;
    }
    let tap = EncoderTap::new();
    let frames = tap.attach(1000);
    let result = encode(three_layers(20), &tap, &[2]);
    assert!(!of_layer(&result, 1).is_empty());
    assert_eq!(frames.try_iter().count(), 0, "a lower layer was tapped");
}

#[test]
fn an_untagged_or_differently_tagged_encoder_is_not_tapped() {
    if !ready() {
        return;
    }
    let tap = EncoderTap::new();
    let frames = tap.attach(1000);
    encode(three_layers(10), &EncoderTap::new(), &[]);
    video_encoder_probe::encode(&three_layers(10)).expect("encode");
    assert_eq!(frames.try_iter().count(), 0);
}

#[test]
fn a_full_queue_drops_frames_and_resumes_at_a_keyframe() {
    if !ready() {
        return;
    }
    let tap = EncoderTap::new();
    let frames = tap.attach(1);
    // Nobody reads: every frame still comes out of the encoder.
    let result = encode(three_layers(FRAMES), &tap, &[]);
    assert_eq!(of_layer(&result, 2).len(), FRAMES as usize);
    // Frame 1 is dropped, so a keyframe is asked for again 1 s after the first request (frame 5),
    // not only 4 s after. It came (and found the queue full), so the next is 4 s later.
    let keyframes: Vec<u32> = of_layer(&result, 2)
        .iter()
        .filter(|f| f.keyframe)
        .map(|f| f.frame_index)
        .collect();
    assert_eq!(keyframes, [0, 5, 25]);
    let first: Vec<EncodedFrame> = frames.try_iter().collect();
    assert_eq!(first.len(), 1);
    assert!(first[0].keyframe && !first[0].after_gap);

    encode(three_layers(FRAMES), &tap, &[]);
    let next = frames.try_recv().expect("a frame once there is room");
    assert!(next.keyframe && next.after_gap, "{next:?}");
}

#[test]
fn attaching_and_detaching_while_encoding_does_not_hold_it_up() {
    if !ready() {
        return;
    }
    let tap = EncoderTap::new();
    let running = Arc::new(AtomicBool::new(true));
    let churn = std::thread::spawn({
        let (tap, running) = (tap.clone(), running.clone());
        move || {
            let mut attached = 0u32;
            while running.load(Ordering::Relaxed) {
                let frames = tap.attach(4);
                let _ = frames.recv_timeout(Duration::from_millis(5));
                // Both ways a sink goes away.
                if attached.is_multiple_of(2) {
                    tap.detach();
                }
                drop(frames);
                attached += 1;
            }
            attached
        }
    });
    let result = encode(three_layers(120), &tap, &[]);
    running.store(false, Ordering::Relaxed);
    assert!(churn.join().expect("churn") > 1);
    assert_eq!(of_layer(&result, 2).len(), 120);
}

#[test]
fn a_dropped_tap_detaches_its_sink() {
    let tap = EncoderTap::new();
    let frames = tap.attach(1);
    let copy = tap.clone();
    drop(tap);
    assert_eq!(frames.try_recv(), Err(mpsc::TryRecvError::Empty));
    drop(copy);
    assert_eq!(frames.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tag_reaches_the_encoder_and_never_the_sdp() {
    if !ready() {
        return;
    }
    let tap = EncoderTap::new();
    let (negotiation, frame) = tokio::time::timeout(
        ENCODE_LIMIT,
        common::negotiate::offer_and_loopback_tapped("H264", &tap),
    )
    .await
    .expect("in time")
    .expect("negotiate");
    // The encoder selector switched the live encoder to the tagged format.
    let frame = frame.expect("a tapped frame");
    assert!(frame.keyframe);
    assert_eq!((frame.width, frame.height), (1280, 720));
    assert_eq!(negotiation.offer.matches("m=video").count(), 2);
    assert!(
        !negotiation.offer.contains("x-semaphore"),
        "{}",
        negotiation.offer
    );
}

/// Start code, NAL header, a byte of payload.
fn annex_b(types: &[u8]) -> Vec<u8> {
    types
        .iter()
        .flat_map(|kind| [0, 0, 0, 1, *kind, 0x88])
        .collect()
}

/// An encoder's keyframe flag can say what was asked for rather than what came out.
#[test]
fn for_h264_the_bytes_say_what_is_a_keyframe() {
    // SPS, PPS, IDR slice; and a non-IDR slice.
    let (idr, delta) = (annex_b(&[0x67, 0x68, 0x65]), annex_b(&[0x41]));
    let tap = EncoderTap::new();
    let frames = tap.attach(1);
    assert!(tap.wants_keyframe());

    // Flagged as a keyframe, but is none: the tap goes on waiting.
    tap.offer(&delta, true, "H264");
    assert_eq!(frames.try_recv(), Err(mpsc::TryRecvError::Empty));
    assert!(tap.wants_keyframe(), "asked for again");
    // Flagged as none, but is one.
    tap.offer(&idr, false, "H264");
    assert!(frames.try_recv().expect("the IDR").keyframe);
    assert!(!tap.wants_keyframe());

    // A gap: the queue holds one frame.
    tap.offer(&idr, true, "H264");
    tap.offer(&delta, false, "H264");
    assert!(tap.wants_keyframe());
    assert!(frames.try_recv().is_ok());
    tap.offer(&delta, true, "H264");
    assert_eq!(frames.try_recv(), Err(mpsc::TryRecvError::Empty));
    tap.offer(&idr, true, "H264");
    let next = frames.try_recv().expect("a keyframe");
    assert!(next.keyframe && next.after_gap);
    assert!(!tap.wants_keyframe());

    // Other codecs keep the encoder's flag.
    tap.offer(&delta, true, "VP8");
    assert!(frames.try_recv().expect("VP8").keyframe);
}

#[test]
fn a_tap_id_is_not_a_count() {
    let ids: Vec<u64> = (0..4).map(|_| EncoderTap::new().id()).collect();
    assert!(ids.iter().all(|id| *id > u64::from(u32::MAX)), "{ids:?}");
}

#[test]
fn vp8_layers_are_tapped_the_same_way() {
    // In both stream orders.
    for (largest_first, top) in [(false, 2), (true, 0)] {
        let tap = EncoderTap::new();
        let frames = tap.attach(1000);
        let mut probe = three_layers(FRAMES);
        probe.codec = "VP8".into();
        if largest_first {
            probe.layers.reverse();
        }
        let result = encode(probe, &tap, &[]);
        let tapped: Vec<EncodedFrame> = frames.try_iter().collect();
        assert!(!tapped.is_empty());
        assert!(tapped.iter().all(|f| (f.width, f.height) == TOP));
        assert_codec_layer(&tapped, &result, top, "VP8");
    }
}

/// Two peer connections in this process, with one video track on the sending one.
struct Call {
    local: PeerConnection,
    remote: PeerConnection,
    source: NativeVideoSource,
}

impl Call {
    /// `tap`: the track is a screen share marked for it; otherwise a camera.
    async fn new(tap: Option<&EncoderTap>, answer: impl FnOnce(String) -> String) -> Self {
        let factory = PeerConnectionFactory::default();
        let pc = || {
            factory
                .create_peer_connection(RtcConfiguration::default())
                .expect("peer connection")
        };
        let (local, remote) = (pc(), pc());
        common::negotiate::forward_candidates(&local, &remote);
        common::negotiate::forward_candidates(&remote, &local);
        let (width, height) = TOP;
        let source = NativeVideoSource::new(VideoResolution { width, height }, tap.is_some());
        let track = factory.create_video_track("video", source.clone());
        let transceiver = local
            .add_transceiver(
                MediaStreamTrack::from(track),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: Vec::new(),
                    send_encodings: vec![RtpEncodingParameters {
                        rid: "f".to_owned(),
                        active: true,
                        max_bitrate: Some(2_000_000),
                        max_framerate: Some(30.0),
                        ..Default::default()
                    }],
                },
            )
            .expect("transceiver");
        let sender = transceiver.sender();
        match tap {
            Some(tap) => sender.set_video_encoder_tap(VideoEncoderBackend::Auto, tap),
            None => sender.set_video_encoder_backend(VideoEncoderBackend::Auto),
        }
        transceiver
            .set_codec_preferences(common::negotiate::codec_preferences(&factory, "H264", None))
            .expect("preferences");

        let offer = local
            .create_offer(OfferOptions {
                ice_restart: false,
                offer_to_receive_audio: None,
                offer_to_receive_video: None,
            })
            .await
            .expect("offer");
        local
            .set_local_description(offer.clone())
            .await
            .expect("offer");
        remote.set_remote_description(offer).await.expect("offer");
        let theirs = remote
            .create_answer(AnswerOptions::default())
            .await
            .expect("answer");
        remote
            .set_local_description(theirs.clone())
            .await
            .expect("answer");
        let sdp = answer(theirs.to_string());
        local
            .set_remote_description(
                SessionDescription::parse(&sdp, SdpType::Answer).expect("parse"),
            )
            .await
            .expect("answer");
        Self {
            local,
            remote,
            source,
        }
    }

    /// 15 fps of a moving picture.
    async fn push(&self, (width, height): (u32, u32), frames: u32, epoch: Instant) {
        for n in 0..frames {
            let mut buffer = I420Buffer::new(width, height);
            let (y, u, v) = buffer.data_mut();
            for (i, pixel) in y.iter_mut().enumerate() {
                *pixel = (i as u32 / 7 + n * 4) as u8;
            }
            u.fill(128);
            v.fill(128);
            let mut frame = VideoFrame::new(VideoRotation::VideoRotation0, buffer);
            frame.timestamp_us = epoch.elapsed().as_micros() as i64;
            self.source.capture_frame(&frame);
            tokio::time::sleep(Duration::from_millis(66)).await;
        }
    }

    fn close(self) {
        self.local.close();
        self.remote.close();
    }
}

/// The tag is an ordinary format parameter, and the encoder's format comes from the answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tap_named_in_the_answer_does_not_reach_a_camera() {
    if !ready() {
        return;
    }
    tokio::time::timeout(ENCODE_LIMIT, async {
        let tap = EncoderTap::new();
        let frames = tap.attach(1000);
        let id = tap.id();
        let camera = Call::new(None, |sdp| {
            let named: Vec<String> = sdp
                .split("\r\n")
                .map(|line| {
                    if line.starts_with("a=fmtp:") && line.contains("profile-level-id") {
                        format!("{line};x-semaphore-encoder-tap={id}")
                    } else {
                        line.to_owned()
                    }
                })
                .collect();
            let named = named.join("\r\n");
            assert!(named.contains("x-semaphore-encoder-tap"), "{sdp}");
            named
        })
        .await;
        camera.push((640, 480), 45, Instant::now()).await;
        assert_eq!(frames.try_iter().count(), 0, "the camera was tapped");
        camera.close();
    })
    .await
    .expect("in time");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_size_in_the_middle_of_a_share_starts_at_a_keyframe() {
    if !ready() {
        return;
    }
    tokio::time::timeout(ENCODE_LIMIT, async {
        let tap = EncoderTap::new();
        let frames = tap.attach(4000);
        let share = Call::new(Some(&tap), |sdp| sdp).await;
        let epoch = Instant::now();
        share.push(TOP, 30, epoch).await;
        share.push((640, 360), 30, epoch).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let tapped: Vec<EncodedFrame> = frames.try_iter().collect();
        let change = tapped
            .iter()
            .position(|f| (f.width, f.height) == (640, 360))
            .expect("frames at the new size");
        assert_eq!((tapped[0].width, tapped[0].height), TOP);
        assert!(tapped[0].keyframe && tapped[change].keyframe);
        assert!(
            tapped[change..]
                .iter()
                .all(|f| (f.width, f.height) == (640, 360))
        );
        assert!(
            tapped
                .windows(2)
                .all(|pair| pair[0].capture_time_us < pair[1].capture_time_us)
        );
        share.close();
    })
    .await
    .expect("in time");
}

//! Cisco's OpenH264, loaded at runtime, through the encoder factory the peer connections use.
//!
//! Needs the pinned library: `SEMAPHORE_OPENH264_PATH=$(native/scripts/fetch-openh264.sh)`. Without
//! it the test says so and passes, unless `SEMAPHORE_OPENH264_REQUIRED=1` (CI sets it).
//!
//! The checks, on every simulcast layer, are `common::h264::check_layer`'s: Constrained Baseline
//! with CAVLC, I and P slices only, every frame once and in order, keyframes on request only.

use livekit::webrtc::native::video_encoder_probe::{
    self, EncoderProbe, EncoderProbeFrame, EncoderProbeLayer,
};
use livekit::webrtc::peer_connection_factory::PeerConnectionFactory;
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use livekit::webrtc::video_codec::VideoCodec;
use semaphore_media_livekit::openh264;

mod common;
use common::h264::{Run, check_layer, layer};

const RUN: Run = Run {
    frames: 45,
    keyframe_request: 30,
};

#[test]
fn openh264_encodes_constrained_baseline_simulcast_with_keyframes_on_request() {
    let Some(path) = std::env::var_os(openh264::PATH_ENV).filter(|p| !p.is_empty()) else {
        assert!(
            std::env::var("SEMAPHORE_OPENH264_REQUIRED").as_deref() != Ok("1"),
            "{} is not set, and SEMAPHORE_OPENH264_REQUIRED=1",
            openh264::PATH_ENV
        );
        eprintln!(
            "SKIPPED: {} is not set (native/scripts/fetch-openh264.sh)",
            openh264::PATH_ENV
        );
        return;
    };

    // Before loading: no software H.264 at all, so nothing can come from the copy compiled into
    // libwebrtc.
    assert_eq!(openh264::loaded_version(), None);
    let software =
        PeerConnectionFactory::default().video_encoder_codecs(VideoEncoderBackend::Software);
    assert!(!software.contains(&VideoCodec::H264), "{software:?}");
    let error = video_encoder_probe::encode(&probe(false, vec![layer(640, 360, 15, 500_000)], 2))
        .expect_err("H.264 encoded without OpenH264 loaded");
    assert!(error.contains("no H264 encoder"), "{error}");

    let version = openh264::load(std::path::Path::new(&path)).expect("load the pinned library");
    assert_eq!(version, openh264::pin().unwrap().version);
    assert_eq!(
        openh264::loaded_version().as_deref(),
        Some(version.as_str())
    );
    let software =
        PeerConnectionFactory::default().video_encoder_codecs(VideoEncoderBackend::Software);
    assert!(software.contains(&VideoCodec::H264), "{software:?}");
    assert!(software.contains(&VideoCodec::VP8), "{software:?}");

    // A 1080p30 share's layers, low to high. All at 30 fps: a lower rate would have the simulcast
    // adapter drop that layer's frames, and the check counts them.
    let layers = vec![
        layer(480, 270, 30, 400_000),
        layer(960, 540, 30, 1_700_000),
        layer(1920, 1080, 30, 5_400_000),
    ];
    let result = video_encoder_probe::encode(&probe(false, layers.clone(), RUN.frames))
        .expect("encode three layers");
    assert!(
        result.implementation.contains("OpenH264"),
        "{}",
        result.implementation
    );
    for (index, layer) in layers.iter().enumerate() {
        let frames: Vec<&EncoderProbeFrame> = result
            .frames
            .iter()
            .filter(|f| f.simulcast_index as usize == index)
            .collect();
        check_layer(RUN, index, layer, &frames);
    }

    // An ultrawide capture: 1920x804 makes the quarter layer 480x201, a size
    // I420 cannot represent. The encoder must crop it to 480x200 and keep
    // sending, not fail the share (libwebrtc would switch the sender to VP8
    // behind the SFU's back).
    let ultrawide = vec![
        layer(480, 201, 30, 300_000),
        layer(960, 402, 30, 1_500_000),
        layer(1920, 804, 30, 4_300_000),
    ];
    let result = video_encoder_probe::encode(&probe(false, ultrawide.clone(), RUN.frames))
        .expect("odd ultrawide layers");
    for (index, requested) in ultrawide.iter().enumerate() {
        let encoded = layer(
            requested.width & !1,
            requested.height & !1,
            requested.max_framerate,
            requested.max_bitrate_bps,
        );
        let frames: Vec<&EncoderProbeFrame> = result
            .frames
            .iter()
            .filter(|f| f.simulcast_index as usize == index)
            .collect();
        check_layer(RUN, index, &encoded, &frames);
    }

    // Screen-content mode (a 15 fps share), one layer.
    let detail = vec![layer(1280, 720, 15, 2_000_000)];
    let result = video_encoder_probe::encode(&probe(true, detail.clone(), RUN.frames))
        .expect("screen content");
    let frames: Vec<&EncoderProbeFrame> = result.frames.iter().collect();
    check_layer(RUN, 0, &detail[0], &frames);

    // An ultrawide share at 60 fps under a negotiated level of 5.1 (42e033):
    // 3440x1440 is 215x90 macroblocks, 1,161,000 MB/s, past level 5.1's
    // 983,040, so the SPS has to say 5.2. Software encoding at this size is
    // slow, so a handful of frames.
    const WIDE: Run = Run {
        frames: 6,
        keyframe_request: 3,
    };
    let ultrawide = vec![layer(3440, 1440, 60, 17_300_000)];
    let _ = livekit::webrtc::native::diagnostics::take_encoder_diagnostics();
    let result = video_encoder_probe::encode(&EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Software,
        screenshare: true,
        layers: ultrawide.clone(),
        frames: WIDE.frames,
        keyframe_requests: vec![WIDE.keyframe_request],
        profile_level_id: "42e033".into(),
    })
    .expect("an ultrawide 60 fps share");
    let frames: Vec<&EncoderProbeFrame> = result.frames.iter().collect();
    assert_eq!(
        common::h264::sps_level_idc(&frames[0].data),
        Some(52),
        "an SPS at level 5.2 for 3440x1440@60"
    );
    let lines = livekit::webrtc::native::diagnostics::take_encoder_diagnostics();
    assert!(
        lines
            .iter()
            .any(|line| line == "encoder H264: level raised from 5.1 to 5.2 for 3440x1440@60"),
        "{lines:?}"
    );
    check_layer(WIDE, 0, &ultrawide[0], &frames);
}

fn probe(screenshare: bool, layers: Vec<EncoderProbeLayer>, frames: u32) -> EncoderProbe {
    EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Software,
        screenshare,
        layers,
        frames,
        keyframe_requests: vec![RUN.keyframe_request],
        profile_level_id: String::new(),
    }
}

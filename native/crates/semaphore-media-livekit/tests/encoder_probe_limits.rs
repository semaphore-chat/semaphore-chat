//! The encoder probe refuses configurations libwebrtc's `VideoCodec` can't hold, before reaching
//! C++: more than three layers (`simulcastStream` holds three), a side of 0 or above 65535 (stored
//! as `u16`), or 0 fps (the frame timestamps divide by it). Needs no encoder.

use livekit::webrtc::native::video_encoder_probe::{self, EncoderProbe, EncoderProbeLayer};
use livekit::webrtc::rtp_sender::VideoEncoderBackend;

fn layer(width: u32, height: u32, fps: u32) -> EncoderProbeLayer {
    EncoderProbeLayer {
        width,
        height,
        max_bitrate_bps: 500_000,
        max_framerate: fps,
    }
}

fn probe(layers: Vec<EncoderProbeLayer>) -> EncoderProbe {
    EncoderProbe {
        codec: "VP8".into(),
        backend: VideoEncoderBackend::Software,
        screenshare: false,
        layers,
        frames: 2,
        keyframe_requests: Vec::new(),
        profile_level_id: String::new(),
    }
}

fn refused(layers: Vec<EncoderProbeLayer>) -> String {
    video_encoder_probe::encode(&probe(layers)).expect_err("an invalid probe was accepted")
}

#[test]
fn the_probe_refuses_what_videocodec_cannot_hold() {
    assert!(refused(Vec::new()).contains("0 layers"));
    let four = vec![layer(320, 180, 30); 4];
    assert!(refused(four).contains("4 layers"));
    assert!(refused(vec![layer(65536, 720, 30)]).contains("1 to 65535"));
    assert!(refused(vec![layer(1280, 70_000, 30)]).contains("1 to 65535"));
    assert!(refused(vec![layer(0, 720, 30)]).contains("1 to 65535"));
    assert!(
        refused(vec![layer(1280, 720, 30), layer(1920, 1080, 0)]).contains("layer 1 has 0 fps")
    );

    let three = vec![
        layer(320, 180, 30),
        layer(640, 360, 30),
        layer(1280, 720, 30),
    ];
    assert!(video_encoder_probe::validate(&probe(three)).is_ok());
    assert!(video_encoder_probe::validate(&probe(vec![layer(65535, 16, 1)])).is_ok());
}

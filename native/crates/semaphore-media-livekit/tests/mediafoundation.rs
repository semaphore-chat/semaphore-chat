//! The Media Foundation H.264 encoder (Windows): compiled in, listed from the
//! registry without activating anything, named as this computer's own encoder,
//! and, through the real encoder factory, producing what the app sends.
//!
//! The encode test needs an H.264 encoder MFT. Every Windows 10/11 install with
//! the Media Feature Pack has Microsoft's software one, which is what GitHub's
//! Windows runners have; a GPU adds NVENC, AMF or Quick Sync. Set
//! `SEMAPHORE_MF_HARDWARE_REQUIRED=1` on a real-GPU run to fail unless a
//! hardware MFT was used. On real hardware: `docs/mediafoundation-hardware-test.md`.
#![cfg(target_os = "windows")]

use std::sync::{Mutex, MutexGuard};

use livekit::webrtc::native::mediafoundation;
use livekit::webrtc::native::video_encoder_probe::{self, EncoderProbe, EncoderProbeFrame};
use livekit::webrtc::peer_connection_factory::PeerConnectionFactory;
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use livekit::webrtc::video_codec::VideoCodec;
use semaphore_media_livekit::openh264;

mod common;
use common::h264::{Run, check_layer, layer};

/// The activation counter and the probe cache are process-wide, and the test
/// harness runs tests in parallel: one test observes them at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// libwebrtc's RTC_LOG lines, for a failing encoder. The crate's sink forwards
/// every message at `debug` (it drops the original severity), so the encoder's
/// own LS_ERROR lines only reach this logger if debug is enabled for it.
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target().starts_with("libwebrtc")
            || (metadata.target().starts_with("livekit") && metadata.level() <= log::Level::Info)
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }
    fn flush(&self) {}
}

#[test]
fn compiled_into_the_windows_build() {
    let _serial = serial();
    assert!(mediafoundation::compiled_in());
}

/// `needed()` is false exactly when Media Foundation offers an encoder, and
/// `own_encoder()` names it: no Cisco download on Windows.
#[test]
fn needed_and_own_encoder_follow_the_mft() {
    let _serial = serial();
    let available = mediafoundation::available();
    let own = openh264::own_encoder();
    assert_eq!(openh264::needed(), own.is_none());
    if available {
        assert!(!openh264::needed());
        let name = own.expect("Media Foundation is this computer's encoder");
        assert!(name.starts_with("Media Foundation ("), "{name}");
        let mft = mediafoundation::encoder();
        assert!(name.contains(mft.as_str()), "{name} does not name {mft}");
    } else {
        assert!(openh264::needed());
        assert_eq!(own, None);
    }
}

/// A call's start must not touch the GPU: creating the factory and asking it
/// what it can encode only reads the MFT registry.
#[test]
fn factory_creation_activates_no_mft() {
    let _serial = serial();
    let before = mediafoundation::activation_count();
    let factory = PeerConnectionFactory::default();
    let codecs = factory.video_encoder_codecs(VideoEncoderBackend::Hardware);
    assert_eq!(
        mediafoundation::activation_count(),
        before,
        "creating the encoder factory activated an MFT"
    );
    assert_eq!(
        codecs.contains(&VideoCodec::H264),
        mediafoundation::available(),
        "{codecs:?}"
    );
}

#[test]
fn mediafoundation_encodes_constrained_baseline_simulcast() {
    let _serial = serial();
    let hardware_required = std::env::var("SEMAPHORE_MF_HARDWARE_REQUIRED").as_deref() == Ok("1");
    if !mediafoundation::available() {
        assert!(
            !hardware_required,
            "SEMAPHORE_MF_HARDWARE_REQUIRED=1 but this Windows has no H.264 encoder MFT"
        );
        eprintln!(
            "SKIPPED: no H.264 encoder MFT here (an N edition without the Media Feature Pack)"
        );
        assert!(openh264::needed());
        return;
    }
    let probe = mediafoundation::probe();
    if !probe.available {
        assert!(
            !hardware_required,
            "SEMAPHORE_MF_HARDWARE_REQUIRED=1 but no usable encoder MFT:\n{}",
            probe.report
        );
        eprintln!(
            "SKIPPED: no usable Media Foundation H.264 encoder here\n{}",
            probe.report
        );
        return;
    }
    eprintln!(
        "Media Foundation on {} ({}):\n{}",
        probe.encoder,
        if probe.hardware {
            "hardware"
        } else {
            "software"
        },
        probe.report
    );
    if hardware_required {
        assert!(
            probe.hardware,
            "SEMAPHORE_MF_HARDWARE_REQUIRED=1 but no hardware encoder MFT:\n{}",
            probe.report
        );
    }

    // Surface WebRTC's own RTC_LOG output, including the encoder's step and
    // HRESULT lines. The sink is installed by the factory constructors, and
    // creating one activates no MFT (factory_creation_activates_no_mft).
    let _ = log::set_logger(&StderrLog);
    log::set_max_level(log::LevelFilter::Debug);
    let _factory = PeerConnectionFactory::default();

    // Past 256 frames, so pic_order_cnt_lsb (8 bits) wraps before the keyframe
    // request, and three layers: the SimulcastEncoderAdapter makes three MFT
    // instances.
    let run = Run {
        frames: 300,
        keyframe_request: 290,
    };
    let layers = vec![
        layer(480, 270, 30, 400_000),
        layer(960, 540, 30, 1_700_000),
        layer(1920, 1080, 30, 5_400_000),
    ];
    let result = match video_encoder_probe::encode(&EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Hardware,
        screenshare: true,
        layers: layers.clone(),
        frames: run.frames,
        keyframe_requests: vec![run.keyframe_request],
    }) {
        Ok(result) => result,
        Err(error) => {
            let last = mediafoundation::last_error();
            if !last.is_empty() {
                eprintln!("last Media Foundation error: {last}");
            }
            panic!("encode with Media Foundation: {error}");
        }
    };
    let last = mediafoundation::last_error();
    if !last.is_empty() {
        eprintln!("last Media Foundation error: {last}");
    }
    eprintln!("implementation: {}", result.implementation);
    assert!(
        result.implementation.contains("Media Foundation"),
        "{}",
        result.implementation
    );
    for (index, layer) in layers.iter().enumerate() {
        let frames: Vec<&EncoderProbeFrame> = result
            .frames
            .iter()
            .filter(|f| f.simulcast_index as usize == index)
            .collect();
        check_layer(run, index, layer, &frames);
    }
}

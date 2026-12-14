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
use common::negotiate;

/// The activation counter and the probe cache are process-wide, and the test
/// harness runs tests in parallel: one test observes them at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// libwebrtc's RTC_LOG lines and the voice log, for a failing encoder. Warnings
/// and errors go to the `voice` target and information about this crate too.
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target().starts_with("libwebrtc")
            || metadata.target() == "voice"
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
        mediafoundation::exists(),
        "the codec list follows the MFT registry, not the probe: {codecs:?}"
    );
}

/// The whole publish path a screen share takes, negotiated for real: the
/// factory the app builds, H.264 Constrained Baseline preferred with the VP8
/// backup after it, an offer, an answer, frames, and the codec the sender's
/// own stats report. A connection that offers H.264 but whose encoder fails
/// ends here as VP8, because libwebrtc switches to the next codec.
#[test]
fn h264_is_offered_and_negotiated_as_h264() {
    let _serial = serial();
    let probe = mediafoundation::probe();
    if !probe.available {
        eprintln!(
            "SKIPPED: no usable Media Foundation H.264 encoder\n{}",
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

    // The same factory path the app's PeerConnectionFactory takes.
    let factory = PeerConnectionFactory::default();
    let codecs = factory.video_encoder_codecs(VideoEncoderBackend::Auto);
    assert!(codecs.contains(&VideoCodec::H264), "{codecs:?}");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime");
    let negotiated = runtime
        .block_on(negotiate::offer_and_loopback("h264", Some("vp8")))
        .expect("a loopback screen-share publish");

    let (payload_type, codec) =
        negotiate::first_video_codec(&negotiated.offer).expect("a video codec in the offer");
    assert!(
        codec.starts_with("H264/90000"),
        "the offer's first video codec is {codec}:\n{}",
        negotiated.offer
    );
    let fmtp = negotiate::video_fmtp(&negotiated.offer, payload_type).expect("H.264 fmtp");
    assert!(
        fmtp.contains("profile-level-id=42e01f"),
        "H.264 fmtp {fmtp}"
    );
    assert!(fmtp.contains("packetization-mode=1"), "H.264 fmtp {fmtp}");
    assert!(
        negotiate::video_codecs(&negotiated.offer)
            .iter()
            .any(|(_, codec)| codec.starts_with("VP8/90000")),
        "no VP8 backup in the offer:\n{}",
        negotiated.offer
    );

    // What the sender actually did, not just what it offered.
    assert!(
        negotiated.frames_encoded > 0,
        "the sender encoded no frame (codec {:?}, encoder {:?})",
        negotiated.codec,
        negotiated.encoder
    );
    assert_eq!(
        negotiated.codec.as_deref(),
        Some("video/H264"),
        "the sender encoded {:?} with {:?}:\n{}",
        negotiated.codec,
        negotiated.encoder,
        negotiated.offer
    );
    let encoder = negotiated.encoder.clone().unwrap_or_default();
    assert!(
        encoder.contains("Media Foundation"),
        "the encoder was {encoder:?}, not Media Foundation"
    );
}

/// The in-encoder fallback: with the hardware path forced to fail (the seam a
/// Windows CI runner without a GPU needs), InitEncode starts Microsoft's
/// software MFT instead, and the sender still negotiates and encodes H.264.
/// Without that fallback libwebrtc switches the sender to the VP8 backup while
/// the publication keeps saying H.264, which is the reported bug.
#[test]
fn forced_hardware_failure_still_encodes_h264_with_the_software_mft() {
    let _serial = serial();
    // Test-only, read by ActivateChoice: see docs/mediafoundation-hardware-test.md.
    // SAFETY: the serial lock keeps every Media Foundation test out of this
    // process window, and the guard clears it before another test runs.
    unsafe { std::env::set_var("SEMAPHORE_MF_FORCE_HW_FAIL", "1") };
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            unsafe { std::env::remove_var("SEMAPHORE_MF_FORCE_HW_FAIL") };
        }
    }
    let _clear = Clear;

    if !mediafoundation::exists() {
        eprintln!(
            "SKIPPED: no H.264 encoder MFT here (an N edition without the Media Feature Pack)"
        );
        return;
    }
    // Whatever an earlier test recorded is not this one's. The probe is not
    // run here on purpose: it is cached process-wide, and forcing the hardware
    // failure during it would make a later SEMAPHORE_MF_HARDWARE_REQUIRED run
    // see software-only. Create() before the probe uses the registry.
    let _ = livekit::webrtc::native::diagnostics::take_encoder_diagnostics();

    let _factory = PeerConnectionFactory::default();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime");
    let negotiated = runtime
        .block_on(negotiate::offer_and_loopback("h264", Some("vp8")))
        .expect("a loopback screen-share publish");
    assert_eq!(
        negotiated.codec.as_deref(),
        Some("video/H264"),
        "the forced hardware failure ended in {:?} with {:?}:\n{}",
        negotiated.codec,
        negotiated.encoder,
        negotiated.offer
    );
    assert!(
        negotiated.frames_encoded > 0,
        "no frame was encoded (codec {:?}, encoder {:?})",
        negotiated.codec,
        negotiated.encoder
    );

    let lines = livekit::webrtc::native::diagnostics::take_encoder_diagnostics();
    // A runner with no hardware MFT (the CI ones) has nothing to force-fail: it goes
    // straight to the software MFT, so the forced failure is only logged with hardware.
    let has_hardware = lines.iter().any(|line| {
        line.starts_with("encoder backend Media Foundation:") && line.contains(" on adapter ")
    });
    if has_hardware {
        assert!(
            lines
                .iter()
                .any(|line| line.contains("SEMAPHORE_MF_FORCE_HW_FAIL")),
            "the forced failure is not in the diagnostics: {lines:#?}"
        );
    }
    assert!(
        lines
            .iter()
            .any(|line| line.contains("encoding with the software MFT")),
        "no software fallback was recorded: {lines:#?}"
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
        profile_level_id: String::new(),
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

/// An ultrawide capture: 1920x804 makes the quarter layer 480x201, and neither
/// NV12 nor an H.264 SPS has a whole chroma sample there. InitEncode used to
/// return ERR_PARAMETER, which made libwebrtc switch the whole share to VP8
/// behind the SFU's back (the reported bug). Now the encoder declares a
/// two-pixel alignment (libwebrtc picks even sizes) and crops a frame that is
/// still odd to its largest even size; every layer must encode.
#[test]
fn ultrawide_odd_simulcast_layers_encode() {
    let _serial = serial();
    if !mediafoundation::available() {
        eprintln!(
            "SKIPPED: no H.264 encoder MFT here (an N edition without the Media Feature Pack)"
        );
        return;
    }
    let probe = mediafoundation::probe();
    if !probe.available {
        eprintln!(
            "SKIPPED: no usable Media Foundation H.264 encoder here\n{}",
            probe.report
        );
        return;
    }
    let _ = log::set_logger(&StderrLog);
    log::set_max_level(log::LevelFilter::Debug);
    let _factory = PeerConnectionFactory::default();

    // A 3440x1440 desktop captured at 1920x804: the quarter layer is 480x201.
    // All layers at 30 fps: a lower rate would have the simulcast adapter drop
    // that layer's frames, and the check counts every input frame once.
    let layers = vec![
        layer(480, 201, 30, 300_000),
        layer(960, 402, 30, 1_500_000),
        layer(1920, 804, 30, 4_300_000),
    ];
    let run = Run {
        frames: 60,
        keyframe_request: 50,
    };
    let result = match video_encoder_probe::encode(&EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Hardware,
        screenshare: true,
        layers: layers.clone(),
        frames: run.frames,
        keyframe_requests: vec![run.keyframe_request],
        profile_level_id: String::new(),
    }) {
        Ok(result) => result,
        Err(error) => {
            let last = mediafoundation::last_error();
            if !last.is_empty() {
                eprintln!("last Media Foundation error: {last}");
            }
            panic!("encode odd ultrawide layers: {error}");
        }
    };
    let last = mediafoundation::last_error();
    if !last.is_empty() {
        eprintln!("last Media Foundation error: {last}");
    }
    assert!(
        result.implementation.contains("Media Foundation"),
        "{}",
        result.implementation
    );
    eprintln!("implementation: {}", result.implementation);
    for (index, requested) in layers.iter().enumerate() {
        // The largest even size: the odd last row or column is cropped.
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
        check_layer(run, index, &encoded, &frames);
    }
}

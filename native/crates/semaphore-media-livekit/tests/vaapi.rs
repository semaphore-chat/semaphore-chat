//! The VA-API H.264 encoder (x86 Linux): compiled in, guessed from files without loading
//! anything, probed only when asked, never initialising an NVIDIA render node, and, where a GPU
//! encodes, producing what the app sends.
//!
//! The encode test needs an Intel or AMD GPU with its VA driver and `/dev/dri` (in the build image:
//! `NATIVE_DOCKER_ARGS="--device /dev/dri"`). Without one it says so and passes, unless
//! `SEMAPHORE_VAAPI_REQUIRED=1`. On real Intel hardware: `docs/vaapi-hardware-test.md`.
#![cfg(target_os = "linux")]

use livekit::webrtc::native::vaapi;
use livekit::webrtc::native::video_encoder_probe::{self, EncoderProbe, EncoderProbeFrame};
use livekit::webrtc::peer_connection_factory::PeerConnectionFactory;
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use livekit::webrtc::video_codec::VideoCodec;
use semaphore_media_livekit::openh264;

mod common;
use common::h264::{Run, check_layer, layer};
use common::negotiate;

#[test]
fn compiled_into_the_x86_linux_build() {
    // The build images have libva's headers; a build without them only warns.
    if cfg!(target_arch = "x86_64") && std::env::var_os("SEMAPHORE_VAAPI_OPTIONAL").is_none() {
        assert!(vaapi::compiled_in());
    }
}

/// A fake `/sys/class/drm` and VA driver folders.
struct Fake {
    root: std::path::PathBuf,
}

impl Fake {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("vaapi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("drm")).unwrap();
        std::fs::create_dir_all(root.join("dri")).unwrap();
        Self { root }
    }

    /// `renderD<minor>` whose device's kernel driver is `driver`.
    fn node(&self, minor: u32, driver: &str) {
        let device = self.root.join(format!("devices/pci{minor}"));
        let driver_dir = self.root.join(format!("bus/pci/drivers/{driver}"));
        std::fs::create_dir_all(&device).unwrap();
        std::fs::create_dir_all(&driver_dir).unwrap();
        std::os::unix::fs::symlink(&driver_dir, device.join("driver")).unwrap();
        let node = self.root.join(format!("drm/renderD{minor}"));
        std::fs::create_dir_all(&node).unwrap();
        std::os::unix::fs::symlink(&device, node.join("device")).unwrap();
    }

    fn va_driver(&self, stem: &str) {
        std::fs::write(
            self.root.join(format!("dri/{stem}_drv_video.so")),
            b"not a driver",
        )
        .unwrap();
    }

    fn guess(&self, driver_name: &str) -> vaapi::Guess {
        vaapi::likely_in(
            self.root.join("drm").to_str().unwrap(),
            &[
                "/nonexistent".to_owned(),
                self.root.join("dri").to_str().unwrap().to_owned(),
            ],
            driver_name,
        )
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn the_guess_needs_an_intel_or_amd_node_with_its_va_driver() {
    if !vaapi::compiled_in() {
        return;
    }
    // NVIDIA only (with NVIDIA's decode-only VA driver installed): no.
    let fake = Fake::new("nvidia");
    fake.node(128, "nvidia");
    fake.va_driver("nvidia");
    let guess = fake.guess("");
    assert!(!guess.likely, "{}", guess.reason);
    assert!(guess.reason.contains("nvidia"), "{}", guess.reason);

    // Intel without a VA driver: no. With iHD: yes.
    let fake = Fake::new("intel");
    fake.node(128, "nvidia");
    fake.node(129, "i915");
    assert!(!fake.guess("").likely);
    fake.va_driver("iHD");
    let guess = fake.guess("");
    assert!(guess.likely, "{}", guess.reason);
    assert!(
        guess.reason.contains("renderD129: i915"),
        "{}",
        guess.reason
    );
    // LIBVA_DRIVER_NAME names the only driver libva will load.
    assert!(!fake.guess("i965").likely);
    assert!(fake.guess("iHD").likely);
    // A hybrid laptop with LIBVA_DRIVER_NAME=nvidia (set for the NVIDIA GPU's video decode):
    // NVIDIA's VA driver is not the Intel node's, so that node is no, even with the file
    // installed. The probe skips such a node before vaInitialize the same way.
    fake.va_driver("nvidia");
    let guess = fake.guess("nvidia");
    assert!(!guess.likely, "{}", guess.reason);
    assert!(
        guess
            .reason
            .contains("renderD129: i915, LIBVA_DRIVER_NAME=nvidia is not its VA driver"),
        "{}",
        guess.reason
    );

    // Xe takes iHD only; AMD takes radeonsi.
    let fake = Fake::new("xe");
    fake.node(128, "xe");
    fake.va_driver("i965");
    assert!(!fake.guess("").likely);
    let fake = Fake::new("amd");
    fake.node(128, "amdgpu");
    fake.va_driver("radeonsi");
    assert!(fake.guess("").likely);

    // No render node, no folder.
    let fake = Fake::new("empty");
    assert!(!fake.guess("").likely);
    let missing = vaapi::likely_in("/nonexistent/drm", &[], "");
    assert!(!missing.likely);
}

/// The probe, on whatever this machine has. On NVIDIA it must skip the render node before
/// anything initialises it: NVIDIA's VA driver would build a CUDA context.
#[test]
fn the_probe_never_initialises_an_nvidia_render_node() {
    if !vaapi::compiled_in() {
        // NVENC may still be pending; neither probe has anything to say about VA-API here.
        return;
    }
    let guess = vaapi::likely();
    eprintln!("guess: likely={}\n{}", guess.likely, guess.reason);
    openh264::probe_hardware();
    assert!(!openh264::hardware_probe_pending());
    let probe = vaapi::state();
    eprintln!(
        "probe: available={} device={} vendor={}\n{}",
        probe.available, probe.device, probe.vendor, probe.report
    );
    assert!(probe.probed);
    for line in probe.report.lines().filter(|line| line.contains("nvidia")) {
        assert!(line.contains("skipped before vaInitialize"), "{line}");
    }
    // The probe loads no VA driver for the NVIDIA node. (`libcuda` is not asserted: the NVENC
    // probe that shares this hook maps it, without a context, on an NVIDIA machine.)
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    assert!(
        !maps.contains("nvidia_drv_video"),
        "NVIDIA's VA driver was loaded"
    );
    assert_eq!(openh264::needed(), openh264::own_encoder().is_none());
    if probe.available {
        // The automatic order is NVENC, then VA-API: on a machine with both, NVENC is the one
        // `own_encoder` names.
        let nvenc_available = livekit::webrtc::native::nvenc::compiled_in()
            && livekit::webrtc::native::nvenc::state().available;
        assert_eq!(
            openh264::own_encoder().as_deref(),
            Some(if nvenc_available { "NVENC" } else { "VA-API" })
        );
    }
}

#[test]
fn vaapi_encodes_constrained_baseline_with_keyframes_on_request() {
    if !vaapi::compiled_in() {
        return;
    }
    let probe = vaapi::probe();
    if !probe.available {
        assert!(
            std::env::var("SEMAPHORE_VAAPI_REQUIRED").as_deref() != Ok("1"),
            "no VA-API H.264 encoder, and SEMAPHORE_VAAPI_REQUIRED=1:\n{}",
            probe.report
        );
        eprintln!("SKIPPED: no VA-API H.264 encoder here\n{}", probe.report);
        return;
    }
    eprintln!("VA-API on {} ({})", probe.device, probe.vendor);
    // Past 256 frames, so pic_order_cnt_lsb (8 bits) wraps before the keyframe request.
    let run = Run {
        frames: 300,
        keyframe_request: 290,
    };
    // Two layers: VA-API has no simulcast of its own, so each gets its own encoder, at the
    // same time.
    let layers = vec![
        layer(640, 360, 30, 800_000),
        layer(1280, 720, 30, 2_500_000),
    ];
    let result = video_encoder_probe::encode(&EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Vaapi,
        screenshare: true,
        layers: layers.clone(),
        frames: run.frames,
        keyframe_requests: vec![run.keyframe_request],
        profile_level_id: String::new(),
    })
    .expect("encode with VA-API");
    eprintln!("implementation: {}", result.implementation);
    for (index, layer) in layers.iter().enumerate() {
        let frames: Vec<&EncoderProbeFrame> = result
            .frames
            .iter()
            .filter(|f| f.simulcast_index as usize == index)
            .collect();
        check_layer(run, index, layer, &frames);
    }
}

/// The whole publish path a screen share takes, negotiated for real: H.264
/// Constrained Baseline preferred with the VP8 backup after it, an offer, an
/// answer, frames, and the codec the sender's own stats report. Runs on
/// whichever H.264 encoder this host has (VA-API, OpenH264), and skips when it
/// has none. A connection that offers H.264 but whose encoder fails ends here
/// as VP8, because libwebrtc switches to the next codec in the list.
#[test]
fn h264_is_offered_and_negotiated_as_h264() {
    if let Some(path) = std::env::var_os(openh264::PATH_ENV).filter(|path| !path.is_empty()) {
        openh264::load(std::path::Path::new(&path)).expect("load the pinned OpenH264");
    }
    let factory = PeerConnectionFactory::default();
    let codecs = factory.video_encoder_codecs(VideoEncoderBackend::Auto);
    if !codecs.contains(&VideoCodec::H264) {
        eprintln!("SKIPPED: no H.264 encoder on this host ({codecs:?})");
        return;
    }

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
    eprintln!("sender encoder: {:?}", negotiated.encoder);
}

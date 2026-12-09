//! The NVENC H.264 encoder (x86 Linux): guessed from files without loading anything, probed only
//! when asked, leaving no CUDA context behind, and, where a GPU encodes, producing what the app
//! sends.
//!
//! The encode test needs an NVIDIA GPU whose driver has an NVENC session (any RTX-class card),
//! `/proc/driver/nvidia/version`, and the driver's libraries. Without one it says so and passes,
//! unless `SEMAPHORE_NVENC_REQUIRED=1`. In Docker pass the GPU and its video/utility libraries:
//! `NATIVE_DOCKER_ARGS="--gpus all -e NVIDIA_DRIVER_CAPABILITIES=compute,video,utility"`. On real
//! hardware: `docs/nvenc-hardware-test.md`.
#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::Command;

use livekit::webrtc::native::nvenc;
use livekit::webrtc::native::video_encoder_probe::{self, EncoderProbe, EncoderProbeFrame};
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use semaphore_media_livekit::openh264;

mod common;
use common::h264::{Run, check_layer, layer};

fn required() -> bool {
    std::env::var("SEMAPHORE_NVENC_REQUIRED").as_deref() == Ok("1")
}

/// A fake version file and library folders.
struct Fake {
    root: PathBuf,
}

impl Fake {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nvenc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("lib")).unwrap();
        Self { root }
    }

    fn version(&self) -> String {
        let path = self.root.join("version");
        std::fs::write(&path, b"Kernel Module 620.0.0\n").unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn library(&self, name: &str) -> &Self {
        std::fs::write(self.root.join("lib").join(name), b"not a driver").unwrap();
        self
    }

    fn guess(&self) -> nvenc::Guess {
        self.guess_with(&self.version(), &[self.library_dir()])
    }

    fn guess_with(&self, version: &str, dirs: &[String]) -> nvenc::Guess {
        nvenc::likely_in(version, dirs)
    }

    fn library_dir(&self) -> String {
        self.root.join("lib").to_str().unwrap().to_owned()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The loader's libraries, as `/proc/self/maps` names them.
fn libcuda_mapped() -> bool {
    std::fs::read_to_string("/proc/self/maps")
        .map(|maps| maps.contains("libcuda.so"))
        .unwrap_or(false)
}

/// Our process in `nvidia-smi`'s compute-process list: `Some(true/false)` when nvidia-smi ran,
/// `None` when it didn't (the utility capability isn't in the container).
fn our_cuda_process_listed() -> Option<bool> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-compute-apps=pid,used_memory",
            "--format=csv,noheader",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let list = String::from_utf8_lossy(&output.stdout);
    let pid = format!("{},", std::process::id());
    Some(list.lines().any(|line| line.trim_start().starts_with(&pid)))
}

/// Waits a moment for the driver to drop a released context from its process list.
fn cuda_process_listed_after_release() -> Option<bool> {
    for _ in 0..20 {
        if our_cuda_process_listed() != Some(true) {
            return our_cuda_process_listed();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    our_cuda_process_listed()
}

#[test]
fn the_guess_needs_the_driver_and_both_libraries() {
    if !nvenc::compiled_in() {
        return;
    }
    let fake = Fake::new("all");
    fake.library("libcuda.so.1")
        .library("libnvidia-encode.so.1");
    let guess = fake.guess();
    assert!(guess.likely, "{}", guess.reason);
    assert!(
        guess.reason.contains("libnvidia-encode.so.1"),
        "{}",
        guess.reason
    );

    // The kernel module's version file is what says a driver is loaded.
    let missing_version = fake.guess_with("/nonexistent/version", &[fake.library_dir()]);
    assert!(!missing_version.likely);
    assert!(missing_version.reason.contains("no /nonexistent/version"));

    // Both libraries must be there: CUDA for the context, NVENC for the session.
    let fake = Fake::new("no-encode");
    fake.library("libcuda.so.1");
    let guess = fake.guess();
    assert!(!guess.likely);
    assert!(
        guess.reason.contains("libnvidia-encode.so.1 is not"),
        "{}",
        guess.reason
    );

    let fake = Fake::new("no-cuda");
    fake.library("libnvidia-encode.so.1");
    let guess = fake.guess();
    assert!(!guess.likely);
    assert!(
        guess.reason.contains("libcuda.so.1 is not"),
        "{}",
        guess.reason
    );

    // No folder at all.
    let missing = nvenc::likely_in(&fake.version(), &[]);
    assert!(!missing.likely);
}

/// The whole GPU lifecycle, in one process so each step can see the last: building the factory
/// list loads nothing; the probe finds the encoder and releases its own context; encoding
/// produces what the app sends; and once the encoders are released, the process holds no CUDA
/// context.
#[test]
fn nvenc_encodes_constrained_baseline_and_releases_the_gpu() {
    if !nvenc::compiled_in() {
        return;
    }
    // Nothing has run yet in this test binary that touches CUDA.
    assert!(
        !libcuda_mapped(),
        "libcuda was mapped before anything in this test used it"
    );
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    assert!(
        !maps.contains("libnvidia-encode"),
        "libnvidia-encode was mapped before anything in this test used it"
    );
    drop(maps);

    let guess = nvenc::likely();
    eprintln!("guess: likely={}\n{}", guess.likely, guess.reason);

    // Building the factory list is what a call does. It must neither load the driver nor make a
    // context, so it answers from files.
    let backends: Vec<VideoEncoderBackend> =
        VideoEncoderBackend::list_available().into_iter().collect();
    eprintln!("backends: {backends:?}");
    assert_eq!(
        backends.contains(&VideoEncoderBackend::Nvenc),
        guess.likely,
        "the factory list disagrees with the file-only guess"
    );
    assert!(
        !libcuda_mapped(),
        "building the encoder factory list mapped libcuda"
    );

    // The probe: the first share's hook.
    let probe = nvenc::probe();
    eprintln!(
        "probe: available={} av1={} device={}\n{}",
        probe.available, probe.av1_supported, probe.device, probe.report
    );
    assert!(probe.probed);
    // The caps a share's top layer is capped to (NV_ENC_CAPS_WIDTH_MAX/HEIGHT_MAX).
    eprintln!("probe caps: {}x{}", probe.max_width, probe.max_height);
    if !probe.available {
        assert!(
            !required(),
            "no NVENC H.264 encoder, and SEMAPHORE_NVENC_REQUIRED=1:\n{}",
            probe.report
        );
        eprintln!("SKIPPED: no NVENC H.264 encoder here\n{}", probe.report);
        return;
    }
    assert!(
        probe.max_width >= 1920 && probe.max_height >= 1080,
        "an encoder that takes 1080p reports its caps: {}x{}",
        probe.max_width,
        probe.max_height
    );
    assert!(
        openh264::own_encoder().is_some(),
        "the probe found NVENC but own_encoder() says there is none"
    );
    assert_eq!(openh264::needed(), openh264::own_encoder().is_none());

    // The probe destroys its temporary context before it returns.
    if let Some(listed) = cuda_process_listed_after_release() {
        assert!(
            !listed,
            "the probe left a CUDA context: nvidia-smi lists this process"
        );
    } else {
        eprintln!("nvidia-smi is unavailable; checking /proc/self/maps only");
    }

    // Past 256 frames, so pic_order_cnt_lsb (8 bits) and frame_num wrap before the keyframe
    // request.
    let run = Run {
        frames: 300,
        keyframe_request: 290,
    };
    // NVENC has no simulcast of its own: each layer gets its own encoder, and so its own CUDA
    // context reference.
    let layers = vec![
        layer(640, 360, 30, 800_000),
        layer(1280, 720, 30, 2_500_000),
    ];
    // Watch the driver's process list while the encoders run. The check after the release can
    // only show an absence; this shows it also sees a live context, so that absence means
    // something.
    let watching = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let watcher = {
        let watching = watching.clone();
        std::thread::spawn(move || {
            let mut seen = None;
            while watching.load(std::sync::atomic::Ordering::Relaxed) {
                match our_cuda_process_listed() {
                    Some(true) => {
                        seen = Some(true);
                        break;
                    }
                    Some(false) => seen = Some(false),
                    None => {
                        seen = None;
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            seen
        })
    };
    let result = video_encoder_probe::encode(&EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Nvenc,
        screenshare: true,
        layers: layers.clone(),
        frames: run.frames,
        keyframe_requests: vec![run.keyframe_request],
        profile_level_id: String::new(),
    })
    .expect("encode with NVENC");
    watching.store(false, std::sync::atomic::Ordering::Relaxed);
    if let Some(seen) = watcher.join().unwrap() {
        assert!(
            seen,
            "nvidia-smi never listed the encoding process's CUDA context"
        );
    }
    eprintln!("implementation: {}", result.implementation);
    for (index, layer) in layers.iter().enumerate() {
        let frames: Vec<&EncoderProbeFrame> = result
            .frames
            .iter()
            .filter(|f| f.simulcast_index as usize == index)
            .collect();
        check_layer(run, index, layer, &frames);
    }

    // The real-world failure this fix comes from: a 3440x1440 share at 60 fps under a negotiated
    // level of 5.1 (42e033). 215x90 macroblocks at 60 fps is 1,161,000 MB/s, past level 5.1's
    // 983,040, and NVENC refused InitEncode with NV_ENC_ERR_INVALID_PARAM (error 8, which made
    // the app switch the share to VP8). The encoder must raise the level to 5.2 and encode.
    const WIDE: Run = Run {
        frames: 12,
        keyframe_request: 6,
    };
    let wide = vec![layer(3440, 1440, 60, 17_300_000)];
    let _ = livekit::webrtc::native::diagnostics::take_encoder_diagnostics();
    let result = video_encoder_probe::encode(&EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Nvenc,
        screenshare: true,
        layers: wide.clone(),
        frames: WIDE.frames,
        keyframe_requests: vec![WIDE.keyframe_request],
        profile_level_id: "42e033".into(),
    })
    .expect("NVENC must accept 3440x1440@60 at level 5.1 by raising the level");
    eprintln!("ultrawide implementation: {}", result.implementation);
    let frames: Vec<&EncoderProbeFrame> = result.frames.iter().collect();
    check_layer(WIDE, 0, &wide[0], &frames);
    let lines = livekit::webrtc::native::diagnostics::take_encoder_diagnostics();
    assert!(
        lines
            .iter()
            .any(|line| line == "encoder H264: level raised from 5.1 to 5.2 for 3440x1440@60"),
        "{lines:?}"
    );

    // Every encoder is released (encode returned after Release and dropped them). The driver's
    // own process list is the ground truth: no CUDA context remains, not merely no reference in
    // our singleton.
    if let Some(listed) = cuda_process_listed_after_release() {
        assert!(
            !listed,
            "a CUDA context outlived the last NVENC encoder: nvidia-smi still lists this process"
        );
    } else {
        assert!(
            !required(),
            "nvidia-smi is unavailable, so this test cannot prove the context was released"
        );
        eprintln!(
            "nvidia-smi is unavailable; cannot prove the context was released (run with \
             NVIDIA_DRIVER_CAPABILITIES=compute,video,utility)"
        );
    }
}

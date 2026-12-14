//! The NVDEC H.264 decoder (x86 Linux): decoding what NVENC produces, picking NVDEC rather than
//! the software decoder, and leaving no CUDA context behind once the decoders and encoders are
//! gone.
//!
//! The test needs an NVIDIA GPU whose driver has NVDEC and NVENC, `/proc/driver/nvidia/version`,
//! and the driver's libraries. Without one it says so and passes, unless
//! `SEMAPHORE_NVENC_REQUIRED=1`. In Docker pass the GPU and its video/utility libraries:
//! `NATIVE_DOCKER_ARGS="--gpus all -e NVIDIA_DRIVER_CAPABILITIES=compute,video,utility"`. On real
//! hardware: `docs/nvenc-hardware-test.md`.
#![cfg(target_os = "linux")]

use std::process::Command;

use livekit::webrtc::native::nvenc;
use livekit::webrtc::native::video_decoder_probe::{self, DecoderProbe, DecoderProbeFrame};
use livekit::webrtc::native::video_encoder_probe::{self, EncoderProbe};
use livekit::webrtc::rtp_sender::VideoEncoderBackend;

mod common;
use common::h264::layer;

const FPS: u32 = 30;
/// Past 256 frames, so pic_order_cnt_lsb (8 bits) and frame_num wrap before the keyframe
/// request.
const FRAMES: u32 = 300;

fn required() -> bool {
    std::env::var("SEMAPHORE_NVENC_REQUIRED").as_deref() == Ok("1")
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

/// What the encode probe gives a frame, in the same order (`video_encoder_probe.cpp`).
fn rtp_timestamp(frame_index: u32) -> u32 {
    90_000 / FPS * frame_index + 1_000
}

/// Encodes 300 frames with NVENC, decodes them through the real decoder factory, and checks the
/// GPU context goes with the last decoder or encoder.
#[test]
fn nvdec_decodes_every_nvenc_frame_and_releases_the_gpu() {
    if !nvenc::compiled_in() {
        return;
    }
    // Nothing has run yet in this test binary that touches CUDA.
    assert!(
        !libcuda_mapped(),
        "libcuda was mapped before anything in this test used it"
    );

    let probe = nvenc::probe();
    if !probe.available {
        assert!(
            !required(),
            "no NVENC/NVDEC on this host, and SEMAPHORE_NVENC_REQUIRED=1:\n{}",
            probe.report
        );
        eprintln!("SKIPPED: no NVENC/NVDEC here\n{}", probe.report);
        return;
    }

    let layer = layer(1280, 720, FPS, 2_500_000);
    let encoded = video_encoder_probe::encode(&EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Nvenc,
        screenshare: true,
        layers: vec![layer.clone()],
        frames: FRAMES,
        keyframe_requests: vec![FRAMES - 10],
        profile_level_id: String::new(),
    })
    .expect("encode with NVENC");
    assert_eq!(
        encoded.frames.len(),
        FRAMES as usize,
        "one encoded frame per input"
    );

    // The encoders are dropped by now (the probe returns after Release and destruction). Decode
    // their bitstream through the factory the peer connections use.
    let mut frames: Vec<DecoderProbeFrame> = encoded
        .frames
        .iter()
        .map(|frame| DecoderProbeFrame {
            data: frame.data.clone(),
            rtp_timestamp: rtp_timestamp(frame.frame_index),
            keyframe: frame.keyframe,
        })
        .collect();
    // NVDEC holds one picture back until the next one arrives: one more packet (the stream's IDR
    // again) releases the last frame. Its own timestamp is the only extra one.
    let flush_timestamp = rtp_timestamp(FRAMES);
    frames.push(DecoderProbeFrame {
        data: encoded.frames[0].data.clone(),
        rtp_timestamp: flush_timestamp,
        keyframe: true,
    });
    let decoded = video_decoder_probe::decode(&DecoderProbe {
        codec: "H264".into(),
        width: layer.width,
        height: layer.height,
        frames,
    })
    .expect("decode with NVDEC");

    eprintln!(
        "implementation: {} (hardware: {})",
        decoded.implementation, decoded.hardware_accelerated
    );
    if !decoded.implementation.contains("NVIDIA") {
        assert!(
            !required(),
            "the factory picked {} instead of NVDEC",
            decoded.implementation
        );
        eprintln!(
            "SKIPPED: NVDEC is unavailable ({}); check the driver's video libraries",
            decoded.implementation
        );
        return;
    }
    assert!(
        decoded.hardware_accelerated,
        "{} is not hardware accelerated",
        decoded.implementation
    );

    assert!(
        decoded.frames.len() >= FRAMES as usize,
        "{} frames decoded for {FRAMES} input frames",
        decoded.frames.len()
    );
    // NVDEC reports the first decoded picture twice (upstream NvDecoder behaviour); every input
    // timestamp still has to come back.
    let mut timestamps: Vec<u32> = decoded.frames.iter().map(|f| f.rtp_timestamp).collect();
    timestamps.sort_unstable();
    timestamps.dedup();
    let mut expected: Vec<u32> = (0..FRAMES).map(rtp_timestamp).collect();
    expected.sort_unstable();
    let missing: Vec<u32> = expected
        .iter()
        .copied()
        .filter(|timestamp| timestamps.binary_search(timestamp).is_err())
        .collect();
    let extra: Vec<u32> = timestamps
        .iter()
        .copied()
        .filter(|timestamp| expected.binary_search(timestamp).is_err())
        .collect();
    let unexpected_extra: Vec<u32> = extra
        .iter()
        .copied()
        .filter(|timestamp| *timestamp != flush_timestamp)
        .collect();
    assert!(
        missing.is_empty() && unexpected_extra.is_empty(),
        "missing {missing:?}, unexpected extra {unexpected_extra:?}"
    );
    for frame in &decoded.frames {
        assert_eq!(
            (frame.width, frame.height),
            (layer.width, layer.height),
            "decoded frame {} is {}x{}, not {}x{}",
            frame.rtp_timestamp,
            frame.width,
            frame.height,
            layer.width,
            layer.height
        );
    }

    // The decoders and encoders are all released (the probe returns after Release and
    // destruction). The driver's own process list is the ground truth: no CUDA context remains,
    // not merely no reference in our singleton.
    if let Some(listed) = cuda_process_listed_after_release() {
        assert!(
            !listed,
            "a CUDA context outlived the last NVDEC decoder and NVENC encoder: nvidia-smi still \
             lists this process"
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

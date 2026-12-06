//! Cisco's OpenH264, loaded at runtime, through the encoder factory the peer connections use.
//!
//! Needs the pinned library: `SEMAPHORE_OPENH264_PATH=$(native/scripts/fetch-openh264.sh)`. Without
//! it the test says so and passes, unless `SEMAPHORE_OPENH264_REQUIRED=1` (CI sets it).
//!
//! The checks, on every simulcast layer:
//! - each SPS is Baseline (profile_idc 66) with constraint_set1, so Constrained Baseline, with SPS
//!   id 0 and the layer's size;
//! - slices are I or P only, and every input frame comes out once, in input order, so nothing is
//!   reordered or held back;
//! - the first frame and a requested keyframe (a PLI) are IDRs carrying SPS and PPS, and no other
//!   frame is: there are no periodic keyframes.

use livekit::webrtc::native::video_encoder_probe::{
    self, EncoderProbe, EncoderProbeFrame, EncoderProbeLayer,
};
use livekit::webrtc::peer_connection_factory::PeerConnectionFactory;
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use livekit::webrtc::video_codec::VideoCodec;
use semaphore_media_livekit::openh264;

const FRAMES: u32 = 45;
const KEYFRAME_REQUEST: u32 = 30;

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
    let result = video_encoder_probe::encode(&probe(false, layers.clone(), FRAMES))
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
        check_layer(index, layer, &frames);
    }

    // Screen-content mode (a 15 fps share), one layer.
    let detail = vec![layer(1280, 720, 15, 2_000_000)];
    let result =
        video_encoder_probe::encode(&probe(true, detail.clone(), FRAMES)).expect("screen content");
    let frames: Vec<&EncoderProbeFrame> = result.frames.iter().collect();
    check_layer(0, &detail[0], &frames);
}

fn layer(width: u32, height: u32, fps: u32, bps: u32) -> EncoderProbeLayer {
    EncoderProbeLayer {
        width,
        height,
        max_bitrate_bps: bps,
        max_framerate: fps,
    }
}

fn probe(screenshare: bool, layers: Vec<EncoderProbeLayer>, frames: u32) -> EncoderProbe {
    EncoderProbe {
        codec: "H264".into(),
        backend: VideoEncoderBackend::Software,
        screenshare,
        layers,
        frames,
        keyframe_requests: vec![KEYFRAME_REQUEST],
    }
}

fn check_layer(index: usize, layer: &EncoderProbeLayer, frames: &[&EncoderProbeFrame]) {
    let what = format!("layer {index} ({}x{})", layer.width, layer.height);
    let order: Vec<u32> = frames.iter().map(|f| f.frame_index).collect();
    let expected: Vec<u32> = (0..FRAMES).collect();
    assert_eq!(order, expected, "{what}: every frame once, in input order");

    for frame in frames {
        let at = format!("{what}, frame {}", frame.frame_index);
        assert_eq!(
            (frame.width, frame.height),
            (layer.width, layer.height),
            "{at}"
        );
        let nals = nal_units(&frame.data);
        assert!(!nals.is_empty(), "{at}: no NAL units");
        let types: Vec<u8> = nals.iter().map(|nal| nal[0] & 0x1f).collect();
        let should_be_key = frame.frame_index == 0 || frame.frame_index == KEYFRAME_REQUEST;
        assert_eq!(
            frame.keyframe, should_be_key,
            "{at}: keyframe flag, NAL types {types:?}"
        );
        if should_be_key {
            let sps = types.iter().position(|&t| t == 7).expect("an SPS");
            let pps = types.iter().position(|&t| t == 8).expect("a PPS");
            let idr = types.iter().position(|&t| t == 5).expect("an IDR slice");
            assert!(
                sps < idr && pps < idr,
                "{at}: SPS and PPS before the IDR: {types:?}"
            );
        } else {
            assert!(!types.contains(&5), "{at}: an unrequested IDR: {types:?}");
        }
        for nal in &nals {
            let rbsp = unescape(&nal[1..]);
            match nal[0] & 0x1f {
                7 => check_sps(&at, &rbsp, layer),
                1 | 5 => {
                    let mut bits = Bits::new(&rbsp);
                    let _first_mb = bits.ue();
                    let slice_type = bits.ue() % 5;
                    assert!(
                        slice_type == 0 || slice_type == 2,
                        "{at}: slice type {slice_type}, only P (0) and I (2) are allowed"
                    );
                }
                _ => {}
            }
        }
    }
}

fn check_sps(at: &str, rbsp: &[u8], layer: &EncoderProbeLayer) {
    let mut bits = Bits::new(rbsp);
    let profile_idc = bits.u(8);
    let constraints = bits.u(8);
    let _level = bits.u(8);
    assert_eq!(profile_idc, 66, "{at}: profile_idc");
    assert_ne!(
        constraints & 0x40,
        0,
        "{at}: constraint_set1 (Constrained Baseline): {constraints:#04x}"
    );
    assert_eq!(bits.ue(), 0, "{at}: SPS id");
    let _log2_max_frame_num = bits.ue();
    let poc_type = bits.ue();
    match poc_type {
        0 => {
            bits.ue();
        }
        2 => {}
        other => panic!("{at}: pic_order_cnt_type {other}"),
    }
    let _max_refs = bits.ue();
    let _gaps = bits.u(1);
    let width_mbs = bits.ue() + 1;
    let height_units = bits.ue() + 1;
    let frame_mbs_only = bits.u(1);
    assert_eq!(frame_mbs_only, 1, "{at}: progressive only");
    let _direct_8x8 = bits.u(1);
    let (mut crop_x, mut crop_y) = (0, 0);
    if bits.u(1) == 1 {
        let (left, right, top, bottom) = (bits.ue(), bits.ue(), bits.ue(), bits.ue());
        crop_x = 2 * (left + right);
        crop_y = 2 * (top + bottom);
    }
    assert_eq!(
        (width_mbs * 16 - crop_x, height_units * 16 - crop_y),
        (layer.width, layer.height),
        "{at}: SPS size"
    );
}

/// The NAL units of an Annex B stream, headers included.
fn nal_units(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(n, &start)| {
            let mut end = starts.get(n + 1).map_or(data.len(), |&next| next - 3);
            while end > start && data[end - 1] == 0 {
                end -= 1;
            }
            &data[start..end]
        })
        .collect()
}

/// Drops emulation-prevention bytes (00 00 03 -> 00 00).
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0;
    for &byte in data {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn bit(&mut self) -> u32 {
        let byte = self
            .data
            .get(self.pos / 8)
            .copied()
            .expect("read past the NAL unit");
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        u32::from(bit)
    }

    fn u(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |acc, _| (acc << 1) | self.bit())
    }

    /// Exp-Golomb.
    fn ue(&mut self) -> u32 {
        let mut zeros = 0;
        while self.bit() == 0 {
            zeros += 1;
            assert!(zeros < 32, "bad Exp-Golomb code");
        }
        (1 << zeros) - 1 + self.u(zeros)
    }
}

//! H.264 bitstream checks shared by the encoder smoke tests (`openh264_smoke`, `vaapi_smoke`).

#![allow(dead_code)]

use livekit::webrtc::native::video_encoder_probe::{EncoderProbeFrame, EncoderProbeLayer};

/// One encode's shape: how many input frames, and the frame a keyframe was asked for at (as a
/// PLI does). Frame 0 is always a keyframe.
#[derive(Clone, Copy)]
pub struct Run {
    pub frames: u32,
    pub keyframe_request: u32,
}

pub fn layer(width: u32, height: u32, fps: u32, bps: u32) -> EncoderProbeLayer {
    EncoderProbeLayer {
        width,
        height,
        max_bitrate_bps: bps,
        max_framerate: fps,
    }
}

/// What the SPS says about the slice headers that follow it.
#[derive(Clone, Copy)]
struct Sps {
    /// The SPS's level_idc: 52 for level 5.2.
    level_idc: u32,
    log2_max_frame_num: u32,
    /// `Some(log2_max_pic_order_cnt_lsb)` for pic_order_cnt_type 0.
    log2_max_poc_lsb: Option<u32>,
}

/// Checks one simulcast layer's frames:
/// - every input frame comes out once, in input order, at the layer's size;
/// - the SPS is Constrained Baseline (profile_idc 66, constraint_set1), SPS id 0, progressive;
/// - the PPS uses CAVLC (Baseline has no CABAC);
/// - slices are I or P only;
/// - the first frame and the requested keyframe are IDRs with SPS and PPS before them, and no
///   other frame is (no periodic keyframes);
/// - frame_num counts up by one per frame from each IDR, wrapping at its field width, and the
///   picture order count (type 0) goes up by the same step every frame, wrapping the same way.
pub fn check_layer(
    run: Run,
    index: usize,
    layer: &EncoderProbeLayer,
    frames: &[&EncoderProbeFrame],
) {
    let what = format!("layer {index} ({}x{})", layer.width, layer.height);
    let mut sps: Option<Sps> = None;
    // frame_num counts reference pictures; the POC counts every picture.
    let mut last_ref_frame_num: Option<u32> = None;
    let mut last_poc_lsb: Option<u32> = None;
    let mut poc_step: Option<u32> = None;
    let order: Vec<u32> = frames.iter().map(|f| f.frame_index).collect();
    let expected: Vec<u32> = (0..run.frames).collect();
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
        let should_be_key = frame.frame_index == 0 || frame.frame_index == run.keyframe_request;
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
        let mut first_slice = true;
        for nal in &nals {
            let rbsp = unescape(&nal[1..]);
            let nal_type = nal[0] & 0x1f;
            match nal_type {
                7 => sps = Some(check_sps(&at, &rbsp, layer)),
                8 => check_pps(&at, &rbsp),
                1 | 5 => {
                    let mut bits = Bits::new(&rbsp);
                    let first_mb = bits.ue();
                    let slice_type = bits.ue() % 5;
                    assert!(
                        slice_type == 0 || slice_type == 2,
                        "{at}: slice type {slice_type}, only P (0) and I (2) are allowed"
                    );
                    // The first slice of a frame: its frame_num and POC.
                    if first_mb != 0 || !first_slice {
                        continue;
                    }
                    first_slice = false;
                    let sps = sps.expect("an SPS before the first slice");
                    let _pps_id = bits.ue();
                    let frame_num = bits.u(sps.log2_max_frame_num);
                    if nal_type == 5 {
                        let _idr_pic_id = bits.ue();
                    }
                    let poc_lsb = sps.log2_max_poc_lsb.map(|width| bits.u(width));
                    let max_frame_num = 1u32 << sps.log2_max_frame_num;
                    if nal_type == 5 {
                        assert_eq!(frame_num, 0, "{at}: an IDR's frame_num");
                    } else if let Some(last) = last_ref_frame_num {
                        assert_eq!(
                            frame_num,
                            (last + 1) % max_frame_num,
                            "{at}: frame_num after reference frame {last}"
                        );
                    }
                    if nal[0] & 0x60 != 0 {
                        last_ref_frame_num = Some(frame_num);
                    }
                    if let (Some(lsb), Some(width)) = (poc_lsb, sps.log2_max_poc_lsb) {
                        let max = 1u32 << width;
                        if nal_type == 5 {
                            assert_eq!(lsb, 0, "{at}: an IDR's pic_order_cnt_lsb");
                        } else if let Some(last_lsb) = last_poc_lsb {
                            let step = (lsb + max - last_lsb) % max;
                            assert!(step > 0, "{at}: the picture order went back or stood still");
                            assert_eq!(
                                *poc_step.get_or_insert(step),
                                step,
                                "{at}: pic_order_cnt_lsb {lsb} after {last_lsb}"
                            );
                        }
                    }
                    last_poc_lsb = poc_lsb;
                }
                _ => {}
            }
        }
    }
}

fn check_sps(at: &str, rbsp: &[u8], layer: &EncoderProbeLayer) -> Sps {
    let mut bits = Bits::new(rbsp);
    let profile_idc = bits.u(8);
    let constraints = bits.u(8);
    let level_idc = bits.u(8);
    assert_eq!(profile_idc, 66, "{at}: profile_idc");
    assert_ne!(
        constraints & 0x40,
        0,
        "{at}: constraint_set1 (Constrained Baseline): {constraints:#04x}"
    );
    assert_eq!(bits.ue(), 0, "{at}: SPS id");
    let log2_max_frame_num = bits.ue() + 4;
    let poc_type = bits.ue();
    let log2_max_poc_lsb = match poc_type {
        0 => Some(bits.ue() + 4),
        2 => None,
        other => panic!("{at}: pic_order_cnt_type {other}"),
    };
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
    Sps {
        level_idc,
        log2_max_frame_num,
        log2_max_poc_lsb,
    }
}

fn check_pps(at: &str, rbsp: &[u8]) {
    let mut bits = Bits::new(rbsp);
    let _pps_id = bits.ue();
    let _sps_id = bits.ue();
    assert_eq!(
        bits.u(1),
        0,
        "{at}: entropy_coding_mode_flag (CABAC isn't Baseline)"
    );
}

/// The level_idc of the first SPS in an Annex B stream (52 for level 5.2).
pub fn sps_level_idc(data: &[u8]) -> Option<u32> {
    for nal in nal_units(data) {
        if nal[0] & 0x1f == 7 {
            let rbsp = unescape(&nal[1..]);
            return rbsp.get(2).map(|&level_idc| u32::from(level_idc));
        }
    }
    None
}

/// The NAL units of an Annex B stream, headers included.
pub fn nal_units(data: &[u8]) -> Vec<&[u8]> {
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

// Copyright 2025 LiveKit, Inc.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Semaphore patch: the H.264 level a stream needs, from ITU-T H.264 Table
//! A-1. See `webrtc-sys/include/livekit/h264_level.h`; every H.264 encoder we
//! ship uses the same figures.

/// The lowest level, as its SPS level_idc (40 for 4.0, 51 for 5.1), whose
/// Table A-1 limits cover `width` x `height` at `fps` (MaxFS and MaxMBPS) and
/// `bitrate_bps` (MaxBR, Constrained Baseline), capped at 6.2.
pub fn required_level_idc(width: u32, height: u32, fps: u32, bitrate_bps: u32) -> u32 {
    webrtc_sys::webrtc::ffi::h264_required_level_idc(width, height, fps, bitrate_bps)
}

/// max(`negotiated_level_idc`, the required level), capped at `max_level_idc`
/// (0 means 6.2). Records a diagnostic line when it raises the level.
pub fn encoder_level_idc(
    negotiated_level_idc: u32,
    width: u32,
    height: u32,
    fps: u32,
    bitrate_bps: u32,
    max_level_idc: u32,
) -> u32 {
    webrtc_sys::webrtc::ffi::h264_encoder_level_idc(
        negotiated_level_idc,
        width,
        height,
        fps,
        bitrate_bps,
        max_level_idc,
    )
}

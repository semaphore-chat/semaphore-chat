// Semaphore patch: the H.264 level a stream needs (ITU-T H.264 Annex A, Table
// A-1: MaxFS, MaxMBPS and MaxBR), and the level an encoder must initialize
// with.
//
// An encoder has to use a level high enough for the frames it sends, whatever
// level the SDP negotiated: NVENC refused 3440x1440 at 60 fps under the
// negotiated level 5.1 (NV_ENC_ERR_INVALID_PARAM), because 215x90 macroblocks
// at 60 fps is 1,161,000 MB/s against level 5.1's 983,040. Browsers send above
// the negotiated level in the same situation, and receivers (the SFU, the
// recorder) follow the stream's level.

#ifndef LIVEKIT_H264_LEVEL_H_
#define LIVEKIT_H264_LEVEL_H_

#include <cstdint>
#include <string>

#include "api/video_codecs/h264_profile_level_id.h"

namespace livekit_ffi {

/// The SPS level_idc of a negotiated SDP level: 9 for level 1b, otherwise the
/// enum's value, which is ten times the level (51 for 5.1).
uint32_t h264_level_idc(webrtc::H264Level level);

/// The lowest level, as its level_idc, whose Table A-1 limits cover `width` x
/// `height` at `fps` (MaxFS and MaxMBPS) and `bitrate_bps` (MaxBR, for
/// Constrained Baseline), capped at 6.2. A `fps` or `bitrate_bps` of 0 ignores
/// that limit.
uint32_t h264_required_level_idc(uint32_t width,
                                 uint32_t height,
                                 uint32_t fps,
                                 uint32_t bitrate_bps);

/// The level an encoder uses: max(`negotiated_level_idc`, the required level),
/// capped at `max_level_idc` (0 means 6.2). A stream that needs more than the
/// negotiated level records one
/// `encoder H264: level raised from 5.1 to 5.2 for 3440x1440@60` diagnostic.
uint32_t h264_encoder_level_idc(uint32_t negotiated_level_idc,
                                uint32_t width,
                                uint32_t height,
                                uint32_t fps,
                                uint32_t bitrate_bps,
                                uint32_t max_level_idc);

/// "5.1" for 51, "1b" for 9, "unknown" for 0.
std::string h264_level_name(uint32_t level_idc);

}  // namespace livekit_ffi

#endif  // LIVEKIT_H264_LEVEL_H_

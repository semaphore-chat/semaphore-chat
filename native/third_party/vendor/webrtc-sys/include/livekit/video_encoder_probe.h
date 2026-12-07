// Semaphore patch: encodes synthetic frames through the encoder factory the
// peer connections use (backend selection, SimulcastEncoderAdapter and all),
// and returns the bitstream. For tests and diagnostics; see
// src/video_encoder_probe.rs.

#pragma once

#include "rust/cxx.h"

namespace livekit_ffi {
struct EncoderProbeConfig;
struct EncoderProbeResult;

EncoderProbeResult encode_probe(const EncoderProbeConfig& config);
}  // namespace livekit_ffi

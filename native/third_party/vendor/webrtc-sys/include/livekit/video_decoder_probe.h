// Semaphore patch: decodes frames through the decoder factory the peer
// connections use (NVDEC and its software fallback), and returns every decoded
// frame. For tests and diagnostics; see src/video_decoder_probe.rs.

#pragma once

#include "rust/cxx.h"

namespace livekit_ffi {
struct DecoderProbeConfig;
struct DecoderProbeResult;

DecoderProbeResult decode_probe(const DecoderProbeConfig& config);
}  // namespace livekit_ffi

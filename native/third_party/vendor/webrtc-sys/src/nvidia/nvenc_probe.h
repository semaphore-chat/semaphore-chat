// Semaphore patch: NVENC's probe, split out of the encoder factory so that building the factory
// list never initialises CUDA. See src/nvenc.rs and third_party/PATCHES.md.

#ifndef WEBRTC_NVIDIA_NVENC_PROBE_H_
#define WEBRTC_NVIDIA_NVENC_PROBE_H_

#include <string>
#include <vector>

namespace livekit_ffi {

enum class NvencState { kNotProbed, kAvailable, kUnavailable };

struct NvencProbeResult {
  NvencState state = NvencState::kNotProbed;
  // Whether the GPU can encode AV1 as well; only meaningful when available.
  bool av1_supported = false;
  // The GPU's name ("NVIDIA GeForce ..."), when the probe found one.
  std::string device;
  // The largest H.264 frame the GPU encodes (NV_ENC_CAPS_WIDTH_MAX and HEIGHT_MAX), when
  // available; 0 otherwise. Screen shares are capped to it before publishing, so libwebrtc
  // never configures the encoder with a frame it refuses.
  uint32_t max_width = 0;
  uint32_t max_height = 0;
  // One line per step, or why NVENC can't be used here.
  std::string report;
};

/// Probes once per process (blocking: it initialises CUDA and opens an encode session) and
/// returns the result; later calls return the first one. The temporary CUDA context and encode
/// session it makes are released before it returns.
NvencProbeResult ProbeNvenc();

/// What the probe found, without probing.
NvencProbeResult NvencProbeState();

/// Whether NVENC is likely to work, from files alone: /proc/driver/nvidia/version and the
/// loader's libcuda.so.1 and libnvidia-encode.so.1. Loads nothing. Computed once.
bool NvencLikely(std::string* reason = nullptr);

/// NvencLikely against another version file and library folders, not cached. For tests.
bool NvencLikelyIn(const std::string& proc_version,
                   const std::vector<std::string>& library_dirs,
                   std::string* reason = nullptr);

/// Whether NVDEC is likely to work, from files alone: /proc/driver/nvidia/version,
/// libcuda.so.1 and libnvcuvid.so.1. Loads nothing. Used by the decoder factory instead of
/// initialising CUDA there.
bool NvdecLikely();

}  // namespace livekit_ffi

#endif  // WEBRTC_NVIDIA_NVENC_PROBE_H_

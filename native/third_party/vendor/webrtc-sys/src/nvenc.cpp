// Semaphore patch: the cxx side of src/nvenc.rs.

#include "livekit/nvenc.h"

#include <string>
#include <vector>

#include "webrtc-sys/src/nvenc.rs.h"

#if defined(USE_NVIDIA_VIDEO_CODEC)
#include "nvidia/nvenc_probe.h"
#endif

namespace livekit_ffi {

#if defined(USE_NVIDIA_VIDEO_CODEC)
namespace {
NvencProbe ToRust(const NvencProbeResult& result) {
  NvencProbe probe;
  probe.probed = result.state != NvencState::kNotProbed;
  probe.available = result.state == NvencState::kAvailable;
  probe.av1_supported = result.av1_supported;
  probe.device = rust::String(result.device);
  probe.max_width = result.max_width;
  probe.max_height = result.max_height;
  probe.report = rust::String(result.report);
  return probe;
}
}  // namespace

bool nvenc_compiled_in() {
  return true;
}

NvencProbe nvenc_probe() {
  return ToRust(ProbeNvenc());
}

NvencProbe nvenc_probe_state() {
  return ToRust(NvencProbeState());
}

NvencGuess nvenc_likely() {
  std::string reason;
  NvencGuess guess;
  guess.likely = NvencLikely(&reason);
  guess.reason = rust::String(reason);
  return guess;
}

NvencGuess nvenc_likely_in(
    rust::Str proc_version,
    rust::Slice<const rust::String> library_dirs) {
  std::vector<std::string> dirs;
  for (const rust::String& dir : library_dirs) {
    dirs.push_back(std::string(dir));
  }
  std::string reason;
  NvencGuess guess;
  guess.likely =
      NvencLikelyIn(std::string(proc_version), dirs, &reason);
  guess.reason = rust::String(reason);
  return guess;
}
#else
namespace {
NvencProbe NotCompiledIn() {
  NvencProbe probe;
  probe.probed = true;
  probe.available = false;
  probe.max_width = 0;
  probe.max_height = 0;
  probe.report = rust::String("this build has no NVENC encoder");
  return probe;
}
}  // namespace

bool nvenc_compiled_in() {
  return false;
}

NvencProbe nvenc_probe() {
  return NotCompiledIn();
}

NvencProbe nvenc_probe_state() {
  return NotCompiledIn();
}

NvencGuess nvenc_likely() {
  NvencGuess guess;
  guess.likely = false;
  guess.reason = rust::String("this build has no NVENC encoder");
  return guess;
}

NvencGuess nvenc_likely_in(rust::Str, rust::Slice<const rust::String>) {
  return nvenc_likely();
}
#endif

}  // namespace livekit_ffi

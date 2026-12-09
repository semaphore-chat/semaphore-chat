// Semaphore patch: the cxx side of src/vaapi.rs.

#include "livekit/vaapi.h"

#include "webrtc-sys/src/vaapi.rs.h"

#if defined(USE_VAAPI_VIDEO_CODEC)
#include "vaapi/vaapi_display_drm.h"
#endif

namespace livekit_ffi {

#if defined(USE_VAAPI_VIDEO_CODEC)
namespace {
VaapiProbe ToRust(const VaapiProbeResult& result) {
  VaapiProbe probe;
  probe.probed = result.state != VaapiState::kNotProbed;
  probe.available = result.state == VaapiState::kAvailable;
  probe.device = rust::String(result.device);
  probe.vendor = rust::String(result.vendor);
  probe.max_width = result.max_width;
  probe.max_height = result.max_height;
  probe.report = rust::String(result.report);
  return probe;
}
}  // namespace

bool vaapi_compiled_in() {
  return true;
}

VaapiProbe vaapi_probe() {
  return ToRust(ProbeVaapi());
}

VaapiProbe vaapi_probe_state() {
  return ToRust(VaapiProbeState());
}

VaapiGuess vaapi_likely() {
  std::string reason;
  VaapiGuess guess;
  guess.likely = VaapiLikely(&reason);
  guess.reason = rust::String(reason);
  return guess;
}

VaapiGuess vaapi_likely_in(rust::Str sys_class_drm,
                           rust::Slice<const rust::String> driver_dirs,
                           rust::Str driver_name) {
  std::vector<std::string> dirs;
  for (const rust::String& dir : driver_dirs) {
    dirs.push_back(std::string(dir));
  }
  std::string reason;
  VaapiGuess guess;
  guess.likely = VaapiLikelyIn(std::string(sys_class_drm), dirs,
                               std::string(driver_name), &reason);
  guess.reason = rust::String(reason);
  return guess;
}

rust::Vec<VaapiCandidate> vaapi_candidates() {
  rust::Vec<VaapiCandidate> candidates;
  for (const VaapiNode& node : VaapiCandidates()) {
    VaapiCandidate candidate;
    candidate.device = rust::String(node.device);
    candidate.kernel_driver = rust::String(node.kernel_driver);
    candidates.push_back(std::move(candidate));
  }
  return candidates;
}

void vaapi_set_preferred_device(rust::String device) {
  SetVaapiPreferredDevice(std::string(device));
}
#else
namespace {
VaapiProbe NotCompiledIn(bool probed) {
  VaapiProbe probe;
  probe.probed = probed;
  probe.available = false;
  probe.max_width = 0;
  probe.max_height = 0;
  probe.report = rust::String("this build has no VA-API encoder");
  return probe;
}
}  // namespace

bool vaapi_compiled_in() {
  return false;
}

VaapiProbe vaapi_probe() {
  return NotCompiledIn(true);
}

VaapiProbe vaapi_probe_state() {
  return NotCompiledIn(true);
}

VaapiGuess vaapi_likely() {
  VaapiGuess guess;
  guess.likely = false;
  guess.reason = rust::String("this build has no VA-API encoder");
  return guess;
}

VaapiGuess vaapi_likely_in(rust::Str, rust::Slice<const rust::String>,
                           rust::Str) {
  return vaapi_likely();
}

rust::Vec<VaapiCandidate> vaapi_candidates() {
  return rust::Vec<VaapiCandidate>();
}

void vaapi_set_preferred_device(rust::String) {}
#endif

}  // namespace livekit_ffi

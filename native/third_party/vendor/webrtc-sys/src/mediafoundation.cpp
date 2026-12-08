// Semaphore patch: the cxx side of src/mediafoundation.rs.

#include "livekit/mediafoundation.h"

#include <cstdint>

#include "mediafoundation/mediafoundation_common.h"
#include "webrtc-sys/src/mediafoundation.rs.h"

namespace livekit_ffi {

namespace {

MediaFoundationProbe ToRust(const mediafoundation::ProbeResult& result) {
  MediaFoundationProbe probe;
  probe.probed = result.probed;
  probe.available = result.available;
  probe.hardware = result.hardware;
  probe.encoder = rust::String(result.encoder);
  probe.report = rust::String(result.report);
  return probe;
}

}  // namespace

bool mediafoundation_compiled_in() {
  return true;
}

bool mediafoundation_available() {
  return mediafoundation::Available();
}

bool mediafoundation_exists() {
  return mediafoundation::Exists();
}

rust::String mediafoundation_encoder() {
  return rust::String(mediafoundation::EncoderName());
}

MediaFoundationProbe mediafoundation_probe() {
  return ToRust(mediafoundation::Probe());
}

MediaFoundationProbe mediafoundation_probe_state() {
  return ToRust(mediafoundation::ProbeState());
}

bool mediafoundation_probe_pending() {
  return mediafoundation::ProbePending();
}

uint64_t mediafoundation_activation_count() {
  return static_cast<uint64_t>(mediafoundation::ActivationCount());
}

rust::String mediafoundation_last_error() {
  return rust::String(mediafoundation::LastError());
}

}  // namespace livekit_ffi

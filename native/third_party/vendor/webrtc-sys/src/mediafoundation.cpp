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

rust::Vec<MediaFoundationEncoder> mediafoundation_encoders() {
  rust::Vec<MediaFoundationEncoder> encoders;
  for (const auto& summary : mediafoundation::Summaries()) {
    MediaFoundationEncoder encoder;
    encoder.hardware = summary.hardware;
    encoder.name = rust::String(summary.name);
    encoder.clsid = rust::String(summary.clsid);
    encoder.adapter = rust::String(summary.adapter);
    encoder.vendor_id = summary.vendor_id;
    encoders.push_back(std::move(encoder));
  }
  return encoders;
}

void mediafoundation_set_preferred_encoder(rust::Str label,
                                           rust::Str clsid,
                                           uint32_t vendor_id,
                                           rust::Str adapter) {
  mediafoundation::SetPreferredEncoder(std::string(label), std::string(clsid),
                                       vendor_id, std::string(adapter));
}

void mediafoundation_clear_preferred_encoder() {
  mediafoundation::ClearPreferredEncoder();
}

}  // namespace livekit_ffi

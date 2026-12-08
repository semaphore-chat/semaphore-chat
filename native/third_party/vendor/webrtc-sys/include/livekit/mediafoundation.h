// Semaphore patch: the Media Foundation H.264 encoder (Windows only). See
// src/mediafoundation.rs.

#pragma once

#include <cstdint>

#include "rust/cxx.h"

namespace livekit_ffi {
struct MediaFoundationProbe;

/// Whether this build has the encoder at all (Windows builds do).
bool mediafoundation_compiled_in();

/// Whether an H.264 encoder MFT is usable: what enumeration says before the
/// share-start probe, what the probe found after it. No MFT is activated.
bool mediafoundation_available();

/// Whether an H.264 encoder MFT exists, from the registry only (the probe is
/// ignored). Activates nothing.
bool mediafoundation_exists();

/// The encoder's friendly name ("NVIDIA H.264 Encoder MFT"), empty if none.
rust::String mediafoundation_encoder();

/// Activates and configures the best H.264 encoder MFT once per process.
/// Blocking: a hardware MFT gets a D3D11 device.
MediaFoundationProbe mediafoundation_probe();

/// What `mediafoundation_probe` found, without probing.
MediaFoundationProbe mediafoundation_probe_state();

/// Whether `mediafoundation_probe` has anything left to do.
bool mediafoundation_probe_pending();

/// MFT activation attempts so far; tests check that factory creation makes
/// none.
uint64_t mediafoundation_activation_count();

/// The last encoder failure: step, HRESULT in hex and the MFT's kind, empty
/// before one. Cleared by InitEncode; for a failing encode's panic message.
rust::String mediafoundation_last_error();
}  // namespace livekit_ffi

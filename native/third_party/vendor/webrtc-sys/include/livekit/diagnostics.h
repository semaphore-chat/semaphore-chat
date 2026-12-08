// Semaphore patch: encoder diagnostics for the app's voice log.
//
// A real Windows machine may be the only place a Media Foundation encoder
// misbehaves, so each encoder backend records what it did (factory setup, the
// encoder it made, every failure, keyframes) as one line here. Rust drains the
// ring (`take_encoder_diagnostics`, in webrtc.rs) and writes the lines to the
// voice log, whose level is independent of SEMAPHORE_LOG. Thread-safe and
// bounded: a log must never grow a share's memory.

#ifndef LIVEKIT_DIAGNOSTICS_H_
#define LIVEKIT_DIAGNOSTICS_H_

#include <string>

#include "rust/cxx.h"

namespace livekit_ffi {

/// Records one diagnostic line. Safe to call from any thread, with or without
/// a reader; the oldest lines are dropped past a few hundred.
void EncoderDiagnostic(const std::string& line);

/// The lines recorded since the last call; drains the ring.
rust::Vec<rust::String> take_encoder_diagnostics();

}  // namespace livekit_ffi

#endif  // LIVEKIT_DIAGNOSTICS_H_

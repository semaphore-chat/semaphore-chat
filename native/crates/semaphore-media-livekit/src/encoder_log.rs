//! Semaphore patch: the encoder diagnostics ring, written to the voice log.
//!
//! The C++ encoder factory and every Media Foundation, NVENC, VA-API and
//! OpenH264 encoder record one line per event (backend choice, formats,
//! InitEncode settings, the implementation made, failures with their step and
//! HRESULT, keyframes, a 10 s summary). Rust drains the ring here and writes
//! each line at info on the `voice` target, which `semaphore-app`'s logger
//! sends to `voice.log` whatever `SEMAPHORE_LOG` says.

/// The `log` target `semaphore-app` writes to `voice.log`.
const VOICE_TARGET: &str = "voice";

/// Writes the diagnostics recorded since the last drain, one line each. Bounded
/// by the ring; a no-op when nothing happened.
pub fn drain() {
    for line in livekit::webrtc::native::diagnostics::take_encoder_diagnostics() {
        log::info!(target: VOICE_TARGET, "{line}");
    }
}

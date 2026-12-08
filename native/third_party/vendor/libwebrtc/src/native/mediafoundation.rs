//! Semaphore patch: the Media Foundation H.264 encoder (Windows), probed only
//! when asked.
//!
//! The encoder factory lists H.264 when an encoder MFT exists, checking only
//! the registry (`MFTEnumEx`): no MFT is activated and no GPU device is made,
//! so a call that never shares its screen does no GPU work. Call [`probe`]
//! (it blocks) when a screen share starts; it activates the best MFT, creates
//! a D3D11 device for a hardware one, and negotiates H.264 Constrained
//! Baseline. If that fails, [`available`] turns false and the share falls back
//! to Cisco's OpenH264, as it does for VA-API on Linux.

use webrtc_sys::mediafoundation::ffi as sys_mf;

pub use sys_mf::{MediaFoundationEncoder as Encoder, MediaFoundationProbe as Probe};

/// Whether this build has the encoder at all (Windows builds do).
pub fn compiled_in() -> bool {
    sys_mf::mediafoundation_compiled_in()
}

/// Whether an H.264 encoder MFT is usable here: what enumeration says before
/// the probe, what the probe found after it. Activates nothing.
pub fn available() -> bool {
    sys_mf::mediafoundation_available()
}

/// Whether an H.264 encoder MFT exists, from the registry only: the probe is
/// ignored and nothing is activated. This is what the codec list follows.
pub fn exists() -> bool {
    sys_mf::mediafoundation_exists()
}

/// The encoder's friendly name ("NVIDIA H.264 Encoder MFT"), empty if none.
pub fn encoder() -> String {
    sys_mf::mediafoundation_encoder()
}

/// Probes once per process (blocking: activates an MFT and, for hardware,
/// creates a D3D11 device) and returns the first result.
pub fn probe() -> Probe {
    sys_mf::mediafoundation_probe()
}

/// What [`probe`] found, without probing: `probed` is false before it ran.
pub fn state() -> Probe {
    sys_mf::mediafoundation_probe_state()
}

/// Whether an encoder MFT exists and [`probe`] has not run.
pub fn probe_pending() -> bool {
    sys_mf::mediafoundation_probe_pending()
}

/// MFT activation attempts so far. Tests use it to prove that creating the
/// encoder factory activates nothing.
pub fn activation_count() -> u64 {
    sys_mf::mediafoundation_activation_count()
}

/// The last encoder failure: step, HRESULT in hex and the MFT's kind. Empty
/// before one; the encoder clears it in `InitEncode`.
pub fn last_error() -> String {
    sys_mf::mediafoundation_last_error()
}

/// Every H.264 encoder MFT, fresh from the registry, in the order the
/// automatic choice tries them. Activates nothing.
pub fn encoders() -> Vec<Encoder> {
    sys_mf::mediafoundation_encoders()
}

/// Tries this MFT first at the next share; the automatic order follows when it
/// fails. `adapter` and `vendor_id` identify the GPU across reboots, since
/// LUIDs change.
pub fn set_preferred_encoder(label: &str, clsid: &str, vendor_id: u32, adapter: &str) {
    sys_mf::mediafoundation_set_preferred_encoder(
        label.to_owned(),
        clsid.to_owned(),
        vendor_id,
        adapter.to_owned(),
    );
}

/// Back to the automatic order.
pub fn clear_preferred_encoder() {
    sys_mf::mediafoundation_clear_preferred_encoder();
}

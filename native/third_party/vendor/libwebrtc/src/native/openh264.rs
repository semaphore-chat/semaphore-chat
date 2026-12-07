//! Semaphore patch: Cisco's OpenH264 binary, loaded at runtime.
//!
//! While a library is loaded, the software encoder backend also produces H.264
//! Constrained Baseline, and hardware H.264 encoders fall back to it per
//! simulcast layer. The OpenH264 compiled into the prebuilt libwebrtc is never
//! used: only Cisco's own binary, downloaded separately, carries Cisco's patent
//! licence. Checking that the file is the expected one (its SHA-256) is the
//! caller's job; this only refuses a library of another major.minor version
//! than the headers the encoder was built against.

use std::path::Path;

use webrtc_sys::openh264::ffi as sys_oh;

/// Loads the OpenH264 library at `path` (a full path) for the rest of the
/// process and returns its version, e.g. "2.7.0". Loading the same path again
/// succeeds; another path once one is loaded fails. Peer connections created
/// afterwards offer H.264.
pub fn load(path: &Path) -> Result<String, String> {
    let path = path.to_str().ok_or_else(|| format!("{} is not valid UTF-8", path.display()))?;
    sys_oh::openh264_load(path).map_err(|e| e.what().to_owned())
}

/// The loaded library's version, if one is loaded.
pub fn version() -> Option<String> {
    let version = sys_oh::openh264_version();
    (!version.is_empty()).then_some(version)
}

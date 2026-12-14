//! Semaphore patch: the VA-API H.264 encoder (x86 Linux), probed only when
//! asked.
//!
//! The encoder factory lists no VA-API format until [`probe`] has found a
//! render node that encodes H.264 Constrained Baseline, so a peer connection
//! made before that offers nothing from VA-API, and nothing opens a VA display
//! or loads a VA driver. Call [`probe`] (it blocks) when the first share that
//! could use it starts. Render nodes driven by `nvidia-drm` are skipped before
//! `vaInitialize`: NVIDIA's VA driver only decodes, and initialising it builds
//! a CUDA context for the rest of the process.

use webrtc_sys::vaapi::ffi as sys_va;

pub use sys_va::{VaapiCandidate, VaapiGuess as Guess, VaapiProbe as Probe};

/// Whether this build has the VA-API encoder at all.
pub fn compiled_in() -> bool {
    sys_va::vaapi_compiled_in()
}

/// Probes once per process (blocking: it opens and initialises VA displays)
/// and returns what it found; later calls return the same.
pub fn probe() -> Probe {
    sys_va::vaapi_probe()
}

/// What [`probe`] found, without probing: `probed` is false before it ran.
pub fn state() -> Probe {
    sys_va::vaapi_probe_state()
}

/// Whether [`probe`] is likely to find an encoder, from files alone: a render
/// node on i915, xe, amdgpu or radeon (read from sysfs) with its VA driver
/// installed. Loads nothing and opens no device; computed once. Before the
/// probe has run, the encoder factory lists VA-API H.264 when this says so:
/// a peer connection offers only what was listed when it was made.
pub fn likely() -> Guess {
    sys_va::vaapi_likely()
}

/// [`likely`] against another sysfs DRM class folder, VA driver folders and
/// `LIBVA_DRIVER_NAME` (`""` when unset), not cached. For tests.
pub fn likely_in(sys_class_drm: &str, driver_dirs: &[String], driver_name: &str) -> Guess {
    sys_va::vaapi_likely_in(sys_class_drm, driver_dirs, driver_name)
}

/// Every render node a VA driver could serve here, from files alone: its
/// `/dev/dri` path and the kernel driver behind it. Nothing is opened or
/// loaded.
pub fn candidates() -> Vec<VaapiCandidate> {
    sys_va::vaapi_candidates().into_iter().collect()
}

/// The render node [`probe`] tries first; `""` keeps the `/dev/dri` order. A
/// node that fails falls through to the others.
pub fn set_preferred_device(device: &str) {
    sys_va::vaapi_set_preferred_device(device.to_owned());
}

//! Semaphore patch: the NVENC H.264 encoder, probed only when asked.
//!
//! The encoder factory lists no NVENC format until [`probe`] has found a GPU that
//! encodes H.264, so a peer connection made before that offers nothing from
//! NVENC, and building the factory starts no CUDA context. Call [`probe`] (it
//! blocks) when the first share that could use it starts. The probe releases
//! its temporary context; the encoders release the shared one when the last of
//! them is destroyed.

use webrtc_sys::nvenc::ffi as sys_nvenc;

pub use sys_nvenc::{NvencGuess as Guess, NvencProbe as Probe};

/// Whether this build has the NVENC encoder at all.
pub fn compiled_in() -> bool {
    sys_nvenc::nvenc_compiled_in()
}

/// Probes once per process (blocking: it initialises CUDA and opens an encode
/// session) and returns what it found; later calls return the same.
pub fn probe() -> Probe {
    sys_nvenc::nvenc_probe()
}

/// What [`probe`] found, without probing: `probed` is false before it ran.
pub fn state() -> Probe {
    sys_nvenc::nvenc_probe_state()
}

/// Whether [`probe`] is likely to find an encoder, from files alone:
/// `/proc/driver/nvidia/version` exists and `libcuda.so.1` and
/// `libnvidia-encode.so.1` are on the loader path. Loads nothing; computed
/// once. Before the probe has run, the encoder factory lists NVENC H.264 when
/// this says so: a peer connection offers only what was listed when it was
/// made.
pub fn likely() -> Guess {
    sys_nvenc::nvenc_likely()
}

/// [`likely`] against another version file and library folders, not cached.
/// For tests.
pub fn likely_in(proc_version: &str, library_dirs: &[String]) -> Guess {
    sys_nvenc::nvenc_likely_in(proc_version, library_dirs)
}

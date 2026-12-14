// Semaphore patch: the NVENC H.264 encoder (x86 Linux and Windows), probed only when asked.
// The encoder factory lists no NVIDIA format until `nvenc_probe` has found a GPU that encodes
// H.264, and nothing initialises CUDA before that, so a process that never shares its screen
// never touches the GPU.

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    #[derive(Debug, Clone)]
    pub struct NvencProbe {
        /// Whether the probe has run. Always true from `nvenc_probe`.
        pub probed: bool,
        /// A GPU encodes H.264: the factory lists it.
        pub available: bool,
        /// Whether that GPU also encodes AV1.
        pub av1_supported: bool,
        /// The GPU's name ("NVIDIA GeForce ...") when available.
        pub device: String,
        /// The largest H.264 frame it encodes (NV_ENC_CAPS_WIDTH_MAX/HEIGHT_MAX), when
        /// available; 0 otherwise. A screen share's top layer is capped to it.
        pub max_width: u32,
        pub max_height: u32,
        /// One line per step, or why NVENC can't be used here.
        pub report: String,
    }

    /// What files alone say about NVENC, without loading anything.
    #[derive(Debug, Clone)]
    pub struct NvencGuess {
        pub likely: bool,
        /// The version file and libraries found, or the first one missing.
        pub reason: String,
    }

    unsafe extern "C++" {
        include!("livekit/nvenc.h");

        /// Whether this build has the NVENC encoder at all (x86 with CUDA's headers at build
        /// time).
        fn nvenc_compiled_in() -> bool;

        /// Probes once per process (blocking: initialises CUDA and opens an encode session)
        /// and returns the result; later calls return the first one. The temporary CUDA
        /// context is released before it returns.
        fn nvenc_probe() -> NvencProbe;

        /// What the probe found, without probing.
        fn nvenc_probe_state() -> NvencProbe;

        /// Whether the probe is likely to find an encoder, from files alone
        /// (/proc/driver/nvidia/version and the loader's libcuda and libnvidia-encode):
        /// loads no library, opens no device. Computed once. Before the probe has run, the
        /// encoder factory lists NVENC H.264 when this says so.
        fn nvenc_likely() -> NvencGuess;

        /// `nvenc_likely` against another version file and library folders, not cached. For
        /// tests.
        fn nvenc_likely_in(
            proc_version: &str,
            library_dirs: &[String],
        ) -> NvencGuess;
    }
}

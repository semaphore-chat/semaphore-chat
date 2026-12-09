// Semaphore patch: the VA-API H.264 encoder (src/vaapi), probed only when asked.
// The encoder factory lists no VA-API format until `vaapi_probe` has found a
// render node that encodes H.264 Constrained Baseline; nothing opens a VA
// display before that, so a call that never shares its screen never loads a
// VA driver.

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    /// One render node that could encode with VA-API, from files alone.
    #[derive(Debug, Clone)]
    pub struct VaapiCandidate {
        /// "/dev/dri/renderD128".
        pub device: String,
        /// The kernel driver behind it ("i915", "xe", "amdgpu", "radeon").
        pub kernel_driver: String,
    }

    #[derive(Debug, Clone)]
    pub struct VaapiProbe {
        /// Whether the probe has run. Always true from `vaapi_probe`.
        pub probed: bool,
        /// A render node encodes H.264 Constrained Baseline: the factory lists it.
        pub available: bool,
        /// That render node ("/dev/dri/renderD128").
        pub device: String,
        /// Its VA driver's vendor string.
        pub vendor: String,
        /// The largest H.264 frame it takes (VAConfigAttribMaxPictureWidth/Height), when the
        /// driver says; 0 otherwise. A screen share's top layer is capped to it.
        pub max_width: u32,
        pub max_height: u32,
        /// One line per render node: what was found, or why it was skipped.
        pub report: String,
    }

    /// What files alone say about VA-API, without loading anything.
    #[derive(Debug, Clone)]
    pub struct VaapiGuess {
        pub likely: bool,
        /// One line per render node looked at.
        pub reason: String,
    }

    unsafe extern "C++" {
        include!("livekit/vaapi.h");

        /// Whether this build has the VA-API encoder at all (x86 Linux with
        /// libva's headers at build time).
        fn vaapi_compiled_in() -> bool;

        /// Probes once per process (blocking: opens and initialises VA displays)
        /// and returns the result; later calls return the first one. Render
        /// nodes on nvidia-drm are skipped before vaInitialize.
        fn vaapi_probe() -> VaapiProbe;

        /// What the probe found, without probing.
        fn vaapi_probe_state() -> VaapiProbe;

        /// Whether the probe is likely to find an encoder, from files alone
        /// (sysfs and the VA driver folders): loads no library, opens no
        /// device. Computed once. Before the probe has run, the encoder
        /// factory lists VA-API H.264 when this says so.
        fn vaapi_likely() -> VaapiGuess;

        /// `vaapi_likely` against another sysfs DRM class folder, VA driver
        /// folders and LIBVA_DRIVER_NAME ("" when unset), not cached. For tests.
        fn vaapi_likely_in(
            sys_class_drm: &str,
            driver_dirs: &[String],
            driver_name: &str,
        ) -> VaapiGuess;

        /// Every render node a VA driver could serve here, from files alone.
        /// Opens nothing.
        fn vaapi_candidates() -> Vec<VaapiCandidate>;

        /// The render node the next probe tries first; empty keeps /dev/dri order.
        fn vaapi_set_preferred_device(device: String);
    }
}

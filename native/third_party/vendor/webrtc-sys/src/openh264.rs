// Semaphore patch: Cisco's OpenH264 binary, loaded at runtime. While one is
// loaded, the software encoder backend also produces H264 Constrained
// Baseline (src/openh264). The OpenH264 compiled into the prebuilt libwebrtc
// is never used: only Cisco's own binary carries Cisco's patent licence.

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    unsafe extern "C++" {
        include!("livekit/openh264.h");

        /// Loads the library at `path` (a full path) for the rest of the
        /// process, and returns its version. The same path again is a no-op;
        /// another path once one is loaded is an error.
        fn openh264_load(path: &str) -> Result<String>;

        /// The loaded library's version, or "" when none is loaded.
        fn openh264_version() -> String;
    }
}

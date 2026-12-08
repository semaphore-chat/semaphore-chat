// Semaphore patch: the Media Foundation H.264 encoder on Windows, probed only
// when asked.
//
// The encoder factory lists H.264 when an encoder MFT exists (MFTEnumEx, no
// activation, no GPU device), so a call that never shares its screen does no
// GPU work. The app probes when a screen share starts: activating the MFT,
// creating a D3D11 device for a hardware one and negotiating its media types.
// A probe that fails makes both `needed` and the share's codec choice fall
// back to OpenH264, as VA-API does on Linux.

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    /// One H.264 encoder MFT, as the Video encoder setting lists it. Nothing
    /// is activated.
    #[derive(Debug, Clone)]
    pub struct MediaFoundationEncoder {
        /// NVENC, AMD's encoder or Quick Sync rather than Microsoft's software
        /// one.
        pub hardware: bool,
        /// The MFT's friendly name ("NVIDIA H.264 Encoder MFT").
        pub name: String,
        /// Its CLSID ("{...}"), stable across reboots.
        pub clsid: String,
        /// The DXGI adapter that drives it, empty for the software MFT.
        pub adapter: String,
        /// That adapter's PCI vendor id (0x10de NVIDIA, 0x8086 Intel, 0x1002
        /// AMD), 0 when unknown.
        pub vendor_id: u32,
    }

    #[derive(Debug, Clone)]
    pub struct MediaFoundationProbe {
        /// Whether the probe has run. Always true from `mediafoundation_probe`.
        pub probed: bool,
        /// An MFT can encode H.264 here (hardware or Microsoft's software one).
        pub available: bool,
        /// That MFT is a hardware encoder (NVENC, AMF, Quick Sync) rather than
        /// Microsoft's software encoder.
        pub hardware: bool,
        /// Its friendly name ("NVIDIA H.264 Encoder MFT").
        pub encoder: String,
        /// One line on what was found, or why nothing was.
        pub report: String,
    }

    unsafe extern "C++" {
        include!("livekit/mediafoundation.h");

        /// Whether this build has the encoder at all (Windows builds do).
        fn mediafoundation_compiled_in() -> bool;

        /// Whether an H.264 encoder MFT is usable: enumeration before the
        /// probe, the probe's result after it. Activates nothing.
        fn mediafoundation_available() -> bool;

        /// Whether an H.264 encoder MFT exists, from the registry only: the
        /// probe is ignored and nothing is activated.
        fn mediafoundation_exists() -> bool;

        /// The encoder's friendly name, empty if none.
        fn mediafoundation_encoder() -> String;

        /// Probes once per process (blocking: activates an MFT and, for
        /// hardware, creates a D3D11 device) and returns the first result.
        fn mediafoundation_probe() -> MediaFoundationProbe;

        /// What the probe found, without probing.
        fn mediafoundation_probe_state() -> MediaFoundationProbe;

        /// Whether an MFT exists and the probe has not run.
        fn mediafoundation_probe_pending() -> bool;

        /// MFT activation attempts so far. For tests: factory creation makes
        /// none.
        fn mediafoundation_activation_count() -> u64;

        /// The last encoder failure: step, HRESULT in hex and the MFT's kind.
        /// Empty before one; the encoder clears it in InitEncode.
        fn mediafoundation_last_error() -> String;

        /// Every H.264 encoder MFT, fresh from the registry, in the order the
        /// automatic choice tries them. Activates nothing.
        fn mediafoundation_encoders() -> Vec<MediaFoundationEncoder>;

        /// Tries this MFT first at the next share; the automatic order follows
        /// when it fails. `adapter` and `vendor_id` identify the GPU across
        /// reboots, since LUIDs change.
        fn mediafoundation_set_preferred_encoder(
            label: String,
            clsid: String,
            vendor_id: u32,
            adapter: String,
        );

        /// Back to the automatic order.
        fn mediafoundation_clear_preferred_encoder();
    }
}

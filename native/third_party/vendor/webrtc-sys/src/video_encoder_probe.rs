// Semaphore patch: encodes synthetic frames through the same encoder factory
// the peer connections use, and returns every encoded frame. Tests check the
// bitstream with it (profile, frame types, keyframes on request) without a
// peer connection or a network.

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    /// One simulcast layer, in the order the encoder is given them.
    #[derive(Debug, Clone)]
    pub struct EncoderProbeLayer {
        pub width: u32,
        pub height: u32,
        pub max_bitrate_bps: u32,
        pub max_framerate: u32,
    }

    #[derive(Debug, Clone)]
    pub struct EncoderProbeConfig {
        /// "H264" or "VP8".
        pub codec: String,
        pub backend: VideoEncoderBackend,
        /// Screen-share content mode rather than camera.
        pub screenshare: bool,
        pub layers: Vec<EncoderProbeLayer>,
        pub frames: u32,
        /// Frame indices at which every layer is asked for a keyframe, as a
        /// PLI does. Frame 0 always asks.
        pub keyframe_requests: Vec<u32>,
        /// The negotiated `profile-level-id` the encoder is given, e.g.
        /// "42e033" for level 5.1. Empty keeps the factory's own (level 3.1).
        pub profile_level_id: String,
    }

    #[derive(Debug, Clone)]
    pub struct EncoderProbeFrame {
        /// The input frame it encodes.
        pub frame_index: u32,
        pub simulcast_index: u32,
        pub width: u32,
        pub height: u32,
        pub keyframe: bool,
        /// Annex B (start codes) for H264.
        pub data: Vec<u8>,
    }

    #[derive(Debug, Clone)]
    pub struct EncoderProbeResult {
        /// The encoder's implementation name, as WebRTC stats report it.
        pub implementation: String,
        /// In output order.
        pub frames: Vec<EncoderProbeFrame>,
    }

    extern "C++" {
        include!("livekit/webrtc.h");

        type VideoEncoderBackend = crate::webrtc::ffi::VideoEncoderBackend;
    }

    unsafe extern "C++" {
        include!("livekit/video_encoder_probe.h");

        fn encode_probe(config: &EncoderProbeConfig) -> Result<EncoderProbeResult>;

        /// `encode_probe` for an encoder marked for the tap `tap`, with the
        /// layers at the indices in `inactive_layers` switched off.
        fn encode_probe_tapped(
            config: &EncoderProbeConfig,
            tap: u64,
            inactive_layers: &[u32],
        ) -> Result<EncoderProbeResult>;
    }
}

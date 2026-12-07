// Semaphore patch: decodes frames through the same decoder factory the peer
// connections use (NVDEC and its software fallback), and returns every decoded
// frame. Tests check that NVDEC is the decoder picked and that every frame
// comes back, without a peer connection or a network.

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    #[derive(Debug, Clone)]
    pub struct DecoderProbeFrame {
        /// Annex B (start codes) for H264.
        pub data: Vec<u8>,
        pub rtp_timestamp: u32,
        /// An IDR with SPS and PPS before it.
        pub keyframe: bool,
    }

    #[derive(Debug, Clone)]
    pub struct DecoderProbeConfig {
        /// "H264".
        pub codec: String,
        /// The stream's size, as the encoder settings declare it.
        pub width: u32,
        pub height: u32,
        /// In decode order.
        pub frames: Vec<DecoderProbeFrame>,
    }

    #[derive(Debug, Clone)]
    pub struct DecoderProbeOutputFrame {
        pub width: u32,
        pub height: u32,
        pub rtp_timestamp: u32,
    }

    #[derive(Debug, Clone)]
    pub struct DecoderProbeResult {
        /// The decoder's implementation name, as WebRTC stats report it.
        pub implementation: String,
        pub hardware_accelerated: bool,
        /// In output order.
        pub frames: Vec<DecoderProbeOutputFrame>,
    }

    unsafe extern "C++" {
        include!("livekit/video_decoder_probe.h");

        fn decode_probe(config: &DecoderProbeConfig) -> Result<DecoderProbeResult>;
    }
}

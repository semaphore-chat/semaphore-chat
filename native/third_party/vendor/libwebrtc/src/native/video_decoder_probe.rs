//! Semaphore patch: decodes frames through the decoder factory the peer
//! connections use (NVDEC and its software fallback), and returns every
//! decoded frame, for tests and diagnostics.

use webrtc_sys::video_decoder_probe::ffi as sys_probe;

pub use sys_probe::{DecoderProbeFrame, DecoderProbeOutputFrame, DecoderProbeResult};

#[derive(Debug, Clone)]
pub struct DecoderProbe {
    /// "H264".
    pub codec: String,
    /// The stream's size, as the encoder settings declare it.
    pub width: u32,
    pub height: u32,
    /// In decode order; an IDR with SPS and PPS starts the stream.
    pub frames: Vec<DecoderProbeFrame>,
}

/// Runs the probe. Fails if no decoder for the codec exists on this host, it
/// cannot be configured, or a frame fails to decode.
pub fn decode(probe: &DecoderProbe) -> Result<DecoderProbeResult, String> {
    let config = sys_probe::DecoderProbeConfig {
        codec: probe.codec.clone(),
        width: probe.width,
        height: probe.height,
        frames: probe.frames.clone(),
    };
    sys_probe::decode_probe(&config).map_err(|e| e.what().to_owned())
}

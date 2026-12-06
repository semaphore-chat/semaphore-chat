//! Semaphore patch: encodes synthetic frames through the encoder factory the
//! peer connections use (backend choice, simulcast adapter and fallback
//! included) and returns the encoded frames, for tests and diagnostics.

use webrtc_sys::video_encoder_probe::ffi as sys_probe;

use crate::rtp_sender::VideoEncoderBackend;

pub use sys_probe::{EncoderProbeFrame, EncoderProbeLayer, EncoderProbeResult};

#[derive(Debug, Clone)]
pub struct EncoderProbe {
    /// "H264" or "VP8".
    pub codec: String,
    pub backend: VideoEncoderBackend,
    /// Screen-share content mode rather than camera.
    pub screenshare: bool,
    /// Low to high, like RTP encodings.
    pub layers: Vec<EncoderProbeLayer>,
    pub frames: u32,
    /// Frame indices at which every layer is asked for a keyframe, as a PLI
    /// does. Frame 0 always asks.
    pub keyframe_requests: Vec<u32>,
}

/// Runs the probe. Fails if no encoder for the codec exists on this host or
/// the encoder fails.
pub fn encode(probe: &EncoderProbe) -> Result<EncoderProbeResult, String> {
    let config = sys_probe::EncoderProbeConfig {
        codec: probe.codec.clone(),
        backend: probe.backend.into(),
        screenshare: probe.screenshare,
        layers: probe.layers.clone(),
        frames: probe.frames,
        keyframe_requests: probe.keyframe_requests.clone(),
    };
    sys_probe::encode_probe(&config).map_err(|e| e.what().to_owned())
}

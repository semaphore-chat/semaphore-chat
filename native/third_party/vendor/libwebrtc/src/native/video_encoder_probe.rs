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
    /// In the order the encoder is given them: low to high, or high to low as
    /// livekit's SDK does.
    pub layers: Vec<EncoderProbeLayer>,
    pub frames: u32,
    /// Frame indices at which every layer is asked for a keyframe, as a PLI
    /// does. Frame 0 always asks.
    pub keyframe_requests: Vec<u32>,
    /// The negotiated `profile-level-id` the encoder is given, e.g. "42e033"
    /// for level 5.1. Empty keeps the factory's own (level 3.1).
    pub profile_level_id: String,
}

/// libwebrtc's `kMaxSimulcastStreams`: `VideoCodec::simulcastStream` holds
/// this many.
pub const MAX_LAYERS: usize = 3;

/// Refuses what the encoder setup can't hold: no layers or more than
/// [`MAX_LAYERS`], a size of 0 or above 65535 (`VideoCodec` stores `u16`), or
/// 0 fps. The C++ side checks the same.
pub fn validate(probe: &EncoderProbe) -> Result<(), String> {
    if probe.layers.is_empty() || probe.layers.len() > MAX_LAYERS {
        return Err(format!("{} layers: 1 to {MAX_LAYERS} are allowed", probe.layers.len()));
    }
    for (index, layer) in probe.layers.iter().enumerate() {
        if layer.width == 0 || layer.height == 0 || layer.width > 65535 || layer.height > 65535 {
            return Err(format!(
                "layer {index} is {}x{}: each side must be 1 to 65535",
                layer.width, layer.height
            ));
        }
        if layer.max_framerate == 0 {
            return Err(format!("layer {index} has 0 fps"));
        }
    }
    Ok(())
}

/// Runs the probe. Fails if the configuration is invalid ([`validate`]), no
/// encoder for the codec exists on this host, or the encoder fails. On
/// Windows the failure carries the encoder's last step and HRESULT when the
/// Media Foundation backend set one.
pub fn encode(probe: &EncoderProbe) -> Result<EncoderProbeResult, String> {
    encode_with(probe, 0, &[])
}

/// [`encode`] through an encoder marked for `tap`, with the layers at the
/// indices in `inactive_layers` switched off as dynacast does.
pub fn encode_tapped(
    probe: &EncoderProbe,
    tap: &super::encoder_tap::EncoderTap,
    inactive_layers: &[u32],
) -> Result<EncoderProbeResult, String> {
    encode_with(probe, tap.id(), inactive_layers)
}

fn encode_with(
    probe: &EncoderProbe,
    tap: u64,
    inactive_layers: &[u32],
) -> Result<EncoderProbeResult, String> {
    validate(probe)?;
    let config = sys_probe::EncoderProbeConfig {
        codec: probe.codec.clone(),
        backend: probe.backend.into(),
        screenshare: probe.screenshare,
        layers: probe.layers.clone(),
        frames: probe.frames,
        keyframe_requests: probe.keyframe_requests.clone(),
        profile_level_id: probe.profile_level_id.clone(),
    };
    sys_probe::encode_probe_tapped(&config, tap, inactive_layers).map_err(|e| {
        let message = e.what().to_owned();
        #[cfg(target_os = "windows")]
        let message = {
            let last = super::mediafoundation::last_error();
            if last.is_empty() {
                message
            } else {
                format!("{message}: {last}")
            }
        };
        message
    })
}

//! Opus packets from PCM with the libopus that libwebrtc already links (BSD-3-Clause).

use std::os::raw::c_int;

#[repr(C)]
struct RawEncoder {
    _private: [u8; 0],
}

const OPUS_APPLICATION_AUDIO: c_int = 2049;
const OPUS_SET_BITRATE_REQUEST: c_int = 4002;

unsafe extern "C" {
    fn opus_encoder_create(
        fs: i32,
        channels: c_int,
        application: c_int,
        error: *mut c_int,
    ) -> *mut RawEncoder;
    fn opus_encode(
        st: *mut RawEncoder,
        pcm: *const i16,
        frame_size: c_int,
        data: *mut u8,
        max_data_bytes: i32,
    ) -> i32;
    fn opus_encoder_ctl(st: *mut RawEncoder, request: c_int, ...) -> c_int;
    fn opus_encoder_destroy(st: *mut RawEncoder);
}

/// 20 ms at 48 kHz, per channel.
pub(crate) const FRAME: usize = 960;
/// libopus's recommended packet bound.
const MAX_PACKET: usize = 4000;

/// One libopus encoder for 48 kHz audio, freed on drop.
pub(crate) struct Encoder {
    raw: *mut RawEncoder,
    channels: usize,
}

// SAFETY: a libopus encoder is plain heap state with no thread affinity, and `&mut self` keeps its
// use to one thread at a time.
unsafe impl Send for Encoder {}

impl Encoder {
    pub(crate) fn new(channels: usize, bitrate: i32) -> Result<Self, String> {
        let mut error = 0;
        // SAFETY: plain values in; checked below.
        let raw = unsafe {
            opus_encoder_create(
                48_000,
                channels as c_int,
                OPUS_APPLICATION_AUDIO,
                &mut error,
            )
        };
        if raw.is_null() || error != 0 {
            return Err(format!("libopus wouldn't start an encoder ({error})"));
        }
        let encoder = Self { raw, channels };
        // SAFETY: a live encoder, and the request takes one opus_int32.
        let set = unsafe { opus_encoder_ctl(encoder.raw, OPUS_SET_BITRATE_REQUEST, bitrate) };
        if set != 0 {
            return Err(format!("libopus refused the bitrate ({set})"));
        }
        Ok(encoder)
    }

    /// One 20 ms packet from [`FRAME`] interleaved samples per channel. `None` if libopus refuses.
    pub(crate) fn encode(&mut self, pcm: &[i16]) -> Option<Vec<u8>> {
        assert_eq!(pcm.len(), FRAME * self.channels);
        let mut out = vec![0u8; MAX_PACKET];
        // SAFETY: `pcm` holds a whole frame, as just checked, and `out` MAX_PACKET bytes.
        let len = unsafe {
            opus_encode(
                self.raw,
                pcm.as_ptr(),
                FRAME as c_int,
                out.as_mut_ptr(),
                MAX_PACKET as i32,
            )
        };
        out.truncate(usize::try_from(len).ok().filter(|len| *len > 0)?);
        Some(out)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: created in `new`, freed once.
        unsafe { opus_encoder_destroy(self.raw) };
    }
}

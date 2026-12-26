//! Just enough of the libopus that libwebrtc already links to decode the recorded packets and
//! encode the clip's sound. Always 48 kHz stereo (a mono packet decodes into both channels).

use std::os::raw::c_int;
use webrtc_sys as _;

pub(crate) const RATE: u32 = 48_000;
pub(crate) const CHANNELS: usize = 2;
/// The longest packet Opus has: 120 ms.
pub(crate) const MAX_FRAMES: usize = 5_760;
/// The clip's packets are 20 ms.
pub(crate) const PACKET_FRAMES: usize = 960;
const APPLICATION_AUDIO: c_int = 2049;
const SET_BITRATE: c_int = 4002;
const GET_LOOKAHEAD: c_int = 4027;

#[repr(C)]
struct OpusDecoder {
    _private: [u8; 0],
}

#[repr(C)]
struct OpusEncoder {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn opus_decoder_create(fs: i32, channels: c_int, error: *mut c_int) -> *mut OpusDecoder;
    fn opus_decode_float(
        st: *mut OpusDecoder,
        data: *const u8,
        len: i32,
        pcm: *mut f32,
        frame_size: c_int,
        decode_fec: c_int,
    ) -> c_int;
    fn opus_decoder_destroy(st: *mut OpusDecoder);
    fn opus_packet_get_nb_samples(data: *const u8, len: i32, fs: i32) -> c_int;
    fn opus_encoder_create(
        fs: i32,
        channels: c_int,
        application: c_int,
        error: *mut c_int,
    ) -> *mut OpusEncoder;
    fn opus_encoder_ctl(st: *mut OpusEncoder, request: c_int, ...) -> c_int;
    fn opus_encode(
        st: *mut OpusEncoder,
        pcm: *const i16,
        frame_size: c_int,
        data: *mut u8,
        max_data_bytes: i32,
    ) -> i32;
    fn opus_encoder_destroy(st: *mut OpusEncoder);
}

/// How many sample frames a packet holds; `None` when it is damaged.
pub(crate) fn packet_frames(packet: &[u8]) -> Option<usize> {
    let len = i32::try_from(packet.len()).ok().filter(|&len| len > 0)?;
    // SAFETY: `packet` is valid for `len` bytes.
    let frames = unsafe { opus_packet_get_nb_samples(packet.as_ptr(), len, RATE as i32) };
    usize::try_from(frames)
        .ok()
        .filter(|&frames| frames > 0 && frames <= MAX_FRAMES)
}

pub(crate) struct Decoder(*mut OpusDecoder);

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: created in `new`, non-null, freed once.
        unsafe { opus_decoder_destroy(self.0) };
    }
}

impl Decoder {
    pub(crate) fn new() -> Option<Self> {
        let mut error: c_int = 0;
        // SAFETY: plain values in, and `error` outlives the call.
        let state = unsafe { opus_decoder_create(RATE as i32, CHANNELS as c_int, &mut error) };
        if state.is_null() {
            return None;
        }
        let decoder = Self(state);
        (error == 0).then_some(decoder)
    }

    /// Decode into `out` (at least `MAX_FRAMES * CHANNELS` long); the frames written, or `None`
    /// for a damaged packet.
    pub(crate) fn decode(&mut self, packet: &[u8], out: &mut [f32]) -> Option<usize> {
        packet_frames(packet)?;
        assert!(out.len() >= MAX_FRAMES * CHANNELS);
        // SAFETY: `packet` is valid for its length and `out` holds `MAX_FRAMES` stereo frames.
        let frames = unsafe {
            opus_decode_float(
                self.0,
                packet.as_ptr(),
                packet.len() as i32,
                out.as_mut_ptr(),
                MAX_FRAMES as c_int,
                0,
            )
        };
        usize::try_from(frames)
            .ok()
            .filter(|&frames| frames <= MAX_FRAMES)
    }
}

pub(crate) struct Encoder(*mut OpusEncoder);

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: created in `new`, non-null, freed once.
        unsafe { opus_encoder_destroy(self.0) };
    }
}

impl Encoder {
    pub(crate) fn new(bitrate: i32) -> Option<Self> {
        let mut error: c_int = 0;
        // SAFETY: plain values in, and `error` outlives the call.
        let state = unsafe {
            opus_encoder_create(
                RATE as i32,
                CHANNELS as c_int,
                APPLICATION_AUDIO,
                &mut error,
            )
        };
        if state.is_null() {
            return None;
        }
        let encoder = Self(state);
        // SAFETY: a live encoder; this request takes one 32-bit value.
        let set = unsafe { opus_encoder_ctl(encoder.0, SET_BITRATE, bitrate) };
        (error == 0 && set == 0).then_some(encoder)
    }

    /// The samples a decoder must drop from the front of this encoder's output.
    pub(crate) fn lookahead(&self) -> u16 {
        let mut value: i32 = 0;
        // SAFETY: a live encoder; this request takes a pointer to a 32-bit value.
        let code = unsafe { opus_encoder_ctl(self.0, GET_LOOKAHEAD, &mut value as *mut i32) };
        if code != 0 {
            return 312;
        }
        u16::try_from(value).unwrap_or(312)
    }

    /// Encode one 20 ms stereo frame.
    pub(crate) fn encode(&mut self, pcm: &[i16]) -> Option<Vec<u8>> {
        assert_eq!(pcm.len(), PACKET_FRAMES * CHANNELS);
        let mut out = [0u8; 1500];
        // SAFETY: `pcm` holds one whole frame and `out` is valid for its length.
        let len = unsafe {
            opus_encode(
                self.0,
                pcm.as_ptr(),
                PACKET_FRAMES as c_int,
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        let len = usize::try_from(len).ok().filter(|&len| len > 0)?;
        out.get(..len).map(<[u8]>::to_vec)
    }
}

//! Semaphore patch: a tap on the encoded video of one published screen share, see
//! `webrtc-sys/src/encoder_tap.rs`.

pub use webrtc_sys::encoder_tap::{now_micros, EncodedFrame, EncoderTap};

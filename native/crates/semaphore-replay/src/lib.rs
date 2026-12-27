//! The last minutes of a recording (ten unless [`Limits::keep`] says else), in small rolling files.
//!
//! Tracks are video (H.264 frames as they come from the encoder), share sound, the user's
//! microphone and one voice track per other person (Opus packets). Everything is already encoded
//! when it reaches this crate. The public surface is [`Recorder`], [`Snapshot`], [`RecordReader`],
//! [`Limits`], [`sweep`], [`sweep_clips`] and the file format helpers.
//!
//! - Every file starts with a small header (magic, version, track kind, codec parameters and part
//!   number), then records of length, time in monotonic microseconds, flags and bytes.
//! - The caller stamps every frame and packet with its capture time on one monotonic clock.
//! - Files roll every 30 seconds of recording time. A video file starts at a keyframe, so it
//!   grows until one comes. A change of video size or codec parameters starts a new part.
//! - The writer thread never makes callers wait. When its byte queue is full, video is dropped
//!   until the next keyframe and audio packets are dropped; both are counted.
//! - A [`Snapshot`] keeps its files alive through rolling and stop. Dropping it deletes what is
//!   no longer needed.
//! - At start the app calls [`sweep`] on the buffer folder and [`sweep_clips`] on the folders
//!   clips are written to: a killed app leaves both kinds behind.
//! - [`write_clip`] makes an MP4 of a range of a snapshot, and [`Preview`] is the same range as
//!   a file that is never written, for the player. A `Preview` owns its snapshot: drop it (and
//!   the snapshot) as soon as the capture dialog closes, or the files stay on disk.

mod annexb;
mod clip;
mod format;
mod limits;
mod mix;
mod mp4;
mod opus;
mod preview;
mod recorder;
mod store;

pub use clip::{ClipError, ClipInfo, ClipOptions, ClipSound, sweep_clips, write_clip};
pub use format::{
    CodecParams, Header, MAGIC, MAX_RECORD_BYTES, Record, Track, VERSION, decode_person_file,
    encode_person_file,
};
pub use limits::{Clock, DiskSpace, Limits, OsDiskSpace, SystemClock};
pub use mix::SoundReader;
pub use preview::Preview;
pub use recorder::{Recorder, RecorderState, Stats, StopReason};
pub use store::{FileSpan, RecordReader, Snapshot, Sounds, TrackFiles, sweep};

/// Errors from starting a recorder or reading a file header.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not enough free disk space: {free} bytes free, at least {needed} needed")]
    LowSpace { free: u64, needed: u64 },
    #[error("invalid recording file: {0}")]
    Format(&'static str),
}

#[cfg(test)]
mod tests;

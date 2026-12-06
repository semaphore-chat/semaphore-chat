//! Which remote tracks a call receives: `semaphore_core::reception`, for a host's own engine (the
//! Android one) to apply the same opt-in rules as the desktop's.

use semaphore_core::model::{VideoDemand, WatchKind, WatchedStream};
use semaphore_core::reception::{Reception, RemoteSource, RemoteTrackInfo};

#[uniffi::remote(Enum)]
pub enum WatchKind {
    Camera,
    Screen,
}

#[uniffi::remote(Record)]
pub struct WatchedStream {
    pub identity: String,
    pub kind: WatchKind,
}

#[uniffi::remote(Enum)]
pub enum RemoteSource {
    Microphone,
    Camera,
    ScreenShare,
    ScreenShareAudio,
    Unknown,
}

#[uniffi::remote(Record)]
pub struct RemoteTrackInfo {
    pub identity: String,
    pub track_sid: String,
    pub name: String,
    pub source: RemoteSource,
    pub video: bool,
}

#[uniffi::remote(Enum)]
pub enum Reception {
    Receive,
    Pause,
    Drop,
}

/// One answer per track, in `tracks`' order: every mic and the soundboard; a camera, a screen and
/// the screen's audio only while watched (or shown by a tile), video flowing only while shown.
#[uniffi::export]
pub fn track_reception(
    tracks: Vec<RemoteTrackInfo>,
    watched: Vec<WatchedStream>,
    demands: Vec<VideoDemand>,
) -> Vec<Reception> {
    semaphore_core::reception::reception(&tracks, &watched, &demands)
}

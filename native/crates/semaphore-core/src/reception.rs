//! What a call receives, as the web's `useTrackSubscription` decides it: every mic and the
//! soundboard from the moment we join; a camera, a screen share and the screen's audio only once
//! the user watches it (Watch), and nothing of it again after Stop watching. People on a thin
//! connection don't get every stream in the room pushed at them.
//!
//! A pure function of the room's tracks, the watched streams and the tiles on screen, so every
//! engine (the desktop's, a phone's through the bindings) applies the same rules: run it on join,
//! on every track published, on reconnect and whenever the watched streams or the tiles change, and
//! apply each answer to its track.

use crate::model::{VideoDemand, WatchKind, WatchedStream};

/// The web's `SOUNDBOARD_TRACK_NAME`. A soundboard publishes with no source of its own (LiveKit's
/// sources are a fixed list), so clients know it by its name.
pub const SOUNDBOARD_TRACK_NAME: &str = "soundboard";

/// A publication's source, as LiveKit labels it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteSource {
    Microphone,
    Camera,
    ScreenShare,
    ScreenShareAudio,
    Unknown,
}

/// Someone else's published track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTrackInfo {
    pub identity: String,
    pub track_sid: String,
    /// The publication's name: the soundboard is known by it.
    pub name: String,
    pub source: RemoteSource,
    /// A video track (only `Unknown` needs it to tell).
    pub video: bool,
}

/// What to do with one track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reception {
    /// Subscribed, and flowing: a mic, the soundboard, a picture on screen, a watched screen's
    /// audio.
    Receive,
    /// A watched picture that no tile shows right now (scrolled away, the call view closed): kept
    /// subscribed if it is, but paused at the server, so it costs nothing and comes back with one
    /// message. Not subscribed if it isn't yet.
    Pause,
    /// Not subscribed: nothing of it is downloaded.
    Drop,
}

/// One answer per track, in `tracks`' order.
///
/// A tile on screen (`demands`) counts as watching its stream, so an engine whose host only reports
/// tiles still gets a share's audio with the share it shows.
pub fn reception(
    tracks: &[RemoteTrackInfo],
    watched: &[WatchedStream],
    demands: &[VideoDemand],
) -> Vec<Reception> {
    let demanded = |sid: &str| demands.iter().any(|demand| demand.track_sid == sid);
    let watches = |identity: &str, kind: WatchKind| {
        watched
            .iter()
            .any(|watch| watch.identity == identity && watch.kind == kind)
    };
    // Whose screen a tile shows: their share's audio comes with it.
    let screen_on_screen = |identity: &str| {
        tracks.iter().any(|track| {
            track.identity == identity
                && track.source == RemoteSource::ScreenShare
                && demanded(&track.track_sid)
        })
    };
    tracks
        .iter()
        .map(|track| {
            if track.name == SOUNDBOARD_TRACK_NAME && !track.video {
                return Reception::Receive;
            }
            match track.source {
                RemoteSource::Microphone if !track.video => Reception::Receive,
                RemoteSource::ScreenShareAudio if !track.video => {
                    if watches(&track.identity, WatchKind::Screen)
                        || screen_on_screen(&track.identity)
                    {
                        Reception::Receive
                    } else {
                        Reception::Drop
                    }
                }
                _ if track.video => {
                    if demanded(&track.track_sid) {
                        return Reception::Receive;
                    }
                    let kind = match track.source {
                        RemoteSource::Camera => Some(WatchKind::Camera),
                        RemoteSource::ScreenShare => Some(WatchKind::Screen),
                        _ => None,
                    };
                    if kind.is_some_and(|kind| watches(&track.identity, kind)) {
                        Reception::Pause
                    } else {
                        Reception::Drop
                    }
                }
                // Audio with no source we know of, and not the soundboard: as on the web, nothing.
                _ => Reception::Drop,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(identity: &str, sid: &str, source: RemoteSource) -> RemoteTrackInfo {
        RemoteTrackInfo {
            identity: identity.into(),
            track_sid: sid.into(),
            name: String::new(),
            source,
            video: matches!(source, RemoteSource::Camera | RemoteSource::ScreenShare),
        }
    }

    fn watch(identity: &str, kind: WatchKind) -> WatchedStream {
        WatchedStream {
            identity: identity.into(),
            kind,
        }
    }

    fn tile(sid: &str) -> VideoDemand {
        VideoDemand {
            track_sid: sid.into(),
            width_px: 640,
            height_px: 360,
            focused: false,
        }
    }

    /// dropbear shares a screen with audio and has a camera on; pri only talks.
    fn room() -> Vec<RemoteTrackInfo> {
        vec![
            track("dropbear", "mic-d", RemoteSource::Microphone),
            track("dropbear", "screen-d", RemoteSource::ScreenShare),
            track("dropbear", "screen-audio-d", RemoteSource::ScreenShareAudio),
            track("dropbear", "cam-d", RemoteSource::Camera),
            track("pri", "mic-p", RemoteSource::Microphone),
        ]
    }

    use Reception::{Drop, Pause, Receive};

    #[test]
    fn joining_receives_the_mics_and_nothing_of_a_share_or_a_camera() {
        assert_eq!(
            reception(&room(), &[], &[]),
            [Receive, Drop, Drop, Drop, Receive]
        );
    }

    #[test]
    fn the_soundboard_is_received_by_its_name_and_other_unknown_audio_is_not() {
        let mut board = track("aiko", "board", RemoteSource::Unknown);
        board.name = SOUNDBOARD_TRACK_NAME.into();
        let mut stray = track("aiko", "stray", RemoteSource::Unknown);
        stray.name = "something-else".into();
        assert_eq!(reception(&[board, stray], &[], &[]), [Receive, Drop]);
    }

    #[test]
    fn watching_a_screen_receives_its_video_on_screen_and_its_audio() {
        let watched = [watch("dropbear", WatchKind::Screen)];
        assert_eq!(
            reception(&room(), &watched, &[tile("screen-d")]),
            [Receive, Receive, Receive, Drop, Receive]
        );
    }

    #[test]
    fn a_watched_screen_off_screen_is_paused_and_its_audio_keeps_playing() {
        let watched = [watch("dropbear", WatchKind::Screen)];
        assert_eq!(
            reception(&room(), &watched, &[]),
            [Receive, Pause, Receive, Drop, Receive]
        );
    }

    #[test]
    fn stop_watching_drops_the_video_and_the_audio() {
        let watched = [watch("dropbear", WatchKind::Screen)];
        assert_eq!(reception(&room(), &watched, &[])[1..3], [Pause, Receive]);
        assert_eq!(reception(&room(), &[], &[])[1..3], [Drop, Drop]);
    }

    #[test]
    fn watching_a_camera_is_only_the_camera() {
        let watched = [watch("dropbear", WatchKind::Camera)];
        assert_eq!(
            reception(&room(), &watched, &[tile("cam-d")]),
            [Receive, Drop, Drop, Receive, Receive]
        );
    }

    #[test]
    fn a_share_audio_published_after_its_watched_video_is_received() {
        let watched = [watch("dropbear", WatchKind::Screen)];
        let before: Vec<_> = room()
            .into_iter()
            .filter(|t| t.track_sid != "screen-audio-d")
            .collect();
        assert_eq!(
            reception(&before, &watched, &[tile("screen-d")]),
            [Receive, Receive, Drop, Receive]
        );
        assert_eq!(
            reception(&room(), &watched, &[tile("screen-d")])[2],
            Receive
        );
    }

    #[test]
    fn a_tile_alone_counts_as_watching_its_screen() {
        // A host that reports only its tiles still hears the share it shows.
        assert_eq!(
            reception(&room(), &[], &[tile("screen-d")]),
            [Receive, Receive, Receive, Drop, Receive]
        );
    }

    #[test]
    fn someone_elses_watch_is_not_this_persons() {
        let watched = [watch("pri", WatchKind::Screen)];
        assert_eq!(reception(&room(), &watched, &[])[1..4], [Drop, Drop, Drop]);
    }
}

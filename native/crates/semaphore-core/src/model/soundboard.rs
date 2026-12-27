//! W4: a community's soundboard. A press goes to the server, which tells the call to play it
//! (#1309), or, for an older server or an older client in the call, onto a `soundboard` track.
//! Entrance sounds are a member's chosen sound for joining a voice channel.

use super::{ErrorView, LoadState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundboardSound {
    pub id: String,
    pub name: String,
    pub emoji: Option<String>,
    pub file_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoundboardView {
    pub community_id: String,
    pub state: LoadState,
    pub sounds: Vec<SoundboardSound>,
    /// My sound, to show Stop on. In a call that plays events, from the server's answer to the
    /// press until it ends or is stopped; against an older server, from the press until the
    /// engine says it has ended.
    pub playing: Option<String>,
    /// Why I can't play one now; `None` when I can.
    pub blocked: Option<SoundboardBlocked>,
    /// The server said to wait (429): presses do nothing until then, by core's clock.
    pub cooldown_until_ms: Option<u64>,
    /// Why the last play failed.
    pub error: Option<ErrorView>,
}

/// Why the board is disabled. The server refuses these presses too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundboardBlocked {
    /// Not in a channel call of this community.
    NotInCall,
    Deafened,
    ServerMuted,
    /// The room doesn't let me speak (a timeout, or no SPEAK).
    CannotSpeak,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EntranceState {
    #[default]
    Loading,
    Failed,
    OldServer,
    NoRight,
    NoSounds,
    Deleted,
    Ready,
}

/// `Core::entrance_sound`: the caller's entrance sound choice in one community.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntranceSoundView {
    pub community_id: String,
    pub state: EntranceState,
    pub sounds: Vec<SoundboardSound>,
    /// The chosen sound's id, even when the sounds list couldn't load.
    pub selected: Option<String>,
    /// The dialog's note, with the community's name.
    pub note: String,
    /// Why the last save failed, or the load error while `state` is `Failed`.
    pub error: Option<ErrorView>,
}

/// A sound someone in the call is playing, for the badge on their tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayingSoundView {
    pub play_id: String,
    pub user_id: String,
    pub name: String,
    pub emoji: Option<String>,
}

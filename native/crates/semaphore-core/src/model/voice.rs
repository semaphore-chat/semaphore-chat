//! Voice calls: participants, video tracks and tiles.

use super::{LoadState, ReplayState, UserView};
use std::collections::{BTreeMap, BTreeSet};

/// The track id the media engine's camera test sends preview frames under. It names no
/// publication: it only says which surface the settings page's preview paints, through the same
/// `VideoSink` a call's own camera uses under its publication's sid. UI-facing, so both the engine
/// and the settings page read it here.
pub const CAMERA_TEST_TRACK_SID: &str = "camera-test";

/// Why the camera is off when the right to send video was withdrawn. Core knows this failure from
/// the others by it: it clears once the right is back, the others stay until the user acts.
pub const CAMERA_NOT_ALLOWED: &str = "you can't use video in this channel";
/// The same for the screen share.
pub const SCREEN_NOT_ALLOWED: &str = "you can't share your screen in this channel";

/// Which join controls a voice channel offers, from the web's `voiceJoinMode`: none without
/// CONNECT, one listen-only join without SPEAK (a text-only role, or a running timeout), and both
/// otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VoiceJoinMode {
    /// "You don't have permission to join this voice channel."
    #[default]
    None,
    /// "Join to listen": the mic is off and can't be turned on here.
    ListenOnly,
    /// "Join voice" and "Join muted".
    Full,
}

/// How a join starts. The screen chooses; core puts it on the engine before connecting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VoiceJoinOptions {
    /// The user's own mute.
    pub muted: bool,
    /// Joins with the mic shut whatever `muted` says, and undeafening restores `muted`.
    pub deafened: bool,
    /// The room had muted the call that ended (Retry): not the user's mute, so push-to-talk's key
    /// works again once nothing mutes them.
    pub room_muted: bool,
}

/// `Core::voice_prejoin`: a voice channel this user isn't in, as the screen before joining shows
/// it (the web's `VoiceChannelPreJoin` and `VoiceChannelJoinButton`). `ViewKey::Voice` says when to
/// read again (presence arrives); the channel list and its permissions load the same way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoicePreJoinView {
    /// The presence read behind `users`: `Loading` until who's here is known.
    pub state: LoadState,
    pub channel_id: String,
    pub community_id: String,
    pub channel_name: String,
    /// Who is in the call now, in the server's order.
    pub users: Vec<UserView>,
    /// What the join button offers; `None` hides it.
    pub mode: VoiceJoinMode,
    /// The end of this user's community timeout while one runs, for "you can listen until ...".
    pub timed_out_until_ms: Option<i64>,
    /// The channel this user is in right now, when it's another one: "Joining moves you here."
    pub connected_elsewhere: Option<String>,
    /// The call is on another server (`Core::set_call_elsewhere`): the whole line saying so, to
    /// show in place of the one about `connected_elsewhere`.
    pub elsewhere_note: Option<String>,
    /// What joining starts with if the screen doesn't say otherwise.
    pub muted: bool,
    pub deafened: bool,
}

/// The room a call is in. LiveKit's room id is the channel's id or the DM group's id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum VoiceRoom {
    /// `community_id` from the cached channel lists; `None` when the channel isn't in one.
    Channel {
        channel_id: String,
        community_id: Option<String>,
    },
    /// W4: a call in a DM or group DM.
    Dm { dm_group_id: String },
}

impl VoiceRoom {
    /// The LiveKit room id.
    pub fn id(&self) -> &str {
        match self {
            Self::Channel { channel_id, .. } => channel_id,
            Self::Dm { dm_group_id } => dm_group_id,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VoiceStatus {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
}

/// A video track. Frames never pass through core: the media crate gives them, by this sid, to
/// whatever the app connected as its video sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoTrackView {
    pub track_sid: String,
    pub width: u32,
    pub height: u32,
}

/// A connection's health, as the three-bar indicator shows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConnectionQuality {
    #[default]
    Unknown,
    Excellent,
    Good,
    Poor,
    Lost,
}

/// A video tile on screen right now. A track with no demand is paused at the SFU, so it costs no
/// downlink and no decode. The engine picks the layer from this: decoding the top layer costs about
/// a core per tile, and core has no business knowing what a layer is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoDemand {
    pub track_sid: String,
    /// Tile size in physical pixels.
    pub width_px: u32,
    pub height_px: u32,
    /// The main view: a focused share gets its top layer whatever its size, as on the web, because
    /// the top layer is the only one that carries the full frame rate.
    pub focused: bool,
}

/// Which of someone's streams a watch is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WatchKind {
    Camera,
    Screen,
}

/// A stream the user chose to watch (the web's `watchingCameras` / `watchingScreenShares`): by
/// person and kind rather than track, so a rejoin's new tracks and a share's audio published after
/// its video are covered too. Nothing else is received but mics and the soundboard: see
/// [`crate::reception`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WatchedStream {
    pub identity: String,
    pub kind: WatchKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParticipantView {
    pub identity: String,
    pub user: UserView,
    pub is_self: bool,
    pub speaking: bool,
    /// Muted by the user or by a moderator: what the speaker icon shows.
    pub muted: bool,
    pub deafened: bool,
    pub camera: Option<VideoTrackView>,
    pub screen_share: Option<VideoTrackView>,
    /// Whether they're sending the audio that goes with their screen, so the menu offers its
    /// volume slider. False in a screen share without audio.
    pub screen_share_audio: bool,
    pub quality: ConnectionQuality,
    /// W4: a moderator's server mute (from voice presence), which outlives the call. A moderator's
    /// menu offers to lift it.
    pub server_muted: bool,
    /// W4: how loud they play here, 0 to 200 percent (100 is as sent), as set with
    /// `Core::set_participant_volume` this session.
    pub volume_percent: u32,
    /// W4: the same for the audio of their screen share, independent of the mic's, as set with
    /// `Core::set_screen_share_volume`.
    pub screen_share_volume_percent: u32,
    /// Whether voice presence says I may server mute them and remove them from the call
    /// (MUTE_PARTICIPANT in this channel, and rank). Nothing else: kick, timeout and ban are
    /// their own rights (`ModerationTargetView`). `None` while unknown: only the engine has seen them, or presence hasn't
    /// said (it isn't in the socket events). Read it with `may_moderate`.
    pub can_moderate: Option<bool>,
    /// They allow their voice in others' replays and their app shows the notice (voice
    /// presence). `false` while unknown.
    pub voice_in_replays: bool,
    /// While their app keeps the call's voices for a replay: the sentence saying so.
    pub replay_label: Option<String>,
}

/// Who a replay recording may hold besides this user, as core has it for the call
/// (`Core::replay_voice_rules`). This user's own microphone is not part of it: that follows their
/// own switch only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayVoiceRules {
    /// Which call this is about. Every call has its own number, also of another server's core,
    /// and keeps it after it ends.
    pub call: u64,
    /// The server took "this app keeps voices" for the call as it is now.
    pub accepted: bool,
    /// The server has no way to be told, so it never will take it.
    pub unsupported: bool,
    /// The only other people whose voices may be recorded. Empty unless `accepted` and the list of
    /// the call's people is current.
    pub people: BTreeSet<String>,
    /// The call's people who are left out because they don't allow it, or may not have.
    pub left_out: BTreeSet<String>,
    /// Everyone who ever stopped allowing it, in any call: what is stored of them is deleted.
    /// The number changes each time, so a "no" is seen though a "yes" followed it at once.
    pub refused: BTreeMap<String, u64>,
    /// The names of everyone seen in the call, also those who have left.
    pub names: BTreeMap<String, String>,
}

/// Someone whose replay includes voices, with the sentence saying so.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayNotice {
    pub user_id: String,
    /// Their name as the sentence has it, for [`crate::wording`]'s one-line form.
    pub name: String,
    pub text: String,
}

/// The call's notices where only a line fits: who they are, names last so that only names
/// can be cut.
pub fn replay_notice_line(notices: &[ReplayNotice]) -> String {
    let names: Vec<&str> = notices.iter().map(|notice| notice.name.as_str()).collect();
    crate::wording::replay_includes_voices_short(&names)
}

impl ParticipantView {
    /// Unknown counts as allowed, as on the web: the server still checks.
    pub fn may_moderate(&self) -> bool {
        self.can_moderate != Some(false)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceView {
    /// The soundboard sounds playing in the call, one a person, shown for at least 2 s (#1309).
    pub sounds_playing: Vec<super::PlayingSoundView>,
    pub status: VoiceStatus,
    /// The channel of a channel call; `None` in a DM call (W4), whose room is in `room`.
    pub channel_id: Option<String>,
    /// W4: the room the call is in, channel or DM. `Some` exactly while `status` isn't
    /// `Disconnected`.
    pub room: Option<VoiceRoom>,
    pub muted: bool,
    /// The mic stays shut until I unmute: my own mute, or one the room left on. Not push to
    /// talk's key being up, and not deafening.
    pub mic_off: bool,
    /// The connected engine has said what I may send. `false` while joining or rejoining, when
    /// `local.may_*` are no refusal.
    pub rights_known: bool,
    pub deafened: bool,
    pub participants: Vec<ParticipantView>,
    /// Which attempt a rejoin is on while one runs, for "Reconnecting voice (3)...".
    pub reconnect_attempt: Option<u32>,
    /// Why a rejoin keeps failing, or, once `Disconnected`, why the call ended.
    pub error: Option<String>,
    /// What we send besides the mic: camera, screen and the screen's audio.
    pub local: LocalMediaView,
    /// W4: a moderator server-muted me in this channel. The mic can't be turned on until they lift
    /// it; `Core::set_muted(false)` is refused meanwhile.
    pub server_muted: bool,
    /// W4: the replay buffer of my screen share (channel calls only).
    pub replay: ReplayState,
    /// W4: the share's video is published and its audio track isn't yet: the buffer waits for it
    /// until then, when the host calls `Core::expire_replay_audio_wait` and it starts video-only.
    pub replay_audio_wait_until_ms: Option<u64>,
    /// B11: the last call ended on its own (the engine dropped it; not a leave), and how. Set with
    /// `Disconnected`, cleared by the next join or a leave. The call bar's voice notice reads it:
    /// `room` is gone from the view by then.
    pub ended: Option<VoiceEnded>,
    /// The notices to show in this call, not yet dismissed (`Core::dismiss_replay_notices`).
    pub replay_notices: Vec<ReplayNotice>,
}

/// Why a call ended on its own, sorted as the web's `VoiceEndReason` is. The first three are the
/// engine's `DisconnectReason`s the server meant (the call is not rejoined); the rest are core's
/// own findings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VoiceEndReason {
    /// Joined from another device (LiveKit `DuplicateIdentity`).
    DuplicateIdentity,
    /// A moderator removed me from the call (LiveKit `ParticipantRemoved`).
    ParticipantRemoved,
    /// The server closed the room (LiveKit `RoomDeleted`).
    RoomDeleted,
    /// The connection was lost and rejoining gave up.
    ReconnectFailed,
    /// Rejoining was refused (403): access to the channel is gone.
    AccessLost,
    /// Rejoining found no such channel (404).
    ChannelNotFound,
    /// The session ended.
    SessionExpired,
    /// The other person declined my 1:1 call.
    CallDeclined,
    /// Anything else.
    #[default]
    Other,
}

impl VoiceEndReason {
    /// The reason an engine's end report names. The engine writes the `Debug` text of LiveKit's
    /// `DisconnectReason` for the endings the server meant, so only those are known here: those
    /// three, and the `RoomClosed` that ends a DM call, which has nothing to say beyond "The call
    /// ended" (also when it was reconnecting: no Retry, which would ring the other person).
    /// Compared without case or underscores: Android's engine writes `DUPLICATE_IDENTITY`.
    pub fn from_engine_error(error: &str) -> Option<Self> {
        let name: String = error
            .chars()
            .filter(|c| *c != '_')
            .map(|c| c.to_ascii_lowercase())
            .collect();
        match name.as_str() {
            "duplicateidentity" => Some(Self::DuplicateIdentity),
            "participantremoved" => Some(Self::ParticipantRemoved),
            "roomdeleted" => Some(Self::RoomDeleted),
            "roomclosed" => Some(Self::Other),
            _ => None,
        }
    }

    /// How a call ended, given what the engine said: what it names, else a
    /// connection that was lost while rejoining, else nothing special.
    pub fn of_engine_end(was_reconnecting: bool, error: Option<&str>) -> Self {
        error
            .and_then(Self::from_engine_error)
            .unwrap_or(if was_reconnecting {
                Self::ReconnectFailed
            } else {
                Self::Other
            })
    }
}

/// How a call ended on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceEnded {
    /// The room it was in, for Retry.
    pub room: VoiceRoom,
    /// Why it ended.
    pub reason: VoiceEndReason,
    /// It was rejoining when it ended: the connection was lost and could not come back.
    pub while_reconnecting: bool,
    /// What the engine said, as `error`.
    pub error: Option<String>,
    /// How the call was muted and deafened when it ended: Retry joins it again that way, never
    /// with a mic the user had turned off.
    pub options: VoiceJoinOptions,
}

/// What our screen share publishes. The web, Electron and Android send H.264 with a VP8 backup;
/// the native app does the same wherever it can encode H.264, so the server's replay can copy the
/// share with no encode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShareVideoCodec {
    #[default]
    H264,
    Vp8,
}

/// Why a screen share went out as VP8 rather than H.264. The capture dialog explains what replay
/// can do with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareVp8Reason {
    /// The OpenH264 setting is off and this computer has no H.264 encoder of its own.
    SettingOff,
    /// The computer needs Cisco's OpenH264, and it isn't loaded: still downloading, failed, or
    /// unavailable for this target.
    OpenH264Unavailable,
    /// The call connected before H.264 was ready. Only its peer connection is stuck without it;
    /// rejoining publishes H.264.
    NextCall,
    /// No H.264 encoder on this computer at all.
    NoEncoder,
    /// The share asked for H.264, but the encoder couldn't encode it and libwebrtc moved the
    /// sender to the VP8 backup. The capture dialog names the size and frame rate it refused, and
    /// replay can't record the share.
    EncoderFailed,
}

impl ShareVp8Reason {
    /// What the replay capture dialog says about a VP8 share.
    pub fn replay_note(self) -> &'static str {
        match self {
            Self::SettingOff => {
                "Replay needs an H.264 screen share; this one is VP8 (H.264 is turned off in settings)."
            }
            Self::OpenH264Unavailable => {
                "Replay needs an H.264 screen share; this one is VP8 (OpenH264 is still downloading or unavailable)."
            }
            Self::NextCall => {
                "Replay needs an H.264 screen share; this one is VP8. Replay will work after you rejoin the call."
            }
            Self::NoEncoder => {
                "Replay needs an H.264 screen share; this one is VP8 (this computer has no H.264 encoder)."
            }
            // The capture dialog's status line says this, with the size: see
            // `ReplayState::Unsupported` and `replay_unsupported_line`.
            Self::EncoderFailed => {
                "Replay can't record this share: your video encoder couldn't handle it."
            }
        }
    }
}

/// One thing we may send, as its button shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum LocalShare {
    #[default]
    Off,
    /// Asked for and not yet sent: a camera opening, the screen picker open.
    Starting,
    On,
    /// It didn't start, or stopped on its own, and why. Asking again retries.
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalMediaView {
    pub camera: LocalShare,
    pub screen: LocalShare,
    /// What our screen share publishes. H.264 lets the server's replay copy it without an encode;
    /// VP8 does not, and [`Self::screen_vp8_reason`] says why.
    pub screen_codec: ShareVideoCodec,
    pub screen_vp8_reason: Option<ShareVp8Reason>,
    /// The share's top layer as the engine sends it (after any H.264 cap), when it knows: the
    /// replay capture dialog names it when the encoder couldn't handle it.
    pub screen_video: Option<ShareVideoFormat>,
    /// The system audio that goes with the screen. Its failing leaves the screen on.
    pub screen_audio: LocalShare,
    /// Whether this call lets us send a camera, and a screen with its audio: the room's publish
    /// permissions, as the media engine reports them. False until it has.
    pub may_camera: bool,
    pub may_share: bool,
    /// W4: whether the room lets us send the mic: false while server-muted, timed out or without
    /// SPEAK. `Core::set_muted(false)` is refused meanwhile.
    pub may_speak: bool,
    /// W4: the LiveKit sids of our screen share's tracks while it's published, for the replay
    /// buffer. The audio sid can come later than the video's.
    pub screen_tracks: Option<ShareTracks>,
    /// W4: the soundboard sound playing into the call (`MediaEngine::play_soundboard`'s
    /// `sound_id`), until it ends or is stopped.
    pub soundboard: Option<String>,
}

/// A screen share's top layer: the size and frame rate the engine encodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareVideoFormat {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// Our published screen share, as the server's replay buffer names it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShareTracks {
    pub video_sid: String,
    pub audio_sid: Option<String>,
}

/// How big a screen share is sent: the box it's scaled to fit, keeping its shape, or its own size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShareResolution {
    Native,
    P2160,
    P1440,
    #[default]
    P1080,
    P720,
    P480,
}

/// What to share and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenShareRequest {
    /// A source from `ScreenCapture::sources`, or `None` where the platform's own picker chooses
    /// (`PickerKind::System`: the portal on Wayland).
    pub source_id: Option<String>,
    pub resolution: ShareResolution,
    /// Frames a second: 15, 30 or 60.
    pub fps: u32,
    /// Share the system's audio too: everything except our own call.
    pub audio: bool,
}

impl Default for ScreenShareRequest {
    /// The web's defaults: 1080p at 60 fps, with audio.
    fn default() -> Self {
        Self {
            source_id: None,
            resolution: ShareResolution::P1080,
            fps: 60,
            audio: true,
        }
    }
}

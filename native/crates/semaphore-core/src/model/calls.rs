//! W4: DM calls ringing, sound cues and moderator voice actions.

use super::UserView;

/// How long an incoming call rings before it gives up, as on the web.
pub const RING_MS: u64 = 30_000;

/// How long the replay buffer waits for a share's audio track before it starts with the video
/// alone, as the web's `useReplayBuffer` does.
pub const REPLAY_AUDIO_WAIT_MS: u64 = 2_000;

/// How long the replay buffer waits before asking the server again after it refused the start
/// with a 400, one per retry; past the last it shows the failure. Servers before #876 answer 400
/// "Could not stop the replay recorder" for up to a minute after a share ends (their reconcile
/// runs each minute), so the waits reach past that.
pub const REPLAY_RETRY_DELAYS_MS: [u64; 5] = [3_000, 8_000, 20_000, 40_000, 70_000];

/// A DM or group DM call ringing for me. One at a time: a newer ring replaces it. It stops on
/// accept, decline (which tells the server, so a 1:1 caller's call ends and my other devices stop
/// ringing), `expires_at_ms`, my joining that call on any device, the caller giving up (the call's
/// presence empties), a cancel push, or sign-out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingCallView {
    pub dm_group_id: String,
    /// The group's name as the DM list shows it, or the caller's name when it isn't known.
    pub group_name: String,
    pub caller: UserView,
    /// A group DM's call, not a one-to-one's. False until the DM list says so.
    pub is_group: bool,
    /// Which call this is: the server's start, the same in the socket's ring and the push's, or
    /// ours when an older server doesn't say. By the server's clock, so not for measuring time.
    pub started_at_ms: u64,
    /// When the ring gives up, by our clock. The host calls `Core::expire_incoming_call` then:
    /// core has no timers.
    pub expires_at_ms: u64,
}

/// A sound core decided to play (`CoreEvent::Sound`). The host maps each to the web's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundCue {
    /// Someone else joined the call I'm in (`voiceUserJoined`).
    UserJoined,
    /// Someone else left it (`voiceUserLeft`).
    UserLeft,
    /// I joined a call (`connected`).
    Connected,
    /// I left one, or it ended (`disconnected`).
    Disconnected,
    /// A call started ringing: loop `incomingCall` until `IncomingRingStop`.
    IncomingRingStart,
    IncomingRingStop,
    /// The DM call I was in ended because everyone else left (`callEnded`).
    CallEnded,
    /// I muted my mic myself (`toggleOff`). Not push to talk, not a moderator's mute.
    MicMuted,
    /// I unmuted it myself (`toggleOn`).
    MicUnmuted,
    /// My screen share started (`screenShareStarted`).
    ScreenShareStarted,
    /// I stopped it, or it ended on its own (`screenShareStopped`).
    ScreenShareStopped,
    /// It failed to start, or its audio did (`error`). Never a cancelled picker.
    ScreenShareFailed,
    /// I undeafened (`toggleOn`). Deafening is silent, as on the web.
    Undeafened,
    /// I turned my camera on (`toggleOn`).
    CameraOn,
    /// I turned it off (`toggleOff`).
    CameraOff,
    /// A join failed, or a moderator muted me (`error`).
    Error,
}

/// What this user may do to others in a voice channel, from their community roles (as the web's
/// `useCanPerformAction`). The server still refuses someone they don't outrank.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VoiceModerationCaps {
    /// MUTE_PARTICIPANT: server mute and lift it.
    pub can_server_mute: bool,
    /// KICK_USER: remove from the community, which ends their call.
    pub can_kick: bool,
}

/// A DM call ring that came by Web Push (`DM_CALL_RING`, `shared/src/payloads/push-payloads.ts`),
/// for a device whose app may not be running. The times are the server's clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushedCallRing {
    pub dm_group_id: String,
    pub caller_id: String,
    /// The caller's display name, else username, as the server sent it (bidi controls stripped).
    pub caller_name: String,
    pub is_group: bool,
    pub started_at_ms: u64,
    /// Stop ringing after this.
    pub expires_at_ms: u64,
    /// Authorizes `POST /api/voice-presence/push/decline` for this user and this call, for 60 s,
    /// with no session. Absent when the server has no JWT secret.
    pub decline_token: Option<String>,
}

/// Why a pushed ring stopped (`DM_CALL_CANCEL`'s `reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallCancelReason {
    /// The call ended without me: shown as a missed call.
    Ended,
    /// I declined it on some device.
    Declined,
    /// I joined it on some device.
    Answered,
    /// A reason this build doesn't know: the ring only stops.
    Other,
}

/// Stop ringing for this DM's call (`DM_CALL_CANCEL`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushedCallCancel {
    pub dm_group_id: String,
    pub reason: CallCancelReason,
    pub caller_name: String,
    /// The cancelled call's `startedAt` (epoch ms); `None` from an older server.
    pub started_at_ms: Option<u64>,
}

/// What a decrypted Web Push payload is (`notify::parse_push`).
// Not boxed: the enum crosses the FFI as a value (uniffi's remote enum), one per push, so the
// message variant's size costs nothing that matters.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushPayload {
    /// A message notification, as `notify::from_push_payload` reads it.
    Message {
        notification: super::OsNotification,
    },
    CallRing {
        ring: PushedCallRing,
    },
    CallCancel {
        cancel: PushedCallCancel,
    },
    /// The test push the user asked for (`POST /api/push/test`, `data.type == "TEST"`): proof
    /// that the push path delivers. It carries no conversation.
    Test {
        title: String,
        body: String,
    },
    /// A read from another device (`NOTIFICATIONS_READ`): take down `tag`'s messages, or every
    /// conversation's when `None`. Messages sent after `read_up_to_ms` stay; `None`: none do.
    Read {
        tag: Option<String>,
        read_up_to_ms: Option<i64>,
    },
    /// Someone sent this user a friend request (`FRIEND_REQUEST`). The payload has no settings:
    /// the server has checked them. A host drops it for an id it has seen withdrawn.
    FriendRequest {
        request: super::FriendRequestAlert,
    },
    /// A pushed request was answered or withdrawn: take down `tag`.
    FriendRequestWithdrawn {
        friendship_id: String,
        tag: String,
    },
}

/// What `POST /api/push/test` did: how many of the user's subscriptions the server sent the test
/// push to, and how many it could not reach. `sent == 0` means the server has no subscription for
/// this user, so nothing can arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushTestResult {
    pub sent: u32,
    pub failed: u32,
}

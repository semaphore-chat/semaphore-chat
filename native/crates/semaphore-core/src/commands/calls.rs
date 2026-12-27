//! DM calls: joining one, and the incoming call that rings. Unit W4-core.
//!
//! A DM call's room is the DM group's id. Joining takes `dm-token`, connects, then refreshes the
//! DM's presence at once (the server registers us then if LiveKit's webhook hasn't yet) and on the
//! host's heartbeat; there's no presence leave for a DM. One call runs at a time: joining a DM call
//! leaves a channel call first, and the reverse.
//!
//! Ringing (`dmVoiceCallStarted` from someone else, for a DM whose call we're not in or joining)
//! keeps the newest ring only, and stops on accept, decline, `expires_at_ms`, our joining that
//! call on any device, the call's presence emptying (`dmVoiceCallEnded`), a decline by this
//! account on another device (`dmVoiceCallDeclined` naming us), a cancel push, or sign-out. A ring
//! that came by Web Push instead (`push_incoming_call`) is the same ring. Declining also tells
//! the server, best-effort (`POST /dm-groups/{id}/voice-presence/decline`); a failure is only
//! logged. In a 1:1, the other person's decline ends the caller's call there, and a group DM rings
//! every member. Two members starting at once can both be announced as the starter (#662): a ring
//! for the DM whose call we're in or joining is ignored.
//!
//! [`State::w4_settle`] runs after every change, before events go out: it stops a ring our call
//! answers, and derives the keep-awake changes, the sound cues and the replay buffer from what
//! changed.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use crate::cache::keys;
use crate::client::{Core, Effect, State};
use crate::commands::soundboard_events::{SoundFiles, Sounds};
use crate::model::{
    Conversation, ErrorView, IncomingCallView, JoinFailure, JoinFailureClass, LOCAL_REPLAY_FAILED,
    LOCAL_REPLAY_LOW_DISK, LoadState, LocalReplayStatus, LocalShare, MediaDiagnostics, MessageLink,
    NotificationKind, OsNotification, PushedCallRing, REPLAY_AUDIO_WAIT_MS, RING_MS, ReplayState,
    ShareVp8Reason, SoundCue, UserView, ViewKey, VoiceDiagnosticEvent, VoiceEndReason,
    VoiceJoinOptions, VoiceRoom, VoiceStatus,
};
use crate::platform::{CoreError, CoreEvent, KeepAwake};
use crate::resync::unavailable;
use semaphore_wire::types as wire;

/// The most lines the debug panel's log keeps.
const DIAGNOSTIC_EVENTS: usize = 50;

/// One presence entry, whichever shape its room kind sends: a channel's REST answer carries
/// `canModerate`, a DM's has no such field.
pub(crate) struct PresenceUser<'a> {
    pub id: &'a str,
    pub username: &'a str,
    pub display_name: Option<&'a str>,
    pub avatar_url: Option<&'a str>,
    pub is_server_muted: bool,
    pub is_deafened: bool,
    pub can_moderate: Option<bool>,
    /// Allows their voice in others' replays, and their app shows the notice. Absent means no.
    pub voice_in_replays: bool,
    /// Their app is keeping the call's voices for a replay. Absent means no.
    pub records_voices: bool,
}

/// A room's presence list, borrowed from the cache, in its own shape.
#[derive(Clone)]
pub(crate) enum PresenceUsers<'a> {
    Channel(std::slice::Iter<'a, wire::ChannelVoicePresenceUserDto>),
    Dm(std::slice::Iter<'a, wire::VoicePresenceUserDto>),
}

impl<'a> PresenceUsers<'a> {
    pub(crate) fn channel(users: &'a [wire::ChannelVoicePresenceUserDto]) -> Self {
        PresenceUsers::Channel(users.iter())
    }
}

impl<'a> Iterator for PresenceUsers<'a> {
    type Item = PresenceUser<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        Some(match self {
            PresenceUsers::Channel(users) => {
                let user = users.next()?;
                PresenceUser {
                    id: &user.id,
                    username: &user.username,
                    display_name: user.display_name.as_deref(),
                    avatar_url: user.avatar_url.as_deref(),
                    is_server_muted: user.is_server_muted,
                    is_deafened: user.is_deafened,
                    can_moderate: user.can_moderate,
                    voice_in_replays: user.voice_in_replays.unwrap_or(false),
                    records_voices: user.records_voices.unwrap_or(false),
                }
            }
            PresenceUsers::Dm(users) => {
                let user = users.next()?;
                PresenceUser {
                    id: &user.id,
                    username: &user.username,
                    display_name: user.display_name.as_deref(),
                    avatar_url: user.avatar_url.as_deref(),
                    is_server_muted: user.is_server_muted,
                    is_deafened: user.is_deafened,
                    can_moderate: None,
                    voice_in_replays: user.voice_in_replays.unwrap_or(false),
                    records_voices: user.records_voices.unwrap_or(false),
                }
            }
        })
    }
}

/// How long a stopped ring is remembered, from when it started: a later copy is not that late, and
/// a server whose clock stepped back can't keep a DM silent for longer.
const STOPPED_RING_MS: u64 = 2 * RING_MS;

/// When a call started.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CallStart {
    /// By the server (`startedAt`): the same in the socket event and the push. `None` when what
    /// told of it named none.
    server_ms: Option<u64>,
    /// By our clock.
    local_ms: u64,
}

/// A ring Accept is answering.
#[derive(Debug)]
pub(crate) struct Answering {
    call: IncomingCallView,
    start: Option<CallStart>,
    /// The join's genuine failures so far, to tell a failure of this join from none.
    failed_at: Option<u64>,
    /// The server said the call is over (the caller hung up, it was answered or declined on
    /// another device) while the join ran: nothing rings again.
    over: bool,
}

/// A ring that stopped, or the call we were in when its ring came.
#[derive(Debug)]
pub(crate) struct StoppedRing {
    start: CallStart,
    by: RingStop,
}

/// What stopped a ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RingStop {
    /// Certainly the call that was ringing: this device declined or answered it or rang it out,
    /// or a cancel push named it.
    Here,
    /// The server, unnamed: the call ended, or was answered or declined elsewhere. Its socket
    /// messages don't say which call they are about, so a late one for the call before can stop a
    /// new call's ring.
    Server,
}

/// Which copy of a call arrived.
#[derive(Debug, Clone, Copy)]
enum CallCopy {
    Socket,
    Push,
}

/// W4's state of one session.
#[derive(Default)]
pub struct W4State {
    pub(crate) incoming: Option<IncomingCallView>,
    /// The ringing call's start, for telling its copies: the socket's and the push's.
    pub(crate) incoming_call: Option<CallStart>,
    /// The ring that Accept is answering, while its join runs: it is no longer ringing, but if the
    /// join fails it rings again (`Core::accept_incoming_call`), unless it is over by then.
    pub(crate) answering: Option<Answering>,
    /// The call that rang here last, by DM, once it stopped ringing (`State::w4_seen`).
    pub(crate) stopped: HashMap<String, StoppedRing>,
    /// Soundboard files read so far (`commands/soundboard_events.rs`).
    pub(crate) sound_files: SoundFiles,
    /// The sounds playing in the call, and what decides them.
    pub(crate) sounds: Sounds,
    /// The sound starting now, with its community.
    pub(crate) sound_playing: Option<(String, String)>,
    /// Why the last play failed, with its community.
    pub(crate) sound_error: Option<(String, ErrorView)>,
    /// Entrance sound saves on their way, and the server's last answer.
    pub(crate) entrance: super::soundboard::EntranceSaves,
    /// The server may be recording a replay buffer for us: a stop is owed once the share ends.
    pub(crate) replay_live: bool,
    /// The video track the buffer was last started for, so a buffer that stopped or failed isn't
    /// started again for the same share.
    pub(crate) replay_done_for: Option<String>,
    /// Buffers the server ended while ours was starting, with why: the start's own session among
    /// them means it ended as it began.
    pub(crate) replay_ended: Vec<(String, Option<String>)>,
    /// A replay start or stop is running, and the one asked for since.
    pub(crate) replay_running: bool,
    pub(crate) replay_pending: Option<ReplayOp>,
    /// The share's video track waiting for its audio track, and until when.
    pub(crate) replay_audio_wait: Option<(String, u64)>,
    /// The video track whose audio wait ran out: it records without.
    pub(crate) replay_audio_waived: Option<String>,
    /// When `session-info` is read again while the buffer still reports no seconds.
    pub(crate) replay_session_poll_at: Option<u64>,
    pub(crate) clips_busy: Vec<String>,
    /// Clips made here that are on their way (`commands::clip_upload`). Gone with the session,
    /// which calls off whatever was running.
    pub(crate) clip_uploads: Vec<crate::commands::clip_upload::Job>,
    /// The server has no clip route after all (an old copy during an update).
    pub(crate) clip_route_missing: bool,
    /// Clips queued with `Core::queue_replay_capture` whose end hasn't come.
    pub(crate) clip_jobs: Vec<String>,
    /// Ends that came before their job was known here (the encode beat the 202 home), newest
    /// last, at most `CLIP_RESULTS_KEPT` (`replay.rs`).
    pub(crate) clip_results: Vec<(String, crate::model::ReplayClipResult)>,
    /// Participant volumes set this session, by identity.
    pub(crate) volumes: HashMap<String, u32>,
    /// Screen-share audio volumes set this session, by identity. The mic's is `volumes`.
    pub(crate) screen_share_volumes: HashMap<String, u32>,
    /// Set while a query's answer that's older than a change to its data is applied.
    pub(crate) answer_dirty: bool,
    pub(crate) clips_error: Option<ErrorView>,
    pub(crate) diagnostics: Diagnostics,
}

/// A replay buffer call to make (`W4State::replay_pending`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplayOp {
    Start(u64),
    Stop,
}

/// At most one join-failure report a minute, as the web's `JOIN_FAILURE_REPORT_INTERVAL_MS`: a
/// rejoin backoff storm sends one.
pub(crate) const JOIN_FAILURE_REPORT_INTERVAL_MS: u64 = 60_000;

/// What the voice debug panel shows.
#[derive(Default)]
pub(crate) struct Diagnostics {
    pub(crate) server_host: Option<String>,
    pub(crate) media: Option<MediaDiagnostics>,
    pub(crate) last_failure: Option<JoinFailure>,
    /// The room `last_failure` was a join of.
    pub(crate) last_failure_room: Option<VoiceRoom>,
    pub(crate) events: VecDeque<VoiceDiagnosticEvent>,
}

/// W4's platform seams, and what `w4_settle` compares against. They outlive sessions, so a
/// sign-out's ending of the call and the ring is seen as a change.
#[derive(Default)]
pub struct W4Platform {
    pub(crate) keep_awake: Option<Arc<dyn KeepAwake>>,
    /// What `keep_awake` was last set to.
    pub(crate) awake: bool,
    pub(crate) awake_changes: u64,
    /// The join whose `connect` the engine was last given.
    pub(crate) engine_call: u64,
    /// The room had muted the call the current join retries, and the user hasn't unmuted since.
    pub(crate) join_room_muted: bool,
    /// The call's channel's own bitrate, as the engine was last told it.
    pub(crate) channel_kbps: Option<u32>,
    /// What the server has said the channel sends at since this join began, if anything
    /// (`Some(None)`: Default). It is newer than anything read for the join.
    pub(crate) heard_kbps: Option<Option<u32>>,
    /// The clock at the change being settled.
    pub(crate) now_ms: u64,
    pub(crate) ringing: bool,
    pub(crate) last_status: VoiceStatus,
    /// Everyone but me in the call's room, by room id, once its presence was known while connected.
    pub(crate) roster: Option<(String, BTreeSet<String>)>,
    /// Whether I'm server-muted in the call's room, by room id, as last seen.
    pub(crate) server_muted: Option<(String, bool)>,
    /// When my timeout in the call's channel ends, as last seen.
    pub(crate) timed_out_until: Option<i64>,
    /// The host shows the replay notice (`Core::set_shows_replay_notice`), so its token
    /// requests say so.
    pub(crate) shows_replay_notice: bool,
    /// The replay notices dismissed in the call, by room id.
    pub(crate) replay_dismissed: (String, BTreeSet<String>),
    /// This app keeping voices: what the server was told and who may be recorded.
    pub(crate) voices: crate::commands::replay_voices::ReplayKeeping,
    /// `Some`: replays are recorded on this computer, not by the server, and this is what that
    /// recording does (`Core::set_local_replay`).
    pub(crate) local_replay: Option<LocalReplayStatus>,
}

fn notification_tag(dm_group_id: &str) -> String {
    format!("dm-call-{dm_group_id}")
}

/// The server's start of a `dmVoiceCallStarted` ring (`startedAt`, epoch ms).
fn server_start(started_at: Option<f64>) -> Option<u64> {
    started_at
        .filter(|ms| ms.is_finite() && *ms >= 0.0)
        .map(|ms| ms as u64)
}

fn name_of(user: &UserView) -> String {
    user.display_name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| user.username.clone())
}

impl State {
    /// Who the server lists in this room's call, once read.
    pub(crate) fn room_presence(&self, room: &VoiceRoom) -> Option<PresenceUsers<'_>> {
        match room {
            VoiceRoom::Channel { channel_id, .. } => self
                .cache
                .voice_presence(&keys::scoped(keys::VOICE_PRESENCE, channel_id))
                .map(|presence| PresenceUsers::channel(&presence.users)),
            VoiceRoom::Dm { dm_group_id } => self
                .cache
                .dm_voice_presence(&keys::scoped(keys::DM_VOICE_PRESENCE, dm_group_id))
                .map(|presence| PresenceUsers::Dm(presence.users.iter())),
        }
    }

    pub(crate) fn room_presence_key(room: &VoiceRoom) -> crate::cache::QueryKey {
        match room {
            VoiceRoom::Channel { channel_id, .. } => keys::scoped(keys::VOICE_PRESENCE, channel_id),
            VoiceRoom::Dm { dm_group_id } => keys::scoped(keys::DM_VOICE_PRESENCE, dm_group_id),
        }
    }

    /// A moderator server-muted me in the channel call I'm in.
    pub(crate) fn me_server_muted(&self) -> bool {
        let me = self.me_id();
        self.voice
            .room
            .as_ref()
            .and_then(|room| self.room_presence(room))
            .is_some_and(|users| {
                users
                    .into_iter()
                    .any(|user| user.id == me && user.is_server_muted)
            })
    }

    pub(crate) fn w4_log(&mut self, now: u64, message: impl Into<String>) {
        let events = &mut self.w4.diagnostics.events;
        if events.len() == DIAGNOSTIC_EVENTS {
            events.pop_front();
        }
        events.push_back(VoiceDiagnosticEvent {
            at_ms: now,
            message: message.into(),
        });
        self.view_changed(ViewKey::VoiceDiagnostics);
    }

    /// Whether the DM list says this is a group DM.
    fn dm_is_group(&self, dm_group_id: &str) -> bool {
        self.cache
            .dm_groups(&keys::op(keys::DMS))
            .and_then(|groups| groups.iter().find(|group| group.id == dm_group_id))
            .is_some_and(|group| group.is_group)
    }

    /// The name a DM goes by: the group's own, its other members', or `fallback`.
    fn dm_name(&self, dm_group_id: &str, fallback: String) -> String {
        let me = self.me_id();
        let Some(group) = self
            .cache
            .dm_groups(&keys::op(keys::DMS))
            .and_then(|groups| groups.iter().find(|group| group.id == dm_group_id))
        else {
            return fallback;
        };
        if let Some(name) = group.name.clone().filter(|name| !name.is_empty()) {
            return name;
        }
        let names: Vec<String> = group
            .members
            .iter()
            .filter(|member| member.user_id != me)
            .map(|member| {
                member
                    .user
                    .display_name
                    .clone()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| member.user.username.clone())
            })
            .collect();
        if names.is_empty() {
            fallback
        } else {
            names.join(", ")
        }
    }

    /// `dmVoiceCallStarted`.
    pub(crate) fn w4_ring(&mut self, event: &wire::DmVoiceCallStartedPayloadDto, now: u64) {
        if self.me.is_none() || event.started_by == self.me_id() {
            return;
        }
        let start = CallStart {
            server_ms: server_start(event.started_at),
            local_ms: now,
        };
        if self.w4_seen(&event.dm_group_id, start, CallCopy::Socket) {
            return;
        }
        let caller = UserView {
            id: event.starter.id.clone(),
            username: event.starter.username.clone(),
            display_name: event.starter.display_name.clone(),
            avatar_file_id: event.starter.avatar_url.clone(),
        };
        let is_group = self.dm_is_group(&event.dm_group_id);
        self.w4_start_ring(&event.dm_group_id, caller, is_group, start, now + RING_MS);
    }

    /// A ring that came by Web Push ([`PushedCallRing`]), for a core that may have missed the
    /// socket's `dmVoiceCallStarted` (suspended in the background, or started by the push). The
    /// same ring as the socket's: one at a time, the newest wins, and it stops the same ways. A
    /// ring for a DM already ringing or whose call we're in or joining is the one we have, and a
    /// stale one (its expiry past by our clock) is dropped. The server's expiry is kept, but never
    /// more than [`RING_MS`] from now, so a clock that runs behind can't ring for longer.
    pub(crate) fn w4_pushed_ring(&mut self, ring: &PushedCallRing, now: u64) {
        if self.me.is_none() || ring.caller_id == self.me_id() || ring.expires_at_ms <= now {
            return;
        }
        let start = CallStart {
            server_ms: Some(ring.started_at_ms),
            local_ms: now,
        };
        let copy = CallCopy::Push;
        if self.w4_seen(&ring.dm_group_id, start, copy) {
            return;
        }
        let caller = UserView {
            id: ring.caller_id.clone(),
            username: ring.caller_name.clone(),
            display_name: Some(ring.caller_name.clone()),
            avatar_file_id: None,
        };
        let is_group = ring.is_group || self.dm_is_group(&ring.dm_group_id);
        let expires_at_ms = ring.expires_at_ms.min(now + RING_MS);
        self.w4_start_ring(&ring.dm_group_id, caller, is_group, start, expires_at_ms);
    }

    /// Whether this copy tells of a call this device already knows: the one we are in or joining,
    /// the one ringing now, or one that stopped ringing. Both starts are the server's, so its
    /// clock against ours doesn't matter.
    fn w4_seen(&mut self, dm_group_id: &str, start: CallStart, copy: CallCopy) -> bool {
        if let Some(VoiceRoom::Dm { dm_group_id: room }) = &self.voice.room
            && room == dm_group_id
        {
            // Its other copy may come after we left. A late copy of a call before it doesn't take
            // its place.
            let older = self
                .w4
                .stopped
                .get(dm_group_id)
                .is_some_and(|known| start.server_ms < known.start.server_ms);
            if !older {
                self.w4.stopped.insert(
                    dm_group_id.to_owned(),
                    StoppedRing {
                        start,
                        by: RingStop::Here,
                    },
                );
            }
            return true;
        }
        if self.ringing_for(dm_group_id)
            && let (Some(start), Some(ringing)) = (
                start.server_ms,
                self.w4.incoming_call.and_then(|call| call.server_ms),
            )
        {
            // The ringing call itself keeps its ring and its 30 s; one before it is over.
            return start <= ringing;
        }
        let now = start.local_ms;
        self.w4
            .stopped
            .retain(|_, ring| now < ring.start.local_ms + STOPPED_RING_MS);
        let Some(stopped) = self.w4.stopped.get(dm_group_id) else {
            return false;
        };
        match (start.server_ms, stopped.start.server_ms, copy) {
            // The server's messages come in order, so one that stopped the ring before this
            // call's own event was about the call before it: this one still rings.
            (Some(start), Some(known), CallCopy::Socket) if stopped.by == RingStop::Server => {
                start < known
            }
            (Some(start), Some(known), _) => start <= known,
            _ => false,
        }
    }

    /// A cancel push (`DM_CALL_CANCEL`) for the call that started at `started_at_ms`: that DM's
    /// ring stops, whatever the reason, unless it is for a later call (`false`). A copy of the
    /// cancelled call that arrives after this doesn't ring. Without a start (the server no longer
    /// knows it) it is about whatever rings.
    pub(crate) fn w4_pushed_cancel(
        &mut self,
        dm_group_id: &str,
        started_at_ms: Option<u64>,
        now: u64,
    ) -> bool {
        let ringing = self.ringing_for(dm_group_id);
        let held = if ringing {
            self.w4.incoming_call
        } else if self.answering_for(dm_group_id) {
            self.w4
                .answering
                .as_ref()
                .and_then(|answering| answering.start)
        } else {
            None
        };
        if let Some(cancelled) = started_at_ms
            && held
                .and_then(|call| call.server_ms)
                .is_some_and(|held| held > cancelled)
        {
            return false;
        }
        self.w4_over(dm_group_id);
        // A named stop is certainly about that call (`Here`), so it takes the place of the
        // unnamed one just stored for it.
        if self.me.is_some()
            && started_at_ms.is_some()
            && !self.w4.stopped.get(dm_group_id).is_some_and(|known| {
                known.start.server_ms > started_at_ms
                    || (known.start.server_ms == started_at_ms && known.by == RingStop::Here)
            })
        {
            self.w4.stopped.insert(
                dm_group_id.to_owned(),
                StoppedRing {
                    start: CallStart {
                        server_ms: started_at_ms,
                        local_ms: now,
                    },
                    by: RingStop::Here,
                },
            );
        }
        true
    }

    /// Rings for `dm_group_id`, replacing any other ring: the OS notification, the view, and the
    /// reads that name the group and tell when the caller gives up.
    fn w4_start_ring(
        &mut self,
        dm_group_id: &str,
        caller: UserView,
        is_group: bool,
        start: CallStart,
        expires_at_ms: u64,
    ) {
        let caller_name = name_of(&caller);
        let group_name = self.dm_name(dm_group_id, caller_name.clone());
        if let Some(previous) = self.w4.incoming.take()
            && previous.dm_group_id != dm_group_id
        {
            self.push_event(CoreEvent::WithdrawNotifications {
                tag: notification_tag(&previous.dm_group_id),
                read: None,
            });
        }
        let tag = notification_tag(dm_group_id);
        self.push_event(CoreEvent::Notify {
            notification: OsNotification {
                id: tag.clone(),
                tag,
                kind: NotificationKind::IncomingCall,
                title: format!("{caller_name} is calling"),
                body: "Incoming voice call".into(),
                link: MessageLink {
                    community_id: None,
                    conversation: Conversation::DirectMessage {
                        id: dm_group_id.to_owned(),
                    },
                    message_id: None,
                },
                parent_message_id: None,
                // The ring is its sound.
                sound: None,
                sender: None,
                conversation_title: None,
                is_group: false,
                sent_at_ms: None,
            },
        });
        self.w4.stopped.remove(dm_group_id);
        self.w4.incoming_call = Some(start);
        self.w4.incoming = Some(IncomingCallView {
            dm_group_id: dm_group_id.to_owned(),
            group_name,
            caller,
            is_group,
            started_at_ms: start.server_ms.unwrap_or(start.local_ms),
            expires_at_ms,
            call_elsewhere: None,
        });
        self.view_changed(ViewKey::IncomingCall);
        // To name a group DM that isn't listed yet: `w4_dms_arrived` renames the ring.
        self.ensure_query(keys::op(keys::DMS));
        // To tell when the caller gives up. A read already out began before this call did: its
        // answer can't say the caller left, so it's read again after.
        let key = keys::scoped(keys::DM_VOICE_PRESENCE, dm_group_id);
        if let Some(dirty) = self.fetching.get_mut(&key) {
            *dirty = true;
        }
        self.ensure_query(key);
    }

    /// The DM list arrived: a ring named after its caller takes its group's name.
    pub(crate) fn w4_dms_arrived(&mut self) {
        let Some(call) = self.w4.incoming.clone() else {
            return;
        };
        let name = self.dm_name(&call.dm_group_id, call.group_name.clone());
        let is_group = self.dm_is_group(&call.dm_group_id);
        if (name != call.group_name || is_group != call.is_group)
            && let Some(incoming) = &mut self.w4.incoming
        {
            incoming.group_name = name;
            incoming.is_group = is_group;
            self.view_changed(ViewKey::IncomingCall);
        }
    }

    /// Accept's join finished (`Core::accept_incoming_call`): a failed one rings again.
    pub(crate) fn w4_answered(&mut self, dm_group_id: &str, joined: bool, now: u64) {
        // Only this DM's own answer: another DM's Accept may have replaced the record meanwhile,
        // and its join is still out.
        if !self
            .w4
            .answering
            .as_ref()
            .is_some_and(|answering| answering.call.dm_group_id == dm_group_id)
        {
            return;
        }
        let Some(answering) = self.w4.answering.take() else {
            return;
        };
        if joined {
            return;
        }
        // A failure of this join, recorded by `join_room`: a join that was replaced or left (by the
        // user, a newer ring or a call started meanwhile) records none and is nobody's to undo.
        let diagnostics = &self.w4.diagnostics;
        let failed = diagnostics.last_failure.as_ref().map(|f| f.at_ms) != answering.failed_at
            && matches!(&diagnostics.last_failure_room, Some(VoiceRoom::Dm { dm_group_id: room }) if room == dm_group_id)
            // Trying again can only help for these (the rule of the notice's Retry).
            && diagnostics.last_failure.as_ref().is_some_and(|f| {
                matches!(
                    f.class,
                    JoinFailureClass::MediaUnreachable
                        | JoinFailureClass::ServerUnreachable
                        | JoinFailureClass::ServerError
                        | JoinFailureClass::Unknown
                )
            });
        let in_that_call = matches!(&self.voice.room, Some(VoiceRoom::Dm { dm_group_id: room }) if room == dm_group_id);
        if !failed
            || answering.over
            || now >= answering.call.expires_at_ms
            || self.w4.incoming.is_some()
            || in_that_call
            || self.me.is_none()
        {
            return;
        }
        let call = answering.call;
        let start = answering.start.unwrap_or(CallStart {
            server_ms: None,
            local_ms: now,
        });
        self.w4_start_ring(
            dm_group_id,
            call.caller,
            call.is_group,
            start,
            call.expires_at_ms,
        );
    }

    pub(crate) fn w4_stop_ring(&mut self, by: RingStop) {
        let start = self.w4.incoming_call.take();
        if let Some(call) = self.w4.incoming.take() {
            if let Some(start) = start {
                self.w4
                    .stopped
                    .insert(call.dm_group_id.clone(), StoppedRing { start, by });
            }
            self.push_event(CoreEvent::WithdrawNotifications {
                tag: notification_tag(&call.dm_group_id),
                read: None,
            });
            self.view_changed(ViewKey::IncomingCall);
        }
    }

    fn ringing_for(&self, dm_group_id: &str) -> bool {
        self.w4
            .incoming
            .as_ref()
            .is_some_and(|call| call.dm_group_id == dm_group_id)
    }

    /// The ringing DM's presence is known or changed: nobody but me left means the caller gave up.
    pub(crate) fn w4_ring_presence(&mut self, dm_group_id: &str) {
        if (!self.ringing_for(dm_group_id) && !self.answering_for(dm_group_id))
            || self.w4.answer_dirty
        {
            return;
        }
        let me = self.me_id().to_owned();
        let empty = self
            .cache
            .dm_voice_presence(&keys::scoped(keys::DM_VOICE_PRESENCE, dm_group_id))
            .is_some_and(|presence| presence.users.iter().all(|user| user.id == me));
        if empty {
            self.w4_over(dm_group_id);
        }
    }

    fn answering_for(&self, dm_group_id: &str) -> bool {
        self.w4
            .answering
            .as_ref()
            .is_some_and(|answering| answering.call.dm_group_id == dm_group_id)
    }

    /// The server says this DM's call is over for this device: its ring stops, and one Accept is
    /// answering won't ring again if its join fails.
    fn w4_over(&mut self, dm_group_id: &str) {
        if self.ringing_for(dm_group_id) {
            self.w4_stop_ring(RingStop::Server);
        } else if let Some(answering) = self
            .w4
            .answering
            .as_mut()
            .filter(|answering| answering.call.dm_group_id == dm_group_id)
        {
            answering.over = true;
        }
    }

    /// `dmVoiceUserJoined` and `dmVoiceUserLeft`: the hybrid pattern, as for channels.
    pub(crate) fn w4_dm_presence(
        &mut self,
        dm_group_id: &str,
        user_id: &str,
        joined: Option<wire::VoicePresenceUserDto>,
        name: &str,
    ) {
        let key = keys::scoped(keys::DM_VOICE_PRESENCE, dm_group_id);
        self.note_direct_update(&key);
        let cached = match self.cache.dm_voice_presence_mut(&key) {
            Some(presence) => {
                match &joined {
                    Some(user) => {
                        if !presence.users.iter().any(|known| known.id == user.id) {
                            presence.users.push(user.clone());
                        }
                    }
                    None => presence.users.retain(|known| known.id != user_id),
                }
                presence.count = presence.users.len() as i64;
                self.view_changed(ViewKey::Voice);
                true
            }
            None => {
                self.invalidate_for(name);
                false
            }
        };
        if joined.is_some() {
            // Answered on another of my devices. (While my own answer's join runs this is also
            // what my own join looks like, which only matters if that join then fails.)
            let joining_here = self.voice.status == VoiceStatus::Connecting
                && matches!(&self.voice.room, Some(VoiceRoom::Dm { dm_group_id: room }) if room == dm_group_id);
            if user_id == self.me_id() && !joining_here {
                self.w4_over(dm_group_id);
            }
        } else if cached {
            self.w4_ring_presence(dm_group_id);
        } else if self
            .w4
            .incoming
            .as_ref()
            .or(self.w4.answering.as_ref().map(|answering| &answering.call))
            .is_some_and(|call| call.dm_group_id == dm_group_id && call.caller.id == user_id)
        {
            self.w4_over(dm_group_id);
        }
    }

    /// `dmVoiceUserUpdated`: that user's entry, replaced. Nobody joined or left, so no ring or
    /// count changes.
    pub(crate) fn w4_dm_updated(&mut self, dm_group_id: &str, user: wire::VoicePresenceUserDto) {
        let key = keys::scoped(keys::DM_VOICE_PRESENCE, dm_group_id);
        self.note_direct_update(&key);
        match self.cache.dm_voice_presence_mut(&key) {
            Some(presence) => {
                let known = presence.users.iter_mut().find(|known| known.id == user.id);
                let listed = known.is_some();
                if let Some(known) = known {
                    *known = user;
                }
                self.view_changed(ViewKey::Voice);
                // The event may come after they left: the server's list says who is there.
                if !listed {
                    self.invalidate(&key);
                }
            }
            None => self.invalidate_for("dmVoiceUserUpdated"),
        }
    }

    /// `dmVoiceCallDeclined`. This account declining on any device stops this device's ring. In a
    /// 1:1, the other person declining ends the caller's call, as a phone call ends when the other
    /// side says no (`declineEndsMyCall`); a group call keeps going, as one person declining is
    /// only about them. The server says whether it is a group, so a cache that hasn't loaded
    /// can't be wrong here.
    pub(crate) fn w4_declined(&mut self, event: &wire::DmVoiceCallDeclinedPayloadDto) {
        if event.user_id == self.me_id() {
            self.w4_over(&event.dm_group_id);
            return;
        }
        if event.is_group {
            return;
        }
        if let Some(VoiceRoom::Dm { dm_group_id }) = &self.voice.room
            && *dm_group_id == event.dm_group_id
        {
            // The caller waited in this room for an answer that won't come.
            self.voice_lost_because(Some(VoiceEndReason::CallDeclined), None);
            self.push_effect(Effect::EndCall(self.call));
        }
    }

    /// `dmVoiceCallEnded`: the call's presence emptied, so every device still ringing for it
    /// stops. A call this device is in doesn't end here: its own presence would have kept the
    /// call from reading empty.
    pub(crate) fn w4_ended(&mut self, dm_group_id: &str) {
        self.w4_over(dm_group_id);
    }

    /// The session is ending: take its ring down.
    pub(crate) fn w4_signed_out(&mut self) {
        self.w4.answering = None;
        self.w4_stop_ring(RingStop::Server);
        self.w4.stopped.clear();
    }

    /// Runs after every change. See the module docs.
    pub(crate) fn w4_settle(&mut self) {
        if let (Some(call), Some(VoiceRoom::Dm { dm_group_id })) =
            (&self.w4.incoming, &self.voice.room)
            && call.dm_group_id == *dm_group_id
        {
            self.w4_stop_ring(RingStop::Here);
        }
        let ringing = self.w4.incoming.is_some();
        if ringing != self.w4_platform.ringing {
            self.w4_platform.ringing = ringing;
            self.push_event(CoreEvent::Sound {
                cue: if ringing {
                    SoundCue::IncomingRingStart
                } else {
                    SoundCue::IncomingRingStop
                },
            });
        }

        let status = self.voice.status;
        let last = self.w4_platform.last_status;
        if status != last {
            self.w4_platform.last_status = status;
            self.view_changed(ViewKey::VoiceDiagnostics);
            match (last, status) {
                (VoiceStatus::Connecting, VoiceStatus::Connected) => {
                    self.push_event(CoreEvent::Sound {
                        cue: SoundCue::Connected,
                    });
                }
                (VoiceStatus::Connected | VoiceStatus::Reconnecting, VoiceStatus::Disconnected) => {
                    self.push_event(CoreEvent::Sound {
                        cue: SoundCue::Disconnected,
                    });
                }
                _ => {}
            }
        }

        let on = status != VoiceStatus::Disconnected;
        if on != self.w4_platform.awake && self.w4_platform.keep_awake.is_some() {
            self.w4_platform.awake = on;
            self.w4_platform.awake_changes += 1;
            let n = self.w4_platform.awake_changes;
            self.push_effect(Effect::KeepAwake { on, n });
        }

        // The community's capabilities can arrive or change after the call's view was read.
        let timed_out_until = self.voice_timed_out_until_ms(self.w4_platform.now_ms);
        if timed_out_until != self.w4_platform.timed_out_until {
            self.w4_platform.timed_out_until = timed_out_until;
            self.view_changed(ViewKey::Voice);
        }

        self.w4_roster();
        self.w4_server_mute();
        self.w4_replay_notices();
        self.w4_replay_voices();
        self.w4_sounds();
        self.w4_replay();
    }

    /// Sounds for others joining and leaving the call I'm in. The first presence seen while
    /// connected is only remembered: whoever was there first makes no sound.
    fn w4_roster(&mut self) {
        let Some(room) = self.voice.room.clone() else {
            self.w4_platform.roster = None;
            return;
        };
        match self.voice.status {
            VoiceStatus::Connected => {}
            VoiceStatus::Reconnecting => return,
            _ => {
                self.w4_platform.roster = None;
                return;
            }
        }
        let me = self.me_id().to_owned();
        let Some(others) = self.room_presence(&room).map(|users| {
            users
                .filter(|user| user.id != me.as_str())
                .map(|user| user.id.to_owned())
                .collect::<BTreeSet<_>>()
        }) else {
            return;
        };
        if let Some((id, before)) = &self.w4_platform.roster
            && id == room.id()
        {
            let joined = others.difference(before).next().is_some();
            let left = before.difference(&others).next().is_some();
            let dm = matches!(room, VoiceRoom::Dm { .. });
            if joined {
                self.push_event(CoreEvent::Sound {
                    cue: SoundCue::UserJoined,
                });
            }
            if left {
                let cue = if dm && others.is_empty() {
                    SoundCue::CallEnded
                } else {
                    SoundCue::UserLeft
                };
                self.push_event(CoreEvent::Sound { cue });
            }
        }
        self.w4_platform.roster = Some((room.id().to_owned(), others));
    }

    /// The error sound when a moderator mutes me, as the web's `useServerMuteEffect`: only a
    /// change seen during the call, so joining already muted is silent.
    fn w4_server_mute(&mut self) {
        if !matches!(
            self.voice.status,
            VoiceStatus::Connected | VoiceStatus::Reconnecting
        ) {
            self.w4_platform.server_muted = None;
            return;
        }
        let Some(room) = self.voice.room.clone() else {
            return;
        };
        let me = self.me_id();
        let Some(muted) = self.room_presence(&room).and_then(|users| {
            users
                .into_iter()
                .find(|user| user.id == me)
                .map(|user| user.is_server_muted)
        }) else {
            return;
        };
        let before = self
            .w4_platform
            .server_muted
            .replace((room.id().to_owned(), muted));
        if muted && before.is_some_and(|(id, was)| id == room.id() && !was) {
            self.push_event(CoreEvent::Sound {
                cue: SoundCue::Error,
            });
        }
    }

    /// Starts the replay buffer once our share in a channel call is published (with its audio
    /// track, when it has one, or once `REPLAY_AUDIO_WAIT_MS` has passed without it or the engine
    /// says its audio failed), and stops it once the share or the call ends.
    fn w4_replay(&mut self) {
        if let Some(status) = self.w4_platform.local_replay {
            return self.w4_local_replay(status);
        }
        let in_channel = matches!(self.voice.room, Some(VoiceRoom::Channel { .. }))
            && matches!(
                self.voice.status,
                VoiceStatus::Connected | VoiceStatus::Reconnecting
            );
        let sharing = self.voice.local.screen == LocalShare::On;
        let media_local = self.media.as_ref().map(|media| &media.local);
        let audio_failed = media_local
            .is_some_and(|local| matches!(local.screen_audio, LocalShare::Failed { .. }));
        let tracks = media_local
            .and_then(|local| local.screen_tracks.clone())
            .filter(|_| in_channel && sharing);
        let Some(tracks) = tracks else {
            self.w4.replay_done_for = None;
            self.w4.replay_audio_waived = None;
            self.w4_audio_wait(None);
            if self.w4.replay_live {
                self.w4.replay_live = false;
                self.w4_replay_op(ReplayOp::Stop);
            }
            if self.voice.replay != ReplayState::Off {
                self.voice.replay = ReplayState::Off;
                self.view_changed(ViewKey::Voice);
            }
            return;
        };
        // The share asked for H.264 but its encoder failed and the sender is sending VP8: the
        // server has nothing replay can copy, so no buffer is started and the capture dialog
        // says why. This also catches the fallback found while the share runs, after a buffer
        // did start: that one is stopped.
        if self.voice.local.screen_vp8_reason == Some(ShareVp8Reason::EncoderFailed) {
            let format = media_local.and_then(|local| local.screen_video);
            self.w4.replay_done_for = Some(tracks.video_sid.clone());
            self.w4_audio_wait(None);
            if self.w4.replay_live {
                self.w4.replay_live = false;
                self.w4_replay_op(ReplayOp::Stop);
            }
            if self.voice.replay != (ReplayState::Unsupported { format }) {
                self.voice.replay = ReplayState::Unsupported { format };
                self.view_changed(ViewKey::Voice);
            }
            return;
        }
        if self.w4.replay_done_for.as_deref() == Some(tracks.video_sid.as_str()) {
            self.w4_audio_wait(None);
            return;
        }
        let audio_pending = self.voice.local.screen_audio == LocalShare::On
            && tracks.audio_sid.is_none()
            && !audio_failed
            && self.w4.replay_audio_waived.as_deref() != Some(tracks.video_sid.as_str());
        if audio_pending {
            let waiting_for_this = self
                .w4
                .replay_audio_wait
                .as_ref()
                .is_some_and(|(video, _)| *video == tracks.video_sid);
            if !waiting_for_this {
                let until = self.w4_platform.now_ms + REPLAY_AUDIO_WAIT_MS;
                self.w4_audio_wait(Some((tracks.video_sid, until)));
            }
            return;
        }
        self.w4_audio_wait(None);
        self.w4.replay_done_for = Some(tracks.video_sid);
        self.w4.replay_live = true;
        self.w4.replay_ended.clear();
        self.voice.replay = ReplayState::Starting;
        self.view_changed(ViewKey::Voice);
        self.w4_replay_op(ReplayOp::Start(self.call));
    }

    /// Replays recorded on this computer, in a channel's call or a DM's: the voice view follows
    /// the engine's recording, and the server is asked for nothing.
    fn w4_local_replay(&mut self, status: LocalReplayStatus) {
        let sharing = matches!(
            self.voice.status,
            VoiceStatus::Connected | VoiceStatus::Reconnecting
        ) && self.voice.room.is_some()
            && self.voice.local.screen == LocalShare::On;
        let media_local = self.media.as_ref().map(|media| &media.local);
        let state = if !sharing {
            ReplayState::Off
        } else if self.voice.local.screen_vp8_reason == Some(ShareVp8Reason::EncoderFailed) {
            ReplayState::Unsupported {
                format: media_local.and_then(|local| local.screen_video),
            }
        } else {
            let failed = |message: &str| ReplayState::Failed {
                message: message.to_owned(),
            };
            match status {
                LocalReplayStatus::Off => ReplayState::Off,
                LocalReplayStatus::Recording { recording }
                | LocalReplayStatus::DiskFull {
                    recording,
                    buffered: true,
                } => ReplayState::Recording {
                    session_id: format!("local-{recording}"),
                },
                LocalReplayStatus::DiskFull {
                    buffered: false, ..
                } => failed(LOCAL_REPLAY_LOW_DISK),
                LocalReplayStatus::Failed { .. } => failed(LOCAL_REPLAY_FAILED),
            }
        };
        if self.voice.replay != state {
            self.voice.replay = state;
            self.view_changed(ViewKey::Voice);
        }
    }

    fn w4_audio_wait(&mut self, wait: Option<(String, u64)>) {
        let until = wait.as_ref().map(|(_, until)| *until);
        self.w4.replay_audio_wait = wait;
        if self.voice.replay_audio_wait_until_ms != until {
            self.voice.replay_audio_wait_until_ms = until;
            self.view_changed(ViewKey::Voice);
        }
    }

    /// Replay starts and stops run one at a time, as the web's `useReplayBuffer` does: while one
    /// runs, the latest asked for waits, and replaces any other waiting.
    pub(crate) fn w4_replay_op(&mut self, op: ReplayOp) {
        if self.w4.replay_running {
            self.w4.replay_pending = Some(op);
            return;
        }
        self.w4.replay_running = true;
        self.push_effect(match op {
            ReplayOp::Start(call) => Effect::StartReplay(call),
            ReplayOp::Stop => Effect::StopReplay,
        });
    }

    /// The running replay start left a buffer nobody wants: its stop runs now, ahead of whatever
    /// waits.
    pub(crate) fn w4_replay_stop_first(&mut self) {
        self.w4.replay_running = true;
        self.push_effect(Effect::StopReplay);
    }

    /// A replay start or stop finished: the one waiting, if any, runs.
    pub(crate) fn w4_replay_op_done(&mut self) {
        self.w4.replay_running = false;
        if let Some(op) = self.w4.replay_pending.take() {
            self.w4_replay_op(op);
        }
    }

    /// Whether a list this core reads has arrived, as `Core::load_state` says it.
    pub(crate) fn load_of(&self, key: &crate::cache::QueryKey) -> LoadState {
        if let Some(error) = self.failed_queries.get(key) {
            return LoadState::Failed {
                error: error.clone(),
            };
        }
        if self.cache.get(key).is_some() {
            LoadState::Ready
        } else {
            LoadState::Loading
        }
    }
}

impl Core {
    /// Replays are recorded on this computer: what that recording is doing now. Once said, the
    /// server is never asked to buffer a share. `ViewKey::Voice` says when it changed.
    pub fn set_local_replay(&self, status: LocalReplayStatus) {
        self.write(|state, _| {
            if state.w4_platform.local_replay != Some(status) {
                state.w4_platform.local_replay = Some(status);
                state.view_changed(ViewKey::Voice);
            }
        });
    }

    /// [`Core::set_local_replay`]'s last status; `None` while the server records replays.
    pub fn local_replay(&self) -> Option<LocalReplayStatus> {
        self.read(|state| state.w4_platform.local_replay)
    }

    /// Whether this computer may record a replay in the call it is in: not in a channel of a
    /// community where this user is known to lack `CAPTURE_REPLAY`. A channel's own overrides
    /// aren't among the capabilities the server sends, so they aren't applied.
    pub fn local_replay_allowed(&self) -> bool {
        self.write(|state, _| {
            let Some(VoiceRoom::Channel {
                community_id: Some(community_id),
                ..
            }) = state.voice.room.clone()
            else {
                return true;
            };
            let me = state.me_id().to_owned();
            let standing = state.w5b_standing(&community_id, &me);
            standing.owner || !standing.known || standing.actions.contains("CAPTURE_REPLAY")
        })
    }

    /// The platform's sleep inhibitor, held while a call runs.
    pub fn set_keep_awake(&self, keep_awake: Arc<dyn KeepAwake>) {
        self.write(|state, _| state.w4_platform.keep_awake = Some(keep_awake));
    }

    pub(crate) fn set_awake(&self, on: bool) {
        let keep_awake = self.read(|state| state.w4_platform.keep_awake.clone());
        if let Some(keep_awake) = keep_awake
            && let Err(error) = keep_awake.set(on)
        {
            log::warn!("keeping the system awake ({on}) failed: {error}");
        }
    }

    /// Joins this DM or group DM's call, leaving any other call first. Fails as `join_voice` does;
    /// a blocked 1:1 DM is the server's refusal.
    pub async fn join_dm_call(&self, dm_group_id: String) -> Result<(), CoreError> {
        self.join_room(VoiceRoom::Dm { dm_group_id }, None).await
    }

    /// Joins a DM's call as Retry chose: muted and deafened as the call it replaces was.
    pub async fn join_dm_call_with(
        &self,
        dm_group_id: String,
        options: VoiceJoinOptions,
    ) -> Result<(), CoreError> {
        self.join_room(VoiceRoom::Dm { dm_group_id }, Some(options))
            .await
    }

    /// The call ringing now, if any (`ViewKey::IncomingCall`).
    pub fn incoming_call(&self) -> Option<IncomingCallView> {
        self.read(|state| {
            let mut ring = state.w4.incoming.clone()?;
            ring.call_elsewhere = state.call_elsewhere.clone();
            Some(ring)
        })
    }

    /// Answers the ringing call: stops the ring and joins it (`join_dm_call`). If the join fails
    /// while the caller is still calling, the ring comes back (its sound, its notification, its
    /// banner, with the time it had left), so Accept can be pressed again. It does not when the
    /// call is over by then (the caller hung up, or it was answered or declined on another
    /// device), when the ring ran out, when another call rings now, or when the join was only
    /// replaced or left by the user.
    pub async fn accept_incoming_call(&self) -> Result<(), CoreError> {
        let call = self.write(|state, _| {
            let call = state.w4.incoming.clone();
            let start = state.w4.incoming_call;
            state.w4_stop_ring(RingStop::Here);
            if let Some(call) = &call {
                state.w4.answering = Some(Answering {
                    call: call.clone(),
                    start,
                    failed_at: state.w4.diagnostics.last_failure.as_ref().map(|f| f.at_ms),
                    over: false,
                });
            }
            call
        });
        let call = call.ok_or_else(|| unavailable("answering with no call ringing"))?;
        let dm_group_id = call.dm_group_id.clone();
        let result = self.join_dm_call(call.dm_group_id).await;
        self.write(|state, now| state.w4_answered(&dm_group_id, result.is_ok(), now));
        result
    }

    /// Stops the ring and tells the server, best-effort: the caller's 1:1 call ends there
    /// (`dmVoiceCallDeclined` goes to the DM's room) and this account's other devices stop
    /// ringing. The failure is only logged: the ring has already stopped here. With no ring there
    /// is nothing to tell anyone.
    pub fn decline_incoming_call(&self) {
        self.write(|state, _| {
            let Some(call) = state.w4.incoming.clone() else {
                return;
            };
            state.w4_stop_ring(RingStop::Here);
            if state.me.is_some() {
                state.push_effect(Effect::DeclineDmCall {
                    dm_group_id: call.dm_group_id,
                    epoch: state.session_epoch,
                });
            }
        });
    }

    /// [`Core::decline_incoming_call`]'s request, in the background. A session that ended meanwhile
    /// has nobody to tell.
    pub(crate) async fn decline_dm_call(&self, dm_group_id: String, epoch: u64) {
        let Some(services) = self.services().cloned() else {
            return;
        };
        if self.read(|state| state.session_epoch) != epoch {
            return;
        }
        if let Err(error) = services
            .backend
            .dm_voice_presence_controller_decline_dm_voice_call(dm_group_id)
            .await
        {
            log::warn!("declining the DM call failed: {error}");
        }
    }

    /// A ring a Web Push brought ([`PushedCallRing`]): rings here as the socket's would, unless
    /// this DM already rings, its call is ours, or the ring is past its expiry.
    pub fn push_incoming_call(&self, ring: PushedCallRing) {
        self.write(|state, now| state.w4_pushed_ring(&ring, now));
    }

    /// Stops the ring for this DM without declining: the host is answering it and the join runs
    /// next, so nobody is told and the in-app ringtone must not keep going (or start again).
    pub fn stop_ring_for(&self, dm_group_id: String) {
        self.write(|state, _| {
            if state.ringing_for(&dm_group_id) {
                state.w4_stop_ring(RingStop::Here);
            }
        });
    }

    /// A cancel push: the ring for this DM, if it is the one ringing, stops. `started_at_ms` is
    /// the cancelled call's start; `false` when a later call is ringing (or being answered), so
    /// the host leaves that ring alone too.
    pub fn push_call_cancelled(&self, dm_group_id: String, started_at_ms: Option<u64>) -> bool {
        self.write(|state, now| state.w4_pushed_cancel(&dm_group_id, started_at_ms, now))
    }

    /// The host calls this at the ring's `expires_at_ms`: a ring past it stops. Does nothing
    /// otherwise, so calling it early or twice is harmless.
    pub fn expire_incoming_call(&self) {
        self.write(|state, now| {
            if state
                .w4
                .incoming
                .as_ref()
                .is_some_and(|call| now >= call.expires_at_ms)
            {
                state.w4_stop_ring(RingStop::Here);
            }
        });
    }
}

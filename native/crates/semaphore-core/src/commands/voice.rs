//! Voice calls: join, leave, mute, deafen, tokens, presence and the media engine's reports.

use crate::backend::BackendError;
use crate::cache::keys;
use crate::client::{Core, Effect, JoinFailureReport, State};
use crate::model::{
    CAMERA_NOT_ALLOWED, JoinFailure, JoinFailureClass, LocalMediaView, LocalShare, ParticipantView,
    SCREEN_NOT_ALLOWED, ScreenShareRequest, ShareVideoCodec, ShareVp8Reason, SoundCue, UserView,
    VideoDemand, ViewKey, VoiceEndReason, VoiceEnded, VoiceJoinMode, VoiceJoinOptions,
    VoiceModerationCaps, VoicePreJoinView, VoiceRoom, VoiceStatus, VoiceView, WatchedStream,
};
use crate::platform::{CoreError, CoreEvent, MicStart};
use crate::resync::unavailable;
use crate::voice_bitrate::channel_bitrate_kbps;
use semaphore_wire::enums::RbacAction;
use semaphore_wire::types as wire;

/// How a join ended: still the one wanted, or replaced (or left) while it ran, with what it had
/// done by then.
enum Joined {
    Current,
    Stale { connected: bool, announced: bool },
}

/// How a failed REST call during a join is filed (the backend's `VoiceJoinErrorClass`).
fn failure_class(error: &BackendError) -> JoinFailureClass {
    match error.status {
        0 => JoinFailureClass::ServerUnreachable,
        401 => JoinFailureClass::Session,
        403 => JoinFailureClass::Permission,
        404 => JoinFailureClass::NotFound,
        500.. => JoinFailureClass::ServerError,
        _ => JoinFailureClass::Unknown,
    }
}

/// A LiveKit address's host, for the debug panel: never its path or query.
fn url_host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = if host.starts_with('[') {
        host.split(']').next().map(|h| format!("{h}]"))?
    } else {
        host.split(':').next()?.to_owned()
    };
    (!host.is_empty()).then_some(host)
}

/// The voice event log's name for a room. Never its id: the log is attached to reports.
fn room_kind(room: &VoiceRoom) -> &'static str {
    match room {
        VoiceRoom::Channel { .. } => "channel",
        VoiceRoom::Dm { .. } => "dm",
    }
}

/// The log's name for a call status.
fn status_name(status: VoiceStatus) -> &'static str {
    match status {
        VoiceStatus::Disconnected => "disconnected",
        VoiceStatus::Connecting => "connecting",
        VoiceStatus::Connected => "connected",
        VoiceStatus::Reconnecting => "reconnecting",
    }
}

/// The log's name for a join failure, snake case like the backend's class.
fn class_name(class: JoinFailureClass) -> &'static str {
    match class {
        JoinFailureClass::MediaUnreachable => "media_unreachable",
        JoinFailureClass::ServerUnreachable => "server_unreachable",
        JoinFailureClass::Permission => "permission",
        JoinFailureClass::NotFound => "not_found",
        JoinFailureClass::Session => "session",
        JoinFailureClass::ServerError => "server_error",
        JoinFailureClass::Unknown => "unknown",
    }
}

/// How often the server is asked to take a deafen change before it waits for a reconnect or the
/// next change. The waits between double from one second.
const DEAFEN_ATTEMPTS: u32 = 4;

/// A failure's message, safe for the log: secrets removed and capped as Electron caps its 500.
fn log_message(message: &str) -> String {
    crate::redact::redact(message).chars().take(500).collect()
}

impl State {
    /// After a join or a reconnect: the server may have dropped what it was told, or never have
    /// got it.
    pub(crate) fn resend_deafen(&mut self) {
        if self.voice.room.is_some() && (self.voice.deafened || self.deafen_unsent) {
            self.deafen_change += 1;
            self.push_effect(Effect::SendDeafen);
        }
    }

    /// The call ended and the user didn't ask: the engine lost it, or core learned it can't come
    /// back. What Retry needs is kept in `ended`, and the server hears we left the channel.
    pub(crate) fn voice_lost(&mut self, error: Option<String>) {
        self.voice_lost_because(None, error);
    }

    /// [`Self::voice_lost`] with the reason core knows (`None`: from what the engine said).
    pub(crate) fn voice_lost_because(
        &mut self,
        reason: Option<VoiceEndReason>,
        error: Option<String>,
    ) {
        // Muted by the room: the engine's report says, which unlike its `muted` isn't set by push to
        // talk's key being up. Read while the room is still here. Kept apart from my own mute, so a
        // retry doesn't make the room's mine.
        let room_muted =
            self.me_server_muted() || self.media.as_ref().is_some_and(|media| media.server_muted);
        let channel_id = self.voice.channel_id.take();
        let room = self.voice.room.take();
        let was = self.voice.status;
        let status = status_name(was);
        // Retry joins the room again as the call was left, never with a mic the user had turned off.
        // Their own mute only: deafened shuts the mic by itself, and undeafening restores this.
        let options = VoiceJoinOptions {
            muted: self.voice.muted,
            deafened: self.voice.deafened,
            room_muted,
        };
        self.voice = VoiceView {
            error: error.clone(),
            ended: room.clone().map(|room| VoiceEnded {
                room,
                reason: reason.unwrap_or_else(|| {
                    VoiceEndReason::of_engine_end(
                        was == VoiceStatus::Reconnecting,
                        error.as_deref(),
                    )
                }),
                while_reconnecting: was == VoiceStatus::Reconnecting,
                error: error.clone(),
                options,
            }),
            ..VoiceView::default()
        };
        self.media = None;
        // The engine's numbers were this call's: the next one starts without them.
        self.w4.diagnostics.media = None;
        if let Some(channel_id) = channel_id {
            self.push_effect(Effect::LeavePresence(channel_id));
        }
        self.view_changed(ViewKey::Voice);
        if let Some(room) = &room {
            log::debug!("voice call ended target={}", room_kind(room));
            log::warn!(
                target: "voice",
                "call-ended target={} from={} message=\"{}\"",
                room_kind(room),
                status,
                log_message(error.as_deref().unwrap_or(""))
            );
        }
    }
}

/// Once the call token is back, a join waits no longer than this for a channel it doesn't have
/// yet: the call matters more. A rate that comes later is read again and applied to the call.
const CHANNEL_BITRATE_GRACE: std::time::Duration = std::time::Duration::from_millis(250);

/// The longest one read of a channel's bitrate takes.
const CHANNEL_BITRATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// A token refusal no retry can change: access to the room is gone (403: banned, removed, the
/// channel made private) or the room is (404). The web ends the call at once on these too
/// (`definitiveRejoinFailure`). A 401 has already ended the whole session (`backend_failed`).
///
/// Only an answer the API itself wrote counts, as the web counts only a parsed NestJS body
/// (`httpStatusOf`): a proxy's own 404 or 403 is passing. Traefik with no ready backend (a
/// single-replica backend restarting, the very blip a rejoin rides out) answers
/// `404 page not found`. `semaphore_api`'s `unparsed()` keeps such a body's status with the code
/// `UNKNOWN`, which the API never sends for these: its filter gives them `FORBIDDEN`, `NOT_FOUND`
/// or a more specific code.
fn token_refused_for_good(error: &BackendError) -> bool {
    matches!(error.status, 403 | 404) && error.code.as_str() != UNPARSED_CODE
}

/// The code `semaphore_api` gives a body that isn't the API's `ErrorResponseDto`.
const UNPARSED_CODE: &str = "UNKNOWN";

fn voice_token_request(
    me: &UserView,
    channel_id: &str,
    sounds: bool,
    shows_replay_notice: bool,
) -> wire::CreateTokenDto {
    wire::CreateTokenDto {
        identity: me.id.clone(),
        name: Some(me.username.clone()),
        room_id: channel_id.to_owned(),
        // Left out unless the engine plays them, so the server keeps the old way for this client.
        sound_events: sounds.then_some(true),
        // Left out by an app that doesn't show the notice: its voice stays out of replays.
        replay_notice: shows_replay_notice.then_some(true),
        ttl: None,
    }
}

/// A call a camera or share can start in: one that's up, or rejoining (the engine republishes).
impl State {
    /// A join that hasn't reached the engine, which may still be in the call before.
    fn joining_over_another_call(&self) -> bool {
        self.voice.status == VoiceStatus::Connecting && self.w4_platform.engine_call != self.call
    }

    /// The room I'm connected to doesn't let me send the mic. Only once the engine says it is
    /// connected: while it joins or rejoins it has no permissions to report, which is no refusal.
    fn room_refuses_mic(&self) -> bool {
        self.rights_known()
            && self
                .media
                .as_ref()
                .is_some_and(|media| !media.local.may_speak)
    }

    /// Connected, and the engine has said so too: only then do its `may_*` mean anything.
    fn rights_known(&self) -> bool {
        self.voice.status == VoiceStatus::Connected
            && self
                .media
                .as_ref()
                .is_some_and(|media| media.status == VoiceStatus::Connected)
    }
}

fn log_leave(room: Option<&VoiceRoom>) {
    if let Some(room) = room {
        log::debug!("voice leave target={}", room_kind(room));
        log::info!(target: "voice", "leave target={}", room_kind(room));
    }
}

impl State {
    /// The cached channel's own bitrate. `None`: the channel isn't cached.
    fn cached_channel_bitrate(&self, channel_id: &str) -> Option<Option<u32>> {
        self.cached_channel(channel_id)
            .map(|(_, channel)| channel_bitrate_kbps(channel.voice_bitrate_kbps))
    }

    /// The server said what `channel_id` sends at: kept if that's the call we are in or joining,
    /// and the engine hears it once it has the call.
    pub(crate) fn channel_bitrate_seen(&mut self, channel_id: &str, kbps: Option<u32>) {
        if self.voice.channel_id.as_deref() != Some(channel_id) {
            return;
        }
        self.w4_platform.heard_kbps = Some(kbps);
        if self.w4_platform.engine_call != self.call || self.w4_platform.channel_kbps == kbps {
            return;
        }
        self.w4_platform.channel_kbps = kbps;
        self.push_effect(Effect::ChannelBitrate);
    }

    /// The channel lists were read again: a change missed while offline reaches the call.
    pub(crate) fn sync_channel_bitrate(&mut self) {
        let Some(channel_id) = self.voice.channel_id.clone() else {
            return;
        };
        if let Some(kbps) = self.cached_channel_bitrate(&channel_id) {
            self.channel_bitrate_seen(&channel_id, kbps);
        }
    }

    /// Drops this core's call: the channel it was in, and the room.
    fn leave_call(&mut self) -> (Option<String>, Option<VoiceRoom>) {
        let channel_id = self.voice.channel_id.take();
        let room = self.voice.room.take();
        self.voice = VoiceView::default();
        self.media = None;
        self.w4.diagnostics.media = None;
        self.view_changed(ViewKey::Voice);
        (channel_id, room)
    }

    /// See [`Core::voice_timed_out_until_ms`].
    pub(crate) fn voice_timed_out_until_ms(&self, now_ms: u64) -> Option<i64> {
        let Some(VoiceRoom::Channel {
            channel_id,
            community_id: Some(community_id),
        }) = &self.voice.room
        else {
            return None;
        };
        self.cache
            .capabilities(&keys::scoped(keys::CAPABILITIES, community_id))?
            .channels
            .iter()
            .find(|capability| capability.channel_id == *channel_id)?
            .timed_out_until
            .map(|at| at.as_millisecond())
            .filter(|until| u64::try_from(*until).is_ok_and(|until| until > now_ms))
    }
}

fn in_call(status: VoiceStatus) -> bool {
    matches!(status, VoiceStatus::Connected | VoiceStatus::Reconnecting)
}

fn failed(error: &CoreError) -> LocalShare {
    LocalShare::Failed {
        message: error.line_or(crate::wording::SERVER_ERROR),
    }
}

fn left_while_starting() -> CoreError {
    CoreError::Failed {
        message: "the call ended while it was starting".into(),
    }
}

/// The call now has it on, or is starting it.
fn wanted(share: &LocalShare) -> bool {
    matches!(share, LocalShare::On | LocalShare::Starting)
}

/// A failure in `now` that the engine's report `before` didn't have. One it had already reported
/// is from before.
fn newly_failed(before: Option<&LocalShare>, now: &LocalShare) -> bool {
    matches!(now, LocalShare::Failed { .. }) && before != Some(now)
}

/// Keeps what a start that answers later must know: a failure reported since it was asked for,
/// for as long as the reports say so.
fn keep_failure(kept: &mut Option<LocalShare>, before: Option<&LocalShare>, now: &LocalShare) {
    if newly_failed(before, now) {
        *kept = Some(now.clone());
    } else if !matches!(now, LocalShare::Failed { .. }) {
        *kept = None;
    }
}

/// The engine was sending it, isn't now, and core still thinks it's on.
fn ended(core: &LocalShare, before: &LocalShare, now: &LocalShare) -> bool {
    *core == LocalShare::On && *before == LocalShare::On && *now != LocalShare::On
}

impl Core {
    pub(crate) fn send_channel_bitrate(&self) {
        let Some(media) = self.services().and_then(|services| services.media.clone()) else {
            return;
        };
        // After a `start_with` on its way, so the older value can't land last.
        let _order = self.mic_order();
        if let Some(kbps) = self.read(|state| {
            state
                .voice
                .channel_id
                .is_some()
                .then_some(state.w4_platform.channel_kbps)
        }) {
            media.set_channel_bitrate(kbps);
        }
    }

    /// A voice channel's bitrate, asked of the server when no channel list has it. `None` when it
    /// is cached, a DM's, or not answered in time.
    async fn unlisted_channel_bitrate(&self, room: &VoiceRoom) -> Option<u32> {
        let VoiceRoom::Channel { channel_id, .. } = room else {
            return None;
        };
        if self.read(|state| state.cached_channel_bitrate(channel_id).is_some()) {
            return None;
        }
        let services = self.services()?;
        let ask = services
            .backend
            .channels_controller_find_one(channel_id.clone());
        match tokio::time::timeout(CHANNEL_BITRATE_TIMEOUT, ask).await {
            Ok(Ok(channel)) => channel_bitrate_kbps(channel.voice_bitrate_kbps),
            Ok(Err(error)) => {
                log::warn!("reading the channel's bitrate failed: {error}");
                None
            }
            Err(_) => None,
        }
    }

    /// The join went ahead without the channel's answer: asks again, for the running call.
    pub(crate) async fn read_channel_bitrate(&self) {
        let (call, channel_id) = self.read(|state| (state.call, state.voice.channel_id.clone()));
        let Some(channel_id) = channel_id else {
            return;
        };
        let room = VoiceRoom::Channel {
            channel_id: channel_id.clone(),
            community_id: None,
        };
        if let Some(kbps) = self.unlisted_channel_bitrate(&room).await {
            self.write(|state, _| {
                // The answer is for the call that asked, and a change heard meanwhile is newer.
                if state.call == call && state.w4_platform.heard_kbps.is_none() {
                    state.channel_bitrate_seen(&channel_id, Some(kbps));
                }
            });
        }
    }

    /// Whether this server's voice channels can set a bitrate (`apiLevel` 3).
    pub fn takes_channel_bitrate(&self) -> bool {
        self.server_info().is_some_and(|info| info.voice_bitrate)
    }

    /// Joins a voice channel with the mute and deafen already asked for (the bar's toggles work
    /// before a join), or unmuted when nothing was asked.
    pub async fn join_voice(&self, channel_id: String) -> Result<(), CoreError> {
        self.join_room(
            VoiceRoom::Channel {
                channel_id,
                community_id: None,
            },
            None,
        )
        .await
    }

    /// Joins a voice channel as the pre-join screen chose: muted ("Join muted"), deafened, or both.
    /// The engine is told before it connects, so the call starts that way.
    pub async fn join_voice_with(
        &self,
        channel_id: String,
        options: VoiceJoinOptions,
    ) -> Result<(), CoreError> {
        self.join_room(
            VoiceRoom::Channel {
                channel_id,
                community_id: None,
            },
            Some(options),
        )
        .await
    }

    /// When my community timeout ends, while I'm in a channel's call and one runs: from the
    /// channel capabilities the community's screens already load (nothing is fetched here), so
    /// the call bar can say "you can listen until ...". `None` in a DM call, with no timeout, or
    /// while those capabilities haven't arrived. `ViewKey::Voice` says when it changes, but
    /// core keeps no timer: nothing says when the time passes, so the app sets its own.
    pub fn voice_timed_out_until_ms(&self) -> Option<i64> {
        let now = self.now_ms();
        self.read(|state| state.voice_timed_out_until_ms(now))
    }

    /// Whether someone other than this user is in the DM's call now, asked of the server.
    pub async fn dm_call_has_others(&self, dm_group_id: String) -> Result<bool, CoreError> {
        let (services, _) = self.begin("DM call presence")?;
        let presence = services
            .backend
            .dm_voice_presence_controller_get_dm_presence(dm_group_id)
            .await
            .map_err(|error| self.backend_failed(error))?;
        let me = self.read(|state| state.me_id().to_owned());
        Ok(presence.users.iter().any(|user| user.id != me))
    }

    /// A voice channel this user isn't in, as the pre-join screen shows it: who's here, which join
    /// controls the channel's permissions allow, and whether joining would move them from another
    /// call. `ViewKey::Voice` says when to read again.
    pub fn voice_prejoin(&self, community_id: String, channel_id: String) -> VoicePreJoinView {
        self.write(|state, _| {
            let channels_key = keys::scoped(keys::CHANNELS, &community_id);
            let capabilities_key = keys::scoped(keys::CAPABILITIES, &community_id);
            let presence_key = keys::scoped(keys::VOICE_PRESENCE, &channel_id);
            state.ensure_query(channels_key.clone());
            state.ensure_query(capabilities_key.clone());
            state.ensure_query(presence_key.clone());
            let channel = state
                .cache
                .channels(&channels_key)
                .and_then(|channels| channels.iter().find(|channel| channel.id == channel_id))
                .cloned();
            let capability = state
                .cache
                .capabilities(&capabilities_key)
                .and_then(|capabilities| {
                    capabilities
                        .channels
                        .iter()
                        .find(|capability| capability.channel_id == channel_id)
                })
                .cloned();
            let mode = match &capability {
                Some(capability) if !capability.connect => VoiceJoinMode::None,
                Some(capability) if !capability.speak => VoiceJoinMode::ListenOnly,
                // Unknown yet (the read is on its way): offer both, and let the server refuse.
                _ => VoiceJoinMode::Full,
            };
            let connected_elsewhere = state
                .voice
                .channel_id
                .as_deref()
                .filter(|current| *current != channel_id)
                .and_then(|current| {
                    state.cache.channels(&channels_key).and_then(|channels| {
                        channels
                            .iter()
                            .find(|channel| channel.id == current)
                            .map(|channel| channel.name.clone())
                    })
                });
            VoicePreJoinView {
                state: state.load_of(&presence_key),
                channel_id: channel_id.clone(),
                community_id,
                channel_name: channel.map(|channel| channel.name).unwrap_or_default(),
                users: Core::presence_users(state, &channel_id),
                mode,
                timed_out_until_ms: capability
                    .and_then(|capability| capability.timed_out_until)
                    .map(|at| at.as_millisecond()),
                connected_elsewhere,
                elsewhere_note: state
                    .call_elsewhere
                    .as_deref()
                    .filter(|_| state.voice.room.is_none())
                    .map(crate::wording::call_elsewhere_note),
                muted: state.voice.muted,
                deafened: state.voice.deafened,
            }
        })
    }

    /// Joins a channel's call or a DM's (W4), leaving any other call first. A channel's
    /// `community_id` is filled from the cached channel lists. `Some` starts the call as those
    /// options say; `None` keeps the mute and deafen already chosen (or unmuted, when none were).
    pub(crate) async fn join_room(
        &self,
        room: VoiceRoom,
        options: Option<VoiceJoinOptions>,
    ) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("voice"))?.clone();
        let media = services.media.clone().ok_or_else(|| unavailable("voice"))?;
        let me = self
            .read(|state| state.me.clone())
            .ok_or_else(|| unavailable("voice while signed out"))?;
        let started = self.now_ms();
        let (muted, deafened, call, room) = self.write(|state, now| {
            let room = match room {
                VoiceRoom::Channel { channel_id, .. } => VoiceRoom::Channel {
                    community_id: state.community_of_channel(&channel_id),
                    channel_id,
                },
                dm => dm,
            };
            // Leaving another channel call that's up: the server hears of it. A DM call has no
            // presence leave, and a join still running leaves its own when it finds it's stale.
            if let Some(VoiceRoom::Channel { channel_id, .. }) = &state.voice.room
                && channel_id != room.id()
                && in_call(state.voice.status)
            {
                state.push_effect(Effect::LeavePresence(channel_id.clone()));
            }
            state.voice.status = VoiceStatus::Connecting;
            state.voice.channel_id = match &room {
                VoiceRoom::Channel { channel_id, .. } => Some(channel_id.clone()),
                VoiceRoom::Dm { .. } => None,
            };
            state.voice.room = Some(room.clone());
            state.voice.reconnect_attempt = None;
            state.voice.error = None;
            state.voice.ended = None;
            // A camera or share belongs to one call.
            state.voice.local = LocalMediaView::default();
            state.media = None;
            state.call += 1;
            media.joining(state.call);
            state.call_ended_early = None;
            if let Some(options) = options {
                state.voice.muted = options.muted;
                state.voice.deafened = options.deafened;
            }
            state.w4_platform.heard_kbps = None;
            state.w4_platform.join_room_muted = options.is_some_and(|options| options.room_muted);
            state.view_changed(ViewKey::Voice);
            state.ensure_query(State::room_presence_key(&room));
            // Whose entrance sounds are silent: one may arrive before the join is done.
            if matches!(room, VoiceRoom::Channel { .. }) {
                state.ensure_query(keys::op(keys::FRIENDS));
            }
            state.w4_log(now, format!("joining {}", room_kind(&room)));
            (state.voice.muted, state.voice.deafened, state.call, room)
        });
        log::info!(
            target: "voice",
            "join target={} muted={} deafened={}",
            room_kind(&room),
            muted,
            deafened
        );
        log::debug!(
            "voice join target={} muted={} deafened={}",
            room_kind(&room),
            muted,
            deafened
        );
        // The engine may still be in the call this one replaces: only what shuts goes to it now,
        // and the rest with the connect.
        if deafened {
            media.set_deafened(true);
        }
        if muted {
            media.set_muted(true);
        }
        let fail = |error: BackendError| (failure_class(&error), self.backend_failed(error));
        // Whether this join is still the one the user wants: checked after every wait, so a join
        // replaced while it waited neither connects, nor announces itself, nor rings a DM.
        let current =
            || self.read(|state| state.call == call && state.voice.room.as_ref() == Some(&room));
        let stale = |connected: bool, announced: bool| {
            Ok::<_, (JoinFailureClass, CoreError)>(Joined::Stale {
                connected,
                announced,
            })
        };
        let joined = async {
            let info = services
                .backend
                .livekit_controller_get_connection_info()
                .await
                .map_err(fail)?;
            if !current() {
                return stale(false, false);
            }
            let notice = self.read(|state| state.w4_platform.shows_replay_notice);
            let request = voice_token_request(&me, room.id(), media.plays_sound_events(), notice);
            let asked_for_sounds = request.sound_events == Some(true);
            let asked = async {
                match &room {
                    VoiceRoom::Channel { .. } => {
                        services
                            .backend
                            .livekit_controller_generate_token(request)
                            .await
                    }
                    VoiceRoom::Dm { .. } => {
                        services
                            .backend
                            .livekit_controller_generate_dm_token(request)
                            .await
                    }
                }
            };
            // Alongside the token, so a join doesn't wait for one after the other.
            let read = self.unlisted_channel_bitrate(&room);
            tokio::pin!(asked, read);
            let mut answered = None;
            let token = loop {
                tokio::select! {
                    kbps = &mut read, if answered.is_none() => answered = Some(kbps),
                    token = &mut asked => break token,
                }
            };
            let token = token.map_err(fail)?;
            if answered.is_none() {
                answered = tokio::time::timeout(CHANNEL_BITRATE_GRACE, read).await.ok();
            }
            let read_late = answered.is_none();
            let read_kbps = answered.flatten();
            // Missing means a server from before the events: the old way.
            let sounds = asked_for_sounds && token.sound_events == Some(true);
            self.write(|state, _| state.set_sound_events(call, sounds));
            let url = token.url.or(info.url).ok_or_else(|| {
                (
                    JoinFailureClass::ServerError,
                    CoreError::Failed {
                        message: "the server gave no LiveKit address".into(),
                    },
                )
            })?;
            {
                // A press waits until the engine has what this call starts with, or it would be
                // overwritten by what was read before it.
                let _order = self.mic_order();
                let start = self.write(|state, _| {
                    if state.call != call || state.voice.room.as_ref() != Some(&room) {
                        return None;
                    }
                    state.w4.diagnostics.server_host = url_host(&url);
                    state.w4_platform.engine_call = call;
                    let channel_kbps = match &room {
                        VoiceRoom::Channel { channel_id, .. } => {
                            state.w4_platform.heard_kbps.unwrap_or_else(|| {
                                state
                                    .cached_channel_bitrate(channel_id)
                                    .unwrap_or(read_kbps)
                            })
                        }
                        VoiceRoom::Dm { .. } => None,
                    };
                    state.w4_platform.channel_kbps = channel_kbps;
                    // What's shown now, as toggled while this waited.
                    Some(MicStart {
                        channel_kbps,
                        muted: state.voice.muted,
                        deafened: state.voice.deafened,
                        room_muted: state.w4_platform.join_room_muted,
                    })
                });
                let Some(start) = start else {
                    return stale(false, false);
                };
                media.start_with(call, start);
            }
            media
                .connect(url, token.token, call)
                .await
                .map_err(|error| (JoinFailureClass::MediaUnreachable, error))?;
            if !current() {
                return stale(true, false);
            }
            if read_late {
                self.write(|state, _| state.push_effect(Effect::ReadChannelBitrate));
            }
            match &room {
                VoiceRoom::Channel { channel_id, .. } => {
                    services
                        .backend
                        .voice_presence_controller_join_presence(channel_id.clone())
                        .await
                        .map_err(fail)?;
                    if !current() {
                        return stale(true, true);
                    }
                }
                // LiveKit's webhook lists us too, so a failure here only waits for it.
                VoiceRoom::Dm { dm_group_id } => {
                    if let Err(error) = services
                        .backend
                        .dm_voice_presence_controller_refresh_dm_presence(dm_group_id.clone())
                        .await
                    {
                        log::warn!("announcing DM call presence failed: {error}");
                    }
                    if !current() {
                        return stale(true, false);
                    }
                }
            }
            Ok(Joined::Current)
        }
        .await;
        let leave_presence = |state: &mut crate::client::State| {
            if let VoiceRoom::Channel { channel_id, .. } = &room {
                state.push_effect(Effect::LeavePresence(channel_id.clone()));
            }
        };
        let left = || CoreError::Failed {
            message: "the call was left while joining".into(),
        };
        let (result, disconnect) = self.write(|state, now| {
            let is_current = state.call == call && state.voice.room.as_ref() == Some(&room);
            // The engine dropped the call while this ran, for a reason it names (answered on
            // another device, removed, room closed): an ending with its own words, not a failed
            // join. So no failure is recorded, which keeps a DM from ringing again and the apps
            // from offering Retry, and they hear the word for a join with nothing to say.
            let named = is_current
                .then(|| state.call_ended_early.clone().flatten())
                .flatten()
                .and_then(|error| {
                    Some((VoiceEndReason::from_engine_error(&error)?, error))
                });
            if let Some((reason, error)) = named {
                state.call_ended_early = None;
                if matches!(room, VoiceRoom::Channel { .. }) {
                    state.push_event(CoreEvent::Sound {
                        cue: SoundCue::Error,
                    });
                }
                state.voice_lost_because(Some(reason), Some(error));
                return (Err(left()), false);
            }
            let joined = match joined {
                Err((class, error)) if !is_current => {
                    // Replaced while it ran: its failure is nobody's.
                    log::info!(
                        target: "voice",
                        "join-superseded target={} error_class={} message=\"{}\"",
                        room_kind(&room),
                        class_name(class),
                        log_message(&error.to_string())
                    );
                    return (Err(error), false);
                }
                Err((class, error)) => {
                    let duration_ms = now.saturating_sub(started);
                    let message = error.to_string();
                    // Secrets out, capped at 500, for the log and the report; the panel keeps the
                    // message as it was.
                    let redacted = log_message(&message);
                    state.w4.diagnostics.last_failure = Some(JoinFailure {
                        class,
                        message,
                        duration_ms,
                        at_ms: now,
                    });
                    state.w4.diagnostics.last_failure_room = Some(room.clone());
                    state.w4_log(now, format!("join failed ({class:?}): {error}"));
                    log::warn!(
                        target: "voice",
                        "join-failed target={} error_class={} duration_ms={} message=\"{}\"",
                        room_kind(&room),
                        class_name(class),
                        duration_ms,
                        redacted
                    );
                    // The server's log hears of it, as the web's does: one a minute, and only for
                    // the failure the panel keeps (a superseded join's isn't).
                    let epoch = state.session_epoch;
                    if self.claim_join_failure_report(now) {
                        state.push_effect(Effect::ReportJoinFailure(JoinFailureReport {
                            class,
                            message: redacted,
                            duration_ms,
                            channel_id: match &room {
                                VoiceRoom::Channel { channel_id, .. } => Some(channel_id.clone()),
                                VoiceRoom::Dm { .. } => None,
                            },
                            is_dm: matches!(room, VoiceRoom::Dm { .. }),
                            epoch,
                        }));
                    }
                    // A channel's only, as the web's join button: a DM answer that fails rings again.
                    if matches!(room, VoiceRoom::Channel { .. }) {
                        state.push_event(CoreEvent::Sound {
                            cue: SoundCue::Error,
                        });
                    }
                    state.voice = VoiceView::default();
                    state.media = None;
                    state.w4.diagnostics.media = None;
                    state.view_changed(ViewKey::Voice);
                    // A failed join may have left the engine in an earlier call (the join failed
                    // before it connected, or it connected and then failed): nobody may stay in
                    // a call with no bar showing. `disconnect` is a no-op when nothing is up.
                    return (Err(error), true);
                }
                Ok(joined) => joined,
            };
            if let Joined::Stale {
                connected,
                announced,
            } = joined
            {
                // The engine is this join's only while no newer join has connected it: then it
                // leaves the room. A newer join that hasn't connected yet will itself.
                let disconnect = connected && state.w4_platform.engine_call == call;
                // Announced in a channel nobody is in now: the server hears it's left, unless the
                // join that replaced this one is in that same channel.
                let same_room = state
                    .voice
                    .room
                    .as_ref()
                    .is_some_and(|now_in| now_in.id() == room.id());
                if announced && state.me.is_some() && !same_room {
                    leave_presence(state);
                }
                return (Err(left()), disconnect);
            }
            if !is_current {
                return (Err(left()), false);
            }
            let ended = state.call_ended_early.take();
            match ended {
                None => {
                    state.voice.status = VoiceStatus::Connected;
                    // Joined deafened, or deafened while joining: the server hears once in.
                    state.resend_deafen();
                    state.view_changed(ViewKey::Voice);
                    state.w4_log(now, "connected");
                    log::info!(
                        target: "voice",
                        "joined target={} duration_ms={}",
                        room_kind(&room),
                        now.saturating_sub(started)
                    );
                    // As the web does after a join (`voiceActions.ts`): the roster read at the
                    // start may predate us, and our own join event may not come.
                    state.invalidate(&State::room_presence_key(&room));
                    state.preload_sounds_soon();
                    (Ok(()), false)
                }
                // The engine connected and dropped again before this finished. The server has heard
                // of the join, so it hears of the leave too.
                Some(error) => {
                    if matches!(room, VoiceRoom::Channel { .. }) {
                        state.push_event(CoreEvent::Sound {
                            cue: SoundCue::Error,
                        });
                    }
                    state.voice = VoiceView {
                        error: error.clone(),
                        ..VoiceView::default()
                    };
                    state.media = None;
                    leave_presence(state);
                    state.view_changed(ViewKey::Voice);
                    let message = error.unwrap_or_else(|| "the call ended as it started".into());
                    let duration_ms = now.saturating_sub(started);
                    // A failed join to the apps too, with no report to the server.
                    state.w4.diagnostics.last_failure = Some(JoinFailure {
                        class: JoinFailureClass::Unknown,
                        message: message.clone(),
                        duration_ms,
                        at_ms: now,
                    });
                    state.w4.diagnostics.last_failure_room = Some(room.clone());
                    log::warn!(
                        target: "voice",
                        "join-failed target={} error_class=call_ended duration_ms={} message=\"{}\"",
                        room_kind(&room),
                        duration_ms,
                        log_message(&message)
                    );
                    (Err(CoreError::Failed { message }), false)
                }
            }
        });
        if disconnect {
            media.disconnect().await;
        }
        result
    }

    pub async fn leave_voice(&self) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("voice"))?.clone();
        let (channel_id, room, told) = self.write(|state, _| {
            let (channel_id, room) = state.leave_call();
            // Taken back here, while there is still a session to say it with (a sign-out).
            (channel_id, room, state.w4_platform.voices.take_told())
        });
        log_leave(room.as_ref());
        // At once: a sign-out drops what the driver had still to do.
        self.hand_replay_rules();
        // The server is told while the engine leaves, not after: a rejoin of this channel started
        // meanwhile announces itself once it has connected, and this arriving behind that would
        // take it off the roster until its next heartbeat.
        let disconnect = async {
            if let Some(media) = &services.media {
                media.disconnect().await;
            }
        };
        let tell = async {
            match channel_id {
                Some(channel_id) => services
                    .backend
                    .voice_presence_controller_leave_presence(channel_id)
                    .await
                    .map(|_| ()),
                None => Ok(()),
            }
        };
        let take_back = async {
            if let Some(room) = told
                && let Err(error) = self.tell_replay_voices(&room, false).await
            {
                log::warn!("taking back the replay notice failed: {error}");
            }
        };
        let ((), told, ()) = tokio::join!(disconnect, tell, take_back);
        told.map_err(|error| self.backend_failed(error))
    }

    /// Another server's core is taking the engine (`servers::CallSlot`): leaves this core's call
    /// here and now, unless a join since `call` replaced it. Its server hears from the background,
    /// so one that can't be reached holds nobody up.
    pub(crate) fn leave_for_takeover(&self, call: u64) {
        let room = self.write(|state, _| {
            if state.call != call {
                return None;
            }
            state.voice.room.as_ref()?;
            let (channel_id, room) = state.leave_call();
            if let Some(channel_id) = channel_id {
                state.push_effect(Effect::LeavePresence(channel_id));
            }
            room
        });
        log_leave(room.as_ref());
    }

    /// The server a call of this app's is on, by name, when it isn't this core's: what the screen
    /// before joining and an incoming ring say. `None` once there is no such call.
    /// Muted and deafened as the person last chose them: not what deafening, push to talk or a
    /// moderator make of the microphone ([`Core::voice`]).
    pub fn own_mute(&self) -> (bool, bool) {
        self.read(|state| (state.voice.muted, state.voice.deafened))
    }

    pub fn set_call_elsewhere(&self, server: Option<String>) {
        self.write(|state, _| {
            if state.call_elsewhere == server {
                return;
            }
            state.call_elsewhere = server;
            state.view_changed(ViewKey::Voice);
            if state.w4.incoming.is_some() {
                state.view_changed(ViewKey::IncomingCall);
            }
        });
    }

    /// Refused while a moderator has me server-muted (W4): only they can lift it. Refused too while
    /// the room doesn't let me speak (a timeout, or no SPEAK): the engine ignores that unmute, so
    /// the mic would show open to no one.
    pub async fn set_muted(&self, muted: bool) -> Result<(), CoreError> {
        if !muted && self.read(|state| state.me_server_muted()) {
            return Err(CoreError::Failed {
                message: "A moderator muted you in this channel".into(),
            });
        }
        if !muted && self.read(|state| state.room_refuses_mic()) {
            return Err(CoreError::Failed {
                message: "You can't speak in this call".into(),
            });
        }
        let _order = self.mic_order();
        self.write(|state, _| {
            // My own toggle: its cue, as the web's `toggleOff`/`toggleOn`. Push to talk and a
            // moderator's mute don't come through here.
            if state.voice.muted != muted && !state.voice.deafened && in_call(state.voice.status) {
                state.push_event(CoreEvent::Sound {
                    cue: if muted {
                        SoundCue::MicMuted
                    } else {
                        SoundCue::MicUnmuted
                    },
                });
            }
            state.voice.muted = muted;
            state.w4_platform.join_room_muted &= muted;
            // Shown now, not when the engine's report comes back.
            if let Some(media) = &mut state.media {
                media.muted = muted || state.voice.deafened;
                // My unmute ends a mute the room had left on.
                media.server_muted &= muted;
            }
            state.view_changed(ViewKey::Voice);
        });
        log::debug!("voice mute muted={muted}");
        // An unmute waits for the join to take it to the new call (see `join_room`).
        if (muted || !self.read(State::joining_over_another_call))
            && let Some(media) = self.services().and_then(|services| services.media.as_ref())
        {
            media.set_muted(muted);
        }
        Ok(())
    }

    /// A person's own press on Mute or Unmute. As [`Core::set_muted`], and an unmute while
    /// deafened undeafens too: one that is refused changes nothing. A restore or the system's own
    /// mute state goes through `set_muted`, which never undeafens.
    pub async fn press_mute(&self, muted: bool) -> Result<(), CoreError> {
        let undeafen =
            !muted && self.read(|state| state.voice.deafened && in_call(state.voice.status));
        // Deafened, it has no cue of its own: the undeafen's is the one that plays.
        self.set_muted(muted).await?;
        if undeafen {
            self.set_deafened(false).await?;
        }
        Ok(())
    }

    /// Deafens or undeafens. Here and in the engine at once; the server hears from the one
    /// sender ([`Core::send_deafen`]), which retries, so this never fails for the request's sake.
    pub async fn set_deafened(&self, deafened: bool) -> Result<(), CoreError> {
        let order = self.mic_order();
        self.write(|state, _| {
            // Only undeafening, as the web: deafening is silent.
            if state.voice.deafened && !deafened && in_call(state.voice.status) {
                state.push_event(CoreEvent::Sound {
                    cue: SoundCue::Undeafened,
                });
            }
            state.voice.deafened = deafened;
            if let Some(media) = &mut state.media {
                media.deafened = deafened;
            }
            state.view_changed(ViewKey::Voice);
            if state.voice.room.is_some() {
                state.deafen_unsent = true;
                state.deafen_change += 1;
                state.push_effect(Effect::SendDeafen);
            }
        });
        log::debug!("voice deafen deafened={deafened}");
        if (deafened || !self.read(State::joining_over_another_call))
            && let Some(media) = self.services().and_then(|services| services.media.as_ref())
        {
            media.set_deafened(deafened);
        }
        drop(order);
        Ok(())
    }

    /// Tells the server whether I'm deafened: one request at a time, always the state as it is when
    /// the request is made, until the server has the latest or the call is over (which signing out
    /// ends too). A second sender finds one at work and leaves it to that one.
    pub(crate) async fn send_deafen(&self) {
        if self.write(|state, _| std::mem::replace(&mut state.deafen_sending, true)) {
            return;
        }
        let mut failures = 0;
        let mut last = None;
        while let Some(services) = self.services() {
            let next = self.write(|state, _| {
                let next = state
                    .voice
                    .room
                    .clone()
                    .map(|room| (room, state.voice.deafened, state.deafen_change));
                if next.is_none() {
                    state.deafen_sending = false;
                    state.deafen_unsent = false;
                }
                next
            });
            let Some((room, deafened, change)) = next else {
                return;
            };
            // Something new to send: its own count of attempts.
            if last != Some(change) {
                last = Some(change);
                failures = 0;
            }
            let body = wire::UpdateDeafenStateDto {
                is_deafened: deafened,
            };
            let sent = match &room {
                VoiceRoom::Channel { channel_id, .. } => services
                    .backend
                    .voice_presence_controller_update_deafen_state(channel_id.clone(), body)
                    .await
                    .map(|_| ()),
                VoiceRoom::Dm { dm_group_id } => services
                    .backend
                    .dm_voice_presence_controller_update_dm_deafen_state(dm_group_id.clone(), body)
                    .await
                    .map(|_| ()),
            };
            match sent {
                Ok(()) => {
                    let done = self.write(|state, _| {
                        let done = state.deafen_change == change;
                        if done {
                            state.deafen_sending = false;
                            state.deafen_unsent = false;
                        }
                        done
                    });
                    if done {
                        return;
                    }
                }
                Err(error) => {
                    log::warn!("telling the server about deafen failed: {error}");
                    let _ = self.backend_failed(error);
                    failures += 1;
                    if failures >= DEAFEN_ATTEMPTS {
                        // Given up, unless something new came while this one was out.
                        let given_up = self.write(|state, _| {
                            let same = state.deafen_change == change;
                            if same {
                                state.deafen_sending = false;
                            }
                            same
                        });
                        if given_up {
                            return;
                        }
                        continue;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(1 << (failures - 1))).await;
                }
            }
        }
        self.write(|state, _| state.deafen_sending = false);
    }

    /// Sends the camera, or stops it. Only during a call. `local.camera` shows `Starting` at once,
    /// then `On`, or `Failed` with why, which asking again retries.
    pub async fn set_camera(&self, on: bool) -> Result<(), CoreError> {
        let media = self
            .services()
            .and_then(|services| services.media.clone())
            .ok_or_else(|| unavailable("camera"))?;
        let ask = self.write(|state, _| {
            if !in_call(state.voice.status) {
                return None;
            }
            state.camera_ask += 1;
            // Only what is reported from here on is about this attempt.
            state.camera_new_failure = None;
            state.voice.local.camera = if on {
                LocalShare::Starting
            } else {
                LocalShare::Off
            };
            state.view_changed(ViewKey::Voice);
            Some((state.call, state.camera_ask))
        });
        let (call, ask) = ask.ok_or_else(|| unavailable("the camera outside a call"))?;
        log::debug!("voice camera on={on}");
        let result = media.set_camera(on).await;
        let mut stop = false;
        let answer = self.write(|state, _| {
            if state.call != call || !in_call(state.voice.status) {
                // It started for a call that's gone, and nothing shows it: it is stopped, unless
                // the call since has a camera of its own.
                stop = on && result.is_ok() && !wanted(&state.voice.local.camera);
                return Err(left_while_starting());
            }
            if state.camera_ask == ask {
                state.voice.local.camera = match (&result, on) {
                    // It can be lost between the engine starting it and the answer.
                    (Ok(()), true) => state.camera_new_failure.take().unwrap_or(LocalShare::On),
                    (Ok(()), false) => LocalShare::Off,
                    (Err(error), _) => failed(error),
                };
                state.view_changed(ViewKey::Voice);
                if result.is_ok() && (!on || state.voice.local.camera == LocalShare::On) {
                    state.push_event(CoreEvent::Sound {
                        cue: if on {
                            SoundCue::CameraOn
                        } else {
                            SoundCue::CameraOff
                        },
                    });
                }
            }
            result.clone()
        });
        if stop && let Err(error) = media.set_camera(false).await {
            log::warn!("stopping the camera of a call that ended failed: {error}");
        }
        answer
    }

    /// Starts sharing a screen or window, replacing any share. Only during a call. `local.screen`
    /// shows `Starting` while the picker is open, then `On`, or `Failed` with why (a cancelled
    /// picker included), which asking again retries. With `audio`, `local.screen_audio` says whether
    /// the system audio started too; the screen is shared either way.
    pub async fn start_screen_share(&self, request: ScreenShareRequest) -> Result<(), CoreError> {
        let media = self
            .services()
            .and_then(|services| services.media.clone())
            .ok_or_else(|| unavailable("screen share"))?;
        let audio = request.audio;
        let ask = self.write(|state, _| {
            if !in_call(state.voice.status) {
                return None;
            }
            state.screen_ask += 1;
            state.screen_new_failure = None;
            state.screen_audio_new_failure = None;
            state.voice.local.screen = LocalShare::Starting;
            state.voice.local.screen_codec = ShareVideoCodec::H264;
            state.voice.local.screen_vp8_reason = None;
            state.voice.local.screen_audio = if audio {
                LocalShare::Starting
            } else {
                LocalShare::Off
            };
            state.view_changed(ViewKey::Voice);
            Some((state.call, state.screen_ask))
        });
        let (call, ask) = ask.ok_or_else(|| unavailable("a screen share outside a call"))?;
        log::debug!("voice screen share start");
        let result = media.start_screen_share(request).await;
        let mut stop = false;
        let answer = self.write(|state, _| {
            if state.call != call || !in_call(state.voice.status) {
                // As the camera above.
                stop = result.is_ok() && !wanted(&state.voice.local.screen);
                return Err(left_while_starting());
            }
            if state.screen_ask == ask {
                // It can be lost between the engine starting it and the answer.
                let lost = state.screen_new_failure.take();
                let audio_lost = state.screen_audio_new_failure.take();
                let local = &mut state.voice.local;
                let cue = match &result {
                    Ok(_) if let Some(lost) = lost => {
                        local.screen = lost;
                        local.screen_codec = ShareVideoCodec::H264;
                        local.screen_vp8_reason = None;
                        local.screen_audio = LocalShare::Off;
                        vec![SoundCue::ScreenShareFailed]
                    }
                    Ok(started) => {
                        local.screen = LocalShare::On;
                        local.screen_codec = started.codec;
                        local.screen_vp8_reason = started.vp8_reason;
                        local.screen_audio = match &started.audio {
                            None => LocalShare::Off,
                            Some(Ok(())) => audio_lost.unwrap_or(LocalShare::On),
                            Some(Err(message)) => LocalShare::Failed {
                                message: message.clone(),
                            },
                        };
                        // Shared, but its audio didn't start: the web's error sound after it.
                        if matches!(local.screen_audio, LocalShare::Failed { .. }) {
                            vec![SoundCue::ScreenShareStarted, SoundCue::ScreenShareFailed]
                        } else {
                            vec![SoundCue::ScreenShareStarted]
                        }
                    }
                    // The user closed the picker: nothing was shared, nothing failed.
                    Err(CoreError::Cancelled { .. }) => {
                        local.screen = LocalShare::Off;
                        local.screen_codec = ShareVideoCodec::H264;
                        local.screen_vp8_reason = None;
                        local.screen_audio = LocalShare::Off;
                        Vec::new()
                    }
                    Err(error) => {
                        local.screen = failed(error);
                        local.screen_codec = ShareVideoCodec::H264;
                        local.screen_vp8_reason = None;
                        local.screen_audio = LocalShare::Off;
                        vec![SoundCue::ScreenShareFailed]
                    }
                };
                for cue in cue {
                    state.push_event(CoreEvent::Sound { cue });
                }
                state.view_changed(ViewKey::Voice);
            }
            result.clone().map(|_| ())
        });
        if stop {
            media.stop_screen_share().await;
        }
        answer
    }

    /// Stops the screen share and its audio. Does nothing when there's none.
    pub async fn stop_screen_share(&self) -> Result<(), CoreError> {
        log::debug!("voice screen share stop");
        self.write(|state, _| {
            state.screen_ask += 1;
            if state.voice.local.screen == LocalShare::On {
                state.push_event(CoreEvent::Sound {
                    cue: SoundCue::ScreenShareStopped,
                });
            }
            state.voice.local.screen = LocalShare::Off;
            state.voice.local.screen_codec = ShareVideoCodec::H264;
            state.voice.local.screen_vp8_reason = None;
            state.voice.local.screen_audio = LocalShare::Off;
            state.view_changed(ViewKey::Voice);
        });
        if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
            media.stop_screen_share().await;
        }
        Ok(())
    }

    /// Which video tiles are on screen. Goes straight to the media engine, which chooses layers.
    pub fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
            media.set_video_demands(demands);
        }
    }

    /// The streams the user watches. Goes straight to the media engine, which receives only those.
    pub fn set_watched_streams(&self, watched: Vec<WatchedStream>) {
        if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
            media.set_watched_streams(watched);
        }
    }

    /// Whether the call in progress ends when LiveKit closes its room (`RoomClosed`: it emptied).
    /// A DM's does: joining an empty DM room starts a new call, and the other person is rung again.
    /// A voice channel's is rejoined. For the engine to ask.
    pub fn room_close_ends_call(&self) -> bool {
        self.read(|state| matches!(state.voice.room, Some(VoiceRoom::Dm { .. })))
    }

    /// A new token for the call in progress, for the engine to rejoin with. The one it connected with
    /// may have expired by then.
    pub async fn voice_token(&self) -> Result<String, CoreError> {
        let services = self.services().ok_or_else(|| unavailable("voice"))?;
        let (me, room, call) =
            self.read(|state| (state.me.clone(), state.voice.room.clone(), state.call));
        let (Some(me), Some(room)) = (me, room) else {
            return Err(unavailable("a voice token outside a call"));
        };
        let plays = services
            .media
            .as_ref()
            .is_some_and(|media| media.plays_sound_events());
        let notice = self.read(|state| state.w4_platform.shows_replay_notice);
        let request = voice_token_request(&me, room.id(), plays, notice);
        let token = match room.clone() {
            VoiceRoom::Channel { .. } => {
                services
                    .backend
                    .livekit_controller_generate_token(request)
                    .await
            }
            VoiceRoom::Dm { .. } => {
                services
                    .backend
                    .livekit_controller_generate_dm_token(request)
                    .await
            }
        }
        .map_err(|error| {
            if token_refused_for_good(&error) {
                self.end_refused_call(&room, &error);
            }
            let failure = self.backend_failed(error);
            // Refused for good, or a 401 that ended the session: the call is gone, and
            // `Unavailable` stops the engine's rejoin before it connects again with the old token.
            if self.read(|state| state.voice.room.is_none()) {
                unavailable("voice: the server won't let this call back in")
            } else {
                failure
            }
        })?;
        // A server that changed under the call (upgraded or rolled back) is believed from here.
        let sounds = plays && token.sound_events == Some(true);
        self.write(|state, _| state.set_sound_events(call, sounds));
        Ok(token.token)
    }

    /// The server won't let this call back in: end it here, and stop the engine's rejoin, rather
    /// than leave it "Reconnecting" for minutes against a refusal that can't change.
    fn end_refused_call(&self, room: &VoiceRoom, error: &BackendError) {
        self.write(|state, _| {
            if state.voice.room.as_ref() != Some(room)
                || !matches!(
                    state.voice.status,
                    VoiceStatus::Connected | VoiceStatus::Reconnecting
                )
            {
                return;
            }
            let reason = if error.status == 404 {
                VoiceEndReason::ChannelNotFound
            } else {
                VoiceEndReason::AccessLost
            };
            state.voice_lost_because(Some(reason), Some(error.words().to_owned()));
            state.push_effect(Effect::EndCall(state.call));
        });
    }

    /// Keeps this client on the channel's roster. The server forgets it 90 s after the last one, so a
    /// host calls this about every 30 s, as the web's heartbeat does. Does nothing unless connected:
    /// a dead room must not keep claiming to be there. A failure is logged, for the next to retry, and
    /// a refresh after expiry re-registers, so nothing else is needed after a rejoin.
    pub async fn refresh_voice_presence(&self) {
        let room = self.read(|state| {
            state
                .voice
                .room
                .clone()
                .filter(|_| state.voice.status == VoiceStatus::Connected)
        });
        let (Some(room), Some(services)) = (room, self.services()) else {
            return;
        };
        let refreshed = match room {
            VoiceRoom::Channel { channel_id, .. } => services
                .backend
                .voice_presence_controller_refresh_presence(channel_id)
                .await
                .map(|_| ()),
            VoiceRoom::Dm { dm_group_id } => services
                .backend
                .dm_voice_presence_controller_refresh_dm_presence(dm_group_id)
                .await
                .map(|_| ()),
        };
        if let Err(error) = refreshed {
            log::warn!("refreshing voice presence failed: {error}");
        }
    }

    /// The media engine hands what it sees here, whenever it changes, with the number of the
    /// `connect` it belongs to. Not part of a UI's surface.
    ///
    /// A report carrying another call's number is ignored: it is from a call that's over. A
    /// `Disconnected` carrying this call's number ends it, whether or not core saw it connect: the
    /// engine's reports coalesce, so a call that connects and drops between two of them shows up as
    /// a `Disconnected` alone.
    pub fn ingest_media(&self, call: u64, media: VoiceView) {
        self.write(|state, _| {
            // Too late for a call that's over, or from some other call.
            if call != state.call
                || state.voice.status == VoiceStatus::Disconnected
                || state.media.as_ref() == Some(&media)
            {
                return;
            }
            match (media.status, state.voice.status) {
                // Still joining: `join_voice` finishes the job when `connect` returns.
                (VoiceStatus::Disconnected, VoiceStatus::Connecting) => {
                    state.call_ended_early = Some(media.error);
                    return;
                }
                (VoiceStatus::Disconnected, _) => {
                    state.voice_lost(media.error.clone());
                    return;
                }
                (
                    VoiceStatus::Connected | VoiceStatus::Reconnecting,
                    VoiceStatus::Connected | VoiceStatus::Reconnecting,
                ) => {
                    if let Some(room) = &state.voice.room {
                        match (state.voice.status, media.status) {
                            (VoiceStatus::Connected, VoiceStatus::Reconnecting) => log::warn!(
                                target: "voice",
                                "reconnecting target={} attempt={}",
                                room_kind(room),
                                media.reconnect_attempt.unwrap_or(1)
                            ),
                            (VoiceStatus::Reconnecting, VoiceStatus::Connected) => log::info!(
                                target: "voice",
                                "reconnected target={} attempts={}",
                                room_kind(room),
                                state.voice.reconnect_attempt.unwrap_or(0)
                            ),
                            _ => {}
                        }
                    }
                    let back = state.voice.status == VoiceStatus::Reconnecting
                        && media.status == VoiceStatus::Connected;
                    state.voice.status = media.status;
                    if back {
                        state.resend_deafen();
                    }
                }
                _ => {}
            }
            // A share the engine was sending and no longer is ended on its own: the shared window
            // closed, the system's "stop sharing". Only an `On` it reported counts, so a report from
            // before a start finished doesn't turn the start off.
            let before = state.media.as_ref().map(|media| media.local.clone());
            let mut stopped_on_its_own = false;
            // A camera or share the engine took away counts even if it never reported it on:
            // reports coalesce, and one can come before the start has answered.
            let camera_before = before.as_ref().map(|local| &local.camera);
            let screen_before = before.as_ref().map(|local| &local.screen);
            let local = &mut state.voice.local;
            let taken = |core: &LocalShare, before: Option<&LocalShare>, now: &LocalShare| {
                *core == LocalShare::On && newly_failed(before, now)
                    || before.is_some_and(|before| ended(core, before, now))
            };
            if taken(&local.camera, camera_before, &media.local.camera) {
                local.camera = media.local.camera.clone();
            }
            if taken(&local.screen, screen_before, &media.local.screen) {
                local.screen = media.local.screen.clone();
                local.screen_codec = ShareVideoCodec::H264;
                local.screen_vp8_reason = None;
                local.screen_audio = LocalShare::Off;
                // It ended on its own (the window closed, the system's "stop sharing").
                stopped_on_its_own = true;
            }
            // Its audio can fail after the start: the call refused it, or a rejoin's room did.
            let audio_before = before.as_ref().map(|local| &local.screen_audio);
            if local.screen == LocalShare::On
                && local.screen_audio == LocalShare::On
                && newly_failed(audio_before, &media.local.screen_audio)
            {
                local.screen_audio = media.local.screen_audio.clone();
            }
            keep_failure(
                &mut state.camera_new_failure,
                camera_before,
                &media.local.camera,
            );
            keep_failure(
                &mut state.screen_new_failure,
                screen_before,
                &media.local.screen,
            );
            keep_failure(
                &mut state.screen_audio_new_failure,
                audio_before,
                &media.local.screen_audio,
            );
            // The right to send it is back: that reason no longer holds.
            for (shown, may, why) in [
                (
                    &mut state.voice.local.camera,
                    media.local.may_camera,
                    CAMERA_NOT_ALLOWED,
                ),
                (
                    &mut state.voice.local.screen,
                    media.local.may_share,
                    SCREEN_NOT_ALLOWED,
                ),
            ] {
                if may && matches!(shown, LocalShare::Failed { message } if message == why) {
                    *shown = LocalShare::Off;
                }
            }
            if stopped_on_its_own {
                state.push_event(CoreEvent::Sound {
                    cue: SoundCue::ScreenShareStopped,
                });
            }
            // The engine's report of a share whose H.264 encoder failed: libwebrtc moved the
            // sender to the VP8 backup, without renegotiating. Core's copy of what the share sends
            // follows it; `w4_replay` turns it into the replay state the capture dialog shows.
            if media.local.screen == LocalShare::On
                && media.local.screen_vp8_reason == Some(ShareVp8Reason::EncoderFailed)
            {
                state.voice.local.screen_codec = ShareVideoCodec::Vp8;
                state.voice.local.screen_vp8_reason = Some(ShareVp8Reason::EncoderFailed);
            }
            let sound_before = state
                .media
                .as_ref()
                .and_then(|media| media.local.soundboard.clone());
            let sound_now = media.local.soundboard.clone();
            if let Some(ended) = sound_before
                .as_ref()
                .filter(|id| sound_now.as_ref() != Some(id))
            {
                state.sound_track_ended(ended);
            }
            state.media = Some(media);
            state.view_changed(ViewKey::Voice);
            // The soundboard's `playing` follows the engine's sound: tell its view.
            if sound_before != sound_now
                && let Some(VoiceRoom::Channel {
                    community_id: Some(community_id),
                    ..
                }) = state.voice.room.clone()
            {
                state.view_changed(ViewKey::Soundboard { community_id });
            }
        });
    }

    /// W4: a moderator's server mute of someone in the channel call I'm in, or lifting it. Lifting
    /// gives their mic back without turning it on. Refused by the server for someone I don't
    /// outrank, which a client can't tell beforehand (#663); its message is the error. The change
    /// shows when presence says so (`voiceChannelUserUpdated`).
    pub async fn server_mute(&self, identity: String, mute: bool) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("server mute"))?;
        let channel_id = self
            .read(|state| match &state.voice.room {
                Some(VoiceRoom::Channel { channel_id, .. }) => Some(channel_id.clone()),
                _ => None,
            })
            .ok_or_else(|| unavailable("server mute outside a channel call"))?;
        services
            .backend
            .livekit_controller_mute_participant(
                channel_id,
                wire::MuteParticipantDto {
                    mute,
                    participant_identity: identity,
                },
            )
            .await
            .map_err(|error| self.backend_refused(error))?;
        Ok(())
    }

    /// Removes someone from this channel call only (`remove-participant`, #724): they leave the
    /// room but stay a member, and may join again. The server checks the right (the one server
    /// mute needs, so `VoiceModerationCaps::can_server_mute` gates it) and the rank; a refusal it
    /// explains ("You can only remove someone you outrank") is `CoreError::Refused`. Only in a
    /// channel call.
    pub async fn remove_from_call(&self, identity: String) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("remove from call"))?;
        let channel_id = self
            .read(|state| match &state.voice.room {
                Some(VoiceRoom::Channel { channel_id, .. }) => Some(channel_id.clone()),
                _ => None,
            })
            .ok_or_else(|| unavailable("remove from call outside a channel call"))?;
        services
            .backend
            .livekit_controller_remove_participant(
                channel_id,
                wire::RemoveParticipantDto {
                    participant_identity: identity,
                },
            )
            .await
            .map_err(|error| self.backend_refused(error))?;
        Ok(())
    }

    /// W4: removes a member from the community (the voice menu's "Kick", after a confirm), which
    /// ends their call. `remove_from_call` takes them out of the call alone. `reason` is
    /// optional, as on the web.
    pub async fn kick_member(
        &self,
        community_id: String,
        user_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        let reason = reason
            .map(|reason| reason.trim().to_owned())
            .filter(|reason| !reason.is_empty());
        // W5: shown on the member's moderation menu (`AdminActionKind::Kick`), and the lists and
        // log read again after.
        let op = Core::target_op(&community_id, &user_id, crate::model::AdminActionKind::Kick);
        let refresh = vec![
            crate::cache::keys::scoped(crate::cache::keys::MEMBERS, &community_id),
            crate::cache::keys::scoped(super::moderation::keys::LOGS, &community_id),
            super::moderation::key2(super::moderation::keys::USER_ROLES, &community_id, &user_id),
            crate::cache::keys::op(super::community_admin::admin_keys::PRIVATE_MEMBERS),
        ];
        self.w5b_change(
            &[op],
            "kicking a member",
            Ok(()),
            async move |services| {
                services
                    .backend
                    .moderation_controller_kick_user(
                        community_id,
                        user_id,
                        wire::KickUserDto { reason },
                    )
                    .await
            },
            &refresh,
        )
        .await
        .map(|_| ())
    }

    /// W4: what I may do to others in this voice channel, from my roles for it (read when missing;
    /// `ViewKey::ChannelModeration` says when they're in). All false until then. An instance owner
    /// may do both.
    pub fn voice_moderation_caps(&self, channel_id: String) -> VoiceModerationCaps {
        self.write(|state, _| {
            if state.is_instance_owner() {
                return VoiceModerationCaps {
                    can_server_mute: true,
                    can_kick: true,
                };
            }
            let key = keys::scoped(keys::CHANNEL_ROLES, &channel_id);
            state.ensure_query(key.clone());
            let Some(roles) = state.cache.channel_roles(&key) else {
                return VoiceModerationCaps::default();
            };
            let has = |action: RbacAction| {
                roles
                    .roles
                    .iter()
                    .any(|role| role.actions.contains(&action))
            };
            VoiceModerationCaps {
                can_server_mute: has(RbacAction::MuteParticipant),
                can_kick: has(RbacAction::KickUser),
            }
        })
    }

    /// `canModerate` for one person in a voice channel, from its cached presence: for a menu on a
    /// room you aren't in. `None` while unknown, which counts as allowed.
    pub fn voice_can_moderate(&self, channel_id: String, user_id: String) -> Option<bool> {
        self.read(|state| {
            state
                .cache
                .voice_presence(&keys::scoped(keys::VOICE_PRESENCE, &channel_id))?
                .users
                .iter()
                .find(|user| user.id == user_id)?
                .can_moderate
        })
    }

    /// Reads a voice channel's presence again, keeping what's there meanwhile. A menu on someone
    /// in it asks, as the web's does: who joined since the last read has no `canModerate` yet.
    pub fn reread_voice_presence(&self, channel_id: String) {
        self.write(|state, _| {
            state.invalidate(&keys::scoped(keys::VOICE_PRESENCE, &channel_id));
        });
    }

    /// W4: how loud a participant plays here, 0 to 200 percent. Straight to the media engine,
    /// which remembers it.
    pub fn set_participant_volume(&self, identity: String, percent: u32) {
        let percent = percent.min(200);
        self.write(|state, _| {
            state.w4.volumes.insert(identity.clone(), percent);
            state.view_changed(ViewKey::Voice);
        });
        if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
            media.set_participant_volume(identity, percent);
        }
    }

    /// Whose mic this user turned off for themselves (volume 0), by identity (their user id).
    pub fn muted_for_you(&self) -> std::collections::HashSet<String> {
        self.read(|state| {
            state
                .w4
                .volumes
                .iter()
                .filter(|(_, percent)| **percent == 0)
                .map(|(identity, _)| identity.clone())
                .collect()
        })
    }

    /// W4: how loud the audio of a participant's screen share plays here, 0 to 200 percent, apart
    /// from their mic. Straight to the media engine, which remembers it too.
    pub fn set_screen_share_volume(&self, identity: String, percent: u32) {
        let percent = percent.min(200);
        self.write(|state, _| {
            state
                .w4
                .screen_share_volumes
                .insert(identity.clone(), percent);
            state.view_changed(ViewKey::Voice);
        });
        if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
            media.set_screen_share_volume(identity, percent);
        }
    }

    pub(crate) async fn leave_presence(&self, channel_id: String) {
        let Some(services) = self.services() else {
            return;
        };
        if let Err(error) = services
            .backend
            .voice_presence_controller_leave_presence(channel_id)
            .await
        {
            log::warn!("leaving voice presence failed: {error}");
        }
    }

    /// Who's in the room comes from voice presence, so a name and an avatar are there from the start.
    /// Who's speaking, tracks and quality come from the media engine. Either can say someone is muted
    /// or deafened: presence knows a server mute, the engine a muted track. Someone the engine sees
    /// before presence does is listed too.
    pub fn voice(&self) -> VoiceView {
        self.read(|state| {
            let mut voice = state.voice.clone();
            let Some(room) = &voice.room else {
                return voice;
            };
            let empty = Vec::new();
            let seen = state
                .media
                .as_ref()
                .map_or(&empty, |media| &media.participants);
            let mut participants: Vec<ParticipantView> = state
                .room_presence(room)
                .into_iter()
                .flatten()
                .map(|user| {
                    let media = seen.iter().find(|media| media.identity.as_str() == user.id);
                    ParticipantView {
                        identity: user.id.to_owned(),
                        user: UserView {
                            id: user.id.to_owned(),
                            username: user.username.to_owned(),
                            display_name: user.display_name.map(str::to_owned),
                            avatar_file_id: user.avatar_url.map(str::to_owned),
                        },
                        is_self: user.id == state.me_id(),
                        speaking: media.is_some_and(|media| media.speaking),
                        muted: user.is_server_muted || media.is_some_and(|media| media.muted),
                        deafened: user.is_deafened || media.is_some_and(|media| media.deafened),
                        camera: media.and_then(|media| media.camera.clone()),
                        screen_share: media.and_then(|media| media.screen_share.clone()),
                        screen_share_audio: media.is_some_and(|media| media.screen_share_audio),
                        quality: media.map(|media| media.quality).unwrap_or_default(),
                        server_muted: user.is_server_muted,
                        volume_percent: 100,
                        screen_share_volume_percent: 100,
                        can_moderate: user.can_moderate,
                        voice_in_replays: user.voice_in_replays,
                        replay_label: state.replay_label(&user),
                    }
                })
                .collect();
            let present: std::collections::HashSet<&str> = state
                .room_presence(room)
                .into_iter()
                .flatten()
                .map(|user| user.id)
                .collect();
            participants.extend(
                seen.iter()
                    .filter(|media| !present.contains(media.identity.as_str()))
                    .cloned(),
            );
            for participant in &mut participants {
                participant.volume_percent = state
                    .w4
                    .volumes
                    .get(&participant.identity)
                    .copied()
                    .unwrap_or(100);
                participant.screen_share_volume_percent = state
                    .w4
                    .screen_share_volumes
                    .get(&participant.identity)
                    .copied()
                    .unwrap_or(100);
            }
            voice.replay_notices = state.replay_notices(&participants);
            voice.participants = participants;
            // Read before the engine's report replaces `muted`, which is also true while push to
            // talk's key is up.
            // Before the engine's first report, "Join muted" is all there is to go on.
            voice.mic_off = state.voice.muted
                || (state
                    .media
                    .as_ref()
                    .map_or(state.w4_platform.join_room_muted, |media| {
                        media.server_muted
                    })
                    && !state.me_server_muted());
            voice.rights_known = state.rights_known();
            // Deafened shuts the mic, whatever the user's own mute says.
            voice.muted |= voice.deafened;
            if let Some(media) = &state.media {
                voice.muted = media.muted;
                voice.deafened = media.deafened;
                voice.reconnect_attempt = media.reconnect_attempt;
                voice.error = media.error.clone();
                voice.local.may_camera = media.local.may_camera;
                voice.local.may_share = media.local.may_share;
                voice.local.may_speak = media.local.may_speak;
                voice.local.screen_tracks = media.local.screen_tracks.clone();
                voice.local.soundboard = media.local.soundboard.clone();
            }
            voice.server_muted = state.me_server_muted();
            voice.sounds_playing = state.sounds_playing();
            voice
        })
    }
}

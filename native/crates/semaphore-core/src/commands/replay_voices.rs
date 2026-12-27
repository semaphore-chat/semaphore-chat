//! Voices in replays: who keeps them in a call, the notice for each, and the setting that keeps
//! this account's voice out. The server can't enforce any of it: these are our apps' rules.

use crate::backend::BackendError;
use crate::cache::{CacheValue, keys};
use crate::client::{Core, Effect, State};
use crate::commands::calls::{PresenceUser, PresenceUsers};
use crate::lifecycle::ConnectionState;
use crate::model::{
    LoadState, ParticipantView, ReplayNotice, ReplayVoiceRules, ReplayVoiceSetting, ViewKey,
    VoiceRoom, VoiceStatus,
};
use crate::platform::CoreError;
use crate::wording;
use semaphore_wire::types as wire;
use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::Notify;

/// The longest wait between two tries at telling the server.
const RETRY_CAP: Duration = Duration::from_secs(30);

/// Events that can mean the server no longer tells us about a room: its list is read again, and
/// the server's answer says.
const ACCESS_EVENTS: &[&str] = &[
    "aliasGroupDeleted",
    "aliasGroupMembersUpdated",
    "aliasGroupUpdated",
    "channelDeleted",
    "channelPermissionsUpdated",
    "communityDeleted",
    "dmGroupMemberLeft",
    "memberLeftCommunity",
    "privateChannelRemoved",
    "roleAssigned",
    "roleDeleted",
    "roleUnassigned",
    "roleUpdated",
    "userBanned",
    "userKicked",
];

/// Numbers calls and refusals. One count for every server's core: the engine they share tells
/// them apart by it.
fn next_number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// This app keeping voices, as core tracks it. Who may be recorded follows from it
/// ([`State::w4_replay_voices`]); everything unknown means nobody.
#[derive(Default)]
pub(crate) struct ReplayKeeping {
    /// The host records other people's voices (`Core::set_keeps_voices`).
    wanted: bool,
    /// The only room told of it (`Core::set_keeps_voices_of`); `None` for whichever call this is.
    of: Option<String>,
    /// The room whose server may have "recording" from us.
    told: Option<VoiceRoom>,
    /// The server took it for the call as it is now.
    confirmed: bool,
    /// My own presence showed it since it was confirmed.
    shown: bool,
    sending: bool,
    /// Raised whenever what was confirmed no longer counts, so an answer on its way doesn't.
    change: u64,
    /// The call was up and in sync, and then wasn't: its people are read again once it is.
    lost: bool,
    live: bool,
    /// The server has no way to be told, as of this `change`: not asked again until the next.
    unsupported: Option<u64>,
    /// The room `rules` is about: the call's, and after it the last one for as long as it can
    /// still be heard and voices are held.
    room: Option<VoiceRoom>,
    in_call: bool,
    /// Everyone from that room whose voice may be stored.
    recorded: BTreeSet<String>,
    /// Those of them on the last current list.
    present: BTreeSet<String>,
    /// Events may have been missed since the last current list.
    gapped: bool,
    rules: ReplayVoiceRules,
    /// `rules` as last passed on.
    handed: ReplayVoiceRules,
    /// Ends the sender's wait between tries.
    wake: Arc<Notify>,
}

impl ReplayKeeping {
    pub(crate) fn take_told(&mut self) -> Option<VoiceRoom> {
        self.told.take()
    }

    /// Nothing more is heard about the room, so a "no" can't be: everyone recorded there
    /// counts as refusing.
    fn stop_following(&mut self) {
        for id in std::mem::take(&mut self.recorded) {
            refuse(&mut self.rules, id);
        }
        self.present.clear();
        self.room = None;
    }

    fn changed(&mut self) {
        self.confirmed = false;
        self.shown = false;
        self.change += 1;
        self.wake.notify_one();
    }
}

/// `id` doesn't allow being recorded: what is stored of them goes.
fn refuse(rules: &mut ReplayVoiceRules, id: String) {
    rules.left_out.insert(id.clone());
    rules.refused.insert(id, next_number());
}

impl State {
    /// The sentence for someone in a call whose app keeps its voices; `None` for anyone else.
    pub(crate) fn replay_label(&self, user: &PresenceUser<'_>) -> Option<String> {
        user.records_voices
            .then(|| wording::replay_includes_voices(shown_name(user), user.id == self.me_id()))
    }

    /// Who keeps voices in this voice channel's room, for its lists.
    pub(crate) fn channel_replay_marks(&self, channel_id: &str) -> Vec<ReplayNotice> {
        self.cache
            .voice_presence(&keys::scoped(keys::VOICE_PRESENCE, channel_id))
            .into_iter()
            .flat_map(|presence| PresenceUsers::channel(&presence.users))
            .filter_map(|user| {
                Some(ReplayNotice {
                    text: self.replay_label(&user)?,
                    name: shown_name(&user).to_owned(),
                    user_id: user.id.to_owned(),
                })
            })
            .collect()
    }

    /// The call's notices to show: each other person keeping voices whose notice wasn't
    /// dismissed. Nobody is told about their own replay; their mark still says it.
    pub(crate) fn replay_notices(&self, participants: &[ParticipantView]) -> Vec<ReplayNotice> {
        if !matches!(
            self.voice.status,
            VoiceStatus::Connected | VoiceStatus::Reconnecting
        ) {
            return Vec::new();
        }
        let dismissed = &self.w4_platform.replay_dismissed;
        let room = self.voice.room.as_ref().map(VoiceRoom::id);
        participants
            .iter()
            .filter(|person| person.identity != self.me_id())
            .filter(|person| {
                room != Some(dismissed.0.as_str()) || !dismissed.1.contains(&person.identity)
            })
            .filter_map(|person| {
                Some(ReplayNotice {
                    user_id: person.identity.clone(),
                    name: person
                        .user
                        .display_name
                        .clone()
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| person.user.username.clone()),
                    text: person.replay_label.clone()?,
                })
            })
            .collect()
    }

    /// Forgets dismissals once the call is over: a dismissed notice stays closed for the whole
    /// call, whatever that person's mark does meanwhile.
    pub(crate) fn w4_replay_notices(&mut self) {
        let dismissed = &self.w4_platform.replay_dismissed.0;
        let same_call = self.voice.status != VoiceStatus::Disconnected
            && self
                .voice
                .room
                .as_ref()
                .is_some_and(|room| room.id() == dismissed);
        if !same_call {
            self.w4_platform.replay_dismissed = Default::default();
        }
    }

    /// The room to say "recording" in: none unless wanted, in a call, and in a call the voices
    /// are from.
    fn replay_voices_target(&self) -> Option<&VoiceRoom> {
        let in_call = matches!(
            self.voice.status,
            VoiceStatus::Connected | VoiceStatus::Reconnecting
        );
        self.voice
            .room
            .as_ref()
            .filter(|_| in_call && self.w4_platform.voices.wanted && self.me.is_some())
            .filter(|room| {
                let of = self.w4_platform.voices.of.as_deref();
                of.is_none_or(|of| of == room.id())
            })
    }

    /// The server has put this connection in its rooms, so it tells us what changes.
    fn replay_voices_heard(&self) -> bool {
        self.me.is_some() && self.rooms.is_some_and(|rooms| rooms.joined)
    }

    /// Connected to the call and to the server's events: only then is anything current.
    fn replay_voices_live(&self) -> bool {
        self.voice.status == VoiceStatus::Connected
            && self.connection == ConnectionState::Connected
            && self.replay_voices_heard()
    }

    /// A server event, by its name on the wire.
    pub(crate) fn replay_voices_event(&mut self, name: &str) {
        let keeping = &self.w4_platform.voices;
        if keeping.wanted
            && ACCESS_EVENTS.contains(&name)
            && let Some(room) = &keeping.room
        {
            let key = State::room_presence_key(room);
            self.invalidate(&key);
        }
    }

    /// What the server should hear next, if anything. A room it may still have us as recording in
    /// is taken back first.
    fn replay_voices_next(&self) -> Option<(VoiceRoom, bool)> {
        let keeping = &self.w4_platform.voices;
        let target = self.replay_voices_target();
        if let Some(told) = &keeping.told
            && target.map(VoiceRoom::id) != Some(told.id())
        {
            return Some((told.clone(), false));
        }
        let target = target.filter(|_| {
            !keeping.confirmed
                && keeping.unsupported != Some(keeping.change)
                && self.replay_voices_live()
        })?;
        Some((target.clone(), true))
    }

    /// Works out who may be recorded, after every change.
    pub(crate) fn w4_replay_voices(&mut self) {
        if self.me.is_none() {
            // No session to take anything back with: the server drops it as we leave the call.
            self.w4_platform.voices.told = None;
        }
        let call = self
            .voice
            .room
            .clone()
            .filter(|_| self.voice.status != VoiceStatus::Disconnected);
        let heard = self.replay_voices_heard();
        let live = call.is_some() && self.replay_voices_live();
        let target = self.replay_voices_target().is_some();
        let followed = self.follow_replay_room(call.as_ref(), heard);
        let keeping = &mut self.w4_platform.voices;
        if let Some(room) = &call {
            let other = keeping.room.as_ref().map(VoiceRoom::id) != Some(room.id());
            if other {
                // What the last room's people say no longer reaches its recording.
                keeping.stop_following();
                keeping.room = Some(room.clone());
                keeping.gapped = !heard;
                keeping.lost = false;
                keeping.live = false;
            }
            if other || !keeping.in_call {
                keeping.rules.call = next_number();
                keeping.rules.people.clear();
                keeping.rules.left_out.clear();
                keeping.changed();
            }
        }
        keeping.in_call = call.is_some();
        if keeping.live && !live {
            keeping.lost = call.is_some();
            keeping.changed();
        }
        let back = live && !keeping.live && keeping.lost;
        keeping.live = live;
        if !target && keeping.confirmed {
            keeping.changed();
        }
        if back {
            keeping.lost = false;
            keeping.changed();
        }
        // Events were missed while away, so the list is read again before anyone is recorded.
        if back && let Some(room) = &call {
            self.invalidate(&State::room_presence_key(room));
        }
        self.apply_replay_presence(call.or(followed), live);
        if !self.w4_platform.voices.sending && self.replay_voices_next().is_some() {
            self.w4_platform.voices.sending = true;
            self.push_effect(Effect::SendReplayVoices);
        }
    }

    /// The room of the call that ended, while voices are held and it can still be heard: a "no"
    /// from it still counts. Once it can't be, everyone recorded there counts as refusing.
    fn follow_replay_room(&mut self, call: Option<&VoiceRoom>, heard: bool) -> Option<VoiceRoom> {
        let signed_in = self.me.is_some();
        let keeping = &mut self.w4_platform.voices;
        if !heard {
            keeping.gapped = true;
        }
        if !keeping.wanted {
            keeping.recorded.clear();
            keeping.present.clear();
        }
        if !signed_in {
            keeping.stop_following();
        }
        if call.is_some() {
            return None;
        }
        let room = keeping.room.clone()?;
        let wanted = keeping.wanted && !keeping.gapped;
        let key = State::room_presence_key(&room);
        let readable = self.cache.get(&key).is_some()
            && !matches!(self.query_load_state(&key), LoadState::Failed { .. });
        if wanted && heard && readable {
            self.ensure_query(key);
            Some(room)
        } else {
            self.w4_platform.voices.stop_following();
            None
        }
    }

    /// Takes the room's list of people into the rules. A refusal counts however old the list
    /// is; a yes only from a current one, with the call up (`live`).
    fn apply_replay_presence(&mut self, room: Option<VoiceRoom>, live: bool) {
        let me = self.me_id().to_owned();
        let mut rules = self.w4_platform.voices.rules.clone();
        rules.accepted = false;
        let keeping = &self.w4_platform.voices;
        rules.unsupported = keeping.unsupported == Some(keeping.change);
        rules.people.clear();
        if let Some(room) = room {
            let key = State::room_presence_key(&room);
            let current = live && self.cache.get(&key).is_some_and(|entry| !entry.stale);
            let mut allowing = BTreeSet::new();
            let mut others = Vec::new();
            let mut my_mark = None;
            for user in self.room_presence(&room).into_iter().flatten() {
                if user.id == me {
                    my_mark = Some(user.records_voices);
                } else {
                    let name = shown_name(&user).to_owned();
                    others.push((user.id.to_owned(), name, user.voice_in_replays));
                }
            }
            let keeping = &mut self.w4_platform.voices;
            let mut listed = BTreeSet::new();
            for (id, name, allows) in others {
                listed.insert(id.clone());
                rules.names.insert(id.clone(), name);
                if !allows {
                    if !rules.left_out.contains(&id) {
                        refuse(&mut rules, id);
                    }
                } else if current {
                    rules.left_out.remove(&id);
                    allowing.insert(id);
                }
            }
            if current {
                if keeping.gapped {
                    // Who isn't listed any more may have said no while we couldn't hear it.
                    for id in keeping.present.difference(&listed) {
                        refuse(&mut rules, id.clone());
                    }
                    keeping.gapped = false;
                }
                keeping.present.retain(|id| listed.contains(id));
            }
            if current {
                if my_mark == Some(true) {
                    keeping.shown = true;
                } else if keeping.shown && my_mark == Some(false) {
                    // The server dropped it, so the call was no longer told: say it again.
                    keeping.changed();
                }
            } else if live && keeping.wanted {
                self.ensure_query(key);
            }
            rules.accepted =
                self.w4_platform.voices.confirmed && self.replay_voices_target().is_some();
            if rules.accepted && current {
                let keeping = &mut self.w4_platform.voices;
                keeping.present.extend(allowing.iter().cloned());
                keeping.recorded.extend(allowing.iter().cloned());
                rules.people = allowing;
            }
        }
        let keeping = &mut self.w4_platform.voices;
        keeping.rules = rules;
        if keeping.rules != keeping.handed {
            keeping.handed = keeping.rules.clone();
            self.push_effect(Effect::ReplayRules);
            self.view_changed(ViewKey::Voice);
        }
    }

    fn set_cached_keep_voice_out(&mut self, on: bool, now: u64) {
        let key = keys::op(keys::APPEARANCE);
        if let Some(mut cached) = self.cache.appearance(&key).cloned() {
            cached.keep_voice_out_of_replays = Some(on);
            self.note_direct_update(&key);
            self.cache.set(key, CacheValue::Appearance(cached), now);
        }
    }

    fn saved_keep_voice_out(&self) -> Option<bool> {
        self.cache
            .appearance(&keys::op(keys::APPEARANCE))
            .and_then(|dto| dto.keep_voice_out_of_replays)
    }
}

fn shown_name<'a>(user: &PresenceUser<'a>) -> &'a str {
    user.display_name
        .filter(|name| !name.is_empty())
        .unwrap_or(user.username)
}

impl Core {
    /// The host shows the replay notice, so token requests say so and this account's voice may
    /// be in others' replays. Call once, before the first join. Never call it from a host that
    /// doesn't show `VoiceView::replay_notices`.
    pub fn set_shows_replay_notice(&self, shows: bool) {
        self.write(|state, _| state.w4_platform.shows_replay_notice = shows);
    }

    /// Whether this app records other people's voices now. While it does, the server is told in
    /// the call it is in, again after every reconnect, and told otherwise when this turns off, the
    /// call ends or the server is left. [`Core::replay_voice_rules`] says who may be recorded. The
    /// user's own microphone needs none of this.
    ///
    /// Leave it on while voices are held, also after the share or the call ended (an open
    /// capture dialog): the call's room is then still followed for a "no", and once the server
    /// can't be heard about it, everyone recorded there counts as refusing.
    pub fn set_keeps_voices(&self, on: bool) {
        self.write(|state, _| {
            let keeping = &mut state.w4_platform.voices;
            if keeping.wanted != on {
                keeping.wanted = on;
                keeping.changed();
            }
        });
    }

    /// The voices kept are from this room's calls only, so no other call is told of them (the
    /// room is still followed for a "no" as [`Core::set_keeps_voices`] says). `None`, as at
    /// first: whichever call this app is in is told.
    pub fn set_keeps_voices_of(&self, room: Option<String>) {
        self.write(|state, _| {
            let keeping = &mut state.w4_platform.voices;
            if keeping.of != room {
                keeping.of = room;
                keeping.changed();
            }
        });
    }

    /// Who may be recorded now. The engine is handed the same at every change
    /// (`MediaEngine::set_replay_rules`); `ViewKey::Voice` says when to read again.
    pub fn replay_voice_rules(&self) -> ReplayVoiceRules {
        self.read(|state| state.w4_platform.voices.rules.clone())
    }

    pub(crate) fn hand_replay_rules(&self) {
        if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
            media.set_replay_rules(&self.replay_voice_rules());
        }
    }

    pub(crate) async fn tell_replay_voices(
        &self,
        room: &VoiceRoom,
        recording: bool,
    ) -> Result<(), BackendError> {
        let Some(services) = self.services() else {
            return Ok(());
        };
        let body = wire::UpdateReplayVoicesDto { recording };
        match room {
            VoiceRoom::Channel { channel_id, .. } => services
                .backend
                .voice_presence_controller_update_replay_voices(channel_id.clone(), body)
                .await
                .map(|_| ()),
            VoiceRoom::Dm { dm_group_id } => services
                .backend
                .dm_voice_presence_controller_update_dm_replay_voices(dm_group_id.clone(), body)
                .await
                .map(|_| ()),
        }
    }

    /// Tells the server, one request at a time and always as things are when it is made, until it
    /// has the latest. A refusal (409: it doesn't have us in the call yet) or a failure is tried
    /// again, less and less often.
    pub(crate) async fn send_replay_voices(&self) {
        let mut failures = 0u32;
        let mut last = None;
        loop {
            let next = self.write(|state, _| {
                let next = state.replay_voices_next();
                let keeping = &mut state.w4_platform.voices;
                match next {
                    Some((room, recording)) => {
                        if recording {
                            keeping.told = Some(room.clone());
                        }
                        Some((room, recording, keeping.change, keeping.wake.clone()))
                    }
                    None => {
                        keeping.sending = false;
                        None
                    }
                }
            });
            let Some((room, recording, change, wake)) = next else {
                return;
            };
            if last != Some(change) {
                last = Some(change);
                failures = 0;
            }
            let sent = self.tell_replay_voices(&room, recording).await;
            // Gone with the call or its channel: there is nothing to take back from.
            let gone =
                !recording && matches!(&sent, Err(error) if matches!(error.status, 403 | 404));
            // A server without this answers so every time.
            let unsupported = recording && matches!(&sent, Err(error) if error.status == 404);
            self.write(|state, _| {
                let same_room = state.replay_voices_target().map(VoiceRoom::id) == Some(room.id());
                let keeping = &mut state.w4_platform.voices;
                if unsupported {
                    keeping.unsupported = Some(change);
                    keeping.told = None;
                } else if recording {
                    // It may have been saved whatever the answer said, also if the call has
                    // ended meanwhile: it stays to be taken back.
                    keeping.told = Some(room.clone());
                    if sent.is_ok() && keeping.change == change && same_room {
                        keeping.confirmed = true;
                    }
                } else if (sent.is_ok() || gone)
                    && keeping.told.as_ref().map(VoiceRoom::id) == Some(room.id())
                {
                    keeping.told = None;
                }
            });
            if let Err(error) = sent
                && !gone
            {
                log::warn!("telling the server about voices in replays failed: {error}");
                let _ = self.backend_failed(error);
                if unsupported {
                    continue;
                }
                failures = failures.saturating_add(1);
                let wait = Duration::from_secs(1 << (failures - 1).min(5)).min(RETRY_CAP);
                let sleep = tokio::time::sleep(wait);
                tokio::pin!(sleep);
                // Cut short when there is something new to say. A wake left over from a change
                // already in hand is not.
                loop {
                    tokio::select! {
                        () = &mut sleep => break,
                        () = wake.notified() => {
                            if self.read(|state| state.w4_platform.voices.change != change) {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Closes these people's notices for this call (the ones on screen, so nobody is dismissed
    /// unseen). `ViewKey::Voice` says when to read again.
    pub fn dismiss_replay_notices(&self, user_ids: Vec<String>) {
        self.write(|state, _| {
            let Some(room) = state.voice.room.as_ref().map(|room| room.id().to_owned()) else {
                return;
            };
            let dismissed = &mut state.w4_platform.replay_dismissed;
            if dismissed.0 != room {
                *dismissed = (room, Default::default());
            }
            dismissed.1.extend(user_ids);
            state.view_changed(ViewKey::Voice);
        });
    }

    /// The "Keep my voice out of replays" switch. It shares the appearance settings' query:
    /// `ViewKey::Appearance` says when to read again.
    pub fn replay_voice_setting(&self) -> ReplayVoiceSetting {
        self.write(|state, _| {
            let key = keys::op(keys::APPEARANCE);
            state.ensure_query(key.clone());
            let load = state.appearance_load_state();
            let saved = state.saved_keep_voice_out();
            // A failed re-read keeps what was read before.
            let available = saved.is_some();
            let failed = state.w3.voice_out_failed;
            let problem = if load == LoadState::Ready && saved.is_none() {
                Some(wording::KEEP_VOICE_OUT_UNAVAILABLE)
            } else if failed.is_some_and(|wanted| saved != Some(wanted)) {
                Some(wording::KEEP_VOICE_OUT_NOT_SAVED)
            } else {
                None
            };
            ReplayVoiceSetting {
                state: load,
                available,
                on: state.w3.voice_out_wanted.or(saved).unwrap_or(false),
                saving: state.w3.voice_out_wanted.is_some(),
                label: wording::KEEP_VOICE_OUT.to_owned(),
                note: wording::KEEP_VOICE_OUT_NOTE.to_owned(),
                problem: problem.map(str::to_owned),
            }
        })
    }

    /// Reads the setting again: it may have been changed somewhere else. For a host opening the
    /// page that shows the switch.
    pub fn refresh_replay_voice_setting(&self) {
        self.write(|state, _| {
            let key = keys::op(keys::APPEARANCE);
            if state.cache.get(&key).is_some() {
                state.invalidate(&key);
            } else {
                state.failed_queries.remove(&key);
                state.ensure_query(key);
            }
        });
    }

    /// Saves the switch. One request goes at a time and the last choice wins: a call made while
    /// one is on its way returns at once. The choice is taken as this is called, not when the
    /// future first runs, so saves go in the order of the presses whatever runs the futures.
    /// Saved only once the server says so; an unclear answer is read back before anything is
    /// said, and `problem` says it wasn't saved while the switch shows something else.
    pub fn set_keep_voice_out_of_replays(
        &self,
        on: bool,
    ) -> impl Future<Output = Result<(), CoreError>> + Send + use<> {
        let chosen = self.choose_keep_voice_out(on);
        let core = self.clone();
        async move {
            match chosen? {
                Some(epoch) => core.send_keep_voice_out(on, epoch).await,
                None => Ok(()),
            }
        }
    }

    /// Takes the choice. `Some` when this call is the one to send it, with its session.
    fn choose_keep_voice_out(&self, on: bool) -> Result<Option<u64>, CoreError> {
        let (_, epoch) = self.begin("appearance settings")?;
        let sending = self.write(|state, _| {
            state.saved_keep_voice_out()?;
            let sending = state.w3.voice_out_wanted.replace(on).is_some();
            state.w3.voice_out_failed = None;
            state.view_changed(ViewKey::Appearance);
            Some(sending)
        });
        match sending {
            None => Err(CoreError::Failed {
                message: wording::KEEP_VOICE_OUT_UNAVAILABLE.to_owned(),
            }),
            Some(true) => Ok(None),
            Some(false) => Ok(Some(epoch)),
        }
    }

    async fn send_keep_voice_out(&self, on: bool, epoch: u64) -> Result<(), CoreError> {
        let (services, _) = self.begin("appearance settings")?;
        self.same_session(epoch)?;
        let mut send = on;
        loop {
            let result = services
                .backend
                .appearance_settings_controller_update_settings(wire::UpdateAppearanceSettingsDto {
                    keep_voice_out_of_replays: Some(send),
                    ..Default::default()
                })
                .await
                .map_err(|error| self.backend_failed(error));
            let confirmed = result
                .as_ref()
                .is_ok_and(|dto| dto.keep_voice_out_of_replays == Some(send));
            // The server may have saved it all the same: ask before saying anything.
            let read_back = if confirmed {
                None
            } else {
                self.same_session(epoch)?;
                services
                    .backend
                    .appearance_settings_controller_get_settings()
                    .await
                    .map_err(|error| self.backend_failed(error))
                    .ok()
            };
            let read_value = read_back.and_then(|dto| dto.keep_voice_out_of_replays);
            let saved = confirmed || read_value == Some(send);
            let next = self.write(|state, now| {
                if state.session_epoch != epoch {
                    return None;
                }
                state.view_changed(ViewKey::Appearance);
                if let Some(value) = if confirmed { Some(send) } else { read_value } {
                    state.set_cached_keep_voice_out(value, now);
                    state.w3.voice_out_saved_change = state.next_change();
                }
                let wanted = state.w3.voice_out_wanted?;
                if wanted != send {
                    return Some(wanted);
                }
                state.w3.voice_out_wanted = None;
                if !saved {
                    state.w3.voice_out_failed = Some(send);
                    if read_value.is_none() {
                        state.invalidate(&keys::op(keys::APPEARANCE));
                    }
                }
                None
            });
            self.same_session(epoch)?;
            match next {
                Some(wanted) => send = wanted,
                None if saved => return Ok(()),
                None => {
                    result?;
                    return Err(CoreError::Failed {
                        message: wording::KEEP_VOICE_OUT_NOT_SAVED.to_owned(),
                    });
                }
            }
        }
    }
}

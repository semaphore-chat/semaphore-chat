//! The one media engine, shared by every server's core (#1575).
//!
//! Each core gets a [`CallHandle`], which is a [`MediaEngine`] to it. One handle holds the slot: the
//! one the engine was last connected for. Taking it from another core leaves that core's call, at
//! once and on this device; its server hears of it in the background, so one that can't be reached
//! holds nobody up. A core whose token is refused never connects, so the call it would have replaced
//! goes on.
//!
//! - **The last join pressed wins.** Every press takes a ticket ([`MediaEngine::joining`]). Only the
//!   newest may `connect`; an older one's core is left instead. Takeovers run one at a time, up to
//!   the engine hearing its `connect`.
//! - **Orders** reach the engine from the holder, and from any handle while nobody holds it. Another
//!   handle's are kept: what its next call starts with, and its per-person volumes, which are applied
//!   in place of the previous holder's when it takes over. A holder closed during its call is muted,
//!   and the others' orders stay held until one of them connects.
//! - **Call numbers** are the slot's own, since every core counts from its own start, and rise with
//!   each `connect`. The host hands the engine's reports to [`CallSlot::ingest_media`] and takes
//!   rejoin tokens from [`CallSlot::voice_token`]: each names its call, and only the holder's is
//!   answered.
//!
//! A handle holds no strong reference to its core, so the slot keeps no core alive.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;

use crate::Core;
use crate::client::WeakCore;
use crate::model::{
    MediaDiagnostics, ReplayVoiceRules, ScreenShareRequest, VideoDemand, VoiceView, WatchedStream,
};
use crate::platform::{CoreError, MediaEngine, MicStart, ScreenShareStarted};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What one handle has asked for, and whose it is.
#[derive(Clone, Default)]
struct Member {
    core: Option<WeakCore>,
    /// The ticket of its latest press, and the core's number for that join.
    ticket: u64,
    joining: u64,
    /// The core's number for its latest call, and the slot's.
    number: Option<(u64, u64)>,
    /// What that call starts with, and whether the engine has heard it.
    start: Option<MicStart>,
    start_sent: bool,
    /// It disconnected since its latest `start_with`.
    left: bool,
    /// The engine was connected for it, and it hasn't disconnected.
    on: bool,
    /// It has asked for the camera or a screen share in this call, and not stopped it.
    camera: bool,
    screen: bool,
    volumes: HashMap<String, u32>,
    screen_volumes: HashMap<String, u32>,
    board_muted: HashMap<String, bool>,
    board_volume: Option<u32>,
    demands: Option<Vec<VideoDemand>>,
    watched: Option<Vec<WatchedStream>>,
}

#[derive(Default)]
struct State {
    members: HashMap<u64, Member>,
    holder: Option<u64>,
    last_member: u64,
    last_call: u64,
    /// The newest ticket.
    press: u64,
    /// What a handle that left the slot still writes to: nobody reads it.
    gone: Member,
}

impl State {
    fn member(&mut self, id: u64) -> &mut Member {
        self.members.get_mut(&id).unwrap_or(&mut self.gone)
    }

    /// Whether `id`'s orders go to the engine now.
    fn live(&self, id: u64) -> bool {
        self.members.contains_key(&id) && self.holder.is_none_or(|holder| holder == id)
    }

    /// The slot's number for `id`'s call `call`: a new one once another has been handed out, so the
    /// engine's connects are numbered in order.
    fn number(&mut self, id: u64, call: u64) -> u64 {
        let last = self.last_call;
        if let Some((known, number)) = self.member(id).number
            && known == call
            && number == last
        {
            return number;
        }
        self.last_call += 1;
        let number = self.last_call;
        self.member(id).number = Some((call, number));
        number
    }

    fn holding(&self) -> Option<&Member> {
        self.members.get(&self.holder?)
    }
}

/// The app's one call: see the module.
pub struct CallSlot {
    engine: Arc<dyn MediaEngine>,
    /// One takeover at a time, from the change of holder until the engine has been asked to connect:
    /// it hears the connects in the order the holders changed. Taken before `order`.
    turn: Mutex<()>,
    /// Held from deciding what the engine hears until it has heard it, so a press and a change of
    /// holder can't cross. Never held across a wait, a report or a call into a core.
    order: Mutex<()>,
    state: Mutex<State>,
}

impl CallSlot {
    pub fn new(engine: Arc<dyn MediaEngine>) -> Arc<Self> {
        Arc::new(Self {
            engine,
            turn: Mutex::default(),
            order: Mutex::default(),
            state: Mutex::default(),
        })
    }

    /// A new core's engine. Give it to the core as its media, then [`CallHandle::attach`] the core.
    pub fn handle(self: &Arc<Self>) -> Arc<CallHandle> {
        let mut state = lock(&self.state);
        state.last_member += 1;
        let id = state.last_member;
        state.members.insert(id, Member::default());
        Arc::new(CallHandle {
            slot: self.clone(),
            id,
        })
    }

    /// The core that has the slot, if it is still there.
    fn holder(&self) -> Option<Core> {
        let weak = lock(&self.state).holding()?.core.clone()?;
        weak.upgrade()
    }

    /// The core that has the slot, with its number for the call, if the call the slot numbered
    /// `call` is the holder's.
    fn holder_of(&self, call: u64) -> Option<(Core, u64)> {
        let (weak, core_call) = {
            let state = lock(&self.state);
            let member = state.holding()?;
            let (core_call, number) = member.number?;
            (number == call).then_some(())?;
            (member.core.clone()?, core_call)
        };
        Some((weak.upgrade()?, core_call))
    }

    /// The handle ([`CallHandle::id`]) with the slot, if the call the slot numbered `call` is its
    /// latest: for a host that keeps something of its own per handle.
    pub fn member_of(&self, call: u64) -> Option<u64> {
        let state = lock(&self.state);
        let id = state.holder?;
        let (_, number) = state.members.get(&id)?.number?;
        (number == call).then_some(id)
    }

    /// The engine's report of the call it numbered `call`, for the core that has the slot. One from
    /// an earlier call, its own or another core's, is dropped.
    pub fn ingest_media(&self, call: u64, media: VoiceView) {
        if let Some((core, core_call)) = self.holder_of(call) {
            core.ingest_media(core_call, media);
        }
    }

    /// The core whose call the slot numbered `call`, if it has the slot.
    pub fn core_of(&self, call: u64) -> Option<Core> {
        self.holder_of(call).map(|(core, _)| core)
    }

    /// A new token for the call numbered `call`, for the engine to rejoin with
    /// ([`Core::voice_token`]). Unavailable unless that call is the holder's.
    pub async fn voice_token(&self, call: u64) -> Result<String, CoreError> {
        let core = self.core_of(call).ok_or_else(|| CoreError::Unavailable {
            what: "a voice token outside a call".into(),
        })?;
        core.voice_token().await
    }

    /// [`Core::room_close_ends_call`] of the call numbered `call`, if it is the holder's.
    pub fn room_close_ends_call(&self, call: u64) -> bool {
        self.core_of(call)
            .is_some_and(|core| core.room_close_ends_call())
    }

    /// [`Core::refresh_voice_presence`] for the holder's call.
    pub async fn refresh_voice_presence(&self) {
        if let Some(core) = self.holder() {
            core.refresh_voice_presence().await;
        }
    }

    /// Makes `id` the holder and tells the engine what its call `call` starts with: the number to
    /// connect with, or `None` if a newer press has the slot.
    fn take(&self, id: u64, call: u64) -> Option<u64> {
        let _order = lock(&self.order);
        let (number, start, replaces) = {
            let mut state = lock(&self.state);
            if !state.members.contains_key(&id) {
                return None;
            }
            let ticket = state.member(id).ticket;
            if state.holder != Some(id) && state.holding().is_some_and(|held| held.ticket > ticket)
            {
                return None;
            }
            let previous = state.holder.replace(id).filter(|previous| *previous != id);
            let number = state.number(id, call);
            let several = state.members.len() > 1;
            let member = state.member(id);
            (member.on, member.camera, member.screen) = (true, false, false);
            let sent = member.start_sent;
            // With other handles, one may have sent its own since.
            let start = member.start.take().filter(|_| several || !sent);
            (number, start, several || previous.is_some())
        };
        if replaces {
            self.apply(id);
        }
        if let Some(start) = start {
            self.engine.start_with(number, start);
        }
        Some(number)
    }

    /// Puts `id`'s volumes and tiles in the engine, in place of the other handles'.
    fn apply(&self, id: u64) {
        let (mine, others) = {
            let mut state = lock(&self.state);
            let mine = state.member(id).clone();
            let mut others = Member::default();
            for (_, member) in state.members.iter().filter(|(other, _)| **other != id) {
                others.volumes.extend(member.volumes.clone());
                others.screen_volumes.extend(member.screen_volumes.clone());
                others.board_muted.extend(member.board_muted.clone());
                others.demands = others.demands.or_else(|| member.demands.clone());
                others.watched = others.watched.or_else(|| member.watched.clone());
            }
            (mine, others)
        };
        let engine = &self.engine;
        let cleared = |set: &HashMap<String, u32>, mine: &HashMap<String, u32>| {
            set.keys()
                .filter(|identity| !mine.contains_key(*identity))
                .cloned()
                .collect::<HashSet<_>>()
        };
        for identity in cleared(&others.volumes, &mine.volumes) {
            engine.set_participant_volume(identity, 100);
        }
        for identity in cleared(&others.screen_volumes, &mine.screen_volumes) {
            engine.set_screen_share_volume(identity, 100);
        }
        for identity in others.board_muted.into_keys() {
            if !mine.board_muted.contains_key(&identity) {
                engine.set_soundboard_muted(identity, false);
            }
        }
        for (identity, percent) in mine.volumes {
            engine.set_participant_volume(identity, percent);
        }
        for (identity, percent) in mine.screen_volumes {
            engine.set_screen_share_volume(identity, percent);
        }
        for (identity, muted) in mine.board_muted {
            engine.set_soundboard_muted(identity, muted);
        }
        if let Some(percent) = mine.board_volume {
            engine.set_soundboard_volume(percent);
        }
        if mine.demands.is_some() || others.demands.is_some() {
            engine.set_video_demands(mine.demands.unwrap_or_default());
        }
        if mine.watched.is_some() || others.watched.is_some() {
            engine.set_watched_streams(mine.watched.unwrap_or_default());
        }
    }
}

/// One core's view of the engine.
pub struct CallHandle {
    slot: Arc<CallSlot>,
    id: u64,
}

impl CallHandle {
    /// The core this handle is the engine of: reports and token requests go to it while it has the
    /// slot.
    pub fn attach(&self, core: &Core) {
        lock(&self.slot.state).member(self.id).core = Some(core.downgrade());
    }

    /// This handle's number in its slot.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The core is going: a call it holds is left, once the engine has heard it, and the handle is
    /// out of the slot. Another holder's call is not touched.
    pub async fn close(&self) {
        let holds = {
            let state = lock(&self.slot.state);
            state.holder == Some(self.id) && state.members.get(&self.id).is_some_and(|m| m.on)
        };
        if holds {
            self.disconnect().await;
        }
        self.retire();
    }

    /// Takes the handle out of the slot without waiting for the engine, as dropping it does; what
    /// it asks for afterwards goes nowhere. For a [`CallHandle::close`] given up on.
    pub fn retire(&self) {
        let _order = lock(&self.slot.order);
        let (gone, live, held, others) = {
            let mut state = lock(&self.slot.state);
            let live = state.live(self.id);
            let Some(gone) = state.members.remove(&self.id) else {
                return;
            };
            let held = state.holder == Some(self.id);
            // Closed during its call, it stays the holder: nobody else's orders are heard until
            // one of them connects.
            if held && !gone.on {
                state.holder = None;
            }
            (gone, live, held, !state.members.is_empty())
        };
        let engine = &self.slot.engine;
        if held && gone.on {
            engine.set_muted(true);
        }
        // Its volumes must not stay on ids another server may use too. Another holder's are its own.
        if !live || !others {
            return;
        }
        for identity in gone.volumes.into_keys() {
            engine.set_participant_volume(identity, 100);
        }
        for identity in gone.screen_volumes.into_keys() {
            engine.set_screen_share_volume(identity, 100);
        }
        for identity in gone.board_muted.into_keys() {
            engine.set_soundboard_muted(identity, false);
        }
    }

    /// A newer press replaced this handle's join `call`: its core is left, and so is the call the
    /// engine still has for it.
    async fn refuse(&self, call: u64) -> CoreError {
        let core = lock(&self.slot.state)
            .members
            .get(&self.id)
            .and_then(|member| member.core.clone());
        if let Some(core) = core.and_then(|core| core.upgrade()) {
            core.leave_for_takeover(call);
        }
        if lock(&self.slot.state).holder == Some(self.id) {
            self.disconnect().await;
        }
        CoreError::Failed {
            message: "the call was left while joining".into(),
        }
    }

    /// Records an order, and passes it on if this handle's orders are heard now.
    fn order(&self, record: impl FnOnce(&mut Member), send: impl FnOnce(&dyn MediaEngine)) {
        let _order = lock(&self.slot.order);
        let live = {
            let mut state = lock(&self.slot.state);
            record(state.member(self.id));
            state.live(self.id)
        };
        if live {
            send(self.slot.engine.as_ref());
        }
    }

    fn live(&self) -> bool {
        lock(&self.slot.state).live(self.id)
    }

    /// Records what this handle asks of the call, if its orders are heard now.
    fn ask(&self, record: impl FnOnce(&mut Member)) -> Result<(), CoreError> {
        let mut state = lock(&self.slot.state);
        if !state.live(self.id) {
            return Err(Self::elsewhere());
        }
        record(state.member(self.id));
        Ok(())
    }

    fn holder_has(&self, what: impl FnOnce(&Member) -> bool) -> bool {
        lock(&self.slot.state).holding().is_some_and(what)
    }

    fn elsewhere() -> CoreError {
        CoreError::Unavailable {
            what: "voice: the call is on another server".into(),
        }
    }
}

impl Drop for CallHandle {
    fn drop(&mut self) {
        self.retire();
    }
}

#[async_trait]
impl MediaEngine for CallHandle {
    fn joining(&self, call: u64) {
        let mut state = lock(&self.slot.state);
        state.press += 1;
        let ticket = state.press;
        let member = state.member(self.id);
        (member.ticket, member.joining) = (ticket, call);
    }

    async fn connect(&self, url: String, token: String, call: u64) -> Result<(), CoreError> {
        let slot = &self.slot;
        let others = {
            let mut state = lock(&slot.state);
            let elsewhere = state.holder.is_some_and(|holder| holder != self.id);
            let press = state.press;
            let member = state.member(self.id);
            if member.ticket < press || (member.left && elsewhere) {
                None
            } else {
                let others = state.members.iter().filter(|(id, _)| **id != self.id);
                Some(
                    others
                        .filter_map(|(_, member)| Some((member.core.clone()?, member.joining)))
                        .collect::<Vec<_>>(),
                )
            }
        };
        let Some(others) = others else {
            return Err(self.refuse(call).await);
        };
        // With no lock held: it calls back into the slot.
        for (core, joining) in others {
            if let Some(core) = core.upgrade() {
                core.leave_for_takeover(joining);
            }
        }
        let asked = {
            let _turn = lock(&slot.turn);
            slot.take(self.id, call).map(|number| {
                let mut connecting = slot.engine.connect(url, token, number);
                // The engine counts the connect from its first poll.
                let first = connecting
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop()));
                (connecting, first)
            })
        };
        match asked {
            None => Err(self.refuse(call).await),
            Some((_, Poll::Ready(result))) => result,
            Some((connecting, Poll::Pending)) => connecting.await,
        }
    }

    async fn disconnect(&self) {
        let live = {
            let mut state = lock(&self.slot.state);
            let member = state.member(self.id);
            (member.left, member.on) = (true, false);
            (member.camera, member.screen) = (false, false);
            state.live(self.id)
        };
        if live {
            self.slot.engine.disconnect().await;
        }
    }

    fn set_muted(&self, muted: bool) {
        self.order(
            |member| {
                if let Some(start) = &mut member.start {
                    start.muted = muted;
                    start.room_muted &= muted;
                }
            },
            |engine| engine.set_muted(muted),
        );
    }

    fn set_replay_rules(&self, rules: &ReplayVoiceRules) {
        // Only the core whose call the engine is in may say who is recorded. Another's "no"
        // still deletes: it may be of a recording a dialog holds.
        let _order = lock(&self.slot.order);
        if self.live() {
            self.slot.engine.set_replay_rules(rules);
        } else {
            self.slot.engine.delete_replay_voices(rules);
        }
    }

    fn set_deafened(&self, deafened: bool) {
        self.order(
            |member| {
                if let Some(start) = &mut member.start {
                    start.deafened = deafened;
                }
            },
            |engine| engine.set_deafened(deafened),
        );
    }

    fn set_room_muted(&self) {
        self.order(
            |member| {
                if let Some(start) = &mut member.start {
                    start.room_muted = true;
                }
            },
            |engine| engine.set_room_muted(),
        );
    }

    fn start_with(&self, call: u64, start: MicStart) {
        let _order = lock(&self.slot.order);
        let number = {
            let mut state = lock(&self.slot.state);
            let live = state.live(self.id);
            let member = state.member(self.id);
            (member.start, member.start_sent, member.left) = (Some(start), live, false);
            live.then(|| state.number(self.id, call))
        };
        if let Some(number) = number {
            self.slot.engine.start_with(number, start);
        }
    }

    fn set_channel_bitrate(&self, kbps: Option<u32>) {
        self.order(
            |member| {
                if let Some(start) = member.start.as_mut() {
                    start.channel_kbps = kbps;
                }
            },
            |engine| engine.set_channel_bitrate(kbps),
        );
    }

    fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        self.order(
            |member| member.demands = Some(demands.clone()),
            |engine| engine.set_video_demands(demands.clone()),
        );
    }

    fn set_watched_streams(&self, watched: Vec<WatchedStream>) {
        self.order(
            |member| member.watched = Some(watched.clone()),
            |engine| engine.set_watched_streams(watched.clone()),
        );
    }

    fn connectivity_changed(&self, available: bool) {
        // Every core of an app hears the same network: the engine hears it once.
        self.order(|_| {}, |engine| engine.connectivity_changed(available));
    }

    async fn set_camera(&self, on: bool) -> Result<(), CoreError> {
        self.ask(|member| member.camera = on)?;
        let result = self.slot.engine.set_camera(on).await;
        if !on || result.is_err() || self.live() {
            return result;
        }
        // It started after another handle took the slot.
        if !self.holder_has(|member| member.camera)
            && let Err(error) = self.slot.engine.set_camera(false).await
        {
            log::warn!("stopping the camera of a call that ended failed: {error}");
        }
        Err(Self::elsewhere())
    }

    async fn start_screen_share(
        &self,
        request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, CoreError> {
        self.ask(|member| member.screen = true)?;
        let result = self.slot.engine.start_screen_share(request).await;
        if result.is_err() || self.live() {
            return result;
        }
        // As the camera above.
        if !self.holder_has(|member| member.screen) {
            self.slot.engine.stop_screen_share().await;
        }
        Err(Self::elsewhere())
    }

    async fn stop_screen_share(&self) {
        if self.ask(|member| member.screen = false).is_ok() {
            self.slot.engine.stop_screen_share().await;
        }
    }

    async fn play_soundboard(&self, sound_id: String, bytes: Vec<u8>) -> Result<(), CoreError> {
        if !self.live() {
            return Err(Self::elsewhere());
        }
        self.slot.engine.play_soundboard(sound_id, bytes).await
    }

    fn stop_soundboard(&self) {
        self.order(|_| {}, |engine| engine.stop_soundboard());
    }

    fn plays_sound_events(&self) -> bool {
        self.slot.engine.plays_sound_events()
    }

    async fn play_sound_event(
        &self,
        play_id: String,
        identity: String,
        file_id: String,
        bytes: Vec<u8>,
        start_within_ms: u64,
    ) -> Result<Option<u32>, CoreError> {
        if !self.live() {
            return Ok(None);
        }
        self.slot
            .engine
            .play_sound_event(play_id, identity, file_id, bytes, start_within_ms)
            .await
    }

    fn stop_sound_event(&self, play_id: String) {
        self.order(|_| {}, |engine| engine.stop_sound_event(play_id));
    }

    fn set_soundboard_volume(&self, percent: u32) {
        self.order(
            |member| member.board_volume = Some(percent),
            |engine| engine.set_soundboard_volume(percent),
        );
    }

    fn set_soundboard_muted(&self, identity: String, muted: bool) {
        let recorded = identity.clone();
        self.order(
            |member| {
                member.board_muted.insert(recorded, muted);
            },
            |engine| engine.set_soundboard_muted(identity, muted),
        );
    }

    fn can_send_soundboard_track(&self) -> bool {
        self.live() && self.slot.engine.can_send_soundboard_track()
    }

    fn set_participant_volume(&self, identity: String, percent: u32) {
        let recorded = identity.clone();
        self.order(
            |member| {
                member.volumes.insert(recorded, percent);
            },
            |engine| engine.set_participant_volume(identity, percent),
        );
    }

    fn set_screen_share_volume(&self, identity: String, percent: u32) {
        let recorded = identity.clone();
        self.order(
            |member| {
                member.screen_volumes.insert(recorded, percent);
            },
            |engine| engine.set_screen_share_volume(identity, percent),
        );
    }

    async fn diagnostics(&self) -> Option<MediaDiagnostics> {
        if !self.live() {
            return None;
        }
        self.slot.engine.diagnostics().await
    }
}

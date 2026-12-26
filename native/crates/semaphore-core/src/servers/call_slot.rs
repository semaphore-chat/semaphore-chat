//! The one media engine, shared by every server's core (#1575).
//!
//! Each core gets a [`CallHandle`], which is a [`MediaEngine`] to it. One handle holds the slot: the
//! last one to `connect`. Taking it from another core leaves that core's call, at once and on this
//! device; its server hears of it in the background, so one that can't be reached holds nobody up.
//! A core whose token is refused never connects, so the call it would have replaced goes on.
//!
//! - **Orders** reach the engine from the holder, and from any handle while nobody holds it. Another
//!   handle's are kept: what its next call starts with, and its per-person volumes, which are applied
//!   in place of the previous holder's when it takes over.
//! - **Call numbers** are the slot's own, since every core counts from its own start. The host hands
//!   the engine's reports to [`CallSlot::ingest_media`] and takes rejoin tokens from
//!   [`CallSlot::voice_token`]: both go to the holder alone.
//!
//! A handle holds no strong reference to its core, so the slot keeps no core alive.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;

use crate::Core;
use crate::client::WeakCore;
use crate::model::{MediaDiagnostics, ScreenShareRequest, VideoDemand, VoiceView, WatchedStream};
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
    /// The core's number for its latest call, and the slot's.
    number: Option<(u64, u64)>,
    /// What that call starts with, held back while another handle has the slot.
    start: Option<MicStart>,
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
}

impl State {
    fn member(&mut self, id: u64) -> &mut Member {
        self.members.entry(id).or_default()
    }

    /// Whether `id`'s orders go to the engine now.
    fn live(&self, id: u64) -> bool {
        self.holder.is_none_or(|holder| holder == id)
    }

    /// The slot's number for `id`'s call `call`.
    fn number(&mut self, id: u64, call: u64) -> u64 {
        if let Some((known, number)) = self.member(id).number
            && known == call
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
    /// Held from deciding what the engine hears until it has heard it, so a press and a change of
    /// holder can't cross. Never held across a wait, a report or a call into a core.
    order: Mutex<()>,
    state: Mutex<State>,
}

impl CallSlot {
    pub fn new(engine: Arc<dyn MediaEngine>) -> Arc<Self> {
        Arc::new(Self {
            engine,
            order: Mutex::default(),
            state: Mutex::default(),
        })
    }

    /// A new core's engine. Give it to the core as its media, then [`CallHandle::attach`] the core.
    pub fn handle(self: &Arc<Self>) -> Arc<CallHandle> {
        let mut state = lock(&self.state);
        state.last_member += 1;
        let id = state.last_member;
        state.member(id);
        Arc::new(CallHandle {
            slot: self.clone(),
            id,
        })
    }

    /// The core that has the slot, if it is still there.
    pub fn holder(&self) -> Option<Core> {
        let weak = lock(&self.state).holding()?.core.clone()?;
        weak.upgrade()
    }

    /// The engine's report of the call it numbered `call`, for the core that has the slot. One from
    /// an earlier call, its own or another core's, is dropped.
    pub fn ingest_media(&self, call: u64, media: VoiceView) {
        let target = {
            let state = lock(&self.state);
            state.holding().and_then(|member| {
                let (core_call, number) = member.number?;
                (number == call).then(|| Some((member.core.clone()?, core_call)))?
            })
        };
        if let Some((weak, core_call)) = target
            && let Some(core) = weak.upgrade()
        {
            core.ingest_media(core_call, media);
        }
    }

    /// A new token for the holder's call, for the engine to rejoin with ([`Core::voice_token`]).
    pub async fn voice_token(&self) -> Result<String, CoreError> {
        let core = self.holder().ok_or_else(|| CoreError::Unavailable {
            what: "a voice token outside a call".into(),
        })?;
        core.voice_token().await
    }

    /// [`Core::room_close_ends_call`] of the holder's call.
    pub fn room_close_ends_call(&self) -> bool {
        self.holder()
            .is_some_and(|core| core.room_close_ends_call())
    }

    /// [`Core::refresh_voice_presence`] for the holder's call.
    pub async fn refresh_voice_presence(&self) {
        if let Some(core) = self.holder() {
            core.refresh_voice_presence().await;
        }
    }

    /// Puts `id`'s volumes and tiles in the engine, in place of the other handles'.
    fn apply(&self, id: u64) {
        let (mine, others) = {
            let mut state = lock(&self.state);
            if state.members.len() < 2 {
                return;
            }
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

    fn elsewhere() -> CoreError {
        CoreError::Unavailable {
            what: "voice: the call is on another server".into(),
        }
    }
}

impl Drop for CallHandle {
    fn drop(&mut self) {
        let _order = lock(&self.slot.order);
        let gone = {
            let mut state = lock(&self.slot.state);
            if state.holder == Some(self.id) {
                state.holder = None;
            }
            state
                .members
                .remove(&self.id)
                .filter(|_| !state.members.is_empty())
        };
        let Some(gone) = gone else {
            return;
        };
        // Its volumes must not stay on ids another server may use too.
        let engine = &self.slot.engine;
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
}

#[async_trait]
impl MediaEngine for CallHandle {
    async fn connect(&self, url: String, token: String, call: u64) -> Result<(), CoreError> {
        let slot = &self.slot;
        let (changed, previous) = {
            let mut state = lock(&slot.state);
            let changed = state.holder != Some(self.id);
            let previous = state.holder.filter(|_| changed);
            state.holder = Some(self.id);
            let previous = previous.and_then(|holder| state.members.get(&holder)?.core.clone());
            (changed, previous)
        };
        // With no lock held: it calls back into the slot.
        if let Some(core) = previous.as_ref().and_then(WeakCore::upgrade) {
            core.leave_for_takeover();
        }
        let number = {
            let _order = lock(&slot.order);
            let (number, start) = {
                let mut state = lock(&slot.state);
                // Another core took the slot meanwhile, and left this one's call.
                if state.holder != Some(self.id) {
                    return Ok(());
                }
                (
                    state.number(self.id, call),
                    state.member(self.id).start.take(),
                )
            };
            if changed {
                slot.apply(self.id);
            }
            if let Some(start) = start {
                slot.engine.start_with(number, start);
            }
            number
        };
        slot.engine.connect(url, token, number).await
    }

    async fn disconnect(&self) {
        let live = {
            let mut state = lock(&self.slot.state);
            state.member(self.id).start = None;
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
            if state.live(self.id) {
                state.member(self.id).start = None;
                Some(state.number(self.id, call))
            } else {
                state.member(self.id).start = Some(start);
                None
            }
        };
        if let Some(number) = number {
            self.slot.engine.start_with(number, start);
        }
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
        if !self.live() {
            return Err(Self::elsewhere());
        }
        self.slot.engine.set_camera(on).await
    }

    async fn start_screen_share(
        &self,
        request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, CoreError> {
        if !self.live() {
            return Err(Self::elsewhere());
        }
        self.slot.engine.start_screen_share(request).await
    }

    async fn stop_screen_share(&self) {
        if self.live() {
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

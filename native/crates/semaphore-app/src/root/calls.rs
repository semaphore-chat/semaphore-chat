//! W4: calls in the app: the incoming call banner and its ring timer, DM call controls and the DM
//! stage, the participant menu (volume, server mute, kick, timeout, ban), the soundboard, the frame's call slot
//! (B11: the call bar, the call surface and the voice notice) and the voice debug panel
//! (Ctrl+Shift+D).
//!
//! - **The ring's timer.** Core has no timers: a ring carries `expires_at_ms`, and this arms a
//!   GPUI timer for it (by core's clock), calling `Core::expire_incoming_call` when it's due. A
//!   newer ring replaces the timer; no ring drops it. Signing out drops it with `ServerCalls`
//!   (`server_calls.rs`).
//! - **Sounds.** Core decides the cues (`CoreEvent::Sound`); `Sounds` plays them, the ring on a
//!   loop until core stops it.
//! - **The call slot.** Away from the call view, the call bar, with the call surface above it while
//!   someone shares or has a camera on (or you share). Nothing is received until Watch: the
//!   watched streams are this session's (`Calls::watched`, by person and kind, so a rejoin keeps
//!   them), shared with the call view's Watch tiles, and the surface asks core for exactly those.
//! - **The floating call card** (`card`): away from the call view while watching, one watched
//!   stream plays in a card over the window, which asks for it at the card's size; the surface
//!   then keeps only its rows. Out of a call, the voice notice: a failed join (set here) or `VoiceView::ended`.
//! - **What's kept:** the DM stage's split, in the settings; volumes per user (`Settings::user_volumes`, and `screen_share_volumes` for the
//!   audio of their screen shares), applied on every join.

mod card;

use super::AppRoot;
use super::account::ProfileFrom;
use super::prejoin::was_left;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::deep_links::channel_link_url;
use semaphore_core::model::{
    CallNotice, ChannelRow, IncomingCallView, JoinFailure, JoinFailureClass, ParticipantView,
    SessionState, ViewKey, VoiceJoinOptions, VoiceModerationCaps, VoiceRoom, VoiceStatus,
    VoiceView, call_ended_notice, join_failed_notice,
};
use semaphore_core::platform::CoreError;
use semaphore_core::servers::ServerId;
use semaphore_core::{Core, CoreEvent};
use semaphore_ui::kit::{CallSlot, CallStack, SplitHandle, ToastRequest};
use semaphore_ui::nav::Route;
use semaphore_ui::shell::lounge::call::{
    CallBar, CallBarModel, CallPhase, CallSurface, SurfaceActions, VoiceNoticeBar, WatchAct,
    shows_surface, shows_surface_beside_card, surface_tiles,
};
use semaphore_ui::voice::{
    DebugActions, DemandKeeper, IncomingActions, IncomingProps, ParticipantMenu,
    ParticipantMenuEvent, ParticipantMenuModel, SoundboardBar, TileDemand, VoiceController,
    VoiceMenuModeration, Watch, WatchSet, demands, drop_unpublished, incoming_call_banner,
    published, voice_debug_panel,
};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

actions!(semaphore_app, [ToggleVoiceDebug]);

/// How often the debug panel asks for fresh stats while it's open.
const DEBUG_REFRESH: Duration = Duration::from_secs(1);
/// How often the bars' numbers (round trip, loss, jitter) are measured while connected.
const STATS_REFRESH: Duration = Duration::from_secs(2);
/// A due timer core still thinks early (clock skew) tries again this soon.
pub(super) const RETRY_EARLY: Duration = Duration::from_millis(50);
/// The DM stage's share of the column when none is saved, and the bounds a drag keeps to.
pub const DM_STAGE_DEFAULT: f32 = 0.5;
const DM_STAGE_MIN: f32 = 0.2;
const DM_STAGE_MAX: f32 = 0.8;

/// The window whose debug panel Ctrl+Shift+D toggles.
struct DebugTarget(WeakEntity<AppRoot>);

impl Global for DebugTarget {}

/// Ctrl+Shift+D, anywhere in the window, focused or not: a global handler, since nothing may hold
/// focus (a dialog just closed).
pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("ctrl-shift-d", ToggleVoiceDebug, None)]);
    cx.on_action(|_: &ToggleVoiceDebug, cx: &mut App| {
        let target = cx
            .try_global::<DebugTarget>()
            .map(|target| target.0.clone());
        if let Some(root) = target {
            root.update(cx, |root, cx| root.toggle_voice_debug(cx)).ok();
        }
    });
}

/// This root is the one Ctrl+Shift+D is for (the app has one window).
pub(super) fn target_debug_panel(cx: &mut Context<AppRoot>) {
    let root = cx.entity().downgrade();
    cx.set_global(DebugTarget(root));
}

/// The bars' poll runs while there is a call at all: a rejoin (Connected, Reconnecting,
/// Connected) keeps the one task rather than ending it on the way.
pub(super) fn polls_stats(voice: &semaphore_core::model::VoiceView) -> bool {
    voice.room.is_some() && voice.status != VoiceStatus::Disconnected
}

/// Whether a tick of the poll asks the engine: only a connected call has numbers.
fn measures_stats(status: VoiceStatus) -> bool {
    status == VoiceStatus::Connected
}

/// The room a channel-list participant menu is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MenuRoom {
    community_id: String,
    channel_id: String,
}

impl MenuRoom {
    /// Whether your call is in this room: its participants then have the live tracks and marks.
    fn is_connected(&self, voice: &VoiceView) -> bool {
        matches!(
            &voice.room,
            Some(VoiceRoom::Channel {
                channel_id,
                community_id,
            }) if channel_id.as_str() == self.channel_id.as_str()
                && community_id
                    .as_deref()
                    .is_none_or(|id| id == self.community_id.as_str())
        ) && voice.status != VoiceStatus::Disconnected
    }
}

/// This session's call UI: what is the window's and the engine's (the call slot, the card, the
/// stage). The ring and the participant menu are the server's (`ServerCalls`). Rebuilt empty on
/// sign-out (`drop_calls`).
#[derive(Default)]
pub(super) struct Calls {
    soundboard_open: bool,
    /// The streams watched, here and in the call view (the web's `watchingCameras` and
    /// `watchingScreenShares`). Cleared when the call ends.
    watched: WatchSet,
    /// The watched streams core last got: only those are received (`Core::set_watched_streams`).
    watched_sent: Option<WatchSet>,
    /// When each stream was last watched (by `watch_seq`): the floating card plays the latest.
    watched_at: std::collections::BTreeMap<Watch, u64>,
    watch_seq: u64,
    /// The floating call card, once it has shown.
    card: Option<(
        Entity<semaphore_ui::shell::lounge::call::CallCard>,
        Subscription,
    )>,
    /// A share's volume before the card's Mute set it to 0, by identity: Unmute gives it back.
    muted_from: std::collections::HashMap<String, u32>,
    /// The call slot's top, in window coordinates, as last laid out: the card's bottom-left
    /// corner stays above it.
    slot_top: Rc<Cell<Option<f32>>>,
    /// The card was drawn last time: its coming and going is announced.
    card_shown: bool,
    /// The room the watches belong to.
    room: Option<VoiceRoom>,
    /// What the last connected view published, to tell an unpublish from a rejoin's empty view.
    published: Option<WatchSet>,
    /// A room was in the last voice view: the next one without is the call ending.
    in_room: bool,
    /// What the surface last asked core for, so a frame that asks the same sends nothing, given
    /// back while the surface doesn't draw.
    surface_demands: Rc<std::cell::RefCell<DemandKeeper>>,
    /// The frames' count when Watch was last pressed, for the rig (`surface-frames`).
    watch_generation: u64,
    /// The voice notice, while it shows.
    notice: Option<SlotNotice>,
    /// The server whose call the watches and `ended_seen` are of.
    server: Option<ServerId>,
    /// The `VoiceView::ended` the notice last took (so a dismissed one stays dismissed).
    ended_seen: Option<semaphore_core::model::VoiceEnded>,
    /// Draws the frame again as the watched pictures' frames come in.
    video_redraw: Option<Task<()>>,
    debug: Option<Task<()>>,
    /// Asks the engine for its numbers every `STATS_REFRESH` while connected, for the bars.
    stats_poll: Option<Task<()>>,
    /// The DM stage's drag, while it runs: the column's top and height.
    dm_drag: Rc<Cell<Option<(f32, f32)>>>,
    /// The DM stage's split while dragging, saved on release.
    dm_ratio: Rc<Cell<Option<f32>>>,
    /// The server mute about me last handed to the engine.
    server_muted: bool,
    /// Redraws the call when my timeout's time passes, by that time.
    pub(super) timeout: Option<(i64, Task<()>)>,
}

/// The voice notice in the call slot, and what Retry joins.
#[derive(Clone)]
pub(super) struct SlotNotice {
    pub(super) model: CallNotice,
    pub(super) room: Option<VoiceRoom>,
    /// The mute and deafen Retry joins with: the failed join's own, or the call's when it ended.
    pub(super) options: VoiceJoinOptions,
    /// The server the room is on: Retry goes there.
    pub(super) server: Option<ServerId>,
}

/// What the notice's Retry joins: the room, and how the failed join or the ended call had it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RetryJoin {
    Channel {
        channel_id: String,
        options: VoiceJoinOptions,
    },
    Dm {
        dm_group_id: String,
        options: VoiceJoinOptions,
    },
}

impl SlotNotice {
    /// A join that failed: Retry joins the room the same way.
    fn join_failed(room: VoiceRoom, class: JoinFailureClass, options: VoiceJoinOptions) -> Self {
        Self {
            model: join_failed_notice(class),
            room: Some(room),
            options,
            server: None,
        }
    }

    /// A call that ended on its own: Retry rejoins it muted and deafened as it was.
    fn ended(ended: &semaphore_core::model::VoiceEnded) -> Self {
        Self {
            model: call_ended_notice(ended.reason),
            room: Some(ended.room.clone()),
            options: ended.options,
            server: None,
        }
    }

    fn retry(&self) -> Option<RetryJoin> {
        Some(match self.room.as_ref()? {
            VoiceRoom::Channel { channel_id, .. } => RetryJoin::Channel {
                channel_id: channel_id.clone(),
                options: self.options,
            },
            VoiceRoom::Dm { dm_group_id } => RetryJoin::Dm {
                dm_group_id: dm_group_id.clone(),
                options: self.options,
            },
        })
    }
}

/// What core's last failed join was when a join began: the mark to tell its own failure by.
pub(super) fn join_failure_mark(core: &Core) -> Option<u64> {
    core.voice_diagnostics()
        .last_failure
        .map(|failure| failure.at_ms)
}

/// How the join that just failed is filed: core records every failed join's class (the debug
/// panel's last failure), so a failure newer than `mark` is this join's. One core didn't record
/// (it failed before reaching the server) is the generic "couldn't join".
pub(super) fn join_failure_class(core: &Core, mark: Option<u64>) -> JoinFailureClass {
    new_failure(core, mark).unwrap_or(JoinFailureClass::Unknown)
}

/// The class of a join failure core recorded since `mark`, if any: a join the user left or that a
/// newer one replaced records none.
fn new_failure(core: &Core, mark: Option<u64>) -> Option<JoinFailureClass> {
    class_since(core.voice_diagnostics().last_failure.as_ref(), mark)
}

fn class_since(last: Option<&JoinFailure>, mark: Option<u64>) -> Option<JoinFailureClass> {
    last.filter(|failure| Some(failure.at_ms) != mark)
        .map(|failure| failure.class)
}

impl Calls {
    /// Watch: this stream is shown, and the frame redraws as its frames come in from here.
    fn watch(&mut self, watch: Watch, generation: u64) {
        self.watch_generation = generation;
        self.watch_seq += 1;
        self.watched_at.insert(watch.clone(), self.watch_seq);
        self.watched.insert(watch);
    }

    /// The call view's Stop watching on one tile.
    fn unwatch(&mut self, watch: &Watch) {
        self.watched.remove(watch);
    }

    /// The watched streams for core, if they changed since it last got them.
    fn watched_to_send(&mut self) -> Option<Vec<semaphore_core::model::WatchedStream>> {
        use semaphore_core::model::{WatchKind, WatchedStream};
        use semaphore_ui::voice::StreamKind;
        if self.watched_sent.as_ref() == Some(&self.watched) {
            return None;
        }
        self.watched_sent = Some(self.watched.clone());
        Some(
            self.watched
                .iter()
                .map(|watch| WatchedStream {
                    identity: watch.identity.clone(),
                    kind: match watch.kind {
                        StreamKind::Camera => WatchKind::Camera,
                        StreamKind::Screen => WatchKind::Screen,
                    },
                })
                .collect(),
        )
    }

    /// The surface's Watch or picture, by track: the stream it is, watched from here on (if it
    /// wasn't already). `None` for a track the view no longer lists.
    fn open(
        &mut self,
        voice: &semaphore_core::model::VoiceView,
        sid: &str,
        generation: u64,
    ) -> Option<Watch> {
        let watch = Watch::of_track(voice, sid)?;
        if !self.watched.contains(&watch) {
            self.watch(watch.clone(), generation);
        }
        Some(watch)
    }

    /// The surface asks core for video now (a picture on screen), so its frames are worth
    /// drawing as they come. A phone's surface, or the call view, asks for none.
    fn surface_wants_video(&self) -> bool {
        self.surface_demands
            .borrow()
            .sent()
            .is_some_and(|sent| !sent.is_empty())
    }

    /// The tracks the watched streams are now.
    fn watched_sids(&self, voice: &semaphore_core::model::VoiceView) -> BTreeSet<String> {
        self.watched
            .iter()
            .filter_map(|watch| watch.track_sid(voice))
            .map(str::to_owned)
            .collect()
    }

    /// `ViewChanged { Voice }`: a leave, or a move straight to another room (core's `join_room`
    /// goes A to B without a disconnect), forgets everything watched. Otherwise a stream that
    /// goes away between two connected views stops being watched; a rejoin (nobody listed for a
    /// moment, then people before their tracks) keeps them. A join clears the notice, and an
    /// ending shows it.
    fn on_voice(&mut self, voice: &semaphore_core::model::VoiceView) {
        if voice.room.is_none() || voice.room != self.room {
            self.room = voice.room.clone();
            self.watched.clear();
            self.watched_at.clear();
            self.muted_from.clear();
            self.published = None;
            self.surface_demands.borrow_mut().forget();
        }
        if voice.room.is_some() {
            if voice.status == VoiceStatus::Connected {
                let now = published(voice);
                drop_unpublished(&mut self.watched, self.published.as_ref(), &now);
                self.published = Some(now);
            } else {
                // A rejoin breaks the chain: what it lists in between is no unpublish.
                self.published = None;
            }
            // A join (or a call) replaces the notice.
            self.notice = None;
        }
        if voice.ended != self.ended_seen {
            self.ended_seen = voice.ended.clone();
            if let Some(ended) = &voice.ended {
                self.notice = Some(SlotNotice::ended(ended));
            }
        }
    }

    /// A notice just made is `server`'s.
    fn notice_of(&mut self, server: ServerId) {
        if let Some(notice) = &mut self.notice {
            notice.server.get_or_insert(server);
        }
    }

    /// The call followed is `server`'s from here: another server's watches don't carry over,
    /// even into a room with the same id.
    fn follow(&mut self, server: ServerId) {
        if self
            .server
            .replace(server.clone())
            .is_some_and(|old| old != server)
        {
            self.room = None;
            self.watched_sent = None;
        }
    }

    /// A DM join failed: the same notice a channel's failed join shows, with Retry.
    fn dm_join_failed(
        &mut self,
        dm_group_id: String,
        class: JoinFailureClass,
        options: VoiceJoinOptions,
    ) {
        self.notice = Some(SlotNotice::join_failed(
            VoiceRoom::Dm { dm_group_id },
            class,
            options,
        ));
    }
}

/// The call's community (for "Share to channel", the voice menu's Timeout and Ban); `None` in a
/// DM call or out of one.
pub(super) fn call_community(core: &Core) -> Option<String> {
    match core.voice().room {
        Some(VoiceRoom::Channel { community_id, .. }) => community_id,
        _ => None,
    }
}

/// A tile's menu: its participant from the current call.
pub(super) fn call_menu_model(
    core: &Core,
    voice: &VoiceView,
    identity: &str,
    now_ms: i64,
) -> Option<ParticipantMenuModel> {
    let participant = voice
        .participants
        .iter()
        .find(|p| p.identity == identity)
        .cloned()?;
    let (channel, community) = match &voice.room {
        Some(VoiceRoom::Channel {
            channel_id,
            community_id,
            ..
        }) => (Some(channel_id.clone()), community_id.clone()),
        _ => (None, None),
    };
    // Timeout and Ban as the member list's moderation menu allows them (rank, self, permission).
    let moderation = community
        .filter(|_| !participant.is_self)
        .map(|community| {
            let target = core.moderation_target(community, participant.user.id.clone());
            voice_menu_moderation(&target, now_ms)
        })
        .unwrap_or_default();
    let caps = channel
        .clone()
        .map(|channel| core.voice_moderation_caps(channel))
        .unwrap_or_default();
    Some(menu_model(participant, caps, moderation, channel.is_some()))
}

/// The person a channel-list menu is for: from your call while it is in that room (matched by
/// user id), else from the room's listed people with their saved volume.
fn room_menu_participant(
    room: &MenuRoom,
    user_id: &str,
    voice: &VoiceView,
    channels: &[ChannelRow],
    me_id: Option<&str>,
    volumes: &BTreeMap<String, u8>,
) -> Option<ParticipantView> {
    if room.is_connected(voice) {
        return voice
            .participants
            .iter()
            .find(|participant| participant.user.id == user_id)
            .cloned();
    }
    let row = channels.iter().find(|row| row.id == room.channel_id)?;
    let user = row.voice_users.iter().find(|user| user.id == user_id)?;
    Some(ParticipantView {
        identity: user.id.clone(),
        user: user.clone(),
        is_self: me_id == Some(user.id.as_str()),
        volume_percent: volumes
            .get(&user.id)
            .map_or(100, |percent| u32::from(*percent)),
        screen_share_volume_percent: 100,
        ..ParticipantView::default()
    })
}

/// A channel-list menu's caps: Kick follows that room's permission; server mute acts only on the
/// current call, so it is off for another room.
fn room_menu_caps(in_call: bool, caps: VoiceModerationCaps) -> VoiceModerationCaps {
    VoiceModerationCaps {
        can_server_mute: in_call && caps.can_server_mute,
        ..caps
    }
}

/// The community a menu's moderation and profile use: its own room's, else the call's.
fn menu_community(room: Option<&MenuRoom>, call: Option<String>) -> Option<String> {
    room.map(|room| room.community_id.clone()).or(call)
}

/// A menu model from the participant and the facts around them.
fn menu_model(
    participant: ParticipantView,
    caps: VoiceModerationCaps,
    moderation: VoiceMenuModeration,
    in_channel: bool,
) -> ParticipantMenuModel {
    ParticipantMenuModel {
        volume_percent: participant.volume_percent,
        screen_share_volume_percent: participant.screen_share_volume_percent,
        participant,
        caps,
        in_channel,
        moderation,
        soundboard_muted: false,
    }
}

/// The menu's Timeout and Ban from the moderation target. A timeout counts only until it ends:
/// the cached status can outlive a 60-second one, which then offers "Timeout ›" again.
fn voice_menu_moderation(
    target: &semaphore_core::model::ModerationTargetView,
    now_ms: i64,
) -> VoiceMenuModeration {
    VoiceMenuModeration {
        can_timeout: target.can_timeout,
        can_remove_timeout: target.can_remove_timeout,
        can_ban: target.can_ban,
        can_kick: target.can_kick,
        timed_out: target
            .timed_out_until_ms
            .is_some_and(|until| until > now_ms),
    }
}

impl AppRoot {
    pub(super) fn calls_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::Sound { cue } => {
                // A row switched off in Settings › Notifications › Sounds stays quiet (stopping the
                // ring always gets through).
                let settings = self.settings.get();
                if let Some(sounds) = self.inbox.sounds()
                    && settings.sounds.model().plays(*cue)
                    // A server with notifications off doesn't ring.
                    && !(*cue == semaphore_core::model::SoundCue::IncomingRingStart && self.server_root.read(cx).quiet)
                    // One server's ring ending doesn't silence another's.
                    && !(*cue == semaphore_core::model::SoundCue::IncomingRingStop && self.another_server_rings(cx))
                {
                    sounds.cue(*cue, settings.voice.output_device.clone());
                }
            }
            CoreEvent::ViewChanged {
                view: ViewKey::IncomingCall,
            } => {
                self.server_root
                    .update(cx, |server, cx| server.arm_ring_timer(cx));
                cx.notify();
            }
            CoreEvent::ViewChanged {
                view: ViewKey::Soundboard { .. } | ViewKey::VoiceDiagnostics,
            } => self.refresh_stage(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Voice,
            } => {
                self.call_slot_on_voice(cx);
                self.server_root
                    .update(cx, |server, cx| server.check_removal(cx));
            }
            // A room's listed people changed: an open menu follows them or closes.
            CoreEvent::ViewChanged {
                view: ViewKey::Channels { .. },
            } => self.refresh_participant_menu(cx),
            // The open menu's Timeout and Ban follow the member's standing, its Kick and Server
            // Mute the channel's roles, which load with the first menu for a room.
            CoreEvent::ViewChanged {
                view: ViewKey::ModerationTarget { .. } | ViewKey::ChannelModeration { .. },
            } => {
                self.refresh_participant_menu(cx);
                self.server_root
                    .update(cx, |server, cx| server.check_removal(cx));
            }
            _ => {}
        }
    }

    /// Signed out: no card or panel of this session stays, and no ring sounds.
    pub(super) fn drop_calls(&mut self) {
        self.calls = Calls::default();
        self.call_live
            .store(false, std::sync::atomic::Ordering::Relaxed);
        if let Some(sounds) = self.inbox.sounds() {
            sounds.stop_ring();
        }
    }

    /// The banner, menu and panel over the shell.
    pub(super) fn calls_overlays(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut overlays = Vec::new();
        if self.core(cx).is_none() {
            return overlays;
        }
        let narrow = f32::from(window.viewport_size().width) < 600.;
        overlays.extend(self.ring_overlay(window, cx));
        let server = &self.server_root.read(cx).calls;
        if let Some((menu, _)) = &server.menu {
            overlays.push(menu.clone().into_any_element());
        }
        if let Some(removal) = &server.removal {
            overlays.push(removal.view.clone().into_any_element());
        }
        if self.calls.debug.is_some() {
            overlays.push(self.debug_panel(narrow, cx));
        }
        overlays
    }

    /// The banner of the newest ring of any server with notifications on. Also drawn over the
    /// screens that stand in front of the app.
    pub(super) fn ring_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let core = self.core(cx)?;
        let narrow = f32::from(window.viewport_size().width) < 600.;
        let ring = match self.has_several() {
            false => core
                .incoming_call()
                .filter(|_| !self.server_root.read(cx).quiet)
                .map(|call| (self.server_id(cx), call)),
            true => self
                .cores(cx)
                .into_iter()
                .filter(|(id, _)| !self.is_quiet(id, cx))
                .filter_map(|(id, core)| Some((id, core.incoming_call()?)))
                .max_by_key(|(_, call)| call.expires_at_ms),
        };
        ring.map(|(server, call)| self.incoming_banner(&server, &call, narrow, cx))
    }

    /// Whether the ring of `server`, on screen or not, is being answered.
    pub(super) fn answering(&self, server: &ServerId, cx: &App) -> bool {
        self.server_root_of(server, cx)
            .is_some_and(|server| server.read(cx).calls.accepting)
    }

    /// `touch`: a phone-width window, with the larger buttons.
    fn incoming_banner(
        &self,
        server: &semaphore_core::servers::ServerId,
        call: &IncomingCallView,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let root = cx.entity().downgrade();
        let decline = root.clone();
        let props = IncomingProps {
            is_group: call.is_group,
            accepting: self.answering(server, cx),
            touch,
            server: self.has_several().then(|| self.server_name(server, cx)),
        };
        let (accepts, declines) = (server.clone(), server.clone());
        let banner = incoming_call_banner(
            call,
            &props,
            IncomingActions {
                on_accept: Rc::new(move |window, cx| {
                    root.update(cx, |root, cx| {
                        // Gone: nothing to answer, and not another server's ring instead.
                        if root.show_server(&accepts, window, cx) {
                            root.accept_call(cx)
                        }
                    })
                    .ok();
                }),
                on_decline: Rc::new(move |_, cx| {
                    decline
                        .update(cx, |root, cx| {
                            for (id, core) in root.cores(cx) {
                                if id == declines {
                                    core.decline_incoming_call();
                                }
                            }
                            cx.notify();
                        })
                        .ok();
                }),
            },
            cx,
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .occlude()
            .child(banner)
            .into_any_element()
    }

    /// Accept: join the ringing call and open its conversation.
    pub(super) fn accept_call(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(call)) =
            (self.core(cx), self.core(cx).and_then(|c| c.incoming_call()))
        else {
            return;
        };
        if self.server_root.read(cx).calls.accepting {
            return;
        }
        self.set_accepting(true, cx);
        let mark = join_failure_mark(&core);
        let failed_dm = call.dm_group_id.clone();
        let options = self.join_options(&core, cx);
        let held = self.held_mute(&core, cx);
        let server = self.server_id(cx);
        let judge = core.clone();
        self.prepare_join(cx);
        self.shell_navigate(
            Route::DirectMessage {
                dm_group_id: call.dm_group_id.clone(),
            },
            cx,
        );
        let joined = self.fire_and_report(
            Box::pin(async move {
                if let Some((muted, deafened)) = held {
                    crate::voice::take_over_mute(&core, muted, deafened).await;
                }
                core.accept_incoming_call().await
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = joined.await;
            this.update(cx, |this, cx| {
                this.with_server(&server, cx, |this, cx| {
                    this.set_accepting(false, cx);
                    if let Err(error) = result {
                        log::warn!("answering the call: {error}");
                        // Core rings again when the caller is still calling; the notice says why it
                        // failed. A join the user left or replaced, or a call that is up anyway,
                        // isn't this one's to say.
                        let idle = judge.voice().status == VoiceStatus::Disconnected;
                        // And the failure must be this DM's own, not another join's that landed since.
                        let ours = judge.voice_last_failure_room()
                            == Some(VoiceRoom::Dm {
                                dm_group_id: failed_dm.clone(),
                            });
                        if let Some(class) = new_failure(&judge, mark).filter(|_| idle && ours) {
                            let server = this.server_id(cx);
                            this.calls.dm_join_failed(failed_dm, class, options);
                            this.calls.notice_of(server);
                        }
                    }
                    cx.notify();
                })
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn set_accepting(&mut self, accepting: bool, cx: &mut Context<Self>) {
        self.server_root
            .update(cx, |server, _| server.calls.accepting = accepting);
    }

    /// The participant menu goes.
    fn close_participant_menu(&mut self, cx: &mut Context<Self>) {
        self.server_root.update(cx, |server, _| {
            server.calls.menu = None;
            server.calls.menu_room = None;
        });
    }

    /// Runs `work` on the core runtime and hands back its error as text.
    fn fire_and_report(
        &self,
        work: std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), CoreError>> + Send>>,
        cx: &App,
    ) -> impl std::future::Future<Output = Result<(), String>> + use<> {
        let (sender, receiver) = async_channel::bounded(1);
        if let Some(services) = self.services(cx) {
            services.exec.fire(async move {
                let result = work.await.map_err(|error| error.to_string());
                let _ = sender.send(result).await;
            });
        }
        async move {
            receiver
                .recv()
                .await
                .unwrap_or_else(|_| Err("the app is shutting down".into()))
        }
    }

    // ---- Joining. ----

    /// Before any join: the voice settings and the volumes kept per user.
    pub(super) fn prepare_join(&mut self, cx: &mut Context<Self>) {
        self.server_root
            .update(cx, |server, _| server.call_memory.user_joined());
        if let Some(voice) = &self.voice {
            voice.apply_settings(&self.settings.get().voice);
        }
        self.apply_replay_settings(cx);
        if let (Some(core), Some(account)) = (self.core(cx), self.people(cx)) {
            for (user_id, percent) in self.settings.get().user_volumes_of(&account) {
                core.set_participant_volume(user_id, u32::from(percent));
            }
            for (user_id, percent) in self.settings.get().screen_share_volumes_of(&account) {
                core.set_screen_share_volume(user_id, u32::from(percent));
            }
        }
    }

    /// The DM header's call buttons: join this DM's call, the camera on after with `video`.
    pub(super) fn start_dm_call(
        &mut self,
        dm_group_id: String,
        video: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_dm_call_with(dm_group_id, video, None, window, cx);
    }

    /// A DM call, as `options` chose (`None`: the mute and deafen already chosen). A join that
    /// fails is the voice notice's, with Retry, and keeps the options it failed with.
    pub(super) fn start_dm_call_with(
        &mut self,
        dm_group_id: String,
        video: bool,
        options: Option<VoiceJoinOptions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(services) = self.services(cx) else {
            return;
        };
        let (core, exec) = (services.core.clone(), services.exec.clone());
        let options = options.unwrap_or_else(|| self.join_options(&core, cx));
        let options = self.keeping_mute(options, &core, cx);
        let held = self.held_mute(&core, cx);
        self.prepare_join(cx);
        let join = self.next_join(cx);
        let joining = core;
        let failed_dm = dm_group_id.clone();
        let mark = join_failure_mark(&joining);
        let judge = joining.clone();
        self.run_for_server(
            &exec,
            window,
            cx,
            async move {
                if let Some((muted, deafened)) = held {
                    crate::voice::take_over_mute(&joining, muted, deafened).await;
                }
                joining.join_dm_call_with(dm_group_id, options).await?;
                if video && let Err(error) = joining.set_camera(true).await {
                    // The call is up: only its camera failed, which is the stage's to say.
                    log::warn!("starting the DM call's camera: {error}");
                }
                Ok::<_, CoreError>(())
            },
            move |this, result, _, cx| {
                let Err(error) = result else {
                    return;
                };
                log::warn!("starting the DM call: {error}");
                // Another join since, a leave, or a call that's up anyway: not this one's to say.
                let idle = this
                    .core(cx)
                    .is_none_or(|core| core.voice().status == VoiceStatus::Disconnected);
                if this.joins(cx) != join || was_left(&error) || !idle {
                    return;
                }
                let class = join_failure_class(&judge, mark);
                let server = this.server_id(cx);
                this.calls.dm_join_failed(failed_dm.clone(), class, options);
                this.calls.notice_of(server);
                cx.notify();
            },
        );
    }

    /// What a join from here starts with: the mute and deafen already chosen on the bar or the
    /// stage, captured before a failed join resets them.
    pub(super) fn join_options(
        &self,
        core: &Arc<semaphore_core::Core>,
        cx: &App,
    ) -> VoiceJoinOptions {
        if let Some((muted, deafened)) = self.held_mute(core, cx) {
            return VoiceJoinOptions {
                muted: muted || deafened,
                deafened,
                room_muted: false,
            };
        }
        let voice = core.voice();
        VoiceJoinOptions {
            muted: voice.muted || voice.deafened,
            deafened: voice.deafened,
            room_muted: false,
        }
    }

    // ---- The participant menu. ----

    pub(super) fn open_participant_menu(
        &mut self,
        identity: String,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.server_root
            .update(cx, |server, _| server.calls.menu_room = None);
        // Who joined since presence was last read has no `canModerate` yet.
        if let Some(core) = self.core(cx)
            && let Some(VoiceRoom::Channel { channel_id, .. }) = core.voice().room
        {
            core.reread_voice_presence(channel_id);
        }
        let Some(model) = self.participant_menu_model(&identity, cx) else {
            self.server_root
                .update(cx, |server, _| server.calls.menu = None);
            return;
        };
        let menu = cx.new(|cx| ParticipantMenu::new(model, position, window, cx));
        let subscription = cx.subscribe_in(&menu, window, Self::on_participant_menu);
        self.server_root.update(cx, |server, _| {
            server.calls.menu = Some((menu, subscription))
        });
        cx.notify();
    }

    /// The channel list's right-click on someone in a voice room: the same menu as a tile's, from
    /// the call in your own room or from the room's listed people with their saved volume.
    pub(super) fn open_voice_person_menu(
        &mut self,
        community_id: String,
        channel_id: String,
        user_id: String,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(core) = self.core(cx) {
            core.reread_voice_presence(channel_id.clone());
        }
        let room = MenuRoom {
            community_id,
            channel_id,
        };
        self.server_root
            .update(cx, |server, _| server.calls.menu_room = Some(room));
        let Some(model) = self.participant_menu_model(&user_id, cx) else {
            self.close_participant_menu(cx);
            return;
        };
        let menu = cx.new(|cx| ParticipantMenu::new(model, position, window, cx));
        let subscription = cx.subscribe_in(&menu, window, Self::on_participant_menu);
        self.server_root.update(cx, |server, _| {
            server.calls.menu = Some((menu, subscription))
        });
        cx.notify();
    }

    /// What the menu shows for `identity` now; `None` once they're not there.
    fn participant_menu_model(&self, identity: &str, cx: &App) -> Option<ParticipantMenuModel> {
        let core = self.core(cx)?;
        let voice = core.voice();
        let now_ms = self.config.clock.now_ms() as i64;
        let account = self.people(cx);
        let muted = account
            .as_ref()
            .map(|account| self.settings.get().soundboard_muted_of(account))
            .unwrap_or_default();
        let volumes = account
            .as_ref()
            .map(|account| self.settings.get().user_volumes_of(account))
            .unwrap_or_default();
        let with_sounds = |mut model: ParticipantMenuModel| {
            model.soundboard_muted = muted.contains(&model.participant.user.id);
            model
        };
        let Some(room) = self.server_root.read(cx).calls.menu_room.clone() else {
            return call_menu_model(&core, &voice, identity, now_ms).map(with_sounds);
        };
        let in_call = room.is_connected(&voice);
        let channels = if in_call {
            Vec::new()
        } else {
            core.channels(room.community_id.clone())
        };
        let me_id = match core.session() {
            SessionState::SignedIn { me } => Some(me.id),
            _ => None,
        };
        let mut participant = room_menu_participant(
            &room,
            identity,
            &voice,
            &channels,
            me_id.as_deref(),
            &volumes,
        )?;
        if !in_call {
            participant.can_moderate =
                core.voice_can_moderate(room.channel_id.clone(), participant.user.id.clone());
        }
        // Timeout and Ban as the member list's moderation menu allows them, in the room's
        // community.
        let moderation = if participant.is_self {
            VoiceMenuModeration::default()
        } else {
            let target =
                core.moderation_target(room.community_id.clone(), participant.user.id.clone());
            voice_menu_moderation(&target, now_ms)
        };
        let caps = room_menu_caps(in_call, core.voice_moderation_caps(room.channel_id.clone()));
        Some(with_sounds(menu_model(participant, caps, moderation, true)))
    }

    /// The call or room changed while the menu is open: it follows (their share's volume slider
    /// comes and goes with the share; joining the room switches to the call source), and it closes
    /// once they left.
    pub(super) fn refresh_participant_menu(&mut self, cx: &mut Context<Self>) {
        let server = &self.server_root.read(cx).calls;
        let Some(menu) = server.menu.as_ref().map(|(menu, _)| menu.clone()) else {
            return;
        };
        let by_person = server.menu_room.is_some();
        // A tile's menu follows that tile; a room's follows the person, whose call identity is only
        // known once you are in the room.
        let participant = &menu.read(cx).model().participant;
        let target = if by_person {
            participant.user.id.clone()
        } else {
            participant.identity.clone()
        };
        match self.participant_menu_model(&target, cx) {
            Some(model) => {
                if *menu.read(cx).model() != model {
                    menu.update(cx, |menu, cx| menu.set_model(model, cx));
                }
            }
            None => {
                self.close_participant_menu(cx);
                cx.notify();
            }
        }
    }

    fn on_participant_menu(
        &mut self,
        _: &Entity<ParticipantMenu>,
        event: &ParticipantMenuEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core(cx) else {
            return;
        };
        // Read before the menu closes: a channel-list menu moderates in its own room's community.
        let community = menu_community(
            self.server_root.read(cx).calls.menu_room.as_ref(),
            call_community(&core),
        );
        match event {
            ParticipantMenuEvent::ViewProfile { user_id } => {
                self.close_participant_menu(cx);
                let from = ProfileFrom::call(community);
                self.open_profile(user_id.clone(), from, window, cx);
            }
            ParticipantMenuEvent::SetVolume { identity, percent } => {
                let saved = (*percent).min(200) as u8;
                if let Some(account) = self.people(cx) {
                    self.update_settings(cx, |settings| {
                        settings.set_user_volume_of(&account, identity, saved);
                    });
                }
                // Out of a call too: core and the engine keep a volume between calls, and a join
                // sends only the saved ones, so a return to 100% has to reach them now. After the
                // save, which an open room menu reads when core says the voice view changed.
                core.set_participant_volume(identity.clone(), *percent);
            }
            ParticipantMenuEvent::MuteSoundboard { user_id, muted } => {
                let muted = *muted;
                if let Some(account) = self.people(cx) {
                    self.update_settings(cx, |settings| {
                        settings.set_soundboard_muted_of(&account, user_id, muted);
                    });
                }
                // After the save, which an open menu reads when core says the voice view changed.
                core.set_soundboard_muted(user_id.clone(), muted);
            }
            ParticipantMenuEvent::SetScreenShareVolume { identity, percent } => {
                core.set_screen_share_volume(identity.clone(), *percent);
                let percent = (*percent).min(200) as u8;
                if let Some(account) = self.people(cx) {
                    self.update_settings(cx, |settings| {
                        settings.set_screen_share_volume_of(&account, identity, percent);
                    });
                }
            }
            ParticipantMenuEvent::ServerMute { identity, mute } => {
                self.close_participant_menu(cx);
                let (identity, mute) = (identity.clone(), *mute);
                self.server_root.update(cx, |server, cx| {
                    server.voice_menu_server_mute(identity, mute, window, cx)
                });
            }
            ParticipantMenuEvent::RemoveFromCall { identity, name } => {
                self.close_participant_menu(cx);
                let (identity, name) = (identity.clone(), name.clone());
                self.server_root.update(cx, |server, cx| {
                    server.ask_remove_from_call(identity, name, cx)
                });
            }
            ParticipantMenuEvent::Kick { user } => {
                // W5: the moderation kick dialog asks first; the menu closes with it.
                self.close_participant_menu(cx);
                let Some(community_id) = community else {
                    return;
                };
                self.server_root.update(cx, |server, cx| {
                    server.open_kick(community_id, user.clone(), window, cx)
                });
            }
            ParticipantMenuEvent::Timeout { user, seconds } => {
                self.close_participant_menu(cx);
                if let Some(community_id) = community {
                    let (user, seconds) = (user.clone(), *seconds);
                    self.server_root.update(cx, |server, cx| {
                        server.voice_menu_timeout(community_id, user, seconds, window, cx)
                    });
                }
                cx.notify();
            }
            ParticipantMenuEvent::RemoveTimeout { user } => {
                self.close_participant_menu(cx);
                if let Some(community_id) = community {
                    let user = user.clone();
                    self.server_root.update(cx, |server, cx| {
                        server.voice_menu_lift_timeout(community_id, user, window, cx)
                    });
                }
                cx.notify();
            }
            ParticipantMenuEvent::Ban { user } => {
                // W5's ban dialog (length and reason), as the member list's Ban opens it.
                self.close_participant_menu(cx);
                if let Some(community_id) = community {
                    self.server_root.update(cx, |server, cx| {
                        server.open_ban(community_id, user.clone(), window, cx)
                    });
                }
            }
            ParticipantMenuEvent::Close => {
                self.close_participant_menu(cx);
                cx.notify();
            }
        }
    }

    // ---- The soundboard. ----

    /// The notice's Retry, as its button presses it.
    #[cfg(test)]
    pub(super) fn press_retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let notice = self.calls.notice.clone().expect("a notice");
        let retry = notice.retry().expect("a room to retry");
        self.retry_voice(retry, notice.server, window, cx);
    }

    pub(super) fn toggle_soundboard(&mut self, open: bool, cx: &mut Context<Self>) {
        self.calls.soundboard_open = open;
        self.refresh_stage(cx);
    }

    /// What the bar's soundboard button shows: in a community's channel call only.
    pub(super) fn soundboard_bar(&self, cx: &App) -> SoundboardBar {
        let Some(core) = self.core(cx) else {
            return SoundboardBar::default();
        };
        let voice = core.voice();
        match voice.room {
            Some(VoiceRoom::Channel {
                community_id: Some(community_id),
                ..
            }) if voice.status != VoiceStatus::Disconnected => SoundboardBar {
                entrance: core.has_own_entrance(community_id.clone()),
                view: Some(core.soundboard(community_id)),
                open: self.calls.soundboard_open,
            },
            _ => SoundboardBar::default(),
        }
    }

    /// Core's view of a moderator's mute of me, to the engine, which holds the mic muted against
    /// local changes while it lasts. On a change only.
    pub(super) fn apply_server_mute(&mut self, server_muted: bool) {
        if self.calls.server_muted == server_muted {
            return;
        }
        self.calls.server_muted = server_muted;
        if let Some(voice) = &self.voice {
            voice.engine.set_server_muted(server_muted);
        }
    }

    /// The call ended: the popover and a tile's menu go with it. Runs on every voice change while
    /// there is no call, so a channel-list menu stays: `refresh_participant_menu` closes it once
    /// its person left the room.
    pub(super) fn call_ended(&mut self, cx: &mut Context<Self>) {
        self.calls.soundboard_open = false;
        self.server_root.update(cx, |server, _| {
            if server.calls.menu_room.is_none() {
                server.calls.menu = None;
            }
        });
        // Once per call: what the call held (decoders, buffers, the SDK's tasks) is freed by now
        // or in a moment, and glibc would keep it in the arenas of the threads that used it.
        self.call_live
            .store(false, std::sync::atomic::Ordering::Relaxed);
        if std::mem::take(&mut self.calls.in_room) {
            crate::memory::trim_soon(cx);
        }
    }

    /// The voice view has a room: the next one without is a call ending.
    pub(super) fn call_in_room(&mut self) {
        self.calls.in_room = true;
        self.call_live
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    // ---- The call slot (B11). ----

    /// The call ended (watched pictures go with it), or one ended on its own (the notice).
    fn call_slot_on_voice(&mut self, cx: &mut Context<Self>) {
        let server = self.call_server(cx);
        let Some(core) = self.call_core(cx) else {
            return;
        };
        self.calls.follow(server.clone());
        self.calls.on_voice(&core.voice());
        self.calls.notice_of(server);
        self.send_watched(cx);
        cx.notify();
    }

    /// Core receives only the watched streams (and every mic): it hears of each change.
    fn send_watched(&mut self, cx: &App) {
        if let Some(core) = self.call_core(cx)
            && let Some(watched) = self.calls.watched_to_send()
        {
            core.set_watched_streams(watched);
        }
    }

    /// A join from the pre-join or a voice room card failed: the notice, with Retry, joining the
    /// same way again.
    pub(super) fn show_join_failed(
        &mut self,
        room: VoiceRoom,
        options: VoiceJoinOptions,
        class: JoinFailureClass,
        cx: &mut Context<Self>,
    ) {
        self.calls.notice = Some(SlotNotice::join_failed(room, class, options));
        self.calls.notice_of(self.server_id(cx));
        cx.notify();
    }

    /// The notice's text, for the rig.
    pub fn voice_notice(&self) -> Option<String> {
        self.calls
            .notice
            .as_ref()
            .map(|notice| notice.model.title.clone())
    }

    /// The frames' count when Watch was last pressed, for the rig.
    pub fn watch_generation(&self) -> u64 {
        self.calls.watch_generation
    }

    /// The tracks watched, for the rig.
    pub fn watched_tracks(&self, cx: &App) -> Vec<String> {
        let voice = self
            .call_core(cx)
            .map(|core| core.voice())
            .unwrap_or_default();
        self.calls.watched_sids(&voice).into_iter().collect()
    }

    /// The streams watched, for the stage's model.
    pub(super) fn watched_streams(&self) -> WatchSet {
        self.calls.watched.clone()
    }

    /// The call view's Watch or Stop watching on one tile.
    pub(super) fn set_watching(&mut self, watch: Watch, on: bool, cx: &mut Context<Self>) {
        if on {
            let generation = self.frames.as_ref().map_or(0, |frames| frames.generation());
            self.calls.watch(watch, generation);
        } else {
            self.calls.unwatch(&watch);
        }
        self.send_watched(cx);
        self.refresh_stage(cx);
        cx.notify();
    }

    /// The call surface's Watch, or a click on its picture: the stream is watched, and the call
    /// view opens on it in the layout last chosen (large in Sidebar, alone in Spotlight, in the
    /// grid otherwise), as Discord's mini stream returns to the call.
    pub(super) fn open_stream_by_track(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(voice) = self.call_core(cx).map(|core| core.voice()) else {
            return;
        };
        let generation = self.frames.as_ref().map_or(0, |frames| frames.generation());
        let Some(watch) = self.calls.open(&voice, sid, generation) else {
            return;
        };
        self.send_watched(cx);
        self.refresh_stage(cx);
        if let Some(stage) = &self.stage {
            stage.update(cx, |stage, cx| stage.focus_stream(&watch, cx));
        }
        self.open_call_view(cx);
    }

    /// The surface's "Watching N more": the call view on the grid, so every watched stream it
    /// counted is on screen.
    pub(super) fn open_watched_streams(&mut self, cx: &mut Context<Self>) {
        if let Some(stage) = &self.stage {
            stage.update(cx, |stage, cx| stage.show_all(cx));
        }
        self.open_call_view(cx);
    }

    /// A screen share's volume from its tile's speaker, kept like the participant menu's slider.
    pub(super) fn set_screen_share_volume(
        &mut self,
        identity: String,
        percent: u32,
        cx: &mut Context<Self>,
    ) {
        // The share is the call's: its core, and its server's account.
        let server = self.call_server(cx);
        self.with_server(&server, cx, |this, cx| {
            let Some(core) = this.core(cx) else {
                return;
            };
            core.set_screen_share_volume(identity.clone(), percent);
            let percent = percent.min(200) as u8;
            if let Some(account) = this.people(cx) {
                this.update_settings(cx, |settings| {
                    settings.set_screen_share_volume_of(&account, &identity, percent);
                });
            }
        });
    }

    /// What the frame's call slot shows now. `stage_shown`: the call view is on screen, with its
    /// own bar.
    pub(super) fn call_slot(
        &mut self,
        stage_shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<CallSlot> {
        let model = self.stage_model(cx);
        if stage_shown {
            // The stage asks for its own pictures; the surface asks again when it next shows.
            self.calls.surface_demands.borrow_mut().forget();
            return None;
        }
        let Some(bar) = CallBarModel::from_stage(&model) else {
            let notice = self.calls.notice.clone()?;
            let root = cx.entity().downgrade();
            let of = notice.server.clone();
            let retry = notice.retry().map(|retry| {
                let root = root.clone();
                Rc::new(move |window: &mut Window, cx: &mut App| {
                    let (retry, of) = (retry.clone(), of.clone());
                    root.update(cx, |root, cx| root.retry_voice(retry, of, window, cx))
                        .ok();
                }) as Rc<dyn Fn(&mut Window, &mut App)>
            });
            let dismiss = Rc::new(move |_: &mut Window, cx: &mut App| {
                root.update(cx, |root, cx| {
                    root.calls.notice = None;
                    cx.notify();
                })
                .ok();
            });
            return Some(CallSlot::from(VoiceNoticeBar::new(
                notice.model,
                retry,
                dismiss,
            )));
        };
        let controller: Arc<dyn VoiceController> = self.voice.clone()?;
        let tiles = surface_tiles(&model.voice, &self.calls.watched_sids(&model.voice));
        let joining = bar.phase == CallPhase::Connecting;
        let sharing = bar.sharing_screen;
        // The floating card plays a watched stream: the surface keeps only its rows.
        let card = self.card_watch(&model, stage_shown, window, cx).is_some();
        let shows = if card {
            shows_surface_beside_card(&tiles, sharing)
        } else {
            shows_surface(&tiles, sharing)
        };
        let mut bar = bar;
        let mut soundboard = self.soundboard_bar(cx);
        if self.has_several() {
            let server = self.call_server(cx);
            // The soundboard is the on-screen server's: a call elsewhere doesn't offer it.
            if server != self.server_id(cx) {
                soundboard = Default::default();
            }
            bar.server = Some(self.server_name(&server, cx));
        }
        let call_bar = CallBar::new(bar, controller.clone()).soundboard(soundboard);
        let mut stack = CallStack::new(call_bar).measure_top(self.calls.slot_top.clone());
        if !joining && shows {
            self.ensure_video_redraw(window, cx);
            let root = cx.entity().downgrade();
            // A row's Watch and the picture's Open both lead to the call view, on that stream in
            // the layout last chosen.
            let open_on = |root: WeakEntity<AppRoot>| -> WatchAct {
                Rc::new(move |sid, window, cx| {
                    root.update(cx, |root, cx| {
                        root.show_call_server(window, cx);
                        root.open_stream_by_track(sid, cx)
                    })
                    .ok();
                })
            };
            let (stop_root, all_root) = (root.clone(), root.clone());
            let (open, share) = (controller.clone(), controller.clone());
            let last = self.calls.surface_demands.clone();
            let demands = controller.clone();
            stack = stack.surface(
                CallSurface::new(
                    tiles,
                    sharing,
                    self.frames.clone(),
                    SurfaceActions {
                        watch: open_on(root.clone()),
                        open_stream: open_on(root),
                        stop_watching: Rc::new(move |sid, _, cx| {
                            stop_root
                                .update(cx, |root, cx| {
                                    let voice = root.call_core(cx).map(|core| core.voice());
                                    if let Some(watch) =
                                        voice.and_then(|voice| Watch::of_track(&voice, sid))
                                    {
                                        root.set_watching(watch, false, cx);
                                    }
                                })
                                .ok();
                        }),
                        stop_sharing: Rc::new(move |_, _| share.toggle_screen_share()),
                        open_call_view: Rc::new(move |_, _| open.open_call_view()),
                        open_watched: Rc::new(move |window, cx| {
                            all_root
                                .update(cx, |root, cx| {
                                    root.show_call_server(window, cx);
                                    root.open_watched_streams(cx)
                                })
                                .ok();
                        }),
                        // With the card up, the card asks (it draws the only picture away from
                        // the stage).
                        demands: Rc::new(move |list: Vec<TileDemand>| {
                            if card {
                                return;
                            }
                            let changed = last.borrow_mut().painted(list);
                            if let Some(list) = changed {
                                demands.set_video_demands(list);
                            }
                        }),
                    },
                )
                .beside_card(card),
            );
            // The stage asks again for its own when it next shows.
            if let Some(stage) = &self.stage {
                stage.update(cx, |stage, _| stage.forget_demands());
            }
        }
        Some(CallSlot::from(stack))
    }

    /// While the surface shows a watched picture, the frame draws again as its frames come in.
    fn ensure_video_redraw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calls.video_redraw.is_some() {
            return;
        }
        let Some(frames) = self.frames.clone() else {
            return;
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let mut seen = frames.generation();
            loop {
                let busy = this
                    .read_with(cx, |root, _| root.calls.surface_wants_video())
                    .unwrap_or(false);
                let poll = if busy {
                    Duration::from_millis(8)
                } else {
                    Duration::from_millis(100)
                };
                cx.background_executor().timer(poll).await;
                let now = cx.background_executor().now();
                let generation = frames.generation();
                let arrived = generation != seen;
                seen = generation;
                // Frames for what the surface asked for: it must draw them, or give them back
                // (the window hidden, or the surface gone from the frame).
                let stalled = this.update_in(cx, |root, window, cx| {
                    let keeper = root.calls.surface_demands.clone();
                    if arrived
                        && root.calls.surface_wants_video()
                        && let Some(shell) = &root.shell
                    {
                        shell.update(cx, |_, cx| cx.notify());
                    }
                    demands::watch(&keeper, arrived, now, window).zip(root.voice.clone())
                });
                match stalled {
                    Err(_) => return,
                    Ok(Some((nothing, voice))) => voice.set_video_demands(nothing),
                    Ok(None) => {}
                }
            }
        });
        self.calls.video_redraw = Some(task);
    }

    /// The notice's Retry: the same room again, muted and deafened as the join or the ended call
    /// had it (a mic the user turned off never comes back on by itself).
    fn retry_voice(
        &mut self,
        retry: RetryJoin,
        of: Option<ServerId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.calls.notice = None;
        // The room is its own server's: there, or nowhere.
        if let Some(of) = of
            && !self.show_server(&of, window, cx)
        {
            return;
        }
        match retry {
            RetryJoin::Channel {
                channel_id,
                options,
            } => self.join_from_card_with(channel_id, options, window, cx),
            RetryJoin::Dm {
                dm_group_id,
                options,
            } => self.start_dm_call_with(dm_group_id, false, Some(options), window, cx),
        }
        cx.notify();
    }

    /// The call bar's room name (and the surface's See all): the call view, the room's route.
    pub(super) fn open_call_view(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core(cx) else {
            return;
        };
        let route = match core.voice().room {
            Some(VoiceRoom::Channel {
                channel_id,
                community_id: Some(community_id),
            }) => Route::Channel {
                community_id,
                channel_id,
            },
            Some(VoiceRoom::Dm { dm_group_id }) => Route::DirectMessage { dm_group_id },
            _ => return,
        };
        self.shell_navigate(route, cx);
    }

    /// The solo panel's Copy link: the web's link to the voice channel the call is in.
    pub(super) fn copy_voice_channel_link(&mut self, cx: &mut Context<Self>) {
        let server_url = self
            .services_of(&self.call_server(cx), cx)
            .and_then(|services| services.backend.server_url());
        let room = self.call_core(cx).and_then(|core| core.voice().room);
        let link = match (server_url, room) {
            (
                Some(server_url),
                Some(VoiceRoom::Channel {
                    channel_id,
                    community_id: Some(community_id),
                }),
            ) => channel_link_url(&server_url, &community_id, &channel_id),
            _ => None,
        };
        let Some(link) = link else {
            log::warn!("no link for the voice channel");
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.toasts().show(ToastRequest::new("Link copied"), cx);
    }

    // ---- The DM stage. ----

    /// A DM in its own call: the stage above the conversation, split as the web's `StageSplit`,
    /// with a handle to drag. `None` when this DM isn't the call.
    pub(super) fn dm_stage_split(
        root: &Entity<AppRoot>,
        dm_id: &str,
        conversation: AnyElement,
        cx: &mut App,
    ) -> Result<AnyElement, AnyElement> {
        let (stage, ratio, drag, live) = {
            let root = root.read(cx);
            let in_this_call = root.core(cx).is_some_and(|core| {
                matches!(
                    core.voice().room,
                    Some(VoiceRoom::Dm { dm_group_id }) if dm_group_id == dm_id
                )
            });
            let Some(stage) = root.stage.clone().filter(|_| in_this_call) else {
                return Err(conversation);
            };
            let ratio = root
                .calls
                .dm_ratio
                .get()
                .or(root.settings.get().dm_stage_ratio)
                .unwrap_or(DM_STAGE_DEFAULT)
                .clamp(DM_STAGE_MIN, DM_STAGE_MAX);
            (
                stage,
                ratio,
                root.calls.dm_drag.clone(),
                root.calls.dm_ratio.clone(),
            )
        };
        let bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
        let measured = bounds.clone();
        let start = drag.clone();
        let (moving, ending) = (drag.clone(), drag);
        let (moved, ended) = (live.clone(), live);
        let saving = root.downgrade();
        let keyed = root.downgrade();
        Ok(div()
            .id("dm-stage-split")
            .test_support()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(
                canvas(move |b, _, _| measured.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .w_full()
                    .h(relative(ratio))
                    .min_h_0()
                    .flex_shrink_0()
                    // Toasts clear the composer at the pane's foot, not the stage's bar.
                    .child(semaphore_ui::kit::WithoutToastAnchor::new(stage)),
            )
            .child(
                SplitHandle::new(
                    "dm-stage-handle",
                    "Resize the call",
                    "The call",
                    ratio,
                    (DM_STAGE_MIN, DM_STAGE_MAX),
                )
                .on_drag_start(move |_, _| {
                    if let Some(b) = bounds.get() {
                        start.set(Some((f32::from(b.top()), f32::from(b.size.height))));
                    }
                })
                .on_change(move |ratio, _, cx| {
                    keyed
                        .update(cx, |root, cx| root.key_dm_stage_ratio(ratio, cx))
                        .ok();
                }),
            )
            .child(div().flex_1().min_h_0().child(conversation))
            .on_mouse_move(move |event, window, _| {
                if let Some((top, height)) = moving.get()
                    && height > 0.
                {
                    let ratio = ((f32::from(event.position.y) - top) / height)
                        .clamp(DM_STAGE_MIN, DM_STAGE_MAX);
                    moved.set(Some(ratio));
                    window.refresh();
                }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                if ending.take().is_some()
                    && let Some(ratio) = ended.take()
                {
                    saving
                        .update(cx, |root, cx| {
                            root.update_settings(cx, |settings| {
                                settings.dm_stage_ratio = Some(ratio)
                            });
                            cx.notify();
                        })
                        .ok();
                }
            })
            .into_any_element())
    }

    /// The divider moved by a key, which repeats while held: the write waits until it settles.
    fn key_dm_stage_ratio(&mut self, ratio: f32, cx: &mut Context<Self>) {
        self.settings
            .update_unsaved(|settings| settings.dm_stage_ratio = Some(ratio));
        self.save_settings_soon(cx);
        cx.notify();
    }

    // ---- The bars' numbers. ----

    /// Core keeps no timer: nothing says when my timeout's time passes, so the call is drawn
    /// again then.
    pub(super) fn keep_call_timeout(&mut self, cx: &mut Context<Self>) {
        let Some(until) = self
            .call_core(cx)
            .and_then(|core| core.voice_timed_out_until_ms())
        else {
            self.calls.timeout = None;
            return;
        };
        if self
            .calls
            .timeout
            .as_ref()
            .is_some_and(|(at, _)| *at == until)
        {
            return;
        }
        let left = u64::try_from(until)
            .unwrap_or(0)
            .saturating_sub(self.config.clock.now_ms());
        let delay = Duration::from_millis(left).max(RETRY_EARLY);
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| {
                this.calls.timeout = None;
                this.refresh_stage(cx);
            })
            .ok();
        });
        self.calls.timeout = Some((until, task));
    }

    /// In a call (joining, connected or rejoining): one task measures every `STATS_REFRESH`, and
    /// asks the engine only while connected. It goes when the call does (leave, end, sign-out),
    /// so an idle app has no timer; a rejoin keeps it.
    pub(super) fn keep_stats_polled(&mut self, in_call: bool, cx: &mut Context<Self>) {
        if !in_call {
            // Dropping the task cancels it.
            self.calls.stats_poll = None;
            return;
        }
        if self.calls.stats_poll.is_some() {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            loop {
                let core = this
                    .update(cx, |this, cx| this.call_core(cx))
                    .ok()
                    .flatten();
                let Some(core) = core else {
                    return;
                };
                // Joining or rejoining: nothing to measure yet, and the bars show no numbers.
                if measures_stats(core.voice().status) {
                    // On the core's runtime, as the panel's; `ViewKey::VoiceDiagnostics`
                    // redraws the bars when the numbers are in.
                    let refreshed = this
                        .update(cx, |this, cx| {
                            this.fire_and_report(
                                Box::pin(async move {
                                    core.refresh_voice_diagnostics().await;
                                    Ok(())
                                }),
                                cx,
                            )
                        })
                        .ok();
                    if let Some(refreshed) = refreshed {
                        let _ = refreshed.await;
                    }
                }
                cx.background_executor().timer(STATS_REFRESH).await;
            }
        });
        self.calls.stats_poll = Some(task);
    }

    // ---- The debug panel. ----

    pub(super) fn toggle_voice_debug(&mut self, cx: &mut Context<Self>) {
        if self.calls.debug.take().is_some() {
            cx.notify();
            return;
        }
        if !matches!(
            self.call_core(cx).map(|core| core.session()),
            Some(SessionState::SignedIn { .. })
        ) {
            return;
        }
        // While it's open: fresh stats every second.
        let task = cx.spawn(async move |this, cx| {
            loop {
                let core = this
                    .update(cx, |this, cx| this.call_core(cx))
                    .ok()
                    .flatten();
                let Some(core) = core else {
                    return;
                };
                let refreshed = this
                    .update(cx, |this, cx| {
                        this.fire_and_report(
                            Box::pin(async move {
                                core.refresh_voice_diagnostics().await;
                                Ok(())
                            }),
                            cx,
                        )
                    })
                    .ok();
                if let Some(refreshed) = refreshed {
                    let _ = refreshed.await;
                }
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
                cx.background_executor().timer(DEBUG_REFRESH).await;
            }
        });
        self.calls.debug = Some(task);
        cx.notify();
    }

    pub fn voice_debug_open(&self) -> bool {
        self.calls.debug.is_some()
    }

    fn debug_panel(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(core) = self.call_core(cx) else {
            return div().into_any_element();
        };
        let diagnostics = core.voice_diagnostics();
        let voice = core.voice();
        let (refresh, copy, close) = (core.clone(), core, cx.entity().downgrade());
        let exec = self.services(cx).map(|services| services.exec.clone());
        div()
            .absolute()
            .inset_0()
            .child(voice_debug_panel(
                &diagnostics,
                &voice,
                narrow,
                DebugActions {
                    on_refresh: Rc::new(move |_, _| {
                        if let Some(exec) = &exec {
                            let core = refresh.clone();
                            exec.fire(async move { core.refresh_voice_diagnostics().await });
                        }
                    }),
                    on_copy: Rc::new(move |_, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            copy.voice_diagnostics_report(),
                        ));
                    }),
                    on_close: Rc::new(move |_, cx| {
                        close
                            .update(cx, |root, cx| {
                                root.calls.debug = None;
                                cx.notify();
                            })
                            .ok();
                    }),
                },
                cx,
            ))
            .into_any_element()
    }

    /// The rig's view of the sounds: how often core asked for `cue`, and whether the ring loops.
    pub fn cue_played(&self, cue: semaphore_core::model::SoundCue) -> usize {
        self.inbox.sounds().map_or(0, |sounds| sounds.played(cue))
    }

    pub fn ringing(&self) -> bool {
        self.inbox.sounds().is_some_and(|sounds| sounds.ringing())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use semaphore_core::model::{
        ChannelKind, LocalMediaView, ParticipantView, UserView, VideoTrackView, VoiceEndReason,
        VoiceEnded, VoiceView,
    };
    use std::prelude::rust_2024::test;

    fn failure(class: JoinFailureClass, at_ms: u64) -> JoinFailure {
        JoinFailure {
            class,
            message: String::new(),
            duration_ms: 0,
            at_ms,
        }
    }

    /// A failure core recorded since the join began is this join's; an older one, or none, isn't.
    #[test]
    fn a_join_failure_is_the_one_recorded_since_the_join_began() {
        let old = failure(JoinFailureClass::Permission, 100);
        let new = failure(JoinFailureClass::MediaUnreachable, 200);
        assert_eq!(class_since(None, None), None);
        assert_eq!(
            class_since(Some(&new), None),
            Some(JoinFailureClass::MediaUnreachable)
        );
        assert_eq!(
            class_since(Some(&new), Some(100)),
            Some(JoinFailureClass::MediaUnreachable)
        );
        // Nothing new: the earlier join's failure is not this one's.
        assert_eq!(class_since(Some(&old), Some(100)), None);
    }

    /// A DM join that failed says why, and Retry follows the class.
    #[test]
    fn a_failed_dm_join_keeps_the_class_it_failed_with() {
        let mut calls = Calls::default();
        calls.dm_join_failed(
            "dm-1".into(),
            JoinFailureClass::Permission,
            VoiceJoinOptions::default(),
        );
        let notice = calls.notice.expect("a notice");
        assert_eq!(notice.model.title, "You can't join this voice channel");
        assert!(!notice.model.retry);
    }

    #[test]
    fn the_menu_takes_the_targets_permissions_and_a_running_timeout() {
        use semaphore_core::model::ModerationTargetView;
        let now = 1_000_000;
        let target = ModerationTargetView {
            can_timeout: true,
            can_remove_timeout: true,
            can_ban: false,
            timed_out_until_ms: Some(now + 30_000),
            ..Default::default()
        };
        let running = voice_menu_moderation(&target, now);
        assert!(running.can_timeout && running.can_remove_timeout && !running.can_ban);
        assert!(running.timed_out);
        // A 60-second timeout two minutes on: over, though the status says otherwise.
        let expired = ModerationTargetView {
            timed_out_until_ms: Some(now - 60_000),
            ..target.clone()
        };
        assert!(!voice_menu_moderation(&expired, now).timed_out);
        let none = ModerationTargetView {
            timed_out_until_ms: None,
            ..target
        };
        assert!(!voice_menu_moderation(&none, now).timed_out);
    }

    #[test]
    fn a_rejoin_keeps_the_stats_poll_and_measures_only_while_connected() {
        let view = |status: VoiceStatus, room: bool| VoiceView {
            status,
            room: room.then(channel_room),
            local: LocalMediaView {
                may_speak: status == VoiceStatus::Connected,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        };
        // Connected, then a resume (Reconnecting), then Connected again: one task throughout,
        // asking the engine only while connected.
        for (status, measures) in [
            (VoiceStatus::Connected, true),
            (VoiceStatus::Reconnecting, false),
            (VoiceStatus::Connected, true),
        ] {
            assert!(
                polls_stats(&view(status, true)),
                "{status:?} keeps the poll"
            );
            assert_eq!(measures_stats(status), measures, "{status:?}");
        }
        assert!(polls_stats(&view(VoiceStatus::Connecting, true)));
        // Left or ended: the task goes.
        assert!(!polls_stats(&view(VoiceStatus::Disconnected, false)));
        assert!(!polls_stats(&view(VoiceStatus::Disconnected, true)));
        assert!(!polls_stats(&view(VoiceStatus::Connected, false)));
    }

    fn channel_room() -> VoiceRoom {
        VoiceRoom::Channel {
            channel_id: "vc".into(),
            community_id: None,
        }
    }

    fn track(sid: &str) -> VideoTrackView {
        VideoTrackView {
            track_sid: sid.into(),
            width: 640,
            height: 480,
        }
    }

    fn person(id: &str, camera: Option<&str>, screen: Option<&str>) -> ParticipantView {
        ParticipantView {
            identity: id.into(),
            user: UserView {
                id: id.into(),
                username: id.into(),
                ..UserView::default()
            },
            camera: camera.map(track),
            screen_share: screen.map(track),
            ..ParticipantView::default()
        }
    }

    fn ended(options: VoiceJoinOptions) -> VoiceEnded {
        VoiceEnded {
            room: channel_room(),
            reason: VoiceEndReason::ReconnectFailed,
            while_reconnecting: true,
            error: None,
            options,
        }
    }

    /// "Join muted" failed: Retry starts the call muted, not with the mic open.
    #[test]
    fn retry_after_a_failed_muted_join_joins_muted() {
        let options = VoiceJoinOptions {
            muted: true,
            deafened: false,
            room_muted: false,
        };
        let notice = SlotNotice::join_failed(channel_room(), JoinFailureClass::Unknown, options);
        assert_eq!(
            notice.retry(),
            Some(RetryJoin::Channel {
                channel_id: "vc".into(),
                options,
            })
        );
    }

    /// Muted in a call that ended: Retry rejoins muted.
    #[test]
    fn retry_after_a_muted_call_ends_joins_muted() {
        let options = VoiceJoinOptions {
            muted: true,
            deafened: false,
            room_muted: false,
        };
        let mut calls = Calls::default();
        calls.on_voice(&VoiceView {
            ended: Some(ended(options)),
            ..VoiceView::default()
        });
        assert_eq!(
            calls.notice.and_then(|notice| notice.retry()),
            Some(RetryJoin::Channel {
                channel_id: "vc".into(),
                options,
            })
        );
    }

    /// A DM join that fails says so with Retry, as a channel's does.
    #[test]
    fn a_failed_dm_join_shows_the_retry_notice() {
        let mut calls = Calls::default();
        calls.dm_join_failed(
            "dm-1".into(),
            JoinFailureClass::Unknown,
            VoiceJoinOptions::default(),
        );
        let notice = calls.notice.expect("a notice");
        assert!(notice.model.retry);
        assert_eq!(
            notice.retry(),
            Some(RetryJoin::Dm {
                dm_group_id: "dm-1".into(),
                options: VoiceJoinOptions::default(),
            })
        );
    }

    /// Core hears the watched streams once per change, Stop watching included: nothing is received
    /// but what's watched.
    #[test]
    fn core_gets_the_watched_streams_once_per_change() {
        use semaphore_core::model::{WatchKind, WatchedStream};
        let mut calls = Calls::default();
        assert_eq!(calls.watched_to_send(), Some(vec![]), "the first is sent");
        assert_eq!(calls.watched_to_send(), None);
        calls.watch(cam("a"), 0);
        assert_eq!(
            calls.watched_to_send(),
            Some(vec![WatchedStream {
                identity: "a".into(),
                kind: WatchKind::Camera,
            }])
        );
        assert_eq!(calls.watched_to_send(), None, "no change, nothing sent");
        calls.unwatch(&cam("a"));
        assert_eq!(
            calls.watched_to_send(),
            Some(vec![]),
            "Stop watching is sent"
        );
    }

    /// Watch adds and counts frames from there; Stop watching and a leave clear the set.
    #[test]
    fn watch_adds_and_stop_watching_and_a_leave_clear_the_watched_set() {
        let mut calls = Calls::default();
        calls.watch(cam("a"), 4);
        calls.watch(cam("b"), 9);
        assert_eq!(
            calls.watched.iter().cloned().collect::<Vec<_>>(),
            [cam("a"), cam("b")]
        );
        assert_eq!(calls.watch_generation, 9);
        calls.unwatch(&cam("a"));
        assert_eq!(calls.watched.len(), 1, "the call view stops one");
        calls.unwatch(&cam("b"));
        assert!(calls.watched.is_empty());
        calls.watch(cam("a"), 1);
        calls.on_voice(&VoiceView::default());
        assert!(calls.watched.is_empty(), "a leave forgets every picture");
        assert!(calls.surface_demands.borrow().sent().is_none());
    }

    /// The surface's Watch and picture: the track is the person's stream, watched once (a
    /// second open doesn't restart its generation), and a track that went opens nothing.
    #[test]
    fn opening_a_track_watches_its_stream_once() {
        let mut calls = Calls::default();
        let voice = connected(vec![
            person("pri", Some("cam-p"), None),
            person("ben", Some("cam-b"), Some("scr-b")),
        ]);
        assert_eq!(
            calls.open(&voice, "scr-b", 5),
            Some(Watch::new("ben", semaphore_ui::voice::StreamKind::Screen))
        );
        assert_eq!(calls.open(&voice, "cam-p", 9), Some(cam("pri")));
        assert_eq!(calls.watch_generation, 9);
        assert_eq!(calls.open(&voice, "cam-p", 12), Some(cam("pri")));
        assert_eq!(calls.watch_generation, 9, "already watched: no new Watch");
        assert_eq!(calls.open(&voice, "gone", 20), None);
        assert_eq!(calls.watched.len(), 2);
    }

    /// The surface's redraw loop runs fast only while the surface asks for video: never for a
    /// watch set alone (a phone's rows, or the call view drawing its own).
    #[test]
    fn the_surface_wants_video_only_while_it_asks_for_some() {
        let mut calls = Calls::default();
        calls.watch(cam("pri"), 0);
        assert!(!calls.surface_wants_video(), "watched, nothing asked yet");
        calls.surface_demands.borrow_mut().painted(Vec::new());
        assert!(
            !calls.surface_wants_video(),
            "a phone's surface asks for none"
        );
        calls.surface_demands.borrow_mut().painted(vec![TileDemand {
            track_sid: "cam".into(),
            width_px: 288,
            height_px: 162,
            focused: false,
        }]);
        assert!(calls.surface_wants_video());
        calls.surface_demands.borrow_mut().forget();
        assert!(!calls.surface_wants_video(), "the call view took over");
    }

    fn cam(identity: &str) -> Watch {
        Watch::new(identity, semaphore_ui::voice::StreamKind::Camera)
    }

    fn connected(participants: Vec<ParticipantView>) -> VoiceView {
        VoiceView {
            room: Some(channel_room()),
            status: VoiceStatus::Connected,
            participants,
            local: LocalMediaView {
                may_speak: true,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        }
    }

    /// A stream that stops stops being watched, so nothing is received for it; a full rejoin
    /// (Reconnecting, then a connected view listing nobody, then people before their tracks)
    /// keeps every watch.
    #[test]
    fn a_voice_change_drops_the_streams_that_stopped_and_a_rejoin_keeps_them() {
        let mut calls = Calls::default();
        calls.on_voice(&connected(vec![
            person("pri", Some("cam"), None),
            person("ben", Some("cam-b"), None),
        ]));
        calls.watch(cam("pri"), 0);
        calls.watch(cam("ben"), 0);
        for view in [
            VoiceView {
                room: Some(channel_room()),
                status: VoiceStatus::Reconnecting,
                ..VoiceView::default()
            },
            connected(vec![]),
            connected(vec![person("pri", None, None), person("ben", None, None)]),
            connected(vec![
                person("pri", Some("cam-2"), None),
                person("ben", Some("cam-b2"), None),
            ]),
        ] {
            calls.on_voice(&view);
        }
        assert_eq!(calls.watched.len(), 2, "the rejoin kept them");
        calls.on_voice(&connected(vec![
            person("pri", Some("cam-2"), None),
            person("ben", None, None),
        ]));
        assert_eq!(
            calls.watched.iter().cloned().collect::<Vec<_>>(),
            [cam("pri")],
            "ben turned his camera off"
        );
    }

    /// Core's `join_room` moves straight from room A to room B: nothing watched in A carries over,
    /// even for someone who came along.
    #[test]
    fn moving_to_another_room_forgets_the_watches() {
        let mut calls = Calls::default();
        calls.on_voice(&connected(vec![person("pri", Some("cam"), None)]));
        calls.watch(cam("pri"), 0);
        calls.on_voice(&VoiceView {
            room: Some(VoiceRoom::Dm {
                dm_group_id: "dm-1".into(),
            }),
            status: VoiceStatus::Connected,
            participants: vec![person("pri", Some("cam-in-b"), None)],
            local: LocalMediaView {
                may_speak: true,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        });
        assert!(calls.watched.is_empty());
    }

    /// The surface is handed watched flags for exactly the watched tracks: its demands are those
    /// tiles and no others.
    #[test]
    fn demands_cover_the_watched_tiles_only() {
        let mut calls = Calls::default();
        calls.watch(cam("pri"), 0);
        let voice = VoiceView {
            room: Some(channel_room()),
            participants: vec![person("pri", Some("cam"), Some("screen"))],
            ..VoiceView::default()
        };
        let tiles = surface_tiles(&voice, &calls.watched_sids(&voice));
        let demanded: Vec<&str> = tiles
            .iter()
            .filter(|tile| tile.watched)
            .map(|tile| tile.id.as_str())
            .collect();
        assert_eq!(demanded, ["cam"], "the screen is offered, not received");
    }

    fn voice_row(id: &str, users: Vec<UserView>) -> ChannelRow {
        ChannelRow {
            id: id.into(),
            community_id: "c1".into(),
            name: id.into(),
            kind: ChannelKind::Voice,
            is_private: false,
            position: 0,
            unread_count: 0,
            mention_count: 0,
            voice_users: users,
            voice_deafened: Vec::new(),
            voice_server_muted: Vec::new(),
            voice_replays: Vec::new(),
            slowmode_seconds: 0,
            voice_bitrate_kbps: None,
            permissions: None,
            preset: Default::default(),
        }
    }

    fn room_user(id: &str) -> UserView {
        UserView {
            id: id.into(),
            username: id.into(),
            ..UserView::default()
        }
    }

    fn menu_room() -> MenuRoom {
        MenuRoom {
            community_id: "c1".into(),
            channel_id: "squad".into(),
        }
    }

    /// Someone in another room: their row's volume, no server mute and no share slider; own row
    /// offers nothing beyond View Profile.
    #[test]
    fn another_rooms_menu_has_no_server_mute_or_share_volume() {
        let room = menu_room();
        let channels = vec![voice_row("squad", vec![room_user("pri")])];
        let volumes = BTreeMap::from([("pri".to_string(), 55)]);
        let voice = VoiceView::default();
        let listed = room_menu_participant(&room, "pri", &voice, &channels, Some("me"), &volumes)
            .expect("listed in the room");
        assert_eq!(listed.identity, "pri");
        assert_eq!(listed.volume_percent, 55);
        assert!(!listed.is_self);
        let caps = room_menu_caps(
            false,
            VoiceModerationCaps {
                can_server_mute: true,
                can_kick: true,
            },
        );
        assert!(!caps.can_server_mute, "server mute acts on your call only");
        let moderation = VoiceMenuModeration {
            can_timeout: true,
            can_ban: true,
            can_kick: true,
            ..VoiceMenuModeration::default()
        };
        let model = menu_model(listed, caps, moderation, true);
        assert!(!model.shows_server_mute());
        assert!(!model.shows_screen_share_volume());
        assert!(model.shows_kick());
        assert!(model.shows_timeout());
        assert!(model.shows_ban());
        let unsaved = room_menu_participant(
            &room,
            "pri",
            &voice,
            &channels,
            Some("me"),
            &BTreeMap::new(),
        )
        .expect("listed");
        assert_eq!(unsaved.volume_percent, 100);
        let own = room_menu_participant(&room, "pri", &voice, &channels, Some("pri"), &volumes)
            .expect("own row");
        assert!(own.is_self);
        let own = menu_model(
            own,
            VoiceModerationCaps {
                can_server_mute: true,
                can_kick: true,
            },
            moderation,
            true,
        );
        assert!(!own.shows_server_mute() && !own.shows_kick());
        assert!(!own.shows_timeout() && !own.shows_ban());
        assert!(!own.shows_screen_share_volume());
    }

    /// Joining that room switches the menu to the call participant (matched by user id), with the
    /// live share slider and server mute back.
    #[test]
    fn joining_the_rooms_call_switches_the_menu_to_the_call_source() {
        let room = menu_room();
        let channels = vec![voice_row("squad", vec![room_user("pri")])];
        let voice = VoiceView {
            status: VoiceStatus::Connected,
            channel_id: Some("squad".into()),
            room: Some(VoiceRoom::Channel {
                channel_id: "squad".into(),
                community_id: Some("c1".into()),
            }),
            participants: vec![ParticipantView {
                identity: "track-id".into(),
                user: room_user("pri"),
                screen_share_audio: true,
                volume_percent: 80,
                ..ParticipantView::default()
            }],
            local: LocalMediaView {
                may_speak: true,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        };
        let participant = room_menu_participant(
            &room,
            "pri",
            &voice,
            &channels,
            Some("me"),
            &BTreeMap::from([("pri".to_string(), 20)]),
        )
        .expect("in the call");
        assert_eq!(
            participant.volume_percent, 80,
            "the call's volume, not the saved one"
        );
        assert!(participant.screen_share_audio);
        let caps = room_menu_caps(
            true,
            VoiceModerationCaps {
                can_server_mute: true,
                can_kick: false,
            },
        );
        let model = menu_model(participant, caps, VoiceMenuModeration::default(), true);
        assert!(model.shows_server_mute());
        assert!(model.shows_screen_share_volume());
    }

    /// Moderation and the profile take the room's community, and the menu closes when they leave
    /// the room (or your call, while you are in it).
    #[test]
    fn a_rooms_menu_uses_that_community_and_closes_when_they_leave() {
        let room = MenuRoom {
            community_id: "c-room".into(),
            channel_id: "squad".into(),
        };
        let mut channels = vec![voice_row("squad", vec![room_user("pri")])];
        let voice = VoiceView::default();
        assert!(
            room_menu_participant(
                &room,
                "pri",
                &voice,
                &channels,
                Some("me"),
                &BTreeMap::new()
            )
            .is_some()
        );
        assert_eq!(
            menu_community(Some(&room), Some("c-call".into())),
            Some("c-room".into()),
            "the room's own community, not the call's"
        );
        assert_eq!(
            menu_community(None, Some("c-call".into())),
            Some("c-call".into())
        );
        assert_eq!(menu_community(Some(&room), None), Some("c-room".into()));
        channels[0].voice_users.clear();
        assert!(
            room_menu_participant(
                &room,
                "pri",
                &voice,
                &channels,
                Some("me"),
                &BTreeMap::new()
            )
            .is_none(),
            "closed once they leave the room"
        );
        // In your own room the call's participants are the source: gone from the call is closed.
        let connected = VoiceView {
            status: VoiceStatus::Connected,
            room: Some(VoiceRoom::Channel {
                channel_id: "squad".into(),
                community_id: Some("c-room".into()),
            }),
            local: LocalMediaView {
                may_speak: true,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        };
        assert!(
            room_menu_participant(
                &room,
                "pri",
                &connected,
                &channels,
                Some("me"),
                &BTreeMap::new()
            )
            .is_none(),
            "closed once they leave your call"
        );
    }

    #[gpui_kit::test]
    fn a_held_key_on_the_dm_divider_writes_once_when_it_settles(cx: &mut gpui_kit::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("semaphore-split-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rig = crate::root::inbox::tests::app_rig(cx, false);
        rig.root.update(cx, |root, cx| {
            root.settings = crate::settings::SettingsStore::load(&dir);
            for ratio in [0.45, 0.4, 0.35] {
                root.key_dm_stage_ratio(ratio, cx);
            }
        });
        let saved = || {
            crate::settings::SettingsStore::load(&dir)
                .get()
                .dm_stage_ratio
        };
        assert_eq!(saved(), None, "nothing written while the key repeats");
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.run_until_parked();
        assert_eq!(saved(), Some(0.35));
        std::fs::remove_dir_all(&dir).ok();
    }
}

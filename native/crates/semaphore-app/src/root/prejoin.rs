//! WP: a voice channel's pre-join in the app: a voice channel you aren't in shows `PreJoinPanel`
//! (fed from `Core::voice_prejoin`, its Join running `Core::join_voice_with`) instead of the plain
//! "Join voice" button. (Seen-by's half is `conversation/seen.rs`.)
//!
//! Hub file from the UI freeze: `root.rs` calls the functions below once each (core events,
//! navigation, the route's content, overlays, and the not-joined voice channel's content below), and nothing else in the app does; WP
//! fills them. Copy the shape of `root/community.rs` (W5-app): one state struct here, feeds that
//! read core when they run, continuations that hold a ticket.
//!
//! - **A voice channel reached by navigation doesn't join it.** A deep link, the keyboard, Home's
//!   voice section and the like go to `Route::Channel`; `prejoin_navigated` builds the panel for
//!   it once core knows the channel is a voice one.
//! - **A press on a voice room's row joins it and opens it** (`join_from_card`, then the row's
//!   navigation), so the call view shows rather than the pre-join. A room you're in, or may not
//!   join, only opens. A failed join says so with the voice notice in the call slot (B11).
//! - **The call you're in shows the stage**, as before: `root.rs` checks that before asking here.
//! - **Feeds**: the panel reads `Core::voice_prejoin` on navigation and on `ViewChanged { Voice }`
//!   (presence, my mute) and `ViewChanged { Channels }` of its community (names, capabilities).
//! - **A failed join** resets core's voice to nothing, so the bar and stage go and the panel shows
//!   again; a snackbar at the top says why (the voice bar is at the bottom, so it never covers it).
//! - **The call bar shows a call elsewhere**: the frame's call slot keeps Mute, Deafen and Leave
//!   reachable while the pre-join is on screen.

use super::AppRoot;
use super::account::ProfileFrom;
use super::calls::{join_failure_class, join_failure_mark};
use super::server_root::ServerRoot;
use gpui_kit::*;
use semaphore_core::CoreEvent;
use semaphore_core::model::{
    ChannelKind, ChannelRow, JoinFailureClass, ViewKey, VoiceJoinOptions, VoiceRoom, VoiceStatus,
};
use semaphore_core::platform::CoreError;
use semaphore_ui::kit::{Variant, text};
use semaphore_ui::messages::MediaSource;
use semaphore_ui::nav::Route;
use semaphore_ui::theme::SemTheme;
use semaphore_ui::voice::prejoin::{PreJoinEvent, PreJoinMarks, PreJoinPanel};
use std::rc::Rc;

/// WP's state for one server: what it has on screen. Gone with the session, but for `joins`.
#[derive(Default)]
pub struct PreJoinArea {
    /// The panel for the voice channel the route shows.
    shown: Option<Shown>,
    /// A channel route whose channel core doesn't know yet, or whose panel waits for a window:
    /// its community and channel.
    pending: Option<(String, String)>,
    /// Counts the joins pressed here: only the latest one's failure is shown.
    pub(super) joins: u64,
}

struct Shown {
    community_id: String,
    channel_id: String,
    panel: Entity<PreJoinPanel>,
    /// The app's: a Join reaches the microphone in the same turn.
    _subscription: Option<Subscription>,
}

/// The room a failed join was for, for the voice notice's Retry.
fn room_of(channel_id: &str, community_id: Option<String>) -> VoiceRoom {
    VoiceRoom::Channel {
        channel_id: channel_id.to_owned(),
        community_id,
    }
}

/// What core says when the user left (or moved on) while the join ran: nobody's failure.
pub(super) fn was_left(error: &CoreError) -> bool {
    matches!(error, CoreError::Failed { message } if message == "the call was left while joining")
}

impl PreJoinArea {
    /// The community and channel of the panel on screen.
    pub(super) fn room(&self) -> Option<(String, String)> {
        let shown = self.shown.as_ref()?;
        Some((shown.community_id.clone(), shown.channel_id.clone()))
    }
}

impl ServerRoot {
    /// Signed out: no panel of this session stays. The joins go on counting, so one still on its
    /// way stays told apart.
    pub(super) fn drop_prejoin(&mut self) {
        self.prejoin.shown = None;
        self.prejoin.pending = None;
    }

    /// Whether the app is to build the pending panel again: its community's channels came in.
    fn prejoin_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) -> bool {
        let CoreEvent::ViewChanged { view } = event else {
            return false;
        };
        let mut build = false;
        match view {
            ViewKey::Voice => self.prejoin_feed(cx),
            ViewKey::Channels { community_id } => {
                build = self
                    .prejoin
                    .pending
                    .as_ref()
                    .is_some_and(|(community, _)| community == community_id);
                if self
                    .prejoin
                    .shown
                    .as_ref()
                    .is_some_and(|shown| shown.community_id == *community_id)
                {
                    self.prejoin_feed(cx);
                }
            }
            _ => {}
        }
        build
    }

    /// The content for a voice channel this user isn't in; `None` keeps the plain "Join voice".
    pub(super) fn prejoin_voice_channel(
        &self,
        channel: &ChannelRow,
        cx: &App,
    ) -> Option<AnyElement> {
        if let Some(shown) = &self.prejoin.shown
            && shown.channel_id == channel.id
        {
            return Some(shown.panel.clone().into_any_element());
        }
        // Known to be a voice channel now, its panel built after this frame: the main area's
        // neutral "Loading" until then, so the old button never flashes.
        if self
            .prejoin
            .pending
            .as_ref()
            .is_some_and(|(_, id)| *id == channel.id)
        {
            let sem = cx.sem();
            return Some(
                div()
                    .id("voice-prejoin-pending")
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .text_color(sem.role.text_secondary)
                    .child(text(Variant::H5, "Loading"))
                    .into_any_element(),
            );
        }
        None
    }

    /// The pending route's panel, if core knows its channel: built for a voice channel, given up
    /// for any other kind. A panel just made is returned, for the app to listen to.
    pub(super) fn prejoin_build(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<PreJoinPanel>> {
        let (Some(core), Some((community_id, channel_id))) =
            (self.core(), self.prejoin.pending.clone())
        else {
            return None;
        };
        let Some(channel) = core
            .channels(community_id.clone())
            .into_iter()
            .find(|channel| channel.id == channel_id)
        else {
            // Not loaded yet: `ViewChanged { Channels }` builds it.
            self.prejoin.shown = None;
            return None;
        };
        self.prejoin.pending = None;
        if channel.kind != ChannelKind::Voice {
            self.prejoin.shown = None;
            return None;
        }
        let mut made = None;
        if self
            .prejoin
            .shown
            .as_ref()
            .is_none_or(|shown| shown.channel_id != channel_id)
        {
            let time = self.time;
            let media = self.media.clone();
            let panel = cx.new(|cx| {
                let mut panel = PreJoinPanel::new(window, cx);
                panel.set_time(time, cx);
                if let Some(media) = media {
                    panel.set_media(media as Rc<dyn MediaSource>, cx);
                }
                panel
            });
            made = Some(panel.clone());
            self.prejoin.shown = Some(Shown {
                community_id,
                channel_id,
                panel,
                _subscription: None,
            });
        }
        self.prejoin_feed(cx);
        cx.notify();
        made
    }

    /// Keeps the app's subscription with the panel it listens to.
    pub(super) fn prejoin_listening(&mut self, subscription: Subscription) {
        if let Some(shown) = &mut self.prejoin.shown {
            shown._subscription = Some(subscription);
        }
    }

    fn prejoin_feed(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(shown)) = (self.core(), &self.prejoin.shown) else {
            return;
        };
        // In this channel's call the stage shows, not the panel: no reads on every voice change.
        if core.voice().channel_id.as_deref() == Some(shown.channel_id.as_str()) {
            return;
        }
        let view = core.voice_prejoin(shown.community_id.clone(), shown.channel_id.clone());
        let marks = core
            .channels(shown.community_id.clone())
            .into_iter()
            .find(|row| row.id == shown.channel_id)
            .map(|row| PreJoinMarks {
                deafened: row.voice_deafened,
                server_muted: row.voice_server_muted,
            })
            .unwrap_or_default();
        shown.panel.update(cx, |panel, cx| {
            panel.set_marks(marks, cx);
            panel.set_view(view, cx);
        });
    }
}

impl AppRoot {
    pub(super) fn prejoin_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        let build = self
            .server_root
            .update(cx, |server, cx| server.prejoin_on_core(event, cx));
        if build {
            self.prejoin_build_later(cx);
        }
    }

    pub(super) fn prejoin_navigated(
        &mut self,
        route: &Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match route {
            Route::Channel {
                community_id,
                channel_id,
            } => {
                let pending = (community_id.clone(), channel_id.clone());
                self.server_root
                    .update(cx, |server, _| server.prejoin.pending = Some(pending));
                self.prejoin_build(window, cx);
            }
            _ => self
                .server_root
                .update(cx, |server, _| server.drop_prejoin()),
        }
    }

    /// The voice notice (a failed join's, or why a call ended), for the rig.
    pub fn prejoin_notice(&self, _: &App) -> Option<String> {
        self.voice_notice()
    }

    fn prejoin_build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let made = self
            .server_root
            .update(cx, |server, cx| server.prejoin_build(window, cx));
        if let Some(panel) = made {
            let subscription = cx.subscribe_in(&panel, window, Self::on_prejoin_event);
            self.server_root
                .update(cx, |server, _| server.prejoin_listening(subscription));
            cx.notify();
        }
    }

    /// `prejoin_build` with a window, after the event being handled.
    fn prejoin_build_later(&self, cx: &mut Context<Self>) {
        let (handle, root) = (self.window, cx.entity().downgrade());
        cx.defer(move |cx| {
            handle
                .update(cx, |_, window, cx| {
                    root.update(cx, |root, cx| root.prejoin_build(window, cx))
                        .ok();
                })
                .ok();
        });
    }

    fn on_prejoin_event(
        &mut self,
        _: &Entity<PreJoinPanel>,
        event: &PreJoinEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PreJoinEvent::Join(options) => self.prejoin_join(*options, window, cx),
            PreJoinEvent::Retry => {
                if let Some(core) = self.core(cx) {
                    core.retry_failed();
                }
                self.server_root
                    .update(cx, |server, cx| server.prejoin_feed(cx));
            }
            PreJoinEvent::OpenProfile { user_id } => {
                self.open_profile(user_id.clone(), ProfileFrom::Here, window, cx)
            }
        }
    }

    fn prejoin_join(
        &mut self,
        options: semaphore_core::model::VoiceJoinOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.server_root.read(cx).prejoin.room();
        let (Some(services), Some((community_id, channel_id))) = (self.services(cx), shown) else {
            return;
        };
        let (core, exec) = (services.core.clone(), services.exec.clone());
        let options = self.keeping_mute(options, &core, cx);
        let held = self.held_mute(&core, cx);
        let failed = room_of(&channel_id, Some(community_id.clone()));
        if let Some(channel) = core
            .channels(community_id)
            .into_iter()
            .find(|channel| channel.id == channel_id)
        {
            self.voice_channel_name = channel.name;
        }
        self.prepare_join(cx);
        let join = self.next_join(cx);
        let joining = core.clone();
        let mark = join_failure_mark(&core);
        self.run_for_server(
            &exec,
            window,
            cx,
            async move {
                if let Some((muted, deafened)) = held {
                    crate::voice::take_over_mute(&joining, muted, deafened).await;
                }
                joining.join_voice_with(channel_id, options).await
            },
            move |this, result, _, cx| {
                let Err(error) = result else {
                    return;
                };
                log::warn!("joining voice: {error}");
                // Another join since, a leave, or a call that's up anyway: not this one's to say.
                let idle = this
                    .core(cx)
                    .is_none_or(|core| core.voice().status == VoiceStatus::Disconnected);
                if this.joins(cx) != join || was_left(&error) || !idle {
                    return;
                }
                this.prejoin_fail(failed.clone(), options, mark, cx);
            },
        );
        cx.notify();
    }

    /// A voice room row's press (the Lounge's left island), for a room you aren't in: joins the
    /// room; the row then navigates to it. A failure is the pre-join Join's toast.
    pub(crate) fn join_from_card(
        &mut self,
        channel_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = self
            .core(cx)
            .map_or_else(VoiceJoinOptions::default, |core| {
                self.join_options(&core, cx)
            });
        self.join_from_card_with(channel_id, options, window, cx);
    }

    /// The row's join, with the mute and deafen it starts (and Retry starts) with.
    pub(super) fn join_from_card_with(
        &mut self,
        channel_id: String,
        options: VoiceJoinOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(services) = self.services(cx) else {
            return;
        };
        let (core, exec) = (services.core.clone(), services.exec.clone());
        let options = self.keeping_mute(options, &core, cx);
        let held = self.held_mute(&core, cx);
        let community = self.shell.as_ref().and_then(|shell| {
            shell
                .read(cx)
                .nav()
                .current()
                .community_id()
                .map(str::to_owned)
        });
        if let Some(channel) = community.and_then(|community| {
            core.channels(community)
                .into_iter()
                .find(|channel| channel.id == channel_id)
        }) {
            self.voice_channel_name = channel.name;
        }
        self.prepare_join(cx);
        let join = self.next_join(cx);
        let joining = core.clone();
        let mark = join_failure_mark(&core);
        let failed = room_of(&channel_id, None);
        self.run_for_server(
            &exec,
            window,
            cx,
            async move {
                if let Some((muted, deafened)) = held {
                    crate::voice::take_over_mute(&joining, muted, deafened).await;
                }
                joining.join_voice_with(channel_id, options).await
            },
            move |this, result, _, cx| {
                let Err(error) = result else {
                    return;
                };
                log::warn!("joining voice: {error}");
                let idle = this
                    .core(cx)
                    .is_none_or(|core| core.voice().status == VoiceStatus::Disconnected);
                if this.joins(cx) != join || was_left(&error) || !idle {
                    return;
                }
                this.prejoin_fail(failed.clone(), options, mark, cx);
            },
        );
        cx.notify();
    }

    /// The failed join: the voice notice in the call slot, with Retry; the error chain is in the
    /// log (`joining voice`).
    fn prejoin_fail(
        &mut self,
        room: VoiceRoom,
        options: VoiceJoinOptions,
        mark: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let class = self.core(cx).map_or(JoinFailureClass::Unknown, |core| {
            join_failure_class(&core, mark)
        });
        self.show_join_failed(room, options, class, cx);
    }

    /// Counts this join: only the latest one's failure is shown.
    pub(super) fn next_join(&mut self, cx: &mut Context<Self>) -> u64 {
        self.server_root.update(cx, |server, _| {
            server.prejoin.joins += 1;
            server.prejoin.joins
        })
    }

    pub(super) fn joins(&self, cx: &App) -> u64 {
        self.server_root.read(cx).prejoin.joins
    }
}

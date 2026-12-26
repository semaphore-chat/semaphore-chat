//! W2's wiring: DMs, the notification centre, the channel level menu, notification settings, OS
//! notifications and their sounds, the tray's count, deep links and idle.
//!
//! - **Routes.** `Route::DirectMessages`, `Route::DirectMessage` and `Route::Notifications` get
//!   the Lounge inbox (`InboxLeft`, B14) in the shell's route sidebar slot (the inbox's left
//!   island); a DM opens in the same `ConversationPane` as a channel, in the centre, under a
//!   `DmHeader` (with search; pins and custom emoji are channel things, and the pane offers
//!   neither without a community), with the other person or the group's members in the right
//!   island. `/notifications` is the inbox's Mentions tab, as on the web.
//! - **The centre** is the shell's side panel while open: it closes the pane's pins, search or
//!   thread first, and the pane's next panel closes it.
//! - **OS notifications.** `CoreEvent::Notify` goes to the [`Notifier`](semaphore_core::platform)
//!   with its sound, under a tag that names the server (`scoped_tag`), and its link is kept by
//!   that tag; a click (`open_notification`) marks it read on
//!   the server and opens that link. `WithdrawNotifications` takes it down.
//! - **Deep links** route at once, or after sign-in when they arrive before it.
//! - **Idle** (`Core::set_idle`, rule `user_is_idle`): the whole computer idle for 5 minutes, or
//!   its screen locked. Where the OS can't say (`AppConfig::system_idle`): 5 minutes with no input
//!   here, or the window hidden, as the web does.

use super::AppRoot;
use super::account::ProfileFrom;
pub use super::server_root::Raised;
use super::server_root::{ServerEvent, ServerRoot, header_state};
use crate::conversation::ConversationPane;
use crate::sounds::Sounds;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::commands::social::user_is_idle;
use semaphore_core::model::{
    Conversation, MessageLink, NotificationKind, NotifySound, OsNotification,
};
use semaphore_core::platform::CoreError;
use semaphore_ui::dms::names::dm_placeholder;
use semaphore_ui::dms::{
    CreateDmDialog, CreateDmEvent, DmHeader, DmHeaderEvent, DmHeaderState, SEARCH_LIMIT,
};
use semaphore_ui::kit::ToastRequest;
use semaphore_ui::nav::{DeepLink, Route};
use semaphore_ui::notifications::{
    ChannelNotifyEvent, ChannelNotifyMenu, NotificationCenter, NotificationEvent,
    NotificationSettingsSection, SettingsEvent,
};
use semaphore_ui::shell::lounge::{DmAside, DmAsideEvent, InboxLeft, InboxLeftEvent, InboxTab};
use semaphore_ui::shell::{RouteSidebarProps, RouteSidebarSlot, ShellEvent};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How often idle is looked at between inputs. Short, so coming back to the computer (in another
/// program) shows soon.
const IDLE_CHECK_EVERY: Duration = Duration::from_secs(5);

/// What "Send Test Notification" shows, in the web's words.
const TEST_TITLE: &str = "Test Notification";
const TEST_BODY: &str = "This is a test notification from Semaphore Chat";

/// The app's side of the inbox: what isn't one server's (`server_root` has the rest).
#[derive(Default)]
pub(super) struct Inbox {
    sounds: Option<Sounds>,
    last_input: Rc<Cell<Option<Instant>>>,
    idle: bool,
}

impl Inbox {
    /// The app's sounds, once services are up (`start_inbox`).
    pub(super) fn sounds(&self) -> Option<&Sounds> {
        self.sounds.as_ref()
    }
}

/// The tab a route shows: `/notifications` is Mentions; a DM route keeps the tab the person
/// picked (Mentions, whose rows are no DMs, falls back to All); other routes leave it. Pure.
pub(super) fn tab_for_route(route: &Route, current: InboxTab) -> Option<InboxTab> {
    match route {
        Route::Notifications => Some(InboxTab::Mentions),
        Route::DirectMessage { .. } | Route::DirectMessages => Some(match current {
            InboxTab::Mentions => InboxTab::All,
            keep => keep,
        }),
        _ => None,
    }
}

/// The pop-up's own tag: a personal mention keeps its place beside the conversation's other
/// notifications, so an ordinary message does not replace it until it is read. Pure.
pub fn popup_tag(notification: &OsNotification) -> String {
    if notification.kind == NotificationKind::Mention {
        mention_tag(&notification.tag)
    } else {
        notification.tag.clone()
    }
}

/// The tag a personal mention with `tag` is raised under.
pub(super) fn mention_tag(tag: &str) -> String {
    format!("{tag}:mention")
}

/// A DM in the middle column: its header over the conversation pane.
pub(super) fn dm_conversation(
    root: &Entity<AppRoot>,
    dm_id: &str,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    // On a phone the Lounge frame's centre leads with its own Back, so the header has none.
    let (pane, header, focus) = {
        let root = root.read(cx);
        let header = root.server_root.read(cx).inbox.header.clone()?;
        (
            root.pane(cx)?,
            header,
            root.server_root.read(cx).inbox.focus_dm.clone(),
        )
    };
    let conversation = Conversation::DirectMessage {
        id: dm_id.to_owned(),
    };
    let dm_placeholder = match header.read(cx).state() {
        DmHeaderState::Ready(row) => Some(dm_placeholder(row)),
        _ => None,
    };
    // W4: the call buttons follow the call; a 1:1 DM with someone I blocked can't start one.
    let ready = matches!(header.read(cx).state(), DmHeaderState::Ready(_));
    let call = root.read(cx).core(cx).map(|core| {
        semaphore_ui::voice::DmCallState::of(&core.voice(), dm_id, ready)
            .blocked(core.dm_blocked_partner(dm_id.to_owned()).is_some())
    });
    header.update(cx, |header, cx| header.set_call_state(call, cx));
    pane.update(cx, |pane, cx| {
        pane.show(conversation, None, None, window, cx);
        pane.set_dm_placeholder(dm_placeholder, window, cx);
        if focus.take() {
            pane.focus_composer(window, cx);
        }
    });
    Some(
        div()
            .id("dm-conversation")
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div().flex_1().min_h_0().child(
                    AppRoot::dm_stage_split(root, dm_id, pane.into_any_element(), cx)
                        .unwrap_or_else(|conversation| conversation),
                ),
            )
            .into_any_element(),
    )
}

impl AppRoot {
    /// Once services are up: the sounds and the idle clock.
    pub(super) fn start_inbox(
        &mut self,
        audio: std::sync::Arc<dyn semaphore_media_livekit::audio::AudioIo>,
        cx: &mut Context<Self>,
    ) {
        let sounds = Sounds::start(audio);
        sounds.set_volume(self.settings.get().sounds.volume);
        self.inbox.sounds = Some(sounds);
        self.inbox
            .last_input
            .set(Some(cx.background_executor().now()));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(IDLE_CHECK_EVERY).await;
                if this.update(cx, |root, cx| root.check_idle(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Some input arrived: not idle any more.
    pub(super) fn input_seen(&mut self, cx: &mut Context<Self>) {
        self.inbox
            .last_input
            .set(Some(cx.background_executor().now()));
        if self.inbox.idle {
            self.check_idle(cx);
        }
    }

    /// Tells core whether the user is idle, when that changed.
    pub fn check_idle(&mut self, cx: &App) {
        let Some(core) = self.core(cx) else {
            return;
        };
        let idle = self.idle_now(cx);
        if idle != self.inbox.idle {
            self.inbox.idle = idle;
            core.set_idle(idle);
        }
    }

    /// Whether the user counts as idle right now (core's `user_is_idle`).
    fn idle_now(&self, cx: &App) -> bool {
        let now = cx.background_executor().now();
        let hidden = cx
            .try_global::<crate::desktop::DesktopShell>()
            .is_some_and(|shell| shell.is_hidden());
        let quiet = self
            .inbox
            .last_input
            .get()
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
        let system = self
            .config
            .system_idle
            .as_ref()
            .and_then(|system| system.read());
        user_is_idle(system, quiet.as_millis() as u64, hidden)
    }

    /// Whether core was last told the user is idle.
    pub fn is_idle(&self) -> bool {
        self.inbox.idle
    }

    /// The views W2 adds to the shell, and the route sidebar slot that shows them.
    pub(super) fn build_inbox(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RouteSidebarSlot {
        let inbox = cx.new(InboxLeft::new);
        let aside = cx.new(DmAside::new);
        let header = cx.new(|cx| {
            let mut header = DmHeader::new(cx);
            header.set_search(true, cx);
            // B14: the right island's profile or members, as a Sheet below wide.
            header.set_members_button(true, cx);
            header
        });
        let centre = cx.new(NotificationCenter::new);
        let level = cx.new(ChannelNotifyMenu::new);
        // One display clock for every age these show: the notification centre's labels and the
        // inbox's must agree with each other and be the same on every run.
        let time = self.config.time;
        inbox.update(cx, |inbox, cx| inbox.set_time(time, cx));
        centre.update(cx, |centre, cx| centre.set_clock(time.now, cx));
        let subscriptions = vec![
            cx.subscribe_in(&inbox, window, Self::on_inbox_left),
            cx.subscribe_in(&aside, window, Self::on_dm_aside),
            cx.subscribe_in(&header, window, Self::on_dm_header),
            cx.subscribe_in(&centre, window, Self::on_centre),
            cx.subscribe_in(&level, window, Self::on_level),
        ];
        self.server_root
            .update(cx, |server, _| server.inbox.subscriptions = subscriptions);
        self.server_root
            .update(cx, |server, _| server.inbox.inbox = Some(inbox));
        self.server_root
            .update(cx, |server, _| server.inbox.aside = Some(aside));
        self.server_root
            .update(cx, |server, _| server.inbox.header = Some(header));
        self.server_root
            .update(cx, |server, _| server.inbox.centre = Some(centre));
        self.server_root
            .update(cx, |server, _| server.inbox.level = Some(level));
        self.server_root
            .update(cx, |server, _| server.inbox.centre_open = false);
        self.server_root
            .update(cx, |server, cx| server.refresh_dms(cx));
        self.server_root
            .update(cx, |server, cx| server.refresh_level_default(cx));

        let root = cx.entity().downgrade();
        Rc::new(
            move |props: &RouteSidebarProps, window: &mut Window, cx: &mut App| {
                let root = root.upgrade()?;
                let _ = window;
                match &props.route {
                    Route::DirectMessages | Route::DirectMessage { .. } | Route::Notifications => {
                        root.read(cx)
                            .server_root
                            .read(cx)
                            .inbox
                            .inbox
                            .clone()
                            .map(|inbox| inbox.into_any_element())
                    }
                    // Its nav, as the web's settings list in the left island; `None` until the
                    // session's settings screen exists.
                    Route::Settings { .. } => {
                        let screen = root.read(cx).account_settings()?;
                        let nav = screen.update(cx, |screen, cx| screen.sidebar_nav(cx));
                        Some(nav.into_any_element())
                    }
                    // Its nav too, as the web's community settings list; `None` until the
                    // community's screen exists.
                    Route::CommunitySettings { .. } => {
                        let server = root.read(cx).server_root.clone();
                        let screen = server.read(cx).community_settings()?;
                        let nav = screen.update(cx, |screen, cx| screen.sidebar_nav(cx));
                        Some(nav.into_any_element())
                    }
                    // The admin pages' nav too; `None` until the admin route's shell exists.
                    Route::Admin { .. } => {
                        let server = root.read(cx).server_root.clone();
                        let nav = server.update(cx, |server, cx| server.admin_nav(cx))?;
                        Some(nav.into_any_element())
                    }
                    _ => None,
                }
            },
        )
    }

    /// The dock's Inbox: the All tab, even when the route was already `/direct-messages`.
    pub(super) fn inbox_opened(&mut self, cx: &mut Context<Self>) {
        if let Some(inbox) = self.server_root.read(cx).inbox.inbox.clone() {
            inbox.update(cx, |inbox, cx| inbox.set_tab(InboxTab::All, cx));
        }
    }

    /// The right island a conversation brings: its 1:1's profile, or its group's members.
    pub(super) fn dm_aside(&self, route: &Route, cx: &App) -> Option<(AnyElement, SharedString)> {
        if !matches!(route, Route::DirectMessage { .. }) {
            return None;
        }
        let aside = self.server_root.read(cx).inbox.aside.clone()?;
        let group = aside.read(cx).is_group();
        Some((
            aside.into_any_element(),
            if group { "Members" } else { "Profile" }.into(),
        ))
    }

    // ---- Core's events. ----

    pub(super) fn on_server_event(
        &mut self,
        _: Entity<ServerRoot>,
        event: &ServerEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            ServerEvent::DmHeaderShown { header, dm_id } => {
                self.u9_dm_header_updated(header, dm_id, cx)
            }
            ServerEvent::SoundPreviewReady { rate, samples } => {
                self.play_sound_preview(*rate, samples)
            }
            ServerEvent::SoundPreviewStopped => self.stop_playing_preview(),
            ServerEvent::ProfileAsked {
                user_id,
                community_id,
            } => {
                let (user_id, from) = (
                    user_id.clone(),
                    ProfileFrom::Community(community_id.clone()),
                );
                // A profile card needs the window.
                let (window, root) = (self.window, cx.entity().downgrade());
                cx.defer(move |cx| {
                    window
                        .update(cx, |_, window, cx| {
                            root.update(cx, |root, cx| {
                                root.open_profile(user_id, from, window, cx)
                            })
                            .ok();
                        })
                        .ok();
                });
            }
        }
    }

    /// From the app's own handling of core's events, so that a later call cue isn't cut off by an
    /// earlier notification's sound.
    pub(super) fn play(&self, sound: NotifySound) {
        if let Some(sounds) = &self.inbox.sounds {
            sounds.play(sound, self.settings.get().voice.output_device.clone());
        }
    }

    /// The community menu's and a channel row's menu's actions. Core shows each at once and
    /// takes it back if the server refuses.
    pub(super) fn channel_action(
        &self,
        event: &ShellEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match event.clone() {
            ShellEvent::MarkCommunityRead { community_id } => exec.run(
                window,
                cx,
                async move { core.mark_community_read(community_id).await },
                |this, result, _, cx| {
                    if let Some(message) = community_read_toast(&result) {
                        this.toasts().show(ToastRequest::new(message), cx);
                    }
                    log_failure("marking a community read", result);
                },
            ),
            ShellEvent::MarkChannelRead { channel_id } => exec.fire(async move {
                let conversation = Conversation::Channel { id: channel_id };
                log_failure(
                    "marking a channel read",
                    core.mark_conversation_read(conversation).await.map(drop),
                )
            }),
            ShellEvent::SetChannelLevel { channel_id, level } => exec.fire(async move {
                log_failure(
                    "setting a channel's notification level",
                    core.set_channel_notify_level(channel_id, level).await,
                )
            }),
            _ => {}
        }
    }

    fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.navigate(route, cx));
        }
    }

    /// The shell went somewhere: the DM header and list's selection, and the level menu's channel.
    pub(super) fn inbox_navigated(&mut self, route: &Route, cx: &mut Context<Self>) {
        if let Some(community_id) = route.community_id() {
            self.server_root.read(cx).load_channel_levels(community_id);
        }
        let Some(core) = self.core(cx) else {
            return;
        };
        let current_tab = self
            .server_root
            .read(cx)
            .inbox
            .inbox
            .as_ref()
            .map_or(InboxTab::All, |inbox| inbox.read(cx).tab());
        let tab = tab_for_route(route, current_tab);
        let (tab, selected) = match route {
            Route::DirectMessage { dm_group_id } => {
                self.server_root.read(cx).inbox.focus_dm.set(true);
                if let Some(header) = self.server_root.read(cx).inbox.header.clone() {
                    let state = header_state(&core, dm_group_id);
                    header.update(cx, |header, cx| header.set_state(state, cx));
                    self.u9_dm_header_updated(&header, dm_group_id, cx);
                }
                (tab, Some(dm_group_id.clone()))
            }
            Route::DirectMessages | Route::Notifications => (tab, None),
            _ => (None, None),
        };
        if let (Some(tab), Some(inbox)) = (tab, self.server_root.read(cx).inbox.inbox.clone()) {
            inbox.update(cx, |inbox, cx| {
                inbox.set_tab(tab, cx);
                inbox.set_selected(selected, cx);
            });
        }
        if let Some(inbox) = self.server_root.read(cx).inbox.inbox.clone() {
            let open = matches!(route, Route::Friends);
            inbox.update(cx, |inbox, cx| {
                inbox.set_friends_open(open, cx);
                if open {
                    inbox.set_selected(None, cx);
                }
            });
        }
        self.server_root
            .update(cx, |server, cx| server.refresh_aside(cx));
        if let Route::Channel {
            community_id,
            channel_id,
        } = route
            && self.server_root.read(cx).inbox.level_channel.as_ref() != Some(channel_id)
        {
            self.server_root.update(cx, |server, _| {
                server.inbox.level_channel = Some(channel_id.clone())
            });
            let name = core
                .channels(community_id.clone())
                .into_iter()
                .find(|channel| &channel.id == channel_id)
                .map(|channel| channel.name);
            if let Some(level) = self.server_root.read(cx).inbox.level.clone() {
                level.update(cx, |level, cx| level.set_channel_name(name, cx));
            }
            self.server_root
                .update(cx, |server, cx| server.refresh_level(cx));
        }
    }

    // ---- Links and notification clicks. ----

    /// A `semaphore://` link: routed now, or once signed in.
    pub(super) fn route_link(&mut self, link: DeepLink, cx: &mut Context<Self>) {
        // A reset link opens the signed-out reset screen, as an invite opens its page.
        if let DeepLink::ResetPassword { token } = &link {
            let (window, root, token) = (self.window, cx.entity(), token.clone());
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        root.update(cx, |root, cx| root.open_reset_link(token, window, cx))
                    })
                    .ok();
            });
            return;
        }
        // An invite opens its page, signed out too: in a frame of its own, with the window.
        if let DeepLink::Invite { invite_code } = &link
            && (self.shell.is_some() || (self.server.is_some() && self.auth.is_some()))
        {
            let (window, root, code) = (self.window, cx.entity(), invite_code.clone());
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        root.update(cx, |root, cx| root.route_invite_link(&code, window, cx))
                    })
                    .ok();
            });
            return;
        }
        if self.shell.is_none() {
            // The kind only: an invite's code is a credential, and ids say where the user goes.
            log::info!("deep link kept until sign-in: {}", link.kind());
            self.server_root
                .update(cx, |server, _| server.inbox.pending_link = Some(link));
            return;
        }
        self.navigate(link.route(), cx);
    }

    /// The shell was just built: a link that came before it goes now. True if one did.
    pub(super) fn route_pending_link(&mut self, cx: &mut Context<Self>) -> bool {
        match self
            .server_root
            .update(cx, |server, _| server.inbox.pending_link.take())
        {
            Some(link) => {
                self.navigate(link.route(), cx);
                true
            }
            None => false,
        }
    }

    /// The OS notification with this tag was clicked.
    pub(super) fn notification_clicked(
        &mut self,
        tag: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(raised) = self.server_root.read(cx).inbox.raised.get(tag).cloned() else {
            log::info!("a click on a notification no longer known: {tag}");
            return;
        };
        let Raised::Message {
            id,
            link,
            parent_message_id,
        } = raised
        else {
            self.navigate(Route::Friends, cx);
            self.u9_show_pending_requests(cx);
            return;
        };
        if let (Some(core), Some(services)) = (self.core(cx), self.services(cx)) {
            services.exec.fire(async move {
                if let Err(error) = core.mark_notification_read(id).await {
                    log::warn!("marking a clicked notification read: {error}");
                }
            });
        }
        self.open_message_link(link, parent_message_id, window, cx);
    }

    /// Opens what a notification is about: its message (in its thread for a reply), or its
    /// conversation.
    fn open_message_link(
        &mut self,
        link: MessageLink,
        parent_message_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let MessageLink {
            community_id,
            conversation,
            message_id,
        } = link;
        if let (Some(message_id), Some(pane)) = (message_id, self.pane(cx)) {
            pane.update(cx, |pane, cx| {
                pane.jump(
                    conversation,
                    community_id,
                    message_id,
                    parent_message_id,
                    window,
                    cx,
                )
            });
            return;
        }
        match (conversation, community_id) {
            (Conversation::Channel { id }, Some(community_id)) => self.navigate(
                Route::Channel {
                    community_id,
                    channel_id: id,
                },
                cx,
            ),
            (Conversation::DirectMessage { id }, _) => {
                self.navigate(Route::DirectMessage { dm_group_id: id }, cx)
            }
            (other, _) => log::warn!("nowhere to open {other:?}"),
        }
    }

    // ---- The centre. ----

    pub(super) fn toggle_centre(&mut self, cx: &mut Context<Self>) {
        if self.server_root.read(cx).inbox.centre_open {
            self.close_centre(cx);
            return;
        }
        let (Some(shell), Some(centre)) = (
            self.shell.clone(),
            self.server_root.read(cx).inbox.centre.clone(),
        ) else {
            return;
        };
        self.server_root
            .update(cx, |server, _| server.inbox.centre_open = true);
        self.server_root
            .update(cx, |server, cx| server.refresh_centre(cx));
        // The pane's panel makes way; its "closed" that follows is ignored while the centre shows.
        if let Some(pane) = self.pane(cx) {
            pane.update(cx, |pane, cx| pane.close_side(cx));
        }
        shell.update(cx, |shell, cx| {
            shell.set_side_panel(Some(centre.into()), cx)
        });
    }

    pub(super) fn close_centre(&mut self, cx: &mut Context<Self>) {
        if !self.server_root.read(cx).inbox.centre_open {
            return;
        }
        self.server_root
            .update(cx, |server, _| server.inbox.centre_open = false);
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.set_side_panel(None, cx));
        }
    }

    pub fn centre_open(&self, cx: &App) -> bool {
        self.server_root.read(cx).inbox.centre_open
    }

    /// The pane wants the side panel (`Some`) or let it go (`None`). Returns whether to pass it
    /// to the shell.
    pub(super) fn pane_side_panel(&mut self, panel: bool, cx: &mut App) -> bool {
        if panel {
            self.server_root
                .update(cx, |server, _| server.inbox.centre_open = false);
            true
        } else {
            !self.server_root.read(cx).inbox.centre_open
        }
    }

    fn on_centre(
        &mut self,
        _: &Entity<NotificationCenter>,
        event: &NotificationEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_notification_event(event, window, cx);
    }

    /// A notification row's action, from the centre or (UI freeze, WU) the notifications page.
    pub(super) fn run_notification_event(
        &mut self,
        event: &NotificationEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match event.clone() {
            NotificationEvent::Open {
                notification_id: _,
                link,
                parent_message_id,
            } => {
                self.close_centre(cx);
                self.open_message_link(link, parent_message_id, window, cx);
            }
            NotificationEvent::MarkRead { id } => exec.fire(async move {
                log_failure(
                    "marking a notification read",
                    core.mark_notification_read(id).await,
                )
            }),
            NotificationEvent::MarkAllRead => exec.fire(async move {
                log_failure(
                    "marking every notification read",
                    core.mark_all_notifications_read().await,
                )
            }),
            NotificationEvent::Dismiss { id } => exec.fire(async move {
                log_failure(
                    "dismissing a notification",
                    core.dismiss_notification(id).await,
                )
            }),
            NotificationEvent::LoadMore => {
                self.set_inbox_loading_more(true, cx);
                exec.run(
                    window,
                    cx,
                    async move { core.load_more_notifications().await },
                    |this, result, _, cx| {
                        log_failure("loading more notifications", result);
                        this.set_inbox_loading_more(false, cx);
                    },
                );
            }
            NotificationEvent::Retry => core.retry_failed(),
            NotificationEvent::Close => self.close_centre(cx),
        }
    }

    fn on_level(
        &mut self,
        level: &Entity<ChannelNotifyMenu>,
        event: &ChannelNotifyEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ChannelNotifyEvent::SetLevel(wanted) = *event;
        let (Some(core), Some(exec), Some(channel_id)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
            self.server_root.read(cx).inbox.level_channel.clone(),
        ) else {
            return;
        };
        level.update(cx, |level, cx| level.set_busy(true, cx));
        let level = level.downgrade();
        exec.run(
            window,
            cx,
            async move { core.set_channel_notify_level(channel_id, wanted).await },
            move |this, result, _, cx| {
                log_failure("setting the channel's notifications", result);
                level.update(cx, |level, cx| level.set_busy(false, cx)).ok();
                this.server_root
                    .update(cx, |server, cx| server.refresh_level(cx));
            },
        );
    }

    // ---- DMs and friends. ----

    fn on_inbox_left(
        &mut self,
        _: &Entity<InboxLeft>,
        event: &InboxLeftEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match event.clone() {
            InboxLeftEvent::Tab(tab) => self.choose_inbox_tab(tab, cx),
            InboxLeftEvent::OpenDm { dm_id } => {
                self.navigate(Route::DirectMessage { dm_group_id: dm_id }, cx)
            }
            InboxLeftEvent::OpenMention {
                notification_id,
                link,
                parent_message_id,
            } => {
                exec.fire(async move {
                    if let Err(error) = core.mark_notification_read(notification_id).await {
                        log::warn!("marking a mention read: {error}");
                    }
                });
                self.open_message_link(link, parent_message_id, window, cx);
            }
            InboxLeftEvent::DismissMention { notification_id } => exec.fire(async move {
                log_failure(
                    "dismissing a notification",
                    core.dismiss_notification(notification_id).await,
                )
            }),
            InboxLeftEvent::NewMessage => self.open_create_dm(window, cx),
            InboxLeftEvent::OpenFriends => self.navigate(Route::Friends, cx),
            InboxLeftEvent::LoadMore => {
                self.set_inbox_loading_more(true, cx);
                exec.run(
                    window,
                    cx,
                    async move { core.load_more_notifications().await },
                    |this, result, _, cx| {
                        log_failure("loading more notifications", result);
                        this.set_inbox_loading_more(false, cx);
                    },
                );
            }
            InboxLeftEvent::MarkAllRead => exec.fire(async move {
                log_failure(
                    "marking every notification read",
                    core.mark_all_notifications_read().await,
                )
            }),
            InboxLeftEvent::Retry => core.retry_failed(),
        }
    }

    /// The inbox's "Load more" spinner, and the notification centre's, which share the one load.
    fn set_inbox_loading_more(&mut self, loading: bool, cx: &mut Context<Self>) {
        self.server_root
            .update(cx, |server, _| server.inbox.loading_more = loading);
        if let Some(inbox) = self.server_root.read(cx).inbox.inbox.clone() {
            inbox.update(cx, |inbox, cx| inbox.set_loading_more(loading, cx));
        }
        self.server_root
            .update(cx, |server, cx| server.refresh_centre(cx));
    }

    /// A tab: Mentions is the `/notifications` route (as the web's tab paths); the others leave it
    /// for `/direct-messages`.
    fn choose_inbox_tab(&mut self, tab: InboxTab, cx: &mut Context<Self>) {
        let current = self.server_root.read(cx).route(cx);
        match tab {
            InboxTab::Mentions => {
                if current != Some(Route::Notifications) {
                    self.navigate(Route::Notifications, cx);
                }
            }
            // The filter of the list never closes the conversation open beside it.
            InboxTab::All | InboxTab::Messages => {
                if current == Some(Route::Notifications) {
                    self.navigate(Route::DirectMessages, cx);
                }
            }
        }
        if let Some(inbox) = self.server_root.read(cx).inbox.inbox.clone() {
            inbox.update(cx, |inbox, cx| inbox.set_tab(tab, cx));
        }
    }

    fn on_dm_aside(
        &mut self,
        _: &Entity<DmAside>,
        event: &DmAsideEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DmAsideEvent::OpenProfile { user_id } => {
                self.open_profile(user_id.clone(), ProfileFrom::Nowhere, window, cx)
            }
            DmAsideEvent::RetryPresence => {
                if let Some(core) = self.core(cx) {
                    core.retry_failed();
                }
            }
        }
    }

    fn on_dm_header(
        &mut self,
        _: &Entity<DmHeader>,
        event: &DmHeaderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // UI freeze: WU's hub file.
            DmHeaderEvent::AddPeople | DmHeaderEvent::Leave => self.u9_dm_header(event, window, cx),
            DmHeaderEvent::Back => self.navigate(Route::DirectMessages, cx),
            DmHeaderEvent::OpenProfile { user_id } => {
                self.open_profile(user_id.clone(), ProfileFrom::Nowhere, window, cx)
            }
            DmHeaderEvent::Search => {
                self.server_root
                    .update(cx, |server, _| server.inbox.centre_open = false);
                if let Some(pane) = self.pane(cx) {
                    pane.update(cx, |pane, cx| pane.toggle_search(window, cx));
                }
            }
            DmHeaderEvent::Call { video } => {
                let route = self
                    .shell
                    .as_ref()
                    .map(|shell| shell.read(cx).nav().current().clone());
                if let Some(Route::DirectMessage { dm_group_id }) = route {
                    self.start_dm_call(dm_group_id, *video, window, cx);
                }
            }
            DmHeaderEvent::OpenMembers => {
                if let Some(shell) = self.shell.clone() {
                    shell.update(cx, |shell, cx| shell.set_right_open(true, cx));
                }
            }
        }
    }

    pub(super) fn open_create_dm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| CreateDmDialog::new(window, cx));
        dialog.update(cx, |dialog, cx| dialog.focus_field(window, cx));
        let subscription = cx.subscribe_in(&dialog, window, Self::on_create_dm);
        self.server_root.update(cx, |server, _| {
            server.inbox.subscriptions.push(subscription)
        });
        self.server_root
            .update(cx, |server, _| server.inbox.create_dm = Some(dialog));
        cx.notify();
    }

    fn on_create_dm(
        &mut self,
        dialog: &Entity<CreateDmDialog>,
        event: &CreateDmEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let dialog = dialog.clone();
        match event.clone() {
            CreateDmEvent::Search { query } => {
                let asked = query.clone();
                exec.run(
                    window,
                    cx,
                    async move { core.search_users(query, Some(SEARCH_LIMIT)).await },
                    move |_, result, _, cx| {
                        let picker = dialog.read(cx).picker().clone();
                        picker.update(cx, |picker, cx| {
                            picker.set_results(&asked, result.map_err(|e| e.line()), cx)
                        });
                    },
                );
            }
            CreateDmEvent::Create { user_ids, name } => {
                dialog.update(cx, |dialog, cx| dialog.set_busy(true, cx));
                exec.run(
                    window,
                    cx,
                    async move { core.create_dm(user_ids, name).await },
                    move |this, result, _, cx| match result {
                        Ok(dm_id) => {
                            this.server_root
                                .update(cx, |server, _| server.inbox.create_dm = None);
                            this.navigate(Route::DirectMessage { dm_group_id: dm_id }, cx);
                            cx.notify();
                        }
                        Err(error) => dialog.update(cx, |dialog, cx| {
                            dialog.set_busy(false, cx);
                            dialog.set_failed(Some(error.line()), cx);
                        }),
                    },
                );
            }
            CreateDmEvent::Cancel => {
                self.server_root
                    .update(cx, |server, _| server.inbox.create_dm = None);
                cx.notify();
            }
        }
    }

    // ---- Notification settings: the settings page's first tab (W3). ----

    /// The settings page's notifications section: fed and answered here, as W2 did.
    pub(super) fn adopt_notification_settings(
        &mut self,
        section: Entity<NotificationSettingsSection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subscription = cx.subscribe_in(&section, window, Self::on_settings);
        self.server_root.update(cx, |server, _| {
            server.inbox.subscriptions.push(subscription)
        });
        // This device's call sounds, beside the server's settings.
        let model = self.settings.get().sounds.model();
        section.update(cx, |section, cx| section.set_call_sounds(model, cx));
        self.server_root
            .update(cx, |server, _| server.inbox.settings = Some(section));
        self.server_root
            .update(cx, |server, cx| server.refresh_settings(cx));
    }

    /// The voice tab's "Play test sound", on the chosen speakers.
    pub(super) fn play_test_sound(&self) {
        self.play(NotifySound::Default);
    }

    fn on_settings(
        &mut self,
        section: &Entity<NotificationSettingsSection>,
        event: &SettingsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match event.clone() {
            SettingsEvent::Save(patch) => {
                section.update(cx, |section, cx| section.set_saving(true, cx));
                let section = section.downgrade();
                let view_core = core.clone();
                exec.run(
                    window,
                    cx,
                    async move { core.update_notification_settings(patch).await },
                    move |_, result, window, cx| {
                        let ok = result.is_ok();
                        log_failure("saving the notification settings", result);
                        let view = view_core.notification_settings();
                        section
                            .update(cx, |section, cx| {
                                section.save_finished(ok, view, window, cx)
                            })
                            .ok();
                    },
                );
            }
            SettingsEvent::PreviewSound(sound) => self.play(sound),
            SettingsEvent::SetSoundVolume { volume, save } => {
                if save {
                    self.update_settings(cx, |settings| settings.sounds.volume = volume.min(100));
                }
                if let Some(sounds) = self.inbox.sounds() {
                    sounds.set_volume(volume);
                }
            }
            SettingsEvent::SetCueSound { row, on } => {
                self.update_settings(cx, |settings| settings.sounds.set_cue(row, on));
            }
            SettingsEvent::PreviewCue(row) => {
                if let Some(sounds) = self.inbox.sounds() {
                    let device = self.settings.get().voice.output_device.clone();
                    sounds.preview_cue(row.preview(), device);
                }
            }
            SettingsEvent::SendTest => {
                if let Some(notifier) = &self.config.notifier
                    && let Err(error) = notifier.notify(TEST_TITLE.into(), TEST_BODY.into())
                {
                    log::info!("the test notification wasn't shown: {error}");
                }
            }
            SettingsEvent::Retry => core.retry_failed(),
        }
    }

    /// The dialogs W2 opens over the shell.
    pub(super) fn inbox_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut overlays: Vec<AnyElement> = Vec::new();
        if let Some(dialog) = &self.server_root.read(cx).inbox.create_dm {
            overlays.push(dialog.clone().into_any_element());
        }
        overlays
    }
}

fn log_failure(what: &str, result: Result<(), CoreError>) {
    if let Err(error) = result {
        log::warn!("{what} failed: {error}");
    }
}

/// What to say when "Mark all as read" failed: core's message, the server's own for a refusal.
fn community_read_toast(result: &Result<(), CoreError>) -> Option<String> {
    result.as_ref().err().map(|error| {
        error
            .shown()
            .unwrap_or("Couldn't mark this community as read. Try again.")
            .to_owned()
    })
}

/// Whether the pane is on this DM, for the rig.
pub fn pane_on_dm(pane: &ConversationPane, dm_id: &str) -> bool {
    pane.conversation()
        == Some(&Conversation::DirectMessage {
            id: dm_id.to_owned(),
        })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::settings::SettingsStore;
    use crate::sounds::{Sound, Sounds};
    use core::prelude::v1::test;
    use gpui_kit::{
        Bounds, Context, Entity, Point, TestAppContext, Window, WindowBounds, WindowOptions, px,
        size,
    };
    use semaphore_core::CoreEvent;
    use semaphore_core::model::{
        ChannelRow, CommunityRow, MessageLink, NotificationKind, OsNotification, SessionState,
        VoiceView,
    };
    use semaphore_core::model::{FriendRequestAlert, SoundCue};
    use semaphore_core::model::{ParticipantView, VoiceModerationCaps};
    use semaphore_core::platform::{Clock, IdleReading, Notifier, SecretStore, SystemIdle};
    use semaphore_core::servers::ServerId;
    use semaphore_core::servers::scoped_tag;
    use semaphore_ui::Shell;
    use semaphore_ui::shell::{Load, MemberRow, RailCounts, ShellSource};
    use semaphore_ui::voice::{
        ParticipantMenu, ParticipantMenuEvent, ParticipantMenuModel, VoiceMenuModeration,
    };
    use std::rc::Rc;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_dm_route_keeps_the_tab_the_person_picked() {
        let dm = Route::DirectMessage {
            dm_group_id: "dm-1".into(),
        };
        assert_eq!(
            tab_for_route(&dm, InboxTab::Messages),
            Some(InboxTab::Messages)
        );
        assert_eq!(
            tab_for_route(&Route::DirectMessages, InboxTab::Messages),
            Some(InboxTab::Messages)
        );
        assert_eq!(tab_for_route(&dm, InboxTab::All), Some(InboxTab::All));
        assert_eq!(tab_for_route(&dm, InboxTab::Mentions), Some(InboxTab::All));
        assert_eq!(
            tab_for_route(&Route::Notifications, InboxTab::Messages),
            Some(InboxTab::Mentions)
        );
        assert_eq!(tab_for_route(&Route::Friends, InboxTab::Messages), None);
    }

    #[test]
    fn a_personal_mention_gets_its_own_popup_tag() {
        let mut notification = os_notification(
            "n-1",
            "channel:ch",
            NotificationKind::Mention,
            channel_link(),
        );
        assert_eq!(popup_tag(&notification), "channel:ch:mention");
        notification.kind = NotificationKind::MentionEveryone;
        assert_eq!(popup_tag(&notification), "channel:ch");
        notification.kind = NotificationKind::ChannelMessage;
        assert_eq!(popup_tag(&notification), "channel:ch");
        notification.kind = NotificationKind::DirectMessage;
        notification.tag = "dm:d".into();
        assert_eq!(popup_tag(&notification), "dm:d");
    }

    #[derive(Default)]
    pub(in crate::root) struct RecordingNotifier {
        shown: Mutex<Vec<OsNotification>>,
        friend_requests: Mutex<Vec<String>>,
        withdrawn: Mutex<Vec<String>>,
    }

    impl RecordingNotifier {
        fn shown_tags(&self) -> Vec<String> {
            self.shown
                .lock()
                .unwrap()
                .iter()
                .map(|notification| notification.tag.clone())
                .collect()
        }

        fn withdrawn(&self) -> Vec<String> {
            self.withdrawn.lock().unwrap().clone()
        }
    }

    impl Notifier for RecordingNotifier {
        fn notify(&self, _title: String, _body: String) -> Result<(), CoreError> {
            Ok(())
        }

        fn show(&self, notification: OsNotification) -> Result<(), CoreError> {
            self.shown.lock().unwrap().push(notification);
            Ok(())
        }

        fn show_friend_request(&self, request: FriendRequestAlert) -> Result<(), CoreError> {
            self.friend_requests.lock().unwrap().push(request.tag);
            Ok(())
        }

        fn withdraw(&self, tag: &str) {
            self.withdrawn.lock().unwrap().push(tag.to_owned());
        }
    }

    struct TestClock;

    impl Clock for TestClock {
        fn now_ms(&self) -> u64 {
            0
        }
    }

    struct NoSecrets;

    impl SecretStore for NoSecrets {
        fn load(&self, _key: String) -> Result<Option<String>, CoreError> {
            Ok(None)
        }
        fn save(&self, _key: String, _value: String) -> Result<(), CoreError> {
            Ok(())
        }
        fn delete(&self, _key: String) -> Result<(), CoreError> {
            Ok(())
        }
    }

    struct TestSource;

    impl ShellSource for TestSource {
        fn session(&self) -> SessionState {
            SessionState::SignedOut
        }
        fn communities(&self) -> Load<Vec<CommunityRow>> {
            Load::Ready(Vec::new())
        }
        fn channels(&self, _community_id: &str) -> Load<Vec<ChannelRow>> {
            Load::Ready(Vec::new())
        }
        fn members(&self, _community_id: &str) -> Load<Vec<MemberRow>> {
            Load::Ready(Vec::new())
        }
        fn rail_counts(&self) -> RailCounts {
            RailCounts::default()
        }
        fn voice(&self) -> VoiceView {
            VoiceView::default()
        }
    }

    pub(in crate::root) fn test_config(notifier: Arc<dyn Notifier>) -> crate::AppConfig {
        crate::AppConfig {
            secrets: Arc::new(NoSecrets),
            clock: Arc::new(TestClock),
            server_url: None,
            imported_server: None,
            time: semaphore_ui::messages::TimeFormat::fixed(0),
            scrollbar: false,
            data_dir: std::path::PathBuf::new(),
            watch_os: false,
            audio: None,
            video_sources: None,
            screen_capture: None,
            heartbeat: std::time::Duration::ZERO,
            settings: SettingsStore::load(std::path::Path::new("/nonexistent-semaphore-app-test")),
            notifier: Some(notifier),
            open_url: None,
            open_path: None,
            pick_files: None,
            save_path: None,
            links: None,
            update: crate::update::UpdateStart::Off(crate::update::WhyNoUpdates::NoFeed),
            restart: None,
            keep_awake: None,
            system_idle: None,
            media_allow_private: false,
            crash_report: None,
        }
    }

    fn test_root(
        config: crate::AppConfig,
        window: &mut Window,
        cx: &mut Context<AppRoot>,
    ) -> AppRoot {
        let settings = config.settings.clone();
        let config = Rc::new(config);
        let window_handle = window.window_handle();
        let server_root = cx.new(|_| {
            ServerRoot::new(
                semaphore_ui::kit::story_server(),
                config.notifier.clone(),
                window_handle,
                config.time,
                config.clock.clone(),
            )
        });
        let asks = super::super::server_root::subscribe(&server_root, cx);
        AppRoot {
            server_root,
            volumes_of: None,
            config,
            activity: Arc::new(crate::runtime::Activity::default()),
            server: None,
            auth: None,
            shell: None,
            settings_save: None,
            saving: Default::default(),
            settings_notice: None,
            call_memory: Default::default(),
            call_refresh: None,
            shown: None,
            landed: false,
            about: None,
            about_subscription: None,
            crash_notice: Default::default(),
            server_change: Default::default(),
            restore: super::super::Restore::Idle,
            startup: Default::default(),
            remembered: None,
            list_jobs: None,
            os_watcher: None,
            voice: None,
            stage: None,
            frames: None,
            voice_channel_name: String::new(),
            more_open: false,
            share: None,
            settings,
            players: None,
            viewer: None,
            viewer_subscription: None,
            inbox: Inbox::default(),
            account: super::super::account::Account::default(),
            onboarding: super::super::onboarding::Onboarding::default(),
            calls: super::super::calls::Calls::default(),
            replay: super::super::replay::Replay::default(),
            media_area: super::super::media::MediaArea::default(),
            u9: super::super::u9::U9Area::default(),
            prejoin: super::super::prejoin::PreJoinArea::default(),
            updates: super::super::update::Updates::default(),
            openh264: super::super::openh264::Openh264::default(),
            ptt_held: false,
            ptt_key_held: None,
            mic_holds: false,
            quit_question: None,
            test_audio_error: None,
            root_focus: cx.focus_handle(),
            server_info: None,
            window: window.window_handle(),
            call_live: Arc::new(AtomicBool::new(false)),
            _subscriptions: vec![asks],
        }
    }

    pub(in crate::root) struct AppRig {
        pub window: gpui_kit::AnyWindowHandle,
        pub root: Entity<AppRoot>,
        notifier: Arc<RecordingNotifier>,
    }

    pub(in crate::root) fn app_rig(cx: &mut TestAppContext, with_shell: bool) -> AppRig {
        app_rig_sized(cx, size(px(900.), px(800.)), with_shell)
    }

    pub(in crate::root) fn app_rig_sized(
        cx: &mut TestAppContext,
        window_size: gpui_kit::Size<gpui_kit::Pixels>,
        with_shell: bool,
    ) -> AppRig {
        cx.update(|cx| {
            gpui_kit::init(cx);
            semaphore_ui::theme::init(cx);
            semaphore_ui::messages::init(cx);
        });
        let notifier = Arc::new(RecordingNotifier::default());
        let config = test_config(notifier.clone() as Arc<dyn Notifier>);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: window_size,
            })),
            ..Default::default()
        };
        let (window, root) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| test_root(config, window, cx))
            })
            .expect("window")
        });
        if with_shell {
            let shell = cx
                .update_window(window, |_, window, cx| {
                    let source: Rc<dyn ShellSource> = Rc::new(TestSource);
                    let content: semaphore_ui::shell::ContentSlot =
                        Rc::new(|_, _, _| div().into_any_element());
                    cx.new(|cx| {
                        Shell::new(
                            &semaphore_ui::kit::story_server(),
                            source,
                            Route::Home,
                            content,
                            semaphore_core::ConnectionState::Connected,
                            window,
                            cx,
                        )
                    })
                })
                .expect("window");
            root.update(cx, |root, cx| {
                let followed = shell.clone();
                root.server_root
                    .update(cx, |server, _| server.shell = Some(followed));
                root.shell = Some(shell);
            });
        }
        AppRig {
            window,
            root,
            notifier,
        }
    }

    /// What a test says the computer reports.
    #[derive(Default)]
    struct FakeSystemIdle(std::sync::Mutex<Option<IdleReading>>);

    impl SystemIdle for FakeSystemIdle {
        fn read(&self) -> Option<IdleReading> {
            *self.0.lock().unwrap()
        }
    }

    #[gpui_kit::test]
    fn idle_follows_the_computer_and_not_just_this_window(cx: &mut TestAppContext) {
        let system = Arc::new(FakeSystemIdle::default());
        let rig = app_rig(cx, false);
        rig.root.update(cx, |root, cx| {
            let mut config = test_config(rig.notifier.clone() as Arc<dyn Notifier>);
            config.system_idle = Some(system.clone());
            root.config = Rc::new(config);
            root.inbox
                .last_input
                .set(Some(cx.background_executor().now()));
        });
        let say = |idle_ms: u64, locked: bool| {
            *system.0.lock().unwrap() = Some(IdleReading {
                idle_ms: Some(idle_ms),
                locked,
            });
        };
        let idle = |cx: &mut TestAppContext| rig.root.update(cx, |root, cx| root.idle_now(cx));
        cx.executor().advance_clock(Duration::from_secs(10 * 60));

        // Nothing from the computer: ten quiet minutes here are idle, as before.
        assert!(idle(cx));
        // Busy in another program.
        say(1_000, false);
        assert!(!idle(cx));
        // The whole computer left alone.
        say(5 * 60 * 1000, false);
        assert!(idle(cx));
        // Locked.
        say(0, true);
        assert!(idle(cx));
    }

    fn channel_link() -> MessageLink {
        MessageLink {
            community_id: Some("c".into()),
            conversation: Conversation::Channel { id: "ch".into() },
            message_id: Some("m-1".into()),
        }
    }

    fn os_notification(
        id: &str,
        tag: &str,
        kind: NotificationKind,
        link: MessageLink,
    ) -> OsNotification {
        OsNotification {
            id: id.into(),
            tag: tag.into(),
            kind,
            title: "Aiko".into(),
            body: "hello".into(),
            link,
            parent_message_id: None,
            sound: None,
            sender: None,
            conversation_title: None,
            is_group: false,
            sent_at_ms: None,
        }
    }

    fn deliver(cx: &mut TestAppContext, rig: &AppRig, event: CoreEvent) {
        rig.root.update(cx, |root, cx| {
            root.server_root
                .update(cx, |server, cx| server.on_core(&event, cx))
        });
    }

    #[test]
    fn mark_all_as_read_says_what_core_says_about_a_failure() {
        assert_eq!(community_read_toast(&Ok(())), None);
        let refused = Err(CoreError::Refused {
            code: "FORBIDDEN".into(),
            message: "Insufficient permissions".into(),
        });
        assert_eq!(
            community_read_toast(&refused).as_deref(),
            Some("Insufficient permissions")
        );
        let channels = Err(CoreError::Failed {
            message: "Some channels couldn't be marked as read. Try again.".into(),
        });
        assert_eq!(
            community_read_toast(&channels).as_deref(),
            Some("Some channels couldn't be marked as read. Try again.")
        );
        let other = Err(CoreError::Unavailable {
            what: "read marks".into(),
        });
        assert_eq!(
            community_read_toast(&other).as_deref(),
            Some("Couldn't mark this community as read. Try again.")
        );
    }

    #[gpui_kit::test]
    fn the_participant_menu_holds_the_navigation_shortcuts(cx: &mut TestAppContext) {
        let rig = app_rig(cx, true);
        let open = |cx: &mut TestAppContext| {
            cx.update_window(rig.window, |_, window, cx| {
                rig.root.read(cx).u9_layer_open(window, cx)
            })
            .expect("window")
        };
        assert!(!open(cx));
        cx.update_window(rig.window, |_, window, cx| {
            rig.root.update(cx, |root, cx| {
                let model = ParticipantMenuModel {
                    soundboard_muted: false,
                    participant: ParticipantView::default(),
                    volume_percent: 100,
                    screen_share_volume_percent: 100,
                    in_channel: true,
                    caps: VoiceModerationCaps::default(),
                    moderation: VoiceMenuModeration::default(),
                };
                let at = point(px(10.), px(10.));
                let menu = cx.new(|cx| ParticipantMenu::new(model, at, window, cx));
                let subscription = cx.subscribe(&menu, |_, _, _: &ParticipantMenuEvent, _| {});
                root.calls.menu = Some((menu, subscription));
            })
        })
        .expect("window");
        assert!(open(cx));
    }

    #[gpui_kit::test]
    fn a_mention_and_an_ordinary_message_keep_two_popups_until_read(cx: &mut TestAppContext) {
        let rig = app_rig(cx, false);
        let link = channel_link();
        deliver(
            cx,
            &rig,
            CoreEvent::Notify {
                notification: os_notification(
                    "n-1",
                    "channel:ch",
                    NotificationKind::Mention,
                    link.clone(),
                ),
            },
        );
        deliver(
            cx,
            &rig,
            CoreEvent::Notify {
                notification: os_notification(
                    "n-2",
                    "channel:ch",
                    NotificationKind::ChannelMessage,
                    link,
                ),
            },
        );
        assert_eq!(
            rig.notifier.shown_tags(),
            [here("channel:ch:mention"), here("channel:ch")]
        );
        assert_eq!(
            rig.root
                .read_with(cx, |root, cx| root.server_root.read(cx).inbox.raised.len()),
            2,
            "both pop-ups are up"
        );
        deliver(
            cx,
            &rig,
            CoreEvent::WithdrawNotifications {
                tag: "channel:ch".into(),
                read: None,
            },
        );
        let withdrawn = rig.notifier.withdrawn();
        assert!(withdrawn.contains(&here("channel:ch")));
        assert!(withdrawn.contains(&here("channel:ch:mention")));
        assert!(
            rig.root.read_with(cx, |root, cx| root
                .server_root
                .read(cx)
                .inbox
                .raised
                .is_empty()),
            "reading takes both down"
        );
    }

    #[gpui_kit::test]
    fn clicking_the_mention_popup_opens_the_mention(cx: &mut TestAppContext) {
        let rig = app_rig(cx, true);
        deliver(
            cx,
            &rig,
            CoreEvent::Notify {
                notification: os_notification(
                    "n-1",
                    "channel:ch",
                    NotificationKind::Mention,
                    channel_link(),
                ),
            },
        );
        cx.update_window(rig.window, |_, window, cx| {
            rig.root.update(cx, |root, cx| {
                root.notification_clicked(&here("channel:ch:mention"), window, cx)
            });
        })
        .expect("window");
        let route = rig.root.read_with(cx, |root, cx| {
            let shell = root.shell.as_ref().expect("the shell");
            shell.read(cx).nav().current().clone()
        });
        assert_eq!(
            route,
            Route::Channel {
                community_id: "c".into(),
                channel_id: "ch".into(),
            }
        );
    }

    /// A second server, which names its DMs as the first does.
    #[gpui_kit::test]
    fn a_notification_of_another_server_is_told_apart_and_opens_nothing_here(
        cx: &mut TestAppContext,
    ) {
        let there = ServerId::try_from("00000000000000b0".to_owned()).unwrap();
        let notify = || CoreEvent::Notify {
            notification: os_notification(
                "n-1",
                "channel:ch",
                NotificationKind::Mention,
                channel_link(),
            ),
        };
        let other = app_rig(cx, false);
        other.root.update(cx, |root, cx| {
            root.server_root
                .update(cx, |server, _| server.id = there.clone())
        });
        deliver(cx, &other, notify());
        let rig = app_rig(cx, true);
        deliver(cx, &rig, notify());
        let theirs = other.notifier.shown_tags().remove(0);
        assert_ne!(theirs, rig.notifier.shown_tags()[0]);

        let route = |cx: &mut TestAppContext| {
            rig.root.read_with(cx, |root, cx| {
                let shell = root.shell.as_ref().expect("the shell");
                shell.read(cx).nav().current().clone()
            })
        };
        let click = |cx: &mut TestAppContext, tag: &str| {
            cx.update_window(rig.window, |_, window, cx| {
                rig.root
                    .update(cx, |root, cx| root.notification_clicked(tag, window, cx));
            })
            .expect("window");
        };
        click(cx, &theirs);
        assert_eq!(route(cx), Route::Home);
        click(cx, &here("channel:ch:mention"));
        assert!(matches!(route(cx), Route::Channel { .. }));
    }

    #[gpui_kit::test]
    fn a_sign_out_leaves_the_apps_things_alone(cx: &mut TestAppContext) {
        let rig = app_rig(cx, true);
        deliver(
            cx,
            &rig,
            CoreEvent::Notify {
                notification: os_notification(
                    "n-1",
                    "channel:ch",
                    NotificationKind::Mention,
                    channel_link(),
                ),
            },
        );
        let sounds = Sounds::start(Arc::new(
            semaphore_media_livekit::audio::virtual_io::VirtualIo::new(),
        ));
        rig.root.update(cx, |root, cx| {
            root.inbox.sounds = Some(sounds);
            root.update_settings(cx, |settings| settings.sounds.volume = 30);
            root.server_root.update(cx, |server, cx| {
                server.inbox.pending_link = Some(DeepLink::Invite {
                    invite_code: "code".into(),
                });
                server.end_session(cx);
            });
        });
        rig.root.read_with(cx, |root, cx| {
            let server = root.server_root.read(cx);
            // The session's went: its notifications and its screens.
            assert!(server.inbox.raised.is_empty());
            assert!(server.shell.is_none() && server.pane.is_none());
            // The server stays, and a link waiting for the next sign-in.
            assert_eq!(server.id, semaphore_ui::kit::story_server());
            assert!(server.inbox.pending_link.is_some());
            // The app's own.
            assert!(root.shell.is_some());
            assert!(root.inbox.sounds.is_some());
            assert_eq!(root.settings().sounds.volume, 30);
        });
        assert_eq!(rig.notifier.withdrawn(), [here("channel:ch:mention")]);
    }

    #[gpui_kit::test]
    fn a_late_event_of_a_dropped_server_does_nothing(cx: &mut TestAppContext) {
        let rig = app_rig(cx, false);
        let late = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                semaphore_ui::kit::emit_core_event(
                    &semaphore_ui::kit::story_server(),
                    &CoreEvent::Notify {
                        notification: os_notification(
                            "n-1",
                            "channel:ch",
                            NotificationKind::Mention,
                            channel_link(),
                        ),
                    },
                    cx,
                )
            });
        };
        // While it lives it hears its events itself.
        late(cx);
        assert_eq!(rig.notifier.shown_tags().len(), 1);
        let dropped = cx
            .update_window(rig.window, |_, window, cx| {
                let notifier = rig.root.read(cx).config.notifier.clone();
                let window = window.window_handle();
                rig.root.update(cx, |root, cx| {
                    let (time, clock) = (root.config.time, root.config.clock.clone());
                    let next = cx.new(|_| {
                        ServerRoot::new(
                            ServerId::try_from("00000000000000b0".to_owned()).unwrap(),
                            notifier,
                            window,
                            time,
                            clock,
                        )
                    });
                    std::mem::replace(&mut root.server_root, next).downgrade()
                })
            })
            .expect("window");
        cx.run_until_parked();
        assert!(dropped.upgrade().is_none(), "nothing else holds it");
        late(cx);
        assert_eq!(rig.notifier.shown_tags().len(), 1);
    }

    /// Core's events arrive a batch per wake, and a new sound stops the one playing.
    #[gpui_kit::test]
    fn a_call_cue_after_a_message_in_one_batch_is_the_last_sound(cx: &mut TestAppContext) {
        let rig = app_rig(cx, false);
        let sounds = Sounds::start(Arc::new(
            semaphore_media_livekit::audio::virtual_io::VirtualIo::new(),
        ));
        rig.root
            .update(cx, |root, _| root.inbox.sounds = Some(sounds));
        let mut notification = os_notification(
            "n-1",
            "channel:ch",
            NotificationKind::Mention,
            channel_link(),
        );
        notification.sound = Some(NotifySound::Mention);
        let cue = SoundCue::MicMuted;
        cx.update(|cx| {
            let server = semaphore_ui::kit::story_server();
            for event in [CoreEvent::Notify { notification }, CoreEvent::Sound { cue }] {
                semaphore_ui::kit::emit_core_event(&server, &event, cx);
            }
        });
        let asked = rig
            .root
            .read_with(cx, |root, _| root.inbox.sounds.as_ref().map(Sounds::asked));
        assert_eq!(
            asked,
            Some(vec![Sound::Notify(NotifySound::Mention), Sound::Cue(cue)])
        );
    }

    /// `tag` as the rig's server raises it.
    fn here(tag: &str) -> String {
        scoped_tag(&semaphore_ui::kit::story_server(), tag)
    }

    fn friend_request() -> FriendRequestAlert {
        FriendRequestAlert {
            friendship_id: "f".into(),
            tag: "friend-request:f".into(),
            title: "Ada".into(),
            body: "Sent you a friend request".into(),
            sender: Default::default(),
            sent_at_ms: 0,
        }
    }

    #[gpui_kit::test]
    fn a_friend_request_alert_opens_pending_on_a_click_and_is_withdrawn(cx: &mut TestAppContext) {
        let rig = app_rig(cx, true);
        deliver(
            cx,
            &rig,
            CoreEvent::FriendRequestNotify {
                request: friend_request(),
            },
        );
        assert_eq!(
            *rig.notifier.friend_requests.lock().unwrap(),
            [here("friend-request:f")]
        );
        cx.update_window(rig.window, |_, window, cx| {
            rig.root.update(cx, |root, cx| {
                root.notification_clicked(&here("friend-request:f"), window, cx)
            });
        })
        .expect("window");
        cx.run_until_parked();
        rig.root.read_with(cx, |root, cx| {
            let shell = root.shell.as_ref().expect("the shell");
            assert_eq!(shell.read(cx).nav().current(), &Route::Friends);
        });
        // The rig has no core, so no page is built: the tab is applied when one is.
        assert!(
            rig.root
                .read_with(cx, |root, cx| { root.u9_opens_on_pending(cx) })
        );
        deliver(
            cx,
            &rig,
            CoreEvent::WithdrawNotifications {
                tag: "friend-request:f".into(),
                read: None,
            },
        );
        assert!(rig.notifier.withdrawn().contains(&here("friend-request:f")));
        assert!(rig.root.read_with(cx, |root, cx| {
            root.server_root.read(cx).inbox.raised.is_empty()
        }));
    }

    #[gpui_kit::test]
    fn a_sound_only_event_plays_its_sound_and_shows_no_popup(cx: &mut TestAppContext) {
        let rig = app_rig(cx, false);
        let sounds = Sounds::start(Arc::new(
            semaphore_media_livekit::audio::virtual_io::VirtualIo::new(),
        ));
        rig.root
            .update(cx, |root, _| root.inbox.sounds = Some(sounds));
        cx.update(|cx| {
            semaphore_ui::kit::emit_core_event(
                &semaphore_ui::kit::story_server(),
                &CoreEvent::NotificationSound {
                    sound: NotifySound::Mention,
                },
                cx,
            )
        });
        assert_eq!(
            rig.root.read_with(cx, |root, _| {
                root.inbox
                    .sounds
                    .as_ref()
                    .map_or(0, Sounds::played_notifications)
            }),
            1
        );
        assert!(rig.notifier.shown_tags().is_empty(), "no pop-up");
    }
}

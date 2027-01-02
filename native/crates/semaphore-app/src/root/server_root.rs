//! What belongs to one server (#1575): its core and services, its id, its files, its conversation
//! pane, its inbox's data and notifications, its community settings, roles, moderation and admin
//! screens, its account screens (profile, sessions, Home), its ring and call moderation, the call
//! to rejoin, its pre-join, replays and clips. `AppRoot` keeps the window, the
//! route, the dock, the engine's call and the app's settings; it calls down into its one
//! [`ServerRoot`], which answers upward only with [`ServerEvent`]s and never updates `AppRoot`
//! itself.

use super::AppRoot;
use super::admin::AdminArea;
use super::community::CommunityAdmin;
use super::downloads::Download;
use super::e2ee::ServerE2ee;
use super::entrance::EntranceOpen;
use super::inbox::{mention_tag, popup_tag};
use super::media::MediaArea;
use super::moderation::Moderation;
use super::prejoin::PreJoinArea;
use super::rejoin::CallMemory;
use super::replay::Replay;
use super::roles::Roles;
use super::server_account::ServerAccount;
use super::server_calls::ServerCalls;
use crate::conversation::ConversationPane;
use crate::files::AppMedia;
use crate::services::Services;
use crate::settings::last_channel_scope;
use gpui_kit::*;
use semaphore_core::friends::online_count;
use semaphore_core::model::{
    FriendRequestAlert, LoadState, MessageLink, OsNotification, SessionState, ViewKey,
};
use semaphore_core::platform::{Clock, Notifier};
use semaphore_core::servers::{ServerId, scoped_tag};
use semaphore_core::{Core, CoreEvent};
use semaphore_ui::Shell;
use semaphore_ui::dms::{CreateDmDialog, DmHeader, DmHeaderState};
use semaphore_ui::kit::on_core_event;
use semaphore_ui::messages::TimeFormat;
use semaphore_ui::nav::{DeepLink, Route};
use semaphore_ui::notifications::{
    ChannelNotifyMenu, NotificationCenter, NotificationSettingsSection,
};
use semaphore_ui::shell::lounge::{DmAside, DmAsideState, InboxLeft, dm_in_call};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// What a [`ServerRoot`] asks of the app.
pub(super) enum ServerEvent {
    /// The DM header shows this conversation: the app adds what it offers there.
    DmHeaderShown {
        header: Entity<DmHeader>,
        dm_id: String,
    },
    /// A soundboard preview is decoded: the app plays it on this device's output.
    SoundPreviewReady { rate: u32, samples: Vec<i16> },
    /// An entrance sound's preview is decoded and cut: the app plays it on this device's output,
    /// at the soundboard's volume.
    EntrancePreviewReady { rate: u32, samples: Vec<i16> },
    /// The soundboard preview stops, if one plays.
    SoundPreviewStopped,
    /// Home's invite card was dismissed: the app saves that on this device.
    InviteCardDismissed,
    /// A clip of the library is to be saved: the app asks where, and writes it.
    ClipDownload(Download),
    /// A save under way here: a sign-out stops it, as it does the app's own downloads.
    StopOnSignOut(tokio::task::AbortHandle),
    /// This server's unread count changed: the app shows the badge.
    Badge(u32),
    /// The clips on their way changed: the transfer stack is the app's to draw.
    ClipRows,
    /// The capture dialog's sound switches changed: the app keeps the choice on this device.
    ClipSound(semaphore_replay::ClipSound),
    /// A notice's "See my devices": the app goes to this server's sessions.
    SeeDevices,
}

/// The inbox's views, data and notifications for one session with one server.
#[derive(Default)]
pub(super) struct ServerInbox {
    /// B14: the Lounge inbox's left island (All / Messages / Mentions).
    pub(super) inbox: Option<Entity<InboxLeft>>,
    /// B14: a conversation's right island (the other person, or the group's members).
    pub(super) aside: Option<Entity<DmAside>>,
    pub(super) header: Option<Entity<DmHeader>>,
    pub(super) centre: Option<Entity<NotificationCenter>>,
    pub(super) centre_open: bool,
    pub(super) loading_more: bool,
    pub(super) level: Option<Entity<ChannelNotifyMenu>>,
    pub(super) level_channel: Option<String>,
    pub(super) settings: Option<Entity<NotificationSettingsSection>>,
    pub(super) create_dm: Option<Entity<CreateDmDialog>>,
    pub(super) raised: HashMap<String, Raised>,
    pub(super) pending_link: Option<DeepLink>,
    /// Focus the composer when the DM is next drawn: it was just navigated to.
    pub(super) focus_dm: Rc<Cell<bool>>,
    pub(super) subscriptions: Vec<Subscription>,
}

/// One server: see the module.
pub struct ServerRoot {
    /// What this device calls this server, in events, file paths and notification tags.
    pub(super) id: ServerId,
    /// This device's notification switch for this server is off: nothing of it is raised,
    /// sounds or counts on the badge. What is unread still shows in its rows.
    pub(super) quiet: bool,
    /// Core and the transports, once they're built.
    pub(super) services: Option<Rc<Services>>,
    /// The file store's face for this server's files.
    pub(super) media: Option<Rc<AppMedia>>,
    /// This session's conversation pane, and what it asks of the app.
    pub(super) pane: Option<Entity<ConversationPane>>,
    pub(super) pane_subscription: Option<Subscription>,
    /// The session's shell, for the route the inbox follows.
    pub(super) shell: Option<Entity<Shell>>,
    /// The shell went somewhere while this server waited off screen.
    pub(super) navigated_away: bool,
    pub(super) inbox: ServerInbox,
    pub(super) community: CommunityAdmin,
    pub(super) roles: Roles,
    pub(super) moderation: Moderation,
    pub(super) entrance: Option<EntranceOpen>,
    pub(super) admin: AdminArea,
    pub(super) account: ServerAccount,
    /// This session's encrypted chats, once there is something to them.
    pub(super) e2ee: Option<ServerE2ee>,
    pub(super) calls: ServerCalls,
    /// What is known of the server's GIF service, and a refused privacy "off" sent again.
    pub(super) media_area: MediaArea,
    pub(super) prejoin: PreJoinArea,
    pub(super) replay: Replay,
    /// The call to rejoin after a restart. Outlives the session: looked for once a run.
    pub(super) call_memory: CallMemory,
    /// How times are shown, and core's clock.
    pub(super) time: TimeFormat,
    pub(super) clock: Arc<dyn Clock>,
    /// The OS's notifications, if the app has them.
    notifier: Option<Arc<dyn Notifier>>,
    pub(super) window: AnyWindowHandle,
}

impl EventEmitter<ServerEvent> for ServerRoot {}

/// An OS notification core raised, kept by its tag for a click.
#[derive(Debug, Clone)]
pub enum Raised {
    Message {
        id: String,
        link: MessageLink,
        parent_message_id: Option<String>,
    },
    /// An incoming friend request: a click opens Friends > Pending.
    FriendRequest,
}

/// The header for a DM: its row once the list has it, unavailable once the list says it isn't
/// there, loading meanwhile.
pub(super) fn header_state(core: &semaphore_core::Core, dm_id: &str) -> DmHeaderState {
    match core.dm(dm_id.to_owned()) {
        Some(row) => DmHeaderState::Ready(row),
        None => match core.dm_list().state {
            LoadState::Loading => DmHeaderState::Loading,
            LoadState::Ready | LoadState::Failed { .. } => DmHeaderState::Unavailable,
        },
    }
}

/// Hears the server's core events, the app before its [`ServerRoot`], until either is dropped, what
/// the server asks of the app, and redraws the app when the server says it changed.
pub(super) fn subscribe(server: &Entity<ServerRoot>, cx: &mut Context<AppRoot>) -> Subscription {
    let id = server.read(cx).id.clone();
    let of = id.clone();
    on_core_event(
        &id,
        cx.entity().downgrade(),
        move |root: &mut AppRoot, event: &semaphore_core::CoreEvent, cx| {
            root.on_server_core(&of, event, cx)
        },
        cx,
    );
    on_core_event(&id, server.downgrade(), ServerRoot::on_core, cx);
    Subscription::join(
        cx.subscribe(server, AppRoot::on_server_event),
        // Its dialogs and screens are drawn by the app.
        cx.observe(server, |_, _, cx| cx.notify()),
    )
}

impl ServerRoot {
    /// Hears nothing until [`subscribe`].
    pub(super) fn new(
        id: ServerId,
        notifier: Option<Arc<dyn Notifier>>,
        window: AnyWindowHandle,
        time: TimeFormat,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            id,
            services: None,
            media: None,
            pane: None,
            pane_subscription: None,
            e2ee: None,
            shell: None,
            navigated_away: false,
            inbox: ServerInbox::default(),
            community: CommunityAdmin::default(),
            roles: Roles::default(),
            moderation: Moderation::default(),
            entrance: None,
            admin: AdminArea::default(),
            account: ServerAccount::default(),
            calls: ServerCalls::default(),
            quiet: false,
            media_area: MediaArea::default(),
            prejoin: PreJoinArea::default(),
            replay: Replay::default(),
            call_memory: CallMemory::default(),
            time,
            clock,
            notifier,
            window,
        }
    }

    /// Turning it off takes down what is showing.
    pub(super) fn set_quiet(&mut self, quiet: bool) {
        self.quiet = quiet;
        if quiet && let Some(notifier) = &self.notifier {
            for (tag, _) in self.inbox.raised.drain() {
                notifier.withdraw(&tag);
            }
        }
    }

    pub(super) fn core(&self) -> Option<Arc<Core>> {
        self.services.as_ref().map(|services| services.core.clone())
    }

    /// `"<server URL> <user id>"` for the signed-in account; none while signed out.
    pub(super) fn account_scope(&self) -> Option<String> {
        let url = self.services.as_ref()?.backend.server_url()?;
        let SessionState::SignedIn { me } = self.core()?.session() else {
            return None;
        };
        Some(last_channel_scope(&url, &me.id))
    }

    /// Signed out: nothing of this server's files stays in memory.
    pub(super) fn clear_files(&self) {
        crate::files::store().clear(&self.id);
    }

    /// The session is over: its screens and notifications go. Core, the id and a link waiting for
    /// a sign-in stay.
    pub(super) fn end_session(&mut self, cx: &mut Context<Self>) {
        self.shell = None;
        self.pane = None;
        self.pane_subscription = None;
        self.drop_inbox();
        self.drop_account();
        self.dismiss_e2ee_toasts(cx);
        self.e2ee = None;
        self.drop_community(cx);
        self.drop_roles();
        self.drop_moderation();
        self.drop_admin();
        self.drop_prejoin();
        self.drop_replay(cx);
        self.drop_server_calls();
    }

    pub(super) fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.go_back(cx));
        }
    }

    /// Goes to `route` in the session's shell.
    pub(super) fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.navigate(route, cx));
        }
    }

    /// The window's toast queue.
    pub(super) fn toasts(&self) -> semaphore_ui::kit::Toasts {
        semaphore_ui::kit::Toasts::for_window(self.window)
    }

    /// What these areas do about a core event, called by the app at the point of its own handling
    /// where it always was.
    pub(super) fn manage_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        self.replay_on_core(event, cx);
        self.community_on_core(event, cx);
        self.roles_on_core(event, cx);
        self.moderation_on_core(event, cx);
        self.entrance_on_core(event, cx);
        self.admin_on_core(event, cx);
    }

    /// The level menu, for the shell's header once its channel's level is known.
    fn level_menu(&self) -> Option<AnyView> {
        self.inbox.level.clone().map(Into::into)
    }

    /// Signed out: the views go with the shell, and the session's OS notifications come down (they
    /// were this user's, and a click would act for whoever signs in next). Links stay.
    fn drop_inbox(&mut self) {
        let ServerInbox {
            raised,
            pending_link,
            focus_dm,
            ..
        } = std::mem::take(&mut self.inbox);
        if let Some(notifier) = &self.notifier {
            for tag in raised.keys() {
                notifier.withdraw(tag);
            }
        }
        self.inbox = ServerInbox {
            pending_link,
            focus_dm,
            ..ServerInbox::default()
        };
    }

    pub(super) fn on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::ViewChanged {
                view: ViewKey::DirectMessages,
            } => self.refresh_dms(cx),
            // The open community's list is in: its channels' levels can load.
            CoreEvent::ViewChanged {
                view: ViewKey::Channels { community_id },
            } if self.route(cx).as_ref().and_then(Route::community_id)
                == Some(community_id.as_str()) =>
            {
                self.load_channel_levels(community_id)
            }
            CoreEvent::ViewChanged {
                view: ViewKey::Notifications,
            } => {
                self.refresh_centre(cx);
                self.refresh_inbox(cx);
            }
            CoreEvent::ViewChanged {
                view: ViewKey::Friends | ViewKey::Voice,
            } => self.refresh_inbox(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Profile { .. },
            } => self.refresh_aside(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::NotificationSettings,
            } => {
                self.refresh_level_default(cx);
                self.refresh_settings(cx);
            }
            CoreEvent::ViewChanged {
                view: ViewKey::ChannelNotifyLevel { channel_id },
            } if self.inbox.level_channel.as_ref() == Some(channel_id) => self.refresh_level(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Badge,
            } => self.refresh_badge(cx),
            CoreEvent::Notify { notification } => self.raise(notification),
            CoreEvent::FriendRequestNotify { request } => self.raise_friend_request(request),
            CoreEvent::WithdrawNotifications { tag, .. } => {
                for key in [tag.clone(), mention_tag(tag)] {
                    let key = scoped_tag(&self.id, &key);
                    self.inbox.raised.remove(&key);
                    if let Some(notifier) = &self.notifier {
                        notifier.withdraw(&key);
                    }
                }
            }
            _ => {}
        }
    }

    fn raise(&mut self, notification: &OsNotification) {
        if self.quiet {
            return;
        }
        let tag = scoped_tag(&self.id, &popup_tag(notification));
        self.inbox.raised.insert(
            tag.clone(),
            Raised::Message {
                id: notification.id.clone(),
                link: notification.link.clone(),
                parent_message_id: notification.parent_message_id.clone(),
            },
        );
        if let Some(notifier) = &self.notifier {
            let mut shown = notification.clone();
            shown.tag = tag;
            if let Err(error) = notifier.show(shown) {
                log::info!("notification not shown: {error}");
            }
        }
    }

    /// Silent, as on every client.
    fn raise_friend_request(&mut self, request: &FriendRequestAlert) {
        if self.quiet {
            return;
        }
        let mut request = request.clone();
        request.tag = scoped_tag(&self.id, &request.tag);
        self.inbox
            .raised
            .insert(request.tag.clone(), Raised::FriendRequest);
        if let Some(notifier) = &self.notifier
            && let Err(error) = notifier.show_friend_request(request)
        {
            log::info!("notification not shown: {error}");
        }
    }

    /// The raised notifications, by tag, for the rig.
    pub fn raised(&self) -> &HashMap<String, Raised> {
        &self.inbox.raised
    }

    pub(super) fn refresh_dms(&mut self, cx: &mut Context<Self>) {
        self.refresh_inbox(cx);
        let (Some(core), Some(header)) = (self.core(), self.inbox.header.clone()) else {
            return;
        };
        if let Some(Route::DirectMessage { dm_group_id }) = self.route(cx) {
            let state = header_state(&core, &dm_group_id);
            header.update(cx, |header, cx| header.set_state(state, cx));
            // UI freeze: WU offers a group's "Add people" and "Leave".
            cx.emit(ServerEvent::DmHeaderShown {
                header,
                dm_id: dm_group_id,
            });
        }
    }

    /// The inbox's rows: core's DM list, its notifications (the Mentions tab) and its mention
    /// count (the badge's sum with the unread DMs, a DM counted once).
    pub(super) fn refresh_inbox(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(inbox)) = (self.core(), self.inbox.inbox.clone()) else {
            return;
        };
        let dms = core.dm_list();
        let notifications = core.notifications();
        let mentions = core.inbox_unread().mentions;
        let me = match core.session() {
            SessionState::SignedIn { me } => Some(me.id),
            _ => None,
        };
        let friends = core.friends();
        let friend_requests = friends.incoming.len() as u32;
        let friends_online = online_count(&friends);
        let in_call = dm_in_call(&core.voice());
        inbox.update(cx, |inbox, cx| {
            inbox.set_in_call(in_call, cx);
            inbox.set_dms(dms, me, cx);
            inbox.set_notifications(notifications, mentions, cx);
            inbox.set_friend_requests(friend_requests, cx);
            inbox.set_friends_online(friends_online, cx);
        });
        self.refresh_aside(cx);
    }

    /// The open conversation's right island: the other person (a 1:1) or the group's members.
    pub(super) fn refresh_aside(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(aside)) = (self.core(), self.inbox.aside.clone()) else {
            return;
        };
        let me = match core.session() {
            SessionState::SignedIn { me } => Some(me),
            _ => None,
        };
        let mut presence = None;
        let state = match self.route(cx) {
            Some(Route::DirectMessage { dm_group_id }) => match core.dm(dm_group_id) {
                Some(row) => {
                    if row.is_group {
                        presence = core.dm_presence(row.id.clone());
                    }
                    let profile = if row.is_group {
                        None
                    } else {
                        row.members
                            .first()
                            .map(|user| Box::new(core.profile(user.id.clone())))
                    };
                    DmAsideState::Ready {
                        row: Box::new(row),
                        profile,
                    }
                }
                None => match core.dm_list().state {
                    LoadState::Loading => DmAsideState::Loading,
                    LoadState::Ready | LoadState::Failed { .. } => DmAsideState::Missing,
                },
            },
            _ => DmAsideState::Missing,
        };
        aside.update(cx, |aside, cx| {
            aside.set_presence(presence, cx);
            aside.set_state(state, me, cx)
        });
    }

    pub(super) fn refresh_centre(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(centre)) = (self.core(), self.inbox.centre.clone()) else {
            return;
        };
        if !self.inbox.centre_open {
            return;
        }
        let list = core.notifications();
        let loading_more = self.inbox.loading_more;
        centre.update(cx, |centre, cx| centre.set_list(list, loading_more, cx));
    }

    pub(super) fn refresh_level(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(level), Some(channel_id)) = (
            self.core(),
            self.inbox.level.clone(),
            self.inbox.level_channel.clone(),
        ) else {
            return;
        };
        let view = core.channel_notify_level(channel_id);
        // Until the level is known the shell's own @ button stands in, which looks the same as the
        // menu's for the default level, rather than the menu's spinner.
        let loaded = !matches!(view.state, LoadState::Loading);
        level.update(cx, |level, cx| level.set_view(view, cx));
        let accessory = self.level_menu().filter(|_| loaded);
        if let Some(shell) = self.shell.clone() {
            shell.update(cx, |shell, cx| shell.set_header_accessory(accessory, cx));
        }
    }

    pub(super) fn refresh_level_default(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(level)) = (self.core(), self.inbox.level.clone()) else {
            return;
        };
        let default = core.notification_settings().settings.default_level;
        level.update(cx, |level, cx| level.set_default(default, cx));
    }

    pub(super) fn refresh_settings(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(section)) = (self.core(), self.inbox.settings.clone()) else {
            return;
        };
        let view = core.notification_settings();
        // In a frame of its own: this may run inside the window's own update (building the screens).
        let window = self.window;
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    section.update(cx, |section, cx| section.set_view(view, window, cx));
                })
                .ok();
        });
    }

    pub(super) fn refresh_badge(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        let count = if self.quiet { 0 } else { core.badge_count() };
        cx.emit(ServerEvent::Badge(count));
        self.refresh_inbox(cx);
    }

    pub(super) fn route(&self, cx: &App) -> Option<Route> {
        self.shell
            .as_ref()
            .map(|shell| shell.read(cx).nav().current().clone())
    }

    /// Loads the community's channels' notification levels in the background, for the dimming
    /// of muted ones. Core reads only those it doesn't know or a reconnect left stale.
    pub(super) fn load_channel_levels(&self, community_id: &str) {
        let Some(services) = &self.services else {
            return;
        };
        let (core, community_id) = (services.core.clone(), community_id.to_owned());
        services
            .exec
            .fire(async move { core.load_channel_levels(community_id).await });
    }
}

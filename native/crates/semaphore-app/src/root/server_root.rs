//! The inbox's data and notifications.

use super::AppRoot;
use super::inbox::{Inbox, popup_tag, tab_for_route};
use crate::conversation::ConversationPane;
use crate::sounds::Sounds;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::CoreEvent;
use semaphore_core::commands::social::user_is_idle;
use semaphore_core::friends::online_count;
use semaphore_core::model::{
    Conversation, FriendRequestAlert, LoadState, MessageLink, NotificationKind, NotifySound,
    OsNotification, SessionState, ViewKey,
};
use semaphore_core::platform::{CoreError, Tray as _};
use semaphore_core::servers::scoped_tag;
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
use semaphore_ui::shell::lounge::{
    DmAside, DmAsideEvent, DmAsideState, InboxLeft, InboxLeftEvent, InboxTab, dm_in_call,
};
use semaphore_ui::shell::{RouteSidebarProps, RouteSidebarSlot, ShellEvent};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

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

/// The tag a personal mention with `tag` is raised under.
pub(super) fn mention_tag(tag: &str) -> String {
    format!("{tag}:mention")
}

impl AppRoot {
    /// The level menu, for the shell's header once its channel's level is known.
    pub(super) fn level_menu(&self) -> Option<AnyView> {
        self.inbox.level.clone().map(Into::into)
    }

    /// Signed out: the views go with the shell, and the session's OS notifications come down (they
    /// were this user's, and a click would act for whoever signs in next). Links stay.
    pub(super) fn drop_inbox(&mut self) {
        let Inbox {
            raised,
            pending_link,
            sounds,
            focus_dm,
            last_input,
            idle,
            ..
        } = std::mem::take(&mut self.inbox);
        if let Some(notifier) = &self.config.notifier {
            for tag in raised.keys() {
                notifier.withdraw(tag);
            }
        }
        self.inbox = Inbox {
            pending_link,
            sounds,
            focus_dm,
            last_input,
            idle,
            ..Inbox::default()
        };
    }

    pub(super) fn inbox_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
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
            CoreEvent::NotificationSound { sound } => self.play(*sound),
            CoreEvent::WithdrawNotifications { tag, .. } => {
                for key in [tag.clone(), mention_tag(tag)] {
                    let key = scoped_tag(&self.server_id, &key);
                    self.inbox.raised.remove(&key);
                    if let Some(notifier) = &self.config.notifier {
                        notifier.withdraw(&key);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn raise(&mut self, notification: &OsNotification) {
        let tag = scoped_tag(&self.server_id, &popup_tag(notification));
        self.inbox.raised.insert(
            tag.clone(),
            Raised::Message {
                id: notification.id.clone(),
                link: notification.link.clone(),
                parent_message_id: notification.parent_message_id.clone(),
            },
        );
        if let Some(sound) = notification.sound {
            self.play(sound);
        }
        if let Some(notifier) = &self.config.notifier {
            let mut shown = notification.clone();
            shown.tag = tag;
            if let Err(error) = notifier.show(shown) {
                log::info!("notification not shown: {error}");
            }
        }
    }

    /// Silent, as on every client.
    pub(super) fn raise_friend_request(&mut self, request: &FriendRequestAlert) {
        let mut request = request.clone();
        request.tag = scoped_tag(&self.server_id, &request.tag);
        self.inbox
            .raised
            .insert(request.tag.clone(), Raised::FriendRequest);
        if let Some(notifier) = &self.config.notifier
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
            self.u9_dm_header_updated(&header, &dm_group_id, cx);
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
        let count = core.badge_count();
        if let Some(tray) = cx
            .try_global::<crate::desktop::DesktopShell>()
            .and_then(|shell| shell.tray())
        {
            let _ = tray.set_unread(count);
        }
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

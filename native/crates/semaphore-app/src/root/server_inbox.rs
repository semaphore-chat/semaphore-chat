//! The inbox's handlers that need only one server (#1575): the notification centre, the level
//! menu, the inbox's list, a conversation's right island and a new message's dialog.

use super::AppRoot;
use super::account::ProfileFrom;
use super::inbox::{community_read_toast, log_failure};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{Conversation, MessageLink};
use semaphore_ui::dms::{CreateDmDialog, CreateDmEvent, SEARCH_LIMIT};
use semaphore_ui::kit::ToastRequest;
use semaphore_ui::nav::Route;
use semaphore_ui::notifications::{
    ChannelNotifyEvent, ChannelNotifyMenu, NotificationCenter, NotificationEvent,
};
use semaphore_ui::shell::ShellEvent;
use semaphore_ui::shell::lounge::{DmAside, DmAsideEvent, InboxLeft, InboxLeftEvent, InboxTab};

impl AppRoot {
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

    pub(super) fn on_centre(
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

    /// Opens what a notification is about: its message (in its thread for a reply), or its
    /// conversation.
    pub(super) fn open_message_link(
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

    pub(super) fn on_level(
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

    pub(super) fn on_inbox_left(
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
    pub(super) fn set_inbox_loading_more(&mut self, loading: bool, cx: &mut Context<Self>) {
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
    pub(super) fn choose_inbox_tab(&mut self, tab: InboxTab, cx: &mut Context<Self>) {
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

    pub(super) fn on_dm_aside(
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

    pub(super) fn on_create_dm(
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
}

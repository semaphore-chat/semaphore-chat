//! The one inbox of several servers (#1575): what every server's core has, merged
//! (`semaphore_core::servers::merge`), drawn by the list of the server on screen. A row's doing
//! goes to its own server; opening one shows that server.

use super::inbox::log_failure;
use super::{AppRoot, Restore};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::Core;
use semaphore_core::model::{DmList, LoadState, NotificationList, SessionState};
use semaphore_core::servers::ServerId;
use semaphore_core::servers::merge::{self, ServerFriends, ServerInbox, ServerState, ServerUnread};
use semaphore_ui::kit::{ServerMark, ToastRequest};
use semaphore_ui::nav::Route;
use semaphore_ui::settings::{ServerPage, SettingsServer, SettingsServers};
use semaphore_ui::shell::ServerAction;
use semaphore_ui::shell::lounge::{InboxLeft, InboxLeftEvent, InboxServer, InboxServers, InboxTab};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

/// What the app keeps of the one inbox.
#[derive(Default)]
pub(super) struct CombinedInbox {
    pub(super) tab: InboxTab,
    /// How far down the list on screen goes; `None` for a list just opened.
    pub(super) shown_to: Option<i64>,
    /// The servers a page of older notifications is on its way from.
    loading: HashSet<ServerId>,
    /// Those whose last page failed.
    failed_pages: HashSet<ServerId>,
    /// Shared by every server's list, so that switching server leaves the list where it was.
    scroll: ScrollHandle,
}

impl CombinedInbox {
    /// A removed server has no page coming and none that failed.
    pub(super) fn forget(&mut self, server: &ServerId) {
        self.loading.remove(server);
        self.failed_pages.remove(server);
    }
}

/// One server as the combined screens read it, in the list's order.
pub(super) struct Source {
    pub(super) status: merge::ServerStatus,
    pub(super) mark: ServerMark,
    pub(super) core: Arc<Core>,
    /// The user signed in there; `None` while signed out or restoring.
    pub(super) me: Option<String>,
    pub(super) username: Option<String>,
}

impl AppRoot {
    /// Every server, in the list's order.
    pub(super) fn sources(&self, cx: &App) -> Vec<Source> {
        self.server_communities(cx)
            .into_iter()
            .filter_map(|(server, index, core)| {
                let core = core?;
                let me = match core.session() {
                    SessionState::SignedIn { me } => Some(me.id),
                    _ => None,
                };
                Some(Source {
                    mark: ServerMark {
                        name: server.server.name.clone().into(),
                        index,
                    },
                    status: server.server,
                    username: server.username,
                    core,
                    me,
                })
            })
            .collect()
    }

    /// The signed-in core of a server, on screen or waiting; `None` once it is gone or signed
    /// out, so that nothing asked of it is done anywhere else.
    pub(super) fn signed_in_core(&self, id: &ServerId, cx: &App) -> Option<Arc<Core>> {
        let core = self.server_root_of(id, cx)?.read(cx).core()?;
        matches!(core.session(), SessionState::SignedIn { .. }).then_some(core)
    }

    /// The badge's number over every server with notifications on.
    pub(super) fn combined_unread(&self, cx: &App) -> semaphore_core::model::InboxUnread {
        let cores = self.cores(cx);
        let servers: Vec<ServerUnread> = self
            .several
            .order
            .iter()
            .filter_map(|id| {
                let (_, core) = cores.iter().find(|(known, _)| known == id)?;
                Some(ServerUnread {
                    unread: core.inbox_unread(),
                    // Only the notification switch counts here.
                    server: merge::ServerStatus {
                        id: id.clone(),
                        name: String::new(),
                        state: ServerState::Online,
                        notifications: !self.is_quiet(id, cx),
                    },
                })
            })
            .collect();
        merge::badge_total(&servers)
    }

    /// The list of the server on screen.
    fn inbox_list(&self, cx: &App) -> Option<Entity<InboxLeft>> {
        self.server_root.read(cx).inbox.inbox.clone()
    }

    /// Whether the page on screen has the inbox's list beside it.
    fn inbox_on_screen(&self, cx: &App) -> bool {
        matches!(
            self.current_route(cx),
            Some(Route::DirectMessages | Route::DirectMessage { .. } | Route::Notifications)
        )
    }

    /// A server's first page of notifications is still on its way.
    fn first_page_pending(&self, source: &Source, cx: &App) -> bool {
        match source.me {
            Some(_) => matches!(source.core.notifications().state, LoadState::Loading),
            None => matches!(
                self.restore_of(&source.status.id, cx),
                Some(Restore::Running)
            ),
        }
    }

    /// Gives the list on screen every server's rows. Nothing while the list isn't on screen.
    pub(super) fn push_inbox(&mut self, cx: &mut Context<Self>) {
        if !self.has_several() || !self.inbox_on_screen(cx) {
            return;
        }
        let Some(list) = self.inbox_list(cx) else {
            return;
        };
        let sources = self.sources(cx);
        let pending = sources
            .iter()
            .any(|source| self.first_page_pending(source, cx));
        let mut inboxes = Vec::new();
        let mut servers = Vec::new();
        let (mut direct_messages, mut mentions) = (0u32, 0u32);
        let (mut friend_requests, mut friends_online) = (0u32, 0u32);
        for source in &sources {
            let core = &source.core;
            // Signed out, or still restoring: it has nothing to show, and nothing to ask.
            let (dms, notifications) = match source.me {
                Some(_) => (core.dm_list(), core.notifications()),
                None => (DmList::default(), NotificationList::default()),
            };
            direct_messages = dms
                .rows
                .iter()
                .fold(direct_messages, |sum, row| sum.saturating_add(row.unread));
            if source.me.is_some() {
                mentions = mentions.saturating_add(core.inbox_unread().mentions);
                let friends = ServerFriends {
                    server: source.status.clone(),
                    view: core.friends(),
                };
                let friends = friends.shown();
                friend_requests = friend_requests.saturating_add(friends.incoming.len() as u32);
                friends_online =
                    friends_online.saturating_add(semaphore_core::friends::online_count(&friends));
            }
            inboxes.push(ServerInbox {
                page_failed: self.several.inbox.failed_pages.contains(&source.status.id),
                server: source.status.clone(),
                dms,
                notifications,
            });
            servers.push(InboxServer {
                id: source.status.id.clone(),
                mark: source.mark.clone(),
                me: source.me.clone(),
                reached: source.status.state == ServerState::Online,
            });
        }
        let inbox = &mut self.several.inbox;
        let merged = merge::merge_inbox(inbox.tab, &inboxes, inbox.shown_to);
        // Not while a first page is on its way: its server's rows would then land above what
        // the list had already gone down to.
        if !pending {
            inbox.shown_to = merged.shown_to;
        }
        let (tab, loading, scroll) = (inbox.tab, !inbox.loading.is_empty(), inbox.scroll.clone());
        let in_call = self.call_core(cx).and_then(|core| {
            let dm = semaphore_ui::shell::lounge::dm_in_call(&core.voice())?;
            Some((self.call_server(cx), dm))
        });
        let view = InboxServers {
            current: self.server_id(cx),
            merged,
            servers,
            direct_messages,
            mentions,
            friend_requests,
            friends_online,
            in_call,
        };
        #[cfg(test)]
        {
            self.several.built.inbox += 1;
        }
        list.update(cx, |list, cx| {
            list.set_scroll(scroll);
            list.set_tab(tab, cx);
            list.set_loading_more(loading, cx);
            list.set_servers(Some(Rc::new(view)), cx);
        });
    }

    /// The inbox opened from the dock, or its tab changed: a list from the top.
    pub(super) fn show_inbox_tab(&mut self, tab: InboxTab, cx: &mut Context<Self>) {
        if self.several.inbox.tab != tab {
            self.several.inbox.tab = tab;
            self.several.inbox.shown_to = None;
        }
        self.push_inbox(cx);
    }

    /// The list of `from` asked for something.
    pub(super) fn on_inbox_event(
        &mut self,
        from: &ServerId,
        list: &Entity<InboxLeft>,
        event: &InboxLeftEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.has_several() {
            if let Some(server) = self.server_root_of(from, cx) {
                server.update(cx, |server, cx| {
                    server.on_inbox_left(list, event, window, cx)
                });
            }
            return;
        }
        match event {
            InboxLeftEvent::Tab(tab) => {
                let tab = *tab;
                self.several.inbox.shown_to = None;
                self.several.inbox.tab = tab;
                self.server_root
                    .update(cx, |server, cx| server.choose_inbox_tab(tab, cx));
                self.push_inbox(cx);
            }
            InboxLeftEvent::On { server, event } => {
                self.on_inbox_row(server, list, event, window, cx)
            }
            InboxLeftEvent::NewMessage => self.open_new_message(window, cx),
            InboxLeftEvent::OpenFriends => self.navigate(Route::Friends, cx),
            InboxLeftEvent::LoadMore => self.load_more_servers(window, cx),
            InboxLeftEvent::MarkAllRead => {
                for source in self.sources(cx) {
                    let (core, id) = (source.core, source.status.id);
                    let Some(services) = self.services_of(&id, cx) else {
                        continue;
                    };
                    if source.me.is_some() {
                        services.exec.fire(async move {
                            log_failure(
                                "marking every notification read",
                                core.mark_all_notifications_read().await,
                            )
                        });
                    }
                }
            }
            InboxLeftEvent::Retry => {
                for source in self.sources(cx) {
                    source.core.retry_failed();
                }
            }
            // A row's, without its server: never guessed at.
            InboxLeftEvent::OpenDm { .. }
            | InboxLeftEvent::OpenMention { .. }
            | InboxLeftEvent::DismissMention { .. } => {}
        }
    }

    /// A row's doing, on its own server. Opening one shows that server first.
    fn on_inbox_row(
        &mut self,
        id: &ServerId,
        list: &Entity<InboxLeft>,
        event: &InboxLeftEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.signed_in_core(id, cx).is_none() {
            return;
        }
        let opens = matches!(
            event,
            InboxLeftEvent::OpenDm { .. } | InboxLeftEvent::OpenMention { .. }
        );
        if opens && *id != self.server_id(cx) && !self.show_from_list(id, window, cx) {
            return;
        }
        let Some(server) = self.server_root_of(id, cx) else {
            return;
        };
        server.update(cx, |server, cx| {
            server.on_inbox_left(list, event, window, cx)
        });
    }

    /// Shows another server for something picked in a combined list, without landing on its own
    /// first page. `false` when it can't be shown yet.
    pub(super) fn show_from_list(
        &mut self,
        id: &ServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_show(id, cx) || !self.show_server(id, window, cx) {
            return false;
        }
        self.landed = true;
        true
    }

    /// Whether a waiting server has a screen to show: one not reached yet has only its retry
    /// screen, and this says so instead.
    pub(super) fn can_show(&mut self, id: &ServerId, cx: &mut Context<Self>) -> bool {
        // One that is too old has its own screen to show, which says so.
        if *id == self.server_id(cx)
            || !self.waits_unreached(id, cx)
            || matches!(self.restore_of(id, cx), Some(Restore::TooOld { .. }))
        {
            return true;
        }
        let message = format!("Can't reach {} yet", self.server_name(id, cx));
        self.toasts().show(ToastRequest::new(message), cx);
        false
    }

    /// "Load more": a page from every server the list waits for.
    fn load_more_servers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.several.inbox.loading.is_empty() {
            return;
        }
        let Some(wanted) = self
            .inbox_list(cx)
            .and_then(|list| Some(list.read(cx).servers()?.merged.load_more.clone()))
        else {
            return;
        };
        for id in wanted {
            let (Some(core), Some(services)) =
                (self.signed_in_core(&id, cx), self.services_of(&id, cx))
            else {
                continue;
            };
            self.several.inbox.loading.insert(id.clone());
            services.exec.run(
                window,
                cx,
                async move { core.load_more_notifications().await },
                move |this: &mut Self, result, _, cx| {
                    this.several.inbox.loading.remove(&id);
                    match &result {
                        Ok(_) => this.several.inbox.failed_pages.remove(&id),
                        Err(_) => this.several.inbox.failed_pages.insert(id.clone()),
                    };
                    log_failure("loading more notifications", result);
                    this.push_inbox(cx);
                },
            );
        }
        self.push_inbox(cx);
    }

    /// The settings list's groups, on the screen of the server on screen.
    pub(super) fn push_settings_servers(&mut self, cx: &mut Context<Self>) {
        if !self.has_several() {
            return;
        }
        let Some(screen) = self.account_settings() else {
            return;
        };
        let servers = self
            .sources(cx)
            .into_iter()
            .map(|source| SettingsServer {
                signed_in: source.me.is_some(),
                state: source.status.state.label().map(str::to_owned),
                id: source.status.id,
                mark: source.mark,
                username: source.username,
            })
            .collect();
        let current = self.server_id(cx);
        let note = merge::appearance_source(&self.server_name(&self.look_server(cx), cx));
        screen.update(cx, |screen, cx| {
            screen
                .appearance()
                .update(cx, |page, cx| page.set_note(Some(note.into()), cx));
            screen.set_servers(Some(SettingsServers { current, servers }), cx)
        });
    }

    /// Another server's page, picked in the settings list: shows that server, and opens the
    /// page on its own screens.
    pub(super) fn open_server_settings(
        &mut self,
        id: &ServerId,
        page: ServerPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match page {
            ServerPage::Name => return self.server_action(id, ServerAction::Rename, window, cx),
            ServerPage::Remove => return self.server_action(id, ServerAction::Remove, window, cx),
            _ => {}
        }
        if page == ServerPage::SignIn {
            if self.can_show(id, cx) {
                self.show_server(id, window, cx);
            }
            return;
        }
        if self.signed_in_core(id, cx).is_none() {
            return;
        }
        if *id != self.server_id(cx) && !self.show_from_list(id, window, cx) {
            return;
        }
        match page {
            ServerPage::Tab(tab) => {
                self.navigate(Route::Settings { tab }, cx);
                // Its screen may hold the tab already, with a phone's list over it.
                if let Some(screen) = self.account_settings() {
                    screen.update(cx, |screen, cx| screen.set_tab(tab, cx));
                }
            }
            ServerPage::Profile => {
                if let Some(SessionState::SignedIn { me }) =
                    self.core(cx).map(|core| core.session())
                {
                    self.navigate(Route::Profile { user_id: me.id }, cx);
                }
            }
            ServerPage::SignIn | ServerPage::Name | ServerPage::Remove => {}
        }
    }
}

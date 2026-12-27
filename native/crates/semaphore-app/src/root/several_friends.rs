//! The one friends page and "New message" with several servers (#1575): each server's people
//! under its own heading, and every doing on its own server's core.

use super::AppRoot;
use super::account::ProfileFrom;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::FriendsView;
use semaphore_core::platform::CoreError;
use semaphore_core::servers::ServerId;
use semaphore_core::servers::merge::{self, ServerFriends};
use semaphore_ui::dms::{CreateDmDialog, CreateDmEvent, SEARCH_LIMIT};
use semaphore_ui::friends::{
    AddFriendEvent, AddOutcome, FriendsEvent, FriendsPanel, FriendsServer, FriendsTab,
    failure_message,
};
use semaphore_ui::kit::ToastRequest;
use semaphore_ui::nav::Route;
use std::future::Future;

const FRIENDS_TOAST: &str = "friends-failed";

/// The "New message" dialog of several servers, and the server it starts on.
pub(super) struct NewMessage {
    pub(super) server: ServerId,
    pub(super) dialog: Entity<CreateDmDialog>,
    _subscription: Subscription,
}

impl AppRoot {
    /// Gives the friends page every server's lists.
    pub(super) fn feed_server_friends(
        &mut self,
        page: &Entity<FriendsPanel>,
        cx: &mut Context<Self>,
    ) {
        let servers: Vec<FriendsServer> = self
            .sources(cx)
            .into_iter()
            .map(|source| {
                // Signed out, or still restoring: nothing to show, and nothing to ask.
                let view = match source.me {
                    Some(_) => source.core.friends(),
                    None => FriendsView::default(),
                };
                let instance = self
                    .url_of(&source.status.id, cx)
                    .map(|url| super::server_label(&url))
                    .unwrap_or_default();
                FriendsServer {
                    friends: ServerFriends {
                        server: source.status,
                        view,
                    },
                    mark: source.mark,
                    username: source.username,
                    instance,
                    me: source.me,
                }
            })
            .collect();
        let merged = merge::merge_friends(
            FriendsTab::All,
            "",
            &servers
                .iter()
                .map(|server| server.friends.clone())
                .collect::<Vec<_>>(),
        );
        let current = self.server_id(cx);
        page.update(cx, |panel, cx| {
            panel.set_servers(servers, current, merged.state, cx)
        });
    }

    /// What a row, or the add search, asked of one server.
    pub(super) fn on_server_friends(
        &mut self,
        id: &ServerId,
        event: &FriendsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(services), Some(panel)) = (
            self.signed_in_core(id, cx),
            self.services_of(id, cx),
            self.u9.friends_panel(),
        ) else {
            return;
        };
        let exec = services.exec.clone();
        // Named from what the page showed when the person asked: the change may take the row
        // away.
        let failed = panel
            .read(cx)
            .server(id)
            .and_then(|server| failure_message(event, &server.friends.view));
        let change: std::pin::Pin<Box<dyn Future<Output = Result<(), CoreError>> + Send>> =
            match event.clone() {
                FriendsEvent::Accept { friendship_id } => {
                    Box::pin(async move { core.accept_friend_request(friendship_id).await })
                }
                FriendsEvent::Decline { friendship_id } => {
                    Box::pin(async move { core.decline_friend_request(friendship_id).await })
                }
                FriendsEvent::Cancel { friendship_id } => {
                    Box::pin(async move { core.cancel_friend_request(friendship_id).await })
                }
                FriendsEvent::Remove { friendship_id } => {
                    Box::pin(async move { core.remove_friend(friendship_id).await })
                }
                FriendsEvent::Block { user_id } => {
                    Box::pin(async move { core.block_user(user_id).await })
                }
                FriendsEvent::Unblock { user_id } => {
                    Box::pin(async move { core.unblock_user(user_id).await })
                }
                FriendsEvent::Message { user_id } => {
                    let (id, on_screen) = (id.clone(), self.server_id(cx));
                    exec.run(
                        window,
                        cx,
                        async move { core.create_dm(vec![user_id], None).await },
                        move |this: &mut Self, result, window, cx| match result {
                            // Shown only while the person is still on the page they asked
                            // from; else it is where their server's screens are next.
                            Ok(dm_id) => {
                                if this.server_id(cx) == on_screen && this.on_friends_page(cx) {
                                    this.open_server_dm(&id, dm_id, window, cx);
                                } else if this.signed_in_core(&id, cx).is_some()
                                    && let Some(server) = this.server_root_of(&id, cx)
                                {
                                    let route = Route::DirectMessage { dm_group_id: dm_id };
                                    server.update(cx, |server, cx| server.navigate(route, cx));
                                }
                            }
                            Err(error) => log::warn!("opening the DM failed: {error}"),
                        },
                    );
                    return;
                }
                FriendsEvent::OpenProfile { user_id } => {
                    if *id == self.server_id(cx) || self.show_from_list(id, window, cx) {
                        self.open_profile(user_id, ProfileFrom::Nowhere, window, cx);
                    }
                    return;
                }
                FriendsEvent::Add(AddFriendEvent::Search { query }) => {
                    let (id, asked) = (id.clone(), query.clone());
                    exec.run(
                        window,
                        cx,
                        async move { core.search_users(query, Some(SEARCH_LIMIT)).await },
                        move |_: &mut Self, result, _, cx| {
                            panel.update(cx, |panel, cx| {
                                // The search may have moved to another server meanwhile.
                                if panel.add_server().as_ref() == Some(&id) {
                                    let result = result.map_err(|error| error.line());
                                    panel.set_add_results(&asked, result, cx)
                                }
                            });
                        },
                    );
                    return;
                }
                FriendsEvent::Add(AddFriendEvent::Send { user_id }) => {
                    panel.update(cx, |panel, cx| {
                        panel.set_add_outcome(&user_id, AddOutcome::Sending, cx)
                    });
                    let (id, to) = (id.clone(), user_id.clone());
                    exec.run(
                        window,
                        cx,
                        async move { core.send_friend_request(user_id).await },
                        move |_: &mut Self, result, _, cx| {
                            let outcome = match result {
                                Ok(()) => AddOutcome::Sent,
                                Err(error) => AddOutcome::Failed(error.view()),
                            };
                            panel.update(cx, |panel, cx| {
                                if panel.add_server().as_ref() == Some(&id) {
                                    panel.set_add_outcome(&to, outcome, cx)
                                }
                            });
                        },
                    );
                    return;
                }
                FriendsEvent::AddFriend
                | FriendsEvent::AddServer(_)
                | FriendsEvent::Retry
                | FriendsEvent::On { .. } => return,
            };
        exec.run(window, cx, change, move |this: &mut Self, result, _, cx| {
            if let Err(error) = result {
                log::warn!("a change to a friend: {error}");
                if let Some(message) = failed {
                    let request = ToastRequest::new(message).id(FRIENDS_TOAST).danger();
                    this.toasts().show(request, cx);
                }
            }
        });
    }

    fn on_friends_page(&self, cx: &App) -> bool {
        self.shell
            .as_ref()
            .is_some_and(|shell| *shell.read(cx).nav().current() == Route::Friends)
    }

    /// A conversation of `id`'s, shown there.
    fn open_server_dm(
        &mut self,
        id: &ServerId,
        dm_group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.signed_in_core(id, cx).is_none() {
            return;
        }
        if *id != self.server_id(cx) && !self.show_from_list(id, window, cx) {
            return;
        }
        self.navigate(Route::DirectMessage { dm_group_id }, cx);
    }

    /// "New message" with several servers: on the server on screen, else the first signed in.
    pub(super) fn open_new_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on_screen = self.server_id(cx);
        let server = if self.signed_in_core(&on_screen, cx).is_some() {
            Some(on_screen)
        } else {
            self.sources(cx)
                .into_iter()
                .find(|source| source.me.is_some())
                .map(|source| source.status.id)
        };
        if let Some(server) = server {
            self.new_message_on(server, window, cx);
        }
    }

    /// A fresh dialog for `server`: nothing typed for another server goes to it.
    fn new_message_on(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let choices: Vec<(ServerId, String)> = self
            .sources(cx)
            .into_iter()
            .filter(|source| source.me.is_some())
            .map(|source| (source.status.id, source.status.name))
            .collect();
        let dialog = cx.new(|cx| CreateDmDialog::new(window, cx));
        dialog.update(cx, |dialog, cx| {
            dialog.set_servers(&choices, &server, window, cx);
            dialog.focus_field(window, cx)
        });
        let subscription = cx.subscribe_in(&dialog, window, Self::on_new_message);
        self.several.new_message = Some(NewMessage {
            server,
            dialog,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// The dialog's server signed out: it goes, and nothing of it is done anywhere else.
    pub(super) fn end_new_message(&mut self, cx: &mut Context<Self>) {
        let gone = self
            .several
            .new_message
            .as_ref()
            .is_some_and(|new| self.signed_in_core(&new.server, cx).is_none());
        if gone {
            self.several.new_message = None;
            cx.notify();
        }
    }

    pub(super) fn on_new_message(
        &mut self,
        dialog: &Entity<CreateDmDialog>,
        event: &CreateDmEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self
            .several
            .new_message
            .as_ref()
            .filter(|new| new.dialog == *dialog)
            .map(|new| new.server.clone())
        else {
            return;
        };
        match event {
            CreateDmEvent::Server(chosen) => {
                if *chosen != id {
                    self.new_message_on(chosen.clone(), window, cx);
                }
                return;
            }
            CreateDmEvent::Cancel => {
                self.several.new_message = None;
                cx.notify();
                return;
            }
            CreateDmEvent::Search { .. } | CreateDmEvent::Create { .. } => {}
        }
        let (Some(core), Some(services)) =
            (self.signed_in_core(&id, cx), self.services_of(&id, cx))
        else {
            return;
        };
        let dialog = dialog.clone();
        match event.clone() {
            CreateDmEvent::Search { query } => {
                let asked = query.clone();
                services.exec.run(
                    window,
                    cx,
                    async move { core.search_users(query, Some(SEARCH_LIMIT)).await },
                    move |_: &mut Self, result, _, cx| {
                        let picker = dialog.read(cx).picker().clone();
                        picker.update(cx, |picker, cx| {
                            picker.set_results(&asked, result.map_err(|e| e.line()), cx)
                        });
                    },
                );
            }
            CreateDmEvent::Create { user_ids, name } => {
                dialog.update(cx, |dialog, cx| dialog.set_busy(true, cx));
                services.exec.run(
                    window,
                    cx,
                    async move { core.create_dm(user_ids, name).await },
                    move |this: &mut Self, result, window, cx| {
                        // Cancelled, or another server was chosen, while it was on its way.
                        let current = this
                            .several
                            .new_message
                            .as_ref()
                            .is_some_and(|new| new.dialog == dialog);
                        if !current {
                            return;
                        }
                        match result {
                            Ok(dm_id) => {
                                this.several.new_message = None;
                                this.open_server_dm(&id, dm_id, window, cx);
                                cx.notify();
                            }
                            Err(error) => dialog.update(cx, |dialog, cx| {
                                dialog.set_busy(false, cx);
                                dialog.set_failed(Some(error.line()), cx);
                            }),
                        }
                    },
                );
            }
            CreateDmEvent::Cancel | CreateDmEvent::Server(_) => {}
        }
    }
}

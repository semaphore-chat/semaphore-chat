//! WU: the remaining routes and small flows: the connect screen's "set it up in a browser", the
//! register form's requirements, joining an invite with an existing account, `/friends`,
//! `/profile`, `/community/create`, a channel's search route and its paging, a DM group's "Add
//! people" and "Leave", the shortcut sheet and the web's global shortcuts. (`/notifications` is
//! the inbox's Mentions tab, B14.)
//!
//! - **Pages are per route.** `/friends` builds its screen when the route opens and drops it when
//!   it leaves, so nothing here reads core while it isn't on screen; it is fed from core on its
//!   `ViewChanged`.
//! - **Routes that are somewhere else.** `/profile` is this user's profile page, `/community/create`
//!   is Home with the form over it, and a channel's search route is that channel with its search
//!   panel open (once the pane shows the channel, so the panel searches the right conversation).
//!   `/friends` is its own page, as the web's `FriendsPage` is.
//! - **The connect notice and the register modes** are read from what the last probe said in core
//!   (`Core::server_info`) and from `Core::register_requirements`, and applied to the auth screen
//!   on each core event. Both setters are idempotent. The probe announces `ViewChanged
//!   { Session }` itself when its answer changes something, so the screen takes the answer of the
//!   event that announced it; it reads core rather than the app's own copy, which the probe's
//!   reply callback fills in a moment later.
//! - **The shortcut sheet** is rebuilt each time it opens: it takes the focus on its first draw,
//!   which is what closes it on Escape.
//! - **The web's global shortcuts** are key bindings onto actions this file answers: Alt+Up/Down
//!   walk the sidebar's channels or conversations as the web's `findNavTarget` does, Alt+Shift the
//!   unread ones, and Mod+/ (Ctrl+/) shows the sheet. Escape is the pane's, bound in the pane's own
//!   key context: it closes the side panel or marks the conversation read, after every dialog,
//!   menu, the search field, the composer and the message list have had their say.
//!
//! Signing out drops everything here: the pages, the dialogs and the sheet belong to a session.

use super::AppRoot;
use super::account::ProfileFrom;
use crate::conversation::EscapePane;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::cache::keys;
use semaphore_core::model::{ChannelKind, DmRow, SessionState, ViewKey};
use semaphore_core::{Core, CoreEvent};
use semaphore_ui::auth::{InviteJoinState, InviteScreen, SignInOptions};
use semaphore_ui::dms::names::dm_title;
use semaphore_ui::dms::picker::{SEARCH_LIMIT, UserPicker, UserPickerEvent};
use semaphore_ui::dms::{DmHeader, DmHeaderEvent};
use semaphore_ui::friends::{
    AddFriendEvent, AddOutcome, FriendsEvent, FriendsPanel, FriendsTab, failure_message,
};
use semaphore_ui::kit::{Alert, Button, Dialog, Severity, Speaker, ToastRequest, spacing};
use semaphore_ui::nav::Route;
use semaphore_ui::shortcuts::{ShortcutSheet, ShortcutSheetEvent};

/// The toast a failed friend action shows: one at a time, the latest replacing the last.
const FRIENDS_TOAST: &str = "friends-failed";

actions!(
    u9,
    [
        PrevChannel,
        NextChannel,
        PrevUnread,
        NextUnread,
        ToggleShortcutSheet
    ]
);

/// One global shortcut the keymap can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shortcut {
    PrevChannel,
    NextChannel,
    PrevUnread,
    NextUnread,
    Sheet,
}

/// A route's screen, and the subscription that carries its events to the app.
struct Page<V: 'static> {
    view: Entity<V>,
    _subscription: Subscription,
}

/// A group's "Add people": the DM it adds to, and the user search offered for it.
struct AddPeople {
    dm_id: String,
    picker: Entity<UserPicker>,
    busy: bool,
    failed: Option<String>,
    _subscription: Subscription,
}

/// What opening a route asks of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// Not ours, or already where it belongs.
    Ignore,
    Notifications,
    Friends,
    /// `/profile`: this user's own profile page.
    OwnProfile,
    /// `/community/create`: Home, with the form over it.
    CreateCommunity,
    /// A channel's search route: the channel, with its search panel open.
    ChannelSearch,
}

/// WU's state: what it has on screen. Gone with the session.
#[derive(Default)]
pub struct U9Area {
    friends: Option<Page<FriendsPanel>>,
    /// A friend request alert was clicked: the page opens on Pending.
    pending_requests: bool,
    add_people: Option<AddPeople>,
    sheet: Option<Page<ShortcutSheet>>,
    /// The window's key bindings and global action handlers are registered once.
    keys: bool,
    /// A channel's search route is open: its panel opens after the frame that draws the channel.
    search_pending: std::cell::Cell<bool>,
    /// The pane's search panel is this route's: leaving the route closes it.
    search_open: bool,
    /// What a screen reader hears about the navigation shortcuts, as the web's
    /// `ShortcutsProvider` says it.
    pub(super) announce: Speaker,
}

impl U9Area {
    /// Whether the friends page is open.
    pub(super) fn has_friends(&self) -> bool {
        self.friends.is_some()
    }

    pub(super) fn friends_panel(&self) -> Option<Entity<FriendsPanel>> {
        self.friends.as_ref().map(|page| page.view.clone())
    }
}

/// One row of the list the navigation shortcuts walk.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NavItem {
    id: String,
    /// The channel's or conversation's name: what the web announces after a step.
    label: String,
    unread: bool,
}

impl AppRoot {
    pub(super) fn u9_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        self.u9_bind_shortcuts(cx);
        self.u9_sync_auth(cx);
        match event {
            CoreEvent::ViewChanged {
                view: ViewKey::Session,
            } => {
                if !self.u9_signed_in(cx) {
                    self.u9_forget(cx);
                }
            }
            CoreEvent::ViewChanged {
                view: ViewKey::Friends,
            } => self.u9_feed_friends(cx),
            _ => {}
        }
    }

    pub(super) fn u9_navigated(
        &mut self,
        route: &Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.u9_bind_shortcuts(cx);
        // A channel's search route, and only it, has the pane's search panel open.
        if u9_plan(route) == Plan::ChannelSearch {
            self.u9.search_pending.set(true);
        } else if self.u9.search_open {
            self.u9.search_open = false;
            if let Some(pane) = self.pane(cx)
                && pane.read(cx).side_panel_kind() == "search"
            {
                pane.update(cx, |pane, cx| pane.close_side(cx));
            }
        }
        // A page lives while its route is open.
        if u9_plan(route) != Plan::Friends {
            self.u9.friends = None;
        }
        match u9_plan(route) {
            Plan::Ignore => {}
            // B14: `/notifications` is the inbox's Mentions tab now, not a page of its own.
            Plan::Notifications => {}
            Plan::Friends => {
                // As the old sidebar's Friends tab: requests come with no event, so read them.
                for (_, core) in self.cores(cx) {
                    core.invalidate(&keys::op(keys::FRIENDS));
                }
                self.u9_open_friends(window, cx);
            }
            Plan::OwnProfile => {
                if let Some(me) = self.u9_me(cx) {
                    self.shell_navigate(Route::Profile { user_id: me }, cx);
                }
            }
            Plan::CreateCommunity => {
                // The form is a card over Home, as the web's page over the community list.
                self.shell_navigate(Route::Home, cx);
                self.open_create_community(window, cx);
            }
            Plan::ChannelSearch => {}
        }
    }

    /// A channel's search route: the pane's search panel, unless it is already what the panel
    /// shows.
    fn u9_open_search(
        &mut self,
        pane: Option<Entity<crate::conversation::ConversationPane>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = pane else {
            return;
        };
        if !matches!(self.u9_route(cx), Some(Route::ChannelSearch { .. })) {
            return;
        }
        if pane.read(cx).side_panel_kind() != "search" {
            pane.update(cx, |pane, cx| pane.toggle_search(window, cx));
        }
        self.u9.search_open = true;
    }

    /// The route's content when it's WU's; `None` otherwise.
    pub(super) fn u9_content(&self, route: &Route, _cx: &App) -> Option<AnyElement> {
        match route {
            Route::Friends => self.u9.friends.as_ref().map(|page| {
                // The panel fills the shell's centre island, which draws the surface and corners.
                div()
                    .id("friends-page")
                    .size_full()
                    .child(page.view.clone())
                    .into_any_element()
            }),
            _ => None,
        }
    }

    pub(super) fn u9_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // Registered during the draw, so it runs once this frame is done: the frame that shows
        // the channel has given the composer the focus by then, and the panel keeps the caret.
        if self.u9.search_pending.replace(false) {
            let root = cx.entity().downgrade();
            let pane = self.pane(cx);
            cx.defer(move |cx| {
                let Some(window) = cx.active_window() else {
                    return;
                };
                window
                    .update(cx, |_, window, cx| {
                        root.update(cx, |root, cx| root.u9_open_search(pane, window, cx))
                            .ok();
                    })
                    .ok();
            });
        }
        let mut overlays: Vec<AnyElement> = Vec::new();
        if let Some(sheet) = &self.u9.sheet {
            overlays.push(sheet.view.clone().into_any_element());
        }
        if let Some(add) = &self.u9.add_people {
            overlays.push(add_people_dialog(add, cx));
        }
        overlays
    }

    /// `AuthEvent::OpenInBrowser`: open `url` with the system's link handler.
    pub(super) fn u9_open_in_browser(&mut self, url: String, cx: &mut Context<Self>) {
        crate::open_url(&url, cx);
    }

    /// `DmHeaderEvent::AddPeople` and `DmHeaderEvent::Leave`.
    pub(super) fn u9_dm_header(
        &mut self,
        event: &DmHeaderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dm_id) = self.u9_open_dm(cx) else {
            return;
        };
        match event {
            DmHeaderEvent::AddPeople => self.u9_open_add_people(dm_id, window, cx),
            DmHeaderEvent::Leave => self.u9_leave_group(dm_id, window, cx),
            _ => {}
        }
    }

    /// `InviteEvent::Accept` on the invite page: `true` when it was handled (signed in: joined with
    /// this account through `Core::accept_invite` and `InviteScreen::set_join`), `false` to keep the
    /// signed-out path (register with the code).
    pub(super) fn u9_accept_invite(
        &mut self,
        screen: &Entity<InviteScreen>,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return false;
        };
        if !matches!(core.session(), SessionState::SignedIn { .. }) {
            return false;
        }
        screen.update(cx, |screen, cx| {
            screen.set_join(InviteJoinState::Joining, cx)
        });
        let code = code.to_owned();
        let screen = screen.clone();
        self.run_for_server(
            &exec,
            window,
            cx,
            async move { core.accept_invite(code).await },
            move |_, result, _, cx| {
                let join = match result {
                    Ok(join) => InviteJoinState::Joined(join),
                    Err(error) => InviteJoinState::Failed(error.line()),
                };
                screen.update(cx, |screen, cx| screen.set_join(join, cx));
            },
        );
        true
    }

    /// The open DM's header was given its state: offer the group actions
    /// (`DmHeader::set_group_actions`) when it's a group.
    pub(super) fn u9_dm_header_updated(
        &mut self,
        header: &Entity<DmHeader>,
        dm_group_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core(cx) else {
            return;
        };
        let row = core.dm(dm_group_id.to_owned());
        let group = u9_is_group(row.as_ref());
        header.update(cx, |header, cx| header.set_group_actions(group, cx));
    }

    // ---- The auth screen. ----

    /// The connect screen's notice and what the sign-in card offers for registering, from what the
    /// last probe said and from core. Both are idempotent: the screen keeps the last answer. The
    /// probe's answer is core's, not the app's copy: its `ViewChanged { Session }` arrives before
    /// the probe's reply callback runs, so the app's copy can still be the one before it.
    fn u9_sync_auth(&mut self, cx: &mut Context<Self>) {
        let Some(auth) = self.auth.clone() else {
            return;
        };
        let core = self.core(cx);
        let notice = core
            .as_ref()
            .and_then(|core| core.server_info())
            .filter(|info| info.needs_setup)
            .map(|info| info.url.clone());
        let options = core
            .as_ref()
            .and_then(|core| core.server_info())
            .map(|info| SignInOptions {
                password: info.password_sign_in,
                provider_button: info.provider.map(|provider| provider.button_text),
            })
            .unwrap_or_default();
        let requirements = core.map(|core| core.register_requirements());
        auth.update(cx, |auth, cx| {
            auth.set_setup_needed(notice, cx);
            auth.set_sign_in_options(options, cx);
            if let Some(requirements) = requirements {
                auth.set_register_requirements(requirements, cx);
            }
        });
    }

    // ---- Routes to other areas. ----

    fn u9_signed_in(&self, cx: &App) -> bool {
        self.core(cx)
            .is_some_and(|core| matches!(core.session(), SessionState::SignedIn { .. }))
    }

    /// This user's id, while signed in.
    fn u9_me(&self, cx: &App) -> Option<String> {
        match self.core(cx)?.session() {
            SessionState::SignedIn { me } => Some(me.id),
            _ => None,
        }
    }

    /// The route on screen.
    fn u9_route(&self, cx: &App) -> Option<Route> {
        self.shell
            .as_ref()
            .map(|shell| shell.read(cx).nav().current().clone())
    }

    /// The open DM, from the route.
    fn u9_open_dm(&self, cx: &App) -> Option<String> {
        match self.u9_route(cx)? {
            Route::DirectMessage { dm_group_id } => Some(dm_group_id),
            _ => None,
        }
    }

    // ---- `/friends`. ----

    fn u9_open_friends(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.u9.friends.is_none() {
            let time = self.config.time;
            let panel = cx.new(FriendsPanel::new);
            let instance = self
                .server
                .as_ref()
                .map(|(url, _)| super::server_label(url))
                .unwrap_or_default();
            let me: Vec<String> = self.u9_me(cx).into_iter().collect();
            panel.update(cx, |panel, cx| {
                panel.set_clock(time.now, cx);
                panel.set_time(time, cx);
                panel.set_instance(instance, cx);
                panel.set_excluded(me, cx);
            });
            let subscription = cx.subscribe_in(&panel, window, Self::u9_on_friends);
            self.u9.friends = Some(Page {
                view: panel,
                _subscription: subscription,
            });
        }
        if std::mem::take(&mut self.u9.pending_requests) {
            self.u9_show_pending_requests(cx);
        }
        self.u9_feed_friends(cx);
    }

    /// Friends on its Pending tab, now or as the page opens.
    pub(super) fn u9_show_pending_requests(&mut self, cx: &mut Context<Self>) {
        match self.u9.friends.as_ref().map(|page| page.view.clone()) {
            Some(panel) => panel.update(cx, |panel, cx| panel.set_tab(FriendsTab::Pending, cx)),
            None => self.u9.pending_requests = true,
        }
    }

    /// Whether the page is on Pending, or will be when it opens. For the rig.
    #[cfg(test)]
    pub(super) fn u9_opens_on_pending(&self, cx: &App) -> bool {
        match &self.u9.friends {
            Some(page) => page.view.read(cx).tab() == FriendsTab::Pending,
            None => self.u9.pending_requests,
        }
    }

    pub(super) fn u9_feed_friends(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.u9.friends.as_ref().map(|page| page.view.clone()) else {
            return;
        };
        if self.has_several() {
            self.feed_server_friends(&page, cx);
            return;
        }
        let Some(core) = self.core(cx) else {
            return;
        };
        let view = core.friends();
        page.update(cx, |panel, cx| panel.set_view(view, cx));
    }

    pub(super) fn u9_on_friends(
        &mut self,
        _: &Entity<FriendsPanel>,
        event: &FriendsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FriendsEvent::On { server, event } => {
                self.on_server_friends(server, event, window, cx);
                return;
            }
            FriendsEvent::Retry if self.has_several() => {
                for source in self.sources(cx) {
                    source.core.retry_failed();
                }
                return;
            }
            // Every row's event names its server with several: one that doesn't is never
            // guessed at.
            _ if self.has_several() => return,
            _ => {}
        }
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        // Named from what the page showed when the user asked: the change may take the row away.
        let failed = self
            .u9
            .friends
            .as_ref()
            .and_then(|page| failure_message(event, page.view.read(cx).view()));
        match event.clone() {
            FriendsEvent::Message { user_id } => self.run_for_server(
                &exec,
                window,
                cx,
                async move { core.create_dm(vec![user_id], None).await },
                |this, result, _, cx| match result {
                    Ok(dm_id) => {
                        this.shell_navigate(Route::DirectMessage { dm_group_id: dm_id }, cx)
                    }
                    Err(error) => log::warn!("opening the DM failed: {error}"),
                },
            ),
            FriendsEvent::Accept { friendship_id } => self.u9_friend_change(
                failed,
                "accepting a friend request",
                async move { core.accept_friend_request(friendship_id).await },
                window,
                cx,
            ),
            FriendsEvent::Decline { friendship_id } => self.u9_friend_change(
                failed,
                "declining a friend request",
                async move { core.decline_friend_request(friendship_id).await },
                window,
                cx,
            ),
            FriendsEvent::Cancel { friendship_id } => self.u9_friend_change(
                failed,
                "canceling a friend request",
                async move { core.cancel_friend_request(friendship_id).await },
                window,
                cx,
            ),
            FriendsEvent::Remove { friendship_id } => self.u9_friend_change(
                failed,
                "removing a friend",
                async move { core.remove_friend(friendship_id).await },
                window,
                cx,
            ),
            // One call: the server ends the friendship and any request with the block.
            FriendsEvent::Block { user_id } => self.u9_friend_change(
                failed,
                "blocking a user",
                async move { core.block_user(user_id).await },
                window,
                cx,
            ),
            FriendsEvent::Unblock { user_id } => self.u9_friend_change(
                failed,
                "unblocking a user",
                async move { core.unblock_user(user_id).await },
                window,
                cx,
            ),
            FriendsEvent::AddFriend => {}
            FriendsEvent::Add(AddFriendEvent::Search { query }) => {
                let Some(panel) = self.u9.friends.as_ref().map(|page| page.view.clone()) else {
                    return;
                };
                let asked = query.clone();
                self.run_for_server(
                    &exec,
                    window,
                    cx,
                    async move { core.search_users(query, Some(SEARCH_LIMIT)).await },
                    move |_, result, _, cx| {
                        panel.update(cx, |panel, cx| {
                            panel.set_add_results(&asked, result.map_err(|error| error.line()), cx)
                        });
                    },
                );
            }
            FriendsEvent::Add(AddFriendEvent::Send { user_id }) => {
                let Some(panel) = self.u9.friends.as_ref().map(|page| page.view.clone()) else {
                    return;
                };
                panel.update(cx, |panel, cx| {
                    panel.set_add_outcome(&user_id, AddOutcome::Sending, cx)
                });
                let to = user_id.clone();
                self.run_for_server(
                    &exec,
                    window,
                    cx,
                    async move { core.send_friend_request(user_id).await },
                    move |_, result, _, cx| {
                        let outcome = match result {
                            Ok(()) => AddOutcome::Sent,
                            Err(error) => AddOutcome::Failed(error.view()),
                        };
                        panel.update(cx, |panel, cx| panel.set_add_outcome(&to, outcome, cx));
                    },
                );
            }
            FriendsEvent::OpenProfile { user_id } => {
                self.open_profile(user_id, ProfileFrom::Nowhere, window, cx)
            }
            FriendsEvent::Retry => core.retry_failed(),
            FriendsEvent::On { .. } | FriendsEvent::AddServer(_) => {}
        }
    }

    /// Runs a friend change; a failure is logged and toasted (`failed`, from `failure_message`).
    fn u9_friend_change(
        &mut self,
        failed: Option<String>,
        what: &'static str,
        work: impl std::future::Future<Output = Result<(), semaphore_core::platform::CoreError>>
        + Send
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(exec) = self.services(cx).map(|services| services.exec.clone()) else {
            return;
        };
        self.run_for_server(&exec, window, cx, work, move |this, result, _, cx| {
            if let Err(error) = result {
                log::warn!("{what}: {error}");
                if let Some(message) = failed {
                    let request = ToastRequest::new(message).id(FRIENDS_TOAST).danger();
                    this.toasts().show(request, cx);
                }
            }
        });
    }

    // ---- A DM group: "Add people" and "Leave group". ----

    fn u9_open_add_people(&mut self, dm_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core(cx) else {
            return;
        };
        let picker = cx.new(|cx| UserPicker::new("add-people", "People", true, window, cx));
        // The people already in it, and this user, are not offered again.
        let mut excluded: Vec<String> = core
            .dm(dm_id.clone())
            .map(|row| row.members.iter().map(|user| user.id.clone()).collect())
            .unwrap_or_default();
        excluded.extend(self.u9_me(cx));
        picker.update(cx, |picker, cx| {
            picker.set_excluded(excluded, cx);
            picker.focus_field(window, cx);
        });
        self.u9.add_people = Some(AddPeople {
            dm_id,
            picker: picker.clone(),
            busy: false,
            failed: None,
            _subscription: cx.subscribe_in(&picker, window, Self::u9_on_add_people),
        });
        cx.notify();
    }

    fn u9_on_add_people(
        &mut self,
        picker: &Entity<UserPicker>,
        event: &UserPickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let UserPickerEvent::Search { query } = event.clone() else {
            return;
        };
        let asked = query.clone();
        let picker = picker.clone();
        self.run_for_server(
            &exec,
            window,
            cx,
            async move { core.search_users(query, Some(SEARCH_LIMIT)).await },
            move |_, result, _, cx| {
                picker.update(cx, |picker, cx| {
                    picker.set_results(&asked, result.map_err(|error| error.line()), cx)
                });
            },
        );
    }

    /// "Add": the people picked join the group, and the dialog closes when the server agrees.
    fn u9_add_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let Some(add) = &mut self.u9.add_people else {
            return;
        };
        let ids: Vec<String> = add
            .picker
            .read(cx)
            .picked()
            .iter()
            .map(|user| user.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let dm_id = add.dm_id.clone();
        add.busy = true;
        add.failed = None;
        self.run_for_server(
            &exec,
            window,
            cx,
            async move { core.add_dm_members(dm_id, ids).await },
            |this, result, _, cx| {
                match result {
                    Ok(()) => this.u9.add_people = None,
                    Err(error) => {
                        if let Some(add) = &mut this.u9.add_people {
                            add.busy = false;
                            add.failed = Some(error.line());
                        }
                    }
                }
                cx.notify();
            },
        );
    }

    fn u9_leave_group(&mut self, dm_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(exec)) = (
            self.core(cx),
            self.services(cx).map(|services| services.exec.clone()),
        ) else {
            return;
        };
        self.run_for_server(
            &exec,
            window,
            cx,
            async move { core.leave_dm(dm_id).await },
            |this, result, _, cx| match result {
                Ok(()) => this.shell_navigate(Route::DirectMessages, cx),
                Err(error) => log::warn!("leaving the group: {error}"),
            },
        );
    }

    // ---- Shortcuts. ----

    /// Binds the web's global shortcuts and their handlers, once for the run.
    fn u9_bind_shortcuts(&mut self, cx: &mut Context<Self>) {
        if self.u9.keys {
            return;
        }
        self.u9.keys = true;
        let root = cx.entity().downgrade();
        cx.bind_keys([
            KeyBinding::new("alt-up", PrevChannel, None),
            KeyBinding::new("alt-down", NextChannel, None),
            KeyBinding::new("alt-shift-up", PrevUnread, None),
            KeyBinding::new("alt-shift-down", NextUnread, None),
            // Mod is Ctrl here, as `ShortcutKey::Mod` says; Shift as well, since some layouts
            // need it to type "/".
            KeyBinding::new("ctrl-/", ToggleShortcutSheet, None),
            KeyBinding::new("ctrl-shift-/", ToggleShortcutSheet, None),
            // Escape belongs to the pane, in the context its root carries
            // (`ConversationPane`, `conversation.rs`), never to a context-free binding: one of
            // those outranks every focused view's own, so the dialogs', the menus', the search
            // field's, the composer's and the message list's Escape would stop working. Inside
            // the pane the deepest context takes the key first and the event only travels
            // outward while it is still propagating, so the pane's Escape runs after all of
            // those: it closes the side panel, or marks the conversation read.
            KeyBinding::new("escape", EscapePane, Some("ConversationPane")),
        ]);
        let listener = root.clone();
        gpui_kit::App::on_action::<PrevChannel>(cx, move |_: &PrevChannel, cx| {
            u9_dispatch(cx, &listener, Shortcut::PrevChannel)
        });
        let listener = root.clone();
        gpui_kit::App::on_action::<NextChannel>(cx, move |_: &NextChannel, cx| {
            u9_dispatch(cx, &listener, Shortcut::NextChannel)
        });
        let listener = root.clone();
        gpui_kit::App::on_action::<PrevUnread>(cx, move |_: &PrevUnread, cx| {
            u9_dispatch(cx, &listener, Shortcut::PrevUnread)
        });
        let listener = root.clone();
        gpui_kit::App::on_action::<NextUnread>(cx, move |_: &NextUnread, cx| {
            u9_dispatch(cx, &listener, Shortcut::NextUnread)
        });
        gpui_kit::App::on_action::<ToggleShortcutSheet>(cx, move |_: &ToggleShortcutSheet, cx| {
            u9_dispatch(cx, &root, Shortcut::Sheet)
        });
    }

    /// The push to talk key, while a push to talk call is connected.
    fn u9_talk_key(&self, cx: &App) -> Option<String> {
        (self.ptt_setting() && self.ptt_call(cx).0)
            .then(|| self.configured_ptt_key())
            .flatten()
    }

    /// A dialog or menu is open. The participant menu is no kit layer, so it is asked for here.
    pub(super) fn u9_layer_open(&self, window: &Window, cx: &App) -> bool {
        semaphore_ui::kit::layer_open(window, cx) || self.server_root.read(cx).calls.menu.is_some()
    }

    fn u9_run_shortcut(&mut self, shortcut: Shortcut, window: &mut Window, cx: &mut Context<Self>) {
        match shortcut {
            Shortcut::PrevChannel => self.u9_step(-1, false, cx),
            Shortcut::NextChannel => self.u9_step(1, false, cx),
            Shortcut::PrevUnread => self.u9_step(-1, true, cx),
            Shortcut::NextUnread => self.u9_step(1, true, cx),
            Shortcut::Sheet => self.u9_toggle_sheet(window, cx),
        }
    }

    /// Walks the sidebar's channels (in a community) or conversations (in the DM area), as the
    /// web's `findNavTarget` does: `direction` places, wrapping, skipping what is read when
    /// `unread_only`, and nothing when that lands on the conversation on screen.
    fn u9_step(&mut self, direction: i32, unread_only: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core(cx) else {
            return;
        };
        let Some(route) = self.u9_route(cx) else {
            return;
        };
        // The web has no sidebar to walk outside a community's channels or the DM area, and then
        // says nothing at all.
        let channel_area = matches!(route, Route::Channel { .. } | Route::ChannelSearch { .. });
        let dm_area = matches!(route, Route::DirectMessages | Route::DirectMessage { .. });
        if !channel_area && !dm_area {
            return;
        }
        let (items, current) = u9_nav_items(&core, &route);
        let Some(target) = u9_step_target(&items, current.as_deref(), direction, unread_only)
        else {
            // The web's `navigate`: only an unread-only step that found nothing says so.
            if unread_only {
                let text = if dm_area {
                    "No unread conversations"
                } else {
                    "No unread channels"
                };
                if self.u9.announce.say(text) {
                    cx.notify();
                }
            }
            return;
        };
        let text = if target.unread {
            format!("{}, unread", target.label)
        } else {
            target.label.clone()
        };
        if self.u9.announce.say(text) {
            cx.notify();
        }
        let target = target.id.clone();
        match &route {
            Route::Channel { community_id, .. } | Route::ChannelSearch { community_id, .. } => self
                .shell_navigate(
                    Route::Channel {
                        community_id: community_id.clone(),
                        channel_id: target,
                    },
                    cx,
                ),
            Route::DirectMessages | Route::DirectMessage { .. } => self.shell_navigate(
                Route::DirectMessage {
                    dm_group_id: target,
                },
                cx,
            ),
            _ => {}
        }
    }

    pub(super) fn u9_toggle_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.u9.sheet.is_some() {
            self.u9.sheet = None;
            cx.notify();
            return;
        }
        let sheet = cx.new(|cx| ShortcutSheet::new(window, cx));
        let subscription = cx.subscribe_in(&sheet, window, Self::u9_on_sheet);
        self.u9.sheet = Some(Page {
            view: sheet,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn u9_on_sheet(
        &mut self,
        _: &Entity<ShortcutSheet>,
        _: &ShortcutSheetEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.u9.sheet = None;
        cx.notify();
    }

    /// Signing out: nothing of this session's stays here.
    fn u9_forget(&mut self, cx: &mut Context<Self>) {
        self.u9.friends = None;
        self.u9.pending_requests = false;
        self.u9.add_people = None;
        self.u9.sheet = None;
        cx.notify();
    }
}

/// The key a shortcut is bound to, as the settings store a talk key.
fn u9_key(shortcut: Shortcut) -> &'static str {
    match shortcut {
        Shortcut::PrevChannel | Shortcut::PrevUnread => "up",
        Shortcut::NextChannel | Shortcut::NextUnread => "down",
        Shortcut::Sheet => "/",
    }
}

/// The web's rule: the talk key of a push-to-talk call is never a shortcut, whatever modifiers
/// are held. `talk_key` is `None` outside such a call.
fn u9_is_talk_key(shortcut: Shortcut, talk_key: Option<&str>) -> bool {
    talk_key == Some(u9_key(shortcut))
}

/// Whether a shortcut would change what is behind an open dialog or menu. The sheet's own key
/// still toggles it, since the sheet is one of those dialogs.
fn u9_behind_layer(shortcut: Shortcut, layer_open: bool) -> bool {
    layer_open && shortcut != Shortcut::Sheet
}

/// Runs a shortcut on the app root. A keystroke's action arrives without the window, and a window
/// cannot be borrowed again inside a frame, so this takes it once the frame is done.
fn u9_dispatch(cx: &mut App, root: &WeakEntity<AppRoot>, shortcut: Shortcut) {
    let talk_key = root
        .upgrade()
        .and_then(|root| root.read(cx).u9_talk_key(cx));
    if u9_is_talk_key(shortcut, talk_key.as_deref()) {
        // On to the root's key listeners, where the key talks.
        cx.propagate();
        return;
    }
    let Some(window) = cx.active_window() else {
        return;
    };
    let root = root.clone();
    cx.defer(move |cx| {
        window
            .update(cx, |_, window, cx| {
                root.update(cx, |root, cx| {
                    if !u9_behind_layer(shortcut, root.u9_layer_open(window, cx)) {
                        root.u9_run_shortcut(shortcut, window, cx);
                    }
                })
                .ok();
            })
            .ok();
    });
}

/// What opening `route` asks of the app.
fn u9_plan(route: &Route) -> Plan {
    match route {
        Route::Notifications => Plan::Notifications,
        Route::Friends => Plan::Friends,
        Route::OwnProfile => Plan::OwnProfile,
        Route::CreateCommunity => Plan::CreateCommunity,
        Route::ChannelSearch { .. } => Plan::ChannelSearch,
        _ => Plan::Ignore,
    }
}

/// Whether the open DM is a group: the server says so; older rows that don't are a group when it
/// holds more than two people (this user and two others).
fn u9_is_group(row: Option<&DmRow>) -> bool {
    row.is_some_and(|row| row.is_group || row.members.len() > 1)
}

/// The list the navigation shortcuts walk for `route`, and the entry it has on screen.
fn u9_nav_items(core: &Core, route: &Route) -> (Vec<NavItem>, Option<String>) {
    match route {
        Route::Channel {
            community_id,
            channel_id,
        }
        | Route::ChannelSearch {
            community_id,
            channel_id,
        } => {
            // The sidebar's text channels, in their order; a voice channel would join a call.
            let mut channels: Vec<_> = core
                .channels(community_id.clone())
                .into_iter()
                .filter(|channel| channel.kind != ChannelKind::Voice)
                .collect();
            channels.sort_by_key(|channel| channel.position);
            let items = channels
                .iter()
                .map(|channel| NavItem {
                    id: channel.id.clone(),
                    label: channel.name.clone(),
                    unread: channel.id != *channel_id && channel.unread_count > 0,
                })
                .collect();
            (items, Some(channel_id.clone()))
        }
        Route::DirectMessages | Route::DirectMessage { .. } => {
            let current = match route {
                Route::DirectMessage { dm_group_id } => Some(dm_group_id.clone()),
                _ => None,
            };
            let items = core
                .dm_list()
                .rows
                .iter()
                .map(|row| NavItem {
                    id: row.id.clone(),
                    label: dm_title(row),
                    unread: row.unread > 0,
                })
                .collect();
            (items, current)
        }
        _ => (Vec::new(), None),
    }
}

/// The web's `findNavTarget`: the item `direction` places from the current one, wrapping, skipping
/// read items when `unread_only`. `None` when there is no other item, or the step lands on the
/// current one.
fn u9_step_target<'a>(
    items: &'a [NavItem],
    current: Option<&str>,
    direction: i32,
    unread_only: bool,
) -> Option<&'a NavItem> {
    let count = items.len() as i64;
    if count == 0 || direction == 0 {
        return None;
    }
    let current_index =
        current.and_then(|current| items.iter().position(|item| item.id == current));
    let start = match current_index {
        Some(index) => index as i64,
        None if direction > 0 => -1,
        None => count,
    };
    for step in 1..=count {
        let index = (((start + i64::from(direction) * step) % count) + count) % count;
        if Some(index as usize) == current_index {
            return None;
        }
        let item = &items[index as usize];
        if !unread_only || item.unread {
            return Some(item);
        }
    }
    None
}

/// The group's "Add people" dialog: the user search, and "Add" once someone is picked.
fn add_people_dialog(add: &AddPeople, cx: &mut Context<AppRoot>) -> AnyElement {
    let picked = add.picker.read(cx).picked().len();
    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(spacing(1.))
        .child(add.picker.clone())
        .children(
            add.failed
                .clone()
                .map(|message| Alert::new("root-u9-alert", Severity::Danger, message)),
        );
    let cancel = cx.entity().downgrade();
    let close = cx.entity().downgrade();
    Dialog::new("add-people-dialog", "Add people")
        .body(body)
        .action(
            Button::new("add-people-cancel", "Cancel")
                .ghost()
                .on_click(move |_, _, cx| {
                    cancel
                        .update(cx, |root, cx| {
                            root.u9.add_people = None;
                            cx.notify();
                        })
                        .ok();
                }),
        )
        .action(
            Button::new("add-people-submit", "Add")
                .primary()
                .disabled(picked == 0 || add.busy)
                .loading(add.busy)
                .on_click(cx.listener(|root, _, window, cx| root.u9_add_people(window, cx))),
        )
        .on_close(move |_, cx| {
            close
                .update(cx, |root, cx| {
                    root.u9.add_people = None;
                    cx.notify();
                })
                .ok();
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        NavItem, Plan, Shortcut, u9_behind_layer, u9_is_group, u9_is_talk_key, u9_plan,
        u9_step_target,
    };
    use core::prelude::v1::test;
    use semaphore_core::model::{DmRow, UserView};
    use semaphore_ui::nav::Route;

    #[test]
    fn the_talk_key_is_never_a_shortcut() {
        assert!(u9_is_talk_key(Shortcut::PrevChannel, Some("up")));
        assert!(u9_is_talk_key(Shortcut::NextUnread, Some("down")));
        assert!(u9_is_talk_key(Shortcut::Sheet, Some("/")));
        assert!(!u9_is_talk_key(Shortcut::PrevChannel, Some("f13")));
        assert!(!u9_is_talk_key(Shortcut::PrevChannel, None));
    }

    #[test]
    fn navigation_waits_while_a_dialog_or_menu_is_open() {
        assert!(u9_behind_layer(Shortcut::NextChannel, true));
        assert!(u9_behind_layer(Shortcut::PrevUnread, true));
        assert!(!u9_behind_layer(Shortcut::Sheet, true));
        assert!(!u9_behind_layer(Shortcut::NextChannel, false));
    }

    #[test]
    fn opening_a_route_is_one_of_these_plans() {
        assert_eq!(u9_plan(&Route::Notifications), Plan::Notifications);
        assert_eq!(u9_plan(&Route::Friends), Plan::Friends);
        assert_eq!(u9_plan(&Route::OwnProfile), Plan::OwnProfile);
        assert_eq!(u9_plan(&Route::CreateCommunity), Plan::CreateCommunity);
        assert_eq!(
            u9_plan(&Route::ChannelSearch {
                community_id: "c".into(),
                channel_id: "ch".into(),
            }),
            Plan::ChannelSearch
        );
        for route in [
            Route::Home,
            Route::DirectMessages,
            Route::DirectMessage {
                dm_group_id: "dm".into(),
            },
            Route::Profile {
                user_id: "u".into(),
            },
            Route::ProfileEdit,
            Route::Channel {
                community_id: "c".into(),
                channel_id: "ch".into(),
            },
            Route::Invite {
                invite_code: "code".into(),
            },
        ] {
            assert_eq!(u9_plan(&route), Plan::Ignore, "{route:?}");
        }
    }

    fn dm(is_group: bool, members: usize) -> DmRow {
        DmRow {
            is_group,
            members: (0..members)
                .map(|index| UserView {
                    id: format!("u{index}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_group_is_what_the_row_says_or_more_than_two_people() {
        assert!(!u9_is_group(None));
        assert!(u9_is_group(Some(&dm(true, 1))));
        assert!(!u9_is_group(Some(&dm(false, 1))));
        // Three people: this user and two others. One-to-one rows have one other.
        assert!(u9_is_group(Some(&dm(false, 2))));
        assert!(!u9_is_group(Some(&dm(false, 0))));
    }

    fn items(ids: &[(&str, bool)]) -> Vec<NavItem> {
        ids.iter()
            .map(|(id, unread)| NavItem {
                id: (*id).to_string(),
                label: (*id).to_string(),
                unread: *unread,
            })
            .collect()
    }

    fn target_id(target: Option<&NavItem>) -> Option<&str> {
        target.map(|item| item.id.as_str())
    }

    #[test]
    fn the_next_channel_is_the_one_after_it_and_the_last_wraps() {
        let list = items(&[("a", false), ("b", true), ("c", false)]);
        assert_eq!(
            target_id(u9_step_target(&list, Some("a"), 1, false)),
            Some("b")
        );
        assert_eq!(
            target_id(u9_step_target(&list, Some("c"), 1, false)),
            Some("a")
        );
        assert_eq!(
            target_id(u9_step_target(&list, Some("a"), -1, false)),
            Some("c")
        );
        assert_eq!(
            target_id(u9_step_target(&list, Some("b"), -1, false)),
            Some("a")
        );
    }

    #[test]
    fn unread_only_skips_what_is_read_and_stops_at_the_conversation_on_screen() {
        let list = items(&[("a", false), ("b", true), ("c", false), ("d", true)]);
        assert_eq!(
            target_id(u9_step_target(&list, Some("a"), 1, true)),
            Some("b")
        );
        // "c" is read, so the next unread one is "d".
        assert_eq!(
            target_id(u9_step_target(&list, Some("b"), 1, true)),
            Some("d")
        );
        assert_eq!(
            target_id(u9_step_target(&list, Some("a"), -1, true)),
            Some("d")
        );
        assert_eq!(
            target_id(u9_step_target(&list, Some("c"), -1, true)),
            Some("b")
        );
        // The conversation on screen is the only unread one: there is nowhere to go.
        let only: Vec<NavItem> = items(&[("a", true), ("b", false)]);
        assert_eq!(target_id(u9_step_target(&only, Some("a"), 1, true)), None);
        assert_eq!(target_id(u9_step_target(&only, Some("a"), -1, true)), None);
        let read: Vec<NavItem> = items(&[("a", false), ("b", false)]);
        assert_eq!(target_id(u9_step_target(&read, Some("a"), 1, true)), None);
        assert_eq!(
            target_id(u9_step_target(&read, Some("a"), 1, false)),
            Some("b")
        );
    }

    #[test]
    fn no_list_or_nowhere_to_go_is_no_target() {
        let none: Vec<NavItem> = Vec::new();
        assert_eq!(target_id(u9_step_target(&none, None, 1, false)), None);
        let one = items(&[("a", false)]);
        assert_eq!(target_id(u9_step_target(&one, Some("a"), 1, false)), None);
        // An unknown current entry starts just outside the list.
        let list = items(&[("a", false), ("b", false), ("c", false)]);
        assert_eq!(target_id(u9_step_target(&list, None, 1, false)), Some("a"));
        assert_eq!(target_id(u9_step_target(&list, None, -1, false)), Some("c"));
        assert_eq!(
            target_id(u9_step_target(&list, Some("gone"), 1, false)),
            Some("a")
        );
    }
}

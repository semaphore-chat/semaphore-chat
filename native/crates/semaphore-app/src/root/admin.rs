//! WA: the instance admin area in the app: `Route::Admin { page }` shows `AdminShell` with the
//! page, each page fed from its core view and its events run as core commands, the account
//! menu's "Admin" entry (`InstanceAdminCaps::show_admin`), and the phone drill-in.
//!
//! Hub file from the UI freeze: `root.rs` calls the functions below once each (core events,
//! navigation, the route's content, overlays), and nothing else in the app does. Copy the shape of
//! `root/community.rs` (W5-app).
//!
//! - **One shell while the route is open.** Entering `Route::Admin { page }` builds the shell once
//!   and the page's screen; another page replaces the screen and keeps the shell; leaving the
//!   admin routes drops both, so nothing here reads core while it isn't on screen.
//! - **No view model kept here.** Every feed reads core when it runs and pushes through the
//!   page's `set_*`. Which `ViewChanged` re-reads which setter is [`feeds`], a pure function of the
//!   view and [`OpenState`] (the open page and what it has open: the users' query, the storage
//!   filter, an open user, community or role). A view of another page, of another query or of an
//!   id that isn't open feeds nothing, since a read fetches.
//! - **Commands run on the app's executor** (`Services::exec`), and their failure is core's to
//!   show on the view's op: here it is only logged.

use super::AppRoot;
use super::server_root::ServerRoot;
use gpui_kit::*;
use semaphore_core::CoreEvent;
use semaphore_core::model::{
    AdminPage, AdminUserQuery, InstanceAdminCaps, InstanceSettingsPatch, LoadState, SessionState,
    ViewKey,
};
use semaphore_core::platform::CoreError;
use semaphore_ui::admin::communities::{CommunitiesEvent, CommunitiesPage};
use semaphore_ui::admin::dashboard::{DashboardEvent, DashboardPage};
use semaphore_ui::admin::invites::{InstanceInvitesEvent, InstanceInvitesPage};
use semaphore_ui::admin::layout::{AdminNav, AdminShell, AdminShellEvent};
use semaphore_ui::admin::roles::{InstanceRolesEvent, InstanceRolesPage};
use semaphore_ui::admin::settings::{InstanceSettingsEvent, InstanceSettingsPage};
use semaphore_ui::admin::sign_in::{SignInEvent, SignInPage};
use semaphore_ui::admin::storage::{StorageEvent, StoragePage};
use semaphore_ui::admin::users::{NewPassword, UsersEvent, UsersPage};
use semaphore_ui::kit::ToastRequest;
use semaphore_ui::nav::Route;

/// The one toast the invites page has.
const INVITE_TOAST: &str = "admin-invite";
const CODE_SIGN_IN_TOAST: &str = "admin-code-sign-in";

/// What the open page shows, which decides what each `ViewChanged` feeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenState {
    pub page: AdminPage,
    /// The users list's query (`UsersEvent::Query`): the one on screen.
    pub users_query: AdminUserQuery,
    /// The communities list's search (`CommunitiesEvent::Search`), trimmed as core trims it.
    pub communities_search: String,
    /// The storage page's usage filter (`StorageEvent::Filter`).
    pub storage_min_percent: u32,
    /// The user whose menu or dialog is open (`UsersEvent::OpenUser`).
    pub user: Option<String>,
    /// The community whose detail is open (`CommunitiesEvent::Open`).
    pub community: Option<String>,
    /// The role whose users dialog is open (`InstanceRolesEvent::OpenUsers`).
    pub role: Option<String>,
}

impl OpenState {
    pub fn new(page: AdminPage) -> Self {
        Self {
            page,
            users_query: AdminUserQuery::default(),
            communities_search: String::new(),
            storage_min_percent: 0,
            user: None,
            community: None,
            role: None,
        }
    }
}

/// One setter to call with what core says now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Feed {
    /// `AdminShell::set_caps` and the page's `set_caps`.
    Caps,
    /// `DashboardPage::set_view(core.admin_dashboard())`.
    Dashboard,
    /// `InstanceSettingsPage::set_view(core.instance_settings())`.
    Settings,
    /// `SignInPage::set_view(core.sign_in_settings())`.
    SignIn,
    /// `UsersPage::set_view(core.admin_users(query))` for the open query.
    Users,
    /// `UsersPage::set_user(Some(core.admin_user(id)))` for the open user.
    User(String),
    /// `UsersPage::set_user_roles(Some(core.admin_user_roles(id)))` for the open user.
    UserRoles(String),
    /// `CommunitiesPage::set_view(core.admin_communities(search))` for the shown search.
    Communities(String),
    /// `CommunitiesPage::set_detail(Some(core.admin_community(id)))` for the open community.
    CommunityDetail(String),
    /// `CommunitiesPage::set_member_of(core.communities())`: which ones can be opened.
    MyCommunities,
    /// `InstanceInvitesPage::set_view(core.admin_invites())`.
    Invites,
    /// `InstanceInvitesPage::set_communities(core.communities())` and `set_refused`: what an
    /// invite may add, while the create dialog is open.
    InviteCommunities,
    /// `InstanceRolesPage::set_view(core.instance_roles())`.
    Roles,
    /// `InstanceRolesPage::set_role_users(Some(core.instance_role_users(id)))`.
    RoleUsers(String),
    /// `StoragePage::set_view(core.admin_storage(min_percent))` for the shown filter.
    Storage,
}

/// Which setters a `ViewChanged { view }` re-reads, with `open` on screen. Views of another page,
/// of another query or of an id that isn't open feed nothing.
pub fn feeds(view: &ViewKey, open: &OpenState) -> Vec<Feed> {
    let page = open.page;
    let feed = match view {
        // Who may invite where also turns on instance authority.
        ViewKey::InstancePermissions if page == AdminPage::Invites => {
            return vec![Feed::Caps, Feed::InviteCommunities];
        }
        ViewKey::InstancePermissions => Feed::Caps,
        ViewKey::AdminDashboard if page == AdminPage::Dashboard => Feed::Dashboard,
        ViewKey::InstanceSettings if page == AdminPage::Settings => Feed::Settings,
        ViewKey::InstanceSettings if page == AdminPage::SignIn => Feed::SignIn,
        ViewKey::AdminUsers { query } if page == AdminPage::Users && *query == open.users_query => {
            Feed::Users
        }
        ViewKey::AdminUser { user_id }
            if page == AdminPage::Users && open.user.as_deref() == Some(user_id.as_str()) =>
        {
            Feed::User(user_id.clone())
        }
        ViewKey::AdminUserRoles { user_id }
            if page == AdminPage::Users && open.user.as_deref() == Some(user_id.as_str()) =>
        {
            Feed::UserRoles(user_id.clone())
        }
        ViewKey::AdminCommunities { search }
            if page == AdminPage::Communities && *search == open.communities_search =>
        {
            Feed::Communities(search.clone())
        }
        ViewKey::AdminCommunity { community_id }
            if page == AdminPage::Communities
                && open.community.as_deref() == Some(community_id.as_str()) =>
        {
            Feed::CommunityDetail(community_id.clone())
        }
        ViewKey::AdminInvites if page == AdminPage::Invites => Feed::Invites,
        ViewKey::Communities if page == AdminPage::Invites => Feed::InviteCommunities,
        ViewKey::Communities if page == AdminPage::Communities => Feed::MyCommunities,
        // What an invite may add people to follows the roles in each community.
        ViewKey::CommunityPermissions { .. } if page == AdminPage::Invites => {
            Feed::InviteCommunities
        }
        ViewKey::InstanceRoles if page == AdminPage::Roles => Feed::Roles,
        ViewKey::InstanceRoleUsers { role_id }
            if page == AdminPage::Roles && open.role.as_deref() == Some(role_id.as_str()) =>
        {
            Feed::RoleUsers(role_id.clone())
        }
        ViewKey::AdminStorage { min_percent }
            if page == AdminPage::Storage && *min_percent == open.storage_min_percent =>
        {
            Feed::Storage
        }
        _ => return Vec::new(),
    };
    vec![feed]
}

/// What `open` feeds when its page opens: its caps, and the page's own view.
pub fn opening(open: &OpenState) -> Vec<Feed> {
    let mut feeds = vec![Feed::Caps];
    feeds.push(match open.page {
        AdminPage::Dashboard => Feed::Dashboard,
        AdminPage::Settings => Feed::Settings,
        AdminPage::SignIn => Feed::SignIn,
        AdminPage::Users => Feed::Users,
        AdminPage::Communities => Feed::Communities(open.communities_search.clone()),
        AdminPage::Invites => Feed::Invites,
        AdminPage::Roles => Feed::Roles,
        AdminPage::Storage => Feed::Storage,
    });
    if open.page == AdminPage::Communities {
        feeds.push(Feed::MyCommunities);
    }
    feeds
}

/// The page on screen: its screen entity, which is the shell's content.
#[derive(Clone)]
enum Page {
    Dashboard(Entity<DashboardPage>),
    Settings(Entity<InstanceSettingsPage>),
    SignIn(Entity<SignInPage>),
    Users(Entity<UsersPage>),
    Communities(Entity<CommunitiesPage>),
    Invites(Entity<InstanceInvitesPage>),
    Roles(Entity<InstanceRolesPage>),
    Storage(Entity<StoragePage>),
}

impl Page {
    fn kind(&self) -> AdminPage {
        match self {
            Page::Dashboard(_) => AdminPage::Dashboard,
            Page::Settings(_) => AdminPage::Settings,
            Page::SignIn(_) => AdminPage::SignIn,
            Page::Users(_) => AdminPage::Users,
            Page::Communities(_) => AdminPage::Communities,
            Page::Invites(_) => AdminPage::Invites,
            Page::Roles(_) => AdminPage::Roles,
            Page::Storage(_) => AdminPage::Storage,
        }
    }

    fn view(&self) -> AnyView {
        match self {
            Page::Dashboard(screen) => screen.clone().into(),
            Page::Settings(screen) => screen.clone().into(),
            Page::SignIn(screen) => screen.clone().into(),
            Page::Users(screen) => screen.clone().into(),
            Page::Communities(screen) => screen.clone().into(),
            Page::Invites(screen) => screen.clone().into(),
            Page::Roles(screen) => screen.clone().into(),
            Page::Storage(screen) => screen.clone().into(),
        }
    }

    fn set_caps(&self, caps: &InstanceAdminCaps, cx: &mut App) {
        let caps = caps.clone();
        match self {
            Page::Dashboard(screen) => screen.update(cx, |screen, cx| screen.set_caps(caps, cx)),
            Page::Settings(screen) => screen.update(cx, |screen, cx| screen.set_caps(caps, cx)),
            Page::SignIn(screen) => screen.update(cx, |screen, cx| screen.set_caps(caps, cx)),
            Page::Users(screen) => screen.update(cx, |screen, cx| screen.set_caps(caps, cx)),
            Page::Communities(screen) => screen.update(cx, |screen, cx| screen.set_caps(caps, cx)),
            Page::Invites(screen) => screen.update(cx, |screen, cx| screen.set_caps(caps, cx)),
            Page::Roles(screen) => screen.update(cx, |screen, cx| screen.set_caps(caps, cx)),
            Page::Storage(screen) => screen.update(cx, |screen, cx| screen.set_caps(caps, cx)),
        }
    }
}

/// The filters the dashboard asked a page to open with (`DashboardEvent::Open`). A filter is the
/// next open of its page's, taken once; opening any other page drops it, so Users from the nav
/// afterwards is never filtered.
#[derive(Debug, Default, PartialEq, Eq)]
struct AskedFilters {
    /// Storage's usage filter.
    storage_min_percent: Option<u32>,
    /// Users' Status filter (`AdminUserQuery::banned`).
    users_banned: Option<bool>,
}

impl AskedFilters {
    /// The dashboard opens `page` with these filters.
    fn ask(
        &mut self,
        page: AdminPage,
        storage_min_percent: Option<u32>,
        users_banned: Option<bool>,
    ) {
        *self = Self::default();
        match page {
            AdminPage::Storage => self.storage_min_percent = Some(storage_min_percent.unwrap_or(0)),
            AdminPage::Users => self.users_banned = users_banned,
            _ => {}
        }
    }

    /// What `page` opens with: its asked filters, which are then spent.
    fn open(&mut self, page: AdminPage) -> OpenState {
        let asked = std::mem::take(self);
        let mut open = OpenState::new(page);
        match page {
            AdminPage::Storage => open.storage_min_percent = asked.storage_min_percent.unwrap_or(0),
            AdminPage::Users => open.users_query.banned = asked.users_banned,
            _ => {}
        }
        open
    }
}

/// The link of an invite just created, as `(code, url)`, when it goes to the clipboard: the create
/// succeeded, the invites page is still the one shown and there is a server to point the link at.
/// A refusal gives nothing, and so does leaving the page, so the clipboard is left alone.
fn link_to_copy(
    result: &Result<String, CoreError>,
    page_shown: bool,
    base: Option<&str>,
) -> Option<(String, String)> {
    let code = result.as_ref().ok().filter(|_| page_shown)?;
    let url = semaphore_ui::community_settings::rules::invite_url(base?, code);
    Some((code.clone(), url))
}

/// WA's state: what it has on screen. Gone with the session.
#[derive(Default)]
pub struct AdminArea {
    shell: Option<Entity<AdminShell>>,
    page: Option<Page>,
    open: Option<OpenState>,
    /// The filters the dashboard asked a page to open with (`DashboardEvent::Open`).
    asked: AskedFilters,
    shell_subscription: Option<Subscription>,
    page_subscriptions: Vec<Subscription>,
}

/// Whether this window is a phone's (`DEVICE_BREAKPOINTS.PHONE`).
fn phone(window: &Window) -> bool {
    f32::from(window.viewport_size().width) < semaphore_ui::shell::PHONE
}

impl AppRoot {
    /// The admin area on show: its page and what it has open, for the rig.
    pub fn admin_open(&self, cx: &App) -> Option<OpenState> {
        self.server_root.read(cx).admin.open.clone()
    }
}

impl ServerRoot {
    pub(super) fn drop_admin(&mut self) {
        self.admin = AdminArea::default();
    }

    pub(super) fn admin_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        let CoreEvent::ViewChanged { view } = event else {
            return;
        };
        if matches!(view, ViewKey::Session)
            && !matches!(
                self.core().map(|core| core.session()),
                Some(SessionState::SignedIn { .. })
            )
        {
            self.drop_admin();
            return;
        }
        let Some(open) = self.admin.open.clone() else {
            return;
        };
        let feeds = feeds(view, &open);
        if !feeds.is_empty() {
            self.feed_admin_later(feeds, cx);
        }
    }

    /// The route changed: build the shell and the page, replace the page, or drop them all.
    pub(super) fn admin_navigated(
        &mut self,
        route: &Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Route::Admin { page } = route else {
            if self.admin.shell.is_some() {
                self.drop_admin();
            }
            return;
        };
        let same = self
            .admin
            .page
            .as_ref()
            .is_some_and(|shown| shown.kind() == *page)
            && self
                .admin
                .open
                .as_ref()
                .is_some_and(|open| open.page == *page);
        if !same {
            self.open_admin_page(*page, window, cx);
            return;
        }
        // The same page again: the shell still has it; the phone's drill-in opens it and the caps
        // may have landed since.
        if let Some(shell) = self.admin.shell.clone() {
            shell.update(cx, |shell, cx| {
                shell.set_page(*page, cx);
                cx.notify();
            });
        }
        if let Some(open) = self.admin.open.clone() {
            self.apply_admin_feeds(&open, opening(&open), cx);
        }
    }

    /// The route's content when it's WA's; `None` otherwise.
    pub(super) fn admin_content(&self, route: &Route, _cx: &App) -> Option<AnyElement> {
        match route {
            Route::Admin { .. } => self.admin.shell.clone().map(IntoElement::into_any_element),
            _ => None,
        }
    }

    /// The admin pages' nav, for the shell's left island (`Route::Admin`'s sidebar): `None` until
    /// the shell exists.
    pub(super) fn admin_nav(&self, cx: &mut App) -> Option<Entity<AdminNav>> {
        let shell = self.admin.shell.clone()?;
        Some(shell.update(cx, |shell, cx| shell.sidebar_nav(cx)))
    }

    /// Dialogs this module draws over the shell: none (each page draws its own).
    pub(super) fn admin_overlays(&self, _cx: &mut Context<Self>) -> Vec<AnyElement> {
        Vec::new()
    }

    // ---- The screen. ----

    /// Builds the shell (once) and `page`'s screen, then feeds it once.
    fn open_admin_page(&mut self, page: AdminPage, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        let caps = core.instance_permissions().admin;
        let shell = match self.admin.shell.clone() {
            Some(shell) => shell,
            None => {
                let shell = cx.new(|cx| AdminShell::new(window, cx));
                self.admin.shell_subscription =
                    Some(cx.subscribe_in(&shell, window, Self::on_admin_shell));
                self.admin.shell = Some(shell.clone());
                shell
            }
        };
        // The page replaces the last one, and its subscriptions with it.
        self.admin.page = None;
        self.admin.page_subscriptions.clear();
        // A filter the dashboard asked for is this page's; anything else drops it.
        let open = self.admin.asked.open(page);
        let mut subscriptions = Vec::new();
        let screen = match page {
            AdminPage::Dashboard => {
                let screen = cx.new(|cx| DashboardPage::new(window, cx));
                subscriptions.push(cx.subscribe_in(&screen, window, Self::on_admin_dashboard));
                Page::Dashboard(screen)
            }
            AdminPage::Settings => {
                let screen = cx.new(|cx| InstanceSettingsPage::new(window, cx));
                subscriptions.push(cx.subscribe_in(&screen, window, Self::on_admin_settings));
                Page::Settings(screen)
            }
            AdminPage::SignIn => {
                let screen = cx.new(|cx| SignInPage::new(window, cx));
                subscriptions.push(cx.subscribe_in(&screen, window, Self::on_admin_sign_in));
                Page::SignIn(screen)
            }
            AdminPage::Users => {
                let screen = cx.new(|cx| UsersPage::new(window, cx));
                subscriptions.push(cx.subscribe_in(&screen, window, Self::on_admin_users));
                Page::Users(screen)
            }
            AdminPage::Communities => {
                let screen = cx.new(|cx| CommunitiesPage::new(window, cx));
                subscriptions.push(cx.subscribe_in(&screen, window, Self::on_admin_communities));
                Page::Communities(screen)
            }
            AdminPage::Invites => {
                let screen = cx.new(|cx| InstanceInvitesPage::new(window, cx));
                let time = self.time;
                let clock = time.now;
                let base = self
                    .services
                    .as_ref()
                    .and_then(|services| services.backend.server_url())
                    .unwrap_or_default();
                screen.update(cx, |screen, cx| {
                    screen.set_time(time, cx);
                    screen.set_clock(clock, cx);
                    screen.set_link_base(base, cx);
                });
                subscriptions.push(cx.subscribe_in(&screen, window, Self::on_admin_invites));
                Page::Invites(screen)
            }
            AdminPage::Roles => {
                let screen = cx.new(|cx| InstanceRolesPage::new(window, cx));
                subscriptions.push(cx.subscribe_in(&screen, window, Self::on_admin_roles));
                Page::Roles(screen)
            }
            AdminPage::Storage => {
                let screen = cx.new(|cx| StoragePage::new(window, cx));
                subscriptions.push(cx.subscribe_in(&screen, window, Self::on_admin_storage));
                Page::Storage(screen)
            }
        };
        screen.set_caps(&caps, cx);
        shell.update(cx, |shell, cx| {
            shell.set_caps(caps, cx);
            shell.set_page(page, cx);
            shell.set_content(Some(screen.view()), cx);
        });
        self.admin.page = Some(screen);
        self.admin.page_subscriptions = subscriptions;
        self.admin.open = Some(open.clone());
        self.apply_admin_feeds(&open, opening(&open), cx);
    }

    /// `feeds` after the event being handled: if the screen is still the same by then.
    fn feed_admin_later(&self, feeds: Vec<Feed>, cx: &mut Context<Self>) {
        let (handle, root) = (self.window, cx.entity().downgrade());
        cx.defer(move |cx| {
            handle
                .update(cx, |_, _window, cx| {
                    root.update(cx, |root, cx| root.feed_admin_now(feeds, cx))
                        .ok();
                })
                .ok();
        });
    }

    fn feed_admin_now(&mut self, feeds: Vec<Feed>, cx: &mut Context<Self>) {
        let Some(open) = self.admin.open.clone() else {
            return;
        };
        self.apply_admin_feeds(&open, feeds, cx);
    }

    /// Reads core for each feed and pushes it to its page.
    fn apply_admin_feeds(&mut self, open: &OpenState, feeds: Vec<Feed>, cx: &mut Context<Self>) {
        let (Some(core), Some(shell), Some(page)) = (
            self.core(),
            self.admin.shell.clone(),
            self.admin.page.clone(),
        ) else {
            return;
        };
        if self.admin.open.as_ref() != Some(open) {
            return;
        }
        for feed in feeds {
            match feed {
                Feed::Caps => {
                    let caps = core.instance_permissions().admin;
                    shell.update(cx, |shell, cx| shell.set_caps(caps.clone(), cx));
                    page.set_caps(&caps, cx);
                }
                Feed::Dashboard => {
                    let Page::Dashboard(screen) = &page else {
                        continue;
                    };
                    let view = core.admin_dashboard();
                    screen.update(cx, |screen, cx| screen.set_view(view, cx));
                }
                Feed::Settings => {
                    let Page::Settings(screen) = &page else {
                        continue;
                    };
                    let view = core.instance_settings();
                    screen.update(cx, |screen, cx| screen.set_view(view, cx));
                }
                Feed::SignIn => {
                    let Page::SignIn(screen) = &page else {
                        continue;
                    };
                    let view = core.sign_in_settings();
                    screen.update(cx, |screen, cx| screen.set_view(view, cx));
                }
                Feed::Users => {
                    let Page::Users(screen) = &page else {
                        continue;
                    };
                    let view = core.admin_users(open.users_query.clone());
                    screen.update(cx, |screen, cx| screen.set_view(view, cx));
                }
                Feed::User(user_id) => {
                    let Page::Users(screen) = &page else {
                        continue;
                    };
                    let view = core.admin_user(user_id);
                    screen.update(cx, |screen, cx| screen.set_user(Some(view), cx));
                }
                Feed::UserRoles(user_id) => {
                    let Page::Users(screen) = &page else {
                        continue;
                    };
                    let view = core.admin_user_roles(user_id);
                    screen.update(cx, |screen, cx| screen.set_user_roles(Some(view), cx));
                }
                Feed::Communities(search) => {
                    let Page::Communities(screen) = &page else {
                        continue;
                    };
                    let view = core.admin_communities(search);
                    screen.update(cx, |screen, cx| screen.set_view(view, cx));
                }
                Feed::CommunityDetail(community_id) => {
                    let Page::Communities(screen) = &page else {
                        continue;
                    };
                    let view = core.admin_community(community_id);
                    screen.update(cx, |screen, cx| screen.set_detail(Some(view), cx));
                }
                Feed::MyCommunities => {
                    let Page::Communities(screen) = &page else {
                        continue;
                    };
                    let mine = (core.load_state(ViewKey::Communities) == LoadState::Ready)
                        .then(|| core.communities().into_iter().map(|row| row.id).collect());
                    screen.update(cx, |screen, cx| screen.set_member_of(mine, cx));
                }
                Feed::Invites => {
                    let Page::Invites(screen) = &page else {
                        continue;
                    };
                    let view = core.admin_invites();
                    screen.update(cx, |screen, cx| screen.set_view(view, cx));
                }
                Feed::InviteCommunities => {
                    let Page::Invites(screen) = &page else {
                        continue;
                    };
                    // Asked only for the create dialog's "Communities to Auto-Join".
                    if !screen.read(cx).creating() {
                        continue;
                    }
                    let communities = core.communities();
                    let targets =
                        core.invite_targets(communities.iter().map(|row| row.id.clone()).collect());
                    // A read still out holds the dialog.
                    let state = match targets.state {
                        LoadState::Loading => LoadState::Loading,
                        _ => core.load_state(ViewKey::Communities),
                    };
                    let refused = targets.refused;
                    screen.update(cx, |screen, cx| {
                        screen.set_refused(refused, cx);
                        screen.set_communities(communities, state, cx)
                    });
                }
                Feed::Roles => {
                    let Page::Roles(screen) = &page else {
                        continue;
                    };
                    let view = core.instance_roles();
                    screen.update(cx, |screen, cx| screen.set_view(view, cx));
                }
                Feed::RoleUsers(role_id) => {
                    let Page::Roles(screen) = &page else {
                        continue;
                    };
                    let view = core.instance_role_users(role_id);
                    screen.update(cx, |screen, cx| screen.set_role_users(Some(view), cx));
                }
                Feed::Storage => {
                    let Page::Storage(screen) = &page else {
                        continue;
                    };
                    let view = core.admin_storage(open.storage_min_percent);
                    screen.update(cx, |screen, cx| screen.set_view(view, cx));
                }
            }
        }
    }

    /// Runs a command whose outcome core reports on the view's op. A failure is already on the
    /// view for the screen to show, so it is only logged here.
    fn admin_command<T, F>(&self, what: &'static str, work: F, _: &App)
    where
        F: Future<Output = Result<T, CoreError>> + Send + 'static,
    {
        if let Some(services) = self.services.clone() {
            services.exec.fire(async move {
                if let Err(error) = work.await {
                    log::info!("{what}: {error}");
                }
            });
        }
    }

    // ---- Events. ----

    fn on_admin_shell(
        &mut self,
        _: &Entity<AdminShell>,
        event: &AdminShellEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AdminShellEvent::Open(page) => self.navigate(Route::Admin { page: *page }, cx),
            // On a phone the shell already went back to its page list; anywhere else "Back to the
            // app" leaves the admin area.
            AdminShellEvent::Back => {
                if !phone(window) {
                    self.navigate(Route::Home, cx);
                }
            }
        }
    }

    fn on_admin_dashboard(
        &mut self,
        _: &Entity<DashboardPage>,
        event: &DashboardEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event {
            DashboardEvent::Open {
                page,
                storage_min_percent,
                users_banned,
            } => {
                self.admin
                    .asked
                    .ask(*page, *storage_min_percent, *users_banned);
                self.navigate(Route::Admin { page: *page }, cx);
            }
            DashboardEvent::OpenUrl(url) => crate::open_url(url, cx),
            DashboardEvent::Retry => core.retry_failed(),
        }
    }

    fn on_admin_settings(
        &mut self,
        _: &Entity<InstanceSettingsPage>,
        event: &InstanceSettingsEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event {
            InstanceSettingsEvent::Save(patch) => {
                let patch = patch.clone();
                self.admin_command(
                    "saving the instance settings",
                    async move { core.update_instance_settings(patch).await },
                    cx,
                );
            }
            InstanceSettingsEvent::Retry => core.retry_failed(),
        }
    }

    fn on_admin_sign_in(
        &mut self,
        _: &Entity<SignInPage>,
        event: &SignInEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SignInEvent::Open { url } => crate::open_url(url, cx),
            SignInEvent::Retry => {
                if let Some(core) = self.core() {
                    core.retry_failed();
                }
            }
            SignInEvent::SetCodeSignIn(on) => self.set_code_sign_in(*on, window, cx),
        }
    }

    /// The "Sign in with a code" switch, saved at once.
    fn set_code_sign_in(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let patch = InstanceSettingsPatch {
            code_sign_in: Some(on),
            ..InstanceSettingsPatch::default()
        };
        exec.run(
            window,
            cx,
            async move { core.update_instance_settings(patch).await },
            move |root, result, _, cx| {
                let toast = match result {
                    Ok(()) if on => {
                        ToastRequest::new("Signing in with a code turned on").positive()
                    }
                    Ok(()) => ToastRequest::new("Signing in with a code turned off").positive(),
                    Err(error) => {
                        log::warn!("changing signing in with a code: {error}");
                        ToastRequest::new("Couldn't save the setting. Try again.").danger()
                    }
                };
                root.toasts().show(toast.id(CODE_SIGN_IN_TOAST), cx);
            },
        );
    }

    fn on_admin_users(
        &mut self,
        screen: &Entity<UsersPage>,
        event: &UsersEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event.clone() {
            UsersEvent::Query(query) => {
                let Some(open) = self.admin.open.clone() else {
                    return;
                };
                if open.page != AdminPage::Users {
                    return;
                }
                if let Some(open) = self.admin.open.as_mut() {
                    open.users_query = query.clone();
                }
                let view = core.admin_users(query);
                screen.update(cx, |screen, cx| screen.set_view(view, cx));
            }
            UsersEvent::LoadMore => {
                let Some(query) = self
                    .admin
                    .open
                    .as_ref()
                    .map(|open| open.users_query.clone())
                else {
                    return;
                };
                self.admin_command(
                    "loading more users",
                    async move { core.load_more_admin_users(query).await },
                    cx,
                );
            }
            UsersEvent::OpenUser { user_id } => {
                if let Some(open) = self.admin.open.as_mut() {
                    open.user = Some(user_id.clone());
                }
                let user = core.admin_user(user_id.clone());
                let roles = core.admin_user_roles(user_id);
                screen.update(cx, |screen, cx| {
                    screen.set_user(Some(user), cx);
                    screen.set_user_roles(Some(roles), cx);
                });
            }
            UsersEvent::CloseUser => {
                if let Some(open) = self.admin.open.as_mut() {
                    open.user = None;
                }
                // The page may have reopened the row from a user view that landed as it closed
                // (a change's end, then the changed user): it asked for nothing, so it keeps
                // nothing open.
                screen.update(cx, |screen, cx| screen.set_user(None, cx));
            }
            UsersEvent::Ban { user_id } => self.admin_command(
                "banning a user",
                async move { core.ban_user(user_id).await },
                cx,
            ),
            UsersEvent::Unban { user_id } => self.admin_command(
                "unbanning a user",
                async move { core.unban_user(user_id).await },
                cx,
            ),
            UsersEvent::Delete { user_id } => self.admin_command(
                "deleting a user",
                async move { core.delete_user(user_id).await },
                cx,
            ),
            UsersEvent::RemoveLink { user_id } => self.admin_command(
                "removing a provider link",
                async move { core.remove_provider_link(user_id).await },
                cx,
            ),
            UsersEvent::ResetPassword {
                user_id,
                password: NewPassword(password),
            } => self.admin_command(
                "resetting a password",
                async move { core.reset_user_password(user_id, password).await },
                cx,
            ),
            UsersEvent::SetOwner { user_id, owner } => self.admin_command(
                "changing the owner role",
                async move { core.set_user_owner(user_id, owner).await },
                cx,
            ),
            UsersEvent::AssignRole { user_id, role_id } => self.admin_command(
                "assigning an instance role",
                async move { core.assign_instance_role(user_id, role_id).await },
                cx,
            ),
            UsersEvent::UnassignRole { user_id, role_id } => self.admin_command(
                "taking an instance role",
                async move { core.unassign_instance_role(user_id, role_id).await },
                cx,
            ),
            UsersEvent::SetQuota {
                user_id,
                quota_bytes,
            } => self.admin_command(
                "setting a user's quota",
                async move { core.set_user_quota(user_id, quota_bytes).await },
                cx,
            ),
            UsersEvent::Retry => core.retry_failed(),
        }
    }

    fn on_admin_communities(
        &mut self,
        screen: &Entity<CommunitiesPage>,
        event: &CommunitiesEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event.clone() {
            CommunitiesEvent::Search(search) => {
                let Some(open) = self.admin.open.clone() else {
                    return;
                };
                if open.page != AdminPage::Communities {
                    return;
                }
                let search = search.trim().to_owned();
                if let Some(open) = self.admin.open.as_mut() {
                    open.communities_search = search.clone();
                }
                let view = core.admin_communities(search);
                screen.update(cx, |screen, cx| screen.set_view(view, cx));
            }
            CommunitiesEvent::LoadMore => {
                let Some(search) = self
                    .admin
                    .open
                    .as_ref()
                    .map(|open| open.communities_search.clone())
                else {
                    return;
                };
                self.admin_command(
                    "loading more communities",
                    async move { core.load_more_admin_communities(search).await },
                    cx,
                );
            }
            CommunitiesEvent::Open { community_id } => {
                if let Some(open) = self.admin.open.as_mut() {
                    open.community = Some(community_id.clone());
                }
                let view = core.admin_community(community_id);
                screen.update(cx, |screen, cx| screen.set_detail(Some(view), cx));
            }
            CommunitiesEvent::Visit { community_id } => {
                self.navigate(Route::Community { community_id }, cx);
            }
            CommunitiesEvent::ForceDelete { community_id } => {
                // On success the community is gone: the detail closes, so nothing asks the server
                // for it again. Its op records the end the page's confirm waits on.
                let (screen, gone) = (screen.downgrade(), community_id.clone());
                let Some(exec) = self.services.clone().map(|services| services.exec.clone()) else {
                    return;
                };
                exec.run(
                    window,
                    cx,
                    async move { core.force_delete_community(community_id).await },
                    move |root, result, _window, cx| match result {
                        Ok(()) => {
                            let view = root.core().map(|core| core.admin_community(gone.clone()));
                            if let Some(view) = view {
                                screen
                                    .update(cx, |screen, cx| screen.set_detail(Some(view), cx))
                                    .ok();
                            }
                            if let Some(open) = root.admin.open.as_mut()
                                && open.community.as_deref() == Some(gone.as_str())
                            {
                                open.community = None;
                            }
                            screen
                                .update(cx, |screen, cx| screen.set_detail(None, cx))
                                .ok();
                            cx.notify();
                        }
                        Err(error) => log::info!("deleting a community: {error}"),
                    },
                );
            }
            CommunitiesEvent::Retry => core.retry_failed(),
        }
    }

    fn on_admin_invites(
        &mut self,
        page: &Entity<InstanceInvitesPage>,
        event: &InstanceInvitesEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event.clone() {
            InstanceInvitesEvent::OpenCreate => {
                self.feed_admin_now(vec![Feed::InviteCommunities], cx)
            }
            InstanceInvitesEvent::Create(draft) => {
                // The new link goes to the clipboard when the create succeeds, if this page is
                // still the one shown. The log never holds it.
                let Some(exec) = self.services.clone().map(|services| services.exec.clone()) else {
                    return;
                };
                let page = page.downgrade();
                exec.run(
                    window,
                    cx,
                    async move { core.create_instance_invite(draft).await },
                    move |root, result, _window, cx| {
                        let shown = matches!(
                            &root.admin.page,
                            Some(Page::Invites(shown)) if shown.entity_id() == page.entity_id()
                        );
                        let base = root
                            .services
                            .as_ref()
                            .and_then(|services| services.backend.server_url());
                        match (&result, link_to_copy(&result, shown, base.as_deref())) {
                            (_, Some((code, url))) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(url));
                                page.update(cx, |page, cx| page.mark_copied(&code, cx)).ok();
                                let toast = ToastRequest::new("Invite created. Link copied.")
                                    .id(INVITE_TOAST);
                                root.toasts().show(toast, cx);
                            }
                            (Err(error), None) => log::info!("creating an invite: {error}"),
                            (Ok(_), None) => {}
                        }
                    },
                );
            }
            InstanceInvitesEvent::Delete { code } => self.admin_command(
                "deleting an invite",
                async move { core.delete_instance_invite(code).await },
                cx,
            ),
            InstanceInvitesEvent::CopyLink { url } => {
                cx.write_to_clipboard(ClipboardItem::new_string(url));
            }
            InstanceInvitesEvent::Retry => core.retry_failed(),
        }
    }

    fn on_admin_roles(
        &mut self,
        screen: &Entity<InstanceRolesPage>,
        event: &InstanceRolesEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event.clone() {
            InstanceRolesEvent::Create(draft) => self.admin_command(
                "creating an instance role",
                async move { core.create_instance_role(draft).await },
                cx,
            ),
            InstanceRolesEvent::Update { role_id, draft } => self.admin_command(
                "saving an instance role",
                async move { core.update_instance_role(role_id, draft).await.map(|_| ()) },
                cx,
            ),
            InstanceRolesEvent::Delete { role_id } => self.admin_command(
                "deleting an instance role",
                async move { core.delete_instance_role(role_id).await },
                cx,
            ),
            InstanceRolesEvent::OpenUsers { role_id } => {
                if let Some(open) = self.admin.open.as_mut() {
                    open.role = Some(role_id.clone());
                }
                let view = core.instance_role_users(role_id);
                screen.update(cx, |screen, cx| screen.set_role_users(Some(view), cx));
            }
            InstanceRolesEvent::Retry => core.retry_failed(),
        }
    }

    fn on_admin_storage(
        &mut self,
        screen: &Entity<StoragePage>,
        event: &StorageEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event.clone() {
            StorageEvent::Filter(min_percent) => {
                let Some(open) = self.admin.open.clone() else {
                    return;
                };
                if open.page != AdminPage::Storage {
                    return;
                }
                if let Some(open) = self.admin.open.as_mut() {
                    open.storage_min_percent = min_percent;
                }
                let view = core.admin_storage(min_percent);
                screen.update(cx, |screen, cx| screen.set_view(view, cx));
            }
            StorageEvent::LoadMore => {
                let Some(min_percent) = self
                    .admin
                    .open
                    .as_ref()
                    .map(|open| open.storage_min_percent)
                else {
                    return;
                };
                self.admin_command(
                    "loading more storage rows",
                    async move { core.load_more_storage(min_percent).await },
                    cx,
                );
            }
            StorageEvent::SetQuota {
                user_id,
                quota_bytes,
            } => self.admin_command(
                "setting a user's quota",
                async move { core.set_user_quota(user_id, quota_bytes).await },
                cx,
            ),
            StorageEvent::Recalculate { user_id } => self.admin_command(
                "recalculating storage",
                async move { core.recalculate_storage(user_id).await },
                cx,
            ),
            StorageEvent::Retry => core.retry_failed(),
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's glob brings its own `test` attribute.
    use super::{AskedFilters, Feed, OpenState, ViewKey, feeds, link_to_copy, opening};
    use semaphore_core::model::{AdminPage, AdminUserQuery};
    use semaphore_core::platform::CoreError;

    fn for_page(page: AdminPage) -> OpenState {
        OpenState::new(page)
    }

    fn search(query: &str) -> AdminUserQuery {
        AdminUserQuery {
            search: query.into(),
            ..AdminUserQuery::default()
        }
    }

    #[test]
    fn each_view_feeds_its_own_page_and_nothing_else() {
        type Case = (
            AdminPage,
            ViewKey,
            Vec<Feed>,
            // A view of another page, which feeds nothing.
            ViewKey,
        );
        let cases: Vec<Case> = vec![
            (
                AdminPage::Dashboard,
                ViewKey::AdminDashboard,
                vec![Feed::Dashboard],
                ViewKey::InstanceSettings,
            ),
            (
                AdminPage::Settings,
                ViewKey::InstanceSettings,
                vec![Feed::Settings],
                ViewKey::AdminDashboard,
            ),
            (
                AdminPage::Users,
                ViewKey::AdminUsers {
                    query: AdminUserQuery::default(),
                },
                vec![Feed::Users],
                ViewKey::AdminDashboard,
            ),
            (
                AdminPage::Communities,
                ViewKey::AdminCommunities {
                    search: String::new(),
                },
                vec![Feed::Communities(String::new())],
                ViewKey::AdminInvites,
            ),
            (
                AdminPage::Communities,
                ViewKey::Communities,
                vec![Feed::MyCommunities],
                ViewKey::AdminInvites,
            ),
            (
                AdminPage::Invites,
                ViewKey::CommunityPermissions {
                    community_id: "c1".into(),
                },
                vec![Feed::InviteCommunities],
                ViewKey::AdminDashboard,
            ),
            (
                AdminPage::Invites,
                ViewKey::AdminInvites,
                vec![Feed::Invites],
                ViewKey::InstanceRoles,
            ),
            (
                AdminPage::Invites,
                ViewKey::Communities,
                vec![Feed::InviteCommunities],
                ViewKey::AdminDashboard,
            ),
            (
                AdminPage::Roles,
                ViewKey::InstanceRoles,
                vec![Feed::Roles],
                ViewKey::AdminInvites,
            ),
            (
                AdminPage::Storage,
                ViewKey::AdminStorage { min_percent: 0 },
                vec![Feed::Storage],
                ViewKey::InstanceRoles,
            ),
        ];
        for (page, view, want, other) in cases {
            let open = for_page(page);
            assert_eq!(feeds(&view, &open), want, "{view:?} on {page:?}");
            assert!(feeds(&other, &open).is_empty(), "{other:?} on {page:?}");
        }
    }

    #[test]
    fn the_caps_feed_whatever_page_is_open() {
        for page in [
            AdminPage::Dashboard,
            AdminPage::Users,
            AdminPage::Communities,
            AdminPage::Roles,
            AdminPage::Storage,
            AdminPage::Settings,
        ] {
            assert_eq!(
                feeds(&ViewKey::InstancePermissions, &for_page(page)),
                vec![Feed::Caps],
                "{page:?}"
            );
        }
    }

    /// A change of instance authority changes who may invite where, not only the caps; and
    /// opening the page reads nothing about communities (the create dialog asks).
    #[test]
    fn invite_communities_follow_instance_permissions_and_wait_for_the_dialog() {
        let open = for_page(AdminPage::Invites);
        assert_eq!(
            feeds(&ViewKey::InstancePermissions, &open),
            vec![Feed::Caps, Feed::InviteCommunities]
        );
        assert_eq!(opening(&open), vec![Feed::Caps, Feed::Invites]);
    }

    #[test]
    fn what_is_not_open_feeds_nothing() {
        let mut open = for_page(AdminPage::Users);
        open.users_query = search("pri");
        open.user = Some("u1".into());
        open.community = Some("c1".into());
        open.role = Some("r1".into());
        open.storage_min_percent = 90;
        assert_eq!(
            feeds(
                &ViewKey::AdminUsers {
                    query: search("pri")
                },
                &open
            ),
            vec![Feed::Users]
        );
        assert!(
            feeds(
                &ViewKey::AdminUsers {
                    query: search("die")
                },
                &open
            )
            .is_empty()
        );
        assert_eq!(
            feeds(
                &ViewKey::AdminUser {
                    user_id: "u1".into()
                },
                &open
            ),
            vec![Feed::User("u1".into())]
        );
        assert!(
            feeds(
                &ViewKey::AdminUser {
                    user_id: "u2".into()
                },
                &open
            )
            .is_empty()
        );
        assert_eq!(
            feeds(
                &ViewKey::AdminUserRoles {
                    user_id: "u1".into()
                },
                &open
            ),
            vec![Feed::UserRoles("u1".into())]
        );
        // Views the pages beside it own.
        assert!(
            feeds(
                &ViewKey::AdminCommunity {
                    community_id: "c1".into()
                },
                &open
            )
            .is_empty()
        );
        assert!(
            feeds(
                &ViewKey::InstanceRoleUsers {
                    role_id: "r1".into()
                },
                &open
            )
            .is_empty()
        );
        assert!(feeds(&ViewKey::AdminStorage { min_percent: 90 }, &open).is_empty());

        let mut open = for_page(AdminPage::Communities);
        open.communities_search = "co".into();
        open.community = Some("c1".into());
        assert_eq!(
            feeds(
                &ViewKey::AdminCommunities {
                    search: "co".into()
                },
                &open
            ),
            vec![Feed::Communities("co".into())]
        );
        assert!(
            feeds(
                &ViewKey::AdminCommunities {
                    search: String::new()
                },
                &open
            )
            .is_empty()
        );
        assert_eq!(
            feeds(
                &ViewKey::AdminCommunity {
                    community_id: "c1".into()
                },
                &open
            ),
            vec![Feed::CommunityDetail("c1".into())]
        );
        assert!(
            feeds(
                &ViewKey::AdminCommunity {
                    community_id: "c2".into()
                },
                &open
            )
            .is_empty()
        );

        let mut open = for_page(AdminPage::Roles);
        open.role = Some("r1".into());
        assert_eq!(
            feeds(
                &ViewKey::InstanceRoleUsers {
                    role_id: "r1".into()
                },
                &open
            ),
            vec![Feed::RoleUsers("r1".into())]
        );
        assert!(
            feeds(
                &ViewKey::InstanceRoleUsers {
                    role_id: "r2".into()
                },
                &open
            )
            .is_empty()
        );

        let mut open = for_page(AdminPage::Storage);
        open.storage_min_percent = 90;
        assert_eq!(
            feeds(&ViewKey::AdminStorage { min_percent: 90 }, &open),
            vec![Feed::Storage]
        );
        assert!(feeds(&ViewKey::AdminStorage { min_percent: 0 }, &open).is_empty());
    }

    #[test]
    fn the_banned_tile_opens_users_filtered_and_the_nav_after_it_is_not() {
        let mut asked = AskedFilters::default();
        asked.ask(AdminPage::Users, None, Some(true));
        assert_eq!(asked.open(AdminPage::Users).users_query.banned, Some(true));
        // Users from the nav afterwards.
        assert_eq!(asked.open(AdminPage::Users).users_query.banned, None);
        // The filter is Users' alone: another page's open spends it.
        asked.ask(AdminPage::Users, None, Some(true));
        assert_eq!(asked.open(AdminPage::Invites).users_query.banned, None);
        assert_eq!(asked.open(AdminPage::Users).users_query.banned, None);
        // A tile that asks for no filter leaves Users unfiltered.
        asked.ask(AdminPage::Users, None, None);
        assert_eq!(
            asked.open(AdminPage::Users).users_query,
            AdminUserQuery::default()
        );
    }

    #[test]
    fn the_storage_filter_is_still_its_pages_alone() {
        let mut asked = AskedFilters::default();
        asked.ask(AdminPage::Storage, Some(90), None);
        assert_eq!(asked.open(AdminPage::Storage).storage_min_percent, 90);
        assert_eq!(asked.open(AdminPage::Storage).storage_min_percent, 0);
        asked.ask(AdminPage::Storage, None, None);
        assert_eq!(asked.open(AdminPage::Storage).storage_min_percent, 0);
        asked.ask(AdminPage::Storage, Some(90), None);
        assert_eq!(asked.open(AdminPage::Users).storage_min_percent, 0);
        assert_eq!(asked.open(AdminPage::Storage).storage_min_percent, 0);
    }

    #[test]
    fn a_created_invite_copies_its_link_only_while_its_page_is_shown() {
        let base = Some("https://chat.example.com");
        let created: Result<String, CoreError> = Ok("aB3x9Q".into());
        assert_eq!(
            link_to_copy(&created, true, base),
            Some((
                "aB3x9Q".to_owned(),
                "https://chat.example.com/#/join/aB3x9Q".to_owned()
            ))
        );
        // The admin left the page before the create finished.
        assert_eq!(link_to_copy(&created, false, base), None);
        // No server to point the link at.
        assert_eq!(link_to_copy(&created, true, None), None);
    }

    #[test]
    fn a_refused_create_copies_nothing() {
        let base = Some("https://chat.example.com");
        let refused: Result<String, CoreError> = Err(CoreError::Refused {
            code: "FORBIDDEN".into(),
            message: "Not allowed.".into(),
        });
        assert_eq!(link_to_copy(&refused, true, base), None);
        assert_eq!(link_to_copy(&refused, false, base), None);
    }
}

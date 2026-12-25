//! UA1: the admin area's frame: the page list (Dashboard, Users, Communities, Invites, Roles,
//! Storage, Settings; a page shows only when `InstanceAdminCaps` allows it), the open page beside
//! it, and on a phone a list that drills into a page with a back arrow. After
//! `components/admin/AdminLayout.tsx`.
//!
//! The public API is the UI freeze's: `new`, the setters and `AdminShellEvent`.

use crate::community_settings::common::{loading_rows, locked_note, phone};
use crate::community_settings::rules::needs;
use crate::kit::{ListRow, Variant, spacing, text};
use crate::panel::common::{design_icon, icon_button};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{AdminPage, InstanceAdminCaps};
use semaphore_design::LoungeIcon;

#[cfg(feature = "stories")]
mod stories;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq)]
pub enum AdminShellEvent {
    /// A page in the list: the owner navigates to `Route::Admin { page }`.
    Open(AdminPage),
    /// The phone layout's back arrow, or "Back to the app".
    Back,
}

pub struct AdminShell {
    caps: InstanceAdminCaps,
    page: AdminPage,
    content: Option<AnyView>,
    /// On a phone, a page was picked: draw it instead of the list.
    phone_open: bool,
    /// The nav in the shell's left island (`AdminShell::sidebar_nav`).
    sidebar_nav: Option<Entity<AdminNav>>,
}

impl EventEmitter<AdminShellEvent> for AdminShell {}

/// The pages in the web's order, with the web's labels (`AdminLayout.tsx`).
const PAGES: [AdminPage; 8] = [
    AdminPage::Dashboard,
    AdminPage::Users,
    AdminPage::Communities,
    AdminPage::Invites,
    AdminPage::Roles,
    AdminPage::Storage,
    AdminPage::Settings,
    AdminPage::SignIn,
];

fn label(page: AdminPage) -> &'static str {
    match page {
        AdminPage::Dashboard => "Dashboard",
        AdminPage::Users => "Users",
        AdminPage::Communities => "Communities",
        AdminPage::Invites => "Invites",
        AdminPage::Roles => "Roles",
        AdminPage::Storage => "Storage",
        AdminPage::Settings => "Settings",
        AdminPage::SignIn => "Sign-in",
    }
}

/// The id suffix: `admin-page-<key>`.
fn key(page: AdminPage) -> &'static str {
    match page {
        AdminPage::Dashboard => "dashboard",
        AdminPage::Users => "users",
        AdminPage::Communities => "communities",
        AdminPage::Invites => "invites",
        AdminPage::Roles => "roles",
        AdminPage::Storage => "storage",
        AdminPage::Settings => "settings",
        AdminPage::SignIn => "sign-in",
    }
}

fn icon(page: AdminPage) -> LoungeIcon {
    match page {
        AdminPage::Dashboard => LoungeIcon::LayoutDashboard,
        AdminPage::Users => LoungeIcon::Users,
        AdminPage::Communities => LoungeIcon::LayoutGrid,
        AdminPage::Invites => LoungeIcon::Link,
        AdminPage::Roles => LoungeIcon::Shield,
        AdminPage::Storage => LoungeIcon::HardDrive,
        AdminPage::Settings => LoungeIcon::Settings,
        AdminPage::SignIn => LoungeIcon::Lock,
    }
}

/// What gates a page, from `caps_from` in core: whether the caps allow it and the permission
/// its reason names. One row per page, so a reason can't drift from its gate.
fn gate(caps: &InstanceAdminCaps, page: AdminPage) -> (bool, &'static str) {
    match page {
        AdminPage::Dashboard => (caps.dashboard, "Read instance stats"),
        AdminPage::Users => (caps.users_read, "Read users"),
        AdminPage::Communities => (caps.communities_read, "Read all communities"),
        AdminPage::Invites => (caps.invites_read, "Read instance invites"),
        // Core maps `roles_read` to READ_INSTANCE_SETTINGS, as the backend's instance roles
        // list (`GET roles/instance/all`) does.
        AdminPage::Roles => (caps.roles_read, "Read instance settings"),
        AdminPage::Storage => (caps.storage, "Manage user storage"),
        AdminPage::Settings => (caps.settings_read, "Read instance settings"),
        // Not listed at all unless allowed: it's the owner's alone, no permission grants it.
        AdminPage::SignIn => (caps.sign_in, "Instance owner"),
    }
}

impl AdminShell {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            caps: InstanceAdminCaps::default(),
            page: AdminPage::Dashboard,
            content: None,
            phone_open: false,
            sidebar_nav: None,
        }
    }

    /// The nav in the shell's left island (`Route::Admin`'s sidebar): the island draws the
    /// surface and the corners, so this draws no background or border of its own.
    pub fn sidebar_nav(&mut self, cx: &mut Context<Self>) -> Entity<AdminNav> {
        if let Some(nav) = &self.sidebar_nav {
            return nav.clone();
        }
        let shell = cx.entity();
        let nav = cx.new(|cx| AdminNav::new(shell, cx));
        self.sidebar_nav = Some(nav.clone());
        cx.notify();
        nav
    }

    /// What this user may do on the instance (`InstancePermissionsView::admin`).
    pub fn set_caps(&mut self, caps: InstanceAdminCaps, cx: &mut Context<Self>) {
        self.caps = caps;
        cx.notify();
    }

    /// The page shown (from the route). On a phone this opens it, rather than showing the list.
    pub fn set_page(&mut self, page: AdminPage, cx: &mut Context<Self>) {
        self.page = page;
        self.phone_open = true;
        cx.notify();
    }

    /// The open page's view, built by the owner.
    pub fn set_content(&mut self, content: Option<AnyView>, cx: &mut Context<Self>) {
        self.content = content;
        cx.notify();
    }

    fn pick(&mut self, page: AdminPage, cx: &mut Context<Self>) {
        self.page = page;
        self.phone_open = true;
        cx.emit(AdminShellEvent::Open(page));
        cx.notify();
    }

    fn locked(&self, page: AdminPage) -> Option<String> {
        let (allowed, permission) = gate(&self.caps, page);
        (!allowed).then(|| needs(permission))
    }

    fn content(&self, window: &Window) -> AnyElement {
        match &self.content {
            Some(view) => view.clone().into_any_element(),
            None => div()
                .size_full()
                .p(spacing(if phone(window) { 2. } else { 3. }))
                .child(loading_rows("admin-content-loading", "Loading page", 4))
                .into_any_element(),
        }
    }

    fn nav(&self, phone: bool, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let header = div()
            .flex()
            .items_center()
            .gap(spacing(1.))
            .px(spacing(2.))
            .min_h(px(if phone { 56. } else { 64. }))
            .child(design_icon(LoungeIcon::ShieldUser, 24., sem.role.accent))
            .child(
                text(Variant::H6, "Admin")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(sem.role.text),
            );
        let rows: Vec<_> = PAGES
            .into_iter()
            .filter(|page| *page != AdminPage::SignIn || self.caps.sign_in)
            .map(|page| {
                let view = cx.weak_entity();
                let locked = self.locked(page);
                let colour = if locked.is_some() {
                    sem.role.text_dim
                } else if !phone && page == self.page {
                    // The selected row is the accent pill: its ink reads on it.
                    sem.role.on_accent
                } else {
                    sem.role.text_secondary
                };
                let mut row = ListRow::new(
                    SharedString::from(format!("admin-page-{}", key(page))),
                    label(page),
                )
                .leading(design_icon(icon(page), 22., colour))
                .selected(!phone && page == self.page)
                .disabled(locked.is_some());
                if locked.is_none() {
                    row = row.on_click(move |_, cx| {
                        view.update(cx, |shell, cx| shell.pick(page, cx)).ok();
                    });
                    if phone {
                        row = row.trailing(design_icon(
                            LoungeIcon::ChevronRight,
                            22.,
                            sem.role.text_secondary,
                        ));
                    }
                }
                match locked {
                    // The nav is narrow: the reason wraps under the entry rather than ending
                    // in an ellipsis.
                    Some(reason) => div()
                        .flex()
                        .flex_col()
                        .child(row)
                        .child(div().pl(px(50.)).pr(spacing(1.5)).pb(spacing(0.5)).child(
                            locked_note(
                                SharedString::from(format!("admin-page-{}-locked", key(page))),
                                reason,
                                cx,
                            ),
                        ))
                        .into_any_element(),
                    None => row.into_any_element(),
                }
            })
            .collect();
        let exit_view = cx.weak_entity();
        let exit = ListRow::new("admin-exit", "Back to the app")
            .leading(design_icon(
                LoungeIcon::LogOut,
                22.,
                sem.role.text_secondary,
            ))
            .on_click(move |_, cx| {
                exit_view
                    .update(cx, |_, cx| cx.emit(AdminShellEvent::Back))
                    .ok();
            });
        div()
            .id("admin-nav")
            .test_support()
            .role(Role::Navigation)
            .aria_label("Admin pages")
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(
                div()
                    .id("admin-nav-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(spacing(1.))
                    .pb(spacing(1.))
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(sem.role.hairline)
                    .p(spacing(1.))
                    .child(exit),
            )
            .into_any_element()
    }
}

/// The admin pages' nav in the shell's left island (`AdminShell::sidebar_nav`): the island draws
/// the surface and the corners, so this draws no background or border of its own.
pub struct AdminNav {
    shell: Entity<AdminShell>,
    _observe: Subscription,
}

impl AdminNav {
    fn new(shell: Entity<AdminShell>, cx: &mut Context<Self>) -> Self {
        // A page picked here or by the route: the selected row follows.
        let observe = cx.observe(&shell, |_, _, cx| cx.notify());
        Self {
            shell,
            _observe: observe,
        }
    }
}

impl Render for AdminNav {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.shell.update(cx, |shell, cx| shell.nav(false, cx))
    }
}

impl Render for AdminShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let root = div()
            .id("admin-shell")
            .test_support()
            .role(Role::Region)
            .aria_label("Admin")
            .size_full()
            .flex();
        if self.sidebar_nav.is_some() && !phone(window) {
            // The centre island's own surface and rounded corners show through: as the web, the
            // open page fills the island.
            return root.child(div().size_full().min_w_0().child(self.content(window)));
        }
        let root = root.bg(sem.role.ground);
        if !phone(window) {
            return root
                .child(
                    div()
                        .w(px(260.))
                        .flex_shrink_0()
                        .h_full()
                        .bg(sem.role.surface)
                        .border_r_1()
                        .border_color(sem.role.hairline)
                        .child(self.nav(false, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .w_full()
                                .max_w(px(1100.))
                                .h_full()
                                .child(self.content(window)),
                        ),
                );
        }
        if !self.phone_open {
            return root.child(
                div()
                    .size_full()
                    .bg(sem.role.surface)
                    .child(self.nav(true, cx)),
            );
        }
        let bar = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(spacing(1.))
            .px(spacing(1.))
            .min_h(px(56.))
            .border_b_1()
            .border_color(sem.role.hairline)
            .bg(sem.role.surface)
            .child(
                icon_button(
                    "admin-back",
                    LoungeIcon::ArrowLeft,
                    "Back to admin pages",
                    true,
                    sem.role.text_secondary,
                    cx,
                )
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.phone_open = false;
                    cx.emit(AdminShellEvent::Back);
                    cx.notify();
                })),
            )
            .child(
                text(Variant::H6, label(self.page))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(sem.role.text),
            );
        root.flex_col()
            .child(bar)
            .child(div().flex_1().min_h_0().child(self.content(window)))
    }
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}

/// For a page's stories: the admin shell in the app's frame, its nav in the rounded left island
/// and the page in the centre island, as the app draws `/admin/:page`. `page` `None` keeps a
/// phone on the list; `content` `None` is the page still loading.
#[cfg(feature = "stories")]
pub(crate) fn shell_frame(
    env: &crate::stories::StoryEnv,
    caps: InstanceAdminCaps,
    page: Option<AdminPage>,
    content: Option<AnyView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    use crate::nav::Route;
    use crate::shell::stories_impl::{Options, shell_view};
    use std::rc::Rc;
    let route = Route::Admin {
        page: page.unwrap_or(AdminPage::Dashboard),
    };
    let shell = cx.new(|cx| {
        let mut shell = AdminShell::new(window, cx);
        shell.set_caps(caps, cx);
        if let Some(page) = page {
            shell.set_page(page, cx);
        }
        shell.set_content(content, cx);
        shell
    });
    let nav_shell = shell.clone();
    let centre = shell;
    shell_view(
        env,
        Options {
            route: Some(route),
            messages: false,
            // The admin shell drills into a page on a phone, as the app does.
            phone_content: true,
            route_sidebar: Some(Rc::new(move |_, _, cx| {
                let nav = nav_shell.update(cx, |shell, cx| shell.sidebar_nav(cx));
                Some(nav.into_any_element())
            })),
            content: Some(Rc::new(move |_, _, _| centre.clone().into_any_element())),
            ..Options::default()
        },
        window,
        cx,
    )
}

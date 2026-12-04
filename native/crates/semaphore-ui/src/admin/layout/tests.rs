//! The admin shell in a window: which pages its caps open, what picking one emits, and the
//! phone's list, page and back arrow.

use super::{AdminShell, AdminShellEvent};
use crate::dms::rig::{Rig, rig};
use gpui_kit::AppContext as _;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use semaphore_core::model::{AdminPage, InstanceAdminCaps};

fn caps_invites() -> InstanceAdminCaps {
    InstanceAdminCaps {
        show_admin: true,
        invites_read: true,
        ..InstanceAdminCaps::default()
    }
}

fn caps_users() -> InstanceAdminCaps {
    InstanceAdminCaps {
        show_admin: true,
        users_read: true,
        ..InstanceAdminCaps::default()
    }
}

fn caps_all() -> InstanceAdminCaps {
    InstanceAdminCaps {
        show_admin: true,
        dashboard: true,
        settings_read: true,
        settings_write: true,
        users_read: true,
        users_update: true,
        users_ban: true,
        users_delete: true,
        storage: true,
        communities_read: true,
        communities_delete: true,
        invites_read: true,
        invites_create: true,
        invites_delete: true,
        roles_read: true,
        roles_write: true,
        is_owner: true,
        full_authority: true,
    }
}

fn shell_rig(
    cx: &mut TestAppContext,
    width: f32,
    caps: InstanceAdminCaps,
    open: Option<AdminPage>,
) -> Rig<AdminShell, AdminShellEvent> {
    rig(cx, width, move |window, cx| {
        let mut shell = AdminShell::new(window, cx);
        shell.set_caps(caps, cx);
        if let Some(open) = open {
            shell.set_page(open, cx);
        }
        shell
    })
}

#[gpui_kit::test]
fn shell_enables_pages_by_caps(cx: &mut TestAppContext) {
    let rig = shell_rig(cx, 1200., caps_invites(), None);
    for id in [
        "admin-page-dashboard",
        "admin-page-users",
        "admin-page-communities",
        "admin-page-roles",
        "admin-page-storage",
        "admin-page-settings",
    ] {
        assert!(rig.has(cx, id), "{id} is shown, disabled");
        rig.click(cx, id);
    }
    assert!(
        rig.events().is_empty(),
        "a page these caps don't open emits nothing"
    );
    rig.click(cx, "admin-page-invites");
    assert_eq!(rig.events(), [AdminShellEvent::Open(AdminPage::Invites)]);
}

#[gpui_kit::test]
fn shell_open_emits_the_page(cx: &mut TestAppContext) {
    let rig = shell_rig(cx, 1200., caps_users(), Some(AdminPage::Dashboard));
    rig.click(cx, "admin-page-users");
    assert_eq!(rig.events(), [AdminShellEvent::Open(AdminPage::Users)]);
}

#[gpui_kit::test]
fn shell_back_on_phone(cx: &mut TestAppContext) {
    let rig = shell_rig(cx, 390., caps_all(), None);
    assert!(rig.has(cx, "admin-nav"), "the list until a page is picked");
    rig.click(cx, "admin-page-users");
    assert!(!rig.has(cx, "admin-nav"), "the page instead of the list");
    rig.click(cx, "admin-back");
    assert!(rig.has(cx, "admin-nav"), "back to the list");
    rig.click(cx, "admin-exit");
    assert_eq!(
        rig.events(),
        [
            AdminShellEvent::Open(AdminPage::Users),
            AdminShellEvent::Back,
            AdminShellEvent::Back,
        ]
    );
}

/// The shell with its nav in a left island, as the app frame draws it: the nav and the shell's
/// content side by side, with the shell's events passed on.
struct Framed {
    nav: gpui_kit::Entity<super::AdminNav>,
    shell: gpui_kit::Entity<AdminShell>,
    _relay: gpui_kit::Subscription,
}

impl gpui_kit::EventEmitter<AdminShellEvent> for Framed {}

impl gpui_kit::Render for Framed {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::prelude::*;
        gpui_kit::div()
            .size_full()
            .flex()
            .child(
                gpui_kit::div()
                    .w(gpui_kit::px(260.))
                    .h_full()
                    .child(self.nav.clone()),
            )
            .child(
                gpui_kit::div()
                    .flex_1()
                    .h_full()
                    .child(self.shell.clone()),
            )
    }
}

fn framed_rig(
    cx: &mut TestAppContext,
    caps: InstanceAdminCaps,
    open: AdminPage,
) -> Rig<Framed, AdminShellEvent> {
    rig(cx, 1200., move |window, cx| {
        let shell = cx.new(|cx| {
            let mut shell = AdminShell::new(window, cx);
            shell.set_caps(caps, cx);
            shell.set_page(open, cx);
            shell
        });
        let nav = shell.update(cx, |shell, cx| shell.sidebar_nav(cx));
        let relay = cx.subscribe(&shell, |_, _, event: &AdminShellEvent, cx| {
            cx.emit(event.clone())
        });
        Framed {
            nav,
            shell,
            _relay: relay,
        }
    })
}

#[gpui_kit::test]
fn frame_nav_draws_once_and_picks_pages(cx: &mut TestAppContext) {
    let rig = framed_rig(cx, caps_users(), AdminPage::Dashboard);
    assert_eq!(
        rig.with(cx, |_, window, _| window.find_all("admin-nav").len()),
        1,
        "the island draws the nav; the shell draws none of its own"
    );
    rig.click(cx, "admin-page-users");
    assert_eq!(rig.events(), [AdminShellEvent::Open(AdminPage::Users)]);
}

/// The page the shell has open, which the island's nav draws as the selected row.
fn open_page(rig: &Rig<Framed, AdminShellEvent>, cx: &mut TestAppContext) -> AdminPage {
    rig.with(cx, |framed, _, cx| framed.read(cx).shell.read(cx).page)
}

#[gpui_kit::test]
fn frame_nav_selection_follows_the_page(cx: &mut TestAppContext) {
    // The kit exposes no selected state to the test window (a selected row is styling only), so
    // this checks the page the nav draws as selected, and that moving it redraws the nav.
    let rig = framed_rig(cx, caps_all(), AdminPage::Dashboard);
    assert_eq!(open_page(&rig, cx), AdminPage::Dashboard);
    let shell = rig.with(cx, |framed, _, cx| framed.read(cx).shell.clone());
    let nav = rig.with(cx, |framed, _, cx| framed.read(cx).nav.clone());
    let redraws = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = redraws.clone();
    let _watch = rig.with(cx, move |_, _, cx| {
        cx.observe(&nav, move |_, _| seen.set(seen.get() + 1))
    });
    rig.with(cx, |_, _, cx| {
        shell.update(cx, |shell, cx| shell.set_page(AdminPage::Users, cx));
    });
    assert_eq!(open_page(&rig, cx), AdminPage::Users);
    assert!(redraws.get() > 0, "the nav redraws for the new page");
}

#[gpui_kit::test]
fn frame_nav_locks_pages_without_the_cap(cx: &mut TestAppContext) {
    let rig = framed_rig(cx, caps_invites(), AdminPage::Invites);
    assert!(rig.has(cx, "admin-page-users-locked"), "says why");
    assert!(!rig.has(cx, "admin-page-invites-locked"));
    rig.click(cx, "admin-page-users");
    assert!(rig.events().is_empty(), "a locked page emits nothing");
    rig.click(cx, "admin-page-invites");
    assert_eq!(rig.events(), [AdminShellEvent::Open(AdminPage::Invites)]);
}

#[gpui_kit::test]
fn frame_nav_back_to_the_app_leaves_admin(cx: &mut TestAppContext) {
    let rig = framed_rig(cx, caps_all(), AdminPage::Users);
    rig.click(cx, "admin-exit");
    assert_eq!(rig.events(), [AdminShellEvent::Back]);
}

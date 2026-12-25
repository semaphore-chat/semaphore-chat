//! The admin shell's stories: an owner with every page, a user allowed only Invites, the page
//! loading, and a phone's list before a page is picked and with Users open. Each is drawn in the
//! app's frame: the nav in the rounded left island, the page in the centre island.
//! `rigs/shot/scripts/ua1-admin-shell-settings.steps` renders them all, on a desktop and a phone.

use crate::community_settings::common::{empty_line, settings_page};
use crate::stories::{Story, StoryEnv};
use gpui_kit::*;
use semaphore_core::model::{AdminPage, InstanceAdminCaps};

fn caps_owner() -> InstanceAdminCaps {
    InstanceAdminCaps {
        show_admin: true,
        dashboard: true,
        settings_read: true,
        settings_write: true,
        sign_in: true,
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

fn caps_invites_only() -> InstanceAdminCaps {
    InstanceAdminCaps {
        show_admin: true,
        invites_read: true,
        ..InstanceAdminCaps::default()
    }
}

/// What the owner hands the shell for the open page, while that page's own lane draws it.
struct Placeholder {
    label: &'static str,
}

impl Render for Placeholder {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        settings_page(
            "admin-placeholder",
            self.label,
            None,
            Vec::new(),
            empty_line("Not available yet.", cx),
            window,
            cx,
        )
    }
}

fn placeholder(label: &'static str, cx: &mut App) -> AnyView {
    cx.new(|_| Placeholder { label }).into()
}

type Build = fn(&StoryEnv, &mut Window, &mut App) -> AnyView;

/// In the app's frame, as `/admin/:page` draws: the nav in the left island and the page in the
/// centre island.
fn in_shell(
    env: &StoryEnv,
    caps: InstanceAdminCaps,
    page: Option<AdminPage>,
    content: Option<AnyView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    super::shell_frame(env, caps, page, content, window, cx)
}

pub(crate) fn stories() -> Vec<Story> {
    let all: Vec<(&'static str, Build)> = vec![
        ("admin-shell-owner", |env, window, cx| {
            in_shell(
                env,
                caps_owner(),
                Some(AdminPage::Dashboard),
                Some(placeholder("Dashboard", cx)),
                window,
                cx,
            )
        }),
        ("admin-shell-limited", |env, window, cx| {
            // On a phone the list is the state worth seeing: `set_page` would open the page.
            let open =
                (!crate::community_settings::common::phone(window)).then_some(AdminPage::Invites);
            in_shell(
                env,
                caps_invites_only(),
                open,
                Some(placeholder("Invites", cx)),
                window,
                cx,
            )
        }),
        ("admin-shell-loading", |env, window, cx| {
            in_shell(
                env,
                caps_owner(),
                Some(AdminPage::Dashboard),
                None,
                window,
                cx,
            )
        }),
        ("admin-shell-phone-list", |env, window, cx| {
            // No `set_page`: on a phone the shell shows the list until one is picked.
            in_shell(
                env,
                caps_owner(),
                None,
                Some(placeholder("Dashboard", cx)),
                window,
                cx,
            )
        }),
        ("admin-shell-phone-page", |env, window, cx| {
            in_shell(
                env,
                caps_owner(),
                Some(AdminPage::Users),
                Some(placeholder("Users", cx)),
                window,
                cx,
            )
        }),
    ];
    all.into_iter()
        .map(|(name, build)| Story::new(name, build))
        .collect()
}

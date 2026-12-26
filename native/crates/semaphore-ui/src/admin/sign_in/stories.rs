use super::SignInPage;
use crate::stories::{Story, StoryEnv};
use crate::theme::SemTheme;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    AdminPage, ErrorView, InstanceAdminCaps, LoadState, SignInSettingsRow, SignInSettingsView,
};

fn caps() -> InstanceAdminCaps {
    InstanceAdminCaps {
        show_admin: true,
        is_owner: true,
        sign_in: true,
        ..InstanceAdminCaps::default()
    }
}

fn view(rows: &[(&str, &str)]) -> SignInSettingsView {
    SignInSettingsView {
        code_sign_in: None,
        op: Default::default(),
        state: LoadState::Ready,
        rows: rows
            .iter()
            .map(|(label, value)| SignInSettingsRow {
                label: (*label).into(),
                value: (*value).into(),
            })
            .collect(),
        change_url: "https://chat.example.com/#/admin/sign-in".into(),
    }
}

fn ready() -> SignInSettingsView {
    view(&[
        ("Sign in with your provider", "On"),
        ("Issuer URL", "https://auth.example.com"),
        ("Client ID", "semaphore-chat"),
        ("Client secret", "Saved"),
        ("Scope", "openid email profile"),
        (
            "Redirect URI",
            "https://chat.example.com/api/auth/oidc/callback",
        ),
        ("Button text", "Sign in with Acme"),
        ("Auto register", "On"),
        ("Auto launch", "Off"),
        ("Admin claim", "None"),
        (
            "Password sign-in",
            "On: people can sign in with a username and password.",
        ),
        ("Accounts with no password", "3"),
    ])
}

/// The page with the "Sign in with a code" switch.
fn switch(on: bool, busy: bool) -> SignInSettingsView {
    let mut view = view(&[
        ("Sign in with your provider", "On"),
        ("Issuer URL", "https://auth.example.com"),
    ]);
    view.code_sign_in = Some(on);
    view.op.busy = busy;
    view
}

fn long() -> SignInSettingsView {
    let mut view = ready();
    let path = "a-very-long-path-segment".repeat(6);
    view.rows[1].value = format!("https://auth.example.com/{path}");
    view.rows[6].value = "Sign in with the Northwind Makers Guild single sign-on service".into();
    view
}

/// The page on the app's ground, as a story without the shell draws it.
struct Ground(AnyView);

impl Render for Ground {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.sem().role.ground)
            .child(self.0.clone())
    }
}

fn page(view: SignInSettingsView, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        let mut page = SignInPage::new(window, cx);
        page.set_caps(caps(), cx);
        page.set_view(view, cx);
        page
    })
    .into()
}

fn on_ground(view: SignInSettingsView, window: &mut Window, cx: &mut App) -> AnyView {
    let page = page(view, window, cx);
    cx.new(|_| Ground(page)).into()
}

type Build = fn(&StoryEnv, &mut Window, &mut App) -> AnyView;

pub(super) fn stories() -> Vec<Story> {
    let all: [(&'static str, Build); 9] = [
        ("admin-sign-in-loading", |_, window, cx| {
            on_ground(SignInSettingsView::default(), window, cx)
        }),
        ("admin-sign-in-failed", |_, window, cx| {
            let failed = SignInSettingsView {
                code_sign_in: None,
                op: Default::default(),
                state: LoadState::Failed {
                    error: ErrorView {
                        code: "INTERNAL".into(),
                        message: "boom".into(),
                        retryable: true,
                        retry_after_ms: None,
                    },
                },
                ..SignInSettingsView::default()
            };
            on_ground(failed, window, cx)
        }),
        ("admin-sign-in-long", |_, window, cx| {
            on_ground(long(), window, cx)
        }),
        ("admin-sign-in-light", |_, window, cx| {
            crate::stories::light_theme(cx);
            on_ground(ready(), window, cx)
        }),
        ("admin-sign-in-code-on", |_, window, cx| {
            on_ground(switch(true, false), window, cx)
        }),
        ("admin-sign-in-code-off", |_, window, cx| {
            on_ground(switch(false, false), window, cx)
        }),
        ("admin-sign-in-code-saving", |_, window, cx| {
            on_ground(switch(false, true), window, cx)
        }),
        ("admin-sign-in-code-light", |_, window, cx| {
            crate::stories::light_theme(cx);
            on_ground(switch(true, false), window, cx)
        }),
        ("admin-sign-in-in-shell", |env, window, cx| {
            let page = page(ready(), window, cx);
            super::super::layout::shell_frame(
                env,
                caps(),
                Some(AdminPage::SignIn),
                Some(page),
                window,
                cx,
            )
        }),
    ];
    all.into_iter()
        .map(|(name, build)| Story::new(name, build))
        .collect()
}

//! The screen that stands in for the app while the stored session can't be checked: the server
//! didn't answer. The session is still there; the app tries again by itself (`app/root/startup.rs`)
//! and says so. Drawn by the owner, which keeps the timers.

use crate::kit::{Button, Variant, spacing, text};
use crate::theme::SemTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::auth_forms::{SignInProblem, sign_in_problem, sign_in_problem_text};
use semaphore_core::model::ErrorView;

/// The line under the title: what the app is doing about it. By the error's code alone; never the
/// server's or the network's own words.
pub fn restore_hint(error: &ErrorView, retrying: bool) -> String {
    const KEEPS_TRYING: &str = "You're still signed in. We'll keep trying.";
    if retrying {
        return "Trying again\u{2026}".to_owned();
    }
    match sign_in_problem(error) {
        SignInProblem::Tls => format!(
            "{} {KEEPS_TRYING}",
            sign_in_problem_text(SignInProblem::Tls)
        ),
        _ => KEEPS_TRYING.to_owned(),
    }
}

/// "Can't reach {server}", with `restore_hint` under it, and the two ways on: sign in again, or
/// try now. While `retrying`, the hint says so and the button spins; both stay in place.
pub fn restore_unreachable(
    server: &str,
    error: &ErrorView,
    retrying: bool,
    sign_in_again: impl Fn(&mut Window, &mut App) + 'static,
    try_again: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let sem = cx.sem().clone();
    div()
        .id("restore-unreachable")
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(spacing(1.5))
        .p(spacing(2.))
        .child(text(Variant::H5, format!("Can't reach {server}")).text_center())
        .child(
            div()
                .id("restore-hint")
                .max_w(px(480.))
                .text_color(sem.role.text_secondary)
                .child(text(Variant::Body2, restore_hint(error, retrying)).text_center()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(spacing(1.))
                .child(
                    Button::new("restore-sign-in", "Sign in again")
                        .text()
                        .on_click(move |_, window, cx| sign_in_again(window, cx)),
                )
                .child(
                    Button::new("restore-retry", "Try again")
                        .primary()
                        .loading(retrying)
                        .on_click(move |_, window, cx| try_again(window, cx)),
                ),
        )
}

#[cfg(feature = "stories")]
pub(super) fn stories() -> Vec<crate::stories::Story> {
    use crate::stories::Story;

    struct Waiting {
        server: &'static str,
        code: &'static str,
        retrying: bool,
    }

    impl Render for Waiting {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let error = ErrorView {
                code: self.code.into(),
                message: "connection refused by 10.0.0.3".into(),
                retryable: true,
                retry_after_ms: None,
            };
            div()
                .size_full()
                .bg(cx.sem().role.ground)
                .text_color(cx.sem().role.text)
                .child(restore_unreachable(
                    self.server,
                    &error,
                    self.retrying,
                    |_, _| {},
                    |_, _| {},
                    cx,
                ))
        }
    }

    vec![
        Story::new("restore-unreachable-waiting", |_, _, cx| {
            cx.new(|_| Waiting {
                server: "chat.example.com",
                code: "CLIENT_UNREACHABLE",
                retrying: false,
            })
            .into()
        }),
        Story::new("restore-unreachable-retrying", |_, _, cx| {
            cx.new(|_| Waiting {
                server: "chat.example.com",
                code: "CLIENT_UNREACHABLE",
                retrying: true,
            })
            .into()
        }),
        Story::new("restore-unreachable-tls", |_, _, cx| {
            cx.new(|_| Waiting {
                server: "a-rather-long-server-name.chat.example.community",
                code: "CLIENT_TLS",
                retrying: false,
            })
            .into()
        }),
    ]
}

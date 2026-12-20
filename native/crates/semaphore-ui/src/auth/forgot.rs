//! `ForgotPasswordScreen`, after `ForgotPasswordPage.tsx`: the email, then "we've sent a reset
//! link". The mail's link is a web URL; its success card also takes one pasted back here (the
//! whole URL or just the token) and opens the native reset screen with it.

use super::{brand, card, event_link, page, title};
use crate::kit::{
    Alert, Button, Severity, TextField, Variant, spacing, submit_on_enter, text, text_state,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForgotEvent {
    /// "Send reset link": `Core::forgot_password(email)`. Answer with `set_sent(true)`, or
    /// `set_error`.
    Submit { email: String },
    /// A reset link or token pasted into the success card: the owner opens the reset screen.
    OpenReset { token: String },
    /// "Back to login".
    Back,
}
// The pasted-link rules live in core, shared with the mobile apps.
pub use semaphore_core::auth_forms::{
    Origin, PastedReset, reset_from_input, server_host, wrong_server_message,
};

pub struct ForgotPasswordScreen {
    pub(super) email: Entity<InputState>,
    /// The pasted reset link or token, on the success card.
    pub(super) reset_link: Entity<InputState>,
    busy: bool,
    sent: bool,
    error: Option<String>,
    /// Why the pasted link wasn't one, under its field.
    link_error: Option<String>,
    /// The server this app uses, which a pasted web link must come from.
    server_url: Option<String>,
    tried: bool,
    took_focus: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ForgotEvent> for ForgotPasswordScreen {}

impl ForgotPasswordScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let email = text_state(window, cx, false);
        let reset_link = text_state(window, cx, false);
        let mut _subscriptions = vec![
            cx.observe(&email, |_, _, cx| cx.notify()),
            cx.observe(&reset_link, |_, _, cx| cx.notify()),
        ];
        _subscriptions.extend(submit_on_enter(
            std::slice::from_ref(&email),
            window,
            cx,
            |screen, _, cx| screen.submit(cx),
        ));
        _subscriptions.extend(submit_on_enter(
            std::slice::from_ref(&reset_link),
            window,
            cx,
            |screen, _, cx| screen.open_pasted_link(cx),
        ));
        Self {
            email,
            reset_link,
            busy: false,
            sent: false,
            error: None,
            link_error: None,
            server_url: None,
            tried: false,
            took_focus: false,
            _subscriptions,
        }
    }

    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        if busy {
            self.error = None;
        }
        cx.notify();
    }

    /// Why the pasted link was refused, under its field.
    pub fn link_error(&self) -> Option<&str> {
        self.link_error.as_deref()
    }

    /// The server this app uses: a pasted web reset link must come from it. Without one, a web
    /// link is refused (a bare token still works; the reset card names where it posts).
    pub fn set_server_url(&mut self, server_url: Option<String>, cx: &mut Context<Self>) {
        self.server_url = server_url;
        cx.notify();
    }

    /// The server took it: "If an account with that email exists, we've sent a reset link."
    pub fn set_sent(&mut self, sent: bool, cx: &mut Context<Self>) {
        self.sent = sent;
        self.busy = false;
        self.link_error = None;
        cx.notify();
    }

    pub fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        self.busy = false;
        cx.notify();
    }

    /// Fills the email, for stories and tests.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn preset(&mut self, email: &str, window: &mut Window, cx: &mut Context<Self>) {
        let email = email.to_owned();
        self.email
            .update(cx, |field, cx| field.set_value(email, window, cx));
        cx.notify();
    }

    /// "Continue" under the pasted link: the token it carries, or why it doesn't carry one.
    pub(crate) fn open_pasted_link(&mut self, cx: &mut Context<Self>) {
        let pasted = self.reset_link.read(cx).value().to_string();
        match reset_from_input(&pasted, self.server_url.as_deref()) {
            PastedReset::Token(token) => {
                self.link_error = None;
                cx.emit(ForgotEvent::OpenReset { token });
            }
            PastedReset::WrongServer { link, server } => {
                self.link_error = Some(wrong_server_message(&link, &server));
            }
            PastedReset::NoServer => {
                self.link_error = Some(
                    "Couldn't tell which server this app uses, so the link can't be checked."
                        .into(),
                );
            }
            PastedReset::NotALink => {
                self.link_error = Some("That doesn't look like a reset link.".into());
            }
        }
        cx.notify();
    }

    /// Fills the pasted-link field, for stories and tests.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn preset_reset_link(
        &mut self,
        link: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let link = link.to_owned();
        self.reset_link
            .update(cx, |field, cx| field.set_value(link, window, cx));
        cx.notify();
    }

    pub(crate) fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.tried = true;
        let email = self.email.read(cx).value().trim().to_owned();
        if !email.is_empty() {
            cx.emit(ForgotEvent::Submit { email });
        }
        cx.notify();
    }
}

impl Render for ForgotPasswordScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.took_focus && !self.sent {
            self.took_focus = true;
            self.email.update(cx, |field, cx| field.focus(window, cx));
        }
        let sem = cx.sem().clone();
        let back = div().text_color(sem.role.text_secondary).child(event_link(
            "forgot-back",
            "Back to sign in",
            ForgotEvent::Back,
            cx,
        ));
        let head = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .child(brand(&sem).mb(spacing(1.)))
            .child(
                title(
                    &sem,
                    if self.sent {
                        "Check your email"
                    } else {
                        "Forgot your password?"
                    },
                )
                .mb(spacing(2.)),
            );
        let body = if self.sent {
            head.child(
                div()
                    .id("forgot-sent")
                    .test_support()
                    .w_full()
                    .mb(spacing(2.))
                    .child(Alert::new(
                        "auth-forgot-alert-1",
                        Severity::Success,
                        "If an account with that email exists, we've sent a reset link.",
                    )),
            )
            .child(
                div()
                    .id("forgot-paste")
                    .test_support()
                    .w_full()
                    .mb(spacing(2.))
                    .flex()
                    .flex_col()
                    .gap(spacing(1.))
                    .child(
                        text(
                            Variant::Body2,
                            "Have a reset link? Paste it here to finish in the app.",
                        )
                        .text_color(sem.role.text_secondary),
                    )
                    .child({
                        let field = TextField::new(
                            "forgot-reset-link",
                            &self.reset_link,
                            "Reset link or token",
                        )
                        .error(self.link_error.is_some());
                        match self.link_error.clone() {
                            Some(message) => field.helper(message),
                            None => field,
                        }
                    })
                    .child(
                        Button::new("forgot-reset-open", "Continue")
                            .soft()
                            .full_width()
                            .on_click(cx.listener(|screen, _, _, cx| screen.open_pasted_link(cx))),
                    ),
            )
            .child(back)
        } else {
            let empty = self.tried && self.email.read(cx).value().trim().is_empty();
            head.child(
                text(
                    Variant::Body2,
                    "Enter your account email and we'll send you a link to reset your password.",
                )
                .text_color(sem.role.text_secondary)
                .text_center()
                .mb(spacing(2.)),
            )
            .children(self.error.clone().map(|message| {
                div()
                    .id("forgot-error")
                    .test_support()
                    .w_full()
                    .mb(spacing(2.))
                    .child(Alert::new(
                        "auth-forgot-alert-2",
                        Severity::Danger,
                        if message.is_empty() {
                            "Something went wrong. Please try again.".to_owned()
                        } else {
                            message
                        },
                    ))
            }))
            .child(
                div().w_full().mb(spacing(2.)).child(
                    TextField::new("forgot-email", &self.email, "Email")
                        .required(true)
                        .disabled(self.busy)
                        .error(empty)
                        .when(empty, |field| field.helper("Enter your email")),
                ),
            )
            .child(
                div().w_full().mb(spacing(2.)).child(
                    Button::new("forgot-submit", "Send reset link")
                        .primary()
                        .full_width()
                        .loading(self.busy)
                        .on_click(cx.listener(|screen, _, _, cx| screen.submit(cx))),
                ),
            )
            .child(back)
        };
        page("forgot-screen", &sem, card(sem.role.surface, body))
    }
}

#[cfg(feature = "stories")]
pub(super) fn stories() -> Vec<crate::stories::Story> {
    use crate::stories::Story;

    fn screen(
        window: &mut Window,
        cx: &mut App,
        setup: impl FnOnce(&mut ForgotPasswordScreen, &mut Window, &mut Context<ForgotPasswordScreen>),
    ) -> AnyView {
        cx.new(|cx| {
            let mut screen = ForgotPasswordScreen::new(window, cx);
            setup(&mut screen, window, cx);
            screen
        })
        .into()
    }

    vec![
        Story::new("auth-forgot", |_, window, cx| {
            screen(window, cx, |_, _, _| {})
        }),
        Story::new("auth-forgot-light", |_, window, cx| {
            crate::stories::light_theme(cx);
            screen(window, cx, |_, _, _| {})
        }),
        Story::new("auth-forgot-empty", |_, window, cx| {
            screen(window, cx, |screen, _, _| screen.tried = true)
        }),
        Story::new("auth-forgot-busy", |_, window, cx| {
            screen(window, cx, |screen, window, cx| {
                screen.preset("ava@example.com", window, cx);
                screen.set_busy(true, cx);
            })
        }),
        Story::new("auth-forgot-sent", |_, window, cx| {
            screen(window, cx, |screen, _, cx| screen.set_sent(true, cx))
        }),
        Story::new("auth-forgot-sent-pasted", |_, window, cx| {
            screen(window, cx, |screen, window, cx| {
                screen.set_sent(true, cx);
                screen.preset_reset_link(
                    "https://chat.example.com/reset-password?token=aB3x9Q2w",
                    window,
                    cx,
                );
            })
        }),
        Story::new("auth-forgot-sent-other-server", |_, window, cx| {
            screen(window, cx, |screen, _, cx| {
                screen.set_sent(true, cx);
                screen.link_error =
                    Some(wrong_server_message("chat.example.org", "chat.example.com"));
            })
        }),
        Story::new("auth-forgot-sent-bad-link", |_, window, cx| {
            screen(window, cx, |screen, _, cx| {
                screen.set_sent(true, cx);
                screen.link_error = Some("That doesn't look like a reset link.".into());
            })
        }),
        Story::new("auth-forgot-failed", |_, window, cx| {
            screen(window, cx, |screen, window, cx| {
                screen.preset("ava@example.com", window, cx);
                screen.set_error(Some(String::new()), cx);
            })
        }),
    ]
}

//! `RegisterScreen`, after `RegisterPage.tsx`, with the server's rules (`CreateUserDto`): a username
//! of 2 to 32 letters, numbers, `_` and `-`, a password of 8 to 128 characters, an optional email,
//! and the invite code, which today's backend always takes.

use super::{brand, card, event_link, page, title};
use crate::kit::{
    Alert, Button, Severity, TextField, Variant, spacing, submit_on_enter, text, text_state,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{RegisterForm, RegistrationMode};
// The form's rules live in core, shared with the mobile apps.
pub use semaphore_core::auth_forms::{
    PASSWORD_MAX, PASSWORD_MIN, RegisterField, USERNAME_MAX, USERNAME_MIN, validate_register,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterEvent {
    /// "Register" with a valid form: `Core::register(form)`, which signs in after. Answer with
    /// `set_busy` and `set_error`.
    Submit(RegisterForm),
    /// "Login here", or "Back to sign in" when registration is closed.
    SignIn,
    ChangeServer,
}

pub struct RegisterScreen {
    mode: RegistrationMode,
    server_url: String,
    server_name: String,
    pub(super) username: Entity<InputState>,
    email: Entity<InputState>,
    pub(super) password: Entity<InputState>,
    code: Entity<InputState>,
    /// The code came with an invite link: it's shown, not typed.
    code_locked: bool,
    busy: bool,
    error: Option<String>,
    tried: bool,
    took_focus: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<RegisterEvent> for RegisterScreen {}

impl RegisterScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let username = text_state(window, cx, false);
        let email = text_state(window, cx, false);
        let password = text_state(window, cx, true);
        let code = text_state(window, cx, false);
        let fields = [
            username.clone(),
            email.clone(),
            password.clone(),
            code.clone(),
        ];
        let mut _subscriptions: Vec<Subscription> = fields
            .iter()
            .map(|field| cx.observe(field, |_, _, cx| cx.notify()))
            .collect();
        _subscriptions.extend(submit_on_enter(&fields, window, cx, |screen, _, cx| {
            screen.submit(cx)
        }));
        Self {
            mode: RegistrationMode::default(),
            server_url: String::new(),
            server_name: String::new(),
            username,
            email,
            password,
            code,
            code_locked: false,
            busy: false,
            error: None,
            tried: false,
            took_focus: false,
            _subscriptions,
        }
    }

    /// `ServerInfo::registration`.
    pub fn set_mode(&mut self, mode: RegistrationMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    /// The server this registers on, for the "Server:" line.
    pub fn set_server(&mut self, url: String, name: Option<String>, cx: &mut Context<Self>) {
        self.server_name = name.unwrap_or_else(|| url.clone());
        self.server_url = url;
        cx.notify();
    }

    /// An invite's code, from its link: filled in and not editable.
    pub fn set_invite_code(&mut self, code: String, window: &mut Window, cx: &mut Context<Self>) {
        self.code
            .update(cx, |field, cx| field.set_value(code, window, cx));
        self.code_locked = true;
        cx.notify();
    }

    /// `Core::register` is on its way (and the sign-in after it).
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        if busy {
            self.error = None;
        }
        cx.notify();
    }

    /// The server's refusal (`CoreError::Failed`'s message), until the next try.
    pub fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        self.busy = false;
        cx.notify();
    }

    /// The form as it stands. An empty email is none.
    pub fn form(&self, cx: &App) -> RegisterForm {
        let email = self.email.read(cx).value().trim().to_owned();
        RegisterForm {
            username: self.username.read(cx).value().trim().to_owned(),
            password: self.password.read(cx).value().to_string(),
            email: (!email.is_empty()).then_some(email),
            invite_code: self.code.read(cx).value().trim().to_owned(),
        }
    }

    /// Fills the fields, for stories and tests.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn preset(
        &mut self,
        username: &str,
        email: &str,
        password: &str,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (field, value) in [
            (&self.username, username),
            (&self.email, email),
            (&self.password, password),
            (&self.code, code),
        ] {
            let value = value.to_owned();
            field.update(cx, |field, cx| field.set_value(value, window, cx));
        }
        cx.notify();
    }

    /// An invite-only server needs a code; an open one takes an account without it.
    fn invite_required(&self) -> bool {
        self.mode == RegistrationMode::InviteOnly
    }

    pub(crate) fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.mode == RegistrationMode::Closed {
            return;
        }
        self.tried = true;
        let form = self.form(cx);
        if validate_register(&form, self.invite_required()).is_empty() {
            cx.emit(RegisterEvent::Submit(form));
        }
        cx.notify();
    }

    fn server_line(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap_x(px(4.))
            .mb(spacing(2.))
            .text_color(sem.role.text_secondary)
            .child(text(Variant::Body2, "Server:"))
            .child(
                text(Variant::Body2, self.server_name.clone())
                    .font_weight(FontWeight(700.))
                    .max_w_full()
                    .truncate(),
            )
            .child(text(Variant::Body2, "·"))
            .child(event_link(
                "register-change-server",
                "Change server",
                RegisterEvent::ChangeServer,
                cx,
            ))
    }

    fn closed(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .child(brand(&sem).mb(spacing(1.)))
            .child(title(&sem, "Registration is closed").mb(spacing(2.)))
            .child(self.server_line(cx))
            .child(
                div()
                    .id("register-closed")
                    .test_support()
                    .w_full()
                    .mb(spacing(2.))
                    .child(Alert::new(
                        "auth-register-alert-1",
                        Severity::Info,
                        "Registration is closed on this server. Ask an administrator for an account.",
                    )),
            )
            .child(
                Button::new("register-back", "Back to sign in")
                    .primary()
                    .full_width()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(RegisterEvent::SignIn))),
            )
    }

    fn form_body(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let form = self.form(cx);
        let invite_required = self.invite_required();
        let errors = if self.tried {
            validate_register(&form, invite_required)
        } else {
            Vec::new()
        };
        let error_of = |field: RegisterField| {
            errors
                .iter()
                .find(|(at, _)| *at == field)
                .map(|(_, message)| message.clone())
        };
        let field = |child: TextField| div().w_full().mb(spacing(2.)).child(child);
        let busy = self.busy;
        let (username_error, email_error, password_error, code_error) = (
            error_of(RegisterField::Username),
            error_of(RegisterField::Email),
            error_of(RegisterField::Password),
            error_of(RegisterField::InviteCode),
        );
        let code_helper = if self.code_locked {
            "From your invite link".to_owned()
        } else if invite_required {
            "This server is invite-only: enter the code you were given".to_owned()
        } else {
            "Optional: ask someone on this server for an invite code".to_owned()
        };
        let code_label = if invite_required || self.code_locked {
            "Invite code"
        } else {
            "Invite code (optional)"
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .child(brand(&sem).mb(spacing(1.)))
            .child(title(&sem, "Create an account").mb(spacing(2.)))
            .child(self.server_line(cx))
            .children(self.error.clone().map(|message| {
                div()
                    .id("register-error")
                    .test_support()
                    .w_full()
                    .mb(spacing(2.))
                    .child(Alert::new(
                        "auth-register-alert-2",
                        Severity::Danger,
                        if message.is_empty() {
                            "Registration failed. Please try again.".to_owned()
                        } else {
                            message
                        },
                    ))
            }))
            .child(field(
                TextField::new("register-username", &self.username, "Username")
                    .required(true)
                    .disabled(busy)
                    .error(username_error.is_some())
                    .helper(
                        username_error.unwrap_or_else(|| "Letters, numbers, _ and -".to_owned()),
                    ),
            ))
            .child(field(
                TextField::new("register-email", &self.email, "Email")
                    .disabled(busy)
                    .error(email_error.is_some())
                    .helper(
                        email_error
                            .unwrap_or_else(|| "Optional: for resetting your password".to_owned()),
                    ),
            ))
            .child(field(
                TextField::new("register-password", &self.password, "Password")
                    .required(true)
                    .disabled(busy)
                    .error(password_error.is_some())
                    .helper(
                        password_error.unwrap_or_else(|| {
                            format!("Must be at least {PASSWORD_MIN} characters")
                        }),
                    ),
            ))
            .child(field(
                TextField::new("register-code", &self.code, code_label)
                    .required(invite_required)
                    .disabled(busy || self.code_locked)
                    .error(code_error.is_some())
                    .helper(code_error.unwrap_or(code_helper)),
            ))
            .child(
                div().w_full().mb(spacing(2.)).child(
                    Button::new("register-submit", "Register")
                        .primary()
                        .full_width()
                        .loading(busy)
                        .on_click(cx.listener(|screen, _, _, cx| screen.submit(cx))),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_x(px(4.))
                    .text_color(sem.role.text_secondary)
                    .child(text(Variant::Body2, "Already have an account?"))
                    .child(event_link(
                        "register-sign-in",
                        "Sign in",
                        RegisterEvent::SignIn,
                        cx,
                    )),
            )
    }
}

impl Render for RegisterScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.took_focus && self.mode != RegistrationMode::Closed {
            self.took_focus = true;
            self.username
                .update(cx, |field, cx| field.focus(window, cx));
        }
        let sem = cx.sem().clone();
        let body = if self.mode == RegistrationMode::Closed {
            self.closed(cx)
        } else {
            self.form_body(cx)
        };
        page("register-screen", &sem, card(sem.role.surface, body))
    }
}

#[cfg(feature = "stories")]
pub(super) fn stories() -> Vec<crate::stories::Story> {
    use crate::stories::Story;

    fn screen(
        mode: RegistrationMode,
        window: &mut Window,
        cx: &mut App,
        setup: impl FnOnce(&mut RegisterScreen, &mut Window, &mut Context<RegisterScreen>),
    ) -> AnyView {
        cx.new(|cx| {
            let mut screen = RegisterScreen::new(window, cx);
            screen.set_mode(mode, cx);
            screen.set_server("https://chat.example.com".into(), Some("Ladle".into()), cx);
            setup(&mut screen, window, cx);
            screen
        })
        .into()
    }

    vec![
        Story::new("auth-register-open", |_, window, cx| {
            screen(RegistrationMode::Open, window, cx, |_, _, _| {})
        }),
        Story::new("auth-register-light", |_, window, cx| {
            crate::stories::light_theme(cx);
            screen(RegistrationMode::Open, window, cx, |_, _, _| {})
        }),
        Story::new("auth-register-invite-only", |_, window, cx| {
            screen(RegistrationMode::InviteOnly, window, cx, |_, _, _| {})
        }),
        Story::new("auth-register-invite-required", |_, window, cx| {
            screen(
                RegistrationMode::InviteOnly,
                window,
                cx,
                |screen, window, cx| {
                    screen.preset(
                        "ava_chen",
                        "ava@example.com",
                        "hunter2hunter2",
                        "",
                        window,
                        cx,
                    );
                    screen.tried = true;
                },
            )
        }),
        Story::new("auth-register-closed", |_, window, cx| {
            screen(RegistrationMode::Closed, window, cx, |_, _, _| {})
        }),
        Story::new("auth-register-errors", |_, window, cx| {
            screen(
                RegistrationMode::InviteOnly,
                window,
                cx,
                |screen, window, cx| {
                    screen.preset("a b", "not-an-email", "short", "", window, cx);
                    screen.tried = true;
                },
            )
        }),
        Story::new("auth-register-invite-code", |_, window, cx| {
            screen(
                RegistrationMode::InviteOnly,
                window,
                cx,
                |screen, window, cx| {
                    screen.set_invite_code("WELCOME-2026".into(), window, cx);
                },
            )
        }),
        Story::new("auth-register-busy", |_, window, cx| {
            screen(RegistrationMode::Open, window, cx, |screen, window, cx| {
                screen.preset(
                    "ava_chen",
                    "ava@example.com",
                    "hunter2hunter2",
                    "WELCOME",
                    window,
                    cx,
                );
                screen.set_busy(true, cx);
            })
        }),
        Story::new("auth-register-failed", |_, window, cx| {
            screen(
                RegistrationMode::InviteOnly,
                window,
                cx,
                |screen, window, cx| {
                    screen.preset("ava_chen", "", "hunter2hunter2", "OLD-CODE", window, cx);
                    screen.set_error(Some("Invalid or expired invite code".into()), cx);
                },
            )
        }),
    ]
}

//! Auth screens: server URL (`ConnectionWizard`'s details step), sign-in (`LoginPage`), and the entry
//! to browser sign-in (`BrowserLoginPanel`). The flow only draws and reports: [`AuthEvent`] goes to
//! the owner, who calls `Core::sign_in` and sets [`AuthScreen::set_session`] from what comes back.
//!
//! W3-ui-auth adds, each its own view the owner swaps in like `AuthScreen`:
//! - `RegisterScreen` (`RegisterPage.tsx`): by the server's `RegistrationMode`, always with an
//!   invite code; a "registration is closed" card when it's closed.
//! - `ForgotPasswordScreen` (`ForgotPasswordPage.tsx`): the email form, then a card that also
//!   takes a pasted reset link.
//! - `ResetPasswordScreen` (`ResetPasswordPage.tsx`): the new password twice, from the link's
//!   token, with missing-token, refusal and success states.
//! - `InviteScreen` (`JoinInvitePage.tsx`): an invite link's preview, usable or invalid, and the message
//!   for one opened while signed in.

mod forgot;
mod invite;
mod register;
mod reset;
#[cfg(test)]
mod tests;

pub use forgot::{
    ForgotEvent, ForgotPasswordScreen, Origin, PastedReset, reset_from_input, server_host,
    wrong_server_message,
};
pub use invite::{InviteEvent, InviteJoinState, InviteScreen};
pub use register::{
    PASSWORD_MAX, PASSWORD_MIN, RegisterEvent, RegisterField, RegisterScreen, USERNAME_MAX,
    USERNAME_MIN, validate_register,
};
pub use reset::{
    DONE as RESET_DONE, MISMATCH as RESET_MISMATCH, ResetErrors, ResetEvent, ResetPasswordScreen,
    TOO_LONG as RESET_TOO_LONG, TOO_SHORT as RESET_TOO_SHORT, can_submit as can_submit_reset,
    target_line as reset_target_line, validate_reset,
};

use crate::kit::{
    Alert, Button, ButtonSize, LiveElement, Severity, Spinner, TextField, Variant, link, spacing,
    text, text_state,
};
use crate::theme::{FONT_FAMILY, SemTheme};
use gpui_kit::accesskit::Live;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    BrowserSignInFailure, BrowserSignInView, RegisterRequirements, RegistrationMode, SessionState,
};
use semaphore_design::lounge::{LAYOUT_DIALOG_SM, RADIUS_CARD};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthEvent {
    /// U-freeze (US1): "Set it up in a browser": the owner opens `url` with the system's link
    /// handler (`ServerInfo::needs_setup`).
    OpenInBrowser {
        url: String,
    },
    /// Test and save this server.
    ConnectServer {
        url: String,
        name: Option<String>,
    },
    SignIn {
        server_url: String,
        username: String,
        password: String,
    },
    BrowserSignIn {
        server_url: String,
    },
    CancelBrowserSignIn,
    ChangeServer,
    ForgotPassword,
    Register,
}

/// `BrowserLoginPhase` and `BrowserLoginError`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowserLogin {
    /// This server has no browser sign-in.
    Unavailable,
    #[default]
    Idle,
    Waiting,
    Finishing,
    Denied,
    TimedOut,
    Failed,
}

impl BrowserLogin {
    /// What the sign-in screen shows for `Core::browser_sign_in`, on a server that offers it
    /// (`ServerInfo::browser_sign_in`) or not.
    pub fn from_view(view: &BrowserSignInView, offered: bool) -> Self {
        if !offered {
            return Self::Unavailable;
        }
        match view {
            BrowserSignInView::Idle => Self::Idle,
            BrowserSignInView::Waiting { .. } => Self::Waiting,
            BrowserSignInView::Redeeming => Self::Finishing,
            BrowserSignInView::Failed { reason } => match reason {
                BrowserSignInFailure::Denied => Self::Denied,
                BrowserSignInFailure::TimedOut => Self::TimedOut,
                BrowserSignInFailure::NotOffered => Self::Unavailable,
                BrowserSignInFailure::Refused { .. }
                | BrowserSignInFailure::ListenFailed { .. } => Self::Failed,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStep {
    ServerUrl {
        /// Set while the connection is being tested.
        testing: bool,
        error: Option<String>,
    },
    SignIn {
        server_url: String,
        server_name: String,
        browser: BrowserLogin,
        /// Why we're back here: `SIGN_OUT_MESSAGES`.
        notice: Option<String>,
        password_reset: bool,
    },
}

pub struct AuthScreen {
    step: AuthStep,
    session: SessionState,
    requirements: RegisterRequirements,
    /// `ServerInfo::needs_setup`'s web address: this server has no users yet.
    setup_url: Option<String>,
    server_url: Entity<InputState>,
    server_name: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    focus: FocusHandle,
    took_focus: bool,
}

impl EventEmitter<AuthEvent> for AuthScreen {}

impl AuthScreen {
    /// U-freeze (US1): the probed server has no users yet (`ServerInfo::needs_setup`): the
    /// connect step shows "set this server up in a browser" with `web_url` to open. `None`
    /// hides it. Drawn by US1.
    pub fn set_setup_needed(&mut self, web_url: Option<String>, cx: &mut Context<Self>) {
        self.setup_url = web_url;
        cx.notify();
    }

    /// U-freeze (US1): what the register form asks for (`Core::register_requirements()`).
    /// Drawn by US1.
    pub fn set_register_requirements(
        &mut self,
        requirements: RegisterRequirements,
        cx: &mut Context<Self>,
    ) {
        self.requirements = requirements;
        cx.notify();
    }

    pub fn new(step: AuthStep, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            step,
            session: SessionState::SignedOut,
            requirements: requirements_of(RegistrationMode::default()),
            setup_url: None,
            server_url: text_state(window, cx, false),
            server_name: text_state(window, cx, false),
            username: text_state(window, cx, false),
            password: text_state(window, cx, true),
            focus: cx.focus_handle(),
            took_focus: false,
        }
    }

    /// The step on screen.
    pub fn step(&self) -> &AuthStep {
        &self.step
    }

    pub fn set_step(&mut self, step: AuthStep, cx: &mut Context<Self>) {
        self.step = step;
        cx.notify();
    }

    /// Fills in the server URL field, for an app that remembers or was told one.
    pub fn set_server_url(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url = url.to_owned();
        self.server_url
            .update(cx, |field, cx| field.set_value(url, window, cx));
        cx.notify();
    }

    pub fn set_session(&mut self, session: SessionState, cx: &mut Context<Self>) {
        self.session = session;
        cx.notify();
    }

    /// `ServerInfo::registration`: "Register here" shows unless it's `Closed`.
    pub fn set_registration(&mut self, mode: RegistrationMode, cx: &mut Context<Self>) {
        self.requirements = requirements_of(mode);
        cx.notify();
    }

    fn render_setup_notice(
        &self,
        web_url: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sem = cx.sem().clone();
        let view = cx.entity().downgrade();
        let open_url = web_url.to_owned();
        card(
            sem.role.surface,
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .child(brand(&sem).mb(spacing(1.)))
                .child(title(&sem, "Set up this server").mb(spacing(2.)))
                .child(
                    div().w_full().mb(spacing(2.)).flex().justify_center().child(
                        text(Variant::Body2, web_url.to_owned())
                            .text_color(sem.role.text_secondary)
                            .min_w_0()
                            .truncate(),
                    ),
                )
                .child(
                    div().w_full().mb(spacing(2.)).child(Alert::new("auth-alert-1", 
                        Severity::Info,
                        "This server isn't set up yet. Set it up in a browser first, then sign in here.",
                    )),
                )
                .child(
                    div().w_full().mb(spacing(2.)).child(
                        Button::new("auth-setup-open", "Open in browser")
                            .primary()
                            .size(ButtonSize::Lg)
                            .full_width()
                            .on_click(move |_, _, cx| {
                                view.update(cx, |_, cx| {
                                    cx.emit(AuthEvent::OpenInBrowser {
                                        url: open_url.clone(),
                                    })
                                })
                                .ok();
                            }),
                    ),
                )
                .child({
                    let view = cx.entity().downgrade();
                    link("auth-setup-change-server", "Change server", cx, move |_, cx| {
                        view.update(cx, |screen, cx| {
                            // The notice belongs to the server we're leaving.
                            screen.setup_url = None;
                            cx.emit(AuthEvent::ChangeServer);
                            cx.notify();
                        })
                        .ok();
                    })
                }),
        )
    }

    fn render_server_url(
        &self,
        testing: bool,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sem = cx.sem().clone();
        let view = cx.entity().downgrade();
        let (url_state, name_state) = (self.server_url.clone(), self.server_name.clone());
        let can_connect = !testing && !url_state.read(cx).value().trim().is_empty();
        card(
            sem.role.surface,
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(spacing(2.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(spacing(0.5))
                        .mb(spacing(1.))
                        .child(brand(&sem))
                        .child(title(&sem, "Connect to a server")),
                )
                .child(
                    TextField::new("auth-server-url", &self.server_url, "Server URL")
                        .placeholder("https://chat.example.com")
                        .error(error.is_some() && !testing)
                        .helper(
                            error.clone().filter(|_| !testing).unwrap_or_else(|| {
                                "Enter the full URL including https://".to_owned()
                            }),
                        ),
                )
                .child(
                    TextField::new(
                        "auth-server-name",
                        &self.server_name,
                        "Server Name (Optional)",
                    )
                    .placeholder("My Semaphore Chat Server")
                    .helper("A friendly name to identify this server"),
                )
                .when(testing, |form| {
                    form.child(
                        div()
                            .id("auth-testing")
                            .test_support()
                            .role(Role::Status)
                            .flex()
                            .items_center()
                            .gap(spacing(1.))
                            .text_color(sem.role.text_secondary)
                            .child(
                                Spinner::new("auth-testing-spinner").size(crate::kit::IconSize::Lg),
                            )
                            .child(text(Variant::Body2, "Testing connection...")),
                    )
                })
                .child(
                    Button::new("auth-connect", "Connect")
                        .primary()
                        .full_width()
                        .disabled(!can_connect)
                        .on_click(move |_, _, cx| {
                            let url = url_state.read(cx).value().trim().to_owned();
                            let name = name_state.read(cx).value().trim().to_owned();
                            view.update(cx, |_, cx| {
                                cx.emit(AuthEvent::ConnectServer {
                                    url,
                                    name: (!name.is_empty()).then_some(name),
                                });
                            })
                            .ok();
                        }),
                ),
        )
    }

    fn render_sign_in(
        &self,
        server_url: String,
        server_name: String,
        browser: BrowserLogin,
        notice: Option<String>,
        password_reset: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sem = cx.sem().clone();
        let view = cx.entity().downgrade();
        let signing_in = matches!(self.session, SessionState::SigningIn);
        let failed = matches!(self.session, SessionState::SignInFailed { .. });
        let server_line = {
            let view = view.clone();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap_x(px(4.))
                .text_color(sem.role.text_secondary)
                .child(text(Variant::Body2, "Server:"))
                .child(
                    text(Variant::Body2, server_name)
                        .font_weight(FontWeight(700.))
                        .truncate(),
                )
                .child(text(Variant::Body2, "·"))
                .child(link(
                    "auth-change-server",
                    "Change server",
                    cx,
                    move |_, cx| {
                        view.update(cx, |_, cx| cx.emit(AuthEvent::ChangeServer))
                            .ok();
                    },
                ))
        };

        let (username_state, password_state) = (self.username.clone(), self.password.clone());
        let submit = {
            let view = view.clone();
            let server_url = server_url.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let username = username_state.read(cx).value().to_string();
                let password = password_state.read(cx).value().to_string();
                let server_url = server_url.clone();
                view.update(cx, |_, cx| {
                    cx.emit(AuthEvent::SignIn {
                        server_url,
                        username,
                        password,
                    });
                })
                .ok();
            }
        };
        let browser_available = browser != BrowserLogin::Unavailable;
        let login = Button::new("auth-login", "Sign in")
            .text()
            .full_width()
            .loading(signing_in)
            .on_click(submit);
        let login = if browser_available {
            login.soft()
        } else {
            login.primary()
        };
        let reset_view = view.clone();
        let register_view = view.clone();
        let can_register = self.requirements.can_register;

        card(
            sem.role.surface,
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .child(brand(&sem).mb(spacing(1.)))
                .child(title(&sem, "Sign in").mb(spacing(2.)))
                .when(failed, |form| {
                    form.child(div().w_full().mb(spacing(2.)).child(Alert::new(
                        "auth-alert-2",
                        Severity::Danger,
                        "Couldn't sign in. Check your username and password and try again.",
                    )))
                })
                .when_some(notice.filter(|_| !failed), |form, notice| {
                    form.child(div().w_full().mb(spacing(2.)).child(Alert::new(
                        "auth-alert-3",
                        Severity::Info,
                        notice,
                    )))
                })
                .child(div().mb(spacing(2.)).child(server_line))
                .when(browser_available, |form| {
                    let error = match browser {
                        BrowserLogin::Denied => {
                            Some((Severity::Info, "Sign-in was cancelled in the browser."))
                        }
                        BrowserLogin::TimedOut => Some((
                            Severity::Danger,
                            "The browser didn't finish signing in in time. Try again.",
                        )),
                        BrowserLogin::Failed => Some((
                            Severity::Danger,
                            "Couldn't sign in through the browser. Try again.",
                        )),
                        _ => None,
                    };
                    form.child(browser_panel(
                        browser,
                        error,
                        server_url.clone(),
                        view.clone(),
                        &sem,
                    ))
                    .child(or_divider(&sem))
                })
                .child(div().w_full().mb(spacing(2.)).child(
                    TextField::new("auth-username", &self.username, "Username").required(true),
                ))
                .child(div().w_full().mb(spacing(2.)).child(
                    TextField::new("auth-password", &self.password, "Password").required(true),
                ))
                .child(div().w_full().mb(spacing(2.)).child(login))
                .when(password_reset, |form| {
                    form.child(div().mb(spacing(1.)).child(link(
                        "auth-forgot",
                        "Forgot your password?",
                        cx,
                        move |_, cx| {
                            reset_view
                                .update(cx, |_, cx| cx.emit(AuthEvent::ForgotPassword))
                                .ok();
                        },
                    )))
                })
                .when(can_register, |form| {
                    form.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap_x(px(4.))
                            .text_color(sem.role.text_secondary)
                            .child(text(Variant::Body2, "Need an account?"))
                            .child(link("auth-register", "Register", cx, move |_, cx| {
                                register_view
                                    .update(cx, |_, cx| cx.emit(AuthEvent::Register))
                                    .ok();
                            })),
                    )
                })
                .when(!can_register, |form| {
                    form.child(
                        div()
                            .id("auth-register-closed")
                            .test_support()
                            .w_full()
                            .flex()
                            .justify_center()
                            .text_color(sem.role.text_secondary)
                            .child(text(
                                Variant::Body2,
                                "Registration is closed on this server.",
                            )),
                    )
                }),
        )
    }
}

/// What a server's registration mode allows, the shape `Core::register_requirements` answers.
fn requirements_of(mode: RegistrationMode) -> RegisterRequirements {
    RegisterRequirements {
        mode,
        can_register: mode != RegistrationMode::Closed,
        invite_required: mode == RegistrationMode::InviteOnly,
    }
}

/// The auth card: the one surface on the screen, in the design system's card radius, at the
/// single column's 400 px. The page's ground shows around it.
pub(super) fn card(surface: Hsla, child: impl IntoElement) -> Div {
    div()
        .w_full()
        .max_w(px(LAYOUT_DIALOG_SM))
        .p(spacing(4.))
        .rounded(px(RADIUS_CARD))
        .bg(surface)
        .shadow_lg()
        .child(child)
}

/// The app's wordmark above the screen's title: the brand the web's `SingleColumn` carries.
pub(super) fn brand(sem: &crate::theme::Sem) -> Div {
    text(Variant::H6, "Semaphore Chat")
        .font_weight(FontWeight(700.))
        .text_color(sem.role.accent)
}

/// A screen title under the brand, in the card's heading style.
pub(super) fn title(sem: &crate::theme::Sem, label: &'static str) -> Div {
    text(Variant::H5, label)
        .font_weight(FontWeight(600.))
        .text_color(sem.role.text)
}

/// A link that emits `event` from the view it's drawn in.
pub(super) fn event_link<V, E>(
    id: &'static str,
    label: &'static str,
    event: E,
    cx: &mut Context<V>,
) -> AnyElement
where
    V: EventEmitter<E> + 'static,
    E: Clone + 'static,
{
    let view = cx.weak_entity();
    link(id, label, cx, move |_, cx| {
        view.update(cx, |_, cx| cx.emit(event.clone())).ok();
    })
    .into_any_element()
}

/// The auth screens' page: the default background, the card centred, scrolling when it's taller.
pub(super) fn page(
    id: &'static str,
    sem: &crate::theme::Sem,
    body: impl IntoElement,
) -> Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .font_family(FONT_FAMILY)
        .text_color(sem.role.text)
        .bg(sem.role.ground)
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .p(spacing(2.))
        .child(
            // Centred when it fits; from the top, scrolling, when it doesn't.
            div()
                .w_full()
                .flex_grow(1.)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(body),
        )
}

fn or_divider(sem: &crate::theme::Sem) -> impl IntoElement + use<> {
    let line = || div().flex_1().h(px(1.)).bg(sem.role.hairline);
    div()
        .w_full()
        .my(spacing(2.))
        .flex()
        .items_center()
        .gap(spacing(1.25))
        .text_color(sem.role.text_secondary)
        .child(line())
        .child(text(Variant::Body2, "or use your password"))
        .child(line())
}

fn browser_panel(
    browser: BrowserLogin,
    error: Option<(Severity, &'static str)>,
    server_url: String,
    view: WeakEntity<AuthScreen>,
    sem: &crate::theme::Sem,
) -> AnyElement {
    if matches!(browser, BrowserLogin::Waiting | BrowserLogin::Finishing) {
        let signing_in = browser == BrowserLogin::Finishing;
        // `BrowserLoginPanel` is `role="status" aria-live="polite"`.
        return div()
            .id("auth-browser-status")
            .test_support()
            .role(Role::Status)
            .aria_label(if signing_in {
                "Signing you in\u{2026}"
            } else {
                "Waiting for your browser\u{2026}"
            })
            .aria_live(Live::Polite)
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(spacing(1.5))
            .py(spacing(1.))
            .child(Spinner::new("auth-browser-spinner").size(crate::kit::IconSize::Xl))
            .child(text(
                Variant::Subtitle1,
                if signing_in {
                    "Signing you in…"
                } else {
                    "Waiting for your browser…"
                },
            ))
            .when(!signing_in, |panel| {
                panel
                    .child(
                        text(
                            Variant::Body2,
                            "Finish signing in in the browser window that opened, then come back here.",
                        )
                        .text_color(sem.role.text_secondary)
                        .text_center(),
                    )
                    .child(Button::new("auth-browser-cancel", "Cancel").ghost().on_click(
                        move |_, _, cx| {
                            view.update(cx, |_, cx| cx.emit(AuthEvent::CancelBrowserSignIn))
                                .ok();
                        },
                    ))
            })
            .into_any_element();
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(spacing(1.))
        .children(error.map(|(severity, message)| Alert::new("auth-alert-4", severity, message)))
        .child(
            Button::new("auth-browser", "Sign in with browser")
                .primary()
                .size(ButtonSize::Lg)
                .full_width()
                .on_click(move |_, _, cx| {
                    let server_url = server_url.clone();
                    view.update(cx, |_, cx| {
                        cx.emit(AuthEvent::BrowserSignIn { server_url })
                    })
                    .ok();
                }),
        )
        .child(
            text(
                Variant::Body2,
                "Opens your browser, so you can use its password manager or the session you already have.",
            )
            .text_color(sem.role.text_secondary)
            .text_center(),
        )
        .into_any_element()
}

impl Render for AuthScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The wizard's `autoFocus`; on the login screen the root, so Tab works from the start.
        if !self.took_focus {
            self.took_focus = true;
            match self.step {
                AuthStep::ServerUrl { .. } => {
                    self.server_url
                        .update(cx, |state, cx| state.focus(window, cx));
                }
                AuthStep::SignIn { .. } => window.focus(&self.focus, cx),
            }
        }
        let sem = cx.sem().clone();
        let setup_url = self.setup_url.clone();
        let body = match (setup_url, self.step.clone()) {
            // No accounts exist yet: the browser sets this server up, then sign-in works.
            (Some(url), _) => self.render_setup_notice(&url, cx).into_any_element(),
            (None, AuthStep::ServerUrl { testing, error }) => self
                .render_server_url(testing, error, cx)
                .into_any_element(),
            (
                None,
                AuthStep::SignIn {
                    server_url,
                    server_name,
                    browser,
                    notice,
                    password_reset,
                },
            ) => self
                .render_sign_in(server_url, server_name, browser, notice, password_reset, cx)
                .into_any_element(),
        };
        div()
            .id("auth-screen")
            .track_focus(&self.focus)
            .size_full()
            .font_family(FONT_FAMILY)
            .text_color(sem.role.text)
            .bg(sem.role.ground)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(spacing(2.))
            .child(body)
    }
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    use crate::stories::Story;
    use semaphore_core::model::ErrorView;

    fn sign_in(browser: BrowserLogin, notice: Option<&str>) -> AuthStep {
        AuthStep::SignIn {
            server_url: "https://chat.example.com".into(),
            server_name: "Ladle".into(),
            browser,
            notice: notice.map(str::to_owned),
            password_reset: true,
        }
    }

    fn screen(step: AuthStep, session: SessionState, window: &mut Window, cx: &mut App) -> AnyView {
        cx.new(|cx| {
            let mut screen = AuthScreen::new(step, window, cx);
            screen.session = session;
            screen
        })
        .into()
    }

    /// A server with no users yet: the browser sets it up.
    fn setup_screen(step: AuthStep, url: &str, window: &mut Window, cx: &mut App) -> AnyView {
        let url = url.to_owned();
        cx.new(|cx| {
            let mut screen = AuthScreen::new(step, window, cx);
            screen.set_setup_needed(Some(url), cx);
            screen
        })
        .into()
    }

    vec![
        Story::new("auth-server-url", |_, window, cx| {
            screen(
                AuthStep::ServerUrl {
                    testing: false,
                    error: None,
                },
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-server-url-light", |_, window, cx| {
            crate::stories::light_theme(cx);
            screen(
                AuthStep::ServerUrl {
                    testing: false,
                    error: None,
                },
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-server-testing", |_, window, cx| {
            screen(
                AuthStep::ServerUrl {
                    testing: true,
                    error: None,
                },
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-server-error", |_, window, cx| {
            screen(
                AuthStep::ServerUrl {
                    testing: false,
                    error: Some(
                        "Could not connect to server. Please check the URL and try again.".into(),
                    ),
                },
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-sign-in", |_, window, cx| {
            screen(
                sign_in(BrowserLogin::Idle, None),
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-sign-in-light", |_, window, cx| {
            crate::stories::light_theme(cx);
            screen(
                sign_in(BrowserLogin::Idle, None),
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-sign-in-password-only", |_, window, cx| {
            screen(
                sign_in(BrowserLogin::Unavailable, None),
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-signing-in", |_, window, cx| {
            screen(
                sign_in(BrowserLogin::Idle, None),
                SessionState::SigningIn,
                window,
                cx,
            )
        }),
        Story::new("auth-sign-in-failed", |_, window, cx| {
            screen(
                sign_in(BrowserLogin::Idle, None),
                SessionState::SignInFailed {
                    error: ErrorView {
                        code: "UNAUTHORIZED".into(),
                        message: "Bad credentials".into(),
                        retryable: false,
                        retry_after_ms: None,
                    },
                },
                window,
                cx,
            )
        }),
        Story::new("auth-signed-out-notice", |_, window, cx| {
            screen(
                sign_in(
                    BrowserLogin::Unavailable,
                    Some("Your password was changed. Please sign in again."),
                ),
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-browser-waiting", |_, window, cx| {
            screen(
                sign_in(BrowserLogin::Waiting, None),
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-browser-failed", |_, window, cx| {
            screen(
                sign_in(
                    BrowserLogin::from_view(
                        &semaphore_core::model::BrowserSignInView::Failed {
                            reason: semaphore_core::model::BrowserSignInFailure::ListenFailed {
                                message: "address in use".into(),
                            },
                        },
                        true,
                    ),
                    None,
                ),
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
        Story::new("auth-registration-closed", |_, window, cx| {
            cx.new(|cx| {
                let mut screen = AuthScreen::new(sign_in(BrowserLogin::Idle, None), window, cx);
                screen.set_registration(RegistrationMode::Closed, cx);
                screen
            })
            .into()
        }),
        Story::new("auth-signin-registration-closed", |_, window, cx| {
            cx.new(|cx| {
                let mut screen = AuthScreen::new(sign_in(BrowserLogin::Idle, None), window, cx);
                screen.set_register_requirements(
                    RegisterRequirements {
                        mode: RegistrationMode::Closed,
                        can_register: false,
                        invite_required: false,
                    },
                    cx,
                );
                screen
            })
            .into()
        }),
        Story::new("auth-connect-needs-setup", |_, window, cx| {
            setup_screen(
                AuthStep::ServerUrl {
                    testing: false,
                    error: None,
                },
                "https://chat.example.com",
                window,
                cx,
            )
        }),
        // The sign-in screen of a server that answered a probe with "no users yet".
        Story::new("auth-connect-needs-setup-phone", |_, window, cx| {
            setup_screen(
                sign_in(BrowserLogin::Idle, None),
                "https://chat.example.com",
                window,
                cx,
            )
        }),
        Story::new("auth-browser-timed-out", |_, window, cx| {
            screen(
                sign_in(BrowserLogin::TimedOut, None),
                SessionState::SignedOut,
                window,
                cx,
            )
        }),
    ]
    .into_iter()
    .chain(register::stories())
    .chain(forgot::stories())
    .chain(reset::stories())
    .chain(invite::stories())
    .collect()
}

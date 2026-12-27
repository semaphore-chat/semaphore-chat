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
mod restore;
#[cfg(test)]
mod tests;

pub use forgot::{
    ForgotEvent, ForgotPasswordScreen, Origin, PastedReset, reset_from_input, server_host,
    wrong_server_message,
};
pub use invite::{InviteEvent, InviteJoinState, InviteScreen, InviteServer};
pub use register::{
    PASSWORD_MAX, PASSWORD_MIN, RegisterEvent, RegisterField, RegisterScreen, USERNAME_MAX,
    USERNAME_MIN, validate_register,
};
pub use reset::{
    DONE as RESET_DONE, MISMATCH as RESET_MISMATCH, ResetErrors, ResetEvent, ResetPasswordScreen,
    TOO_LONG as RESET_TOO_LONG, TOO_SHORT as RESET_TOO_SHORT, can_submit as can_submit_reset,
    target_line as reset_target_line, validate_reset,
};
pub use restore::{restore_hint, restore_server_too_old, restore_unreachable};

use crate::kit::{
    Alert, Button, ButtonSize, LiveElement, SelectField, Severity, Spinner, TextField, Variant,
    link, select_state, spacing, submit_on_enter, text, text_state,
};
use crate::theme::{FONT_FAMILY, SemTheme};
use gpui_kit::accesskit::Live;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::SelectState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::auth_forms::sign_in_failure_text;
use semaphore_core::compat::{SERVER_TOO_OLD_TITLE, server_too_old_text};
use semaphore_core::links::{
    ServerInput, ServerScheme, canonical_server_url, server_input_from_saved, split_server_input,
};
use semaphore_core::model::{
    BrowserSignInFailure, BrowserSignInView, ProbeOutcome, RegisterRequirements, RegistrationMode,
    SessionState,
};
use semaphore_core::wording::{
    self, BROWSER_SIGN_IN_HINT, NO_WAY_TO_SIGN_IN, browser_sign_in_label,
};
use semaphore_design::lounge::{LAYOUT_DIALOG_SM, RADIUS_CARD};

/// The scheme dropdown's choices, in the order drawn.
const SCHEME_LABELS: [&str; 2] = ["https://", "http://"];
/// On the sign-in screen when this computer's password store failed: the session can't be kept.
pub const NO_PASSWORD_STORE: &str = "Semaphore Chat can't use this computer's password store, so you'll need to sign in each time you start the app.";
/// Under the host field while `http://` is chosen: the connection is readable on the network.
pub const INSECURE_NOTICE: &str =
    "Not encrypted — messages and passwords can be read on the network.";
/// A server with no users yet: the connect step and the Change server dialog say this.
pub const SETUP_NEEDED_NOTICE: &str =
    "This server isn't set up yet. Set it up in a browser first, then sign in here.";
/// The longest server name the field takes, in characters, as the admin's instance name.
pub const SERVER_NAME_MAX: usize = 100;

/// A server name as typed: trimmed and cut at [`SERVER_NAME_MAX`] characters; empty is no name.
pub fn clean_server_name(typed: &str) -> Option<String> {
    let name: String = typed.trim().chars().take(SERVER_NAME_MAX).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

/// What a connect step or the Change server dialog says when testing an address ended some other
/// way than a Semaphore server answering: the same words as Android's connect screen. `None` for
/// a server that answered (a server still to be set up is [`SETUP_NEEDED_NOTICE`]'s).
pub fn probe_problem_text(outcome: &ProbeOutcome) -> Option<String> {
    Some(match outcome {
        ProbeOutcome::Ok { .. } => return None,
        ProbeOutcome::Unreachable { .. } => {
            "Can't reach that server. Check the address and your connection, then try again.".into()
        }
        ProbeOutcome::TlsRefused { .. } => {
            format!("{}. {}", wording::TLS_TITLE, wording::tls_body("computer"))
        }
        ProbeOutcome::TooOld { url, name } => format!(
            "{SERVER_TOO_OLD_TITLE}. {}",
            server_too_old_text(url, name.as_deref())
        ),
        ProbeOutcome::NotSemaphore => format!(
            "{}. {}",
            wording::NOT_SEMAPHORE_TITLE,
            wording::NOT_SEMAPHORE_BODY
        ),
        // With nothing of the server's to add, the line says it all.
        ProbeOutcome::Failed { error } if error.message.trim().is_empty() => error.line().into(),
        ProbeOutcome::Failed { error } => {
            format!("The server answered with an error: {}", error.message)
        }
    })
}

fn scheme_index(scheme: ServerScheme) -> usize {
    match scheme {
        ServerScheme::Https => 0,
        ServerScheme::Http => 1,
    }
}

#[derive(Clone, PartialEq, Eq)]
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
        /// The number this attempt started under ([`AuthScreen::clear_busy`]).
        number: u64,
    },
    BrowserSignIn {
        server_url: String,
    },
    CancelBrowserSignIn,
    ChangeServer,
    /// "Cancel" on the connect step opened from a sign-in screen: back to the server in use,
    /// which was never changed.
    CancelChangeServer,
    ForgotPassword,
    Register,
}

/// Written by hand so a log of an event never holds the password.
impl std::fmt::Debug for AuthEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OpenInBrowser { url } => {
                f.debug_struct("OpenInBrowser").field("url", url).finish()
            }
            Self::ConnectServer { url, name } => f
                .debug_struct("ConnectServer")
                .field("url", url)
                .field("name", name)
                .finish(),
            Self::SignIn {
                server_url,
                username,
                number,
                ..
            } => f
                .debug_struct("SignIn")
                .field("server_url", server_url)
                .field("username", username)
                .field("number", number)
                .finish_non_exhaustive(),
            Self::BrowserSignIn { server_url } => f
                .debug_struct("BrowserSignIn")
                .field("server_url", server_url)
                .finish(),
            Self::CancelBrowserSignIn => f.write_str("CancelBrowserSignIn"),
            Self::ChangeServer => f.write_str("ChangeServer"),
            Self::CancelChangeServer => f.write_str("CancelChangeServer"),
            Self::ForgotPassword => f.write_str("ForgotPassword"),
            Self::Register => f.write_str("Register"),
        }
    }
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

/// How the server lets people sign in, beyond `BrowserLogin` (`ServerInfo::password_sign_in`
/// and `provider`). The default is a server with passwords and no provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInOptions {
    pub password: bool,
    /// The provider button's words (`ProviderInfo::button_text`).
    pub provider_button: Option<String>,
}

impl Default for SignInOptions {
    fn default() -> Self {
        Self {
            password: true,
            provider_button: None,
        }
    }
}

pub struct AuthScreen {
    step: AuthStep,
    options: SignInOptions,
    session: SessionState,
    requirements: RegisterRequirements,
    /// `ServerInfo::needs_setup`'s web address: this server has no users yet.
    setup_url: Option<String>,
    server_scheme: Entity<SelectState<Vec<SharedString>>>,
    server_url: Entity<InputState>,
    server_name: Entity<InputState>,
    /// The connect step shows "Cancel": there is a server to go back to.
    server_cancel: bool,
    /// The server line's link removes this server instead of changing to another.
    removes_server: bool,
    /// What the connect step says above its fields, for an add that came from a link.
    server_notice: Option<String>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    /// What the host field says is wrong, shown after a blur or Connect.
    url_error: Option<String>,
    /// A sign-in is on its way: Enter and the button send nothing more until the app calls
    /// [`AuthScreen::clear_busy`] for its number or [`AuthScreen::stop_waiting`].
    busy: bool,
    /// Numbers each submitted sign-in, so an older one ending leaves a newer one waiting.
    sign_in: u64,
    /// The system's password store failed, so this session won't be there at the next start.
    password_store_unavailable: bool,
    /// Under the username or password, until the next keystroke in that field.
    username_error: Option<&'static str>,
    password_error: Option<&'static str>,
    _subscriptions: Vec<Subscription>,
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
        let server_url = text_state(window, cx, false);
        let server_scheme = select_state(
            SCHEME_LABELS
                .iter()
                .map(|label| SharedString::from(*label))
                .collect(),
            Some(0),
            window,
            cx,
        );
        let server_name = text_state(window, cx, false);
        let username = text_state(window, cx, false);
        let password = text_state(window, cx, true);
        let mut _subscriptions = vec![
            cx.subscribe_in(&server_url, window, Self::on_server_url_event),
            cx.observe(&server_scheme, |_, _, cx| cx.notify()),
            cx.subscribe(&username, |screen, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && screen.username_error.take().is_some() {
                    cx.notify();
                }
            }),
            cx.subscribe(&password, |screen, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && screen.password_error.take().is_some() {
                    cx.notify();
                }
            }),
        ];
        _subscriptions.extend(submit_on_enter(
            &[username.clone(), password.clone()],
            window,
            cx,
            Self::submit_sign_in,
        ));
        _subscriptions.extend(submit_on_enter(
            &[server_url.clone(), server_name.clone()],
            window,
            cx,
            |screen, _, cx| screen.submit_server(cx),
        ));
        Self {
            step,
            options: SignInOptions::default(),
            session: SessionState::SignedOut,
            requirements: requirements_of(RegistrationMode::default()),
            setup_url: None,
            server_scheme,
            server_url,
            server_name,
            server_cancel: false,
            removes_server: false,
            server_notice: None,
            username,
            password,
            url_error: None,
            busy: false,
            sign_in: 0,
            password_store_unavailable: false,
            username_error: None,
            password_error: None,
            _subscriptions,
            focus: cx.focus_handle(),
            took_focus: false,
        }
    }

    /// The scheme in the dropdown.
    fn selected_scheme(&self, cx: &App) -> ServerScheme {
        match self
            .server_scheme
            .read(cx)
            .selected_value()
            .map(|label| label.as_ref())
        {
            Some("http://") => ServerScheme::Http,
            _ => ServerScheme::Https,
        }
    }

    fn select_scheme(&mut self, scheme: ServerScheme, window: &mut Window, cx: &mut Context<Self>) {
        let index = scheme_index(scheme);
        self.server_scheme.update(cx, |state, cx| {
            state.set_selected_index(Some(IndexPath::default().row(index)), window, cx)
        });
    }

    /// A paste or a typed `http://`/`https://` moves the scheme into the dropdown and leaves the
    /// field with the host. A blur says what is wrong with the address; Connect does too.
    fn on_server_url_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.url_error = None;
                let text = self.server_url.read(cx).value().to_string();
                let selected = self.selected_scheme(cx);
                let input = split_server_input(&text, selected);
                if input.host != text {
                    self.server_url
                        .update(cx, |field, cx| field.set_value(input.host, window, cx));
                }
                if input.scheme != selected {
                    self.select_scheme(input.scheme, window, cx);
                }
                cx.notify();
            }
            InputEvent::Blur => self.check_server_url(cx),
            _ => {}
        }
    }

    fn check_server_url(&mut self, cx: &mut Context<Self>) {
        let input = ServerInput {
            scheme: self.selected_scheme(cx),
            host: self.server_url.read(cx).value().to_string(),
        };
        self.url_error = canonical_server_url(&input)
            .err()
            .map(|error| error.to_string());
        cx.notify();
    }

    /// Connect: only a canonical address goes to the owner; anything else stays here as the
    /// field's error.
    fn submit_server(&mut self, cx: &mut Context<Self>) {
        if matches!(self.step, AuthStep::ServerUrl { testing: true, .. }) {
            return;
        }
        let input = ServerInput {
            scheme: self.selected_scheme(cx),
            host: self.server_url.read(cx).value().to_string(),
        };
        match canonical_server_url(&input) {
            Ok(url) => {
                self.url_error = None;
                let name = clean_server_name(&self.server_name.read(cx).value());
                cx.emit(AuthEvent::ConnectServer { url, name });
            }
            Err(error) => {
                self.url_error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    /// Sign in, for the button and Enter. Returns while a sign-in is on its way. An empty
    /// username or password is named on its field, which takes focus, and nothing is sent.
    pub(crate) fn submit_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.options.password {
            return;
        }
        let AuthStep::SignIn { server_url, .. } = &self.step else {
            return;
        };
        let server_url = server_url.clone();
        let username = self.username.read(cx).value().to_string();
        let password = self.password.read(cx).value().to_string();
        self.username_error = username.trim().is_empty().then_some("Enter your username.");
        self.password_error = password.is_empty().then_some("Enter your password.");
        if self.username_error.is_some() || self.password_error.is_some() {
            let first = if self.username_error.is_some() {
                &self.username
            } else {
                &self.password
            };
            first.update(cx, |field, cx| field.focus(window, cx));
            cx.notify();
            return;
        }
        self.sign_in += 1;
        let number = self.sign_in;
        self.busy = true;
        cx.notify();
        cx.emit(AuthEvent::SignIn {
            server_url,
            username,
            password,
            number,
        });
    }

    /// A sign-in ended, however it ended: the button and Enter send again. The app calls this
    /// when `Core::sign_in` returns, since a second identical failure leaves the session as it
    /// was and so never tells this screen. An end for an older number leaves a newer spinner.
    pub fn clear_busy(&mut self, number: u64, cx: &mut Context<Self>) {
        if self.busy && number == self.sign_in {
            self.busy = false;
            cx.notify();
        }
    }

    /// Stops waiting for a sign-in (the screen is leaving): clears the spinner and makes every
    /// running attempt's end stale.
    pub fn stop_waiting(&mut self, cx: &mut Context<Self>) {
        self.sign_in += 1;
        if self.busy {
            self.busy = false;
            cx.notify();
        }
    }

    /// Whether a sign-in is on its way (the button spins, Enter sends nothing).
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Whether to say that the password store doesn't work (`Core::session_storage`).
    pub fn set_password_store_unavailable(&mut self, unavailable: bool, cx: &mut Context<Self>) {
        if self.password_store_unavailable != unavailable {
            self.password_store_unavailable = unavailable;
            cx.notify();
        }
    }

    /// Whether the connect step offers "Cancel" (`auth-server-cancel`): true when it was opened
    /// from a server's sign-in screen, which Cancel returns to.
    pub fn set_server_cancel(&mut self, offered: bool, cx: &mut Context<Self>) {
        if self.server_cancel != offered {
            self.server_cancel = offered;
            cx.notify();
        }
    }

    /// The step on screen.
    pub fn set_removes_server(&mut self, removes: bool, cx: &mut Context<Self>) {
        if self.removes_server != removes {
            self.removes_server = removes;
            cx.notify();
        }
    }

    pub fn set_server_notice(&mut self, notice: Option<String>, cx: &mut Context<Self>) {
        self.server_notice = notice;
        cx.notify();
    }

    pub fn step(&self) -> &AuthStep {
        &self.step
    }

    pub fn set_step(&mut self, step: AuthStep, cx: &mut Context<Self>) {
        self.step = step;
        cx.notify();
    }

    /// Fills in the server address for an app that remembers or was told one: the dropdown takes
    /// the saved scheme and the field its host[:port].
    pub fn set_server_url(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = server_input_from_saved(url);
        self.server_url
            .update(cx, |field, cx| field.set_value(input.host, window, cx));
        self.select_scheme(input.scheme, window, cx);
        self.url_error = None;
        cx.notify();
    }

    /// Fills in the connect step's name, for an address brought over with one.
    pub fn set_server_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = name.to_owned();
        self.server_name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        cx.notify();
    }

    /// What the connect step's address and name fields hold.
    pub fn server_fields(&self, cx: &App) -> (String, String) {
        let value = |field: &Entity<InputState>| field.read(cx).value().to_string();
        (value(&self.server_url), value(&self.server_name))
    }

    /// Empties the connect step's name: it was typed for another server.
    pub fn clear_server_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.server_name
            .update(cx, |field, cx| field.set_value("", window, cx));
    }

    pub fn set_session(&mut self, session: SessionState, cx: &mut Context<Self>) {
        self.session = session;
        cx.notify();
    }

    /// `Core::server_info`'s ways in: with passwords off the fields, "Forgot your password?"
    /// and registering are gone; a provider names the browser button.
    pub fn set_sign_in_options(&mut self, options: SignInOptions, cx: &mut Context<Self>) {
        if self.options != options {
            self.options = options;
            cx.notify();
        }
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
                    div()
                        .w_full()
                        .mb(spacing(2.))
                        .flex()
                        .justify_center()
                        .child(
                            text(Variant::Body2, web_url.to_owned())
                                .text_color(sem.role.text_secondary)
                                .min_w_0()
                                .truncate(),
                        ),
                )
                .child(div().w_full().mb(spacing(2.)).child(Alert::new(
                    "auth-alert-1",
                    Severity::Info,
                    SETUP_NEEDED_NOTICE,
                )))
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
                    link(
                        "auth-setup-change-server",
                        "Change server",
                        cx,
                        move |_, cx| {
                            view.update(cx, |screen, cx| {
                                // The notice belongs to the server we're leaving.
                                screen.setup_url = None;
                                cx.emit(AuthEvent::ChangeServer);
                                cx.notify();
                            })
                            .ok();
                        },
                    )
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
        let can_connect = !testing;
        let scheme = self.selected_scheme(cx);
        let shown_error = self
            .url_error
            .clone()
            .or_else(|| error.clone().filter(|_| !testing));
        let helper = shown_error
            .clone()
            .or_else(|| (scheme == ServerScheme::Http).then(|| INSECURE_NOTICE.to_owned()));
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
                .children(self.server_notice.clone().map(|notice| {
                    crate::kit::Alert::new("auth-server-notice", crate::kit::Severity::Info, notice)
                }))
                .child(
                    // One label over the scheme and the host; the notice or error spans both.
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(spacing(0.5))
                        .child(crate::kit::field_label_row(
                            "Server address".into(),
                            false,
                            &sem.roles,
                        ))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_start()
                                .gap(spacing(1.))
                                .child(
                                    div().w(relative(0.32)).flex_none().child(
                                        SelectField::new(
                                            "auth-server-scheme",
                                            &self.server_scheme,
                                            "Protocol",
                                        )
                                        .label_hidden()
                                        .disabled(testing),
                                    ),
                                )
                                .child(
                                    div().flex_1().min_w_0().child(
                                        TextField::new(
                                            "auth-server-url",
                                            &self.server_url,
                                            "Server address",
                                        )
                                        .label_hidden()
                                        .placeholder("chat.example.com")
                                        .error(shown_error.is_some())
                                        .disabled(testing),
                                    ),
                                ),
                        )
                        .children(crate::kit::field_message(
                            "auth-server-url-message".into(),
                            helper.map(SharedString::from),
                            shown_error.is_some(),
                            &sem.roles,
                        )),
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
                            view.update(cx, |screen, cx| screen.submit_server(cx)).ok();
                        }),
                )
                .when(self.server_cancel, |form| {
                    let view = cx.entity().downgrade();
                    form.child(
                        Button::new("auth-server-cancel", "Cancel")
                            .ghost()
                            .full_width()
                            .on_click(move |_, _, cx| {
                                view.update(cx, |_, cx| cx.emit(AuthEvent::CancelChangeServer))
                                    .ok();
                            }),
                    )
                }),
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
        // By the error's code alone: the server's own words are never shown here.
        let failure = match &self.session {
            SessionState::SignInFailed { error } => Some(sign_in_failure_text(error)),
            _ => None,
        };
        let failed = failure.is_some();
        let store_unavailable = self.password_store_unavailable;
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
                    restore::change_server_label(self.removes_server),
                    cx,
                    move |_, cx| {
                        view.update(cx, |_, cx| cx.emit(AuthEvent::ChangeServer))
                            .ok();
                    },
                ))
        };

        let submit = {
            let view = view.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                view.update(cx, |screen, cx| screen.submit_sign_in(window, cx))
                    .ok();
            }
        };
        let browser_available = browser != BrowserLogin::Unavailable;
        let login = Button::new("auth-login", "Sign in")
            .text()
            .full_width()
            .loading(signing_in || self.busy)
            .on_click(submit);
        let login = if browser_available {
            login.soft()
        } else {
            login.primary()
        };
        let passwords = self.options.password;
        let browser_label = browser_sign_in_label(self.options.provider_button.as_deref());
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
                .when_some(failure, |form, failure| {
                    form.child(div().w_full().mb(spacing(2.)).child(Alert::new(
                        "auth-alert-2",
                        Severity::Danger,
                        failure,
                    )))
                })
                .when_some(notice.filter(|_| !failed), |form, notice| {
                    form.child(div().w_full().mb(spacing(2.)).child(Alert::new(
                        "auth-alert-3",
                        Severity::Info,
                        notice,
                    )))
                })
                .when(store_unavailable, |form| {
                    form.child(div().w_full().mb(spacing(2.)).child(Alert::new(
                        "auth-alert-store",
                        Severity::Warning,
                        NO_PASSWORD_STORE,
                    )))
                })
                .child(div().mb(spacing(2.)).child(server_line))
                .when(browser_available, |form| {
                    let error = match browser {
                        BrowserLogin::Denied => {
                            Some((Severity::Info, "Sign-in was canceled in the browser."))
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
                        browser_label,
                        error,
                        server_url.clone(),
                        view.clone(),
                        &sem,
                    ))
                    .when(passwords, |form| form.child(or_divider(&sem)))
                })
                .when(!passwords && !browser_available, |form| {
                    form.child(div().w_full().child(Alert::new(
                        "auth-no-way",
                        Severity::Warning,
                        NO_WAY_TO_SIGN_IN,
                    )))
                })
                .when(passwords, |form| {
                    form.child(
                        div().w_full().mb(spacing(2.)).child(
                            TextField::new("auth-username", &self.username, "Username")
                                .required(true)
                                .error(self.username_error.is_some())
                                .when_some(self.username_error, |field, message| {
                                    field.helper(message)
                                }),
                        ),
                    )
                    .child(
                        div().w_full().mb(spacing(2.)).child(
                            TextField::new("auth-password", &self.password, "Password")
                                .required(true)
                                .error(self.password_error.is_some())
                                .when_some(self.password_error, |field, message| {
                                    field.helper(message)
                                }),
                        ),
                    )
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
                    })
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
    label: String,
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
            Button::new("auth-browser", label)
                .primary()
                .size(ButtonSize::Lg)
                .full_width()
                .on_click(move |_, _, cx| {
                    let server_url = server_url.clone();
                    view.update(cx, |_, cx| cx.emit(AuthEvent::BrowserSignIn { server_url }))
                        .ok();
                }),
        )
        .child(
            text(Variant::Body2, BROWSER_SIGN_IN_HINT)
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
    use semaphore_core::auth_forms::sign_out_notice;
    use semaphore_core::model::{ErrorView, SignOutReason};

    fn sign_in(browser: BrowserLogin, notice: Option<&str>) -> AuthStep {
        AuthStep::SignIn {
            server_url: "https://chat.example.com".into(),
            server_name: "Ladle".into(),
            browser,
            notice: notice.map(str::to_owned),
            password_reset: true,
        }
    }

    fn with_provider(
        password: bool,
        button: &str,
        browser: BrowserLogin,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        let options = SignInOptions {
            password,
            provider_button: Some(button.to_owned()),
        };
        cx.new(|cx| {
            let mut screen = AuthScreen::new(sign_in(browser, None), window, cx);
            screen.options = options;
            screen
        })
        .into()
    }

    fn screen(step: AuthStep, session: SessionState, window: &mut Window, cx: &mut App) -> AnyView {
        cx.new(|cx| {
            let mut screen = AuthScreen::new(step, window, cx);
            screen.session = session;
            screen
        })
        .into()
    }

    /// The sign-in screen after a failure the server (or the network) answered with `code`: the
    /// message is one the screen must never show.
    fn failed_screen(code: &str, window: &mut Window, cx: &mut App) -> AnyView {
        screen(
            sign_in(BrowserLogin::Idle, None),
            SessionState::SignInFailed {
                error: ErrorView {
                    code: code.into(),
                    message: "Unauthorized".into(),
                    retryable: false,
                    retry_after_ms: None,
                },
            },
            window,
            cx,
        )
    }

    /// The sign-in screen after a session ended for `reason`, with core's words for it.
    fn ended_screen(reason: SignOutReason, window: &mut Window, cx: &mut App) -> AnyView {
        screen(
            sign_in(BrowserLogin::Idle, sign_out_notice(reason)),
            SessionState::SignedOut,
            window,
            cx,
        )
    }

    /// The connect screen as a saved server fills it: the dropdown takes the saved scheme.
    fn screen_at(
        step: AuthStep,
        session: SessionState,
        url: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        let url = url.to_owned();
        cx.new(|cx| {
            let mut screen = AuthScreen::new(step, window, cx);
            screen.session = session;
            screen.set_server_url(&url, window, cx);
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

    fn add_server_screen(
        notice: Option<&str>,
        url: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        let (notice, url) = (notice.map(str::to_owned), url.to_owned());
        cx.new(|cx| {
            let step = AuthStep::ServerUrl {
                testing: false,
                error: None,
            };
            let mut screen = AuthScreen::new(step, window, cx);
            screen.set_server_cancel(true, cx);
            screen.set_server_notice(notice, cx);
            screen.set_server_url(&url, window, cx);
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
        Story::new("auth-server-url-http", |_, window, cx| {
            screen_at(
                AuthStep::ServerUrl {
                    testing: false,
                    error: None,
                },
                SessionState::SignedOut,
                "http://127.0.0.1:3000",
                window,
                cx,
            )
        }),
        // Opened from a server's sign-in screen: the address is filled in, and Cancel goes back.
        Story::new("auth-server-url-cancel", |_, window, cx| {
            cx.new(|cx| {
                let mut screen = AuthScreen::new(
                    AuthStep::ServerUrl {
                        testing: false,
                        error: None,
                    },
                    window,
                    cx,
                );
                screen.set_server_url("https://chat.example.com", window, cx);
                screen.set_server_cancel(true, cx);
                screen
            })
            .into()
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
        // A server too old for this app, its name the longest part.
        Story::new("auth-server-too-old", |_, window, cx| {
            screen_at(
                AuthStep::ServerUrl {
                    testing: false,
                    error: probe_problem_text(&semaphore_core::model::ProbeOutcome::TooOld {
                        url: "https://chat.example.com".into(),
                        name: Some("The weekend crew's rather long server name".into()),
                    }),
                },
                SessionState::SignedOut,
                "https://chat.example.com",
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
        // A server with its own provider. A server older than the feature draws as
        // `auth-sign-in`.
        Story::new("auth-sign-in-provider", |_, window, cx| {
            with_provider(true, "Sign in with Acme", BrowserLogin::Idle, window, cx)
        }),
        Story::new("auth-sign-in-provider-light", |_, window, cx| {
            crate::stories::light_theme(cx);
            with_provider(true, "Sign in with Acme", BrowserLogin::Idle, window, cx)
        }),
        Story::new("auth-sign-in-provider-only", |_, window, cx| {
            with_provider(false, "Sign in with Acme", BrowserLogin::Idle, window, cx)
        }),
        Story::new("auth-sign-in-provider-long-label", |_, window, cx| {
            with_provider(
                false,
                "Sign in with the Northwind Makers Guild single sign-on service",
                BrowserLogin::Idle,
                window,
                cx,
            )
        }),
        Story::new("auth-sign-in-provider-failed", |_, window, cx| {
            with_provider(false, "Sign in with Acme", BrowserLogin::Failed, window, cx)
        }),
        Story::new("auth-sign-in-password-off-refused", |_, window, cx| {
            let view = with_provider(false, "Sign in with Acme", BrowserLogin::Idle, window, cx);
            let screen = view.clone().downcast::<AuthScreen>().expect("the screen");
            screen.update(cx, |screen, cx| {
                screen.set_session(
                    SessionState::SignInFailed {
                        error: ErrorView {
                            code: "PASSWORD_SIGN_IN_OFF".into(),
                            message: String::new(),
                            retryable: false,
                            retry_after_ms: None,
                        },
                    },
                    cx,
                )
            });
            view
        }),
        Story::new("auth-sign-in-no-way", |_, window, cx| {
            with_provider(
                false,
                "Sign in with Acme",
                BrowserLogin::Unavailable,
                window,
                cx,
            )
        }),
        Story::new("auth-sign-in-empty-fields", |_, window, cx| {
            cx.new(|cx| {
                let mut screen = AuthScreen::new(sign_in(BrowserLogin::Idle, None), window, cx);
                screen.username_error = Some("Enter your username.");
                screen.password_error = Some("Enter your password.");
                screen
            })
            .into()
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
        Story::new("auth-sign-in-wrong-password", |_, window, cx| {
            failed_screen("UNAUTHENTICATED", window, cx)
        }),
        Story::new("auth-sign-in-rate-limited", |_, window, cx| {
            failed_screen("RATE_LIMITED", window, cx)
        }),
        Story::new("auth-sign-in-unreachable", |_, window, cx| {
            failed_screen("CLIENT_UNREACHABLE", window, cx)
        }),
        Story::new("auth-signed-out-banned", |_, window, cx| {
            ended_screen(SignOutReason::Banned, window, cx)
        }),
        Story::new("auth-signed-out-password-changed", |_, window, cx| {
            ended_screen(SignOutReason::PasswordChanged, window, cx)
        }),
        Story::new("auth-signed-out-elsewhere", |_, window, cx| {
            ended_screen(SignOutReason::SignedOutElsewhere, window, cx)
        }),
        Story::new("auth-sign-in-no-password-store", |_, window, cx| {
            cx.new(|cx| {
                let mut screen = AuthScreen::new(sign_in(BrowserLogin::Idle, None), window, cx);
                screen.set_password_store_unavailable(true, cx);
                screen
            })
            .into()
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
        // "Add a server" over the running app, and the same for a typed invite link.
        Story::new("auth-add-server", |_, window, cx| {
            add_server_screen(None, "", window, cx)
        }),
        Story::new("auth-add-server-invite", |_, window, cx| {
            add_server_screen(
                Some("Add moss.social to use this invite"),
                "https://moss.social",
                window,
                cx,
            )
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
    .chain(restore::stories())
    .collect()
}

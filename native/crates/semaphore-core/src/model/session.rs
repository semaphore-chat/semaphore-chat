//! Signing in and out, and what a server says before anyone has.

use super::{ErrorView, RegistrationMode, UserView};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SessionState {
    #[default]
    SignedOut,
    SigningIn,
    SignedIn {
        me: UserView,
    },
    SignInFailed {
        error: ErrorView,
    },
}

/// Why the last session ended, for the sign-in screen to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignOutReason {
    /// The user signed out.
    SignedOut,
    /// The server refused the session and said nothing more: it expired, or the reason is one
    /// this client doesn't know.
    Expired,
    /// The password was changed, so the server ended the session.
    PasswordChanged,
    /// The account was banned.
    Banned,
    /// The account was deleted.
    Deleted,
    /// This device's session was signed out from another device, or revoked.
    SignedOutElsewhere,
}

/// What a server says about itself before anyone signs in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerInfo {
    /// The URL requests go to, as it was normalised.
    pub url: String,
    pub name: Option<String>,
    pub max_file_bytes: Option<u64>,
    /// The longest message text the server takes, in code points (`maxMessageLength`); 0 from a
    /// server older than the field (#1215), which has no limit: no counter, no local refusal.
    pub max_message_length: u32,
    pub password_reset: bool,
    /// Who may register. Hide Register when `Closed`.
    pub registration: RegistrationMode,
    /// The server offers sign in with browser (`Core::start_browser_sign_in`).
    pub browser_sign_in: bool,
    /// The server's sign-in page can hand the code back to the Android app
    /// (`Core::start_app_browser_sign_in`, `appBrowserLogin`); false from an older server.
    pub app_browser_sign_in: bool,
    /// W7: the server offers GIF search (`gifSearchEnabled`).
    pub gif_search: bool,
    /// W6: the server has no users yet and must be set up in a browser first (`GET
    /// /onboarding/status`'s `needsSetup`, read by `Core::probe_server`). The native app doesn't
    /// set an instance up: the connect screen says so and offers to open `url` in the browser.
    pub needs_setup: bool,
}

impl ServerInfo {
    /// What a server's public settings and set-up status say, as the connect screen and the
    /// session read them. `Core`'s probe and a backend's `probe_other` build it the same way.
    pub fn from_settings(
        url: String,
        settings: &semaphore_wire::types::PublicSettingsResponseDto,
        needs_setup: bool,
    ) -> Self {
        Self {
            url,
            name: Some(settings.name.clone()).filter(|name| !name.trim().is_empty()),
            max_file_bytes: u64::try_from(settings.max_file_size_bytes)
                .ok()
                .filter(|bytes| *bytes > 0),
            max_message_length: settings
                .max_message_length
                .and_then(|length| u32::try_from(length).ok())
                .unwrap_or(0),
            password_reset: settings.password_reset_enabled,
            registration: match settings.registration_mode {
                semaphore_wire::enums::RegistrationMode::Open => RegistrationMode::Open,
                semaphore_wire::enums::RegistrationMode::Closed => RegistrationMode::Closed,
                // Unknown modes ask for a code, as every mode does today.
                _ => RegistrationMode::InviteOnly,
            },
            browser_sign_in: settings.desktop_browser_login,
            app_browser_sign_in: settings.app_browser_login.unwrap_or(false),
            gif_search: settings.gif_search_enabled,
            needs_setup,
        }
    }
}

/// How `Core::check_server` went: what a connect screen says about the address typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// A Semaphore server answered. It may still need setting up (`ServerInfo::needs_setup`).
    Ok { info: ServerInfo },
    /// Nothing answered at that address: refused, no route, no DNS answer, or timed out.
    Unreachable { message: String },
    /// The TLS handshake failed: the certificate isn't trusted, or the port doesn't speak TLS.
    TlsRefused { message: String },
    /// Something answered, but not as a Semaphore server does.
    NotSemaphore,
    /// The server answered with an error.
    Failed { error: ErrorView },
}

/// How `Core::restore_session` went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreOutcome {
    /// Signed in as the stored session's user.
    SignedIn,
    /// Nothing stored for this server: sign in.
    NoSession,
    /// The server refused the stored session. It's forgotten; sign in again.
    Refused,
    /// The server didn't answer, or failed. The stored session is kept: try again.
    Unreachable { error: ErrorView },
}

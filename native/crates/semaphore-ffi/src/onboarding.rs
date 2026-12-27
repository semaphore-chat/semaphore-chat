//! W3's registering, forgot password, invites, sign in with browser and creating communities.
//!
//! `Core::set_loopback` isn't exported: a mobile app in the background can be frozen while the
//! browser is in front, so it signs in with browser through an app link instead
//! ([`SemaphoreCore::start_app_browser_sign_in`], then [`SemaphoreCore::finish_browser_sign_in`]
//! with the `app.semaphorechat.android://sign-in?...` link the browser sends back). Over UniFFI the loopback
//! `start_browser_sign_in` stays unavailable.

use crate::SemaphoreCore;
use semaphore_core::CoreError;
use semaphore_core::auth_forms::{RegisterField, ResetErrors, SignInProblem};
use semaphore_core::links::{ServerInput, ServerScheme};
use semaphore_core::model::{
    AttachmentTypeCaps, BrowserSignInFailure, BrowserSignInView, CreatedCommunity, ErrorView,
    InviteJoin, InvitePreview, InvitePreviewView, InviteSkipReason, JoinedCommunity, LoadState,
    NewCommunity, ProbeOutcome, ProviderInfo, RegisterForm, RegisterRequirements, RegistrationMode,
    ServerInfo, SignOutReason, SkippedInviteCommunity,
};

/// Why a sign-in failed: `semaphore_core::auth_forms::SignInProblem`.
#[uniffi::remote(Enum)]
pub enum SignInProblem {
    WrongCredentials,
    RateLimited,
    Unreachable,
    Tls,
    Banned,
    PasswordSignInOff,
    Server,
}

/// What a failed sign-in means, by the error's code only.
#[uniffi::export]
pub fn sign_in_problem(error: ErrorView) -> SignInProblem {
    semaphore_core::auth_forms::sign_in_problem(&error)
}

/// The sentence for a sign-in problem.
#[uniffi::export]
pub fn sign_in_problem_text(problem: SignInProblem) -> String {
    semaphore_core::auth_forms::sign_in_problem_text(problem).to_owned()
}

/// What the sign-in screen says about why the last session ended; `None` for a sign-out the user
/// asked for.
#[uniffi::export]
pub fn sign_out_notice(reason: SignOutReason) -> Option<String> {
    semaphore_core::auth_forms::sign_out_notice(reason).map(str::to_owned)
}

/// What a failed sign-in says on the form (`semaphore_core::auth_forms`).
#[uniffi::export]
pub fn sign_in_failure_text(error: ErrorView) -> String {
    semaphore_core::auth_forms::sign_in_failure_text(&error)
}

/// The title said for a server older than this app works with (`semaphore_core::compat`).
#[uniffi::export]
pub fn server_too_old_title() -> String {
    semaphore_core::compat::SERVER_TOO_OLD_TITLE.to_owned()
}

/// The line under it, naming the server by `name`, or else by its address.
#[uniffi::export]
pub fn server_too_old_text(url: String, name: Option<String>) -> String {
    semaphore_core::compat::server_too_old_text(&url, name.as_deref())
}

/// How long to wait before the next try at restoring a session after `failures` failed ones.
#[uniffi::export]
pub fn retry_delay(failures: u32, retry_after_ms: Option<u64>) -> std::time::Duration {
    semaphore_core::auth_forms::retry_delay(failures, retry_after_ms)
}

/// The connect screen's scheme dropdown: `semaphore_core::links::ServerScheme`.
#[uniffi::remote(Enum)]
pub enum ServerScheme {
    Https,
    Http,
}

/// What the connect screen holds: `semaphore_core::links::ServerInput`.
#[uniffi::remote(Record)]
pub struct ServerInput {
    pub scheme: ServerScheme,
    pub host: String,
}

/// Why a typed server address is refused, with the wording the field shows. A flat error, so the
/// Kotlin exception carries core's message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum ServerInputError {
    #[error("{}", semaphore_core::links::ServerInputError::Empty)]
    Empty,
    #[error("{}", semaphore_core::links::ServerInputError::ContainsWhitespace)]
    ContainsWhitespace,
    #[error("{}", semaphore_core::links::ServerInputError::HasCredentials)]
    HasCredentials,
    #[error("{}", semaphore_core::links::ServerInputError::HasPath)]
    HasPath,
    #[error("{}", semaphore_core::links::ServerInputError::UnsupportedScheme)]
    UnsupportedScheme,
    #[error("{}", semaphore_core::links::ServerInputError::InvalidPort)]
    InvalidPort,
    #[error("{}", semaphore_core::links::ServerInputError::InvalidHost)]
    InvalidHost,
}

impl From<semaphore_core::links::ServerInputError> for ServerInputError {
    fn from(error: semaphore_core::links::ServerInputError) -> Self {
        use semaphore_core::links::ServerInputError as Core;
        match error {
            Core::Empty => Self::Empty,
            Core::ContainsWhitespace => Self::ContainsWhitespace,
            Core::HasCredentials => Self::HasCredentials,
            Core::HasPath => Self::HasPath,
            Core::UnsupportedScheme => Self::UnsupportedScheme,
            Core::InvalidPort => Self::InvalidPort,
            Core::InvalidHost => Self::InvalidHost,
        }
    }
}

/// Splits pasted or typed text into its scheme and host; a scheme in the text wins over
/// `selected`. `semaphore_core::links::split_server_input`.
#[uniffi::export]
pub fn split_server_input(text: String, selected: ServerScheme) -> ServerInput {
    semaphore_core::links::split_server_input(&text, selected)
}

/// The canonical origin of a typed address, or why it cannot be used.
/// `semaphore_core::links::canonical_server_url`.
#[uniffi::export]
pub fn canonical_server_url(input: ServerInput) -> Result<String, ServerInputError> {
    semaphore_core::links::canonical_server_url(&input).map_err(ServerInputError::from)
}

/// A saved server's scheme and host[:port], for editing it.
/// `semaphore_core::links::server_input_from_saved`.
#[uniffi::export]
pub fn server_input_from_saved(url: String) -> ServerInput {
    semaphore_core::links::server_input_from_saved(&url)
}

#[uniffi::remote(Enum)]
pub enum RegistrationMode {
    Open,
    InviteOnly,
    Closed,
}

#[uniffi::remote(Record)]
pub struct AttachmentTypeCaps {
    pub image_bytes: u64,
    pub video_bytes: u64,
    pub audio_bytes: u64,
    pub document_bytes: u64,
}

/// The largest attachment of `mime_type` this server takes (`semaphore_core`'s `attachment_limit`),
/// or `None` when it said neither a limit nor caps.
#[uniffi::export]
pub fn attachment_limit(info: ServerInfo, mime_type: String) -> Option<u64> {
    semaphore_core::model::attachment_limit(
        info.max_file_bytes,
        info.attachment_type_caps.as_ref(),
        &mime_type,
    )
}

/// What the last probe said: `Core::server_info`.
#[uniffi::remote(Record)]
pub struct ServerInfo {
    pub url: String,
    pub name: Option<String>,
    pub max_file_bytes: Option<u64>,
    pub attachment_type_caps: Option<AttachmentTypeCaps>,
    pub max_message_length: u32,
    pub password_reset: bool,
    pub registration: RegistrationMode,
    pub browser_sign_in: bool,
    pub app_browser_sign_in: bool,
    /// Offer "Type the code" on the sign-in screen.
    #[uniffi(default = false)]
    pub device_link_sign_in: bool,
    pub gif_search: bool,
    pub needs_setup: bool,
    #[uniffi(default = true)]
    pub password_sign_in: bool,
    #[uniffi(default = None)]
    pub provider: Option<ProviderInfo>,
    #[uniffi(default = false)]
    pub provider_support: bool,
    #[uniffi(default = false)]
    pub clip_upload: bool,
    #[uniffi(default = false)]
    pub voice_bitrate: bool,
}

/// The server's own sign-in provider, when it has one on.
#[uniffi::remote(Record)]
pub struct ProviderInfo {
    pub button_text: String,
    pub auto_launch: bool,
    pub start_url: String,
}

#[uniffi::remote(Enum)]
pub enum ProbeOutcome {
    Ok { info: ServerInfo },
    Unreachable { message: String },
    TlsRefused { message: String },
    NotSemaphore,
    TooOld { url: String, name: Option<String> },
    Failed { error: ErrorView },
}

#[uniffi::remote(Record)]
pub struct RegisterRequirements {
    pub mode: RegistrationMode,
    pub can_register: bool,
    pub invite_required: bool,
}

#[uniffi::remote(Record)]
pub struct RegisterForm {
    pub username: String,
    pub password: String,
    pub email: Option<String>,
    pub invite_code: String,
}

#[uniffi::remote(Record)]
pub struct InvitePreview {
    pub code: String,
    pub created_by: Option<String>,
    pub uses: u32,
    pub max_uses: Option<u32>,
    pub valid_until_ms: Option<i64>,
    pub allows_sign_up: bool,
}

#[uniffi::remote(Record)]
pub struct InvitePreviewView {
    pub state: LoadState,
    pub invite: Option<InvitePreview>,
    pub reason: Option<String>,
}

#[uniffi::remote(Record)]
pub struct JoinedCommunity {
    pub id: String,
    pub name: String,
}

#[uniffi::remote(Enum)]
pub enum InviteSkipReason {
    AlreadyMember,
    Banned,
    Other,
}

#[uniffi::remote(Record)]
pub struct SkippedInviteCommunity {
    pub id: String,
    pub name: String,
    pub reason: InviteSkipReason,
}

#[uniffi::remote(Record)]
pub struct InviteJoin {
    pub joined: Vec<JoinedCommunity>,
    pub skipped: Vec<SkippedInviteCommunity>,
}

#[uniffi::remote(Enum)]
pub enum BrowserSignInFailure {
    Denied,
    TimedOut,
    Refused { error: ErrorView },
    ListenFailed { message: String },
    NotOffered,
}

#[uniffi::remote(Enum)]
pub enum BrowserSignInView {
    Idle,
    Waiting { expires_at_ms: u64 },
    Redeeming,
    Failed { reason: BrowserSignInFailure },
}

#[uniffi::remote(Record)]
pub struct NewCommunity {
    pub name: String,
    pub description: Option<String>,
}

#[uniffi::remote(Record)]
pub struct CreatedCommunity {
    pub id: String,
}

/// A registration field, for the error under it: `semaphore_core::auth_forms::RegisterField`.
#[uniffi::remote(Enum)]
pub enum RegisterField {
    Username,
    Email,
    Password,
    InviteCode,
}

/// What is wrong with one field, in the server's words.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RegisterFieldError {
    pub field: RegisterField,
    pub message: String,
}

/// What registering checks before asking the server, field by field (an empty list is a form to
/// send): `semaphore_core::auth_forms::validate_register`. An invite-only server needs a code.
#[uniffi::export]
pub fn validate_register(form: RegisterForm, invite_required: bool) -> Vec<RegisterFieldError> {
    semaphore_core::auth_forms::validate_register(&form, invite_required)
        .into_iter()
        .map(|(field, message)| RegisterFieldError { field, message })
        .collect()
}

/// Which reset field is wrong: `semaphore_core::auth_forms::ResetErrors`.
#[uniffi::remote(Record)]
pub struct ResetErrors {
    pub too_short: bool,
    pub too_long: bool,
    pub mismatch: bool,
}

/// The reset screen's field rules: a short password only once something is typed, the
/// confirmation only once something is in it. `semaphore_core::auth_forms::validate_reset`.
#[uniffi::export]
pub fn validate_reset(password: String, confirm: String) -> ResetErrors {
    semaphore_core::auth_forms::validate_reset(&password, &confirm)
}

/// Whether Reset password can run: a token, a password of 8 to 128 characters (counted as the
/// server counts them, not in UTF-16 units) and the same one twice.
/// `semaphore_core::auth_forms::can_submit`, for a form that isn't busy or done.
#[uniffi::export]
pub fn can_submit_reset(token: Option<String>, password: String, confirm: String) -> bool {
    semaphore_core::auth_forms::can_submit(token.as_deref(), &password, &confirm, false, false)
}

/// What a pasted reset link or token comes to: `semaphore_core::auth_forms::PastedReset`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ResetLink {
    /// A token to redeem on this app's server.
    Token { token: String },
    /// A web link from another server, named as the message names them. Its token is never sent.
    WrongServer { link: String, server: String },
    /// A web link, but there is no server to compare it with.
    NoServer,
    /// Not a reset link or token.
    NotALink,
}

impl From<semaphore_core::auth_forms::PastedReset> for ResetLink {
    fn from(pasted: semaphore_core::auth_forms::PastedReset) -> Self {
        use semaphore_core::auth_forms::PastedReset as Core;
        match pasted {
            Core::Token(token) => Self::Token { token },
            Core::WrongServer { link, server } => Self::WrongServer { link, server },
            Core::NoServer => Self::NoServer,
            Core::NotALink => Self::NotALink,
        }
    }
}

/// Reads a pasted reset link (the mail's web link, `semaphore://reset-password?token=`) or a bare
/// token, checked against `server_url`, the server this app uses: a web link from another origin
/// is refused, so its token never reaches this one. `semaphore_core::auth_forms::reset_from_input`.
#[uniffi::export]
pub fn reset_from_input(input: String, server_url: Option<String>) -> ResetLink {
    semaphore_core::auth_forms::reset_from_input(&input, server_url.as_deref()).into()
}

/// Why a link from another server is refused, naming both, as [`ResetLink::WrongServer`] gives
/// them. `semaphore_core::auth_forms::wrong_server_message`.
#[uniffi::export]
pub fn reset_wrong_server_message(link: String, server: String) -> String {
    semaphore_core::auth_forms::wrong_server_message(&link, &server)
}

/// A new community's field, for the error under it: `semaphore_core::community_forms::CommunityField`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CommunityField {
    Name,
    Description,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CommunityFieldError {
    pub field: CommunityField,
    pub message: String,
}

/// What's wrong with a new community's name and description, before it is sent: empty when it
/// can be. `semaphore_core::community_forms::validate_community`.
#[uniffi::export]
pub fn validate_community(name: String, description: String) -> Vec<CommunityFieldError> {
    use semaphore_core::community_forms::CommunityField as Core;
    semaphore_core::community_forms::validate_community(&name, &description)
        .into_iter()
        .map(|(field, message)| CommunityFieldError {
            field: match field {
                Core::Name => CommunityField::Name,
                Core::Description => CommunityField::Description,
            },
            message,
        })
        .collect()
}

/// What a pasted invite link or code comes to: `semaphore_core::community_forms::PastedInvite`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum InviteLink {
    /// A code to preview and accept on this app's server.
    Code { code: String },
    /// A web link from another server, named as the message names them. Its code is never sent.
    WrongServer { link: String, server: String },
    /// A web link, but there is no server to compare it with.
    NoServer,
    /// Not an invite link or code.
    NotALink,
}

impl From<semaphore_core::community_forms::PastedInvite> for InviteLink {
    fn from(pasted: semaphore_core::community_forms::PastedInvite) -> Self {
        use semaphore_core::community_forms::PastedInvite as Core;
        match pasted {
            Core::Code(code) => Self::Code { code },
            Core::WrongServer { link, server } => Self::WrongServer { link, server },
            Core::NoServer => Self::NoServer,
            Core::NotALink => Self::NotALink,
        }
    }
}

/// Reads a pasted invite (`https://host/#/join/CODE`, `semaphore://join/CODE` or a bare code),
/// checked against `server_url`, the server this app uses: a web link from another origin is
/// refused. `semaphore_core::community_forms::invite_from_input`.
#[uniffi::export]
pub fn invite_from_input(input: String, server_url: Option<String>) -> InviteLink {
    semaphore_core::community_forms::invite_from_input(&input, server_url.as_deref()).into()
}

/// Why an invite link from another server is refused, naming both, as
/// [`InviteLink::WrongServer`] gives them. `semaphore_core::community_forms::invite_wrong_server_message`.
#[uniffi::export]
pub fn invite_wrong_server_message(link: String, server: String) -> String {
    semaphore_core::community_forms::invite_wrong_server_message(&link, &server)
}

/// The first line of a signed-out join page for a custom link that doesn't take new accounts.
#[uniffi::export]
pub fn custom_link_sign_in_text(has_provider: bool) -> String {
    semaphore_core::custom_links::custom_link_sign_in_text(has_provider)
}

/// What that page says to people without an account; `provider_button` is the text on the sign-in
/// provider's button.
#[uniffi::export]
pub fn custom_link_no_account_text(
    mode: RegistrationMode,
    provider_button: Option<String>,
) -> String {
    semaphore_core::custom_links::custom_link_no_account_text(mode, provider_button.as_deref())
}

/// "This will reset your password on {host}." for the app's server URL.
/// `semaphore_core::auth_forms::target_line` over `server_host`.
#[uniffi::export]
pub fn reset_target_line(server_url: String) -> String {
    semaphore_core::auth_forms::target_line(&semaphore_core::auth_forms::server_host(&server_url))
}

/// `semaphore_core::commands::browser_sign_in::BROWSER_SIGN_IN_TIMEOUT_MS`.
#[uniffi::export]
pub fn browser_sign_in_timeout_ms() -> u64 {
    semaphore_core::commands::browser_sign_in::BROWSER_SIGN_IN_TIMEOUT_MS
}

#[uniffi::export]
impl SemaphoreCore {
    pub fn register_requirements(&self) -> RegisterRequirements {
        self.sync(move |core| core.register_requirements())
    }

    /// Asks a server about itself before signing in (`Core::check_server`): a connect screen's
    /// answer to the address typed. `Err` only when the core has no backend or has shut down.
    pub async fn probe_server(&self, server_url: String) -> Result<ProbeOutcome, CoreError> {
        self.run(move |core| async move { core.check_server(server_url).await })
            .await
    }

    pub fn server_info(&self) -> Option<ServerInfo> {
        self.sync(move |core| core.server_info())
    }

    pub async fn register(&self, form: RegisterForm) -> Result<(), CoreError> {
        self.run(move |core| async move { core.register(form).await })
            .await
    }

    pub async fn accept_invite(&self, code: String) -> Result<InviteJoin, CoreError> {
        self.run(move |core| async move { core.accept_invite(code).await })
            .await
    }

    pub async fn forgot_password(&self, email: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.forgot_password(email).await })
            .await
    }

    /// Redeems a reset token (from [`reset_from_input`]) for a new password: `Core::reset_password`.
    /// Session-free; a wrong, used or expired token is the server's message.
    pub async fn reset_password(
        &self,
        token: String,
        new_password: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.reset_password(token, new_password).await })
            .await
    }

    pub fn invite_preview(&self, code: String) -> InvitePreviewView {
        self.sync(move |core| core.invite_preview(code))
    }

    pub async fn create_community(
        &self,
        community: NewCommunity,
    ) -> Result<CreatedCommunity, CoreError> {
        self.run(move |core| async move { core.create_community(community).await })
            .await
    }

    pub async fn start_browser_sign_in(&self) -> Result<String, CoreError> {
        self.run(move |core| async move { core.start_browser_sign_in().await })
            .await
    }

    /// Starts a browser sign-in whose code comes back in an app link: `Core::start_app_browser_sign_in`.
    /// Returns the URL to open in a Custom Tab. It carries the attempt's `state`: open it, never
    /// log it. Refused on a server whose `ServerInfo::app_browser_sign_in` is false.
    pub async fn start_app_browser_sign_in(&self) -> Result<String, CoreError> {
        self.run(move |core| async move { core.start_app_browser_sign_in().await })
            .await
    }

    /// The `app.semaphorechat.android://sign-in?...` link the browser sent back: `Core::finish_browser_sign_in`.
    /// Says whether it was the waiting attempt's; the outcome is `browser_sign_in`'s. Never log
    /// `url`: it holds the code and `state`.
    pub async fn finish_browser_sign_in(&self, url: String) -> bool {
        self.run(move |core| async move { core.finish_browser_sign_in(url).await })
            .await
    }

    pub fn cancel_browser_sign_in(&self) {
        self.sync(move |core| {
            core.cancel_browser_sign_in();
        })
    }

    pub fn browser_sign_in(&self) -> BrowserSignInView {
        self.sync(move |core| core.browser_sign_in())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(username: &str, password: &str, email: Option<&str>, code: &str) -> RegisterForm {
        RegisterForm {
            username: username.into(),
            password: password.into(),
            email: email.map(str::to_owned),
            invite_code: code.into(),
        }
    }

    #[test]
    fn validate_register_names_each_field_in_the_servers_words() {
        assert!(validate_register(form("ava", "hunter22", None, ""), false).is_empty());
        let errors = validate_register(form("a", "short", Some("nope"), " "), true);
        assert_eq!(
            errors,
            vec![
                RegisterFieldError {
                    field: RegisterField::Username,
                    message: "Username must be at least 2 characters".into(),
                },
                RegisterFieldError {
                    field: RegisterField::Email,
                    message: "Enter a valid email address".into(),
                },
                RegisterFieldError {
                    field: RegisterField::Password,
                    message: "Password must be at least 8 characters".into(),
                },
                RegisterFieldError {
                    field: RegisterField::InviteCode,
                    message: "An invite code is required".into(),
                },
            ]
        );
    }

    #[test]
    fn validate_reset_waits_for_typing() {
        let none = ResetErrors {
            too_short: false,
            too_long: false,
            mismatch: false,
        };
        assert_eq!(validate_reset(String::new(), String::new()), none);
        let errors = validate_reset("short".into(), "shorter".into());
        assert!(errors.too_short && errors.mismatch && !errors.too_long);
        assert!(validate_reset("x".repeat(129), String::new()).too_long);
    }

    #[test]
    fn can_submit_reset_counts_characters_not_utf16_units() {
        let token = Some("t".to_owned());
        // 70 characters, 140 UTF-16 units: within the server's 128.
        let emoji = "\u{1F511}".repeat(70);
        assert!(can_submit_reset(
            token.clone(),
            emoji.clone(),
            emoji.clone()
        ));
        let long = "\u{1F511}".repeat(129);
        assert!(!can_submit_reset(token.clone(), long.clone(), long));
        assert!(!can_submit_reset(
            token.clone(),
            "short".into(),
            "short".into()
        ));
        assert!(!can_submit_reset(
            token.clone(),
            "long-enough".into(),
            "long-enougH".into()
        ));
        assert!(!can_submit_reset(
            None,
            "long-enough".into(),
            "long-enough".into()
        ));
    }

    #[test]
    fn invite_from_input_checks_the_links_server() {
        let server = Some("https://chat.example.com".to_owned());
        assert_eq!(
            invite_from_input(
                "https://chat.example.com/#/join/inv-1".into(),
                server.clone()
            ),
            InviteLink::Code {
                code: "inv-1".into()
            }
        );
        assert_eq!(
            invite_from_input("semaphore://join/inv-1".into(), None),
            InviteLink::Code {
                code: "inv-1".into()
            }
        );
        assert_eq!(
            invite_from_input("https://chat.example.org/#/join/inv-1".into(), server),
            InviteLink::WrongServer {
                link: "chat.example.org".into(),
                server: "chat.example.com".into()
            }
        );
        assert_eq!(
            invite_from_input("https://chat.example.org/#/join/inv-1".into(), None),
            InviteLink::NoServer
        );
        assert_eq!(
            invite_from_input("no way".into(), None),
            InviteLink::NotALink
        );
    }

    #[test]
    fn validate_community_names_each_field() {
        assert!(validate_community("Synth Club".into(), String::new()).is_empty());
        assert_eq!(
            validate_community(" ".into(), "x".repeat(501)),
            vec![
                CommunityFieldError {
                    field: CommunityField::Name,
                    message: "Community name is required".into()
                },
                CommunityFieldError {
                    field: CommunityField::Description,
                    message: "Description must be 500 characters or less".into()
                },
            ]
        );
    }

    #[test]
    fn reset_from_input_checks_the_links_server() {
        let server = Some("https://chat.example.com".to_owned());
        assert_eq!(
            reset_from_input(
                "https://chat.example.com/reset-password?token=aB3x".into(),
                server.clone()
            ),
            ResetLink::Token {
                token: "aB3x".into()
            }
        );
        assert_eq!(
            reset_from_input("semaphore://reset-password?token=aB%33x".into(), None),
            ResetLink::Token {
                token: "aB3x".into()
            }
        );
        assert_eq!(
            reset_from_input(" aB3x ".into(), None),
            ResetLink::Token {
                token: "aB3x".into()
            }
        );
        assert_eq!(
            reset_from_input(
                "https://chat.example.org/reset-password?token=aB3x".into(),
                server.clone()
            ),
            ResetLink::WrongServer {
                link: "chat.example.org".into(),
                server: "chat.example.com".into(),
            }
        );
        assert_eq!(
            reset_from_input(
                "https://chat.example.com/reset-password?token=aB3x".into(),
                None
            ),
            ResetLink::NoServer
        );
        assert_eq!(
            reset_from_input("https://chat.example.com/login".into(), server),
            ResetLink::NotALink
        );
    }

    #[test]
    fn reset_wording_names_the_servers() {
        assert_eq!(
            reset_wrong_server_message("a.example".into(), "b.example".into()),
            "This reset link is for a.example, but this app is using b.example. Switch the app to a.example first, or open the link in a browser."
        );
        assert_eq!(
            reset_target_line("https://chat.example.com:8443/".into()),
            "This will reset your password on chat.example.com:8443."
        );
    }

    #[test]
    fn reset_password_without_a_server_is_unavailable() {
        struct Clock;
        impl crate::WallClock for Clock {
            fn now_ms(&self) -> u64 {
                0
            }
        }
        struct Quiet;
        impl crate::CoreListener for Quiet {
            fn on_event(&self, _: crate::CoreEvent) {}
        }
        let core = SemaphoreCore::new(std::sync::Arc::new(Clock), std::sync::Arc::new(Quiet));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = runtime.block_on(core.reset_password("t".into(), "hunter22".into()));
        assert!(
            matches!(result, Err(CoreError::Unavailable { .. })),
            "{result:?}"
        );
    }
}

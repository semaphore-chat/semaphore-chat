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

/// The most one attachment of each kind may be, in bytes (`attachmentTypeCaps`), by the prefix of
/// its MIME type. A current server has one limit and sends it for every kind; an older one caps
/// each kind below it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AttachmentTypeCaps {
    pub image_bytes: u64,
    pub video_bytes: u64,
    pub audio_bytes: u64,
    pub document_bytes: u64,
}

impl AttachmentTypeCaps {
    fn for_mime(&self, mime_type: &str) -> u64 {
        let mime_type = mime_type.to_ascii_lowercase();
        if mime_type.starts_with("image/") {
            self.image_bytes
        } else if mime_type.starts_with("video/") {
            self.video_bytes
        } else if mime_type.starts_with("audio/") {
            self.audio_bytes
        } else {
            self.document_bytes
        }
    }
}

/// The largest attachment of `mime_type` the server takes: the instance's limit or the type's cap,
/// whichever is smaller; `None` when the server said neither.
pub fn attachment_limit(
    max_file_bytes: Option<u64>,
    type_caps: Option<&AttachmentTypeCaps>,
    mime_type: &str,
) -> Option<u64> {
    let cap = type_caps.map(|caps| caps.for_mime(mime_type));
    match (max_file_bytes, cap) {
        (Some(max), Some(cap)) => Some(max.min(cap)),
        (max, cap) => max.or(cap),
    }
}

/// The server's own sign-in provider (`PublicSettingsResponseDto::oidc`), when it has one on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderInfo {
    /// The button's words, the admin's own.
    pub button_text: String,
    /// The web page starts the provider sign-in by itself. The apps don't.
    pub auto_launch: bool,
    /// The web address the provider sign-in starts at.
    pub start_url: String,
}

/// What a server says about itself before anyone signs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    /// The URL requests go to, as it was normalised.
    pub url: String,
    pub name: Option<String>,
    pub max_file_bytes: Option<u64>,
    /// The per-type caps under `max_file_bytes` (`attachmentTypeCaps`); `None` before a probe.
    pub attachment_type_caps: Option<AttachmentTypeCaps>,
    /// The longest message text the server takes, in code points (`maxMessageLength`); 0 before a
    /// probe: no counter, no local refusal.
    pub max_message_length: u32,
    pub password_reset: bool,
    /// Who may register. Hide Register when `Closed`.
    pub registration: RegistrationMode,
    /// The server offers sign in with browser (`Core::start_browser_sign_in`).
    pub browser_sign_in: bool,
    /// The server's sign-in page can hand the code back to the Android app
    /// (`Core::start_app_browser_sign_in`, `appBrowserLogin`).
    pub app_browser_sign_in: bool,
    /// The server offers signing in with a code (`deviceLinkSignIn`; missing means no).
    pub device_link_sign_in: bool,
    /// W7: the server offers GIF search (`gifSearchEnabled`).
    pub gif_search: bool,
    /// W6: the server has no users yet and must be set up in a browser first (`GET
    /// /onboarding/status`'s `needsSetup`, read by `Core::probe_server`). The native app doesn't
    /// set an instance up: the connect screen says so and offers to open `url` in the browser.
    pub needs_setup: bool,
    /// A username and password can sign in (`passwordSignIn`). True from a server older than
    /// the field, which always takes them.
    pub password_sign_in: bool,
    /// The sign-in provider that is on. `None`: none, or an older server.
    pub provider: Option<ProviderInfo>,
    /// The server is new enough to have a sign-in provider at all, on or not: it has the owner's
    /// "Sign-in" settings.
    pub provider_support: bool,
    /// The server takes a clip the app made itself (`apiLevel` 2).
    pub clip_upload: bool,
    /// Voice channels can set a bitrate (`apiLevel` 3).
    pub voice_bitrate: bool,
}

/// The smallest `apiLevel` of a server whose voice channels can set a bitrate.
const VOICE_BITRATE_API_LEVEL: i64 = 3;

impl Default for ServerInfo {
    fn default() -> Self {
        Self {
            url: String::new(),
            name: None,
            max_file_bytes: None,
            attachment_type_caps: None,
            max_message_length: 0,
            password_reset: false,
            registration: RegistrationMode::default(),
            browser_sign_in: false,
            app_browser_sign_in: false,
            device_link_sign_in: false,
            gif_search: false,
            needs_setup: false,
            password_sign_in: true,
            provider: None,
            provider_support: false,
            clip_upload: false,
            voice_bitrate: false,
        }
    }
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
            attachment_type_caps: {
                let caps = &settings.attachment_type_caps;
                let bytes = |value: i64| u64::try_from(value).unwrap_or(0);
                Some(AttachmentTypeCaps {
                    image_bytes: bytes(caps.image_bytes),
                    video_bytes: bytes(caps.video_bytes),
                    audio_bytes: bytes(caps.audio_bytes),
                    document_bytes: bytes(caps.document_bytes),
                })
            },
            max_message_length: u32::try_from(settings.max_message_length).unwrap_or(0),
            // A reset sets a password, which is no use while passwords can't sign in.
            password_reset: settings.password_reset_enabled
                && settings.password_sign_in.unwrap_or(true),
            registration: match settings.registration_mode {
                semaphore_wire::enums::RegistrationMode::Open => RegistrationMode::Open,
                semaphore_wire::enums::RegistrationMode::Closed => RegistrationMode::Closed,
                // Unknown modes ask for a code, as every mode does today.
                _ => RegistrationMode::InviteOnly,
            },
            browser_sign_in: settings.desktop_browser_login,
            app_browser_sign_in: settings.app_browser_login,
            device_link_sign_in: settings.device_link_sign_in.unwrap_or(false),
            gif_search: settings.gif_search_enabled,
            needs_setup,
            password_sign_in: settings.password_sign_in.unwrap_or(true),
            provider: settings.oidc.as_ref().map(|oidc| ProviderInfo {
                button_text: oidc.button_text.clone(),
                auto_launch: oidc.auto_launch,
                start_url: oidc.start_url.clone(),
            }),
            provider_support: settings.password_sign_in.is_some(),
            clip_upload: settings
                .api_level
                .is_some_and(|level| level >= super::CLIP_UPLOAD_API_LEVEL),
            voice_bitrate: settings
                .api_level
                .is_some_and(|level| level >= VOICE_BITRATE_API_LEVEL),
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
    /// A Semaphore server, older than this app works with ([`crate::compat`]). `name` is its
    /// own, when it has one.
    TooOld { url: String, name: Option<String> },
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
    /// The server is older than this app works with ([`crate::compat`]). The stored session is
    /// untouched, to try again once the server is updated.
    TooOld { url: String, name: Option<String> },
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    fn caps() -> AttachmentTypeCaps {
        AttachmentTypeCaps {
            image_bytes: 25 * MB,
            video_bytes: 500 * MB,
            audio_bytes: 50 * MB,
            document_bytes: 100 * MB,
        }
    }

    #[test]
    fn a_type_cap_and_the_instance_limit_the_smaller_wins() {
        let caps = caps();
        let limit = |max, mime| attachment_limit(max, Some(&caps), mime);
        let big = Some(1000 * MB);
        assert_eq!(limit(big, "image/png"), Some(25 * MB));
        assert_eq!(limit(big, "IMAGE/PNG"), Some(25 * MB));
        assert_eq!(limit(big, "video/mp4"), Some(500 * MB));
        assert_eq!(limit(big, "audio/ogg"), Some(50 * MB));
        assert_eq!(limit(big, "application/zip"), Some(100 * MB));
        assert_eq!(limit(big, ""), Some(100 * MB));
        assert_eq!(limit(Some(10 * MB), "video/mp4"), Some(10 * MB));
        assert_eq!(limit(None, "video/mp4"), Some(500 * MB));
    }

    /// A current server sends its one limit for every type.
    #[test]
    fn equal_caps_are_one_limit_for_every_type() {
        let one = AttachmentTypeCaps {
            image_bytes: 1024 * MB,
            video_bytes: 1024 * MB,
            audio_bytes: 1024 * MB,
            document_bytes: 1024 * MB,
        };
        for mime in ["image/png", "video/mp4", "audio/ogg", "application/zip", ""] {
            assert_eq!(
                attachment_limit(Some(1024 * MB), Some(&one), mime),
                Some(1024 * MB)
            );
        }
    }

    #[test]
    fn a_server_without_caps_leaves_the_instance_limit() {
        assert_eq!(attachment_limit(Some(7), None, "image/png"), Some(7));
        assert_eq!(attachment_limit(None, None, "image/png"), None);
    }

    fn read_settings(extra: serde_json::Value) -> ServerInfo {
        let mut json = serde_json::json!({
            "name": "n", "registrationMode": "OPEN", "maxFileSizeBytes": 10,
            "appBrowserLogin": false, "attachmentTypeCaps": { "imageBytes": 1000, "videoBytes": 1000, "audioBytes": 1000, "documentBytes": 1000 }, "maxMessageLength": 4000, "passwordResetEnabled": true, "desktopBrowserLogin": true,
            "gifSearchEnabled": false,
        });
        for (key, value) in extra.as_object().expect("an object") {
            json[key] = value.clone();
        }
        let settings = serde_json::from_value(json).expect("decodes");
        ServerInfo::from_settings("u".into(), &settings, false)
    }

    #[test]
    fn an_older_server_takes_passwords_and_has_no_provider() {
        let info = read_settings(serde_json::json!({}));
        assert!(info.password_sign_in);
        assert!(info.password_reset);
        assert_eq!(info.provider, None);
        assert!(!info.provider_support);
    }

    #[test]
    fn a_new_server_with_the_provider_off() {
        let info = read_settings(serde_json::json!({ "passwordSignIn": true, "oidc": null }));
        assert!(info.password_sign_in && info.provider_support);
        assert_eq!(info.provider, None);
    }

    #[test]
    fn a_provider_beside_passwords_and_alone() {
        let oidc = serde_json::json!({
            "buttonText": "Sign in with Acme", "autoLaunch": true,
            "startUrl": "https://chat.example.com/#/login",
        });
        for passwords in [true, false] {
            let info = read_settings(
                serde_json::json!({ "passwordSignIn": passwords, "oidc": oidc.clone() }),
            );
            assert_eq!(info.password_sign_in, passwords);
            assert_eq!(info.password_reset, passwords);
            let provider = info.provider.expect("a provider");
            assert_eq!(provider.button_text, "Sign in with Acme");
            assert!(provider.auto_launch);
            assert_eq!(provider.start_url, "https://chat.example.com/#/login");
        }
    }

    #[test]
    fn settings_decode_the_caps() {
        let mut json = serde_json::json!({
            "name": "n", "registrationMode": "OPEN", "maxFileSizeBytes": 10,
            "maxMessageLength": 4000, "appBrowserLogin": false, "attachmentTypeCaps": { "imageBytes": 1000, "videoBytes": 1000, "audioBytes": 1000, "documentBytes": 1000 }, "passwordResetEnabled": false,
            "desktopBrowserLogin": false, "gifSearchEnabled": false,
        });
        let read = |json: &serde_json::Value| {
            let settings = serde_json::from_value(json.clone()).expect("decodes");
            ServerInfo::from_settings("u".into(), &settings, false).attachment_type_caps
        };
        json["attachmentTypeCaps"] = serde_json::json!({
            "imageBytes": 1, "videoBytes": 2, "audioBytes": 3, "documentBytes": 4,
        });
        assert_eq!(
            read(&json),
            Some(AttachmentTypeCaps {
                image_bytes: 1,
                video_bytes: 2,
                audio_bytes: 3,
                document_bytes: 4,
            })
        );
    }
}

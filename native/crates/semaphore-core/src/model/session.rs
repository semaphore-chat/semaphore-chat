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
/// its MIME type.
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

/// What a server says about itself before anyone signs in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerInfo {
    /// The URL requests go to, as it was normalised.
    pub url: String,
    pub name: Option<String>,
    pub max_file_bytes: Option<u64>,
    /// The per-type caps under `max_file_bytes` (`attachmentTypeCaps`); `None` from a server older
    /// than the field, which then only the server enforces.
    pub attachment_type_caps: Option<AttachmentTypeCaps>,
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
            attachment_type_caps: settings.attachment_type_caps.as_ref().map(|caps| {
                let bytes = |value: i64| u64::try_from(value).unwrap_or(0);
                AttachmentTypeCaps {
                    image_bytes: bytes(caps.image_bytes),
                    video_bytes: bytes(caps.video_bytes),
                    audio_bytes: bytes(caps.audio_bytes),
                    document_bytes: bytes(caps.document_bytes),
                }
            }),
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

    #[test]
    fn a_server_without_caps_leaves_the_instance_limit() {
        assert_eq!(attachment_limit(Some(7), None, "image/png"), Some(7));
        assert_eq!(attachment_limit(None, None, "image/png"), None);
    }

    #[test]
    fn settings_decode_with_and_without_the_caps() {
        let mut json = serde_json::json!({
            "name": "n", "registrationMode": "OPEN", "maxFileSizeBytes": 10,
            "maxMessageLength": 4000, "passwordResetEnabled": false,
            "desktopBrowserLogin": false, "gifSearchEnabled": false,
        });
        let read = |json: &serde_json::Value| {
            let settings = serde_json::from_value(json.clone()).expect("decodes");
            ServerInfo::from_settings("u".into(), &settings, false).attachment_type_caps
        };
        assert_eq!(read(&json), None);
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

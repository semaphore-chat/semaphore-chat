//! Sessions, users and what a server says before sign-in.

use async_trait::async_trait;
use semaphore_wire::types as wire;

use super::{BackendResult, SessionStorage, unsupported};
use crate::model::ServerInfo;

/// Part of [`Backend`](super::Backend).
#[async_trait]
pub trait SessionBackend: Send + Sync {
    /// Where the next requests go, from `Core::sign_in`. The client is built per server.
    fn set_server_url(&self, server_url: String);

    /// A session for the server set last survives from an earlier run: a refresh can resume it
    /// without a password. `Core::restore_session` asks before refreshing.
    fn has_stored_session(&self) -> bool {
        false
    }

    /// The sign-in that is running, or that just landed and that core hasn't taken, is not wanted:
    /// whatever it brought is dropped, from the store too. Never called for a restore, whose
    /// rotated token must be kept.
    fn abandon_sign_in(&self) {}

    /// Whether the session survives a restart: what the secret store did when it was last read
    /// or written. `Unknown` until then, and for a backend with no store. Never waits on the store.
    fn session_storage(&self) -> SessionStorage {
        SessionStorage::Unknown
    }

    /// Reads the session stored for `server_url` (canonical) again, for a start that couldn't read
    /// it: `Stored` when the store answered, and then `has_stored_session` says whether there is
    /// one. Waits on the store for a bounded time. A session in use is left alone.
    async fn reread_session(&self, _server_url: String) -> SessionStorage {
        self.session_storage()
    }

    /// Asks `server_url` (canonical) about itself like the public settings and set-up calls do,
    /// but as a throwaway client of its own: no token, cookie or user name goes out, and nothing
    /// here changes the server in use or the session. For `Core::test_server`.
    async fn probe_other(&self, _server_url: String) -> BackendResult<ServerInfo> {
        Err(unsupported("testing another server"))
    }

    // Session
    async fn auth_controller_login(
        &self,
        body: wire::LoginRequestDto,
    ) -> BackendResult<wire::LoginResponseDto>;
    /// An empty `refresh_token` means the one this implementation holds.
    async fn auth_controller_refresh(
        &self,
        body: wire::RefreshRequestDto,
    ) -> BackendResult<wire::LoginResponseDto>;
    async fn auth_controller_logout(
        &self,
        body: wire::LogoutRequestDto,
    ) -> BackendResult<wire::LogoutResponseDto>;
    /// Sign in with browser, the last step: the code the browser handed back and the PKCE verifier,
    /// for a session of this device's own. Stores the tokens as `auth_controller_login` does. The
    /// body holds secrets: never log it.
    async fn auth_controller_redeem_desktop_login(
        &self,
        _body: wire::DesktopLoginTokenRequestDto,
    ) -> BackendResult<wire::LoginResponseDto> {
        Err(unsupported("sign in with browser"))
    }

    // Signing in with a code (`commands::device_link`). Bodies and answers hold secrets: never
    // log them.
    /// A new code for this session. Signed in.
    async fn device_link_controller_start(
        &self,
        _body: wire::StartDeviceLinkRequestDto,
    ) -> BackendResult<wire::StartDeviceLinkResponseDto> {
        Err(unsupported("signing in with a code"))
    }
    /// What became of this session's code.
    async fn device_link_controller_status(
        &self,
        _id: String,
    ) -> BackendResult<wire::DeviceLinkResponseDto> {
        Err(unsupported("signing in with a code"))
    }
    async fn device_link_controller_approve(&self, _id: String) -> BackendResult<()> {
        Err(unsupported("signing in with a code"))
    }
    /// Refuses or closes the code, and takes back an approval not yet redeemed (409 after).
    async fn device_link_controller_refuse(&self, _id: String) -> BackendResult<()> {
        Err(unsupported("signing in with a code"))
    }
    /// The new device, signed out: presents the secret or the letters, with the headers of a
    /// sign-in.
    async fn device_link_controller_claim(
        &self,
        _body: wire::ClaimDeviceLinkRequestDto,
    ) -> BackendResult<wire::ClaimDeviceLinkResponseDto> {
        Err(unsupported("signing in with a code"))
    }
    async fn device_link_controller_poll(
        &self,
        _body: wire::PollDeviceLinkRequestDto,
    ) -> BackendResult<wire::PollDeviceLinkResponseDto> {
        Err(unsupported("signing in with a code"))
    }

    async fn user_controller_get_profile(&self) -> BackendResult<wire::UserEntity>;
    async fn user_controller_get_user_by_id(&self, id: String) -> BackendResult<wire::UserEntity>;

    // Instance
    /// Asks `server_url` (canonical), whichever server is set by now, for
    /// `GET /roles/community/{id}/styles` with no token and any id, for [`crate::compat::server_is_too_old`]: only how it is refused matters. A backend
    /// that has no such call says so, which counts as not known.
    async fn role_styles_anonymously(&self, _server_url: String) -> BackendResult<()> {
        Err(unsupported("asking how old a server is"))
    }

    /// Before sign-in, against the server URL set last. A backend that has no such call says so.
    async fn instance_controller_get_public_settings(
        &self,
    ) -> BackendResult<wire::PublicSettingsResponseDto> {
        Err(unsupported("reading a server's public settings"))
    }
}

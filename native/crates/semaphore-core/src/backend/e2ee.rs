//! The calls the shared encrypted-chat device engine makes to a server. Each is bound to the
//! session it was started for: the backend drops an answer if that session changed meanwhile.

use async_trait::async_trait;
use semaphore_wire::types as wire;

/// The signed-in session a device call belongs to: the server's canonical address, the access
/// token's `sub` and `sid`, and the backend's session generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct E2eeSession {
    pub address: String,
    pub user: String,
    pub session: String,
    pub generation: u64,
}

/// Why a device call failed. A call whose session changed returns [`Self::SessionChanged`] and
/// drops any answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum E2eeCallError {
    /// The backend's session generation moved while the call waited: it may have been taken.
    #[error("the session changed")]
    SessionChanged,
    /// The session was not the call's anymore, so it was not sent.
    #[error("the session changed before the call")]
    NotSent,
    /// The server's HTTP status and, when it sent one, error code. Both are `None` when there
    /// was no answer.
    #[error("the device call failed (status {status:?}, code {code:?})")]
    Failed {
        status: Option<u16>,
        code: Option<String>,
    },
}

fn unsupported_call() -> E2eeCallError {
    E2eeCallError::Failed {
        status: None,
        code: None,
    }
}

/// Part of [`Backend`](super::Backend). Defaults until a backend has them.
#[async_trait]
pub trait E2eeBackend: Send + Sync {
    /// The signed-in session's address, user, session id and generation, read together under
    /// one lock. `None` without a token, without the token's `sub` or `sid`, or when it doesn't
    /// parse.
    fn e2ee_session(&self) -> Option<E2eeSession> {
        None
    }

    /// `GET /e2ee/me`: the caller's devices and device lists.
    async fn e2ee_controller_get_me(
        &self,
        _session: &E2eeSession,
    ) -> Result<wire::EeMeResponseDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `POST /e2ee/devices`: registers a device for the session. The body holds keys: never log
    /// it.
    async fn e2ee_controller_register_device(
        &self,
        _session: &E2eeSession,
        _body: wire::RegisterEeDeviceDto,
    ) -> Result<wire::EeDeviceDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `GET /e2ee/lists`: the device lists of the named users.
    async fn e2ee_controller_get_lists(
        &self,
        _session: &E2eeSession,
        _user_ids: Option<Vec<uuid::Uuid>>,
    ) -> Result<Vec<wire::EeDeviceListDto>, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `POST /e2ee/lists`: stores a whole signed device list.
    async fn e2ee_controller_create_list(
        &self,
        _session: &E2eeSession,
        _body: wire::CreateEeListDto,
    ) -> Result<wire::EeListHeadDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `POST /e2ee/lists/{userId}/entries`: adds entries to a user's list.
    async fn e2ee_controller_add_entries(
        &self,
        _session: &E2eeSession,
        _user_id: String,
        _body: wire::AddEeListEntriesDto,
    ) -> Result<wire::EeListHeadDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `PUT /e2ee/handover/{deviceId}`: stores a handover note. The body holds the note: never log
    /// it.
    async fn e2ee_keys_controller_put_handover(
        &self,
        _session: &E2eeSession,
        _device_id: String,
        _body: wire::PutEeHandoverDto,
    ) -> Result<wire::EeHandoverDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `GET /e2ee/handover/{deviceId}`: this device's handover note. The answer holds the note:
    /// never log it.
    async fn e2ee_keys_controller_get_handover(
        &self,
        _session: &E2eeSession,
        _device_id: String,
    ) -> Result<wire::EeHandoverDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `GET /auth/sessions` for the session: the sessions still signed in.
    async fn e2ee_sessions(
        &self,
        _session: &E2eeSession,
    ) -> Result<Vec<wire::SessionInfoDto>, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `DELETE /auth/sessions/{sessionId}` for the session: ends one session.
    async fn e2ee_end_session(
        &self,
        _session: &E2eeSession,
        _session_id: String,
    ) -> Result<wire::RevokeSessionResponseDto, E2eeCallError> {
        Err(unsupported_call())
    }
}

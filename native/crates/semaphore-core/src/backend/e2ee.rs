//! The calls the shared encrypted-chat device engine makes to a server. Each is bound to the
//! session it was started for: the backend drops an answer if that session changed meanwhile.

use async_trait::async_trait;
use semaphore_wire::types as wire;
use std::num::NonZeroU64;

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
    /// was no answer. `retry_after_ms` is how long the server asked to wait, as a 429 does.
    #[error("the device call failed (status {status:?}, code {code:?})")]
    Failed {
        status: Option<u16>,
        code: Option<String>,
        retry_after_ms: Option<u64>,
    },
}

fn unsupported_call() -> E2eeCallError {
    E2eeCallError::Failed {
        status: None,
        code: None,
        retry_after_ms: None,
    }
}

/// Part of [`Backend`](super::Backend). Defaults until a backend has them.
#[async_trait]
pub trait E2eeBackend: Send + Sync {
    /// The signed-in server's canonical address, also where [`Self::e2ee_session`] has nothing.
    fn e2ee_address(&self) -> Option<String> {
        None
    }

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

    /// `GET /e2ee/keys/missing`: the sending keys that have no seal for `device`, newest first.
    /// `before` is the last ref of the page before; `limit` is at most 300, which is also what
    /// no limit means. 400 if `device` is not active on the caller's list or `before` names no
    /// key.
    async fn e2ee_missing_keys(
        &self,
        _session: &E2eeSession,
        _device: String,
        _before: Option<String>,
        _limit: Option<NonZeroU64>,
    ) -> Result<Vec<wire::EeKeyHeaderDto>, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `GET /e2ee/keys`: headers and the caller's own seals for one to 100 refs. Refs the caller
    /// may not read are left out. The answer holds sealed keys: never log it.
    async fn e2ee_keys(
        &self,
        _session: &E2eeSession,
        _refs: Vec<String>,
    ) -> Result<Vec<wire::EeKeyDto>, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `POST /e2ee/keys/seals`: one to 300 seals for another own device. A seal that is there is
    /// kept, and answered `present`. 400 if `device` is not active, 409 if the caller's list
    /// moved during the call. The body holds sealed keys: never log it.
    async fn e2ee_post_seals(
        &self,
        _session: &E2eeSession,
        _device: String,
        _seals: Vec<wire::EeKeyRefSealDto>,
    ) -> Result<Vec<wire::EeKeySealResultDto>, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `GET /direct-messages/{id}/encryption`: the encryption records of a chat.
    async fn e2ee_records(
        &self,
        _session: &E2eeSession,
        _chat: String,
    ) -> Result<wire::DmEncryptionDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `POST /direct-messages/{id}/encryption`: one new record, or several the server has lost,
    /// oldest first. Answers with the records the server then has.
    async fn e2ee_post_records(
        &self,
        _session: &E2eeSession,
        _chat: String,
        _records: Vec<String>,
    ) -> Result<wire::DmEncryptionDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `POST /e2ee/keys`: stores a new sending key. The body holds sealed keys: never log it.
    async fn e2ee_post_key(
        &self,
        _session: &E2eeSession,
        _body: wire::PostEeKeyDto,
    ) -> Result<wire::EeKeyStoredDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `DELETE /e2ee/keys/seals/{ref}`: deletes the seal of one of the caller's devices.
    async fn e2ee_delete_seal(
        &self,
        _session: &E2eeSession,
        _key_ref: String,
        _device: String,
    ) -> Result<(), E2eeCallError> {
        Err(unsupported_call())
    }

    /// `POST /messages/dm` for the session: a new direct message. Never log the body.
    async fn e2ee_post_message(
        &self,
        _session: &E2eeSession,
        _body: wire::CreateMessageDto,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `PATCH /messages/{id}` for the session. Never log the body.
    async fn e2ee_edit_message(
        &self,
        _session: &E2eeSession,
        _id: String,
        _body: wire::UpdateMessageDto,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        Err(unsupported_call())
    }

    /// `GET /messages/{id}` for the session.
    async fn e2ee_message(
        &self,
        _session: &E2eeSession,
        _id: String,
    ) -> Result<wire::MessageDto, E2eeCallError> {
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

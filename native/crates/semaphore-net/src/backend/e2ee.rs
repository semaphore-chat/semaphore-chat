//! [`HttpBackend`] for [`E2eeBackend`]: the encrypted-chat device calls.
//!
//! Each call is bound to the generation of the session it was started for. The generation is
//! checked right before sending, where a moved generation returns [`E2eeCallError::NotSent`], and
//! again when the answer arrives, where it returns [`E2eeCallError::SessionChanged`] and drops
//! the answer. A 401 refreshes and retries as other
//! calls do, but never continues as another account.

use std::future::Future;
use std::num::NonZeroU64;
use std::sync::Arc;

use async_trait::async_trait;
use semaphore_api::{Client, Error, ResponseValue};
use semaphore_core::backend::{BackendError, E2eeBackend, E2eeCallError, E2eeSession};
use semaphore_wire::types as wire;

use super::*;

/// The payload of a JWT, decoded without checking its signature: core only reads claims from it.
fn jwt_payload(token: &str) -> Option<serde_json::Value> {
    let payload = token.split('.').nth(1)?;
    let mut bytes = Vec::with_capacity(payload.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in payload.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => continue,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    serde_json::from_slice(&bytes).ok()
}

/// The access token's `sub` and `sid` claims.
fn jwt_identity(token: &str) -> Option<(String, String)> {
    let claims = jwt_payload(token)?;
    let user = claims.get("sub")?.as_str()?.to_owned();
    let session = claims.get("sid")?.as_str()?.to_owned();
    Some((user, session))
}

/// A call's failure: no answer, or the server's status and, when it sent one, its error code.
fn call_error(error: BackendError) -> E2eeCallError {
    if error.status == 0 {
        return E2eeCallError::Failed {
            status: None,
            code: None,
            retry_after_ms: None,
        };
    }
    let code = error.code.as_str();
    let code = (code != "UNKNOWN").then(|| code.into_owned());
    E2eeCallError::Failed {
        status: Some(error.status),
        code,
        retry_after_ms: error.retry_after_ms,
    }
}

impl HttpBackend {
    fn e2ee_generation_matches(&self, session: &E2eeSession) -> bool {
        self.inner.lock().generation == session.generation
    }

    fn e2ee_generation(&self, session: &E2eeSession) -> Result<(), E2eeCallError> {
        if self.e2ee_generation_matches(session) {
            Ok(())
        } else {
            Err(E2eeCallError::SessionChanged)
        }
    }

    /// A client for this session, built under one lock after checking that the session is still
    /// the same one and still belongs to the same account and session id.
    fn e2ee_snapshot(&self, session: &E2eeSession) -> Result<(Arc<Client>, Seen), E2eeCallError> {
        let state = self.inner.lock();
        if state.generation != session.generation {
            return Err(E2eeCallError::NotSent);
        }
        let url = state.server_url.as_deref().ok_or(E2eeCallError::NotSent)?;
        if server_address(url) != session.address {
            return Err(E2eeCallError::NotSent);
        }
        let token = state.access.as_ref().ok_or(E2eeCallError::NotSent)?;
        let (user, sid) = jwt_identity(&token.0).ok_or(E2eeCallError::NotSent)?;
        if user != session.user || sid != session.session {
            return Err(E2eeCallError::NotSent);
        }
        let client = self
            .inner
            .build_with(url, Some(token), self.inner.timeouts)
            .ok_or(E2eeCallError::Failed {
                status: None,
                code: None,
                retry_after_ms: None,
            })?;
        Ok((client, state.seen()))
    }

    /// One device call for `session`: check before sending, check when the answer arrives, and
    /// refresh once after a 401 before retrying.
    async fn e2ee_call<T, F, Fut>(&self, session: &E2eeSession, call: F) -> Result<T, E2eeCallError>
    where
        F: Fn(Arc<Client>) -> Fut,
        Fut: Future<Output = Result<ResponseValue<T>, Error<()>>>,
    {
        let (client, seen) = self.e2ee_snapshot(session)?;
        let first = call(client).await;
        self.e2ee_generation(session)?;
        let error = match first {
            Ok(value) => return Ok(value.into_inner()),
            Err(error) => convert(error).await,
        };
        self.e2ee_generation(session)?;
        if !is_unauthenticated(&error) {
            return Err(call_error(error));
        }
        {
            let state = self.inner.lock();
            if state.generation != session.generation {
                return Err(E2eeCallError::SessionChanged);
            }
            if state.refresh.is_none() {
                return Err(call_error(error));
            }
        }
        let refreshed = self.refresh_shared(seen, None).await;
        self.e2ee_generation(session)?;
        if let Err(error) = refreshed {
            return Err(call_error(error));
        }
        // Something went out already, so a refusal from here on is not "not sent".
        let (client, _) = self.e2ee_snapshot(session).map_err(|error| match error {
            E2eeCallError::NotSent => E2eeCallError::SessionChanged,
            other => other,
        })?;
        let second = call(client).await;
        self.e2ee_generation(session)?;
        match second {
            Ok(value) => Ok(value.into_inner()),
            Err(error) => {
                let error = convert(error).await;
                self.e2ee_generation(session)?;
                Err(call_error(error))
            }
        }
    }
}

#[async_trait]
impl E2eeBackend for HttpBackend {
    fn e2ee_address(&self) -> Option<String> {
        Some(server_address(self.inner.lock().server_url.as_deref()?))
    }

    fn e2ee_session(&self) -> Option<E2eeSession> {
        let state = self.inner.lock();
        let token = state.access.as_ref()?;
        let (user, session) = jwt_identity(&token.0)?;
        let address = server_address(state.server_url.as_deref()?);
        Some(E2eeSession {
            address,
            user,
            session,
            generation: state.generation,
        })
    }

    async fn e2ee_controller_get_me(
        &self,
        session: &E2eeSession,
    ) -> Result<wire::EeMeResponseDto, E2eeCallError> {
        self.e2ee_call(session, |c| async move { c.e2ee_controller_get_me().await })
            .await
    }

    async fn e2ee_controller_register_device(
        &self,
        session: &E2eeSession,
        body: wire::RegisterEeDeviceDto,
    ) -> Result<wire::EeDeviceDto, E2eeCallError> {
        let body = &body;
        self.e2ee_call(session, |c| async move {
            c.e2ee_controller_register_device(body).await
        })
        .await
    }

    async fn e2ee_controller_get_lists(
        &self,
        session: &E2eeSession,
        user_ids: Option<Vec<uuid::Uuid>>,
    ) -> Result<Vec<wire::EeDeviceListDto>, E2eeCallError> {
        let user_ids = user_ids.as_ref();
        self.e2ee_call(session, |c| async move {
            c.e2ee_controller_get_lists(user_ids).await
        })
        .await
    }

    async fn e2ee_controller_create_list(
        &self,
        session: &E2eeSession,
        body: wire::CreateEeListDto,
    ) -> Result<wire::EeListHeadDto, E2eeCallError> {
        let body = &body;
        self.e2ee_call(session, |c| async move {
            c.e2ee_controller_create_list(body).await
        })
        .await
    }

    async fn e2ee_controller_add_entries(
        &self,
        session: &E2eeSession,
        user_id: String,
        body: wire::AddEeListEntriesDto,
    ) -> Result<wire::EeListHeadDto, E2eeCallError> {
        let (user_id, body) = (user_id.as_str(), &body);
        self.e2ee_call(session, |c| async move {
            c.e2ee_controller_add_entries(user_id, body).await
        })
        .await
    }

    async fn e2ee_keys_controller_put_handover(
        &self,
        session: &E2eeSession,
        device_id: String,
        body: wire::PutEeHandoverDto,
    ) -> Result<wire::EeHandoverDto, E2eeCallError> {
        let (device_id, body) = (device_id.as_str(), &body);
        self.e2ee_call(session, |c| async move {
            c.e2ee_keys_controller_put_handover(device_id, body).await
        })
        .await
    }

    async fn e2ee_keys_controller_get_handover(
        &self,
        session: &E2eeSession,
        device_id: String,
    ) -> Result<wire::EeHandoverDto, E2eeCallError> {
        let device_id = device_id.as_str();
        self.e2ee_call(session, |c| async move {
            c.e2ee_keys_controller_get_handover(device_id).await
        })
        .await
    }

    async fn e2ee_missing_keys(
        &self,
        session: &E2eeSession,
        device: String,
        before: Option<String>,
        limit: Option<NonZeroU64>,
    ) -> Result<Vec<wire::EeKeyHeaderDto>, E2eeCallError> {
        let (device, before) = (device.as_str(), before.as_deref());
        self.e2ee_call(session, |c| async move {
            c.e2ee_keys_controller_get_missing_keys(before, device, limit)
                .await
        })
        .await
    }

    async fn e2ee_keys(
        &self,
        session: &E2eeSession,
        refs: Vec<String>,
    ) -> Result<Vec<wire::EeKeyDto>, E2eeCallError> {
        let refs = &refs;
        self.e2ee_call(session, |c| async move {
            c.e2ee_keys_controller_get_keys(refs).await
        })
        .await
    }

    async fn e2ee_post_seals(
        &self,
        session: &E2eeSession,
        device: String,
        seals: Vec<wire::EeKeyRefSealDto>,
    ) -> Result<Vec<wire::EeKeySealResultDto>, E2eeCallError> {
        let body = &wire::PostEeKeySealsDto { device, seals };
        self.e2ee_call(session, |c| async move {
            c.e2ee_keys_controller_post_seals(body).await
        })
        .await
    }

    async fn e2ee_records(
        &self,
        session: &E2eeSession,
        chat: String,
    ) -> Result<wire::DmEncryptionDto, E2eeCallError> {
        let chat = chat.as_str();
        self.e2ee_call(session, |c| async move {
            c.e2ee_records_controller_get_records(chat).await
        })
        .await
    }

    async fn e2ee_post_records(
        &self,
        session: &E2eeSession,
        chat: String,
        records: Vec<String>,
    ) -> Result<wire::DmEncryptionDto, E2eeCallError> {
        // A record longer than the API takes is refused here, as the server would.
        let records = records
            .iter()
            .map(|record| record.parse())
            .collect::<Result<_, _>>()
            .map_err(|_| E2eeCallError::Failed {
                status: Some(400),
                code: None,
                retry_after_ms: None,
            })?;
        let (chat, body) = (chat.as_str(), &wire::PostDmEncryptionDto { records });
        self.e2ee_call(session, |c| async move {
            c.e2ee_records_controller_post_records(chat, body).await
        })
        .await
    }

    async fn e2ee_post_key(
        &self,
        session: &E2eeSession,
        body: wire::PostEeKeyDto,
    ) -> Result<wire::EeKeyStoredDto, E2eeCallError> {
        let body = &body;
        self.e2ee_call(session, |c| async move {
            c.e2ee_keys_controller_post_keys(body).await
        })
        .await
    }

    async fn e2ee_delete_seal(
        &self,
        session: &E2eeSession,
        key_ref: String,
        device: String,
    ) -> Result<(), E2eeCallError> {
        let (key_ref, device) = (key_ref.as_str(), device.as_str());
        self.e2ee_call(session, |c| async move {
            c.e2ee_keys_controller_delete_seal(key_ref, Some(device))
                .await
        })
        .await
    }

    async fn e2ee_post_message(
        &self,
        session: &E2eeSession,
        body: wire::CreateMessageDto,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        let body = &body;
        self.e2ee_call(session, |c| async move {
            c.messages_controller_create_direct_message(body).await
        })
        .await
    }

    async fn e2ee_edit_message(
        &self,
        session: &E2eeSession,
        id: String,
        body: wire::UpdateMessageDto,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        let (id, body) = (id.as_str(), &body);
        self.e2ee_call(session, |c| async move {
            c.messages_controller_update(id, body).await
        })
        .await
    }

    async fn e2ee_message(
        &self,
        session: &E2eeSession,
        id: String,
    ) -> Result<wire::MessageDto, E2eeCallError> {
        let id = id.as_str();
        self.e2ee_call(session, |c| async move {
            c.messages_controller_find_one(id).await
        })
        .await
    }

    async fn e2ee_sessions(
        &self,
        session: &E2eeSession,
    ) -> Result<Vec<wire::SessionInfoDto>, E2eeCallError> {
        self.e2ee_call(session, |c| async move {
            c.auth_controller_get_sessions().await
        })
        .await
    }

    async fn e2ee_end_session(
        &self,
        session: &E2eeSession,
        session_id: String,
    ) -> Result<wire::RevokeSessionResponseDto, E2eeCallError> {
        let session_id = session_id.as_str();
        self.e2ee_call(session, |c| async move {
            c.auth_controller_revoke_session(session_id).await
        })
        .await
    }
}

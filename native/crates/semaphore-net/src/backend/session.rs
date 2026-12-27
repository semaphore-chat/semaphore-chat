//! [`HttpBackend`] for [`SessionBackend`].

use async_trait::async_trait;
use semaphore_api::{Client, ResponseValue};
use semaphore_core::backend::{BackendResult, SessionBackend, SessionStorage};
use semaphore_core::compat::{older_server_name, server_is_too_old, server_too_old_error};
use semaphore_core::model::ServerInfo;
use semaphore_wire::types as wire;

use super::*;

#[async_trait]
impl SessionBackend for HttpBackend {
    fn set_server_url(&self, server_url: String) {
        let url = server_url.trim_end_matches('/').to_owned();
        if self.inner.lock().server_url.as_deref() == Some(url.as_str()) {
            return;
        }
        // One server's backend: it goes nowhere, rather than send what was meant for another
        // server to its own.
        if self
            .inner
            .pin
            .as_ref()
            .is_some_and(|pin| *pin != server_address(&url))
        {
            log::error!("refused to point a server's backend at another address");
            let mut state = self.inner.lock();
            state.next_generation();
            state.server_url = None;
            state.anon = None;
            state.authed = None;
            state.access = None;
            state.refresh = None;
            return;
        }
        let anon = self.inner.build(&url, None);
        let mut state = self.inner.lock();
        if state.server_url.as_deref() == Some(url.as_str()) {
            return;
        }
        // Tokens belong to one server. Its stored refresh token stays, under its own key.
        state.next_generation();
        state.access = None;
        // The session stored at the last run, if it was this server's.
        state.refresh = {
            let mut stored = self
                .inner
                .stored
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match stored.take() {
                Some((stored_url, token)) if stored_url == url => Some(token),
                other => {
                    *stored = other;
                    None
                }
            }
        };
        state.authed = anon.clone();
        state.anon = anon;
        state.server_url = Some(url);
    }

    fn has_stored_session(&self) -> bool {
        self.inner.lock().refresh.is_some()
    }

    fn session_storage(&self) -> SessionStorage {
        self.inner.storage.get()
    }

    async fn reread_session(&self, server_url: String) -> SessionStorage {
        let url = server_url.trim_end_matches('/').to_owned();
        if self
            .inner
            .pin
            .as_ref()
            .is_some_and(|pin| *pin != server_address(&url))
            || self.inner.lock().retired
        {
            return self.session_storage();
        }
        let generation = {
            let state = self.inner.lock();
            // There is a session: nothing to read.
            if state.server_url.as_deref() == Some(url.as_str()) && state.refresh.is_some() {
                return self.session_storage();
            }
            state.generation
        };
        let (answer, read) = oneshot::channel();
        let key = secret_key(&url);
        let address = server_address(&url);
        self.inner.store(StoreOp::Load {
            address,
            key,
            answer,
        });
        let Ok(Ok(read)) = timeout(self.inner.timeouts.store_wait, read).await else {
            log::warn!("the secret store is locked or slow; the session was not read");
            return SessionStorage::Unavailable;
        };
        let Ok(token) = read else {
            return SessionStorage::Unavailable;
        };
        if let Some(token) = token {
            let mut state = self.inner.lock();
            // Else a sign-in, a sign-out or a server change came between: what was read is dropped.
            if state.generation == generation {
                if state.server_url.as_deref() != Some(url.as_str()) {
                    *lock(&self.inner.stored) = Some((url, token));
                } else if state.refresh.is_none() {
                    state.refresh = Some(token);
                }
            }
        }
        SessionStorage::Stored
    }

    /// A client of its own, built for this one call: it carries the user agent and the timeouts of
    /// every request and nothing else, and it shares no state with the session, so the server in
    /// use, the tokens and the generation are untouched.
    async fn probe_other(&self, server_url: String) -> BackendResult<ServerInfo> {
        let url = server_url.trim_end_matches('/').to_owned();
        let client = self
            .inner
            .build(&url, None)
            .ok_or_else(|| failure("cannot build the HTTP client"))?;
        let settings = public_settings(&client).await?;
        if server_is_too_old(settings.api_level, role_styles(&client)).await {
            return Err(server_too_old_error(settings.name));
        }
        // As `Core::probe`: a server that can't say is set up as far as this client can tell.
        let needs_setup = match client.onboarding_controller_get_status().await {
            Ok(status) => status.into_inner().needs_setup,
            Err(error) => {
                log::info!("the other server's setup status: {}", convert(error).await);
                false
            }
        };
        Ok(ServerInfo::from_settings(url, &settings, needs_setup))
    }

    async fn auth_controller_login(
        &self,
        body: wire::LoginRequestDto,
    ) -> BackendResult<wire::LoginResponseDto> {
        let (client, url, generation, sign_in) = self.login_client()?;
        let device_id = self
            .inner
            .device_id(url.as_deref().unwrap_or_default())
            .await;
        let response = match client
            .auth_controller_login(
                self.inner.client_type(),
                Some(&device_id),
                self.inner.device_name().as_ref(),
                &body,
            )
            .await
        {
            Ok(response) => response.into_inner(),
            Err(error) => return Err(convert(error).await),
        };
        self.establish(response, url, generation, sign_in, device_id)
            .await
    }

    async fn auth_controller_redeem_desktop_login(
        &self,
        body: wire::DesktopLoginTokenRequestDto,
    ) -> BackendResult<wire::LoginResponseDto> {
        let (client, url, generation, sign_in) = self.login_client()?;
        let device_id = self
            .inner
            .device_id(url.as_deref().unwrap_or_default())
            .await;
        let response = match client
            .auth_controller_redeem_desktop_login(
                self.inner.client_type(),
                Some(&device_id),
                self.inner.device_name().as_ref(),
                &body,
            )
            .await
        {
            Ok(response) => response.into_inner(),
            Err(error) => return Err(convert(error).await),
        };
        self.establish(response, url, generation, sign_in, device_id)
            .await
    }

    fn abandon_sign_in(&self) {
        let (dropped, stored) = {
            let mut state = self.inner.lock();
            let old = state.sign_in;
            state.sign_in += 1;
            if state.established_by == Some(old) {
                let url = state.server_url.clone();
                let access = state.access.clone();
                let refresh = state.refresh.clone();
                state.next_generation();
                let stored = self.inner.forget_tokens(&mut state);
                (Some((url, access, refresh)), stored)
            } else {
                (None, None)
            }
        };
        if let Some((url, Some(access), refresh)) = dropped {
            self.inner.log_out_dropped(url, access, refresh);
        }
        drop(stored);
    }

    async fn auth_controller_refresh(
        &self,
        body: wire::RefreshRequestDto,
    ) -> BackendResult<wire::LoginResponseDto> {
        let seen = self.inner.lock().seen();
        let explicit = body.refresh_token.filter(|token| !token.is_empty());
        let access = self.refresh_shared(seen, explicit).await?;
        Ok(wire::LoginResponseDto {
            access_token: access.0,
            refresh_token: None,
        })
    }

    async fn auth_controller_logout(
        &self,
        body: wire::LogoutRequestDto,
    ) -> BackendResult<wire::LogoutResponseDto> {
        let explicit = body.refresh_token.filter(|token| !token.is_empty());
        tokio::spawn(self.inner.clone().logout(explicit))
            .await
            .unwrap_or_else(|_| Err(failure("the sign-out was interrupted")))
    }

    async fn device_link_controller_start(
        &self,
        body: wire::StartDeviceLinkRequestDto,
    ) -> BackendResult<wire::StartDeviceLinkResponseDto> {
        let body = &body;
        rpc!(self, c => c.device_link_controller_start(body))
    }

    async fn device_link_controller_status(
        &self,
        id: String,
    ) -> BackendResult<wire::DeviceLinkResponseDto> {
        let id = id.as_str();
        rpc!(self, c => c.device_link_controller_status(id))
    }

    async fn device_link_controller_approve(&self, id: String) -> BackendResult<()> {
        let id = id.as_str();
        // No `approvalNote` yet.
        let body = wire::ApproveDeviceLinkRequestDto::default();
        let body = &body;
        rpc!(self, c => c.device_link_controller_approve(id, body))
    }

    async fn device_link_controller_refuse(&self, id: String) -> BackendResult<()> {
        let id = id.as_str();
        rpc!(self, c => c.device_link_controller_refuse(id))
    }

    /// Introduces itself as the sign-in that follows it does (`auth_controller_login`).
    async fn device_link_controller_claim(
        &self,
        body: wire::ClaimDeviceLinkRequestDto,
    ) -> BackendResult<wire::ClaimDeviceLinkResponseDto> {
        let (client, url, _) = self.anon_client()?;
        let device_id = self
            .inner
            .device_id(url.as_deref().unwrap_or_default())
            .await;
        match client
            .device_link_controller_claim(
                self.inner.client_type(),
                Some(&device_id),
                self.inner.device_name().as_ref(),
                &body,
            )
            .await
        {
            Ok(response) => Ok(response.into_inner()),
            Err(error) => Err(convert(error).await),
        }
    }

    async fn device_link_controller_poll(
        &self,
        body: wire::PollDeviceLinkRequestDto,
    ) -> BackendResult<wire::PollDeviceLinkResponseDto> {
        let (client, _, _) = self.anon_client()?;
        match client.device_link_controller_poll(&body).await {
            Ok(response) => Ok(response.into_inner()),
            Err(error) => Err(convert(error).await),
        }
    }

    async fn user_controller_get_profile(&self) -> BackendResult<wire::UserEntity> {
        rpc!(self, c => c.user_controller_get_profile())
    }

    async fn user_controller_get_user_by_id(&self, id: String) -> BackendResult<wire::UserEntity> {
        let id = id.as_str();
        rpc!(self, c => c.user_controller_get_user_by_id(id))
    }

    /// Public, so it goes out without a token: it's how a server is tested before signing in.
    async fn instance_controller_get_public_settings(
        &self,
    ) -> BackendResult<wire::PublicSettingsResponseDto> {
        let client = self
            .inner
            .lock()
            .anon
            .clone()
            .ok_or_else(|| failure("no server URL is set"))?;
        public_settings(&client).await
    }

    async fn role_styles_anonymously(&self, server_url: String) -> BackendResult<()> {
        let (client, current, _) = self.anon_client()?;
        // Changed since the settings were asked: a client of its own for the address asked about.
        let client = if current.as_deref() == Some(server_url.as_str()) {
            client
        } else {
            self.inner
                .build(&server_url, None)
                .ok_or_else(|| failure("cannot build the HTTP client"))?
        };
        role_styles(&client).await
    }
}

/// The public settings; a body only an older server sends is [`server_too_old_error`].
async fn public_settings(client: &Client) -> BackendResult<wire::PublicSettingsResponseDto> {
    match client.instance_controller_get_public_settings().await {
        Ok(response) => Ok(response.into_inner()),
        Err(error) => {
            if let semaphore_api::Error::InvalidResponsePayload(body, _) = &error
                && let Some(name) = older_server_name(body)
            {
                return Err(server_too_old_error(name));
            }
            Err(convert(error).await)
        }
    }
}

/// Any well-formed id: a client with no token is refused before it is looked at.
async fn role_styles(client: &Client) -> BackendResult<()> {
    match client
        .roles_controller_get_role_styles("00000000-0000-0000-0000-000000000000")
        .await
    {
        Ok(_) => Ok(()),
        Err(error) => Err(convert(error).await),
    }
}

impl HttpBackend {
    /// The client for calls made before there's a session, with what a sign-in checks it against.
    pub(super) fn anon_client(&self) -> BackendResult<(Arc<Client>, Option<String>, u64)> {
        let state = self.inner.lock();
        let client = state
            .anon
            .clone()
            .ok_or_else(|| failure("no server URL is set"))?;
        Ok((client, state.server_url.clone(), state.generation))
    }

    /// A client for a login or browser redeem, with the number this attempt takes at its start.
    fn login_client(&self) -> BackendResult<(Arc<Client>, Option<String>, u64, u64)> {
        let mut state = self.inner.lock();
        if state.retired {
            return Err(session_changed());
        }
        let client = state
            .anon
            .clone()
            .ok_or_else(|| failure("no server URL is set"))?;
        state.sign_in += 1;
        Ok((
            client,
            state.server_url.clone(),
            state.generation,
            state.sign_in,
        ))
    }

    /// A sign-in's tokens become the session: login and sign in with browser share this. Only the
    /// access token goes back to core.
    async fn establish(
        &self,
        response: wire::LoginResponseDto,
        url: Option<String>,
        generation: u64,
        sign_in: u64,
        device_id: uuid::Uuid,
    ) -> BackendResult<wire::LoginResponseDto> {
        let access = Token(response.access_token);
        let refresh = response.refresh_token.map(Token);
        let authed = url
            .as_deref()
            .and_then(|url| self.inner.build(url, Some(&access)));
        let stored = {
            let mut state = self.inner.lock();
            // Signed out, moved to another server, or abandoned while this ran: it answers for
            // nothing now, and the login it brought is logged out on the server.
            if state.retired || state.generation != generation || state.sign_in != sign_in {
                drop(state);
                self.inner.log_out_dropped(url.clone(), access, refresh);
                return Err(session_changed());
            }
            // A refresh of the session before this one must not overwrite it.
            state.next_generation();
            state.authed = authed;
            state.access = Some(access.clone());
            state.established_by = Some(sign_in);
            let op = url.as_deref().map(|url| {
                let key = secret_key(url);
                match &refresh {
                    Some(refresh) => {
                        self.inner.keep_device_id(url, device_id);
                        StoreOp::Save {
                            key,
                            value: refresh.0.clone(),
                        }
                    }
                    // What's stored belongs to a session this client no longer holds.
                    None => {
                        log::warn!(
                            "the server sent no refresh token; the session cannot be renewed"
                        );
                        StoreOp::Delete { key }
                    }
                }
            });
            state.refresh = refresh;
            op.and_then(|op| self.inner.store(op))
        };
        self.inner.stored(stored).await;
        Ok(wire::LoginResponseDto {
            access_token: access.0,
            refresh_token: None,
        })
    }
}

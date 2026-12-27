//! [`HttpBackend`] for [`VoiceBackend`].

use async_trait::async_trait;
use semaphore_api::{Client, ResponseValue};
use semaphore_core::backend::{BackendResult, VoiceBackend};
use semaphore_wire::types as wire;

use super::*;

#[async_trait]
impl VoiceBackend for HttpBackend {
    async fn livekit_controller_get_connection_info(
        &self,
    ) -> BackendResult<wire::ConnectionInfoResponseDto> {
        rpc!(self, c => c.livekit_controller_get_connection_info())
    }

    async fn livekit_controller_generate_token(
        &self,
        body: wire::CreateTokenDto,
    ) -> BackendResult<wire::TokenResponseDto> {
        let body = &body;
        rpc!(self, c => c.livekit_controller_generate_token(body))
    }

    async fn voice_presence_controller_get_channel_presence(
        &self,
        channel_id: String,
    ) -> BackendResult<wire::ChannelVoicePresenceResponseDto> {
        let channel_id = channel_id.as_str();
        rpc!(self, c => c.voice_presence_controller_get_channel_presence(channel_id))
    }

    async fn voice_presence_controller_join_presence(
        &self,
        channel_id: String,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        let channel_id = channel_id.as_str();
        rpc!(self, c => c.voice_presence_controller_join_presence(channel_id))
    }

    async fn voice_presence_controller_refresh_presence(
        &self,
        channel_id: String,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        let channel_id = channel_id.as_str();
        rpc!(self, c => c.voice_presence_controller_refresh_presence(channel_id))
    }

    async fn voice_presence_controller_leave_presence(
        &self,
        channel_id: String,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        let channel_id = channel_id.as_str();
        rpc!(self, c => c.voice_presence_controller_leave_presence(channel_id))
    }

    async fn voice_presence_controller_update_deafen_state(
        &self,
        channel_id: String,
        body: wire::UpdateDeafenStateDto,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        let channel_id = channel_id.as_str();
        let body = &body;
        rpc!(self, c => c.voice_presence_controller_update_deafen_state(channel_id, body))
    }

    async fn voice_presence_controller_update_replay_voices(
        &self,
        channel_id: String,
        body: wire::UpdateReplayVoicesDto,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        let channel_id = channel_id.as_str();
        let body = &body;
        rpc!(self, c => c.voice_presence_controller_update_replay_voices(channel_id, body))
    }

    async fn dm_voice_presence_controller_update_dm_replay_voices(
        &self,
        dm_group_id: String,
        body: wire::UpdateReplayVoicesDto,
    ) -> BackendResult<wire::RefreshDmPresenceResponseDto> {
        let dm_group_id = dm_group_id.as_str();
        let body = &body;
        rpc!(self, c => c.dm_voice_presence_controller_update_dm_replay_voices(dm_group_id, body))
    }

    async fn livekit_controller_generate_dm_token(
        &self,
        body: wire::CreateTokenDto,
    ) -> BackendResult<wire::TokenResponseDto> {
        let body = &body;
        rpc!(self, c => c.livekit_controller_generate_dm_token(body))
    }

    async fn dm_voice_presence_controller_get_dm_presence(
        &self,
        dm_group_id: String,
    ) -> BackendResult<wire::DmVoicePresenceResponseDto> {
        let dm_group_id = dm_group_id.as_str();
        rpc!(self, c => c.dm_voice_presence_controller_get_dm_presence(dm_group_id))
    }

    async fn dm_voice_presence_controller_refresh_dm_presence(
        &self,
        dm_group_id: String,
    ) -> BackendResult<wire::RefreshDmPresenceResponseDto> {
        let dm_group_id = dm_group_id.as_str();
        rpc!(self, c => c.dm_voice_presence_controller_refresh_dm_presence(dm_group_id))
    }

    async fn dm_voice_presence_controller_decline_dm_voice_call(
        &self,
        dm_group_id: String,
    ) -> BackendResult<wire::DeclineDmVoiceCallResponseDto> {
        let dm_group_id = dm_group_id.as_str();
        rpc!(self, c => c.dm_voice_presence_controller_decline_dm_voice_call(dm_group_id))
    }

    async fn dm_voice_presence_controller_update_dm_deafen_state(
        &self,
        dm_group_id: String,
        body: wire::UpdateDeafenStateDto,
    ) -> BackendResult<wire::RefreshDmPresenceResponseDto> {
        let dm_group_id = dm_group_id.as_str();
        let body = &body;
        rpc!(self, c => c.dm_voice_presence_controller_update_dm_deafen_state(dm_group_id, body))
    }

    async fn voice_diagnostics_controller_report_join_failure(
        &self,
        body: wire::ReportJoinFailureDto,
    ) -> BackendResult<()> {
        let body = &body;
        rpc!(self, c => c.voice_diagnostics_controller_report_join_failure(body))
    }

    async fn livekit_controller_mute_participant(
        &self,
        channel_id: String,
        body: wire::MuteParticipantDto,
    ) -> BackendResult<wire::SuccessResponseDto> {
        // The backend answers 201 (a Nest `@Post` with no `@HttpCode`), but the spec says 200
        // (`@ApiOkResponse`), and the generated client refuses any status the spec doesn't name.
        // So this one is sent by hand and takes any 2xx.
        let path = format!("/api/livekit/channels/{channel_id}/mute-participant");
        let (path, body) = (
            path.as_str(),
            serde_json::to_value(&body).unwrap_or_default(),
        );
        let body = &body;
        rpc!(self, c => async move {
            let response =
                super::notify::raw(&c, reqwest::Method::POST, path, Some(body)).await?;
            ResponseValue::from_response(response).await
        })
    }

    async fn livekit_controller_remove_participant(
        &self,
        channel_id: String,
        body: wire::RemoveParticipantDto,
    ) -> BackendResult<wire::SuccessResponseDto> {
        // Unlike mute, the backend answers 200 here (`@HttpCode(HttpStatus.OK)`), as the spec says.
        let channel_id = channel_id.as_str();
        let body = &body;
        rpc!(self, c => c.livekit_controller_remove_participant(channel_id, body))
    }
}

/// Declines a ringing DM call with the decline token its ring push carried
/// (`POST /api/voice-presence/push/decline`). Needs no session: the token is the authorization,
/// scoped by the server to this user and this one call for 60 s. For a device whose app was not
/// running when the ring came, so the Decline button works without starting a core or signing in.
/// The token is never logged.
pub async fn decline_pushed_call(
    server_url: &str,
    token: &str,
    user_agent: &str,
) -> BackendResult<()> {
    let token = wire::PushDeclineDmCallDtoToken::try_from(token)
        .map_err(|_| failure("the decline token is not one the server accepts"))?;
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(user_agent) {
        headers.insert(USER_AGENT, value);
    }
    let http = http_client_with_timeouts(headers, Timeouts::default())
        .map_err(|error| failure(&format!("cannot build the HTTP client: {error}")))?;
    let client = Client::new_with_client(server_url.trim_end_matches('/'), http);
    match client
        .voice_presence_push_controller_decline_dm_call(&wire::PushDeclineDmCallDto { token })
        .await
    {
        Ok(_) => Ok(()),
        Err(error) => Err(convert(error).await),
    }
}

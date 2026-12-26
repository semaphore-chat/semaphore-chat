//! [`HttpBackend`] for [`ReplayBackend`]: the replay buffer, its snapshot preview, captures and
//! clips.

use async_trait::async_trait;
use semaphore_api::{Client, ResponseValue};
use semaphore_core::backend::{BackendResult, ReplayBackend};
use semaphore_core::model::ReplayDownload;
use semaphore_wire::types as wire;

use super::*;

impl HttpBackend {
    /// Bytes `start..=end` of preview snapshot `snapshot_id` (`GET
    /// /api/livekit/replay/preview/snapshot/{id}` with `Range`), for the player's range reader,
    /// as [`HttpBackend::file_range`] reads a file: bearer token, retried once after a refresh.
    pub async fn snapshot_range(
        &self,
        snapshot_id: &str,
        start: u64,
        end: u64,
    ) -> BackendResult<semaphore_api::FileRange> {
        rpc!(self, c => c.livekit_controller_get_preview_snapshot_range(snapshot_id, start, end))
    }
}

#[async_trait]
impl ReplayBackend for HttpBackend {
    async fn livekit_controller_start_replay_buffer(
        &self,
        body: wire::StartReplayBufferDto,
    ) -> BackendResult<wire::StartReplayResponseDto> {
        let body = &body;
        rpc!(self, c => c.livekit_controller_start_replay_buffer(body))
    }

    async fn livekit_controller_stop_replay_buffer(
        &self,
    ) -> BackendResult<wire::StopReplayResponseDto> {
        rpc!(self, c => c.livekit_controller_stop_replay_buffer())
    }

    async fn livekit_controller_get_session_info(
        &self,
    ) -> BackendResult<wire::SessionInfoResponseDto> {
        rpc!(self, c => c.livekit_controller_get_session_info())
    }

    async fn livekit_controller_stream_replay_to(
        &self,
        duration_minutes: Option<semaphore_wire::enums::ReplayDurationMinutes>,
        end_seconds: Option<std::num::NonZeroU64>,
        start_seconds: Option<u64>,
        snapshot_id: Option<uuid::Uuid>,
        writer: std::sync::Arc<dyn semaphore_core::backend::FileWriter>,
    ) -> Result<Option<String>, semaphore_core::backend::FileDownloadError> {
        let mut query = Vec::new();
        if let Some(minutes) = duration_minutes {
            query.push(format!("durationMinutes={}", minutes.as_str()));
        }
        if let Some(end) = end_seconds {
            query.push(format!("endSeconds={end}"));
        }
        if let Some(snapshot_id) = snapshot_id {
            query.push(format!("snapshotId={snapshot_id}"));
        }
        if let Some(start) = start_seconds {
            query.push(format!("startSeconds={start}"));
        }
        let path = format!("/api/livekit/replay/stream?{}", query.join("&"));
        self.stream_path(path, writer, false).await
    }

    async fn livekit_controller_stream_replay(
        &self,
        duration_minutes: Option<semaphore_wire::enums::ReplayDurationMinutes>,
        end_seconds: Option<std::num::NonZeroU64>,
        start_seconds: Option<u64>,
        snapshot_id: Option<uuid::Uuid>,
    ) -> BackendResult<ReplayDownload> {
        // The response's type is read before the body is consumed.
        let response = self
            .call(|client| {
                let duration_minutes = duration_minutes.clone();
                async move {
                    client
                        .livekit_controller_stream_replay(
                            duration_minutes.as_ref(),
                            end_seconds,
                            snapshot_id.as_ref(),
                            start_seconds,
                        )
                        .await
                }
            })
            .await?;
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = bytes(response.into_inner()).await?;
        Ok(ReplayDownload {
            bytes,
            content_type,
        })
    }

    async fn livekit_controller_capture_replay(
        &self,
        body: wire::CaptureReplayDto,
    ) -> BackendResult<wire::CaptureReplayResponseDto> {
        let body = &body;
        // The older route answers once the clip is made, which outlasts the usual read deadline.
        self.call_long(|c| async move { c.livekit_controller_capture_replay(body).await })
            .await
            .map(ResponseValue::into_inner)
    }

    async fn livekit_controller_create_preview_snapshot(
        &self,
    ) -> BackendResult<wire::ReplaySnapshotResponseDto> {
        // The server copies the whole buffer before it answers, which outlasts the usual read
        // deadline.
        self.call_snapshot(|c| async move { c.livekit_controller_create_preview_snapshot().await })
            .await
            .map(ResponseValue::into_inner)
    }

    async fn livekit_controller_capture_replay_async(
        &self,
        body: wire::CaptureReplayDto,
    ) -> BackendResult<wire::CaptureReplayJobResponseDto> {
        let body = &body;
        rpc!(self, c => c.livekit_controller_capture_replay_async(body))
    }

    async fn livekit_controller_get_my_clips(&self) -> BackendResult<Vec<wire::ClipResponseDto>> {
        rpc!(self, c => c.livekit_controller_get_my_clips())
    }

    async fn livekit_controller_get_user_public_clips(
        &self,
        user_id: String,
    ) -> BackendResult<Vec<wire::ClipResponseDto>> {
        let user_id = user_id.as_str();
        rpc!(self, c => c.livekit_controller_get_user_public_clips(user_id))
    }

    async fn livekit_controller_update_clip(
        &self,
        clip_id: String,
        body: wire::UpdateClipDto,
    ) -> BackendResult<wire::ClipResponseDto> {
        let (clip_id, body) = (clip_id.as_str(), &body);
        rpc!(self, c => c.livekit_controller_update_clip(clip_id, body))
    }

    async fn livekit_controller_delete_clip(
        &self,
        clip_id: String,
    ) -> BackendResult<wire::SuccessResponseDto> {
        let clip_id = clip_id.as_str();
        rpc!(self, c => c.livekit_controller_delete_clip(clip_id))
    }

    async fn livekit_controller_register_clip(
        &self,
        body: wire::RegisterClipDto,
    ) -> BackendResult<wire::RegisterClipResponseDto> {
        let body = &body;
        // The server copies and checks the file before it answers, which outlasts the usual
        // read deadline.
        self.call_long(|c| async move { c.livekit_controller_register_clip(body).await })
            .await
            .map(ResponseValue::into_inner)
    }

    async fn livekit_controller_share_clip(
        &self,
        clip_id: String,
        body: wire::ShareClipDto,
    ) -> BackendResult<wire::ShareClipResponseDto> {
        let (clip_id, body) = (clip_id.as_str(), &body);
        rpc!(self, c => c.livekit_controller_share_clip(clip_id, body))
    }
}

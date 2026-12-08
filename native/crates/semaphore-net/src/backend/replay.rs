//! [`HttpBackend`] for [`ReplayBackend`]: the replay buffer, its preview, captures and clips.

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

    async fn livekit_controller_get_preview_playlist(&self) -> BackendResult<String> {
        let playlist = bytes(rpc!(self, c => c.livekit_controller_get_preview_playlist())?).await?;
        String::from_utf8(playlist).map_err(|_| failure("the replay playlist isn't text"))
    }

    async fn livekit_controller_get_preview_segment(
        &self,
        segment_file: String,
    ) -> BackendResult<Vec<u8>> {
        let segment_file = segment_file.as_str();
        bytes(rpc!(self, c => c.livekit_controller_get_preview_segment(segment_file))?).await
    }

    async fn livekit_controller_stream_replay(
        &self,
        duration_minutes: Option<semaphore_wire::enums::ReplayDurationMinutes>,
        end_seconds: Option<std::num::NonZeroU64>,
        start_seconds: Option<u64>,
    ) -> BackendResult<ReplayDownload> {
        // The headers name the container (MP4 for an H.264 share, WebM for VP8), so they are read
        // before the body is consumed.
        let response = self
            .call(|client| {
                let duration_minutes = duration_minutes.clone();
                async move {
                    client
                        .livekit_controller_stream_replay(
                            duration_minutes.as_ref(),
                            end_seconds,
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
        rpc!(self, c => c.livekit_controller_capture_replay(body))
    }

    async fn livekit_controller_create_preview_snapshot(
        &self,
    ) -> BackendResult<wire::ReplaySnapshotResponseDto> {
        rpc!(self, c => c.livekit_controller_create_preview_snapshot())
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

    async fn livekit_controller_share_clip(
        &self,
        clip_id: String,
        body: wire::ShareClipDto,
    ) -> BackendResult<wire::ShareClipResponseDto> {
        let (clip_id, body) = (clip_id.as_str(), &body);
        rpc!(self, c => c.livekit_controller_share_clip(clip_id, body))
    }
}

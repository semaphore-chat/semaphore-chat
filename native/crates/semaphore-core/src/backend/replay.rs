//! The replay buffer and the clip library. Unit W4-core.

use async_trait::async_trait;
use semaphore_wire::types as wire;
use std::sync::Arc;

use super::files::{FileDownloadError, FileWriter};
use super::{BackendResult, unsupported};
use crate::model::ReplayDownload;

/// Part of [`Backend`](super::Backend). Defaults until a backend has them.
#[async_trait]
pub trait ReplayBackend: Send + Sync {
    /// `POST /api/livekit/clips`: makes a clip of an uploaded MP4 and posts it if asked. Asking
    /// again for the same file gives the same clip and the same message.
    async fn livekit_controller_register_clip(
        &self,
        _body: wire::RegisterClipDto,
    ) -> BackendResult<wire::RegisterClipResponseDto> {
        Err(unsupported("saving a clip made here"))
    }

    async fn livekit_controller_start_replay_buffer(
        &self,
        _body: wire::StartReplayBufferDto,
    ) -> BackendResult<wire::StartReplayResponseDto> {
        Err(unsupported("starting the replay buffer"))
    }
    async fn livekit_controller_stop_replay_buffer(
        &self,
    ) -> BackendResult<wire::StopReplayResponseDto> {
        Err(unsupported("stopping the replay buffer"))
    }
    async fn livekit_controller_get_session_info(
        &self,
    ) -> BackendResult<wire::SessionInfoResponseDto> {
        Err(unsupported("reading the replay buffer"))
    }
    /// The last `duration_minutes` of the buffer or a `start_seconds`/`end_seconds` range
    /// (`GET replay/stream`), kept nowhere on the server: the web's "Download only", as MP4.
    async fn livekit_controller_stream_replay(
        &self,
        _duration_minutes: Option<semaphore_wire::enums::ReplayDurationMinutes>,
        _end_seconds: Option<std::num::NonZeroU64>,
        _start_seconds: Option<u64>,
        _snapshot_id: Option<uuid::Uuid>,
    ) -> BackendResult<ReplayDownload> {
        Err(unsupported("downloading a replay"))
    }

    /// The same clip streamed into `writer` as it arrives, returning the response's
    /// `Content-Type` when the server says.
    async fn livekit_controller_stream_replay_to(
        &self,
        _duration_minutes: Option<semaphore_wire::enums::ReplayDurationMinutes>,
        _end_seconds: Option<std::num::NonZeroU64>,
        _start_seconds: Option<u64>,
        _snapshot_id: Option<uuid::Uuid>,
        _writer: Arc<dyn FileWriter>,
    ) -> Result<Option<String>, FileDownloadError> {
        Err(unsupported("downloading a replay").into())
    }
    async fn livekit_controller_capture_replay(
        &self,
        _body: wire::CaptureReplayDto,
    ) -> BackendResult<wire::CaptureReplayResponseDto> {
        Err(unsupported("capturing a replay"))
    }
    /// A preview snapshot of the buffer (`POST replay/preview/snapshot`): one MP4.
    async fn livekit_controller_create_preview_snapshot(
        &self,
    ) -> BackendResult<wire::ReplaySnapshotResponseDto> {
        Err(unsupported("the replay preview"))
    }
    /// Queue a clip (`POST replay/capture-async`, 202). Its end comes as `replayClipReady` or
    /// `replayClipFailed`.
    async fn livekit_controller_capture_replay_async(
        &self,
        _body: wire::CaptureReplayDto,
    ) -> BackendResult<wire::CaptureReplayJobResponseDto> {
        Err(unsupported("capturing a replay"))
    }
    async fn livekit_controller_get_my_clips(&self) -> BackendResult<Vec<wire::ClipResponseDto>> {
        Err(unsupported("the clip library"))
    }
    async fn livekit_controller_get_user_public_clips(
        &self,
        _user_id: String,
    ) -> BackendResult<Vec<wire::ClipResponseDto>> {
        Err(unsupported("a user's clips"))
    }
    async fn livekit_controller_update_clip(
        &self,
        _clip_id: String,
        _body: wire::UpdateClipDto,
    ) -> BackendResult<wire::ClipResponseDto> {
        Err(unsupported("updating a clip"))
    }
    async fn livekit_controller_delete_clip(
        &self,
        _clip_id: String,
    ) -> BackendResult<wire::SuccessResponseDto> {
        Err(unsupported("deleting a clip"))
    }
    async fn livekit_controller_share_clip(
        &self,
        _clip_id: String,
        _body: wire::ShareClipDto,
    ) -> BackendResult<wire::ShareClipResponseDto> {
        Err(unsupported("sharing a clip"))
    }
}

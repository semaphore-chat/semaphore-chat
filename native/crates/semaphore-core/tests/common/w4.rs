//! [`FakeBackend`] for W4: the replay and soundboard areas, scripted through `FakeBackend::w4` as
//! W3's are (answers decoded into the wire type, errors, gates, the calls made). DM calls, server
//! mute and kick are in `mod.rs`'s `VoiceBackend` and `actions.rs`'s `ModerationBackend`, on the
//! same script.

use super::FakeBackend;
use semaphore_core::backend::{
    BackendResult, FileDownloadError, FileWriteError, FileWriter, ReplayBackend, SoundboardBackend,
};
use semaphore_wire::types as wire;
use serde_json::{Value, json};
use std::sync::Arc;

pub fn sound_json(id: &str, file_id: &str) -> Value {
    json!({
        "id": id, "communityId": "community", "name": format!("{id} name"), "emoji": "🔔",
        "fileId": file_id, "createdBy": null, "createdAt": "2026-11-01T00:00:00Z",
    })
}

pub fn clip_json(id: &str, public: bool) -> Value {
    json!({
        "id": id, "fileId": format!("{id}-file"), "channelId": "chan", "durationSeconds": 60,
        "isPublic": public, "capturedAt": "2026-11-01T00:00:00Z",
        "downloadUrl": format!("/api/file/{id}-file"), "sizeBytes": 1000, "filename": format!("{id}.mp4"),
    })
}

#[async_trait::async_trait]
impl ReplayBackend for FakeBackend {
    async fn livekit_controller_start_replay_buffer(
        &self,
        body: wire::StartReplayBufferDto,
    ) -> BackendResult<wire::StartReplayResponseDto> {
        let audio = body.audio_track_id.unwrap_or_default();
        let identity = body.participant_identity.unwrap_or_default();
        let channel = body.channel_id.to_string();
        self.w4
            .run(
                "replay_start",
                &[&channel, &body.video_track_id, &audio, &identity],
            )
            .await
    }
    async fn livekit_controller_stop_replay_buffer(
        &self,
    ) -> BackendResult<wire::StopReplayResponseDto> {
        self.w4.run("replay_stop", &[]).await
    }
    async fn livekit_controller_get_session_info(
        &self,
    ) -> BackendResult<wire::SessionInfoResponseDto> {
        self.w4.run("session_info", &[]).await
    }
    async fn livekit_controller_stream_replay(
        &self,
        duration_minutes: Option<semaphore_wire::enums::ReplayDurationMinutes>,
        end_seconds: Option<std::num::NonZeroU64>,
        start_seconds: Option<u64>,
        snapshot_id: Option<uuid::Uuid>,
    ) -> BackendResult<semaphore_core::model::ReplayDownload> {
        let minutes = duration_minutes
            .map(|minutes| serde_json::to_string(&minutes).unwrap())
            .unwrap_or_else(|| "none".into());
        // A bare preset keeps the old call shape ("stream 2"); a trim says the whole request:
        // "stream none 10 40" (duration, start, end).
        let call = match (start_seconds, end_seconds) {
            (Some(start), Some(end)) => format!("{minutes} {start} {end}"),
            _ => minutes,
        };
        let call = match snapshot_id {
            Some(id) => format!("{call} {id}"),
            None => call,
        };
        // A bare array is MP4 bytes; an object says its `contentType` too.
        let value: Value = self.w4.run("stream", &[&call]).await?;
        let (bytes, content_type) = match value {
            Value::Array(_) => (serde_json::from_value(value).unwrap(), None),
            Value::Object(mut object) => {
                let content_type = object
                    .remove("contentType")
                    .and_then(|value| value.as_str().map(str::to_owned));
                let bytes = serde_json::from_value(object.remove("bytes").unwrap()).unwrap();
                (bytes, content_type)
            }
            other => panic!("stream answer is bytes or an object: {other}"),
        };
        Ok(semaphore_core::model::ReplayDownload {
            bytes,
            content_type,
        })
    }
    /// The same script as the whole-clip request. A refused one has written part of a clip
    /// first, as a stream cut before its answer has.
    async fn livekit_controller_stream_replay_to(
        &self,
        duration_minutes: Option<semaphore_wire::enums::ReplayDurationMinutes>,
        end_seconds: Option<std::num::NonZeroU64>,
        start_seconds: Option<u64>,
        snapshot_id: Option<uuid::Uuid>,
        writer: Arc<dyn FileWriter>,
    ) -> Result<Option<String>, FileDownloadError> {
        let clip = self
            .livekit_controller_stream_replay(
                duration_minutes,
                end_seconds,
                start_seconds,
                snapshot_id,
            )
            .await;
        match clip {
            Ok(clip) => {
                writer
                    .write(&clip.bytes)
                    .await
                    .map_err(FileDownloadError::Write)?;
                Ok(clip.content_type)
            }
            Err(error) => {
                writer
                    .write(b"half")
                    .await
                    .map_err(FileDownloadError::Write)?;
                Err(error.into())
            }
        }
    }
    async fn livekit_controller_capture_replay(
        &self,
        body: wire::CaptureReplayDto,
    ) -> BackendResult<wire::CaptureReplayResponseDto> {
        let body = serde_json::to_string(&body).unwrap();
        self.w4.run("capture", &[&body]).await
    }
    async fn livekit_controller_create_preview_snapshot(
        &self,
    ) -> BackendResult<wire::ReplaySnapshotResponseDto> {
        self.w4.run("snapshot", &[]).await
    }
    async fn livekit_controller_capture_replay_async(
        &self,
        body: wire::CaptureReplayDto,
    ) -> BackendResult<wire::CaptureReplayJobResponseDto> {
        let body = serde_json::to_string(&body).unwrap();
        self.w4.run("capture_async", &[&body]).await
    }
    async fn livekit_controller_register_clip(
        &self,
        body: wire::RegisterClipDto,
    ) -> BackendResult<wire::RegisterClipResponseDto> {
        let carried = serde_json::to_string(&body).unwrap();
        self.e2ee.sent("register_clip", carried);
        let not_posted = self.clip_not_posted.lock().unwrap().clone();
        let posted = body.target_channel_id.is_some() && not_posted.is_none();
        self.clip_registers.lock().unwrap().push(body.clone());
        super::journal::record(
            "livekit_controller_register_clip",
            &[],
            super::journal::body(&body),
        );
        {
            let mut errors = self.register_errors.lock().unwrap();
            if !errors.is_empty() {
                return Err(errors.remove(0));
            }
        }
        let mut answer = serde_json::json!({
            "id": "clip-made", "fileId": body.file_id, "channelId": body.channel_id,
            "durationSeconds": 3, "isPublic": false, "capturedAt": "2026-09-22T18:00:00.000Z",
            "downloadUrl": "/file/x", "sizeBytes": 4, "filename": "replay.mp4", "name": null,
            "hasThumbnail": false, "hasVoices": body.has_voices,
        });
        if posted {
            answer["messageId"] = "m-clip".into();
        }
        if let Some(reason) = not_posted {
            answer["notPosted"] = reason.into();
        }
        Ok(serde_json::from_value(answer).expect("a clip"))
    }

    async fn livekit_controller_get_my_clips(&self) -> BackendResult<Vec<wire::ClipResponseDto>> {
        self.w4.run("clips", &[]).await
    }
    async fn livekit_controller_get_user_public_clips(
        &self,
        user_id: String,
    ) -> BackendResult<Vec<wire::ClipResponseDto>> {
        self.w4.run("user_clips", &[&user_id]).await
    }
    async fn livekit_controller_update_clip(
        &self,
        clip_id: String,
        body: wire::UpdateClipDto,
    ) -> BackendResult<wire::ClipResponseDto> {
        let public = body
            .is_public
            .map(|public| public.to_string())
            .unwrap_or_default();
        self.w4.run("update_clip", &[&clip_id, &public]).await
    }
    async fn livekit_controller_delete_clip(
        &self,
        clip_id: String,
    ) -> BackendResult<wire::SuccessResponseDto> {
        self.w4.run("delete_clip", &[&clip_id]).await
    }
    async fn livekit_controller_share_clip(
        &self,
        clip_id: String,
        body: wire::ShareClipDto,
    ) -> BackendResult<wire::ShareClipResponseDto> {
        let body = serde_json::to_string(&body).unwrap();
        self.w4.run("share_clip", &[&clip_id, &body]).await
    }
}

#[async_trait::async_trait]
impl SoundboardBackend for FakeBackend {
    async fn soundboard_controller_list_community_sounds(
        &self,
        community_id: String,
    ) -> BackendResult<Vec<wire::SoundboardSoundDto>> {
        self.w4.run("sounds", &[&community_id]).await
    }

    async fn soundboard_controller_get_entrance_sound(
        &self,
        community_id: String,
    ) -> BackendResult<wire::EntranceSoundDto> {
        self.w4.run("entrance", &[&community_id]).await
    }

    async fn soundboard_controller_set_entrance_sound(
        &self,
        community_id: String,
        body: wire::SetEntranceSoundDto,
    ) -> BackendResult<wire::EntranceSoundDto> {
        let sound = body.sound_id.map(|id| id.to_string()).unwrap_or_default();
        self.w4.run("set_entrance", &[&community_id, &sound]).await
    }

    async fn soundboard_controller_play_sound(
        &self,
        channel_id: String,
        body: wire::PlaySoundboardSoundDto,
    ) -> BackendResult<wire::SoundboardSoundPlayedPayloadDto> {
        let sound = body.sound_id.to_string();
        let track = body.can_send_track.unwrap_or(false).to_string();
        self.w4
            .run("play_sound", &[&channel_id, &sound, &track])
            .await
    }

    async fn soundboard_controller_stop_sound(
        &self,
        channel_id: String,
        body: wire::StopSoundboardSoundDto,
    ) -> BackendResult<()> {
        self.w4
            .run("stop_sound", &[&channel_id, &body.play_id.to_string()])
            .await
    }
}

/// A download's bytes, kept in memory.
#[derive(Default)]
pub struct Buffer(pub std::sync::Mutex<Vec<u8>>);

#[async_trait::async_trait]
impl FileWriter for Buffer {
    async fn set_length(&self, _: Option<u64>) -> Result<(), FileWriteError> {
        Ok(())
    }
    async fn write(&self, bytes: &[u8]) -> Result<(), FileWriteError> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(())
    }
    async fn restart(&self) -> Result<(), FileWriteError> {
        self.0.lock().unwrap().clear();
        Ok(())
    }
}

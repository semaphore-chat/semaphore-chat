//! [`HttpBackend`] for [`SoundboardBackend`].

use async_trait::async_trait;
use semaphore_api::{Client, ResponseValue};
use semaphore_core::backend::{BackendResult, SoundboardBackend};
use semaphore_wire::types as wire;

use super::*;

#[async_trait]
impl SoundboardBackend for HttpBackend {
    async fn soundboard_controller_list_community_sounds(
        &self,
        community_id: String,
    ) -> BackendResult<Vec<wire::SoundboardSoundDto>> {
        let community_id = community_id.as_str();
        rpc!(self, c => c.soundboard_controller_list_community_sounds(community_id))
    }

    async fn soundboard_controller_get_entrance_sound(
        &self,
        community_id: String,
    ) -> BackendResult<wire::EntranceSoundDto> {
        let community_id = community_id.as_str();
        rpc!(self, c => c.soundboard_controller_get_entrance_sound(community_id))
    }

    async fn soundboard_controller_set_entrance_sound(
        &self,
        community_id: String,
        body: wire::SetEntranceSoundDto,
    ) -> BackendResult<wire::EntranceSoundDto> {
        let (community_id, body) = (community_id.as_str(), &body);
        rpc!(self, c => c.soundboard_controller_set_entrance_sound(community_id, body))
    }

    async fn soundboard_controller_play_sound(
        &self,
        channel_id: String,
        body: wire::PlaySoundboardSoundDto,
    ) -> BackendResult<wire::SoundboardSoundPlayedPayloadDto> {
        let (channel_id, body) = (channel_id.as_str(), &body);
        rpc!(self, c => c.soundboard_controller_play_sound(channel_id, body))
    }

    async fn soundboard_controller_stop_sound(
        &self,
        channel_id: String,
        body: wire::StopSoundboardSoundDto,
    ) -> BackendResult<()> {
        let (channel_id, body) = (channel_id.as_str(), &body);
        rpc!(self, c => c.soundboard_controller_stop_sound(channel_id, body))
    }
}

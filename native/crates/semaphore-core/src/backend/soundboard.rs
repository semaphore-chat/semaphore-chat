//! A community's soundboard. Unit W4-core. Managing sounds is W5's.

use async_trait::async_trait;
use semaphore_wire::types as wire;

use super::{BackendResult, unsupported};

/// Part of [`Backend`](super::Backend). Defaults until a backend has them.
#[async_trait]
pub trait SoundboardBackend: Send + Sync {
    async fn soundboard_controller_list_community_sounds(
        &self,
        _community_id: String,
    ) -> BackendResult<Vec<wire::SoundboardSoundDto>> {
        Err(unsupported("the soundboard"))
    }

    /// My entrance sound choice in a community (`GET .../entrance`).
    async fn soundboard_controller_get_entrance_sound(
        &self,
        _community_id: String,
    ) -> BackendResult<wire::EntranceSoundDto> {
        Err(unsupported("entrance sounds"))
    }

    /// Picks my entrance sound in a community, or clears it (`PUT .../entrance`).
    async fn soundboard_controller_set_entrance_sound(
        &self,
        _community_id: String,
        _body: wire::SetEntranceSoundDto,
    ) -> BackendResult<wire::EntranceSoundDto> {
        Err(unsupported("entrance sounds"))
    }

    /// Plays a sound in the channel's call: the server tells the call.
    async fn soundboard_controller_play_sound(
        &self,
        _channel_id: String,
        _body: wire::PlaySoundboardSoundDto,
    ) -> BackendResult<wire::SoundboardSoundPlayedPayloadDto> {
        Err(unsupported("the soundboard"))
    }

    /// Stops a sound of mine for the whole call.
    async fn soundboard_controller_stop_sound(
        &self,
        _channel_id: String,
        _body: wire::StopSoundboardSoundDto,
    ) -> BackendResult<()> {
        Err(unsupported("the soundboard"))
    }
}

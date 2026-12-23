//! A community's soundboard: the list and playing a sound into the call. Unit W4-core.
//!
//! Only in a channel call: the sounds are the call's community's. Where the server and the engine
//! know sound events (#1309), a press goes through `soundboard_events.rs`. Otherwise, as before:
//! the file goes to `MediaEngine::play_soundboard`, which decodes it and sends it on its own
//! `soundboard` track.

use crate::cache::keys;
use crate::client::Core;
use crate::model::{ErrorView, SoundboardSound, SoundboardView, ViewKey, VoiceRoom, VoiceStatus};
use crate::platform::CoreError;
use crate::resync::unavailable;

impl Core {
    /// The community's sounds (`ViewKey::Soundboard`), fetched when missing.
    pub fn soundboard(&self, community_id: String) -> SoundboardView {
        self.write(|state, now| {
            let key = keys::scoped(keys::SOUNDBOARD, &community_id);
            state.ensure_query(key.clone());
            let sounds: Vec<SoundboardSound> = state
                .cache
                .soundboard(&key)
                .map(|sounds| {
                    sounds
                        .iter()
                        .map(|sound| SoundboardSound {
                            id: sound.id.clone(),
                            name: sound.name.clone(),
                            emoji: sound.emoji.clone().filter(|emoji| !emoji.is_empty()),
                            file_id: sound.file_id.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let ours = |(community, _): &&(String, _)| *community == community_id;
            // Starting (from `play_sound`), else what the engine says is playing, when it's one of
            // this community's sounds.
            let engine_playing = state
                .media
                .as_ref()
                .and_then(|media| media.local.soundboard.clone())
                .filter(|id| sounds.iter().any(|sound| sound.id == *id));
            let mine = state
                .my_sound()
                .filter(|id| sounds.iter().any(|sound| sound.id == *id))
                .map(str::to_owned);
            SoundboardView {
                state: state.load_of(&key),
                playing: state
                    .w4
                    .sound_playing
                    .as_ref()
                    .filter(ours)
                    .map(|(_, sound)| sound.clone())
                    .or(mine)
                    .or(engine_playing),
                blocked: state.soundboard_blocked(&community_id),
                cooldown_until_ms: state.soundboard_cooldown(now),
                sounds,
                error: state
                    .w4
                    .sound_error
                    .as_ref()
                    .filter(|(community, _)| *community == community_id)
                    .map(|(_, error)| error.clone()),
                community_id,
            }
        })
    }

    /// Plays one of the call's community's sounds to everyone in the call. Refused outside a
    /// channel call. `playing` shows it until it has ended (or, the old way, started).
    pub async fn play_sound(&self, sound_id: String) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("the soundboard"))?;
        let media = services
            .media
            .clone()
            .ok_or_else(|| unavailable("the soundboard"))?;
        let events = self.read(|state| match &state.voice.room {
            Some(VoiceRoom::Channel {
                channel_id,
                community_id: Some(community_id),
            }) if state.sound_events()
                && matches!(
                    state.voice.status,
                    VoiceStatus::Connected | VoiceStatus::Reconnecting
                ) =>
            {
                Some((channel_id.clone(), community_id.clone()))
            }
            _ => None,
        });
        if let Some((channel_id, community_id)) = events {
            return self
                .play_sound_event(channel_id, community_id, sound_id, media)
                .await;
        }
        let (community_id, file_id, epoch) = self.write(|state, _| {
            let Some(VoiceRoom::Channel {
                community_id: Some(community_id),
                ..
            }) = state.voice.room.clone()
            else {
                return Err(unavailable("the soundboard outside a channel call"));
            };
            if !matches!(
                state.voice.status,
                VoiceStatus::Connected | VoiceStatus::Reconnecting
            ) {
                return Err(unavailable("the soundboard before the call is up"));
            }
            let file_id = state
                .cache
                .soundboard(&keys::scoped(keys::SOUNDBOARD, &community_id))
                .and_then(|sounds| sounds.iter().find(|sound| sound.id == sound_id))
                .map(|sound| sound.file_id.clone())
                .ok_or_else(|| CoreError::Failed {
                    message: "That sound isn't on this community's soundboard".into(),
                })?;
            state.w4.sound_playing = Some((community_id.clone(), sound_id.clone()));
            state.w4.sound_error = None;
            state.view_changed(ViewKey::Soundboard {
                community_id: community_id.clone(),
            });
            Ok((community_id, file_id, state.session_epoch))
        })?;
        let result = async {
            let bytes = self.sound_file(&file_id).await?;
            media
                .play_soundboard(sound_id.clone(), bytes.to_vec())
                .await
        }
        .await;
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            if state
                .w4
                .sound_playing
                .as_ref()
                .is_some_and(|(_, playing)| *playing == sound_id)
            {
                state.w4.sound_playing = None;
            }
            if let Err(error) = &result {
                state.w4.sound_error = Some((
                    community_id.clone(),
                    ErrorView {
                        code: "FAILED".into(),
                        message: error.to_string(),
                        retryable: true,
                        retry_after_ms: None,
                    },
                ));
            }
            state.view_changed(ViewKey::Soundboard { community_id });
        });
        result
    }

    /// Stops my sound, if one plays: here, and for everyone in a call that plays events.
    pub fn stop_sound(&self) {
        self.stop_my_sound_event();
        if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
            media.stop_soundboard();
        }
        self.write(|state, _| {
            if let Some((community_id, _)) = state.w4.sound_playing.take() {
                state.view_changed(ViewKey::Soundboard { community_id });
            }
        });
    }
}

//! A community's soundboard: the list and playing a sound into the call. Unit W4-core.
//!
//! Only in a channel call: the sounds are the call's community's. Where the server and the engine
//! know sound events (#1309), a press goes through `soundboard_events.rs`. Otherwise, as before:
//! the file goes to `MediaEngine::play_soundboard`, which decodes it and sends it on its own
//! `soundboard` track.

use crate::cache::{CacheValue, QueryKey, keys};
use crate::client::{Core, State};
use crate::commands::community_admin::uuid;
use crate::entrance;
use crate::model::{
    EntranceSoundView, ErrorView, LoadState, SoundboardSound, SoundboardView, ViewKey, VoiceRoom,
    VoiceStatus,
};
use crate::platform::CoreError;
use crate::resync::unavailable;
use semaphore_wire::types as wire;
use std::collections::HashMap;
use tokio::sync::oneshot;

/// My entrance sound saves, by community. A community's saves go one at a time, so the server
/// ends at the last pick.
#[derive(Debug, Default)]
pub(crate) struct EntranceSaves {
    communities: HashMap<String, EntranceSave>,
}

#[derive(Debug, Default)]
struct EntranceSave {
    /// The last pick, while it's still to be answered.
    last_pick: Option<u64>,
    /// The server's last answer, or what was here before the first pick.
    confirmed: Option<Option<wire::EntranceSoundDto>>,
    /// Ends when the save before has: the next one waits for it.
    before: Option<oneshot::Receiver<()>>,
    /// Why the last pick failed.
    error: Option<ErrorView>,
}

impl EntranceSaves {
    /// This user lost the community: the server dropped the choice with the membership.
    pub(crate) fn forget(&mut self, community_id: &str) {
        self.communities.remove(community_id);
    }
}

fn sounds_of(state: &State, key: &QueryKey) -> Vec<SoundboardSound> {
    state
        .cache
        .soundboard(key)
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
        .unwrap_or_default()
}

impl State {
    /// My roles here arrived: a sounds list that was refused before is asked again once they
    /// give the right.
    pub(crate) fn retry_refused_sounds(&mut self, community_id: &str) {
        let sounds_key = keys::scoped(keys::SOUNDBOARD, community_id);
        if !matches!(self.load_of(&sounds_key), LoadState::Failed { .. }) {
            return;
        }
        let me = self.me_id().to_owned();
        if self
            .w5b_standing(community_id, &me)
            .has("READ_SOUNDBOARD_SOUND")
        {
            self.invalidate(&sounds_key);
        }
    }

    /// Fetches what the entrance dialog needs next: my community roles, then the sounds list when
    /// I may use the soundboard.
    pub(crate) fn advance_entrance_queries(&mut self, community_id: &str) {
        let view = ViewKey::EntranceSound {
            community_id: community_id.to_owned(),
        };
        if !self
            .w5b
            .watched
            .get(community_id)
            .is_some_and(|views| views.contains(&view))
        {
            return;
        }
        let entrance_key = keys::scoped(keys::ENTRANCE_SOUND, community_id);
        if !matches!(self.cache.entrance_sound(&entrance_key), Some(Some(_))) {
            return;
        }
        let sounds_key = keys::scoped(keys::SOUNDBOARD, community_id);
        if self.is_instance_owner() {
            self.ensure_query(sounds_key);
            return;
        }
        let roles_key = keys::scoped(crate::commands::moderation::keys::MY_ROLES, community_id);
        self.ensure_query(roles_key.clone());
        if matches!(self.load_of(&roles_key), LoadState::Ready) {
            let me = self.me_id().to_owned();
            let standing = self.w5b_standing(community_id, &me);
            if standing.has("READ_SOUNDBOARD_SOUND") && standing.has("SPEAK") {
                self.ensure_query(sounds_key);
            }
        }
    }
}

impl Core {
    /// The community's sounds (`ViewKey::Soundboard`), fetched when missing.
    pub fn soundboard(&self, community_id: String) -> SoundboardView {
        self.write(|state, now| {
            let key = keys::scoped(keys::SOUNDBOARD, &community_id);
            state.ensure_query(key.clone());
            let sounds = sounds_of(state, &key);
            let ours = |(community, _): &&(String, _)| *community == community_id;
            // Starting (from `play_sound`), else my sound event (still mine to stop if the sound
            // is deleted meanwhile), else what the engine says is playing, when it's one of this
            // community's sounds.
            let engine_playing = state
                .media
                .as_ref()
                .and_then(|media| media.local.soundboard.clone())
                .filter(|id| sounds.iter().any(|sound| sound.id == *id));
            let mine = state.my_sound().map(str::to_owned);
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
                state.w4.sound_error = Some((community_id.clone(), error.view()));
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

    /// My entrance sound choice in a community (`ViewKey::EntranceSound`). Fetches the choice, my
    /// community roles and, when I may use the soundboard, the sounds list.
    pub fn entrance_sound(&self, community_id: String) -> EntranceSoundView {
        self.write(|state, _| {
            let entrance_key = keys::scoped(keys::ENTRANCE_SOUND, &community_id);
            state.ensure_query(entrance_key.clone());
            state.w5b_watch(
                &community_id,
                ViewKey::EntranceSound {
                    community_id: community_id.clone(),
                },
            );
            state.advance_entrance_queries(&community_id);
            let entrance_load = state.load_of(&entrance_key);
            let cached = state.cache.entrance_sound(&entrance_key).cloned();
            let old_server =
                matches!(entrance_load, LoadState::Ready) && matches!(cached, Some(None));
            let dto = match (&entrance_load, cached) {
                (LoadState::Ready, Some(Some(dto))) => Some(dto),
                _ => None,
            };
            let sound_deleted = dto.as_ref().is_some_and(|dto| dto.sound_deleted);
            let selected = dto.as_ref().and_then(|dto| dto.sound_id.clone());
            let me_id = state.me_id().to_owned();
            let mut roles_load = LoadState::Ready;
            let mut sounds_load = LoadState::Ready;
            let mut can_use = false;
            let mut sounds = Vec::new();
            if matches!(entrance_load, LoadState::Ready) && !old_server {
                if state.is_instance_owner() {
                    can_use = true;
                } else {
                    let roles_key =
                        keys::scoped(crate::commands::moderation::keys::MY_ROLES, &community_id);
                    state.ensure_query(roles_key.clone());
                    roles_load = state.load_of(&roles_key);
                    if matches!(roles_load, LoadState::Ready) {
                        let standing = state.w5b_standing(&community_id, &me_id);
                        can_use = standing.has("READ_SOUNDBOARD_SOUND") && standing.has("SPEAK");
                    }
                }
                if matches!(roles_load, LoadState::Ready) && can_use {
                    let sounds_key = keys::scoped(keys::SOUNDBOARD, &community_id);
                    state.ensure_query(sounds_key.clone());
                    sounds_load = state.load_of(&sounds_key);
                    if matches!(sounds_load, LoadState::Ready) {
                        sounds = sounds_of(state, &sounds_key);
                    }
                }
            }
            let view_state = entrance::entrance_state(
                entrance_load.clone(),
                roles_load.clone(),
                sounds_load.clone(),
                old_server,
                can_use,
                !sounds.is_empty(),
                sound_deleted,
            );
            let community_name = state
                .cache
                .communities(&keys::op(keys::COMMUNITIES))
                .and_then(|communities| {
                    communities
                        .iter()
                        .find(|community| community.id == community_id)
                        .map(|community| community.name.clone())
                })
                .unwrap_or_else(|| entrance::THIS_COMMUNITY.to_owned());
            let mut error = state
                .w4
                .entrance
                .communities
                .get(&community_id)
                .and_then(|save| save.error.clone());
            if error.is_none() {
                for load in [&entrance_load, &roles_load, &sounds_load] {
                    if let LoadState::Failed { error: failed } = load {
                        error = Some(failed.clone());
                        break;
                    }
                }
            }
            EntranceSoundView {
                community_id: community_id.clone(),
                state: view_state,
                sounds,
                selected,
                note: entrance::note(&community_name),
                error,
            }
        })
    }

    /// Whether the entrance sound entry is offered in this community. The server keeps the
    /// choice with the membership, so an instance owner who isn't a member has none; everyone
    /// else who can see a community is a member. `ViewKey::Communities` says when to read again.
    pub fn has_own_entrance(&self, community_id: String) -> bool {
        self.write(|state, _| {
            if !state.is_instance_owner() {
                return true;
            }
            let key = keys::op(keys::COMMUNITIES);
            state.ensure_query(key.clone());
            state
                .cache
                .communities(&key)
                .is_some_and(|mine| mine.iter().any(|community| community.id == community_id))
        })
    }

    /// Forgets why the last save in a community failed: the dialog was closed or opened again.
    pub fn clear_entrance_error(&self, community_id: String) {
        self.write(|state, _| {
            let save = state.w4.entrance.communities.get_mut(&community_id);
            if save.and_then(|save| save.error.take()).is_some() {
                state.view_changed(ViewKey::EntranceSound { community_id });
            }
        });
    }

    /// Picks my entrance sound in a community, or clears it with `None`. The view shows the pick
    /// at once and goes back to the server's last answer if it fails. A second pick is sent once
    /// the first has been answered.
    pub async fn set_entrance_sound(
        &self,
        community_id: String,
        sound_id: Option<String>,
    ) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("entrance sounds"))?
            .clone();
        let body = wire::SetEntranceSoundDto {
            sound_id: sound_id
                .as_deref()
                .map(|id| uuid(id, "The sound"))
                .transpose()?,
        };
        let key = keys::scoped(keys::ENTRANCE_SOUND, &community_id);
        // Dropped when this save is over, which lets the next one go.
        let (_done, after) = oneshot::channel::<()>();
        let (seq, epoch, before) = self.write(|state, now| {
            let seq = state.next_change();
            let cached = state.cache.entrance_sound(&key).cloned();
            let save = state
                .w4
                .entrance
                .communities
                .entry(community_id.clone())
                .or_default();
            if save.last_pick.is_none() {
                save.confirmed = cached;
            }
            save.last_pick = Some(seq);
            save.error = None;
            let before = save.before.replace(after);
            state.note_direct_update(&key);
            state.cache.set(
                key.clone(),
                CacheValue::EntranceSound(Some(wire::EntranceSoundDto {
                    community_id: community_id.clone(),
                    sound_id: sound_id.clone(),
                    sound_deleted: false,
                })),
                now,
            );
            state.view_changed(ViewKey::EntranceSound {
                community_id: community_id.clone(),
            });
            (seq, state.session_epoch, before)
        });
        if let Some(before) = before {
            // It only ever ends by being dropped.
            let _ = before.await;
        }
        // Signed out, or out of the community, while it waited: nothing is sent.
        let wanted = self.read(|state| {
            state.session_epoch == epoch
                && state.w4.entrance.communities.contains_key(&community_id)
        });
        if !wanted {
            return Ok(());
        }
        let result = services
            .backend
            .soundboard_controller_set_entrance_sound(community_id.clone(), body)
            .await
            .map_err(|error| self.backend_refused(error));
        self.write(|state, now| {
            if state.session_epoch != epoch {
                return;
            }
            let Some(save) = state.w4.entrance.communities.get_mut(&community_id) else {
                return;
            };
            if let Ok(dto) = &result {
                save.confirmed = Some(Some(dto.clone()));
            }
            // A newer pick is waiting: it decides what shows.
            if save.last_pick != Some(seq) {
                return;
            }
            save.last_pick = None;
            save.error = result.as_ref().err().map(CoreError::view);
            let confirmed = save.confirmed.clone();
            state.note_direct_update(&key);
            match confirmed {
                Some(value) => {
                    state
                        .cache
                        .set(key.clone(), CacheValue::EntranceSound(value), now);
                }
                None => state.cache.remove_prefix(&key),
            }
            // The answer may only have been lost, or another device changed it meanwhile.
            if result.is_err() {
                state.invalidate(&key);
            }
            state.view_changed(ViewKey::EntranceSound {
                community_id: community_id.clone(),
            });
        });
        result.map(|_| ())
    }
}

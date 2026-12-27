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
use std::collections::{HashMap, HashSet};

/// Entrance sound saves in flight, per community: the last pick started, the server's last
/// confirmed answer and why the last pick failed.
#[derive(Debug, Default)]
pub(crate) struct EntranceSaves {
    latest: HashMap<String, u64>,
    in_flight: HashMap<String, u32>,
    /// The server's answer and the pick that confirmed it.
    confirmed: HashMap<String, (u64, Option<Option<wire::EntranceSoundDto>>)>,
    failed_latest: HashSet<String>,
    errors: HashMap<String, ErrorView>,
}

impl EntranceSaves {
    fn finished(&mut self, community_id: &str) {
        if let Some(count) = self.in_flight.get_mut(community_id) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.in_flight.remove(community_id);
            }
        }
    }
}

fn restore_entrance_cache(
    state: &mut State,
    key: &QueryKey,
    confirmed: Option<(u64, Option<Option<wire::EntranceSoundDto>>)>,
    now: u64,
) {
    match confirmed {
        Some((_, Some(Some(dto)))) => {
            state
                .cache
                .set(key.clone(), CacheValue::EntranceSound(Some(dto)), now);
        }
        Some((_, Some(None))) => {
            state
                .cache
                .set(key.clone(), CacheValue::EntranceSound(None), now);
        }
        Some((_, None)) | None => state.cache.remove_prefix(key),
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
                .unwrap_or_else(|| community_id.clone());
            let mut error = state.w4.entrance.errors.get(&community_id).cloned();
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

    /// Picks my entrance sound in a community, or clears it with `None`. The view shows the pick
    /// at once and goes back to the server's answer if it's refused.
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
        let epoch = self.read(|state| state.session_epoch);
        let key = keys::scoped(keys::ENTRANCE_SOUND, &community_id);
        let seq = self.write(|state, now| {
            let seq = state.next_change();
            if state
                .w4
                .entrance
                .in_flight
                .get(&community_id)
                .copied()
                .unwrap_or(0)
                == 0
            {
                let snapshot = state.cache.entrance_sound(&key).cloned();
                state
                    .w4
                    .entrance
                    .confirmed
                    .insert(community_id.clone(), (0, snapshot));
            }
            state.w4.entrance.latest.insert(community_id.clone(), seq);
            *state
                .w4
                .entrance
                .in_flight
                .entry(community_id.clone())
                .or_insert(0) += 1;
            state.w4.entrance.failed_latest.remove(&community_id);
            state.w4.entrance.errors.remove(&community_id);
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
            seq
        });
        let result = services
            .backend
            .soundboard_controller_set_entrance_sound(community_id.clone(), body)
            .await;
        match result {
            Ok(dto) => {
                self.write(|state, now| {
                    if state.session_epoch != epoch {
                        return;
                    }
                    let latest = state
                        .w4
                        .entrance
                        .latest
                        .get(&community_id)
                        .copied()
                        .unwrap_or(0);
                    let previous = state
                        .w4
                        .entrance
                        .confirmed
                        .get(&community_id)
                        .map_or(0, |(at, _)| *at);
                    let newer = seq > previous;
                    if newer {
                        state
                            .w4
                            .entrance
                            .confirmed
                            .insert(community_id.clone(), (seq, Some(Some(dto.clone()))));
                    }
                    state.w4.entrance.finished(&community_id);
                    if seq == latest {
                        state.note_direct_update(&key);
                        state
                            .cache
                            .set(key.clone(), CacheValue::EntranceSound(Some(dto)), now);
                        state.w4.entrance.errors.remove(&community_id);
                        state.w4.entrance.failed_latest.remove(&community_id);
                        state.view_changed(ViewKey::EntranceSound {
                            community_id: community_id.clone(),
                        });
                    } else if newer && state.w4.entrance.failed_latest.contains(&community_id) {
                        state.note_direct_update(&key);
                        let confirmed = state.w4.entrance.confirmed.get(&community_id).cloned();
                        restore_entrance_cache(state, &key, confirmed, now);
                        state.view_changed(ViewKey::EntranceSound {
                            community_id: community_id.clone(),
                        });
                    }
                });
                Ok(())
            }
            Err(error) => {
                let shown = self.backend_refused(error);
                self.write(|state, now| {
                    if state.session_epoch != epoch {
                        return;
                    }
                    let latest = state
                        .w4
                        .entrance
                        .latest
                        .get(&community_id)
                        .copied()
                        .unwrap_or(0);
                    state.w4.entrance.finished(&community_id);
                    if seq == latest {
                        state.note_direct_update(&key);
                        let confirmed = state.w4.entrance.confirmed.get(&community_id).cloned();
                        restore_entrance_cache(state, &key, confirmed, now);
                        state.w4.entrance.failed_latest.insert(community_id.clone());
                        state
                            .w4
                            .entrance
                            .errors
                            .insert(community_id.clone(), shown.view());
                        state.view_changed(ViewKey::EntranceSound {
                            community_id: community_id.clone(),
                        });
                    }
                });
                Err(shown)
            }
        }
    }
}

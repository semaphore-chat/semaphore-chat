//! Voices in replays: who keeps them in a call, the notice for each, and the setting that keeps
//! this account's voice out. The server can't enforce any of it: these are our apps' rules.

use crate::cache::{CacheValue, keys};
use crate::client::{Core, State};
use crate::commands::calls::{PresenceUser, PresenceUsers};
use crate::model::{
    LoadState, ParticipantView, ReplayNotice, ReplayVoiceSetting, ViewKey, VoiceRoom, VoiceStatus,
};
use crate::platform::CoreError;
use crate::wording;
use semaphore_wire::types as wire;

impl State {
    /// The sentence for someone in a call whose app keeps its voices; `None` for anyone else.
    pub(crate) fn replay_label(&self, user: &PresenceUser<'_>) -> Option<String> {
        user.records_voices.then(|| {
            let name = user
                .display_name
                .filter(|name| !name.is_empty())
                .unwrap_or(user.username);
            wording::replay_includes_voices(name, user.id == self.me_id())
        })
    }

    /// Who keeps voices in this voice channel's room, for its lists.
    pub(crate) fn channel_replay_marks(&self, channel_id: &str) -> Vec<ReplayNotice> {
        self.cache
            .voice_presence(&keys::scoped(keys::VOICE_PRESENCE, channel_id))
            .into_iter()
            .flat_map(|presence| PresenceUsers::channel(&presence.users))
            .filter_map(|user| {
                Some(ReplayNotice {
                    text: self.replay_label(&user)?,
                    user_id: user.id.to_owned(),
                })
            })
            .collect()
    }

    /// The call's notices to show: each person keeping voices whose notice wasn't dismissed.
    pub(crate) fn replay_notices(&self, participants: &[ParticipantView]) -> Vec<ReplayNotice> {
        if !matches!(
            self.voice.status,
            VoiceStatus::Connected | VoiceStatus::Reconnecting
        ) {
            return Vec::new();
        }
        let dismissed = &self.w4_platform.replay_dismissed;
        let room = self.voice.room.as_ref().map(VoiceRoom::id);
        participants
            .iter()
            .filter(|person| {
                room != Some(dismissed.0.as_str()) || !dismissed.1.contains(&person.identity)
            })
            .filter_map(|person| {
                Some(ReplayNotice {
                    user_id: person.identity.clone(),
                    text: person.replay_label.clone()?,
                })
            })
            .collect()
    }

    /// Forgets dismissals once the call is over, and of anyone whose mark went off, so it is
    /// said again if it comes back. Nothing is forgotten while the call reconnects or its list
    /// isn't known.
    pub(crate) fn w4_replay_notices(&mut self) {
        let room = self.voice.room.clone();
        let Some(room) = room.filter(|room| {
            self.voice.status != VoiceStatus::Disconnected
                && room.id() == self.w4_platform.replay_dismissed.0
        }) else {
            self.w4_platform.replay_dismissed = Default::default();
            return;
        };
        if self.voice.status != VoiceStatus::Connected
            || self.w4_platform.replay_dismissed.1.is_empty()
        {
            return;
        }
        let Some(recording) = self.room_presence(&room).map(|users| {
            users
                .into_iter()
                .filter(|user| user.records_voices)
                .map(|user| user.id.to_owned())
                .collect::<std::collections::BTreeSet<_>>()
        }) else {
            return;
        };
        self.w4_platform
            .replay_dismissed
            .1
            .retain(|id| recording.contains(id));
    }

    fn set_cached_keep_voice_out(&mut self, on: bool, now: u64) {
        let key = keys::op(keys::APPEARANCE);
        if let Some(mut cached) = self.cache.appearance(&key).cloned() {
            cached.keep_voice_out_of_replays = Some(on);
            self.note_direct_update(&key);
            self.cache.set(key, CacheValue::Appearance(cached), now);
        }
    }

    fn saved_keep_voice_out(&self) -> Option<bool> {
        self.cache
            .appearance(&keys::op(keys::APPEARANCE))
            .and_then(|dto| dto.keep_voice_out_of_replays)
    }
}

impl Core {
    /// The host shows the replay notice, so token requests say so and this account's voice may
    /// be in others' replays. Call once, before the first join. Never call it from a host that
    /// doesn't show `VoiceView::replay_notices`.
    pub fn set_shows_replay_notice(&self, shows: bool) {
        self.write(|state, _| state.w4_platform.shows_replay_notice = shows);
    }

    /// Closes someone's notice for this call. `ViewKey::Voice` says when to read again.
    pub fn dismiss_replay_notice(&self, user_id: String) {
        self.write(|state, _| {
            let Some(room) = state.voice.room.as_ref().map(|room| room.id().to_owned()) else {
                return;
            };
            let dismissed = &mut state.w4_platform.replay_dismissed;
            if dismissed.0 != room {
                *dismissed = (room, Default::default());
            }
            dismissed.1.insert(user_id);
            state.view_changed(ViewKey::Voice);
        });
    }

    /// The "Keep my voice out of replays" switch. It shares the appearance settings' query:
    /// `ViewKey::Appearance` says when to read again.
    pub fn replay_voice_setting(&self) -> ReplayVoiceSetting {
        self.write(|state, _| {
            let key = keys::op(keys::APPEARANCE);
            state.ensure_query(key.clone());
            let load = state.query_load_state(&key);
            let saved = state.saved_keep_voice_out();
            let available = load == LoadState::Ready && saved.is_some();
            let problem = if load == LoadState::Ready && saved.is_none() {
                Some(wording::KEEP_VOICE_OUT_UNAVAILABLE)
            } else if state.w3.voice_out_failed {
                Some(wording::KEEP_VOICE_OUT_NOT_SAVED)
            } else {
                None
            };
            ReplayVoiceSetting {
                state: load,
                available,
                on: state.w3.voice_out_wanted.or(saved).unwrap_or(false),
                saving: state.w3.voice_out_wanted.is_some(),
                label: wording::KEEP_VOICE_OUT.to_owned(),
                note: wording::KEEP_VOICE_OUT_NOTE.to_owned(),
                problem: problem.map(str::to_owned),
            }
        })
    }

    /// Saves the switch. One request goes at a time and the last choice wins: a call made while
    /// one is on its way returns at once. Saved only once the answer says so; otherwise the
    /// switch goes back and `problem` says it wasn't saved.
    pub async fn set_keep_voice_out_of_replays(&self, on: bool) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("appearance settings")?;
        let sending = self.write(|state, _| {
            state.saved_keep_voice_out()?;
            let sending = state.w3.voice_out_wanted.replace(on).is_some();
            state.w3.voice_out_failed = false;
            state.view_changed(ViewKey::Appearance);
            Some(sending)
        });
        match sending {
            None => {
                return Err(CoreError::Failed {
                    message: wording::KEEP_VOICE_OUT_UNAVAILABLE.to_owned(),
                });
            }
            Some(true) => return Ok(()),
            Some(false) => {}
        }
        let mut send = on;
        loop {
            let result = services
                .backend
                .appearance_settings_controller_update_settings(
                    wire::UpdateAppearanceSettingsDto {
                        keep_voice_out_of_replays: Some(send),
                        ..Default::default()
                    },
                )
                .await
                .map_err(|error| self.backend_failed(error));
            let confirmed = result
                .as_ref()
                .is_ok_and(|dto| dto.keep_voice_out_of_replays == Some(send));
            let next = self.write(|state, now| {
                if state.session_epoch != epoch {
                    return None;
                }
                state.view_changed(ViewKey::Appearance);
                if confirmed {
                    state.set_cached_keep_voice_out(send, now);
                }
                let wanted = state.w3.voice_out_wanted?;
                if wanted != send {
                    return Some(wanted);
                }
                state.w3.voice_out_wanted = None;
                if !confirmed {
                    state.w3.voice_out_failed = true;
                    // The server may have saved it all the same: ask.
                    state.invalidate(&keys::op(keys::APPEARANCE));
                }
                None
            });
            self.same_session(epoch)?;
            match next {
                Some(wanted) => send = wanted,
                None if confirmed => return Ok(()),
                None => {
                    result?;
                    return Err(CoreError::Failed {
                        message: wording::KEEP_VOICE_OUT_NOT_SAVED.to_owned(),
                    });
                }
            }
        }
    }
}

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
use std::future::Future;

impl State {
    /// The sentence for someone in a call whose app keeps its voices; `None` for anyone else.
    pub(crate) fn replay_label(&self, user: &PresenceUser<'_>) -> Option<String> {
        user.records_voices
            .then(|| wording::replay_includes_voices(shown_name(user), user.id == self.me_id()))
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
                    name: shown_name(&user).to_owned(),
                    user_id: user.id.to_owned(),
                })
            })
            .collect()
    }

    /// The call's notices to show: each other person keeping voices whose notice wasn't
    /// dismissed. Nobody is told about their own replay; their mark still says it.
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
            .filter(|person| person.identity != self.me_id())
            .filter(|person| {
                room != Some(dismissed.0.as_str()) || !dismissed.1.contains(&person.identity)
            })
            .filter_map(|person| {
                Some(ReplayNotice {
                    user_id: person.identity.clone(),
                    name: person
                        .user
                        .display_name
                        .clone()
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| person.user.username.clone()),
                    text: person.replay_label.clone()?,
                })
            })
            .collect()
    }

    /// Forgets dismissals once the call is over: a dismissed notice stays closed for the whole
    /// call, whatever that person's mark does meanwhile.
    pub(crate) fn w4_replay_notices(&mut self) {
        let dismissed = &self.w4_platform.replay_dismissed.0;
        let same_call = self.voice.status != VoiceStatus::Disconnected
            && self
                .voice
                .room
                .as_ref()
                .is_some_and(|room| room.id() == dismissed);
        if !same_call {
            self.w4_platform.replay_dismissed = Default::default();
        }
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

fn shown_name<'a>(user: &PresenceUser<'a>) -> &'a str {
    user.display_name
        .filter(|name| !name.is_empty())
        .unwrap_or(user.username)
}

impl Core {
    /// The host shows the replay notice, so token requests say so and this account's voice may
    /// be in others' replays. Call once, before the first join. Never call it from a host that
    /// doesn't show `VoiceView::replay_notices`.
    pub fn set_shows_replay_notice(&self, shows: bool) {
        self.write(|state, _| state.w4_platform.shows_replay_notice = shows);
    }

    /// Closes these people's notices for this call (the ones on screen, so nobody is dismissed
    /// unseen). `ViewKey::Voice` says when to read again.
    pub fn dismiss_replay_notices(&self, user_ids: Vec<String>) {
        self.write(|state, _| {
            let Some(room) = state.voice.room.as_ref().map(|room| room.id().to_owned()) else {
                return;
            };
            let dismissed = &mut state.w4_platform.replay_dismissed;
            if dismissed.0 != room {
                *dismissed = (room, Default::default());
            }
            dismissed.1.extend(user_ids);
            state.view_changed(ViewKey::Voice);
        });
    }

    /// The "Keep my voice out of replays" switch. It shares the appearance settings' query:
    /// `ViewKey::Appearance` says when to read again.
    pub fn replay_voice_setting(&self) -> ReplayVoiceSetting {
        self.write(|state, _| {
            let key = keys::op(keys::APPEARANCE);
            state.ensure_query(key.clone());
            let load = state.appearance_load_state();
            let saved = state.saved_keep_voice_out();
            // A failed re-read keeps what was read before.
            let available = saved.is_some();
            let failed = state.w3.voice_out_failed;
            let problem = if load == LoadState::Ready && saved.is_none() {
                Some(wording::KEEP_VOICE_OUT_UNAVAILABLE)
            } else if failed.is_some_and(|wanted| saved != Some(wanted)) {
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

    /// Reads the setting again: it may have been changed somewhere else. For a host opening the
    /// page that shows the switch.
    pub fn refresh_replay_voice_setting(&self) {
        self.write(|state, _| {
            let key = keys::op(keys::APPEARANCE);
            if state.cache.get(&key).is_some() {
                state.invalidate(&key);
            } else {
                state.failed_queries.remove(&key);
                state.ensure_query(key);
            }
        });
    }

    /// Saves the switch. One request goes at a time and the last choice wins: a call made while
    /// one is on its way returns at once. The choice is taken as this is called, not when the
    /// future first runs, so saves go in the order of the presses whatever runs the futures.
    /// Saved only once the server says so; an unclear answer is read back before anything is
    /// said, and `problem` says it wasn't saved while the switch shows something else.
    pub fn set_keep_voice_out_of_replays(
        &self,
        on: bool,
    ) -> impl Future<Output = Result<(), CoreError>> + Send + use<> {
        let chosen = self.choose_keep_voice_out(on);
        let core = self.clone();
        async move {
            match chosen? {
                Some(epoch) => core.send_keep_voice_out(on, epoch).await,
                None => Ok(()),
            }
        }
    }

    /// Takes the choice. `Some` when this call is the one to send it, with its session.
    fn choose_keep_voice_out(&self, on: bool) -> Result<Option<u64>, CoreError> {
        let (_, epoch) = self.begin("appearance settings")?;
        let sending = self.write(|state, _| {
            state.saved_keep_voice_out()?;
            let sending = state.w3.voice_out_wanted.replace(on).is_some();
            state.w3.voice_out_failed = None;
            state.view_changed(ViewKey::Appearance);
            Some(sending)
        });
        match sending {
            None => Err(CoreError::Failed {
                message: wording::KEEP_VOICE_OUT_UNAVAILABLE.to_owned(),
            }),
            Some(true) => Ok(None),
            Some(false) => Ok(Some(epoch)),
        }
    }

    async fn send_keep_voice_out(&self, on: bool, epoch: u64) -> Result<(), CoreError> {
        let (services, _) = self.begin("appearance settings")?;
        self.same_session(epoch)?;
        let mut send = on;
        loop {
            let result = services
                .backend
                .appearance_settings_controller_update_settings(wire::UpdateAppearanceSettingsDto {
                    keep_voice_out_of_replays: Some(send),
                    ..Default::default()
                })
                .await
                .map_err(|error| self.backend_failed(error));
            let confirmed = result
                .as_ref()
                .is_ok_and(|dto| dto.keep_voice_out_of_replays == Some(send));
            // The server may have saved it all the same: ask before saying anything.
            let read_back = if confirmed {
                None
            } else {
                self.same_session(epoch)?;
                services
                    .backend
                    .appearance_settings_controller_get_settings()
                    .await
                    .map_err(|error| self.backend_failed(error))
                    .ok()
            };
            let read_value = read_back.and_then(|dto| dto.keep_voice_out_of_replays);
            let saved = confirmed || read_value == Some(send);
            let next = self.write(|state, now| {
                if state.session_epoch != epoch {
                    return None;
                }
                state.view_changed(ViewKey::Appearance);
                if let Some(value) = if confirmed { Some(send) } else { read_value } {
                    state.set_cached_keep_voice_out(value, now);
                    state.w3.voice_out_saved_change = state.next_change();
                }
                let wanted = state.w3.voice_out_wanted?;
                if wanted != send {
                    return Some(wanted);
                }
                state.w3.voice_out_wanted = None;
                if !saved {
                    state.w3.voice_out_failed = Some(send);
                    if read_value.is_none() {
                        state.invalidate(&keys::op(keys::APPEARANCE));
                    }
                }
                None
            });
            self.same_session(epoch)?;
            match next {
                Some(wanted) => send = wanted,
                None if saved => return Ok(()),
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

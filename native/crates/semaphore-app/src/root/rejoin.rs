//! Rejoining the call this app was in when it crashed or was closed, unlike the web's
//! `useVoiceRecovery`: within five minutes of when the app was last in the call (refreshed about
//! once a minute while connected), not of joining it, so a long call is still recoverable. It
//! rejoins the same server and account with the mute and deafen it had. Hanging up, being removed
//! and signing out forget it, so only a call that was still up when the app went is rejoined.
//!
//! - **What's kept:** `Settings::saved_calls`, written when the call, the mute, the deafen or the
//!   community changes, or when the saved time is a minute old, never otherwise.
//! - **Once a run:** the record is taken off disk before the join, so a join that takes the app
//!   down isn't tried again.
//! - **No crash loop:** a rejoined call is marked, and isn't rejoined again unless it stayed
//!   connected for a minute.
//! - **No ringing:** a DM's call is rejoined only while someone else is in it.

use super::AppRoot;
use crate::settings::{InputMode, SaveError, SavedCall, SettingsStore};
use gpui_kit::{Context, Window};
use semaphore_core::model::{
    LoadState, ViewKey, VoiceJoinOptions, VoiceRoom, VoiceStatus, VoiceView,
};
use semaphore_core::platform::CoreError;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long after the app was last in a call (`SavedCall::seen_at_ms`) it is rejoined. The web's
/// `CONNECTION_EXPIRY_MS` counts from the join; not here, on purpose, so a long call comes back too.
pub(super) const REJOIN_WITHIN_MS: u64 = 5 * 60 * 1000;

/// How often a connected call's saved time is refreshed.
const REFRESH_EVERY_MS: u64 = 60 * 1000;
const REFRESH_EVERY: Duration = Duration::from_millis(REFRESH_EVERY_MS);

#[derive(Default)]
pub(super) struct CallMemory {
    /// The account whose call is up.
    scope: Option<String>,
    /// This run has looked for a call to rejoin.
    checked: bool,
    /// A channel to rejoin, waiting for its community's channels.
    pending: Option<SavedCall>,
    /// The room a rejoin is joining, to mark its record once connected.
    rejoining: Option<String>,
    /// How the last write of the record went, for the app to report.
    written: Option<Result<(), SaveError>>,
}

fn fresh(call: &SavedCall, now_ms: u64) -> bool {
    // A clock that went backwards mustn't make an old record fresh for ever.
    call.seen_at_ms <= now_ms.saturating_add(REFRESH_EVERY_MS)
        && now_ms.saturating_sub(call.seen_at_ms) <= REJOIN_WITHIN_MS
}

/// A rejoined call that didn't last may be what took the app down.
fn stayed(call: &SavedCall) -> bool {
    call.rejoined_at_ms
        .is_none_or(|at| call.seen_at_ms.saturating_sub(at) >= REFRESH_EVERY_MS)
}

/// Joining an empty DM call rings its people: rejoined only if the read says someone else is in it.
fn still_going(others: Result<bool, CoreError>) -> bool {
    others.unwrap_or_else(|error| {
        log::warn!("reading the DM call to rejoin: {error}");
        false
    })
}

impl CallMemory {
    fn saved(&self, settings: &SettingsStore) -> bool {
        self.scope
            .as_ref()
            .is_some_and(|scope| settings.get().saved_calls.contains_key(scope))
    }

    /// The saved time is a minute off: older, or ahead because the clock was set back.
    fn stale(saved: &SavedCall, now_ms: u64) -> bool {
        now_ms.abs_diff(saved.seen_at_ms) >= REFRESH_EVERY_MS
    }

    /// A write is due when anything but the time changed, or the saved time is a minute old.
    fn should_write(saved: Option<&SavedCall>, call: &SavedCall, now_ms: u64) -> bool {
        let Some(saved) = saved else {
            return true;
        };
        saved.room_id != call.room_id
            || saved.community_id != call.community_id
            || saved.dm != call.dm
            || saved.muted != call.muted
            || saved.deafened != call.deafened
            || saved.rejoined_at_ms != call.rejoined_at_ms
            || Self::stale(saved, now_ms)
    }

    fn save(&mut self, settings: &mut SettingsStore, scope: &str, call: Option<SavedCall>) {
        if call.as_ref() == settings.get().saved_calls.get(scope) {
            return;
        }
        self.written = Some(settings.update(|settings| match call {
            Some(call) => {
                settings.saved_calls.insert(scope.to_owned(), call);
            }
            None => {
                settings.saved_calls.remove(scope);
            }
        }));
    }

    /// The call changed. `scope`: the signed-in server and account. Returns whether a call is
    /// saved to rejoin.
    pub(super) fn observe(
        &mut self,
        voice: &VoiceView,
        scope: Option<String>,
        now_ms: u64,
        settings: &mut SettingsStore,
    ) -> bool {
        if voice.status == VoiceStatus::Disconnected {
            self.forget(settings);
            return false;
        }
        // Another call since: not this one any more.
        self.pending = None;
        let (Some(scope), Some(room)) = (scope, voice.room.as_ref()) else {
            return self.saved(settings);
        };
        self.scope = Some(scope.clone());
        let (room_id, community_id, dm) = match room {
            VoiceRoom::Channel {
                channel_id,
                community_id,
            } => (channel_id, community_id.clone(), false),
            VoiceRoom::Dm { dm_group_id } => (dm_group_id, None, true),
        };
        let saved = settings.get().saved_calls.get(&scope);
        let same = saved.filter(|saved| &saved.room_id == room_id);
        // Push to talk opens and shuts the mic with the key: that isn't a mute.
        let muted = settings.get().voice.input_mode != InputMode::PushToTalk && voice.muted;
        match voice.status {
            VoiceStatus::Connected => {
                let seen_at_ms = same.map_or(now_ms, |saved| {
                    if Self::stale(saved, now_ms) {
                        now_ms
                    } else {
                        saved.seen_at_ms
                    }
                });
                let rejoined_at_ms = self
                    .rejoining
                    .take_if(|rejoining| rejoining == room_id)
                    .map(|_| now_ms)
                    .or_else(|| same.and_then(|saved| saved.rejoined_at_ms));
                let call = SavedCall {
                    room_id: room_id.clone(),
                    community_id,
                    dm,
                    muted,
                    deafened: voice.deafened,
                    seen_at_ms,
                    rejoined_at_ms,
                };
                if Self::should_write(saved, &call, now_ms) {
                    self.save(settings, &scope, Some(call));
                }
            }
            // Leaving one room for another: the old one isn't to be rejoined.
            VoiceStatus::Connecting if same.is_none() => self.save(settings, &scope, None),
            // A mute made while the connection is down counts, but not as time in the call.
            VoiceStatus::Reconnecting => {
                if let Some(saved) = same {
                    let call = SavedCall {
                        muted,
                        deafened: voice.deafened,
                        ..saved.clone()
                    };
                    self.save(settings, &scope, Some(call));
                }
            }
            _ => {}
        }
        self.saved(settings)
    }

    /// A rejoin's join has started.
    fn rejoined(&mut self, room_id: String) {
        self.rejoining = Some(room_id);
    }

    /// The user is joining a call: not a rejoin's, so it carries no mark.
    pub(super) fn user_joined(&mut self) {
        self.rejoining = None;
    }

    /// Signed out: nothing of this account's call is rejoined, one still waiting included.
    pub(super) fn signed_out(&mut self, settings: &mut SettingsStore) {
        self.pending = None;
        self.forget(settings);
    }

    /// Hung up or removed.
    fn forget(&mut self, settings: &mut SettingsStore) {
        if let Some(scope) = self.scope.take() {
            self.save(settings, &scope, None);
        }
    }

    /// At the first sign-in of this run: what to rejoin, taken off the record.
    pub(super) fn take(&mut self, scope: &str, now_ms: u64, settings: &mut SettingsStore) {
        if std::mem::replace(&mut self.checked, true) {
            return;
        }
        let call = settings.get().saved_calls.get(scope).cloned();
        self.save(settings, scope, None);
        self.pending = call.filter(|call| fresh(call, now_ms) && stayed(call));
    }

    /// The call to join now, once `ready` says its lists are in. Too late, it is dropped.
    pub(super) fn next(
        &mut self,
        now_ms: u64,
        ready: impl FnOnce(&SavedCall) -> bool,
    ) -> Option<SavedCall> {
        let call = self.pending.as_ref()?;
        if !fresh(call, now_ms) {
            self.pending = None;
            return None;
        }
        if !ready(call) {
            return None;
        }
        self.pending.take()
    }

    fn drop_waiting(&mut self) {
        self.pending = None;
    }

    pub(super) fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    /// Looked, and nothing waits.
    fn done(&self) -> bool {
        self.checked && self.pending.is_none()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

impl AppRoot {
    /// `ViewKey::Voice`: keeps the call to rejoin up to date.
    pub(super) fn remember_call(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core(cx) else {
            self.call_refresh = None;
            return;
        };
        let saved = self.observe_call(&core.voice(), cx);
        // The one timer is the call's: another server with no call leaves it alone.
        if saved || self.call_server(cx) == self.server_id(cx) {
            self.keep_call_refreshed(saved, cx);
        }
    }

    /// The server's memory of its call, brought up to date on this device's settings.
    fn observe_call(&mut self, voice: &VoiceView, cx: &mut Context<Self>) -> bool {
        let scope = self.last_channel_scope(cx);
        let settings = &mut self.settings;
        let saved = self.server_root.update(cx, |server, _| {
            server.call_memory.observe(voice, scope, now_ms(), settings)
        });
        self.call_written(cx);
        saved
    }

    fn call_written(&mut self, cx: &mut Context<Self>) {
        let written = self
            .server_root
            .update(cx, |server, _| server.call_memory.written.take());
        if let Some(result) = written {
            self.settings_written(result, false, cx);
        }
    }

    /// A timer that refreshes the saved call's time each minute while it runs; dropping it stops it.
    fn keep_call_refreshed(&mut self, saved: bool, cx: &mut Context<Self>) {
        if !saved {
            self.call_refresh = None;
            return;
        }
        if self.call_refresh.is_some() {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH_EVERY).await;
                if this.update(cx, |root, cx| root.refresh_call(cx)).is_err() {
                    return;
                }
            }
        });
        self.call_refresh = Some(task);
    }

    /// Refreshes the saved time if the call is connected; reconnecting leaves it alone.
    fn refresh_call(&mut self, cx: &mut Context<Self>) {
        let server = self.call_server(cx);
        self.with_server(&server, cx, |this, cx| {
            let Some(voice) = this.core(cx).map(|core| core.voice()) else {
                return;
            };
            if voice.status == VoiceStatus::Connected {
                this.observe_call(&voice, cx);
            }
        });
    }

    pub(super) fn forget_call(&mut self, cx: &mut Context<Self>) {
        let settings = &mut self.settings;
        self.server_root
            .update(cx, |server, _| server.call_memory.signed_out(settings));
        self.call_written(cx);
        // The one timer is the call's: another server signing out leaves it running.
        if self.call_server(cx) == self.server_id(cx) {
            self.call_refresh = None;
        }
    }

    fn call_rejoined(&mut self, room_id: String, cx: &mut Context<Self>) {
        self.server_root
            .update(cx, |server, _| server.call_memory.rejoined(room_id));
    }

    /// Signed in: rejoins the call a crash or a restart cut off, if there is one.
    pub(super) fn rejoin_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.server_root.read(cx).call_memory.done() {
            return;
        }
        let (Some(core), Some(scope)) = (self.core(cx), self.last_channel_scope(cx)) else {
            return;
        };
        let settings = &mut self.settings;
        self.server_root.update(cx, |server, _| {
            server.call_memory.take(&scope, now_ms(), settings)
        });
        self.call_written(cx);
        // Looking at a server never takes the call from another: the saved one is dropped.
        if self.call_held_elsewhere(cx) {
            self.server_root
                .update(cx, |server, _| server.call_memory.drop_waiting());
            return;
        }
        // The call's room is named on the app's bar.
        let name = &mut self.voice_channel_name;
        let ready = |call: &SavedCall| {
            let Some(community_id) = &call.community_id else {
                return true;
            };
            // Read first: the read is what asks core for them. The room's community and name
            // come from this list.
            let channels = core.channels(community_id.clone());
            if let Some(channel) = channels.iter().find(|channel| channel.id == call.room_id) {
                *name = channel.name.clone();
            }
            let view = ViewKey::Channels {
                community_id: community_id.clone(),
            };
            core.load_state(view) != LoadState::Loading
        };
        let next = self
            .server_root
            .update(cx, |server, _| server.call_memory.next(now_ms(), ready));
        let Some(call) = next else {
            return;
        };
        // Joined something else meanwhile.
        if core.voice().status != VoiceStatus::Disconnected {
            return;
        }
        let options = VoiceJoinOptions {
            muted: call.muted,
            deafened: call.deafened,
            room_muted: false,
        };
        if !call.dm {
            log::info!("rejoining the call from before the restart");
            self.join_from_card_with(call.room_id.clone(), options, window, cx);
            self.call_rejoined(call.room_id, cx);
            return;
        }
        let Some(exec) = self.services(cx).map(|services| services.exec.clone()) else {
            return;
        };
        let joins = self.joins(cx);
        let dm_group_id = call.room_id.clone();
        self.run_for_server(
            &exec,
            window,
            cx,
            async move { core.dm_call_has_others(dm_group_id).await },
            move |this, others, window, cx| {
                // Signed out, or another join, while it was read.
                let idle = this
                    .core(cx)
                    .is_some_and(|core| core.voice().status == VoiceStatus::Disconnected);
                if !still_going(others)
                    || !idle
                    || this.call_held_elsewhere(cx)
                    || this.joins(cx) != joins
                    || this.last_channel_scope(cx).as_ref() != Some(&scope)
                {
                    return;
                }
                log::info!("rejoining the DM call from before the restart");
                let room_id = call.room_id.clone();
                this.start_dm_call_with(call.room_id, false, Some(options), window, cx);
                this.call_rejoined(room_id, cx);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    const NOW: u64 = 1_000_000_000;
    const ME: &str = "https://a.example me";

    fn dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("semaphore-rejoin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn in_call(status: VoiceStatus, room: &str, muted: bool) -> VoiceView {
        VoiceView {
            status,
            room: Some(VoiceRoom::Channel {
                channel_id: room.into(),
                community_id: Some("c".into()),
            }),
            muted,
            ..VoiceView::default()
        }
    }

    fn observe(memory: &mut CallMemory, store: &mut SettingsStore, voice: &VoiceView, at: u64) {
        memory.observe(voice, Some(ME.into()), at, store);
    }

    /// The app started again on `dir` at `at`: what it would join.
    fn relaunch(dir: &std::path::Path, scope: &str, at: u64) -> Option<SavedCall> {
        let mut store = SettingsStore::load(dir);
        let mut memory = CallMemory::default();
        memory.take(scope, at, &mut store);
        memory.next(at, |_| true)
    }

    fn connected(dir: &std::path::Path, muted: bool) -> (CallMemory, SettingsStore) {
        let mut store = SettingsStore::load(dir);
        let mut memory = CallMemory::default();
        observe(
            &mut memory,
            &mut store,
            &in_call(VoiceStatus::Connected, "squad", muted),
            NOW,
        );
        (memory, store)
    }

    #[test]
    fn a_call_up_when_the_app_went_is_rejoined_once_with_its_mic() {
        let dir = dir("crash");
        connected(&dir, true);
        let call = relaunch(&dir, ME, NOW + 1000).expect("rejoined");
        assert_eq!(call.room_id, "squad");
        assert_eq!(call.community_id.as_deref(), Some("c"));
        assert!(call.muted && !call.dm);
        assert_eq!(relaunch(&dir, ME, NOW + 2000), None, "taken off the record");
    }

    #[test]
    fn only_within_five_minutes_of_last_seen_and_only_by_the_same_account() {
        let dir = dir("expiry");
        connected(&dir, false);
        assert_eq!(relaunch(&dir, "https://a.example other", NOW), None);
        assert_eq!(relaunch(&dir, "https://b.example me", NOW), None);
        assert_eq!(relaunch(&dir, ME, NOW + REJOIN_WITHIN_MS + 1), None);
        connected(&dir, false);
        assert!(relaunch(&dir, ME, NOW + REJOIN_WITHIN_MS).is_some());
    }

    #[test]
    fn hanging_up_or_signing_out_forgets_it() {
        for sign_out in [false, true] {
            let dir = dir("left");
            let (mut memory, mut store) = connected(&dir, false);
            if sign_out {
                memory.signed_out(&mut store);
            } else {
                observe(&mut memory, &mut store, &VoiceView::default(), NOW);
            }
            assert_eq!(relaunch(&dir, ME, NOW), None);
        }
    }

    /// The first view changes of a run say "no call": they mustn't wipe what's to be rejoined.
    #[test]
    fn no_call_yet_keeps_the_record() {
        let dir = dir("startup");
        connected(&dir, false);
        let mut store = SettingsStore::load(&dir);
        observe(
            &mut CallMemory::default(),
            &mut store,
            &VoiceView::default(),
            NOW,
        );
        assert!(relaunch(&dir, ME, NOW).is_some());
    }

    #[test]
    fn writes_only_on_a_change_and_keeps_the_seen_time() {
        let dir = dir("writes");
        let (mut memory, mut store) = connected(&dir, false);
        let file = dir.join("settings.json");
        std::fs::remove_file(&file).unwrap();
        let mut voice = in_call(VoiceStatus::Connected, "squad", false);
        observe(&mut memory, &mut store, &voice, NOW + 1);
        voice.status = VoiceStatus::Reconnecting;
        observe(&mut memory, &mut store, &voice, NOW + 2);
        assert!(!file.exists(), "nothing changed");
        voice = in_call(VoiceStatus::Connected, "squad", true);
        observe(&mut memory, &mut store, &voice, NOW + 3);
        assert!(file.exists());
        let call = &store.get().saved_calls[ME];
        assert!(call.muted);
        assert_eq!(call.seen_at_ms, NOW);
    }

    #[test]
    fn moving_rooms_drops_the_old_one_at_once_and_push_to_talk_isnt_a_mute() {
        let dir = dir("move");
        let (mut memory, mut store) = connected(&dir, false);
        observe(
            &mut memory,
            &mut store,
            &in_call(VoiceStatus::Connecting, "lfg", false),
            NOW,
        );
        assert!(store.get().saved_calls.is_empty());
        store
            .update(|settings| settings.voice.input_mode = InputMode::PushToTalk)
            .unwrap();
        observe(
            &mut memory,
            &mut store,
            &in_call(VoiceStatus::Connected, "lfg", true),
            NOW,
        );
        assert!(!store.get().saved_calls[ME].muted);
    }

    /// Presence moves the voice view while a rejoin waits; signing out ends the wait.
    #[test]
    fn a_waiting_rejoin_survives_no_call_but_not_signing_out() {
        let dir = dir("pending");
        connected(&dir, false);
        let mut store = SettingsStore::load(&dir);
        let mut memory = CallMemory::default();
        memory.take(ME, NOW, &mut store);
        observe(&mut memory, &mut store, &VoiceView::default(), NOW);
        assert!(memory.waiting());
        memory.signed_out(&mut store);
        assert!(!memory.waiting());
    }

    #[test]
    fn it_waits_for_the_channel_list_but_not_past_the_five_minutes() {
        let dir = dir("wait");
        connected(&dir, false);
        let mut store = SettingsStore::load(&dir);
        let mut memory = CallMemory::default();
        memory.take(ME, NOW, &mut store);
        assert_eq!(memory.next(NOW, |_| false), None);
        assert!(memory.waiting());
        assert_eq!(memory.next(NOW + REJOIN_WITHIN_MS + 1, |_| true), None);
        assert!(!memory.waiting());
    }

    #[test]
    fn a_twenty_minute_call_closed_a_minute_ago_is_rejoined() {
        let dir = dir("long-call");
        let (mut memory, mut store) = connected(&dir, false);
        let twenty = NOW + 20 * 60 * 1000;
        observe(
            &mut memory,
            &mut store,
            &in_call(VoiceStatus::Connected, "squad", false),
            twenty,
        );
        assert_eq!(store.get().saved_calls[ME].seen_at_ms, twenty);
        assert!(relaunch(&dir, ME, twenty + 60 * 1000).is_some());
    }

    #[test]
    fn a_call_last_seen_over_five_minutes_ago_is_not_rejoined() {
        let dir = dir("last-seen");
        let (mut memory, mut store) = connected(&dir, false);
        let twenty = NOW + 20 * 60 * 1000;
        observe(
            &mut memory,
            &mut store,
            &in_call(VoiceStatus::Connected, "squad", false),
            twenty,
        );
        assert_eq!(relaunch(&dir, ME, twenty + REJOIN_WITHIN_MS + 1), None);
    }

    #[test]
    fn an_unchanged_call_is_written_at_most_once_a_minute_and_a_mute_at_once() {
        let dir = dir("minute");
        let (mut memory, mut store) = connected(&dir, false);
        let file = dir.join("settings.json");
        std::fs::remove_file(&file).unwrap();
        let voice = in_call(VoiceStatus::Connected, "squad", false);
        observe(&mut memory, &mut store, &voice, NOW + 30 * 1000);
        assert!(!file.exists(), "under a minute: nothing written");
        observe(&mut memory, &mut store, &voice, NOW + REFRESH_EVERY_MS);
        assert!(file.exists(), "a minute old: written");
        assert_eq!(
            store.get().saved_calls[ME].seen_at_ms,
            NOW + REFRESH_EVERY_MS
        );
        std::fs::remove_file(&file).unwrap();
        observe(&mut memory, &mut store, &voice, NOW + REFRESH_EVERY_MS + 1);
        assert!(!file.exists(), "under a minute since the last write");
        let muted = in_call(VoiceStatus::Connected, "squad", true);
        observe(&mut memory, &mut store, &muted, NOW + REFRESH_EVERY_MS + 2);
        assert!(file.exists(), "a mute is written at once");
        assert!(store.get().saved_calls[ME].muted);
    }

    #[test]
    fn reconnecting_does_not_refresh_the_saved_time() {
        let dir = dir("reconnecting");
        let (mut memory, mut store) = connected(&dir, false);
        let file = dir.join("settings.json");
        std::fs::remove_file(&file).unwrap();
        observe(
            &mut memory,
            &mut store,
            &in_call(VoiceStatus::Reconnecting, "squad", false),
            NOW + 5 * REFRESH_EVERY_MS,
        );
        assert!(!file.exists(), "reconnecting does not refresh");
        assert_eq!(store.get().saved_calls[ME].seen_at_ms, NOW);
    }

    #[test]
    fn a_mute_while_reconnecting_is_saved_at_once_without_refreshing_the_time() {
        let dir = dir("reconnect-mute");
        let (mut memory, mut store) = connected(&dir, false);
        let mut voice = in_call(VoiceStatus::Reconnecting, "squad", true);
        voice.deafened = true;
        observe(&mut memory, &mut store, &voice, NOW + 5 * REFRESH_EVERY_MS);
        let call = relaunch(&dir, ME, NOW).expect("rejoined");
        assert!(call.muted && call.deafened);
        assert_eq!(call.seen_at_ms, NOW);
    }

    #[test]
    fn push_to_talk_isnt_a_mute_while_reconnecting_either() {
        let dir = dir("reconnect-ptt");
        let (mut memory, mut store) = connected(&dir, false);
        store
            .update(|settings| settings.voice.input_mode = InputMode::PushToTalk)
            .unwrap();
        let voice = in_call(VoiceStatus::Reconnecting, "squad", true);
        observe(&mut memory, &mut store, &voice, NOW + 1);
        assert!(!store.get().saved_calls[ME].muted);
    }

    /// The app started again, rejoined `squad` and got connected at `at`.
    fn rejoin(dir: &std::path::Path, at: u64) -> (CallMemory, SettingsStore) {
        let mut store = SettingsStore::load(dir);
        let mut memory = CallMemory::default();
        memory.take(ME, at, &mut store);
        let call = memory.next(at, |_| true).expect("rejoined");
        memory.rejoined(call.room_id);
        for status in [VoiceStatus::Connecting, VoiceStatus::Connected] {
            observe(
                &mut memory,
                &mut store,
                &in_call(status, "squad", false),
                at,
            );
        }
        (memory, store)
    }

    #[test]
    fn a_rejoined_call_that_dies_within_a_minute_is_not_rejoined_again() {
        let dir = dir("loop");
        connected(&dir, false);
        rejoin(&dir, NOW + 1000);
        assert_eq!(relaunch(&dir, ME, NOW + 2000), None);
    }

    #[test]
    fn a_rejoined_call_that_stayed_a_minute_is_rejoined_again() {
        let dir = dir("stayed");
        connected(&dir, false);
        let (mut memory, mut store) = rejoin(&dir, NOW + 1000);
        let later = NOW + 1000 + REFRESH_EVERY_MS;
        let voice = in_call(VoiceStatus::Connected, "squad", false);
        observe(&mut memory, &mut store, &voice, later);
        assert!(relaunch(&dir, ME, later).is_some());
    }

    #[test]
    fn a_join_by_the_user_is_not_marked() {
        let dir = dir("user-join");
        connected(&dir, false);
        let mut store = SettingsStore::load(&dir);
        let mut memory = CallMemory::default();
        memory.rejoined("squad".into());
        // The rejoin failed and the user joined by hand.
        memory.user_joined();
        let voice = in_call(VoiceStatus::Connected, "squad", false);
        observe(&mut memory, &mut store, &voice, NOW + 1000);
        assert_eq!(store.get().saved_calls[ME].rejoined_at_ms, None);
        assert!(relaunch(&dir, ME, NOW + 2000).is_some());
    }

    #[test]
    fn a_dm_call_is_rejoined_only_when_someone_else_is_read_to_be_in_it() {
        assert!(still_going(Ok(true)));
        assert!(!still_going(Ok(false)));
        assert!(!still_going(Err(CoreError::Failed {
            message: "offline".into()
        })));
    }

    #[test]
    fn a_clock_set_back_during_a_call_is_followed() {
        let dir = dir("clock-back");
        let (mut memory, mut store) = connected(&dir, false);
        let earlier = NOW - 60 * REFRESH_EVERY_MS;
        observe(
            &mut memory,
            &mut store,
            &in_call(VoiceStatus::Connected, "squad", false),
            earlier,
        );
        assert_eq!(store.get().saved_calls[ME].seen_at_ms, earlier);
    }

    #[test]
    fn a_seen_time_in_the_future_is_not_fresh() {
        let dir = dir("future");
        let mut store = SettingsStore::load(&dir);
        store
            .update(|settings| {
                settings.saved_calls.insert(
                    ME.into(),
                    SavedCall {
                        room_id: "squad".into(),
                        community_id: Some("c".into()),
                        dm: false,
                        muted: false,
                        deafened: false,
                        seen_at_ms: NOW + REFRESH_EVERY_MS + 1,
                        rejoined_at_ms: None,
                    },
                );
            })
            .unwrap();
        assert_eq!(relaunch(&dir, ME, NOW), None);
    }

    #[test]
    fn a_missing_or_unreadable_seen_time_keeps_the_rest_of_the_settings() {
        let dir = dir("missing");
        let file = dir.join("settings.json");
        std::fs::write(
            &file,
            r#"{"version":4,"close_to_tray":false,"saved_calls":{"https://a.example me":{"room_id":"squad","community_id":"c","dm":false,"muted":false,"deafened":false}}}"#,
        )
        .unwrap();
        let store = SettingsStore::load(&dir);
        assert!(!store.get().close_to_tray, "the rest kept");
        assert_eq!(store.get().saved_calls[ME].seen_at_ms, 0);
        assert_eq!(relaunch(&dir, ME, NOW), None, "old, not fresh");

        std::fs::write(
            &file,
            r#"{"version":4,"close_to_tray":false,"saved_calls":{"https://a.example me":{"room_id":"squad","community_id":"c","dm":false,"muted":false,"deafened":false,"seen_at_ms":"soon"}}}"#,
        )
        .unwrap();
        let store = SettingsStore::load(&dir);
        assert!(!store.get().close_to_tray, "the rest kept");
        assert!(store.get().saved_calls.is_empty());
    }
}

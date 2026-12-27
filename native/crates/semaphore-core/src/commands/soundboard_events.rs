//! Soundboard sounds as events (#1309): which play in this call, when they stop, and who is shown
//! playing one. The rules of the web's `features/voice/soundEvents.ts`, once for desktop and
//! Android; the engine (`MediaEngine::play_sound_event`) supplies the audio.
//!
//! - A press is a POST; the server picks the carrier. `event`: every client plays the file itself,
//!   the sender from the POST's answer and never from the event. `track`: the sender sends it as
//!   before (`play_soundboard`) and everyone else only shows the badge.
//! - One sound a person: a newer one replaces their last. [`MAX_SOUNDS`] overlap.
//! - A sound not ready within [`LATE_AFTER_MS`] of arriving is shown and not played. Volume 0 or a
//!   muted person: shown, not even fetched.
//! - It stops on `soundboardSoundStopped`, on the person leaving, being server muted or timed out,
//!   and all of them when the call ends. Every wait is followed by a look at whether the play is
//!   still there.
//! - An entrance sound (`entrance`) plays for its own sender too, and not for someone I blocked
//!   or with "Play entrance sounds" off. One that arrives during the join is held, played once
//!   the call is up and cut here after [`ENTRANCE_MAX_MS`]: the server's stop is timed for those
//!   who heard it at once.
//! - Timers are effects that sleep, as the sign-in deadline's: they look their play up by number
//!   and do nothing when it's gone.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use semaphore_wire::enums::ErrorCode;
use semaphore_wire::events::ServerEvent;
use semaphore_wire::types as wire;
use semaphore_wire::types::SoundboardSoundPlayedPayloadDtoCarrier as Carrier;

use crate::cache::keys;
use crate::client::{Core, Effect, State};
use crate::entrance::ENTRANCE_MAX_MS;
use crate::model::{PlayingSoundView, SoundboardBlocked, ViewKey, VoiceRoom, VoiceStatus};
use crate::platform::{CoreError, MediaEngine};
use crate::resync::unavailable;

/// A sound that couldn't start within this long of arriving is dropped: out of context is worse
/// than none.
pub const LATE_AFTER_MS: u64 = 2_000;
/// A badge stays at least this long.
pub const BADGE_MIN_MS: u64 = 2_000;
/// Sounds of different people that overlap; one more replaces the oldest.
pub const MAX_SOUNDS: usize = 8;
/// The longest sound that plays (the engine refuses longer): how long my own stays stoppable when
/// its length isn't known here.
pub const MAX_SOUND_MS: u64 = 30_000;
/// How long after joining a call the sounds are read ahead, so the join itself comes first.
pub const PRELOAD_DELAY_MS: u64 = 3_000;
/// How old an entrance may be while this app is still joining its voice channel.
pub const PENDING_ENTRANCE_MS: u64 = 8_000;
/// Encoded sound files kept (and the most read ahead); least recently used goes first.
pub const SOUND_FILES_BYTES: usize = 8 * 1024 * 1024;
/// The server's upload limit: room that must be free to read another sound ahead.
const MAX_FILE_BYTES: usize = 1024 * 1024;
/// Plays remembered, so one delivered twice plays once.
const REMEMBERED_PLAYS: usize = 64;
/// The wait after a 429 that didn't say how long.
const DEFAULT_COOLDOWN_MS: u64 = 1_000;

/// Sound files read this session, by file id.
#[derive(Default)]
pub(crate) struct SoundFiles {
    /// Least recently used first.
    kept: VecDeque<(String, Arc<Vec<u8>>)>,
    bytes: usize,
    /// One read at a time per file: two asking for it share the answer.
    reading: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
}

impl SoundFiles {
    fn get(&mut self, file_id: &str) -> Option<Arc<Vec<u8>>> {
        let at = self.kept.iter().position(|(id, _)| id == file_id)?;
        let entry = self.kept.remove(at)?;
        let bytes = entry.1.clone();
        self.kept.push_back(entry);
        Some(bytes)
    }

    fn insert(&mut self, file_id: String, bytes: Arc<Vec<u8>>) {
        self.remove(&file_id);
        self.bytes += bytes.len();
        self.kept.push_back((file_id, bytes));
        while self.bytes > SOUND_FILES_BYTES {
            let Some((_, oldest)) = self.kept.pop_front() else {
                break;
            };
            self.bytes -= oldest.len();
        }
    }

    fn remove(&mut self, file_id: &str) {
        if let Some(at) = self.kept.iter().position(|(id, _)| id == file_id)
            && let Some((_, bytes)) = self.kept.remove(at)
        {
            self.bytes -= bytes.len();
        }
    }

    fn room_for_another(&self) -> bool {
        self.bytes + MAX_FILE_BYTES <= SOUND_FILES_BYTES
    }
}

/// One person's sound.
struct Play {
    /// Numbers it here, so an effect or a wait can tell it's still the same one.
    seq: u64,
    play_id: String,
    user_id: String,
    sound_id: String,
    file_id: String,
    name: String,
    emoji: Option<String>,
    own: bool,
    entrance: bool,
    /// An entrance held during the join: it ends here, not by the server's stop.
    held: bool,
    /// Sent as my `soundboard` track: the engine's report says when it ends.
    track: bool,
    /// Sounding, here or on my track.
    audible: bool,
    /// Sounding in the engine as an event sound.
    in_engine: bool,
    /// It sounded and is over; only the badge is left.
    finished: bool,
    min_elapsed: bool,
    arrived_ms: u64,
    /// How long it is kept while it doesn't sound here.
    keep_ms: u64,
}

/// An entrance that arrived while this app was still joining its channel.
struct PendingEntrance {
    event: wire::SoundboardSoundPlayedPayloadDto,
    arrived_ms: u64,
    call: u64,
}

/// The call's sounds (`State::w4`): gone with the session.
#[derive(Default)]
pub(crate) struct Sounds {
    /// The `State::call` whose token answered that the server sends events.
    events_call: u64,
    /// The call `plays` belong to.
    plays_call: u64,
    /// Oldest first, one a person.
    plays: Vec<Play>,
    seen: VecDeque<String>,
    /// Bumped by `stop_sound`: a press whose answer hasn't come is stopped when it does.
    stops: u64,
    cooldown_until_ms: u64,
    /// Entrances kept until this app's join finishes.
    pending_entrances: Vec<PendingEntrance>,
}

fn in_call(status: VoiceStatus) -> bool {
    matches!(status, VoiceStatus::Connected | VoiceStatus::Reconnecting)
}

impl State {
    pub(crate) fn set_sound_events(&mut self, call: u64, sounds: bool) {
        if self.call != call {
            return;
        }
        self.w4.sounds.events_call = if sounds { call } else { 0 };
    }

    /// Whether this call's sounds are events.
    pub(crate) fn sound_events(&self) -> bool {
        self.call != 0 && self.w4.sounds.events_call == self.call
    }

    /// The channel call that's up, if it is one.
    fn sound_call(&self) -> Option<(&str, Option<&str>)> {
        match &self.voice.room {
            Some(VoiceRoom::Channel {
                channel_id,
                community_id,
            }) if in_call(self.voice.status) => {
                Some((channel_id.as_str(), community_id.as_deref()))
            }
            _ => None,
        }
    }

    /// The channel this app is still joining, if it is.
    fn joining_channel(&self) -> Option<&str> {
        match &self.voice.room {
            Some(VoiceRoom::Channel { channel_id, .. })
                if self.voice.status == VoiceStatus::Connecting =>
            {
                Some(channel_id.as_str())
            }
            _ => None,
        }
    }

    fn sender_blocked(&self, user_id: &str) -> bool {
        self.cache
            .friends(&keys::op(keys::FRIENDS))
            .is_some_and(|friends| friends.blocked.iter().any(|user| user.id == user_id))
    }

    fn soundboard_volume(&self) -> u32 {
        self.local.soundboard_volume.unwrap_or(100)
    }

    fn server_muted_in_call(&self, user_id: &str) -> bool {
        self.voice
            .room
            .as_ref()
            .and_then(|room| self.room_presence(room))
            .is_some_and(|users| {
                users
                    .into_iter()
                    .any(|user| user.id == user_id && user.is_server_muted)
            })
    }

    /// Why the board is disabled for this community.
    pub(crate) fn soundboard_blocked(&self, community_id: &str) -> Option<SoundboardBlocked> {
        if self.sound_call().and_then(|(_, community)| community) != Some(community_id) {
            return Some(SoundboardBlocked::NotInCall);
        }
        let media = self.media.as_ref();
        // Only a mute a moderator holds now. The engine's `server_muted` stays on after the lift
        // while the mic is still off, which is like my own mute, and a lost right to speak is
        // `CannotSpeak`.
        if self.me_server_muted() {
            return Some(SoundboardBlocked::ServerMuted);
        }
        if media.map_or(self.voice.deafened, |media| media.deafened) {
            return Some(SoundboardBlocked::Deafened);
        }
        if media
            .is_some_and(|media| media.status == VoiceStatus::Connected && !media.local.may_speak)
        {
            return Some(SoundboardBlocked::CannotSpeak);
        }
        None
    }

    pub(crate) fn soundboard_cooldown(&self, now: u64) -> Option<u64> {
        Some(self.w4.sounds.cooldown_until_ms).filter(|until| *until > now)
    }

    /// My sound, while it's still to be stopped.
    pub(crate) fn my_sound(&self) -> Option<&str> {
        self.w4
            .sounds
            .plays
            .iter()
            .find(|play| play.own && !play.finished)
            .map(|play| play.sound_id.as_str())
    }

    pub(crate) fn sounds_playing(&self) -> Vec<PlayingSoundView> {
        self.w4
            .sounds
            .plays
            .iter()
            .map(|play| PlayingSoundView {
                play_id: play.play_id.clone(),
                user_id: play.user_id.clone(),
                name: play.name.clone(),
                emoji: play.emoji.clone(),
            })
            .collect()
    }

    fn sounds_changed(&mut self) {
        self.view_changed(ViewKey::Voice);
        self.soundboard_changed();
    }

    pub(crate) fn soundboard_changed(&mut self) {
        if let Some(VoiceRoom::Channel {
            community_id: Some(community_id),
            ..
        }) = self.voice.room.clone()
        {
            self.view_changed(ViewKey::Soundboard { community_id });
        }
    }

    fn play_index(&self, seq: u64) -> Option<usize> {
        self.w4.sounds.plays.iter().position(|play| play.seq == seq)
    }

    /// Takes a play out and silences it. `replaced_by_track`: my next `soundboard` track sound
    /// takes this one's place in the engine, so there's nothing to stop (and a late stop would
    /// take the new one).
    fn remove_play(&mut self, at: usize, replaced_by_track: bool) {
        let play = self.w4.sounds.plays.remove(at);
        if play.in_engine {
            self.push_effect(Effect::StopSound(play.play_id));
        } else if play.track && play.audible && !replaced_by_track {
            self.push_effect(Effect::StopSoundTrack);
        }
    }

    fn stop_users_sound(&mut self, user_id: &str) {
        if let Some(at) = self
            .w4
            .sounds
            .plays
            .iter()
            .position(|play| play.user_id == user_id)
        {
            self.remove_play(at, false);
            self.sounds_changed();
        }
    }

    /// Records a play and starts what it needs: `own` from the POST's answer, the rest from the
    /// event. Returns its number; `None` when it was here already.
    fn add_play(
        &mut self,
        event: &wire::SoundboardSoundPlayedPayloadDto,
        own: bool,
        now: u64,
    ) -> Option<u64> {
        if self.w4.sounds.seen.contains(&event.play_id) {
            return None;
        }
        if self.w4.sounds.seen.len() == REMEMBERED_PLAYS {
            self.w4.sounds.seen.pop_front();
        }
        self.w4.sounds.seen.push_back(event.play_id.clone());
        let track = event.carrier == Carrier::Track;
        if let Some(at) = self
            .w4
            .sounds
            .plays
            .iter()
            .position(|play| play.user_id == event.user_id)
        {
            self.remove_play(at, own && track);
        }
        // Never reused, not even by the next session: a timer of this one may still be running.
        let seq = self.next_change();
        self.w4.sounds.plays_call = self.call;
        self.w4.sounds.plays.push(Play {
            seq,
            play_id: event.play_id.clone(),
            user_id: event.user_id.clone(),
            sound_id: event.sound_id.clone(),
            file_id: event.file_id.clone(),
            name: event.name.clone(),
            emoji: event.emoji.clone().filter(|emoji| !emoji.is_empty()),
            own,
            entrance: event.entrance == Some(true),
            held: false,
            track: own && track,
            audible: false,
            in_engine: false,
            finished: false,
            min_elapsed: false,
            arrived_ms: now,
            // Everyone else hears my press even when I don't, so Stop must outlast the badge.
            keep_ms: match (own && !track, event.entrance == Some(true)) {
                (true, true) => ENTRANCE_MAX_MS,
                (true, false) => MAX_SOUND_MS,
                (false, _) => BADGE_MIN_MS,
            },
        });
        self.push_effect(Effect::SoundBadge(seq));
        self.sounds_changed();
        Some(seq)
    }

    /// The events that play a sound, or stop one.
    pub(crate) fn w4_sound_event(&mut self, event: &ServerEvent, now: u64) {
        match event {
            ServerEvent::SoundboardSoundPlayed(played) => self.on_sound_played(played, now, false),
            // A held entrance has its own end.
            ServerEvent::SoundboardSoundStopped(stopped) => {
                if self.sound_call().map(|(channel, _)| channel)
                    == Some(stopped.channel_id.as_str())
                    && self.w4.sounds.plays.iter().any(|play| {
                        play.play_id == stopped.play_id
                            && play.user_id == stopped.user_id
                            && !play.held
                    })
                {
                    self.stop_users_sound(&stopped.user_id);
                }
            }
            ServerEvent::VoiceChannelUserLeft(left) => {
                self.w4.sounds.pending_entrances.retain(|pending| {
                    !(pending.event.channel_id == left.channel_id
                        && pending.event.user_id == left.user_id)
                });
                if self.sound_call().map(|(channel, _)| channel) == Some(left.channel_id.as_str()) {
                    self.stop_users_sound(&left.user_id);
                }
            }
            ServerEvent::VoiceChannelUserUpdated(updated) => {
                if updated.user.is_server_muted {
                    self.w4.sounds.pending_entrances.retain(|pending| {
                        !(pending.event.channel_id == updated.channel_id
                            && pending.event.user_id == updated.user_id)
                    });
                    if self.sound_call().map(|(channel, _)| channel)
                        == Some(updated.channel_id.as_str())
                    {
                        self.stop_users_sound(&updated.user_id);
                    }
                }
            }
            ServerEvent::UserTimedOut(timed_out) => {
                self.w4.sounds.pending_entrances.retain(|pending| {
                    !(pending.event.community_id == timed_out.community_id
                        && pending.event.user_id == timed_out.user_id)
                });
                if self.sound_call().and_then(|(_, community)| community)
                    == Some(timed_out.community_id.as_str())
                {
                    self.stop_users_sound(&timed_out.user_id);
                }
            }
            // A deleted sound's file is dropped (one playing finishes); a new one is read ahead.
            ServerEvent::SoundboardSoundDeleted(sound) => {
                let file_id = self
                    .cache
                    .soundboard(&keys::scoped(keys::SOUNDBOARD, &sound.community_id))
                    .and_then(|sounds| sounds.iter().find(|s| s.id == sound.sound_id))
                    .map(|sound| sound.file_id.clone());
                if let Some(file_id) = file_id {
                    self.w4.sound_files.remove(&file_id);
                }
            }
            ServerEvent::SoundboardSoundCreated(sound)
                if self.sound_events()
                    && self.sound_call().and_then(|(_, community)| community)
                        == Some(sound.community_id.as_str()) =>
            {
                self.push_effect(Effect::PreloadSounds {
                    call: self.call,
                    delay_ms: 0,
                });
            }
            _ => {}
        }
    }

    /// An entrance kept while joining: only the same channel, the same call, and each once.
    fn remember_pending_entrance(
        &mut self,
        event: &wire::SoundboardSoundPlayedPayloadDto,
        now: u64,
    ) {
        if self
            .w4
            .sounds
            .pending_entrances
            .iter()
            .any(|pending| pending.event.play_id == event.play_id)
        {
            return;
        }
        self.w4.sounds.pending_entrances.push(PendingEntrance {
            event: event.clone(),
            arrived_ms: now,
            call: self.call,
        });
    }

    /// Plays kept entrances once the call is up, if they are at most eight seconds old.
    fn w4_pending_entrances(&mut self) {
        if self.w4.sounds.pending_entrances.is_empty() {
            return;
        }
        let now = self.w4_platform.now_ms;
        let joining = self.joining_channel().map(str::to_owned);
        if !in_call(self.voice.status) {
            if self.sound_events()
                && let Some(channel) = joining
            {
                let call = self.call;
                self.w4
                    .sounds
                    .pending_entrances
                    .retain(|pending| pending.call == call && pending.event.channel_id == channel);
            } else {
                self.w4.sounds.pending_entrances.clear();
            }
            return;
        }
        let Some((channel, _)) = self
            .sound_call()
            .map(|(channel, community)| (channel.to_owned(), community))
        else {
            self.w4.sounds.pending_entrances.clear();
            return;
        };
        let pending = std::mem::take(&mut self.w4.sounds.pending_entrances);
        for entry in pending {
            if entry.call == self.call
                && entry.event.channel_id == channel
                && now.saturating_sub(entry.arrived_ms) <= PENDING_ENTRANCE_MS
            {
                self.on_sound_played(&entry.event, now, true);
            }
        }
    }

    /// `soundboardSoundPlayed`: someone else's, in the call I'm in, or an entrance sound.
    fn on_sound_played(
        &mut self,
        event: &wire::SoundboardSoundPlayedPayloadDto,
        now: u64,
        held: bool,
    ) {
        if !self.sound_events() {
            return;
        }
        let entrance = event.entrance == Some(true);
        if self.sound_call().map(|(channel, _)| channel) != Some(event.channel_id.as_str()) {
            if entrance && self.joining_channel() == Some(event.channel_id.as_str()) {
                self.remember_pending_entrance(event, now);
            }
            return;
        }
        if entrance && self.sender_blocked(&event.user_id) {
            return;
        }
        let own = entrance && event.user_id == self.me_id();
        if !own && event.user_id == self.me_id() {
            return;
        }
        if self.server_muted_in_call(&event.user_id) {
            return;
        }
        let Some(seq) = self.add_play(event, own, now) else {
            return;
        };
        if let Some(at) = self.play_index(seq) {
            self.w4.sounds.plays[at].held = held;
        }
        if event.carrier == Carrier::Event
            && self.soundboard_volume() > 0
            && (own || !self.local.soundboard_muted.contains(&event.user_id))
            && (!entrance || self.local.entrance_sounds_on)
        {
            self.push_effect(Effect::PlaySound(seq));
        }
    }

    /// "Play entrance sounds" went off: the ones sounding go quiet. The badge, and my Stop for
    /// the others, stay as long as they would have.
    pub(crate) fn silence_entrances(&mut self) {
        let mut stopped = Vec::new();
        for play in &mut self.w4.sounds.plays {
            if play.entrance && play.in_engine {
                play.in_engine = false;
                stopped.push(play.play_id.clone());
            }
        }
        for play_id in stopped {
            self.push_effect(Effect::StopSound(play_id));
        }
    }

    /// The entrance of someone I blocked while it was here goes, badge and all.
    fn drop_blocked_entrances(&mut self) {
        while let Some(at) = self
            .w4
            .sounds
            .plays
            .iter()
            .position(|play| play.entrance && !play.own && self.sender_blocked(&play.user_id))
        {
            self.remove_play(at, false);
            self.sounds_changed();
        }
    }

    /// Runs after every change: a call that's over takes its sounds with it.
    pub(crate) fn w4_sounds(&mut self) {
        self.w4_pending_entrances();
        self.drop_blocked_entrances();
        if self.w4.sounds.plays.is_empty()
            || (self.w4.sounds.plays_call == self.call && in_call(self.voice.status))
        {
            return;
        }
        while !self.w4.sounds.plays.is_empty() {
            self.remove_play(0, false);
        }
        self.view_changed(ViewKey::Voice);
    }

    /// The engine says my `soundboard` track's sound is over.
    pub(crate) fn sound_track_ended(&mut self, sound_id: &str) {
        if let Some(at) = self
            .w4
            .sounds
            .plays
            .iter()
            .position(|play| play.track && play.audible && play.sound_id == sound_id)
        {
            let seq = self.w4.sounds.plays[at].seq;
            self.play_ended(seq);
        }
    }

    fn play_ended(&mut self, seq: u64) {
        let Some(at) = self.play_index(seq) else {
            return;
        };
        let play = &mut self.w4.sounds.plays[at];
        play.audible = false;
        play.in_engine = false;
        play.finished = true;
        if play.min_elapsed {
            self.w4.sounds.plays.remove(at);
        }
        self.sounds_changed();
    }

    /// Reads the call's sounds ahead, a little after the join.
    pub(crate) fn preload_sounds_soon(&mut self) {
        if self.sound_events() {
            self.push_effect(Effect::PreloadSounds {
                call: self.call,
                delay_ms: PRELOAD_DELAY_MS,
            });
        }
    }
}

async fn wait(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

impl Core {
    /// The soundboard's overall volume on this device, 0 to 100. 0 means off: nothing is fetched.
    /// The host stores it and hands it over at start and on a change.
    pub fn set_soundboard_volume(&self, percent: u32) {
        let percent = percent.min(100);
        self.write(|state, _| {
            state.local.soundboard_volume = Some(percent);
        });
        if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
            media.set_soundboard_volume(percent);
        }
    }

    /// "Mute soundboard" for one person, on this device. Stored by the host, as the volume. It is
    /// kept per device, so it can name my own account (muted from another one here): that one is
    /// never muted in the engine, as there is no switch on myself to take it back.
    pub fn set_soundboard_muted(&self, user_id: String, muted: bool) {
        let mine = self.write(|state, _| {
            if muted {
                state.local.soundboard_muted.insert(user_id.clone());
            } else {
                state.local.soundboard_muted.remove(&user_id);
            }
            state.view_changed(ViewKey::Voice);
            state.me_id() == user_id
        });
        if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
            media.set_soundboard_muted(user_id, muted && !mine);
        }
    }

    /// Who this user muted the soundboard of, by user id.
    pub fn soundboard_muted(&self) -> std::collections::HashSet<String> {
        self.read(|state| state.local.soundboard_muted.iter().cloned().collect())
    }

    /// A sound's file, from the session's copies or the server.
    pub(crate) async fn sound_file(&self, file_id: &str) -> Result<Arc<Vec<u8>>, CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("the soundboard"))?
            .clone();
        let ended = || unavailable("the soundboard after the session ended");
        let (kept, reading, epoch) = self.write(|state, _| {
            let kept = state.w4.sound_files.get(file_id);
            let reading = kept.is_none().then(|| {
                state
                    .w4
                    .sound_files
                    .reading
                    .entry(file_id.to_owned())
                    .or_default()
                    .clone()
            });
            (kept, reading, state.session_epoch)
        });
        if let Some(bytes) = kept {
            return Ok(bytes);
        }
        let reading = reading.unwrap_or_default();
        let _one = reading.lock().await;
        if let Some(bytes) = self.write(|state, _| state.w4.sound_files.get(file_id)) {
            return Ok(bytes);
        }
        if self.read(|state| state.session_epoch != epoch) {
            return Err(ended());
        }
        let read = services
            .backend
            .file_controller_get_file(file_id.to_owned())
            .await
            .map_err(|error| self.backend_failed(error));
        self.write(|state, _| {
            // The session it was read for may have ended meanwhile: then it's dropped.
            if state.session_epoch != epoch {
                return Err(ended());
            }
            state.w4.sound_files.reading.remove(file_id);
            let bytes = Arc::new(read?);
            state
                .w4
                .sound_files
                .insert(file_id.to_owned(), bytes.clone());
            Ok(bytes)
        })
    }

    /// A press in a call whose sounds are events: POST, then play by the carrier the server chose.
    pub(crate) async fn play_sound_event(
        &self,
        channel_id: String,
        community_id: String,
        sound_id: String,
        media: Arc<dyn MediaEngine>,
    ) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("the soundboard"))?
            .clone();
        let can_send_track = media.can_send_soundboard_track();
        let body = wire::PlaySoundboardSoundDto {
            can_send_track: Some(can_send_track),
            sound_id: sound_id.parse().map_err(|_| CoreError::Failed {
                message: "That sound isn't on this community's soundboard".into(),
            })?,
        };
        let Some((call, stops, epoch)) = self.write(|state, now| {
            // Waiting out a 429: the board's buttons are off.
            if state.soundboard_cooldown(now).is_some() {
                return None;
            }
            state.w4.sound_error = None;
            state.view_changed(ViewKey::Soundboard {
                community_id: community_id.clone(),
            });
            Some((state.call, state.w4.sounds.stops, state.session_epoch))
        }) else {
            return Ok(());
        };
        let press = || {
            services
                .backend
                .soundboard_controller_play_sound(channel_id.clone(), body.clone())
        };
        let mut played = press().await;
        // Presence can lapse while still in the call: refresh it and press once more, as the web.
        if matches!(&played, Err(error) if error.code == ErrorCode::SoundboardNotInCall) {
            let wanted = || {
                self.read(|state| {
                    state.session_epoch == epoch
                        && state.call == call
                        && state.sound_call().is_some()
                        && state.w4.sounds.stops == stops
                })
            };
            if !wanted() {
                return Ok(());
            }
            let refreshed = services
                .backend
                .voice_presence_controller_refresh_presence(channel_id.clone())
                .await;
            if !wanted() {
                return Ok(());
            }
            played = match refreshed {
                Ok(_) => press().await,
                Err(error) => Err(error),
            };
            // A refusal about a call I've left says nothing.
            if played.is_err() && !wanted() {
                return Ok(());
            }
        }
        let played = match played {
            Ok(played) => played,
            Err(error) if error.status == 429 => {
                self.write(|state, now| {
                    if state.session_epoch != epoch {
                        return;
                    }
                    let until = now + error.retry_after_ms.unwrap_or(DEFAULT_COOLDOWN_MS);
                    state.w4.sounds.cooldown_until_ms = until;
                    state.push_effect(Effect::SoundCooldownEnds(until));
                    state.soundboard_changed();
                });
                return Ok(());
            }
            Err(error) => {
                let error = self.backend_refused(error);
                self.sound_failed(&community_id, epoch, &error);
                return Err(error);
            }
        };
        let seq = self.write(|state, now| {
            if state.session_epoch != epoch || state.call != call || state.sound_call().is_none() {
                return None;
            }
            // Stopped before the answer came: the others are hearing it.
            if state.w4.sounds.stops != stops {
                state.push_effect(Effect::PostSoundStop {
                    channel_id: channel_id.clone(),
                    play_id: played.play_id.clone(),
                });
                return None;
            }
            state.add_play(&played, true, now)
        });
        let Some(seq) = seq else {
            return Ok(());
        };
        let result = match played.carrier {
            Carrier::Track => self.send_sound_track(seq, media).await,
            Carrier::Event => {
                if self.read(|state| state.soundboard_volume() == 0) {
                    Ok(())
                } else {
                    self.start_event_sound(seq).await
                }
            }
        };
        if let Err(error) = &result {
            self.sound_failed(&community_id, epoch, error);
        }
        result
    }

    fn sound_failed(&self, community_id: &str, epoch: u64, error: &CoreError) {
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            state.w4.sound_error = Some((community_id.to_owned(), error.view()));
            state.view_changed(ViewKey::Soundboard {
                community_id: community_id.to_owned(),
            });
        });
    }

    /// My press on the `track` carrier: the old way.
    async fn send_sound_track(
        &self,
        seq: u64,
        media: Arc<dyn MediaEngine>,
    ) -> Result<(), CoreError> {
        let Some((sound_id, file_id)) = self.read(|state| {
            let play = &state.w4.sounds.plays[state.play_index(seq)?];
            Some((play.sound_id.clone(), play.file_id.clone()))
        }) else {
            return Ok(());
        };
        let bytes = self.sound_file(&file_id).await;
        let result = async {
            let bytes = bytes?;
            let current = self.write(|state, _| {
                let at = state.play_index(seq);
                if let Some(at) = at {
                    state.w4.sounds.plays[at].audible = true;
                }
                at.is_some()
            });
            if current {
                media.play_soundboard(sound_id, bytes.to_vec()).await?;
            }
            Ok(())
        }
        .await;
        self.write(|state, _| match (state.play_index(seq), &result) {
            // In case the engine's report of its end is missed.
            (Some(_), Ok(())) => state.push_effect(Effect::SoundEnds(seq, MAX_SOUND_MS)),
            (Some(at), Err(_)) => {
                state.w4.sounds.plays.remove(at);
                state.sounds_changed();
            }
            (None, _) => {}
        });
        result
    }

    /// Fetches and starts an event sound. A failure leaves the badge alone.
    pub(crate) async fn start_event_sound(&self, seq: u64) -> Result<(), CoreError> {
        let Some(media) = self.services().and_then(|services| services.media.clone()) else {
            return Ok(());
        };
        let Some((play_id, user_id, file_id, arrived, unmute)) = self.read(|state| {
            let play = &state.w4.sounds.plays[state.play_index(seq)?];
            Some((
                play.play_id.clone(),
                play.user_id.clone(),
                play.file_id.clone(),
                play.arrived_ms,
                play.own && state.local.soundboard_muted.contains(&play.user_id),
            ))
        }) else {
            return Ok(());
        };
        // A mute handed over before the sign-in said who I am reached the engine: taken back.
        if unmute {
            media.set_soundboard_muted(user_id.clone(), false);
        }
        let started = async {
            let bytes = self.sound_file(&file_id).await?;
            let late = self.now_ms().saturating_sub(arrived);
            // Stopped, replaced or left meanwhile, switched off, or too late.
            let unwanted = self.read(|state| {
                state.play_index(seq).is_none_or(|at| {
                    state.w4.sounds.plays[at].entrance && !state.local.entrance_sounds_on
                })
            });
            if late > LATE_AFTER_MS || unwanted {
                return Ok(None);
            }
            media
                .play_sound_event(
                    play_id.clone(),
                    user_id,
                    file_id.clone(),
                    bytes.to_vec(),
                    LATE_AFTER_MS - late,
                )
                .await
        }
        .await;
        match started {
            Ok(Some(ms)) => {
                let gone = self.write(|state, _| {
                    if state.play_index(seq).is_none() {
                        return true;
                    }
                    // Switched off while the engine was starting it: it counts as sounding, for
                    // its badge, and is stopped there.
                    let off = state.play_index(seq).is_some_and(|at| {
                        state.w4.sounds.plays[at].entrance && !state.local.entrance_sounds_on
                    });
                    let playing = state.w4.sounds.plays.iter().filter(|p| p.in_engine).count();
                    if !off
                        && playing >= MAX_SOUNDS
                        && let Some(oldest) = state.w4.sounds.plays.iter().position(|p| p.in_engine)
                    {
                        state.remove_play(oldest, false);
                    }
                    if let Some(at) = state.play_index(seq) {
                        let play = &mut state.w4.sounds.plays[at];
                        play.audible = true;
                        play.in_engine = !off;
                        play.keep_ms = u64::from(ms).max(BADGE_MIN_MS);
                        let held = play.held;
                        state.push_effect(Effect::SoundEnds(seq, u64::from(ms)));
                        if held {
                            state.push_effect(Effect::CutSound(seq));
                        }
                        state.sounds_changed();
                    }
                    off
                });
                // Stopped or switched off while the engine was starting it.
                if gone {
                    media.stop_sound_event(play_id);
                }
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(error) => {
                // Stopped or left meanwhile: nothing went wrong that anyone should hear about.
                if self.read(|state| state.play_index(seq).is_none()) {
                    return Ok(());
                }
                log::warn!("a soundboard sound didn't play: {error}");
                Err(error)
            }
        }
    }

    pub(crate) async fn run_sound_badge(&self, seq: u64) {
        wait(BADGE_MIN_MS).await;
        let more = self.write(|state, _| {
            let at = state.play_index(seq)?;
            let play = &mut state.w4.sounds.plays[at];
            play.min_elapsed = true;
            if play.audible {
                return None;
            }
            if !play.finished && play.keep_ms > BADGE_MIN_MS {
                return Some(play.keep_ms - BADGE_MIN_MS);
            }
            state.w4.sounds.plays.remove(at);
            state.sounds_changed();
            None
        });
        let Some(more) = more else {
            return;
        };
        wait(more).await;
        self.write(|state, _| {
            if let Some(at) = state.play_index(seq)
                && !state.w4.sounds.plays[at].audible
            {
                state.w4.sounds.plays.remove(at);
                state.sounds_changed();
            }
        });
    }

    pub(crate) async fn run_sound_end(&self, seq: u64, ms: u64) {
        wait(ms).await;
        self.write(|state, _| {
            // Ended already (the engine said so first).
            if state
                .play_index(seq)
                .is_some_and(|at| state.w4.sounds.plays[at].audible)
            {
                state.play_ended(seq);
            }
        });
    }

    /// A held entrance that is still sounding at the server's limit is stopped here.
    pub(crate) async fn run_sound_cut(&self, seq: u64) {
        wait(ENTRANCE_MAX_MS).await;
        self.write(|state, _| {
            if let Some(at) = state.play_index(seq)
                && state.w4.sounds.plays[at].audible
            {
                state.remove_play(at, false);
                state.sounds_changed();
            }
        });
    }

    pub(crate) async fn run_sound_cooldown(&self, until: u64) {
        wait(until.saturating_sub(self.now_ms())).await;
        self.write(|state, _| {
            if state.w4.sounds.cooldown_until_ms == until {
                state.w4.sounds.cooldown_until_ms = 0;
                state.soundboard_changed();
            }
        });
    }

    /// Stops my sound, here and for everyone.
    pub(crate) fn stop_my_sound_event(&self) {
        self.write(|state, _| {
            state.w4.sounds.stops += 1;
            let Some(at) = state.w4.sounds.plays.iter().position(|play| play.own) else {
                return;
            };
            let play_id = state.w4.sounds.plays[at].play_id.clone();
            if let Some((channel_id, _)) = state.sound_call() {
                let channel_id = channel_id.to_owned();
                state.push_effect(Effect::PostSoundStop {
                    channel_id,
                    play_id,
                });
            }
            state.remove_play(at, false);
            state.sounds_changed();
        });
    }

    pub(crate) async fn post_sound_stop(&self, channel_id: String, play_id: String) {
        let Some(services) = self.services() else {
            return;
        };
        let Ok(play_id) = play_id.parse() else {
            return;
        };
        if let Err(error) = services
            .backend
            .soundboard_controller_stop_sound(channel_id, wire::StopSoundboardSoundDto { play_id })
            .await
        {
            log::warn!("stopping a soundboard sound for the call failed: {error}");
            self.backend_failed(error);
        }
    }

    /// Reads the call's community's sounds and their files, one at a time, while there's room.
    pub(crate) async fn preload_sounds(&self, call: u64, delay_ms: u64) {
        if delay_ms > 0 {
            wait(delay_ms).await;
        }
        let community = || {
            self.read(|state| {
                (state.call == call && state.sound_events() && state.soundboard_volume() > 0)
                    .then(|| state.sound_call().and_then(|(_, community)| community))
                    .flatten()
                    .map(str::to_owned)
            })
        };
        let Some(community_id) = community() else {
            return;
        };
        let Some(services) = self.services() else {
            return;
        };
        let sounds = match services
            .backend
            .soundboard_controller_list_community_sounds(community_id)
            .await
        {
            Ok(sounds) => sounds,
            // No right to read the list: sounds are fetched when played.
            Err(error) => {
                log::debug!("soundboard preload skipped: {error}");
                self.backend_failed(error);
                return;
            }
        };
        for sound in sounds {
            if community().is_none() || !self.read(|state| state.w4.sound_files.room_for_another())
            {
                return;
            }
            if let Err(error) = self.sound_file(&sound.file_id).await {
                log::debug!("a soundboard sound wasn't preloaded: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kept_files_stay_under_their_limit_and_drop_the_least_recently_used() {
        let mut files = SoundFiles::default();
        let file = Arc::new(vec![0u8; MAX_FILE_BYTES]);
        for n in 0..8 {
            assert!(files.room_for_another());
            files.insert(format!("f{n}"), file.clone());
        }
        assert!(!files.room_for_another());
        assert!(files.get("f0").is_some(), "used again, so kept");
        files.insert("f8".into(), file.clone());
        assert!(files.get("f1").is_none());
        assert!(files.get("f0").is_some() && files.get("f8").is_some());
        assert_eq!(files.bytes, SOUND_FILES_BYTES);
        files.insert("f8".into(), file);
        files.remove("f0");
        files.remove("nothing");
        assert_eq!(files.bytes, SOUND_FILES_BYTES - MAX_FILE_BYTES);
    }
}

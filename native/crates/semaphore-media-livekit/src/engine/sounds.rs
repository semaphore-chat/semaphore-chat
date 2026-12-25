//! The soundboard and the sounds of events.

use super::*;

pub(super) struct PlayingSound {
    id: u64,
    pub(super) sound_id: String,
    task: JoinHandle<()>,
}

/// How long after publishing the `soundboard` track its first clip starts.
const SOUNDBOARD_SUBSCRIBE_WAIT: Duration = Duration::from_millis(500);

/// One event sound: asked for (`task` is `None` while it is decoded) or playing.
pub(super) struct EventSound {
    ticket: u64,
    task: Option<JoinHandle<()>>,
}

/// The mixer's key for an event sound: no LiveKit sid looks like it.
fn event_input(play_id: &str) -> String {
    format!("\u{1}event:{play_id}")
}

/// The mixer's key and identity for our own soundboard: no LiveKit sid or identity looks like it.
const SOUNDBOARD_MONITOR: &str = "\u{1}soundboard";

/// The web's soundboard track: `Source.Unknown`, found by its name; no DTX or RED, as there.
async fn publish_soundboard(room: &Room, source: NativeAudioSource) -> Result<(), String> {
    let track =
        LocalAudioTrack::create_audio_track(soundboard::TRACK_NAME, RtcAudioSource::Native(source));
    room.local_participant()
        .publish_track(
            LocalTrack::Audio(track),
            TrackPublishOptions {
                source: TrackSource::Unknown,
                dtx: false,
                red: false,
                ..Default::default()
            },
        )
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn soundboard_published(room: &Room) -> bool {
    room.local_participant()
        .track_publications()
        .values()
        .any(|publication| publication.name() == soundboard::TRACK_NAME)
}

/// The soundboard, and what the debug panel reads.
impl Inner {
    pub(super) fn soundboard_generation(&self) -> u64 {
        let _playing = lock(&self.soundboard);
        self.soundboard_generation.load(Ordering::SeqCst)
    }

    /// Publishes the `soundboard` track into `room` unless it's there already, or `room` goes
    /// first: then the next one's setup does.
    pub(super) async fn ensure_soundboard_track(
        &self,
        room: &Arc<Room>,
        source: NativeAudioSource,
    ) -> Result<(), String> {
        let _once = self.soundboard_publish.lock().await;
        if soundboard_published(room) {
            return Ok(());
        }
        let publish = async {
            self.held(TestPoint::SoundboardPublish).await;
            publish_soundboard(room, source).await
        };
        self.while_in(room, publish).await.unwrap_or(Ok(()))
    }

    /// Stops what plays and cancels a play still starting. True if one was playing.
    pub(super) fn cancel_soundboard(&self) -> bool {
        let mut playing = lock(&self.soundboard);
        self.soundboard_generation.fetch_add(1, Ordering::SeqCst);
        let Some(stopped) = playing.take() else {
            return false;
        };
        stopped.task.abort();
        self.mixer.remove_input(SOUNDBOARD_MONITOR);
        true
    }

    /// `generation` is `soundboard_generation()` when the play was asked for.
    pub(super) async fn play_soundboard(
        self: Arc<Self>,
        generation: u64,
        sound_id: String,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        let _one_at_a_time = self.soundboard_ops.lock().await;
        let room = self.current_room().ok_or("not in a call")?;
        let cached = lock(&self.sounds).get(&sound_id);
        let sound = match cached {
            Some(sound) => sound,
            None => {
                let decoder = self.sound_decoder.clone();
                let sound = tokio::task::spawn_blocking(move || {
                    soundboard::decode(&bytes, decoder.as_deref())
                })
                .await
                .map_err(|error| error.to_string())??;
                lock(&self.sounds).insert(sound_id.clone(), sound.clone());
                sound
            }
        };
        let source = {
            let mut source = lock(&self.soundboard_source);
            // Decoding can outlast the call, whose end drops this source.
            if self
                .current_room()
                .is_none_or(|current| !Arc::ptr_eq(&current, &room))
            {
                return Err("the call ended while the sound was starting".into());
            }
            source
                .get_or_insert_with(|| {
                    // 100 ms of queue, as the mic: the pacing is ours, so it stays near empty.
                    NativeAudioSource::new(AudioSourceOptions::default(), SAMPLE_RATE, 1, 100)
                })
                .clone()
        };
        let fresh = !soundboard_published(&room);
        self.ensure_soundboard_track(&room, source.clone())
            .await
            .map_err(|error| format!("the call refused the soundboard: {error}"))?;
        // Listeners subscribe to a new track before the clip starts, or lose its beginning. The
        // checks below see a stop or a leave that came during the wait.
        if fresh {
            tokio::time::sleep(SOUNDBOARD_SUBSCRIBE_WAIT).await;
        }
        {
            // The checks, the start and the record all under this lock, which a stop and a leave
            // (`clear_media`) take too: either they see this sound and stop it, or it sees them.
            // Held while spawning, too, so a sound that ends at once can't end before it's
            // recorded.
            let mut playing = lock(&self.soundboard);
            if self
                .current_room()
                .is_none_or(|current| !Arc::ptr_eq(&current, &room))
            {
                return Err("the call ended while the sound was starting".into());
            }
            if self.soundboard_generation.load(Ordering::SeqCst) != generation {
                // Stopped before it started: that's what was asked for.
                return Ok(());
            }
            if let Some(previous) = playing.take() {
                previous.task.abort();
            }
            let id = self.next_sound.fetch_add(1, Ordering::Relaxed);
            let monitor = self.mixer.add_input(
                SOUNDBOARD_MONITOR,
                SOUNDBOARD_MONITOR,
                AudioSource::Soundboard,
            );
            let weak = self.me.clone();
            let task = self.runtime.handle().spawn(async move {
                soundboard::play(source, sound, monitor).await;
                if let Some(inner) = weak.upgrade() {
                    inner.sound_ended(id);
                }
            });
            *playing = Some(PlayingSound { id, sound_id, task });
        }
        self.publish_snapshot();
        Ok(())
    }

    pub(super) fn stop_soundboard(&self) {
        if self.cancel_soundboard() {
            self.publish_snapshot();
        }
    }

    /// Notes that `play_id` is to play, and returns what tells this ask from a later one.
    /// `None` when it is here already.
    pub(super) fn expect_sound(&self, play_id: &str) -> Option<u64> {
        let mut sounds = lock(&self.event_sounds);
        if sounds.contains_key(play_id) {
            return None;
        }
        let ticket = self.next_sound.fetch_add(1, Ordering::Relaxed);
        sounds.insert(play_id.to_owned(), EventSound { ticket, task: None });
        Some(ticket)
    }

    pub(super) fn stop_sound_event(&self, play_id: &str) {
        let mut sounds = lock(&self.event_sounds);
        if let Some(sound) = sounds.remove(play_id) {
            if let Some(task) = sound.task {
                task.abort();
            }
            self.mixer.remove_input(&event_input(play_id));
        }
    }

    pub(super) fn cancel_event_sounds(&self) {
        let mut sounds = lock(&self.event_sounds);
        for (play_id, sound) in sounds.drain() {
            if let Some(task) = sound.task {
                task.abort();
            }
            self.mixer.remove_input(&event_input(&play_id));
        }
    }

    /// Decodes and starts one event's sound into the mixer alone, unless it was stopped, the call
    /// ended or `deadline` passed meanwhile.
    pub(super) async fn play_sound_event(
        self: Arc<Self>,
        ticket: u64,
        play_id: String,
        identity: String,
        file_id: String,
        bytes: Vec<u8>,
        deadline: Instant,
    ) -> Result<Option<u32>, String> {
        let cached = lock(&self.sounds).get(&file_id);
        let decoded = match cached {
            Some(sound) => Ok(sound),
            None => {
                let decoder = self.sound_decoder.clone();
                tokio::task::spawn_blocking(move || soundboard::decode(&bytes, decoder.as_deref()))
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|decoded| decoded)
                    .inspect(|sound| lock(&self.sounds).insert(file_id, sound.clone()))
            }
        };
        // The checks and the start under the lock a stop and a leave take too.
        let mut sounds = lock(&self.event_sounds);
        let std::collections::hash_map::Entry::Occupied(mut entry) = sounds.entry(play_id.clone())
        else {
            return Ok(None);
        };
        if entry.get().ticket != ticket {
            return Ok(None);
        }
        let sound = match decoded {
            Ok(sound) => sound,
            Err(error) => {
                entry.remove();
                return Err(error);
            }
        };
        if lock(&self.session).is_none() || Instant::now() > deadline {
            entry.remove();
            return Ok(None);
        }
        let ms = (sound.len() as u64 * 1000 / u64::from(SAMPLE_RATE)) as u32;
        let key = event_input(&play_id);
        let input = self
            .mixer
            .add_input(&key, &identity, AudioSource::Soundboard);
        let weak = self.me.clone();
        entry.get_mut().task = Some(self.runtime.handle().spawn(async move {
            soundboard::play_local(sound, input).await;
            if let Some(inner) = weak.upgrade() {
                let mut sounds = lock(&inner.event_sounds);
                if sounds
                    .get(&play_id)
                    .is_some_and(|sound| sound.ticket == ticket)
                {
                    sounds.remove(&play_id);
                    inner.mixer.remove_input(&key);
                }
            }
        }));
        Ok(Some(ms))
    }

    fn sound_ended(&self, id: u64) {
        let ended = {
            let mut playing = lock(&self.soundboard);
            if playing.as_ref().is_some_and(|playing| playing.id == id) {
                playing.take()
            } else {
                None
            }
        };
        if ended.is_some() {
            self.mixer.remove_input(SOUNDBOARD_MONITOR);
            self.publish_snapshot();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The soundboard's track (source `unknown`) is in the grant only for a member who may speak.
    #[test]
    fn the_soundboard_follows_the_grant_like_every_source() {
        let grant =
            |can_publish, sources: &[ProtoSource]| livekit_protocol::ParticipantPermission {
                can_publish,
                can_publish_sources: sources.iter().map(|source| *source as i32).collect(),
                ..Default::default()
            };
        let allowed = |permission: &livekit_protocol::ParticipantPermission| {
            may_publish_source(Some(permission), TrackSource::Unknown)
        };
        assert!(may_publish_source(None, TrackSource::Unknown));
        assert!(allowed(&grant(true, &[])));
        assert!(allowed(&grant(
            true,
            &[ProtoSource::Microphone, ProtoSource::Unknown]
        )));
        assert!(!allowed(&grant(false, &[])));
        // A mute or a role without the mic: video stays, the soundboard goes.
        assert!(!allowed(&grant(true, &[ProtoSource::Camera])));
    }

    /// Old clients' `soundboard` tracks follow the soundboard's volume and mute.
    #[test]
    fn a_soundboard_track_is_mixed_as_one_whatever_its_source() {
        for source in [TrackSource::Unknown, TrackSource::Microphone] {
            assert_eq!(
                audio_source_of(soundboard::TRACK_NAME, source),
                AudioSource::Soundboard
            );
        }
        assert_eq!(
            audio_source_of("", TrackSource::ScreenshareAudio),
            AudioSource::ScreenShare
        );
        assert_eq!(
            audio_source_of("", TrackSource::Microphone),
            AudioSource::Microphone
        );
    }
}

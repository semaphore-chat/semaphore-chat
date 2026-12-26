//! Local replay recording of our own screen share: the sound taps and the threads that feed
//! `semaphore_replay::Recorder`.
//!
//! A tap is a [`Slot`] that an audio callback or a track's pump offers its samples to. Empty, which
//! is how it is unless a recording runs, it costs one atomic load and nothing is copied. Installed,
//! it copies into a bounded queue that the recording's worker encodes from: no encoding and no
//! disk on an audio thread, and a full queue drops and counts.
//!
//! The mic's slot and other people's are each installed only while their own switch is on.

pub(crate) mod opus;
mod session;
mod timeline;

use crate::audio::mixer::{AudioSource, Mixer};
use livekit::webrtc::native::encoder_tap;
use semaphore_core::model::ShareVp8Reason;
use semaphore_replay::Recorder;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex, TryLockError, Weak};

pub(crate) use session::{Done, KeepSlot, Msg, Session};

/// The clock of everything recorded: the one the encoder tap stamps video with.
pub(crate) fn now_us() -> i64 {
    encoder_tap::now_micros()
}

fn samples_us(samples: usize) -> i64 {
    samples as i64 * 1_000_000 / i64::from(crate::audio::SAMPLE_RATE)
}

/// Where a replay recording is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ReplayState {
    /// Not switched on.
    #[default]
    Off,
    /// Switched on, and nothing is being recorded: no share, or it ended.
    Stopped,
    Recording,
    /// The share isn't H.264, so it can't be recorded.
    NotH264(Option<ShareVp8Reason>),
    /// Too little free space to start, or to go on. What was recorded before can still be read
    /// until the share ends.
    DiskFull,
    /// The recorder didn't start, or a write failed.
    Failed(String),
}

/// What a sound belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Voice {
    Share,
    Mic,
    Person(String),
}

/// Samples on their way to the worker.
pub(crate) enum Samples {
    /// Mono.
    Voice(Vec<i16>),
    /// Interleaved stereo, as the system's capture gives it.
    Share(Vec<f32>),
}

pub(crate) struct Sound {
    pub(crate) voice: Voice,
    /// Which of the voice's tracks: the track's sid for another person, empty otherwise.
    pub(crate) source: Arc<str>,
    pub(crate) at_us: i64,
    pub(crate) samples: Samples,
}

#[derive(Default)]
struct Slot {
    on: AtomicBool,
    /// With the recording it belongs to.
    queue: Mutex<Option<(u64, SyncSender<Msg>)>>,
}

impl Slot {
    fn install(&self, session: u64, queue: SyncSender<Msg>) {
        let mut slot = self.queue.lock().unwrap_or_else(|p| p.into_inner());
        *slot = Some((session, queue));
        self.on.store(true, Ordering::Release);
    }

    /// Empties the slot if it is `session`'s. Once this returns, nothing more is queued.
    fn remove(&self, session: u64) {
        let mut slot = self.queue.lock().unwrap_or_else(|p| p.into_inner());
        if slot.as_ref().is_some_and(|(of, _)| *of == session) {
            self.on.store(false, Ordering::Release);
            *slot = None;
        }
    }

    fn on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    /// Never waits: this runs on audio threads. `false` when the sound was dropped.
    fn offer(&self, sound: impl FnOnce() -> Sound) -> bool {
        if !self.on() {
            return true;
        }
        let slot = match self.queue.try_lock() {
            Ok(slot) => slot,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            // Only while the slot is being installed or emptied.
            Err(TryLockError::WouldBlock) => return false,
        };
        match slot.as_ref() {
            Some((_, queue)) => !matches!(
                queue.try_send(Msg::Sound(sound())),
                Err(TrySendError::Full(_))
            ),
            None => true,
        }
    }
}

/// The sound taps. One per engine, and everything that captures or receives audio holds it.
#[derive(Default)]
pub(crate) struct Taps {
    share: Slot,
    mic: Slot,
    people: Slot,
    /// The people whose voices may be recorded. Anyone not in it is left out.
    allowed: Mutex<HashSet<String>>,
    /// The two switches, for the sounds already queued.
    mic_on: AtomicBool,
    others_on: AtomicBool,
    /// The recorder of every recording a snapshot may still hold, listed as it opens.
    recorders: Mutex<Vec<Weak<Recorder>>>,
    /// Sounds dropped because the worker was behind, since the engine began.
    dropped: AtomicU64,
}

impl Taps {
    fn count(&self, queued: bool) {
        if !queued {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    pub(crate) fn install_share(&self, session: u64, queue: SyncSender<Msg>) {
        self.share.install(session, queue);
    }

    pub(crate) fn install_mic(&self, session: u64, queue: SyncSender<Msg>) {
        self.mic.install(session, queue);
    }

    pub(crate) fn install_people(&self, session: u64, queue: SyncSender<Msg>) {
        self.people.install(session, queue);
    }

    pub(crate) fn remove_mic(&self, session: u64) {
        self.mic.remove(session);
    }

    pub(crate) fn remove_people(&self, session: u64) {
        self.people.remove(session);
    }

    pub(crate) fn remove(&self, session: u64) {
        self.share.remove(session);
        self.remove_mic(session);
        self.remove_people(session);
    }

    pub(crate) fn set_allowed(&self, people: HashSet<String>) {
        *self.allowed.lock().unwrap_or_else(|p| p.into_inner()) = people;
    }

    /// Nobody may be recorded until listed again.
    pub(crate) fn clear_allowed(&self) {
        self.set_allowed(HashSet::new());
    }

    pub(crate) fn set_mic_on(&self, on: bool) {
        self.mic_on.store(on, Ordering::Release);
    }

    pub(crate) fn set_others_on(&self, on: bool) {
        self.others_on.store(on, Ordering::Release);
    }

    /// Whether a queued sound is still to be recorded: a voice only while its switch is on, and
    /// another person's only while they are listed.
    pub(crate) fn keeps(&self, voice: &Voice) -> bool {
        let person = match voice {
            Voice::Share => return true,
            Voice::Mic => return self.mic_on.load(Ordering::Acquire),
            Voice::Person(person) => person,
        };
        self.others_on.load(Ordering::Acquire)
            && self
                .allowed
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains(person)
    }

    pub(crate) fn list_recorder(&self, recorder: &Arc<Recorder>) {
        let mut recorders = self.recorders.lock().unwrap_or_else(|p| p.into_inner());
        recorders.retain(|listed| listed.strong_count() > 0);
        recorders.push(Arc::downgrade(recorder));
    }

    /// Every listed recorder still alive.
    pub(crate) fn recorders(&self) -> Vec<Arc<Recorder>> {
        self.recorders
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }

    /// Once this returns, nothing more of theirs is queued.
    pub(crate) fn disallow(&self, person: &str) {
        self.allowed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(person);
    }

    /// The share's sound, on the system audio's capture thread: interleaved stereo.
    pub(crate) fn share_sound(&self, samples: &[f32]) {
        self.count(self.share.offer(|| Sound {
            voice: Voice::Share,
            source: Arc::from(""),
            at_us: now_us() - samples_us(samples.len() / 2),
            samples: Samples::Share(samples.to_vec()),
        }));
    }

    /// When a mic callback's first sample was captured, while the mic is recorded.
    pub(crate) fn mic_start(&self, samples: usize, latency_ms: u32) -> Option<i64> {
        self.mic
            .on()
            .then(|| now_us() - i64::from(latency_ms) * 1_000 - samples_us(samples))
    }

    /// One processed frame of our mic that the call is sent.
    pub(crate) fn mic_sound(&self, frame: &[i16], at_us: i64) {
        self.count(self.mic.offer(|| Sound {
            voice: Voice::Mic,
            source: Arc::from(""),
            at_us,
            samples: Samples::Voice(frame.to_vec()),
        }));
    }
}

/// The tap on one remote audio track.
pub(crate) struct PersonTap {
    pub(crate) taps: Arc<Taps>,
    pub(crate) mixer: Arc<Mixer>,
    pub(crate) identity: String,
    pub(crate) sid: Arc<str>,
    pub(crate) source: AudioSource,
}

impl PersonTap {
    /// One 10 ms frame as it reaches the mixer, before any volume. Nothing of another person's
    /// share is kept, nor anything we don't hear: we're deafened, or they're at volume 0.
    pub(crate) fn frame(&self, frame: &[i16]) {
        let people = &self.taps.people;
        if !people.on()
            || self.source == AudioSource::ScreenShare
            || !self.mixer.hears(&self.identity, self.source)
        {
            return;
        }
        // Held over the send, so `disallow` can't pass between the check and the queue.
        let allowed = self.taps.allowed.lock().unwrap_or_else(|p| p.into_inner());
        if !allowed.contains(&self.identity) {
            return;
        }
        self.taps.count(people.offer(|| Sound {
            voice: Voice::Person(self.identity.clone()),
            source: self.sid.clone(),
            at_us: now_us() - samples_us(frame.len()),
            samples: Samples::Voice(frame.to_vec()),
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, sync_channel};

    fn installed(voices: bool, capacity: usize) -> (Arc<Taps>, Receiver<Msg>) {
        let taps = Arc::new(Taps::default());
        let (queue, received) = sync_channel(capacity);
        taps.install_share(1, queue.clone());
        if voices {
            taps.install_mic(1, queue.clone());
            taps.install_people(1, queue);
        }
        (taps, received)
    }

    fn person(
        taps: &Arc<Taps>,
        mixer: &Arc<Mixer>,
        identity: &str,
        source: AudioSource,
    ) -> PersonTap {
        PersonTap {
            taps: taps.clone(),
            mixer: mixer.clone(),
            identity: identity.into(),
            sid: Arc::from("TR_1"),
            source,
        }
    }

    fn voices_of(received: &Receiver<Msg>) -> Vec<Voice> {
        received
            .try_iter()
            .filter_map(|msg| match msg {
                Msg::Sound(sound) => Some(sound.voice),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn voices_off_queues_no_voice_sample() {
        let (taps, received) = installed(false, 16);
        taps.set_allowed(["ana".to_owned()].into());
        let mixer = Arc::new(Mixer::default());
        assert_eq!(taps.mic_start(480, 0), None);
        taps.mic_sound(&[1; 480], 0);
        person(&taps, &mixer, "ana", AudioSource::Microphone).frame(&[1; 480]);
        person(&taps, &mixer, "ana", AudioSource::Soundboard).frame(&[1; 480]);
        taps.share_sound(&[0.0; 960]);
        assert_eq!(voices_of(&received), [Voice::Share]);
    }

    #[test]
    fn an_empty_tap_copies_nothing_and_a_removed_one_stops() {
        let (taps, received) = installed(true, 16);
        taps.remove(2);
        taps.share_sound(&[0.0; 960]);
        assert_eq!(voices_of(&received), [Voice::Share], "another's removal");
        taps.remove(1);
        taps.share_sound(&[0.0; 960]);
        taps.mic_sound(&[1; 480], 0);
        assert_eq!(voices_of(&received), []);
    }

    #[test]
    fn deafened_muted_for_me_unlisted_or_another_share_stores_nothing() {
        let (taps, received) = installed(true, 64);
        taps.set_allowed(["ana".to_owned(), "ben".to_owned()].into());
        let mixer = Arc::new(Mixer::default());
        let frame = [1; 480];
        let ana = person(&taps, &mixer, "ana", AudioSource::Microphone);

        mixer.set_deafened(true);
        ana.frame(&frame);
        assert_eq!(voices_of(&received), [], "deafened");
        mixer.set_deafened(false);

        mixer.set_volume("ana", 0);
        ana.frame(&frame);
        assert_eq!(voices_of(&received), [], "muted for me");
        mixer.set_volume("ana", 50);

        person(&taps, &mixer, "cam", AudioSource::Microphone).frame(&frame);
        assert_eq!(voices_of(&received), [], "unknown means no");

        person(&taps, &mixer, "ana", AudioSource::ScreenShare).frame(&frame);
        assert_eq!(voices_of(&received), [], "another's share sound");

        let board = person(&taps, &mixer, "ana", AudioSource::Soundboard);
        mixer.set_soundboard_muted("ana", true);
        board.frame(&frame);
        mixer.set_soundboard_muted("ana", false);
        mixer.set_soundboard_volume(0);
        board.frame(&frame);
        assert_eq!(voices_of(&received), [], "soundboard muted");
        mixer.set_soundboard_volume(100);

        ana.frame(&frame);
        board.frame(&frame);
        let ana_again = Voice::Person("ana".into());
        assert_eq!(voices_of(&received), [ana_again.clone(), ana_again]);

        taps.disallow("ana");
        ana.frame(&frame);
        assert_eq!(voices_of(&received), [], "forgotten");
    }

    #[test]
    fn a_full_queue_drops_and_counts_without_waiting() {
        let (taps, _received) = installed(false, 2);
        for _ in 0..5 {
            taps.share_sound(&[0.0; 960]);
        }
        assert_eq!(taps.dropped(), 3);
    }
}

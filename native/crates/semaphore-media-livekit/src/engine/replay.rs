//! Local replay recording of our own screen share, as the engine runs it: when it starts and ends
//! with the share, the two switches (the recording, and voices in it), and what the app reads back.
//!
//! Off by default: then no encoder is tapped, no layer is kept on and no sound is copied.

use super::*;
use crate::replay::{KeepSlot, Msg, ReplayState, Session};
use livekit::webrtc::native::encoder_tap::EncoderTap;
use semaphore_replay::{Limits, Recorder, Snapshot, Track};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::sync_channel;
use std::time::Duration;

/// Where recordings go and how much they keep.
#[derive(Debug, Clone)]
pub struct ReplayOptions {
    /// Each recording makes its own folder under this one, and clears those a crash left.
    pub folder: PathBuf,
    pub limits: Limits,
}

/// What the app shows about the recording.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayStatus {
    pub state: ReplayState,
    /// Whether voices are switched on.
    pub voices: bool,
    /// Times this recording's video lost frames because the disk was behind.
    pub video_gaps: u64,
    /// Sounds dropped because the recording was behind, since the engine began.
    pub sound_dropped: u64,
    /// Records this recording's writer dropped.
    pub write_dropped: u64,
    /// Which recording the state is of: every share's has its own, and none is 0.
    pub recording: u64,
    /// The first and last times of the running recording's picture, on the recording's clock.
    pub video_us: Option<(u64, u64)>,
}

/// The recording as it was when asked. Its files stay until this is dropped, also after the share
/// ends; a voice forgotten meanwhile still goes.
pub struct ReplaySnapshot {
    /// Which recording this is of ([`ReplayStatus::recording`]).
    pub recording: u64,
    pub files: Arc<Snapshot>,
    /// The volume each recorded person was played at when this was taken, in percent.
    pub volumes: HashMap<String, u32>,
    _recorder: Arc<Recorder>,
}

/// A wish for one recording's files as its end leaves them. Dropped, the wish goes.
pub struct ReplayKeep {
    recording: u64,
    slot: Arc<KeepSlot>,
    mixer: Arc<Mixer>,
}

impl ReplayKeep {
    /// The files, once the recording has ended and written them: `wait` at most for that. `None`
    /// before then, when nothing was recorded, and after they have been taken.
    pub fn take(&self, wait: Duration) -> Option<ReplaySnapshot> {
        let (files, recorder) = self.slot.take(wait)?;
        Some(ReplaySnapshot::new(
            self.recording,
            files,
            recorder,
            &self.mixer,
        ))
    }
}

impl ReplaySnapshot {
    fn new(recording: u64, files: Snapshot, recorder: Arc<Recorder>, mixer: &Mixer) -> Self {
        let volumes = files
            .tracks()
            .into_iter()
            .filter_map(|track| match track.track {
                Track::Person(person) => {
                    let volume = mixer.volume(&person);
                    Some((person, volume))
                }
                _ => None,
            })
            .collect();
        Self {
            recording,
            files: Arc::new(files),
            volumes,
            _recorder: recorder,
        }
    }
}

#[derive(Default)]
pub(super) struct ReplayControl {
    options: Option<ReplayOptions>,
    voices: bool,
    session: Option<Session>,
    /// Why the share that runs has no recording, or how the last one ended.
    last: ReplayState,
    /// The last recording begun, or that failed to begin.
    recording: u64,
    /// Threads of stopped recordings, for the engine's drop to wait on.
    ending: Vec<std::thread::JoinHandle<()>>,
}

impl ReplayControl {
    /// Stops the running recording, if any, without waiting for it.
    fn stop(&mut self) -> bool {
        let Some(session) = self.session.take() else {
            return false;
        };
        self.last = match session.state() {
            ReplayState::Recording => ReplayState::Stopped,
            ended => ended,
        };
        self.ending.retain(|thread| !thread.is_finished());
        self.ending.push(session.stop());
        true
    }
}

impl LiveKitEngine {
    /// Records our own screen share to `options.folder`, or with `None` stops recording and
    /// records no more. A share already running without it isn't picked up: the next one is.
    pub fn set_replay_recording(&self, options: Option<ReplayOptions>) {
        let _enter = self.inner.runtime.enter_started();
        let off = options.is_none();
        lock(&self.inner.replay).options = options;
        if off {
            self.inner.replay_taps.clear_allowed();
            self.inner.replay_stop();
            lock(&self.inner.replay).last = ReplayState::Off;
        }
    }

    /// Changes how much is kept, also by the recording that runs: longer keeps more from now
    /// on, shorter lets the oldest go. Does nothing while recording is switched off.
    pub fn set_replay_limits(&self, limits: Limits) {
        let mut replay = lock(&self.inner.replay);
        let Some(options) = &mut replay.options else {
            return;
        };
        options.limits = limits.clone();
        if let Some(session) = &replay.session {
            session.set_keep(limits.keep, limits.max_total_bytes);
        }
    }

    /// Whether recordings keep voices: our mic and other people's. Off by default, and separate
    /// from the recording itself. Switching it off deletes the other people's voices recorded so
    /// far, also from recordings that ended and snapshots still held. Other people are kept only
    /// if [`Self::set_replay_people`] names them. Switching off waits for the disk: not for a UI
    /// thread.
    pub fn set_replay_voices(&self, on: bool) {
        // Only the queue is taken under the lock: the worker takes the lock too.
        let (queue, current) = {
            let mut replay = lock(&self.inner.replay);
            replay.voices = on;
            self.inner.replay_taps.set_voices(on);
            let session = replay.session.as_ref();
            if let Some(session) = session {
                session.set_voices(on);
            }
            if on {
                return;
            }
            (
                session.map(Session::queue),
                session.and_then(Session::recorder),
            )
        };
        // The running recording's worker holds their unwritten sound.
        if let Some(queue) = queue {
            let (done, answer) = sync_channel(1);
            if queue.send(Msg::VoicesOff(done)).is_ok() {
                let _ = answer.recv();
            }
        }
        // The rest are over: nothing more of other people goes to them.
        for recorder in self.inner.replay_taps.recorders() {
            if !current
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &recorder))
            {
                recorder.forget_everyone();
            }
        }
    }

    /// Who may be recorded, by identity: anyone else is left out. The list is for one call: it
    /// is emptied when the call ends, when another is joined and when recording is switched off,
    /// so set it once in the call. Leaving someone out here keeps what is stored of them;
    /// [`Self::forget_replay_person`] deletes it.
    pub fn set_replay_people(&self, people: HashSet<String>) {
        self.inner.replay_taps.set_allowed(people);
    }

    /// Records `person` no more and deletes what is stored of them, also from recordings that
    /// ended and snapshots still held. Waits for the disk: not for a UI thread.
    pub fn forget_replay_person(&self, person: &str) {
        self.inner.replay_taps.disallow(person);
        let queue = lock(&self.inner.replay)
            .session
            .as_ref()
            .map(Session::queue);
        // Through the worker first, which holds their unwritten sound.
        if let Some(queue) = queue {
            let (done, answer) = sync_channel(1);
            if queue.send(Msg::Forget(person.to_owned(), done)).is_ok() {
                let _ = answer.recv();
            }
        }
        for recorder in self.inner.replay_taps.recorders() {
            recorder.forget(person);
        }
    }

    /// The running recording's files as they are now, `None` when nothing is recorded. What is
    /// recorded doesn't change for it. Waits for the disk: not for a UI thread.
    pub fn replay_snapshot(&self) -> Option<ReplaySnapshot> {
        let (queue, recording) = {
            let replay = lock(&self.inner.replay);
            let session = replay.session.as_ref()?;
            (session.queue(), session.id())
        };
        let (answer, files) = sync_channel(1);
        queue.send(Msg::Snapshot(answer)).ok()?;
        drop(queue);
        let (files, recorder) = files.recv().ok()??;
        Some(ReplaySnapshot::new(
            recording,
            files,
            recorder,
            &self.inner.mixer,
        ))
    }

    /// Asks for `recording`'s files as its end will leave them. `None` when it isn't the one
    /// that runs.
    pub fn replay_keep(&self, recording: u64) -> Option<ReplayKeep> {
        let replay = lock(&self.inner.replay);
        let session = replay.session.as_ref()?;
        (session.id() == recording).then(|| ReplayKeep {
            recording,
            slot: session.keep(),
            mixer: self.inner.mixer.clone(),
        })
    }

    pub fn replay_status(&self) -> ReplayStatus {
        let replay = lock(&self.inner.replay);
        let session = replay.session.as_ref();
        let state = match (session, &replay.options) {
            (Some(session), _) => session.state(),
            (None, None) => ReplayState::Off,
            (None, Some(_)) => match &replay.last {
                ReplayState::Off => ReplayState::Stopped,
                last => last.clone(),
            },
        };
        ReplayStatus {
            state,
            voices: replay.voices,
            video_gaps: session.map_or(0, Session::video_gaps),
            sound_dropped: self.inner.replay_taps.dropped(),
            write_dropped: session
                .and_then(Session::recorder)
                .map_or(0, |recorder| recorder.stats().dropped),
            recording: replay.recording,
            video_us: session.and_then(Session::video_span),
        }
    }

    /// Tests: whether the running share's top layer is kept on.
    #[doc(hidden)]
    pub fn share_keeps_top_layer_for_test(&self) -> Option<bool> {
        match self.inner.share_track()?.1 {
            LocalTrack::Video(track) => Some(track.keeps_top_layer()),
            LocalTrack::Audio(_) => None,
        }
    }
}

impl Inner {
    /// A share is about to be published with `codec`. The tap to publish it with, if it is to be
    /// recorded.
    pub(super) fn replay_begin(
        &self,
        codec: ShareVideoCodec,
        reason: Option<ShareVp8Reason>,
    ) -> Option<EncoderTap> {
        let mut replay = lock(&self.replay);
        replay.stop();
        let options = replay.options.clone()?;
        if codec != ShareVideoCodec::H264 {
            replay.last = ReplayState::NotH264(reason);
            return None;
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        replay.recording = NEXT.fetch_add(1, Ordering::Relaxed);
        let me = self.me.clone();
        let on_end = Box::new(move || {
            if let Some(inner) = me.upgrade() {
                inner.replay_apply_top_layer();
            }
        });
        match Session::start(
            replay.recording,
            self.replay_taps.clone(),
            options.folder,
            options.limits,
            replay.voices,
            on_end,
        ) {
            Ok(session) => {
                let tap = session.tap();
                replay.session = Some(session);
                Some(tap)
            }
            Err(error) => {
                replay.last = ReplayState::Failed(error.to_string());
                None
            }
        }
    }

    /// The share ended, or its call did.
    pub(super) fn replay_stop(&self) {
        let _layer = lock(&self.replay_layer);
        let stopped = {
            let mut replay = lock(&self.replay);
            let stopped = replay.stop();
            // With no share there is nothing to say of one: a full disk or a failure was that
            // share's.
            replay.last = ReplayState::Stopped;
            stopped
        };
        if stopped {
            self.keep_top_layer(false);
        }
    }

    /// The share's encoder turned out not to make H.264.
    pub(super) fn replay_not_h264(&self, reason: Option<ShareVp8Reason>) {
        let _layer = lock(&self.replay_layer);
        let ended = {
            let mut replay = lock(&self.replay);
            let ended = replay.stop();
            if ended {
                // What an encoder that failed left is no use: the stop deletes it.
                replay.last = ReplayState::NotH264(reason);
            }
            ended
        };
        if ended {
            self.keep_top_layer(false);
        }
    }

    /// Keeps the share's top layer on while its recording runs, so it is recorded at full size
    /// with nobody watching. Called for every publish of a tapped share (the SDK's own reconnect
    /// keeps the track, and the flag with it).
    pub(super) fn replay_apply_top_layer(&self) {
        // Over the read and the apply, so a stop can't come between them.
        let _layer = lock(&self.replay_layer);
        let recording = lock(&self.replay)
            .session
            .as_ref()
            .is_some_and(|session| session.state() == ReplayState::Recording);
        self.keep_top_layer(recording);
    }

    fn keep_top_layer(&self, keep: bool) {
        let Some((_, LocalTrack::Video(track))) = self.share_track() else {
            return;
        };
        if let Err(error) = track.set_keep_top_layer(keep) {
            log::warn!(target: "voice", "replay: the top layer wasn't set to {keep}: {error}");
        }
    }

    /// The engine is going: no thread of a recording outlives it.
    pub(super) fn replay_shutdown(&self) {
        let ending = {
            let mut replay = lock(&self.replay);
            replay.options = None;
            replay.stop();
            std::mem::take(&mut replay.ending)
        };
        if !join_within(ending, SHUTDOWN_WAIT) {
            log::warn!(
                target: "voice",
                "replay: a recording's threads are still writing after {SHUTDOWN_WAIT:?}; \
                 not waiting for them. The next recording clears what is left"
            );
        }
    }
}

/// How long the engine's drop waits for the recordings' threads.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(5);

/// Joins `threads`, waiting `limit` at most. `false` when it gave up.
fn join_within(threads: Vec<std::thread::JoinHandle<()>>, limit: Duration) -> bool {
    let (done, joined) = sync_channel(1);
    let joiner = std::thread::Builder::new()
        .name("replay-join".into())
        .spawn(move || {
            for thread in threads {
                let _ = thread.join();
            }
            let _ = done.send(());
        });
    joiner.is_ok() && joined.recv_timeout(limit).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::virtual_io::VirtualIo;
    use crate::replay::PersonTap;
    use crate::testing::{FakeSystemAudio, ToneMic};
    use std::time::Instant;

    const WAIT: Duration = Duration::from_secs(20);

    /// A folder of its own, removed when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            Self(std::env::temp_dir().join(format!("replay-{name}-{nanos}")))
        }

        fn options(&self) -> ReplayOptions {
            ReplayOptions {
                folder: self.0.clone(),
                limits: Limits {
                    min_free_to_start: 0,
                    min_free_after: 0,
                    ..Limits::default()
                },
            }
        }

        /// Open file descriptors of this process inside the folder.
        #[cfg(target_os = "linux")]
        fn open_files(&self) -> usize {
            std::fs::read_dir("/proc/self/fd")
                .unwrap()
                .flatten()
                .filter_map(|fd| std::fs::read_link(fd.path()).ok())
                .filter(|target| target.starts_with(&self.0))
                .count()
        }

        fn recordings(&self) -> usize {
            std::fs::read_dir(&self.0).map_or(0, |entries| entries.count())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An engine with a tone for a mic and a tone for system audio, as in a call with a share
    /// being started.
    fn sharing() -> LiveKitEngine {
        let io = VirtualIo::new();
        let mut tone = ToneMic::new(440.0, 0.2);
        io.set_mic(Box::new(move |frame| tone.fill(frame)));
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io),
            processing: AudioProcessing::OFF,
            ..EngineOptions::default()
        });
        let (mic_tx, _mic_rx) = mpsc::channel(1);
        engine.inner.start_audio(mic_tx);
        engine.inner.apply_mic_state();
        engine
    }

    fn start_share_sound(engine: &LiveKitEngine) {
        let capture = FakeSystemAudio::default();
        *lock(&capture.tone) = Some(660.0);
        engine.inner.start_system_audio(&capture).expect("starts");
    }

    fn deleted(folder: &Folder) {
        let deadline = Instant::now() + WAIT;
        while folder.recordings() > 0 {
            assert!(Instant::now() < deadline, "the recording stays");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_kept_recording_outlasts_the_share_and_the_next_has_its_own_id() {
        let folder = Folder::new("kept");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        record(&engine);
        start_share_sound(&engine);
        let snapshot = half_a_second_more(&engine);
        let first = engine.replay_status().recording;
        assert_eq!(snapshot.recording, first);
        assert!(first > 0);
        drop(snapshot);
        assert!(engine.replay_keep(first + 1).is_none());
        let keep = engine.replay_keep(first).expect("it runs");
        assert!(keep.take(Duration::ZERO).is_none(), "not ended");

        engine.inner.end_share();
        let kept = keep.take(WAIT).expect("the files of the end");
        assert_eq!(kept.recording, first);
        assert!(last(&kept, &Track::ShareSound).is_some());
        assert!(engine.replay_keep(first).is_none(), "it is over");

        record(&engine);
        start_share_sound(&engine);
        drop(half_a_second_more(&engine));
        assert!(engine.replay_status().recording > first);
        assert!(last(&kept, &Track::ShareSound).is_some(), "still readable");
        drop((keep, kept));
        engine.inner.end_share();
        deleted(&folder);
    }

    #[test]
    fn a_shorter_length_reaches_the_recording_that_runs() {
        let folder = Folder::new("shorter");
        let engine = sharing();
        let mut options = folder.options();
        options.limits.roll_interval = Duration::from_millis(100);
        engine.set_replay_recording(Some(options.clone()));
        record(&engine);
        start_share_sound(&engine);
        let first = |snapshot: &ReplaySnapshot| {
            let records = snapshot.files.records(&Track::ShareSound, 0).next();
            records.map(|record| record.time)
        };
        let began = loop {
            if let Some(time) = engine.replay_snapshot().as_ref().and_then(first) {
                break time;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        engine.set_replay_limits(Limits {
            keep: Duration::from_millis(300),
            ..options.limits
        });
        let deadline = Instant::now() + WAIT;
        while engine
            .replay_snapshot()
            .as_ref()
            .and_then(first)
            .is_none_or(|time| time < began + 1_000_000)
        {
            assert!(Instant::now() < deadline, "the old sound stays");
            std::thread::sleep(Duration::from_millis(20));
        }
        engine.inner.end_share();
    }

    #[test]
    fn a_full_disk_is_over_with_its_share() {
        let folder = Folder::new("full-then");
        let engine = sharing();
        let mut options = folder.options();
        options.limits.min_free_to_start = u64::MAX;
        engine.set_replay_recording(Some(options));
        record(&engine);
        let deadline = Instant::now() + WAIT;
        while engine.replay_status().state != ReplayState::DiskFull {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        let first = engine.replay_status().recording;
        engine.inner.end_share();
        assert_eq!(engine.replay_status().state, ReplayState::Stopped);
        record(&engine);
        assert!(engine.replay_status().recording > first);
    }

    fn record(engine: &LiveKitEngine) -> Option<EncoderTap> {
        engine.inner.replay_begin(ShareVideoCodec::H264, None)
    }

    /// The last packet time of `track`, `None` while it has none.
    fn last(snapshot: &ReplaySnapshot, track: &Track) -> Option<u64> {
        snapshot
            .files
            .records(track, 0)
            .map(|record| record.time)
            .last()
    }

    fn tracks(snapshot: &ReplaySnapshot) -> Vec<Track> {
        snapshot
            .files
            .tracks()
            .into_iter()
            .map(|t| t.track)
            .collect()
    }

    /// Snapshots until `holds`.
    fn snapshot_with(
        engine: &LiveKitEngine,
        what: &str,
        holds: impl Fn(&ReplaySnapshot) -> bool,
    ) -> ReplaySnapshot {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(snapshot) = engine.replay_snapshot()
                && holds(&snapshot)
            {
                return snapshot;
            }
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn has(engine: &LiveKitEngine, track: Track) -> ReplaySnapshot {
        snapshot_with(engine, &format!("{track:?}"), |s| {
            tracks(s).contains(&track)
        })
    }

    /// Half a second more of the share's sound is recorded.
    fn half_a_second_more(engine: &LiveKitEngine) -> ReplaySnapshot {
        let now = crate::replay::now_us() as u64;
        snapshot_with(engine, "more share sound", |s| {
            last(s, &Track::ShareSound).is_some_and(|at| at > now + 500_000)
        })
    }

    fn person(engine: &LiveKitEngine, identity: &str) -> PersonTap {
        PersonTap {
            taps: engine.inner.replay_taps.clone(),
            mixer: engine.inner.mixer.clone(),
            identity: identity.into(),
            sid: Arc::from("TR_1"),
            source: AudioSource::Microphone,
        }
    }

    fn speak(tap: &PersonTap) {
        for _ in 0..30 {
            tap.frame(&[1_000; 480]);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn off_by_default_nothing_is_tapped_or_written() {
        let engine = sharing();
        start_share_sound(&engine);
        assert!(record(&engine).is_none());
        assert_eq!(engine.inner.replay_taps.mic_start(480, 0), None);
        assert!(engine.replay_snapshot().is_none());
        assert_eq!(engine.replay_status(), ReplayStatus::default());
    }

    #[test]
    fn voices_are_off_until_switched_on_and_the_share_sound_is_kept() {
        let folder = Folder::new("voices");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        assert!(record(&engine).is_some());
        start_share_sound(&engine);
        engine.set_replay_people(["ana".to_owned()].into());
        speak(&person(&engine, "ana"));
        let snapshot = half_a_second_more(&engine);
        assert_eq!(tracks(&snapshot), [Track::ShareSound]);
        assert_eq!(engine.inner.replay_taps.mic_start(480, 0), None);

        engine.set_replay_voices(true);
        has(&engine, Track::Mic);
    }

    #[test]
    fn a_muted_mic_and_an_unpressed_key_store_nothing() {
        let folder = Folder::new("mute");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        engine.set_replay_voices(true);
        record(&engine);
        start_share_sound(&engine);
        for mute in [true, false] {
            if mute {
                engine.set_muted(true);
            } else {
                engine.set_muted(false);
                engine.set_ptt_mode(true);
            }
            let from = crate::replay::now_us() as u64;
            let snapshot = half_a_second_more(&engine);
            let mic = last(&snapshot, &Track::Mic).unwrap_or(0);
            assert!(mic < from + 200_000, "muted={mute}: {mic} after {from}");
        }
        engine.set_ptt_pressed(true);
        let from = crate::replay::now_us() as u64;
        snapshot_with(&engine, "the held key records", |s| {
            last(s, &Track::Mic).is_some_and(|at| at > from)
        });
    }

    #[test]
    fn a_forgotten_person_goes_also_from_a_snapshot_and_can_be_allowed_again() {
        let folder = Folder::new("forget");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        engine.set_replay_voices(true);
        record(&engine);
        engine.set_replay_people(["ana".to_owned()].into());
        engine.set_participant_volume("ana", 40);
        let ana = person(&engine, "ana");
        let track = Track::Person("ana".into());
        speak(&ana);
        let held = has(&engine, track.clone());
        assert_eq!(held.volumes, HashMap::from([("ana".to_owned(), 40)]));

        // Also after the share ends, while the snapshot is held.
        engine.forget_replay_person("ana");
        assert_eq!(last(&held, &track), None);
        speak(&ana);
        let now = has(&engine, Track::Mic);
        assert!(!tracks(&now).contains(&track));

        engine.set_replay_people(["ana".to_owned()].into());
        speak(&ana);
        let held = has(&engine, track.clone());
        engine.inner.replay_stop();
        engine.forget_replay_person("ana");
        assert_eq!(last(&held, &track), None, "after the share ended");
    }

    #[test]
    fn switching_voices_off_deletes_the_other_peoples() {
        let folder = Folder::new("off");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        engine.set_replay_voices(true);
        record(&engine);
        engine.set_replay_people(["ana".to_owned()].into());
        let track = Track::Person("ana".into());
        speak(&person(&engine, "ana"));
        let held = has(&engine, track.clone());
        engine.set_replay_voices(false);
        assert_eq!(last(&held, &track), None);
        assert_eq!(engine.inner.replay_taps.mic_start(480, 0), None);
    }

    #[test]
    fn a_share_that_is_not_h264_is_not_recorded_and_says_why() {
        let folder = Folder::new("vp8");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        let why = Some(ShareVp8Reason::EncoderFailed);
        assert!(
            engine
                .inner
                .replay_begin(ShareVideoCodec::Vp8, why)
                .is_none()
        );
        assert_eq!(engine.replay_status().state, ReplayState::NotH264(why));
        assert_eq!(folder.recordings(), 0);

        // An encoder that fails later ends a running one, and its files go.
        record(&engine);
        start_share_sound(&engine);
        drop(half_a_second_more(&engine));
        engine.inner.replay_not_h264(why);
        assert_eq!(engine.replay_status().state, ReplayState::NotH264(why));
        assert_eq!(engine.inner.replay_taps.mic_start(480, 0), None);
        deleted(&folder);
    }

    #[test]
    fn a_full_disk_is_reported_and_leaves_the_share_alone() {
        let folder = Folder::new("full");
        let engine = sharing();
        let mut options = folder.options();
        options.limits.min_free_to_start = u64::MAX;
        engine.set_replay_recording(Some(options));
        record(&engine);
        let deadline = Instant::now() + WAIT;
        while engine.replay_status().state != ReplayState::DiskFull {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(engine.replay_snapshot().is_none());
        assert_eq!(engine.inner.replay_taps.mic_start(480, 0), None);
    }

    #[test]
    fn the_share_ending_or_the_call_ending_stops_and_deletes() {
        let folder = Folder::new("ends");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        for call_ended in [false, true] {
            record(&engine);
            start_share_sound(&engine);
            drop(half_a_second_more(&engine));
            if call_ended {
                engine.inner.end_media();
            } else {
                engine.inner.end_share();
            }
            assert_eq!(engine.replay_status().state, ReplayState::Stopped);
            deleted(&folder);
        }
        engine.set_replay_recording(None);
        assert_eq!(engine.replay_status().state, ReplayState::Off);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn dropping_the_engine_while_recording_leaves_no_file_open() {
        let folder = Folder::new("drop");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        record(&engine);
        start_share_sound(&engine);
        drop(half_a_second_more(&engine));
        assert!(folder.open_files() > 0);
        drop(engine);
        assert_eq!(folder.open_files(), 0);
        assert_eq!(folder.recordings(), 0);
    }

    /// The worker takes the engine's lock when a recording fails to start, with its queue full.
    #[test]
    fn switching_voices_off_returns_while_a_full_queued_recording_fails_to_start() {
        let folder = Folder::new("busy");
        // Old files to clear keep the worker busy while its queue fills.
        let old = folder.0.join("999999-aaaaaaaaaaaaaaaa");
        std::fs::create_dir_all(&old).unwrap();
        for i in 0..200_000 {
            std::fs::write(old.join(format!("s-{i}.rec")), b"").unwrap();
        }
        let engine = Arc::new(sharing());
        let mut options = folder.options();
        options.limits.min_free_to_start = u64::MAX;
        engine.set_replay_recording(Some(options));
        record(&engine);
        let mut sent = 0;
        while engine.inner.replay_taps.dropped() == 0 {
            engine.inner.replay_taps.share_sound(&[0.0; 960]);
            sent += 1;
            assert!(sent < 5_000, "the queue never filled");
        }
        let (done, returned) = std::sync::mpsc::channel();
        let other = engine.clone();
        std::thread::spawn(move || {
            other.set_replay_voices(false);
            let _ = done.send(());
        });
        if returned.recv_timeout(WAIT).is_err() {
            // Dropping it would wait as well.
            std::mem::forget(engine);
            panic!("switching voices off never returned");
        }
    }

    #[test]
    fn the_list_of_people_lasts_one_call_and_ends_with_recording_off() {
        let folder = Folder::new("list");
        let engine = sharing();
        engine.set_replay_voices(true);
        for call_ended in [true, false] {
            engine.set_replay_recording(Some(folder.options()));
            engine.set_replay_people(["ana".to_owned()].into());
            if call_ended {
                engine.inner.end_media();
                let (mic_tx, _mic_rx) = mpsc::channel(1);
                engine.inner.start_audio(mic_tx);
            } else {
                engine.set_replay_recording(None);
                engine.set_replay_recording(Some(folder.options()));
            }
            record(&engine);
            start_share_sound(&engine);
            speak(&person(&engine, "ana"));
            let now = half_a_second_more(&engine);
            assert!(
                !tracks(&now).contains(&Track::Person("ana".into())),
                "call_ended={call_ended}"
            );
            engine.inner.end_share();
        }
    }

    #[test]
    fn voices_off_reaches_recordings_that_ended() {
        let folder = Folder::new("ended");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        engine.set_replay_voices(true);
        engine.set_replay_people(["ana".to_owned()].into());
        let track = Track::Person("ana".into());
        let mut held = Vec::new();
        for _ in 0..2 {
            record(&engine);
            speak(&person(&engine, "ana"));
            held.push(has(&engine, track.clone()));
        }
        engine.inner.replay_stop();
        engine.set_replay_voices(false);
        for snapshot in &held {
            assert_eq!(last(snapshot, &track), None);
        }
    }

    #[test]
    fn a_queued_sound_of_someone_no_longer_recorded_is_not_stored() {
        let folder = Folder::new("queued");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        engine.set_replay_voices(true);
        record(&engine);
        start_share_sound(&engine);
        // As queued before they were taken off the list.
        let queue = lock(&engine.inner.replay).session.as_ref().unwrap().queue();
        for i in 0..30 {
            queue
                .send(Msg::Sound(crate::replay::Sound {
                    voice: crate::replay::Voice::Person("ana".into()),
                    source: Arc::from("TR_1"),
                    at_us: crate::replay::now_us() + i * 10_000,
                    samples: crate::replay::Samples::Voice(vec![1_000; 480]),
                }))
                .unwrap();
        }
        let now = half_a_second_more(&engine);
        assert!(!tracks(&now).contains(&Track::Person("ana".into())));
    }

    #[test]
    fn a_recorder_is_listed_once_however_often_people_are_forgotten() {
        let folder = Folder::new("listed");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        record(&engine);
        start_share_sound(&engine);
        drop(half_a_second_more(&engine));
        for _ in 0..5 {
            engine.forget_replay_person("ana");
        }
        assert_eq!(engine.inner.replay_taps.recorders().len(), 1);
    }

    #[test]
    fn a_mic_below_the_gate_stores_nothing() {
        let folder = Folder::new("gate");
        let engine = sharing();
        engine.set_vad_threshold(100);
        engine.set_replay_recording(Some(folder.options()));
        engine.set_replay_voices(true);
        record(&engine);
        start_share_sound(&engine);
        // The gate holds open for a moment before it shuts.
        drop(half_a_second_more(&engine));
        drop(half_a_second_more(&engine));
        let from = crate::replay::now_us() as u64;
        let mic = last(&half_a_second_more(&engine), &Track::Mic).unwrap_or(0);
        assert!(mic < from, "{mic} after {from}");
        engine.set_vad_threshold(0);
        snapshot_with(&engine, "the open gate records", |s| {
            last(s, &Track::Mic).is_some_and(|at| at > from)
        });
    }

    #[test]
    fn a_thread_still_writing_does_not_hold_up_the_engines_drop() {
        let engine = sharing();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        lock(&engine.inner.replay)
            .ending
            .push(std::thread::spawn(move || {
                let _ = blocked.recv();
            }));
        let (done, dropped) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(engine);
            let _ = done.send(());
        });
        let gave_up = dropped.recv_timeout(WAIT).is_ok();
        drop(release);
        assert!(gave_up, "the drop waits for the thread");
    }
}

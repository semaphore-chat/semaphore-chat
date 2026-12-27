//! Local replay recording of our own screen share, as the engine runs it: when it starts and ends
//! with the share, its switches (the recording, our mic in it, other people in it), and what the app
//! reads back.
//!
//! Off by default: then no encoder is tapped, no layer is kept on and no sound is copied.

use super::*;
use crate::replay::{Done, KeepSlot, Msg, ReplayState, Session};
use livekit::webrtc::native::encoder_tap::EncoderTap;
use semaphore_core::model::ReplayVoiceRules;
use semaphore_replay::{ClipOptions, ClipSound, Limits, Recorder, Snapshot, Sounds, Track};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

type LeftOut = Arc<Mutex<BTreeSet<String>>>;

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
    /// Whether our mic is switched on.
    pub mic: bool,
    /// Whether other people's voices are switched on.
    pub others: bool,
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
    /// A recording that stopped is still being closed: its files may not be deleted yet.
    pub ending: bool,
}

/// The recording as it was when asked. Its files stay until this is dropped, also after the share
/// ends; a voice forgotten meanwhile still goes.
pub struct ReplaySnapshot {
    /// Which recording this is of ([`ReplayStatus::recording`]).
    pub recording: u64,
    pub files: Arc<Snapshot>,
    /// The volume each recorded person was played at when this was taken, in percent.
    pub volumes: HashMap<String, u32>,
    left_out: LeftOut,
    _recorder: Arc<Recorder>,
}

/// A wish for one recording's files as its end leaves them. Dropped, the wish goes.
pub struct ReplayKeep {
    recording: u64,
    slot: Arc<KeepSlot>,
    mixer: Arc<Mixer>,
    left_out: Arc<Mutex<BTreeSet<String>>>,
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
            self.left_out.clone(),
        ))
    }
}

impl ReplaySnapshot {
    /// Whose sound the range from `start_us` to `end_us` holds, and who was left out, as things
    /// are now. A clip may start a few seconds earlier, at the keyframe: pass the start it says.
    pub fn recorded(&self, start_us: u64, end_us: u64) -> ReplayRecorded {
        let mut sounds = self.files.sounds_in(start_us, end_us);
        sounds
            .people
            .retain(|person| self.volumes.get(person) != Some(&0));
        let left_out = lock(&self.left_out)
            .iter()
            .filter(|person| !sounds.people.contains(person))
            .cloned()
            .collect();
        ReplayRecorded { sounds, left_out }
    }

    /// The range as a clip, with each person at the volume they were played at.
    pub fn clip_options(&self, start_us: u64, end_us: u64, sound: ClipSound) -> ClipOptions {
        ClipOptions {
            start_us,
            end_us,
            sound,
            volumes: self
                .volumes
                .iter()
                .map(|(person, percent)| (person.clone(), *percent as f32 / 100.0))
                .collect(),
        }
    }

    fn new(
        recording: u64,
        files: Snapshot,
        recorder: Arc<Recorder>,
        mixer: &Mixer,
        left_out: Arc<Mutex<BTreeSet<String>>>,
    ) -> Self {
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
            left_out,
            _recorder: recorder,
        }
    }
}

/// What a range of a recording holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayRecorded {
    /// The share's sound, our mic, and the people by id.
    pub sounds: Sounds,
    /// The ids of people in the call who don't allow being recorded.
    pub left_out: Vec<String>,
}

#[derive(Default)]
pub(super) struct ReplayControl {
    options: Option<ReplayOptions>,
    mic: bool,
    others: bool,
    /// The refusals already acted on, by person ([`ReplayVoiceRules::refused`]).
    refused: BTreeMap<String, u64>,
    /// Which call ([`ReplayVoiceRules::call`]) the engine is in, 0 while it hasn't been told.
    call: u64,
    /// Who each call's snapshots say was left out. A call's list lasts as long as it is held.
    left_out: HashMap<u64, LeftOut>,
    session: Option<Session>,
    /// Why the share that runs has no recording, or how the last one ended.
    last: ReplayState,
    /// The last recording begun, or that failed to begin.
    recording: u64,
    /// Threads of stopped recordings, for the engine's drop to wait on.
    ending: Vec<std::thread::JoinHandle<()>>,
}

impl ReplayControl {
    /// The current call's list.
    fn left_out(&mut self) -> LeftOut {
        self.left_out.entry(self.call).or_default().clone()
    }

    /// The engine's call is over: what comes next starts a list of its own, and those that
    /// snapshots hold stay as they are.
    pub(super) fn end_call(&mut self) {
        self.call = 0;
        self.left_out.remove(&0);
        self.left_out.retain(|_, list| Arc::strong_count(list) > 1);
    }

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

    /// Whether recordings keep our own mic. Off by default, and separate from the recording
    /// itself and from [`Self::set_replay_others`]. Muted, or with the push-to-talk key up, it is
    /// silence. Switching it off deletes what was recorded of it, also from recordings that ended
    /// and snapshots still held. Switching off waits for the disk: not for a UI thread.
    pub fn set_replay_mic(&self, on: bool) {
        self.replay_switch(
            on,
            |replay, taps| {
                replay.mic = on;
                taps.set_mic_on(on);
                if let Some(session) = &replay.session {
                    session.set_mic(on);
                }
            },
            Msg::MicOff,
            Recorder::forget_mic,
        );
    }

    /// Whether recordings keep other people's voices: those [`Self::set_replay_people`] names, and
    /// nobody else. Off by default. Switching it off deletes theirs, as [`Self::set_replay_mic`]
    /// does ours.
    pub fn set_replay_others(&self, on: bool) {
        self.replay_switch(
            on,
            |replay, taps| {
                replay.others = on;
                taps.set_others_on(on);
                if let Some(session) = &replay.session {
                    session.set_others(on);
                }
            },
            Msg::PeopleOff,
            Recorder::forget_everyone,
        );
    }

    /// Sets a switch. Off, what it had let through goes: from the running recording through its
    /// worker, which holds the unwritten sound, and from those that ended.
    fn replay_switch(
        &self,
        on: bool,
        set: impl FnOnce(&mut ReplayControl, &crate::replay::Taps),
        off: fn(Done) -> Msg,
        forget_ended: fn(&Recorder),
    ) {
        // Only the queue is taken under the lock: the worker takes the lock too.
        let queue = {
            let mut replay = lock(&self.inner.replay);
            set(&mut replay, &self.inner.replay_taps);
            if on {
                return;
            }
            replay.session.as_ref().map(Session::queue)
        };
        // The worker answers with the recording it has seen to, however late that opened.
        let seen_to = queue.and_then(|queue| ask(&queue, off));
        for recorder in self.inner.replay_taps.recorders() {
            if !seen_to
                .as_ref()
                .is_some_and(|seen_to| Arc::ptr_eq(seen_to, &recorder))
            {
                forget_ended(&recorder);
            }
        }
    }

    /// Core's word on who may be recorded. Anyone not named stops being recorded as this returns;
    /// what is stored of someone who refuses is deleted on a thread of its own.
    pub(super) fn apply_replay_rules(&self, rules: &ReplayVoiceRules) {
        self.set_replay_people(rules.people.iter().cloned().collect());
        lock(&self.inner.replay).call = rules.call;
        self.delete_refused(rules);
    }

    /// Takes what `rules` says of who refused: their list in that call's snapshots, and the
    /// deleting of what is stored of them. Nothing about who is recorded changes.
    pub(super) fn delete_refused(&self, rules: &ReplayVoiceRules) {
        let newly: Vec<(String, u64)> = {
            let mut replay = lock(&self.inner.replay);
            let list = replay.left_out.entry(rules.call).or_default().clone();
            *lock(&list) = rules.left_out.clone();
            rules
                .refused
                .iter()
                .filter(|(person, n)| replay.refused.get(*person) != Some(n))
                .map(|(person, n)| (person.clone(), *n))
                .collect()
        };
        if newly.is_empty() {
            return;
        }
        let taps = &self.inner.replay_taps;
        let (queue, recorders) = (
            lock(&self.inner.replay)
                .session
                .as_ref()
                .map(Session::queue),
            taps.recorders(),
        );
        let people: Vec<String> = newly.iter().map(|(person, _)| person.clone()).collect();
        let spawned = std::thread::Builder::new()
            .name("replay-forget".into())
            .spawn(move || {
                for person in people {
                    forget_person(queue.as_ref(), &recorders, &person);
                }
            });
        match spawned {
            // Noted only now, so one that couldn't start is tried at the next rules.
            Ok(_) => lock(&self.inner.replay).refused.extend(newly),
            Err(error) => log::warn!(target: "voice", "replay: couldn't delete a voice: {error}"),
        }
    }

    /// Who may be recorded, by identity: anyone else is left out. The list is for one call: it
    /// is emptied when the call ends and when another is joined, so set it once in the call. Leaving someone out here keeps what is stored of them;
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
        forget_person(queue.as_ref(), &self.inner.replay_taps.recorders(), person);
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
            lock(&self.inner.replay).left_out(),
        ))
    }

    /// Asks for `recording`'s files as its end will leave them. `None` when it isn't the one
    /// that runs.
    pub fn replay_keep(&self, recording: u64) -> Option<ReplayKeep> {
        let mut replay = lock(&self.inner.replay);
        let left_out = replay.left_out();
        let session = replay.session.as_ref()?;
        (session.id() == recording).then(|| ReplayKeep {
            recording,
            slot: session.keep(),
            mixer: self.inner.mixer.clone(),
            left_out,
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
            mic: replay.mic,
            others: replay.others,
            video_gaps: session.map_or(0, Session::video_gaps),
            sound_dropped: self.inner.replay_taps.dropped(),
            write_dropped: session
                .and_then(Session::recorder)
                .map_or(0, |recorder| recorder.stats().dropped),
            recording: replay.recording,
            video_us: session.and_then(Session::video_span),
            ending: replay.ending.iter().any(|thread| !thread.is_finished()),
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
            replay.mic,
            replay.others,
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

/// Has the worker do something, and waits for the recording it did it in.
fn ask(queue: &SyncSender<Msg>, what: impl FnOnce(Done) -> Msg) -> Option<Arc<Recorder>> {
    let (done, answer) = sync_channel(1);
    queue.send(what(done)).ok()?;
    answer.recv().ok()
}

/// Deletes what is stored of `person`: through the running recording's worker first, which holds
/// their unwritten sound. That recording is left to it: deleting there again could take, and
/// bar, what they say after allowing it again.
fn forget_person(queue: Option<&SyncSender<Msg>>, recorders: &[Arc<Recorder>], person: &str) {
    let seen_to = queue.and_then(|queue| ask(queue, |done| Msg::Forget(person.to_owned(), done)));
    for recorder in recorders {
        if !seen_to
            .as_ref()
            .is_some_and(|seen_to| Arc::ptr_eq(seen_to, recorder))
        {
            recorder.forget(person);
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

    /// Both voice switches.
    fn voices(engine: &LiveKitEngine, on: bool) {
        engine.set_replay_mic(on);
        engine.set_replay_others(on);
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

        voices(&engine, true);
        has(&engine, Track::Mic);
    }

    /// The record files in the recording's folders that hold a voice: the mic's or a person's.
    fn voice_files(folder: &Folder) -> Vec<String> {
        std::fs::read_dir(&folder.0)
            .unwrap()
            .flatten()
            .flat_map(|session| std::fs::read_dir(session.path()).unwrap().flatten())
            .map(|file| file.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("m-") || name.starts_with("p-"))
            .collect()
    }

    /// Call 1's rules, with `refused` refusing now.
    fn rules(people: &[&str], refused: &[(&str, u64)]) -> ReplayVoiceRules {
        ReplayVoiceRules {
            call: 1,
            accepted: true,
            people: people.iter().map(|p| (*p).to_owned()).collect(),
            left_out: refused.iter().map(|(p, _)| (*p).to_owned()).collect(),
            refused: refused.iter().map(|(p, n)| ((*p).to_owned(), *n)).collect(),
            ..ReplayVoiceRules::default()
        }
    }

    #[test]
    fn with_both_switches_off_no_file_holds_a_voice() {
        let folder = Folder::new("none");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        record(&engine);
        start_share_sound(&engine);
        engine.apply_replay_rules(&rules(&["ana"], &[]));
        speak(&person(&engine, "ana"));
        drop(half_a_second_more(&engine));
        assert_eq!(voice_files(&folder), Vec::<String>::new());
    }

    #[test]
    fn each_switch_works_alone_and_deletes_only_its_own() {
        let folder = Folder::new("switches");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        record(&engine);
        start_share_sound(&engine);
        engine.set_replay_people(["ana".to_owned()].into());
        let ana = Track::Person("ana".into());

        engine.set_replay_mic(true);
        speak(&person(&engine, "ana"));
        has(&engine, Track::Mic);
        assert!(!tracks(&half_a_second_more(&engine)).contains(&ana));
        assert!(engine.replay_status().mic && !engine.replay_status().others);

        engine.set_replay_others(true);
        speak(&person(&engine, "ana"));
        let held = has(&engine, ana.clone());
        engine.set_replay_mic(false);
        assert_eq!(last(&held, &Track::Mic), None, "the mic goes");
        assert!(last(&held, &ana).is_some(), "they stay");
        assert_eq!(engine.inner.replay_taps.mic_start(480, 0), None);
        drop(half_a_second_more(&engine));
        assert!(
            voice_files(&folder)
                .iter()
                .all(|name| name.starts_with("p-"))
        );

        // On again during the same call.
        engine.set_replay_mic(true);
        let held = has(&engine, Track::Mic);
        engine.set_replay_others(false);
        assert_eq!(last(&held, &ana), None, "they go");
        assert!(last(&held, &Track::Mic).is_some(), "the mic stays");
        speak(&person(&engine, "ana"));
        let now = half_a_second_more(&engine);
        assert!(!tracks(&now).contains(&ana));
    }

    #[test]
    fn two_people_at_once_are_both_named_and_one_who_opts_out_goes() {
        let folder = Folder::new("two");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        voices(&engine, true);
        record(&engine);
        start_share_sound(&engine);
        engine.apply_replay_rules(&rules(&["ana", "ben"], &[("cam", 1)]));
        engine.set_participant_volume("ana", 40);
        let (ana, ben) = (person(&engine, "ana"), person(&engine, "ben"));
        let from = crate::replay::now_us() as u64;
        for _ in 0..50 {
            ana.frame(&[1_000; 480]);
            ben.frame(&[2_000; 480]);
            std::thread::sleep(Duration::from_millis(10));
        }
        let held = snapshot_with(&engine, "both voices and the mic", |s| {
            let sounds = s.recorded(from, u64::MAX).sounds;
            sounds.people == ["ana", "ben"] && sounds.mic && sounds.share
        });
        assert_eq!(held.recorded(from, u64::MAX).left_out, ["cam"]);
        let before = held.recorded(0, from.saturating_sub(5_000_000)).sounds;
        assert_eq!(before, Sounds::default(), "nothing in an earlier range");
        let options = held.clip_options(from, u64::MAX, ClipSound::default());
        assert_eq!(options.volumes["ana"], 0.4);
        assert_eq!(options.volumes["ben"], 1.0);

        // Not on the list any more, without having refused: what they said stays.
        engine.apply_replay_rules(&rules(&["ben"], &[("cam", 1)]));
        ana.frame(&[1_000; 480]);
        assert_eq!(held.recorded(from, u64::MAX).sounds.people, ["ana", "ben"]);

        // Refusing: gone, also from the snapshot an open dialog holds.
        engine.apply_replay_rules(&rules(&[], &[("ana", 2), ("cam", 1)]));
        ben.frame(&[2_000; 480]);
        let deadline = Instant::now() + WAIT;
        while held.recorded(from, u64::MAX).sounds.people != ["ben"] {
            assert!(Instant::now() < deadline, "ana stays");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(held.recorded(from, u64::MAX).left_out, ["ana", "cam"]);
    }

    #[test]
    fn a_muted_mic_and_an_unpressed_key_store_nothing() {
        let folder = Folder::new("mute");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        voices(&engine, true);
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
        voices(&engine, true);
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
        voices(&engine, true);
        record(&engine);
        engine.set_replay_people(["ana".to_owned()].into());
        let track = Track::Person("ana".into());
        speak(&person(&engine, "ana"));
        let held = has(&engine, track.clone());
        voices(&engine, false);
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
            voices(&other, false);
            let _ = done.send(());
        });
        if returned.recv_timeout(WAIT).is_err() {
            // Dropping it would wait as well.
            std::mem::forget(engine);
            panic!("switching voices off never returned");
        }
    }

    #[test]
    fn the_list_of_people_lasts_one_call() {
        let folder = Folder::new("list");
        let engine = sharing();
        voices(&engine, true);
        engine.set_replay_recording(Some(folder.options()));
        engine.set_replay_people(["ana".to_owned()].into());
        engine.inner.end_media();
        let (mic_tx, _mic_rx) = mpsc::channel(1);
        engine.inner.start_audio(mic_tx);
        record(&engine);
        start_share_sound(&engine);
        speak(&person(&engine, "ana"));
        let now = half_a_second_more(&engine);
        assert!(!tracks(&now).contains(&Track::Person("ana".into())));
    }

    /// Core says its rules only when they change, so the engine keeps them.
    #[test]
    fn recording_off_and_on_in_a_call_keeps_who_may_be_recorded() {
        let folder = Folder::new("again");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        voices(&engine, true);
        engine.apply_replay_rules(&rules(&["ana"], &[]));
        engine.set_replay_recording(None);
        engine.set_replay_recording(Some(folder.options()));
        record(&engine);
        start_share_sound(&engine);
        speak(&person(&engine, "ana"));
        has(&engine, Track::Person("ana".into()));
    }

    #[test]
    fn others_off_while_the_recording_opens_can_be_switched_on_again() {
        let folder = Folder::new("opening");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        voices(&engine, true);
        engine.apply_replay_rules(&rules(&["ana"], &[]));
        record(&engine);
        engine.set_replay_others(false);
        start_share_sound(&engine);
        drop(half_a_second_more(&engine));
        engine.set_replay_others(true);
        speak(&person(&engine, "ana"));
        has(&engine, Track::Person("ana".into()));
    }

    #[test]
    fn a_held_snapshot_keeps_its_own_calls_left_out() {
        let folder = Folder::new("left-out");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        voices(&engine, true);
        engine.apply_replay_rules(&rules(&["ana"], &[("cam", 1)]));
        record(&engine);
        start_share_sound(&engine);
        let held = half_a_second_more(&engine);
        assert_eq!(held.recorded(0, u64::MAX).left_out, ["cam"]);
        engine.inner.end_media();
        let next = ReplayVoiceRules {
            call: 2,
            ..rules(&[], &[("dan", 2)])
        };
        engine.apply_replay_rules(&next);
        assert_eq!(held.recorded(0, u64::MAX).left_out, ["cam"]);
        // A later "no" from the first call still shows in it.
        engine.delete_refused(&rules(&[], &[("cam", 1), ("eve", 3)]));
        assert_eq!(held.recorded(0, u64::MAX).left_out, ["cam", "eve"]);
    }

    /// The status says a stopped recording is closing until its files are gone.
    #[test]
    fn a_stopped_recording_is_ending_until_its_files_are_deleted() {
        let folder = Folder::new("ending");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        voices(&engine, true);
        record(&engine);
        engine.set_replay_recording(None);
        let deadline = Instant::now() + WAIT;
        while engine.replay_status().ending {
            assert!(Instant::now() < deadline, "never closed");
            std::thread::sleep(Duration::from_millis(5));
        }
        let left: Vec<_> = files_under(&folder.0)
            .into_iter()
            .filter(|path| path.extension().is_some_and(|ext| ext == "rec"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    fn files_under(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return Vec::new();
        };
        entries
            .flatten()
            .flat_map(|entry| match entry.path() {
                path if path.is_dir() => files_under(&path),
                path => vec![path],
            })
            .collect()
    }

    #[test]
    fn a_refusal_from_a_server_without_the_call_deletes_and_allows_nobody() {
        let folder = Folder::new("elsewhere");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        voices(&engine, true);
        engine.apply_replay_rules(&rules(&["ana"], &[]));
        record(&engine);
        let ana = Track::Person("ana".into());
        speak(&person(&engine, "ana"));
        let held = has(&engine, ana.clone());
        let other = ReplayVoiceRules {
            call: 7,
            ..rules(&["ben"], &[("ana", 9)])
        };
        engine.delete_refused(&other);
        let deadline = Instant::now() + WAIT;
        while last(&held, &ana).is_some() {
            assert!(Instant::now() < deadline, "ana stays");
            std::thread::sleep(Duration::from_millis(10));
        }
        speak(&person(&engine, "ben"));
        let now = has(&engine, Track::Mic);
        assert!(!tracks(&now).contains(&Track::Person("ben".into())));
    }

    /// The worker has forgotten her; what she says next must not be lost to a second delete.
    #[test]
    fn the_running_recording_is_left_to_its_worker() {
        let folder = Folder::new("toggle");
        let recorder = Arc::new(Recorder::open(&folder.0, folder.options().limits).expect("opens"));
        let (queue, messages) = sync_channel(1);
        let worker = {
            let recorder = recorder.clone();
            std::thread::spawn(move || {
                let Ok(Msg::Forget(person, done)) = messages.recv() else {
                    panic!("not asked to forget");
                };
                recorder.forget(&person);
                // Her sound from after the "yes", before anyone hears the worker is done.
                recorder.allow(&person);
                let at = crate::replay::now_us() as u64;
                recorder.push_audio(at, Track::Person(person), 48_000, 1, &[1, 2, 3]);
                done.send(recorder.clone()).expect("waited for");
            })
        };
        forget_person(Some(&queue), std::slice::from_ref(&recorder), "ana");
        worker.join().expect("the worker");
        let tracks: Vec<Track> = recorder
            .snapshot()
            .into_iter()
            .flat_map(|snapshot| snapshot.tracks())
            .map(|t| t.track)
            .collect();
        assert_eq!(tracks, [Track::Person("ana".into())]);
    }

    #[test]
    fn voices_off_reaches_recordings_that_ended() {
        let folder = Folder::new("ended");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        voices(&engine, true);
        engine.set_replay_people(["ana".to_owned()].into());
        let track = Track::Person("ana".into());
        let mut held = Vec::new();
        for _ in 0..2 {
            record(&engine);
            speak(&person(&engine, "ana"));
            held.push(has(&engine, track.clone()));
        }
        engine.inner.replay_stop();
        voices(&engine, false);
        for snapshot in &held {
            assert_eq!(last(snapshot, &track), None);
        }
    }

    #[test]
    fn a_queued_sound_of_someone_no_longer_recorded_is_not_stored() {
        let folder = Folder::new("queued");
        let engine = sharing();
        engine.set_replay_recording(Some(folder.options()));
        voices(&engine, true);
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
        voices(&engine, true);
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

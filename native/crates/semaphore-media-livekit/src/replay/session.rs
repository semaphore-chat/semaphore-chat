//! One share's recording: the encoder tap, the recorder and the two threads that feed it. The
//! worker (`replay-sound`) opens the recorder, encodes the sound and ends it all; `replay-video`
//! writes the tap's frames. Nothing here runs on an encoder or audio thread.

use super::timeline::{Packet, Timeline};
use super::{ReplayState, Samples, Sound, Taps, Voice};
use livekit::webrtc::native::encoder_tap::{EncodedFrame, EncoderTap};
use semaphore_replay::{Limits, Recorder, RecorderState, Snapshot, StopReason, Track};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Encoded frames waiting for the writer: two seconds at 60 fps.
const VIDEO_QUEUE: usize = 120;
/// Sounds waiting for the worker: about a second of a busy call.
const SOUND_QUEUE: usize = 512;
/// A voice that sends nothing for this long has its tail written.
const IDLE: Duration = Duration::from_millis(200);

/// Where the worker says it is done, with the recording it did it in.
pub(crate) type Done = SyncSender<Arc<Recorder>>;

pub(crate) enum Msg {
    Sound(Sound),
    /// Delete one person's voice.
    Forget(String, Done),
    /// The mic was switched off: delete it.
    MicOff(Done),
    /// Other people were switched off: delete every one of theirs.
    PeopleOff(Done),
    /// Write the whole packets that wait, and hand out the files with the recorder that holds
    /// them.
    Snapshot(SyncSender<Option<(Snapshot, Arc<Recorder>)>>),
}

/// The files of a recording and the recorder that holds them.
pub(crate) type Files = Option<(Snapshot, Arc<Recorder>)>;

/// Where a recording leaves its files for one who wants them when it ends: `None` until then.
#[derive(Default)]
pub(crate) struct KeepSlot {
    files: Mutex<Option<Files>>,
    ended: Condvar,
}

impl KeepSlot {
    fn give(&self, files: Files) {
        *self.files.lock().unwrap_or_else(|p| p.into_inner()) = Some(files);
        self.ended.notify_all();
    }

    /// The files the recording's end left, waiting `wait` at most. Once.
    pub(crate) fn take(&self, wait: Duration) -> Files {
        let files = self.files.lock().unwrap_or_else(|p| p.into_inner());
        let (mut files, _) = self
            .ended
            .wait_timeout_while(files, wait, |files| files.is_none())
            .unwrap_or_else(|p| p.into_inner());
        files.take().flatten()
    }
}

struct Shared {
    id: u64,
    taps: Arc<Taps>,
    tap: EncoderTap,
    state: Mutex<ReplayState>,
    recorder: OnceLock<Arc<Recorder>>,
    /// Times the video lost frames because the writer was behind the encoder.
    video_gaps: AtomicU64,
    /// Told to stop: what ends from here on is no news.
    stopped: AtomicBool,
    /// Called when the recording ends by itself.
    on_end: Box<dyn Fn() + Send + Sync>,
    /// Who wants the files when the worker ends; `None` once it has.
    keeps: Mutex<Option<Vec<Weak<KeepSlot>>>>,
    /// How much to keep, once changed: for a recorder that isn't open yet.
    keep: Mutex<Option<(Duration, u64)>>,
}

impl Shared {
    /// The worker's last word: everyone who still wants the files gets them.
    fn hand_over(&self, recorder: Option<&Arc<Recorder>>) {
        let keeps = self.keeps.lock().unwrap_or_else(|p| p.into_inner()).take();
        for keep in keeps
            .into_iter()
            .flatten()
            .filter_map(|keep| keep.upgrade())
        {
            keep.give(recorder.and_then(|r| r.snapshot().map(|files| (files, r.clone()))));
        }
    }

    fn state(&self) -> ReplayState {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if state != ReplayState::Recording {
            return state;
        }
        match self.recorder.get().map(|recorder| recorder.state()) {
            Some(RecorderState::Stopped(StopReason::LowSpace)) => ReplayState::DiskFull,
            Some(RecorderState::Stopped(StopReason::WriteError(why))) => ReplayState::Failed(why),
            _ => ReplayState::Recording,
        }
    }

    /// One of the recording's own threads ends it: the taps go, and `why` is what the status says.
    fn end(&self, why: ReplayState) {
        {
            let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if *state != ReplayState::Recording || self.stopped.load(Ordering::SeqCst) {
                return;
            }
            log::warn!(target: "voice", "replay: recording ended: {why:?}");
            *state = why;
        }
        self.taps.remove(self.id);
        self.tap.detach();
        (self.on_end)();
    }
}

/// A recording while its share runs.
pub(crate) struct Session {
    shared: Arc<Shared>,
    queue: SyncSender<Msg>,
    thread: JoinHandle<()>,
}

impl Session {
    /// Starts recording into a new folder under `folder`. Returns at once: the disk is the
    /// worker's business.
    pub(crate) fn start(
        id: u64,
        taps: Arc<Taps>,
        folder: PathBuf,
        limits: Limits,
        mic: bool,
        others: bool,
        on_end: Box<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let tap = EncoderTap::new();
        // Before the share is published, so its first keyframe is caught.
        let frames = tap.attach(VIDEO_QUEUE);
        let shared = Arc::new(Shared {
            id,
            taps: taps.clone(),
            tap,
            state: Mutex::new(ReplayState::Recording),
            recorder: OnceLock::new(),
            video_gaps: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
            on_end,
            keeps: Mutex::new(Some(Vec::new())),
            keep: Mutex::default(),
        });
        let (queue, sounds) = sync_channel(SOUND_QUEUE);
        let worker = shared.clone();
        // Before the worker runs: a recording that ends at once must find them to take out.
        taps.install_share(id, queue.clone());
        if mic {
            taps.install_mic(id, queue.clone());
        }
        if others {
            taps.install_people(id, queue.clone());
        }
        let thread = std::thread::Builder::new()
            .name("replay-sound".into())
            .spawn(move || work(worker, &folder, limits, frames, sounds))
            .inspect_err(|_| taps.remove(id))?;
        Ok(Self {
            shared,
            queue,
            thread,
        })
    }

    pub(crate) fn id(&self) -> u64 {
        self.shared.id
    }

    /// The files are to be left here when the recording ends, for as long as the slot lives.
    pub(crate) fn keep(&self) -> Arc<KeepSlot> {
        let slot = Arc::new(KeepSlot::default());
        match &mut *self.shared.keeps.lock().unwrap_or_else(|p| p.into_inner()) {
            Some(keeps) => keeps.push(Arc::downgrade(&slot)),
            None => slot.give(None),
        }
        slot
    }

    /// The first and last times of the recorded picture.
    pub(crate) fn video_span(&self) -> Option<(u64, u64)> {
        self.shared.recorder.get()?.video_span()
    }

    pub(crate) fn tap(&self) -> EncoderTap {
        self.shared.tap.clone()
    }

    pub(crate) fn state(&self) -> ReplayState {
        self.shared.state()
    }

    pub(crate) fn recorder(&self) -> Option<Arc<Recorder>> {
        self.shared.recorder.get().cloned()
    }

    pub(crate) fn video_gaps(&self) -> u64 {
        self.shared.video_gaps.load(Ordering::Relaxed)
    }

    /// For the messages that wait for the worker's answer.
    pub(crate) fn queue(&self) -> SyncSender<Msg> {
        self.queue.clone()
    }

    /// Changes how much is kept. Never waits.
    pub(crate) fn set_keep(&self, keep: Duration, max_total_bytes: u64) {
        let mut wanted = self.shared.keep.lock().unwrap_or_else(|p| p.into_inner());
        *wanted = Some((keep, max_total_bytes));
        if let Some(recorder) = self.shared.recorder.get() {
            recorder.set_keep(keep, max_total_bytes);
        }
    }

    /// Installs or takes out the mic's tap. Never waits.
    pub(crate) fn set_mic(&self, on: bool) {
        if on {
            self.install(|taps, id, queue| taps.install_mic(id, queue));
        } else {
            self.shared.taps.remove_mic(self.shared.id);
        }
    }

    /// The same for other people's.
    pub(crate) fn set_others(&self, on: bool) {
        if on {
            self.install(|taps, id, queue| taps.install_people(id, queue));
        } else {
            self.shared.taps.remove_people(self.shared.id);
        }
    }

    fn install(&self, tap: impl FnOnce(&Taps, u64, SyncSender<Msg>)) {
        let shared = &self.shared;
        // Held over the install, so an ending can't come between and leave it in.
        let state = shared.state.lock().unwrap_or_else(|p| p.into_inner());
        if *state == ReplayState::Recording {
            tap(&shared.taps, shared.id, self.queue.clone());
        }
    }

    /// Takes the taps out at once and lets the threads finish on their own: the caller never
    /// waits for the disk. The handle is for whoever must know they're gone.
    pub(crate) fn stop(self) -> JoinHandle<()> {
        self.shared.stopped.store(true, Ordering::SeqCst);
        self.shared.taps.remove(self.shared.id);
        self.shared.tap.detach();
        // Dropping the last sender ends the worker.
        drop(self.queue);
        self.thread
    }
}

fn work(
    shared: Arc<Shared>,
    folder: &Path,
    limits: Limits,
    frames: Receiver<EncodedFrame>,
    sounds: Receiver<Msg>,
) {
    if let Err(error) = semaphore_replay::sweep(folder) {
        log::warn!(target: "voice", "replay: old recordings weren't cleared: {error}");
    }
    let recorder = match Recorder::open(folder, limits) {
        Ok(recorder) => Arc::new(recorder),
        Err(semaphore_replay::Error::LowSpace { .. }) => {
            shared.end(ReplayState::DiskFull);
            shared.hand_over(None);
            return;
        }
        Err(error) => {
            shared.end(ReplayState::Failed(error.to_string()));
            shared.hand_over(None);
            return;
        }
    };
    {
        // Under the lock, so a change can't come between the two.
        let wanted = shared.keep.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((keep, max_total_bytes)) = *wanted {
            recorder.set_keep(keep, max_total_bytes);
        }
        let _ = shared.recorder.set(recorder.clone());
    }
    // After the set: a listed recorder of the running recording is always known as that.
    shared.taps.list_recorder(&recorder);
    let video = {
        let (shared, recorder) = (shared.clone(), recorder.clone());
        std::thread::Builder::new()
            .name("replay-video".into())
            .spawn(move || write_video(&shared, &recorder, frames))
    };
    let video = match video {
        Ok(video) => video,
        Err(error) => {
            shared.end(ReplayState::Failed(error.to_string()));
            shared.hand_over(None);
            recorder.stop();
            return;
        }
    };
    let mut voices = Voices::new(&recorder);
    loop {
        match sounds.recv_timeout(IDLE) {
            Ok(Msg::Sound(sound)) => {
                if shared.taps.keeps(&sound.voice) {
                    voices.add(sound);
                }
            }
            Ok(Msg::Forget(person, done)) => {
                voices.forget(&person);
                let _ = done.send(recorder.clone());
            }
            Ok(Msg::MicOff(done)) => {
                voices.forget_mic();
                let _ = done.send(recorder.clone());
            }
            Ok(Msg::PeopleOff(done)) => {
                voices.forget_all();
                let _ = done.send(recorder.clone());
            }
            Ok(Msg::Snapshot(answer)) => {
                voices.write_whole_packets();
                let files = recorder.snapshot();
                let _ = answer.send(files.map(|files| (files, recorder.clone())));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        voices.flush(IDLE);
    }
    // The tap is detached by now, or never will be fed again.
    shared.tap.detach();
    let _ = video.join();
    // Nothing more comes, so the last packets are filled up and written.
    voices.flush(Duration::ZERO);
    shared.hand_over(Some(&recorder));
    recorder.stop();
}

fn write_video(shared: &Shared, recorder: &Recorder, frames: Receiver<EncodedFrame>) {
    while let Ok(frame) = frames.recv() {
        if !frame.codec.eq_ignore_ascii_case("H264") {
            shared.end(ReplayState::NotH264(None));
            recorder.stop();
            return;
        }
        if frame.after_gap {
            shared.video_gaps.fetch_add(1, Ordering::Relaxed);
        }
        recorder.push_video(
            frame.capture_time_us.max(0) as u64,
            frame.width,
            frame.height,
            frame.keyframe,
            &frame.data,
        );
        match recorder.state() {
            RecorderState::Recording => {}
            RecorderState::Stopped(StopReason::LowSpace) => {
                shared.end(ReplayState::DiskFull);
                return;
            }
            RecorderState::Stopped(StopReason::WriteError(why)) => {
                shared.end(ReplayState::Failed(why));
                return;
            }
        }
    }
}

struct Line {
    timeline: Timeline,
    last: Instant,
}

/// The worker's encoders, one per voice.
struct Voices<'a> {
    recorder: &'a Recorder,
    lines: HashMap<Voice, Line>,
    /// Other people with anything stored, or once stored.
    people: HashSet<String>,
}

impl<'a> Voices<'a> {
    fn new(recorder: &'a Recorder) -> Self {
        Self {
            recorder,
            lines: HashMap::new(),
            people: HashSet::new(),
        }
    }

    fn add(&mut self, sound: Sound) {
        let (channels, bitrate) = match sound.voice {
            Voice::Share => (2, 128_000),
            _ => (1, 48_000),
        };
        if sound.voice == Voice::Mic && !self.lines.contains_key(&Voice::Mic) {
            // A sound from after a `forget_mic` means it is switched on again.
            self.recorder.allow_mic();
        }
        if let Voice::Person(person) = &sound.voice
            && self.people.insert(person.clone())
        {
            // A sound from after a `forget` means they may be recorded again.
            self.recorder.allow(person);
        }
        let line = match self.lines.entry(sound.voice.clone()) {
            std::collections::hash_map::Entry::Occupied(line) => line.into_mut(),
            std::collections::hash_map::Entry::Vacant(free) => {
                match Timeline::new(channels, bitrate) {
                    Ok(timeline) => free.insert(Line {
                        timeline,
                        last: Instant::now(),
                    }),
                    Err(error) => {
                        log::warn!(target: "voice", "replay: {error}");
                        return;
                    }
                }
            }
        };
        line.last = Instant::now();
        let samples = match sound.samples {
            Samples::Voice(samples) => samples,
            Samples::Share(samples) => samples
                .iter()
                .map(|sample| (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
                .collect(),
        };
        let mut packets = Vec::new();
        line.timeline
            .add(&sound.source, sound.at_us, &samples, &mut packets);
        write(self.recorder, &sound.voice, packets);
    }

    /// Writes the tail of every voice quiet for `idle`.
    fn flush(&mut self, idle: Duration) {
        for (voice, line) in &mut self.lines {
            if line.last.elapsed() >= idle {
                let mut packets = Vec::new();
                line.timeline.flush(&mut packets);
                write(self.recorder, voice, packets);
            }
        }
    }

    /// For a snapshot of a running recording, which must not change what is recorded: only whole
    /// packets are written and the unfinished one stays. A person's track can have two sources,
    /// whose sound is still to be mixed, so theirs waits as it does anyway.
    fn write_whole_packets(&mut self) {
        for (voice, line) in &mut self.lines {
            if !matches!(voice, Voice::Person(_)) {
                let mut packets = Vec::new();
                line.timeline.write_whole_packets(&mut packets);
                write(self.recorder, voice, packets);
            }
        }
    }

    fn forget(&mut self, person: &str) {
        self.lines.remove(&Voice::Person(person.to_owned()));
        self.people.remove(person);
        self.recorder.forget(person);
    }

    fn forget_mic(&mut self) {
        self.lines.remove(&Voice::Mic);
        self.recorder.forget_mic();
    }

    fn forget_all(&mut self) {
        for person in std::mem::take(&mut self.people) {
            self.forget(&person);
        }
    }
}

fn write(recorder: &Recorder, voice: &Voice, packets: Vec<Packet>) {
    let (track, channels) = match voice {
        Voice::Share => (Track::ShareSound, 2),
        Voice::Mic => (Track::Mic, 1),
        Voice::Person(person) => (Track::Person(person.clone()), 1),
    };
    for packet in packets {
        recorder.push_audio(
            packet.time_us,
            track.clone(),
            crate::audio::SAMPLE_RATE,
            channels,
            &packet.data,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: Duration = Duration::from_secs(20);

    /// The share's sound as the worker records it, with a snapshot asked every `every` chunks.
    fn record(every: Option<i64>) -> Vec<(u64, Vec<u8>)> {
        let folder = std::env::temp_dir().join(format!(
            "replay-worker-{}-{}",
            std::process::id(),
            every.unwrap_or(0)
        ));
        let limits = Limits {
            min_free_to_start: 0,
            min_free_after: 0,
            ..Limits::default()
        };
        let session = Session::start(
            1,
            Arc::default(),
            folder.clone(),
            limits,
            false,
            false,
            Box::new(|| {}),
        )
        .unwrap();
        let keep = session.keep();
        let queue = session.queue();
        let source: Arc<str> = Arc::from("");
        let began = crate::replay::now_us();
        // 10 ms chunks of a ramp, so a sample moved or dropped changes the packets.
        for i in 0..300i64 {
            queue
                .send(Msg::Sound(Sound {
                    voice: Voice::Share,
                    source: source.clone(),
                    at_us: began + i * 10_000,
                    samples: Samples::Share(
                        (0..960)
                            .map(|n| ((i * 960 + n) % 4_000) as f32 / 8_000.)
                            .collect(),
                    ),
                }))
                .unwrap();
            if every.is_some_and(|every| i % every == every - 1) {
                let (answer, files) = sync_channel(1);
                queue.send(Msg::Snapshot(answer)).unwrap();
                files.recv_timeout(WAIT).unwrap();
            }
        }
        drop(queue);
        let thread = session.stop();
        let (files, recorder) = keep.take(WAIT).expect("the files of the end");
        thread.join().unwrap();
        let packets = files
            .records(&Track::ShareSound, 0)
            .map(|record| (record.time - began as u64, record.data))
            .collect();
        drop((files, recorder));
        let _ = std::fs::remove_dir_all(&folder);
        packets
    }

    /// An open capture dialog takes snapshots while the sound runs: what is recorded must be as
    /// if it had not.
    #[test]
    fn snapshots_of_a_running_recording_leave_the_sound_as_it_is() {
        let untouched = record(None);
        assert_eq!(untouched.len(), 150);
        assert!(
            record(Some(51)) == untouched,
            "the snapshots changed the sound"
        );
    }

    /// A length changed before the recorder is open is the one it keeps.
    #[test]
    fn a_length_changed_while_the_recorder_opens_is_kept() {
        let folder = std::env::temp_dir().join(format!("replay-early-{}", std::process::id()));
        // Old files to clear keep the recorder from opening at once.
        let old = folder.join("999999-aaaaaaaaaaaaaaaa");
        std::fs::create_dir_all(&old).unwrap();
        for i in 0..20_000 {
            std::fs::write(old.join(format!("s-{i}.rec")), b"").unwrap();
        }
        let limits = Limits {
            roll_interval: Duration::from_millis(500),
            min_free_to_start: 0,
            min_free_after: 0,
            ..Limits::default()
        };
        let session = Session::start(
            1,
            Arc::default(),
            folder.clone(),
            limits,
            false,
            false,
            Box::new(|| {}),
        )
        .unwrap();
        session.set_keep(Duration::from_secs(1), u64::MAX);
        let keep = session.keep();
        let queue = session.queue();
        let source: Arc<str> = Arc::from("");
        let began = crate::replay::now_us();
        // Ten seconds of sound, on its own clock.
        for i in 0..1000i64 {
            queue
                .send(Msg::Sound(Sound {
                    voice: Voice::Share,
                    source: source.clone(),
                    at_us: began + i * 10_000,
                    samples: Samples::Share(vec![0.1; 960]),
                }))
                .unwrap();
        }
        drop(queue);
        let thread = session.stop();
        let (files, recorder) = keep.take(WAIT).expect("the files of the end");
        thread.join().unwrap();
        let first = files.records(&Track::ShareSound, 0).next().expect("sound");
        assert!(
            first.time - began as u64 > 7_000_000,
            "kept from {}",
            first.time - began as u64
        );
        drop((files, recorder));
        let _ = std::fs::remove_dir_all(&folder);
    }
}

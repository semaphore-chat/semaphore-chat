//! A recording engine for tests: it keeps real recordings (pushed pictures, no encoder), and
//! notes what it was asked.

use super::{Holds, Kept, Recordings, Taken, lock};
use semaphore_media_livekit::{ReplayOptions, ReplayRecorded, ReplayState, ReplayStatus};
use semaphore_replay::{ClipError, ClipOptions, ClipSound, Limits, Recorder, Snapshot, Track};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

/// Longer than anything here takes: a wait that runs out fails its test.
pub const LIMIT: Duration = Duration::from_secs(10);

/// A folder of its own, removed when the test ends.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "semaphore-app-replays-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a test folder");
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Waits for `condition`, by polling.
pub fn until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A recorder with `seconds + 1` pictures, a second apart.
pub fn recorder(folder: &Path, seconds: u64) -> Arc<Recorder> {
    let recorder = empty(folder);
    push(&recorder, 0..=seconds);
    recorder
}

fn empty(folder: &Path) -> Arc<Recorder> {
    let limits = Limits {
        min_free_to_start: 0,
        min_free_after: 0,
        ..Limits::default()
    };
    Arc::new(Recorder::open(folder, limits).expect("a recorder"))
}

/// A picture for each of `seconds` on the recording's own clock: nothing waits for them to pass.
fn push(recorder: &Recorder, seconds: std::ops::RangeInclusive<u64>) {
    for second in seconds {
        let picture = [
            0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80, 0, 0, 0, 1,
            0x65, 0x88, 0x84, 0x00,
        ];
        recorder.push_video(second * 1_000_000, 640, 360, true, &picture);
    }
    // Waits for the writer.
    drop(recorder.snapshot());
}

/// What the fake engine holds with a recording's files.
/// Something a test has run at a point of its choosing.
type Hook = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

fn run(hook: &Hook) {
    let first = lock(hook).take();
    if let Some(run) = first {
        run();
    }
}

struct FakeHeld {
    looked: Hook,
    _note: DropNote,
    _recorder: Arc<Recorder>,
    snapshot: Arc<Snapshot>,
    left_out: Arc<Mutex<BTreeSet<String>>>,
}

impl Holds for FakeHeld {
    fn recorded(&self, start_us: u64, end_us: u64) -> ReplayRecorded {
        run(&self.looked);
        let sounds = self.snapshot.sounds_in(start_us, end_us);
        let left_out = lock(&self.left_out)
            .iter()
            .filter(|person| !sounds.people.contains(person))
            .cloned()
            .collect();
        ReplayRecorded { sounds, left_out }
    }
}

/// Says on which thread the engine's hold went.
struct DropNote(Arc<Mutex<Vec<ThreadId>>>, Hook);

impl Drop for DropNote {
    fn drop(&mut self) {
        run(&self.1);
        lock(&self.0).push(std::thread::current().id());
    }
}

struct Running {
    id: u64,
    recorder: Arc<Recorder>,
    keeps: Vec<Weak<Mutex<Option<Taken>>>>,
}

#[derive(Default)]
struct State {
    options: bool,
    /// What the engine was last told to keep.
    limits: Option<Limits>,
    voices: Vec<bool>,
    /// The volumes the next files taken say, in percent.
    volumes: std::collections::HashMap<String, u32>,
    running: Option<Running>,
    last_id: u64,
    full: bool,
    failed: bool,
    /// Every recording's recorder, through which a voice is deleted.
    recorders: Vec<Weak<Recorder>>,
}

pub struct Fake {
    pub folder: Folder,
    state: Mutex<State>,
    /// Snapshots taken of a running recording.
    pub snapshots: AtomicUsize,
    /// Looks at the status.
    pub looks: AtomicUsize,
    /// The threads that dropped what was held.
    pub dropped: Arc<Mutex<Vec<ThreadId>>>,
    /// Who the call leaves out, as snapshots say.
    left_out: Arc<Mutex<BTreeSet<String>>>,
    /// A stopped recording is still being closed.
    pub ending: AtomicBool,
    /// Times the writer fails a clip because a voice was deleted under it.
    pub forgotten_writes: AtomicUsize,
    /// Run once, inside the real writer's next clip, before it starts.
    pub as_clip_is_written: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The free space every disk says it has.
    pub free: AtomicU64,
    /// A writer that waits to be called off.
    pub slow_writer: AtomicBool,
    /// Whether the writer says voices went into its clips.
    pub voices_in_clip: AtomicBool,
    /// Clips begun, and clips the writer was told to stop.
    pub writes: AtomicUsize,
    pub called_off: AtomicUsize,
    /// Run once, as the engine is next switched on or off and before it takes it.
    pub as_recording_is_set: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The inode of the last clip written.
    pub clip_inode: AtomicU64,
    /// Where the last clip written was asked to start.
    pub clip_start: AtomicU64,
    /// What the last clip written was asked for.
    pub clip_asked: Mutex<Option<(ClipSound, std::collections::HashMap<String, f32>)>>,
    /// Clips are written by the real writer.
    pub real_writer: AtomicBool,
    /// Run once, as the voices are next switched and before it is taken.
    pub as_voices_are_set: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The threads that switched voices.
    pub switched_on_threads: Mutex<Vec<ThreadId>>,
    /// Run once, inside the next look at what a recording's files hold.
    pub as_looked: Hook,
    /// Run once, as the next hold on a recording's files is let go of.
    pub as_held_drops: Hook,
}

impl Fake {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            folder: Folder::new(),
            state: Mutex::default(),
            snapshots: AtomicUsize::new(0),
            looks: AtomicUsize::new(0),
            dropped: Arc::default(),
            left_out: Arc::default(),
            ending: AtomicBool::new(false),
            forgotten_writes: AtomicUsize::new(0),
            as_clip_is_written: Mutex::default(),
            free: AtomicU64::new(u64::MAX),
            slow_writer: AtomicBool::new(false),
            voices_in_clip: AtomicBool::new(false),
            writes: AtomicUsize::new(0),
            called_off: AtomicUsize::new(0),
            clip_inode: AtomicU64::new(0),
            clip_start: AtomicU64::new(0),
            clip_asked: Mutex::default(),
            real_writer: AtomicBool::new(false),
            as_voices_are_set: Mutex::default(),
            switched_on_threads: Mutex::default(),
            as_recording_is_set: Mutex::default(),
            as_looked: Hook::default(),
            as_held_drops: Hook::default(),
        })
    }

    /// Whether the engine is switched on.
    pub fn recording_on(&self) -> bool {
        lock(&self.state).options
    }

    pub fn voices_asked(&self) -> Vec<bool> {
        lock(&self.state).voices.clone()
    }

    pub fn set_volumes(&self, volumes: &[(&str, u32)]) {
        lock(&self.state).volumes = volumes
            .iter()
            .map(|(person, percent)| ((*person).to_owned(), *percent))
            .collect();
    }

    /// Sound on `track` of the running share, `seconds` long.
    pub fn push_sound(&self, track: Track, seconds: u64) {
        let state = lock(&self.state);
        let running = state.running.as_ref().expect("a share");
        for n in 0..seconds * 50 {
            // An Opus packet of 20 ms of silence.
            running
                .recorder
                .push_audio(n * 20_000, track.clone(), 48_000, 1, &[0xf8, 0xff, 0xfe]);
        }
        drop(running.recorder.snapshot());
    }

    /// `person` says no: they are left out and what is stored of them goes.
    pub fn refuse(&self, person: &str) {
        lock(&self.left_out).insert(person.to_owned());
        for recorder in self.recorders() {
            recorder.forget(person);
        }
    }

    /// Someone who never allowed it.
    pub fn leave_out(&self, person: &str) {
        lock(&self.left_out).insert(person.to_owned());
    }

    fn recorders(&self) -> Vec<Arc<Recorder>> {
        let recorders = &lock(&self.state).recorders;
        recorders.iter().filter_map(Weak::upgrade).collect()
    }

    /// Sound on `track` of the running share, `seconds` long from the second `from`.
    pub fn push_sound_from(&self, track: Track, from: u64, seconds: u64) {
        let state = lock(&self.state);
        let running = state.running.as_ref().expect("a share");
        for n in from * 50..(from + seconds) * 50 {
            running
                .recorder
                .push_audio(n * 20_000, track.clone(), 48_000, 1, &[0xf8, 0xff, 0xfe]);
        }
        drop(running.recorder.snapshot());
    }

    /// A share starts and records `seconds`. Its recording's id.
    pub fn share(&self, seconds: u64) -> u64 {
        self.share_of(seconds, |recorder, seconds| {
            push(recorder, 0..=*seconds.end())
        })
    }

    /// [`Self::share`] with pictures a decoder can open.
    #[cfg(feature = "player")]
    pub fn share_decodable(&self, seconds: u64) -> u64 {
        self.share_of(seconds, |recorder, seconds| {
            push(recorder, 0..=0);
            let frames = crate::replay_overview::tests::h264();
            for (second, (key, data)) in seconds.zip(frames.iter().cycle()) {
                recorder.push_video(second * 1_000_000, 160, 90, *key, data);
            }
            drop(recorder.snapshot());
        })
    }

    fn share_of(
        &self,
        seconds: u64,
        pictures: fn(&Recorder, std::ops::RangeInclusive<u64>),
    ) -> u64 {
        self.end_share();
        let recorder = empty(&self.folder.0.join("engine"));
        if let Some(limits) = lock(&self.state).limits.clone() {
            recorder.set_keep(limits.keep, limits.max_total_bytes);
        }
        pictures(&recorder, 1..=seconds);
        let mut state = lock(&self.state);
        state.recorders.push(Arc::downgrade(&recorder));
        state.last_id += 1;
        let id = state.last_id;
        state.full = false;
        state.failed = false;
        state.running = Some(Running {
            id,
            recorder,
            keeps: Vec::new(),
        });
        id
    }

    /// A share whose picture starts `first` seconds into its recording and lasts to `last`.
    pub fn share_from(&self, first: u64, last: u64) -> u64 {
        self.share_of(last - first, |recorder, _| {
            // Its own pictures are pushed by `record_until`.
            let _ = recorder;
        });
        self.record_until(first, last);
        lock(&self.state).last_id
    }

    /// The running share records on, to `seconds` from its start.
    pub fn record_until(&self, from: u64, seconds: u64) {
        let state = lock(&self.state);
        let running = state.running.as_ref().expect("a share");
        push(&running.recorder, from..=seconds);
    }

    /// What the engine was last told to keep.
    pub fn limits(&self) -> Option<Limits> {
        lock(&self.state).limits.clone()
    }

    /// The running share's picture, in whole seconds.
    pub fn recorded_seconds(&self) -> u64 {
        let state = lock(&self.state);
        let running = state.running.as_ref().expect("a share");
        let (first, last) = running.recorder.video_span().expect("pictures");
        (last - first) / 1_000_000
    }

    /// The running recording's disk is full.
    pub fn fill_disk(&self) {
        lock(&self.state).full = true;
    }

    /// The running recording stops on an error; its share goes on.
    pub fn fail(&self) {
        lock(&self.state).failed = true;
    }

    /// The voice files on the disk.
    pub fn voice_files(&self) -> usize {
        fn under(folder: &Path) -> usize {
            std::fs::read_dir(folder).map_or(0, |entries| {
                let of_one = |entry: std::fs::DirEntry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if entry.path().is_dir() {
                        under(&entry.path())
                    } else {
                        usize::from(name.starts_with("m-") || name.starts_with("p-"))
                    }
                };
                entries.flatten().map(of_one).sum()
            })
        }
        under(&self.folder.0)
    }

    /// The share ends: who keeps the recording gets its files.
    pub fn end_share(&self) {
        let Some(running) = lock(&self.state).running.take() else {
            return;
        };
        for keep in running.keeps.iter().filter_map(Weak::upgrade) {
            let volumes = lock(&self.state).volumes.clone();
            *lock(&keep) = self.taken(&running, volumes);
        }
        running.recorder.stop();
    }

    fn taken(
        &self,
        running: &Running,
        volumes: std::collections::HashMap<String, u32>,
    ) -> Option<Taken> {
        Some(Taken {
            recording: running.id,
            snapshot: Arc::new(running.recorder.snapshot()?),
            held: Box::new(FakeHeld {
                looked: self.as_looked.clone(),
                _note: DropNote(self.dropped.clone(), self.as_held_drops.clone()),
                _recorder: running.recorder.clone(),
                snapshot: Arc::new(running.recorder.snapshot()?),
                left_out: self.left_out.clone(),
            }),
            volumes,
        })
    }
}

struct FakeKept(Arc<Mutex<Option<Taken>>>);

impl Kept for FakeKept {
    fn take(&self, _wait: Duration) -> Option<Taken> {
        lock(&self.0).take()
    }
}

impl Recordings for Fake {
    fn record(&self, options: Option<ReplayOptions>) {
        let first = lock(&self.as_recording_is_set).take();
        if let Some(run) = first {
            run();
        }
        let on = options.is_some();
        {
            let mut state = lock(&self.state);
            state.options = on;
            if let Some(options) = options {
                state.limits = Some(options.limits);
            }
        }
        if !on {
            self.end_share();
        }
    }

    fn set_voices(&self, on: bool) {
        let first = lock(&self.as_voices_are_set).take();
        if let Some(run) = first {
            run();
        }
        lock(&self.switched_on_threads).push(std::thread::current().id());
        lock(&self.state).voices.push(on);
        // As the engine does: switched off, what was recorded of them goes.
        if !on {
            for recorder in self.recorders() {
                recorder.forget_mic();
                recorder.forget_everyone();
            }
        }
    }

    fn set_limits(&self, limits: Limits) {
        let mut state = lock(&self.state);
        if let Some(running) = &state.running {
            running
                .recorder
                .set_keep(limits.keep, limits.max_total_bytes);
        }
        state.limits = Some(limits);
    }

    fn status(&self) -> ReplayStatus {
        self.looks.fetch_add(1, Ordering::SeqCst);
        let state = lock(&self.state);
        let running = state.running.as_ref();
        ReplayStatus {
            state: match running {
                Some(_) if state.failed => ReplayState::Failed("a write failed".into()),
                Some(_) if state.full => ReplayState::DiskFull,
                Some(_) => ReplayState::Recording,
                None => ReplayState::Stopped,
            },
            recording: state.last_id,
            video_us: running.and_then(|running| running.recorder.video_span()),
            ending: self.ending.load(Ordering::SeqCst),
            ..ReplayStatus::default()
        }
    }

    fn snapshot(&self) -> Option<Taken> {
        let state = lock(&self.state);
        let taken = self.taken(state.running.as_ref()?, state.volumes.clone())?;
        self.snapshots.fetch_add(1, Ordering::SeqCst);
        Some(taken)
    }

    fn keep(&self, recording: u64) -> Option<Box<dyn Kept>> {
        let mut state = lock(&self.state);
        let running = state.running.as_mut().filter(|r| r.id == recording)?;
        let slot = Arc::new(Mutex::new(None));
        running.keeps.push(Arc::downgrade(&slot));
        Some(Box::new(FakeKept(slot)))
    }

    fn write_clip(
        &self,
        snapshot: &Snapshot,
        options: &ClipOptions,
        path: &Path,
        cancel: &AtomicBool,
    ) -> Result<bool, ClipError> {
        if self
            .forgotten_writes
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            self.writes.fetch_add(1, Ordering::SeqCst);
            return Err(ClipError::Forgotten);
        }
        if self.real_writer.load(Ordering::SeqCst) {
            let first = lock(&self.as_clip_is_written).take();
            if let Some(run) = first {
                run();
            }
            let clip = semaphore_replay::write_clip(snapshot, options, path, cancel)?;
            self.writes.fetch_add(1, Ordering::SeqCst);
            return Ok(clip.has_voices);
        }
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.clip_start.store(options.start_us, Ordering::SeqCst);
        *lock(&self.clip_asked) = Some((options.sound, options.volumes.clone()));
        if self.slow_writer.load(Ordering::SeqCst) {
            let deadline = Instant::now() + LIMIT;
            while !cancel.load(Ordering::SeqCst) {
                if Instant::now() > deadline {
                    // Never called off: the clip is finished, as a real writer would.
                    std::fs::write(path, b"clip")?;
                    return Ok(self.voices_in_clip.load(Ordering::SeqCst));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            self.called_off.fetch_add(1, Ordering::SeqCst);
            return Err(ClipError::Cancelled);
        }
        std::fs::write(path, b"clip")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            self.clip_inode
                .store(std::fs::metadata(path)?.ino(), Ordering::SeqCst);
        }
        Ok(self.voices_in_clip.load(Ordering::SeqCst))
    }

    fn free_bytes(&self, _: &Path) -> std::io::Result<u64> {
        Ok(self.free.load(Ordering::SeqCst))
    }
}

//! Replays recorded on this computer: the switch, what the media engine records, and the clips
//! made from it. Behind [`SWITCH_ENV`]; off, none of this exists and the server records replays.
//!
//! - **Recording** is the engine's: it starts and ends with the screen share, and each has its
//!   own id. A task here switches it off in a channel where this user may not capture, and tells
//!   core what it does (`Core::set_local_replay`), which the voice bar and the dialog follow. It
//!   looks every half second during a call or with a dialog open, else it waits to be woken
//!   ([`LocalReplays::wake`]).
//! - **The capture dialog** holds a [`Watch`], which stays with the first recording it sees,
//!   also when another share starts. The watch knows that recording's length; its files are held
//!   only when the preview or a capture asks for them ([`Source::files`]), or as its end leaves
//!   them. Dropping the watch lets everything go, off the thread that dropped it.
//! - **Files**: recordings under `<cache>/replay`, clips on their way to the user's folder under
//!   `<cache>/replay-clips/<process>`. What a killed app left in either is deleted at the next
//!   start, with the switch on or off ([`sweep_left`]).
//! - **Voices** follow the setting "Record voices too": our own mic and the other people in the
//!   engine, and core's `set_keeps_voices` for the servers whose calls' voices are held (a
//!   running recording, or files a dialog or a writer still holds). Core says who may be
//!   recorded and hands the engine that list itself. A server's core is told before the engine
//!   records and only after it has deleted, also for a recording that is still being closed. A
//!   written clip is no longer held.
//! - **What goes in a clip** is the capture dialog's choice ([`LocalReplays::clip_sound`]): the
//!   preview, the loudness line and the clip follow it.
//!
//! Everything that waits for the disk runs off the UI thread.

use crate::runtime::Activity;
use crate::settings::VoiceSettings;
use semaphore_core::Core;
use semaphore_core::model::{
    LOCAL_REPLAY_DEFAULT_MINUTES, LocalReplayStatus, REPLAY_TRIM_MIN_MS, ShareVideoFormat,
    VoiceStatus, local_replay_disk_cap, local_replay_free_to_start, local_replay_minutes,
};
use semaphore_media_livekit::publish::{
    ShareResolution, bounds, normalize_fps, screen_share_bitrate,
};
use semaphore_media_livekit::{
    LiveKitEngine, ReplayKeep, ReplayOptions, ReplayRecorded, ReplaySnapshot, ReplayState,
    ReplayStatus,
};
use semaphore_replay::{
    ClipError, ClipOptions, ClipSound, DiskSpace as _, Limits, OsDiskSpace, Preview, Snapshot,
    Track, sweep, write_clip,
};
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError, Weak};
use std::time::Duration;
use tokio::runtime::Handle;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

/// `SEMAPHORE_LOCAL_REPLAYS=1` records replays on this computer. Off by default.
pub const SWITCH_ENV: &str = "SEMAPHORE_LOCAL_REPLAYS";

/// Whether the switch is on, read once.
pub fn switched_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var(SWITCH_ENV).is_ok_and(|value| value == "1"))
}

/// What the share's sound takes in a recording (`semaphore-media-livekit`'s replay encoder).
const SHARE_SOUND_BPS: u64 = 128_000;
/// How often the recording is looked at.
const EVERY: Duration = Duration::from_millis(500);
/// How long a capture waits for the end of a recording to be written.
const END_WAIT: Duration = Duration::from_secs(10);
const MICROS: u64 = 1_000_000;
/// How often a clip is written again because a voice was deleted meanwhile.
const FORGOTTEN_RETRIES: u32 = 3;
/// The folders in the cache folder.
const RECORDINGS: &str = "replay";
const CLIPS: &str = "replay-clips";
/// In a process's clips folder: held while it runs.
const CLIPS_LOCK: &str = "lock";
/// A preview's id, as the player is given it: `local-<n>`.
const PREVIEW_PREFIX: &str = "local-";
/// What a clip holds until something is switched off: all recorded sound.
pub(crate) const ALL_SOUND: ClipSound = ClipSound {
    system: true,
    mic: true,
    others: true,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What this computer's settings say about recordings.
#[derive(Clone, Copy)]
struct Quality {
    minutes: u32,
    resolution: ShareResolution,
    fps: u32,
    audio: bool,
}

impl Default for Quality {
    fn default() -> Self {
        Self {
            minutes: LOCAL_REPLAY_DEFAULT_MINUTES,
            resolution: ShareResolution::default(),
            fps: 30,
            audio: true,
        }
    }
}

/// A recording's files as the engine gave them.
pub struct Taken {
    /// Which recording ([`ReplayStatus::recording`]).
    pub recording: u64,
    pub snapshot: Arc<Snapshot>,
    /// What the engine wants held with them: its recorder, through which a voice can still be
    /// deleted from these files.
    pub held: Box<dyn Holds>,
    /// The volume each recorded person was played at when this was taken, in percent.
    pub volumes: HashMap<String, u32>,
}

impl From<ReplaySnapshot> for Taken {
    fn from(taken: ReplaySnapshot) -> Self {
        Self {
            recording: taken.recording,
            snapshot: taken.files.clone(),
            volumes: taken.volumes.clone(),
            held: Box::new(taken),
        }
    }
}

/// What the engine holds with a recording's files.
pub trait Holds: Send + Sync {
    /// Whose sound the range holds and who is left out, as things are now. Reads the disk.
    fn recorded(&self, start_us: u64, end_us: u64) -> ReplayRecorded;
}

impl Holds for ReplaySnapshot {
    fn recorded(&self, start_us: u64, end_us: u64) -> ReplayRecorded {
        ReplaySnapshot::recorded(self, start_us, end_us)
    }
}

/// A recording's files as its end will leave them.
pub trait Kept: Send + Sync {
    /// The files, once, `wait` at most after asking.
    fn take(&self, wait: Duration) -> Option<Taken>;
}

impl Kept for ReplayKeep {
    fn take(&self, wait: Duration) -> Option<Taken> {
        ReplayKeep::take(self, wait).map(Taken::from)
    }
}

/// What is asked of the media engine and the disk: the engine's own in the app, a fake in tests.
pub trait Recordings: Send + Sync {
    fn record(&self, options: Option<ReplayOptions>);
    fn set_voices(&self, on: bool);
    /// Changes how much is kept, also by the recording that runs.
    fn set_limits(&self, limits: Limits);
    fn status(&self) -> ReplayStatus;
    /// The running recording's files as they are now. Waits for the disk.
    fn snapshot(&self) -> Option<Taken>;
    fn keep(&self, recording: u64) -> Option<Box<dyn Kept>>;

    fn write_clip(
        &self,
        snapshot: &Snapshot,
        options: &ClipOptions,
        path: &Path,
        cancel: &AtomicBool,
    ) -> Result<bool, ClipError> {
        // Whether anyone's voice went in (the own microphone too), as the writer found it.
        write_clip(snapshot, options, path, cancel).map(|clip| clip.has_voices)
    }

    fn free_bytes(&self, path: &Path) -> std::io::Result<u64> {
        OsDiskSpace.free_bytes(path)
    }
}

impl Recordings for LiveKitEngine {
    fn record(&self, options: Option<ReplayOptions>) {
        self.set_replay_recording(options);
    }

    fn set_voices(&self, on: bool) {
        self.set_replay_mic(on);
        self.set_replay_others(on);
    }

    fn set_limits(&self, limits: Limits) {
        self.set_replay_limits(limits);
    }

    fn status(&self) -> ReplayStatus {
        self.replay_status()
    }

    fn snapshot(&self) -> Option<Taken> {
        self.replay_snapshot().map(Taken::from)
    }

    fn keep(&self, recording: u64) -> Option<Box<dyn Kept>> {
        let keep = self.replay_keep(recording)?;
        Some(Box::new(keep))
    }
}

/// A recording's files, held. The last holder to let go deletes what nothing else needs, on a
/// blocking thread of the runtime: never on the UI's.
pub struct Files {
    taken: Option<Taken>,
    snapshot: Arc<Snapshot>,
    /// Per person, 1 as recorded: what they were played at when these were taken.
    volumes: HashMap<String, f32>,
    drop_on: Handle,
    holding: Arc<Holding>,
}

impl Files {
    #[cfg(feature = "player")]
    pub(crate) fn volumes(&self) -> &HashMap<String, f32> {
        &self.volumes
    }

    /// [`clip_options`] with `sound`, each person at the volume they were played at.
    fn clip_options(&self, part: Part, newest: u64, sound: ClipSound) -> ClipOptions {
        ClipOptions {
            sound,
            volumes: self.volumes.clone(),
            ..clip_options(part, newest)
        }
    }

    pub fn snapshot(&self) -> &Arc<Snapshot> {
        &self.snapshot
    }

    /// Whose sound a clip of `part` would hold, and who is left out, as things are now. Reads
    /// the disk: not for a UI thread.
    pub fn recorded(&self, part: Part) -> ReplayRecorded {
        let Some((first, newest)) = self.video() else {
            return ReplayRecorded::default();
        };
        let range = clip_options(part, newest);
        // A clip starts no earlier than the first picture, whatever is asked
        // (`ClipInfo::start_us`): what was heard before that isn't in it.
        self.held_recorded(range.start_us.max(first), range.end_us)
    }

    /// [`Self::recorded`] over everything these files hold.
    pub fn recorded_at_all(&self) -> ReplayRecorded {
        self.held_recorded(0, u64::MAX)
    }

    fn held_recorded(&self, start_us: u64, end_us: u64) -> ReplayRecorded {
        self.taken
            .as_ref()
            .map(|taken| taken.held.recorded(start_us, end_us))
            .unwrap_or_default()
    }

    /// The first and last picture's times.
    fn video(&self) -> Option<(u64, u64)> {
        span(&self.snapshot, &Track::Video)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        if let Some(taken) = self.taken.take() {
            // The other handle first, so the blocking thread holds the last one.
            self.snapshot = taken.snapshot.clone();
            let holding = self.holding.clone();
            self.drop_on.spawn_blocking(move || {
                drop(taken);
                // Only now is nothing held: what is told of it comes after.
                drop(holding);
            });
        }
    }
}

/// The recording as a capture dialog sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    /// Which recording: it is the same for as long as the dialog is open.
    pub recording: u64,
    /// Whole seconds of picture, at most the length kept.
    pub seconds: u32,
    /// It is over: nothing more comes.
    pub ended: bool,
}

/// One recording a dialog holds on to.
struct Hold {
    recording: u64,
    keep: Box<dyn Kept>,
    /// Its files as its end left them, once taken.
    ended: Mutex<Option<Arc<Files>>>,
    /// Last, so it is let go of after the rest.
    _holding: Arc<Holding>,
}

/// Says that a recording's files are still wanted, until dropped.
struct Holding {
    recording: u64,
    wake: Arc<tokio::sync::Notify>,
}

impl Drop for Holding {
    fn drop(&mut self) {
        self.wake.notify_one();
    }
}

/// Whose voices are recorded or held, for the notice.
#[derive(Default)]
struct Voices {
    /// The setting. Off until the settings have been applied.
    wanted: bool,
    /// The engine may hold voices: from before it is told to record them until it has deleted
    /// them.
    on: bool,
    /// The recordings made with voices on.
    recordings: Vec<Voiced>,
    /// What holds recordings' files.
    held: Vec<Weak<Holding>>,
    /// What each core was last told.
    #[cfg(test)]
    told: Vec<(Weak<Core>, bool)>,
}

/// A recording made with voices on.
struct Voiced {
    recording: u64,
    /// The server whose call it was.
    core: Weak<Core>,
    /// That call's room.
    room: String,
    /// That server took the word that voices are kept, so others could be recorded.
    accepted: bool,
}

/// A preview of a recording's files, registered for the player.
#[derive(Clone)]
pub struct TrimSnapshot {
    /// What the player is given.
    pub id: String,
    pub files: Arc<Files>,
    /// Where the preview's second 0 is on the recording's clock.
    pub start_us: u64,
    /// Its length in whole seconds.
    pub seconds: u32,
}

/// Which part of a snapshot a clip is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The last this many seconds.
    Last { seconds: u32 },
    /// A trim set on a [`TrimSnapshot`]: its `start_us`, the handles and its length.
    Trim {
        start_us: u64,
        start_ms: u32,
        end_ms: u32,
        length_seconds: u32,
    },
}

/// A clip in the clips folder, deleted when dropped.
pub struct ClipFile {
    path: PathBuf,
    /// Anyone's voice is in it, the own microphone included.
    has_voices: bool,
}

impl ClipFile {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn has_voices(&self) -> bool {
        self.has_voices
    }

    /// The file is someone else's to delete from here on.
    pub fn hand_over(mut self) -> PathBuf {
        std::mem::take(&mut self.path)
    }
}

impl Drop for ClipFile {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

struct Watching {
    /// The watch this is for; another one's drop is nothing to it.
    number: u64,
    /// The recording it is of, from the first one seen.
    bound: Option<Bound>,
    changed: async_channel::Sender<()>,
}

impl Watching {
    /// Lets go of the recording's files on `drop_on`, since that waits for the disk. The
    /// follower's channel closes here, on the thread it listens on.
    fn end(self, drop_on: &Handle) {
        let bound = self.bound;
        drop_on.spawn_blocking(move || drop(bound));
    }
}

struct Bound {
    hold: Arc<Hold>,
    seconds: u32,
    ended: bool,
}

/// The preview's id and files, and the minutes it covers.
type PreviewMade = (String, Weak<Files>, u32);

/// A preview as the player reads it: its files are held until it lets go of them.
pub struct HeldPreview {
    preview: Preview,
    _files: Arc<Files>,
}

impl std::ops::Deref for HeldPreview {
    type Target = Preview;

    fn deref(&self) -> &Preview {
        &self.preview
    }
}

impl std::io::Read for HeldPreview {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.preview.read(buffer)
    }
}

impl std::io::Seek for HeldPreview {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.preview.seek(to)
    }
}

pub struct LocalReplays {
    engine: Arc<dyn Recordings>,
    /// Every server's core: the one holding the call is told of the recording.
    cores: Mutex<Vec<Weak<Core>>>,
    recordings: PathBuf,
    /// This process's own folder of clips.
    clips: PathBuf,
    cache: PathBuf,
    drop_on: Handle,
    activity: Arc<Activity>,
    watching: Mutex<Option<Watching>>,
    /// The preview last made: the player opens it by id while its dialog holds the files. With
    /// the minutes it covers.
    preview: Mutex<Option<PreviewMade>>,
    voices: Mutex<Voices>,
    /// One change of the engine's voice switches at a time.
    switching: Mutex<()>,
    /// What of the sound goes in a clip and its preview, as last chosen in the capture dialog.
    sound: Mutex<ClipSound>,
    /// How long a recording keeps, in minutes, and the share quality that is set. Held while the
    /// engine is told the length, so that an older one can't arrive after a newer one.
    quality: Mutex<Quality>,
    wake: Arc<tokio::sync::Notify>,
    next: AtomicU64,
    closed: AtomicBool,
    /// The lock on the clips folder, held from the first clip on.
    clips_lock: Mutex<Option<File>>,
}

/// A capture dialog's hold on the recording. Dropped with the dialog.
pub struct Watch {
    replays: Arc<LocalReplays>,
    number: u64,
}

impl Watch {
    fn bound<T>(&self, read: impl FnOnce(&Bound) -> T) -> Option<T> {
        lock(&self.replays.watching)
            .as_ref()
            .filter(|watching| watching.number == self.number)
            .and_then(|watching| watching.bound.as_ref())
            .map(read)
    }

    /// The recording as it was last seen, if anything was recorded.
    pub fn held(&self) -> Option<Held> {
        self.bound(|bound| Held {
            recording: bound.hold.recording,
            seconds: bound.seconds,
            ended: bound.ended,
        })
    }

    /// Where the held recording's files come from, for a thread that may wait for them.
    pub fn source(&self) -> Option<Source> {
        let hold = self.bound(|bound| bound.hold.clone())?;
        Some(Source {
            replays: self.replays.clone(),
            hold,
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let gone = {
            let mut watching = lock(&self.replays.watching);
            watching.take_if(|watching| watching.number == self.number)
        };
        if let Some(gone) = gone {
            gone.end(&self.replays.drop_on);
        }
    }
}

/// One recording's files, to be taken when the preview or a capture needs them.
pub struct Source {
    replays: Arc<LocalReplays>,
    hold: Arc<Hold>,
}

impl Source {
    /// The recording's files as they are now, or as its end left them. Waits for the disk: not
    /// for a UI thread.
    pub fn files(&self) -> Option<Arc<Files>> {
        match self.replays.engine.snapshot() {
            Some(taken) if taken.recording == self.hold.recording => {
                Some(self.replays.files(taken))
            }
            _ => {
                let mut ended = lock(&self.hold.ended);
                if ended.is_none() {
                    *ended = self
                        .hold
                        .keep
                        .take(END_WAIT)
                        .map(|taken| self.replays.files(taken));
                }
                ended.clone()
            }
        }
    }
}

/// When a track's records begin and end.
fn span(snapshot: &Snapshot, track: &Track) -> Option<(u64, u64)> {
    let files = snapshot.files(track);
    Some((files.first()?.first, files.last()?.last))
}

/// Whole seconds between the two times, at most `minutes` of them.
fn seconds_of(first: u64, last: u64, minutes: u32) -> u32 {
    (last.saturating_sub(first) / MICROS).min(u64::from(minutes) * 60) as u32
}

/// How much a recording that keeps `minutes` takes.
fn limits(minutes: u32) -> Limits {
    Limits {
        keep: Duration::from_secs(u64::from(minutes) * 60),
        max_total_bytes: local_replay_disk_cap(minutes),
        min_free_to_start: local_replay_free_to_start(minutes),
        ..Limits::default()
    }
}

/// What a share at `width` x `height` and `fps` records, in bits a second.
pub(crate) fn share_bits(width: u32, height: u32, fps: u32, audio: bool) -> u64 {
    screen_share_bitrate(width, height, fps) + if audio { SHARE_SOUND_BPS } else { 0 }
}

/// [`share_bits`] for a quality from Settings; `None` for the source's own size, which isn't
/// known before it is shared.
pub fn quality_bits(resolution: ShareResolution, fps: u32, audio: bool) -> Option<u64> {
    let (width, height) = bounds(resolution)?;
    Some(share_bits(width, height, normalize_fps(fps), audio))
}

/// The range a part asks for, on the recording's clock. `newest` is the last picture's time.
pub fn clip_options(part: Part, newest: u64) -> ClipOptions {
    let (start_us, end_us) = match part {
        Part::Last { seconds } => (newest.saturating_sub(u64::from(seconds) * MICROS), u64::MAX),
        Part::Trim {
            start_us,
            start_ms,
            end_ms,
            length_seconds,
        } => (
            start_us + u64::from(start_ms) * 1_000,
            // The handle at the end takes the last part of a second too.
            if u64::from(end_ms) >= u64::from(length_seconds) * 1_000 {
                u64::MAX
            } else {
                let end_ms = end_ms.max(start_ms.saturating_add(REPLAY_TRIM_MIN_MS));
                start_us + u64::from(end_ms) * 1_000
            },
        ),
    };
    ClipOptions {
        start_us,
        end_us,
        sound: ALL_SOUND,
        ..ClipOptions::default()
    }
}

/// The core that holds the call. While it moves to another server both have a room: the one
/// still connected holds it. With one server it is told of the recording in a call or not.
fn call_of(cores: &[Arc<Core>]) -> Option<&Arc<Core>> {
    let rooms = || cores.iter().filter(|core| core.voice().room.is_some());
    rooms()
        .find(|core| {
            matches!(
                core.voice().status,
                VoiceStatus::Connected | VoiceStatus::Reconnecting
            )
        })
        .or_else(|| rooms().next())
        .or_else(|| cores.first().filter(|_| cores.len() == 1))
}

/// Deletes the clips folders of processes that are gone: theirs are the ones nobody locks.
fn sweep_left_clips(folder: &Path) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries.flatten() {
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.bytes().all(|byte| byte.is_ascii_digit()))
            && entry.file_type().is_ok_and(|kind| kind.is_dir());
        // The lock goes again before the folder does: Windows deletes no open file.
        let left = ours && lock_clips(&entry.path()).is_ok_and(|lock| lock.is_some());
        if left {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}

/// The lock on a clips folder, `None` while another holds it.
fn lock_clips(folder: &Path) -> std::io::Result<Option<File>> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(CLIPS_LOCK))?;
    Ok(file.try_lock().is_ok().then_some(file))
}

/// Deletes what a killed app left of recordings and clips in the cache folder. Waits for the
/// disk. Does nothing where there is no such folder.
pub fn sweep_left(cache: &Path) {
    if cache.as_os_str().is_empty() {
        return;
    }
    let recordings = cache.join(RECORDINGS);
    if recordings.is_dir()
        && let Err(error) = sweep(&recordings)
    {
        log::warn!("replay: sweeping old recordings: {}", error.kind());
    }
    if let Err(error) = sweep_left_clips(&cache.join(CLIPS)) {
        log::warn!("replay: sweeping old clips: {}", error.kind());
    }
}

/// Why a clip wasn't made.
#[derive(Debug)]
pub enum ClipFailure {
    /// Too little free space for it.
    LowDisk,
    Other(String),
}

impl From<ClipError> for ClipFailure {
    fn from(error: ClipError) -> Self {
        use std::io::ErrorKind;
        match error {
            ClipError::Io(error)
                if matches!(
                    error.kind(),
                    ErrorKind::StorageFull | ErrorKind::QuotaExceeded
                ) =>
            {
                Self::LowDisk
            }
            error => Self::Other(error.to_string()),
        }
    }
}

impl LocalReplays {
    pub fn new(
        engine: Arc<dyn Recordings>,
        cache: &Path,
        drop_on: Handle,
        activity: Arc<Activity>,
    ) -> Arc<Self> {
        Arc::new(Self {
            engine,
            cores: Mutex::default(),
            recordings: cache.join(RECORDINGS),
            clips: cache.join(CLIPS).join(std::process::id().to_string()),
            cache: cache.to_owned(),
            drop_on,
            activity,
            watching: Mutex::default(),
            preview: Mutex::default(),
            voices: Mutex::default(),
            switching: Mutex::default(),
            sound: Mutex::new(ALL_SOUND),
            quality: Mutex::default(),
            wake: Arc::default(),
            next: AtomicU64::new(1),
            closed: AtomicBool::new(false),
            clips_lock: Mutex::default(),
        })
    }

    /// Switches the engine's recording on, with the length as it is now, or off.
    fn record(&self, on: bool) {
        let quality = lock(&self.quality);
        self.engine.record(on.then(|| ReplayOptions {
            folder: self.recordings.clone(),
            limits: limits(quality.minutes),
        }));
    }

    /// How long a recording keeps, in minutes.
    pub fn minutes(&self) -> u32 {
        lock(&self.quality).minutes
    }

    /// The voice settings as they are now: the length takes hold at once, also in the recording
    /// that runs and in an open capture dialog. Voices are switched off the calling thread:
    /// switching them off waits for the disk.
    pub fn apply_settings(self: &Arc<Self>, voice: &VoiceSettings) {
        let changed = {
            let mut voices = lock(&self.voices);
            std::mem::replace(&mut voices.wanted, voice.record_voices) != voice.record_voices
        };
        *lock(&self.sound) = ClipSound {
            system: voice.clip_system_audio,
            mic: voice.clip_microphone,
            others: voice.clip_voices,
        };
        if changed {
            let replays = self.clone();
            self.drop_on.spawn_blocking(move || replays.switch_voices());
        }
        let now = Quality {
            minutes: local_replay_minutes(u64::from(voice.replay_minutes)),
            resolution: voice.screen_share.resolution.resolution(),
            fps: voice.screen_share.fps,
            audio: voice.screen_share.audio,
        };
        {
            let mut quality = lock(&self.quality);
            let before = std::mem::replace(&mut *quality, now);
            if before.minutes == now.minutes {
                return;
            }
            self.engine.set_limits(limits(now.minutes));
        }
        if let Some(watching) = lock(&self.watching).as_ref() {
            let _ = watching.changed.try_send(());
        }
        self.wake();
    }

    /// What of the recorded sound goes in a clip.
    pub fn clip_sound(&self) -> ClipSound {
        *lock(&self.sound)
    }

    pub fn set_clip_sound(&self, sound: ClipSound) {
        *lock(&self.sound) = sound;
    }

    /// The setting "Record voices too", as last applied.
    pub fn voices_wanted(&self) -> bool {
        lock(&self.voices).wanted
    }

    /// Whether `recording` was made with voices on and none have been switched off since.
    pub fn voices_recorded(&self, recording: u64) -> bool {
        let voices = lock(&self.voices);
        voices.recordings.iter().any(|v| v.recording == recording)
    }

    /// Whether others could be recorded in `recording`: its server took the word that voices
    /// are kept.
    pub fn voices_accepted(&self, recording: u64) -> bool {
        let voices = lock(&self.voices);
        voices
            .recordings
            .iter()
            .any(|v| v.recording == recording && v.accepted)
    }

    /// What a minute of the share takes, in bits a second: of the share that is running
    /// (`sharing`), else of the quality set. `None` when neither says its size.
    pub fn share_bits(&self, sharing: Option<ShareVideoFormat>) -> Option<u64> {
        let quality = *lock(&self.quality);
        match sharing {
            Some(format) => Some(share_bits(
                format.width,
                format.height,
                format.fps,
                quality.audio,
            )),
            None => quality_bits(quality.resolution, quality.fps, quality.audio),
        }
    }

    fn files(&self, taken: Taken) -> Arc<Files> {
        Arc::new(Files {
            snapshot: taken.snapshot.clone(),
            volumes: taken
                .volumes
                .iter()
                .map(|(person, percent)| (person.clone(), *percent as f32 / 100.0))
                .collect(),
            holding: self.hold_voices(taken.recording),
            taken: Some(taken),
            drop_on: self.drop_on.clone(),
        })
    }

    fn hold_voices(&self, recording: u64) -> Arc<Holding> {
        let holding = Arc::new(Holding {
            recording,
            wake: self.wake.clone(),
        });
        lock(&self.voices).held.push(Arc::downgrade(&holding));
        holding
    }

    fn live_cores(&self) -> Vec<Arc<Core>> {
        lock(&self.cores).iter().filter_map(Weak::upgrade).collect()
    }

    /// Brings the engine to the setting. Waits for the disk when switching off.
    fn switch_voices(&self) {
        let _one = lock(&self.switching);
        let wanted = lock(&self.voices).wanted;
        if wanted == lock(&self.voices).on || self.closed.load(Ordering::Relaxed) {
            return;
        }
        let cores = self.live_cores();
        if wanted {
            // The servers are told before the engine records anything.
            lock(&self.voices).on = true;
            let now = self.engine.status();
            self.tell_voices(&cores, call_of(&cores), &now);
            self.engine.set_voices(true);
        } else {
            self.engine.set_voices(false);
            {
                let mut voices = lock(&self.voices);
                voices.on = false;
                voices.recordings.clear();
            }
            // And after it has deleted them.
            let now = self.engine.status();
            self.tell_voices(&cores, call_of(&cores), &now);
        }
        self.wake();
    }

    /// Tells each server's core whether voices of its calls are recorded or held: the notice
    /// others see. `call`: the core that holds the call, whose recording the running one is.
    fn tell_voices(&self, cores: &[Arc<Core>], call: Option<&Arc<Core>>, now: &ReplayStatus) {
        let running = match now.state {
            ReplayState::Recording => Some(now.recording),
            // Stopped by the disk or an error, its files stay until the share ends.
            ReplayState::DiskFull | ReplayState::Failed(_) => now.video_us.map(|_| now.recording),
            _ => None,
        };
        // Held across the cores' calls, so that an older word can't arrive after a newer one.
        let mut voices = lock(&self.voices);
        let voices = &mut *voices;
        if voices.on
            && let Some(recording) = running
            && !voices.recordings.iter().any(|v| v.recording == recording)
            && let Some(call) = call
            && let Some(room) = call.voice().room
        {
            voices.recordings.push(Voiced {
                recording,
                core: Arc::downgrade(call),
                room: room.id().to_owned(),
                accepted: false,
            });
        }
        for made in &mut voices.recordings {
            if Some(made.recording) == running
                && let Some(core) = made.core.upgrade()
            {
                made.accepted |= core.replay_voice_rules().accepted;
            }
        }
        voices.held.retain(|holding| holding.strong_count() > 0);
        let held: Vec<u64> = voices
            .held
            .iter()
            .filter_map(Weak::upgrade)
            .map(|holding| holding.recording)
            .collect();
        // While one is being closed its files may still be on the disk, and the engine doesn't
        // say which it is.
        voices.recordings.retain(|v| {
            (now.ending || Some(v.recording) == running || held.contains(&v.recording))
                && v.core.strong_count() > 0
        });
        #[cfg(test)]
        voices.told.clear();
        let closed = self.closed.load(Ordering::Relaxed);
        for core in cores {
            let rooms: Vec<&str> = voices
                .recordings
                .iter()
                .filter(|v| std::ptr::eq(v.core.as_ptr(), Arc::as_ptr(core)))
                .map(|v| v.room.as_str())
                .collect();
            let keeps = !closed && voices.on && !rooms.is_empty();
            // Only a call they are from is told: this one, if any of them is.
            if keeps {
                let here = core.voice().room;
                let here = here.as_ref().map(|room| room.id());
                let from = rooms.iter().find(|room| Some(**room) == here);
                let from = from.or(rooms.last()).map(|room| (*room).to_owned());
                // In this order, so that no other call is told in between.
                core.set_keeps_voices_of(from);
                core.set_keeps_voices(true);
            } else {
                core.set_keeps_voices(false);
                core.set_keeps_voices_of(None);
            }
            #[cfg(test)]
            voices.told.push((Arc::downgrade(core), keeps));
        }
    }

    /// Tests: whether any core was last told to keep voices.
    #[cfg(test)]
    pub(crate) fn keeps_any(&self) -> bool {
        lock(&self.voices).told.iter().any(|(_, keeps)| *keeps)
    }

    /// Tests: what `core` was last told of keeping voices.
    #[cfg(test)]
    pub(crate) fn keeps(&self, core: &Arc<Core>) -> bool {
        lock(&self.voices)
            .told
            .iter()
            .any(|(told, keeps)| *keeps && std::ptr::eq(told.as_ptr(), Arc::as_ptr(core)))
    }

    /// Records from the next share on, sweeps what was left, and keeps core told until it goes.
    pub fn start(self: &Arc<Self>, core: Weak<Core>) {
        self.record(true);
        self.attach(core);
        let cache = self.cache.clone();
        self.drop_on.spawn_blocking(move || sweep_left(&cache));
        let replays = self.clone();
        self.drop_on.spawn(async move { replays.follow().await });
    }

    /// Another server's core. Told at once that replays are recorded here, so that it never
    /// asks its server to buffer a share.
    pub fn attach(&self, core: Weak<Core>) {
        if let Some(core) = core.upgrade() {
            core.set_local_replay(LocalReplayStatus::Off);
        }
        lock(&self.cores).push(core);
        self.wake();
    }

    async fn follow(self: Arc<Self>) {
        let mut recording = true;
        loop {
            let idle = {
                let cores: Vec<Arc<Core>> =
                    lock(&self.cores).iter().filter_map(Weak::upgrade).collect();
                if cores.is_empty() || self.closed.load(Ordering::Relaxed) {
                    return;
                }
                self.step(&cores, &mut recording)
            };
            if idle {
                self.wake.notified().await;
            } else {
                tokio::select! {
                    () = tokio::time::sleep(EVERY) => {}
                    () = self.wake.notified() => {}
                }
            }
        }
    }

    /// Something changed that the next look should see: a call, or its roles.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// One look at the call and the recording. `recording`: whether the engine is switched on.
    /// `true` when there is nothing to look at until woken: no call and no dialog.
    fn step(&self, cores: &[Arc<Core>], recording: &mut bool) -> bool {
        let call = call_of(cores);
        let in_call = call.is_some_and(|core| core.voice().room.is_some());
        let allowed = !in_call || call.is_some_and(|core| core.local_replay_allowed());
        if allowed != *recording {
            *recording = allowed;
            self.record(allowed);
        }
        let now = self.engine.status();
        let id = now.recording;
        let status = match now.state {
            ReplayState::Recording => LocalReplayStatus::Recording { recording: id },
            ReplayState::DiskFull => LocalReplayStatus::DiskFull {
                recording: id,
                buffered: now.video_us.is_some(),
            },
            ReplayState::Failed(_) => LocalReplayStatus::Failed { recording: id },
            // A share that isn't H.264 is core's to say, from the share's own report.
            ReplayState::Off | ReplayState::Stopped | ReplayState::NotH264(_) => {
                LocalReplayStatus::Off
            }
        };
        for core in cores {
            // Every other server's ends here.
            let status = match call {
                Some(call) if Arc::ptr_eq(call, core) => status,
                _ => LocalReplayStatus::Off,
            };
            if core.local_replay() != Some(status) {
                core.set_local_replay(status);
                self.activity.bump();
            }
        }
        self.look(&now);
        self.tell_voices(cores, call, &now);
        // A recording outlasts its call by a moment: looked at until it is over.
        let over = now.video_us.is_none() && now.state != ReplayState::Recording && !now.ending;
        !in_call && over && lock(&self.watching).is_none()
    }

    /// Brings the watched recording's length up to date. Holds no files.
    fn look(&self, now: &ReplayStatus) {
        let minutes = self.minutes();
        let Some((number, hold)) = lock(&self.watching).as_ref().map(|watching| {
            let hold = watching.bound.as_ref().map(|bound| bound.hold.clone());
            (watching.number, hold)
        }) else {
            return;
        };
        let seen = match &hold {
            None => now.video_us.and_then(|(first, last)| {
                let keep = self.engine.keep(now.recording)?;
                let hold = Arc::new(Hold {
                    recording: now.recording,
                    keep,
                    ended: Mutex::default(),
                    _holding: self.hold_voices(now.recording),
                });
                Some((
                    hold,
                    Some(seconds_of(first, last, minutes)),
                    now.state != ReplayState::Recording,
                ))
            }),
            Some(hold) => {
                let same = now.recording == hold.recording;
                let span = now.video_us.filter(|_| same).or_else(|| {
                    // Over: its end's files say how long it got. A capture may be waiting for
                    // them, which this doesn't.
                    let mut ended = match hold.ended.try_lock() {
                        Ok(ended) => ended,
                        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                        Err(TryLockError::WouldBlock) => return None,
                    };
                    if ended.is_none() {
                        *ended = hold
                            .keep
                            .take(Duration::ZERO)
                            .map(|taken| self.files(taken));
                    }
                    ended.as_ref()?.video()
                });
                Some((
                    hold.clone(),
                    span.map(|(first, last)| seconds_of(first, last, minutes)),
                    !(same && now.state == ReplayState::Recording),
                ))
            }
        };
        let Some((hold, seconds, ended)) = seen else {
            return;
        };
        let mut watching = lock(&self.watching);
        let Some(watching) = watching.as_mut().filter(|w| w.number == number) else {
            return;
        };
        let before = watching.bound.as_ref().map(|b| (b.seconds, b.ended));
        let seconds = seconds.or(before.map(|b| b.0)).unwrap_or(0);
        watching.bound = Some(Bound {
            hold,
            seconds,
            ended,
        });
        if before != Some((seconds, ended)) {
            let _ = watching.changed.try_send(());
            self.activity.bump();
        }
    }

    /// Follows the recording for a capture dialog, saying on `changed` when its length changes
    /// or it ends. One at a time: a new watch ends the last.
    pub fn watch(self: &Arc<Self>) -> (Watch, async_channel::Receiver<()>) {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let (changed, receiver) = async_channel::bounded(1);
        let last = lock(&self.watching).replace(Watching {
            number,
            bound: None,
            changed,
        });
        if let Some(last) = last {
            last.end(&self.drop_on);
        }
        self.wake();
        let watch = Watch {
            replays: self.clone(),
            number,
        };
        (watch, receiver)
    }

    /// A preview of `files`, the length kept of them, registered for the player. Reads the
    /// disk: not for a UI thread.
    pub fn prepare_preview(&self, files: Arc<Files>) -> Result<TrimSnapshot, ClipError> {
        let snapshot = files.snapshot().clone();
        let (_, newest) = files.video().ok_or(ClipError::NoVideo)?;
        let minutes = self.minutes();
        let preview = Preview::open(
            snapshot.clone(),
            &files.clip_options(
                Part::Last {
                    seconds: minutes * 60,
                },
                newest,
                self.clip_sound(),
            ),
        )?;
        let info = preview.info();
        let id = format!(
            "{PREVIEW_PREFIX}{}",
            self.next.fetch_add(1, Ordering::Relaxed)
        );
        *lock(&self.preview) = Some((id.clone(), Arc::downgrade(&files), minutes));
        Ok(TrimSnapshot {
            id,
            files,
            start_us: info.start_us,
            seconds: info.duration.as_secs().min(u64::from(u32::MAX)) as u32,
        })
    }

    /// A new id for the preview last made, to open it again: its sound has changed. `None`
    /// when it isn't the one given.
    pub fn renew_preview(&self, id: &str) -> Option<String> {
        let mut preview = lock(&self.preview);
        let made = preview.as_mut().filter(|(known, ..)| known == id)?;
        made.0 = format!(
            "{PREVIEW_PREFIX}{}",
            self.next.fetch_add(1, Ordering::Relaxed)
        );
        Some(made.0.clone())
    }

    /// Whether the player's `id` is one of ours, to be opened from the disk.
    pub fn is_preview(id: &str) -> bool {
        id.starts_with(PREVIEW_PREFIX)
    }

    /// Opens the preview the player was given. `None` once its dialog let go of it. Reads the
    /// disk: the player's own thread calls it.
    pub fn open_preview(&self, id: &str) -> Option<Result<HeldPreview, ClipError>> {
        let (files, minutes) = lock(&self.preview)
            .as_ref()
            .filter(|(known, ..)| known == id)
            .and_then(|(_, files, minutes)| Some((files.upgrade()?, *minutes)))?;
        let newest = files.video()?.1;
        let options = files.clip_options(
            Part::Last {
                seconds: minutes * 60,
            },
            newest,
            self.clip_sound(),
        );
        let opened = Preview::open(files.snapshot().clone(), &options);
        Some(opened.map(|preview| HeldPreview {
            preview,
            _files: files,
        }))
    }

    /// Whether there is room for `part` of `files`: in the clips folder, and where the user
    /// wants it (on the same disk it is moved there; on another, copied). A disk that doesn't
    /// say is taken to have room. Not for a UI thread.
    pub fn check_room(
        &self,
        files: &Files,
        part: Part,
        destination: Option<&Path>,
    ) -> Result<(), ClipFailure> {
        let (_, newest) = files.video().ok_or(ClipError::NoVideo)?;
        let options = clip_options(part, newest);
        let size = files
            .snapshot()
            .share_bytes_between(options.start_us, options.end_us);
        // The clip's own index, and the sound encoded again.
        let needed = size + size / 10;
        self.make_clips_folder().map_err(ClipError::Io)?;
        for folder in [Some(self.clips.as_path()), destination]
            .into_iter()
            .flatten()
        {
            if self
                .engine
                .free_bytes(folder)
                .is_ok_and(|free| free < needed)
            {
                return Err(ClipFailure::LowDisk);
            }
        }
        Ok(())
    }

    fn make_clips_folder(&self) -> std::io::Result<()> {
        crate::files::create_private_dir(&self.clips)?;
        let mut held = lock(&self.clips_lock);
        if held.is_none() {
            *held = lock_clips(&self.clips)?;
        }
        Ok(())
    }

    /// Writes `part` of `files` into the clips folder. Reads and encodes: not for a UI thread.
    pub fn write_clip(
        &self,
        files: &Files,
        part: Part,
        sound: ClipSound,
        cancel: &AtomicBool,
    ) -> Result<ClipFile, ClipFailure> {
        let (_, newest) = files.video().ok_or(ClipError::NoVideo)?;
        self.make_clips_folder().map_err(ClipError::Io)?;
        let mut file = ClipFile {
            path: self.clips.join(format!(
                "clip-{}.mp4",
                self.next.fetch_add(1, Ordering::Relaxed)
            )),
            has_voices: false,
        };
        let options = files.clip_options(part, newest, sound);
        // A voice deleted while the clip is written fails it, so that the clip never holds it:
        // written again, it is made from what is left.
        let mut again = 0;
        file.has_voices = loop {
            match self
                .engine
                .write_clip(files.snapshot(), &options, file.path(), cancel)
            {
                Err(ClipError::Forgotten) if again < FORGOTTEN_RETRIES => again += 1,
                written => break written?,
            }
        };
        Ok(file)
    }

    /// The app is quitting: records no more and holds nothing.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let gone = lock(&self.watching).take();
        drop(gone);
        self.engine.record(None);
        // Told last: nothing records any more. No later word says otherwise, now it is closed.
        self.tell_voices(&self.live_cores(), None, &self.engine.status());
        self.wake();
    }
}

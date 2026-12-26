//! Replays recorded on this computer: the switch, what the media engine records, and the clips
//! made from it. Behind [`SWITCH_ENV`]; off, none of this exists and the server records replays.
//!
//! - **Recording** is the engine's: it starts and ends with the screen share. A task here switches
//!   it off in a channel where this user may not capture, and tells core what it does
//!   (`Core::set_local_replay`), which the voice bar and the dialog follow.
//! - **The capture dialog** holds a [`Watch`]: while one lives, the recording as it is now is
//!   kept ([`Watch::held`]), so it outlasts the share. Dropping it lets everything go.
//! - **Files**: recordings under `<data>/replay`, clips on their way to the user's folder under
//!   `<data>/replay-clips`. What a killed app left in either is deleted at the next start.
//! - **Voices** are never switched on, and nobody is named to be recorded: a recording holds the
//!   share's picture and sound.
//!
//! Everything that waits for the disk runs off the UI thread.

use crate::runtime::Activity;
use semaphore_core::Core;
use semaphore_core::model::LocalReplayStatus;
use semaphore_media_livekit::{LiveKitEngine, ReplayOptions, ReplayState};
use semaphore_replay::{
    ClipError, ClipOptions, Limits, Preview, Snapshot, Track, sweep, sweep_clips, write_clip,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

/// `SEMAPHORE_LOCAL_REPLAYS=1` records replays on this computer. Off by default.
pub const SWITCH_ENV: &str = "SEMAPHORE_LOCAL_REPLAYS";

/// Whether the switch is on, read once.
pub fn switched_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var(SWITCH_ENV).is_ok_and(|value| value == "1"))
}

/// The longest clip, in seconds: the longest preset.
const LONGEST: u64 = 10 * 60;
/// How often the recording is looked at.
const EVERY: Duration = Duration::from_millis(500);
const MICROS: u64 = 1_000_000;
/// What a clip on its way to the user's folder is called: `clip-<process>-<n>.mp4`.
const CLIP_PREFIX: &str = "clip-";
/// A preview's id, as the player is given it: `local-<n>`.
const PREVIEW_PREFIX: &str = "local-";
/// A clip of ours this old was left by an app that was killed.
const LEFT_AFTER: Duration = Duration::from_secs(10 * 60);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The recording as a capture dialog holds it.
#[derive(Clone)]
pub struct Held {
    pub snapshot: Arc<Snapshot>,
    /// Whole seconds of picture, at most ten minutes.
    pub seconds: u32,
    /// The share is over: nothing more comes.
    pub ended: bool,
}

/// A preview of a snapshot, registered for the player.
#[derive(Clone)]
pub struct TrimSnapshot {
    /// What the player is given.
    pub id: String,
    pub snapshot: Arc<Snapshot>,
    /// Where the preview's second 0 is on the recording's clock.
    pub start_us: u64,
    /// Its length in whole seconds.
    pub seconds: u32,
}

/// Which part of a snapshot a clip is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The last this many minutes.
    Last { minutes: u32 },
    /// A trim set on a [`TrimSnapshot`]: its `start_us`, the handles and its length.
    Trim {
        start_us: u64,
        start_seconds: u32,
        end_seconds: u32,
        length_seconds: u32,
    },
}

/// A clip in the data folder, deleted when dropped.
pub struct ClipFile(PathBuf);

impl ClipFile {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ClipFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Default)]
struct Watching {
    /// The watch this is for; another one's drop is nothing to it.
    number: u64,
    held: Option<Held>,
    changed: Option<async_channel::Sender<()>>,
}

pub struct LocalReplays {
    engine: Arc<LiveKitEngine>,
    recordings: PathBuf,
    clips: PathBuf,
    activity: Arc<Activity>,
    watching: Mutex<Option<Watching>>,
    /// The preview last made: the player opens it by id while its dialog holds the snapshot.
    preview: Mutex<Option<(String, Weak<Snapshot>)>>,
    wake: tokio::sync::Notify,
    next: AtomicU64,
    closed: AtomicBool,
}

/// A capture dialog's hold on the recording. Dropped with the dialog.
pub struct Watch {
    replays: Arc<LocalReplays>,
    number: u64,
}

impl Watch {
    /// The recording as it was last seen, if anything was recorded.
    pub fn held(&self) -> Option<Held> {
        lock(&self.replays.watching)
            .as_ref()
            .filter(|watching| watching.number == self.number)
            .and_then(|watching| watching.held.clone())
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let mut watching = lock(&self.replays.watching);
        if watching
            .as_ref()
            .is_some_and(|watching| watching.number == self.number)
        {
            *watching = None;
        }
    }
}

/// When a track's records begin and end.
fn span(snapshot: &Snapshot, track: &Track) -> Option<(u64, u64)> {
    let files = snapshot.files(track);
    Some((files.first()?.first, files.last()?.last))
}

/// Whole seconds between the two times, at most [`LONGEST`].
fn seconds_of(first: u64, last: u64) -> u32 {
    (last.saturating_sub(first) / MICROS).min(LONGEST) as u32
}

/// The range a part asks for, on the recording's clock. `newest` is the last picture's time.
/// Voices stay out: only the share's picture and sound are in a clip.
pub fn clip_options(part: Part, newest: u64) -> ClipOptions {
    let (start_us, end_us) = match part {
        Part::Last { minutes } => (
            newest.saturating_sub(u64::from(minutes) * 60 * MICROS),
            u64::MAX,
        ),
        Part::Trim {
            start_us,
            start_seconds,
            end_seconds,
            length_seconds,
        } => (
            start_us + u64::from(start_seconds) * MICROS,
            // The handle at the end takes the last part of a second too.
            if end_seconds >= length_seconds {
                u64::MAX
            } else {
                start_us + u64::from(end_seconds) * MICROS
            },
        ),
    };
    ClipOptions {
        start_us,
        end_us,
        voices: false,
        ..ClipOptions::default()
    }
}

/// Deletes the clips a killed app left in `folder`, and the writer's temporary files.
fn sweep_left_clips(folder: &Path) -> std::io::Result<()> {
    sweep_clips(folder)?;
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries.flatten() {
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(CLIP_PREFIX) && name.ends_with(".mp4"));
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age >= LEFT_AFTER));
        if ours && old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

impl LocalReplays {
    pub fn new(engine: Arc<LiveKitEngine>, data_dir: &Path, activity: Arc<Activity>) -> Arc<Self> {
        Arc::new(Self {
            engine,
            recordings: data_dir.join("replay"),
            clips: data_dir.join("replay-clips"),
            activity,
            watching: Mutex::default(),
            preview: Mutex::default(),
            wake: tokio::sync::Notify::new(),
            next: AtomicU64::new(1),
            closed: AtomicBool::new(false),
        })
    }

    fn options(&self) -> ReplayOptions {
        ReplayOptions {
            folder: self.recordings.clone(),
            limits: Limits::default(),
        }
    }

    /// Records from the next share on, sweeps what was left, and keeps core told until it goes.
    pub fn start(self: &Arc<Self>, core: Weak<Core>, runtime: &tokio::runtime::Handle) {
        self.engine.set_replay_recording(Some(self.options()));
        if let Some(core) = core.upgrade() {
            core.set_local_replay(LocalReplayStatus::Off);
        }
        let replays = self.clone();
        runtime.spawn_blocking(move || {
            if let Err(error) = sweep(&replays.recordings) {
                log::warn!("replay: sweeping old recordings: {}", error.kind());
            }
            if let Err(error) = sweep_left_clips(&replays.clips) {
                log::warn!("replay: sweeping old clips: {}", error.kind());
            }
        });
        let replays = self.clone();
        runtime.spawn(async move { replays.follow(core).await });
    }

    async fn follow(self: Arc<Self>, core: Weak<Core>) {
        let mut recording = true;
        // Whether a full disk left anything to capture, asked once each time.
        let mut buffered: Option<bool> = None;
        loop {
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                () = self.wake.notified() => {}
            }
            let Some(core) = core.upgrade() else {
                return;
            };
            if self.closed.load(Ordering::Relaxed) {
                return;
            }
            let allowed = core.voice().room.is_none() || core.local_replay_allowed();
            if allowed != recording {
                recording = allowed;
                self.engine
                    .set_replay_recording(allowed.then(|| self.options()));
            }
            let state = self.engine.replay_status().state;
            let status = match state {
                ReplayState::Recording => LocalReplayStatus::Recording,
                ReplayState::DiskFull => {
                    if buffered != Some(true) {
                        buffered = Some(self.snapshot().await.is_some());
                    }
                    LocalReplayStatus::DiskFull {
                        buffered: buffered == Some(true),
                    }
                }
                ReplayState::Failed(_) => LocalReplayStatus::Failed,
                // A share that isn't H.264 is core's to say, from the share's own report.
                ReplayState::Off | ReplayState::Stopped | ReplayState::NotH264(_) => {
                    LocalReplayStatus::Off
                }
            };
            if !matches!(status, LocalReplayStatus::DiskFull { .. }) {
                buffered = None;
            }
            if core.local_replay() != Some(status) {
                core.set_local_replay(status);
                self.activity.bump();
            }
            self.refresh_watched().await;
        }
    }

    /// The recording as it is now, `None` when nothing is recorded.
    async fn snapshot(&self) -> Option<Arc<Snapshot>> {
        let engine = self.engine.clone();
        tokio::task::spawn_blocking(move || engine.replay_snapshot().map(|taken| taken.files))
            .await
            .ok()
            .flatten()
    }

    async fn refresh_watched(&self) {
        let Some(number) = lock(&self.watching).as_ref().map(|w| w.number) else {
            return;
        };
        let now = self.snapshot().await.and_then(|snapshot| {
            let (first, last) = span(&snapshot, &Track::Video)?;
            Some(Held {
                seconds: seconds_of(first, last),
                snapshot,
                ended: false,
            })
        });
        let mut watching = lock(&self.watching);
        let Some(watching) = watching.as_mut().filter(|w| w.number == number) else {
            return;
        };
        let before = watching.held.as_ref().map(|h| (h.seconds, h.ended));
        match (now, &mut watching.held) {
            (Some(now), held) => *held = Some(now),
            (None, Some(held)) => held.ended = true,
            (None, None) => {}
        }
        if watching.held.as_ref().map(|h| (h.seconds, h.ended)) != before {
            if let Some(changed) = &watching.changed {
                let _ = changed.try_send(());
            }
            self.activity.bump();
        }
    }

    /// Holds the recording for a capture dialog, saying on `changed` when its length changes or
    /// the share ends. One at a time: a new watch ends the last.
    pub fn watch(self: &Arc<Self>) -> (Watch, async_channel::Receiver<()>) {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let (changed, receiver) = async_channel::bounded(1);
        *lock(&self.watching) = Some(Watching {
            number,
            held: None,
            changed: Some(changed),
        });
        self.wake.notify_one();
        let watch = Watch {
            replays: self.clone(),
            number,
        };
        (watch, receiver)
    }

    /// A preview of `held`, the last ten minutes of it, registered for the player. Reads the
    /// disk: not for a UI thread.
    pub fn prepare_preview(&self, held: &Held) -> Result<TrimSnapshot, ClipError> {
        let snapshot = held.snapshot.clone();
        let (_, newest) = span(&snapshot, &Track::Video).ok_or(ClipError::NoVideo)?;
        let preview = Preview::open(
            snapshot.clone(),
            &clip_options(
                Part::Last {
                    minutes: (LONGEST / 60) as u32,
                },
                newest,
            ),
        )?;
        let info = preview.info();
        let id = format!(
            "{PREVIEW_PREFIX}{}",
            self.next.fetch_add(1, Ordering::Relaxed)
        );
        *lock(&self.preview) = Some((id.clone(), Arc::downgrade(&snapshot)));
        Ok(TrimSnapshot {
            id,
            snapshot,
            start_us: info.start_us,
            seconds: info.duration.as_secs().min(u64::from(u32::MAX)) as u32,
        })
    }

    /// Whether the player's `id` is one of ours, to be opened from the disk.
    pub fn is_preview(id: &str) -> bool {
        id.starts_with(PREVIEW_PREFIX)
    }

    /// Opens the preview the player was given. `None` once its dialog let go of it. Reads the
    /// disk: the player's own thread calls it.
    pub fn open_preview(&self, id: &str) -> Option<Result<Preview, ClipError>> {
        let snapshot = lock(&self.preview)
            .as_ref()
            .filter(|(known, _)| known == id)
            .and_then(|(_, snapshot)| snapshot.upgrade())?;
        let newest = span(&snapshot, &Track::Video)?.1;
        let options = clip_options(
            Part::Last {
                minutes: (LONGEST / 60) as u32,
            },
            newest,
        );
        Some(Preview::open(snapshot, &options))
    }

    /// Writes `part` of `snapshot` into the data folder. Reads and encodes: not for a UI thread.
    pub fn write_clip(
        &self,
        snapshot: &Snapshot,
        part: Part,
        cancel: &AtomicBool,
    ) -> Result<ClipFile, ClipError> {
        let (_, newest) = span(snapshot, &Track::Video).ok_or(ClipError::NoVideo)?;
        crate::files::create_private_dir(&self.clips)?;
        let file = ClipFile(self.clips.join(format!(
            "{CLIP_PREFIX}{}-{}.mp4",
            std::process::id(),
            self.next.fetch_add(1, Ordering::Relaxed)
        )));
        write_clip(snapshot, &clip_options(part, newest), file.path(), cancel)?;
        Ok(file)
    }

    /// The app is quitting: records no more and holds nothing.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        *lock(&self.watching) = None;
        self.engine.set_replay_recording(None);
        self.wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = MICROS;

    #[test]
    fn a_preset_takes_the_last_minutes_and_no_voices() {
        let options = clip_options(Part::Last { minutes: 2 }, 500 * SECOND);
        assert_eq!(
            (options.start_us, options.end_us, options.voices),
            (380 * SECOND, u64::MAX, false)
        );
        // Less recorded than asked for: from the start.
        assert_eq!(
            clip_options(Part::Last { minutes: 5 }, 40 * SECOND).start_us,
            0
        );
    }

    #[test]
    fn a_trim_counts_from_the_previews_start() {
        let trim = |start_seconds, end_seconds| {
            let options = clip_options(
                Part::Trim {
                    start_us: 100 * SECOND,
                    start_seconds,
                    end_seconds,
                    length_seconds: 60,
                },
                170 * SECOND,
            );
            (options.start_us, options.end_us)
        };
        assert_eq!(trim(10, 25), (110 * SECOND, 125 * SECOND));
        // To the end: the last part of a second is in it.
        assert_eq!(trim(50, 60), (150 * SECOND, u64::MAX));
    }

    #[test]
    fn the_buffer_counts_whole_seconds_to_ten_minutes() {
        assert_eq!(seconds_of(0, 1_900_000), 1);
        assert_eq!(seconds_of(5 * SECOND, 5 * SECOND), 0);
        assert_eq!(seconds_of(0, 640 * SECOND), 600);
    }

    #[test]
    fn only_old_clips_of_ours_are_swept() {
        let folder =
            std::env::temp_dir().join(format!("semaphore-app-replay-clips-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let old = std::time::SystemTime::now() - 2 * LEFT_AFTER;
        let make = |name: &str, aged: bool| {
            let path = folder.join(name);
            let file = std::fs::File::create(&path).unwrap();
            if aged {
                file.set_modified(old).unwrap();
            }
            path
        };
        let left = make("clip-1-2.mp4", true);
        let writing = make("clip-1-3.mp4", false);
        let other = make("holiday.mp4", true);
        sweep_left_clips(&folder).unwrap();
        assert!(!left.exists());
        assert!(writing.exists());
        assert!(other.exists());
        sweep_left_clips(&folder.join("missing")).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

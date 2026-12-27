//! The recorder: a writer thread, a byte-bounded queue, rolling files and eviction.

use crate::Error;
use crate::annexb;
use crate::format::{CodecParams, Header, MAX_RECORD_BYTES, Track, write_header, write_record};
use crate::limits::{Clock, DiskSpace, Limits, OsDiskSpace, SystemClock};
use crate::store::{FolderLock, LOCK_NAME, NewEntry, Snapshot, Store};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Why recording stopped by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// Free space fell below [`Limits::min_free_after`].
    LowSpace,
    /// A write failed.
    WriteError(String),
}

/// The recorder's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecorderState {
    Recording,
    Stopped(StopReason),
}

/// Counters for dropped records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// Records dropped for any reason.
    pub dropped: u64,
    /// Records dropped because the writer queue was full.
    pub dropped_queue: u64,
}

struct QueueState {
    events: VecDeque<Event>,
    bytes: usize,
    video_dropping: bool,
    forbidden: HashSet<String>,
    /// Set by [`Recorder::forget_everyone`]: nothing more of other people is taken.
    no_people: bool,
    /// Set while the mic is switched off ([`Recorder::forget_mic`]).
    no_mic: bool,
    closed: bool,
}

enum Event {
    Push(Item),
    Flush(SyncSender<()>),
    Forget(String, SyncSender<()>),
    ForgetEveryone(SyncSender<()>),
    ForgetMic(SyncSender<()>),
    Stop(SyncSender<()>),
}

struct Item {
    track: Track,
    params: CodecParams,
    keyframe: bool,
    time: u64,
    data: Vec<u8>,
}

struct Shared {
    base: PathBuf,
    dir: PathBuf,
    limits: Limits,
    /// How much to keep now, in microseconds and bytes: [`Recorder::set_keep`] changes them.
    keep_micros: AtomicU64,
    max_total_bytes: AtomicU64,
    clock: Arc<dyn Clock>,
    disk: Arc<dyn DiskSpace>,
    queue: Mutex<QueueState>,
    cv: Condvar,
    store: Arc<Mutex<Store>>,
    state: Mutex<RecorderState>,
    stats: Mutex<Stats>,
}

impl Shared {
    fn count_drop(&self, queue_full: bool) {
        if let Ok(mut stats) = self.stats.lock() {
            stats.dropped += 1;
            if queue_full {
                stats.dropped_queue += 1;
            }
        }
    }
}

/// How often a voice's failed delete is tried again, and the first wait before it.
const DELETE_RETRIES: u32 = 4;
const DELETE_PAUSE: std::time::Duration = std::time::Duration::from_millis(50);

/// Keeps the last [`Limits::keep`] of a recording on disk as small rolling files.
pub struct Recorder {
    shared: Arc<Shared>,
    folder: Arc<FolderLock>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Recorder {
    /// Start a recorder in a new folder under `base` with the system clock and free space.
    pub fn open(base: &Path, limits: Limits) -> Result<Self, Error> {
        Self::open_with(base, limits, Arc::new(SystemClock), Arc::new(OsDiskSpace))
    }

    /// Start a recorder with a caller-supplied clock and free-space source.
    pub fn open_with(
        base: &Path,
        limits: Limits,
        clock: Arc<dyn Clock>,
        disk: Arc<dyn DiskSpace>,
    ) -> Result<Self, Error> {
        std::fs::create_dir_all(base)?;
        let free = disk.free_bytes(base)?;
        if free < limits.min_free_to_start {
            return Err(Error::LowSpace {
                free,
                needed: limits.min_free_to_start,
            });
        }
        let (dir, lock) = create_session_folder(base)?;
        let folder = FolderLock::new(dir.clone(), lock);
        let shared = Arc::new(Shared {
            base: base.to_path_buf(),
            dir,
            keep_micros: AtomicU64::new(Limits::micros(limits.keep)),
            max_total_bytes: AtomicU64::new(limits.max_total_bytes),
            limits,
            clock,
            disk,
            queue: Mutex::new(QueueState {
                events: VecDeque::new(),
                bytes: 0,
                video_dropping: false,
                forbidden: HashSet::new(),
                no_people: false,
                no_mic: false,
                closed: false,
            }),
            cv: Condvar::new(),
            store: Arc::new(Mutex::new(Store::new())),
            state: Mutex::new(RecorderState::Recording),
            stats: Mutex::new(Stats::default()),
        });
        let writer_shared = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name("replay-writer".into())
            .spawn(move || run_writer(writer_shared))?;
        Ok(Self {
            shared,
            folder,
            thread: Mutex::new(Some(handle)),
        })
    }

    /// Changes how much is kept, from the next record written on: longer keeps more from then,
    /// shorter lets the oldest go. A recording that stopped by itself (a full disk, a write
    /// error) lets them go now, on a thread of its own. Files a [`Snapshot`] holds stay until it
    /// drops. Never waits for the disk.
    pub fn set_keep(&self, keep: Duration, max_total_bytes: u64) {
        let shared = &self.shared;
        shared
            .keep_micros
            .store(Limits::micros(keep), Ordering::Relaxed);
        shared
            .max_total_bytes
            .store(max_total_bytes, Ordering::Relaxed);
        // Nothing more is written, so no write will tidy.
        if self.state() != RecorderState::Recording {
            let shared = Arc::clone(shared);
            // With no thread to be had they stay until the recording is let go of.
            let _ = std::thread::Builder::new()
                .name("replay-trim".into())
                .spawn(move || shared.evict_stopped());
        }
    }

    /// Push one H.264 video frame. `time_us` is its capture time on the app's monotonic clock,
    /// the same one for every track. A change of size or codec parameters starts a new part.
    pub fn push_video(&self, time_us: u64, width: u32, height: u32, keyframe: bool, data: &[u8]) {
        let params = CodecParams::Video { width, height };
        offer(&self.shared, Track::Video, params, keyframe, time_us, data);
    }

    /// Push one Opus packet for an audio track, with its capture time as in
    /// [`Recorder::push_video`]. `Track::Video` is ignored.
    pub fn push_audio(
        &self,
        time_us: u64,
        track: Track,
        sample_rate: u32,
        channels: u16,
        data: &[u8],
    ) {
        if matches!(track, Track::Video) {
            return;
        }
        let params = CodecParams::Audio {
            sample_rate,
            channels,
        };
        offer(&self.shared, track, params, false, time_us, data);
    }

    /// Flush the queue and return a handle to the latest part's files as they are now.
    ///
    /// `None` when nothing has been written for the latest part, or after [`Recorder::stop`].
    /// Still works when the recording ended by itself (see [`Recorder::state`]).
    pub fn snapshot(&self) -> Option<Snapshot> {
        self.flush_queue();
        let ended = self.state() != RecorderState::Recording;
        let mut store = self.shared.store.lock().unwrap();
        let part = if ended {
            store.latest_part()?
        } else {
            store.part
        };
        let held = store.take_snapshot(part);
        if held.is_empty() {
            return None;
        }
        Some(Snapshot::new(
            Arc::clone(&self.shared.store),
            Arc::clone(&self.folder),
            held,
        ))
    }

    /// The first and last times of the video that [`Recorder::snapshot`] would hand out, as far
    /// as it is written. Takes no snapshot and holds no file: cheap enough to ask often.
    pub fn video_span(&self) -> Option<(u64, u64)> {
        let ended = self.state() != RecorderState::Recording;
        let store = self.shared.store.lock().ok()?;
        let part = if ended {
            store.latest_part()?
        } else {
            store.part
        };
        store.video_span(part)
    }

    /// Wait until the writer has handled everything pushed so far.
    fn flush_queue(&self) {
        let Ok(mut queue) = self.shared.queue.lock() else {
            return;
        };
        if queue.closed {
            return;
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        queue.events.push_back(Event::Flush(sender));
        self.shared.cv.notify_one();
        drop(queue);
        let _ = receiver.recv();
    }

    /// Stop recording one person at once: queued data is dropped and their files are deleted,
    /// also from living snapshots.
    pub fn forget(&self, person: &str) {
        let mut queue = match self.shared.queue.lock() {
            Ok(queue) => queue,
            Err(_) => return,
        };
        drain_person(&mut queue, person);
        if queue.closed {
            drop(queue);
        } else {
            let (sender, receiver) = mpsc::sync_channel(1);
            // Ahead of everything waiting, so it takes one write at most.
            queue
                .events
                .push_front(Event::Forget(person.to_owned(), sender));
            self.shared.cv.notify_one();
            drop(queue);
            let _ = receiver.recv();
        }
        // Also here: the writer may have ended without handling the event.
        if let Ok(mut store) = self.shared.store.lock() {
            store.forget_person(person);
        }
        self.retry_deletes();
    }

    /// Tries a voice's failed delete again a few times, a little later each time, without the
    /// store's lock while waiting.
    fn retry_deletes(&self) {
        for attempt in 0..DELETE_RETRIES {
            let done = self
                .shared
                .store
                .lock()
                .map_or(true, |mut store| store.retry_deletes());
            if done {
                return;
            }
            std::thread::sleep(DELETE_PAUSE * (1 << attempt));
        }
        if let Ok(mut store) = self.shared.store.lock()
            && !store.retry_deletes()
        {
            log::error!("replay: a voice's file stays on disk until the recording's folder goes");
        }
    }

    /// [`Recorder::forget`] for every other person, for good: nothing more of theirs is taken,
    /// also after [`Recorder::allow`]. For a recording that is over.
    pub fn forget_everyone(&self) {
        let mut queue = match self.shared.queue.lock() {
            Ok(queue) => queue,
            Err(_) => return,
        };
        queue.no_people = true;
        drain(&mut queue, |track| matches!(track, Track::Person(_)));
        if queue.closed {
            drop(queue);
        } else {
            let (sender, receiver) = mpsc::sync_channel(1);
            queue.events.push_front(Event::ForgetEveryone(sender));
            self.shared.cv.notify_one();
            drop(queue);
            let _ = receiver.recv();
        }
        if let Ok(mut store) = self.shared.store.lock() {
            store.forget_people();
        }
        self.retry_deletes();
    }

    /// [`Recorder::forget`] for the user's own microphone, until [`Recorder::allow_mic`].
    pub fn forget_mic(&self) {
        let mut queue = match self.shared.queue.lock() {
            Ok(queue) => queue,
            Err(_) => return,
        };
        queue.no_mic = true;
        drain(&mut queue, |track| *track == Track::Mic);
        if queue.closed {
            drop(queue);
        } else {
            let (sender, receiver) = mpsc::sync_channel(1);
            queue.events.push_front(Event::ForgetMic(sender));
            self.shared.cv.notify_one();
            drop(queue);
            let _ = receiver.recv();
        }
        if let Ok(mut store) = self.shared.store.lock() {
            store.forget_mic();
        }
        self.retry_deletes();
    }

    /// Start recording the microphone again after [`Recorder::forget_mic`].
    pub fn allow_mic(&self) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.no_mic = false;
        }
    }

    /// Start recording a person again after [`Recorder::forget`].
    pub fn allow(&self, person: &str) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.forbidden.remove(person);
        }
    }

    /// End recording and delete every file not held by a snapshot. Dropping does the same.
    pub fn stop(&self) {
        self.stop_writer();
        self.shared.store.lock().unwrap().cleanup_stop();
    }

    fn stop_writer(&self) {
        let mut queue = match self.shared.queue.lock() {
            Ok(queue) => queue,
            Err(_) => return,
        };
        if !queue.closed {
            let (sender, receiver) = mpsc::sync_channel(1);
            queue.events.push_back(Event::Stop(sender));
            self.shared.cv.notify_one();
            drop(queue);
            let _ = receiver.recv();
        } else {
            drop(queue);
        }
        if let Ok(mut thread) = self.thread.lock()
            && let Some(handle) = thread.take()
        {
            let _ = handle.join();
        }
    }

    /// The recorder's current state.
    pub fn state(&self) -> RecorderState {
        self.shared
            .state
            .lock()
            .map(|state| state.clone())
            .unwrap_or(RecorderState::Stopped(StopReason::WriteError(
                "state lock failed".into(),
            )))
    }

    /// Dropped-record counters.
    pub fn stats(&self) -> Stats {
        self.shared
            .stats
            .lock()
            .map(|stats| *stats)
            .unwrap_or_default()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Shared {
    /// [`Writer::tidy`]'s eviction for a recording nothing is written to any more: "now" is the
    /// last thing recorded.
    fn evict_stopped(&self) {
        let Ok(mut store) = self.store.lock() else {
            return;
        };
        let newest = store.newest();
        store.evict_age(newest, self.keep_micros.load(Ordering::Relaxed));
        store.evict_size(self.max_total_bytes.load(Ordering::Relaxed));
    }
}

struct OpenFile {
    id: u64,
    part: u32,
    file: File,
    start: u64,
    last: u64,
    bytes: u64,
    params: CodecParams,
}

struct Writer {
    shared: Arc<Shared>,
    open: HashMap<Track, OpenFile>,
    sequences: HashMap<Track, u64>,
    part: u32,
    video_params: Option<CodecParams>,
    /// The parameter sets of the last keyframe that carried them, as an `avcC`.
    video_config: Option<Vec<u8>>,
    /// The latest capture time pushed, which is "now" for age and silence.
    newest: u64,
    last_free_check: u64,
    stopped: bool,
}

fn drain_person(queue: &mut QueueState, person: &str) {
    queue.forbidden.insert(person.to_owned());
    let person = Track::Person(person.to_owned());
    drain(queue, |track| *track == person);
}

/// Drops the queued records of the tracks `goes` names.
fn drain(queue: &mut QueueState, goes: impl Fn(&Track) -> bool) {
    let mut kept = VecDeque::with_capacity(queue.events.len());
    let mut bytes = 0usize;
    while let Some(event) = queue.events.pop_front() {
        match &event {
            Event::Push(item) if goes(&item.track) => {}
            Event::Push(item) => {
                bytes += item.data.len();
                kept.push_back(event);
            }
            _ => kept.push_back(event),
        }
    }
    queue.events = kept;
    queue.bytes = bytes;
}

fn offer(
    shared: &Shared,
    track: Track,
    params: CodecParams,
    keyframe: bool,
    time: u64,
    data: &[u8],
) {
    let mut queue = match shared.queue.lock() {
        Ok(queue) => queue,
        Err(_) => return,
    };
    if queue.closed {
        return;
    }
    if track == Track::Mic && queue.no_mic {
        return;
    }
    if let Track::Person(id) = &track
        && (queue.no_people || queue.forbidden.contains(id))
    {
        return;
    }
    if data.len() > MAX_RECORD_BYTES {
        // The frames after a lost one can't be decoded.
        queue.video_dropping |= matches!(track, Track::Video);
        drop(queue);
        shared.count_drop(false);
        return;
    }
    let size = data.len();
    let cap = shared.limits.queue_bytes;
    let fits = size <= cap && queue.bytes + size <= cap;
    let video = matches!(track, Track::Video);
    if video {
        if queue.video_dropping {
            if !(keyframe && fits) {
                drop(queue);
                shared.count_drop(true);
                return;
            }
            queue.video_dropping = false;
        } else if !fits {
            queue.video_dropping = true;
            drop(queue);
            shared.count_drop(true);
            return;
        }
    } else if !fits {
        drop(queue);
        shared.count_drop(true);
        return;
    }
    queue.bytes += size;
    queue.events.push_back(Event::Push(Item {
        track,
        params,
        keyframe,
        time,
        data: data.to_vec(),
    }));
    shared.cv.notify_one();
}

fn run_writer(shared: Arc<Shared>) {
    let last_free_check = shared.clock.now_micros();
    let mut writer = Writer {
        shared,
        open: HashMap::new(),
        sequences: HashMap::new(),
        part: 0,
        video_params: None,
        video_config: None,
        newest: 0,
        last_free_check,
        stopped: false,
    };
    loop {
        let event = {
            let mut queue = match writer.shared.queue.lock() {
                Ok(queue) => queue,
                Err(_) => return,
            };
            while queue.events.is_empty() && !queue.closed {
                queue = match writer.shared.cv.wait(queue) {
                    Ok(queue) => queue,
                    Err(_) => return,
                };
            }
            if queue.events.is_empty() {
                break;
            }
            let event = match queue.events.pop_front() {
                Some(event) => event,
                None => break,
            };
            if let Event::Push(item) = &event {
                queue.bytes = queue.bytes.saturating_sub(item.data.len());
            }
            event
        };
        match event {
            Event::Push(item) => writer.write(item),
            Event::Flush(reply) => {
                writer.check_free();
                if !writer.stopped {
                    writer.flush();
                    writer.tidy();
                }
                let _ = reply.send(());
            }
            Event::Forget(person, reply) => {
                writer.forget(&person);
                let _ = reply.send(());
            }
            Event::ForgetEveryone(reply) => {
                writer.forget_everyone();
                let _ = reply.send(());
            }
            Event::ForgetMic(reply) => {
                writer.forget_mic();
                let _ = reply.send(());
            }
            Event::Stop(reply) => {
                writer.flush();
                writer.close_all();
                writer.close_queue();
                let _ = reply.send(());
                break;
            }
        }
    }
}

impl Writer {
    fn write(&mut self, item: Item) {
        if self.stopped {
            return;
        }
        self.newest = self.newest.max(item.time);
        self.check_free();
        if self.stopped {
            return;
        }
        if matches!(item.track, Track::Video) {
            let resized = self.video_params.as_ref() != Some(&item.params);
            let config = item
                .keyframe
                .then(|| annexb::decoder_config(&item.data))
                .flatten();
            // Another encoder at the same size: one MP4 sample entry can't describe both.
            let replaced =
                config.is_some() && self.video_config.is_some() && config != self.video_config;
            if (resized || replaced) && self.video_params.is_some() {
                self.close_all();
                self.part += 1;
                if let Ok(mut store) = self.shared.store.lock() {
                    store.part = self.part;
                }
            }
            if resized {
                self.video_params = Some(item.params.clone());
                self.video_config = None;
            }
            if config.is_some() {
                self.video_config = config;
            }
        }
        let roll = Limits::micros(self.shared.limits.roll_interval);
        let needs_new = match self.open.get(&item.track) {
            Some(open) => {
                // A video file stays open until a keyframe can start the next one.
                let can_roll = item.keyframe || !matches!(item.track, Track::Video);
                (can_roll && item.time.saturating_sub(open.start) >= roll)
                    || open.part != self.part
                    || open.params != item.params
            }
            None => false,
        };
        if needs_new {
            self.close_track(&item.track);
        }
        if !self.open.contains_key(&item.track) {
            if matches!(item.track, Track::Video) && !item.keyframe {
                self.shared.count_drop(false);
                return;
            }
            if let Err(error) = self.open_new(&item) {
                self.fail(StopReason::WriteError(error.to_string()));
                return;
            }
        }
        let result = match self.open.get_mut(&item.track) {
            Some(open) => {
                match write_record(&mut open.file, item.time, item.keyframe, &item.data) {
                    Ok(written) => {
                        open.last = item.time;
                        open.bytes += written;
                        Ok((open.id, open.last, open.bytes))
                    }
                    Err(error) => Err(error),
                }
            }
            None => return,
        };
        match result {
            Ok((id, last, bytes)) => {
                if let Ok(mut store) = self.shared.store.lock() {
                    store.update(id, last, bytes);
                }
                self.tidy();
            }
            Err(error) => self.fail(StopReason::WriteError(error.to_string())),
        }
    }

    fn check_free(&mut self) {
        let now = self.shared.clock.now_micros();
        let interval = Limits::micros(self.shared.limits.free_check_interval);
        if now.saturating_sub(self.last_free_check) < interval {
            return;
        }
        self.last_free_check = now;
        if let Ok(free) = self.shared.disk.free_bytes(&self.shared.base)
            && free < self.shared.limits.min_free_after
        {
            self.fail(StopReason::LowSpace);
        }
    }

    /// Close audio files that got nothing for a roll interval, then evict.
    fn tidy(&mut self) {
        let roll = Limits::micros(self.shared.limits.roll_interval);
        let silent: Vec<Track> = self
            .open
            .iter()
            .filter(|(track, open)| {
                !matches!(track, Track::Video) && self.newest.saturating_sub(open.last) >= roll
            })
            .map(|(track, _)| track.clone())
            .collect();
        for track in &silent {
            self.close_track(track);
        }
        let Ok(mut store) = self.shared.store.lock() else {
            return;
        };
        store.evict_age(self.newest, self.shared.keep_micros.load(Ordering::Relaxed));
        store.evict_size(self.shared.max_total_bytes.load(Ordering::Relaxed));
    }

    fn open_new(&mut self, item: &Item) -> io::Result<()> {
        let sequence = self.sequences.entry(item.track.clone()).or_insert(0);
        let number = *sequence;
        *sequence += 1;
        let name = format!("{}-{number}.rec", item.track.file_prefix());
        let path = self.shared.dir.join(name);
        let mut file = create_private_file(&path)?;
        let header = Header {
            track: item.track.clone(),
            part: self.part,
            params: item.params.clone(),
        };
        let header_len = match write_header(&mut file, &header) {
            Ok(len) => len,
            Err(error) => {
                drop(file);
                let _ = std::fs::remove_file(&path);
                return Err(error);
            }
        };
        let id = match self.shared.store.lock() {
            Ok(mut store) => store.add(NewEntry {
                track: item.track.clone(),
                part: self.part,
                path: path.clone(),
                first: item.time,
                bytes: header_len,
            }),
            Err(_) => {
                let _ = std::fs::remove_file(&path);
                return Err(io::Error::other("store lock failed"));
            }
        };
        self.open.insert(
            item.track.clone(),
            OpenFile {
                id,
                part: self.part,
                file,
                start: item.time,
                last: item.time,
                bytes: header_len,
                params: item.params.clone(),
            },
        );
        Ok(())
    }

    fn close_track(&mut self, track: &Track) {
        if let Some(open) = self.open.remove(track) {
            if let Ok(mut store) = self.shared.store.lock() {
                store.close(open.id);
            }
            drop(open);
        }
    }

    fn close_all(&mut self) {
        let open = std::mem::take(&mut self.open);
        if let Ok(mut store) = self.shared.store.lock() {
            for file in open.values() {
                store.close(file.id);
            }
        }
        drop(open);
    }

    fn flush(&mut self) {
        let mut failed = None;
        for open in self.open.values_mut() {
            if let Err(error) = open.file.flush() {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            self.fail(StopReason::WriteError(error.to_string()));
        }
    }

    fn forget(&mut self, person: &str) {
        let track = Track::Person(person.to_owned());
        if let Some(open) = self.open.remove(&track) {
            if let Ok(mut store) = self.shared.store.lock() {
                store.close(open.id);
                store.forget_person(person);
            }
            drop(open);
        } else if let Ok(mut store) = self.shared.store.lock() {
            store.forget_person(person);
        }
    }

    fn forget_mic(&mut self) {
        if let Some(open) = self.open.remove(&Track::Mic) {
            if let Ok(mut store) = self.shared.store.lock() {
                store.close(open.id);
                store.forget_mic();
            }
            drop(open);
        } else if let Ok(mut store) = self.shared.store.lock() {
            store.forget_mic();
        }
    }

    fn forget_everyone(&mut self) {
        let people: Vec<String> = self
            .open
            .keys()
            .filter_map(|track| match track {
                Track::Person(person) => Some(person.clone()),
                _ => None,
            })
            .collect();
        for person in people {
            self.forget(&person);
        }
        if let Ok(mut store) = self.shared.store.lock() {
            store.forget_people();
        }
    }

    fn fail(&mut self, reason: StopReason) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        if let Ok(mut state) = self.shared.state.lock() {
            *state = RecorderState::Stopped(reason);
        }
        self.close_all();
        self.close_queue();
        // A change of the limits that came just before the stop.
        self.shared.evict_stopped();
    }

    /// Refuse new events and drop the waiting ones. Dropping a reply sender wakes its caller.
    fn close_queue(&self) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.closed = true;
            queue.video_dropping = false;
            queue.bytes = 0;
            queue.events.clear();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CreateStep {
    Folder,
    LockFile,
}

fn create_session_folder(base: &Path) -> io::Result<(PathBuf, File)> {
    create_session_folder_with(base, |_, _| {})
}

/// A sweep in another process may take the new folder before it is locked. `after` lets tests
/// do that.
fn create_session_folder_with(
    base: &Path,
    mut after: impl FnMut(CreateStep, &Path),
) -> io::Result<(PathBuf, File)> {
    for _ in 0..8 {
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|error| io::Error::other(error.to_string()))?;
        let name = format!("{}-{}", std::process::id(), hex16(&random));
        let dir = base.join(name);
        match create_private_dir(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
        after(CreateStep::Folder, &dir);
        let lock_path = dir.join(LOCK_NAME);
        let lock = match open_lock_file(&lock_path) {
            Ok(lock) => lock,
            // Gone, or on Windows still being deleted.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) =>
            {
                let _ = std::fs::remove_dir(&dir);
                continue;
            }
            Err(error) => {
                let _ = std::fs::remove_dir(&dir);
                return Err(error);
            }
        };
        after(CreateStep::LockFile, &dir);
        match lock.try_lock() {
            // A sweep may have removed the file between opening and locking it.
            Ok(()) if lock_path.exists() => return Ok((dir, lock)),
            Ok(()) | Err(TryLockError::WouldBlock) => {
                drop(lock);
                let _ = std::fs::remove_dir(&dir);
            }
            Err(TryLockError::Error(error)) => {
                drop(lock);
                let _ = std::fs::remove_dir(&dir);
                return Err(error);
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a replay folder",
    ))
}

fn hex16(bytes: &[u8; 8]) -> String {
    let mut out = String::with_capacity(16);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder.create(dir)?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(dir)
    }
}

fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    Ok(file)
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    struct FakeClock(AtomicU64);

    impl FakeClock {
        fn new() -> Self {
            Self(AtomicU64::new(0))
        }
    }

    impl Clock for FakeClock {
        fn now_micros(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn test_shared(queue_bytes: usize) -> Shared {
        let limits = Limits {
            queue_bytes,
            ..Limits::default()
        };
        Shared {
            base: PathBuf::new(),
            dir: PathBuf::new(),
            keep_micros: AtomicU64::new(Limits::micros(limits.keep)),
            max_total_bytes: AtomicU64::new(limits.max_total_bytes),
            limits,
            clock: Arc::new(FakeClock::new()),
            disk: Arc::new(crate::limits::OsDiskSpace),
            queue: Mutex::new(QueueState {
                events: VecDeque::new(),
                bytes: 0,
                video_dropping: false,
                forbidden: HashSet::new(),
                no_people: false,
                no_mic: false,
                closed: false,
            }),
            cv: Condvar::new(),
            store: Arc::new(Mutex::new(Store::new())),
            state: Mutex::new(RecorderState::Recording),
            stats: Mutex::new(Stats::default()),
        }
    }

    fn audio() -> CodecParams {
        CodecParams::Audio {
            sample_rate: 48_000,
            channels: 1,
        }
    }

    fn video() -> CodecParams {
        CodecParams::Video {
            width: 64,
            height: 64,
        }
    }

    #[test]
    fn queue_full_drops_video_until_keyframe_and_counts() {
        let shared = test_shared(8);
        // Fill the queue with audio.
        offer(
            &shared,
            Track::Mic,
            audio(),
            false,
            0,
            &[1, 2, 3, 4, 5, 6, 7, 8],
        );
        assert_eq!(shared.queue.lock().unwrap().bytes, 8);
        // A video keyframe that does not fit starts dropping.
        offer(&shared, Track::Video, video(), true, 0, &[0; 9]);
        assert!(shared.queue.lock().unwrap().video_dropping);
        assert_eq!(
            *shared.stats.lock().unwrap(),
            Stats {
                dropped: 1,
                dropped_queue: 1
            }
        );
        // Non-keyframes are dropped while the flag is set.
        offer(&shared, Track::Video, video(), false, 0, &[0; 2]);
        assert_eq!(shared.stats.lock().unwrap().dropped, 2);
        // Drain the queue so a keyframe fits; it clears the flag and is queued.
        {
            let mut queue = shared.queue.lock().unwrap();
            queue.events.clear();
            queue.bytes = 0;
        }
        offer(&shared, Track::Video, video(), false, 0, &[0; 2]);
        assert_eq!(shared.stats.lock().unwrap().dropped, 3);
        offer(&shared, Track::Video, video(), true, 0, &[0; 2]);
        assert!(!shared.queue.lock().unwrap().video_dropping);
        assert_eq!(shared.queue.lock().unwrap().bytes, 2);
        // An audio packet that does not fit is dropped and counted.
        offer(&shared, Track::Mic, audio(), false, 0, &[0; 9]);
        assert_eq!(shared.stats.lock().unwrap().dropped, 4);
        assert_eq!(shared.stats.lock().unwrap().dropped_queue, 4);
    }

    #[test]
    fn forget_drains_the_queue_for_one_person() {
        let shared = test_shared(1024);
        let alice = Track::Person("alice".into());
        offer(&shared, alice.clone(), audio(), false, 0, &[1; 10]);
        offer(&shared, Track::Mic, audio(), false, 0, &[2; 10]);
        offer(&shared, alice.clone(), audio(), false, 0, &[3; 10]);
        {
            let mut queue = shared.queue.lock().unwrap();
            drain_person(&mut queue, "alice");
            assert_eq!(queue.bytes, 10);
            assert_eq!(queue.events.len(), 1);
        }
        // Future pushes for the person are refused; another track still records.
        offer(&shared, alice, audio(), false, 0, &[4; 10]);
        assert_eq!(shared.queue.lock().unwrap().events.len(), 1);
        offer(&shared, Track::Mic, audio(), false, 0, &[5; 10]);
        assert_eq!(shared.queue.lock().unwrap().bytes, 20);
    }

    #[test]
    fn an_oversized_video_frame_drops_to_the_next_keyframe() {
        let shared = test_shared(2 * MAX_RECORD_BYTES);
        let huge = vec![0; MAX_RECORD_BYTES + 1];
        offer(&shared, Track::Video, video(), true, 0, &[1]);
        offer(&shared, Track::Video, video(), false, 1, &huge);
        offer(&shared, Track::Video, video(), false, 2, &[2]);
        assert_eq!(shared.queue.lock().unwrap().events.len(), 1);
        assert_eq!(shared.stats.lock().unwrap().dropped, 2);
        offer(&shared, Track::Video, video(), true, 3, &[3]);
        assert_eq!(shared.queue.lock().unwrap().events.len(), 2);
        // Audio has no such chain.
        offer(&shared, Track::Mic, audio(), false, 4, &huge);
        offer(&shared, Track::Video, video(), false, 5, &[4]);
        assert_eq!(shared.queue.lock().unwrap().events.len(), 3);
    }

    const PATIENCE: Duration = Duration::from_secs(10);

    fn wait_until(what: impl Fn() -> bool) {
        let end = Instant::now() + PATIENCE;
        while !what() {
            assert!(Instant::now() < end, "waited too long");
            std::thread::yield_now();
        }
    }

    /// Free space that can hold the writer: it asks before each write.
    #[derive(Default)]
    struct Gate {
        /// Calls still let through (`None`: all), and calls now waiting.
        state: Mutex<(Option<u32>, u32)>,
        cv: Condvar,
    }

    impl Gate {
        fn set(&self, permits: Option<u32>) {
            self.state.lock().unwrap().0 = permits;
            self.cv.notify_all();
        }
    }

    impl DiskSpace for Gate {
        fn free_bytes(&self, _path: &Path) -> io::Result<u64> {
            let mut state = self.state.lock().unwrap();
            state.1 += 1;
            let (mut state, _) = self
                .cv
                .wait_timeout_while(state, 2 * PATIENCE, |s| s.0 == Some(0))
                .unwrap();
            state.1 -= 1;
            state.0 = state.0.map(|n| n.saturating_sub(1));
            Ok(u64::MAX)
        }
    }

    /// A recorder whose writer is held inside its first write.
    fn held_writer(name: &str) -> (Arc<Recorder>, Arc<Gate>, PathBuf) {
        let base = test_dir(name);
        let gate = Arc::new(Gate::default());
        let limits = Limits {
            free_check_interval: Duration::ZERO,
            ..Limits::default()
        };
        let recorder =
            Recorder::open_with(&base, limits, Arc::new(FakeClock::new()), gate.clone()).unwrap();
        gate.set(Some(0));
        recorder.push_audio(0, Track::Mic, 48_000, 1, b"a");
        wait_until(|| gate.state.lock().unwrap().1 == 1);
        (Arc::new(recorder), gate, base)
    }

    fn waiting_events(recorder: &Recorder) -> usize {
        recorder.shared.queue.lock().unwrap().events.len()
    }

    /// Run `call` on another thread; the receiver hears when it returns.
    fn spawn_call(
        recorder: &Arc<Recorder>,
        call: impl FnOnce(&Recorder) + Send + 'static,
    ) -> mpsc::Receiver<()> {
        let recorder = Arc::clone(recorder);
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            call(&recorder);
            let _ = sender.send(());
        });
        receiver
    }

    #[test]
    fn forget_goes_ahead_of_the_waiting_records() {
        let (recorder, gate, base) = held_writer("forget-front");
        recorder.push_audio(1, Track::Mic, 48_000, 1, b"b");
        recorder.push_audio(2, Track::Mic, 48_000, 1, b"c");
        let done = spawn_call(&recorder, |r| r.forget("alice"));
        wait_until(|| waiting_events(&recorder) == 3);
        // Only the write in hand may finish.
        gate.set(Some(1));
        let result = done.recv_timeout(PATIENCE / 2);
        gate.set(None);
        result.expect("forget waited behind the queue");
        drop(recorder);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_call_queued_behind_stop_is_answered() {
        let (recorder, gate, base) = held_writer("stop-race");
        let stopped = spawn_call(&recorder, Recorder::stop);
        wait_until(|| waiting_events(&recorder) == 1);
        let snapshot = spawn_call(&recorder, |r| drop(r.snapshot()));
        wait_until(|| waiting_events(&recorder) == 2);
        gate.set(None);
        stopped.recv_timeout(PATIENCE).expect("stop hung");
        snapshot.recv_timeout(PATIENCE / 2).expect("snapshot hung");
        let _ = std::fs::remove_dir_all(base);
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("semaphore-replay-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// What a sweep in another process does to a folder it finds before the lock is held.
    fn creator_survives(at: CreateStep, take: fn(&Path)) {
        let base = test_dir(&format!("create-{at:?}"));
        let mut taken = None;
        let (dir, _lock) = create_session_folder_with(&base, |step, dir| {
            if step == at && taken.is_none() {
                take(dir);
                taken = Some(dir.to_path_buf());
            }
        })
        .unwrap();
        assert!(dir.join(LOCK_NAME).exists());
        assert_ne!(Some(dir), taken);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_folder_swept_before_its_lock_file_is_made_again() {
        creator_survives(CreateStep::Folder, |dir| {
            std::fs::remove_dir(dir).unwrap();
        });
    }

    #[test]
    fn a_folder_swept_before_it_is_locked_is_made_again() {
        creator_survives(CreateStep::LockFile, |dir| {
            std::fs::remove_file(dir.join(LOCK_NAME)).unwrap();
            std::fs::remove_dir(dir).unwrap();
        });
    }
}

//! The shared file table, snapshot handles, the record reader and crash sweep.

use crate::format::{FileReader, Record, Track};

use std::fmt;
use std::fs::{DirEntry, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(crate) const LOCK_NAME: &str = "lock";

/// The session folder's lock. The last holder removes the lock file and the folder.
pub(crate) struct FolderLock {
    dir: PathBuf,
    lock: Option<File>,
}

impl FolderLock {
    pub fn new(dir: PathBuf, lock: File) -> Arc<Self> {
        Arc::new(Self {
            dir,
            lock: Some(lock),
        })
    }
}

impl Drop for FolderLock {
    fn drop(&mut self) {
        drop(self.lock.take());
        let _ = std::fs::remove_file(self.dir.join(LOCK_NAME));
        let _ = std::fs::remove_dir(&self.dir);
    }
}

/// One file in a snapshot: where it is and the time range it covers.
#[derive(Clone, PartialEq, Eq)]
pub struct FileSpan {
    pub file: PathBuf,
    pub first: u64,
    pub last: u64,
}

/// The path is left out: it names the user's folder and, for a voice, the person.
impl fmt::Debug for FileSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSpan")
            .field("first", &self.first)
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

/// The files of one track in a snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackFiles {
    pub track: Track,
    pub files: Vec<FileSpan>,
}

#[derive(Clone)]
pub(crate) struct HeldFile {
    pub id: u64,
    pub track: Track,
    pub path: PathBuf,
    pub first: u64,
    pub last: u64,
    /// The file's length when the snapshot was taken.
    pub bytes: u64,
}

struct FileEntry {
    id: u64,
    track: Track,
    part: u32,
    path: PathBuf,
    first: u64,
    last: u64,
    bytes: u64,
    holders: usize,
    pending_delete: bool,
    active: bool,
}

pub(crate) struct Store {
    entries: Vec<FileEntry>,
    next_id: u64,
    /// The part now being recorded.
    pub part: u32,
    /// Voices' files whose delete failed. In no snapshot or clip any more.
    undeleted: Vec<PathBuf>,
}

impl Store {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
            part: 0,
            undeleted: Vec::new(),
        }
    }

    pub fn add(&mut self, entry: NewEntry) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.entries.push(FileEntry {
            id,
            track: entry.track,
            part: entry.part,
            path: entry.path,
            first: entry.first,
            last: entry.first,
            bytes: entry.bytes,
            holders: 0,
            pending_delete: false,
            active: true,
        });
        id
    }

    pub fn update(&mut self, id: u64, last: u64, bytes: u64) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.last = last;
            entry.bytes = bytes;
        }
    }

    pub fn close(&mut self, id: u64) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.active = false;
        }
    }

    pub fn contains(&self, id: u64) -> bool {
        self.entries.iter().any(|e| e.id == id)
    }

    /// The newest part that still has files.
    pub fn latest_part(&self) -> Option<u32> {
        let live = self.entries.iter().filter(|e| !e.pending_delete);
        live.map(|e| e.part).max()
    }

    /// Bytes that count against the size limit: not files that only wait for a snapshot.
    pub fn total_bytes(&self) -> u64 {
        let live = self.entries.iter().filter(|e| !e.pending_delete);
        live.map(|e| e.bytes).sum()
    }

    pub fn video_span(&self, part: u32) -> Option<(u64, u64)> {
        let video = || {
            self.entries.iter().filter(move |e| {
                e.part == part && !e.pending_delete && matches!(e.track, Track::Video)
            })
        };
        let first = video().map(|e| e.first).min()?;
        Some((first, video().map(|e| e.last).max()?))
    }

    pub fn take_snapshot(&mut self, part: u32) -> Vec<HeldFile> {
        let mut held: Vec<HeldFile> = self
            .entries
            .iter_mut()
            .filter(|e| e.part == part && !e.pending_delete)
            .map(|e| {
                e.holders += 1;
                HeldFile {
                    id: e.id,
                    track: e.track.clone(),
                    path: e.path.clone(),
                    first: e.first,
                    last: e.last,
                    bytes: e.bytes,
                }
            })
            .collect();
        held.sort_by_key(|h| (h.first, h.id));
        held
    }

    pub fn release(&mut self, ids: &[u64]) {
        for &id in ids {
            let Some(pos) = self.entries.iter().position(|e| e.id == id) else {
                continue;
            };
            if self.entries[pos].holders > 0 {
                self.entries[pos].holders -= 1;
            }
            if self.entries[pos].holders == 0 && self.entries[pos].pending_delete {
                let entry = self.entries.remove(pos);
                let _ = std::fs::remove_file(&entry.path);
            }
        }
    }

    fn remove_entry(&mut self, pos: usize) {
        let entry = self.entries.remove(pos);
        let _ = std::fs::remove_file(&entry.path);
    }

    /// The time of the last record written, 0 with no file.
    pub fn newest(&self) -> u64 {
        self.entries.iter().map(|e| e.last).max().unwrap_or(0)
    }

    /// Drop closed files older than `keep_micros`. A held file is marked for deletion instead.
    pub fn evict_age(&mut self, now: u64, keep_micros: u64) {
        let cutoff = now.saturating_sub(keep_micros);
        let mut order: Vec<(u64, u64)> = self
            .entries
            .iter()
            .filter(|e| !e.active && !e.pending_delete && e.last < cutoff)
            .map(|e| (e.first, e.id))
            .collect();
        order.sort_unstable();
        for (_, id) in order {
            let Some(pos) = self.entries.iter().position(|e| e.id == id) else {
                continue;
            };
            if self.entries[pos].holders > 0 {
                self.entries[pos].pending_delete = true;
            } else {
                self.remove_entry(pos);
            }
        }
    }

    /// Delete the oldest inactive files until the total is at most `max_bytes`. A held file is
    /// marked for deletion and the next oldest is tried.
    pub fn evict_size(&mut self, max_bytes: u64) {
        loop {
            if self.total_bytes() <= max_bytes {
                return;
            }
            let next = self
                .entries
                .iter()
                .filter(|e| !e.active && !e.pending_delete)
                .min_by_key(|e| (e.first, e.id))
                .map(|e| e.id);
            let Some(id) = next else {
                return;
            };
            let pos = self
                .entries
                .iter()
                .position(|e| e.id == id)
                .expect("id came from the same table");
            if self.entries[pos].holders > 0 {
                self.entries[pos].pending_delete = true;
            } else {
                self.remove_entry(pos);
            }
        }
    }

    /// Remove every file of one person, held or not.
    pub fn forget_person(&mut self, person: &str) {
        let person = Track::Person(person.to_owned());
        self.forget_where(|track| *track == person);
    }

    /// Remove every file of the user's microphone, held or not.
    pub fn forget_mic(&mut self) {
        self.forget_where(|track| *track == Track::Mic);
    }

    /// Remove every file of every other person, held or not.
    pub fn forget_people(&mut self) {
        self.forget_where(|track| matches!(track, Track::Person(_)));
    }

    fn forget_where(&mut self, goes: impl Fn(&Track) -> bool) {
        let mut remaining = Vec::with_capacity(self.entries.len());
        for entry in self.entries.drain(..) {
            if goes(&entry.track) {
                if let Err(error) = delete(&entry.path) {
                    log::warn!("replay: a voice's file wasn't deleted, trying again: {error}");
                    self.undeleted.push(entry.path);
                }
            } else {
                remaining.push(entry);
            }
        }
        self.entries = remaining;
    }

    /// Tries the deletes that failed again. `true` once nothing is left to delete.
    pub fn retry_deletes(&mut self) -> bool {
        self.undeleted.retain(|path| delete(path).is_err());
        self.undeleted.is_empty()
    }

    /// Delete every file that is not held; held files go when their snapshot drops.
    pub fn cleanup_stop(&mut self) {
        self.retry_deletes();
        let mut remaining = Vec::with_capacity(self.entries.len());
        for mut entry in self.entries.drain(..) {
            if entry.holders == 0 {
                let _ = std::fs::remove_file(&entry.path);
            } else {
                entry.active = false;
                entry.pending_delete = true;
                remaining.push(entry);
            }
        }
        self.entries = remaining;
    }
}

/// Deleting what is already gone is no failure.
fn delete(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub(crate) struct NewEntry {
    pub track: Track,
    pub part: u32,
    pub path: PathBuf,
    pub first: u64,
    pub bytes: u64,
}

/// Whose sound a range of a recording holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sounds {
    pub share: bool,
    pub mic: bool,
    pub people: Vec<String>,
}

/// A handle to the latest part's files as they were when [`crate::Recorder::snapshot`] was called.
///
/// Files stay on disk while a snapshot lives, through rolling and stop. Dropping the snapshot
/// deletes files that are no longer needed.
pub struct Snapshot {
    store: Arc<Mutex<Store>>,
    folder: Arc<FolderLock>,
    held: Vec<HeldFile>,
}

impl Snapshot {
    pub(crate) fn new(
        store: Arc<Mutex<Store>>,
        folder: Arc<FolderLock>,
        held: Vec<HeldFile>,
    ) -> Self {
        Self {
            store,
            folder,
            held,
        }
    }

    /// Whose sound there is from `start_us` to `end_us`: the share's, the microphone's and which
    /// people's, by id.
    pub fn sounds_in(&self, start_us: u64, end_us: u64) -> Sounds {
        let heard = |track: &Track| {
            self.records(track, start_us)
                .next()
                .is_some_and(|record| record.time < end_us)
        };
        let mut sounds = Sounds::default();
        for files in self.tracks() {
            match &files.track {
                Track::Video => {}
                Track::ShareSound => sounds.share = heard(&files.track),
                Track::Mic => sounds.mic = heard(&files.track),
                Track::Person(id) => {
                    if heard(&files.track) {
                        sounds.people.push(id.clone());
                    }
                }
            }
        }
        sounds.people.sort();
        sounds
    }

    /// The files of one track, oldest first. Empty when the track has no files or a person was
    /// forgotten after the snapshot.
    pub fn files(&self, track: &Track) -> Vec<FileSpan> {
        let store = self.store.lock().unwrap();
        self.held
            .iter()
            .filter(|h| h.track == *track && store.contains(h.id))
            .map(|h| FileSpan {
                file: h.path.clone(),
                first: h.first,
                last: h.last,
            })
            .collect()
    }

    /// The size of the picture's and the share sound's files that have anything between the two
    /// times: no clip of that range with no voices is larger.
    pub fn share_bytes_between(&self, start: u64, end: u64) -> u64 {
        let store = self.store.lock().unwrap();
        self.held
            .iter()
            .filter(|h| matches!(h.track, Track::Video | Track::ShareSound))
            .filter(|h| h.last >= start && h.first <= end && store.contains(h.id))
            .map(|h| h.bytes)
            .sum()
    }

    /// The track's files still held, oldest first, each with how far to read it and the time
    /// of its first and last record.
    pub(crate) fn held_files(&self, track: &Track) -> Vec<(PathBuf, u64, u64, u64)> {
        let store = self.store.lock().unwrap();
        self.held
            .iter()
            .filter(|h| h.track == *track && store.contains(h.id))
            .map(|h| (h.path.clone(), h.bytes, h.first, h.last))
            .collect()
    }

    /// Every track still in the snapshot, with its files.
    pub fn tracks(&self) -> Vec<TrackFiles> {
        let store = self.store.lock().unwrap();
        let mut tracks: Vec<Track> = Vec::new();
        for held in &self.held {
            if store.contains(held.id) && !tracks.contains(&held.track) {
                tracks.push(held.track.clone());
            }
        }
        drop(store);
        tracks
            .into_iter()
            .map(|track| TrackFiles {
                files: self.files(&track),
                track,
            })
            .collect()
    }

    /// Iterate the track's records in time order from `from`. For video the reader starts at the
    /// keyframe at or before `from`.
    pub fn records(&self, track: &Track, from: u64) -> RecordReader {
        let store = self.store.lock().unwrap();
        let (files, spans): (Vec<_>, Vec<_>) = self
            .held
            .iter()
            .filter(|h| h.track == *track && store.contains(h.id))
            .map(|h| ((h.path.clone(), h.bytes), (h.first, h.last)))
            .unzip();
        drop(store);
        RecordReader::new(files, &spans, matches!(track, Track::Video), from)
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let ids: Vec<u64> = self.held.iter().map(|h| h.id).collect();
        self.store.lock().unwrap().release(&ids);
        let _ = &self.folder;
    }
}

/// Iterates one track's records across snapshot files in time order. Stops cleanly at a torn or
/// corrupt record.
pub struct RecordReader {
    /// Each file and how far to read it.
    files: Vec<(PathBuf, u64)>,
    video: bool,
    from: u64,
    file_index: usize,
    skip: usize,
    cursor: Option<FileReader>,
    done: bool,
}

impl RecordReader {
    fn new(files: Vec<(PathBuf, u64)>, spans: &[(u64, u64)], video: bool, from: u64) -> Self {
        let mut reader = Self {
            files,
            video,
            from,
            file_index: 0,
            skip: 0,
            cursor: None,
            done: false,
        };
        if video {
            match find_video_start(&reader.files, spans, from) {
                Some((file_index, skip)) => {
                    reader.file_index = file_index;
                    reader.skip = skip;
                }
                None => reader.done = true,
            }
        }
        reader
    }
}

impl Iterator for RecordReader {
    type Item = Record;

    fn next(&mut self) -> Option<Record> {
        loop {
            if self.done {
                return None;
            }
            if self.cursor.is_none() {
                let Some((path, len)) = self.files.get(self.file_index) else {
                    self.done = true;
                    return None;
                };
                match FileReader::open_upto(path, *len) {
                    Ok(mut cursor) => {
                        while self.skip > 0 {
                            if cursor.next_meta().is_none() {
                                break;
                            }
                            self.skip -= 1;
                        }
                        self.cursor = Some(cursor);
                    }
                    Err(_) => {
                        self.file_index += 1;
                        continue;
                    }
                }
            }
            let record = self.cursor.as_mut().and_then(|c| c.next_record());
            match record {
                Some(record) => {
                    if !self.video && record.time < self.from {
                        continue;
                    }
                    return Some(record);
                }
                None => {
                    self.cursor = None;
                    self.file_index += 1;
                    self.skip = 0;
                    if self.file_index >= self.files.len() {
                        self.done = true;
                    }
                }
            }
        }
    }
}

/// (file index, record index) of the keyframe to start a video read from. `spans` are the times
/// each file was written with; a keyframe stamped outside its file's is damage.
fn find_video_start(
    files: &[(PathBuf, u64)],
    spans: &[(u64, u64)],
    from: u64,
) -> Option<(usize, usize)> {
    let mut first_keyframe = None;
    let mut last_before = None;
    for (file_index, ((path, len), &(first, last))) in files.iter().zip(spans).enumerate() {
        let Ok(mut reader) = FileReader::open_upto(path, *len) else {
            continue;
        };
        let mut record_index = 0usize;
        while let Some((time, keyframe)) = reader.next_meta() {
            if keyframe && (first..=last).contains(&time) {
                if first_keyframe.is_none() {
                    first_keyframe = Some((file_index, record_index));
                }
                if time <= from {
                    last_before = Some((file_index, record_index));
                }
            }
            record_index += 1;
        }
    }
    last_before.or(first_keyframe)
}

/// Delete session folders in `base` whose lock is not held, or that have no lock file. A folder
/// with an entry that is not ours, or whose name is not a session name, is left alone.
pub fn sweep(base: &Path) -> io::Result<()> {
    let entries = match std::fs::read_dir(base) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    sweep_entries(entries, |_| {});
    Ok(())
}

/// `before_delete` lets tests look at a folder just before its files go.
fn sweep_entries(
    entries: impl Iterator<Item = io::Result<DirEntry>>,
    mut before_delete: impl FnMut(&Path),
) {
    // One entry that can't be read must not keep the others.
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if !entry.file_name().to_str().is_some_and(is_session_name) {
            continue;
        }
        sweep_folder(&entry.path(), &mut before_delete);
    }
}

fn sweep_folder(dir: &Path, before_delete: &mut impl FnMut(&Path)) {
    let Some(files) = our_recordings(dir) else {
        return;
    };
    let lock_path = dir.join(LOCK_NAME);
    // Held until the folder is gone: its creator waits for the lock, then finds the file missing.
    let lock = match OpenOptions::new().read(true).write(true).open(&lock_path) {
        Ok(lock) if lock.try_lock().is_ok() => Some(lock),
        Ok(_) => return,
        // No lock file: a clean-up that stopped halfway, or a folder being made right now. The
        // lock comes before any recording, so look again after the listing above.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if lock_path.exists() {
                return;
            }
            None
        }
        Err(_) => return,
    };
    before_delete(dir);
    for path in &files {
        let _ = std::fs::remove_file(path);
    }
    if lock.is_some() {
        let _ = std::fs::remove_file(&lock_path);
    }
    // Fails, harmlessly, if the folder is not empty.
    let _ = std::fs::remove_dir(dir);
}

/// The recordings in a folder, or `None` when it holds anything that is not ours.
fn our_recordings(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut files = Vec::new();
    for item in std::fs::read_dir(dir).ok()? {
        let item = item.ok()?;
        if !item.file_type().ok()?.is_file() {
            return None;
        }
        let name = item.file_name();
        let name = name.to_str()?;
        if name == LOCK_NAME {
            continue;
        }
        if !is_track_file_name(name) {
            return None;
        }
        files.push(item.path());
    }
    Some(files)
}

fn is_session_name(name: &str) -> bool {
    let Some((pid, random)) = name.split_once('-') else {
        return false;
    };
    if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    random.len() == 16
        && random
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn is_track_file_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".rec") else {
        return false;
    };
    for prefix in ["v-", "s-", "m-"] {
        if let Some(rest) = stem.strip_prefix(prefix) {
            return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
        }
    }
    if let Some(rest) = stem.strip_prefix("p-") {
        let Some((component, number)) = rest.rsplit_once('-') else {
            return false;
        };
        if component.is_empty() || number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
        return component
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_file_names() {
        for good in [
            "v-0.rec",
            "s-12.rec",
            "m-3.rec",
            "p-alice-1.rec",
            "p-a_b2c-0.rec",
            "p-_h0123456789abcdef0123456789abcdef-4.rec",
        ] {
            assert!(is_track_file_name(good), "{good}");
        }
        for bad in [
            "v-.rec",
            "x-0.rec",
            "p--1.rec",
            "p-a-b-.rec",
            "p-a-1.txt",
            "p-a b-1.rec",
        ] {
            assert!(!is_track_file_name(bad), "{bad}");
        }
    }

    #[test]
    fn session_names() {
        assert!(is_session_name("123-0123456789abcdef"));
        assert!(!is_session_name("123-0123456789ABCDEF"));
        assert!(!is_session_name("abc-0123456789abcdef"));
        assert!(!is_session_name("123-xyz"));
    }

    #[test]
    fn eviction_skips_held_files_until_released() {
        let mut store = Store::new();
        let dir =
            std::env::temp_dir().join(format!("semaphore-replay-store-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut paths = Vec::new();
        for n in 0..3u64 {
            let path = dir.join(format!("v-{n}.rec"));
            std::fs::write(&path, b"x").unwrap();
            let id = store.add(NewEntry {
                track: Track::Video,
                part: 0,
                path: path.clone(),
                first: n * 10,
                bytes: 10,
            });
            assert_eq!(id, n + 1);
            store.close(id);
            paths.push(path);
        }
        let held = store.take_snapshot(0);
        assert_eq!(held.len(), 3);
        let ids: Vec<u64> = held.iter().map(|h| h.id).collect();
        store.evict_size(15);
        assert!(paths[0].exists() && paths[1].exists() && paths[2].exists());
        store.release(&ids[..1]);
        assert!(!paths[0].exists());
        assert!(paths[1].exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn forget_removes_held_files() {
        let mut store = Store::new();
        let dir =
            std::env::temp_dir().join(format!("semaphore-replay-store2-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("p-alice-0.rec");
        std::fs::write(&path, b"x").unwrap();
        let id = store.add(NewEntry {
            track: Track::Person("alice".into()),
            part: 0,
            path: path.clone(),
            first: 0,
            bytes: 1,
        });
        let held = store.take_snapshot(0);
        assert_eq!(held.len(), 1);
        store.forget_person("alice");
        assert!(!path.exists());
        assert!(!store.contains(id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_voice_file_that_cannot_be_deleted_is_tried_again() {
        let mut store = Store::new();
        let dir =
            std::env::temp_dir().join(format!("semaphore-replay-store3-{}", std::process::id()));
        // A folder where the file should be: deleting it as a file fails.
        let path = dir.join("p-alice-0.rec");
        std::fs::create_dir_all(&path).unwrap();
        let id = store.add(NewEntry {
            track: Track::Person("alice".into()),
            part: 0,
            path: path.clone(),
            first: 0,
            bytes: 1,
        });
        store.forget_person("alice");
        assert!(!store.contains(id), "it is in no clip");
        assert!(!store.retry_deletes(), "still there");
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, b"x").unwrap();
        assert!(store.retry_deletes());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sweep_holds_the_lock_while_it_deletes_and_skips_unreadable_entries() {
        let base =
            std::env::temp_dir().join(format!("semaphore-replay-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("999999-aaaaaaaaaaaaaaaa");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(LOCK_NAME), b"").unwrap();
        std::fs::write(dir.join("v-0.rec"), b"x").unwrap();
        let unreadable = std::iter::once(Err(io::Error::other("unreadable")));
        let mut seen = 0;
        sweep_entries(unreadable.chain(std::fs::read_dir(&base).unwrap()), |dir| {
            let lock = File::open(dir.join(LOCK_NAME)).unwrap();
            assert!(lock.try_lock().is_err(), "the sweep let go of the lock");
            seen += 1;
        });
        assert_eq!(seen, 1);
        assert!(!dir.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}

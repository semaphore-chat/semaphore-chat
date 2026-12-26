//! The shared file table, snapshot handles, the record reader and crash sweep.

use crate::format::{FileReader, Record, Track};

use std::fs::{File, OpenOptions};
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSpan {
    pub file: PathBuf,
    pub first: u64,
    pub last: u64,
}

/// The files of one track in a snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackFiles {
    pub track: Track,
    pub files: Vec<FileSpan>,
}

#[derive(Debug, Clone)]
pub(crate) struct HeldFile {
    pub id: u64,
    pub track: Track,
    pub path: PathBuf,
    pub first: u64,
    pub last: u64,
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
}

impl Store {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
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

    pub fn total_bytes(&self) -> u64 {
        self.entries.iter().map(|e| e.bytes).sum()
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

    /// Drop files older than `keep_micros`, keeping the newest file and active files. A held file
    /// is marked for deletion instead.
    pub fn evict_age(&mut self, now: u64, keep_micros: u64) {
        let cutoff = now.saturating_sub(keep_micros);
        let cutoff_id = self
            .entries
            .iter()
            .max_by_key(|e| (e.last, e.id))
            .map(|e| e.id);
        let mut order: Vec<(u64, u64)> = self
            .entries
            .iter()
            .filter(|e| {
                !e.active && !e.pending_delete && e.last < cutoff && Some(e.id) != cutoff_id
            })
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
        let track = Track::Person(person.to_owned());
        let mut remaining = Vec::with_capacity(self.entries.len());
        for entry in self.entries.drain(..) {
            if entry.track == track {
                let _ = std::fs::remove_file(&entry.path);
            } else {
                remaining.push(entry);
            }
        }
        self.entries = remaining;
    }

    /// Delete every file that is not held; held files go when their snapshot drops.
    pub fn cleanup_stop(&mut self) {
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

pub(crate) struct NewEntry {
    pub track: Track,
    pub part: u32,
    pub path: PathBuf,
    pub first: u64,
    pub bytes: u64,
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
        let files = self
            .files(track)
            .into_iter()
            .map(|span| span.file)
            .collect();
        RecordReader::new(files, matches!(track, Track::Video), from)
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
    files: Vec<PathBuf>,
    video: bool,
    from: u64,
    file_index: usize,
    skip: usize,
    cursor: Option<FileReader>,
    done: bool,
}

impl RecordReader {
    fn new(files: Vec<PathBuf>, video: bool, from: u64) -> Self {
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
            match find_video_start(&reader.files, from) {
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
                let Some(path) = self.files.get(self.file_index) else {
                    self.done = true;
                    return None;
                };
                match FileReader::open(path) {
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

/// (file index, record index) of the keyframe to start a video read from.
fn find_video_start(files: &[PathBuf], from: u64) -> Option<(usize, usize)> {
    let mut first_keyframe = None;
    let mut last_before = None;
    for (file_index, path) in files.iter().enumerate() {
        let Ok(mut reader) = FileReader::open(path) else {
            continue;
        };
        let mut record_index = 0usize;
        while let Some((time, keyframe)) = reader.next_meta() {
            if keyframe {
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

/// Delete session folders in `base` whose lock is not held. A folder with an entry that is not
/// ours, or whose name is not a session name, is left alone.
pub fn sweep(base: &Path) -> io::Result<()> {
    let entries = match std::fs::read_dir(base) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if !file_type.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !is_session_name(&name) {
            continue;
        }
        let dir = entry.path();
        if !folder_is_ours(&dir) {
            continue;
        }
        let lock_path = dir.join(LOCK_NAME);
        let Ok(lock) = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
        else {
            continue;
        };
        match lock.try_lock() {
            Ok(()) => {}
            Err(_) => continue,
        }
        drop(lock);
        let Ok(contents) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names = Vec::new();
        for item in contents.flatten() {
            names.push(item.path());
        }
        for path in &names {
            let _ = std::fs::remove_file(path);
        }
        let _ = std::fs::remove_dir(&dir);
    }
    Ok(())
}

fn folder_is_ours(dir: &Path) -> bool {
    let Ok(contents) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut found_lock = false;
    for item in contents {
        let Ok(item) = item else {
            return false;
        };
        if !item.file_type().map(|t| t.is_file()).unwrap_or(false) {
            return false;
        }
        let Some(name) = item.file_name().to_str().map(str::to_owned) else {
            return false;
        };
        if name == LOCK_NAME {
            found_lock = true;
        } else if !is_track_file_name(&name) {
            return false;
        }
    }
    found_lock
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
}

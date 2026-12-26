use semaphore_replay::{
    Clock, DiskSpace, Error, Limits, Recorder, RecorderState, StopReason, Track, sweep,
};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const SECOND: u64 = 1_000_000;
const GB: u64 = 1_000_000_000;

struct FakeClock(AtomicU64);

impl FakeClock {
    fn new() -> Self {
        Self(AtomicU64::new(0))
    }
    fn set(&self, micros: u64) {
        self.0.store(micros, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_micros(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct FakeDisk(AtomicU64);

impl FakeDisk {
    fn new(bytes: u64) -> Self {
        Self(AtomicU64::new(bytes))
    }
    fn set(&self, bytes: u64) {
        self.0.store(bytes, Ordering::SeqCst);
    }
}

impl DiskSpace for FakeDisk {
    fn free_bytes(&self, _path: &Path) -> io::Result<u64> {
        Ok(self.0.load(Ordering::SeqCst))
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "semaphore-replay-{name}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn start(base: &Path, limits: Limits) -> (Recorder, Arc<FakeClock>, Arc<FakeDisk>) {
    let clock = Arc::new(FakeClock::new());
    let disk = Arc::new(FakeDisk::new(10 * GB));
    let recorder = Recorder::open_with(
        base,
        limits,
        clock.clone() as Arc<dyn Clock>,
        disk.clone() as Arc<dyn DiskSpace>,
    )
    .unwrap();
    (recorder, clock, disk)
}

fn session_dirs(base: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(base)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

#[test]
fn rolls_video_and_audio_by_recording_time() {
    let temp = TempDir::new("roll");
    let limits = Limits {
        roll_interval: Duration::from_secs(30),
        ..Limits::default()
    };
    let (recorder, clock, _disk) = start(&temp.path, limits);

    clock.set(0);
    recorder.push_video(320, 180, true, b"v0");
    clock.set(10 * SECOND);
    recorder.push_video(320, 180, false, b"v1");
    clock.set(31 * SECOND);
    recorder.push_video(320, 180, false, b"before-keyframe");
    recorder.push_audio(Track::Mic, 48_000, 1, b"a0");
    clock.set(32 * SECOND);
    recorder.push_video(320, 180, true, b"v2");
    clock.set(62 * SECOND);
    recorder.push_audio(Track::Mic, 48_000, 1, b"a1");

    let snapshot = recorder.snapshot().unwrap();
    let video = snapshot.files(&Track::Video);
    assert_eq!(video.len(), 2);
    assert_eq!(video[0].first, 0);
    assert_eq!(video[0].last, 10 * SECOND);
    assert_eq!(video[1].first, 32 * SECOND);
    assert_eq!(video[1].last, 32 * SECOND);
    let mic = snapshot.files(&Track::Mic);
    assert_eq!(mic.len(), 2);
    assert_eq!(mic[0].first, 31 * SECOND);
    assert_eq!(mic[1].first, 62 * SECOND);
    assert_eq!(recorder.stats().dropped, 1);
    assert_eq!(recorder.stats().dropped_queue, 0);
}

#[test]
fn video_file_starts_at_a_keyframe() {
    let temp = TempDir::new("keyframe");
    let (recorder, clock, _disk) = start(&temp.path, Limits::default());
    clock.set(0);
    recorder.push_video(640, 360, false, b"no-keyframe-yet");
    assert!(recorder.snapshot().is_none());
    assert_eq!(recorder.stats().dropped, 1);

    clock.set(SECOND);
    recorder.push_video(640, 360, true, b"keyframe");
    let snapshot = recorder.snapshot().unwrap();
    let files = snapshot.files(&Track::Video);
    assert_eq!(files.len(), 1);
    let records: Vec<_> = snapshot.records(&Track::Video, 0).collect();
    assert_eq!(records.len(), 1);
    assert!(records[0].keyframe);
    assert_eq!(records[0].data, b"keyframe");
}

#[test]
fn video_size_change_starts_a_new_part_and_latest_snapshot_only() {
    let temp = TempDir::new("part");
    let (recorder, clock, _disk) = start(&temp.path, Limits::default());
    clock.set(0);
    recorder.push_video(320, 180, true, b"small");
    let old = recorder.snapshot().unwrap();
    assert_eq!(old.files(&Track::Video).len(), 1);

    clock.set(SECOND);
    recorder.push_video(640, 360, true, b"large");
    let latest = recorder.snapshot().unwrap();
    let files = latest.files(&Track::Video);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].first, SECOND);
    assert_ne!(files[0].file, old.files(&Track::Video)[0].file);
    assert_eq!(latest.tracks().len(), 1);
    let records: Vec<_> = latest.records(&Track::Video, 0).collect();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].data, b"large");
    assert!(old.files(&Track::Video)[0].file.exists());
}

#[test]
fn age_eviction_removes_oldest_files() {
    let temp = TempDir::new("age");
    let limits = Limits {
        keep: Duration::from_secs(1),
        roll_interval: Duration::from_secs(1),
        ..Limits::default()
    };
    let (recorder, clock, _disk) = start(&temp.path, limits);
    clock.set(0);
    recorder.push_video(8, 8, true, b"a");
    let first = recorder.snapshot().unwrap();
    let first_name = first.files(&Track::Video)[0].file.clone();
    drop(first);

    clock.set(2 * SECOND);
    recorder.push_video(8, 8, true, b"b");
    let after_two = recorder.snapshot().unwrap();
    let names: Vec<PathBuf> = after_two
        .files(&Track::Video)
        .into_iter()
        .map(|span| span.file)
        .collect();
    assert_eq!(names.len(), 1);
    assert!(!first_name.exists());
    assert!(names[0].exists());
    let second_name = names[0].clone();
    drop(after_two);

    clock.set(4 * SECOND);
    recorder.push_video(8, 8, true, b"c");
    let after_three = recorder.snapshot().unwrap();
    let names: Vec<PathBuf> = after_three
        .files(&Track::Video)
        .into_iter()
        .map(|span| span.file)
        .collect();
    assert_eq!(names.len(), 1);
    assert!(!second_name.exists());
    assert!(names[0].exists());
    assert!(
        names[0]
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with(".rec")
    );
}

#[test]
fn size_eviction_removes_oldest_files_first() {
    let temp = TempDir::new("size");
    let limits = Limits {
        roll_interval: Duration::from_secs(1),
        max_total_bytes: 110,
        ..Limits::default()
    };
    let (recorder, clock, _disk) = start(&temp.path, limits);
    clock.set(0);
    recorder.push_video(8, 8, true, &[0u8; 20]);
    clock.set(2 * SECOND);
    recorder.push_video(8, 8, true, &[0u8; 20]);
    let two = recorder.snapshot().unwrap();
    let two_files: Vec<PathBuf> = two
        .files(&Track::Video)
        .into_iter()
        .map(|s| s.file)
        .collect();
    assert_eq!(two_files.len(), 2);
    assert!(two_files[0].exists() && two_files[1].exists());
    drop(two);

    clock.set(4 * SECOND);
    recorder.push_video(8, 8, true, &[0u8; 20]);
    let three = recorder.snapshot().unwrap();
    let three_files: Vec<PathBuf> = three
        .files(&Track::Video)
        .into_iter()
        .map(|s| s.file)
        .collect();
    assert_eq!(three_files.len(), 2);
    assert!(!two_files[0].exists());
    assert!(two_files[1].exists());
    assert!(three_files[1].exists());
}

#[test]
fn low_space_at_start_refuses_to_open() {
    let temp = TempDir::new("low-start");
    let clock = Arc::new(FakeClock::new());
    let disk = Arc::new(FakeDisk::new(4 * GB));
    let error = Recorder::open_with(
        &temp.path,
        Limits::default(),
        clock as Arc<dyn Clock>,
        disk as Arc<dyn DiskSpace>,
    )
    .err()
    .unwrap();
    match error {
        Error::LowSpace { free, needed } => {
            assert_eq!(free, 4 * GB);
            assert_eq!(needed, 5 * GB);
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(session_dirs(&temp.path).is_empty());
}

#[test]
fn low_space_during_recording_stops_with_reason() {
    let temp = TempDir::new("low-during");
    let limits = Limits {
        free_check_interval: Duration::from_secs(30),
        ..Limits::default()
    };
    let (recorder, clock, disk) = start(&temp.path, limits);
    clock.set(0);
    recorder.push_video(8, 8, true, b"one");
    assert!(recorder.snapshot().is_some());

    disk.set(1_900_000_000);
    clock.set(30 * SECOND);
    recorder.push_audio(Track::ShareSound, 48_000, 2, b"two");
    assert!(recorder.snapshot().is_none());
    assert_eq!(
        recorder.state(),
        RecorderState::Stopped(StopReason::LowSpace)
    );
}

#[test]
fn a_write_error_stops_with_a_reason() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new("write-error");
        let limits = Limits {
            roll_interval: Duration::from_secs(1),
            ..Limits::default()
        };
        let (recorder, clock, _disk) = start(&temp.path, limits);
        clock.set(0);
        recorder.push_video(8, 8, true, b"one");
        assert!(recorder.snapshot().is_some());
        let dir = session_dirs(&temp.path).pop().unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();

        clock.set(2 * SECOND);
        recorder.push_video(8, 8, true, b"two");
        assert!(recorder.snapshot().is_none());
        match recorder.state() {
            RecorderState::Stopped(StopReason::WriteError(message)) => {
                assert!(!message.is_empty());
            }
            other => panic!("unexpected state: {other:?}"),
        }
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}

#[test]
fn snapshot_holds_files_through_eviction_and_stop() {
    let temp = TempDir::new("hold");
    let limits = Limits {
        keep: Duration::from_secs(1),
        roll_interval: Duration::from_secs(1),
        ..Limits::default()
    };
    let (recorder, clock, _disk) = start(&temp.path, limits);
    clock.set(0);
    recorder.push_video(8, 8, true, b"a");
    let held = recorder.snapshot().unwrap();
    let held_files: Vec<PathBuf> = held
        .files(&Track::Video)
        .into_iter()
        .map(|s| s.file)
        .collect();
    assert_eq!(held_files.len(), 1);

    clock.set(2 * SECOND);
    recorder.push_video(8, 8, true, b"b");
    for file in &held_files {
        assert!(file.exists());
    }
    assert_eq!(held.files(&Track::Video).len(), 1);

    recorder.stop();
    for file in &held_files {
        assert!(file.exists());
    }
    assert_eq!(held.files(&Track::Video).len(), 1);

    let remaining = session_dirs(&temp.path)
        .into_iter()
        .flat_map(|dir| std::fs::read_dir(dir).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().map(|e| e == "rec").unwrap_or(false))
        .collect::<Vec<_>>();
    assert_eq!(remaining, held_files);

    drop(held);
    for file in &held_files {
        assert!(!file.exists());
    }
}

#[test]
fn forget_deletes_from_disk_snapshot_and_queue() {
    let temp = TempDir::new("forget");
    let (recorder, clock, _disk) = start(&temp.path, Limits::default());
    let alice = Track::Person("alice".into());
    clock.set(0);
    recorder.push_audio(alice.clone(), 48_000, 1, b"hello");
    let held = recorder.snapshot().unwrap();
    let files: Vec<PathBuf> = held.files(&alice).into_iter().map(|s| s.file).collect();
    assert_eq!(files.len(), 1);
    assert!(files[0].exists());

    clock.set(SECOND);
    recorder.push_audio(alice.clone(), 48_000, 1, b"more");
    recorder.forget("alice");
    assert!(!files[0].exists());
    assert!(held.files(&alice).is_empty());
    assert!(held.tracks().is_empty());
    assert!(
        session_dirs(&temp.path)
            .iter()
            .flat_map(|dir| std::fs::read_dir(dir).unwrap())
            .all(|entry| !entry
                .unwrap()
                .file_name()
                .to_str()
                .unwrap()
                .starts_with("p-alice"))
    );

    // Pushes while forgotten record nothing.
    clock.set(2 * SECOND);
    recorder.push_audio(alice.clone(), 48_000, 1, b"ignored");
    assert!(recorder.snapshot().is_none());

    recorder.allow("alice");
    clock.set(3 * SECOND);
    recorder.push_audio(alice.clone(), 48_000, 1, b"back");
    let after = recorder.snapshot().unwrap();
    let files: Vec<PathBuf> = after.files(&alice).into_iter().map(|s| s.file).collect();
    assert_eq!(files.len(), 1);
    let records: Vec<_> = after.records(&alice, 0).collect();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].data, b"back");
    assert!(held.files(&alice).is_empty());
}

#[test]
fn person_ids_with_unsafe_characters_and_long_ids() {
    let temp = TempDir::new("person-ids");
    let limits = Limits {
        keep: Duration::from_secs(600),
        ..Limits::default()
    };
    let (recorder, clock, _disk) = start(&temp.path, limits);
    let long = "very-long/person-id-".repeat(40);
    let ids = [
        "a/b".to_owned(),
        "..".to_owned(),
        "with space".to_owned(),
        "unicode \u{00fc}\u{65e5}\u{672c}\u{8a9e}".to_owned(),
        long.clone(),
    ];
    for (i, id) in ids.iter().enumerate() {
        clock.set(i as u64 * SECOND);
        recorder.push_audio(Track::Person(id.clone()), 48_000, 1, id.as_bytes());
    }
    let held = recorder.snapshot().unwrap();
    for (i, id) in ids.iter().enumerate() {
        let track = Track::Person(id.clone());
        let files = held.files(&track);
        assert_eq!(files.len(), 1, "files for {id}");
        let name = files[0].file.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("p-"), "{name}");
        assert!(name.len() <= 255, "name too long: {}", name.len());
        assert!(!name.contains('/'));
        assert!(files[0].file.exists());
        let records: Vec<_> = held.records(&track, 0).collect();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].time, i as u64 * SECOND);
        assert_eq!(records[0].data, id.as_bytes());
    }
}

#[test]
fn sweep_removes_only_unlocked_folders_that_are_ours() {
    let temp = TempDir::new("sweep");
    let (recorder, clock, _disk) = start(&temp.path, Limits::default());
    clock.set(0);
    recorder.push_video(8, 8, true, b"active");
    let active_folder = session_dirs(&temp.path).pop().unwrap();

    let make = |name: &str, files: &[&str]| -> PathBuf {
        let dir = temp.path.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for file in files {
            std::fs::write(dir.join(file), b"x").unwrap();
        }
        dir
    };

    let crashed = make("999999-aaaaaaaaaaaaaaaa", &["lock", "v-0.rec", "m-1.rec"]);
    let foreign_file = make("999998-bbbbbbbbbbbbbbbb", &["lock", "v-0.rec", "notes.txt"]);
    let foreign_name = make("something-else", &["lock", "v-0.rec"]);
    let locked = make("999997-cccccccccccccccc", &["lock", "v-0.rec"]);
    let lock_handle: File = OpenOptions::new()
        .read(true)
        .write(true)
        .open(locked.join("lock"))
        .unwrap();
    lock_handle.try_lock().unwrap();
    let nested = make("999996-dddddddddddddddd", &["lock", "v-0.rec"]);
    std::fs::create_dir(nested.join("sub")).unwrap();

    sweep(&temp.path).unwrap();
    assert!(!crashed.exists());
    assert!(foreign_file.exists());
    assert!(foreign_name.exists());
    assert!(locked.exists());
    assert!(nested.exists());
    assert!(active_folder.exists());
    assert!(recorder.snapshot().is_some());

    drop(lock_handle);
}

#[test]
fn reader_orders_files_and_seeks_video_to_the_keyframe_before() {
    let temp = TempDir::new("reader");
    let limits = Limits {
        roll_interval: Duration::from_secs(10),
        ..Limits::default()
    };
    let (recorder, clock, _disk) = start(&temp.path, limits);
    clock.set(0);
    recorder.push_video(8, 8, true, b"kf0");
    recorder.push_audio(Track::Mic, 48_000, 1, b"a0");
    clock.set(2 * SECOND);
    recorder.push_video(8, 8, false, b"p2");
    recorder.push_audio(Track::Mic, 48_000, 1, b"a2");
    clock.set(5 * SECOND);
    recorder.push_video(8, 8, true, b"kf5");
    recorder.push_audio(Track::Mic, 48_000, 1, b"a5");
    clock.set(7 * SECOND);
    recorder.push_video(8, 8, false, b"p7");
    recorder.push_audio(Track::Mic, 48_000, 1, b"a7");
    clock.set(15 * SECOND);
    recorder.push_video(8, 8, true, b"kf15");
    clock.set(17 * SECOND);
    recorder.push_video(8, 8, false, b"p17");

    let held = recorder.snapshot().unwrap();
    assert_eq!(held.files(&Track::Video).len(), 2);
    let mic_span = &held.files(&Track::Mic)[0];
    assert_eq!(mic_span.first, 0);
    assert_eq!(mic_span.last, 7 * SECOND);

    let audio_times =
        |from: u64| -> Vec<u64> { held.records(&Track::Mic, from).map(|r| r.time).collect() };
    assert_eq!(audio_times(0), vec![0, 2 * SECOND, 5 * SECOND, 7 * SECOND]);
    assert_eq!(audio_times(3 * SECOND), vec![5 * SECOND, 7 * SECOND]);

    let video_times =
        |from: u64| -> Vec<u64> { held.records(&Track::Video, from).map(|r| r.time).collect() };
    assert_eq!(
        video_times(6 * SECOND),
        vec![5 * SECOND, 7 * SECOND, 15 * SECOND, 17 * SECOND]
    );
    assert_eq!(video_times(16 * SECOND), vec![15 * SECOND, 17 * SECOND]);
    assert_eq!(
        video_times(SECOND),
        vec![
            0,
            2 * SECOND,
            5 * SECOND,
            7 * SECOND,
            15 * SECOND,
            17 * SECOND
        ]
    );
}

#[test]
fn snapshot_reports_every_track() {
    let temp = TempDir::new("tracks");
    let (recorder, clock, _disk) = start(&temp.path, Limits::default());
    clock.set(0);
    recorder.push_video(8, 8, true, b"v");
    recorder.push_audio(Track::ShareSound, 48_000, 2, b"s");
    recorder.push_audio(Track::Mic, 48_000, 1, b"m");
    recorder.push_audio(Track::Person("bob".into()), 48_000, 1, b"p");
    clock.set(SECOND);
    recorder.push_audio(Track::Mic, 48_000, 1, b"m2");
    let held = recorder.snapshot().unwrap();
    let tracks = held.tracks();
    assert_eq!(tracks.len(), 4);
    let mic = tracks
        .iter()
        .find(|entry| entry.track == Track::Mic)
        .unwrap();
    assert_eq!(mic.files.len(), 1);
    assert_eq!(mic.files[0].first, 0);
    assert_eq!(mic.files[0].last, SECOND);
}

#[cfg(unix)]
#[test]
fn folder_and_files_are_private_on_unix() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("perms");
    let (recorder, clock, _disk) = start(&temp.path, Limits::default());
    clock.set(0);
    recorder.push_video(8, 8, true, b"v");
    let held = recorder.snapshot().unwrap();
    let dir = session_dirs(&temp.path).pop().unwrap();
    assert_eq!(
        std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(dir.join("lock"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let file = &held.files(&Track::Video)[0].file;
    assert_eq!(
        std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

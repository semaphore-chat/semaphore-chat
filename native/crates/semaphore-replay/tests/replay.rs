use semaphore_replay::{
    Clock, DiskSpace, Error, Limits, Recorder, RecorderState, StopReason, Track,
    decode_person_file, encode_person_file, sweep,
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
    recorder.push_video(clock.now_micros(), 320, 180, true, b"v0");
    clock.set(10 * SECOND);
    recorder.push_video(clock.now_micros(), 320, 180, false, b"v1");
    clock.set(31 * SECOND);
    recorder.push_video(clock.now_micros(), 320, 180, false, b"still-the-old-file");
    recorder.push_audio(clock.now_micros(), Track::Mic, 48_000, 1, b"a0");
    clock.set(32 * SECOND);
    recorder.push_video(clock.now_micros(), 320, 180, true, b"v2");
    clock.set(62 * SECOND);
    recorder.push_audio(clock.now_micros(), Track::Mic, 48_000, 1, b"a1");

    let snapshot = recorder.snapshot().unwrap();
    let video = snapshot.files(&Track::Video);
    assert_eq!(video.len(), 2);
    assert_eq!(video[0].first, 0);
    assert_eq!(video[0].last, 31 * SECOND);
    assert_eq!(video[1].first, 32 * SECOND);
    assert_eq!(video[1].last, 32 * SECOND);
    let mic = snapshot.files(&Track::Mic);
    assert_eq!(mic.len(), 2);
    assert_eq!(mic[0].first, 31 * SECOND);
    assert_eq!(mic[1].first, 62 * SECOND);
    assert_eq!(recorder.stats().dropped, 0);
    assert_eq!(recorder.stats().dropped_queue, 0);
}

#[test]
fn video_file_starts_at_a_keyframe() {
    let temp = TempDir::new("keyframe");
    let (recorder, clock, _disk) = start(&temp.path, Limits::default());
    clock.set(0);
    recorder.push_video(clock.now_micros(), 640, 360, false, b"no-keyframe-yet");
    assert!(recorder.snapshot().is_none());
    assert_eq!(recorder.stats().dropped, 1);

    clock.set(SECOND);
    recorder.push_video(clock.now_micros(), 640, 360, true, b"keyframe");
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
    recorder.push_video(clock.now_micros(), 320, 180, true, b"small");
    let old = recorder.snapshot().unwrap();
    assert_eq!(old.files(&Track::Video).len(), 1);

    clock.set(SECOND);
    recorder.push_video(clock.now_micros(), 640, 360, true, b"large");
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
    recorder.push_video(clock.now_micros(), 8, 8, true, b"a");
    let first = recorder.snapshot().unwrap();
    let first_name = first.files(&Track::Video)[0].file.clone();
    drop(first);

    clock.set(2 * SECOND);
    recorder.push_video(clock.now_micros(), 8, 8, true, b"b");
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
    recorder.push_video(clock.now_micros(), 8, 8, true, b"c");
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
    recorder.push_video(clock.now_micros(), 8, 8, true, &[0u8; 20]);
    clock.set(2 * SECOND);
    recorder.push_video(clock.now_micros(), 8, 8, true, &[0u8; 20]);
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
    recorder.push_video(clock.now_micros(), 8, 8, true, &[0u8; 20]);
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
    recorder.push_video(clock.now_micros(), 8, 8, true, b"one");
    assert!(recorder.snapshot().is_some());

    disk.set(1_900_000_000);
    clock.set(30 * SECOND);
    recorder.push_audio(clock.now_micros(), Track::ShareSound, 48_000, 2, b"two");
    let ended = recorder.snapshot().expect("the files are still there");
    assert_eq!(
        recorder.state(),
        RecorderState::Stopped(StopReason::LowSpace)
    );
    assert_eq!(ended.records(&Track::Video, 0).count(), 1);
    assert!(ended.files(&Track::ShareSound).is_empty());
    // And again, with the writer long gone.
    assert!(recorder.snapshot().is_some());
    recorder.stop();
    assert!(recorder.snapshot().is_none());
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
        recorder.push_video(clock.now_micros(), 8, 8, true, b"one");
        assert!(recorder.snapshot().is_some());
        let dir = session_dirs(&temp.path).pop().unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();

        clock.set(2 * SECOND);
        recorder.push_video(clock.now_micros(), 8, 8, true, b"two");
        let ended = recorder.snapshot().expect("the files are still there");
        assert_eq!(ended.records(&Track::Video, 0).count(), 1);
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
    recorder.push_video(clock.now_micros(), 8, 8, true, b"a");
    let held = recorder.snapshot().unwrap();
    let held_files: Vec<PathBuf> = held
        .files(&Track::Video)
        .into_iter()
        .map(|s| s.file)
        .collect();
    assert_eq!(held_files.len(), 1);

    clock.set(2 * SECOND);
    recorder.push_video(clock.now_micros(), 8, 8, true, b"b");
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
    recorder.push_audio(clock.now_micros(), alice.clone(), 48_000, 1, b"hello");
    let held = recorder.snapshot().unwrap();
    let files: Vec<PathBuf> = held.files(&alice).into_iter().map(|s| s.file).collect();
    assert_eq!(files.len(), 1);
    assert!(files[0].exists());

    clock.set(SECOND);
    recorder.push_audio(clock.now_micros(), alice.clone(), 48_000, 1, b"more");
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
    recorder.push_audio(clock.now_micros(), alice.clone(), 48_000, 1, b"ignored");
    assert!(recorder.snapshot().is_none());

    recorder.allow("alice");
    clock.set(3 * SECOND);
    recorder.push_audio(clock.now_micros(), alice.clone(), 48_000, 1, b"back");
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
        recorder.push_audio(
            clock.now_micros(),
            Track::Person(id.clone()),
            48_000,
            1,
            id.as_bytes(),
        );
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
    recorder.push_video(clock.now_micros(), 8, 8, true, b"active");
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
    recorder.push_video(clock.now_micros(), 8, 8, true, b"kf0");
    recorder.push_audio(clock.now_micros(), Track::Mic, 48_000, 1, b"a0");
    clock.set(2 * SECOND);
    recorder.push_video(clock.now_micros(), 8, 8, false, b"p2");
    recorder.push_audio(clock.now_micros(), Track::Mic, 48_000, 1, b"a2");
    clock.set(5 * SECOND);
    recorder.push_video(clock.now_micros(), 8, 8, true, b"kf5");
    recorder.push_audio(clock.now_micros(), Track::Mic, 48_000, 1, b"a5");
    clock.set(7 * SECOND);
    recorder.push_video(clock.now_micros(), 8, 8, false, b"p7");
    recorder.push_audio(clock.now_micros(), Track::Mic, 48_000, 1, b"a7");
    clock.set(15 * SECOND);
    recorder.push_video(clock.now_micros(), 8, 8, true, b"kf15");
    clock.set(17 * SECOND);
    recorder.push_video(clock.now_micros(), 8, 8, false, b"p17");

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
    recorder.push_video(clock.now_micros(), 8, 8, true, b"v");
    recorder.push_audio(clock.now_micros(), Track::ShareSound, 48_000, 2, b"s");
    recorder.push_audio(clock.now_micros(), Track::Mic, 48_000, 1, b"m");
    recorder.push_audio(
        clock.now_micros(),
        Track::Person("bob".into()),
        48_000,
        1,
        b"p",
    );
    clock.set(SECOND);
    recorder.push_audio(clock.now_micros(), Track::Mic, 48_000, 1, b"m2");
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
    recorder.push_video(clock.now_micros(), 8, 8, true, b"v");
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

/// The recordings on disk whose name starts with `prefix`.
fn recordings(base: &Path, prefix: &str) -> usize {
    session_dirs(base)
        .iter()
        .flat_map(|dir| std::fs::read_dir(dir).unwrap())
        .filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_str().unwrap().starts_with(prefix)
        })
        .count()
}

fn short_limits(keep: u64) -> Limits {
    Limits {
        keep: Duration::from_secs(keep),
        roll_interval: Duration::from_secs(1),
        ..Limits::default()
    }
}

#[test]
fn video_keeps_its_file_until_a_keyframe_can_start_the_next() {
    let temp = TempDir::new("roll-gap");
    let (recorder, _clock, _disk) = start(&temp.path, short_limits(600));
    for (second, keyframe) in [(0, true), (2, false), (3, false), (4, true), (5, false)] {
        recorder.push_video(second * SECOND, 8, 8, keyframe, b"frame");
    }
    let held = recorder.snapshot().unwrap();
    let times: Vec<u64> = held.records(&Track::Video, 0).map(|r| r.time).collect();
    assert_eq!(times, [0, 2, 3, 4, 5].map(|s| s * SECOND));
    let files = held.files(&Track::Video);
    assert_eq!(files.len(), 2);
    assert_eq!((files[0].last, files[1].first), (3 * SECOND, 4 * SECOND));
    assert_eq!(recorder.stats().dropped, 0);
}

#[test]
fn records_carry_the_capture_time_not_the_time_of_the_push() {
    let temp = TempDir::new("capture-time");
    let (recorder, clock, _disk) = start(&temp.path, Limits::default());
    clock.set(500 * SECOND);
    recorder.push_video(7 * SECOND, 8, 8, true, b"v");
    recorder.push_audio(8 * SECOND, Track::Mic, 48_000, 1, b"a");
    let held = recorder.snapshot().unwrap();
    assert_eq!(held.files(&Track::Video)[0].first, 7 * SECOND);
    assert_eq!(held.files(&Track::Mic)[0].first, 8 * SECOND);
}

#[test]
fn a_silent_person_leaves_after_the_kept_time() {
    let temp = TempDir::new("silent");
    let (recorder, _clock, _disk) = start(&temp.path, short_limits(10));
    let alice = Track::Person("alice".into());
    recorder.push_audio(0, alice.clone(), 48_000, 1, b"hello");
    for second in [0, 5, 15] {
        recorder.push_video(second * SECOND, 8, 8, true, b"v");
    }
    let held = recorder.snapshot().unwrap();
    assert!(held.files(&alice).is_empty());
    assert_eq!(recordings(&temp.path, "p-alice"), 0);
}

#[test]
fn a_snapshot_drops_what_has_grown_too_old() {
    let temp = TempDir::new("snapshot-evicts");
    let (recorder, _clock, _disk) = start(&temp.path, short_limits(10));
    recorder.push_audio(0, Track::Person("alice".into()), 48_000, 1, b"hello");
    // Dropped (no keyframe yet), so nothing is written, but time has passed.
    recorder.push_video(100 * SECOND, 8, 8, false, b"delta");
    assert!(recorder.snapshot().is_none());
    assert_eq!(recordings(&temp.path, "p-alice"), 0);
}

#[test]
fn forget_deletes_after_the_recording_ended_by_itself() {
    let temp = TempDir::new("forget-ended");
    let (recorder, clock, disk) = start(&temp.path, Limits::default());
    let alice = Track::Person("alice".into());
    recorder.push_audio(0, alice.clone(), 48_000, 1, b"hello");
    let held = recorder.snapshot().unwrap();
    disk.set(GB);
    clock.set(30 * SECOND);
    recorder.push_audio(SECOND, Track::Mic, 48_000, 1, b"m");
    drop(recorder.snapshot());
    assert_eq!(
        recorder.state(),
        RecorderState::Stopped(StopReason::LowSpace)
    );
    recorder.forget("alice");
    assert_eq!(recordings(&temp.path, "p-alice"), 0);
    assert!(held.files(&alice).is_empty());
    assert!(recorder.snapshot().is_none());
}

#[test]
fn held_files_do_not_count_against_the_size_limit() {
    let temp = TempDir::new("held-size");
    let limits = Limits {
        max_total_bytes: 110,
        ..short_limits(600)
    };
    let (recorder, _clock, _disk) = start(&temp.path, limits);
    recorder.push_video(0, 8, 8, true, &[0u8; 20]);
    recorder.push_video(2 * SECOND, 8, 8, true, &[0u8; 20]);
    let held = recorder.snapshot().unwrap();
    recorder.push_video(4 * SECOND, 8, 8, true, &[0u8; 20]);
    recorder.push_video(6 * SECOND, 8, 8, true, &[0u8; 20]);
    let latest = recorder.snapshot().unwrap();
    let times: Vec<u64> = latest.records(&Track::Video, 0).map(|r| r.time).collect();
    assert_eq!(times, [4 * SECOND, 6 * SECOND]);
    assert_eq!(held.records(&Track::Video, 0).count(), 2);
}

#[test]
fn a_snapshot_does_not_read_what_came_after_it() {
    let temp = TempDir::new("bounded");
    let (recorder, _clock, _disk) = start(&temp.path, Limits::default());
    recorder.push_video(0, 8, 8, true, b"one");
    recorder.push_audio(0, Track::Mic, 48_000, 1, b"a");
    let early = recorder.snapshot().unwrap();
    recorder.push_video(SECOND, 8, 8, true, b"two");
    recorder.push_audio(SECOND, Track::Mic, 48_000, 1, b"b");
    let late = recorder.snapshot().unwrap();
    assert_eq!(late.records(&Track::Video, 0).count(), 2);
    for track in [Track::Video, Track::Mic] {
        let times: Vec<u64> = early.records(&track, 0).map(|r| r.time).collect();
        assert_eq!(times, [0]);
    }
    // Also when seeking past the end of what it holds.
    let seek: Vec<u64> = early
        .records(&Track::Video, 5 * SECOND)
        .map(|r| r.time)
        .collect();
    assert_eq!(seek, [0]);
}

#[test]
fn sweep_takes_folders_that_lost_their_lock_file() {
    let temp = TempDir::new("lockless");
    let halfway = temp.path.join("999999-aaaaaaaaaaaaaaaa");
    let empty = temp.path.join("999998-bbbbbbbbbbbbbbbb");
    let foreign = temp.path.join("999997-cccccccccccccccc");
    for dir in [&halfway, &empty, &foreign] {
        std::fs::create_dir(dir).unwrap();
    }
    std::fs::write(halfway.join("v-0.rec"), b"x").unwrap();
    std::fs::write(foreign.join("notes.txt"), b"x").unwrap();
    sweep(&temp.path).unwrap();
    assert!(!halfway.exists());
    assert!(!empty.exists());
    assert!(foreign.join("notes.txt").exists());
}

#[test]
fn person_ids_that_differ_only_in_case_get_their_own_files() {
    assert_ne!(
        encode_person_file("Alice").to_lowercase(),
        encode_person_file("alice").to_lowercase()
    );
    for id in ["Alice", "aLiCe", "ALICE"] {
        let encoded = encode_person_file(id);
        assert!(
            !encoded.bytes().any(|b| b.is_ascii_uppercase()),
            "{encoded}"
        );
        assert_eq!(decode_person_file(&encoded).as_deref(), Some(id));
    }
}

#[test]
fn a_range_says_whose_sound_it_holds_and_a_forgotten_mic_stays_gone_until_allowed() {
    let temp = TempDir::new("sounds");
    let (recorder, clock, _disk) = start(&temp.path, Limits::default());
    recorder.push_video(0, 320, 180, true, b"v0");
    let push = |seconds: u64, track: Track| {
        clock.set(seconds * SECOND);
        recorder.push_audio(clock.now_micros(), track, 48_000, 1, b"a");
    };
    let ana = Track::Person("ana".into());
    let ben = Track::Person("ben".into());
    push(1, Track::Mic);
    push(5, ana.clone());
    push(5, ben);
    push(9, Track::ShareSound);

    let held = recorder.snapshot().unwrap();
    let all = held.sounds_in(0, 10 * SECOND);
    assert!(all.share && all.mic);
    assert_eq!(all.people, ["ana", "ben"]);
    let middle = held.sounds_in(2 * SECOND, 9 * SECOND);
    assert!(!middle.share && !middle.mic, "{middle:?}");
    assert_eq!(middle.people, ["ana", "ben"]);

    recorder.forget_mic();
    push(10, Track::Mic);
    assert!(!held.sounds_in(0, 20 * SECOND).mic, "also from a snapshot");
    assert!(!recorder.snapshot().unwrap().sounds_in(0, 20 * SECOND).mic);
    assert_eq!(held.sounds_in(0, 20 * SECOND).people, ["ana", "ben"]);

    recorder.allow_mic();
    push(11, Track::Mic);
    let now = recorder.snapshot().unwrap();
    assert!(now.sounds_in(0, 20 * SECOND).mic);
    assert!(!now.sounds_in(0, 10 * SECOND).mic);
}

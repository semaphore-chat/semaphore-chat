use super::fake::{Fake, Folder, recorder, until};
use super::*;
use crate::files::SaveOptions;
use crate::root::save_clip;
use crate::settings::VoiceSettings;
use semaphore_net::{ClientInfo, HttpBackend};
use tokio::runtime::Runtime;

const SECOND: u64 = MICROS;

struct Rig {
    fake: Arc<Fake>,
    cache: Folder,
    runtime: Runtime,
    replays: Arc<LocalReplays>,
    core: Arc<Core>,
    _services: crate::services::Services,
}

impl Rig {
    fn new() -> Self {
        let fake = Fake::new();
        let cache = Folder::new();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a runtime");
        let activity = Arc::new(Activity::default());
        let replays = LocalReplays::new(
            fake.clone(),
            &cache.0,
            runtime.handle().clone(),
            activity.clone(),
        );
        // A core with no call.
        let (services, core) = crate::services::test_services(
            HttpBackend::new(Arc::new(crate::root::TestSecrets), ClientInfo::desktop()),
            Arc::new(crate::root::TestClock),
            activity,
        );
        Self {
            fake,
            cache,
            runtime,
            replays,
            core,
            _services: services,
        }
    }

    /// One look at the recording. Whether there is nothing to poll.
    fn step(&self) -> bool {
        let mut recording = true;
        self.replays
            .step(std::slice::from_ref(&self.core), &mut recording)
    }

    fn save(&self, watch: &Watch, to: &Path) -> Result<(), ClipFailure> {
        let source = watch.source().expect("a recording");
        let taking = self.runtime.spawn_blocking(move || source.files());
        self.runtime.block_on(save_clip(
            self.replays.clone(),
            taking,
            (Part::Last { seconds: 60 }, ALL_SOUND),
            to.to_owned(),
            SaveOptions::default(),
        ))
    }
}

#[test]
fn a_preset_takes_the_last_minutes_and_all_the_sound() {
    let options = clip_options(Part::Last { seconds: 120 }, 500 * SECOND);
    assert_eq!(
        (options.start_us, options.end_us, options.sound),
        (380 * SECOND, u64::MAX, ALL_SOUND)
    );
    // Less recorded than asked for: from the start.
    assert_eq!(
        clip_options(Part::Last { seconds: 300 }, 40 * SECOND).start_us,
        0
    );
}

#[test]
fn a_trim_counts_from_the_previews_start() {
    let trim = |start_ms, end_ms| {
        let options = clip_options(
            Part::Trim {
                start_us: 100 * SECOND,
                start_ms,
                end_ms,
                length_seconds: 60,
            },
            170 * SECOND,
        );
        (options.start_us, options.end_us)
    };
    assert_eq!(trim(10_000, 25_000), (110 * SECOND, 125 * SECOND));
    assert_eq!(trim(10_300, 25_700), (110_300_000, 125_700_000));
    // Never under a second.
    assert_eq!(trim(10_300, 10_400), (110_300_000, 111_300_000));
    // To the end: the last part of a second is in it.
    assert_eq!(trim(50_000, 60_000), (150 * SECOND, u64::MAX));
}

#[test]
fn the_buffer_counts_whole_seconds_to_the_length_kept() {
    assert_eq!(seconds_of(0, 1_900_000, 10), 1);
    assert_eq!(seconds_of(5 * SECOND, 5 * SECOND, 10), 0);
    assert_eq!(seconds_of(0, 640 * SECOND, 10), 600);
    assert_eq!(seconds_of(0, 1230 * SECOND, 20), 1200);
    assert_eq!(seconds_of(0, 330 * SECOND, 5), 300);
}

#[test]
fn starting_switches_no_voices_and_clears_what_a_killed_app_left() {
    let rig = Rig::new();
    let recordings = rig.cache.0.join(RECORDINGS);
    // A recording's folder whose lock nobody holds: a copy of a live one.
    let live = recorder(&recordings, 1);
    let folder = std::fs::read_dir(&recordings)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    // Named as another process's.
    let left = recordings.join(format!(
        "9{}",
        folder.file_name().unwrap().to_str().unwrap()
    ));
    std::fs::create_dir(&left).unwrap();
    for file in std::fs::read_dir(&folder).unwrap().flatten() {
        std::fs::copy(file.path(), left.join(file.file_name())).unwrap();
    }
    live.stop();
    let clips = rig.cache.0.join(CLIPS).join("4000000");
    std::fs::create_dir_all(&clips).unwrap();
    std::fs::write(clips.join("clip-1.mp4"), b"left").unwrap();

    rig.replays.start(Arc::downgrade(&rig.core));
    until("the sweep", || !left.exists() && !clips.exists());
    assert!(rig.fake.voices_asked().is_empty(), "the settings say first");
    assert!(rig.fake.recording_on());
    rig.replays.close();
}

#[test]
fn a_killed_apps_clips_go_at_once_and_a_running_ones_stay() {
    let cache = Folder::new();
    let clips = cache.0.join(CLIPS);
    let make = |name: &str| {
        let folder = clips.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("clip-1.mp4"), b"clip").unwrap();
        folder
    };
    let (dead, running, other) = (make("11"), make("12"), make("holiday"));
    let held = lock_clips(&running).unwrap().expect("free");
    sweep_left(&cache.0);
    assert!(!dead.exists(), "just written, and its app is gone");
    assert!(running.join("clip-1.mp4").exists());
    assert!(other.exists(), "not ours");
    drop(held);
    // Nothing is made where there was nothing.
    let empty = cache.0.join("none");
    sweep_left(&empty);
    assert!(!empty.exists());
}

#[test]
fn a_watched_recording_is_not_held_until_asked_for() {
    let rig = Rig::new();
    let id = rig.fake.share(3);
    let (watch, changed) = rig.replays.watch();
    rig.step();
    rig.step();
    assert_eq!(
        watch.held(),
        Some(Held {
            recording: id,
            seconds: 3,
            ended: false
        })
    );
    assert!(changed.try_recv().is_ok());
    assert_eq!(
        rig.fake.snapshots.load(Ordering::SeqCst),
        0,
        "the length is read without taking files"
    );
    let files = watch.source().unwrap().files().expect("the files");
    assert_eq!(files.video(), Some((0, 3 * SECOND)));
    assert_eq!(rig.fake.snapshots.load(Ordering::SeqCst), 1);
}

#[test]
fn a_watch_keeps_its_recording_after_the_share_and_through_the_next() {
    let rig = Rig::new();
    let first = rig.fake.share(3);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    let ended = Some(Held {
        recording: first,
        seconds: 3,
        ended: true,
    });
    rig.fake.end_share();
    rig.step();
    assert_eq!(watch.held(), ended);

    let second = rig.fake.share(7);
    assert_ne!(first, second);
    rig.step();
    assert_eq!(watch.held(), ended, "the dialog's recording is the first");
    let files = watch.source().unwrap().files().expect("the files");
    assert_eq!(files.video(), Some((0, 3 * SECOND)));

    // A dialog opened now is of the new one.
    let (next, _changed) = rig.replays.watch();
    rig.step();
    assert_eq!(next.held().map(|held| held.recording), Some(second));
    assert_eq!(watch.held(), None);
}

#[test]
fn a_full_disk_is_told_of_its_own_recording() {
    let rig = Rig::new();
    let first = rig.fake.share(2);
    rig.fake.fill_disk();
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    assert_eq!(
        rig.core.local_replay(),
        Some(LocalReplayStatus::DiskFull {
            recording: first,
            buffered: true
        })
    );
    assert_eq!(
        watch.held().map(|held| held.ended),
        Some(true),
        "nothing more comes"
    );
    rig.fake.end_share();
    rig.step();
    assert_eq!(rig.core.local_replay(), Some(LocalReplayStatus::Off));
    let second = rig.fake.share(1);
    rig.step();
    assert_eq!(
        rig.core.local_replay(),
        Some(LocalReplayStatus::Recording { recording: second })
    );
}

#[test]
fn closing_the_dialog_lets_the_files_go_off_its_thread() {
    let rig = Rig::new();
    rig.fake.share(2);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    rig.fake.end_share();
    rig.step();
    let engine = rig.fake.folder.0.join("engine");
    let left = || std::fs::read_dir(&engine).unwrap().count();
    assert_eq!(left(), 1, "held for the dialog");
    drop(watch);
    until("the files to go", || left() == 0);
    let threads = lock(&rig.fake.dropped).clone();
    assert!(
        !threads.is_empty() && !threads.contains(&std::thread::current().id()),
        "dropped on the thread that closed the dialog"
    );
}

#[test]
fn nothing_is_polled_without_a_call_or_a_dialog() {
    let rig = Rig::new();
    assert!(rig.step());
    let (watch, _changed) = rig.replays.watch();
    assert!(!rig.step());
    drop(watch);
    assert!(rig.step());

    // The task itself: one look, then it waits.
    rig.replays.start(Arc::downgrade(&rig.core));
    until("the first look", || {
        rig.fake.looks.load(Ordering::SeqCst) > 3
    });
    let looks = rig.fake.looks.load(Ordering::SeqCst);
    std::thread::sleep(EVERY * 3);
    assert_eq!(rig.fake.looks.load(Ordering::SeqCst), looks);
    rig.replays.wake();
    until("a look when woken", || {
        rig.fake.looks.load(Ordering::SeqCst) == looks + 1
    });
    rig.replays.close();
}

#[test]
fn a_clip_is_moved_to_the_chosen_place_on_the_same_disk() {
    let rig = Rig::new();
    rig.fake.share(2);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    let chosen = Folder::new();
    let path = chosen.0.join("ace.mp4");
    std::fs::write(&path, b"old").unwrap();
    rig.save(&watch, &path).expect("saved");
    assert_eq!(std::fs::read(&path).unwrap(), b"clip");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(
            std::fs::metadata(&path).unwrap().ino(),
            rig.fake.clip_inode.load(Ordering::SeqCst),
            "moved, not copied"
        );
    }
    assert_eq!(std::fs::read_dir(&chosen.0).unwrap().count(), 1);
    let clips: Vec<_> = std::fs::read_dir(&rig.replays.clips)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(clips, [CLIPS_LOCK]);
}

#[test]
fn too_little_room_is_said_before_anything_is_written() {
    let rig = Rig::new();
    rig.fake.share(2);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    rig.fake.free.store(0, Ordering::SeqCst);
    let chosen = Folder::new();
    let path = chosen.0.join("ace.mp4");
    let failure = rig.save(&watch, &path).expect_err("no room");
    assert!(matches!(failure, ClipFailure::LowDisk), "{failure:?}");
    assert_eq!(rig.fake.writes.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read_dir(&chosen.0).unwrap().count(), 0);
}

#[test]
fn a_dropped_save_calls_the_writer_off() {
    let rig = Rig::new();
    rig.fake.share(2);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    rig.fake.slow_writer.store(true, Ordering::SeqCst);
    let chosen = Folder::new();
    let source = watch.source().unwrap();
    let taking = rig.runtime.spawn_blocking(move || source.files());
    let save = rig.runtime.spawn(save_clip(
        rig.replays.clone(),
        taking,
        (Part::Last { seconds: 60 }, ALL_SOUND),
        chosen.0.join("ace.mp4"),
        SaveOptions::default(),
    ));
    until("the writer", || rig.fake.writes.load(Ordering::SeqCst) == 1);
    save.abort();
    until("the writer to stop", || {
        rig.fake.called_off.load(Ordering::SeqCst) == 1
    });
    assert_eq!(std::fs::read_dir(&chosen.0).unwrap().count(), 0);
}

#[test]
fn quitting_records_no_more_and_holds_nothing() {
    let rig = Rig::new();
    rig.replays.start(Arc::downgrade(&rig.core));
    rig.fake.share(2);
    let (watch, _changed) = rig.replays.watch();
    until("the recording", || watch.held().is_some());
    rig.replays.close();
    assert!(!rig.fake.recording_on());
    assert_eq!(watch.held(), None);
}

/// As when the trim takes a new preview: the files it had are let go.
#[test]
fn files_let_go_are_deleted_off_the_thread_that_let_go() {
    let rig = Rig::new();
    rig.fake.share(2);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    let files = watch.source().unwrap().files().expect("the files");
    drop(files);
    until("the hold to go", || !lock(&rig.fake.dropped).is_empty());
    assert!(!lock(&rig.fake.dropped).contains(&std::thread::current().id()));
}

/// This computer's voice settings with replays kept for `minutes`.
fn keeping(minutes: u32) -> VoiceSettings {
    VoiceSettings {
        replay_minutes: minutes,
        ..VoiceSettings::default()
    }
}

#[test]
fn each_length_is_what_is_recorded_held_and_previewed() {
    for minutes in [5, 10, 15, 20] {
        let rig = Rig::new();
        rig.replays.apply_settings(&keeping(minutes));
        rig.fake.share(1500);
        let (watch, _changed) = rig.replays.watch();
        rig.step();
        let length = minutes * 60;
        assert_eq!(watch.held().map(|held| held.seconds), Some(length));
        let kept = rig.fake.recorded_seconds();
        assert!(
            (u64::from(length)..=u64::from(length) + 30).contains(&kept),
            "{minutes} min kept {kept} s"
        );
        let files = watch.source().unwrap().files().expect("the files");
        let trim = rig.replays.prepare_preview(files).expect("a preview");
        // The last picture stays for a frame, and the length is in whole seconds.
        assert_eq!(trim.seconds, length, "{minutes} min");
        assert_eq!(trim.start_us, (1500 - u64::from(length)) * SECOND);
    }
    // The default is the engine's own.
    let limits = limits(10);
    assert_eq!(limits.keep, Duration::from_secs(600));
    assert_eq!(limits.max_total_bytes, Limits::default().max_total_bytes);
    assert_eq!(
        limits.min_free_to_start,
        Limits::default().min_free_to_start
    );
}

#[test]
fn a_length_changed_during_a_share_takes_hold_without_a_new_recording() {
    let rig = Rig::new();
    let id = rig.fake.share(600);
    let (watch, changed) = rig.replays.watch();
    rig.step();
    assert_eq!(watch.held().map(|held| held.seconds), Some(600));
    while changed.try_recv().is_ok() {}

    rig.replays.apply_settings(&keeping(5));
    assert!(changed.try_recv().is_ok(), "the dialog is told at once");
    rig.step();
    assert_eq!(watch.held().map(|held| held.seconds), Some(300));
    assert_eq!(
        rig.fake.limits().map(|limits| limits.keep.as_secs()),
        Some(300)
    );
    rig.fake.record_until(601, 602);
    assert!(rig.fake.recorded_seconds() <= 330);

    rig.replays.apply_settings(&keeping(20));
    rig.fake.record_until(603, 1900);
    rig.step();
    assert_eq!(
        watch.held(),
        Some(Held {
            recording: id,
            seconds: 1200,
            ended: false
        })
    );
    assert_eq!(
        rig.fake.limits().map(|limits| limits.max_total_bytes),
        Some(5_000_000_000)
    );
}

#[test]
fn a_preview_keeps_what_it_covers_when_the_length_is_shortened() {
    let rig = Rig::new();
    rig.replays.apply_settings(&keeping(20));
    rig.fake.share(1200);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    let files = watch.source().unwrap().files().expect("the files");
    let trim = rig.replays.prepare_preview(files).expect("a preview");
    assert_eq!(trim.seconds, 1200);

    rig.replays.apply_settings(&keeping(5));
    rig.fake.record_until(1201, 1300);
    let preview = rig
        .replays
        .open_preview(&trim.id)
        .expect("still held")
        .expect("opens");
    assert_eq!(preview.info().duration.as_secs(), 1200);
    assert_eq!(trim.files.video(), Some((0, 1200 * SECOND)));
}

/// The right to record comes and goes while the length changes: the engine must end up with the
/// newer length.
#[test]
fn a_length_changed_as_recording_is_switched_on_is_the_one_kept() {
    let rig = Rig::new();
    let replays = rig.replays.clone();
    let (started, finished) = std::sync::mpsc::channel();
    let (applied, was_applied) = std::sync::mpsc::channel();
    *rig.fake.as_recording_is_set.lock().unwrap() = Some(Box::new(move || {
        std::thread::spawn(move || {
            replays.apply_settings(&crate::settings::VoiceSettings {
                replay_minutes: 20,
                ..Default::default()
            });
            let _ = applied.send(());
        });
        // It gets its turn if nothing holds it back.
        let _ = started.send(was_applied.recv_timeout(Duration::from_millis(300)).is_ok());
    }));
    let mut recording = false;
    rig.replays
        .step(std::slice::from_ref(&rig.core), &mut recording);
    finished.recv().expect("switched on");
    until("the new length", || rig.replays.minutes() == 20);
    until("the engine to have it", || {
        rig.fake
            .limits()
            .is_some_and(|limits| limits.keep.as_secs() == 1200)
    });
}

#[test]
fn a_length_under_a_minute_takes_that_many_seconds() {
    let options = clip_options(Part::Last { seconds: 30 }, 500 * SECOND);
    assert_eq!(options.start_us, 470 * SECOND);
}

fn voices(on: bool) -> VoiceSettings {
    VoiceSettings {
        record_voices: on,
        ..VoiceSettings::default()
    }
}

#[test]
fn the_voices_switch_is_on_by_default_and_stored() {
    assert!(VoiceSettings::default().record_voices);
    let read = |json: &str| serde_json::from_str::<VoiceSettings>(json).expect("reads");
    assert!(read("{}").record_voices, "an older file");
    assert!(!read(r#"{"record_voices":false}"#).record_voices);
    let saved = serde_json::to_string(&voices(false)).expect("writes");
    assert!(!read(&saved).record_voices);
}

#[test]
fn the_engines_voices_follow_the_setting_off_the_callers_thread() {
    let rig = Rig::new();
    rig.replays.apply_settings(&voices(true));
    until("on", || rig.fake.voices_asked() == [true]);
    rig.replays.apply_settings(&voices(true));
    rig.replays.apply_settings(&voices(false));
    until("off", || rig.fake.voices_asked() == [true, false]);
    rig.replays.apply_settings(&voices(true));
    until("on again", || {
        rig.fake.voices_asked() == [true, false, true]
    });
    assert!(
        !lock(&rig.fake.switched_on_threads).contains(&std::thread::current().id()),
        "switched where it may wait for the disk"
    );
}

#[test]
fn a_clip_and_its_preview_take_the_volumes_of_the_capture() {
    let rig = Rig::new();
    rig.fake.set_volumes(&[("ana", 50), ("ben", 0)]);
    rig.fake.share(3);
    rig.fake.push_sound(Track::Person("ben".into()), 3);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    let files = watch.source().unwrap().files().expect("the files");
    // Turned down to nothing: not in the preview either.
    let trim = rig
        .replays
        .prepare_preview(files.clone())
        .expect("a preview");
    let preview = rig
        .replays
        .open_preview(&trim.id)
        .expect("held")
        .expect("opens");
    assert!(!preview.info().has_voices);

    let cancel = AtomicBool::new(false);
    let _clip = rig
        .replays
        .write_clip(&files, Part::Last { seconds: 60 }, ALL_SOUND, &cancel)
        .expect("written");
    let (sound, volumes) = lock(&rig.fake.clip_asked).clone().expect("asked");
    assert_eq!(sound, ALL_SOUND);
    assert_eq!(volumes.get("ana"), Some(&0.5));
    assert_eq!(volumes.get("ben"), Some(&0.0));
}

#[test]
fn the_written_clip_says_whether_voices_are_in_it() {
    for (volume, heard) in [(100, true), (0, false)] {
        let rig = Rig::new();
        rig.fake.real_writer.store(true, Ordering::SeqCst);
        rig.fake.set_volumes(&[("ana", volume)]);
        rig.fake.share(3);
        rig.fake.push_sound(Track::Person("ana".into()), 3);
        let (watch, _changed) = rig.replays.watch();
        rig.step();
        let files = watch.source().unwrap().files().expect("the files");
        let cancel = AtomicBool::new(false);
        let clip = rig
            .replays
            .write_clip(&files, Part::Last { seconds: 60 }, ALL_SOUND, &cancel)
            .expect("written");
        assert_eq!(clip.has_voices(), heard, "volume {volume}");
    }
}

// ---- The notice's steps, one at a time. ----

/// Whether anything holds a recording's files.
fn held(replays: &LocalReplays) -> usize {
    let voices = lock(&replays.voices);
    voices.held.iter().filter(|h| h.strong_count() > 0).count()
}

#[test]
fn a_recordings_files_are_gone_before_nothing_is_said_to_hold_them() {
    let rig = Rig::new();
    rig.fake.share(3);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    let files = watch.source().unwrap().files().expect("the files");
    drop(watch);
    until("the dialog's own hold to go", || held(&rig.replays) == 1);
    let replays = rig.replays.clone();
    let (said, seen) = std::sync::mpsc::channel();
    *rig.fake.as_held_drops.lock().unwrap() = Some(Box::new(move || {
        let _ = said.send(held(&replays));
    }));
    drop(files);
    let seen = seen.recv_timeout(Duration::from_secs(10)).expect("let go");
    assert_eq!(seen, 1, "still held while the files are being deleted");
    until("nothing held", || held(&rig.replays) == 0);
}

#[test]
fn nothing_switches_voices_once_the_app_is_quitting() {
    let rig = Rig::new();
    rig.replays.close();
    lock(&rig.replays.voices).wanted = true;
    rig.replays.switch_voices();
    assert!(rig.fake.voices_asked().is_empty());
}

#[test]
fn a_switch_pressed_while_another_is_under_way_waits_for_it() {
    let rig = Rig::new();
    lock(&rig.replays.voices).wanted = true;
    rig.replays.switch_voices();
    let replays = rig.replays.clone();
    let second = Arc::new(Mutex::new(None));
    let started = second.clone();
    *rig.fake.as_voices_are_set.lock().unwrap() = Some(Box::new(move || {
        lock(&replays.voices).wanted = true;
        let thread = std::thread::spawn(move || replays.switch_voices());
        // It gets its turn if nothing holds it back.
        let deadline = std::time::Instant::now() + Duration::from_millis(300);
        while !thread.is_finished() && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        *lock(&started) = Some(thread);
    }));
    lock(&rig.replays.voices).wanted = false;
    rig.replays.switch_voices();
    let thread = lock(&second).take().expect("pressed");
    thread.join().expect("switched");
    assert_eq!(rig.fake.voices_asked(), [true, false, true]);
}

#[test]
fn names_start_at_the_first_picture() {
    let rig = Rig::new();
    rig.fake.share_from(10, 13);
    rig.fake.push_sound_from(Track::Person("ana".into()), 0, 5);
    rig.fake.push_sound_from(Track::Person("ben".into()), 11, 1);
    let (watch, _changed) = rig.replays.watch();
    rig.step();
    let files = watch.source().unwrap().files().expect("the files");
    let people = |recorded: ReplayRecorded| recorded.sounds.people.into_iter().collect::<Vec<_>>();
    assert_eq!(
        people(files.recorded_at_all()),
        ["ana", "ben"],
        "both stored"
    );
    assert_eq!(people(files.recorded(Part::Last { seconds: 60 })), ["ben"]);
}

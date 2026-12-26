//! Local replay recording through a real SFU: a share is recorded with nobody watching, its video
//! and sound read back on one clock, voices kept only for who may be, a rejoin carries on, and
//! with recording off nothing is made.
//!
//!   native/crates/semaphore-media-livekit/proof/test-replay.sh
//!
//! Needs `LK_URL` and the pinned OpenH264 (`SEMAPHORE_OPENH264_PATH`); skips, loudly, without.

// The check for threads and files left behind reads /proc.
#![cfg(target_os = "linux")]

#[path = "../examples/common/token.rs"]
mod token;

use semaphore_core::model::{ScreenShareRequest, ShareResolution, ShareVideoCodec};
use semaphore_core::platform::MediaEngine;
use semaphore_media_livekit::audio::apm::AudioProcessing;
use semaphore_media_livekit::audio::system::{
    CaptureScope, SystemAudioCallback, SystemAudioCapture, SystemAudioSupport,
};
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::audio::{AudioStream, ErrorCallback};
use semaphore_media_livekit::testing::ToneMic;
use semaphore_media_livekit::{
    Capturing, EngineOptions, LiveKitEngine, OnEnded, OnFrame, ReplayOptions, ReplaySnapshot,
    ReplayState, SourceFrame, VideoCaptureSource, VideoSources, openh264,
};
use semaphore_replay::{Limits, Record, Track};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(40);
const LIMIT: Duration = Duration::from_secs(300);
const SIZE: (u32, u32) = (640, 360);

/// The moment the picture turns from flat to busy and the sound from silence to a tone.
type Go = Arc<AtomicBool>;

struct Running(Go, Option<std::thread::JoinHandle<()>>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
        if let Some(thread) = self.1.take() {
            let _ = thread.join();
        }
    }
}

/// Runs `tick` every `period` until dropped.
fn every(period: Duration, mut tick: impl FnMut() + Send + 'static) -> Running {
    let on: Go = Arc::new(AtomicBool::new(true));
    let running = on.clone();
    let thread = std::thread::spawn(move || {
        let mut next = Instant::now();
        while running.load(Ordering::SeqCst) {
            tick();
            next += period;
            // Pacing a capture clock.
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    });
    Running(on, Some(thread))
}

struct Screen(Go);

impl VideoCaptureSource for Screen {
    fn start(self: Box<Self>, mut on_frame: OnFrame, _: OnEnded) -> Result<Capturing, String> {
        let (width, height) = SIZE;
        let mut data = vec![90u8; (width * height * 4) as usize];
        let mut seed = 1u32;
        let go = self.0;
        Ok(Capturing::new(every(
            Duration::from_micros(16_667),
            move || {
                if go.load(Ordering::SeqCst) {
                    for block in data.chunks_mut(32) {
                        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        block.fill((seed >> 24) as u8);
                    }
                }
                on_frame(SourceFrame::Bgra {
                    width,
                    height,
                    stride: width * 4,
                    data: &data,
                });
            },
        )))
    }
}

struct Screens(Go);

impl VideoSources for Screens {
    fn camera(&self, _: Option<&str>) -> Result<Box<dyn VideoCaptureSource>, String> {
        Err("no camera".into())
    }

    fn screen(&self, _: &ScreenShareRequest) -> Result<Box<dyn VideoCaptureSource>, String> {
        Ok(Box::new(Screen(self.0.clone())))
    }
}

struct Sound(Go);

impl SystemAudioCapture for Sound {
    fn support(&self) -> SystemAudioSupport {
        SystemAudioSupport::Supported
    }

    fn start(
        &self,
        _: CaptureScope,
        mut on_audio: SystemAudioCallback,
        _: ErrorCallback,
    ) -> Result<AudioStream, String> {
        let go = self.0.clone();
        let mut tone = ToneMic::new(660.0, 0.3);
        Ok(AudioStream::new(every(
            Duration::from_millis(10),
            move || {
                let mut mono = [0i16; 480];
                if go.load(Ordering::SeqCst) {
                    tone.fill(&mut mono);
                }
                let stereo: Vec<f32> = mono
                    .iter()
                    .flat_map(|s| [f32::from(*s) / f32::from(i16::MAX); 2])
                    .collect();
                on_audio(&stereo);
            },
        )))
    }
}

async fn join(url: &str, room: &str, identity: &str, go: &Go) -> LiveKitEngine {
    let io = VirtualIo::new();
    let mut tone = ToneMic::new(523.0, 0.2);
    io.set_mic(Box::new(move |frame| tone.fill(frame)));
    let engine = LiveKitEngine::new(EngineOptions {
        audio_io: Arc::new(io),
        processing: AudioProcessing::OFF,
        video_sources: Arc::new(Screens(go.clone())),
        system_audio: Some(Arc::new(Sound(go.clone()))),
        ..EngineOptions::default()
    });
    engine.set_openh264(true);
    engine
        .connect(
            url.to_owned(),
            token::dev_token(room, identity, identity),
            1,
        )
        .await
        .expect("joins");
    engine
}

async fn share(engine: &LiveKitEngine) {
    let started = engine
        .start_screen_share(ScreenShareRequest {
            source_id: Some("screen:1".into()),
            resolution: ShareResolution::Native,
            fps: 60,
            audio: true,
        })
        .await
        .expect("the share starts");
    assert_eq!(started.codec, ShareVideoCodec::H264);
}

async fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !holds() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn records(snapshot: &ReplaySnapshot, track: &Track) -> Vec<Record> {
    snapshot.files.records(track, 0).collect()
}

fn last(snapshot: &ReplaySnapshot, track: &Track) -> u64 {
    records(snapshot, track).last().map_or(0, |r| r.time)
}

async fn snapshot_with(
    engine: &LiveKitEngine,
    what: &str,
    holds: impl Fn(&ReplaySnapshot) -> bool,
) -> ReplaySnapshot {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(snapshot) = engine.replay_snapshot()
            && holds(&snapshot)
        {
            return snapshot;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn recordings(folder: &Path) -> usize {
    std::fs::read_dir(folder).map_or(0, |entries| entries.count())
}

/// This process's threads of a recording, and its open files under `folder`.
fn left_behind(folder: &Path) -> (Vec<String>, usize) {
    let threads = std::fs::read_dir("/proc/self/task")
        .unwrap()
        .flatten()
        .filter_map(|task| std::fs::read_to_string(task.path().join("comm")).ok())
        // By whole name: the test binary's own threads are called replay-<hash>.
        .filter(|name| {
            matches!(
                name.trim(),
                "replay-sound" | "replay-video" | "replay-writer"
            )
        })
        .collect();
    let files = std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .flatten()
        .filter_map(|fd| std::fs::read_link(fd.path()).ok())
        .filter(|target| target.starts_with(folder))
        .count();
    (threads, files)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_share_is_recorded_on_one_clock_and_not_at_all_when_off() {
    let Ok(url) = std::env::var("LK_URL") else {
        eprintln!("SKIPPED: no LK_URL");
        return;
    };
    let Some(path) = std::env::var_os(openh264::PATH_ENV).filter(|p| !p.is_empty()) else {
        assert!(
            std::env::var("SEMAPHORE_OPENH264_REQUIRED").as_deref() != Ok("1"),
            "{} is not set, and SEMAPHORE_OPENH264_REQUIRED=1",
            openh264::PATH_ENV
        );
        eprintln!("SKIPPED: {} is not set", openh264::PATH_ENV);
        return;
    };
    openh264::load(Path::new(&path)).expect("load the pinned OpenH264");
    tokio::time::timeout(LIMIT, run(url))
        .await
        .expect("in time");
}

async fn run(url: String) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let room = format!("replay-{nanos}");
    let folder = std::env::temp_dir().join(format!("replay-real-{nanos}"));
    let options = ReplayOptions {
        folder: folder.clone(),
        limits: Limits {
            min_free_to_start: 0,
            min_free_after: 0,
            ..Limits::default()
        },
    };
    let go: Go = Arc::default();
    let ana = join(&url, &room, "ana", &go).await;
    let bob = join(&url, &room, "bob", &Go::default()).await;
    // In the call and not on the list.
    let cam = join(&url, &room, "cam", &Go::default()).await;

    ana.set_replay_recording(Some(options.clone()));
    ana.set_replay_mic(true);
    ana.set_replay_others(true);
    ana.set_replay_people(["bob".to_owned()].into());
    share(&ana).await;
    assert_eq!(ana.share_keeps_top_layer_for_test(), Some(true));
    assert_eq!(ana.replay_status().state, ReplayState::Recording);

    // Past the SFU's dynacast delay with nobody watching, and past the first keyframes.
    tokio::time::sleep(Duration::from_secs(6)).await;
    // A second of picture and tone, a second without, eight times over.
    for flash in 0..16 {
        go.store(flash % 2 == 0, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    go.store(true, Ordering::SeqCst);
    let bobs = Track::Person("bob".into());
    let held = snapshot_with(&ana, "every track", |s| {
        !records(s, &bobs).is_empty() && !records(s, &Track::Mic).is_empty()
    })
    .await;

    let video = records(&held, &Track::Video);
    let sound = records(&held, &Track::ShareSound);
    assert!(video.len() > 300, "{} video frames", video.len());
    assert!(video[0].keyframe);
    assert!(video.windows(2).all(|p| p[0].time < p[1].time));
    // Each tone that starts after quiet, and the first busy frame around it.
    let beeps: Vec<u64> = sound
        .windows(2)
        .filter(|p| p[0].data.len() <= 100 && p[1].data.len() > 100)
        .map(|p| p[1].time)
        .collect();
    let mut apart: Vec<i64> = beeps
        .iter()
        .filter_map(|&beep| {
            let quiet = video
                .iter()
                .filter(|r| r.time + 500_000 >= beep && r.time + 200_000 < beep)
                .map(|r| r.data.len())
                .max()?;
            let flash = video
                .iter()
                .find(|r| r.time + 200_000 >= beep && r.data.len() > quiet * 2)?
                .time;
            Some(flash as i64 - beep as i64)
        })
        .collect();
    println!("picture and share sound are {apart:?} us apart");
    assert!(apart.len() >= 5, "{} beeps", beeps.len());
    // One flash is only as exact as its parts: the 40 ms a count may be off the clock, a 20 ms
    // sound packet and a 17 ms frame. The middle of them all is held to their sum.
    apart.sort_unstable();
    let median = (apart[(apart.len() - 1) / 2] + apart[apart.len() / 2]) / 2;
    assert!(median.abs() <= 80_000, "{median} us");
    assert!(records(&held, &Track::Person("cam".into())).is_empty());

    // The app's own rejoin: a new room, a new track for each.
    let before = last(&held, &Track::Video);
    let bobs_before = last(&held, &bobs);
    ana.drop_room_for_test();
    eventually("the rejoin", || ana.snapshot().rejoins == 1).await;
    eventually("the top layer is kept on the new track", || {
        ana.share_keeps_top_layer_for_test() == Some(true)
    })
    .await;
    let rejoined = last(
        &snapshot_with(&ana, "video again", |s| last(s, &Track::Video) > before).await,
        &Track::Video,
    );
    snapshot_with(&ana, "and it goes on", |s| {
        last(s, &Track::Video) > rejoined + 3_000_000 && last(s, &bobs) > bobs_before + 3_000_000
    })
    .await;

    ana.stop_screen_share().await;
    assert_eq!(ana.replay_status().state, ReplayState::Stopped);
    assert!(ana.replay_snapshot().is_none());
    assert!(!records(&held, &Track::Video).is_empty(), "still held");
    drop(held);
    eventually("the recording is deleted", || recordings(&folder) == 0).await;

    // Switched off while sharing: the top layer goes back to following who watches.
    ana.set_replay_recording(Some(options.clone()));
    share(&ana).await;
    assert_eq!(ana.share_keeps_top_layer_for_test(), Some(true));
    ana.set_replay_recording(None);
    assert_eq!(ana.share_keeps_top_layer_for_test(), Some(false));
    ana.stop_screen_share().await;

    // The same when the disk runs out under a recording.
    let mut full = options.clone();
    full.limits.min_free_after = u64::MAX;
    full.limits.free_check_interval = Duration::from_secs(3);
    ana.set_replay_recording(Some(full));
    share(&ana).await;
    assert_eq!(ana.share_keeps_top_layer_for_test(), Some(true));
    eventually("the disk fills", || {
        ana.replay_status().state == ReplayState::DiskFull
    })
    .await;
    eventually("the top layer is let go", || {
        ana.share_keeps_top_layer_for_test() == Some(false)
    })
    .await;
    ana.stop_screen_share().await;

    // Off: the same share, with nothing of a recording.
    ana.set_replay_recording(None);
    share(&ana).await;
    assert_eq!(ana.share_keeps_top_layer_for_test(), Some(false));
    assert_eq!(ana.replay_status().state, ReplayState::Off);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(recordings(&folder), 0);
    assert_eq!(left_behind(&folder).0, Vec::<String>::new());
    ana.stop_screen_share().await;

    ana.set_replay_recording(Some(options));
    share(&ana).await;
    snapshot_with(&ana, "recording again", |s| {
        !records(s, &Track::Video).is_empty()
    })
    .await;
    let (threads, files) = left_behind(&folder);
    assert!(!threads.is_empty() && files > 0, "{threads:?} {files}");
    drop(ana);
    assert_eq!(
        left_behind(&folder).1,
        0,
        "files open after the engine's drop"
    );
    // A joined thread can stay listed for a moment.
    let listed = Instant::now() + Duration::from_secs(1);
    while !left_behind(&folder).0.is_empty() {
        assert!(Instant::now() < listed, "{:?}", left_behind(&folder).0);
        tokio::task::yield_now().await;
    }

    bob.disconnect().await;
    cam.disconnect().await;
    let _ = std::fs::remove_dir_all(&folder);
}

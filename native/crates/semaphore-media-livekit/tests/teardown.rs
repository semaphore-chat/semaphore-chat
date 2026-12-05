//! What a call leaves behind in the process once it ends: the WebRTC runtime (LiveKit's
//! `LkRuntime`, its `PeerConnectionFactory` and their threads), and the anonymous memory.
//!
//!   native/crates/semaphore-media-livekit/proof/test-teardown.sh
//!
//! A publisher and a viewer in this one process join a real room, the viewer decodes the camera,
//! both leave, three times over. After each call the runtime and its threads must be gone, and
//! each engine must have trimmed the allocator itself (the memory is sampled after that trim, never
//! one of the test's). Each stage prints a `TEARDOWN` line for the proof script. With
//! `TEARDOWN_REPORT=1` it only reports, for measuring a build that doesn't release everything.
//!
//! Its own test binary with a single test: it reads this process's threads and memory.
#![cfg(all(target_os = "linux", target_env = "gnu"))]

#[path = "../examples/common/token.rs"]
mod token;

use livekit::rtc_engine::lk_runtime::LkRuntime;
use semaphore_core::model::VideoDemand;
use semaphore_core::platform::MediaEngine;
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::testing::FakeVideoSources;
use semaphore_media_livekit::{EngineOptions, LiveKitEngine, VideoFrameRef, VideoSink};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);
/// How long the runtime may take to go, and the engines to trim after it, once both have left.
/// It is usually gone within 50 ms; once in a few dozen calls a thread took about 10 s to exit,
/// so the bound is generous.
const RELEASE: Duration = Duration::from_secs(30);
/// Past this, the threads still there are printed.
const SLOW_RELEASE: Duration = Duration::from_secs(2);
const CYCLES: u32 = 3;
/// Generous on purpose: a call's anonymous memory after leaving may not keep growing call to call
/// by more than this. A leaked runtime with decoders costs far more.
const GROWTH_LIMIT_KB: i64 = 48 * 1024;

/// Thread names (as `comm` truncates them to 15 bytes) that only a live WebRTC runtime has, and
/// a native audio source's queue.
const WEBRTC_THREADS: [&str; 5] = [
    "signaling_threa",
    "network_thread",
    "worker_thread",
    "SyntheticAudioD",
    "AudioSourceCapt",
];

#[derive(Default)]
struct Frames {
    seen: Mutex<HashMap<String, u64>>,
}

impl Frames {
    fn of(&self, sid: &str) -> u64 {
        self.seen
            .lock()
            .unwrap()
            .get(sid)
            .copied()
            .unwrap_or_default()
    }
}

impl VideoSink for Frames {
    fn on_frame(&self, track_sid: &str, _frame: &VideoFrameRef<'_>) {
        *self
            .seen
            .lock()
            .unwrap()
            .entry(track_sid.to_owned())
            .or_default() += 1;
    }

    fn on_track_ended(&self, _track_sid: &str) {}
}

struct Peer {
    engine: LiveKitEngine,
    frames: Arc<Frames>,
}

impl Peer {
    fn new() -> Self {
        let frames = Arc::new(Frames::default());
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(VirtualIo::new()),
            video_sources: Arc::new(FakeVideoSources::default()),
            ..EngineOptions::default()
        });
        engine.set_video_sink(frames.clone());
        Self { engine, frames }
    }
}

fn thread_names() -> Vec<String> {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
        .map(|name| name.trim_end().to_owned())
        .collect()
}

fn webrtc_threads(names: &[String]) -> usize {
    names
        .iter()
        .filter(|name| WEBRTC_THREADS.contains(&name.as_str()))
        .count()
}

fn anonymous_kb() -> i64 {
    std::fs::read_to_string("/proc/self/smaps_rollup")
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("Anonymous:"))
        .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
        .unwrap()
}

#[derive(Clone, Copy)]
struct Sample {
    alive: bool,
    webrtc_threads: usize,
    threads: usize,
    anon_kb: i64,
}

fn sample(runtime: &Weak<LkRuntime>, engines: &[&LiveKitEngine]) -> Sample {
    let alive = runtime.strong_count() > 0;
    for engine in engines {
        assert_eq!(
            engine.webrtc_alive(),
            alive,
            "the engine's probe agrees with LiveKit's runtime"
        );
    }
    // After asking the engines, so the baseline also shows asking makes no runtime.
    let names = thread_names();
    Sample {
        alive,
        webrtc_threads: webrtc_threads(&names),
        threads: names.len(),
        anon_kb: anonymous_kb(),
    }
}

fn report(cycle: u32, stage: &str, sample: Sample, extra: &str) {
    println!(
        "TEARDOWN cycle={cycle} stage={stage} alive={} webrtc_threads={} threads={} anon_kb={}{extra}",
        sample.alive, sample.webrtc_threads, sample.threads, sample.anon_kb
    );
}

async fn eventually(what: &str, deadline: Duration, mut check: impl FnMut() -> bool) {
    let started = Instant::now();
    while started.elapsed() < deadline {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what}: still false after {deadline:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs LiveKit: run proof/test-teardown.sh"]
async fn leaving_a_call_releases_the_webrtc_runtime_and_its_memory() {
    let Ok(url) = std::env::var("LK_URL") else {
        panic!("no LK_URL: run proof/test-teardown.sh");
    };
    let report_only = std::env::var("TEARDOWN_REPORT").is_ok_and(|v| v == "1");
    // As the app has it (`semaphore_ui::messages::tune_allocator`): a fixed mmap threshold, so
    // freed video frames go back to the OS instead of raising glibc's threshold into the arenas.
    // SAFETY: `mallopt` only changes allocator parameters.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
    }
    let sender = Peer::new();
    let viewer = Peer::new();
    let engines = [&sender.engine, &viewer.engine];
    let baseline = sample(&Weak::new(), &engines);
    assert!(!baseline.alive && baseline.webrtc_threads == 0);
    report(0, "baseline", baseline, "");

    let mut after_leave = Vec::new();
    for cycle in 1..=CYCLES {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let room = format!("teardown-{cycle}-{nanos}");
        let call = u64::from(cycle);
        let token = token::dev_token_publishing(&room, "sender", "sender", None);
        sender
            .engine
            .connect(url.clone(), token, call)
            .await
            .expect("joins");
        let token = token::dev_token_publishing(&room, "viewer", "viewer", None);
        viewer
            .engine
            .connect(url.clone(), token, call)
            .await
            .expect("joins");
        // The runtime the two calls share, without keeping it: there is one while in a call.
        let runtime = Arc::downgrade(&LkRuntime::instance());

        sender
            .engine
            .set_camera(true)
            .await
            .expect("the camera starts");
        let sid = sender
            .engine
            .snapshot()
            .voice
            .participants
            .into_iter()
            .find(|p| p.identity == "sender")
            .and_then(|p| p.camera)
            .expect("our camera is in our own view")
            .track_sid;
        eventually("the viewer sees the camera", WAIT, || {
            viewer
                .engine
                .snapshot()
                .voice
                .participants
                .iter()
                .any(|p| p.identity == "sender" && p.camera.is_some())
        })
        .await;
        viewer.engine.set_video_demands(vec![VideoDemand {
            track_sid: sid.clone(),
            width_px: 1280,
            height_px: 720,
            focused: true,
        }]);
        eventually("the viewer decodes", WAIT, || viewer.frames.of(&sid) >= 60).await;
        let in_call = sample(&runtime, &engines);
        assert!(in_call.alive && in_call.webrtc_threads > 0);
        report(cycle, "in_call", in_call, "");

        let trims_before = engines.map(LiveKitEngine::allocator_trims);
        sender.engine.disconnect().await;
        viewer.engine.disconnect().await;
        let left = Instant::now();
        let (mut released_ms, mut trimmed_ms) = (None, None);
        let mut lingering_reported = false;
        while left.elapsed() < RELEASE {
            if released_ms.is_none()
                && runtime.strong_count() == 0
                && webrtc_threads(&thread_names()) == 0
            {
                released_ms = Some(left.elapsed().as_millis());
            }
            // Each engine trims once the runtime is gone, after its own look (once a second).
            if trimmed_ms.is_none()
                && engines
                    .iter()
                    .zip(trims_before)
                    .all(|(engine, before)| engine.allocator_trims() > before)
            {
                trimmed_ms = Some(left.elapsed().as_millis());
            }
            if released_ms.is_none() && !lingering_reported && left.elapsed() > SLOW_RELEASE {
                lingering_reported = true;
                let names = thread_names();
                println!(
                    "TEARDOWN cycle={cycle} slow_release alive={} webrtc_threads={:?}",
                    runtime.strong_count() > 0,
                    names
                        .iter()
                        .filter(|name| WEBRTC_THREADS.contains(&name.as_str()))
                        .collect::<Vec<_>>()
                );
            }
            if released_ms.is_some() && trimmed_ms.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let left_behind = sample(&runtime, &engines);
        let ms = |at: Option<u128>| at.map_or("never".to_owned(), |ms| ms.to_string());
        report(
            cycle,
            "after_leave",
            left_behind,
            &format!(
                " released_ms={} engine_trimmed_ms={}",
                ms(released_ms),
                ms(trimmed_ms)
            ),
        );
        if !report_only {
            assert!(
                !left_behind.alive,
                "cycle {cycle}: the WebRTC runtime outlived the call"
            );
            assert_eq!(
                left_behind.webrtc_threads,
                0,
                "cycle {cycle}: WebRTC threads outlived the call: {:?}",
                thread_names()
            );
            assert!(
                trimmed_ms.is_some(),
                "cycle {cycle}: the engines didn't trim after the runtime went"
            );
        }
        after_leave.push(left_behind);
    }

    let growth = after_leave.last().unwrap().anon_kb - after_leave[0].anon_kb;
    println!(
        "TEARDOWN summary growth_kb={growth} baseline_anon_kb={} first_after_leave_kb={} last_after_leave_kb={}",
        baseline.anon_kb,
        after_leave[0].anon_kb,
        after_leave.last().unwrap().anon_kb
    );
    if !report_only {
        assert!(
            growth < GROWTH_LIMIT_KB,
            "anonymous memory after leaving grew {growth} kB over {CYCLES} calls"
        );
    }
}

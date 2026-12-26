//! Server-side blips mid-call, with the engine as the app runs it (a `TokenSource` minting fresh
//! tokens for rejoins). A person counts as back when their own tone comes out of the other's mixer
//! again, not when the connection says so.
//!
//!   native/crates/semaphore-media-livekit/proof/test-blip.sh [cargo test filter]
//!
//! The faults are the server's: LiveKit frozen (`docker pause`) for 10, 45 and 90 s, and LiveKit
//! killed and answered by a "503 no available server" stand-in for 20 s before it starts again with
//! no rooms (what node `ace` did on 2026-12-05). The test can't run docker inside the build image,
//! so it asks `scripts/voice-fault.sh` on the host through files in `BLIP_DIR`. The tests are
//! `#[ignore]`d, so a plain `cargo test` reports them as skipped; `test-blip.sh` runs them with
//! `--ignored`. Without `LK_URL` and `BLIP_DIR` each still returns early, loudly. They must run one
//! at a time (`--test-threads=1`), because a fault hits every room on the server.

#[path = "../examples/common/token.rs"]
mod token;

use semaphore_core::model::VoiceStatus;
use semaphore_core::platform::{CoreError, MediaEngine};
use semaphore_media_livekit::audio::apm::AudioProcessing;
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::testing::{SpeakerTap, ToneMic};
use semaphore_media_livekit::{EngineOptions, LiveKitEngine, RejoinPolicy, TokenSource};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const WINDOW: usize = 9600; // 200 ms
const AMPLITUDE: f64 = 0.2;
const HEARD_RMS: f64 = 800.0;
const A_HZ: f64 = 523.0;
const B_HZ: f64 = 743.0;

/// A new token per rejoin, as the app's `CoreTokens` asks the backend for one.
struct DevTokens {
    room: String,
    identity: String,
}

impl TokenSource for DevTokens {
    fn room_close_ends_call(&self, _call: u64) -> bool {
        false
    }

    fn token(&self, _call: u64) -> Pin<Box<dyn Future<Output = Result<String, CoreError>> + Send>> {
        let token = token::dev_token(&self.room, &self.identity, &self.identity);
        Box::pin(async move { Ok(token) })
    }
}

struct Peer {
    engine: LiveKitEngine,
    _io: VirtualIo,
    tap: SpeakerTap,
}

impl Peer {
    async fn join(url: &str, room: &str, identity: &str, hz: f64, rejoin: RejoinPolicy) -> Self {
        let io = VirtualIo::new();
        let mut tone = ToneMic::new(hz, AMPLITUDE);
        io.set_mic(Box::new(move |frame| tone.fill(frame)));
        let tap = SpeakerTap::new(WINDOW);
        let sink = tap.clone();
        io.set_speaker(Box::new(move |frame| sink.push(frame)));
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io.clone()),
            processing: AudioProcessing::OFF,
            rejoin,
            ..EngineOptions::default()
        });
        engine.set_token_source(Arc::new(DevTokens {
            room: room.to_owned(),
            identity: identity.to_owned(),
        }));
        engine
            .connect(
                url.to_owned(),
                token::dev_token(room, identity, identity),
                1,
            )
            .await
            .expect("joins");
        Self {
            engine,
            _io: io,
            tap,
        }
    }
}

fn room_name(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!("blip-{test}-{nanos}")
}

async fn eventually(what: &str, deadline: Duration, mut check: impl FnMut() -> bool) {
    let started = Instant::now();
    while started.elapsed() < deadline {
        if check() {
            println!("{what}: {} ms", started.elapsed().as_millis());
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what}: still false after {deadline:?}");
}

struct Rig {
    url: String,
    dir: PathBuf,
}

macro_rules! rig {
    () => {
        match (std::env::var("LK_URL"), std::env::var("BLIP_DIR")) {
            (Ok(url), Ok(dir)) if PathBuf::from(&dir).join("ready").exists() => Rig {
                url,
                dir: PathBuf::from(dir),
            },
            _ => {
                eprintln!("SKIPPED: no LK_URL, or no voice-fault daemon at BLIP_DIR");
                return;
            }
        }
    };
}

impl Rig {
    /// Asks the host for a fault and returns once it is over (for `restart`, once LiveKit answers).
    async fn fault(&self, verb: &str, secs: u64) {
        let id = format!(
            "{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let tmp = self.dir.join(format!("tmp-{id}"));
        std::fs::write(&tmp, format!("{verb} {secs}\n")).expect("writes the request");
        std::fs::rename(&tmp, self.dir.join(format!("req-{id}"))).expect("posts the request");
        let done = self.dir.join(format!("done-{id}"));
        let deadline = Instant::now() + Duration::from_secs(secs + 120);
        // Bounded poll: the daemon answers when the fault is over.
        while Instant::now() < deadline {
            if let Ok(result) = std::fs::read_to_string(&done) {
                assert_eq!(result.trim(), "ok", "the fault daemon said: {result}");
                println!("fault {verb} {secs}s over");
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the fault daemon never finished {verb} {secs}");
    }
}

/// Both hear each other, by tone, for 3 s without a break, starting within `deadline`. A burst
/// that breaks off doesn't count: right after a freeze the jitter buffer can play what it held and
/// go quiet again before the stream settles (seen once in the 10 s freeze, where the SDK never even
/// noticed), so the clock restarts at every break.
async fn both_hear(a: &Peer, b: &Peer, what: &str, deadline: Duration) {
    const HOLD: Duration = Duration::from_secs(3);
    let started = Instant::now();
    let mut since: Option<Instant> = None;
    let mut breaks = 0u32;
    while started.elapsed() < deadline + HOLD {
        if a.tap.rms_at(B_HZ) > HEARD_RMS && b.tap.rms_at(A_HZ) > HEARD_RMS {
            let first = *since.get_or_insert_with(Instant::now);
            if first.elapsed() >= HOLD {
                println!(
                    "{what}: {} ms, held {HOLD:?} ({breaks} early breaks)",
                    (first - started).as_millis()
                );
                return;
            }
        } else if since.take().is_some() {
            breaks += 1;
        } else if started.elapsed() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what}: never held {HOLD:?} within {deadline:?} ({breaks} early breaks)");
}

fn report(name: &str, peer: &Peer) {
    let snapshot = peer.engine.snapshot();
    println!(
        "{name}: status={:?} rejoins={} last_error={:?}",
        snapshot.voice.status, snapshot.rejoins, snapshot.last_error
    );
}

/// Becomes true once the peer's call leaves `Connected`, from now on.
fn noticed(peer: &Peer) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let mut reports = peer.engine.subscribe();
    let set = flag.clone();
    tokio::spawn(async move {
        loop {
            if reports.borrow_and_update().voice.status != VoiceStatus::Connected {
                set.store(true, Ordering::Relaxed);
                return;
            }
            if reports.changed().await.is_err() {
                return;
            }
        }
    });
    flag
}

/// Two in a call, a fault, and both must hear each other again within `recover` of its end.
async fn blip(
    rig: &Rig,
    test: &str,
    verb: &str,
    secs: u64,
    recover: Duration,
    policy: RejoinPolicy,
) -> (Peer, Peer) {
    let room = room_name(test);
    let a = Peer::join(&rig.url, &room, "a", A_HZ, policy).await;
    let b = Peer::join(&rig.url, &room, "b", B_HZ, policy).await;
    both_hear(
        &a,
        &b,
        "both audible before the fault",
        Duration::from_secs(20),
    )
    .await;

    let a_noticed = noticed(&a);
    let b_noticed = noticed(&b);
    rig.fault(verb, secs).await;
    // A short freeze can pass before the SDK's ping timeout; a restart can't go unnoticed.
    let noticed_a = a_noticed.load(Ordering::Relaxed);
    let noticed_b = b_noticed.load(Ordering::Relaxed);
    println!("noticed during the fault: a={noticed_a} b={noticed_b}");
    if verb == "restart" {
        assert!(
            noticed_a && noticed_b,
            "a restart that nobody noticed tests nothing"
        );
    }
    report("a after the fault", &a);
    report("b after the fault", &b);

    both_hear(&a, &b, "both audible again after the fault", recover).await;
    eventually("both connected", Duration::from_secs(10), || {
        a.engine.snapshot().voice.status == VoiceStatus::Connected
            && b.engine.snapshot().voice.status == VoiceStatus::Connected
    })
    .await;
    report("a recovered", &a);
    report("b recovered", &b);
    (a, b)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs LiveKit and scripts/voice-fault.sh: run proof/test-blip.sh"]
async fn a_10s_server_freeze_is_survived() {
    let rig = rig!();
    let (a, b) = blip(
        &rig,
        "pause10",
        "pause",
        10,
        Duration::from_secs(60),
        RejoinPolicy::default(),
    )
    .await;
    a.engine.disconnect().await;
    b.engine.disconnect().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs LiveKit and scripts/voice-fault.sh: run proof/test-blip.sh"]
async fn a_45s_server_freeze_is_survived() {
    let rig = rig!();
    let (a, b) = blip(
        &rig,
        "pause45",
        "pause",
        45,
        Duration::from_secs(90),
        RejoinPolicy::default(),
    )
    .await;
    a.engine.disconnect().await;
    b.engine.disconnect().await;
}

/// Past the SDK's 60 s budget: only the engine's own rejoin brings the call back.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs LiveKit and scripts/voice-fault.sh: run proof/test-blip.sh"]
async fn a_90s_server_freeze_is_survived_by_rejoining() {
    let rig = rig!();
    let (a, b) = blip(
        &rig,
        "pause90",
        "pause",
        90,
        Duration::from_secs(90),
        RejoinPolicy::default(),
    )
    .await;
    assert!(
        a.engine.snapshot().rejoins + b.engine.snapshot().rejoins > 0,
        "the SDK gives up at 60 s, so a rejoin must have done it"
    );
    a.engine.disconnect().await;
    b.engine.disconnect().await;
}

/// The 2026-12-05 shape: the server dies with its rooms, and the first handshakes get 503s.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs LiveKit and scripts/voice-fault.sh: run proof/test-blip.sh"]
async fn a_server_restart_behind_503s_is_survived() {
    let rig = rig!();
    let (a, b) = blip(
        &rig,
        "restart",
        "restart",
        20,
        Duration::from_secs(90),
        RejoinPolicy::default(),
    )
    .await;
    a.engine.disconnect().await;
    b.engine.disconnect().await;
}

/// The watchdog's path, with a real server: an SDK left `Reconnecting` past `stuck_after` is cut
/// off, and the engine's own rejoin (closing a room on a frozen server first) brings the call back.
/// 5 s here so a 45 s freeze trips it; the app's is 75 s.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs LiveKit and scripts/voice-fault.sh: run proof/test-blip.sh"]
async fn a_reconnect_stuck_past_the_watchdog_is_replaced_by_a_rejoin() {
    let rig = rig!();
    let policy = RejoinPolicy {
        stuck_after: Duration::from_secs(5),
        ..RejoinPolicy::default()
    };
    let (a, b) = blip(
        &rig,
        "watchdog",
        "pause",
        45,
        Duration::from_secs(90),
        policy,
    )
    .await;
    assert!(
        a.engine.snapshot().rejoins >= 1 && b.engine.snapshot().rejoins >= 1,
        "the watchdog rejoined both"
    );
    a.engine.disconnect().await;
    b.engine.disconnect().await;
}

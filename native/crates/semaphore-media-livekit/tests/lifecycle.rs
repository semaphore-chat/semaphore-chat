//! Joins, leaves, rejoins and camera or share starts that overlap, against a real SFU and real
//! libwebrtc. Whatever the order, a call only ends its own room, video and audio, and nothing is
//! captured or sent that the engine doesn't report as on. `hold_for_test` and the fakes' holds
//! make each overlap happen.
//!
//!   native/crates/semaphore-media-livekit/proof/test-lifecycle.sh
//!
//! Each test skips, loudly, without `LK_URL`, because `cargo test` alone has no server.

#[path = "../examples/common/server_api.rs"]
mod server_api;
#[path = "../examples/common/token.rs"]
mod token;

use semaphore_core::model::{LocalShare, ScreenShareRequest, ShareResolution, VoiceStatus};
use semaphore_core::platform::{CoreError, MediaEngine, MicStart};
use semaphore_media_livekit::audio::apm::AudioProcessing;
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::testing::{
    FakeSystemAudio, FakeVideoSources, SpeakerTap, StartHold, ToneMic,
};
use semaphore_media_livekit::{EngineOptions, LiveKitEngine, TestPoint};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

const WINDOW: usize = 9600;
const HEARD_RMS: f64 = 800.0;
const MY_HZ: f64 = 440.0;
const THEIR_HZ: f64 = 1000.0;
const WAIT: Duration = Duration::from_secs(20);
/// How long the server may take to drop us from a room we closed. A loaded one can miss the
/// goodbye and only notice when the connection times out, after about 21 s. A room that was
/// never closed stays connected, and listed, for good.
const GONE: Duration = Duration::from_secs(45);
/// How long a leave may take: it waits for nothing that can hang.
const PROMPT: Duration = Duration::from_secs(8);

macro_rules! server {
    () => {
        match std::env::var("LK_URL") {
            Ok(url) => url,
            Err(_) => {
                eprintln!("SKIPPED: no LK_URL");
                return;
            }
        }
    };
}

fn room_name(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("life-{test}-{nanos}")
}

struct Peer {
    engine: Arc<LiveKitEngine>,
    tap: SpeakerTap,
    sources: Arc<FakeVideoSources>,
    io: VirtualIo,
}

impl Peer {
    fn new(hz: f64) -> Self {
        let io = VirtualIo::new();
        let mut tone = ToneMic::new(hz, 0.2);
        io.set_mic(Box::new(move |frame| tone.fill(frame)));
        let tap = SpeakerTap::new(WINDOW);
        let sink = tap.clone();
        io.set_speaker(Box::new(move |frame| sink.push(frame)));
        let sources = Arc::new(FakeVideoSources::default());
        let engine = Arc::new(LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io.clone()),
            video_sources: sources.clone(),
            system_audio: Some(Arc::new(FakeSystemAudio::default())),
            processing: AudioProcessing::OFF,
            ..EngineOptions::default()
        }));
        Self {
            engine,
            tap,
            sources,
            io,
        }
    }

    async fn join(&self, url: &str, room: &str, identity: &str) -> Result<(), CoreError> {
        let token = token::dev_token(room, identity, identity);
        self.engine.connect(url.to_owned(), token, 1).await
    }

    /// Joins on a task of its own, as core does.
    fn joining(&self, url: &str, room: &str, call: u64) -> JoinHandle<Result<(), CoreError>> {
        let engine = self.engine.clone();
        let (url, token) = (url.to_owned(), token::dev_token(room, "me", "me"));
        tokio::spawn(async move { engine.connect(url, token, call).await })
    }

    async fn leave(&self) {
        tokio::time::timeout(PROMPT, self.engine.disconnect())
            .await
            .expect("leaving returns promptly");
    }

    fn status(&self) -> VoiceStatus {
        self.engine.snapshot().voice.status
    }
}

async fn listener(url: &str, room: &str) -> Peer {
    let peer = Peer::new(THEIR_HZ);
    peer.join(url, room, "them")
        .await
        .expect("the listener joins");
    peer
}

async fn within<T>(what: &str, future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("{what}: nothing after {WAIT:?}"))
}

async fn eventually(what: &str, check: impl FnMut() -> bool) {
    eventually_within(WAIT, what, check).await;
}

async fn eventually_within(limit: Duration, what: &str, mut check: impl FnMut() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(
            started.elapsed() < limit,
            "{what}: still false after {limit:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn holds(what: &str, mut check: impl FnMut() -> bool) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(1500) {
        assert!(check(), "{what}: broke after {:?}", started.elapsed());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn published(url: &str, room: &str) -> Option<Vec<String>> {
    server_api::published(url, room, "me")
}

/// I am in `room` with my mic and nothing else, it and theirs are heard, and it stays so.
async fn assert_in_call(url: &str, room: &str, me: &Peer, them: &Peer) {
    eventually("my mic is published", || {
        published(url, room).is_some_and(|tracks| tracks == ["MICROPHONE"])
    })
    .await;
    eventually("they hear me", || them.tap.rms_at(MY_HZ) > HEARD_RMS).await;
    eventually("I hear them", || me.tap.rms_at(THEIR_HZ) > HEARD_RMS).await;
    holds("the call", || {
        let status = me.status();
        let heard = me.tap.rms_at(THEIR_HZ);
        let tracks = published(url, room);
        let in_call = status == VoiceStatus::Connected
            && heard > HEARD_RMS
            && tracks.as_ref().is_some_and(|t| *t == ["MICROPHONE"]);
        if !in_call {
            let snapshot = me.engine.snapshot();
            println!(
                "not in the call: {status:?} rejoins={} error={:?} heard={heard} tracks={tracks:?}",
                snapshot.rejoins, snapshot.voice.error
            );
        }
        in_call
    })
    .await;
}

async fn assert_not_in(url: &str, room: &str) {
    eventually_within(GONE, "I am gone from the room", || {
        published(url, room).is_none()
    })
    .await;
    holds("out of the room", || published(url, room).is_none()).await;
}

/// Two joins overlap and the newer one's connect finishes first.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_join_that_connects_first_keeps_the_call() {
    let url = server!();
    let (a, b) = (room_name("a"), room_name("b"));
    let (in_a, in_b) = (listener(&url, &a).await, listener(&url, &b).await);
    let me = Peer::new(MY_HZ);
    let slow = me.engine.hold_for_test(TestPoint::Connected);
    let first = me.joining(&url, &a, 1);
    within("the first connect", slow.entered).await.unwrap();
    within("the second join", me.joining(&url, &b, 2))
        .await
        .unwrap()
        .expect("joins B");
    let _ = slow.release.send(());
    assert!(within("the first join", first).await.unwrap().is_err());

    assert_not_in(&url, &a).await;
    assert_in_call(&url, &b, &me, &in_b).await;
    assert!(in_a.tap.rms_at(MY_HZ) < HEARD_RMS);
    assert_eq!(me.engine.snapshot().call, 2);
}

/// Two joins overlap and the older one's connect finishes first.
#[tokio::test(flavor = "multi_thread")]
async fn an_older_join_that_connects_first_gives_way() {
    let url = server!();
    let (a, b) = (room_name("a"), room_name("b"));
    let (in_a, in_b) = (listener(&url, &a).await, listener(&url, &b).await);
    let me = Peer::new(MY_HZ);
    let hold_a = me.engine.hold_for_test(TestPoint::Connected);
    let first = me.joining(&url, &a, 1);
    within("the first connect", hold_a.entered).await.unwrap();
    let hold_b = me.engine.hold_for_test(TestPoint::Connected);
    let second = me.joining(&url, &b, 2);
    within("the second connect", hold_b.entered).await.unwrap();
    let _ = hold_a.release.send(());
    assert!(within("the first join", first).await.unwrap().is_err());
    let _ = hold_b.release.send(());
    within("the second join", second)
        .await
        .unwrap()
        .expect("joins B");

    assert_not_in(&url, &a).await;
    assert_in_call(&url, &b, &me, &in_b).await;
    assert!(in_a.tap.rms_at(MY_HZ) < HEARD_RMS);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leave_while_connecting_stops_the_join() {
    let url = server!();
    let room = room_name("leave-connecting");
    let _them = listener(&url, &room).await;
    let me = Peer::new(MY_HZ);
    let hold = me.engine.hold_for_test(TestPoint::Connected);
    let join = me.joining(&url, &room, 1);
    within("the connect", hold.entered).await.unwrap();
    me.leave().await;
    assert_eq!(me.status(), VoiceStatus::Disconnected);
    // The join ends without waiting for the room.
    assert!(within("the join", join).await.unwrap().is_err());
    let _ = hold.release.send(());
    assert_not_in(&url, &room).await;
    assert_eq!(me.status(), VoiceStatus::Disconnected);
    eventually("the mic is closed", || me.io.open_streams() == 0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leave_while_a_rejoin_sets_the_room_up_is_prompt() {
    let url = server!();
    let room = room_name("leave-rejoin");
    let _them = listener(&url, &room).await;
    let me = Peer::new(MY_HZ);
    me.join(&url, &room, "me").await.unwrap();
    let hold = me.engine.hold_for_test(TestPoint::SetUp);
    me.engine.drop_room_for_test();
    within("the rejoin", hold.entered).await.unwrap();
    me.leave().await;
    assert_eq!(me.status(), VoiceStatus::Disconnected);
    assert_not_in(&url, &room).await;
    eventually("the mic is closed", || me.io.open_streams() == 0).await;
    drop(hold.release);
}

/// The room left behind takes its time to close: the call joined meanwhile is untouched when it
/// does.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_close_leaves_the_next_call_alone() {
    let url = server!();
    let (a, b) = (room_name("a"), room_name("b"));
    let _in_a = listener(&url, &a).await;
    let in_b = listener(&url, &b).await;
    let me = Peer::new(MY_HZ);
    me.join(&url, &a, "me").await.unwrap();
    let hold = me.engine.hold_for_test(TestPoint::Close);
    let engine = me.engine.clone();
    let leave = tokio::spawn(async move { engine.disconnect().await });
    within("the close", hold.entered).await.unwrap();
    within("the next join", me.joining(&url, &b, 2))
        .await
        .unwrap()
        .expect("joins B while A closes");
    let _ = hold.release.send(());
    within("the leave", leave).await.unwrap();

    assert_not_in(&url, &a).await;
    assert_in_call(&url, &b, &me, &in_b).await;
}

/// A move doesn't wait for the old room to close, and a leave doesn't either.
#[tokio::test(flavor = "multi_thread")]
async fn neither_a_move_nor_a_leave_waits_for_a_close() {
    let url = server!();
    let (a, b) = (room_name("a"), room_name("b"));
    let _in_a = listener(&url, &a).await;
    let in_b = listener(&url, &b).await;
    let me = Peer::new(MY_HZ);
    me.join(&url, &a, "me").await.unwrap();
    let held = me.engine.hold_for_test(TestPoint::Close);
    within("the move", me.joining(&url, &b, 2))
        .await
        .unwrap()
        .expect("joins B");
    assert_in_call(&url, &b, &me, &in_b).await;
    drop(held.release);
    let never = me.engine.hold_for_test(TestPoint::Close);
    me.leave().await;
    assert_eq!(me.status(), VoiceStatus::Disconnected);
    eventually("the mic is closed", || me.io.open_streams() == 0).await;
    drop(never.release);
}

fn share(audio: bool) -> ScreenShareRequest {
    ScreenShareRequest {
        source_id: None,
        resolution: ShareResolution::P720,
        fps: 15,
        audio,
    }
}

fn frame_hold() -> (StartHold, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered, entered_rx) = mpsc::channel();
    let (release_tx, release) = mpsc::channel();
    (StartHold { entered, release }, entered_rx, release_tx)
}

async fn entered(rx: mpsc::Receiver<()>) {
    tokio::task::spawn_blocking(move || rx.recv_timeout(WAIT).expect("the capture started"))
        .await
        .unwrap();
}

/// A camera still waiting for its first frame when the call is left.
#[tokio::test(flavor = "multi_thread")]
async fn a_camera_still_starting_when_the_call_ends_is_dropped() {
    let url = server!();
    let (a, b) = (room_name("a"), room_name("b"));
    let _in_a = listener(&url, &a).await;
    let in_b = listener(&url, &b).await;
    let me = Peer::new(MY_HZ);
    me.join(&url, &a, "me").await.unwrap();
    let (hold, started, release) = frame_hold();
    *me.sources.hold_next_camera_frame.lock().unwrap() = Some(hold);
    let engine = me.engine.clone();
    let start = tokio::spawn(async move { engine.set_camera(true).await });
    entered(started).await;
    me.leave().await;
    let camera = me.sources.last_camera().unwrap();
    // At once, not when the first frame is given up on.
    tokio::time::timeout(Duration::from_secs(3), async {
        eventually("the camera is let go", || camera.stopped()).await
    })
    .await
    .expect("the camera is let go at once");
    let _ = release.send(());
    assert!(within("the start", start).await.unwrap().is_err());

    me.join(&url, &b, "me").await.unwrap();
    assert_in_call(&url, &b, &me, &in_b).await;
    assert_eq!(me.engine.snapshot().voice.local.camera, LocalShare::Off);
}

/// The same for a share with audio, moving straight to another room.
#[tokio::test(flavor = "multi_thread")]
async fn a_share_still_starting_when_the_call_moves_is_dropped() {
    let url = server!();
    let (a, b) = (room_name("a"), room_name("b"));
    let _in_a = listener(&url, &a).await;
    let in_b = listener(&url, &b).await;
    let me = Peer::new(MY_HZ);
    me.join(&url, &a, "me").await.unwrap();
    let (hold, started, release) = frame_hold();
    *me.sources.hold_next_screen_frame.lock().unwrap() = Some(hold);
    let engine = me.engine.clone();
    let start = tokio::spawn(async move { engine.start_screen_share(share(true)).await });
    entered(started).await;
    me.join(&url, &b, "me").await.unwrap();
    let _ = release.send(());
    assert!(within("the start", start).await.unwrap().is_err());

    let screen = me.sources.last_screen().unwrap();
    eventually("the capture is let go", || screen.stopped()).await;
    assert_in_call(&url, &b, &me, &in_b).await;
    let local = me.engine.snapshot().voice.local;
    assert_eq!(
        (local.screen, local.screen_audio),
        (LocalShare::Off, LocalShare::Off)
    );
}

/// The picker is open while the call rejoins: the share goes into the new room.
#[tokio::test(flavor = "multi_thread")]
async fn a_share_picked_after_a_rejoin_is_published_in_the_new_room() {
    let url = server!();
    let room = room_name("picker-rejoin");
    let _them = listener(&url, &room).await;
    let me = Peer::new(MY_HZ);
    me.join(&url, &room, "me").await.unwrap();
    let (hold, started, release) = frame_hold();
    *me.sources.hold_next_screen_frame.lock().unwrap() = Some(hold);
    let engine = me.engine.clone();
    let start = tokio::spawn(async move { engine.start_screen_share(share(false)).await });
    entered(started).await;
    me.engine.drop_room_for_test();
    eventually("we rejoined", || {
        me.engine.snapshot().rejoins == 1 && me.status() == VoiceStatus::Connected
    })
    .await;
    let _ = release.send(());
    within("the start", start).await.unwrap().expect("shares");
    eventually("the screen is published", || {
        published(&url, &room).is_some_and(|tracks| tracks.iter().any(|t| t == "SCREEN_SHARE"))
    })
    .await;
    assert_eq!(me.engine.snapshot().voice.local.screen, LocalShare::On);
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_camera_while_a_rejoin_republishes_it_leaves_no_track() {
    let url = server!();
    let room = room_name("stop-republish");
    let them = listener(&url, &room).await;
    let me = Peer::new(MY_HZ);
    me.join(&url, &room, "me").await.unwrap();
    me.engine.set_camera(true).await.unwrap();
    let hold = me.engine.hold_for_test(TestPoint::Republish);
    me.engine.drop_room_for_test();
    within("the republish", hold.entered).await.unwrap();
    let engine = me.engine.clone();
    let stop = tokio::spawn(async move { engine.set_camera(false).await });
    let camera = me.sources.last_camera().unwrap();
    // The capture ends at once, whatever the republish is doing.
    eventually("the camera is let go", || camera.stopped()).await;
    let _ = hold.release.send(());
    within("the stop", stop).await.unwrap().unwrap();
    eventually("we rejoined", || me.status() == VoiceStatus::Connected).await;
    // Neither our own publication (what our tile shows) nor anything the others are told of.
    let no_camera = || {
        let mine = |peer: &Peer| {
            peer.engine
                .snapshot()
                .voice
                .participants
                .into_iter()
                .find(|person| person.identity == "me")
        };
        mine(&me).is_some_and(|me| me.camera.is_none())
            && mine(&them).is_some_and(|me| me.camera.is_none())
            && published(&url, &room).is_some_and(|tracks| tracks == ["MICROPHONE"])
    };
    eventually("no camera track", no_camera).await;
    holds("no camera track", no_camera).await;
}

/// Forwards to the SFU's signal port. While `stalled`, a new connection is accepted and nothing is
/// forwarded; once `deaf`, a connection already open passes nothing more from the server.
struct Proxy {
    url: String,
    stalled: Arc<AtomicBool>,
    accepted: Arc<AtomicUsize>,
    deaf: Arc<tokio::sync::watch::Sender<usize>>,
}

async fn proxy(url: &str) -> Proxy {
    let target = url.trim_start_matches("ws://").to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = Proxy {
        url: format!("ws://{}", listener.local_addr().unwrap()),
        stalled: Arc::default(),
        accepted: Arc::default(),
        deaf: Arc::new(tokio::sync::watch::channel(0).0),
    };
    let (stalled, accepted, deaf) = (
        proxy.stalled.clone(),
        proxy.accepted.clone(),
        proxy.deaf.clone(),
    );
    tokio::spawn(async move {
        loop {
            let (client, _) = listener.accept().await.unwrap();
            let number = accepted.fetch_add(1, Ordering::SeqCst) + 1;
            let (stalled, target) = (stalled.clone(), target.clone());
            let mut deaf = deaf.subscribe();
            tokio::spawn(async move {
                while stalled.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                let server = tokio::net::TcpStream::connect(&target).await.unwrap();
                let (mut from_client, mut to_client) = client.into_split();
                let (mut from_server, mut to_server) = server.into_split();
                tokio::select! {
                    _ = tokio::io::copy(&mut from_client, &mut to_server) => {}
                    _ = async {
                        tokio::select! {
                            _ = tokio::io::copy(&mut from_server, &mut to_client) => {}
                            // The value `wait_for` hands back is a lock guard: dropped here,
                            // before the wait for ever.
                            () = async {
                                let _ = deaf.wait_for(|upto| *upto >= number).await;
                            } => std::future::pending::<()>().await,
                        }
                    } => {}
                }
            });
        }
    });
    proxy
}

/// Waits out the connect given up on (it joins as me, and LiveKit throws the newer me out), then
/// checks I am still in the call.
async fn assert_survives_the_abandoned_connect(
    url: &str,
    room: &str,
    proxy: &Proxy,
    me: &Peer,
    them: &Peer,
) {
    proxy.stalled.store(false, Ordering::SeqCst);
    eventually("thrown out, and back", || {
        me.engine.snapshot().rejoins >= 1 || me.status() == VoiceStatus::Disconnected
    })
    .await;
    // Its own wait for media, 15 s; it must not try again after that.
    eventually_within(GONE, "the abandoned connect is done", || {
        me.engine.abandoned_connects_for_test() == 0
    })
    .await;
    assert_in_call(url, room, me, them).await;
    assert_eq!(me.engine.snapshot().call, 2);
    assert_eq!(me.engine.snapshot().rejoins, 1, "thrown out once");
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_during_the_first_connect_and_joining_again_keeps_the_new_call() {
    let url = server!();
    let room = room_name("abandoned-join");
    let them = listener(&url, &room).await;
    let me = Peer::new(MY_HZ);
    let proxy = proxy(&url).await;
    proxy.stalled.store(true, Ordering::SeqCst);
    let first = me.joining(&proxy.url, &room, 1);
    eventually("the first connect is out", || {
        proxy.accepted.load(Ordering::SeqCst) > 0
    })
    .await;
    me.leave().await;
    assert!(within("the first join", first).await.unwrap().is_err());
    within("the second join", me.joining(&url, &room, 2))
        .await
        .unwrap()
        .expect("joins again");
    assert_survives_the_abandoned_connect(&url, &room, &proxy, &me, &them).await;
}

/// Every try of an abandoned connect that reaches the server joins as me again, so it gets the one
/// it was on and no more.
#[tokio::test(flavor = "multi_thread")]
async fn a_connect_given_up_on_is_not_tried_again() {
    let url = server!();
    let room = room_name("abandoned-retry");
    let me = Peer::new(MY_HZ);
    let proxy = proxy(&url).await;
    proxy.stalled.store(true, Ordering::SeqCst);
    let first = me.joining(&proxy.url, &room, 1);
    eventually("the connect is out", || {
        proxy.accepted.load(Ordering::SeqCst) > 0
    })
    .await;
    me.leave().await;
    assert!(within("the join", first).await.unwrap().is_err());
    let left = Instant::now();
    eventually_within(GONE, "the abandoned connect is done", || {
        me.engine.abandoned_connects_for_test() == 0
    })
    .await;
    let took = left.elapsed();
    let connections = proxy.accepted.load(Ordering::SeqCst);
    println!("abandoned connect done after {took:?}, {connections} connections");
    // One try takes about 8 s to give up, four about 32.
    assert!(took < Duration::from_secs(16), "tried again: {took:?}");
}

/// Joined through the proxy, then rejoining with the signal connection stalled.
async fn stalled_rejoin(proxy: &Proxy, room: &str, me: &Peer) {
    me.join(&proxy.url, room, "me").await.unwrap();
    let before = proxy.accepted.load(Ordering::SeqCst);
    proxy.stalled.store(true, Ordering::SeqCst);
    me.engine.drop_room_for_test();
    eventually("the rejoin connects", || {
        proxy.accepted.load(Ordering::SeqCst) > before
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_during_a_rejoins_connect_and_joining_again_keeps_the_new_call() {
    let url = server!();
    let room = room_name("abandoned-rejoin");
    let them = listener(&url, &room).await;
    let me = Peer::new(MY_HZ);
    let proxy = proxy(&url).await;
    stalled_rejoin(&proxy, &room, &me).await;
    me.leave().await;
    within("the second join", me.joining(&url, &room, 2))
        .await
        .unwrap()
        .expect("joins again");
    assert_survives_the_abandoned_connect(&url, &room, &proxy, &me, &them).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_join_thrown_out_while_setting_up_is_tried_again() {
    let url = server!();
    let room = room_name("abandoned-set-up");
    let them = listener(&url, &room).await;
    let me = Peer::new(MY_HZ);
    let proxy = proxy(&url).await;
    proxy.stalled.store(true, Ordering::SeqCst);
    let first = me.joining(&proxy.url, &room, 1);
    eventually("the first connect is out", || {
        proxy.accepted.load(Ordering::SeqCst) > 0
    })
    .await;
    me.leave().await;
    assert!(within("the first join", first).await.unwrap().is_err());
    let set_up = me.engine.hold_for_test(TestPoint::SetUp);
    let second = me.joining(&url, &room, 2);
    within("the second connect", set_up.entered).await.unwrap();
    proxy.stalled.store(false, Ordering::SeqCst);
    eventually_within(GONE, "the abandoned connect is done", || {
        me.engine.abandoned_connects_for_test() == 0
    })
    .await;
    let _ = set_up.release.send(());
    within("the second join", second)
        .await
        .unwrap()
        .expect("joins again");
    assert_in_call(&url, &room, &me, &them).await;
}

/// The camera's publish gets no answer from a room that is then lost: the rejoin must not wait for
/// it to time out.
#[tokio::test(flavor = "multi_thread")]
async fn a_publish_into_a_lost_room_does_not_delay_the_rejoin() {
    let url = server!();
    let room = room_name("publish-lost");
    let _them = listener(&url, &room).await;
    let me = Peer::new(MY_HZ);
    let proxy = proxy(&url).await;
    me.join(&proxy.url, &room, "me").await.unwrap();
    let (hold, started, release) = frame_hold();
    *me.sources.hold_next_camera_frame.lock().unwrap() = Some(hold);
    let engine = me.engine.clone();
    let start = tokio::spawn(async move { engine.set_camera(true).await });
    entered(started).await;
    proxy
        .deaf
        .send_replace(proxy.accepted.load(Ordering::SeqCst));
    let _ = release.send(());
    // Time for the publish to be asked for and left unanswered.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let lost = Instant::now();
    me.engine.drop_room_for_test();
    eventually("we rejoined", || {
        me.engine.snapshot().rejoins == 1 && me.status() == VoiceStatus::Connected
    })
    .await;
    let took = lost.elapsed();
    println!("rejoined after {took:?}");
    assert!(took < Duration::from_secs(5), "rejoined after {took:?}");
    within("the start", start).await.unwrap().expect("starts");
    eventually("the camera is published", || {
        published(&url, &room).is_some_and(|tracks| tracks.iter().any(|t| t == "CAMERA"))
    })
    .await;
}

/// Moving from a room that lets me send nothing: the unmute asked for the next call takes effect
/// there, not in the room that would refuse it.
#[tokio::test(flavor = "multi_thread")]
async fn a_move_from_a_listen_only_room_joins_with_the_mic_asked_for() {
    let url = server!();
    let (a, b) = (room_name("listen"), room_name("speak"));
    let _in_a = listener(&url, &a).await;
    let in_b = listener(&url, &b).await;
    let me = Peer::new(MY_HZ);
    let listen = token::dev_token_listening(&a, "me", "me");
    me.engine.connect(url.clone(), listen, 1).await.unwrap();
    me.engine.start_with(2, MicStart::default());
    me.engine.set_muted(false);
    within("the move", me.joining(&url, &b, 2))
        .await
        .unwrap()
        .expect("joins B");
    assert_in_call(&url, &b, &me, &in_b).await;
}

/// A play's publish still unanswered on the dropped room (up to 10 s) doesn't hold up the rejoin,
/// which publishes the soundboard's track itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_soundboard_publish_pending_in_a_dropped_room_does_not_hold_up_the_rejoin() {
    let url = server!();
    let room = room_name("soundboard-rejoin");
    let _them = listener(&url, &room).await;
    let me = Peer::new(MY_HZ);
    me.join(&url, &room, "me").await.unwrap();
    let hold = me.engine.hold_for_test(TestPoint::SoundboardPublish);
    let engine = me.engine.clone();
    let play = tokio::spawn(async move { engine.play_soundboard("s".into(), silent_wav()).await });
    within("the soundboard's publish", hold.entered)
        .await
        .unwrap();
    me.engine.drop_room_for_test();
    eventually("we rejoined", || {
        me.engine.snapshot().rejoins == 1 && me.status() == VoiceStatus::Connected
    })
    .await;
    let _ = hold.release.send(());
    assert!(within("the play", play).await.unwrap().is_err());
    // One track, in the room we are in.
    eventually("the soundboard is published once", || {
        published(&url, &room)
            .is_some_and(|tracks| tracks.iter().filter(|track| *track == "UNKNOWN").count() == 1)
    })
    .await;
}

/// 100 ms of silence: 48 kHz, mono, 16-bit.
fn silent_wav() -> Vec<u8> {
    let data = 9600u32;
    let mut wav = Vec::from(*b"RIFF");
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(96_000u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    wav.resize(44 + data as usize, 0);
    wav
}

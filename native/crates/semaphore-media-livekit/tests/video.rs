//! Sending a camera and a screen through a real SFU and real libwebrtc, from fake capture
//! sources, to a second engine that decodes them.
//!
//!   native/crates/semaphore-media-livekit/proof/test-video.sh
//!
//! Each test skips, loudly, without `LK_URL`, because `cargo test` alone has no server.

#[path = "../examples/common/server_api.rs"]
mod server_api;
#[path = "../examples/common/token.rs"]
mod token;

use livekit::rtc_engine::receive_codec_filter;
use semaphore_core::model::{
    LocalShare, ParticipantView, ScreenShareRequest, ShareResolution, ShareVideoCodec,
    ShareVp8Reason, VideoDemand, WatchKind, WatchedStream,
};
use semaphore_core::platform::MediaEngine;
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::openh264;
use semaphore_media_livekit::testing::{FakeSystemAudio, FakeVideoSources, SpeakerTap};
use semaphore_media_livekit::{
    EngineOptions, LiveKitEngine, MediaSnapshot, TestPoint, VideoFrameRef, VideoSink,
};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

/// 100 ms of the speaker's samples.
const HEARING_WINDOW: usize = 4800;
/// The computer's sound in the test that listens to it.
const COMPUTER_HZ: f64 = 880.0;
const HEARD_RMS: f64 = 800.0;
const SILENT_RMS: f64 = 80.0;
/// A stopped share's sound is out of a viewer's speaker by then: what was on its way has played.
const SOUND_GONE: Duration = Duration::from_secs(1);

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

/// `LK_URL` and the pinned OpenH264, loaded before any engine connects. Skips loudly without
/// them; `SEMAPHORE_OPENH264_REQUIRED=1` makes a missing library a failure.
macro_rules! openh264_server {
    () => {{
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
        openh264::load(std::path::Path::new(&path)).expect("load the pinned OpenH264");
        url
    }};
}

/// The path `SEMAPHORE_OPENH264_PATH` names, without loading it.
macro_rules! openh264_path {
    () => {{
        let Some(path) = std::env::var_os(openh264::PATH_ENV).filter(|p| !p.is_empty()) else {
            assert!(
                std::env::var("SEMAPHORE_OPENH264_REQUIRED").as_deref() != Ok("1"),
                "{} is not set, and SEMAPHORE_OPENH264_REQUIRED=1",
                openh264::PATH_ENV
            );
            eprintln!("SKIPPED: {} is not set", openh264::PATH_ENV);
            return;
        };
        std::path::PathBuf::from(path)
    }};
}

fn room_name(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!("av-{test}-{nanos}")
}

/// Frames per sid, and the last size, as a tile would get them.
#[derive(Default)]
struct Frames {
    seen: Mutex<HashMap<String, (u64, u32, u32)>>,
    ended: Mutex<Vec<String>>,
}

impl Frames {
    fn of(&self, sid: &str) -> (u64, u32, u32) {
        self.seen
            .lock()
            .unwrap()
            .get(sid)
            .copied()
            .unwrap_or_default()
    }
}

impl VideoSink for Frames {
    fn on_frame(&self, track_sid: &str, frame: &VideoFrameRef<'_>) {
        let mut seen = self.seen.lock().unwrap();
        let entry = seen.entry(track_sid.to_owned()).or_default();
        *entry = (entry.0 + 1, frame.width, frame.height);
    }

    fn on_track_ended(&self, track_sid: &str) {
        self.ended.lock().unwrap().push(track_sid.to_owned());
    }
}

struct Peer {
    engine: LiveKitEngine,
    frames: Arc<Frames>,
    sources: Arc<FakeVideoSources>,
    audio: Arc<FakeSystemAudio>,
    /// What this one's speaker plays: what the person hears.
    speaker: SpeakerTap,
    identity: String,
}

impl Peer {
    async fn join(url: &str, room: &str, identity: &str) -> Self {
        Self::join_with(url, room, identity, None).await
    }

    async fn join_with(url: &str, room: &str, identity: &str, sources: Option<&[&str]>) -> Self {
        Self::join_with_openh264(url, room, identity, sources, true).await
    }

    /// Joins without loading `SEMAPHORE_OPENH264_PATH` at engine start, so a test can load the
    /// library after this call's peer connection exists.
    async fn join_late_openh264(url: &str, room: &str, identity: &str) -> Self {
        Self::join_with_openh264(url, room, identity, None, false).await
    }

    async fn join_with_openh264(
        url: &str,
        room: &str,
        identity: &str,
        sources: Option<&[&str]>,
        openh264_from_env: bool,
    ) -> Self {
        let frames = Arc::new(Frames::default());
        let video = Arc::new(FakeVideoSources::default());
        let audio = Arc::new(FakeSystemAudio::default());
        let speaker = SpeakerTap::new(HEARING_WINDOW);
        let io = VirtualIo::new();
        let tap = speaker.clone();
        io.set_speaker(Box::new(move |frame| tap.push(frame)));
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io),
            video_sources: video.clone(),
            system_audio: Some(audio.clone()),
            openh264_from_env,
            ..EngineOptions::default()
        });
        engine.set_video_sink(frames.clone());
        let token = token::dev_token_publishing(room, identity, identity, sources);
        engine
            .connect(url.to_owned(), token, 1)
            .await
            .expect("joins");
        Self {
            engine,
            frames,
            sources: video,
            audio,
            speaker,
            identity: identity.to_owned(),
        }
    }

    fn snapshot(&self) -> MediaSnapshot {
        self.engine.snapshot()
    }

    fn me(&self) -> ParticipantView {
        self.person(&self.identity)
    }

    fn person(&self, identity: &str) -> ParticipantView {
        self.snapshot()
            .voice
            .participants
            .into_iter()
            .find(|p| p.identity == identity)
            .unwrap_or_default()
    }

    /// Asks for `sid` at its top layer, as a focused tile does.
    fn watch(&self, sid: &str) {
        self.engine.set_video_demands(vec![VideoDemand {
            track_sid: sid.to_owned(),
            width_px: 1920,
            height_px: 1080,
            focused: true,
        }]);
    }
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

/// Keeps the process-wide receive codec filter clear, even when a test panics.
struct CodecFilter;

impl CodecFilter {
    fn only(codecs: &[&str]) -> Self {
        receive_codec_filter::set(codecs);
        Self
    }
}

impl Drop for CodecFilter {
    fn drop(&mut self) {
        receive_codec_filter::set(&[]);
    }
}

/// Polls a viewer's inbound stats until it decodes `want` frames of `sid` with `codec`.
async fn viewer_decodes(viewer: &Peer, sid: &str, codec: &str) {
    let started = Instant::now();
    let mut last = (viewer.frames.of(sid).0, String::new());
    while started.elapsed() < WAIT {
        let seen_codec = viewer
            .engine
            .inbound_video_codecs()
            .await
            .get(sid)
            .cloned()
            .unwrap_or_default();
        last = (viewer.frames.of(sid).0, seen_codec.clone());
        if seen_codec == codec && last.0 >= 15 {
            println!(
                "viewer decodes {codec} for {sid}: {} ms",
                started.elapsed().as_millis()
            );
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("no {codec} frames of {sid} within {WAIT:?}; last seen {last:?}");
}

/// The remote sid of `sender`'s screen share as `viewer` sees it.
async fn shared_sid(viewer: &Peer, sender: &str) -> String {
    eventually("the viewer sees the share", WAIT, || {
        viewer.person(sender).screen_share.is_some()
    })
    .await;
    viewer
        .person(sender)
        .screen_share
        .expect("the share is in the roster")
        .track_sid
}

/// Source order matters here: with `--test-threads=1` this runs before the tests that load
/// OpenH264 at engine start, because it needs the library absent when the call connects.
#[tokio::test(flavor = "multi_thread")]
async fn h264_that_arrives_after_connect_starts_on_the_next_call() {
    let Ok(url) = std::env::var("LK_URL") else {
        eprintln!("SKIPPED: no LK_URL");
        return;
    };
    if !openh264::needed() {
        eprintln!("SKIPPED: this machine has its own H.264 encoder");
        return;
    }
    let path = openh264_path!();
    assert!(
        openh264::loaded_version().is_none(),
        "another test loaded OpenH264 first: run with --test-threads=1"
    );

    let room = room_name("late-openh264");
    let me = Peer::join_late_openh264(&url, &room, "sender").await;
    // The call is connected. Loading the library now can't change this peer connection's
    // encoder list; only a new connection can offer H.264.
    openh264::load(&path).expect("load the pinned OpenH264");
    let started = me
        .engine
        .start_screen_share(share(ShareResolution::P720, 15, false))
        .await
        .expect("the share starts");
    assert_eq!(started.codec, ShareVideoCodec::Vp8);
    assert_eq!(started.vp8_reason, Some(ShareVp8Reason::NextCall));

    me.engine.stop_screen_share().await;
    me.engine.disconnect().await;
    let token = token::dev_token_publishing(&room, "sender", "sender", None);
    me.engine
        .connect(url.clone(), token, 2)
        .await
        .expect("rejoins");
    let started = me
        .engine
        .start_screen_share(share(ShareResolution::P720, 15, false))
        .await
        .expect("the second share starts");
    assert_eq!(started.codec, ShareVideoCodec::H264);
    assert_eq!(started.vp8_reason, None);

    me.engine.disconnect().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_h264_screen_share_reaches_a_viewer_and_its_vp8_backup_does_too() {
    let url = openh264_server!();
    let room = room_name("h264-share");
    let me = Peer::join(&url, &room, "sender").await;
    let started = me
        .engine
        .start_screen_share(share(ShareResolution::P720, 30, false))
        .await
        .expect("the share starts");
    assert_eq!(started.codec, ShareVideoCodec::H264);
    assert_eq!(started.vp8_reason, None);

    // A viewer that decodes H.264 gets the primary.
    let h264_viewer = Peer::join(&url, &room, "viewer-h264").await;
    let sid = shared_sid(&h264_viewer, "sender").await;
    h264_viewer.watch(&sid);
    viewer_decodes(&h264_viewer, &sid, "h264").await;
    h264_viewer.engine.disconnect().await;

    // One that can't offer H.264 makes the SFU ask for the VP8 backup.
    let vp8_viewer = {
        let _filter = CodecFilter::only(&["h264"]);
        let viewer = Peer::join(&url, &room, "viewer-vp8").await;
        let sid = shared_sid(&viewer, "sender").await;
        viewer.watch(&sid);
        viewer_decodes(&viewer, &sid, "vp8").await;
        viewer
    };
    vp8_viewer.engine.disconnect().await;
    me.engine.disconnect().await;
}

fn share(resolution: ShareResolution, fps: u32, audio: bool) -> ScreenShareRequest {
    ScreenShareRequest {
        source_id: Some("screen:1".into()),
        resolution,
        fps,
        audio,
    }
}

/// The viewer decodes at least `frames` more of `sid`, at `size`.
async fn decodes(viewer: &Peer, sid: &str, size: (u32, u32), frames: u64) {
    let start = viewer.frames.of(sid).0;
    let started = Instant::now();
    let mut last = (start, 0, 0);
    while started.elapsed() < WAIT {
        last = viewer.frames.of(sid);
        if last.0 >= start + frames && (last.1, last.2) == size {
            println!(
                "viewer decodes {sid} at {size:?}: {} ms",
                started.elapsed().as_millis()
            );
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // None at all is a stream that never came; another size is a layer the server held back.
    panic!(
        "{sid} not decoded at {size:?} within {WAIT:?}: {} frames, the last one {}x{}; received {:?}",
        last.0 - start,
        last.1,
        last.2,
        viewer.engine.inbound_video().await.get(sid)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_camera_reaches_a_viewer_and_shows_as_ours_with_a_preview() {
    let url = server!();
    let room = room_name("camera");
    let me = Peer::join(&url, &room, "sender").await;
    let viewer = Peer::join(&url, &room, "viewer").await;

    me.engine.set_camera(true).await.expect("the camera starts");
    let snapshot = me.snapshot();
    assert_eq!(snapshot.voice.local.camera, LocalShare::On);
    assert!(snapshot.voice.local.may_camera && snapshot.voice.local.may_share);
    let ours = me.me().camera.expect("our camera is in our own view");

    // Our preview tile gets frames under our own sid, at the tile's size, once the tile asks for
    // them: the stage sends a demand for our own camera as for anyone's, and the engine makes no
    // preview frames without one.
    me.watch(&ours.track_sid);
    eventually("our preview", WAIT, || me.frames.of(&ours.track_sid).0 >= 5).await;
    // The tile is wider than the camera's picture, which is as large as a preview gets.
    assert_eq!(me.frames.of(&ours.track_sid).1, 1280);

    eventually("the viewer sees our camera", WAIT, || {
        viewer.person("sender").camera.is_some()
    })
    .await;
    let theirs = viewer.person("sender").camera.unwrap();
    assert_eq!(theirs.track_sid, ours.track_sid);
    viewer.watch(&theirs.track_sid);
    decodes(&viewer, &theirs.track_sid, (1280, 720), 30).await;

    me.engine.set_camera(false).await.unwrap();
    assert_eq!(me.snapshot().voice.local.camera, LocalShare::Off);
    assert!(me.sources.last_camera().unwrap().stopped());
    assert!(me.me().camera.is_none());
    assert!(me.frames.ended.lock().unwrap().contains(&ours.track_sid));
    eventually("the viewer sees it go", WAIT, || {
        viewer.person("sender").camera.is_none()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_screen_share_goes_out_scaled_with_its_audio_and_stops_with_it() {
    let url = server!();
    let room = room_name("screen");
    let me = Peer::join(&url, &room, "sender").await;
    let viewer = Peer::join(&url, &room, "viewer").await;

    let started = me
        .engine
        .start_screen_share(share(ShareResolution::P720, 15, true))
        .await
        .expect("the share starts");
    assert_eq!(started.audio, Some(Ok(())));
    assert_eq!(me.audio.starts.load(Ordering::Relaxed), 1);
    let local = me.snapshot().voice.local;
    assert_eq!(
        (local.screen, local.screen_audio),
        (LocalShare::On, LocalShare::On)
    );
    // What the source was asked for is what the user picked.
    assert_eq!(
        me.sources.screen_requests.lock().unwrap()[0],
        share(ShareResolution::P720, 15, true)
    );

    eventually("the viewer sees our screen", WAIT, || {
        viewer.person("sender").screen_share.is_some()
    })
    .await;
    let sid = viewer.person("sender").screen_share.unwrap().track_sid;
    viewer.watch(&sid);
    // A 1920x1080 screen at the 720p setting goes out at 1280x720.
    decodes(&viewer, &sid, (1280, 720), 15).await;
    // The replay buffer's ids: the video the viewer sees, and the audio once it's out.
    eventually("the report has both sids", WAIT, || {
        me.snapshot()
            .voice
            .local
            .screen_tracks
            .is_some_and(|tracks| tracks.video_sid == sid && tracks.audio_sid.is_some())
    })
    .await;

    me.engine.stop_screen_share().await;
    let local = me.snapshot().voice.local;
    assert_eq!(
        (local.screen, local.screen_audio),
        (LocalShare::Off, LocalShare::Off)
    );
    assert_eq!(local.screen_tracks, None);
    assert!(me.sources.last_screen().unwrap().stopped());
    eventually("the viewer sees it go", WAIT, || {
        viewer.person("sender").screen_share.is_none()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn audio_that_fails_leaves_the_screen_shared() {
    let url = server!();
    let room = room_name("noaudio");
    let me = Peer::join(&url, &room, "sender").await;
    let viewer = Peer::join(&url, &room, "viewer").await;
    *me.audio.fail_with.lock().unwrap() = Some("PipeWire isn't running".into());

    let started = me
        .engine
        .start_screen_share(share(ShareResolution::Native, 30, true))
        .await
        .expect("the screen is shared anyway");
    assert_eq!(started.audio, Some(Err("PipeWire isn't running".into())));
    // Said, so the replay buffer starts with the video alone at once.
    let local = me.snapshot().voice.local;
    assert_eq!(
        local.screen_audio,
        LocalShare::Failed {
            message: "PipeWire isn't running".into()
        }
    );
    let tracks = local.screen_tracks.expect("the video's sid");
    assert_eq!(tracks.audio_sid, None);
    eventually("the viewer sees our screen", WAIT, || {
        viewer.person("sender").screen_share.is_some()
    })
    .await;
    let sid = viewer.person("sender").screen_share.unwrap().track_sid;
    assert_eq!(tracks.video_sid, sid);
    viewer.watch(&sid);
    decodes(&viewer, &sid, (1920, 1080), 10).await;
    me.engine.stop_screen_share().await;
    assert_eq!(me.snapshot().voice.local.screen_audio, LocalShare::Off);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_that_ends_on_its_own_stops_and_says_so() {
    let url = server!();
    let room = room_name("ended");
    let me = Peer::join(&url, &room, "sender").await;
    let viewer = Peer::join(&url, &room, "viewer").await;
    me.engine
        .start_screen_share(share(ShareResolution::P1080, 15, true))
        .await
        .unwrap();
    eventually("the viewer sees our screen", WAIT, || {
        viewer.person("sender").screen_share.is_some()
    })
    .await;

    me.sources.last_screen().unwrap().end("the window closed");
    eventually("our share shows off", WAIT, || {
        me.snapshot().voice.local.screen == LocalShare::Off
    })
    .await;
    assert_eq!(me.snapshot().voice.local.screen_audio, LocalShare::Off);
    eventually("the viewer sees it go", WAIT, || {
        viewer.person("sender").screen_share.is_none()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_start_says_why_and_a_retry_works() {
    let url = server!();
    let room = room_name("retry");
    let me = Peer::join(&url, &room, "sender").await;
    *me.sources.fail_next_camera.lock().unwrap() = Some("the camera is busy".into());
    let error = me.engine.set_camera(true).await.unwrap_err();
    assert!(error.to_string().contains("busy"), "{error}");
    assert_eq!(me.snapshot().voice.local.camera, LocalShare::Off);
    me.engine.set_camera(true).await.expect("a retry starts");
    assert_eq!(me.snapshot().voice.local.camera, LocalShare::On);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_room_forbids_is_refused_and_reported() {
    let url = server!();
    let room = room_name("forbidden");
    let me = Peer::join_with(&url, &room, "sender", Some(&["microphone"])).await;
    let local = me.snapshot().voice.local;
    assert!(!local.may_camera && !local.may_share, "{local:?}");
    assert!(me.engine.set_camera(true).await.is_err());
    assert!(
        me.engine
            .start_screen_share(share(ShareResolution::P1080, 30, false))
            .await
            .is_err()
    );
    // Nothing was even opened.
    assert!(me.sources.last_camera().is_none() && me.sources.last_screen().is_none());

    let sharer = Peer::join_with(
        &url,
        &room,
        "sharer",
        Some(&["microphone", "screen_share", "screen_share_audio"]),
    )
    .await;
    let local = sharer.snapshot().voice.local;
    assert!(!local.may_camera && local.may_share, "{local:?}");
}

/// The camera is off for good: its device released, the reason reported, nothing published.
async fn camera_is_off_saying(url: &str, room: &str, me: &Peer, why: &str) {
    let off = LocalShare::Failed {
        message: why.into(),
    };
    // Another report can say so a moment before the engine has let the device go.
    eventually("our camera shows as off, and is", WAIT, || {
        me.snapshot().voice.local.camera == off && me.sources.last_camera().unwrap().stopped()
    })
    .await;
    eventually("the server has no camera of ours", WAIT, || {
        me.me().camera.is_none() && server_api::track_sids(url, room, "sender", "CAMERA").is_empty()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_whose_right_is_withdrawn_is_turned_off_and_says_so() {
    let url = server!();
    let room = room_name("revoked");
    let me = Peer::join(&url, &room, "sender").await;
    me.engine.set_camera(true).await.unwrap();
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE"]);
    camera_is_off_saying(&url, &room, &me, "you can't use video in this channel").await;
    // The right back: the camera stays off until it is asked for.
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE", "CAMERA"]);
    eventually("we may again", WAIT, || {
        me.snapshot().voice.local.may_camera
    })
    .await;
    eventually("the withdrawal's failure is gone", WAIT, || {
        me.snapshot().voice.local.camera == LocalShare::Off
    })
    .await;
    me.engine.set_camera(true).await.expect("a retry starts");
    assert_eq!(me.snapshot().voice.local.camera, LocalShare::On);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_a_rejoin_cannot_publish_is_turned_off_and_says_so() {
    let url = server!();
    let room = room_name("norepublish");
    let me = Peer::join(&url, &room, "sender").await;
    me.engine.set_camera(true).await.unwrap();
    me.engine.fail_next_republish_for_test(false);
    me.engine.drop_room_for_test();
    eventually("we rejoined", WAIT, || me.snapshot().rejoins == 1).await;
    camera_is_off_saying(&url, &room, &me, "the camera was not published again").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_the_sdk_cannot_publish_again_is_turned_off_and_says_so() {
    let url = server!();
    let room = room_name("sdkrepublish");
    let me = Peer::join(&url, &room, "sender").await;
    me.engine.set_camera(true).await.unwrap();
    me.engine.reconnect_without_for_test(false).await;
    camera_is_off_saying(&url, &room, &me, "the camera was not published again").await;
}

/// Waits until the room we are in says `allowed` about our camera.
async fn camera_right_is(me: &Peer, allowed: bool) {
    eventually("the room hears of the camera right", WAIT, || {
        me.engine.may_send_for_test(false) == allowed
    })
    .await;
}

/// Camera on, then a rejoin held just before it publishes the camera again.
async fn rejoin_held_before_the_camera(
    url: &str,
    room: &str,
) -> (Peer, tokio::sync::oneshot::Sender<()>) {
    let me = Peer::join(url, room, "sender").await;
    me.engine.set_camera(true).await.unwrap();
    let hold = me.engine.hold_for_test(TestPoint::Republish);
    me.engine.drop_room_for_test();
    tokio::time::timeout(WAIT, hold.entered)
        .await
        .expect("the rejoin reaches the camera")
        .unwrap();
    (me, hold.release)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejoin_without_the_camera_right_says_that() {
    let url = server!();
    let room = room_name("rejoinrevoked");
    let (me, release) = rejoin_held_before_the_camera(&url, &room).await;
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE"]);
    camera_right_is(&me, false).await;
    release.send(()).unwrap();
    camera_is_off_saying(&url, &room, &me, "you can't use video in this channel").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_right_withdrawn_and_given_back_during_a_rejoin_keeps_the_camera() {
    let url = server!();
    let room = room_name("rejoinback");
    let (me, release) = rejoin_held_before_the_camera(&url, &room).await;
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE"]);
    camera_right_is(&me, false).await;
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE", "CAMERA"]);
    camera_right_is(&me, true).await;
    release.send(()).unwrap();
    eventually("we rejoined", WAIT, || me.snapshot().rejoins == 1).await;
    camera_stays_on(&url, &room, &me).await;
}

/// The camera is on, its device open and the server has it, and all that holds for a while.
async fn camera_stays_on(url: &str, room: &str, me: &Peer) {
    let published = || server_api::track_sids(url, room, "sender", "CAMERA").len() == 1;
    eventually("the server has our camera", WAIT, || {
        published() && me.snapshot().voice.local.camera == LocalShare::On
    })
    .await;
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        assert_eq!(me.snapshot().voice.local.camera, LocalShare::On);
        assert!(!me.sources.last_camera().unwrap().stopped());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    eventually("the server still has our camera", WAIT, published).await;
    assert_eq!(me.sources.cameras.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_right_withdrawn_during_a_start_fails_the_start() {
    let url = server!();
    let room = room_name("startrevoked");
    let me = Arc::new(Peer::join(&url, &room, "sender").await);
    let hold = me.engine.hold_for_test(TestPoint::VideoPublished);
    let starting = me.clone();
    let start = tokio::spawn(async move { starting.engine.set_camera(true).await });
    tokio::time::timeout(WAIT, hold.entered)
        .await
        .expect("the camera is published")
        .unwrap();
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE"]);
    eventually("the camera is taken away", WAIT, || {
        me.sources.last_camera().unwrap().stopped()
    })
    .await;
    hold.release.send(()).unwrap();
    let error = start.await.unwrap().unwrap_err();
    assert!(
        error
            .to_string()
            .contains("you can't use video in this channel"),
        "{error}"
    );
    camera_is_off_saying(&url, &room, &me, "you can't use video in this channel").await;
}

/// The SDK's own reconnect, quick or full, republishes the camera, which stays on and is seen.
async fn the_camera_survives_the_sdks_reconnect(full: bool) {
    let url = server!();
    let room = room_name(if full { "sdkfull" } else { "sdksignal" });
    let me = Peer::join(&url, &room, "sender").await;
    let viewer = Peer::join(&url, &room, "viewer").await;
    me.engine.set_camera(true).await.unwrap();
    eventually("the viewer sees our camera", WAIT, || {
        viewer.person("sender").camera.is_some()
    })
    .await;
    me.engine.sdk_reconnect_for_test(full).await;
    eventually("the SDK has reconnected", WAIT, || {
        me.engine.sdk_reconnects_for_test() == 1
    })
    .await;
    camera_stays_on(&url, &room, &me).await;
    assert_eq!(me.snapshot().rejoins, 0);
    eventually("the viewer has our camera again", WAIT, || {
        viewer.person("sender").camera.is_some_and(|camera| {
            server_api::track_sids(&url, &room, "sender", "CAMERA").contains(&camera.track_sid)
        })
    })
    .await;
    let sid = viewer.person("sender").camera.unwrap().track_sid;
    // Our own tile asks for the new sid: the preview must come under it too.
    me.watch(&sid);
    eventually("our preview follows", WAIT, || me.frames.of(&sid).0 >= 5).await;
    viewer.watch(&sid);
    let before = viewer.frames.of(&sid).0;
    eventually("frames arrive again", WAIT, || {
        viewer.frames.of(&sid).0 > before + 10
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_survives_the_sdks_signal_reconnect() {
    the_camera_survives_the_sdks_reconnect(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_survives_the_sdks_full_reconnect() {
    the_camera_survives_the_sdks_reconnect(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_stops_both() {
    let url = server!();
    let room = room_name("leave");
    let me = Peer::join(&url, &room, "sender").await;
    me.engine.set_camera(true).await.unwrap();
    me.engine
        .start_screen_share(share(ShareResolution::P1080, 15, true))
        .await
        .unwrap();
    me.engine.disconnect().await;
    assert!(me.sources.last_camera().unwrap().stopped());
    assert!(me.sources.last_screen().unwrap().stopped());
    let local = me.snapshot().voice.local;
    assert_eq!(
        (local.camera, local.screen),
        (LocalShare::Off, LocalShare::Off)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejoin_republishes_the_camera_and_the_screen() {
    let url = server!();
    let room = room_name("rejoin");
    let me = Peer::join(&url, &room, "sender").await;
    let viewer = Peer::join(&url, &room, "viewer").await;
    me.engine.set_camera(true).await.unwrap();
    me.engine
        .start_screen_share(share(ShareResolution::P720, 15, true))
        .await
        .unwrap();
    eventually("the viewer sees both", WAIT, || {
        let them = viewer.person("sender");
        them.camera.is_some() && them.screen_share.is_some()
    })
    .await;
    let before = viewer.person("sender").screen_share.unwrap().track_sid;

    me.engine.drop_room_for_test();
    eventually("we rejoined", WAIT, || me.snapshot().rejoins == 1).await;
    // The same captures, never stopped, under new publications.
    assert!(!me.sources.last_camera().unwrap().stopped());
    assert!(!me.sources.last_screen().unwrap().stopped());
    assert_eq!(me.sources.cameras.lock().unwrap().len(), 1);
    eventually("the viewer sees both again", WAIT, || {
        let them = viewer.person("sender");
        them.camera.is_some()
            && them
                .screen_share
                .is_some_and(|screen| screen.track_sid != before)
    })
    .await;
    let sid = viewer.person("sender").screen_share.unwrap().track_sid;
    viewer.watch(&sid);
    decodes(&viewer, &sid, (1280, 720), 10).await;
    let local = me.snapshot().voice.local;
    assert_eq!(
        (local.camera, local.screen, local.screen_audio),
        (LocalShare::On, LocalShare::On, LocalShare::On)
    );
    // The report moves to the new room's sids.
    eventually("the new sids are reported", WAIT, || {
        me.snapshot()
            .voice
            .local
            .screen_tracks
            .is_some_and(|tracks| tracks.video_sid == sid && tracks.audio_sid.is_some())
    })
    .await;
}

/// Where a share's start is when it is stopped.
#[derive(Debug, Clone, Copy, PartialEq)]
enum StopAt {
    /// Its sound is out, and heard.
    Heard,
    /// Its picture is about to be published.
    PicturePublish,
    /// Its picture is published; its sound hasn't started.
    PicturePublished,
    /// Its sound is captured, and about to be published.
    BeforePublish,
    /// The publish of its sound is under way.
    DuringPublish,
    /// Its sound is published, and the engine hasn't noted the track yet.
    AfterPublish,
}

/// Stopping a share, wherever its start is, ends its sound for the people watching at once, and
/// leaves no sound track behind.
#[tokio::test(flavor = "multi_thread")]
async fn a_share_stopped_while_it_starts_is_not_heard() {
    let url = server!();
    let room = room_name("stopaudio");
    let me = Peer::join(&url, &room, "sender").await;
    let viewer = Peer::join(&url, &room, "viewer").await;
    *me.audio.tone.lock().unwrap() = Some(COMPUTER_HZ);
    // Watching already, so a share's sound plays as soon as it is published.
    viewer.engine.set_watched_streams(vec![WatchedStream {
        identity: "sender".into(),
        kind: WatchKind::Screen,
    }]);
    let hears = || viewer.speaker.rms_at(COMPUTER_HZ);
    let listed = || server_api::track_sids(&url, &room, "sender", "SCREEN_SHARE_AUDIO");

    for at in [
        StopAt::Heard,
        StopAt::PicturePublish,
        StopAt::PicturePublished,
        StopAt::BeforePublish,
        StopAt::DuringPublish,
        StopAt::AfterPublish,
    ] {
        let point = match at {
            StopAt::Heard => None,
            StopAt::PicturePublish => Some(TestPoint::VideoPublish),
            StopAt::PicturePublished => Some(TestPoint::VideoPublished),
            StopAt::BeforePublish | StopAt::DuringPublish => Some(TestPoint::ShareAudioPublish),
            StopAt::AfterPublish => Some(TestPoint::ShareAudioPublished),
        };
        let hold = point.map(|point| me.engine.hold_for_test(point));
        let start = me
            .engine
            .start_screen_share(share(ShareResolution::P720, 15, true));
        tokio::pin!(start);
        let stop = me.engine.stop_screen_share();
        tokio::pin!(stop);
        let asked;
        match (at, hold) {
            (StopAt::PicturePublish | StopAt::PicturePublished, Some(hold)) => {
                tokio::select! {
                    _ = &mut start => panic!("{at:?}: the start answered"),
                    entered = hold.entered => entered.expect("the start gets there"),
                }
                // The stop is asked for, and waits for the start.
                asked = Instant::now();
                let waited = tokio::time::timeout(Duration::from_millis(50), &mut stop).await;
                assert!(waited.is_err(), "{at:?}: the stop didn't wait");
                let _ = hold.release.send(());
                let _ = tokio::join!(&mut start, &mut stop);
            }
            (_, Some(hold)) => {
                (&mut start).await.expect("the share starts");
                hold.entered.await.expect("its sound gets there");
                if at == StopAt::DuringPublish {
                    let _ = hold.release.send(());
                    asked = Instant::now();
                    (&mut stop).await;
                } else {
                    asked = Instant::now();
                    (&mut stop).await;
                    if at == StopAt::AfterPublish {
                        // The room lists it after the stop: that alone is no sound.
                        eventually("the late track is listed", WAIT, || !listed().is_empty()).await;
                    }
                    let _ = hold.release.send(());
                }
            }
            (_, None) => {
                (&mut start).await.expect("the share starts");
                eventually("the viewer hears the computer", WAIT, || {
                    hears() > HEARD_RMS
                })
                .await;
                asked = Instant::now();
                (&mut stop).await;
            }
        }

        // The viewer hears nothing more, and the track goes. The server may list a late one for a
        // moment before the engine takes it down, so "none published" must hold for a while.
        let mut gone_since = Instant::now();
        while asked.elapsed() < SOUND_GONE * 2 || gone_since.elapsed() < Duration::from_millis(1500)
        {
            let since = asked.elapsed();
            let heard = hears();
            assert!(
                since < SOUND_GONE || heard < SILENT_RMS,
                "{at:?}: the viewer still hears the computer {since:?} after the stop: {heard}"
            );
            let sids = listed();
            if !sids.is_empty() {
                gone_since = Instant::now();
            }
            assert!(since < WAIT, "{at:?}: a stale screen audio track: {sids:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(me.snapshot().voice.local.screen_audio, LocalShare::Off);
    }
}

/// The share's audio sid once it's out, from the sender's own report.
async fn share_audio_sid(sender: &Peer) -> String {
    let mut sid = None;
    eventually("the share's audio is out", WAIT, || {
        sid = sender
            .snapshot()
            .voice
            .local
            .screen_tracks
            .and_then(|tracks| tracks.audio_sid);
        sid.is_some()
    })
    .await;
    sid.unwrap()
}

/// Nothing of `sids` reaches the viewer for a while: no new decoded frame, no audio in the mix.
async fn receives_none_of(viewer: &Peer, sids: &[&str], why: &str) {
    let before: Vec<u64> = sids.iter().map(|sid| viewer.frames.of(sid).0).collect();
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(2000) {
        let receiving = viewer.engine.receiving();
        for (sid, before) in sids.iter().zip(&before) {
            assert!(
                !receiving.iter().any(|r| r == sid),
                "{why}: {sid} is received: {receiving:?}"
            );
            assert_eq!(viewer.frames.of(sid).0, *before, "{why}: frames of {sid}");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Streams are opt-in, as on the web: joining while someone shares a screen with audio receives
/// their mic and nothing of the share; watching brings its audio (and its picture once a tile shows
/// it); Stop watching drops both; a share's audio published after the watch comes with it; a rejoin
/// brings back what's watched and the mics, nothing else; and leaving forgets the watches.
#[tokio::test(flavor = "multi_thread")]
async fn streams_are_received_only_while_watched() {
    let url = server!();
    let room = room_name("optin");
    let me = Peer::join(&url, &room, "sender").await;
    me.engine
        .start_screen_share(share(ShareResolution::P720, 15, true))
        .await
        .expect("the share starts");
    me.engine.set_camera(true).await.expect("the camera starts");
    let audio = share_audio_sid(&me).await;

    // Joining after: the share, its audio and the camera are already published.
    let viewer = Peer::join(&url, &room, "viewer").await;
    eventually("the viewer sees the share and the camera", WAIT, || {
        let them = viewer.person("sender");
        them.screen_share.is_some() && them.camera.is_some() && them.screen_share_audio
    })
    .await;
    let them = viewer.person("sender");
    let screen = them.screen_share.unwrap().track_sid;
    let camera = them.camera.unwrap().track_sid;
    // The mic is received (the only other audio there is).
    eventually("the viewer receives the mic", WAIT, || {
        !viewer.engine.receiving().is_empty()
    })
    .await;
    let mic = viewer.engine.receiving();
    assert_eq!(mic.len(), 1, "only the mic: {mic:?}");
    receives_none_of(&viewer, &[&screen, &audio, &camera], "before Watch").await;

    // Watch the screen with no tile showing it (the call view closed): the watch list alone
    // brings its audio, and its picture stays unsubscribed until a tile shows it.
    let watched = vec![WatchedStream {
        identity: "sender".into(),
        kind: WatchKind::Screen,
    }];
    viewer.engine.set_watched_streams(watched.clone());
    eventually("the share's audio plays with no tile", WAIT, || {
        viewer.engine.receiving().contains(&audio)
    })
    .await;
    receives_none_of(&viewer, &[&screen, &camera], "watched, no tile").await;

    // A tile shows it: the picture too, still not the camera.
    viewer.watch(&screen);
    decodes(&viewer, &screen, (1280, 720), 10).await;
    receives_none_of(&viewer, &[&camera], "watching the screen only").await;

    // Stop watching: both go.
    viewer.engine.set_watched_streams(Vec::new());
    viewer.engine.set_video_demands(Vec::new());
    eventually(
        "stop watching drops the picture and the audio",
        WAIT,
        || {
            let receiving = viewer.engine.receiving();
            !receiving.contains(&screen) && !receiving.contains(&audio)
        },
    )
    .await;
    assert_eq!(viewer.engine.receiving(), mic, "the mic stays");

    // Watched again, then the sharer restarts with audio: the new share's audio, published
    // after the watch, comes with it.
    viewer.engine.set_watched_streams(watched.clone());
    me.engine.stop_screen_share().await;
    me.engine
        .start_screen_share(share(ShareResolution::P720, 15, true))
        .await
        .expect("the share starts again");
    let late_audio = share_audio_sid(&me).await;
    assert_ne!(late_audio, audio);
    eventually("the late share audio plays", WAIT, || {
        viewer.engine.receiving().contains(&late_audio)
    })
    .await;

    // A rejoin while watching: the watched share's audio comes back with the mic.
    viewer.engine.drop_room_for_test();
    eventually("the viewer rejoined", WAIT, || {
        viewer.snapshot().rejoins == 1
    })
    .await;
    eventually(
        "the watched share's audio is back after the rejoin",
        WAIT,
        || {
            let receiving = viewer.engine.receiving();
            receiving.contains(&late_audio) && mic.iter().all(|sid| receiving.contains(sid))
        },
    )
    .await;

    // A rejoin while not watching: the mic comes back, the share's audio doesn't.
    viewer.engine.set_watched_streams(Vec::new());
    eventually("not watching drops it", WAIT, || {
        !viewer.engine.receiving().contains(&late_audio)
    })
    .await;
    viewer.engine.drop_room_for_test();
    eventually("the viewer rejoined again", WAIT, || {
        viewer.snapshot().rejoins == 2
    })
    .await;
    eventually("the mic is back after the rejoin", WAIT, || {
        viewer.engine.receiving() == mic
    })
    .await;
    eventually("the viewer sees the share again", WAIT, || {
        viewer.person("sender").screen_share.is_some()
    })
    .await;
    let screen = viewer.person("sender").screen_share.unwrap().track_sid;
    receives_none_of(
        &viewer,
        &[&screen, &late_audio, &camera],
        "after the rejoin",
    )
    .await;

    // Watched, then a leave and a new join: the engine forgets the watch itself.
    viewer.engine.set_watched_streams(watched.clone());
    eventually("watched again", WAIT, || {
        viewer.engine.receiving().contains(&late_audio)
    })
    .await;
    MediaEngine::disconnect(&viewer.engine).await;
    let token = token::dev_token_publishing(&room, "viewer", "viewer", None);
    viewer
        .engine
        .connect(url.clone(), token, 2)
        .await
        .expect("joins again");
    eventually("the mic after the new join", WAIT, || {
        viewer.engine.receiving() == mic
    })
    .await;
    receives_none_of(&viewer, &[&late_audio], "a new call keeps no watch").await;
}

const CAN_SHARE: &[&str] = &["MICROPHONE", "SCREEN_SHARE", "SCREEN_SHARE_AUDIO"];

/// In a call and sharing a 720p screen, its audio too. Returns once both are out.
async fn sharing(url: &str, room: &str) -> Peer {
    let me = Peer::join(url, room, "sender").await;
    me.engine
        .start_screen_share(share(ShareResolution::P720, 15, true))
        .await
        .expect("the share starts");
    share_audio_sid(&me).await;
    me
}

/// The screen is off for good: its capture released, the reason reported, nothing published.
async fn screen_is_off_saying(url: &str, room: &str, me: &Peer, why: &str) {
    let off = LocalShare::Failed {
        message: why.into(),
    };
    // Another report can say so a moment before the engine has let the capture and the sound go.
    eventually("our screen shows as off, and is", WAIT, || {
        let local = me.snapshot().voice.local;
        local.screen == off
            && local.screen_audio == LocalShare::Off
            && local.screen_tracks.is_none()
            && me.sources.last_screen().unwrap().stopped()
    })
    .await;
    eventually("the server has nothing of our share", WAIT, || {
        ["SCREEN_SHARE", "SCREEN_SHARE_AUDIO"]
            .iter()
            .all(|source| server_api::track_sids(url, room, "sender", source).is_empty())
    })
    .await;
}

/// The screen and its audio are on, the report names the tracks the server has, and all that
/// holds for a while, with the captures it began with.
async fn share_stays_on(url: &str, room: &str, me: &Peer) {
    let whole = || {
        let of = |source| server_api::track_sids(url, room, "sender", source);
        let local = me.snapshot().voice.local;
        (local.screen, local.screen_audio) == (LocalShare::On, LocalShare::On)
            && local.screen_tracks.is_some_and(|tracks| {
                of("SCREEN_SHARE") == [tracks.video_sid]
                    && tracks
                        .audio_sid
                        .is_some_and(|sid| of("SCREEN_SHARE_AUDIO") == [sid])
            })
    };
    eventually("the server has the share we report", WAIT, whole).await;
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        let local = me.snapshot().voice.local;
        assert_eq!(
            (local.screen, local.screen_audio),
            (LocalShare::On, LocalShare::On)
        );
        assert!(!me.sources.last_screen().unwrap().stopped());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    eventually("the server still has it", WAIT, whole).await;
    assert_eq!(me.sources.screens.lock().unwrap().len(), 1);
    assert_eq!(me.audio.starts.load(Ordering::Relaxed), 1);
}

async fn reached(what: &str, entered: tokio::sync::oneshot::Receiver<()>) {
    tokio::time::timeout(WAIT, entered)
        .await
        .unwrap_or_else(|_| panic!("never reached: {what}"))
        .unwrap();
}

async fn rejoined(me: &Peer) {
    eventually("we rejoined", WAIT, || me.snapshot().rejoins == 1).await;
}

/// The share's first audio publish fails on the dropped room after the rejoin has published the
/// audio again (#1545).
#[tokio::test(flavor = "multi_thread")]
async fn an_audio_publish_failing_after_a_rejoin_leaves_the_audio_on() {
    let url = server!();
    let room = room_name("audiolate");
    let me = Peer::join(&url, &room, "sender").await;
    let hold = me.engine.hold_for_test(TestPoint::ShareAudioPublish);
    me.engine
        .start_screen_share(share(ShareResolution::P720, 15, true))
        .await
        .expect("the share starts");
    reached("the audio's publish", hold.entered).await;
    me.engine.drop_room_for_test();
    rejoined(&me).await;
    share_audio_sid(&me).await;
    let _ = hold.release.send(());
    share_stays_on(&url, &room, &me).await;
}

/// The same, failing while the lost room is still the engine's: it is closed, not refusing.
#[tokio::test(flavor = "multi_thread")]
async fn an_audio_publish_failing_as_the_room_closes_leaves_the_audio_on() {
    let url = server!();
    let room = room_name("audioclosing");
    let me = Peer::join(&url, &room, "sender").await;
    let hold = me.engine.hold_for_test(TestPoint::ShareAudioPublish);
    let closed = me.engine.hold_for_test(TestPoint::LostClosed);
    me.engine
        .start_screen_share(share(ShareResolution::P720, 15, true))
        .await
        .expect("the share starts");
    reached("the audio's publish", hold.entered).await;
    me.engine.drop_room_for_test();
    reached("the room's close", closed.entered).await;
    let _ = hold.release.send(());
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        assert_eq!(me.snapshot().voice.local.screen_audio, LocalShare::On);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = closed.release.send(());
    rejoined(&me).await;
    share_stays_on(&url, &room, &me).await;
}

/// The same for the video track: a camera whose publish fails because the room is closing starts
/// in the next one.
#[tokio::test(flavor = "multi_thread")]
async fn a_camera_whose_publish_fails_as_the_room_closes_starts_in_the_next() {
    let url = server!();
    let room = room_name("cameraclosing");
    let me = Arc::new(Peer::join(&url, &room, "sender").await);
    let hold = me.engine.hold_for_test(TestPoint::VideoPublish);
    let closed = me.engine.hold_for_test(TestPoint::LostClosed);
    let starting = me.clone();
    let start = tokio::spawn(async move { starting.engine.set_camera(true).await });
    reached("the camera's publish", hold.entered).await;
    me.engine.drop_room_for_test();
    reached("the room's close", closed.entered).await;
    let _ = hold.release.send(());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = closed.release.send(());
    start.await.unwrap().expect("the camera starts");
    rejoined(&me).await;
    camera_stays_on(&url, &room, &me).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_whose_right_is_withdrawn_is_turned_off_and_says_so() {
    let url = server!();
    let room = room_name("sharerevoked");
    let me = sharing(&url, &room).await;
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE"]);
    screen_is_off_saying(
        &url,
        &room,
        &me,
        "you can't share your screen in this channel",
    )
    .await;
    // The right back: the share stays off until it is asked for.
    server_api::update_publish_grant(&url, &room, "sender", true, CAN_SHARE);
    eventually("the withdrawal's failure is gone", WAIT, || {
        let local = me.snapshot().voice.local;
        local.may_share && local.screen == LocalShare::Off
    })
    .await;
    me.engine
        .start_screen_share(share(ShareResolution::P720, 15, true))
        .await
        .expect("a retry starts");
    assert_eq!(me.snapshot().voice.local.screen, LocalShare::On);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_a_rejoin_cannot_publish_is_turned_off_and_says_so() {
    let url = server!();
    let room = room_name("sharenorepublish");
    let me = sharing(&url, &room).await;
    me.engine.fail_next_republish_for_test(true);
    me.engine.drop_room_for_test();
    rejoined(&me).await;
    screen_is_off_saying(&url, &room, &me, "the screen was not published again").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_the_sdk_cannot_publish_again_is_turned_off_and_says_so() {
    let url = server!();
    let room = room_name("sharesdkrepublish");
    let me = sharing(&url, &room).await;
    me.engine.reconnect_without_for_test(true).await;
    screen_is_off_saying(&url, &room, &me, "the screen was not published again").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_right_withdrawn_and_given_back_during_a_rejoin_keeps_the_share() {
    let url = server!();
    let room = room_name("sharerejoinback");
    let me = sharing(&url, &room).await;
    let hold = me.engine.hold_for_test(TestPoint::Republish);
    me.engine.drop_room_for_test();
    reached("the screen's republish", hold.entered).await;
    for (allowed, sources) in [(false, &["MICROPHONE"][..]), (true, CAN_SHARE)] {
        server_api::update_publish_grant(&url, &room, "sender", true, sources);
        eventually("the room hears of the share right", WAIT, || {
            me.engine.may_send_for_test(true) == allowed
        })
        .await;
    }
    hold.release.send(()).unwrap();
    rejoined(&me).await;
    share_stays_on(&url, &room, &me).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_right_withdrawn_during_a_start_fails_the_start() {
    let url = server!();
    let room = room_name("sharestartrevoked");
    let me = Arc::new(Peer::join(&url, &room, "sender").await);
    let hold = me.engine.hold_for_test(TestPoint::VideoPublished);
    let starting = me.clone();
    let start = tokio::spawn(async move {
        starting
            .engine
            .start_screen_share(share(ShareResolution::P720, 15, true))
            .await
    });
    reached("the share's publish", hold.entered).await;
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE"]);
    eventually("the share is taken away", WAIT, || {
        me.sources.last_screen().unwrap().stopped()
    })
    .await;
    hold.release.send(()).unwrap();
    let why = "you can't share your screen in this channel";
    let error = start.await.unwrap().unwrap_err().to_string();
    assert!(error.contains(why), "{error}");
    screen_is_off_saying(&url, &room, &me, why).await;
    // Its audio never started.
    assert_eq!(me.audio.starts.load(Ordering::Relaxed), 0);
}

/// The SDK's full reconnect gives every track a new sid: our preview tile and the replay buffer
/// go by those.
#[tokio::test(flavor = "multi_thread")]
async fn a_share_reports_its_new_tracks_after_the_sdks_full_reconnect() {
    let url = server!();
    let room = room_name("sharesdkfull");
    let me = sharing(&url, &room).await;
    let before = me.snapshot().voice.local.screen_tracks.unwrap();
    me.engine.sdk_reconnect_for_test(true).await;
    eventually("the SDK has reconnected", WAIT, || {
        me.engine.sdk_reconnects_for_test() == 1
    })
    .await;
    share_stays_on(&url, &room, &me).await;
    let after = me.snapshot().voice.local.screen_tracks.unwrap();
    assert_ne!(after.video_sid, before.video_sid);
    assert_ne!(after.audio_sid, before.audio_sid);
    me.watch(&after.video_sid);
    eventually("our preview follows", WAIT, || {
        me.frames.of(&after.video_sid).0 >= 5
    })
    .await;
}

/// A camera stopped while the SDK, reconnecting, had it down to publish it again comes back with
/// nothing behind it: it is taken down.
#[tokio::test(flavor = "multi_thread")]
async fn a_camera_the_sdk_brings_back_after_a_stop_is_taken_down() {
    let url = server!();
    let room = room_name("sdkstop");
    let me = Peer::join(&url, &room, "sender").await;
    me.engine.set_camera(true).await.unwrap();
    me.engine.set_camera(false).await.unwrap();
    me.engine.publish_stray_video_for_test(false).await;
    me.engine.sdk_reconnect_for_test(false).await;
    eventually("the server has no camera of ours", WAIT, || {
        me.me().camera.is_none()
            && server_api::track_sids(&url, &room, "sender", "CAMERA").is_empty()
    })
    .await;
}

/// The same with the camera turned on again meanwhile: only the one running now stays, and is
/// still the one reported.
#[tokio::test(flavor = "multi_thread")]
async fn a_camera_turned_off_and_on_during_the_sdks_reconnect_is_published_once() {
    let url = server!();
    let room = room_name("sdkoffon");
    let me = Peer::join(&url, &room, "sender").await;
    me.engine.set_camera(true).await.unwrap();
    let published = || server_api::track_sids(&url, &room, "sender", "CAMERA");
    eventually("the server has our camera", WAIT, || published().len() == 1).await;
    let ours = published();
    me.engine.publish_stray_video_for_test(false).await;
    eventually("the server has both", WAIT, || published().len() == 2).await;
    me.engine.sdk_reconnect_for_test(false).await;
    eventually("only the running camera is left", WAIT, || {
        published() == ours
    })
    .await;
    camera_stays_on(&url, &room, &me).await;
    assert_eq!(published(), ours);
    assert_eq!(
        me.me().camera.map(|camera| camera.track_sid),
        ours.first().cloned()
    );
}

/// The right to send video goes, comes back and goes again while the camera is being published
/// anew: what lands afterwards belongs to nothing, and is taken down.
#[tokio::test(flavor = "multi_thread")]
async fn a_camera_taken_away_while_it_is_published_anew_is_not_left_published() {
    let url = server!();
    let room = room_name("anewgone");
    let me = Peer::join(&url, &room, "sender").await;
    me.engine.set_camera(true).await.unwrap();
    let hold = me.engine.hold_for_test(TestPoint::Republish);
    me.engine.publish_anew_for_test(false);
    reached("the camera's publish", hold.entered).await;
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE"]);
    eventually("the camera is taken away", WAIT, || {
        me.sources.last_camera().unwrap().stopped()
    })
    .await;
    server_api::update_publish_grant(&url, &room, "sender", true, &["MICROPHONE", "CAMERA"]);
    camera_right_is(&me, true).await;
    hold.release.send(()).unwrap();
    // Long enough for the publish to land.
    tokio::time::sleep(Duration::from_secs(3)).await;
    eventually("the server has no camera of ours", WAIT, || {
        me.me().camera.is_none()
            && server_api::track_sids(&url, &room, "sender", "CAMERA").is_empty()
    })
    .await;
}

/// A rejoin's publish of the share that the server never answers, the network having dropped
/// again, refuses nothing: the SDK's own reconnect publishes it.
async fn a_share_left_unanswered_in_a_rejoin_is_published_later(audio: bool) {
    let url = server!();
    let room = room_name(if audio {
        "unansweredaudio"
    } else {
        "unanswered"
    });
    let me = sharing(&url, &room).await;
    me.engine.leave_next_republish_unanswered_for_test(audio);
    me.engine.drop_room_for_test();
    rejoined(&me).await;
    assert_eq!(me.snapshot().voice.local.screen, LocalShare::On);
    assert_eq!(me.snapshot().voice.local.screen_audio, LocalShare::On);
    me.engine.sdk_reconnect_for_test(false).await;
    share_stays_on(&url, &room, &me).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_screen_left_unanswered_in_a_rejoin_is_published_later() {
    a_share_left_unanswered_in_a_rejoin_is_published_later(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn share_audio_left_unanswered_in_a_rejoin_is_published_later() {
    a_share_left_unanswered_in_a_rejoin_is_published_later(true).await;
}

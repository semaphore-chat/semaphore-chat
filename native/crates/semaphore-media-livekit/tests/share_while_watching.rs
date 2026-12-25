//! Watching someone's video while our own screen or camera starts and stops, through a real SFU and
//! real libwebrtc.
//!
//!   native/crates/semaphore-media-livekit/proof/test-voice.sh
//!
//! We send and receive on one peer connection, so publishing renegotiates the connection the
//! friend's video arrives on. In 0.14.1 the offer that added our first video changed the codec
//! parameters of the receiving sections too, and libwebrtc rebuilt the friend's receive stream. A
//! packet already on its way to the old stream can make it drop the new one's sink: frames are
//! decoded and never drawn (`third_party/PATCHES.md`). So each step here checks two things of the
//! friend's video:
//!
//! - frames keep reaching our sink, which is what a person sees;
//! - the receive stream is the same one (its decoded-frame count never restarts). The lost sink is
//!   a race that was never hit against a local server; the rebuild behind it happened every time.
//!
//! H.264 needs the pinned OpenH264 (`SEMAPHORE_OPENH264_PATH`), which stands in for a hardware
//! encoder. Each test skips, loudly, without `LK_URL`, and the H.264 ones without the library.

#[path = "../examples/common/token.rs"]
mod token;

use semaphore_core::model::{
    ParticipantView, ScreenShareRequest, ShareResolution, ShareVideoCodec, VideoDemand, WatchKind,
    WatchedStream,
};
use semaphore_core::platform::MediaEngine;
use semaphore_media_livekit::audio::apm::AudioProcessing;
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::openh264;
use semaphore_media_livekit::testing::{FakeSystemAudio, FakeVideoSources, SpeakerTap, ToneMic};
use semaphore_media_livekit::{EngineOptions, LiveKitEngine, VideoFrameRef, VideoSink};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);
/// How long a picture may take to start or go on.
const DRAWN_WITHIN: Duration = Duration::from_secs(10);
const HEARD_RMS: f64 = 800.0;
const MY_TONE: f64 = 523.0;
const FRIENDS_TONE: f64 = 743.0;

/// `LK_URL`, with OpenH264 loaded when `h264` is wanted. Skips loudly without them.
fn server(h264: bool) -> Option<String> {
    let Ok(url) = std::env::var("LK_URL") else {
        eprintln!("SKIPPED: no LK_URL");
        return None;
    };
    if h264 {
        let Some(path) = std::env::var_os(openh264::PATH_ENV).filter(|p| !p.is_empty()) else {
            assert!(
                std::env::var("SEMAPHORE_OPENH264_REQUIRED").as_deref() != Ok("1"),
                "{} is not set, and SEMAPHORE_OPENH264_REQUIRED=1",
                openh264::PATH_ENV
            );
            eprintln!("SKIPPED: {} is not set", openh264::PATH_ENV);
            return None;
        };
        openh264::load(std::path::Path::new(&path)).expect("load the pinned OpenH264");
    }
    Some(url)
}

fn room_name(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!("sww-{test}-{nanos}")
}

/// Frames per sid that reached the sink, as the tiles would draw them.
#[derive(Default)]
struct Frames(Mutex<HashMap<String, u64>>);

impl Frames {
    fn of(&self, sid: &str) -> u64 {
        self.0.lock().unwrap().get(sid).copied().unwrap_or_default()
    }
}

impl VideoSink for Frames {
    fn on_frame(&self, track_sid: &str, _: &VideoFrameRef<'_>) {
        *self
            .0
            .lock()
            .unwrap()
            .entry(track_sid.to_owned())
            .or_default() += 1;
    }

    fn on_track_ended(&self, _: &str) {}
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Screen,
    Camera,
}

struct Peer {
    engine: LiveKitEngine,
    frames: Arc<Frames>,
    tap: SpeakerTap,
    identity: &'static str,
    codec: ShareVideoCodec,
}

impl Peer {
    /// Joins with a tone for a mic. `codec` is what this peer's screen shares go out as.
    async fn join(
        url: &str,
        room: &str,
        identity: &'static str,
        hz: f64,
        codec: ShareVideoCodec,
    ) -> Self {
        let io = VirtualIo::new();
        let mut tone = ToneMic::new(hz, 0.2);
        io.set_mic(Box::new(move |frame| tone.fill(frame)));
        let tap = SpeakerTap::new(9600);
        let speaker = tap.clone();
        io.set_speaker(Box::new(move |frame| speaker.push(frame)));
        let frames = Arc::new(Frames::default());
        // Real bitrates: a flat picture is a few packets a second, and the lost sink needs one on
        // its way at the wrong moment.
        let mut sources = FakeVideoSources::default();
        sources.screen_size = (1280, 720);
        sources.camera_size = (640, 360);
        sources.detailed = true;
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io),
            // Noise suppression removes a steady sine (`apm.rs`'s tests).
            processing: AudioProcessing::OFF,
            video_sources: Arc::new(sources),
            system_audio: Some(Arc::new(FakeSystemAudio::default())),
            ..EngineOptions::default()
        });
        engine.set_video_sink(frames.clone());
        engine.set_openh264(codec == ShareVideoCodec::H264);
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
            frames,
            tap,
            identity,
            codec,
        }
    }

    fn person(&self, identity: &str) -> ParticipantView {
        self.engine
            .snapshot()
            .voice
            .participants
            .into_iter()
            .find(|p| p.identity == identity)
            .unwrap_or_default()
    }

    async fn share(&self) {
        let started = self
            .engine
            .start_screen_share(ScreenShareRequest {
                source_id: Some("screen:1".into()),
                resolution: ShareResolution::Native,
                fps: 30,
                audio: true,
            })
            .await
            .expect("the share starts");
        assert_eq!(started.codec, self.codec);
    }

    /// Watches everything in `streams`, each in a focused tile, once it is published. Returns the
    /// sids, in order.
    async fn watch(&self, streams: &[(&Peer, Kind)]) -> Vec<String> {
        let mut sids = Vec::new();
        for (of, kind) in streams {
            let track = || {
                let person = self.person(of.identity);
                match kind {
                    Kind::Screen => person.screen_share,
                    Kind::Camera => person.camera,
                }
            };
            eventually_or(
                &format!("{} sees {}'s {kind:?}", self.identity, of.identity),
                || track().is_some(),
                || {
                    if self.person(of.identity).identity.is_empty() {
                        format!("; {} is not in the call", of.identity)
                    } else {
                        format!("; {} is in the call, without it", of.identity)
                    }
                },
            )
            .await;
            sids.push(track().unwrap().track_sid);
        }
        self.engine.set_watched_streams(
            streams
                .iter()
                .map(|(of, kind)| WatchedStream {
                    identity: of.identity.into(),
                    kind: match kind {
                        Kind::Screen => WatchKind::Screen,
                        Kind::Camera => WatchKind::Camera,
                    },
                })
                .collect(),
        );
        self.engine.set_video_demands(
            sids.iter()
                .map(|sid| VideoDemand {
                    track_sid: sid.clone(),
                    width_px: 1280,
                    height_px: 720,
                    focused: true,
                })
                .collect(),
        );
        for sid in &sids {
            self.drawn(sid, "watching starts").await;
        }
        sids
    }

    fn stop_watching(&self) {
        self.engine.set_watched_streams(Vec::new());
        self.engine.set_video_demands(Vec::new());
    }

    /// `sid`'s codec and the frames its receive stream has decoded. The stats can lack a track for a
    /// moment, so this asks for up to a second; `None` means they never had it.
    async fn decoded(&self, sid: &str) -> Option<(String, u32)> {
        for _ in 0..10 {
            if let Some(stats) = self.engine.inbound_video().await.remove(sid) {
                return Some(stats);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        None
    }

    /// 15 more frames of `sid` reach the sink.
    async fn drawn(&self, sid: &str, when: &str) {
        let start = self.frames.of(sid);
        let started = Instant::now();
        while started.elapsed() < DRAWN_WITHIN {
            if self.frames.of(sid) >= start + 15 {
                println!("{when}: {sid} drawn, {} ms", started.elapsed().as_millis());
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let drawn = self.frames.of(sid) - start;
        let before = self.decoded(sid).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        let after = self.decoded(sid).await;
        panic!(
            "{when}: {} drew {drawn} frames of {sid} in {DRAWN_WITHIN:?}; its receive stream had \
             decoded {before:?}, and {after:?} a second later",
            self.identity,
        );
    }

    /// `sid`'s receive stream has decoded a second's worth of frames, so a restarted count shows.
    async fn settled(&self, sid: &str) -> u32 {
        let started = Instant::now();
        while started.elapsed() < WAIT {
            if let Some((_, frames)) = self.decoded(sid).await
                && frames >= 60
            {
                return frames;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{sid} never decoded 60 frames");
    }
}

async fn eventually(what: &str, check: impl FnMut() -> bool) {
    eventually_or(what, check, String::new).await;
}

/// `why` adds to the failure what was there instead.
async fn eventually_or(what: &str, mut check: impl FnMut() -> bool, why: impl FnOnce() -> String) {
    let started = Instant::now();
    while started.elapsed() < WAIT {
        if check() {
            println!("{what}: {} ms", started.elapsed().as_millis());
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{what}: still false after {WAIT:?}{}", why());
}

/// Runs `step` on our side while we watch `sids`. Every picture must go on being drawn, from the
/// same receive stream: its decoded count is polled all the while and may never go down.
async fn keeps_drawing(me: &Peer, sids: &[String], what: &str, step: impl Future<Output = ()>) {
    let mut counts = Vec::new();
    for sid in sids {
        counts.push(me.settled(sid).await);
    }
    let never_rebuilt = async {
        loop {
            for (sid, last) in sids.iter().zip(&mut counts) {
                let (codec, now) = me
                    .decoded(sid)
                    .await
                    .unwrap_or_else(|| panic!("{what}: no inbound stats for {sid}"));
                assert!(
                    now >= *last,
                    "{what}: {sid}'s {codec} receive stream was rebuilt ({last} frames decoded, then {now})"
                );
                *last = now;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let drawing = async {
        step.await;
        for sid in sids {
            me.drawn(sid, what).await;
        }
        // The poll reads the count at least once more after the last frame above.
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    tokio::select! {
        () = never_rebuilt => unreachable!("the poll only ends by failing"),
        () = drawing => {}
    }
}

/// We watch a friend's screen and share ours, stop, and share again, with audio both ways.
async fn sharing_keeps_the_friends_screen(
    test: &str,
    friends_codec: ShareVideoCodec,
    my_codec: ShareVideoCodec,
) {
    let h264 = [friends_codec, my_codec].contains(&ShareVideoCodec::H264);
    let Some(url) = server(h264) else {
        return;
    };
    let room = room_name(test);
    let me = Peer::join(&url, &room, "me", MY_TONE, my_codec).await;
    let friend = Peer::join(&url, &room, "friend", FRIENDS_TONE, friends_codec).await;
    friend.share().await;
    let sids = me.watch(&[(&friend, Kind::Screen)]).await;
    let (codec, _) = me.decoded(&sids[0]).await.expect("inbound stats");
    let wanted = match friends_codec {
        ShareVideoCodec::H264 => "h264",
        ShareVideoCodec::Vp8 => "vp8",
    };
    assert_eq!(codec, wanted, "what we decode");

    for round in 1..=2 {
        keeps_drawing(&me, &sids, &format!("share {round}"), me.share()).await;
        // Someone watching ours changes what we send, not what we get.
        keeps_drawing(&me, &sids, &format!("share {round} is watched"), async {
            friend.watch(&[(&me, Kind::Screen)]).await;
        })
        .await;
        keeps_drawing(&me, &sids, &format!("share {round} stops"), async {
            me.engine.stop_screen_share().await;
        })
        .await;
        friend.stop_watching();
    }
    eventually("both still hear each other", || {
        me.tap.rms_at(FRIENDS_TONE) > HEARD_RMS && friend.tap.rms_at(MY_TONE) > HEARD_RMS
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn my_h264_share_keeps_a_friends_h264_screen() {
    sharing_keeps_the_friends_screen("h264-h264", ShareVideoCodec::H264, ShareVideoCodec::H264)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn my_h264_share_keeps_a_friends_vp8_screen() {
    sharing_keeps_the_friends_screen("vp8-h264", ShareVideoCodec::Vp8, ShareVideoCodec::H264).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn my_vp8_share_keeps_a_friends_h264_screen() {
    sharing_keeps_the_friends_screen("h264-vp8", ShareVideoCodec::H264, ShareVideoCodec::Vp8).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn my_vp8_share_keeps_a_friends_vp8_screen() {
    sharing_keeps_the_friends_screen("vp8-vp8", ShareVideoCodec::Vp8, ShareVideoCodec::Vp8).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn my_camera_and_share_keep_a_friends_camera_and_screen() {
    let Some(url) = server(false) else {
        return;
    };
    let room = room_name("cameras");
    let me = Peer::join(&url, &room, "me", MY_TONE, ShareVideoCodec::Vp8).await;
    let friend = Peer::join(&url, &room, "friend", FRIENDS_TONE, ShareVideoCodec::Vp8).await;
    friend.engine.set_camera(true).await.expect("a camera");
    friend.share().await;
    let sids = me
        .watch(&[(&friend, Kind::Camera), (&friend, Kind::Screen)])
        .await;
    keeps_drawing(&me, &sids, "my camera", async {
        me.engine.set_camera(true).await.expect("a camera");
    })
    .await;
    keeps_drawing(&me, &sids, "my share", me.share()).await;
    keeps_drawing(&me, &sids, "my camera stops", async {
        me.engine.set_camera(false).await.expect("stops");
    })
    .await;
    keeps_drawing(&me, &sids, "my share stops", async {
        me.engine.stop_screen_share().await;
    })
    .await;
}

/// The friend shares while we already do, and we share again while watching.
#[tokio::test(flavor = "multi_thread")]
async fn a_friend_who_shares_after_me_stays_drawn_when_i_share_again() {
    let Some(url) = server(true) else {
        return;
    };
    let room = room_name("after");
    let me = Peer::join(&url, &room, "me", MY_TONE, ShareVideoCodec::H264).await;
    let friend = Peer::join(&url, &room, "friend", FRIENDS_TONE, ShareVideoCodec::H264).await;
    me.share().await;
    let mine = friend.watch(&[(&me, Kind::Screen)]).await;
    // The friend is the one who publishes while watching here.
    keeps_drawing(&friend, &mine, "the friend shares", friend.share()).await;
    let sids = me.watch(&[(&friend, Kind::Screen)]).await;
    keeps_drawing(&me, &sids, "my share stops", async {
        me.engine.stop_screen_share().await;
    })
    .await;
    keeps_drawing(&me, &sids, "I share again", me.share()).await;
}

/// The way out in 0.14.1: stop watching and watch again, with our share still up.
#[tokio::test(flavor = "multi_thread")]
async fn watching_again_while_i_share_draws_the_friends_screen() {
    let Some(url) = server(true) else {
        return;
    };
    let room = room_name("again");
    let me = Peer::join(&url, &room, "me", MY_TONE, ShareVideoCodec::H264).await;
    let friend = Peer::join(&url, &room, "friend", FRIENDS_TONE, ShareVideoCodec::H264).await;
    friend.share().await;
    let sids = me.watch(&[(&friend, Kind::Screen)]).await;
    me.settled(&sids[0]).await;
    me.share().await;
    me.stop_watching();
    eventually("we stop receiving it", || {
        !me.engine.receiving().contains(&sids[0])
    })
    .await;
    // A person's pace between the two clicks: the server has renegotiated the first by then.
    tokio::time::sleep(Duration::from_secs(1)).await;
    me.watch(&[(&friend, Kind::Screen)]).await;
}

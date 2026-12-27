//! Real SFU, real libwebrtc, real Opus; only the sound card is virtual. A person counts as heard
//! when their own frequency comes out of the mixer, not when the connection says so.
//!
//!   native/crates/semaphore-media-livekit/proof/test-voice.sh
//!
//! Each test skips, loudly, without `LK_URL`, because `cargo test` alone has no server.

#[path = "../examples/common/server_api.rs"]
mod server_api;
#[path = "../examples/common/token.rs"]
mod token;

use livekit::participant::mute_gap;
use semaphore_core::model::VoiceStatus;
use semaphore_core::platform::{CoreError, MediaEngine};
use semaphore_media_livekit::audio::apm::AudioProcessing;
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::testing::{SpeakerTap, ToneMic};
use semaphore_media_livekit::{EngineOptions, LiveKitEngine, MediaSnapshot, TokenSource};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

const WINDOW: usize = 9600; // 200 ms
const AMPLITUDE: f64 = 0.2;
const HEARD_RMS: f64 = 800.0;
const SILENT_RMS: f64 = 80.0;

fn room_name(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    format!("u11-{test}-{nanos}")
}

struct Peer {
    engine: LiveKitEngine,
    io: VirtualIo,
    tap: SpeakerTap,
    identity: String,
}

impl Peer {
    async fn join(url: &str, room: &str, identity: &str, hz: f64) -> Self {
        Self::join_with(url, room, identity, hz, Duration::from_millis(200)).await
    }

    async fn join_with(url: &str, room: &str, identity: &str, hz: f64, poll: Duration) -> Self {
        let token = token::dev_token(room, identity, identity);
        let (peer, joined) = Self::try_join(url, token, identity, hz, poll).await;
        joined.expect("joins");
        peer
    }

    /// Joins with the backend's token for someone who may publish less than everything.
    async fn try_join(
        url: &str,
        token: String,
        identity: &str,
        hz: f64,
        poll: Duration,
    ) -> (Self, Result<(), CoreError>) {
        let io = VirtualIo::new();
        let mut tone = ToneMic::new(hz, AMPLITUDE);
        io.set_mic(Box::new(move |frame| tone.fill(frame)));
        let tap = SpeakerTap::new(WINDOW);
        let sink = tap.clone();
        io.set_speaker(Box::new(move |frame| sink.push(frame)));
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io.clone()),
            // Noise suppression treats a steady sine as noise and removes it: see `apm.rs`'s tests.
            processing: AudioProcessing::OFF,
            device_poll: poll,
            ..EngineOptions::default()
        });
        let joined = engine.connect(url.to_owned(), token, 1).await;
        let peer = Self {
            engine,
            io,
            tap,
            identity: identity.to_owned(),
        };
        (peer, joined)
    }

    fn snapshot(&self) -> MediaSnapshot {
        self.engine.snapshot()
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

/// True for the whole of `hold`, as a bounded check that something stays so.
async fn holds(what: &str, hold: Duration, mut check: impl FnMut() -> bool) {
    let started = Instant::now();
    while started.elapsed() < hold {
        assert!(check(), "{what}: broke after {:?}", started.elapsed());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Polls `read` until it stays `expected`, and steady, for three of the tap's windows, and returns
/// the last reading.
async fn level(what: &str, read: impl Fn() -> f64, expected: &dyn Fn(f64) -> bool) -> f64 {
    let started = Instant::now();
    let mut run: Option<(Instant, f64)> = None;
    let mut last = 0.0;
    while started.elapsed() < WAIT {
        last = read();
        run = match run {
            _ if !expected(last) => None,
            Some((since, first)) if (last - first).abs() <= first * 0.05 + 1.0 => {
                if since.elapsed() >= Duration::from_millis(600) {
                    println!("{what}: {last:.0}");
                    return last;
                }
                Some((since, first))
            }
            _ => Some((Instant::now(), last)),
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what}: not held after {WAIT:?}, last read {last:.0}");
}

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

const WAIT: Duration = Duration::from_secs(15);

#[tokio::test(flavor = "multi_thread")]
async fn everyone_hears_everyone_by_tone_and_leaving_ends_it() {
    let url = server!();
    let room = room_name("tone");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    let c = Peer::join(&url, &room, "c", 1013.0).await;

    eventually("all six pairs audible", WAIT, || {
        a.tap.rms_at(743.0) > HEARD_RMS
            && a.tap.rms_at(1013.0) > HEARD_RMS
            && b.tap.rms_at(523.0) > HEARD_RMS
            && b.tap.rms_at(1013.0) > HEARD_RMS
            && c.tap.rms_at(523.0) > HEARD_RMS
            && c.tap.rms_at(743.0) > HEARD_RMS
    })
    .await;
    assert!(a.tap.rms_at(523.0) < SILENT_RMS, "nobody hears themselves");

    let snapshot = a.snapshot();
    assert_eq!(snapshot.voice.status, VoiceStatus::Connected);
    assert_eq!(snapshot.voice.participants.len(), 3);
    assert!(snapshot.voice.participants[0].is_self);

    c.engine.disconnect().await;
    eventually("c's tone stops for a", WAIT, || {
        a.tap.rms_at(1013.0) < SILENT_RMS
    })
    .await;
    eventually("c leaves a's view", WAIT, || {
        a.snapshot().voice.participants.len() == 2
    })
    .await;
    assert_eq!(c.snapshot().voice.status, VoiceStatus::Disconnected);
    assert!(a.tap.rms_at(743.0) > HEARD_RMS, "b is unaffected");
}

#[tokio::test(flavor = "multi_thread")]
async fn mute_silences_the_mic_for_others_and_shows_in_their_view() {
    let url = server!();
    let room = room_name("mute");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;

    a.engine.set_muted(true);
    eventually("a is silent for b", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    eventually("b's view shows a muted", WAIT, || {
        b.snapshot()
            .voice
            .participants
            .iter()
            .any(|p| p.identity == a.identity && p.muted)
    })
    .await;
    assert!(a.snapshot().voice.muted);
    holds("b still hears nothing of a", Duration::from_secs(1), || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    assert!(
        a.tap.rms_at(743.0) > HEARD_RMS,
        "a's own hearing is untouched"
    );

    a.engine.set_muted(false);
    eventually("a is back for b", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
}

/// A mute whose request is late, with an unmute right behind it: the server must end up with what
/// the app shows.
#[tokio::test(flavor = "multi_thread")]
async fn an_unmute_right_after_a_slow_mute_is_what_the_server_keeps() {
    let url = server!();
    let room = room_name("muteorder");
    tokio::time::timeout(Duration::from_secs(60), async {
        let a = Peer::join(&url, &room, "a", 523.0).await;
        let b = Peer::join(&url, &room, "b", 743.0).await;
        eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
        let mic = server_api::track_sids(&url, &room, "a", "MICROPHONE");
        assert_eq!(mic.len(), 1, "{mic:?}");

        let held = mute_gap::hold_next(&mic[0], Duration::from_millis(200));
        a.engine.set_muted(true);
        // The unmute comes while the mute's request is held back.
        tokio::time::sleep(Duration::from_millis(20)).await;
        a.engine.set_muted(false);
        tokio::time::timeout(WAIT, held)
            .await
            .expect("the held request is sent")
            .expect("a mute was held");
        // What follows it goes over the same connection: watch long enough for all of it to land.
        tokio::time::sleep(Duration::from_millis(500)).await;
        holds(
            "the server has the mic open",
            Duration::from_secs(1),
            || !server_api::track_muted(&url, &room, "a", &mic[0]),
        )
        .await;
        assert!(!a.snapshot().voice.muted);
        eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    })
    .await
    .expect("within a minute");
}

#[tokio::test(flavor = "multi_thread")]
async fn deafen_silences_playout_mutes_the_mic_and_undeafen_restores_both() {
    let url = server!();
    let room = room_name("deafen");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("both hear", WAIT, || {
        a.tap.rms_at(743.0) > HEARD_RMS && b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;

    a.engine.set_deafened(true);
    eventually("a hears nothing", WAIT, || a.tap.rms_at(743.0) < SILENT_RMS).await;
    eventually("b no longer hears a", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    eventually("b's view shows a deafened", WAIT, || {
        b.snapshot()
            .voice
            .participants
            .iter()
            .any(|p| p.identity == "a" && p.deafened && p.muted)
    })
    .await;

    a.engine.set_deafened(false);
    eventually("a hears again and b hears a", WAIT, || {
        a.tap.rms_at(743.0) > HEARD_RMS && b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;
    eventually("b's view clears", WAIT, || {
        b.snapshot()
            .voice
            .participants
            .iter()
            .any(|p| p.identity == "a" && !p.deafened)
    })
    .await;

    // Muted before deafening stays muted after, like the web client.
    a.engine.set_muted(true);
    a.engine.set_deafened(true);
    a.engine.set_deafened(false);
    assert!(a.snapshot().voice.muted);
}

#[tokio::test(flavor = "multi_thread")]
async fn per_user_volume_scales_one_person_and_survives_a_republish() {
    let url = server!();
    let room = room_name("volume");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    let c = Peer::join(&url, &room, "c", 1013.0).await;
    eventually("c hears a and b", WAIT, || {
        c.tap.rms_at(523.0) > HEARD_RMS && c.tap.rms_at(743.0) > HEARD_RMS
    })
    .await;
    // A level is a run of 200 ms windows that agree: one gap in the received audio, on a busy
    // machine, lowers only the window it is in.
    let measure = async |hz: f64, what: &str, expected: &dyn Fn(f64) -> bool| {
        // Lets the window fill with audio at the new gain: an unchanged level is only unchanged
        // once that has had time to show.
        tokio::time::sleep(Duration::from_secs(1)).await;
        level(what, || c.tap.rms_at(hz), expected).await
    };
    let full = measure(523.0, "a at 100%", &|rms| rms > HEARD_RMS).await;
    let b_full = measure(743.0, "b at 100%", &|rms| rms > HEARD_RMS).await;

    c.engine.set_participant_volume("a", 50);
    measure(523.0, "a at 50%", &|half| (half / full - 0.5).abs() < 0.12).await;
    measure(743.0, "b unmoved", &|b| (b / b_full - 1.0).abs() < 0.12).await;

    c.engine.set_participant_volume("a", 200);
    measure(523.0, "a at 200%", &|double| {
        (double / full - 2.0).abs() < 0.3
    })
    .await;

    c.engine.set_participant_volume("a", 0);
    measure(523.0, "a at 0%", &|zero| zero < SILENT_RMS).await;

    // The same person's new track, here a leave and a join, keeps the choice.
    a.engine.disconnect().await;
    eventually("a is gone", WAIT, || {
        c.snapshot().voice.participants.len() == 2
    })
    .await;
    a.engine
        .connect(url.clone(), token::dev_token(&room, "a", "a"), 1)
        .await
        .unwrap();
    eventually("a is back", WAIT, || {
        c.snapshot().voice.participants.len() == 3
    })
    .await;
    holds("a stays at 0%", Duration::from_secs(2), || {
        c.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    assert_eq!(c.engine.participant_volume("a"), 0);
    drop(b);
}

#[tokio::test(flavor = "multi_thread")]
async fn speaking_follows_the_mic_for_self_and_others() {
    let url = server!();
    let room = room_name("speaking");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    b.engine.set_muted(true);
    eventually("b sees a speaking", WAIT, || {
        b.snapshot()
            .voice
            .participants
            .iter()
            .any(|p| p.identity == "a" && p.speaking)
    })
    .await;
    eventually("a sees itself speaking", WAIT, || {
        a.snapshot()
            .voice
            .participants
            .iter()
            .any(|p| p.is_self && p.speaking)
    })
    .await;
    a.engine.set_muted(true);
    eventually("speaking clears on mute", WAIT, || {
        b.snapshot().voice.participants.iter().all(|p| !p.speaking)
    })
    .await;
}

/// A mic's noise floor isn't speech. At the default threshold (0, no gate) any level counts as
/// above it, which lit our own ring for the whole call; the ring is the server's speaker detection
/// there, as everyone else's ring of us is. A hum at about -60 dBFS: on the old local ring, lit.
#[tokio::test(flavor = "multi_thread")]
async fn a_quiet_mic_never_lights_our_own_ring() {
    let url = server!();
    let room = room_name("quiet-ring");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    let self_lit = |peer: &Peer| {
        peer.snapshot()
            .voice
            .participants
            .iter()
            .any(|p| p.is_self && p.speaking)
    };
    eventually("a sees itself speaking", WAIT, || self_lit(&a)).await;
    let mut hum = ToneMic::new(523.0, 0.001);
    a.io.set_mic(Box::new(move |frame| hum.fill(frame)));
    eventually("a's ring goes out on the hum", WAIT, || !self_lit(&a)).await;
    holds("and stays out", Duration::from_secs(3), || !self_lit(&a)).await;
    assert!(
        b.snapshot()
            .voice
            .participants
            .iter()
            .all(|p| p.identity != "a" || !p.speaking),
        "b doesn't see a speaking either"
    );
    // Speech lights it again.
    let mut tone = ToneMic::new(523.0, AMPLITUDE);
    a.io.set_mic(Box::new(move |frame| tone.fill(frame)));
    eventually("a's ring is back on speech", WAIT, || self_lit(&a)).await;
}

/// The server sends only who changed. With two steady tones, b going quiet sends b alone, and the
/// SDK's event lists no one: a, still talking, must stay lit for c.
#[tokio::test(flavor = "multi_thread")]
async fn a_steady_speaker_stays_lit_when_another_stops() {
    let url = server!();
    let room = room_name("speakers-merge");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    let c = Peer::join(&url, &room, "c", 300.0).await;
    c.engine.set_muted(true);
    let lit = |peer: &Peer, identity: &str| {
        peer.snapshot()
            .voice
            .participants
            .iter()
            .any(|p| p.identity == identity && p.speaking)
    };
    eventually("c sees a and b speaking", WAIT, || {
        lit(&c, "a") && lit(&c, "b")
    })
    .await;
    b.engine.set_muted(true);
    eventually("b goes out for c", WAIT, || !lit(&c, "b")).await;
    holds("a stays lit for c", Duration::from_secs(2), || lit(&c, "a")).await;
    // Our own ring is ours to work out: on for a, off for c (muted) and for b (now muted).
    assert!(lit(&a, "a"));
    assert!(!lit(&c, "c"));
    eventually("b's own ring goes out", WAIT, || !lit(&b, "b")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn push_to_talk_opens_the_mic_only_while_held() {
    let url = server!();
    let room = room_name("ptt");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;

    a.engine.set_ptt_mode(true);
    eventually("released: silent", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    a.engine.set_ptt_pressed(true);
    eventually("held: audible", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    a.engine.set_ptt_pressed(false);
    eventually("released again: silent", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    a.engine.set_ptt_mode(false);
    eventually("open mic again", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn devices_hot_plug_switch_and_fall_back_during_a_call() {
    let url = server!();
    let room = room_name("devices");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    assert_eq!(a.engine.devices().inputs.len(), 1);

    a.io.plug_in("usb-headset-mic", true);
    a.io.plug_in("usb-headset-out", false);
    eventually("the headset shows up", WAIT, || {
        let devices = a.snapshot().devices;
        devices.inputs.iter().any(|d| d.id == "usb-headset-mic")
            && devices.outputs.iter().any(|d| d.id == "usb-headset-out")
    })
    .await;

    a.engine.select_input(Some("usb-headset-mic".into()));
    a.engine.select_output(Some("usb-headset-out".into()));
    assert_eq!(
        a.io.opened_inputs().last().unwrap().as_deref(),
        Some("usb-headset-mic")
    );
    assert_eq!(
        a.io.opened_outputs().last().unwrap().as_deref(),
        Some("usb-headset-out")
    );
    eventually("b still hears a on the new mic", WAIT, || {
        b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;
    eventually("a still hears b on the new output", WAIT, || {
        a.tap.rms_at(743.0) > HEARD_RMS
    })
    .await;

    a.io.unplug("usb-headset-mic");
    a.io.unplug("usb-headset-out");
    eventually("both fall back to the default", WAIT, || {
        a.io.opened_inputs().last().unwrap().is_none()
            && a.io.opened_outputs().last().unwrap().is_none()
    })
    .await;
    eventually("the call carries on both ways", WAIT, || {
        b.tap.rms_at(523.0) > HEARD_RMS && a.tap.rms_at(743.0) > HEARD_RMS
    })
    .await;
    assert_eq!(a.snapshot().voice.status, VoiceStatus::Connected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_joiner_is_heard_and_hears_those_already_there() {
    let url = server!();
    let room = room_name("late");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    eventually("a is alone and connected", WAIT, || {
        a.snapshot().voice.status == VoiceStatus::Connected
    })
    .await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("both directions", WAIT, || {
        a.tap.rms_at(743.0) > HEARD_RMS && b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_session_for_the_same_user_ends_the_first_without_a_fight() {
    let url = server!();
    let room = room_name("duplicate");
    let first = Peer::join(&url, &room, "same-user", 523.0).await;
    let listener = Peer::join(&url, &room, "listener", 743.0).await;
    eventually("the listener hears the first session", WAIT, || {
        listener.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;

    // The same person, on another machine.
    let second = Peer::join(&url, &room, "same-user", 1013.0).await;
    eventually("the first session is over", WAIT, || {
        first.snapshot().voice.status == VoiceStatus::Disconnected
    })
    .await;
    assert_eq!(first.snapshot().rejoins, 0);
    assert!(
        first
            .snapshot()
            .last_error
            .unwrap_or_default()
            .contains("DuplicateIdentity")
    );

    eventually("the listener hears the second session", WAIT, || {
        listener.tap.rms_at(1013.0) > HEARD_RMS
    })
    .await;
    // Rejoining here would throw the second session out in turn: it has to stay up.
    holds("the second session stays", Duration::from_secs(3), || {
        second.snapshot().voice.status == VoiceStatus::Connected
            && first.snapshot().voice.status == VoiceStatus::Disconnected
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_processing_applies_to_a_live_mic() {
    let url = server!();
    let room = room_name("processing");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    // The tone's full level: a sine at 0.2 of full scale has an RMS of 4634. "Heard" alone could be
    // a window still half empty, which is no reference to compare against.
    let whole = 4000.0;
    eventually("b hears a at full level", WAIT, || {
        b.tap.rms_at(523.0) > whole
    })
    .await;

    // Noise suppression eats a steady tone, which makes it a visible probe that the chain is live.
    a.engine.set_processing(AudioProcessing::default());
    eventually(
        "a's tone is suppressed for b",
        Duration::from_secs(10),
        || b.tap.rms_at(523.0) < 2300.0,
    )
    .await;
    a.engine.set_processing(AudioProcessing::OFF);
    eventually("a's tone is whole again", Duration::from_secs(10), || {
        b.tap.rms_at(523.0) > whole
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_room_with_no_sound_card_still_joins_and_says_why() {
    let url = server!();
    let room = room_name("nocard");
    let io = VirtualIo::default(); // No devices at all.
    let engine = LiveKitEngine::new(EngineOptions {
        audio_io: Arc::new(io),
        processing: AudioProcessing::OFF,
        ..EngineOptions::default()
    });
    engine
        .connect(url, token::dev_token(&room, "a", "a"), 1)
        .await
        .expect("a call needs no sound card");
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.voice.status, VoiceStatus::Connected);
    assert!(snapshot.audio_error.is_some());
}

/// A mono 48 kHz WAV of `hz` for `seconds`.
fn tone_wav(hz: f64, seconds: f64) -> Vec<u8> {
    let mut tone = ToneMic::new(hz, AMPLITUDE);
    let mut samples = vec![0i16; (48_000.0 * seconds) as usize];
    tone.fill(&mut samples);
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&96_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    wav
}

const SOUND_HZ: f64 = 1_499.0;

#[tokio::test(flavor = "multi_thread")]
async fn the_soundboard_goes_out_on_its_own_track_past_mute_and_push_to_talk() {
    let url = server!();
    let room = room_name("soundboard");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    // Neither the mic's mute nor push to talk holds the soundboard back.
    a.engine.set_muted(true);
    a.engine.set_ptt_mode(true);
    eventually("a's mic is silent", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;

    a.engine
        .play_soundboard("s-1".into(), tone_wav(SOUND_HZ, 20.0))
        .await
        .expect("plays");
    assert_eq!(a.snapshot().voice.local.soundboard.as_deref(), Some("s-1"));
    eventually("b hears the sound", WAIT, || {
        b.tap.rms_at(SOUND_HZ) > HEARD_RMS
    })
    .await;
    eventually("a hears it too", WAIT, || {
        a.tap.rms_at(SOUND_HZ) > HEARD_RMS
    })
    .await;
    assert!(b.tap.rms_at(523.0) < SILENT_RMS, "the mic stayed shut");

    // Deafened, my own copy goes quiet; theirs doesn't.
    a.engine.set_deafened(true);
    eventually("a's copy is silent", WAIT, || {
        a.tap.rms_at(SOUND_HZ) < SILENT_RMS
    })
    .await;
    assert!(b.tap.rms_at(SOUND_HZ) > HEARD_RMS);
    a.engine.set_deafened(false);

    a.engine.stop_soundboard();
    assert_eq!(a.snapshot().voice.local.soundboard, None);
    eventually("stopping silences it", WAIT, || {
        b.tap.rms_at(SOUND_HZ) < SILENT_RMS
    })
    .await;

    // A short one ends by itself and says so; the second play reuses the track (and the cache).
    let short = tone_wav(SOUND_HZ, 1.0);
    a.engine
        .play_soundboard("s-2".into(), short.clone())
        .await
        .unwrap();
    eventually("the short one is heard", WAIT, || {
        b.tap.rms_at(SOUND_HZ) > HEARD_RMS
    })
    .await;
    eventually("it ends", WAIT, || {
        a.snapshot().voice.local.soundboard.is_none()
    })
    .await;
    a.engine
        .play_soundboard("s-2".into(), Vec::new())
        .await
        .expect("from the cache");
    eventually("it ends again", WAIT, || {
        a.snapshot().voice.local.soundboard.is_none()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sound_that_cant_be_decoded_says_why_and_nothing_plays() {
    let url = server!();
    let room = room_name("badsound");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let error = a
        .engine
        .play_soundboard("mp3".into(), b"ID3\x04\0\0\0\0\0\0".to_vec())
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "This sound is MP3, which this build of the app can't play"
    );
    assert!(
        a.engine
            .play_soundboard("junk".into(), b"junk".to_vec())
            .await
            .is_err()
    );
    assert_eq!(a.snapshot().voice.local.soundboard, None);
    a.engine.disconnect().await;
    assert!(
        a.engine
            .play_soundboard("x".into(), tone_wav(440.0, 0.1))
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_voice_activity_threshold_gates_a_quiet_mic() {
    let url = server!();
    let room = room_name("vad");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    // a's 0.2 tone is about 22 on the web's scale.
    a.engine.set_vad_threshold(60);
    eventually("below the threshold: silent", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    holds("it stays shut", Duration::from_secs(1), || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    a.engine.set_vad_threshold(10);
    eventually("above it: heard", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    // Push to talk ignores it.
    a.engine.set_vad_threshold(60);
    a.engine.set_ptt_mode(true);
    a.engine.set_ptt_pressed(true);
    eventually("held: heard despite the threshold", WAIT, || {
        b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn diagnostics_describe_the_call() {
    let url = server!();
    let room = room_name("diagnostics");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    let first = a.engine.diagnostics().await.expect("in a call");
    println!("{first:?}");
    assert!(!first.candidate_types.is_empty());
    assert_eq!(first.audio_codec.as_deref(), Some("opus"));
    assert_eq!(first.bitrate_in_kbps, None);
    // Bitrates are measured between two reads: this is the measurement window, not a wait.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let second = a.engine.diagnostics().await.expect("in a call");
    println!("{second:?}");
    // ICE measures a round trip within seconds of connecting.
    let started = Instant::now();
    while a
        .engine
        .diagnostics()
        .await
        .and_then(|d| d.rtt_ms)
        .is_none()
    {
        assert!(
            started.elapsed() < WAIT,
            "no round trip time after {WAIT:?}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(second.bitrate_in_kbps.is_some_and(|kbps| kbps > 0));
    assert!(second.bitrate_out_kbps.is_some_and(|kbps| kbps > 0));
    a.engine.disconnect().await;
    assert_eq!(a.engine.diagnostics().await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_mute_holds_against_every_local_change_from_any_thread() {
    let url = server!();
    let room = room_name("servermute");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    let mic = server_api::track_sids(&url, &room, "a", "MICROPHONE");
    assert_eq!(mic.len(), 1, "{mic:?}");
    server_api::mute_published_track(&url, &room, "a", &mic[0], true);
    eventually("the server mute silences a", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    eventually("a sees itself server-muted", WAIT, || {
        a.snapshot()
            .voice
            .participants
            .iter()
            .any(|p| p.is_self && p.server_muted && p.muted)
    })
    .await;

    // Every setter short of the user unmuting, from a thread with no runtime, as the UI's thread
    // calls them.
    let engine = &a.engine;
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                engine.set_vad_threshold(5);
                engine.set_vad_threshold(0);
                engine.set_ptt_mode(true);
                engine.set_ptt_pressed(true);
                engine.set_ptt_pressed(false);
                engine.set_ptt_mode(false);
                engine.set_deafened(true);
                engine.set_deafened(false);
                engine.set_muted(true);
            })
            .join()
            .expect("no setter panics off the runtime");
    });
    holds(
        "none of that undoes the server mute",
        Duration::from_millis(1500),
        || b.tap.rms_at(523.0) < SILENT_RMS,
    )
    .await;

    // Core says it's lifted (LiveKit's dev server, like the default, refuses a remote unmute):
    // still muted until the user unmutes, as on the web.
    a.engine.set_server_muted(false);
    holds(
        "lifting it opens nothing by itself",
        Duration::from_millis(1000),
        || b.tap.rms_at(523.0) < SILENT_RMS,
    )
    .await;
    a.engine.set_muted(false);
    eventually("the user's unmute is heard", WAIT, || {
        b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;

    // A server mute core reports, with no LiveKit event, holds the same way.
    a.engine.set_server_muted(true);
    eventually("core's server mute silences a", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    a.engine.set_ptt_mode(true);
    a.engine.set_ptt_pressed(true);
    holds("and holds", Duration::from_millis(1000), || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
}

/// #1309: an event's sound is heard here only, whatever the mic does, and publishes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_event_sound_is_heard_here_alone_and_publishes_no_track() {
    let url = server!();
    let room = room_name("eventsound");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    a.engine.set_muted(true);
    let play = |id: &str, seconds| {
        a.engine.play_sound_event(
            id.into(),
            "b".into(),
            format!("file-{seconds}"),
            tone_wav(SOUND_HZ, seconds),
            5_000,
        )
    };
    let heard = || a.tap.rms_at(SOUND_HZ) > HEARD_RMS;
    let silent = || a.tap.rms_at(SOUND_HZ) < SILENT_RMS;

    assert_eq!(play("p1", 20.0).await.expect("plays"), Some(20_000));
    eventually("a hears it", WAIT, heard).await;
    assert!(b.tap.rms_at(SOUND_HZ) < SILENT_RMS, "nothing was sent");
    assert!(server_api::track_sids(&url, &room, "a", "UNKNOWN").is_empty());
    assert_eq!(a.snapshot().voice.local.soundboard, None);

    a.engine.set_deafened(true);
    eventually("deafened", WAIT, silent).await;
    a.engine.set_deafened(false);
    eventually("back where it is", WAIT, heard).await;
    a.engine.set_soundboard_muted("b".into(), true);
    eventually("their soundboard muted", WAIT, silent).await;
    assert!(a.tap.rms_at(743.0) > HEARD_RMS, "their voice stays");
    a.engine.set_soundboard_muted("b".into(), false);
    a.engine.set_soundboard_volume(0);
    eventually("volume 0", WAIT, silent).await;
    assert!(a.tap.rms_at(743.0) > HEARD_RMS);
    a.engine.set_soundboard_volume(100);
    a.engine.set_participant_volume("b", 0);
    eventually("muted for me", WAIT, silent).await;
    a.engine.set_participant_volume("b", 100);
    eventually("heard again", WAIT, heard).await;

    a.engine.stop_sound_event("p1".into());
    eventually("stopped", WAIT, silent).await;
    assert_eq!(a.engine.event_sounds_for_test(), 0);

    // Many short ones leave nothing behind, and a stopped or late one never starts.
    for n in 0..30 {
        play(&format!("short-{n}"), 0.1).await.expect("plays");
    }
    eventually("they end by themselves", WAIT, || {
        a.engine.event_sounds_for_test() == 0
    })
    .await;
    let (played, ()) = tokio::join!(play("stopped", 3.0), async {
        a.engine.stop_sound_event("stopped".into());
    });
    assert_eq!(played.expect("cancelled, not failed"), None);
    assert!(
        a.engine
            .play_sound_event(
                "junk".into(),
                "b".into(),
                "junk".into(),
                b"junk".to_vec(),
                5_000
            )
            .await
            .is_err()
    );
    assert!(
        a.engine
            .play_sound_event(
                "long".into(),
                "b".into(),
                "long".into(),
                tone_wav(SOUND_HZ, 31.0),
                5_000
            )
            .await
            .is_err()
    );
    assert_eq!(a.engine.event_sounds_for_test(), 0);

    // Alone in the call, it is still heard; leaving ends it, and nothing starts after.
    b.engine.disconnect().await;
    eventually("alone", WAIT, || a.snapshot().voice.participants.len() == 1).await;
    play("p2", 20.0).await.expect("plays");
    eventually("heard alone", WAIT, heard).await;
    a.engine.disconnect().await;
    assert_eq!(a.engine.event_sounds_for_test(), 0);
    assert_eq!(play("p3", 1.0).await.expect("no call, no sound"), None);
    assert_eq!(a.engine.event_sounds_for_test(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnecting_room_takes_no_soundboard_track() {
    let url = server!();
    let room = room_name("sendtrack");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    eventually("a may send one", WAIT, || {
        a.engine.can_send_soundboard_track()
    })
    .await;
    a.engine.report_reconnecting_for_test();
    assert!(!a.engine.can_send_soundboard_track());
}

/// #1309: a lost room takes the sound playing into it; the rejoined one plays again.
#[tokio::test(flavor = "multi_thread")]
async fn a_rejoin_drops_the_event_sound_playing_and_plays_the_next() {
    let url = server!();
    let room = room_name("soundrejoin");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    a.engine
        .set_token_source(Arc::new(ListeningTokens(room.clone())));
    let play = |id: &str| {
        a.engine.play_sound_event(
            id.into(),
            "b".into(),
            "rejoin".into(),
            tone_wav(SOUND_HZ, 20.0),
            2_000,
        )
    };
    assert!(play("p1").await.unwrap().is_some());
    eventually("a hears it", WAIT, || a.tap.rms_at(SOUND_HZ) > HEARD_RMS).await;
    a.engine.drop_room_for_test();
    eventually("rejoined", WAIT, || a.snapshot().rejoins == 1).await;
    assert_eq!(a.engine.event_sounds_for_test(), 0);
    eventually("it is gone", WAIT, || a.tap.rms_at(SOUND_HZ) < SILENT_RMS).await;
    assert!(play("p2").await.unwrap().is_some());
    eventually("the next is heard", WAIT, || {
        a.tap.rms_at(SOUND_HZ) > HEARD_RMS
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_sound_that_is_still_starting_cancels_it() {
    let url = server!();
    let room = room_name("pendingstop");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    a.engine.set_muted(true);
    eventually("b hears a peer", WAIT, || {
        b.snapshot().voice.participants.len() == 2
    })
    .await;
    // The first play decodes and publishes the track before it starts: stop lands in that window.
    let (played, ()) = tokio::join!(
        a.engine
            .play_soundboard("pending".into(), tone_wav(SOUND_HZ, 3.0)),
        async {
            tokio::task::yield_now().await;
            a.engine.stop_soundboard();
        }
    );
    println!("the cancelled play: {played:?}");
    holds("nothing plays", Duration::from_secs(2), || {
        a.snapshot().voice.local.soundboard.is_none()
            && b.tap.rms_at(SOUND_HZ) < SILENT_RMS
            && a.tap.rms_at(SOUND_HZ) < SILENT_RMS
    })
    .await;
    // The next play still works.
    a.engine
        .play_soundboard("pending".into(), tone_wav(SOUND_HZ, 3.0))
        .await
        .unwrap();
    eventually("b hears the next one", WAIT, || {
        b.tap.rms_at(SOUND_HZ) > HEARD_RMS
    })
    .await;
    assert_eq!(
        server_api::track_sids(&url, &room, "a", "UNKNOWN").len(),
        1,
        "one soundboard track"
    );
}

// What the backend leaves a member who may share video while a moderator's mute holds
// (`publishGrantFor(caps, serverMuted)`): in a token's spelling, and in the admin API's.
const NO_MIC_TOKEN: &[&str] = &["camera", "screen_share", "screen_share_audio"];
const NO_MIC: &[&str] = &["CAMERA", "SCREEN_SHARE", "SCREEN_SHARE_AUDIO"];
const POLL: Duration = Duration::from_millis(200);

fn sfu_mics(url: &str, room: &str, identity: &str) -> usize {
    server_api::track_sids(url, room, identity, "MICROPHONE").len()
}

/// CONNECT without SPEAK, or a running timeout: "Join to listen" must join, and listen.
#[tokio::test(flavor = "multi_thread")]
async fn someone_who_may_publish_nothing_joins_to_listen() {
    let url = server!();
    let room = room_name("listenonly");
    let b = Peer::join(&url, &room, "b", 743.0).await;
    let started = Instant::now();
    let token = token::dev_token_listening(&room, "a", "a");
    let (a, joined) = Peer::try_join(&url, token, "a", 523.0, POLL).await;
    println!(
        "the listen-only join, after {} ms: {joined:?}",
        started.elapsed().as_millis()
    );
    assert!(joined.is_ok(), "a listen-only join failed: {joined:?}");
    assert!(!a.snapshot().voice.local.may_speak);
    eventually("a hears b", WAIT, || a.tap.rms_at(743.0) > HEARD_RMS).await;
    assert_eq!(sfu_mics(&url, &room, "a"), 0);
    assert!(b.tap.rms_at(523.0) < SILENT_RMS);
}

/// Back into a channel where a moderator's mute still holds (it outlives the call): the token has
/// video but no microphone. Once it's lifted, the user's unmute is heard without another join.
#[tokio::test(flavor = "multi_thread")]
async fn joining_while_server_muted_listens_and_speaks_once_it_is_lifted() {
    let url = server!();
    let room = room_name("joinmuted");
    let b = Peer::join(&url, &room, "b", 743.0).await;
    let token = token::dev_token_publishing(&room, "a", "a", Some(NO_MIC_TOKEN));
    let (a, joined) = Peer::try_join(&url, token, "a", 523.0, POLL).await;
    println!("the server-muted join: {joined:?}");
    assert!(joined.is_ok(), "a server-muted join failed: {joined:?}");
    a.engine.set_server_muted(true);
    eventually("a hears b", WAIT, || a.tap.rms_at(743.0) > HEARD_RMS).await;

    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    a.engine.set_server_muted(false);
    // The user unmutes once the lift shows: an unmute before it changes nothing.
    eventually("a may speak again", WAIT, || {
        a.snapshot().voice.local.may_speak
    })
    .await;
    a.engine.set_muted(false);
    eventually("b hears a once the mute is lifted", WAIT, || {
        b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;
}

/// The backend's whole server mute (`livekit.controller.ts`, `muteParticipant`): it mutes the track
/// and then takes the microphone out of the grant, for which LiveKit removes the track.
#[tokio::test(flavor = "multi_thread")]
async fn the_mic_is_heard_again_after_a_moderators_mute_is_lifted() {
    let url = server!();
    let room = room_name("modmute");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;

    let mic = server_api::track_sids(&url, &room, "a", "MICROPHONE");
    server_api::mute_published_track(&url, &room, "a", &mic[0], true);
    server_api::update_publish_grant(&url, &room, "a", true, NO_MIC);
    a.engine.set_server_muted(true);
    eventually("the server removes a's mic track", WAIT, || {
        sfu_mics(&url, &room, "a") == 0
    })
    .await;
    // Out of b's buffers too, or the last of it would count as hearing a again.
    eventually("b stops hearing a", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;

    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    a.engine.set_server_muted(false);
    holds("nothing opens by itself", Duration::from_secs(1), || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    a.engine.set_muted(false);
    let deadline = Instant::now() + WAIT;
    while b.tap.rms_at(523.0) < HEARD_RMS && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let voice = a.snapshot().voice;
    println!(
        "after the lift and the unmute: a shows muted={} may_speak={}, the server has {} mic track(s), b hears a at rms {:.0}",
        voice.muted,
        voice.local.may_speak,
        sfu_mics(&url, &room, "a"),
        b.tap.rms_at(523.0)
    );
    assert!(b.tap.rms_at(523.0) > HEARD_RMS, "a is unmuted and unheard");
}

/// A timeout and its end change only the grant: no track mute, and no server mute in presence.
#[tokio::test(flavor = "multi_thread")]
async fn the_mic_is_heard_again_after_a_timeout_ends() {
    let url = server!();
    let room = room_name("timeout");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;

    server_api::update_publish_grant(&url, &room, "a", false, &[]);
    eventually("the server removes a's mic track", WAIT, || {
        sfu_mics(&url, &room, "a") == 0
    })
    .await;
    // Out of b's buffers too, or the last of it would count as hearing a again.
    eventually("b stops hearing a", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    eventually("a may not speak", WAIT, || {
        !a.snapshot().voice.local.may_speak
    })
    .await;
    println!(
        "timed out: a shows muted={}, while nobody can hear it",
        a.snapshot().voice.muted
    );

    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("a may speak again", WAIT, || {
        a.snapshot().voice.local.may_speak
    })
    .await;
    // Muting and unmuting is all a user could try short of leaving.
    a.engine.set_muted(true);
    holds("a shows muted", Duration::from_millis(500), || {
        a.snapshot().voice.muted
    })
    .await;
    a.engine.set_muted(false);
    let deadline = Instant::now() + WAIT;
    while b.tap.rms_at(523.0) < HEARD_RMS && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    println!(
        "after the timeout: a shows muted={}, the server has {} mic track(s), b hears a at rms {:.0}",
        a.snapshot().voice.muted,
        sfu_mics(&url, &room, "a"),
        b.tap.rms_at(523.0)
    );
    assert!(b.tap.rms_at(523.0) > HEARD_RMS, "a is unmuted and unheard");
}

/// The backend's token for someone timed out, asked for again at each rejoin.
struct ListeningTokens(String);

impl TokenSource for ListeningTokens {
    fn room_close_ends_call(&self, _call: u64) -> bool {
        false
    }

    fn token(&self, _call: u64) -> Pin<Box<dyn Future<Output = Result<String, CoreError>> + Send>> {
        let token = token::dev_token_listening(&self.0, "a", "a");
        Box::pin(async move { Ok(token) })
    }
}

/// The room is lost during a timeout: the rejoin's token can't publish, and the call must go on.
#[tokio::test(flavor = "multi_thread")]
async fn a_rejoin_during_a_timeout_keeps_listening() {
    let url = server!();
    let room = room_name("timeoutrejoin");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let _b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("a hears b", WAIT, || a.tap.rms_at(743.0) > HEARD_RMS).await;
    server_api::update_publish_grant(&url, &room, "a", false, &[]);
    a.engine
        .set_token_source(Arc::new(ListeningTokens(room.clone())));
    a.engine.drop_room_for_test();
    let deadline = Instant::now() + WAIT;
    while a.snapshot().rejoins == 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let snapshot = a.snapshot();
    println!(
        "the rejoin: rejoins={} status={:?} attempt={:?} last_error={:?}",
        snapshot.rejoins, snapshot.voice.status, snapshot.rejoin_attempt, snapshot.last_error
    );
    assert_eq!(snapshot.rejoins, 1, "the rejoin never took");
    eventually("a hears b again", WAIT, || a.tap.rms_at(743.0) > HEARD_RMS).await;
}

/// Push-to-talk has no unmute button, so a mute the room set mustn't outlive its lift: the key
/// works again, and the mic stays shut until the key is held.
#[tokio::test(flavor = "multi_thread")]
async fn push_to_talk_works_again_once_a_timeout_ends() {
    let url = server!();
    let room = room_name("pttlift");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    a.engine.set_ptt_mode(true);
    eventually("b hears nothing yet", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;

    server_api::update_publish_grant(&url, &room, "a", false, &[]);
    eventually("a may not speak", WAIT, || {
        !a.snapshot().voice.local.may_speak
    })
    .await;
    a.engine.set_ptt_pressed(true);
    holds(
        "the key is dead meanwhile",
        Duration::from_millis(500),
        || b.tap.rms_at(523.0) < SILENT_RMS,
    )
    .await;
    a.engine.set_ptt_pressed(false);

    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("the mic is republished", WAIT, || {
        sfu_mics(&url, &room, "a") == 1
    })
    .await;
    holds(
        "closed until the key is held",
        Duration::from_secs(1),
        || b.tap.rms_at(523.0) < SILENT_RMS,
    )
    .await;
    a.engine.set_ptt_pressed(true);
    eventually("held: audible, with no unmute", WAIT, || {
        b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;
    a.engine.set_ptt_pressed(false);
    eventually("released: silent", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
}

/// The right to speak flapping while the mic is being published (a publish the server refuses
/// takes 10 s to fail): whatever the order, the call ends up as the last grant says.
#[tokio::test(flavor = "multi_thread")]
async fn permission_lost_while_the_mic_is_being_published_leaves_no_mic() {
    let url = server!();
    let room = room_name("inflight");
    let b = Peer::join(&url, &room, "b", 743.0).await;
    let token = token::dev_token_listening(&room, "a", "a");
    let (a, joined) = Peer::try_join(&url, token, "a", 523.0, POLL).await;
    assert!(joined.is_ok(), "{joined:?}");
    // The publish waits a moment before it is sent, so the loss lands while it is in flight and
    // the server, which no longer allows it, never answers (the SDK's 10 s timeout).
    a.engine.delay_next_mic_publish_for_test(1500);
    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("a publish of the mic began", WAIT, || {
        a.engine.mic_publishes_for_test().1 > 0
    })
    .await;
    server_api::update_publish_grant(&url, &room, "a", false, &[]);
    eventually("a may not speak", WAIT, || {
        !a.snapshot().voice.local.may_speak
    })
    .await;
    // The loss came while a publish was under way: the server never answers it.
    assert!(
        a.engine.mic_publishes_for_test().1 > 0,
        "no publish was in flight when the right was lost"
    );
    // It ends by the SDK's 10 s timeout: wait for that, not a guess.
    let began = Instant::now();
    eventually("no publish is under way", Duration::from_secs(30), || {
        a.engine.mic_publishes_for_test().1 == 0
    })
    .await;
    println!(
        "publishes begun: {}, the last one ended {} ms after the grant was lost",
        a.engine.mic_publishes_for_test().0,
        began.elapsed().as_millis()
    );
    // Nothing of a's is on the server, and it is still here.
    holds("no mic comes back", Duration::from_secs(1), || {
        sfu_mics(&url, &room, "a") == 0
    })
    .await;
    assert_eq!(a.snapshot().voice.status, VoiceStatus::Connected);
    assert!(a.snapshot().voice.muted);

    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("the mic is republished", WAIT, || {
        sfu_mics(&url, &room, "a") == 1
    })
    .await;
    a.engine.set_muted(false);
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
}

/// The right to speak lost and back at once, with the mic on the server: LiveKit removed the
/// track at each loss, however little of it the engine saw, so the mic must be a fresh one.
#[tokio::test(flavor = "multi_thread")]
async fn permission_lost_and_back_at_once_is_heard_after_the_unmute() {
    let url = server!();
    let room = room_name("fastflap");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
    // Different lengths of flapping end at different points of the republish.
    for flaps in 1..=6 {
        for _ in 0..flaps {
            server_api::update_publish_grant(&url, &room, "a", false, &[]);
            server_api::update_publish_grant(&url, &room, "a", true, &[]);
        }
        eventually("a shows muted and may speak", WAIT, || {
            let voice = a.snapshot().voice;
            voice.muted && voice.local.may_speak
        })
        .await;
        eventually("b stops hearing a", WAIT, || {
            b.tap.rms_at(523.0) < SILENT_RMS
        })
        .await;
        // The last loss can still be on its way and mute a again, which a user sees and undoes.
        let deadline = Instant::now() + WAIT;
        let mut unmutes = 0;
        let mut rms = b.tap.rms_at(523.0);
        while rms <= HEARD_RMS && Instant::now() < deadline {
            if a.snapshot().voice.muted {
                a.engine.set_muted(false);
                unmutes += 1;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            rms = b.tap.rms_at(523.0);
        }
        let voice = a.snapshot().voice;
        println!(
            "after {flaps} flap(s) and {unmutes} unmute(s): a shows muted={} may_speak={}, the server has {} mic track(s), b hears a at rms {:.0}",
            voice.muted,
            voice.local.may_speak,
            sfu_mics(&url, &room, "a"),
            rms
        );
        assert!(rms > HEARD_RMS, "a is unmuted and unheard");
        eventually("one mic on the server", WAIT, || {
            sfu_mics(&url, &room, "a") == 1
        })
        .await;
        let mic = server_api::track_sids(&url, &room, "a", "MICROPHONE");
        assert!(
            !server_api::track_muted(&url, &room, "a", &mic[0]),
            "a is unmuted and the server has the mic muted"
        );
    }
}

/// A role change takes the microphone out of the grant and nothing else: no track mute, no
/// presence mute, so the engine has only the permission to go by.
#[tokio::test(flavor = "multi_thread")]
async fn a_role_that_loses_and_regains_the_mic_is_heard_after_the_unmute() {
    let url = server!();
    let room = room_name("rolechange");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;

    server_api::update_publish_grant(&url, &room, "a", true, NO_MIC);
    eventually("a's mic is gone", WAIT, || sfu_mics(&url, &room, "a") == 0).await;
    eventually("a shows muted and may not speak", WAIT, || {
        let voice = a.snapshot().voice;
        voice.muted && !voice.local.may_speak
    })
    .await;
    eventually("b stops hearing a", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;

    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("the mic is republished", WAIT, || {
        sfu_mics(&url, &room, "a") == 1
    })
    .await;
    holds("not open by itself", Duration::from_secs(1), || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    a.engine.set_muted(false);
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;
}

/// The soundboard's track dies with the grant too: the first sound after the lift must come
/// out on a fresh track, not on the dead one `soundboard_published` still sees.
#[tokio::test(flavor = "multi_thread")]
async fn the_soundboard_plays_again_after_a_timeout_ends() {
    let url = server!();
    let room = room_name("soundlift");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    a.engine
        .play_soundboard("s-1".into(), tone_wav(SOUND_HZ, 1.0))
        .await
        .expect("plays");
    eventually("b hears the sound", WAIT, || {
        b.tap.rms_at(SOUND_HZ) > HEARD_RMS
    })
    .await;

    server_api::update_publish_grant(&url, &room, "a", false, &[]);
    eventually("a may not speak", WAIT, || {
        !a.snapshot().voice.local.may_speak
    })
    .await;
    // Room for the reconcile that drops the dead track to finish.
    eventually("b stops hearing the sound", WAIT, || {
        b.tap.rms_at(SOUND_HZ) < SILENT_RMS
    })
    .await;
    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("a may speak again", WAIT, || {
        a.snapshot().voice.local.may_speak
    })
    .await;
    eventually("the mic is republished", WAIT, || {
        sfu_mics(&url, &room, "a") == 1
    })
    .await;
    a.engine
        .play_soundboard("s-2".into(), tone_wav(SOUND_HZ, 2.0))
        .await
        .expect("plays");
    eventually("b hears the sound again", WAIT, || {
        b.tap.rms_at(SOUND_HZ) > HEARD_RMS
    })
    .await;
}

/// A user who presses unmute while timed out gets nothing from it: when the timeout ends, the mic
/// is still shut, until an unmute after the lift.
#[tokio::test(flavor = "multi_thread")]
async fn an_unmute_while_timed_out_does_not_open_the_mic_at_the_lift() {
    let url = server!();
    let room = room_name("unmutetimeout");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    eventually("b hears a", WAIT, || b.tap.rms_at(523.0) > HEARD_RMS).await;

    server_api::update_publish_grant(&url, &room, "a", false, &[]);
    eventually("a may not speak", WAIT, || {
        !a.snapshot().voice.local.may_speak
    })
    .await;
    eventually("b stops hearing a", WAIT, || {
        b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    a.engine.set_muted(false);
    assert!(a.snapshot().voice.muted, "the unmute opened a dead mic");

    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("the mic is republished", WAIT, || {
        sfu_mics(&url, &room, "a") == 1
    })
    .await;
    holds("silent, and shown muted", Duration::from_secs(1), || {
        a.snapshot().voice.muted && b.tap.rms_at(523.0) < SILENT_RMS
    })
    .await;
    a.engine.set_muted(false);
    eventually("b hears a after the unmute", WAIT, || {
        b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;
}

/// The soundboard track is in the grant as source `unknown`, only for a member who may speak:
/// a role without the mic loses it too, and the sound after the lift must use a fresh track.
#[tokio::test(flavor = "multi_thread")]
async fn the_soundboard_plays_again_after_a_role_without_the_mic_is_lifted() {
    let url = server!();
    let room = room_name("soundrole");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    a.engine
        .play_soundboard("s-1".into(), tone_wav(SOUND_HZ, 1.0))
        .await
        .expect("plays");
    eventually("b hears the sound", WAIT, || {
        b.tap.rms_at(SOUND_HZ) > HEARD_RMS
    })
    .await;

    server_api::update_publish_grant(&url, &room, "a", true, NO_MIC);
    eventually("a may not speak", WAIT, || {
        !a.snapshot().voice.local.may_speak
    })
    .await;
    eventually("b stops hearing the sound", WAIT, || {
        b.tap.rms_at(SOUND_HZ) < SILENT_RMS
    })
    .await;
    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("the mic is republished", WAIT, || {
        sfu_mics(&url, &room, "a") == 1
    })
    .await;
    a.engine
        .play_soundboard("s-2".into(), tone_wav(SOUND_HZ, 2.0))
        .await
        .expect("plays");
    eventually("b hears the sound again", WAIT, || {
        b.tap.rms_at(SOUND_HZ) > HEARD_RMS
    })
    .await;
}

/// Push-to-talk, timed out, then deafened, then the lift, then undeafened: the key works and the
/// mic stays shut until it is held.
#[tokio::test(flavor = "multi_thread")]
async fn push_to_talk_works_after_a_timeout_ends_while_deafened() {
    let url = server!();
    let room = room_name("pttdeaf");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    a.engine.set_ptt_mode(true);
    server_api::update_publish_grant(&url, &room, "a", false, &[]);
    eventually("a may not speak", WAIT, || {
        !a.snapshot().voice.local.may_speak
    })
    .await;
    a.engine.set_deafened(true);

    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("the mic is republished", WAIT, || {
        sfu_mics(&url, &room, "a") == 1
    })
    .await;
    a.engine.set_deafened(false);
    holds(
        "closed until the key is held",
        Duration::from_secs(1),
        || b.tap.rms_at(523.0) < SILENT_RMS,
    )
    .await;
    a.engine.set_ptt_pressed(true);
    eventually("held: audible, with no unmute", WAIT, || {
        b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;
    a.engine.set_ptt_pressed(false);
}

/// A publish that failed in the background (the server's answer lost, say) leaves no mic: the
/// user's next unmute tries again.
#[tokio::test(flavor = "multi_thread")]
async fn an_unmute_retries_a_mic_publish_that_failed() {
    let url = server!();
    let room = room_name("publishretry");
    let a = Peer::join(&url, &room, "a", 523.0).await;
    let b = Peer::join(&url, &room, "b", 743.0).await;
    server_api::update_publish_grant(&url, &room, "a", false, &[]);
    eventually("a's mic is gone", WAIT, || sfu_mics(&url, &room, "a") == 0).await;
    eventually("a may not speak", WAIT, || {
        !a.snapshot().voice.local.may_speak
    })
    .await;

    // A withdrawal still under way when the right returns would take the failure meant for the
    // publish, and the mic would be there after all.
    eventually("a's mic is taken down", WAIT, || {
        a.engine.mic_withdrawn_for_test()
    })
    .await;
    a.engine.fail_mic_publishes_for_test(1);
    server_api::update_publish_grant(&url, &room, "a", true, &[]);
    eventually("a may speak again", WAIT, || {
        a.snapshot().voice.local.may_speak
    })
    .await;
    holds(
        "the failed publish leaves no mic",
        Duration::from_secs(1),
        || sfu_mics(&url, &room, "a") == 0,
    )
    .await;
    a.engine.set_muted(false);
    eventually("b hears a after the unmute", WAIT, || {
        b.tap.rms_at(523.0) > HEARD_RMS
    })
    .await;
}

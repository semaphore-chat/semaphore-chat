//! #1309: soundboard sounds as events, the rules of the design's section 5, against `FakeBackend`,
//! `FakeMedia` and `FakeClock`. Time is paused: core's timers run when a test waits.

mod common;

use common::w4::sound_json;
use common::*;
use semaphore_core::backend::BackendError;
use semaphore_core::model::{LoadState, PlayingSoundView, SoundboardBlocked};
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::time::Duration;

const VOICE: &str = "00000000-0000-4000-8000-000000000001";
const COMMUNITY: &str = "comm";
const S1: &str = "00000000-0000-4000-8000-0000000000a1";
const S2: &str = "00000000-0000-4000-8000-0000000000a2";
const PLAY: &str = "00000000-0000-4000-8000-0000000000f0";

fn presence(id: &str) -> Value {
    json!({
        "id": id, "username": id, "displayName": format!("{id} name"), "avatarUrl": null,
        "joinedAt": "2026-09-22T18:00:00.000Z", "isDeafened": false, "isServerMuted": false,
    })
}

fn played_json(play: &str, user: &str, sound: &str, carrier: &str) -> Value {
    let file = if sound == S1 { "f1" } else { "f2" };
    json!({
        "playId": play, "channelId": VOICE, "communityId": COMMUNITY, "userId": user,
        "soundId": sound, "fileId": file, "name": "Horn", "emoji": "📯", "carrier": carrier,
    })
}

fn played(play: &str, user: &str) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "soundboardSoundPlayed",
        played_json(play, user, S1, "event"),
    )
}

/// Who the server and the engine are.
#[derive(Clone, Copy)]
struct Setup {
    server_events: bool,
    engine_events: bool,
}

const NEW: Setup = Setup {
    server_events: true,
    engine_events: true,
};

fn prepared(setup: Setup) -> Rig {
    let rig = Rig::with_media();
    rig.backend
        .sound_events
        .store(setup.server_events, Ordering::SeqCst);
    rig.media
        .plays_events
        .store(setup.engine_events, Ordering::SeqCst);
    rig.backend.channels.lock().unwrap().push(json!({
        "id": VOICE, "name": "squad", "communityId": COMMUNITY, "type": "VOICE", "position": 1,
        "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    }));
    *rig.backend.voice_users.lock().unwrap() =
        [ME, "bob", "carol"].into_iter().map(presence).collect();
    rig.backend.w4.answer(
        "sounds",
        json!([sound_json(S1, "f1"), sound_json(S2, "f2")]),
    );
    rig.backend.w4.answer("stop_sound", Value::Null);
    rig.backend.w2.answer("friends", json!([]));
    rig.backend
        .w2
        .answer("requests", json!({ "received": [], "sent": [] }));
    rig.backend.w2.answer("blocked", json!([]));
    let mut files = rig.backend.files.lock().unwrap();
    files.insert("f1".into(), vec![1, 2, 3]);
    files.insert("f2".into(), vec![4, 5]);
    drop(files);
    rig
}

/// In the channel's call, its sounds listed, and core's work running on its own task.
async fn joined(setup: Setup, volume: u32) -> Rig {
    joined_after(setup, volume, |_| {}).await
}

async fn joined_after(setup: Setup, volume: u32, configure: impl FnOnce(&Rig)) -> Rig {
    let rig = prepared(setup);
    configure(&rig);
    let mut rig = rig.signed_in().await;
    rig.core.set_soundboard_volume(volume);
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.core.soundboard(COMMUNITY.into());
    rig.core.voice();
    let core = rig.core.clone();
    tokio::spawn(async move { core.drive().await });
    wait(100).await;
    rig
}

async fn wait(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

fn calls(rig: &Rig, prefix: &str) -> Vec<String> {
    rig.media
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| call.starts_with(prefix))
        .cloned()
        .collect()
}

fn badges(rig: &Rig) -> Vec<String> {
    rig.core
        .voice()
        .sounds_playing
        .iter()
        .map(|sound| format!("{} {}", sound.user_id, sound.play_id))
        .collect()
}

fn answer_play(rig: &Rig, carrier: &str) {
    rig.backend
        .w4
        .answer("play_sound", played_json(PLAY, ME, S1, carrier));
}

#[tokio::test(start_paused = true)]
async fn a_call_asks_for_sound_events_only_when_the_engine_plays_them() {
    let rig = joined(NEW, 100).await;
    assert_eq!(
        *rig.backend.asked_sound_events.lock().unwrap(),
        [Some(true)]
    );
    rig.core.voice_token().await.unwrap();
    assert_eq!(
        *rig.backend.asked_sound_events.lock().unwrap(),
        [Some(true), Some(true)]
    );
    let rig = joined(
        Setup {
            server_events: true,
            engine_events: false,
        },
        100,
    )
    .await;
    assert_eq!(*rig.backend.asked_sound_events.lock().unwrap(), [None]);
    // Such a client hears the server's events and leaves them: the sender uses a track for it.
    rig.core.ingest(played("p1", "bob"));
    wait(100).await;
    assert!(badges(&rig).is_empty());
    assert!(calls(&rig, "event").is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_old_server_gets_the_track_and_no_post() {
    let rig = joined(
        Setup {
            server_events: false,
            engine_events: true,
        },
        100,
    )
    .await;
    rig.core.play_sound(S1.into()).await.unwrap();
    assert_eq!(calls(&rig, "soundboard"), [format!("soundboard {S1} 3")]);
    assert_eq!(rig.backend.w4.count("play_sound"), 0);
    rig.core.stop_sound();
    wait(10).await;
    assert_eq!(rig.backend.w4.count("stop_sound"), 0);
    assert_eq!(calls(&rig, "soundboard stop").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn another_persons_sound_plays_once_and_shows_until_it_ends() {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(played("p1", "bob"));
    assert_eq!(
        rig.core.voice().sounds_playing,
        [PlayingSoundView {
            play_id: "p1".into(),
            user_id: "bob".into(),
            name: "Horn".into(),
            emoji: Some("📯".into()),
        }]
    );
    wait(10).await;
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3"]);
    wait(4_900).await;
    assert_eq!(badges(&rig), ["bob p1"]);
    wait(200).await;
    assert!(badges(&rig).is_empty());
    // It ran out on its own: nothing to stop, and delivered again it stays quiet.
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3"]);
}

#[tokio::test(start_paused = true)]
async fn my_own_event_and_another_channels_are_ignored() {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(played("p1", ME));
    let mut elsewhere = played_json("p2", "bob", S1, "event");
    elsewhere["channelId"] = json!("elsewhere");
    rig.core.ingest(event("soundboardSoundPlayed", elsewhere));
    wait(10).await;
    assert!(badges(&rig).is_empty());
    assert!(calls(&rig, "event").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_track_play_only_shows_the_badge_for_two_seconds() {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(event(
        "soundboardSoundPlayed",
        played_json("p1", "bob", S1, "track"),
    ));
    wait(1_900).await;
    assert_eq!(badges(&rig), ["bob p1"]);
    wait(200).await;
    assert!(badges(&rig).is_empty());
    assert!(calls(&rig, "event").is_empty());
}

#[tokio::test(start_paused = true)]
async fn volume_zero_and_a_muted_person_show_the_badge_and_fetch_nothing() {
    let rig = joined(NEW, 0).await;
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    assert_eq!(badges(&rig), ["bob p1"]);
    assert_eq!(rig.backend.w4.count("file"), 0);
    rig.core.set_soundboard_volume(100);
    rig.core.set_soundboard_muted("carol".into(), true);
    assert!(calls(&rig, "board-muted").contains(&"board-muted carol true".to_owned()));
    rig.core.ingest(played("p2", "carol"));
    wait(10).await;
    assert_eq!(rig.backend.w4.count("file"), 0);
    assert!(calls(&rig, "event").is_empty());
    wait(2_100).await;
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_mute_of_my_own_account_never_reaches_the_engine() {
    let rig = joined(NEW, 100).await;
    rig.core.set_soundboard_muted(ME.into(), true);
    assert_eq!(
        calls(&rig, "board-muted"),
        [format!("board-muted {ME} false")]
    );
    assert!(rig.core.soundboard_muted().contains(ME), "still kept");
    answer_play(&rig, "event");
    rig.core.play_sound(S1.into()).await.unwrap();
    wait(10).await;
    assert_eq!(calls(&rig, "event"), [format!("event {PLAY} {ME} f1 3")]);
}

#[tokio::test(start_paused = true)]
async fn a_mute_of_my_account_from_before_the_sign_in_is_taken_back_when_i_play() {
    let prepared = prepared(NEW);
    // The device's kept mutes are handed over before anyone is signed in.
    prepared.core.set_soundboard_muted(ME.into(), true);
    let mut rig = prepared.signed_in().await;
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.core.soundboard(COMMUNITY.into());
    let core = rig.core.clone();
    tokio::spawn(async move { core.drive().await });
    wait(100).await;
    answer_play(&rig, "event");
    rig.core.play_sound(S1.into()).await.unwrap();
    wait(10).await;
    assert_eq!(
        calls(&rig, "board-muted"),
        [
            format!("board-muted {ME} true"),
            format!("board-muted {ME} false")
        ]
    );
    assert_eq!(calls(&rig, "event"), [format!("event {PLAY} {ME} f1 3")]);
}

#[tokio::test(start_paused = true)]
async fn a_sound_not_ready_in_two_seconds_is_dropped() {
    let rig = joined(NEW, 0).await;
    rig.core.set_soundboard_volume(100);
    let release = rig.backend.w4.hold("file");
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    rig.clock.advance(2_001);
    release.send(()).unwrap();
    wait(10).await;
    assert!(calls(&rig, "event").is_empty());
    assert_eq!(badges(&rig), ["bob p1"]);
}

/// Starts bob's and carol's sounds and waits until the engine has both.
async fn two_playing() -> Rig {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(played("p1", "bob"));
    rig.core.ingest(played("p2", "carol"));
    wait(10).await;
    assert_eq!(calls(&rig, "event").len(), 2);
    assert_eq!(badges(&rig), ["bob p1", "carol p2"]);
    rig
}

fn presence_event(
    name: &str,
    user: &str,
    server_muted: bool,
) -> semaphore_core::realtime::RealtimeEvent {
    let mut listed = presence(user);
    listed["isServerMuted"] = json!(server_muted);
    event(
        name,
        json!({ "channelId": VOICE, "userId": user, "user": listed }),
    )
}

#[tokio::test(start_paused = true)]
async fn a_sound_stops_on_its_stop_and_a_newer_one_replaces_it() {
    let rig = two_playing().await;
    let stopped = |play: &str, user: &str| {
        event(
            "soundboardSoundStopped",
            json!({ "playId": play, "channelId": VOICE, "userId": user }),
        )
    };
    rig.core.ingest(stopped("other", "bob"));
    rig.core.ingest(stopped("p1", "carol"));
    wait(10).await;
    assert!(calls(&rig, "event stop").is_empty());
    rig.core.ingest(stopped("p1", "bob"));
    wait(10).await;
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
    rig.core.ingest(played("p3", "carol"));
    wait(10).await;
    assert_eq!(
        calls(&rig, "event stop"),
        ["event stop p1", "event stop p2"]
    );
    assert_eq!(badges(&rig), ["carol p3"]);
}

#[tokio::test(start_paused = true)]
async fn a_sound_stops_when_its_person_leaves_is_muted_or_timed_out() {
    let rig = two_playing().await;
    rig.core
        .ingest(presence_event("voiceChannelUserUpdated", "bob", false));
    wait(10).await;
    assert_eq!(badges(&rig), ["bob p1", "carol p2"]);
    rig.core
        .ingest(presence_event("voiceChannelUserUpdated", "bob", true));
    wait(10).await;
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
    // And a server-muted person's next one doesn't start.
    rig.core.ingest(played("p3", "bob"));
    wait(10).await;
    assert_eq!(badges(&rig), ["carol p2"]);
    rig.core
        .ingest(presence_event("voiceChannelUserLeft", "carol", false));
    wait(10).await;
    assert_eq!(
        calls(&rig, "event stop"),
        ["event stop p1", "event stop p2"]
    );

    let rig = two_playing().await;
    let timed_out = |community: &str| {
        event(
            "userTimedOut",
            json!({
                "communityId": community, "userId": "bob", "durationSeconds": 60,
                "expiresAt": "2026-09-22T19:00:00Z",
            }),
        )
    };
    rig.core.ingest(timed_out("elsewhere"));
    wait(10).await;
    assert!(calls(&rig, "event stop").is_empty());
    rig.core.ingest(timed_out(COMMUNITY));
    wait(10).await;
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
}

#[tokio::test(start_paused = true)]
async fn leaving_the_call_and_signing_out_stop_everything() {
    let rig = two_playing().await;
    rig.core.leave_voice().await.unwrap();
    wait(10).await;
    assert!(badges(&rig).is_empty());
    assert_eq!(
        calls(&rig, "event stop"),
        ["event stop p1", "event stop p2"]
    );

    let rig = two_playing().await;
    rig.core.sign_out().await.unwrap();
    wait(10).await;
    assert!(badges(&rig).is_empty());
    assert_eq!(calls(&rig, "disconnect").len(), 1, "the engine stops them");
}

#[tokio::test(start_paused = true)]
async fn a_fetch_that_ends_after_the_stop_the_leave_or_the_session_plays_nothing() {
    for ending in ["stop", "leave", "sign out"] {
        let rig = joined(NEW, 0).await;
        rig.core.set_soundboard_volume(100);
        let release = rig.backend.w4.hold("file");
        rig.core.ingest(played("p1", "bob"));
        wait(10).await;
        match ending {
            "stop" => rig.core.ingest(event(
                "soundboardSoundStopped",
                json!({ "playId": "p1", "channelId": VOICE, "userId": "bob" }),
            )),
            "leave" => rig.core.leave_voice().await.unwrap(),
            _ => rig.core.sign_out().await.unwrap(),
        }
        release.send(()).unwrap();
        wait(10).await;
        assert!(calls(&rig, "event").is_empty(), "{ending}");
        assert!(badges(&rig).is_empty(), "{ending}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_engine_starts_a_sound_reaches_it_again() {
    let rig = joined(NEW, 100).await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.media.hold_sound.lock().unwrap() = Some(gate);
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    rig.core
        .ingest(presence_event("voiceChannelUserLeft", "bob", false));
    wait(10).await;
    release.send(()).unwrap();
    wait(10).await;
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_ninth_sound_drops_the_oldest() {
    let rig = joined(NEW, 100).await;
    for n in 1..=9 {
        rig.core.ingest(played(&format!("p{n}"), &format!("u{n}")));
        wait(10).await;
    }
    assert_eq!(calls(&rig, "event p").len(), 9);
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
    assert_eq!(badges(&rig).len(), 8);
}

#[tokio::test(start_paused = true)]
async fn my_press_posts_plays_from_the_answer_and_stops_for_everyone() {
    let rig = joined(NEW, 100).await;
    answer_play(&rig, "event");
    rig.core.play_sound(S1.into()).await.unwrap();
    wait(10).await;
    assert_eq!(
        rig.backend
            .w4
            .calls()
            .iter()
            .filter(|call| call.starts_with("play_sound"))
            .collect::<Vec<_>>(),
        [&format!("play_sound {VOICE} {S1} false")]
    );
    assert_eq!(calls(&rig, "event"), [format!("event {PLAY} {ME} f1 3")]);
    assert!(calls(&rig, "soundboard").is_empty(), "nothing on a track");
    assert_eq!(
        rig.core.soundboard(COMMUNITY.into()).playing.as_deref(),
        Some(S1)
    );
    // The server's own copy of the event changes nothing.
    rig.core.ingest(event(
        "soundboardSoundPlayed",
        played_json(PLAY, ME, S1, "event"),
    ));
    rig.core.stop_sound();
    wait(10).await;
    assert_eq!(calls(&rig, "event stop"), [format!("event stop {PLAY}")]);
    assert!(
        rig.backend
            .w4
            .calls()
            .contains(&format!("stop_sound {VOICE} {PLAY}"))
    );
    assert_eq!(rig.core.soundboard(COMMUNITY.into()).playing, None);
}

#[tokio::test(start_paused = true)]
async fn my_press_at_volume_zero_stays_stoppable() {
    let rig = joined(NEW, 0).await;
    answer_play(&rig, "event");
    rig.core.play_sound(S1.into()).await.unwrap();
    wait(10_000).await;
    assert_eq!(rig.backend.w4.count("file"), 0);
    assert_eq!(
        rig.core.soundboard(COMMUNITY.into()).playing.as_deref(),
        Some(S1)
    );
    wait(25_000).await;
    assert_eq!(rig.core.soundboard(COMMUNITY.into()).playing, None);
}

#[tokio::test(start_paused = true)]
async fn a_stop_before_the_posts_answer_stops_it_for_everyone() {
    let rig = joined(NEW, 100).await;
    answer_play(&rig, "event");
    let release = rig.backend.w4.hold("play_sound");
    let core = rig.core.clone();
    let press = tokio::spawn(async move { core.play_sound(S1.into()).await });
    wait(10).await;
    rig.core.stop_sound();
    release.send(()).unwrap();
    press.await.unwrap().unwrap();
    wait(10).await;
    assert!(calls(&rig, "event").is_empty());
    assert!(
        rig.backend
            .w4
            .calls()
            .contains(&format!("stop_sound {VOICE} {PLAY}"))
    );
}

#[tokio::test(start_paused = true)]
async fn a_track_carrier_sends_the_track_until_the_engine_says_it_ended() {
    let rig = joined(NEW, 100).await;
    rig.media.can_send_track.store(true, Ordering::SeqCst);
    answer_play(&rig, "track");
    rig.core.play_sound(S1.into()).await.unwrap();
    assert_eq!(calls(&rig, "soundboard"), [format!("soundboard {S1} 3")]);
    assert!(calls(&rig, "event").is_empty());
    assert!(
        rig.backend
            .w4
            .calls()
            .contains(&format!("play_sound {VOICE} {S1} true"))
    );
    let report = |sound: Option<&str>| semaphore_core::model::VoiceView {
        status: semaphore_core::model::VoiceStatus::Connected,
        local: semaphore_core::model::LocalMediaView {
            soundboard: sound.map(Into::into),
            may_speak: true,
            ..Default::default()
        },
        ..Default::default()
    };
    rig.core.ingest_media(1, report(Some(S1)));
    wait(3_000).await;
    assert_eq!(badges(&rig), [format!("{ME} {PLAY}")]);
    rig.core.ingest_media(1, report(None));
    assert!(badges(&rig).is_empty());
    assert!(calls(&rig, "soundboard stop").is_empty());
}

fn refused(status: u16, retry_after_ms: Option<u64>) -> BackendError {
    BackendError {
        status,
        code: ErrorCode::RateLimited,
        message: "Too many sounds, wait a moment".into(),
        retryable: true,
        retry_after_ms,
    }
}

#[tokio::test(start_paused = true)]
async fn a_429_disables_the_board_for_as_long_as_it_says_with_no_error() {
    let rig = joined(NEW, 100).await;
    answer_play(&rig, "event");
    rig.backend
        .w4
        .fail_next("play_sound", refused(429, Some(4_000)));
    let now = semaphore_core::platform::Clock::now_ms(&*rig.clock);
    rig.core.play_sound(S1.into()).await.unwrap();
    let board = rig.core.soundboard(COMMUNITY.into());
    assert_eq!(board.cooldown_until_ms, Some(now + 4_000));
    assert_eq!(board.error, None);
    rig.core.play_sound(S1.into()).await.unwrap();
    assert_eq!(rig.backend.w4.count("play_sound"), 1);
    rig.clock.advance(4_000);
    wait(4_100).await;
    assert_eq!(
        rig.core.soundboard(COMMUNITY.into()).cooldown_until_ms,
        None
    );
    rig.core.play_sound(S1.into()).await.unwrap();
    assert_eq!(rig.backend.w4.count("play_sound"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_refused_press_and_a_bad_file_say_so_and_others_failures_do_not() {
    let rig = joined(NEW, 100).await;
    rig.backend.w4.fail_next("play_sound", refused(409, None));
    assert!(rig.core.play_sound(S1.into()).await.is_err());
    assert!(rig.core.soundboard(COMMUNITY.into()).error.is_some());

    // My own press whose sound won't decode: said. Someone else's: the badge alone.
    answer_play(&rig, "event");
    *rig.media.sound_event_fails.lock().unwrap() = Some("too long".into());
    assert!(rig.core.play_sound(S1.into()).await.is_err());
    let board = rig.core.soundboard(COMMUNITY.into());
    assert!(board.error.unwrap().message.contains("too long"));
    rig.core.stop_sound();
    wait(3_000).await;

    let rig = joined(NEW, 100).await;
    *rig.media.sound_event_fails.lock().unwrap() = Some("too long".into());
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    assert_eq!(badges(&rig), ["bob p1"]);
    assert_eq!(rig.core.soundboard(COMMUNITY.into()).error, None);
    wait(2_100).await;
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_board_says_why_it_is_disabled() {
    let rig = joined(NEW, 100).await;
    assert_eq!(rig.core.soundboard(COMMUNITY.into()).blocked, None);
    assert_eq!(
        rig.core.soundboard("other".into()).blocked,
        Some(SoundboardBlocked::NotInCall)
    );
    rig.core.set_deafened(true).await.unwrap();
    assert_eq!(
        rig.core.soundboard(COMMUNITY.into()).blocked,
        Some(SoundboardBlocked::Deafened)
    );
    rig.core.set_deafened(false).await.unwrap();
    rig.core
        .ingest(presence_event("voiceChannelUserUpdated", ME, true));
    wait(10).await;
    assert_eq!(
        rig.core.soundboard(COMMUNITY.into()).blocked,
        Some(SoundboardBlocked::ServerMuted)
    );
}

/// "A moderator muted you" is for a mute one holds now. A lifted one leaves the mic off like my
/// own mute does, and a right to speak lost (or a timeout) is named for what it is.
#[tokio::test(start_paused = true)]
async fn only_a_moderators_standing_mute_is_named_on_the_board() {
    use semaphore_core::model::{LocalMediaView, VoiceStatus, VoiceView};
    let rig = joined(NEW, 100).await;
    // The engine keeps `server_muted` on while the mic is off from the room's mute.
    let muted_by_the_room = |may_speak| VoiceView {
        status: VoiceStatus::Connected,
        muted: true,
        server_muted: true,
        local: LocalMediaView {
            may_speak,
            ..Default::default()
        },
        ..Default::default()
    };
    let blocked = || rig.core.soundboard(COMMUNITY.into()).blocked;
    let held = |muted| {
        rig.core
            .ingest(presence_event("voiceChannelUserUpdated", ME, muted));
    };

    held(true);
    rig.core.ingest_media(1, muted_by_the_room(false));
    wait(10).await;
    assert_eq!(blocked(), Some(SoundboardBlocked::ServerMuted));

    held(false);
    rig.core.ingest_media(1, muted_by_the_room(true));
    wait(10).await;
    assert_eq!(blocked(), None, "lifted: as with my own mute");

    rig.core.ingest_media(1, muted_by_the_room(false));
    assert_eq!(blocked(), Some(SoundboardBlocked::CannotSpeak));

    // My own mute, for comparison.
    rig.core.ingest_media(1, muted_by_the_room(true));
    rig.core.set_muted(true).await.unwrap();
    assert_eq!(blocked(), None);
}

#[tokio::test(start_paused = true)]
async fn the_sounds_are_read_ahead_after_the_join_unless_the_volume_is_zero() {
    let rig = joined(NEW, 100).await;
    assert_eq!(rig.backend.w4.count("file"), 0, "the join comes first");
    wait(3_000).await;
    assert_eq!(rig.backend.w4.count("file"), 2);
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    assert_eq!(rig.backend.w4.count("file"), 2);

    let rig = joined(NEW, 0).await;
    wait(4_000).await;
    assert_eq!(rig.backend.w4.count("file"), 0);
}

#[tokio::test(start_paused = true)]
async fn two_plays_of_one_file_share_one_fetch() {
    let rig = joined(NEW, 100).await;
    let release = rig.backend.w4.hold("file");
    rig.core.ingest(played("p1", "bob"));
    rig.core.ingest(played("p2", "carol"));
    wait(10).await;
    release.send(()).unwrap();
    wait(10).await;
    assert_eq!(rig.backend.w4.count("file"), 1);
    assert_eq!(calls(&rig, "event").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_deleted_sounds_file_is_dropped() {
    let rig = joined(NEW, 100).await;
    wait(3_000).await;
    assert_eq!(rig.backend.w4.count("file"), 2);
    rig.core.ingest(event(
        "soundboardSoundDeleted",
        json!({ "communityId": COMMUNITY, "soundId": S1 }),
    ));
    // A play of it already on its way reads the file again.
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    assert_eq!(rig.backend.w4.count("file"), 3);
}

#[tokio::test(start_paused = true)]
async fn a_timer_from_the_last_session_leaves_the_next_ones_sound_alone() {
    let mut rig = joined(NEW, 100).await;
    rig.core.ingest(played("p1", "bob"));
    wait(3_000).await;
    rig.core.sign_out().await.unwrap();
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    wait(100).await;
    rig.core.ingest(played("p2", "bob"));
    // Past the end of the first session's sound, within its own.
    wait(2_500).await;
    assert_eq!(badges(&rig), ["bob p2"]);
    rig.core.ingest(event(
        "soundboardSoundStopped",
        json!({ "playId": "p2", "channelId": VOICE, "userId": "bob" }),
    ));
    wait(10).await;
    assert!(calls(&rig, "event stop").contains(&"event stop p2".to_owned()));
}

fn not_in_call() -> BackendError {
    BackendError {
        status: 409,
        code: ErrorCode::SoundboardNotInCall,
        message: "You are not in this call".into(),
        retryable: false,
        retry_after_ms: None,
    }
}

/// The POSTs and presence refreshes, in order.
fn presses(rig: &Rig) -> Vec<String> {
    rig.backend
        .w4
        .calls()
        .iter()
        .filter_map(|call| {
            if call.starts_with("play_sound") {
                Some("post".to_owned())
            } else {
                call.starts_with("presence refresh")
                    .then(|| "refresh".to_owned())
            }
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_lapsed_presence_is_refreshed_and_the_press_sent_once_more() {
    let rig = joined(NEW, 100).await;
    answer_play(&rig, "event");
    rig.backend.w4.fail_next("play_sound", not_in_call());
    rig.core.play_sound(S1.into()).await.unwrap();
    wait(10).await;
    assert_eq!(presses(&rig), ["post", "refresh", "post"]);
    assert_eq!(calls(&rig, "event"), [format!("event {PLAY} {ME} f1 3")]);
    assert_eq!(rig.core.soundboard(COMMUNITY.into()).error, None);
}

#[tokio::test(start_paused = true)]
async fn a_second_not_in_call_is_shown_and_not_tried_again() {
    let rig = joined(NEW, 100).await;
    rig.backend
        .w4
        .always_errors
        .lock()
        .unwrap()
        .insert("play_sound", not_in_call());
    assert!(rig.core.play_sound(S1.into()).await.is_err());
    wait(10).await;
    assert_eq!(presses(&rig), ["post", "refresh", "post"]);
    assert!(rig.core.soundboard(COMMUNITY.into()).error.is_some());
    assert!(calls(&rig, "event").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_not_in_call_is_not_retried_after_the_call_or_the_press_is_gone() {
    // Held at the POST or at the refresh, then left, signed out or stopped.
    for (held, ending, want) in [
        ("play_sound", "leave", &["post"][..]),
        ("refresh_presence", "leave", &["post", "refresh"][..]),
        ("refresh_presence", "sign out", &["post", "refresh"][..]),
        ("refresh_presence", "stop", &["post", "refresh"][..]),
    ] {
        let rig = joined(NEW, 100).await;
        answer_play(&rig, "event");
        rig.backend.w4.fail_next("play_sound", not_in_call());
        let release = rig.backend.w4.hold(held);
        let core = rig.core.clone();
        let press = tokio::spawn(async move { core.play_sound(S1.into()).await });
        wait(10).await;
        match ending {
            "leave" => rig.core.leave_voice().await.unwrap(),
            "sign out" => rig.core.sign_out().await.unwrap(),
            _ => rig.core.stop_sound(),
        }
        release.send(()).unwrap();
        press.await.unwrap().unwrap();
        wait(10).await;
        assert_eq!(presses(&rig), want, "{held} {ending}");
        assert!(calls(&rig, "event").is_empty(), "{held} {ending}");
        assert_eq!(rig.core.soundboard(COMMUNITY.into()).error, None);
    }
}

#[tokio::test(start_paused = true)]
async fn an_older_overlapping_joins_answer_is_ignored() {
    let rig = joined(NEW, 100).await;
    rig.core.leave_voice().await.unwrap();
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.token_gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let older = tokio::spawn(async move { core.join_voice(VOICE.into()).await });
    wait(10).await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    wait(10).await;
    // The older one's answer now says the server has no events.
    rig.backend.sound_events.store(false, Ordering::SeqCst);
    release.send(()).unwrap();
    let _ = older.await.unwrap();
    wait(10).await;
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3"]);
}

#[tokio::test(start_paused = true)]
async fn a_new_token_changes_whether_the_calls_sounds_are_events() {
    let rig = joined(NEW, 100).await;
    // Rolled back under the call.
    rig.backend.sound_events.store(false, Ordering::SeqCst);
    rig.core.voice_token().await.unwrap();
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    assert!(badges(&rig).is_empty());
    // And upgraded again.
    rig.backend.sound_events.store(true, Ordering::SeqCst);
    rig.core.voice_token().await.unwrap();
    rig.core.ingest(played("p2", "bob"));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p2 bob f1 3"]);
}

fn entrance_from(play: &str, user: &str) -> semaphore_core::realtime::RealtimeEvent {
    let mut payload = played_json(play, user, S1, "event");
    payload["entrance"] = json!(true);
    event("soundboardSoundPlayed", payload)
}

fn blocked_user(id: &str) -> Value {
    json!({ "id": id, "username": id, "role": "USER", "displayName": null })
}

async fn wait_connect(rig: &Rig) {
    for _ in 0..10_000 {
        if calls(rig, "connect")
            .iter()
            .any(|call| call.starts_with("connect "))
        {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the call didn't connect");
}

async fn ready_to_join() -> Rig {
    let mut rig = prepared(NEW).signed_in().await;
    rig.core.set_soundboard_volume(100);
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    let core = rig.core.clone();
    tokio::spawn(async move { core.drive().await });
    rig
}

#[tokio::test(start_paused = true)]
async fn my_own_entrance_plays_and_stays_stoppable_while_my_press_event_is_ignored() {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(entrance_from("p1", ME));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), [format!("event p1 {ME} f1 3")]);
    assert_eq!(badges(&rig), [format!("{ME} p1")]);
    assert_eq!(
        rig.core.soundboard(COMMUNITY.into()).playing.as_deref(),
        Some(S1)
    );
    // A non-entrance event for me is still ignored: my press plays from the POST's answer.
    rig.core.ingest(played("p2", ME));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), [format!("event p1 {ME} f1 3")]);
    assert_eq!(badges(&rig), [format!("{ME} p1")]);
}

#[tokio::test(start_paused = true)]
async fn the_same_entrance_delivered_twice_plays_once() {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3"]);
    assert_eq!(badges(&rig), ["bob p1"]);
}

#[tokio::test(start_paused = true)]
async fn the_switch_off_shows_the_badge_and_fetches_nothing_even_for_me() {
    let rig = joined(NEW, 100).await;
    rig.core.set_entrance_sounds_on(false);
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    assert_eq!(badges(&rig), ["bob p1"]);
    assert!(calls(&rig, "event").is_empty());
    assert_eq!(rig.backend.w4.count("file"), 0);

    let rig = joined(NEW, 100).await;
    rig.core.set_entrance_sounds_on(false);
    rig.core.ingest(entrance_from("p2", ME));
    wait(10).await;
    assert_eq!(badges(&rig), [format!("{ME} p2")]);
    assert!(calls(&rig, "event").is_empty());
    assert_eq!(rig.backend.w4.count("file"), 0);
    assert_eq!(
        rig.core.soundboard(COMMUNITY.into()).playing.as_deref(),
        Some(S1)
    );
}

#[tokio::test(start_paused = true)]
async fn entrance_volume_zero_and_a_muted_person_show_the_badge_and_fetch_nothing() {
    let rig = joined(NEW, 0).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    assert_eq!(badges(&rig), ["bob p1"]);
    assert!(calls(&rig, "event").is_empty());
    assert_eq!(rig.backend.w4.count("file"), 0);

    rig.core.set_soundboard_volume(100);
    rig.core.set_soundboard_muted("carol".into(), true);
    rig.core.ingest(entrance_from("p2", "carol"));
    wait(10).await;
    assert!(badges(&rig).contains(&"carol p2".to_owned()));
    assert!(calls(&rig, "event").is_empty());
    assert_eq!(rig.backend.w4.count("file"), 0);
}

#[tokio::test(start_paused = true)]
async fn while_deafened_sounds_reach_the_engine_which_keeps_them_silent() {
    let rig = joined(NEW, 100).await;
    rig.core.set_deafened(true).await.unwrap();
    rig.core.ingest(played("p1", "bob"));
    rig.core.ingest(entrance_from("p2", "carol"));
    wait(10).await;
    rig.core.set_deafened(false).await.unwrap();
    wait(10).await;
    let mut got = calls(&rig, "event");
    got.sort();
    assert_eq!(got, ["event p1 bob f1 3", "event p2 carol f1 3"]);
}

#[tokio::test(start_paused = true)]
async fn a_blocked_persons_entrance_has_no_badge_but_a_pressed_sound_stays() {
    let rig = joined_after(NEW, 100, |rig| {
        rig.backend
            .w2
            .answer("blocked", json!([blocked_user("bob")]));
    })
    .await;
    // The list is asked for when the join starts.
    assert!(rig.backend.w2.count("friends") > 0);
    for _ in 0..10_000 {
        if rig.core.friends().state == LoadState::Ready {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(rig.core.friends().state, LoadState::Ready);
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    assert!(badges(&rig).is_empty());
    assert!(calls(&rig, "event").is_empty());
    assert_eq!(rig.backend.w4.count("file"), 0);

    // Pressed sounds of a blocked person are unchanged.
    rig.core.ingest(played("p2", "bob"));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p2 bob f1 3"]);
    assert_eq!(badges(&rig), ["bob p2"]);
}

#[tokio::test(start_paused = true)]
async fn a_sound_without_the_entrance_field_is_unchanged() {
    let rig = joined(NEW, 100).await;
    rig.core.set_entrance_sounds_on(false);
    rig.core.ingest(played("p1", "bob"));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3"]);
    assert_eq!(badges(&rig), ["bob p1"]);
}

#[tokio::test(start_paused = true)]
async fn a_second_servers_core_plays_nothing() {
    let rig = Rig::with_media();
    let rig = rig.signed_in().await;
    rig.core.set_soundboard_volume(100);
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    assert!(badges(&rig).is_empty());
    assert!(calls(&rig, "event").is_empty());
    assert_eq!(rig.backend.w4.count("file"), 0);
}

#[tokio::test(start_paused = true)]
async fn an_entrance_after_the_call_is_set_plays_directly() {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3"]);
    assert_eq!(badges(&rig), ["bob p1"]);
}

#[tokio::test(start_paused = true)]
async fn an_entrance_during_the_join_plays_once_the_call_is_set() {
    let rig = ready_to_join().await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.join_gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.join_voice(VOICE.into()).await });
    wait_connect(&rig).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    rig.core.ingest(entrance_from("p1", "bob"));
    rig.core.ingest(played("p2", "carol"));
    let mut elsewhere = played_json("p3", "carol", S1, "event");
    elsewhere["entrance"] = json!(true);
    elsewhere["channelId"] = json!("elsewhere");
    rig.core.ingest(event("soundboardSoundPlayed", elsewhere));
    wait(10).await;
    assert!(calls(&rig, "event").is_empty(), "not in the call yet");
    assert!(badges(&rig).is_empty());
    release.send(()).unwrap();
    join.await.unwrap().unwrap();
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3"]);
    assert_eq!(badges(&rig), ["bob p1"]);
}

#[tokio::test(start_paused = true)]
async fn an_entrance_older_than_eight_seconds_is_dropped_when_the_join_ends() {
    for (advance, plays) in [(8_000_u64, true), (8_001_u64, false)] {
        let rig = ready_to_join().await;
        let (release, gate) = tokio::sync::oneshot::channel();
        *rig.backend.join_gate.lock().unwrap() = Some(gate);
        let core = rig.core.clone();
        let join = tokio::spawn(async move { core.join_voice(VOICE.into()).await });
        wait_connect(&rig).await;
        rig.core.ingest(entrance_from("p1", "bob"));
        wait(10).await;
        rig.clock.advance(advance);
        release.send(()).unwrap();
        join.await.unwrap().unwrap();
        wait(10).await;
        if plays {
            assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3"], "{advance}");
            assert_eq!(badges(&rig), ["bob p1"], "{advance}");
        } else {
            assert!(calls(&rig, "event").is_empty(), "{advance}");
            assert!(badges(&rig).is_empty(), "{advance}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_entrance_is_dropped_when_the_join_fails() {
    let rig = ready_to_join().await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.media.hold_connect.lock().unwrap() = Some(gate);
    *rig.media.connect_fails.lock().unwrap() = true;
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.join_voice(VOICE.into()).await });
    wait_connect(&rig).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    release.send(()).unwrap();
    assert!(join.await.unwrap().is_err());
    wait(10).await;
    assert!(calls(&rig, "event").is_empty());
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_entrance_is_dropped_when_the_joiner_leaves_or_the_sender_leaves() {
    for sender_leaves in [false, true] {
        let rig = ready_to_join().await;
        let (release, gate) = tokio::sync::oneshot::channel();
        *rig.backend.join_gate.lock().unwrap() = Some(gate);
        let core = rig.core.clone();
        let join = tokio::spawn(async move { core.join_voice(VOICE.into()).await });
        wait_connect(&rig).await;
        rig.core.ingest(entrance_from("p1", "bob"));
        wait(10).await;
        if sender_leaves {
            rig.core
                .ingest(presence_event("voiceChannelUserLeft", "bob", false));
        } else {
            rig.core.leave_voice().await.unwrap();
        }
        wait(10).await;
        release.send(()).unwrap();
        let _ = join.await.unwrap();
        wait(10).await;
        assert!(calls(&rig, "event").is_empty(), "sender={sender_leaves}");
        assert!(badges(&rig).is_empty(), "sender={sender_leaves}");
    }
}

/// Deleted while it plays, my sound is still playing for everyone: it stays stoppable.
#[tokio::test(start_paused = true)]
async fn my_deleted_sound_stays_stoppable() {
    let rig = joined(NEW, 100).await;
    answer_play(&rig, "event");
    rig.core.play_sound(S1.into()).await.unwrap();
    wait(10).await;
    // The list the server gives from now on lacks it.
    rig.backend
        .w4
        .answer("sounds", json!([sound_json(S2, "f2")]));
    rig.core.ingest(event(
        "soundboardSoundDeleted",
        json!({ "communityId": COMMUNITY, "soundId": S1 }),
    ));
    wait(10).await;
    let board = rig.core.soundboard(COMMUNITY.into());
    assert!(board.sounds.iter().all(|sound| sound.id != S1), "deleted");
    assert_eq!(board.playing.as_deref(), Some(S1));
}

/// A join of the voice channel that waits for `release`.
async fn joining(
    rig: &Rig,
) -> (
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<Result<(), semaphore_core::platform::CoreError>>,
) {
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.join_gate.lock().unwrap() = Some(gate);
    let connects = calls(rig, "connect ").len();
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.join_voice(VOICE.into()).await });
    for _ in 0..10_000 {
        if calls(rig, "connect ").len() > connects {
            return (release, join);
        }
        tokio::task::yield_now().await;
    }
    panic!("the call didn't connect");
}

/// A call that's up, into which `entrance` arrived during the join.
async fn held_entrance(volume: u32, user: &str, configure: impl FnOnce(&Rig)) -> Rig {
    let rig = ready_to_join().await;
    rig.core.set_soundboard_volume(volume);
    configure(&rig);
    let (release, join) = joining(&rig).await;
    rig.core.ingest(entrance_from("p1", user));
    wait(10).await;
    release.send(()).unwrap();
    join.await.unwrap().unwrap();
    wait(10).await;
    rig
}

fn server_stopped(play: &str, user: &str) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "soundboardSoundStopped",
        json!({ "channelId": VOICE, "playId": play, "userId": user }),
    )
}

fn long_sound(rig: &Rig) {
    *rig.media.sound_ms.lock().unwrap() = Some(20_000);
}

#[tokio::test(start_paused = true)]
async fn the_server_stop_ends_an_entrance_heard_at_once() {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    rig.core.ingest(server_stopped("p1", "bob"));
    wait(10).await;
    assert!(badges(&rig).is_empty());
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
}

#[tokio::test(start_paused = true)]
async fn a_held_entrance_ignores_the_server_stop_and_is_cut_after_six_seconds() {
    // Stopped by the server while still held.
    let rig = ready_to_join().await;
    long_sound(&rig);
    let (release, join) = joining(&rig).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    rig.core.ingest(server_stopped("p1", "bob"));
    wait(10).await;
    release.send(()).unwrap();
    join.await.unwrap().unwrap();
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3"]);
    // And stopped by the server while it plays.
    rig.core.ingest(server_stopped("p1", "bob"));
    wait(5_900).await;
    assert!(calls(&rig, "event stop").is_empty());
    assert_eq!(badges(&rig), ["bob p1"]);
    wait(100).await;
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn my_stop_still_stops_my_held_entrance() {
    let rig = held_entrance(100, ME, long_sound).await;
    assert_eq!(calls(&rig, "event"), [format!("event p1 {ME} f1 3")]);
    rig.core.stop_sound();
    wait(10).await;
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn my_entrance_that_is_not_heard_here_keeps_its_badge_at_most_six_seconds() {
    // Held, so the server's stop doesn't end it.
    for switch_off in [false, true] {
        let rig = held_entrance(if switch_off { 100 } else { 0 }, ME, |rig| {
            rig.core.set_entrance_sounds_on(!switch_off);
        })
        .await;
        assert_eq!(badges(&rig), [format!("{ME} p1")]);
        rig.core.ingest(server_stopped("p1", ME));
        wait(6_100).await;
        assert!(badges(&rig).is_empty(), "switch_off={switch_off}");
        assert_eq!(rig.core.soundboard(COMMUNITY.into()).playing, None);
    }
}

#[tokio::test(start_paused = true)]
async fn switching_entrances_off_silences_the_one_playing_and_keeps_its_badge() {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    rig.core.ingest(played("p2", "carol"));
    wait(10).await;
    rig.core.set_entrance_sounds_on(false);
    wait(10).await;
    // The pressed sound goes on.
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
    assert_eq!(badges(&rig), ["bob p1", "carol p2"]);
    // As long as the sound is: 5 s.
    wait(4_900).await;
    assert!(badges(&rig).contains(&"bob p1".to_owned()));
    wait(100).await;
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn switching_entrances_off_stops_one_still_on_its_way() {
    // While its file is read.
    let rig = joined(NEW, 100).await;
    let (release, gate) = tokio::sync::oneshot::channel();
    rig.backend.w4.gates.lock().unwrap().insert("file", gate);
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    rig.core.set_entrance_sounds_on(false);
    release.send(()).unwrap();
    wait(10).await;
    assert!(calls(&rig, "event").is_empty());

    // While the engine starts it.
    let rig = joined(NEW, 100).await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.media.hold_sound.lock().unwrap() = Some(gate);
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    rig.core.set_entrance_sounds_on(false);
    release.send(()).unwrap();
    wait(10).await;
    assert_eq!(calls(&rig, "event"), ["event p1 bob f1 3", "event stop p1"]);
    assert_eq!(badges(&rig), ["bob p1"]);
    wait(5_100).await;
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_held_entrance_of_a_blocked_person_is_known_to_be_theirs() {
    let rig = ready_to_join().await;
    rig.backend
        .w2
        .answer("blocked", json!([blocked_user("bob")]));
    let (release, join) = joining(&rig).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    release.send(()).unwrap();
    join.await.unwrap().unwrap();
    wait(10).await;
    assert!(calls(&rig, "event").is_empty());
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_block_missed_in_a_gap_is_read_at_the_next_join() {
    let rig = joined(NEW, 100).await;
    rig.core.leave_voice().await.unwrap();
    wait(10).await;
    rig.backend
        .w2
        .answer("blocked", json!([blocked_user("bob")]));
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    wait(100).await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    wait(100).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    assert!(
        calls(&rig, "event").is_empty(),
        "{:?}",
        calls(&rig, "event")
    );
}

#[tokio::test(start_paused = true)]
async fn a_reconnect_during_a_call_reads_the_block_list() {
    let rig = joined(NEW, 100).await;
    rig.backend
        .w2
        .answer("blocked", json!([blocked_user("bob")]));
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    wait(100).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    assert!(
        calls(&rig, "event").is_empty(),
        "{:?}",
        calls(&rig, "event")
    );
}

#[tokio::test(start_paused = true)]
async fn blocking_someone_takes_their_playing_entrance_away() {
    let rig = joined(NEW, 100).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    rig.backend
        .w2
        .answer("blocked", json!([blocked_user("bob")]));
    rig.core.invalidate(&semaphore_core::cache::keys::op(
        semaphore_core::cache::keys::FRIENDS,
    ));
    wait(100).await;
    assert_eq!(calls(&rig, "event stop"), ["event stop p1"]);
    assert!(badges(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_held_entrance_does_not_come_back_with_the_next_join() {
    // The join failed.
    let rig = ready_to_join().await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.media.hold_connect.lock().unwrap() = Some(gate);
    *rig.media.connect_fails.lock().unwrap() = true;
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.join_voice(VOICE.into()).await });
    wait_connect(&rig).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    release.send(()).unwrap();
    assert!(join.await.unwrap().is_err());
    wait(10).await;
    *rig.media.connect_fails.lock().unwrap() = false;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    wait(10).await;
    assert!(calls(&rig, "event").is_empty(), "failed");

    // I left.
    let rig = ready_to_join().await;
    let (release, join) = joining(&rig).await;
    rig.core.ingest(entrance_from("p1", "bob"));
    wait(10).await;
    rig.core.leave_voice().await.unwrap();
    release.send(()).unwrap();
    let _ = join.await.unwrap();
    wait(10).await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    wait(10).await;
    assert!(calls(&rig, "event").is_empty(), "left");
}

#[tokio::test(start_paused = true)]
async fn a_server_mute_or_timeout_drops_a_held_entrance() {
    for timeout in [false, true] {
        let rig = ready_to_join().await;
        let (release, join) = joining(&rig).await;
        rig.core.ingest(entrance_from("p1", "bob"));
        if timeout {
            rig.core.ingest(event(
                "userTimedOut",
                json!({
                    "communityId": COMMUNITY, "userId": "bob", "durationSeconds": 60,
                    "expiresAt": "2026-09-22T19:00:00Z",
                }),
            ));
        } else {
            // Lifted again before the call is up: the mute alone dropped it.
            for muted in [true, false] {
                rig.core
                    .ingest(presence_event("voiceChannelUserUpdated", "bob", muted));
            }
        }
        wait(10).await;
        release.send(()).unwrap();
        join.await.unwrap().unwrap();
        wait(10).await;
        assert!(calls(&rig, "event").is_empty(), "timeout={timeout}");
        assert!(badges(&rig).is_empty(), "timeout={timeout}");
    }
}

//! The pure half (state mapping, scrubber maths, time, keys, sizes), the session (opening,
//! commands, stale events), then both views in a window driven by the fake.

use super::fake::{Call, FakeOpener, Script};
use super::fullscreen::{self, LateWindow};
use super::model::*;
use super::session::{Playback, SPINNER_AFTER};
use super::{AudioPlayer, PlayerViewEvent, VideoPlayer};
use crate::dms::rig::{Rig, rig};
use crate::voice::VideoFrames;
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use semaphore_core::player::{AttachmentSource, PlaybackState, PlayerError, PlayerEvent};
use semaphore_core::servers::ServerId;
use std::time::Duration;

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn source(kind: &str) -> AttachmentSource {
    AttachmentSource {
        file_id: format!("f-{kind}"),
        filename: format!("clip.{kind}"),
        mime_type: format!("{kind}/x"),
        size: 2048,
        has_thumbnail: false,
    }
}

// ---- Time, maths, keys, sizes. ----

#[test]
fn times_read_m_ss_under_an_hour_and_h_mm_ss_from_one() {
    assert_eq!(format_time(Duration::ZERO), "0:00");
    assert_eq!(format_time(Duration::from_millis(5_999)), "0:05");
    assert_eq!(format_time(secs(65)), "1:05");
    assert_eq!(format_time(secs(59 * 60 + 59)), "59:59");
    assert_eq!(format_time(secs(3600)), "1:00:00");
    assert_eq!(format_time(secs(3723)), "1:02:03");
    assert_eq!(format_time(secs(36_000 + 61)), "10:01:01");
}

#[test]
fn the_time_label_pairs_position_and_duration_in_one_form() {
    assert_eq!(time_label(secs(42), Some(secs(125))), "0:42 / 2:05");
    assert_eq!(
        time_label(secs(605), Some(secs(4210))),
        "0:10:05 / 1:10:10",
        "both long once the file is"
    );
    assert_eq!(
        time_label(secs(200), Some(secs(125))),
        "2:05 / 2:05",
        "clamped"
    );
    assert_eq!(time_label(secs(3), None), "0:03", "no duration yet");
}

#[test]
fn scrubber_positions_map_to_times_and_clamp() {
    assert_eq!(fraction_at(150., 100., 200.), 0.25);
    assert_eq!(fraction_at(50., 100., 200.), 0.0, "left of the track");
    assert_eq!(fraction_at(400., 100., 200.), 1.0, "right of it");
    assert_eq!(fraction_at(150., 100., 0.), 0.0, "no width yet");
    assert_eq!(time_at(0.25, secs(120)), secs(30));
    assert_eq!(time_at(1.5, secs(120)), secs(120));
    assert_eq!(time_at(-1., secs(120)), Duration::ZERO);
    // The hover time is the same mapping: the pointer at 3/4 of a 2:05 track.
    let hover = time_at(fraction_at(250., 100., 200.), secs(125));
    assert_eq!(format_time(hover), "1:33");
    assert_eq!(played_fraction(secs(30), Some(secs(120))), 0.25);
    assert_eq!(played_fraction(secs(300), Some(secs(120))), 1.0);
    assert_eq!(played_fraction(secs(30), None), 0.0);
    assert_eq!(played_fraction(secs(30), Some(Duration::ZERO)), 0.0);
}

#[test]
fn seeking_by_keys_stays_inside_the_file() {
    assert_eq!(seek_by(secs(10), true, SEEK_STEP, Some(secs(60))), secs(15));
    assert_eq!(seek_by(secs(58), true, SEEK_STEP, Some(secs(60))), secs(60));
    assert_eq!(
        seek_by(secs(3), false, SEEK_STEP, Some(secs(60))),
        Duration::ZERO
    );
    assert_eq!(seek_by(secs(3), true, SEEK_STEP, None), secs(8));
    assert_eq!(step_volume(1.0, true), 1.0);
    assert_eq!(step_volume(1.0, false), 0.9);
    let mut volume = 1.0;
    for _ in 0..10 {
        volume = step_volume(volume, false);
    }
    assert_eq!(volume, 0.0, "ten steps down reach silence exactly");
    assert_eq!(step_volume(0.0, false), 0.0);
}

#[test]
fn keys_map_to_commands_and_only_video_expands() {
    assert_eq!(key_command("space", true), Some(KeyCommand::Toggle));
    assert_eq!(
        key_command("left", false),
        Some(KeyCommand::Seek { forward: false })
    );
    assert_eq!(
        key_command("right", true),
        Some(KeyCommand::Seek { forward: true })
    );
    assert_eq!(
        key_command("up", true),
        Some(KeyCommand::Volume { up: true })
    );
    assert_eq!(
        key_command("down", false),
        Some(KeyCommand::Volume { up: false })
    );
    assert_eq!(key_command("m", false), Some(KeyCommand::Mute));
    assert_eq!(key_command("f", true), Some(KeyCommand::Expand));
    assert_eq!(key_command("escape", true), Some(KeyCommand::Collapse));
    assert_eq!(key_command("f", false), None);
    assert_eq!(key_command("escape", false), None);
    assert_eq!(key_command("a", true), None);
}

#[test]
fn every_state_maps_to_what_the_video_player_shows() {
    use Center::*;
    let shown = |phase: Phase, frame: bool, awake: bool| video_shown(&phase, frame, awake, false);
    assert_eq!(
        shown(Phase::Idle, false, true),
        Shown {
            picture: Picture::Poster,
            center: BigPlay,
            controls: false
        }
    );
    assert_eq!(shown(Phase::Loading, false, true).center, Spinner);
    assert_eq!(shown(Phase::Loading, false, true).picture, Picture::Poster);
    assert_eq!(
        shown(Phase::Loading, true, true).picture,
        Picture::Surface,
        "the first decoded frame replaces the poster"
    );
    assert_eq!(
        shown(Phase::Playing, true, true),
        Shown {
            picture: Picture::Surface,
            center: Nothing,
            controls: true
        }
    );
    assert!(
        !shown(Phase::Playing, true, false).controls,
        "asleep hides them"
    );
    assert!(
        shown(Phase::Paused, true, false).controls,
        "paused never hides"
    );
    assert_eq!(shown(Phase::Buffering, true, false).center, Spinner);
    assert!(shown(Phase::Buffering, true, false).controls);
    assert_eq!(shown(Phase::Ended, true, false).center, Replay);
    let unsupported = shown(Phase::Failed(PlayerError::Unsupported), true, true);
    assert_eq!(unsupported.center, Failed(Failure::Unsupported));
    assert_eq!(unsupported.picture, Picture::Poster);
    assert!(!unsupported.controls);
    assert_eq!(
        shown(Phase::Failed(PlayerError::Corrupt), false, true).center,
        Failed(Failure::Unsupported)
    );
    assert_eq!(
        shown(Phase::Failed(PlayerError::Network), false, true).center,
        Failed(Failure::Retryable)
    );
    assert_eq!(
        shown(Phase::Failed(PlayerError::AudioDevice), false, true).center,
        Failed(Failure::Retryable)
    );
}

#[test]
fn every_state_maps_to_the_audio_rows_button() {
    assert_eq!(audio_shown(&Phase::Idle), (MainButton::Play, None));
    assert_eq!(audio_shown(&Phase::Loading), (MainButton::Spinner, None));
    assert_eq!(audio_shown(&Phase::Playing), (MainButton::Pause, None));
    assert_eq!(audio_shown(&Phase::Buffering), (MainButton::Pause, None));
    assert_eq!(audio_shown(&Phase::Paused), (MainButton::Play, None));
    assert_eq!(audio_shown(&Phase::Ended), (MainButton::Replay, None));
    assert_eq!(
        audio_shown(&Phase::Failed(PlayerError::Unsupported)).1,
        Some(Failure::Unsupported)
    );
    assert_eq!(
        audio_shown(&Phase::Failed(PlayerError::Network)).1,
        Some(Failure::Retryable)
    );
}

#[test]
fn a_video_box_keeps_the_frame_inside_the_webs_limits() {
    assert_eq!(video_box(Some(1920), Some(1080)), (480., 270.));
    assert_eq!(
        video_box(Some(720), Some(1280)),
        (280., 400.),
        "tall: bars at the sides"
    );
    assert_eq!(
        video_box(Some(64), Some(64)),
        (400., 400.),
        "small: scaled up"
    );
    assert_eq!(video_box(Some(4000), Some(1000)), (480., 120.));
    assert_eq!(video_box(None, Some(1080)), VIDEO_DEFAULT);
    assert_eq!(video_box(Some(0), Some(0)), VIDEO_DEFAULT);
}

#[test]
fn surface_keys() {
    let a = crate::kit::story_server();
    let b = ServerId::try_from("00000000000000b0".to_owned()).unwrap();
    assert_eq!(surface_key(&a, "abc"), "player:0000000000000000/abc");
    // The same file id on two servers is two surfaces.
    assert_ne!(surface_key(&a, "abc"), surface_key(&b, "abc"));
}

// ---- The session. ----

fn playback(script: Script) -> (Playback, FakeOpener) {
    let (opener, fake) = FakeOpener::rc(script);
    (Playback::new(source("video").into(), opener, None), fake)
}

#[test]
fn nothing_opens_until_play_and_events_update_the_state() {
    let (mut playback, fake) = playback(Script::video().at(secs(7), PlaybackState::Playing));
    assert_eq!(fake.calls(), []);
    playback.toggle();
    assert_eq!(fake.calls(), [Call::Open("f-video".into()), Call::Play]);
    assert_eq!(playback.phase, Phase::Loading, "until the events are taken");
    assert!(playback.drain());
    assert_eq!(playback.phase, Phase::Playing);
    assert_eq!(playback.position, secs(7));
    assert_eq!(playback.duration, Some(secs(125)));
    assert_eq!(playback.buffered, [0.0..0.35]);
    assert_eq!(playback.natural, Some((1280, 720)));
    fake.handle()
        .emit(PlayerEvent::Buffered(vec![0.0..0.5, 0.75..1.0]));
    fake.handle().emit(PlayerEvent::State(PlaybackState::Ended));
    playback.drain();
    assert_eq!(playback.buffered, [0.0..0.5, 0.75..1.0]);
    assert_eq!(playback.phase, Phase::Ended);
    assert_eq!(playback.position, secs(125), "the end is the duration");
    assert!(!playback.drain(), "nothing new");
}

#[test]
fn a_retry_ignores_the_failed_players_late_events() {
    let (mut playback, fake) = playback(Script::failing(PlayerError::Network));
    playback.toggle();
    playback.drain();
    assert_eq!(playback.phase, Phase::Failed(PlayerError::Network));
    let stale = fake.handle();
    fake.set_script(Script::video());
    playback.retry();
    playback.drain();
    assert_eq!(playback.phase, Phase::Playing);
    stale.emit(PlayerEvent::Position(secs(99)));
    stale.emit(PlayerEvent::State(PlaybackState::Failed(
        PlayerError::Network,
    )));
    assert!(!playback.drain());
    assert_eq!(playback.phase, Phase::Playing);
    assert_eq!(playback.position, Duration::ZERO);
}

#[test]
fn volume_and_mute_reach_the_player_and_survive_a_reopen() {
    let (mut playback, fake) = playback(Script::video());
    playback.set_volume(0.4);
    playback.toggle_mute();
    assert_eq!(fake.calls(), [], "no player yet: kept for the open");
    playback.toggle();
    assert_eq!(
        fake.calls(),
        [
            Call::Open("f-video".into()),
            Call::Volume(0.4),
            Call::Muted(true),
            Call::Play
        ]
    );
    fake.clear();
    playback.set_volume(0.6);
    assert_eq!(
        fake.calls(),
        [Call::Volume(0.6), Call::Muted(false)],
        "moving the volume unmutes"
    );
}

#[test]
fn seeks_clamp_to_the_file_and_wait_for_an_open_player() {
    let (mut playback, fake) = playback(Script::video().at(secs(122), PlaybackState::Paused));
    playback.seek(secs(10));
    assert_eq!(fake.calls(), [], "nothing to seek before opening");
    playback.toggle();
    playback.drain();
    fake.clear();
    playback.seek_by(true);
    assert_eq!(fake.calls(), [Call::Seek(secs(125))]);
    playback.seek(secs(500));
    assert_eq!(fake.calls()[1], Call::Seek(secs(125)));
}

#[test]
fn a_seek_while_the_file_opens_reaches_the_player() {
    let (mut playback, fake) = playback(Script::loading());
    playback.toggle();
    playback.drain();
    fake.clear();
    playback.seek(secs(30));
    assert_eq!(fake.calls(), [Call::Seek(secs(30))]);
    assert_eq!(playback.position, secs(30));
}

// ---- The video player in a window. ----

type VideoRig = Rig<VideoPlayer, PlayerViewEvent>;

fn video(cx: &mut TestAppContext, script: Script) -> (VideoRig, FakeOpener) {
    let (opener, fake) = FakeOpener::rc(script);
    let rig = rig(cx, 1000., move |window, cx| {
        let frames = VideoFrames::for_window(window);
        VideoPlayer::new(
            source("video"),
            (Some(1280), Some(720)),
            opener,
            crate::kit::story_server(),
            frames,
            cx,
        )
    });
    (rig, fake)
}

fn phase(rig: &VideoRig, cx: &mut TestAppContext) -> Phase {
    rig.with(cx, |view, _, cx| view.read(cx).phase().clone())
}

#[gpui_kit::test]
fn the_poster_plays_from_its_big_button_and_shows_the_first_frame(cx: &mut TestAppContext) {
    let (rig, fake) = video(
        cx,
        Script::video().at(Duration::ZERO, PlaybackState::Paused),
    );
    assert!(rig.has(cx, "player-poster"));
    assert!(rig.has(cx, "player-big-play"));
    assert!(!rig.has(cx, "player-controls"));
    assert_eq!(fake.calls(), []);
    rig.click(cx, "player-big-play");
    assert_eq!(fake.calls(), [Call::Open("f-video".into()), Call::Play]);
    assert_eq!(phase(&rig, cx), Phase::Paused);
    assert!(
        !rig.has(cx, "player-poster"),
        "the decoded frame is the poster now"
    );
    assert!(rig.has(cx, "player-controls"));
}

#[gpui_kit::test]
fn each_control_makes_its_call(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    assert_eq!(phase(&rig, cx), Phase::Playing);
    fake.clear();
    rig.click(cx, "player-play");
    assert_eq!(fake.calls(), [Call::Pause]);
    assert_eq!(phase(&rig, cx), Phase::Paused);
    rig.click(cx, "player-play");
    assert_eq!(fake.calls()[1], Call::Play);
    fake.clear();
    rig.click(cx, "player-mute");
    assert_eq!(fake.calls(), [Call::Muted(true)]);
    rig.click(cx, "player-mute");
    assert_eq!(fake.calls()[1], Call::Muted(false));
    fake.clear();
    // The middle of a 2:05 track.
    rig.click(cx, "player-scrubber");
    let seeks: Vec<_> = fake
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::Seek(_)))
        .collect();
    assert_eq!(seeks.len(), 1, "{:?}", fake.calls());
    let Call::Seek(to) = seeks[0] else {
        unreachable!()
    };
    assert!(
        to.abs_diff(Duration::from_millis(62_500)) < Duration::from_secs(1),
        "{to:?}"
    );
    rig.click(cx, "player-expand");
    assert!(rig.has(cx, "player-overlay"));
    assert_eq!(rig.events(), [PlayerViewEvent::Expanded(true)]);
    rig.click(cx, "player-expand");
    assert!(!rig.has(cx, "player-overlay"));
    assert_eq!(rig.events()[1], PlayerViewEvent::Expanded(false));
}

#[gpui_kit::test]
fn a_video_that_plays_can_be_saved_from_its_bar(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    assert!(rig.has(cx, "player-controls"));
    assert!(!rig.has(cx, "player-download"), "no failure panel");
    rig.with(cx, |_, window, _| {
        use gpui_kit::test::TestQueryExt as _;
        assert_eq!(
            window.find_by_label("Download").role(),
            Some(gpui_kit::Role::Button),
            "an icon button named Download"
        );
    });
    fake.clear();
    rig.click(cx, "player-save");
    assert_eq!(
        rig.events(),
        [PlayerViewEvent::Download {
            file_id: "f-video".into()
        }]
    );
    assert_eq!(fake.calls(), [], "playback is left alone");
}

#[test]
fn the_bar_drops_what_does_not_fit_and_keeps_play_and_full_screen_longest() {
    let all = bar_parts(VIDEO_MAX_WIDTH, 11);
    assert!(all.download && all.expand && all.mute && all.time && all.volume);
    // The narrowest video: the volume slider goes first, everything else stays.
    let narrow = bar_parts(VIDEO_MIN_WIDTH, 11);
    assert!(narrow.download && narrow.expand && narrow.mute && narrow.time);
    assert!(!narrow.volume && !narrow.speed);
    assert!(all.speed);
    // A longer time label (over an hour) is still shown at the narrowest.
    assert!(bar_parts(VIDEO_MIN_WIDTH, 17).time);
    // Smaller still: the time, Mute and Download go before Full screen.
    let tiny = bar_parts(110., 11);
    assert!(tiny.expand && !tiny.download && !tiny.mute && !tiny.time && !tiny.volume);
    let none = bar_parts(40., 11);
    assert!(!none.download && !none.expand);
}

#[gpui_kit::test]
fn the_narrowest_bar_keeps_download_and_drops_the_volume_slider(cx: &mut TestAppContext) {
    let (opener, _) = FakeOpener::rc(Script::video());
    let rig: VideoRig = rig(cx, 1000., move |window, cx| {
        let frames = VideoFrames::for_window(window);
        VideoPlayer::new(
            source("video"),
            (Some(720), Some(1280)),
            opener,
            crate::kit::story_server(),
            frames,
            cx,
        )
    });
    rig.click(cx, "player-big-play");
    assert!(rig.has(cx, "player-save"));
    assert!(rig.has(cx, "player-mute"));
    assert!(rig.has(cx, "player-expand"));
    assert!(!rig.has(cx, "player-volume"));
    rig.click(cx, "player-save");
    assert_eq!(
        rig.events(),
        [PlayerViewEvent::Download {
            file_id: "f-video".into()
        }]
    );
}

#[gpui_kit::test]
fn the_ended_state_replays_from_the_start(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::video().at(secs(125), PlaybackState::Ended));
    rig.click(cx, "player-big-play");
    assert_eq!(phase(&rig, cx), Phase::Ended);
    assert!(rig.has(cx, "player-replay"));
    fake.clear();
    rig.click(cx, "player-replay");
    assert_eq!(
        fake.calls(),
        [Call::Play],
        "the engine restarts an ended file on play"
    );
}

#[gpui_kit::test]
fn keys_drive_a_focused_player(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::video().at(secs(20), PlaybackState::Playing));
    rig.click(cx, "player-big-play");
    fake.clear();
    let press = |cx: &mut TestAppContext, keys: &str| {
        cx.simulate_keystrokes(rig.window, keys);
        cx.run_until_parked();
    };
    press(cx, "space");
    assert_eq!(fake.calls(), [Call::Pause]);
    press(cx, "space");
    assert_eq!(fake.calls()[1], Call::Play);
    fake.clear();
    press(cx, "right");
    press(cx, "left");
    press(cx, "left");
    assert_eq!(
        fake.calls(),
        [
            Call::Seek(secs(25)),
            Call::Seek(secs(20)),
            Call::Seek(secs(15))
        ]
    );
    fake.clear();
    press(cx, "down");
    press(cx, "down");
    press(cx, "up");
    assert_eq!(
        fake.calls(),
        [Call::Volume(0.9), Call::Volume(0.8), Call::Volume(0.9)]
    );
    fake.clear();
    press(cx, "m");
    assert_eq!(fake.calls(), [Call::Muted(true)]);
    press(cx, "f");
    assert!(rig.with(cx, |view, _, cx| view.read(cx).is_expanded()));
    press(cx, "escape");
    assert!(!rig.with(cx, |view, _, cx| view.read(cx).is_expanded()));
    assert_eq!(
        rig.events(),
        [
            PlayerViewEvent::Expanded(true),
            PlayerViewEvent::Expanded(false)
        ]
    );
}

#[gpui_kit::test]
fn controls_hide_after_three_still_seconds_while_playing(cx: &mut TestAppContext) {
    let (rig, _) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    let visible = |cx: &mut TestAppContext| rig.with(cx, |v, _, cx| v.read(cx).controls_visible());
    assert!(visible(cx));
    cx.executor()
        .advance_clock(HIDE_AFTER - Duration::from_millis(1));
    cx.run_until_parked();
    assert!(visible(cx), "not yet");
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert!(!visible(cx));
    assert!(!rig.has(cx, "player-controls"));

    // Moving the pointer brings them back and starts the count again.
    rig.with(cx, |view, _, cx| view.update(cx, |v, cx| v.wake(cx)));
    assert!(visible(cx));
    cx.executor().advance_clock(Duration::from_secs(2));
    rig.with(cx, |view, _, cx| view.update(cx, |v, cx| v.wake(cx)));
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(visible(cx), "the second move restarted the count");

    // Paused, they stay.
    rig.click(cx, "player-play");
    cx.executor().advance_clock(secs(10));
    cx.run_until_parked();
    assert!(visible(cx));
}

#[gpui_kit::test]
fn animation_frames_are_requested_only_while_video_plays(cx: &mut TestAppContext) {
    let (rig, _) = video(cx, Script::video());
    let animating = |cx: &mut TestAppContext| rig.with(cx, |v, _, cx| v.read(cx).animating());
    assert!(!animating(cx), "idle");
    rig.click(cx, "player-big-play");
    assert!(animating(cx), "playing");
    rig.click(cx, "player-play");
    assert!(!animating(cx), "paused");
}

#[gpui_kit::test]
fn an_unsupported_video_offers_download_and_open_externally(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::failing(PlayerError::Unsupported));
    rig.click(cx, "player-big-play");
    assert!(rig.has(cx, "player-unsupported"));
    assert!(!rig.has(cx, "player-retry"));
    rig.click(cx, "player-download");
    rig.click(cx, "player-open-external");
    assert_eq!(
        rig.events(),
        [
            PlayerViewEvent::Download {
                file_id: "f-video".into()
            },
            PlayerViewEvent::OpenExternally {
                file_id: "f-video".into()
            },
        ]
    );
    assert_eq!(fake.calls().len(), 2, "open and play, nothing after");
}

#[gpui_kit::test]
fn a_video_refused_for_partial_downloads_offers_the_whole_file_and_no_retry(
    cx: &mut TestAppContext,
) {
    let (rig, _) = video(cx, Script::failing(PlayerError::NoPartialDownloads));
    rig.click(cx, "player-big-play");
    assert!(rig.has(cx, "player-no-range"));
    assert!(!rig.has(cx, "player-retry"));
    rig.click(cx, "player-download");
    rig.click(cx, "player-open-external");
    assert_eq!(rig.events().len(), 2);
}

#[gpui_kit::test]
fn a_failed_video_retries_and_offers_download(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::failing(PlayerError::Network));
    rig.click(cx, "player-big-play");
    assert!(rig.has(cx, "player-error"));
    assert!(rig.has(cx, "player-download"));
    assert!(!rig.has(cx, "player-open-external"));
    fake.set_script(Script::video());
    rig.click(cx, "player-retry");
    assert_eq!(
        fake.calls(),
        [
            Call::Open("f-video".into()),
            Call::Play,
            Call::Open("f-video".into()),
            Call::Play
        ]
    );
    assert_eq!(phase(&rig, cx), Phase::Playing);
    assert!(!rig.has(cx, "player-error"));
}

#[gpui_kit::test]
fn events_between_commands_reach_the_view_through_its_inbox(cx: &mut TestAppContext) {
    // As the player's thread sends them: outside any command, so only the inbox's task takes
    // them. (GPUI's test scheduler refuses a wake from another thread; the app's doesn't.)
    let (rig, fake) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    let handle = fake.handle();
    handle.emit(PlayerEvent::Position(secs(61)));
    handle.emit(PlayerEvent::State(PlaybackState::Buffering));
    cx.run_until_parked();
    assert_eq!(phase(&rig, cx), Phase::Buffering);
    assert!(rig.has(cx, "player-spinner"));
    let position = rig.with(cx, |v, _, cx| v.read(cx).playback_state().position);
    assert_eq!(position, secs(61));
}

#[gpui_kit::test]
fn an_opened_video_spins_until_its_first_frame(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::video().no_frame());
    rig.click(cx, "player-big-play");
    assert_eq!(phase(&rig, cx), Phase::Playing);
    assert!(
        rig.has(cx, "player-spinner"),
        "no delay with nothing to show"
    );
    let handle = fake.handle();
    handle.frame([1, 2, 3]);
    handle.emit(PlayerEvent::Seeking(false));
    cx.run_until_parked();
    assert!(!rig.has(cx, "player-spinner"));
}

#[gpui_kit::test]
fn a_seek_spins_over_the_old_frame_only_when_it_is_slow(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::video().at(secs(42), PlaybackState::Paused));
    rig.click(cx, "player-big-play");
    let handle = fake.handle();
    // A fast one: over before the delay, never drawn.
    handle.emit(PlayerEvent::Seeking(true));
    cx.run_until_parked();
    cx.executor().advance_clock(SPINNER_AFTER / 2);
    cx.run_until_parked();
    assert!(!rig.has(cx, "player-spinner"));
    handle.emit(PlayerEvent::Seeking(false));
    cx.run_until_parked();
    cx.executor().advance_clock(SPINNER_AFTER);
    cx.run_until_parked();
    assert!(!rig.has(cx, "player-spinner"));
    // A slow one.
    handle.emit(PlayerEvent::Seeking(true));
    cx.run_until_parked();
    cx.executor().advance_clock(SPINNER_AFTER);
    cx.run_until_parked();
    assert!(rig.has(cx, "player-spinner"));
    assert!(rig.has(cx, "player-controls"), "the bar stays usable");
    handle.emit(PlayerEvent::Seeking(false));
    cx.run_until_parked();
    assert!(!rig.has(cx, "player-spinner"));
}

// ---- The audio row. ----

type AudioRig = Rig<AudioPlayer, PlayerViewEvent>;

fn audio(cx: &mut TestAppContext, script: Script) -> (AudioRig, FakeOpener) {
    let (opener, fake) = FakeOpener::rc(script);
    let rig = rig(cx, 1000., move |_, cx| {
        AudioPlayer::new(source("audio"), opener, cx)
    });
    (rig, fake)
}

#[gpui_kit::test]
fn the_audio_row_plays_pauses_mutes_and_downloads(cx: &mut TestAppContext) {
    let (rig, fake) = audio(cx, Script::audio());
    assert!(rig.has(cx, "player-file-name"));
    rig.click(cx, "player-play");
    assert_eq!(fake.calls(), [Call::Open("f-audio".into()), Call::Play]);
    let phase = |cx: &mut TestAppContext| rig.with(cx, |v, _, cx| v.read(cx).phase().clone());
    assert_eq!(phase(cx), Phase::Playing);
    fake.clear();
    rig.click(cx, "player-play");
    rig.click(cx, "player-mute");
    assert_eq!(fake.calls(), [Call::Pause, Call::Muted(true)]);
    rig.click(cx, "player-download");
    assert_eq!(
        rig.events(),
        [PlayerViewEvent::Download {
            file_id: "f-audio".into()
        }]
    );
    fake.clear();
    cx.simulate_keystrokes(rig.window, "space right up");
    cx.run_until_parked();
    assert_eq!(
        fake.calls(),
        [
            Call::Play,
            Call::Seek(secs(5)),
            Call::Volume(1.0),
            Call::Muted(false)
        ]
    );
    cx.simulate_keystrokes(rig.window, "f");
    cx.run_until_parked();
    assert_eq!(rig.events().len(), 1, "audio has no expanded view");
}

#[gpui_kit::test]
fn a_failed_audio_row_offers_retry_and_an_unsupported_one_opens_externally(
    cx: &mut TestAppContext,
) {
    let (rig, fake) = audio(cx, Script::failing(PlayerError::Network));
    rig.click(cx, "player-play");
    assert!(rig.has(cx, "player-error"));
    assert!(rig.has(cx, "player-download"));
    fake.set_script(Script::audio());
    rig.click(cx, "player-retry");
    assert_eq!(fake.calls().len(), 4);
    assert!(!rig.has(cx, "player-error"));

    let (rig, _) = audio(cx, Script::failing(PlayerError::Unsupported));
    rig.click(cx, "player-play");
    assert!(rig.has(cx, "player-unsupported"));
    assert!(!rig.has(cx, "player-retry"));
    rig.click(cx, "player-open-external");
    rig.click(cx, "player-download");
    assert_eq!(
        rig.events(),
        [
            PlayerViewEvent::OpenExternally {
                file_id: "f-audio".into()
            },
            PlayerViewEvent::Download {
                file_id: "f-audio".into()
            },
        ]
    );
}

#[gpui_kit::test]
fn an_audio_row_refused_for_partial_downloads_offers_the_whole_file_and_no_retry(
    cx: &mut TestAppContext,
) {
    let (rig, _) = audio(cx, Script::failing(PlayerError::NoPartialDownloads));
    rig.click(cx, "player-play");
    assert!(rig.has(cx, "player-no-range"));
    assert!(!rig.has(cx, "player-retry"));
    rig.click(cx, "player-open-external");
    rig.click(cx, "player-download");
    assert_eq!(rig.events().len(), 2);
}

#[gpui_kit::test]
fn the_audio_rows_failure_stays_beside_the_download_button_on_a_phone(cx: &mut TestAppContext) {
    let (opener, _) = FakeOpener::rc(Script::failing(PlayerError::NoPartialDownloads));
    let rig: AudioRig = rig(cx, 390., move |_, cx| {
        AudioPlayer::new(source("audio"), opener, cx)
    });
    rig.click(cx, "player-play");
    let (message, download) = rig.with(cx, |_, window, _| {
        (
            window.find("player-failure-message").bounds(),
            window.find("player-download").bounds(),
        )
    });
    assert!(
        message.right() <= download.left(),
        "{message:?} runs into {download:?}"
    );
}

#[gpui_kit::test]
fn the_audio_row_shows_loading_and_buffering(cx: &mut TestAppContext) {
    let (rig, _) = audio(cx, Script::loading());
    rig.click(cx, "player-play");
    assert!(rig.has(cx, "player-spinner"));
    assert!(!rig.has(cx, "player-play"));

    let (rig, _) = audio(cx, Script::audio().at(secs(3), PlaybackState::Buffering));
    rig.click(cx, "player-play");
    assert!(rig.has(cx, "player-spinner"));
    assert!(
        rig.has(cx, "player-play"),
        "pause stays while waiting for data"
    );
    let label = rig.with(cx, |v, _, cx| {
        let p = v.read(cx).playback_state();
        time_label(p.position, p.duration)
    });
    assert_eq!(label, "0:03 / 3:04");
}

// ---- The registry. ----

#[gpui_kit::test]
fn the_registry_gives_videos_with_a_thumbnail_their_poster(cx: &mut TestAppContext) {
    use super::{AttachmentPlayer, Players};
    use semaphore_core::model::{AttachmentKind, AttachmentView};
    let attachment = |file_id: &str, has_thumbnail: bool| AttachmentView {
        file_id: file_id.into(),
        filename: "clip.mp4".into(),
        mime_type: "video/mp4".into(),
        size_bytes: 2048,
        kind: AttachmentKind::Video,
        has_thumbnail,
        width: None,
        height: None,
    };
    let rig: VideoRig = rig(cx, 600., |window, cx| {
        let (opener, _) = FakeOpener::rc(Script::video());
        let players = Players::new(
            crate::kit::story_server(),
            opener,
            VideoFrames::for_window(window),
        );
        let poster =
            |players: &Players, file_id: &str, thumb: bool, cx: &mut gpui_kit::App| match players
                .create(&attachment(file_id, thumb), cx)
            {
                AttachmentPlayer::Video(video) => video.read(cx).has_poster(),
                AttachmentPlayer::Audio(_) => panic!("a video attachment made an audio player"),
            };
        // Before the app gives a resolver, no poster.
        assert!(!poster(&players, "f-1", true, cx));
        players.set_posters(std::rc::Rc::new(|attachment: &AttachmentView| {
            attachment
                .has_thumbnail
                .then(|| gpui_kit::ImageSource::from("thumb.png"))
        }));
        assert!(poster(&players, "f-2", true, cx));
        assert!(!poster(&players, "f-3", false, cx));
        VideoPlayer::new(
            source("video"),
            (None, None),
            FakeOpener::rc(Script::video()).0,
            crate::kit::story_server(),
            VideoFrames::for_window(window),
            cx,
        )
    });
    drop(rig);
}

#[test]
fn the_control_bar_strip_shows_over_the_black_bars_of_a_tall_video() {
    let strip = super::video::bar_strip();
    // Over the letterbox (black) it must differ from black; over a picture it stays dark.
    let over_black = gpui_kit::black().blend(strip);
    assert!(over_black.l > 0.05, "{over_black:?}");
    assert!(strip.a < 1. && strip.l < 0.2, "{strip:?}");
}

// ---- Speed. ----

fn speed_label_of<V: gpui_kit::Render + gpui_kit::EventEmitter<PlayerViewEvent> + 'static>(
    rig: &Rig<V, PlayerViewEvent>,
    cx: &mut TestAppContext,
    label: &str,
) -> bool {
    use gpui_kit::test::TestQueryExt as _;
    let name = format!("Playback speed, {label}");
    rig.with(cx, move |_, window, _| {
        window.try_find_by_label(&name).is_some()
    })
}

fn settle(cx: &mut TestAppContext) {
    cx.run_until_parked();
}

#[test]
fn speeds_read_as_multiples() {
    assert_eq!(
        SPEEDS.map(speed_label),
        ["0.5x", "1x", "1.25x", "1.5x", "2x"]
    );
}

#[gpui_kit::test]
fn a_videos_speed_is_chosen_from_its_menu_and_kept(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    assert!(speed_label_of(&rig, cx, "1x"));
    fake.clear();
    rig.click(cx, "player-speed");
    assert!(rig.has(cx, "player-speed-menu"));
    for id in ["50", "100", "125", "150", "200"] {
        assert!(rig.has(cx, &format!("player-speed-{id}")), "{id}");
    }
    rig.click(cx, "player-speed-150");
    settle(cx);
    assert_eq!(fake.calls(), [Call::Speed(1.5)]);
    assert!(!rig.has(cx, "player-speed-menu"), "a choice closes it");
    assert!(speed_label_of(&rig, cx, "1.5x"));
    // Pause, seek and play don't touch it.
    fake.clear();
    rig.click(cx, "player-play");
    rig.click(cx, "player-scrubber");
    rig.click(cx, "player-play");
    assert!(
        !fake.calls().iter().any(|c| matches!(c, Call::Speed(_))),
        "{:?}",
        fake.calls()
    );
    assert!(speed_label_of(&rig, cx, "1.5x"));
}

#[gpui_kit::test]
fn the_speed_menu_closes_on_the_pill_and_on_escape_and_keeps_its_keys(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    rig.click(cx, "player-expand");
    fake.clear();
    rig.click(cx, "player-speed");
    assert!(rig.has(cx, "player-speed-menu"));
    rig.click(cx, "player-speed");
    settle(cx);
    assert!(
        !rig.has(cx, "player-speed-menu"),
        "a second press closes it"
    );
    rig.click(cx, "player-speed");
    cx.simulate_keystrokes(rig.window, "down escape");
    settle(cx);
    assert!(!rig.has(cx, "player-speed-menu"));
    assert!(
        rig.has(cx, "player-overlay"),
        "Escape closed the menu, not full screen"
    );
    assert_eq!(
        fake.calls(),
        [],
        "the menu's keys don't seek or set the volume"
    );
}

#[gpui_kit::test]
fn a_retry_plays_at_the_chosen_speed(cx: &mut TestAppContext) {
    let (opener, fake) = FakeOpener::rc(Script::audio());
    let mut playback = Playback::new(source("audio").into(), opener, None);
    playback.set_speed(2.0);
    assert_eq!(fake.calls(), [], "no player yet: kept for the open");
    cx.update(|_| playback.open());
    assert!(
        fake.calls().contains(&Call::Speed(2.0)),
        "{:?}",
        fake.calls()
    );
}

#[gpui_kit::test]
fn an_audio_rows_speed_is_chosen_from_its_menu(cx: &mut TestAppContext) {
    let (rig, fake) = audio(cx, Script::audio());
    rig.click(cx, "player-play");
    fake.clear();
    rig.click(cx, "player-speed");
    rig.click(cx, "player-speed-50");
    settle(cx);
    assert_eq!(fake.calls(), [Call::Speed(0.5)]);
    assert!(speed_label_of(&rig, cx, "0.5x"));
    fake.clear();
    rig.click(cx, "player-play");
    cx.simulate_keystrokes(rig.window, "right space");
    settle(cx);
    assert!(speed_label_of(&rig, cx, "0.5x"));
    assert!(!fake.calls().iter().any(|c| matches!(c, Call::Speed(_))));
}

// ---- Full screen. ----

fn is_full_screen(rig: &VideoRig, cx: &mut TestAppContext) -> bool {
    settle(cx);
    rig.with(cx, |_, window, _| window.is_fullscreen())
}

#[gpui_kit::test]
fn full_screen_takes_the_window_and_gives_it_back(cx: &mut TestAppContext) {
    let (rig, _) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    assert!(!is_full_screen(&rig, cx));
    for leave in ["escape", "f"] {
        cx.simulate_keystrokes(rig.window, "f");
        assert!(rig.has(cx, "player-overlay"));
        assert!(is_full_screen(&rig, cx), "in");
        cx.simulate_keystrokes(rig.window, leave);
        assert!(!rig.has(cx, "player-overlay"));
        assert!(!is_full_screen(&rig, cx), "out by {leave}");
    }
    rig.click(cx, "player-expand");
    assert!(is_full_screen(&rig, cx));
    rig.click(cx, "player-expand");
    assert!(!rig.has(cx, "player-overlay"));
    assert!(!is_full_screen(&rig, cx), "out by the button");
}

#[gpui_kit::test]
fn a_window_that_was_full_screen_stays_so(cx: &mut TestAppContext) {
    let (rig, _) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    rig.with(cx, |_, window, _| window.toggle_fullscreen());
    assert!(is_full_screen(&rig, cx));
    cx.simulate_keystrokes(rig.window, "f");
    assert!(rig.has(cx, "player-overlay"));
    assert!(is_full_screen(&rig, cx));
    cx.simulate_keystrokes(rig.window, "escape");
    assert!(!rig.has(cx, "player-overlay"));
    assert!(is_full_screen(&rig, cx), "it was the user's");
}

#[gpui_kit::test]
fn leaving_the_windows_full_screen_by_itself_does_not_enter_it_again(cx: &mut TestAppContext) {
    let (rig, _) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    cx.simulate_keystrokes(rig.window, "f");
    assert!(rig.has(cx, "player-overlay"));
    assert!(is_full_screen(&rig, cx));
    // F11.
    rig.with(cx, |_, window, _| window.toggle_fullscreen());
    assert!(!is_full_screen(&rig, cx));
    cx.simulate_keystrokes(rig.window, "escape");
    assert!(!rig.has(cx, "player-overlay"));
    assert!(!is_full_screen(&rig, cx));
}

#[gpui_kit::test]
fn closing_a_full_screen_player_gives_the_window_back(cx: &mut TestAppContext) {
    let (rig, _) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    cx.simulate_keystrokes(rig.window, "f");
    assert!(rig.has(cx, "player-overlay"));
    assert!(is_full_screen(&rig, cx));
    rig.with(cx, |view, _, cx| {
        view.update(cx, |player, cx| player.close(cx))
    });
    assert!(!rig.has(cx, "player-overlay"));
    assert!(!is_full_screen(&rig, cx));
    assert_eq!(rig.events().last(), Some(&PlayerViewEvent::Expanded(false)));
}

// ---- A failure or a hidden bar mustn't strand the keys. ----

fn fail(fake: &FakeOpener, cx: &mut TestAppContext) {
    fake.handle().emit(PlayerEvent::State(PlaybackState::Failed(
        PlayerError::Network,
    )));
    settle(cx);
}

#[gpui_kit::test]
fn a_failure_with_the_speed_menu_open_leaves_full_screen_escapable(cx: &mut TestAppContext) {
    let (rig, fake) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    cx.simulate_keystrokes(rig.window, "f");
    rig.click(cx, "player-speed");
    assert!(rig.has(cx, "player-speed-menu"));
    fail(&fake, cx);
    assert!(rig.has(cx, "player-error"));
    assert!(!rig.has(cx, "player-speed-menu"));
    cx.simulate_keystrokes(rig.window, "escape");
    settle(cx);
    assert!(!rig.has(cx, "player-overlay"), "Escape leaves");
    // Failed and full screen, there is a button out too.
    cx.simulate_keystrokes(rig.window, "f");
    assert!(rig.has(cx, "player-overlay"));
    rig.click(cx, "player-expand");
    settle(cx);
    assert!(!rig.has(cx, "player-overlay"), "the exit button leaves");
    // Retry goes with the failure; the keys don't go with it.
    cx.simulate_keystrokes(rig.window, "f");
    fake.set_script(Script::video());
    rig.click(cx, "player-retry");
    cx.simulate_keystrokes(rig.window, "escape");
    settle(cx);
    assert!(!rig.has(cx, "player-overlay"), "Escape leaves after Retry");
}

#[gpui_kit::test]
fn an_audio_row_that_fails_with_the_speed_menu_open_keeps_its_keys(cx: &mut TestAppContext) {
    let (rig, fake) = audio(cx, Script::audio());
    rig.click(cx, "player-play");
    rig.click(cx, "player-speed");
    fail(&fake, cx);
    rig.click(cx, "player-retry");
    settle(cx);
    assert!(!rig.has(cx, "player-speed-menu"), "it doesn't come back");
    fake.clear();
    cx.simulate_keystrokes(rig.window, "right");
    settle(cx);
    assert!(
        matches!(fake.calls()[..], [Call::Seek(_)]),
        "{:?}",
        fake.calls()
    );
}

#[gpui_kit::test]
fn keys_still_work_after_a_bar_button_and_the_bar_hiding(cx: &mut TestAppContext) {
    let (rig, _) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    cx.simulate_keystrokes(rig.window, "f");
    rig.click(cx, "player-mute");
    cx.executor().advance_clock(HIDE_AFTER);
    settle(cx);
    assert!(!rig.has(cx, "player-controls"), "the bar is hidden");
    cx.simulate_keystrokes(rig.window, "escape");
    settle(cx);
    assert!(!rig.has(cx, "player-overlay"));
}

#[gpui_kit::test]
fn closing_the_speed_menu_focuses_the_player(cx: &mut TestAppContext) {
    let (rig, _) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    rig.click(cx, "player-speed");
    rig.click(cx, "player-speed");
    settle(cx);
    assert!(!rig.has(cx, "player-speed-menu"));
    assert!(rig.with(cx, |view, window, cx| {
        view.read(cx).focus_handle().is_focused(window)
    }));
}

// ---- A window that takes its time over full screen (Wayland). ----

/// The compositor answers, and the player sees it.
fn answer(cx: &mut TestAppContext) {
    settle(cx);
    cx.update(LateWindow::answer);
    cx.executor().advance_clock(fullscreen::POLL);
    settle(cx);
}

fn late(cx: &mut TestAppContext) -> (bool, Option<bool>) {
    settle(cx);
    cx.update(|cx| {
        let window = cx.global::<LateWindow>();
        (window.full, window.asked)
    })
}

fn late_video(cx: &mut TestAppContext, full: bool) -> VideoRig {
    cx.update(|cx| cx.set_global(LateWindow { full, asked: None }));
    let (rig, _) = video(cx, Script::video());
    rig.click(cx, "player-big-play");
    rig
}

#[gpui_kit::test]
fn leaving_before_the_window_has_answered_still_leaves(cx: &mut TestAppContext) {
    let rig = late_video(cx, false);
    cx.simulate_keystrokes(rig.window, "f escape");
    for _ in 0..3 {
        answer(cx);
    }
    assert_eq!(late(cx), (false, None));
}

#[gpui_kit::test]
fn entering_again_while_the_window_is_still_leaving_ends_full_screen(cx: &mut TestAppContext) {
    let rig = late_video(cx, false);
    cx.simulate_keystrokes(rig.window, "f");
    answer(cx);
    cx.simulate_keystrokes(rig.window, "escape f");
    for _ in 0..3 {
        answer(cx);
    }
    assert!(rig.has(cx, "player-overlay"));
    assert_eq!(late(cx), (true, None));
    cx.simulate_keystrokes(rig.window, "escape");
    answer(cx);
    assert_eq!(late(cx), (false, None));
}

#[gpui_kit::test]
fn a_late_window_that_was_full_screen_is_never_asked(cx: &mut TestAppContext) {
    let rig = late_video(cx, true);
    cx.simulate_keystrokes(rig.window, "f escape f escape");
    assert_eq!(late(cx), (true, None));
}

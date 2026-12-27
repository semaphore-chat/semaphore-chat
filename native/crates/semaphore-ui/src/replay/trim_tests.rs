//! The trimmer in a window, pressed and dragged as a person does it. Its rules and geometry are
//! tested in `semaphore_core::trimmer`.

use super::*;
use crate::dms::rig::{Rig, rig};
use crate::player::Players;
use crate::player::fake::{Call, FakeOpener, Script};
use crate::replay::{CaptureReplayDialog, SoundChoices, SoundNotes};
use crate::voice::VideoFrames;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Bounds, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, TestAppContext, point, px,
};
use semaphore_core::model::{LoadState, ReplaySessionView, ReplaySnapshot, ReplaySnapshotResult};
use semaphore_core::player::{PlaybackState, PlayerEvent};
use semaphore_core::trimmer::{Clip, End};
use std::time::Duration;

type Trimmer = Rig<TrimTimeline, TrimEvent>;

fn session(seconds: u32) -> ReplaySessionView {
    ReplaySessionView {
        state: LoadState::Ready,
        active: true,
        total_seconds: seconds,
        ..ReplaySessionView::default()
    }
}

/// A shown trimmer over `seconds` of buffer, with a player when `fake`.
fn trimmer(cx: &mut TestAppContext, seconds: u32, fake: Option<&FakeOpener>) -> Trimmer {
    let rig = rig(cx, 900., |_, cx| TrimTimeline::new(cx));
    let opener = fake.cloned();
    rig.with(cx, move |trim, window, cx| {
        let players = opener.map(|opener| {
            Players::new(
                crate::kit::story_server(),
                std::rc::Rc::new(opener),
                VideoFrames::for_window(window),
            )
        });
        trim.update(cx, |trim, cx| {
            trim.set_players(players, cx);
            trim.set_session(session(seconds), cx);
            trim.set_session_id(Some("s".into()), cx);
            trim.set_shown(true, cx);
            let generation = trim.pending_snapshot().expect("a snapshot requested");
            let snapshot = ReplaySnapshot {
                snapshot_id: "s".into(),
                duration_seconds: seconds,
                start_ms: 0,
            };
            trim.set_snapshot(generation, Ok(ReplaySnapshotResult::Ready { snapshot }), cx);
        })
    });
    if let Some(fake) = fake {
        rig.with(cx, |_, _, _| {
            fake.handle()
                .emit(PlayerEvent::State(PlaybackState::Paused))
        });
    }
    // The width is measured as it is laid out.
    rig.with(cx, |_, window, _| window.refresh());
    rig.clear();
    rig
}

fn clip(rig: &Trimmer, cx: &mut TestAppContext) -> Clip {
    rig.with(cx, |trim, _, cx| trim.read(cx).clip().expect("a clip"))
}

fn bounds(rig: &Trimmer, cx: &mut TestAppContext, id: &'static str) -> Bounds<Pixels> {
    rig.with(cx, move |_, window, _| window.find(id).bounds())
}

/// The part of the replay shown, and the drawn timeline's width.
fn shown(rig: &Trimmer, cx: &mut TestAppContext) -> (f64, f64, f64) {
    rig.with(cx, |trim, _, cx| {
        let trim = trim.read(cx);
        let window = trim.goal(trim.clip().expect("a clip").max);
        (window.from, window.width, trim.px())
    })
}

/// Where `time` is on the timeline, in the window.
fn x_of(rig: &Trimmer, cx: &mut TestAppContext, time: f64) -> f32 {
    let (from, width, wide) = shown(rig, cx);
    let left = f32::from(bounds(rig, cx, "trim-track").origin.x) + 16.;
    left + ((time - from) / width * wide) as f32
}

fn send(rig: &Trimmer, cx: &mut TestAppContext, event: PlatformInput) {
    rig.with(cx, |_, window, cx| {
        window.dispatch_event(event, cx);
    });
}

fn down(rig: &Trimmer, cx: &mut TestAppContext, at: Point<Pixels>) {
    send(
        rig,
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
    );
}

fn moved(rig: &Trimmer, cx: &mut TestAppContext, to: Point<Pixels>) {
    send(
        rig,
        cx,
        PlatformInput::MouseMove(MouseMoveEvent {
            position: to,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }),
    );
}

fn up(rig: &Trimmer, cx: &mut TestAppContext, at: Point<Pixels>) {
    send(
        rig,
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    );
}

fn drag(rig: &Trimmer, cx: &mut TestAppContext, from: Point<Pixels>, to: Point<Pixels>) {
    down(rig, cx, from);
    moved(rig, cx, to);
    up(rig, cx, to);
}

/// The middle of an end's pressed area.
fn grip(rig: &Trimmer, cx: &mut TestAppContext, end: End) -> Point<Pixels> {
    let id = match end {
        End::Start => "trim-start",
        End::End => "trim-end",
    };
    bounds(rig, cx, id).center()
}

/// Drags an end until it stands at `time`, as far as the hand's pixel allows.
fn drag_end(rig: &Trimmer, cx: &mut TestAppContext, end: End, time: f64, off: f32) {
    let from = grip(rig, cx, end);
    let at = clip(rig, cx).at(end);
    let by = x_of(rig, cx, time) - x_of(rig, cx, at) + off;
    drag(rig, cx, from, from + point(px(by), px(0.)));
}

/// The four-step task: a 10 second clip, both ends within half a second, with a hand that lets
/// go a pixel off.
fn cut(cx: &mut TestAppContext, seconds: u32) {
    let rig = trimmer(cx, seconds, None);
    let max = f64::from(seconds);
    // Not within the start handle's 44 px of the opening clip: a press there takes the handle.
    for (index, start) in [0.07, 0.21, 0.4, 0.55, 0.72, 0.85].into_iter().enumerate() {
        let (start, off) = ((max * start).round(), [1., -1.][index % 2]);
        let end = start + 10.;
        rig.click(cx, "trim-last-30");
        if rig.with(cx, |trim, _, cx| trim.read(cx).zoomed()) {
            rig.click(cx, "trim-zoom");
        }
        // 1. Press the timeline near the place.
        let track = bounds(&rig, cx, "trim-track");
        let at = point(px(x_of(&rig, cx, start) + off), track.origin.y + px(30.));
        down(&rig, cx, at);
        up(&rig, cx, at);
        // 2. Start here.
        rig.click(cx, "trim-start-here");
        // 3. The end to about the right place, then exact.
        let mut gestures = 2;
        loop {
            let now = clip(&rig, cx);
            let wrong = if (now.end - end).abs() > 0.5 {
                (End::End, end)
            } else if (now.start - start).abs() > 0.5 {
                (End::Start, start)
            } else {
                break;
            };
            assert!(gestures < 8, "at {start}: {now:?}");
            drag_end(&rig, cx, wrong.0, wrong.1, off);
            gestures += 1;
        }
        assert!(gestures <= 6, "{gestures} gestures at {start} of {seconds}");
    }
}

#[gpui_kit::test]
fn a_ten_second_clip_is_cut_from_ten_minutes(cx: &mut TestAppContext) {
    cut(cx, 600);
}

#[gpui_kit::test]
fn a_ten_second_clip_is_cut_from_twenty_minutes(cx: &mut TestAppContext) {
    cut(cx, 1200);
}

#[gpui_kit::test]
fn it_opens_on_the_last_thirty_seconds_zoomed_out(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end, now.head), (570., 600., 570.));
    assert!(!rig.with(cx, |trim, _, cx| trim.read(cx).zoomed()));
    assert!(!rig.has(cx, "trim-bar"), "no bar while all is shown");
}

#[gpui_kit::test]
fn the_picture_and_the_timeline_look_around_and_never_move_an_end(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    let picture = bounds(&rig, cx, "trim-picture").center();
    drag(&rig, cx, picture, picture - point(px(100.), px(0.)));
    let looked = clip(&rig, cx);
    assert!(
        (looked.head - (570. - 0.12 * 97.)).abs() < 0.5,
        "{looked:?}"
    );
    assert_eq!((looked.start, looked.end), (570., 600.));
    assert!(!rig.has(cx, "trim-tip"), "the tip goes once it was dragged");

    let track = bounds(&rig, cx, "trim-track");
    let y = track.origin.y + px(30.);
    let from = point(px(x_of(&rig, cx, 100.)), y);
    let to = point(px(x_of(&rig, cx, 300.)), y);
    drag(&rig, cx, from, to);
    let looked = clip(&rig, cx);
    assert!((looked.head - 300.).abs() < 2., "{looked:?}");
    assert_eq!((looked.start, looked.end), (570., 600.));
    assert!(rig.events().is_empty());
}

#[gpui_kit::test]
fn the_ends_of_a_one_second_clip_do_not_touch(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| {
            trim.set_handle(End::Start, 300., cx);
            trim.set_handle(End::End, 301., cx);
        })
    });
    let (start, end) = (bounds(&rig, cx, "trim-start"), bounds(&rig, cx, "trim-end"));
    assert!(start.right() <= end.left() + px(0.5), "{start:?} {end:?}");
    assert_eq!((start.size.width, end.size.width), (px(44.), px(44.)));
}

#[gpui_kit::test]
fn the_zoom_waits_for_the_button_to_come_up(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    let from = grip(&rig, cx, End::Start);
    let to = from + point(px(5.), px(0.));
    down(&rig, cx, from);
    moved(&rig, cx, to);
    assert!(!rig.with(cx, |trim, _, cx| trim.read(cx).zoomed()));
    up(&rig, cx, to);
    assert!(
        rig.with(cx, |trim, _, cx| trim.read(cx).zoomed()),
        "a short clip: in"
    );
}

#[gpui_kit::test]
fn a_tap_on_an_end_zooms_in_and_changes_no_time(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    let at = grip(&rig, cx, End::Start);
    down(&rig, cx, at);
    up(&rig, cx, at);
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end), (570., 600.));
    assert!(rig.with(cx, |trim, _, cx| trim.read(cx).zoomed()));
    assert!(rig.events().is_empty());
}

#[gpui_kit::test]
fn the_zoom_button_and_the_bar_move_the_view_only(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    let button = bounds(&rig, cx, "trim-zoom");
    rig.click(cx, "trim-zoom");
    let (from, width, _) = shown(&rig, cx);
    assert!(width < 100., "{width}");
    assert_eq!(bounds(&rig, cx, "trim-zoom"), button, "it does not move");
    let before = clip(&rig, cx);

    // Sliding the part in view: the playhead keeps its place on screen.
    let bar = bounds(&rig, cx, "trim-bar");
    let share = (before.head - from) / width;
    let grab = point(
        bar.left() + bar.size.width * ((from + width / 2.) / 600.) as f32,
        bar.center().y,
    );
    drag(
        &rig,
        cx,
        grab,
        point(bar.left() + bar.size.width * 0.3, grab.y),
    );
    let (slid, wide, _) = shown(&rig, cx);
    assert_eq!(wide, width);
    assert!(slid < from - 100., "{slid}");
    let after = clip(&rig, cx);
    assert!(((after.head - slid) / wide - share).abs() < 0.01);
    assert_eq!((after.start, after.end), (before.start, before.end));

    // A tap elsewhere centers that moment; a tap on the clip fits it again.
    let tap = |rig: &Trimmer, cx: &mut TestAppContext, share: f32| {
        let at = point(bar.left() + bar.size.width * share, bar.center().y);
        down(rig, cx, at);
        up(rig, cx, at);
    };
    tap(&rig, cx, 0.6);
    let (from, width, _) = shown(&rig, cx);
    assert!((from + width / 2. - 360.).abs() < 2., "{from} {width}");
    tap(&rig, cx, 0.975);
    let (from, width, _) = shown(&rig, cx);
    assert!(from < 570. && from + width > 600. - 1., "{from} {width}");
    assert!(rig.events().is_empty());
    rig.click(cx, "trim-zoom");
    assert!(!rig.with(cx, |trim, _, cx| trim.read(cx).zoomed()));
}

#[gpui_kit::test]
fn an_end_held_at_the_side_scrolls_on_at_the_same_zoom(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    rig.with(cx, |trim, window, cx| {
        trim.update(cx, |trim, cx| {
            trim.set_handle(End::Start, 300., cx);
            trim.set_handle(End::End, 310., cx);
            trim.set_head(300., cx);
            trim.toggle_zoom(window, cx);
        })
    });
    let (from, width, _) = shown(&rig, cx);
    let at = grip(&rig, cx, End::Start);
    let track = bounds(&rig, cx, "trim-track");
    let side = point(track.left() + px(4.), at.y);
    down(&rig, cx, at);
    moved(&rig, cx, side);
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    let (now, wide, _) = shown(&rig, cx);
    assert_eq!(wide, width, "the zoom holds");
    assert!(now < from - 5., "{now} from {from}");
    assert!(clip(&rig, cx).start < 295.);
    up(&rig, cx, side);
    let still = clip(&rig, cx).start;
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(clip(&rig, cx).start, still, "let go: it stops");
}

#[gpui_kit::test]
fn start_here_past_the_end_opens_the_clip_to_the_newest_and_says_so(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| {
            trim.set_handle(End::End, 580., cx);
            trim.set_handle(End::Start, 100., cx);
            trim.set_handle(End::End, 130., cx);
            trim.set_head(240., cx);
        })
    });
    rig.click(cx, "trim-start-here");
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end), (240., 600.));
    assert!(rig.has(cx, "trim-note"));
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| trim.set_head(250., cx))
    });
    rig.click(cx, "trim-end-here");
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end), (240., 250.));
    assert!(!rig.has(cx, "trim-note"));
}

fn key(rig: &Trimmer, cx: &mut TestAppContext, stroke: &'static str) -> bool {
    let stroke = gpui_kit::Keystroke::parse(stroke).expect("a key");
    rig.with(cx, move |trim, window, cx| {
        trim.update(cx, |trim, cx| trim.key(&stroke, window, cx))
    })
}

#[gpui_kit::test]
fn the_keys_move_the_focused_slider(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    // The look-through slider has the focus.
    assert!(key(&rig, cx, "home"));
    assert_eq!(clip(&rig, cx).head, 0.);
    for stroke in ["right", "shift-right", "."] {
        assert!(key(&rig, cx, stroke));
    }
    assert!((clip(&rig, cx).head - 11.1).abs() < 1e-6);
    assert!(key(&rig, cx, "i"));
    assert_eq!(clip(&rig, cx).start, 11.1);
    assert!(!key(&rig, cx, "x"));
    assert!(!key(&rig, cx, "ctrl-i"));

    rig.with(cx, |trim, window, cx| {
        let focus = trim.read(cx).end_slider();
        window.focus(&focus, cx);
    });
    assert!(key(&rig, cx, "pageup"));
    assert_eq!(clip(&rig, cx).end, 600.);
    assert!(key(&rig, cx, "left"));
    assert!(key(&rig, cx, ","));
    assert!((clip(&rig, cx).end - 598.9).abs() < 1e-6);
    assert!(key(&rig, cx, "home"));
    assert!((clip(&rig, cx).length() - 1.).abs() < 1e-6);
}

fn opened() -> FakeOpener {
    FakeOpener::new(Script::video().at(Duration::from_secs(70), PlaybackState::Playing))
}

#[gpui_kit::test]
fn play_stops_at_the_clips_end_and_outside_it_plays_on(cx: &mut TestAppContext) {
    let s = Duration::from_secs;
    let fake = opened();
    let rig = trimmer(cx, 100, Some(&fake));
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| {
            trim.set_handle(End::Start, 40., cx);
            trim.set_handle(End::End, 60., cx);
            trim.set_head(40., cx);
        })
    });
    let play = |rig: &Trimmer, cx: &mut TestAppContext| {
        fake.clear();
        rig.click(cx, "trim-play");
    };
    let reaches = |rig: &Trimmer, cx: &mut TestAppContext, at| {
        rig.with(cx, |_, _, _| fake.handle().emit(PlayerEvent::Position(at)));
    };
    let paused = |rig: &Trimmer, cx: &mut TestAppContext| {
        rig.with(cx, |_, _, _| {
            fake.handle()
                .emit(PlayerEvent::State(PlaybackState::Paused))
        });
    };
    cx.executor().advance_clock(s(1));
    cx.run_until_parked();
    play(&rig, cx);
    assert_eq!(fake.calls(), [Call::Play]);
    reaches(&rig, cx, s(60));
    assert_eq!(
        fake.calls()[1..],
        [Call::Pause, Call::Seek(s(60))],
        "the clip's end"
    );
    paused(&rig, cx);
    assert_eq!(clip(&rig, cx).head, 60.);

    // Parked at the end, Play starts the clip again.
    play(&rig, cx);
    assert_eq!(fake.calls(), [Call::Seek(s(40)), Call::Play]);
    play(&rig, cx);
    assert_eq!(fake.calls()[0], Call::Pause);
    assert!(matches!(fake.calls()[1..], [Call::Seek(_)]));
    paused(&rig, cx);

    // Outside the clip it plays on to the replay's end.
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| trim.set_head(70., cx))
    });
    cx.executor().advance_clock(s(1));
    cx.run_until_parked();
    play(&rig, cx);
    reaches(&rig, cx, s(75));
    assert_eq!(fake.calls(), [Call::Play]);
}

#[gpui_kit::test]
fn a_hundred_looks_in_a_second_end_on_the_last(cx: &mut TestAppContext) {
    let fake = opened();
    let rig = trimmer(cx, 600, Some(&fake));
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| trim.set_local(cx))
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    fake.clear();
    for step in 1..=100 {
        rig.with(cx, move |trim, _, cx| {
            trim.update(cx, |trim, cx| trim.set_head(f64::from(step), cx))
        });
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
    }
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let calls = fake.calls();
    assert_eq!(calls.last(), Some(&Call::Seek(Duration::from_secs(100))));
    assert!((20..=34).contains(&calls.len()), "{}", calls.len());
}

#[gpui_kit::test]
fn a_snapshot_from_the_server_is_looked_through_less_often(cx: &mut TestAppContext) {
    let fake = opened();
    let rig = trimmer(cx, 600, Some(&fake));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    fake.clear();
    for step in 1..=10 {
        rig.with(cx, move |trim, _, cx| {
            trim.update(cx, |trim, cx| trim.set_head(f64::from(step), cx))
        });
    }
    assert_eq!(fake.calls(), [Call::Seek(Duration::from_secs(1))]);
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    assert_eq!(fake.calls()[1..], [Call::Seek(Duration::from_secs(10))]);
}

#[gpui_kit::test]
fn the_film_and_loudness_are_taken_when_given(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    let counts = |rig: &Trimmer, cx: &mut TestAppContext| {
        rig.with(cx, |trim, _, cx| trim.read(cx).overview_counts())
    };
    assert_eq!(counts(&rig, cx), (0, 0));
    let still = |bgra: Vec<u8>| FilmStill {
        at_ms: 0,
        width: 2,
        height: 1,
        bgra: bgra.into(),
    };
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| {
            trim.set_overview(
                Some(ReplayOverview {
                    // The second has too few bytes for its size.
                    stills: vec![still(vec![0; 8]), still(vec![0; 3])],
                    loudness: vec![0.5; 400],
                }),
                cx,
            )
        })
    });
    assert_eq!(counts(&rig, cx), (1, 400));
    assert!(rig.has(cx, "trim-track"));
}

#[gpui_kit::test]
fn the_dialog_fits_1280_by_800_and_its_button_says_the_length(cx: &mut TestAppContext) {
    let rig = crate::dms::rig::rig_sized(cx, 1280., 800., CaptureReplayDialog::new);
    rig.with(cx, |dialog, window, cx| {
        let opener = std::rc::Rc::new(FakeOpener::new(Script::video()));
        let players = Players::new(
            crate::kit::story_server(),
            opener,
            VideoFrames::for_window(window),
        );
        dialog.update(cx, |dialog, cx| {
            dialog.set_players(Some(players), cx);
            dialog.set_sound(
                Some(SoundChoices {
                    system: true,
                    microphone: true,
                    voices: true,
                }),
                cx,
            );
            dialog.set_state(
                semaphore_core::model::ReplayState::Recording {
                    session_id: "s".into(),
                },
                session(600),
                cx,
            );
            let generation = dialog
                .trim()
                .read(cx)
                .pending_snapshot()
                .expect("asked for");
            let snapshot = ReplaySnapshot {
                snapshot_id: "s".into(),
                duration_seconds: 600,
                start_ms: 0,
            };
            dialog.set_snapshot(generation, Ok(ReplaySnapshotResult::Ready { snapshot }), cx);
        })
    });
    let found = rig.with(cx, |_, window, _| {
        (
            window.find("capture-body").bounds(),
            window.find("trim-clip-line").bounds(),
            window.find("capture-target-download").bounds(),
            window.find("capture-go").bounds(),
            window.find("capture-go").label().map(str::to_owned),
        )
    });
    let (body, line, last, go, label) = found;
    assert!(line.bottom() <= body.bottom(), "{line:?} in {body:?}");
    assert!(last.bottom() <= body.bottom(), "{last:?} in {body:?}");
    assert!(go.bottom() <= px(800.), "{go:?}");
    assert_eq!(label.as_deref(), Some("Capture 30 s"));
    assert!(rig.has(cx, "capture-sound"));
    rig.click(cx, "capture-sound-voices");
    rig.with(cx, |dialog, _, cx| {
        assert_eq!(
            dialog.read(cx).sound().map(|sound| sound.voices),
            Some(false)
        );
    });
    // Without the choice, no switches.
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| dialog.set_sound(None, cx))
    });
    assert!(!rig.has(cx, "capture-sound"));
}

#[gpui_kit::test]
fn the_three_sliders_say_their_names_and_values(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    let said = rig.with(cx, |_, window, _| {
        ["trim-look", "trim-start", "trim-end"].map(|id| {
            let found = window.find(id);
            (
                found.label().map(str::to_owned),
                found.value().map(str::to_owned),
            )
        })
    });
    let text = |name: &str, value: &str| (Some(name.to_owned()), Some(value.to_owned()));
    assert_eq!(
        said,
        [
            text("Look through the replay", "9:30.0, 30 s ago, in your clip"),
            text("Clip start", "9:30.0, clip is 30 s"),
            text("Clip end", "10:00.0, clip is 30 s"),
        ]
    );
}

#[gpui_kit::test]
fn a_replay_shorter_than_any_zoom_is_shown_whole(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 8, None);
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end), (0., 8.));
    let (from, width, wide) = shown(&rig, cx);
    assert!(
        from <= 0. && from + width >= 8. && width < 10.,
        "{from} {width} {wide}"
    );
    // Both ends stop at the replay's own.
    drag_end(&rig, cx, End::Start, -5., 0.);
    drag_end(&rig, cx, End::End, 20., 0.);
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end), (0., 8.));
}

#[gpui_kit::test]
fn letters_typed_into_the_name_are_not_the_trimmers(cx: &mut TestAppContext) {
    let rig = crate::dms::rig::rig_sized(cx, 1280., 800., CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(
                semaphore_core::model::ReplayState::Recording {
                    session_id: "s".into(),
                },
                session(600),
                cx,
            );
            let generation = dialog
                .trim()
                .read(cx)
                .pending_snapshot()
                .expect("asked for");
            let snapshot = ReplaySnapshot {
                snapshot_id: "s".into(),
                duration_seconds: 600,
                start_ms: 0,
            };
            dialog.set_snapshot(generation, Ok(ReplaySnapshotResult::Ready { snapshot }), cx);
            dialog
                .trim()
                .clone()
                .update(cx, |trim, cx| trim.set_head(590., cx));
        })
    });
    let held = |rig: &Rig<CaptureReplayDialog, crate::replay::CaptureEvent>,
                cx: &mut TestAppContext| {
        rig.with(cx, |dialog, _, cx| {
            dialog.read(cx).trim().read(cx).clip().expect("a clip")
        })
    };
    let press = |rig: &Rig<CaptureReplayDialog, crate::replay::CaptureEvent>,
                 cx: &mut TestAppContext| {
        cx.simulate_keystrokes(rig.window, "i");
    };
    rig.click(cx, "capture-name");
    press(&rig, cx);
    assert_eq!(held(&rig, cx).start, 570., "typed, not taken as Start here");
    rig.click(cx, "trim-play");
    press(&rig, cx);
    assert_eq!(held(&rig, cx).start, 590.);
}

/// Past the age at which a "Last" press takes a fresh snapshot.
fn age(cx: &mut TestAppContext) {
    cx.executor().advance_clock(STALE_AFTER);
    cx.run_until_parked();
}

/// Answers the request on its way with a snapshot whose first frame is at `start_ms`.
fn answer(rig: &Trimmer, cx: &mut TestAppContext, seconds: u32, start_ms: i64) {
    rig.with(cx, move |trim, _, cx| {
        trim.update(cx, |trim, cx| {
            let generation = trim.pending_snapshot().expect("a request on its way");
            let snapshot = ReplaySnapshot {
                snapshot_id: "next".into(),
                duration_seconds: seconds,
                start_ms,
            };
            trim.set_snapshot(generation, Ok(ReplaySnapshotResult::Ready { snapshot }), cx);
        })
    });
}

fn asked(rig: &Trimmer) -> usize {
    rig.events()
        .iter()
        .filter(|event| matches!(event, TrimEvent::NeedSnapshot(_)))
        .count()
}

#[gpui_kit::test]
fn a_last_press_takes_a_full_buffer_anew_once_its_snapshot_is_old(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    rig.click(cx, "trim-last-30");
    assert_eq!(asked(&rig), 0, "just taken");
    age(cx);
    // Full: no longer than before.
    rig.click(cx, "trim-last-30");
    assert_eq!(asked(&rig), 1);
    rig.click(cx, "trim-last-60");
    assert_eq!(asked(&rig), 1, "one at a time");
    answer(&rig, cx, 600, 120_000);
    rig.clear();
    rig.click(cx, "trim-last-60");
    assert_eq!(asked(&rig), 0, "the new one is young");
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end), (540., 600.));
}

#[gpui_kit::test]
fn a_clip_set_while_a_snapshot_loads_keeps_its_moments(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    age(cx);
    rig.click(cx, "trim-last-30");
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| {
            trim.set_handle(End::Start, 240., cx);
            trim.set_handle(End::End, 250., cx);
        })
    });
    // The buffer rolled on by 20 seconds.
    answer(&rig, cx, 600, 20_000);
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end, now.head), (220., 230., 230.));
}

#[gpui_kit::test]
fn an_untouched_last_choice_follows_the_newest_end(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 100, None);
    age(cx);
    rig.click(cx, "trim-last-60");
    // A look around is no change of the clip.
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| trim.set_head(50., cx))
    });
    answer(&rig, cx, 130, 0);
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end, now.head), (70., 130., 50.));
}

#[gpui_kit::test]
fn a_length_the_replay_does_not_have_is_disabled(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 45, None);
    let off = |cx: &mut TestAppContext| {
        rig.with(cx, |_, window, _| {
            ["trim-last-30", "trim-last-60", "trim-last-300"]
                .map(|id| window.find(id).disabled() == Some(true))
        })
    };
    assert_eq!(off(cx), [false, true, true]);
    rig.click(cx, "trim-last-300");
    assert_eq!(clip(&rig, cx).length(), 30.);
    // More is recorded: the length can be had with a fresh snapshot.
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| trim.set_session(session(70), cx))
    });
    assert_eq!(off(cx), [false, false, true]);
}

#[gpui_kit::test]
fn a_drag_ends_when_the_recording_stops(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    let from = grip(&rig, cx, End::Start);
    down(&rig, cx, from);
    moved(&rig, cx, from - point(px(20.), px(0.)));
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| {
            trim.set_session(
                ReplaySessionView {
                    active: false,
                    ..session(600)
                },
                cx,
            );
            trim.set_session(session(600), cx);
        })
    });
    answer(&rig, cx, 600, 0);
    // The release went unheard; the pointer moves on with the button down again.
    moved(&rig, cx, from - point(px(200.), px(0.)));
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end), (570., 600.));
}

#[gpui_kit::test]
fn focus_alone_never_moves_the_playhead(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| trim.set_head(240., cx))
    });
    rig.with(cx, |trim, window, cx| {
        let focus = trim.read(cx).end_slider();
        window.focus(&focus, cx);
    });
    rig.with(cx, |_, window, _| window.refresh());
    assert_eq!(clip(&rig, cx).head, 240.);
}

/// A clip of 10 to 90 s of 100, playing from 40, its last report at 41.
fn playing(cx: &mut TestAppContext, fake: &FakeOpener) -> Trimmer {
    let rig = trimmer(cx, 100, Some(fake));
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| {
            trim.set_handle(End::Start, 10., cx);
            trim.set_handle(End::End, 90., cx);
            trim.set_head(40., cx);
        })
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    rig.click(cx, "trim-play");
    emit(&rig, cx, fake, PlayerEvent::State(PlaybackState::Playing));
    emit(
        &rig,
        cx,
        fake,
        PlayerEvent::Position(Duration::from_secs(41)),
    );
    rig
}

fn emit(rig: &Trimmer, cx: &mut TestAppContext, fake: &FakeOpener, event: PlayerEvent) {
    rig.with(cx, |_, _, _| fake.handle().emit(event));
}

#[gpui_kit::test]
fn start_here_while_playing_keeps_the_position_shown(cx: &mut TestAppContext) {
    let fake = opened();
    let rig = playing(cx, &fake);
    // 200 ms after the last report.
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    fake.clear();
    rig.click(cx, "trim-start-here");
    emit(&rig, cx, &fake, PlayerEvent::State(PlaybackState::Paused));
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.head), (41.2, 41.2));
    let seeks: Vec<Call> = fake
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Seek(_)))
        .collect();
    assert_eq!(seeks, [Call::Seek(Duration::from_millis(41_200))]);
}

#[gpui_kit::test]
fn a_stalled_picture_is_not_stopped_by_the_clock(cx: &mut TestAppContext) {
    let fake = opened();
    let rig = playing(cx, &fake);
    // A position near the end arms the timer; then the picture stalls.
    emit(
        &rig,
        cx,
        &fake,
        PlayerEvent::Position(Duration::from_millis(89_700)),
    );
    emit(
        &rig,
        cx,
        &fake,
        PlayerEvent::State(PlaybackState::Buffering),
    );
    fake.clear();
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());

    // And one that only stops reporting, far from the end.
    emit(&rig, cx, &fake, PlayerEvent::State(PlaybackState::Playing));
    emit(
        &rig,
        cx,
        &fake,
        PlayerEvent::Position(Duration::from_secs(85)),
    );
    cx.executor().advance_clock(Duration::from_secs(30));
    cx.run_until_parked();
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
    assert!(rig.with(cx, |trim, _, cx| trim.read(cx).playing(cx)));
}

#[gpui_kit::test]
fn play_right_after_a_look_plays_from_there(cx: &mut TestAppContext) {
    let fake = opened();
    let rig = trimmer(cx, 100, Some(&fake));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    fake.clear();
    // Two steps inside 150 ms: the second seek waits.
    assert!(key(&rig, cx, "right"));
    assert!(key(&rig, cx, "right"));
    assert!(key(&rig, cx, "space"));
    assert_eq!(
        fake.calls(),
        [
            Call::Seek(Duration::from_secs(71)),
            Call::Seek(Duration::from_secs(72)),
            Call::Play
        ]
    );
}

#[gpui_kit::test]
fn space_plays_after_a_click_on_a_trimmer_button(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    for button in [
        "trim-start-here",
        "trim-end-here",
        "trim-zoom",
        "trim-last-30",
    ] {
        rig.click(cx, button);
        assert!(key(&rig, cx, "space"), "after {button}");
    }
}

#[gpui_kit::test]
fn a_name_being_typed_when_the_snapshot_comes_keeps_the_keys(cx: &mut TestAppContext) {
    let rig = crate::dms::rig::rig_sized(cx, 1280., 800., CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(
                semaphore_core::model::ReplayState::Recording {
                    session_id: "s".into(),
                },
                session(600),
                cx,
            )
        })
    });
    rig.click(cx, "capture-name");
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            let generation = dialog
                .trim()
                .read(cx)
                .pending_snapshot()
                .expect("asked for");
            let snapshot = ReplaySnapshot {
                snapshot_id: "s".into(),
                duration_seconds: 600,
                start_ms: 0,
            };
            dialog.set_snapshot(generation, Ok(ReplaySnapshotResult::Ready { snapshot }), cx);
        })
    });
    rig.with(cx, |_, window, _| window.refresh());
    cx.simulate_keystrokes(rig.window, "i o");
    let (name, now) = rig.with(cx, |dialog, _, cx| {
        let dialog = dialog.read(cx);
        (dialog.typed_name(cx), dialog.trim().read(cx).clip())
    });
    assert_eq!(name.as_deref(), Some("io"));
    let now = now.expect("a clip");
    assert_eq!((now.start, now.end), (570., 600.));
}

#[gpui_kit::test]
fn a_last_length_asks_for_all_of_it_once_more_is_recorded(cx: &mut TestAppContext) {
    // Opened a second into the recording: that is all there is to choose from.
    let rig = trimmer(cx, 1, None);
    assert_eq!(clip(&rig, cx).length(), 1.);
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| trim.set_session(session(90), cx))
    });
    age(cx);
    rig.click(cx, "trim-last-30");
    rig.with(cx, |trim, _, cx| {
        trim.update(cx, |trim, cx| {
            let generation = trim.pending_snapshot().expect("a fresh snapshot");
            let snapshot = ReplaySnapshot {
                snapshot_id: "s2".into(),
                duration_seconds: 90,
                start_ms: 0,
            };
            trim.set_snapshot(generation, Ok(ReplaySnapshotResult::Ready { snapshot }), cx);
        })
    });
    let now = clip(&rig, cx);
    assert_eq!((now.start, now.end), (60., 90.));
}

// What assistive technology's actions on the bar call: the harness can't send the actions.
#[gpui_kit::test]
fn the_bar_over_the_timeline_steps_a_tenth_of_the_part_in_view(cx: &mut TestAppContext) {
    let rig = trimmer(cx, 600, None);
    rig.click(cx, "trim-zoom");
    let pan = |cx: &mut TestAppContext| {
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| trim.pan(-1., cx))
        });
    };
    // The fitted view of the newest part reaches past where the bar stops: one step in first.
    pan(cx);
    let (from, width, _) = shown(&rig, cx);
    let share = (clip(&rig, cx).head - from) / width;
    pan(cx);
    let (next, same, _) = shown(&rig, cx);
    assert!((next - (from - width / 10.)).abs() < 1e-6, "{from} {next}");
    assert!((same - width).abs() < 1e-6);
    let head = clip(&rig, cx).head;
    assert!(((head - next) / same - share).abs() < 1e-6, "{head}");
}

/// A dialog at 1280 x 800 with a snapshot and the sound switches, all on.
fn with_switches(cx: &mut TestAppContext) -> Rig<CaptureReplayDialog, crate::replay::CaptureEvent> {
    switches_in(cx, 1280., 800.)
}

/// [`with_switches`] in a window of this size.
fn switches_in(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> Rig<CaptureReplayDialog, crate::replay::CaptureEvent> {
    let rig = crate::dms::rig::rig_sized(cx, width, height, CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_sound(
                Some(SoundChoices {
                    system: true,
                    microphone: true,
                    voices: true,
                }),
                cx,
            );
            dialog.set_state(
                semaphore_core::model::ReplayState::Recording {
                    session_id: "s".into(),
                },
                session(600),
                cx,
            );
            let generation = dialog
                .trim()
                .read(cx)
                .pending_snapshot()
                .expect("asked for");
            let snapshot = ReplaySnapshot {
                snapshot_id: "s".into(),
                duration_seconds: 600,
                start_ms: 0,
            };
            dialog.set_snapshot(generation, Ok(ReplaySnapshotResult::Ready { snapshot }), cx);
        })
    });
    rig.clear();
    rig
}

fn chosen(
    rig: &Rig<CaptureReplayDialog, crate::replay::CaptureEvent>,
    cx: &mut TestAppContext,
) -> (bool, bool, bool) {
    rig.with(cx, |dialog, _, cx| {
        let sound = dialog.read(cx).sound().expect("offered");
        (sound.system, sound.microphone, sound.voices)
    })
}

#[gpui_kit::test]
fn the_switches_are_tab_stops_before_the_clips_name_and_space_toggles(cx: &mut TestAppContext) {
    let rig = with_switches(cx);
    rig.with(cx, |_, window, _| window.activate_window());
    rig.click(cx, "capture-name");
    let press = |rig: &Rig<CaptureReplayDialog, crate::replay::CaptureEvent>,
                 cx: &mut TestAppContext,
                 key: &'static str| {
        rig.with(cx, move |_, window, cx| window.press(key, cx));
    };
    let back_and_press = |rig: &Rig<CaptureReplayDialog, crate::replay::CaptureEvent>,
                          cx: &mut TestAppContext| {
        press(rig, cx, "shift-tab");
        press(rig, cx, "space");
    };
    back_and_press(&rig, cx);
    assert_eq!(chosen(&rig, cx), (true, true, false));
    back_and_press(&rig, cx);
    assert_eq!(chosen(&rig, cx), (true, false, false));
    back_and_press(&rig, cx);
    assert_eq!(chosen(&rig, cx), (false, false, false));
    // Forward again, to the next switch.
    press(&rig, cx, "tab");
    press(&rig, cx, "space");
    assert_eq!(chosen(&rig, cx), (false, true, false));
    // Before the first one comes a control of the timeline: going there and back is the first
    // switch again.
    press(&rig, cx, "shift-tab");
    press(&rig, cx, "shift-tab");
    press(&rig, cx, "tab");
    press(&rig, cx, "space");
    assert_eq!(chosen(&rig, cx), (true, true, false));
}

#[gpui_kit::test]
fn a_switch_with_a_reason_is_off_limits_and_keeps_its_choice(cx: &mut TestAppContext) {
    let rig = with_switches(cx);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_sound_notes(
                SoundNotes {
                    voices_off: Some(semaphore_core::wording::NOBODY_ELSE_RECORDED),
                    ..SoundNotes::default()
                },
                cx,
            )
        })
    });
    let drawn = |rig: &Rig<CaptureReplayDialog, crate::replay::CaptureEvent>,
                 cx: &mut TestAppContext| {
        rig.with(cx, |_, window, _| {
            let switch = window.find("capture-sound-voices");
            (switch.checked(), switch.description().map(str::to_owned))
        })
    };
    let why = semaphore_core::wording::NOBODY_ELSE_RECORDED.to_owned();
    assert_eq!(drawn(&rig, cx), (Some(false), Some(why)));
    rig.click(cx, "capture-sound-voices");
    assert_eq!(chosen(&rig, cx), (true, true, true));
    // Back when it can go in again.
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_sound_notes(SoundNotes::default(), cx)
        })
    });
    assert_eq!(drawn(&rig, cx), (Some(true), None));
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_sound_notes(
                SoundNotes {
                    voices_off: Some(semaphore_core::wording::NOBODY_ELSE_RECORDED),
                    ..SoundNotes::default()
                },
                cx,
            )
        })
    });
    rig.click(cx, "capture-sound-microphone");
    assert_eq!(chosen(&rig, cx), (true, false, true));
    assert!(rig.events().iter().any(|event| matches!(
        event,
        crate::replay::CaptureEvent::SoundChanged(sound) if !sound.microphone && sound.voices
    )));
}

#[gpui_kit::test]
fn a_reload_opens_the_picture_where_it_was_playing_or_paused(cx: &mut TestAppContext) {
    let fake = opened();
    let rig = playing(cx, &fake);
    fake.clear();
    let reload = |rig: &Trimmer, cx: &mut TestAppContext, id: &str| {
        let id = id.to_owned();
        rig.with(cx, move |trim, _, cx| {
            trim.update(cx, |trim, cx| trim.reload_preview(id, cx))
        });
    };
    let seen = |rig: &Trimmer, cx: &mut TestAppContext| {
        rig.with(cx, |trim, _, cx| {
            let trim = trim.read(cx);
            let preview = trim.preview_entity().expect("open").read(cx);
            (
                trim.snapshot_id().map(str::to_owned),
                preview.playing(),
                preview.position(),
            )
        })
    };
    reload(&rig, cx, "t");
    let at = Duration::from_secs(41);
    assert_eq!(seen(&rig, cx), (Some("t".to_owned()), true, at));
    assert_eq!(
        fake.calls(),
        [
            Call::Open("replay-snapshot:t".into()),
            Call::Seek(at),
            Call::Play
        ]
    );

    rig.click(cx, "trim-play");
    emit(&rig, cx, &fake, PlayerEvent::State(PlaybackState::Paused));
    fake.clear();
    reload(&rig, cx, "u");
    assert_eq!(seen(&rig, cx), (Some("u".to_owned()), false, at));
    assert_eq!(
        fake.calls(),
        [Call::Open("replay-snapshot:u".into()), Call::Seek(at)]
    );
}

#[gpui_kit::test]
fn the_removed_line_stands_over_the_sound_switches(cx: &mut TestAppContext) {
    let rig = with_switches(cx);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_voices_removed(Some("Gone.".into()), cx)
        })
    });
    rig.with(cx, |_, window, _| {
        let top = |id: &'static str| window.find(id).bounds().top();
        assert!(top("capture-sound") < top("capture-voices-removed"));
        assert!(top("capture-voices-removed") < top("capture-sound-system"));
    });
}

#[gpui_kit::test]
fn a_chosen_destinations_picker_comes_into_view(cx: &mut TestAppContext) {
    use crate::replay::CaptureTarget;
    use crate::replay::model::PickOption;
    for (target, field) in [
        (CaptureTarget::Channel, "capture-channel"),
        (CaptureTarget::Dm, "capture-dm"),
    ] {
        // A window the dialog's body scrolls in.
        let rig = switches_in(cx, 1280., 560.);
        rig.with(cx, move |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| dialog.set_target(target, cx))
        });
        // Drawn while its list loads, then the list arrives.
        rig.with(cx, |_, window, cx| window.render_frame(cx));
        rig.with(cx, |dialog, window, cx| {
            let listed = || Some(vec![PickOption::new("c1", "#general")]);
            dialog.update(cx, |dialog, cx| {
                dialog.set_channels(listed(), window, cx);
                dialog.set_dms(listed(), window, cx);
            })
        });
        // A frame to measure it, and one scrolled.
        rig.with(cx, |_, window, cx| window.render_frame(cx));
        rig.with(cx, move |_, window, _| {
            let body = window.find("capture-body").bounds();
            let picker = window.find(field).bounds();
            assert!(
                picker.bottom() <= body.bottom(),
                "{field}: {picker:?} under {body:?}"
            );
        });
        // Capture with nothing picked: back at the top, where the line that says so is.
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| dialog.capture(cx))
        });
        rig.with(cx, |_, window, cx| window.render_frame(cx));
        rig.with(cx, move |_, window, _| {
            let body = window.find("capture-body").bounds();
            let picker = window.find(field).bounds();
            assert!(picker.bottom() > body.bottom(), "{field}: still scrolled");
        });
    }
}

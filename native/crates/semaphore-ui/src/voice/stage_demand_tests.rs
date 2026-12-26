//! The stage asks core only for the pictures it draws. A stage that stops drawing while a share
//! keeps arriving (the call view left for a channel, or the window closed to the tray or on a hidden
//! workspace) must give them back, and ask again when it draws.
//!
//! GPUI's test windows draw whenever something changed, so a hidden window can't be had here: the
//! stage leaving the window's tree is the same thing to it (no paint while frames ask for one).
//! `rig-window-hide` hides a real window.

use super::VideoPath;
use super::frames::VideoFrames;
use super::model::{
    CallViewPrefs, QualityLevel, StageMode, StreamKind, TileDemand, TileFilter, VoiceController,
    VoiceStageModel, Watch,
};
use super::stage::VoiceStage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Entity, InteractiveElement as _,
    IntoElement, Modifiers, Nv12Frame, ParentElement as _, Point, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, div, px, size,
};
use semaphore_core::model::{ParticipantView, VideoTrackView, VoiceStatus};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHARE: &str = "TR_share";

#[derive(Default)]
struct Recorder(
    Mutex<Vec<Vec<TileDemand>>>,
    Mutex<Vec<(Watch, bool)>>,
    Mutex<Vec<u32>>,
    Mutex<Vec<CallViewPrefs>>,
    Mutex<u32>,
    /// The participant menus asked for, and the Copy link presses.
    Mutex<Vec<String>>,
    Mutex<u32>,
);

impl Recorder {
    fn last(&self) -> Option<Vec<TileDemand>> {
        self.0.lock().unwrap().last().cloned()
    }

    fn all(&self) -> Vec<Vec<TileDemand>> {
        self.0.lock().unwrap().clone()
    }
}

impl VoiceController for Recorder {
    fn set_muted(&self, _: bool) {}
    fn set_deafened(&self, _: bool) {}
    fn leave(&self) {}
    fn set_video_demands(&self, demands: Vec<TileDemand>) {
        self.0.lock().unwrap().push(demands);
    }
    fn set_watching(&self, watch: Watch, on: bool) {
        self.1.lock().unwrap().push((watch, on));
    }
    fn set_screen_share_volume(&self, _: String, percent: u32) {
        self.2.lock().unwrap().push(percent);
    }
    fn remember_call_view(&self, prefs: CallViewPrefs) {
        self.3.lock().unwrap().push(prefs);
    }
    fn open_participant_menu(&self, identity: String, _: Point<gpui_kit::Pixels>) {
        self.5.lock().unwrap().push(identity);
    }
    fn copy_channel_link(&self) {
        *self.6.lock().unwrap() += 1;
    }
    fn toggle_screen_share(&self) {
        *self.4.lock().unwrap() += 1;
    }
}

/// The window's content: the stage while the call view shows, nothing while a channel does.
struct Host {
    stage: Entity<VoiceStage>,
    shown: bool,
    /// What has the focus before a fill, as the app's root does.
    focus: gpui_kit::FocusHandle,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .children(self.shown.then(|| self.stage.clone()))
    }
}

struct Open {
    window: AnyWindowHandle,
    host: Entity<Host>,
    frames: Arc<VideoFrames>,
    recorder: Arc<Recorder>,
}

impl Open {
    fn show_stage(&self, cx: &mut TestAppContext, shown: bool) {
        cx.update(|cx| {
            self.host.update(cx, |host, cx| {
                host.shown = shown;
                cx.notify();
            })
        });
        draw(cx, self.window);
    }
}

fn sharing() -> VoiceStageModel {
    let mut model = VoiceStageModel::default();
    model.voice.status = VoiceStatus::Connected;
    model.voice.local.may_speak = true;
    model.voice.participants = vec![ParticipantView {
        identity: "pri".into(),
        screen_share: Some(VideoTrackView {
            track_sid: SHARE.into(),
            width: 1920,
            height: 1080,
        }),
        volume_percent: 100,
        screen_share_volume_percent: 100,
        ..Default::default()
    }];
    model.watched.insert(Watch::new("pri", StreamKind::Screen));
    model
}

fn open(cx: &mut TestAppContext) -> Open {
    open_with(cx, sharing())
}

fn open_with(cx: &mut TestAppContext, model: VoiceStageModel) -> Open {
    open_sized(cx, model, 1000., 700.)
}

fn open_sized(cx: &mut TestAppContext, model: VoiceStageModel, width: f32, height: f32) -> Open {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::kit::set_reduced_motion(true, cx);
    });
    let recorder = Arc::new(Recorder::default());
    let controller = recorder.clone();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Point::default(),
            size: size(px(width), px(height)),
        })),
        ..Default::default()
    };
    let (window, host, frames) = cx.update(|cx| {
        let mut made = None;
        let handle = gpui_kit::open_window(options, cx, |window, cx| {
            let frames = VideoFrames::with_path(window, VideoPath::RgbaFallback);
            let stage = cx.new(|cx| VoiceStage::new(model, frames.clone(), controller, window, cx));
            let host = cx.new(|cx| Host {
                stage,
                shown: true,
                focus: cx.focus_handle(),
            });
            made = Some((host.clone(), frames));
            host
        })
        .expect("window");
        let (host, frames) = made.expect("built");
        (handle.0, host, frames)
    });
    Open {
        window,
        host,
        frames,
        recorder,
    }
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .expect("window");
    cx.run_until_parked();
}

/// The platform's frame for the window: its next-frame callbacks, then a draw.
fn tick(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        window.simulate_next_frame(cx);
    })
    .expect("window");
    draw(cx, window);
}

fn frame_arrives(frames: &VideoFrames) {
    let (y, uv) = ([90u8; 64], [128u8; 32]);
    frames.push(
        SHARE,
        &Nv12Frame {
            width: 8,
            height: 8,
            y: &y,
            y_stride: 8,
            uv: &uv,
            uv_stride: 8,
        },
    );
}

fn asks_for_the_share(demands: &[TileDemand]) -> bool {
    demands.iter().any(|demand| demand.track_sid == SHARE)
}

#[gpui_kit::test]
fn a_stage_that_stops_drawing_gives_its_pictures_back(cx: &mut TestAppContext) {
    let open = open(cx);
    draw(cx, open.window);
    assert!(
        open.recorder.last().is_some_and(|d| asks_for_the_share(&d)),
        "the drawn stage asks for the share: {:?}",
        open.recorder.all()
    );

    // The stage leaves the window: frames keep coming at 30 a second, and nothing paints them.
    open.show_stage(cx, false);
    // 1.5 s with no frame from the platform is no evidence: a window can be late.
    for _ in 0..45 {
        frame_arrives(&open.frames);
        cx.executor().advance_clock(Duration::from_millis(33));
        cx.run_until_parked();
    }
    assert!(
        open.recorder.last().is_some_and(|d| asks_for_the_share(&d)),
        "a late window keeps its pictures: {:?}",
        open.recorder.all()
    );
    // The window draws a frame, and the stage isn't in it.
    tick(cx, open.window);
    frame_arrives(&open.frames);
    cx.executor().advance_clock(Duration::from_millis(33));
    cx.run_until_parked();
    assert_eq!(
        open.recorder.last(),
        Some(Vec::new()),
        "a stage left out of the window's frame asks for nothing"
    );

    // Shown again: its next draw asks for the share again.
    open.show_stage(cx, true);
    assert!(
        open.recorder.last().is_some_and(|d| asks_for_the_share(&d)),
        "{:?}",
        open.recorder.all()
    );
}

#[gpui_kit::test]
fn a_stage_that_draws_its_frames_keeps_them(cx: &mut TestAppContext) {
    let open = open(cx);
    draw(cx, open.window);
    for _ in 0..90 {
        frame_arrives(&open.frames);
        cx.executor().advance_clock(Duration::from_millis(33));
        tick(cx, open.window);
    }
    assert!(
        open.recorder.all().iter().all(|d| asks_for_the_share(d)),
        "a drawing stage never gives its pictures back: {:?}",
        open.recorder.all()
    );
}

/// The wiring every view's loop goes through, on a real (test) window: the window's visibility, and
/// its next frame.
#[gpui_kit::test]
fn watch_reads_the_window(cx: &mut TestAppContext) {
    use super::demands::{self, DemandKeeper};
    use gpui_kit::WindowVisibility;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Empty;
    impl Render for Empty {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }
    let share = TileDemand {
        track_sid: SHARE.into(),
        width_px: 640,
        height_px: 360,
        focused: true,
    };
    let window = cx
        .update(|cx| gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Empty)))
        .expect("window")
        .0;
    let keeper: Rc<RefCell<DemandKeeper>> = Rc::default();
    let now = cx.executor().now();
    let watch = |cx: &mut TestAppContext, arrived: bool| {
        cx.update_window(window, |_, window, _| {
            demands::watch(&keeper, arrived, now, window)
        })
        .expect("window")
    };

    // Visible, no frame yet: kept.
    keeper.borrow_mut().painted(vec![share.clone()]);
    assert_eq!(watch(cx, true), None);
    // The window's next frame comes, and the view isn't in it: given back.
    cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx))
        .expect("window");
    assert_eq!(watch(cx, false), Some(Vec::new()));

    // A hidden window gives them back at once.
    keeper.borrow_mut().painted(vec![share]);
    cx.simulate_window_visibility_change(window, WindowVisibility::Hidden);
    cx.run_until_parked();
    assert_eq!(watch(cx, true), Some(Vec::new()));
}

fn click(cx: &mut TestAppContext, open: &Open, id: &'static str) {
    let at = cx
        .update_window(open.window, |_, window, _| {
            window.find(id).bounds().center()
        })
        .expect("window");
    let mut vcx = VisualTestContext::from_window(open.window, cx);
    vcx.simulate_click(at, Modifiers::default());
    vcx.run_until_parked();
    draw(cx, open.window);
}

fn stage_of(open: &Open, cx: &mut TestAppContext) -> Entity<VoiceStage> {
    cx.update(|cx| open.host.read(cx).stage.clone())
}

/// The web's `autoSubscribe: false`: a share nobody watched is a Watch tile, never asked for;
/// pressing it asks the app to watch it.
#[gpui_kit::test]
fn an_unwatched_share_is_never_asked_for_and_pressing_it_watches(cx: &mut TestAppContext) {
    let mut model = sharing();
    model.watched.clear();
    let open = open_with(cx, model);
    draw(cx, open.window);
    frame_arrives(&open.frames);
    tick(cx, open.window);
    assert!(
        open.recorder.all().iter().all(|d| !asks_for_the_share(d)),
        "nothing asked for: {:?}",
        open.recorder.all()
    );
    click(cx, &open, "tile-pri-screen");
    assert_eq!(
        open.recorder.1.lock().unwrap().clone(),
        [(Watch::new("pri", StreamKind::Screen), true)]
    );
}

/// A watched share stays on the grid (a share forces no layout); a click spotlights it, another
/// goes back to the grid.
#[gpui_kit::test]
fn a_click_spotlights_and_a_second_goes_back_to_the_grid(cx: &mut TestAppContext) {
    let open = open(cx);
    draw(cx, open.window);
    let stage = stage_of(&open, cx);
    assert_eq!(cx.update(|cx| stage.read(cx).view().mode), StageMode::Grid);
    click(cx, &open, "tile-pri-screen");
    assert_eq!(
        cx.update(|cx| stage.read(cx).view().mode),
        StageMode::Spotlight
    );
    click(cx, &open, "tile-pri-screen");
    assert_eq!(cx.update(|cx| stage.read(cx).view().mode), StageMode::Grid);
}

/// Stop watching on the tile asks the app to stop; Fill covers the window and Esc leaves it.
#[gpui_kit::test]
fn stop_watching_and_fill_then_escape(cx: &mut TestAppContext) {
    let open = open(cx);
    draw(cx, open.window);
    focus_root(cx, &open);
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.set_hovered(Some("pri-screen".into()), cx)
        })
    });
    draw(cx, open.window);
    click(cx, &open, "tile-pri-screen-unwatch");
    assert_eq!(
        open.recorder.1.lock().unwrap().clone(),
        [(Watch::new("pri", StreamKind::Screen), false)]
    );
    assert_eq!(
        {
            let stage = stage_of(&open, cx);
            cx.update(|cx| stage.read(cx).view().mode)
        },
        StageMode::Grid,
        "the button's click isn't the tile's"
    );
    click(cx, &open, "tile-pri-screen-fill");
    assert_eq!(
        cx.update(|cx| stage.read(cx).view().fill.clone()),
        Some("pri-screen".into())
    );
    let bounds = cx
        .update_window(open.window, |_, window, _| {
            window.find("voice-fill").bounds()
        })
        .expect("window");
    assert_eq!(bounds.size, size(px(1000.), px(700.)), "the whole window");
    let mut vcx = VisualTestContext::from_window(open.window, cx);
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert_eq!(cx.update(|cx| stage.read(cx).view().fill.clone()), None);
    assert!(
        root_focused(cx, &open),
        "the focus goes back to the root, so push to talk hears its key"
    );
}

fn focus_root(cx: &mut TestAppContext, open: &Open) {
    let focus = cx.update(|cx| open.host.read(cx).focus.clone());
    cx.update_window(open.window, |_, window, cx| window.focus(&focus, cx))
        .expect("window");
    draw(cx, open.window);
    assert!(
        root_focused(cx, open),
        "the root has the focus to begin with"
    );
}

fn root_focused(cx: &mut TestAppContext, open: &Open) -> bool {
    let focus = cx.update(|cx| open.host.read(cx).focus.clone());
    cx.update_window(open.window, |_, window, _| focus.is_focused(window))
        .expect("window")
}

fn set_model(cx: &mut TestAppContext, open: &Open, model: VoiceStageModel) {
    let stage = stage_of(open, cx);
    cx.update(|cx| stage.update(cx, |stage, cx| stage.set_model(model, cx)));
    draw(cx, open.window);
    cx.run_until_parked();
    draw(cx, open.window);
}

/// The filled share stops: the fill goes (it doesn't come back when the share is watched again),
/// and so does the focus it took.
#[gpui_kit::test]
fn a_fill_whose_picture_goes_is_left(cx: &mut TestAppContext) {
    let open = open(cx);
    draw(cx, open.window);
    focus_root(cx, &open);
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.set_hovered(Some("pri-screen".into()), cx)
        })
    });
    draw(cx, open.window);
    click(cx, &open, "tile-pri-screen-fill");
    assert!(cx.update(|cx| stage.read(cx).view().fill.is_some()));
    let mut stopped = sharing();
    stopped.voice.participants[0].screen_share = None;
    set_model(cx, &open, stopped);
    assert_eq!(cx.update(|cx| stage.read(cx).view().fill.clone()), None);
    assert!(root_focused(cx, &open), "the focus went back");
    set_model(cx, &open, sharing());
    assert_eq!(
        cx.update(|cx| stage.read(cx).view().fill.clone()),
        None,
        "sharing again doesn't fill the window by itself"
    );
}

/// Core's `join_room` moves straight from one room to another: the layout, the pin, what you hid
/// and the fill all start over, as a leave does.
#[gpui_kit::test]
fn moving_to_another_room_starts_the_view_over(cx: &mut TestAppContext) {
    use semaphore_core::model::VoiceRoom;
    let mut in_a = sharing();
    in_a.voice.room = Some(VoiceRoom::Channel {
        channel_id: "a".into(),
        community_id: None,
    });
    let open = open_with(cx, in_a.clone());
    draw(cx, open.window);
    let stage = stage_of(&open, cx);
    let mut view = super::model::StageView::default();
    view.pin("pri-screen");
    view.hide_camera = true;
    cx.update(|cx| stage.update(cx, |stage, cx| stage.set_view(view.clone(), cx)));
    set_model(cx, &open, in_a.clone());
    assert_eq!(
        cx.update(|cx| stage.read(cx).view().clone()),
        view,
        "same room: kept"
    );
    let mut in_b = in_a;
    in_b.voice.room = Some(VoiceRoom::Channel {
        channel_id: "b".into(),
        community_id: None,
    });
    set_model(cx, &open, in_b);
    assert_eq!(
        cx.update(|cx| stage.read(cx).view().clone()),
        super::model::StageView::default()
    );
}

// ---- The screen share's volume on its tile, and your own hidden tile. ----

fn sharing_at(percent: u32) -> VoiceStageModel {
    let mut model = sharing();
    model.voice.participants[0].screen_share_audio = true;
    model.voice.participants[0].screen_share_volume_percent = percent;
    model
}

fn volumes(open: &Open) -> Vec<u32> {
    open.recorder.2.lock().unwrap().clone()
}

fn emit_slider(
    cx: &mut TestAppContext,
    open: &Open,
    event: gpui_kit::component::slider::SliderEvent,
) {
    let stage = stage_of(open, cx);
    let slider = cx
        .update(|cx| stage.read(cx).volume_slider_state())
        .expect("the slider is open");
    cx.update(|cx| slider.update(cx, |_, cx| cx.emit(event)));
    draw(cx, open.window);
}

/// A drag down to 0 mutes from where the drag began, and the speaker brings that back.
#[gpui_kit::test]
fn a_drag_to_0_then_the_speaker_gives_back_the_volume_before(cx: &mut TestAppContext) {
    use gpui_kit::component::slider::{SliderEvent, SliderValue};
    let open = open_with(cx, sharing_at(140));
    draw(cx, open.window);
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.set_volume_hover(Some("pri".into()), cx)
        })
    });
    draw(cx, open.window);
    emit_slider(cx, &open, SliderEvent::Change(SliderValue::Single(70.)));
    emit_slider(cx, &open, SliderEvent::Change(SliderValue::Single(0.)));
    emit_slider(cx, &open, SliderEvent::Release(SliderValue::Single(0.)));
    // Core echoes what the tile sent, out of step with the drag.
    set_model(cx, &open, sharing_at(70));
    set_model(cx, &open, sharing_at(0));
    click(cx, &open, "tile-pri-screen-volume");
    assert_eq!(volumes(&open), [70, 0, 140]);
}

/// The participant menu changed the volume after the tile's mute: the speaker no longer brings
/// back the old one. An echo of the tile's own mute keeps it.
#[gpui_kit::test]
fn a_volume_set_elsewhere_forgets_the_one_before_the_mute(cx: &mut TestAppContext) {
    let open = open_with(cx, sharing_at(140));
    draw(cx, open.window);
    click(cx, &open, "tile-pri-screen-volume");
    set_model(cx, &open, sharing_at(0));
    click(cx, &open, "tile-pri-screen-volume");
    assert_eq!(volumes(&open), [0, 140], "the echo of the mute kept it");
    set_model(cx, &open, sharing_at(140));
    click(cx, &open, "tile-pri-screen-volume");
    set_model(cx, &open, sharing_at(0));
    // The menu: 50, then 0.
    set_model(cx, &open, sharing_at(50));
    set_model(cx, &open, sharing_at(0));
    click(cx, &open, "tile-pri-screen-volume");
    assert_eq!(volumes(&open), [0, 140, 0, 100], "not the stale 140");
}

/// The speaker is a Tab stop even while it isn't drawn; with the focus, the arrows, Home and End
/// set the volume, and its name says what it is.
#[gpui_kit::test]
fn the_speaker_takes_keys_and_says_its_volume(cx: &mut TestAppContext) {
    use gpui_kit::test::TestQueryExt as _;
    let open = open_with(cx, sharing_at(140));
    draw(cx, open.window);
    let stage = stage_of(&open, cx);
    let focus = cx
        .update(|cx| stage.read(cx).volume_focus_of("pri"))
        .expect("a focus for the speaker");
    cx.update_window(open.window, |_, window, cx| window.focus(&focus, cx))
        .expect("window");
    draw(cx, open.window);
    let named = |cx: &mut TestAppContext, label: &str| {
        cx.update_window(open.window, |_, window, _| {
            window.try_find_by_label(label).is_some()
        })
        .expect("window")
    };
    assert!(named(cx, "Screen volume, 140%. Mute"));
    let mut vcx = VisualTestContext::from_window(open.window, cx);
    vcx.simulate_keystrokes("right");
    vcx.simulate_keystrokes("end");
    vcx.simulate_keystrokes("home");
    vcx.run_until_parked();
    assert_eq!(volumes(&open), [150, 200, 0]);
    set_model(cx, &open, sharing_at(0));
    assert!(named(cx, "Screen volume, muted. Unmute"));
}

fn me_with(camera: bool, screen: bool) -> ParticipantView {
    ParticipantView {
        identity: "me".into(),
        is_self: true,
        camera: camera.then(|| VideoTrackView {
            track_sid: "TR_me".into(),
            width: 1280,
            height: 720,
        }),
        screen_share: screen.then(|| VideoTrackView {
            track_sid: "TR_me_screen".into(),
            width: 1920,
            height: 1080,
        }),
        ..Default::default()
    }
}

fn with_me(me: ParticipantView) -> VoiceStageModel {
    let mut model = sharing();
    model.voice.participants.insert(0, me);
    model
}

fn has(cx: &mut TestAppContext, open: &Open, id: &'static str) -> bool {
    cx.update_window(open.window, |_, window, _| window.try_find(id).is_some())
        .expect("window")
}

fn set_view(cx: &mut TestAppContext, open: &Open, view: super::model::StageView) {
    let stage = stage_of(open, cx);
    cx.update(|cx| stage.update(cx, |stage, cx| stage.set_view(view, cx)));
    draw(cx, open.window);
}

fn view_of(cx: &mut TestAppContext, open: &Open) -> super::model::StageView {
    let stage = stage_of(open, cx);
    cx.update(|cx| stage.read(cx).view().clone())
}

/// Your hidden camera leaves the grid for the toolbar's pill, and Show brings it back.
#[gpui_kit::test]
fn the_hidden_camera_pill_shows_and_show_brings_it_back(cx: &mut TestAppContext) {
    let open = open_with(cx, with_me(me_with(true, false)));
    draw(cx, open.window);
    assert!(has(cx, &open, "tile-me-camera") && !has(cx, &open, "voice-self-hidden-camera"));
    let view = super::model::StageView {
        hide_camera: true,
        ..Default::default()
    };
    set_view(cx, &open, view);
    assert!(!has(cx, &open, "tile-me-camera") && has(cx, &open, "voice-self-hidden-camera"));
    assert!(!has(cx, &open, "voice-self-hidden-screen"));
    click(cx, &open, "voice-self-show-camera");
    assert!(has(cx, &open, "tile-me-camera") && !has(cx, &open, "voice-self-hidden-camera"));
    assert_eq!(view_of(cx, &open), super::model::StageView::default());
}

/// Each pill brings back only its own stream: hiding both leaves two pills, and Show on one
/// leaves the other hidden.
#[gpui_kit::test]
fn each_hidden_pill_restores_only_its_own_stream(cx: &mut TestAppContext) {
    let open = open_with(cx, with_me(me_with(true, true)));
    draw(cx, open.window);
    assert!(has(cx, &open, "tile-me-camera") && has(cx, &open, "tile-me-screen"));
    let view = super::model::StageView {
        hide_camera: true,
        hide_screen: true,
        ..Default::default()
    };
    set_view(cx, &open, view);
    assert!(!has(cx, &open, "tile-me-camera") && !has(cx, &open, "tile-me-screen"));
    assert!(
        has(cx, &open, "voice-self-hidden-camera") && has(cx, &open, "voice-self-hidden-screen")
    );
    click(cx, &open, "voice-self-show-screen");
    assert!(has(cx, &open, "tile-me-screen") && !has(cx, &open, "tile-me-camera"));
    assert!(
        has(cx, &open, "voice-self-hidden-camera") && !has(cx, &open, "voice-self-hidden-screen")
    );
    let view = view_of(cx, &open);
    assert!(view.hide_camera && !view.hide_screen);
    click(cx, &open, "voice-self-show-camera");
    assert!(has(cx, &open, "tile-me-camera") && has(cx, &open, "tile-me-screen"));
}

/// Your own screen is a tile that is asked for like any other, with Hide and Stop sharing; Stop
/// sharing asks the app, and Hide leaves the pill.
#[gpui_kit::test]
fn your_own_screen_is_a_tile_with_hide_and_stop_sharing(cx: &mut TestAppContext) {
    let open = open_with(cx, with_me(me_with(false, true)));
    draw(cx, open.window);
    assert!(has(cx, &open, "tile-me-screen"));
    assert!(
        !has(cx, &open, "voice-self-share"),
        "the floating preview is gone"
    );
    assert!(
        open.recorder
            .last()
            .is_some_and(|demands| demands.iter().any(|d| d.track_sid == "TR_me_screen")),
        "its tile asks for the preview: {:?}",
        open.recorder.last()
    );
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.set_hovered(Some("me-screen".into()), cx)
        })
    });
    draw(cx, open.window);
    assert!(has(cx, &open, "tile-me-screen-unwatch") && has(cx, &open, "voice-stop-share"));
    click(cx, &open, "voice-stop-share");
    assert_eq!(*open.recorder.4.lock().unwrap(), 1);
    click(cx, &open, "tile-me-screen-unwatch");
    assert!(!has(cx, &open, "tile-me-screen") && has(cx, &open, "voice-self-hidden-screen"));
    // Hidden, the preview isn't asked for.
    assert!(
        open.recorder
            .last()
            .is_some_and(|demands| demands.iter().all(|d| d.track_sid != "TR_me_screen")),
        "{:?}",
        open.recorder.last()
    );
}

/// At 480x360 the layout buttons and the switch are still there, and so is the strip.
#[gpui_kit::test]
fn the_toolbar_is_there_in_a_small_window(cx: &mut TestAppContext) {
    let open = open_sized(cx, with_me(me_with(true, false)), 480., 360.);
    draw(cx, open.window);
    for id in [
        "voice-filter-sharing",
        "voice-layout-grid",
        "voice-layout-sidebar",
        "voice-layout-spotlight",
    ] {
        assert!(has(cx, &open, id), "{id}");
    }
    click(cx, &open, "voice-layout-sidebar");
    assert_eq!(view_of(cx, &open).mode, StageMode::Sidebar);
    // The strip is narrower than the desktop's 200 px, so the large tile gets the room.
    let strip = cx
        .update_window(open.window, |_, window, _| {
            window.find("voice-strip").bounds().size.width
        })
        .expect("window");
    assert!(f32::from(strip) <= 120.5, "{strip:?}");
}

/// The layout buttons and the switch go to the app; a tile click doesn't; a call's start and a
/// stream opened from outside follow the layout last chosen.
#[gpui_kit::test]
fn the_choices_are_remembered_and_streams_open_in_the_layout_chosen(cx: &mut TestAppContext) {
    let open = open_with(cx, with_me(me_with(true, false)));
    draw(cx, open.window);
    click(cx, &open, "tile-pri-screen");
    assert!(
        open.recorder.3.lock().unwrap().is_empty(),
        "a tile click isn't saved"
    );
    click(cx, &open, "voice-layout-sidebar");
    click(cx, &open, "voice-filter-sharing");
    let saved = open.recorder.3.lock().unwrap().clone();
    assert_eq!(
        saved,
        [
            CallViewPrefs {
                layout: StageMode::Sidebar,
                tiles: TileFilter::Everyone
            },
            CallViewPrefs {
                layout: StageMode::Sidebar,
                tiles: TileFilter::Sharing
            },
        ]
    );
    // From outside the call view: in Sidebar, large.
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.focus_stream(&Watch::new("pri", StreamKind::Screen), cx)
        })
    });
    let view = view_of(cx, &open);
    assert_eq!(
        (view.mode, view.pinned.as_deref()),
        (StageMode::Sidebar, Some("pri-screen"))
    );
    // Leaving the call keeps what was chosen, and nothing else.
    let mut gone = with_me(me_with(true, false));
    gone.voice.status = VoiceStatus::Disconnected;
    set_model(cx, &open, gone);
    let view = view_of(cx, &open);
    assert_eq!(view.prefs.tiles, TileFilter::Sharing);
    assert_eq!((view.mode, view.pinned), (StageMode::Sidebar, None));
    // The app hands saved choices to a new stage.
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.set_prefs(CallViewPrefs::default(), cx)
        })
    });
    assert_eq!(view_of(cx, &open), super::model::StageView::default());
}

/// With the switch on, the person with no picture has no tile; it comes back when it is off.
#[gpui_kit::test]
fn the_switch_drops_avatars_from_the_stage(cx: &mut TestAppContext) {
    let mut model = with_me(me_with(true, false));
    model.voice.participants.push(ParticipantView {
        identity: "quiet".into(),
        ..Default::default()
    });
    let open = open_with(cx, model);
    draw(cx, open.window);
    assert!(has(cx, &open, "tile-quiet-avatar"));
    click(cx, &open, "voice-filter-sharing");
    assert!(!has(cx, &open, "tile-quiet-avatar") && has(cx, &open, "tile-me-camera"));
    click(cx, &open, "voice-filter-sharing");
    assert!(has(cx, &open, "tile-quiet-avatar"));
}

fn stage_hovered(cx: &mut TestAppContext, open: &Open) -> Option<String> {
    let stage = stage_of(open, cx);
    cx.update(|cx| stage.read(cx).hovered().map(str::to_owned))
}

/// Seven people, each sharing a screen they all watch.
fn seven_sharing() -> VoiceStageModel {
    let mut model = VoiceStageModel::default();
    model.voice.status = VoiceStatus::Connected;
    model.voice.local.may_speak = true;
    for id in ["a", "b", "c", "d", "e", "f", "g"] {
        model.voice.participants.push(ParticipantView {
            identity: id.into(),
            screen_share: Some(VideoTrackView {
                track_sid: format!("TR_{id}"),
                width: 1920,
                height: 1080,
            }),
            ..Default::default()
        });
        model.watched.insert(Watch::new(id, StreamKind::Screen));
    }
    model
}

/// On a phone with a long list, a stream opened from outside is scrolled to (so its picture is
/// asked for), once: the person's own scrolling afterwards is left alone.
#[gpui_kit::test]
fn a_stream_opened_on_a_phone_list_scrolls_into_view_once(cx: &mut TestAppContext) {
    let open = open_sized(cx, seven_sharing(), 390., 844.);
    draw(cx, open.window);
    let asks = |open: &Open, sid: &str| {
        open.recorder
            .last()
            .is_some_and(|demands| demands.iter().any(|d| d.track_sid == sid))
    };
    assert!(
        asks(&open, "TR_a") && !asks(&open, "TR_g"),
        "{:?}",
        open.recorder.last()
    );
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.focus_stream(&Watch::new("g", StreamKind::Screen), cx)
        })
    });
    draw(cx, open.window);
    draw(cx, open.window);
    assert!(asks(&open, "TR_g"), "{:?}", open.recorder.last());
    // The person scrolls back up: later draws leave them there.
    let scroll = cx.update(|cx| stage.read(cx).compact_scroll());
    scroll.set_offset(Point::default());
    draw(cx, open.window);
    draw(cx, open.window);
    assert_eq!(scroll.offset(), Point::default());
    assert!(
        asks(&open, "TR_a") && !asks(&open, "TR_g"),
        "{:?}",
        open.recorder.last()
    );
}

/// Your own screen's Hide and Stop sharing are Tab stops although the tile isn't hovered.
#[gpui_kit::test]
fn tab_reaches_hide_on_your_own_screen_and_enter_hides_it(cx: &mut TestAppContext) {
    let open = open_with(cx, with_me(me_with(false, true)));
    draw(cx, open.window);
    let stage = stage_of(&open, cx);
    let focus = cx.update(|cx| stage.read(cx).own_hide_focus());
    let mut reached = false;
    for _ in 0..30 {
        let found = cx
            .update_window(open.window, |_, window, cx| {
                window.focus_next(cx);
                focus.contains_focused(window, cx)
            })
            .expect("window");
        draw(cx, open.window);
        if found {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab never reached Hide");
    cx.update_window(open.window, |_, window, cx| {
        window.activate_window();
        window.press("enter", cx)
    })
    .expect("window");
    draw(cx, open.window);
    assert!(!has(cx, &open, "tile-me-screen") && has(cx, &open, "voice-self-hidden-screen"));
}

/// Hide your screen and show it again with the pointer elsewhere: its buttons don't come back
/// showing by themselves.
#[gpui_kit::test]
fn a_tile_that_goes_away_forgets_the_pointer(cx: &mut TestAppContext) {
    let open = open_with(cx, with_me(me_with(true, true)));
    draw(cx, open.window);
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.set_hovered(Some("me-screen".into()), cx)
        })
    });
    draw(cx, open.window);
    assert_eq!(stage_hovered(cx, &open).as_deref(), Some("me-screen"));
    let hidden = super::model::StageView {
        hide_screen: true,
        ..Default::default()
    };
    set_view(cx, &open, hidden);
    assert_eq!(stage_hovered(cx, &open), None);
    set_view(cx, &open, super::model::StageView::default());
    assert_eq!(stage_hovered(cx, &open), None);
}

#[gpui_kit::test]
fn moving_to_another_room_forgets_the_pointer(cx: &mut TestAppContext) {
    use semaphore_core::model::VoiceRoom;
    let room = |id: &str| {
        Some(VoiceRoom::Channel {
            channel_id: id.into(),
            community_id: None,
        })
    };
    let mut in_a = sharing();
    in_a.voice.room = room("a");
    let open = open_with(cx, in_a.clone());
    draw(cx, open.window);
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.set_hovered(Some("pri-screen".into()), cx)
        })
    });
    // The same stream is in the next room, so only the room change can drop it.
    let mut in_b = in_a;
    in_b.voice.room = room("b");
    set_model(cx, &open, in_b);
    assert_eq!(stage_hovered(cx, &open), None);
}

/// On a phone-width window in Sidebar the strip's tiles are their pictures: a mark or button at a
/// tile's top left sits on the picture (not above it, against the 120 px slot), and the picture
/// never outgrows the slot, in a wider portrait window too.
#[gpui_kit::test]
fn a_strip_tiles_buttons_sit_on_its_picture_in_a_portrait_window(cx: &mut TestAppContext) {
    for (width, height) in [(390., 844.), (700., 900.)] {
        let open = open_sized(cx, seven_sharing(), width, height);
        draw(cx, open.window);
        click(cx, &open, "voice-layout-sidebar");
        draw(cx, open.window);
        let stage = stage_of(&open, cx);
        for key in ["b-screen", "c-screen"] {
            cx.update(|cx| stage.update(cx, |stage, cx| stage.set_hovered(Some(key.into()), cx)));
            draw(cx, open.window);
            let (media, button) = cx
                .update_window(open.window, |_, window, _| {
                    (
                        window.find(format!("tile-{key}-media")).bounds(),
                        window.find(format!("tile-{key}-unwatch")).bounds(),
                    )
                })
                .expect("window");
            let at = format!("{width}x{height} {key}: {media:?} {button:?}");
            assert!(
                f32::from(media.size.height) <= 120.5,
                "taller than its slot, {at}"
            );
            assert!(
                button.top() >= media.top(),
                "the button is above the picture, {at}"
            );
            assert!(button.left() >= media.left(), "{at}");
            assert!(button.bottom() <= media.bottom(), "{at}");
        }
    }
}

/// Someone else's share, not watched: `name`'s tile is its Watch tile.
fn with_sharer(model: &mut VoiceStageModel, name: &str) {
    model.voice.participants.push(ParticipantView {
        identity: name.into(),
        screen_share: Some(VideoTrackView {
            track_sid: format!("TR_{name}"),
            width: 1920,
            height: 1080,
        }),
        volume_percent: 100,
        screen_share_volume_percent: 100,
        ..Default::default()
    });
}

/// Spotlight on `pri`'s watched share, with `others` sharing out of sight.
fn spotlit_with(cx: &mut TestAppContext, others: &[&str]) -> Open {
    let mut model = sharing();
    for name in others {
        with_sharer(&mut model, name);
    }
    let open = open_with(cx, model);
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.set_view(
                super::StageView {
                    mode: StageMode::Spotlight,
                    spotlit: Some("pri-screen".into()),
                    ..Default::default()
                },
                cx,
            )
        })
    });
    draw(cx, open.window);
    open
}

fn found(cx: &mut TestAppContext, open: &Open, id: &'static str) -> usize {
    cx.update_window(open.window, |_, window, _| window.find_all(id).len())
        .expect("window")
}

/// Spotlight shows one tile, so a share that starts out of sight is said over the stage, and Watch
/// there puts that share alone on it.
#[gpui_kit::test]
fn spotlight_says_a_new_share_started_and_watch_opens_it(cx: &mut TestAppContext) {
    let open = spotlit_with(cx, &["ann"]);
    assert_eq!(found(cx, &open, "voice-offer-ann-screen"), 1);
    assert_eq!(
        found(cx, &open, "voice-offer-pri-screen"),
        0,
        "not the one on stage"
    );
    click(cx, &open, "voice-offer-watch-ann-screen");
    assert_eq!(
        open.recorder.1.lock().unwrap().clone(),
        [(Watch::new("ann", StreamKind::Screen), true)]
    );
    let stage = stage_of(&open, cx);
    let view = cx.update(|cx| stage.read(cx).view().clone());
    assert_eq!(view.mode, StageMode::Spotlight);
    assert_eq!(view.spotlit.as_deref(), Some("ann-screen"));
}

/// Dismiss stays dismissed for that share, and a share that ends and starts again is a new one.
#[gpui_kit::test]
fn a_dismissed_share_stays_dismissed_until_it_ends(cx: &mut TestAppContext) {
    let open = spotlit_with(cx, &["ann"]);
    click(cx, &open, "voice-offer-dismiss-ann-screen");
    assert_eq!(found(cx, &open, "voice-offer-ann-screen"), 0);
    assert!(
        open.recorder.1.lock().unwrap().is_empty(),
        "dismissing watches nothing"
    );
    // The same share, the model refreshed: still dismissed.
    let mut same = sharing();
    with_sharer(&mut same, "ann");
    set_model(cx, &open, same);
    assert_eq!(found(cx, &open, "voice-offer-ann-screen"), 0);
    // It ends: the row is gone, and the next share by Ann is offered again.
    set_model(cx, &open, sharing());
    let mut again = sharing();
    with_sharer(&mut again, "ann");
    set_model(cx, &open, again);
    assert_eq!(found(cx, &open, "voice-offer-ann-screen"), 1);
}

/// Two rows at most, then "and N more", which opens the grid; nothing of it in the grid.
#[gpui_kit::test]
fn past_two_shares_it_says_and_n_more_which_opens_the_grid(cx: &mut TestAppContext) {
    let open = spotlit_with(cx, &["ann", "bea", "cy", "dee"]);
    assert_eq!(found(cx, &open, "voice-offer-ann-screen"), 1);
    assert_eq!(found(cx, &open, "voice-offer-bea-screen"), 1);
    assert_eq!(found(cx, &open, "voice-offer-cy-screen"), 0);
    assert_eq!(found(cx, &open, "voice-offers-more"), 1);
    click(cx, &open, "voice-offers-all");
    let stage = stage_of(&open, cx);
    assert_eq!(cx.update(|cx| stage.read(cx).view().mode), StageMode::Grid);
    for id in ["voice-offer-ann-screen", "voice-offers-more"] {
        assert_eq!(found(cx, &open, id), 0, "{id} is Spotlight's");
    }
}

/// Spotlight on a share nobody else shares over: nothing is said.
#[gpui_kit::test]
fn spotlight_with_nothing_out_of_sight_says_nothing(cx: &mut TestAppContext) {
    let open = spotlit_with(cx, &[]);
    assert_eq!(found(cx, &open, "voice-spotlight-offers-bar"), 0);
}

/// The green ring follows the person: on their tile while their camera is unwatched too, never
/// on a share.
#[gpui_kit::test]
fn the_speaking_ring_is_on_an_unwatched_camera_and_never_on_a_share(cx: &mut TestAppContext) {
    let mut model = sharing();
    model.watched.clear();
    model.voice.participants[0].speaking = true;
    // Their camera is on, unwatched: a "Click to watch" tile, and they are talking.
    model.voice.participants[0].camera = Some(VideoTrackView {
        track_sid: "TR_cam".into(),
        width: 640,
        height: 480,
    });
    let open = open_with(cx, model);
    draw(cx, open.window);
    // Two tiles of the same speaker: the camera's wears the ring, the share's does not.
    assert_eq!(found(cx, &open, "media-speaking-ring"), 1);
}

/// Deafened: the speaker does nothing, by pointer or keys, and no slider opens.
#[gpui_kit::test]
fn a_shares_volume_is_off_while_deafened(cx: &mut TestAppContext) {
    let mut model = sharing_at(140);
    model.voice.deafened = true;
    let open = open_with(cx, model);
    draw(cx, open.window);
    let stage = stage_of(&open, cx);
    cx.update(|cx| {
        stage.update(cx, |stage, cx| {
            stage.set_volume_hover(Some("pri".into()), cx)
        })
    });
    draw(cx, open.window);
    assert!(cx.update(|cx| stage.read(cx).volume_slider_state().is_none()));
    click(cx, &open, "tile-pri-screen-volume");
    assert_eq!(volumes(&open), [] as [u32; 0]);
}

#[gpui_kit::test]
fn a_tiles_bars_say_what_they_are(cx: &mut TestAppContext) {
    let mut model = sharing();
    model.watched.clear();
    model.voice.participants[0].user.username = "Pri".into();
    model.quality.insert("pri".into(), QualityLevel::Poor);
    let open = open_with(cx, model);
    draw(cx, open.window);
    cx.update_window(open.window, |_, window, cx| {
        window.hover("tile-pri-screen-quality", cx)
    })
    .expect("window");
    cx.executor().advance_clock(Duration::from_secs(2));
    draw(cx, open.window);
    let tip = cx
        .update_window(open.window, |_, window, _| {
            window
                .try_find("tooltip")
                .map(|tip| tip.label().unwrap_or_default().to_owned())
        })
        .expect("window");
    assert_eq!(tip.as_deref(), Some("Poor connection"));
}

/// One person with their camera on or off, playing a sound with a long name, muted.
fn sounding(with_camera: bool) -> VoiceStageModel {
    let mut model = sharing();
    model.watched.clear();
    let person = &mut model.voice.participants[0];
    person.screen_share = None;
    person.user.id = "u-pri".into();
    person.muted = true;
    person.camera = with_camera.then(|| VideoTrackView {
        track_sid: "TR_cam".into(),
        width: 640,
        height: 480,
    });
    model.voice.sounds_playing = vec![semaphore_core::model::PlayingSoundView {
        play_id: "p1".into(),
        user_id: "u-pri".into(),
        name: "A sound with a really long name that goes on and on".into(),
        emoji: None,
    }];
    model
}

/// The badge comes after what the stage puts at the tile's top left, never under it, and stays
/// clear of the status marks and on the picture.
fn assert_badge_clear(cx: &mut TestAppContext, open: &Open, tile: &str, row: &[String]) {
    cx.update_window(open.window, |_, window, _| {
        let badge = window.find("media-sound").bounds();
        let media = window.find(format!("tile-{tile}-media")).bounds();
        for id in row {
            let item = window.find(id.clone()).bounds();
            assert!(!item.intersects(&badge), "{id} {item:?} covers {badge:?}");
            assert!(item.right() <= badge.left(), "{id} is not before the badge");
        }
        let marks = window.find("media-status").bounds();
        assert!(!marks.intersects(&badge), "{marks:?} covers {badge:?}");
        assert!(badge.left() >= media.left() && badge.right() <= media.right());
    })
    .expect("window");
}

#[gpui_kit::test]
fn a_sound_badge_is_not_covered_by_a_lone_cameras_buttons(cx: &mut TestAppContext) {
    for width in [1000., 390.] {
        let mut model = sounding(true);
        model.watched.insert(Watch::new("pri", StreamKind::Camera));
        let open = open_sized(cx, model, width, 700.);
        let stage = stage_of(&open, cx);
        cx.update(|cx| {
            stage.update(cx, |stage, cx| {
                stage.set_hovered(Some("pri-camera".into()), cx)
            })
        });
        draw(cx, open.window);
        let row = ["unwatch", "fill"].map(|id| format!("tile-pri-camera-{id}"));
        assert_badge_clear(cx, &open, "pri-camera", &row);
    }
}

#[gpui_kit::test]
fn a_sound_badge_is_not_covered_by_the_bars(cx: &mut TestAppContext) {
    let mut model = sounding(true);
    model.quality.insert("pri".into(), QualityLevel::Poor);
    let open = open_with(cx, model);
    draw(cx, open.window);
    let row = ["tile-pri-camera-quality".to_owned()];
    assert_badge_clear(cx, &open, "pri-camera", &row);

    let mut model = sounding(false);
    model.quality.insert("pri".into(), QualityLevel::Poor);
    let open = open_with(cx, model);
    draw(cx, open.window);
    let row = ["tile-pri-avatar-quality".to_owned()];
    assert_badge_clear(cx, &open, "pri-avatar", &row);
}

// ---- The keyboard. ----

/// Two others sharing their screens, the first with sound, neither watched.
fn two_shares() -> VoiceStageModel {
    let mut model = sharing();
    model.watched.clear();
    model.voice.participants[0].screen_share_audio = true;
    let mut other = model.voice.participants[0].clone();
    other.identity = "sam".into();
    other.screen_share_audio = false;
    other.screen_share = Some(VideoTrackView {
        track_sid: "TR_sam".into(),
        width: 1280,
        height: 720,
    });
    model.voice.participants.push(other);
    model
}

fn focused_stop(cx: &mut TestAppContext, open: &Open) -> Option<String> {
    let stage = stage_of(open, cx);
    cx.update_window(open.window, |_, window, cx| {
        stage.read(cx).focused_stop(window, cx)
    })
    .expect("window")
}

fn press_key(cx: &mut TestAppContext, open: &Open, key: &str) {
    cx.update_window(open.window, |_, window, cx| {
        window.activate_window();
        // What Tab is bound to; with nothing focused yet the binding itself isn't reached.
        if key == "tab" {
            window.focus_next(cx)
        } else {
            window.press(key, cx)
        }
    })
    .expect("window");
    draw(cx, open.window);
    draw(cx, open.window);
}

/// Tabs forward until the stage's `stop` has the focus.
fn tab_to(cx: &mut TestAppContext, open: &Open, stop: &str) {
    for _ in 0..30 {
        press_key(cx, open, "tab");
        if focused_stop(cx, open).as_deref() == Some(stop) {
            return;
        }
    }
    panic!("Tab never reached {stop}");
}

fn watches(open: &Open) -> Vec<(Watch, bool)> {
    open.recorder.1.lock().unwrap().clone()
}

/// The app's part of a Watch or Stop watching: the model with the watch list changed.
fn watching(model: &VoiceStageModel, who: &[&str]) -> VoiceStageModel {
    let mut model = model.clone();
    model.watched.clear();
    for identity in who {
        model
            .watched
            .insert(Watch::new(*identity, StreamKind::Screen));
    }
    model
}

#[gpui_kit::test]
fn a_watch_tile_is_a_tab_stop_named_and_pressed_with_enter_or_space(cx: &mut TestAppContext) {
    let mut model = two_shares();
    model.voice.participants.truncate(1);
    model.voice.participants[0].user.username = "Pri".into();
    let open = open_with(cx, model);
    draw(cx, open.window);
    let name = cx
        .update_window(open.window, |_, window, _| {
            window
                .find("tile-pri-screen-media")
                .label()
                .map(str::to_owned)
        })
        .expect("window");
    assert_eq!(name.as_deref(), Some("Watch Pri screen share"));
    for id in ["media-watch-name", "media-watch-hint"] {
        assert!(has(cx, &open, id), "{id}");
    }
    tab_to(cx, &open, "pri-screen Tile");
    press_key(cx, &open, "enter");
    press_key(cx, &open, "space");
    let watch = (Watch::new("pri", StreamKind::Screen), true);
    assert_eq!(watches(&open), [watch.clone(), watch]);
}

#[gpui_kit::test]
fn tab_walks_each_tile_and_its_actions_and_a_button_is_not_the_tile(cx: &mut TestAppContext) {
    let model = two_shares();
    let open = open_with(cx, watching(&model, &["pri"]));
    draw(cx, open.window);
    tab_to(cx, &open, "pri-screen Tile");
    for stop in [
        "pri-screen Unwatch",
        "pri-screen Fill",
        "pri-screen Volume",
        "sam-screen Tile",
    ] {
        press_key(cx, &open, "tab");
        assert_eq!(focused_stop(cx, &open).as_deref(), Some(stop));
    }
    tab_to(cx, &open, "pri-screen Unwatch");
    press_key(cx, &open, "enter");
    assert_eq!(
        watches(&open),
        [(Watch::new("pri", StreamKind::Screen), false)]
    );
    assert_eq!(
        view_of(cx, &open).spotlit,
        None,
        "the tile wasn't pressed too"
    );
}

#[gpui_kit::test]
fn the_focus_follows_its_tile_through_watching_and_layouts(cx: &mut TestAppContext) {
    let model = two_shares();
    let open = open_with(cx, model.clone());
    draw(cx, open.window);
    tab_to(cx, &open, "sam-screen Tile");
    press_key(cx, &open, "enter");
    set_model(cx, &open, watching(&model, &["sam"]));
    assert_eq!(focused_stop(cx, &open).as_deref(), Some("sam-screen Tile"));
    // Spotlight, and back to the grid.
    press_key(cx, &open, "enter");
    assert_eq!(view_of(cx, &open).spotlit.as_deref(), Some("sam-screen"));
    assert_eq!(focused_stop(cx, &open).as_deref(), Some("sam-screen Tile"));
    press_key(cx, &open, "enter");
    assert_eq!(view_of(cx, &open).spotlit, None);
    assert_eq!(focused_stop(cx, &open).as_deref(), Some("sam-screen Tile"));
    // Stop watching goes with the picture: the focus goes to the tile it was on.
    press_key(cx, &open, "tab");
    assert_eq!(
        focused_stop(cx, &open).as_deref(),
        Some("sam-screen Unwatch")
    );
    press_key(cx, &open, "enter");
    set_model(cx, &open, model.clone());
    draw(cx, open.window);
    assert_eq!(focused_stop(cx, &open).as_deref(), Some("sam-screen Tile"));
    // Their share ends: the tile in its place takes it.
    let mut left = model.clone();
    left.voice.participants.pop();
    left.voice.participants.push(ParticipantView {
        identity: "zed".into(),
        ..Default::default()
    });
    set_model(cx, &open, left);
    draw(cx, open.window);
    assert_eq!(focused_stop(cx, &open).as_deref(), Some("zed-avatar Tile"));
    // Nobody left: the view holds it.
    let mut empty = model;
    empty.voice.participants.clear();
    set_model(cx, &open, empty);
    draw(cx, open.window);
    assert_eq!(focused_stop(cx, &open).as_deref(), Some("body"));
}

#[gpui_kit::test]
fn a_fill_from_the_keyboard_gives_the_focus_back_to_its_button(cx: &mut TestAppContext) {
    let open = open(cx);
    draw(cx, open.window);
    tab_to(cx, &open, "pri-screen Fill");
    press_key(cx, &open, "enter");
    assert_eq!(view_of(cx, &open).fill.as_deref(), Some("pri-screen"));
    press_key(cx, &open, "escape");
    assert_eq!(view_of(cx, &open).fill, None);
    assert_eq!(focused_stop(cx, &open).as_deref(), Some("pri-screen Fill"));
}

#[gpui_kit::test]
fn show_from_the_keyboard_goes_to_the_tile_it_brought_back(cx: &mut TestAppContext) {
    let open = open_with(cx, with_me(me_with(false, true)));
    draw(cx, open.window);
    tab_to(cx, &open, "me-screen Unwatch");
    press_key(cx, &open, "enter");
    for _ in 0..30 {
        if !view_of(cx, &open).hide_screen {
            break;
        }
        press_key(cx, &open, "tab");
        let on_pill = focused_stop(cx, &open).is_none();
        if on_pill {
            press_key(cx, &open, "enter");
        }
    }
    assert!(!view_of(cx, &open).hide_screen, "Show was never reached");
    assert_eq!(focused_stop(cx, &open).as_deref(), Some("me-screen Tile"));
}

#[gpui_kit::test]
fn shift_f10_on_a_tile_opens_its_persons_menu(cx: &mut TestAppContext) {
    let open = open_with(cx, two_shares());
    draw(cx, open.window);
    tab_to(cx, &open, "sam-screen Tile");
    press_key(cx, &open, "shift-f10");
    assert_eq!(*open.recorder.5.lock().unwrap(), ["sam"]);
}

#[gpui_kit::test]
fn alone_in_a_channel_the_link_can_be_copied_and_a_dm_has_none(cx: &mut TestAppContext) {
    use semaphore_core::model::VoiceRoom;
    let mut alone = VoiceStageModel::default();
    alone.voice.status = VoiceStatus::Connected;
    alone.voice.room = Some(VoiceRoom::Channel {
        channel_id: "c".into(),
        community_id: Some("g".into()),
    });
    alone.voice.participants = vec![me_with(false, false)];
    for width in [1000., 390.] {
        let open = open_sized(cx, alone.clone(), width, 700.);
        draw(cx, open.window);
        click(cx, &open, "voice-copy-link");
        assert_eq!(*open.recorder.6.lock().unwrap(), 1);
    }
    let mut dm = alone;
    dm.is_dm = true;
    dm.voice.room = Some(VoiceRoom::Dm {
        dm_group_id: "d".into(),
    });
    let open = open_with(cx, dm);
    draw(cx, open.window);
    assert!(!has(cx, &open, "voice-copy-link"));
}

/// The speaker is one of its tile's buttons: it shows while the tile has the focus, and the focus
/// on it keeps the others showing.
#[gpui_kit::test]
fn the_speaker_and_the_tile_buttons_show_together_for_the_keyboard(cx: &mut TestAppContext) {
    let open = open_with(cx, watching(&two_shares(), &["pri"]));
    draw(cx, open.window);
    let fill_shown = |cx: &mut TestAppContext| {
        cx.update_window(open.window, |_, window, _| {
            // Unseen, the row sits at the tile's very corner.
            window.find("tile-pri-screen-fill").bounds().top()
                > window.find("tile-pri-screen").bounds().top()
        })
        .expect("window")
    };
    assert!(!has(cx, &open, "tile-pri-screen-volume-shown"));
    assert!(!fill_shown(cx));
    tab_to(cx, &open, "pri-screen Tile");
    assert!(
        has(cx, &open, "tile-pri-screen-volume-shown"),
        "on the tile"
    );
    assert!(fill_shown(cx));
    tab_to(cx, &open, "pri-screen Volume");
    assert!(has(cx, &open, "tile-pri-screen-volume-shown"), "on it");
    assert!(fill_shown(cx), "Fill stays beside the focused speaker");
}

#[gpui_kit::test]
fn deafened_the_focused_speaker_is_still_seen(cx: &mut TestAppContext) {
    let mut model = watching(&two_shares(), &["pri"]);
    model.voice.deafened = true;
    let open = open_with(cx, model);
    draw(cx, open.window);
    tab_to(cx, &open, "pri-screen Volume");
    assert!(has(cx, &open, "tile-pri-screen-volume-shown"));
}

#[gpui_kit::test]
fn a_muted_person_in_a_big_call_on_a_phone_keeps_the_replay_mark(cx: &mut TestAppContext) {
    let mut model = VoiceStageModel::default();
    model.voice.status = VoiceStatus::Connected;
    model.voice.participants = (0..8)
        .map(|n| ParticipantView {
            identity: format!("p{n}"),
            muted: n == 1,
            replay_label: (n == 1).then(|| "p1's replay includes voices".into()),
            ..Default::default()
        })
        .collect();
    let open = open_sized(cx, model, 390., 800.);
    draw(cx, open.window);
    let label = cx
        .update_window(open.window, |_, window, _| {
            for id in ["tile-p1-avatar-badge", "tile-p1-avatar-replay"] {
                assert!(window.try_find(id).is_some(), "{id}");
            }
            assert!(window.try_find("tile-p2-avatar-replay").is_none());
            window.find("compact-p1-avatar").label().map(str::to_owned)
        })
        .expect("window");
    assert_eq!(
        label.as_deref(),
        Some("Unknown user, muted, replay includes voices")
    );
}

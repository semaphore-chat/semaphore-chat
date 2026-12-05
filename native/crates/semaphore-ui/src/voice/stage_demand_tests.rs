//! The stage asks core only for the pictures it draws. A stage that stops drawing while a share
//! keeps arriving (the call view left for a channel, or the window closed to the tray or on a hidden
//! workspace) must give them back, and ask again when it draws.
//!
//! GPUI's test windows draw whenever something changed, so a hidden window can't be had here: the
//! stage leaving the window's tree is the same thing to it (no paint while frames ask for one).
//! `rig-window-hide` hides a real window.

use super::VideoPath;
use super::frames::VideoFrames;
use super::model::{TileDemand, VoiceController, VoiceStageModel};
use super::stage::VoiceStage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Entity, IntoElement, Nv12Frame,
    ParentElement as _, Point, Render, Styled as _, TestAppContext, Window, WindowBounds,
    WindowOptions, div, px, size,
};
use semaphore_core::model::{ParticipantView, VideoTrackView, VoiceStatus};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHARE: &str = "TR_share";

#[derive(Default)]
struct Recorder(Mutex<Vec<Vec<TileDemand>>>);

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
}

/// The window's content: the stage while the call view shows, nothing while a channel does.
struct Host {
    stage: Entity<VoiceStage>,
    shown: bool,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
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
    model
}

fn open(cx: &mut TestAppContext) -> Open {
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
            size: size(px(1000.), px(700.)),
        })),
        ..Default::default()
    };
    let (window, host, frames) = cx.update(|cx| {
        let mut made = None;
        let handle = gpui_kit::open_window(options, cx, |window, cx| {
            let frames = VideoFrames::with_path(window, VideoPath::RgbaFallback);
            let stage =
                cx.new(|cx| VoiceStage::new(sharing(), frames.clone(), controller, window, cx));
            let host = cx.new(|_| Host { stage, shown: true });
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

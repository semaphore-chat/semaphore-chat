//! The UI zoom patch in the vendored GPUI: platform input and geometry are desktop px, elements
//! see UI px, and the effective scale is the platform scale times the zoom.

use crate::dms::rig::{Rig, rig_sized};
use crate::kit::{BehaviourRoot, Dialog, Menu, MenuItem};
use crate::messages::{LruImageCache, SizeHint};
use core::prelude::v1::test;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

type Body = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

struct Host {
    body: Body,
}

impl EventEmitter<()> for Host {}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().child((self.body)(window, cx))
    }
}

fn host(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
) -> Rig<Host, ()> {
    rig_sized(cx, width, height, move |_, _| Host {
        body: Box::new(body),
    })
}

// 1. Zoom 1.5: `scale_factor()` is 3.0 and `viewport_size()` is the content size / 1.5.
#[gpui_kit::test]
fn zoom_changes_scale_factor_and_viewport(cx: &mut TestAppContext) {
    let rig = host(cx, 800., 600., |_, _| div().size_full().into_any_element());

    rig.with(cx, |_, window, cx| {
        window.set_ui_zoom(1.5, cx);
        assert_eq!(window.ui_zoom(), 1.5);
        assert_eq!(window.scale_factor(), 3.0);
        assert_eq!(window.viewport_size(), size(px(800.) / 1.5, px(600.) / 1.5));
    });
}

// 2. A click at desktop px over an element hits it at 0.5, 1.0 and 2.0; a click at its
// unconverted UI position misses.
#[gpui_kit::test]
fn zoom_scales_clicks_at_the_platform_callback(cx: &mut TestAppContext) {
    let hits = Rc::new(RefCell::new(Vec::new()));
    let log = hits.clone();
    let rig = host(cx, 800., 600., move |_, _| {
        let log = log.clone();
        div()
            .id("target")
            .test_support()
            .absolute()
            .left(px(100.))
            .top(px(100.))
            .w(px(100.))
            .h(px(100.))
            .on_mouse_down(MouseButton::Left, move |event, _, _| {
                log.borrow_mut().push(event.position);
            })
            .into_any_element()
    });

    let expected = Bounds::new(point(px(100.), px(100.)), size(px(100.), px(100.)));

    for zoom in [0.5, 1.0, 2.0] {
        rig.with(cx, |_, window, cx| window.set_ui_zoom(zoom, cx));
        let bounds = rig.with(cx, |_, window, _| window.find("target").bounds());
        assert_eq!(bounds, expected, "element bounds are UI px at {zoom}");

        let center = bounds.center();
        let desktop = point(center.x * zoom, center.y * zoom);
        hits.borrow_mut().clear();
        let mut vcx = VisualTestContext::from_window(rig.window, cx);
        vcx.simulate_click(desktop, Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(
            hits.borrow().as_slice(),
            &[center],
            "a desktop click at {zoom} reaches the element in UI px"
        );

        if zoom != 1.0 {
            hits.borrow_mut().clear();
            vcx.simulate_click(center, Modifiers::default());
            vcx.run_until_parked();
            assert!(
                hits.borrow().is_empty(),
                "the unconverted UI position misses at {zoom}"
            );
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SeenDelta {
    Pixels(Point<Pixels>),
    Lines(Point<f32>),
}

// 3. A pixel scroll of 100 at zoom 2 arrives as 50; a line scroll is unchanged.
#[gpui_kit::test]
fn zoom_scales_pixel_scroll_but_not_line_scroll(cx: &mut TestAppContext) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let rig = host(cx, 800., 600., move |_, _| {
        let log = log.clone();
        div()
            .id("zone")
            .test_support()
            .size_full()
            .on_scroll(move |event: &ScrollEvent, _, _| {
                let delta = match event.delta {
                    ScrollDelta::Pixels(delta) => SeenDelta::Pixels(delta),
                    ScrollDelta::Lines(delta) => SeenDelta::Lines(delta),
                };
                log.borrow_mut().push((event.position, delta));
            })
            .into_any_element()
    });

    rig.with(cx, |_, window, cx| window.set_ui_zoom(2.0, cx));

    let mut vcx = VisualTestContext::from_window(rig.window, cx);
    let desktop = point(px(400.), px(300.));
    vcx.simulate_event(ScrollEvent {
        position: desktop,
        delta: ScrollDelta::Pixels(point(px(100.), px(100.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    vcx.run_until_parked();
    assert_eq!(
        seen.borrow().as_slice(),
        &[(
            point(px(200.), px(150.)),
            SeenDelta::Pixels(point(px(50.), px(50.)))
        )]
    );

    seen.borrow_mut().clear();
    vcx.simulate_event(ScrollEvent {
        position: desktop,
        delta: ScrollDelta::Lines(point(1., 2.)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    vcx.run_until_parked();
    assert_eq!(
        seen.borrow().as_slice(),
        &[(point(px(200.), px(150.)), SeenDelta::Lines(point(1., 2.)))]
    );
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SeenEvent {
    Down(Point<Pixels>),
    Move(Point<Pixels>),
    Up(Point<Pixels>),
    FileOver(Point<Pixels>),
}

// 4. A file drop and a drag arrive at the converted positions.
#[gpui_kit::test]
fn zoom_scales_file_drops_and_drags(cx: &mut TestAppContext) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let rig = host(cx, 800., 600., move |_, _| {
        let down = log.clone();
        let moved = log.clone();
        let up = log.clone();
        let over = log.clone();
        div()
            .id("zone")
            .test_support()
            .size_full()
            .on_mouse_down(MouseButton::Left, move |event, _, _| {
                down.borrow_mut().push(SeenEvent::Down(event.position));
            })
            .on_mouse_move(move |event, _, _| {
                moved.borrow_mut().push(SeenEvent::Move(event.position));
            })
            .on_mouse_up(MouseButton::Left, move |event, _, _| {
                up.borrow_mut().push(SeenEvent::Up(event.position));
            })
            .on_drag_move::<ExternalPaths>(move |event, _, _| {
                over.borrow_mut()
                    .push(SeenEvent::FileOver(event.event.position));
            })
            .into_any_element()
    });

    rig.with(cx, |_, window, cx| window.set_ui_zoom(2.0, cx));

    let mut vcx = VisualTestContext::from_window(rig.window, cx);
    vcx.simulate_mouse_down(
        point(px(200.), px(200.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(
        point(px(240.), px(260.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        point(px(280.), px(300.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.run_until_parked();
    assert_eq!(
        seen.borrow().as_slice(),
        &[
            SeenEvent::Down(point(px(100.), px(100.))),
            SeenEvent::Move(point(px(120.), px(130.))),
            SeenEvent::Up(point(px(140.), px(150.))),
        ]
    );

    seen.borrow_mut().clear();
    let paths = ExternalPaths(vec![PathBuf::from("/tmp/a.png")].into());
    vcx.simulate_event(FileDropEvent::Entered {
        position: point(px(300.), px(200.)),
        paths,
    });
    vcx.simulate_event(FileDropEvent::Pending {
        position: point(px(320.), px(220.)),
    });
    vcx.simulate_event(FileDropEvent::Submit {
        position: point(px(340.), px(240.)),
    });
    vcx.run_until_parked();
    assert_eq!(
        seen.borrow().as_slice(),
        &[
            SeenEvent::FileOver(point(px(150.), px(100.))),
            SeenEvent::Move(point(px(150.), px(100.))),
            SeenEvent::FileOver(point(px(160.), px(110.))),
            SeenEvent::Move(point(px(160.), px(110.))),
            SeenEvent::Up(point(px(170.), px(120.))),
        ]
    );
}

// 5. `simulate_resize` and `simulate_scale_factor_change(1.25)` keep the zoom.
#[gpui_kit::test]
fn zoom_survives_resize_and_scale_factor_change(cx: &mut TestAppContext) {
    let rig = host(cx, 800., 600., |_, _| div().size_full().into_any_element());
    rig.with(cx, |_, window, cx| window.set_ui_zoom(1.5, cx));

    let mut vcx = VisualTestContext::from_window(rig.window, cx);
    vcx.simulate_resize(size(px(600.), px(400.)));
    vcx.run_until_parked();
    vcx.update(|window, _| {
        assert_eq!(window.ui_zoom(), 1.5);
        assert_eq!(window.scale_factor(), 3.0);
        assert_eq!(window.viewport_size(), size(px(600.) / 1.5, px(400.) / 1.5));
    });

    vcx.simulate_scale_factor_change(1.25);
    vcx.run_until_parked();
    vcx.update(|window, _| {
        assert_eq!(window.ui_zoom(), 1.5);
        assert_eq!(window.scale_factor(), 1.25 * 1.5);
        assert_eq!(window.viewport_size(), size(px(600.) / 1.5, px(400.) / 1.5));
    });
}

// 6. `window_bounds()` and `inner_window_bounds()` are UI px, like `viewport_size()` and
// `bounds()`; `desktop_window_bounds()` is what was opened, whatever the zoom.
#[gpui_kit::test]
fn zoom_gives_window_bounds_in_ui_px(cx: &mut TestAppContext) {
    let rig = host(cx, 800., 600., |_, _| div().size_full().into_any_element());
    let before = rig.with(cx, |_, window, _| window.desktop_window_bounds());

    rig.with(cx, |_, window, cx| {
        window.set_ui_zoom(2.0, cx);
        let viewport = window.viewport_size();
        assert_eq!(viewport, size(px(400.), px(300.)));
        assert_eq!(window.window_bounds().get_bounds().size, viewport);
        assert_eq!(window.inner_window_bounds().get_bounds().size, viewport);
        assert_eq!(window.bounds().size, viewport);
        assert_eq!(window.desktop_window_bounds(), before);
    });
}

// Every other pixel value crossing to the platform, at zoom 2.
#[gpui_kit::test]
fn zoom_converts_what_crosses_to_the_platform(cx: &mut TestAppContext) {
    let rig = host(cx, 800., 600., |_, _| div().size_full().into_any_element());
    let area =
        |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));

    rig.with(cx, |_, window, cx| {
        window.set_ui_zoom(2.0, cx);

        window.set_client_inset(px(10.));
        window.set_client_corner_radii(Corners::all(px(6.)));
        window.show_window_menu(point(px(10.), px(20.)));
        window.set_input_region(Some(&[area(1., 2., 3., 4.)]));
        window.test_platform(|platform| {
            assert_eq!(platform.client_inset, Some(px(20.)));
            assert_eq!(platform.corner_radii, Some(Corners::all(px(12.))));
            assert_eq!(platform.window_menu, Some(point(px(20.), px(40.))));
            assert_eq!(platform.input_region, Some(vec![area(2., 4., 6., 8.)]));
        });

        window.test_platform(|platform| {
            platform.visual_viewport = Some(area(10., 20., 300., 200.));
        });
        assert_eq!(window.visual_viewport_bounds(), area(5., 10., 150., 100.));

        window.test_platform(|platform| {
            platform.visual_viewport = None;
            platform.insets = Some(WindowInsets {
                safe_area: Edges {
                    left: px(40.),
                    ..Default::default()
                },
                ..Default::default()
            });
        });
        assert_eq!(window.insets().safe_area.left, px(20.));
        assert_eq!(window.fully_visible_bounds().left(), px(20.));

        window.test_platform(|platform| platform.mouse_position = point(px(100.), px(60.)));
        window.bounds_changed(cx);
        assert_eq!(window.mouse_position(), point(px(50.), px(30.)));

        window.resize(size(px(300.), px(200.)));
        assert_eq!(
            window.test_platform(|platform| platform.resize),
            Some(Some(size(px(600.), px(400.))))
        );
    });
}

// gpui-component's window border (client-side decorations, as on GNOME Wayland) compares
// `window_bounds()` with `mouse_position()`: its resize edges must be the drawn ones at any zoom.
#[gpui_kit::test]
fn the_resize_edges_follow_the_zoom(cx: &mut TestAppContext) {
    let rig = host(cx, 1000., 800., |_, _| div().size_full().into_any_element());
    rig.with(cx, |_, window, _| {
        window.test_platform(|platform| {
            platform.decorations = Some(Decorations::Client {
                tiling: Tiling::default(),
            });
        });
    });
    // The border's shadow, outside the visible frame.
    const SHADOW: f32 = 20.;

    for zoom in [0.5, 1.1, 2.0] {
        rig.with(cx, |_, window, cx| window.set_ui_zoom(zoom, cx));
        let viewport = rig.with(cx, |_, window, _| window.viewport_size());
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        let mut vcx = VisualTestContext::from_window(rig.window, cx);
        let mut pressed_at = |x: f32, y: f32| {
            let desktop = point(px(x * zoom), px(y * zoom));
            vcx.simulate_mouse_down(desktop, MouseButton::Left, Modifiers::default());
            vcx.simulate_mouse_up(desktop, MouseButton::Left, Modifiers::default());
            vcx.run_until_parked();
            vcx.update(|window, _| {
                window
                    .test_platform(|platform| platform.resize_edge.take())
                    .flatten()
            })
        };
        assert_eq!(
            pressed_at(width - SHADOW, height / 2.),
            Some(ResizeEdge::Right),
            "the right edge at {zoom}"
        );
        assert_eq!(
            pressed_at(width / 2., height - SHADOW),
            Some(ResizeEdge::Bottom),
            "the bottom edge at {zoom}"
        );
        // Where the edge would be if the border read the desktop's size.
        if zoom < 1.0 {
            assert_eq!(pressed_at(1000. - SHADOW, height / 2.), None, "at {zoom}");
        }
        assert_eq!(pressed_at(width / 2., height / 2.), None, "at {zoom}");
    }
}

// A cache keeps one copy of a picture: the last zoom's is dropped. A monitor of another scale
// (the cache is shared between windows) drops nothing.
#[gpui_kit::test]
fn a_zoom_drops_the_copies_shrunk_for_the_old_one(cx: &mut TestAppContext) {
    let cache = cx.update(|cx| LruImageCache::new(1 << 20, cx));
    let picture = SizeHint::AVATAR.apply(Resource::Embedded("picture".into()));
    let drawn = cache.clone();
    // An image is loaded while a frame draws it.
    let rig = host(cx, 800., 600., move |_, _| {
        let (cache, picture) = (drawn.clone(), picture.clone());
        canvas(
            move |_, window, cx| {
                cache.update(cx, |cache, cx| {
                    cache.load(&picture, window, cx);
                });
            },
            |_, _, _, _| {},
        )
        .size_full()
        .into_any_element()
    });
    let held = |cx: &mut TestAppContext| {
        let cache = cache.clone();
        rig.with(cx, move |_, _, cx| cache.read(cx).keys())
    };

    assert_eq!(held(cx).len(), 1);
    let vcx = VisualTestContext::from_window(rig.window, cx);
    vcx.simulate_scale_factor_change(1.25);
    assert_eq!(held(cx).len(), 2, "another monitor's copy is its own");

    rig.with(cx, |_, window, cx| window.set_ui_zoom(2.0, cx));
    assert_eq!(held(cx), [Resource::Embedded("picture#88x88c1@2.5".into())]);
}

// Menus are anchored to points and elements a zoom moves; dialogs stay.
#[gpui_kit::test]
fn a_zoom_closes_menus_and_keeps_dialogs(cx: &mut TestAppContext) {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let log = asked.clone();
    let rig = host(cx, 800., 600., move |_, _| {
        let (menu, dialog) = (log.clone(), log.clone());
        BehaviourRoot::new(
            div()
                .size_full()
                .child(Dialog::new("dialog", "Stays").on_close(move |_, _| {
                    dialog.borrow_mut().push("dialog");
                }))
                .child(
                    Menu::new("More", [MenuItem::new("one", "One", |_, _| {})])
                        .on_close(move |_, _, _| menu.borrow_mut().push("menu")),
                ),
        )
        .into_any_element()
    });
    rig.with(cx, |_, _, _| {});
    assert!(asked.borrow().is_empty());
    rig.with(cx, |_, window, cx| window.set_ui_zoom(1.5, cx));
    rig.with(cx, |_, _, _| {});
    assert_eq!(asked.borrow().as_slice(), ["menu"]);
}

struct FakeInputHandler {
    bounds: Bounds<Pixels>,
    element: Bounds<Pixels>,
    selection: Vec<Bounds<Pixels>>,
    last_point: Rc<RefCell<Option<Point<Pixels>>>>,
}

impl InputHandler for FakeInputHandler {
    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&mut self, _window: &mut Window, _cx: &mut App) -> Option<Range<usize>> {
        None
    }

    fn text_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(
        &mut self,
        _replacement_range: Option<Range<usize>>,
        _text: &str,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        _new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut App) {}

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        Some(self.bounds)
    }

    fn selection_bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Vec<Bounds<Pixels>> {
        self.selection.clone()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<usize> {
        self.last_point.replace(Some(point));
        Some(42)
    }

    fn element_bounds(&mut self, _window: &mut Window, _cx: &mut App) -> Option<Bounds<Pixels>> {
        Some(self.element)
    }
}

// 7. IME: `PlatformInputHandler::new` around a fake `InputHandler`: `bounds_for_range`,
// `element_bounds`, `selection_bounds_for_range`, `selected_bounds` multiply;
// `character_index_for_point` divides.
#[gpui_kit::test]
fn zoom_converts_ime_handler_geometry(cx: &mut TestAppContext) {
    let rig = host(cx, 800., 600., |_, _| div().size_full().into_any_element());
    let bounds = Bounds::new(point(px(10.), px(20.)), size(px(100.), px(30.)));
    let element = Bounds::new(point(px(5.), px(6.)), size(px(7.), px(8.)));
    let selection = vec![
        Bounds::new(point(px(1.), px(2.)), size(px(3.), px(4.))),
        Bounds::new(point(px(100.), px(200.)), size(px(300.), px(400.))),
    ];
    let last_point = Rc::new(RefCell::new(None));

    let handler = {
        let last_point = last_point.clone();
        rig.with(cx, |_, window, cx| {
            window.set_ui_zoom(2.0, cx);
            PlatformInputHandler::new(
                window.to_async(cx),
                Box::new(FakeInputHandler {
                    bounds,
                    element,
                    selection: selection.clone(),
                    last_point,
                }),
            )
        })
    };
    let mut handler = handler;

    assert_eq!(
        handler.bounds_for_range(0..1),
        Some(bounds.map(|v| v * 2.0))
    );
    // Goes through `bounds_for_range`, so it is converted exactly once.
    assert_eq!(
        handler.ime_candidate_bounds(),
        Some(bounds.map(|v| v * 2.0))
    );
    assert_eq!(
        handler.selection_bounds_for_range(0..1),
        selection
            .iter()
            .map(|bounds| bounds.map(|v| v * 2.0))
            .collect::<Vec<_>>()
    );
    assert_eq!(handler.element_bounds(), Some(element.map(|v| v * 2.0)));
    assert_eq!(
        handler.character_index_for_point(point(px(100.), px(60.))),
        Some(42)
    );
    assert_eq!(*last_point.borrow(), Some(point(px(50.), px(30.))));
    assert_eq!(
        rig.with(cx, |_, window, cx| handler.selected_bounds(window, cx)),
        Some(bounds.map(|v| v * 2.0))
    );
}

// 8. `set_client_inset(10)` at zoom 2: `client_inset()` still returns 10.
#[gpui_kit::test]
fn zoom_keeps_client_inset_in_ui_px(cx: &mut TestAppContext) {
    let rig = host(cx, 800., 600., |_, _| div().size_full().into_any_element());
    rig.with(cx, |_, window, cx| {
        window.set_ui_zoom(2.0, cx);
        window.set_client_inset(px(10.));
        assert_eq!(window.client_inset(), Some(px(10.)));
    });
}

// 9. `set_ui_zoom` with 0, NaN or the current value does nothing.
#[gpui_kit::test]
fn invalid_zoom_is_ignored(cx: &mut TestAppContext) {
    let bounds_changes = Rc::new(Cell::new(0usize));
    let counter = bounds_changes.clone();
    let rig: Rig<Host, ()> = rig_sized(cx, 800., 600., move |window, cx| {
        let counter = counter.clone();
        cx.observe_window_bounds(window, move |_, _, _| {
            counter.set(counter.get() + 1);
        })
        .detach();
        Host {
            body: Box::new(|_, _| div().size_full().into_any_element()),
        }
    });

    rig.with(cx, |_, window, cx| window.set_ui_zoom(1.5, cx));
    assert_eq!(bounds_changes.get(), 1);

    rig.with(cx, |_, window, cx| {
        window.set_ui_zoom(0., cx);
        window.set_ui_zoom(f32::NAN, cx);
        window.set_ui_zoom(1.5, cx);
        assert_eq!(window.ui_zoom(), 1.5);
        assert_eq!(window.scale_factor(), 3.0);
    });
    assert_eq!(bounds_changes.get(), 1);
}

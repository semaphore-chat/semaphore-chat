//! `SplitHandle`: the bar between two panes stacked one above the other, which sets how much of the
//! height the upper one takes (the separator of the web's `ChatPane`, over a DM's call).

use super::look::{focus_handle, focus_ring, shows_focus};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::BORDER_FOCUS;
use std::rc::Rc;

/// What one press of Up or Down moves the handle, as a share of the height.
const STEP: f32 = 0.05;
/// The bar's height: room to take hold of.
const HEIGHT: f32 = 6.;

/// The ratio `key` asks for: Up and Down move 5%, Home and End go to the limits.
pub fn split_key(ratio: f32, min: f32, max: f32, key: &str) -> Option<f32> {
    let next = match key {
        "up" => ratio - STEP,
        "down" => ratio + STEP,
        "home" => min,
        "end" => max,
        _ => return None,
    };
    // To a whole percent, so repeated presses don't drift.
    Some(((next * 100.).round() / 100.).clamp(min, max))
}

/// A Tab stop, drawn as a thin bar. A pointer drag is the owner's (it measures the panes), started
/// by [`SplitHandle::on_drag_start`]; the keys report the new ratio to [`SplitHandle::on_change`].
/// Spoken as its label and its value, "<subject> takes 55% of the height".
#[derive(IntoElement)]
pub struct SplitHandle {
    id: ElementId,
    label: SharedString,
    subject: SharedString,
    ratio: f32,
    limits: (f32, f32),
    on_change: Option<crate::kit::ValueAction<f32>>,
    on_drag_start: Option<crate::kit::Action>,
}

impl SplitHandle {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        subject: impl Into<SharedString>,
        ratio: f32,
        limits: (f32, f32),
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            subject: subject.into(),
            ratio,
            limits,
            on_change: None,
            on_drag_start: None,
        }
    }

    pub fn on_change(mut self, handler: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn on_drag_start(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_drag_start = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for SplitHandle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let focus = focus_handle(&self.id, window, cx).tab_stop(true);
        let ring = shows_focus(&focus, window);
        let (ratio, (min, max)) = (self.ratio, self.limits);
        let percent = |share: f32| f64::from((share * 100.).round());
        let value = SharedString::from(format!(
            "{} takes {}% of the height",
            self.subject,
            percent(ratio)
        ));
        let (change, drag) = (self.on_change, self.on_drag_start);
        div()
            .id(self.id)
            .test_support()
            .track_focus(&focus)
            .role(Role::Splitter)
            .aria_label(self.label)
            .aria_value(value)
            .aria_numeric_value(percent(ratio))
            .aria_min_numeric_value(percent(min))
            .aria_max_numeric_value(percent(max))
            .relative()
            .w_full()
            .h(px(HEIGHT))
            .flex_shrink_0()
            .cursor_row_resize()
            .bg(sem.role.hairline)
            .hover(move |style| style.bg(sem.role.accent))
            .when(ring, |bar| {
                bar.child(focus_ring(&sem.roles, 0., -BORDER_FOCUS))
            })
            .on_key_down(move |event, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let Some(next) = split_key(ratio, min, max, &event.keystroke.key) else {
                    return;
                };
                cx.stop_propagation();
                // At a limit, a repeating key changes nothing.
                if next != ratio
                    && let Some(change) = &change
                {
                    change(next, window, cx);
                }
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                // The focus stays where it was (the composer under it).
                window.prevent_default();
                cx.stop_propagation();
                if let Some(drag) = &drag {
                    drag(window, cx);
                }
            })
    }
}

#[cfg(feature = "stories")]
pub(crate) fn stories() -> Vec<crate::stories::Story> {
    use crate::stories::Story;
    use crate::theme::{self, DEFAULT_BASE, ThemeInput};
    use semaphore_design::{Intensity, Mode};

    /// A handle at rest, and one the keyboard is on.
    struct Stage;

    impl Render for Stage {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let sem = cx.sem().clone();
            let handle = |id: &'static str| {
                SplitHandle::new(id, "Resize the call", "The call", 0.5, (0.2, 0.8))
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(48.))
                .p(px(24.))
                .bg(sem.role.surface)
                .child(handle("split-rest"))
                .child(handle("split-focused"))
        }
    }

    fn open(window: &mut Window, cx: &mut App) -> AnyView {
        window.defer(cx, |window, cx| {
            window.focus_next(cx);
            window.focus_next(cx);
            // A key press, so the ring (keyboard focus only) shows.
            if let Ok(key) = Keystroke::parse("f13") {
                window.dispatch_keystroke(key, cx);
            }
        });
        cx.new(|_| Stage).into()
    }
    fn dark(_: &crate::stories::StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
        open(window, cx)
    }
    fn light(_: &crate::stories::StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
        let input = ThemeInput::new(DEFAULT_BASE, Mode::Light, Intensity::Minimal);
        theme::apply(input, cx);
        open(window, cx)
    }
    vec![
        Story::new("kit-split-handle", dark),
        Story::new("kit-split-handle-light", light),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    struct Host {
        ratio: f32,
        changes: usize,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();
            div().size_full().child(
                SplitHandle::new(
                    "split",
                    "Resize the call",
                    "The call",
                    self.ratio,
                    (0.2, 0.8),
                )
                .on_change(move |ratio, _, cx| {
                    host.update(cx, |host, cx| {
                        host.ratio = ratio;
                        host.changes += 1;
                        cx.notify();
                    })
                    .ok();
                }),
            )
        }
    }

    #[gpui_kit::test]
    fn tab_reaches_the_handle_and_its_keys_resize_within_the_limits(cx: &mut TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (window, host) = cx.update(|cx| {
            let mut made = None;
            let handle = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                let host = cx.new(|_| Host {
                    ratio: 0.5,
                    changes: 0,
                });
                made = Some(host.clone());
                host
            })
            .expect("window");
            (handle.0, made.expect("built"))
        });
        let press = |cx: &mut TestAppContext, key: &str| {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.press(key, cx);
                window.render_frame(cx);
            })
            .expect("window");
            cx.run_until_parked();
        };
        cx.update_window(window, |_, window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.focus_next(cx);
        })
        .expect("window");
        for (key, ratio) in [
            ("up", 0.45),
            ("down", 0.5),
            ("home", 0.2),
            ("up", 0.2),
            ("end", 0.8),
            ("down", 0.8),
        ] {
            press(cx, key);
            assert_eq!(cx.read(|cx| host.read(cx).ratio), ratio, "{key}");
        }
        // The second "up" and "down" were at a limit: no change to report.
        assert_eq!(cx.read(|cx| host.read(cx).changes), 4);
        let (name, value) = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let bar = window.find("split");
                (
                    bar.label().map(str::to_owned),
                    bar.value().map(str::to_owned),
                )
            })
            .expect("window");
        assert_eq!(name.as_deref(), Some("Resize the call"));
        assert_eq!(value.as_deref(), Some("The call takes 80% of the height"));
    }

    #[test]
    fn keys_step_by_five_percent_and_stop_at_the_limits() {
        assert_eq!(split_key(0.5, 0.2, 0.8, "up"), Some(0.45));
        assert_eq!(split_key(0.5, 0.2, 0.8, "down"), Some(0.55));
        assert_eq!(split_key(0.22, 0.2, 0.8, "up"), Some(0.2));
        assert_eq!(split_key(0.79, 0.2, 0.8, "down"), Some(0.8));
        assert_eq!(split_key(0.5, 0.2, 0.8, "home"), Some(0.2));
        assert_eq!(split_key(0.5, 0.2, 0.8, "end"), Some(0.8));
        assert_eq!(split_key(0.5, 0.2, 0.8, "left"), None);
    }
}

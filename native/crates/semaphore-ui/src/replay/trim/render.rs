//! The trimmer as it is drawn, top to bottom: the "Last" row, the picture with what lies over it,
//! the bar and the zoom button, the timeline, "Start here", Play, "End here", and the clip line.

use super::super::preview::{loading_view, loading_words};
use super::act::{STEP, Target};
use super::paint::{self, BLEED, HEIGHT, RULE_TOP, Scene, TOP};
use super::{TrimEvent, TrimTimeline};
use crate::kit::{Alert, Button, KeyCap, Severity, Variant, icon_path, live_node, text};
use crate::panel::common::is_phone;
use crate::theme::SemTheme as _;
use gpui_kit::accesskit::Live;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::LoadState;
use semaphore_core::trimmer::view::{END_HIT, END_WIDTH, Window as Span};
use semaphore_core::trimmer::{Clip, End, LAST, MIN_CLIP, words};
use semaphore_design::LoungeIcon;

/// The window at least this wide has the dialog's two columns, and less height for the picture.
pub(crate) const WIDE: f32 = 900.;
/// The window's height the picture leaves to the rest of the dialog.
const AROUND_WIDE: f32 = 600.;
const AROUND_NARROW: f32 = 500.;

fn picture_height(width: f32, window: &Window) -> f32 {
    let viewport = window.viewport_size();
    let (around, least) = if f32::from(viewport.width) >= WIDE {
        (AROUND_WIDE, 150.)
    } else {
        (AROUND_NARROW, 140.)
    };
    (f32::from(viewport.height) - around)
        .max(least)
        .min((width * 9. / 16.).max(least))
}

fn icon(icon: LoungeIcon, size: f32, color: Hsla) -> Svg {
    svg()
        .path(icon_path(icon))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// A pill over the picture, as a media tile's caption is drawn.
fn pill(sem: &crate::theme::Sem) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(12.))
        .py(px(5.))
        .rounded_full()
        .bg(sem.role.surface)
        .text_color(sem.role.text)
}

fn under_picture() -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(10.))
        .px(px(8.))
        .flex()
        .justify_center()
}

impl TrimTimeline {
    fn last_row(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let choices = LAST.map(|seconds| {
            let chosen = self.clip.map_or(seconds == self.last_picked(), |clip| {
                clip.is_last(f64::from(seconds))
            });
            let label = words::span(f64::from(seconds));
            let id = SharedString::from(format!("trim-last-{seconds}"));
            let name = SharedString::from(format!("Last {label}"));
            let hover = sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER);
            // A length the replay doesn't have yet can't be chosen.
            if (1..seconds).contains(&self.held()) {
                let off = gpui_kit::base::Button::new(id)
                    .role(Role::RadioButton)
                    .accessibility_label(name)
                    .disabled(true);
                return last_choice(off, chosen, label, &sem)
                    .opacity(semaphore_design::lounge::STATE_DISABLED)
                    .into_any_element();
            }
            let on = div()
                .id(id)
                .test_support()
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_selected(chosen)
                .tab_index(0)
                .cursor_pointer()
                .focus_visible(|style| style.border_color(sem.role.text))
                .when(!chosen, |el| el.hover(move |style| style.bg(hover)))
                .on_click(cx.listener(move |view, event, window, cx| {
                    view.clicked(event, window, cx);
                    view.last(seconds, window, cx)
                }));
            last_choice(on, chosen, label, &sem).into_any_element()
        });
        // With large text the lengths go under their heading, side by side still.
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(text(Variant::Subtitle2, "Last").text_color(sem.role.text))
            .child(
                div()
                    .id("trim-last")
                    .test_support()
                    .role(Role::RadioGroup)
                    .aria_label("Last")
                    .flex_1()
                    .flex()
                    .gap(px(2.))
                    .p(px(3.))
                    .rounded(px(26.))
                    .bg(sem.role.fill)
                    .children(choices),
            )
    }

    fn picture(
        &mut self,
        clip: Clip,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let height = picture_height(self.width.get(), window);
        let playing = self.playing(cx);
        let held_end = self.drag.and_then(|drag| match drag.target {
            Target::End(end) => Some(end),
            _ => None,
        });
        let big = self.flash && !playing;
        let tip = !self.looked && !playing && !big && self.note.is_none();
        let sem = cx.sem().clone();
        let frame = match &self.preview {
            Some((preview, _)) => {
                preview.update(cx, |preview, cx| preview.set_height(height, cx));
                preview.clone().into_any_element()
            }
            None => div()
                .w_full()
                .h(px(height))
                .rounded(px(10.))
                .bg(black())
                .into_any_element(),
        };
        let (time, line) = match held_end {
            Some(end) => (
                words::time(clip.at(end)),
                format!(
                    "{} · clip is {}",
                    if end == End::Start { "Start" } else { "End" },
                    words::span(clip.length())
                ),
            ),
            None => (words::time(clip.head), words::ago(clip.head, clip.max)),
        };
        div()
            .id("trim-picture")
            .test_support()
            .relative()
            .w_full()
            .cursor(CursorStyle::OpenHand)
            .child(frame)
            .when(big, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            pill(&sem)
                                .id("trim-big")
                                .test_support()
                                .flex_col()
                                .gap_0()
                                .rounded(px(18.))
                                .px(px(16.))
                                .child(div().text_size(px(40.)).line_height(px(42.)).child(time))
                                .child(text(Variant::Body2, line)),
                        ),
                )
            })
            .when(tip, |el| {
                el.child(
                    under_picture().child(
                        pill(&sem)
                            .id("trim-tip")
                            .test_support()
                            .child(icon(LoungeIcon::MoveHorizontal, 16., sem.role.text))
                            .child(text(Variant::Subtitle2, words::PICTURE_TIP)),
                    ),
                )
            })
            .children(self.note.map(|note| {
                under_picture().child(
                    pill(&sem)
                        .id("trim-note")
                        .test_support()
                        .rounded(px(16.))
                        // Wraps on a narrow window.
                        .max_w_full()
                        .min_w_0()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(text(Variant::Subtitle2, note)),
                        ),
                )
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, _, cx| {
                    view.press(Target::Picture, f64::from(event.position.x), cx)
                }),
            )
            .on_scroll(cx.listener(|view, event: &ScrollEvent, window, cx| {
                if view.wheel(event.delta.pixel_delta(window.line_height()), true, cx) {
                    cx.stop_propagation();
                }
            }))
    }

    fn scene(&mut self, clip: Clip, window: &Window, cx: &mut Context<Self>) -> Scene {
        let span = self.window_at(clip.max, cx);
        if self.tween.is_some() {
            window.request_animation_frame();
        }
        Scene {
            clip,
            window: span,
            drawn: self.overview.clone(),
            held: self.drag.and_then(|drag| match drag.target {
                Target::End(end) => Some(end),
                _ => None,
            }),
            focused: self.focused_end,
        }
    }

    fn zoom_row(&mut self, clip: Clip, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let zoomed = self.zoomed();
        let scene = self.scene(clip, window, cx);
        let held = self.drag.is_some_and(|drag| drag.target == Target::Map);
        let bounds = self.map_bounds.clone();
        let theme = sem.clone();
        let (part, px_wide, entity) = (self.goal(clip.max), self.px(), cx.entity());
        let bar = div()
            .id(if zoomed { "trim-bar" } else { "trim-bar-space" })
            .test_support()
            .relative()
            .flex_1()
            .h(px(44.))
            .child(
                canvas(
                    move |place, _, _| bounds.set(place),
                    move |place, _, window, _| {
                        if zoomed {
                            paint::position_bar(&scene, held, &theme, place, window);
                        }
                    },
                )
                .size_full(),
            )
            .when(zoomed, |el| {
                let start_at = |middle| Span::centered(middle, part.width, clip.max, px_wide).from;
                let pan = |tenths: f64| {
                    let trim = entity.clone();
                    move |_: Option<&gpui_kit::accesskit::ActionData>,
                          _: &mut Window,
                          cx: &mut App| {
                        trim.update(cx, |trim, cx| trim.pan(tenths, cx));
                    }
                };
                el.role(Role::Slider)
                    .aria_label("Part of the replay in view")
                    .aria_numeric_value(part.from)
                    .aria_min_numeric_value(start_at(0.).min(part.from))
                    .aria_max_numeric_value(start_at(clip.max).max(part.from))
                    .aria_numeric_value_step(part.width / 10.)
                    .on_a11y_action(AccessibleAction::Increment, pan(1.))
                    .on_a11y_action(AccessibleAction::Decrement, pan(-1.))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, event: &MouseDownEvent, _, cx| {
                            view.press(Target::Map, f64::from(event.position.x), cx)
                        }),
                    )
            });
        let (label, mark) = if zoomed {
            ("Zoom out", LoungeIcon::ZoomOut)
        } else {
            ("Zoom in", LoungeIcon::ZoomIn)
        };
        let hover = sem.role.fill;
        let zoom = div()
            .id("trim-zoom")
            .test_support()
            .role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .gap(px(6.))
            .h(px(44.))
            .w(px(112.))
            .px(px(8.))
            .rounded(px(12.))
            .cursor_pointer()
            .border_2()
            .border_color(transparent_black())
            .focus_visible(|style| style.border_color(sem.role.text))
            .text_color(sem.role.text_secondary)
            .hover(move |style| style.bg(hover).text_color(sem.role.text))
            .child(icon(mark, 18., sem.role.text_secondary))
            .child(text(Variant::Subtitle2, label).whitespace_nowrap())
            .on_click(cx.listener(|view, event, window, cx| {
                view.clicked(event, window, cx);
                view.toggle_zoom(window, cx)
            }));
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(bar)
            .child(zoom)
    }

    fn timeline(
        &mut self,
        clip: Clip,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sem = cx.sem().clone();
        let scene = self.scene(clip, window, cx);
        let width = self.width.get();
        let span = scene.window;
        let x = |at: f64| span.x_of(at, self.px()) as f32;
        let (start, end) = (x(clip.start), x(clip.end));
        let max_hit = END_HIT as f32;
        let entity = cx.entity();
        // An end off the strip can't be pressed; its slider is still there for the keys.
        let start_shown = start > 4. && start < width + END_WIDTH as f32 + 6.;
        let end_shown = end < width - 4. && end > -(END_WIDTH as f32) - 6.;
        let slider = |which: End, left: f32, shown: bool, focus: &FocusHandle| {
            let at = clip.at(which);
            div()
                .id(match which {
                    End::Start => "trim-start",
                    End::End => "trim-end",
                })
                .test_support()
                .track_focus(focus)
                .role(Role::Slider)
                .aria_label(match which {
                    End::Start => "Clip start",
                    End::End => "Clip end",
                })
                .aria_numeric_value(at)
                .aria_value(SharedString::from(words::end_value(at, &clip)))
                .map(|el| {
                    let (least, most) = match which {
                        End::Start => (0., clip.end - MIN_CLIP),
                        End::End => (clip.start + MIN_CLIP, clip.max),
                    };
                    adjustable(el, Some(which), least, most, entity.clone())
                })
                .absolute()
                .top(px(8.))
                .h(px(68.))
                .w(px(max_hit))
                .left(px(left.clamp(-60., width + BLEED) + BLEED))
                .when(shown, |el| {
                    el.cursor(CursorStyle::ResizeLeftRight).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                            let focus = match which {
                                End::Start => view.start_focus.clone(),
                                End::End => view.end_focus.clone(),
                            };
                            // A press is no reason to refit the view.
                            view.focused_end = Some(which);
                            window.focus(&focus, cx);
                            cx.stop_propagation();
                            view.press(Target::End(which), f64::from(event.position.x), cx);
                        }),
                    )
                })
        };
        let look = div()
            .id("trim-look")
            .test_support()
            .track_focus(&self.head_focus)
            .role(Role::Slider)
            .aria_label("Look through the replay")
            .aria_numeric_value(clip.head)
            .aria_value(SharedString::from(words::head_value(&clip)))
            .map(|el| adjustable(el, None, 0., clip.max, entity.clone()))
            .absolute()
            .top_0()
            .left(px(BLEED))
            .right(px(BLEED))
            .h(px(TOP + paint::BAND + 4.))
            .rounded(px(10.))
            .cursor_pointer()
            .border_2()
            .border_color(transparent_black())
            .focus_visible(|style| style.border_color(sem.role.text))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, window, cx| {
                    window.focus(&view.head_focus.clone(), cx);
                    cx.stop_propagation();
                    view.press(Target::Head, f64::from(event.position.x), cx);
                }),
            );
        let mut put: Vec<f32> = Vec::new();
        let labels: Vec<Div> = paint::marks(&span, clip.max, self.px())
            .into_iter()
            .filter_map(|(at, x)| {
                let wide = 44.;
                let middle = (x as f32).clamp(wide / 2. - 12., width - wide / 2. + 12.);
                if put.iter().any(|other| (other - middle).abs() < 40.) {
                    return None;
                }
                put.push(middle);
                Some(
                    div()
                        .absolute()
                        .top(px(RULE_TOP))
                        .left(px(BLEED + middle - wide / 2.))
                        .w(px(wide))
                        .flex()
                        .justify_center()
                        .text_color(sem.role.text_secondary)
                        .child(text(Variant::Xs, words::whole_time(at))),
                )
            })
            .collect();
        let (bounds, measured) = (self.bounds.clone(), self.width.clone());
        let follow = entity.clone();
        let drawing = canvas(
            move |place, window, _| {
                bounds.set(place);
                let width = f32::from(place.size.width) - 2. * BLEED;
                if width > 0. && (measured.get() - width).abs() > 0.5 {
                    measured.set(width);
                    window.refresh();
                }
            },
            {
                let sem = sem.clone();
                move |place, _, window, cx| {
                    paint::timeline(&scene, &sem, place, window, cx);
                    follow_pointer(follow.clone(), window);
                }
            },
        )
        .absolute()
        .size_full();
        div()
            .id("trim-track")
            .test_support()
            .relative()
            .h(px(HEIGHT))
            .mx(px(-BLEED))
            .child(drawing)
            .child(look)
            .child(slider(
                End::Start,
                start - max_hit,
                start_shown,
                &self.start_focus,
            ))
            .child(slider(End::End, end, end_shown, &self.end_focus))
            .children(labels)
            .on_scroll(cx.listener(|view, event: &ScrollEvent, window, cx| {
                if view.wheel(event.delta.pixel_delta(window.line_height()), false, cx) {
                    cx.stop_propagation();
                }
            }))
    }

    fn actions(&self, clip: Clip, phone: bool, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let hover = sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER);
        let playing = self.playing(cx);
        let keys = !phone;
        let here = |which: End, popped: bool, cx: &mut Context<Self>| {
            let start = which == End::Start;
            let (id, label, small, key, mark) = if start {
                (
                    "trim-start-here",
                    "Start here",
                    "Start",
                    "I",
                    LoungeIcon::ArrowLeftToLine,
                )
            } else {
                (
                    "trim-end-here",
                    "End here",
                    "End",
                    "O",
                    LoungeIcon::ArrowRightToLine,
                )
            };
            let time = words::time(clip.at(which));
            let value = div()
                .flex()
                .gap(px(4.))
                .when(!start, |el| el.justify_end())
                .child(text(Variant::Body2, small).text_color(sem.role.text_secondary))
                .child(
                    text(Variant::Subtitle2, time.clone())
                        .rounded(px(4.))
                        .when(popped, |el| {
                            el.bg(sem.role.accent).text_color(sem.role.on_accent)
                        }),
                );
            let words_of = div()
                .flex()
                .flex_col()
                .when(!start, |el| el.items_end())
                .child(text(Variant::Subtitle2, label).text_color(sem.role.text))
                .child(value);
            let button = div()
                .id(id)
                .test_support()
                .role(Role::Button)
                .aria_label(SharedString::from(format!("{label}, {small} {time}")))
                .tab_index(0)
                .flex_1()
                .min_w(px(118.))
                .min_h(px(56.))
                .px(px(if phone { 8. } else { 16. }))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .rounded_full()
                .bg(sem.role.fill)
                .cursor_pointer()
                .border_2()
                .border_color(transparent_black())
                .focus_visible(|style| style.border_color(sem.role.text))
                .hover(move |style| style.bg(sem.role.fill.blend(hover)))
                .on_click(cx.listener(move |view, event, window, cx| {
                    view.clicked(event, window, cx);
                    view.here(which, window, cx)
                }));
            let mark = icon(mark, 18., sem.role.text);
            if start {
                button
                    .child(mark)
                    .child(words_of)
                    .when(keys, |el| el.child(KeyCap::new(key)))
            } else {
                button
                    .when(keys, |el| el.child(KeyCap::new(key)))
                    .child(words_of)
                    .child(mark)
            }
        };
        let play = div()
            .id("trim-play")
            .test_support()
            .role(Role::Button)
            .aria_label(if playing { "Pause" } else { "Play" })
            .tab_index(0)
            .size(px(56.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(sem.role.fill)
            .cursor_pointer()
            .border_2()
            .border_color(transparent_black())
            .focus_visible(|style| style.border_color(sem.role.text))
            .hover(move |style| style.bg(sem.role.fill.blend(hover)))
            .child(icon(
                if playing {
                    LoungeIcon::Pause
                } else {
                    LoungeIcon::Play
                },
                24.,
                sem.role.text,
            ))
            .on_click(cx.listener(|view, event, window, cx| {
                view.clicked(event, window, cx);
                view.toggle_play(cx)
            }));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(if phone { 6. } else { 8. }))
            .child(here(End::Start, self.popped.0, cx))
            .child(play)
            .child(here(End::End, self.popped.1, cx))
    }

    fn clip_line(&self, clip: Clip, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sem = cx.sem().clone();
        let size = self
            .rate
            .map(|rate| words::about_megabytes((clip.length() * rate as f64) as u64));
        let mut line = format!("Clip: {}", words::span(clip.length()));
        if let Some(size) = size {
            line = format!("{line}, {size}");
        }
        div()
            .id("trim-clip-line")
            .test_support()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap_x(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(12.)).rounded(px(3.)).bg(sem.role.accent))
                    .child(text(Variant::Subtitle2, line).text_color(sem.role.text)),
            )
            .child(
                text(Variant::Body2, format!("Now at {}", words::time(clip.head)))
                    .text_color(sem.role.text_secondary),
            )
    }

    fn waiting_box(&self, window: &Window) -> AnyElement {
        let radius = px(10.);
        div()
            .id("trim-loading")
            .test_support()
            .relative()
            .w_full()
            .h(px(picture_height(self.width.get(), window)))
            .rounded(radius)
            .bg(black())
            .child(loading_view("trim-loading-view", self.slow).radius(radius))
            .into_any_element()
    }

    /// What stands in the trimmer's place while there is no clip to trim.
    fn no_clip(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.awaited() {
            return self.waiting_box(window);
        }
        let retry = |id: &'static str, label: &'static str| Button::new(id, label).soft();
        if let Some(failure) = self
            .session
            .active
            .then(|| self.snapshot_error.clone())
            .flatten()
        {
            // The lengths still work, so Capture does.
            return div()
                .id("trim-snapshot-failed")
                .test_support()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(self.last_row(cx))
                .child(Alert::new(
                    "replay-trim-alert-4",
                    Severity::Warning,
                    failure,
                ))
                .child(
                    div().child(
                        retry("trim-snapshot-retry", "Retry")
                            .on_click(cx.listener(|view, _, _, cx| view.request_snapshot(cx))),
                    ),
                )
                .into_any_element();
        }
        match &self.session.state {
            LoadState::Loading => self.waiting_box(window),
            LoadState::Failed { error } => div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(Alert::new(
                    "replay-trim-alert-1",
                    Severity::Danger,
                    format!("Couldn't load the replay: {}", error.line()),
                ))
                .child(
                    div().child(
                        retry("trim-retry", "Try again")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(TrimEvent::Retry))),
                    ),
                )
                .into_any_element(),
            // The dialog's own status line says it.
            LoadState::Ready => div().into_any_element(),
        }
    }
}

/// What assistive technology needs to move a slider: its limits, and one step of 1 s each way.
fn adjustable<E: StatefulInteractiveElement>(
    slider: E,
    end: Option<End>,
    least: f64,
    most: f64,
    trim: Entity<TrimTimeline>,
) -> E {
    let step = |by: f64| {
        let trim = trim.clone();
        move |_: Option<&gpui_kit::accesskit::ActionData>, _: &mut Window, cx: &mut App| {
            trim.update(cx, |trim, cx| trim.step(end, by, cx));
        }
    };
    slider
        .aria_min_numeric_value(least)
        .aria_max_numeric_value(most)
        .aria_numeric_value_step(STEP)
        .on_a11y_action(AccessibleAction::Increment, step(STEP))
        .on_a11y_action(AccessibleAction::Decrement, step(-STEP))
}

/// One length in the "Last" row, however it takes presses.
fn last_choice<E: Styled + ParentElement>(
    choice: E,
    chosen: bool,
    label: String,
    sem: &crate::theme::Sem,
) -> E {
    let mut choice = choice
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .min_h(px(36.))
        .px(px(2.))
        .rounded_full()
        .whitespace_nowrap()
        .border_2()
        .border_color(transparent_black());
    choice = if chosen {
        choice.bg(sem.role.accent).text_color(sem.role.on_accent)
    } else {
        choice.text_color(sem.role.text)
    };
    choice.child(text(Variant::Subtitle2, label))
}

/// The one handler of every drag: moves and the release are heard wherever the pointer is.
fn follow_pointer(entity: Entity<TrimTimeline>, window: &mut Window) {
    let moved = entity.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase != DispatchPhase::Capture || moved.read(cx).drag.is_none() {
            return;
        }
        let x = f64::from(event.position.x);
        moved.update(cx, |view, cx| match event.pressed_button {
            Some(MouseButton::Left) => view.pointer_moved(x, cx),
            // Let go where no release reached the window.
            _ => view.released(x, cx),
        });
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase != DispatchPhase::Capture
            || event.button != MouseButton::Left
            || entity.read(cx).drag.is_none()
        {
            return;
        }
        let x = f64::from(event.position.x);
        entity.update(cx, |view, cx| view.released(x, cx));
    });
}

impl Render for TrimTimeline {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phone = is_phone(window);
        let waiting = self.watch_wait(cx);
        let body = match self.clip {
            Some(mut clip) => {
                if self.playing(cx) {
                    self.take_position(cx);
                    window.request_animation_frame();
                    clip = self.clip.unwrap_or(clip);
                }
                if !self.focused_once {
                    // So that I, O and Space work at once.
                    self.focused_once = true;
                    // Never from a text field: its letters would cut the clip.
                    if !window.has_focused_input(cx) {
                        let focus = self.head_focus.clone();
                        window.focus(&focus, cx);
                    }
                }
                let end = if self.start_focus.is_focused(window) {
                    Some(End::Start)
                } else if self.end_focus.is_focused(window) {
                    Some(End::End)
                } else {
                    None
                };
                self.focus_moved(end, cx);
                let clip = self.clip.unwrap_or(clip);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(self.last_row(cx))
                    .child(self.picture(clip, window, cx))
                    .child(self.zoom_row(clip, window, cx).mb(px(-8.)))
                    .child(self.timeline(clip, window, cx))
                    .child(self.actions(clip, phone, cx))
                    .child(self.clip_line(clip, cx))
                    .into_any_element()
            }
            None => self.no_clip(window, cx),
        };
        div()
            .id("trim-timeline")
            .test_support()
            .relative()
            .w_full()
            .child(body)
            .when(waiting, |el| {
                el.child(live_node(
                    "trim-loading-status",
                    loading_words(self.slow),
                    Live::Polite,
                ))
            })
    }
}

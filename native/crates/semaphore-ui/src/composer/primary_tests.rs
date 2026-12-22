//! Linux primary selection: middle-click paste at the pointer and mouse selections published on
//! release, on the kit's real fields.

use crate::kit::{BehaviourRoot, Menu, MenuItem};
use core::prelude::v1::test;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::*;

struct TextHost {
    field: Entity<TextareaState>,
    disabled: bool,
    readonly: bool,
}

impl Render for TextHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div().w(px(300.)).h(px(120.)).flex().child(
                Textarea::new(&self.field)
                    .disabled(self.disabled)
                    .readonly(self.readonly),
            ),
        )
    }
}

struct LineHost {
    field: Entity<InputState>,
}

impl Render for LineHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .w(px(300.))
                .h(px(60.))
                .flex()
                .child(Input::new(&self.field)),
        )
    }
}

struct MenuHost {
    field: Entity<TextareaState>,
    menu_open: bool,
}

impl Render for MenuHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let menu = self.menu_open.then(|| {
            div().absolute().top_0().left(px(250.)).child(
                Menu::new("Primary menu", [MenuItem::new("pin", "Pin", |_, _| {})])
                    .id("primary-menu")
                    .on_close(move |_, _, cx| {
                        view.update(cx, |host, cx| {
                            host.menu_open = false;
                            cx.notify();
                        })
                        .ok();
                    }),
            )
        });
        BehaviourRoot::new(
            div()
                .size_full()
                .child(
                    div()
                        .w(px(500.))
                        .h(px(120.))
                        .flex()
                        .child(Textarea::new(&self.field)),
                )
                .children(menu),
        )
    }
}

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
    });
}

fn window_options() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Point::default(),
            size: size(px(600.), px(400.)),
        })),
        ..Default::default()
    }
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .expect("window");
    cx.run_until_parked();
}

fn open_textarea(cx: &mut TestAppContext, text: &str) -> (AnyWindowHandle, Entity<TextareaState>) {
    let (window, field, _) = open_textarea_with(cx, text, false, false);
    (window, field)
}

fn open_textarea_with(
    cx: &mut TestAppContext,
    text: &str,
    disabled: bool,
    readonly: bool,
) -> (AnyWindowHandle, Entity<TextareaState>, Entity<TextHost>) {
    init(cx);
    let text = text.to_owned();
    let (window, field, host) = cx.update(|cx| {
        let mut field = None;
        let (window, host) = gpui_kit::open_window(window_options(), cx, |window, cx| {
            let state = cx.new(|cx| TextareaState::new(window, cx).default_value(text));
            field = Some(state.clone());
            cx.new(|_| TextHost {
                field: state,
                disabled,
                readonly,
            })
        })
        .expect("window");
        (window, field.expect("field"), host)
    });
    draw(cx, window);
    (window, field, host)
}

fn open_input(
    cx: &mut TestAppContext,
    text: &str,
    masked: bool,
) -> (AnyWindowHandle, Entity<InputState>) {
    init(cx);
    let text = text.to_owned();
    let (window, field) = cx.update(|cx| {
        let mut field = None;
        let (window, _) = gpui_kit::open_window(window_options(), cx, |window, cx| {
            let state = cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(masked)
                    .default_value(text)
            });
            field = Some(state.clone());
            cx.new(|_| LineHost { field: state })
        })
        .expect("window");
        (window, field.expect("field"))
    });
    draw(cx, window);
    (window, field)
}

fn open_menu_over_textarea(
    cx: &mut TestAppContext,
    text: &str,
) -> (AnyWindowHandle, Entity<TextareaState>, Entity<MenuHost>) {
    init(cx);
    let text = text.to_owned();
    let (window, field, host) = cx.update(|cx| {
        let mut field = None;
        let (window, host) = gpui_kit::open_window(window_options(), cx, |window, cx| {
            let state = cx.new(|cx| TextareaState::new(window, cx).default_value(text));
            field = Some(state.clone());
            cx.new(|_| MenuHost {
                field: state,
                menu_open: true,
            })
        })
        .expect("window");
        (window, field.expect("field"), host)
    });
    draw(cx, window);
    (window, field, host)
}

fn set_primary(cx: &mut TestAppContext, text: &str) {
    cx.update(|cx| cx.write_to_primary(ClipboardItem::new_string(text.to_owned())));
}

fn primary_text(cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| {
        cx.read_from_primary().and_then(|item| {
            let text: String = item
                .entries()
                .iter()
                .filter_map(|entry| match entry {
                    ClipboardEntry::String(string) => Some(string.text.as_str()),
                    _ => None,
                })
                .collect();
            (!text.is_empty()).then_some(text)
        })
    })
}

fn middle_press(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    cx.update_window(window, |_, window, cx| {
        window.pointer_down(at, MouseButton::Middle, cx);
        window.pointer_up(at, MouseButton::Middle, cx);
    })
    .expect("window");
    cx.run_until_parked();
}

fn click_with(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<Pixels>,
    count: usize,
    modifiers: Modifiers,
) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.dispatch_event(
            MouseMoveEvent {
                position: at,
                pressed_button: None,
                modifiers,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers,
                click_count: count,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers,
                click_count: count,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    })
    .expect("window");
    cx.run_until_parked();
}

fn drag(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    from: Point<Pixels>,
    to: Point<Pixels>,
    release_at: Point<Pixels>,
) {
    cx.update_window(window, |_, window, cx| {
        window.pointer_down(from, MouseButton::Left, cx);
        window.pointer_move(to, Some(MouseButton::Left), cx);
        window.pointer_up(release_at, MouseButton::Left, cx);
    })
    .expect("window");
    cx.run_until_parked();
}

fn textarea_bounds(
    field: &Entity<TextareaState>,
    cx: &mut TestAppContext,
    range: std::ops::Range<usize>,
) -> Bounds<Pixels> {
    cx.update(|cx| field.read(cx).range_to_bounds(&range).expect("bounds"))
}

fn input_bounds(
    field: &Entity<InputState>,
    cx: &mut TestAppContext,
    range: std::ops::Range<usize>,
) -> Bounds<Pixels> {
    cx.update(|cx| field.read(cx).range_to_bounds(&range).expect("bounds"))
}

fn textarea_value(field: &Entity<TextareaState>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| field.read(cx).value().to_string())
}

fn textarea_selected(field: &Entity<TextareaState>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| field.read(cx).selected_value().to_string())
}

fn input_value(field: &Entity<InputState>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| field.read(cx).value().to_string())
}

fn focused_textarea(
    field: &Entity<TextareaState>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) -> bool {
    cx.update_window(window, |_, window, cx| {
        field.read(cx).focus_handle(cx).is_focused(window)
    })
    .expect("window")
}

#[gpui_kit::test]
fn middle_press_pastes_at_the_pointer_and_focuses_the_field(cx: &mut TestAppContext) {
    let (window, field) = open_textarea(cx, "abcdef");
    set_primary(cx, "XY");
    cx.update_window(window, |_, window, cx| {
        field.update(cx, |field, cx| field.set_selected_range(0..0, cx));
        window.blur(cx);
    })
    .expect("window");
    assert!(!focused_textarea(&field, window, cx));

    let target = textarea_bounds(&field, cx, 3..4);
    let at = point(target.left() + target.size.width * 0.25, target.center().y);
    middle_press(cx, window, at);

    assert_eq!(textarea_value(&field, cx), "abcXYdef");
    assert!(focused_textarea(&field, window, cx));
}

#[gpui_kit::test]
fn middle_paste_is_one_undo_step(cx: &mut TestAppContext) {
    let (window, field) = open_textarea(cx, "abcdef");
    set_primary(cx, "XY");
    let target = textarea_bounds(&field, cx, 3..4);
    let at = point(target.left() + target.size.width * 0.25, target.center().y);
    middle_press(cx, window, at);
    assert_eq!(textarea_value(&field, cx), "abcXYdef");

    cx.update_window(window, |_, window, cx| window.press("ctrl-z", cx))
        .expect("window");
    cx.run_until_parked();
    assert_eq!(textarea_value(&field, cx), "abcdef");
}

#[gpui_kit::test]
fn middle_press_does_nothing_in_a_readonly_or_disabled_field(cx: &mut TestAppContext) {
    for (readonly, disabled) in [(true, false), (false, true)] {
        let (window, field, host) = open_textarea_with(cx, "abcdef", disabled, readonly);
        set_primary(cx, "XY");
        cx.update_window(window, |_, window, cx| window.blur(cx))
            .expect("window");
        assert!(
            !cx.update(|cx| field.read(cx).is_editable()),
            "readonly={readonly} disabled={disabled}"
        );
        let target = textarea_bounds(&field, cx, 3..4);
        let at = point(target.left() + target.size.width * 0.25, target.center().y);
        middle_press(cx, window, at);
        assert_eq!(
            textarea_value(&field, cx),
            "abcdef",
            "readonly={readonly} disabled={disabled}"
        );

        host.update(cx, |host, cx| {
            host.readonly = false;
            host.disabled = false;
            cx.notify();
        });
        draw(cx, window);
        cx.update_window(window, |_, window, cx| window.blur(cx))
            .expect("window");
        middle_press(cx, window, at);
        assert_eq!(textarea_value(&field, cx), "abcXYdef");
    }
}

#[gpui_kit::test]
fn middle_press_ignores_an_empty_or_non_text_primary(cx: &mut TestAppContext) {
    let (window, field) = open_textarea(cx, "abcdef");
    cx.update_window(window, |_, window, cx| {
        field.update(cx, |field, cx| field.set_selected_range(1..4, cx));
        window.blur(cx);
    })
    .expect("window");
    assert!(!focused_textarea(&field, window, cx));
    let target = textarea_bounds(&field, cx, 3..4);
    let at = point(target.left() + target.size.width * 0.25, target.center().y);

    cx.update(|cx| cx.write_to_primary(ClipboardItem::new_string(String::new())));
    middle_press(cx, window, at);
    assert_eq!(textarea_value(&field, cx), "abcdef");
    assert_eq!(
        cx.update(|cx| field.read(cx).selected_range()),
        1..4,
        "empty: selection unchanged"
    );
    assert!(
        !focused_textarea(&field, window, cx),
        "empty: focus unchanged"
    );

    let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
    cx.update(|cx| {
        cx.write_to_primary(ClipboardItem {
            entries: vec![ClipboardEntry::Image(image)],
        })
    });
    middle_press(cx, window, at);
    assert_eq!(textarea_value(&field, cx), "abcdef");
    assert_eq!(
        cx.update(|cx| field.read(cx).selected_range()),
        1..4,
        "image: selection unchanged"
    );
    assert!(
        !focused_textarea(&field, window, cx),
        "image: focus unchanged"
    );

    cx.update(|cx| {
        cx.write_to_primary(ClipboardItem {
            entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
                vec![std::path::PathBuf::from("/tmp/a.png")].into(),
            ))],
        })
    });
    middle_press(cx, window, at);
    assert_eq!(textarea_value(&field, cx), "abcdef", "never the path");
    assert_eq!(
        cx.update(|cx| field.read(cx).selected_range()),
        1..4,
        "path: selection unchanged"
    );
    assert!(
        !focused_textarea(&field, window, cx),
        "path: focus unchanged"
    );

    set_primary(cx, "Z");
    middle_press(cx, window, at);
    assert_eq!(textarea_value(&field, cx), "abcZdef", "text still pastes");
    assert!(focused_textarea(&field, window, cx));
}

#[gpui_kit::test]
fn middle_press_drops_line_breaks_in_a_single_line_field(cx: &mut TestAppContext) {
    let (window, field) = open_input(cx, "ab", false);
    set_primary(cx, "x\ny\r\nz");
    let target = input_bounds(&field, cx, 1..2);
    let at = point(target.right() + px(2.), target.center().y);
    middle_press(cx, window, at);
    assert_eq!(input_value(&field, cx), "abxyz");
}

#[gpui_kit::test]
fn middle_press_outside_an_open_menu_waits_for_the_menu_to_close(cx: &mut TestAppContext) {
    let (window, field, host) = open_menu_over_textarea(cx, "abcdef");
    set_primary(cx, "XY");
    assert!(cx.update(|cx| host.read(cx).menu_open));
    assert!(!focused_textarea(&field, window, cx));
    let target = textarea_bounds(&field, cx, 3..4);
    let at = point(target.left() + target.size.width * 0.25, target.center().y);
    let menu = cx
        .update_window(window, |_, window, _| window.find("primary-menu").bounds())
        .expect("window");
    assert!(
        !menu.contains(&at),
        "the press is on the field outside the menu"
    );

    middle_press(cx, window, at);
    assert_eq!(
        textarea_value(&field, cx),
        "abcdef",
        "nothing pasted through the menu"
    );
    assert!(
        !focused_textarea(&field, window, cx),
        "the field did not take focus"
    );
    assert!(!cx.update(|cx| host.read(cx).menu_open), "the menu closed");
    assert!(
        cx.update_window(window, |_, window, _| window
            .try_find("primary-menu")
            .is_none())
            .expect("window")
    );

    middle_press(cx, window, at);
    assert_eq!(
        textarea_value(&field, cx),
        "abcXYdef",
        "with the menu gone, it pastes"
    );
    assert!(focused_textarea(&field, window, cx));
}

#[gpui_kit::test]
fn a_middle_click_during_a_left_drag_keeps_the_drag_and_publishes_it(cx: &mut TestAppContext) {
    let (window, field) = open_textarea(cx, "hello world");
    set_primary(cx, "XYZ");
    let all = textarea_bounds(&field, cx, 0..11);
    let start = point(all.left() + px(1.), all.center().y);
    let middle = point(all.left() + all.size.width * 0.4, all.center().y);
    let end = point(all.right() - px(1.), all.center().y);
    cx.update_window(window, |_, window, cx| {
        window.pointer_down(start, MouseButton::Left, cx);
        window.pointer_move(middle, Some(MouseButton::Left), cx);
        window.pointer_down(middle, MouseButton::Middle, cx);
        window.pointer_up(middle, MouseButton::Middle, cx);
        window.pointer_move(end, Some(MouseButton::Left), cx);
        window.pointer_up(end, MouseButton::Left, cx);
    })
    .expect("window");
    cx.run_until_parked();

    assert_eq!(
        textarea_value(&field, cx),
        "hello world",
        "nothing was pasted"
    );
    assert_eq!(primary_text(cx).as_deref(), Some("hello world"));
}

#[gpui_kit::test]
fn double_and_triple_click_publish_their_selections_to_primary(cx: &mut TestAppContext) {
    let (window, field) = open_textarea(cx, "alpha beta\ngamma");
    let word = textarea_bounds(&field, cx, 7..8);
    let at = point(word.left() + word.size.width * 0.25, word.center().y);

    click_with(cx, window, at, 2, Modifiers::default());
    assert_eq!(textarea_selected(&field, cx), "beta");
    assert_eq!(primary_text(cx).as_deref(), Some("beta"));

    click_with(cx, window, at, 3, Modifiers::default());
    let selected = textarea_selected(&field, cx);
    assert_eq!(selected, "alpha beta");
    assert_eq!(primary_text(cx).as_deref(), Some(selected.as_str()));
}

#[gpui_kit::test]
fn shift_click_extends_the_selection_and_publishes_it(cx: &mut TestAppContext) {
    let (window, field) = open_textarea(cx, "abcdefgh");
    let first = textarea_bounds(&field, cx, 0..1);
    let start = point(first.left() + first.size.width * 0.25, first.center().y);
    let fifth = textarea_bounds(&field, cx, 5..6);
    let end = point(fifth.left() + fifth.size.width * 0.25, fifth.center().y);

    click_with(cx, window, start, 1, Modifiers::default());
    assert_eq!(cx.update(|cx| field.read(cx).selected_range()), 0..0);
    click_with(
        cx,
        window,
        end,
        1,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(textarea_selected(&field, cx), "abcde");
    assert_eq!(primary_text(cx).as_deref(), Some("abcde"));
}

#[gpui_kit::test]
fn dragging_in_a_field_writes_primary_without_touching_the_clipboard(cx: &mut TestAppContext) {
    let (window, field) = open_textarea(cx, "hello world");
    cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
    let all = textarea_bounds(&field, cx, 0..11);
    let from = point(all.left() + px(1.), all.center().y);
    let to = point(all.right() - px(1.), all.center().y);
    drag(cx, window, from, to, to);

    assert_eq!(primary_text(cx).as_deref(), Some("hello world"));
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("keep")
    );
}

#[gpui_kit::test]
fn releasing_outside_the_field_writes_primary(cx: &mut TestAppContext) {
    let (window, field) = open_textarea(cx, "hello world");
    let all = textarea_bounds(&field, cx, 0..11);
    let from = point(all.left() + px(1.), all.center().y);
    let to = point(all.right() - px(1.), all.center().y);
    let outside = point(px(500.), px(300.));
    drag(cx, window, from, to, outside);

    assert_eq!(primary_text(cx).as_deref(), Some("hello world"));
}

#[gpui_kit::test]
fn a_masked_field_never_writes_primary(cx: &mut TestAppContext) {
    let (window, field) = open_input(cx, "secret", true);
    set_primary(cx, "keep");
    let all = input_bounds(&field, cx, 0..6);
    let from = point(all.left() + px(1.), all.center().y);
    let to = point(all.right() - px(1.), all.center().y);
    drag(cx, window, from, to, to);

    assert_eq!(primary_text(cx).as_deref(), Some("keep"));
    assert_eq!(input_value(&field, cx), "secret");

    // The same selection publishes once the field is no longer masked.
    cx.update_window(window, |_, window, cx| {
        field.update(cx, |field, cx| field.set_masked(false, window, cx));
    })
    .expect("window");
    draw(cx, window);
    let all = input_bounds(&field, cx, 0..6);
    let from = point(all.left() + px(1.), all.center().y);
    let to = point(all.right() - px(1.), all.center().y);
    drag(cx, window, from, to, to);
    assert_eq!(primary_text(cx).as_deref(), Some("secret"));
}

#[cfg(not(target_os = "macos"))]
fn press(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    cx.update_window(window, |_, window, cx| window.press(key, cx))
        .expect("window");
    cx.run_until_parked();
}

#[cfg(not(target_os = "macos"))]
fn set_clipboard(cx: &mut TestAppContext, text: &str) {
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
}

#[cfg(not(target_os = "macos"))]
fn clipboard(cx: &mut TestAppContext) -> String {
    cx.update(|cx| cx.read_from_clipboard())
        .and_then(|item| item.text())
        .unwrap_or_default()
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn the_insert_and_delete_clipboard_keys_paste_copy_and_cut(cx: &mut TestAppContext) {
    let (window, field) = open_textarea(cx, "hello");
    cx.update_window(window, |_, window, cx| {
        field.update(cx, |field, cx| field.focus(window, cx));
    })
    .expect("window");
    draw(cx, window);
    let value = |cx: &mut TestAppContext| cx.update(|cx| field.read(cx).value().to_string());

    set_clipboard(cx, "old");
    press(cx, window, "ctrl-a");
    press(cx, window, "ctrl-insert");
    assert_eq!(clipboard(cx), "hello");
    assert_eq!(value(cx), "hello");

    set_clipboard(cx, "old");
    press(cx, window, "shift-delete");
    assert_eq!(clipboard(cx), "hello", "cut, not only deleted");
    assert_eq!(value(cx), "");

    press(cx, window, "shift-insert");
    assert_eq!(value(cx), "hello");
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn a_password_field_is_never_copied_or_cut_by_those_keys(cx: &mut TestAppContext) {
    let (window, field) = open_input(cx, "hunter2", true);
    cx.update_window(window, |_, window, cx| {
        field.update(cx, |field, cx| field.focus(window, cx));
    })
    .expect("window");
    draw(cx, window);
    set_clipboard(cx, "sentinel");
    press(cx, window, "ctrl-a");
    press(cx, window, "ctrl-insert");
    press(cx, window, "shift-delete");
    assert_eq!(clipboard(cx), "sentinel");
    assert_eq!(
        cx.update(|cx| field.read(cx).value().to_string()),
        "hunter2"
    );
}

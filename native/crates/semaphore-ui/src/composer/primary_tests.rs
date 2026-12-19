//! Linux primary selection: middle-click paste at the pointer and mouse selections published on
//! release, on the kit's real fields.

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
    let target = textarea_bounds(&field, cx, 3..4);
    let at = point(target.left() + target.size.width * 0.25, target.center().y);

    cx.update(|cx| cx.write_to_primary(ClipboardItem::new_string(String::new())));
    middle_press(cx, window, at);
    assert_eq!(textarea_value(&field, cx), "abcdef");

    let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
    cx.update(|cx| {
        cx.write_to_primary(ClipboardItem {
            entries: vec![ClipboardEntry::Image(image)],
        })
    });
    middle_press(cx, window, at);
    assert_eq!(textarea_value(&field, cx), "abcdef");

    cx.update(|cx| {
        cx.write_to_primary(ClipboardItem {
            entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
                vec![std::path::PathBuf::from("/tmp/a.png")].into(),
            ))],
        })
    });
    middle_press(cx, window, at);
    assert_eq!(textarea_value(&field, cx), "abcdef", "never the path");

    set_primary(cx, "Z");
    middle_press(cx, window, at);
    assert_eq!(textarea_value(&field, cx), "abcZdef", "text still pastes");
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

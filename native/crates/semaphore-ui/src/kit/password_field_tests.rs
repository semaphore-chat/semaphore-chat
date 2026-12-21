//! `PasswordField` in a real window: the reveal toggle's name and pressed state, the text through
//! a toggle, the handler, and disabled.

use super::{PasswordField, text_state};
use crate::dms::rig::{Rig, rig};
use core::prelude::v1::test;
use gpui_kit::component::input::{Copy, InputState};
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::*;

/// A field whose visibility the view owns, as a dialog that fills it in would; each toggle is
/// emitted.
struct Harness {
    state: Entity<InputState>,
    visible: bool,
    controlled: bool,
    disabled: bool,
}

impl EventEmitter<bool> for Harness {}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let field = PasswordField::new("pw", &self.state, "New password")
            .disabled(self.disabled)
            .on_visibility(move |visible, _, cx| {
                view.update(cx, |this, cx| {
                    this.visible = visible;
                    cx.emit(visible);
                    cx.notify();
                })
                .ok();
            });
        div().child(if self.controlled {
            field.visible(self.visible)
        } else {
            field
        })
    }
}

fn harness(cx: &mut TestAppContext, controlled: bool, disabled: bool) -> Rig<Harness, bool> {
    let rig = rig(cx, 600., move |window, cx| {
        let state = text_state(window, cx, false);
        state.update(cx, |state, cx| state.set_value("hunter2", window, cx));
        Harness {
            state,
            visible: false,
            controlled,
            disabled,
        }
    });
    rig.with(cx, |_, window, _| window.activate_window());
    rig
}

fn toggle_id() -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new("pw".into()), "toggle".into())
}

fn pressed(rig: &Rig<Harness, bool>, cx: &mut TestAppContext) -> Option<bool> {
    rig.with(cx, |_, window, _| {
        window.find_by_label("Show password").checked()
    })
}

/// Whether the input masks its text (a masked input keeps its value out of the clipboard), and its value.
fn masked(rig: &Rig<Harness, bool>, cx: &mut TestAppContext) -> (bool, String) {
    let state = rig.with(cx, |view, window, cx| {
        let state = view.read(cx).state.clone();
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
        state.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        state
    });
    rig.with(cx, |_, window, cx| {
        window.dispatch_action(Box::new(Copy), cx)
    });
    rig.with(cx, |_, _, cx| {
        (
            cx.read_from_clipboard().and_then(|item| item.text()) == Some("sentinel".into()),
            state.read(cx).value().to_string(),
        )
    })
}

#[gpui_kit::test]
fn the_toggle_is_named_and_pressed_once_shown(cx: &mut TestAppContext) {
    let rig = harness(cx, false, false);
    assert_eq!(pressed(&rig, cx), Some(false));
    rig.with(cx, |_, window, cx| window.click(toggle_id(), cx));
    // The name stays "Show password": the pressed state carries the rest.
    assert_eq!(pressed(&rig, cx), Some(true));
    rig.with(cx, |_, window, cx| window.click(toggle_id(), cx));
    assert_eq!(pressed(&rig, cx), Some(false));
}

#[gpui_kit::test]
fn the_text_survives_a_toggle_and_the_mask_follows(cx: &mut TestAppContext) {
    let rig = harness(cx, false, false);
    assert_eq!(masked(&rig, cx), (true, "hunter2".into()));
    rig.with(cx, |_, window, cx| window.click(toggle_id(), cx));
    assert_eq!(masked(&rig, cx), (false, "hunter2".into()));
    rig.with(cx, |_, window, cx| window.click(toggle_id(), cx));
    assert_eq!(masked(&rig, cx), (true, "hunter2".into()));
}

#[gpui_kit::test]
fn the_handler_hears_the_new_visibility(cx: &mut TestAppContext) {
    let rig = harness(cx, true, false);
    rig.with(cx, |_, window, cx| window.click(toggle_id(), cx));
    rig.with(cx, |_, window, cx| window.click(toggle_id(), cx));
    assert_eq!(rig.events(), [true, false]);
}

#[gpui_kit::test]
fn a_controlled_field_shows_what_the_caller_says(cx: &mut TestAppContext) {
    let rig = harness(cx, true, false);
    rig.with(cx, |view, _, cx| {
        view.update(cx, |this, cx| {
            this.visible = true;
            cx.notify();
        })
    });
    assert_eq!(masked(&rig, cx), (false, "hunter2".into()));
    assert_eq!(pressed(&rig, cx), Some(true));
}

#[gpui_kit::test]
fn a_disabled_field_ignores_the_toggle(cx: &mut TestAppContext) {
    let rig = harness(cx, false, true);
    rig.with(cx, |_, window, cx| window.click(toggle_id(), cx));
    assert!(rig.events().is_empty());
    assert_eq!(masked(&rig, cx), (true, "hunter2".into()));
    assert_eq!(pressed(&rig, cx), Some(false));
}

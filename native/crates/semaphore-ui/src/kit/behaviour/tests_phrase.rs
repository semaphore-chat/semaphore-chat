//! The typed confirmation: the rule, and the host's field (focus, Enter, lock, failure, Escape).

use super::{BehaviourRoot, ConfirmOptions, confirm_destructive, confirms_phrase};
use crate::dms::rig::{Rig, rig};
use crate::kit::Button;
use core::prelude::v1::test;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[test]
fn a_phrase_is_the_same_text_with_spaces_around_ignored() {
    for (typed, phrase, ok) in [
        ("Lumen Studio", "Lumen Studio", true),
        ("  Lumen Studio ", "Lumen Studio", true),
        ("Lumen Studio", " Lumen Studio  ", true),
        ("lumen studio", "Lumen Studio", false),
        ("Lumen  Studio", "Lumen Studio", false),
        ("Lumen", "Lumen Studio", false),
        ("Cafe", "Caf\u{e9}", false),
        ("Cafe\u{301}", "Caf\u{e9}", false),
        ("", "", false),
        ("   ", "  ", false),
        // One set of edge spaces in every client: Unicode White_Space and U+FEFF.
        ("\u{feff}Lumen", "Lumen", true),
        ("Lumen", "\u{feff}Lumen", true),
        ("\u{85}Lumen\u{85}", "Lumen", true),
        ("\u{a0}Lumen\u{3000}", "Lumen", true),
        ("\u{1c}Lumen", "Lumen", false),
        ("Lumen\u{200b}", "Lumen", false),
        ("\u{feff}", "\u{feff}", false),
    ] {
        assert_eq!(
            confirms_phrase(typed, phrase),
            ok,
            "{typed:?} vs {phrase:?}"
        );
    }
}

/// A screen with one typed confirmation whose action fails after a second.
struct Bench {
    runs: Rc<Cell<u32>>,
}

impl EventEmitter<()> for Bench {}

impl Render for Bench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let runs = self.runs.clone();
        let remove = confirm_destructive(
            "delete-community",
            ConfirmOptions::new(
                "Delete Lumen Studio?",
                "It goes for everyone.",
                "Delete community",
                move |window, cx| {
                    runs.set(runs.get() + 1);
                    window.spawn(cx, async move |cx| {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        Err("No.".to_owned())
                    })
                },
            )
            .phrase("Lumen Studio", "Community name"),
            window,
            cx,
        );
        let request = remove.request.clone();
        BehaviourRoot::new(
            div()
                .size_full()
                .relative()
                .child(
                    Button::new("delete", "Delete")
                        .on_click(move |_, window, cx| request(window, cx)),
                )
                .children(remove.dialog),
        )
    }
}

fn typed(rig: &Rig<Bench, ()>, cx: &mut TestAppContext, text: &str) {
    VisualTestContext::from_window(rig.window, cx).simulate_input(text);
    cx.run_until_parked();
    rig.with(cx, |_, _, _| {});
}

fn keys(rig: &Rig<Bench, ()>, cx: &mut TestAppContext, keys: &str) {
    VisualTestContext::from_window(rig.window, cx).simulate_keystrokes(keys);
    cx.run_until_parked();
    rig.with(cx, |_, _, _| {});
}

fn value(rig: &Rig<Bench, ()>, cx: &mut TestAppContext) -> String {
    rig.with(cx, |_, window, _| {
        window
            .find("confirm-phrase")
            .value()
            .map(str::to_owned)
            .unwrap_or_default()
    })
}

/// One press and release: a press alone reads as a held key to the overlay stack.
fn escape(rig: &Rig<Bench, ()>, cx: &mut TestAppContext) {
    rig.with(cx, |_, window, cx| window.key_down("escape", false, cx));
    rig.with(cx, |_, window, cx| window.key_up("escape", cx));
    rig.with(cx, |_, _, _| {});
}

#[gpui_kit::test]
fn the_field_has_first_focus_and_enter_confirms_only_a_match(cx: &mut TestAppContext) {
    let runs = Rc::new(Cell::new(0));
    let shared = runs.clone();
    let rig: Rig<Bench, ()> = rig(cx, 900., move |_, _| Bench { runs: shared });
    rig.with(cx, |_, window, _| window.activate_window());
    rig.click(cx, "delete");
    rig.with(cx, |_, _, _| {});
    // Typed without a click: focus started in the field.
    typed(&rig, cx, "Lumen");
    assert_eq!(value(&rig, cx), "Lumen");
    keys(&rig, cx, "enter");
    rig.click(cx, "confirm-run");
    assert_eq!(runs.get(), 0);
    typed(&rig, cx, " Studio");
    keys(&rig, cx, "enter");
    assert_eq!(runs.get(), 1);
    // Locked while working: more typing and Enter change nothing.
    typed(&rig, cx, "x");
    keys(&rig, cx, "enter");
    escape(&rig, cx);
    assert_eq!(runs.get(), 1);
    assert_eq!(value(&rig, cx), "Lumen Studio");
    // The failure keeps the dialog and the text.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(rig.has(cx, "confirm-error"));
    assert_eq!(value(&rig, cx), "Lumen Studio");
    escape(&rig, cx);
    assert!(!rig.has(cx, "confirm-run"));
    // Opened again, the field starts empty.
    rig.click(cx, "delete");
    assert_eq!(value(&rig, cx), "");
}

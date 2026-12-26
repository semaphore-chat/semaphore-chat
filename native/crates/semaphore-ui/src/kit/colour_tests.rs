//! `ColourField` in a real window: typing, pasting, clearing, the swatches and the keyboard; and
//! the preview's inks.

use super::colour::preview_ink;
use super::{ColourField, ColourFieldEvent, parse_hex, people_swatches};
use crate::dms::rig::{Rig, rig};
use crate::theme::{DEFAULT_BASE, ThemeInput};
use core::prelude::v1::test;
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::*;
use semaphore_design::{Intensity, Mode};

type Field = Rig<ColourField, ColourFieldEvent>;

fn field(cx: &mut TestAppContext, value: Option<&'static str>, none: bool) -> Field {
    let rig = rig(cx, 600., move |window, cx| {
        let mut field = ColourField::new("cf", "Name colour", people_swatches(), window, cx);
        if none {
            field = field.none_label("No colour");
        }
        field.set_value(value, window, cx);
        field
    });
    rig.with(cx, |_, window, _| window.activate_window());
    rig
}

fn changed(value: &str) -> ColourFieldEvent {
    ColourFieldEvent::Changed(Some(value.into()))
}

fn keys(rig: &Field, cx: &mut TestAppContext, keys: &str) {
    cx.simulate_keystrokes(rig.window, keys);
    rig.with(cx, |_, _, _| {});
}

fn typed(rig: &Field, cx: &mut TestAppContext, text: &str) {
    cx.simulate_input(rig.window, text);
    rig.with(cx, |_, _, _| {});
}

/// Focus in the hex field with everything in it selected.
fn select_hex(rig: &Field, cx: &mut TestAppContext) {
    rig.click(cx, "cf-hex");
    keys(rig, cx, "ctrl-a");
}

fn invalid(rig: &Field, cx: &mut TestAppContext) -> bool {
    rig.with(cx, |view, _, cx| view.read(cx).is_invalid(cx))
}

fn value(rig: &Field, cx: &mut TestAppContext) -> Option<String> {
    rig.with(cx, |view, _, cx| view.read(cx).value().map(str::to_owned))
}

#[test]
fn hex_is_read_with_or_without_the_hash_and_in_short() {
    for (text, expected) in [
        ("#8E75FF", Some("#8e75ff")),
        ("8e75ff", Some("#8e75ff")),
        (" #abc ", Some("#aabbcc")),
        ("abc", Some("#aabbcc")),
        ("", None),
        ("#", None),
        ("#abcd", None),
        ("#12345g", None),
        ("##123456", None),
        ("red", None),
        ("ééé", None),
    ] {
        assert_eq!(parse_hex(text).as_deref(), expected, "{text:?}");
    }
}

#[gpui_kit::test]
fn a_typed_bad_hex_is_said_and_chooses_nothing(cx: &mut TestAppContext) {
    let rig = field(cx, Some("#8e75ff"), true);
    select_hex(&rig, cx);
    typed(&rig, cx, "#12345g");
    assert!(invalid(&rig, cx));
    keys(&rig, cx, "enter");
    assert!(rig.events().is_empty());
    assert_eq!(value(&rig, cx).as_deref(), Some("#8e75ff"));
}

#[gpui_kit::test]
fn six_digits_are_taken_at_once_and_three_on_enter(cx: &mut TestAppContext) {
    let rig = field(cx, None, true);
    select_hex(&rig, cx);
    typed(&rig, cx, "#FF0000");
    assert_eq!(rig.events(), [changed("#ff0000")]);
    rig.clear();
    keys(&rig, cx, "ctrl-a");
    typed(&rig, cx, "#0f0");
    assert!(rig.events().is_empty(), "may be on its way to six");
    assert!(!invalid(&rig, cx));
    keys(&rig, cx, "enter");
    assert_eq!(rig.events(), [changed("#00ff00")]);
}

#[gpui_kit::test]
fn pasting_works_with_and_without_the_hash(cx: &mut TestAppContext) {
    let rig = field(cx, None, true);
    for (pasted, expected) in [("#123456", "#123456"), ("ABCDEF", "#abcdef")] {
        rig.clear();
        select_hex(&rig, cx);
        cx.write_to_clipboard(ClipboardItem::new_string(pasted.into()));
        keys(&rig, cx, "ctrl-v");
        assert_eq!(rig.events(), [changed(expected)], "{pasted}");
    }
}

#[gpui_kit::test]
fn emptying_the_field_clears_the_colour(cx: &mut TestAppContext) {
    let rig = field(cx, Some("#123456"), true);
    select_hex(&rig, cx);
    keys(&rig, cx, "backspace");
    assert!(!invalid(&rig, cx), "empty is not an error");
    keys(&rig, cx, "enter");
    assert_eq!(rig.events(), [ColourFieldEvent::Changed(None)]);
}

#[gpui_kit::test]
fn without_a_none_choice_an_emptied_field_takes_its_colour_back(cx: &mut TestAppContext) {
    let rig = field(cx, Some("#123456"), false);
    select_hex(&rig, cx);
    keys(&rig, cx, "backspace enter");
    assert!(rig.events().is_empty());
    assert_eq!(value(&rig, cx).as_deref(), Some("#123456"));
    assert!(!rig.has(cx, "cf-swatch-none"));
}

#[gpui_kit::test]
fn swatches_choose_and_replace_what_was_typed(cx: &mut TestAppContext) {
    let rig = field(cx, None, true);
    let pink = people_swatches()[0].value.to_string();
    select_hex(&rig, cx);
    typed(&rig, cx, "nonsense");
    assert!(invalid(&rig, cx));
    let id = format!("cf-swatch-{}", &pink[1..]);
    rig.click(cx, &id);
    assert_eq!(rig.events(), [changed(&pink)]);
    assert!(!invalid(&rig, cx));
    // The chosen one again, over new nonsense: no second change, and the text comes back.
    select_hex(&rig, cx);
    typed(&rig, cx, "zz");
    rig.click(cx, &id);
    assert_eq!(rig.events(), [changed(&pink)]);
    assert!(!invalid(&rig, cx));
    rig.click(cx, "cf-swatch-none");
    assert_eq!(value(&rig, cx), None);
}

#[gpui_kit::test]
fn arrows_move_and_choose_among_the_swatches(cx: &mut TestAppContext) {
    let rig = field(cx, None, true);
    let swatches = people_swatches();
    rig.click(cx, "cf-swatch-none");
    rig.clear();
    // "No colour" is last: right wraps to the first swatch, left comes back.
    keys(&rig, cx, "right");
    keys(&rig, cx, "right");
    keys(&rig, cx, "left");
    keys(&rig, cx, "left");
    assert_eq!(
        rig.events(),
        [
            changed(&swatches[0].value),
            changed(&swatches[1].value),
            changed(&swatches[0].value),
            ColourFieldEvent::Changed(None),
        ]
    );
}

#[gpui_kit::test]
fn a_screen_reader_hears_the_names_and_which_is_chosen(cx: &mut TestAppContext) {
    let rig = field(cx, Some("#123456"), true);
    let checked = |label: &'static str, cx: &mut TestAppContext| {
        rig.with(cx, move |_, window, _| {
            window.find_by_label(label).checked()
        })
    };
    let first = people_swatches()[0].value.to_string();
    rig.with(cx, move |view, window, cx| {
        view.update(cx, |field, cx| field.set_value(Some(&first), window, cx))
    });
    assert_eq!(checked("Pink", cx), Some(true));
    assert_eq!(checked("Orange", cx), Some(false));
    assert_eq!(checked("No colour", cx), Some(false));
}

#[gpui_kit::test]
fn a_disabled_field_takes_nothing(cx: &mut TestAppContext) {
    let rig = field(cx, Some("#123456"), true);
    rig.with(cx, |view, _, cx| {
        view.update(cx, |field, cx| field.set_disabled(true, cx))
    });
    rig.click(cx, "cf-swatch-none");
    assert!(rig.events().is_empty());
    assert_eq!(value(&rig, cx).as_deref(), Some("#123456"));
}

#[test]
fn the_preview_draws_each_theme_with_its_own_ink() {
    let input = ThemeInput::new(DEFAULT_BASE, Mode::Dark, Intensity::Minimal);
    let other = ThemeInput::new(DEFAULT_BASE, Mode::Light, Intensity::Minimal);
    let dark = preview_ink(input, Some("#000080"));
    let light = preview_ink(other, Some("#000080"));
    assert!(dark.l > light.l, "navy is lifted on dark");
    assert_ne!(preview_ink(input, None), preview_ink(other, None));
}

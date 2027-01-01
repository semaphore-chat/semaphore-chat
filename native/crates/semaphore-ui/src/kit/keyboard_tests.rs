//! The roving controls in a real window: Tab reaches one stop per group, and the arrows (and
//! Home and End for tabs) move focus and selection together.

use super::{Button, RadioGroup, RadioOption, Tabs, TriState, TriStateValue};
use crate::dms::rig::{Rig, rig};
use core::prelude::v1::test;
use gpui_kit::*;

/// What the group under test is.
#[derive(Clone, Copy, PartialEq)]
enum Under {
    Radios,
    RadiosTracked,
    Tabs,
    TriState,
    TriStateBlocked,
    TriStateDisabled,
}

/// A button, the group, a button: so a Tab from the first shows how many stops the group has.
struct Harness {
    under: Under,
    selected: usize,
    before: FocusHandle,
    after: FocusHandle,
    caller: FocusHandle,
}

impl EventEmitter<usize> for Harness {}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let pick = move |index: usize, _: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.selected = index;
                cx.emit(index);
                cx.notify();
            })
            .ok();
        };
        let tri_pick = {
            let pick = pick.clone();
            move |value: TriStateValue, window: &mut Window, cx: &mut App| {
                let index = TriStateValue::ALL
                    .iter()
                    .position(|v| *v == value)
                    .unwrap_or(0);
                pick(index, window, cx);
            }
        };
        let group = match self.under {
            Under::TriState | Under::TriStateBlocked | Under::TriStateDisabled => {
                let control = TriState::new("tri", "Speak", TriStateValue::ALL[self.selected])
                    .disabled(self.under == Under::TriStateDisabled)
                    .on_change(tri_pick);
                if self.under == Under::TriStateBlocked {
                    control
                        .blocked(&[TriStateValue::Allow])
                        .reason("No.")
                        .into_any_element()
                } else {
                    control.into_any_element()
                }
            }
            Under::Radios | Under::RadiosTracked => {
                let radios = RadioGroup::new(
                    "group",
                    "Sound",
                    ["One", "Two", "Three", "Four"]
                        .map(RadioOption::new)
                        .to_vec(),
                    Some(self.selected),
                )
                .on_change(pick);
                if self.under == Under::RadiosTracked {
                    radios.track_focus(&self.caller).into_any_element()
                } else {
                    radios.into_any_element()
                }
            }
            Under::Tabs => Tabs::new(
                "tabs",
                ["One", "Two", "Three", "Four"]
                    .map(SharedString::from)
                    .to_vec(),
                self.selected,
            )
            .on_select(pick)
            .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .child(Button::new("before", "Before").track_focus(&self.before))
            .child(group)
            .child(Button::new("after", "After").track_focus(&self.after))
    }
}

fn harness(cx: &mut TestAppContext, under: Under, selected: usize) -> Rig<Harness, usize> {
    let rig = rig(cx, 600., move |_, cx| Harness {
        under,
        selected,
        before: cx.focus_handle(),
        after: cx.focus_handle(),
        caller: cx.focus_handle(),
    });
    rig.with(cx, |_, window, _| window.activate_window());
    rig
}

fn focus(rig: &Rig<Harness, usize>, cx: &mut TestAppContext, which: fn(&Harness) -> FocusHandle) {
    rig.with(cx, move |view, window, cx| {
        let handle = which(view.read(cx));
        handle.focus(window, cx);
    });
}

fn tab(rig: &Rig<Harness, usize>, cx: &mut TestAppContext) {
    rig.with(cx, |_, window, cx| window.focus_next(cx));
}

fn is_focused(
    rig: &Rig<Harness, usize>,
    cx: &mut TestAppContext,
    which: fn(&Harness) -> FocusHandle,
) -> bool {
    rig.with(cx, move |view, window, cx| {
        which(view.read(cx)).is_focused(window)
    })
}

fn press(rig: &Rig<Harness, usize>, cx: &mut TestAppContext, keys: &str) {
    cx.simulate_keystrokes(rig.window, keys);
    rig.with(cx, |_, _, _| {});
}

#[gpui_kit::test]
fn a_radio_group_is_one_tab_stop(cx: &mut TestAppContext) {
    let rig = harness(cx, Under::Radios, 2);
    focus(&rig, cx, |h| h.before.clone());
    tab(&rig, cx);
    assert!(!is_focused(&rig, cx, |h| h.after.clone()));
    // One more Tab leaves the group: it had one stop.
    tab(&rig, cx);
    assert!(is_focused(&rig, cx, |h| h.after.clone()));
}

#[gpui_kit::test]
fn tab_lands_on_the_selected_radio_and_arrows_move_from_it(cx: &mut TestAppContext) {
    let rig = harness(cx, Under::Radios, 2);
    focus(&rig, cx, |h| h.before.clone());
    tab(&rig, cx);
    // From the selected (third) option, Down picks the fourth; from the first it would pick the second.
    press(&rig, cx, "down");
    press(&rig, cx, "down");
    press(&rig, cx, "up");
    assert_eq!(rig.events(), [3, 0, 3]);
    // The stop moved with the selection: Tab now leaves the group.
    tab(&rig, cx);
    assert!(is_focused(&rig, cx, |h| h.after.clone()));
}

#[gpui_kit::test]
fn a_tracked_radio_group_keeps_its_arrows(cx: &mut TestAppContext) {
    let rig = harness(cx, Under::RadiosTracked, 1);
    focus(&rig, cx, |h| h.caller.clone());
    press(&rig, cx, "down");
    press(&rig, cx, "down");
    press(&rig, cx, "right");
    assert_eq!(rig.events(), [2, 3, 0]);
}

#[gpui_kit::test]
fn tabs_are_one_stop_with_arrows_home_and_end(cx: &mut TestAppContext) {
    let rig = harness(cx, Under::Tabs, 1);
    focus(&rig, cx, |h| h.before.clone());
    tab(&rig, cx);
    press(&rig, cx, "right");
    press(&rig, cx, "end");
    press(&rig, cx, "right");
    press(&rig, cx, "left");
    press(&rig, cx, "home");
    assert_eq!(rig.events(), [2, 3, 0, 3, 0]);
    tab(&rig, cx);
    assert!(is_focused(&rig, cx, |h| h.after.clone()));
}

#[gpui_kit::test]
fn a_tri_state_is_one_stop_and_the_arrows_move_and_select(cx: &mut TestAppContext) {
    let rig = harness(cx, Under::TriState, 1);
    focus(&rig, cx, |h| h.before.clone());
    tab(&rig, cx);
    press(&rig, cx, "right");
    press(&rig, cx, "down");
    press(&rig, cx, "left");
    press(&rig, cx, "up");
    assert_eq!(rig.events(), [2, 0, 2, 1]);
    tab(&rig, cx);
    assert!(is_focused(&rig, cx, |h| h.after.clone()));
}

#[gpui_kit::test]
fn a_blocked_segment_takes_focus_and_cannot_be_chosen(cx: &mut TestAppContext) {
    let rig = harness(cx, Under::TriStateBlocked, 1);
    focus(&rig, cx, |h| h.before.clone());
    tab(&rig, cx);
    // Onto the blocked Allow: nothing is chosen, and pressing it does nothing either.
    press(&rig, cx, "right");
    press(&rig, cx, "space");
    rig.click(cx, "tri-allow");
    assert_eq!(rig.events(), [0usize; 0]);
    rig.click(cx, "tri-deny");
    assert_eq!(rig.events(), [0]);
}

#[gpui_kit::test]
fn a_disabled_tri_state_has_no_stop_and_takes_no_press(cx: &mut TestAppContext) {
    let rig = harness(cx, Under::TriStateDisabled, 1);
    focus(&rig, cx, |h| h.before.clone());
    tab(&rig, cx);
    assert!(is_focused(&rig, cx, |h| h.after.clone()));
    rig.click(cx, "tri-deny");
    assert_eq!(rig.events(), [0usize; 0]);
}

/// One button that records each press as it begins, and each click.
struct Pressed {
    log: std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>,
    button: FocusHandle,
}

impl EventEmitter<usize> for Pressed {}

impl Render for Pressed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (began, clicked) = (self.log.clone(), self.log.clone());
        Button::new("pressed", "Yes")
            .track_focus(&self.button)
            .on_press_start(move |held, _, _| {
                began.borrow_mut().push(if held { "held" } else { "began" });
            })
            .on_click(move |_, _, _| clicked.borrow_mut().push("click"))
    }
}

#[gpui_kit::test]
fn a_button_says_where_a_press_begins_ahead_of_its_click(cx: &mut TestAppContext) {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = log.clone();
    let page: Rig<Pressed, usize> = rig(cx, 600., move |_, cx| Pressed {
        log: seen,
        button: cx.focus_handle(),
    });
    page.with(cx, |_, window, _| window.activate_window());
    let take = || std::mem::take(&mut *log.borrow_mut());
    page.click(cx, "pressed");
    assert_eq!(take(), ["began", "click"]);

    page.with(cx, |view, window, cx| {
        view.read(cx).button.clone().focus(window, cx)
    });
    for key in ["enter", "space"] {
        for held in [false, true] {
            page.with(cx, move |_, window, cx| {
                let keystroke = Keystroke::parse(key).expect("a key");
                window.dispatch_event(
                    PlatformInput::KeyDown(KeyDownEvent {
                        keystroke,
                        is_held: held,
                        prefer_character_input: false,
                    }),
                    cx,
                );
            });
        }
        page.with(cx, move |_, window, cx| {
            let keystroke = Keystroke::parse(key).expect("a key");
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        });
        assert_eq!(take(), ["began", "held", "click"], "{key}");
    }
}

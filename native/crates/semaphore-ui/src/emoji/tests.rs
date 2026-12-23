//! The grid movement alone, then the picker in a window. The data and the search are core's
//! (`semaphore_core::emoji`, tested there).

use super::grid::{COLUMNS, NavKey, Pos, next};
use super::*;
// `gpui_kit::*` brings GPUI's `test` attribute in too, and it would win.
use crate::messages::NoMedia;
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, size};
use std::cell::RefCell;

fn emoji(id: &str, name: &str) -> EmojiView {
    EmojiView {
        id: id.into(),
        name: name.into(),
        file_id: format!("file-{id}"),
    }
}

fn custom() -> Vec<EmojiView> {
    vec![
        emoji("e1", "party_blob"),
        emoji("e2", "Cat_Jam"),
        emoji("e3", "shipit"),
        emoji("e4", "heart_spin"),
        emoji("e5", "wave"),
    ]
}

// ---- The grid. ----

const COUNTS: [usize; 3] = [3, 20, 5];

fn at(section: usize, index: usize) -> Pos {
    Pos { section, index }
}

fn go(key: NavKey, from: Pos) -> Pos {
    next(key, from, &COUNTS, COLUMNS)
}

#[test]
fn left_and_right_run_across_sections() {
    assert_eq!(go(NavKey::Right, at(0, 1)), at(0, 2));
    assert_eq!(go(NavKey::Right, at(0, 2)), at(1, 0));
    assert_eq!(go(NavKey::Left, at(1, 0)), at(0, 2));
    assert_eq!(go(NavKey::Left, at(0, 0)), at(0, 0), "nowhere to go");
    assert_eq!(go(NavKey::Right, at(2, 4)), at(2, 4), "nowhere to go");
}

#[test]
fn down_keeps_the_column_into_a_shorter_section() {
    assert_eq!(go(NavKey::Down, at(0, 2)), at(1, 2));
    assert_eq!(go(NavKey::Down, at(1, 10)), at(1, 18));
    // Row two of three: index 21 doesn't exist, so on to the next section, column 5, clamped.
    assert_eq!(go(NavKey::Down, at(1, 13)), at(2, 4));
    assert_eq!(
        go(NavKey::Down, at(2, 1)),
        at(2, 1),
        "the last row of the last section"
    );
}

#[test]
fn up_lands_in_the_last_row_of_the_section_above() {
    assert_eq!(go(NavKey::Up, at(1, 12)), at(1, 4));
    // Column 4 of the last row (16..20) is 20, past the end: clamped to 19.
    assert_eq!(go(NavKey::Up, at(2, 4)), at(1, 19));
    assert_eq!(go(NavKey::Up, at(2, 1)), at(1, 17));
    assert_eq!(go(NavKey::Up, at(1, 3)), at(0, 2));
    assert_eq!(go(NavKey::Up, at(0, 1)), at(0, 1));
}

#[test]
fn home_end_and_paging() {
    assert_eq!(go(NavKey::Home, at(1, 13)), at(1, 8));
    assert_eq!(go(NavKey::End, at(1, 13)), at(1, 15));
    assert_eq!(go(NavKey::End, at(1, 17)), at(1, 19), "a short last row");
    assert_eq!(go(NavKey::PageDown, at(0, 1)), at(1, 0));
    assert_eq!(go(NavKey::PageDown, at(2, 3)), at(2, 3));
    assert_eq!(go(NavKey::PageUp, at(1, 5)), at(0, 0));
    assert_eq!(go(NavKey::PageUp, at(0, 2)), at(0, 0));
    assert_eq!(go(NavKey::PageUp, at(0, 0)), at(0, 0));
}

// ---- In a window. ----

struct Rig {
    window: AnyWindowHandle,
    picker: Entity<EmojiPicker>,
    events: Rc<RefCell<Vec<EmojiPickerEvent>>>,
}

fn rig(cx: &mut TestAppContext) -> Rig {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    let (window, picker) = cx.update(|cx| {
        let mut made = None;
        let handle = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let picker = cx.new(|cx| EmojiPicker::new(custom(), Rc::new(NoMedia), window, cx));
                cx.subscribe(&picker, move |_, event: &EmojiPickerEvent, _| {
                    log.borrow_mut().push(event.clone());
                })
                .detach();
                made = Some(picker.clone());
                picker
            },
        )
        .expect("window");
        (handle.0, made.expect("built"))
    });
    let rig = Rig {
        window,
        picker,
        events,
    };
    rig.with(cx, |picker, window, cx| {
        picker.update(cx, |picker, cx| picker.focus_search(window, cx))
    });
    rig
}

impl Rig {
    fn with<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&Entity<EmojiPicker>, &mut Window, &mut App) -> R,
    ) -> R {
        let out = cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let out = f(&self.picker, window, cx);
                window.render_frame(cx);
                out
            })
            .expect("window");
        cx.run_until_parked();
        out
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        self.with(cx, |_, window, cx| window.press(key, cx));
    }

    fn active(&self, cx: &mut TestAppContext) -> Option<(String, usize)> {
        cx.update(|cx| self.picker.read(cx).active_cell())
    }
}

#[gpui_kit::test]
fn arrows_cross_from_custom_into_the_categories_and_enter_picks(cx: &mut TestAppContext) {
    let rig = rig(cx);
    assert_eq!(rig.active(cx), Some(("Custom".into(), 0)));
    rig.press(cx, "down");
    assert_eq!(rig.active(cx), Some(("Frequently Used".into(), 0)));
    rig.press(cx, "down");
    rig.press(cx, "right");
    assert_eq!(rig.active(cx), Some(("Frequently Used".into(), 9)));
    rig.press(cx, "enter");
    assert_eq!(
        rig.events.borrow().as_slice(),
        [EmojiPickerEvent::Picked(EmojiPick::Unicode(
            "\u{1F525}".into()
        ))]
    );
    rig.press(cx, "up");
    rig.press(cx, "up");
    // Up from column 1 of "Frequently Used" lands on column 1 of Custom's only row.
    assert_eq!(rig.active(cx), Some(("Custom".into(), 1)));
}

#[gpui_kit::test]
fn typing_filters_and_the_active_cell_falls_back_to_the_first(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.press(cx, "pagedown");
    rig.press(cx, "pagedown");
    assert_eq!(rig.active(cx), Some(("Smileys & People".into(), 0)));
    // Still there after filtering (with a count in its title now): the web keeps it.
    rig.with(cx, |_, window, cx| window.input("party", cx));
    assert_eq!(rig.active(cx), Some(("Smileys & People (1)".into(), 0)));
    // Gone: back to the first cell.
    rig.with(cx, |picker, _, cx| {
        picker.update(cx, |picker, cx| picker.set_query("cat", cx))
    });
    assert_eq!(rig.active(cx), Some(("Custom".into(), 0)));
    rig.press(cx, "enter");
    assert_eq!(
        rig.events.borrow().last(),
        Some(&EmojiPickerEvent::Picked(EmojiPick::Custom {
            id: "e2".into(),
            name: "Cat_Jam".into()
        }))
    );
}

#[gpui_kit::test]
fn with_no_matches_enter_picks_nothing_and_escape_dismisses(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.with(cx, |_, window, cx| window.input("zzzz", cx));
    assert!(rig.with(cx, |_, window, _| {
        window.try_find("emoji-no-results").is_some()
    }));
    rig.press(cx, "down");
    rig.press(cx, "enter");
    assert!(rig.events.borrow().is_empty());
    rig.press(cx, "escape");
    assert_eq!(
        rig.events.borrow().as_slice(),
        [EmojiPickerEvent::Dismissed]
    );
}

#[gpui_kit::test]
fn clicking_a_custom_emoji_picks_it_as_a_reaction_key(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.with(cx, |_, window, cx| window.click("emoji-custom-e3", cx));
    let picked = match rig.events.borrow().first() {
        Some(EmojiPickerEvent::Picked(pick)) => pick.reaction_key(),
        other => panic!("expected a pick, got {other:?}"),
    };
    assert_eq!(picked, "custom:e3");
}

#[gpui_kit::test]
fn resting_the_pointer_on_a_custom_emoji_names_it(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let at = rig.with(cx, |_, window, _| {
        window.find("emoji-custom-e3").bounds().center()
    });
    let named = |cx: &mut TestAppContext| {
        rig.with(cx, |_, window, _| {
            window
                .try_find("tooltip")
                .and_then(|tip| tip.label().map(str::to_owned))
        })
    };
    assert_eq!(named(cx), None);
    gpui_kit::VisualTestContext::from_window(rig.window, cx).simulate_mouse_move(
        at,
        None,
        gpui_kit::Modifiers::default(),
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    assert_eq!(named(cx).as_deref(), Some(":shipit:"));
}

#[gpui_kit::test]
fn resting_the_pointer_on_a_standard_emoji_names_it(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let at = rig.with(cx, |_, window, _| {
        window.find("emoji-\u{1F525}").bounds().center()
    });
    gpui_kit::VisualTestContext::from_window(rig.window, cx).simulate_mouse_move(
        at,
        None,
        gpui_kit::Modifiers::default(),
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    let named = rig.with(cx, |_, window, _| {
        window
            .try_find("tooltip")
            .and_then(|tip| tip.label().map(str::to_owned))
    });
    assert_eq!(named, Some(semaphore_core::emoji::label("\u{1F525}")));
}

#[gpui_kit::test]
fn the_keyboard_starts_in_recently_used_and_crosses_into_custom(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let recent: Vec<String> = ["\u{1F525}", "custom:e3", "custom:gone", "\u{1F355}"]
        .map(str::to_owned)
        .into();
    rig.with(cx, |picker, _, cx| {
        picker.update(cx, |picker, cx| picker.set_recent(recent, cx))
    });
    assert_eq!(rig.active(cx), Some(("Recently used".into(), 0)));
    rig.press(cx, "right");
    rig.press(cx, "right");
    assert_eq!(rig.active(cx), Some(("Recently used".into(), 2)));
    rig.press(cx, "right");
    assert_eq!(rig.active(cx), Some(("Custom".into(), 0)));
    rig.press(cx, "left");
    rig.press(cx, "enter");
    rig.press(cx, "up");
    rig.press(cx, "down");
    assert_eq!(rig.active(cx), Some(("Custom".into(), 2)));
    assert_eq!(
        rig.events.borrow().as_slice(),
        [EmojiPickerEvent::Picked(EmojiPick::Unicode(
            "\u{1F355}".into()
        ))]
    );
    // The recent cell has its own id, beside the same emoji in its category.
    rig.with(cx, |_, window, cx| {
        window.click("recent-emoji-custom-e3", cx)
    });
    assert_eq!(
        rig.events.borrow().last(),
        Some(&EmojiPickerEvent::Picked(EmojiPick::Custom {
            id: "e3".into(),
            name: "shipit".into()
        }))
    );
    // Searching hides the section.
    rig.with(cx, |picker, _, cx| {
        picker.update(cx, |picker, cx| picker.set_query("cat", cx))
    });
    assert_eq!(
        rig.active(cx).map(|(title, _)| title),
        Some("Custom".into())
    );
    assert!(rig.with(cx, |_, window, _| {
        window.try_find("recent-emoji-custom-e3").is_none()
    }));
}

// ---- The sections changing under the picker. ----

fn set_custom(rig: &Rig, cx: &mut TestAppContext, custom: Vec<EmojiView>) {
    rig.with(cx, |picker, _, cx| {
        picker.update(cx, |picker, cx| picker.set_custom(custom, cx))
    });
}

fn set_recent(rig: &Rig, cx: &mut TestAppContext, recent: &[&str]) {
    let recent = recent.iter().map(|&token| token.to_owned()).collect();
    rig.with(cx, |picker, _, cx| {
        picker.update(cx, |picker, cx| picker.set_recent(recent, cx))
    });
}

fn cell(title: &str, index: usize) -> Option<(String, usize)> {
    Some((title.to_owned(), index))
}

fn unicode(emoji: &str) -> Option<EmojiPickerEvent> {
    Some(EmojiPickerEvent::Picked(EmojiPick::Unicode(emoji.into())))
}

fn without(id: &str) -> Vec<EmojiView> {
    custom()
        .into_iter()
        .filter(|emoji| emoji.id != id)
        .collect()
}

#[gpui_kit::test]
fn a_moved_highlight_stays_on_its_emoji_when_the_custom_list_loads(cx: &mut TestAppContext) {
    let rig = rig(cx);
    set_custom(&rig, cx, Vec::new());
    set_recent(&rig, cx, &["custom:e1", "\u{1F525}", "\u{1F355}"]);
    rig.press(cx, "right");
    set_custom(&rig, cx, custom());
    assert_eq!(rig.active(cx), cell("Recently used", 2));
    rig.press(cx, "enter");
    assert_eq!(rig.events.borrow().last().cloned(), unicode("\u{1F355}"));
}

#[gpui_kit::test]
fn an_unmoved_highlight_is_on_the_first_cell_when_recently_used_appears(cx: &mut TestAppContext) {
    let rig = rig(cx);
    set_custom(&rig, cx, Vec::new());
    set_recent(&rig, cx, &["custom:e1"]);
    assert_eq!(rig.active(cx), cell("Frequently Used", 0));
    set_custom(&rig, cx, custom());
    assert_eq!(rig.active(cx), cell("Recently used", 0));
}

#[gpui_kit::test]
fn a_moved_highlight_stays_on_its_emoji_when_a_new_recent_goes_first(cx: &mut TestAppContext) {
    let rig = rig(cx);
    set_recent(&rig, cx, &["\u{1F525}", "\u{1F355}"]);
    rig.press(cx, "right");
    set_recent(&rig, cx, &["\u{1F389}", "\u{1F525}", "\u{1F355}"]);
    assert_eq!(rig.active(cx), cell("Recently used", 2));
}

#[gpui_kit::test]
fn a_deleted_emoji_leaves_the_highlight_on_the_nearest_cell(cx: &mut TestAppContext) {
    let rig = rig(cx);
    for _ in 0..4 {
        rig.press(cx, "right");
    }
    assert_eq!(rig.active(cx), cell("Custom", 4));
    set_custom(&rig, cx, without("e5"));
    assert_eq!(rig.active(cx), cell("Custom", 3));
}

#[gpui_kit::test]
fn a_vanished_section_leaves_the_highlight_on_what_followed_it(cx: &mut TestAppContext) {
    let rig = rig(cx);
    set_recent(&rig, cx, &["\u{1F525}"]);
    rig.press(cx, "right");
    assert_eq!(rig.active(cx), cell("Custom", 0));
    set_custom(&rig, cx, Vec::new());
    assert_eq!(rig.active(cx), cell("Frequently Used", 0));
}

#[gpui_kit::test]
fn clearing_the_search_returns_the_highlight_to_the_first_cell(cx: &mut TestAppContext) {
    let rig = rig(cx);
    set_recent(&rig, cx, &["\u{1F525}"]);
    rig.press(cx, "right");
    for query in ["cat", ""] {
        rig.with(cx, |picker, _, cx| {
            picker.update(cx, |picker, cx| picker.set_query(query, cx))
        });
    }
    assert_eq!(rig.active(cx), cell("Recently used", 0));
    rig.press(cx, "enter");
    assert_eq!(rig.events.borrow().last().cloned(), unicode("\u{1F525}"));
}

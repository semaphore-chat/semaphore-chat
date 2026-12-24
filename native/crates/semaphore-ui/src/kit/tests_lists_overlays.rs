//! ListRow, Table, Menu, Popover, Dialog and Tooltip: their paint from the roles, their naming
//! rule, and the events they report.

use super::lists::{LineTone, RowPaint, line_tone, row_name};
use super::overlays::{MenuKey, menu_key, state_over};
use super::{
    BehaviourRoot, Button, Dialog, DialogCloseReason, Drawer, IconButton, ListRow, Menu,
    MenuCloseReason, MenuEntry, MenuItem, Pill, PillButton, Placement, Popover, PopoverPadding,
    PopoverPanel, Sheet, Table, TableColumn, TableRow, with_tip,
};
use crate::dms::rig::{Rig, rig};
use crate::theme::color::hsla_of;
use crate::theme::{Sem, ThemeInput};
use core::prelude::v1::test;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::*;
use semaphore_design::LoungeIcon;
use semaphore_design::behaviour::list_focus::Event as ListEvent;
use semaphore_design::lounge::{STATE_HOVER, STATE_HOVER_ON_FILL};
use semaphore_design::{Intensity, Mode};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

fn sems() -> Vec<Sem> {
    let mut all = Vec::new();
    for base in [0x8e75ffffu32, 0x0d9488ff, 0xff0000ff, 0x808080ff] {
        for mode in Mode::ALL {
            for intensity in Intensity::ALL {
                all.push(Sem::new(ThemeInput::new(
                    semaphore_design::Rgba(base),
                    mode,
                    intensity,
                )));
            }
        }
    }
    all
}

#[test]
fn a_rows_name_is_its_lines_with_the_state_after_the_primary() {
    assert_eq!(
        row_name("clips", None, None, true, Some("2 mentions")),
        ("clips, unread, 2 mentions".into(), None)
    );
    assert_eq!(
        row_name(
            "Samira",
            Some("keeping the server warm"),
            None,
            false,
            Some("admin")
        ),
        ("Samira, admin, keeping the server warm".into(), None)
    );
    assert_eq!(
        row_name("general", None, None, false, None),
        ("general".into(), None)
    );
}

#[test]
fn a_label_replaces_the_lines_and_the_secondary_describes() {
    assert_eq!(
        row_name(
            "Squad Up",
            Some("Muted"),
            Some("Open call view, Squad Up"),
            false,
            None
        ),
        ("Open call view, Squad Up".into(), Some("Muted".to_owned()))
    );
    assert_eq!(
        row_name("x", None, Some("Open x"), true, Some("3 mentions")),
        ("Open x, unread, 3 mentions".into(), None)
    );
}

#[test]
fn selected_keeps_the_on_accent_ink_whatever_else_is_set() {
    assert_eq!(line_tone(true, true, true), LineTone::Row);
    assert_eq!(line_tone(false, true, true), LineTone::Dim);
    assert_eq!(line_tone(false, false, true), LineTone::Strong);
    assert_eq!(line_tone(false, false, false), LineTone::Row);
}

#[test]
fn a_row_paints_from_the_roles() {
    for sem in sems() {
        let plain = RowPaint::of(&sem, false, false, false);
        assert_eq!(plain.background, None);
        assert_eq!(plain.ink, sem.role.text_secondary);
        assert_eq!(plain.primary, sem.role.text_secondary);
        assert_eq!(plain.ring, sem.role.focus);
        assert_eq!(
            plain.hover,
            state_over(&sem, sem.roles.surface, STATE_HOVER)
        );

        let unread = RowPaint::of(&sem, false, true, false);
        assert_eq!(unread.primary, sem.role.text);
        assert_eq!(unread.secondary, sem.role.text_secondary);

        let muted = RowPaint::of(&sem, false, true, true);
        assert_eq!(muted.primary, sem.role.text_dim);
        assert_eq!(muted.secondary, sem.role.text_dim);

        let selected = RowPaint::of(&sem, true, true, true);
        assert_eq!(selected.background, Some(sem.role.accent));
        assert_eq!(selected.primary, sem.role.on_accent);
        assert_eq!(selected.secondary, sem.role.on_accent);
        // A ring in the focus colour would vanish into the accent.
        assert_eq!(selected.ring, sem.role.on_accent);
        assert_eq!(
            selected.hover,
            state_over(&sem, sem.roles.accent, STATE_HOVER_ON_FILL)
        );
        // Opaque: a state colour is a mix, not a translucent tint.
        assert_eq!(selected.hover.a, 1.);
        assert_eq!(plain.pressed.a, 1.);
    }
}

#[test]
fn the_state_mix_is_the_text_role_over_what_is_under() {
    let sem = Sem::default();
    assert_eq!(
        state_over(&sem, sem.roles.surface, 0.),
        hsla_of(sem.roles.surface)
    );
    assert_eq!(
        state_over(&sem, sem.roles.surface, 1.),
        hsla_of(sem.roles.text)
    );
}

fn key(text: &'static str) -> Keystroke {
    Keystroke::parse(text).expect("keystroke")
}

#[test]
fn the_menu_key_map_is_the_webs() {
    assert_eq!(
        menu_key(&key("escape"), false),
        Some(MenuKey::Close(MenuCloseReason::Escape))
    );
    // Tab is the menu's key binding, ahead of the window's focus move (see the drawn tests).
    assert_eq!(menu_key(&key("tab"), false), None);
    assert_eq!(
        menu_key(&key("up"), false),
        Some(MenuKey::Move(ListEvent::Up))
    );
    assert_eq!(
        menu_key(&key("down"), false),
        Some(MenuKey::Move(ListEvent::Down))
    );
    assert_eq!(
        menu_key(&key("home"), false),
        Some(MenuKey::Move(ListEvent::Home))
    );
    assert_eq!(
        menu_key(&key("end"), false),
        Some(MenuKey::Move(ListEvent::End))
    );
    assert_eq!(
        menu_key(&key("d"), false),
        Some(MenuKey::Move(ListEvent::Type { char: 'd' }))
    );
    // Space chooses (the item's own button) unless a prefix is being typed.
    assert_eq!(menu_key(&key("space"), false), None);
    assert_eq!(
        menu_key(&key("space"), true),
        Some(MenuKey::Move(ListEvent::Type { char: ' ' }))
    );
    // Enter is the item's; shortcuts with modifiers are the app's.
    assert_eq!(menu_key(&key("enter"), false), None);
    assert_eq!(menu_key(&key("ctrl-d"), false), None);
}

#[test]
fn placements_meet_the_anchor_at_the_matching_corner() {
    assert_eq!(Placement::default(), Placement::BottomStart);
    assert_eq!(Placement::BottomStart.anchor(), Anchor::TopLeft);
    assert_eq!(Placement::BottomEnd.anchor(), Anchor::TopRight);
    assert_eq!(Placement::TopStart.anchor(), Anchor::BottomLeft);
    assert_eq!(Placement::TopEnd.anchor(), Anchor::BottomRight);
    assert_eq!(PopoverPadding::None.px(), 0.);
    assert_eq!(PopoverPadding::Md.px(), 12.);
    assert_eq!(PopoverPadding::Lg.px(), 16.);
}

// ---------------------------------------------------------------------------------------------
// Drawn

type Log = Rc<RefCell<Vec<String>>>;

type Body = Box<dyn Fn(&Log, &mut Window, &mut App) -> AnyElement>;

struct Host {
    body: Body,
    log: Log,
}

impl EventEmitter<()> for Host {}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child((self.body)(&self.log, window, cx))
    }
}

fn host(
    cx: &mut TestAppContext,
    body: impl Fn(&Log) -> AnyElement + 'static,
) -> (Rig<Host, ()>, Log) {
    host_in(cx, move |log, _, _| body(log))
}

/// A host whose body also gets the window, for focus handles and element state.
fn host_in(
    cx: &mut TestAppContext,
    body: impl Fn(&Log, &mut Window, &mut App) -> AnyElement + 'static,
) -> (Rig<Host, ()>, Log) {
    let log: Log = Rc::default();
    let shared = log.clone();
    let rig = rig(cx, 900., move |_, _| Host {
        body: Box::new(body),
        log: shared,
    });
    (rig, log)
}

fn record(log: &Log, what: impl Into<String>) -> impl Fn(&mut Window, &mut App) + 'static {
    let log = log.clone();
    let what = what.into();
    move |_, _| log.borrow_mut().push(what.clone())
}

fn press(rig: &Rig<Host, ()>, cx: &mut TestAppContext, key: &str) {
    rig.with(cx, |_, window, _| window.activate_window());
    rig.with(cx, |_, window, cx| window.press(key, cx));
}

fn menu(log: &Log) -> AnyElement {
    let close = log.clone();
    let entries: Vec<MenuEntry> = vec![
        MenuItem::new("reply", "Reply", record(log, "reply"))
            .shortcut(["R"])
            .into(),
        MenuItem::new("pin", "Pin message", record(log, "pin"))
            .disabled(true)
            .into(),
        MenuItem::new("copy", "Copy link", record(log, "copy")).into(),
        MenuEntry::divider("d1"),
        MenuItem::new("delete", "Delete message", record(log, "delete"))
            .destructive()
            .into(),
    ];
    Menu::new("Message options", entries)
        .on_close(move |reason, _, _| close.borrow_mut().push(format!("close {reason:?}")))
        .into_any_element()
}

#[gpui_kit::test]
fn a_menu_focuses_its_first_item_and_enter_chooses_it(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, menu);
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["reply", "close Selected"]);
}

#[gpui_kit::test]
fn down_skips_a_disabled_item_and_wraps(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, menu);
    press(&rig, cx, "down");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["copy", "close Selected"]);
    log.borrow_mut().clear();
    press(&rig, cx, "down");
    press(&rig, cx, "down");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["reply", "close Selected"], "wrapped round");
}

#[gpui_kit::test]
fn up_from_the_first_item_wraps_to_the_last_and_home_goes_back(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, menu);
    press(&rig, cx, "up");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["delete", "close Selected"]);
    log.borrow_mut().clear();
    press(&rig, cx, "end");
    press(&rig, cx, "home");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["reply", "close Selected"]);
}

#[gpui_kit::test]
fn typing_jumps_to_the_item_that_starts_with_it(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, menu);
    press(&rig, cx, "d");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["delete", "close Selected"]);
}

#[gpui_kit::test]
fn escape_and_tab_ask_to_close_without_choosing(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, menu);
    press(&rig, cx, "escape");
    press(&rig, cx, "tab");
    assert_eq!(*log.borrow(), ["close Escape", "close Tab"]);
}

#[gpui_kit::test]
fn a_press_on_a_disabled_item_does_nothing(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, menu);
    rig.click(cx, "pin");
    assert!(log.borrow().is_empty());
    rig.click(cx, "copy");
    assert_eq!(*log.borrow(), ["copy", "close Selected"]);
}

#[gpui_kit::test]
fn a_menu_is_named_and_has_the_menu_role(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, menu);
    rig.with(cx, |_, window, _| {
        assert!(window.try_find("menu").is_some());
        assert!(window.try_find_by_label("Message options").is_some());
    });
}

fn dialog(log: &Log) -> AnyElement {
    let close = log.clone();
    Dialog::new("delete-memes-dialog", "Delete #memes?")
        .description("This removes the channel for everyone.")
        .action(Button::new("dialog-cancel", "Cancel").ghost().on_click({
            let log = log.clone();
            move |_, _, _| log.borrow_mut().push("cancel".into())
        }))
        .action(
            Button::new("dialog-delete", "Delete channel")
                .text()
                .on_click({
                    let log = log.clone();
                    move |_, _, _| log.borrow_mut().push("delete".into())
                }),
        )
        .on_request_close(move |reason, _, _| close.borrow_mut().push(format!("{reason:?}")))
        .into_any_element()
}

#[gpui_kit::test]
fn a_dialog_starts_on_its_first_action(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, dialog);
    press(&rig, cx, "enter");
    assert_eq!(
        *log.borrow(),
        ["cancel"],
        "a stray Enter does the safe thing"
    );
}

/// The host has the dialog role, so the name has to be on it: a label on the panel, which has no
/// role, is left out of the accessibility tree (#1360).
fn assert_dialog_named(cx: &mut TestAppContext, view: fn(&Log) -> AnyElement, name: &str) {
    let (rig, _) = host(cx, view);
    rig.with(cx, |_, window, _| {
        let dialog = window.find("dialog-0");
        assert_eq!(dialog.label(), Some(name));
    });
}

#[gpui_kit::test]
fn a_dialog_is_named(cx: &mut TestAppContext) {
    assert_dialog_named(cx, dialog, "Delete #memes?");
}

#[gpui_kit::test]
fn a_sheet_is_named(cx: &mut TestAppContext) {
    assert_dialog_named(
        cx,
        |_| Sheet::new("call-sheet", "Call options").into_any_element(),
        "Call options",
    );
}

#[gpui_kit::test]
fn a_drawer_is_named(cx: &mut TestAppContext) {
    assert_dialog_named(
        cx,
        |_| Drawer::new("nav-drawer", "Navigation", 280.).into_any_element(),
        "Navigation",
    );
}

#[gpui_kit::test]
fn escape_asks_a_dialog_to_close_and_says_why(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, dialog);
    press(&rig, cx, "escape");
    assert_eq!(*log.borrow(), [format!("{:?}", DialogCloseReason::Escape)]);
}

#[gpui_kit::test]
fn a_dialog_is_named_by_its_title(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, dialog);
    rig.with(cx, |_, window, _| {
        assert!(window.try_find("dialog-panel").is_some());
        assert!(window.try_find_by_label("Delete #memes?").is_some());
    });
}

fn rows(log: &Log) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(ListRow::new("general", "general").on_click(record(log, "general")))
        .child(
            ListRow::new("staff", "staff")
                .disabled(true)
                .on_click(record(log, "staff")),
        )
        .child(
            ListRow::new("lfg", "lfg")
                .busy(true)
                .on_click(record(log, "lfg")),
        )
        .child(
            ListRow::new("clips", "clips")
                .unread(true)
                .trailing_label("2 mentions")
                .on_click(record(log, "clips")),
        )
        .child(ListRow::new("plain", "Plain content"))
        .into_any_element()
}

#[gpui_kit::test]
fn a_row_with_on_click_is_a_button_and_disabled_or_busy_ignore_presses(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, rows);
    for id in ["general", "staff", "lfg", "clips"] {
        rig.click(cx, id);
    }
    assert_eq!(*log.borrow(), ["general", "clips"]);
}

#[gpui_kit::test]
fn a_row_says_its_state_in_its_name(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, rows);
    rig.with(cx, |_, window, _| {
        assert!(
            window
                .try_find_by_label("clips, unread, 2 mentions")
                .is_some()
        );
        assert!(window.try_find_by_label("Plain content").is_some());
    });
}

fn table(rows: bool) -> impl Fn(&Log) -> AnyElement {
    move |_| {
        let columns = vec![
            TableColumn::new("member", "Member"),
            TableColumn::new("joined", "Joined").align(super::Align::End),
        ];
        let body = if rows {
            vec![
                TableRow::new("aiko")
                    .text("member", "aiko")
                    .text("joined", "2026-01-12"),
            ]
        } else {
            Vec::new()
        };
        Table::new("Members", columns, body)
            .empty("No members match that search")
            .into_any_element()
    }
}

#[gpui_kit::test]
fn a_table_is_named_and_shows_its_cells(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, table(true));
    rig.with(cx, |_, window, _| {
        assert!(window.try_find("table").is_some());
        assert!(window.try_find_by_label("Members").is_some());
        assert!(window.try_find("table-empty").is_none());
        assert!(window.try_find_by_label("aiko").is_some(), "a text cell");
        assert!(
            window.try_find_by_label("2026-01-12").is_some(),
            "an end-aligned cell"
        );
    });
}

#[gpui_kit::test]
fn an_empty_table_says_so(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, table(false));
    rig.with(cx, |_, window, _| {
        assert!(window.try_find("table-empty").is_some());
    });
}

// ---------------------------------------------------------------------------------------------
// Overlays together, and the review's cases

/// A dialog holding a menu, as the call bar's "Call options": with `owned`, the menu has an
/// owner that closes the dialog on Escape (and logs every reason).
fn menu_in_dialog(owned: bool) -> impl Fn(&Log) -> AnyElement {
    move |log| {
        let mut menu = Menu::new(
            "Call options",
            vec![
                MenuItem::new("share", "Share screen", record(log, "share")),
                MenuItem::new("settings", "Voice settings", record(log, "settings")),
            ],
        );
        if owned {
            let close = log.clone();
            menu = menu
                .on_close(move |reason, _, _| close.borrow_mut().push(format!("menu {reason:?}")));
        }
        let dialog_log = log.clone();
        Dialog::new("call-options-dialog", "Call options")
            .body(menu)
            .action(Button::new("more-done", "Close").ghost().on_click({
                let log = log.clone();
                move |_, _, _| log.borrow_mut().push("close".into())
            }))
            .on_request_close(move |reason, _, _| {
                dialog_log.borrow_mut().push(format!("dialog {reason:?}"))
            })
            .into_any_element()
    }
}

#[gpui_kit::test]
fn a_menu_without_an_owner_leaves_escape_and_tab_to_its_dialog(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, menu_in_dialog(false));
    press(&rig, cx, "escape");
    assert_eq!(*log.borrow(), ["dialog Escape"], "Escape closes the dialog");
    log.borrow_mut().clear();
    press(&rig, cx, "tab");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["close"], "Tab reaches the dialog's Close");
}

#[gpui_kit::test]
fn an_owned_menu_reports_escape_and_tab_and_tab_still_moves_on(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, menu_in_dialog(true));
    press(&rig, cx, "escape");
    assert_eq!(
        *log.borrow(),
        ["menu Escape"],
        "the menu's owner has Escape"
    );
    log.borrow_mut().clear();
    press(&rig, cx, "tab");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["menu Tab", "close"]);
}

/// A button that opens a menu below it; Escape or a choice closes it.
fn menu_button(log: &Log, window: &mut Window, cx: &mut App) -> AnyElement {
    let open = window.use_keyed_state("menu-open", cx, |_, _| true).clone();
    let opener = window
        .use_keyed_state("opener", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let focused_once = window.use_keyed_state("opener-focused", cx, |_, _| false);
    if !*focused_once.read(cx) {
        focused_once.update(cx, |done, _| *done = true);
        window.focus(&opener, cx);
    }
    let shown = *open.read(cx);
    let close = open.clone();
    div()
        .child(
            gpui_kit::base::Button::new("opener")
                .track_focus(&opener)
                .on_click({
                    let log = log.clone();
                    move |_, _, _| log.borrow_mut().push("opener".into())
                })
                .child("More"),
        )
        .when(shown, |column| {
            column.child(
                Menu::new(
                    "More",
                    vec![MenuItem::new("copy", "Copy link", record(log, "copy"))],
                )
                .on_close(move |_, _, cx| {
                    close.update(cx, |open, cx| {
                        *open = false;
                        cx.notify();
                    })
                }),
            )
        })
        .into_any_element()
}

#[gpui_kit::test]
fn focus_goes_back_to_the_menus_button_on_escape(cx: &mut TestAppContext) {
    let (rig, log) = host_in(cx, menu_button);
    press(&rig, cx, "escape");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["opener"]);
}

#[gpui_kit::test]
fn focus_goes_back_to_the_menus_button_after_a_choice(cx: &mut TestAppContext) {
    let (rig, log) = host_in(cx, menu_button);
    press(&rig, cx, "enter");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["copy", "opener"]);
}

/// As the app draws a floating menu, under a behaviour host: a menu with only a reaction row
/// takes Escape while it holds the focus itself, and the focus goes back to its button.
#[gpui_kit::test]
fn escape_on_a_hosted_menu_with_only_a_row_returns_focus_to_its_button(cx: &mut TestAppContext) {
    let (rig, log) = host_in(cx, |log, window, cx| {
        let open = window
            .use_keyed_state("row-only-open", cx, |_, _| false)
            .clone();
        let opener = window
            .use_keyed_state("opener", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let focused_once = window.use_keyed_state("opener-focused", cx, |_, _| false);
        if !*focused_once.read(cx) {
            focused_once.update(cx, |done, _| *done = true);
            window.focus(&opener, cx);
        }
        let shown = *open.read(cx);
        let close = open.clone();
        let menu_log = log.clone();
        let entries = vec![react_row(log, &[])];
        let page = div()
            .child(
                gpui_kit::base::Button::new("opener")
                    .track_focus(&opener)
                    .on_click({
                        let log = log.clone();
                        let open = open.clone();
                        move |_, _, cx| {
                            log.borrow_mut().push("opener".into());
                            open.update(cx, |open, cx| {
                                *open = true;
                                cx.notify();
                            });
                        }
                    })
                    .child("More"),
            )
            .when(shown, |column| {
                column.child(Menu::new("Message options", entries).on_close(
                    move |reason, _, cx| {
                        menu_log.borrow_mut().push(format!("close {reason:?}"));
                        close.update(cx, |open, cx| {
                            *open = false;
                            cx.notify();
                        })
                    },
                ))
            });
        BehaviourRoot::new(page).into_any_element()
    });
    press(&rig, cx, "enter");
    assert!(rig.has(cx, "react"), "open");
    press(&rig, cx, "enter");
    assert_eq!(
        *log.borrow(),
        ["opener"],
        "the menu has the focus, not the button"
    );
    press(&rig, cx, "escape");
    assert_eq!(*log.borrow(), ["opener", "close Escape"]);
    assert!(!rig.has(cx, "react"), "closed");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["opener", "close Escape", "opener"]);
}

#[gpui_kit::test]
fn a_press_on_the_scrim_asks_to_close(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, dialog);
    rig.with(cx, |_, window, cx| {
        window.click_at("dialog-scrim", point(px(5.), px(5.)), cx)
    });
    assert_eq!(*log.borrow(), [format!("{:?}", DialogCloseReason::Scrim)]);
}

#[gpui_kit::test]
fn a_press_in_the_panel_or_a_drag_out_of_it_does_not_close(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, dialog);
    rig.with(cx, |_, window, cx| {
        let panel = window.find("dialog-panel").bounds();
        window.click_at("dialog-panel", point(px(8.), px(8.)), cx);
        window.drag(panel.center(), point(px(5.), px(5.)), cx);
    });
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
}

/// A dialog whose body focuses its own control as it opens, as a screen focuses a field.
fn dialog_with_focused_body(log: &Log, window: &mut Window, cx: &mut App) -> AnyElement {
    let field = window
        .use_keyed_state("field", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let once = window.use_keyed_state("field-focused", cx, |_, _| false);
    if !*once.read(cx) {
        once.update(cx, |done, _| *done = true);
        window.focus(&field, cx);
    }
    Dialog::new("rename-dialog", "Rename")
        .body(
            gpui_kit::base::Button::new("field")
                .track_focus(&field)
                .on_click({
                    let log = log.clone();
                    move |_, _, _| log.borrow_mut().push("field".into())
                })
                .child("Name"),
        )
        .action(Button::new("cancel", "Cancel").ghost().on_click({
            let log = log.clone();
            move |_, _, _| log.borrow_mut().push("cancel".into())
        }))
        .into_any_element()
}

#[gpui_kit::test]
fn a_control_inside_that_took_focus_keeps_it(cx: &mut TestAppContext) {
    let (rig, log) = host_in(cx, dialog_with_focused_body);
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["field"]);
}

fn popover(log: &Log) -> AnyElement {
    Popover::new("rename-popover")
        .placement(Placement::BottomStart)
        .default_open(true)
        .trigger_element(Button::new("rename-trigger", "Rename channel").text())
        .content({
            let log = log.clone();
            move |_, _| {
                PopoverPanel::new("Rename panel").child(
                    Button::new("save", "Save")
                        .text()
                        .on_click(move |_, _, _| log.borrow_mut().push("save".into())),
                )
            }
        })
        .into_any_element()
}

#[gpui_kit::test]
fn a_popover_panel_is_named_and_escape_closes_it(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, popover);
    rig.with(cx, |_, window, _| {
        assert!(window.try_find("popover-panel").is_some());
        assert!(window.try_find_by_label("Rename panel").is_some());
    });
    rig.click(cx, "save");
    assert_eq!(*log.borrow(), ["save"], "its controls work");
    press(&rig, cx, "escape");
    assert!(!rig.has(cx, "popover-panel"), "Escape closed it");
}

#[gpui_kit::test]
fn a_tooltip_shows_its_text_on_hover(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, |_| {
        with_tip(
            div().id("tipped").test_support().size(px(40.)),
            "Mute microphone",
        )
        .into_any_element()
    });
    assert!(!rig.has(cx, "tooltip"), "hidden until hovered");
    rig.with(cx, |_, window, cx| window.hover("tipped", cx));
    cx.executor().advance_clock(Duration::from_secs(2));
    rig.with(cx, |_, window, _| {
        assert!(
            window.try_find("tooltip").is_some(),
            "shown after the delay"
        );
        assert!(window.try_find_by_label("Mute microphone").is_some());
    });
}

/// Hovers `id` and returns what the tooltip says, if one shows.
fn hovered_tip(rig: &Rig<Host, ()>, cx: &mut TestAppContext, id: &'static str) -> Option<String> {
    rig.with(cx, move |_, window, cx| window.hover(id, cx));
    cx.executor().advance_clock(Duration::from_secs(2));
    rig.with(cx, |_, window, _| {
        window
            .try_find("tooltip")
            .map(|tip| tip.label().unwrap_or_default().to_owned())
    })
}

fn one_icon_button(
    cx: &mut TestAppContext,
    make: impl Fn(IconButton) -> IconButton + 'static,
) -> Option<String> {
    let (rig, _) = host(cx, move |_| {
        make(IconButton::new("button", LoungeIcon::Inbox, "Inbox")).into_any_element()
    });
    hovered_tip(&rig, cx, "button")
}

#[gpui_kit::test]
fn an_icon_button_shows_its_label_without_the_state_words(cx: &mut TestAppContext) {
    let tip = one_icon_button(cx, |button| button.current(true).badge(3, "3 unread"));
    assert_eq!(tip.as_deref(), Some("Inbox"));
}

#[gpui_kit::test]
fn an_icon_buttons_own_tip_replaces_the_label(cx: &mut TestAppContext) {
    let tip = one_icon_button(cx, |button| button.tip(Some("You can't do this")));
    assert_eq!(tip.as_deref(), Some("You can't do this"));
}

#[gpui_kit::test]
fn a_disabled_icon_button_still_says_what_it_is(cx: &mut TestAppContext) {
    let tip = one_icon_button(cx, |button| button.disabled(true));
    assert_eq!(tip.as_deref(), Some("Inbox"));
}

#[gpui_kit::test]
fn a_loading_icon_button_still_says_what_it_is(cx: &mut TestAppContext) {
    let tip = one_icon_button(cx, |button| button.loading(true));
    assert_eq!(tip.as_deref(), Some("Inbox"));
}

#[gpui_kit::test]
fn an_unavailable_icon_button_still_says_what_it_is(cx: &mut TestAppContext) {
    let tip = one_icon_button(cx, |button| button.unavailable(true));
    assert_eq!(tip.as_deref(), Some("Inbox"));
}

#[gpui_kit::test]
fn an_icon_button_with_its_popup_open_has_no_tooltip(cx: &mut TestAppContext) {
    assert_eq!(one_icon_button(cx, |button| button.popup_open(true)), None);
}

#[gpui_kit::test]
fn a_tooltip_already_up_goes_when_the_popup_opens(cx: &mut TestAppContext) {
    let open = Rc::new(Cell::new(false));
    let shared = open.clone();
    let (rig, _) = host(cx, move |_| {
        IconButton::new("button", LoungeIcon::Inbox, "Inbox")
            .popup_open(shared.get())
            .into_any_element()
    });
    assert!(hovered_tip(&rig, cx, "button").is_some());
    open.set(true);
    rig.with(cx, |view, _, cx| view.update(cx, |_, cx| cx.notify()));
    assert!(!rig.has(cx, "tooltip"));
}

#[gpui_kit::test]
fn a_locked_action_icon_shows_the_reason_alone(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, |_| {
        crate::community_settings::common::action_icon(
            "remove",
            LoungeIcon::X,
            "Remove",
            Some("You need a role".to_owned()),
            false,
            None,
            |_, _, _| {},
        )
    });
    let tip = hovered_tip(&rig, cx, "remove");
    assert_eq!(tip.as_deref(), Some("You need a role"));
}

#[gpui_kit::test]
fn an_icon_only_pill_button_shows_its_name(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, |_| {
        PillButton::new("pill", "Watch Ann's camera")
            .icon(LoungeIcon::Video)
            .into_any_element()
    });
    let tip = hovered_tip(&rig, cx, "pill");
    assert_eq!(tip.as_deref(), Some("Watch Ann's camera"));
}

#[test]
fn a_pill_button_with_a_word_has_a_tooltip_only_when_given_one() {
    let pill = PillButton::new("pill", "Watch Ann's screen").text("Live");
    assert_eq!(pill.tooltip_text(), None);
    let pill = pill.tip(Some("Watch Ann's screen"));
    assert_eq!(
        pill.tooltip_text().map(|tip| tip.as_ref()),
        Some("Watch Ann's screen")
    );
}

#[test]
fn a_capped_trailing_slot_takes_two_fifths_and_an_uncapped_one_half() {
    use super::lists::{TRAILING_CAP, trailing_share};
    assert_eq!(trailing_share(true), TRAILING_CAP);
    assert_eq!(TRAILING_CAP, 0.4);
    assert_eq!(trailing_share(false), 0.5);
}

/// The width of a row's trailing slot, with a long name and a long tag in a 300px row.
fn trailing_width(cx: &mut TestAppContext, cap: bool, role: &'static str) -> (f32, f32) {
    let (rig, _) = host(cx, move |_| {
        div()
            .w(px(300.))
            .child(
                ListRow::new("r", "Bartholomew Montgomery-Featherstonehaugh the third")
                    .cap_trailing(cap)
                    .trailing(Pill::new(role)),
            )
            .into_any_element()
    });
    rig.with(cx, |_, window, _| {
        let row = window.find("r-trailing").bounds();
        (f32::from(row.size.width), 300.)
    })
}

#[gpui_kit::test]
fn a_long_tag_is_cut_to_two_fifths_of_the_row_with_the_cap(cx: &mut TestAppContext) {
    let long = "Community moderators and event organisers of every kind";
    let (capped, row) = trailing_width(cx, true, long);
    assert!((capped - row * 0.4).abs() < 1., "capped {capped}");
    let (open, _) = trailing_width(cx, false, long);
    assert!((open - row * 0.5).abs() < 1., "open {open}");
}

#[gpui_kit::test]
fn a_short_tag_keeps_its_own_width_with_the_cap(cx: &mut TestAppContext) {
    let (capped, row) = trailing_width(cx, true, "Admin");
    assert!(capped < row * 0.4, "capped {capped}");
}

// ---------------------------------------------------------------------------------------------
// A row of small items in a menu (quick reactions)

fn row_menu_entries(log: &Log, first: Vec<MenuEntry>) -> Vec<MenuEntry> {
    let mut entries = first;
    entries.extend([
        MenuEntry::divider("d1"),
        MenuItem::new("reply", "Reply", record(log, "reply")).into(),
        MenuItem::new("copy", "Copy link", record(log, "copy")).into(),
    ]);
    entries
}

fn react_row(log: &Log, off: &[&str]) -> MenuEntry {
    let item = |id: &'static str, label: &'static str, glyph: &'static str| {
        MenuItem::new(id, label, record(log, id))
            .glyph(glyph)
            .selected(id == "heart")
            .disabled(off.contains(&id))
    };
    MenuEntry::row(
        "react",
        "Quick reactions",
        [
            item("up", "React with thumbs up", "\u{1F44D}"),
            item("down", "React with thumbs down", "\u{1F44E}"),
            item(
                "heart",
                "Remove your red heart reaction",
                "\u{2764}\u{FE0F}",
            ),
            item("laugh", "React with face with tears of joy", "\u{1F602}"),
        ],
    )
}

fn row_menu(log: &Log, off: &'static [&'static str]) -> AnyElement {
    let close = log.clone();
    let entries = row_menu_entries(log, vec![react_row(log, off)]);
    Menu::new("Message options", entries)
        .on_close(move |reason, _, _| close.borrow_mut().push(format!("close {reason:?}")))
        .into_any_element()
}

/// Presses `keys` in order, then Enter, and returns what the menu logged.
fn after(cx: &mut TestAppContext, off: &'static [&'static str], keys: &[&str]) -> Vec<String> {
    let (rig, log) = host(cx, move |log| row_menu(log, off));
    for key in keys {
        press(&rig, cx, key);
    }
    press(&rig, cx, "enter");
    log.take()
}

#[gpui_kit::test]
fn a_menu_with_a_row_opens_on_the_first_ordinary_item(cx: &mut TestAppContext) {
    assert_eq!(after(cx, &[], &[]), ["reply", "close Selected"]);
}

#[gpui_kit::test]
fn up_and_home_reach_the_row(cx: &mut TestAppContext) {
    assert_eq!(after(cx, &[], &["up"]), ["up", "close Selected"]);
    assert_eq!(after(cx, &[], &["home"]), ["up", "close Selected"]);
}

/// [`after`], from the row: Home first.
fn from_row(cx: &mut TestAppContext, off: &'static [&'static str], keys: &[&str]) -> Vec<String> {
    let keys: Vec<&str> = ["home"].iter().chain(keys).copied().collect();
    after(cx, off, &keys)
}

#[gpui_kit::test]
fn left_and_right_move_inside_the_row_and_wrap_at_its_ends(cx: &mut TestAppContext) {
    assert_eq!(from_row(cx, &[], &["right"]), ["down", "close Selected"]);
    assert_eq!(
        from_row(cx, &[], &["right", "right", "right"]),
        ["laugh", "close Selected"]
    );
    assert_eq!(
        from_row(cx, &[], &["right", "right", "right", "right"]),
        ["up", "close Selected"],
        "past the last, back to the first"
    );
    assert_eq!(from_row(cx, &[], &["left"]), ["laugh", "close Selected"]);
    assert_eq!(
        from_row(cx, &[], &["right", "left"]),
        ["up", "close Selected"]
    );
}

#[gpui_kit::test]
fn left_and_right_skip_an_item_that_is_off(cx: &mut TestAppContext) {
    assert_eq!(
        from_row(cx, &["down"], &["right"]),
        ["heart", "close Selected"]
    );
    assert_eq!(
        from_row(cx, &["up"], &[]),
        ["down", "close Selected"],
        "the row is entered on the first that is on"
    );
    assert_eq!(
        from_row(cx, &["up"], &["left"]),
        ["laugh", "close Selected"]
    );
}

#[gpui_kit::test]
fn up_and_down_leave_the_row_as_one_stop_and_come_back_to_where_it_was(cx: &mut TestAppContext) {
    assert_eq!(from_row(cx, &[], &["down"]), ["reply", "close Selected"]);
    assert_eq!(
        from_row(cx, &[], &["down", "down"]),
        ["copy", "close Selected"]
    );
    assert_eq!(
        from_row(cx, &[], &["down", "down", "down"]),
        ["up", "close Selected"],
        "wrapped round to the row"
    );
    assert_eq!(
        from_row(cx, &[], &["up"]),
        ["copy", "close Selected"],
        "up from the row wraps to the last"
    );
    assert_eq!(
        from_row(cx, &[], &["right", "right", "down", "up"]),
        ["heart", "close Selected"],
        "the row remembers its cursor"
    );
}

#[gpui_kit::test]
fn left_and_right_on_a_plain_item_do_nothing_and_a_row_off_entirely_is_skipped(
    cx: &mut TestAppContext,
) {
    assert_eq!(
        from_row(cx, &[], &["down", "right", "left"]),
        ["reply", "close Selected"]
    );
    assert_eq!(
        from_row(cx, &["up", "down", "heart", "laugh"], &[]),
        ["reply", "close Selected"],
        "Home passes a row with nothing usable in it"
    );
}

#[gpui_kit::test]
fn escape_closes_a_menu_with_a_row_without_reacting(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, |log| row_menu(log, &[]));
    press(&rig, cx, "home");
    press(&rig, cx, "right");
    press(&rig, cx, "escape");
    assert_eq!(*log.borrow(), ["close Escape"]);
}

#[gpui_kit::test]
fn a_press_on_a_row_item_reacts_and_one_that_is_off_does_nothing(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, |log| row_menu(log, &["down"]));
    rig.click(cx, "down");
    assert!(log.borrow().is_empty());
    rig.click(cx, "laugh");
    assert_eq!(*log.borrow(), ["laugh", "close Selected"]);
}

#[gpui_kit::test]
fn a_row_is_announced_as_a_group_of_named_items_with_the_mine_one_on(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, |log| row_menu(log, &[]));
    rig.with(cx, |_, window, _| {
        let group = window.find("react");
        assert_eq!(group.role(), Some(Role::Group));
        assert_eq!(group.label(), Some("Quick reactions"));
        let up = window.find("up");
        assert_eq!(up.role(), Some(Role::MenuItemCheckBox));
        assert_eq!(
            up.label(),
            Some("React with thumbs up"),
            "named by what it does, not the emoji"
        );
        assert_eq!(up.checked(), Some(false), "a toggle that is off");
        let heart = window.find("heart");
        assert_eq!(heart.role(), Some(Role::MenuItemCheckBox));
        assert_eq!(heart.label(), Some("Remove your red heart reaction"));
        assert_eq!(heart.checked(), Some(true), "mine is on");
        // A plain item is not a toggle.
        let reply = window.find("reply");
        assert_eq!(reply.role(), Some(Role::MenuItem));
        assert_eq!(reply.checked(), None);
    });
}

#[gpui_kit::test]
fn a_row_never_wraps_even_in_a_narrow_column(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, |log| {
        div()
            .w(px(120.))
            .child(row_menu(log, &[]))
            .into_any_element()
    });
    rig.with(cx, |_, window, _| {
        let ids = ["up", "down", "heart", "laugh"];
        let boxes: Vec<_> = ids.iter().map(|id| window.find(*id).bounds()).collect();
        for pair in boxes.windows(2) {
            assert_eq!(pair[0].origin.y, pair[1].origin.y, "one line: {pair:?}");
            assert!(pair[0].right() <= pair[1].left(), "side by side: {pair:?}");
        }
        assert_eq!(boxes[0].size.width, boxes[0].size.height, "square items");
    });
}

#[gpui_kit::test]
fn a_row_with_nothing_in_it_draws_nothing_and_is_not_a_stop(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, |log| {
        let close = log.clone();
        let entries = row_menu_entries(
            log,
            vec![MenuEntry::row("react", "Quick reactions", Vec::new())],
        );
        Menu::new("Message options", entries)
            .on_close(move |reason, _, _| close.borrow_mut().push(format!("close {reason:?}")))
            .into_any_element()
    });
    assert!(!rig.has(cx, "react"), "no group drawn");
    press(&rig, cx, "enter");
    assert_eq!(
        *log.borrow(),
        ["reply", "close Selected"],
        "opens on the first real item"
    );
    log.borrow_mut().clear();
    press(&rig, cx, "up");
    press(&rig, cx, "up");
    press(&rig, cx, "enter");
    assert_eq!(
        log.borrow()[0],
        "reply",
        "up twice wraps back; the empty row is no stop"
    );
}

/// Sends `key` down (held or not) without releasing it.
fn key_down(rig: &Rig<Host, ()>, cx: &mut TestAppContext, key: &'static str, is_held: bool) {
    let keystroke = Keystroke::parse(key).unwrap();
    rig.with(cx, move |_, window, cx| {
        window.dispatch_event(
            KeyDownEvent {
                keystroke,
                is_held,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
    });
}

/// Releases `key`: GPUI presses a focused control on the release.
fn key_up(rig: &Rig<Host, ()>, cx: &mut TestAppContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).unwrap();
    rig.with(cx, move |_, window, cx| {
        window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
    });
}

/// The repeats of a key held down since before the menu took the focus, then its release, choose
/// nothing, on an ordinary item and on a row's.
#[gpui_kit::test]
fn a_held_enter_or_space_chooses_nothing(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, |log| row_menu(log, &[]));
    rig.with(cx, |_, window, _| window.activate_window());
    for moves in [&[][..], &["home"][..]] {
        for key in moves {
            press(&rig, cx, key);
        }
        for key in ["enter", "space"] {
            key_down(&rig, cx, key, true);
            key_down(&rig, cx, key, true);
            key_up(&rig, cx, key);
            assert!(log.borrow().is_empty(), "{key} held: {:?}", log.borrow());
        }
    }
}

/// A press that began in the menu chooses once, however long it is held.
#[gpui_kit::test]
fn a_press_held_on_an_item_chooses_it_once_on_release(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, |log| row_menu(log, &[]));
    rig.with(cx, |_, window, _| window.activate_window());
    key_down(&rig, cx, "enter", false);
    key_down(&rig, cx, "enter", true);
    key_down(&rig, cx, "enter", true);
    key_up(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["reply", "close Selected"]);
}

/// A menu with nothing but rows and a disabled item: focus is the menu's own.
fn row_only_menu(log: &Log) -> AnyElement {
    let close = log.clone();
    let entries: Vec<MenuEntry> = vec![
        react_row(log, &[]),
        MenuEntry::divider("d1"),
        MenuItem::new("pin", "Pin message", record(log, "pin"))
            .disabled(true)
            .into(),
        MenuEntry::row(
            "more",
            "More reactions",
            vec![MenuItem::new("last", "last", record(log, "last")).glyph("x")],
        ),
    ];
    Menu::new("Message options", entries)
        .on_close(move |reason, _, _| close.borrow_mut().push(format!("close {reason:?}")))
        .into_any_element()
}

#[gpui_kit::test]
fn with_no_ordinary_item_enter_does_nothing_and_the_arrows_lead_in(cx: &mut TestAppContext) {
    let keys: [(&str, &str); 4] = [
        ("down", "up"),
        ("home", "up"),
        ("up", "last"),
        ("end", "last"),
    ];
    for (key, reaction) in keys {
        let (rig, log) = host(cx, row_only_menu);
        press(&rig, cx, "enter");
        press(&rig, cx, "space");
        assert!(
            log.borrow().is_empty(),
            "nothing focused: {:?}",
            log.borrow()
        );
        press(&rig, cx, key);
        press(&rig, cx, "enter");
        assert_eq!(*log.borrow(), [reaction, "close Selected"], "after {key}");
    }
}

#[gpui_kit::test]
fn escape_closes_a_menu_that_focus_never_left(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, row_only_menu);
    press(&rig, cx, "escape");
    assert_eq!(*log.borrow(), ["close Escape"]);
}

/// A menu that opens with every item off, as the channel menu before its level is read: when
/// one comes on while it is open, the menu keeps the focus and the arrows lead to it.
#[gpui_kit::test]
fn a_menu_whose_items_come_on_while_it_is_open_keeps_its_keys(cx: &mut TestAppContext) {
    for hosted in [false, true] {
        let ready = Rc::new(Cell::new(false));
        let flag = ready.clone();
        let (rig, log) = host(cx, move |log| {
            let close = log.clone();
            let entries = vec![
                MenuItem::new("read", "Mark as read", record(log, "read")).disabled(true),
                MenuItem::new("all", "All messages", record(log, "all")).disabled(!flag.get()),
            ];
            let menu = Menu::new("Channel menu", entries)
                .on_close(move |reason, _, _| close.borrow_mut().push(format!("close {reason:?}")));
            if hosted {
                BehaviourRoot::new(menu).into_any_element()
            } else {
                menu.into_any_element()
            }
        });
        press(&rig, cx, "down");
        ready.set(true);
        redraw(&rig, cx);
        redraw(&rig, cx);
        press(&rig, cx, "enter");
        assert!(
            log.borrow().is_empty(),
            "hosted {hosted}: focus is not moved by itself: {:?}",
            log.borrow()
        );
        press(&rig, cx, "down");
        press(&rig, cx, "enter");
        assert_eq!(*log.borrow(), ["all", "close Selected"], "hosted {hosted}");
    }
}

/// A row of named items, with any named in `off` disabled.
fn numbered_row(log: &Log, ids: &[&'static str], off: &[&str]) -> MenuEntry {
    MenuEntry::row(
        "react",
        "Quick reactions",
        ids.iter().map(|id| {
            MenuItem::new(*id, *id, record(log, *id))
                .glyph("x")
                .disabled(off.contains(id))
        }),
    )
}

fn numbered_menu(log: &Log, ids: &[&'static str], off: &[&str]) -> AnyElement {
    let close = log.clone();
    let entries = row_menu_entries(log, vec![numbered_row(log, ids, off)]);
    Menu::new("Message options", entries)
        .on_close(move |reason, _, _| close.borrow_mut().push(format!("close {reason:?}")))
        .into_any_element()
}

/// Presses `id` with `button`, drags off it and releases, without clicking it.
fn press_drag_off_release(
    rig: &Rig<Host, ()>,
    cx: &mut TestAppContext,
    id: &str,
    button: MouseButton,
) {
    let id = id.to_owned();
    let at = rig.with(cx, move |_, window, _| window.find(id).bounds().center());
    let off = point(px(880.), px(780.));
    let mut vcx = VisualTestContext::from_window(rig.window, cx);
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    vcx.simulate_mouse_down(at, button, Modifiers::default());
    vcx.simulate_mouse_move(off, Some(button), Modifiers::default());
    vcx.simulate_mouse_up(off, button, Modifiers::default());
    vcx.run_until_parked();
    rig.with(cx, |_, _, _| {});
}

#[gpui_kit::test]
fn a_press_on_another_row_item_keeps_the_keys_working_for_every_button(cx: &mut TestAppContext) {
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let (rig, log) = host(cx, |log| {
            numbered_menu(log, &["one", "two", "three", "four", "five"], &[])
        });
        press_drag_off_release(&rig, cx, "four", button);
        assert!(log.borrow().is_empty(), "{button:?}: {:?}", log.borrow());
        assert!(rig.has(cx, "five"), "{button:?}: the menu is still open");
        press(&rig, cx, "right");
        press(&rig, cx, "enter");
        assert_eq!(*log.borrow(), ["five", "close Selected"], "{button:?}");
    }
    let (rig, log) = host(cx, |log| {
        numbered_menu(log, &["one", "two", "three", "four", "five"], &["four"])
    });
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        press_drag_off_release(&rig, cx, "four", button);
        assert!(log.borrow().is_empty(), "{button:?}: {:?}", log.borrow());
    }
    press(&rig, cx, "home");
    press(&rig, cx, "right");
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["two", "close Selected"]);
}

/// An inline menu opened from a button, closing when it reports.
fn inline_row_menu(log: &Log, window: &mut Window, cx: &mut App) -> AnyElement {
    let opener = window
        .use_keyed_state("row-opener", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let open = window
        .use_keyed_state("row-inline-open", cx, |_, _| true)
        .clone();
    let focused_once = window.use_keyed_state("row-opener-focused", cx, |_, _| false);
    if !*focused_once.read(cx) {
        focused_once.update(cx, |done, _| *done = true);
        window.focus(&opener, cx);
    }
    let shown = *open.read(cx);
    let close = open.clone();
    let menu_log = log.clone();
    let ids = ["one", "two", "three", "four", "five"];
    let entries = row_menu_entries(log, vec![numbered_row(log, &ids, &[])]);
    div()
        .child(
            gpui_kit::base::Button::new("row-opener")
                .track_focus(&opener)
                .child("Open"),
        )
        .when(shown, |column| {
            column.child(Menu::new("Message options", entries).inline().on_close(
                move |reason, _, cx| {
                    menu_log.borrow_mut().push(format!("close {reason:?}"));
                    close.update(cx, |open, cx| {
                        *open = false;
                        cx.notify();
                    });
                },
            ))
        })
        .into_any_element()
}

#[gpui_kit::test]
fn a_click_on_another_row_item_in_an_inline_menu_returns_focus_to_the_opener(
    cx: &mut TestAppContext,
) {
    let (rig, log) = host_in(cx, inline_row_menu);
    rig.with(cx, |_, window, cx| window.click("four", cx));
    assert_eq!(*log.borrow(), ["four", "close Selected"]);
    rig.with(cx, |_, window, _| {
        assert_eq!(window.find("row-opener").focused(), Some(true));
    });
}

#[gpui_kit::test]
fn a_rows_cursor_follows_its_item_across_insertions(cx: &mut TestAppContext) {
    let inserted = Rc::new(Cell::new(false));
    let flag = inserted.clone();
    let (rig, log) = host_in(cx, move |log, _, _| {
        let ids: &[&'static str] = if flag.get() {
            &["new", "one", "two", "three", "four"]
        } else {
            &["one", "two", "three", "four"]
        };
        let close = log.clone();
        let entries = vec![numbered_row(log, ids, &[])];
        Menu::new("Message options", entries)
            .on_close(move |reason, _, _| close.borrow_mut().push(format!("close {reason:?}")))
            .into_any_element()
    });
    press(&rig, cx, "home");
    press(&rig, cx, "right");
    inserted.set(true);
    press(&rig, cx, "enter");
    assert_eq!(*log.borrow(), ["two", "close Selected"]);
}

/// What the tooltip on screen says.
fn tip_now(rig: &Rig<Host, ()>, cx: &mut TestAppContext) -> Option<String> {
    rig.with(cx, |_, window, _| {
        window
            .try_find("tooltip")
            .map(|tip| tip.label().unwrap_or_default().to_owned())
    })
}

/// A button whose name follows `muted`.
fn toggling_button(cx: &mut TestAppContext) -> (Rig<Host, ()>, Rc<Cell<bool>>) {
    let muted = Rc::new(Cell::new(false));
    let shared = muted.clone();
    let (rig, _) = host(cx, move |_| {
        let label = if shared.get() { "Unmute" } else { "Mute" };
        IconButton::new("button", LoungeIcon::Mic, label).into_any_element()
    });
    (rig, muted)
}

fn redraw(rig: &Rig<Host, ()>, cx: &mut TestAppContext) {
    rig.with(cx, |view, _, cx| view.update(cx, |_, cx| cx.notify()));
}

#[gpui_kit::test]
fn a_tooltip_already_up_follows_the_words(cx: &mut TestAppContext) {
    let (rig, muted) = toggling_button(cx);
    assert_eq!(hovered_tip(&rig, cx, "button").as_deref(), Some("Mute"));
    muted.set(true);
    redraw(&rig, cx);
    assert_eq!(tip_now(&rig, cx).as_deref(), Some("Unmute"));
    muted.set(false);
    redraw(&rig, cx);
    assert_eq!(tip_now(&rig, cx).as_deref(), Some("Mute"));
}

#[gpui_kit::test]
fn a_tooltip_waiting_to_show_says_the_new_words(cx: &mut TestAppContext) {
    let (rig, muted) = toggling_button(cx);
    rig.with(cx, |_, window, cx| window.hover("button", cx));
    cx.executor().advance_clock(Duration::from_millis(100));
    assert_eq!(tip_now(&rig, cx), None, "still waiting");
    muted.set(true);
    redraw(&rig, cx);
    cx.executor().advance_clock(Duration::from_secs(2));
    assert_eq!(tip_now(&rig, cx).as_deref(), Some("Unmute"));
}

#[gpui_kit::test]
fn a_tooltip_drops_the_bidi_controls_of_a_name(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, |_| {
        IconButton::new(
            "button",
            LoungeIcon::Inbox,
            "Watch \u{202E}nna\u{2069}'s screen",
        )
        .into_any_element()
    });
    let tip = hovered_tip(&rig, cx, "button");
    assert_eq!(tip.as_deref(), Some("Watch nna's screen"));
}

#[gpui_kit::test]
fn a_videos_play_tooltip_is_on_the_whole_circle(cx: &mut TestAppContext) {
    use super::chat::{AttachmentKind, AttachmentTile};
    let (rig, _) = host(cx, |_| {
        AttachmentTile::new("video", AttachmentKind::Video, "clip.mp4")
            .on_open(|_, _| {})
            .into_any_element()
    });
    let mark = super::chat::child_id(&"video".into(), "play-mark");
    let circle = rig.with(cx, move |_, window, _| window.find(mark).bounds());
    assert_eq!(
        f32::from(circle.size.width),
        semaphore_design::lounge::CONTROL_LG
    );
    // Its edge, well outside the glyph.
    let edge = circle.origin + gpui_kit::point(px(3.), circle.size.height / 2.);
    assert_eq!(tip_now(&rig, cx), None);
    gpui_kit::VisualTestContext::from_window(rig.window, cx).simulate_mouse_move(
        edge,
        None,
        gpui_kit::Modifiers::default(),
    );
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(tip_now(&rig, cx).as_deref(), Some("Play"));
}

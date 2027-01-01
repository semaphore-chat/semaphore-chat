//! The recovery key: its row, making one and typing its end back, removing it; and the sign-out
//! question.

use super::e2ee_fixtures::*;
use super::{
    E2eeScreens, E2eeTap, E2eeUiEvent, MadeKey, PRESS_GUARD, Secret, SignOutChoice, SignOutDialog,
    SignOutEvent,
};
use crate::dms::rig::{Rig, rig_sized};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Context, ElementId, SharedString, TestAppContext, Window};
use semaphore_core::e2ee::words;
use semaphore_core::model::{E2eeAnswer, E2eeOlder, E2eeRecovery, E2eeRecoveryOlder, E2eeView};
use std::time::Duration;

type Page = Rig<Screen, Said>;

const KEY: &str = "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01-2345-6789";
const GROUPS: &str = "23456789";

fn with(recovery: E2eeRecovery) -> E2eeView {
    E2eeView {
        recovery,
        ..listed()
    }
}

fn none() -> E2eeView {
    with(E2eeRecovery::None { offer: false })
}

fn on(older: E2eeRecoveryOlder, can_add_older: bool) -> E2eeView {
    with(E2eeRecovery::On {
        id: "d-key".into(),
        older,
        can_add_older,
    })
}

fn open(cx: &mut TestAppContext, view: E2eeView) -> Page {
    rig_sized(cx, 900., 1200., move |_, cx| {
        Screen::new(view, sessions(), cx)
    })
}

fn screens<R>(
    page: &Page,
    cx: &mut TestAppContext,
    run: impl FnOnce(&mut E2eeScreens, &mut Window, &mut Context<E2eeScreens>) -> R,
) -> R {
    page.with(cx, |screen, window, cx| {
        let screens = screen.read(cx).screens.clone();
        screens.update(cx, |screens, cx| run(screens, window, cx))
    })
}

fn show(page: &Page, cx: &mut TestAppContext, view: E2eeView) {
    screens(page, cx, |screens, _, cx| screens.set_view(view, cx));
}

/// What was sent to the app since the last call.
fn sent(page: &Page) -> Vec<E2eeUiEvent> {
    let sent = page
        .events()
        .into_iter()
        .filter_map(|said| match said {
            Said::E2ee(event) => Some(event),
            Said::Page(_) => None,
        })
        .collect();
    page.clear();
    sent
}

#[track_caller]
fn one_tap(page: &Page) -> (u64, E2eeTap) {
    let mut sent = sent(page);
    assert_eq!(sent.len(), 1, "{sent:?}");
    match sent.remove(0) {
        E2eeUiEvent::Tap { seq, tap } => (seq, tap),
        other => panic!("{other:?}"),
    }
}

fn answer(page: &Page, cx: &mut TestAppContext, seq: u64, answer: E2eeAnswer) {
    screens(page, cx, |screens, window, cx| {
        screens.answered(seq, answer, window, cx)
    });
}

fn say(text: &str, danger: bool) -> E2eeUiEvent {
    E2eeUiEvent::Say {
        text: text.into(),
        danger,
    }
}

fn label(page: &Page, cx: &mut TestAppContext, id: &'static str) -> Option<String> {
    page.with(cx, move |_, window, _| {
        window.find(id).label().map(str::to_owned)
    })
}

fn settle(cx: &mut TestAppContext) {
    cx.executor()
        .advance_clock(PRESS_GUARD + Duration::from_millis(1));
    cx.run_until_parked();
}

fn press(page: &Page, cx: &mut TestAppContext, key: &'static str) {
    page.with(cx, move |_, window, cx| window.press(key, cx));
    cx.run_until_parked();
}

fn type_in(page: &Page, cx: &mut TestAppContext, field: &str, words: &str) {
    let (field, words) = (field.to_owned(), words.to_owned());
    page.with(cx, move |_, window, cx| {
        window.click(ElementId::from(SharedString::from(field)), cx);
        window.render_frame(cx);
        window.input(&words, cx);
    });
}

fn made(page: &Page, cx: &mut TestAppContext, seq: u64, replaces: bool) {
    screens(page, cx, |screens, _, cx| {
        let key = MadeKey {
            draft: 7,
            key: Secret(KEY.to_owned().into()),
            replaces,
        };
        screens.made(seq, Ok(key), cx)
    });
}

/// The number of the request for a new key.
#[track_caller]
fn asked_for_a_key(page: &Page) -> u64 {
    match sent(page).as_slice() {
        [E2eeUiEvent::MakeKey { seq }] => *seq,
        other => panic!("{other:?}"),
    }
}

/// The page with a new key on it.
fn shown(cx: &mut TestAppContext) -> Page {
    let page = open(cx, none());
    page.click(cx, "e2ee-recovery-make");
    let seq = asked_for_a_key(&page);
    made(&page, cx, seq, false);
    page
}

/// The page asking for the key's last two groups.
fn checking(cx: &mut TestAppContext) -> Page {
    let page = shown(cx);
    page.click(cx, "e2ee-key-wrote");
    page
}

fn confirm(page: &Page, cx: &mut TestAppContext) -> u64 {
    type_in(page, cx, "e2ee-key-groups", GROUPS);
    page.click(cx, "e2ee-key-confirm");
    let (seq, tap) = one_tap(page);
    let typed = Secret(GROUPS.to_owned().into());
    assert_eq!(tap, E2eeTap::RecoveryConfirm { draft: 7, typed });
    seq
}

const ROW: [&str; 4] = [
    "e2ee-recovery-make",
    "e2ee-recovery-later",
    "e2ee-recovery-add-older",
    "e2ee-recovery-remove",
];

#[gpui_kit::test]
fn each_state_of_the_key_has_its_line_and_buttons(cx: &mut TestAppContext) {
    use E2eeRecoveryOlder as O;
    let page = open(cx, with(E2eeRecovery::Unavailable));
    assert!(!page.has(cx, "e2ee-recovery"));
    let id = || "d-key".to_owned();
    let cases: [(E2eeView, &str, &[&str]); 6] = [
        (none(), words::RECOVERY_WHAT, &["e2ee-recovery-make"]),
        (
            with(E2eeRecovery::None { offer: true }),
            words::RECOVERY_WHAT,
            &["e2ee-recovery-make", "e2ee-recovery-later"],
        ),
        (
            with(E2eeRecovery::TurningOn),
            words::RECOVERY_TURNING_ON,
            &[],
        ),
        (
            with(E2eeRecovery::Saving { id: id() }),
            words::RECOVERY_SAVING,
            &["e2ee-recovery-make", "e2ee-recovery-remove"],
        ),
        (
            on(O::All, false),
            words::RECOVERY_ON,
            &["e2ee-recovery-make", "e2ee-recovery-remove"],
        ),
        (
            on(O::SomeMissing, true),
            words::RECOVERY_SOME_MISSING,
            &[
                "e2ee-recovery-make",
                "e2ee-recovery-add-older",
                "e2ee-recovery-remove",
            ],
        ),
    ];
    for (view, line, buttons) in cases {
        show(&page, cx, view);
        assert_eq!(
            label(&page, cx, "e2ee-recovery-line").as_deref(),
            Some(line),
            "{line}"
        );
        let drawn: Vec<&str> = ROW.into_iter().filter(|id| page.has(cx, id)).collect();
        assert_eq!(drawn, buttons, "{line}");
    }
    show(&page, cx, E2eeView::default());
    assert!(!page.has(cx, "e2ee-recovery"));
}

#[gpui_kit::test]
fn later_and_adding_older_messages_are_core_taps(cx: &mut TestAppContext) {
    let page = open(cx, with(E2eeRecovery::None { offer: true }));
    page.click(cx, "e2ee-recovery-later");
    page.click(cx, "e2ee-recovery-later");
    assert_eq!(one_tap(&page).1, E2eeTap::RecoveryLater);
    show(&page, cx, on(E2eeRecoveryOlder::Unknown, true));
    page.click(cx, "e2ee-recovery-add-older");
    page.click(cx, "e2ee-recovery-add-older");
    let device = "d-key".to_owned();
    assert_eq!(one_tap(&page).1, E2eeTap::SendOlder { device });
}

#[gpui_kit::test]
fn a_new_key_is_shown_copied_and_typed_back_before_it_counts(cx: &mut TestAppContext) {
    let page = shown(cx);
    assert_eq!(label(&page, cx, "e2ee-key-shown").as_deref(), Some(KEY));
    // Nothing is sent by showing it, and Enter on the focus it opens with sends nothing either.
    assert_eq!(sent(&page), []);
    page.click(cx, "e2ee-key-copy");
    assert_eq!(sent(&page), [say(words::RECOVERY_COPIED, false)]);
    let copied = cx.update(|cx| cx.read_from_clipboard());
    assert_eq!(copied.and_then(|item| item.text()).as_deref(), Some(KEY));

    page.click(cx, "e2ee-key-wrote");
    assert!(!page.has(cx, "e2ee-key-shown"), "not beside the field");
    // Nothing typed yet.
    page.click(cx, "e2ee-key-confirm");
    assert_eq!(sent(&page), []);
    page.click(cx, "e2ee-key-back");
    assert!(page.has(cx, "e2ee-key-shown"));
    page.click(cx, "e2ee-key-wrote");

    let seq = confirm(&page, cx);
    page.click(cx, "e2ee-key-confirm");
    press(&page, cx, "enter");
    assert_eq!(sent(&page), [], "one at a time");
    answer(&page, cx, seq, E2eeAnswer::Mismatch);
    assert!(page.has(cx, "e2ee-line"));
    assert!(page.has(cx, "e2ee-key-groups"));

    page.click(cx, "e2ee-key-confirm");
    let (seq, _) = one_tap(&page);
    // Core changes the view before it answers.
    show(&page, cx, with(E2eeRecovery::TurningOn));
    assert!(page.has(cx, "e2ee-key-groups"));
    answer(&page, cx, seq, E2eeAnswer::Taken);
    assert!(!page.has(cx, "dialog-panel"));
    assert_eq!(sent(&page), [], "a settled draft is not canceled");
}

#[gpui_kit::test]
fn neither_the_key_nor_its_end_is_printed(cx: &mut TestAppContext) {
    let tap = E2eeTap::RecoveryConfirm {
        draft: 1,
        typed: Secret(GROUPS.to_owned().into()),
    };
    let made = MadeKey {
        draft: 1,
        key: Secret(KEY.to_owned().into()),
        replaces: false,
    };
    let printed = format!("{tap:?} {made:?}");
    assert!(!printed.contains("6789"), "{printed}");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn cancel_before_it_is_sent_drops_the_draft_and_says_nothing(cx: &mut TestAppContext) {
    let page = shown(cx);
    page.click(cx, "e2ee-cancel");
    assert!(!page.has(cx, "dialog-panel"));
    let (seq, tap) = one_tap(&page);
    assert_eq!(tap, E2eeTap::RecoveryCancel { draft: 7 });
    answer(&page, cx, seq, E2eeAnswer::Taken);
    assert_eq!(sent(&page), []);
}

#[gpui_kit::test]
fn escape_cancels_a_key_and_a_press_beside_it_does_not(cx: &mut TestAppContext) {
    let page = shown(cx);
    page.with(cx, |_, window, cx| {
        window.click_at(
            "dialog-scrim",
            gpui_kit::point(gpui_kit::px(4.), gpui_kit::px(4.)),
            cx,
        )
    });
    cx.run_until_parked();
    assert!(page.has(cx, "e2ee-key-shown"));
    assert_eq!(sent(&page), []);
    press(&page, cx, "escape");
    assert!(!page.has(cx, "dialog-panel"));
    assert_eq!(one_tap(&page).1, E2eeTap::RecoveryCancel { draft: 7 });
}

#[gpui_kit::test]
fn a_key_that_was_sent_is_said_to_be_when_its_dialog_closes(cx: &mut TestAppContext) {
    let page = checking(cx);
    let seq = confirm(&page, cx);
    // Closed while it runs, as another server comes on screen.
    screens(&page, cx, |screens, _, cx| screens.close_dialogs(cx));
    let (cancel, tap) = one_tap(&page);
    assert_eq!(tap, E2eeTap::RecoveryCancel { draft: 7 });
    answer(&page, cx, cancel, E2eeAnswer::Underway);
    assert_eq!(sent(&page), [say(words::RECOVERY_SENT, true)]);
    answer(&page, cx, seq, E2eeAnswer::Taken);
    assert_eq!(sent(&page), [say(words::RECOVERY_SENT, true)]);
    assert!(!page.has(cx, "dialog-panel"));
}

#[gpui_kit::test]
fn an_unknown_outcome_says_to_keep_what_was_written(cx: &mut TestAppContext) {
    let page = checking(cx);
    let seq = confirm(&page, cx);
    show(&page, cx, with(E2eeRecovery::TurningOn));
    answer(&page, cx, seq, E2eeAnswer::Underway);
    assert!(page.has(cx, "e2ee-done"));
    assert!(!page.has(cx, "e2ee-key-groups"));
    page.click(cx, "e2ee-done");
    assert!(!page.has(cx, "dialog-panel"));
    assert_eq!(sent(&page), []);
}

#[gpui_kit::test]
fn a_stale_confirm_closes_and_says_so(cx: &mut TestAppContext) {
    let page = checking(cx);
    let seq = confirm(&page, cx);
    answer(&page, cx, seq, E2eeAnswer::Stale);
    assert!(!page.has(cx, "dialog-panel"));
    assert_eq!(
        sent(&page),
        [
            say(words::CHANGED, true),
            say(words::RECOVERY_NOT_TURNED_ON, true)
        ]
    );
}

#[gpui_kit::test]
fn a_replacement_is_warned_of_before_it_is_made(cx: &mut TestAppContext) {
    let view = E2eeView {
        older: Some(E2eeOlder::NeedsRecoveryKey),
        ..on(E2eeRecoveryOlder::All, false)
    };
    let page = open(cx, view);
    page.click(cx, "e2ee-recovery-make");
    assert!(page.has(cx, "e2ee-warning"));
    assert!(page.has(cx, "e2ee-older-first"));
    assert_eq!(sent(&page), [], "nothing is made yet");
    press(&page, cx, "enter");
    assert!(!page.has(cx, "dialog-panel"), "Enter is Cancel");
    page.click(cx, "e2ee-recovery-make");
    page.click(cx, "e2ee-key-make");
    let seq = asked_for_a_key(&page);
    made(&page, cx, seq, true);
    assert!(page.has(cx, "e2ee-warning"));
}

#[gpui_kit::test]
fn a_key_that_arrives_after_its_dialog_closed_is_dropped(cx: &mut TestAppContext) {
    let page = open(cx, none());
    page.click(cx, "e2ee-recovery-make");
    let seq = asked_for_a_key(&page);
    assert!(page.has(cx, "e2ee-making"));
    page.click(cx, "e2ee-cancel");
    // Opened anew: the first request's key is not this dialog's.
    page.click(cx, "e2ee-recovery-make");
    let again = asked_for_a_key(&page);
    made(&page, cx, seq, false);
    assert!(!page.has(cx, "e2ee-key-shown"));
    assert_eq!(one_tap(&page).1, E2eeTap::RecoveryCancel { draft: 7 });
    screens(&page, cx, |screens, _, cx| {
        screens.made(again, Err(E2eeAnswer::Underway), cx)
    });
    assert!(page.has(cx, "e2ee-line"));
}

#[gpui_kit::test]
fn the_key_goes_when_this_device_may_not_have_one(cx: &mut TestAppContext) {
    for (page, view) in [
        (shown(cx), with(E2eeRecovery::Unavailable)),
        (checking(cx), E2eeView::default()),
    ] {
        show(&page, cx, view);
        assert!(!page.has(cx, "dialog-panel"));
        dropped_and_said(&page, cx);
    }
}

/// The draft was canceled and the key said not to count, once.
#[track_caller]
fn dropped_and_said(page: &Page, cx: &mut TestAppContext) {
    let mut events = sent(page);
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events.pop(), Some(say(words::RECOVERY_NOT_TURNED_ON, true)));
    let Some(E2eeUiEvent::Tap { seq, tap }) = events.pop() else {
        panic!("no cancel");
    };
    assert_eq!(tap, E2eeTap::RecoveryCancel { draft: 7 });
    answer(page, cx, seq, E2eeAnswer::Taken);
    assert_eq!(sent(page), []);
}

#[gpui_kit::test]
fn a_key_on_screen_as_its_server_leaves_it_is_said_not_to_count(cx: &mut TestAppContext) {
    for page in [shown(cx), checking(cx)] {
        screens(&page, cx, |screens, _, cx| screens.leave_screen(cx));
        assert!(!page.has(cx, "dialog-panel"));
        dropped_and_said(&page, cx);
    }
}

#[gpui_kit::test]
fn a_key_being_turned_on_as_its_server_leaves_waits_for_core(cx: &mut TestAppContext) {
    let page = checking(cx);
    let seq = confirm(&page, cx);
    screens(&page, cx, |screens, _, cx| screens.leave_screen(cx));
    let (cancel, tap) = one_tap(&page);
    assert_eq!(tap, E2eeTap::RecoveryCancel { draft: 7 });
    // Core had not sent it.
    answer(&page, cx, cancel, E2eeAnswer::Taken);
    assert_eq!(sent(&page), [say(words::RECOVERY_NOT_TURNED_ON, true)]);
    answer(&page, cx, seq, E2eeAnswer::Stale);
    assert_eq!(sent(&page), []);
}

#[gpui_kit::test]
fn a_key_turned_on_after_cancel_is_said_to_be(cx: &mut TestAppContext) {
    let page = checking(cx);
    let seq = confirm(&page, cx);
    page.click(cx, "e2ee-cancel");
    // Core had settled the draft already: the view, then the two answers.
    let (cancel, _) = one_tap(&page);
    show(&page, cx, on(E2eeRecoveryOlder::All, false));
    answer(&page, cx, cancel, E2eeAnswer::Stale);
    assert_eq!(sent(&page), []);
    answer(&page, cx, seq, E2eeAnswer::Taken);
    assert_eq!(sent(&page), [say(words::RECOVERY_SENT, true)]);
}

#[gpui_kit::test]
fn removing_the_key_is_asked_and_takes_no_early_press(cx: &mut TestAppContext) {
    let page = open(cx, on(E2eeRecoveryOlder::All, false));
    page.click(cx, "e2ee-recovery-remove");
    settle(cx);
    // Enter, on the focus it opens with, is Cancel.
    press(&page, cx, "enter");
    assert!(!page.has(cx, "dialog-panel"), "Enter is Cancel");
    assert_eq!(sent(&page), []);

    page.click(cx, "e2ee-recovery-remove");
    // The second press of a double click removes nothing.
    page.click(cx, "e2ee-key-remove");
    assert_eq!(sent(&page), []);
    settle(cx);
    page.click(cx, "e2ee-key-remove");
    page.click(cx, "e2ee-key-remove");
    let (seq, tap) = one_tap(&page);
    let id = "d-key".to_owned();
    assert_eq!(tap, E2eeTap::RecoveryRemove { id });
    answer(&page, cx, seq, E2eeAnswer::Underway);
    assert!(page.has(cx, "e2ee-line"));

    settle(cx);
    page.click(cx, "e2ee-key-remove");
    let (seq, _) = one_tap(&page);
    // The key is gone from the view before core answers.
    show(&page, cx, none());
    assert!(page.has(cx, "e2ee-key-remove"));
    answer(&page, cx, seq, E2eeAnswer::Taken);
    assert!(!page.has(cx, "dialog-panel"));
    assert_eq!(sent(&page), []);
}

// The sign-out question

type Leave = Rig<SignOutDialog, SignOutEvent>;

fn leaving(cx: &mut TestAppContext) -> Leave {
    rig_sized(cx, 900., 700., |_, _| SignOutDialog::new(None, None))
}

fn ask(leave: &Leave, cx: &mut TestAppContext, not_ready: bool) {
    leave.with(cx, move |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.ask(Some(words::LAST_DEVICE_WARNING), not_ready, None, cx)
        })
    });
}

const CHOICES: [&str; 3] = ["sign-out-cancel", "sign-out-keep", "sign-out-delete"];

#[gpui_kit::test]
fn while_core_decides_there_is_nothing_to_press(cx: &mut TestAppContext) {
    let leave = leaving(cx);
    assert!(leave.has(cx, "sign-out-running"));
    assert!(CHOICES.into_iter().all(|id| !leave.has(cx, id)));
    leave.with(cx, |_, window, cx| window.press("escape", cx));
    assert!(leave.events().is_empty());
}

#[gpui_kit::test]
fn the_question_takes_one_press_once_it_has_stood(cx: &mut TestAppContext) {
    let leave = leaving(cx);
    ask(&leave, cx, true);
    assert!(leave.has(cx, "sign-out-warning"));
    assert!(leave.has(cx, "sign-out-not-ready"));
    leave.click(cx, "sign-out-delete");
    leave.click(cx, "sign-out-keep");
    assert!(leave.events().is_empty(), "too early");
    settle(cx);
    leave.click(cx, "sign-out-delete");
    leave.click(cx, "sign-out-delete");
    leave.click(cx, "sign-out-keep");
    leave.click(cx, "sign-out-cancel");
    leave.with(cx, |_, window, cx| window.press("escape", cx));
    assert_eq!(
        leave.events(),
        [SignOutEvent::Choose(SignOutChoice::Delete)]
    );
    leave.clear();
    leave.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| dialog.failed(words::KEYS_NOT_DELETED, cx))
    });
    assert!(leave.has(cx, "sign-out-line"));
    leave.click(cx, "sign-out-keep");
    assert_eq!(leave.events(), [SignOutEvent::Choose(SignOutChoice::Keep)]);
}

#[gpui_kit::test]
fn while_the_keys_are_deleted_only_try_again_is_ever_offered(cx: &mut TestAppContext) {
    let leave = leaving(cx);
    ask(&leave, cx, false);
    for again in [false, true] {
        leave.with(cx, move |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| dialog.deleting(again, cx))
        });
        assert!(leave.has(cx, "sign-out-deleting"));
        assert!(CHOICES.into_iter().all(|id| !leave.has(cx, id)));
        assert_eq!(leave.has(cx, "sign-out-again"), again);
        leave.with(cx, |_, window, cx| window.press("escape", cx));
    }
    assert!(leave.events().is_empty());
    leave.click(cx, "sign-out-again");
    assert_eq!(leave.events(), [SignOutEvent::Again]);
}

#[gpui_kit::test]
fn escape_and_enter_on_the_question_cancel(cx: &mut TestAppContext) {
    for key in ["escape", "enter"] {
        let leave = leaving(cx);
        ask(&leave, cx, false);
        assert!(!leave.has(cx, "sign-out-not-ready"));
        settle(cx);
        leave.with(cx, move |_, window, cx| window.press(key, cx));
        cx.run_until_parked();
        assert_eq!(leave.events(), [SignOutEvent::Cancel], "{key}");
    }
}

//! Each state's buttons, each tap's answer, and what a dialog does when things move under it.

use super::e2ee_fixtures::*;
use super::{E2eeScreens, E2eeTap, E2eeUiEvent, PRESS_GUARD, SessionsEvent};
use crate::dms::rig::{Rig, rig_sized};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Context, ElementId, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, PlatformInput, TestAppContext, Window, point, px,
};
use semaphore_core::e2ee::words;
use semaphore_core::model::{
    E2eeAnswer, E2eeBusy, E2eeOlder, E2eeStep, E2eeStopped, E2eeUnavailable, E2eeView, E2eeWayOut,
};
use std::time::Duration;

type Page = Rig<Screen, Said>;

const WAYS: [&str; 6] = [
    "e2ee-way-retry",
    "e2ee-way-recovery",
    "e2ee-way-start-over",
    "e2ee-way-that-was-me",
    "e2ee-way-use-devices",
    "e2ee-way-set-up",
];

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

/// The taps sent since the last call, with their numbers.
fn taps(page: &Page) -> Vec<(u64, E2eeTap)> {
    let taps = page
        .events()
        .into_iter()
        .filter_map(|said| match said {
            Said::E2ee(E2eeUiEvent::Tap { seq, tap }) => Some((seq, tap)),
            _ => None,
        })
        .collect();
    page.clear();
    taps
}

#[track_caller]
fn one_tap(page: &Page) -> (u64, E2eeTap) {
    let mut taps = taps(page);
    assert_eq!(taps.len(), 1, "{taps:?}");
    taps.remove(0)
}

fn answer(page: &Page, cx: &mut TestAppContext, seq: u64, answer: E2eeAnswer) {
    screens(page, cx, |screens, window, cx| {
        screens.answered(seq, answer, window, cx)
    });
}

/// What was said and asked of the app since the last call, taps aside.
fn asks(page: &Page) -> Vec<Said> {
    let asks = page
        .events()
        .into_iter()
        .filter(|said| !matches!(said, Said::E2ee(E2eeUiEvent::Tap { .. })))
        .collect();
    page.clear();
    asks
}

fn said(text: &str, danger: bool) -> Said {
    Said::E2ee(E2eeUiEvent::Say {
        text: text.into(),
        danger,
    })
}

fn drawn_ways(page: &Page, cx: &mut TestAppContext) -> Vec<&'static str> {
    WAYS.into_iter().filter(|id| page.has(cx, id)).collect()
}

fn type_in(page: &Page, cx: &mut TestAppContext, field: &str, words: &str) {
    let (field, words) = (field.to_owned(), words.to_owned());
    page.with(cx, move |_, window, cx| {
        window.click(ElementId::from(gpui_kit::SharedString::from(field)), cx);
        window.render_frame(cx);
        window.input(&words, cx);
    });
}

fn settle(cx: &mut TestAppContext) {
    cx.executor()
        .advance_clock(PRESS_GUARD + Duration::from_millis(1));
    cx.run_until_parked();
}

/// A key as core makes them.
fn a_key() -> String {
    struct Same;
    impl semaphore_e2ee::Random for Same {
        fn fill(&mut self, out: &mut [u8]) {
            out.fill(7);
        }
    }
    semaphore_e2ee::RecoveryKey::new(&mut Same)
        .shown()
        .to_string()
}

#[gpui_kit::test]
fn with_encryption_off_the_page_has_nothing_of_it(cx: &mut TestAppContext) {
    let page = open(cx, E2eeView::default());
    assert!(!page.has(cx, "e2ee-this-device"));
    assert!(drawn_ways(&page, cx).is_empty());
    assert!(!page.has(cx, "dialog-panel"));
    assert_eq!(screens(&page, cx, |s, _, _| s.dialog_rank()), 0);
    // A session's button signs it out as it always did.
    page.click(cx, "session-revoke-s-phone");
    assert_eq!(
        page.events(),
        [Said::Page(SessionsEvent::Revoke {
            session_id: "s-phone".into()
        })]
    );
    page.clear();
    page.click(cx, "sessions-revoke-others");
    page.click(cx, "sessions-confirm-revoke");
    assert_eq!(page.events(), [Said::Page(SessionsEvent::RevokeOthers)]);
}

#[gpui_kit::test]
fn each_state_draws_the_ways_out_core_gives_it_and_no_other(cx: &mut TestAppContext) {
    use E2eeUnavailable as U;
    use E2eeWayOut as W;
    let page = open(cx, E2eeView::default());
    let deletes = W::SetUpAgain { deletes_keys: true };
    let keeps = W::SetUpAgain {
        deletes_keys: false,
    };
    for (view, drawn) in [
        (
            waiting(&[W::UseRecoveryKey, W::StartOver]),
            vec!["e2ee-way-recovery", "e2ee-way-start-over"],
        ),
        (waiting(&[W::StartOver]), vec!["e2ee-way-start-over"]),
        (
            stopped(E2eeStopped::StartedOver),
            vec!["e2ee-way-start-over", "e2ee-way-that-was-me"],
        ),
        (
            stopped(E2eeStopped::Forked),
            vec!["e2ee-way-start-over", "e2ee-way-use-devices"],
        ),
        (stopped(E2eeStopped::Removed), vec![]),
        (
            unavailable(U::KeysUnreadable, &[], true),
            vec!["e2ee-way-retry"],
        ),
        (
            unavailable(U::KeysUnreadable, &[deletes], true),
            vec!["e2ee-way-retry", "e2ee-way-set-up"],
        ),
        (
            unavailable(U::StateDamaged, &[keeps], false),
            vec!["e2ee-way-set-up"],
        ),
        (unavailable(U::TooNew, &[], false), vec![]),
        (listed(), vec![]),
    ] {
        show(&page, cx, view.clone());
        assert_eq!(drawn_ways(&page, cx), drawn, "{:?}", view.phase);
        assert_eq!(page.has(cx, "e2ee-state"), view.line.is_some());
    }
}

#[gpui_kit::test]
fn try_again_and_that_was_me_are_sent_once(cx: &mut TestAppContext) {
    let page = open(cx, unavailable(E2eeUnavailable::OtherRun, &[], true));
    page.click(cx, "e2ee-way-retry");
    assert_eq!(page.events(), [Said::E2ee(E2eeUiEvent::Retry)]);
    page.clear();

    show(&page, cx, stopped(E2eeStopped::StartedOver));
    page.click(cx, "e2ee-way-that-was-me");
    page.click(cx, "e2ee-way-that-was-me");
    let (seq, tap) = one_tap(&page);
    assert_eq!(tap, E2eeTap::ThatWasMe);
    // It shows that it runs.
    assert!(page.has(cx, "button-spinner"));
    answer(&page, cx, seq, E2eeAnswer::Stale);
    assert_eq!(asks(&page), [said(words::CHANGED, true)]);
}

#[gpui_kit::test]
fn a_question_takes_no_press_at_first_and_then_one(cx: &mut TestAppContext) {
    let page = open(cx, asking(Some(question())));
    page.click(cx, "e2ee-question-yes");
    page.click(cx, "e2ee-question-no");
    assert!(taps(&page).is_empty());
    settle(cx);
    page.click(cx, "e2ee-question-older");
    page.click(cx, "e2ee-question-yes");
    page.click(cx, "e2ee-question-yes");
    page.click(cx, "e2ee-question-no");
    let (seq, tap) = one_tap(&page);
    assert_eq!(
        tap,
        E2eeTap::Yes {
            device: "d-new".into(),
            revision: 1,
            older: false
        }
    );
    // The question itself says how it went.
    answer(&page, cx, seq, E2eeAnswer::Failed);
    assert!(asks(&page).is_empty());

    // Another button set, another wait; the switch stays as it was left for this device.
    let mut next = question();
    next.revision = 2;
    show(&page, cx, asking(Some(next.clone())));
    page.click(cx, "e2ee-question-no");
    assert!(taps(&page).is_empty());
    settle(cx);
    page.click(cx, "e2ee-question-yes");
    let (seq, tap) = one_tap(&page);
    assert!(matches!(tap, E2eeTap::Yes { older: false, .. }));
    answer(&page, cx, seq, E2eeAnswer::Stale);
    page.clear();

    // Another device starts with the switch on.
    next.device = "d-other".into();
    next.revision = 3;
    show(&page, cx, asking(Some(next)));
    settle(cx);
    page.click(cx, "e2ee-question-no");
    assert_eq!(
        one_tap(&page).1,
        E2eeTap::No {
            device: "d-other".into()
        }
    );
}

#[gpui_kit::test]
fn a_question_with_a_tap_under_way_takes_no_other(cx: &mut TestAppContext) {
    let mut busy = question();
    busy.busy = Some(E2eeBusy::Yes);
    let page = open(cx, asking(Some(busy)));
    settle(cx);
    page.click(cx, "e2ee-question-yes");
    page.click(cx, "e2ee-question-no");
    page.click(cx, "e2ee-question-older");
    assert!(taps(&page).is_empty());
}

#[gpui_kit::test]
fn escape_and_done_close_the_question_and_it_goes_with_the_view(cx: &mut TestAppContext) {
    let page = open(cx, asking(Some(question())));
    let close = E2eeTap::Close {
        device: "d-new".into(),
        revision: 1,
    };
    // The focus is on no button: Enter answers nothing.
    settle(cx);
    page.with(cx, |_, window, cx| window.press("enter", cx));
    page.with(cx, |_, window, cx| window.press("space", cx));
    assert!(taps(&page).is_empty());
    page.with(cx, |_, window, cx| window.press("escape", cx));
    assert_eq!(one_tap(&page).1, close);

    let mut done = question();
    (done.yes, done.no, done.done) = (None, None, Some(words::DONE.into()));
    done.step = E2eeStep::SignedOut;
    show(&page, cx, asking(Some(done)));
    settle(cx);
    page.click(cx, "e2ee-question-done");
    assert_eq!(one_tap(&page).1, close);
    show(&page, cx, asking(None));
    assert!(!page.has(cx, "dialog-panel"));
}

#[gpui_kit::test]
fn a_waiting_row_offers_answer(cx: &mut TestAppContext) {
    let page = open(cx, asking(None));
    page.click(cx, "e2ee-answer-d-new");
    page.click(cx, "e2ee-answer-d-new");
    let (seq, tap) = one_tap(&page);
    assert_eq!(
        tap,
        E2eeTap::Ask {
            device: "d-new".into()
        }
    );
    answer(&page, cx, seq, E2eeAnswer::Failed);
    assert_eq!(asks(&page), [said(words::FAILED, true)]);
}

#[gpui_kit::test]
fn a_row_sends_older_messages_once_and_not_while_sending(cx: &mut TestAppContext) {
    let page = open(cx, listed());
    page.click(cx, "e2ee-older-d-phone");
    page.click(cx, "e2ee-older-d-phone");
    let (seq, tap) = one_tap(&page);
    assert_eq!(
        tap,
        E2eeTap::SendOlder {
            device: "d-phone".into()
        }
    );
    answer(&page, cx, seq, E2eeAnswer::Taken);
    assert!(asks(&page).is_empty());
    assert!(!page.has(cx, "e2ee-sending-d-phone"));
    show(&page, cx, ten());
    // The words stay in the row, and the button keeps its name.
    assert!(page.has(cx, "e2ee-sending-d-phone"));
    let (name, off) = page.with(cx, |_, window, _| {
        let button = window.find("e2ee-older-d-phone");
        (button.label().map(str::to_owned), button.disabled())
    });
    assert!(name.is_some_and(|name| name.starts_with(words::SEND_OLDER)));
    assert_ne!(off, Some(true), "still reachable");
    page.click(cx, "e2ee-older-d-phone");
    assert!(taps(&page).is_empty());
}

#[gpui_kit::test]
fn signing_out_a_listed_device_says_how_each_answer_went(cx: &mut TestAppContext) {
    use E2eeAnswer as A;
    let page = open(cx, listed());
    let sign_out = Said::E2ee(E2eeUiEvent::SignOutSession {
        session_id: "s-phone".into(),
        name: "Semaphore for Android".into(),
    });
    let changed = Said::E2ee(E2eeUiEvent::SessionsChanged);
    let listed_still = said(
        &words::signed_out_still_listed("Semaphore for Android"),
        true,
    );
    for (how, then) in [
        (A::Taken, vec![changed.clone()]),
        (A::SessionOnly, vec![listed_still, changed.clone()]),
        (A::Underway, vec![said(words::STILL_TRYING, true)]),
        (A::StillMoving, vec![said(words::OLDER_MOVING, true)]),
        (A::Doubt, vec![sign_out.clone()]),
        (A::Failed, vec![sign_out.clone()]),
        (A::Full, vec![sign_out.clone()]),
        (A::Stale, vec![sign_out.clone()]),
    ] {
        page.click(cx, "session-revoke-s-phone");
        // While it runs there is no button to press again.
        assert!(!page.has(cx, "session-revoke-s-phone"));
        let (seq, tap) = one_tap(&page);
        assert_eq!(
            tap,
            E2eeTap::No {
                device: "d-phone".into()
            }
        );
        page.clear();
        answer(&page, cx, seq, how);
        assert_eq!(asks(&page), then, "{how:?}");
    }
}

#[gpui_kit::test]
fn removing_a_signed_out_device_says_how_each_answer_went(cx: &mut TestAppContext) {
    use E2eeAnswer as A;
    let page = open(cx, listed());
    for (how, then) in [
        (A::Taken, said(words::REMOVED_DEVICE, false)),
        (A::SessionOnly, said(words::FAILED, true)),
        (A::Stale, said(words::CHANGED, true)),
        (A::Doubt, said(words::DOUBT, true)),
        (A::Failed, said(words::FAILED, true)),
        (A::Underway, said(words::STILL_TRYING, true)),
        (A::StillMoving, said(words::SOME_NOT_SENT, true)),
    ] {
        page.click(cx, "e2ee-remove-d-old");
        let (seq, _) = one_tap(&page);
        answer(&page, cx, seq, how);
        assert_eq!(asks(&page), [then], "{how:?}");
    }
}

#[gpui_kit::test]
fn signing_out_the_others_takes_them_off_the_list_first(cx: &mut TestAppContext) {
    let page = open(cx, listed());
    let revoke = |still_listed| Said::E2ee(E2eeUiEvent::RevokeOthers { still_listed });
    // Nothing is said here: no session is signed out yet.
    for (how, then) in [
        (E2eeAnswer::Taken, vec![revoke(false)]),
        (E2eeAnswer::Failed, vec![revoke(true)]),
    ] {
        page.click(cx, "sessions-revoke-others");
        page.click(cx, "sessions-confirm-revoke");
        let (seq, tap) = one_tap(&page);
        assert_eq!(
            tap,
            E2eeTap::NoToEach {
                devices: vec!["d-phone".into(), "d-old".into()]
            }
        );
        // While their entries go, one after another, the button is busy and asks nothing again.
        page.click(cx, "sessions-revoke-others");
        assert!(!page.has(cx, "sessions-confirm-revoke"));
        answer(&page, cx, seq, how);
        assert_eq!(asks(&page), then);
    }
}

#[gpui_kit::test]
fn the_older_line_that_is_back_can_be_closed(cx: &mut TestAppContext) {
    let mut view = listed();
    view.older = Some(E2eeOlder::Back { some_missing: true });
    let page = open(cx, view);
    page.click(cx, "e2ee-older-dismiss");
    assert_eq!(one_tap(&page).1, E2eeTap::OlderSeen);
    for older in [E2eeOlder::ComingBack, E2eeOlder::Moving] {
        let mut view = listed();
        view.older = Some(older);
        show(&page, cx, view);
        assert!(page.has(cx, "e2ee-older"));
        assert!(!page.has(cx, "e2ee-older-dismiss"), "{older:?}");
    }
}

fn recovering(cx: &mut TestAppContext) -> Page {
    let ways = [E2eeWayOut::UseRecoveryKey, E2eeWayOut::StartOver];
    let page = open(cx, waiting(&ways));
    page.click(cx, "e2ee-way-recovery");
    page
}

fn submit_key(page: &Page, cx: &mut TestAppContext) -> (u64, E2eeTap) {
    type_in(page, cx, "e2ee-key", &a_key());
    page.click(cx, "e2ee-key-submit");
    one_tap(page)
}

#[gpui_kit::test]
fn a_typo_stays_in_the_field_and_a_key_is_wiped_once_the_tap_has_it(cx: &mut TestAppContext) {
    let page = recovering(cx);
    type_in(&page, cx, "e2ee-key", "not a key");
    page.click(cx, "e2ee-key-submit");
    assert!(taps(&page).is_empty());
    assert!(page.has(cx, "e2ee-line"));

    // Opened anew, so that the field is empty.
    page.click(cx, "e2ee-cancel");
    page.click(cx, "e2ee-way-recovery");
    assert!(!page.has(cx, "e2ee-line"));
    type_in(&page, cx, "e2ee-key", &a_key());
    // Enter in the field sends it, and a second press finds it under way.
    page.with(cx, |_, window, cx| window.press("enter", cx));
    page.click(cx, "e2ee-key-submit");
    let (seq, tap) = one_tap(&page);
    let E2eeTap::Recover { typed, remove } = &tap else {
        panic!("{tap:?}");
    };
    assert_eq!((typed.0.as_str(), remove), (a_key().as_str(), &None));
    assert!(!format!("{tap:?}").contains(a_key().split('-').next().unwrap()));
    answer(&page, cx, seq, E2eeAnswer::Replaced);
    assert!(page.has(cx, "e2ee-line"));
    // The field is empty: nothing to send again.
    page.click(cx, "e2ee-key-submit");
    assert!(taps(&page).is_empty());
}

#[gpui_kit::test]
fn each_answer_to_a_recovery_key(cx: &mut TestAppContext) {
    use E2eeAnswer as A;
    let page = recovering(cx);
    for how in [
        A::Typo,
        A::Replaced,
        A::Doubt,
        A::Failed,
        A::Underway,
        A::Stale,
    ] {
        let (seq, _) = submit_key(&page, cx);
        answer(&page, cx, seq, how);
        assert!(page.has(cx, "e2ee-key"), "{how:?}");
        assert!(page.has(cx, "e2ee-line"), "{how:?}");
    }
    let (seq, _) = submit_key(&page, cx);
    answer(&page, cx, seq, A::Taken);
    assert!(!page.has(cx, "dialog-panel"));
    assert!(asks(&page).is_empty());
}

#[gpui_kit::test]
fn a_full_list_asks_which_device_to_remove(cx: &mut TestAppContext) {
    let page = recovering(cx);
    let (seq, _) = submit_key(&page, cx);
    answer(&page, cx, seq, E2eeAnswer::Full);
    // Nothing is chosen for the person.
    page.click(cx, "e2ee-choose-remove");
    assert!(taps(&page).is_empty());
    page.with(cx, |_, window, cx| {
        window.click(ElementId::named_usize("e2ee-choose-radio", 0), cx);
    });
    page.click(cx, "e2ee-choose-remove");
    let (seq, tap) = one_tap(&page);
    let E2eeTap::Recover { typed, remove } = tap else {
        panic!("not a recovery");
    };
    assert_eq!(typed.0.as_str(), a_key());
    assert_eq!(remove.as_deref(), Some("d-phone"));
    // The entry is gone meanwhile: the key is typed again.
    answer(&page, cx, seq, E2eeAnswer::Stale);
    assert!(page.has(cx, "e2ee-key"));
    assert!(page.has(cx, "e2ee-line"));
}

#[gpui_kit::test]
fn closing_while_a_key_is_under_way_says_the_outcome_aside(cx: &mut TestAppContext) {
    let page = recovering(cx);
    let (seq, _) = submit_key(&page, cx);
    page.with(cx, |_, window, cx| window.press("escape", cx));
    assert!(!page.has(cx, "dialog-panel"));
    answer(&page, cx, seq, E2eeAnswer::Failed);
    assert!(!page.has(cx, "dialog-panel"));
    assert_eq!(asks(&page), [said(words::FAILED, true)]);
}

#[gpui_kit::test]
fn a_dialog_goes_when_its_way_out_does(cx: &mut TestAppContext) {
    let page = recovering(cx);
    // Another device said yes meanwhile.
    show(&page, cx, listed());
    assert!(!page.has(cx, "dialog-panel"));

    show(&page, cx, waiting(&[E2eeWayOut::StartOver]));
    page.click(cx, "e2ee-way-start-over");
    show(&page, cx, E2eeView::default());
    assert!(!page.has(cx, "dialog-panel"));
    assert_eq!(screens(&page, cx, |s, _, _| s.dialog_rank()), 0);
}

fn start_over(cx: &mut TestAppContext, view: E2eeView) -> (Page, u64) {
    let page = open(cx, view);
    page.click(cx, "e2ee-way-start-over");
    let (seq, tap) = one_tap(&page);
    assert_eq!(tap, E2eeTap::StartOver { password: None });
    (page, seq)
}

const WARN: E2eeAnswer = E2eeAnswer::NeedsProof { warn: true };

#[gpui_kit::test]
fn start_over_asks_for_the_password_and_says_what_went_wrong(cx: &mut TestAppContext) {
    let (page, seq) = start_over(cx, waiting(&[E2eeWayOut::StartOver]));
    assert!(page.has(cx, "e2ee-checking"));
    answer(&page, cx, seq, WARN);
    assert!(page.has(cx, "e2ee-warning"));
    // No password, nothing sent.
    page.click(cx, "e2ee-start-over");
    assert!(taps(&page).is_empty());
    for how in [
        E2eeAnswer::WrongPassword,
        E2eeAnswer::ClockWrong,
        E2eeAnswer::Failed,
        E2eeAnswer::Underway,
    ] {
        type_in(&page, cx, "e2ee-password", "hunter2");
        // Enter does not start over: nothing destructive is a default.
        page.with(cx, |_, window, cx| window.press("enter", cx));
        assert!(taps(&page).is_empty());
        page.click(cx, "e2ee-start-over");
        page.click(cx, "e2ee-start-over");
        let (seq, tap) = one_tap(&page);
        assert!(!format!("{tap:?}").contains("hunter2"));
        // Sent: it can't be taken back.
        page.with(cx, |_, window, cx| window.press("escape", cx));
        page.click(cx, "e2ee-cancel");
        assert!(page.has(cx, "e2ee-password"));
        answer(&page, cx, seq, how);
        assert!(page.has(cx, "e2ee-line"), "{how:?}");
    }
    type_in(&page, cx, "e2ee-password", "hunter2");
    page.click(cx, "e2ee-start-over");
    let (seq, _) = one_tap(&page);
    answer(&page, cx, seq, E2eeAnswer::Taken);
    assert!(!page.has(cx, "dialog-panel"));
}

#[gpui_kit::test]
fn start_over_in_a_browser_and_without_a_warning(cx: &mut TestAppContext) {
    let (page, seq) = start_over(cx, waiting(&[E2eeWayOut::StartOver]));
    answer(&page, cx, seq, E2eeAnswer::StartOverInBrowser);
    assert!(!page.has(cx, "e2ee-password"));
    page.click(cx, "e2ee-done");
    assert!(!page.has(cx, "dialog-panel"));

    page.click(cx, "e2ee-way-start-over");
    let (seq, _) = one_tap(&page);
    answer(&page, cx, seq, E2eeAnswer::NeedsProof { warn: false });
    assert!(page.has(cx, "e2ee-password"));
    assert!(!page.has(cx, "e2ee-warning"));
}

#[gpui_kit::test]
fn a_start_over_closed_while_asking_stays_closed(cx: &mut TestAppContext) {
    let (page, seq) = start_over(cx, waiting(&[E2eeWayOut::StartOver]));
    page.click(cx, "e2ee-cancel");
    answer(&page, cx, seq, WARN);
    assert!(!page.has(cx, "dialog-panel"));
    assert!(asks(&page).is_empty());
}

#[gpui_kit::test]
fn set_up_again_asks_first_and_cancel_is_first(cx: &mut TestAppContext) {
    for deletes_keys in [false, true] {
        let way = E2eeWayOut::SetUpAgain { deletes_keys };
        let view = unavailable(E2eeUnavailable::KeysMissing, &[way], false);
        let page = open(cx, view);
        page.click(cx, "e2ee-way-set-up");
        assert!(taps(&page).is_empty());
        assert_eq!(page.has(cx, "e2ee-warning"), deletes_keys);
        // The first focus is on Cancel.
        page.with(cx, |_, window, cx| window.press("enter", cx));
        assert!(!page.has(cx, "dialog-panel"));
        assert!(taps(&page).is_empty());

        page.click(cx, "e2ee-way-set-up");
        page.click(cx, "e2ee-set-up");
        page.click(cx, "e2ee-set-up");
        let (seq, tap) = one_tap(&page);
        assert_eq!(tap, E2eeTap::SetUpAgain);
        answer(&page, cx, seq, E2eeAnswer::Failed);
        assert!(page.has(cx, "e2ee-line"));
        page.click(cx, "e2ee-set-up");
        let (seq, _) = one_tap(&page);
        answer(&page, cx, seq, E2eeAnswer::Taken);
        assert!(!page.has(cx, "dialog-panel"));
    }
}

fn forked_with(doubt: &str, more: &str) -> E2eeView {
    let mut view = stopped(E2eeStopped::Forked);
    view.doubt = Some(doubt.into());
    view.devices.push(device(more, "Another", None));
    view
}

fn use_devices(doubt: &str) -> E2eeTap {
    E2eeTap::UseServerDevices {
        doubt: doubt.into(),
    }
}

fn devices_dialog(cx: &mut TestAppContext) -> Page {
    let page = open(cx, stopped(E2eeStopped::Forked));
    page.click(cx, "e2ee-way-use-devices");
    page
}

#[gpui_kit::test]
fn the_servers_devices_are_shown_first_and_the_doubt_goes_back_as_shown(cx: &mut TestAppContext) {
    let page = devices_dialog(cx);
    assert!(taps(&page).is_empty());
    assert!(page.has(cx, "e2ee-listed-d-here"));
    assert!(page.has(cx, "e2ee-listed-d-phone"));
    settle(cx);
    page.click(cx, "e2ee-use-devices");
    page.click(cx, "e2ee-use-devices");
    let (seq, tap) = one_tap(&page);
    assert_eq!(tap, use_devices("shown"));

    // Core finds the list changed: it draws the new one, then answers.
    show(&page, cx, forked_with("new", "d-more"));
    answer(&page, cx, seq, E2eeAnswer::Stale);
    assert!(page.has(cx, "e2ee-listed-d-more"));
    assert!(page.has(cx, "e2ee-line"));
    settle(cx);
    page.click(cx, "e2ee-use-devices");
    let (seq, tap) = one_tap(&page);
    assert_eq!(tap, use_devices("new"));
    answer(&page, cx, seq, E2eeAnswer::Taken);
    assert!(!page.has(cx, "dialog-panel"));
}

#[gpui_kit::test]
fn a_list_that_changes_under_the_dialog_is_taken_only_once_it_has_stood(cx: &mut TestAppContext) {
    let page = devices_dialog(cx);
    settle(cx);
    // A device is added while the dialog is open: a click already on its way takes nothing.
    show(&page, cx, forked_with("new", "d-more"));
    assert!(page.has(cx, "e2ee-listed-d-more"));
    page.click(cx, "e2ee-use-devices");
    assert!(taps(&page).is_empty());
    settle(cx);
    // Neither does a press that began on the list before.
    down(&page, cx, "e2ee-use-devices");
    show(&page, cx, forked_with("newer", "d-most"));
    settle(cx);
    up(&page, cx, "e2ee-use-devices");
    assert!(taps(&page).is_empty());
    page.click(cx, "e2ee-use-devices");
    assert_eq!(one_tap(&page).1, use_devices("newer"));
}

#[gpui_kit::test]
fn the_dialog_names_the_server_and_leaving_it_drops_what_was_typed(cx: &mut TestAppContext) {
    let page = recovering(cx);
    type_in(&page, cx, "e2ee-key", &a_key());
    screens(&page, cx, |screens, _, cx| {
        screens.set_server(Some("Beta".into()), cx);
        screens.close_dialogs(cx);
    });
    assert!(!page.has(cx, "dialog-panel"));
    page.click(cx, "e2ee-way-recovery");
    page.click(cx, "e2ee-key-submit");
    assert!(taps(&page).is_empty());
}

fn send(page: &Page, cx: &mut TestAppContext, event: PlatformInput) {
    page.with(cx, |_, window, cx| {
        window.dispatch_event(event, cx);
    });
}

/// The left button goes down on the element with this id.
fn down(page: &Page, cx: &mut TestAppContext, id: &'static str) {
    let position = page.with(cx, |_, window, _| window.find(id).bounds().center());
    send(
        page,
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
    );
}

fn up(page: &Page, cx: &mut TestAppContext, id: &'static str) {
    let position = page.with(cx, |_, window, _| window.find(id).bounds().center());
    send(
        page,
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    );
}

fn key_down(page: &Page, cx: &mut TestAppContext, key: &'static str, held: bool) {
    let keystroke = Keystroke::parse(key).expect("a key");
    send(
        page,
        cx,
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke,
            is_held: held,
            prefer_character_input: false,
        }),
    );
}

fn key_up(page: &Page, cx: &mut TestAppContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).expect("a key");
    send(page, cx, PlatformInput::KeyUp(KeyUpEvent { keystroke }));
}

fn focused(page: &Page, cx: &mut TestAppContext, id: &'static str) -> bool {
    page.with(cx, |_, window, _| window.find(id).focused() == Some(true))
}

/// Tabs to the question's yes.
fn focus_yes(page: &Page, cx: &mut TestAppContext) {
    for _ in 0..6 {
        if focused(page, cx, "e2ee-question-yes") {
            return;
        }
        page.with(cx, |_, window, cx| window.press("tab", cx));
    }
    panic!("the yes never had the focus");
}

#[gpui_kit::test]
fn a_question_under_an_own_dialog_takes_no_press_as_it_is_uncovered(cx: &mut TestAppContext) {
    let mut view = asking(Some(question()));
    view.ways_out = vec![E2eeWayOut::SetUpAgain {
        deletes_keys: false,
    }];
    let page = open(cx, asking(None));
    show(&page, cx, view.clone());
    screens(&page, cx, |screens, window, cx| {
        screens.open(
            E2eeWayOut::SetUpAgain {
                deletes_keys: false,
            },
            window,
            cx,
        )
    });
    // It waits under the dialog far longer than the guard.
    settle(cx);
    page.click(cx, "e2ee-cancel");
    page.click(cx, "e2ee-question-yes");
    page.click(cx, "e2ee-question-no");
    assert!(taps(&page).is_empty());
    settle(cx);
    page.click(cx, "e2ee-question-yes");
    assert!(matches!(one_tap(&page).1, E2eeTap::Yes { .. }));
}

#[gpui_kit::test]
fn a_press_counts_by_when_it_began(cx: &mut TestAppContext) {
    let page = open(cx, asking(Some(question())));
    // Down before the question has stood, up after.
    down(&page, cx, "e2ee-question-yes");
    settle(cx);
    up(&page, cx, "e2ee-question-yes");
    assert!(taps(&page).is_empty());
    down(&page, cx, "e2ee-question-older");
    up(&page, cx, "e2ee-question-older");
    down(&page, cx, "e2ee-question-yes");
    up(&page, cx, "e2ee-question-yes");
    assert!(matches!(
        one_tap(&page).1,
        E2eeTap::Yes { older: false, .. }
    ));
}

#[gpui_kit::test]
fn escape_closes_a_question_only_once_it_has_stood(cx: &mut TestAppContext) {
    let page = open(cx, asking(Some(question())));
    page.with(cx, |_, window, cx| window.press("escape", cx));
    assert!(taps(&page).is_empty());
    settle(cx);
    page.with(cx, |_, window, cx| window.press("escape", cx));
    assert!(matches!(one_tap(&page).1, E2eeTap::Close { .. }));
}

#[gpui_kit::test]
fn a_key_counts_by_when_it_went_down(cx: &mut TestAppContext) {
    let page = open(cx, asking(Some(question())));
    focus_yes(&page, cx);
    for key in ["enter", "space"] {
        show(&page, cx, asking(None));
        show(&page, cx, asking(Some(question())));
        focus_yes(&page, cx);
        key_down(&page, cx, key, false);
        settle(cx);
        // A key held repeats, which begins nothing.
        key_down(&page, cx, key, true);
        key_up(&page, cx, key);
        assert!(taps(&page).is_empty(), "{key}");
    }
    // Held since before the focus came here: the repeats count for nothing.
    key_down(&page, cx, "enter", true);
    key_up(&page, cx, "enter");
    assert!(taps(&page).is_empty());
    key_down(&page, cx, "enter", false);
    key_up(&page, cx, "enter");
    assert!(matches!(one_tap(&page).1, E2eeTap::Yes { .. }));
}

#[gpui_kit::test]
fn the_next_devices_question_starts_with_no_button_focused(cx: &mut TestAppContext) {
    let page = open(cx, asking(Some(question())));
    settle(cx);
    focus_yes(&page, cx);
    page.with(cx, |_, window, cx| window.press("enter", cx));
    let (seq, _) = one_tap(&page);
    // The device is listed and the next question opens in one update, then the answer comes.
    let mut next = question();
    (next.device, next.revision) = ("d-other".into(), 2);
    show(&page, cx, asking(Some(next)));
    answer(&page, cx, seq, E2eeAnswer::Taken);
    settle(cx);
    assert!(!focused(&page, cx, "e2ee-question-yes"));
    page.with(cx, |_, window, cx| window.press("enter", cx));
    page.with(cx, |_, window, cx| window.press("space", cx));
    assert!(taps(&page).is_empty());
}

#[gpui_kit::test]
fn a_second_question_takes_no_press_while_the_first_is_answered(cx: &mut TestAppContext) {
    let page = open(cx, asking(Some(question())));
    settle(cx);
    page.click(cx, "e2ee-question-yes");
    let (seq, _) = one_tap(&page);
    let mut next = question();
    (next.device, next.revision) = ("d-other".into(), 2);
    show(&page, cx, asking(Some(next)));
    settle(cx);
    let disabled = page.with(cx, |_, window, _| {
        ["e2ee-question-yes", "e2ee-question-no"].map(|id| window.find(id).disabled() == Some(true))
    });
    // They only wait, so they stay where Tab finds them.
    assert_eq!(disabled, [false, false]);
    page.click(cx, "e2ee-question-yes");
    page.click(cx, "e2ee-question-no");
    assert!(taps(&page).is_empty());
    answer(&page, cx, seq, E2eeAnswer::Taken);
    page.click(cx, "e2ee-question-yes");
    assert_eq!(taps(&page).len(), 1);
}

#[gpui_kit::test]
fn a_start_over_takes_only_its_own_answer_while_it_checks(cx: &mut TestAppContext) {
    for how in [E2eeAnswer::Replaced, E2eeAnswer::Full, E2eeAnswer::Taken] {
        let page = recovering(cx);
        let (key, _) = submit_key(&page, cx);
        page.click(cx, "e2ee-cancel");
        page.click(cx, "e2ee-way-start-over");
        let (start, _) = one_tap(&page);
        // Core runs taps in order: the key's answer comes first.
        answer(&page, cx, key, how);
        assert!(page.has(cx, "e2ee-checking"), "{how:?}");
        assert!(!page.has(cx, "e2ee-choose"), "{how:?}");
        assert!(!page.has(cx, "e2ee-key"), "{how:?}");
        answer(&page, cx, start, WARN);
        assert!(page.has(cx, "e2ee-password"), "{how:?}");
    }
}

#[gpui_kit::test]
fn a_full_list_marks_and_keeps_the_entry_older_messages_are_on(cx: &mut TestAppContext) {
    let mut view = waiting(&[E2eeWayOut::UseRecoveryKey, E2eeWayOut::StartOver]);
    view.devices
        .push(device("d-old", "Firefox on macOS", Some("s-laptop")));
    view.devices[0].note = Some(words::OLDER_MOVE_WAITS.into());
    assert!(!view.devices[0].this_device);
    let mut unsent = view.devices[1].clone();
    unsent.note = Some(words::SOME_NOT_SENT.into());
    view.devices[1] = unsent;
    let page = open(cx, view);
    page.click(cx, "e2ee-way-recovery");
    let (seq, _) = submit_key(&page, cx);
    answer(&page, cx, seq, E2eeAnswer::Full);
    let off = page.with(cx, |_, window, _| {
        [0, 1].map(|at| {
            let id = ElementId::named_usize("e2ee-choose-radio", at);
            window.find(id).disabled() == Some(true)
        })
    });
    // Only the one core would refuse to remove.
    assert_eq!(off, [true, false]);
    page.with(cx, |_, window, cx| {
        window.click(ElementId::named_usize("e2ee-choose-radio", 0), cx);
    });
    page.click(cx, "e2ee-choose-remove");
    assert!(taps(&page).is_empty());
}

#[gpui_kit::test]
fn a_yes_that_failed_is_said_unless_its_question_still_shows(cx: &mut TestAppContext) {
    let mut busy = question();
    busy.busy = Some(E2eeBusy::Yes);
    let mut other = question();
    (other.device, other.revision) = ("d-other".into(), 2);
    let pressed = |cx: &mut TestAppContext| {
        let page = open(cx, asking(Some(question())));
        settle(cx);
        page.click(cx, "e2ee-question-yes");
        let (seq, _) = one_tap(&page);
        show(&page, cx, asking(Some(busy.clone())));
        (page, seq)
    };
    // Closed while it runs: core answers first, then closes it.
    let (page, seq) = pressed(cx);
    page.with(cx, |_, window, cx| window.press("escape", cx));
    answer(&page, cx, seq, E2eeAnswer::Failed);
    assert_eq!(asks(&page), [said(words::FAILED, true)]);
    // Another device's question is open by the time it answers.
    let (page, seq) = pressed(cx);
    show(&page, cx, asking(Some(other.clone())));
    answer(&page, cx, seq, E2eeAnswer::Failed);
    assert_eq!(asks(&page), [said(words::FAILED, true)]);
    // Still there: it says so itself.
    let (page, seq) = pressed(cx);
    answer(&page, cx, seq, E2eeAnswer::Failed);
    assert!(asks(&page).is_empty());
}

#[gpui_kit::test]
fn closing_the_older_line_twice_says_nothing(cx: &mut TestAppContext) {
    let mut view = listed();
    view.older = Some(E2eeOlder::Back {
        some_missing: false,
    });
    let page = open(cx, view);
    page.click(cx, "e2ee-older-dismiss");
    page.click(cx, "e2ee-older-dismiss");
    let taps = taps(&page);
    assert_eq!(taps.len(), 2, "{taps:?}");
    show(&page, cx, listed());
    answer(&page, cx, taps[0].0, E2eeAnswer::Taken);
    answer(&page, cx, taps[1].0, E2eeAnswer::Stale);
    assert!(asks(&page).is_empty());
}

#[gpui_kit::test]
fn going_to_the_page_again_starts_at_its_top(cx: &mut TestAppContext) {
    let page = open(cx, ten());
    let offset = page.with(cx, |screen, _, cx| {
        let settings = screen.read(cx).page.clone();
        settings.update(cx, |settings, cx| {
            settings.rows.scroll().set_offset(point(px(0.), px(-200.)));
            settings.reopened(cx);
            settings.rows.scroll().offset()
        })
    });
    assert_eq!(offset, point(px(0.), px(0.)));
}

#[gpui_kit::test]
fn a_typed_key_goes_with_its_dialog(cx: &mut TestAppContext) {
    for gone in ["cancel", "switched", "way"] {
        let page = recovering(cx);
        let (seq, _) = submit_key(&page, cx);
        assert!(screens(&page, cx, |s, _, _| s.holds_typed()), "{gone}");
        match gone {
            "cancel" => page.click(cx, "e2ee-cancel"),
            "switched" => screens(&page, cx, |s, _, cx| s.close_dialogs(cx)),
            // Core ends the wait before it answers.
            _ => show(&page, cx, E2eeView::default()),
        }
        if gone != "way" {
            assert!(!screens(&page, cx, |s, _, _| s.holds_typed()), "{gone}");
        }
        answer(&page, cx, seq, E2eeAnswer::Full);
        assert!(!screens(&page, cx, |s, _, _| s.holds_typed()), "{gone}");
    }
}

#[gpui_kit::test]
fn the_picked_device_is_removed_only_while_it_still_can_be(cx: &mut TestAppContext) {
    let mut view = waiting(&[E2eeWayOut::UseRecoveryKey, E2eeWayOut::StartOver]);
    view.devices
        .push(device("d-old", "Firefox on macOS", Some("s-laptop")));
    let page = open(cx, view.clone());
    page.click(cx, "e2ee-way-recovery");
    let (seq, _) = submit_key(&page, cx);
    answer(&page, cx, seq, E2eeAnswer::Full);
    page.with(cx, |_, window, cx| {
        window.click(ElementId::named_usize("e2ee-choose-radio", 0), cx);
    });
    view.devices[0].note = Some(words::OLDER_MOVE_WAITS.into());
    show(&page, cx, view);
    let off = page.with(cx, |_, window, _| {
        window.find("e2ee-choose-remove").disabled()
    });
    assert_eq!(off, Some(true));
    page.click(cx, "e2ee-choose-remove");
    assert!(taps(&page).is_empty());
}

#[gpui_kit::test]
fn a_sent_start_over_and_a_removal_under_way_stay_reachable(cx: &mut TestAppContext) {
    let page = open(cx, waiting(&[E2eeWayOut::StartOver]));
    page.click(cx, "e2ee-way-start-over");
    let (seq, _) = one_tap(&page);
    answer(&page, cx, seq, WARN);
    type_in(&page, cx, "e2ee-password", "secret");
    page.click(cx, "e2ee-start-over");
    one_tap(&page);
    let off = |page: &Page, cx: &mut TestAppContext, id: &'static str| {
        page.with(cx, move |_, window, _| {
            window.find(id).disabled() == Some(true)
        })
    };
    assert!(!off(&page, cx, "e2ee-cancel"));
    page.click(cx, "e2ee-cancel");
    page.with(cx, |_, window, cx| window.press("escape", cx));
    cx.run_until_parked();
    assert!(page.has(cx, "e2ee-password"), "neither closes it");

    let mut view = listed();
    view.devices[2].removing = true;
    let page = open(cx, view);
    assert!(!off(&page, cx, "e2ee-remove-d-old"));
    page.click(cx, "e2ee-remove-d-old");
    assert!(taps(&page).is_empty());
}

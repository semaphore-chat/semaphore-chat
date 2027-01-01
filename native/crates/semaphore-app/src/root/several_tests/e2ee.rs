//! Encrypted chats with two servers: whose dialog shows, and what names its server.

use super::*;
use crate::root::e2ee::{notice_id, said_id};
use crate::root::server_root::{ServerEvent, ServerRoot};
use semaphore_core::model::{
    E2eeAnswer, E2eeNotice, E2eePhase, E2eeQuestion, E2eeSignOut, E2eeStep, E2eeView, E2eeWayOut,
};
use semaphore_ui::settings::{E2eeTap, E2eeUiEvent, PRESS_GUARD};
use std::cell::RefCell;
use std::rc::Rc;

fn root_of(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) -> Entity<ServerRoot> {
    rig.root.update(cx, |root, cx| {
        root.server_roots()
            .find(|server| server.read(cx).id == *id)
            .cloned()
            .expect("the server")
    })
}

fn give(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId, view: E2eeView) {
    let server = root_of(cx, rig, id);
    let name = rig.root.update(cx, |root, cx| root.server_name(id, cx));
    server.update(cx, |server, cx| {
        server.show_e2ee(view, Some(name), true, cx)
    });
    rig.root.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    frame(cx, rig);
}

fn drawn(cx: &mut TestAppContext, rig: &AppRig, id: &'static str) -> bool {
    frame(cx, rig);
    cx.update_window(rig.window, |_, window, _| window.try_find(id).is_some())
        .expect("window")
}

fn rank(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) -> u8 {
    let server = root_of(cx, rig, id);
    server.update(cx, |server, cx| {
        let e2ee = server.e2ee.as_ref();
        e2ee.map_or(0, |e2ee| e2ee.screens.read(cx).dialog_rank())
    })
}

fn toast(cx: &mut TestAppContext, rig: &AppRig, id: &str) -> Option<String> {
    cx.run_until_parked();
    let toasts = semaphore_ui::kit::Toasts::for_window(rig.window);
    cx.update(|cx| toasts.message_of(id, cx))
}

fn question() -> E2eeQuestion {
    E2eeQuestion {
        device: "d-new".into(),
        revision: 1,
        title: "New sign-in. Is this you?".into(),
        name: "A phone".into(),
        signed_in: None,
        phone: true,
        warning: None,
        older_label: None,
        older_hint: None,
        yes: Some("Yes".into()),
        no: Some("No".into()),
        done: None,
        note: None,
        error: None,
        busy: None,
        step: E2eeStep::Ask,
    }
}

fn asking() -> E2eeView {
    E2eeView {
        phase: E2eePhase::Listed,
        question: Some(question()),
        notices: vec![E2eeNotice {
            key: "k".into(),
            text: "A device was added.".into(),
            danger: true,
            action: Some("See my devices".into()),
        }],
        ..E2eeView::default()
    }
}

#[gpui_kit::test]
fn with_encryption_off_neither_server_has_anything_of_it(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    for id in [&a, &b] {
        assert_eq!(rank(cx, &rig, id), 0);
        let server = root_of(cx, &rig, id);
        server.update(cx, |server, cx| {
            if let Some(e2ee) = &server.e2ee {
                assert_eq!(*e2ee.screens.read(cx).view(), E2eeView::default());
            }
        });
    }
    assert!(!drawn(cx, &rig, "dialog-panel"));
}

#[gpui_kit::test]
fn a_waiting_servers_question_and_toast_name_it(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    give(cx, &rig, &b, asking());
    assert!(drawn(cx, &rig, "e2ee-question-who"));
    assert_eq!(
        toast(cx, &rig, &notice_id(&b, "k")).as_deref(),
        Some("Beta: A device was added.")
    );
    assert_eq!(rank(cx, &rig, &a), 0);
}

#[gpui_kit::test]
fn a_dialog_a_person_opened_closes_as_its_server_leaves_the_screen(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let view = E2eeView {
        phase: E2eePhase::Waiting,
        ways_out: vec![E2eeWayOut::SetUpAgain {
            deletes_keys: false,
        }],
        ..E2eeView::default()
    };
    give(cx, &rig, &a, view.clone());
    cx.update_window(rig.window, |_, _, cx| {
        rig.root
            .update(cx, |root, cx| root.open_settings(SettingsTab::Sessions, cx));
    })
    .expect("window");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !drawn(cx, &rig, "e2ee-way-set-up") {
        assert!(Instant::now() < deadline, "the button never showed");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.update_window(rig.window, |_, window, cx| {
        window.click("e2ee-way-set-up", cx)
    })
    .expect("window");
    cx.run_until_parked();
    assert_eq!(rank(cx, &rig, &a), 2);
    show(cx, &rig, &b);
    assert_eq!(rank(cx, &rig, &a), 0);
}

#[gpui_kit::test]
fn see_my_devices_goes_to_the_server_that_said_it(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    give(cx, &rig, &b, asking());
    let server = root_of(cx, &rig, &b);
    server.update(cx, |_, cx| cx.emit(ServerEvent::SeeDevices));
    cx.run_until_parked();
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_root.read(cx).id, b);
    });
    assert!(drawn(cx, &rig, "sessions-settings"));
}

/// The taps this server's screens send from now on.
fn taps_of(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) -> Rc<RefCell<Vec<E2eeTap>>> {
    let server = root_of(cx, rig, id);
    let screens = server.update(cx, |server, cx| server.e2ee_screens(cx));
    let taps = Rc::new(RefCell::new(Vec::new()));
    let log = taps.clone();
    cx.update(|cx| {
        cx.subscribe(&screens, move |_, event: &E2eeUiEvent, _| {
            if let E2eeUiEvent::Tap { tap, .. } = event {
                log.borrow_mut().push(tap.clone());
            }
        })
        .detach();
    });
    taps
}

fn settle(cx: &mut TestAppContext, rig: &AppRig) {
    // A frame first, which starts the guard of what it draws.
    frame(cx, rig);
    cx.executor()
        .advance_clock(PRESS_GUARD + Duration::from_millis(1));
    cx.run_until_parked();
    frame(cx, rig);
}

fn click(cx: &mut TestAppContext, rig: &AppRig, id: &'static str) {
    frame(cx, rig);
    cx.update_window(rig.window, |_, window, cx| window.click(id, cx))
        .expect("window");
    cx.run_until_parked();
}

fn done(device: &str) -> E2eeView {
    let mut q = question();
    (q.yes, q.no, q.done) = (None, None, Some("Done".into()));
    q.device = device.into();
    E2eeView {
        phase: E2eePhase::Listed,
        question: Some(q),
        ..E2eeView::default()
    }
}

#[gpui_kit::test]
fn the_other_servers_question_takes_no_second_click_of_a_double_click(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let from_b = taps_of(cx, &rig, &b);
    give(cx, &rig, &a, done("d-a"));
    give(cx, &rig, &b, done("d-b"));
    // It waits behind the first far longer than the guard.
    settle(cx, &rig);
    click(cx, &rig, "e2ee-question-done");
    give(cx, &rig, &a, E2eeView::default());
    assert!(drawn(cx, &rig, "e2ee-question-done"));
    click(cx, &rig, "e2ee-question-done");
    assert_eq!(*from_b.borrow(), []);
    settle(cx, &rig);
    click(cx, &rig, "e2ee-question-done");
    assert_eq!(from_b.borrow().len(), 1);
}

fn typed(cx: &mut TestAppContext, rig: &AppRig, words: &'static str) {
    frame(cx, rig);
    cx.update_window(rig.window, |_, window, cx| window.input(words, cx))
        .expect("window");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_question_waits_for_another_dialog_to_close(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, _) = two.ids.clone();
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.open_create_community(window, cx));
    })
    .expect("window");
    frame(cx, &rig);
    click(cx, &rig, "create-community-name");
    typed(cx, &rig, "ab");
    give(cx, &rig, &a, asking());
    frame(cx, &rig);
    assert!(!drawn(cx, &rig, "e2ee-question-who"));
    // Typing goes on where it was.
    typed(cx, &rig, "cd");
    let name = cx
        .update_window(rig.window, |_, window, _| {
            window
                .find("create-community-name")
                .value()
                .map(str::to_owned)
        })
        .expect("window");
    assert_eq!(name.as_deref(), Some("abcd"));
    // Escape is that dialog's, and the question follows it.
    cx.update_window(rig.window, |_, window, cx| window.press("escape", cx))
        .expect("window");
    cx.run_until_parked();
    frame(cx, &rig);
    assert!(!drawn(cx, &rig, "create-community-submit"));
    assert!(drawn(cx, &rig, "e2ee-question-who"));
    // It stays, its own layer holding it back from nothing.
    frame(cx, &rig);
    assert!(drawn(cx, &rig, "e2ee-question-who"));
}

#[gpui_kit::test]
fn each_thing_said_keeps_its_own_toast(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let server = root_of(cx, &rig, &b);
    let screens = server.update(cx, |server, cx| server.e2ee_screens(cx));
    frame(cx, &rig);
    let texts = ["Signed out of A phone.", "That did not work."];
    for text in texts {
        screens.update(cx, |_, cx| {
            cx.emit(E2eeUiEvent::Say {
                text: text.into(),
                danger: true,
            })
        });
        cx.run_until_parked();
    }
    for text in texts {
        let said = toast(cx, &rig, &said_id(&b, text));
        assert_eq!(said.as_deref(), Some(&*format!("Beta: {text}")));
    }
}

// Signing out and removing, where core has a say. The test answers for core.

fn answering_for_core(cx: &mut TestAppContext, rig: &AppRig) {
    rig.root
        .update(cx, |root, _| root.core_asked = Some(Vec::new()));
}

fn core_asked(cx: &mut TestAppContext, rig: &AppRig) -> Vec<E2eeSignOut> {
    rig.root
        .update(cx, |root, _| root.core_asked.replace(Vec::new()))
        .unwrap_or_default()
}

/// Core's answer to the tap last made of it.
fn core_says(cx: &mut TestAppContext, rig: &AppRig, choice: E2eeSignOut, answer: E2eeAnswer) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            let number = root.leaves;
            root.left(number, choice, answer, window, cx);
        })
    })
    .expect("window");
    cx.run_until_parked();
}

fn press_sign_out(cx: &mut TestAppContext, rig: &AppRig) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.sign_out_pressed(window, cx))
    })
    .expect("window");
    cx.run_until_parked();
    frame(cx, rig);
}

fn press_remove(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.open_remove_server(id, window, cx))
    })
    .expect("window");
    cx.run_until_parked();
    click(cx, rig, "remove-server-confirm");
}

fn signed_in(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) -> bool {
    let core = rig.root.update(cx, |root, cx| root.leaving_core(id, cx));
    core.is_some_and(|core| matches!(core.session(), SessionState::SignedIn { .. }))
}

fn kept_server(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) -> bool {
    rig.root.update(cx, |root, cx| {
        root.server_root_of(id, cx).is_some() && root.several.removing.is_none()
    })
}

fn listed() -> E2eeView {
    E2eeView {
        phase: E2eePhase::Listed,
        ..E2eeView::default()
    }
}

/// Server A is on screen with encrypted chats on, and the test answers for core.
fn encrypted(cx: &mut TestAppContext) -> (Two, AppRig) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    give(cx, &rig, &a, listed());
    give(cx, &rig, &b, listed());
    answering_for_core(cx, &rig);
    (two, rig)
}

#[gpui_kit::test]
fn with_encryption_off_signing_out_and_removing_ask_core_nothing(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    answering_for_core(cx, &rig);
    press_remove(cx, &rig, &b);
    assert_eq!(core_asked(cx, &rig), []);
    assert!(!drawn(cx, &rig, "dialog-panel"));
    until(cx, &rig, "removed", |root, cx| {
        root.server_root_of(&b, cx).is_none()
    });
    press_sign_out(cx, &rig);
    assert_eq!(core_asked(cx, &rig), []);
    assert!(!drawn(cx, &rig, "sign-out-running"));
    until(cx, &rig, "signed out", |root, _| root.shell.is_none());
    assert!(!signed_in(cx, &rig, &a));
}

#[gpui_kit::test]
fn a_sign_out_core_has_nothing_to_ask_about_is_one_press(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (a, b) = two.ids.clone();
    press_sign_out(cx, &rig);
    assert!(drawn(cx, &rig, "sign-out-running"));
    // Pressed again while it runs.
    press_sign_out(cx, &rig);
    assert_eq!(core_asked(cx, &rig), [E2eeSignOut::Ask]);
    assert!(signed_in(cx, &rig, &a), "not before core is done");
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::Taken);
    until(cx, &rig, "signed out", |root, _| root.shell.is_none());
    assert!(!signed_in(cx, &rig, &a));
    assert!(signed_in(cx, &rig, &b));
}

#[gpui_kit::test]
fn cancel_at_the_question_leaves_everything_as_it_was(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (a, _) = two.ids.clone();
    press_sign_out(cx, &rig);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::LastDevice);
    assert!(drawn(cx, &rig, "sign-out-delete"));
    assert_eq!(core_asked(cx, &rig), [E2eeSignOut::Ask]);
    // Enter, on the focus it opens with, is Cancel.
    cx.update_window(rig.window, |_, window, cx| window.press("enter", cx))
        .expect("window");
    cx.run_until_parked();
    assert!(!drawn(cx, &rig, "sign-out-delete"));
    assert_eq!(core_asked(cx, &rig), []);
    assert!(signed_in(cx, &rig, &a));
}

#[gpui_kit::test]
fn keeping_and_deleting_wait_for_core(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (a, _) = two.ids.clone();
    press_sign_out(cx, &rig);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::SendingHistory);
    core_asked(cx, &rig);
    // A press right as the question opens does nothing.
    click(cx, &rig, "sign-out-delete");
    assert_eq!(core_asked(cx, &rig), []);
    settle(cx, &rig);
    click(cx, &rig, "sign-out-delete");
    click(cx, &rig, "sign-out-delete");
    assert_eq!(core_asked(cx, &rig), [E2eeSignOut::Delete]);
    // It could not: nothing is signed out, and the choice is still there.
    core_says(cx, &rig, E2eeSignOut::Delete, E2eeAnswer::Failed);
    assert!(drawn(cx, &rig, "sign-out-line"));
    assert!(signed_in(cx, &rig, &a));
    click(cx, &rig, "sign-out-keep");
    assert_eq!(core_asked(cx, &rig), [E2eeSignOut::Keep]);
    core_says(cx, &rig, E2eeSignOut::Keep, E2eeAnswer::Taken);
    until(cx, &rig, "signed out", |root, _| root.shell.is_none());
}

#[gpui_kit::test]
fn a_sign_out_that_kept_the_keys_says_so(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (a, _) = two.ids.clone();
    press_sign_out(cx, &rig);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::KeptKeys);
    until(cx, &rig, "signed out", |root, _| root.shell.is_none());
    assert!(!signed_in(cx, &rig, &a));
    let said = format!("e2ee-keys-kept-{a:?}");
    assert_eq!(
        toast(cx, &rig, &said).as_deref(),
        Some("Alpha: This device keeps its encryption keys.")
    );
}

#[gpui_kit::test]
fn removing_a_server_asks_before_anything_of_it_goes(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (_, b) = two.ids.clone();
    // One that is not on screen.
    press_remove(cx, &rig, &b);
    assert_eq!(core_asked(cx, &rig), [E2eeSignOut::Ask]);
    assert!(kept_server(cx, &rig, &b));
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::LastDevice);
    assert!(drawn(cx, &rig, "sign-out-delete"));
    assert!(kept_server(cx, &rig, &b));
    settle(cx, &rig);
    click(cx, &rig, "sign-out-cancel");
    assert!(!drawn(cx, &rig, "sign-out-delete"));
    assert!(kept_server(cx, &rig, &b));
    assert!(signed_in(cx, &rig, &b));

    press_remove(cx, &rig, &b);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::LastDevice);
    settle(cx, &rig);
    click(cx, &rig, "sign-out-keep");
    core_says(cx, &rig, E2eeSignOut::Keep, E2eeAnswer::Taken);
    until(cx, &rig, "removed", |root, cx| {
        root.server_root_of(&b, cx).is_none() && root.several.removing.is_none()
    });
    assert!(!drawn(cx, &rig, "sign-out-running"));
    let said = format!("e2ee-keys-kept-{b:?}");
    let text = toast(cx, &rig, &said).expect("said");
    assert!(text.starts_with("Beta: This device keeps"), "{text}");
}

#[gpui_kit::test]
fn the_question_goes_with_a_session_the_server_ended(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (a, _) = two.ids.clone();
    press_sign_out(cx, &rig);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::LastDevice);
    let core = rig
        .root
        .update(cx, |root, cx| root.leaving_core(&a, cx))
        .expect("core");
    let (sender, done) = std::sync::mpsc::channel();
    crate::runtime::net_runtime().spawn(async move {
        core.sign_out().await.ok();
        sender.send(()).ok();
    });
    done.recv_timeout(Duration::from_secs(20)).expect("ended");
    until(cx, &rig, "the question goes", |root, _| {
        root.leaving.is_none()
    });
}

#[gpui_kit::test]
fn what_a_session_said_goes_with_it(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    // The same notice from two servers is two toasts.
    give(cx, &rig, &a, asking());
    give(cx, &rig, &b, asking());
    let server = root_of(cx, &rig, &a);
    server.update(cx, |server, cx| {
        server.say_e2ee("It did not work.", true, cx)
    });
    let (notice, said) = (notice_id(&a, "k"), said_id(&a, "It did not work."));
    assert!(toast(cx, &rig, &notice).is_some());
    assert!(toast(cx, &rig, &said).is_some());
    server.update(cx, |server, cx| server.end_session(cx));
    assert_eq!(toast(cx, &rig, &notice), None);
    assert_eq!(toast(cx, &rig, &said), None);
    assert!(toast(cx, &rig, &notice_id(&b, "k")).is_some());
}

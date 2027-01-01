//! Encrypted chats with two servers: whose dialog shows, and what names its server.

use super::*;
use crate::root::e2ee::said_id;
use crate::root::server_root::{ServerEvent, ServerRoot};
use semaphore_core::model::{E2eeNotice, E2eePhase, E2eeQuestion, E2eeStep, E2eeView, E2eeWayOut};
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
        toast(cx, &rig, "e2ee-k").as_deref(),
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

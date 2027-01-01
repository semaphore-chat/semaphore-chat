//! Encrypted chats with two servers: whose dialog shows, and what names its server.

use super::*;
use crate::root::server_root::{ServerEvent, ServerRoot};
use semaphore_core::model::{E2eeNotice, E2eePhase, E2eeQuestion, E2eeStep, E2eeView, E2eeWayOut};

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

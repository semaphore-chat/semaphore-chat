//! Encrypted chats with two servers: whose dialog shows, and what names its server.

use super::*;
use crate::conversation::reopen_tests::common;
use crate::root::e2ee::{notice_id, said_id};
use crate::root::server_root::{ServerEvent, ServerRoot};
use async_trait::async_trait;
use semaphore_core::backend::E2eeSession;
use semaphore_core::e2ee::store::{Account, E2eeAccountStore, E2eeStore, STATE_FOLDER, StoreError};
use semaphore_core::model::{
    E2eeAnswer, E2eeNotice, E2eePhase, E2eeQuestion, E2eeSignOut, E2eeStep, E2eeStopped, E2eeView,
    E2eeWayOut,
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
    end_session(cx, &rig, &two, &a);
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

/// One device's stores in memory, whose next secret delete can be made to fail.
#[derive(Clone, Default)]
struct Keys(Arc<Mutex<KeysDisk>>);

#[derive(Default)]
struct KeysDisk {
    file: Option<String>,
    secret: Option<String>,
    fail_deletes: u32,
}

impl Keys {
    fn disk(&self) -> MutexGuard<'_, KeysDisk> {
        self.0.lock().unwrap()
    }
}

#[async_trait]
impl E2eeStore for Keys {
    async fn open(&self, _: &Account) -> Result<Box<dyn E2eeAccountStore>, StoreError> {
        Ok(Box::new(self.clone()))
    }
    async fn read_file(&self, _: &Account) -> Result<Option<String>, StoreError> {
        Ok(self.disk().file.clone())
    }
    async fn read_secret(&self, _: &Account) -> Result<Option<String>, StoreError> {
        Ok(self.disk().secret.clone())
    }
}

#[async_trait]
impl E2eeAccountStore for Keys {
    async fn read_file(&self) -> Result<Option<String>, StoreError> {
        Ok(self.disk().file.clone())
    }
    async fn write_file(&self, text: String, _: Option<u64>) -> Result<(), StoreError> {
        self.disk().file = Some(text);
        Ok(())
    }
    async fn delete_file(&self, _: u64) -> Result<(), StoreError> {
        self.disk().file = None;
        Ok(())
    }
    async fn delete_damaged(&self, _: String) -> Result<(), StoreError> {
        self.disk().file = None;
        Ok(())
    }
    async fn read_secret(&self) -> Result<Option<String>, StoreError> {
        Ok(self.disk().secret.clone())
    }
    async fn write_secret(&self, text: String) -> Result<(), StoreError> {
        self.disk().secret = Some(text);
        Ok(())
    }
    async fn delete_secret(&self) -> Result<(), StoreError> {
        let mut disk = self.disk();
        if disk.fail_deletes > 0 {
            disk.fail_deletes -= 1;
            return Err(StoreError::Failed);
        }
        disk.secret = None;
        Ok(())
    }
}

/// Signing out is asked of a real core with its engine, the only device of its account.
fn engine_core(cx: &mut TestAppContext, rig: &AppRig, two: &Two) -> (Arc<Core>, Keys) {
    let phone = common::Rig::new();
    let server: Arc<common::e2ee::Server> = Arc::default();
    let session = "5e551011-0000-4000-8000-000000000001";
    *phone.backend.e2ee.server.lock().unwrap() = Some(server.clone());
    *phone.backend.e2ee.session.lock().unwrap() = Some(E2eeSession {
        address: common::e2ee::ADDRESS.into(),
        user: common::e2ee::USER.into(),
        session: session.into(),
        generation: 1,
    });
    server.rows.lock().unwrap().sessions.push(session.into());
    phone.backend.w3.answer(
        "sign_in_methods",
        serde_json::json!({ "hasPassword": true, "passwordSignIn": true, "provider": null }),
    );
    let phone = two.net.block_on(phone.signed_in());
    let keys = Keys::default();
    let (core, store) = (phone.core.clone(), Arc::new(keys.clone()));
    two.net.spawn(async move { core.drive_e2ee(store).await });
    let core = Arc::new(phone.core.clone());
    until(cx, rig, "its keys", |_, _| {
        core.e2ee().phase == E2eePhase::Listed
    });
    rig.root
        .update(cx, |root, _| root.core_for_leaving = Some(core.clone()));
    (core, keys)
}

#[gpui_kit::test]
fn deleting_the_keys_of_a_real_core_signs_out_only_once_they_are_gone(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, _) = two.ids.clone();
    let (_core, keys) = engine_core(cx, &rig, &two);
    press_sign_out(cx, &rig);
    until(cx, &rig, "the question", |root, cx| {
        (root.leaving.as_ref()).is_some_and(|leaving| leaving.dialog.read(cx).asking())
    });
    keys.disk().fail_deletes = 1;
    settle(cx, &rig);
    click(cx, &rig, "sign-out-delete");
    // The password storage refused: core has the choice stored and finishes it.
    until(cx, &rig, "deleting", |root, _| {
        root.leaving.as_ref().is_none_or(|l| l.waits_for_keys())
    });
    assert!(drawn(cx, &rig, "sign-out-deleting"));
    assert!(!drawn(cx, &rig, "sign-out-keep"));
    assert!(!drawn(cx, &rig, "sign-out-cancel"));
    assert!(signed_in(cx, &rig, &a) && rig.root.update(cx, |root, _| root.shell.is_some()));
    // The test's clock runs the next look.
    let deadline = Instant::now() + Duration::from_secs(20);
    while rig.root.update(cx, |root, _| root.shell.is_some()) {
        cx.executor().advance_clock(Duration::from_secs(3));
        cx.run_until_parked();
        frame(cx, &rig);
        assert!(Instant::now() < deadline, "never signed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(keys.disk().secret, None);
}

#[gpui_kit::test]
fn keeping_the_keys_of_a_real_core_leaves_them(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_core, keys) = engine_core(cx, &rig, &two);
    press_sign_out(cx, &rig);
    until(cx, &rig, "the question", |root, cx| {
        (root.leaving.as_ref()).is_some_and(|leaving| leaving.dialog.read(cx).asking())
    });
    settle(cx, &rig);
    click(cx, &rig, "sign-out-keep");
    until(cx, &rig, "signed out", |root, _| root.shell.is_none());
    assert!(keys.disk().secret.is_some());
}

/// Core says that the keys are going, its view first.
fn deleting(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId, choice: E2eeSignOut) {
    let removed = E2eeView {
        phase: E2eePhase::Stopped(E2eeStopped::Removed),
        ..E2eeView::default()
    };
    give(cx, rig, id, removed);
    core_says(cx, rig, choice, E2eeAnswer::Underway);
}

fn tick(cx: &mut TestAppContext, rig: &AppRig, seconds: u64) {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
    frame(cx, rig);
}

const NO_MORE: [&str; 3] = ["sign-out-cancel", "sign-out-keep", "sign-out-delete"];

#[gpui_kit::test]
fn a_deletion_under_way_is_waited_for_with_try_again(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (a, _) = two.ids.clone();
    press_sign_out(cx, &rig);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::LastDevice);
    settle(cx, &rig);
    click(cx, &rig, "sign-out-delete");
    core_asked(cx, &rig);
    deleting(cx, &rig, &a, E2eeSignOut::Delete);
    assert!(drawn(cx, &rig, "sign-out-deleting"));
    assert!(NO_MORE.into_iter().all(|id| !drawn(cx, &rig, id)));
    assert!(!drawn(cx, &rig, "sign-out-again"));
    tick(cx, &rig, 3);
    assert_eq!(core_asked(cx, &rig), [E2eeSignOut::Delete]);
    core_says(cx, &rig, E2eeSignOut::Delete, E2eeAnswer::Failed);
    assert!(!drawn(cx, &rig, "sign-out-line"));
    assert!(signed_in(cx, &rig, &a));
    tick(cx, &rig, 30);
    assert!(NO_MORE.into_iter().all(|id| !drawn(cx, &rig, id)));
    core_asked(cx, &rig);
    click(cx, &rig, "sign-out-again");
    assert_eq!(core_asked(cx, &rig), [E2eeSignOut::Delete]);
    core_says(cx, &rig, E2eeSignOut::Delete, E2eeAnswer::Taken);
    until(cx, &rig, "signed out", |root, _| root.shell.is_none());
}

#[gpui_kit::test]
fn a_removal_waits_for_the_keys_core_is_deleting_after_asking(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (_, b) = two.ids.clone();
    press_remove(cx, &rig, &b);
    core_asked(cx, &rig);
    deleting(cx, &rig, &b, E2eeSignOut::Ask);
    assert!(drawn(cx, &rig, "sign-out-deleting"));
    assert!(NO_MORE.into_iter().all(|id| !drawn(cx, &rig, id)));
    assert!(kept_server(cx, &rig, &b));
    tick(cx, &rig, 3);
    assert_eq!(core_asked(cx, &rig), [E2eeSignOut::Ask]);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::Taken);
    until(cx, &rig, "removed", |root, cx| {
        root.server_root_of(&b, cx).is_none() && root.several.removing.is_none()
    });
    assert_eq!(toast(cx, &rig, &format!("e2ee-keys-kept-{b:?}")), None);
}

/// Writes the state file this device would have for the server's account.
fn keys_here(cx: &mut TestAppContext, rig: &AppRig, two: &Two, id: &ServerId) {
    let (url, listed) = rig.root.update(cx, |root, cx| {
        let list = ServerList::load(&two.dir, None);
        let entry = list.servers.into_iter().find(|entry| entry.id == *id);
        (root.url_of(id, cx).expect("a url"), entry)
    });
    let user = listed.and_then(|entry| entry.account).expect("an account");
    let folder = two.dir.join(STATE_FOLDER);
    std::fs::create_dir_all(&folder).expect("the folder");
    let stem = Account::new(&url, &user.user_id).file_stem();
    std::fs::write(folder.join(format!("{stem}.json")), "{}").expect("the file");
}

fn open_remove(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.open_remove_server(id, window, cx))
    })
    .expect("window");
    cx.run_until_parked();
    frame(cx, rig);
}

#[gpui_kit::test]
fn keys_promised_to_stay_are_not_asked_about(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (_, b) = two.ids.clone();
    keys_here(cx, &rig, &two, &b);
    // Its live connection drops while it is signed in.
    rig.root
        .update(cx, |root, cx| core_of(root, &b, cx))
        .ingest(common::dropped());
    cx.run_until_parked();
    open_remove(cx, &rig, &b);
    assert!(drawn(cx, &rig, "remove-server-keys"));
    click(cx, &rig, "remove-server-confirm");
    assert_eq!(core_asked(cx, &rig), [E2eeSignOut::Keep]);
    core_says(cx, &rig, E2eeSignOut::Keep, E2eeAnswer::Taken);
    until(cx, &rig, "removed", |root, cx| {
        root.server_root_of(&b, cx).is_none() && root.several.removing.is_none()
    });
}

#[gpui_kit::test]
fn a_server_unreachable_since_the_start_says_the_keys_stay(cx: &mut TestAppContext) {
    let mut two = two();
    let (_, b) = two.ids.clone();
    let spare = two
        .net
        .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario");
    drop(std::mem::replace(&mut two.b, spare));
    let rig = launch(cx, &two);
    until(cx, &rig, "b is unreachable", |root, cx| {
        matches!(
            root.restore_of(&b, cx),
            Some(crate::root::Restore::Unreachable { .. })
        )
    });
    open_remove(cx, &rig, &b);
    assert!(drawn(cx, &rig, "remove-server-unreachable"));
    assert!(!drawn(cx, &rig, "remove-server-keys"), "none here");
    click(cx, &rig, "remove-server-cancel");
    keys_here(cx, &rig, &two, &b);
    open_remove(cx, &rig, &b);
    assert!(drawn(cx, &rig, "remove-server-keys"));
}

#[gpui_kit::test]
fn a_server_signed_out_of_says_the_keys_stay_as_it_is_removed(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    keys_here(cx, &rig, &two, &b);
    rig.root.update(cx, |root, cx| root.sign_out_of(&b, cx));
    until(cx, &rig, "signed out of b", |root, cx| {
        matches!(core_of(root, &b, cx).session(), SessionState::SignedOut)
    });
    open_remove(cx, &rig, &b);
    assert!(drawn(cx, &rig, "remove-server-keys"));
    assert!(!drawn(cx, &rig, "remove-server-unreachable"));
}

/// The session of the server being left ends, from somewhere else.
fn end_session(cx: &mut TestAppContext, rig: &AppRig, two: &Two, id: &ServerId) {
    let core = rig
        .root
        .update(cx, |root, cx| root.leaving_core(id, cx))
        .expect("core");
    two.net.block_on(core.sign_out()).expect("ended");
}

#[gpui_kit::test]
fn a_session_that_ended_under_a_delete_says_the_keys_were_not_deleted(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (a, _) = two.ids.clone();
    press_sign_out(cx, &rig);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::LastDevice);
    settle(cx, &rig);
    click(cx, &rig, "sign-out-delete");
    end_session(cx, &rig, &two, &a);
    core_says(cx, &rig, E2eeSignOut::Delete, E2eeAnswer::Failed);
    assert_eq!(
        toast(cx, &rig, &format!("e2ee-keys-kept-{a:?}")).as_deref(),
        Some("Alpha: Couldn't delete this device's keys.")
    );
}

#[gpui_kit::test]
fn a_session_that_ended_as_core_was_asked_says_the_keys_stay(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (_, b) = two.ids.clone();
    keys_here(cx, &rig, &two, &b);
    press_remove(cx, &rig, &b);
    end_session(cx, &rig, &two, &b);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::Failed);
    until(cx, &rig, "removed", |root, cx| {
        root.server_root_of(&b, cx).is_none() && root.several.removing.is_none()
    });
    let text = toast(cx, &rig, &format!("e2ee-keys-kept-{b:?}")).expect("said");
    assert!(text.starts_with("Beta: This device keeps"), "{text}");
}

/// Server A's deletion is under way, and this device's keys are still here.
fn waiting_on_a_deletion(cx: &mut TestAppContext) -> (Two, AppRig) {
    let (two, rig) = encrypted(cx);
    let (a, _) = two.ids.clone();
    keys_here(cx, &rig, &two, &a);
    press_sign_out(cx, &rig);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::LastDevice);
    settle(cx, &rig);
    click(cx, &rig, "sign-out-delete");
    deleting(cx, &rig, &a, E2eeSignOut::Delete);
    core_asked(cx, &rig);
    (two, rig)
}

fn says_not_deleted(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) {
    assert_eq!(
        toast(cx, rig, &format!("e2ee-keys-kept-{id:?}")).as_deref(),
        Some("Alpha: Couldn't delete this device's keys.")
    );
}

#[gpui_kit::test]
fn encrypted_chats_turned_off_end_the_wait_and_it_is_said(cx: &mut TestAppContext) {
    let (two, rig) = waiting_on_a_deletion(cx);
    let (a, _) = two.ids.clone();
    give(cx, &rig, &a, E2eeView::default());
    tick(cx, &rig, 3);
    assert_eq!(core_asked(cx, &rig), []);
    until(cx, &rig, "signed out", |root, _| root.shell.is_none());
    says_not_deleted(cx, &rig, &a);
}

#[gpui_kit::test]
fn a_session_that_ended_during_the_wait_says_the_keys_are_still_here(cx: &mut TestAppContext) {
    let (two, rig) = waiting_on_a_deletion(cx);
    let (a, _) = two.ids.clone();
    end_session(cx, &rig, &two, &a);
    tick(cx, &rig, 3);
    until(cx, &rig, "the wait ends", |root, _| root.leaving.is_none());
    says_not_deleted(cx, &rig, &a);
}

#[gpui_kit::test]
fn an_answer_after_the_session_ended_says_the_keys_are_still_here(cx: &mut TestAppContext) {
    // To the tap that began the wait, and to a later one.
    for waited in [false, true] {
        let (two, rig) = encrypted(cx);
        let (a, _) = two.ids.clone();
        keys_here(cx, &rig, &two, &a);
        press_sign_out(cx, &rig);
        core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::LastDevice);
        settle(cx, &rig);
        click(cx, &rig, "sign-out-delete");
        if waited {
            deleting(cx, &rig, &a, E2eeSignOut::Delete);
        }
        end_session(cx, &rig, &two, &a);
        core_says(cx, &rig, E2eeSignOut::Delete, E2eeAnswer::Underway);
        says_not_deleted(cx, &rig, &a);
    }
}

/// Another device took this one off the list: core deletes the keys and the session ends.
#[gpui_kit::test]
fn a_session_that_ended_with_the_keys_gone_says_nothing_of_keeping(cx: &mut TestAppContext) {
    let (two, rig) = encrypted(cx);
    let (_, b) = two.ids.clone();
    press_remove(cx, &rig, &b);
    end_session(cx, &rig, &two, &b);
    core_says(cx, &rig, E2eeSignOut::Ask, E2eeAnswer::Failed);
    until(cx, &rig, "removed", |root, cx| {
        root.server_root_of(&b, cx).is_none() && root.several.removing.is_none()
    });
    assert_eq!(toast(cx, &rig, &format!("e2ee-keys-kept-{b:?}")), None);
}

/// A removal that promised the keys stay, answered once they are or are not there.
fn promised_removal_says(cx: &mut TestAppContext, keys_stay: bool) {
    let (two, rig) = encrypted(cx);
    let (_, b) = two.ids.clone();
    keys_here(cx, &rig, &two, &b);
    rig.root
        .update(cx, |root, cx| core_of(root, &b, cx))
        .ingest(common::dropped());
    cx.run_until_parked();
    open_remove(cx, &rig, &b);
    click(cx, &rig, "remove-server-confirm");
    if !keys_stay {
        std::fs::remove_dir_all(two.dir.join(STATE_FOLDER)).expect("gone");
    }
    core_says(cx, &rig, E2eeSignOut::Keep, E2eeAnswer::Taken);
    until(cx, &rig, "removed", |root, cx| {
        root.server_root_of(&b, cx).is_none() && root.several.removing.is_none()
    });
    let said = toast(cx, &rig, &format!("e2ee-keys-kept-{b:?}"));
    assert_eq!(said.is_some(), keys_stay, "{said:?}");
}

#[gpui_kit::test]
fn a_promise_is_repeated_while_the_keys_are_there(cx: &mut TestAppContext) {
    promised_removal_says(cx, true);
}

#[gpui_kit::test]
fn a_promise_is_not_repeated_once_the_keys_are_gone(cx: &mut TestAppContext) {
    promised_removal_says(cx, false);
}

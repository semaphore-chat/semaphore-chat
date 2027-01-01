//! A scan of a sign-in code counts as the yes: the device that shows the code and the one that
//! signs in with it, both on one server.

use super::devices::*;
use super::*;
use semaphore_core::model::{CodeSignInStep, E2eeAnswer, ShowCodeStep};
use semaphore_e2ee::DeviceNote;

const LINK: &str =
    "https://chat.example.com/#/link?v=1&s=abcdefghijklmnopqrstuvwxyzABCDEFGHIJ012-_89";
const CODE: &str = "ZZZZZZZZZZyyyyyyyyyyxxxxxxxxxxwwwwwwwwwwvvv";

fn link_status(status: &str, note: Option<&str>) -> Value {
    let mut answer = json!({
        "status": status,
        "device": { "name": "Pixel 8", "clientType": "mobile-native" },
        "digits": "482913",
        "expiresInSeconds": 300,
    });
    if let Some(note) = note {
        answer["deviceNote"] = json!(note);
    }
    answer
}

/// A device signing in with the code, and what it sent with its claim.
pub(super) struct Joining {
    pub(super) phone: Phone,
    pub(super) note: Option<String>,
}

/// Scans the code and waits to be approved. `store` may hold what an earlier sign-in left.
pub(super) async fn scans(server: &Arc<Server>, store: &Store) -> Joining {
    let rig = Rig::new();
    *rig.backend.e2ee.server.lock().unwrap() = Some(server.clone());
    *rig.backend.e2ee.session.lock().unwrap() = Some(session(USER, SID2));
    server.rows.lock().unwrap().sessions.push(SID2.into());
    let w3 = &rig.backend.w3;
    w3.answer(
        "link_claim",
        json!({ "code": CODE, "digits": "482913", "expiresInSeconds": 3000 }),
    );
    w3.answer("link_poll", json!({ "status": "waiting" }));
    w3.answer("redeem", json!({ "accessToken": "token" }));
    let (core, driver) = (rig.core.clone(), rig.core.clone());
    tokio::spawn(async move { driver.drive().await });
    let stores = Arc::new(store.clone());
    let engine = tokio::spawn(async move { core.drive_e2ee(stores).await });
    let phone = Phone {
        rig,
        store: store.clone(),
        server: server.clone(),
        engine,
    };
    phone.rig.core.scan_sign_in_code(LINK.into()).unwrap();
    until("claims", || {
        matches!(
            phone.rig.core.code_sign_in().step,
            CodeSignInStep::Waiting { .. }
        )
    })
    .await;
    let calls = phone.rig.backend.w3.calls();
    let claim = calls
        .iter()
        .find_map(|call| call.strip_prefix("link_claim "))
        .expect("a claim");
    let claim: Value = serde_json::from_str(claim).unwrap();
    let note = claim["deviceNote"].as_str().map(str::to_owned);
    Joining { phone, note }
}

impl Joining {
    /// The other device approved: the sign-in ends.
    pub(super) async fn signs_in(&self) {
        self.phone
            .rig
            .backend
            .w3
            .answer("link_poll", json!({ "status": "approved" }));
        until("signed in", || {
            matches!(
                self.phone.rig.core.code_sign_in().step,
                CodeSignInStep::SignedIn
            )
        })
        .await;
    }
}

/// The listed device with its code on screen, up to the question about `note`.
pub(super) async fn shows(server: &Arc<Server>, note: Option<&str>) -> Phone {
    let a = Phone::start(server, &Store::new(server), SID).await;
    a.phase(E2eePhase::Listed).await;
    question_about(&a, note).await;
    a
}

pub(super) async fn question_about(a: &Phone, note: Option<&str>) {
    let w3 = &a.rig.backend.w3;
    w3.answer(
        "sign_in_methods",
        json!({ "hasPassword": true, "passwordSignIn": true, "provider": null }),
    );
    w3.answer(
        "link_start",
        json!({
            "id": "link-1", "secret": CODE, "userCode": "KXRTWMPB",
            "serverUrl": "https://chat.example.com", "expiresInSeconds": 300,
        }),
    );
    w3.answer("link_status", link_status("scanned", note));
    w3.answer("link_approve", Value::Null);
    w3.answer("link_refuse", Value::Null);
    let core = a.rig.core.clone();
    tokio::spawn(async move { core.drive().await });
    a.rig.core.open_show_code().await.unwrap();
    a.rig.core.prove_with_password("pw".into()).await.unwrap();
    until("scanned", || {
        matches!(a.rig.core.show_code().step, ShowCodeStep::Scanned { .. })
    })
    .await;
}

/// Whether a question was ever shown from now on.
fn asked_at_all(a: &Phone) -> Arc<Mutex<bool>> {
    let asked = Arc::new(Mutex::new(false));
    let (seen, mut view) = (asked.clone(), a.rig.core.e2ee_changes());
    tokio::spawn(async move {
        while view.changed().await.is_ok() {
            *seen.lock().unwrap() |= view.borrow().question.is_some();
        }
    });
    asked
}

/// The new device is signed in and registered; the listed one hears of it.
async fn turns_up(a: &Phone, b: &Joining) {
    b.phone.phase(E2eePhase::Waiting).await;
    a.nudge();
    hours().await;
}

#[track_caller]
fn asks_as_usual(server: &Server, a: &Phone) {
    assert_eq!(actives(server), 1);
    let question = a.rig.core.e2ee().question.expect("asked");
    assert!(question.yes.is_some());
}

fn registered_sign(server: &Server) -> String {
    let rows = server.rows.lock().unwrap();
    rows.registered.last().unwrap()["signKey"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn sign_of(note: &str) -> String {
    let note = DeviceNote::from_text(note).unwrap();
    semaphore_e2ee::base64url(note.sign.as_bytes())
}

#[tokio::test(start_paused = true)]
async fn a_scanned_device_is_added_without_a_question_with_the_keys_it_named() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    let note = b.note.clone().expect("a note");
    let a = shows(&server, Some(&note)).await;
    let asked = asked_at_all(&a);
    assert!(a.rig.core.show_code_offers_older());
    a.rig.core.approve_show_code(false).await.unwrap();
    b.signs_in().await;
    turns_up(&a, &b).await;
    assert_eq!(actives(&server), 2);
    assert!(!*asked.lock().unwrap());
    assert_eq!(registered_sign(&server), sign_of(&note));
    assert_eq!(b.phone.store.keys_made(), 1);
    b.phone.nudge();
    b.phone.phase(E2eePhase::Listed).await;
}

#[tokio::test(start_paused = true)]
async fn another_key_than_the_noted_one_is_asked_about() {
    for seal in [false, true] {
        let server = server();
        let b = scans(&server, &Store::new(&server)).await;
        let mut note = DeviceNote::from_text(b.note.as_deref().unwrap()).unwrap();
        let other = semaphore_core::e2ee::account::Pair::random().unwrap();
        if seal {
            note.seal = other.seal_secret().public();
        } else {
            note.sign = other.signing_key().public();
        }
        let a = shows(&server, Some(&note.to_text())).await;
        a.rig.core.approve_show_code(false).await.unwrap();
        b.signs_in().await;
        turns_up(&a, &b).await;
        asks_as_usual(&server, &a);
    }
}

#[tokio::test(start_paused = true)]
async fn a_device_that_turns_up_within_ten_minutes_is_added_and_a_later_one_asked_about() {
    for (secs, added) in [(590, true), (601, false)] {
        let server = server();
        let b = scans(&server, &Store::new(&server)).await;
        let a = shows(&server, b.note.as_deref()).await;
        a.rig.core.approve_show_code(false).await.unwrap();
        sleep(Duration::from_secs(secs)).await;
        b.signs_in().await;
        turns_up(&a, &b).await;
        if added {
            assert_eq!(actives(&server), 2);
        } else {
            asks_as_usual(&server, &a);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_approval_is_used_once() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    let a = shows(&server, b.note.as_deref()).await;
    a.rig.core.approve_show_code(false).await.unwrap();
    b.signs_in().await;
    b.phone.phase(E2eePhase::Waiting).await;
    // The server refuses the entry: the same device, still waiting, is not added by itself
    // again.
    server.refuse("add_entries", 400, "BAD_REQUEST");
    a.nudge();
    hours().await;
    assert_eq!(server.count("add_entries"), 1);
    a.nudge();
    hours().await;
    assert_eq!(server.count("add_entries"), 1);
    asks_as_usual(&server, &a);
}

#[tokio::test(start_paused = true)]
async fn closing_the_code_takes_the_approval_back() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    let a = shows(&server, b.note.as_deref()).await;
    a.rig.core.approve_show_code(false).await.unwrap();
    a.rig.core.close_show_code().await.unwrap();
    b.signs_in().await;
    turns_up(&a, &b).await;
    asks_as_usual(&server, &a);
}

#[tokio::test(start_paused = true)]
async fn closing_too_late_asks_as_usual() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    let a = shows(&server, b.note.as_deref()).await;
    a.rig.core.approve_show_code(false).await.unwrap();
    a.rig.backend.w3.fail_next("link_refuse", too_late());
    a.rig.core.close_show_code().await.unwrap();
    b.signs_in().await;
    turns_up(&a, &b).await;
    asks_as_usual(&server, &a);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_does_not_pass_notes_on_or_has_no_encrypted_chats_is_sent_none() {
    for (notes, encrypted) in [(false, Some(true)), (true, Some(false)), (true, None)] {
        let server = server();
        server
            .notes
            .store(notes, std::sync::atomic::Ordering::SeqCst);
        *server.setting.lock().unwrap() = encrypted;
        let b = scans(&server, &Store::new(&server)).await;
        assert_eq!(b.note, None, "{notes} {encrypted:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn without_a_note_or_a_place_on_the_list_the_older_messages_are_not_offered() {
    let server = server();
    let a = shows(&server, None).await;
    assert!(!a.rig.core.show_code_offers_older());
    drop(a);

    let server = self::server();
    let b = scans(&server, &Store::new(&server)).await;
    let first = Phone::start(&server, &Store::new(&server), SID3).await;
    first.phase(E2eePhase::Listed).await;
    let waiting = Phone::start(&server, &Store::new(&server), SID).await;
    waiting.phase(E2eePhase::Waiting).await;
    question_about(&waiting, b.note.as_deref()).await;
    assert!(!waiting.rig.core.show_code_offers_older());
    // It only signs the other one in: the listed device is asked as usual.
    waiting.rig.core.approve_show_code(false).await.unwrap();
    b.signs_in().await;
    b.phone.phase(E2eePhase::Waiting).await;
    first.nudge();
    waiting.nudge();
    hours().await;
    asks_as_usual(&server, &first);
}

#[tokio::test(start_paused = true)]
async fn show_older_messages_goes_with_the_yes() {
    for older in [false, true] {
        let server = server();
        let b = scans(&server, &Store::new(&server)).await;
        let a = shows(&server, b.note.as_deref()).await;
        server.refuse("add_entries", 503, "BUSY");
        a.rig.core.approve_show_code(older).await.unwrap();
        b.signs_in().await;
        turns_up(&a, &b).await;
        let adding = state_of(&a.store)["own"]["adding"].clone();
        assert_eq!(
            adding.as_object().unwrap().values().next(),
            Some(&json!(older))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_sign_in_that_fails_keeps_no_keys() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    let note = b.note.clone().unwrap();
    b.phone.rig.backend.w3.fail_next("redeem", offline());
    b.phone
        .rig
        .backend
        .w3
        .answer("link_poll", json!({ "status": "approved" }));
    until("failed", || {
        matches!(
            b.phone.rig.core.code_sign_in().step,
            CodeSignInStep::Failed { .. }
        )
    })
    .await;
    let core = &b.phone.rig.core;
    core.sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    until("keys", || b.phone.store.keys_made() == 1).await;
    hours().await;
    assert_ne!(registered_sign(&server), sign_of(&note));
}

#[tokio::test(start_paused = true)]
async fn keys_made_for_the_claim_are_dropped_where_keys_are_already() {
    let server = server();
    let store = Store::new(&server);
    let before = Phone::start(&server, &store, SID2).await;
    before.phase(E2eePhase::Listed).await;
    before.stop().await;
    let b = scans(&server, &store).await;
    let note = b.note.clone().unwrap();
    b.signs_in().await;
    b.phone.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(store.keys_made(), 1);
    assert_ne!(registered_sign(&server), sign_of(&note));
}

/// The device has signed in: the code can't be closed any more.
fn too_late() -> semaphore_core::backend::BackendError {
    api_error(
        409,
        semaphore_wire::enums::ErrorCode::Unknown(String::new()),
        "in",
    )
}

fn offline() -> semaphore_core::backend::BackendError {
    unparsed_error(0, "no answer")
}

#[tokio::test(start_paused = true)]
async fn the_note_is_the_one_from_the_answer_that_put_up_the_question() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    let other = semaphore_core::e2ee::account::Pair::random().unwrap();
    let mut first = DeviceNote::from_text(b.note.as_deref().unwrap()).unwrap();
    first.seal = other.seal_secret().public();
    let a = shows(&server, Some(&first.to_text())).await;
    a.rig
        .backend
        .w3
        .answer("link_status", link_status("scanned", b.note.as_deref()));
    sleep(Duration::from_secs(5)).await;
    a.rig.core.approve_show_code(false).await.unwrap();
    b.signs_in().await;
    turns_up(&a, &b).await;
    asks_as_usual(&server, &a);
}

/// Approves, lets the device turn up while the sessions can't be read, so that the question
/// comes, and returns the device asked about.
async fn asked_with_the_sessions_unread(a: &Phone, b: &Joining) -> String {
    b.signs_in().await;
    b.phone.phase(E2eePhase::Waiting).await;
    a.nudge();
    until("asked", || a.rig.core.e2ee().question.is_some()).await;
    a.rig.core.e2ee().question.unwrap().device
}

/// The device said no to is not on the list, and the no is remembered.
#[track_caller]
fn kept_out(server: &Server, a: &Phone, device: &str) {
    assert_eq!(actives(server), 1);
    assert_eq!(state_of(&a.store)["own"]["refused"], json!([device]));
    assert_eq!(notes(server), 0);
}

#[tokio::test(start_paused = true)]
async fn a_no_stands_when_the_sessions_are_read_after_it() {
    for ending in [None, Some(503)] {
        let server = server();
        let b = scans(&server, &Store::new(&server)).await;
        server.refuse("sessions", 503, "BUSY");
        let a = shows(&server, b.note.as_deref()).await;
        a.rig.core.approve_show_code(false).await.unwrap();
        let id = asked_with_the_sessions_unread(&a, &b).await;
        if let Some(status) = ending {
            server.refuse("end_session", status, "BUSY");
        }
        assert_eq!(a.rig.core.e2ee_no(id.clone()).await, E2eeAnswer::Taken);
        server.allow("sessions");
        a.nudge();
        hours().await;
        kept_out(&server, &a, &id);
    }
}

#[tokio::test(start_paused = true)]
async fn an_approval_given_after_a_no_lets_nothing_in() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    server.refuse("sessions", 503, "BUSY");
    let a = shows(&server, b.note.as_deref()).await;
    a.rig
        .backend
        .w3
        .fail_next("link_approve", unparsed_error(0, "no answer"));
    a.rig.core.approve_show_code(false).await.unwrap();
    let id = asked_with_the_sessions_unread(&a, &b).await;
    server.refuse("end_session", 503, "BUSY");
    assert_eq!(a.rig.core.e2ee_no(id.clone()).await, E2eeAnswer::Taken);
    a.rig.core.approve_show_code(false).await.unwrap();
    server.allow("sessions");
    a.nudge();
    hours().await;
    kept_out(&server, &a, &id);
}

#[tokio::test(start_paused = true)]
async fn a_no_stands_when_closing_the_code_was_too_late() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    let a = shows(&server, b.note.as_deref()).await;
    a.rig.core.approve_show_code(false).await.unwrap();
    server.hold("link_refuse");
    a.rig.backend.w3.fail_next("link_refuse", too_late());
    let core = a.rig.core.clone();
    let closing = tokio::spawn(async move { core.close_show_code().await });
    let id = asked_with_the_sessions_unread(&a, &b).await;
    server.refuse("end_session", 503, "BUSY");
    assert_eq!(a.rig.core.e2ee_no(id.clone()).await, E2eeAnswer::Taken);
    server.release("link_refuse");
    closing.await.unwrap().unwrap();
    hours().await;
    kept_out(&server, &a, &id);
}

#[tokio::test(start_paused = true)]
async fn approve_does_nothing_while_the_code_is_closing() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    let a = shows(&server, b.note.as_deref()).await;
    a.rig
        .backend
        .w3
        .fail_next("link_approve", unparsed_error(0, "no answer"));
    a.rig.core.approve_show_code(false).await.unwrap();
    server.hold("link_refuse");
    let core = a.rig.core.clone();
    let closing = tokio::spawn(async move { core.close_show_code().await });
    sleep(Duration::from_millis(10)).await;
    a.rig.core.approve_show_code(false).await.unwrap();
    server.release("link_refuse");
    closing.await.unwrap().unwrap();
    b.signs_in().await;
    turns_up(&a, &b).await;
    asks_as_usual(&server, &a);
}

#[tokio::test(start_paused = true)]
async fn an_approval_the_server_refuses_is_not_kept() {
    for status in [400, 403, 429] {
        let server = server();
        let b = scans(&server, &Store::new(&server)).await;
        let a = shows(&server, b.note.as_deref()).await;
        let refused = api_error(
            status,
            semaphore_wire::enums::ErrorCode::Unknown(String::new()),
            "no",
        );
        a.rig.backend.w3.fail_next("link_approve", refused);
        a.rig.core.approve_show_code(false).await.unwrap();
        b.signs_in().await;
        turns_up(&a, &b).await;
        asks_as_usual(&server, &a);
    }
}

#[tokio::test(start_paused = true)]
async fn the_ten_minutes_pass_on_the_wall_clock_while_the_computer_sleeps() {
    for (ms, added) in [(590_000, true), (601_000, false)] {
        let server = server();
        let b = scans(&server, &Store::new(&server)).await;
        let a = shows(&server, b.note.as_deref()).await;
        a.rig.core.approve_show_code(false).await.unwrap();
        a.rig.clock.advance(ms);
        b.signs_in().await;
        turns_up(&a, &b).await;
        if added {
            assert_eq!(actives(&server), 2);
        } else {
            asks_as_usual(&server, &a);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn keys_of_a_sign_in_replaced_at_the_last_moment_are_dropped() {
    let server = server();
    let b = scans(&server, &Store::new(&server)).await;
    let note = b.note.clone().unwrap();
    let core = b.phone.rig.core.clone();
    // Asked for as the keys are handed over, before the sign-in is stored.
    *b.phone.rig.backend.e2ee.on_session_read.lock().unwrap() =
        Some(Box::new(move || core.cancel_code_sign_in()));
    b.phone
        .rig
        .backend
        .w3
        .answer("link_poll", json!({ "status": "approved" }));
    until("replaced", || {
        b.phone
            .rig
            .backend
            .e2ee
            .on_session_read
            .lock()
            .unwrap()
            .is_none()
    })
    .await;
    hours().await;
    let core = &b.phone.rig.core;
    core.sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    until("keys", || b.phone.store.keys_made() == 1).await;
    hours().await;
    assert_ne!(registered_sign(&server), sign_of(&note));
}

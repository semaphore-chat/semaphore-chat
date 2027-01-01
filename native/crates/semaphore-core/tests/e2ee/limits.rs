//! A no, a removal and what is said about them; time limits; what one run keeps from the next.

use super::devices::*;
use super::*;
use semaphore_core::CoreEvent;
use semaphore_core::model::{E2eeAnswer, E2eeSignOut, E2eeStep, E2eeView, ViewKey};
use semaphore_core::realtime::RealtimeEvent;
use std::sync::atomic::Ordering;
use tokio::time::Instant;

const DENIED: &str =
    "That device is signed out and got nothing. If it wasn't you, change your password.";
const PLAIN: &str = "That device is signed out. If it wasn't you, change your password.";

fn texts(phone: &Phone) -> Vec<String> {
    let notices = phone.rig.core.e2ee().notices;
    notices.into_iter().map(|notice| notice.text).collect()
}

fn note(phone: &Phone) -> Option<String> {
    phone.rig.core.e2ee().question.and_then(|q| q.note)
}

fn step(phone: &Phone) -> Option<E2eeStep> {
    phone.rig.core.e2ee().question.map(|q| q.step)
}

fn id(phone: &Phone) -> String {
    phone.rig.core.e2ee().device_id.unwrap()
}

/// What the row of the device `of` says under it.
fn row_note(phone: &Phone, of: &str) -> Option<String> {
    let devices = phone.rig.core.e2ee().devices;
    devices
        .into_iter()
        .find(|d| d.id == of)
        .and_then(|d| d.note)
}

async fn asks(phone: &Phone) {
    until("asks", || phone.rig.core.e2ee().question.is_some()).await;
}

/// The session of `phone` becomes another account's, without a word to the core.
pub(super) fn other_account(server: &Server, phone: &Phone) {
    server.rows.lock().unwrap().sessions.push(SID3.into());
    *phone.rig.backend.e2ee.session.lock().unwrap() = Some(session(OTHER_USER, SID3));
    phone.nudge();
}

pub(super) fn other_file() -> String {
    Account::new(ADDRESS, OTHER_USER).file_stem()
}

fn session_ends(phone: &Phone) {
    *phone.rig.backend.e2ee.session.lock().unwrap() = None;
    phone.rig.core.ingest(RealtimeEvent::AuthLost {
        reason: Some("SESSION_REVOKED".into()),
    });
}

/// A delete the tap could not finish, so the engine sends the removal; held on its way.
async fn engine_removal(server: &Arc<Server>) -> (Phone, Phone) {
    let (a, b) = pair(server).await;
    a.store.disk().fail_deletes = 1;
    let sent = server.count("add_entries");
    assert_eq!(
        sign_out(&a, E2eeSignOut::Delete).await,
        E2eeAnswer::Underway
    );
    server.hold("add_entries");
    until("the engine sends it", || {
        server.count("add_entries") == sent + 1
    })
    .await;
    (a, b)
}

#[tokio::test(start_paused = true)]
async fn a_no_reads_the_list_first_and_takes_off_what_another_device_let_in() {
    let server = server();
    let (a, b) = pair(&server).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let on_a = waiting(&a).await;
    let on_b = waiting(&b).await;
    asks(&a).await;
    assert_eq!(yes(&b, &on_b, false).await, E2eeAnswer::Taken);
    until("note", || notes(&server) == 2).await;
    // This one has not heard.
    assert_eq!(a.rig.core.e2ee_no(on_a.id).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(actives(&server), 2);
    assert!(!alive(&server, SID3));
    assert_eq!(note(&a).as_deref(), Some(PLAIN), "it was listed");
}

#[tokio::test(start_paused = true)]
async fn got_nothing_is_said_when_the_list_read_after_the_no_does_not_name_the_device() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    asks(&a).await;
    assert_eq!(a.rig.core.e2ee_no(asked.id).await, E2eeAnswer::Taken);
    sleep(Duration::from_secs(5)).await;
    // The ended session is seen at once.
    assert_eq!(step(&a), Some(E2eeStep::SignedOut));
    assert_eq!(note(&a).as_deref(), Some(DENIED));
}

#[tokio::test(start_paused = true)]
async fn a_no_is_stored_before_the_list_is_read_and_stands_when_the_read_fails() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    asks(&a).await;
    server.refuse("me", 503, "BUSY");
    let before = journal(&server).len();
    assert_eq!(
        a.rig.core.e2ee_no(asked.id.clone()).await,
        E2eeAnswer::Taken
    );
    let did = journal(&server).split_off(before);
    let stored = did.iter().position(|line| line.starts_with("file.write"));
    let read = did.iter().position(|line| line == "call me");
    assert!(stored.unwrap() < read.unwrap(), "{did:?}");
    assert_eq!(state_of(&a.store)["own"]["refused"], json!([asked.id]));
    server.allow("me");
    a.nudge();
    hours().await;
    assert!(!alive(&server, SID2));
    assert_eq!(
        note(&a).as_deref(),
        Some(PLAIN),
        "not got nothing: nothing was read"
    );
    drop(b);
}

#[tokio::test(start_paused = true)]
async fn an_entry_on_its_way_at_the_no_is_taken_off_when_a_list_names_it() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    asks(&a).await;
    server.hold("add_entries");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("sent", || server.count("add_entries") == 1).await;
    server.refuse("me", 503, "BUSY");
    server.lose("add_entries", 1);
    server.release("add_entries");
    sleep(Duration::from_millis(10)).await;
    assert_eq!(
        a.rig.core.e2ee_no(asked.id.clone()).await,
        E2eeAnswer::Taken
    );
    server.allow("me");
    a.nudge();
    hours().await;
    assert_eq!(actives(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_no_that_cannot_be_stored_is_not_taken() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    a.store.disk().fail_files = 1;
    assert_eq!(a.rig.core.e2ee_no(asked.id).await, E2eeAnswer::Failed);
}

#[tokio::test(start_paused = true)]
async fn a_removal_the_rules_make_for_a_refused_device_ends_its_new_session_in_thirty_seconds() {
    let server = server();
    let (a, b) = pair(&server).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let on_a = waiting(&a).await;
    let on_b = waiting(&b).await;
    assert_eq!(a.rig.core.e2ee_no(on_a.id.clone()).await, E2eeAnswer::Taken);
    hours().await;
    assert!(!alive(&server, SID3));
    // It signs in again, and the other device, which has not heard, lets it in.
    let store = c.store.clone();
    c.stop().await;
    let c = Phone::start(&server, &store, SID4).await;
    c.phase(E2eePhase::Waiting).await;
    b.nudge();
    hours().await;
    let again = waiting(&b).await;
    assert_eq!(again.id, on_b.id);
    assert_eq!(yes(&b, &again, false).await, E2eeAnswer::Taken);
    until("listed", || actives(&server) == 3).await;
    server.refuse("add_entries", 503, "BUSY");
    let heard = Instant::now();
    a.nudge();
    while heard.elapsed() < Duration::from_secs(29) {
        sleep(Duration::from_secs(1)).await;
        a.nudge();
    }
    assert!(alive(&server, SID4));
    while heard.elapsed() < Duration::from_secs(33) {
        sleep(Duration::from_secs(1)).await;
        a.nudge();
    }
    assert!(!alive(&server, SID4));
    server.allow("add_entries");
    a.nudge();
    hours().await;
    assert_eq!(actives(&server), 2);
}

#[tokio::test(start_paused = true)]
async fn a_yes_on_a_new_sign_in_ends_the_refusal() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    assert_eq!(
        a.rig.core.e2ee_no(asked.id.clone()).await,
        E2eeAnswer::Taken
    );
    hours().await;
    assert_eq!(close_question(&a).await, E2eeAnswer::Taken);
    let store = b.store.clone();
    b.stop().await;
    let b = Phone::start(&server, &store, SID3).await;
    b.phase(E2eePhase::Waiting).await;
    a.nudge();
    hours().await;
    let again = waiting(&a).await;
    assert_eq!(yes(&a, &again, false).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(actives(&server), 2);
    assert_eq!(state_of(&a.store)["own"]["refused"], json!([]));
    assert!(alive(&server, SID3));
}

#[tokio::test(start_paused = true)]
async fn the_limit_of_a_day_is_not_tried_again() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("put_note", 429, "E2EE_CHANGE_LIMIT");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(server.count("put_note"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_session_not_on_its_device_is_registered_again() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("put_note", 400, "E2EE_SESSION_NOT_ON_DEVICE");
    let registered = server.count("register");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("refused", || server.count("put_note") == 1).await;
    server.allow("put_note");
    hours().await;
    assert!(server.count("register") > registered);
    assert_eq!(notes(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_no_to_a_listed_device_with_the_keys_locked_says_only_its_session_ends() {
    let server = server();
    let (a, b) = pair(&server).await;
    let other = id(&b);
    let store = a.store.clone();
    a.stop().await;
    store.disk().locked = true;
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Unavailable(E2eeUnavailable::KeysUnreadable))
        .await;
    until("devices", || a.rig.core.e2ee().devices.len() == 2).await;
    hours().await;
    let answer = a.rig.core.e2ee_no(other.clone()).await;
    assert_eq!(answer, E2eeAnswer::SessionOnly);
    hours().await;
    assert!(!alive(&server, SID2));
    assert_eq!(actives(&server), 2);
    store.disk().locked = false;
    a.rig.core.e2ee_retry();
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(a.rig.core.e2ee_no(other).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(actives(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_no_with_no_room_for_another_removal_fails() {
    let server = server();
    let (a, b) = pair(&server).await;
    let other = id(&b);
    let store = a.store.clone();
    a.stop().await;
    let full: Vec<Value> = (0..1024)
        .map(|at| json!({ "device": format!("gone-{at}"), "generation": 999 }))
        .collect();
    if let Some(text) = store.disk().files.values_mut().next() {
        let mut file: Value = serde_json::from_str(text).unwrap();
        let mut state: Value = serde_json::from_str(file["state"].as_str().unwrap()).unwrap();
        state["own"]["removing"] = json!(full);
        file["state"] = json!(state.to_string());
        *text = file.to_string();
    }
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    // Nothing more can be removed now: only the session ends, and the no stays.
    assert_eq!(
        a.rig.core.e2ee_no(other.clone()).await,
        E2eeAnswer::SessionOnly
    );
    assert_eq!(state_of(&a.store)["own"]["refused"], json!([other]));
}

#[tokio::test(start_paused = true)]
async fn a_session_is_ended_thirty_seconds_after_the_no_whatever_happens() {
    for hanging in [false, true] {
        let server = server();
        let (a, b) = pair(&server).await;
        let other = id(&b);
        if hanging {
            server.hold("add_entries");
        } else {
            server.refuse("add_entries", 503, "BUSY");
        }
        let tapped = Instant::now();
        assert_eq!(a.rig.core.e2ee_no(other.clone()).await, E2eeAnswer::Taken);
        assert_eq!(row_note(&a, &other), None);
        while tapped.elapsed() < Duration::from_secs(29) {
            sleep(Duration::from_secs(1)).await;
            a.nudge();
        }
        assert!(alive(&server, SID2), "{hanging}");
        while tapped.elapsed() < Duration::from_secs(32) {
            sleep(Duration::from_secs(1)).await;
            a.nudge();
        }
        assert!(!alive(&server, SID2), "{hanging}");
        sleep(Duration::from_secs(1)).await;
        assert_eq!(
            row_note(&a, &other).as_deref(),
            Some("Still being removed"),
            "{hanging}"
        );
        // And the removal goes on being tried.
        server.allow("add_entries");
        server.release("add_entries");
        a.nudge();
        hours().await;
        assert_eq!(actives(&server), 1, "{hanging}");
        assert_eq!(a.rig.core.e2ee().devices.len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_row_says_still_being_removed_once_the_time_is_up_without_anything_new() {
    let server = server();
    let (a, b) = pair(&server).await;
    let other = id(&b);
    server.refuse("add_entries", 503, "BUSY");
    assert_eq!(a.rig.core.e2ee_no(other.clone()).await, E2eeAnswer::Taken);
    sleep(Duration::from_secs(29)).await;
    assert_eq!(row_note(&a, &other), None);
    sleep(Duration::from_secs(2)).await;
    assert!(!alive(&server, SID2));
    assert_eq!(row_note(&a, &other).as_deref(), Some("Still being removed"));
}

#[tokio::test(start_paused = true)]
async fn a_removal_waiting_for_an_unlock_does_not_keep_the_session() {
    let server = server();
    let (a, b) = pair(&server).await;
    let other = id(&b);
    server.refuse("add_entries", 503, "BUSY");
    assert_eq!(a.rig.core.e2ee_no(other).await, E2eeAnswer::Taken);
    let store = a.store.clone();
    a.stop().await;
    assert!(alive(&server, SID2));
    store.prompt.send_replace(true);
    let _a = Phone::start(&server, &store, SID).await;
    sleep(Duration::from_secs(5)).await;
    assert!(!alive(&server, SID2));
}

#[tokio::test(start_paused = true)]
async fn two_removals_go_in_one_request() {
    let server = server();
    let (a, b) = pair(&server).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    c.nudge();
    c.phase(E2eePhase::Listed).await;
    hours().await;
    server.refuse("add_entries", 503, "BUSY");
    assert_eq!(a.rig.core.e2ee_no(id(&b)).await, E2eeAnswer::Taken);
    assert_eq!(a.rig.core.e2ee_no(id(&c)).await, E2eeAnswer::Taken);
    server.allow("add_entries");
    a.nudge();
    hours().await;
    assert_eq!(actives(&server), 1);
    let added = server.rows.lock().unwrap().added.clone();
    assert_eq!(
        added.last().unwrap()["entries"].as_array().unwrap().len(),
        2
    );
}

#[tokio::test(start_paused = true)]
async fn a_yes_still_under_way_says_so_and_is_ready_though_the_question_was_closed() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("add_entries", 503, "BUSY");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    sleep(Duration::from_secs(11)).await;
    assert_eq!(
        note(&a).as_deref(),
        Some("Still trying. You can close this.")
    );
    assert_eq!(a.rig.core.e2ee().question.unwrap().error, None);
    assert_eq!(close_question(&a).await, E2eeAnswer::Taken);
    server.allow("add_entries");
    a.nudge();
    hours().await;
    assert_eq!(actives(&server), 2);
    assert_eq!(texts(&a), [format!("Device {SID2} is ready")]);
}

#[tokio::test(start_paused = true)]
async fn a_new_sign_in_after_a_no_is_asked_about_again() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    asks(&a).await;
    assert_eq!(
        a.rig.core.e2ee_no(asked.id.clone()).await,
        E2eeAnswer::Taken
    );
    hours().await;
    assert_eq!(close_question(&a).await, E2eeAnswer::Taken);
    let store = b.store.clone();
    b.stop().await;
    let b = Phone::start(&server, &store, SID3).await;
    b.phase(E2eePhase::Waiting).await;
    a.nudge();
    hours().await;
    let question = a.rig.core.e2ee().question.expect("asked again");
    assert_eq!(question.device, asked.id);
    assert!(question.yes.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_close_that_comes_late_closes_nothing_else() {
    let server = server();
    let (a, _b) = two(&server).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    until("registered", || {
        server.rows.lock().unwrap().devices.len() == 3
    })
    .await;
    a.nudge();
    until("both wait", || a.rig.core.e2ee().waiting.len() == 2).await;
    asks(&a).await;
    let first = a.rig.core.e2ee().question.unwrap();
    let core = &a.rig.core;
    let close = || core.e2ee_close_question(first.device.clone(), first.revision);
    assert_eq!(close().await, E2eeAnswer::Taken);
    hours().await;
    let second = core.e2ee().question.expect("the other one");
    assert_ne!(second.device, first.device);
    assert_eq!(close().await, E2eeAnswer::Stale);
    assert_eq!(core.e2ee().question, Some(second));
}

#[tokio::test(start_paused = true)]
async fn a_notice_does_not_wait_for_a_name_that_cannot_be_read() {
    let server = server();
    let (a, b) = pair(&server).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("listed", || actives(&server) == 3).await;
    server.refuse("sessions", 503, "BUSY");
    b.nudge();
    sleep(Duration::from_secs(1)).await;
    assert!(texts(&b).is_empty(), "{:?}", texts(&b));
    sleep(Duration::from_secs(2)).await;
    assert_eq!(
        texts(&b),
        ["A new device can read your encrypted chats now"]
    );
}

#[tokio::test(start_paused = true)]
async fn how_long_ago_a_device_signed_in_stays_right() {
    let server = server();
    let (a, _b) = two(&server).await;
    let signed_in = 1_767_225_600_000;
    a.rig.clock.0.store(signed_in + 10_000, Ordering::SeqCst);
    a.nudge();
    asks(&a).await;
    let said = || a.rig.core.e2ee().question.unwrap().signed_in.unwrap();
    assert_eq!(said(), "Signed in just now");
    a.rig
        .clock
        .0
        .store(signed_in + 8 * 3_600_000, Ordering::SeqCst);
    sleep(Duration::from_secs(61)).await;
    assert_ne!(said(), "Signed in just now");
}

#[tokio::test(start_paused = true)]
async fn two_that_say_yes_at_once_say_each_thing_once() {
    let server = server();
    let (a, b) = pair(&server).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let (on_a, on_b) = (waiting(&a).await, waiting(&b).await);
    server.hold("add_entries");
    let _ = tokio::join!(yes(&a, &on_a, false), yes(&b, &on_b, false));
    until("both", || server.count("add_entries") >= 3).await;
    server.release("add_entries");
    hours().await;
    for phone in [&a, &b] {
        let about: Vec<String> = texts(phone)
            .into_iter()
            .filter(|text| text.contains(SID3))
            .collect();
        assert_eq!(about, [format!("Device {SID3} is ready")]);
        // Dismissed, nothing about it comes after.
        for notice in phone.rig.core.e2ee().notices {
            phone.rig.core.e2ee_dismiss(notice.key).await;
        }
        hours().await;
        assert!(texts(phone).is_empty(), "{:?}", texts(phone));
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_is_not_taken_for_a_consent_other_than_the_one_shown() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    assert_eq!(
        a.rig.core.e2ee_ask(asked.id.clone()).await,
        E2eeAnswer::Taken
    );
    let revision = a.rig.core.e2ee().question.unwrap().revision;
    // The same device, with another key to seal to, signed by it.
    let secret = b.store.secret().unwrap();
    let pair = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
    let key = SigningKey::from_seed(pair[..32].try_into().unwrap());
    let list = server.list(USER).unwrap();
    let seal = semaphore_e2ee::SealSecret::from_bytes(&[12; 32]).public();
    let consent = key.consent(user_bytes(USER), list.identity(), Role::App, &seal);
    for row in &mut server.rows.lock().unwrap().devices {
        if row["id"] == asked.id.as_str() {
            row["sealKey"] = json!(semaphore_e2ee::base64url(seal.as_bytes()));
            row["consent"] = json!(semaphore_e2ee::base64url(&consent));
        }
    }
    let answer = a.rig.core.e2ee_yes(asked.id, revision, false).await;
    assert_eq!(answer, E2eeAnswer::Stale);
    hours().await;
    assert_eq!(server.count("add_entries"), 0);
}

#[tokio::test(start_paused = true)]
async fn the_next_accounts_run_starts_with_nothing_of_the_last() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(texts(&a).len(), 1);
    other_account(&server, &a);
    until("the other opens", || {
        a.store.disk().files.contains_key(&other_file())
    })
    .await;
    hours().await;
    assert!(texts(&a).is_empty(), "{:?}", texts(&a));
    assert_eq!(a.rig.core.e2ee().question, None);
}

#[tokio::test(start_paused = true)]
async fn a_run_held_past_its_session_says_nothing_and_takes_no_tap_of_the_next() {
    let server = server();
    let (a, _b) = engine_removal(&server).await;
    other_account(&server, &a);
    for choice in [E2eeSignOut::Ask, E2eeSignOut::Delete] {
        let began = Instant::now();
        assert_eq!(sign_out(&a, choice).await, E2eeAnswer::Failed);
        assert_eq!(began.elapsed(), Duration::ZERO);
    }
    let released = Instant::now();
    server.release("add_entries");
    until("the other opens", || {
        a.store.disk().files.contains_key(&other_file())
    })
    .await;
    // The hold ends with the removal, not at its limit.
    assert!(released.elapsed() < Duration::from_secs(5));
}

#[tokio::test(start_paused = true)]
async fn signing_out_empties_the_view_and_says_so() {
    let server = server();
    let (a, _b) = engine_removal(&server).await;
    a.rig.events.0.lock().unwrap().clear();
    session_ends(&a);
    let changed = CoreEvent::ViewChanged {
        view: ViewKey::E2ee,
    };
    sleep(Duration::from_millis(100)).await;
    assert!(a.rig.events.0.lock().unwrap().contains(&changed));
    // The run held for its removal shows nothing of the session that ended.
    assert_eq!(a.rig.core.e2ee(), E2eeView::default());
    server.release("add_entries");
    until("the keys are gone", || a.store.secret().is_none()).await;
}

#[tokio::test(start_paused = true)]
async fn a_removal_refused_before_it_was_sent_took_nothing_off() {
    let server = server();
    let (a, _b) = pair(&server).await;
    a.rig
        .backend
        .e2ee
        .unsent_entries
        .store(true, Ordering::SeqCst);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    assert!(a.store.secret().is_some());
}

#[tokio::test(start_paused = true)]
async fn the_engines_removal_that_was_not_sent_is_tried_again_before_the_keys_go() {
    let server = server();
    let (a, _b) = pair(&server).await;
    a.store.disk().fail_deletes = 1;
    let unsent = &a.rig.backend.e2ee.unsent_entries;
    unsent.store(true, Ordering::SeqCst);
    assert_eq!(
        sign_out(&a, E2eeSignOut::Delete).await,
        E2eeAnswer::Underway
    );
    sleep(Duration::from_millis(500)).await;
    assert!(a.store.secret().is_some());
    unsent.store(false, Ordering::SeqCst);
    until("the keys are gone", || a.store.secret().is_none()).await;
    assert_eq!(actives(&server), 1);
}

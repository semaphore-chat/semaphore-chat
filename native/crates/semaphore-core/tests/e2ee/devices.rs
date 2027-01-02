//! My other devices: a yes and a no, the notes, leaving, starting over and the tap limit.

use super::*;
use semaphore_core::model::{E2eeAnswer, E2eeAsk, E2eeSignOut, E2eeWaiting};
use zeroize::Zeroizing;

pub(super) const SID3: &str = "5e551011-0000-4000-8000-000000000003";
pub(super) const SID4: &str = "5e551011-0000-4000-8000-000000000004";

/// Opens the question about `waiting` and presses yes on it.
pub(super) async fn yes(phone: &Phone, waiting: &E2eeWaiting, older: bool) -> E2eeAnswer {
    let core = &phone.rig.core;
    let id = waiting.id.clone();
    if core.e2ee_ask(id.clone()).await != E2eeAnswer::Taken {
        return E2eeAnswer::Stale;
    }
    let question = core.e2ee().question.expect("a question");
    assert_eq!(question.device, id);
    core.e2ee_yes(id, question.revision, older).await
}

pub(super) async fn sign_out(phone: &Phone, choice: E2eeSignOut) -> E2eeAnswer {
    phone.rig.core.e2ee_sign_out(choice).await
}

pub(super) async fn start_over(phone: &Phone, password: &str) -> E2eeAnswer {
    let password = Zeroizing::new(password.to_owned());
    phone.rig.core.e2ee_start_over(Some(password)).await
}

pub(super) async fn close_question(phone: &Phone) -> E2eeAnswer {
    let core = &phone.rig.core;
    let question = core.e2ee().question.expect("a question");
    core.e2ee_close_question(question.device, question.revision)
        .await
}

/// The one waiting device this one asks about, with its session's name.
pub(super) async fn waiting(phone: &Phone) -> E2eeWaiting {
    phone.nudge();
    until("a device waits", || {
        phone
            .rig
            .core
            .e2ee()
            .waiting
            .first()
            .is_some_and(|w| w.name.is_some())
    })
    .await;
    phone.rig.core.e2ee().waiting[0].clone()
}

/// A listed device and one that waits.
pub(super) async fn two(server: &Arc<Server>) -> (Phone, Phone) {
    let a = Phone::start(server, &Store::new(server), SID).await;
    a.phase(E2eePhase::Listed).await;
    let b = Phone::start(server, &Store::new(server), SID2).await;
    b.phase(E2eePhase::Waiting).await;
    (a, b)
}

/// Two listed devices.
pub(super) async fn pair(server: &Arc<Server>) -> (Phone, Phone) {
    let (a, b) = two(server).await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    hours().await;
    (a, b)
}

pub(super) fn entries(server: &Server) -> u32 {
    server.list(USER).unwrap().number()
}

pub(super) fn actives(server: &Server) -> usize {
    server.list(USER).unwrap().active().len()
}

pub(super) fn notes(server: &Server) -> usize {
    server.rows.lock().unwrap().notes.len()
}

pub(super) fn alive(server: &Server, sid: &str) -> bool {
    server
        .rows
        .lock()
        .unwrap()
        .sessions
        .iter()
        .any(|s| s == sid)
}

pub(super) fn state_of(store: &Store) -> Value {
    let file = store.file().unwrap();
    serde_json::from_str(file["state"].as_str().unwrap()).unwrap()
}

fn quiet(server: &Server) -> impl Future<Output = ()> {
    let before = server.calls();
    async move {
        hours().await;
        assert_eq!(server.calls(), before, "{:?}", journal(server));
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_adds_the_device_and_it_takes_its_note() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    assert_eq!(asked.ask, E2eeAsk::Ask);
    assert_eq!(asked.session_id.as_deref(), Some(SID2));
    assert_eq!(asked.name, Some(format!("Device {SID2}")));
    assert!(asked.signed_in_at_ms.is_some());

    server.hold("add_entries");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    assert!(a.rig.core.e2ee().waiting.is_empty());
    until("sent", || server.count("add_entries") == 1).await;
    // Stored before the entry is sent.
    assert!(state_of(&a.store)["own"]["adding"].get(&asked.id).is_some());
    server.release("add_entries");
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    until("the note is written", || notes(&server) == 1).await;
    until("and taken", || {
        state_of(&b.store)["own"]["awaits_note"] == false
    })
    .await;
    assert_eq!(entries(&server), 2);
    assert_eq!(b.rig.core.e2ee().devices.len(), 2);
    assert_eq!(b.store.keys_made(), 1);
    quiet(&server).await;
}

#[tokio::test(start_paused = true)]
async fn a_yes_goes_only_to_the_keys_that_were_shown() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    let core = &a.rig.core;
    assert_eq!(core.e2ee_ask(asked.id.clone()).await, E2eeAnswer::Taken);
    let revision = core.e2ee().question.unwrap().revision;
    let other = core.e2ee_yes(asked.id.clone(), revision + 1, false).await;
    assert_eq!(other, E2eeAnswer::Stale);
    // Signed out since it was shown.
    server.rows.lock().unwrap().sessions.retain(|s| s != SID2);
    let gone = core.e2ee_yes(asked.id.clone(), revision, false).await;
    assert_eq!(gone, E2eeAnswer::Stale);
    hours().await;
    assert_eq!(server.count("add_entries"), 0);
    assert_eq!(entries(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn taps_on_one_or_two_devices_at_once_add_once() {
    let server = server();
    let (a, b) = pair(&server).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let (on_a, on_b) = (waiting(&a).await, waiting(&b).await);
    server.hold("add_entries");
    let answers = tokio::join!(
        yes(&a, &on_a, false),
        yes(&a, &on_a, false),
        yes(&b, &on_b, false)
    );
    // Whichever press came second found the question busy.
    let on_a = [answers.0, answers.1];
    assert!(on_a.contains(&E2eeAnswer::Taken), "{on_a:?}");
    assert_eq!(answers.2, E2eeAnswer::Taken);
    until("both send", || server.count("add_entries") >= 3).await;
    server.release("add_entries");
    c.nudge();
    c.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(entries(&server), 3);
    assert_eq!(actives(&server), 3);
    assert_eq!(notes(&server), 2);
    quiet(&server).await;
}

#[tokio::test(start_paused = true)]
async fn lost_answers_make_no_second_entry_and_no_second_note() {
    for (op, lost) in [("add_entries", 1), ("put_note", 1), ("put_note", 3)] {
        let server = server();
        let (a, b) = two(&server).await;
        let asked = waiting(&a).await;
        server.lose(op, lost);
        assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
        hours().await;
        b.nudge();
        b.phase(E2eePhase::Listed).await;
        hours().await;
        assert_eq!(entries(&server), 2, "{op}");
        assert_eq!(notes(&server), 1, "{op}");
        assert_eq!(state_of(&a.store)["todo"], json!([]), "{op}");
        quiet(&server).await;
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_stopped_after_the_yes_goes_on_where_it_was() {
    for op in ["add_entries", "put_note"] {
        let server = server();
        let (a, b) = two(&server).await;
        let asked = waiting(&a).await;
        server.hold(op);
        assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
        until("sent", || server.count(op) == 1).await;
        let store = a.store.clone();
        a.stop().await;
        server.release(op);
        let _a = Phone::start(&server, &store, SID).await;
        hours().await;
        b.nudge();
        b.phase(E2eePhase::Listed).await;
        assert_eq!((entries(&server), notes(&server)), (2, 1), "{op}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_conflict_that_stays_is_tried_at_the_pauses_only() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("add_entries", 409, "CONFLICT");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    hours().await;
    let tries = server.count("add_entries");
    assert!((2..=8).contains(&tries), "{tries}");
    assert_eq!(entries(&server), 1);
    quiet(&server).await;
}

#[tokio::test(start_paused = true)]
async fn a_note_goes_only_to_a_device_still_on_the_list() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("put_note", 503, "BUSY");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("the note is tried", || server.count("put_note") == 1).await;
    b.stop().await;
    let mut list = server.list(USER).unwrap();
    let subject = *list.active().last().unwrap();
    let seed = a.store.secret().unwrap();
    let seed = seed.split(';').nth(2).unwrap();
    let seed: [u8; 64] = from_base64url(seed).unwrap()[..].try_into().unwrap();
    let key = SigningKey::from_seed(seed[..32].try_into().unwrap());
    list.append_remove(&key, subject, &[]).unwrap();
    server.put_list(USER, &list);
    server.allow("put_note");
    hours().await;
    assert_eq!(server.count("put_note"), 1);
    assert_eq!(notes(&server), 0);
}

#[tokio::test(start_paused = true)]
async fn a_no_during_the_look_wins() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    // The yes asks for the sessions, then the look before the entry does.
    server.hold_after("sessions", 1);
    let looks = server.count("sessions") + 2;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("the look", || server.count("sessions") == looks).await;
    assert_eq!(
        a.rig.core.e2ee_no(asked.id.clone()).await,
        E2eeAnswer::Taken
    );
    server.release("sessions");
    hours().await;
    assert_eq!(server.count("add_entries"), 0);
    assert!(!alive(&server, SID2));
    assert!(a.rig.core.e2ee().waiting.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_session_ended_before_the_post_is_not_added() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.hold_after("sessions", 1);
    let looks = server.count("sessions") + 2;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("the look", || server.count("sessions") == looks).await;
    server.rows.lock().unwrap().sessions.retain(|s| s != SID2);
    server.release("sessions");
    hours().await;
    assert_eq!(server.count("add_entries"), 0);
    assert_eq!(state_of(&a.store)["own"]["adding"], json!({}));
}

#[tokio::test(start_paused = true)]
async fn a_no_without_the_server_is_carried_out_later() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("me", 503, "BUSY");
    assert_eq!(a.rig.core.e2ee_no(asked.id).await, E2eeAnswer::Taken);
    hours().await;
    assert!(alive(&server, SID2));
    server.allow("me");
    a.nudge();
    hours().await;
    assert!(!alive(&server, SID2));
    assert!(alive(&server, SID));
}

#[tokio::test(start_paused = true)]
async fn a_tap_given_up_at_its_limit_is_never_done() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.hold("me");
    let core = a.rig.core.clone();
    let started = tokio::time::Instant::now();
    let slow = || yes(&a, &asked, false);
    let no = async {
        sleep(Duration::from_millis(1)).await;
        core.e2ee_no(asked.id.clone()).await
    };
    let (one, two, three, no) = tokio::join!(slow(), slow(), slow(), no);
    assert_eq!([one, two, three, no], [E2eeAnswer::Failed; 4]);
    assert!(started.elapsed() <= Duration::from_secs(13));
    server.release("me");
    hours().await;
    assert_eq!(server.count("end_session"), 0);
    assert_eq!(server.count("add_entries"), 0);
    assert!(alive(&server, SID2));
}

#[tokio::test(start_paused = true)]
async fn signing_out_takes_this_device_off_and_deletes_its_keys() {
    let server = server();
    let (a, b) = pair(&server).await;
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    assert_eq!((entries(&server), actives(&server)), (3, 1));
    assert!(a.store.secret().is_none() && a.store.file().is_none());
    let lines = journal(&server);
    let sent = lines.iter().rposition(|l| l == "call add_entries").unwrap();
    assert!(sent < first(&server, "secret.delete"));
    assert_eq!(a.store.keys_made(), 1);
    hours().await;
    assert_eq!(a.store.keys_made(), 1, "no new keys in this session");
    assert!(b.store.secret().is_some());
    assert_eq!(b.rig.core.e2ee().phase, E2eePhase::Listed);
}

#[tokio::test(start_paused = true)]
async fn the_last_device_is_asked_and_the_choice_is_done() {
    let server = server();
    let a = Phone::start(&server, &Store::new(&server), SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    let (secret, state) = (a.store.secret(), state_of(&a.store));
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::LastDevice);
    assert_eq!(sign_out(&a, E2eeSignOut::Keep).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(a.store.secret(), secret);
    for part in ["own", "todo"] {
        assert_eq!(state_of(&a.store)[part], state[part], "nothing changed");
    }
    assert_eq!(server.count("add_entries"), 0);
    assert_eq!(sign_out(&a, E2eeSignOut::Delete).await, E2eeAnswer::Taken);
    assert!(a.store.secret().is_none() && a.store.file().is_none());
    assert_eq!(actives(&server), 0);
}

#[tokio::test(start_paused = true)]
async fn signing_out_goes_by_a_list_read_now() {
    let server = server();
    let (a, b) = pair(&server).await;
    // B leaves, and A has not heard.
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::LastDevice);
    assert!(a.store.secret().is_some());
}

#[tokio::test(start_paused = true)]
async fn with_the_server_out_of_reach_the_keys_stay_unless_deleting_was_chosen() {
    let server = server();
    let (a, b) = pair(&server).await;
    server.hold("me");
    let started = tokio::time::Instant::now();
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    assert!(started.elapsed() <= Duration::from_secs(6));
    assert!(a.store.secret().is_some());
    assert_eq!(sign_out(&b, E2eeSignOut::Delete).await, E2eeAnswer::Taken);
    assert!(b.store.secret().is_none());
    server.release("me");
    assert_eq!(server.count("add_entries"), 1, "the yes's entry only");
}

#[tokio::test(start_paused = true)]
async fn two_devices_signing_out_at_once_leave_one_with_its_keys() {
    let server = server();
    let (a, b) = pair(&server).await;
    server.hold("add_entries");
    let release = async {
        until("both send", || server.count("add_entries") == 3).await;
        server.release("add_entries");
    };
    let (one, two, ()) = tokio::join!(
        sign_out(&a, E2eeSignOut::Ask),
        sign_out(&b, E2eeSignOut::Ask),
        release
    );
    let mut answers = [(one, &a), (two, &b)];
    answers.sort_by_key(|(answer, _)| *answer != E2eeAnswer::Taken);
    assert_eq!(answers[0].0, E2eeAnswer::Taken);
    assert_eq!(answers[1].0, E2eeAnswer::LastDevice);
    assert!(answers[0].1.store.secret().is_none());
    assert!(answers[1].1.store.secret().is_some());
    assert_eq!(actives(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_removal_whose_answer_is_lost_is_read_before_going_on() {
    let server = server();
    let (a, _b) = pair(&server).await;
    server.lose("add_entries", 1);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!((entries(&server), actives(&server)), (3, 1));
    assert!(a.store.secret().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_refused_removal_keeps_the_keys() {
    let server = server();
    let (a, _b) = pair(&server).await;
    server.refuse("add_entries", 409, "CONFLICT");
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    assert!(a.store.secret().is_some());
    assert_eq!(server.count("add_entries"), 3);
}

#[tokio::test(start_paused = true)]
async fn older_messages_still_to_be_sent_ask_first() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    // The server does not give the keys that are missing, so they stay to be sent.
    server.refuse("missing", 503, "BUSY");
    assert_eq!(yes(&a, &asked, true).await, E2eeAnswer::Taken);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(
        sign_out(&a, E2eeSignOut::Ask).await,
        E2eeAnswer::SendingHistory
    );
    assert!(a.store.secret().is_some());
    assert_eq!(actives(&server), 2);
}

#[tokio::test(start_paused = true)]
async fn a_device_stopped_by_a_start_over_elsewhere_asks_first() {
    let server = server();
    let a = Phone::start(&server, &Store::new(&server), SID).await;
    a.phase(E2eePhase::Listed).await;
    let generation = server.list(USER).unwrap().generation() + 1;
    let list = List::start(user_bytes(USER), generation, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(USER, &list);
    a.nudge();
    a.phase(E2eePhase::Stopped(E2eeStopped::StartedOver)).await;
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::LastDevice);
    assert!(a.store.secret().is_some());
}

#[tokio::test(start_paused = true)]
async fn starting_over_needs_the_password_and_lists_this_device_alone() {
    let server = server();
    let (a, b) = two(&server).await;
    server.rows.lock().unwrap().sealed = true;
    assert_eq!(
        b.rig.core.e2ee_start_over(None).await,
        E2eeAnswer::NeedsProof { warn: true }
    );
    assert_eq!(start_over(&a, PASSWORD).await, E2eeAnswer::Stale);
    assert_eq!(start_over(&b, PASSWORD).await, E2eeAnswer::Taken);
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!((entries(&server), actives(&server)), (1, 1));
    assert!(!alive(&server, SID));
    assert_eq!(server.count("create_list"), 2);
    // Its earlier key is kept for reading.
    let secret = b.store.secret().unwrap();
    assert_eq!(
        secret.split(';').count(),
        4,
        "keys that were never listed are not kept"
    );
    assert_eq!(b.store.file().unwrap()["registered"]["session"], SID2);
}

#[tokio::test(start_paused = true)]
async fn a_wrong_password_leaves_the_device_waiting_for_a_yes() {
    let server = server();
    let (a, b) = two(&server).await;
    assert_eq!(start_over(&b, "no").await, E2eeAnswer::WrongPassword);
    b.phase(E2eePhase::Waiting).await;
    assert_eq!(state_of(&b.store)["own"]["starting"], Value::Null);
    hours().await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    assert_eq!(server.count("create_list"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_start_over_with_its_answer_lost_is_read_before_it_is_answered() {
    let server = server();
    let (_a, b) = two(&server).await;
    server.lose("create_list", 1);
    assert_eq!(start_over(&b, PASSWORD).await, E2eeAnswer::Taken);
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(server.count("create_list"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_start_over_does_not_outlive_its_tap() {
    // The app ends while the list is on its way, and it never gets there.
    let server = server();
    let (_a, b) = two(&server).await;
    server.hold("create_list");
    let core = b.rig.core.clone();
    let tap = tokio::spawn(async move {
        core.e2ee_start_over(Some(Zeroizing::new(PASSWORD.into())))
            .await
    });
    until("sent", || server.count("create_list") == 2).await;
    let store = b.store.clone();
    b.stop().await;
    assert_eq!(tap.await.unwrap(), E2eeAnswer::Underway);
    assert!(state_of(&store)["own"]["starting"].is_u64());
    server.refuse("create_list", 503, "BUSY");
    server.release("create_list");
    let b = Phone::start(&server, &store, SID2).await;
    b.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_eq!(state_of(&store)["own"]["starting"], Value::Null);
    assert_eq!(server.count("create_list"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_start_over_the_server_does_not_answer_ends_in_bounded_time() {
    let server = server();
    let (_a, b) = two(&server).await;
    server.hold("create_list");
    let started = tokio::time::Instant::now();
    let answer = start_over(&b, PASSWORD).await;
    assert!(
        matches!(answer, E2eeAnswer::Failed | E2eeAnswer::Underway),
        "{answer:?}"
    );
    assert!(started.elapsed() <= Duration::from_secs(20));
    server.refuse("create_list", 503, "BUSY");
    server.release("create_list");
    b.phase(E2eePhase::Waiting).await;
}

#[tokio::test(start_paused = true)]
async fn without_a_running_engine_signing_out_touches_no_key() {
    let server = server();
    *server.setting.lock().unwrap() = Some(false);
    let a = Phone::start(&server, &Store::new(&server), SID).await;
    hours().await;
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    assert_eq!(sign_out(&a, E2eeSignOut::Delete).await, E2eeAnswer::Failed);
    assert_eq!(start_over(&a, PASSWORD).await, E2eeAnswer::Failed);
}

#[tokio::test(start_paused = true)]
async fn a_waiting_device_signs_out_after_reading_the_list() {
    let server = server();
    let (_a, b) = two(&server).await;
    server.refuse("me", 503, "BUSY");
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    assert!(b.store.secret().is_some());
    server.allow("me");
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    assert!(b.store.secret().is_none() && b.store.file().is_none());
    assert_eq!(server.count("add_entries"), 0);
    assert_eq!(entries(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_waiting_device_with_earlier_keys_asks_first() {
    let server = server();
    let a = Phone::start(&server, &Store::new(&server), SID).await;
    a.phase(E2eePhase::Listed).await;
    let generation = server.list(USER).unwrap().generation() + 1;
    let list = List::start(user_bytes(USER), generation, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(USER, &list);
    a.nudge();
    a.phase(E2eePhase::Stopped(E2eeStopped::StartedOver)).await;
    // Its new keys replace ones that were listed.
    assert_eq!(start_over(&a, "no").await, E2eeAnswer::WrongPassword);
    a.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::LastDevice);
    assert!(a.store.secret().is_some());
}

#[tokio::test(start_paused = true)]
async fn deleting_cut_short_is_finished_by_the_engine() {
    let server = server();
    let (a, _b) = pair(&server).await;
    // The choice is stored, the next save fails.
    a.store.disk().fail_removed_after = Some(1);
    assert_eq!(
        sign_out(&a, E2eeSignOut::Delete).await,
        E2eeAnswer::Underway
    );
    a.phase(E2eePhase::Stopped(E2eeStopped::Removed)).await;
    until("it is finished", || a.store.file().is_none()).await;
    assert!(a.store.secret().is_none());
    assert_eq!((entries(&server), actives(&server)), (3, 1));
    assert!(!alive(&server, SID));
    assert_eq!(a.store.keys_made(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_own_session_ended_with_its_answer_lost_counts_as_ended() {
    let server = server();
    let (a, b) = pair(&server).await;
    let mut list = server.list(USER).unwrap();
    let secret = b.store.secret().unwrap();
    let seed = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
    let key = SigningKey::from_seed(seed[..32].try_into().unwrap());
    let leaving = *list.active().first().unwrap();
    list.append_remove(&key, leaving, &[]).unwrap();
    server.put_list(USER, &list);
    server.lose("end_session", 1);
    a.nudge();
    until("everything is gone", || a.store.file().is_none()).await;
    assert_eq!(server.count("end_session"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_locked_store_is_asked_again_when_the_person_says_so() {
    let server = server();
    let store = Store::new(&server);
    let phone = Phone::start(&server, &store, SID).await;
    phone.phase(E2eePhase::Listed).await;
    phone.stop().await;
    store.disk().locked = true;
    let phone = Phone::start(&server, &store, SID).await;
    phone
        .phase(E2eePhase::Unavailable(E2eeUnavailable::KeysUnreadable))
        .await;
    store.disk().locked = false;
    phone.nudge();
    hours().await;
    assert_ne!(phone.rig.core.e2ee().phase, E2eePhase::Listed);
    phone.rig.core.e2ee_retry();
    phone.phase(E2eePhase::Listed).await;
}

/// The note names another person: their lists are read, and again when the server says they
/// changed.
#[tokio::test(start_paused = true)]
async fn lists_of_others_that_are_held_are_read_again_when_they_change() {
    let server = server();
    let mut mine = List::start(user_bytes(USER), 5, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(USER, &mine);
    let theirs = List::start(user_bytes(OTHER_USER), 5, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(OTHER_USER, &theirs);
    let phone = Phone::start(&server, &Store::new(&server), SID).await;
    phone.phase(E2eePhase::Waiting).await;
    let changed = || event("e2eeListChanged", json!({ "userId": OTHER_USER }));
    // Nothing is held of them yet.
    phone.rig.core.ingest(changed());
    hours().await;
    assert_eq!(server.count("lists"), 0);

    let row = server.rows.lock().unwrap().devices[0].clone();
    let sign = SignKey::new(bytes(&row["signKey"])).unwrap();
    let subject = Subject {
        sign,
        seal: SealKey::new(bytes(&row["sealKey"])).unwrap(),
        role: Role::App,
    };
    mine.append_add(&helper(), subject, bytes(&row["consent"]), &[])
        .unwrap();
    let head = theirs.head();
    let handover = semaphore_e2ee::Handover {
        left_out: 0,
        chats: Vec::new(),
        people: vec![semaphore_e2ee::NotePerson {
            user: user_bytes(OTHER_USER),
            lists: vec![semaphore_e2ee::NoteList {
                generation: head.generation,
                number: head.number,
                hash: head.hash,
            }],
        }],
    };
    let note = semaphore_e2ee::write_note(
        &mut |out: &mut [u8]| out.fill(3),
        &helper(),
        &mine,
        semaphore_e2ee::device_id(&sign),
        &handover,
    )
    .unwrap();
    server.put_list(USER, &mine);
    let id = row["id"].as_str().unwrap().to_owned();
    server
        .rows
        .lock()
        .unwrap()
        .notes
        .insert(id, semaphore_e2ee::base64url(&note));
    phone.nudge();
    phone.phase(E2eePhase::Listed).await;
    until("their lists are read", || server.count("lists") >= 1).await;
    hours().await;
    let reads = server.count("lists");
    phone.rig.core.ingest(changed());
    until("and again", || server.count("lists") > reads).await;
}

#[tokio::test(start_paused = true)]
async fn a_no_and_a_removal_are_carried_out_after_a_restart() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("me", 503, "BUSY");
    assert_eq!(a.rig.core.e2ee_no(asked.id).await, E2eeAnswer::Taken);
    let store = a.store.clone();
    a.stop().await;
    server.allow("me");
    let _a = Phone::start(&server, &store, SID).await;
    until("the session is ended", || !alive(&server, SID2)).await;
}

#[tokio::test(start_paused = true)]
async fn a_sign_out_cut_short_after_the_removal_is_finished_at_the_next_start() {
    let server = server();
    let (a, _b) = pair(&server).await;
    server.hold("add_entries");
    let core = a.rig.core.clone();
    let tap = tokio::spawn(async move { core.e2ee_sign_out(E2eeSignOut::Ask).await });
    until("sent", || server.count("add_entries") == 2).await;
    let store = a.store.clone();
    a.stop().await;
    assert_eq!(tap.await.unwrap(), E2eeAnswer::Underway);
    assert!(
        store.secret().is_some(),
        "nothing is deleted before the server has it"
    );
    // The server takes it after all.
    let mut list = server.list(USER).unwrap();
    let secret = store.secret().unwrap();
    let seed = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
    let key = SigningKey::from_seed(seed[..32].try_into().unwrap());
    let own = *list
        .active()
        .iter()
        .find(|s| s.sign == key.public())
        .unwrap();
    list.append_remove(&key, own, &[]).unwrap();
    server.put_list(USER, &list);
    server.release("add_entries");
    let _a = Phone::start(&server, &store, SID).await;
    until("finished", || store.file().is_none()).await;
    assert!(store.secret().is_none());
}

/// A server that gives an older list than it has.
#[tokio::test(start_paused = true)]
async fn an_older_list_from_the_server_makes_nothing_happen_twice() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    let old = server.rows.lock().unwrap().lists[USER].clone();
    server.hold("put_note");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("the note is on its way", || server.count("put_note") == 1).await;
    server.rows.lock().unwrap().stale = Some(old);
    server.release("put_note");
    hours().await;
    a.nudge();
    hours().await;
    // The one add, and then the same entry handed back to a server that shows it no more.
    let sent = server.rows.lock().unwrap().added.clone();
    assert!(
        (2..=15).contains(&sent.len()) && sent.iter().all(|body| *body == sent[0]),
        "{sent:?}"
    );
    assert_eq!(entries(&server), 2);
    assert_eq!(a.rig.core.e2ee().devices.len(), 2);
    // Nothing is decided on it either: the keys stay.
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    server.rows.lock().unwrap().stale = None;
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    assert_eq!((entries(&server), notes(&server)), (2, 1));
}

#[tokio::test(start_paused = true)]
async fn the_question_asks_closes_and_comes_back() {
    let server = server();
    let (a, _b) = two(&server).await;
    a.nudge();
    until("asked", || a.rig.core.e2ee().question.is_some()).await;
    let asked = a.rig.core.e2ee().question.unwrap();
    assert_eq!(asked.name, format!("Device {SID2}"));
    assert!(asked.yes.is_some() && asked.signed_in.is_some());
    assert_eq!(close_question(&a).await, E2eeAnswer::Taken);
    assert_eq!(a.rig.core.e2ee().question, None);
    a.nudge();
    hours().await;
    assert_eq!(a.rig.core.e2ee().question, None);
    assert_eq!(
        a.rig.core.e2ee_ask("nobody".into()).await,
        E2eeAnswer::Stale
    );
    assert_eq!(
        a.rig.core.e2ee_ask(asked.device.clone()).await,
        E2eeAnswer::Taken
    );
    let again = a.rig.core.e2ee().question.unwrap();
    assert!(again.revision > asked.revision);
    let old = a
        .rig
        .core
        .e2ee_yes(asked.device.clone(), asked.revision, false);
    assert_eq!(old.await, E2eeAnswer::Stale);
}

#[tokio::test(start_paused = true)]
async fn the_question_follows_a_no_to_the_end() {
    use semaphore_core::model::E2eeStep;
    for reachable in [true, false] {
        let server = server();
        let (a, _b) = two(&server).await;
        let asked = waiting(&a).await;
        if !reachable {
            server.refuse("end_session", 503, "BUSY");
        }
        assert_eq!(a.rig.core.e2ee_no(asked.id).await, E2eeAnswer::Taken);
        let step = || a.rig.core.e2ee().question.map(|q| q.step);
        let end = if reachable {
            E2eeStep::SignedOut
        } else {
            E2eeStep::SignedOutLater
        };
        until("shown", || step() == Some(end)).await;
        server.allow("end_session");
        until("signed out", || step() == Some(E2eeStep::SignedOut)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn each_device_hears_who_can_read_now_until_it_says_it_showed_it() {
    let server = server();
    let (a, b) = pair(&server).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    hours().await;
    let texts = |phone: &Phone| {
        let notices = phone.rig.core.e2ee().notices;
        notices.into_iter().map(|n| n.text).collect::<Vec<_>>()
    };
    // No notice before the new device's name is there.
    server.hold("sessions");
    b.nudge();
    sleep(Duration::from_secs(1)).await;
    assert_eq!(b.rig.core.e2ee().devices[2].name, "A new device");
    assert!(texts(&b).is_empty(), "{:?}", texts(&b));
    server.release("sessions");
    hours().await;
    let ready = format!("Device {SID3} is ready");
    // Its own yes is said once, as "is ready".
    assert!(texts(&a).contains(&ready), "{:?}", texts(&a));
    assert!(
        !texts(&a)
            .iter()
            .any(|text| text.ends_with(&format!("{SID3} can read your encrypted chats now")))
    );
    let told = format!("Device {SID3} can read your encrypted chats now");
    assert_eq!(texts(&b), std::slice::from_ref(&told));
    let key = b.rig.core.e2ee().notices[0].key.clone();
    // Another device's key, also with a number this one has a notice under.
    let number = key.rsplit(':').next().unwrap();
    let foreign = format!("another:{number}");
    assert_eq!(b.rig.core.e2ee_dismiss(foreign).await, E2eeAnswer::Stale);
    assert_eq!(
        a.rig.core.e2ee_dismiss(key.clone()).await,
        E2eeAnswer::Stale
    );
    assert_eq!(
        b.rig.core.e2ee_dismiss(key.clone()).await,
        E2eeAnswer::Taken
    );
    assert!(texts(&b).is_empty());
    assert_eq!(b.rig.core.e2ee_dismiss(key).await, E2eeAnswer::Stale);
    for notice in a.rig.core.e2ee().notices {
        assert_eq!(a.rig.core.e2ee_dismiss(notice.key).await, E2eeAnswer::Taken);
    }
    assert!(texts(&a).is_empty());
    let store = b.store.clone();
    b.stop().await;
    let b = Phone::start(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert!(texts(&b).is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_view_names_devices_and_says_where_it_stands() {
    use semaphore_core::CoreEvent;
    use semaphore_core::model::ViewKey;
    let server = server();
    let (a, b) = two(&server).await;
    let view = b.rig.core.e2ee();
    assert_eq!(
        view.line.as_deref(),
        Some("Waiting for your yes on another device")
    );
    assert!(!view.can_retry);
    let changed = CoreEvent::ViewChanged {
        view: ViewKey::E2ee,
    };
    assert!(b.rig.events.0.lock().unwrap().contains(&changed));
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    hours().await;
    for row in &mut server.rows.lock().unwrap().devices {
        row["lastUsedAt"] = json!("2026-01-01T00:00:00Z");
    }
    server.rows.lock().unwrap().sessions.retain(|s| s != SID2);
    a.nudge();
    hours().await;
    let devices = a.rig.core.e2ee().devices;
    let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
    let mine = format!("Device {SID}");
    assert_eq!(names[0], mine);
    assert_eq!(names[1], "Signed-out device");
    // Also while the sessions are being read again.
    server.hold("sessions");
    a.nudge();
    sleep(Duration::from_secs(1)).await;
    assert_eq!(a.rig.core.e2ee().devices[1].name, "Signed-out device");
    assert_eq!(devices[1].last_used_at_ms, Some(1_767_225_600_000));
}

#[tokio::test(start_paused = true)]
async fn no_note_is_written_for_a_device_that_got_a_no() {
    for refusal in [None, Some((503, "BUSY")), Some((400, "BAD_REQUEST"))] {
        let server = server();
        let (a, _b) = two(&server).await;
        let asked = waiting(&a).await;
        server.hold("add_entries");
        assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
        until("sent", || server.count("add_entries") == 1).await;
        // The entry lands and its answer does not come.
        server.refuse("me", 503, "BUSY");
        server.lose("add_entries", 1);
        server.release("add_entries");
        sleep(Duration::from_millis(10)).await;
        assert_eq!(
            a.rig.core.e2ee_no(asked.id.clone()).await,
            E2eeAnswer::Taken
        );
        if let Some((status, code)) = refusal {
            server.refuse("add_entries", status, code);
        }
        server.allow("me");
        a.nudge();
        hours().await;
        assert_eq!(server.count("put_note"), 0, "{refusal:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_no_while_the_entry_is_on_its_way_reads_again_and_promises_nothing() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.hold("add_entries");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("sent", || server.count("add_entries") == 1).await;
    assert_eq!(
        a.rig.core.e2ee_no(asked.id.clone()).await,
        E2eeAnswer::Taken
    );
    server.release("add_entries");
    // No event from the server: the list is read again all the same.
    hours().await;
    assert_eq!(actives(&server), 1);
    let note = a
        .rig
        .core
        .e2ee()
        .question
        .and_then(|question| question.note);
    assert_eq!(
        note.as_deref(),
        Some(semaphore_core::e2ee::words::DENIED_PLAIN)
    );
}

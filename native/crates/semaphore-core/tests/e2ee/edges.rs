//! Signing out, a no and a start-over where the server, the session or a store changes underneath.

use super::devices::*;
use super::*;
use semaphore_core::model::{E2eeAnswer, E2eeSignOut};
use semaphore_core::model::{E2eeRecovery, E2eeRecoveryOlder};
use semaphore_core::realtime::RealtimeEvent;
use zeroize::Zeroizing;

fn session_ended(phone: &Phone) {
    phone.rig.core.ingest(RealtimeEvent::AuthLost {
        reason: Some("SESSION_REVOKED".into()),
    });
}

fn gone(store: &Store) -> bool {
    store.secret().is_none() && store.file().is_none()
}

fn signing_key(store: &Store) -> SigningKey {
    let secret = store.secret().unwrap();
    let pair = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
    SigningKey::from_seed(pair[..32].try_into().unwrap())
}

/// Changes the stored state while no engine runs.
pub(super) fn edit_state(store: &Store, edit: impl FnOnce(&mut Value)) {
    if let Some(text) = store.disk().files.values_mut().next() {
        let mut file: Value = serde_json::from_str(text).unwrap();
        let mut state: Value = serde_json::from_str(file["state"].as_str().unwrap()).unwrap();
        edit(&mut state);
        file["state"] = json!(state.to_string());
        *text = file.to_string();
    }
}

/// A list made by hand, which `phone` waits on and is then added to.
pub(super) async fn listed_by_helper(server: &Arc<Server>) -> (Phone, List) {
    let mut list = List::start(user_bytes(USER), 5, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(USER, &list);
    let phone = Phone::start(server, &Store::new(server), SID).await;
    phone.phase(E2eePhase::Waiting).await;
    let row = server.rows.lock().unwrap().devices[0].clone();
    let subject = Subject {
        sign: SignKey::new(bytes(&row["signKey"])).unwrap(),
        seal: SealKey::new(bytes(&row["sealKey"])).unwrap(),
        role: Role::App,
    };
    list.append_add(&helper(), subject, bytes(&row["consent"]), &[])
        .unwrap();
    server.put_list(USER, &list);
    phone.nudge();
    phone.phase(E2eePhase::Listed).await;
    hours().await;
    (phone, list)
}

#[tokio::test(start_paused = true)]
async fn a_device_that_is_not_signed_in_does_not_count_as_another() {
    let server = server();
    let (a, b) = pair(&server).await;
    server.rows.lock().unwrap().sessions.retain(|s| s != SID2);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::LastDevice);
    assert!(a.store.secret().is_some() && b.store.secret().is_some());
    assert_eq!(actives(&server), 2);
}

#[tokio::test(start_paused = true)]
async fn an_entry_left_by_a_deleted_device_does_not_count_as_another() {
    let server = server();
    let (a, b) = pair(&server).await;
    server.refuse("add_entries", 503, "BUSY");
    assert_eq!(sign_out(&b, E2eeSignOut::Delete).await, E2eeAnswer::Taken);
    server.rows.lock().unwrap().sessions.retain(|s| s != SID2);
    server.allow("add_entries");
    a.nudge();
    hours().await;
    assert_eq!(actives(&server), 2);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::LastDevice);
    assert!(a.store.secret().is_some());
}

#[tokio::test(start_paused = true)]
async fn without_the_sessions_the_keys_stay() {
    let server = server();
    let (a, _b) = pair(&server).await;
    server.refuse("sessions", 503, "BUSY");
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    assert!(a.store.secret().is_some());
    assert_eq!(actives(&server), 2);
}

#[tokio::test(start_paused = true)]
async fn a_recovery_key_is_no_other_device() {
    let server = server();
    let (a, mut list) = listed_by_helper(&server).await;
    let recovery = SigningKey::from_seed(&[11; 32]);
    let seal = semaphore_e2ee::SealSecret::from_bytes(&[12; 32]).public();
    let consent = recovery.consent(user_bytes(USER), list.identity(), Role::Recovery, &seal);
    let subject = Subject {
        sign: recovery.public(),
        seal,
        role: Role::Recovery,
    };
    list.append_add(&helper(), subject, consent, &[]).unwrap();
    server.put_list(USER, &list);
    // Also if the server claims a session for it.
    let id = uuid::Uuid::from_bytes(*recovery.id().as_bytes()).to_string();
    {
        let mut rows = server.rows.lock().unwrap();
        rows.sessions.push(SID3.into());
        rows.devices.push(json!({
            "id": id, "userId": USER, "role": 2, "sessionId": SID3, "lastUsedAt": null,
            "signKey": "", "sealKey": "", "consent": null, "status": "listed",
        }));
    }
    // It is not drawn as a device either.
    a.nudge();
    hours().await;
    let view = a.rig.core.e2ee();
    assert!(view.devices.iter().all(|device| device.id != id));
    // Made elsewhere: what is in it is not known here.
    let on = E2eeRecovery::On {
        id,
        older: E2eeRecoveryOlder::Unknown,
        can_add_older: true,
    };
    assert_eq!(view.recovery, on);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::LastDevice);
    assert!(a.store.secret().is_some());
}

#[tokio::test(start_paused = true)]
async fn a_device_being_removed_is_no_other_device() {
    let server = server();
    let (a, b) = pair(&server).await;
    let other = b.rig.core.e2ee().device_id.unwrap();
    let generation = server.list(USER).unwrap().generation();
    let store = a.store.clone();
    a.stop().await;
    edit_state(&store, |state| {
        state["own"]["removing"] = json!([{ "device": other, "generation": generation }]);
    });
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::LastDevice);
    assert!(a.store.secret().is_some());
}

#[tokio::test(start_paused = true)]
async fn a_session_that_ends_while_leaving_does_not_stop_it() {
    let server = server();
    let (a, _b) = pair(&server).await;
    a.store.disk().slow_delete = 500;
    let core = a.rig.core.clone();
    let tap = tokio::spawn(async move { core.e2ee_sign_out(E2eeSignOut::Ask).await });
    until("off the list", || actives(&server) == 1).await;
    session_ended(&a);
    assert_eq!(tap.await.unwrap(), E2eeAnswer::Taken);
    assert!(gone(&a.store));
}

#[tokio::test(start_paused = true)]
async fn a_session_that_ends_before_the_removal_is_answered_does_not_stop_it() {
    for choice in [E2eeSignOut::Ask, E2eeSignOut::Delete] {
        let server = server();
        let (a, _b) = pair(&server).await;
        server.hold("add_entries");
        let core = a.rig.core.clone();
        let tap = tokio::spawn(async move { core.e2ee_sign_out(choice).await });
        until("sent", || server.count("add_entries") == 2).await;
        *a.rig.backend.e2ee.session.lock().unwrap() = None;
        session_ended(&a);
        sleep(Duration::from_millis(10)).await;
        server.release("add_entries");
        assert_eq!(tap.await.unwrap(), E2eeAnswer::Taken, "{choice:?}");
        assert!(gone(&a.store), "{choice:?}");
        assert_eq!(actives(&server), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_from_an_ended_session_counts_as_taken() {
    let server = server();
    let (a, _b) = pair(&server).await;
    server.lose("add_entries", 1);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    assert!(!alive(&server, SID));
    assert!(gone(&a.store));
}

#[tokio::test(start_paused = true)]
async fn a_save_that_fails_after_the_removal_is_still_under_way() {
    let server = server();
    let (a, _b) = pair(&server).await;
    a.store.disk().fail_removed_after = Some(0);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::Underway);
    assert_eq!(actives(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_second_press_after_taken_is_taken() {
    let server = server();
    let (a, _b) = pair(&server).await;
    for choice in [E2eeSignOut::Delete, E2eeSignOut::Delete, E2eeSignOut::Ask] {
        assert_eq!(sign_out(&a, choice).await, E2eeAnswer::Taken);
    }
}

#[tokio::test(start_paused = true)]
async fn the_last_device_hears_that_before_anything_about_older_messages() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("add_entries", 503, "BUSY");
    assert_eq!(yes(&a, &asked, true).await, E2eeAnswer::Taken);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::LastDevice);
}

#[tokio::test(start_paused = true)]
async fn a_note_still_owed_is_written_before_leaving() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("put_note", 503, "BUSY");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    assert!(a.store.secret().is_some());
    assert_eq!(actives(&server), 2);

    server.allow("put_note");
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    assert_eq!(notes(&server), 1);
    b.nudge();
    hours().await;
    assert_eq!(state_of(&b.store)["own"]["awaits_note"], false);
}

#[tokio::test(start_paused = true)]
async fn a_no_for_a_listed_device_takes_it_off_and_ends_its_session() {
    let server = server();
    let (a, b) = pair(&server).await;
    let own = a.rig.core.e2ee().device_id.unwrap();
    assert_eq!(a.rig.core.e2ee_no(own).await, E2eeAnswer::Stale);
    let id = b.rig.core.e2ee().device_id.unwrap();
    let before = journal(&server).len();
    assert_eq!(a.rig.core.e2ee_no(id).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(actives(&server), 1);
    assert_eq!(entries(&server), 3);
    assert!(!alive(&server, SID2) && alive(&server, SID));
    assert_eq!(a.rig.core.e2ee().devices.len(), 1);
    // Off the list before the session ends.
    let lines = journal(&server).split_off(before);
    let at = |line: &str| lines.iter().position(|l| l == line);
    assert!(
        at("call add_entries") < at("call end_session") || at("call end_session").is_none(),
        "{lines:?}"
    );
    assert_eq!(state_of(&a.store)["todo"], json!([]));
}

#[tokio::test(start_paused = true)]
async fn a_removal_of_another_device_waits_for_the_server() {
    let server = server();
    let (a, b) = pair(&server).await;
    let id = b.rig.core.e2ee().device_id.unwrap();
    server.refuse("add_entries", 503, "BUSY");
    assert_eq!(a.rig.core.e2ee_no(id).await, E2eeAnswer::Taken);
    sleep(Duration::from_secs(5)).await;
    // The session is not ended while the removal is still tried.
    assert!(alive(&server, SID2));
    assert!(a.rig.core.e2ee().devices.iter().any(|d| d.removing));
    server.allow("add_entries");
    hours().await;
    assert_eq!(actives(&server), 1);
    assert!(!alive(&server, SID2));
}

#[tokio::test(start_paused = true)]
async fn a_removal_the_server_refuses_still_ends_the_session() {
    let server = server();
    let (a, b) = pair(&server).await;
    let id = b.rig.core.e2ee().device_id.unwrap();
    server.refuse("add_entries", 400, "BAD_REQUEST");
    let sent = server.count("add_entries");
    assert_eq!(a.rig.core.e2ee_no(id).await, E2eeAnswer::Taken);
    sleep(Duration::from_secs(5)).await;
    // At once: nothing is left to wait for.
    assert!(!alive(&server, SID2));
    hours().await;
    assert_eq!(server.count("add_entries"), sent + 1);
    assert_eq!(actives(&server), 2);
    server.allow("add_entries");
    a.nudge();
    hours().await;
    assert_eq!(actives(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_no_while_the_entry_is_on_its_way_ends_the_session() {
    for lost in [false, true] {
        let server = server();
        let (a, _b) = two(&server).await;
        let asked = waiting(&a).await;
        server.hold("add_entries");
        assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
        until("sent", || server.count("add_entries") == 1).await;
        let id = asked.id.clone();
        if lost {
            // It gets there, and neither its answer nor the list can be read.
            server.refuse("me", 503, "BUSY");
            server.lose("add_entries", 1);
            server.release("add_entries");
            sleep(Duration::from_millis(10)).await;
            assert_eq!(a.rig.core.e2ee_no(id).await, E2eeAnswer::Taken);
            server.allow("me");
            a.nudge();
            hours().await;
            assert!(!alive(&server, SID2));
            assert_eq!(actives(&server), 1);
        } else {
            assert_eq!(a.rig.core.e2ee_no(id).await, E2eeAnswer::Taken);
            server.release("add_entries");
            hours().await;
            assert_eq!(actives(&server), 1);
            assert!(!alive(&server, SID2));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_device_that_owes_a_note_it_cannot_write_yet_keeps_its_keys() {
    let server = server();
    let (a, b) = two(&server).await;
    server.refuse("get_note", 503, "BUSY");
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let asked = waiting(&b).await;
    assert_eq!(yes(&b, &asked, false).await, E2eeAnswer::Taken);
    c.nudge();
    c.phase(E2eePhase::Listed).await;
    let sent = server.count("add_entries");
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    assert_eq!(server.count("add_entries"), sent);
    assert!(b.store.secret().is_some());

    // Its own note comes, and the one it owed is written after it.
    server.allow("get_note");
    b.nudge();
    until("c's note", || notes(&server) == 2).await;
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    assert!(gone(&b.store));
}

/// A delete the tap could not finish, so the engine sends the removal: the server ends the
/// session with it.
#[tokio::test(start_paused = true)]
async fn the_engines_removal_is_finished_when_the_session_ends_with_it() {
    let server = server();
    let (a, _b) = pair(&server).await;
    server.hold("add_entries");
    a.store.disk().fail_deletes = 1;
    let sent = server.count("add_entries");
    let core = a.rig.core.clone();
    // The tap's own try to tell the server is refused.
    server.release("add_entries");
    assert_eq!(
        core.e2ee_sign_out(E2eeSignOut::Delete).await,
        E2eeAnswer::Underway
    );
    server.hold("add_entries");
    until("the engine sends it", || {
        server.count("add_entries") == sent + 1
    })
    .await;
    *a.rig.backend.e2ee.session.lock().unwrap() = None;
    session_ended(&a);
    sleep(Duration::from_millis(10)).await;
    server.release("add_entries");
    until("the keys are gone", || a.store.secret().is_none()).await;
    until("and the state", || a.store.file().is_none()).await;
    assert_eq!(actives(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_to_the_engines_removal_counts_once_the_session_is_gone() {
    let server = server();
    let (a, _b) = cut_short(&server).await;
    let sent = server.count("add_entries");
    server.lose("add_entries", 1);
    until("sent", || server.count("add_entries") == sent + 1).await;
    sleep(Duration::from_millis(10)).await;
    assert!(a.store.secret().is_some());
    // The server ends the session of the device it took off.
    *a.rig.backend.e2ee.session.lock().unwrap() = None;
    let ended = tokio::time::Instant::now();
    session_ended(&a);
    until("the keys are gone", || a.store.secret().is_none()).await;
    // The first look after it says so: no further pauses are waited out.
    assert!(ended.elapsed() < Duration::from_secs(2));
    assert_eq!(actives(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_no_after_an_entry_the_server_refused_is_carried_out() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.refuse("add_entries", 429, "BUSY");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("sent", || server.count("add_entries") == 1).await;
    sleep(Duration::from_millis(10)).await;
    assert_eq!(a.rig.core.e2ee_no(asked.id).await, E2eeAnswer::Taken);
    hours().await;
    assert!(!alive(&server, SID2));
}

#[tokio::test(start_paused = true)]
async fn wrong_passwords_leave_no_keys_behind() {
    let server = server();
    let (_a, b) = two(&server).await;
    for _ in 0..18 {
        assert_eq!(start_over(&b, "no").await, E2eeAnswer::WrongPassword);
        b.phase(E2eePhase::Waiting).await;
    }
    assert_eq!(b.store.secret().unwrap().split(';').count(), 4);
    assert_eq!(start_over(&b, PASSWORD).await, E2eeAnswer::Taken);
}

#[tokio::test(start_paused = true)]
async fn a_waiting_device_signs_out_after_a_wrong_password() {
    let server = server();
    let (_a, b) = two(&server).await;
    assert_eq!(start_over(&b, "no").await, E2eeAnswer::WrongPassword);
    b.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    assert!(gone(&b.store));
}

/// With no room for another old key, a start-over ends and the device goes on as it was.
#[tokio::test(start_paused = true)]
async fn a_start_over_without_room_for_the_old_keys_is_given_up() {
    let server = server();
    let a = Phone::start(&server, &Store::new(&server), SID).await;
    a.phase(E2eePhase::Listed).await;
    let store = a.store.clone();
    a.stop().await;
    let ids: Vec<String> = (1..=16)
        .map(|n| semaphore_e2ee::base64url(&[n; 16]))
        .collect();
    for secret in store.disk().secrets.values_mut() {
        for id in &ids {
            secret.push_str(&format!(";{id}{}", semaphore_e2ee::base64url(&[3; 32])));
        }
    }
    let written: Vec<String> = (1..=16)
        .map(|n| uuid::Uuid::from_bytes([n; 16]).to_string())
        .collect();
    for text in store.disk().files.values_mut() {
        let mut file: Value = serde_json::from_str(text).unwrap();
        file["old"] = json!(written);
        *text = file.to_string();
    }
    let generation = server.list(USER).unwrap().generation() + 1;
    let list = List::start(user_bytes(USER), generation, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(USER, &list);
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Stopped(E2eeStopped::StartedOver)).await;
    assert_eq!(start_over(&a, PASSWORD).await, E2eeAnswer::Failed);
    a.phase(E2eePhase::Waiting).await;
    let registers = server.count("register");
    a.nudge();
    hours().await;
    assert!(server.count("register") > registers, "it goes on");
    assert_eq!(state_of(&store)["own"]["starting"], Value::Null);
}

#[tokio::test(start_paused = true)]
async fn a_start_over_given_up_while_its_keys_are_stored_is_not_sent() {
    let server = server();
    let (_a, b) = two(&server).await;
    b.store.slow_write.send_replace(true);
    let writes = b.store.disk().secret_writes;
    let core = b.rig.core.clone();
    let tap = tokio::spawn(async move {
        core.e2ee_start_over(Some(Zeroizing::new(PASSWORD.into())))
            .await
    });
    until("storing", || b.store.disk().secret_writes > writes).await;
    tap.abort();
    assert!(tap.await.is_err());
    b.store.slow_write.send_replace(false);
    hours().await;
    assert_eq!(server.count("create_list"), 1);
    b.phase(E2eePhase::Waiting).await;
}

#[tokio::test(start_paused = true)]
async fn a_change_of_another_list_is_read_after_a_tap_that_came_in_between() {
    let server = server();
    let (a, mine) = listed_by_helper(&server).await;
    let theirs = List::start(user_bytes(OTHER_USER), 5, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(OTHER_USER, &theirs);
    // A note names them, so their list is held.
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
    let own = signing_key(&a.store);
    let note = semaphore_e2ee::write_note(
        &mut |out: &mut [u8]| out.fill(3),
        &helper(),
        &mine,
        own.id(),
        &handover,
    )
    .unwrap();
    let id = a.rig.core.e2ee().device_id.unwrap();
    server
        .rows
        .lock()
        .unwrap()
        .notes
        .insert(id, semaphore_e2ee::base64url(&note));
    a.reconnect();
    a.nudge();
    until("their list is held", || server.count("lists") >= 1).await;
    hours().await;

    let reads = server.count("lists");
    server.hold("lists");
    a.rig
        .core
        .ingest(event("e2eeListChanged", json!({ "userId": OTHER_USER })));
    until("reading", || server.count("lists") > reads).await;
    a.rig.core.e2ee_start_over(None).await;
    server.release("lists");
    hours().await;
    assert!(server.count("lists") > reads + 1, "read again");
}

#[tokio::test(start_paused = true)]
async fn an_entry_for_other_keys_than_the_yes_was_for_is_not_sent() {
    let server = server();
    let (a, b) = two(&server).await;
    let asked = waiting(&a).await;
    // The yes reads the devices, then the look before the entry does.
    server.hold_after("me", 1);
    let looks = server.count("me") + 2;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("the look", || server.count("me") == looks).await;
    // The same device by its id, with another key to seal to.
    let seal = semaphore_e2ee::SealSecret::from_bytes(&[5; 32]).public();
    let identity = server.list(USER).unwrap().identity();
    let consent = signing_key(&b.store).consent(user_bytes(USER), identity, Role::App, &seal);
    for row in &mut server.rows.lock().unwrap().devices {
        if row["id"] == asked.id.as_str() {
            row["sealKey"] = json!(semaphore_e2ee::base64url(seal.as_bytes()));
            row["consent"] = json!(semaphore_e2ee::base64url(&consent));
        }
    }
    server.release("me");
    hours().await;
    assert_eq!(server.count("add_entries"), 0);
    assert_eq!(state_of(&a.store)["own"]["adding"], json!({}));
}

#[tokio::test(start_paused = true)]
async fn no_entry_is_sent_when_the_app_was_suspended_during_the_look() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    server.hold_after("sessions", 1);
    let looks = server.count("sessions") + 2;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("the look", || server.count("sessions") == looks).await;
    a.rig.core.suspend();
    server.release("sessions");
    hours().await;
    assert_eq!(server.count("add_entries"), 0);
    a.rig.core.resume();
    until("sent", || server.count("add_entries") == 1).await;
}

#[tokio::test(start_paused = true)]
async fn a_tap_reads_nothing_while_suspended() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    hours().await;
    a.rig.core.suspend();
    let calls = server.calls();
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Failed);
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    assert_eq!(server.calls(), calls);
}

#[tokio::test(start_paused = true)]
async fn the_entry_is_signed_on_the_list_gone_by() {
    let server = server();
    let (a, _b) = two(&server).await;
    let generation = server.list(USER).unwrap().generation();
    let other = List::start(user_bytes(USER), generation, &helper(), &helper_seal(), &[]).unwrap();
    server
        .rows
        .lock()
        .unwrap()
        .also
        .push(other.bytes().to_vec());
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(entries(&server), 2);
}

#[tokio::test(start_paused = true)]
async fn a_waiting_device_that_cannot_read_its_list_keeps_its_keys() {
    let server = server();
    let (_a, b) = two(&server).await;
    server.rows.lock().unwrap().garbled = true;
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::KeptKeys);
    assert!(b.store.secret().is_some());
}

/// The secret refuses the first delete, so the engine finishes what was chosen.
async fn cut_short(server: &Arc<Server>) -> (Phone, Phone) {
    let (a, b) = pair(server).await;
    a.store.disk().fail_deletes = 1;
    assert_eq!(
        sign_out(&a, E2eeSignOut::Delete).await,
        E2eeAnswer::Underway
    );
    assert!(a.store.secret().is_some());
    (a, b)
}

#[tokio::test(start_paused = true)]
async fn a_removal_is_tried_at_the_first_pauses_and_then_given_up() {
    let server = server();
    let (a, b) = pair(&server).await;
    server.refuse("add_entries", 409, "CONFLICT");
    a.store.disk().fail_deletes = 1;
    let started = tokio::time::Instant::now();
    assert_eq!(
        sign_out(&a, E2eeSignOut::Delete).await,
        E2eeAnswer::Underway
    );
    until("the keys are gone", || a.store.secret().is_none()).await;
    assert!(started.elapsed() < Duration::from_secs(15));
    assert_eq!(server.count("add_entries"), 1 + 4);
    drop(b);
}

#[tokio::test(start_paused = true)]
async fn a_removal_the_server_refuses_for_good_is_given_up_at_once() {
    let server = server();
    let (a, _b) = pair(&server).await;
    server.refuse("add_entries", 400, "BAD_REQUEST");
    a.store.disk().fail_deletes = 1;
    sign_out(&a, E2eeSignOut::Delete).await;
    until("the keys are gone", || a.store.secret().is_none()).await;
    assert_eq!(server.count("add_entries"), 1 + 1);
}

#[tokio::test(start_paused = true)]
async fn a_removal_cut_short_outlasts_an_answer_that_does_not_come() {
    let server = server();
    let (a, _b) = cut_short(&server).await;
    server.lose("me", 1);
    until("all gone", || a.store.file().is_none()).await;
    assert_eq!(actives(&server), 1);
}

/// The secret store never answers the delete: the account is opened again, and the server is
/// told before the keys go.
#[tokio::test(start_paused = true)]
async fn a_delete_that_hangs_is_done_again_after_the_removal() {
    let server = server();
    let (a, _b) = pair(&server).await;
    a.store.disk().hang_deletes = 1;
    let before = journal(&server).len();
    assert_eq!(
        sign_out(&a, E2eeSignOut::Delete).await,
        E2eeAnswer::Underway
    );
    until("all gone", || a.store.file().is_none()).await;
    assert!(a.store.secret().is_none());
    assert_eq!(actives(&server), 1);
    let lines = journal(&server).split_off(before);
    let at = |line: &str| lines.iter().position(|l| l == line).unwrap();
    assert!(at("call add_entries") < at("secret.delete"), "{lines:?}");
}

#[tokio::test(start_paused = true)]
async fn two_that_delete_at_once_are_both_taken_off() {
    let server = server();
    let (a, b) = pair(&server).await;
    server.hold("add_entries");
    let release = async {
        until("both send", || server.count("add_entries") == 3).await;
        server.release("add_entries");
    };
    let (one, two, ()) = tokio::join!(
        sign_out(&a, E2eeSignOut::Delete),
        sign_out(&b, E2eeSignOut::Delete),
        release
    );
    assert_eq!([one, two], [E2eeAnswer::Taken; 2]);
    assert_eq!(actives(&server), 0);
}

#[tokio::test(start_paused = true)]
async fn another_device_s_row_never_ends_my_own_session() {
    let server = server();
    let (a, _b) = two(&server).await;
    let asked = waiting(&a).await;
    for row in &mut server.rows.lock().unwrap().devices {
        if row["id"] == asked.id.as_str() {
            row["sessionId"] = json!(SID);
        }
    }
    assert_eq!(a.rig.core.e2ee_no(asked.id).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(server.count("end_session"), 0);
    assert!(alive(&server, SID));
}

#[tokio::test(start_paused = true)]
async fn a_new_sign_in_is_not_ended_for_the_one_before() {
    let server = server();
    let (a, mut list) = listed_by_helper(&server).await;
    let own = signing_key(&a.store).public();
    let subject = *list.active().iter().find(|s| s.sign == own).unwrap();
    list.append_remove(&helper(), subject, &[]).unwrap();
    server.put_list(USER, &list);
    server.refuse("end_session", 503, "BUSY");
    a.nudge();
    a.phase(E2eePhase::Stopped(E2eeStopped::Removed)).await;
    until("tried", || server.count("end_session") >= 1).await;
    let store = a.store.clone();
    a.stop().await;
    server.allow("end_session");
    let a = Phone::start(&server, &store, SID2).await;
    a.phase(E2eePhase::Waiting).await;
    hours().await;
    assert!(alive(&server, SID2));
}

#[tokio::test(start_paused = true)]
async fn a_tidy_up_of_the_secret_leaves_what_the_server_said_meanwhile() {
    let server = server();
    let a = Phone::start(&server, &Store::new(&server), SID).await;
    a.phase(E2eePhase::Listed).await;
    let store = a.store.clone();
    a.stop().await;
    // A pair no file names, which opening removes.
    let spare = semaphore_e2ee::base64url(&[4; 64]);
    for secret in store.disk().secrets.values_mut() {
        *secret = secret.replacen(";old", &format!(";{spare};old"), 1);
    }
    store.slow_write.send_replace(true);
    let reads = store.disk().secret_reads;
    let writes = store.disk().secret_writes;
    let calls = server.count("me");
    // The server answers only once the keys are in use and the secret is being written.
    server.hold("me");
    let a = Phone::start(&server, &store, SID2).await;
    until("tidying", || store.disk().secret_writes > writes).await;
    until("asked", || server.count("me") > calls).await;
    server.release("me");
    sleep(Duration::from_millis(10)).await;
    // Nothing is deleted while the secret is being written.
    assert_eq!(sign_out(&a, E2eeSignOut::Delete).await, E2eeAnswer::Failed);
    assert_eq!(state_of(&store)["own"]["status"], "listed");
    store.slow_write.send_replace(false);
    hours().await;
    assert_eq!(store.secret().unwrap().split(';').count(), 4);
    assert_eq!(store.disk().secret_reads, reads + 1, "not opened again");
    a.phase(E2eePhase::Listed).await;
}

//! The ways out: which of them the view names, and what each tap does.

use super::devices::*;
use super::history::{add_keys, id, opened_by};
use super::recovery_make::{alone, entry_of, made};
use super::recovery_use::add_device;
use super::*;
use crate::common::e2ee::user_bytes;
use semaphore_core::e2ee::words;
use semaphore_core::model::{E2eeAnswer, E2eeOlder, E2eeSignOut, E2eeWayOut};
use zeroize::Zeroizing;

const SET_UP: E2eeWayOut = E2eeWayOut::SetUpAgain {
    deletes_keys: false,
};
const DELETE_AND_SET_UP: E2eeWayOut = E2eeWayOut::SetUpAgain { deletes_keys: true };

fn ways(phone: &Phone) -> Vec<E2eeWayOut> {
    phone.rig.core.e2ee().ways_out
}

fn older(phone: &Phone) -> Option<E2eeOlder> {
    phone.rig.core.e2ee().older
}

/// Someone else starts my list over.
async fn started_over(server: &Arc<Server>, phone: &Phone) {
    let generation = server.list(USER).unwrap().generation() + 1;
    let list = List::start(user_bytes(USER), generation, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(USER, &list);
    phone.nudge();
    phone
        .phase(E2eePhase::Stopped(E2eeStopped::StartedOver))
        .await;
}

/// The server shows another list under the number mine has.
async fn forked(server: &Arc<Server>, phone: &Phone) {
    let generation = server.list(USER).unwrap().generation();
    let list = List::start(user_bytes(USER), generation, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(USER, &list);
    phone.nudge();
    phone.phase(E2eePhase::Stopped(E2eeStopped::Forked)).await;
}

/// The one device of an account, stopped, with its store.
async fn stopped_app(server: &Arc<Server>) -> Store {
    let phone = alone(server).await;
    let store = phone.store.clone();
    phone.stop().await;
    store
}

fn lose_secret(store: &Store) {
    store.disk().secrets.clear();
}

fn set_secret(store: &Store, text: &str) {
    for secret in store.disk().secrets.values_mut() {
        *secret = text.into();
    }
}

fn damage_file(store: &Store) {
    for file in store.disk().files.values_mut() {
        *file = "{".into();
    }
}

async fn open_at(server: &Arc<Server>, store: &Store, unavailable: E2eeUnavailable) -> Phone {
    let phone = Phone::start(server, store, SID).await;
    phone.phase(E2eePhase::Unavailable(unavailable)).await;
    hours().await;
    phone
}

fn old_ids(store: &Store) -> Vec<String> {
    let file = store.file().unwrap();
    serde_json::from_value(file["old"].clone()).unwrap_or_default()
}

#[tokio::test(start_paused = true)]
async fn a_waiting_device_is_offered_the_recovery_key_only_while_there_is_one() {
    let server = server();
    let (a, b) = two(&server).await;
    assert_eq!(ways(&b), [E2eeWayOut::StartOver]);
    assert!(ways(&a).is_empty());
    made(&a).await;
    b.nudge();
    hours().await;
    assert_eq!(
        ways(&b),
        [E2eeWayOut::UseRecoveryKey, E2eeWayOut::StartOver]
    );
}

#[tokio::test(start_paused = true)]
async fn that_was_me_gets_new_keys_and_keeps_the_old_ones() {
    let server = server();
    let a = alone(&server).await;
    let before = id(&a);
    assert_eq!(a.rig.core.e2ee_that_was_me().await, E2eeAnswer::Stale);
    started_over(&server, &a).await;
    assert_eq!(ways(&a), [E2eeWayOut::ThatWasMe, E2eeWayOut::StartOver]);
    assert_eq!((a.store.keys_made(), a.store.secret().is_some()), (1, true));
    assert_eq!(a.rig.core.e2ee_that_was_me().await, E2eeAnswer::Taken);
    a.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_ne!(id(&a), before);
    assert_eq!(old_ids(&a.store), [before]);
}

#[tokio::test(start_paused = true)]
async fn an_app_that_ends_after_that_was_me_goes_on_to_wait() {
    // The keys could not be stored before the app ended.
    let server = server();
    let a = alone(&server).await;
    started_over(&server, &a).await;
    a.store.slow_write.send_replace(true);
    assert_eq!(a.rig.core.e2ee_that_was_me().await, E2eeAnswer::Taken);
    let store = a.store.clone();
    let before = id(&a);
    a.stop().await;
    store.slow_write.send_replace(false);
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_ne!(id(&a), before);
    assert_eq!(old_ids(&store), [before]);
}

#[tokio::test(start_paused = true)]
async fn lists_that_do_not_agree_are_settled_by_the_tap_for_what_was_shown() {
    let server = server();
    let a = alone(&server).await;
    forked(&server, &a).await;
    assert_eq!(
        ways(&a),
        [E2eeWayOut::UseServerDevices, E2eeWayOut::StartOver]
    );
    let seen = a.rig.core.e2ee().doubt.expect("what is shown");
    // The server shows something else before the tap.
    let generation = server.list(USER).unwrap().generation();
    let other = SigningKey::from_seed(&[8; 32]);
    let list = List::start(user_bytes(USER), generation, &other, &helper_seal(), &[]).unwrap();
    server.put_list(USER, &list);
    let stale = a.rig.core.e2ee_use_server_devices(seen).await;
    assert_eq!(stale, E2eeAnswer::Stale);
    hours().await;
    assert_eq!(
        a.rig.core.e2ee().phase,
        E2eePhase::Stopped(E2eeStopped::Forked)
    );
    assert_eq!(a.store.keys_made(), 1);
    let seen = a.rig.core.e2ee().doubt.expect("what is shown now");
    let taken = a.rig.core.e2ee_use_server_devices(seen).await;
    assert_eq!(taken, E2eeAnswer::Taken);
    a.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_eq!(a.rig.core.e2ee().doubt, None);
    assert_eq!(a.rig.core.e2ee().ways_out, [E2eeWayOut::StartOver]);
}

#[tokio::test(start_paused = true)]
async fn an_account_without_a_password_starts_over_in_a_browser() {
    let server = server();
    let (_a, b) = two(&server).await;
    for (password, passwords_on, answer) in [
        (false, true, E2eeAnswer::StartOverInBrowser),
        (true, false, E2eeAnswer::StartOverInBrowser),
        (true, true, E2eeAnswer::NeedsProof { warn: false }),
    ] {
        let w3 = &b.rig.backend.w3;
        w3.answer("sign_in_methods", methods(password, passwords_on));
        assert_eq!(b.rig.core.e2ee_start_over(None).await, answer);
    }
    let w3 = &b.rig.backend.w3;
    let away = unparsed_error(0, "no answer");
    w3.fail_next("sign_in_methods", away);
    let failed = b.rig.core.e2ee_start_over(None).await;
    assert_eq!(failed, E2eeAnswer::Failed);
    assert_eq!(server.count("create_list"), 1);
}

#[tokio::test(start_paused = true)]
async fn keys_that_are_gone_are_set_up_again_beside_what_is_stored() {
    let server = server();
    let store = stopped_app(&server).await;
    lose_secret(&store);
    let a = open_at(&server, &store, E2eeUnavailable::KeysMissing).await;
    assert_eq!(ways(&a), [SET_UP]);
    assert_eq!((store.keys_made(), store.secret()), (1, None));
    assert_eq!(a.rig.core.e2ee_set_up_again().await, E2eeAnswer::Taken);
    a.phase(E2eePhase::Waiting).await;
    assert_eq!(store.keys_made(), 2);
    assert!(store.file().unwrap()["state"].is_string());
}

#[tokio::test(start_paused = true)]
async fn a_store_that_is_locked_or_newer_offers_nothing_destructive() {
    let server = server();
    let store = stopped_app(&server).await;
    let secret = store.secret().unwrap();
    for newer in [false, true] {
        if newer {
            set_secret(&store, "2;what");
        } else {
            store.disk().locked = true;
        }
        let a = Phone::start(&server, &store, SID).await;
        hours().await;
        for _ in 0..3 {
            a.rig.core.e2ee_retry();
            hours().await;
            assert!(ways(&a).is_empty(), "{newer}: {:?}", ways(&a));
        }
        let tapped = a.rig.core.e2ee_set_up_again().await;
        assert_eq!(tapped, E2eeAnswer::Failed, "{newer}");
        a.stop().await;
        store.disk().locked = false;
        assert!(store.file().is_some());
    }
    assert_ne!(store.secret(), Some(secret));
    assert_eq!(store.secret().as_deref(), Some("2;what"));
}

#[tokio::test(start_paused = true)]
async fn keys_that_never_read_are_deleted_only_after_trying_again() {
    let server = server();
    let store = stopped_app(&server).await;
    set_secret(&store, "1;nothing");
    let a = open_at(&server, &store, E2eeUnavailable::KeysUnreadable).await;
    assert!(ways(&a).is_empty());
    assert_eq!(a.rig.core.e2ee_set_up_again().await, E2eeAnswer::Failed);
    a.nudge();
    hours().await;
    assert!(ways(&a).is_empty());
    a.rig.core.e2ee_retry();
    until("offered", || ways(&a) == [DELETE_AND_SET_UP]).await;
    assert_eq!(store.secret().as_deref(), Some("1;nothing"));
    assert_eq!(a.rig.core.e2ee_set_up_again().await, E2eeAnswer::Taken);
    a.phase(E2eePhase::Waiting).await;
    assert_eq!(store.keys_made(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_damaged_file_is_replaced_and_the_keys_stay_for_older_messages() {
    let server = server();
    let store = stopped_app(&server).await;
    let secret = store.secret().unwrap();
    damage_file(&store);
    let a = open_at(&server, &store, E2eeUnavailable::StateDamaged).await;
    assert_eq!(ways(&a), [SET_UP]);
    assert_eq!(store.secret(), Some(secret));
    assert_eq!(a.rig.core.e2ee_set_up_again().await, E2eeAnswer::Taken);
    a.phase(E2eePhase::Waiting).await;
    assert_eq!(store.keys_made(), 2);
    assert_eq!(old_ids(&store).len(), 1);
    assert_eq!(store.file().unwrap()["reseal_old"], true);
}

/// A second device that lost its file, set itself up again and was let in, with 3 messages
/// sealed only to its earlier keys. Nothing of those is moved while `held` is.
async fn set_up_and_let_in(server: &Arc<Server>, held: &'static str) -> (Phone, Phone, String) {
    let (a, b) = pair(server).await;
    let before = id(&b);
    add_keys(server, &before, 3, None);
    let store = b.store.clone();
    b.stop().await;
    store.disk().files.clear();
    let b = Phone::start(server, &store, SID2).await;
    b.phase(E2eePhase::Unavailable(E2eeUnavailable::StateMissing))
        .await;
    assert_eq!(ways(&b), [SET_UP]);
    assert_eq!(b.rig.core.e2ee_set_up_again().await, E2eeAnswer::Taken);
    b.phase(E2eePhase::Waiting).await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    server.hold(held);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    hours().await;
    (a, b, before)
}

#[tokio::test(start_paused = true)]
async fn older_messages_move_to_the_new_keys_before_the_old_entry_can_go() {
    let server = server();
    let (_a, b, before) = set_up_and_let_in(&server, "keys").await;
    assert_eq!(older(&b), Some(E2eeOlder::Moving));
    let removed = b.rig.core.e2ee_no(before.clone()).await;
    assert_eq!(removed, E2eeAnswer::StillMoving);
    let row = super::history::row(&b, &before);
    assert_eq!(row.note.as_deref(), Some(words::OLDER_MOVING));
    let signed_out = sign_out(&b, E2eeSignOut::Ask).await;
    assert_eq!(signed_out, E2eeAnswer::SendingHistory);
    assert_eq!(opened_by(&server, &b), 0);
    server.release("keys");
    b.nudge();
    hours().await;
    assert_eq!(opened_by(&server, &b), 3);
    assert_eq!(
        older(&b),
        Some(E2eeOlder::Back {
            some_missing: false
        })
    );
    assert_eq!(b.store.file().unwrap().get("reseal_old"), None);
    assert_eq!(b.rig.core.e2ee_no(before).await, E2eeAnswer::Taken);
}

#[tokio::test(start_paused = true)]
async fn an_app_that_ends_while_older_messages_move_goes_on() {
    for held in ["missing", "keys", "post_seals"] {
        let server = server();
        let (_a, b, _) = set_up_and_let_in(&server, held).await;
        let store = b.store.clone();
        b.stop().await;
        server.release(held);
        let b = Phone::start(&server, &store, SID2).await;
        b.phase(E2eePhase::Listed).await;
        hours().await;
        assert_eq!(opened_by(&server, &b), 3, "{held}");
        assert_eq!(store.file().unwrap().get("reseal_old"), None, "{held}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_key_that_holds_older_messages_is_offered_and_warned_about() {
    let server = server();
    let a = alone(&server).await;
    let key = made(&a).await;
    hours().await;
    let store = a.store.clone();
    a.stop().await;
    for text in store.disk().files.values_mut() {
        let mut file: Value = serde_json::from_str(text).unwrap();
        file["reseal"] = json!(entry_of(&key));
        *text = file.to_string();
    }
    server.hold("missing");
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    assert_eq!(older(&a), Some(E2eeOlder::NeedsRecoveryKey));
    assert_eq!(ways(&a), [E2eeWayOut::UseRecoveryKey]);
}

#[tokio::test(start_paused = true)]
async fn a_listed_device_in_doubt_can_take_the_servers_devices() {
    let server = server();
    let store = stopped_app(&server).await;
    super::edges::edit_state(&store, |state| {
        state["people"][USER]["claims_over"] = json!(true);
    });
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(ways(&a), [E2eeWayOut::UseServerDevices]);
    let seen = a.rig.core.e2ee().doubt.expect("what is shown");
    let other = a.rig.core.e2ee_use_server_devices("[]".into()).await;
    assert_eq!(other, E2eeAnswer::Stale);
    assert_eq!(
        a.rig.core.e2ee_use_server_devices(seen).await,
        E2eeAnswer::Taken
    );
    hours().await;
    assert!(ways(&a).is_empty());
    assert_eq!(a.rig.core.e2ee().doubt, None);
}

#[tokio::test(start_paused = true)]
async fn an_old_entry_taken_off_elsewhere_ends_the_moving() {
    let server = server();
    let (a, b, before) = set_up_and_let_in(&server, "keys").await;
    a.nudge();
    hours().await;
    assert_eq!(a.rig.core.e2ee_no(before).await, E2eeAnswer::Taken);
    hours().await;
    server.release("keys");
    b.nudge();
    hours().await;
    assert_eq!(older(&b), Some(E2eeOlder::Back { some_missing: true }));
    assert_eq!(b.store.file().unwrap().get("reseal_old"), None);
}

#[tokio::test(start_paused = true)]
async fn an_entry_still_being_moved_from_is_not_taken_off_to_make_room() {
    let server = server();
    let (a, b, before) = set_up_and_let_in(&server, "keys").await;
    a.nudge();
    hours().await;
    let key = made(&a).await;
    b.nudge();
    hours().await;
    let typed = Zeroizing::new(key);
    let answer = b.rig.core.e2ee_recover(typed, Some(before)).await;
    assert_eq!(answer, E2eeAnswer::StillMoving);
}

/// A second device that lost its file and set itself up again, and waits: its earlier entry is
/// still on the list. With my recovery key.
async fn set_up_and_waiting(server: &Arc<Server>) -> (Phone, Phone, String, String) {
    let (a, b) = pair(server).await;
    let key = made(&a).await;
    hours().await;
    let before = id(&b);
    let store = b.store.clone();
    b.stop().await;
    store.disk().files.clear();
    let b = Phone::start(server, &store, SID2).await;
    b.phase(E2eePhase::Unavailable(E2eeUnavailable::StateMissing))
        .await;
    assert_eq!(b.rig.core.e2ee_set_up_again().await, E2eeAnswer::Taken);
    b.phase(E2eePhase::Waiting).await;
    hours().await;
    (a, b, before, key)
}

#[tokio::test(start_paused = true)]
async fn a_waiting_device_says_why_its_earlier_entry_stays() {
    let server = server();
    let (_a, b, before, key) = set_up_and_waiting(&server).await;
    let row = super::history::row(&b, &before);
    assert_eq!(row.note.as_deref(), Some(words::OLDER_MOVE_WAITS));
    let removed = b.rig.core.e2ee_no(before.clone()).await;
    assert_eq!(removed, E2eeAnswer::StillMoving);
    let typed = Zeroizing::new(key);
    let answer = b.rig.core.e2ee_recover(typed, Some(before)).await;
    assert_eq!(answer, E2eeAnswer::StillMoving);
}

#[tokio::test(start_paused = true)]
async fn an_old_entry_taken_off_while_this_device_waits_is_said_once_let_in() {
    let server = server();
    let (a, b, before, _) = set_up_and_waiting(&server).await;
    a.nudge();
    hours().await;
    assert_eq!(a.rig.core.e2ee_no(before).await, E2eeAnswer::Taken);
    hours().await;
    b.nudge();
    hours().await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(older(&b), Some(E2eeOlder::Back { some_missing: true }));
}

#[tokio::test(start_paused = true)]
async fn keys_that_fail_for_good_beside_a_damaged_file_are_offered_in_the_end() {
    let server = server();
    let store = stopped_app(&server).await;
    damage_file(&store);
    store.disk().broken = true;
    let secret = store.secret();
    let a = open_at(&server, &store, E2eeUnavailable::StateDamaged).await;
    assert_eq!(a.rig.core.e2ee_set_up_again().await, E2eeAnswer::Taken);
    a.phase(E2eePhase::Unavailable(E2eeUnavailable::KeysUnreadable))
        .await;
    assert_eq!(store.secret(), secret);
    a.rig.core.e2ee_retry();
    until("offered", || ways(&a) == [DELETE_AND_SET_UP]).await;
    assert_eq!(a.rig.core.e2ee_set_up_again().await, E2eeAnswer::Taken);
    a.phase(E2eePhase::Waiting).await;
}

#[tokio::test(start_paused = true)]
async fn an_app_that_ends_after_taking_the_servers_devices_goes_on_to_wait() {
    // The new keys could not be stored before the app ended.
    let server = server();
    let a = alone(&server).await;
    forked(&server, &a).await;
    let seen = a.rig.core.e2ee().doubt.expect("what is shown");
    a.store.slow_write.send_replace(true);
    let taken = a.rig.core.e2ee_use_server_devices(seen).await;
    assert_eq!(taken, E2eeAnswer::Taken);
    let store = a.store.clone();
    let before = id(&a);
    a.stop().await;
    store.slow_write.send_replace(false);
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_ne!(id(&a), before);
    assert_eq!(old_ids(&store), [before]);
}

#[tokio::test(start_paused = true)]
async fn a_list_in_doubt_does_not_end_the_moving() {
    let server = server();
    let (_a, b, _) = set_up_and_let_in(&server, "keys").await;
    // The list no longer names the earlier entry, and this device does not go by it.
    started_over(&server, &b).await;
    assert_eq!(b.store.file().unwrap()["reseal_old"], true);
}

#[tokio::test(start_paused = true)]
async fn the_moving_is_not_called_done_on_a_list_in_doubt() {
    let server = server();
    let (a, b, _) = set_up_and_let_in(&server, "keys").await;
    let secret = a.store.secret().unwrap();
    let both = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
    let signer = SigningKey::from_seed(both[..32].try_into().unwrap());
    // Two lists that go on from the same one in different ways.
    let branch = |seed| {
        let mut list = server.list(USER).unwrap();
        add_device(&mut list, &signer, seed);
        list
    };
    let (mine, other) = (branch(77), branch(78));
    server.put_list(USER, &mine);
    server.hold("seals");
    let posts = server.count("seals");
    server.release("keys");
    b.nudge();
    until("posting", || server.count("seals") > posts).await;
    // The list that is read once the last seals are in does not agree with the one held.
    server.put_list(USER, &other);
    server.release("seals");
    b.phase(E2eePhase::Stopped(E2eeStopped::Forked)).await;
    hours().await;
    assert_eq!(b.store.file().unwrap()["reseal_old"], true);
}

#[tokio::test(start_paused = true)]
async fn that_was_me_replaces_nothing_without_room_for_the_old_key() {
    let server = server();
    let store = stopped_app(&server).await;
    let mut secret = store.secret().unwrap();
    let mut ids = Vec::new();
    for n in 1..=16u8 {
        secret.push(';');
        secret.push_str(&semaphore_e2ee::base64url(&[n; 16]));
        secret.push_str(&semaphore_e2ee::base64url(&[n; 32]));
        ids.push(uuid::Uuid::from_bytes([n; 16]).to_string());
    }
    set_secret(&store, &secret);
    for text in store.disk().files.values_mut() {
        let mut file: Value = serde_json::from_str(text).unwrap();
        file["old"] = json!(ids);
        *text = file.to_string();
    }
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    started_over(&server, &a).await;
    assert_eq!(a.rig.core.e2ee_that_was_me().await, E2eeAnswer::Failed);
    hours().await;
    assert_eq!(ways(&a), [E2eeWayOut::ThatWasMe, E2eeWayOut::StartOver]);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_set_up_again_while_the_secret_store_is_writing() {
    let server = server();
    let a = alone(&server).await;
    started_over(&server, &a).await;
    a.store.slow_write.send_replace(true);
    assert_eq!(a.rig.core.e2ee_that_was_me().await, E2eeAnswer::Taken);
    assert_eq!(a.rig.core.e2ee_set_up_again().await, E2eeAnswer::Failed);
    a.store.slow_write.send_replace(false);
    a.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_eq!(a.store.keys_made(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_file_that_cannot_be_read_starts_the_count_of_failed_reads_again() {
    let server = server();
    let store = stopped_app(&server).await;
    set_secret(&store, "1;nothing");
    let a = open_at(&server, &store, E2eeUnavailable::KeysUnreadable).await;
    a.rig.core.e2ee_retry();
    until("offered", || ways(&a) == [DELETE_AND_SET_UP]).await;
    let reads = store.disk().secret_reads;
    store.disk().unreadable_file = true;
    a.rig.core.e2ee_retry();
    hours().await;
    assert_eq!(store.disk().secret_reads, reads);
    store.disk().unreadable_file = false;
    a.nudge();
    until("read again", || store.disk().secret_reads > reads).await;
    hours().await;
    assert!(ways(&a).is_empty(), "{:?}", ways(&a));
}

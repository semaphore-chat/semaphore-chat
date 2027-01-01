//! The recovery key: made, typed back, put on the list, replaced and taken off.

use super::devices::*;
use super::history::add_keys;
use super::limits::{other_account, other_file};
use super::*;
use crate::common::e2ee::{PASSWORD, user_bytes};
use semaphore_core::e2ee::words;
use semaphore_core::model::{
    E2eeAnswer, E2eeRecovery, E2eeRecoveryMade, E2eeRecoveryOlder, E2eeSignOut,
};
use semaphore_e2ee::{DeviceId, Header, RecoveryKey};
use tokio::time::Instant;
use zeroize::Zeroizing;

/// The draft's number, the key's text and whether it replaces one.
pub(super) async fn make(phone: &Phone) -> (u64, String, bool) {
    match phone.rig.core.e2ee_recovery_make().await {
        E2eeRecoveryMade::Shown {
            draft,
            key,
            replaces,
        } => (draft, key.as_str().to_owned(), replaces),
        E2eeRecoveryMade::No(answer) => panic!("no key: {answer:?}"),
    }
}

/// The last two groups.
pub(super) fn ending(key: &str) -> String {
    key[key.len() - 9..].to_owned()
}

pub(super) async fn confirm(phone: &Phone, draft: u64, typed: &str) -> E2eeAnswer {
    let typed = Zeroizing::new(typed.to_owned());
    phone.rig.core.e2ee_recovery_confirm(draft, typed).await
}

/// A key made and typed back.
pub(super) async fn made(phone: &Phone) -> String {
    let (draft, key, _) = make(phone).await;
    assert_eq!(
        confirm(phone, draft, &ending(&key)).await,
        E2eeAnswer::Taken
    );
    key
}

/// The device id of a key's entry.
pub(super) fn entry_of(key: &str) -> String {
    let key = RecoveryKey::read(key).unwrap();
    let id = key.signing_key(user_bytes(USER)).public();
    uuid::Uuid::from_bytes(*semaphore_e2ee::device_id(&id).as_bytes()).to_string()
}

/// The ids of the recovery keys on the server's list.
pub(super) fn on_server(server: &Server) -> Vec<String> {
    let list = server.list(USER).unwrap();
    list.active()
        .iter()
        .filter(|subject| subject.role == Role::Recovery)
        .map(|subject| {
            let id = semaphore_e2ee::device_id(&subject.sign);
            uuid::Uuid::from_bytes(*id.as_bytes()).to_string()
        })
        .collect()
}

pub(super) fn recovery(phone: &Phone) -> E2eeRecovery {
    phone.rig.core.e2ee().recovery
}

/// On, with everything this device has in it.
fn on(key: &str) -> E2eeRecovery {
    on_with(key, E2eeRecoveryOlder::All)
}

fn on_with(key: &str, older: E2eeRecoveryOlder) -> E2eeRecovery {
    E2eeRecovery::On {
        id: entry_of(key),
        older,
        can_add_older: older != E2eeRecoveryOlder::All,
    }
}

const NONE: E2eeRecovery = E2eeRecovery::None { offer: false };

pub(super) fn posts(server: &Server) -> usize {
    server.count("add_entries")
}

pub(super) async fn alone(server: &Arc<Server>) -> Phone {
    let phone = Phone::start(server, &Store::new(server), SID).await;
    phone.phase(E2eePhase::Listed).await;
    hours().await;
    phone
}

#[tokio::test(start_paused = true)]
async fn nothing_is_posted_before_the_last_two_groups_match() {
    let server = server();
    let a = alone(&server).await;
    assert_eq!(recovery(&a), NONE);
    let state = || {
        let mut state = state_of(&a.store);
        state.as_object_mut().unwrap().remove("saves");
        state
    };
    let (before, secret) = (state(), a.store.secret());
    let (draft, key, replaces) = make(&a).await;
    assert!(!replaces);
    assert_eq!(key.len(), 39);
    hours().await;
    assert_eq!(posts(&server), 0);
    assert_eq!((state(), a.store.secret()), (before, secret));
    assert_eq!(recovery(&a), NONE);
    let wrong: String = ending(&key)
        .chars()
        .map(|c| match c {
            '-' => '-',
            '2' => '3',
            _ => '2',
        })
        .collect();
    for typed in [wrong.as_str(), &key[key.len() - 4..], &key, "", &key[..9]] {
        assert_eq!(confirm(&a, draft, typed).await, E2eeAnswer::Mismatch);
    }
    assert_eq!(posts(&server), 0);
    // Read as a recovery key is: any case, without the dash, with spaces.
    let typed = format!(" {} ", ending(&key).replace('-', " ").to_lowercase());
    assert_eq!(confirm(&a, draft, &typed).await, E2eeAnswer::Taken);
    assert_eq!(on_server(&server), [entry_of(&key)]);
    assert_eq!(recovery(&a), on(&key));
    assert_eq!(posts(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn an_app_that_ends_before_the_post_leaves_the_old_key() {
    let server = server();
    let a = alone(&server).await;
    let first = made(&a).await;
    let (draft, second, replaces) = make(&a).await;
    assert!(replaces);
    assert_eq!(confirm(&a, draft, "0000-0000").await, E2eeAnswer::Mismatch);
    let store = a.store.clone();
    a.stop().await;
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(
        confirm(&a, draft, &ending(&second)).await,
        E2eeAnswer::Stale
    );
    assert_eq!(on_server(&server), [entry_of(&first)]);
    assert_eq!(recovery(&a), on(&first));
    assert_eq!(posts(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn the_typed_key_opens_older_messages() {
    let server = server();
    let a = alone(&server).await;
    let own = a.rig.core.e2ee().device_id.unwrap();
    add_keys(&server, &own, 7, None);
    server.hold("keys");
    let key = made(&a).await;
    let id = entry_of(&key);
    assert_eq!(recovery(&a), E2eeRecovery::Saving { id: id.clone() });
    // Closed while older keys are on their way: the task is stored.
    let store = a.store.clone();
    a.stop().await;
    server.release("keys");
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    until("the older keys are added", || recovery(&a) == on(&key)).await;

    let typed = RecoveryKey::read(&key).unwrap();
    let secret = typed.seal_secret(user_bytes(USER));
    let device = DeviceId::new(uuid::Uuid::parse_str(&id).unwrap().into_bytes());
    let rows = server.rows.lock().unwrap();
    assert_eq!(rows.keys.len(), 7);
    for row in &rows.keys {
        let header = Header::read_outer(&from_base64url(&row.header).unwrap()).unwrap();
        let sealed = from_base64url(&row.seals[&id]).unwrap();
        let opened = semaphore_e2ee::open_outer(&sealed, &header, device, &secret);
        assert!(opened.is_ok());
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_key_replaces_the_old_in_one_request() {
    let server = server();
    let a = alone(&server).await;
    let first = made(&a).await;
    let entries_before = entries(&server);
    let (draft, second, replaces) = make(&a).await;
    assert!(replaces);
    assert_eq!(on_server(&server), [entry_of(&first)]);
    assert_eq!(
        confirm(&a, draft, &ending(&second)).await,
        E2eeAnswer::Taken
    );
    assert_eq!(posts(&server), 2);
    let body = server.rows.lock().unwrap().added.last().unwrap().clone();
    assert_eq!(body["entries"].as_array().unwrap().len(), 2);
    assert_eq!(entries(&server), entries_before + 2);
    assert_eq!(on_server(&server), [entry_of(&second)]);
    assert_eq!(recovery(&a), on(&second));
}

#[tokio::test(start_paused = true)]
async fn a_key_made_on_another_device_meanwhile_is_not_replaced() {
    let server = server();
    let (a, b) = pair(&server).await;
    let (draft, key, replaces) = make(&a).await;
    assert!(!replaces);
    let theirs = made(&b).await;
    let sent = posts(&server);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Stale);
    assert_eq!(posts(&server), sent);
    assert_eq!(on_server(&server), [entry_of(&theirs)]);
    // The draft is gone.
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Stale);
}

/// Puts a recovery key on the list, signed by the helper device.
fn add_elsewhere(server: &Server, list: &mut List) -> String {
    let sign = SigningKey::from_seed(&[11; 32]);
    let seal = semaphore_e2ee::SealSecret::from_bytes(&[12; 32]).public();
    let consent = sign.consent(user_bytes(USER), list.identity(), Role::Recovery, &seal);
    let subject = Subject {
        sign: sign.public(),
        seal,
        role: Role::Recovery,
    };
    list.append_add(&helper(), subject, consent, &[]).unwrap();
    server.put_list(USER, list);
    uuid::Uuid::from_bytes(*sign.id().as_bytes()).to_string()
}

#[tokio::test(start_paused = true)]
async fn a_conflict_with_another_key_posts_nothing_more() {
    let server = server();
    let (a, mut list) = super::edges::listed_by_helper(&server).await;
    let (draft, key, _) = make(&a).await;
    server.hold("add_entries");
    let sent = posts(&server);
    let typed = ending(&key);
    let (answer, theirs) = tokio::join!(confirm(&a, draft, &typed), async {
        until("sent", || posts(&server) > sent).await;
        let theirs = add_elsewhere(&server, &mut list);
        server.release("add_entries");
        theirs
    });
    assert_eq!(answer, E2eeAnswer::Stale);
    assert_eq!(posts(&server), sent + 1);
    assert_eq!(on_server(&server), [theirs]);
}

#[tokio::test(start_paused = true)]
async fn a_conflict_is_decided_again_once() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    server.fail_next("add_entries", 2, 409, None);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Failed);
    assert_eq!(posts(&server), 2);
    assert_eq!(recovery(&a), NONE);
    hours().await;
    assert_eq!(posts(&server), 2);
    server.fail_next("add_entries", 1, 409, None);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Taken);
    assert_eq!(posts(&server), 4);
    assert_eq!(recovery(&a), on(&key));
}

#[tokio::test(start_paused = true)]
async fn a_refused_post_waits_for_the_person() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    server.fail_next("add_entries", 1, 429, None);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Failed);
    hours().await;
    a.nudge();
    hours().await;
    assert_eq!(posts(&server), 1);
    assert_eq!(recovery(&a), NONE);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Taken);
}

#[tokio::test(start_paused = true)]
async fn an_answer_lost_after_the_key_landed_is_read_from_the_list() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    server.lose("add_entries", 1);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Taken);
    assert_eq!(posts(&server), 1);
    assert_eq!(recovery(&a), on(&key));
    // Pressed again.
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Taken);
    assert_eq!(posts(&server), 1);
}

#[tokio::test(start_paused = true)]
async fn a_post_that_did_not_land_is_sent_once_more() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    server.fail_next("add_entries", 1, 500, None);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Taken);
    assert_eq!(posts(&server), 2);
}

#[tokio::test(start_paused = true)]
async fn an_answer_still_unknown_is_tried_again_and_never_says_on() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    server.fail_next("add_entries", 2, 500, None);
    server.hold_after("add_entries", 2);
    assert_eq!(
        confirm(&a, draft, &ending(&key)).await,
        E2eeAnswer::Underway
    );
    assert_eq!(posts(&server), 2);
    assert_eq!(recovery(&a), E2eeRecovery::TurningOn);
    until("sent again by itself", || posts(&server) == 3).await;
    assert_eq!(recovery(&a), E2eeRecovery::TurningOn);
    server.release("add_entries");
    until("on", || recovery(&a) == on(&key)).await;
    hours().await;
    assert_eq!(posts(&server), 3);
}

#[tokio::test(start_paused = true)]
async fn a_list_that_can_not_be_read_after_the_post_keeps_the_draft() {
    // The post landed, or it did not.
    for landed in [true, false] {
        let server = server();
        let a = alone(&server).await;
        let (draft, key, _) = make(&a).await;
        server.hold("add_entries");
        if landed {
            server.lose("add_entries", 1);
        } else {
            server.fail_next("add_entries", 1, 500, None);
        }
        let typed = ending(&key);
        let (answer, ()) = tokio::join!(confirm(&a, draft, &typed), async {
            until("sent", || posts(&server) == 1).await;
            server.refuse("me", 503, "BUSY");
            server.release("add_entries");
        });
        assert_eq!(answer, E2eeAnswer::Underway, "{landed}");
        assert_eq!(recovery(&a), E2eeRecovery::TurningOn);
        // Still away when pressed again: what was sent stays as sent.
        assert_eq!(confirm(&a, draft, &typed).await, E2eeAnswer::Underway);
        assert_eq!(recovery(&a), E2eeRecovery::TurningOn);
        server.allow("me");
        a.nudge();
        until("on", || recovery(&a) == on(&key)).await;
        hours().await;
        assert_eq!(posts(&server), if landed { 1 } else { 2 }, "{landed}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_list_that_does_not_read_after_an_unknown_post_keeps_the_draft() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    server.hold("add_entries");
    server.fail_next("add_entries", 1, 500, None);
    let typed = ending(&key);
    let (answer, ()) = tokio::join!(confirm(&a, draft, &typed), async {
        until("sent", || posts(&server) == 1).await;
        server.rows.lock().unwrap().garbled = true;
        server.release("add_entries");
    });
    assert_eq!(answer, E2eeAnswer::Underway);
    server.rows.lock().unwrap().garbled = false;
    a.nudge();
    until("on", || recovery(&a) == on(&key)).await;
}

#[tokio::test(start_paused = true)]
async fn an_app_that_ends_with_an_unknown_post_forgets_the_draft() {
    let server = server();
    let a = alone(&server).await;
    let first = made(&a).await;
    let (draft, second, _) = make(&a).await;
    server.fail_next("add_entries", 2, 500, None);
    assert_eq!(
        confirm(&a, draft, &ending(&second)).await,
        E2eeAnswer::Underway
    );
    let store = a.store.clone();
    a.stop().await;
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(on_server(&server), [entry_of(&first)]);
    assert_eq!(recovery(&a), on(&first));
    assert_eq!(posts(&server), 3);
}

#[tokio::test(start_paused = true)]
async fn cancel_and_a_second_make_drop_the_draft() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    assert_eq!(a.rig.core.e2ee_recovery_cancel(draft), E2eeAnswer::Taken);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Stale);

    let (old, first, _) = make(&a).await;
    let (new, second, _) = make(&a).await;
    assert_eq!(confirm(&a, old, &ending(&first)).await, E2eeAnswer::Stale);
    // Canceling the old one leaves the new one.
    assert_eq!(a.rig.core.e2ee_recovery_cancel(old), E2eeAnswer::Stale);
    assert_eq!(posts(&server), 0);
    assert_eq!(confirm(&a, new, &ending(&second)).await, E2eeAnswer::Taken);
}

/// How many keys have a seal for `device`.
fn sealed_to(server: &Server, device: &str) -> usize {
    let rows = server.rows.lock().unwrap();
    rows.keys
        .iter()
        .filter(|key| key.seals.contains_key(device))
        .count()
}

fn cancel(phone: &Phone, draft: u64) -> E2eeAnswer {
    phone.rig.core.e2ee_recovery_cancel(draft)
}

#[tokio::test(start_paused = true)]
async fn a_cancel_before_the_post_stops_it() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    server.hold("me");
    let reads = server.count("me");
    let typed = ending(&key);
    let (answer, ()) = tokio::join!(confirm(&a, draft, &typed), async {
        until("reading", || server.count("me") > reads).await;
        assert_eq!(cancel(&a, draft), E2eeAnswer::Taken);
        server.release("me");
    });
    assert_eq!(answer, E2eeAnswer::Stale);
    hours().await;
    assert_eq!(posts(&server), 0);
    assert_eq!(cancel(&a, draft), E2eeAnswer::Stale);
}

#[tokio::test(start_paused = true)]
async fn a_key_on_its_way_can_not_be_canceled() {
    let server = server();
    let a = alone(&server).await;
    made(&a).await;
    let (draft, second, _) = make(&a).await;
    server.hold("add_entries");
    let typed = ending(&second);
    let (answer, ()) = tokio::join!(confirm(&a, draft, &typed), async {
        until("sent", || posts(&server) == 2).await;
        assert_eq!(cancel(&a, draft), E2eeAnswer::Underway);
        server.release("add_entries");
    });
    assert_eq!(answer, E2eeAnswer::Taken);
    assert_eq!(on_server(&server), [entry_of(&second)]);
    assert_eq!(recovery(&a), on(&second));
    assert_eq!(cancel(&a, draft), E2eeAnswer::Stale);
}

#[tokio::test(start_paused = true)]
async fn a_key_tried_again_is_neither_canceled_nor_replaced() {
    let server = server();
    let a = alone(&server).await;
    made(&a).await;
    let own = a.rig.core.e2ee().device_id.unwrap();
    add_keys(&server, &own, 4, None);
    let (draft, second, _) = make(&a).await;
    server.fail_next("add_entries", 2, 500, None);
    server.hold_after("add_entries", 2);
    assert_eq!(
        confirm(&a, draft, &ending(&second)).await,
        E2eeAnswer::Underway
    );
    until("sent again by itself", || posts(&server) == 4).await;
    assert_eq!(cancel(&a, draft), E2eeAnswer::Underway);
    assert!(matches!(
        a.rig.core.e2ee_recovery_make().await,
        E2eeRecoveryMade::No(E2eeAnswer::Underway)
    ));
    assert_eq!(recovery(&a), E2eeRecovery::TurningOn);
    assert_eq!(cancel(&a, draft), E2eeAnswer::Underway);
    server.release("add_entries");
    until("on", || recovery(&a) == on(&second)).await;
    assert_eq!(on_server(&server), [entry_of(&second)]);
    assert_eq!(sealed_to(&server, &entry_of(&second)), 4);
}

#[tokio::test(start_paused = true)]
async fn a_key_the_server_refuses_for_good_can_be_canceled_or_replaced() {
    for replace in [false, true] {
        let server = server();
        let a = alone(&server).await;
        let first = made(&a).await;
        let (draft, second, _) = make(&a).await;
        server.fail_next("add_entries", 2, 500, None);
        server.hold_after("add_entries", 2);
        assert_eq!(
            confirm(&a, draft, &ending(&second)).await,
            E2eeAnswer::Underway
        );
        until("sent again by itself", || posts(&server) == 4).await;
        server.refuse("add_entries", 403, "FORBIDDEN");
        server.release("add_entries");
        until("not sent", || recovery(&a) == on(&first)).await;
        hours().await;
        assert_eq!(posts(&server), 4);
        server.allow("add_entries");
        if replace {
            let third = made(&a).await;
            assert_eq!(on_server(&server), [entry_of(&third)]);
        } else {
            assert_eq!(cancel(&a, draft), E2eeAnswer::Taken);
            assert_eq!(on_server(&server), [entry_of(&first)]);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_trying_again_waits_as_long_as_the_server_asks() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    server.fail_next("add_entries", 2, 500, None);
    server.hold_after("add_entries", 2);
    assert_eq!(
        confirm(&a, draft, &ending(&key)).await,
        E2eeAnswer::Underway
    );
    until("sent again by itself", || posts(&server) == 3).await;
    server.fail_next("add_entries", 1, 429, Some(900_000));
    let refused = Instant::now();
    server.release("add_entries");
    // Something new does not shorten it.
    sleep(Duration::from_secs(1)).await;
    a.nudge();
    until("sent once more", || posts(&server) == 4).await;
    assert!(refused.elapsed() >= Duration::from_secs(900));
    until("on", || recovery(&a) == on(&key)).await;
}

#[tokio::test(start_paused = true)]
async fn pressed_again_after_the_key_is_gone_it_does_not_say_taken() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    let typed = ending(&key);
    assert_eq!(confirm(&a, draft, &typed).await, E2eeAnswer::Taken);
    let removed = a.rig.core.e2ee_recovery_remove(entry_of(&key)).await;
    assert_eq!(removed, E2eeAnswer::Taken);
    until("off", || recovery(&a) == NONE).await;
    assert_eq!(confirm(&a, draft, &typed).await, E2eeAnswer::Stale);
}

#[tokio::test(start_paused = true)]
async fn a_key_made_where_older_messages_are_missing_says_so_and_can_be_filled() {
    let server = server();
    let (a, b) = pair(&server).await;
    let own = a.rig.core.e2ee().device_id.unwrap();
    add_keys(&server, &own, 5, None);
    let key = made(&b).await;
    hours().await;
    a.nudge();
    b.nudge();
    hours().await;
    let id = entry_of(&key);
    assert_eq!(sealed_to(&server, &id), 0);
    assert_eq!(recovery(&b), on_with(&key, E2eeRecoveryOlder::SomeMissing));
    assert_eq!(recovery(&a), on_with(&key, E2eeRecoveryOlder::Unknown));
    // Kept over a restart.
    let store = b.store.clone();
    b.stop().await;
    let b = Phone::start(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(recovery(&b), on_with(&key, E2eeRecoveryOlder::SomeMissing));
    // Nothing is added by itself.
    assert_eq!(sealed_to(&server, &id), 0);

    // The device that has them adds them, on a tap.
    server.hold("keys");
    assert_eq!(
        a.rig.core.e2ee_send_older(id.clone()).await,
        E2eeAnswer::Taken
    );
    until("under way", || {
        recovery(&a) == E2eeRecovery::Saving { id: id.clone() }
    })
    .await;
    server.release("keys");
    until("added", || recovery(&a) == on(&key)).await;
    assert_eq!(sealed_to(&server, &id), 5);

    // From the device that lacked them, nothing is missing now either.
    assert_eq!(
        b.rig.core.e2ee_send_older(id.clone()).await,
        E2eeAnswer::Taken
    );
    until("nothing missing", || recovery(&b) == on(&key)).await;

    // The outcome goes with the key.
    let removed = a.rig.core.e2ee_recovery_remove(id.clone()).await;
    assert_eq!(removed, E2eeAnswer::Taken);
    until("off", || recovery(&a) == NONE).await;
    hours().await;
    assert!(a.store.file().unwrap().get("older").is_none());
}

#[tokio::test(start_paused = true)]
async fn signing_out_and_keeping_or_deleting_the_keys_drops_the_draft() {
    for delete in [true, false] {
        let server = server();
        let (a, _b) = pair(&server).await;
        let (draft, key, _) = make(&a).await;
        let answer = if delete {
            sign_out(&a, E2eeSignOut::Delete).await
        } else {
            // The server can't be reached: the keys stay.
            server.refuse("me", 503, "BUSY");
            sign_out(&a, E2eeSignOut::Ask).await
        };
        let wanted = if delete {
            E2eeAnswer::Taken
        } else {
            E2eeAnswer::KeptKeys
        };
        assert_eq!(answer, wanted);
        assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Stale);
    }
}

#[tokio::test(start_paused = true)]
async fn the_draft_of_one_account_is_not_the_next_ones() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    other_account(&server, &a);
    until("the other opens", || {
        a.store.disk().files.contains_key(&other_file())
    })
    .await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Stale);
    assert_eq!(cancel(&a, draft), E2eeAnswer::Stale);
    assert_eq!(posts(&server), 0);
}

#[tokio::test(start_paused = true)]
async fn signing_out_drops_the_draft() {
    let server = server();
    let (a, _b) = pair(&server).await;
    let (draft, key, _) = make(&a).await;
    assert_eq!(sign_out(&a, E2eeSignOut::Keep).await, E2eeAnswer::Taken);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Stale);
}

#[tokio::test(start_paused = true)]
async fn the_end_of_the_run_drops_the_draft() {
    let server = server();
    let a = alone(&server).await;
    let (draft, key, _) = make(&a).await;
    // The server turns encrypted chats off and on again.
    *server.setting.lock().unwrap() = Some(false);
    a.reconnect();
    a.phase(E2eePhase::Off).await;
    *server.setting.lock().unwrap() = Some(true);
    a.reconnect();
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Stale);
    assert_eq!(posts(&server), 0);
}

#[tokio::test(start_paused = true)]
async fn a_stopped_device_drops_the_draft() {
    let server = server();
    let (a, _list) = super::edges::listed_by_helper(&server).await;
    assert_eq!(a.rig.core.e2ee_recovery_later().await, E2eeAnswer::Taken);
    let (draft, key, _) = make(&a).await;
    let over = List::start(user_bytes(USER), 9, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(USER, &over);
    a.nudge();
    a.phase(E2eePhase::Stopped(E2eeStopped::StartedOver)).await;
    assert_eq!(recovery(&a), E2eeRecovery::Unavailable);
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Stale);
    // "Later" outlasts the new keys of a start over.
    assert_eq!(start_over(&a, PASSWORD).await, E2eeAnswer::Taken);
    assert_eq!(a.store.file().unwrap()["recovery_later"], true);
}

#[tokio::test(start_paused = true)]
async fn a_key_is_made_only_by_a_device_that_can_speak_for_the_list() {
    let server = server();
    let (a, b) = two(&server).await;
    assert_eq!(recovery(&b), E2eeRecovery::Unavailable);
    assert!(matches!(
        b.rig.core.e2ee_recovery_make().await,
        E2eeRecoveryMade::No(E2eeAnswer::Stale)
    ));
    assert_eq!(recovery(&a), NONE);
    // Another's key names a head of my list that this device never saw.
    let mut head = server.list(USER).unwrap().head();
    head.number += 5;
    let claim = json!({
        "head": {
            "generation": head.generation,
            "number": head.number,
            "hash": semaphore_e2ee::base64url(&[1; 32]),
        },
        "by": OTHER_USER,
    });
    let store = a.store.clone();
    a.stop().await;
    super::edges::edit_state(&store, |state| {
        state["people"][USER]["claims"] = json!([claim]);
    });
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(recovery(&a), E2eeRecovery::Unavailable);
    assert_eq!(a.rig.core.e2ee().phase, E2eePhase::Listed);
    assert!(matches!(
        a.rig.core.e2ee_recovery_make().await,
        E2eeRecoveryMade::No(E2eeAnswer::Doubt)
    ));
}

#[tokio::test(start_paused = true)]
async fn only_the_recovery_key_is_removed_as_one() {
    let server = server();
    let (a, b) = pair(&server).await;
    let key = made(&a).await;
    hours().await;
    let sent = posts(&server);
    for other in [&a, &b] {
        let id = other.rig.core.e2ee().device_id.unwrap();
        assert_eq!(a.rig.core.e2ee_recovery_remove(id).await, E2eeAnswer::Stale);
    }
    let nobody = a.rig.core.e2ee_recovery_remove("nobody".into()).await;
    assert_eq!(nobody, E2eeAnswer::Stale);
    hours().await;
    assert_eq!(posts(&server), sent);
    assert_eq!(actives(&server), 3);

    let id = entry_of(&key);
    let removed = a.rig.core.e2ee_recovery_remove(id.clone()).await;
    assert_eq!(removed, E2eeAnswer::Taken);
    until("off", || recovery(&a) == NONE).await;
    hours().await;
    assert!(on_server(&server).is_empty());
    assert_eq!(actives(&server), 2);
    assert_eq!(posts(&server), sent + 1);
    assert_eq!(a.rig.core.e2ee_recovery_remove(id).await, E2eeAnswer::Stale);
}

#[tokio::test(start_paused = true)]
async fn my_other_device_is_told_of_a_recovery_key() {
    let server = server();
    let (a, b) = pair(&server).await;
    for phone in [&a, &b] {
        for notice in phone.rig.core.e2ee().notices {
            phone.rig.core.e2ee_dismiss(notice.key).await;
        }
    }
    let key = made(&a).await;
    b.nudge();
    hours().await;
    let view = b.rig.core.e2ee();
    assert_eq!(view.notices.len(), 1, "{:?}", view.notices);
    let notice = &view.notices[0];
    assert_eq!(notice.text, words::RECOVERY_ADDED);
    assert_eq!(notice.action.as_deref(), Some(words::SEE_DEVICES));
    assert!(notice.danger);
    assert_eq!(view.recovery, on_with(&key, E2eeRecoveryOlder::Unknown));
    assert_eq!(view.devices.len(), 2);
    assert!(a.rig.core.e2ee().notices.is_empty());
    let removed = a.rig.core.e2ee_recovery_remove(entry_of(&key)).await;
    assert_eq!(removed, E2eeAnswer::Taken);
    hours().await;
    b.nudge();
    hours().await;
    assert!(on_server(&server).is_empty());
    let view = b.rig.core.e2ee();
    assert!(view.notices.is_empty(), "{:?}", view.notices);
}

/// Another device takes the key's entry off the server's list.
fn taken_off(server: &Server, key: &str) {
    let typed = RecoveryKey::read(key).unwrap();
    let user = user_bytes(USER);
    let signer = typed.signing_key(user);
    let mut list = server.list(USER).unwrap();
    let subject = Subject {
        sign: signer.public(),
        seal: typed.seal_secret(user).public(),
        role: Role::Recovery,
    };
    list.append_remove(&signer, subject, &[]).unwrap();
    server.put_list(USER, &list);
}

#[tokio::test(start_paused = true)]
async fn a_key_taken_off_before_it_is_seen_on_the_list_is_not_sent_again() {
    for replaces in [false, true] {
        let server = server();
        let a = alone(&server).await;
        if replaces {
            made(&a).await;
            hours().await;
        }
        let (draft, key, _) = make(&a).await;
        let sent = posts(&server);
        server.lose("add_entries", 1);
        // The read that follows the post is held until the key is off again.
        server.hold_after("me", 1);
        let typed = ending(&key);
        let answer = tokio::join!(confirm(&a, draft, &typed), async {
            until("posted", || posts(&server) == sent + 1).await;
            taken_off(&server, &key);
            server.release("me");
        })
        .0;
        assert_eq!(answer, E2eeAnswer::Stale, "{replaces}");
        hours().await;
        a.nudge();
        hours().await;
        assert_eq!(posts(&server), sent + 1, "{replaces}");
        assert!(on_server(&server).is_empty(), "{replaces}");
        assert!(matches!(recovery(&a), E2eeRecovery::None { .. }));
        assert_eq!(confirm(&a, draft, &typed).await, E2eeAnswer::Stale);
        assert_eq!(a.rig.core.e2ee_recovery_cancel(draft), E2eeAnswer::Stale);
        make(&a).await;
    }
}

/// The first 16 bytes of a written key: five bits a character.
pub(super) fn key_bytes(key: &str) -> [u8; 16] {
    const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let (mut bits, mut held, mut out) = (0u32, 0, Vec::new());
    for c in key.chars().filter(|c| *c != '-') {
        bits = (bits << 5) | u32::try_from(ALPHABET.find(c).unwrap()).unwrap();
        held += 5;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
            bits &= (1 << held) - 1;
        }
    }
    out[..16].try_into().unwrap()
}

#[tokio::test(start_paused = true)]
async fn the_key_is_in_no_view_log_file_or_debug_text() {
    capture_log();
    let server = server();
    let a = alone(&server).await;
    let own = a.rig.core.e2ee().device_id.unwrap();
    add_keys(&server, &own, 3, None);
    let shown = a.rig.core.e2ee_recovery_make().await;
    let debug = format!("{shown:?}");
    let E2eeRecoveryMade::Shown { draft, key, .. } = shown else {
        panic!("no key");
    };
    let key = key.as_str().to_owned();
    let mut seen = vec![debug];
    let drafted = format!("{:?}", a.rig.core.e2ee());
    assert_eq!(confirm(&a, draft, &ending(&key)).await, E2eeAnswer::Taken);
    hours().await;
    seen.push(drafted);
    seen.push(format!("{:?}", a.rig.core.e2ee()));
    seen.push(a.store.file().unwrap().to_string());
    seen.push(a.store.secret().unwrap());
    seen.extend(journal(&server));
    seen.push(server.rows.lock().unwrap().added[0].to_string());
    seen.extend(LOGGED.0.lock().unwrap().iter().cloned());
    // The 16 bytes under the written form, as they might be stored.
    let bytes = key_bytes(&key);
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    for text in &seen {
        assert!(!text.contains(&semaphore_e2ee::base64url(&bytes)), "{text}");
        assert!(!text.to_lowercase().contains(&hex), "{text}");
        assert!(!text.contains(&format!("{bytes:?}")), "{text}");
    }
    for text in seen {
        let text = text.replace('-', "").to_uppercase();
        let bare = key.replace('-', "");
        assert!(!text.contains(&bare), "{text}");
        assert!(!text.contains(&bare[..16]), "{text}");
    }
}

#[tokio::test(start_paused = true)]
async fn later_is_stored_and_a_file_without_it_loads() {
    let server = server();
    let a = alone(&server).await;
    // No encrypted message has been sent: nothing is offered.
    assert_eq!(recovery(&a), NONE);
    assert!(a.store.file().unwrap().get("recovery_later").is_none());
    assert_eq!(a.rig.core.e2ee_recovery_later().await, E2eeAnswer::Taken);
    assert_eq!(a.store.file().unwrap()["recovery_later"], true);
    let store = a.store.clone();
    a.stop().await;
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(store.file().unwrap()["recovery_later"], true);
    a.stop().await;
    for text in store.disk().files.values_mut() {
        let mut file: Value = serde_json::from_str(text).unwrap();
        file.as_object_mut().unwrap().remove("recovery_later");
        *text = file.to_string();
    }
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
}

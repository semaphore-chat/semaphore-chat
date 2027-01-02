//! Coming back with the recovery key: this device gets onto the list with it, and the older
//! messages it lacks come back.

use super::devices::*;
use super::history::{add_keys, id, opened_by, posted};
use super::recovery_make::{alone, confirm, ending, entry_of, key_bytes, made, make, on_server};
use super::*;
use crate::common::e2ee::{PASSWORD, user_bytes};
use semaphore_core::e2ee::words;
use semaphore_core::model::{
    E2eeAnswer, E2eeOlder, E2eeRecovery, E2eeRecoveryMade, E2eeRecoveryOlder, E2eeSignOut,
};
use semaphore_e2ee::RecoveryKey;
use semaphore_e2ee::rules::{Event, ListFact, State};
use zeroize::Zeroizing;

const PAGE: usize = 300;

async fn recover(phone: &Phone, typed: &str, remove: Option<&str>) -> E2eeAnswer {
    let typed = Zeroizing::new(typed.to_owned());
    let remove = remove.map(str::to_owned);
    phone.rig.core.e2ee_recover(typed, remove).await
}

fn older(phone: &Phone) -> Option<E2eeOlder> {
    phone.rig.core.e2ee().older
}

const BACK: Option<E2eeOlder> = Some(E2eeOlder::Back {
    some_missing: false,
});
const SOME: Option<E2eeOlder> = Some(E2eeOlder::Back { some_missing: true });
const NEEDS_KEY: Option<E2eeOlder> = Some(E2eeOlder::NeedsRecoveryKey);

/// Whether the file says older messages are still to come.
fn resealing(store: &Store) -> bool {
    store.file().unwrap()["reseal"].is_string()
}

/// The recovery key the file says has to be typed.
fn mark_of(store: &Store) -> Option<String> {
    let file = store.file().unwrap();
    file["reseal"].as_str().map(str::to_owned)
}

/// A device with `count` keys and a recovery key that holds them, which is then gone.
async fn lost(server: &Arc<Server>, count: usize) -> (String, String) {
    let a = alone(server).await;
    let own = id(&a);
    add_keys(server, &own, count, None);
    let key = made(&a).await;
    hours().await;
    a.stop().await;
    (key, own)
}

/// A fresh install that waits.
async fn fresh(server: &Arc<Server>) -> Phone {
    let b = Phone::start(server, &Store::new(server), SID2).await;
    b.phase(E2eePhase::Waiting).await;
    hours().await;
    b
}

async fn again(server: &Arc<Server>, phone: Phone) -> Phone {
    let store = phone.store.clone();
    phone.stop().await;
    Phone::start(server, &store, SID2).await
}

async fn back(server: &Server, phone: &Phone, count: usize) {
    until("the older messages are back", || older(phone) == BACK).await;
    hours().await;
    assert_eq!(opened_by(server, phone), count);
    assert!(!resealing(&phone.store));
}

/// How many seals were posted for the device.
fn sealed_to(server: &Server, device: &str) -> usize {
    let rows = server.rows.lock().unwrap();
    rows.sealed_posts
        .iter()
        .filter(|post| post.0 == device)
        .map(|post| post.1.len())
        .sum()
}

fn adds(server: &Server) -> usize {
    server.count("add_entries")
}

fn subject_of(signer: &SigningKey, seal: SealKey, role: Role) -> Subject {
    Subject {
        sign: signer.public(),
        seal,
        role,
    }
}

/// The list started over, by a device with made-up keys, which also has this recovery key on it.
fn started_over(server: &Server, theirs: &RecoveryKey) {
    let user = user_bytes(USER);
    let generation = server.list(USER).unwrap().generation() + 1;
    let device = SigningKey::from_seed(&[41; 32]);
    let seal = semaphore_e2ee::SealSecret::from_bytes(&[41; 32]).public();
    let mut list = List::start(user, generation, &device, &seal, &[]).unwrap();
    let (sign, seal) = (theirs.signing_key(user), theirs.seal_secret(user).public());
    let consent = sign.consent(user, list.identity(), Role::Recovery, &seal);
    let subject = subject_of(&sign, seal, Role::Recovery);
    list.append_add(&device, subject, consent, &[]).unwrap();
    server.put_list(USER, &list);
}

/// Adds an app device with made-up keys to `list`, signed by `signer`.
pub(super) fn add_device(list: &mut List, signer: &SigningKey, seed: u8) {
    let user = user_bytes(USER);
    let device = SigningKey::from_seed(&[seed; 32]);
    let seal = semaphore_e2ee::SealSecret::from_bytes(&[seed; 32]).public();
    let consent = device.consent(user, list.identity(), Role::App, &seal);
    list.append_add(signer, subject_of(&device, seal, Role::App), consent, &[])
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_fresh_install_comes_back_with_only_the_key() {
    capture_log();
    let server = server();
    let (key, _) = lost(&server, PAGE + 5).await;
    let b = fresh(&server).await;
    assert_eq!(older(&b), None);
    let (sent, before) = (adds(&server), posted(&server).len());
    let typed = format!(" {} ", key.to_lowercase().replace('-', " "));
    assert_eq!(recover(&b, &typed, None).await, E2eeAnswer::Taken);
    b.phase(E2eePhase::Listed).await;
    back(&server, &b, PAGE + 5).await;
    assert_eq!(adds(&server), sent + 1);
    assert_eq!(on_server(&server), [entry_of(&key)]);
    let posts: Vec<String> = posted(&server)[before..].concat();
    let once: HashSet<&String> = posts.iter().collect();
    assert_eq!((once.len(), posts.len()), (PAGE + 5, PAGE + 5));

    // Neither the key nor what it is written from is anywhere.
    let mut seen = vec![
        format!("{:?}", b.rig.core.e2ee()),
        b.store.file().unwrap().to_string(),
        b.store.secret().unwrap(),
    ];
    seen.extend(journal(&server));
    seen.extend(LOGGED.0.lock().unwrap().iter().cloned());
    let bytes = key_bytes(&key);
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    for text in seen {
        assert!(!text.contains(&semaphore_e2ee::base64url(&bytes)), "{text}");
        assert!(!text.to_lowercase().contains(&hex), "{text}");
        let text = text.replace('-', "").to_uppercase();
        assert!(!text.contains(&key.replace('-', "")[..16]), "{text}");
    }
    // Kept across a restart, and nothing more is asked for.
    let b = again(&server, b).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(older(&b), BACK);
    let calls = server.calls();
    hours().await;
    assert_eq!(server.calls(), calls);
}

#[tokio::test(start_paused = true)]
async fn what_is_not_the_lists_key_changes_nothing() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    let (sent, calls) = (adds(&server), server.calls());
    for typed in ["", "0000-0000", &key[..key.len() - 1], "????"] {
        assert_eq!(recover(&b, typed, None).await, E2eeAnswer::Typo);
    }
    assert_eq!(server.calls(), calls);
    let other = RecoveryKey::new(&mut |out: &mut [u8]| out.fill(5));
    assert_eq!(
        recover(&b, &other.shown(), None).await,
        E2eeAnswer::Replaced
    );
    assert_eq!(adds(&server), sent);
    assert!(!resealing(&b.store));
    assert_eq!(older(&b), None);
    assert_eq!(sealed_to(&server, &id(&b)), 0);
}

#[tokio::test(start_paused = true)]
async fn a_list_without_my_key_gets_nothing() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let theirs = RecoveryKey::new(&mut |out: &mut [u8]| out.fill(6));
    started_over(&server, &theirs);
    let b = fresh(&server).await;
    let sent = adds(&server);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Replaced);
    assert_eq!(adds(&server), sent);
    assert!(!resealing(&b.store));
}

#[tokio::test(start_paused = true)]
async fn a_list_that_does_not_read_gets_nothing() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    // The last entry is the recovery key's; one byte of it changed.
    let list = server.list(USER).unwrap();
    let mut bytes = list.bytes().to_vec();
    let at = bytes.len() - list.entry(list.number()).unwrap().len() + 150;
    bytes[at] ^= 1;
    server.rows.lock().unwrap().lists.insert(USER.into(), bytes);
    let b = Phone::start(&server, &Store::new(&server), SID2).await;
    hours().await;
    let sent = adds(&server);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Failed);
    assert_eq!(adds(&server), sent);
}

#[tokio::test(start_paused = true)]
async fn after_starting_over_the_old_key_is_replaced() {
    let server = server();
    let (key, _) = lost(&server, 0).await;
    let c = fresh(&server).await;
    assert_eq!(start_over(&c, PASSWORD).await, E2eeAnswer::Taken);
    c.phase(E2eePhase::Listed).await;
    hours().await;
    let b = Phone::start(&server, &Store::new(&server), SID3).await;
    b.phase(E2eePhase::Waiting).await;
    let sent = adds(&server);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Replaced);
    assert_eq!(adds(&server), sent);
}

#[tokio::test(start_paused = true)]
async fn a_full_list_takes_one_off_in_the_same_request() {
    let server = server();
    let (key, gone) = lost(&server, 3).await;
    let typed = RecoveryKey::read(&key).unwrap();
    let signer = typed.signing_key(user_bytes(USER));
    let mut list = server.list(USER).unwrap();
    for seed in 50..59 {
        add_device(&mut list, &signer, seed);
    }
    server.put_list(USER, &list);
    let b = fresh(&server).await;
    let (sent, entries_before) = (adds(&server), entries(&server));
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Full);
    let recovery = entry_of(&key);
    let unknown = "11111111-0000-4000-8000-000000000000";
    for remove in [unknown, recovery.as_str()] {
        assert_eq!(recover(&b, &key, Some(remove)).await, E2eeAnswer::Stale);
    }
    assert_eq!(adds(&server), sent);
    assert!(!resealing(&b.store));
    assert_eq!(recover(&b, &key, Some(&gone)).await, E2eeAnswer::Taken);
    b.phase(E2eePhase::Listed).await;
    assert_eq!(adds(&server), sent + 1);
    assert_eq!(entries(&server), entries_before + 2);
    assert_eq!(on_server(&server), [recovery]);
    let ids: Vec<String> = b
        .rig
        .core
        .e2ee()
        .devices
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert!(!ids.contains(&gone) && ids.contains(&id(&b)));
    back(&server, &b, 3).await;
}

#[tokio::test(start_paused = true)]
async fn a_conflict_is_decided_again_once() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    let sent = adds(&server);
    server.fail_next("add_entries", 2, 409, None);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Failed);
    assert_eq!(adds(&server), sent + 2);
    assert_eq!(older(&b), NEEDS_KEY);
    server.fail_next("add_entries", 1, 409, None);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    assert_eq!(adds(&server), sent + 4);
    back(&server, &b, 3).await;
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_settled_by_the_list() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    let sent = adds(&server);
    server.lose("add_entries", 1);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    assert_eq!(adds(&server), sent + 1);
    back(&server, &b, 3).await;
}

#[tokio::test(start_paused = true)]
async fn an_outcome_not_known_goes_on_once_the_list_shows_it() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    server.hold("add_entries");
    server.lose("add_entries", 1);
    let reads = server.count("me");
    let answer = tokio::join!(recover(&b, &key, None), async {
        until("posted", || server.count("add_entries") > 1).await;
        server.refuse("me", 500, "INTERNAL");
        server.release("add_entries");
    })
    .0;
    assert_eq!(answer, E2eeAnswer::Underway);
    assert!(server.count("me") > reads);
    server.allow("me");
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    back(&server, &b, 3).await;
}

#[tokio::test(start_paused = true)]
async fn an_entry_that_did_not_arrive_is_sent_when_the_key_is_typed_again() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    let sent = adds(&server);
    server.fail_next("add_entries", 2, 500, None);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Underway);
    hours().await;
    assert_eq!(adds(&server), sent + 2);
    assert_eq!(older(&b), NEEDS_KEY);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    back(&server, &b, 3).await;
}

/// After step 4: stored, and nothing arrived.
#[tokio::test(start_paused = true)]
async fn an_app_that_ends_before_the_entry_arrives_asks_for_the_key_again() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    server.refuse("add_entries", 403, "FORBIDDEN");
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Failed);
    assert!(resealing(&b.store));
    server.allow("add_entries");
    let b = again(&server, b).await;
    b.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_eq!(older(&b), NEEDS_KEY);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    back(&server, &b, 3).await;
}

/// After step 5: sent, and the app ends before the answer.
#[tokio::test(start_paused = true)]
async fn an_app_that_ends_while_the_entry_is_sent_adds_itself_once() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    let sent = adds(&server);
    server.hold("add_entries");
    let core = b.rig.core.clone();
    let typed = Zeroizing::new(key.clone());
    let tap = tokio::spawn(async move { core.e2ee_recover(typed, None).await });
    until("posted", || adds(&server) == sent + 1).await;
    assert!(resealing(&b.store));
    let store = b.store.clone();
    b.stop().await;
    tap.await.unwrap();
    server.release("add_entries");
    hours().await;
    let b = Phone::start(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(older(&b), NEEDS_KEY);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    assert_eq!(adds(&server), sent + 1);
    back(&server, &b, 3).await;
}

/// After step 6: on the list, and no older key read.
#[tokio::test(start_paused = true)]
async fn an_app_that_ends_once_listed_goes_on_when_the_key_is_typed() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    server.hold("missing");
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    assert_eq!(older(&b), Some(E2eeOlder::ComingBack));
    let own = id(&b);
    let store = b.store.clone();
    b.stop().await;
    server.release("missing");
    let b = Phone::start(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(older(&b), NEEDS_KEY);
    assert_eq!(sealed_to(&server, &own), 0);
    let sent = adds(&server);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    assert_eq!(adds(&server), sent);
    back(&server, &b, 3).await;
}

/// After step 7, part of the way.
#[tokio::test(start_paused = true)]
async fn an_app_that_ends_between_two_pages_brings_the_rest() {
    let server = server();
    let (key, _) = lost(&server, PAGE + 5).await;
    let b = fresh(&server).await;
    let sent = posted(&server).len();
    server.hold_after("seals", 1);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    let own = id(&b);
    until("the first page", || sealed_to(&server, &own) == PAGE).await;
    let store = b.store.clone();
    b.stop().await;
    server.release("seals");
    hours().await;
    let b = Phone::start(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    back(&server, &b, PAGE + 5).await;
    let posts: Vec<String> = posted(&server)[sent..].concat();
    let once: HashSet<&String> = posts.iter().collect();
    assert_eq!(once.len(), PAGE + 5);
}

#[tokio::test(start_paused = true)]
async fn a_seal_that_does_not_open_is_left_out_and_said() {
    let server = server();
    let (key, _) = lost(&server, 4).await;
    let recovery = entry_of(&key);
    let bad = semaphore_e2ee::base64url(&[1; 80]);
    server.rows.lock().unwrap().keys[1]
        .seals
        .insert(recovery, bad);
    let b = fresh(&server).await;
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    until("done", || older(&b) == SOME).await;
    assert_eq!(opened_by(&server, &b), 3);
    assert!(!resealing(&b.store));
}

/// A device that was let in without older messages, and its other device.
async fn listed_without(server: &Arc<Server>, count: usize) -> (Phone, Phone, String) {
    let a = alone(server).await;
    add_keys(server, &id(&a), count, None);
    let key = made(&a).await;
    let b = fresh(server).await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    hours().await;
    (a, b, key)
}

#[tokio::test(start_paused = true)]
async fn a_listed_device_gets_the_older_messages_and_adds_nothing() {
    let server = server();
    let (a, b, key) = listed_without(&server, 3).await;
    let (sent, notices) = (adds(&server), a.rig.core.e2ee().notices);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    back(&server, &b, 3).await;
    assert_eq!(adds(&server), sent);
    assert_eq!(a.rig.core.e2ee().notices, notices);
}

#[tokio::test(start_paused = true)]
async fn my_other_device_is_told_of_the_one_that_came_back() {
    let server = server();
    let a = alone(&server).await;
    let key = made(&a).await;
    let b = fresh(&server).await;
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    b.phase(E2eePhase::Listed).await;
    a.nudge();
    hours().await;
    let notices = a.rig.core.e2ee().notices;
    let named = semaphore_core::e2ee::words::can_read_now(&format!("Device {SID2}"));
    assert!(notices.iter().any(|n| n.text == named), "{notices:?}");
    assert!(a.rig.core.e2ee().waiting.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_friends_device_sees_no_change_but_the_list() {
    let server = server();
    let (key, _) = lost(&server, 1).await;
    let before = server.list(USER).unwrap();
    let b = fresh(&server).await;
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    let after = server.list(USER).unwrap();

    let device = uuid::Uuid::from_bytes([9; 16]).to_string();
    let mut friend = State::new(OTHER_USER.to_owned(), device, "seal".into());
    for list in [&before, &after] {
        let event = Event::Lists {
            user: USER.to_owned(),
            lists: vec![ListFact::of(list)],
            now: 1000,
            clock: 1000,
        };
        let (next, _) = friend.apply(event).save(|_, _, _| Ok::<_, ()>(())).unwrap();
        friend = next;
    }
    assert!(friend.todo().is_empty(), "{:?}", friend.todo());
}

/// A device that is listed and bringing keys back, held at reading them; and the one that has
/// the recovery key's removal and replacement.
async fn coming(server: &Arc<Server>) -> (Phone, Phone, String, String) {
    let (a, b, key) = listed_without(server, 3).await;
    server.hold("keys");
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    until("reading", || server.count("keys") > 0).await;
    assert_eq!(older(&b), Some(E2eeOlder::ComingBack));
    let own = id(&b);
    (a, b, key, own)
}

#[tokio::test(start_paused = true)]
async fn a_key_replaced_while_in_use_ends_it_and_the_new_one_goes_on() {
    let server = server();
    let (a, b, key, own) = coming(&server).await;
    let (draft, second, _) = make(&a).await;
    assert_eq!(
        confirm(&a, draft, &ending(&second)).await,
        E2eeAnswer::Taken
    );
    b.nudge();
    server.release("keys");
    hours().await;
    assert_eq!(sealed_to(&server, &own), 0);
    // The mark goes with the key it names.
    assert_eq!(older(&b), SOME);
    assert!(!resealing(&b.store));
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Replaced);
    assert_eq!(recover(&b, &second, None).await, E2eeAnswer::Taken);
    back(&server, &b, 3).await;
}

#[tokio::test(start_paused = true)]
async fn a_key_removed_during_the_last_page_is_not_said_to_be_done() {
    let server = server();
    let (a, b, key) = listed_without(&server, 3).await;
    server.hold("seals");
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    until("posting", || server.count("seals") > 1).await;
    assert_eq!(
        a.rig.core.e2ee_recovery_remove(entry_of(&key)).await,
        E2eeAnswer::Taken
    );
    until("off the list", || on_server(&server).is_empty()).await;
    server.release("seals");
    b.nudge();
    hours().await;
    assert_eq!(older(&b), SOME);
    assert!(!resealing(&b.store));
    let own = id(&b);
    assert_eq!(b.store.file().unwrap()["older"][&own], true);
}

#[tokio::test(start_paused = true)]
async fn signing_out_drops_the_key() {
    let server = server();
    let (_a, b, _, own) = coming(&server).await;
    assert_eq!(sign_out(&b, E2eeSignOut::Keep).await, E2eeAnswer::Taken);
    assert_eq!(older(&b), NEEDS_KEY);
    server.release("keys");
    hours().await;
    assert_eq!(sealed_to(&server, &own), 0);
}

#[tokio::test(start_paused = true)]
async fn the_end_of_the_run_drops_the_key() {
    let server = server();
    let (_a, b, _, own) = coming(&server).await;
    let b = again(&server, b).await;
    server.release("keys");
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(older(&b), NEEDS_KEY);
    assert_eq!(sealed_to(&server, &own), 0);
}

#[tokio::test(start_paused = true)]
async fn a_start_over_elsewhere_ends_it() {
    let server = server();
    let (_a, b, _, own) = coming(&server).await;
    let theirs = RecoveryKey::new(&mut |out: &mut [u8]| out.fill(6));
    started_over(&server, &theirs);
    b.nudge();
    server.release("keys");
    hours().await;
    let stopped = E2eePhase::Stopped(E2eeStopped::StartedOver);
    assert_eq!(b.rig.core.e2ee().phase, stopped);
    assert_eq!(older(&b), None);
    assert_eq!(sealed_to(&server, &own), 0);
}

#[tokio::test(start_paused = true)]
async fn no_new_key_is_made_while_one_is_in_use_and_taps_go_first() {
    let server = server();
    let (_a, b, _, _) = coming(&server).await;
    let made = b.rig.core.e2ee_recovery_make().await;
    assert!(matches!(made, E2eeRecoveryMade::No(E2eeAnswer::Underway)));
    assert_eq!(b.rig.core.e2ee_recovery_later().await, E2eeAnswer::Taken);
    server.release("keys");
    back(&server, &b, 3).await;
    let (_, _, replaces) = make(&b).await;
    assert!(replaces);
}

#[tokio::test(start_paused = true)]
async fn a_key_made_and_not_typed_back_is_dropped() {
    let server = server();
    let a = alone(&server).await;
    let key = made(&a).await;
    let (draft, second, _) = make(&a).await;
    assert_eq!(recover(&a, &key, None).await, E2eeAnswer::Taken);
    assert_eq!(
        confirm(&a, draft, &ending(&second)).await,
        E2eeAnswer::Stale
    );
    assert_eq!(on_server(&server), [entry_of(&key)]);
}

#[tokio::test(start_paused = true)]
async fn a_new_key_that_was_sent_is_settled_first() {
    let server = server();
    let a = alone(&server).await;
    let key = made(&a).await;
    let (draft, second, _) = make(&a).await;
    server.fail_next("add_entries", 20, 500, None);
    assert_eq!(
        confirm(&a, draft, &ending(&second)).await,
        E2eeAnswer::Underway
    );
    assert_eq!(recover(&a, &key, None).await, E2eeAnswer::Underway);
    assert!(!resealing(&a.store));
}

#[tokio::test(start_paused = true)]
async fn a_key_taken_off_before_the_entry_arrives_lets_nothing_in() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    let sent = adds(&server);
    server.hold("add_entries");
    let answer = tokio::join!(recover(&b, &key, None), async {
        until("posted", || adds(&server) == sent + 1).await;
        let typed = RecoveryKey::read(&key).unwrap();
        let user = user_bytes(USER);
        let signer = typed.signing_key(user);
        let mut list = server.list(USER).unwrap();
        let seal = typed.seal_secret(user).public();
        let subject = subject_of(&signer, seal, Role::Recovery);
        list.append_remove(&signer, subject, &[]).unwrap();
        server.put_list(USER, &list);
        server.release("add_entries");
    })
    .0;
    assert_eq!(answer, E2eeAnswer::Replaced);
    assert_eq!(adds(&server), sent + 1);
    assert_eq!(b.rig.core.e2ee().phase, E2eePhase::Waiting);
}

#[tokio::test(start_paused = true)]
async fn the_key_is_not_taken_off_while_it_brings_older_messages_back() {
    let server = server();
    let (_a, b, key, _) = coming(&server).await;
    let removed = b.rig.core.e2ee_recovery_remove(entry_of(&key)).await;
    assert_eq!(removed, E2eeAnswer::Underway);
    server.release("keys");
    back(&server, &b, 3).await;
    assert_eq!(on_server(&server), [entry_of(&key)]);
}

#[tokio::test(start_paused = true)]
async fn taking_the_key_off_here_ends_its_use_before_it_is_off_the_list() {
    let server = server();
    let (_a, b, key) = listed_without(&server, 3).await;
    server.refuse("keys", 400, "BAD_REQUEST");
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    until("held", || older(&b) == NEEDS_KEY).await;
    server.hold("add_entries");
    assert_eq!(
        b.rig.core.e2ee_recovery_remove(entry_of(&key)).await,
        E2eeAnswer::Taken
    );
    server.allow("keys");
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Replaced);
    b.nudge();
    hours().await;
    assert_eq!(on_server(&server), [entry_of(&key)]);
    assert_eq!(sealed_to(&server, &id(&b)), 0);
}

#[tokio::test(start_paused = true)]
async fn a_device_in_doubt_is_told_so() {
    let server = server();
    let a = alone(&server).await;
    let key = made(&a).await;
    let store = a.store.clone();
    a.stop().await;
    for text in store.disk().files.values_mut() {
        let mut file: Value = serde_json::from_str(text).unwrap();
        let mut state: Value = serde_json::from_str(file["state"].as_str().unwrap()).unwrap();
        state["people"][USER]["claims_over"] = json!(true);
        file["state"] = json!(state.to_string());
        *text = file.to_string();
    }
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(recover(&a, &key, None).await, E2eeAnswer::Doubt);
    assert!(!resealing(&store));
}

/// A listed device that typed the key and was closed before anything came: the file has the
/// mark, and no key is in use.
async fn marked(server: &Arc<Server>) -> (Phone, Phone, String) {
    let (a, b, key, _) = coming(server).await;
    let store = b.store.clone();
    b.stop().await;
    server.release("keys");
    // A device that kept asking is stopped here, and counted.
    let once = looks(server) + 1;
    server.hold_after("missing", once);
    let b = Phone::start(server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(looks(server), once);
    server.release("missing");
    (a, b, key)
}

fn looks(server: &Server) -> usize {
    server.count("missing")
}

#[tokio::test(start_paused = true)]
async fn the_mark_names_the_key_that_was_typed() {
    let server = server();
    let (_a, b, key) = marked(&server).await;
    assert_eq!(mark_of(&b.store), Some(entry_of(&key)));
    assert_eq!(older(&b), NEEDS_KEY);
}

#[tokio::test(start_paused = true)]
async fn typing_the_current_key_moves_the_mark_to_it() {
    let server = server();
    let (a, b, _) = marked(&server).await;
    let (draft, second, _) = make(&a).await;
    assert_eq!(
        confirm(&a, draft, &ending(&second)).await,
        E2eeAnswer::Taken
    );
    hours().await;
    server.hold("keys");
    assert_eq!(recover(&b, &second, None).await, E2eeAnswer::Taken);
    assert_eq!(mark_of(&b.store), Some(entry_of(&second)));
    server.release("keys");
    back(&server, &b, 3).await;
}

#[tokio::test(start_paused = true)]
async fn a_marked_device_looks_once_and_again_only_for_something_new() {
    let server = server();
    let (_a, b, _) = marked(&server).await;
    let store = b.store.clone();
    b.stop().await;
    let before = looks(&server);
    // A device that kept asking would be stopped here, and counted.
    server.hold_after("missing", before + 2);
    let b = Phone::start(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    hours().await;
    assert_eq!(looks(&server), before + 1);
    b.nudge();
    hours().await;
    assert_eq!(looks(&server), before + 2);
    assert_eq!(older(&b), NEEDS_KEY);
}

#[tokio::test(start_paused = true)]
async fn a_marked_device_looks_again_when_its_list_changes() {
    let server = server();
    let (_a, b, _) = marked(&server).await;
    let before = looks(&server);
    // Read without being told of anything: the next reading of a tap.
    let mut list = server.list(USER).unwrap();
    let signer = {
        let theirs = b.store.secret().unwrap();
        let both = from_base64url(theirs.split(';').nth(2).unwrap()).unwrap();
        SigningKey::from_seed(both[..32].try_into().unwrap())
    };
    add_device(&mut list, &signer, 77);
    server.put_list(USER, &list);
    let read = b.rig.core.e2ee_recovery_remove("none".into()).await;
    assert_eq!(read, E2eeAnswer::Stale);
    hours().await;
    assert_eq!(looks(&server), before + 1);
}

#[tokio::test(start_paused = true)]
async fn nothing_lacking_ends_the_wait_for_the_key() {
    let server = server();
    let (a, b, _) = marked(&server).await;
    assert_eq!(a.rig.core.e2ee_send_older(id(&b)).await, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(older(&b), NEEDS_KEY);
    b.nudge();
    until("nothing is lacking", || older(&b) == BACK).await;
    assert!(!resealing(&b.store));
    let calls = looks(&server);
    b.nudge();
    hours().await;
    assert_eq!(looks(&server), calls);
}

#[tokio::test(start_paused = true)]
async fn a_look_that_fails_is_made_again_after_the_pauses_and_no_more() {
    let server = server();
    let (_a, b, _) = marked(&server).await;
    let before = looks(&server);
    server.refuse("missing", 500, "INTERNAL");
    server.hold_after("missing", before + 7);
    b.nudge();
    hours().await;
    let tries = looks(&server) - before;
    assert_eq!(tries, 7);
    hours().await;
    assert_eq!(looks(&server), before + tries);
    assert_eq!(older(&b), NEEDS_KEY);
}

/// An empty answer for a list that no longer names the key says nothing.
#[tokio::test(start_paused = true)]
async fn nothing_lacking_is_not_believed_once_the_key_is_off_the_list() {
    let server = server();
    let (a, b, key) = marked(&server).await;
    assert_eq!(a.rig.core.e2ee_send_older(id(&b)).await, E2eeAnswer::Taken);
    hours().await;
    server.hold("missing");
    let before = looks(&server);
    b.nudge();
    until("asked", || looks(&server) == before + 1).await;
    let typed = RecoveryKey::read(&key).unwrap();
    let user = user_bytes(USER);
    let signer = typed.signing_key(user);
    let mut list = server.list(USER).unwrap();
    let subject = subject_of(&signer, typed.seal_secret(user).public(), Role::Recovery);
    list.append_remove(&signer, subject, &[]).unwrap();
    server.put_list(USER, &list);
    server.release("missing");
    hours().await;
    assert_eq!(older(&b), SOME);
    assert!(!resealing(&b.store));
    let own = id(&b);
    assert_eq!(b.store.file().unwrap()["older"][&own], true);
}

#[tokio::test(start_paused = true)]
async fn while_the_key_is_asked_for_a_new_one_can_be_made_and_ends_the_mark() {
    let server = server();
    let (_a, b, _) = marked(&server).await;
    assert_eq!(older(&b), NEEDS_KEY);
    let (draft, second, replaces) = make(&b).await;
    assert!(replaces);
    assert_eq!(
        confirm(&b, draft, &ending(&second)).await,
        E2eeAnswer::Taken
    );
    hours().await;
    assert_eq!(older(&b), SOME);
    assert!(!resealing(&b.store));
}

#[tokio::test(start_paused = true)]
async fn while_the_key_is_asked_for_it_can_be_removed() {
    let server = server();
    let (_a, b, key) = marked(&server).await;
    assert_eq!(
        b.rig.core.e2ee_recovery_remove(entry_of(&key)).await,
        E2eeAnswer::Taken
    );
    hours().await;
    assert_eq!(older(&b), SOME);
    assert!(!resealing(&b.store));
}

#[tokio::test(start_paused = true)]
async fn held_work_does_not_keep_a_new_key_from_being_made() {
    let server = server();
    let (_a, b, key) = listed_without(&server, 3).await;
    server.refuse("keys", 400, "BAD_REQUEST");
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    until("held", || older(&b) == NEEDS_KEY).await;
    hours().await;
    let (draft, second, replaces) = make(&b).await;
    assert!(replaces);
    server.allow("keys");
    assert_eq!(
        confirm(&b, draft, &ending(&second)).await,
        E2eeAnswer::Taken
    );
    hours().await;
    assert_eq!(older(&b), SOME);
    assert_eq!(sealed_to(&server, &id(&b)), 0);
}

#[tokio::test(start_paused = true)]
async fn a_mark_for_another_key_is_not_shown_also_before_the_list_is_read() {
    let server = server();
    let (_a, b, _) = marked(&server).await;
    let store = b.store.clone();
    b.stop().await;
    for text in store.disk().files.values_mut() {
        let mut file: Value = serde_json::from_str(text).unwrap();
        file["reseal"] = json!("another");
        *text = file.to_string();
    }
    server.refuse("me", 500, "INTERNAL");
    let b = Phone::start(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    assert_eq!(older(&b), None);
    server.allow("me");
    b.nudge();
    hours().await;
    assert!(!resealing(&b.store));
}

#[tokio::test(start_paused = true)]
async fn a_device_added_and_taken_off_before_it_read_so_does_not_add_itself_again() {
    let server = server();
    let (key, _) = lost(&server, 3).await;
    let b = fresh(&server).await;
    let first = b.rig.core.e2ee().device_id.unwrap();
    let sent = adds(&server);
    server.lose("add_entries", 1);
    // The read that follows the post is held until this device is off the list again.
    server.hold_after("me", 1);
    tokio::join!(recover(&b, &key, None), async {
        until("posted", || adds(&server) == sent + 1).await;
        let typed = RecoveryKey::read(&key).unwrap();
        let signer = typed.signing_key(user_bytes(USER));
        let mut list = server.list(USER).unwrap();
        let subject = *list
            .active()
            .iter()
            .find(|s| {
                let id = semaphore_e2ee::device_id(&s.sign);
                uuid::Uuid::from_bytes(*id.as_bytes()).to_string() == first
            })
            .expect("added");
        list.append_remove(&signer, subject, &[]).unwrap();
        server.put_list(USER, &list);
        server.release("me");
    });
    hours().await;
    b.nudge();
    hours().await;
    assert_eq!(adds(&server), sent + 1);
    assert_eq!(b.rig.core.e2ee().phase, E2eePhase::Waiting);
    assert_ne!(b.rig.core.e2ee().device_id.unwrap(), first);
}

/// What the file says this device's own older messages came to.
fn own_missing(phone: &Phone) -> Value {
    phone.store.file().unwrap()["older"][&id(phone)].clone()
}

#[tokio::test(start_paused = true)]
async fn a_new_key_is_not_called_complete_after_messages_did_not_arrive() {
    let server = server();
    let (a, b, _) = marked(&server).await;
    assert_eq!(b.rig.core.e2ee_no(id(&a)).await, E2eeAnswer::Taken);
    hours().await;
    let (draft, second, _) = make(&b).await;
    assert_eq!(
        confirm(&b, draft, &ending(&second)).await,
        E2eeAnswer::Taken
    );
    hours().await;
    assert_eq!(older(&b), SOME);
    let recovery = b.rig.core.e2ee().recovery;
    assert!(
        matches!(
            recovery,
            E2eeRecovery::On {
                older: E2eeRecoveryOlder::SomeMissing,
                ..
            }
        ),
        "{recovery:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn another_device_is_sent_what_there_is_and_it_is_not_called_all() {
    let server = server();
    let (a, b, key) = marked(&server).await;
    let typed = b.rig.core.e2ee_recovery_remove(entry_of(&key)).await;
    assert_eq!(typed, E2eeAnswer::Taken);
    hours().await;
    assert_eq!(b.rig.core.e2ee_send_older(id(&a)).await, E2eeAnswer::Taken);
    hours().await;
    let row = super::history::row(&b, &id(&a));
    assert_eq!(row.note.as_deref(), Some(words::SOME_NOT_SENT));
}

#[tokio::test(start_paused = true)]
async fn finding_nothing_lacking_does_not_say_that_all_is_here() {
    let server = server();
    let (a, b, _) = marked(&server).await;
    let store = b.store.clone();
    let own = id(&b);
    b.stop().await;
    for text in store.disk().files.values_mut() {
        let mut file: Value = serde_json::from_str(text).unwrap();
        file["older"][&own] = json!(true);
        *text = file.to_string();
    }
    let b = Phone::start(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(a.rig.core.e2ee_send_older(id(&b)).await, E2eeAnswer::Taken);
    hours().await;
    b.nudge();
    until("nothing is lacking", || !resealing(&b.store)).await;
    assert_eq!(older(&b), SOME);
    assert_eq!(own_missing(&b), true);
}

#[tokio::test(start_paused = true)]
async fn typing_the_key_that_replaced_mine_says_nothing_is_missing_yet() {
    let server = server();
    let (a, b, _) = marked(&server).await;
    let (draft, second, _) = make(&a).await;
    assert_eq!(
        confirm(&a, draft, &ending(&second)).await,
        E2eeAnswer::Taken
    );
    hours().await;
    server.hold("keys");
    assert_eq!(recover(&b, &second, None).await, E2eeAnswer::Taken);
    assert!(own_missing(&b).is_null());
}

#[tokio::test(start_paused = true)]
async fn older_messages_are_said_to_be_back_until_that_is_closed() {
    let server = server();
    let (_a, b, key) = listed_without(&server, 3).await;
    assert_eq!(b.rig.core.e2ee_older_seen().await, E2eeAnswer::Stale);
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    back(&server, &b, 3).await;
    assert_eq!(b.rig.core.e2ee_older_seen().await, E2eeAnswer::Taken);
    assert_eq!(older(&b), None);
    let b = again(&server, b).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(older(&b), None);
    assert_eq!(own_missing(&b), false);
    // A later run says it again.
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    until("back again", || older(&b) == BACK).await;
}

#[tokio::test(start_paused = true)]
async fn a_key_taken_off_while_this_device_waits_is_still_said_once_let_in() {
    let server = server();
    let a = alone(&server).await;
    add_keys(&server, &id(&a), 3, None);
    let key = made(&a).await;
    let b = fresh(&server).await;
    server.refuse("add_entries", 400, "BAD_REQUEST");
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Failed);
    assert!(resealing(&b.store));
    server.allow("add_entries");
    assert_eq!(
        a.rig.core.e2ee_recovery_remove(entry_of(&key)).await,
        E2eeAnswer::Taken
    );
    hours().await;
    b.nudge();
    hours().await;
    assert!(!resealing(&b.store));
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(older(&b), SOME);
}

#[tokio::test(start_paused = true)]
async fn a_failing_repair_does_not_hold_up_the_look_for_older_messages() {
    let server = server();
    let (_a, b, _) = marked(&server).await;
    let (own, store) = (id(&b), b.store.clone());
    b.stop().await;
    add_keys(&server, &own, 1, None);
    server.refuse("seals", 503, "BUSY");
    let b = Phone::start_joined(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(older(&b), NEEDS_KEY);
    // What this device lacked arrives from elsewhere.
    for key in &mut server.rows.lock().unwrap().keys {
        key.seals.entry(own.clone()).or_insert_with(|| "x".into());
    }
    b.nudge();
    until("nothing is lacking", || older(&b) == BACK).await;
}

#[tokio::test(start_paused = true)]
async fn a_recovery_key_typed_during_a_repair_goes_first() {
    let server = server();
    let (a, b, key) = listed_without(&server, 3).await;
    let (own, other, store) = (id(&b), id(&a), b.store.clone());
    b.stop().await;
    add_keys(&server, &own, 1, None);
    let posts = server.rows.lock().unwrap().sealed_posts.len();
    let reads = server.count("keys");
    server.hold("keys");
    let b = Phone::start_joined(&server, &store, SID2).await;
    b.phase(E2eePhase::Listed).await;
    until("a repair is under way", || {
        server.count("keys") == reads + 1
    })
    .await;
    assert_eq!(recover(&b, &key, None).await, E2eeAnswer::Taken);
    until("the next read", || server.count("keys") == reads + 2).await;
    server.release("keys");
    back(&server, &b, 4).await;
    assert_eq!(opened_by(&server, &a), 4);
    let rows = server.rows.lock().unwrap();
    let targets: Vec<&str> = rows.sealed_posts[posts..]
        .iter()
        .map(|post| post.0.as_str())
        .collect();
    assert_eq!(targets, [own.as_str(), other.as_str()]);
}

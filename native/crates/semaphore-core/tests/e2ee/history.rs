//! Older messages: what another of my devices lacks is sealed to it, a page at a time. And
//! repair: the seals it lacks of keys it could read when they were written, without a tap.

use super::devices::*;
use super::opening::{
    Friend, Shown, WAITING, add_key, dms, open, row as sealed_row, says, shown, without_me,
};
use super::*;
use crate::common::apply;
use crate::common::e2ee::{FakeKey, PASSWORD};
use semaphore_core::CoreEvent;
use semaphore_core::e2ee::words;
use semaphore_core::model::{Conversation, MessageRow};
use semaphore_core::model::{E2eeAnswer, E2eeDevice, E2eeSignOut};
use semaphore_e2ee::{
    ChatId, DeviceId, Hash, Head, Header, Member, SealSecret, SigningKey as Writer, UserId,
    base64url,
};
use semaphore_wire::types::MessageDto;
use tokio::task::JoinHandle;
use tokio::time::Instant;

const PAGE: usize = 300;

fn device_id(id: &str) -> DeviceId {
    DeviceId::new(uuid::Uuid::parse_str(id).unwrap().into_bytes())
}

pub(super) fn id(phone: &Phone) -> String {
    phone.rig.core.e2ee().device_id.unwrap()
}

/// Adds `count` keys of a friend's, sealed to the device `to`. `head`: the head of my list their
/// headers name, the newest if `None`.
pub(super) fn add_keys(server: &Server, to: &str, count: usize, head: Option<Head>) -> Vec<String> {
    let list = server.list(USER).unwrap();
    let head = head.unwrap_or_else(|| list.head());
    let user = crate::common::e2ee::user_bytes(USER);
    let friend = crate::common::e2ee::user_bytes(OTHER_USER);
    let mut rows = server.rows.lock().unwrap();
    let mut refs = Vec::new();
    for _ in 0..count {
        let seed = u32::try_from(rows.keys.len()).unwrap();
        // Each key and its one-time seal keys from another run of bytes.
        let mut step = 0u8;
        let mut random = move |out: &mut [u8]| {
            step = step.wrapping_add(1);
            out.fill(step);
            out[..4].copy_from_slice(&seed.to_be_bytes());
        };
        let member = |user: UserId| Member { user, head };
        let (key, header) = Header::create(
            &mut random,
            &Writer::from_seed(&[9; 32]),
            friend,
            ChatId::new([3; 16]),
            (1, Hash([7; 32])),
            [member(user), member(friend)],
            &[],
        )
        .unwrap();
        let outer = Header::read_outer(&header).unwrap();
        let sealed =
            semaphore_e2ee::seal_outer(&mut random, &outer, &key, &list, device_id(to)).unwrap();
        let key_ref = base64url(outer.key_ref().as_bytes());
        rows.keys.push(FakeKey {
            key_ref: key_ref.clone(),
            header: base64url(&header),
            seals: HashMap::from([(to.to_owned(), base64url(&sealed))]),
        });
        refs.push(key_ref);
    }
    refs
}

/// The seal key in a device's secret store.
fn seal_secret(store: &Store) -> SealSecret {
    let secret = store.secret().unwrap();
    let both = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
    SealSecret::from_bytes(&both[32..].try_into().unwrap())
}

/// How many of the keys `b` has a seal of that its own seal key opens.
pub(super) fn opened_by(server: &Server, b: &Phone) -> usize {
    let (own, secret) = (id(b), seal_secret(&b.store));
    let rows = server.rows.lock().unwrap();
    rows.keys
        .iter()
        .filter_map(|key| {
            let header = Header::read_outer(&from_base64url(&key.header).unwrap()).unwrap();
            let sealed = from_base64url(key.seals.get(&own)?).unwrap();
            let opened = semaphore_e2ee::open_outer(&sealed, &header, device_id(&own), &secret);
            Some(opened.expect("a seal it can open"))
        })
        .count()
}

/// The refs of every post, in order.
pub(super) fn posted(server: &Server) -> Vec<Vec<String>> {
    let rows = server.rows.lock().unwrap();
    rows.sealed_posts
        .iter()
        .map(|post| post.1.clone())
        .collect()
}

fn todo(store: &Store) -> bool {
    let state = state_of(store);
    let todo = state["todo"].to_string();
    todo.contains("seal_history") || todo.contains("SealHistory")
}

pub(super) fn row(phone: &Phone, device: &str) -> E2eeDevice {
    let devices = phone.rig.core.e2ee().devices;
    devices.into_iter().find(|d| d.id == device).unwrap()
}

/// A listed device with `count` keys of its own, and one that waits.
async fn older(server: &Arc<Server>, count: usize) -> (Phone, Phone, Vec<String>) {
    let (a, b) = two(server).await;
    let refs = add_keys(server, &id(&a), count, None);
    (a, b, refs)
}

async fn let_in(a: &Phone, b: &Phone, older: bool) {
    let asked = waiting(a).await;
    assert_eq!(yes(a, &asked, older).await, E2eeAnswer::Taken);
    b.nudge();
    b.phase(E2eePhase::Listed).await;
}

/// Everything is sent, and nothing more is asked.
async fn all_sent(server: &Server, a: &Phone, b: &Phone, count: usize) {
    let own = id(b);
    let sealed = || {
        let rows = server.rows.lock().unwrap();
        rows.keys
            .iter()
            .filter(|key| key.seals.contains_key(&own))
            .count()
    };
    until("every key", || sealed() >= count).await;
    until("the task is done", || !todo(&a.store)).await;
    hours().await;
    assert_eq!(opened_by(server, b), count);
    assert!(a.store.file().unwrap().get("history").is_none());
    let calls = server.calls();
    hours().await;
    assert_eq!(server.calls(), calls);
}

#[tokio::test(start_paused = true)]
async fn three_thousand_keys_arrive_newest_first_a_page_at_a_time() {
    let server = server();
    let (a, b, refs) = older(&server, 3000).await;
    let_in(&a, &b, true).await;
    all_sent(&server, &a, &b, 3000).await;
    let posts = posted(&server);
    assert!(posts.iter().all(|post| post.len() == PAGE), "no page twice");
    let newest_first: Vec<String> = refs.into_iter().rev().collect();
    assert_eq!(posts.concat(), newest_first);
    // Ten full pages and the look that finds nothing more.
    let asked = ["missing", "keys", "seals"].map(|op| server.count(op));
    assert_eq!(asked, [11, 30, 10]);
    assert_eq!(server.rows.lock().unwrap().most_read, 100);
}

#[tokio::test(start_paused = true)]
async fn the_switch_off_sends_nothing() {
    let server = server();
    let (a, b, _) = older(&server, 3).await;
    let_in(&a, &b, false).await;
    hours().await;
    a.nudge();
    b.nudge();
    hours().await;
    for op in ["missing", "keys", "seals"] {
        assert_eq!(server.count(op), 0, "{op}");
    }
    assert_eq!(opened_by(&server, &b), 0);
}

#[tokio::test(start_paused = true)]
async fn the_question_offers_the_switch_and_the_row_the_button() {
    let server = server();
    let (a, b, _) = older(&server, PAGE + 5).await;
    let asked = waiting(&a).await;
    assert_eq!(
        a.rig.core.e2ee_ask(asked.id.clone()).await,
        E2eeAnswer::Taken
    );
    let question = a.rig.core.e2ee().question.unwrap();
    assert_eq!(
        question.older_label.as_deref(),
        Some("Show older messages too")
    );
    assert_eq!(
        question.older_hint.as_deref(),
        Some("Your encrypted messages from before today")
    );
    let_in(&a, &b, false).await;
    hours().await;

    let (own, other) = (id(&a), id(&b));
    assert!(!row(&a, &own).can_send_older && !row(&a, &own).sending_older);
    assert!(row(&a, &other).can_send_older && !row(&a, &other).sending_older);
    assert_eq!(
        a.rig.core.e2ee_send_older(own.clone()).await,
        E2eeAnswer::Stale
    );
    assert_eq!(
        a.rig.core.e2ee_send_older("nobody".into()).await,
        E2eeAnswer::Stale
    );
    server.hold("keys");
    assert_eq!(
        a.rig.core.e2ee_send_older(other.clone()).await,
        E2eeAnswer::Taken
    );
    until("under way", || server.count("keys") == 1).await;
    assert!(row(&a, &other).sending_older && !row(&a, &other).can_send_older);
    assert_eq!(
        sign_out(&a, E2eeSignOut::Ask).await,
        E2eeAnswer::SendingHistory
    );
    server.release("keys");
    all_sent(&server, &a, &b, PAGE + 5).await;
    assert!(row(&a, &other).can_send_older && !row(&a, &other).sending_older);
}

#[tokio::test(start_paused = true)]
async fn an_app_closed_at_any_point_goes_on_and_repeats_at_most_a_page() {
    // Listed and not read; read and sealed and not posted; posted and the answer lost; the
    // page's end stored.
    for point in ["looked", "sealed", "posted", "marked"] {
        let server = server();
        let count = 2 * PAGE + 7;
        let (a, b, _) = older(&server, count).await;
        let op = match point {
            "looked" => "keys",
            "sealed" => "seals",
            "posted" => {
                server.lose("seals", 100);
                "seals"
            }
            _ => "missing",
        };
        match point {
            "marked" => server.hold_after(op, 1),
            "posted" => {}
            _ => server.hold(op),
        }
        let_in(&a, &b, true).await;
        let calls = if point == "marked" { 2 } else { 1 };
        until("the point", || server.count(op) >= calls).await;
        let store = a.store.clone();
        a.stop().await;
        if point == "marked" {
            assert!(store.file().unwrap()["history"][&id(&b)]["before"].is_string());
        }
        server.release(op);
        server.lose(op, 0);
        let a = Phone::start(&server, &store, SID).await;
        all_sent(&server, &a, &b, count).await;
        let sent: usize = posted(&server).iter().map(Vec::len).sum();
        assert!(sent <= count + PAGE, "{point}: {sent}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_tap_during_a_page_is_answered_first() {
    let server = server();
    let (a, b, _) = older(&server, PAGE + 5).await;
    server.hold("keys");
    let_in(&a, &b, true).await;
    until("a page is under way", || server.count("keys") == 1).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let asked = waiting(&a).await;
    let before = server.count("add_entries");
    let pressed = Instant::now();
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    assert!(pressed.elapsed() < Duration::from_secs(1));
    // The new device does not wait for the page either, and it goes on after.
    until("added", || server.count("add_entries") > before).await;
    assert!(posted(&server).is_empty());
    server.release("keys");
    all_sent(&server, &a, &b, PAGE + 5).await;
}

#[tokio::test(start_paused = true)]
async fn a_target_that_leaves_half_way_gets_nothing_more() {
    let server = server();
    let (a, b, _) = older(&server, 2 * PAGE).await;
    server.hold_after("seals", 1);
    let_in(&a, &b, true).await;
    until("the second page", || server.count("seals") == 2).await;
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    a.nudge();
    server.release("seals");
    hours().await;
    // The one held was refused by the server; no other was made.
    assert_eq!(posted(&server).len(), 1);
    assert_eq!(server.count("seals"), 2);
    assert!(!todo(&a.store));
    assert!(a.store.file().unwrap().get("history").is_none());
}

#[tokio::test(start_paused = true)]
async fn a_no_stops_the_sending_before_the_removal_is_through() {
    let server = server();
    let (a, b, _) = older(&server, PAGE + 5).await;
    server.hold("keys");
    let_in(&a, &b, true).await;
    until("a page is under way", || server.count("keys") == 1).await;
    // The removal can't be sent yet.
    server.refuse("add_entries", 503, "BUSY");
    server.refuse("end_session", 503, "BUSY");
    let asked = server.count("keys") + server.count("missing");
    assert_eq!(a.rig.core.e2ee_no(id(&b)).await, E2eeAnswer::Taken);
    server.release("keys");
    hours().await;
    assert!(posted(&server).is_empty());
    assert_eq!(server.count("keys") + server.count("missing"), asked);
}

#[tokio::test(start_paused = true)]
async fn seals_made_on_a_list_that_moved_are_not_sent() {
    let server = server();
    let (a, b, _) = older(&server, 5).await;
    server.hold("keys");
    let_in(&a, &b, true).await;
    until("a page is under way", || server.count("keys") == 1).await;
    // B takes itself off while the keys are on their way.
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    a.nudge();
    server.release("keys");
    hours().await;
    assert_eq!(server.count("seals"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_page_is_sealed_again_when_the_list_moves_under_it() {
    let server = server();
    let (a, b, _) = older(&server, 5).await;
    server.hold("keys");
    let_in(&a, &b, true).await;
    until("a page is under way", || server.count("keys") == 1).await;
    let held = Instant::now();
    // The other device lets a third one in: my list has a new head, and B stays on it.
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let asked = waiting(&b).await;
    assert_eq!(yes(&b, &asked, false).await, E2eeAnswer::Taken);
    c.nudge();
    c.phase(E2eePhase::Listed).await;
    a.nudge();
    // Within the time a call has.
    assert!(held.elapsed() < Duration::from_secs(45));
    server.release("keys");
    all_sent(&server, &a, &b, 5).await;
    // Listed, read and sealed again; the seals of the earlier head were never sent.
    assert_eq!(server.count("missing"), 2);
    assert_eq!(posted(&server).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_key_that_names_a_head_i_never_had_is_not_sealed() {
    let server = server();
    let (a, b) = two(&server).await;
    let own = id(&a);
    let mut ahead = server.list(USER).unwrap().head();
    ahead.number += 5;
    ahead.hash = Hash([1; 32]);
    add_keys(&server, &own, 2, Some(ahead));
    add_keys(&server, &own, 3, None);
    let_in(&a, &b, true).await;
    all_sent(&server, &a, &b, 3).await;
}

#[tokio::test(start_paused = true)]
async fn a_page_that_can_not_be_opened_does_not_stop_the_older_ones() {
    let server = server();
    let (a, b) = two(&server).await;
    let own = id(&a);
    add_keys(&server, &own, 5, None);
    let bad = add_keys(&server, &own, PAGE, None);
    for key in &mut server.rows.lock().unwrap().keys {
        if bad.contains(&key.key_ref) {
            key.seals.insert(own.clone(), base64url(&[1; 81]));
        }
    }
    let_in(&a, &b, true).await;
    all_sent(&server, &a, &b, 5).await;
    assert_eq!(posted(&server).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn keys_of_an_earlier_device_of_this_one_are_sent() {
    let server = server();
    let (a, b) = two(&server).await;
    let before = id(&a);
    add_keys(&server, &before, 4, None);
    // Started over by the other device, and then by this one, which keeps its earlier keys.
    assert_eq!(start_over(&b, PASSWORD).await, E2eeAnswer::Taken);
    let sessions = vec![SID.to_owned(), SID2.to_owned()];
    server.rows.lock().unwrap().sessions = sessions;
    a.nudge();
    a.phase(E2eePhase::Stopped(E2eeStopped::StartedOver)).await;
    assert_eq!(start_over(&a, PASSWORD).await, E2eeAnswer::Taken);
    let own = id(&a);
    assert_ne!(own, before);
    // The server lists a key only while an active device has a seal of it.
    for key in &mut server.rows.lock().unwrap().keys {
        key.seals.insert(own.clone(), base64url(&[1; 81]));
    }
    // The fake would end this session for the device it replaced in it.
    let gone = |row: &Value| row["id"] == before.as_str();
    server.rows.lock().unwrap().devices.retain(|row| !gone(row));
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let_in(&a, &c, true).await;
    all_sent(&server, &a, &c, 4).await;
}

#[tokio::test(start_paused = true)]
async fn a_chat_that_is_gone_ends_the_work() {
    let server = server();
    let (a, b, refs) = older(&server, PAGE + 5).await;
    // Each seal is answered `unknown`.
    server.rows.lock().unwrap().gone_chats = refs.into_iter().collect();
    let_in(&a, &b, true).await;
    until("the end", || server.count("seals") > 0 && !todo(&a.store)).await;
    let calls = server.calls();
    hours().await;
    assert_eq!(server.calls(), calls);
    assert_eq!(opened_by(&server, &b), 0);
    assert_eq!(server.count("seals"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_post_that_is_not_found_is_made_again_after_pauses_and_then_waits() {
    let server = server();
    let (a, b, _) = older(&server, PAGE + 5).await;
    server.refuse("seals", 404, "NOT_FOUND");
    let began = Instant::now();
    let_in(&a, &b, true).await;
    // The first try and one after each pause.
    until("the tries", || server.count("seals") == 7).await;
    assert!(began.elapsed() >= Duration::from_secs(1 + 2 + 5 + 15 + 60 + 300));
    let calls = server.calls();
    hours().await;
    assert_eq!(server.calls(), calls);
    // Nothing was stored, so the end of no page is kept and the task stays.
    assert!(a.store.file().unwrap().get("history").is_none());
    assert!(todo(&a.store));
    server.allow("seals");
    a.nudge();
    all_sent(&server, &a, &b, PAGE + 5).await;
}

#[tokio::test(start_paused = true)]
async fn two_chats_deleted_one_after_the_other_leave_everything_else_to_arrive() {
    let server = server();
    let (a, b, _) = older(&server, PAGE + 5).await;
    server.fail_next("seals", 2, 404, None);
    let_in(&a, &b, true).await;
    all_sent(&server, &a, &b, PAGE + 5).await;
    assert_eq!(server.count("seals"), 4);
}

#[tokio::test(start_paused = true)]
async fn a_conflict_is_tried_again() {
    let server = server();
    let (a, b, _) = older(&server, 5).await;
    server.fail_next("seals", 2, 409, None);
    let_in(&a, &b, true).await;
    all_sent(&server, &a, &b, 5).await;
    assert_eq!(server.count("seals"), 3);
}

#[tokio::test(start_paused = true)]
async fn the_wait_the_server_asks_for_is_kept() {
    for op in ["missing", "keys", "seals"] {
        let server = server();
        let (a, b, _) = older(&server, 5).await;
        server.fail_next(op, 1, 429, Some(40_000));
        let_in(&a, &b, true).await;
        until("refused", || server.count(op) == 1).await;
        let refused = Instant::now();
        // Something new does not shorten it.
        a.nudge();
        until("asked again", || server.count(op) == 2).await;
        assert!(refused.elapsed() >= Duration::from_secs(39), "{op}");
        all_sent(&server, &a, &b, 5).await;
        // The page is kept while it waits: only the refused request is made again.
        let calls = ["missing", "keys", "seals"].map(|op| server.count(op));
        let once_more = ["missing", "keys", "seals"].map(|other| 1 + usize::from(other == op));
        assert_eq!(calls, once_more, "{op}");
    }
}

#[tokio::test(start_paused = true)]
async fn asked_to_wait_again_and_again_it_does_not_give_up() {
    let server = server();
    let (a, b, _) = older(&server, 5).await;
    server.fail_next("seals", 10, 429, Some(1_000));
    let_in(&a, &b, true).await;
    all_sent(&server, &a, &b, 5).await;
    assert_eq!(server.count("seals"), 11);
}

#[tokio::test(start_paused = true)]
async fn a_refused_mark_starts_again_from_the_newest() {
    let server = server();
    let count = 2 * PAGE;
    let (a, b, _) = older(&server, count).await;
    server.hold_after("missing", 1);
    let_in(&a, &b, true).await;
    until("the second look", || server.count("missing") == 2).await;
    let mark = a.store.file().unwrap()["history"][&id(&b)]["before"]
        .as_str()
        .unwrap()
        .to_owned();
    server
        .rows
        .lock()
        .unwrap()
        .keys
        .retain(|key| key.key_ref != mark);
    server.release("missing");
    all_sent(&server, &a, &b, count - 1).await;
}

#[tokio::test(start_paused = true)]
async fn a_refusal_waits_for_something_new() {
    let server = server();
    let (a, b, _) = older(&server, 5).await;
    server.refuse("missing", 400, "BAD_REQUEST");
    let_in(&a, &b, true).await;
    until("asked", || server.count("missing") == 1).await;
    hours().await;
    assert_eq!(server.count("missing"), 1);
    assert!(todo(&a.store), "the task stays");
    server.allow("missing");
    a.nudge();
    all_sent(&server, &a, &b, 5).await;
}

/// Nothing is asked again and again: the pauses are kept, and then it waits for something new.
async fn waits_out(server: &Server, a: &Phone, looks: usize) {
    hours().await;
    let calls = server.calls();
    assert!(
        server.count("missing") <= looks,
        "{}",
        server.count("missing")
    );
    hours().await;
    assert_eq!(server.calls(), calls);
    assert!(todo(&a.store), "the task stays");
}

/// Gives every key of `bad` a seal for `to` that does not open.
fn spoil(server: &Server, to: &str, bad: &[String]) {
    for key in &mut server.rows.lock().unwrap().keys {
        if bad.contains(&key.key_ref) {
            key.seals.insert(to.to_owned(), base64url(&[1; 81]));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_that_gives_the_same_page_again_is_waited_for() {
    let server = server();
    let (a, b) = two(&server).await;
    let own = id(&a);
    let bad = add_keys(&server, &own, PAGE + 1, None);
    spoil(&server, &own, &bad);
    server.rows.lock().unwrap().same_page = true;
    let began = Instant::now();
    let_in(&a, &b, true).await;
    until("the second look", || server.count("missing") == 2).await;
    // The first page, then one look after each pause.
    waits_out(&server, &a, 8).await;
    assert!(began.elapsed() >= Duration::from_secs(1 + 2 + 5 + 15 + 60 + 300));
}

#[tokio::test(start_paused = true)]
async fn a_mark_refused_every_time_starts_again_once_and_then_pauses() {
    let server = server();
    let (a, b) = two(&server).await;
    let own = id(&a);
    // A full page that gives nothing to post: every round is looks alone.
    let bad = add_keys(&server, &own, PAGE + 1, None);
    spoil(&server, &own, &bad);
    server.rows.lock().unwrap().forget_before = true;
    let began = Instant::now();
    let_in(&a, &b, true).await;
    waits_out(&server, &a, 40).await;
    assert!(began.elapsed() >= Duration::from_secs(1 + 2 + 5 + 15 + 60 + 300));
}

#[tokio::test(start_paused = true)]
async fn only_refs_of_the_right_form_are_read_or_stored() {
    let server = server();
    let (a, b, _) = older(&server, 3).await;
    {
        let mut rows = server.rows.lock().unwrap();
        let mut odd = rows.keys[0].clone();
        odd.key_ref = "no&ref".into();
        rows.keys.push(odd);
    }
    let_in(&a, &b, true).await;
    until("the task is done", || !todo(&a.store)).await;
    assert_eq!(posted(&server)[0].len(), 3);
    assert_eq!(row(&a, &id(&b)).note.as_deref(), Some(words::SOME_NOT_SENT));
}

#[tokio::test(start_paused = true)]
async fn many_pages_that_can_not_be_opened_are_got_through_with_a_pause_now_and_then() {
    let server = server();
    let (a, b) = two(&server).await;
    let own = id(&a);
    add_keys(&server, &own, 5, None);
    let bad = add_keys(&server, &own, 12 * PAGE, None);
    spoil(&server, &own, &bad);
    let began = Instant::now();
    let_in(&a, &b, true).await;
    until("the end", || !todo(&a.store)).await;
    assert_eq!(posted(&server).concat().len(), 5);
    let took = began.elapsed();
    assert!(took >= Duration::from_secs(5), "{took:?}");
    assert!(took < Duration::from_secs(60), "{took:?}");
}

#[tokio::test(start_paused = true)]
async fn a_row_says_when_some_were_left_out_and_a_restart_keeps_count() {
    let server = server();
    let (a, b) = two(&server).await;
    let own = id(&a);
    add_keys(&server, &own, 5, None);
    let bad = add_keys(&server, &own, PAGE, None);
    spoil(&server, &own, &bad);
    // Closed after the end of the page that gave nothing was stored.
    server.hold_after("missing", 1);
    let_in(&a, &b, true).await;
    until("the second look", || server.count("missing") == 2).await;
    let other = id(&b);
    let store = a.store.clone();
    a.stop().await;
    assert_eq!(store.file().unwrap()["history"][&other]["missing"], true);
    server.release("missing");
    let a = Phone::start(&server, &store, SID).await;
    until("the end", || !todo(&a.store)).await;
    hours().await;
    assert_eq!(a.store.file().unwrap()["older"][&other], true);
    let shown = row(&a, &other);
    assert_eq!(shown.note.as_deref(), Some(words::SOME_NOT_SENT));
    assert!(shown.can_send_older);

    // The keys can be opened now: sent again, and nothing is left out.
    {
        let mut rows = server.rows.lock().unwrap();
        rows.keys.retain(|key| !bad.contains(&key.key_ref));
    }
    assert_eq!(
        a.rig.core.e2ee_send_older(other.clone()).await,
        E2eeAnswer::Taken
    );
    until("sent again", || !todo(&a.store)).await;
    hours().await;
    assert_eq!(a.store.file().unwrap()["older"][&other], false);
    assert_eq!(row(&a, &other).note, None);

    // A device that leaves the list takes its outcome with it.
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    a.nudge();
    hours().await;
    assert!(a.store.file().unwrap().get("older").is_none());
}

#[tokio::test(start_paused = true)]
async fn a_page_of_two_reads_is_listed_again_when_the_list_moves_between_them() {
    let server = server();
    let (a, b, _) = older(&server, 150).await;
    server.hold_after("keys", 1);
    let_in(&a, &b, true).await;
    until("the second read", || server.count("keys") == 2).await;
    // This device lets a third one in: my list has a new head, and B stays on it.
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let asked = waiting(&a).await;
    let added = server.count("add_entries");
    assert_eq!(yes(&a, &asked, false).await, E2eeAnswer::Taken);
    until("added", || server.count("add_entries") > added).await;
    c.nudge();
    c.phase(E2eePhase::Listed).await;
    server.release("keys");
    all_sent(&server, &a, &b, 150).await;
    assert_eq!(server.count("missing"), 2);
    assert_eq!(posted(&server).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_refused_device_that_is_still_listed_is_sent_nothing() {
    let server = server();
    let (a, b, _) = older(&server, 5).await;
    server.hold("keys");
    let_in(&a, &b, true).await;
    until("a page is under way", || server.count("keys") == 1).await;
    let other = id(&b);
    let store = a.store.clone();
    a.stop().await;
    // Refused, with no room for one more removal: the rules queue none.
    super::edges::edit_state(&store, |state| {
        state["own"]["refused"] = json!([other]);
        let full: Vec<Value> = (0..1024)
            .map(|at| json!({ "device": format!("gone-{at}"), "generation": 1 }))
            .collect();
        state["own"]["removing"] = json!(full);
    });
    server.release("keys");
    let asked = server.count("keys") + server.count("missing");
    let a = Phone::start(&server, &store, SID).await;
    a.phase(E2eePhase::Listed).await;
    hours().await;
    assert!(posted(&server).is_empty());
    assert_eq!(server.count("keys") + server.count("missing"), asked);
    assert!(todo(&a.store));
    assert_eq!(a.rig.core.e2ee_send_older(other).await, E2eeAnswer::Stale);
}

#[tokio::test(start_paused = true)]
async fn a_key_with_the_header_of_another_is_not_sealed() {
    let server = server();
    let (a, b, refs) = older(&server, 3).await;
    {
        let mut rows = server.rows.lock().unwrap();
        let (header, seals) = (rows.keys[0].header.clone(), rows.keys[0].seals.clone());
        rows.keys[1].header = header;
        rows.keys[1].seals = seals;
    }
    let_in(&a, &b, true).await;
    until("the task is done", || !todo(&a.store)).await;
    let sent = posted(&server).concat();
    assert_eq!(sent, [refs[2].clone(), refs[0].clone()]);
}

#[tokio::test(start_paused = true)]
async fn only_the_keys_asked_for_are_sealed() {
    let server = server();
    let (a, b) = two(&server).await;
    let refs = add_keys(&server, &id(&a), 3, None);
    {
        let mut rows = server.rows.lock().unwrap();
        let mut more = rows.keys[0].clone();
        // Sealed for the other device already, so it is not listed as lacking.
        more.seals.insert(id(&b), base64url(&[1; 81]));
        rows.keys[0] = more;
        rows.unasked = vec![refs[0].clone()];
    }
    let_in(&a, &b, true).await;
    until("the task is done", || !todo(&a.store)).await;
    let sent = posted(&server).concat();
    assert_eq!(sent, [refs[2].clone(), refs[1].clone()]);
}

/// A connection later: every phone reads the server again, and repair has its turn.
async fn next_connection(phone: &Phone) {
    phone.reconnect();
    hours().await;
}

/// A chat with one message, as a screen of `phone` has it.
struct Screen {
    rows: Vec<MessageRow>,
    driven: JoinHandle<()>,
}

impl Screen {
    async fn open(phone: &Phone, message: &MessageDto) -> Self {
        let chat = message.direct_message_group_id.clone().unwrap();
        let backend = &phone.rig.backend;
        backend.w2.answer("dms", without_me(dms(OTHER_USER)));
        let history = vec![message.clone()];
        backend
            .messages
            .lock()
            .unwrap()
            .insert(chat.clone(), history);
        let core = phone.rig.core.clone();
        let driven = tokio::spawn(async move { core.drive().await });
        hours().await;
        let conversation = Conversation::DirectMessage { id: chat };
        let core = &phone.rig.core;
        core.open_conversation(conversation).await.unwrap();
        let rows = Vec::new();
        Self { rows, driven }
    }

    /// What the message's row shows now.
    async fn shows(&mut self, phone: &Phone) -> Shown {
        hours().await;
        for event in phone.rig.events.take() {
            if let CoreEvent::MessagesChanged { ops, .. } = event {
                apply(&mut self.rows, &ops);
            }
        }
        shown(&self.rows[0])
    }
}

#[tokio::test(start_paused = true)]
async fn a_bad_seal_is_deleted_made_again_by_the_other_device_and_the_row_opens() {
    let server = server();
    let (a, b) = pair(&server).await;
    let friend = Friend::new();
    server.put_list(OTHER_USER, &friend.list);
    let theirs = friend.list.head();
    let key = add_key(
        &server,
        &friend.sign,
        &friend.list,
        &id(&a),
        1,
        theirs,
        None,
    );
    let bad = base64url(&[1; 81]);
    server.rows.lock().unwrap().keys[0]
        .seals
        .insert(id(&b), bad);
    let message = sealed_row(&friend.sign, &key, 1, 0, says("a quince jam"));
    let mut screen = Screen::open(&b, &message).await;
    assert!(screen.shows(&b).await == WAITING);
    assert_eq!(server.count("delete_seal"), 1);
    assert!(posted(&server).is_empty());

    next_connection(&a).await;
    assert_eq!(posted(&server), [[key.key_ref.clone()]]);
    assert_eq!(opened_by(&server, &b), 1);
    next_connection(&b).await;
    assert!(screen.shows(&b).await == open("a quince jam"));
    screen.driven.abort();
}

#[tokio::test(start_paused = true)]
async fn a_device_that_was_not_listed_when_a_key_was_made_gets_nothing_of_it() {
    let server = server();
    let (a, b, _) = older(&server, 3).await;
    let_in(&a, &b, false).await;
    let looked = server.count("missing");
    next_connection(&a).await;
    assert_eq!(server.count("missing"), looked + 1);
    assert!(posted(&server).is_empty());
    // One made since B is on the list is another matter.
    let since = add_keys(&server, &id(&a), 1, None);
    next_connection(&a).await;
    assert_eq!(posted(&server), [since]);
}

#[tokio::test(start_paused = true)]
async fn repair_covers_one_page_a_connection() {
    let server = server();
    let (a, b) = pair(&server).await;
    let refs = add_keys(&server, &id(&a), PAGE + 5, None);
    let looked = server.count("missing");
    // Nothing but a new connection brings it.
    a.nudge();
    hours().await;
    assert_eq!(server.count("missing"), looked);
    next_connection(&a).await;
    assert_eq!(server.count("missing"), looked + 1);
    assert_eq!(posted(&server).len(), 1);
    assert_eq!(opened_by(&server, &b), PAGE);
    a.nudge();
    hours().await;
    assert_eq!(server.count("missing"), looked + 1);
    assert!(a.store.file().unwrap().get("history").is_none());
    next_connection(&a).await;
    assert_eq!(opened_by(&server, &b), refs.len());
}

#[tokio::test(start_paused = true)]
async fn nothing_is_repaired_for_a_device_that_leaves_while_its_page_is_read() {
    let server = server();
    let (a, b) = pair(&server).await;
    add_keys(&server, &id(&a), 3, None);
    server.hold("keys");
    a.reconnect();
    until("a page is under way", || server.count("keys") == 1).await;
    assert_eq!(sign_out(&b, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    a.nudge();
    server.release("keys");
    hours().await;
    assert_eq!(server.count("seals"), 0);
}

#[tokio::test(start_paused = true)]
async fn repair_waits_while_my_list_can_not_be_read_again() {
    let server = server();
    let (a, _b) = pair(&server).await;
    add_keys(&server, &id(&a), 3, None);
    let looked = server.count("missing");
    server.refuse("me", 503, "BUSY");
    next_connection(&a).await;
    assert_eq!(server.count("missing"), looked);
    assert!(posted(&server).is_empty());
}

#[tokio::test(start_paused = true)]
async fn repair_is_for_app_devices_not_for_the_recovery_key() {
    let server = server();
    let (a, _b) = pair(&server).await;
    super::recovery_make::made(&a).await;
    hours().await;
    let looked = server.count("missing");
    next_connection(&a).await;
    assert_eq!(server.count("missing"), looked + 1);
}

/// Three listed devices. The first, A, was then closed, and has `count` keys the others lack.
async fn three_and_a_closed(server: &Arc<Server>, count: usize) -> (Store, Phone, Phone) {
    let (a, b) = pair(server).await;
    let c = Phone::start(server, &Store::new(server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let_in(&a, &c, false).await;
    hours().await;
    let (own, store) = (id(&a), a.store.clone());
    a.stop().await;
    add_keys(server, &own, count, None);
    (store, b, c)
}

/// The targets of every post, in order.
fn targets(server: &Server) -> Vec<String> {
    let rows = server.rows.lock().unwrap();
    rows.sealed_posts
        .iter()
        .map(|post| post.0.clone())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_run_that_begins_in_the_rooms_repairs_once() {
    let server = server();
    let (a, b) = pair(&server).await;
    let (own, store) = (id(&a), a.store.clone());
    a.stop().await;
    add_keys(&server, &own, 3, None);
    let looked = server.count("missing");
    let _a = Phone::start_joined(&server, &store, SID).await;
    hours().await;
    assert_eq!(server.count("missing"), looked + 1);
    assert_eq!(opened_by(&server, &b), 3);
}

#[tokio::test(start_paused = true)]
async fn a_run_that_begins_outside_the_rooms_repairs_once_they_are_joined() {
    let server = server();
    let (a, b) = pair(&server).await;
    let (own, store) = (id(&a), a.store.clone());
    a.stop().await;
    add_keys(&server, &own, 3, None);
    let looked = server.count("missing");
    // Joined once, dropped, and connected again.
    let socket = vec![subscribed(), dropped(), connected()];
    let a = Phone::start_on(&server, &store, USER, SID, socket).await;
    hours().await;
    assert_eq!(server.count("missing"), looked);
    a.rig.core.ingest(subscribed());
    hours().await;
    assert_eq!(server.count("missing"), looked + 1);
    assert_eq!(opened_by(&server, &b), 3);
}

#[tokio::test(start_paused = true)]
async fn a_refused_repair_lets_the_next_device_have_its_turn() {
    let server = server();
    let (store, b, c) = three_and_a_closed(&server, 1).await;
    server.fail_next("seals", 1, 400, None);
    let a = Phone::start_joined(&server, &store, SID).await;
    hours().await;
    assert_eq!((opened_by(&server, &b), opened_by(&server, &c)), (0, 1));
    // The refused one is not asked for again on this connection.
    a.nudge();
    hours().await;
    assert_eq!(server.count("seals"), 2);
    next_connection(&a).await;
    assert_eq!(opened_by(&server, &b), 1);
}

#[tokio::test(start_paused = true)]
async fn a_repair_out_of_pauses_lets_the_next_device_have_its_turn() {
    let server = server();
    let (store, b, c) = three_and_a_closed(&server, 1).await;
    // The first try and one after each pause.
    server.fail_next("seals", 7, 503, None);
    let _a = Phone::start_joined(&server, &store, SID).await;
    hours().await;
    assert_eq!((opened_by(&server, &b), opened_by(&server, &c)), (0, 1));
    assert_eq!(server.count("seals"), 8);
}

#[tokio::test(start_paused = true)]
async fn a_tap_for_older_messages_does_not_wait_for_a_repair() {
    let server = server();
    let (store, b, c) = three_and_a_closed(&server, 3).await;
    let looked = server.count("missing");
    server.hold_after("missing", 0);
    let a = Phone::start_joined(&server, &store, SID).await;
    until("repair looks", || server.count("missing") == looked + 1).await;
    let pressed = Instant::now();
    assert_eq!(a.rig.core.e2ee_send_older(id(&c)).await, E2eeAnswer::Taken);
    until("the next look", || server.count("missing") == looked + 2).await;
    assert!(pressed.elapsed() < Duration::from_secs(10));
    server.release("missing");
    hours().await;
    // Then the device whose repair gave way.
    assert_eq!(targets(&server), [id(&c), id(&b)]);
}

#[tokio::test(start_paused = true)]
async fn older_messages_asked_for_with_the_yes_go_before_a_repair() {
    let server = server();
    let (a, b) = pair(&server).await;
    let c = Phone::start(&server, &Store::new(&server), SID3).await;
    c.phase(E2eePhase::Waiting).await;
    let (own, store) = (id(&a), a.store.clone());
    a.stop().await;
    add_keys(&server, &own, 3, None);
    server.hold("keys");
    let a = Phone::start_joined(&server, &store, SID).await;
    until("a repair is under way", || server.count("keys") == 1).await;
    let asked = waiting(&a).await;
    assert_eq!(yes(&a, &asked, true).await, E2eeAnswer::Taken);
    until("the next read", || server.count("keys") == 2).await;
    server.release("keys");
    hours().await;
    assert_eq!(targets(&server), [id(&c), id(&b)]);
}

#[tokio::test(start_paused = true)]
async fn signing_out_during_a_repair_does_not_wait_and_sends_nothing() {
    let server = server();
    let (a, _b) = pair(&server).await;
    let (own, store) = (id(&a), a.store.clone());
    a.stop().await;
    add_keys(&server, &own, 3, None);
    server.hold("keys");
    let a = Phone::start_joined(&server, &store, SID).await;
    until("a repair is under way", || server.count("keys") == 1).await;
    let pressed = Instant::now();
    assert_eq!(sign_out(&a, E2eeSignOut::Ask).await, E2eeAnswer::Taken);
    assert!(pressed.elapsed() < Duration::from_secs(10));
    server.release("keys");
    hours().await;
    assert_eq!(server.count("seals"), 0);
}

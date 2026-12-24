//! #1415: where reopening a conversation lands, and when its messages are marked read.

mod common;

use common::*;
use semaphore_core::cache::keys;
use semaphore_core::model::{Conversation, Landing, ListOp};
use semaphore_core::platform::{CoreError, CoreEvent};
use semaphore_wire::enums::ErrorCode;
use semaphore_wire::events::MARK_AS_READ;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

type Opening = JoinHandle<Result<(), CoreError>>;

fn counts(last_read: &str, unread: i64) -> Vec<Value> {
    vec![json!({
        "channelId": CHANNEL,
        "unreadCount": unread,
        "mentionCount": 0,
        "lastReadMessageId": last_read,
    })]
}

async fn set_counts(rig: &Rig, counts: Vec<Value>) {
    *rig.backend.unread.lock().unwrap() = counts;
    rig.core.invalidate(&keys::op(keys::UNREAD));
    rig.core.run_until_idle().await;
}

/// Signed in, with these counts held and the channel listed (for its unread number).
async fn rig_with(history_len: usize, unread: Vec<Value>) -> Rig {
    let rig = Rig::new();
    rig.backend.channels.lock().unwrap().push(json!({
        "id": CHANNEL, "name": CHANNEL, "communityId": "comm", "type": "TEXT", "position": 1,
        "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    }));
    *rig.backend.unread.lock().unwrap() = unread;
    let rig = rig.signed_in().await;
    rig.backend.set_messages(history("m", history_len));
    rig.core.channels("comm".into());
    rig.core.run_until_idle().await;
    rig
}

async fn open(rig: &Rig) {
    rig.core.open_conversation_unread(channel()).await.unwrap();
}

/// Opens the channel, jumps far back (the window stops short of the newest), leaves, and then has
/// these counts.
async fn left_in_history(unread: Vec<Value>) -> Rig {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    rig.core
        .open_conversation_at(channel(), "m-20".into())
        .await
        .unwrap();
    assert!(!rig.core.at_live_edge(channel()));
    rig.core.close_conversation(channel());
    set_counts(&rig, unread).await;
    rig.sync();
    // The next screen starts with an empty list.
    rig.rows.clear();
    rig
}

fn pages(rig: &Rig) -> u64 {
    rig.backend.page_requests.load(Ordering::SeqCst)
}

fn requests(rig: &Rig) -> u64 {
    pages(rig) + rig.backend.around_requests.load(Ordering::SeqCst)
}

fn landed(events: &[CoreEvent]) -> Vec<(u64, Landing)> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::Landed { id, at, .. } => Some((*id, at.clone())),
            _ => None,
        })
        .collect()
}

fn one_landing(events: &[CoreEvent]) -> Landing {
    let mut all = landed(events);
    assert_eq!(all.len(), 1, "{events:?}");
    all.remove(0).1
}

fn has_reset(events: &[CoreEvent]) -> bool {
    ops_of(events)
        .iter()
        .flatten()
        .any(|op| matches!(op, ListOp::Reset { .. }))
}

fn has_row(rig: &Rig, id: &str) -> bool {
    rig.ids().iter().any(|held| held == id)
}

fn unread_at(rig: &Rig, id: &str) -> Landing {
    Landing::Unread {
        after_seq: rig.row(id).seq,
    }
}

fn message_at(id: &str) -> Landing {
    Landing::Message {
        message_id: id.into(),
    }
}

async fn until(taken: impl Fn() -> bool) {
    for _ in 0..10_000 {
        if taken() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("never happened");
}

async fn drain() {
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
}

/// Holds the next newest page.
fn hold_page(rig: &Rig) -> oneshot::Sender<()> {
    let (release, gate) = oneshot::channel();
    *rig.backend.gate.lock().unwrap() = Some(gate);
    release
}

fn hold_around(rig: &Rig) -> oneshot::Sender<()> {
    let (release, gate) = oneshot::channel();
    *rig.backend.around_gate.lock().unwrap() = Some(gate);
    release
}

fn visit(rig: &Rig) -> Opening {
    let core = rig.core.clone();
    tokio::spawn(async move { core.open_conversation_unread(channel()).await })
}

fn jump(rig: &Rig, id: &str) -> Opening {
    let core = rig.core.clone();
    let id = id.to_owned();
    tokio::spawn(async move { core.open_conversation_at(channel(), id).await })
}

/// A visit whose newest page is on its way.
async fn held_visit(rig: &Rig) -> (oneshot::Sender<()>, Opening) {
    let release = hold_page(rig);
    let opening = visit(rig);
    until(|| rig.backend.gate.lock().unwrap().is_none()).await;
    (release, opening)
}

fn failing_page(rig: &Rig, status: u16, code: &str) {
    *rig.backend.page_error.lock().unwrap() =
        Some(api_error(status, ErrorCode::Unknown(code.into()), "no"));
}

async fn reconnect(rig: &mut Rig) -> Vec<CoreEvent> {
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await
}

// --- Where an open lands ---

#[tokio::test]
async fn left_in_history_with_nothing_unread_lands_at_the_newest() {
    let mut rig = left_in_history(counts("m-199", 0)).await;
    open(&rig).await;
    let events = rig.sync();
    assert!(rig.core.at_live_edge(channel()));
    assert_eq!(rig.ids().last().unwrap(), "m-199");
    assert_eq!(one_landing(&events), Landing::Newest);
    let reset = events
        .iter()
        .position(|event| matches!(event, CoreEvent::MessagesChanged { .. }))
        .expect("rows");
    let landing = events
        .iter()
        .position(|event| matches!(event, CoreEvent::Landed { .. }))
        .unwrap();
    assert!(reset < landing, "the rows come first: {events:?}");
}

#[tokio::test]
async fn left_in_history_with_a_few_unread_lands_at_the_divider() {
    let mut rig = left_in_history(counts("m-195", 4)).await;
    open(&rig).await;
    let events = rig.sync();
    assert!(rig.core.at_live_edge(channel()));
    assert_eq!(one_landing(&events), unread_at(&rig, "m-195"));
}

#[tokio::test]
async fn left_in_history_with_many_unread_reads_around_the_first() {
    let mut rig = left_in_history(counts("m-150", 49)).await;
    open(&rig).await;
    let events = rig.sync();
    assert!(!rig.core.at_live_edge(channel()));
    assert_eq!(one_landing(&events), unread_at(&rig, "m-150"));
    assert!(has_row(&rig, "m-151"));
}

#[tokio::test]
async fn history_that_holds_the_first_unread_is_not_read_again() {
    let mut rig = left_in_history(counts("m-20", 179)).await;
    let asked = requests(&rig);
    open(&rig).await;
    let events = rig.sync();
    assert_eq!(requests(&rig), asked);
    assert!(!rig.core.at_live_edge(channel()));
    assert_eq!(one_landing(&events), unread_at(&rig, "m-20"));
    assert!(has_reset(&events), "a new list gets the rows");
}

#[tokio::test]
async fn an_anchor_that_is_the_last_row_held_is_loaded_past() {
    // The window around m-20 ends at m-45.
    let mut rig = left_in_history(counts("m-45", 154)).await;
    let asked = requests(&rig);
    open(&rig).await;
    let events = rig.sync();
    assert_eq!(requests(&rig), asked + 1);
    assert_eq!(one_landing(&events), unread_at(&rig, "m-45"));
    assert!(has_row(&rig, "m-46"));
}

#[tokio::test]
async fn attached_and_left_reopens_without_a_request() {
    for (unread, row) in [
        (counts("m-199", 0), None),
        (counts("m-197", 2), Some("m-197")),
    ] {
        let mut rig = rig_with(200, counts("m-199", 0)).await;
        open(&rig).await;
        rig.core.load_older(channel()).await.unwrap();
        rig.core.close_conversation(channel());
        set_counts(&rig, unread).await;
        rig.sync();
        let asked = requests(&rig);
        open(&rig).await;
        let events = rig.sync();
        assert_eq!(requests(&rig), asked);
        let expected = row.map_or(Landing::Newest, |id| unread_at(&rig, id));
        assert_eq!(one_landing(&events), expected);
        assert!(has_reset(&events), "a new list gets the rows");
    }
}

#[tokio::test]
async fn leaving_and_coming_back_during_the_first_load_shows_the_rows() {
    let mut rig = rig_with(10, counts("m-9", 0)).await;
    let asked = requests(&rig);
    let (release, first) = held_visit(&rig).await;
    rig.core.close_conversation(channel());
    let second = visit(&rig);
    drain().await;
    assert!(!second.is_finished(), "waits for the load");
    release.send(()).unwrap();
    assert_eq!(first.await.unwrap(), Ok(()));
    assert_eq!(second.await.unwrap(), Ok(()));
    let events = rig.sync();
    assert_eq!(requests(&rig), asked + 1);
    assert_eq!(rig.ids().len(), 10);
    assert_eq!(one_landing(&events), Landing::Newest);
}

#[tokio::test]
async fn coming_back_after_a_load_that_ended_unseen_reads_nothing() {
    let mut rig = rig_with(10, counts("m-9", 0)).await;
    let (release, first) = held_visit(&rig).await;
    rig.core.close_conversation(channel());
    release.send(()).unwrap();
    assert_eq!(first.await.unwrap(), Ok(()));
    assert!(landed(&rig.sync()).is_empty(), "not on screen");
    let asked = requests(&rig);
    open(&rig).await;
    let events = rig.sync();
    assert_eq!(requests(&rig), asked);
    assert_eq!(rig.ids().len(), 10);
    assert_eq!(one_landing(&events), Landing::Newest);
}

#[tokio::test]
async fn a_jump_to_a_row_still_held_takes_over_the_load() {
    let mut rig = left_in_history(counts("m-199", 0)).await;
    let (release, visiting) = held_visit(&rig).await;
    let asked = requests(&rig);
    rig.core
        .open_conversation_at(channel(), "m-30".into())
        .await
        .unwrap();
    let events = rig.sync();
    assert_eq!(requests(&rig), asked);
    assert_eq!(one_landing(&events), message_at("m-30"));
    assert!(has_row(&rig, "m-30"));
    release.send(()).unwrap();
    assert_eq!(visiting.await.unwrap(), Ok(()));
    let events = rig.sync();
    assert!(events.iter().all(|event| !matches!(
        event,
        CoreEvent::MessagesChanged { .. } | CoreEvent::Landed { .. }
    )));
    assert!(!rig.core.at_live_edge(channel()));
}

#[tokio::test]
async fn a_jump_elsewhere_wins_whichever_answer_comes_first() {
    for jump_answers_first in [true, false] {
        let mut rig = left_in_history(counts("m-199", 0)).await;
        let (release_page, visiting) = held_visit(&rig).await;
        let release_around = hold_around(&rig);
        let jumping = jump(&rig, "m-100");
        until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
        if jump_answers_first {
            release_around.send(()).unwrap();
            assert_eq!(jumping.await.unwrap(), Ok(()));
            release_page.send(()).unwrap();
            assert_eq!(visiting.await.unwrap(), Ok(()));
        } else {
            release_page.send(()).unwrap();
            assert_eq!(visiting.await.unwrap(), Ok(()));
            release_around.send(()).unwrap();
            assert_eq!(jumping.await.unwrap(), Ok(()));
        }
        let events = rig.sync();
        assert!(has_row(&rig, "m-100"));
        assert!(!has_row(&rig, "m-199"));
        assert_eq!(one_landing(&events), message_at("m-100"));
    }
}

#[tokio::test]
async fn while_a_visit_loads_no_op_carries_an_old_row() {
    let mut rig = left_in_history(counts("m-199", 0)).await;
    let (release, visiting) = held_visit(&rig).await;
    let mut edited = message_json("m-20", "someone", "edited");
    edited["editedAt"] = json!("2026-09-22T19:00:00.000Z");
    rig.core
        .ingest(event("updateMessage", json!({ "message": edited })));
    assert!(ops_of(&rig.sync()).is_empty());
    release.send(()).unwrap();
    assert_eq!(visiting.await.unwrap(), Ok(()));
    let events = rig.sync();
    assert!(has_reset(&events));
    assert!(!has_row(&rig, "m-20"));
}

#[tokio::test]
async fn a_failed_read_around_the_unread_reads_the_newest() {
    let mut rig = left_in_history(counts("gone", 30)).await;
    assert_eq!(rig.core.open_conversation_unread(channel()).await, Ok(()));
    let events = rig.sync();
    assert!(rig.core.at_live_edge(channel()));
    assert_eq!(rig.ids().last().unwrap(), "m-199");
    assert_eq!(one_landing(&events), Landing::Newest);
}

#[tokio::test]
async fn when_both_reads_fail_no_old_row_shows_and_nothing_lands() {
    let mut rig = left_in_history(counts("gone", 30)).await;
    failing_page(&rig, 500, "INTERNAL_SERVER_ERROR");
    assert!(rig.core.open_conversation_unread(channel()).await.is_err());
    let events = rig.sync();
    assert!(rig.rows.is_empty(), "{:?}", rig.ids());
    assert!(landed(&events).is_empty());
}

#[tokio::test]
async fn a_reconnect_retries_a_visit_that_failed_offline() {
    let mut rig = left_in_history(counts("gone", 30)).await;
    failing_page(&rig, 500, "INTERNAL_SERVER_ERROR");
    assert!(rig.core.open_conversation_unread(channel()).await.is_err());
    rig.sync();
    let events = reconnect(&mut rig).await;
    assert_eq!(rig.ids().last().unwrap(), "m-199");
    assert_eq!(one_landing(&events), Landing::Newest);
}

#[tokio::test]
async fn a_reconnect_does_not_retry_a_missing_or_forbidden_conversation() {
    for (status, code) in [(403, "FORBIDDEN"), (404, "NOT_FOUND")] {
        let mut rig = left_in_history(counts("gone", 30)).await;
        failing_page(&rig, status, code);
        assert!(rig.core.open_conversation_unread(channel()).await.is_err());
        rig.sync();
        let asked = requests(&rig);
        let events = reconnect(&mut rig).await;
        assert_eq!(requests(&rig), asked, "{status}");
        assert!(landed(&events).is_empty());
    }
}

#[tokio::test]
async fn a_failed_jump_keeps_the_rows_or_opens_the_channel() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    rig.sync();
    let ids = rig.ids();
    assert!(
        rig.core
            .open_conversation_at(channel(), "gone".into())
            .await
            .is_err()
    );
    rig.sync();
    assert_eq!(rig.ids(), ids);

    let mut rig = rig_with(200, counts("m-199", 0)).await;
    assert!(
        rig.core
            .open_conversation_at(channel(), "gone".into())
            .await
            .is_err()
    );
    let events = rig.sync();
    assert_eq!(rig.ids().last().unwrap(), "m-199");
    assert_eq!(one_landing(&events), Landing::Newest);
}

#[tokio::test]
async fn a_jump_that_joins_a_visit_and_fails_still_leaves_the_channel_open() {
    let mut rig = left_in_history(counts("gone", 30)).await;
    let release = hold_around(&rig);
    let visiting = visit(&rig);
    until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
    let jumping = jump(&rig, "gone");
    drain().await;
    release.send(()).unwrap();
    assert!(jumping.await.unwrap().is_err());
    assert!(visiting.await.unwrap().is_err());
    rig.sync();
    assert_eq!(rig.ids().last().unwrap(), "m-199");
}

#[tokio::test]
async fn a_covered_channel_in_history_is_where_it_was() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    rig.core
        .open_conversation_at(channel(), "m-20".into())
        .await
        .unwrap();
    let landing = landed(&rig.sync())[0].0;
    rig.core.set_at_newest(channel(), landing, false);
    let asked = requests(&rig);
    rig.core.cover_conversation(channel());
    let mut edited = message_json("m-20", "someone", "edited");
    edited["editedAt"] = json!("2026-09-22T19:00:00.000Z");
    rig.core
        .ingest(event("updateMessage", json!({ "message": edited })));
    assert!(matches!(
        ops_of(&rig.sync()).as_slice(),
        [ops] if matches!(ops[0], ListOp::Replace { .. })
    ));
    open(&rig).await;
    let events = rig.sync();
    assert_eq!(requests(&rig), asked);
    assert!(ops_of(&events).is_empty(), "no Reset: {events:?}");
    assert_eq!(one_landing(&events), Landing::Kept);
}

#[tokio::test]
async fn a_message_arriving_while_covered_comes_as_an_op() {
    let mut rig = rig_with(10, counts("m-9", 0)).await;
    open(&rig).await;
    let landing = landed(&rig.sync())[0].0;
    rig.core.set_at_newest(channel(), landing, false);
    rig.core.cover_conversation(channel());
    rig.core.ingest(new_message("m-10", "someone", "x"));
    let events = rig.sync();
    assert!(matches!(
        ops_of(&events).as_slice(),
        [ops] if matches!(ops[0], ListOp::Insert { .. })
    ));
    open(&rig).await;
    let events = rig.sync();
    assert!(ops_of(&events).is_empty());
    assert_eq!(one_landing(&events), Landing::Kept);
}

#[tokio::test]
async fn cover_then_close_is_left_and_close_then_cover_stays_left() {
    for close_first in [false, true] {
        let mut rig = rig_with(200, counts("m-199", 0)).await;
        rig.core
            .open_conversation_at(channel(), "m-20".into())
            .await
            .unwrap();
        if close_first {
            rig.core.close_conversation(channel());
            rig.core.cover_conversation(channel());
        } else {
            rig.core.cover_conversation(channel());
            rig.core.close_conversation(channel());
        }
        rig.sync();
        open(&rig).await;
        let events = rig.sync();
        assert!(rig.core.at_live_edge(channel()));
        assert_eq!(one_landing(&events), Landing::Newest);
    }
}

#[tokio::test]
async fn a_channel_replaced_without_a_close_is_kept() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    rig.core
        .open_conversation_at(channel(), "m-20".into())
        .await
        .unwrap();
    let landing = landed(&rig.sync()).last().unwrap().0;
    rig.core.set_at_newest(channel(), landing, false);
    rig.core
        .open_conversation(Conversation::Channel { id: "other".into() })
        .await
        .unwrap();
    rig.sync();
    let asked = requests(&rig);
    open(&rig).await;
    let events = rig.sync();
    assert_eq!(requests(&rig), asked);
    assert!(!rig.core.at_live_edge(channel()));
    assert_eq!(one_landing(&events), Landing::Kept);
}

#[tokio::test]
async fn leaving_while_waiting_for_the_counts_opens_nothing() {
    let rig = Rig::new();
    rig.backend.set_messages(history("m", 10));
    let (release, gate) = oneshot::channel();
    *rig.backend.unread_gate.lock().unwrap() = Some(gate);
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    let driving = tokio::spawn({
        let core = rig.core.clone();
        async move { core.run_until_idle().await }
    });
    let opening = visit(&rig);
    until(|| rig.backend.unread_gate.lock().unwrap().is_none()).await;
    drain().await;
    rig.core.close_conversation(channel());
    release.send(()).unwrap();
    assert_eq!(opening.await.unwrap(), Ok(()));
    driving.await.unwrap();
    assert_eq!(requests(&rig), 0);
    assert!(landed(&rig.events.take()).is_empty());
}

#[tokio::test]
async fn a_reconnect_in_history_lands_by_the_new_visit_rule() {
    for (unread, newer_unread) in [(counts("m-195", 4), true), (counts("m-199", 0), false)] {
        let mut rig = rig_with(200, unread).await;
        open(&rig).await;
        rig.core
            .open_conversation_at(channel(), "m-20".into())
            .await
            .unwrap();
        rig.sync();
        let events = reconnect(&mut rig).await;
        assert!(rig.core.at_live_edge(channel()));
        let expected = if newer_unread {
            unread_at(&rig, "m-195")
        } else {
            Landing::Newest
        };
        assert_eq!(one_landing(&events), expected);
    }
}

#[tokio::test]
async fn a_reconnect_at_the_newest_keeps_the_rows_and_lands_nothing() {
    let mut rig = rig_with(10, counts("m-9", 0)).await;
    open(&rig).await;
    rig.sync();
    let seqs: Vec<i64> = rig.rows.iter().map(|row| row.seq).collect();
    let events = reconnect(&mut rig).await;
    assert_eq!(rig.rows.iter().map(|row| row.seq).collect::<Vec<_>>(), seqs);
    assert!(landed(&events).is_empty());
}

#[tokio::test]
async fn a_selection_held_when_leaving_does_not_block_the_next_visit() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    rig.core
        .open_conversation_at(channel(), "m-20".into())
        .await
        .unwrap();
    rig.sync();
    let seq = rig.rows[0].seq;
    rig.core.hold_rows(channel(), Some((seq, seq)));
    rig.core.close_conversation(channel());
    open(&rig).await;
    rig.sync();
    assert!(rig.core.at_live_edge(channel()));
    assert_eq!(rig.ids().last().unwrap(), "m-199");
}

#[tokio::test]
async fn a_resync_that_ends_during_a_load_changes_nothing() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    rig.sync();
    let held = rig.ids();
    let release_page = hold_page(&rig);
    // The resync's answer no longer matches these rows.
    rig.backend.set_messages(history("m", 210));
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let driving = tokio::spawn({
        let core = rig.core.clone();
        async move { core.run_until_idle().await }
    });
    until(|| rig.backend.gate.lock().unwrap().is_none()).await;
    let release_around = hold_around(&rig);
    let jumping = jump(&rig, "m-20");
    until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
    // A second gap while the jump loads starts no resync.
    let asked = pages(&rig);
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    drain().await;
    release_page.send(()).unwrap();
    driving.await.unwrap();
    // Outdated by the second gap, it reads no second page; and no second resync starts.
    assert_eq!(pages(&rig), asked);
    rig.sync();
    assert_eq!(rig.ids(), held, "the resync's rows were dropped");
    release_around.send(()).unwrap();
    assert_eq!(jumping.await.unwrap(), Ok(()));
    rig.sync();
    assert!(has_row(&rig, "m-20"));
    assert!(!has_row(&rig, "m-199"));
}

#[tokio::test]
async fn a_dropped_visit_does_not_hang_the_one_waiting_on_it() {
    let rig = rig_with(10, counts("m-9", 0)).await;
    let (_release, first) = held_visit(&rig).await;
    let second = visit(&rig);
    drain().await;
    first.abort();
    let answer = tokio::time::timeout(std::time::Duration::from_secs(5), second)
        .await
        .expect("the waiting visit ended")
        .unwrap();
    assert!(answer.is_err(), "{answer:?}");
}

#[tokio::test]
async fn a_covered_window_outlives_the_left_ones() {
    let mut rig = rig_with(10, counts("m-9", 0)).await;
    open(&rig).await;
    let landing = landed(&rig.sync())[0].0;
    rig.core.set_at_newest(channel(), landing, true);
    rig.core.cover_conversation(channel());
    for n in 0..12 {
        let other = Conversation::Channel {
            id: format!("other-{n}"),
        };
        rig.core.open_conversation(other.clone()).await.unwrap();
        rig.core.close_conversation(other);
    }
    rig.sync();
    let asked = requests(&rig);
    open(&rig).await;
    let events = rig.sync();
    assert_eq!(requests(&rig), asked);
    assert_eq!(one_landing(&events), Landing::Kept);
}

#[tokio::test]
async fn a_thread_is_visited_covered_and_returned_to() {
    let rig = rig_with(10, counts("m-9", 0)).await;
    let thread = Conversation::Thread {
        parent_message_id: "m-1".into(),
    };
    rig.backend
        .thread_replies
        .lock()
        .unwrap()
        .insert("m-1".into(), vec![message("r-0", "someone", "reply")]);
    rig.core
        .open_conversation_unread(thread.clone())
        .await
        .unwrap();
    let events = rig.events.take();
    assert!(has_reset(&events));
    assert_eq!(one_landing(&events), Landing::Newest);
    rig.core
        .set_at_newest(thread.clone(), landed(&events)[0].0, true);
    rig.core.cover_conversation(thread.clone());
    rig.core.open_conversation_unread(thread).await.unwrap();
    let events = rig.events.take();
    assert!(!has_reset(&events));
    assert_eq!(one_landing(&events), Landing::Kept);
}

// --- Marking as read ---

fn marks(rig: &Rig) -> Vec<String> {
    rig.realtime
        .emitted
        .lock()
        .unwrap()
        .iter()
        .filter(|(name, _)| name == MARK_AS_READ)
        .filter_map(|(_, payload)| payload["lastReadMessageId"].as_str().map(str::to_owned))
        .collect()
}

fn unread_number(rig: &Rig) -> u32 {
    rig.core
        .channels("comm".into())
        .iter()
        .find(|channel| channel.id == CHANNEL)
        .map_or(0, |channel| channel.unread_count)
}

/// Sets the report and runs what it queued.
async fn report(rig: &mut Rig, landing: u64, at: bool) {
    rig.core.set_at_newest(channel(), landing, at);
    rig.settle().await;
}

/// The channel on screen and landed, with the landing's id.
async fn on_screen() -> (Rig, u64) {
    let mut rig = rig_with(10, counts("m-9", 0)).await;
    open(&rig).await;
    let id = landed(&rig.settle().await)[0].0;
    (rig, id)
}

#[tokio::test]
async fn nothing_is_marked_without_a_report_of_this_landing() {
    let (mut rig, first) = on_screen().await;
    rig.core.ingest(new_message("m-10", "someone", "x"));
    rig.settle().await;
    assert!(marks(&rig).is_empty(), "no report");

    open(&rig).await;
    rig.settle().await;
    report(&mut rig, first, true).await;
    assert!(marks(&rig).is_empty(), "an old landing's report");
}

#[tokio::test]
async fn nothing_is_marked_unfocused_detached_or_loading() {
    let (mut rig, id) = on_screen().await;
    rig.core.set_focused(false);
    report(&mut rig, id, true).await;
    assert!(marks(&rig).is_empty(), "unfocused");

    let mut rig = rig_with(200, counts("m-199", 0)).await;
    rig.core
        .open_conversation_at(channel(), "m-20".into())
        .await
        .unwrap();
    let id = landed(&rig.settle().await)[0].0;
    report(&mut rig, id, true).await;
    assert!(marks(&rig).is_empty(), "detached");

    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    let id = landed(&rig.settle().await)[0].0;
    let release = hold_around(&rig);
    let jumping = jump(&rig, "m-20");
    until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
    report(&mut rig, id, true).await;
    assert!(marks(&rig).is_empty(), "loading");
    release.send(()).unwrap();
    jumping.await.unwrap().unwrap();
}

#[tokio::test]
async fn each_newest_message_is_marked_once_while_at_the_newest() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, true).await;
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig), ["m-9"]);
    rig.core.ingest(new_message("m-10", "someone", "x"));
    rig.settle().await;
    assert_eq!(marks(&rig), ["m-9", "m-10"]);
    report(&mut rig, id, false).await;
    rig.core.ingest(new_message("m-11", "someone", "x"));
    rig.settle().await;
    assert_eq!(marks(&rig), ["m-9", "m-10"]);
}

#[tokio::test]
async fn focus_coming_back_marks() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, true).await;
    rig.core.set_focused(false);
    rig.core.ingest(new_message("m-10", "someone", "x"));
    rig.settle().await;
    assert_eq!(marks(&rig), ["m-9"]);
    rig.core.set_focused(true);
    rig.settle().await;
    assert_eq!(marks(&rig), ["m-9", "m-10"]);
}

#[tokio::test]
async fn a_failed_mark_waits_for_a_reconnect_or_focus() {
    let (mut rig, id) = on_screen().await;
    *rig.realtime.emit_fails.lock().unwrap() = true;
    report(&mut rig, id, true).await;
    rig.core.ingest(typing_noise());
    rig.settle().await;
    assert_eq!(marks(&rig), ["m-9"], "not resent by itself");

    reconnect(&mut rig).await;
    assert_eq!(marks(&rig), ["m-9", "m-9"]);

    *rig.realtime.emit_fails.lock().unwrap() = false;
    rig.core.set_focused(false);
    rig.core.set_focused(true);
    rig.settle().await;
    assert_eq!(marks(&rig), ["m-9", "m-9", "m-9"]);
}

/// Any change at all: a write that isn't about the rows.
fn typing_noise() -> semaphore_core::realtime::RealtimeEvent {
    event(
        "userTyping",
        json!({ "channelId": CHANNEL, "userId": "ava" }),
    )
}

#[tokio::test]
async fn a_message_not_seen_while_scrolled_up_counts_as_unread_on_leaving() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, false).await;
    rig.core.ingest(new_message("m-10", "someone", "x"));
    assert_eq!(unread_number(&rig), 0, "the skip rule is the web's");
    rig.core.close_conversation(channel());
    assert_eq!(unread_number(&rig), 1);
    rig.sync();
    open(&rig).await;
    let events = rig.sync();
    assert_eq!(one_landing(&events), unread_at(&rig, "m-9"));
}

#[tokio::test]
async fn a_message_seen_before_leaving_is_not_unread() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, false).await;
    rig.core.ingest(new_message("m-10", "someone", "x"));
    report(&mut rig, id, true).await;
    rig.core.close_conversation(channel());
    assert_eq!(unread_number(&rig), 0);
}

#[tokio::test]
async fn fresh_counts_are_not_counted_twice() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, false).await;
    rig.core.ingest(new_message("m-10", "someone", "x"));
    set_counts(&rig, counts("m-9", 1)).await;
    rig.core.close_conversation(channel());
    assert_eq!(unread_number(&rig), 1);
}

#[tokio::test]
async fn a_client_that_never_reports_counts_as_today() {
    let (rig, _) = on_screen().await;
    rig.core.ingest(new_message("m-10", "someone", "x"));
    rig.core.close_conversation(channel());
    assert_eq!(unread_number(&rig), 0);
}

// --- A landing owed to a covered conversation ---

#[tokio::test]
async fn covered_during_the_first_load_lands_at_the_divider_on_return() {
    let mut rig = rig_with(200, counts("m-189", 10)).await;
    let (release, opening) = held_visit(&rig).await;
    rig.core.cover_conversation(channel());
    release.send(()).unwrap();
    opening.await.unwrap().unwrap();
    assert!(landed(&rig.sync()).is_empty(), "nobody is looking");
    open(&rig).await;
    let events = rig.settle().await;
    assert_eq!(one_landing(&events), unread_at(&rig, "m-189"));
    assert!(marks(&rig).is_empty());
    // Paid once: the next return moves nothing.
    let landing = landed(&events)[0].0;
    report(&mut rig, landing, false).await;
    rig.core.cover_conversation(channel());
    open(&rig).await;
    assert_eq!(one_landing(&rig.sync()), Landing::Kept);
}

#[tokio::test]
async fn a_jump_covered_while_it_loads_lands_on_return() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    rig.sync();
    let release = hold_around(&rig);
    let jumping = jump(&rig, "m-20");
    until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
    rig.core.cover_conversation(channel());
    release.send(()).unwrap();
    jumping.await.unwrap().unwrap();
    assert!(landed(&rig.sync()).is_empty());
    open(&rig).await;
    assert_eq!(one_landing(&rig.sync()), message_at("m-20"));
}

#[tokio::test]
async fn rows_replaced_while_covered_land_on_return() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    rig.core
        .open_conversation_at(channel(), "m-20".into())
        .await
        .unwrap();
    rig.settle().await;
    rig.core.cover_conversation(channel());
    // My own message from another device asks for the newest.
    rig.backend.set_messages(history("m", 201));
    rig.core.ingest(new_message("m-200", "me", "x"));
    assert!(landed(&rig.settle().await).is_empty());
    open(&rig).await;
    assert_eq!(one_landing(&rig.settle().await), Landing::Newest);
}

#[tokio::test]
async fn a_failed_jump_from_a_covered_channel_still_lands() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, true).await;
    rig.core.cover_conversation(channel());
    rig.settle().await;
    assert!(
        rig.core
            .open_conversation_at(channel(), "gone".into())
            .await
            .is_err()
    );
    let events = rig.settle().await;
    assert_eq!(one_landing(&events), Landing::Kept);
    rig.core.ingest(new_message("m-10", "someone", "x"));
    report(&mut rig, landed(&events)[0].0, true).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-10");
}

#[tokio::test]
async fn a_jump_refused_by_a_selection_from_a_covered_channel_still_lands() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, true).await;
    let seq = rig.rows[0].seq;
    rig.core.hold_rows(channel(), Some((seq, seq)));
    rig.core.cover_conversation(channel());
    rig.settle().await;
    assert!(
        rig.core
            .open_conversation_at(channel(), "gone".into())
            .await
            .is_err()
    );
    assert_eq!(one_landing(&rig.settle().await), Landing::Kept);
}

// --- Gaps ---

#[tokio::test]
async fn a_reconnect_in_history_lands_at_what_arrived_during_the_visit() {
    for (extra, live) in [(10_usize, true), (40, true), (10, false), (40, false)] {
        let mut rig = rig_with(200, counts("m-199", 0)).await;
        open(&rig).await;
        rig.core
            .open_conversation_at(channel(), "m-20".into())
            .await
            .unwrap();
        rig.settle().await;
        if live {
            for n in 0..extra {
                rig.core
                    .ingest(new_message(&format!("m-{}", 200 + n), "someone", "x"));
            }
        }
        rig.backend.set_messages(history("m", 200 + extra));
        *rig.backend.unread.lock().unwrap() = counts("m-199", extra as i64);
        let events = reconnect(&mut rig).await;
        assert_eq!(
            one_landing(&events),
            unread_at(&rig, "m-199"),
            "{extra} {live}"
        );
        assert_eq!(
            rig.core.unread_marker(channel()).unwrap().after_message_id,
            "m-199"
        );
        assert!(marks(&rig).is_empty());
    }
}

#[tokio::test]
async fn a_reconnect_does_not_cancel_a_jump_on_its_way() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    rig.core
        .open_conversation_at(channel(), "m-20".into())
        .await
        .unwrap();
    rig.settle().await;
    rig.core.ingest(dropped());
    rig.settle().await;
    let release = hold_around(&rig);
    let jumping = jump(&rig, "m-100");
    until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let core = rig.core.clone();
    let driving = tokio::spawn(async move { core.run_until_idle().await });
    drain().await;
    release.send(()).unwrap();
    jumping.await.unwrap().unwrap();
    driving.await.unwrap();
    let events = rig.settle().await;
    assert!(has_row(&rig, "m-100"), "{:?}", rig.ids());
    assert!(
        landed(&events)
            .iter()
            .all(|(_, at)| *at == message_at("m-100")),
        "{events:?}"
    );
    // The answer may be from before the gap, so it's read again.
    assert_eq!(rig.backend.around_requests.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_gap_during_a_load_leaves_no_message_missing() {
    for left in [false, true] {
        let mut rig = if left {
            left_in_history(counts("m-199", 0)).await
        } else {
            rig_with(200, counts("m-199", 0)).await
        };
        let (release, opening) = held_visit(&rig).await;
        rig.core.ingest(dropped());
        rig.backend.set_messages(history("m", 203));
        rig.core.ingest(connected());
        rig.core.ingest(subscribed());
        let core = rig.core.clone();
        let driving = tokio::spawn(async move { core.run_until_idle().await });
        drain().await;
        release.send(()).unwrap();
        opening.await.unwrap().unwrap();
        driving.await.unwrap();
        rig.settle().await;
        assert_eq!(rig.ids().last().unwrap(), "m-202", "left={left}");
        assert!(has_row(&rig, "m-200") && has_row(&rig, "m-201"));
    }
}

/// The older answer, arriving last, would delete what the newer one brought.
#[tokio::test]
async fn a_resync_from_before_a_later_gap_changes_nothing() {
    let mut rig = rig_with(10, counts("m-9", 0)).await;
    open(&rig).await;
    rig.settle().await;
    let release = hold_page(&rig);
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let core = rig.core.clone();
    let first = tokio::spawn(async move { core.run_until_idle().await });
    until(|| rig.backend.gate.lock().unwrap().is_none()).await;
    rig.backend.set_messages(history("m", 12));
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let core = rig.core.clone();
    let second = tokio::spawn(async move { core.run_until_idle().await });
    drain().await;
    rig.sync();
    assert_eq!(rig.ids().last().unwrap(), "m-11");
    release.send(()).unwrap();
    first.await.unwrap();
    second.await.unwrap();
    rig.settle().await;
    assert_eq!(rig.ids().last().unwrap(), "m-11");
}

/// Stale rows shown on a new visit, with their resync held.
async fn stale_visit() -> (Rig, oneshot::Sender<()>, JoinHandle<()>, u64) {
    let mut rig = rig_with(10, counts("m-9", 0)).await;
    open(&rig).await;
    rig.core.close_conversation(channel());
    rig.core.ingest(new_message("m-10", "someone", "x"));
    rig.settle().await;
    rig.backend.set_messages(history("m", 30));
    *rig.backend.unread.lock().unwrap() = counts("m-9", 20);
    reconnect(&mut rig).await;
    rig.rows.clear();
    let release = hold_page(&rig);
    open(&rig).await;
    let id = landed(&rig.sync())[0].0;
    rig.core.set_at_newest(channel(), id, true);
    let core = rig.core.clone();
    let driving = tokio::spawn(async move { core.run_until_idle().await });
    until(|| rig.backend.gate.lock().unwrap().is_none()).await;
    drain().await;
    (rig, release, driving, id)
}

#[tokio::test]
async fn rows_a_resync_adds_are_not_marked_before_a_new_report() {
    let (mut rig, release, driving, first) = stale_visit().await;
    assert!(marks(&rig).is_empty(), "stale rows: {:?}", marks(&rig));
    release.send(()).unwrap();
    driving.await.unwrap();
    let events = rig.settle().await;
    assert_eq!(one_landing(&events), Landing::Kept);
    assert!(marks(&rig).is_empty(), "{:?}", marks(&rig));
    let id = landed(&events)[0].0;
    assert!(id > first);
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig), ["m-29"]);
}

#[tokio::test]
async fn rows_a_resync_replaces_land_again() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    let id = landed(&rig.settle().await)[0].0;
    report(&mut rig, id, true).await;
    let before = marks(&rig).len();
    // Further than a resync reads back.
    rig.backend.set_messages(history("m", 1500));
    *rig.backend.unread.lock().unwrap() = counts("m-199", 1300);
    let events = reconnect(&mut rig).await;
    let after_seq = rig.row("m-199").seq;
    assert_eq!(one_landing(&events), Landing::Unread { after_seq });
    assert!(rig.ids().contains(&"m-200".to_owned()));
    assert_eq!(marks(&rig).len(), before, "{:?}", marks(&rig));
}

// --- Unread counts ---

#[tokio::test]
async fn a_read_elsewhere_clears_what_was_unseen() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, false).await;
    rig.core.ingest(new_message("m-10", "someone", "x"));
    rig.core.ingest(event(
        "readReceiptUpdated",
        json!({
            "channelId": CHANNEL, "directMessageGroupId": null,
            "lastReadMessageId": "m-10", "lastReadAt": "2026-09-22T20:00:00.000Z",
        }),
    ));
    rig.settle().await;
    rig.core.close_conversation(channel());
    assert_eq!(unread_number(&rig), 0);
}

#[tokio::test]
async fn a_counts_read_on_its_way_does_not_drop_an_unseen_message() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, false).await;
    let (release, gate) = oneshot::channel();
    *rig.backend.unread_gate.lock().unwrap() = Some(gate);
    rig.core.invalidate(&keys::op(keys::UNREAD));
    let core = rig.core.clone();
    let driving = tokio::spawn(async move { core.run_until_idle().await });
    until(|| rig.backend.unread_gate.lock().unwrap().is_none()).await;
    rig.core.ingest(new_message("m-10", "someone", "x"));
    *rig.backend.unread.lock().unwrap() = counts("m-9", 1);
    release.send(()).unwrap();
    driving.await.unwrap();
    rig.settle().await;
    rig.core.close_conversation(channel());
    assert_eq!(unread_number(&rig), 1);
}

#[tokio::test]
async fn a_message_arriving_during_a_jump_is_counted() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    let id = landed(&rig.settle().await)[0].0;
    report(&mut rig, id, true).await;
    let release = hold_around(&rig);
    let jumping = jump(&rig, "m-20");
    until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
    rig.core.ingest(new_message("m-200", "someone", "x"));
    release.send(()).unwrap();
    jumping.await.unwrap().unwrap();
    rig.settle().await;
    rig.core.close_conversation(channel());
    assert_eq!(unread_number(&rig), 1);
}

// --- Failures ---

#[tokio::test]
async fn rows_that_were_only_behind_stay_when_the_read_fails() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    rig.core.close_conversation(channel());
    rig.backend.set_messages(history("m", 203));
    reconnect(&mut rig).await;
    set_counts(&rig, counts("m-199", 3)).await;
    rig.sync();
    rig.rows.clear();
    failing_page(&rig, 500, "INTERNAL_SERVER_ERROR");
    assert!(rig.core.open_conversation_unread(channel()).await.is_err());
    let events = rig.sync();
    assert_eq!(rig.ids().last().unwrap(), "m-199");
    assert_eq!(one_landing(&events), Landing::Newest);
    // The queued resync catches them up.
    let events = rig.settle().await;
    assert_eq!(rig.ids().last().unwrap(), "m-202");
    assert_eq!(one_landing(&events), Landing::Kept);
}

#[tokio::test]
async fn a_covered_thread_whose_parent_goes_empties() {
    let rig = rig_with(10, counts("m-9", 0)).await;
    let thread = Conversation::Thread {
        parent_message_id: "m-1".into(),
    };
    rig.backend
        .thread_replies
        .lock()
        .unwrap()
        .insert("m-1".into(), vec![message("r-0", "someone", "reply")]);
    rig.core
        .open_conversation_unread(thread.clone())
        .await
        .unwrap();
    rig.core.cover_conversation(thread);
    rig.events.take();
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": "m-1", "channelId": CHANNEL, "directMessageGroupId": null, "removal": "hard" }),
    ));
    let ops = ops_of(&rig.events.take());
    assert!(
        ops.iter()
            .flatten()
            .any(|op| matches!(op, ListOp::Reset { rows } if rows.is_empty())),
        "{ops:?}"
    );
}

#[tokio::test]
async fn a_visit_that_joins_a_failing_jump_does_not_hide_the_failure() {
    let mut rig = left_in_history(counts("gone", 30)).await;
    let release = hold_around(&rig);
    let jumping = jump(&rig, "gone");
    until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
    let visiting = visit(&rig);
    drain().await;
    release.send(()).unwrap();
    assert!(jumping.await.unwrap().is_err(), "the message is gone");
    visiting.await.unwrap().unwrap();
    rig.sync();
    assert_eq!(rig.ids().last().unwrap(), "m-199");
}

// --- Coming back to a conversation that was read to the newest ---

/// On screen and reported at the newest, then covered while these arrive from `author`.
async fn followed_then_covered(author: &str, arrivals: usize, composed: bool) -> Rig {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, true).await;
    rig.core.cover_conversation(channel());
    for n in 0..arrivals {
        rig.core
            .ingest(new_message(&format!("m-{}", 10 + n), author, "x"));
    }
    rig.settle().await;
    if composed {
        // A list still composed under a sheet follows the rows and says so.
        report(&mut rig, id, true).await;
    }
    rig
}

#[tokio::test]
async fn returning_to_more_than_a_screenful_lands_at_the_divider() {
    for composed in [false, true] {
        let mut rig = followed_then_covered("someone", 40, composed).await;
        let before = marks(&rig);
        open(&rig).await;
        let events = rig.settle().await;
        assert_eq!(one_landing(&events), unread_at(&rig, "m-9"), "{composed}");
        assert_eq!(marks(&rig), before, "nothing unseen is read: {composed}");
    }
}

#[tokio::test]
async fn returning_to_nothing_new_or_only_my_own_moves_nothing() {
    for (author, arrivals) in [("someone", 0), ("me", 40)] {
        let mut rig = followed_then_covered(author, arrivals, false).await;
        open(&rig).await;
        assert_eq!(one_landing(&rig.settle().await), Landing::Kept, "{author}");
    }
}

#[tokio::test]
async fn a_reader_up_in_the_history_is_left_where_they_were() {
    let (mut rig, id) = on_screen().await;
    report(&mut rig, id, false).await;
    rig.core.cover_conversation(channel());
    rig.core.ingest(new_message("m-10", "someone", "x"));
    rig.settle().await;
    open(&rig).await;
    assert_eq!(one_landing(&rig.settle().await), Landing::Kept);
}

#[tokio::test]
async fn a_return_left_unreported_still_lands_at_the_divider() {
    // Covered again before the client placed the return: it was at the newest before.
    let mut rig = followed_then_covered("someone", 40, false).await;
    open(&rig).await;
    rig.settle().await;
    rig.core.cover_conversation(channel());
    open(&rig).await;
    assert_eq!(one_landing(&rig.settle().await), unread_at(&rig, "m-9"));
}

// --- A landing sent but never placed ---

#[tokio::test]
async fn a_landing_covered_before_it_was_placed_is_sent_again() {
    let mut rig = rig_with(200, counts("m-179", 20)).await;
    let (release, opening) = held_visit(&rig).await;
    release.send(()).unwrap();
    opening.await.unwrap().unwrap();
    let first = one_landing(&rig.settle().await);
    assert_eq!(first, unread_at(&rig, "m-179"));
    // No report: the list was never drawn.
    rig.core.cover_conversation(channel());
    open(&rig).await;
    let events = rig.settle().await;
    assert_eq!(one_landing(&events), first);
    assert!(marks(&rig).is_empty());
}

// --- A gap longer than a screenful (#1592's second review) ---

/// `loaded` messages held by a reader at the newest one, and the landing they are at.
async fn at_the_newest_of(loaded: usize) -> (Rig, u64) {
    let mut rig = rig_with(25, counts("m-24", 0)).await;
    open(&rig).await;
    let id = landed(&rig.settle().await)[0].0;
    report(&mut rig, id, true).await;
    rig.backend.set_messages(history("m", loaded));
    for n in 25..loaded {
        rig.core
            .ingest(new_message(&format!("m-{n}"), "someone", "x"));
    }
    rig.settle().await;
    assert_eq!(rig.ids().len(), loaded);
    (rig, id)
}

/// The next gap hides `missed` messages after the `loaded` ones.
fn miss(rig: &Rig, loaded: usize, missed: usize) {
    rig.backend.set_messages(history("m", loaded + missed));
    *rig.backend.unread.lock().unwrap() = counts(&format!("m-{}", loaded - 1), missed as i64);
}

fn last_landing(events: &[CoreEvent]) -> (u64, Landing) {
    landed(events).pop().expect("a landing")
}

#[tokio::test(start_paused = true)]
async fn a_long_gap_lands_at_the_first_unread_however_many_rows_are_loaded() {
    for (loaded, missed) in [
        (25, 25),
        (25, 90),
        (25, 200),
        (700, 200),
        (1000, 200),
        (1000, 900),
        (1000, 990),
        (1000, 1200),
    ] {
        let (mut rig, _) = at_the_newest_of(loaded).await;
        let read = format!("m-{}", loaded - 1);
        miss(&rig, loaded, missed);
        let events = reconnect(&mut rig).await;
        let (id, at) = last_landing(&events);
        assert_eq!(
            at,
            unread_at(&rig, &read),
            "{loaded} loaded, {missed} missed"
        );
        assert!(has_row(&rig, &format!("m-{loaded}")));
        // The list is at the divider, a screenful or more above the newest.
        report(&mut rig, id, false).await;
        assert_eq!(marks(&rig).last(), Some(&read), "{loaded}, {missed}");
        let marker = rig.core.unread_marker(channel()).unwrap();
        assert_eq!(marker.after_message_id, read);
    }
}

#[tokio::test]
async fn a_short_gap_moves_nobody_and_is_read() {
    let (mut rig, _) = at_the_newest_of(25).await;
    miss(&rig, 25, 24);
    let (id, at) = last_landing(&reconnect(&mut rig).await);
    assert_eq!(at, Landing::Kept);
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-48");
}

#[tokio::test]
async fn messages_missed_and_read_elsewhere_move_nobody() {
    let (mut rig, _) = at_the_newest_of(25).await;
    miss(&rig, 25, 90);
    *rig.backend.unread.lock().unwrap() = counts("m-114", 0);
    assert_eq!(one_landing(&reconnect(&mut rig).await), Landing::Kept);
}

#[tokio::test]
async fn a_long_gap_does_not_move_a_reader_up_in_the_history() {
    let (mut rig, id) = at_the_newest_of(100).await;
    report(&mut rig, id, false).await;
    miss(&rig, 100, 90);
    assert_eq!(one_landing(&reconnect(&mut rig).await), Landing::Kept);
}

#[tokio::test]
async fn a_long_gap_under_a_selection_lands_and_is_read_only_after_it() {
    let (mut rig, _) = at_the_newest_of(25).await;
    let seq = rig.row("m-20").seq;
    rig.core.hold_rows(channel(), Some((seq, seq)));
    miss(&rig, 25, 90);
    let (id, at) = last_landing(&reconnect(&mut rig).await);
    assert_eq!(at, Landing::Kept);
    // A list that follows its newest row says so.
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-24");
    rig.core.hold_rows(channel(), None);
    let (id, at) = last_landing(&rig.settle().await);
    assert_eq!(at, unread_at(&rig, "m-24"));
    report(&mut rig, id, false).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-24");
    // They read on down to the newest.
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-114");
}

#[tokio::test]
async fn a_long_gap_is_unread_though_the_counts_cannot_be_read() {
    for missed in [90, 200] {
        let (mut rig, _) = at_the_newest_of(25).await;
        miss(&rig, 25, missed);
        *rig.backend.unread_error.lock().unwrap() =
            Some(api_error(503, ErrorCode::Unknown("DOWN".into()), "no"));
        let (_, at) = last_landing(&reconnect(&mut rig).await);
        assert_eq!(at, unread_at(&rig, "m-24"), "{missed}");
    }
}

#[tokio::test]
async fn a_long_gap_that_deleted_the_message_last_read_lands_at_the_one_before() {
    let (mut rig, _) = at_the_newest_of(25).await;
    miss(&rig, 25, 90);
    let mut rows = history("m", 115);
    rows.retain(|row| row.id != "m-24");
    rig.backend.set_messages(rows);
    assert_eq!(
        one_landing(&reconnect(&mut rig).await),
        unread_at(&rig, "m-23")
    );
}

/// My first message fails, others write 20, and it goes through: it stays on top, where it was
/// typed, though the server has it after theirs. The catch-up's first page ends on it.
#[tokio::test]
async fn messages_below_my_late_delivered_one_survive_a_gap() {
    let mut rig = rig_with(0, Vec::new()).await;
    open(&rig).await;
    rig.settle().await;
    rig.realtime.ack(Ack::Now(Err(
        semaphore_core::realtime::RealtimeError::AckTimedOut,
    )));
    let draft = semaphore_core::model::MessageDraft {
        text: "mine".into(),
        ..Default::default()
    };
    let nonce = rig.core.send_message(channel(), draft).await.unwrap();
    rig.settle().await;
    for n in 0..20 {
        rig.core
            .ingest(new_message(&format!("m-{n}"), "someone", "x"));
    }
    rig.realtime.ack(Ack::Now(Ok(vec![
        json!({ "ok": true, "messageId": "m-20" }),
    ])));
    rig.core.retry_send(nonce).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.ids()[0], "m-20");
    let mut rows = history("m", 45);
    let mine = rows.iter_mut().find(|row| row.id == "m-20").unwrap();
    *mine = message("m-20", ME, "mine");
    rig.backend.set_messages(rows);
    reconnect(&mut rig).await;
    for n in 0..45 {
        assert!(has_row(&rig, &format!("m-{n}")), "m-{n}: {:?}", rig.ids());
    }
}

/// Reads around the first unread fail this way until told otherwise.
fn failing_around(rig: &Rig, status: u16, retryable: bool) {
    let mut error = api_error(status, ErrorCode::Unknown("NO".into()), "no");
    error.retryable = retryable;
    *rig.backend.around_error.lock().unwrap() = Some(error);
}

#[tokio::test]
async fn a_list_that_stops_short_of_the_newest_after_a_gap_says_so() {
    let (mut rig, _) = at_the_newest_of(25).await;
    miss(&rig, 25, 200);
    failing_around(&rig, 503, true);
    let events = reconnect(&mut rig).await;
    assert!(!rig.core.at_live_edge(channel()));
    assert!(
        events.iter().any(|event| matches!(
            event,
            CoreEvent::MessagesChanged { conversation, ops }
                if *conversation == channel() && ops.is_empty()
        )),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_reset_that_keeps_failing_shows_the_newest_and_marks_nothing() {
    for (status, retryable, tries) in [(503, true, 3), (400, false, 1), (404, false, 1)] {
        let (mut rig, _) = at_the_newest_of(25).await;
        miss(&rig, 25, 200);
        failing_around(&rig, status, retryable);
        let mut events = reconnect(&mut rig).await;
        for _ in 1..tries {
            assert!(!rig.core.at_live_edge(channel()), "{status}");
            failing_around(&rig, status, retryable);
            rig.clock.advance(5_000);
            rig.core.retry_due_queries();
            events = rig.settle().await;
        }
        if tries > 1 {
            rig.clock.advance(5_000);
            rig.core.retry_due_queries();
            events = rig.settle().await;
        }
        assert!(rig.core.at_live_edge(channel()), "{status}");
        let (id, at) = last_landing(&events);
        assert_eq!(at, Landing::Newest);
        report(&mut rig, id, true).await;
        rig.core.ingest(new_message("m-225", "someone", "live"));
        rig.settle().await;
        assert_eq!(rig.ids().last().unwrap(), "m-225");
        assert_eq!(marks(&rig).last().unwrap(), "m-24", "{status}");
        // As Android sends: only with a row to show for it.
        let draft = semaphore_core::model::MessageDraft {
            text: "mine".into(),
            ..Default::default()
        };
        rig.core
            .send_message_with_row(channel(), draft)
            .await
            .unwrap();
        // The reader asks for the newest.
        rig.core.jump_to_present(channel()).await.unwrap();
        let (id, _) = last_landing(&rig.settle().await);
        report(&mut rig, id, true).await;
        assert_ne!(marks(&rig).last().unwrap(), "m-24", "{status}");
    }
}

#[tokio::test]
async fn after_a_reset_that_kept_failing_reading_back_to_the_divider_marks() {
    let (mut rig, _) = at_the_newest_of(25).await;
    miss(&rig, 25, 200);
    failing_around(&rig, 400, false);
    let (id, _) = last_landing(&reconnect(&mut rig).await);
    report(&mut rig, id, true).await;
    report(&mut rig, id, false).await;
    report(&mut rig, id, true).await;
    assert_eq!(
        marks(&rig).last().unwrap(),
        "m-24",
        "the first are not loaded"
    );
    report(&mut rig, id, false).await;
    while !has_row(&rig, "m-24") {
        rig.core.load_older(channel()).await.unwrap();
        rig.settle().await;
    }
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-224");
}

#[tokio::test]
async fn the_divider_loading_in_above_a_reader_at_the_newest_marks_nothing() {
    let (mut rig, _) = at_the_newest_of(25).await;
    miss(&rig, 25, 200);
    failing_around(&rig, 400, false);
    let (id, _) = last_landing(&reconnect(&mut rig).await);
    report(&mut rig, id, true).await;
    while !has_row(&rig, "m-24") {
        rig.core.load_older(channel()).await.unwrap();
        rig.settle().await;
    }
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-24");
    report(&mut rig, id, false).await;
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-224");
}

/// With the whole conversation loaded, nothing unread can be above what is on screen.
#[tokio::test]
async fn a_reset_that_loads_the_whole_conversation_marks_its_newest() {
    let mut rig = rig_with(3, counts("m-1", 1)).await;
    open(&rig).await;
    rig.settle().await;
    // Both are deleted, and the counts were read before that.
    rig.backend.set_messages(Vec::new());
    let (id, at) = last_landing(&reconnect(&mut rig).await);
    assert_eq!(at, Landing::Newest);
    report(&mut rig, id, true).await;
    rig.core.ingest(new_message("m-3", "someone", "x"));
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-3");
}

/// The rows a failed jump left on screen are behind. A message that comes live after the next gap
/// isn't one of them, so what the gap hid is still missed.
#[tokio::test]
async fn a_long_gap_after_a_failed_jump_lands_at_the_first_unread() {
    let (mut rig, _) = at_the_newest_of(25).await;
    rig.core.close_conversation(channel());
    rig.settle().await;
    failing_page(&rig, 500, "INTERNAL_SERVER_ERROR");
    let gone = rig.core.open_conversation_at(channel(), "gone".into());
    assert!(gone.await.is_err());
    let (id, at) = last_landing(&rig.settle().await);
    assert_eq!(at, Landing::Newest);
    report(&mut rig, id, true).await;
    miss(&rig, 25, 41);
    let release = hold_page(&rig);
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let core = rig.core.clone();
    let driving = tokio::spawn(async move { core.run_until_idle().await });
    until(|| rig.backend.gate.lock().unwrap().is_none()).await;
    rig.core.ingest(new_message("m-65", "someone", "x"));
    release.send(()).unwrap();
    driving.await.unwrap();
    let (_, at) = last_landing(&rig.settle().await);
    assert_eq!(at, unread_at(&rig, "m-24"));
}

/// My own messages can push the first unread out of the newest page, however few are unread.
#[tokio::test]
async fn few_unread_that_do_not_fit_the_newest_page_are_not_marked() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    rig.core
        .open_conversation_at(channel(), "m-20".into())
        .await
        .unwrap();
    rig.settle().await;
    let mut rows = history("m", 202);
    for n in 202..232 {
        rows.insert(0, message(&format!("m-{n}"), ME, "from another device"));
    }
    rig.backend.set_messages(rows);
    *rig.backend.unread.lock().unwrap() = counts("m-199", 2);
    let (id, at) = last_landing(&reconnect(&mut rig).await);
    assert_eq!(at, Landing::Newest);
    report(&mut rig, id, true).await;
    assert!(marks(&rig).is_empty(), "{:?}", marks(&rig));
}

/// At the row cap a live message drops the oldest rows: an older page asked for from them is
/// asked for again from the oldest that are left.
#[tokio::test]
async fn an_older_page_after_the_oldest_rows_made_way_leaves_no_hole() {
    let mut rig = rig_with(200, counts("m-199", 0)).await;
    open(&rig).await;
    rig.settle().await;
    rig.core.limit_rows(&channel(), 60);
    rig.core.load_older(channel()).await.unwrap();
    let release = hold_page(&rig);
    let core = rig.core.clone();
    let older = tokio::spawn(async move { core.load_older(channel()).await });
    until(|| rig.backend.gate.lock().unwrap().is_none()).await;
    for n in 200..215 {
        rig.core
            .ingest(new_message(&format!("m-{n}"), "someone", "x"));
    }
    rig.backend.set_messages(history("m", 215));
    release.send(()).unwrap();
    older.await.unwrap().unwrap();
    rig.settle().await;
    let first: u32 = rig.ids()[0][2..].parse().unwrap();
    let ids: Vec<String> = (first..first + 60).map(|n| format!("m-{n}")).collect();
    assert_eq!(rig.ids(), ids);
}

/// Every other row from before the gap is deleted: the first missed follows my own message.
#[tokio::test]
async fn a_long_gap_that_left_only_my_message_lands_after_it() {
    let (mut rig, _) = at_the_newest_of(25).await;
    let ack = Ok(vec![json!({ "ok": true, "messageId": "m-25" })]);
    rig.realtime.ack(Ack::Now(ack));
    let draft = semaphore_core::model::MessageDraft {
        text: "mine".into(),
        ..Default::default()
    };
    rig.core.send_message(channel(), draft).await.unwrap();
    rig.settle().await;
    rig.core.ingest(new_message("m-26", "someone", "x"));
    rig.settle().await;
    let mut rows = history("m", 67);
    rows.retain(|row| row.id != "m-26" && row.id[2..].parse::<u32>().unwrap() >= 25);
    let mine = rows.iter_mut().find(|row| row.id == "m-25").unwrap();
    *mine = message("m-25", ME, "mine");
    rig.backend.set_messages(rows);
    *rig.backend.unread.lock().unwrap() = counts("m-26", 40);
    assert_eq!(
        one_landing(&reconnect(&mut rig).await),
        unread_at(&rig, "m-25")
    );
}

/// The reader is at the divider of one gap, and the next one's messages don't fit the row cap.
#[tokio::test]
async fn a_gap_at_the_row_cap_keeps_the_place_of_a_reader_up_in_the_history() {
    let (mut rig, _) = at_the_newest_of(100).await;
    rig.core.limit_rows(&channel(), 150);
    miss(&rig, 100, 40);
    let (id, _) = last_landing(&reconnect(&mut rig).await);
    report(&mut rig, id, false).await;
    rig.backend.set_messages(history("m", 200));
    *rig.backend.unread.lock().unwrap() = counts("m-99", 100);
    let (id, at) = last_landing(&reconnect(&mut rig).await);
    assert_eq!(at, Landing::Kept);
    assert!(
        has_row(&rig, "m-0") && has_row(&rig, "m-99"),
        "{:?}",
        rig.ids()
    );
    // The rest comes as they read on down.
    assert!(!rig.core.at_live_edge(channel()));
    report(&mut rig, id, false).await;
    while !rig.core.at_live_edge(channel()) {
        rig.core.load_newer(channel()).await.unwrap();
        rig.settle().await;
    }
    assert_eq!(rig.ids().last().unwrap(), "m-199");
    assert_eq!(marks(&rig).last().unwrap(), "m-99");
}

#[tokio::test]
async fn a_newer_page_after_the_newest_rows_made_way_leaves_no_hole() {
    let mut rig = rig_with(300, counts("m-299", 0)).await;
    open(&rig).await;
    rig.settle().await;
    rig.core.limit_rows(&channel(), 100);
    // Up through the history until the newest have made way.
    for _ in 0..5 {
        rig.core.load_older(channel()).await.unwrap();
        rig.settle().await;
    }
    assert!(!rig.core.at_live_edge(channel()));
    let release = hold_page(&rig);
    let core = rig.core.clone();
    let newer = tokio::spawn(async move { core.load_newer(channel()).await });
    until(|| rig.backend.gate.lock().unwrap().is_none()).await;
    rig.core.load_older(channel()).await.unwrap();
    release.send(()).unwrap();
    newer.await.unwrap().unwrap();
    rig.settle().await;
    let n: Vec<u32> = rig
        .ids()
        .iter()
        .map(|id| id[2..].parse().unwrap())
        .collect();
    assert!(n.windows(2).all(|p| p[1] == p[0] + 1), "hole: {n:?}");
}

async fn deleted_in_a_gap_with_the_reader_up(cap: usize, loaded: usize, missed: usize) {
    let (mut rig, id) = at_the_newest_of(loaded).await;
    if cap != 1000 {
        rig.core.limit_rows(&channel(), cap);
    }
    report(&mut rig, id, false).await;
    miss(&rig, loaded, missed);
    let mut rows = history("m", loaded + missed);
    rows.retain(|row| row.id != "m-5");
    rig.backend.set_messages(rows);
    reconnect(&mut rig).await;
    // Everything settles, and the timer runs.
    for _ in 0..5 {
        rig.clock.advance(70_000);
        rig.core.retry_due_queries();
        rig.settle().await;
    }
    assert!(
        !has_row(&rig, "m-5"),
        "a message deleted during the gap still shows ({cap}, {loaded}, {missed}), live edge {}, rows {}..{}",
        rig.core.at_live_edge(channel()),
        rig.ids()[0],
        rig.ids().last().unwrap()
    );
}

#[tokio::test(start_paused = true)]
async fn a_reader_up_at_a_low_row_cap_sees_what_a_gap_deleted() {
    deleted_in_a_gap_with_the_reader_up(150, 150, 40).await;
}

#[tokio::test(start_paused = true)]
async fn a_reader_up_in_a_full_list_sees_what_a_gap_deleted() {
    deleted_in_a_gap_with_the_reader_up(1000, 1000, 40).await;
}

#[tokio::test(start_paused = true)]
async fn a_reader_up_in_a_full_list_sees_what_a_short_gap_deleted() {
    deleted_in_a_gap_with_the_reader_up(1000, 1000, 10).await;
}

/// A selection holds the list while 90 missed messages go in under it; one notch up and back.
#[tokio::test]
async fn one_notch_up_under_a_selection_marks_nothing() {
    let (mut rig, _) = at_the_newest_of(25).await;
    let seq = rig.row("m-20").seq;
    rig.core.hold_rows(channel(), Some((seq, seq)));
    miss(&rig, 25, 90);
    let (id, _) = last_landing(&reconnect(&mut rig).await);
    report(&mut rig, id, true).await;
    report(&mut rig, id, false).await;
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().unwrap(), "m-24");
}

/// Live messages while core withholds the mark count as unread once the reader leaves.
#[tokio::test]
async fn live_messages_while_the_mark_is_withheld_count_as_unread() {
    let (mut rig, _) = at_the_newest_of(25).await;
    miss(&rig, 25, 200);
    failing_around(&rig, 400, false);
    let (id, _) = last_landing(&reconnect(&mut rig).await);
    report(&mut rig, id, true).await;
    let unread = |rig: &Rig| rig.core.channels("comm".into())[0].unread_count;
    let before = unread(&rig);
    for n in 225..230 {
        rig.core
            .ingest(new_message(&format!("m-{n}"), "someone", "x"));
    }
    rig.settle().await;
    rig.core.close_conversation(channel());
    rig.settle().await;
    assert_eq!(unread(&rig), before + 5);
}

/// Many of my own messages from another device among the missed, at the cap.
#[tokio::test(start_paused = true)]
async fn my_own_among_the_missed_at_the_row_cap_mark_nothing() {
    let (mut rig, _) = at_the_newest_of(25).await;
    rig.core.limit_rows(&channel(), 150);
    miss(&rig, 25, 160);
    let mut rows = history("m", 185);
    for row in rows.iter_mut() {
        let n: u32 = row.id[2..].parse().unwrap();
        if n >= 25 && n.is_multiple_of(3) {
            *row = message(&row.id.clone(), ME, "elsewhere");
        }
    }
    rig.backend.set_messages(rows);
    *rig.backend.unread.lock().unwrap() = counts("m-24", 107);
    let (id, at) = last_landing(&reconnect(&mut rig).await);
    if at == Landing::Kept || at == Landing::Newest {
        report(&mut rig, id, true).await;
    }
    assert_eq!(
        marks(&rig).last().unwrap(),
        "m-24",
        "{at:?} {:?}",
        rig.ids().first()
    );
}

/// The message last read was deleted in a long gap. The reader reads back past where they were, then down.
#[tokio::test]
async fn with_the_last_read_deleted_reading_back_over_everything_marks_it() {
    let mut rig = rig_with(300, counts("m-299", 0)).await;
    open(&rig).await;
    let id = landed(&rig.settle().await)[0].0;
    report(&mut rig, id, true).await;
    let mut rows = history("m", 500);
    rows.retain(|row| row.id != "m-299");
    rig.backend.set_messages(rows);
    *rig.backend.unread.lock().unwrap() = counts("m-299", 200);
    failing_around(&rig, 404, false);
    let (id, at) = last_landing(&reconnect(&mut rig).await);
    assert_eq!(at, Landing::Newest);
    report(&mut rig, id, true).await;
    report(&mut rig, id, false).await;
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().map(String::as_str), Some("m-299"));
    report(&mut rig, id, false).await;
    while !has_row(&rig, "m-280") {
        rig.core.load_older(channel()).await.unwrap();
        rig.settle().await;
    }
    report(&mut rig, id, false).await;
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().map(String::as_str), Some("m-499"));
}

/// The divider and the newest don't fit the list together: coming back down from the divider counts.
#[tokio::test]
async fn reading_back_to_a_divider_that_does_not_fit_with_the_newest_marks() {
    let (mut rig, _) = at_the_newest_of(25).await;
    rig.core.limit_rows(&channel(), 150);
    miss(&rig, 25, 200);
    failing_around(&rig, 400, false);
    let (id, at) = last_landing(&reconnect(&mut rig).await);
    assert_eq!(at, Landing::Newest);
    report(&mut rig, id, true).await;
    report(&mut rig, id, false).await;
    while !has_row(&rig, "m-24") {
        rig.core.load_older(channel()).await.unwrap();
        rig.settle().await;
    }
    assert!(!rig.core.at_live_edge(channel()));
    while !rig.core.at_live_edge(channel()) {
        rig.core.load_newer(channel()).await.unwrap();
        rig.settle().await;
    }
    report(&mut rig, id, true).await;
    assert_eq!(marks(&rig).last().map(String::as_str), Some("m-224"));
}

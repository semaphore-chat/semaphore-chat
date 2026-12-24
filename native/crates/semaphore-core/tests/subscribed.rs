//! #1440: the server answers `subscribeAll` once the socket is in its rooms. A read made before
//! that can miss a message sent in between, so a (re)connect reads on the answer, not before.

mod common;

use common::*;
use semaphore_core::model::Landing;
use semaphore_core::platform::CoreEvent;
use semaphore_core::realtime::RealtimeEvent;
use std::sync::atomic::Ordering;
use tokio::sync::oneshot;

async fn until(reached: impl Fn() -> bool) {
    for _ in 0..10_000 {
        if reached() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("never happened");
}

fn page_requests(rig: &Rig) -> u64 {
    rig.backend.page_requests.load(Ordering::SeqCst)
}

fn unread_requests(rig: &Rig) -> u64 {
    rig.backend.unread_requests.load(Ordering::SeqCst)
}

/// Signed in, and the socket not yet connected.
async fn unconnected() -> Rig {
    let rig = Rig::new();
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.core.run_until_idle().await;
    rig
}

async fn open_with(rows: usize) -> Rig {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", rows))
        .await;
    rig.settle().await;
    rig
}

#[tokio::test]
async fn a_reconnect_reads_only_once_subscribed_and_once() {
    let mut rig = open_with(3).await;
    let (pages, unread) = (page_requests(&rig), unread_requests(&rig));

    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.settle().await;
    assert_eq!(
        (page_requests(&rig), unread_requests(&rig)),
        (pages, unread)
    );

    // Sent after a read made now would have been answered, before the rooms were joined.
    rig.backend.set_messages(history("m", 4));
    rig.core.ingest(subscribed());
    rig.settle().await;

    assert_eq!(rig.ids(), ["m-0", "m-1", "m-2", "m-3"]);
    assert_eq!(page_requests(&rig), pages + 1);
}

#[tokio::test]
async fn a_message_that_arrives_before_the_answer_does_not_hide_the_gap() {
    let mut rig = open_with(3).await;
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    // The channel's room is joined before the answer: m-5 arrives, m-3 and m-4 were missed.
    rig.backend.set_messages(history("m", 6));
    rig.core.ingest(new_message("m-5", "someone", "m 5"));
    rig.settle().await;

    rig.core.ingest(subscribed());
    rig.settle().await;

    assert_eq!(rig.ids(), ["m-0", "m-1", "m-2", "m-3", "m-4", "m-5"]);
}

#[tokio::test]
async fn the_first_subscribe_reads_again_what_was_loaded_before_it() {
    let mut rig = unconnected().await.open_channel(history("m", 3)).await;
    rig.settle().await;
    let pages = page_requests(&rig);

    rig.core.ingest(connected());
    rig.settle().await;
    assert_eq!(page_requests(&rig), pages);

    rig.backend.set_messages(history("m", 4));
    rig.core.ingest(subscribed());
    rig.settle().await;

    assert_eq!(rig.ids(), ["m-0", "m-1", "m-2", "m-3"]);
    assert_eq!(page_requests(&rig), pages + 1);
}

#[tokio::test]
async fn a_first_load_still_on_its_way_at_the_first_subscribe_is_read_again() {
    let mut rig = unconnected().await;
    rig.backend.set_messages(history("m", 3));
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let open = tokio::spawn(async move { core.open_conversation(channel()).await });
    until(|| page_requests(&rig) > 0).await;

    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    // The load isn't cancelled or restarted: the first paint is no later.
    assert_eq!(page_requests(&rig), 1);
    release.send(()).unwrap();
    open.await.unwrap().unwrap();
    rig.settle().await;

    assert_eq!(page_requests(&rig), 2);
    assert_eq!(rig.ids(), ["m-0", "m-1", "m-2"]);
}

#[tokio::test]
async fn the_first_subscribe_reads_no_messages_when_none_were_loaded() {
    let mut rig = unconnected().await;
    let (pages, unread) = (page_requests(&rig), unread_requests(&rig));

    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;

    // The counts were read at sign-in, before the rooms were joined: once more, and no page.
    assert_eq!(page_requests(&rig), pages);
    assert_eq!(unread_requests(&rig), unread + 1);
}

#[tokio::test]
async fn an_answer_after_the_connection_dropped_reads_nothing() {
    let mut rig = open_with(3).await;
    let pages = page_requests(&rig);

    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(dropped());
    rig.core.ingest(RealtimeEvent::Subscribed);
    rig.settle().await;

    assert_eq!(page_requests(&rig), pages);
}

#[tokio::test]
async fn a_connection_that_drops_before_its_answer_still_leaves_a_gap() {
    let mut rig = unconnected().await.open_channel(history("m", 3)).await;
    rig.core.ingest(connected());
    rig.core.ingest(dropped());
    rig.backend.set_messages(history("m", 4));

    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;

    assert_eq!(rig.ids(), ["m-0", "m-1", "m-2", "m-3"]);
}

// --- Where the reader is: an answer moves nobody ---

fn landings(events: &[CoreEvent]) -> Vec<Landing> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::Landed { at, .. } => Some(at.clone()),
            _ => None,
        })
        .collect()
}

fn at(id: &str) -> Landing {
    Landing::Message {
        message_id: id.into(),
    }
}

async fn jump(rig: &mut Rig, id: &str) -> Vec<CoreEvent> {
    rig.core
        .open_conversation_at(channel(), id.into())
        .await
        .unwrap();
    rig.settle().await
}

fn around_requests(rig: &Rig) -> u64 {
    rig.backend.around_requests.load(Ordering::SeqCst)
}

/// The answer comes, and then again, as after the limit: the list keeps its rows and its place.
async fn answers_change_nothing(rig: &mut Rig) {
    let (rows, reads) = (rig.ids(), (page_requests(rig), around_requests(rig)));
    for _ in 0..2 {
        rig.core.ingest(subscribed());
        let events = rig.settle().await;
        assert_eq!(landings(&events), []);
        assert_eq!(rig.ids(), rows);
    }
    assert_eq!((page_requests(rig), around_requests(rig)), reads);
}

#[tokio::test]
async fn a_jump_made_before_the_first_connection_is_kept() {
    let mut rig = unconnected().await;
    rig.backend.set_messages(history("m", 200));
    jump(&mut rig, "m-20").await;
    rig.core.ingest(connected());
    rig.settle().await;
    answers_change_nothing(&mut rig).await;
    assert!(rig.ids().contains(&"m-20".to_owned()));
}

#[tokio::test]
async fn a_jump_made_between_the_reconnect_and_the_answer_is_kept() {
    let mut rig = open_with(200).await;
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.settle().await;
    jump(&mut rig, "m-20").await;
    answers_change_nothing(&mut rig).await;
    assert!(rig.ids().contains(&"m-20".to_owned()));
}

/// Signed in and not connected, with the channel open at the first of 100 unread.
async fn at_first_unread() -> Rig {
    let mut rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = vec![serde_json::json!({
        "channelId": CHANNEL, "unreadCount": 100, "mentionCount": 0, "lastReadMessageId": "m-99",
    })];
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.core.run_until_idle().await;
    rig.backend.set_messages(history("m", 200));
    rig.core.open_conversation_unread(channel()).await.unwrap();
    let events = rig.settle().await;
    assert!(matches!(landings(&events)[..], [Landing::Unread { .. }]));
    assert!(!rig.core.at_live_edge(channel()));
    rig
}

#[tokio::test]
async fn a_channel_opened_at_its_first_unread_before_the_connection_stays_there() {
    let mut rig = at_first_unread().await;
    rig.core.ingest(connected());
    rig.settle().await;
    answers_change_nothing(&mut rig).await;
}

#[tokio::test]
async fn a_channel_opened_at_its_first_unread_before_the_answer_stays_there() {
    let mut rig = at_first_unread().await;
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    // A new visit: its rows are this connection's.
    rig.core.close_conversation(channel());
    rig.sync();
    rig.rows.clear();
    rig.core.open_conversation_unread(channel()).await.unwrap();
    rig.settle().await;
    assert!(!rig.core.at_live_edge(channel()));
    answers_change_nothing(&mut rig).await;
}

/// A jump whose answer is out while the socket reconnects is read again, as it may be from
/// before the gap. The late answer to the subscribe must not undo it after that.
#[tokio::test]
async fn a_jump_on_its_way_at_the_reconnect_is_kept_by_a_later_answer() {
    let mut rig = open_with(200).await;
    let (release, gate) = oneshot::channel();
    *rig.backend.around_gate.lock().unwrap() = Some(gate);
    rig.core.ingest(dropped());
    let core = rig.core.clone();
    let jumping =
        tokio::spawn(async move { core.open_conversation_at(channel(), "m-100".into()).await });
    until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
    rig.core.ingest(connected());
    release.send(()).unwrap();
    jumping.await.unwrap().unwrap();
    let events = rig.settle().await;
    assert!(
        landings(&events)
            .iter()
            .all(|landing| *landing == at("m-100"))
    );
    assert_eq!(around_requests(&rig), 2);
    answers_change_nothing(&mut rig).await;
    assert!(rig.ids().contains(&"m-100".to_owned()));
}

#[tokio::test]
async fn a_jump_on_its_way_at_the_answer_lands_once() {
    for reconnect in [false, true] {
        let mut rig = if reconnect {
            open_with(200).await
        } else {
            unconnected().await
        };
        rig.backend.set_messages(history("m", 200));
        if reconnect {
            rig.core.ingest(dropped());
        }
        rig.core.ingest(connected());
        rig.settle().await;
        let (release, gate) = oneshot::channel();
        *rig.backend.around_gate.lock().unwrap() = Some(gate);
        let core = rig.core.clone();
        let jumping =
            tokio::spawn(async move { core.open_conversation_at(channel(), "m-20".into()).await });
        until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
        rig.core.ingest(subscribed());
        release.send(()).unwrap();
        jumping.await.unwrap().unwrap();
        let events = rig.settle().await;
        assert_eq!(landings(&events), [at("m-20")], "reconnect={reconnect}");
        assert_eq!(around_requests(&rig), 1);
        assert!(rig.ids().contains(&"m-20".to_owned()));
    }
}

// --- What does end at the newest is caught up all the same ---

#[tokio::test]
async fn a_jump_that_reaches_the_newest_is_caught_up() {
    for held in [false, true] {
        let mut rig = unconnected().await;
        rig.backend.set_messages(history("m", 30));
        rig.core.ingest(connected());
        let (release, gate) = oneshot::channel();
        *rig.backend.around_gate.lock().unwrap() = Some(gate);
        let core = rig.core.clone();
        let jumping =
            tokio::spawn(async move { core.open_conversation_at(channel(), "m-25".into()).await });
        until(|| rig.backend.around_gate.lock().unwrap().is_none()).await;
        if held {
            rig.core.ingest(subscribed());
            release.send(()).unwrap();
            jumping.await.unwrap().unwrap();
        } else {
            release.send(()).unwrap();
            jumping.await.unwrap().unwrap();
            rig.core.ingest(subscribed());
        }
        assert!(rig.core.at_live_edge(channel()));
        // Sent before the rooms were joined, after the jump was answered.
        rig.backend.set_messages(history("m", 31));
        rig.settle().await;
        assert_eq!(rig.ids().last().unwrap(), "m-30", "held={held}");
    }
}

/// The reader pages down from history, and the page that reaches the newest was asked for before
/// the rooms were joined.
#[tokio::test]
async fn a_page_down_to_the_newest_on_its_way_at_the_answer_is_caught_up() {
    let mut rig = unconnected().await;
    rig.backend.set_messages(history("m", 50));
    jump(&mut rig, "m-10").await;
    assert!(!rig.core.at_live_edge(channel()));
    rig.core.ingest(connected());
    rig.settle().await;
    let mut held = None;
    // Pages down until the last one, which is held.
    for _ in 0..10 {
        let (release, gate) = oneshot::channel();
        *rig.backend.gate.lock().unwrap() = Some(gate);
        let core = rig.core.clone();
        let paging = tokio::spawn(async move { core.load_newer(channel()).await });
        until(|| rig.backend.gate.lock().unwrap().is_none()).await;
        let left = 49 - rig.ids().last().unwrap()[2..].parse::<usize>().unwrap();
        if left <= 25 {
            held = Some((release, paging));
            break;
        }
        release.send(()).unwrap();
        paging.await.unwrap().unwrap();
        rig.settle().await;
    }
    let (release, paging) = held.expect("a last page");
    rig.core.ingest(subscribed());
    release.send(()).unwrap();
    paging.await.unwrap().unwrap();
    assert!(rig.core.at_live_edge(channel()));
    rig.backend.set_messages(history("m", 51));
    rig.settle().await;
    assert_eq!(rig.ids().last().unwrap(), "m-50");
}

/// The transport reports the limit, and then the answer that came after it.
#[tokio::test]
async fn an_answer_after_the_limit_catches_up_once_more() {
    for reconnect in [false, true] {
        let mut rig = unconnected().await.open_channel(history("m", 3)).await;
        if reconnect {
            rig.core.ingest(connected());
            rig.core.ingest(dropped());
        }
        rig.core.ingest(connected());
        rig.core.ingest(subscribed());
        rig.settle().await;
        let (pages, unread) = (page_requests(&rig), unread_requests(&rig));

        // Sent after that read, before the rooms were joined.
        rig.backend.set_messages(history("m", 4));
        rig.core.ingest(subscribed());
        rig.core.communities();
        rig.settle().await;

        assert_eq!(rig.ids(), ["m-0", "m-1", "m-2", "m-3"], "{reconnect}");
        assert_eq!(page_requests(&rig), pages + 1);
        assert_eq!(unread_requests(&rig), unread + 1);
    }
}

/// Each catch-up that adds rows needs the client's word again before anything is marked read.
#[tokio::test]
async fn neither_catch_up_marks_what_the_client_has_not_drawn() {
    let marks = |rig: &Rig| -> Vec<String> {
        let emitted = rig.realtime.emitted.lock().unwrap();
        emitted
            .iter()
            .filter(|(name, _)| name == "markAsRead")
            .map(|(_, payload)| payload["lastReadMessageId"].as_str().unwrap().to_owned())
            .collect()
    };
    let landing = |events: &[CoreEvent]| {
        events.iter().rev().find_map(|event| match event {
            CoreEvent::Landed { id, .. } => Some(*id),
            _ => None,
        })
    };
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 60))
        .await;
    rig.settle().await;
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    let mut seen = Vec::new();
    // At the limit, then at the late answer.
    for count in [84, 86] {
        rig.backend.set_messages(history("m", count));
        rig.core.ingest(subscribed());
        let events = rig.settle().await;
        assert_eq!(landings(&events), [Landing::Kept]);
        assert_eq!(marks(&rig), seen, "before the client drew {count}");
        let id = landing(&events).unwrap();
        rig.core.set_at_newest(channel(), id, true);
        rig.settle().await;
        seen.push(format!("m-{}", count - 1));
        assert_eq!(marks(&rig), seen);
    }
}

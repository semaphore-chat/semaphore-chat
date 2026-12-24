//! #1440: the server answers `subscribeAll` once the socket is in its rooms. A read made before
//! that can miss a message sent in between, so a (re)connect reads on the answer, not before.

mod common;

use common::*;
use semaphore_core::realtime::RealtimeEvent;
use std::sync::atomic::Ordering;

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
    while page_requests(&rig) == 0 {
        tokio::task::yield_now().await;
    }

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

//! W1 part B: thread info and subscriptions, search, the unread divider and message links.

mod common;

use common::*;
use semaphore_core::links::parse_message_link;
use semaphore_core::model::{Conversation, LoadState, MessageLink, SearchScope, ViewKey};
use semaphore_core::platform::{CoreError, CoreEvent};
use semaphore_wire::enums::ErrorCode;
use semaphore_wire::events::MARK_AS_READ;
use serde_json::json;
use std::sync::atomic::Ordering;
use tokio::sync::oneshot;

const PARENT: &str = "p-1";

fn thread() -> Conversation {
    Conversation::Thread {
        parent_message_id: PARENT.into(),
    }
}

fn thread_viewed(events: &[CoreEvent]) -> bool {
    events.iter().any(|event| {
        matches!(event, CoreEvent::ViewChanged { view: ViewKey::Thread { parent_message_id } }
            if parent_message_id == PARENT)
    })
}

async fn with_meta(subscribed: bool) -> Rig {
    let rig = Rig::new().signed_in().await;
    rig.backend.reading.set_meta(PARENT, subscribed, 2);
    rig.core.thread_info(PARENT.into());
    rig.core.run_until_idle().await;
    rig
}

// --- Threads ---

#[tokio::test]
async fn thread_info_loads_then_reads_from_the_cache() {
    let rig = Rig::new().signed_in().await;
    rig.backend.reading.set_meta(PARENT, true, 4);
    assert_eq!(
        rig.core.thread_info(PARENT.into()).state,
        LoadState::Loading
    );
    rig.core.run_until_idle().await;
    let info = rig.core.thread_info(PARENT.into());
    assert_eq!(info.state, LoadState::Ready);
    assert!(info.subscribed);
    assert_eq!(info.reply_count, 4);
    assert!(info.last_reply_at_ms.is_some());
    assert!(thread_viewed(&rig.events.take()));
    rig.core.thread_info(PARENT.into());
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.reading.meta_requests(), 1, "cached");
}

#[tokio::test]
async fn opening_a_thread_reads_its_metadata_again() {
    let rig = with_meta(false).await;
    // Another device subscribed: no event says so.
    rig.backend.reading.set_meta(PARENT, true, 2);
    rig.core.open_conversation(thread()).await.unwrap();
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.reading.meta_requests(), 2);
    assert!(rig.core.thread_info(PARENT.into()).subscribed);
}

#[tokio::test]
async fn subscribing_shows_at_once_and_refetches_after() {
    let rig = with_meta(false).await;
    let (release, gate) = oneshot::channel();
    *rig.backend.reading.subscribe_gate.lock().unwrap() = Some(gate);
    rig.events.take();
    let (result, ()) = tokio::join!(rig.core.set_thread_subscribed(PARENT.into(), true), async {
        tokio::task::yield_now().await;
        assert!(rig.core.thread_info(PARENT.into()).subscribed, "optimistic");
        assert!(thread_viewed(&rig.events.take()));
        release.send(()).unwrap();
    });
    result.unwrap();
    rig.core.run_until_idle().await;
    assert!(rig.core.thread_info(PARENT.into()).subscribed);
    assert_eq!(
        *rig.backend.reading.subscribe_calls.lock().unwrap(),
        vec![(PARENT.to_owned(), true)]
    );
    assert_eq!(rig.backend.reading.meta_requests(), 2, "refetched after");

    rig.core
        .set_thread_subscribed(PARENT.into(), false)
        .await
        .unwrap();
    rig.core.run_until_idle().await;
    assert!(!rig.core.thread_info(PARENT.into()).subscribed);
    assert_eq!(
        rig.backend.reading.subscribe_calls.lock().unwrap().last(),
        Some(&(PARENT.to_owned(), false))
    );
}

#[tokio::test]
async fn a_failed_subscribe_rolls_back_and_refetches() {
    let rig = with_meta(false).await;
    let (release, gate) = oneshot::channel();
    *rig.backend.reading.subscribe_gate.lock().unwrap() = Some(gate);
    *rig.backend.reading.subscribe_error.lock().unwrap() = Some(refused_500());
    let (result, ()) = tokio::join!(rig.core.set_thread_subscribed(PARENT.into(), true), async {
        tokio::task::yield_now().await;
        assert!(rig.core.thread_info(PARENT.into()).subscribed, "optimistic");
        release.send(()).unwrap();
    });
    assert!(result.is_err());
    assert!(
        !rig.core.thread_info(PARENT.into()).subscribed,
        "rolled back"
    );
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.reading.meta_requests(), 2, "refetched after");
    assert!(!rig.core.thread_info(PARENT.into()).subscribed);
    assert_eq!(rig.core.thread_info(PARENT.into()).state, LoadState::Ready);
}

fn refused_500() -> semaphore_core::backend::BackendError {
    semaphore_core::backend::BackendError {
        status: 500,
        code: semaphore_wire::enums::ErrorCode::Unknown("INTERNAL".into()),
        message: "boom".into(),
        retryable: true,
        retry_after_ms: None,
    }
}

fn thread_reply(id: &str, author: &str) -> semaphore_core::realtime::RealtimeEvent {
    let mut reply = message_json(id, author, "a reply");
    reply["parentMessageId"] = json!(PARENT);
    event(
        "newThreadReply",
        json!({ "parentMessageId": PARENT, "reply": reply }),
    )
}

#[tokio::test]
async fn my_own_reply_subscribes_me() {
    let rig = with_meta(false).await;
    rig.core.ingest(thread_reply("r-9", "someone"));
    assert!(
        !rig.core.thread_info(PARENT.into()).subscribed,
        "not theirs"
    );
    rig.events.take();
    rig.core.ingest(thread_reply("r-10", ME));
    assert!(thread_viewed(&rig.events.take()));
    assert!(rig.core.thread_info(PARENT.into()).subscribed);
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.backend.reading.meta_requests(),
        2,
        "the count is read again"
    );
}

#[tokio::test]
async fn reply_count_updates_follow_into_the_header() {
    let rig = with_meta(false).await;
    rig.core.ingest(event(
        "threadReplyCountUpdated",
        json!({
            "parentMessageId": PARENT,
            "channelId": CHANNEL,
            "replyCount": 7,
            "lastReplyAt": "2026-09-22T19:00:00.000Z",
        }),
    ));
    let info = rig.core.thread_info(PARENT.into());
    assert_eq!(info.reply_count, 7);
    assert_eq!(info.last_reply_at_ms, Some(1_790_103_600_000));
}

#[tokio::test]
async fn a_removed_parent_reads_as_not_found_without_looping() {
    let rig = Rig::new().signed_in().await;
    // No metadata scripted: the server answers 404.
    rig.core.thread_info(PARENT.into());
    rig.core.run_until_idle().await;
    let LoadState::Failed { error } = rig.core.thread_info(PARENT.into()).state else {
        panic!("not failed");
    };
    assert_eq!(error.code, "NOT_FOUND");
    assert!(!error.retryable);
    for _ in 0..5 {
        rig.core.thread_info(PARENT.into());
        rig.core.run_until_idle().await;
    }
    assert_eq!(
        rig.backend.reading.meta_requests(),
        1,
        "fails once, not per read"
    );

    // Subscribing to it fails, and leaves it not found.
    let error = rig
        .core
        .set_thread_subscribed(PARENT.into(), true)
        .await
        .unwrap_err();
    assert!(error.to_string().starts_with("NOT_FOUND"), "{error}");
    rig.core.run_until_idle().await;
    let info = rig.core.thread_info(PARENT.into());
    assert!(!info.subscribed);
    assert!(matches!(info.state, LoadState::Failed { error } if error.code == "NOT_FOUND"));
    assert_eq!(rig.backend.reading.meta_requests(), 2);
}

// --- Search ---

fn reply_json(id: &str, parent: &str) -> serde_json::Value {
    let mut reply = message_json(id, "someone", "found in a thread");
    reply["parentMessageId"] = json!(parent);
    reply
}

#[tokio::test]
async fn a_channel_search_asks_the_channel_endpoint() {
    let rig = Rig::new().signed_in().await;
    *rig.backend.reading.search_results.lock().unwrap() = vec![
        message_json("m-2", ME, "needle two"),
        reply_json("r-1", PARENT),
    ];
    let hits = rig
        .core
        .search_messages(
            SearchScope::Channel { id: CHANNEL.into() },
            "  needle ".into(),
            Some(20),
        )
        .await
        .unwrap();
    assert_eq!(
        *rig.backend.reading.search_calls.lock().unwrap(),
        vec![(
            "channel".to_owned(),
            CHANNEL.to_owned(),
            "needle".to_owned(),
            Some(20),
            None
        )]
    );
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].row.id.as_deref(), Some("m-2"));
    assert_eq!(hits[0].row.display, "needle two");
    assert!(hits[0].row.mine);
    assert_eq!(hits[0].conversation, channel());
    assert_eq!(hits[0].parent_message_id, None);
    assert_eq!(hits[0].channel_name, None);
    assert_eq!(hits[1].parent_message_id.as_deref(), Some(PARENT));
    assert_eq!(
        hits[1].conversation,
        channel(),
        "a reply's own conversation"
    );
}

#[tokio::test]
async fn a_dm_search_asks_the_group_endpoint() {
    let rig = Rig::new().signed_in().await;
    let mut dm = message_json("d-1", "someone", "in a dm");
    dm["channelId"] = json!(null);
    dm["directMessageGroupId"] = json!("g-1");
    *rig.backend.reading.search_results.lock().unwrap() = vec![dm];
    let hits = rig
        .core
        .search_messages(
            SearchScope::DirectMessage { id: "g-1".into() },
            "dm".into(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        *rig.backend.reading.search_calls.lock().unwrap(),
        vec![(
            "group".to_owned(),
            "g-1".to_owned(),
            "dm".to_owned(),
            None,
            None
        )]
    );
    assert_eq!(
        hits[0].conversation,
        Conversation::DirectMessage { id: "g-1".into() }
    );
}

#[tokio::test]
async fn a_community_search_carries_channel_names() {
    let rig = Rig::new().signed_in().await;
    let mut result = message_json("m-5", "someone", "community hit");
    result["channelId"] = json!("chan-2");
    result["channelName"] = json!("general");
    *rig.backend.reading.community_results.lock().unwrap() = vec![result];
    let hits = rig
        .core
        .search_messages(
            SearchScope::Community { id: "c-1".into() },
            "hit".into(),
            Some(5),
        )
        .await
        .unwrap();
    assert_eq!(
        rig.backend.reading.search_calls.lock().unwrap()[0],
        (
            "community".to_owned(),
            "c-1".to_owned(),
            "hit".to_owned(),
            Some(5),
            None
        )
    );
    assert_eq!(hits[0].channel_name.as_deref(), Some("general"));
    assert_eq!(
        hits[0].conversation,
        Conversation::Channel {
            id: "chan-2".into()
        }
    );
    assert_eq!(hits[0].row.display, "community hit");
}

#[tokio::test]
async fn a_blank_search_asks_nothing() {
    let rig = Rig::new().signed_in().await;
    for query in ["", "   ", "\n\t"] {
        let hits = rig
            .core
            .search_messages(
                SearchScope::Channel { id: CHANNEL.into() },
                query.into(),
                None,
            )
            .await
            .unwrap();
        assert!(hits.is_empty());
    }
    assert!(rig.backend.reading.search_calls.lock().unwrap().is_empty());
}

// --- Search paging ---

/// A search's answers, newest first: `count` messages, each found.
fn search_rows(count: usize) -> Vec<serde_json::Value> {
    (0..count)
        .map(|n| {
            let mut row = message_json(&format!("m-{n:02}"), "ava", "needle");
            row["sentAt"] = json!(format!("2026-09-22T18:{:02}:00.000Z", 59 - n));
            row
        })
        .collect()
}

fn channel_scope() -> SearchScope {
    SearchScope::Channel { id: CHANNEL.into() }
}

#[tokio::test]
async fn a_search_pages_a_page_at_a_time() {
    let rig = Rig::new().signed_in().await;
    *rig.backend.reading.search_results.lock().unwrap() = search_rows(51);
    let scope = channel_scope();

    // The first page: 50 of 51, and a cursor because the page was full.
    assert_eq!(
        rig.core
            .search_results(scope.clone(), "needle".into())
            .state,
        LoadState::Loading
    );
    rig.core.run_until_idle().await;
    let view = rig.core.search_results(scope.clone(), "needle".into());
    assert_eq!(view.state, LoadState::Ready);
    assert_eq!(view.hits.len(), 50);
    assert!(view.more);
    assert!(!view.loading_more);
    assert_eq!(
        rig.backend.reading.search_calls.lock().unwrap()[0].4,
        None,
        "the first page continues after nothing"
    );

    // The last: one more, and no cursor, so nothing more to read.
    rig.core
        .load_more_search(scope.clone(), "needle".into())
        .await
        .unwrap();
    let view = rig.core.search_results(scope.clone(), "needle".into());
    assert_eq!(view.hits.len(), 51);
    assert!(!view.more);
    assert!(!view.loading_more);
    assert_eq!(
        rig.backend.reading.search_calls.lock().unwrap()[1]
            .4
            .as_deref(),
        Some("m-49"),
        "the second page continued after the first page's last id"
    );
    rig.core
        .load_more_search(scope, "needle".into())
        .await
        .unwrap();
    assert_eq!(
        rig.backend.reading.search_calls.lock().unwrap().len(),
        2,
        "nothing more to read"
    );
}

#[tokio::test]
async fn a_new_query_is_its_own_page() {
    let rig = Rig::new().signed_in().await;
    *rig.backend.reading.search_results.lock().unwrap() = search_rows(51);
    let scope = channel_scope();
    rig.core.search_results(scope.clone(), "needle".into());
    rig.core.run_until_idle().await;
    rig.core
        .load_more_search(scope.clone(), "needle".into())
        .await
        .unwrap();
    assert_eq!(
        rig.core
            .search_results(scope.clone(), "needle".into())
            .hits
            .len(),
        51
    );

    // A new query starts over: its own first page, not the pages of the one before.
    assert_eq!(
        rig.core
            .search_results(scope.clone(), "haystack".into())
            .state,
        LoadState::Loading
    );
    rig.core.run_until_idle().await;
    let view = rig.core.search_results(scope.clone(), "haystack".into());
    assert_eq!(view.hits.len(), 50);
    assert!(view.more);
    // The first query still holds what it read.
    assert_eq!(
        rig.core
            .search_results(scope.clone(), "needle".into())
            .hits
            .len(),
        51
    );
}

#[tokio::test]
async fn an_answer_for_a_search_the_user_moved_on_from_lands_in_its_own_page() {
    let rig = Rig::new().signed_in().await;
    *rig.backend.reading.search_results.lock().unwrap() = search_rows(51);
    let scope = channel_scope();
    rig.core.search_results(scope.clone(), "needle".into());
    rig.core.run_until_idle().await;

    let (release, gate) = oneshot::channel();
    *rig.backend.reading.search_gate.lock().unwrap() = Some(gate);
    let more = rig.core.load_more_search(scope.clone(), "needle".into());
    let (result, ()) = tokio::join!(more, async {
        tokio::task::yield_now().await;
        // The page for "needle" is held at the server. Meanwhile the user searches again.
        rig.core.search_results(scope.clone(), "haystack".into());
        rig.core.run_until_idle().await;
        assert_eq!(
            rig.core
                .search_results(scope.clone(), "haystack".into())
                .hits
                .len(),
            50,
            "the held page isn't in this search"
        );
        release.send(()).unwrap();
    });
    result.unwrap();
    assert_eq!(
        rig.core
            .search_results(scope.clone(), "needle".into())
            .hits
            .len(),
        51,
        "it landed in the search it belongs to"
    );
    assert_eq!(
        rig.core.search_results(scope, "haystack".into()).hits.len(),
        50
    );
}

#[tokio::test]
async fn an_answer_after_sign_out_takes_its_page_nowhere() {
    let rig = Rig::new().signed_in().await;
    *rig.backend.reading.search_results.lock().unwrap() = search_rows(51);
    let scope = channel_scope();
    rig.core.search_results(scope.clone(), "needle".into());
    rig.core.run_until_idle().await;
    let (release, gate) = oneshot::channel();
    *rig.backend.reading.search_gate.lock().unwrap() = Some(gate);
    let more = rig.core.load_more_search(scope.clone(), "needle".into());
    let (result, ()) = tokio::join!(more, async {
        tokio::task::yield_now().await;
        rig.core.sign_out().await.unwrap();
        release.send(()).unwrap();
    });
    assert!(result.is_err(), "an answer for an ended session fails");
    assert!(matches!(
        rig.core.session(),
        semaphore_core::model::SessionState::SignedOut
    ));
    assert!(
        rig.core
            .search_results(scope, "needle".into())
            .hits
            .is_empty(),
        "none of the answer landed"
    );
}

#[tokio::test]
async fn a_blank_search_reads_nothing_and_is_ready() {
    let rig = Rig::new().signed_in().await;
    let view = rig.core.search_results(channel_scope(), "   ".into());
    assert_eq!(view.state, LoadState::Ready);
    assert!(view.hits.is_empty());
    assert!(!view.more);
    rig.core.run_until_idle().await;
    assert!(rig.backend.reading.search_calls.lock().unwrap().is_empty());
}

// --- Unread divider ---

fn counts(last_read: &str, unread: i64, mentions: i64) -> Vec<serde_json::Value> {
    vec![json!({
        "channelId": CHANNEL,
        "unreadCount": unread,
        "mentionCount": mentions,
        "lastReadMessageId": last_read,
    })]
}

#[tokio::test]
async fn the_divider_is_where_reading_stopped_when_the_channel_opened() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-2", 2, 1);
    let rig = rig.signed_in().await.open_channel(history("m", 5)).await;
    let marker = rig.core.unread_marker(channel()).expect("a divider");
    assert_eq!(marker.after_message_id, "m-2");
    assert_eq!(marker.unread_count, 2);
    assert_eq!(marker.mention_count, 1);
    let seq = marker.after_seq.expect("the row is loaded");
    let row = rig
        .rows
        .iter()
        .find(|row| row.id.as_deref() == Some("m-2"))
        .unwrap();
    assert_eq!(row.seq, seq);

    // Reading on doesn't move it while the channel stays open.
    rig.core.mark_read(channel(), "m-4".into()).await.unwrap();
    rig.core.ingest(event(
        "readReceiptUpdated",
        json!({
            "channelId": CHANNEL,
            "lastReadMessageId": "m-4",
            "lastReadAt": "2026-09-22T18:10:00.000Z",
        }),
    ));
    rig.core.open_conversation(channel()).await.unwrap();
    assert_eq!(rig.core.unread_marker(channel()), Some(marker));
    assert_eq!(rig.core.unread_marker(thread()), None, "threads have none");
}

#[tokio::test]
async fn counts_that_arrive_late_still_place_the_divider() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-1", 3, 0);
    rig.backend.set_messages(history("m", 5));
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    // Opened before the counts' fetch has run.
    rig.core.open_conversation(channel()).await.unwrap();
    assert_eq!(rig.core.unread_marker(channel()), None);
    rig.events.take();
    rig.core.run_until_idle().await;
    let marker = rig
        .core
        .unread_marker(channel())
        .expect("placed on arrival");
    assert_eq!(marker.after_message_id, "m-1");
    assert!(rig.events.take().iter().any(|event| matches!(event,
        CoreEvent::ViewChanged { view: ViewKey::UnreadMarker { conversation } }
            if *conversation == channel())));
}

#[tokio::test]
async fn a_divider_older_than_the_loaded_rows_has_no_seq() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-1", 40, 0);
    let rig = rig.signed_in().await.open_channel(history("m", 60)).await;
    let marker = rig.core.unread_marker(channel()).expect("a divider");
    assert_eq!(marker.after_message_id, "m-1");
    assert_eq!(marker.after_seq, None, "older than the first page");
}

#[tokio::test]
async fn nothing_unread_means_no_divider() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-4", 0, 0);
    let rig = rig.signed_in().await.open_channel(history("m", 5)).await;
    assert_eq!(rig.core.unread_marker(channel()), None);
}

#[tokio::test]
async fn clearing_the_divider_lasts_until_the_next_open() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-2", 2, 0);
    let rig = rig.signed_in().await.open_channel(history("m", 5)).await;
    assert!(rig.core.unread_marker(channel()).is_some());
    rig.core.clear_unread_marker(channel());
    assert_eq!(rig.core.unread_marker(channel()), None);
    rig.core.open_conversation(channel()).await.unwrap();
    assert_eq!(rig.core.unread_marker(channel()), None, "same visit");

    // Away and back: the counts as they are now. Still unread, since nothing marked it.
    let other = Conversation::Channel { id: "other".into() };
    rig.core.open_conversation(other).await.unwrap();
    rig.core.open_conversation(channel()).await.unwrap();
    assert_eq!(
        rig.core
            .unread_marker(channel())
            .map(|marker| marker.after_message_id),
        Some("m-2".into())
    );
}

// --- Links ---

const SERVER: &str = "https://chat.example";

fn link(conversation: Conversation, community: Option<&str>, message: Option<&str>) -> MessageLink {
    MessageLink {
        community_id: community.map(str::to_owned),
        conversation,
        message_id: message.map(str::to_owned),
    }
}

#[test]
fn every_web_link_shape_parses() {
    let chan = Conversation::Channel { id: "X".into() };
    let dm = Conversation::DirectMessage { id: "G".into() };
    let cases = [
        (
            "https://chat.example/community/C/channel/X?highlight=M",
            link(chan.clone(), Some("C"), Some("M")),
        ),
        (
            "https://chat.example/community/C/channel/X",
            link(chan.clone(), Some("C"), None),
        ),
        (
            "https://chat.example/direct-messages/G?highlight=M",
            link(dm.clone(), None, Some("M")),
        ),
        (
            "https://chat.example/direct-messages?group=G&highlight=M",
            link(dm.clone(), None, Some("M")),
        ),
        (
            "https://chat.example/direct-messages?highlight=M&group=G#top",
            link(dm.clone(), None, Some("M")),
        ),
        // Case, an explicit default port and a trailing slash are the same server.
        (
            "HTTPS://Chat.Example:443/community/C/channel/X/?highlight=M",
            link(chan.clone(), Some("C"), Some("M")),
        ),
    ];
    for (url, expected) in cases {
        assert_eq!(parse_message_link(SERVER, url), Some(expected), "{url}");
    }
    assert_eq!(
        parse_message_link(
            "https://chat.example/",
            "https://chat.example/direct-messages/G"
        ),
        Some(link(dm.clone(), None, None))
    );
    assert_eq!(
        parse_message_link(
            "http://10.0.0.2:3000",
            "http://10.0.0.2:3000/direct-messages/G"
        ),
        Some(link(dm.clone(), None, None))
    );
    assert_eq!(
        parse_message_link(
            "https://example.org/chat",
            "https://example.org/chat/community/C/channel/X?highlight=M"
        ),
        Some(link(chan, Some("C"), Some("M"))),
        "a server under a path"
    );
}

#[test]
fn links_elsewhere_or_malformed_are_refused() {
    let refused = [
        // Another server.
        "https://other.example/community/C/channel/X?highlight=M",
        // Lookalikes.
        "https://chat.example.evil.com/community/C/channel/X",
        "https://evilchat.example/community/C/channel/X",
        "https://chat.example@evil.com/community/C/channel/X",
        "https://evil.com@chat.example/community/C/channel/X",
        // Another port or scheme.
        "https://chat.example:8443/community/C/channel/X",
        "http://chat.example/community/C/channel/X",
        "ftp://chat.example/community/C/channel/X",
        // Not a message page, or ids that aren't ids.
        "https://chat.example/settings",
        "https://chat.example/community/C",
        "https://chat.example/community/C/channel/X/extra",
        "https://chat.example/community/C/channel/..%2Fadmin",
        "https://chat.example/community/C/channel/X?highlight=a%2Fb",
        "https://chat.example/direct-messages",
        "https://chat.example/direct-messages?group=",
        "https://chat.example",
        // Garbage.
        "",
        "not a link",
        "https://",
        "https://:443/community/C/channel/X",
        "https://chat.example:port/community/C/channel/X",
        "/community/C/channel/X",
    ];
    for url in refused {
        assert_eq!(parse_message_link(SERVER, url), None, "{url}");
    }
    assert_eq!(
        parse_message_link(
            "https://example.org/chat",
            "https://example.org/chatter/community/C/channel/X"
        ),
        None
    );
    assert_eq!(
        parse_message_link("garbage", "https://chat.example/direct-messages/G"),
        None
    );
}

#[tokio::test]
async fn a_link_opens_its_conversation_at_the_message() {
    let rig = Rig::new().signed_in().await;
    rig.backend.set_messages(history("m", 5));
    let opened = rig
        .core
        .open_message_link(
            format!("http://server/community/c-1/channel/{CHANNEL}?highlight=m-2"),
            None,
        )
        .await
        .unwrap();
    assert_eq!(opened, channel());
    let mut rows = Vec::new();
    for event in rig.events.take() {
        if let CoreEvent::MessagesChanged { conversation, ops } = event
            && conversation == channel()
        {
            apply(&mut rows, &ops);
        }
    }
    assert!(rows.iter().any(|row| row.id.as_deref() == Some("m-2")));
}

#[tokio::test]
async fn a_thread_reply_link_jumps_to_the_parent_then_opens_the_thread() {
    let rig = Rig::new().signed_in().await;
    let mut rows = history("m", 3);
    rows.insert(1, message(PARENT, "someone", "the parent"));
    rig.backend.set_messages(rows);
    let mut reply = message("r-1", "someone", "the reply");
    reply.parent_message_id = Some(PARENT.into());
    rig.backend
        .thread_replies
        .lock()
        .unwrap()
        .insert(PARENT.into(), vec![reply]);
    rig.backend.reading.set_meta(PARENT, false, 1);
    let opened = rig
        .core
        .open_message_link(
            format!("http://server/community/c-1/channel/{CHANNEL}?highlight=r-1"),
            Some(PARENT.into()),
        )
        .await
        .unwrap();
    assert_eq!(opened, channel());
    let events = rig.events.take();
    let changed: Vec<&Conversation> = events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::MessagesChanged { conversation, .. } => Some(conversation),
            _ => None,
        })
        .collect();
    assert!(changed.contains(&&channel()), "{changed:?}");
    assert!(changed.contains(&&thread()), "{changed:?}");
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.thread_info(PARENT.into()).state, LoadState::Ready);
}

#[tokio::test]
async fn a_link_to_a_message_that_is_gone_fails_not_found() {
    let rig = Rig::new().signed_in().await;
    rig.backend.set_messages(history("m", 3));
    let error = rig
        .core
        .open_message_link(
            format!("http://server/community/c-1/channel/{CHANNEL}?highlight=gone"),
            None,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&error, CoreError::Server { code, status: 404, .. } if code == "NOT_FOUND"),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_link_to_another_server_fails_without_a_request() {
    let rig = Rig::new().signed_in().await;
    let error = rig
        .core
        .open_message_link(
            format!("http://server.evil/community/c-1/channel/{CHANNEL}?highlight=m-1"),
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, CoreError::Failed { .. }));
    assert_eq!(rig.core.unread_marker(channel()), None);
    assert!(
        rig.events
            .take()
            .iter()
            .all(|event| !matches!(event, CoreEvent::MessagesChanged { .. }))
    );
}

#[tokio::test]
async fn message_links_need_a_session() {
    let rig = Rig::new();
    let error = rig
        .core
        .open_message_link("http://server/direct-messages/g".into(), None)
        .await
        .unwrap_err();
    assert!(matches!(error, CoreError::Unavailable { .. }));
}

#[test]
fn the_web_apps_hash_router_links_parse() {
    // The shapes the web app shows and copies: its `HashRouter` routes after `#`, as built by
    // `utils/voiceChannelLink.ts` and `utils/swPush.ts`, with the `?highlight=` its jumps add
    // (`MessageSearch`, `NotificationCenter`, `QuotePreview`).
    let chan = Conversation::Channel { id: "X".into() };
    let dm = Conversation::DirectMessage { id: "G".into() };
    let cases = [
        (
            "https://chat.example/#/community/C/channel/X?highlight=M",
            link(chan.clone(), Some("C"), Some("M")),
        ),
        (
            "https://chat.example/#/community/C/channel/X",
            link(chan.clone(), Some("C"), None),
        ),
        (
            "https://chat.example#/community/C/channel/X",
            link(chan.clone(), Some("C"), None),
        ),
        (
            "https://chat.example/#/direct-messages/G?highlight=M",
            link(dm.clone(), None, Some("M")),
        ),
        (
            "https://chat.example/#/direct-messages/G",
            link(dm.clone(), None, None),
        ),
        (
            "https://chat.example/#/direct-messages?group=G&highlight=M",
            link(dm.clone(), None, Some("M")),
        ),
    ];
    for (url, expected) in cases {
        assert_eq!(parse_message_link(SERVER, url), Some(expected), "{url}");
    }
    assert_eq!(
        parse_message_link(
            "https://example.org/chat",
            "https://example.org/chat/#/community/C/channel/X?highlight=M"
        ),
        Some(link(chan, Some("C"), Some("M"))),
        "a server under a path"
    );
    for refused in [
        "https://other.example/#/community/C/channel/X",
        "https://chat.example/#/settings",
        "https://chat.example/#/community/C/channel/..%2Fadmin",
        // A route after the hash only counts on the server's own page.
        "https://chat.example/elsewhere#/community/C/channel/X",
        "https://chat.example/#/community/C/channel/X?highlight=a%2Fb",
    ] {
        assert_eq!(parse_message_link(SERVER, refused), None, "{refused}");
    }
}

#[tokio::test]
async fn a_thread_link_does_not_open_its_thread_after_the_user_went_elsewhere() {
    let rig = Rig::new().signed_in().await;
    let mut rows = history("m", 3);
    rows.insert(1, message(PARENT, "someone", "the parent"));
    rig.backend.set_messages(rows);
    rig.backend.reading.set_meta(PARENT, false, 1);
    let (release, gate) = oneshot::channel();
    *rig.backend.around_gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let following = tokio::spawn(async move {
        core.open_message_link(
            format!("http://server/community/c-1/channel/{CHANNEL}?highlight=r-1"),
            Some(PARENT.into()),
        )
        .await
    });
    for _ in 0..10_000 {
        if rig.backend.around_gate.lock().unwrap().is_none() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(
        rig.backend.around_gate.lock().unwrap().is_none(),
        "the page was never asked for"
    );
    // Meanwhile the user opens a DM.
    rig.core
        .open_conversation(Conversation::DirectMessage { id: "dm-1".into() })
        .await
        .unwrap();
    release.send(()).unwrap();
    following.await.unwrap().unwrap();
    let opened_thread = rig.events.take().iter().any(|event| {
        matches!(event, CoreEvent::MessagesChanged { conversation, .. } if *conversation == thread())
    });
    assert!(!opened_thread, "the thread opened over the DM");
}

// --- The parent's reply count, on its row ---

fn parent_row(reply_count: i64) -> semaphore_wire::types::MessageDto {
    let mut parent = message_json(PARENT, "ava", "the parent");
    parent["pinned"] = json!(true);
    parent["replyCount"] = json!(reply_count);
    serde_json::from_value(parent).unwrap()
}

#[tokio::test]
async fn a_reply_count_update_reaches_the_row_and_the_cached_pins() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(vec![parent_row(2)])
        .await;
    rig.backend.set_pins(&[parent_row(2)]);
    rig.core.pinned_messages(CHANNEL.into());
    rig.settle().await;
    rig.core.ingest(event(
        "threadReplyCountUpdated",
        json!({
            "parentMessageId": PARENT,
            "channelId": CHANNEL,
            "replyCount": 7,
            "lastReplyAt": "2026-09-22T19:00:00.000Z",
        }),
    ));
    rig.sync();
    assert_eq!(rig.row(PARENT).reply_count, 7);
    assert_eq!(
        rig.core.pinned_messages(CHANNEL.into()).rows[0]
            .row
            .reply_count,
        7
    );
}

#[tokio::test]
async fn my_own_reply_brings_the_rows_count_up_with_the_header() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(vec![parent_row(2)])
        .await;
    rig.backend.reading.set_meta(PARENT, false, 2);
    rig.core.thread_info(PARENT.into());
    rig.settle().await;
    // The server counted the reply; no count event came (or came before the parent loaded).
    rig.backend.reading.set_meta(PARENT, true, 3);
    rig.core.ingest(thread_reply("r-10", ME));
    rig.settle().await;
    assert_eq!(rig.core.thread_info(PARENT.into()).reply_count, 3);
    assert_eq!(
        rig.row(PARENT).reply_count,
        3,
        "the row agrees with the header"
    );
}

// --- W10: a search's first page announces itself ---

/// The search views `events` announced, by query.
fn searched(events: &[CoreEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::ViewChanged {
                view: ViewKey::Search { query, .. },
            } => Some(query.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn search_first_page_announces_search_view() {
    let rig = Rig::new().signed_in().await;
    *rig.backend.reading.search_results.lock().unwrap() = search_rows(3);
    let scope = channel_scope();
    rig.core.search_results(scope.clone(), "needle".into());
    rig.events.take();
    rig.core.run_until_idle().await;
    assert_eq!(searched(&rig.events.take()), vec!["needle".to_owned()]);
    let view = rig.core.search_results(scope, "needle".into());
    assert_eq!(view.state, LoadState::Ready);
    assert_eq!(view.hits.len(), 3);
}

#[tokio::test]
async fn search_first_page_failure_announces_search_view_failed() {
    let rig = Rig::new().signed_in().await;
    *rig.backend.reading.search_error.lock().unwrap() =
        Some(semaphore_core::backend::BackendError {
            status: 500,
            code: semaphore_wire::enums::ErrorCode::Unknown("INTERNAL".into()),
            message: "the search index is down".into(),
            retryable: true,
            retry_after_ms: None,
        });
    let scope = channel_scope();
    rig.core.search_results(scope.clone(), "needle".into());
    rig.events.take();
    rig.core.run_until_idle().await;
    assert_eq!(searched(&rig.events.take()), vec!["needle".to_owned()]);
    assert!(matches!(
        rig.core.search_results(scope, "needle".into()).state,
        LoadState::Failed { .. }
    ));
}

#[tokio::test]
async fn search_replaced_query_old_answer_announces_only_its_own_key() {
    let rig = Rig::new().signed_in().await;
    *rig.backend.reading.search_results.lock().unwrap() = search_rows(3);
    let scope = channel_scope();
    // Both first pages are held at the server, so the old one can answer while the new one waits.
    let (release_old, hold_old) = oneshot::channel();
    *rig.backend.reading.search_gate.lock().unwrap() = Some(hold_old);
    rig.core.search_results(scope.clone(), "needle".into());
    let (release_new, hold_new) = oneshot::channel();
    tokio::join!(rig.core.run_until_idle(), async {
        // The first query is at the server (a call is recorded in the same step that takes the
        // gate): the user types another, which is held too.
        for _ in 0..1000 {
            if !rig.backend.reading.search_calls.lock().unwrap().is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
        *rig.backend.reading.search_gate.lock().unwrap() = Some(hold_new);
        rig.core.search_results(scope.clone(), "haystack".into());
        for _ in 0..1000 {
            if rig.backend.reading.search_calls.lock().unwrap().len() >= 2 {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(
            rig.core
                .search_results(scope.clone(), "haystack".into())
                .state,
            LoadState::Loading,
            "the new query is on its way"
        );
        // The old answer lands first: its own view only, and the new one still waits.
        release_old.send(()).unwrap();
        for _ in 0..1000 {
            if rig
                .core
                .search_results(scope.clone(), "needle".into())
                .state
                == LoadState::Ready
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(searched(&rig.events.take()), vec!["needle".to_owned()]);
        let waiting = rig.core.search_results(scope.clone(), "haystack".into());
        assert_eq!(waiting.state, LoadState::Loading);
        assert!(waiting.hits.is_empty(), "none of the old page landed here");
        release_new.send(()).unwrap();
    });
    rig.core.run_until_idle().await;
    assert_eq!(searched(&rig.events.take()), vec!["haystack".to_owned()]);
    let view = rig.core.search_results(scope, "haystack".into());
    assert_eq!(view.state, LoadState::Ready);
    assert_eq!(view.hits.len(), 3);
}

// --- W10: Escape marks the conversation read, whatever is on screen ---

/// The read marks the socket was given, as (conversation field, message id).
fn read_marks(rig: &Rig) -> Vec<(String, String)> {
    rig.realtime
        .emitted
        .lock()
        .unwrap()
        .iter()
        .filter(|(name, _)| name.as_str() == MARK_AS_READ)
        .map(|(_, payload)| {
            let context = ["channelId", "directMessageGroupId"]
                .iter()
                .find_map(|field| payload.get(*field)?.as_str().map(str::to_owned))
                .unwrap_or_default();
            let id = payload["lastReadMessageId"]
                .as_str()
                .unwrap_or("")
                .to_owned();
            (context, id)
        })
        .collect()
}

#[tokio::test]
async fn mark_conversation_read_attached_uses_newest_row() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-3", 2, 0);
    let rig = rig.signed_in().await.open_channel(history("m", 5)).await;
    let before = rig.backend.page_requests.load(Ordering::SeqCst);
    assert!(rig.core.mark_conversation_read(channel()).await.unwrap());
    assert_eq!(
        rig.backend.page_requests.load(Ordering::SeqCst),
        before,
        "the loaded window reaches the live edge: nothing to fetch"
    );
    // `history` serves m-4 first: the newest.
    assert_eq!(
        read_marks(&rig).last(),
        Some(&(CHANNEL.to_owned(), "m-4".to_owned()))
    );
}

#[tokio::test]
async fn mark_conversation_read_detached_fetches_newest() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-50", 2, 0);
    let rig = rig.signed_in().await;
    rig.backend.set_messages(history("m", 60));
    // A jump to the oldest message: more than a page of newer rows, so the window is detached.
    rig.core
        .open_conversation_at(channel(), "m-0".into())
        .await
        .unwrap();
    assert!(!rig.core.at_live_edge(channel()));
    let before = rig.backend.page_requests.load(Ordering::SeqCst);
    assert!(rig.core.mark_conversation_read(channel()).await.unwrap());
    assert_eq!(
        rig.backend.page_requests.load(Ordering::SeqCst),
        before + 1,
        "the detached window doesn't hold the newest, so one message was read"
    );
    assert_eq!(
        read_marks(&rig).last(),
        Some(&(CHANNEL.to_owned(), "m-59".to_owned()))
    );
}

#[tokio::test]
async fn mark_conversation_read_with_zero_unread_does_nothing() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-4", 0, 0);
    let rig = rig.signed_in().await.open_channel(history("m", 5)).await;
    assert!(!rig.core.mark_conversation_read(channel()).await.unwrap());
    assert!(read_marks(&rig).is_empty());
}

#[tokio::test]
async fn mark_conversation_read_answering_after_sign_out_marks_nothing() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-50", 2, 0);
    let rig = rig.signed_in().await;
    rig.backend.set_messages(history("m", 60));
    rig.core
        .open_conversation_at(channel(), "m-0".into())
        .await
        .unwrap();
    let before = rig.backend.page_requests.load(Ordering::SeqCst);
    let (release, gate) = oneshot::channel();
    *rig.backend.gate.lock().unwrap() = Some(gate);
    let read = rig.core.mark_conversation_read(channel());
    let (result, ()) = tokio::join!(read, async {
        for _ in 0..1000 {
            if rig.backend.page_requests.load(Ordering::SeqCst) > before {
                break;
            }
            tokio::task::yield_now().await;
        }
        rig.core.sign_out().await.unwrap();
        release.send(()).unwrap();
    });
    assert!(!result.unwrap(), "an answer for an ended session");
    assert!(read_marks(&rig).is_empty(), "no read mark was sent");
}

// --- Opening where the unread start ---

#[tokio::test]
async fn many_unread_open_around_the_message_last_read() {
    let mut rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-10", 49, 0);
    rig = rig.signed_in().await;
    rig.backend.set_messages(history("m", 60));
    rig.core.open_conversation_unread(channel()).await.unwrap();
    rig.sync();
    let marker = rig.core.unread_marker(channel()).expect("a divider");
    assert_eq!(marker.after_message_id, "m-10");
    assert!(marker.after_seq.is_some(), "the divider's row is loaded");
    assert!(
        !rig.core.at_live_edge(channel()),
        "the window stops short of the newest"
    );
}

#[tokio::test]
async fn few_unread_open_at_the_newest() {
    let mut rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-55", 4, 0);
    rig = rig.signed_in().await;
    rig.backend.set_messages(history("m", 60));
    rig.core.open_conversation_unread(channel()).await.unwrap();
    rig.sync();
    assert!(rig.core.at_live_edge(channel()));
    let marker = rig.core.unread_marker(channel()).expect("a divider");
    assert!(marker.after_seq.is_some());
}

#[tokio::test]
async fn nothing_unread_or_no_counts_yet_open_at_the_newest() {
    let mut rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-59", 0, 0);
    rig = rig.signed_in().await;
    rig.backend.set_messages(history("m", 60));
    rig.core.open_conversation_unread(channel()).await.unwrap();
    assert!(rig.core.at_live_edge(channel()));
    assert_eq!(rig.core.unread_marker(channel()), None);
}

fn unavailable_error() -> semaphore_core::backend::BackendError {
    semaphore_core::backend::BackendError {
        status: 503,
        code: semaphore_wire::enums::ErrorCode::Unknown("UNAVAILABLE".into()),
        message: "503".into(),
        retryable: true,
        retry_after_ms: None,
    }
}

/// Signed in, with sign-in's counts read queued but not yet run (as on a phone just after start).
async fn just_signed_in(rig: &Rig) {
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
}

/// #1246: opened right after sign-in, before the counts have arrived. The open waits for
/// sign-in's read (sending none of its own), so it lands around the message last read and the
/// divider's row is loaded; it used to open the newest page, with the divider out of reach.
#[tokio::test]
async fn opened_before_the_counts_arrive_it_waits_for_them_and_opens_at_the_first_unread() {
    let mut rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-10", 49, 0);
    rig.backend.set_messages(history("m", 60));
    just_signed_in(&rig).await;
    let (opened, ()) = tokio::join!(
        rig.core.open_conversation_unread(channel()),
        rig.core.run_until_idle()
    );
    opened.unwrap();
    rig.sync();
    assert!(
        !rig.core.at_live_edge(channel()),
        "opened around the first unread, not at the newest"
    );
    let marker = rig.core.unread_marker(channel()).expect("a divider");
    assert_eq!(marker.after_message_id, "m-10");
    assert!(marker.after_seq.is_some(), "the divider's row is loaded");
    assert_eq!(
        rig.backend.unread_requests.load(Ordering::SeqCst),
        1,
        "one counts read: sign-in's"
    );
}

/// The counts read fails: the open stops waiting when it does, and opens at the newest.
#[tokio::test]
async fn opened_before_counts_that_fail_it_opens_at_the_newest() {
    let rig = Rig::new();
    *rig.backend.unread_error.lock().unwrap() = Some(unavailable_error());
    rig.backend.set_messages(history("m", 60));
    just_signed_in(&rig).await;
    let (opened, ()) = tokio::join!(
        rig.core.open_conversation_unread(channel()),
        rig.core.run_until_idle()
    );
    opened.unwrap();
    assert!(rig.core.at_live_edge(channel()));
    assert_eq!(rig.core.unread_marker(channel()), None);
}

/// Review of #1247: the open shares sign-in's read, so a message that arrives while it's out
/// (marking it stale) is in the counts that end up cached: the stale answer is read again, and
/// no second read lands on the refetch's mark with old counts.
#[tokio::test]
async fn a_message_while_the_shared_read_is_out_is_in_the_final_counts() {
    let mut rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-10", 49, 0);
    rig.backend.set_messages(history("m", 60));
    let (release, gate) = oneshot::channel();
    *rig.backend.unread_gate.lock().unwrap() = Some(gate);
    just_signed_in(&rig).await;
    let (opened, (), ()) = tokio::join!(
        rig.core.open_conversation_unread(channel()),
        rig.core.run_until_idle(),
        async {
            // Sign-in's read is out (answered from the counts before the message).
            while rig.backend.unread_requests.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
            rig.core.ingest(new_message("m-60", "someone", "new"));
            *rig.backend.unread.lock().unwrap() = counts("m-10", 50, 0);
            release.send(()).unwrap();
        }
    );
    opened.unwrap();
    rig.settle().await;
    assert_eq!(
        rig.backend.unread_requests.load(Ordering::SeqCst),
        2,
        "sign-in's read and the one its stale answer asked for; none from the open"
    );
    // Opened again from the cache: the counts it holds include the message.
    rig.core.close_conversation(channel());
    rig.core.open_conversation_unread(channel()).await.unwrap();
    assert_eq!(
        rig.core
            .unread_marker(channel())
            .expect("a divider")
            .unread_count,
        50
    );
}

/// Review of #1247: a later open wins. A, then B, both just after sign-in and waiting for the
/// counts: when they arrive, B is the conversation on screen and A opens nothing.
#[tokio::test]
async fn a_later_open_wins_over_one_still_waiting_for_the_counts() {
    let mut rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-10", 49, 0);
    rig.backend.set_messages(history("m", 60));
    let (release, gate) = oneshot::channel();
    *rig.backend.unread_gate.lock().unwrap() = Some(gate);
    just_signed_in(&rig).await;
    let other = Conversation::Channel {
        id: "other-channel".into(),
    };
    let (a, b, (), ()) = tokio::join!(
        rig.core.open_conversation_unread(other.clone()),
        async {
            tokio::task::yield_now().await;
            rig.core.open_conversation_unread(channel()).await
        },
        rig.core.run_until_idle(),
        async {
            while rig.backend.unread_requests.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
            tokio::task::yield_now().await;
            release.send(()).unwrap();
        }
    );
    a.unwrap();
    b.unwrap();
    let events = rig.sync();
    assert!(
        !events.iter().any(|event| matches!(
            event,
            CoreEvent::MessagesChanged { conversation, .. } if *conversation == other
        )),
        "A, superseded, opened nothing"
    );
    assert!(!rig.rows.is_empty(), "B's rows came");
    let marker = rig.core.unread_marker(channel()).expect("B's divider");
    assert!(marker.after_seq.is_some(), "B opened at its first unread");
}

/// A counts read that stalls (a slow or unreachable server) holds the open back for
/// `OPEN_COUNTS_WAIT_MS` at most: then it opens at the newest, and the divider lands with the
/// counts. Later opens that session don't wait again.
#[tokio::test(start_paused = true)]
async fn a_stalled_counts_read_holds_one_open_back_briefly_then_opens_at_the_newest() {
    let mut rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-10", 49, 0);
    rig.backend.set_messages(history("m", 60));
    let (release, gate) = oneshot::channel();
    *rig.backend.unread_gate.lock().unwrap() = Some(gate);
    just_signed_in(&rig).await;
    let other = Conversation::Channel {
        id: "other-channel".into(),
    };
    let ((waited, again), ()) = tokio::join!(
        async {
            let started = tokio::time::Instant::now();
            rig.core.open_conversation_unread(channel()).await.unwrap();
            let waited = started.elapsed().as_millis() as u64;
            let started = tokio::time::Instant::now();
            rig.core.open_conversation_unread(other.clone()).await.ok();
            let again = started.elapsed().as_millis() as u64;
            rig.core.open_conversation_unread(channel()).await.unwrap();
            release.send(()).unwrap();
            (waited, again)
        },
        rig.core.run_until_idle()
    );
    assert!((1_500..1_600).contains(&waited), "waited {waited} ms");
    assert_eq!(again, 0, "the next open doesn't wait again");
    rig.sync();
    assert!(rig.core.at_live_edge(channel()), "opened at the newest");
    let marker = rig
        .core
        .unread_marker(channel())
        .expect("a divider, once the counts land");
    assert_eq!(marker.after_message_id, "m-10");
    assert_eq!(
        rig.backend.unread_requests.load(Ordering::SeqCst),
        1,
        "no read of the open's own"
    );
}

/// A counts read that failed and is backing off: the open doesn't wait, and sends nothing.
#[tokio::test(start_paused = true)]
async fn while_a_failed_counts_read_backs_off_the_open_does_not_wait() {
    let rig = Rig::new();
    *rig.backend.unread_error.lock().unwrap() = Some(unavailable_error());
    rig.backend.set_messages(history("m", 60));
    just_signed_in(&rig).await;
    // Sign-in's read fails, and backs off.
    rig.core.run_until_idle().await;
    assert!(
        rig.core
            .query_retry_at(&semaphore_core::cache::keys::op(
                semaphore_core::cache::keys::UNREAD
            ))
            .is_some()
    );
    *rig.backend.unread_error.lock().unwrap() = None;
    let requests = rig.backend.unread_requests.load(Ordering::SeqCst);
    let started = tokio::time::Instant::now();
    rig.core.open_conversation_unread(channel()).await.unwrap();
    assert_eq!(
        started.elapsed().as_millis(),
        0,
        "no wait while backing off"
    );
    assert_eq!(rig.backend.unread_requests.load(Ordering::SeqCst), requests);
    assert!(rig.core.at_live_edge(channel()));
}

/// Offline, the open doesn't wait on a read that can't go out.
#[tokio::test(start_paused = true)]
async fn offline_the_open_does_not_wait_for_the_counts() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("m-10", 49, 0);
    rig.backend.set_messages(history("m", 60));
    just_signed_in(&rig).await;
    rig.core
        .network_changed(semaphore_core::lifecycle::NetworkState::Unavailable);
    let requests = rig.backend.unread_requests.load(Ordering::SeqCst);
    let started = tokio::time::Instant::now();
    rig.core.open_conversation_unread(channel()).await.ok();
    assert_eq!(started.elapsed().as_millis(), 0, "no wait offline");
    assert_eq!(rig.backend.unread_requests.load(Ordering::SeqCst), requests);
}

#[tokio::test]
async fn a_message_last_read_that_is_gone_opens_at_the_newest() {
    let mut rig = Rig::new();
    *rig.backend.unread.lock().unwrap() = counts("deleted", 40, 0);
    rig = rig.signed_in().await;
    rig.backend.set_messages(history("m", 60));
    rig.core.open_conversation_unread(channel()).await.unwrap();
    rig.sync();
    assert!(rig.core.at_live_edge(channel()));
    assert!(!rig.rows.is_empty(), "the newest page loaded");
    let marker = rig.core.unread_marker(channel()).expect("still a marker");
    assert_eq!(marker.after_seq, None, "its row never loads");
}

#[tokio::test]
async fn a_thread_opens_whole_with_no_divider() {
    let rig = Rig::new().signed_in().await;
    rig.core.open_conversation_unread(thread()).await.unwrap();
    assert_eq!(rig.core.unread_marker(thread()), None);
}

/// `CHANNEL` (2 unread, 1 mention) and `other` (2 unread) in `comm`, neither open.
async fn unread_community() -> Rig {
    let rig = Rig::new();
    let channel_in = |id: &str, position: i64| {
        json!({
            "id": id, "name": id, "communityId": "comm", "type": "TEXT", "position": position,
            "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        })
    };
    *rig.backend.channels.lock().unwrap() = vec![channel_in(CHANNEL, 1), channel_in("other", 2)];
    let mut unread = counts("m-3", 2, 1);
    let mut second = counts("o-0", 2, 0).remove(0);
    second["channelId"] = json!("other");
    unread.push(second);
    *rig.backend.unread.lock().unwrap() = unread;
    let rig = rig.signed_in().await;
    rig.core.channels("comm".into());
    rig.core.run_until_idle().await;
    rig
}

fn positions() -> serde_json::Value {
    json!([
        { "channelId": CHANNEL, "lastReadMessageId": "m-4", "lastReadAt": "2026-09-22T19:00:00.000Z" },
        { "channelId": "other", "lastReadMessageId": "o-1", "lastReadAt": "2026-09-22T19:00:00.000Z" },
    ])
}

/// Each channel's `(unread, mentions)` as the list shows it.
fn badges(rig: &Rig) -> Vec<(u32, u32)> {
    rig.core
        .channels("comm".into())
        .into_iter()
        .map(|row| (row.unread_count, row.mention_count))
        .collect()
}

#[tokio::test]
async fn mark_community_read_is_one_request_and_reads_the_counts_again() {
    let rig = unread_community().await;
    assert_eq!(badges(&rig), [(2, 1), (2, 0)]);
    rig.backend.w2.answer("mark_community", positions());
    let reads = rig.backend.unread_requests.load(Ordering::SeqCst);
    // The answer alone moves the counts: the read after it is held off.
    *rig.backend.unread_error.lock().unwrap() = Some(unavailable_error());

    rig.core.mark_community_read("comm".into()).await.unwrap();
    assert_eq!(badges(&rig), [(0, 0), (0, 0)]);
    assert_eq!(rig.backend.w2.count("mark_community"), 1);
    assert!(read_marks(&rig).is_empty(), "no mark per channel");
    rig.core.run_until_idle().await;
    assert!(rig.backend.unread_requests.load(Ordering::SeqCst) > reads);
}

#[tokio::test]
async fn a_message_arriving_while_a_community_is_marked_stays_unread() {
    let rig = unread_community().await;
    rig.backend.w2.answer("mark_community", positions());
    let release = rig.backend.w2.hold("mark_community");
    *rig.backend.unread_error.lock().unwrap() = Some(unavailable_error());
    let (result, ()) = tokio::join!(rig.core.mark_community_read("comm".into()), async {
        tokio::task::yield_now().await;
        rig.core.ingest(new_message("m-9", "someone", "meanwhile"));
        release.send(()).unwrap();
    });
    result.unwrap();
    assert_eq!(badges(&rig), [(1, 0), (0, 0)]);
}

#[tokio::test]
async fn a_read_receipt_ahead_of_the_answer_is_not_taken_off_twice() {
    let rig = unread_community().await;
    rig.backend.w2.answer("mark_community", positions());
    let release = rig.backend.w2.hold("mark_community");
    *rig.backend.unread_error.lock().unwrap() = Some(unavailable_error());
    let (result, ()) = tokio::join!(rig.core.mark_community_read("comm".into()), async {
        tokio::task::yield_now().await;
        rig.core.ingest(event(
            "readReceiptUpdated",
            json!({
                "channelId": CHANNEL, "directMessageGroupId": null,
                "lastReadMessageId": "m-4", "lastReadAt": "2026-09-22T19:00:00.000Z",
            }),
        ));
        rig.core.ingest(new_message("m-9", "someone", "meanwhile"));
        release.send(()).unwrap();
    });
    result.unwrap();
    assert_eq!(badges(&rig), [(1, 0), (0, 0)]);
}

/// A 403, and a 404 about the community rather than the route: neither is an older server.
#[tokio::test]
async fn a_refused_community_read_marks_nothing() {
    for status in [403, 404] {
        let rig = unread_community().await;
        rig.backend.w2.fail_next(
            "mark_community",
            api_error(
                status,
                ErrorCode::Unknown("NOPE".into()),
                "Community not found",
            ),
        );
        let error = rig.core.mark_community_read("comm".into()).await;
        assert!(
            matches!(&error, Err(CoreError::Refused { message, .. }) if message == "Community not found"),
            "{error:?}"
        );
        assert!(read_marks(&rig).is_empty());
        rig.core.run_until_idle().await;
        assert_eq!(badges(&rig), [(2, 1), (2, 0)]);
    }
}

#[tokio::test]
async fn a_community_read_answered_after_sign_out_does_nothing() {
    let rig = unread_community().await;
    rig.backend.w2.answer("mark_community", positions());
    let release = rig.backend.w2.hold("mark_community");
    let (result, ()) = tokio::join!(rig.core.mark_community_read("comm".into()), async {
        tokio::task::yield_now().await;
        rig.core.sign_out().await.unwrap();
        release.send(()).unwrap();
    });
    result.unwrap();
    assert!(read_marks(&rig).is_empty());
}

#[tokio::test]
async fn mark_community_read_marks_each_unread_channel_and_no_other() {
    let rig = Rig::new();
    let channel_in = |id: &str, position: i64| {
        json!({
            "id": id, "name": id, "communityId": "comm", "type": "TEXT", "position": position,
            "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        })
    };
    *rig.backend.channels.lock().unwrap() = vec![channel_in(CHANNEL, 1), channel_in("quiet", 2)];
    *rig.backend.unread.lock().unwrap() = counts("m-3", 2, 0);
    let rig = rig.signed_in().await.open_channel(history("m", 5)).await;
    rig.core.channels("comm".into());
    rig.core.run_until_idle().await;

    rig.core.mark_community_read("comm".into()).await.unwrap();
    assert_eq!(rig.backend.w2.count("mark_community"), 1, "asked first");
    assert_eq!(
        read_marks(&rig),
        vec![(CHANNEL.to_owned(), "m-4".to_owned())]
    );
}

/// Two communities' worth of channels in `comm`, `CHANNEL` and `other` unread.
async fn two_unread() -> Rig {
    let rig = Rig::new();
    let channel_in = |id: &str, position: i64| {
        json!({
            "id": id, "name": id, "communityId": "comm", "type": "TEXT", "position": position,
            "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        })
    };
    *rig.backend.channels.lock().unwrap() = vec![
        channel_in(CHANNEL, 1),
        channel_in("quiet", 2),
        channel_in("other", 3),
    ];
    let mut unread = counts("m-3", 2, 0);
    let mut second = unread[0].clone();
    second["channelId"] = json!("other");
    unread.push(second);
    *rig.backend.unread.lock().unwrap() = unread;
    rig.backend
        .messages
        .lock()
        .unwrap()
        .insert("other".into(), history("o", 2));
    let rig = rig.signed_in().await.open_channel(history("m", 5)).await;
    rig.core.channels("comm".into());
    rig.core.run_until_idle().await;
    rig
}

#[tokio::test(start_paused = true)]
async fn mark_community_read_paces_the_channels_and_runs_once_at_a_time() {
    let rig = two_unread().await;
    let core = rig.core.clone();
    let started = tokio::time::Instant::now();
    let first = tokio::spawn(async move { core.mark_community_read("comm".into()).await });
    tokio::task::yield_now().await;
    // Pressed again while it runs.
    rig.core.mark_community_read("comm".into()).await.unwrap();
    assert_eq!(
        started.elapsed().as_millis(),
        0,
        "not started a second time"
    );
    first.await.unwrap().unwrap();
    assert!(started.elapsed().as_millis() >= 500, "a gap after each");
    let marked: Vec<String> = read_marks(&rig).into_iter().map(|mark| mark.0).collect();
    assert_eq!(marked, [CHANNEL, "other"]);
}

#[tokio::test(start_paused = true)]
async fn mark_community_read_stops_when_the_session_ends() {
    let rig = two_unread().await;
    let core = rig.core.clone();
    let task = tokio::spawn(async move { core.mark_community_read("comm".into()).await });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    rig.core.sign_out().await.unwrap();
    task.await.unwrap().unwrap();
    assert_eq!(read_marks(&rig).len(), 1);
}

const COMMUNITY_FAILED: &str = "Couldn't mark this community as read. Try again.";

/// A server error, and a proxy's own page: neither is the server saying why.
#[tokio::test]
async fn a_failed_community_read_says_the_community_could_not_be_marked() {
    for failure in [
        api_error(500, ErrorCode::Unknown("X".into()), "Internal server error"),
        unparsed_error(404, "<html>Not Found</html>"),
    ] {
        let rig = unread_community().await;
        rig.backend.w2.fail_next("mark_community", failure);
        let error = rig.core.mark_community_read("comm".into()).await;
        assert!(
            matches!(&error, Err(CoreError::Failed { message }) if message == COMMUNITY_FAILED),
            "{error:?}"
        );
    }
}

/// An older server, one channel refused: the words are about the channels, not that refusal.
#[tokio::test(start_paused = true)]
async fn a_channel_refused_on_an_older_server_says_some_could_not_be_marked() {
    let rig = two_unread().await;
    rig.backend.messages.lock().unwrap().remove("other");
    *rig.backend.page_error.lock().unwrap() = Some(api_error(
        403,
        ErrorCode::Unknown("NOPE".into()),
        "No access",
    ));
    let error = rig.core.mark_community_read("comm".into()).await;
    assert!(
        matches!(&error, Err(CoreError::Failed { message })
            if message == "Some channels couldn't be marked as read. Try again."),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_read_receipt_after_the_answer_leaves_the_channel_read() {
    let rig = unread_community().await;
    rig.backend.w2.answer("mark_community", positions());
    *rig.backend.unread_error.lock().unwrap() = Some(unavailable_error());
    rig.core.mark_community_read("comm".into()).await.unwrap();
    rig.core.ingest(event(
        "readReceiptUpdated",
        json!({
            "channelId": CHANNEL, "directMessageGroupId": null,
            "lastReadMessageId": "m-4", "lastReadAt": "2026-09-22T19:00:00.000Z",
        }),
    ));
    rig.core.run_until_idle().await;
    assert_eq!(badges(&rig), [(0, 0), (0, 0)]);
}

#[tokio::test]
async fn a_channel_that_did_not_move_keeps_its_counts_and_notifications_are_read_again() {
    let rig = unread_community().await;
    rig.backend
        .w2
        .answer("notifications", json!({ "notifications": [] }));
    rig.core.notifications();
    rig.core.run_until_idle().await;
    let reads = |rig: &Rig| {
        let calls = rig.backend.w2.calls.lock().unwrap();
        calls
            .iter()
            .filter(|call| call.starts_with("notifications "))
            .count()
    };
    let before = reads(&rig);
    assert!(before > 0);
    rig.backend
        .w2
        .answer("mark_community", json!([positions()[0]]));
    *rig.backend.unread_error.lock().unwrap() = Some(unavailable_error());

    rig.core.mark_community_read("comm".into()).await.unwrap();
    rig.core.run_until_idle().await;
    assert_eq!(badges(&rig), [(0, 0), (2, 0)]);
    assert!(reads(&rig) > before);
}

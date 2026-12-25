//! Auto-marking a conversation's notifications read as it opens, the web's
//! `useAutoMarkNotificationsRead`, and what it leaves alone.

mod common;

use common::*;
use semaphore_core::model::Conversation;
use semaphore_core::realtime::RealtimeEvent;
use serde_json::{Value, json};
use std::future::Future;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::oneshot;

const OTHER_CHANNEL: &str = "chan-other";

fn notification(id: &str, channel: Option<&str>, dm: Option<&str>, read: bool) -> Value {
    json!({
        "id": id, "userId": ME, "type": "USER_MENTION", "messageId": format!("msg-{id}"),
        "channelId": channel, "directMessageGroupId": dm,
        "communityId": channel.map(|_| "comm"),
        "authorId": "u-ava", "parentMessageId": null, "read": read, "dismissed": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
        "author": { "id": "u-ava", "username": "ava", "displayName": "Ava", "avatarUrl": null },
        "message": {
            "id": format!("msg-{id}"),
            "spans": [{ "type": "PLAINTEXT", "text": format!("text {id}") }],
            "channelId": channel, "directMessageGroupId": dm,
        },
    })
}

fn settings_json() -> Value {
    json!({
        "id": "s", "userId": ME, "desktopEnabled": true, "playSound": true, "soundType": "default",
        "doNotDisturb": false, "dndStartTime": null, "dndEndTime": null, "dndTimezone": null,
        "defaultChannelLevel": "mentions", "dmNotifications": true, "friendRequestNotifications": true,
        "createdAt": "2026-09-20T10:00:00.000Z", "updatedAt": "2026-09-20T10:00:00.000Z",
    })
}

/// Signed in with these rows in the centre, and a channel of one message.
async fn rig_with(rows: Vec<Value>) -> Rig {
    let rig = Rig::new();
    rig.backend.w2.answer("settings", settings_json());
    rig.backend
        .w2
        .answer("notifications", json!({ "notifications": rows }));
    rig.backend
        .w2
        .answer("mark_read", notification("any", Some(CHANNEL), None, true));
    let rig = rig
        .open_channel(vec![message("m1", "u-ava", "hello")])
        .await
        .signed_in()
        .await;
    rig.core.open_conversation(channel()).await.unwrap();
    rig
}

fn read_ids(rig: &Rig) -> Vec<String> {
    rig.backend
        .w2
        .calls()
        .into_iter()
        .filter_map(|call| call.strip_prefix("mark_read ").map(str::to_owned))
        .collect()
}

#[tokio::test]
async fn opening_a_conversation_reads_its_unread_notifications_and_no_others() {
    let rig = rig_with(vec![
        notification("n-1", Some(CHANNEL), None, false),
        notification("n-2", Some(OTHER_CHANNEL), None, false),
        notification("n-3", Some(CHANNEL), None, true),
        // A DM's notification in the same centre is not this channel's.
        notification("n-4", None, Some("dm-1"), false),
    ])
    .await;
    rig.core.run_until_idle().await;
    assert_eq!(read_ids(&rig), vec!["n-1".to_owned()]);
    let rows = rig.core.notifications().rows;
    let row = |id: &str| rows.iter().find(|row| row.id == id).unwrap().read;
    assert!(row("n-1"));
    assert!(!row("n-2"), "another channel's stays unread");
    assert!(!row("n-4"), "another conversation's stays unread");
}

#[tokio::test]
async fn a_notification_arriving_while_the_conversation_is_open_is_read_at_once() {
    let rig = rig_with(vec![]).await;
    rig.core.run_until_idle().await;
    assert!(read_ids(&rig).is_empty());

    rig.core.ingest(RealtimeEvent::Event {
        name: "newNotification".into(),
        payload: json!({
            "notificationId": "n-9", "type": "USER_MENTION", "messageId": "msg-9",
            "channelId": CHANNEL, "communityId": "comm", "channelName": "general",
            "authorId": "u-ava",
            "author": { "id": "u-ava", "username": "ava", "displayName": "Ava", "avatarUrl": null },
            "createdAt": "2026-09-22T18:00:00.000Z", "read": false,
            "message": { "id": "msg-9", "channelId": CHANNEL,
                "spans": [{ "type": "PLAINTEXT", "text": "look" }] },
        }),
    });
    rig.core.run_until_idle().await;
    assert_eq!(read_ids(&rig), vec!["n-9".to_owned()]);
    assert!(rig.core.notifications().rows[0].read);
}

#[tokio::test]
async fn a_notification_for_a_closed_conversation_stays_unread() {
    let rig = rig_with(vec![]).await;
    rig.core.run_until_idle().await;
    rig.core.close_conversation(channel());
    // Closing another conversation, or this one twice, changes nothing more.
    rig.core.close_conversation(Conversation::Channel {
        id: "elsewhere".into(),
    });
    rig.core.close_conversation(channel());
    rig.core.ingest(RealtimeEvent::Event {
        name: "newNotification".into(),
        payload: json!({
            "notificationId": "n-7", "type": "USER_MENTION", "messageId": "msg-7",
            "channelId": CHANNEL, "communityId": "comm", "channelName": "general",
            "authorId": "u-ava",
            "author": { "id": "u-ava", "username": "ava", "displayName": "Ava", "avatarUrl": null },
            "createdAt": "2026-09-22T18:00:00.000Z", "read": false,
        }),
    });
    rig.core.run_until_idle().await;
    assert!(read_ids(&rig).is_empty());
    assert!(!rig.core.notifications().rows[0].read);
}

#[tokio::test]
async fn a_notification_arriving_elsewhere_stays_unread() {
    let rig = rig_with(vec![]).await;
    rig.core.run_until_idle().await;
    rig.core.ingest(RealtimeEvent::Event {
        name: "newNotification".into(),
        payload: json!({
            "notificationId": "n-8", "type": "USER_MENTION", "messageId": "msg-8",
            "channelId": OTHER_CHANNEL, "communityId": "comm", "channelName": "other",
            "authorId": "u-ava",
            "author": { "id": "u-ava", "username": "ava", "displayName": "Ava", "avatarUrl": null },
            "createdAt": "2026-09-22T18:00:00.000Z", "read": false,
        }),
    });
    rig.core.run_until_idle().await;
    assert!(read_ids(&rig).is_empty());
    assert!(!rig.core.notifications().rows[0].read);
}

#[tokio::test]
async fn a_failed_auto_mark_is_tried_again_on_the_next_open() {
    let rig = rig_with(vec![]).await;
    rig.core.run_until_idle().await;
    rig.backend.w2.fail_next(
        "mark_read",
        semaphore_core::backend::BackendError {
            status: 500,
            code: semaphore_wire::enums::ErrorCode::Unknown("INTERNAL".into()),
            message: "boom".into(),
            retryable: true,
            retry_after_ms: None,
        },
    );
    // One arrives in the open conversation: the auto-mark tries it, and the server refuses.
    rig.core.ingest(RealtimeEvent::Event {
        name: "newNotification".into(),
        payload: json!({
            "notificationId": "n-5", "type": "USER_MENTION", "messageId": "msg-5",
            "channelId": CHANNEL, "communityId": "comm", "channelName": "general",
            "authorId": "u-ava",
            "author": { "id": "u-ava", "username": "ava", "displayName": "Ava", "avatarUrl": null },
            "createdAt": "2026-09-22T18:00:00.000Z", "read": false,
        }),
    });
    rig.core.run_until_idle().await;
    assert!(
        !rig.core.notifications().rows[0].read,
        "the failed one went back"
    );
    assert_eq!(read_ids(&rig).iter().filter(|id| *id == "n-5").count(), 1);

    // Opening the conversation again tries it once more, and this time it lands.
    rig.core.open_conversation(channel()).await.unwrap();
    rig.core.run_until_idle().await;
    assert!(rig.core.notifications().rows[0].read);
    assert_eq!(read_ids(&rig).iter().filter(|id| *id == "n-5").count(), 2);
}

#[tokio::test]
async fn the_list_is_read_once_a_session_and_then_its_rows_are_marked() {
    let rig = rig_with(vec![notification("n-1", Some(CHANNEL), None, false)]).await;
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.backend.w2.count("notifications"),
        1,
        "the open read the centre, since nothing was loaded yet"
    );
    assert_eq!(read_ids(&rig), vec!["n-1".to_owned()]);

    // Another open of the same conversation reads nothing again.
    rig.core.open_conversation(channel()).await.unwrap();
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w2.count("notifications"), 1);
}

#[tokio::test]
async fn a_dm_reads_its_own_notifications() {
    let rig = rig_with(vec![
        notification("n-1", Some(CHANNEL), None, false),
        notification("n-2", None, Some("dm-1"), false),
    ])
    .await;
    rig.core.run_until_idle().await;
    assert_eq!(read_ids(&rig), vec!["n-1".to_owned()]);
    rig.core
        .open_conversation(Conversation::DirectMessage { id: "dm-1".into() })
        .await
        .unwrap();
    rig.core.run_until_idle().await;
    assert_eq!(read_ids(&rig), vec!["n-1".to_owned(), "n-2".to_owned()]);
}

#[tokio::test]
async fn a_thread_reads_no_notifications() {
    let rig = rig_with(vec![notification("n-1", Some(CHANNEL), None, false)]).await;
    rig.core.run_until_idle().await;
    let before = read_ids(&rig);
    rig.core
        .open_conversation(Conversation::Thread {
            parent_message_id: "p1".into(),
        })
        .await
        .unwrap();
    rig.core.run_until_idle().await;
    assert_eq!(read_ids(&rig), before);
}

fn new_mention(id: &str) -> RealtimeEvent {
    RealtimeEvent::Event {
        name: "newNotification".into(),
        payload: json!({
            "notificationId": id, "type": "USER_MENTION", "messageId": format!("msg-{id}"),
            "channelId": "elsewhere", "communityId": "comm", "channelName": "random",
            "authorId": "u-ava",
            "author": { "id": "u-ava", "username": "ava", "displayName": "Ava", "avatarUrl": null },
            "createdAt": "2026-09-22T18:00:00.000Z", "read": false,
            "message": { "id": format!("msg-{id}"), "channelId": "elsewhere",
                "spans": [{ "type": "PLAINTEXT", "text": "look" }] },
        }),
    }
}

fn unread_reads(rig: &Rig) -> u64 {
    rig.backend.unread_requests.load(Ordering::SeqCst)
}

fn count_reads(rig: &Rig) -> u64 {
    rig.backend.notification_requests.load(Ordering::SeqCst)
}

/// The mention badges are bumped at once, and the server's counts then have the last word: a read
/// that had already counted the row would otherwise leave it counted twice.
#[tokio::test]
async fn an_unread_mention_reads_both_counts_again() {
    let rig = rig_with(vec![]).await;
    rig.core.inbox_unread();
    rig.core.run_until_idle().await;
    let (unread, count) = (unread_reads(&rig), count_reads(&rig));
    rig.core.ingest(new_mention("n-9"));
    rig.core.run_until_idle().await;
    assert_eq!(unread_reads(&rig), unread + 1);
    assert_eq!(count_reads(&rig), count + 1);
    // The server counts none (the bump was for an instant badge only).
    assert_eq!(rig.core.inbox_unread().mentions, 0);
}

/// A count that left the mention out already must not stay one short.
#[tokio::test]
async fn reading_a_notification_counted_here_reads_the_unread_counts_again() {
    let rig = rig_with(vec![]).await;
    rig.core.inbox_unread();
    rig.core.run_until_idle().await;
    rig.core.ingest(new_mention("n-9"));
    rig.core.run_until_idle().await;
    let unread = unread_reads(&rig);
    rig.core.ingest(RealtimeEvent::Event {
        name: "notificationRead".into(),
        payload: json!({ "notificationId": "n-9" }),
    });
    rig.core.run_until_idle().await;
    assert_eq!(unread_reads(&rig), unread + 1);
}

/// `newNotification`'s rule names the unread counts twice; a payload nobody can read asks once.
#[tokio::test]
async fn a_malformed_notification_reads_each_query_once() {
    let rig = rig_with(vec![]).await;
    rig.core.inbox_unread();
    rig.core.run_until_idle().await;
    let (unread, count) = (unread_reads(&rig), count_reads(&rig));
    rig.core.ingest(RealtimeEvent::Event {
        name: "newNotification".into(),
        payload: json!({ "notificationId": 7 }),
    });
    rig.core.run_until_idle().await;
    assert_eq!(unread_reads(&rig), unread + 1);
    assert_eq!(count_reads(&rig), count + 1);
}

/// The rule names the web's block queries, and the block list here comes with the friends.
#[tokio::test]
async fn a_malformed_block_change_reads_the_block_list_again() {
    let rig = rig_with(vec![]).await;
    for name in ["friends", "friend_requests"] {
        rig.backend.w2.answer(name, json!([]));
    }
    rig.backend
        .w2
        .answer("friend_requests", json!({ "sent": [], "received": [] }));
    rig.backend.w2.answer("blocked", json!([]));
    rig.core.friends();
    rig.core.run_until_idle().await;
    let reads = rig.backend.w2.count("blocked");
    rig.core.ingest(RealtimeEvent::Event {
        name: "userBlocksChanged".into(),
        payload: json!({}),
    });
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w2.count("blocked"), reads + 1);
}

fn mention_counts(mentions: i64) -> Vec<Value> {
    vec![json!({
        "channelId": "elsewhere", "directMessageGroupId": null, "unreadCount": mentions,
        "mentionCount": mentions,
    })]
}

/// Runs core while `script` plays out. The script holds reads and changes things under them.
async fn while_running(rig: &Rig, script: impl Future<Output = ()>) {
    let done = AtomicBool::new(false);
    tokio::join!(
        async {
            while !done.load(Ordering::SeqCst) {
                rig.core.run_until_idle().await;
                tokio::task::yield_now().await;
            }
        },
        async {
            script.await;
            done.store(true, Ordering::SeqCst);
        }
    );
}

async fn until(condition: impl Fn() -> bool) {
    for _ in 0..1000 {
        if condition() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("never happened");
}

fn hold(gate: &Mutex<Option<oneshot::Receiver<()>>>) -> oneshot::Sender<()> {
    let (release, held) = oneshot::channel();
    *gate.lock().unwrap() = Some(held);
    release
}

/// An answer that was out while the counts changed is not shown: the badge would go back and
/// forth. A stream of changes can't keep the count from landing: the third outdated answer does.
#[tokio::test]
async fn an_outdated_unread_answer_is_dropped_twice_at_most() {
    let rig = rig_with(vec![]).await;
    *rig.backend.unread.lock().unwrap() = mention_counts(0);
    rig.core.inbox_mentions();
    rig.core.run_until_idle().await;
    let start = unread_reads(&rig);
    let mut release = hold(&rig.backend.unread_gate);
    // The server's answer to the read that is out next: one more than what's shown.
    *rig.backend.unread.lock().unwrap() = mention_counts(5);
    while_running(&rig, async {
        rig.core.ingest(new_mention("n-1"));
        for read in 1..=3 {
            until(|| unread_reads(&rig) == start + read).await;
            assert_eq!(rig.core.inbox_mentions(), read as u32, "read {read}");
            // Changes the counts under the held read, then holds the one after it.
            rig.core.ingest(new_mention(&format!("m-{read}")));
            let next = hold(&rig.backend.unread_gate);
            std::mem::replace(&mut release, next).send(()).unwrap();
        }
        until(|| unread_reads(&rig) == start + 4).await;
        assert_eq!(rig.core.inbox_mentions(), 5, "the third answer is shown");
        release.send(()).unwrap();
    })
    .await;
}

/// The notification count is held to the same: an answer from before a read doesn't come back.
#[tokio::test]
async fn an_outdated_notification_count_is_dropped() {
    let rig = rig_with(vec![]).await;
    rig.core.inbox_unread();
    rig.core.run_until_idle().await;
    let start = count_reads(&rig);
    let first = hold(&rig.backend.notification_count_gate);
    *rig.backend.notification_count.lock().unwrap() = 2;
    while_running(&rig, async {
        rig.core.ingest(new_mention("n-1"));
        until(|| count_reads(&rig) == start + 1).await;
        // Read elsewhere while that answer (2) is on its way.
        *rig.backend.notification_count.lock().unwrap() = 0;
        rig.core.ingest(RealtimeEvent::Event {
            name: "notificationRead".into(),
            payload: json!({ "notificationId": "n-1" }),
        });
        let second = hold(&rig.backend.notification_count_gate);
        first.send(()).unwrap();
        until(|| count_reads(&rig) == start + 2).await;
        assert_eq!(rig.core.inbox_unread().mentions, 1, "not the old 2");
        second.send(()).unwrap();
    })
    .await;
    assert_eq!(rig.core.inbox_unread().mentions, 0);
}

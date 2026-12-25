//! What UI units asked core for: the live-edge paging, the row fields, and the new reads.

mod common;

use common::*;
use semaphore_core::cache::keys;
use semaphore_core::model::{Conversation, InboxUnread, LoadState, SendState, ViewKey};
use semaphore_core::platform::CoreEvent;
use semaphore_core::realtime::RealtimeError;
use semaphore_core::store::MAX_ROWS;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

fn pages(rig: &Rig) -> u64 {
    rig.backend.page_requests.load(Ordering::SeqCst)
}

/// `count` messages, opened far enough from the newest that the window is detached.
async fn detached(count: usize, anchor: usize) -> Rig {
    let mut rig = Rig::new().signed_in().await;
    rig.backend.set_messages(history("m", count));
    rig.core
        .open_conversation_at(channel(), format!("m-{anchor}"))
        .await
        .unwrap();
    rig.sync();
    rig
}

fn view_changed(events: &[CoreEvent], view: ViewKey) -> bool {
    events
        .iter()
        .any(|event| matches!(event, CoreEvent::ViewChanged { view: seen } if *seen == view))
}

// --- Paging toward the live edge ---

#[tokio::test]
async fn opening_at_a_message_detaches_a_window_that_stops_short_of_the_edge() {
    let rig = detached(100, 10).await;
    // 25 each side, clipped to what's older.
    assert_eq!(rig.rows.first().unwrap().id.as_deref(), Some("m-0"));
    assert_eq!(rig.rows.last().unwrap().id.as_deref(), Some("m-35"));
    assert!(!rig.core.at_live_edge(channel()));
}

#[tokio::test]
async fn opening_at_a_message_near_the_edge_stays_attached() {
    let rig = detached(30, 28).await;
    assert_eq!(rig.rows.last().unwrap().id.as_deref(), Some("m-29"));
    assert!(rig.core.at_live_edge(channel()));
}

#[tokio::test]
async fn opening_at_a_loaded_message_fetches_nothing() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 5))
        .await;
    let before = pages(&rig);
    let ids = rig.ids();
    rig.core
        .open_conversation_at(channel(), "m-2".into())
        .await
        .unwrap();
    rig.sync();
    assert_eq!(pages(&rig), before);
    assert_eq!(rig.ids(), ids);
    assert!(rig.core.at_live_edge(channel()));
}

#[tokio::test]
async fn opening_at_a_missing_message_fails_and_keeps_the_rows() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 5))
        .await;
    let ids = rig.ids();
    assert!(
        rig.core
            .open_conversation_at(channel(), "gone".into())
            .await
            .is_err()
    );
    rig.sync();
    assert_eq!(rig.ids(), ids);
}

#[tokio::test]
async fn opening_at_a_message_refuses_to_replace_held_rows() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 5))
        .await;
    let seq = rig.rows[0].seq;
    rig.core.hold_rows(channel(), Some((seq, seq)));
    let ids = rig.ids();
    assert!(
        rig.core
            .open_conversation_at(channel(), "elsewhere".into())
            .await
            .is_err()
    );
    rig.sync();
    assert_eq!(rig.ids(), ids);
}

#[tokio::test]
async fn opening_at_a_message_works_in_a_dm() {
    let rig = Rig::new().signed_in().await;
    rig.backend
        .messages
        .lock()
        .unwrap()
        .insert("dm".into(), history("d", 100));
    let dm = Conversation::DirectMessage { id: "dm".into() };
    rig.core
        .open_conversation_at(dm.clone(), "d-50".into())
        .await
        .unwrap();
    assert!(!rig.core.at_live_edge(dm.clone()));
    while !rig.core.at_live_edge(dm.clone()) {
        rig.core.load_newer(dm.clone()).await.unwrap();
    }
}

#[tokio::test]
async fn load_newer_appends_until_the_edge_then_new_messages_land() {
    let mut rig = detached(100, 10).await;
    rig.core.ingest(new_message("skipped", "someone", "x"));
    rig.sync();
    assert_eq!(rig.rows.last().unwrap().id.as_deref(), Some("m-35"));

    let mut loads = 0;
    while !rig.core.at_live_edge(channel()) {
        rig.core.load_newer(channel()).await.unwrap();
        rig.sync();
        loads += 1;
        assert!(loads < 10, "never reached the edge");
    }
    assert_eq!(rig.rows.last().unwrap().id.as_deref(), Some("m-99"));
    let expected: Vec<String> = (0..100).map(|n| format!("m-{n}")).collect();
    assert_eq!(rig.ids(), expected);
    assert!(rig.rows.windows(2).all(|pair| pair[0].seq < pair[1].seq));

    rig.core.ingest(new_message("after", "someone", "x"));
    rig.sync();
    assert_eq!(rig.rows.last().unwrap().id.as_deref(), Some("after"));
}

#[tokio::test]
async fn the_history_start_is_known_once_the_oldest_page_has_loaded() {
    let rig = Rig::new().signed_in().await;
    assert!(!rig.core.at_history_start(channel()), "nothing opened");
    let short = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 5))
        .await;
    assert!(short.core.at_history_start(channel()));

    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 60))
        .await;
    assert!(!rig.core.at_history_start(channel()));
    let mut loads = 0;
    while !rig.core.at_history_start(channel()) {
        rig.core.load_older(channel()).await.unwrap();
        rig.sync();
        loads += 1;
        assert!(loads < 10, "never reached the start");
    }
    assert_eq!(rig.rows.first().unwrap().id.as_deref(), Some("m-0"));
}

#[tokio::test]
async fn load_newer_at_the_edge_asks_for_nothing() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 5))
        .await;
    let before = pages(&rig);
    rig.core.load_newer(channel()).await.unwrap();
    rig.sync();
    assert_eq!(pages(&rig), before);
}

#[tokio::test]
async fn a_full_last_page_needs_one_more_empty_read_to_reach_the_edge() {
    // 25 newer rows exactly: the server can't tell that page was the last.
    let mut rig = detached(61, 10).await;
    rig.core.load_newer(channel()).await.unwrap();
    assert!(!rig.core.at_live_edge(channel()));
    rig.core.load_newer(channel()).await.unwrap();
    rig.sync();
    assert!(rig.core.at_live_edge(channel()));
    assert_eq!(rig.rows.last().unwrap().id.as_deref(), Some("m-60"));
}

#[tokio::test]
async fn a_message_during_the_last_page_is_not_lost_when_the_window_attaches() {
    let mut rig = detached(40, 10).await;
    assert!(!rig.core.at_live_edge(channel()));
    let before = pages(&rig);
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let load = tokio::spawn(async move { core.load_newer(channel()).await });
    while pages(&rig) == before {
        tokio::task::yield_now().await;
    }
    // The page's snapshot predates this, and the window is still detached.
    rig.core.ingest(new_message("during", "someone", "x"));
    release.send(()).unwrap();
    load.await.unwrap().unwrap();
    rig.sync();

    assert!(rig.core.at_live_edge(channel()));
    assert_eq!(rig.rows.last().unwrap().id.as_deref(), Some("during"));
    let during = rig.ids().iter().filter(|id| *id == "during").count();
    assert_eq!(during, 1);
}

#[tokio::test]
async fn an_edit_to_a_message_outside_the_rows_during_a_page_adds_no_row() {
    let mut rig = detached(40, 10).await;
    // Older than nothing loaded, newer than the page: not a row of this window at all.
    let before = pages(&rig);
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let load = tokio::spawn(async move { core.load_newer(channel()).await });
    while pages(&rig) == before {
        tokio::task::yield_now().await;
    }
    rig.core.ingest(event(
        "updateMessage",
        json!({ "message": message_json("elsewhere", "someone", "edited") }),
    ));
    release.send(()).unwrap();
    load.await.unwrap().unwrap();
    rig.sync();
    assert!(!rig.ids().iter().any(|id| id == "elsewhere"));
}

#[tokio::test]
async fn a_second_load_newer_while_one_runs_asks_for_nothing() {
    let mut rig = detached(100, 10).await;
    let before = pages(&rig);
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let load = tokio::spawn(async move { core.load_newer(channel()).await });
    while pages(&rig) == before {
        tokio::task::yield_now().await;
    }
    rig.core.load_newer(channel()).await.unwrap();
    assert_eq!(pages(&rig), before + 1);
    release.send(()).unwrap();
    load.await.unwrap().unwrap();
    rig.sync();
    assert_eq!(rig.rows.last().unwrap().id.as_deref(), Some("m-60"));
}

#[tokio::test]
async fn a_page_answering_rows_since_replaced_is_dropped() {
    let mut rig = detached(100, 10).await;
    let before = pages(&rig);
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let load = tokio::spawn(async move { core.load_newer(channel()).await });
    while pages(&rig) == before {
        tokio::task::yield_now().await;
    }
    rig.core.jump_to_present(channel()).await.unwrap();
    rig.sync();
    let live = rig.ids();
    release.send(()).unwrap();
    load.await.unwrap().unwrap();
    rig.sync();
    assert_eq!(rig.ids(), live);
    assert!(rig.core.at_live_edge(channel()));
}

#[tokio::test]
async fn jump_to_present_returns_to_the_edge_and_is_a_no_op_there() {
    let mut rig = detached(100, 10).await;
    rig.core.jump_to_present(channel()).await.unwrap();
    rig.sync();
    assert!(rig.core.at_live_edge(channel()));
    assert_eq!(rig.rows.last().unwrap().id.as_deref(), Some("m-99"));
    let before = pages(&rig);
    rig.core.jump_to_present(channel()).await.unwrap();
    assert_eq!(pages(&rig), before);
}

#[tokio::test]
async fn load_newer_keeps_to_the_cap_except_while_rows_are_held() {
    let mut rig = detached(MAX_ROWS + 200, 10).await;
    let seq = rig.rows[0].seq;
    rig.core.hold_rows(channel(), Some((seq, seq)));
    while !rig.core.at_live_edge(channel()) {
        rig.core.load_newer(channel()).await.unwrap();
    }
    rig.sync();
    assert_eq!(rig.rows.len(), MAX_ROWS + 200);

    rig.core.hold_rows(channel(), None);
    rig.sync();
    assert_eq!(rig.rows.len(), MAX_ROWS);
    let newest = format!("m-{}", MAX_ROWS + 199);
    assert_eq!(
        rig.rows.last().unwrap().id.as_deref(),
        Some(newest.as_str())
    );
    assert!(rig.core.at_live_edge(channel()));

    // The oldest went, so an older page can bring them back: from m-200, the 25 before it.
    rig.core.load_older(channel()).await.unwrap();
    rig.sync();
    assert_eq!(rig.rows.first().unwrap().id.as_deref(), Some("m-175"));
}

// --- Discarding a failed send ---

async fn send_text(rig: &mut Rig, text: &str) -> String {
    let nonce = rig
        .core
        .send_message(
            channel(),
            semaphore_core::model::MessageDraft {
                text: text.into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    rig.sync();
    nonce
}

#[tokio::test]
async fn discarding_a_failed_send_removes_its_row_and_it_cannot_be_retried() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    rig.realtime.ack(Ack::Now(Err(RealtimeError::AckTimedOut)));
    let nonce = send_text(&mut rig, "hi").await;
    rig.settle().await;
    assert!(matches!(
        rig.rows.last().unwrap().send_state,
        SendState::Failed { .. }
    ));
    let sent = rig.realtime.sent.lock().unwrap().len();

    rig.core.discard_failed_send(nonce.clone()).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.ids(), ["m-0"]);

    rig.core.retry_send(nonce).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.ids(), ["m-0"]);
    assert_eq!(rig.realtime.sent.lock().unwrap().len(), sent);
}

#[tokio::test]
async fn a_discarded_send_that_really_landed_still_arrives() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    rig.realtime.ack(Ack::Now(Err(RealtimeError::AckTimedOut)));
    let nonce = send_text(&mut rig, "hi").await;
    rig.settle().await;
    rig.core.discard_failed_send(nonce.clone()).await.unwrap();
    rig.sync();
    rig.core.ingest(echo("real", &nonce, "hi"));
    rig.sync();
    assert_eq!(rig.ids(), ["m-0", "real"]);
}

#[tokio::test]
async fn discarding_a_pending_or_settled_send_changes_nothing() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let (release, ack) = tokio::sync::oneshot::channel();
    rig.realtime.ack(Ack::Later(ack));
    let nonce = send_text(&mut rig, "hi").await;

    // Not started, then in flight.
    rig.core.discard_failed_send(nonce.clone()).await.unwrap();
    rig.sync();
    assert_eq!(rig.rows.len(), 2);
    let core = rig.core.clone();
    let driver = tokio::spawn(async move { core.run_until_idle().await });
    while rig.realtime.sent.lock().unwrap().is_empty() {
        tokio::task::yield_now().await;
    }
    rig.core.discard_failed_send(nonce.clone()).await.unwrap();
    rig.sync();
    assert_eq!(rig.rows.len(), 2);

    release
        .send(Ok(vec![json!({ "ok": true, "messageId": "real" })]))
        .unwrap();
    driver.await.unwrap();
    rig.sync();

    // Settled.
    rig.core.discard_failed_send(nonce).await.unwrap();
    rig.sync();
    assert_eq!(rig.ids(), ["m-0", "real"]);
}

// --- Row fields ---

fn rich_message(id: &str) -> Value {
    let mut message = message_json(id, "someone", "text");
    message["replyTo"] = json!({
        "id": "parent", "authorId": "ava", "sentAt": "2026-09-22T17:00:00.000Z", "deletedAt": null,
        "spans": [
            { "type": "PLAINTEXT", "text": "hello " },
            { "type": "EMOJI", "text": ":wave:", "emojiId": "e1" },
        ],
    });
    message["pinned"] = json!(true);
    message["webhook"] = json!({ "id": "w1", "name": "CI", "avatarUrl": "file-1" });
    message["lastReplyAt"] = json!("2026-09-22T19:00:00.000Z");
    message["linkPreviews"] = json!([{
        "url": "https://example.com", "title": "Example", "imageUrl": "https://example.com/i.png",
    }]);
    message
}

#[tokio::test]
async fn a_row_carries_its_reply_pin_webhook_last_reply_and_previews() {
    let rich: semaphore_wire::types::MessageDto =
        serde_json::from_value(rich_message("rich")).unwrap();
    let mut rig = Rig::new().signed_in().await.open_channel(vec![rich]).await;
    rig.settle().await;

    let row = rig.row("rich");
    let reply = row.reply_to.as_ref().unwrap();
    assert_eq!(reply.message_id, "parent");
    assert_eq!(reply.author.id, "ava");
    // The user fetched for the reply's author reached the row.
    assert_eq!(reply.author.username, "ava");
    assert_eq!(reply.text, "hello :wave:");
    assert!(!reply.deleted);
    assert!(row.pinned);
    assert_eq!(row.webhook.as_ref().unwrap().name, "CI");
    assert_eq!(
        row.last_reply_at_ms,
        Some(
            "2026-09-22T19:00:00.000Z"
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_millisecond()
        )
    );
    assert_eq!(row.link_previews.len(), 1);
    assert_eq!(
        row.link_previews[0].image_url.as_deref(),
        Some("https://example.com/i.png")
    );
}

/// The server blanks a removed message for readers who may not see it, and sends it whole to
/// moderators: a row shows what was sent either way.
#[tokio::test]
async fn a_removed_row_shows_what_the_server_sent_and_a_removed_parent_has_no_text() {
    let mut blanked = rich_message("removed");
    blanked["deletedAt"] = json!("2026-09-22T19:30:00.000Z");
    blanked["replyTo"] = Value::Null;
    blanked["linkPreviews"] = Value::Null;
    blanked["spans"] = json!([]);
    let mut whole = rich_message("whole");
    whole["deletedAt"] = json!("2026-09-22T19:30:00.000Z");
    let mut replying = rich_message("replying");
    replying["replyTo"]["deletedAt"] = json!("2026-09-22T19:30:00.000Z");
    let rows = [blanked, whole, replying]
        .into_iter()
        .map(|row| serde_json::from_value(row).unwrap())
        .collect();
    let mut rig = Rig::new().signed_in().await.open_channel(rows).await;
    rig.settle().await;

    let row = rig.row("removed");
    assert!(row.removed);
    assert!(row.reply_to.is_none());
    assert!(row.link_previews.is_empty());
    assert_eq!(row.display, "");
    let row = rig.row("whole");
    assert!(row.removed);
    assert!(row.reply_to.is_some());
    assert_eq!(row.link_previews.len(), 1);
    assert!(!row.display.is_empty());
    let reply = rig.row("replying").reply_to.clone().unwrap();
    assert!(reply.deleted);
    assert_eq!(reply.text, "");
}

// --- Members ---

fn member(n: usize, roles: Value) -> Value {
    let id = format!("user-{n}");
    json!({
        "id": format!("membership-{n}"), "userId": id, "communityId": "comm",
        "joinedAt": "2026-09-22T18:00:00.000Z", "roles": roles,
        "user": { "id": id, "username": id, "role": "USER", "displayName": null,
                  "avatarUrl": null, "bannerUrl": null, "lastSeen": null, "bio": null,
                  "status": if n == 0 { Value::from("busy") } else { Value::Null } },
    })
}

fn role(name: &str, position: i64, is_default: bool) -> Value {
    json!({
        "id": name, "name": name, "position": position, "isDefault": is_default,
        "hoist": !(is_default && name == "Member"),
        "actions": [], "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

fn set_members(rig: &Rig, count: usize) {
    *rig.backend.members.lock().unwrap() = (0..count).map(|n| member(n, json!([]))).collect();
}

async fn read_members(rig: &mut Rig) -> semaphore_core::model::MemberList {
    assert_eq!(rig.core.members("comm".into()), None);
    rig.settle().await;
    rig.core.members("comm".into()).unwrap()
}

#[tokio::test]
async fn members_load_a_page_at_a_time() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 250);
    let list = read_members(&mut rig).await;
    assert_eq!(list.members.len(), 250);
    assert!(!list.truncated);
    assert_eq!(rig.backend.member_page_requests.load(Ordering::SeqCst), 3);
    assert_eq!(list.members[0].status.as_deref(), Some("busy"));
}

#[tokio::test]
async fn members_stop_at_the_cap_and_say_so() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 1200);
    let list = read_members(&mut rig).await;
    assert_eq!(list.members.len(), 1000);
    assert!(list.truncated);
    assert_eq!(rig.backend.member_page_requests.load(Ordering::SeqCst), 10);
}

#[tokio::test]
async fn exactly_the_cap_is_not_truncated() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 1000);
    let list = read_members(&mut rig).await;
    assert_eq!(list.members.len(), 1000);
    assert!(!list.truncated);
}

#[tokio::test]
async fn a_members_display_role_is_their_highest_that_isnt_the_default_member_role() {
    let mut rig = Rig::new().signed_in().await;
    // As the server makes a community: Community Admin, Moderator and Member are all default.
    *rig.backend.members.lock().unwrap() = vec![
        member(
            0,
            json!([
                role("Member", 100, true),
                role("Admin", 2, false),
                role("Mod", 5, false)
            ]),
        ),
        member(1, json!([role("Member", 100, true)])),
        member(
            2,
            json!([role("Member", 100, true), role("Community Admin", 10, true)]),
        ),
        member(3, json!([role("Moderator", 20, true)])),
    ];
    let list = read_members(&mut rig).await;
    let display = |index: usize| {
        list.members[index]
            .display_role
            .as_ref()
            .map(|role| (role.name.as_str(), role.position))
    };
    assert_eq!(display(0), Some(("Admin", 2)));
    assert_eq!(display(1), None);
    assert_eq!(display(2), Some(("Community Admin", 10)));
    assert_eq!(display(3), Some(("Moderator", 20)));
}

#[tokio::test]
async fn a_members_roles_are_all_but_the_default_member_role_highest_first() {
    let mut rig = Rig::new().signed_in().await;
    *rig.backend.members.lock().unwrap() = vec![
        member(
            0,
            json!([
                role("Mod", 5, false),
                role("Member", 100, true),
                role("Community Admin", 10, true),
                role("Admin", 2, false)
            ]),
        ),
        member(1, json!([role("Member", 100, true)])),
        member(2, json!([])),
        // A custom role that happens to be called Member is not the default one.
        member(3, json!([role("Member", 40, false)])),
    ];
    let list = read_members(&mut rig).await;
    let roles = |index: usize| {
        list.members[index]
            .roles
            .iter()
            .map(|role| (role.name.as_str(), role.position))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        roles(0),
        vec![("Admin", 2), ("Mod", 5), ("Community Admin", 10)]
    );
    assert_eq!(
        list.members[0]
            .display_role
            .as_ref()
            .map(|r| r.name.as_str()),
        Some("Admin")
    );
    assert!(roles(1).is_empty());
    assert!(roles(2).is_empty());
    assert_eq!(roles(3), vec![("Member", 40)]);
}

#[tokio::test]
async fn online_comes_from_presence_and_follows_events() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 2);
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert("user-0".into(), true);
    let list = read_members(&mut rig).await;
    assert!(list.members[0].online);
    assert!(!list.members[1].online);

    rig.core
        .ingest(event("userOnline", json!({ "userId": "user-1" })));
    let events = rig.sync();
    assert!(view_changed(
        &events,
        ViewKey::Members {
            community_id: "comm".into()
        }
    ));
    assert!(rig.core.members("comm".into()).unwrap().members[1].online);

    rig.core
        .ingest(event("userOffline", json!({ "userId": "user-0" })));
    assert!(!rig.core.members("comm".into()).unwrap().members[0].online);

    // Someone not listed here wakes nothing.
    rig.sync();
    rig.core
        .ingest(event("userOnline", json!({ "userId": "stranger" })));
    assert!(!view_changed(
        &rig.sync(),
        ViewKey::Members {
            community_id: "comm".into()
        }
    ));
}

#[tokio::test]
async fn idle_is_a_subset_of_online_and_follows_status_events() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 2);
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert("user-0".into(), true);
    rig.backend
        .bulk_idle
        .lock()
        .unwrap()
        .insert("user-0".into());
    let list = read_members(&mut rig).await;
    assert!(list.members[0].online && list.members[0].idle);
    assert!(!list.members[1].online && !list.members[1].idle);

    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": "user-1", "status": "online" }),
    ));
    let member = &rig.core.members("comm".into()).unwrap().members[1];
    assert!(member.online && !member.idle);
    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": "user-1", "status": "idle" }),
    ));
    let member = &rig.core.members("comm".into()).unwrap().members[1];
    assert!(member.online && member.idle);
    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": "user-1", "status": "online" }),
    ));
    let member = &rig.core.members("comm".into()).unwrap().members[1];
    assert!(member.online && !member.idle, "active again");
    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": "user-1", "status": "idle" }),
    ));
    rig.core
        .ingest(event("userOffline", json!({ "userId": "user-1" })));
    let member = &rig.core.members("comm".into()).unwrap().members[1];
    assert!(!member.online, "a userOffline without a status");
    assert!(!member.idle, "offline clears idle");

    rig.core.ingest(event(
        "userOffline",
        json!({ "userId": "user-0", "status": "offline" }),
    ));
    let member = &rig.core.members("comm".into()).unwrap().members[0];
    assert!(!member.online && !member.idle);
}

#[tokio::test]
async fn a_user_online_event_without_a_status_is_not_idle() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 2);
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert("user-1".into(), true);
    read_members(&mut rig).await;
    // `userOnline` with no `status` is online, not idle.
    rig.core
        .ingest(event("userOnline", json!({ "userId": "user-0" })));
    let member = &rig.core.members("comm".into()).unwrap().members[0];
    assert!(member.online && !member.idle);
}

fn presence_error(status: u16) -> semaphore_core::backend::BackendError {
    semaphore_core::backend::BackendError {
        status,
        code: semaphore_wire::enums::ErrorCode::Unknown("TOO_MANY_REQUESTS".into()),
        message: format!("{status}"),
        retryable: true,
        retry_after_ms: None,
    }
}

/// The owner's report: a 429'd presence read left everyone but them under Offline. Without the
/// map the panel must not say anyone is offline: it isn't ready until the map is.
#[tokio::test]
async fn members_without_the_presence_map_are_not_ready() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 2);
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert("user-1".into(), true);
    *rig.backend.presence_error.lock().unwrap() = Some(presence_error(429));
    let list = read_members(&mut rig).await;
    assert_eq!(list.members.len(), 2);
    assert_ne!(rig.core.members_presence(), LoadState::Ready);
    rig.settle().await;
    assert_ne!(rig.core.members_presence(), LoadState::Ready);

    *rig.backend.presence_error.lock().unwrap() = None;
    rig.core.retry_failed();
    rig.core.members_presence();
    rig.settle().await;
    assert_eq!(rig.core.members_presence(), LoadState::Ready);
    assert!(rig.core.members("comm".into()).unwrap().members[1].online);
}

fn bulk_presence_requests(rig: &Rig) -> u64 {
    rig.backend.bulk_presence_requests.load(Ordering::SeqCst)
}

/// Waits out the presence read's backoff and lets the host's retry timer fire once.
async fn presence_timer_fires(rig: &mut Rig) -> Vec<CoreEvent> {
    let at = rig
        .core
        .query_retry_at(&keys::op(keys::PRESENCE))
        .expect("presence is waiting out a failure");
    let now = rig.clock.0.load(Ordering::SeqCst);
    rig.clock.advance(at.saturating_sub(now));
    rig.sync();
    rig.core.retry_due_queries();
    rig.settle().await
}

/// A 429 on the presence read fails the panel, the timer retries it with no read, and the panel
/// recovers by itself when the server answers again.
#[tokio::test]
async fn a_rate_limited_presence_fails_the_panel_and_recovers_on_the_timer() {
    let mut rig = Rig::new().signed_in().await;
    let panel = ViewKey::Members {
        community_id: "comm".into(),
    };
    set_members(&rig, 2);
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert("user-1".into(), true);
    *rig.backend.presence_error.lock().unwrap() = Some(presence_error(429));
    read_members(&mut rig).await;
    assert!(matches!(
        rig.core.members_presence(),
        LoadState::Failed { .. }
    ));
    let before = bulk_presence_requests(&rig);

    // Still refused: the timer's retry fails again, and the open panel is told.
    let events = presence_timer_fires(&mut rig).await;
    assert_eq!(bulk_presence_requests(&rig), before + 1);
    assert!(view_changed(&events, panel.clone()));
    assert!(matches!(
        rig.core.members_presence(),
        LoadState::Failed { .. }
    ));

    // The server answers: the timer alone brings the panel back, and tells it.
    *rig.backend.presence_error.lock().unwrap() = None;
    let events = presence_timer_fires(&mut rig).await;
    assert_eq!(bulk_presence_requests(&rig), before + 2);
    assert!(view_changed(&events, panel));
    assert_eq!(rig.core.members_presence(), LoadState::Ready);
    assert!(rig.core.members("comm".into()).unwrap().members[1].online);
    assert_eq!(rig.core.query_retry_at(&keys::op(keys::PRESENCE)), None);
}

/// Members in, the presence map still on its way: the panel is loading, not "everyone offline".
#[tokio::test]
async fn members_loaded_with_presence_on_its_way_are_loading() {
    let rig = Rig::new().signed_in().await;
    set_members(&rig, 2);
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.presence_gate.lock().unwrap() = Some(gate);
    assert_eq!(rig.core.members("comm".into()), None);
    let core = rig.core.clone();
    let settle = tokio::spawn(async move { core.run_until_idle().await });
    while bulk_presence_requests(&rig) == 0 || rig.core.members("comm".into()).is_none() {
        tokio::task::yield_now().await;
    }
    assert_eq!(rig.core.members_presence(), LoadState::Loading);
    release.send(()).unwrap();
    settle.await.unwrap();
    assert_eq!(rig.core.members_presence(), LoadState::Ready);
}

/// An event that comes while the map is on its way goes on top of the answer, which is older.
#[tokio::test]
async fn presence_heard_before_the_map_is_not_lost() {
    let rig = Rig::new().signed_in().await;
    set_members(&rig, 2);
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.presence_gate.lock().unwrap() = Some(gate);
    assert_eq!(rig.core.members("comm".into()), None);
    let core = rig.core.clone();
    let settle = tokio::spawn(async move { core.run_until_idle().await });
    let requests = || rig.backend.bulk_presence_requests.load(Ordering::SeqCst);
    while requests() == 0 {
        tokio::task::yield_now().await;
    }
    // The answer on its way says user-1 is offline; then they come online.
    rig.core
        .ingest(event("userOnline", json!({ "userId": "user-1" })));
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert("user-1".into(), true);
    // Hold the read that follows the old answer, to look in between.
    let (release_again, gate) = tokio::sync::oneshot::channel();
    *rig.backend.presence_gate.lock().unwrap() = Some(gate);
    release.send(()).unwrap();
    while requests() < 2 {
        tokio::task::yield_now().await;
    }
    assert_eq!(rig.core.members_presence(), LoadState::Ready);
    assert!(rig.core.members("comm".into()).unwrap().members[1].online);
    release_again.send(()).unwrap();
    settle.await.unwrap();
    assert!(rig.core.members("comm".into()).unwrap().members[1].online);
}

/// Your own presence is read from the same map: online and active until the server says
/// otherwise (it sends your own `userOnline` to you), and a change tells the profile view.
#[tokio::test]
async fn your_own_presence_follows_your_status_events() {
    use semaphore_core::model::OwnPresence;
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 1);
    let active = OwnPresence {
        online: true,
        idle: false,
    };
    assert_eq!(rig.core.own_presence(), active, "before the map is in");
    rig.settle().await;
    assert_eq!(rig.core.own_presence(), active, "no entry for you: active");
    let me = ViewKey::Profile {
        user_id: "me".into(),
    };
    rig.sync();
    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": "me", "status": "idle" }),
    ));
    assert!(view_changed(&rig.sync(), me.clone()));
    assert_eq!(
        rig.core.own_presence(),
        OwnPresence {
            online: true,
            idle: true
        }
    );
    // Someone else's change is not yours.
    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": "user-0", "status": "idle" }),
    ));
    assert!(!view_changed(&rig.sync(), me.clone()));
    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": "me", "status": "online" }),
    ));
    assert!(view_changed(&rig.sync(), me));
    assert_eq!(rig.core.own_presence(), active, "active again");
    rig.core
        .ingest(event("userOffline", json!({ "userId": "me" })));
    assert_eq!(
        rig.core.own_presence(),
        OwnPresence {
            online: false,
            idle: false
        }
    );
}

/// An idle change that comes while the map is on its way goes on top of a non-idle answer.
#[tokio::test]
async fn idle_heard_before_the_map_is_not_lost() {
    let rig = Rig::new().signed_in().await;
    set_members(&rig, 2);
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.presence_gate.lock().unwrap() = Some(gate);
    assert_eq!(rig.core.members("comm".into()), None);
    let core = rig.core.clone();
    let settle = tokio::spawn(async move { core.run_until_idle().await });
    let requests = || rig.backend.bulk_presence_requests.load(Ordering::SeqCst);
    while requests() == 0 {
        tokio::task::yield_now().await;
    }
    // The answer on its way says user-1 is online, not idle; meanwhile they go idle.
    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": "user-1", "status": "idle" }),
    ));
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert("user-1".into(), true);
    rig.backend
        .bulk_idle
        .lock()
        .unwrap()
        .insert("user-1".into());
    let (release_again, gate) = tokio::sync::oneshot::channel();
    *rig.backend.presence_gate.lock().unwrap() = Some(gate);
    release.send(()).unwrap();
    while requests() < 2 {
        tokio::task::yield_now().await;
    }
    assert_eq!(rig.core.members_presence(), LoadState::Ready);
    let member = &rig.core.members("comm".into()).unwrap().members[1];
    assert!(member.online && member.idle, "idle laid over the answer");
    release_again.send(()).unwrap();
    settle.await.unwrap();
    let member = &rig.core.members("comm".into()).unwrap().members[1];
    assert!(member.online && member.idle);
}

/// Waiting events are dropped on a disconnect: the next answer is newer than any of them.
#[tokio::test]
async fn presence_heard_before_a_disconnect_is_dropped() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 2);
    *rig.backend.presence_error.lock().unwrap() = Some(presence_error(429));
    read_members(&mut rig).await;
    rig.core
        .ingest(event("userOnline", json!({ "userId": "user-1" })));
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::Disconnected {
            reason: "transport close".into(),
        });
    *rig.backend.presence_error.lock().unwrap() = None;
    rig.core.retry_failed();
    rig.core.members_presence();
    rig.settle().await;
    assert_eq!(rig.core.members_presence(), LoadState::Ready);
    assert!(!rig.core.members("comm".into()).unwrap().members[1].online);
}

#[tokio::test]
async fn a_profile_event_refetches_that_user_only_and_the_list_reads_it() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 2);
    read_members(&mut rig).await;
    let member_pages = rig.backend.member_page_requests.load(Ordering::SeqCst);
    let users = rig.backend.user_requests.load(Ordering::SeqCst);

    rig.core.ingest(event(
        "userProfileUpdated",
        json!({ "userId": "user-0", "displayName": null, "avatarUrl": null,
                "bannerUrl": null, "bio": null }),
    ));
    let events = rig.settle().await;
    assert_eq!(rig.backend.user_requests.load(Ordering::SeqCst), users + 1);
    assert_eq!(
        rig.backend.member_page_requests.load(Ordering::SeqCst),
        member_pages
    );
    assert!(view_changed(
        &events,
        ViewKey::Members {
            community_id: "comm".into()
        }
    ));
    // `user_json` carries no status, as this user just cleared theirs.
    assert_eq!(
        rig.core.members("comm".into()).unwrap().members[0].status,
        None
    );
}

#[tokio::test]
async fn who_is_listed_refetches_on_membership_and_role_events() {
    for (name, payload) in [
        (
            "memberAddedToCommunity",
            json!({ "communityId": "comm", "userId": "x" }),
        ),
        (
            "userKicked",
            json!({ "communityId": "comm", "userId": "x", "moderatorId": "y" }),
        ),
        (
            "roleAssigned",
            json!({ "communityId": "comm", "userId": "x", "roleId": "r" }),
        ),
    ] {
        let mut rig = Rig::new().signed_in().await;
        set_members(&rig, 1);
        read_members(&mut rig).await;
        let before = rig.backend.member_page_requests.load(Ordering::SeqCst);
        rig.core.ingest(event(name, payload));
        rig.settle().await;
        assert_eq!(
            rig.backend.member_page_requests.load(Ordering::SeqCst),
            before + 1,
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_new_connection_after_a_gap_rereads_members_and_presence() {
    let mut rig = Rig::new().signed_in().await;
    set_members(&rig, 1);
    read_members(&mut rig).await;
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert("user-0".into(), true);
    let before = rig.backend.member_page_requests.load(Ordering::SeqCst);
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let events = rig.settle().await;
    // The list is told to read again, and reading it fetches.
    assert!(view_changed(
        &events,
        ViewKey::Members {
            community_id: "comm".into()
        }
    ));
    // Stale, so still shown while it is read again.
    assert!(rig.core.members("comm".into()).is_some());
    rig.settle().await;
    assert_eq!(
        rig.backend.member_page_requests.load(Ordering::SeqCst),
        before + 1
    );
    assert!(rig.core.members("comm".into()).unwrap().members[0].online);
}

// --- The rail ---

#[tokio::test]
async fn rail_counts_add_up_dms_and_follow_notifications() {
    let mut rig = Rig::new().signed_in().await;
    *rig.backend.unread.lock().unwrap() = vec![
        json!({ "directMessageGroupId": "a", "unreadCount": 2, "mentionCount": 0 }),
        json!({ "directMessageGroupId": "b", "unreadCount": 3, "mentionCount": 0 }),
        json!({ "channelId": "c", "unreadCount": 50, "mentionCount": 0 }),
    ];
    *rig.backend.notification_count.lock().unwrap() = 4;
    rig.core.ingest(event("readReceiptUpdated", json!({})));
    rig.core.rail_counts();
    rig.settle().await;
    // Sign-in read unread before this test scripted it, so ask again through a resync.
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let events = rig.settle().await;
    assert!(view_changed(&events, ViewKey::Rail));
    // The rail reads again, as told, and that fetches.
    rig.core.rail_counts();
    rig.settle().await;
    let counts = rig.core.rail_counts();
    assert_eq!(counts.dm_unread, 5);
    assert_eq!(counts.notifications_unread, 4);
    // No channel mentions among these: the DMs' counts are not mentions.
    assert_eq!(rig.core.inbox_mentions(), 0);

    rig.core.ingest(event(
        "newNotification",
        json!({
            "notificationId": "n1", "type": "THREAD_REPLY", "read": false, "authorId": "a",
            "createdAt": "2026-09-22T18:00:00.000Z", "author": null, "message": null,
            "messageId": null, "channelId": null, "communityId": null, "channelName": null,
            "directMessageGroupId": null,
        }),
    ));
    let events = rig.sync();
    assert!(view_changed(&events, ViewKey::Rail));
    assert_eq!(rig.core.rail_counts().notifications_unread, 5);

    // Read elsewhere: the server's number wins, however many devices said so.
    *rig.backend.notification_count.lock().unwrap() = 1;
    rig.core
        .ingest(event("notificationRead", json!({ "notificationId": "n1" })));
    rig.settle().await;
    assert_eq!(rig.core.rail_counts().notifications_unread, 1);
}

// --- Channels ---

fn capability(channel_id: &str, post: bool) -> Value {
    json!({
        "channelId": channel_id, "view": true, "post": post, "attach": false, "react": true,
        "threadReply": true, "connect": true, "speak": false, "video": false, "share": false,
        "managePermissions": false, "postingRoleNames": ["Admin"],
        "pin": true, "deleteAny": true, "seeRemoved": true, "restricted": false,
        "timedOutUntil": "2026-09-22T19:00:00.000Z",
    })
}

fn slow_channel() -> Value {
    json!({
        "id": "a", "name": "a", "communityId": "comm", "type": "TEXT", "position": 1,
        "isPrivate": false, "slowmodeSeconds": 30, "preset": "PUBLIC",
        "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

#[tokio::test]
async fn a_channel_row_has_slowmode_and_permissions_once_they_load() {
    let rig = Rig::new();
    rig.backend.channels.lock().unwrap().push(slow_channel());
    let mut rig = rig.signed_in().await;
    rig.core.channels("comm".into());
    rig.settle().await;

    // No answer: fail open, by saying nothing.
    let row = rig.core.channels("comm".into()).remove(0);
    assert_eq!(row.slowmode_seconds, 30);
    assert_eq!(row.permissions, None);

    *rig.backend.capabilities.lock().unwrap() = Some(json!({
        "communityId": "comm", "channels": [capability("a", false)],
    }));
    // The 404 is asked again once its wait is over, not on the next read.
    rig.clock.advance(semaphore_core::retry::PERMANENT_MS);
    rig.core.channels("comm".into());
    let events = rig.settle().await;
    assert!(view_changed(
        &events,
        ViewKey::Channels {
            community_id: "comm".into()
        }
    ));
    let row = rig.core.channels("comm".into()).remove(0);
    let permissions = row.permissions.unwrap();
    assert!(!permissions.post && permissions.react && permissions.connect);
    assert_eq!(permissions.posting_role_names, ["Admin"]);
    assert!(permissions.timed_out_until_ms.is_some());

    // A role change re-reads them.
    *rig.backend.capabilities.lock().unwrap() = Some(json!({
        "communityId": "comm", "channels": [capability("a", true)],
    }));
    rig.core.ingest(event(
        "roleAssigned",
        json!({ "communityId": "comm", "userId": "me", "roleId": "r" }),
    ));
    rig.settle().await;
    let row = rig.core.channels("comm".into()).remove(0);
    assert!(row.permissions.unwrap().post);
}

// --- Emoji ---

#[tokio::test]
async fn custom_emojis_read_with_their_file_ids() {
    let mut rig = Rig::new().signed_in().await;
    rig.backend.emojis.lock().unwrap().push(json!({
        "id": "e1", "communityId": "comm", "name": "wave", "fileId": "f1",
        "createdBy": null, "createdAt": "2026-09-22T18:00:00.000Z",
    }));
    assert!(rig.core.custom_emojis("comm".into()).is_empty());
    let events = rig.settle().await;
    assert!(view_changed(
        &events,
        ViewKey::Mentionables {
            community_id: "comm".into()
        }
    ));
    let emojis = rig.core.custom_emojis("comm".into());
    assert_eq!(emojis[0].file_id, "f1");
    assert_eq!(emojis[0].name, "wave");
}

#[tokio::test]
async fn a_custom_emoji_is_looked_up_by_id_and_community() {
    let mut rig = Rig::new().signed_in().await;
    rig.backend.emojis.lock().unwrap().push(json!({
        "id": "e1", "communityId": "comm", "name": "wave", "fileId": "f1",
        "createdBy": null, "createdAt": "2026-09-22T18:00:00.000Z",
    }));
    assert!(!rig.core.custom_emojis_loaded("comm".into()));
    // Like `custom_emojis`, it asks for the community's list when it isn't loaded yet.
    assert!(
        rig.core
            .custom_emoji_by_id("comm".into(), "e1".into())
            .is_none()
    );
    rig.settle().await;
    assert!(rig.core.custom_emojis_loaded("comm".into()));
    let found = rig
        .core
        .custom_emoji_by_id("comm".into(), "e1".into())
        .expect("e1 is loaded");
    assert_eq!(found.name, "wave");
    assert_eq!(found.file_id, "f1");
    assert!(
        rig.core
            .custom_emoji_by_id("comm".into(), "missing".into())
            .is_none()
    );
    // The cache is per community, as `custom_emojis`' is: another community reads its own.
    assert!(
        rig.core
            .custom_emoji_by_id("other".into(), "e1".into())
            .is_none()
    );
    rig.settle().await;
    assert_eq!(
        rig.core
            .custom_emoji_by_id("other".into(), "e1".into())
            .map(|emoji| emoji.name)
            .as_deref(),
        Some("wave")
    );
}

/// NAT-3: a preview's link is opened with the OS handler on click, so only http(s) links stay;
/// a server can't make a card open a share, a file or a protocol handler.
#[tokio::test]
async fn previews_whose_link_is_not_http_are_dropped() {
    let mut message = rich_message("previews");
    message["linkPreviews"] = json!([
        { "url": "https://example.com/a", "title": "kept" },
        { "url": "\\\\attacker.example\\share\\update.exe", "title": "unc" },
        { "url": "file://attacker/share/x.exe", "title": "file" },
        { "url": "search-ms:query=x&crumb=location:\\\\attacker\\share", "title": "search" },
        { "url": "ms-msdt:/id PCWDiagnostic", "title": "msdt" },
        { "url": "javascript:alert(1)", "title": "js" },
        { "url": " https://example.com/lead", "title": "leading space" },
        { "url": "HTTP://EXAMPLE.COM/b", "title": "kept upper" },
    ]);
    let dto: semaphore_wire::types::MessageDto = serde_json::from_value(message).unwrap();
    let mut rig = Rig::new().signed_in().await.open_channel(vec![dto]).await;
    rig.settle().await;
    let row = rig.row("previews");
    let titles: Vec<_> = row
        .link_previews
        .iter()
        .map(|preview| preview.title.clone().unwrap_or_default())
        .collect();
    assert_eq!(titles, ["kept", "kept upper"]);
}

fn notification_row(id: &str, read: bool) -> Value {
    json!({
        "id": id, "userId": "me", "type": "USER_MENTION", "messageId": format!("msg-{id}"),
        "channelId": "c", "directMessageGroupId": null, "communityId": "x",
        "authorId": "a", "parentMessageId": null, "read": read, "dismissed": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
        "author": { "id": "a", "username": "a", "displayName": "A", "avatarUrl": null },
        "message": {
            "id": format!("msg-{id}"),
            "spans": [{ "type": "PLAINTEXT", "text": "hi" }],
            "channelId": "c", "directMessageGroupId": null,
        },
    })
}

#[tokio::test]
async fn inbox_unread_counts_dm_messages_once_and_subtracts_their_mentions() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 2, "mentionCount": 2 })];
    *rig.backend.notification_count.lock().unwrap() = 5;
    let rig = rig.signed_in().await;
    let counts = rig.core.inbox_unread();
    assert_eq!(
        (counts.direct_messages, counts.mentions, counts.total),
        (2, 3, 5)
    );
    assert_eq!(rig.core.badge_count(), 5);
}

/// The DM's own counts skip thread replies, so the Mentions count and its row are all there is.
#[tokio::test]
async fn a_dm_thread_reply_is_counted_and_listed_on_mentions() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 0, "mentionCount": 0 })];
    *rig.backend.notification_count.lock().unwrap() = 1;
    let mut row = notification_row("n1", false);
    row["type"] = json!("THREAD_REPLY");
    row["channelId"] = Value::Null;
    row["communityId"] = Value::Null;
    row["directMessageGroupId"] = json!("a");
    row["parentMessageId"] = json!("p");
    rig.backend
        .w2
        .answer("notifications", json!({ "notifications": [row] }));
    let mut rig = rig.signed_in().await;
    rig.core.notifications();
    rig.core.inbox_unread();
    rig.settle().await;
    let rows = semaphore_core::inbox::inbox_rows(
        semaphore_core::inbox::InboxTab::Mentions,
        &[],
        &rig.core.notifications().rows,
    );
    assert_eq!(rig.core.inbox_unread().mentions, 1);
    assert_eq!(rows.len(), 1);
}

#[tokio::test]
async fn marking_all_read_refreshes_the_dm_mention_counts() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 2, "mentionCount": 2 })];
    *rig.backend.notification_count.lock().unwrap() = 5;
    let mut rig = rig.signed_in().await;
    assert_eq!(rig.core.inbox_unread().mentions, 3);

    *rig.backend.unread.lock().unwrap() = vec![];
    *rig.backend.notification_count.lock().unwrap() = 0;
    rig.backend
        .w2
        .answer("mark_all_read", json!({ "count": 5 }));
    rig.core.mark_all_notifications_read().await.unwrap();
    rig.settle().await;
    assert_eq!(rig.core.inbox_unread().mentions, 0);
    assert_eq!(rig.core.inbox_unread().total, 0);

    rig.core.ingest(event(
        "newNotification",
        json!({
            "notificationId": "n1", "type": "THREAD_REPLY", "read": false, "authorId": "a",
            "createdAt": "2026-09-22T18:00:00.000Z", "author": null, "message": null,
            "messageId": null, "channelId": "c", "communityId": "x", "channelName": "general",
            "directMessageGroupId": null,
        }),
    ));
    let counts = rig.core.inbox_unread();
    assert_eq!(counts.mentions, 1);
}

#[tokio::test]
async fn unread_counts_that_land_alone_change_the_badge() {
    let rig = Rig::new();
    *rig.backend.notification_count.lock().unwrap() = 0;
    let mut rig = rig.signed_in().await;
    assert_eq!(rig.core.inbox_unread().total, 0);
    rig.settle().await;
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 2, "mentionCount": 0 })];
    rig.core.invalidate(&keys::op(keys::UNREAD));
    rig.events.take();
    let events = rig.settle().await;
    assert!(view_changed(&events, ViewKey::Badge));
    assert_eq!(rig.core.inbox_unread().total, 2);
}

#[tokio::test]
async fn inbox_unread_saturates_when_the_counts_disagree() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 1, "mentionCount": 5 })];
    *rig.backend.notification_count.lock().unwrap() = 2;
    let rig = rig.signed_in().await;
    let counts = rig.core.inbox_unread();
    assert_eq!(counts.direct_messages, 1);
    assert_eq!(counts.mentions, 0);
    assert_eq!(counts.total, 1);
}

#[tokio::test]
async fn inbox_unread_is_zero_signed_out() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 2, "mentionCount": 2 })];
    *rig.backend.notification_count.lock().unwrap() = 5;
    assert_eq!(rig.core.inbox_unread(), InboxUnread::default());
    assert_eq!(rig.core.badge_count(), 0);
}

#[tokio::test]
async fn inbox_unread_without_the_unread_counts_has_no_dm_entries() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 2, "mentionCount": 2 })];
    *rig.backend.unread_error.lock().unwrap() = Some(api_error(
        503,
        semaphore_wire::enums::ErrorCode::Unknown("UNAVAILABLE".into()),
        "down",
    ));
    *rig.backend.notification_count.lock().unwrap() = 5;
    let rig = rig.signed_in().await;
    let counts = rig.core.inbox_unread();
    assert_eq!(counts.direct_messages, 0);
    assert_eq!(counts.mentions, 5);
    assert_eq!(counts.total, 5);
}

#[tokio::test]
async fn notifications_read_invalidates_the_queries_and_withdraws_all_only_for_all() {
    let rig = Rig::new();
    *rig.backend.notification_count.lock().unwrap() = 2;
    rig.backend
        .w2
        .answer("notifications", json!({ "notifications": [] }));
    let mut rig = rig.signed_in().await;
    rig.core.notifications();
    rig.settle().await;
    rig.core.ingest(event(
        "newNotification",
        json!({
            "notificationId": "n1", "type": "USER_MENTION", "read": false, "authorId": "a",
            "createdAt": "2026-09-22T18:00:00.000Z", "author": null, "message": null,
            "messageId": null, "channelId": "c", "communityId": "x", "channelName": "general",
            "directMessageGroupId": null,
        }),
    ));
    rig.events.take();
    let notification_requests = rig.backend.notification_requests.load(Ordering::SeqCst);
    let unread_requests = rig.backend.unread_requests.load(Ordering::SeqCst);
    let list_requests = rig.backend.w2.count("notifications");

    rig.core.ingest(event(
        "notificationsRead",
        json!({ "scope": "channel", "channelId": "c" }),
    ));
    let events = rig.events.take();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, CoreEvent::WithdrawNotifications { .. })),
        "a channel's read leaves other pop-ups up"
    );
    rig.settle().await;
    assert!(rig.backend.notification_requests.load(Ordering::SeqCst) > notification_requests);
    assert!(rig.backend.unread_requests.load(Ordering::SeqCst) > unread_requests);
    assert!(rig.backend.w2.count("notifications") > list_requests);

    rig.events.take();
    rig.core
        .ingest(event("notificationsRead", json!({ "scope": "all" })));
    let events = rig.events.take();
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::WithdrawNotifications { tag, .. } if tag == "channel:c"
    )));
}

#[tokio::test]
async fn a_dismissed_event_removes_the_row_and_refreshes_both_counts() {
    let rig = Rig::new();
    *rig.backend.notification_count.lock().unwrap() = 2;
    rig.backend.w2.answer(
        "notifications",
        json!({
            "notifications": [
                notification_row("n-1", false),
                notification_row("n-2", false),
            ],
        }),
    );
    let mut rig = rig.signed_in().await;
    rig.core.notifications();
    rig.settle().await;
    assert_eq!(rig.core.notifications().rows.len(), 2);
    let notification_requests = rig.backend.notification_requests.load(Ordering::SeqCst);
    let unread_requests = rig.backend.unread_requests.load(Ordering::SeqCst);

    rig.core.ingest(event(
        "notificationDismissed",
        json!({ "notificationId": "n-1" }),
    ));
    let events = rig.events.take();
    assert!(view_changed(&events, ViewKey::Notifications));
    let ids: Vec<String> = rig
        .core
        .notifications()
        .rows
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, ["n-2"]);
    rig.settle().await;
    assert!(rig.backend.notification_requests.load(Ordering::SeqCst) > notification_requests);
    assert!(rig.backend.unread_requests.load(Ordering::SeqCst) > unread_requests);
}

#[tokio::test]
async fn inbox_mentions_count_text_channels_once_and_no_dms() {
    let mut rig = Rig::new().signed_in().await;
    *rig.backend.unread.lock().unwrap() = vec![
        json!({ "directMessageGroupId": "a", "unreadCount": 2, "mentionCount": 1 }),
        json!({ "channelId": "c", "communityId": "x", "channelType": "TEXT", "unreadCount": 5, "mentionCount": 2 }),
        json!({ "channelId": "d", "communityId": "y", "unreadCount": 1, "mentionCount": 1 }),
        json!({ "channelId": "v", "communityId": "y", "channelType": "VOICE", "unreadCount": 1, "mentionCount": 4 }),
    ];
    // Sign-in read unread before this test scripted it: a resync reads it again.
    rig.core.inbox_mentions();
    rig.settle().await;
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    rig.core.inbox_mentions();
    rig.settle().await;
    // The text channel's 2 and the untyped one's 1; not the DM's, not the voice channel's.
    assert_eq!(rig.core.inbox_mentions(), 3);
    assert_eq!(rig.core.rail_counts().dm_unread, 2);
}

fn dm_notification(id: &str) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "newNotification",
        json!({
            "notificationId": id, "type": "DIRECT_MESSAGE", "read": false, "authorId": "a",
            "createdAt": "2026-09-22T18:00:00.000Z", "author": null, "message": null,
            "messageId": null, "channelId": null, "communityId": null, "channelName": null,
            "directMessageGroupId": "a",
        }),
    )
}

fn receipt(context: &str, id: &str, message: &str) -> semaphore_core::realtime::RealtimeEvent {
    let mut payload = json!({
        "lastReadMessageId": message, "lastReadAt": "2026-09-22T18:00:05.000Z",
    });
    payload[context] = json!(id);
    event("readReceiptUpdated", payload)
}

/// A DM's message read while its count is being fetched again isn't a mention meanwhile.
#[tokio::test]
async fn a_read_dm_notification_never_shows_as_a_mention() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 0, "mentionCount": 0 })];
    *rig.backend.notification_count.lock().unwrap() = 1;
    let rig = rig.signed_in().await;
    assert_eq!(rig.core.inbox_unread().mentions, 1, "a channel's mention");

    rig.core.ingest(dm_notification("n1"));
    assert_eq!(rig.core.inbox_unread().mentions, 1);
    rig.core
        .ingest(event("notificationRead", json!({ "notificationId": "n1" })));
    assert_eq!(rig.core.inbox_unread().mentions, 1, "before the refetch");
}

#[tokio::test]
async fn reading_a_dm_never_shows_its_messages_as_mentions() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 2, "mentionCount": 2 })];
    *rig.backend.notification_count.lock().unwrap() = 3;
    let rig = rig.signed_in().await;
    rig.core.ingest(dm_notification("n1"));
    assert_eq!(rig.core.inbox_unread().mentions, 1);

    rig.core.ingest(receipt("directMessageGroupId", "a", "m"));
    let counts = rig.core.inbox_unread();
    assert_eq!((counts.direct_messages, counts.mentions), (0, 1));
    // The read of one of them, told after the receipt, isn't taken off twice.
    rig.core
        .ingest(event("notificationRead", json!({ "notificationId": "n1" })));
    assert_eq!(rig.core.inbox_unread().mentions, 1);
}

/// The number is 0 as soon as the server agrees, not back to the old one until the refetch.
#[tokio::test]
async fn all_read_leaves_no_mentions_before_the_refetch() {
    let rig = Rig::new();
    *rig.backend.unread.lock().unwrap() =
        vec![json!({ "directMessageGroupId": "a", "unreadCount": 2, "mentionCount": 2 })];
    *rig.backend.notification_count.lock().unwrap() = 5;
    rig.backend
        .w2
        .answer("mark_all_read", json!({ "count": 5 }));
    let rig = rig.signed_in().await;
    rig.core.mark_all_notifications_read().await.unwrap();
    let counts = rig.core.inbox_unread();
    assert_eq!((counts.direct_messages, counts.mentions), (2, 0));

    let rig = Rig::new();
    *rig.backend.notification_count.lock().unwrap() = 5;
    let rig = rig.signed_in().await;
    rig.core
        .ingest(event("notificationsRead", json!({ "scope": "all" })));
    assert_eq!(rig.core.inbox_unread().mentions, 0, "on another device");
}

#[tokio::test]
async fn an_unknown_read_scope_takes_nothing_down() {
    let rig = Rig::new();
    *rig.backend.notification_count.lock().unwrap() = 5;
    let rig = rig.signed_in().await;
    rig.core.ingest(dm_notification("n1"));
    let before = rig.core.inbox_unread();
    rig.events.take();
    rig.core
        .ingest(event("notificationsRead", json!({ "scope": "thread" })));
    assert!(
        !rig.events
            .take()
            .iter()
            .any(|event| matches!(event, CoreEvent::WithdrawNotifications { .. }))
    );
    assert_eq!(rig.core.inbox_unread(), before);
}

fn withdrawn(events: &[CoreEvent]) -> Vec<(String, Option<semaphore_core::ReadMark>)> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::WithdrawNotifications { tag, read } => Some((tag.clone(), read.clone())),
            _ => None,
        })
        .collect()
}

/// Reading a channel on another device doesn't read its threads, so a pushed reply stays; once no
/// reply is unread, the withdrawal says how far the channel was read.
#[tokio::test]
async fn a_channels_receipt_leaves_an_unread_thread_reply_up() {
    for (read, expected) in [(false, 0), (true, 1)] {
        let rig = Rig::new();
        let mut reply = notification_row("n-1", read);
        reply["type"] = json!("THREAD_REPLY");
        reply["parentMessageId"] = json!("parent");
        rig.backend
            .w2
            .answer("notifications", json!({ "notifications": [reply] }));
        let mut rig = rig.signed_in().await;
        rig.core.notifications();
        rig.settle().await;
        rig.events.take();
        rig.core.ingest(receipt("channelId", "c", "m"));
        let taken = withdrawn(&rig.events.take());
        assert_eq!(taken.len(), expected, "read: {read}");
        if let Some((tag, mark)) = taken.first() {
            assert_eq!(tag, "channel:c");
            let mark = mark.as_ref().expect("how far it was read");
            assert_eq!(mark.message_id, "m");
            assert_eq!(mark.at_ms, 1_790_100_005_000);
        }
    }
}

/// A quote of a webhook's post has no author: it is named after the webhook, cleaned of bidi and
/// control characters. A person's quote is named as their rows are.
#[tokio::test]
async fn a_quote_is_named_after_the_webhook_it_came_through() {
    let mut hooked = rich_message("hooked");
    hooked["replyTo"]["authorId"] = Value::Null;
    hooked["replyTo"]["webhook"] = json!({ "id": "w1", "name": "\u{202E}Build\nbot" });
    let mut unnamed = rich_message("unnamed");
    unnamed["replyTo"]["webhook"] = json!({ "id": "w1", "name": "\u{202E}" });
    let rows = [hooked, unnamed, rich_message("person")]
        .into_iter()
        .map(|row| serde_json::from_value(row).unwrap())
        .collect();
    let mut rig = Rig::new().signed_in().await.open_channel(rows).await;
    rig.settle().await;

    let name = |rig: &Rig, id: &str| rig.row(id).reply_to.clone().unwrap().author_name;
    assert_eq!(name(&rig, "hooked"), "Buildbot");
    assert_eq!(name(&rig, "unnamed"), "ava");
    assert_eq!(name(&rig, "person"), "ava");

    let mark = |rig: &Rig, id: &str| rig.row(id).reply_to.clone().unwrap().author_mark;
    assert_eq!(mark(&rig, "hooked"), "(APP)");
    assert_eq!(mark(&rig, "person"), "");
}

//! The slow-mode wait as core tells it: after a delivered send, while one is in flight, and when
//! the server refuses one early.

mod common;

use common::*;
use semaphore_core::cache::keys;
use semaphore_core::model::MessageDraft;
use semaphore_core::realtime::RealtimeError;
use serde_json::{Value, json};

fn text_channel(id: &str, slowmode_seconds: u32) -> Value {
    json!({
        "id": id, "name": id, "communityId": "comm", "type": "TEXT", "position": 1,
        "slowmodeSeconds": slowmode_seconds, "preset": "PUBLIC", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

async fn rig(slowmode_seconds: u32) -> Rig {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(text_channel(CHANNEL, slowmode_seconds));
    rig.core.channels("comm".into());
    rig.core.invalidate(&keys::scoped(keys::CHANNELS, "comm"));
    rig.settle().await;
    assert_eq!(rig.core.channels("comm".into()).len(), 1);
    rig
}

async fn send(rig: &mut Rig) {
    let draft = MessageDraft {
        text: "hi".into(),
        ..MessageDraft::default()
    };
    rig.core.send_message(channel(), draft).await.unwrap();
}

fn wait(rig: &Rig) -> Option<String> {
    rig.core.slowmode_wait("comm", CHANNEL)
}

fn line(left: &str) -> Option<String> {
    Some(format!("Slow mode: you can send again in {left}"))
}

fn ack(rig: &Rig, answer: Value) {
    rig.realtime.ack(Ack::Now(Ok(vec![answer])));
}

#[tokio::test]
async fn a_send_holds_the_channel_while_in_flight_and_for_the_gap_after() {
    let mut rig = rig(30).await;
    assert_eq!(wait(&rig), None, "nothing sent yet");
    ack(&rig, json!({ "ok": true, "messageId": "real" }));
    send(&mut rig).await;
    assert_eq!(wait(&rig), line("30 s"), "in flight");
    rig.settle().await;
    rig.clock.advance(12_000);
    assert_eq!(wait(&rig), line("18 s"));
    rig.clock.advance(18_000);
    assert_eq!(wait(&rig), None);
}

#[tokio::test]
async fn a_refusal_waits_as_long_as_the_server_says() {
    let mut rig = rig(30).await;
    ack(
        &rig,
        json!({ "ok": false, "error": {
            "errorCode": "SLOWMODE", "message": "Slowmode", "retryable": true, "retryAfterMs": 7000,
        } }),
    );
    send(&mut rig).await;
    rig.settle().await;
    assert_eq!(wait(&rig), line("7 s"));
    rig.clock.advance(7_000);
    assert_eq!(wait(&rig), None);
}

#[tokio::test]
async fn another_failure_and_no_slow_mode_hold_nothing() {
    let mut slow = rig(30).await;
    slow.realtime.ack(Ack::Now(Err(RealtimeError::AckTimedOut)));
    send(&mut slow).await;
    slow.settle().await;
    assert_eq!(wait(&slow), None, "a send that didn't go");

    let mut free = rig(0).await;
    ack(&free, json!({ "ok": true, "messageId": "real" }));
    send(&mut free).await;
    assert_eq!(wait(&free), None);
    free.settle().await;
    assert_eq!(wait(&free), None);
}

#[tokio::test]
async fn an_echo_that_beats_the_ack_starts_the_wait_too() {
    let mut rig = rig(30).await;
    let release = rig.realtime.ack_later();
    let draft = MessageDraft {
        text: "hi".into(),
        ..MessageDraft::default()
    };
    let nonce = rig.core.send_message(channel(), draft).await.unwrap();
    let core = rig.core.clone();
    let driver = tokio::spawn(async move { core.run_until_idle().await });
    while rig.realtime.sent.lock().unwrap().is_empty() {
        tokio::task::yield_now().await;
    }
    rig.core.ingest(echo("real", &nonce, "hi"));
    assert_eq!(wait(&rig), line("30 s"), "delivered by its echo");
    release
        .send(Ok(vec![json!({ "ok": true, "messageId": "real" })]))
        .unwrap();
    driver.await.unwrap();
    rig.settle().await;
    assert_eq!(wait(&rig), line("30 s"));
}

/// Somewhere a while into the wait of a send made now: the fake clock starts at 00:16:40 on 1970's
/// first day.
const FIVE_SECONDS_IN: &str = "1970-01-01T00:16:45.000Z";

async fn send_nonce(rig: &mut Rig) -> String {
    let draft = MessageDraft {
        text: "hi".into(),
        ..MessageDraft::default()
    };
    let nonce = rig.core.send_message(channel(), draft).await.unwrap();
    rig.settle().await;
    nonce
}

fn refusal(left_ms: u64) -> Value {
    json!({ "ok": false, "error": {
        "errorCode": "SLOWMODE", "message": "Slowmode", "retryable": true,
        "retryAfterMs": left_ms,
    } })
}

async fn list_channel(rig: &mut Rig, slowmode_seconds: u32) {
    *rig.backend.channels.lock().unwrap() = vec![text_channel(CHANNEL, slowmode_seconds)];
    rig.core.channels("comm".into());
    rig.core.invalidate(&keys::scoped(keys::CHANNELS, "comm"));
    rig.settle().await;
}

#[tokio::test]
async fn somebody_else_signing_in_waits_for_nothing() {
    let mut rig = rig(30).await;
    ack(&rig, json!({ "ok": true, "messageId": "real" }));
    send_nonce(&mut rig).await;
    assert_eq!(wait(&rig), line("30 s"));
    rig.someone_else().await;
    list_channel(&mut rig, 30).await;
    assert_eq!(rig.core.channels("comm".into()).len(), 1);
    assert_eq!(wait(&rig), None);
}

#[tokio::test]
async fn a_retry_counts_from_the_attempt_that_went_unanswered() {
    let mut rig = rig(30).await;
    rig.realtime.ack(Ack::Now(Err(RealtimeError::AckTimedOut)));
    let nonce = send_nonce(&mut rig).await;
    rig.clock.advance(20_000);
    ack(&rig, json!({ "ok": true, "messageId": "real" }));
    rig.core.retry_send(nonce).await.unwrap();
    rig.settle().await;
    assert_eq!(wait(&rig), line("10 s"));
}

#[tokio::test]
async fn a_retry_of_a_refused_send_waits_from_now() {
    let mut rig = rig(30).await;
    ack(&rig, refusal(7_000));
    let nonce = send_nonce(&mut rig).await;
    rig.clock.advance(7_000);
    ack(&rig, json!({ "ok": true, "messageId": "real" }));
    rig.core.retry_send(nonce).await.unwrap();
    rig.settle().await;
    assert_eq!(wait(&rig), line("30 s"), "nothing was stored before");
}

/// A send that went unanswered, found 20 s later in a page saying it was sent at `sent_at`.
async fn found_later(sent_at: &str) -> Option<String> {
    let mut rig = rig(30).await;
    rig.realtime.ack(Ack::Now(Err(RealtimeError::AckTimedOut)));
    let nonce = send_nonce(&mut rig).await;
    rig.clock.advance(20_000);
    let mut found = message_json("real", ME, "hi");
    found["clientNonce"] = json!(nonce);
    found["sentAt"] = json!(sent_at);
    let mut page = vec![serde_json::from_value(found).unwrap()];
    page.extend(history("m", 1));
    rig.backend.set_messages(page);
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    assert!(rig.ids().contains(&"real".to_owned()), "{:?}", rig.ids());
    wait(&rig)
}

#[tokio::test]
async fn a_send_found_later_counts_from_when_it_was_sent() {
    assert_eq!(found_later(FIVE_SECONDS_IN).await, line("15 s"));
    // The server's clock ahead of the phone's: never more than the limit.
    assert_eq!(found_later("2026-09-22T10:00:00.000Z").await, line("30 s"));
    // Behind: never before the first attempt.
    assert_eq!(found_later("1970-01-01T00:00:00.000Z").await, line("10 s"));
}

#[tokio::test]
async fn a_lowered_limit_shortens_the_servers_wait() {
    let mut rig = rig(30).await;
    ack(&rig, refusal(25_000));
    send_nonce(&mut rig).await;
    assert_eq!(wait(&rig), line("25 s"));
    list_channel(&mut rig, 5).await;
    assert_eq!(wait(&rig), line("5 s"));
}

#[tokio::test]
async fn a_delivery_replaces_the_servers_wait() {
    let mut rig = rig(30).await;
    rig.realtime.ack(Ack::Now(Err(RealtimeError::AckTimedOut)));
    let nonce = send_nonce(&mut rig).await;
    ack(&rig, refusal(30_000));
    send_nonce(&mut rig).await;
    rig.clock.advance(5_000);
    assert_eq!(wait(&rig), line("25 s"));
    ack(&rig, json!({ "ok": true, "messageId": "real" }));
    rig.clock.advance(15_000);
    rig.core.retry_send(nonce).await.unwrap();
    rig.settle().await;
    assert_eq!(wait(&rig), line("10 s"));
}

#[tokio::test]
async fn a_reply_in_a_thread_without_its_parent_counts() {
    let mut rig = rig(30).await;
    let mut reply = message_json("r-1", "someone", "a reply");
    reply["parentMessageId"] = json!("elsewhere");
    rig.backend.thread_replies.lock().unwrap().insert(
        "elsewhere".into(),
        vec![serde_json::from_value(reply).unwrap()],
    );
    let thread = semaphore_core::model::Conversation::Thread {
        parent_message_id: "elsewhere".into(),
    };
    rig.core.open_conversation(thread.clone()).await.unwrap();
    rig.settle().await;
    ack(&rig, json!({ "ok": true, "messageId": "real" }));
    let draft = MessageDraft {
        text: "hi".into(),
        ..MessageDraft::default()
    };
    rig.core.send_message(thread, draft).await.unwrap();
    assert_eq!(wait(&rig), line("30 s"), "in flight");
    rig.settle().await;
    assert_eq!(wait(&rig), line("30 s"));
}

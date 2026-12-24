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

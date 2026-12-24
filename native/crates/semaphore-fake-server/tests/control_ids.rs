//! A control sent again with its `x-control-id` runs once and gives the same answer (#1621).

mod common;

use common::*;
use semaphore_fake_server::entity_uuid;
use serde_json::{Value, json};
use std::time::Duration;

async fn send(base: &str, name: &str, id: &str, body: Value) -> reqwest::Result<(u16, String)> {
    let response = http()
        .post(format!("{base}/__control/{name}"))
        .header("x-control-id", id)
        .timeout(WAIT)
        .json(&body)
        .send()
        .await?;
    Ok((response.status().as_u16(), response.text().await?))
}

#[tokio::test]
async fn a_repeated_control_runs_once_and_answers_the_same() {
    let server = start("showcase").await;
    let base = server.base_url();
    let session = json!({ "deviceName": "Tablet" });
    let first = send(&base, "add_session", "a", session.clone())
        .await
        .unwrap();
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!(
        send(&base, "add_session", "a", session.clone())
            .await
            .unwrap(),
        first
    );
    assert_ne!(
        send(&base, "add_session", "b", session).await.unwrap(),
        first
    );

    let refused = send(&base, "add_nothing", "c", json!({})).await.unwrap();
    assert_eq!(refused.0, 400, "{}", refused.1);
    assert_eq!(
        send(&base, "add_nothing", "c", json!({})).await.unwrap(),
        refused
    );
}

#[tokio::test]
async fn a_reset_keeps_the_answers() {
    let server = start("showcase").await;
    let base = server.base_url();
    let join = json!({ "dmGroupId": entity_uuid("dm-priya"), "userId": entity_uuid("u-priya") });
    let presence = format!("/api/dm-groups/{}/voice-presence", entity_uuid("dm-priya"));
    let in_call = async || get(&http(), &base, &presence).await.1["count"].clone();

    send(&base, "dm_call_join", "join", join.clone())
        .await
        .unwrap();
    assert_eq!(in_call().await, 1);
    send(&base, "reset", "reset", json!({})).await.unwrap();
    assert_eq!(in_call().await, 0);
    // The join's late repeat brings nobody back, and the reset's own doesn't reset again.
    send(&base, "dm_call_join", "join", join.clone())
        .await
        .unwrap();
    assert_eq!(in_call().await, 0);
    send(&base, "dm_call_join", "join again", join)
        .await
        .unwrap();
    send(&base, "reset", "reset", json!({})).await.unwrap();
    assert_eq!(in_call().await, 1);
}

#[tokio::test]
async fn a_repeated_idle_waits_for_the_same_quiet_moment() {
    let server = start("showcase").await;
    let base = server.base_url();
    let presence = format!("/api/dm-groups/{}/voice-presence", entity_uuid("dm-priya"));
    server.hold_responses(
        "DmVoicePresenceController_getDmPresence",
        Some(Duration::from_millis(800)),
    );
    let busy = tokio::spawn({
        let (base, presence) = (base.clone(), presence.clone());
        async move { get(&http(), &base, &presence).await }
    });
    let held = async {
        while server.held_responses() == 0 {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(WAIT, held)
        .await
        .expect("the presence read is held");
    let idle = send(&base, "idle", "idle", json!({}));
    assert!(
        tokio::time::timeout(Duration::from_millis(200), idle)
            .await
            .is_err()
    );
    assert_eq!(send(&base, "idle", "idle", json!({})).await.unwrap().0, 200);
    assert_eq!(
        server.held_responses(),
        0,
        "idle answered while a request ran"
    );
    busy.await.unwrap();
}

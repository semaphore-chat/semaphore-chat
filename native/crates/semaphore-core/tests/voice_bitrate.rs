//! A voice channel's bitrate: what a join hands the engine, a change during the call, and the
//! editor's PATCH.

mod common;

use common::*;
use serde_json::{Value, json};

const COMMUNITY: &str = "comm";
const VOICE: &str = "squad";

fn channel(kbps: Value) -> Value {
    json!({
        "id": VOICE, "name": "squad", "communityId": COMMUNITY, "type": "VOICE", "position": 1,
        "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z", "voiceBitrateKbps": kbps,
    })
}

async fn listed(kbps: Value) -> Rig {
    let rig = Rig::with_media();
    rig.backend.channels.lock().unwrap().push(channel(kbps));
    let mut rig = rig.signed_in().await;
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig
}

fn bitrates(rig: &Rig) -> Vec<String> {
    let calls = rig.media.calls.lock().unwrap();
    calls
        .iter()
        .filter(|call| call.starts_with("bitrate"))
        .cloned()
        .collect()
}

fn updated(rig: &Rig, kbps: Value) {
    // The list is read again after the event, and says the same.
    rig.backend.channels.lock().unwrap()[0] = channel(kbps.clone());
    rig.core.ingest(event(
        "channelUpdated",
        json!({ "communityId": COMMUNITY, "channel": channel(kbps) }),
    ));
}

#[tokio::test]
async fn a_join_starts_at_the_channels_rate_and_follows_a_change() {
    let mut rig = listed(json!(256)).await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(*rig.media.started_kbps.lock().unwrap(), Some(256));
    updated(&rig, json!(64));
    rig.settle().await;
    updated(&rig, json!(64));
    updated(&rig, Value::Null);
    rig.settle().await;
    assert_eq!(bitrates(&rig), ["bitrate Some(64)", "bitrate None"]);
}

#[tokio::test]
async fn a_channel_with_no_rate_or_from_an_older_server_starts_at_the_presets() {
    let mut rig = listed(Value::Null).await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(*rig.media.started_kbps.lock().unwrap(), None);
    assert!(bitrates(&rig).is_empty());
}

#[tokio::test]
async fn a_channel_that_cannot_be_read_does_not_fail_the_join() {
    let mut rig = Rig::with_media().signed_in().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(*rig.media.started_kbps.lock().unwrap(), None);
}

#[tokio::test]
async fn a_join_does_not_wait_for_a_slow_channel_and_takes_its_rate_later() {
    let mut rig = Rig::with_media().signed_in().await;
    // Made since the lists were read, so the join has to ask for it.
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(channel(json!(256)));
    let (_never, gate) = tokio::sync::oneshot::channel();
    *rig.backend.channel_gate.lock().unwrap() = Some(gate);
    let started = std::time::Instant::now();
    rig.core.join_voice(VOICE.into()).await.unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(*rig.media.started_kbps.lock().unwrap(), None);
    rig.settle().await;
    assert_eq!(bitrates(&rig), ["bitrate Some(256)"]);
}

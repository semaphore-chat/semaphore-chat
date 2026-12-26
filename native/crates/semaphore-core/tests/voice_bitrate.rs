//! A voice channel's bitrate: what a join hands the engine, a change during the call, and the
//! editor's PATCH.

mod common;

use common::*;
use semaphore_core::model::{ChannelDraft, ChannelKind};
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

#[tokio::test]
async fn a_change_heard_while_the_token_is_on_its_way_starts_the_call_at_it() {
    let mut rig = Rig::with_media().signed_in().await;
    // Its community's list was never read, so no cache takes the change: the join reads the
    // channel, and the read answers before the change.
    let unread = |kbps: Value| {
        let mut channel = channel(kbps);
        channel["communityId"] = json!("unread");
        channel
    };
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(unread(json!(256)));
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.token_gate.lock().unwrap() = Some(gate);
    let (joined, ()) = tokio::join!(rig.core.join_voice(VOICE.into()), async {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        rig.backend.channels.lock().unwrap()[0] = unread(json!(64));
        rig.core.ingest(event(
            "channelUpdated",
            json!({ "communityId": "unread", "channel": unread(json!(64)) }),
        ));
        release.send(()).unwrap();
    });
    joined.unwrap();
    assert_eq!(*rig.media.started_kbps.lock().unwrap(), Some(64));
    rig.settle().await;
    assert!(bitrates(&rig).is_empty());
}

#[tokio::test]
async fn a_late_read_does_not_undo_a_change_to_default() {
    let mut rig = Rig::with_media().signed_in().await;
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(channel(json!(256)));
    let (_never, gate) = tokio::sync::oneshot::channel();
    *rig.backend.channel_gate.lock().unwrap() = Some(gate);
    // The token is held until the join's read has its gate, so that the next one is set for the
    // read asked again for the running call: it answers after the change, with the old rate.
    let (token, token_gate) = tokio::sync::oneshot::channel();
    *rig.backend.token_gate.lock().unwrap() = Some(token_gate);
    let (release, gate) = tokio::sync::oneshot::channel();
    let (joined, ()) = tokio::join!(rig.core.join_voice(VOICE.into()), async {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        *rig.backend.channel_gate.lock().unwrap() = Some(gate);
        token.send(()).unwrap();
    });
    joined.unwrap();
    tokio::join!(rig.core.run_until_idle(), async {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        updated(&rig, Value::Null);
        release.send(()).unwrap();
    });
    rig.settle().await;
    assert!(rig.backend.channel_gate.lock().unwrap().is_none());
    assert!(bitrates(&rig).is_empty());
}

// ---- the channel editor's PATCH ----

/// A listed voice channel on a server at `api_level`, saved with `kbps`: what was sent.
async fn saved(api_level: u32, stored: Value, kbps: Option<u32>) -> Value {
    let rig = listed(stored.clone()).await;
    rig.backend.w3.answer(
        "public_settings",
        json!({
            "name": "Server", "apiLevel": api_level, "maxFileSizeBytes": 1024,
            "appBrowserLogin": false, "maxMessageLength": 4000, "passwordResetEnabled": false,
            "attachmentTypeCaps": {
                "imageBytes": 1000, "videoBytes": 1000, "audioBytes": 1000, "documentBytes": 1000,
            },
            "registrationMode": "OPEN", "desktopBrowserLogin": true, "gifSearchEnabled": false,
        }),
    );
    rig.core.check_server("http://server".into()).await.unwrap();
    rig.backend.w4.answer(
        "update_channel",
        channel(kbps.map_or(Value::Null, Into::into)),
    );
    rig.core
        .update_channel(
            VOICE.into(),
            ChannelDraft {
                name: "squad".into(),
                kind: ChannelKind::Voice,
                is_private: false,
                slowmode_seconds: 0,
                voice_bitrate_kbps: kbps,
            },
        )
        .await
        .unwrap();
    let calls = rig.backend.w4.calls();
    let call = calls
        .iter()
        .find(|call| call.starts_with("update_channel"))
        .expect("a PATCH");
    serde_json::from_str(call.splitn(3, ' ').nth(2).unwrap()).unwrap()
}

#[tokio::test]
async fn the_editor_sends_a_new_rate() {
    let sent = saved(3, Value::Null, Some(64)).await;
    assert_eq!(sent, json!({ "voiceBitrateKbps": 64 }));
}

#[tokio::test]
async fn the_editor_clears_the_rate_with_a_null() {
    let sent = saved(3, json!(64), None).await;
    assert_eq!(sent, json!({ "voiceBitrateKbps": null }));
}

#[tokio::test]
async fn the_editor_leaves_an_unchanged_rate_out() {
    assert_eq!(saved(3, json!(64), Some(64)).await, json!({}));
    assert_eq!(saved(3, Value::Null, None).await, json!({}));
}

#[tokio::test]
async fn the_editor_sends_no_rate_to_an_older_server() {
    assert_eq!(saved(2, Value::Null, Some(64)).await, json!({}));
}

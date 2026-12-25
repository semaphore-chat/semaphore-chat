//! Channel mentions: the server stores only a channel's id, so core resolves its name from the
//! channels the reader can see, or hides it as `#private-channel`.

mod common;

use common::*;
use semaphore_core::cache::keys;
use semaphore_core::model::{SearchScope, SegKind, ViewKey};
use semaphore_core::platform::CoreEvent;
use semaphore_wire::types::MessageDto;
use serde_json::{Value, json};

const COMMUNITY: &str = "comm";
const GENERAL: &str = "c-general";
const HIDDEN: &str = "c-secret";
const DM: &str = "dm-1";

fn channel_json(id: &str, name: &str) -> Value {
    json!({
        "id": id, "name": name, "communityId": COMMUNITY, "type": "TEXT",
        "position": 0, "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

fn mentions_spans() -> Value {
    json!([
        { "type": "PLAINTEXT", "text": "see " },
        { "type": "CHANNEL_MENTION", "channelId": GENERAL, "text": "#leaked-name" },
        { "type": "PLAINTEXT", "text": " and " },
        { "type": "CHANNEL_MENTION", "channelId": HIDDEN, "text": "#secret-name" },
    ])
}

fn with_spans(id: &str, spans: Value) -> MessageDto {
    let mut value = message_json(id, "ava", "");
    value["spans"] = spans;
    serde_json::from_value(value).unwrap()
}

fn set_channels(rig: &Rig, general: Option<&str>) {
    let mut channels = vec![channel_json(CHANNEL, "chat")];
    if let Some(name) = general {
        channels.push(channel_json(GENERAL, name));
    }
    *rig.backend.channels.lock().unwrap() = channels;
}

async fn channels_rig() -> Rig {
    let rig = Rig::new();
    set_channels(&rig, Some("general"));
    rig.signed_in().await
}

fn rename(to: &str) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "channelUpdated",
        json!({ "communityId": COMMUNITY, "channel": channel_json(GENERAL, to) }),
    )
}

fn viewed(events: &[CoreEvent], wanted: &ViewKey) -> bool {
    events
        .iter()
        .any(|event| matches!(event, CoreEvent::ViewChanged { view } if view == wanted))
}

fn changed(events: &[CoreEvent]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, CoreEvent::MessagesChanged { .. }))
}

#[tokio::test]
async fn visible_hidden_renamed_and_removed_channel_mentions() {
    let mut rig = channels_rig()
        .await
        .open_channel(vec![with_spans("m-1", mentions_spans())])
        .await;
    let row = rig.row("m-1");
    assert_eq!(row.display, "see #general and #private-channel");
    assert_eq!(
        row.segs[1].kind,
        SegKind::ChannelMention {
            channel_id: GENERAL.into(),
            community_id: Some(COMMUNITY.into()),
        }
    );
    assert_eq!(
        row.segs[3].kind,
        SegKind::ChannelMention {
            channel_id: HIDDEN.into(),
            community_id: None,
        }
    );

    set_channels(&rig, Some("renamed"));
    rig.core.ingest(rename("renamed"));
    let events = rig.settle().await;
    assert!(changed(&events), "{events:?}");
    assert_eq!(rig.row("m-1").display, "see #renamed and #private-channel");

    set_channels(&rig, None);
    rig.core.ingest(event(
        "channelDeleted",
        json!({ "communityId": COMMUNITY, "channelId": GENERAL }),
    ));
    let events = rig.settle().await;
    assert!(changed(&events), "{events:?}");
    assert_eq!(
        rig.row("m-1").display,
        "see #private-channel and #private-channel"
    );
    assert_eq!(
        rig.row("m-1").segs[1].kind,
        SegKind::ChannelMention {
            channel_id: GENERAL.into(),
            community_id: None,
        }
    );
}

#[tokio::test]
async fn a_channel_list_arriving_after_the_messages_resolves_them() {
    let rig = Rig::new();
    let mut rig = rig
        .signed_in()
        .await
        .open_channel(vec![with_spans("m-1", mentions_spans())])
        .await;
    assert_eq!(
        rig.row("m-1").display,
        "see #private-channel and #private-channel"
    );
    assert_eq!(
        rig.row("m-1").segs[1].kind,
        SegKind::ChannelMention {
            channel_id: GENERAL.into(),
            community_id: None,
        }
    );

    *rig.backend.channels.lock().unwrap() = vec![channel_json(GENERAL, "general")];
    rig.core
        .invalidate(&keys::scoped(keys::CHANNELS, COMMUNITY));
    let events = rig.settle().await;
    assert!(changed(&events), "{events:?}");
    assert_eq!(rig.row("m-1").display, "see #general and #private-channel");
    assert_eq!(
        rig.row("m-1").segs[1].kind,
        SegKind::ChannelMention {
            channel_id: GENERAL.into(),
            community_id: Some(COMMUNITY.into()),
        }
    );
}

#[tokio::test]
async fn dropping_a_community_hides_its_channel_mentions() {
    let mut rig = channels_rig()
        .await
        .open_channel(vec![with_spans("m-1", mentions_spans())])
        .await;
    assert_eq!(rig.row("m-1").display, "see #general and #private-channel");

    rig.backend.channels.lock().unwrap().clear();
    *rig.backend.communities_error.lock().unwrap() = Some(api_error(
        404,
        semaphore_wire::enums::ErrorCode::Unknown("NOT_FOUND".into()),
        "gone",
    ));
    rig.core.ingest(event(
        "communityDeleted",
        json!({ "communityId": COMMUNITY }),
    ));
    let events = rig.settle().await;
    assert!(changed(&events), "{events:?}");
    assert_eq!(
        rig.row("m-1").display,
        "see #private-channel and #private-channel"
    );
}

#[tokio::test]
async fn reply_quotes_resolve_channel_spans_and_follow_renames() {
    let mut message = message_json("m-1", "ava", "yes");
    message["replyTo"] = json!({
        "id": "parent", "authorId": "ava", "sentAt": "2026-09-22T17:00:00.000Z", "deletedAt": null,
        "spans": mentions_spans(),
    });
    let mut rig = channels_rig()
        .await
        .open_channel(vec![serde_json::from_value(message).unwrap()])
        .await;
    assert_eq!(
        rig.row("m-1").reply_to.as_ref().unwrap().text,
        "see #general and #private-channel"
    );

    set_channels(&rig, Some("renamed"));
    rig.core.ingest(rename("renamed"));
    let events = rig.settle().await;
    assert!(changed(&events), "{events:?}");
    assert_eq!(
        rig.row("m-1").reply_to.as_ref().unwrap().text,
        "see #renamed and #private-channel"
    );
}

#[tokio::test]
async fn pins_resolve_channel_mentions_and_follow_renames() {
    let pinned = with_spans("m-1", mentions_spans());
    let mut rig = channels_rig()
        .await
        .open_channel(vec![pinned.clone()])
        .await;
    rig.backend.set_pins(&[pinned]);
    rig.core.pinned_messages(CHANNEL.into());
    rig.settle().await;
    assert_eq!(
        rig.core.pinned_messages(CHANNEL.into()).rows[0].row.display,
        "see #general and #private-channel"
    );

    set_channels(&rig, Some("renamed"));
    rig.core.ingest(rename("renamed"));
    let events = rig.settle().await;
    assert!(
        viewed(
            &events,
            &ViewKey::Pins {
                channel_id: CHANNEL.into()
            }
        ),
        "{events:?}"
    );
    assert_eq!(
        rig.core.pinned_messages(CHANNEL.into()).rows[0].row.display,
        "see #renamed and #private-channel"
    );
}

#[tokio::test]
async fn search_hits_resolve_channel_mentions_and_announce_a_channel_change() {
    let mut result = message_json("m-search", "ava", "");
    result["spans"] = mentions_spans();
    let mut rig = channels_rig().await;
    *rig.backend.reading.search_results.lock().unwrap() = vec![result];
    let scope = SearchScope::Channel { id: CHANNEL.into() };

    let hits = rig
        .core
        .search_messages(scope.clone(), "needle".into(), None)
        .await
        .unwrap();
    assert_eq!(hits[0].row.display, "see #general and #private-channel");

    rig.core.search_results(scope.clone(), "needle".into());
    rig.settle().await;
    assert_eq!(
        rig.core.search_results(scope.clone(), "needle".into()).hits[0]
            .row
            .display,
        "see #general and #private-channel"
    );

    set_channels(&rig, Some("renamed"));
    rig.core.ingest(rename("renamed"));
    let events = rig.settle().await;
    assert!(
        events.iter().any(|event| matches!(
            event,
            CoreEvent::ViewChanged {
                view: ViewKey::Search { query, .. }
            } if query == "needle"
        )),
        "{events:?}"
    );
}

fn settings_json() -> Value {
    json!({
        "id": "s", "userId": ME, "desktopEnabled": true, "playSound": true, "soundType": "default",
        "doNotDisturb": false, "dndStartTime": null, "dndEndTime": null, "dndTimezone": null,
        "defaultChannelLevel": "mentions", "dmNotifications": true, "friendRequestNotifications": true,
        "createdAt": "2026-09-20T10:00:00.000Z", "updatedAt": "2026-09-20T10:00:00.000Z",
    })
}

fn notification_json(spans: Value) -> Value {
    json!({
        "id": "n-1", "userId": ME, "type": "USER_MENTION", "messageId": "msg-1",
        "channelId": CHANNEL, "directMessageGroupId": null, "communityId": COMMUNITY,
        "channelName": "chat", "authorId": "alice", "parentMessageId": null,
        "read": false, "dismissed": false, "createdAt": "2026-09-22T18:00:00.000Z",
        "author": { "id": "alice", "username": "alice", "displayName": "Alice", "avatarUrl": null },
        "message": { "id": "msg-1", "spans": spans, "channelId": CHANNEL, "directMessageGroupId": null },
    })
}

fn dm_group_json(spans: Value) -> Value {
    let member = |id: &str| {
        json!({
            "id": format!("m-{id}"), "userId": id, "joinedAt": "2026-09-22T18:00:00.000Z",
            "user": { "id": id, "username": id, "displayName": null, "avatarUrl": null },
        })
    };
    json!({
        "id": DM, "name": null, "isGroup": false, "createdAt": "2026-09-20T10:00:00.000Z",
        "members": [member(ME), member("alice")],
        "lastMessage": {
            "id": "last-dm", "authorId": "alice", "sentAt": "2026-09-22T17:00:00.000Z",
            "spans": spans,
        },
    })
}

#[tokio::test]
async fn notifications_and_dm_previews_resolve_channel_mentions_and_follow_renames() {
    let rig = Rig::new();
    *rig.backend.channels.lock().unwrap() = vec![
        channel_json(CHANNEL, "chat"),
        channel_json(GENERAL, "general"),
    ];
    rig.backend.w2.answer("settings", settings_json());
    rig.backend.w2.answer(
        "notifications",
        json!({ "notifications": [notification_json(mentions_spans())] }),
    );
    rig.backend
        .w2
        .answer("dms", json!([dm_group_json(mentions_spans())]));
    let mut rig = rig.signed_in().await;
    rig.core.notifications();
    rig.core.dm_list();
    rig.settle().await;
    assert_eq!(
        rig.core.notifications().rows[0].preview,
        "see #general and #private-channel"
    );
    assert_eq!(
        rig.core.dm(DM.into()).unwrap().last_message.unwrap().text,
        "see #general and #private-channel"
    );

    rig.core.ingest(event(
        "newNotification",
        json!({
            "notificationId": "n-2", "type": "USER_MENTION", "messageId": "msg-2",
            "channelId": CHANNEL, "communityId": COMMUNITY, "channelName": "chat",
            "directMessageGroupId": null, "authorId": "alice",
            "author": { "id": "alice", "username": "alice", "displayName": "Alice", "avatarUrl": null },
            "message": { "id": "msg-2", "spans": mentions_spans(), "channelId": CHANNEL, "directMessageGroupId": null },
            "createdAt": "2026-09-22T18:00:00.000Z", "read": false,
        }),
    ));
    let raised = rig.events.take();
    let body = raised
        .iter()
        .find_map(|event| match event {
            CoreEvent::Notify { notification } => Some(notification.body.clone()),
            _ => None,
        })
        .expect("raised");
    assert_eq!(body, "see #general and #private-channel");

    set_channels(&rig, Some("renamed"));
    rig.core.ingest(rename("renamed"));
    let events = rig.settle().await;
    assert!(viewed(&events, &ViewKey::Notifications), "{events:?}");
    assert!(viewed(&events, &ViewKey::DirectMessages), "{events:?}");
    assert_eq!(
        rig.core.notifications().rows[0].preview,
        "see #renamed and #private-channel"
    );
    assert_eq!(
        rig.core.dm(DM.into()).unwrap().last_message.unwrap().text,
        "see #renamed and #private-channel"
    );
}

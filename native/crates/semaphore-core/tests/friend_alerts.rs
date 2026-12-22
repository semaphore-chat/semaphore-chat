//! Incoming friend request alerts (#1251): who gets one, once, when it is taken down, and the
//! count in the badge.

mod common;

use common::*;
use semaphore_core::CoreEvent;
use semaphore_core::model::{FriendRequestAlert, NotificationSettingsPatch, ViewKey};
use semaphore_core::realtime::RealtimeEvent;
use serde_json::{Value, json};

const ADA: &str = "00000000-0000-4000-8000-0000000000ad";
const REQUEST: &str = "00000000-0000-4000-8000-0000000000f1";
const TAG: &str = "friend-request:00000000-0000-4000-8000-0000000000f1";

fn settings(overrides: Value) -> Value {
    let mut settings = json!({
        "id": "s", "userId": ME, "desktopEnabled": true, "playSound": true, "soundType": "default",
        "doNotDisturb": false, "dndStartTime": null, "dndEndTime": null, "dndTimezone": null,
        "defaultChannelLevel": "mentions", "dmNotifications": true,
        "friendRequestNotifications": true,
        "createdAt": "2026-09-20T10:00:00.000Z", "updatedAt": "2026-09-20T10:00:00.000Z",
    });
    for (key, value) in overrides.as_object().cloned().unwrap_or_default() {
        settings[key] = value;
    }
    settings
}

fn requests(ids: &[&str]) -> Value {
    let user = |id: &str| json!({ "id": id, "username": "u", "role": "USER", "displayName": null });
    let received: Vec<Value> = ids
        .iter()
        .map(|id| {
            json!({
                "id": id, "userAId": ADA, "userBId": ME, "status": "PENDING",
                "createdAt": "2026-09-22T18:00:00.000Z", "userA": user(ADA), "userB": user(ME),
            })
        })
        .collect();
    json!({ "sent": [], "received": received })
}

fn notify_named(id: &str, username: &str, display: Value) -> RealtimeEvent {
    event(
        "friendRequestNotify",
        json!({
            "friendshipId": id, "sentAt": "2026-09-22T18:00:00.000Z",
            "sender": { "id": ADA, "username": username, "displayName": display, "avatarUrl": null },
        }),
    )
}

fn notify() -> RealtimeEvent {
    notify_named(REQUEST, "ada", json!("Ada"))
}

fn ended(name: &str) -> RealtimeEvent {
    event(
        name,
        json!({ "friendshipId": REQUEST, "userAId": ADA, "userBId": ME }),
    )
}

fn scripted(settings_answer: Value) -> Rig {
    let rig = Rig::new();
    rig.backend.w2.answer("settings", settings_answer);
    rig.backend.w2.answer("friends", json!([]));
    rig.backend.w2.answer("blocked", json!([]));
    rig.backend.w2.answer("requests", requests(&[REQUEST]));
    rig
}

/// Signed in, with the window in the background.
async fn rig_with(settings_answer: Value) -> Rig {
    let rig = scripted(settings_answer).signed_in().await;
    rig.core.set_focused(false);
    rig.core.run_until_idle().await;
    rig.events.take();
    rig
}

async fn rig() -> Rig {
    rig_with(settings(json!({}))).await
}

async fn take(rig: &Rig, event: RealtimeEvent) -> Vec<CoreEvent> {
    rig.core.ingest(event);
    rig.core.run_until_idle().await;
    rig.events.take()
}

fn alerts(events: &[CoreEvent]) -> Vec<FriendRequestAlert> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::FriendRequestNotify { request } => Some(request.clone()),
            _ => None,
        })
        .collect()
}

fn withdrawn(events: &[CoreEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::WithdrawNotifications { tag, .. } => Some(tag.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn one_silent_alert_per_request_with_the_name_and_nothing_else() {
    let rig = rig().await;
    let events = take(
        &rig,
        notify_named(REQUEST, "ada", json!("\u{202E}Ada\u{2069}")),
    )
    .await;
    let alert = alerts(&events).pop().expect("an alert");
    assert_eq!(alert.tag, TAG);
    assert_eq!(alert.title, "Ada");
    assert_eq!(alert.body, "Sent you a friend request");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::NotificationSound { .. }))
    );
    assert!(alerts(&take(&rig, notify()).await).is_empty(), "once");

    let other = "00000000-0000-4000-8000-0000000000f2";
    let events = take(&rig, notify_named(other, "ada", Value::Null)).await;
    assert_eq!(alerts(&events)[0].title, "ada", "the username without one");
}

#[tokio::test]
async fn no_alert_in_do_not_disturb_switched_off_or_focused() {
    for off in [
        json!({ "doNotDisturb": true }),
        json!({ "friendRequestNotifications": false }),
        json!({ "desktopEnabled": false }),
    ] {
        let rig = rig_with(settings(off.clone())).await;
        assert!(alerts(&take(&rig, notify()).await).is_empty(), "{off}");
    }
    let rig = rig().await;
    rig.core.set_focused(true);
    assert!(alerts(&take(&rig, notify()).await).is_empty(), "focused");
}

#[tokio::test]
async fn a_server_without_the_setting_still_alerts_and_offers_no_switch() {
    let mut old = settings(json!({}));
    old.as_object_mut()
        .unwrap()
        .remove("friendRequestNotifications");
    let rig = rig_with(old).await;
    assert_eq!(
        rig.core.notification_settings().settings.friend_requests,
        None
    );
    assert_eq!(alerts(&take(&rig, notify()).await).len(), 1);
}

#[tokio::test]
async fn the_switch_is_saved_under_the_servers_name() {
    let rig = rig().await;
    rig.backend.w2.answer(
        "update_settings",
        settings(json!({ "friendRequestNotifications": false })),
    );
    rig.core
        .update_notification_settings(NotificationSettingsPatch {
            friend_requests: Some(false),
            ..Default::default()
        })
        .await
        .unwrap();
    let call = rig
        .backend
        .w2
        .calls()
        .into_iter()
        .find(|call| call.starts_with("update_settings"))
        .unwrap();
    assert!(
        call.contains("\"friendRequestNotifications\":false"),
        "{call}"
    );
    assert_eq!(
        rig.core.notification_settings().settings.friend_requests,
        Some(false)
    );
}

/// The alert arrives before sign-in's read of the settings has run.
async fn arriving_before_the_settings(settings_answer: Value) -> (Rig, Vec<CoreEvent>) {
    let rig = scripted(settings_answer);
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.core.set_focused(false);
    rig.core.ingest(connected());
    rig.core.ingest(notify());
    assert!(alerts(&rig.events.take()).is_empty(), "not before them");
    rig.core.run_until_idle().await;
    let events = rig.events.take();
    (rig, events)
}

#[tokio::test]
async fn an_alert_waits_for_the_settings() {
    let (_, events) = arriving_before_the_settings(settings(json!({}))).await;
    assert_eq!(alerts(&events).len(), 1);
    let (_, events) = arriving_before_the_settings(settings(json!({ "doNotDisturb": true }))).await;
    assert!(alerts(&events).is_empty(), "their Do Not Disturb holds");
}

#[tokio::test]
async fn every_way_a_request_ends_takes_the_alert_down_and_a_late_alert_is_dropped() {
    for name in [
        "friendRequestAccepted",
        "friendRequestDeclined",
        "friendRequestCancelled",
    ] {
        let rig = rig().await;
        take(&rig, notify()).await;
        assert_eq!(withdrawn(&take(&rig, ended(name)).await), [TAG], "{name}");

        let fresh = rig_with(settings(json!({}))).await;
        // Also one this process never raised: a push may have.
        assert_eq!(withdrawn(&take(&fresh, ended(name)).await), [TAG]);
        assert!(alerts(&take(&fresh, notify()).await).is_empty(), "late");
    }
}

#[tokio::test]
async fn answering_here_takes_the_alert_down_without_an_echo() {
    let rig = rig().await;
    take(&rig, notify()).await;
    rig.backend.w2.answer(
        "accept",
        json!({ "id": REQUEST, "userAId": ADA, "userBId": ME, "status": "ACCEPTED",
            "createdAt": "2026-09-22T18:00:00.000Z" }),
    );
    rig.core
        .accept_friend_request(REQUEST.into())
        .await
        .unwrap();
    assert_eq!(withdrawn(&rig.events.take()), [TAG]);
}

#[tokio::test]
async fn a_reconnect_alerts_nothing_and_takes_down_what_ended_meanwhile() {
    let rig = rig().await;
    assert_eq!(rig.core.inbox_unread().friend_requests, 0, "not read yet");
    rig.core.run_until_idle().await;
    take(&rig, notify()).await;
    rig.backend.w2.answer("requests", requests(&[]));
    rig.core.ingest(dropped());
    let events = take(&rig, connected()).await;
    assert!(alerts(&events).is_empty());
    assert_eq!(withdrawn(&events), [TAG]);
    assert_eq!(rig.core.badge_count(), 0);
}

#[tokio::test]
async fn a_reconnect_keeps_the_alert_of_a_request_still_waiting() {
    let rig = rig().await;
    take(&rig, notify()).await;
    rig.core.ingest(dropped());
    let events = take(&rig, connected()).await;
    assert!(alerts(&events).is_empty());
    assert!(withdrawn(&events).is_empty());
}

#[tokio::test]
async fn signing_in_alerts_nothing_for_requests_already_waiting() {
    let rig = scripted(settings(json!({}))).signed_in().await;
    rig.core.set_focused(false);
    rig.core.inbox_unread();
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.inbox_unread().friend_requests, 1);
    assert!(alerts(&rig.events.take()).is_empty());
}

#[tokio::test]
async fn signing_out_takes_the_accounts_alerts_down_and_empties_the_badge() {
    let rig = rig().await;
    rig.core.badge_count();
    rig.core.run_until_idle().await;
    take(&rig, notify()).await;
    assert_eq!(rig.core.badge_count(), 1);
    rig.core.sign_out().await.unwrap();
    rig.core.run_until_idle().await;
    assert_eq!(withdrawn(&rig.events.take()), [TAG]);
    assert_eq!(rig.core.badge_count(), 0);
}

#[tokio::test]
async fn the_badge_counts_incoming_requests_and_says_when_it_changes() {
    let rig = rig_with(settings(json!({ "doNotDisturb": true }))).await;
    assert_eq!(rig.core.badge_count(), 0);
    rig.core.run_until_idle().await;
    let unread = rig.core.inbox_unread();
    assert_eq!((unread.friend_requests, unread.total), (1, 1));
    rig.events.take();

    rig.backend.w2.answer("requests", requests(&[]));
    let events = take(&rig, ended("friendRequestCancelled")).await;
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::ViewChanged {
            view: ViewKey::Badge
        }
    )));
    assert_eq!(rig.core.badge_count(), 0);
}

#[tokio::test]
async fn a_list_read_before_the_request_does_not_take_its_alert_down() {
    let rig = rig().await;
    rig.backend.w2.answer("requests", requests(&[]));
    let release = rig.backend.w2.hold("requests");
    rig.core.friends();
    rig.core.ingest(notify());
    // The held read was asked before the request; the one after it holds it.
    let core = rig.core.clone();
    let reading = tokio::spawn(async move { core.run_until_idle().await });
    tokio::task::yield_now().await;
    rig.backend.w2.answer("requests", requests(&[REQUEST]));
    release.send(()).unwrap();
    reading.await.unwrap();
    let events = rig.events.take();
    assert_eq!(alerts(&events).len(), 1);
    assert!(withdrawn(&events).is_empty());
}

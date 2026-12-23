//! Push notifications (D8): the VAPID key, subscribe and unsubscribe, as
//! `backend/src/push-notifications/push-notifications.controller.ts`, plus a test control that
//! builds a real Web Push message for a stored subscription. `POST /api/push/test` encrypts the
//! backend's test payload to each of the user's subscriptions the same way.

use super::{invalid, json_response, typed};
use crate::push::{self, Message, Subscription};
use crate::{Inner, lock};
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::{delete, get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use semaphore_wire::types::{PushDeclineDmCallDto, SubscribePushDto, UnsubscribePushDto};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route("/api/push/vapid-public-key", get(vapid_key))
        .route("/api/push/subscribe", post(subscribe))
        .route("/api/push/unsubscribe", delete(unsubscribe))
        .route("/api/push/test", post(send_test))
        .route("/api/voice-presence/push/decline", post(push_decline))
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("GET", "/api/push/vapid-public-key") => "PushNotificationsController_getVapidPublicKey",
        ("POST", "/api/push/subscribe") => "PushNotificationsController_subscribe",
        ("DELETE", "/api/push/unsubscribe") => "PushNotificationsController_unsubscribe",
        ("POST", "/api/push/test") => "PushNotificationsController_sendTestPushToSelf",
        ("POST", "/api/voice-presence/push/decline") => "VoicePresencePushController_declineDmCall",
        _ => return None,
    })
}

/// `VapidPublicKeyResponseDto`. The fake always has push configured, so `enabled` is true.
async fn vapid_key(State(inner): State<Arc<Inner>>) -> Response {
    let push = lock(&inner.push);
    json_response(
        StatusCode::OK,
        json!({ "publicKey": push.vapid_public_key, "enabled": true }),
    )
}

/// `POST /api/push/subscribe`: `201` and `SuccessMessageDto`.
async fn subscribe(State(inner): State<Arc<Inner>>, headers: HeaderMap, body: Bytes) -> Response {
    let dto = match typed::<SubscribePushDto>(&body) {
        Ok(dto) => dto,
        Err(response) => return response,
    };
    let user_id = inner.user_of(super::bearer_token(&headers));
    lock(&inner.push).subscribe(Subscription {
        user_id,
        endpoint: dto.endpoint,
        p256dh: dto.keys.p256dh,
        auth: dto.keys.auth,
        user_agent: dto.user_agent,
    });
    json_response(
        StatusCode::CREATED,
        json!({
            "success": true,
            "message": "Successfully subscribed to push notifications",
        }),
    )
}

/// `DELETE /api/push/unsubscribe`: `200` with the same body whether or not anything matched, as
/// the backend's `deleteMany`.
async fn unsubscribe(State(inner): State<Arc<Inner>>, headers: HeaderMap, body: Bytes) -> Response {
    let dto = match typed::<UnsubscribePushDto>(&body) {
        Ok(dto) => dto,
        Err(response) => return response,
    };
    let user_id = inner.user_of(super::bearer_token(&headers));
    lock(&inner.push).unsubscribe(&user_id, &dto.endpoint);
    json_response(
        StatusCode::OK,
        json!({
            "success": true,
            "message": "Successfully unsubscribed from push notifications",
        }),
    )
}

/// `POST /api/push/test`: `200` and `TestPushResponseDto`, as
/// `push-notifications.controller.ts::sendTestPushToSelf`. The fake has push configured, so it is
/// never the backend's 404. Each of the user's subscriptions gets the backend's test payload
/// (`data.type == "TEST"`), encrypted and kept like the `push_message` control's, where
/// `FakeServer::push_messages` and the `push_last` control find it: a device test delivers those
/// bytes through its distributor. A user with no subscription gets `sent: 0` and
/// "No active push subscriptions found", as the backend answers.
async fn send_test(State(inner): State<Arc<Inner>>, headers: HeaderMap) -> Response {
    let user_id = inner.user_of(super::bearer_token(&headers));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let payload = json!({
        "title": "Test Push Notification",
        "body": "Push notifications are working! You will receive notifications for mentions and messages.",
        "tag": format!("test-{now}"),
        "data": { "type": "TEST" },
    });
    let Ok(plaintext) = serde_json::to_vec(&payload) else {
        return inner.error(500, "UNKNOWN", "cannot serialize the payload", false);
    };
    let mut push = lock(&inner.push);
    let subscriptions: Vec<Subscription> = push
        .subscriptions
        .iter()
        .filter(|stored| stored.user_id == user_id)
        .cloned()
        .collect();
    let (mut sent, mut failed) = (0u32, 0u32);
    for subscription in subscriptions {
        match encrypt_for(&subscription, &plaintext) {
            Ok(body) => {
                let id = format!("push-{}", push.messages.len() + 1);
                push.messages.push(Message {
                    id,
                    endpoint: subscription.endpoint.clone(),
                    plaintext: plaintext.clone(),
                    body,
                });
                sent += 1;
            }
            Err(_) => failed += 1,
        }
    }
    drop(push);
    json_response(
        StatusCode::OK,
        json!({
            "success": sent > 0,
            "sent": sent,
            "failed": failed,
            "message": if sent > 0 {
                format!("Push notification sent to {sent} device(s)")
            } else {
                "No active push subscriptions found".to_owned()
            },
        }),
    )
}

/// RFC 8291 `aes128gcm` of `plaintext` to `subscription`'s keys.
fn encrypt_for(subscription: &Subscription, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let ua_public = push::decode_key(&subscription.p256dh)
        .map_err(|reason| format!("stored p256dh: {reason}"))?;
    let auth_secret =
        push::decode_key(&subscription.auth).map_err(|reason| format!("stored auth: {reason}"))?;
    push::encrypt(&ua_public, &auth_secret, plaintext)
}

/// `POST /__control/push_last`: the newest kept push message, optionally only one for
/// `endpoint`, as `{ "id", "endpoint", "ciphertext": base64url, "plaintext": base64url }`, or
/// 400 when there is none. A device test delivers what the app's own request (`POST
/// /api/push/test`) made, as a push service would.
pub(super) fn last_control(inner: &Arc<Inner>, request: &Value) -> Response {
    let endpoint = request.get("endpoint").and_then(Value::as_str);
    let push = lock(&inner.push);
    let Some(message) = push
        .messages
        .iter()
        .rev()
        .find(|message| endpoint.is_none_or(|endpoint| message.endpoint == endpoint))
    else {
        return invalid("no push message is kept");
    };
    json_response(
        StatusCode::OK,
        json!({
            "id": message.id,
            "endpoint": message.endpoint,
            "ciphertext": URL_SAFE_NO_PAD.encode(&message.body),
            "plaintext": URL_SAFE_NO_PAD.encode(&message.plaintext),
        }),
    )
}

/// `POST /__control/push_message`: encrypts a payload shaped like the backend's
/// (`notifications.service.ts::sendPushNotification`) to a stored subscription, keeps both forms,
/// and returns them. `userId` picks the subscriber, defaulting to the scenario's `me`; `endpoint`
/// picks one of their subscriptions, defaulting to the last one registered:
///
/// `{ "id", "endpoint", "ciphertext": base64url, "plaintext": base64url }`
///
/// `ciphertext` is the RFC 8291 `aes128gcm` body a push service would deliver; `plaintext` is the
/// JSON inside it. A later device test can hand `ciphertext` to a connector, or decrypt it with
/// the private key behind the `p256dh` it subscribed.
pub(super) fn message_control(inner: &Arc<Inner>, request: &Value) -> Response {
    let field = |name: &str| request.get(name).and_then(Value::as_str);
    let Some(notification_id) = field("notificationId") else {
        return invalid("notificationId is required");
    };
    let channel_id = field("channelId");
    let direct_message_group_id = field("directMessageGroupId");
    if channel_id.is_none() && direct_message_group_id.is_none() {
        return invalid("channelId or directMessageGroupId is required");
    }

    let user_id = field("userId").unwrap_or(&inner.scenario.me.id);
    let payload = payload_body(request, notification_id);
    encrypt_and_keep(inner, user_id, field("endpoint"), &payload, json!({}))
}

/// Encrypts `payload` to one of `user_id`'s subscriptions (`endpoint`, else the last one), keeps
/// both forms for `FakeServer::push_messages`, and answers the control with them and `extra`'s
/// fields: `{ "id", "endpoint", "ciphertext": base64url, "plaintext": base64url, ... }`.
fn encrypt_and_keep(
    inner: &Arc<Inner>,
    user_id: &str,
    endpoint: Option<&str>,
    payload: &Value,
    extra: Value,
) -> Response {
    let mut push = lock(&inner.push);
    let Some(subscription) = push.subscription(user_id, endpoint).cloned() else {
        return invalid("no push subscription is stored for this user");
    };
    let plaintext = match serde_json::to_vec(payload) {
        Ok(bytes) => bytes,
        Err(_) => return inner.error(500, "UNKNOWN", "cannot serialize the payload", false),
    };
    let body = match encrypt_for(&subscription, &plaintext) {
        Ok(body) => body,
        Err(reason) => return invalid(&reason),
    };

    let id = format!("push-{}", push.messages.len() + 1);
    push.messages.push(Message {
        id: id.clone(),
        endpoint: subscription.endpoint.clone(),
        plaintext: plaintext.clone(),
        body: body.clone(),
    });
    drop(push);

    let mut answer = json!({
        "id": id,
        "endpoint": subscription.endpoint,
        "ciphertext": URL_SAFE_NO_PAD.encode(&body),
        "plaintext": URL_SAFE_NO_PAD.encode(&plaintext),
    });
    if let (Some(answer), Some(extra)) = (answer.as_object_mut(), extra.as_object()) {
        answer.extend(
            extra
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
    }
    json_response(StatusCode::OK, answer)
}

/// `POST /__control/push_dm_call`: a DM call's ring or cancel push, shaped as the backend's
/// (`shared/src/payloads/push-payloads.ts`, #1001), encrypted to `userId`'s subscription
/// (default the scenario's `me`) like `push_message`.
///
/// - `kind`: `"ring"` (default) or `"cancel"`; `dmGroupId` is required.
/// - A ring takes `callerId`, `callerName`, `isGroup`, `startedAt` (default now, epoch ms) and
///   `ringMs` (default 30 000), and carries a fresh decline token for `POST
///   /api/voice-presence/push/decline` unless `declineToken` is `false`. The answer has the
///   token as `declineToken`.
/// - A cancel takes `reason` (`ended` default, `declined`, `answered`, or anything),
///   `callerName` and `startedAt` (left out when not given, as an older server's).
/// - `v` (default 1) and `type` override the schema version and the discriminator, for a test of
///   a payload a build must ignore.
pub(super) fn dm_call_control(inner: &Arc<Inner>, request: &Value) -> Response {
    let field = |name: &str| request.get(name).and_then(Value::as_str);
    let Some(group) = field("dmGroupId") else {
        return invalid("dmGroupId is required");
    };
    let user_id = field("userId").unwrap_or(&inner.scenario.me.id).to_owned();
    let caller_name = field("callerName").unwrap_or("Caller");
    let v = request.get("v").cloned().unwrap_or(json!(1));
    let tag = format!("dm-call:{group}");
    let (payload, extra) = if field("kind").unwrap_or("ring") == "cancel" {
        let reason = field("reason").unwrap_or("ended");
        let title = if reason == "ended" {
            format!("Missed call from {caller_name}")
        } else {
            "Call ended".to_owned()
        };
        let mut payload = json!({
            "title": title,
            "body": "Voice call",
            "tag": tag,
            "data": {
                "type": field("type").unwrap_or("DM_CALL_CANCEL"),
                "v": v,
                "directMessageGroupId": group,
                "reason": reason,
                "callerName": caller_name,
            },
        });
        if let Some(started) = request.get("startedAt").and_then(Value::as_u64) {
            payload["data"]["startedAt"] = json!(started);
        }
        (payload, json!({}))
    } else {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64);
        let started = request
            .get("startedAt")
            .and_then(Value::as_u64)
            .unwrap_or(now);
        let ring_ms = request
            .get("ringMs")
            .and_then(Value::as_u64)
            .unwrap_or(30_000);
        let mut data = json!({
            "type": field("type").unwrap_or("DM_CALL_RING"),
            "v": v,
            "directMessageGroupId": group,
            "callerId": field("callerId").unwrap_or("caller"),
            "callerName": caller_name,
            "isGroup": request.get("isGroup").and_then(Value::as_bool).unwrap_or(false),
            "startedAt": started,
            "expiresAt": started + ring_ms,
        });
        let mut extra = json!({});
        if request.get("declineToken").and_then(Value::as_bool) != Some(false) {
            let token = lock(&inner.push).issue_decline_token(group, &user_id);
            data["declineToken"] = json!(token);
            extra = json!({ "declineToken": token });
        }
        let payload = json!({
            "title": format!("{caller_name} is calling"),
            "body": "Incoming voice call",
            "tag": tag,
            "data": data,
        });
        (payload, extra)
    };
    encrypt_and_keep(inner, &user_id, field("endpoint"), &payload, extra)
}

/// `POST /__control/push_friend_request`: a friend request's push or its withdrawal, shaped as
/// the backend's (`push-payloads.ts`, #1251), encrypted to `userId`'s subscription like
/// `push_message`. `friendshipId` is required; `kind` is `"request"` (default) or `"withdrawn"`;
/// a request takes `senderId`, `senderName` and `sentAt` (epoch ms). `v` (default 1) overrides
/// the schema version.
pub(super) fn friend_request_control(inner: &Arc<Inner>, request: &Value) -> Response {
    let field = |name: &str| request.get(name).and_then(Value::as_str);
    let Some(friendship) = field("friendshipId") else {
        return invalid("friendshipId is required");
    };
    let user_id = field("userId").unwrap_or(&inner.scenario.me.id).to_owned();
    let v = request.get("v").cloned().unwrap_or(json!(1));
    let tag = format!("friend-request:{friendship}");
    let payload = if field("kind") == Some("withdrawn") {
        json!({
            "title": "", "body": "", "tag": tag,
            "data": { "type": "FRIEND_REQUEST_WITHDRAWN", "v": v, "friendshipId": friendship },
        })
    } else {
        let name = field("senderName").unwrap_or("Someone");
        json!({
            "title": name, "body": "Sent you a friend request", "tag": tag,
            "data": {
                "type": "FRIEND_REQUEST", "v": v, "friendshipId": friendship,
                "senderId": field("senderId").unwrap_or("sender"), "senderName": name,
                "sentAt": request.get("sentAt").and_then(Value::as_u64).unwrap_or(0),
            },
        })
    };
    encrypt_and_keep(inner, &user_id, field("endpoint"), &payload, json!({}))
}

/// `POST /api/voice-presence/push/decline`: public (the token is the authorization), `200` and
/// `SuccessMessageDto`. A token the `push_dm_call` control didn't hand out is `401`, as the
/// backend answers an invalid or expired one; a call that no longer rings is `401` too. Otherwise
/// the same decline as the member's own route (`dmVoiceCallDeclined`), recorded for
/// `FakeServer::token_declines`.
async fn push_decline(State(inner): State<Arc<Inner>>, body: Bytes) -> Response {
    let dto = match typed::<PushDeclineDmCallDto>(&body) {
        Ok(dto) => dto,
        Err(response) => return response,
    };
    let token: &str = &dto.token;
    let found = lock(&inner.push)
        .decline_tokens
        .iter()
        .find(|(known, _, _)| known == token)
        .map(|(_, group, user)| (group.clone(), user.clone()));
    let Some((group, user)) = found else {
        return inner.error(
            401,
            "UNAUTHENTICATED",
            "Invalid or expired decline token",
            false,
        );
    };
    if crate::calls::dm_decline(&inner, &group, &user).is_err() {
        return inner.error(
            401,
            "UNAUTHENTICATED",
            "That call is no longer ringing",
            false,
        );
    }
    lock(&inner.push).token_declines.push((group, user));
    json_response(
        StatusCode::OK,
        json!({ "success": true, "message": "Call declined" }),
    )
}

/// The backend's push payload: `title`, `body`, `tag` and the `data` a tap needs. A missing field
/// is `null`; `markReadToken` is left out when the control doesn't name one, as the backend does
/// when it has no JWT secret.
fn payload_body(request: &Value, notification_id: &str) -> Value {
    let field = |name: &str| request.get(name).and_then(Value::as_str);
    let mut data = json!({
        "notificationId": notification_id,
        "channelId": field("channelId"),
        "communityId": field("communityId"),
        "directMessageGroupId": field("directMessageGroupId"),
        "type": field("type").unwrap_or("CHANNEL_MESSAGE"),
        "messageId": field("messageId"),
        "parentMessageId": field("parentMessageId"),
    });
    if let Some(token) = field("markReadToken") {
        data["markReadToken"] = json!(token);
    }
    json!({
        "title": field("title").unwrap_or("Push test"),
        "body": field("body").unwrap_or("Hello from the fake server"),
        "tag": notification_id,
        "data": data,
    })
}

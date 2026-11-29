//! Push notifications (D8): the VAPID key, subscribe and unsubscribe, as
//! `backend/src/push-notifications/push-notifications.controller.ts`, plus a test control that
//! builds a real Web Push message for a stored subscription.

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
use semaphore_wire::types::{SubscribePushDto, UnsubscribePushDto};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route("/api/push/vapid-public-key", get(vapid_key))
        .route("/api/push/subscribe", post(subscribe))
        .route("/api/push/unsubscribe", delete(unsubscribe))
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("GET", "/api/push/vapid-public-key") => "PushNotificationsController_getVapidPublicKey",
        ("POST", "/api/push/subscribe") => "PushNotificationsController_subscribe",
        ("DELETE", "/api/push/unsubscribe") => "PushNotificationsController_unsubscribe",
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
    let mut push = lock(&inner.push);
    let Some(subscription) = push.subscription(user_id, field("endpoint")).cloned() else {
        return invalid("no push subscription is stored for this user");
    };

    let payload = payload_body(request, notification_id);
    let plaintext = match serde_json::to_vec(&payload) {
        Ok(bytes) => bytes,
        Err(_) => return inner.error(500, "UNKNOWN", "cannot serialize the payload", false),
    };
    let ua_public = match push::decode_key(&subscription.p256dh) {
        Ok(key) => key,
        Err(reason) => return invalid(&format!("stored p256dh: {reason}")),
    };
    let auth_secret = match push::decode_key(&subscription.auth) {
        Ok(key) => key,
        Err(reason) => return invalid(&format!("stored auth: {reason}")),
    };
    let body = match push::encrypt(&ua_public, &auth_secret, &plaintext) {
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

    json_response(
        StatusCode::OK,
        json!({
            "id": id,
            "endpoint": subscription.endpoint,
            "ciphertext": URL_SAFE_NO_PAD.encode(&body),
            "plaintext": URL_SAFE_NO_PAD.encode(&plaintext),
        }),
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

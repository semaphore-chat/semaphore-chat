//! D8: the push subscription routes and the Web Push message control, over real HTTP.
//!
//! The control encrypts a payload shaped like the backend's to the subscription it stored. The
//! RFC 8291 crypto itself is unit-tested in `src/push.rs`; here the route, the storage and what a
//! client gets back are checked.

mod common;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::*;
use ring::rand::SecureRandom as _;
use ring::{agreement, rand};
use serde_json::{Value, json};

const ENDPOINT: &str = "https://push.example.com/secret-topic";

/// A subscription's keys: an uncompressed P-256 point and the 16-byte auth secret, as a
/// distributor hands them over (base64url, no padding).
fn subscription_keys() -> (String, String) {
    let rng = rand::SystemRandom::new();
    let private =
        agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).expect("a P-256 key");
    let public = private
        .compute_public_key()
        .expect("a generated key has a public key");
    let mut auth = [0u8; 16];
    rng.fill(&mut auth).expect("the system random source works");
    (
        URL_SAFE_NO_PAD.encode(public.as_ref()),
        URL_SAFE_NO_PAD.encode(auth),
    )
}

fn subscribe_body(endpoint: &str, user_agent: Option<&str>) -> Value {
    let (p256dh, auth) = subscription_keys();
    let mut body = json!({
        "endpoint": endpoint,
        "keys": { "p256dh": p256dh, "auth": auth },
    });
    if let Some(user_agent) = user_agent {
        body["userAgent"] = json!(user_agent);
    }
    body
}

fn message_body(endpoint: Option<&str>) -> Value {
    let mut body = json!({
        "notificationId": "notification-1",
        "channelId": "channel-13",
        "communityId": "community-1",
        "type": "USER_MENTION",
        "messageId": "message-1",
        "title": "Ada",
        "body": "the message",
    });
    if let Some(endpoint) = endpoint {
        body["endpoint"] = json!(endpoint);
    }
    body
}

#[tokio::test]
async fn the_vapid_key_is_a_p256_point_behind_the_bearer_gate() {
    let server = start("big-community").await;
    let base = server.base_url();
    let client = http();

    let (status, body) = get(&client, &base, "/api/push/vapid-public-key").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["enabled"], true);
    let key = body["publicKey"].as_str().expect("a public key");
    let bytes = URL_SAFE_NO_PAD.decode(key).expect("base64url");
    assert_eq!(bytes.len(), 65, "an uncompressed P-256 point");
    assert_eq!(bytes[0], 0x04);

    let (status, _) = request(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/push/vapid-public-key",
        None,
        false,
    )
    .await;
    assert_eq!(status, 401, "the route needs a session");
}

#[tokio::test]
async fn subscribe_stores_a_subscription_and_unsubscribe_forgets_it() {
    let server = start("big-community").await;
    let base = server.base_url();
    let client = http();

    let (status, body) = post(
        &client,
        &base,
        "/api/push/subscribe",
        subscribe_body(ENDPOINT, Some("Semaphore-Android/0.1.0")),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(
        body,
        json!({
            "success": true,
            "message": "Successfully subscribed to push notifications",
        })
    );

    // A message is built for the stored subscription.
    let (status, body) = post(
        &client,
        &base,
        "/__control/push_message",
        message_body(Some(ENDPOINT)),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["endpoint"], ENDPOINT);

    let (status, body) = delete(
        &client,
        &base,
        "/api/push/unsubscribe",
        json!({ "endpoint": ENDPOINT }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({
            "success": true,
            "message": "Successfully unsubscribed from push notifications",
        })
    );

    // Nothing is left to encrypt to.
    let (status, body) = post(
        &client,
        &base,
        "/__control/push_message",
        message_body(Some(ENDPOINT)),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["errorCode"], "VALIDATION_FAILED");
    assert_eq!(
        body["message"],
        "no push subscription is stored for this user"
    );
}

#[tokio::test]
async fn the_control_builds_the_backends_payload_encrypted_for_the_subscription() {
    let server = start("big-community").await;
    let base = server.base_url();
    let client = http();

    let (status, body) = post(
        &client,
        &base,
        "/api/push/subscribe",
        subscribe_body(ENDPOINT, None),
    )
    .await;
    assert_eq!(status, 201, "{body}");

    let (status, body) = post(
        &client,
        &base,
        "/__control/push_message",
        message_body(Some(ENDPOINT)),
    )
    .await;
    assert_eq!(status, 200, "{body}");

    let plaintext = URL_SAFE_NO_PAD
        .decode(body["plaintext"].as_str().expect("plaintext"))
        .expect("base64url");
    let payload: Value = serde_json::from_slice(&plaintext).expect("the payload is JSON");
    assert_eq!(payload["title"], "Ada");
    assert_eq!(payload["body"], "the message");
    assert_eq!(payload["tag"], "notification-1");
    assert_eq!(payload["data"]["notificationId"], "notification-1");
    assert_eq!(payload["data"]["channelId"], "channel-13");
    assert_eq!(payload["data"]["communityId"], "community-1");
    assert_eq!(payload["data"]["directMessageGroupId"], Value::Null);
    assert_eq!(payload["data"]["type"], "USER_MENTION");
    assert_eq!(payload["data"]["messageId"], "message-1");
    assert_eq!(payload["data"]["parentMessageId"], Value::Null);
    // No token was given, as when the server has no JWT secret to mint one.
    assert!(payload["data"].get("markReadToken").is_none());

    // The RFC 8291 body: salt, rs, keyid length, the sender's P-256 point, ciphertext and tag.
    let ciphertext = URL_SAFE_NO_PAD
        .decode(body["ciphertext"].as_str().expect("ciphertext"))
        .expect("base64url");
    assert_eq!(ciphertext.len(), 16 + 4 + 1 + 65 + plaintext.len() + 1 + 16);
    assert_eq!(&ciphertext[16..20], &4096u32.to_be_bytes());
    assert_eq!(ciphertext[20], 65);
    assert_eq!(ciphertext[21], 0x04);

    // The store a device test reads has the same bytes.
    let sent = server.push_messages();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "push-1");
    assert_eq!(sent[0].1, ENDPOINT);
    assert_eq!(sent[0].2, plaintext);
    assert_eq!(sent[0].3, ciphertext);
}

#[tokio::test]
async fn the_control_defaults_and_validation_match_the_backends_payload() {
    let server = start("big-community").await;
    let base = server.base_url();
    let client = http();

    let (status, body) = post(
        &client,
        &base,
        "/api/push/subscribe",
        subscribe_body(ENDPOINT, None),
    )
    .await;
    assert_eq!(status, 201, "{body}");

    // A DM with no type, title, body or token takes the control's defaults.
    let (status, body) = post(
        &client,
        &base,
        "/__control/push_message",
        json!({
            "notificationId": "notification-2",
            "directMessageGroupId": "dm-1",
            "markReadToken": "signed-token",
        }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let plaintext = URL_SAFE_NO_PAD
        .decode(body["plaintext"].as_str().expect("plaintext"))
        .expect("base64url");
    let payload: Value = serde_json::from_slice(&plaintext).expect("JSON");
    assert_eq!(payload["title"], "Push test");
    assert_eq!(payload["body"], "Hello from the fake server");
    assert_eq!(payload["data"]["channelId"], Value::Null);
    assert_eq!(payload["data"]["directMessageGroupId"], "dm-1");
    assert_eq!(payload["data"]["type"], "CHANNEL_MESSAGE");
    assert_eq!(payload["data"]["markReadToken"], "signed-token");

    // What the control cannot build.
    let (status, body) = post(
        &client,
        &base,
        "/__control/push_message",
        json!({ "channelId": "channel-13" }),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["message"], "notificationId is required");

    let (status, body) = post(
        &client,
        &base,
        "/__control/push_message",
        json!({ "notificationId": "notification-3" }),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(
        body["message"],
        "channelId or directMessageGroupId is required"
    );
}

#[tokio::test]
async fn the_dm_call_control_builds_ring_and_cancel_payloads_and_a_token_declines_without_a_session()
 {
    let server = start("showcase").await;
    let base = server.base_url();
    let client = http();
    let dm = semaphore_fake_server::entity_uuid("dm-priya");
    let me = semaphore_fake_server::entity_uuid("me");
    let priya = semaphore_fake_server::entity_uuid("u-priya");
    let (status, body) = post(
        &client,
        &base,
        "/api/push/subscribe",
        subscribe_body(ENDPOINT, None),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    assert!(server.dm_call_join(&dm, &priya));

    let (status, body) = post(
        &client,
        &base,
        "/__control/push_dm_call",
        json!({ "dmGroupId": dm, "callerId": priya, "callerName": "Priya", "startedAt": 1_000u64 }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let token = body["declineToken"]
        .as_str()
        .expect("a decline token")
        .to_owned();
    let plaintext = URL_SAFE_NO_PAD
        .decode(body["plaintext"].as_str().expect("plaintext"))
        .expect("base64url");
    let ring: Value = serde_json::from_slice(&plaintext).expect("the payload is JSON");
    assert_eq!(
        ring,
        json!({
            "title": "Priya is calling",
            "body": "Incoming voice call",
            "tag": format!("dm-call:{dm}"),
            "data": {
                "type": "DM_CALL_RING", "v": 1, "directMessageGroupId": dm, "callerId": priya,
                "callerName": "Priya", "isGroup": false, "startedAt": 1_000, "expiresAt": 31_000,
                "declineToken": token,
            },
        })
    );
    assert!(
        ring["data"].get("notificationId").is_none(),
        "old builds drop it"
    );

    // Public: no bearer. A token the server never issued is refused as the backend does.
    let (status, body) = request(
        &client,
        reqwest::Method::POST,
        &base,
        "/api/voice-presence/push/decline",
        Some(json!({ "token": "forged" })),
        false,
    )
    .await;
    assert_eq!(status, 401, "{body}");
    let (status, body) = request(
        &client,
        reqwest::Method::POST,
        &base,
        "/api/voice-presence/push/decline",
        Some(json!({ "token": token })),
        false,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, json!({ "success": true, "message": "Call declined" }));
    assert_eq!(server.token_declines(), vec![(dm.clone(), me.clone())]);
    let (status, body) = post(&client, &base, "/__control/dm_call_declines", json!({})).await;
    assert_eq!(status, 200, "{body}");
    let pair = json!([{ "dmGroupId": dm, "userId": me }]);
    assert_eq!(body["byToken"], pair);
    assert_eq!(
        body["declines"], pair,
        "the same decline as the member's own route"
    );

    let (status, body) = post(
        &client,
        &base,
        "/__control/push_dm_call",
        json!({ "kind": "cancel", "dmGroupId": dm, "callerName": "Priya" }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let plaintext = URL_SAFE_NO_PAD
        .decode(body["plaintext"].as_str().expect("plaintext"))
        .expect("base64url");
    let cancel: Value = serde_json::from_slice(&plaintext).expect("the payload is JSON");
    assert_eq!(cancel["title"], "Missed call from Priya");
    assert_eq!(
        cancel["data"],
        json!({
            "type": "DM_CALL_CANCEL", "v": 1, "directMessageGroupId": dm, "reason": "ended",
            "callerName": "Priya",
        })
    );
}

#[tokio::test]
async fn the_test_push_answers_as_the_backend_and_is_kept_for_each_subscription() {
    let server = start("big-community").await;
    let base = server.base_url();
    let client = http();

    // No subscription: the backend's 200 with nothing sent.
    let (status, body) = post(&client, &base, "/api/push/test", json!({})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({
            "success": false,
            "sent": 0,
            "failed": 0,
            "message": "No active push subscriptions found",
        })
    );
    let (status, body) = post(&client, &base, "/__control/push_last", json!({})).await;
    assert_eq!(status, 400, "nothing kept yet: {body}");

    let other = "https://push.example.com/another-topic";
    for endpoint in [ENDPOINT, other] {
        let (status, body) = post(
            &client,
            &base,
            "/api/push/subscribe",
            subscribe_body(endpoint, None),
        )
        .await;
        assert_eq!(status, 201, "{body}");
    }

    let (status, body) = post(&client, &base, "/api/push/test", json!({})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["success"], true);
    assert_eq!(body["sent"], 2);
    assert_eq!(body["failed"], 0);
    assert_eq!(body["message"], "Push notification sent to 2 device(s)");

    let kept = server.push_messages();
    assert_eq!(kept.len(), 2);
    let endpoints: Vec<&str> = kept
        .iter()
        .map(|(_, endpoint, _, _)| endpoint.as_str())
        .collect();
    assert_eq!(endpoints, [ENDPOINT, other]);
    for (_, _, plaintext, body) in &kept {
        let payload: Value = serde_json::from_slice(plaintext).expect("JSON");
        assert_eq!(payload["title"], "Test Push Notification");
        assert_eq!(payload["data"], json!({ "type": "TEST" }));
        assert!(payload["tag"].as_str().unwrap().starts_with("test-"));
        assert_ne!(body, plaintext, "encrypted");
    }

    // The last one, or the last one for an endpoint, as a device test fetches it.
    let (status, body) = post(&client, &base, "/__control/push_last", json!({})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["endpoint"], other);
    let (status, body) = post(
        &client,
        &base,
        "/__control/push_last",
        json!({ "endpoint": ENDPOINT }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["endpoint"], ENDPOINT);
    assert_eq!(
        URL_SAFE_NO_PAD
            .decode(body["ciphertext"].as_str().unwrap())
            .unwrap(),
        kept[0].3
    );
}

#[tokio::test]
async fn the_friend_request_control_builds_payloads_core_reads() {
    use semaphore_core::model::PushPayload;
    let server = start("showcase").await;
    let base = server.base_url();
    let client = http();
    let (status, body) = post(
        &client,
        &base,
        "/api/push/subscribe",
        subscribe_body(ENDPOINT, None),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let id = "00000000-0000-4000-8000-0000000000f7";
    for (kind, withdrawn) in [("request", false), ("withdrawn", true)] {
        let request = json!({
            "friendshipId": id, "kind": kind, "senderId": id, "senderName": "Priya",
        });
        let (status, body) = post(&client, &base, "/__control/push_friend_request", request).await;
        assert_eq!(status, 200, "{body}");
        let plaintext = URL_SAFE_NO_PAD
            .decode(body["plaintext"].as_str().expect("plaintext"))
            .expect("base64url");
        match semaphore_core::notify::parse_push(&plaintext).expect("core reads it") {
            PushPayload::FriendRequest { request } => {
                assert!(!withdrawn);
                assert_eq!(request.title, "Priya");
            }
            PushPayload::FriendRequestWithdrawn { friendship_id, .. } => {
                assert!(withdrawn);
                assert_eq!(friendship_id, id);
            }
            other => panic!("{other:?}"),
        }
    }
}

//! D8 over the real transports: the push commands and a push payload decrypted on the device,
//! by `Core` on `HttpBackend` and `SocketRealtime` against `semaphore-fake-server`'s showcase.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::until;
use ring::rand::SecureRandom as _;
use ring::{aead, agreement, hmac, rand};
use semaphore_core::lifecycle::ConnectionState;
use semaphore_core::model::{
    Conversation, NotificationKind, NotifySound, PushPayload, PushTestResult, SessionState,
};
use semaphore_core::notify::{from_push_payload, parse_push};
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};
use semaphore_core::{Core, Services};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource, entity_uuid};
use semaphore_net::socket::SocketConfig;
use semaphore_net::{ClientInfo, HttpBackend, SocketRealtime};
use serde_json::{Value, json};

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemSecrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn save(&self, key: String, value: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn delete(&self, key: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }
}

struct WallClock;
impl Clock for WallClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64)
    }
}

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);
impl EventSink for Recorder {
    fn on_event(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

struct Client {
    core: Core,
}

async fn client() -> Client {
    // reqwest 0.13 builds a client over rustls without a provider; the transport picks ring.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), ClientInfo::desktop());
    let mut config = SocketConfig::new("unused");
    config.reconnect_delay = Duration::from_millis(50);
    let realtime = SocketRealtime::new(config, backend.clone());
    let events = Arc::new(Recorder::default());
    let core = Core::with_services(
        Arc::new(WallClock),
        events,
        Services {
            backend: Arc::new(backend.clone()),
            realtime: realtime.clone(),
            media: None,
        },
    );
    realtime.attach(core.clone());
    let driver = core.clone();
    tokio::spawn(async move { driver.drive().await });
    Client { core }
}

async fn signed_in(server: &FakeServer, username: &str) -> Client {
    let client = client().await;
    client
        .core
        .sign_in(server.base_url(), username.into(), "pw".into())
        .await
        .unwrap();
    until("sign-in", || {
        matches!(client.core.session(), SessionState::SignedIn { .. })
    })
    .await;
    until("the socket", || {
        client.core.connection() == ConnectionState::Connected
    })
    .await;
    client
}

async fn server() -> FakeServer {
    FakeServer::start(ScenarioSource::Named("showcase"))
        .await
        .expect("the scenario loads")
}

/// A fake-server control, with its status and JSON body.
async fn control(server: &FakeServer, name: &str, body: Value) -> (u16, Value) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let response = reqwest::Client::new()
        .post(format!("{}/__control/{name}", server.base_url()))
        .json(&body)
        .send()
        .await
        .expect("the fake answers");
    let status = response.status().as_u16();
    let value = response.json().await.unwrap_or(Value::Null);
    (status, value)
}

/// A distributor's subscription keys: an uncompressed P-256 point and the 16-byte auth secret,
/// base64url without padding, plus the private key a test decrypts with.
fn subscription_keys() -> (String, String, agreement::EphemeralPrivateKey) {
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
        private,
    )
}

/// RFC 5869 `HKDF-Extract` with SHA-256.
fn hkdf_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, salt), ikm).as_ref());
    out
}

/// RFC 5869 `HKDF-Expand` with SHA-256.
fn hkdf_expand(prk: &[u8], info: &[u8], length: usize) -> Vec<u8> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, prk);
    let mut out = Vec::with_capacity(length);
    let mut previous: Vec<u8> = Vec::new();
    let mut counter = 1u8;
    while out.len() < length {
        let mut input = previous;
        input.extend_from_slice(info);
        input.push(counter);
        previous = hmac::sign(&key, &input).as_ref().to_vec();
        let take = (length - out.len()).min(previous.len());
        out.extend_from_slice(&previous[..take]);
        counter = counter.wrapping_add(1);
    }
    out
}

/// RFC 8291 section 3.4 and RFC 8188 section 2: what a push service delivers, opened with the
/// subscription's private key. `salt | rs | idlen | as_public | ciphertext`, where the ciphertext
/// is one last record ending in the `0x02` padding delimiter.
fn decrypt_push(
    private: agreement::EphemeralPrivateKey,
    ua_public: &[u8],
    auth_secret: &[u8],
    body: &[u8],
) -> Vec<u8> {
    assert!(body.len() > 21 + 65 + 16, "a truncated body");
    let salt = &body[..16];
    let rs = u32::from_be_bytes(body[16..20].try_into().expect("4 bytes"));
    assert_eq!(rs, 4096, "rs is the backend's 4096");
    let idlen = body[20] as usize;
    assert_eq!(idlen, 65, "the keyid is the sender's public key");
    let as_public = &body[21..21 + idlen];
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, as_public);
    let ecdh = agreement::agree_ephemeral(private, &peer, |secret| secret.to_vec())
        .expect("the sender's public key is a P-256 point");

    let mut auth_info = b"WebPush: info\0".to_vec();
    auth_info.extend_from_slice(ua_public);
    auth_info.extend_from_slice(as_public);
    let prk_key = hkdf_extract(auth_secret, &ecdh);
    let ikm = hkdf_expand(&prk_key, &auth_info, 32);
    let prk = hkdf_extract(salt, &ikm);
    let cek = hkdf_expand(&prk, b"Content-Encoding: aes128gcm\0", 16);
    let nonce = hkdf_expand(&prk, b"Content-Encoding: nonce\0", 12);

    let key = aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_128_GCM, &cek).expect("a 16-byte key"),
    );
    let nonce: [u8; 12] = nonce.try_into().expect("12 bytes");
    let mut record = body[21 + idlen..].to_vec();
    let opened = key
        .open_in_place(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::empty(),
            &mut record,
        )
        .expect("the push authenticates with the subscription's key");
    assert_eq!(opened.last(), Some(&0x02), "the last record's delimiter");
    let len = opened.len();
    opened[..len - 1].to_vec()
}

/// How many requests of this operation the server answered with this status.
fn answered(server: &FakeServer, operation: &str, status: u16) -> usize {
    server
        .requests()
        .iter()
        .filter(|record| {
            matches!(record, Record::Http { operation: Some(op), status: answered, .. }
                if *op == operation && *answered == status)
        })
        .count()
}

const ENDPOINT: &str = "https://push.example.com/a-secret-topic";

#[tokio::test]
async fn a_subscription_and_a_decrypted_push_payload_reach_the_notification_model() {
    let server = server().await;
    let client = signed_in(&server, "me").await;

    let key = client
        .core
        .push_vapid_key()
        .await
        .expect("the server answers")
        .expect("the fake has push configured");
    let bytes = URL_SAFE_NO_PAD.decode(&key).expect("base64url");
    assert_eq!(bytes.len(), 65, "an uncompressed P-256 point");
    assert_eq!(bytes[0], 0x04);

    let (p256dh, auth, private) = subscription_keys();
    let ua_public = private
        .compute_public_key()
        .expect("a generated key has a public key");
    let auth_secret = URL_SAFE_NO_PAD.decode(&auth).expect("base64url");
    client
        .core
        .push_subscribe(
            ENDPOINT.into(),
            p256dh,
            auth,
            Some("Semaphore-Android/0.1.0".into()),
        )
        .await
        .expect("the fake accepts the subscription");
    assert_eq!(
        answered(&server, "PushNotificationsController_subscribe", 201),
        1
    );

    let (status, message) = control(
        &server,
        "push_message",
        json!({
            "notificationId": "notification-1",
            "channelId": "channel-13",
            "communityId": "community-1",
            "type": "USER_MENTION",
            "messageId": "message-1",
            "title": "Ada",
            "body": "the message",
        }),
    )
    .await;
    assert_eq!(status, 200, "{message}");
    let ciphertext = URL_SAFE_NO_PAD
        .decode(message["ciphertext"].as_str().expect("ciphertext"))
        .expect("base64url");
    let plaintext = decrypt_push(private, ua_public.as_ref(), &auth_secret, &ciphertext);
    let expected = URL_SAFE_NO_PAD
        .decode(message["plaintext"].as_str().expect("plaintext"))
        .expect("base64url");
    assert_eq!(
        plaintext, expected,
        "the device decrypts exactly the payload the fake built"
    );
    let notification = from_push_payload(&plaintext).expect("a payload this build understands");
    assert_eq!(notification.id, "notification-1");
    assert_eq!(notification.kind, NotificationKind::Mention);
    assert_eq!(notification.title, "Ada");
    assert_eq!(notification.body, "the message");
    assert_eq!(notification.tag, "channel:channel-13");
    assert_eq!(
        notification.link.conversation,
        Conversation::Channel {
            id: "channel-13".into()
        }
    );
    assert_eq!(
        notification.link.community_id.as_deref(),
        Some("community-1")
    );
    assert_eq!(notification.link.message_id.as_deref(), Some("message-1"));
    assert_eq!(notification.parent_message_id, None);
    assert_eq!(notification.sound, Some(NotifySound::Mention));

    // A DM: its own sound, its own tag, and no community.
    let (status, message) = control(
        &server,
        "push_message",
        json!({
            "notificationId": "notification-2",
            "directMessageGroupId": "dm-1",
            "type": "DIRECT_MESSAGE",
            "messageId": "message-2",
            "title": "Bo",
            "body": "hi",
        }),
    )
    .await;
    assert_eq!(status, 200, "{message}");
    let plaintext = URL_SAFE_NO_PAD
        .decode(message["plaintext"].as_str().expect("plaintext"))
        .expect("base64url");
    let notification = from_push_payload(&plaintext).expect("a DM push");
    assert_eq!(notification.kind, NotificationKind::DirectMessage);
    assert_eq!(notification.tag, "dm:dm-1");
    assert_eq!(notification.link.community_id, None);
    assert_eq!(notification.sound, Some(NotifySound::Dm));

    // A thread reply keeps its channel's tag and names the parent.
    let (status, message) = control(
        &server,
        "push_message",
        json!({
            "notificationId": "notification-3",
            "channelId": "channel-13",
            "communityId": "community-1",
            "type": "THREAD_REPLY",
            "messageId": "message-3",
            "parentMessageId": "message-0",
            "title": "Cy",
            "body": "in the thread",
        }),
    )
    .await;
    assert_eq!(status, 200, "{message}");
    let plaintext = URL_SAFE_NO_PAD
        .decode(message["plaintext"].as_str().expect("plaintext"))
        .expect("base64url");
    let notification = from_push_payload(&plaintext).expect("a thread push");
    assert_eq!(notification.kind, NotificationKind::ThreadReply);
    assert_eq!(notification.tag, "channel:channel-13");
    assert_eq!(notification.parent_message_id.as_deref(), Some("message-0"));
    assert_eq!(notification.sound, Some(NotifySound::Mention));

    client
        .core
        .push_unsubscribe(ENDPOINT.into())
        .await
        .expect("the fake answers");
    assert_eq!(
        answered(&server, "PushNotificationsController_unsubscribe", 200),
        1
    );
    let (status, message) = control(
        &server,
        "push_message",
        json!({ "notificationId": "notification-4", "channelId": "channel-13" }),
    )
    .await;
    assert_eq!(status, 400, "{message}");
    assert_eq!(
        message["message"],
        "no push subscription is stored for this user"
    );
}

#[tokio::test]
async fn each_users_push_goes_only_to_their_own_subscription() {
    let server = server().await;
    let me = signed_in(&server, "me").await;
    let aiko_id = entity_uuid("u-aiko");
    server.sign_in_as("aiko", &aiko_id);
    let aiko = signed_in(&server, "aiko").await;

    let mine = "https://push.example.com/mine";
    let theirs = "https://push.example.com/theirs";
    for (client, endpoint) in [(&me, mine), (&aiko, theirs)] {
        let (p256dh, auth, _) = subscription_keys();
        client
            .core
            .push_subscribe(endpoint.into(), p256dh, auth, None)
            .await
            .expect("the fake accepts the subscription");
    }
    assert_eq!(
        answered(&server, "PushNotificationsController_subscribe", 201),
        2
    );

    // The default target is the scenario's `me`, which has no subscription at aiko's endpoint.
    let (status, message) = control(
        &server,
        "push_message",
        json!({
            "notificationId": "notification-1",
            "channelId": "channel-13",
            "endpoint": mine,
        }),
    )
    .await;
    assert_eq!(status, 200, "{message}");
    assert_eq!(message["endpoint"], mine);

    let (status, message) = control(
        &server,
        "push_message",
        json!({
            "notificationId": "notification-2",
            "channelId": "channel-13",
            "endpoint": theirs,
        }),
    )
    .await;
    assert_eq!(
        status, 400,
        "me has no subscription at aiko's endpoint: {message}"
    );

    // Naming aiko reaches her subscription, and not mine.
    let (status, message) = control(
        &server,
        "push_message",
        json!({
            "notificationId": "notification-3",
            "channelId": "channel-13",
            "userId": aiko_id.clone(),
            "endpoint": theirs,
        }),
    )
    .await;
    assert_eq!(status, 200, "{message}");
    assert_eq!(message["endpoint"], theirs);

    let (status, message) = control(
        &server,
        "push_message",
        json!({
            "notificationId": "notification-4",
            "channelId": "channel-13",
            "userId": aiko_id.clone(),
            "endpoint": mine,
        }),
    )
    .await;
    assert_eq!(
        status, 400,
        "aiko has no subscription at my endpoint: {message}"
    );
}

#[tokio::test]
async fn the_push_commands_work_while_core_is_suspended() {
    let server = server().await;
    let client = signed_in(&server, "me").await;
    client.core.suspend();
    assert_eq!(client.core.connection(), ConnectionState::Suspended);

    let key = client
        .core
        .push_vapid_key()
        .await
        .expect("REST does not need the socket")
        .expect("the fake has push configured");
    assert!(!key.is_empty());

    let (p256dh, auth, _) = subscription_keys();
    client
        .core
        .push_subscribe(ENDPOINT.into(), p256dh, auth, None)
        .await
        .expect("REST does not need the socket");
    client
        .core
        .push_unsubscribe(ENDPOINT.into())
        .await
        .expect("REST does not need the socket");

    assert_eq!(
        answered(
            &server,
            "PushNotificationsController_getVapidPublicKey",
            200
        ),
        1
    );
    assert_eq!(
        answered(&server, "PushNotificationsController_subscribe", 201),
        1
    );
    assert_eq!(
        answered(&server, "PushNotificationsController_unsubscribe", 200),
        1
    );
    // Nothing here resumed the session's socket.
    assert_eq!(client.core.connection(), ConnectionState::Suspended);
}

#[tokio::test]
async fn the_push_commands_need_a_signed_in_session() {
    let client = client().await;

    let refused = |what: &str, error: CoreError| match error {
        CoreError::Failed { message } => assert_eq!(message, "signed out", "{what}"),
        other => panic!("{what}: {other:?}"),
    };
    refused(
        "vapid key",
        client.core.push_vapid_key().await.expect_err("signed out"),
    );
    let (p256dh, auth, _) = subscription_keys();
    refused(
        "subscribe",
        client
            .core
            .push_subscribe(ENDPOINT.into(), p256dh, auth, None)
            .await
            .expect_err("signed out"),
    );
    refused(
        "unsubscribe",
        client
            .core
            .push_unsubscribe(ENDPOINT.into())
            .await
            .expect_err("signed out"),
    );
}

#[tokio::test]
async fn the_test_push_reaches_the_subscription_and_parses_as_a_test() {
    let server = server().await;
    let client = signed_in(&server, "me").await;

    // No subscription yet: the server sends nothing, and says so with `sent: 0`.
    let outcome = client.core.push_test().await.expect("the server answers");
    assert_eq!(outcome, PushTestResult { sent: 0, failed: 0 });

    let (p256dh, auth, private) = subscription_keys();
    let ua_public = private
        .compute_public_key()
        .expect("a generated key has a public key");
    let auth_secret = URL_SAFE_NO_PAD.decode(&auth).expect("base64url");
    client
        .core
        .push_subscribe(ENDPOINT.into(), p256dh, auth, None)
        .await
        .expect("the fake accepts the subscription");

    let outcome = client.core.push_test().await.expect("the server answers");
    assert_eq!(outcome, PushTestResult { sent: 1, failed: 0 });
    assert_eq!(
        answered(
            &server,
            "PushNotificationsController_sendTestPushToSelf",
            200
        ),
        2
    );

    let (status, message) = control(&server, "push_last", json!({ "endpoint": ENDPOINT })).await;
    assert_eq!(status, 200, "{message}");
    let ciphertext = URL_SAFE_NO_PAD
        .decode(message["ciphertext"].as_str().expect("ciphertext"))
        .expect("base64url");
    let plaintext = decrypt_push(private, ua_public.as_ref(), &auth_secret, &ciphertext);
    let Some(PushPayload::Test { title, .. }) = parse_push(&plaintext) else {
        panic!("the test push parses as a test payload");
    };
    assert_eq!(title, "Test Push Notification");
}

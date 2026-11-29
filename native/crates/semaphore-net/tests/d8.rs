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
use ring::{agreement, rand};
use semaphore_core::lifecycle::ConnectionState;
use semaphore_core::model::{Conversation, NotificationKind, NotifySound, SessionState};
use semaphore_core::notify::from_push_payload;
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};
use semaphore_core::{Core, Services};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource};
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
/// base64url without padding.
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

    let (p256dh, auth) = subscription_keys();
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
    let plaintext = URL_SAFE_NO_PAD
        .decode(message["plaintext"].as_str().expect("plaintext"))
        .expect("base64url");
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

    let (p256dh, auth) = subscription_keys();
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
    let (p256dh, auth) = subscription_keys();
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

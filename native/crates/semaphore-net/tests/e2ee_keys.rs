//! The sending key calls of [`HttpBackend`] against `semaphore-fake-server`: what they bring, and
//! the failures a caller has to tell apart.

use std::collections::HashMap;
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use semaphore_core::backend::{E2eeBackend, E2eeCallError, E2eeSession, SessionBackend};
use semaphore_core::platform::{CoreError, SecretStore};
use semaphore_e2ee::{
    ChatId, Hash, Head, Header, List, Member, Role, SealSecret, SessionId, SigningKey, UserId,
    device_id,
};
use semaphore_fake_server::{FakeServer, ScenarioSource, entity_uuid};
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_wire::enums::EeKeySealStatus;
use semaphore_wire::types as wire;
use serde_json::json;

#[derive(Default)]
struct Secrets(Mutex<HashMap<String, String>>);

impl SecretStore for Secrets {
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

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn uuid_bytes(text: &str) -> [u8; 16] {
    *uuid::Uuid::parse_str(text).expect("a uuid").as_bytes()
}

fn failed(status: u16, code: &str) -> E2eeCallError {
    E2eeCallError::Failed {
        status: Some(status),
        code: Some(code.to_owned()),
        retry_after_ms: None,
    }
}

/// Signed in as the one listed device, with a key of one DM sealed to it.
async fn world() -> (FakeServer, HttpBackend, E2eeSession, String, String) {
    let server = FakeServer::start(ScenarioSource::Named("showcase"))
        .await
        .expect("the fake server starts");
    server.set_encrypted_dms(true);
    let backend = HttpBackend::new(Arc::new(Secrets::default()), ClientInfo::desktop());
    backend.set_server_url(server.base_url());
    let login = wire::LoginRequestDto {
        username: "mike".parse().unwrap(),
        password: "Password123!".parse().unwrap(),
    };
    backend.auth_controller_login(login).await.unwrap();
    let session = backend.e2ee_session().expect("a session");

    let sign = SigningKey::from_seed(&[1; 32]);
    let seal = SealSecret::from_bytes(&[2; 32]).public();
    let user = UserId::new(uuid_bytes(&session.user));
    let proof = sign.sign_session(
        user,
        SessionId::new(uuid_bytes(&session.session)),
        Role::App,
        &seal,
    );
    let register = serde_json::from_value(json!({
        "signKey": b64(sign.public().as_bytes()),
        "sealKey": b64(seal.as_bytes()),
        "proof": b64(&proof),
    }))
    .unwrap();
    backend
        .e2ee_controller_register_device(&session, register)
        .await
        .unwrap();
    let now = backend.e2ee_controller_get_me(&session).await.unwrap().now;
    let list = List::start(user, now as u32, &sign, &seal, &[]).unwrap();
    let create = serde_json::from_value(json!({ "entries": b64(list.bytes()) })).unwrap();
    backend
        .e2ee_controller_create_list(&session, create)
        .await
        .unwrap();

    let device = uuid::Uuid::from_bytes(*device_id(&sign.public()).as_bytes()).to_string();
    let friend = entity_uuid("u-priya");
    let dm = entity_uuid("dm-priya");
    let member = |id: &str| Member {
        user: UserId::new(uuid_bytes(id)),
        head: Head::from_bytes(&[0; 40]),
    };
    let (_, header) = Header::create(
        &mut |out: &mut [u8]| out.fill(3),
        &SigningKey::from_seed(&[9; 32]),
        UserId::new(uuid_bytes(&friend)),
        ChatId::new(uuid_bytes(&dm)),
        (1, Hash([7; 32])),
        [member(&session.user), member(&friend)],
        &[],
    )
    .unwrap();
    let key_ref = server
        .put_sending_key(
            &dm,
            &header,
            &[(session.user.as_str(), device.as_str(), &[5; 81])],
        )
        .expect("a header");
    (server, backend, session, device, key_ref)
}

fn seal(key_ref: &str) -> Vec<wire::EeKeyRefSealDto> {
    vec![wire::EeKeyRefSealDto {
        key_ref: key_ref.to_owned(),
        sealed: b64(&[6; 81]),
    }]
}

#[tokio::test]
async fn keys_are_listed_read_and_sealed() {
    let (server, backend, session, device, key_ref) = world().await;

    // The one device has its seal: nothing is missing for it.
    let missing = backend
        .e2ee_missing_keys(&session, device.clone(), None, NonZeroU64::new(1))
        .await
        .unwrap();
    assert!(missing.is_empty(), "{missing:?}");
    let missing = backend
        .e2ee_missing_keys(&session, device.clone(), Some(key_ref.clone()), None)
        .await
        .unwrap();
    assert!(missing.is_empty(), "{missing:?}");

    let keys = backend
        .e2ee_keys(&session, vec![key_ref.clone(), b64(&[1; 32])])
        .await
        .unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].ref_, key_ref);
    assert_eq!(keys[0].seals[0].device, device);
    assert_eq!(keys[0].seals[0].sealed, b64(&[5; 81]));

    let stored = backend
        .e2ee_post_seals(&session, device.clone(), seal(&key_ref))
        .await
        .unwrap();
    assert_eq!(stored[0].ref_, key_ref);
    assert_eq!(stored[0].status, EeKeySealStatus::Present);
    drop(server);
}

#[tokio::test]
async fn a_caller_can_tell_the_failures_apart() {
    let (server, backend, session, device, key_ref) = world().await;

    let other = entity_uuid("no-such-device");
    let refused = backend
        .e2ee_post_seals(&session, other, seal(&key_ref))
        .await
        .unwrap_err();
    assert_eq!(refused, failed(400, "BAD_REQUEST"));

    server.fail_route("E2eeKeysController_postSeals", 409, "CONFLICT");
    let conflict = backend
        .e2ee_post_seals(&session, device.clone(), seal(&key_ref))
        .await
        .unwrap_err();
    assert_eq!(conflict, failed(409, "CONFLICT"));

    // The real throttler says the wait in a header only.
    server.throttle_sending_keys(true);
    for _ in 0..4 {
        backend
            .e2ee_post_seals(&session, device.clone(), seal(&key_ref))
            .await
            .unwrap();
    }
    let limited = backend
        .e2ee_post_seals(&session, device.clone(), seal(&key_ref))
        .await
        .unwrap_err();
    assert_eq!(
        limited,
        E2eeCallError::Failed {
            status: Some(429),
            code: Some("RATE_LIMITED".into()),
            retry_after_ms: Some(1000),
        }
    );

    // The server did the work and its answer was lost.
    server.throttle_sending_keys(false);
    server.lose_route_answers("E2eeKeysController_postSeals", 1);
    let lost = backend
        .e2ee_post_seals(&session, device, seal(&key_ref))
        .await
        .unwrap_err();
    assert_eq!(lost, failed(502, "INTERNAL"));
}

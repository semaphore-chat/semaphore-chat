//! Encrypted DMs: devices, signed lists and handover notes over real HTTP and sockets.
//! Keys, lists and notes are made with `semaphore-e2ee`, and every answer is compared with
//! `backend/src/e2ee/{e2ee,e2ee-keys}.service.ts`.

mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::*;
use ring::signature::Ed25519KeyPair;
use semaphore_e2ee::{
    DeviceId, Handover, Hash, List, NoteContext, Role, SealKey, SealSecret, SessionId, SignKey,
    SigningKey, Subject, UserId, device_id, read_note, write_note,
};
use semaphore_fake_server::{FakeServer, entity_uuid};
use serde_json::{Value, json};
use std::time::Duration;

fn id(readable: &str) -> String {
    entity_uuid(readable)
}

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn uuid_bytes(text: &str) -> [u8; 16] {
    *uuid::Uuid::parse_str(text).expect("a uuid").as_bytes()
}

fn uuid_text(bytes: [u8; 16]) -> String {
    uuid::Uuid::from_bytes(bytes).to_string()
}

/// A device's real signing and seal keys.
struct Device {
    sign: SigningKey,
    seal: SealSecret,
}

impl Device {
    fn new(tag: u8) -> Self {
        Self {
            sign: SigningKey::from_seed(&[tag; 32]),
            seal: SealSecret::from_bytes(&[tag.wrapping_add(128); 32]),
        }
    }

    fn with_seal(seed: u8, seal_tag: u8) -> Self {
        Self {
            sign: SigningKey::from_seed(&[seed; 32]),
            seal: SealSecret::from_bytes(&[seal_tag; 32]),
        }
    }

    fn sign_key(&self) -> SignKey {
        self.sign.public()
    }

    fn seal_key(&self) -> SealKey {
        self.seal.public()
    }

    fn sign_b64(&self) -> String {
        b64(self.sign_key().as_bytes())
    }

    fn seal_b64(&self) -> String {
        b64(self.seal_key().as_bytes())
    }

    fn id(&self) -> String {
        uuid_text(*device_id(&self.sign_key()).as_bytes())
    }

    fn proof(&self, user: &str, session: &str) -> String {
        b64(&self.sign.sign_session(
            UserId::new(uuid_bytes(user)),
            SessionId::new(uuid_bytes(session)),
            Role::App,
            &self.seal_key(),
        ))
    }

    fn proof_with_role(&self, user: &str, session: &str, role: Role) -> String {
        b64(&self.sign.sign_session(
            UserId::new(uuid_bytes(user)),
            SessionId::new(uuid_bytes(session)),
            role,
            &self.seal_key(),
        ))
    }

    fn consent(&self, user: &str, identity: Hash) -> String {
        b64(&self.sign.consent(
            UserId::new(uuid_bytes(user)),
            identity,
            Role::App,
            &self.seal_key(),
        ))
    }
}

fn first_list(user: &str, generation: u32, device: &Device) -> List {
    List::start(
        UserId::new(uuid_bytes(user)),
        generation,
        &device.sign,
        &device.seal_key(),
        &[],
    )
    .expect("the first entry")
}

fn add_to_list(list: &mut List, signer: &Device, subject: &Device, role: Role) {
    let consent = subject
        .sign
        .consent(list.user(), list.identity(), role, &subject.seal_key());
    let subject = Subject {
        sign: subject.sign_key(),
        seal: subject.seal_key(),
        role,
    };
    list.append_add(&signer.sign, subject, consent, &[])
        .expect("a valid add entry");
}

fn remove_from_list(list: &mut List, signer: &Device, subject: &Device) {
    let active = list
        .active()
        .iter()
        .find(|active| active.sign == subject.sign_key())
        .copied()
        .expect("the subject is active");
    list.append_remove(&signer.sign, active, &[])
        .expect("a valid remove entry");
}

fn entry_bytes(list: &List, number: u32) -> Vec<u8> {
    list.entry(number).expect("the entry").to_vec()
}

fn random_source(mut seed: u8) -> impl FnMut(&mut [u8]) {
    move |out: &mut [u8]| {
        for byte in out {
            seed = seed.wrapping_mul(31).wrapping_add(17);
            *byte = seed;
        }
    }
}

fn note_for(signer: &Device, list: &List, receiver: &Device, seed: u8) -> Vec<u8> {
    let mut random = random_source(seed);
    write_note(
        &mut random,
        &signer.sign,
        list,
        DeviceId::new(uuid_bytes(&receiver.id())),
        &Handover::default(),
    )
    .expect("a note for a device the signer added")
}

/// Signs a list entry the `semaphore-e2ee` writer refuses to make (the eleventh app device).
fn sign_entry_with(device: &Device, message: &[u8]) -> Vec<u8> {
    let mut signed = b"semaphore e2ee v1 list entry\0".to_vec();
    signed.extend_from_slice(message);
    let seed = device.sign.seed();
    let mut pkcs8 = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    pkcs8.extend_from_slice(seed.as_slice());
    let pair = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&pkcs8).expect("a valid key pair");
    pair.sign(&signed).as_ref().to_vec()
}

fn eleventh_add_entry(
    user: &str,
    generation: u32,
    previous: &Hash,
    signer: &Device,
    subject: &Device,
    consent: &[u8; 64],
) -> Vec<u8> {
    let length = 272usize;
    let mut raw = Vec::with_capacity(length);
    raw.extend_from_slice(&(length as u16).to_be_bytes());
    raw.extend_from_slice(&[1, 2, 1, 1]);
    raw.extend_from_slice(&generation.to_be_bytes());
    raw.extend_from_slice(&11u32.to_be_bytes());
    raw.extend_from_slice(previous.as_bytes());
    raw.extend_from_slice(subject.sign_key().as_bytes());
    raw.extend_from_slice(subject.seal_key().as_bytes());
    raw.extend_from_slice(signer.sign_key().as_bytes());
    raw.extend_from_slice(consent);
    raw.extend_from_slice(&0u16.to_be_bytes());
    let mut message = uuid_bytes(user).to_vec();
    message.extend_from_slice(&raw);
    raw.extend_from_slice(&sign_entry_with(signer, &message));
    raw
}

async fn send(
    client: &reqwest::Client,
    method: reqwest::Method,
    base: &str,
    path: &str,
    bearer: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let mut builder = client
        .request(method, format!("{base}{path}"))
        .header("Authorization", bearer);
    if let Some(body) = body {
        builder = builder.json(&body);
    }
    let response = builder.send().await.expect("the fake answers");
    let status = response.status().as_u16();
    let text = response.text().await.expect("a body");
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

async fn started() -> (FakeServer, reqwest::Client, String) {
    let server = start("showcase").await;
    server.set_encrypted_dms(true);
    let base = server.base_url();
    (server, http(), base)
}

async fn login_tokens(client: &reqwest::Client, base: &str, username: &str) -> (String, String) {
    let (status, body) = request(
        client,
        reqwest::Method::POST,
        base,
        "/api/auth/login",
        Some(json!({ "username": username, "password": "Password123!" })),
        false,
    )
    .await;
    assert_eq!(status, 200, "login: {body}");
    (
        body["accessToken"]
            .as_str()
            .expect("an access token")
            .to_owned(),
        body["refreshToken"]
            .as_str()
            .expect("a refresh token")
            .to_owned(),
    )
}

async fn bearer_for(
    server: &FakeServer,
    client: &reqwest::Client,
    base: &str,
    username: &str,
    user_id: &str,
) -> String {
    server.sign_in_as(username, user_id);
    let (access, _) = login_tokens(client, base, username).await;
    format!("Bearer {access}")
}

fn claims_of(access: &str) -> Value {
    let payload = access.split('.').nth(1).expect("a JWT payload");
    let bytes = URL_SAFE_NO_PAD.decode(payload).expect("base64url payload");
    serde_json::from_slice(&bytes).expect("a JSON payload")
}

fn session_of(access: &str) -> String {
    claims_of(access)["sid"].as_str().expect("a sid").to_owned()
}

async fn server_now(client: &reqwest::Client, base: &str, bearer: &str) -> u32 {
    let (status, body) = send(
        client,
        reqwest::Method::GET,
        base,
        "/api/e2ee/me",
        bearer,
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    body["now"].as_i64().expect("now") as u32
}

async fn register(
    client: &reqwest::Client,
    base: &str,
    bearer: &str,
    device: &Device,
    user: &str,
    session: &str,
    consent: Option<&str>,
) -> (u16, Value) {
    let mut body = json!({
        "signKey": device.sign_b64(),
        "sealKey": device.seal_b64(),
        "proof": device.proof(user, session),
    });
    if let Some(consent) = consent {
        body["consent"] = json!(consent);
    }
    send(
        client,
        reqwest::Method::POST,
        base,
        "/api/e2ee/devices",
        bearer,
        Some(body),
    )
    .await
}

async fn post_list(
    client: &reqwest::Client,
    base: &str,
    bearer: &str,
    list: &List,
    password: Option<&str>,
) -> (u16, Value) {
    let mut body = json!({ "entries": b64(list.bytes()) });
    if let Some(password) = password {
        body["password"] = json!(password);
    }
    send(
        client,
        reqwest::Method::POST,
        base,
        "/api/e2ee/lists",
        bearer,
        Some(body),
    )
    .await
}

async fn post_entries(
    client: &reqwest::Client,
    base: &str,
    bearer: &str,
    target: &str,
    generation: u32,
    from: u32,
    entries: &[Vec<u8>],
) -> (u16, Value) {
    let entries: Vec<String> = entries.iter().map(|entry| b64(entry)).collect();
    send(
        client,
        reqwest::Method::POST,
        base,
        &format!("/api/e2ee/lists/{target}/entries"),
        bearer,
        Some(json!({ "generation": generation, "from": from, "entries": entries })),
    )
    .await
}

async fn put_note(
    client: &reqwest::Client,
    base: &str,
    bearer: &str,
    device: &str,
    note: &[u8],
) -> (u16, Value) {
    send(
        client,
        reqwest::Method::PUT,
        base,
        &format!("/api/e2ee/handover/{device}"),
        bearer,
        Some(json!({ "note": b64(note) })),
    )
    .await
}

async fn get_note(
    client: &reqwest::Client,
    base: &str,
    bearer: &str,
    device: &str,
) -> (u16, Value) {
    send(
        client,
        reqwest::Method::GET,
        base,
        &format!("/api/e2ee/handover/{device}"),
        bearer,
        None,
    )
    .await
}

#[tokio::test]
async fn first_device_starts_a_list_and_second_waits_adds_and_takes_its_note() {
    let (server, client, base) = started().await;
    let user = id("me");
    let (access, _) = login_tokens(&client, &base, "mike").await;
    let bearer = format!("Bearer {access}");
    let session = session_of(&access);
    assert_eq!(claims_of(&access)["sub"], user);
    assert!(claims_of(&access)["exp"].as_i64().is_some());

    let generation = server_now(&client, &base, &bearer).await;
    let a = Device::new(1);
    let b = Device::new(2);

    // Before the list exists the first device is waiting, and there is no list yet.
    let (status, body) = register(&client, &base, &bearer, &a, &user, &session, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["status"], "waiting");
    let a_id = a.id();

    let mut list = first_list(&user, generation, &a);
    let (status, body) = post_list(&client, &base, &bearer, &list, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["userId"], user);
    assert_eq!(body["generation"], generation);
    assert_eq!(body["number"], 1);
    assert_eq!(body["head"], b64(&list.head().to_bytes()));
    assert_eq!(body["sessionUnknown"], json!([]));

    let (status, me) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer,
        None,
    )
    .await;
    assert_eq!(status, 200, "{me}");
    assert_eq!(me["lists"].as_array().unwrap().len(), 1);
    assert_eq!(me["lists"][0]["entries"], b64(list.bytes()));
    assert_eq!(me["lists"][0]["identity"], b64(list.identity().as_bytes()));
    assert_eq!(me["devices"][0]["id"], a_id);
    assert_eq!(me["devices"][0]["status"], "listed");
    assert_eq!(me["devices"][0]["sessionId"], session);
    assert_eq!(me["devices"][0]["role"], 1);
    assert_eq!(me["devices"][0]["consent"], Value::Null);
    assert!(me["devices"][0]["lastUsedAt"].as_str().is_some());
    assert_eq!(me["sealed"], false);

    // The second device consents to the list and waits.
    let (access_b, _) = login_tokens(&client, &base, "mike").await;
    let bearer_b = format!("Bearer {access_b}");
    let session_b = session_of(&access_b);
    assert_ne!(session_b, session);
    let b_id = b.id();
    let consent_b = b.consent(&user, list.identity());
    let (status, body) = register(
        &client,
        &base,
        &bearer_b,
        &b,
        &user,
        &session_b,
        Some(&consent_b),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["status"], "waiting");
    assert_eq!(body["sessionId"], session_b);
    assert_eq!(body["consent"], consent_b);

    // The first device adds it; the waiting row turns listed.
    add_to_list(&mut list, &a, &b, Role::App);
    let (status, body) = post_entries(
        &client,
        &base,
        &bearer,
        &user,
        generation,
        2,
        &[entry_bytes(&list, 2)],
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["number"], 2);
    assert_eq!(body["head"], b64(&list.head().to_bytes()));
    assert_eq!(body["sessionUnknown"], json!([]));
    let (_, me) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer_b,
        None,
    )
    .await;
    let row = me["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == b_id.as_str())
        .expect("the second device row");
    assert_eq!(row["status"], "listed");
    assert_eq!(row["sessionId"], session_b);

    // The first device writes the note; the second reads it with its own secret.
    let note = note_for(&a, &list, &b, 9);
    let (status, stored) = put_note(&client, &base, &bearer, &b_id, &note).await;
    assert_eq!(status, 200, "{stored}");
    assert_eq!(stored["deviceId"], b_id);
    assert_eq!(stored["note"], b64(&note));
    assert!(stored["createdAt"].as_str().is_some());
    let (status, read) = get_note(&client, &base, &bearer_b, &b_id).await;
    assert_eq!(status, 200, "{read}");
    assert_eq!(read, stored);
    let opened = read_note(
        &note,
        &NoteContext {
            list: &list,
            user: UserId::new(uuid_bytes(&user)),
            own: b.sign_key(),
            secret: &b.seal,
        },
    )
    .expect("the note opens with the receiver's secret");
    assert_eq!(opened, Handover::default());

    // The first device's session may not read the second device's note.
    let (status, body) = get_note(&client, &base, &bearer, &b_id).await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["errorCode"], "FORBIDDEN");

    // A repeat of the same note answers the same; a different one conflicts.
    let (status, again) = put_note(&client, &base, &bearer, &b_id, &note).await;
    assert_eq!(status, 200, "{again}");
    assert_eq!(again, stored);
    let other = note_for(&a, &list, &b, 21);
    assert_ne!(other, note);
    let (status, body) = put_note(&client, &base, &bearer, &b_id, &other).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["errorCode"], "CONFLICT");
    assert!(!server.requests().is_empty());
}

#[tokio::test]
async fn setting_off_refuses_with_e2ee_off_and_leaves_legacy_tokens_alone() {
    let server = start("showcase").await;
    let base = server.base_url();
    let client = http();
    let (status, public) = request(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/instance/settings/public",
        None,
        false,
    )
    .await;
    assert_eq!(status, 200, "{public}");
    assert_eq!(public["encryptedDms"], false);

    let (access, refresh) = login_tokens(&client, &base, "mike").await;
    assert_eq!(access, "fake-access-token");
    let (status, refreshed) = request(
        &client,
        reqwest::Method::POST,
        &base,
        "/api/auth/refresh",
        Some(json!({ "refreshToken": refresh })),
        false,
    )
    .await;
    assert_eq!(status, 200, "{refreshed}");
    assert_eq!(refreshed["accessToken"], "fake-access-token");

    let bearer = format!("Bearer {access}");
    let user = id("me");
    let list_path = format!("/api/e2ee/lists?userIds={user}");
    let entries_path = format!("/api/e2ee/lists/{user}/entries");
    let calls = [
        (reqwest::Method::GET, "/api/e2ee/me", None),
        (reqwest::Method::POST, "/api/e2ee/devices", Some(json!({}))),
        (reqwest::Method::POST, "/api/e2ee/lists", Some(json!({}))),
        (reqwest::Method::GET, list_path.as_str(), None),
        (
            reqwest::Method::POST,
            entries_path.as_str(),
            Some(json!({})),
        ),
        (
            reqwest::Method::PUT,
            "/api/e2ee/handover/11111111-1111-4111-8111-111111111111",
            Some(json!({ "note": "AA" })),
        ),
        (
            reqwest::Method::GET,
            "/api/e2ee/handover/11111111-1111-4111-8111-111111111111",
            None,
        ),
    ];
    for (method, path, body) in calls {
        let (status, answer) = send(&client, method, &base, path, &bearer, body).await;
        assert_eq!(status, 403, "{path}: {answer}");
        assert_eq!(answer["errorCode"], "E2EE_OFF", "{path}: {answer}");
    }

    // With the setting on, new access tokens are JWTs and keep their session over refresh.
    server.set_encrypted_dms(true);
    let (status, public) = request(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/instance/settings/public",
        None,
        false,
    )
    .await;
    assert_eq!(status, 200, "{public}");
    assert_eq!(public["encryptedDms"], true);
    let (access, refresh) = login_tokens(&client, &base, "mike").await;
    assert_eq!(access.split('.').count(), 3);
    let claims = claims_of(&access);
    assert_eq!(claims["sub"], user);
    assert!(claims["exp"].as_i64().is_some());
    let sid = claims["sid"].as_str().expect("a sid");
    assert!(uuid::Uuid::parse_str(sid).is_ok());
    let (status, refreshed) = request(
        &client,
        reqwest::Method::POST,
        &base,
        "/api/auth/refresh",
        Some(json!({ "refreshToken": refresh })),
        false,
    )
    .await;
    assert_eq!(status, 200, "{refreshed}");
    let next = refreshed["accessToken"].as_str().expect("an access token");
    assert_eq!(next.split('.').count(), 3);
    assert_eq!(claims_of(next)["sid"], sid);
    assert_eq!(claims_of(next)["sub"], user);
}

#[tokio::test]
async fn a_list_that_already_exists_conflicts_with_the_winner_head() {
    let (_server, client, base) = started().await;
    let user = id("me");
    let (access, _) = login_tokens(&client, &base, "mike").await;
    let bearer = format!("Bearer {access}");
    let generation = server_now(&client, &base, &bearer).await;
    let a = Device::new(1);
    let first = first_list(&user, generation, &a);
    let (status, created) = post_list(&client, &base, &bearer, &first, None).await;
    assert_eq!(status, 200, "{created}");

    // The same list again answers its head, and a shorter one does too.
    let (status, same) = post_list(&client, &base, &bearer, &first, None).await;
    assert_eq!(status, 200, "{same}");
    assert_eq!(same["head"], created["head"]);

    let (access_b, _) = login_tokens(&client, &base, "mike").await;
    let bearer_b = format!("Bearer {access_b}");
    let b = Device::new(2);
    let other = first_list(&user, generation, &b);
    let (status, conflict) = post_list(&client, &base, &bearer_b, &other, None).await;
    assert_eq!(status, 409, "{conflict}");
    assert_eq!(conflict["errorCode"], "CONFLICT");
    assert_eq!(conflict["userId"], user);
    assert_eq!(conflict["generation"], generation);
    assert_eq!(conflict["number"], 1);
    assert_eq!(conflict["head"], created["head"]);

    // A higher generation needs the password; wrong answers 403, right starts over.
    let c = Device::new(3);
    let next = first_list(&user, generation + 1, &c);
    let (status, body) = post_list(&client, &base, &bearer, &next, None).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["errorCode"], "BAD_REQUEST");
    let (status, body) = post_list(&client, &base, &bearer, &next, Some("wrong")).await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["errorCode"], "FORBIDDEN");
    let (status, body) = post_list(&client, &base, &bearer, &next, Some("Password123!")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["generation"], generation + 1);
}

#[tokio::test]
async fn entries_that_do_not_continue_the_newest_head_conflict() {
    let (_server, client, base) = started().await;
    let user = id("me");
    let (access, _) = login_tokens(&client, &base, "mike").await;
    let bearer = format!("Bearer {access}");
    let generation = server_now(&client, &base, &bearer).await;
    let a = Device::new(1);
    let b = Device::new(2);
    let base_list = first_list(&user, generation, &a);
    let (status, body) = post_list(&client, &base, &bearer, &base_list, None).await;
    assert_eq!(status, 200, "{body}");
    let head = body["head"].clone();

    let mut next = base_list.clone();
    add_to_list(&mut next, &a, &b, Role::App);
    let entry2 = entry_bytes(&next, 2);

    // Wrong generation and a gap both get the stored head.
    for (generation_used, from) in [(generation + 1, 2), (generation, 3)] {
        let (status, body) = post_entries(
            &client,
            &base,
            &bearer,
            &user,
            generation_used,
            from,
            std::slice::from_ref(&entry2),
        )
        .await;
        assert_eq!(status, 409, "{generation_used}/{from}: {body}");
        assert_eq!(body["errorCode"], "CONFLICT", "{body}");
        assert_eq!(body["head"], head, "{body}");
        assert_eq!(body["number"], 1, "{body}");
    }

    // An entry chained to another first entry has the wrong previous hash.
    let other_first = Device::new(7);
    let mut other = first_list(&user, generation, &other_first);
    add_to_list(&mut other, &other_first, &Device::new(8), Role::App);
    let (status, body) = post_entries(
        &client,
        &base,
        &bearer,
        &user,
        generation,
        2,
        &[entry_bytes(&other, 2)],
    )
    .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["errorCode"], "CONFLICT");
    assert_eq!(body["head"], head);

    let (_, me) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer,
        None,
    )
    .await;
    assert_eq!(me["lists"][0]["number"], 1);
}

#[tokio::test]
async fn registration_refusals_match_the_real_server() {
    let (_server, client, base) = started().await;
    let user = id("me");
    let (access, _) = login_tokens(&client, &base, "mike").await;
    let bearer = format!("Bearer {access}");
    let session = session_of(&access);
    let generation = server_now(&client, &base, &bearer).await;
    let a = Device::new(1);
    let b = Device::new(2);
    let mut list = first_list(&user, generation, &a);
    let (status, body) = post_list(&client, &base, &bearer, &list, None).await;
    assert_eq!(status, 200, "{body}");

    // Bad proof: another session, another key, or another role.
    let (status, body) = register(&client, &base, &bearer, &b, &user, &session, None).await;
    assert_eq!(status, 400, "missing consent: {body}");
    assert_eq!(body["errorCode"], "BAD_REQUEST");
    let wrong_session = uuid_text([9; 16]);
    let mut body = json!({
        "signKey": b.sign_b64(),
        "sealKey": b.seal_b64(),
        "proof": b.proof(&user, &wrong_session),
        "consent": b.consent(&user, list.identity()),
    });
    let (status, answer) = send(
        &client,
        reqwest::Method::POST,
        &base,
        "/api/e2ee/devices",
        &bearer,
        Some(body.clone()),
    )
    .await;
    assert_eq!(status, 400, "wrong session: {answer}");
    assert_eq!(answer["errorCode"], "BAD_REQUEST");
    body["proof"] = json!(Device::new(3).proof(&user, &session));
    let (status, answer) = send(
        &client,
        reqwest::Method::POST,
        &base,
        "/api/e2ee/devices",
        &bearer,
        Some(body.clone()),
    )
    .await;
    assert_eq!(status, 400, "wrong key: {answer}");
    assert_eq!(answer["errorCode"], "BAD_REQUEST");
    body["proof"] = json!(b.proof_with_role(&user, &session, Role::Recovery));
    let (status, answer) = send(
        &client,
        reqwest::Method::POST,
        &base,
        "/api/e2ee/devices",
        &bearer,
        Some(body),
    )
    .await;
    assert_eq!(status, 400, "recovery role: {answer}");
    assert_eq!(answer["errorCode"], "BAD_REQUEST");

    // Consent for another list does not fit.
    let other_identity = first_list(&user, generation + 50, &Device::new(4)).identity();
    let wrong_consent = b.consent(&user, other_identity);
    let (status, answer) = register(
        &client,
        &base,
        &bearer,
        &b,
        &user,
        &session,
        Some(&wrong_consent),
    )
    .await;
    assert_eq!(status, 400, "{answer}");
    assert_eq!(answer["errorCode"], "BAD_REQUEST");

    // The right consent registers it; a listed device can't change its keys.
    let consent = b.consent(&user, list.identity());
    let (status, body) =
        register(&client, &base, &bearer, &b, &user, &session, Some(&consent)).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["status"], "waiting");
    add_to_list(&mut list, &a, &b, Role::App);
    let (status, body) = post_entries(
        &client,
        &base,
        &bearer,
        &user,
        generation,
        2,
        &[entry_bytes(&list, 2)],
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let changed = Device::with_seal(2, 77);
    let changed_consent = changed.consent(&user, list.identity());
    let (status, answer) = register(
        &client,
        &base,
        &bearer,
        &changed,
        &user,
        &session,
        Some(&changed_consent),
    )
    .await;
    assert_eq!(status, 409, "{answer}");
    assert_eq!(answer["errorCode"], "CONFLICT");
}

#[tokio::test]
async fn more_than_ten_app_devices_are_refused() {
    let (_server, client, base) = started().await;
    let user = id("me");
    let (access, _) = login_tokens(&client, &base, "mike").await;
    let bearer = format!("Bearer {access}");
    let generation = server_now(&client, &base, &bearer).await;
    let devices: Vec<Device> = (0..=10).map(Device::new).collect();
    let mut list = first_list(&user, generation, &devices[0]);
    for device in devices.iter().take(10).skip(1) {
        add_to_list(&mut list, &devices[0], device, Role::App);
    }
    let (status, created) = post_list(&client, &base, &bearer, &list, None).await;
    assert_eq!(status, 200, "{created}");
    assert_eq!(created["number"], 10);

    let eleventh = &devices[10];
    let consent = eleventh.consent(&user, list.identity());
    let session = session_of(&access);
    let (status, waiting) = register(
        &client,
        &base,
        &bearer,
        eleventh,
        &user,
        &session,
        Some(&consent),
    )
    .await;
    assert_eq!(status, 200, "{waiting}");
    assert_eq!(waiting["status"], "waiting");

    let consent_bytes: [u8; 64] = eleventh.sign.consent(
        list.user(),
        list.identity(),
        Role::App,
        &eleventh.seal_key(),
    );
    let entry = eleventh_add_entry(
        &user,
        generation,
        &list.head().hash,
        &devices[0],
        eleventh,
        &consent_bytes,
    );
    let (status, body) =
        post_entries(&client, &base, &bearer, &user, generation, 11, &[entry]).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["errorCode"], "BAD_REQUEST");
    let (_, me) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer,
        None,
    )
    .await;
    assert_eq!(me["lists"][0]["number"], 10);
}

#[tokio::test]
async fn a_stranger_cannot_use_another_users_list_or_note() {
    let (server, client, base) = started().await;
    let user = id("me");
    let (access, _) = login_tokens(&client, &base, "mike").await;
    let bearer = format!("Bearer {access}");
    let session = session_of(&access);
    let generation = server_now(&client, &base, &bearer).await;
    let a = Device::new(1);
    let b = Device::new(2);
    let (status, body) = register(&client, &base, &bearer, &a, &user, &session, None).await;
    assert_eq!(status, 200, "{body}");
    let mut list = first_list(&user, generation, &a);
    let (status, body) = post_list(&client, &base, &bearer, &list, None).await;
    assert_eq!(status, 200, "{body}");
    let (access_b, _) = login_tokens(&client, &base, "mike").await;
    let bearer_b = format!("Bearer {access_b}");
    let session_b = session_of(&access_b);
    let consent = b.consent(&user, list.identity());
    let (status, body) = register(
        &client,
        &base,
        &bearer_b,
        &b,
        &user,
        &session_b,
        Some(&consent),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    add_to_list(&mut list, &a, &b, Role::App);
    let (status, body) = post_entries(
        &client,
        &base,
        &bearer,
        &user,
        generation,
        2,
        &[entry_bytes(&list, 2)],
    )
    .await;
    assert_eq!(status, 200, "{body}");

    // u-tomas shares no DM with the user: reading returns [], writing answers 404.
    let stranger_id = id("u-tomas");
    let stranger = bearer_for(&server, &client, &base, "tomas", &stranger_id).await;
    let (status, rows) = send(
        &client,
        reqwest::Method::GET,
        &base,
        &format!("/api/e2ee/lists?userIds={user}"),
        &stranger,
        None,
    )
    .await;
    assert_eq!(status, 200, "{rows}");
    assert_eq!(rows, json!([]));
    let (status, body) = post_entries(
        &client,
        &base,
        &stranger,
        &user,
        generation,
        3,
        &[entry_bytes(&list, 2)],
    )
    .await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["errorCode"], "NOT_FOUND");

    // u-priya shares dm-priya: she sees the list.
    let priya = bearer_for(&server, &client, &base, "priya", &id("u-priya")).await;
    let (status, rows) = send(
        &client,
        reqwest::Method::GET,
        &base,
        &format!("/api/e2ee/lists?userIds={user}"),
        &priya,
        None,
    )
    .await;
    assert_eq!(status, 200, "{rows}");
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["entries"], b64(list.bytes()));

    // Note refusals: a device not on the list, the wrong session, and another person.
    let note = note_for(&a, &list, &b, 3);
    let unlisted = Device::new(9);
    let (status, body) = put_note(&client, &base, &bearer, &unlisted.id(), &note).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["errorCode"], "BAD_REQUEST");
    let (status, body) = get_note(&client, &base, &bearer, &b.id()).await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["errorCode"], "FORBIDDEN");
    let (status, body) = get_note(&client, &base, &stranger, &b.id()).await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["errorCode"], "FORBIDDEN");
    let (status, body) = put_note(&client, &base, &bearer, &b.id(), &note).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = get_note(&client, &base, &stranger, &b.id()).await;
    assert_eq!(status, 403, "{body}");
}

#[tokio::test]
async fn events_go_to_the_user_and_dm_friends() {
    let (server, client, base) = started().await;
    let user = id("me");
    let friend = id("u-priya");
    let (access, _) = login_tokens(&client, &base, "mike").await;
    let bearer = format!("Bearer {access}");
    let session = session_of(&access);
    let generation = server_now(&client, &base, &bearer).await;

    let mut me = Socket::connect(&base, json!({ "token": bearer.clone(), "protocol": 2 })).await;
    let mut priya = connect_as(&base, &friend).await;

    let a = Device::new(1);
    let b = Device::new(2);
    let (status, body) = register(&client, &base, &bearer, &a, &user, &session, None).await;
    assert_eq!(status, 200, "{body}");
    let mut list = first_list(&user, generation, &a);
    let (status, body) = post_list(&client, &base, &bearer, &list, None).await;
    assert_eq!(status, 200, "{body}");
    let heard = settle(&server, &mut [&mut me, &mut priya]).await;
    assert_eq!(
        heard[0],
        vec![
            ("e2eeDeviceAdded".to_owned(), json!({ "deviceId": a.id() })),
            ("e2eeListChanged".to_owned(), json!({ "userId": user })),
        ],
        "{heard:?}"
    );
    assert_eq!(
        heard[1],
        vec![("e2eeListChanged".to_owned(), json!({ "userId": user }))],
        "{heard:?}"
    );

    let (access_b, _) = login_tokens(&client, &base, "mike").await;
    let bearer_b = format!("Bearer {access_b}");
    let session_b = session_of(&access_b);
    let b_id = b.id();
    let consent = b.consent(&user, list.identity());
    let (status, body) = register(
        &client,
        &base,
        &bearer_b,
        &b,
        &user,
        &session_b,
        Some(&consent),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let heard = settle(&server, &mut [&mut me, &mut priya]).await;
    assert_eq!(
        heard[0],
        vec![("e2eeDeviceWaiting".to_owned(), json!({ "deviceId": b_id }))],
        "{heard:?}"
    );
    assert!(heard[1].is_empty(), "{heard:?}");

    add_to_list(&mut list, &a, &b, Role::App);
    let (status, body) = post_entries(
        &client,
        &base,
        &bearer,
        &user,
        generation,
        2,
        &[entry_bytes(&list, 2)],
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let heard = settle(&server, &mut [&mut me, &mut priya]).await;
    assert_eq!(
        heard[0],
        vec![
            ("e2eeDeviceAdded".to_owned(), json!({ "deviceId": b_id })),
            ("e2eeListChanged".to_owned(), json!({ "userId": user })),
        ],
        "{heard:?}"
    );
    assert_eq!(
        heard[1],
        vec![("e2eeListChanged".to_owned(), json!({ "userId": user }))],
        "{heard:?}"
    );

    // Storing a handover note (and repeating the same one) announces the device.
    let note = note_for(&a, &list, &b, 5);
    let (status, body) = put_note(&client, &base, &bearer, &b_id, &note).await;
    assert_eq!(status, 200, "{body}");
    let heard = settle(&server, &mut [&mut me, &mut priya]).await;
    assert_eq!(
        heard[0],
        vec![("e2eeDeviceAdded".to_owned(), json!({ "deviceId": b_id }))],
        "{heard:?}"
    );
    let (status, body) = put_note(&client, &base, &bearer, &b_id, &note).await;
    assert_eq!(status, 200, "{body}");
    let heard = settle(&server, &mut [&mut me, &mut priya]).await;
    assert_eq!(
        heard[0],
        vec![("e2eeDeviceAdded".to_owned(), json!({ "deviceId": b_id }))],
        "{heard:?}"
    );
    assert!(heard[1].is_empty(), "{heard:?}");
}

#[tokio::test]
async fn removing_a_device_ends_its_session_and_keeps_one_row_per_session() {
    let (_server, client, base) = started().await;
    let user = id("me");
    let (access_a, _) = login_tokens(&client, &base, "mike").await;
    let bearer_a = format!("Bearer {access_a}");
    let session_a = session_of(&access_a);
    let generation = server_now(&client, &base, &bearer_a).await;
    let a = Device::new(1);
    let b = Device::new(2);
    let (status, body) = register(&client, &base, &bearer_a, &a, &user, &session_a, None).await;
    assert_eq!(status, 200, "{body}");
    let mut list = first_list(&user, generation, &a);
    let (status, body) = post_list(&client, &base, &bearer_a, &list, None).await;
    assert_eq!(status, 200, "{body}");

    let (access_b, _) = login_tokens(&client, &base, "mike").await;
    let bearer_b = format!("Bearer {access_b}");
    let session_b = session_of(&access_b);
    let b_id = b.id();
    let consent = b.consent(&user, list.identity());
    let (status, body) = register(
        &client,
        &base,
        &bearer_b,
        &b,
        &user,
        &session_b,
        Some(&consent),
    )
    .await;
    assert_eq!(status, 200, "{body}");

    // A second waiting device in the same session replaces the first waiting row.
    let c = Device::new(3);
    let consent_c = c.consent(&user, list.identity());
    let (status, body) = register(
        &client,
        &base,
        &bearer_b,
        &c,
        &user,
        &session_b,
        Some(&consent_c),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (_, me) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer_a,
        None,
    )
    .await;
    assert!(
        !me["devices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == b_id.as_str()),
        "{me}"
    );

    // Register b again in that session; a session stands on one row, so the older
    // listed device's sessionId is cleared when the session moves.
    let consent_b = b.consent(&user, list.identity());
    let (status, body) = register(
        &client,
        &base,
        &bearer_b,
        &b,
        &user,
        &session_b,
        Some(&consent_b),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    add_to_list(&mut list, &a, &b, Role::App);
    let (status, body) = post_entries(
        &client,
        &base,
        &bearer_a,
        &user,
        generation,
        2,
        &[entry_bytes(&list, 2)],
    )
    .await;
    assert_eq!(status, 200, "{body}");

    // Register another device in session_a: a's row loses that session.
    let d = Device::new(4);
    let consent_d = d.consent(&user, list.identity());
    let (status, body) = register(
        &client,
        &base,
        &bearer_a,
        &d,
        &user,
        &session_a,
        Some(&consent_d),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (_, me) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer_a,
        None,
    )
    .await;
    let a_row = me["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == a.id())
        .expect("a's row");
    assert_eq!(a_row["sessionId"], Value::Null);

    // Removing b ends the session that registered it.
    let mut socket_b = Socket::connect(&base, json!({ "token": bearer_b, "protocol": 2 })).await;
    remove_from_list(&mut list, &a, &b);
    let (status, body) = post_entries(
        &client,
        &base,
        &bearer_a,
        &user,
        generation,
        3,
        &[entry_bytes(&list, 3)],
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["sessionUnknown"], json!([]));
    let (status, profile) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/users/profile",
        &bearer_b,
        None,
    )
    .await;
    assert_eq!(status, 401, "{profile}");
    // Told why, then disconnected.
    loop {
        let (name, payload) = event(&socket_b.next_text().await);
        if name == "sessionTerminated" {
            assert_eq!(payload["reason"], "SESSION_REVOKED");
            break;
        }
    }
    assert_eq!(socket_b.next_text().await, "41");
    assert!(matches!(socket_b.next(WAIT).await, Incoming::Closed));
    let (_, me) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer_a,
        None,
    )
    .await;
    let b_row = me["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == b_id.as_str())
        .expect("b's row");
    assert_eq!(b_row["status"], "removed");
}

#[tokio::test]
async fn starting_over_ends_the_other_sessions() {
    let (_server, client, base) = started().await;
    let user = id("me");
    let (access_a, _) = login_tokens(&client, &base, "mike").await;
    let bearer_a = format!("Bearer {access_a}");
    let generation = server_now(&client, &base, &bearer_a).await;
    let a = Device::new(1);
    let (status, body) = post_list(
        &client,
        &base,
        &bearer_a,
        &first_list(&user, generation, &a),
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (access_b, _) = login_tokens(&client, &base, "mike").await;
    let bearer_b = format!("Bearer {access_b}");
    let (status, _) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/users/profile",
        &bearer_b,
        None,
    )
    .await;
    assert_eq!(status, 200);

    let c = Device::new(3);
    let next = first_list(&user, generation + 1, &c);
    let (status, body) = post_list(&client, &base, &bearer_a, &next, Some("Password123!")).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/users/profile",
        &bearer_b,
        None,
    )
    .await;
    assert_eq!(status, 401, "{body}");
    let (status, body) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/users/profile",
        &bearer_a,
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn test_controls_refuse_lose_hold_and_set_the_setting() {
    let (server, client, base) = started().await;
    let user = id("me");
    let (access, _) = login_tokens(&client, &base, "mike").await;
    let bearer = format!("Bearer {access}");
    let session = session_of(&access);
    let generation = server_now(&client, &base, &bearer).await;
    let a = Device::new(1);
    let list = first_list(&user, generation, &a);

    // Refuse the next call: nothing changes.
    server.fail_route("E2eeController_registerDevice", 503, "UNAVAILABLE");
    let (status, body) = register(&client, &base, &bearer, &a, &user, &session, None).await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(body["errorCode"], "UNAVAILABLE");
    let (_, me) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer,
        None,
    )
    .await;
    assert!(me["devices"].as_array().unwrap().is_empty(), "{me}");
    let (status, body) = register(&client, &base, &bearer, &a, &user, &session, None).await;
    assert_eq!(status, 200, "{body}");

    // Lose the answer after the change: the device row is there, the answer is 502.
    server.lose_route_answers("E2eeController_registerDevice", 1);
    let b = Device::new(2);
    let (status, body) = register(&client, &base, &bearer, &b, &user, &session, None).await;
    assert_eq!(status, 502, "{body}");
    assert_eq!(body["errorCode"], "INTERNAL");
    let (_, me) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer,
        None,
    )
    .await;
    let devices = me["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 1, "{me}");
    assert_eq!(devices[0]["id"], b.id(), "{me}");
    assert_eq!(devices[0]["status"], "waiting", "{me}");

    // Hold the answer back until released; the list is already stored while it waits.
    let (status, body) = post_list(&client, &base, &bearer, &list, None).await;
    assert_eq!(status, 200, "{body}");
    server.hold_responses("E2eeController_createList", Some(Duration::from_secs(30)));
    let mut pending = tokio::spawn({
        let (client, base, bearer, list) = (
            client.clone(),
            base.clone(),
            bearer.clone(),
            b64(list.bytes()),
        );
        async move {
            send(
                &client,
                reqwest::Method::POST,
                &base,
                "/api/e2ee/lists",
                &bearer,
                Some(json!({ "entries": list })),
            )
            .await
        }
    });
    let held = async {
        while server.held_responses() == 0 {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(WAIT, held)
        .await
        .expect("the answer is held");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!pending.is_finished(), "the answer was held back");
    server.release_responses();
    let (status, body) = tokio::time::timeout(WAIT, &mut pending)
        .await
        .expect("the answer was released")
        .expect("the request ran");
    assert_eq!(status, 200, "{body}");
    assert_eq!(server.held_responses(), 0);

    // The setting control's off state keeps tokens legacy and refuses new users.
    server.set_encrypted_dms(false);
    let (access_off, _) = login_tokens(&client, &base, "mike").await;
    assert!(!access_off.contains('.'));
    let other = bearer_for(&server, &client, &base, "tomas", &id("u-tomas")).await;
    let (status, body) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &other,
        None,
    )
    .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["errorCode"], "E2EE_OFF");
    // Someone with a list keeps the routes while off.
    let (status, body) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/e2ee/me",
        &bearer,
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = register(&client, &base, &bearer, &a, &user, &session, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["status"], "listed");
}

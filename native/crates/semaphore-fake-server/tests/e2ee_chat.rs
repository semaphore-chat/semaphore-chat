//! Encrypted chats over real HTTP: records, new sending keys, sealed messages and edits, and the
//! refusals, compared with `backend/src/e2ee` and `backend/src/messages`.

mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::*;
use reqwest::Method;
use semaphore_e2ee::{
    Body, Change, ChatId, Content, Header, List, Member, MessageId, Record, RecordContext, Role,
    SealSecret, SendingKey, SessionId, SigningKey, Span, UserId, seal_message, write_record,
};
use semaphore_fake_server::{FakeServer, entity_uuid};
use serde_json::{Value, json};

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn uuid_bytes(text: &str) -> [u8; 16] {
    *uuid::Uuid::parse_str(text).expect("a uuid").as_bytes()
}

fn random(seed: u8) -> impl FnMut(&mut [u8]) {
    let mut next = seed;
    move |out: &mut [u8]| {
        for byte in out {
            next = next.wrapping_mul(31).wrapping_add(17);
            *byte = next;
        }
    }
}

/// One person, signed in on one listed app device.
struct Person {
    id: String,
    bearer: String,
    sign: SigningKey,
    list: List,
}

impl Person {
    fn user(&self) -> UserId {
        UserId::new(uuid_bytes(&self.id))
    }

    fn device(&self) -> String {
        uuid::Uuid::from_bytes(*self.sign.id().as_bytes()).to_string()
    }
}

struct World {
    server: FakeServer,
    client: reqwest::Client,
    dm: String,
    me: Person,
    friend: Person,
}

async fn sign_in(client: &reqwest::Client, base: &str, username: &str) -> String {
    let body = json!({ "username": username, "password": "Password123!" });
    let (status, body) = request(
        client,
        Method::POST,
        base,
        "/api/auth/login",
        Some(body),
        false,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    format!("Bearer {}", body["accessToken"].as_str().unwrap())
}

async fn call(
    client: &reqwest::Client,
    bearer: &str,
    method: Method,
    url: String,
    body: Option<Value>,
) -> (u16, Value) {
    let mut builder = client.request(method, url).header("Authorization", bearer);
    if let Some(body) = body {
        builder = builder.json(&body);
    }
    let response = builder.send().await.expect("the fake answers");
    let status = response.status().as_u16();
    let text = response.text().await.unwrap();
    let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (status, body)
}

impl World {
    async fn new() -> Self {
        let server = start("showcase").await;
        server.set_encrypted_dms(true);
        let client = http();
        let me = Self::person(&server, &client, "me", "mike", 1).await;
        let friend = Self::person(&server, &client, "u-priya", "priya", 2).await;
        Self {
            dm: entity_uuid("dm-priya"),
            server,
            client,
            me,
            friend,
        }
    }

    async fn person(
        server: &FakeServer,
        client: &reqwest::Client,
        readable: &str,
        username: &str,
        tag: u8,
    ) -> Person {
        let base = server.base_url();
        let id = entity_uuid(readable);
        if readable != "me" {
            server.sign_in_as(username, &id);
        }
        let bearer = sign_in(client, &base, username).await;
        let user = UserId::new(uuid_bytes(&id));
        let payload = bearer.split('.').nth(1).unwrap();
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
        let session = SessionId::new(uuid_bytes(claims["sid"].as_str().unwrap()));
        let sign = SigningKey::from_seed(&[tag; 32]);
        let seal = SealSecret::from_bytes(&[tag + 128; 32]).public();
        let proof = sign.sign_session(user, session, Role::App, &seal);
        let register = json!({
            "signKey": b64(sign.public().as_bytes()),
            "sealKey": b64(seal.as_bytes()),
            "proof": b64(&proof),
        });
        let url = format!("{base}/api/e2ee/devices");
        let (status, body) = call(client, &bearer, Method::POST, url, Some(register)).await;
        assert_eq!(status, 200, "{body}");
        let url = format!("{base}/api/e2ee/me");
        let (_, now) = call(client, &bearer, Method::GET, url, None).await;
        let generation = now["now"].as_i64().unwrap() as u32;
        let list = List::start(user, generation, &sign, &seal, &[]).unwrap();
        let url = format!("{base}/api/e2ee/lists");
        let entries = json!({ "entries": b64(list.bytes()) });
        let (status, body) = call(client, &bearer, Method::POST, url, Some(entries)).await;
        assert_eq!(status, 200, "{body}");
        Person {
            id,
            bearer,
            sign,
            list,
        }
    }

    async fn call(
        &self,
        who: &Person,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (u16, Value) {
        let url = format!("{}{path}", self.server.base_url());
        call(&self.client, &who.bearer, method, url, body).await
    }

    fn records_path(&self) -> String {
        format!("/api/direct-messages/{}/encryption", self.dm)
    }

    /// The stored records, read as a client reads them.
    fn chain(&self) -> Vec<Record> {
        let lists = [&self.me.list, &self.friend.list];
        let mut chain: Vec<Record> = Vec::new();
        for bytes in self.server.chat_records(&self.dm) {
            let context = RecordContext {
                chat: ChatId::new(uuid_bytes(&self.dm)),
                people: [self.me.user(), self.friend.user()],
                previous: chain.last(),
                lists: &lists,
            };
            chain.push(Record::read(&bytes, &context).expect("a stored record reads"));
        }
        chain
    }

    /// The record `who` would write next.
    fn record(&self, who: &Person, on: bool) -> Vec<u8> {
        let change = if on {
            Change::On([self.me.user(), self.friend.user()])
        } else {
            Change::Off
        };
        let chat = ChatId::new(uuid_bytes(&self.dm));
        write_record(
            &who.sign,
            who.user(),
            chat,
            self.chain().last(),
            change,
            &[],
        )
        .unwrap()
    }

    async fn block(&self) {
        let path = format!("/api/users/block/{}", self.friend.id);
        let (status, body) = self.call(&self.me, Method::POST, &path, None).await;
        assert!(status < 300, "{body}");
    }

    async fn post_records(&self, who: &Person, records: &[Vec<u8>]) -> (u16, Value) {
        let body = json!({ "records": records.iter().map(|r| b64(r)).collect::<Vec<_>>() });
        self.call(who, Method::POST, &self.records_path(), Some(body))
            .await
    }

    async fn turn(&self, who: &Person, on: bool) {
        let record = self.record(who, on);
        let (status, body) = self.post_records(who, &[record]).await;
        assert_eq!(status, 200, "{body}");
    }

    /// A new key of mine, and the body that posts it.
    fn key(&self, seed: u8) -> (SendingKey, Header, Value) {
        let last = self.chain().last().expect("the chat has records").clone();
        let member = |p: &Person| Member {
            user: p.user(),
            head: p.list.head(),
        };
        let (key, header) = Header::create(
            &mut random(seed),
            &self.me.sign,
            self.me.user(),
            ChatId::new(uuid_bytes(&self.dm)),
            (last.number(), last.hash()),
            [member(&self.me), member(&self.friend)],
            &[],
        )
        .unwrap();
        let read = semaphore_e2ee::HeaderContext {
            key_ref: semaphore_e2ee::key_ref(&header),
            chat: ChatId::new(uuid_bytes(&self.dm)),
            people: [self.me.user(), self.friend.user()],
            me: self.me.user(),
            lists: &[&self.me.list, &self.friend.list],
        };
        let seals: Vec<Value> = [&self.me, &self.friend]
            .iter()
            .map(|p| json!({ "user": p.id, "device": p.device(), "sealed": b64(&[5; 81]) }))
            .collect();
        let body = json!({
            "dm": self.dm, "device": self.me.device(), "header": b64(&header), "seals": seals,
        });
        (key, Header::read(&header, &read).unwrap(), body)
    }

    async fn post_key(&self, body: &Value) -> (u16, Value) {
        self.call(&self.me, Method::POST, "/api/e2ee/keys", Some(body.clone()))
            .await
    }

    async fn stored_key(&self, seed: u8) -> (SendingKey, Header) {
        let (key, header, body) = self.key(seed);
        let (status, answer) = self.post_key(&body).await;
        assert_eq!(status, 200, "{answer}");
        (key, header)
    }

    fn sealed(&self, key: &(SendingKey, Header), id: &str, revision: u32, text: &str) -> Vec<u8> {
        let content = Content::Message(Body {
            spans: vec![Span {
                kind: "PLAINTEXT".into(),
                text: Some(text.into()),
                ..Span::default()
            }],
            files: Vec::new(),
            reply_to: None,
        });
        seal_message(
            &mut random(revision as u8 + 40),
            &self.me.sign,
            &key.1,
            &key.0,
            MessageId::new(uuid_bytes(id)),
            revision,
            &content,
        )
        .unwrap()
    }

    async fn post_sealed(&self, bytes: &[u8]) -> (u16, Value) {
        let body = json!({ "directMessageGroupId": self.dm, "sealed": b64(bytes) });
        self.call(&self.me, Method::POST, "/api/messages/dm", Some(body))
            .await
    }

    async fn post_readable(&self, who: &Person) -> (u16, Value) {
        let body = json!({
            "directMessageGroupId": self.dm,
            "spans": [{ "type": "PLAINTEXT", "text": "hello" }],
        });
        self.call(who, Method::POST, "/api/messages/dm", Some(body))
            .await
    }

    async fn edit(&self, id: &str, body: Value) -> (u16, Value) {
        let path = format!("/api/messages/{id}");
        self.call(&self.me, Method::PATCH, &path, Some(body)).await
    }
}

fn refused((status, body): (u16, Value), expected: u16, code: &str) -> Value {
    assert_eq!(
        (status, body["errorCode"].as_str()),
        (expected, Some(code)),
        "{body}"
    );
    body
}

const ID: &str = "7f1c0a52-9c1e-4f5b-8a3d-2b6f0d9e4c11";

#[tokio::test]
async fn records_turn_a_chat_on_and_off() {
    let world = World::new().await;
    let on = world.record(&world.me, true);
    let (status, body) = world
        .post_records(&world.me, std::slice::from_ref(&on))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["records"], json!([b64(&on)]));
    assert_eq!(body["times"].as_array().unwrap().len(), 1);
    // Stored already counts as taken.
    let (status, again) = world
        .post_records(&world.me, std::slice::from_ref(&on))
        .await;
    assert_eq!((status, &again), (200, &body));
    refused(world.post_readable(&world.me).await, 403, "CHAT_ENCRYPTED");
    refused(
        world.post_readable(&world.friend).await,
        403,
        "CHAT_ENCRYPTED",
    );

    world.turn(&world.friend, false).await;
    let (status, body) = world
        .call(&world.friend, Method::GET, &world.records_path(), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["records"].as_array().unwrap().len(), 2);
    assert_eq!(world.post_readable(&world.me).await.0, 201);
}

#[tokio::test]
async fn another_record_at_a_taken_number_is_stale_and_names_the_records() {
    let world = World::new().await;
    let mine = world.record(&world.me, true);
    let theirs = world.record(&world.friend, true);
    world.turn(&world.me, true).await;
    let body = refused(
        world.post_records(&world.friend, &[theirs]).await,
        409,
        "E2EE_CHANGE_STALE",
    );
    assert_eq!(body["records"], json!([b64(&mine)]));
}

#[tokio::test]
async fn a_record_of_an_unlisted_device_waits_for_its_signer() {
    let world = World::new().await;
    let stranger = SigningKey::from_seed(&[9; 32]);
    let record = write_record(
        &stranger,
        world.me.user(),
        ChatId::new(uuid_bytes(&world.dm)),
        None,
        Change::On([world.me.user(), world.friend.user()]),
        &[],
    )
    .unwrap();
    // The session stands on a listed device; the record names another.
    let body = refused(
        world.post_records(&world.me, &[record]).await,
        409,
        "E2EE_SIGNER_UNKNOWN",
    );
    assert_eq!(body["records"], json!([]));
}

#[tokio::test]
async fn the_first_on_needs_the_setting() {
    let world = World::new().await;
    world.server.set_encrypted_dms(false);
    let record = world.record(&world.me, true);
    refused(
        world.post_records(&world.me, &[record]).await,
        403,
        "E2EE_OFF",
    );
}

#[tokio::test]
async fn the_records_of_a_day_are_limited() {
    let world = World::new().await;
    for number in 0..20 {
        world.turn(&world.me, number % 2 == 0).await;
    }
    let record = world.record(&world.me, true);
    refused(
        world.post_records(&world.me, &[record]).await,
        429,
        "E2EE_CHANGE_LIMIT",
    );
}

#[tokio::test]
async fn a_sealed_message_is_stored_under_its_id_once() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    let bytes = world.sealed(&key, ID, 0, "zyzzyva");
    let (status, sent) = world.post_sealed(&bytes).await;
    assert_eq!(status, 201, "{sent}");
    assert_eq!(sent["id"], ID);
    assert_eq!(sent["clientNonce"], ID);
    assert_eq!(sent["sealed"], b64(&bytes));
    assert_eq!(sent["revision"], 0);
    assert_eq!(
        sent["spans"][0]["text"],
        "Update Semaphore Chat to read this"
    );
    let (status, again) = world.post_sealed(&bytes).await;
    assert_eq!((status, &again), (201, &sent));
    assert_eq!(
        world
            .server
            .messages_in(&world.dm)
            .iter()
            .filter(|m| m.id == ID)
            .count(),
        1
    );

    let mut forged = world.sealed(&key, "0e3b9d7a-52f1-4f0b-9a5e-6f6d7b1a2c33", 0, "x");
    *forged.last_mut().unwrap() ^= 1;
    refused(world.post_sealed(&forged).await, 400, "BAD_REQUEST");
}

#[tokio::test]
async fn sealed_content_needs_a_chat_that_was_encrypted() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    let bytes = world.sealed(&key, ID, 0, "zyzzyva");
    let other = World::new().await;
    refused(other.post_sealed(&bytes).await, 403, "CHAT_NOT_ENCRYPTED");
}

#[tokio::test]
async fn a_key_of_an_older_record_is_stale() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let (_, _, unsent) = world.key(1);
    let key = world.stored_key(2).await;
    world.turn(&world.me, false).await;
    world.turn(&world.me, true).await;

    let body = refused(world.post_key(&unsent).await, 409, "E2EE_KEY_STALE");
    assert_eq!(body["recordNumber"], 3);
    assert_eq!(body["heads"].as_array().unwrap().len(), 2);
    let bytes = world.sealed(&key, ID, 0, "zyzzyva");
    refused(world.post_sealed(&bytes).await, 409, "E2EE_KEY_STALE");
}

#[tokio::test]
async fn a_key_needs_a_seal_for_every_active_device_and_may_be_repeated() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let (_, _, body) = world.key(1);
    let mut short = body.clone();
    short["seals"].as_array_mut().unwrap().pop();
    refused(world.post_key(&short).await, 400, "BAD_REQUEST");
    let first = world.post_key(&body).await;
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!(world.post_key(&body).await, first);
}

#[tokio::test]
async fn an_own_seal_is_deleted() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let (_, header) = world.stored_key(1).await;
    let key_ref = b64(header.key_ref().as_bytes());
    let path = format!("/api/e2ee/keys/seals/{key_ref}");
    let (status, _) = world.call(&world.me, Method::DELETE, &path, None).await;
    assert_eq!(status, 204);
    let read = format!("/api/e2ee/keys?refs={key_ref}");
    let (_, body) = world.call(&world.me, Method::GET, &read, None).await;
    assert_eq!(body[0]["seals"], json!([]));
}

#[tokio::test]
async fn a_session_off_its_device_can_neither_post_a_key_nor_a_message() {
    let mut world = World::new().await;
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    let (_, _, body) = world.key(2);
    let bytes = world.sealed(&key, ID, 0, "zyzzyva");
    // A new session, on which no device was registered.
    world.me.bearer = sign_in(&world.client, &world.server.base_url(), "mike").await;
    refused(
        world.post_key(&body).await,
        400,
        "E2EE_SESSION_NOT_ON_DEVICE",
    );
    refused(
        world.post_sealed(&bytes).await,
        400,
        "E2EE_SESSION_NOT_ON_DEVICE",
    );
    world.turn_refused().await;
}

impl World {
    async fn turn_refused(&self) {
        let record = self.record(&self.me, false);
        refused(
            self.post_records(&self.me, &[record]).await,
            400,
            "E2EE_SESSION_NOT_ON_DEVICE",
        );
    }
}

#[tokio::test]
async fn edits_keep_their_form_and_follow_the_revision() {
    let world = World::new().await;
    let (status, readable) = world.post_readable(&world.me).await;
    assert_eq!(status, 201);
    let readable = readable["id"].as_str().unwrap().to_owned();
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    world.post_sealed(&world.sealed(&key, ID, 0, "one")).await;
    let spans = json!({ "spans": [{ "type": "PLAINTEXT", "text": "changed" }] });
    refused(world.edit(ID, spans.clone()).await, 403, "CHAT_ENCRYPTED");
    refused(
        world.edit(&readable, spans.clone()).await,
        403,
        "CHAT_ENCRYPTED",
    );

    let second = world.sealed(&key, ID, 1, "two");
    let body = json!({ "sealed": b64(&second) });
    let (status, edited) = world.edit(ID, body.clone()).await;
    assert_eq!(status, 200, "{edited}");
    assert_eq!(edited["revision"], 1);
    // The same bytes again change nothing.
    assert_eq!(world.edit(ID, body).await.0, 200);
    let late = world.sealed(&key, ID, 1, "three");
    let body = refused(
        world.edit(ID, json!({ "sealed": b64(&late) })).await,
        409,
        "E2EE_REVISION_STALE",
    );
    assert_eq!(body["sealed"], b64(&second));
    assert_eq!(body["revision"], 1);
    refused(
        world.edit(&readable, json!({ "sealed": b64(&late) })).await,
        403,
        "CHAT_NOT_ENCRYPTED",
    );
}

#[tokio::test]
async fn reactions_are_refused_and_a_misbehaving_server_takes_readable_posts() {
    let world = World::new().await;
    let (_, sent) = world.post_readable(&world.me).await;
    let id = sent["id"].clone();
    world.turn(&world.me, true).await;
    let reaction = json!({ "messageId": id, "emoji": "x" });
    refused(
        world
            .call(
                &world.me,
                Method::POST,
                "/api/messages/reactions",
                Some(reaction),
            )
            .await,
        403,
        "CHAT_ENCRYPTED",
    );
    world.server.take_readable_in_encrypted_chats(true);
    assert_eq!(world.post_readable(&world.me).await.0, 201);
}

#[tokio::test]
async fn a_blocked_person_gets_no_key_and_no_record() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let (_, _, body) = world.key(1);
    let record = world.record(&world.me, false);
    world.block().await;
    refused(world.post_key(&body).await, 403, "DM_BLOCKED");
    refused(
        world.post_records(&world.me, &[record]).await,
        403,
        "DM_BLOCKED",
    );
}

#[tokio::test]
async fn a_first_on_needs_the_other_person_to_be_here_lately() {
    let world = World::new().await;
    world
        .server
        .advance_clock(std::time::Duration::from_secs(15 * 24 * 60 * 60));
    let record = world.record(&world.me, true);
    let body = refused(
        world.post_records(&world.me, &[record]).await,
        409,
        "E2EE_PEOPLE_NOT_READY",
    );
    assert_eq!(body["userIds"], json!([world.friend.id]));
}

#[tokio::test]
async fn a_chat_takes_no_off_past_the_last_number() {
    let world = World::new().await;
    let chat = ChatId::new(uuid_bytes(&world.dm));
    let lists = [&world.me.list, &world.friend.list];
    let mut previous: Option<Record> = None;
    for number in 1..=902u32 {
        // A new day every 20, for the limit of a day.
        if number % 20 == 0 {
            world
                .server
                .advance_clock(std::time::Duration::from_secs(25 * 60 * 60));
        }
        let change = if number % 2 == 1 {
            Change::On([world.me.user(), world.friend.user()])
        } else {
            Change::Off
        };
        let bytes = write_record(
            &world.me.sign,
            world.me.user(),
            chat,
            previous.as_ref(),
            change,
            &[],
        )
        .unwrap();
        let answer = world
            .post_records(&world.me, std::slice::from_ref(&bytes))
            .await;
        if number == 902 {
            refused(answer, 409, "E2EE_CHANGES_FULL");
            break;
        }
        assert_eq!(answer.0, 200, "record {number}: {}", answer.1);
        let context = RecordContext {
            chat,
            people: [world.me.user(), world.friend.user()],
            previous: previous.as_ref(),
            lists: &lists,
        };
        previous = Some(Record::read(&bytes, &context).unwrap());
    }
}

#[tokio::test]
async fn a_sealed_id_belongs_to_one_chat() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    let bytes = world.sealed(&key, ID, 0, "zyzzyva");
    assert_eq!(world.post_sealed(&bytes).await.0, 201);
    let (status, dms) = world
        .call(&world.me, Method::GET, "/api/direct-messages", None)
        .await;
    assert_eq!(status, 200, "{dms}");
    let other = dms
        .as_array()
        .unwrap()
        .iter()
        .find_map(|dm| dm["id"].as_str().filter(|id| *id != world.dm))
        .expect("another chat");
    let body = json!({ "directMessageGroupId": other, "sealed": b64(&bytes) });
    refused(
        world
            .call(&world.me, Method::POST, "/api/messages/dm", Some(body))
            .await,
        409,
        "NONCE_CONFLICT",
    );
}

#[tokio::test]
async fn the_socket_hears_a_change_and_refuses_a_readable_send() {
    let world = World::new().await;
    let mut socket = connect_as(&world.server.base_url(), &world.me.id).await;
    settle(&world.server, &mut [&mut socket]).await;
    world.turn(&world.me, true).await;
    let heard = settle(&world.server, &mut [&mut socket]).await;
    assert!(
        heard[0].contains(&(
            "dmEncryptionChanged".to_owned(),
            json!({ "directMessageGroupId": world.dm })
        )),
        "{:?}",
        heard[0]
    );
    let payload = json!({
        "directMessageGroupId": world.dm,
        "spans": [{ "type": "PLAINTEXT", "text": "hello" }],
        "clientNonce": "0e3b9d7a-52f1-4f0b-9a5e-6f6d7b1a2c33",
    });
    let (_, ack) = emit_event(&mut socket, 1, "sendDirectMessage", payload).await;
    assert_eq!(ack["error"]["errorCode"], "CHAT_ENCRYPTED", "{ack}");
}

#[tokio::test]
async fn a_block_comes_first_for_posts_and_edits() {
    let world = World::new().await;
    let (_, readable) = world.post_readable(&world.me).await;
    let readable = readable["id"].as_str().unwrap().to_owned();
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    world.post_sealed(&world.sealed(&key, ID, 0, "one")).await;
    world.block().await;

    refused(world.post_readable(&world.me).await, 403, "DM_BLOCKED");
    let other = "0e3b9d7a-52f1-4f0b-9a5e-6f6d7b1a2c33";
    let fresh = world.sealed(&key, other, 0, "two");
    refused(world.post_sealed(&fresh).await, 403, "DM_BLOCKED");
    let second = json!({ "sealed": b64(&world.sealed(&key, ID, 1, "two")) });
    refused(world.edit(ID, second).await, 403, "DM_BLOCKED");
    let spans = json!({ "spans": [{ "type": "PLAINTEXT", "text": "changed" }] });
    refused(world.edit(&readable, spans).await, 403, "DM_BLOCKED");
    // A retry still gets what the first send stored.
    let sent = world.sealed(&key, ID, 0, "one");
    assert_eq!(world.post_sealed(&sent).await.0, 201);
}

#[tokio::test]
async fn sealed_content_comes_with_nothing_readable() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    let bytes = b64(&world.sealed(&key, ID, 0, "one"));
    let spans = json!([{ "type": "PLAINTEXT", "text": "hello" }]);
    for extra in [
        json!({ "spans": spans }),
        json!({ "pendingAttachments": 1 }),
        json!({ "clientNonce": "0e3b9d7a-52f1-4f0b-9a5e-6f6d7b1a2c33" }),
    ] {
        let mut body = json!({ "directMessageGroupId": world.dm, "sealed": bytes });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let answer = world
            .call(&world.me, Method::POST, "/api/messages/dm", Some(body))
            .await;
        refused(answer, 400, "VALIDATION_FAILED");
    }
    assert_eq!(
        world.post_sealed(&world.sealed(&key, ID, 0, "one")).await.0,
        201
    );
    let second = b64(&world.sealed(&key, ID, 1, "two"));
    for body in [
        json!({ "sealed": second, "spans": spans }),
        json!({ "sealed": second, "pendingAttachments": 1 }),
    ] {
        refused(world.edit(ID, body).await, 400, "VALIDATION_FAILED");
    }
}

#[tokio::test]
async fn a_socket_send_takes_no_sealed_content_beside_text() {
    let world = World::new().await;
    let mut socket = connect_as(&world.server.base_url(), &world.me.id).await;
    settle(&world.server, &mut [&mut socket]).await;
    let payload = json!({
        "directMessageGroupId": world.dm,
        "spans": [{ "type": "PLAINTEXT", "text": "hello" }],
        "sealed": "AAAA",
        "clientNonce": "0e3b9d7a-52f1-4f0b-9a5e-6f6d7b1a2c33",
    });
    let (_, ack) = emit_event(&mut socket, 1, "sendDirectMessage", payload).await;
    assert_eq!(ack["error"]["errorCode"], "VALIDATION_FAILED", "{ack}");
}

#[tokio::test]
async fn a_retry_of_a_deleted_message_is_gone() {
    let world = World::new().await;
    let nonce = "0e3b9d7a-52f1-4f0b-9a5e-6f6d7b1a2c33";
    let readable = json!({
        "directMessageGroupId": world.dm, "clientNonce": nonce,
        "spans": [{ "type": "PLAINTEXT", "text": "hello" }],
    });
    let send = || {
        world.call(
            &world.me,
            Method::POST,
            "/api/messages/dm",
            Some(readable.clone()),
        )
    };
    let (status, sent) = send().await;
    assert_eq!(status, 201, "{sent}");
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    let bytes = world.sealed(&key, ID, 0, "one");
    assert_eq!(world.post_sealed(&bytes).await.0, 201);
    for id in [sent["id"].as_str().unwrap(), ID] {
        let path = format!("/api/messages/{id}");
        let (status, body) = world.call(&world.me, Method::DELETE, &path, None).await;
        assert_eq!(status, 204, "{body}");
    }
    refused(send().await, 410, "MESSAGE_DELETED");
    refused(world.post_sealed(&bytes).await, 410, "MESSAGE_DELETED");
}

#[tokio::test]
async fn a_sealed_message_takes_no_file_once_the_chat_is_off() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    world.post_sealed(&world.sealed(&key, ID, 0, "one")).await;
    world.turn(&world.me, false).await;
    let path = format!("/api/messages/{ID}/attachments");
    let file = || {
        world.call(
            &world.me,
            Method::POST,
            &path,
            Some(json!({ "fileId": ID })),
        )
    };
    refused(file().await, 403, "CHAT_ENCRYPTED");
    world.server.take_readable_in_encrypted_chats(true);
    refused(file().await, 403, "CHAT_ENCRYPTED");
}

#[tokio::test]
async fn a_repeated_key_may_lack_a_deleted_seal_but_not_change_one() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let (_, header, body) = world.key(1);
    let first = world.post_key(&body).await;
    assert_eq!(first.0, 200, "{}", first.1);
    let mut changed = body.clone();
    changed["seals"][1]["sealed"] = json!(b64(&[6; 81]));
    refused(world.post_key(&changed).await, 409, "CONFLICT");
    let key_ref = b64(header.key_ref().as_bytes());
    let path = format!("/api/e2ee/keys/seals/{key_ref}");
    assert_eq!(
        world.call(&world.me, Method::DELETE, &path, None).await.0,
        204
    );
    assert_eq!(world.post_key(&body).await, first);
}

#[tokio::test]
async fn a_seal_listed_twice_or_for_a_stranger_is_refused() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let (_, _, body) = world.key(1);
    let mut twice = body.clone();
    let again = twice["seals"][0].clone();
    twice["seals"].as_array_mut().unwrap().push(again);
    let mut stranger = body.clone();
    let mut extra = stranger["seals"][0].clone();
    extra["device"] = json!("0e3b9d7a-52f1-4f0b-9a5e-6f6d7b1a2c33");
    stranger["seals"].as_array_mut().unwrap().push(extra);
    for (body, said) in [(twice, "listed twice"), (stranger, "not active")] {
        let answer = refused(world.post_key(&body).await, 400, "BAD_REQUEST");
        assert!(
            answer["message"].as_str().unwrap().contains(said),
            "{answer}"
        );
    }
}

#[tokio::test]
async fn new_keys_of_a_day_are_limited() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    for seed in 0..100 {
        world.stored_key(seed).await;
    }
    let (_, _, body) = world.key(100);
    refused(world.post_key(&body).await, 429, "RATE_LIMITED");
}

#[tokio::test]
async fn a_damaged_record_stores_none_of_its_batch() {
    let world = World::new().await;
    let on = world.record(&world.me, true);
    refused(
        world.post_records(&world.me, &[on, vec![1; 40]]).await,
        400,
        "BAD_REQUEST",
    );
    assert!(world.server.chat_records(&world.dm).is_empty());
}

#[tokio::test]
async fn a_sealed_message_quotes_only_its_own_chat() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    let bytes = b64(&world.sealed(&key, ID, 0, "one"));
    let (_, dms) = world
        .call(&world.me, Method::GET, "/api/direct-messages", None)
        .await;
    let other = dms
        .as_array()
        .unwrap()
        .iter()
        .find_map(|dm| dm["id"].as_str().filter(|id| *id != world.dm))
        .expect("another chat");
    let elsewhere = world.server.messages_in(other)[0].id.clone();
    for (quoted, status, code) in [
        (ID, 404, "QUOTE_NOT_FOUND"),
        (elsewhere.as_str(), 403, "QUOTE_OTHER_CONTEXT"),
    ] {
        let body = json!({
            "directMessageGroupId": world.dm, "sealed": bytes, "replyToId": quoted,
        });
        let answer = world
            .call(&world.me, Method::POST, "/api/messages/dm", Some(body))
            .await;
        refused(answer, status, code);
    }
}

#[tokio::test]
async fn new_keys_and_records_are_throttled() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let (_, _, body) = world.key(1);
    world.server.throttle_sending_keys(true);
    for _ in 0..4 {
        assert_eq!(world.post_key(&body).await.0, 200);
    }
    refused(world.post_key(&body).await, 429, "RATE_LIMITED");
    let record = world.record(&world.me, false);
    for _ in 0..4 {
        let answer = world
            .post_records(&world.me, std::slice::from_ref(&record))
            .await;
        assert_eq!(answer.0, 200, "{}", answer.1);
    }
    let answer = world.post_records(&world.me, &[record]).await;
    refused(answer, 429, "RATE_LIMITED");
}

#[tokio::test]
async fn only_the_members_hear_a_sealed_post_and_edit() {
    let world = World::new().await;
    world.turn(&world.me, true).await;
    let key = world.stored_key(1).await;
    let base = world.server.base_url();
    let mut friend = connect_as(&base, &world.friend.id).await;
    let mut third = connect_as(&base, &entity_uuid("u-nobody")).await;
    settle(&world.server, &mut [&mut friend, &mut third]).await;
    world.post_sealed(&world.sealed(&key, ID, 0, "one")).await;
    let second = json!({ "sealed": b64(&world.sealed(&key, ID, 1, "two")) });
    assert_eq!(world.edit(ID, second).await.0, 200);
    let heard = settle(&world.server, &mut [&mut friend, &mut third]).await;
    let has = |events: &[(String, Value)], name: &str| {
        events
            .iter()
            .any(|(n, p)| n == name && p["message"]["id"] == ID)
    };
    assert!(has(&heard[0], "newDirectMessage"), "{:?}", heard[0]);
    assert!(has(&heard[0], "updateMessage"), "{:?}", heard[0]);
    assert!(
        !has(&heard[1], "newDirectMessage") && !has(&heard[1], "updateMessage"),
        "{:?}",
        heard[1]
    );
}

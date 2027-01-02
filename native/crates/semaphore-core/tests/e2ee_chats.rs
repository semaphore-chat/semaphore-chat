//! The in-memory server of encrypted chats (`common/e2ee/chat.rs`): it checks what the real
//! one checks, and lies when told to. The checks' own cases are the fake server's tests.

mod common;

use common::e2ee::*;
use common::*;
use semaphore_core::backend::{E2eeBackend, E2eeCallError, E2eeSession};
use semaphore_core::realtime::Realtime;
use semaphore_e2ee::{
    Body, Change, ChatId, Content, Header, HeaderContext, List, Member, MessageId, Record,
    SealSecret, SendingKey, SigningKey, Span, UserId, base64url, seal_message, write_record,
};
use semaphore_wire::types as wire;
use serde_json::{Value, json};
use std::sync::Arc;

const CHAT: &str = "0c0c0c0c-0000-4000-8000-000000000003";
const ID: &str = "7f1c0a52-9c1e-4f5b-8a3d-2b6f0d9e4c11";

fn bytes_of(id: &str) -> [u8; 16] {
    uuid::Uuid::parse_str(id).unwrap().into_bytes()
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

/// One person with one listed device, signed in.
struct Person {
    user: &'static str,
    sign: SigningKey,
    list: List,
    backend: FakeBackend,
    session: E2eeSession,
}

impl Person {
    fn new(server: &Arc<Server>, user: &'static str, tag: u8) -> Self {
        let sign = SigningKey::from_seed(&[tag; 32]);
        let seal = SealSecret::from_bytes(&[tag + 128; 32]).public();
        let list = List::start(user_bytes(user), 10, &sign, &seal, &[]).unwrap();
        server.put_list(user, &list);
        let session = E2eeSession {
            address: ADDRESS.into(),
            user: user.into(),
            session: format!("session-{tag}"),
            generation: 1,
        };
        let backend = FakeBackend::default();
        *backend.e2ee.server.lock().unwrap() = Some(server.clone());
        *backend.e2ee.session.lock().unwrap() = Some(session.clone());
        let person = Self {
            user,
            sign,
            list,
            backend,
            session,
        };
        let mut rows = server.rows.lock().unwrap();
        rows.sessions.push(person.session.session.clone());
        rows.devices.push(json!({
            "id": person.device(), "userId": user, "role": 1,
            "sessionId": person.session.session,
        }));
        drop(rows);
        person
    }

    fn device(&self) -> String {
        uuid::Uuid::from_bytes(*self.sign.id().as_bytes()).to_string()
    }

    fn id(&self) -> UserId {
        user_bytes(self.user)
    }
}

struct World {
    server: Arc<Server>,
    me: Person,
    friend: Person,
}

impl World {
    fn new() -> Self {
        let server = Arc::new(Server::default());
        let me = Person::new(&server, USER, 1);
        let friend = Person::new(&server, OTHER_USER, 2);
        Self { server, me, friend }
    }

    fn record(&self, who: &Person, on: bool) -> Vec<u8> {
        let log = self.server.log(CHAT);
        let previous: Option<&Record> = log.records.last().map(|r| &r.record);
        let change = if on {
            Change::On([self.me.id(), self.friend.id()])
        } else {
            Change::Off
        };
        let chat = ChatId::new(bytes_of(CHAT));
        write_record(&who.sign, who.id(), chat, previous, change, &[]).unwrap()
    }

    async fn turn_on(&self) -> Vec<u8> {
        let record = self.record(&self.me, true);
        let records = vec![base64url(&record)];
        let stored = self
            .me
            .backend
            .e2ee_post_records(&self.me.session, CHAT.into(), records)
            .await
            .unwrap();
        assert_eq!(stored.records, [base64url(&record)]);
        record
    }

    fn key(&self, seed: u8) -> (SendingKey, Header, wire::PostEeKeyDto) {
        let log = self.server.log(CHAT);
        let last = &log.records.last().unwrap().record;
        let member = |p: &Person| Member {
            user: p.id(),
            head: p.list.head(),
        };
        let chat = ChatId::new(bytes_of(CHAT));
        let (key, header) = Header::create(
            &mut random(seed),
            &self.me.sign,
            self.me.id(),
            chat,
            (last.number(), last.hash()),
            [member(&self.me), member(&self.friend)],
            &[],
        )
        .unwrap();
        let context = HeaderContext {
            key_ref: semaphore_e2ee::key_ref(&header),
            chat,
            people: [self.me.id(), self.friend.id()],
            me: self.me.id(),
            lists: &[&self.me.list, &self.friend.list],
        };
        let seals: Vec<Value> = [&self.me, &self.friend]
            .iter()
            .map(|p| json!({ "user": p.user, "device": p.device(), "sealed": base64url(&[5; 81]) }))
            .collect();
        let body = serde_json::from_value(json!({
            "dm": CHAT, "device": self.me.device(), "header": base64url(&header),
            "seals": seals,
        }))
        .unwrap();
        (key, Header::read(&header, &context).unwrap(), body)
    }

    async fn stored_key(&self) -> (SendingKey, Header) {
        let (key, header, body) = self.key(1);
        self.me
            .backend
            .e2ee_post_key(&self.me.session, body)
            .await
            .unwrap();
        (key, header)
    }

    fn sealed(&self, key: &(SendingKey, Header), revision: u32, text: &str) -> String {
        let span = Span {
            kind: "PLAINTEXT".into(),
            text: Some(text.into()),
            ..Span::default()
        };
        let content = Content::Message(Body {
            spans: vec![span],
            files: Vec::new(),
            reply_to: None,
        });
        let sealed = seal_message(
            &mut random(revision as u8 + 40),
            &self.me.sign,
            &key.1,
            &key.0,
            MessageId::new(bytes_of(ID)),
            revision,
            &content,
        )
        .unwrap();
        base64url(&sealed)
    }

    async fn post(&self, sealed: &str) -> Result<wire::MessageDto, E2eeCallError> {
        let body = serde_json::from_value(json!({
            "directMessageGroupId": CHAT, "attachments": [], "spans": [], "sealed": sealed,
        }))
        .unwrap();
        self.me
            .backend
            .e2ee_post_message(&self.me.session, body)
            .await
    }

    async fn edit(&self, sealed: &str) -> Result<wire::MessageDto, E2eeCallError> {
        let body = serde_json::from_value(json!({ "attachments": [], "sealed": sealed })).unwrap();
        self.me
            .backend
            .e2ee_edit_message(&self.me.session, ID.into(), body)
            .await
    }

    async fn records(&self) -> Vec<String> {
        self.friend
            .backend
            .e2ee_records(&self.friend.session, CHAT.into())
            .await
            .unwrap()
            .records
    }

    fn journal(&self, start: &str) -> usize {
        let journal = self.server.journal.lock().unwrap();
        journal.iter().filter(|l| l.starts_with(start)).count()
    }

    async fn socket_send(&self) -> Value {
        let socket = FakeRealtime::default();
        *socket.chats.lock().unwrap() = Some((self.server.clone(), USER.into()));
        let payload = json!({
            "directMessageGroupId": CHAT,
            "spans": [{ "type": "PLAINTEXT", "text": "hello" }],
        });
        let mut ack = socket
            .emit_with_ack("sendDirectMessage".into(), payload, 1000)
            .await
            .unwrap();
        ack.remove(0)
    }
}

fn code(error: E2eeCallError) -> String {
    match error {
        E2eeCallError::Failed { code, .. } => code.unwrap_or_default(),
        other => format!("{other:?}"),
    }
}

#[tokio::test]
async fn a_sealed_message_is_stored_once_and_edited_by_revision() {
    let world = World::new();
    world.turn_on().await;
    let key = world.stored_key().await;
    let first = world.sealed(&key, 0, "one");

    // The answer is lost: sent again, it is the stored message.
    world.server.lose("post_message", 1);
    assert!(world.post(&first).await.is_err());
    let sent = world.post(&first).await.unwrap();
    assert_eq!(sent.sealed.as_deref(), Some(first.as_str()));
    assert_eq!(sent.spans[0].text.as_deref(), Some(chat_rules::STAND_IN));
    assert_eq!(world.journal("stored sealed"), 1);

    let second = world.sealed(&key, 1, "two");
    assert_eq!(world.edit(&second).await.unwrap().revision, Some(1));
    assert_eq!(world.edit(&second).await.unwrap().revision, Some(1));
    let late = world.sealed(&key, 1, "three");
    let error = world.edit(&late).await.unwrap_err();
    assert_eq!(code(error), "E2EE_REVISION_STALE");
    assert_eq!(world.journal("stored sealed"), 2);
    let read = world
        .me
        .backend
        .e2ee_message(&world.me.session, ID.into())
        .await
        .unwrap();
    assert_eq!(read.sealed, Some(second));
}

#[tokio::test]
async fn an_encrypted_chat_takes_nothing_readable() {
    let world = World::new();
    assert_eq!(world.socket_send().await["ok"], true);
    let record = world.record(&world.friend, true);
    world.server.add_record(CHAT, &record).unwrap();

    let ack = world.socket_send().await;
    assert_eq!(ack["error"]["errorCode"], "CHAT_ENCRYPTED");
    let sent = world.server.messages(CHAT);
    let id = sent[0].id.clone();
    assert!(world.server.takes_content(&id).is_err());
    let body = serde_json::from_value(json!({
        "attachments": [], "spans": [{ "type": "PLAINTEXT", "text": "changed" }],
    }))
    .unwrap();
    assert!(
        world
            .me
            .backend
            .e2ee
            .readable_edit(&id, &body)
            .unwrap()
            .is_err()
    );
    assert_eq!(world.journal("stored readable"), 1);

    world.server.lie(|lies| lies.takes_readable = true);
    assert_eq!(world.socket_send().await["ok"], true);
}

#[tokio::test]
async fn a_key_of_older_records_and_a_server_with_encryption_off_are_refused() {
    let world = World::new();
    *world.server.setting.lock().unwrap() = Some(false);
    let record = base64url(&world.record(&world.me, true));
    let post = || {
        world
            .me
            .backend
            .e2ee_post_records(&world.me.session, CHAT.into(), vec![record.clone()])
    };
    assert_eq!(code(post().await.unwrap_err()), "E2EE_OFF");
    *world.server.setting.lock().unwrap() = Some(true);
    post().await.unwrap();

    let (_, _, unsent) = world.key(1);
    let off = world.record(&world.friend, false);
    world.server.add_record(CHAT, &off).unwrap();
    let error = world
        .me
        .backend
        .e2ee_post_key(&world.me.session, unsent)
        .await
        .unwrap_err();
    assert_eq!(code(error), "E2EE_KEY_STALE");
    assert_eq!(world.journal("stored key"), 0);
}

#[tokio::test]
async fn records_are_hidden_or_cut() {
    let world = World::new();
    let on = world.turn_on().await;
    let off = world.record(&world.friend, false);
    world.server.add_record(CHAT, &off).unwrap();
    assert_eq!(world.records().await.len(), 2);

    let show = |n| {
        world.server.lie(|lies| {
            lies.records_shown.insert(CHAT.into(), n);
        });
    };
    show(1);
    assert_eq!(world.records().await, [base64url(&on)]);
    show(0);
    assert!(world.records().await.is_empty());
    assert_eq!(world.server.log(CHAT).records.len(), 2);
}

#[tokio::test]
async fn lists_headers_and_sealed_bytes_can_be_swapped_for_others() {
    let world = World::new();
    world.turn_on().await;
    let (key, header, body) = world.key(1);
    world
        .me
        .backend
        .e2ee_post_key(&world.me.session, body)
        .await
        .unwrap();
    let key_ref = base64url(header.key_ref().as_bytes());
    let keys = || {
        world
            .me
            .backend
            .e2ee_keys(&world.me.session, vec![key_ref.clone()])
    };
    // Only my own seal is mine to read.
    assert_eq!(keys().await.unwrap()[0].seals.len(), 1);
    world.server.lie(|lies| {
        lies.headers.insert(key_ref.clone(), "AAAA".into());
    });
    assert_eq!(keys().await.unwrap()[0].header, "AAAA");

    // A forked list of the friend: same generation, another first entry.
    let sign = SigningKey::from_seed(&[9; 32]);
    let seal = SealSecret::from_bytes(&[137; 32]).public();
    let forked = List::start(world.friend.id(), 10, &sign, &seal, &[]).unwrap();
    world.server.lie(|lies| {
        lies.lists
            .insert(OTHER_USER.into(), forked.bytes().to_vec());
    });
    let ids = vec![uuid::Uuid::parse_str(OTHER_USER).unwrap()];
    let lists = world
        .me
        .backend
        .e2ee_controller_get_lists(&world.me.session, Some(ids))
        .await
        .unwrap();
    assert_eq!(lists[0].head, base64url(&forked.head().to_bytes()));

    let sealed = world.sealed(&(key, header), 0, "one");
    world.server.lie(|lies| lies.strip_sealed = true);
    let sent = world.post(&sealed).await.unwrap();
    assert_eq!(sent.sealed, None);
    assert_eq!(world.server.messages(CHAT)[0].sealed, None);
}

#[tokio::test]
async fn an_own_seal_is_deleted() {
    let world = World::new();
    world.turn_on().await;
    let (_, header) = world.stored_key().await;
    let key_ref = base64url(header.key_ref().as_bytes());
    world
        .me
        .backend
        .e2ee_delete_seal(&world.me.session, key_ref.clone(), world.me.device())
        .await
        .unwrap();
    assert_eq!(world.journal("deleted seal"), 1);
    let keys = world
        .me
        .backend
        .e2ee_keys(&world.me.session, vec![key_ref])
        .await
        .unwrap();
    assert!(keys[0].seals.is_empty());
}

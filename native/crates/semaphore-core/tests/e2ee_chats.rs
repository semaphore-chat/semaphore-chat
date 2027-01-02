//! The in-memory server of encrypted chats (`common/e2ee/chat.rs`): it checks what the real
//! one checks, and lies when told to. The checks' own cases are the fake server's tests.

mod common;

use common::e2ee::*;
use common::*;
use semaphore_core::backend::{
    E2eeBackend, E2eeCallError, E2eeSession, FilesBackend, MessagesBackend,
};
use semaphore_core::realtime::{Realtime, RealtimeError};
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

    /// The requests the journal has under this start.
    fn sent(&self, start: &str) -> Vec<String> {
        let journal = self.server.journal.lock().unwrap();
        let start = format!("sent {start}");
        journal
            .iter()
            .filter(|l| l.starts_with(&start))
            .cloned()
            .collect()
    }

    async fn post_body(&self, body: Value) -> Result<wire::MessageDto, E2eeCallError> {
        let body = serde_json::from_value(body).unwrap();
        self.me
            .backend
            .e2ee_post_message(&self.me.session, body)
            .await
    }

    async fn edit_body(&self, id: &str, body: Value) -> Result<wire::MessageDto, E2eeCallError> {
        let body = serde_json::from_value(body).unwrap();
        self.me
            .backend
            .e2ee_edit_message(&self.me.session, id.into(), body)
            .await
    }

    fn socket(&self) -> FakeRealtime {
        let socket = FakeRealtime::default();
        *socket.chats.lock().unwrap() = Some((self.server.clone(), USER.into()));
        socket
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
    world.server.lie(|lies| {
        lies.lists.clear();
        lies.strip_sealed = true;
    });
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

fn words(text: &str) -> Value {
    json!([{ "type": "PLAINTEXT", "text": text }])
}

#[tokio::test]
async fn sealed_content_comes_with_nothing_readable_and_the_journal_has_what_was_tried() {
    let world = World::new();
    world.turn_on().await;
    let key = world.stored_key().await;
    let first = world.sealed(&key, 0, "one");

    let beside = json!({
        "directMessageGroupId": CHAT, "attachments": [], "spans": words("zyzzyva"),
        "sealed": first,
    });
    let error = world.post_body(beside).await.unwrap_err();
    assert_eq!(code(error), "VALIDATION_FAILED");
    let pending = json!({
        "directMessageGroupId": CHAT, "attachments": [], "spans": [], "sealed": first,
        "pendingAttachments": 1,
    });
    let error = world.post_body(pending).await.unwrap_err();
    assert_eq!(code(error), "VALIDATION_FAILED");
    let nonce = json!({
        "directMessageGroupId": CHAT, "attachments": [], "spans": [], "sealed": first,
        "clientNonce": "0e3b9d7a-52f1-4f0b-9a5e-6f6d7b1a2c33",
    });
    let error = world.post_body(nonce).await.unwrap_err();
    assert_eq!(code(error), "VALIDATION_FAILED");
    assert_eq!(world.journal("stored sealed"), 0);

    world.post(&first).await.unwrap();
    let second = world.sealed(&key, 1, "two");
    let beside = json!({ "attachments": [], "spans": words("quokka"), "sealed": second });
    let error = world.edit_body(ID, beside).await.unwrap_err();
    assert_eq!(code(error), "VALIDATION_FAILED");
    assert_eq!(world.journal("stored sealed"), 1);

    let posts = world.sent("post_message sealed+readable");
    assert!(
        posts.len() == 1 && posts[0].contains("zyzzyva"),
        "{posts:?}"
    );
    let edits = world.sent(&format!("edit_message sealed+readable {ID}"));
    assert!(edits.len() == 1 && edits[0].contains("quokka"), "{edits:?}");
}

#[tokio::test]
async fn refused_readable_content_leaves_a_trace() {
    let world = World::new();
    world.turn_on().await;
    let post = json!({ "directMessageGroupId": CHAT, "attachments": [], "spans": words("okapi") });
    let error = world.post_body(post).await.unwrap_err();
    assert_eq!(code(error), "CHAT_ENCRYPTED");
    assert!(world.sent("post_message readable")[0].contains("okapi"));

    let ack = world.socket_send().await;
    assert_eq!(ack["error"]["errorCode"], "CHAT_ENCRYPTED");
    assert!(world.sent("socket_dm readable")[0].contains("hello"));

    let key = world.stored_key().await;
    let sealed = world.sealed(&key, 0, "one");
    world.post(&sealed).await.unwrap();
    let edit = serde_json::from_value(json!({ "attachments": [], "spans": words("numbat") }));
    let backend = &world.me.backend;
    let answer = backend.messages_controller_update(ID.into(), edit.unwrap());
    assert!(answer.await.is_err());
    assert!(world.sent("update_message readable")[0].contains("numbat"));

    let reaction = serde_json::from_value(json!({ "messageId": ID, "emoji": "axolotl" }));
    let answer = backend.messages_controller_add_reaction(reaction.unwrap());
    assert!(answer.await.is_err());
    assert!(world.sent("add_reaction")[0].contains("axolotl"));

    let off = world.record(&world.friend, false);
    world.server.add_record(CHAT, &off).unwrap();
    // Off again, a sealed message still takes no file.
    let file = serde_json::from_value(json!({ "fileId": ID })).unwrap();
    let answer = backend.messages_controller_add_attachment(ID.into(), file);
    assert!(answer.await.is_err());
    assert_eq!(world.sent("add_attachment").len(), 1);
    assert!(world.server.takes_content(ID).is_ok());
}

#[tokio::test]
async fn a_key_for_a_strangers_device_shows_in_the_journal() {
    let world = World::new();
    world.turn_on().await;
    // The friend's list, forked: another device than theirs.
    let sign = SigningKey::from_seed(&[9; 32]);
    let seal = SealSecret::from_bytes(&[137; 32]).public();
    let forked = List::start(world.friend.id(), 10, &sign, &seal, &[]).unwrap();
    let stranger = uuid::Uuid::from_bytes(*sign.id().as_bytes()).to_string();
    let log = world.server.log(CHAT);
    let last = &log.records.last().unwrap().record;
    let member = |user, head| Member { user, head };
    let (_, header) = Header::create(
        &mut random(3),
        &world.me.sign,
        world.me.id(),
        ChatId::new(bytes_of(CHAT)),
        (last.number(), last.hash()),
        [
            member(world.me.id(), world.me.list.head()),
            member(world.friend.id(), forked.head()),
        ],
        &[],
    )
    .unwrap();
    let body = || {
        serde_json::from_value(json!({
            "dm": CHAT, "device": world.me.device(), "header": base64url(&header),
            "seals": [
                { "user": USER, "device": world.me.device(), "sealed": base64url(&[5; 81]) },
                { "user": OTHER_USER, "device": stranger, "sealed": base64url(&[5; 81]) },
            ],
        }))
        .unwrap()
    };
    let post = || world.me.backend.e2ee_post_key(&world.me.session, body());
    // A true server refuses it, and the journal still names the device.
    assert_eq!(code(post().await.unwrap_err()), "E2EE_KEY_STALE");
    assert!(world.sent("post_key")[0].contains(&stranger));
    // One that shows the forked list takes it too.
    world.server.lie(|lies| {
        lies.lists
            .insert(OTHER_USER.into(), forked.bytes().to_vec());
    });
    post().await.unwrap();
    assert_eq!(world.journal("stored key"), 1);
    assert_eq!(world.sent("post_key").len(), 2);
}

#[tokio::test]
async fn a_server_that_hides_records_takes_readable_content() {
    let world = World::new();
    world.turn_on().await;
    world.server.lie(|lies| {
        lies.records_shown.insert(CHAT.into(), 0);
    });
    assert_eq!(world.socket_send().await["ok"], true);
    let post = json!({ "directMessageGroupId": CHAT, "attachments": [], "spans": words("okapi") });
    world.post_body(post).await.unwrap();
    assert_eq!(world.journal("stored readable"), 2);
}

#[tokio::test]
async fn a_socket_send_can_be_lost_held_and_refused() {
    let world = World::new();
    let socket = world.socket();
    let payload = json!({
        "directMessageGroupId": CHAT, "spans": words("hello"),
        "clientNonce": "0e3b9d7a-52f1-4f0b-9a5e-6f6d7b1a2c33",
    });
    let send = || socket.emit_with_ack("sendDirectMessage".into(), payload.clone(), 1000);

    // Lost after it was stored.
    world.server.lose("socket_dm", 1);
    assert!(matches!(send().await, Err(RealtimeError::AckTimedOut)));
    assert_eq!(world.journal("stored readable"), 1);
    assert_eq!(send().await.unwrap()[0]["ok"], true);
    assert_eq!(world.journal("stored readable"), 1);

    world.server.refuse("socket_dm", 429, "RATE_LIMITED");
    let ack = send().await.unwrap();
    assert_eq!(ack[0]["error"]["errorCode"], "RATE_LIMITED");
    assert_eq!(ack[0]["error"]["retryable"], true);
    world.server.allow("socket_dm");
    world.server.fail_next("socket_dm", 1, 400, None);
    let ack = send().await.unwrap();
    assert_eq!(ack[0]["error"]["errorCode"], "BAD_REQUEST");

    world.server.hold("socket_dm");
    let waiting = tokio::time::timeout(std::time::Duration::from_millis(20), send());
    assert!(waiting.await.is_err());
    world.server.release("socket_dm");
    assert_eq!(world.server.count("socket_dm"), 5);
    assert_eq!(world.sent("socket_dm readable").len(), 5);
}

#[tokio::test]
async fn a_blocked_chat_takes_no_edit_of_either_form() {
    let world = World::new();
    world.socket_send().await;
    let readable = world.server.messages(CHAT)[0].id.clone();
    world.turn_on().await;
    let key = world.stored_key().await;
    world.post(&world.sealed(&key, 0, "one")).await.unwrap();
    let block = || {
        world
            .server
            .rows
            .lock()
            .unwrap()
            .chats
            .blocked
            .insert(CHAT.into())
    };
    block();
    let error = world.edit(&world.sealed(&key, 1, "two")).await.unwrap_err();
    assert_eq!(code(error), "DM_BLOCKED");
    let body = json!({ "attachments": [], "spans": words("changed") });
    let error = world.edit_body(&readable, body).await.unwrap_err();
    assert_eq!(code(error), "DM_BLOCKED");
}

#[tokio::test]
async fn an_edit_of_only_the_files_keeps_the_text() {
    let world = World::new();
    world.socket_send().await;
    let id = world.server.messages(CHAT)[0].id.clone();
    let file: wire::AttachmentDto = serde_json::from_value(json!({
        "id": ID, "filename": "a.txt", "mimeType": "text/plain", "fileType": "DOCUMENT",
        "size": 1, "hasThumbnail": false,
    }))
    .unwrap();
    world.server.rows.lock().unwrap().chats.messages[0].attachments = vec![file];
    let edited = world.edit_body(&id, json!({ "attachments": [] })).await;
    let edited = edited.unwrap();
    assert!(edited.attachments.is_empty());
    assert_eq!(edited.spans[0].text.as_deref(), Some("hello"));
}

#[tokio::test]
async fn older_lists_are_answered_oldest_first() {
    let world = World::new();
    let sign = SigningKey::from_seed(&[9; 32]);
    let seal = SealSecret::from_bytes(&[137; 32]).public();
    let over = List::start(world.friend.id(), 11, &sign, &seal, &[]).unwrap();
    world.server.put_list(OTHER_USER, &over);
    let ids = vec![uuid::Uuid::parse_str(OTHER_USER).unwrap()];
    let lists = world
        .me
        .backend
        .e2ee_controller_get_lists(&world.me.session, Some(ids))
        .await
        .unwrap();
    let generations: Vec<_> = lists.iter().map(|l| l.generation).collect();
    assert_eq!(
        generations,
        [10, 11].map(|n| std::num::NonZeroU64::new(n).unwrap())
    );
    // `me` also answers device rows, which these made-up ones are not.
    world.server.rows.lock().unwrap().devices.clear();
    let me = world
        .friend
        .backend
        .e2ee_controller_get_me(&world.friend.session)
        .await
        .unwrap();
    assert_eq!(me.lists.len(), 2);
}

#[tokio::test]
async fn a_seal_keeps_its_owner_and_a_swapped_header_shows_in_missing_keys() {
    let world = World::new();
    world.turn_on().await;
    let (_, header, body) = world.key(1);
    let mut short = serde_json::to_value(&body).unwrap();
    short["seals"][1]["sealed"] = json!(base64url(&[5; 80]));
    let post = |body| world.me.backend.e2ee_post_key(&world.me.session, body);
    let error = post(serde_json::from_value(short).unwrap())
        .await
        .unwrap_err();
    assert_eq!(code(error), "BAD_REQUEST");
    let again = serde_json::from_value(serde_json::to_value(&body).unwrap()).unwrap();
    post(body).await.unwrap();

    // The friend's device leaves their list: its seal is still theirs.
    let sign = SigningKey::from_seed(&[9; 32]);
    let seal = SealSecret::from_bytes(&[137; 32]).public();
    let without = List::start(world.friend.id(), 10, &sign, &seal, &[]).unwrap();
    world.server.put_list(OTHER_USER, &without);
    let key_ref = base64url(header.key_ref().as_bytes());
    let keys = world
        .me
        .backend
        .e2ee_keys(&world.me.session, vec![key_ref.clone()])
        .await
        .unwrap();
    assert_eq!(keys[0].seals.len(), 1);
    post(again).await.unwrap();

    // My second device has no seal yet, so the key is missing for it.
    let second = SigningKey::from_seed(&[4; 32]);
    let seal = SealSecret::from_bytes(&[132; 32]).public();
    let device = uuid::Uuid::from_bytes(*second.id().as_bytes()).to_string();
    let mut mine = world.server.list(USER).unwrap();
    let role = semaphore_e2ee::Role::App;
    let consent = second.consent(world.me.id(), mine.identity(), role, &seal);
    let entry = semaphore_e2ee::Subject {
        sign: second.public(),
        seal,
        role,
    };
    mine.append_add(&world.me.sign, entry, consent, &[])
        .unwrap();
    world.server.put_list(USER, &mine);
    world.server.lie(|lies| {
        lies.headers.insert(key_ref.clone(), "AAAA".into());
    });
    let missing = world
        .me
        .backend
        .e2ee_missing_keys(&world.me.session, device, None, None)
        .await
        .unwrap();
    assert_eq!(missing[0].header, "AAAA");
}

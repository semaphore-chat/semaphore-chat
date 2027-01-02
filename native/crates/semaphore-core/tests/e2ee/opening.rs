//! Opening sealed messages: the overlay, the keys and the engine's part.

use super::devices::state_of;
use super::*;
use crate::common::e2ee::{FakeKey, user_bytes};
use std::collections::BTreeSet;
use std::sync::Mutex;

use semaphore_core::realtime::RealtimeEvent;
use semaphore_core::{Closed, E2eeRow};
use semaphore_e2ee::{
    Body, ChatId, Content, Hash, Head, Header, HeaderContext, Member, MessageId, SealSecret,
    SendingKey, Span, base64url, seal_message, seal_outer,
};
use semaphore_wire::types as wire;

const CHAT: &str = "03030303-0303-4303-8303-030303030303";
const OTHER_CHAT: &str = "04040404-0404-4404-8404-040404040404";
const STAND_IN: &str = "Update Semaphore Chat to read this";

fn message_id(n: u32) -> String {
    format!("11111111-1111-4111-8111-{n:012}")
}

fn uuid_of(text: &str) -> [u8; 16] {
    uuid::Uuid::parse_str(text).unwrap().into_bytes()
}

fn plain(text: &str) -> Span {
    Span {
        kind: "PLAINTEXT".into(),
        text: Some(text.into()),
        ..Span::default()
    }
}

/// The other person of the chat, with one device.
pub(super) struct Friend {
    pub(super) sign: SigningKey,
    pub(super) list: List,
}

impl Friend {
    pub(super) fn new() -> Self {
        let sign = SigningKey::from_seed(&[9; 32]);
        let seal = SealSecret::from_bytes(&[8; 32]).public();
        let list = List::start(user_bytes(OTHER_USER), 1, &sign, &seal, &[]).unwrap();
        Self { sign, list }
    }
}

/// A sending key of the friend's and its header, sealed to one of my devices.
pub(super) struct Key {
    header: Header,
    key: SendingKey,
    pub(super) key_ref: String,
}

/// `theirs`: the head of the friend's own list that the header names; `named`: the head of my
/// list it names, the newest if `None`.
pub(super) fn add_key(
    server: &Server,
    writer: &SigningKey,
    lists: &List,
    to: &str,
    seed: u8,
    theirs: Head,
    named: Option<Head>,
) -> Key {
    add_key_of(server, (OTHER_USER, writer, lists), to, seed, theirs, named)
}

/// [`add_key`] by either person of the chat.
fn add_key_of(
    server: &Server,
    (user, writer, lists): (&str, &SigningKey, &List),
    to: &str,
    seed: u8,
    theirs: Head,
    named: Option<Head>,
) -> Key {
    let mine = server.list(USER).unwrap();
    let mut step = 0u8;
    let mut random = move |out: &mut [u8]| {
        step = step.wrapping_add(1);
        out.fill(step);
        out[0] = seed;
    };
    let me = user_bytes(USER);
    let them = user_bytes(OTHER_USER);
    let chat = ChatId::new(uuid_of(CHAT));
    let members = [
        Member {
            user: me,
            head: named.unwrap_or_else(|| mine.head()),
        },
        Member {
            user: them,
            head: theirs,
        },
    ];
    let (key, bytes) = Header::create(
        &mut random,
        writer,
        user_bytes(user),
        chat,
        (1, Hash([7; 32])),
        members,
        &[],
    )
    .unwrap();
    let outer = Header::read_outer(&bytes).unwrap();
    let context = HeaderContext {
        key_ref: outer.key_ref(),
        chat,
        people: [me, them],
        me,
        lists: &[lists],
    };
    let header = Header::read_with_unknown_head(&bytes, &context).unwrap();
    let device = semaphore_e2ee::DeviceId::new(uuid_of(to));
    let sealed = seal_outer(&mut random, &outer, &key, &mine, device).unwrap();
    let key_ref = base64url(outer.key_ref().as_bytes());
    server.rows.lock().unwrap().keys.push(FakeKey {
        key_ref: key_ref.clone(),
        header: base64url(&bytes),
        seals: HashMap::from([(to.to_owned(), base64url(&sealed))]),
    });
    Key {
        header,
        key,
        key_ref,
    }
}

/// A sealed row as the server gives it.
pub(super) fn row(
    writer: &SigningKey,
    key: &Key,
    n: u32,
    revision: u32,
    body: Body,
) -> wire::MessageDto {
    let id = message_id(n);
    let sealed = seal_message(
        &mut |out: &mut [u8]| out.fill(revision as u8 + 1),
        writer,
        &key.header,
        &key.key,
        MessageId::new(uuid_of(&id)),
        revision,
        &Content::Message(body),
    )
    .unwrap();
    let mut json = message_json(&id, OTHER_USER, STAND_IN);
    json["channelId"] = Value::Null;
    json["directMessageGroupId"] = json!(CHAT);
    json["revision"] = json!(revision);
    json["sealed"] = json!(base64url(&sealed));
    serde_json::from_value(json).unwrap()
}

pub(super) fn says(text: &str) -> Body {
    Body {
        spans: vec![plain(text)],
        ..Body::default()
    }
}

pub(super) fn open(text: &str) -> E2eeRow {
    E2eeRow::Open {
        text: text.into(),
        author: OTHER_USER.into(),
        revision: 0,
        reply_to: None,
        files: 0,
        removed_device: false,
        newer_waits: false,
    }
}

pub(super) const WAITING: E2eeRow = E2eeRow::Closed(Closed::Waiting);
const DAMAGED: E2eeRow = E2eeRow::Closed(Closed::Damaged);
const TOO_NEW: E2eeRow = E2eeRow::Closed(Closed::TooNew);

pub(super) fn dms(with: &str) -> Value {
    let member = |user: &str| {
        json!({
            "id": format!("m-{user}"), "userId": user, "joinedAt": "2026-09-22T18:00:00.000Z",
            "user": { "id": user, "username": "someone", "displayName": null, "avatarUrl": null },
        })
    };
    let chat = |id: &str| {
        json!({
            "id": id, "name": null, "isGroup": false, "createdAt": "2026-09-20T10:00:00.000Z",
            "members": [member("me"), member(USER), member(with)], "lastMessage": null,
        })
    };
    json!([chat(CHAT), chat(OTHER_CHAT)])
}

/// The fake backend's signed-in user is "me", which is no DM member the engine knows.
pub(super) fn without_me(mut chats: Value) -> Value {
    for chat in chats.as_array_mut().unwrap() {
        chat["members"].as_array_mut().unwrap().remove(1);
    }
    chats
}

/// My phone, listed, and a friend with a list on the server. The chat is in my list of chats.
struct World {
    server: Arc<Server>,
    phone: Phone,
    friend: Friend,
    driven: JoinHandle<()>,
    /// What was typed into sealed messages.
    typed: Mutex<BTreeSet<String>>,
}

impl World {
    async fn new() -> Self {
        capture_log();
        let server = server();
        let phone = Phone::start(&server, &Store::new(&server), SID).await;
        phone.phase(E2eePhase::Listed).await;
        let friend = Friend::new();
        server.put_list(OTHER_USER, &friend.list);
        phone
            .rig
            .backend
            .w2
            .answer("dms", without_me(dms(OTHER_USER)));
        let core = phone.rig.core.clone();
        let driven = tokio::spawn(async move { core.drive().await });
        hours().await;
        Self {
            server,
            phone,
            friend,
            driven,
            typed: Mutex::default(),
        }
    }

    fn me(&self) -> String {
        self.phone.rig.core.e2ee().device_id.unwrap()
    }

    fn key(&self, seed: u8) -> Key {
        add_key(
            &self.server,
            &self.friend.sign,
            &self.friend.list,
            &self.me(),
            seed,
            self.friend.list.head(),
            None,
        )
    }

    fn row(&self, key: &Key, n: u32, revision: u32, body: Body) -> wire::MessageDto {
        let words = body.spans.iter().filter_map(|span| span.text.clone());
        self.typed.lock().unwrap().extend(words);
        row(&self.friend.sign, key, n, revision, body)
    }

    fn take(&self, rows: &[&wire::MessageDto]) {
        let rows: Vec<wire::MessageDto> = rows.iter().map(|row| (*row).clone()).collect();
        self.phone.rig.core.e2ee_take_rows(&rows);
    }

    fn shows(&self, row: &wire::MessageDto) -> E2eeRow {
        self.phone.rig.core.e2ee_row(row)
    }

    async fn taken(&self, row: &wire::MessageDto) -> E2eeRow {
        self.take(&[row]);
        hours().await;
        self.shows(row)
    }

    /// Nothing typed is in a request, in the state file, among the secrets, in the log or in
    /// what the apps were told.
    fn nothing_typed_left_memory(&self) {
        let disk = self.phone.store.disk();
        let kept: Vec<String> = journal(&self.server)
            .into_iter()
            .chain(disk.files.values().cloned())
            .chain(disk.secrets.values().cloned())
            .chain(LOGGED.0.lock().unwrap().clone())
            .chain([format!("{:?}", self.phone.rig.events.0.lock().unwrap())])
            .collect();
        for word in self.typed.lock().unwrap().iter() {
            assert!(!kept.iter().any(|line| line.contains(word)), "{word}");
        }
    }

    async fn stop(self) {
        self.nothing_typed_left_memory();
        self.driven.abort();
        self.phone.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_sealed_message_waits_and_then_opens() {
    let world = World::new().await;
    let key = world.key(1);
    let reply = message_id(99);
    let body = Body {
        reply_to: Some(MessageId::new(uuid_of(&reply))),
        ..says("a quince jam")
    };
    let first = world.row(&key, 1, 0, body);
    assert_eq!(world.shows(&first), WAITING, "never the stand-in");

    world.server.hold("keys");
    world.take(&[&first]);
    until("asked", || world.server.count("keys") == 1).await;
    assert_eq!(world.shows(&first), WAITING);
    world.server.release("keys");
    hours().await;
    let mut expected = open("a quince jam");
    if let E2eeRow::Open { reply_to, .. } = &mut expected {
        *reply_to = Some(reply);
    }
    assert!(world.shows(&first) == expected, "{:?}", world.shows(&first));
    // The friend's list was read once for the header, and the rules heard the record.
    assert_eq!(world.server.count("lists"), 1);
    assert!(state_of(&world.phone.store)["chats"][CHAT].is_object());

    // With the key known, the next one opens at once.
    let next = world.row(&key, 2, 0, says("more jam"));
    world.take(&[&next]);
    assert!(world.shows(&next) == open("more jam"));
    assert_eq!(world.server.count("keys"), 1);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn many_keys_are_asked_for_in_requests_of_a_hundred() {
    let world = World::new().await;
    let rows: Vec<wire::MessageDto> = (0..150)
        .map(|n| {
            let key = world.key(u8::try_from(n).unwrap());
            world.row(&key, n, 0, says("one of many"))
        })
        .collect();
    world.take(&rows.iter().collect::<Vec<_>>());
    hours().await;
    assert!(
        rows.iter()
            .all(|row| world.shows(row) == open("one of many"))
    );
    assert_eq!(world.server.rows.lock().unwrap().most_read, 100);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn what_is_opened_stands_against_a_readable_and_an_older_copy() {
    let world = World::new().await;
    let key = world.key(1);
    let old = world.row(&key, 1, 0, says("first words"));
    let new = world.row(&key, 1, 1, says("second words"));
    world.take(&[&new]);
    hours().await;
    let second = world.shows(&new);
    assert!(matches!(&second, E2eeRow::Open { text, revision: 1, .. } if text == "second words"));

    assert!(world.taken(&old).await == second, "a lower revision");
    let mut readable = old.clone();
    readable.sealed = None;
    readable.spans = message("x", OTHER_USER, "forged").spans;
    assert!(world.taken(&readable).await == second, "a readable copy");

    let mut deleted = new.clone();
    deleted.deleted_at = Some(deleted.sent_at);
    assert_eq!(world.shows(&deleted), E2eeRow::Deleted);
    world.take(&[&deleted]);
    assert_eq!(world.shows(&new), WAITING, "nothing of it is kept");
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_newer_revision_that_cannot_be_opened_keeps_the_old_text() {
    let world = World::new().await;
    let key = world.key(1);
    let old = world.row(&key, 1, 0, says("first words"));
    assert!(world.taken(&old).await == open("first words"));
    let unknown = world.key(2);
    let new = world.row(&unknown, 1, 1, says("second words"));
    world.server.rows.lock().unwrap().keys.pop();
    let shown = world.taken(&new).await;
    assert!(
        matches!(&shown, E2eeRow::Open { text, newer_waits: true, .. } if text == "first words"),
        "{shown:?}"
    );
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_row_that_is_not_what_was_sealed_does_not_open() {
    let world = World::new().await;
    let key = world.key(1);
    type Spoil = fn(&mut wire::MessageDto);
    let wrong: [(Spoil, E2eeRow); 4] = [
        (|row| row.author_id = Some(USER.into()), DAMAGED),
        (|row| row.revision = Some(9), DAMAGED),
        (
            |row| row.direct_message_group_id = Some(OTHER_CHAT.into()),
            DAMAGED,
        ),
        (|row| row.channel_id = Some(CHANNEL.into()), DAMAGED),
    ];
    // Each with the good row right after it: a claim that does not fit holds nothing off.
    for (n, (spoil, shown)) in (1..).zip(wrong) {
        let good = world.row(&key, n, 0, says("greengage"));
        let mut bad = good.clone();
        spoil(&mut bad);
        assert_eq!(world.taken(&bad).await, shown, "{n}");
        assert!(world.taken(&good).await == open("greengage"), "{n}");
    }

    let good = world.row(&key, 10, 0, says("greengage"));
    let mut wrong_id = good.clone();
    wrong_id.id = message_id(11);
    assert_eq!(world.taken(&wrong_id).await, DAMAGED);

    let mut newer = good.clone();
    let mut bytes = from_base64url(newer.sealed.as_deref().unwrap())
        .unwrap()
        .to_vec();
    bytes[0] = 2;
    newer.sealed = Some(base64url(&bytes));
    assert_eq!(world.taken(&newer).await, TOO_NEW);
    assert!(world.taken(&good).await == open("greengage"));

    // Nor against an open one: it says nothing of a newer text, and the real edit is taken.
    let mut claimed = good.clone();
    claimed.revision = Some(9);
    assert!(world.taken(&claimed).await == open("greengage"));
    let edit = world.row(&key, 10, 1, says("damson"));
    let shown = world.taken(&edit).await;
    assert!(
        matches!(&shown, E2eeRow::Open { text, revision: 1, newer_waits: false, .. } if text == "damson"),
        "{shown:?}"
    );
    world.stop().await;
}

/// A row seen sealed stays so while its key is not here.
#[tokio::test(start_paused = true)]
async fn a_readable_copy_of_a_waiting_message_is_not_believed() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    world.server.rows.lock().unwrap().keys.clear();
    assert_eq!(world.taken(&first).await, WAITING);
    let mut readable = first.clone();
    readable.sealed = None;
    readable.spans = message("x", OTHER_USER, "forged").spans;
    assert_eq!(world.taken(&readable).await, WAITING);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn the_same_id_in_another_chat_is_another_row() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    world.server.hold("keys");
    world.take(&[&first]);
    until("asked", || world.server.count("keys") == 1).await;
    let mut elsewhere = first.clone();
    elsewhere.direct_message_group_id = Some(OTHER_CHAT.into());
    world.take(&[&elsewhere]);
    world.server.release("keys");
    hours().await;
    assert!(world.shows(&first) == open("greengage"));
    assert_eq!(world.shows(&elsewhere), DAMAGED);
    world.stop().await;
}

/// An edit by somebody else than the author shown does not replace the text.
#[tokio::test(start_paused = true)]
async fn an_edit_by_another_author_is_not_shown() {
    let world = World::new().await;
    let theirs = world.key(1);
    let first = world.row(&theirs, 1, 0, says("greengage"));
    assert!(world.taken(&first).await == open("greengage"));

    let secret = world.phone.store.secret().unwrap();
    let seed = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
    let sign = SigningKey::from_seed(seed[..32].try_into().unwrap());
    let mine = world.server.list(USER).unwrap();
    let key = add_key_of(
        &world.server,
        (USER, &sign, &mine),
        &world.me(),
        2,
        world.friend.list.head(),
        None,
    );
    let mut edit = row(&sign, &key, 1, 1, says("damson"));
    edit.author_id = Some(USER.into());
    let shown = world.taken(&edit).await;
    assert!(
        matches!(&shown, E2eeRow::Open { text, author, newer_waits: false, .. }
            if text == "greengage" && author == OTHER_USER),
        "{shown:?}"
    );
    world.stop().await;
}

/// The account was deleted: the row names nobody, and the sealed bytes say who wrote.
#[tokio::test(start_paused = true)]
async fn a_message_of_a_deleted_account_opens() {
    let world = World::new().await;
    let key = world.key(1);
    let mut first = world.row(&key, 1, 0, says("greengage"));
    first.author_id = None;
    assert!(world.taken(&first).await == open("greengage"));
    world.stop().await;
}

/// The friend's lists could not be read: they are read again, without anything new.
#[tokio::test(start_paused = true)]
async fn a_lost_reading_of_the_writers_lists_is_made_again() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    world.server.lose("lists", 2);
    assert!(
        world.taken(&first).await == open("greengage"),
        "{:?}",
        world.shows(&first)
    );
    assert_eq!(world.server.count("lists"), 3);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn with_the_setting_off_a_sealed_row_asks_nothing() {
    capture_log();
    let server = server();
    *server.setting.lock().unwrap() = Some(false);
    let phone = Phone::start(&server, &Store::new(&server), SID).await;
    hours().await;
    let mut json = message_json(&message_id(1), OTHER_USER, STAND_IN);
    json["channelId"] = Value::Null;
    json["directMessageGroupId"] = json!(CHAT);
    json["sealed"] = json!("AAAA");
    let sealed: wire::MessageDto = serde_json::from_value(json).unwrap();
    phone.rig.core.e2ee_take_rows(std::slice::from_ref(&sealed));
    hours().await;
    assert_eq!(server.calls(), 0, "{:?}", journal(&server));
    assert_eq!(server.count("keys"), 0);
    assert!(phone.store.file().is_none());
    phone.stop().await;
}

/// This device is removed: what it holds a key for opens no more.
#[tokio::test(start_paused = true)]
async fn a_removed_device_opens_nothing_more() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    assert!(world.taken(&first).await == open("greengage"));

    let secret = world.phone.store.secret().unwrap();
    let seed = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
    let sign = SigningKey::from_seed(seed[..32].try_into().unwrap());
    let mut list = world.server.list(USER).unwrap();
    let subject = list.active()[0];
    list.append_remove(&sign, subject, &[]).unwrap();
    world.server.put_list(USER, &list);
    world.phone.nudge();
    world
        .phone
        .phase(E2eePhase::Stopped(E2eeStopped::Removed))
        .await;
    hours().await;
    let next = world.row(&key, 2, 0, says("medlar"));
    world.take(&[&next]);
    assert_eq!(world.shows(&next), WAITING);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_row_of_another_chat_says_nothing_of_this_chats_key() {
    let world = World::new().await;
    let key = world.key(1);
    let good = world.row(&key, 1, 0, says("greengage"));
    let mut elsewhere = good.clone();
    elsewhere.id = message_id(2);
    elsewhere.direct_message_group_id = Some(OTHER_CHAT.into());
    // Made to read as a row of the other chat, so that its key is asked for there too.
    let mut bytes = from_base64url(elsewhere.sealed.as_deref().unwrap())
        .unwrap()
        .to_vec();
    bytes[3..19].copy_from_slice(&uuid_of(OTHER_CHAT));
    bytes[51..67].copy_from_slice(&uuid_of(&elsewhere.id));
    elsewhere.sealed = Some(base64url(&bytes));
    world.take(&[&elsewhere]);
    hours().await;
    assert!(world.taken(&good).await == open("greengage"));
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_key_the_server_does_not_give_is_waited_for_until_something_is_new() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    let held = world.server.rows.lock().unwrap().keys.pop().unwrap();
    assert_eq!(world.taken(&first).await, WAITING);
    let asked = world.server.count("keys");
    hours().await;
    assert_eq!(world.server.count("keys"), asked, "never by a timer");

    world.server.rows.lock().unwrap().keys.push(held.clone());
    world.phone.nudge();
    hours().await;
    assert!(world.shows(&first) == open("greengage"));
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn try_again_asks_for_the_key_anew() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    let good = world.server.rows.lock().unwrap().keys[0].clone();
    world.server.rows.lock().unwrap().keys[0].header = "AAAA".into();
    let shown = world.taken(&first).await;
    assert_eq!(shown, TOO_NEW);
    world.server.rows.lock().unwrap().keys[0] = good;
    // Nothing new by itself asks about a key that is closed for good.
    world.phone.nudge();
    hours().await;
    assert_eq!(world.shows(&first), TOO_NEW);
    world.phone.rig.core.e2ee_open_again(&first.id);
    hours().await;
    assert!(world.shows(&first) == open("greengage"));
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_lost_request_for_keys_is_made_again() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    world.server.lose("keys", 1);
    assert!(world.taken(&first).await == open("greengage"));
    assert_eq!(world.server.count("keys"), 2);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_seal_that_does_not_open_is_deleted_once() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    let me = world.me();
    let bad = base64url(&[1; 81]);
    world.server.rows.lock().unwrap().keys[0]
        .seals
        .insert(me.clone(), bad.clone());
    assert_eq!(world.taken(&first).await, WAITING);
    assert_eq!(world.server.count("delete_seal"), 1);
    assert!(world.server.rows.lock().unwrap().keys[0].seals.is_empty());

    // The very same seal again is not reported again.
    world.server.rows.lock().unwrap().keys[0]
        .seals
        .insert(me, bad);
    world.phone.nudge();
    hours().await;
    assert_eq!(world.server.count("delete_seal"), 1);
    assert_eq!(
        state_of(&world.phone.store)["own"]["bad_seals"][&key.key_ref],
        1
    );
    world.stop().await;
}

/// The friend's list with a second device on it, and that device's key.
fn with_second_device(friend: &Friend) -> (List, SigningKey) {
    let seal = SealSecret::from_bytes(&[6; 32]).public();
    let second = SigningKey::from_seed(&[5; 32]);
    let mut longer = friend.list.clone();
    let subject = Subject {
        sign: second.public(),
        seal,
        role: Role::App,
    };
    let them = user_bytes(OTHER_USER);
    let consent = second.consent(them, longer.identity(), Role::App, &seal);
    longer
        .append_add(&friend.sign, subject, consent, &[])
        .unwrap();
    (longer, second)
}

impl World {
    /// The server shows another list of the friend's.
    async fn friends_list_is(&self, list: &List) {
        self.server.put_list(OTHER_USER, list);
        let changed = event("e2eeListChanged", json!({ "userId": OTHER_USER }));
        self.phone.rig.core.ingest(changed);
        hours().await;
    }
}

/// A header names a head of the friend's list that the server has not shown yet: its record is
/// taken, and it opens nothing until the list has that head.
#[tokio::test(start_paused = true)]
async fn a_header_ahead_of_its_writers_list_opens_once_the_list_is_here() {
    let world = World::new().await;
    let (longer, _) = with_second_device(&world.friend);
    let key = add_key(
        &world.server,
        &world.friend.sign,
        &world.friend.list,
        &world.me(),
        1,
        longer.head(),
        None,
    );
    let first = world.row(&key, 1, 0, says("greengage"));
    assert_eq!(world.taken(&first).await, WAITING);
    let state = state_of(&world.phone.store);
    assert!(state["chats"][CHAT]["named"].is_object(), "the record");

    world.friends_list_is(&longer).await;
    assert!(
        world.shows(&first) == open("greengage"),
        "{:?}",
        world.shows(&first)
    );
    world.stop().await;
}

/// The heads such a header names count only once its writer's list is here: it is kept, and
/// given to the rules again then, also if the server does not give the key again.
#[tokio::test(start_paused = true)]
async fn a_header_ahead_of_its_writers_list_is_given_to_the_rules_again() {
    let world = World::new().await;
    let (longer, _) = with_second_device(&world.friend);
    let mine = world.server.list(USER).unwrap().head();
    let ahead = Head {
        number: mine.number + 1,
        hash: Hash([4; 32]),
        ..mine
    };
    let key = add_key(
        &world.server,
        &world.friend.sign,
        &world.friend.list,
        &world.me(),
        1,
        longer.head(),
        Some(ahead),
    );
    let first = world.row(&key, 1, 0, says("greengage"));
    assert_eq!(world.taken(&first).await, WAITING);
    let claims = || state_of(&world.phone.store)["people"][USER]["claims"].clone();
    assert!(
        claims().as_array().is_none_or(Vec::is_empty),
        "{}",
        claims()
    );

    world.server.rows.lock().unwrap().keys.clear();
    world.friends_list_is(&longer).await;
    assert_eq!(claims().as_array().map(Vec::len), Some(1), "{}", claims());
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_message_of_a_removed_device_says_so() {
    let world = World::new().await;
    let (mut list, second) = with_second_device(&world.friend);
    world.server.put_list(OTHER_USER, &list);
    let key = add_key(
        &world.server,
        &second,
        &list,
        &world.me(),
        1,
        list.head(),
        None,
    );
    let first = row(&second, &key, 1, 0, says("greengage"));
    assert!(world.taken(&first).await == open("greengage"));

    let subject = list.active()[1];
    list.append_remove(&world.friend.sign, subject, &[])
        .unwrap();
    world.friends_list_is(&list).await;
    let shown = world.shows(&first);
    assert!(
        matches!(
            shown,
            E2eeRow::Open {
                removed_device: true,
                ..
            }
        ),
        "{shown:?}"
    );
    world.stop().await;
}

/// The rules hold the chat with one person and the list of chats names another: nothing opens.
#[tokio::test(start_paused = true)]
async fn a_chat_the_list_names_someone_else_for_opens_nothing_more() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    assert!(world.taken(&first).await == open("greengage"));

    let chats = without_me(dms("0c0c0c0c-0000-4000-8000-000000000003"));
    world.phone.rig.backend.w2.answer("dms", chats);
    // A message of a chat the list does not have: it is read again.
    let mut unknown = message_json(&message_id(50), OTHER_USER, "hi");
    unknown["channelId"] = Value::Null;
    unknown["directMessageGroupId"] = json!("05050505-0505-4505-8505-050505050505");
    world
        .phone
        .rig
        .core
        .ingest(event("newDirectMessage", json!({ "message": unknown })));
    world.phone.rig.core.dm_list();
    hours().await;
    let next = world.key(2);
    let second = world.row(&next, 2, 0, says("medlar"));
    assert_eq!(world.taken(&second).await, WAITING);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn signed_out_nothing_is_left() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    assert!(world.taken(&first).await == open("greengage"));
    world.phone.rig.core.ingest(RealtimeEvent::AuthLost {
        reason: Some("SESSION_REVOKED".into()),
    });
    assert_eq!(world.shows(&first), WAITING);
    let again = world.row(&key, 2, 0, says("medlar"));
    world.take(&[&again]);
    assert_eq!(world.shows(&again), WAITING, "no key is kept either");
    world.stop().await;
}

#[test]
fn a_stand_in_without_its_bytes_is_never_shown() {
    let rig = Rig::new();
    let row = message(&message_id(1), OTHER_USER, STAND_IN);
    let mut in_a_dm = row.clone();
    in_a_dm.channel_id = None;
    in_a_dm.direct_message_group_id = Some(CHAT.into());
    assert_eq!(rig.core.e2ee_row(&in_a_dm), WAITING);
    // A channel has no sealed messages: there somebody typed these words.
    assert_eq!(rig.core.e2ee_row(&row), E2eeRow::Plain(STAND_IN.into()));
}

/// A header that waits for its writer's head is not told to the rules again each time its key is
/// asked for: what a tap decided since stands.
#[tokio::test(start_paused = true)]
async fn a_header_that_waits_for_its_head_is_told_to_the_rules_once() {
    let world = World::new().await;
    let (longer, _) = with_second_device(&world.friend);
    let key = add_key(
        &world.server,
        &world.friend.sign,
        &world.friend.list,
        &world.me(),
        1,
        longer.head(),
        None,
    );
    let first = world.row(&key, 1, 0, says("greengage"));
    assert_eq!(world.taken(&first).await, WAITING);
    let saved = || state_of(&world.phone.store)["saves"].as_u64().unwrap();
    // What a nudge saves by itself: the server gives no key, so nothing is told.
    let held = std::mem::take(&mut world.server.rows.lock().unwrap().keys);
    let nudged = async || {
        let before = saved();
        world.phone.nudge();
        hours().await;
        saved() - before
    };
    nudged().await;
    let without = nudged().await;
    world.server.rows.lock().unwrap().keys = held;
    // With the key asked for again, the writer's lists are read too, and stored.
    let asked = (world.server.count("keys"), world.server.count("lists"));
    let saves = nudged().await;
    let lists = (world.server.count("lists") - asked.1) as u64;
    assert!(world.server.count("keys") > asked.0, "asked again");
    assert_eq!(saves, without + lists, "the header is not told again");
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_header_is_given_again_after_a_save_that_failed() {
    let world = World::new().await;
    let (longer, _) = with_second_device(&world.friend);
    let mine = world.server.list(USER).unwrap().head();
    let ahead = Head {
        number: mine.number + 1,
        hash: Hash([4; 32]),
        ..mine
    };
    let key = add_key(
        &world.server,
        &world.friend.sign,
        &world.friend.list,
        &world.me(),
        1,
        longer.head(),
        Some(ahead),
    );
    let first = world.row(&key, 1, 0, says("greengage"));
    assert_eq!(world.taken(&first).await, WAITING);
    world.server.rows.lock().unwrap().keys.clear();
    world.phone.store.disk().fail_claim = Some(USER);
    world.friends_list_is(&longer).await;
    assert!(
        world.phone.store.disk().fail_claim.is_none(),
        "the save did fail"
    );
    let claims = state_of(&world.phone.store)["people"][USER]["claims"].clone();
    assert_eq!(claims.as_array().map(Vec::len), Some(1), "{claims}");
    world.stop().await;
}

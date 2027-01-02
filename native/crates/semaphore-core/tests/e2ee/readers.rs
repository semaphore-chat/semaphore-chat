//! Every place that reads a message's text reads the opened one.

use semaphore_core::model::{MessageDraft, SearchScope, ViewKey};
use semaphore_e2ee::{FileId, FileKey, FileRef};

use super::*;

fn dm(chat: &str) -> Conversation {
    Conversation::DirectMessage { id: chat.into() }
}

fn a_file() -> FileRef {
    FileRef {
        id: FileId([7; 16]),
        key: serde_json::from_value::<FileKey>(Value::from("A".repeat(43))).unwrap(),
        hash: Hash([6; 32]),
        name: "n".into(),
        mime: "image/png".into(),
        size: 1,
        width: None,
        height: None,
        thumb: None,
    }
}

fn replying(text: &str, to: u32) -> Body {
    Body {
        reply_to: Some(MessageId::new(uuid_of(&message_id(to)))),
        ..says(text)
    }
}

/// The quote a row shows: its text, and whether it stands for one that isn't open.
fn quote(row: &MessageRow) -> (String, bool) {
    let quote = row.reply_to.as_ref().expect("a quote");
    (quote.text.clone(), quote.closed)
}

const UNOPENED: &str = "Encrypted message";

impl World {
    /// The server's history of the chat, newest first.
    fn history(&self, rows: Vec<wire::MessageDto>) {
        let backend = &self.phone.rig.backend;
        backend.messages.lock().unwrap().insert(CHAT.into(), rows);
    }

    /// Whether any list was told of a row that was waiting, since `from`.
    fn showed_waiting(&self, from: usize) -> bool {
        self.sync();
        let printed = self.printed.lock().unwrap();
        printed[from..].iter().any(|e| e.contains("state: Waiting"))
    }

    fn printed_so_far(&self) -> usize {
        self.sync();
        self.printed.lock().unwrap().len()
    }

    fn texts(&self) -> Vec<String> {
        let rows = self.listed(&dm(CHAT));
        rows.into_iter().map(|row| row.display).collect()
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_opens_with_its_rows_open() {
    let world = World::new().await;
    let key = world.key(1);
    world.history(vec![world.row(&key, 1, 0, says("greengage"))]);
    world.watch(dm(CHAT)).await;
    assert_eq!(world.texts(), ["greengage"]);
    assert!(!world.showed_waiting(0));
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_page_comes_after_a_while_without_its_keys() {
    let world = World::new().await;
    let key = world.key(1);
    world.history(vec![world.row(&key, 1, 0, says("greengage"))]);
    world.server.hold("keys");
    let start = tokio::time::Instant::now();
    world.watch(dm(CHAT)).await;
    let waited = start.elapsed();
    assert!(
        waited >= Duration::from_millis(1500) && waited < Duration::from_secs(2),
        "{waited:?}"
    );
    assert_eq!(world.texts(), [UNOPENED]);
    world.server.release("keys");
    hours().await;
    assert_eq!(world.texts(), ["greengage"]);
    world.stop().await;
}

/// Each page brings a key of its own, so that a page that didn't wait would show it waiting.
#[tokio::test(start_paused = true)]
async fn older_newer_and_missed_rows_arrive_open() {
    let world = World::new().await;
    let keys: Vec<Key> = (1..=4).map(|seed| world.key(seed)).collect();
    // Newest first: rows 60 down to 1, each block of rows with its key.
    let key_of = |n: u32| &keys[((n - 1) / 20) as usize];
    let row = |n: u32| world.row(key_of(n), n, 0, says(&format!("word {n}")));
    let rows: Vec<wire::MessageDto> = (1..=60).rev().map(row).collect();
    world.history(rows.clone());
    let core = world.phone.rig.core.clone();

    // Around an old row, then newer ones, then older ones.
    core.open_conversation_at(dm(CHAT), message_id(10))
        .await
        .unwrap();
    assert!(world.texts().contains(&"word 10".to_owned()));
    core.load_newer(dm(CHAT)).await.unwrap();
    assert!(
        world.texts().contains(&"word 45".to_owned()),
        "{:?}",
        world.texts()
    );
    assert!(!world.showed_waiting(0));

    core.jump_to_present(dm(CHAT)).await.unwrap();
    while !world.texts().contains(&"word 1".to_owned()) {
        core.load_older(dm(CHAT)).await.unwrap();
    }
    assert!(!world.showed_waiting(0), "{:?}", world.texts());

    // Missed while away.
    let late = world.key(5);
    let missed = world.row(&late, 61, 0, says("word 61"));
    let mut newer = rows;
    newer.insert(0, missed);
    world.history(newer);
    let from = world.printed_so_far();
    core.ingest(dropped());
    core.ingest(connected());
    core.ingest(subscribed());
    hours().await;
    assert!(
        world.texts().contains(&"word 61".to_owned()),
        "{:?}",
        world.texts()
    );
    assert!(!world.showed_waiting(from));
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_quote_is_of_the_loaded_message() {
    let world = World::new().await;
    let key = world.key(1);
    let parent = world.row(&key, 1, 0, says("greengage"));
    let mut child = world.row(&key, 100, 0, replying("medlar", 1));
    // What the server says a sealed message answers is not used.
    child.reply_to = serde_json::from_value(json!({
        "id": message_id(1), "authorId": USER, "sentAt": "2026-09-22T18:00:00.000Z",
        "deletedAt": null, "spans": [{ "type": "PLAINTEXT", "text": "forged" }],
    }))
    .unwrap();
    let filler = (2..40).rev().map(|n| world.row(&key, n, 0, says("filler")));
    let mut rows = vec![child.clone()];
    rows.extend(filler);
    rows.push(parent.clone());
    world.history(rows);
    world.watch(dm(CHAT)).await;
    // Everything else about the row has settled, so that only what happens next redraws it.
    hours().await;
    let row = world.row_of(&child);
    assert_eq!(quote(&row), (UNOPENED.to_owned(), true));
    assert_eq!(row.reply_to.unwrap().author_name, "");

    // Its page arrives.
    world.phone.rig.core.load_older(dm(CHAT)).await.unwrap();
    let row = world.row_of(&child);
    assert_eq!(quote(&row), ("greengage".to_owned(), false));
    assert_eq!(row.reply_to.unwrap().author.id, OTHER_USER);

    // A readable message that quotes it, and one the server quotes with the stand-in.
    let mut readable = child.clone();
    readable.id = message_id(101);
    readable.sealed = None;
    readable.spans = message("x", OTHER_USER, "plain answer").spans;
    readable.reply_to.as_mut().unwrap().spans = message("x", OTHER_USER, STAND_IN).spans;
    world.take(&[&readable]).await;
    assert_eq!(
        quote(&world.row_of(&readable)),
        ("greengage".to_owned(), false)
    );

    // Edited, then deleted.
    let edited = world.row(&key, 1, 1, says("damson"));
    world.take(&[&edited]).await;
    assert_eq!(quote(&world.row_of(&child)).0, "damson");
    assert_eq!(quote(&world.row_of(&readable)).0, "damson");
    hours().await;
    world.phone.rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": message_id(1), "directMessageGroupId": CHAT }),
    ));
    hours().await;
    assert_eq!(quote(&world.row_of(&child)), (UNOPENED.to_owned(), true));
    assert_eq!(quote(&world.row_of(&readable)), (UNOPENED.to_owned(), true));
    world.stop().await;
}

/// The quote's message opens after the row that quotes it is on screen.
#[tokio::test(start_paused = true)]
async fn a_quote_opens_when_its_message_does() {
    let world = World::new().await;
    let (first, second) = (world.key(1), world.key(2));
    let parent = world.row(&second, 1, 0, says("greengage"));
    let child = world.row(&first, 2, 0, replying("medlar", 1));
    assert!(matches!(world.taken(&child).await, Shown::Open { .. }));
    let held = world.server.rows.lock().unwrap().keys.pop().unwrap();
    assert_eq!(world.taken(&parent).await, WAITING);
    assert_eq!(quote(&world.row_of(&child)), (UNOPENED.to_owned(), true));
    world.server.rows.lock().unwrap().keys.push(held);
    world.phone.nudge();
    hours().await;
    assert_eq!(
        quote(&world.row_of(&child)),
        ("greengage".to_owned(), false)
    );
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn nothing_the_server_says_beside_a_sealed_message_is_shown() {
    let world = World::new().await;
    let key = world.key(1);
    let body = Body {
        files: vec![a_file()],
        ..Body::default()
    };
    let mut first = world.row(&key, 1, 0, body);
    let file = json!({ "id": "f", "filename": "seen.png", "mimeType": "image/png", "size": 1,
        "fileType": "IMAGE", "createdAt": "2026-09-22T18:00:00.000Z", "hasThumbnail": false });
    first.attachments = vec![serde_json::from_value(file).unwrap()];
    first.pending_attachments = Some(3);
    first.link_previews = Some(
        serde_json::from_value(json!([{ "url": "https://example.com", "title": "seen" }])).unwrap(),
    );
    first.webhook = Some(
        serde_json::from_value(json!({ "id": "w", "name": "seen", "avatarUrl": null })).unwrap(),
    );
    let closed = |row: &MessageRow| {
        assert!(row.attachments.is_empty() && row.link_previews.is_empty());
        assert!(row.webhook.is_none() && row.reply_to.is_none());
        assert_eq!(row.pending_attachments, 0);
    };
    world.server.hold("keys");
    world.take(&[&first]).await;
    closed(&world.row_of(&first));
    world.server.release("keys");
    hours().await;
    let row = world.row_of(&first);
    closed(&row);
    // Files and no words: the row says there is one.
    assert_eq!(row.display, "Attachment");
    let sealed = row.sealed.unwrap();
    assert_eq!(
        (sealed.text.as_deref(), sealed.files),
        (Some("Attachment"), 1)
    );
    world.stop().await;
}

fn listed_dms(last: &wire::MessageDto) -> Value {
    let mut chats = without_me(dms(OTHER_USER));
    chats[0]["lastMessage"] = json!({
        "id": last.id, "authorId": last.author_id, "sentAt": "2026-09-22T18:00:00.000Z",
        "spans": last.spans, "sealed": last.sealed, "revision": last.revision,
    });
    chats
}

impl World {
    fn preview(&self) -> (String, String) {
        let list = self.phone.rig.core.dm_list();
        let row = list.rows.iter().find(|row| row.id == CHAT).unwrap();
        let last = row.last_message.clone().unwrap();
        (last.author_id, last.text)
    }

    async fn list_says(&self, last: &wire::MessageDto) {
        let chats = listed_dms(last);
        self.phone.rig.backend.w2.answer("dms", chats);
        let key = semaphore_core::QueryKey::new(&["directMessagesControllerFindUserDmGroups"]);
        self.phone.rig.core.invalidate(&key);
        self.phone.rig.core.dm_list();
        hours().await;
    }
}

#[tokio::test(start_paused = true)]
async fn the_chat_list_shows_the_opened_text() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    let held = std::mem::take(&mut world.server.rows.lock().unwrap().keys);
    world.list_says(&first).await;
    assert_eq!(world.preview().1, UNOPENED);
    world.sync();
    world.server.rows.lock().unwrap().keys = held;
    world.phone.nudge();
    hours().await;
    assert_eq!(
        world.preview(),
        (OTHER_USER.to_owned(), "greengage".to_owned())
    );
    let told = world.sync().into_iter().any(|event| {
        matches!(
            event,
            CoreEvent::ViewChanged {
                view: ViewKey::DirectMessages
            }
        )
    });
    assert!(told);
    let listed = format!("{:?}", world.phone.rig.core.dm_list());
    world.printed.lock().unwrap().push(listed);

    // An edit: the server's spans are the same stand-in before and after.
    let edit = world.row(&key, 1, 1, says("damson"));
    let payload = json!({ "message": edit });
    world.phone.rig.core.ingest(event("updateMessage", payload));
    hours().await;
    assert_eq!(world.preview().1, "damson");

    let files = Body {
        files: vec![a_file()],
        ..Body::default()
    };
    let mut with_file = world.row(&key, 2, 0, files);
    with_file.sent_at = "2026-09-23T00:00:00Z".parse().unwrap();
    let payload = json!({ "message": with_file });
    world
        .phone
        .rig
        .core
        .ingest(event("newDirectMessage", payload));
    hours().await;
    assert_eq!(world.preview().1, "Sent an attachment");
    world.stop().await;
}

fn settings() -> Value {
    json!({
        "id": "s", "userId": "me", "desktopEnabled": true, "playSound": true, "soundType": "default",
        "doNotDisturb": false, "dndStartTime": null, "dndEndTime": null, "dndTimezone": null,
        "defaultChannelLevel": "mentions", "dmNotifications": true, "friendRequestNotifications": true,
        "createdAt": "2026-09-20T10:00:00.000Z", "updatedAt": "2026-09-20T10:00:00.000Z",
    })
}

fn notice(n: &str, message: &str, text: &str) -> Value {
    json!({
        "notificationId": n, "id": n, "userId": "me", "type": "DIRECT_MESSAGE", "messageId": message,
        "channelId": null, "communityId": null, "channelName": null, "directMessageGroupId": CHAT,
        "authorId": OTHER_USER, "parentMessageId": null, "read": false, "dismissed": false,
        "author": { "id": OTHER_USER, "username": "alice", "displayName": "Alice", "avatarUrl": null },
        "message": { "id": message, "spans": [{ "type": "PLAINTEXT", "text": text }],
            "channelId": null, "directMessageGroupId": CHAT },
        "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

#[tokio::test(start_paused = true)]
async fn a_notification_of_a_sealed_message_never_says_its_text() {
    let world = World::new().await;
    let w2 = &world.phone.rig.backend.w2;
    w2.answer("settings", settings());
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    // Open here, and known as sealed whatever the notification carries.
    assert!(world.taken(&first).await == open("greengage"));
    world.phone.rig.core.close_conversation(dm(CHAT));
    let notices = [
        notice("n-1", &message_id(1), "greengage as the server claims"),
        notice("n-2", &message_id(2), "New encrypted message"),
        notice("n-3", &message_id(3), STAND_IN),
    ];
    let rows: Vec<Value> = notices.to_vec();
    w2.answer(
        "notifications",
        json!({ "notifications": rows, "total": 3, "unreadCount": 3 }),
    );
    for op in ["GetSettings", "GetNotifications"] {
        let key = format!("notificationsController{op}");
        world
            .phone
            .rig
            .core
            .invalidate(&semaphore_core::QueryKey::new(&[&key]));
    }
    world.phone.rig.core.notifications();
    hours().await;
    let list = world.phone.rig.core.notifications();
    let previews: Vec<&str> = list.rows.iter().map(|row| row.preview.as_str()).collect();
    assert_eq!(previews, [UNOPENED; 3]);
    world.sync();
    let mut bodies = Vec::new();
    for (n, mut sent) in ["n-4", "n-5", "n-6"].into_iter().zip(notices) {
        sent["notificationId"] = json!(n);
        world.phone.rig.core.ingest(event("newNotification", sent));
        for raised in world.sync() {
            if let CoreEvent::Notify { notification } = raised {
                bodies.push(notification.body);
            }
        }
    }
    assert_eq!(bodies, ["New encrypted message"; 3]);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn only_an_open_message_has_a_draft_and_it_is_not_edited_unsealed() {
    let world = World::new().await;
    let secret = world.phone.store.secret().unwrap();
    let seed = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
    let sign = SigningKey::from_seed(seed[..32].try_into().unwrap());
    let mine = world.server.list(USER).unwrap();
    let head = world.friend.list.head();
    let key = add_key_of(
        &world.server,
        (USER, &sign, &mine),
        &world.me(),
        2,
        head,
        None,
    );
    let mut first = row(&sign, &key, 1, 0, says("greengage"));
    // The signed-in user of the fake backend.
    first.author_id = Some(USER.into());
    let core = world.phone.rig.core.clone();
    let held = std::mem::take(&mut world.server.rows.lock().unwrap().keys);
    assert_eq!(world.taken(&first).await, WAITING);
    assert!(core.edit_draft(first.id.clone()).is_none());

    world.server.rows.lock().unwrap().keys = held;
    world.phone.nudge();
    hours().await;
    let draft = core.edit_draft(first.id.clone()).unwrap();
    assert_eq!(draft.text, "greengage");
    // Printed, as a log would, it says none of it.
    world.printed.lock().unwrap().push(format!("{draft:?}"));
    // To core's own edit check the fake backend's user is "me": the row as that user's.
    let mut mine = first.clone();
    mine.author_id = Some("me".into());
    world.take(&[&mine]).await;
    let changed = MessageDraft {
        text: "damson".into(),
        ..MessageDraft::default()
    };
    assert!(
        core.edit_message(first.id.clone(), changed, None)
            .await
            .is_err()
    );
    assert!(world.shows(&first) != Shown::Plain("damson".into()));
    let sent = world
        .phone
        .rig
        .backend
        .actions
        .update_bodies
        .lock()
        .unwrap()
        .len();
    assert_eq!(sent, 0);
    assert!(
        !journal(&world.server)
            .iter()
            .any(|line| line.contains("damson"))
    );
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_search_result_shows_the_opened_text() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    let backend = &world.phone.rig.backend;
    *backend.reading.search_results.lock().unwrap() = vec![serde_json::to_value(&first).unwrap()];
    let scope = SearchScope::DirectMessage { id: CHAT.into() };
    let held = std::mem::take(&mut world.server.rows.lock().unwrap().keys);
    let core = world.phone.rig.core.clone();
    let hits = || core.search_results(scope.clone(), "read".into()).hits;
    hits();
    hours().await;
    assert_eq!(hits()[0].row.display, UNOPENED);
    world.server.rows.lock().unwrap().keys = held;
    world.phone.nudge();
    hours().await;
    hits();
    hours().await;
    assert_eq!(hits()[0].row.display, "greengage");
    world.stop().await;
}

impl World {
    /// How long opening the chat takes, and then reading its older page.
    async fn load_times(&self) -> (Duration, Duration) {
        let start = tokio::time::Instant::now();
        self.watch(dm(CHAT)).await;
        let open = start.elapsed();
        let start = tokio::time::Instant::now();
        let core = &self.phone.rig.core;
        core.load_older(dm(CHAT)).await.unwrap();
        (open, start.elapsed())
    }

    /// Two pages of sealed rows under one key, newest first.
    fn two_pages(&self, key: &Key) {
        let rows = (1..=100).rev();
        let rows = rows.map(|n| self.row(key, n, 0, says("greengage")));
        self.history(rows.collect());
    }

    fn signing_key(&self) -> SigningKey {
        let secret = self.phone.store.secret().unwrap();
        let seed = from_base64url(secret.split(';').nth(2).unwrap()).unwrap();
        SigningKey::from_seed(seed[..32].try_into().unwrap())
    }

    fn delete(&self, n: u32) {
        let payload = json!({
            "messageId": message_id(n), "directMessageGroupId": CHAT, "removal": "hard",
        });
        let core = &self.phone.rig.core;
        core.ingest(event("deleteMessage", payload));
    }
}

const AT_ONCE: Duration = Duration::from_millis(100);

fn waited_once(time: Duration) -> bool {
    time >= Duration::from_millis(1500) && time < Duration::from_millis(1700)
}

#[tokio::test(start_paused = true)]
async fn a_page_does_not_wait_with_encryption_switched_off() {
    let world = World::new().await;
    let key = world.key(1);
    *world.server.setting.lock().unwrap() = Some(false);
    world.phone.reconnect();
    hours().await;
    world.two_pages(&key);
    let (open, older) = world.load_times().await;
    assert!(open < AT_ONCE && older < AT_ONCE, "{open:?} {older:?}");
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_page_does_not_wait_on_a_removed_device() {
    let world = World::new().await;
    let sign = world.signing_key();
    let mut list = world.server.list(USER).unwrap();
    let subject = list.active()[0];
    list.append_remove(&sign, subject, &[]).unwrap();
    // Made while this device was still listed.
    let key = world.key(1);
    world.server.put_list(USER, &list);
    world.phone.nudge();
    let removed = E2eePhase::Stopped(E2eeStopped::Removed);
    world.phone.phase(removed).await;
    hours().await;
    world.two_pages(&key);
    let (open, older) = world.load_times().await;
    assert!(open < AT_ONCE && older < AT_ONCE, "{open:?} {older:?}");
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_page_does_not_wait_without_a_connection() {
    let world = World::new().await;
    let key = world.key(1);
    world.two_pages(&key);
    world.server.hold("keys");
    world.phone.rig.core.ingest(dropped());
    hours().await;
    let (open, older) = world.load_times().await;
    assert!(open < AT_ONCE && older < AT_ONCE, "{open:?} {older:?}");
    world.server.release("keys");
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_page_does_not_wait_while_the_request_for_keys_pauses_after_a_failure() {
    let world = World::new().await;
    let key = world.key(1);
    world.two_pages(&key);
    world.server.refuse("keys", 503, "BUSY");
    let (open, older) = world.load_times().await;
    assert!(open < AT_ONCE && older < AT_ONCE, "{open:?} {older:?}");
    world.stop().await;
}

/// A group has no other person whose key could be checked.
#[tokio::test(start_paused = true)]
async fn a_page_does_not_wait_for_a_key_whose_chat_can_not_be_settled() {
    let world = World::new().await;
    let mut chats = without_me(dms(OTHER_USER));
    chats[0]["isGroup"] = json!(true);
    world.phone.rig.backend.w2.answer("dms", chats);
    let key = world.key(1);
    world.two_pages(&key);
    world.phone.rig.core.dm_list();
    hours().await;
    let (open, older) = world.load_times().await;
    assert!(open < AT_ONCE && older < AT_ONCE, "{open:?} {older:?}");
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_key_waited_for_in_vain_is_not_waited_for_again() {
    let world = World::new().await;
    let key = world.key(1);
    world.two_pages(&key);
    world.server.hold("keys");
    let (open, older) = world.load_times().await;
    assert!(waited_once(open) && older < AT_ONCE, "{open:?} {older:?}");
    world.server.release("keys");
    hours().await;
    assert!(world.texts().iter().all(|text| text == "greengage"));
    world.stop().await;
}

/// A gap opens while an older page waits, and it is read again, with another key by then.
#[tokio::test(start_paused = true)]
async fn one_load_waits_once_however_often_it_reads() {
    let world = World::new().await;
    let (first, second) = (world.key(1), world.key(2));
    let readable = |n: u32| {
        let id = message_id(n);
        let mut row = world.row(&first, n, 0, says("durian"));
        row.sealed = None;
        row.spans = message(&id, OTHER_USER, "plain").spans;
        row
    };
    let pages = |key: &Key| {
        let newest = (76..=100).rev().map(readable);
        let older = (1..=75).rev();
        let older = older.map(|n| world.row(key, n, 0, says("greengage")));
        newest.chain(older).collect::<Vec<_>>()
    };
    world.history(pages(&first));
    world.watch(dm(CHAT)).await;
    world.server.hold("keys");
    let core = world.phone.rig.core.clone();
    let start = tokio::time::Instant::now();
    let older = tokio::spawn(async move { core.load_older(dm(CHAT)).await });
    tokio::time::sleep(Duration::from_millis(1000)).await;
    world.history(pages(&second));
    world.phone.rig.core.ingest(connected());
    older.await.unwrap().unwrap();
    assert!(waited_once(start.elapsed()), "{:?}", start.elapsed());
    world.server.release("keys");
    hours().await;
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_quote_of_a_row_a_resync_finds_gone_is_closed() {
    let world = World::new().await;
    let key = world.key(1);
    let parent = world.row(&key, 1, 0, says("greengage"));
    let child = world.row(&key, 2, 0, replying("medlar", 1));
    world.history(vec![child.clone(), parent]);
    world.watch(dm(CHAT)).await;
    hours().await;
    assert_eq!(quote(&world.row_of(&child)).0, "greengage");
    world.history(vec![child.clone()]);
    world.phone.reconnect();
    hours().await;
    assert_eq!(world.texts(), ["medlar"]);
    assert_eq!(quote(&world.row_of(&child)), (UNOPENED.to_owned(), true));
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_message_deleted_while_its_page_waits_is_not_opened() {
    let world = World::new().await;
    let key = world.key(1);
    world.history(vec![
        world.row(&key, 2, 0, says("medlar")),
        world.row(&key, 1, 0, says("greengage")),
    ]);
    world.server.hold("keys");
    let core = world.phone.rig.core.clone();
    let opening = tokio::spawn(async move { core.open_conversation(dm(CHAT)).await });
    tokio::time::sleep(Duration::from_millis(500)).await;
    world.delete(1);
    world.server.release("keys");
    opening.await.unwrap().unwrap();
    hours().await;
    assert_eq!(world.texts(), ["medlar"]);
    // A readable answer to it, as the server gives one: the quote says it was deleted.
    let mut answer = world.row(&key, 3, 0, says("durian"));
    answer.sealed = None;
    answer.spans = message("x", OTHER_USER, "plain answer").spans;
    answer.reply_to = serde_json::from_value(json!({
        "id": message_id(1), "authorId": OTHER_USER, "sentAt": "2026-09-22T18:00:00.000Z",
        "deletedAt": "2026-09-22T19:00:00.000Z", "spans": [],
    }))
    .unwrap();
    world.take(&[&answer]).await;
    let quote = world.row_of(&answer).reply_to.unwrap();
    assert!(quote.deleted && !quote.closed, "{quote:?}");
    world.stop().await;
}

fn general(name: &str) -> Value {
    json!({
        "id": CHANNEL, "name": name, "communityId": "comm", "type": "TEXT", "position": 0,
        "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

#[tokio::test(start_paused = true)]
async fn channel_mentions_in_an_opened_message_and_its_quote_follow_a_rename() {
    let world = World::new().await;
    let core = world.phone.rig.core.clone();
    *world.phone.rig.backend.channels.lock().unwrap() = vec![general("general")];
    let channels =
        semaphore_core::QueryKey::new(&["channelsControllerFindAllForCommunity", "comm"]);
    core.invalidate(&channels);
    hours().await;
    let key = world.key(1);
    let mention = Span {
        kind: "CHANNEL_MENTION".into(),
        channel_id: Some(CHANNEL.into()),
        ..Span::default()
    };
    let body = Body {
        spans: vec![mention],
        ..Body::default()
    };
    let parent = world.row(&key, 1, 0, body);
    let child = world.row(&key, 2, 0, replying("medlar", 1));
    world.take(&[&parent, &child]).await;
    hours().await;
    assert_eq!(world.row_of(&parent).display, "#general");
    assert_eq!(quote(&world.row_of(&child)).0, "#general");
    *world.phone.rig.backend.channels.lock().unwrap() = vec![general("renamed")];
    let payload = json!({ "communityId": "comm", "channel": general("renamed") });
    core.ingest(event("channelUpdated", payload));
    hours().await;
    assert_eq!(world.row_of(&parent).display, "#renamed");
    assert_eq!(quote(&world.row_of(&child)).0, "#renamed");
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_send_that_answers_a_sealed_message_quotes_what_was_opened() {
    let world = World::new().await;
    let key = world.key(1);
    let first = world.row(&key, 1, 0, says("greengage"));
    world.take(&[&first]).await;
    hours().await;
    let draft = MessageDraft {
        text: "medlar".into(),
        reply_to_message_id: Some(first.id.clone()),
        ..MessageDraft::default()
    };
    let core = &world.phone.rig.core;
    core.send_message(dm(CHAT), draft).await.unwrap();
    let rows = world.listed(&dm(CHAT));
    let pending = rows.iter().find(|row| row.display == "medlar").unwrap();
    assert_eq!(quote(pending), ("greengage".to_owned(), false));
    world.stop().await;
}

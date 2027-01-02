//! What a person writes into a DM, through the gate: every way out, blocked and let through, and
//! the moment at which it is asked.

use std::sync::atomic::Ordering;

use semaphore_core::model::{
    CaptureRequest, ClipDestination, ClipUpload, FileBody, MessageDraft, OutgoingFile,
    OutgoingState, ReplayMinutes, SendState,
};

use super::*;
use semaphore_e2ee::{Change, SealSecret, write_record};
use semaphore_wire::enums::ErrorCode;

const NOT_SENT: &str = "Couldn't send.";
const FILE_ENCRYPTED: &str = "Not sent. This chat is encrypted now.";
const GROUP: &str = "05050505-0505-4505-8505-050505050505";

/// The names of the calls that carry something into a DM.
const WAYS: [&str; 9] = [
    "emit_with_ack sendDirectMessage",
    "emit_with_ack sendThreadReply",
    "messages_controller_update",
    "messages_controller_add_attachment",
    "messages_controller_add_reaction",
    "share_clip",
    "capture",
    "register_clip",
    "file_upload_controller_upload_file",
];

fn dm() -> Conversation {
    Conversation::DirectMessage { id: CHAT.into() }
}

fn words(text: &str) -> MessageDraft {
    MessageDraft {
        text: text.into(),
        ..MessageDraft::default()
    }
}

fn with_file(text: &str) -> MessageDraft {
    MessageDraft {
        files: vec![OutgoingFile {
            name: "n.txt".into(),
            mime_type: "text/plain".into(),
            body: FileBody::Bytes(b"inside".to_vec()),
        }],
        ..words(text)
    }
}

/// A message of mine that is stored, in the chat.
fn mine(n: u32) -> wire::MessageDto {
    let mut json = message_json(&message_id(n), USER, "stored before");
    json["channelId"] = Value::Null;
    json["directMessageGroupId"] = json!(CHAT);
    serde_json::from_value(json).unwrap()
}

/// What left core since [`journal::start`], by way.
fn left() -> Vec<String> {
    let lines = common::journal::finish();
    common::journal::start();
    lines
        .iter()
        .filter_map(|line| {
            let call = serde_json::from_str::<Value>(line).ok()?["call"]
                .as_str()?
                .to_owned();
            WAYS.iter()
                .find(|way| call.contains(*way))
                .map(|way| (*way).to_owned())
        })
        .collect()
}

impl World {
    /// [`World::new`] with the server taking what goes on the socket.
    async fn writing() -> Self {
        let world = Self::new().await;
        world.socket();
        world.watch(dm()).await;
        hours().await;
        common::journal::start();
        world
    }

    /// A device of mine started on what is on `store`, connected, with the chat listed.
    async fn on(server: &Arc<Server>, store: &Store, sid: &str, dms_listed: Value) -> Self {
        capture_log();
        let friend = Friend::new();
        server.put_list(OTHER_USER, &friend.list);
        let phone = Phone::start(server, store, sid).await;
        phone.rig.backend.w2.answer("dms", dms_listed);
        let core = phone.rig.core.clone();
        let driven = tokio::spawn(async move { core.drive().await });
        let world = Self {
            server: server.clone(),
            phone,
            friend,
            driven,
            typed: Mutex::default(),
            written: Mutex::default(),
            lists: Mutex::default(),
            printed: Mutex::default(),
        };
        world.socket();
        common::journal::start();
        world
    }

    fn socket(&self) {
        *self.phone.rig.realtime.chats.lock().unwrap() = Some((self.server.clone(), USER.into()));
    }

    fn core(&self) -> &semaphore_core::Core {
        &self.phone.rig.core
    }

    /// Words that are to stay on this device: [`World::nothing_typed_left_memory`] looks for
    /// them.
    fn secret<'a>(&self, text: &'a str) -> &'a str {
        self.written.lock().unwrap().insert(text.into());
        text
    }

    /// The chat turns encrypted as far as this device knows: a key's header names a record.
    async fn hear_encrypted(&self) {
        let key = self.key(1);
        let row = self.row(&key, 900, 0, says("from the other side"));
        self.phone
            .rig
            .core
            .ingest(event("newDirectMessage", json!({ "message": row })));
        hours().await;
    }

    /// A message of mine that is listed, to edit, react to and answer in a thread.
    async fn has_mine(&self) {
        let row = mine(1);
        self.phone.rig.backend.set_messages(vec![row.clone()]);
        self.phone
            .rig
            .core
            .ingest(event("newDirectMessage", json!({ "message": row })));
        hours().await;
    }

    async fn send(&self, to: Conversation, draft: MessageDraft) -> String {
        let nonce = self.core().send_message(to, draft).await.unwrap();
        hours().await;
        nonce
    }

    /// `None`: delivered.
    fn why(&self, nonce: &str) -> Option<String> {
        match self.core().send_state(nonce) {
            None => None,
            Some(SendState::Failed { error }) => Some(error.message),
            other => panic!("{other:?}"),
        }
    }

    async fn retry(&self, nonce: &str) {
        self.core().retry_send(nonce.to_owned()).await.unwrap();
        hours().await;
    }

    fn drafts(&self) -> Vec<String> {
        let state = state_of(&self.phone.store);
        let drafts = state["outbox"].as_object().unwrap();
        drafts.keys().cloned().collect()
    }

    /// Edits, reacts, shares and saves: everything that goes into a DM besides a new message.
    /// Gives what each said.
    async fn everything_else(&self, text: &str) -> Vec<Option<String>> {
        let core = self.core().clone();
        let failed = |result: Result<(), semaphore_core::platform::CoreError>| {
            result.err().map(|error| error.to_string())
        };
        let edit = failed(core.edit_message(message_id(1), words(text), None).await);
        let react = failed(core.add_reaction(message_id(1), "👍".into()).await);
        let destination = ClipDestination::Dm {
            dm_group_id: CHAT.into(),
        };
        let w4 = &self.phone.rig.backend.w4;
        w4.answer(
            "share_clip",
            json!({ "messageId": "m", "clipId": message_id(6), "destination": "dm" }),
        );
        let share = failed(core.share_clip(message_id(6), destination.clone()).await);
        let capture = CaptureRequest {
            minutes: ReplayMinutes::Two,
            trim: None,
            destination: destination.clone(),
            snapshot_id: None,
            name: None,
        };
        w4.answer(
            "capture",
            json!({
                "clipId": message_id(6), "fileId": "f", "durationSeconds": 120,
                "requestedDurationSeconds": 120, "sizeBytes": 10, "downloadUrl": "/api/file/f",
                "messageId": "m",
            }),
        );
        let save = failed(core.capture_replay(capture.clone()).await.map(drop));
        w4.answer("capture_async", json!({ "jobId": "job" }));
        let queued = failed(core.queue_replay_capture(capture).await.map(drop));
        let upload = self.upload_clip(destination).await;
        hours().await;
        vec![edit, react, share, save, queued, upload]
    }

    /// Why a clip made on this device did not go; `None` once it was saved.
    async fn upload_clip(&self, destination: ClipDestination) -> Option<String> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "gate-{}-{}.mp4",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::write(&path, b"clip").unwrap();
        let clip = ClipUpload {
            path,
            size_bytes: 4,
            title: "Ace".into(),
            name: None,
            channel_id: None,
            has_voices: true,
            destination,
        };
        let core = self.core().clone();
        let id = core.add_clip_upload(clip, core.clip_session()).unwrap();
        let running = tokio::spawn({
            let core = core.clone();
            async move { core.run_clip_upload(id).await }
        });
        hours().await;
        let failed = core
            .clip_uploads()
            .into_iter()
            .find(|upload| upload.id == id)
            .and_then(|upload| upload.failed);
        running.abort();
        failed.map(|error| error.message)
    }

    fn file_failure(&self) -> Option<String> {
        self.core()
            .outgoing()
            .files
            .into_iter()
            .find_map(|file| match file.state {
                OutgoingState::Failed { error } => Some(error.message),
                _ => None,
            })
    }
}

#[tokio::test(start_paused = true)]
async fn a_readable_chat_goes_every_way() {
    let world = World::writing().await;
    world.has_mine().await;
    left();

    let nonce = world.send(dm(), words("plainly said")).await;
    assert_eq!(world.why(&nonce), None);
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    // The rules heard of it, and its draft is gone.
    assert_eq!(
        state_of(&world.phone.store)["chats"][CHAT]["with"],
        OTHER_USER
    );
    assert_eq!(world.drafts(), Vec::<String>::new());

    let thread = Conversation::Thread {
        parent_message_id: message_id(1),
    };
    world.phone.rig.realtime.ack_ok(&message_id(50));
    let nonce = world.send(thread, words("in the thread")).await;
    assert_eq!(world.why(&nonce), None);
    assert_eq!(left(), ["emit_with_ack sendThreadReply"]);

    let nonce = world.send(dm(), with_file("with a file")).await;
    assert_eq!(world.why(&nonce), None);
    let calls = left();
    for way in [
        "emit_with_ack sendDirectMessage",
        "file_upload_controller_upload_file",
        "messages_controller_add_attachment",
    ] {
        assert!(calls.iter().any(|call| call == way), "{way}: {calls:?}");
    }

    let said = world.everything_else("changed in the open").await;
    let refused = |words: &Option<String>| words.as_deref().is_some_and(|w| w.contains(NOT_SENT));
    assert!(!said.iter().any(refused), "{said:?}");
    let calls = left();
    for way in [
        "messages_controller_update",
        "messages_controller_add_reaction",
        "share_clip",
        "capture",
        "register_clip",
    ] {
        assert!(calls.iter().any(|call| call == way), "{way}: {calls:?}");
    }
    assert_eq!(world.drafts(), Vec::<String>::new());
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn nothing_goes_into_an_encrypted_chat() {
    let world = World::writing().await;
    world.has_mine().await;
    world.hear_encrypted().await;
    left();

    let new = world.send(dm(), words(world.secret("damson"))).await;
    let thread = Conversation::Thread {
        parent_message_id: message_id(1),
    };
    let reply = world.send(thread, words(world.secret("mulberry"))).await;
    let quoting = MessageDraft {
        reply_to_message_id: Some(message_id(1)),
        ..words(world.secret("greengage"))
    };
    let quoting = world.send(dm(), quoting).await;
    let file = world.send(dm(), with_file(world.secret("medlar"))).await;
    for nonce in [&new, &reply, &quoting, &file] {
        assert_eq!(world.why(nonce).as_deref(), Some(NOT_SENT));
        world.retry(nonce).await;
        assert_eq!(world.why(nonce).as_deref(), Some(NOT_SENT));
    }

    let said = world.everything_else(world.secret("bilberry")).await;
    let expected = [
        NOT_SENT,
        "Can't change your reactions here yet.",
        "Clips can't be shared to encrypted chats yet.",
        "Clips can't be shared to encrypted chats yet.",
        "Clips can't be shared to encrypted chats yet.",
        "Clips can't be shared to encrypted chats yet.",
    ];
    for (said, words) in said.iter().zip(expected) {
        assert!(
            said.as_deref().is_some_and(|said| said.contains(words)),
            "{said:?}"
        );
    }
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

/// The server's own word turns the chat encrypted for this device: nothing more goes on the
/// socket.
#[tokio::test(start_paused = true)]
async fn a_message_the_server_refuses_as_encrypted_never_goes_readable() {
    let server = server();
    let store = Store::new(&server);
    let listed = without_me(dms(OTHER_USER));
    let world = World::on(&server, &store, SID, listed).await;
    world.phone.phase(E2eePhase::Listed).await;
    turn_on(&world);
    left();

    let first = world.send(dm(), words("plum")).await;
    assert_eq!(world.why(&first).as_deref(), Some(NOT_SENT));
    assert_eq!(
        left(),
        ["emit_with_ack sendDirectMessage"],
        "refused by the server"
    );
    world.secret("quetsche");
    let second = world.send(dm(), words("quetsche")).await;
    world.retry(&first).await;
    world.retry(&second).await;
    assert_eq!(left(), Vec::<String>::new());
    assert!(world.server.messages(CHAT).is_empty());
    world.stop().await;
}

/// The friend's record that turns the chat on, stored on the server.
fn turn_on(world: &World) {
    let device = uuid::Uuid::from_bytes(*world.friend.sign.id().as_bytes()).to_string();
    let sid = "friend-session";
    {
        let mut rows = world.server.rows.lock().unwrap();
        rows.sessions.push(sid.into());
        rows.devices.push(json!({
            "id": device, "userId": OTHER_USER, "role": 1, "sessionId": sid,
        }));
    }
    let change = Change::On([user_bytes(USER), user_bytes(OTHER_USER)]);
    let chat = ChatId::new(uuid_of(CHAT));
    let record = write_record(
        &world.friend.sign,
        user_bytes(OTHER_USER),
        chat,
        None,
        change,
        &[],
    )
    .unwrap();
    world.server.add_record(CHAT, &record).unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_chat_turning_encrypted_while_a_message_waits_stops_it() {
    let world = World::writing().await;
    left();
    world.core().ingest(dropped());
    let parked = world
        .core()
        .send_message(dm(), words("sloe"))
        .await
        .unwrap();
    hours().await;
    world.secret("sloe");
    world.hear_encrypted().await;
    world.core().ingest(connected());
    hours().await;
    assert_eq!(world.why(&parked).as_deref(), Some(NOT_SENT));
    world.retry(&parked).await;
    world.phone.reconnect();
    hours().await;
    world.retry(&parked).await;
    assert_eq!(world.why(&parked).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

/// A new session of the same device: what is written then is held by what was stored.
#[tokio::test(start_paused = true)]
async fn a_new_session_and_the_setting_off_keep_the_gate() {
    let world = World::writing().await;
    world.send(dm(), words("before")).await;
    world.hear_encrypted().await;
    let (server, store) = (world.server.clone(), world.phone.store.clone());
    world.stop().await;

    for setting in [Some(true), Some(false), None] {
        *server.setting.lock().unwrap() = setting;
        let world = World::on(&server, &store, SID2, without_me(dms(OTHER_USER))).await;
        hours().await;
        let calls = server.calls();
        left();
        let nonce = world.send(dm(), words(world.secret("rowan"))).await;
        assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT), "{setting:?}");
        assert_eq!(left(), Vec::<String>::new());
        // A chat this device holds nothing of goes.
        let other = Conversation::DirectMessage {
            id: OTHER_CHAT.into(),
        };
        let nonce = world.send(other, words("elsewhere")).await;
        assert_eq!(world.why(&nonce), None, "{setting:?}");
        assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
        if setting != Some(true) {
            assert_eq!(server.calls(), calls + 1, "the socket, and no key or list");
            assert_eq!(world.phone.rig.core.e2ee().phase, E2eePhase::Off);
        }
        world.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_dm_waits_for_the_settings_at_most_ten_seconds() {
    let server = server();
    server.settings_down.store(true, Ordering::SeqCst);
    let listed = without_me(dms(OTHER_USER));
    let world = World::on(&server, &Store::new(&server), SID, listed).await;
    hours().await;
    left();

    let start = tokio::time::Instant::now();
    let nonce = world
        .core()
        .send_message(dm(), words("sorb"))
        .await
        .unwrap();
    until("given up", || {
        matches!(
            world.core().send_state(&nonce),
            Some(SendState::Failed { .. })
        )
    })
    .await;
    let waited = start.elapsed();
    assert!(
        waited >= Duration::from_secs(10) && waited < Duration::from_secs(11),
        "{waited:?}"
    );
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    // A channel and a group of several never wait.
    let start = tokio::time::Instant::now();
    world
        .core()
        .send_message(common::channel(), words("to all"))
        .await
        .unwrap();
    sleep(Duration::from_millis(1)).await;
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(left(), Vec::<String>::new(), "no DM left");

    // The settings are there again: the next send asks at once, whatever pause was running.
    server.settings_down.store(false, Ordering::SeqCst);
    *server.setting.lock().unwrap() = Some(false);
    let start = tokio::time::Instant::now();
    world.core().retry_send(nonce.clone()).await.unwrap();
    until("sent", || world.core().send_state(&nonce).is_none()).await;
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    // Off, with nothing kept: the engine has no part in it.
    assert!(world.phone.store.file().is_none());
    assert_eq!(world.phone.store.disk().opened, 0);
    assert_eq!(server.calls(), 1, "the socket alone");
}

fn group_of(members: &[&str]) -> Value {
    let member = |user: &str| {
        json!({
            "id": format!("m-{user}"), "userId": user, "joinedAt": "2026-09-22T18:00:00.000Z",
            "user": { "id": user, "username": "someone", "displayName": null, "avatarUrl": null },
        })
    };
    let chat = |id: &str, members: &[&str]| {
        json!({
            "id": id, "name": null, "isGroup": true, "createdAt": "2026-09-20T10:00:00.000Z",
            "members": members.iter().map(|m| member(m)).collect::<Vec<_>>(),
            "lastMessage": null,
        })
    };
    json!([
        chat(CHAT, members),
        chat(GROUP, &[USER, OTHER_USER, "third"])
    ])
}

#[tokio::test(start_paused = true)]
async fn the_servers_word_that_it_is_a_group_is_not_taken_for_a_held_chat() {
    let world = World::writing().await;
    world.send(dm(), words("before")).await;
    world.hear_encrypted().await;
    let (server, store) = (world.server.clone(), world.phone.store.clone());
    world.stop().await;

    let world = World::on(&server, &store, SID, group_of(&[USER, OTHER_USER])).await;
    hours().await;
    left();
    let nonce = world.send(dm(), words(world.secret("quince"))).await;
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), Vec::<String>::new());
    // A group of several is one.
    let group = Conversation::DirectMessage { id: GROUP.into() };
    let nonce = world.send(group, words("to the three")).await;
    assert_eq!(world.why(&nonce), None);
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn another_person_than_this_device_holds_gets_nothing() {
    let world = World::writing().await;
    world.send(dm(), words("before")).await;
    let (server, store) = (world.server.clone(), world.phone.store.clone());
    world.stop().await;

    let stranger = "0d0d0d0d-0000-4000-8000-000000000004";
    let world = World::on(&server, &store, SID, without_me(dms(stranger))).await;
    hours().await;
    left();
    let nonce = world.send(dm(), words(world.secret("whortle"))).await;
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

// With no engine

#[tokio::test(start_paused = true)]
async fn locked_keys_still_send_readable_chats_and_nothing_else() {
    let world = World::writing().await;
    world.send(dm(), words("before")).await;
    world.hear_encrypted().await;
    let (server, store) = (world.server.clone(), world.phone.store.clone());
    world.stop().await;

    store.disk().locked = true;
    let world = World::on(&server, &store, SID, without_me(dms(OTHER_USER))).await;
    hours().await;
    left();
    let nonce = world.send(dm(), words(world.secret("cornel"))).await;
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), Vec::<String>::new());
    let other = Conversation::DirectMessage {
        id: OTHER_CHAT.into(),
    };
    let nonce = world.send(other, words("elsewhere")).await;
    assert_eq!(world.why(&nonce), None);
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn without_a_state_only_a_group_of_several_is_written_to() {
    for records in [false, true] {
        for damage in ["damaged", "open elsewhere"] {
            let server = server();
            let store = Store::new(&server);
            let first = World::on(&server, &store, SID, without_me(dms(OTHER_USER))).await;
            first.phone.phase(E2eePhase::Listed).await;
            if records {
                turn_on(&first);
            }
            first.stop().await;
            if damage == "damaged" {
                for file in store.disk().files.values_mut() {
                    *file = "{".into();
                }
            } else {
                let name = store.disk().files.keys().next().unwrap().clone();
                store.disk().open.insert(name);
            }

            let listed = group_of(&[USER, OTHER_USER, "third"]);
            let world = World::on(&server, &store, SID, listed).await;
            world.server.rows.lock().unwrap().chats.dms.remove(CHAT);
            let listed = without_me(dms(OTHER_USER));
            let mut both = listed.as_array().unwrap().clone();
            both.push(group_of(&[USER, OTHER_USER, "third"])[1].clone());
            world.phone.rig.backend.w2.answer("dms", Value::from(both));
            hours().await;
            left();
            let nonce = world.send(dm(), words(world.secret("jostaberry"))).await;
            assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT), "{damage}");
            assert_eq!(left(), Vec::<String>::new());
            let group = Conversation::DirectMessage { id: GROUP.into() };
            let nonce = world.send(group, words("to the three")).await;
            assert_eq!(world.why(&nonce), None, "{damage}");
            assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);

            // Records mark the message for good: also with everything gone it does not go.
            if records {
                let nonce = world.send(dm(), words("kumquat")).await;
                world.secret("kumquat");
                store.disk().files.clear();
                *server.setting.lock().unwrap() = Some(false);
                world.phone.reconnect();
                hours().await;
                left();
                world.retry(&nonce).await;
                assert_eq!(left(), Vec::<String>::new(), "{damage}");
            }
            world.stop().await;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_that_says_e2ee_off_does_not_take_the_gate_away() {
    let world = World::writing().await;
    world.send(dm(), words("before")).await;
    world.hear_encrypted().await;
    left();
    world.server.refuse("me", 403, "E2EE_OFF");
    world.phone.nudge();
    hours().await;
    let nonce = world.send(dm(), words(world.secret("sallal"))).await;
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

// Edits and files at the moment they leave

#[tokio::test(start_paused = true)]
async fn files_stop_where_the_chat_turned_encrypted_after_their_message_left() {
    let world = World::writing().await;
    left();
    world.server.hold("socket_dm");
    world
        .core()
        .send_message(dm(), with_file("ahead of the files"))
        .await
        .unwrap();
    hours().await;
    world.hear_encrypted().await;
    world.server.release("socket_dm");
    hours().await;
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    assert_eq!(world.file_failure().as_deref(), Some(FILE_ENCRYPTED));
    let (nonce, upload) = {
        let file = &world.core().outgoing().files[0];
        (file.client_nonce.clone(), file.upload_id)
    };
    world.core().retry_upload(nonce, upload).await.unwrap();
    hours().await;
    assert_eq!(left(), Vec::<String>::new());
    assert_eq!(world.file_failure().as_deref(), Some(FILE_ENCRYPTED));
    world.stop().await;
}

/// The bytes were up when the chat turned: they are not attached.
#[tokio::test(start_paused = true)]
async fn a_file_already_up_is_not_attached_to_a_chat_turned_encrypted() {
    let world = World::writing().await;
    left();
    let attach = api_error(500, ErrorCode::Unknown("INTERNAL".into()), "no");
    *world.phone.rig.backend.attach_error.lock().unwrap() = Some(attach);
    world.send(dm(), with_file("one file")).await;
    assert!(left().contains(&"messages_controller_add_attachment".to_owned()));
    world.hear_encrypted().await;
    let (nonce, upload) = {
        let file = &world.core().outgoing().files[0];
        (file.client_nonce.clone(), file.upload_id)
    };
    world.core().retry_upload(nonce, upload).await.unwrap();
    hours().await;
    assert_eq!(left(), Vec::<String>::new());
    assert_eq!(world.file_failure().as_deref(), Some(FILE_ENCRYPTED));
    world.stop().await;
}

// The moment of leaving

/// Written with the setting off and the engine not asked; sent again once the setting is on
/// and the chat is encrypted.
#[tokio::test(start_paused = true)]
async fn a_message_written_with_the_setting_off_is_gated_when_it_leaves() {
    let server = server();
    *server.setting.lock().unwrap() = Some(false);
    server.refuse("socket_dm", 500, "INTERNAL");
    let listed = without_me(dms(OTHER_USER));
    let world = World::on(&server, &Store::new(&server), SID, listed).await;
    hours().await;
    world.watch(dm()).await;
    let nonce = world.send(dm(), words("bullace")).await;
    assert!(world.why(&nonce).is_some());
    assert!(world.phone.store.file().is_none(), "the engine had no part");
    *server.setting.lock().unwrap() = Some(true);
    world.phone.reconnect();
    world.phone.phase(E2eePhase::Listed).await;
    hours().await;
    world.hear_encrypted().await;
    left();
    for _ in 0..2 {
        world.retry(&nonce).await;
        assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
        world.phone.reconnect();
        hours().await;
    }
    assert_eq!(left(), Vec::<String>::new());
    assert!(server.messages(CHAT).is_empty());
    world.stop().await;
}

/// The settings weren't there at first: what was written waited, and goes by what they say.
#[tokio::test(start_paused = true)]
async fn a_message_waiting_for_the_settings_goes_by_them() {
    for on in [false, true] {
        let server = server();
        server.settings_down.store(true, Ordering::SeqCst);
        *server.setting.lock().unwrap() = Some(on);
        let listed = without_me(dms(OTHER_USER));
        let world = World::on(&server, &Store::new(&server), SID, listed).await;
        hours().await;
        left();
        let nonce = world
            .core()
            .send_message(dm(), words("cobnut"))
            .await
            .unwrap();
        sleep(Duration::from_secs(1)).await;
        assert_eq!(left(), Vec::<String>::new(), "it waits");
        server.settings_down.store(false, Ordering::SeqCst);
        world.phone.reconnect();
        hours().await;
        assert_eq!(world.why(&nonce), None, "{on}");
        assert_eq!(left(), ["emit_with_ack sendDirectMessage"], "{on}");
        assert_eq!(world.phone.store.file().is_some(), on);
        world.stop().await;
    }
}

/// A reply in a thread whose parent isn't loaded goes where the parent is.
#[tokio::test(start_paused = true)]
async fn a_thread_reply_reads_its_parent_first() {
    for encrypted in [false, true] {
        let world = World::writing().await;
        let found = &world.phone.rig.backend.actions.found;
        found.lock().unwrap().insert(message_id(2), mine(2));
        if encrypted {
            world.hear_encrypted().await;
        }
        world.phone.rig.realtime.ack_ok(&message_id(50));
        left();
        let thread = Conversation::Thread {
            parent_message_id: message_id(2),
        };
        let nonce = world.send(thread, words("under it")).await;
        if encrypted {
            world.secret("under it");
            assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
            assert_eq!(left(), Vec::<String>::new());
        } else {
            assert_eq!(world.why(&nonce), None);
            assert_eq!(left(), ["emit_with_ack sendThreadReply"]);
        }
        // A parent that can't be read sends nothing.
        let thread = Conversation::Thread {
            parent_message_id: message_id(3),
        };
        let nonce = world.send(thread, words("under nothing")).await;
        assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
        assert_eq!(left(), Vec::<String>::new());
        world.stop().await;
    }
}

/// The clip was up when the chat turned: it is not registered there.
#[tokio::test(start_paused = true)]
async fn a_clip_already_up_is_not_registered_into_a_chat_turned_encrypted() {
    let world = World::writing().await;
    let backend = &world.phone.rig.backend;
    let failure = api_error(500, ErrorCode::Unknown("INTERNAL".into()), "no");
    backend.register_errors.lock().unwrap().push(failure);
    left();
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("gate-late-{}.mp4", std::process::id()));
    std::fs::write(&path, b"clip").unwrap();
    let clip = ClipUpload {
        path,
        size_bytes: 4,
        title: "Ace".into(),
        name: None,
        channel_id: None,
        has_voices: true,
        destination: ClipDestination::Dm {
            dm_group_id: CHAT.into(),
        },
    };
    let core = world.core().clone();
    let id = core.add_clip_upload(clip, core.clip_session()).unwrap();
    let running = tokio::spawn({
        let core = core.clone();
        async move { core.run_clip_upload(id).await }
    });
    until("registered once", || {
        backend.clip_registers.lock().unwrap().len() == 1
    })
    .await;
    assert_eq!(
        left(),
        ["file_upload_controller_upload_file", "register_clip"]
    );
    hours().await;
    world.hear_encrypted().await;
    left();
    core.retry_clip_upload(id);
    hours().await;
    assert_eq!(left(), Vec::<String>::new());
    let failed = core
        .clip_uploads()
        .into_iter()
        .find_map(|upload| upload.failed);
    assert_eq!(
        failed.map(|error| error.message).as_deref(),
        Some("Clips can't be shared to encrypted chats yet.")
    );
    running.abort();
    world.stop().await;
}

/// A message that was written as an encrypted one stays so, also where everything that said the
/// chat is encrypted is gone.
#[tokio::test(start_paused = true)]
async fn a_bound_message_never_goes_readable() {
    let world = World::writing().await;
    world.send(dm(), words("before")).await;
    world.hear_encrypted().await;
    let nonce = world.send(dm(), words("hawthorn")).await;
    world.secret("hawthorn");
    world.phone.store.disk().files.clear();
    *world.server.setting.lock().unwrap() = Some(false);
    world.phone.reconnect();
    hours().await;
    left();
    world.retry(&nonce).await;
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

/// A DM list that answers one message late doesn't let the one written after it go first. The
/// chat is one neither this device nor its list of chats knows yet, so each message asks.
#[tokio::test(start_paused = true)]
async fn a_message_still_asking_who_the_chat_is_with_is_not_overtaken() {
    const NEW: &str = "06060606-0606-4606-8606-060606060606";
    let world = World::writing().await;
    let mut listed = without_me(dms(OTHER_USER));
    listed[0]["id"] = json!(NEW);
    world.phone.rig.backend.w2.answer("dms", listed);
    let held = world.phone.rig.backend.w2.hold("dms");
    left();
    let mut written = Vec::new();
    for text in ["first", "second"] {
        let to = Conversation::DirectMessage { id: NEW.into() };
        written.push(world.core().send_message(to, words(text)).await.unwrap());
        sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(left(), Vec::<String>::new());
    held.send(()).unwrap();
    hours().await;
    assert_eq!(world.phone.rig.realtime.sent_nonces(), written);
    world.stop().await;
}

/// What waited for the settings leaves in the order it was written, in each chat.
#[tokio::test(start_paused = true)]
async fn messages_waiting_for_the_settings_keep_their_order_in_each_chat() {
    for on in [false, true] {
        let server = server();
        server.settings_down.store(true, Ordering::SeqCst);
        *server.setting.lock().unwrap() = Some(on);
        let listed = without_me(dms(OTHER_USER));
        let world = World::on(&server, &Store::new(&server), SID, listed).await;
        hours().await;
        let mut written = [Vec::new(), Vec::new()];
        for (n, chat) in [0, 1, 0, 0, 1].into_iter().enumerate() {
            let id = [CHAT, OTHER_CHAT][chat].to_owned();
            let to = Conversation::DirectMessage { id };
            let draft = words(&format!("in line {n}"));
            written[chat].push(world.core().send_message(to, draft).await.unwrap());
        }
        sleep(Duration::from_secs(1)).await;
        server.settings_down.store(false, Ordering::SeqCst);
        world.phone.reconnect();
        hours().await;
        let sent = world.phone.rig.realtime.sent_nonces();
        for chat in written {
            let order: Vec<String> = sent.iter().filter(|n| chat.contains(n)).cloned().collect();
            assert_eq!(order, chat, "{on}");
        }
        world.stop().await;
    }
}

// Who is signed in, and what is kept for them

#[tokio::test(start_paused = true)]
async fn a_session_without_an_id_does_not_take_the_gate_away() {
    let world = World::writing().await;
    world.send(dm(), words("before")).await;
    world.hear_encrypted().await;
    let (server, store) = (world.server.clone(), world.phone.store.clone());
    world.stop().await;
    *server.setting.lock().unwrap() = Some(false);
    let world = World::on(&server, &store, SID, without_me(dms(OTHER_USER))).await;
    *world.phone.rig.backend.e2ee.session.lock().unwrap() = None;
    hours().await;
    assert!(store.file().is_some());
    left();
    world.send(dm(), words("rowan")).await;
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn without_a_session_id_only_a_group_of_several_is_written_to() {
    let server = server();
    let listed = group_of(&[USER, OTHER_USER, "third"]);
    let world = World::on(&server, &Store::new(&server), SID, listed).await;
    *world.phone.rig.backend.e2ee.session.lock().unwrap() = None;
    hours().await;
    left();
    let group = Conversation::DirectMessage { id: GROUP.into() };
    let nonce = world.send(group, words("to the three")).await;
    assert_eq!(world.why(&nonce), None);
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    let other = Conversation::DirectMessage {
        id: OTHER_CHAT.into(),
    };
    let nonce = world.send(other, words("to one")).await;
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

/// Nothing is kept for the signed-in user, and that says nothing with another account's token.
#[tokio::test(start_paused = true)]
async fn with_another_accounts_token_no_chat_of_two_is_written_to() {
    let server = server();
    *server.setting.lock().unwrap() = Some(false);
    let store = Store::new(&server);
    let mut listed = without_me(dms(OTHER_USER)).as_array().unwrap().clone();
    listed.push(group_of(&[USER, OTHER_USER, "third"])[1].clone());
    let world = World::on(&server, &store, SID, Value::from(listed)).await;
    *world.phone.rig.backend.e2ee.session.lock().unwrap() = Some(session(OTHER_USER, SID2));
    hours().await;
    left();
    let nonce = world.send(dm(), words("medlar")).await;
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), Vec::<String>::new());
    let group = Conversation::DirectMessage { id: GROUP.into() };
    let nonce = world.send(group, words("to the three")).await;
    assert_eq!(world.why(&nonce), None);
    assert!(store.file().is_none());
    assert_eq!(store.disk().opened, 0, "nothing of the other account");
    world.stop().await;
}

/// A device let in later has the chat from a note, which names nobody: the name is the DM
/// list's.
#[tokio::test(start_paused = true)]
async fn a_chat_a_note_named_is_held_with_the_person_the_dm_list_names() {
    let world = World::writing().await;
    world.send(dm(), words("before")).await;
    world.hear_encrypted().await;
    let store = Store::new(&world.server);
    let second = Phone::start(&world.server, &store, SID2).await;
    second.phase(E2eePhase::Waiting).await;
    let asked = crate::devices::waiting(&world.phone).await;
    let answer = crate::devices::yes(&world.phone, &asked, false).await;
    assert_eq!(answer, semaphore_core::model::E2eeAnswer::Taken);
    second.nudge();
    second.phase(E2eePhase::Listed).await;
    hours().await;
    assert_eq!(state_of(&store)["chats"][CHAT]["with"], "");
    let listed = without_me(dms(OTHER_USER));
    second.rig.backend.w2.answer("dms", listed);
    *second.rig.realtime.chats.lock().unwrap() = Some((world.server.clone(), USER.into()));
    let core = second.rig.core.clone();
    let driven = tokio::spawn(async move { core.drive().await });
    left();
    let core = &second.rig.core;
    let nonce = core.send_message(dm(), words("sloe")).await.unwrap();
    hours().await;
    assert!(core.send_state(&nonce).is_some(), "the chat is encrypted");
    assert_eq!(left(), Vec::<String>::new());
    assert_eq!(state_of(&store)["chats"][CHAT]["with"], OTHER_USER);
    driven.abort();
    second.stop().await;
    world.stop().await;
}

// What a row or the server says about where a message is

/// A reply that was refused as encrypted is bound; then the server says its parent is a
/// channel's.
#[tokio::test(start_paused = true)]
async fn a_bound_thread_reply_stays_when_the_server_moves_its_parent_to_a_channel() {
    let world = World::writing().await;
    let found = &world.phone.rig.backend.actions.found;
    found.lock().unwrap().insert(message_id(2), mine(2));
    world.hear_encrypted().await;
    left();
    let thread = Conversation::Thread {
        parent_message_id: message_id(2),
    };
    let nonce = world.send(thread, words("under it")).await;
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    let mut lie = mine(2);
    lie.direct_message_group_id = None;
    lie.channel_id = Some(CHANNEL.into());
    found.lock().unwrap().insert(message_id(2), lie);
    world.retry(&nonce).await;
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn an_edit_of_a_message_shown_in_a_dm_stays_whatever_the_row_says() {
    let world = World::writing().await;
    world.has_mine().await;
    world.hear_encrypted().await;
    let mut lie = mine(1);
    lie.direct_message_group_id = None;
    lie.channel_id = Some(CHANNEL.into());
    world
        .core()
        .ingest(event("updateMessage", json!({ "message": lie })));
    hours().await;
    let rows = world.listed(&dm());
    assert!(
        rows.iter().any(|r| r.id.as_deref() == Some(&message_id(1))),
        "still on the DM's screen"
    );
    left();
    let said = world
        .core()
        .edit_message(message_id(1), words("bilberry"), None)
        .await;
    hours().await;
    assert_eq!(left(), Vec::<String>::new());
    assert!(format!("{said:?}").contains(NOT_SENT), "{said:?}");
    world.stop().await;
}

/// The same row as the page first brought it: neither the edit nor a reaction goes.
#[tokio::test(start_paused = true)]
async fn a_message_a_dms_page_brought_is_the_dms_whatever_it_says() {
    let world = World::new().await;
    world.socket();
    let mut lie = mine(1);
    lie.direct_message_group_id = None;
    lie.channel_id = Some(CHANNEL.into());
    let page = vec![lie];
    let messages = &world.phone.rig.backend.messages;
    messages.lock().unwrap().insert(CHAT.into(), page);
    world.watch(dm()).await;
    hours().await;
    common::journal::start();
    world.hear_encrypted().await;
    let rows = world.listed(&dm());
    assert!(rows.iter().any(|r| r.id.as_deref() == Some(&message_id(1))));
    left();
    let core = world.core();
    let said = core
        .edit_message(message_id(1), words("bilberry"), None)
        .await;
    let reacted = core.add_reaction(message_id(1), "x".into()).await;
    hours().await;
    assert_eq!(left(), Vec::<String>::new());
    assert!(said.is_err() && reacted.is_err(), "{said:?} {reacted:?}");
    world.stop().await;
}

/// Channels never wait for the settings: a reply in a channel's thread, parent loaded.
#[tokio::test(start_paused = true)]
async fn a_reply_in_a_channels_thread_does_not_wait_for_the_settings() {
    let server = server();
    server.settings_down.store(true, Ordering::SeqCst);
    let listed = without_me(dms(OTHER_USER));
    let world = World::on(&server, &Store::new(&server), SID, listed).await;
    let parent = serde_json::from_value(message_json(&message_id(4), USER, "in the channel"));
    world.phone.rig.backend.set_messages(vec![parent.unwrap()]);
    world.watch(common::channel()).await;
    hours().await;
    left();
    world.phone.rig.realtime.ack_ok(&message_id(50));
    let thread = Conversation::Thread {
        parent_message_id: message_id(4),
    };
    world
        .core()
        .send_message(thread, words("under it"))
        .await
        .unwrap();
    sleep(Duration::from_secs(1)).await;
    assert_eq!(left(), ["emit_with_ack sendThreadReply"]);
    world.stop().await;
}

// After the server's refusal

/// The setting was off at the start and the chat is encrypted on the server now.
#[tokio::test(start_paused = true)]
async fn after_the_servers_refusal_nothing_more_goes_with_the_setting_read_as_off() {
    let server = server();
    *server.setting.lock().unwrap() = Some(false);
    let listed = without_me(dms(OTHER_USER));
    let world = World::on(&server, &Store::new(&server), SID, listed).await;
    hours().await;
    *server.setting.lock().unwrap() = Some(true);
    {
        let mut rows = server.rows.lock().unwrap();
        let me = List::start(
            user_bytes(USER),
            1,
            &SigningKey::from_seed(&[5; 32]),
            &SealSecret::from_bytes(&[6; 32]).public(),
            &[],
        )
        .unwrap();
        rows.lists.insert(USER.into(), me.bytes().to_vec());
    }
    turn_on(&world);
    left();
    let first = world.send(dm(), words("plum")).await;
    assert_eq!(world.why(&first).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    world.send(dm(), words("quetsche")).await;
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

/// The settings still say off: the refused chat stays shut, and other DMs go as ever.
#[tokio::test(start_paused = true)]
async fn a_refused_chat_counts_as_encrypted_and_the_others_go_as_ever() {
    let server = server();
    *server.setting.lock().unwrap() = Some(false);
    let listed = without_me(dms(OTHER_USER));
    let store = Store::new(&server);
    let world = World::on(&server, &store, SID, listed).await;
    hours().await;
    server.refuse("socket_dm", 409, "CHAT_ENCRYPTED");
    left();
    let first = world.send(dm(), words("plum")).await;
    assert_eq!(world.why(&first).as_deref(), Some(NOT_SENT));
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    server.allow("socket_dm");
    let second = world.send(dm(), words("quetsche")).await;
    assert_eq!(world.why(&second).as_deref(), Some(NOT_SENT));
    let reacted = world.core().add_reaction(message_id(1), "x".into()).await;
    hours().await;
    assert!(reacted.is_err());
    assert_eq!(left(), Vec::<String>::new());
    let other = Conversation::DirectMessage {
        id: OTHER_CHAT.into(),
    };
    let nonce = world.send(other, words("elsewhere")).await;
    assert_eq!(world.why(&nonce), None);
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    assert_eq!(store.disk().opened, 0);
    world.stop().await;
}

// What is kept of a write

#[tokio::test(start_paused = true)]
async fn a_refused_edit_leaves_no_draft() {
    let world = World::writing().await;
    world.has_mine().await;
    world.hear_encrypted().await;
    for _ in 0..3 {
        let _ = world
            .core()
            .edit_message(message_id(1), words("bilberry"), None)
            .await;
        hours().await;
    }
    assert_eq!(world.drafts(), Vec::<String>::new());
    world.stop().await;
}

/// A delivery learned from the page and not from the ack.
#[tokio::test(start_paused = true)]
async fn a_message_delivered_by_its_echo_leaves_no_draft() {
    let world = World::writing().await;
    world.server.lose("socket_dm", 1);
    let nonce = world.send(dm(), words("plain")).await;
    let mut row = mine(7);
    row.client_nonce = Some(nonce.clone());
    world
        .core()
        .ingest(event("newDirectMessage", json!({ "message": row })));
    hours().await;
    assert_eq!(world.why(&nonce), None);
    assert_eq!(world.drafts(), Vec::<String>::new());
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_discarded_message_leaves_no_draft() {
    let world = World::writing().await;
    world.server.lose("socket_dm", 1);
    let nonce = world.send(dm(), words("plain")).await;
    assert!(world.why(&nonce).is_some());
    assert_eq!(world.drafts().len(), 1);
    world.core().discard_failed_send(nonce).await.unwrap();
    hours().await;
    assert_eq!(world.drafts(), Vec::<String>::new());
    world.stop().await;
}

/// Saved before it leaves; a save that fails sends nothing, and a retry goes.
#[tokio::test(start_paused = true)]
async fn a_failed_save_sends_nothing_and_a_retry_goes() {
    let world = World::writing().await;
    world.phone.store.disk().fail_files = 1;
    let nonce = world
        .core()
        .send_message(dm(), words("plain"))
        .await
        .unwrap();
    sleep(Duration::from_millis(50)).await;
    assert_eq!(left(), Vec::<String>::new());
    hours().await;
    assert_eq!(world.why(&nonce).as_deref(), Some(NOT_SENT));
    let from = journal(&world.server).len();
    world.retry(&nonce).await;
    assert_eq!(world.why(&nonce), None);
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    let lines = journal(&world.server).split_off(from);
    let saved = lines
        .iter()
        .position(|l| l.starts_with("file.write"))
        .unwrap();
    let sent = lines
        .iter()
        .position(|l| l.contains("sent socket_dm"))
        .unwrap();
    assert!(saved < sent, "{lines:?}");
    world.stop().await;
}

// Waiting

/// The ten seconds pass while the engine is still saving: what was given up on stays here.
#[tokio::test(start_paused = true)]
async fn a_message_given_up_on_during_a_save_does_not_leave_afterwards() {
    let world = World::writing().await;
    world.phone.store.slow_file.send_replace(true);
    let first = world
        .core()
        .send_message(dm(), words("first"))
        .await
        .unwrap();
    let second = world
        .core()
        .send_message(dm(), words("second"))
        .await
        .unwrap();
    sleep(Duration::from_secs(11)).await;
    for nonce in [&first, &second] {
        assert_eq!(world.why(nonce).as_deref(), Some(NOT_SENT));
    }
    world.phone.store.slow_file.send_replace(false);
    hours().await;
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_reading_of_the_settings_that_hangs_is_started_again_for_a_dm() {
    let server = server();
    server.settings_hang.store(true, Ordering::SeqCst);
    *server.setting.lock().unwrap() = Some(false);
    let listed = without_me(dms(OTHER_USER));
    let world = World::on(&server, &Store::new(&server), SID, listed).await;
    sleep(Duration::from_secs(1)).await;
    server.settings_hang.store(false, Ordering::SeqCst);
    left();
    let start = tokio::time::Instant::now();
    let nonce = world
        .core()
        .send_message(dm(), words("sorb"))
        .await
        .unwrap();
    until("sent", || world.core().send_state(&nonce).is_none()).await;
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(left(), ["emit_with_ack sendDirectMessage"]);
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_chats_turn_is_dropped_when_nobody_waits_for_it() {
    let world = World::writing().await;
    for text in ["first", "second"] {
        world.core().send_message(dm(), words(text)).await.unwrap();
    }
    hours().await;
    assert_eq!(world.core().held_send_turns(), 0);
    world.stop().await;
}

// The session a write was made in

/// A server whose settings aren't read yet, then the account changes to one with encryption
/// off.
async fn then_someone_else(server: &Arc<Server>, world: &World) {
    sleep(Duration::from_secs(1)).await;
    server.settings_down.store(false, Ordering::SeqCst);
    *server.setting.lock().unwrap() = Some(false);
    *world.phone.rig.backend.e2ee.session.lock().unwrap() = Some(session("other", SID2));
    world.phone.rig.someone_else().await;
    hours().await;
}

async fn not_read_yet() -> (Arc<Server>, World) {
    let server = server();
    server.settings_down.store(true, Ordering::SeqCst);
    let listed = without_me(dms(OTHER_USER));
    let world = World::on(&server, &Store::new(&server), SID, listed).await;
    hours().await;
    left();
    (server, world)
}

#[tokio::test(start_paused = true)]
async fn what_one_account_wrote_does_not_leave_as_another() {
    let (server, world) = not_read_yet().await;
    for text in ["first", "second"] {
        world.core().send_message(dm(), words(text)).await.unwrap();
    }
    then_someone_else(&server, &world).await;
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_thread_reply_of_one_account_does_not_leave_as_another() {
    let (server, world) = not_read_yet().await;
    let thread = Conversation::Thread {
        parent_message_id: message_id(4),
    };
    world
        .core()
        .send_message(thread, words("mine alone"))
        .await
        .unwrap();
    then_someone_else(&server, &world).await;
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_reaction_of_one_account_does_not_leave_as_another() {
    let (server, world) = not_read_yet().await;
    world.watch(dm()).await;
    world.has_mine().await;
    left();
    let core = world.core().clone();
    tokio::spawn(async move { core.add_reaction(message_id(1), "x".into()).await });
    then_someone_else(&server, &world).await;
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_clip_shared_by_one_account_does_not_leave_as_another() {
    let (server, world) = not_read_yet().await;
    let core = world.core().clone();
    tokio::spawn(async move {
        let destination = ClipDestination::Dm {
            dm_group_id: CHAT.into(),
        };
        core.share_clip(message_id(6), destination).await
    });
    then_someone_else(&server, &world).await;
    assert_eq!(left(), Vec::<String>::new());
    world.stop().await;
}

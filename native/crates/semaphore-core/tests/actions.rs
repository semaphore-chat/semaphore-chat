//! W1 part A: edit, delete, pin and react, against the fake backend and socket.

mod common;

use common::*;
use semaphore_core::model::{
    ChannelModeration, Conversation, LoadState, MentionKind, MessageDraft, ViewKey,
};
use semaphore_core::platform::CoreEvent;
use semaphore_core::text::draft_to_spans;
use semaphore_core::{Core, CoreError};
use semaphore_wire::types::MessageDto;
use serde_json::{Value, json};
use std::future::Future;
use std::sync::atomic::Ordering;

fn uuid(n: u128) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn dto(value: Value) -> MessageDto {
    serde_json::from_value(value).unwrap()
}

/// A message with these spans, by `author`.
fn with_spans(id: &str, author: &str, spans: Value) -> MessageDto {
    let mut value = message_json(id, author, "");
    value["spans"] = spans;
    dto(value)
}

async fn rig_with(rows: Vec<MessageDto>) -> Rig {
    Rig::new().signed_in().await.open_channel(rows).await
}

/// Runs a command until it has reached the backend and is held there, then hands it back.
async fn held<T: Send + 'static>(
    rig: &mut Rig,
    run: impl FnOnce(Core) -> std::pin::Pin<Box<dyn Future<Output = T> + Send>>,
) -> (tokio::sync::oneshot::Sender<()>, tokio::task::JoinHandle<T>) {
    let gate = rig.backend.hold_next_action();
    let calls = rig.backend.action_calls().len();
    let task = tokio::spawn(run(rig.core.clone()));
    for _ in 0..10_000 {
        if rig.backend.action_calls().len() > calls {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(
        rig.backend.action_calls().len() > calls,
        "the call never reached the backend"
    );
    rig.sync();
    (gate, task)
}

fn draft(text: &str) -> MessageDraft {
    MessageDraft {
        text: text.into(),
        ..MessageDraft::default()
    }
}

// --- Custom emoji ---

const EMOJI_COMMUNITY: &str = "comm";
const PARTY: &str = "00000000-0000-4000-8000-000000000080";

fn emoji_channel() -> Value {
    json!({
        "id": CHANNEL, "name": "general", "communityId": EMOJI_COMMUNITY, "type": "TEXT",
        "position": 0, "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

fn party_emoji() -> Value {
    json!({
        "id": PARTY, "name": "party", "communityId": EMOJI_COMMUNITY,
        "fileId": "f-party", "createdBy": ME, "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

/// The community's channels and emoji cached, as on a client with the channel list open.
async fn emoji_base(rows: Vec<MessageDto>) -> Rig {
    let rig = Rig::new();
    *rig.backend.channels.lock().unwrap() = vec![emoji_channel()];
    rig.backend.emojis.lock().unwrap().push(party_emoji());
    rig.backend.set_messages(rows);
    let mut rig = rig.signed_in().await;
    rig.core.channels(EMOJI_COMMUNITY.into());
    rig.settle().await;
    rig
}

/// A channel open with its custom emoji list already loaded.
async fn emoji_rig(rows: Vec<MessageDto>) -> Rig {
    let mut rig = emoji_base(rows).await;
    rig.core.open_conversation(channel()).await.unwrap();
    rig.settle().await;
    rig
}

fn sent_spans(rig: &Rig) -> Vec<Value> {
    rig.realtime.sent.lock().unwrap().last().expect("a send").1["spans"]
        .as_array()
        .expect("spans")
        .clone()
}

fn has_party(spans: &[Value]) -> bool {
    spans.iter().any(|span| {
        span["type"] == "EMOJI" && span["emojiId"] == PARTY && span["text"] == ":party:"
    })
}

#[tokio::test]
async fn a_typed_custom_emoji_sends_its_id_and_opening_the_channel_asks_for_the_list() {
    let mut rig = emoji_rig(vec![]).await;
    assert_eq!(rig.backend.emoji_requests.load(Ordering::SeqCst), 1);
    rig.realtime.ack_ok("m-1");
    rig.core
        .send_message(channel(), draft("hi :party:"))
        .await
        .unwrap();
    rig.settle().await;
    assert!(has_party(&sent_spans(&rig)));
}

#[tokio::test]
async fn a_picked_custom_emoji_inserted_as_text_sends_its_id() {
    let mut rig = emoji_rig(vec![]).await;
    rig.realtime.ack_ok("m-1");
    // The picker inserts `:name:` as text, with no draft mention.
    rig.core
        .send_message(channel(), draft("look :party:"))
        .await
        .unwrap();
    rig.settle().await;
    assert!(has_party(&sent_spans(&rig)));
}

#[tokio::test]
async fn a_custom_emoji_goes_as_typed_until_the_list_loads() {
    let mut rig = emoji_base(vec![]).await;
    assert_eq!(rig.backend.emoji_requests.load(Ordering::SeqCst), 0);
    rig.realtime.ack_ok("m-1");
    rig.core
        .send_message(channel(), draft(":party:"))
        .await
        .unwrap();
    rig.settle().await;
    let spans = sent_spans(&rig);
    assert_eq!(spans[0]["type"], "PLAINTEXT");
    assert_eq!(spans[0]["text"], ":party:");

    rig.core.open_conversation(channel()).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.emoji_requests.load(Ordering::SeqCst), 1);
    rig.realtime.ack_ok("m-2");
    rig.core
        .send_message(channel(), draft(":party:"))
        .await
        .unwrap();
    rig.settle().await;
    assert!(has_party(&sent_spans(&rig)));
}

#[tokio::test]
async fn a_custom_emoji_in_code_stays_text() {
    let mut rig = emoji_rig(vec![]).await;
    rig.realtime.ack_ok("m-1");
    rig.core
        .send_message(channel(), draft("`:party:` and :party:"))
        .await
        .unwrap();
    rig.settle().await;
    let spans = sent_spans(&rig);
    assert!(has_party(&spans));
    assert!(spans.iter().any(|span| {
        span["type"] == "PLAINTEXT" && span["text"] == ":party:" && span["code"] == true
    }));
}

#[tokio::test]
async fn an_unknown_custom_emoji_goes_as_typed() {
    let mut rig = emoji_rig(vec![]).await;
    rig.realtime.ack_ok("m-1");
    rig.core
        .send_message(channel(), draft(":nope: :party:"))
        .await
        .unwrap();
    rig.settle().await;
    let spans = sent_spans(&rig);
    assert!(has_party(&spans));
    assert!(spans.iter().any(|span| {
        span["type"] != "EMOJI"
            && span["text"]
                .as_str()
                .is_some_and(|text| text.contains(":nope:"))
    }));
}

#[tokio::test]
async fn a_custom_emoji_in_a_thread_uses_its_parent_channels_community() {
    let mut rig = emoji_rig(vec![message("parent", "ava", "hello")]).await;
    let thread = Conversation::Thread {
        parent_message_id: "parent".into(),
    };
    rig.core.open_conversation(thread.clone()).await.unwrap();
    rig.settle().await;
    rig.realtime.ack_ok("m-1");
    rig.core
        .send_message(thread, draft(":party:"))
        .await
        .unwrap();
    rig.settle().await;
    assert!(has_party(&sent_spans(&rig)));
}

/// A channel of 120 messages with a thread under `m-100`, open at the newest with the thread beside
/// it, then jumped back to `m-0`: the thread's parent has left the loaded rows.
async fn thread_with_its_parent_unloaded(replies: Vec<MessageDto>) -> (Rig, Conversation) {
    let mut rows = history("m", 120);
    rows.extend(replies.clone());
    let rig = emoji_base(rows).await;
    rig.backend
        .thread_replies
        .lock()
        .unwrap()
        .insert("m-100".into(), replies);
    let mut rig = rig;
    rig.core.open_conversation(channel()).await.unwrap();
    let thread = Conversation::Thread {
        parent_message_id: "m-100".into(),
    };
    rig.core.open_conversation(thread.clone()).await.unwrap();
    rig.core
        .open_conversation_at(channel(), "m-0".into())
        .await
        .unwrap();
    rig.settle().await;
    (rig, thread)
}

fn reply_by_me(id: &str) -> MessageDto {
    let mut value = message_json(id, ME, "reply");
    value["parentMessageId"] = json!("m-100");
    dto(value)
}

#[tokio::test]
async fn a_custom_emoji_sent_in_a_thread_works_once_its_parent_has_left_the_channels_rows() {
    let (mut rig, thread) = thread_with_its_parent_unloaded(vec![]).await;
    rig.realtime.ack_ok("m-1");
    rig.core
        .send_message(thread, draft(":party:"))
        .await
        .unwrap();
    rig.settle().await;
    assert!(has_party(&sent_spans(&rig)));
}

#[tokio::test]
async fn a_custom_emoji_in_an_edit_of_a_reply_works_once_the_parent_has_left_the_channels_rows() {
    let reply = reply_by_me("reply-1");
    let (rig, _thread) = thread_with_its_parent_unloaded(vec![reply]).await;
    rig.core
        .edit_message("reply-1".into(), draft("after :party:"), None)
        .await
        .unwrap();
    let stored = rig.backend.messages.lock().unwrap()[CHANNEL]
        .iter()
        .find(|message| message.id == "reply-1")
        .cloned()
        .unwrap();
    let spans: Vec<Value> = stored
        .spans
        .iter()
        .map(|span| serde_json::to_value(span).unwrap())
        .collect();
    assert!(has_party(&spans));
}

#[tokio::test]
async fn a_custom_emoji_typed_in_an_edit_resolves_from_its_channels_community() {
    let id = uuid(1);
    let rig = emoji_rig(vec![message(&id, ME, "before")]).await;
    rig.core
        .edit_message(id.clone(), draft("after :party:"), None)
        .await
        .unwrap();
    let stored = rig.backend.messages.lock().unwrap()[CHANNEL]
        .iter()
        .find(|message| message.id == id)
        .cloned()
        .unwrap();
    let spans: Vec<Value> = stored
        .spans
        .iter()
        .map(|span| serde_json::to_value(span).unwrap())
        .collect();
    assert!(has_party(&spans));
}

#[tokio::test]
async fn a_custom_emoji_in_a_dm_goes_as_typed() {
    let mut rig = emoji_rig(vec![]).await;
    rig.realtime.ack_ok("m-1");
    rig.core
        .send_message(channel(), draft(":party:"))
        .await
        .unwrap();
    rig.settle().await;
    assert!(has_party(&sent_spans(&rig)));

    let dm = Conversation::DirectMessage { id: "dm-1".into() };
    rig.realtime.ack_ok("m-2");
    rig.core.send_message(dm, draft(":party:")).await.unwrap();
    rig.settle().await;
    let spans = sent_spans(&rig);
    assert_eq!(spans[0]["type"], "PLAINTEXT");
    assert_eq!(spans[0]["text"], ":party:");
}

fn views(events: &[CoreEvent]) -> Vec<ViewKey> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::ViewChanged { view } => Some(view.clone()),
            _ => None,
        })
        .collect()
}

// --- Edit ---

#[tokio::test]
async fn an_edit_shows_at_once_and_then_takes_the_servers_answer() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, ME, "before")]).await;
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.edit_message(id, draft("after"), None).await })
    })
    .await;
    assert_eq!(rig.row(&id).display, "after");
    assert!(rig.row(&id).edit_pending);
    assert!(rig.row(&id).edited);

    gate.send(()).unwrap();
    task.await.unwrap().unwrap();
    rig.sync();
    assert_eq!(rig.row(&id).display, "after");
    assert!(!rig.row(&id).edit_pending);
    assert_eq!(rig.backend.action_calls(), vec![format!("update {id}")]);
}

#[tokio::test]
async fn a_refused_edit_puts_the_row_back() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, ME, "before")]).await;
    rig.backend.fail_next("update", refusal(403, "FORBIDDEN"));
    let error = rig
        .core
        .edit_message(id.clone(), draft("after"), None)
        .await
        .unwrap_err();
    // The server's words, shown as they are (`CoreError::Refused`).
    assert_eq!(
        error,
        CoreError::Refused {
            code: "FORBIDDEN".into(),
            message: "refused: FORBIDDEN".into(),
        }
    );
    assert_eq!(error.to_string(), "refused: FORBIDDEN");
    rig.sync();
    assert_eq!(rig.row(&id).display, "before");
    assert!(!rig.row(&id).edited);
    assert!(!rig.row(&id).edit_pending);
}

#[tokio::test]
async fn an_edit_the_server_finds_too_long_shows_its_message() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, ME, "before")]).await;
    let mut too_long = refusal(400, "MESSAGE_TOO_LONG");
    too_long.message = "Messages can be at most 4000 characters.".into();
    rig.backend.fail_next("update", too_long);
    let error = rig
        .core
        .edit_message(id.clone(), draft("after"), None)
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Messages can be at most 4000 characters."
    );
    rig.sync();
    assert_eq!(rig.row(&id).display, "before");
}

#[tokio::test]
async fn an_edit_over_the_limit_is_refused_before_anything_changes() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, ME, "before")]).await;
    // Before the server's limit is known (or from a server older than it) there is none.
    rig.core
        .edit_message(id.clone(), draft(&"a".repeat(5000)), None)
        .await
        .unwrap();
    rig.backend.w3.answer(
        "public_settings",
        serde_json::json!({
            "name": "Test", "registrationMode": "OPEN", "maxFileSizeBytes": 1000,
            "gifSearchEnabled": false, "passwordResetEnabled": true,
            "desktopBrowserLogin": false, "maxMessageLength": 4000,
        }),
    );
    rig.core.probe_server("http://server".into()).await.unwrap();
    let calls = rig.backend.action_calls().len();
    let error = rig
        .core
        .edit_message(id.clone(), draft(&"a".repeat(4001)), None)
        .await
        .unwrap_err();
    assert!(
        matches!(&error, CoreError::Refused { code, .. } if code == "MESSAGE_TOO_LONG"),
        "{error:?}"
    );
    rig.sync();
    assert_eq!(
        rig.row(&id).display,
        "a".repeat(5000),
        "the refused edit changed nothing"
    );
    assert!(!rig.row(&id).edit_pending);
    assert_eq!(rig.backend.action_calls().len(), calls, "nothing sent");
    // At the limit is fine.
    rig.core
        .edit_message(id.clone(), draft(&"a".repeat(4000)), None)
        .await
        .unwrap();
}

#[tokio::test]
async fn an_update_from_the_server_during_an_edit_stands() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, ME, "before")]).await;
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.edit_message(id, draft("mine"), None).await })
    })
    .await;
    let mut newer = message_json(&id, ME, "from another device");
    newer["editedAt"] = json!("2026-09-22T20:00:00Z");
    rig.core
        .ingest(event("updateMessage", json!({ "message": newer })));
    gate.send(()).unwrap();
    task.await.unwrap().unwrap();
    rig.sync();
    assert_eq!(rig.row(&id).display, "from another device");
    assert!(!rig.row(&id).edit_pending);
}

#[tokio::test]
async fn a_refused_edit_leaves_a_newer_server_update_alone() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, ME, "before")]).await;
    rig.backend.fail_next("update", refusal(500, "INTERNAL"));
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.edit_message(id, draft("mine"), None).await })
    })
    .await;
    rig.core.ingest(event(
        "updateMessage",
        json!({ "message": message_json(&id, ME, "newer") }),
    ));
    gate.send(()).unwrap();
    assert!(task.await.unwrap().is_err());
    rig.sync();
    assert_eq!(rig.row(&id).display, "newer");
}

#[tokio::test]
async fn an_edit_keeps_formatting_mentions_and_emoji() {
    let id = uuid(1);
    let channel_id = uuid(77);
    // The contract types every id in a span as a UUID, as the backend issues them.
    let (ava, crew, party) = (uuid(78), uuid(79), uuid(80));
    let spans = json!([
        { "type": "PLAINTEXT", "text": "bold", "bold": true },
        { "type": "PLAINTEXT", "text": " and " },
        { "type": "PLAINTEXT", "text": "slanted", "italic": true },
        { "type": "PLAINTEXT", "text": " " },
        { "type": "USER_MENTION", "text": "@ava", "userId": ava },
        { "type": "PLAINTEXT", "text": " in " },
        { "type": "CHANNEL_MENTION", "channelId": channel_id },
        { "type": "PLAINTEXT", "text": " with " },
        { "type": "ALIAS_MENTION", "text": "@crew", "aliasId": crew },
        { "type": "PLAINTEXT", "text": " " },
        { "type": "EMOJI", "text": ":party:", "emojiId": party },
    ]);
    let mut rig = rig_with(vec![with_spans(&id, ME, spans)]).await;

    let mut edit = rig.core.edit_draft(id.clone()).expect("a draft");
    assert_eq!(
        edit.text,
        "**bold** and _slanted_ @ava in #private-channel with @crew :party:"
    );
    let kinds: Vec<MentionKind> = edit.mentions.iter().map(|m| m.kind).collect();
    assert_eq!(
        kinds,
        vec![
            MentionKind::User,
            MentionKind::Channel,
            MentionKind::Alias,
            MentionKind::Emoji
        ]
    );
    edit.text.push_str(" more");
    rig.core.edit_message(id.clone(), edit, None).await.unwrap();

    let stored = rig.backend.messages.lock().unwrap()[CHANNEL]
        .iter()
        .find(|message| message.id == id)
        .cloned()
        .unwrap();
    let field = |kind: &str| -> Vec<Value> {
        stored
            .spans
            .iter()
            .map(|span| serde_json::to_value(span).unwrap())
            .filter(|span| span["type"] == kind)
            .collect()
    };
    assert!(
        field("PLAINTEXT")
            .iter()
            .any(|s| s["text"] == "bold" && s["bold"] == true)
    );
    assert!(
        field("PLAINTEXT")
            .iter()
            .any(|s| s["text"] == "slanted" && s["italic"] == true)
    );
    assert_eq!(field("USER_MENTION")[0]["userId"], ava);
    assert_eq!(field("CHANNEL_MENTION")[0]["channelId"], channel_id);
    assert_eq!(field("ALIAS_MENTION")[0]["aliasId"], crew);
    assert_eq!(field("EMOJI")[0]["emojiId"], party);
    rig.sync();
    let row = rig.row(&id);
    assert!(row.display.ends_with(" more"), "{}", row.display);
    assert!(row.display.contains("@ava"), "{}", row.display);
}

#[tokio::test]
async fn a_community_mention_survives_the_draft() {
    let id = uuid(1);
    let spans = json!([
        { "type": "COMMUNITY_MENTION", "text": "@everyone-here", "communityId": "community-1" },
    ]);
    let rig = rig_with(vec![with_spans(&id, ME, spans)]).await;
    let edit = rig.core.edit_draft(id).unwrap();
    assert_eq!(edit.mentions[0].kind, MentionKind::Community);
    let spans = draft_to_spans(&edit);
    assert_eq!(spans[0].kind, "COMMUNITY_MENTION");
    assert_eq!(spans[0].community_id.as_deref(), Some("community-1"));
}

#[tokio::test]
async fn only_the_author_edits_and_an_edit_adds_no_files() {
    let (mine, theirs) = (uuid(1), uuid(2));
    let rig = rig_with(vec![message(&theirs, "ava", "x"), message(&mine, ME, "y")]).await;
    assert!(
        rig.core
            .edit_message(theirs, draft("no"), None)
            .await
            .is_err()
    );
    let with_file = MessageDraft {
        files: vec![semaphore_core::model::OutgoingFile {
            name: "a.txt".into(),
            mime_type: "text/plain".into(),
            body: semaphore_core::model::FileBody::Bytes(vec![1]),
        }],
        ..draft("files")
    };
    assert!(rig.core.edit_message(mine, with_file, None).await.is_err());
    assert!(rig.backend.action_calls().is_empty());
}

#[tokio::test]
async fn an_attachment_carries_the_servers_measurements() {
    let id = uuid(1);
    let mut value = message_json(&id, ME, "a picture and a document");
    value["attachments"] = json!([
        { "id": "f1", "filename": "f1.png", "mimeType": "image/png", "fileType": "IMAGE", "size": 10,
          "hasThumbnail": true, "width": 1920, "height": 1080 },
        { "id": "f2", "filename": "f2.png", "mimeType": "image/png", "fileType": "IMAGE", "size": 10,
          "hasThumbnail": false, "width": null, "height": null },
    ]);
    let rig = rig_with(vec![dto(value)]).await;
    let files = &rig.row(&id).attachments;
    assert_eq!((files[0].width, files[0].height), (Some(1920), Some(1080)));
    assert_eq!(
        (files[1].width, files[1].height),
        (None, None),
        "a file the server never measured"
    );
}

#[tokio::test]
async fn an_edit_can_remove_attachments() {
    let id = uuid(1);
    let mut value = message_json(&id, ME, "files");
    let file = |id: &str| json!({ "id": id, "filename": format!("{id}.png"), "mimeType": "image/png", "fileType": "IMAGE", "size": 10, "hasThumbnail": false });
    value["attachments"] = json!([file("f1"), file("f2")]);
    let mut rig = rig_with(vec![dto(value)]).await;
    rig.core
        .edit_message(id.clone(), draft("files"), Some(vec!["f2".into()]))
        .await
        .unwrap();
    rig.sync();
    let kept: Vec<&str> = rig
        .row(&id)
        .attachments
        .iter()
        .map(|file| file.file_id.as_str())
        .collect();
    assert_eq!(kept, vec!["f2"]);
}

// --- What the channel's capabilities add (the backend's `pin`, `deleteAny`, `seeRemoved`) ---

/// A channel of `community`, as the channels list sends it: `community_of_channel` needs it to
/// find the community's capability list.
fn channel_json(community: &str) -> Value {
    json!({
        "id": CHANNEL, "name": "general", "communityId": community, "type": "TEXT",
        "position": 1, "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

/// A community's capabilities, the channel's flags as the server derived them from its roles.
fn capabilities_json(community: &str, pin: bool, delete_any: bool, see_removed: bool) -> Value {
    json!({
        "communityId": community,
        "channels": [{
            "channelId": CHANNEL, "view": true, "post": true, "attach": true, "react": true,
            "threadReply": true, "connect": true, "speak": true, "video": true, "share": true,
            "managePermissions": false, "postingRoleNames": [],
            "pin": pin, "deleteAny": delete_any, "seeRemoved": see_removed,
            "timedOutUntil": null,
        }],
    })
}

/// A rig whose channel sits in `comm`, with the community's capabilities loaded: they're in
/// place before sign-in, so the queries that open the community read them.
async fn rig_with_capabilities(
    rows: Vec<MessageDto>,
    pin: bool,
    delete_any: bool,
    see_removed: bool,
) -> Rig {
    let rig = Rig::new();
    *rig.backend.channels.lock().unwrap() = vec![channel_json("comm")];
    *rig.backend.capabilities.lock().unwrap() =
        Some(capabilities_json("comm", pin, delete_any, see_removed));
    let rig = rig.signed_in().await;
    let rig = rig.open_channel(rows).await;
    rig.core.channels("comm".into());
    rig
}

#[tokio::test]
async fn the_channels_capabilities_decide_pin_and_removal_when_present() {
    // No roles are loaded at all: the capability list alone answers.
    let mut rig =
        rig_with_capabilities(vec![message(&uuid(1), "ava", "x")], true, true, false).await;
    rig.settle().await;
    let moderation = rig.core.channel_moderation(CHANNEL.into());
    assert_eq!(moderation.state, LoadState::Ready);
    assert_eq!(
        moderation.allowed,
        ChannelModeration {
            // Unpin has no capability of its own: the roles alone say, and none are loaded.
            pin: true,
            unpin: false,
            remove_any: true
        }
    );

    // The roles say yes and the channel itself says no: the channel's answer wins, as the server
    // would enforce it.
    let mut rig =
        rig_with_capabilities(vec![message(&uuid(2), "ava", "y")], false, false, false).await;
    rig.backend.make_moderator();
    rig.core.channel_moderation(CHANNEL.into());
    rig.settle().await;
    let moderation = rig.core.channel_moderation(CHANNEL.into());
    assert_eq!(moderation.state, LoadState::Ready);
    assert_eq!(
        moderation.allowed,
        ChannelModeration {
            pin: false,
            unpin: true,
            remove_any: false
        }
    );
    let error = rig.core.delete_message(uuid(2), None).await.unwrap_err();
    assert!(error.to_string().contains("can't remove"), "{error}");
}

#[tokio::test]
async fn without_a_capability_list_the_roles_decide() {
    let rig = rig_with(vec![message(&uuid(1), "ava", "x")]).await;
    rig.backend.make_moderator();
    assert!(
        rig.core.channel_moderation(CHANNEL.into()).state == LoadState::Loading,
        "no list, no roles yet"
    );
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.core.channel_moderation(CHANNEL.into()).allowed,
        ChannelModeration {
            pin: true,
            unpin: true,
            remove_any: true
        }
    );
}

#[tokio::test]
async fn see_removed_decides_who_keeps_a_removed_row() {
    // Allowed to see removed messages by the channel, though not to remove them.
    let id = uuid(1);
    let mut rig =
        rig_with_capabilities(vec![message(&id, "ava", "kept")], false, false, true).await;
    rig.settle().await;
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null }),
    ));
    rig.sync();
    assert!(rig.row(&id).removed, "kept, shown removed");

    // A moderator by role, but this channel withholds it: the row goes.
    let id = uuid(2);
    let mut rig = rig_with_capabilities(vec![message(&id, "ava", "gone")], true, true, false).await;
    rig.backend.make_moderator();
    rig.settle().await;
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null }),
    ));
    rig.sync();
    assert!(rig.ids().is_empty());
}

// --- An older server's capabilities (v0.8.x, v0.9.0: no `pin`, `deleteAny`, `seeRemoved`) ---

/// A rig like [`rig_with_capabilities`], but the list is what a server below v0.10.0 sends.
async fn rig_with_old_capabilities(rows: Vec<MessageDto>, moderator: bool) -> Rig {
    let rig = Rig::new();
    *rig.backend.channels.lock().unwrap() = vec![channel_json("comm")];
    let mut list = capabilities_json("comm", false, false, false);
    for field in ["pin", "deleteAny", "seeRemoved"] {
        list["channels"][0].as_object_mut().unwrap().remove(field);
    }
    *rig.backend.capabilities.lock().unwrap() = Some(list);
    if moderator {
        rig.backend.make_moderator();
    }
    let rig = rig.signed_in().await;
    let rig = rig.open_channel(rows).await;
    rig.core.channels("comm".into());
    rig
}

#[tokio::test]
async fn an_older_servers_capabilities_decode_and_leave_pin_and_removal_to_the_roles() {
    let mut rig = rig_with_old_capabilities(vec![message(&uuid(1), "ava", "x")], true).await;
    rig.settle().await;
    // The list decoded: the channel's own flags are there.
    let row = rig.core.channels("comm".into()).remove(0);
    assert!(row.permissions.expect("the list decoded").post);
    // Its pin and removal wait for the roles, then follow them.
    rig.core.channel_moderation(CHANNEL.into());
    rig.settle().await;
    let moderation = rig.core.channel_moderation(CHANNEL.into());
    assert_eq!(moderation.state, LoadState::Ready);
    assert_eq!(
        moderation.allowed,
        ChannelModeration {
            pin: true,
            unpin: true,
            remove_any: true
        }
    );

    // Not a moderator: the roles say no.
    let mut rig = rig_with_old_capabilities(vec![message(&uuid(2), "ava", "y")], false).await;
    rig.core.channel_moderation(CHANNEL.into());
    rig.settle().await;
    let moderation = rig.core.channel_moderation(CHANNEL.into());
    assert_eq!(moderation.state, LoadState::Ready);
    assert_eq!(moderation.allowed, ChannelModeration::default());
}

#[tokio::test]
async fn an_older_servers_capabilities_leave_see_removed_to_the_roles() {
    // A moderator by role: the removed row stays, shown removed.
    let id = uuid(1);
    let mut rig = rig_with_old_capabilities(vec![message(&id, "ava", "kept")], true).await;
    rig.core.channel_moderation(CHANNEL.into());
    rig.settle().await;
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null }),
    ));
    rig.sync();
    assert!(rig.row(&id).removed, "kept, shown removed");

    // No such role: the row goes.
    let id = uuid(2);
    let mut rig = rig_with_old_capabilities(vec![message(&id, "ava", "gone")], false).await;
    rig.core.channel_moderation(CHANNEL.into());
    rig.settle().await;
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null }),
    ));
    rig.sync();
    assert!(rig.ids().is_empty());
}

// --- Delete and removal ---

#[tokio::test]
async fn deleting_my_message_is_a_hard_delete() {
    let (mine, other) = (uuid(1), uuid(2));
    let mut rig = rig_with(vec![message(&mine, ME, "x"), message(&other, "ava", "y")]).await;
    rig.core.delete_message(mine.clone(), None).await.unwrap();
    rig.sync();
    assert_eq!(rig.ids(), vec![other.clone()]);
    assert_eq!(rig.backend.action_calls(), vec![format!("remove {mine}")]);
    // The event that follows changes nothing.
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": mine, "channelId": CHANNEL, "directMessageGroupId": null }),
    ));
    rig.sync();
    assert_eq!(rig.ids(), vec![other]);
}

#[tokio::test]
async fn a_failed_delete_leaves_the_row() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, ME, "x")]).await;
    rig.backend.fail_next("remove", refusal(500, "INTERNAL"));
    assert!(rig.core.delete_message(id.clone(), None).await.is_err());
    rig.sync();
    assert_eq!(rig.ids(), vec![id]);
}

#[tokio::test]
async fn a_moderator_removes_someone_elses_message_and_keeps_seeing_it() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "rude")]).await;
    rig.backend.make_moderator();
    rig.core
        .delete_message(id.clone(), Some("spam".into()))
        .await
        .unwrap();
    rig.sync();
    assert_eq!(
        rig.backend.action_calls(),
        vec![
            format!("roles {CHANNEL}"),
            format!("remove_as_mod {id} spam")
        ]
    );
    let row = rig.row(&id);
    assert!(row.removed);
    assert_eq!(row.display, "rude");
    assert_eq!(row.removed_reason.as_deref(), Some("spam"));
    assert_eq!(
        row.removed_by.as_ref().map(|user| user.id.as_str()),
        Some(ME)
    );
}

#[tokio::test]
async fn without_the_permission_someone_elses_message_stays() {
    let (theirs, in_dm) = (uuid(1), uuid(2));
    let mut dm_message = message_json(&in_dm, "ava", "dm");
    dm_message["channelId"] = Value::Null;
    dm_message["directMessageGroupId"] = json!("dm-1");
    let mut rig = rig_with(vec![message(&theirs, "ava", "x")]).await;
    assert!(rig.core.delete_message(theirs.clone(), None).await.is_err());
    assert_eq!(rig.backend.action_calls(), vec![format!("roles {CHANNEL}")]);
    rig.sync();
    assert!(!rig.row(&theirs).removed);
    // Never someone else's in a DM, moderator or not. (Not loaded: refused before any call.)
    rig.backend.make_moderator();
    assert!(rig.core.delete_message(in_dm, None).await.is_err());
}

#[tokio::test]
async fn a_moderator_keeps_a_removed_row_and_loses_a_deleted_one() {
    let (removed, deleted) = (uuid(1), uuid(2));
    let mut rig = rig_with(vec![
        message(&removed, "ava", "kept"),
        message(&deleted, "ava", "gone"),
    ])
    .await;
    rig.backend.make_moderator();
    rig.core.channel_moderation(CHANNEL.into());
    rig.core.run_until_idle().await;
    let moderation = rig.core.channel_moderation(CHANNEL.into());
    assert_eq!(moderation.state, LoadState::Ready);
    assert_eq!(
        moderation.allowed,
        ChannelModeration {
            pin: true,
            unpin: true,
            remove_any: true
        }
    );
    let mut server_copy = message_json(&removed, "ava", "kept");
    server_copy["deletedAt"] = json!("2026-09-22T19:00:00Z");
    server_copy["deletedBy"] = json!("mod-2");
    server_copy["deletedByReason"] = json!("off topic");
    rig.backend
        .actions
        .found
        .lock()
        .unwrap()
        .insert(removed.clone(), dto(server_copy));

    for id in [&removed, &deleted] {
        rig.core.ingest(event(
            "deleteMessage",
            json!({ "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null }),
        ));
    }
    rig.sync();
    assert!(
        rig.row(&removed).removed,
        "removed at once, until the server says which"
    );
    rig.settle().await;
    assert_eq!(rig.ids(), vec![removed.clone()]);
    let row = rig.row(&removed);
    assert!(row.removed);
    assert_eq!(row.display, "kept");
    assert_eq!(row.removed_reason.as_deref(), Some("off topic"));
    assert!(
        rig.backend
            .action_calls()
            .contains(&format!("find_one {deleted}"))
    );
}

#[tokio::test]
async fn a_hard_removal_takes_the_row_from_a_moderator_too() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "gone")]).await;
    rig.backend.make_moderator();
    rig.core.channel_moderation(CHANNEL.into());
    rig.core.run_until_idle().await;
    rig.core.ingest(event(
        "deleteMessage",
        json!({
            "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null,
            "removal": "hard",
        }),
    ));
    rig.sync();
    assert!(rig.ids().is_empty(), "a hard delete leaves no row");
    assert!(
        !rig.backend
            .action_calls()
            .iter()
            .any(|call| call.starts_with("find_one")),
        "nothing to read again"
    );
}

#[tokio::test]
async fn a_soft_removal_keeps_the_row_for_a_reader_who_may_see_removed() {
    let id = uuid(1);
    let mut rig = rig_with_capabilities(vec![message(&id, "ava", "rude")], true, true, true).await;
    rig.settle().await;
    let mut server_copy = message_json(&id, "ava", "rude");
    server_copy["deletedAt"] = json!("2026-09-22T19:00:00Z");
    server_copy["deletedByReason"] = json!("spam");
    rig.backend
        .actions
        .found
        .lock()
        .unwrap()
        .insert(id.clone(), dto(server_copy));
    rig.core.ingest(event(
        "deleteMessage",
        json!({
            "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null,
            "removal": "soft",
        }),
    ));
    rig.sync();
    assert!(rig.row(&id).removed);
    rig.settle().await;
    let row = rig.row(&id);
    assert!(row.removed);
    assert_eq!(row.display, "rude");
    assert_eq!(row.removed_reason.as_deref(), Some("spam"));
}

#[tokio::test]
async fn a_soft_removal_takes_the_row_from_a_reader_who_may_not() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "rude")]).await;
    rig.core.ingest(event(
        "deleteMessage",
        json!({
            "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null,
            "removal": "soft",
        }),
    ));
    rig.settle().await;
    assert!(rig.ids().is_empty(), "as on the web");
}

#[tokio::test]
async fn a_reader_without_the_permission_loses_the_row_at_once() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null }),
    ));
    rig.settle().await;
    assert!(rig.ids().is_empty());
    assert!(
        !rig.backend
            .action_calls()
            .iter()
            .any(|call| call.starts_with("find_one"))
    );
}

#[tokio::test]
async fn a_removed_row_shows_what_the_server_sent() {
    let (blank, whole) = (uuid(1), uuid(2));
    let mut blanked = message_json(&blank, "ava", "");
    blanked["spans"] = json!([]);
    blanked["deletedAt"] = json!("2026-09-22T19:00:00Z");
    let mut kept = message_json(&whole, "ava", "still here");
    kept["deletedAt"] = json!("2026-09-22T19:00:00Z");
    kept["deletedByReason"] = json!("spam");
    let rig = rig_with(vec![dto(blanked), dto(kept)]).await;
    assert!(rig.row(&blank).removed);
    assert_eq!(rig.row(&blank).display, "");
    assert!(rig.row(&whole).removed);
    assert_eq!(rig.row(&whole).display, "still here");
    assert_eq!(rig.row(&whole).removed_reason.as_deref(), Some("spam"));
}

// --- Pins ---

#[tokio::test]
async fn a_pin_shows_at_once_and_refreshes_the_list() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    assert_eq!(
        rig.core.pinned_messages(CHANNEL.into()).state,
        LoadState::Loading
    );
    rig.settle().await;
    assert_eq!(rig.core.pinned_messages(CHANNEL.into()).rows.len(), 0);

    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.pin_message(id, None).await })
    })
    .await;
    assert!(rig.row(&id).pinned);
    assert_eq!(
        rig.row(&id).pinned_by.as_ref().map(|user| user.id.as_str()),
        Some(ME)
    );
    let pinned = rig.backend.messages.lock().unwrap()[CHANNEL][0].clone();
    rig.backend.set_pins(&[MessageDto {
        pinned: true,
        ..pinned
    }]);
    gate.send(()).unwrap();
    task.await.unwrap().unwrap();
    rig.settle().await;
    let list = rig.core.pinned_messages(CHANNEL.into());
    assert_eq!(list.state, LoadState::Ready);
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.rows[0].row.display, "x");
    assert_eq!(list.rows[0].row.author.id, "ava");
    let pins_reads = rig
        .backend
        .action_calls()
        .iter()
        .filter(|call| call.starts_with("pins"))
        .count();
    assert_eq!(pins_reads, 2);
}

#[tokio::test]
async fn a_refused_pin_goes_back() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.backend.fail_next("pin", refusal(403, "FORBIDDEN"));
    assert!(rig.core.pin_message(id.clone(), None).await.is_err());
    rig.sync();
    assert!(!rig.row(&id).pinned);
    assert!(rig.row(&id).pinned_by.is_none());
}

#[tokio::test]
async fn an_unpin_leaves_the_list_at_once_and_comes_back_if_refused() {
    let (first, second) = (uuid(1), uuid(2));
    let mut a = message_json(&first, "ava", "one");
    a["pinned"] = json!(true);
    let mut b = message_json(&second, "ava", "two");
    b["pinned"] = json!(true);
    let rows = vec![dto(b), dto(a)];
    let mut rig = rig_with(rows.clone()).await;
    rig.backend.set_pins(&[rows[1].clone(), rows[0].clone()]);
    rig.core.pinned_messages(CHANNEL.into());
    rig.settle().await;
    assert_eq!(rig.core.pinned_messages(CHANNEL.into()).rows.len(), 2);

    rig.backend.fail_next("unpin", refusal(500, "INTERNAL"));
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.unpin_message(id, None).await })
    })
    .await;
    let during = rig.core.pinned_messages(CHANNEL.into());
    assert_eq!(during.rows.len(), 1);
    assert!(!rig.row(&first).pinned);
    gate.send(()).unwrap();
    assert!(task.await.unwrap().is_err());
    rig.sync();
    let after: Vec<String> = rig
        .core
        .pinned_messages(CHANNEL.into())
        .rows
        .iter()
        .filter_map(|pin| pin.row.id.clone())
        .collect();
    assert_eq!(after, vec![first.clone(), second]);
    assert!(rig.row(&first).pinned);
}

#[tokio::test]
async fn a_delete_takes_a_message_out_of_the_pins_and_a_failed_list_says_so() {
    let id = uuid(1);
    let mut pinned = message_json(&id, "ava", "x");
    pinned["pinned"] = json!(true);
    let mut rig = rig_with(vec![dto(pinned.clone())]).await;
    rig.backend.set_pins(&[dto(pinned)]);
    rig.core.pinned_messages(CHANNEL.into());
    rig.settle().await;
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null }),
    ));
    let events = rig.settle().await;
    assert!(rig.core.pinned_messages(CHANNEL.into()).rows.is_empty());
    assert!(views(&events).contains(&ViewKey::Pins {
        channel_id: CHANNEL.into()
    }));

    rig.backend.fail_next("pins", refusal(500, "INTERNAL"));
    rig.core.pinned_messages("other".into());
    rig.settle().await;
    assert!(matches!(
        rig.core.pinned_messages("other".into()).state,
        LoadState::Failed { .. }
    ));
}

// --- Reactions ---

#[tokio::test]
async fn a_reaction_shows_at_once_and_takes_the_servers_answer() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.add_reaction(id, "custom:emoji-1".into()).await })
    })
    .await;
    let reaction = rig.row(&id).reactions[0].clone();
    assert!(reaction.me);
    assert_eq!(reaction.custom_emoji_id.as_deref(), Some("emoji-1"));
    assert_eq!(reaction.user_ids, vec![ME.to_owned()]);
    gate.send(()).unwrap();
    task.await.unwrap().unwrap();
    rig.sync();
    assert_eq!(rig.row(&id).reactions[0].count, 1);

    // There already: nothing is sent.
    rig.core
        .add_reaction(id.clone(), "custom:emoji-1".into())
        .await
        .unwrap();
    assert_eq!(rig.backend.action_calls().len(), 1);

    rig.core
        .toggle_reaction(id.clone(), "custom:emoji-1".into())
        .await
        .unwrap();
    rig.sync();
    assert!(rig.row(&id).reactions.is_empty());
    assert_eq!(
        rig.backend.action_calls().last().unwrap(),
        &format!("remove_reaction {id} custom:emoji-1")
    );
}

#[tokio::test]
async fn a_refused_reaction_goes_back() {
    let id = uuid(1);
    let mut value = message_json(&id, "ava", "x");
    value["reactions"] = json!([{ "emoji": "👍", "userIds": ["ava"] }]);
    let mut rig = rig_with(vec![dto(value)]).await;
    rig.backend
        .fail_next("add_reaction", refusal(403, "FORBIDDEN"));
    assert!(
        rig.core
            .add_reaction(id.clone(), "👍".into())
            .await
            .is_err()
    );
    rig.sync();
    let reaction = &rig.row(&id).reactions[0];
    assert_eq!((reaction.count, reaction.me), (1, false));

    rig.backend
        .fail_next("remove_reaction", refusal(500, "INTERNAL"));
    rig.core
        .add_reaction(id.clone(), "🎉".into())
        .await
        .unwrap();
    assert!(
        rig.core
            .remove_reaction(id.clone(), "🎉".into())
            .await
            .is_err()
    );
    rig.sync();
    assert!(
        rig.row(&id)
            .reactions
            .iter()
            .any(|r| r.emoji == "🎉" && r.me)
    );
}

#[tokio::test]
async fn reaction_users_are_named_and_capped() {
    let id = uuid(1);
    let users: Vec<String> = (0..20).map(|n| format!("user-{n}")).collect();
    let mut value = message_json(&id, "ava", "x");
    value["reactions"] = json!([{ "emoji": "👍", "userIds": users }]);
    let mut rig = rig_with(vec![dto(value)]).await;
    let first = rig.core.reaction_users(id.clone(), "👍".into());
    assert_eq!(first.users.len(), 15);
    assert_eq!(first.more, 5);
    assert_eq!(first.users[0].username, "");
    let events = rig.settle().await;
    assert!(views(&events).contains(&ViewKey::ReactionUsers {
        message_id: id.clone(),
        emoji: "👍".into()
    }));
    let named = rig.core.reaction_users(id, "👍".into());
    assert_eq!(named.users[0].username, "user-0");
}

#[tokio::test]
async fn an_update_about_a_removed_message_shows_its_text_only_to_moderators() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let mut removed = message_json(&id, "ava", "secret");
    removed["deletedAt"] = json!("2026-09-22T19:00:00Z");
    rig.core.ingest(event(
        "updateMessage",
        json!({ "message": removed.clone() }),
    ));
    rig.sync();
    assert_eq!(rig.row(&id).display, "");

    // A moderator is shown it whole: not from the socket copy, which the server blanks, but read
    // again over REST.
    rig.backend.make_moderator();
    rig.core.channel_moderation(CHANNEL.into());
    rig.settle().await;
    rig.backend
        .actions
        .found
        .lock()
        .unwrap()
        .insert(id.clone(), dto(removed.clone()));
    rig.core
        .ingest(event("updateMessage", json!({ "message": removed })));
    rig.settle().await;
    assert_eq!(rig.row(&id).display, "secret");
}

// --- Review fixes ---

fn with_files(id: &str, author: &str, text: &str, files: &[&str]) -> MessageDto {
    let mut value = message_json(id, author, text);
    value["attachments"] = Value::Array(
        files
            .iter()
            .map(|id| json!({ "id": id, "filename": format!("{id}.png"), "mimeType": "image/png", "fileType": "IMAGE", "size": 10, "hasThumbnail": false }))
            .collect(),
    );
    dto(value)
}

fn reaction_added(
    id: &str,
    emoji: &str,
    users: &[&str],
) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "reactionAdded",
        json!({
            "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null,
            "reaction": { "emoji": emoji, "userIds": users },
        }),
    )
}

#[tokio::test]
async fn an_edit_that_names_no_attachments_leaves_them_to_the_server() {
    let id = uuid(1);
    let mut rig = rig_with(vec![with_files(&id, ME, "files", &["f1"])]).await;
    rig.core
        .edit_message(id.clone(), draft("changed"), None)
        .await
        .unwrap();
    let bodies = rig.backend.actions.update_bodies.lock().unwrap().clone();
    assert!(
        bodies[0].get("attachments").is_none(),
        "a file that finished uploading meanwhile must survive: {}",
        bodies[0]
    );
    rig.sync();
    assert_eq!(rig.row(&id).attachments.len(), 1);
}

#[tokio::test]
async fn an_edit_can_remove_every_attachment() {
    let id = uuid(1);
    let mut rig = rig_with(vec![with_files(&id, ME, "files", &["f1", "f2"])]).await;
    rig.core
        .edit_message(id.clone(), draft("files"), Some(Vec::new()))
        .await
        .unwrap();
    let bodies = rig.backend.actions.update_bodies.lock().unwrap().clone();
    assert_eq!(bodies[0]["attachments"], json!([]));
    rig.sync();
    assert!(rig.row(&id).attachments.is_empty());
}

#[tokio::test]
async fn a_refused_edit_goes_back_after_an_unrelated_change() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, ME, "before")]).await;
    rig.backend.fail_next("update", refusal(403, "FORBIDDEN"));
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.edit_message(id, draft("refused"), None).await })
    })
    .await;
    rig.core.ingest(reaction_added(&id, "👍", &["ava"]));
    gate.send(()).unwrap();
    assert!(task.await.unwrap().is_err());
    rig.sync();
    let row = rig.row(&id);
    assert_eq!(row.display, "before");
    assert!(!row.edited && !row.edit_pending);
    assert_eq!(row.reactions.len(), 1, "the reaction stays");
}

#[tokio::test]
async fn a_refused_pin_goes_back_after_an_unrelated_change() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.backend.fail_next("pin", refusal(403, "FORBIDDEN"));
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.pin_message(id, None).await })
    })
    .await;
    rig.core.ingest(reaction_added(&id, "👍", &["ava"]));
    gate.send(()).unwrap();
    assert!(task.await.unwrap().is_err());
    rig.sync();
    assert!(!rig.row(&id).pinned);
    assert_eq!(rig.row(&id).reactions.len(), 1);
}

#[tokio::test]
async fn a_second_edit_before_the_first_answers() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, ME, "before")]).await;
    let (first_gate, first) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.edit_message(id, draft("one"), None).await })
    })
    .await;
    let (second_gate, second) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.edit_message(id, draft("two"), None).await })
    })
    .await;
    assert_eq!(rig.row(&id).display, "two");

    // The first is refused: the second is still on its way, and its text stays.
    rig.backend.fail_next("update", refusal(500, "INTERNAL"));
    first_gate.send(()).unwrap();
    assert!(first.await.unwrap().is_err());
    rig.sync();
    assert_eq!(rig.row(&id).display, "two");
    assert!(rig.row(&id).edit_pending, "the second hasn't answered");

    // Refused too: back to what the server last agreed, from before both.
    rig.backend.fail_next("update", refusal(500, "INTERNAL"));
    second_gate.send(()).unwrap();
    assert!(second.await.unwrap().is_err());
    rig.sync();
    assert_eq!(rig.row(&id).display, "before");
    assert!(!rig.row(&id).edit_pending);
}

#[tokio::test]
async fn a_failed_roles_read_says_so_and_a_retry_reads_them_again() {
    let mut rig = rig_with(vec![]).await;
    rig.backend.make_moderator();
    rig.backend.fail_next("roles", refusal(500, "INTERNAL"));
    assert_eq!(
        rig.core.channel_moderation(CHANNEL.into()).state,
        LoadState::Loading
    );
    rig.settle().await;
    let failed = rig.core.channel_moderation(CHANNEL.into());
    assert!(
        matches!(failed.state, LoadState::Failed { .. }),
        "{failed:?}"
    );
    assert_eq!(failed.allowed, ChannelModeration::default());

    rig.core.retry_failed();
    rig.settle().await;
    let ready = rig.core.channel_moderation(CHANNEL.into());
    assert_eq!(ready.state, LoadState::Ready);
    assert!(ready.allowed.remove_any && ready.allowed.pin);
}

#[tokio::test]
async fn edits_and_updates_reach_the_cached_pins() {
    let id = uuid(1);
    let mut pinned = message_json(&id, ME, "old text");
    pinned["pinned"] = json!(true);
    let mut rig = rig_with(vec![dto(pinned.clone())]).await;
    rig.backend.set_pins(&[dto(pinned.clone())]);
    rig.core.pinned_messages(CHANNEL.into());
    rig.settle().await;

    rig.core
        .edit_message(id.clone(), draft("edited"), None)
        .await
        .unwrap();
    let list = rig.core.pinned_messages(CHANNEL.into());
    assert_eq!(list.rows[0].row.display, "edited");
    assert_eq!(list.rows[0].row.author.id, ME);

    let mut newer = pinned;
    newer["spans"] = json!([{ "type": "PLAINTEXT", "text": "from elsewhere" }]);
    rig.core
        .ingest(event("updateMessage", json!({ "message": newer })));
    let events = rig.sync();
    assert!(views(&events).contains(&ViewKey::Pins {
        channel_id: CHANNEL.into()
    }));
    assert_eq!(
        rig.core.pinned_messages(CHANNEL.into()).rows[0].row.display,
        "from elsewhere"
    );
}

#[tokio::test]
async fn others_reactions_reach_the_cached_pins() {
    let id = uuid(1);
    let mut pinned = message_json(&id, "ava", "x");
    pinned["pinned"] = json!(true);
    let mut rig = rig_with(vec![dto(pinned.clone())]).await;
    rig.backend.set_pins(&[dto(pinned)]);
    rig.core.pinned_messages(CHANNEL.into());
    rig.settle().await;

    rig.core.ingest(reaction_added(&id, "👍", &["ava"]));
    let events = rig.sync();
    assert!(views(&events).contains(&ViewKey::Pins {
        channel_id: CHANNEL.into()
    }));
    let list = rig.core.pinned_messages(CHANNEL.into());
    assert_eq!(list.rows[0].row.reactions[0].count, 1);

    rig.core.ingest(event(
        "reactionRemoved",
        json!({
            "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null,
            "parentMessageId": null, "emoji": "👍", "reactions": [],
        }),
    ));
    rig.sync();
    let list = rig.core.pinned_messages(CHANNEL.into());
    assert!(list.rows[0].row.reactions.is_empty());
}

#[tokio::test]
async fn a_moderator_rereads_a_removed_message_instead_of_taking_the_blank_socket_copy() {
    let id = uuid(1);
    let mut kept = message_json(&id, "ava", "kept");
    kept["deletedAt"] = json!("2026-09-22T19:00:00Z");
    let mut rig = rig_with(vec![dto(kept.clone())]).await;
    rig.backend.make_moderator();
    rig.core.channel_moderation(CHANNEL.into());
    rig.settle().await;
    assert_eq!(rig.row(&id).display, "kept");

    // A link preview, say: the server blanks every broadcast of a removed message.
    let mut whole = kept.clone();
    whole["linkPreviews"] = json!([]);
    rig.backend
        .actions
        .found
        .lock()
        .unwrap()
        .insert(id.clone(), dto(whole));
    let mut blank = kept;
    blank["spans"] = json!([]);
    rig.core
        .ingest(event("updateMessage", json!({ "message": blank })));
    rig.settle().await;
    assert_eq!(rig.row(&id).display, "kept");
    assert!(
        rig.backend
            .action_calls()
            .contains(&format!("find_one {id}"))
    );
}

#[tokio::test]
async fn a_failed_reread_leaves_the_row() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "kept")]).await;
    rig.backend.make_moderator();
    rig.core.channel_moderation(CHANNEL.into());
    rig.settle().await;
    *rig.backend.actions.find_one_error.lock().unwrap() = Some(refusal(503, "UNAVAILABLE"));
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null }),
    ));
    rig.settle().await;
    assert_eq!(rig.ids(), vec![id.clone()], "only a 404 takes it away");
    assert_eq!(rig.row(&id).display, "kept");
}

#[tokio::test]
async fn a_failed_reaction_the_socket_confirmed_stays() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.backend.fail_next("add_reaction", refusal(0, "TIMEOUT"));
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.add_reaction(id, "👍".into()).await })
    })
    .await;
    // The server applied it and said so, then the answer timed out.
    rig.core.ingest(reaction_added(&id, "👍", &[ME]));
    gate.send(()).unwrap();
    assert!(task.await.unwrap().is_err());
    rig.sync();
    let reactions = &rig.row(&id).reactions;
    assert!(
        reactions.iter().any(|r| r.emoji == "👍" && r.me),
        "{reactions:?}"
    );
}

async fn until(rig: &mut Rig, what: &str, mut done: impl FnMut(&Rig) -> bool) {
    for _ in 0..10_000 {
        rig.sync();
        if done(rig) {
            return;
        }
        tokio::task::yield_now().await;
    }
    rig.sync();
    assert!(done(rig), "{what}");
}

#[tokio::test]
async fn overlapping_pins_send_in_turn_and_show_the_newest_wish() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let pin_gate = rig.backend.hold_next_action();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let pin_id = id.clone();
    let pin = tokio::spawn(async move { core.pin_message(pin_id, None).await });
    until(&mut rig, "the pin reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    assert_eq!(rig.backend.action_calls(), vec![format!("pin {id}")]);
    assert!(rig.row(&id).pinned);

    let core = rig.core.clone();
    let unpin_id = id.clone();
    let unpin = tokio::spawn(async move { core.unpin_message(unpin_id, None).await });
    until(&mut rig, "the unpin shows at once", |rig| {
        !rig.row(&id).pinned
    })
    .await;
    assert_eq!(
        rig.backend.action_calls(),
        vec![format!("pin {id}")],
        "the unpin waits for the pin's turn"
    );

    let unpin_gate = rig.backend.hold_next_action();
    pin_gate.send(()).unwrap();
    assert!(pin.await.unwrap().is_ok());
    until(&mut rig, "the unpin reaches the server", |rig| {
        rig.backend
            .action_calls()
            .iter()
            .any(|call| call == &format!("unpin {id}"))
    })
    .await;
    assert!(
        !rig.row(&id).pinned,
        "the newest wish shows during the unpin"
    );
    unpin_gate.send(()).unwrap();
    assert!(unpin.await.unwrap().is_ok());
    rig.sync();
    assert!(!rig.row(&id).pinned);
}

#[tokio::test]
async fn a_late_pin_event_does_not_overwrite_an_unpin() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.core.pin_message(id.clone(), None).await.unwrap();
    rig.sync();
    assert!(rig.row(&id).pinned);
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.unpin_message(id, None).await })
    })
    .await;
    assert!(!rig.row(&id).pinned);
    rig.core.ingest(event(
        "messagePinned",
        json!({
            "messageId": id, "channelId": CHANNEL, "pinnedBy": ME,
            "pinnedAt": "2026-09-22T19:00:00.000Z",
        }),
    ));
    rig.sync();
    assert!(!rig.row(&id).pinned, "the pending unpin stays on screen");
    gate.send(()).unwrap();
    assert!(task.await.unwrap().is_ok());
    rig.sync();
    assert!(!rig.row(&id).pinned, "and after the answer too");
}

#[tokio::test]
async fn a_refused_unpin_goes_back_to_what_someone_else_confirmed() {
    let id = uuid(1);
    let mut value = message_json(&id, "ava", "x");
    value["pinned"] = json!(true);
    let mut rig = rig_with(vec![dto(value)]).await;
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.unpin_message(id, None).await })
    })
    .await;
    assert!(!rig.row(&id).pinned);
    rig.core.ingest(event(
        "messagePinned",
        json!({
            "messageId": id, "channelId": CHANNEL, "pinnedBy": "ava",
            "pinnedAt": "2026-09-22T19:00:00.000Z",
        }),
    ));
    rig.sync();
    assert!(!rig.row(&id).pinned);
    rig.backend.fail_next("unpin", refusal(500, "INTERNAL"));
    gate.send(()).unwrap();
    assert!(task.await.unwrap().is_err());
    rig.sync();
    assert!(rig.row(&id).pinned);
    assert_eq!(
        rig.row(&id).pinned_by.as_ref().map(|user| user.id.as_str()),
        Some("ava")
    );
}

#[tokio::test]
async fn a_refused_pin_still_sends_the_queued_unpin() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let pin_gate = rig.backend.hold_next_action();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let pin_id = id.clone();
    let pin = tokio::spawn(async move { core.pin_message(pin_id, None).await });
    until(&mut rig, "the pin reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    assert!(rig.row(&id).pinned);

    let core = rig.core.clone();
    let unpin_id = id.clone();
    let unpin = tokio::spawn(async move { core.unpin_message(unpin_id, None).await });
    until(&mut rig, "the unpin shows at once", |rig| {
        !rig.row(&id).pinned
    })
    .await;
    rig.backend.fail_next("pin", refusal(500, "INTERNAL"));
    pin_gate.send(()).unwrap();
    assert!(pin.await.unwrap().is_err());
    assert!(unpin.await.unwrap().is_ok());
    rig.sync();
    assert_eq!(
        rig.backend.action_calls(),
        vec![format!("pin {id}"), format!("unpin {id}")],
        "the pin may have reached the server, so the unpin is sent"
    );
    assert!(!rig.row(&id).pinned);
}

#[tokio::test]
async fn a_409_means_the_server_already_agrees() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.backend.fail_next("pin", refusal(409, "CONFLICT"));
    assert!(rig.core.pin_message(id.clone(), None).await.is_ok());
    rig.sync();
    assert!(rig.row(&id).pinned);
    rig.backend.fail_next("unpin", refusal(409, "CONFLICT"));
    assert!(rig.core.unpin_message(id.clone(), None).await.is_ok());
    rig.sync();
    assert!(!rig.row(&id).pinned);
}

#[tokio::test]
async fn rapid_changes_send_the_first_and_the_last_wish() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let pin_gate = rig.backend.hold_next_action();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let pin_id = id.clone();
    let first = tokio::spawn(async move { core.pin_message(pin_id, None).await });
    until(&mut rig, "the first pin reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    assert!(rig.row(&id).pinned);

    let core = rig.core.clone();
    let unpin_id = id.clone();
    let unpin = tokio::spawn(async move { core.unpin_message(unpin_id, None).await });
    until(&mut rig, "the unpin shows at once", |rig| {
        !rig.row(&id).pinned
    })
    .await;
    let core = rig.core.clone();
    let pin_id = id.clone();
    let second = tokio::spawn(async move { core.pin_message(pin_id, None).await });
    until(&mut rig, "the second pin shows at once", |rig| {
        rig.row(&id).pinned
    })
    .await;

    pin_gate.send(()).unwrap();
    assert!(first.await.unwrap().is_ok());
    assert!(unpin.await.unwrap().is_ok());
    assert!(second.await.unwrap().is_ok());
    rig.sync();
    assert_eq!(
        rig.backend.action_calls(),
        vec![format!("pin {id}"), format!("pin {id}")],
        "the unpin in the middle isn't sent"
    );
    assert!(rig.row(&id).pinned);
}

#[tokio::test]
async fn an_older_reaction_answer_does_not_lose_a_newer_one() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.core
        .add_reaction(id.clone(), "👍".into())
        .await
        .unwrap();
    rig.sync();
    let answer_gate = rig.backend.hold_next_answer();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let i = id.clone();
    let remove = tokio::spawn(async move { core.toggle_reaction(i, "👍".into()).await });
    until(&mut rig, "the removal reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    assert!(
        rig.backend
            .action_calls()
            .contains(&format!("remove_reaction {id} 👍"))
    );
    let core = rig.core.clone();
    let i = id.clone();
    let add = tokio::spawn(async move { core.add_reaction(i, "❤️".into()).await });
    until(&mut rig, "the heart shows at once", |rig| {
        rig.row(&id)
            .reactions
            .iter()
            .any(|r| r.emoji == "❤️" && r.me)
    })
    .await;
    answer_gate.send(()).unwrap();
    assert!(remove.await.unwrap().is_ok());
    assert!(add.await.unwrap().is_ok());
    rig.sync();
    let reactions = &rig.row(&id).reactions;
    assert!(reactions.iter().any(|r| r.emoji == "❤️" && r.me));
    assert!(!reactions.iter().any(|r| r.emoji == "👍"));
}

#[tokio::test]
async fn an_older_reaction_answer_keeps_a_later_event() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let answer_gate = rig.backend.hold_next_answer();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let i = id.clone();
    let add = tokio::spawn(async move { core.add_reaction(i, "👍".into()).await });
    until(&mut rig, "the request reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    rig.core.ingest(reaction_added(&id, "👍", &["ava"]));
    rig.sync();
    let reaction = rig
        .row(&id)
        .reactions
        .iter()
        .find(|r| r.emoji == "👍")
        .unwrap();
    assert!(reaction.user_ids.iter().any(|id| id == "ava"));
    assert!(reaction.me);
    answer_gate.send(()).unwrap();
    assert!(add.await.unwrap().is_ok());
    rig.sync();
    let reaction = rig
        .row(&id)
        .reactions
        .iter()
        .find(|r| r.emoji == "👍")
        .unwrap();
    assert!(reaction.user_ids.iter().any(|id| id == "ava"));
    assert!(reaction.me);
}

#[tokio::test]
async fn a_refused_reaction_goes_even_when_someone_else_used_the_same_emoji_meanwhile() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (gate, task) = held(&mut rig, |core| {
        let id = uuid(1);
        Box::pin(async move { core.add_reaction(id, "👍".into()).await })
    })
    .await;
    rig.core.ingest(reaction_added(&id, "👍", &["ava"]));
    rig.sync();
    assert!(rig.row(&id).reactions[0].me, "mine shows until the answer");
    rig.backend
        .fail_next("add_reaction", refusal(500, "INTERNAL"));
    gate.send(()).unwrap();
    assert!(task.await.unwrap().is_err());
    rig.sync();
    let reactions = &rig.row(&id).reactions;
    assert_eq!(reactions[0].user_ids, vec!["ava".to_owned()]);
    assert!(!reactions[0].me);
}

#[tokio::test]
async fn a_refused_heart_leaves_thumbs_alone() {
    let id = uuid(1);
    let mut value = message_json(&id, "ava", "x");
    value["reactions"] = json!([{ "emoji": "👍", "userIds": [ME] }]);
    let mut rig = rig_with(vec![dto(value)]).await;
    let thumbs_gate = rig.backend.hold_next_action();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let i = id.clone();
    let remove_thumbs = tokio::spawn(async move { core.remove_reaction(i, "👍".into()).await });
    until(&mut rig, "the removal reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    rig.sync();
    assert!(rig.row(&id).reactions.is_empty());

    let core = rig.core.clone();
    let i = id.clone();
    let add_heart = tokio::spawn(async move { core.add_reaction(i, "❤️".into()).await });
    until(&mut rig, "the heart shows at once", |rig| {
        rig.row(&id)
            .reactions
            .iter()
            .any(|r| r.emoji == "❤️" && r.me)
    })
    .await;
    assert_eq!(
        rig.backend.action_calls().len(),
        calls + 1,
        "heart waits its turn"
    );
    rig.backend
        .fail_next("add_reaction", refusal(500, "INTERNAL"));
    thumbs_gate.send(()).unwrap();
    assert!(remove_thumbs.await.unwrap().is_ok());
    assert!(add_heart.await.unwrap().is_err());
    rig.sync();
    assert!(rig.row(&id).reactions.is_empty());

    rig.core
        .add_reaction(id.clone(), "👍".into())
        .await
        .unwrap();
    rig.sync();
    assert!(
        rig.row(&id)
            .reactions
            .iter()
            .any(|r| r.emoji == "👍" && r.me)
    );
    rig.backend
        .fail_next("add_reaction", refusal(500, "INTERNAL"));
    assert!(
        rig.core
            .add_reaction(id.clone(), "❤️".into())
            .await
            .is_err()
    );
    rig.sync();
    let reactions = &rig.row(&id).reactions;
    assert!(reactions.iter().any(|r| r.emoji == "👍" && r.me));
    assert!(!reactions.iter().any(|r| r.emoji == "❤️"));
}

#[tokio::test]
async fn a_dropped_command_frees_the_queue_and_lets_events_apply() {
    let (pinned_id, reacted_id) = (uuid(1), uuid(2));
    let mut rig = rig_with(vec![
        message(&pinned_id, "ava", "x"),
        message(&reacted_id, "ava", "y"),
    ])
    .await;
    let _gate = rig.backend.hold_next_action();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let id = pinned_id.clone();
    let aborted = tokio::spawn(async move { core.pin_message(id, None).await });
    until(&mut rig, "the pin reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    assert!(rig.row(&pinned_id).pinned);
    aborted.abort();
    assert!(aborted.await.unwrap_err().is_cancelled());
    rig.sync();
    rig.core.ingest(event(
        "messageUnpinned",
        json!({ "messageId": pinned_id, "channelId": CHANNEL, "unpinnedBy": ME }),
    ));
    rig.sync();
    assert!(
        !rig.row(&pinned_id).pinned,
        "the event lands after the drop"
    );
    let before = rig.backend.action_calls().len();
    rig.core.pin_message(pinned_id.clone(), None).await.unwrap();
    rig.sync();
    assert_eq!(rig.backend.action_calls().len(), before + 1);
    assert!(rig.row(&pinned_id).pinned);

    let _gate = rig.backend.hold_next_action();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let id = reacted_id.clone();
    let aborted = tokio::spawn(async move { core.add_reaction(id, "👍".into()).await });
    until(&mut rig, "the reaction reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    assert!(rig.row(&reacted_id).reactions.iter().any(|r| r.me));
    aborted.abort();
    assert!(aborted.await.unwrap_err().is_cancelled());
    rig.sync();
    rig.core.ingest(reaction_added(&reacted_id, "👍", &["ava"]));
    rig.sync();
    let reaction = rig
        .row(&reacted_id)
        .reactions
        .iter()
        .find(|r| r.emoji == "👍")
        .unwrap();
    assert!(reaction.user_ids.iter().any(|id| id == "ava"));
    assert!(!reaction.me, "the dropped wish no longer overlays events");
    let before = rig.backend.action_calls().len();
    rig.core
        .add_reaction(reacted_id.clone(), "❤️".into())
        .await
        .unwrap();
    rig.sync();
    assert_eq!(rig.backend.action_calls().len(), before + 1);
    assert!(
        rig.row(&reacted_id)
            .reactions
            .iter()
            .any(|r| r.emoji == "❤️" && r.me)
    );
}

#[tokio::test]
async fn commands_on_different_messages_do_not_wait_for_each_other() {
    let (first, second) = (uuid(1), uuid(2));
    let mut rig = rig_with(vec![
        message(&first, "ava", "one"),
        message(&second, "ava", "two"),
    ])
    .await;
    let gate = rig.backend.hold_next_action();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let id = first.clone();
    let held_pin = tokio::spawn(async move { core.pin_message(id, None).await });
    until(&mut rig, "the first pin reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    assert!(rig.row(&first).pinned);
    rig.core.pin_message(second.clone(), None).await.unwrap();
    rig.sync();
    assert!(rig.row(&second).pinned);
    assert!(
        rig.backend
            .action_calls()
            .contains(&format!("pin {second}"))
    );
    gate.send(()).unwrap();
    assert!(held_pin.await.unwrap().is_ok());
    rig.sync();
    assert!(rig.row(&first).pinned);
}

#[tokio::test]
async fn an_answer_after_sign_out_leaves_the_next_session_alone() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let gate = rig.backend.hold_next_action();
    let calls = rig.backend.action_calls().len();
    let core = rig.core.clone();
    let i = id.clone();
    let add = tokio::spawn(async move { core.add_reaction(i, "👍".into()).await });
    until(&mut rig, "the reaction reaches the server", |rig| {
        rig.backend.action_calls().len() > calls
    })
    .await;
    assert!(rig.row(&id).reactions.iter().any(|r| r.me));
    rig.core.sign_out().await.unwrap();
    rig.backend.set_messages(vec![message(&id, "ava", "x")]);
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.core.run_until_idle().await;
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.core.open_conversation(channel()).await.unwrap();
    rig.sync();
    assert!(rig.row(&id).reactions.is_empty());
    gate.send(()).unwrap();
    assert!(
        add.await.unwrap().is_err(),
        "an answer for an ended session"
    );
    rig.sync();
    assert!(rig.row(&id).reactions.is_empty());
}

fn pinned_event(id: &str, by: &str) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "messagePinned",
        json!({
            "messageId": id, "channelId": CHANNEL, "pinnedBy": by,
            "pinnedAt": "2026-09-22T19:00:00.000Z",
        }),
    )
}

fn unpinned_event(id: &str, by: &str) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "messageUnpinned",
        json!({ "messageId": id, "channelId": CHANNEL, "unpinnedBy": by }),
    )
}

/// The message as the server has it, for when core reads it again.
fn serve(rig: &Rig, message: MessageDto) {
    rig.backend
        .actions
        .found
        .lock()
        .unwrap()
        .insert(message.id.clone(), message);
}

fn pinned_by(id: &str, by: &str) -> MessageDto {
    let mut value = message_json(id, "ava", "x");
    value["pinned"] = json!(true);
    value["pinnedBy"] = json!(by);
    value["pinnedAt"] = json!("2026-09-22T19:00:00.000Z");
    dto(value)
}

/// Runs a pin or unpin of the first message until its request is held at the backend.
async fn held_pin(
    rig: &mut Rig,
    pinned: bool,
) -> (
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<Result<(), CoreError>>,
) {
    held(rig, move |core| {
        Box::pin(async move {
            if pinned {
                core.pin_message(uuid(1), None).await
            } else {
                core.unpin_message(uuid(1), None).await
            }
        })
    })
    .await
}

#[tokio::test]
async fn an_unpin_is_sent_after_a_pin_whose_answer_was_lost() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (gate, pin) = held_pin(&mut rig, true).await;
    let core = rig.core.clone();
    let unpin_id = id.clone();
    let unpin = tokio::spawn(async move { core.unpin_message(unpin_id, None).await });
    until(&mut rig, "the unpin shows", |rig| !rig.row(&id).pinned).await;
    rig.backend.fail_next("pin", refusal(0, "NETWORK"));
    gate.send(()).unwrap();
    assert!(pin.await.unwrap().is_err());
    unpin.await.unwrap().unwrap();
    // The pin did reach the server: its event comes late.
    rig.core.ingest(pinned_event(&id, ME));
    rig.sync();
    assert!(rig.backend.action_calls().contains(&format!("unpin {id}")));
}

#[tokio::test]
async fn a_remove_is_sent_after_an_add_whose_answer_was_lost() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (gate, add) = held(&mut rig, |core| {
        Box::pin(async move { core.add_reaction(uuid(1), "👍".into()).await })
    })
    .await;
    let core = rig.core.clone();
    let remove_id = id.clone();
    let remove = tokio::spawn(async move { core.remove_reaction(remove_id, "👍".into()).await });
    until(&mut rig, "the removal shows", |rig| {
        rig.row(&id).reactions.is_empty()
    })
    .await;
    rig.backend.fail_next("add_reaction", refusal(0, "NETWORK"));
    gate.send(()).unwrap();
    assert!(add.await.unwrap().is_err());
    remove.await.unwrap().unwrap();
    assert!(
        rig.backend
            .action_calls()
            .contains(&format!("remove_reaction {id} 👍"))
    );
}

#[tokio::test]
async fn a_failed_pin_keeps_what_a_reconnect_read() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (gate, pin) = held_pin(&mut rig, true).await;
    rig.core.ingest(dropped());
    rig.backend.set_messages(vec![pinned_by(&id, ME)]);
    serve(&rig, pinned_by(&id, ME));
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    assert!(rig.row(&id).pinned, "precondition");
    rig.backend.fail_next("pin", refusal(0, "NETWORK"));
    gate.send(()).unwrap();
    assert!(pin.await.unwrap().is_err());
    rig.settle().await;
    assert!(rig.row(&id).pinned, "the server has it pinned");
}

#[tokio::test]
async fn a_409_keeps_who_pinned_it() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (gate, pin) = held_pin(&mut rig, true).await;
    rig.core.ingest(pinned_event(&id, "ava"));
    serve(&rig, pinned_by(&id, "ava"));
    rig.backend.fail_next("pin", refusal(409, "CONFLICT"));
    gate.send(()).unwrap();
    pin.await.unwrap().unwrap();
    rig.settle().await;
    assert_eq!(
        rig.row(&id).pinned_by.as_ref().map(|user| user.id.as_str()),
        Some("ava")
    );
}

#[tokio::test]
async fn a_409_does_not_undo_a_later_event() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (gate, pin) = held_pin(&mut rig, true).await;
    rig.core.ingest(pinned_event(&id, "ava"));
    rig.core.ingest(unpinned_event(&id, "ava"));
    serve(&rig, message(&id, "ava", "x"));
    rig.backend.fail_next("pin", refusal(409, "CONFLICT"));
    gate.send(()).unwrap();
    pin.await.unwrap().unwrap();
    rig.settle().await;
    assert!(!rig.row(&id).pinned, "ava unpinned it last");
}

#[tokio::test]
async fn a_failed_unpin_the_socket_confirmed_stays_out_of_the_list() {
    let id = uuid(1);
    let mut rig = rig_with(vec![pinned_by(&id, "ava")]).await;
    rig.backend.set_pins(&[pinned_by(&id, "ava")]);
    rig.core.pinned_messages(CHANNEL.into());
    rig.settle().await;
    let (gate, unpin) = held_pin(&mut rig, false).await;
    rig.backend.set_pins(&[]);
    serve(&rig, message(&id, "ava", "x"));
    rig.core.ingest(unpinned_event(&id, ME));
    rig.settle().await;
    rig.backend.fail_next("unpin", refusal(0, "NETWORK"));
    gate.send(()).unwrap();
    assert!(unpin.await.unwrap().is_err());
    rig.settle().await;
    assert!(!rig.row(&id).pinned);
    assert!(
        rig.core.pinned_messages(CHANNEL.into()).rows.is_empty(),
        "no ghost in the pins list"
    );
}

#[tokio::test]
async fn an_unpin_that_failed_although_it_was_applied_leaves_no_ghost() {
    let id = uuid(1);
    let mut rig = rig_with(vec![pinned_by(&id, "ava")]).await;
    rig.backend.set_pins(&[pinned_by(&id, "ava")]);
    rig.core.pinned_messages(CHANNEL.into());
    rig.settle().await;
    let (gate, unpin) = held_pin(&mut rig, false).await;
    // The server unpinned it; the answer and the event were lost.
    rig.backend.set_pins(&[]);
    serve(&rig, message(&id, "ava", "x"));
    rig.backend.fail_next("unpin", refusal(0, "NETWORK"));
    gate.send(()).unwrap();
    assert!(unpin.await.unwrap().is_err());
    rig.settle().await;
    assert!(!rig.row(&id).pinned);
    assert!(rig.core.pinned_messages(CHANNEL.into()).rows.is_empty());
}

#[tokio::test]
async fn an_unpin_whose_answer_is_lost_ends_pinned_when_the_server_has_it_pinned() {
    let id = uuid(1);
    let mut rig = rig_with(vec![pinned_by(&id, "ava")]).await;
    rig.backend.set_pins(&[pinned_by(&id, "ava")]);
    rig.core.pinned_messages(CHANNEL.into());
    rig.settle().await;
    serve(&rig, pinned_by(&id, "ava"));
    rig.backend.fail_next("unpin", refusal(0, "NETWORK"));
    assert!(rig.core.unpin_message(id.clone(), None).await.is_err());
    rig.settle().await;
    assert!(rig.row(&id).pinned);
    let list = rig.core.pinned_messages(CHANNEL.into());
    assert_eq!(list.rows.len(), 1, "the pins list shows it");
}

#[tokio::test]
async fn a_dropped_pin_keeps_the_events_it_heard() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (_gate, pin) = held_pin(&mut rig, true).await;
    rig.core.ingest(pinned_event(&id, ME));
    rig.core.ingest(unpinned_event(&id, "ava"));
    serve(&rig, message(&id, "ava", "x"));
    pin.abort();
    assert!(pin.await.unwrap_err().is_cancelled());
    rig.settle().await;
    assert!(!rig.row(&id).pinned, "ava unpinned it last");
}

#[tokio::test]
async fn late_echoes_do_not_skip_the_newest_wish() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.core.pin_message(id.clone(), None).await.unwrap();
    rig.core.unpin_message(id.clone(), None).await.unwrap();
    let (gate, pin) = held_pin(&mut rig, true).await;
    rig.core.ingest(pinned_event(&id, ME));
    rig.core.ingest(unpinned_event(&id, ME));
    let core = rig.core.clone();
    let unpin_id = id.clone();
    let unpin = tokio::spawn(async move { core.unpin_message(unpin_id, None).await });
    until(&mut rig, "the unpin shows", |rig| !rig.row(&id).pinned).await;
    gate.send(()).unwrap();
    pin.await.unwrap().unwrap();
    unpin.await.unwrap().unwrap();
    rig.core.ingest(pinned_event(&id, ME));
    rig.settle().await;
    let unpins = rig
        .backend
        .action_calls()
        .into_iter()
        .filter(|call| call.starts_with("unpin"))
        .count();
    assert_eq!(unpins, 2, "the last unpin is sent although its echo came");
}

#[tokio::test]
async fn a_pin_wish_survives_a_whole_message_update() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (gate, pin) = held_pin(&mut rig, true).await;
    rig.core.ingest(event(
        "updateMessage",
        json!({ "message": message_json(&id, "ava", "edited") }),
    ));
    rig.sync();
    assert!(rig.row(&id).pinned, "my unfinished pin stays on top");
    // The answer fails: the update said it was not pinned.
    rig.backend.fail_next("pin", refusal(500, "INTERNAL"));
    serve(&rig, message(&id, "ava", "edited"));
    gate.send(()).unwrap();
    assert!(pin.await.unwrap().is_err());
    rig.settle().await;
    assert!(
        !rig.row(&id).pinned,
        "the update was what the server confirmed"
    );
}

#[tokio::test]
async fn a_reaction_wish_survives_a_whole_message_update() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    let (gate, add) = held(&mut rig, |core| {
        Box::pin(async move { core.add_reaction(uuid(1), "👍".into()).await })
    })
    .await;
    rig.core.ingest(event(
        "updateMessage",
        json!({ "message": message_json(&id, "ava", "edited") }),
    ));
    rig.sync();
    assert!(
        rig.row(&id)
            .reactions
            .iter()
            .any(|r| r.emoji == "👍" && r.me),
        "my unfinished reaction stays on top"
    );
    rig.backend
        .fail_next("add_reaction", refusal(500, "INTERNAL"));
    serve(&rig, message(&id, "ava", "edited"));
    gate.send(()).unwrap();
    assert!(add.await.unwrap().is_err());
    rig.settle().await;
    assert!(rig.row(&id).reactions.is_empty());
}

/// Both of my pin events arrive after both commands answered: the first one is old news (#1411).
#[tokio::test]
async fn a_late_echo_of_a_pin_does_not_undo_the_unpin() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.core.pin_message(id.clone(), None).await.unwrap();
    rig.core.unpin_message(id.clone(), None).await.unwrap();
    rig.sync();
    assert!(!rig.row(&id).pinned);
    let pinned = |by: &str| {
        event(
            "messagePinned",
            json!({
                "messageId": uuid(1), "channelId": CHANNEL, "pinnedBy": by,
                "pinnedAt": "2026-09-22T19:00:00.000Z",
            }),
        )
    };
    let unpinned = || {
        event(
            "messageUnpinned",
            json!({ "messageId": uuid(1), "channelId": CHANNEL, "unpinnedBy": ME }),
        )
    };
    rig.core.ingest(pinned(ME));
    rig.sync();
    assert!(!rig.row(&id).pinned, "my own late echo");
    rig.core.ingest(unpinned());
    rig.sync();
    assert!(!rig.row(&id).pinned);
    // Both echoes are in: a later pin, mine from another device, is news.
    rig.core.ingest(pinned(ME));
    rig.sync();
    assert!(rig.row(&id).pinned);
}

/// The pin's echo never came (a dropped socket): the unpin's own echo clears it, so a later pin from
/// another device of mine shows.
#[tokio::test]
async fn a_lost_pin_echo_does_not_hide_a_later_pin() {
    let id = uuid(1);
    let mut rig = rig_with(vec![message(&id, "ava", "x")]).await;
    rig.core.pin_message(id.clone(), None).await.unwrap();
    rig.core.unpin_message(id.clone(), None).await.unwrap();
    rig.core.ingest(unpinned_event(&id, ME));
    rig.sync();
    assert!(!rig.row(&id).pinned);
    rig.core.ingest(pinned_event(&id, ME));
    rig.sync();
    assert!(rig.row(&id).pinned);
}

#[tokio::test]
async fn a_removed_message_read_in_an_ended_session_does_not_reach_the_next() {
    let id = uuid(1);
    let mut rig = rig_with_capabilities(vec![message(&id, "ava", "rude")], true, true, true).await;
    rig.settle().await;
    let mut server_copy = message_json(&id, "ava", "rude");
    server_copy["deletedAt"] = json!("2026-09-22T19:00:00Z");
    rig.backend
        .actions
        .found
        .lock()
        .unwrap()
        .insert(id.clone(), dto(server_copy));
    let release = rig.backend.hold_next_action();
    rig.core.ingest(event(
        "deleteMessage",
        json!({
            "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null,
            "removal": "soft",
        }),
    ));
    let core = rig.core.clone();
    let reading = tokio::spawn(async move { core.run_until_idle().await });
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    rig.someone_else().await;
    rig.sync();
    rig.rows.clear();
    // The next reader's server shows it as it is for them.
    rig.backend
        .set_messages(vec![message(&id, "ava", "for the new reader")]);
    rig.core.open_conversation(channel()).await.unwrap();
    release.send(()).unwrap();
    reading.await.unwrap();
    rig.settle().await;
    assert_eq!(rig.row(&id).display, "for the new reader");
    assert!(!rig.row(&id).removed);
}

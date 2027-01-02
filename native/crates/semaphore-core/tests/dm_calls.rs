//! Every call that leaves core while someone uses a direct message, in order and with its whole
//! body, against recordings in `tests/fixtures/dm_calls/`. A change to how core sends must leave
//! these bytes as they are.
//!
//! Each scenario runs three times: as a core without the device engine, with the engine against a
//! server whose `encryptedDms` is off, and against one too old to have the setting. All three are
//! compared with the same file.
//!
//! `UPDATE_DM_CALLS=1` writes the files from the first run instead. Do that only when a change to
//! the calls is meant, and read the diff.
//!
//! Not compared:
//! - ids core or the fake make up afresh each run (send nonces, upload ids): written as
//!   `<random-N>`, numbered by first appearance, so which call carries which is still compared;
//! - reads of the server's public settings, which the engine makes and a core without it doesn't;
//! - how long core waits for an ack, which the server never sees.
//!
//! Socket payloads are compared with their keys sorted (`journal::sorted` says why); the bodies of
//! requests keep their fields' order.
//!
//! The record is taken at core's `Backend` and `Realtime` traits: what `semaphore-net` then makes
//! of a call is not part of it.

mod common;

use async_trait::async_trait;
use common::e2ee::{ADDRESS, Server};
use common::journal::{self, step};
use common::*;
use semaphore_core::backend::{BackendError, E2eeSession};
use semaphore_core::e2ee::store::{Account, E2eeAccountStore, E2eeStore, StoreError};
use semaphore_core::lifecycle::NetworkState;
use semaphore_core::model::{
    CaptureRequest, ClipDestination, ClipUpload, Conversation, DraftMention, FileBody, MentionKind,
    MessageDraft, OutgoingFile, ReplayMinutes, SendState,
};
use semaphore_core::platform::CoreEvent;
use semaphore_core::realtime::{RealtimeError, RealtimeEvent};
use semaphore_wire::enums::ErrorCode;
use semaphore_wire::types::MessageDto;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Ids the test chooses start so, and are compared as they are.
const FIXED: &str = "00000000-0000-4000-8000-";

fn id(n: u32) -> String {
    format!("{FIXED}{n:012}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// No `drive_e2ee`.
    NoEngine,
    /// The server says `encryptedDms: false`.
    SettingOff,
    /// A server from before the setting.
    OlderServer,
}

const MODES: [Mode; 3] = [Mode::NoEngine, Mode::SettingOff, Mode::OlderServer];

// The places a message can be

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Dm,
    Group,
    Channel,
}

const EVERYWHERE: [Place; 3] = [Place::Dm, Place::Group, Place::Channel];

impl Place {
    fn id(self) -> String {
        id(match self {
            Place::Dm => 1,
            Place::Group => 2,
            Place::Channel => 3,
        })
    }

    fn conversation(self) -> Conversation {
        match self {
            Place::Channel => Conversation::Channel { id: self.id() },
            _ => Conversation::DirectMessage { id: self.id() },
        }
    }

    fn name(self) -> &'static str {
        match self {
            Place::Dm => "one-to-one DM",
            Place::Group => "group DM",
            Place::Channel => "channel",
        }
    }

    /// A stored message here, numbered `n`.
    fn message(self, n: u32, author: &str, text: &str) -> MessageDto {
        let mut json = message_json(&id(n), author, text);
        let object = json.as_object_mut().unwrap();
        object.insert("sentAt".into(), json!(sent_at(n)));
        if self != Place::Channel {
            object.remove("channelId");
            object.insert("directMessageGroupId".into(), json!(self.id()));
        } else {
            object.insert("channelId".into(), json!(self.id()));
        }
        serde_json::from_value(json).unwrap()
    }
}

// Getting ready

/// A store no run may reach: with the setting off or absent the engine keeps nothing.
struct NoStore;

#[async_trait]
impl E2eeStore for NoStore {
    async fn open(&self, _: &Account) -> Result<Box<dyn E2eeAccountStore>, StoreError> {
        step("the engine opened its store");
        Err(StoreError::Failed)
    }
    async fn read_file(&self, _: &Account) -> Result<Option<String>, StoreError> {
        Ok(None)
    }
    async fn read_secret(&self, _: &Account) -> Result<Option<String>, StoreError> {
        Ok(None)
    }
}

/// A signed-in, connected core. Nothing it does to get here is recorded.
async fn ready_with(mode: Mode, before: impl FnOnce(&Rig)) -> Rig {
    journal::set_quiet(true);
    let rig = Rig::new();
    before(&rig);
    let server = (mode != Mode::NoEngine).then(|| {
        let server = Arc::new(Server::default());
        *server.setting.lock().unwrap() = (mode == Mode::SettingOff).then_some(false);
        server.rows.lock().unwrap().sessions.push("sid".into());
        *rig.backend.e2ee.server.lock().unwrap() = Some(server.clone());
        *rig.backend.e2ee.session.lock().unwrap() = Some(E2eeSession {
            address: ADDRESS.into(),
            user: ME.into(),
            session: "sid".into(),
            generation: 1,
        });
        server
    });
    let rig = rig.signed_in().await;
    if let Some(server) = server {
        let core = rig.core.clone();
        tokio::spawn(async move { core.drive_e2ee(Arc::new(NoStore)).await });
        until(|| {
            server
                .journal
                .lock()
                .unwrap()
                .iter()
                .any(|l| l == "read settings")
        })
        .await;
    }
    settle(&rig).await;
    journal::set_quiet(false);
    rig
}

async fn ready(mode: Mode) -> Rig {
    ready_with(mode, |_| {}).await
}

/// [`ready`], with `place` on screen holding `rows` (newest last).
async fn opened(mode: Mode, place: Place, rows: Vec<MessageDto>) -> Rig {
    let rig = ready(mode).await;
    journal::set_quiet(true);
    open(&rig, place, rows).await;
    journal::set_quiet(false);
    rig
}

async fn open(rig: &Rig, place: Place, mut rows: Vec<MessageDto>) {
    rows.reverse();
    rig.backend
        .messages
        .lock()
        .unwrap()
        .insert(place.id(), rows);
    rig.core
        .open_conversation(place.conversation())
        .await
        .unwrap();
    settle(rig).await;
}

async fn settle(rig: &Rig) {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    rig.core.run_until_idle().await;
}

async fn until(mut done: impl FnMut() -> bool) {
    for _ in 0..10_000 {
        if done() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("condition never became true");
}

// Doing things

fn words(text: &str) -> MessageDraft {
    MessageDraft {
        text: text.into(),
        ..MessageDraft::default()
    }
}

fn mention(text: &str, part: &str, kind: MentionKind, id: &str) -> DraftMention {
    let start = text.find(part).unwrap() as u32;
    DraftMention {
        start,
        end: start + part.len() as u32,
        kind,
        id: id.into(),
    }
}

fn with_files(text: &str, names: &[&str]) -> MessageDraft {
    MessageDraft {
        files: names
            .iter()
            .map(|name| OutgoingFile {
                name: (*name).into(),
                mime_type: "text/plain".into(),
                body: FileBody::Bytes(format!("inside {name}").into_bytes()),
            })
            .collect(),
        ..words(text)
    }
}

/// Sends, with the server acking it as message `n`.
async fn send(rig: &Rig, place: Place, draft: MessageDraft, n: u32) -> String {
    rig.realtime.ack_ok(&id(n));
    let nonce = rig
        .core
        .send_message(place.conversation(), draft)
        .await
        .unwrap();
    settle(rig).await;
    assert_eq!(rig.core.send_state(&nonce), None, "delivered");
    nonce
}

fn refuse_ack(rig: &Rig, code: &str, message: &str, retry_after_ms: Option<u64>) {
    rig.realtime.ack(Ack::Now(Ok(vec![json!({
        "ok": false,
        "error": {
            "errorCode": code, "message": message,
            "retryable": retry_after_ms.is_some(), "retryAfterMs": retry_after_ms,
        },
    })])));
}

fn failed(rig: &Rig, nonce: &str) -> bool {
    matches!(rig.core.send_state(nonce), Some(SendState::Failed { .. }))
}

async fn try_again(rig: &Rig, nonce: &str) {
    step("Try again");
    rig.core.retry_send(nonce.to_owned()).await.unwrap();
    settle(rig).await;
}

fn server_error(status: u16, code: &str) -> BackendError {
    BackendError {
        status,
        code: ErrorCode::Unknown(code.into()),
        message: format!("refused: {code}"),
        retryable: status == 0 || status >= 500,
        retry_after_ms: None,
    }
}

/// The failed files of every unfinished send, as (nonce, upload id).
fn failed_files(rig: &Rig) -> Vec<(String, u64)> {
    rig.core
        .outgoing()
        .files
        .into_iter()
        .filter(|file| {
            matches!(
                file.state,
                semaphore_core::model::OutgoingState::Failed { .. }
            )
        })
        .map(|file| (file.client_nonce, file.upload_id))
        .collect()
}

// The scenarios

async fn plain_text(mode: Mode) {
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = opened(mode, place, vec![place.message(100, "ava", "hello")]).await;
        step(place.name());
        send(
            &rig,
            place,
            words("plain words, nothing else"),
            200 + i as u32,
        )
        .await;
    }
}

async fn rich_text(mode: Mode) {
    let text =
        "hey @ava and @here: *this* **is** ~~not~~ `code` https://gif.example/cat.gif 🎉 :blob:";
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = opened(mode, place, vec![place.message(100, "ava", "hello")]).await;
        step(place.name());
        let draft = MessageDraft {
            mentions: vec![
                mention(text, "@ava", MentionKind::User, &id(4)),
                mention(text, "@here", MentionKind::Special, "here"),
                mention(text, ":blob:", MentionKind::Emoji, &id(5)),
            ],
            ..words(text)
        };
        send(&rig, place, draft, 200 + i as u32).await;
        step("a GIF link alone");
        send(
            &rig,
            place,
            words("https://gif.example/cat.gif"),
            210 + i as u32,
        )
        .await;
    }
}

async fn reply(mode: Mode) {
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = opened(mode, place, vec![place.message(100, "ava", "the question")]).await;
        step(place.name());
        for (n, parent) in [(200, id(100)), (210, id(99))] {
            step(if parent == id(100) {
                "a reply to a loaded message"
            } else {
                "a reply to one that isn't loaded"
            });
            let draft = MessageDraft {
                reply_to_message_id: Some(parent),
                ..words("the answer")
            };
            send(&rig, place, draft, n + i as u32).await;
        }
    }
}

async fn thread_reply(mode: Mode) {
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = opened(
            mode,
            place,
            vec![place.message(100, "ava", "start a thread")],
        )
        .await;
        step(place.name());
        for (n, parent) in [(200, id(100)), (210, id(99))] {
            step(if parent == id(100) {
                "parent loaded"
            } else {
                "parent not loaded"
            });
            rig.realtime.ack_ok(&id(n + i as u32));
            let draft = MessageDraft {
                reply_to_message_id: Some(id(100)),
                ..words("in the thread")
            };
            let thread = Conversation::Thread {
                parent_message_id: parent,
            };
            rig.core.send_message(thread, draft).await.unwrap();
            settle(&rig).await;
        }
    }
}

async fn files(mode: Mode) {
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = opened(mode, place, vec![place.message(100, "ava", "hello")]).await;
        step(place.name());
        step("one file with text");
        send(
            &rig,
            place,
            with_files("one file", &["a.txt"]),
            200 + i as u32,
        )
        .await;
        step("three files without text");
        let draft = with_files("", &["b.txt", "c.txt", "d.txt"]);
        send(&rig, place, draft, 210 + i as u32).await;
        assert!(rig.core.outgoing().files.is_empty());
    }
}

async fn file_fails_then_retry(mode: Mode) {
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = opened(mode, place, vec![place.message(100, "ava", "hello")]).await;
        step(place.name());
        for (n, status, code) in [(200, 413, "PAYLOAD_TOO_LARGE"), (210, 500, "INTERNAL")] {
            step(&format!("the second upload is answered {status}"));
            *rig.backend.upload_error.lock().unwrap() = Some(server_error(status, code));
            *rig.backend.upload_error_after.lock().unwrap() = Some(1);
            let draft = with_files("three", &["a.txt", "b.txt", "c.txt"]);
            let nonce = send(&rig, place, draft, n + i as u32).await;
            let failed = failed_files(&rig);
            assert_eq!(failed.len(), 1);
            step("Try again on the file");
            rig.core.retry_upload(nonce, failed[0].1).await.unwrap();
            settle(&rig).await;
            assert!(rig.core.outgoing().files.is_empty());
        }
        step("the attach is answered 500");
        *rig.backend.attach_error.lock().unwrap() = Some(server_error(500, "INTERNAL"));
        let nonce = send(&rig, place, with_files("one", &["d.txt"]), 220 + i as u32).await;
        step("Try again on the file");
        let failed = failed_files(&rig);
        rig.core.retry_upload(nonce, failed[0].1).await.unwrap();
        settle(&rig).await;
        assert!(rig.core.outgoing().files.is_empty());
    }
}

async fn file_unanswered_goes_again_on_a_new_network(mode: Mode) {
    let place = Place::Dm;
    let rig = opened(mode, place, vec![place.message(100, "ava", "hello")]).await;
    *rig.backend.upload_error.lock().unwrap() = Some(server_error(0, "NETWORK"));
    send(&rig, place, with_files("one", &["a.txt"]), 200).await;
    assert_eq!(rig.core.outgoing().files.len(), 1);
    step("the network goes and comes back");
    rig.core.network_changed(NetworkState::Unavailable);
    rig.core.network_changed(NetworkState::Available);
    settle(&rig).await;
    assert!(rig.core.outgoing().files.is_empty());
}

async fn file_cancel(mode: Mode) {
    let place = Place::Dm;
    let rig = opened(mode, place, vec![place.message(100, "ava", "hello")]).await;

    step("cancel one of two before the message is acked");
    let ack = rig.realtime.ack_later();
    let nonce = rig
        .core
        .send_message(place.conversation(), with_files("two", &["a.txt", "b.txt"]))
        .await
        .unwrap();
    let core = rig.core.clone();
    let running = tokio::spawn(async move { core.run_until_idle().await });
    until(|| !rig.realtime.sent.lock().unwrap().is_empty()).await;
    let first = rig.core.outgoing().files[0].upload_id;
    rig.core.remove_upload(nonce, first).await.unwrap();
    ack.send(Ok(vec![json!({ "ok": true, "messageId": id(200) })]))
        .unwrap();
    running.await.unwrap();
    settle(&rig).await;

    step("cancel a failed one");
    *rig.backend.upload_error.lock().unwrap() = Some(server_error(413, "PAYLOAD_TOO_LARGE"));
    let nonce = send(&rig, place, with_files("text stays", &["c.txt"]), 201).await;
    let failed = failed_files(&rig);
    rig.core.remove_upload(nonce, failed[0].1).await.unwrap();
    settle(&rig).await;

    for (n, readable) in [(202, true), (203, false)] {
        step(if readable {
            "cancel the only file of a message with no text"
        } else {
            "the same, and the message can't be read first"
        });
        if readable {
            let mut empty = place.message(n, ME, "");
            empty.attachments = Vec::new();
            rig.backend
                .actions
                .found
                .lock()
                .unwrap()
                .insert(empty.id.clone(), empty);
        }
        *rig.backend.upload_error.lock().unwrap() = Some(server_error(413, "PAYLOAD_TOO_LARGE"));
        let nonce = send(&rig, place, with_files("", &["d.txt"]), n).await;
        let failed = failed_files(&rig);
        rig.core.remove_upload(nonce, failed[0].1).await.unwrap();
        settle(&rig).await;
    }

    step("discard a refused send that had files");
    refuse_ack(&rig, "FORBIDDEN", "no", None);
    let nonce = rig
        .core
        .send_message(place.conversation(), with_files("never", &["e.txt"]))
        .await
        .unwrap();
    settle(&rig).await;
    rig.core.discard_failed_send(nonce).await.unwrap();
    settle(&rig).await;
    assert!(rig.core.outgoing().files.is_empty());
}

async fn clips_and_replays(mode: Mode) {
    let rig = ready(mode).await;
    let w4 = &rig.backend.w4;
    for place in EVERYWHERE {
        step(&format!("share a library clip to the {}", place.name()));
        let (destination, said) = match place {
            Place::Channel => (
                ClipDestination::Channel {
                    channel_id: place.id(),
                },
                "channel",
            ),
            _ => (
                ClipDestination::Dm {
                    dm_group_id: place.id(),
                },
                "dm",
            ),
        };
        w4.answer(
            "share_clip",
            json!({ "messageId": "m", "clipId": id(6), "destination": said }),
        );
        rig.core
            .share_clip(id(6), destination.clone())
            .await
            .unwrap();
        settle(&rig).await;

        let capture = CaptureRequest {
            minutes: ReplayMinutes::Two,
            trim: None,
            destination: destination.clone(),
            snapshot_id: None,
            name: Some("the save".into()),
        };
        step("save a replay there");
        w4.answer(
            "capture",
            json!({
                "clipId": id(6), "fileId": "f", "durationSeconds": 120,
                "requestedDurationSeconds": 120, "sizeBytes": 10, "downloadUrl": "/api/file/f",
                "messageId": "m",
            }),
        );
        rig.core.capture_replay(capture.clone()).await.unwrap();
        settle(&rig).await;

        step("save a replay there, in the background");
        w4.answer("capture_async", json!({ "jobId": "job" }));
        rig.core.queue_replay_capture(capture).await.unwrap();
        settle(&rig).await;

        step("upload a clip made on this device there");
        upload_clip(&rig, destination, false).await;
    }
    step("upload a clip to the DM; registering it is answered 500");
    upload_clip(
        &rig,
        ClipDestination::Dm {
            dm_group_id: Place::Dm.id(),
        },
        true,
    )
    .await;
}

async fn upload_clip(rig: &Rig, destination: ClipDestination, fails_once: bool) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "dm-calls-{}-{}.mp4",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, b"clip").unwrap();
    if fails_once {
        rig.backend
            .register_errors
            .lock()
            .unwrap()
            .push(server_error(500, "INTERNAL"));
    }
    let clip = ClipUpload {
        path,
        size_bytes: 4,
        title: "Ace".into(),
        name: Some("Ace".into()),
        channel_id: None,
        has_voices: true,
        destination,
    };
    let upload = rig
        .core
        .add_clip_upload(clip, rig.core.clip_session())
        .unwrap();
    let registered = || rig.backend.clip_registers.lock().unwrap().len();
    let before = registered();
    let core = rig.core.clone();
    let running = tokio::spawn(async move { core.run_clip_upload(upload).await });
    if fails_once {
        until(|| registered() > before).await;
        settle(rig).await;
        step("Try again on the clip");
        rig.core.retry_clip_upload(upload);
    }
    running.await.unwrap();
    settle(rig).await;
}

async fn edit(mode: Mode) {
    for place in EVERYWHERE {
        let mut mine = place.message(100, ME, "first words");
        mine.attachments =
            serde_json::from_value(json!([attachment(7, "a.txt"), attachment(8, "b.txt"),]))
                .unwrap();
        mine.reply_to_id = Some(id(99));
        let rig = opened(mode, place, vec![mine]).await;
        step(place.name());
        let message = id(100);

        step("new text, files left as they are");
        rig.core
            .edit_message(message.clone(), words("second words"), None)
            .await
            .unwrap();
        step("with a mention, one file removed");
        let text = "third words for @ava :tada:";
        let draft = MessageDraft {
            mentions: vec![mention(text, "@ava", MentionKind::User, &id(4))],
            ..words(text)
        };
        rig.core
            .edit_message(message.clone(), draft, Some(vec![id(7)]))
            .await
            .unwrap();
        step("the edit field's own draft, unchanged, every file removed");
        let draft = rig.core.edit_draft(message.clone()).unwrap();
        rig.core
            .edit_message(message.clone(), draft, Some(Vec::new()))
            .await
            .unwrap();
        step("all text removed");
        rig.core
            .edit_message(message.clone(), words(""), None)
            .await
            .unwrap();
        step("refused, then the same again");
        rig.backend
            .fail_next("update", server_error(500, "INTERNAL"));
        let refused = rig
            .core
            .edit_message(message.clone(), words("fourth"), None)
            .await;
        assert!(refused.is_err());
        rig.core
            .edit_message(message.clone(), words("fourth"), None)
            .await
            .unwrap();
        step("an edit that adds a file is not made");
        let refused = rig
            .core
            .edit_message(message.clone(), with_files("x", &["c.txt"]), None)
            .await;
        assert!(refused.is_err());
        settle(&rig).await;
    }
}

fn attachment(n: u32, name: &str) -> Value {
    json!({
        "id": id(n), "filename": name, "mimeType": "text/plain", "fileType": "DOCUMENT",
        "size": 10, "hasThumbnail": false,
    })
}

async fn reactions(mode: Mode) {
    for place in EVERYWHERE {
        let rig = opened(mode, place, vec![place.message(100, "ava", "react to me")]).await;
        step(place.name());
        let message = id(100);
        for emoji in ["👍".to_owned(), format!("custom:{}", id(5))] {
            step("on, on again, off");
            rig.core
                .toggle_reaction(message.clone(), emoji.clone())
                .await
                .unwrap();
            rig.core
                .add_reaction(message.clone(), emoji.clone())
                .await
                .unwrap();
            rig.core
                .toggle_reaction(message.clone(), emoji)
                .await
                .unwrap();
            settle(&rig).await;
        }
        step("refused");
        rig.backend
            .fail_next("add_reaction", server_error(403, "FORBIDDEN"));
        let refused = rig.core.add_reaction(message.clone(), "🔥".into()).await;
        assert!(refused.is_err());
        settle(&rig).await;
    }
}

async fn delete(mode: Mode) {
    for place in EVERYWHERE {
        let rows = vec![
            place.message(100, ME, "delete me"),
            place.message(101, ME, "me too"),
        ];
        let rig = opened(mode, place, rows).await;
        step(place.name());
        rig.core.delete_message(id(100), None).await.unwrap();
        settle(&rig).await;
        step("refused, then again");
        rig.backend
            .fail_next("remove", server_error(500, "INTERNAL"));
        assert!(rig.core.delete_message(id(101), None).await.is_err());
        rig.core.delete_message(id(101), None).await.unwrap();
        settle(&rig).await;
    }
}

async fn offline_send(mode: Mode) {
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = opened(mode, place, vec![place.message(100, "ava", "hello")]).await;
        step(place.name());

        // One waiting send at a time: several leave in no fixed order.
        step("sent while the socket is down, which comes back in time");
        rig.core.ingest(dropped());
        rig.realtime.ack_ok(&id(200 + i as u32));
        let nonce = rig
            .core
            .send_message(place.conversation(), words("from the tunnel"))
            .await
            .unwrap();
        settle(&rig).await;
        step("reconnected");
        rig.core.ingest(connected());
        rig.core.ingest(subscribed());
        settle(&rig).await;
        assert_eq!(rig.core.send_state(&nonce), None);

        step("the socket stays down too long");
        rig.core.ingest(dropped());
        let nonce = rig
            .core
            .send_message(place.conversation(), words("a long tunnel"))
            .await
            .unwrap();
        settle(&rig).await;
        rig.clock.advance(6_000);
        rig.core.ingest(RealtimeEvent::ConnectError {
            message: "no route".into(),
        });
        settle(&rig).await;
        assert!(failed(&rig, &nonce));
        step("reconnected: nothing goes by itself");
        rig.core.ingest(connected());
        rig.core.ingest(subscribed());
        settle(&rig).await;
        rig.realtime.ack_ok(&id(210 + i as u32));
        try_again(&rig, &nonce).await;
        assert_eq!(rig.core.send_state(&nonce), None);
    }
}

async fn lost_answer(mode: Mode) {
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = opened(mode, place, vec![place.message(100, "ava", "hello")]).await;
        step(place.name());

        step("no ack in time");
        let nonce = rig
            .core
            .send_message(place.conversation(), words("did you get it"))
            .await
            .unwrap();
        settle(&rig).await;
        assert!(failed(&rig, &nonce));
        rig.realtime.ack_ok(&id(200 + i as u32));
        try_again(&rig, &nonce).await;
        assert_eq!(rig.core.send_state(&nonce), None);

        step("the connection closes under the send, and again under the retry");
        rig.realtime.ack(Ack::Now(Err(RealtimeError::Closed)));
        let nonce = rig
            .core
            .send_message(place.conversation(), words("and this"))
            .await
            .unwrap();
        settle(&rig).await;
        rig.realtime.ack(Ack::Now(Err(RealtimeError::Closed)));
        try_again(&rig, &nonce).await;
        assert!(failed(&rig, &nonce));

        step("the echo says it was stored: nothing more to send");
        let mut stored = place.message(210 + i as u32, ME, "and this");
        stored.client_nonce = Some(nonce.clone());
        rig.core
            .ingest(event("newMessage", json!({ "message": stored })));
        settle(&rig).await;
        assert_eq!(rig.core.send_state(&nonce), None);
        try_again(&rig, &nonce).await;
    }
}

async fn refused_send(mode: Mode) {
    let refusals: [(&str, Option<u64>); 6] = [
        ("RATE_LIMITED", Some(5_000)),
        ("FORBIDDEN", None),
        ("PAYLOAD_TOO_LARGE", None),
        ("INTERNAL", None),
        ("DM_BLOCKED", None),
        ("VALIDATION_FAILED", None),
    ];
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = opened(mode, place, vec![place.message(100, "ava", "hello")]).await;
        step(place.name());
        for (n, (code, wait)) in refusals.into_iter().enumerate() {
            step(&format!("refused: {code}"));
            refuse_ack(&rig, code, "no", wait);
            let nonce = rig
                .core
                .send_message(place.conversation(), with_files(code, &["a.txt"]))
                .await
                .unwrap();
            settle(&rig).await;
            assert!(failed(&rig, &nonce));
            rig.realtime.ack_ok(&id(200 + 10 * n as u32 + i as u32));
            try_again(&rig, &nonce).await;
            assert_eq!(rig.core.send_state(&nonce), None);
        }
    }
}

async fn before_chats_are_loaded(mode: Mode) {
    for (i, place) in EVERYWHERE.into_iter().enumerate() {
        let rig = ready(mode).await;
        step(place.name());
        step("sent with nothing loaded, as a notification's reply is");
        send(&rig, place, words("from the notification"), 200 + i as u32).await;
        step("with a file and a reply to a message never seen");
        let draft = MessageDraft {
            reply_to_message_id: Some(id(99)),
            ..with_files("early", &["a.txt"])
        };
        send(&rig, place, draft, 210 + i as u32).await;
        step("a send that needs its row is not made");
        let refused = rig
            .core
            .send_message_with_row(place.conversation(), words("kept in the field"))
            .await;
        assert!(refused.is_err());
        settle(&rig).await;
    }
}

async fn typing_and_read_marks(mode: Mode) {
    let unread: Vec<Value> = EVERYWHERE
        .into_iter()
        .map(|place| {
            let field = match place {
                Place::Channel => "channelId",
                _ => "directMessageGroupId",
            };
            let mut count = json!({
                "unreadCount": 1, "mentionCount": 0, "lastReadMessageId": id(100),
            });
            count[field] = json!(place.id());
            count
        })
        .collect();
    for place in EVERYWHERE {
        let rig = ready_with(mode, |rig| {
            *rig.backend.unread.lock().unwrap() = unread.clone();
        })
        .await;
        step(place.name());
        step("typing starts and stops");
        for started in [true, false] {
            rig.core
                .send_typing(place.conversation(), started)
                .await
                .unwrap();
        }
        step("a thread has no typing");
        let thread = Conversation::Thread {
            parent_message_id: id(100),
        };
        rig.core.send_typing(thread, true).await.unwrap();

        step("mark as read with nothing loaded");
        let mut rows = vec![
            place.message(100, "ava", "read"),
            place.message(101, "ava", "unread"),
        ];
        rows.reverse();
        rig.backend
            .messages
            .lock()
            .unwrap()
            .insert(place.id(), rows);
        rig.core
            .mark_conversation_read(place.conversation())
            .await
            .unwrap();
        settle(&rig).await;

        step("opened, and the newest row comes into view");
        rig.events.take();
        rig.core
            .open_conversation_unread(place.conversation())
            .await
            .unwrap();
        settle(&rig).await;
        let landing = rig
            .events
            .take()
            .into_iter()
            .find_map(|event| match event {
                CoreEvent::Landed { id, .. } => Some(id),
                _ => None,
            })
            .expect("landed");
        rig.core.set_at_newest(place.conversation(), landing, true);
        settle(&rig).await;

        step("a mark the screen asks for, and one of a row not sent yet");
        rig.core
            .mark_read(place.conversation(), id(101))
            .await
            .unwrap();
        rig.core
            .mark_read(place.conversation(), "pending-x".into())
            .await
            .unwrap();
        settle(&rig).await;
    }
}

// Comparing

/// Writes every id made up during the run as `<random-N>`, in order of first appearance.
fn without_random_ids(text: &str) -> String {
    let mut out = String::new();
    let mut seen: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        match rest.get(..36) {
            Some(found) if uuid::Uuid::try_parse(found).is_ok() && !found.starts_with(FIXED) => {
                let n = seen.iter().position(|id| *id == found).unwrap_or_else(|| {
                    seen.push(found);
                    seen.len() - 1
                });
                out.push_str(&format!("<random-{}>", n + 1));
                rest = &rest[36..];
            }
            _ => {
                out.push(first);
                rest = &rest[first.len_utf8()..];
            }
        }
    }
    out
}

/// One call to a line, as a JSON array.
fn as_file(lines: &[String]) -> String {
    without_random_ids(&format!("[\n{}\n]\n", lines.join(",\n")))
}

/// The first line that differs, with what is around it.
fn difference(expected: &str, actual: &str) -> String {
    let (expected, actual): (Vec<&str>, Vec<&str>) =
        (expected.lines().collect(), actual.lines().collect());
    let at = (0..expected.len().max(actual.len()))
        .find(|&i| expected.get(i) != actual.get(i))
        .unwrap_or(0);
    let mut out = format!(
        "first difference at line {} ({} lines recorded, {} now)\n",
        at + 1,
        expected.len(),
        actual.len()
    );
    for line in &expected[at.saturating_sub(3).min(expected.len())..at.min(expected.len())] {
        out.push_str(&format!("  {line}\n"));
    }
    // A call is one long line: say where in it they part.
    if let (Some(a), Some(b)) = (expected.get(at), actual.get(at)) {
        let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
        let part = |line: &str| -> String {
            line.chars()
                .skip(same.saturating_sub(30))
                .take(80)
                .collect()
        };
        out.push_str(&format!(
            "at column {}:\n- …{}\n+ …{}\nthe lines:\n",
            same + 1,
            part(a),
            part(b)
        ));
    }
    for (mark, lines) in [("-", &expected), ("+", &actual)] {
        for line in lines.iter().skip(at).take(4) {
            out.push_str(&format!("{mark} {line}\n"));
        }
    }
    out
}

fn check(name: &str, mode: Mode, lines: &[String]) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/dm_calls")
        .join(format!("{name}.json"));
    let actual = as_file(lines);
    serde_json::from_str::<Value>(&actual).expect("the record is JSON");
    if mode == Mode::NoEngine && std::env::var_os("UPDATE_DM_CALLS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}. Record it with UPDATE_DM_CALLS=1.",
            path.display()
        )
    });
    assert!(
        expected == actual,
        "{name} ({mode:?}): the calls are not those recorded in {}\n{}",
        path.display(),
        difference(&expected, &actual)
    );
}

macro_rules! scenarios {
    ($($name:ident),* $(,)?) => {$(
        #[tokio::test]
        async fn $name() {
            for mode in MODES {
                journal::start();
                super::$name(mode).await;
                check(stringify!($name), mode, &journal::finish());
            }
        }
    )*};
}

mod recorded {
    use super::{MODES, check, journal};

    scenarios!(
        plain_text,
        rich_text,
        reply,
        thread_reply,
        files,
        file_fails_then_retry,
        file_unanswered_goes_again_on_a_new_network,
        file_cancel,
        clips_and_replays,
        edit,
        reactions,
        delete,
        offline_send,
        lost_answer,
        refused_send,
        before_chats_are_loaded,
        typing_and_read_marks,
    );
}

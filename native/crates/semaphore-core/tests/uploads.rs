//! Files sent with a message: the message first, with how many, then each upload against it.

mod common;

use common::*;
use semaphore_core::backend::BackendError;
use semaphore_core::lifecycle::NetworkState;
use semaphore_core::model::{
    Conversation, FileBody, MessageDraft, OutgoingFile, OutgoingState, SendState, ViewKey,
};
use semaphore_core::platform::CoreEvent;
use semaphore_core::uploads::MAX_AUTO_RETRIES;
use semaphore_wire::enums::ErrorCode;
use semaphore_wire::types as wire;
use serde_json::json;
use std::time::Duration;
use tokio::sync::oneshot;

fn draft_with_text(text: &str, files: &[(&str, usize)]) -> MessageDraft {
    MessageDraft {
        text: text.into(),
        files: files
            .iter()
            .map(|(name, size)| OutgoingFile {
                name: (*name).into(),
                mime_type: "application/octet-stream".into(),
                body: FileBody::Bytes(vec![7; *size]),
            })
            .collect(),
        ..MessageDraft::default()
    }
}

fn draft_with(files: &[(&str, usize)]) -> MessageDraft {
    draft_with_text("with files", files)
}

/// What the server answers when the message is read before its delete.
fn server_has(rig: &Rig, dto: wire::MessageDto) {
    rig.backend
        .actions
        .found
        .lock()
        .unwrap()
        .insert(dto.id.clone(), dto);
}

fn deletes(rig: &Rig) -> usize {
    let calls = rig.backend.action_calls();
    calls.iter().filter(|call| *call == "remove real").count()
}

async fn wait_until(mut done: impl FnMut() -> bool) {
    for _ in 0..10_000 {
        if done() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("condition never became true");
}

fn start(rig: &Rig) -> tokio::task::JoinHandle<()> {
    let core = rig.core.clone();
    tokio::spawn(async move { core.run_until_idle().await })
}

async fn sent_with(files: &[(&str, usize)]) -> (Rig, String) {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(channel(), draft_with(files))
        .await
        .unwrap();
    rig.sync();
    (rig, nonce)
}

fn too_large() -> BackendError {
    BackendError {
        status: 413,
        code: ErrorCode::Unknown("PAYLOAD_TOO_LARGE".into()),
        message: "File too large".into(),
        retryable: false,
        retry_after_ms: None,
    }
}

#[tokio::test]
async fn the_message_goes_first_with_a_count_then_each_file_uploads_against_it() {
    let (mut rig, _) = sent_with(&[("a.txt", 10), ("b.png", 20)]).await;
    let row = rig.rows.last().unwrap();
    assert_eq!(row.pending_attachments, 2);
    let names: Vec<&str> = row.uploads.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names, ["a.txt", "b.png"]);
    assert_eq!(row.uploads[1].size_bytes, 20);

    rig.realtime.ack_ok("real");
    rig.settle().await;
    let sent = rig.realtime.sent.lock().unwrap().clone();
    let payload = &sent.last().unwrap().1;
    assert_eq!(payload["pendingAttachments"], 2);
    assert_eq!(payload["attachments"], serde_json::json!([]));

    let uploads = rig.backend.uploads.lock().unwrap().clone();
    assert_eq!(
        uploads,
        [
            ("a.txt".to_owned(), 10, Some("real".to_owned())),
            ("b.png".to_owned(), 20, Some("real".to_owned()))
        ]
    );
    let attaches = rig.backend.attaches.lock().unwrap().clone();
    assert_eq!(attaches.len(), 2);
    assert!(
        attaches
            .iter()
            .all(|(id, file)| id == "real" && file.is_some())
    );
    // Done: nothing of the files is left in core, and the row says so.
    assert!(rig.rows.last().unwrap().uploads.is_empty());
    assert_eq!(rig.row("real").send_state, SendState::Sent);
}

#[tokio::test]
async fn a_refused_upload_shows_why_and_a_retry_sends_it() {
    let (mut rig, nonce) = sent_with(&[("big.bin", 30)]).await;
    *rig.backend.upload_error.lock().unwrap() = Some(too_large());
    rig.realtime.ack_ok("real");
    rig.settle().await;
    let row = rig.row("real").clone();
    let failed = row.uploads[0].failed.clone().expect("failed");
    let upload_id = row.uploads[0].id;
    assert_eq!(failed.message, "File too large");
    assert!(rig.backend.attaches.lock().unwrap().is_empty());

    rig.core.retry_upload(nonce, upload_id).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.uploads.lock().unwrap().len(), 2);
    assert_eq!(rig.backend.attaches.lock().unwrap().len(), 1);
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn removing_a_failed_upload_releases_its_slot() {
    let (mut rig, nonce) = sent_with(&[("big.bin", 30)]).await;
    *rig.backend.upload_error.lock().unwrap() = Some(too_large());
    rig.realtime.ack_ok("real");
    rig.settle().await;
    let upload_id = rig.row("real").uploads[0].id;
    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    rig.settle().await;
    assert_eq!(
        rig.backend.attaches.lock().unwrap().clone(),
        [("real".to_owned(), None)]
    );
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn uploads_wait_for_the_message_and_go_with_a_discarded_send() {
    let (mut rig, nonce) = sent_with(&[("a.txt", 10)]).await;
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    rig.realtime.ack(Ack::Now(Ok(vec![serde_json::json!({
        "ok": false,
        "error": { "errorCode": "RATE_LIMITED", "message": "slow down", "retryable": false }
    })])));
    rig.settle().await;
    // No message, so nothing to upload against.
    assert!(rig.backend.uploads.lock().unwrap().is_empty());
    rig.core.discard_failed_send(nonce.clone()).await.unwrap();
    rig.settle().await;
    assert!(
        rig.rows
            .iter()
            .all(|row| row.client_nonce.as_deref() != Some(&nonce))
    );
    rig.core.retry_upload(nonce, upload_id).await.unwrap();
    rig.settle().await;
    assert!(rig.backend.uploads.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_echo_before_the_ack_starts_the_uploads_too() {
    let (mut rig, nonce) = sent_with(&[("a.txt", 10)]).await;
    // The echo lands before the queued send has even gone: it settles the send by itself.
    let mut echoed = message("real", ME, "with files");
    echoed.client_nonce = Some(nonce.clone());
    rig.core.ingest(event(
        "newMessage",
        serde_json::json!({ "message": echoed }),
    ));
    rig.settle().await;
    assert_eq!(
        rig.backend.uploads.lock().unwrap().len(),
        1,
        "once, not twice"
    );
    assert_eq!(rig.backend.attaches.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_failed_upload_is_retried_by_its_id_after_an_earlier_file_attached() {
    let (mut rig, nonce) = sent_with(&[("first.txt", 10), ("second.bin", 20)]).await;
    let second_id = rig.rows.last().unwrap().uploads[1].id;
    *rig.backend.upload_error.lock().unwrap() = Some(too_large());
    *rig.backend.upload_error_after.lock().unwrap() = Some(1);
    rig.realtime.ack_ok("real");
    rig.settle().await;
    // The first file attached and left the row: the failed second is at index 0, but its place in
    // the tray is not what names it.
    let row = rig.row("real").clone();
    assert_eq!(row.uploads.len(), 1);
    assert_eq!(row.uploads[0].id, second_id);
    assert!(row.uploads[0].failed.is_some());

    rig.core.retry_upload(nonce, second_id).await.unwrap();
    rig.settle().await;
    assert!(rig.row("real").uploads.is_empty());
    assert_eq!(rig.backend.attaches.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn removing_a_failed_upload_after_another_attached_releases_only_its_slot() {
    let (mut rig, nonce) = sent_with(&[("first.txt", 10), ("second.bin", 20)]).await;
    let second_id = rig.rows.last().unwrap().uploads[1].id;
    *rig.backend.upload_error.lock().unwrap() = Some(too_large());
    *rig.backend.upload_error_after.lock().unwrap() = Some(1);
    rig.realtime.ack_ok("real");
    rig.settle().await;
    assert_eq!(rig.row("real").uploads.len(), 1);

    rig.core.remove_upload(nonce, second_id).await.unwrap();
    rig.settle().await;
    let attaches = rig.backend.attaches.lock().unwrap().clone();
    assert_eq!(
        attaches.iter().filter(|(_, file)| file.is_none()).count(),
        1,
        "the failed file's slot, and only it"
    );
    assert_eq!(
        attaches.iter().filter(|(_, file)| file.is_some()).count(),
        1,
        "the first file stays attached"
    );
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn a_file_is_read_in_ranges_with_its_whole_size() {
    let rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    rig.backend
        .files
        .lock()
        .unwrap()
        .insert("f1".into(), b"0123456789".to_vec());

    let part = rig.core.file_range("f1".into(), 2, 5).await.unwrap();
    assert_eq!(part.bytes, b"2345");
    assert_eq!(part.size, Some(10));
    // The end past the last byte is clamped, as the server's 206 would be.
    let tail = rig.core.file_range("f1".into(), 8, 99).await.unwrap();
    assert_eq!(tail.bytes, b"89");
    assert_eq!(tail.size, Some(10));
    assert!(rig.core.file_range("missing".into(), 0, 1).await.is_err());
    // A server that ignores Range is told apart, its message fit to show.
    let refused = rig.core.file_range("no-range".into(), 0, 1).await;
    assert!(
        matches!(&refused, Err(semaphore_core::platform::CoreError::Refused { code, message })
            if code == "CLIENT_NO_RANGE" && message == "No ranges here"),
        "{refused:?}"
    );
}

#[tokio::test]
async fn removing_a_running_file_starts_the_next_one() {
    let (mut rig, nonce) = sent_with(&[("a.txt", 10), ("b.txt", 20)]).await;
    let first_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;

    rig.core.remove_upload(nonce, first_id).await.unwrap();
    driver.await.unwrap();
    rig.sync();

    let uploads: Vec<String> = rig
        .backend
        .uploads
        .lock()
        .unwrap()
        .iter()
        .map(|(name, ..)| name.clone())
        .collect();
    assert_eq!(uploads, ["a.txt", "b.txt"]);
    let attaches = rig.backend.attaches.lock().unwrap().clone();
    assert_eq!(
        attaches.iter().filter(|(_, file)| file.is_none()).count(),
        1
    );
    assert_eq!(
        attaches.iter().filter(|(_, file)| file.is_some()).count(),
        1
    );
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn removing_the_only_file_keeps_a_message_with_text() {
    let (mut rig, nonce) = sent_with(&[("only.txt", 10)]).await;
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;

    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    driver.await.unwrap();
    rig.sync();

    assert_eq!(
        rig.backend.attaches.lock().unwrap().clone(),
        [("real".to_owned(), None)]
    );
    assert!(
        rig.backend
            .action_calls()
            .iter()
            .all(|call| !call.starts_with("remove "))
    );
    assert!(rig.rows.iter().any(|row| row.id.as_deref() == Some("real")));
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn removing_the_only_file_without_text_deletes_the_empty_message() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(channel(), draft_with_text("", &[("only.txt", 10)]))
        .await
        .unwrap();
    rig.sync();
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    server_has(&rig, message("real", ME, ""));
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;

    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    driver.await.unwrap();
    rig.sync();

    assert!(
        rig.backend
            .action_calls()
            .iter()
            .any(|call| call == "remove real")
    );
    assert!(rig.backend.attaches.lock().unwrap().is_empty());
    assert!(rig.rows.iter().all(|row| row.id.as_deref() != Some("real")));
}

#[tokio::test]
async fn two_quick_removals_release_both_slots() {
    let (mut rig, nonce) = sent_with(&[("a.txt", 10), ("b.txt", 20)]).await;
    let ids: Vec<u64> = rig
        .rows
        .last()
        .unwrap()
        .uploads
        .iter()
        .map(|upload| upload.id)
        .collect();
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;

    rig.core.remove_upload(nonce.clone(), ids[0]).await.unwrap();
    rig.core.remove_upload(nonce, ids[1]).await.unwrap();
    driver.await.unwrap();
    rig.sync();

    let attaches = rig.backend.attaches.lock().unwrap().clone();
    assert_eq!(
        attaches.iter().filter(|(_, file)| file.is_none()).count(),
        2,
        "{attaches:?}"
    );
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn removing_before_the_ack_releases_the_slot_once_it_arrives() {
    let (mut rig, nonce) = sent_with(&[("a.txt", 10)]).await;
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    rig.sync();
    assert!(rig.rows.last().unwrap().uploads.is_empty());
    assert_eq!(
        rig.rows.last().unwrap().pending_attachments,
        0,
        "the removed file is not still uploading"
    );
    assert!(rig.backend.attaches.lock().unwrap().is_empty());

    rig.realtime.ack_ok("real");
    rig.settle().await;

    assert_eq!(
        rig.backend.attaches.lock().unwrap().clone(),
        [("real".to_owned(), None)]
    );
    assert!(rig.backend.uploads.lock().unwrap().is_empty());
    assert!(rig.rows.iter().any(|row| row.id.as_deref() == Some("real")));
    // The server's count wins once the message is its own again.
    let mut updated = message_json("real", ME, "with files");
    updated["pendingAttachments"] = json!(1);
    rig.core
        .ingest(event("updateMessage", json!({ "message": updated })));
    rig.sync();
    assert_eq!(rig.row("real").pending_attachments, 1);
}

#[tokio::test]
async fn removing_a_file_from_a_failed_send_lowers_its_count() {
    let (mut rig, nonce) = sent_with(&[("a.txt", 10)]).await;
    rig.realtime.ack(Ack::Now(Ok(vec![serde_json::json!({
        "ok": false,
        "error": { "errorCode": "RATE_LIMITED", "message": "slow down", "retryable": false }
    })])));
    rig.settle().await;
    let row = rig.rows.last().unwrap();
    assert!(matches!(row.send_state, SendState::Failed { .. }));
    assert_eq!(row.pending_attachments, 1);
    let upload_id = row.uploads[0].id;
    rig.core
        .remove_upload(nonce.clone(), upload_id)
        .await
        .unwrap();
    rig.sync();
    let row = rig.rows.last().unwrap();
    assert!(row.uploads.is_empty());
    assert_eq!(
        row.pending_attachments, 0,
        "the removed file is not still uploading"
    );
    assert!(rig.backend.attaches.lock().unwrap().is_empty());

    rig.core.retry_send(nonce).await.unwrap();
    rig.realtime.ack_ok("real");
    rig.settle().await;
    assert_eq!(
        rig.backend.attaches.lock().unwrap().clone(),
        [("real".to_owned(), None)]
    );
}

#[tokio::test]
async fn removing_every_file_before_the_ack_deletes_a_message_without_text() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(
            channel(),
            draft_with_text("", &[("a.txt", 10), ("b.txt", 20)]),
        )
        .await
        .unwrap();
    rig.sync();
    for upload in rig.rows.last().unwrap().uploads.clone() {
        rig.core
            .remove_upload(nonce.clone(), upload.id)
            .await
            .unwrap();
    }

    server_has(&rig, message("real", ME, ""));
    rig.realtime.ack_ok("real");
    rig.settle().await;

    let removals = rig.backend.action_calls();
    assert_eq!(
        removals
            .iter()
            .filter(|call| *call == "remove real")
            .count(),
        1,
        "{removals:?}"
    );
    assert!(rig.backend.uploads.lock().unwrap().is_empty());
    assert!(rig.rows.iter().all(|row| row.id.as_deref() != Some("real")));
}

#[tokio::test]
async fn a_file_left_before_the_ack_keeps_a_message_without_text() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(
            channel(),
            draft_with_text("", &[("a.txt", 10), ("b.txt", 20)]),
        )
        .await
        .unwrap();
    rig.sync();
    let first = rig.rows.last().unwrap().uploads[0].id;
    rig.core.remove_upload(nonce, first).await.unwrap();

    rig.realtime.ack_ok("real");
    rig.settle().await;

    assert!(
        rig.backend
            .action_calls()
            .iter()
            .all(|call| call != "remove real")
    );
    assert_eq!(rig.backend.uploads.lock().unwrap().len(), 1);
    assert!(rig.rows.iter().any(|row| row.id.as_deref() == Some("real")));
}

/// A send whose ack was lost, and whose message a resync then loaded: what it holds by now is kept.
#[tokio::test]
async fn a_loaded_message_that_gained_content_is_not_deleted_after_a_late_ack() {
    let mut edited = message_json("real", ME, "hello");
    let mut with_file = message_json("real", ME, "");
    with_file["attachments"] = json!([{
        "id": "f1", "filename": "f1.png", "mimeType": "image/png", "fileType": "IMAGE", "size": 10,
        "hasThumbnail": false, "width": null, "height": null,
    }]);
    let mut replied = message_json("real", ME, "");
    replied["replyCount"] = json!(1);
    let mut removed = message_json("real", ME, "");
    removed["deletedAt"] = json!("2026-09-22T18:01:00.000Z");
    edited["editedAt"] = json!("2026-09-22T18:01:00.000Z");
    for (case, now) in [
        ("edited", edited),
        ("another file", with_file),
        ("a reply", replied),
        ("already removed", removed),
    ] {
        let mut rig = Rig::new()
            .signed_in()
            .await
            .open_channel(history("m", 1))
            .await;
        let nonce = rig
            .core
            .send_message(channel(), draft_with_text("", &[("only.txt", 10)]))
            .await
            .unwrap();
        rig.sync();
        let upload_id = rig.rows.last().unwrap().uploads[0].id;
        rig.core
            .ingest(event("newMessage", json!({ "message": now })));
        rig.core.remove_upload(nonce, upload_id).await.unwrap();

        // The server's copy is bare here, so only the loaded row can stop the delete.
        server_has(&rig, message("real", ME, ""));
        rig.realtime.ack_ok("real");
        rig.settle().await;

        assert_eq!(deletes(&rig), 0, "{case}");
        assert_eq!(
            rig.backend.attaches.lock().unwrap().clone(),
            [("real".to_owned(), None)],
            "{case}"
        );
    }
}

/// The socket was down, so the row here still looks empty: the server's copy decides.
#[tokio::test]
async fn a_message_the_server_says_is_not_empty_is_not_deleted() {
    let mut replied = message_json("real", ME, "");
    replied["replyCount"] = json!(2);
    let edited = message_json("real", ME, "hello");
    for (case, server) in [
        ("replies", Some(replied)),
        ("text", Some(edited)),
        ("the read failed", None),
    ] {
        let mut rig = Rig::new()
            .signed_in()
            .await
            .open_channel(history("m", 1))
            .await;
        let nonce = rig
            .core
            .send_message(channel(), draft_with_text("", &[("only.txt", 10)]))
            .await
            .unwrap();
        rig.sync();
        let upload_id = rig.rows.last().unwrap().uploads[0].id;
        let (_release, gate) = oneshot::channel();
        *rig.backend.upload_gate.lock().unwrap() = Some(gate);
        if let Some(server) = server {
            server_has(&rig, serde_json::from_value(server).unwrap());
        }
        rig.realtime.ack_ok("real");
        let driver = start(&rig);
        wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;

        rig.core.remove_upload(nonce, upload_id).await.unwrap();
        driver.await.unwrap();

        assert_eq!(deletes(&rig), 0, "{case}");
        assert_eq!(
            rig.backend.attaches.lock().unwrap().clone(),
            [("real".to_owned(), None)],
            "{case}"
        );
    }
}

#[tokio::test]
async fn removing_while_attaching_is_ignored() {
    let (mut rig, nonce) = sent_with(&[("a.txt", 10)]).await;
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    let (release, gate) = oneshot::channel();
    *rig.backend.attach_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.attaches.lock().unwrap().len() == 1).await;
    rig.sync();
    assert_eq!(rig.row("real").uploads.len(), 1);

    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    rig.sync();
    assert_eq!(
        rig.row("real").uploads.len(),
        1,
        "remove does nothing while attaching"
    );

    release.send(()).unwrap();
    driver.await.unwrap();
    rig.sync();

    let attaches = rig.backend.attaches.lock().unwrap().clone();
    assert_eq!(attaches.len(), 1, "{attaches:?}");
    assert!(attaches[0].1.is_some());
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn late_progress_after_removal_changes_nothing() {
    let (mut rig, nonce) = sent_with(&[("a.txt", 10)]).await;
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;
    let progress = rig
        .backend
        .upload_progress
        .lock()
        .unwrap()
        .clone()
        .expect("progress callback");

    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    driver.await.unwrap();
    rig.sync();
    let before = rig.row("real").clone();
    progress(10);
    rig.sync();

    assert_eq!(rig.row("real"), &before);
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn a_file_that_starts_over_shows_it_at_once() {
    let (mut rig, nonce) = sent_with(&[("a.txt", 100)]).await;
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;
    let progress = rig
        .backend
        .upload_progress
        .lock()
        .unwrap()
        .clone()
        .expect("progress callback");

    progress(60);
    rig.sync();
    assert_eq!(rig.row("real").uploads[0].sent_bytes, 60);
    // The clock hasn't moved: only going backwards gets this past the throttle.
    progress(0);
    rig.sync();
    assert_eq!(rig.row("real").uploads[0].sent_bytes, 0);

    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    driver.await.unwrap();
}

#[tokio::test]
async fn a_refused_delete_releases_the_slot() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(channel(), draft_with_text("", &[("only.txt", 10)]))
        .await
        .unwrap();
    rig.sync();
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    server_has(&rig, message("real", ME, ""));
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;
    rig.backend.fail_next("remove", refusal(500, "INTERNAL"));

    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    driver.await.unwrap();
    rig.sync();

    assert!(
        rig.backend
            .action_calls()
            .iter()
            .any(|call| call == "remove real")
    );
    assert_eq!(
        rig.backend.attaches.lock().unwrap().clone(),
        [("real".to_owned(), None)]
    );
    assert!(rig.rows.iter().any(|row| row.id.as_deref() == Some("real")));
}

#[tokio::test]
async fn a_message_with_replies_is_not_deleted() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(channel(), draft_with_text("", &[("only.txt", 10)]))
        .await
        .unwrap();
    rig.sync();
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;
    rig.sync();
    let mut updated = message_json("real", ME, "");
    updated["replyCount"] = json!(1);
    rig.core
        .ingest(event("updateMessage", json!({ "message": updated })));
    rig.sync();
    assert_eq!(rig.row("real").reply_count, 1);

    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    driver.await.unwrap();
    rig.sync();

    assert!(
        rig.backend
            .action_calls()
            .iter()
            .all(|call| !call.starts_with("remove "))
    );
    assert_eq!(
        rig.backend.attaches.lock().unwrap().clone(),
        [("real".to_owned(), None)]
    );
    assert!(rig.rows.iter().any(|row| row.id.as_deref() == Some("real")));
}

#[tokio::test]
async fn an_attached_file_keeps_the_message() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(
            channel(),
            draft_with_text("", &[("first.txt", 10), ("second.bin", 20)]),
        )
        .await
        .unwrap();
    rig.sync();
    let second_id = rig.rows.last().unwrap().uploads[1].id;
    *rig.backend.upload_error.lock().unwrap() = Some(too_large());
    *rig.backend.upload_error_after.lock().unwrap() = Some(1);
    rig.realtime.ack_ok("real");
    rig.settle().await;
    assert_eq!(rig.row("real").uploads.len(), 1);

    rig.core.remove_upload(nonce, second_id).await.unwrap();
    rig.settle().await;

    assert!(
        rig.backend
            .action_calls()
            .iter()
            .all(|call| !call.starts_with("remove "))
    );
    let attaches = rig.backend.attaches.lock().unwrap().clone();
    assert_eq!(attaches.len(), 2, "{attaches:?}");
    assert_eq!(
        attaches.iter().filter(|(_, file)| file.is_none()).count(),
        1
    );
    assert_eq!(
        attaches.iter().filter(|(_, file)| file.is_some()).count(),
        1
    );
    assert!(rig.rows.iter().any(|row| row.id.as_deref() == Some("real")));
}

#[tokio::test]
async fn a_waiting_file_keeps_the_message() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(
            channel(),
            draft_with_text("", &[("a.txt", 10), ("b.txt", 20)]),
        )
        .await
        .unwrap();
    rig.sync();
    let first_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;

    rig.core.remove_upload(nonce, first_id).await.unwrap();
    driver.await.unwrap();
    rig.sync();

    assert!(
        rig.backend
            .action_calls()
            .iter()
            .all(|call| !call.starts_with("remove "))
    );
    assert!(rig.rows.iter().any(|row| row.id.as_deref() == Some("real")));
    assert_eq!(rig.row("real").uploads.len(), 0);
    let attaches = rig.backend.attaches.lock().unwrap().clone();
    assert_eq!(
        attaches.iter().filter(|(_, file)| file.is_none()).count(),
        1
    );
    assert_eq!(
        attaches.iter().filter(|(_, file)| file.is_some()).count(),
        1
    );
}

#[tokio::test]
async fn an_empty_draft_is_not_sent() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let before = rig.rows.len();
    let error = rig
        .core
        .send_message(channel(), MessageDraft::default())
        .await
        .expect_err("nothing to send");
    assert_eq!(error.to_string(), "nothing to send");
    rig.settle().await;
    assert!(rig.realtime.sent.lock().unwrap().is_empty());
    assert_eq!(rig.rows.len(), before);
    assert!(rig.backend.uploads.lock().unwrap().is_empty());
}

// ---- Files read from disk. ----

/// A file of `size` bytes in the temp directory, removed when the test is done with it.
struct OnDisk(std::path::PathBuf);

impl OnDisk {
    fn new(size: usize) -> Self {
        let path = std::env::temp_dir().join(format!("semaphore-upload-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, vec![7; size]).unwrap();
        Self(path)
    }

    fn draft(&self, delete_when_done: bool) -> MessageDraft {
        MessageDraft {
            text: "with a file".into(),
            files: vec![OutgoingFile {
                name: "clip.mp4".into(),
                mime_type: "video/mp4".into(),
                body: FileBody::Path {
                    path: self.0.clone(),
                    delete_when_done,
                },
            }],
            ..MessageDraft::default()
        }
    }

    fn exists(&self) -> bool {
        self.0.exists()
    }
}

impl Drop for OnDisk {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn sent_from_disk(file: &OnDisk, delete_when_done: bool) -> (Rig, String) {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(channel(), file.draft(delete_when_done))
        .await
        .unwrap();
    rig.sync();
    (rig, nonce)
}

#[tokio::test]
async fn a_copy_is_kept_until_it_is_attached_then_deleted() {
    let file = OnDisk::new(40);
    let (mut rig, nonce) = sent_from_disk(&file, true).await;
    assert_eq!(rig.rows.last().unwrap().uploads[0].size_bytes, 40);
    *rig.backend.upload_error.lock().unwrap() = Some(too_large());
    rig.realtime.ack_ok("real");
    rig.settle().await;
    // A failed upload can be retried, so the copy stays.
    assert!(file.exists());
    let upload_id = rig.row("real").uploads[0].id;
    rig.core.retry_upload(nonce, upload_id).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.attaches.lock().unwrap().len(), 1);
    assert!(!file.exists());
}

#[tokio::test]
async fn a_file_that_is_not_ours_is_left_alone() {
    let file = OnDisk::new(40);
    let (mut rig, _) = sent_from_disk(&file, false).await;
    rig.realtime.ack_ok("real");
    rig.settle().await;
    assert_eq!(rig.backend.attaches.lock().unwrap().len(), 1);
    assert!(file.exists());
}

#[tokio::test]
async fn cancelling_an_upload_under_way_deletes_the_copy() {
    let file = OnDisk::new(40);
    let (rig, nonce) = sent_from_disk(&file, true).await;
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel::<()>();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let running = start(&rig);
    wait_until(|| !rig.backend.uploads.lock().unwrap().is_empty()).await;
    assert!(file.exists());
    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    running.await.unwrap();
    assert!(
        rig.backend
            .attaches
            .lock()
            .unwrap()
            .iter()
            .all(|(_, file)| file.is_none())
    );
    assert!(!file.exists());
}

#[tokio::test]
async fn a_refused_send_leaves_the_copy_for_the_composer() {
    let file = OnDisk::new(40);
    // Nothing is open, so there is no row to send with.
    let rig = Rig::new().signed_in().await;
    let refused = rig
        .core
        .send_message_with_row(channel(), file.draft(true))
        .await;
    assert!(refused.is_err());
    assert!(file.exists());
}

#[tokio::test]
async fn signing_out_deletes_the_copy() {
    let file = OnDisk::new(40);
    let (rig, _) = sent_from_disk(&file, true).await;
    assert!(file.exists());
    rig.core.sign_out().await.unwrap();
    assert!(!file.exists());
}

#[tokio::test]
async fn files_of_a_send_whose_ack_was_lost_upload_once_after_the_catch_up() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let (ack, later) = oneshot::channel();
    rig.realtime.ack(Ack::Later(later));
    let nonce = rig
        .core
        .send_message(channel(), draft_with(&[("a.txt", 10)]))
        .await
        .unwrap();
    let running = start(&rig);
    wait_until(|| rig.realtime.sent_nonces().contains(&nonce)).await;
    // The server saved it; the socket drops before its answer and its echo.
    let mut saved = message("real", ME, "with files");
    saved.client_nonce = Some(nonce.clone());
    let mut rows = history("m", 1);
    rows.insert(0, saved);
    rig.core.ingest(dropped());
    rig.backend.set_messages(rows);
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    wait_until(|| rig.backend.attaches.lock().unwrap().len() == 1).await;
    ack.send(Ok(vec![json!({ "ok": true, "messageId": "real" })]))
        .unwrap();
    rig.core.retry_send(nonce).await.unwrap();
    running.await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.uploads.lock().unwrap().len(), 1);
    assert_eq!(rig.backend.attaches.lock().unwrap().len(), 1);
    assert_eq!(rig.ids(), ["m-0", "real"]);
}

fn attach_failed(status: u16, code: ErrorCode) -> BackendError {
    BackendError {
        status,
        code,
        message: "no".into(),
        retryable: false,
        retry_after_ms: None,
    }
}

/// A message `real` with one file whose attach failed with `error`, and the upload's id.
async fn attach_refused(error: BackendError) -> (Rig, String, u64) {
    let (mut rig, nonce) = sent_with(&[("a.bin", 30)]).await;
    *rig.backend.attach_error.lock().unwrap() = Some(error);
    rig.realtime.ack_ok("real");
    rig.settle().await;
    let upload = rig.row("real").uploads[0].clone();
    assert!(upload.failed.is_some());
    (rig, nonce, upload.id)
}

fn attached_files(rig: &Rig) -> Vec<Option<String>> {
    let attaches = rig.backend.attaches.lock().unwrap();
    attaches.iter().map(|(_, file)| file.clone()).collect()
}

#[tokio::test]
async fn a_retry_after_a_failed_attach_reuses_the_upload() {
    let (mut rig, nonce, upload) =
        attach_refused(attach_failed(403, ErrorCode::AttachNotAllowed)).await;
    rig.core.retry_upload(nonce, upload).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.uploads.lock().unwrap().len(), 1);
    let files = attached_files(&rig);
    assert_eq!(files.len(), 2);
    assert_eq!(files[0], files[1]);
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn a_retry_after_a_lost_attach_answer_attaches_the_same_file() {
    // The server attached it and the answer never came: a second upload would be a second copy.
    let (mut rig, nonce, upload) =
        attach_refused(attach_failed(0, ErrorCode::Unknown("TIMEOUT".into()))).await;
    rig.core.retry_upload(nonce, upload).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.uploads.lock().unwrap().len(), 1);
    let files = attached_files(&rig);
    assert_eq!(files[0], files[1]);
}

#[tokio::test]
async fn a_file_the_server_no_longer_has_is_uploaded_again() {
    let (mut rig, nonce, upload) =
        attach_refused(attach_failed(403, ErrorCode::FileNotOwned)).await;
    rig.core.retry_upload(nonce, upload).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.uploads.lock().unwrap().len(), 2);
    let files = attached_files(&rig);
    assert_eq!(files.len(), 2);
    assert_ne!(files[0], files[1]);
    assert!(rig.row("real").uploads.is_empty());
}

#[tokio::test]
async fn removing_a_file_whose_attach_failed_releases_its_slot() {
    let (mut rig, nonce, upload) =
        attach_refused(attach_failed(403, ErrorCode::AttachNotAllowed)).await;
    rig.core.remove_upload(nonce, upload).await.unwrap();
    rig.settle().await;
    assert_eq!(attached_files(&rig).last(), Some(&None));
    assert_eq!(rig.backend.uploads.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_failed_files_tile_is_still_there_after_the_rows_are_read_again() {
    let (mut rig, _, upload) =
        attach_refused(attach_failed(403, ErrorCode::AttachNotAllowed)).await;
    let mut rows = history("m", 100);
    rows.insert(0, message("real", ME, "with files"));
    rig.backend.set_messages(rows);
    // A jump into history replaces the rows, and coming back reads them from the server.
    let at = rig.core.open_conversation_at(channel(), "m-3".into()).await;
    at.unwrap();
    rig.settle().await;
    assert!(!rig.ids().contains(&"real".to_owned()));
    rig.core.jump_to_present(channel()).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.ids().last().map(String::as_str), Some("real"));
    assert_eq!(rig.row("real").uploads.first().map(|u| u.id), Some(upload));
}

#[tokio::test]
async fn a_send_deleted_while_it_was_sending_drops_its_files() {
    let (mut rig, _) = sent_with(&[("a.bin", 30)]).await;
    assert_eq!(rig.core.held_upload_jobs(), 1);
    rig.realtime
        .ack(Ack::Now(Ok(vec![json!({ "ok": false, "error": {
        "errorCode": "MESSAGE_DELETED", "message": "deleted", "retryable": false,
    } })])));
    rig.settle().await;
    assert_eq!(rig.core.held_upload_jobs(), 0);
    assert!(rig.backend.uploads.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_empty_message_is_not_deleted_by_the_next_session() {
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", 1))
        .await;
    let nonce = rig
        .core
        .send_message(channel(), draft_with_text("", &[("only.txt", 10)]))
        .await
        .unwrap();
    rig.sync();
    let upload_id = rig.rows.last().unwrap().uploads[0].id;
    let (_release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    server_has(&rig, message("real", ME, ""));
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| rig.backend.uploads.lock().unwrap().len() == 1).await;
    // Held as it reads the message, before it deletes it.
    let release = rig.backend.hold_next_action();
    rig.core.remove_upload(nonce, upload_id).await.unwrap();
    wait_until(|| rig.backend.action_calls().contains(&"find_one real".into())).await;

    rig.someone_else().await;
    release.send(()).unwrap();
    driver.await.unwrap();
    rig.core.run_until_idle().await;

    assert_eq!(deletes(&rig), 0);
    assert!(rig.backend.attaches.lock().unwrap().is_empty());
}

// ---- What is unfinished (`Core::outgoing`), cancelling it, and trying again by itself. ----

/// Fails a test that would otherwise hang.
async fn within<T>(test: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), test)
        .await
        .expect("the test hung")
}

/// No answer at all: a dropped connection, a stall.
fn no_answer() -> BackendError {
    BackendError {
        status: 0,
        code: ErrorCode::Unknown("CLIENT_UNREACHABLE".into()),
        message: "the upload stalled".into(),
        retryable: true,
        retry_after_ms: None,
    }
}

fn states(rig: &Rig) -> Vec<OutgoingState> {
    let files = rig.core.outgoing().files;
    files.into_iter().map(|file| file.state).collect()
}

fn uploaded(rig: &Rig) -> usize {
    rig.backend.uploads.lock().unwrap().len()
}

async fn cancel_all(rig: &Rig) {
    let files = rig.core.outgoing().files;
    let ids = files.iter().map(|file| file.upload_id).collect();
    rig.core.cancel_uploads(ids).await.unwrap();
}

async fn network_gone(rig: &mut Rig) {
    rig.core.network_changed(NetworkState::Unavailable);
    rig.settle().await;
}

async fn network_back(rig: &mut Rig) {
    rig.core.network_changed(NetworkState::Available);
    rig.settle().await;
}

fn announced(events: &[CoreEvent]) -> usize {
    events
        .iter()
        .filter(|event| {
            matches!(
                event,
                CoreEvent::ViewChanged {
                    view: ViewKey::Outgoing
                }
            )
        })
        .count()
}

/// A message `real` whose one upload got no answer.
async fn unanswered_upload() -> (Rig, String) {
    let (mut rig, nonce) = sent_with(&[("a.bin", 30)]).await;
    *rig.backend.upload_error.lock().unwrap() = Some(no_answer());
    rig.realtime.ack_ok("real");
    rig.settle().await;
    assert_eq!(uploaded(&rig), 1);
    assert!(rig.row("real").uploads[0].failed.is_some());
    (rig, nonce)
}

/// A file alone, no words, sent with no window loaded, held as it uploads.
async fn unloaded_upload() -> (Rig, oneshot::Sender<()>, tokio::task::JoinHandle<()>) {
    let rig = Rig::new().signed_in().await;
    rig.core
        .send_message(channel(), draft_with_text("", &[("a.txt", 10)]))
        .await
        .unwrap();
    let (release, gate) = oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    rig.realtime.ack_ok("real");
    let driver = start(&rig);
    wait_until(|| uploaded(&rig) == 1).await;
    (rig, release, driver)
}

#[tokio::test]
async fn outgoing_follows_each_file_from_before_the_ack_until_it_is_attached() {
    within(async {
        let (mut rig, nonce) = sent_with(&[("a.txt", 10), ("b.png", 20)]).await;
        let view = rig.core.outgoing();
        assert_eq!(view.pending_sends, 1);
        let file = &view.files[0];
        assert_eq!(file.client_nonce, nonce);
        assert_eq!((file.name.as_str(), file.size_bytes), ("a.txt", 10));
        assert_eq!(file.upload_id, rig.rows.last().unwrap().uploads[0].id);
        assert_eq!(file.link.conversation, channel());
        assert_eq!(file.link.message_id, None);
        assert_eq!(file.parent_message_id, None);
        assert_eq!(
            states(&rig),
            [OutgoingState::Waiting, OutgoingState::Waiting]
        );

        let (release_upload, gate) = oneshot::channel();
        *rig.backend.upload_gate.lock().unwrap() = Some(gate);
        let (release_attach, gate) = oneshot::channel();
        *rig.backend.attach_gate.lock().unwrap() = Some(gate);
        rig.realtime.ack_ok("real");
        let driver = start(&rig);
        wait_until(|| uploaded(&rig) == 1).await;
        assert_eq!(rig.core.outgoing().pending_sends, 0);
        assert_eq!(
            states(&rig),
            [OutgoingState::Sending, OutgoingState::Waiting]
        );
        let link = rig.core.outgoing().files[0].link.clone();
        assert_eq!(link.message_id.as_deref(), Some("real"));
        let progress = rig.backend.upload_progress.lock().unwrap().clone().unwrap();
        progress(4);
        assert_eq!(rig.core.outgoing().files[0].sent_bytes, 4);

        release_upload.send(()).unwrap();
        wait_until(|| rig.backend.attaches.lock().unwrap().len() == 1).await;
        assert_eq!(
            states(&rig),
            [OutgoingState::Attaching, OutgoingState::Waiting]
        );
        release_attach.send(()).unwrap();
        driver.await.unwrap();
        rig.settle().await;
        assert_eq!(rig.core.outgoing(), Default::default());
    })
    .await;
}

#[tokio::test]
async fn a_failed_send_and_its_files_are_failed_not_pending() {
    within(async {
        let (mut rig, _) = sent_with(&[("a.txt", 10)]).await;
        rig.realtime
            .ack(Ack::Now(Ok(vec![json!({ "ok": false, "error": {
            "errorCode": "RATE_LIMITED", "message": "slow down", "retryable": false,
        } })])));
        rig.settle().await;
        assert_eq!(rig.core.outgoing().pending_sends, 0);
        assert!(matches!(
            states(&rig).as_slice(),
            [OutgoingState::Failed { error }] if error.message == "slow down"
        ));
    })
    .await;
}

#[tokio::test]
async fn a_failed_upload_stays_listed_until_the_session_ends() {
    within(async {
        let (mut rig, _) = sent_with(&[("big.bin", 30)]).await;
        *rig.backend.upload_error.lock().unwrap() = Some(too_large());
        rig.realtime.ack_ok("real");
        rig.settle().await;
        assert!(matches!(
            states(&rig).as_slice(),
            [OutgoingState::Failed { error }] if error.message == "File too large"
        ));
        rig.core.sign_out().await.unwrap();
        assert_eq!(rig.core.outgoing(), Default::default());
        assert_eq!(announced(&rig.sync()), 1);
    })
    .await;
}

#[tokio::test]
async fn outgoing_is_announced_with_no_window_loaded_and_no_more_often_than_progress_is() {
    within(async {
        let (rig, release, driver) = unloaded_upload().await;
        assert!(announced(&rig.events.take()) >= 2, "sent, then started");
        let progress = rig.backend.upload_progress.lock().unwrap().clone().unwrap();
        // Ten bytes: under 5% apart is nothing here, so one byte at a time each is news.
        progress(1);
        assert_eq!(announced(&rig.events.take()), 1);
        // Nothing moved and no time passed: nothing to say.
        progress(1);
        assert_eq!(announced(&rig.events.take()), 0);
        release.send(()).unwrap();
        driver.await.unwrap();
        assert!(announced(&rig.events.take()) >= 1);
        assert_eq!(rig.core.outgoing(), Default::default());
    })
    .await;
}

#[tokio::test]
async fn a_text_send_is_pending_until_it_settles() {
    within(async {
        let rig = Rig::new().signed_in().await;
        rig.events.take();
        rig.core
            .send_message(channel(), draft_with_text("hello", &[]))
            .await
            .unwrap();
        assert_eq!(rig.core.outgoing().pending_sends, 1);
        assert_eq!(announced(&rig.events.take()), 1);
        rig.realtime.ack_ok("real");
        rig.core.run_until_idle().await;
        assert_eq!(rig.core.outgoing().pending_sends, 0);
        assert_eq!(announced(&rig.events.take()), 1);
    })
    .await;
}

#[tokio::test]
async fn a_thread_replys_file_links_to_the_channel_holding_the_thread() {
    within(async {
        let rig = Rig::new()
            .signed_in()
            .await
            .open_channel(history("m", 1))
            .await;
        let thread = Conversation::Thread {
            parent_message_id: "m-0".into(),
        };
        rig.core
            .send_message(thread, draft_with(&[("a.txt", 10)]))
            .await
            .unwrap();
        let file = rig.core.outgoing().files[0].clone();
        assert_eq!(file.link.conversation, channel());
        assert_eq!(file.parent_message_id.as_deref(), Some("m-0"));
    })
    .await;
}

#[tokio::test]
async fn an_unanswered_upload_waits_for_the_network_and_tries_again_by_itself() {
    within(async {
        let (mut rig, _) = unanswered_upload().await;
        // Nothing has changed about the network, so nothing to try again for.
        assert!(matches!(
            states(&rig).as_slice(),
            [OutgoingState::Failed { .. }]
        ));
        network_gone(&mut rig).await;
        assert_eq!(states(&rig), [OutgoingState::Waiting]);
        assert_eq!(uploaded(&rig), 1);
        network_back(&mut rig).await;
        assert_eq!(uploaded(&rig), 2);
        assert_eq!(rig.backend.attaches.lock().unwrap().len(), 1);
        assert!(rig.row("real").uploads.is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_failure_reported_after_the_network_changed_is_retried_at_once() {
    within(async {
        let (mut rig, _) = sent_with(&[("a.bin", 30)]).await;
        let (release, gate) = oneshot::channel();
        *rig.backend.upload_gate.lock().unwrap() = Some(gate);
        rig.realtime.ack_ok("real");
        let driver = start(&rig);
        wait_until(|| uploaded(&rig) == 1).await;
        // Wi-Fi to mobile: only word of the new network, and then the old request dies.
        rig.core.network_changed(NetworkState::Available);
        *rig.backend.upload_error.lock().unwrap() = Some(no_answer());
        release.send(()).unwrap();
        driver.await.unwrap();
        rig.settle().await;
        assert_eq!(uploaded(&rig), 2);
        assert!(rig.row("real").uploads.is_empty());
    })
    .await;
}

#[tokio::test]
async fn an_upload_is_retried_by_itself_three_times_at_most() {
    within(async {
        let (mut rig, _) = unanswered_upload().await;
        for _ in 0..5 {
            network_gone(&mut rig).await;
            *rig.backend.upload_error.lock().unwrap() = Some(no_answer());
            network_back(&mut rig).await;
        }
        assert_eq!(uploaded(&rig), 4);
        network_gone(&mut rig).await;
        // No more of its own tries: it failed, network or not.
        assert!(matches!(
            states(&rig).as_slice(),
            [OutgoingState::Failed { .. }]
        ));
    })
    .await;
}

#[tokio::test]
async fn an_attach_with_no_answer_is_retried_without_uploading_again() {
    within(async {
        let (mut rig, _) = sent_with(&[("a.bin", 30)]).await;
        *rig.backend.attach_error.lock().unwrap() = Some(no_answer());
        rig.realtime.ack_ok("real");
        rig.settle().await;
        network_back(&mut rig).await;
        assert_eq!(uploaded(&rig), 1);
        let files = attached_files(&rig);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0], files[1]);
        assert!(rig.row("real").uploads.is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_refusal_is_never_retried_by_itself() {
    within(async {
        // Refused with a status, or nothing a second try would change.
        for error in [
            too_large(),
            attach_failed(503, ErrorCode::Unknown("UNKNOWN".into())),
            attach_failed(0, ErrorCode::Unknown("UNKNOWN".into())),
        ] {
            let (mut rig, _) = sent_with(&[("a.bin", 30)]).await;
            *rig.backend.upload_error.lock().unwrap() = Some(error);
            rig.realtime.ack_ok("real");
            rig.settle().await;
            network_gone(&mut rig).await;
            network_back(&mut rig).await;
            assert_eq!(uploaded(&rig), 1);
        }
    })
    .await;
}

#[tokio::test]
async fn a_removed_or_signed_out_upload_is_not_retried() {
    within(async {
        let (mut rig, nonce) = unanswered_upload().await;
        let upload_id = rig.row("real").uploads[0].id;
        rig.core.remove_upload(nonce, upload_id).await.unwrap();
        network_back(&mut rig).await;
        assert_eq!(uploaded(&rig), 1);

        let (mut rig, _) = unanswered_upload().await;
        rig.someone_else().await;
        network_back(&mut rig).await;
        assert_eq!(uploaded(&rig), 1);
    })
    .await;
}

#[tokio::test]
async fn a_manual_retry_has_no_automatic_one_running_beside_it() {
    within(async {
        let (mut rig, nonce) = unanswered_upload().await;
        network_gone(&mut rig).await;
        let upload_id = rig.row("real").uploads[0].id;
        let (release, gate) = oneshot::channel();
        *rig.backend.upload_gate.lock().unwrap() = Some(gate);
        rig.core.retry_upload(nonce, upload_id).await.unwrap();
        let driver = start(&rig);
        wait_until(|| uploaded(&rig) == 2).await;
        rig.core.network_changed(NetworkState::Available);
        rig.core.run_until_idle().await;
        assert_eq!(uploaded(&rig), 2);
        release.send(()).unwrap();
        driver.await.unwrap();
        rig.settle().await;
        assert_eq!(uploaded(&rig), 2);
        assert_eq!(rig.backend.attaches.lock().unwrap().len(), 1);
    })
    .await;
}

#[tokio::test]
async fn a_network_that_returned_while_suspended_is_acted_on_by_resume() {
    within(async {
        let (mut rig, _) = unanswered_upload().await;
        rig.core.suspend();
        rig.core.network_changed(NetworkState::Available);
        rig.settle().await;
        assert_eq!(uploaded(&rig), 1);
        rig.core.resume();
        rig.settle().await;
        assert_eq!(uploaded(&rig), 2);
    })
    .await;
}

#[tokio::test]
async fn cancelling_before_the_ack_releases_every_slot_once_it_arrives() {
    within(async {
        let (mut rig, _) = sent_with(&[("a.txt", 10), ("b.txt", 20)]).await;
        cancel_all(&rig).await;
        rig.sync();
        assert!(rig.core.outgoing().files.is_empty());
        assert_eq!(rig.rows.last().unwrap().pending_attachments, 0);
        rig.realtime.ack_ok("real");
        rig.settle().await;
        assert_eq!(uploaded(&rig), 0);
        assert_eq!(attached_files(&rig), [None, None]);
        assert_eq!(deletes(&rig), 0, "it has words");
    })
    .await;
}

#[tokio::test]
async fn cancelling_stops_the_running_file_and_starts_none() {
    within(async {
        let (mut rig, _) = sent_with(&[("a.txt", 10), ("b.txt", 20)]).await;
        let (_release, gate) = oneshot::channel::<()>();
        *rig.backend.upload_gate.lock().unwrap() = Some(gate);
        rig.realtime.ack_ok("real");
        let driver = start(&rig);
        wait_until(|| uploaded(&rig) == 1).await;
        cancel_all(&rig).await;
        driver.await.unwrap();
        rig.settle().await;
        assert_eq!(uploaded(&rig), 1);
        assert_eq!(attached_files(&rig), [None, None]);
        assert!(rig.row("real").uploads.is_empty());
        assert_eq!(rig.core.outgoing(), Default::default());
    })
    .await;
}

#[tokio::test]
async fn cancelling_leaves_the_file_being_attached() {
    within(async {
        let (mut rig, _) = sent_with(&[("a.txt", 10), ("b.txt", 20)]).await;
        let (release, gate) = oneshot::channel();
        *rig.backend.attach_gate.lock().unwrap() = Some(gate);
        rig.realtime.ack_ok("real");
        let driver = start(&rig);
        wait_until(|| rig.backend.attaches.lock().unwrap().len() == 1).await;
        cancel_all(&rig).await;
        assert_eq!(states(&rig), [OutgoingState::Attaching]);
        release.send(()).unwrap();
        driver.await.unwrap();
        rig.settle().await;
        assert_eq!(uploaded(&rig), 1);
        assert_eq!(rig.core.outgoing(), Default::default());
    })
    .await;
}

#[tokio::test]
async fn cancelling_with_no_window_loaded_deletes_a_message_left_empty() {
    within(async {
        let (rig, _release, driver) = unloaded_upload().await;
        server_has(&rig, message("real", ME, ""));
        cancel_all(&rig).await;
        driver.await.unwrap();
        rig.core.run_until_idle().await;
        assert_eq!(deletes(&rig), 1);
        assert!(rig.backend.attaches.lock().unwrap().is_empty());
    })
    .await;
}

#[tokio::test]
async fn an_unloaded_message_the_server_says_has_text_keeps_it_and_releases_the_slot() {
    within(async {
        let (rig, _release, driver) = unloaded_upload().await;
        server_has(&rig, message("real", ME, "written elsewhere"));
        let upload_id = rig.core.outgoing().files[0].upload_id;
        let nonce = rig.core.outgoing().files[0].client_nonce.clone();
        rig.core.remove_upload(nonce, upload_id).await.unwrap();
        driver.await.unwrap();
        rig.core.run_until_idle().await;
        assert_eq!(deletes(&rig), 0);
        assert_eq!(attached_files(&rig), [None]);
    })
    .await;
}

#[tokio::test]
async fn cancelling_some_files_leaves_one_that_failed_earlier_to_be_retried() {
    within(async {
        let (mut rig, nonce) = sent_with(&[("bad.txt", 10)]).await;
        *rig.backend.upload_error.lock().unwrap() = Some(too_large());
        rig.realtime.ack_ok("real");
        rig.settle().await;
        let failed = rig.core.outgoing().files[0].upload_id;
        let other = rig
            .core
            .send_message(channel(), draft_with(&[("b.txt", 20)]))
            .await
            .unwrap();
        let files = rig.core.outgoing().files;
        let shown = files
            .iter()
            .find(|file| file.client_nonce == other)
            .unwrap();
        rig.core
            .cancel_uploads(vec![shown.upload_id])
            .await
            .unwrap();
        let left = rig.core.outgoing().files;
        assert_eq!(left.len(), 1);
        assert_eq!((left[0].upload_id, &left[0].client_nonce), (failed, &nonce));
    })
    .await;
}

#[tokio::test]
async fn a_retry_by_hand_gives_the_automatic_retries_back() {
    within(async {
        let (mut rig, nonce) = unanswered_upload().await;
        for _ in 0..MAX_AUTO_RETRIES {
            network_gone(&mut rig).await;
            *rig.backend.upload_error.lock().unwrap() = Some(no_answer());
            network_back(&mut rig).await;
        }
        let spent = uploaded(&rig);
        assert_eq!(spent, 1 + usize::from(MAX_AUTO_RETRIES));
        let upload_id = rig.row("real").uploads[0].id;
        *rig.backend.upload_error.lock().unwrap() = Some(no_answer());
        rig.core.retry_upload(nonce, upload_id).await.unwrap();
        rig.settle().await;
        assert_eq!(uploaded(&rig), spent + 1);
        network_gone(&mut rig).await;
        assert_eq!(states(&rig), [OutgoingState::Waiting]);
        network_back(&mut rig).await;
        assert_eq!(uploaded(&rig), spent + 2);
    })
    .await;
}

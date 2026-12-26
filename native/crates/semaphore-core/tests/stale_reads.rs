//! A read that ends after its session, or for a window since replaced by another of the same
//! conversation, changes nothing: signed out and in as someone else during each kind of read.

mod common;

use common::w5a::COMMUNITY;
use common::w5b::refusal;
use common::*;
use semaphore_core::model::{
    CaptureRequest, ClipDestination, Conversation, ReplayMinutes, SessionState,
};
use semaphore_core::platform::CoreEvent;
use semaphore_wire::enums::ErrorCode;
use std::sync::atomic::Ordering;
use tokio::sync::{oneshot, oneshot::Sender};
use tokio::task::JoinHandle;

async fn turns() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

/// Runs what is queued, beside a read that is still held.
async fn run_beside(rig: &mut Rig) -> Vec<CoreEvent> {
    let core = rig.core.clone();
    drop(tokio::spawn(async move { core.run_until_idle().await }));
    turns().await;
    rig.sync()
}

fn hold(gate: &std::sync::Mutex<Option<oneshot::Receiver<()>>>) -> Sender<()> {
    let (release, held) = oneshot::channel();
    *gate.lock().unwrap() = Some(held);
    release
}

async fn channel_of(count: usize) -> Rig {
    let rig = Rig::new()
        .signed_in()
        .await
        .open_channel(history("m", count))
        .await;
    rig.core.run_until_idle().await;
    rig
}

fn start<T: Send + 'static>(run: impl Future<Output = T> + Send + 'static) -> JoinHandle<T> {
    tokio::spawn(run)
}

/// Someone else signs in, and opens the channel.
async fn next_session(rig: &mut Rig) {
    rig.someone_else().await;
    rig.sync();
    rig.rows.clear();
    rig.core.open_conversation(channel()).await.unwrap();
    run_beside(rig).await;
}

/// The held read ends: nothing of the new session's moves.
async fn ends_unnoticed(rig: &mut Rig, release: Sender<()>, running: JoinHandle<impl Send>) {
    let rows = rig.ids();
    let pages = rig.backend.page_requests.load(Ordering::SeqCst);
    release.send(()).unwrap();
    let _ = running.await.unwrap();
    let events = run_beside(rig).await;
    assert_eq!(rig.ids(), rows);
    assert_eq!(rig.backend.page_requests.load(Ordering::SeqCst), pages);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, CoreEvent::Landed { .. })),
        "{events:?}"
    );
}

#[tokio::test]
async fn an_older_page_from_an_ended_session_is_dropped() {
    let mut rig = channel_of(100).await;
    let release = hold(&rig.backend.gate);
    let core = rig.core.clone();
    let older = start(async move { core.load_older(channel()).await });
    turns().await;
    next_session(&mut rig).await;
    assert_eq!(rig.ids().len(), 25);
    ends_unnoticed(&mut rig, release, older).await;
}

#[tokio::test]
async fn a_newer_page_from_an_ended_session_is_dropped() {
    let mut rig = channel_of(200).await;
    let core = rig.core.clone();
    core.open_conversation_at(channel(), "m-30".into())
        .await
        .unwrap();
    rig.settle().await;
    let release = hold(&rig.backend.gate);
    let core = rig.core.clone();
    let newer = start(async move { core.load_newer(channel()).await });
    turns().await;
    // Opened as the first session did, so that the two windows have been through as much.
    next_session(&mut rig).await;
    rig.core
        .open_conversation_at(channel(), "m-30".into())
        .await
        .unwrap();
    run_beside(&mut rig).await;
    assert!(
        !rig.ids().is_empty(),
        "the new session is up in the history"
    );
    ends_unnoticed(&mut rig, release, newer).await;
}

/// A catch-up of the channel, held on its page.
async fn held_catch_up(rig: &Rig) -> (Sender<()>, JoinHandle<()>) {
    let release = hold(&rig.backend.gate);
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let core = rig.core.clone();
    let running = start(async move { core.run_until_idle().await });
    turns().await;
    (release, running)
}

#[tokio::test]
async fn a_catch_up_from_an_ended_session_is_dropped() {
    let mut rig = channel_of(3).await;
    let (release, running) = held_catch_up(&rig).await;
    a_load_from_an_ended_session(&mut rig, release, running).await;
}

/// No sign-out here: only the window's own number tells the old read apart.
#[tokio::test]
async fn a_catch_up_of_a_window_since_dropped_is_dropped() {
    let mut rig = channel_of(3).await;
    let (release, running) = held_catch_up(&rig).await;
    rig.core.ingest(event(
        "channelDeleted",
        serde_json::json!({ "communityId": "community", "channelId": CHANNEL }),
    ));
    rig.sync();
    rig.rows.clear();
    the_new_window_loads_as_the_old_read_ends(&mut rig, release, running).await;
}

#[tokio::test]
async fn an_older_pages_401_does_not_end_the_next_session() {
    let mut rig = channel_of(100).await;
    let release = hold(&rig.backend.gate);
    let core = rig.core.clone();
    let older = start(async move { core.load_older(channel()).await });
    turns().await;
    next_session(&mut rig).await;
    *rig.backend.page_error.lock().unwrap() = Some(api_error(
        401,
        ErrorCode::Unknown("UNAUTHORIZED".into()),
        "No",
    ));
    ends_unnoticed(&mut rig, release, older).await;
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
}

/// The new session's own first load is still out when the old one ends: a message that arrives
/// then must not be lost under the new load's answer.
async fn a_load_from_an_ended_session(
    rig: &mut Rig,
    release: Sender<()>,
    old: JoinHandle<impl Send>,
) {
    rig.someone_else().await;
    rig.sync();
    rig.rows.clear();
    the_new_window_loads_as_the_old_read_ends(rig, release, old).await;
}

async fn the_new_window_loads_as_the_old_read_ends(
    rig: &mut Rig,
    release: Sender<()>,
    old: JoinHandle<impl Send>,
) {
    let second = hold(&rig.backend.gate);
    let core = rig.core.clone();
    let opening = start(async move { core.open_conversation(channel()).await });
    turns().await;
    release.send(()).unwrap();
    let _ = old.await.unwrap();
    // Not in the new load's answer, which was made as it was asked for.
    rig.core
        .ingest(new_message("m-3", "someone", "as it loads"));
    second.send(()).unwrap();
    opening.await.unwrap().unwrap();
    rig.settle().await;
    assert_eq!(rig.ids(), ["m-0", "m-1", "m-2", "m-3"]);
}

#[tokio::test]
async fn a_first_load_from_an_ended_session_leaves_the_next_alone() {
    let mut rig = Rig::new().signed_in().await;
    rig.backend.set_messages(history("m", 3));
    let release = hold(&rig.backend.gate);
    let core = rig.core.clone();
    let old = start(async move { core.open_conversation(channel()).await });
    turns().await;
    a_load_from_an_ended_session(&mut rig, release, old).await;
}

#[tokio::test]
async fn a_jumps_load_from_an_ended_session_leaves_the_next_alone() {
    let mut rig = Rig::new().signed_in().await;
    rig.backend.set_messages(history("m", 3));
    let release = hold(&rig.backend.around_gate);
    let core = rig.core.clone();
    let old = start(async move { core.open_conversation_at(channel(), "m-1".into()).await });
    turns().await;
    a_load_from_an_ended_session(&mut rig, release, old).await;
}

#[tokio::test]
async fn a_threads_load_from_an_ended_session_leaves_the_next_alone() {
    let thread = || Conversation::Thread {
        parent_message_id: "parent".into(),
    };
    let rig = Rig::new().signed_in().await;
    let set = |count: usize| {
        rig.backend.thread_replies.lock().unwrap().insert(
            "parent".into(),
            (0..count)
                .map(|n| message(&format!("r-{n}"), "someone", "reply"))
                .collect(),
        );
    };
    set(1);
    let release = hold(&rig.backend.replies_gate);
    let core = rig.core.clone();
    let old = start(async move { core.open_conversation(thread()).await });
    turns().await;
    rig.someone_else().await;
    let second = hold(&rig.backend.replies_gate);
    let core = rig.core.clone();
    let opening = start(async move { core.open_conversation(thread()).await });
    turns().await;
    rig.events.take();
    release.send(()).unwrap();
    let _ = old.await.unwrap();
    // Not in the new load's answer, which was made as it was asked for.
    let mut late = common::message_json("r-9", "someone", "as it loads");
    late["parentMessageId"] = serde_json::json!("parent");
    rig.core.ingest(event(
        "newThreadReply",
        serde_json::json!({
            "parentMessageId": "parent", "reply": late,
            "channelId": CHANNEL, "directMessageGroupId": null,
        }),
    ));
    second.send(()).unwrap();
    opening.await.unwrap().unwrap();
    rig.core.run_until_idle().await;
    let mut rows = Vec::new();
    for event in rig.events.take() {
        if let CoreEvent::MessagesChanged { conversation, ops } = event
            && conversation == thread()
        {
            apply(&mut rows, &ops);
        }
    }
    let ids: Vec<_> = rows.iter().filter_map(|row| row.id.clone()).collect();
    assert_eq!(ids, ["r-0", "r-9"]);
}

#[tokio::test]
async fn a_reset_waiting_for_counts_reads_nothing_in_the_next_session() {
    let mut rig = channel_of(100).await;
    rig.core
        .open_conversation_at(channel(), "m-3".into())
        .await
        .unwrap();
    rig.settle().await;
    let release = hold(&rig.backend.unread_gate);
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    // Runs the counts' read and the reload, which waits for them. Polled by hand, so that it goes on only once the new session's window is there.
    let core = rig.core.clone();
    let mut reload = std::pin::pin!(async move { core.run_until_idle().await });
    tokio::select! {
        biased;
        () = &mut reload => panic!("the reload didn't wait for the counts"),
        () = turns() => {}
    }
    rig.someone_else().await;
    rig.sync();
    rig.rows.clear();
    let pages = rig.backend.page_requests.load(Ordering::SeqCst);
    // Not a 401, which would end this session too and take the window with it.
    *rig.backend.page_error.lock().unwrap() = Some(refusal(500, "no"));
    assert!(rig.core.open_conversation(channel()).await.is_err());
    run_beside(&mut rig).await;
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    release.send(()).unwrap();
    reload.await;
    run_beside(&mut rig).await;
    // The new session's own open read once, and the old reload nothing.
    assert_eq!(rig.backend.page_requests.load(Ordering::SeqCst), pages + 1);
}

#[tokio::test]
async fn an_unread_open_waiting_for_counts_opens_nothing_in_the_next_session() {
    let mut rig = Rig::new();
    rig.backend.set_messages(history("m", 3));
    let release = hold(&rig.backend.unread_gate);
    let core = rig.core.clone();
    core.sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    core.ingest(connected());
    core.ingest(subscribed());
    drop(start(async move { core.run_until_idle().await }));
    turns().await;
    let core = rig.core.clone();
    let old = start(async move { core.open_conversation_unread(channel()).await });
    turns().await;
    rig.someone_else().await;
    let dm = Conversation::DirectMessage { id: "dm-1".into() };
    rig.core.open_conversation(dm).await.unwrap();
    run_beside(&mut rig).await;
    release.send(()).unwrap();
    old.await.unwrap().unwrap();
    run_beside(&mut rig).await;
    // Only the DM was opened, and its pages aren't counted here: none of the channel's was read.
    assert_eq!(rig.backend.page_requests.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_read_mark_that_failed_in_an_ended_session_is_not_sent_again_by_the_next() {
    let marks = |rig: &Rig| {
        let emitted = rig.realtime.emitted.lock().unwrap();
        emitted
            .iter()
            .filter(|(name, _)| name == "markAsRead")
            .count()
    };
    let mut rig = Rig::new().signed_in().await;
    rig.backend.set_messages(history("m", 3));
    let release = hold(&rig.realtime.emit_gate);
    let report = |rig: &Rig, events: &[CoreEvent]| {
        let landing = events.iter().find_map(|event| match event {
            CoreEvent::Landed { id, .. } => Some(*id),
            _ => None,
        });
        rig.core
            .set_at_newest(channel(), landing.expect("lands"), true);
    };
    rig.core.open_conversation(channel()).await.unwrap();
    let events = rig.settle().await;
    report(&rig, &events);
    let core = rig.core.clone();
    let old = start(async move { core.run_until_idle().await });
    turns().await;
    assert_eq!(marks(&rig), 1);
    rig.someone_else().await;
    rig.sync();
    rig.rows.clear();
    rig.core.open_conversation(channel()).await.unwrap();
    let events = run_beside(&mut rig).await;
    report(&rig, &events);
    run_beside(&mut rig).await;
    assert_eq!(marks(&rig), 2);
    *rig.realtime.emit_fails.lock().unwrap() = true;
    release.send(()).unwrap();
    old.await.unwrap();
    *rig.realtime.emit_fails.lock().unwrap() = false;
    rig.core.set_focused(false);
    rig.core.set_focused(true);
    rig.settle().await;
    assert_eq!(marks(&rig), 2);
}

// Commands whose answer comes back after the session that gave them.

/// Waits until the held command has reached the backend.
async fn reached(rig: &Rig, calls: usize) {
    for _ in 0..10_000 {
        if rig.backend.action_calls().len() > calls {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the call never reached the backend");
}

#[tokio::test]
async fn a_leave_from_an_ended_session_leaves_the_next_alone() {
    let mut rig = Rig::new().signed_in().await;
    let hold = rig.backend.w4.hold("leave_community");
    let core = rig.core.clone();
    let leaving = start(async move { core.leave_community(COMMUNITY.into()).await });
    turns().await;
    rig.someone_else().await;
    rig.sync();
    hold.send(()).unwrap();
    leaving.await.unwrap().unwrap();
    let events = run_beside(&mut rig).await;
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, CoreEvent::CommunityRemoved { .. })),
        "{events:?}"
    );
}

/// The roles that say who may remove others' messages: another user's by the time they come.
#[tokio::test]
async fn a_moderators_delete_from_an_ended_session_is_not_sent() {
    let id = "00000000-0000-4000-8000-000000000001";
    let mut rig = Rig::new()
        .signed_in()
        .await
        .open_channel(vec![message(id, "ava", "rude")])
        .await;
    rig.backend.make_moderator();
    let calls = rig.backend.action_calls().len();
    let release = rig.backend.hold_next_action();
    let core = rig.core.clone();
    let deleting = start(async move { core.delete_message(id.into(), None).await });
    reached(&rig, calls).await;
    next_session(&mut rig).await;
    release.send(()).unwrap();
    assert!(deleting.await.unwrap().is_err());
    assert_eq!(
        rig.backend.action_calls()[calls..],
        [format!("roles {CHANNEL}")]
    );
}

/// The delete went through, and the next session hears of it from the server: the answer to the
/// old one says nothing, least of all that the new user did it.
#[tokio::test]
async fn an_answered_delete_from_an_ended_session_changes_no_row() {
    for author in [ME, "ava"] {
        let id = "00000000-0000-4000-8000-000000000001";
        let mut rig = Rig::new()
            .signed_in()
            .await
            .open_channel(vec![message(id, author, "x")])
            .await;
        rig.backend.make_moderator();
        if author != ME {
            // The roles are read before the delete is held.
            rig.backend.fail_next("remove_as_mod", refusal(500, "no"));
            assert!(rig.core.delete_message(id.into(), None).await.is_err());
        }
        let calls = rig.backend.action_calls().len();
        let release = rig.backend.hold_next_action();
        let core = rig.core.clone();
        let deleting = start(async move { core.delete_message(id.into(), None).await });
        reached(&rig, calls).await;
        next_session(&mut rig).await;
        assert_eq!(rig.ids(), [id]);
        release.send(()).unwrap();
        deleting.await.unwrap().unwrap();
        run_beside(&mut rig).await;
        assert_eq!(rig.ids(), [id], "{author}");
        assert!(!rig.row(id).removed, "{author}");
    }
}

#[tokio::test]
async fn a_queued_capture_from_an_ended_session_is_not_the_next_ones() {
    let mut rig = Rig::with_media().signed_in().await;
    let hold = rig.backend.w4.hold("capture_async");
    rig.backend
        .w4
        .answer("capture_async", serde_json::json!({ "jobId": "job-1" }));
    let core = rig.core.clone();
    let queued = start(async move {
        core.queue_replay_capture(CaptureRequest {
            minutes: ReplayMinutes::One,
            trim: None,
            destination: ClipDestination::Library,
            snapshot_id: None,
            name: None,
        })
        .await
    });
    turns().await;
    rig.someone_else().await;
    rig.sync();
    hold.send(()).unwrap();
    queued.await.unwrap().unwrap();
    rig.core.ingest(event(
        "replayClipReady",
        serde_json::json!({
            "jobId": "job-1", "clipId": "c9", "fileId": "f9", "durationSeconds": 29.6,
            "requestedDurationSeconds": 30, "sizeBytes": 1234, "downloadUrl": "/file/f9",
            "messageId": null,
        }),
    ));
    let events = run_beside(&mut rig).await;
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, CoreEvent::ReplayClipFinished { .. })),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_clip_change_that_fails_after_its_session_shows_no_error_in_the_next() {
    let mut rig = Rig::with_media().signed_in().await;
    let hold = rig.backend.w4.hold("delete_clip");
    rig.backend.w4.fail_next("delete_clip", refusal(500, "no"));
    let core = rig.core.clone();
    let deleting = start(async move { core.delete_clip("c1".into()).await });
    turns().await;
    rig.someone_else().await;
    rig.sync();
    hold.send(()).unwrap();
    assert!(deleting.await.unwrap().is_err());
    assert_eq!(rig.core.clips().error, None);
}

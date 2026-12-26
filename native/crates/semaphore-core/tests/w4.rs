//! W4: DM calls and the incoming call, moderator voice actions, the soundboard, the replay buffer
//! and clips, voice diagnostics, keep-awake and sound cues, against `FakeBackend`, `FakeMedia` and
//! `FakeClock`.

mod common;

use common::w4::{clip_json, sound_json};
use common::*;
use semaphore_core::backend::BackendError;
use semaphore_core::backend::FileWriter;
use semaphore_core::lifecycle::NetworkState;
use semaphore_core::model::{
    AttachmentKind, CaptureRequest, CapturedClip, ClipDestination, JoinFailureClass,
    LOCAL_REPLAY_LOW_DISK, LoadState, LocalMediaView, LocalReplayStatus, LocalShare,
    NotificationKind, PushedCallRing, QueuedCapture, RING_MS, ReplayClipResult, ReplayMinutes,
    ReplaySnapshot, ReplaySnapshotResult, ReplayState, ReplayTrim, ReplayWait, ScreenShareRequest,
    ShareTracks, ShareVideoCodec, ShareVideoFormat, ShareVp8Reason, SoundCue, VoiceEndReason,
    VoiceModerationCaps, VoiceRoom, VoiceStatus, VoiceView,
};
use semaphore_core::platform::{CoreError, CoreEvent};
use semaphore_core::uploads::FileSaveError;
use semaphore_wire::enums::{ErrorCode, VoiceClientPlatform, VoiceJoinErrorClass};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;

const DM: &str = "dm-1";
const OTHER_DM: &str = "dm-2";
/// Replay start takes the channel as a UUID.
const VOICE: &str = "00000000-0000-4000-8000-000000000001";
const COMMUNITY: &str = "comm";

fn presence(id: &str) -> Value {
    json!({
        "id": id, "username": id, "displayName": format!("{id} name"), "avatarUrl": null,
        "joinedAt": "2026-09-22T18:00:00.000Z", "isDeafened": false, "isServerMuted": false,
    })
}

fn started_with(
    dm: &str,
    by: &str,
    started_at_ms: Option<u64>,
) -> semaphore_core::realtime::RealtimeEvent {
    let mut payload = json!({
        "dmGroupId": dm, "startedBy": by,
        "starter": { "id": by, "username": by, "displayName": format!("{by} name"), "avatarUrl": null },
    });
    if let Some(ms) = started_at_ms {
        payload["startedAt"] = json!(ms);
    }
    event("dmVoiceCallStarted", payload)
}

fn started(dm: &str, by: &str) -> semaphore_core::realtime::RealtimeEvent {
    started_with(dm, by, None)
}

fn started_at(dm: &str, by: &str, started_at_ms: u64) -> semaphore_core::realtime::RealtimeEvent {
    started_with(dm, by, Some(started_at_ms))
}

fn dm_joined(dm: &str, user: &str) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "dmVoiceUserJoined",
        json!({ "dmGroupId": dm, "user": presence(user) }),
    )
}

fn dm_left(dm: &str, user: &str) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "dmVoiceUserLeft",
        json!({ "dmGroupId": dm, "userId": user, "user": presence(user) }),
    )
}

fn voice_channel(id: &str) -> Value {
    json!({
        "id": id, "name": id, "communityId": COMMUNITY, "type": "VOICE", "position": 1,
        "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

fn cues(events: &[CoreEvent]) -> Vec<SoundCue> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::Sound { cue } => Some(*cue),
            _ => None,
        })
        .collect()
}

fn media_calls(rig: &Rig) -> Vec<String> {
    rig.media.calls.lock().unwrap().clone()
}

fn voice_calls(rig: &Rig) -> Vec<String> {
    rig.backend.voice_calls.lock().unwrap().clone()
}

async fn signed_in() -> Rig {
    Rig::with_media().signed_in().await
}

/// In a channel call, the channel in its community's cached list.
async fn in_channel_call(users: &[&str]) -> Rig {
    let rig = Rig::with_media();
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(voice_channel(VOICE));
    *rig.backend.voice_users.lock().unwrap() = users.iter().map(|id| presence(id)).collect();
    let mut rig = rig.signed_in().await;
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    assert_eq!(
        rig.core.channels(COMMUNITY.into()).len(),
        1,
        "the channel is cached"
    );
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    rig
}

async fn in_dm_call(users: &[&str]) -> Rig {
    let mut rig = signed_in().await;
    rig.backend.w4.answer(
        "dm_users",
        Value::Array(users.iter().map(|id| presence(id)).collect()),
    );
    rig.core.join_dm_call(DM.into()).await.unwrap();
    rig.settle().await;
    rig
}

async fn ringing(dm: &str, by: &str) -> Rig {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence(by)]));
    rig.core.ingest(started(dm, by));
    rig.settle().await;
    rig
}

#[tokio::test]
async fn a_dm_call_has_others_only_when_someone_else_is_read_in_it() {
    let rig = signed_in().await;
    for (users, others) in [(vec![], false), (vec![ME], false), (vec![ME, "bob"], true)] {
        rig.backend.w4.answer(
            "dm_users",
            Value::Array(users.iter().map(|id| presence(id)).collect()),
        );
        assert_eq!(
            rig.core.dm_call_has_others(DM.into()).await.unwrap(),
            others,
            "{users:?}"
        );
    }
    assert_eq!(rig.backend.w4.count("dm_presence"), 3, "asked each time");
}

// --- The incoming call ---

#[tokio::test]
async fn someone_elses_call_rings_for_thirty_seconds_with_a_notification() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started(DM, "bob"));
    let events = rig.settle().await;
    let call = rig.core.incoming_call().expect("ringing");
    assert_eq!(call.dm_group_id, DM);
    assert_eq!(call.caller.id, "bob");
    assert_eq!(call.group_name, "bob name");
    assert_eq!(call.expires_at_ms, call.started_at_ms + RING_MS);
    assert_eq!(cues(&events), vec![SoundCue::IncomingRingStart]);
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::Notify { notification } if notification.tag == format!("dm-call-{DM}")
            && notification.title == "bob name is calling"
            && notification.kind == NotificationKind::IncomingCall
    )));
}

#[tokio::test]
async fn a_ring_whose_call_reads_empty_has_already_ended() {
    let mut rig = signed_in().await;
    rig.core.ingest(started(DM, "bob"));
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert_eq!(
        cues(&events),
        vec![SoundCue::IncomingRingStart, SoundCue::IncomingRingStop]
    );
}

#[tokio::test]
async fn our_own_call_does_not_ring() {
    let mut rig = signed_in().await;
    rig.core.ingest(started(DM, ME));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn a_call_we_are_in_does_not_ring() {
    let mut rig = in_dm_call(&[ME]).await;
    // Both called at once: the webhook can announce the other's start too (#662).
    rig.core.ingest(started(DM, "bob"));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn a_call_we_are_still_joining_does_not_ring() {
    let mut rig = signed_in().await;
    let hold = rig.backend.w4.hold("dm_token");
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.join_dm_call(DM.into()).await });
    tokio::task::yield_now().await;
    rig.core.ingest(started(DM, "bob"));
    assert_eq!(rig.core.incoming_call(), None);
    hold.send(()).unwrap();
    join.await.unwrap().unwrap();
    rig.settle().await;
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
}

#[tokio::test]
async fn the_newest_ring_wins_and_keeps_ringing() {
    let mut rig = ringing(DM, "bob").await;
    rig.core.ingest(started(OTHER_DM, "cat"));
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call().unwrap().dm_group_id, OTHER_DM);
    assert!(cues(&events).is_empty(), "no second ring start or a stop");
}

#[tokio::test]
async fn a_ring_gives_up_after_thirty_seconds() {
    let mut rig = ringing(DM, "bob").await;
    rig.clock.advance(RING_MS - 1);
    rig.core.expire_incoming_call();
    assert!(rig.core.incoming_call().is_some(), "too early");
    rig.clock.advance(1);
    rig.core.expire_incoming_call();
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert_eq!(cues(&events), vec![SoundCue::IncomingRingStop]);
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::WithdrawNotifications { tag, .. } if tag == &format!("dm-call-{DM}")
    )));
}

#[tokio::test]
async fn declining_stops_the_ring_and_tells_the_server_once() {
    let mut rig = ringing(DM, "bob").await;
    let before = rig.backend.w4.calls();
    rig.core.decline_incoming_call();
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert_eq!(cues(&events), vec![SoundCue::IncomingRingStop]);
    // The server hears it, so a 1:1 caller's call ends there and this account's other devices
    // stop ringing (`dmVoiceCallDeclined`).
    let mut after = rig.backend.w4.calls();
    assert_eq!(after.pop().as_deref(), Some("dm_decline dm-1"));
    assert_eq!(after, before);
    assert!(rig.core.voice().room.is_none());
}

#[tokio::test]
async fn accepting_leaves_the_channel_call_and_joins_the_dm_call() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started(DM, "bob"));
    rig.settle().await;
    rig.core.accept_incoming_call().await.unwrap();
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    let voice = rig.core.voice();
    assert_eq!(
        voice.room,
        Some(VoiceRoom::Dm {
            dm_group_id: DM.into()
        })
    );
    assert_eq!(voice.channel_id, None);
    assert_eq!(voice.status, VoiceStatus::Connected);
    assert_eq!(voice_calls(&rig), vec!["join", "leave"]);
    let w4 = rig.backend.w4.calls();
    let token = w4.iter().position(|call| call == &format!("dm_token {DM}"));
    let refresh = w4
        .iter()
        .position(|call| call == &format!("dm_refresh {DM}"));
    assert!(token.unwrap() < refresh.unwrap(), "{w4:?}");
    assert!(
        media_calls(&rig)
            .iter()
            .any(|call| call.starts_with("connect ws://livekit dm-token-"))
    );
}

/// Accept pressed with the join held, then failing once released: what the ring does by then is
/// what the test is about. `meanwhile` runs while the join waits.
async fn answering_that_fails(rig: &mut Rig, meanwhile: impl FnOnce(&mut Rig)) -> CoreError {
    answering_that_fails_with(rig, refusal(503, "UNAVAILABLE"), meanwhile).await
}

async fn answering_that_fails_with(
    rig: &mut Rig,
    failure: BackendError,
    meanwhile: impl FnOnce(&mut Rig),
) -> CoreError {
    let hold = rig.backend.w4.hold("dm_token");
    rig.backend.w4.fail_next("dm_token", failure);
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.accept_incoming_call().await });
    tokio::task::yield_now().await;
    assert_eq!(rig.core.incoming_call(), None, "the ring stops at Accept");
    meanwhile(rig);
    hold.send(()).unwrap();
    let error = join.await.unwrap().unwrap_err();
    rig.settle().await;
    error
}

#[tokio::test]
async fn a_failed_answer_rings_again_while_the_caller_is_calling() {
    let mut rig = ringing(DM, "bob").await;
    let rang = rig.core.incoming_call().expect("ringing");
    let hold = rig.backend.w4.hold("dm_token");
    rig.backend
        .w4
        .fail_next("dm_token", refusal(503, "UNAVAILABLE"));
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.accept_incoming_call().await });
    tokio::task::yield_now().await;
    hold.send(()).unwrap();
    join.await.unwrap().unwrap_err();
    let events = rig.settle().await;

    // The same call rings again, with the time it had left, and the ring sound and the OS
    // notification come back with it.
    assert_eq!(rig.core.incoming_call(), Some(rang));
    assert_eq!(
        cues(&events),
        vec![SoundCue::IncomingRingStop, SoundCue::IncomingRingStart]
    );
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::Notify { notification } if notification.kind == NotificationKind::IncomingCall
    )));
    assert_eq!(rig.core.voice().room, None);
    assert_eq!(
        rig.core.voice_diagnostics().last_failure.map(|f| f.class),
        Some(JoinFailureClass::ServerError)
    );

    // Accept can be pressed again, and now it works.
    rig.core.accept_incoming_call().await.unwrap();
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
    assert!(cues(&events).contains(&SoundCue::IncomingRingStop));
}

#[tokio::test]
async fn a_failed_answer_does_not_ring_when_the_caller_hung_up_meanwhile() {
    let mut rig = ringing(DM, "bob").await;
    answering_that_fails(&mut rig, |rig| rig.core.ingest(dm_left(DM, "bob"))).await;
    assert_eq!(rig.core.incoming_call(), None, "nobody is calling");
}

#[tokio::test]
async fn a_failed_answer_does_not_ring_when_the_call_was_answered_elsewhere_meanwhile() {
    // Another device's join looks like ours while ours runs, so what tells them apart is the
    // order: this device's join has failed already, and the ring is back, when it is told.
    let mut rig = ringing(DM, "bob").await;
    answering_that_fails(&mut rig, |_| {}).await;
    assert!(rig.core.incoming_call().is_some(), "rings again");
    rig.core.ingest(dm_joined(DM, ME));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn my_own_join_event_while_my_answer_joins_does_not_end_the_ring_for_good() {
    let mut rig = ringing(DM, "bob").await;
    let hold = rig.backend.w4.hold("dm_token");
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.accept_incoming_call().await });
    tokio::task::yield_now().await;
    // The server saw my join start: this is my own answer, not another device's.
    rig.core.ingest(dm_joined(DM, ME));
    *rig.media.connect_fails.lock().unwrap() = true;
    hold.send(()).unwrap();
    join.await.unwrap().unwrap_err();
    rig.settle().await;
    let ringing = rig.core.incoming_call().expect("rings again");
    assert_eq!(ringing.dm_group_id, DM);
}

/// Accept on two devices at once: LiveKit drops this one with `DuplicateIdentity` before the join
/// finishes. It must not ring while the other device talks.
#[tokio::test]
async fn an_answer_dropped_for_a_named_reason_while_joining_does_not_ring_again() {
    let mut rig = ringing(DM, "bob").await;
    let hold = rig.backend.w4.hold("dm_refresh");
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.accept_incoming_call().await });
    tokio::task::yield_now().await;
    assert!(
        rig.backend.w4.calls().contains(&format!("dm_refresh {DM}")),
        "held"
    );
    rig.core.ingest(dm_joined(DM, ME));
    rig.core.ingest_media(1, ended_report("DuplicateIdentity"));
    hold.send(()).unwrap();
    join.await.unwrap().unwrap_err();
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert_eq!(
        rig.core.voice().ended.map(|ended| ended.reason),
        Some(VoiceEndReason::DuplicateIdentity)
    );
    assert_eq!(rig.core.voice_diagnostics().last_failure, None);
}

#[tokio::test]
async fn an_answer_dropped_with_no_named_reason_while_joining_rings_again() {
    let mut rig = ringing(DM, "bob").await;
    let hold = rig.backend.w4.hold("dm_refresh");
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.accept_incoming_call().await });
    tokio::task::yield_now().await;
    assert!(
        rig.backend.w4.calls().contains(&format!("dm_refresh {DM}")),
        "held"
    );
    rig.core
        .ingest_media(1, ended_report("the network went away"));
    hold.send(()).unwrap();
    join.await.unwrap().unwrap_err();
    rig.settle().await;
    assert_eq!(
        rig.core.incoming_call().map(|call| call.dm_group_id),
        Some(DM.to_string())
    );
}

fn ended_report(error: &str) -> VoiceView {
    VoiceView {
        status: VoiceStatus::Disconnected,
        error: Some(error.into()),
        ..VoiceView::default()
    }
}

#[tokio::test]
async fn a_failed_answer_that_trying_again_cannot_fix_does_not_ring_again() {
    for status in [401, 403, 404] {
        let mut rig = ringing(DM, "bob").await;
        answering_that_fails_with(&mut rig, refusal(status, "NO"), |_| {}).await;
        assert_eq!(rig.core.incoming_call(), None, "{status}");
    }
}

#[tokio::test]
async fn another_dms_answer_finishing_does_not_take_this_dms_answer() {
    let mut rig = ringing(DM, "bob").await;
    // A's join waits at its token; B rings and is accepted while it does.
    let hold_a = rig.backend.w4.hold("dm_token");
    let core = rig.core.clone();
    let join_a = tokio::spawn(async move { core.accept_incoming_call().await });
    tokio::task::yield_now().await;
    rig.backend.w4.answer("dm_users", json!([presence("cat")]));
    rig.core.ingest(started(OTHER_DM, "cat"));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call().unwrap().dm_group_id, OTHER_DM);
    let hold_b = rig.backend.w4.hold("dm_token");
    let core = rig.core.clone();
    let join_b = tokio::spawn(async move { core.accept_incoming_call().await });
    tokio::task::yield_now().await;
    // A finishes (replaced by B's join), then B fails.
    hold_a.send(()).unwrap();
    let _ = join_a.await.unwrap();
    *rig.media.connect_fails.lock().unwrap() = true;
    hold_b.send(()).unwrap();
    join_b.await.unwrap().unwrap_err();
    rig.settle().await;
    assert_eq!(
        rig.core.incoming_call().map(|call| call.dm_group_id),
        Some(OTHER_DM.to_string()),
        "B rings again"
    );
}

#[tokio::test]
async fn a_failed_answer_does_not_ring_when_a_cancel_push_came_meanwhile() {
    let mut rig = ringing(DM, "bob").await;
    answering_that_fails(&mut rig, |rig| {
        rig.core.push_call_cancelled(DM.into(), None);
    })
    .await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn a_failed_answer_does_not_ring_when_the_ring_ran_out_meanwhile() {
    let mut rig = ringing(DM, "bob").await;
    answering_that_fails(&mut rig, |rig| rig.clock.advance(RING_MS)).await;
    assert_eq!(rig.core.incoming_call(), None, "no ring stays forever");
}

#[tokio::test]
async fn a_failed_answer_leaves_another_call_that_rings_now_alone() {
    let mut rig = ringing(DM, "bob").await;
    rig.backend.w4.answer("dm_users", json!([presence("cat")]));
    answering_that_fails(&mut rig, |rig| rig.core.ingest(started(OTHER_DM, "cat"))).await;
    let ringing = rig.core.incoming_call().expect("the newer call rings");
    assert_eq!(ringing.dm_group_id, OTHER_DM);
}

#[tokio::test]
async fn an_answer_the_user_left_does_not_ring_again() {
    let mut rig = ringing(DM, "bob").await;
    let hold = rig.backend.w4.hold("dm_token");
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.accept_incoming_call().await });
    tokio::task::yield_now().await;
    rig.core.leave_voice().await.unwrap();
    hold.send(()).unwrap();
    join.await.unwrap().unwrap_err();
    rig.settle().await;
    assert_eq!(
        rig.core.incoming_call(),
        None,
        "no failed join, nothing to undo"
    );
}

#[tokio::test]
async fn signing_out_during_an_answer_leaves_no_ring_behind() {
    let mut rig = ringing(DM, "bob").await;
    let hold = rig.backend.w4.hold("dm_token");
    rig.backend
        .w4
        .fail_next("dm_token", refusal(503, "UNAVAILABLE"));
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.accept_incoming_call().await });
    tokio::task::yield_now().await;
    rig.core.sign_out().await.unwrap();
    hold.send(()).unwrap();
    join.await.unwrap().unwrap_err();
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn an_answer_on_another_device_stops_the_ring() {
    let mut rig = ringing(DM, "bob").await;
    rig.core.ingest(dm_joined(DM, ME));
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert_eq!(cues(&events), vec![SoundCue::IncomingRingStop]);
}

#[tokio::test]
async fn the_caller_giving_up_stops_the_ring() {
    let mut rig = ringing(DM, "bob").await;
    assert_eq!(rig.backend.w4.count("dm_presence"), 1, "read to know");
    rig.core.ingest(dm_left(DM, "bob"));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn a_group_call_keeps_ringing_while_others_are_in_it() {
    let mut rig = signed_in().await;
    rig.backend
        .w4
        .answer("dm_users", json!([presence("bob"), presence("cat")]));
    rig.core.ingest(started(DM, "bob"));
    rig.settle().await;
    rig.core.ingest(dm_left(DM, "bob"));
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some());
}

#[tokio::test]
async fn signing_out_stops_the_ring() {
    let mut rig = ringing(DM, "bob").await;
    rig.core.sign_out().await.unwrap();
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert!(cues(&events).contains(&SoundCue::IncomingRingStop));
}

// --- A ring that came by Web Push ---

fn pushed_at(dm: &str, by: &str, started_at_ms: u64, expires_at_ms: u64) -> PushedCallRing {
    PushedCallRing {
        dm_group_id: dm.into(),
        caller_id: by.into(),
        caller_name: format!("{by} pushed"),
        is_group: false,
        started_at_ms,
        expires_at_ms,
        decline_token: Some("token".into()),
    }
}

fn pushed(rig: &Rig, dm: &str, by: &str, ring_ms: u64) -> PushedCallRing {
    let now = rig.clock.0.load(std::sync::atomic::Ordering::SeqCst);
    pushed_at(dm, by, now, now + ring_ms)
}

#[tokio::test]
async fn a_pushed_ring_rings_like_the_sockets_until_its_expiry() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core
        .push_incoming_call(pushed(&rig, DM, "bob", RING_MS));
    let events = rig.settle().await;
    let call = rig.core.incoming_call().expect("ringing");
    assert_eq!(call.dm_group_id, DM);
    assert_eq!(call.caller.id, "bob");
    assert_eq!(call.group_name, "bob pushed");
    assert_eq!(call.expires_at_ms, call.started_at_ms + RING_MS);
    assert_eq!(cues(&events), vec![SoundCue::IncomingRingStart]);
    assert_eq!(rig.backend.w4.count("dm_presence"), 1, "read to know");
    rig.clock.advance(RING_MS);
    rig.core.expire_incoming_call();
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn a_pushed_ring_never_rings_longer_than_ring_ms_from_now() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core
        .push_incoming_call(pushed(&rig, DM, "bob", 10 * RING_MS));
    rig.settle().await;
    let call = rig.core.incoming_call().expect("ringing");
    assert_eq!(call.expires_at_ms, call.started_at_ms + RING_MS);
}

#[tokio::test]
async fn a_stale_pushed_ring_is_dropped() {
    let mut rig = signed_in().await;
    let ring = pushed(&rig, DM, "bob", RING_MS);
    rig.clock.advance(RING_MS);
    rig.core.push_incoming_call(ring);
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn the_socket_ring_and_the_push_for_it_ring_once() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = rig.clock.0.load(std::sync::atomic::Ordering::SeqCst);
    rig.core.ingest(started_at(DM, "bob", start));
    rig.settle().await;
    let before = rig.core.incoming_call().unwrap();
    rig.clock.advance(1_000);
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, start + RING_MS));
    let events = rig.settle().await;
    assert_eq!(
        rig.core.incoming_call(),
        Some(before),
        "the socket's ring stands"
    );
    assert!(cues(&events).is_empty());
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, CoreEvent::Notify { .. }))
    );
}

#[tokio::test]
async fn a_pushed_ring_for_our_own_call_or_from_us_does_not_ring() {
    let mut rig = in_dm_call(&[ME]).await;
    rig.core
        .push_incoming_call(pushed(&rig, DM, "bob", RING_MS));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None, "our call");

    let mut rig = signed_in().await;
    rig.core.push_incoming_call(pushed(&rig, DM, ME, RING_MS));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None, "our own ring");
}

#[tokio::test]
async fn a_newer_pushed_ring_replaces_another_dms_ring() {
    let mut rig = ringing(DM, "bob").await;
    rig.backend.w4.answer("dm_users", json!([presence("cat")]));
    rig.core
        .push_incoming_call(pushed(&rig, OTHER_DM, "cat", RING_MS));
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call().unwrap().dm_group_id, OTHER_DM);
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::WithdrawNotifications { tag, .. } if tag == &format!("dm-call-{DM}")
    )));
}

#[tokio::test]
async fn a_cancel_push_stops_only_its_own_dms_ring() {
    let mut rig = ringing(DM, "bob").await;
    rig.core.push_call_cancelled(OTHER_DM.into(), None);
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some(), "another DM's cancel");
    rig.core.push_call_cancelled(DM.into(), None);
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert_eq!(cues(&events), vec![SoundCue::IncomingRingStop]);
}

#[tokio::test]
async fn a_late_ring_push_after_a_decline_does_not_ring_again() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core
        .push_incoming_call(pushed(&rig, DM, "bob", RING_MS));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    rig.core
        .push_incoming_call(pushed(&rig, DM, "bob", RING_MS));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None, "the same call, pushed late");
    // Another DM still rings.
    rig.core
        .push_incoming_call(pushed(&rig, OTHER_DM, "cat", RING_MS));
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some());
}

#[tokio::test]
async fn a_new_call_in_the_same_dm_after_a_decline_rings() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core
        .push_incoming_call(pushed(&rig, DM, "bob", RING_MS));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    // Seconds later bob calls again: a later call, so its push rings.
    rig.clock.advance(5_000);
    rig.core
        .push_incoming_call(pushed(&rig, DM, "bob", RING_MS));
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some());
}

#[tokio::test]
async fn a_late_socket_copy_of_a_declined_pushed_call_does_not_ring_again() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = 1_000_000;
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, start + RING_MS));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    rig.clock.advance(1_000);
    rig.core.ingest(started_at(DM, "bob", start));
    let events = rig.settle().await;
    assert_eq!(
        rig.core.incoming_call(),
        None,
        "the same call, on the socket late"
    );
    assert!(cues(&events).is_empty());
}

#[tokio::test]
async fn a_late_socket_copy_of_an_answered_pushed_call_does_not_ring_again() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = 1_000_000;
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, start + RING_MS));
    rig.settle().await;
    rig.core.accept_incoming_call().await.unwrap();
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    rig.clock.advance(1_000);
    rig.core.ingest(started_at(DM, "bob", start));
    let events = rig.settle().await;
    assert_eq!(
        rig.core.incoming_call(),
        None,
        "the same call, late after answering"
    );
    assert!(cues(&events).is_empty());
}

#[tokio::test]
async fn a_late_push_copy_of_a_declined_socket_call_does_not_ring_again() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = 1_000_000;
    rig.core.ingest(started_at(DM, "bob", start));
    rig.settle().await;
    let stopped_expires = rig.core.incoming_call().unwrap().expires_at_ms;
    rig.core.decline_incoming_call();
    rig.settle().await;
    // Later than the stopped ring's expiry: only the matching start keeps it quiet.
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, stopped_expires + 5_000));
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None, "the same call, pushed late");
    assert!(cues(&events).is_empty());
}

#[tokio::test]
async fn the_push_ring_and_the_later_socket_copy_ring_once() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = 1_000_000;
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, start + RING_MS));
    let first = rig.settle().await;
    assert_eq!(
        first
            .iter()
            .filter(|event| matches!(event, CoreEvent::Notify { .. }))
            .count(),
        1
    );
    let before = rig.core.incoming_call().unwrap();
    rig.clock.advance(1_000);
    rig.core.ingest(started_at(DM, "bob", start));
    let events = rig.settle().await;
    assert_eq!(
        rig.core.incoming_call(),
        Some(before),
        "the push ring and its expiry stand"
    );
    assert!(cues(&events).is_empty());
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, CoreEvent::Notify { .. })),
        "no second notification"
    );
}

#[tokio::test]
async fn a_new_socket_call_in_the_dm_after_a_decline_rings_with_another_start() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started_at(DM, "bob", 1_000_000));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    rig.clock.advance(5_000);
    rig.core.ingest(started_at(DM, "bob", 1_005_000));
    let events = rig.settle().await;
    assert!(
        rig.core.incoming_call().is_some(),
        "a new call, seconds later"
    );
    assert_eq!(cues(&events), vec![SoundCue::IncomingRingStart]);
}

#[tokio::test]
async fn a_new_pushed_call_rings_though_the_servers_clock_is_behind_ours() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let now = rig.clock.0.load(std::sync::atomic::Ordering::SeqCst);
    // The server is 20 s behind: the new call's expiry is before the stopped ring's, by our clock.
    let start = now - 20_000;
    rig.core.ingest(started_at(DM, "bob", start));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    rig.clock.advance(5_000);
    let again = start + 5_000;
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", again, again + RING_MS));
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some(), "another call");
}

#[tokio::test]
async fn a_late_copy_of_the_call_before_the_stopped_one_does_not_ring() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let now = rig.clock.0.load(std::sync::atomic::Ordering::SeqCst);
    rig.core.ingest(started_at(DM, "bob", now));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", now - 5_000, now + RING_MS));
    rig.core.ingest(started_at(DM, "bob", now - 5_000));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

/// Rings by push for a call started at `start`, having declined the one 20 s before it.
async fn redialled(start: u64) -> Rig {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start - 20_000, start + 10_000));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    rig.clock.advance(20_000);
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, start + RING_MS));
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some(), "the new call rings");
    rig
}

#[tokio::test]
async fn a_late_end_of_the_call_before_does_not_silence_a_new_one() {
    let start = 1_020_000;
    // The server's messages don't say which call they are about.
    for late in [
        "dmVoiceCallEnded",
        "dmVoiceUserLeft",
        "dmVoiceUserJoined",
        "dmVoiceCallDeclined",
        "push cancel",
    ] {
        let mut rig = redialled(start).await;
        match late {
            "dmVoiceCallEnded" => rig.core.ingest(event(late, json!({ "dmGroupId": DM }))),
            "dmVoiceUserLeft" => rig.core.ingest(dm_left(DM, "bob")),
            "dmVoiceUserJoined" => rig.core.ingest(dm_joined(DM, "me")),
            "dmVoiceCallDeclined" => rig.core.ingest(event(
                late,
                json!({ "dmGroupId": DM, "userId": "me", "isGroup": false }),
            )),
            _ => {
                rig.core.push_call_cancelled(DM.into(), None);
            }
        }
        rig.settle().await;
        assert_eq!(rig.core.incoming_call(), None, "{late} stops what rings");
        rig.core.ingest(started_at(DM, "bob", start));
        rig.settle().await;
        assert!(
            rig.core.incoming_call().is_some(),
            "after a late {late}, the new call's own event rings"
        );
    }
}

#[tokio::test]
async fn a_late_socket_copy_of_the_call_before_leaves_the_new_ring_alone() {
    let start = 1_020_000;
    let mut rig = redialled(start).await;
    let ringing = rig.core.incoming_call();
    rig.core.ingest(started_at(DM, "carol", start - 20_000));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), ringing);
}

#[tokio::test]
async fn a_server_clock_that_stepped_back_silences_a_dm_for_a_minute_at_most() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started_at(DM, "bob", 1_000_000));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    rig.clock.advance(2 * RING_MS);
    rig.core.ingest(started_at(DM, "bob", 400_000));
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some());
}

#[tokio::test]
async fn a_stopped_ring_is_remembered_while_another_dm_rings_and_stops() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = 1_000_000;
    for dm in [DM, "dm-other"] {
        rig.core.ingest(started_at(dm, "bob", start));
        rig.settle().await;
        rig.core.decline_incoming_call();
        rig.settle().await;
    }
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, start + 2 * RING_MS));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn a_push_of_the_call_i_was_in_does_not_ring_after_i_left() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = 1_000_000;
    rig.core.join_dm_call(DM.into()).await.unwrap();
    rig.settle().await;
    rig.core.ingest(started_at(DM, "bob", start));
    rig.settle().await;
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, start + 2 * RING_MS));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
}

#[tokio::test]
async fn a_pushed_new_call_takes_over_the_ring_of_the_call_before() {
    // Suspended, so no socket: the first call's end would otherwise silence the second.
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = 1_000_000;
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, start + RING_MS));
    rig.settle().await;
    rig.clock.advance(20_000);
    let again = start + 20_000;
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", again, again + RING_MS));
    rig.settle().await;
    let call = rig.core.incoming_call().unwrap();
    assert_eq!(call.started_at_ms, again);
    assert_eq!(call.expires_at_ms, again + RING_MS);
}

#[tokio::test]
async fn an_older_calls_copy_during_a_call_does_not_forget_the_newer_one() {
    let start = 1_020_000;
    let mut rig = redialled(start).await;
    rig.core.accept_incoming_call().await.unwrap();
    rig.settle().await;
    rig.core.ingest(started_at(DM, "bob", start - 20_000));
    rig.settle().await;
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    rig.core.ingest(started_at(DM, "bob", start));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None, "answered and left already");
}

#[tokio::test]
async fn the_view_carries_the_servers_start_in_both_copies() {
    // Android hands a tapped ring back to core with it (`Ring.toPushed`).
    let start = 7_654_321;
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started_at(DM, "bob", start));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call().unwrap().started_at_ms, start);
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let now = rig.clock.0.load(std::sync::atomic::Ordering::SeqCst);
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, now + RING_MS));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call().unwrap().started_at_ms, start);
}

#[tokio::test]
async fn a_socket_event_without_a_start_after_a_decline_rings_as_before() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started_at(DM, "bob", 1_000_000));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    rig.clock.advance(1_000);
    rig.core.ingest(started(DM, "bob"));
    rig.settle().await;
    assert!(
        rig.core.incoming_call().is_some(),
        "an event without a start still rings"
    );
}

#[tokio::test]
async fn signing_out_forgets_the_stopped_call() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = 1_000_000;
    rig.core.ingest(started_at(DM, "bob", start));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    rig.core.sign_out().await.unwrap();
    rig.settle().await;
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.settle().await;
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.core.ingest(started_at(DM, "bob", start));
    rig.settle().await;
    assert!(
        rig.core.incoming_call().is_some(),
        "a new session remembers nothing"
    );
}

#[tokio::test]
async fn stop_ring_for_stops_the_ring_without_telling_the_server() {
    let mut rig = ringing(DM, "bob").await;
    let before = rig.backend.w4.calls();
    rig.core.stop_ring_for(OTHER_DM.into());
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some(), "another DM's");
    rig.core.stop_ring_for(DM.into());
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert_eq!(cues(&events), vec![SoundCue::IncomingRingStop]);
    assert_eq!(rig.backend.w4.calls(), before, "no decline went out");
}

#[tokio::test]
async fn declining_a_pushed_ring_tells_the_server() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core
        .push_incoming_call(pushed(&rig, DM, "bob", RING_MS));
    rig.settle().await;
    rig.core.decline_incoming_call();
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    assert_eq!(
        rig.backend.w4.calls().pop().as_deref(),
        Some("dm_decline dm-1")
    );
}

#[tokio::test]
async fn a_group_is_named_as_the_dm_list_names_it() {
    let mut rig = signed_in().await;
    rig.backend.w2.answer(
        "dms",
        json!([{
            "id": DM, "name": "Team", "isGroup": true, "createdAt": "2026-09-20T10:00:00.000Z",
            "members": [], "lastMessage": null,
        }]),
    );
    rig.core.dm_list();
    rig.settle().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started(DM, "bob"));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call().unwrap().group_name, "Team");
}

// --- DM calls ---

#[tokio::test]
async fn a_dm_call_uses_dm_presence_and_never_channel_presence() {
    let mut rig = in_dm_call(&["bob"]).await;
    let voice = rig.core.voice();
    assert_eq!(voice.status, VoiceStatus::Connected);
    assert_eq!(
        voice
            .participants
            .iter()
            .map(|p| p.identity.as_str())
            .collect::<Vec<_>>(),
        vec!["bob"]
    );
    rig.core.refresh_voice_presence().await;
    assert_eq!(rig.backend.w4.count("dm_refresh"), 2);
    let token = rig.core.voice_token().await.unwrap();
    assert!(token.starts_with("dm-token-"));
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    assert!(voice_calls(&rig).is_empty(), "{:?}", voice_calls(&rig));
    assert_eq!(rig.core.voice().room, None);
}

#[tokio::test]
async fn a_dm_presence_update_replaces_that_entry_and_adds_nobody() {
    let mut rig = in_dm_call(&["bob"]).await;
    let update = |id: &str| {
        let mut user = presence(id);
        user["displayName"] = json!("Renamed");
        user["recordsVoices"] = json!(true);
        event(
            "dmVoiceUserUpdated",
            json!({ "dmGroupId": DM, "userId": id, "user": user }),
        )
    };
    rig.core.ingest(update("bob"));
    rig.settle().await;
    let participants = rig.core.voice().participants;
    assert_eq!(participants.len(), 1, "{participants:?}");
    assert_eq!(
        participants[0].user.display_name.as_deref(),
        Some("Renamed")
    );
    // Somebody not listed: the server's list is read again, and doesn't have them.
    rig.core.ingest(update("carol"));
    rig.settle().await;
    let participants = rig.core.voice().participants;
    assert_eq!(participants.len(), 1, "{participants:?}");
    assert_eq!(participants[0].identity, "bob");
    assert_eq!(
        participants[0].user.display_name.as_deref(),
        Some("bob name"),
        "as the list just read says"
    );
}

#[tokio::test]
async fn deafening_in_a_dm_call_tells_the_dm_presence_route() {
    // `POST /dm-groups/{id}/voice-presence/deafen`: the DM call's own route, never the channel's.
    let mut rig = in_dm_call(&["bob"]).await;
    rig.core.set_deafened(true).await.unwrap();
    rig.settle().await;
    assert!(rig.core.voice().deafened);
    assert_eq!(
        rig.backend.w4.calls().last().map(String::as_str),
        Some("dm_deafen dm-1 true")
    );
    assert!(
        voice_calls(&rig).is_empty(),
        "no channel presence call: {:?}",
        voice_calls(&rig)
    );

    rig.core.set_deafened(false).await.unwrap();
    rig.settle().await;
    assert!(!rig.core.voice().deafened);
    assert_eq!(
        rig.backend.w4.calls().last().map(String::as_str),
        Some("dm_deafen dm-1 false")
    );
}

#[tokio::test]
async fn a_blocked_dm_fails_the_join_with_the_servers_message() {
    let mut rig = signed_in().await;
    rig.backend
        .w4
        .fail_next("dm_token", refusal(403, "FORBIDDEN"));
    let error = rig.core.join_dm_call(DM.into()).await.unwrap_err();
    assert!(matches!(error, CoreError::Server { status: 403, .. }));
    rig.settle().await;
    assert_eq!(rig.core.voice(), VoiceView::default());
    let failure = rig.core.voice_diagnostics().last_failure.unwrap();
    assert_eq!(failure.class, JoinFailureClass::Permission);
}

#[tokio::test]
async fn a_media_failure_is_classed_as_media_unreachable() {
    let mut rig = signed_in().await;
    *rig.media.connect_fails.lock().unwrap() = true;
    rig.core.join_voice(VOICE.into()).await.unwrap_err();
    rig.settle().await;
    let failure = rig.core.voice_diagnostics().last_failure.unwrap();
    assert_eq!(failure.class, JoinFailureClass::MediaUnreachable);
}

// --- Server mute and moderator actions ---

#[tokio::test]
async fn a_server_mute_on_me_shows_and_holds_the_mic() {
    let mut rig = in_channel_call(&[ME]).await;
    let mut me = presence(ME);
    me["isServerMuted"] = json!(true);
    rig.core.ingest(event(
        "voiceChannelUserUpdated",
        json!({ "channelId": VOICE, "userId": ME, "user": me }),
    ));
    rig.settle().await;
    assert!(rig.core.voice().server_muted);
    assert!(rig.core.voice().participants[0].server_muted);
    assert!(rig.core.set_muted(false).await.is_err());
    rig.core.set_muted(true).await.unwrap();
}

/// An update about somebody not in the list reads the list again and adds nobody by itself.
#[tokio::test]
async fn an_update_about_somebody_not_listed_reads_the_list_again() {
    let mut rig = in_channel_call(&[ME]).await;
    let update = || {
        event(
            "voiceChannelUserUpdated",
            json!({ "channelId": VOICE, "userId": "bob", "user": presence("bob") }),
        )
    };
    let listed = |rig: &Rig| {
        rig.core
            .voice_can_moderate(VOICE.into(), "bob".into())
            .is_some()
    };
    // They have left meanwhile: the server's list doesn't have them.
    rig.core.ingest(update());
    rig.settle().await;
    assert!(!listed(&rig));
    // They are there: the read finds them, with what only the read says.
    let mut bob = presence("bob");
    bob["canModerate"] = json!(true);
    *rig.backend.voice_users.lock().unwrap() = vec![presence(ME), bob];
    rig.core.ingest(update());
    rig.settle().await;
    assert!(listed(&rig));
}

/// #1274: voice presence says, person by person, whether I may moderate them. An answer without
/// it, or someone only the engine knows, is unknown, which counts as allowed.
#[tokio::test]
async fn presence_says_whom_i_may_moderate() {
    let rig = in_channel_call(&[ME]).await;
    let mut boss = presence("boss");
    boss["canModerate"] = json!(false);
    let mut bob = presence("bob");
    bob["canModerate"] = json!(true);
    *rig.backend.voice_users.lock().unwrap() = vec![presence(ME), boss, bob, presence("old")];
    let mut rig = rig;
    rig.core.reread_voice_presence(VOICE.into());
    rig.settle().await;

    let flag = |rig: &Rig, id: &str| {
        let voice = rig.core.voice();
        let person = voice.participants.iter().find(|p| p.identity == id);
        let person = person.expect("in the call");
        (person.can_moderate, person.may_moderate())
    };
    assert_eq!(flag(&rig, "boss"), (Some(false), false));
    assert_eq!(flag(&rig, "bob"), (Some(true), true));
    assert_eq!(flag(&rig, "old"), (None, true));
    // The same answer for a room menu, which has no participant to read it from.
    assert_eq!(
        rig.core.voice_can_moderate(VOICE.into(), "boss".into()),
        Some(false)
    );
    assert_eq!(
        rig.core.voice_can_moderate(VOICE.into(), "nobody".into()),
        None
    );

    // An update over the socket carries no flag: the one from the read stays.
    let mut muted = presence("boss");
    muted["isServerMuted"] = json!(true);
    rig.core.ingest(event(
        "voiceChannelUserUpdated",
        json!({ "channelId": VOICE, "userId": "boss", "user": muted }),
    ));
    rig.settle().await;
    assert_eq!(flag(&rig, "boss"), (Some(false), false));
}

/// #1274: a role or rank change during the call reads presence again, so the flag follows it.
#[tokio::test]
async fn a_role_change_reads_whom_i_may_moderate_again() {
    let mut bob = presence("bob");
    bob["canModerate"] = json!(true);
    let mut rig = in_channel_call(&[ME]).await;
    *rig.backend.voice_users.lock().unwrap() = vec![presence(ME), bob.clone()];
    rig.core.reread_voice_presence(VOICE.into());
    rig.settle().await;
    for (name, allowed) in [
        ("roleAssigned", false),
        ("roleUnassigned", true),
        ("roleUpdated", false),
        ("roleDeleted", true),
    ] {
        bob["canModerate"] = json!(allowed);
        *rig.backend.voice_users.lock().unwrap() = vec![presence(ME), bob.clone()];
        let payload = match name {
            "roleUpdated" | "roleDeleted" => json!({ "communityId": COMMUNITY, "roleId": "r1" }),
            _ => json!({ "communityId": COMMUNITY, "userId": "bob", "roleId": "r1" }),
        };
        rig.core.ingest(event(name, payload));
        rig.settle().await;
        assert_eq!(
            rig.core.voice_can_moderate(VOICE.into(), "bob".into()),
            Some(allowed),
            "after {name}"
        );
    }
}

/// A channel's overrides carry MUTE_PARTICIPANT too: a change reads that room again, no other.
#[tokio::test]
async fn a_channel_permission_change_reads_that_rooms_presence_again() {
    let mut rig = in_channel_call(&[ME, "bob"]).await;
    let reads = |rig: &Rig| rig.backend.presence_requests.load(Ordering::SeqCst);
    let before = reads(&rig);
    let changed = |channel: &str| {
        event(
            "channelPermissionsUpdated",
            json!({ "channelId": channel, "communityId": COMMUNITY }),
        )
    };
    rig.core.ingest(changed("another-channel"));
    rig.settle().await;
    assert_eq!(reads(&rig), before, "another channel's overrides");

    let mut bob = presence("bob");
    bob["canModerate"] = json!(false);
    *rig.backend.voice_users.lock().unwrap() = vec![presence(ME), bob];
    rig.core.ingest(changed(VOICE));
    rig.settle().await;
    assert_eq!(reads(&rig), before + 1);
    assert_eq!(
        rig.core.voice_can_moderate(VOICE.into(), "bob".into()),
        Some(false)
    );
}

/// One role event must not fetch every room ever opened at once (the server limits requests):
/// only its community's rooms, the call I'm in now and the others when next read.
#[tokio::test]
async fn a_role_event_reads_only_its_communitys_rooms() {
    const OTHER_ROOM: &str = "00000000-0000-4000-8000-000000000002";
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(voice_channel(OTHER_ROOM));
    rig.core.ingest(event(
        "channelCreated",
        json!({ "communityId": COMMUNITY, "channel": voice_channel(OTHER_ROOM) }),
    ));
    rig.settle().await;
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    assert_eq!(rig.core.channels(COMMUNITY.into()).len(), 2);
    rig.settle().await;
    let reads = |rig: &Rig| rig.backend.presence_requests.load(Ordering::SeqCst);
    let updated = |community: &str| {
        event(
            "roleUpdated",
            json!({ "communityId": community, "roleId": "r1", "roleName": "r" }),
        )
    };

    let before = reads(&rig);
    rig.core.ingest(updated("elsewhere"));
    rig.settle().await;
    assert_eq!(reads(&rig), before, "another community's role");
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    assert_eq!(reads(&rig), before, "nothing went stale either");

    rig.core.ingest(updated(COMMUNITY));
    rig.settle().await;
    assert_eq!(reads(&rig), before + 1, "the call I'm in, at once");
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    assert_eq!(reads(&rig), before + 2, "the other room when next read");
}

#[tokio::test]
async fn a_moderator_mutes_someone_in_the_call() {
    let rig = in_channel_call(&[ME, "bob"]).await;
    rig.core.server_mute("bob".into(), true).await.unwrap();
    assert!(
        rig.backend
            .w4
            .calls()
            .contains(&format!("mute {VOICE} bob true"))
    );
    rig.backend.w4.fail_next("mute", refusal(403, "FORBIDDEN"));
    let error = rig.core.server_mute("bob".into(), false).await.unwrap_err();
    // The server's reason ("You can only server mute someone you outrank") is passed on.
    assert!(
        matches!(&error, CoreError::Refused { code, message } if code == "FORBIDDEN" && message == "refused: FORBIDDEN"),
        "{error:?}"
    );
    rig.backend
        .w4
        .fail_next("mute", refusal(500, "INTERNAL_SERVER_ERROR"));
    let error = rig.core.server_mute("bob".into(), false).await.unwrap_err();
    assert!(
        matches!(error, CoreError::Server { status: 500, .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_moderator_removes_someone_from_the_call() {
    let rig = in_channel_call(&[ME, "bob"]).await;
    rig.core.remove_from_call("bob".into()).await.unwrap();
    assert!(
        rig.backend
            .w4
            .calls()
            .contains(&format!("remove {VOICE} bob"))
    );
    rig.backend
        .w4
        .fail_next("remove", refusal(403, "FORBIDDEN"));
    let error = rig.core.remove_from_call("bob".into()).await.unwrap_err();
    assert!(
        matches!(&error, CoreError::Refused { message, .. } if message == "refused: FORBIDDEN"),
        "{error:?}"
    );
    rig.backend
        .w4
        .fail_next("remove", refusal(500, "INTERNAL_SERVER_ERROR"));
    let error = rig.core.remove_from_call("bob".into()).await.unwrap_err();
    assert!(
        matches!(error, CoreError::Server { status: 500, .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn remove_from_call_needs_a_channel_call() {
    let rig = in_dm_call(&[ME]).await;
    assert!(rig.core.remove_from_call("bob".into()).await.is_err());
    assert!(
        !rig.backend
            .w4
            .calls()
            .iter()
            .any(|call| call.starts_with("remove"))
    );
}

#[tokio::test]
async fn server_mute_needs_a_channel_call() {
    let rig = in_dm_call(&[ME]).await;
    assert!(rig.core.server_mute("bob".into(), true).await.is_err());
}

#[tokio::test]
async fn what_a_moderator_may_do_comes_from_their_roles() {
    let mut rig = signed_in().await;
    assert_eq!(
        rig.core.voice_moderation_caps(VOICE.into()),
        VoiceModerationCaps::default()
    );
    *rig.backend.actions.role_actions.lock().unwrap() = vec!["MUTE_PARTICIPANT"];
    rig.core.voice_moderation_caps(VOICE.into());
    rig.settle().await;
    assert_eq!(
        rig.core.voice_moderation_caps(VOICE.into()),
        VoiceModerationCaps {
            can_server_mute: true,
            can_kick: false,
        }
    );
}

#[tokio::test]
async fn kicking_sends_the_reason() {
    let rig = signed_in().await;
    rig.core
        .kick_member(COMMUNITY.into(), "bob".into(), Some("spam".into()))
        .await
        .unwrap();
    assert!(
        rig.backend
            .w4
            .calls()
            .contains(&format!("kick {COMMUNITY} bob spam"))
    );
}

#[tokio::test]
async fn participant_volume_goes_to_the_engine_capped() {
    let rig = signed_in().await;
    rig.core.set_participant_volume("bob".into(), 350);
    assert!(media_calls(&rig).contains(&"volume bob 200".to_owned()));
}

#[tokio::test]
async fn screen_share_volume_goes_to_the_engine_capped() {
    let rig = signed_in().await;
    rig.core.set_screen_share_volume("bob".into(), 350);
    assert!(media_calls(&rig).contains(&"share-volume bob 200".to_owned()));
}

// --- Soundboard ---

#[tokio::test]
async fn the_soundboard_lists_and_plays_into_the_call_fetching_each_file_once() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend
        .w4
        .answer("sounds", json!([sound_json("s1", "f1")]));
    rig.backend
        .files
        .lock()
        .unwrap()
        .insert("f1".into(), vec![1, 2, 3]);
    assert_eq!(
        rig.core.soundboard(COMMUNITY.into()).state,
        LoadState::Loading
    );
    rig.settle().await;
    let board = rig.core.soundboard(COMMUNITY.into());
    assert_eq!(board.state, LoadState::Ready);
    assert_eq!(board.sounds[0].name, "s1 name");
    rig.core.play_sound("s1".into()).await.unwrap();
    rig.core.play_sound("s1".into()).await.unwrap();
    assert_eq!(rig.backend.w4.count("file"), 1);
    let plays: Vec<_> = media_calls(&rig)
        .into_iter()
        .filter(|call| call.starts_with("soundboard s1"))
        .collect();
    assert_eq!(plays, vec!["soundboard s1 3", "soundboard s1 3"]);
    rig.core.stop_sound();
    assert!(media_calls(&rig).contains(&"soundboard stop".to_owned()));
}

/// The engine's report of the sound it plays reaches the call's view and the soundboard's
/// `playing`, for this community's sounds only.
#[tokio::test]
async fn the_engines_playing_sound_shows_in_the_voice_view_and_the_soundboard() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend
        .w4
        .answer("sounds", json!([sound_json("s1", "f1")]));
    rig.core.soundboard(COMMUNITY.into());
    rig.settle().await;
    let playing = |sound: Option<&str>| VoiceView {
        status: VoiceStatus::Connected,
        local: LocalMediaView {
            soundboard: sound.map(Into::into),
            may_speak: true,
            ..LocalMediaView::default()
        },
        ..VoiceView::default()
    };
    rig.core.ingest_media(1, playing(Some("s1")));
    assert_eq!(rig.core.voice().local.soundboard.as_deref(), Some("s1"));
    assert_eq!(
        rig.core.soundboard(COMMUNITY.into()).playing.as_deref(),
        Some("s1")
    );
    // Not one of this community's sounds: the board doesn't claim it.
    rig.core.ingest_media(1, playing(Some("elsewhere")));
    assert_eq!(rig.core.soundboard(COMMUNITY.into()).playing, None);
    rig.core.ingest_media(1, playing(None));
    assert_eq!(rig.core.voice().local.soundboard, None);
    assert_eq!(rig.core.soundboard(COMMUNITY.into()).playing, None);
}

#[tokio::test]
async fn the_soundboard_is_for_channel_calls() {
    let rig = signed_in().await;
    assert!(matches!(
        rig.core.play_sound("s1".into()).await,
        Err(CoreError::Unavailable { .. })
    ));
    let rig = in_dm_call(&[ME]).await;
    assert!(rig.core.play_sound("s1".into()).await.is_err());
}

#[tokio::test]
async fn an_engine_refusal_shows_on_the_soundboard() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend
        .w4
        .answer("sounds", json!([sound_json("s1", "f1")]));
    rig.backend
        .files
        .lock()
        .unwrap()
        .insert("f1".into(), vec![1]);
    rig.core.soundboard(COMMUNITY.into());
    rig.settle().await;
    *rig.media.soundboard_fails.lock().unwrap() = Some("track refused".into());
    assert!(rig.core.play_sound("s1".into()).await.is_err());
    let board = rig.core.soundboard(COMMUNITY.into());
    assert_eq!(board.playing, None);
    assert!(board.error.unwrap().message.contains("track refused"));
}

// --- Replay ---

fn sharing(tracks: Option<ShareTracks>, audio: bool) -> VoiceView {
    VoiceView {
        status: VoiceStatus::Connected,
        local: LocalMediaView {
            screen: LocalShare::On,
            screen_audio: if audio {
                LocalShare::On
            } else {
                LocalShare::Off
            },
            screen_tracks: tracks,
            may_share: true,
            may_speak: true,
            ..LocalMediaView::default()
        },
        ..VoiceView::default()
    }
}

fn tracks(video: &str, audio: Option<&str>) -> Option<ShareTracks> {
    Some(ShareTracks {
        video_sid: video.into(),
        audio_sid: audio.map(Into::into),
    })
}

/// The share running with its audio, its tracks not yet reported.
async fn sharing_in(rig: &mut Rig) {
    rig.core
        .start_screen_share(ScreenShareRequest::default())
        .await
        .unwrap();
    rig.core.ingest_media(1, sharing(None, true));
    rig.settle().await;
}

/// A share whose H.264 encoder failed is sent as VP8: there is nothing the buffer can copy, so
/// no buffer is started and the replay state says so, with the share's size to lower.
#[tokio::test]
async fn a_share_that_fell_back_to_vp8_reaches_the_replay_state() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.settle().await;
    sharing_in(&mut rig).await;
    let format = ShareVideoFormat {
        width: 5120,
        height: 1440,
        fps: 60,
    };
    let mut media = sharing(tracks("TR_v", Some("TR_a")), true);
    media.local.screen_codec = ShareVideoCodec::Vp8;
    media.local.screen_vp8_reason = Some(ShareVp8Reason::EncoderFailed);
    media.local.screen_video = Some(format);
    rig.core.ingest_media(1, media);
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_start"), 0, "nothing to record");
    assert_eq!(
        rig.core.voice().replay,
        ReplayState::Unsupported {
            format: Some(format)
        }
    );
    let voice = rig.core.voice();
    assert_eq!(voice.local.screen_codec, ShareVideoCodec::Vp8);
    assert_eq!(
        voice.local.screen_vp8_reason,
        Some(ShareVp8Reason::EncoderFailed)
    );
}

/// The engine can find the fallback after the buffer started (its 10 s outbound stats see VP8
/// under an H.264 publication): the buffer is stopped and the state says replay can't record it.
#[tokio::test]
async fn a_share_that_falls_back_while_recording_stops_the_buffer() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend.w4.answer(
        "replay_start",
        json!({ "sessionId": "sess", "egressId": "eg", "status": "active" }),
    );
    rig.backend.w4.answer(
        "replay_stop",
        json!({ "sessionId": "sess", "egressId": "eg", "status": "stopped" }),
    );
    sharing_in(&mut rig).await;
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", Some("TR_a")), true));
    rig.settle().await;
    assert_eq!(
        rig.core.voice().replay,
        ReplayState::Recording {
            session_id: "sess".into()
        }
    );
    let mut media = sharing(tracks("TR_v", Some("TR_a")), true);
    media.local.screen_codec = ShareVideoCodec::Vp8;
    media.local.screen_vp8_reason = Some(ShareVp8Reason::EncoderFailed);
    media.local.screen_video = Some(ShareVideoFormat {
        width: 5120,
        height: 1440,
        fps: 60,
    });
    rig.core.ingest_media(1, media);
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_stop"), 1);
    assert!(matches!(
        rig.core.voice().replay,
        ReplayState::Unsupported { .. }
    ));
}

#[tokio::test]
async fn the_replay_buffer_starts_with_a_published_share_and_stops_with_it() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend.w4.answer(
        "replay_start",
        json!({ "sessionId": "sess", "egressId": "eg", "status": "active" }),
    );
    rig.backend.w4.answer(
        "replay_stop",
        json!({ "sessionId": "sess", "egressId": "eg", "status": "stopped" }),
    );
    sharing_in(&mut rig).await;
    assert_eq!(rig.backend.w4.count("replay_start"), 0, "no tracks yet");
    // The video first: the audio track is still being published.
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", None), true));
    rig.settle().await;
    assert_eq!(
        rig.backend.w4.count("replay_start"),
        0,
        "waits for its audio"
    );
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", Some("TR_a")), true));
    rig.settle().await;
    assert!(
        rig.backend
            .w4
            .calls()
            .contains(&format!("replay_start {VOICE} TR_v TR_a {ME}"))
    );
    assert_eq!(
        rig.core.voice().replay,
        ReplayState::Recording {
            session_id: "sess".into()
        }
    );
    rig.core.stop_screen_share().await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_stop"), 1);
    assert_eq!(rig.core.voice().replay, ReplayState::Off);
}

#[tokio::test]
async fn a_refused_start_says_the_share_needs_h264() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend
        .w4
        .fail_next("replay_start", refusal(422, "REPLAY_UNSUPPORTED_CODEC"));
    sharing_in(&mut rig).await;
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", Some("TR_a")), true));
    rig.settle().await;
    assert_eq!(
        rig.core.voice().replay,
        ReplayState::Failed {
            message: semaphore_core::model::REPLAY_UNSUPPORTED_CODEC_MESSAGE.into()
        }
    );
}

#[tokio::test]
async fn a_share_without_audio_starts_the_buffer_with_the_video_alone() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend.w4.answer(
        "replay_start",
        json!({ "sessionId": "sess", "egressId": "eg", "status": "active" }),
    );
    rig.core
        .start_screen_share(ScreenShareRequest {
            audio: false,
            ..ScreenShareRequest::default()
        })
        .await
        .unwrap();
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", None), false));
    rig.settle().await;
    assert!(
        rig.backend
            .w4
            .calls()
            .contains(&format!("replay_start {VOICE} TR_v  {ME}"))
    );
}

#[tokio::test]
async fn a_failed_buffer_says_why_and_is_not_restarted_for_the_same_share() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend.w4.answer(
        "replay_start",
        json!({ "sessionId": "sess", "egressId": "eg", "status": "active" }),
    );
    sharing_in(&mut rig).await;
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", Some("TR_a")), true));
    rig.settle().await;
    rig.core.ingest(event(
        "replayBufferFailed",
        json!({ "sessionId": "sess", "egressId": "eg", "channelId": VOICE, "error": "egress died" }),
    ));
    rig.settle().await;
    assert_eq!(
        rig.core.voice().replay,
        ReplayState::Failed {
            message: "egress died".into()
        }
    );
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", Some("TR_a2")), true));
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_start"), 1);
}

#[tokio::test]
async fn a_dm_call_has_no_replay_buffer() {
    let mut rig = in_dm_call(&[ME]).await;
    sharing_in(&mut rig).await;
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", Some("TR_a")), true));
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_start"), 0);
    assert_eq!(rig.core.voice().replay, ReplayState::Off);
}

#[tokio::test]
async fn a_local_replay_follows_the_recording_and_never_asks_the_server() {
    let mut rig = in_dm_call(&[ME]).await;
    rig.core.set_local_replay(LocalReplayStatus::Off);
    sharing_in(&mut rig).await;
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", Some("TR_a")), true));
    rig.settle().await;
    assert_eq!(rig.core.voice().replay, ReplayState::Off, "not recording");

    let on = LocalReplayStatus::Recording { recording: 7 };
    rig.core.set_local_replay(on);
    let recording = ReplayState::Recording {
        session_id: "local-7".into(),
    };
    assert_eq!(rig.core.voice().replay, recording);
    // A full disk keeps what there is to capture, and says why when there is nothing.
    let full = |buffered| LocalReplayStatus::DiskFull {
        recording: 7,
        buffered,
    };
    rig.core.set_local_replay(full(true));
    assert_eq!(rig.core.voice().replay, recording);
    rig.core.set_local_replay(full(false));
    assert_eq!(
        rig.core.voice().replay,
        ReplayState::Failed {
            message: LOCAL_REPLAY_LOW_DISK.into()
        }
    );
    rig.core.set_local_replay(on);
    rig.core.stop_screen_share().await.unwrap();
    rig.settle().await;
    assert_eq!(rig.core.voice().replay, ReplayState::Off);
    assert_eq!(rig.backend.w4.count("replay_start"), 0);
    assert_eq!(rig.backend.w4.count("replay_stop"), 0);
    assert!(rig.core.local_replay_allowed(), "a DM has no roles");
}

/// Recording on this computer needs the right to capture in the call's community: a member known
/// to lack it may not. Until the roles have arrived, nobody is stopped.
#[tokio::test]
async fn a_local_replay_needs_the_right_to_capture() {
    let mut rig = in_channel_call(&[ME]).await;
    let roles = |actions: &[&str]| {
        common::w5b::user_roles_json(
            ME,
            COMMUNITY,
            &[common::w5b::role_json("member", 100, actions)],
        )
    };
    rig.backend
        .w5b
        .answer("my_roles comm", roles(&["READ_MEMBER"]));
    assert!(rig.core.local_replay_allowed(), "not known yet");
    rig.settle().await;
    assert!(!rig.core.local_replay_allowed());

    rig.backend
        .w5b
        .answer("my_roles comm", roles(&["CAPTURE_REPLAY"]));
    rig.core.ingest(event(
        "roleUpdated",
        json!({ "communityId": COMMUNITY, "roleId": "member", "roleName": "member" }),
    ));
    rig.settle().await;
    assert!(rig.core.local_replay_allowed());
}

#[tokio::test]
async fn segments_ready_reads_the_session_again() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer(
        "session_info",
        json!({ "hasActiveSession": true, "sessionId": "sess", "totalSegments": 3, "totalDurationSeconds": 30 }),
    );
    rig.core.replay_session();
    rig.settle().await;
    let session = rig.core.replay_session();
    assert!(session.active);
    assert_eq!(session.total_seconds, 30);
    rig.core.ingest(event(
        "egressSegmentsReady",
        json!({ "sessionId": "sess", "channelId": VOICE }),
    ));
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("session_info"), 2);
}

#[tokio::test]
async fn a_warming_buffer_is_read_again_until_it_has_seconds() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend.w4.answer(
        "replay_start",
        json!({ "sessionId": "sess", "egressId": "eg", "status": "active" }),
    );
    rig.backend.w4.answer(
        "session_info",
        json!({
            "hasActiveSession": true,
            "sessionId": "sess",
            "totalSegments": 0,
            "totalDurationSeconds": 0,
        }),
    );
    sharing_in(&mut rig).await;
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", Some("TR_a")), true));
    rig.settle().await;
    assert!(matches!(
        rig.core.voice().replay,
        ReplayState::Recording { .. }
    ));

    // The dialog reads the buffer: still warming up.
    rig.core.replay_session();
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("session_info"), 1);
    assert_eq!(rig.core.replay_session().total_seconds, 0);

    // The first look reads it again; the next is five seconds later.
    assert_eq!(rig.core.poll_warming_replay(), Some(5_000));
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("session_info"), 2);
    rig.clock.advance(4_999);
    assert_eq!(rig.core.poll_warming_replay(), Some(1));
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("session_info"), 2, "not yet");

    // The first chunks land: the next look sees seconds, and polling stops.
    rig.backend.w4.answer(
        "session_info",
        json!({
            "hasActiveSession": true,
            "sessionId": "sess",
            "totalSegments": 3,
            "totalDurationSeconds": 30,
        }),
    );
    rig.clock.advance(1);
    assert_eq!(rig.core.poll_warming_replay(), Some(5_000));
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("session_info"), 3);
    assert_eq!(rig.core.replay_session().total_seconds, 30);
    assert_eq!(rig.core.poll_warming_replay(), None);

    // Nothing more while it has a duration.
    rig.clock.advance(30_000);
    assert_eq!(rig.core.poll_warming_replay(), None);
    assert_eq!(rig.backend.w4.count("session_info"), 3);
}

#[tokio::test]
async fn a_capture_is_checked_then_posted() {
    let rig = signed_in().await;
    let bad = CaptureRequest {
        minutes: ReplayMinutes::Five,
        trim: Some(ReplayTrim::seconds(20, 20)),
        destination: ClipDestination::Library,
        snapshot_id: None,
        name: None,
    };
    assert!(rig.core.capture_replay(bad).await.is_err());
    assert_eq!(rig.backend.w4.count("capture"), 0);
    rig.backend.w4.answer(
        "capture",
        json!({
            "clipId": "c1", "fileId": "f", "durationSeconds": 40, "requestedDurationSeconds": 300,
            "sizeBytes": 10, "downloadUrl": "/api/file/f", "messageId": "m1",
        }),
    );
    let clip = rig
        .core
        .capture_replay(CaptureRequest {
            minutes: ReplayMinutes::Five,
            trim: Some(ReplayTrim::seconds(10, 50)),
            destination: ClipDestination::Channel {
                channel_id: VOICE.into(),
            },
            snapshot_id: None,
            name: None,
        })
        .await
        .unwrap();
    assert_eq!(clip.message_id.as_deref(), Some("m1"));
    let call = rig
        .backend
        .w4
        .calls()
        .into_iter()
        .find(|c| c.starts_with("capture"))
        .unwrap();
    let body: Value = serde_json::from_str(call.trim_start_matches("capture ")).unwrap();
    // A trim names its own part: the server ignores a preset beside it.
    assert_eq!(body.get("durationMinutes"), None);
    assert_eq!(body["destination"], json!("channel"));
    assert_eq!(body["targetChannelId"], json!(VOICE));
    assert_eq!(body["startSeconds"], json!(10));
    assert_eq!(body["endSeconds"], json!(50));
}

#[tokio::test]
async fn the_clip_library_updates_deletes_and_shares() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer(
        "clips",
        json!([clip_json("c1", false), clip_json("c2", false)]),
    );
    assert_eq!(rig.core.clips().state, LoadState::Loading);
    rig.settle().await;
    assert_eq!(rig.core.clips().clips.len(), 2);
    rig.backend.w4.answer("update_clip", clip_json("c1", true));
    rig.core.set_clip_public("c1".into(), true).await.unwrap();
    assert!(rig.core.clips().clips[0].is_public);
    let mut renamed = clip_json("c1", true);
    renamed["name"] = json!("Last corner");
    renamed["hasThumbnail"] = json!(true);
    rig.backend.w4.answer("update_clip", renamed);
    rig.core
        .rename_clip("c1".into(), "Last corner".into())
        .await
        .unwrap();
    let clip = rig.core.clips().clips.remove(0);
    assert_eq!(clip.name.as_deref(), Some("Last corner"));
    assert!(clip.has_thumbnail);
    assert!(
        rig.core
            .rename_clip("c1".into(), "x".repeat(101))
            .await
            .is_err()
    );
    rig.backend
        .w4
        .answer("delete_clip", json!({ "success": true }));
    rig.core.delete_clip("c2".into()).await.unwrap();
    assert_eq!(rig.core.clips().clips.len(), 1);
    assert!(
        rig.core
            .share_clip("c1".into(), ClipDestination::Library)
            .await
            .is_err()
    );
    rig.backend.w4.answer(
        "share_clip",
        json!({ "messageId": "m", "clipId": "c1", "destination": "dm" }),
    );
    rig.core
        .share_clip(
            "c1".into(),
            ClipDestination::Dm {
                dm_group_id: VOICE.into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(rig.backend.w4.count("share_clip"), 1);
}

#[tokio::test]
async fn a_failed_clip_change_says_why() {
    let mut rig = signed_in().await;
    rig.backend
        .w4
        .answer("clips", json!([clip_json("c1", false)]));
    rig.core.clips();
    rig.settle().await;
    rig.backend
        .w4
        .fail_next("delete_clip", refusal(500, "INTERNAL"));
    assert!(rig.core.delete_clip("c1".into()).await.is_err());
    let clips = rig.core.clips();
    assert_eq!(clips.clips.len(), 1);
    assert!(clips.error.is_some());
    assert!(clips.busy.is_empty());
}

#[tokio::test]
async fn someone_elses_public_clips() {
    let mut rig = signed_in().await;
    rig.backend
        .w4
        .answer("user_clips", json!([clip_json("c9", true)]));
    rig.core.user_clips("bob".into());
    rig.settle().await;
    assert_eq!(rig.core.user_clips("bob".into()).clips[0].id, "c9");
    assert_eq!(rig.backend.w4.calls(), vec!["user_clips bob"]);
}

// --- Diagnostics, keep-awake, sound cues ---

#[tokio::test]
async fn diagnostics_read_the_engine() {
    let mut rig = in_channel_call(&[ME]).await;
    *rig.media.diagnostics.lock().unwrap() = Some(semaphore_core::model::MediaDiagnostics {
        candidate_types: vec!["relay".into()],
        rtt_ms: Some(40),
        ..Default::default()
    });
    rig.core.refresh_voice_diagnostics().await;
    rig.settle().await;
    let view = rig.core.voice_diagnostics();
    assert_eq!(view.status, VoiceStatus::Connected);
    assert_eq!(view.server_host.as_deref(), Some("livekit"));
    assert_eq!(view.media.unwrap().rtt_ms, Some(40));
    assert!(!view.events.is_empty());
    // They were this call's: leaving drops them, so the next call never shows them as its own.
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    assert_eq!(rig.core.voice_diagnostics().media, None);
}

#[tokio::test]
async fn the_system_stays_awake_for_the_call_only() {
    let mut rig = signed_in().await;
    let awake = Arc::new(FakeKeepAwake::default());
    rig.core.set_keep_awake(awake.clone());
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    rig.core.set_muted(true).await.unwrap();
    rig.settle().await;
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    rig.core.join_dm_call(DM.into()).await.unwrap();
    rig.settle().await;
    rig.core.sign_out().await.unwrap();
    rig.settle().await;
    assert_eq!(*awake.0.lock().unwrap(), vec![true, false, true, false]);
}

#[tokio::test]
async fn sounds_for_joining_leaving_and_others_coming_and_going() {
    let mut rig = signed_in().await;
    *rig.backend.voice_users.lock().unwrap() = vec![presence(ME), presence("bob")];
    rig.core.join_voice(VOICE.into()).await.unwrap();
    let events = rig.settle().await;
    assert_eq!(
        cues(&events),
        vec![SoundCue::Connected],
        "bob was there first"
    );
    rig.core.ingest(event(
        "voiceChannelUserJoined",
        json!({ "channelId": VOICE, "user": presence("cat") }),
    ));
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::UserJoined]);
    rig.core.ingest(event(
        "voiceChannelUserLeft",
        json!({ "channelId": VOICE, "userId": "bob", "user": presence("bob") }),
    ));
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::UserLeft]);
    rig.core.leave_voice().await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::Disconnected]);
}

#[tokio::test]
async fn the_last_other_leaving_a_dm_call_ends_it_with_a_sound() {
    let mut rig = in_dm_call(&[ME, "bob"]).await;
    rig.core.ingest(dm_left(DM, "bob"));
    let events = rig.settle().await;
    assert_eq!(cues(&events), vec![SoundCue::CallEnded]);
    // Not left for them (no auto-leave when alone).
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
}

// --- Found by the wire tests ---

#[tokio::test]
async fn a_join_reads_the_rooms_presence_again_once_connected() {
    // A roster cached before the join predates us, and our own join event may not come.
    let mut rig = signed_in().await;
    let reads = |rig: &Rig| {
        rig.backend
            .presence_requests
            .load(std::sync::atomic::Ordering::SeqCst)
    };
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    // The read the join started was still out when it connected, so its answer may predate us
    // too: it is read again when it lands (#1062).
    assert_eq!(reads(&rig), 2, "the join's own read, then once connected");
    rig.core.leave_voice().await.unwrap();
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(reads(&rig), 3, "cached from before: read again, once");
    let mut rig = in_dm_call(&["bob"]).await;
    rig.core.leave_voice().await.unwrap();
    rig.core.join_dm_call(DM.into()).await.unwrap();
    rig.settle().await;
    // The first call's read and its read once connected, then the second call's once connected.
    assert_eq!(rig.backend.w4.count("dm_presence"), 3);
}

#[tokio::test]
async fn a_ring_takes_its_groups_name_once_the_dm_list_arrives() {
    let mut rig = signed_in().await;
    rig.backend.w2.answer(
        "dms",
        json!([{
            "id": DM, "name": "Team", "isGroup": true, "createdAt": "2026-09-20T10:00:00.000Z",
            "members": [], "lastMessage": null,
        }]),
    );
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started(DM, "bob"));
    assert_eq!(rig.core.incoming_call().unwrap().group_name, "bob name");
    rig.settle().await;
    assert_eq!(rig.core.incoming_call().unwrap().group_name, "Team");
}

// --- Review findings (2026-11-11) ---

/// Runs core's background work on its own task, for a test whose fake holds a call open.
fn drive(rig: &Rig) -> tokio::task::JoinHandle<()> {
    let core = rig.core.clone();
    tokio::spawn(async move { core.run_until_idle().await })
}

async fn yields() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

fn connects(rig: &Rig) -> Vec<String> {
    media_calls(rig)
        .into_iter()
        .filter(|call| call.starts_with("connect"))
        .collect()
}

fn presence_calls(rig: &Rig) -> Vec<String> {
    rig.backend
        .w4
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("presence "))
        .collect()
}

#[tokio::test]
async fn a_dm_join_replaced_while_waiting_for_its_token_never_connects() {
    let mut rig = signed_in().await;
    let hold = rig.backend.w4.hold("dm_token");
    let core = rig.core.clone();
    let dm = tokio::spawn(async move { core.join_dm_call(DM.into()).await });
    yields().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    hold.send(()).unwrap();
    assert!(dm.await.unwrap().is_err());
    rig.settle().await;
    assert_eq!(connects(&rig), vec!["connect ws://livekit token-2"]);
    assert_eq!(rig.backend.w4.count("dm_refresh"), 0, "nobody is rung");
    let voice = rig.core.voice();
    assert_eq!(voice.status, VoiceStatus::Connected);
    assert_eq!(voice.channel_id.as_deref(), Some(VOICE));
}

#[tokio::test]
async fn a_channel_join_replaced_after_it_announced_leaves_its_presence() {
    let mut rig = signed_in().await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.join_gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let first = tokio::spawn(async move { core.join_voice("chan-a".into()).await });
    yields().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    release.send(()).unwrap();
    assert!(first.await.unwrap().is_err());
    rig.settle().await;
    assert_eq!(
        presence_calls(&rig),
        vec![
            format!("presence join {VOICE}"),
            "presence join chan-a".to_owned(),
            "presence leave chan-a".to_owned(),
        ]
    );
    assert!(!media_calls(&rig).contains(&"disconnect".to_owned()));
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
}

#[tokio::test]
async fn a_channel_join_replaced_while_connecting_announces_nothing() {
    let mut rig = signed_in().await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.media.hold_connect.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let first = tokio::spawn(async move { core.join_voice("chan-a".into()).await });
    yields().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    release.send(()).unwrap();
    assert!(first.await.unwrap().is_err());
    rig.settle().await;
    assert_eq!(presence_calls(&rig), vec![format!("presence join {VOICE}")]);
    // The newer join connected after it: the engine is the newer call's.
    assert!(!media_calls(&rig).contains(&"disconnect".to_owned()));
}

#[tokio::test]
async fn a_replaced_join_that_fails_records_nothing() {
    let mut rig = signed_in().await;
    let hold = rig.backend.w4.hold("dm_token");
    rig.backend
        .w4
        .fail_next("dm_token", refusal(403, "FORBIDDEN"));
    let core = rig.core.clone();
    let dm = tokio::spawn(async move { core.join_dm_call(DM.into()).await });
    yields().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    hold.send(()).unwrap();
    assert!(dm.await.unwrap().is_err());
    rig.settle().await;
    let diagnostics = rig.core.voice_diagnostics();
    assert_eq!(diagnostics.last_failure, None);
    assert!(
        !diagnostics
            .events
            .iter()
            .any(|event| event.message.contains("failed"))
    );
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
}

#[tokio::test]
async fn a_presence_answer_older_than_the_ring_does_not_end_it() {
    let mut rig = signed_in().await;
    let hold = rig.backend.w4.hold("dm_presence");
    // Joining reads the DM's presence; that read is still out when the call rings.
    rig.core.join_dm_call(DM.into()).await.unwrap();
    let driver = drive(&rig);
    yields().await;
    rig.core.leave_voice().await.unwrap();
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started(DM, "bob"));
    assert!(rig.core.incoming_call().is_some());
    hold.send(()).unwrap();
    driver.await.unwrap();
    rig.settle().await;
    assert!(
        rig.core.incoming_call().is_some(),
        "an answer from before the call"
    );
    assert_eq!(rig.backend.w4.count("dm_presence"), 2, "read again");
}

async fn share_published(rig: &mut Rig, audio: bool) {
    rig.core
        .start_screen_share(ScreenShareRequest {
            audio,
            ..ScreenShareRequest::default()
        })
        .await
        .unwrap();
    rig.core
        .ingest_media(1, sharing(tracks("TR_v", None), audio));
}

fn replay_answers(rig: &Rig) {
    rig.backend.w4.answer(
        "replay_start",
        json!({ "sessionId": "sess", "egressId": "eg", "status": "active" }),
    );
    rig.backend.w4.answer(
        "replay_stop",
        json!({ "sessionId": "sess", "egressId": "eg", "status": "stopped" }),
    );
}

#[tokio::test]
async fn a_buffer_ending_for_another_session_while_starting_is_not_ours() {
    let mut rig = in_channel_call(&[ME]).await;
    replay_answers(&rig);
    let hold = rig.backend.w4.hold("replay_start");
    share_published(&mut rig, false).await;
    let driver = drive(&rig);
    yields().await;
    assert_eq!(rig.core.voice().replay, ReplayState::Starting);
    rig.core.ingest(event(
        "replayBufferStopped",
        json!({ "sessionId": "old", "egressId": "eg0", "channelId": VOICE }),
    ));
    hold.send(()).unwrap();
    driver.await.unwrap();
    rig.settle().await;
    assert_eq!(
        rig.core.voice().replay,
        ReplayState::Recording {
            session_id: "sess".into()
        }
    );
    assert_eq!(rig.backend.w4.count("replay_stop"), 0);
}

#[tokio::test]
async fn a_buffer_failing_as_it_starts_says_why_and_is_not_restarted() {
    let mut rig = in_channel_call(&[ME]).await;
    replay_answers(&rig);
    let hold = rig.backend.w4.hold("replay_start");
    share_published(&mut rig, false).await;
    let driver = drive(&rig);
    yields().await;
    rig.core.ingest(event(
        "replayBufferFailed",
        json!({ "sessionId": "sess", "egressId": "eg", "channelId": VOICE, "error": "no egress" }),
    ));
    hold.send(()).unwrap();
    driver.await.unwrap();
    rig.settle().await;
    assert_eq!(
        rig.core.voice().replay,
        ReplayState::Failed {
            message: "no egress".into()
        }
    );
    assert_eq!(rig.backend.w4.count("replay_start"), 1);
}

#[tokio::test]
async fn signing_out_while_recording_stops_the_buffer() {
    let mut rig = in_channel_call(&[ME]).await;
    replay_answers(&rig);
    share_published(&mut rig, false).await;
    rig.settle().await;
    assert!(matches!(
        rig.core.voice().replay,
        ReplayState::Recording { .. }
    ));
    rig.core.sign_out().await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_stop"), 1);
}

#[tokio::test]
async fn replay_start_and_stop_run_one_at_a_time() {
    let mut rig = in_channel_call(&[ME]).await;
    replay_answers(&rig);
    let hold = rig.backend.w4.hold("replay_start");
    share_published(&mut rig, false).await;
    let driver = drive(&rig);
    yields().await;
    rig.core.stop_screen_share().await.unwrap();
    yields().await;
    assert_eq!(
        rig.backend.w4.count("replay_stop"),
        0,
        "waits for the start"
    );
    hold.send(()).unwrap();
    driver.await.unwrap();
    rig.settle().await;
    let calls = rig.backend.w4.calls();
    let start = calls
        .iter()
        .position(|call| call.starts_with("replay_start"));
    let stop = calls.iter().position(|call| call == "replay_stop");
    assert!(start.unwrap() < stop.unwrap(), "{calls:?}");
    assert_eq!(rig.core.voice().replay, ReplayState::Off);
}

#[tokio::test]
async fn a_share_whose_audio_never_comes_records_its_video_after_two_seconds() {
    let mut rig = in_channel_call(&[ME]).await;
    replay_answers(&rig);
    share_published(&mut rig, true).await;
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_start"), 0);
    let now = rig.clock.0.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        rig.core.voice().replay_audio_wait_until_ms,
        Some(now + semaphore_core::model::REPLAY_AUDIO_WAIT_MS)
    );
    rig.clock
        .advance(semaphore_core::model::REPLAY_AUDIO_WAIT_MS - 1);
    rig.core.expire_replay_audio_wait();
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_start"), 0, "too early");
    rig.clock.advance(1);
    rig.core.expire_replay_audio_wait();
    rig.settle().await;
    assert!(
        rig.backend
            .w4
            .calls()
            .contains(&format!("replay_start {VOICE} TR_v  {ME}"))
    );
    assert_eq!(rig.core.voice().replay_audio_wait_until_ms, None);
}

#[tokio::test]
async fn a_refused_replay_start_fails_at_once() {
    let mut rig = in_channel_call(&[ME]).await;
    replay_answers(&rig);
    rig.backend
        .w4
        .fail_next("replay_start", refusal(403, "FORBIDDEN"));
    share_published(&mut rig, false).await;
    rig.settle().await;
    assert!(matches!(
        rig.core.voice().replay,
        ReplayState::Failed { .. }
    ));
    assert_eq!(rig.backend.w4.count("replay_start"), 1);
}

#[tokio::test]
async fn a_refused_replay_stop_changes_nothing_for_the_user() {
    let mut rig = in_channel_call(&[ME]).await;
    replay_answers(&rig);
    share_published(&mut rig, false).await;
    rig.settle().await;
    assert!(matches!(
        rig.core.voice().replay,
        ReplayState::Recording { .. }
    ));
    rig.backend
        .w4
        .fail_next("replay_stop", refusal(400, "BAD_REQUEST"));
    rig.core.stop_screen_share().await.unwrap();
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_stop"), 1);
    assert_eq!(rig.core.voice().replay, ReplayState::Off);
}

#[tokio::test]
async fn an_engine_saying_the_share_audio_failed_starts_the_video_alone() {
    let mut rig = in_channel_call(&[ME]).await;
    replay_answers(&rig);
    share_published(&mut rig, true).await;
    let mut report = sharing(tracks("TR_v", None), true);
    report.local.screen_audio = LocalShare::Failed {
        message: "no monitor".into(),
    };
    rig.core.ingest_media(1, report);
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("replay_start"), 1);
}

#[tokio::test]
async fn sound_bytes_read_for_an_ended_session_are_not_kept() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.backend
        .w4
        .answer("sounds", json!([sound_json("s1", "f1")]));
    rig.backend
        .files
        .lock()
        .unwrap()
        .insert("f1".into(), vec![1, 2, 3]);
    rig.core.soundboard(COMMUNITY.into());
    rig.settle().await;
    let hold = rig.backend.w4.hold("file");
    let core = rig.core.clone();
    let play = tokio::spawn(async move { core.play_sound("s1".into()).await });
    yields().await;
    rig.core.sign_out().await.unwrap();
    hold.send(()).unwrap();
    assert!(play.await.unwrap().is_err());
    assert!(
        !media_calls(&rig)
            .iter()
            .any(|call| call.starts_with("soundboard s1"))
    );
    // The next session reads the file itself.
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.settle().await;
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.core.soundboard(COMMUNITY.into());
    rig.settle().await;
    rig.core.play_sound("s1".into()).await.unwrap();
    assert_eq!(rig.backend.w4.count("file"), 2);
}

#[tokio::test]
async fn diagnostics_read_for_an_ended_session_are_dropped() {
    let mut rig = in_channel_call(&[ME]).await;
    *rig.media.diagnostics.lock().unwrap() = Some(semaphore_core::model::MediaDiagnostics {
        rtt_ms: Some(40),
        ..Default::default()
    });
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.media.hold_diagnostics.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let refresh = tokio::spawn(async move { core.refresh_voice_diagnostics().await });
    yields().await;
    rig.core.sign_out().await.unwrap();
    release.send(()).unwrap();
    refresh.await.unwrap();
    rig.settle().await;
    assert_eq!(rig.core.voice_diagnostics().media, None);
}

#[tokio::test]
async fn a_participants_volume_shows_on_them_until_sign_out() {
    let mut rig = in_channel_call(&[ME, "bob"]).await;
    rig.core.set_participant_volume("bob".into(), 150);
    let volume = |rig: &Rig, id: &str| {
        rig.core
            .voice()
            .participants
            .iter()
            .find(|participant| participant.identity == id)
            .map(|participant| participant.volume_percent)
    };
    assert_eq!(volume(&rig, "bob"), Some(150));
    assert_eq!(volume(&rig, ME), Some(100));
    rig.core.sign_out().await.unwrap();
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.settle().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(volume(&rig, "bob"), Some(100));
}

#[tokio::test]
async fn a_participants_screen_share_volume_shows_apart_from_their_mic_until_sign_out() {
    let mut rig = in_channel_call(&[ME, "bob"]).await;
    rig.core.set_participant_volume("bob".into(), 150);
    rig.core.set_screen_share_volume("bob".into(), 60);
    let volumes = |rig: &Rig, id: &str| {
        rig.core
            .voice()
            .participants
            .iter()
            .find(|participant| participant.identity == id)
            .map(|participant| {
                (
                    participant.volume_percent,
                    participant.screen_share_volume_percent,
                )
            })
    };
    assert_eq!(volumes(&rig, "bob"), Some((150, 60)));
    assert_eq!(volumes(&rig, ME), Some((100, 100)));
    rig.core.sign_out().await.unwrap();
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.settle().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(volumes(&rig, "bob"), Some((100, 100)));
}

#[tokio::test]
async fn a_group_calls_ring_says_it_is_a_group() {
    let mut rig = signed_in().await;
    rig.backend.w2.answer(
        "dms",
        json!([{
            "id": DM, "name": null, "isGroup": true, "createdAt": "2026-09-20T10:00:00.000Z",
            "members": [], "lastMessage": null,
        }]),
    );
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started(DM, "bob"));
    rig.settle().await;
    assert!(rig.core.incoming_call().unwrap().is_group);
}

#[tokio::test]
async fn the_diagnostics_report_is_plain_text_without_tokens() {
    let mut rig = in_channel_call(&[ME]).await;
    *rig.media.diagnostics.lock().unwrap() = Some(semaphore_core::model::MediaDiagnostics {
        candidate_types: vec!["relay".into()],
        rtt_ms: Some(40),
        ..Default::default()
    });
    rig.core.refresh_voice_diagnostics().await;
    rig.settle().await;
    let report = rig.core.voice_diagnostics_report();
    assert!(report.contains("Status: Connected"), "{report}");
    assert!(report.contains("Server: livekit"), "{report}");
    assert!(report.contains("RTT: 40 ms"), "{report}");
    assert!(report.contains("Candidates: relay"), "{report}");
    assert!(report.contains("joining channel\n"), "{report}");
    // No room id: the report is pasted into issues.
    assert!(!report.contains(VOICE), "{report}");
    assert!(!report.contains("token"), "{report}");
}

#[tokio::test]
async fn the_diagnostics_report_redacts_what_the_failure_and_events_carry() {
    let mut rig = signed_in().await;
    rig.backend.w4.fail_next(
        "dm_token",
        refusal(400, "BAD_REQUEST: access_token=at-leak-1 Bearer at-leak-2"),
    );
    assert!(rig.core.join_dm_call(DM.into()).await.is_err());
    rig.settle().await;
    let report = rig.core.voice_diagnostics_report();
    assert!(report.contains("Last failed join"), "{report}");
    for secret in ["at-leak-1", "at-leak-2"] {
        assert!(!report.contains(secret), "{secret} in {report}");
    }
}

#[test]
fn the_unknown_join_failure_class_round_trips_as_the_backend_spells_it() {
    // The generator leaves `unknown` to the tolerant catch-all, which sends it as it came.
    use semaphore_wire::enums::VoiceJoinErrorClass;
    let unknown: VoiceJoinErrorClass = serde_json::from_value(json!("unknown")).unwrap();
    assert_eq!(serde_json::to_value(&unknown).unwrap(), json!("unknown"));
}

// --- Join-failure reports (the upload the web's `reportJoinFailure` makes) ---

fn reports(rig: &Rig) -> Vec<semaphore_wire::types::ReportJoinFailureDto> {
    rig.backend.join_failure_reports.lock().unwrap().clone()
}

#[tokio::test]
async fn a_failed_join_is_reported_once_with_its_class_and_platform_native() {
    let mut rig = signed_in().await;
    rig.core.set_app_version("0.9.0".into());
    rig.backend
        .w4
        .fail_next("dm_token", refusal(403, "FORBIDDEN"));
    assert!(rig.core.join_dm_call(DM.into()).await.is_err());
    rig.settle().await;
    let sent = reports(&rig);
    assert_eq!(sent.len(), 1);
    let report = &sent[0];
    assert_eq!(report.platform, VoiceClientPlatform::Native);
    assert_eq!(report.error_class, VoiceJoinErrorClass::Permission);
    assert_eq!(
        report.message.as_str(),
        "FORBIDDEN (403): refused: FORBIDDEN"
    );
    assert_eq!(report.duration_ms, 0);
    assert!(report.is_dm);
    assert_eq!(report.channel_id, None, "a DM group id is never sent");
    assert_eq!(report.app_version.as_str(), "0.9.0");
    assert_eq!(
        report.os.as_ref().map(|os| os.as_str()),
        Some(std::env::consts::OS)
    );
    assert!(report.candidate_types.is_empty());
}

#[tokio::test]
async fn a_channel_failure_reports_the_channel_and_no_media_address() {
    let mut rig = signed_in().await;
    *rig.media.connect_fails.lock().unwrap() = true;
    assert!(rig.core.join_voice(VOICE.into()).await.is_err());
    rig.settle().await;
    let sent = reports(&rig);
    assert_eq!(sent.len(), 1);
    let report = &sent[0];
    assert_eq!(report.error_class, VoiceJoinErrorClass::MediaUnreachable);
    assert_eq!(
        report.channel_id.as_ref().map(|id| id.as_str()),
        Some(VOICE)
    );
    assert!(!report.is_dm);
    let body = serde_json::to_string(report).unwrap();
    assert!(!body.contains("livekit"), "{body}");
}

#[tokio::test]
async fn a_join_that_succeeds_is_not_reported() {
    let rig = in_channel_call(&[ME]).await;
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
    assert!(reports(&rig).is_empty());
}

#[tokio::test]
async fn a_superseded_join_and_a_cancelled_one_are_not_reported() {
    // Replaced while it ran: the web records the attempt but reports nothing, because only a
    // `failed` attempt is reported and a superseded one never becomes the failure shown.
    let mut rig = signed_in().await;
    let hold = rig.backend.w4.hold("dm_token");
    rig.backend
        .w4
        .fail_next("dm_token", refusal(403, "FORBIDDEN"));
    let core = rig.core.clone();
    let dm = tokio::spawn(async move { core.join_dm_call(DM.into()).await });
    yields().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    hold.send(()).unwrap();
    assert!(dm.await.unwrap().is_err());
    rig.settle().await;
    assert!(reports(&rig).is_empty(), "{:?}", reports(&rig));
    // A join the user leaves while it connects is the web's `cancelled` attempt: no report either.
    let mut rig = signed_in().await;
    *rig.media.leave_during_connect.lock().unwrap() = true;
    rig.core.join_voice(VOICE.into()).await.unwrap_err();
    rig.settle().await;
    assert!(reports(&rig).is_empty());
}

#[tokio::test]
async fn a_sign_out_while_the_report_is_out_drops_the_answer() {
    let mut rig = signed_in().await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.join_failure_gate.lock().unwrap() = Some(gate);
    *rig.media.connect_fails.lock().unwrap() = true;
    rig.core.join_voice(VOICE.into()).await.unwrap_err();
    let core = rig.core.clone();
    let driver = tokio::spawn(async move { core.run_until_idle().await });
    yields().await;
    rig.core.sign_out().await.unwrap();
    release.send(()).unwrap();
    driver.await.unwrap();
    rig.settle().await;
    assert_eq!(reports(&rig).len(), 1, "it was already on its way");
    let diagnostics = rig.core.voice_diagnostics();
    assert_eq!(diagnostics.last_failure, None, "the session took it away");
    assert!(diagnostics.events.is_empty());
}

#[tokio::test]
async fn a_sign_out_before_the_report_is_queued_sends_nothing() {
    let mut rig = signed_in().await;
    *rig.media.connect_fails.lock().unwrap() = true;
    rig.core.join_voice(VOICE.into()).await.unwrap_err();
    // The report is queued, not sent: the sign-out drops it with the session.
    rig.core.sign_out().await.unwrap();
    rig.settle().await;
    assert!(reports(&rig).is_empty());
}

#[tokio::test]
async fn a_refused_report_changes_nothing_the_user_sees() {
    let mut rig = signed_in().await;
    *rig.backend.join_failure_error.lock().unwrap() = Some(refusal(500, "INTERNAL"));
    *rig.media.connect_fails.lock().unwrap() = true;
    let error = rig.core.join_voice(VOICE.into()).await.unwrap_err();
    assert!(matches!(error, CoreError::Failed { .. }));
    let events = rig.settle().await;
    assert_eq!(reports(&rig).len(), 1, "the attempt was made");
    assert_eq!(
        rig.core.voice_diagnostics().last_failure.unwrap().class,
        JoinFailureClass::MediaUnreachable
    );
    assert!(rig.core.voice().error.is_none());
    assert!(
        !events
            .iter()
            .any(|event| format!("{event:?}").contains("report")),
        "{events:?}"
    );
}

#[tokio::test]
async fn reports_are_limited_to_one_a_minute_as_the_web_limits_them() {
    let mut rig = signed_in().await;
    *rig.media.connect_fails.lock().unwrap() = true;
    for _ in 0..3 {
        rig.core.join_voice(VOICE.into()).await.unwrap_err();
        rig.settle().await;
        rig.clock.advance(1_000);
    }
    assert_eq!(reports(&rig).len(), 1, "a rejoin storm sends one");
    rig.clock.advance(60_000);
    rig.core.join_voice(VOICE.into()).await.unwrap_err();
    rig.settle().await;
    assert_eq!(reports(&rig).len(), 2);
}

#[tokio::test]
async fn a_report_carries_no_token_a_url_query_or_the_servers_address() {
    let mut rig = signed_in().await;
    rig.backend.w4.fail_next(
        "dm_token",
        BackendError {
            status: 403,
            code: ErrorCode::Forbidden,
            message: "GET https://livekit.example.org/rtc?access_token=at-secret failed".into(),
            retryable: false,
            retry_after_ms: None,
        },
    );
    assert!(rig.core.join_dm_call(DM.into()).await.is_err());
    rig.settle().await;
    let sent = reports(&rig);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].message.as_str(),
        "FORBIDDEN (403): GET https://livekit.example.org/rtc?<redacted> failed"
    );
    let body = serde_json::to_string(&sent[0]).unwrap();
    assert!(!body.contains("at-secret"), "{body}");
    assert!(!body.contains(DM), "{body}");
}

// --- Trims from the buffer's start, download only, clip types ---

fn capture_body(rig: &Rig) -> Value {
    let call = rig
        .backend
        .w4
        .calls()
        .into_iter()
        .rev()
        .find(|call| call.starts_with("capture"))
        .unwrap();
    serde_json::from_str(call.trim_start_matches("capture ")).unwrap()
}

fn captured_answer(rig: &Rig) {
    rig.backend.w4.answer(
        "capture",
        json!({
            "clipId": "c1", "fileId": "f", "durationSeconds": 60, "requestedDurationSeconds": 60,
            "sizeBytes": 10, "downloadUrl": "/api/file/f", "messageId": null,
        }),
    );
}

fn trim(start_seconds: u32, end_seconds: u32) -> CaptureRequest {
    CaptureRequest {
        minutes: ReplayMinutes::One,
        trim: Some(ReplayTrim::seconds(start_seconds, end_seconds)),
        destination: ClipDestination::Library,
        snapshot_id: None,
        name: None,
    }
}

#[tokio::test]
async fn a_trim_counts_from_the_buffers_start_however_long_the_preset() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer(
        "session_info",
        json!({ "hasActiveSession": true, "sessionId": "sess", "totalSegments": 120, "totalDurationSeconds": 1200 }),
    );
    rig.core.replay_session();
    rig.settle().await;
    captured_answer(&rig);
    // 12:00 to 13:00 of a 20-minute buffer, with the one-minute preset showing.
    rig.core.capture_replay(trim(720, 780)).await.unwrap();
    let body = capture_body(&rig);
    assert_eq!(body["startSeconds"], json!(720));
    assert_eq!(body["endSeconds"], json!(780));
    assert_eq!(body.get("durationMinutes"), None);
    // Past what the buffer holds: refused here.
    assert!(rig.core.capture_replay(trim(1190, 1210)).await.is_err());
    assert_eq!(rig.backend.w4.count("capture"), 1);
}

/// The server takes whole seconds: tenths go out around what was chosen, and under a second is
/// refused here.
#[tokio::test]
async fn a_trim_in_tenths_is_sent_as_the_seconds_around_it() {
    let rig = signed_in().await;
    captured_answer(&rig);
    let tenths = |start_ms, end_ms| CaptureRequest {
        trim: Some(ReplayTrim { start_ms, end_ms }),
        ..trim(0, 1)
    };
    assert!(rig.core.capture_replay(tenths(4_300, 5_200)).await.is_err());
    assert_eq!(rig.backend.w4.count("capture"), 0);
    rig.core.capture_replay(tenths(4_300, 9_100)).await.unwrap();
    let body = capture_body(&rig);
    assert_eq!(body["startSeconds"], json!(4));
    assert_eq!(body["endSeconds"], json!(10));
}

#[tokio::test]
async fn a_trim_from_the_very_start_is_sent_as_zero() {
    let rig = signed_in().await;
    captured_answer(&rig);
    rig.core.capture_replay(trim(0, 30)).await.unwrap();
    let body = capture_body(&rig);
    assert_eq!(body["startSeconds"], json!(0));
    assert_eq!(body["endSeconds"], json!(30));
    assert_eq!(body.get("durationMinutes"), None);
}

#[tokio::test]
async fn a_preset_capture_sends_its_minutes_only() {
    let rig = signed_in().await;
    captured_answer(&rig);
    rig.core
        .capture_replay(CaptureRequest {
            minutes: ReplayMinutes::Ten,
            trim: None,
            destination: ClipDestination::Library,
            snapshot_id: None,
            name: None,
        })
        .await
        .unwrap();
    let body = capture_body(&rig);
    assert_eq!(body["durationMinutes"], json!(10));
    assert_eq!(body.get("startSeconds"), None);
    assert_eq!(body.get("endSeconds"), None);
}

#[tokio::test]
async fn downloading_a_replay_hands_back_its_bytes_and_type() {
    let rig = signed_in().await;
    rig.backend
        .w4
        .answer("stream", json!([0, 0, 0, 24, 102, 116, 121, 112]));
    let download = rig
        .core
        .download_replay(ReplayMinutes::Two, None)
        .await
        .unwrap();
    assert_eq!(&download.bytes[4..8], b"ftyp");
    assert_eq!(download.content_type, None, "a bare answer says no type");
    assert_eq!(rig.backend.w4.calls(), vec!["stream 2"]);

    rig.backend.w4.answer(
        "stream",
        json!({ "bytes": [1, 2, 3, 4], "contentType": "video/webm" }),
    );
    let download = rig
        .core
        .download_replay(ReplayMinutes::One, None)
        .await
        .unwrap();
    assert_eq!(download.bytes, vec![1, 2, 3, 4]);
    assert_eq!(download.content_type.as_deref(), Some("video/webm"));

    rig.backend
        .w4
        .fail_next("stream", refusal(400, "BAD_REQUEST"));
    assert!(
        rig.core
            .download_replay(ReplayMinutes::One, None)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_trimmed_download_asks_for_the_range_not_the_preset() {
    let rig = signed_in().await;
    rig.backend.w4.answer("stream", json!([1, 2, 3, 4]));

    rig.core
        .download_replay(ReplayMinutes::Five, Some(ReplayTrim::seconds(10, 40)))
        .await
        .unwrap();

    assert_eq!(
        rig.backend.w4.calls(),
        vec!["stream none 10 40"],
        "the range (seconds from the buffer's start), no preset"
    );

    // Chosen on a preview: its id goes along, as the seconds are its own.
    let snapshot = "5b0d9c1e-3f57-4f0e-9a55-1d2c3b4a5e6f";
    rig.core
        .download_replay_waiting(
            ReplayMinutes::Five,
            Some(ReplayTrim::seconds(10, 40)),
            Some(snapshot.into()),
            &Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        rig.backend.w4.calls().last().unwrap(),
        &format!("stream none 10 40 {snapshot}")
    );
}

/// The web's `retryAfterMs`: 1 s .. 60 s, 10 s when the server doesn't say.
#[test]
fn a_busy_replays_wait_is_clamped() {
    use semaphore_core::model::replay_busy_wait_ms;
    assert_eq!(replay_busy_wait_ms(None), 10_000);
    assert_eq!(replay_busy_wait_ms(Some(0)), 1_000);
    assert_eq!(replay_busy_wait_ms(Some(2_500)), 2_500);
    assert_eq!(replay_busy_wait_ms(Some(120_000)), 60_000);
}

#[tokio::test(start_paused = true)]
async fn a_busy_download_is_retried_once_after_retry_after() {
    let rig = signed_in().await;
    rig.backend.w4.answer("stream", json!([1, 2, 3, 4]));
    let mut busy = refusal(503, "SERVICE_UNAVAILABLE");
    busy.retry_after_ms = Some(2_500);
    rig.backend.w4.fail_next("stream", busy);
    let started = tokio::time::Instant::now();
    let download = rig
        .core
        .download_replay(ReplayMinutes::One, None)
        .await
        .unwrap();
    assert_eq!(download.bytes, vec![1, 2, 3, 4]);
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(2_500),
        "waited {:?}",
        started.elapsed()
    );
    assert_eq!(
        rig.backend.w4.calls(),
        vec!["stream 1", "stream 1"],
        "one retry"
    );
}

#[tokio::test(start_paused = true)]
async fn a_second_busy_answer_stops_with_the_busy_message() {
    let rig = signed_in().await;
    let mut busy = refusal(503, "SERVICE_UNAVAILABLE");
    busy.retry_after_ms = Some(1_000);
    rig.backend.w4.fail_always("stream", busy);
    let error = rig
        .core
        .download_replay(ReplayMinutes::One, None)
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        semaphore_core::model::REPLAY_BUSY_MESSAGE
    );
    assert_eq!(
        rig.backend.w4.calls(),
        vec!["stream 1", "stream 1"],
        "the one retry, then no more"
    );
}

#[tokio::test]
async fn an_unsupported_codec_says_what_to_do_and_is_not_retried() {
    let rig = signed_in().await;
    rig.backend
        .w4
        .fail_next("stream", refusal(422, "REPLAY_UNSUPPORTED_CODEC"));
    let error = rig
        .core
        .download_replay(ReplayMinutes::One, None)
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        semaphore_core::model::REPLAY_UNSUPPORTED_CODEC_MESSAGE
    );
    assert_eq!(rig.backend.w4.calls(), vec!["stream 1"]);
}

#[tokio::test(start_paused = true)]
async fn a_busy_capture_and_snapshot_are_retried_too() {
    let rig = signed_in().await;
    captured_answer(&rig);
    let mut busy = refusal(503, "SERVICE_UNAVAILABLE");
    busy.retry_after_ms = Some(1_000);
    rig.backend.w4.fail_next("capture", busy.clone());
    rig.core
        .capture_replay(CaptureRequest {
            minutes: ReplayMinutes::One,
            trim: None,
            destination: ClipDestination::Library,
            snapshot_id: None,
            name: None,
        })
        .await
        .expect("the capture goes through on the retry");
    assert_eq!(rig.backend.w4.count("capture"), 2);

    rig.backend.w4.answer(
        "snapshot",
        json!({ "snapshotId": SNAPSHOT_ID, "durationSeconds": 30, "bufferStartTime": "2026-11-01T00:00:00Z" }),
    );
    rig.backend.w4.fail_next("snapshot", busy);
    rig.core
        .replay_snapshot()
        .await
        .expect("the snapshot retries");
    assert_eq!(rig.backend.w4.count("snapshot"), 2);
}

#[tokio::test]
async fn a_snapshot_already_being_made_is_busy_and_a_rate_limit_is_said_plainly() {
    let rig = signed_in().await;
    let mut making = refusal(429, "UNKNOWN");
    making.message = "A replay preview is already being made. Wait for it to finish.".into();
    rig.backend.w4.fail_next("snapshot", making.clone());
    assert_eq!(
        rig.core.replay_snapshot().await.unwrap(),
        ReplaySnapshotResult::Busy {
            message: making.message
        }
    );
    let mut throttled = refusal(429, "UNKNOWN");
    throttled.message = "ThrottlerException: Too Many Requests".into();
    rig.backend.w4.fail_next("snapshot", throttled);
    let error = rig.core.replay_snapshot().await.unwrap_err();
    assert_eq!(
        error.to_string(),
        semaphore_core::model::REPLAY_THROTTLED_MESSAGE
    );
}

/// Closing the dialog while a busy (503) answer waits out its `Retry-After`: no retry is sent.
#[tokio::test(start_paused = true)]
async fn a_wait_called_off_before_the_retry_sends_nothing_more() {
    let rig = signed_in().await;
    let mut busy = refusal(503, "SERVICE_UNAVAILABLE");
    busy.retry_after_ms = Some(2_500);
    rig.backend.w4.fail_next("stream", busy);
    let wait = ReplayWait::default();
    let core = rig.core.clone();
    let task_wait = wait.clone();
    let request = tokio::spawn(async move {
        core.download_replay_waiting(ReplayMinutes::One, None, None, &task_wait)
            .await
    });
    // The first request is answered at once; the wait has begun by the time this returns.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    wait.cancel();
    let result = request.await.expect("the request's task");
    assert!(
        matches!(&result, Err(CoreError::Cancelled { .. })),
        "{result:?}"
    );
    assert_eq!(
        rig.backend.w4.calls(),
        vec!["stream 1"],
        "the retry is dropped, not sent"
    );
}

/// Closing the dialog after the retry went out doesn't stop it: the request, and the file write
/// that follows it, finish as they would have.
#[tokio::test(start_paused = true)]
async fn a_wait_called_off_after_the_retry_started_lets_it_finish() {
    let rig = signed_in().await;
    rig.backend.w4.answer("stream", json!([1, 2, 3, 4]));
    let mut busy = refusal(503, "SERVICE_UNAVAILABLE");
    busy.retry_after_ms = Some(1_000);
    rig.backend.w4.fail_next("stream", busy);
    let wait = ReplayWait::default();
    let core = rig.core.clone();
    let task_wait = wait.clone();
    let request = tokio::spawn(async move {
        core.download_replay_waiting(ReplayMinutes::One, None, None, &task_wait)
            .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    // The retry is held once it starts, so the wait is called off while it's on the wire.
    let gate = rig.backend.w4.hold("stream");
    tokio::time::sleep(std::time::Duration::from_millis(1_000)).await;
    wait.cancel();
    gate.send(()).expect("the retry's gate");
    let download = request
        .await
        .expect("the request's task")
        .expect("the retry finishes");
    assert_eq!(download.bytes, vec![1, 2, 3, 4]);
    assert_eq!(rig.backend.w4.count("stream"), 2);
}

#[tokio::test]
async fn a_clip_is_an_mp4_without_a_thumbnail_until_the_server_says() {
    let mut rig = signed_in().await;
    rig.backend
        .w4
        .answer("clips", json!([clip_json("c1", false)]));
    rig.core.clips();
    rig.settle().await;
    let clip = rig.core.clips().clips.remove(0);
    assert_eq!(clip.mime_type, "video/mp4");
    assert!(!clip.has_thumbnail);
}

/// A clip posted to a conversation arrives as an MP4 attachment. The replay service now stores the
/// clip's measurements like an upload's, and the row takes them from the same `AttachmentDto` the
/// message carries: `a_clip_is_an_mp4_without_a_thumbnail_until_the_server_says` (the library's own
/// `ClipResponseDto` still names neither).
#[tokio::test]
async fn a_clip_message_carries_the_clips_measurements() {
    let mut rig = signed_in().await.open_channel(history("m", 1)).await;
    let mut clip_message = message_json("clip-msg", ME, "Replay clip - 40s (2MB)");
    clip_message["attachments"] = json!([{
        "id": "clip-file", "filename": "replay-1.mp4", "mimeType": "video/mp4",
        "fileType": "VIDEO", "size": 2048, "hasThumbnail": false, "width": 64, "height": 64,
    }]);
    rig.core
        .ingest(event("newMessage", json!({ "message": clip_message })));
    rig.sync();
    let attachment = &rig.row("clip-msg").attachments[0];
    assert_eq!(attachment.kind, AttachmentKind::Video);
    assert_eq!((attachment.width, attachment.height), (Some(64), Some(64)));
    assert!(!attachment.has_thumbnail);
}

// --- Carried over from the wave 4 rig: a late answer from the previous ring ---

#[tokio::test]
async fn a_late_empty_presence_from_the_previous_ring_does_not_end_the_next_one() {
    let mut rig = ringing(DM, "bob").await;
    assert!(rig.core.incoming_call().is_some());
    // Bob gives up: the ring stops. Then a read of the DM's presence goes out (here a reconnect's
    // resync), while the call is empty, and is slow to come back.
    rig.backend.w4.answer("dm_users", json!([]));
    let held = rig.backend.w4.hold("dm_presence");
    let reads = rig.backend.w4.count("dm_presence");
    rig.core.ingest(dm_left(DM, "bob"));
    rig.sync();
    assert!(rig.core.incoming_call().is_none());
    // A new connection reads what is cached again, the DM's presence among it.
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.sync();
    let core = rig.core.clone();
    let running = tokio::spawn(async move { core.run_until_idle().await });
    for _ in 0..1000 {
        if rig.backend.w4.count("dm_presence") > reads {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        rig.backend.w4.count("dm_presence"),
        reads + 1,
        "the read is out"
    );
    // Bob calls again; this time the server has him.
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started(DM, "bob"));
    rig.sync();
    assert!(rig.core.incoming_call().is_some(), "the second ring rings");
    // Now the empty answer of the first ring's read arrives.
    held.send(()).unwrap();
    running.await.unwrap();
    rig.settle().await;
    assert!(
        rig.core.incoming_call().is_some(),
        "an answer from before this ring can't say its caller left"
    );
}

#[tokio::test]
async fn a_late_leave_of_the_previous_call_does_not_end_the_next_ring() {
    let mut rig = ringing(DM, "bob").await;
    rig.backend.w4.answer("dm_users", json!([]));
    rig.core.ingest(dm_left(DM, "bob"));
    rig.settle().await;
    assert!(rig.core.incoming_call().is_none());
    // Bob calls again, and his join arrives...
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    rig.core.ingest(started(DM, "bob"));
    rig.core.ingest(dm_joined(DM, "bob"));
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some());
}

// ----- The snapshot preview and queued clips ----------------------------------------------------

const SNAPSHOT_ID: &str = "0b5c8f0e-2a63-4f43-9d1b-5e1f6a0c7d11";

fn session_with_buffer(rig: &Rig) {
    rig.backend.w4.answer(
        "session_info",
        json!({
            "hasActiveSession": true, "sessionId": "sess", "totalSegments": 3,
            "totalDurationSeconds": 95,
        }),
    );
}

fn clip_events(events: &[CoreEvent]) -> Vec<(String, ReplayClipResult)> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::ReplayClipFinished { job_id, result } => {
                Some((job_id.clone(), result.clone()))
            }
            _ => None,
        })
        .collect()
}

fn ready(job: &str) -> Value {
    json!({
        "jobId": job, "clipId": "c9", "fileId": "f9", "durationSeconds": 29.6,
        "requestedDurationSeconds": 30, "sizeBytes": 1234, "downloadUrl": "/file/f9",
        "messageId": null,
    })
}

#[tokio::test]
async fn a_snapshot_is_its_id_whole_seconds_and_start() {
    let rig = signed_in().await;
    rig.backend.w4.answer(
        "snapshot",
        json!({ "snapshotId": SNAPSHOT_ID, "durationSeconds": 61.9, "bufferStartTime": "2026-11-01T00:00:00Z" }),
    );
    let snapshot = rig.core.replay_snapshot().await.unwrap();
    assert_eq!(
        snapshot,
        ReplaySnapshotResult::Ready {
            snapshot: ReplaySnapshot {
                snapshot_id: SNAPSHOT_ID.into(),
                duration_seconds: 61,
                start_ms: 1_793_491_200_000,
            }
        }
    );
    rig.backend.w4.fail_next("snapshot", {
        let mut error = refusal(429, "TOO_MANY_REQUESTS");
        error.message = "A replay preview is already being made.".into();
        error
    });
    // One is being made (an earlier dialog's): busy, for the UI to ask again shortly.
    assert_eq!(
        rig.core.replay_snapshot().await.unwrap(),
        ReplaySnapshotResult::Busy {
            message: "A replay preview is already being made.".into()
        }
    );
    rig.backend.w4.fail_next("snapshot", {
        let mut error = refusal(400, "BAD_REQUEST");
        error.message = "Your replay is still warming up.".into();
        error
    });
    let error = rig.core.replay_snapshot().await.unwrap_err();
    assert!(error.to_string().contains("warming up"), "{error}");
}

fn refused_with(status: u16, message: &str) -> semaphore_core::backend::BackendError {
    let mut error = refusal(status, "REFUSED");
    error.message = message.into();
    error
}

#[tokio::test]
async fn a_capture_whose_snapshot_is_gone_says_so_instead_of_failing() {
    let rig = signed_in().await;
    let with_snapshot = || CaptureRequest {
        snapshot_id: Some(SNAPSHOT_ID.into()),
        ..trim(10, 40)
    };
    let expired = "This replay preview has expired. Open the preview again.";
    rig.backend
        .w4
        .fail_next("capture_async", refused_with(404, expired));
    assert_eq!(
        rig.core
            .queue_replay_capture(with_snapshot())
            .await
            .unwrap(),
        QueuedCapture::SnapshotGone {
            message: expired.into()
        }
    );
    let earlier = "This replay preview belongs to an earlier screen share. Open the preview again.";
    rig.backend
        .w4
        .fail_next("capture_async", refused_with(400, earlier));
    assert_eq!(
        rig.core
            .queue_replay_capture(with_snapshot())
            .await
            .unwrap(),
        QueuedCapture::SnapshotGone {
            message: earlier.into()
        }
    );
    // Any other 400 is the capture's failure, and so is a 404 without a snapshot.
    rig.backend.w4.fail_next(
        "capture_async",
        refused_with(400, "That part of the replay is no longer available."),
    );
    assert!(
        rig.core
            .queue_replay_capture(with_snapshot())
            .await
            .is_err()
    );
    rig.backend
        .w4
        .fail_next("capture_async", refused_with(404, "Channel not found"));
    assert!(rig.core.queue_replay_capture(trim(10, 40)).await.is_err());
}

#[tokio::test]
async fn a_404_queueing_a_clip_is_returned() {
    let rig = signed_in().await;
    let message = "Your replay recording has ended — start screen sharing again to capture.";
    rig.backend
        .w4
        .fail_next("capture_async", refused_with(404, message));
    let error = rig
        .core
        .queue_replay_capture(trim(10, 40))
        .await
        .unwrap_err();
    assert!(error.to_string().contains(message), "{error}");
    assert_eq!(rig.backend.w4.count("capture_async"), 1);
    assert_eq!(rig.backend.w4.count("capture"), 0);
}

#[tokio::test]
async fn a_409_queueing_a_clip_is_returned() {
    let rig = signed_in().await;
    let message = "This replay buffer is already recording another clip.";
    rig.backend
        .w4
        .fail_next("capture_async", refused_with(409, message));
    let error = rig
        .core
        .queue_replay_capture(trim(10, 40))
        .await
        .unwrap_err();
    assert!(error.to_string().contains(message), "{error}");
    assert_eq!(rig.backend.w4.count("capture_async"), 1);
    assert_eq!(rig.backend.w4.count("capture"), 0);
}

/// Captures with `status` on the old route and checks what the user and the library see.
async fn old_route_capture_fails_with(
    status: u16,
    code: &str,
) -> (CoreError, usize, semaphore_core::backend::BackendError) {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("clips", json!([]));
    rig.core.clips();
    rig.settle().await;
    let mut gone = refused_with(status, "gateway");
    gone.code = ErrorCode::Unknown(code.into());
    rig.backend.w4.fail_next("capture", gone.clone());
    let error = rig.core.capture_replay(trim(10, 40)).await.unwrap_err();
    assert_eq!(rig.backend.w4.count("capture"), 1, "no second request");
    rig.settle().await;
    (error, rig.backend.w4.count("clips"), gone)
}

#[tokio::test]
async fn a_proxy_giving_up_on_the_old_capture_route_says_the_clip_may_exist() {
    for status in [502, 504] {
        let (error, clip_reads, _) = old_route_capture_fails_with(status, "UNKNOWN").await;
        assert_eq!(
            error,
            CoreError::Failed {
                message: semaphore_core::model::REPLAY_SLOW_CLIP_MESSAGE.into()
            },
            "{status}"
        );
        assert_eq!(clip_reads, 2, "{status}: the clip library is read again");
    }
}

#[tokio::test]
async fn a_capture_that_never_reached_the_server_keeps_its_normal_error() {
    let (error, clip_reads, gone) = old_route_capture_fails_with(0, "CLIENT_UNREACHABLE").await;
    assert_ne!(
        error,
        CoreError::Failed {
            message: semaphore_core::model::REPLAY_SLOW_CLIP_MESSAGE.into()
        }
    );
    assert!(error.to_string().contains(&gone.message), "{error}");
    assert_eq!(clip_reads, 1, "nothing was sent: the library stays");
}

#[tokio::test]
async fn a_queued_trim_names_its_snapshot_and_its_end_comes_once() {
    let mut rig = signed_in().await;
    session_with_buffer(&rig);
    rig.core.replay_session();
    rig.settle().await;
    rig.backend
        .w4
        .answer("capture_async", json!({ "jobId": "job-1" }));
    // A trim past the session's 95 s is the snapshot's business, not core's.
    let job = rig
        .core
        .queue_replay_capture(CaptureRequest {
            snapshot_id: Some(SNAPSHOT_ID.into()),
            ..trim(80, 120)
        })
        .await
        .unwrap();
    assert_eq!(
        job,
        QueuedCapture::Queued {
            job_id: "job-1".into()
        }
    );
    let call = rig
        .backend
        .w4
        .calls()
        .into_iter()
        .find(|c| c.starts_with("capture_async"))
        .unwrap();
    let body: Value = serde_json::from_str(call.trim_start_matches("capture_async ")).unwrap();
    assert_eq!(body["snapshotId"], json!(SNAPSHOT_ID));
    assert_eq!(body["startSeconds"], json!(80));
    assert_eq!(body["endSeconds"], json!(120));
    assert_eq!(rig.backend.w4.count("capture"), 0);
    rig.events.take();

    rig.core.ingest(event("replayClipReady", ready("job-1")));
    let ended = clip_events(&rig.settle().await);
    assert_eq!(
        ended,
        [(
            "job-1".to_owned(),
            ReplayClipResult::Saved {
                clip: CapturedClip {
                    clip_id: "c9".into(),
                    file_id: "f9".into(),
                    duration_seconds: 30,
                    size_bytes: 1234,
                    download_url: "/file/f9".into(),
                    message_id: None,
                }
            }
        )]
    );
    // Once.
    rig.core.ingest(event("replayClipReady", ready("job-1")));
    assert!(clip_events(&rig.settle().await).is_empty());
}

#[tokio::test]
async fn a_preset_queued_sends_no_snapshot_and_a_failure_says_why() {
    let mut rig = signed_in().await;
    rig.backend
        .w4
        .answer("capture_async", json!({ "jobId": "job-2" }));
    rig.core
        .queue_replay_capture(CaptureRequest {
            minutes: ReplayMinutes::Two,
            trim: None,
            destination: ClipDestination::Library,
            snapshot_id: Some(SNAPSHOT_ID.into()),
            name: None,
        })
        .await
        .unwrap();
    let call = rig
        .backend
        .w4
        .calls()
        .into_iter()
        .find(|c| c.starts_with("capture_async"))
        .unwrap();
    let body: Value = serde_json::from_str(call.trim_start_matches("capture_async ")).unwrap();
    assert_eq!(body.get("snapshotId"), None);
    assert_eq!(body["durationMinutes"], json!(2));
    rig.events.take();
    rig.core.ingest(event(
        "replayClipFailed",
        json!({ "jobId": "job-2", "error": "Encoding failed" }),
    ));
    assert_eq!(
        clip_events(&rig.settle().await),
        [(
            "job-2".to_owned(),
            ReplayClipResult::Failed {
                message: "Encoding failed".into()
            }
        )]
    );
}

#[tokio::test]
async fn an_end_that_beats_the_202_home_is_kept_for_it() {
    let mut rig = signed_in().await;
    let hold = rig.backend.w4.hold("capture_async");
    rig.backend
        .w4
        .answer("capture_async", json!({ "jobId": "job-3" }));
    let core = rig.core.clone();
    let queued = tokio::spawn(async move { core.queue_replay_capture(trim(0, 10)).await });
    rig.settle().await;
    rig.core.ingest(event("replayClipReady", ready("job-3")));
    rig.core
        .ingest(event("replayClipReady", ready("someone-elses")));
    assert!(clip_events(&rig.settle().await).is_empty(), "not ours yet");
    hold.send(()).unwrap();
    assert_eq!(
        queued.await.unwrap().unwrap(),
        QueuedCapture::Queued {
            job_id: "job-3".into()
        }
    );
    let ended = clip_events(&rig.settle().await);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].0, "job-3");
}

#[tokio::test]
async fn a_queued_trim_must_still_end_after_it_starts() {
    let rig = signed_in().await;
    let refused = rig
        .core
        .queue_replay_capture(CaptureRequest {
            snapshot_id: Some(SNAPSHOT_ID.into()),
            ..trim(30, 30)
        })
        .await;
    assert!(refused.is_err());
    assert_eq!(rig.backend.w4.count("capture_async"), 0);
}

#[tokio::test]
async fn my_own_mic_toggles_have_their_cues() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.settle().await;
    rig.core.set_muted(true).await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::MicMuted]);
    // Muting again changes nothing, so it says nothing.
    rig.core.set_muted(true).await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![]);
    rig.core.set_muted(false).await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::MicUnmuted]);
}

/// What the engine says of a call whose room lets me speak, or doesn't.
fn mic_report(status: VoiceStatus, may_speak: bool, muted: bool) -> VoiceView {
    VoiceView {
        status,
        channel_id: Some(VOICE.into()),
        muted,
        local: LocalMediaView {
            may_speak,
            ..LocalMediaView::default()
        },
        ..VoiceView::default()
    }
}

#[tokio::test]
async fn an_unmute_is_refused_while_the_room_does_not_let_me_speak() {
    let mut rig = in_channel_call(&[ME]).await;
    // A timeout: no server mute, but the room took the right to speak and the engine muted.
    rig.core
        .ingest_media(1, mic_report(VoiceStatus::Connected, false, true));
    rig.settle().await;
    let asked = rig.media.calls.lock().unwrap().len();
    assert!(rig.core.set_muted(false).await.is_err());
    assert!(rig.core.voice().muted, "shown open while nobody hears me");
    assert_eq!(cues(&rig.settle().await), vec![], "no unmute sound");
    assert_eq!(rig.media.calls.lock().unwrap().len(), asked);
    // Muting is always allowed.
    rig.core.set_muted(true).await.unwrap();

    // The timeout ends: the next unmute works.
    rig.core
        .ingest_media(1, mic_report(VoiceStatus::Connected, true, true));
    rig.settle().await;
    rig.core.set_muted(false).await.unwrap();
    assert!(!rig.core.voice().muted);
}

#[tokio::test]
async fn an_unmute_during_a_rejoin_is_not_refused() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.core
        .ingest_media(1, mic_report(VoiceStatus::Connected, true, true));
    // Between rooms the engine has no permission to report, which is no refusal.
    rig.core
        .ingest_media(1, mic_report(VoiceStatus::Reconnecting, false, true));
    rig.settle().await;
    rig.core.set_muted(false).await.unwrap();
    assert!(!rig.core.voice().muted);
}

/// How often a channel call told the server about deafening.
fn deafen_requests(rig: &Rig) -> usize {
    voice_calls(rig)
        .iter()
        .filter(|call| *call == "deafen")
        .count()
}

#[tokio::test]
async fn pressing_unmute_while_deafened_undeafens_with_one_cue_and_tells_the_server() {
    for self_muted in [false, true] {
        let mut rig = in_channel_call(&[ME]).await;
        rig.core.set_muted(self_muted).await.unwrap();
        rig.core.set_deafened(true).await.unwrap();
        rig.settle().await;
        rig.core.press_mute(false).await.unwrap();
        assert_eq!(cues(&rig.settle().await), vec![SoundCue::Undeafened]);
        let voice = rig.core.voice();
        assert!(
            !voice.deafened && !voice.muted && !voice.mic_off,
            "{voice:?}"
        );
        // The deafen and then the undeafen.
        assert_eq!(deafen_requests(&rig), 2);
    }
}

#[tokio::test]
async fn only_a_press_undeafens() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.core.set_muted(true).await.unwrap();
    rig.core.set_deafened(true).await.unwrap();
    rig.settle().await;
    // A restore or the system's mute state: the mute goes, deafening stays.
    rig.core.set_muted(false).await.unwrap();
    assert!(rig.core.voice().deafened);
    // Muting never touches deafening.
    rig.core.press_mute(true).await.unwrap();
    assert!(rig.core.voice().deafened);
    assert_eq!(deafen_requests(&rig), 1);
}

#[tokio::test]
async fn a_refused_unmute_press_leaves_me_deafened() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.core.set_deafened(true).await.unwrap();
    // A timeout: the room took the right to speak.
    rig.core.ingest_media(
        1,
        VoiceView {
            deafened: true,
            ..mic_report(VoiceStatus::Connected, false, true)
        },
    );
    rig.settle().await;
    assert!(rig.core.press_mute(false).await.is_err());
    assert!(rig.core.voice().deafened);
    let mut me = presence(ME);
    me["isServerMuted"] = json!(true);
    rig.core.ingest(event(
        "voiceChannelUserUpdated",
        json!({ "channelId": VOICE, "userId": ME, "user": me }),
    ));
    rig.settle().await;
    assert!(rig.core.press_mute(false).await.is_err());
    assert!(rig.core.voice().deafened);
    assert_eq!(deafen_requests(&rig), 1);
}

#[tokio::test]
async fn a_moderators_mute_is_not_my_toggle_so_it_has_the_error_cue() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.settle().await;
    let mut me = presence(ME);
    me["isServerMuted"] = json!(true);
    rig.core.ingest(event(
        "voiceChannelUserUpdated",
        json!({ "channelId": VOICE, "userId": ME, "user": me }),
    ));
    // Not the mic toggle's cue: the error one.
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::Error]);
    // My refused unmute isn't heard either.
    assert!(rig.core.set_muted(false).await.is_err());
    assert_eq!(cues(&rig.settle().await), vec![]);
}

#[tokio::test]
async fn a_share_has_its_cues_and_a_cancelled_picker_none() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.settle().await;
    // The picker closed: nothing shared, nothing failed, nothing to hear.
    *rig.media.screen_cancels.lock().unwrap() = true;
    let cancelled = rig
        .core
        .start_screen_share(ScreenShareRequest::default())
        .await;
    assert!(matches!(cancelled, Err(CoreError::Cancelled { .. })));
    assert_eq!(cues(&rig.settle().await), vec![]);
    assert_eq!(rig.core.voice().local.screen, LocalShare::Off);
    // A real failure.
    *rig.media.screen_fails.lock().unwrap() = Some("the window is gone".into());
    assert!(
        rig.core
            .start_screen_share(ScreenShareRequest::default())
            .await
            .is_err()
    );
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::ScreenShareFailed]);
    // Started, then stopped.
    rig.core
        .start_screen_share(ScreenShareRequest::default())
        .await
        .unwrap();
    assert_eq!(
        cues(&rig.settle().await),
        vec![SoundCue::ScreenShareStarted]
    );
    rig.core.stop_screen_share().await.unwrap();
    assert_eq!(
        cues(&rig.settle().await),
        vec![SoundCue::ScreenShareStopped]
    );
    // Stopping with nothing shared is silent.
    rig.core.stop_screen_share().await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![]);
}

#[tokio::test]
async fn a_share_whose_audio_fails_says_so_after_it_starts() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.settle().await;
    *rig.media.screen_audio_fails.lock().unwrap() = Some("no system audio".into());
    rig.core
        .start_screen_share(ScreenShareRequest::default())
        .await
        .unwrap();
    assert_eq!(
        cues(&rig.settle().await),
        vec![SoundCue::ScreenShareStarted, SoundCue::ScreenShareFailed]
    );
}

#[tokio::test]
async fn a_share_that_ends_on_its_own_is_heard_stopping() {
    let mut rig = in_channel_call(&[ME]).await;
    sharing_in(&mut rig).await;
    rig.core.ingest_media(
        1,
        VoiceView {
            status: VoiceStatus::Connected,
            local: LocalMediaView {
                may_share: true,
                may_speak: true,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        },
    );
    assert_eq!(
        cues(&rig.settle().await),
        vec![SoundCue::ScreenShareStopped]
    );
}

/// The share is replaced while its buffer is still starting: what the stale start began is stopped
/// before the new share's starts, so the stop can't end the new one (#880).
#[tokio::test]
async fn a_stale_starts_stop_runs_before_the_next_shares_start() {
    let mut rig = in_channel_call(&[ME]).await;
    replay_answers(&rig);
    let hold = rig.backend.w4.hold("replay_start");
    share_published(&mut rig, false).await;
    let driver = drive(&rig);
    yields().await;
    rig.core
        .ingest_media(1, sharing(tracks("TR_v2", Some("TR_a2")), true));
    yields().await;
    hold.send(()).unwrap();
    driver.await.unwrap();
    rig.settle().await;
    let calls: Vec<String> = rig
        .backend
        .w4
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("replay_st"))
        .collect();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(calls[1], "replay_stop", "{calls:?}");
    assert!(calls[2].contains("TR_v2"), "{calls:?}");
    assert!(matches!(
        rig.core.voice().replay,
        ReplayState::Recording { .. }
    ));
}

#[tokio::test]
async fn only_undeafening_in_a_call_is_heard() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.settle().await;
    rig.core.set_deafened(true).await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![]);
    rig.core.set_deafened(false).await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::Undeafened]);
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    rig.core.set_deafened(true).await.unwrap();
    rig.core.set_deafened(false).await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![], "outside a call");
}

#[tokio::test]
async fn the_camera_is_heard_going_on_and_off() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.settle().await;
    rig.core.set_camera(true).await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::CameraOn]);
    rig.core.set_camera(false).await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::CameraOff]);
    *rig.media.camera_fails.lock().unwrap() = Some("busy".into());
    assert!(rig.core.set_camera(true).await.is_err());
    assert_eq!(cues(&rig.settle().await), vec![]);
}

#[tokio::test]
async fn a_failed_join_is_heard() {
    let mut rig = signed_in().await;
    *rig.media.connect_fails.lock().unwrap() = true;
    rig.core.join_voice(VOICE.into()).await.unwrap_err();
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::Error]);
}

#[tokio::test]
async fn a_moderators_mute_is_heard_once_and_lifting_it_is_not() {
    let mut rig = in_channel_call(&[ME]).await;
    rig.settle().await;
    let update = |muted: bool| {
        let mut me = presence(ME);
        me["isServerMuted"] = json!(muted);
        event(
            "voiceChannelUserUpdated",
            json!({ "channelId": VOICE, "userId": ME, "user": me }),
        )
    };
    rig.core.ingest(update(true));
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::Error]);
    rig.core.ingest(update(true));
    assert_eq!(cues(&rig.settle().await), vec![]);
    rig.core.ingest(update(false));
    assert_eq!(cues(&rig.settle().await), vec![]);
    rig.core.ingest(update(true));
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::Error]);
}

#[tokio::test]
async fn joining_already_muted_by_a_moderator_is_silent() {
    let rig = Rig::with_media();
    let mut me = presence(ME);
    me["isServerMuted"] = json!(true);
    *rig.backend.voice_users.lock().unwrap() = vec![me];
    let mut rig = rig.signed_in().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    assert_eq!(cues(&rig.settle().await), vec![SoundCue::Connected]);
}

/// Cancels DM's call that started at `start`; whether core took it.
fn cancel_at(rig: &Rig, start: u64) -> bool {
    rig.core.push_call_cancelled(DM.into(), Some(start))
}

#[tokio::test]
async fn a_late_cancel_of_an_earlier_call_leaves_the_new_ring() {
    let start = 1_020_000;
    let mut rig = redialled(start).await;
    let ringing = rig.core.incoming_call();
    assert!(!cancel_at(&rig, start - 20_000));
    let events = rig.settle().await;
    assert_eq!(rig.core.incoming_call(), ringing);
    assert!(cues(&events).is_empty());
}

#[tokio::test]
async fn a_cancel_of_the_ringing_call_or_a_later_one_stops_it() {
    for later_ms in [0, 5_000] {
        let start = 1_020_000;
        let mut rig = redialled(start).await;
        assert!(cancel_at(&rig, start + later_ms));
        rig.settle().await;
        assert_eq!(rig.core.incoming_call(), None, "{later_ms}");
        // A late copy of the cancelled call stays quiet.
        let cancelled = start + later_ms;
        rig.core
            .push_incoming_call(pushed_at(DM, "bob", cancelled, start + RING_MS));
        rig.settle().await;
        assert_eq!(rig.core.incoming_call(), None, "{later_ms}");
    }
}

#[tokio::test]
async fn a_cancel_before_its_own_ring_push_keeps_it_quiet() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let start = 1_000_000;
    assert!(cancel_at(&rig, start));
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", start, start + RING_MS));
    rig.settle().await;
    assert_eq!(rig.core.incoming_call(), None);
    // The next call rings.
    let again = start + 5_000;
    rig.core
        .push_incoming_call(pushed_at(DM, "bob", again, again + RING_MS));
    rig.settle().await;
    assert!(rig.core.incoming_call().is_some());
}

#[tokio::test]
async fn a_late_cancel_of_an_earlier_call_lets_the_answered_one_ring_again() {
    let start = 1_020_000;
    let mut rig = redialled(start).await;
    answering_that_fails(&mut rig, |rig| assert!(!cancel_at(rig, start - 20_000))).await;
    assert!(rig.core.incoming_call().is_some());
}

/// The cancel's push overtakes its call's socket event (a lagging socket).
#[tokio::test]
async fn a_named_cancel_keeps_its_calls_late_socket_event_quiet() {
    for rang_first in [false, true] {
        let mut rig = signed_in().await;
        rig.backend.w4.answer("dm_users", json!([presence("bob")]));
        let start = 1_000_000;
        if rang_first {
            rig.core
                .push_incoming_call(pushed_at(DM, "bob", start, start + RING_MS));
            rig.settle().await;
        }
        assert!(cancel_at(&rig, start));
        rig.settle().await;
        rig.core.ingest(started_at(DM, "bob", start));
        let events = rig.settle().await;
        assert_eq!(rig.core.incoming_call(), None, "{rang_first}");
        assert!(cues(&events).is_empty(), "{rang_first}");
        // The next call rings.
        rig.core.ingest(started_at(DM, "bob", start + 5_000));
        rig.settle().await;
        assert!(rig.core.incoming_call().is_some(), "{rang_first}");
    }
}

/// What the server was told about my deafen state, oldest first.
fn deafen_told(rig: &Rig) -> Vec<bool> {
    rig.backend
        .w4
        .calls()
        .iter()
        .filter_map(|call| call.strip_prefix("dm_deafen dm-1 "))
        .map(|deafened| deafened == "true")
        .collect()
}

fn server_error() -> BackendError {
    refusal(500, "INTERNAL_SERVER_ERROR")
}

/// Two presses while the first request is still out: one request at a time, and the server ends
/// on the latest state, whatever order two would have arrived in.
#[tokio::test]
async fn deafen_requests_go_one_at_a_time_and_end_on_the_latest() {
    let mut rig = in_dm_call(&["bob"]).await;
    let hold = rig.backend.w4.hold("dm_deafen");
    let first = tokio::spawn({
        let core = rig.core.clone();
        async move {
            let _ = core.set_deafened(true).await;
            core.run_until_idle().await;
        }
    });
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(deafen_told(&rig), [true], "the first is out");

    let second = tokio::spawn({
        let core = rig.core.clone();
        async move {
            let _ = core.set_deafened(false).await;
            core.run_until_idle().await;
        }
    });
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(deafen_told(&rig), [true], "nothing overtakes it");

    hold.send(()).unwrap();
    first.await.unwrap();
    second.await.unwrap();
    rig.settle().await;
    assert_eq!(deafen_told(&rig), [true, false]);
}

#[tokio::test(start_paused = true)]
async fn a_failed_deafen_request_is_sent_again() {
    let mut rig = in_dm_call(&["bob"]).await;
    rig.backend.w4.fail_next("dm_deafen", server_error());
    let _ = rig.core.set_deafened(true).await;
    rig.settle().await;
    assert_eq!(deafen_told(&rig), [true, true]);
}

#[tokio::test(start_paused = true)]
async fn a_deafen_request_that_keeps_failing_is_given_up_and_sent_again_after_a_reconnect() {
    let mut rig = in_dm_call(&["bob"]).await;
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    rig.backend.w4.fail_always("dm_deafen", server_error());
    let _ = rig.core.set_deafened(true).await;
    rig.settle().await;
    assert_eq!(deafen_told(&rig).len(), 4, "a limit");

    rig.backend.w4.always_errors.lock().unwrap().clear();
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    assert_eq!(deafen_told(&rig).len(), 5);
    assert_eq!(deafen_told(&rig).last(), Some(&true));
}

/// The server drops a voice presence it stops hearing from, so a deafened call says so again; a
/// call that was never deafened has nothing to say.
#[tokio::test]
async fn a_reconnect_tells_the_server_the_deafen_state_again_when_there_is_one_to_tell() {
    let mut rig = in_dm_call(&["bob"]).await;
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    assert_eq!(deafen_told(&rig), [] as [bool; 0]);

    let _ = rig.core.set_deafened(true).await;
    rig.settle().await;
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    assert_eq!(deafen_told(&rig), [true, true], "the socket's reconnect");

    let at = |status| VoiceView {
        status,
        deafened: true,
        ..VoiceView::default()
    };
    rig.core.ingest_media(1, at(VoiceStatus::Reconnecting));
    rig.core.ingest_media(1, at(VoiceStatus::Connected));
    rig.settle().await;
    assert_eq!(
        deafen_told(&rig),
        [true, true, true],
        "the call's reconnect"
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_more_is_sent_once_the_call_is_over_or_the_user_signed_out() {
    for sign_out in [false, true] {
        let mut rig = in_dm_call(&["bob"]).await;
        rig.backend.w4.fail_always("dm_deafen", server_error());
        let _ = rig.core.set_deafened(true).await;
        let core = rig.core.clone();
        let sender = tokio::spawn(async move { core.run_until_idle().await });
        while deafen_told(&rig).is_empty() {
            tokio::task::yield_now().await;
        }
        if sign_out {
            rig.core.sign_out().await.unwrap();
        } else {
            rig.core.leave_voice().await.unwrap();
        }
        sender.await.unwrap();
        rig.settle().await;
        assert_eq!(deafen_told(&rig).len(), 1, "sign_out={sign_out}");
    }
}

/// A press while the last allowed attempt is out is still sent.
#[tokio::test(start_paused = true)]
async fn a_deafen_press_during_the_last_failing_attempt_is_sent() {
    let mut rig = in_dm_call(&["bob"]).await;
    rig.backend.w4.fail_always("dm_deafen", server_error());
    let _ = rig.core.set_deafened(true).await;
    let core = rig.core.clone();
    let sender = tokio::spawn(async move { core.run_until_idle().await });
    while deafen_told(&rig).len() < 3 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let hold = rig.backend.w4.hold("dm_deafen");
    while deafen_told(&rig).len() < 4 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    // The fourth is out. The user undeafens; the server is fine from the next request on.
    let _ = rig.core.set_deafened(false).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    hold.send(()).unwrap();
    for _ in 0..3 {
        tokio::task::yield_now().await;
    }
    rig.backend.w4.always_errors.lock().unwrap().clear();
    sender.await.unwrap();
    rig.settle().await;
    assert_eq!(
        deafen_told(&rig).last(),
        Some(&false),
        "{:?}",
        deafen_told(&rig)
    );
}

/// The join itself carries no deafen state, so it is told after.
#[tokio::test(start_paused = true)]
async fn joining_deafened_tells_the_server() {
    let mut rig = in_dm_call(&["bob"]).await;
    rig.core.leave_voice().await.unwrap();
    let _ = rig.core.set_deafened(true).await;
    rig.core.join_dm_call("dm-1".into()).await.unwrap();
    rig.settle().await;
    assert!(rig.core.voice().deafened);
    assert_eq!(deafen_told(&rig), [true]);
}

/// A request made before the call is in changes nothing on the server, so it is repeated.
#[tokio::test(start_paused = true)]
async fn deafening_while_joining_is_told_again_once_in() {
    let mut rig = signed_in().await;
    rig.backend.w4.answer("dm_users", json!([presence("bob")]));
    let hold = rig.backend.w4.hold("dm_token");
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.join_dm_call("dm-1".into()).await });
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(rig.core.voice().status, VoiceStatus::Connecting);
    let _ = rig.core.set_deafened(true).await;
    rig.settle().await;
    let before = deafen_told(&rig).len();
    let _ = hold.send(());
    join.await.unwrap().unwrap();
    rig.settle().await;
    assert!(
        deafen_told(&rig).len() > before,
        "before {before}, after {:?}",
        deafen_told(&rig)
    );
}

/// The request out is for the participant the reconnect replaced, so its OK doesn't count.
#[tokio::test(start_paused = true)]
async fn a_reconnect_during_a_deafen_request_sends_it_again() {
    let mut rig = in_dm_call(&["bob"]).await;
    let hold = rig.backend.w4.hold("dm_deafen");
    let _ = rig.core.set_deafened(true).await;
    let core = rig.core.clone();
    let sender = tokio::spawn(async move { core.run_until_idle().await });
    while deafen_told(&rig).is_empty() {
        tokio::task::yield_now().await;
    }
    let at = |status| VoiceView {
        status,
        deafened: true,
        ..VoiceView::default()
    };
    rig.core.ingest_media(1, at(VoiceStatus::Reconnecting));
    rig.core.ingest_media(1, at(VoiceStatus::Connected));
    let core = rig.core.clone();
    let resend = tokio::spawn(async move { core.run_until_idle().await });
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    hold.send(()).unwrap();
    sender.await.unwrap();
    resend.await.unwrap();
    rig.settle().await;
    assert_eq!(deafen_told(&rig), [true, true]);
}

#[tokio::test]
async fn rejoining_at_once_is_not_undone_by_the_slow_leave() {
    let mut rig = in_channel_call(&[]).await;
    rig.backend.voice_calls.lock().unwrap().clear();
    let (release, hold) = tokio::sync::oneshot::channel();
    *rig.media.hold_disconnect.lock().unwrap() = Some(hold);
    let core = rig.core.clone();
    let leaving = tokio::spawn(async move { core.leave_voice().await });
    while !media_calls(&rig).iter().any(|call| call == "disconnect") {
        tokio::task::yield_now().await;
    }
    rig.core.join_voice(VOICE.into()).await.unwrap();
    release.send(()).unwrap();
    leaving.await.unwrap().unwrap();
    rig.settle().await;
    // The last word the server has is that we're in.
    assert_eq!(voice_calls(&rig), ["leave", "join"]);
}

#[tokio::test]
async fn only_a_dm_call_ends_when_its_room_is_closed() {
    let rig = in_dm_call(&["me"]).await;
    assert!(rig.core.room_close_ends_call());
    rig.core.leave_voice().await.unwrap();
    assert!(!rig.core.room_close_ends_call());

    let rig = in_channel_call(&["me"]).await;
    assert!(!rig.core.room_close_ends_call());
}

/// Also when it was reconnecting: no "could not reconnect" with a Retry, which would ring the other
/// person.
#[tokio::test]
async fn a_dm_call_whose_room_closed_just_ended() {
    for reconnecting in [false, true] {
        let rig = in_dm_call(&["me"]).await;
        if reconnecting {
            rig.report(
                *rig.media.last_call.lock().unwrap(),
                VoiceView {
                    status: VoiceStatus::Reconnecting,
                    ..VoiceView::default()
                },
            );
        }
        // Android's engine writes LiveKit's name in capitals.
        for error in ["RoomClosed", "ROOM_CLOSED"] {
            assert_eq!(
                VoiceEndReason::from_engine_error(error),
                Some(VoiceEndReason::Other)
            );
        }
        rig.report(
            *rig.media.last_call.lock().unwrap(),
            ended_report("RoomClosed"),
        );
        let ended = rig.core.voice().ended.expect("ended");
        assert_eq!(ended.reason, VoiceEndReason::Other, "{reconnecting}");
    }
}

/// Starts a streamed replay download against a server that is busy once.
async fn busy_stream(
    rig: &Rig,
) -> (
    Arc<common::w4::Buffer>,
    ReplayWait,
    tokio::task::JoinHandle<Result<Option<String>, FileSaveError>>,
) {
    rig.backend.w4.answer("stream", json!([1, 2, 3, 4]));
    let mut busy = refusal(503, "SERVICE_UNAVAILABLE");
    busy.retry_after_ms = Some(2_500);
    rig.backend.w4.fail_next("stream", busy);
    let buffer = Arc::new(common::w4::Buffer::default());
    let wait = ReplayWait::default();
    let (core, task_wait) = (rig.core.clone(), wait.clone());
    let writer: Arc<dyn FileWriter> = buffer.clone();
    let request = tokio::spawn(async move {
        core.download_replay_to_waiting(ReplayMinutes::One, None, None, &task_wait, writer)
            .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    (buffer, wait, request)
}

/// The retry writes the clip from its first byte: nothing of the refused attempt stays.
#[tokio::test(start_paused = true)]
async fn a_busy_streamed_replay_is_retried_into_an_empty_file() {
    let rig = signed_in().await;
    let (buffer, _wait, request) = busy_stream(&rig).await;
    request.await.unwrap().expect("the retry succeeds");
    assert_eq!(*buffer.0.lock().unwrap(), [1, 2, 3, 4]);
    assert_eq!(rig.backend.w4.count("stream"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_streamed_replays_wait_called_off_sends_nothing_more() {
    let rig = signed_in().await;
    let (_buffer, wait, request) = busy_stream(&rig).await;
    wait.cancel();
    let result = request.await.unwrap();
    assert!(
        matches!(
            &result,
            Err(FileSaveError::Download(CoreError::Cancelled { .. }))
        ),
        "{result:?}"
    );
    assert_eq!(rig.backend.w4.count("stream"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_streamed_replay_is_not_asked_again_after_sign_out() {
    let rig = signed_in().await;
    let (_buffer, _wait, request) = busy_stream(&rig).await;
    rig.core.sign_out().await.expect("signs out");
    let result = request.await.unwrap();
    assert!(
        matches!(
            &result,
            Err(FileSaveError::Download(CoreError::Server {
                status: 401,
                ..
            }))
        ),
        "{result:?}"
    );
    assert_eq!(rig.backend.w4.count("stream"), 1);
}

#[tokio::test]
async fn a_clip_is_not_retried_by_itself_while_offline() {
    let rig = signed_in().await;
    let path = std::env::temp_dir().join(format!("core-clip-offline-{}.mp4", std::process::id()));
    std::fs::write(&path, b"clip").unwrap();
    *rig.backend.upload_error.lock().unwrap() = Some(semaphore_core::backend::BackendError {
        status: 0,
        code: semaphore_wire::enums::ErrorCode::Unknown("NETWORK".into()),
        message: "no answer".into(),
        retryable: true,
        retry_after_ms: None,
    });
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.upload_gate.lock().unwrap() = Some(gate);
    let upload = semaphore_core::model::ClipUpload {
        path: path.clone(),
        size_bytes: 4,
        title: "Ace".into(),
        name: None,
        channel_id: None,
        has_voices: false,
        destination: ClipDestination::Library,
    };
    let id = rig
        .core
        .add_clip_upload(upload, rig.core.clip_session())
        .unwrap();
    let core = rig.core.clone();
    let task = tokio::spawn(async move { core.run_clip_upload(id).await });
    let sent = || rig.backend.uploads.lock().unwrap().len();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while sent() == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the upload");
    // The network came and went during the attempt.
    rig.core.network_changed(NetworkState::Available);
    rig.core.network_changed(NetworkState::Unavailable);
    release.send(()).unwrap();
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    assert_eq!(sent(), 1, "no try is spent offline");
    assert!(rig.core.clip_uploads()[0].failed.is_some());
    rig.core.network_changed(NetworkState::Available);
    tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .expect("never saved once back")
        .unwrap();
    assert_eq!(sent(), 2);
}

//! Two servers' cores on one engine (`servers::CallSlot`): who gets the call, and what each hears.

mod common;

use common::*;
use semaphore_core::model::{
    PushedCallRing, ReplayVoiceRules, ScreenShareRequest, ViewKey, VoiceJoinOptions, VoiceStatus,
    VoiceView,
};
use semaphore_core::platform::{CoreError, MediaEngine, MicStart};
use semaphore_core::servers::{CallHandle, CallSlot};
use semaphore_core::{CoreEvent, NetworkState};
use semaphore_wire::enums::ErrorCode;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll, Waker};
use std::time::Duration;
use tokio::sync::oneshot;

const ROOM: &str = "room";

struct Two {
    slot: Arc<CallSlot>,
    engine: Arc<FakeMedia>,
    a: Rig,
    b: Rig,
}

async fn two() -> Two {
    let engine = Arc::new(FakeMedia::default());
    let slot = CallSlot::new(engine.clone() as Arc<dyn MediaEngine>);
    let a = Rig::through(&slot).signed_in().await;
    let b = Rig::through(&slot).signed_in().await;
    Two { slot, engine, a, b }
}

impl Two {
    fn engine_calls(&self) -> Vec<String> {
        self.engine.calls.lock().unwrap().clone()
    }

    fn clear(&self) {
        self.engine.calls.lock().unwrap().clear();
    }

    /// The number the engine was last connected with.
    fn number(&self) -> u64 {
        *self.engine.last_call.lock().unwrap()
    }
}

async fn join(rig: &mut Rig) {
    rig.core.join_voice(ROOM.into()).await.unwrap();
    rig.settle().await;
}

fn voice_calls(rig: &Rig) -> Vec<String> {
    rig.backend.voice_calls.lock().unwrap().clone()
}

fn report(status: VoiceStatus) -> VoiceView {
    VoiceView {
        status,
        channel_id: Some(ROOM.into()),
        ..VoiceView::default()
    }
}

fn ended() -> VoiceView {
    VoiceView {
        error: Some("the network went away".into()),
        ..report(VoiceStatus::Disconnected)
    }
}

async fn within<T>(what: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), what)
        .await
        .expect("finishes")
}

#[tokio::test]
async fn the_second_server_takes_the_call_and_the_first_is_left() {
    let mut two = two().await;
    join(&mut two.a).await;
    let first = two.number();
    two.clear();

    join(&mut two.b).await;
    two.a.settle().await;

    assert_eq!(two.a.core.voice(), VoiceView::default());
    assert_eq!(two.b.core.voice().status, VoiceStatus::Connected);
    assert_eq!(voice_calls(&two.a), ["join", "leave"]);
    assert_eq!(voice_calls(&two.b), ["join"]);
    // Both cores count this as their call 1; the engine hears two numbers.
    assert_ne!(two.number(), first);
    assert!(!two.engine_calls().contains(&"disconnect".to_owned()));
}

#[tokio::test]
async fn a_late_report_of_the_old_call_never_reaches_the_other_core() {
    let mut two = two().await;
    join(&mut two.a).await;
    let first = two.number();
    two.slot
        .ingest_media(first, report(VoiceStatus::Reconnecting));
    assert_eq!(two.a.core.voice().status, VoiceStatus::Reconnecting);

    join(&mut two.b).await;
    two.slot.ingest_media(first, ended());
    two.slot.ingest_media(0, ended());
    assert_eq!(two.b.core.voice().status, VoiceStatus::Connected);
    assert_eq!(two.a.core.voice(), VoiceView::default());

    two.slot
        .ingest_media(two.number(), report(VoiceStatus::Reconnecting));
    assert_eq!(two.b.core.voice().status, VoiceStatus::Reconnecting);
}

#[tokio::test]
async fn the_engines_token_and_room_questions_go_to_the_server_with_the_call() {
    let mut two = two().await;
    assert!(matches!(
        two.slot.voice_token(0).await,
        Err(CoreError::Unavailable { .. })
    ));
    join(&mut two.a).await;
    let first = two.number();
    join(&mut two.b).await;

    let asked = |rig: &Rig| rig.backend.tokens_minted.load(Ordering::SeqCst);
    assert_eq!((asked(&two.a), asked(&two.b)), (1, 1));
    two.slot.voice_token(two.number()).await.unwrap();
    assert_eq!((asked(&two.a), asked(&two.b)), (1, 2));
    assert!(!two.slot.room_close_ends_call(two.number()));
    // The call that was replaced gets nothing: not the other server's.
    assert!(two.slot.voice_token(first).await.is_err());
    assert_eq!((asked(&two.a), asked(&two.b)), (1, 2));
}

#[tokio::test]
async fn a_refused_token_leaves_the_first_call_alone() {
    let mut two = two().await;
    join(&mut two.a).await;
    two.clear();
    *two.b.backend.token_error.lock().unwrap() = Some(api_error(403, ErrorCode::Forbidden, "no"));

    assert!(two.b.core.join_voice(ROOM.into()).await.is_err());

    assert_eq!(two.a.core.voice().status, VoiceStatus::Connected);
    assert!(two.engine_calls().is_empty(), "{:?}", two.engine_calls());
    two.slot
        .ingest_media(two.number(), report(VoiceStatus::Reconnecting));
    assert_eq!(two.a.core.voice().status, VoiceStatus::Reconnecting);
}

#[tokio::test]
async fn the_other_servers_presses_wait_for_its_own_call() {
    let mut two = two().await;
    join(&mut two.a).await;
    two.clear();

    two.b.core.set_muted(true).await.unwrap();
    two.b.core.set_deafened(true).await.unwrap();
    two.b.core.leave_voice().await.unwrap();
    assert!(two.engine_calls().is_empty(), "{:?}", two.engine_calls());

    two.b
        .core
        .join_voice_with(
            ROOM.into(),
            VoiceJoinOptions {
                muted: true,
                ..VoiceJoinOptions::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        two.engine_calls(),
        [
            "deafened false",
            "muted true",
            "connect ws://livekit token-1"
        ]
    );
}

#[tokio::test]
async fn with_one_server_every_order_reaches_the_engine_before_and_after_a_call() {
    let engine = Arc::new(FakeMedia::default());
    let slot = CallSlot::new(engine.clone() as Arc<dyn MediaEngine>);
    let mut only = Rig::through(&slot).signed_in().await;
    engine.calls.lock().unwrap().clear();

    only.core.set_muted(true).await.unwrap();
    join(&mut only).await;
    only.core.leave_voice().await.unwrap();
    only.core.set_muted(false).await.unwrap();

    assert_eq!(
        *engine.calls.lock().unwrap(),
        [
            "muted true",
            "muted true",
            "deafened false",
            "muted true",
            "connect ws://livekit token-1",
            "disconnect",
            "muted false",
        ]
    );
}

#[tokio::test]
async fn each_servers_volumes_go_with_its_call() {
    let mut two = two().await;
    two.a.core.set_participant_volume("u1".into(), 40);
    join(&mut two.a).await;
    two.clear();

    // The same ids on the other server: kept, not heard.
    two.b.core.set_participant_volume("u2".into(), 70);
    two.b.core.set_screen_share_volume("u1".into(), 20);
    assert!(two.engine_calls().is_empty(), "{:?}", two.engine_calls());

    join(&mut two.b).await;
    let heard = two.engine_calls();
    for order in ["volume u1 100", "volume u2 70", "share-volume u1 20"] {
        assert!(heard.contains(&order.to_owned()), "{order}: {heard:?}");
    }
    two.clear();

    join(&mut two.a).await;
    let heard = two.engine_calls();
    for order in ["volume u2 100", "volume u1 40", "share-volume u1 100"] {
        assert!(heard.contains(&order.to_owned()), "{order}: {heard:?}");
    }
}

#[tokio::test]
async fn only_the_server_with_the_call_tells_the_engine_about_the_network() {
    let mut two = two().await;
    join(&mut two.a).await;
    two.engine.connectivity.lock().unwrap().clear();

    two.b.core.network_changed(NetworkState::Unavailable);
    assert!(two.engine.connectivity.lock().unwrap().is_empty());
    two.a.core.network_changed(NetworkState::Unavailable);
    assert_eq!(*two.engine.connectivity.lock().unwrap(), [false]);
}

#[tokio::test]
async fn a_join_still_connecting_is_dropped_when_the_other_server_joins() {
    let mut two = two().await;
    let (release, held) = oneshot::channel();
    *two.engine.hold_connect.lock().unwrap() = Some(held);
    let core = two.a.core.clone();
    let first = tokio::spawn(async move { core.join_voice(ROOM.into()).await });
    within(async {
        while two.engine.hold_connect.lock().unwrap().is_some() {
            tokio::task::yield_now().await;
        }
    })
    .await;

    within(join(&mut two.b)).await;
    two.clear();
    release.send(()).unwrap();
    assert!(within(first).await.unwrap().is_err());

    assert_eq!(two.a.core.voice(), VoiceView::default());
    assert_eq!(two.b.core.voice().status, VoiceStatus::Connected);
    assert!(two.engine_calls().is_empty(), "{:?}", two.engine_calls());
}

#[tokio::test]
async fn a_server_closed_during_its_call_is_freed_and_the_next_one_joins() {
    let Two {
        slot,
        engine,
        mut a,
        mut b,
    } = two().await;
    join(&mut a).await;
    let first = *engine.last_call.lock().unwrap();
    let freed = Arc::downgrade(&a.events);
    a.core.shutdown();
    drop(a);
    assert!(freed.upgrade().is_none(), "the slot keeps the core alive");

    let said = |engine: &FakeMedia| std::mem::take(&mut *engine.calls.lock().unwrap());
    assert_eq!(said(&engine).last().unwrap(), "muted true");
    // The engine may still be in that call: another server's presses wait for its own join.
    b.core.set_muted(false).await.unwrap();
    b.core.set_deafened(false).await.unwrap();
    assert_eq!(said(&engine), Vec::<String>::new());

    slot.ingest_media(first, ended());
    slot.refresh_voice_presence().await;
    assert!(slot.voice_token(first).await.is_err());
    within(join(&mut b)).await;
    assert_eq!(b.core.voice().status, VoiceStatus::Connected);
}

#[tokio::test]
async fn a_call_on_another_server_is_said_before_joining_and_on_a_ring() {
    let mut two = two().await;
    let core = &two.b.core;
    core.set_call_elsewhere(Some("moss.social".into()));
    let view = core.voice_prejoin("community".into(), ROOM.into());
    assert_eq!(
        view.elsewhere_note.as_deref(),
        Some("You're in a call on moss.social. Joining moves you here.")
    );

    let now = two.b.clock.0.load(Ordering::SeqCst);
    two.b.backend.w4.answer(
        "dm_users",
        json!([{
            "id": "bob", "username": "bob", "displayName": "Bob", "avatarUrl": null,
            "joinedAt": "2026-09-22T18:00:00.000Z", "isDeafened": false, "isServerMuted": false,
        }]),
    );
    two.b.core.push_incoming_call(PushedCallRing {
        dm_group_id: "dm-1".into(),
        caller_id: "bob".into(),
        caller_name: "Bob".into(),
        is_group: false,
        started_at_ms: now,
        expires_at_ms: now + 30_000,
        decline_token: None,
    });
    two.b.settle().await;
    let ring = two.b.core.incoming_call().expect("ringing");
    assert_eq!(ring.call_elsewhere.as_deref(), Some("moss.social"));

    two.b.events.take();
    two.b.core.set_call_elsewhere(None);
    let events = two.b.settle().await;
    assert!(events.contains(&CoreEvent::ViewChanged {
        view: ViewKey::IncomingCall
    }));
    assert_eq!(two.b.core.incoming_call().unwrap().call_elsewhere, None);
    assert_eq!(
        two.b
            .core
            .voice_prejoin("community".into(), ROOM.into())
            .elsewhere_note,
        None
    );
}

async fn until(mut what: impl FnMut() -> bool) {
    within(async {
        while !what() {
            tokio::task::yield_now().await;
        }
    })
    .await;
}

/// Presses join on `rig`, with its token held back until the sender is used.
async fn join_held(
    rig: &Rig,
) -> (
    oneshot::Sender<()>,
    tokio::task::JoinHandle<Result<(), CoreError>>,
) {
    let (release, held) = oneshot::channel();
    *rig.backend.token_gate.lock().unwrap() = Some(held);
    let core = rig.core.clone();
    let joining = tokio::spawn(async move { core.join_voice(ROOM.into()).await });
    until(|| rig.backend.token_gate.lock().unwrap().is_none()).await;
    (release, joining)
}

#[tokio::test]
async fn an_older_join_that_gets_its_token_late_does_not_take_the_call() {
    let mut two = two().await;
    let (release, older) = join_held(&two.a).await;
    within(join(&mut two.b)).await;
    two.clear();

    release.send(()).unwrap();
    assert!(within(older).await.unwrap().is_err());

    assert_eq!(two.a.core.voice(), VoiceView::default());
    assert_eq!(two.b.core.voice().status, VoiceStatus::Connected);
    assert!(two.engine_calls().is_empty(), "{:?}", two.engine_calls());
}

#[tokio::test]
async fn an_older_join_does_not_connect_while_a_newer_one_waits() {
    let mut two = two().await;
    let (release_a, older) = join_held(&two.a).await;
    let (release_b, newer) = join_held(&two.b).await;
    two.clear();

    release_a.send(()).unwrap();
    assert!(within(older).await.unwrap().is_err());
    two.a.settle().await;
    assert_eq!(two.a.core.voice(), VoiceView::default());
    assert!(
        !two.engine_calls()
            .iter()
            .any(|call| call.starts_with("connect")),
        "{:?}",
        two.engine_calls()
    );

    release_b.send(()).unwrap();
    within(newer).await.unwrap().unwrap();
    assert_eq!(two.b.core.voice().status, VoiceStatus::Connected);
}

const UNMUTED: MicStart = MicStart {
    muted: false,
    deafened: false,
    room_muted: false,
    channel_kbps: None,
};

/// A join of a server's, as its core hands it to the engine, short of the connect.
fn pressed(handle: &CallHandle, start: MicStart) {
    handle.joining(1);
    handle.start_with(1, start);
}

async fn connect(handle: &CallHandle) -> Result<(), CoreError> {
    handle.connect("ws://bare".into(), "token".into(), 1).await
}

/// Runs `hook` while `rig`'s call is being left.
fn when_left(rig: &Rig, hook: impl FnOnce() + Send + 'static) {
    rig.events.take();
    *rig.events.1.lock().unwrap() = Some(Box::new(hook));
}

#[tokio::test]
async fn a_newer_join_that_takes_the_slot_meanwhile_keeps_it() {
    let mut two = two().await;
    join(&mut two.a).await;
    let older = two.slot.handle();
    let newer = two.slot.handle();
    pressed(&older, UNMUTED);
    two.clear();
    // While `older` is leaving the call before it, `newer` is pressed and connects.
    when_left(&two.a, move || {
        pressed(&newer, UNMUTED);
        let connected =
            std::pin::pin!(connect(&newer)).poll(&mut Context::from_waker(Waker::noop()));
        assert!(matches!(connected, Poll::Ready(Ok(()))));
        std::mem::forget(newer);
    });

    assert!(connect(&older).await.is_err());

    let calls = two.engine_calls();
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.starts_with("connect"))
            .count(),
        1,
        "{calls:?}"
    );
    assert!(!calls.contains(&"disconnect".to_owned()), "{calls:?}");
}

#[tokio::test]
async fn a_press_while_the_other_call_is_left_waits_for_its_own() {
    let mut two = two().await;
    join(&mut two.a).await;
    let b = Arc::new(two.slot.handle());
    pressed(
        &b,
        MicStart {
            muted: true,
            ..UNMUTED
        },
    );
    two.clear();
    let (engine, pressing) = (two.engine.clone(), b.clone());
    when_left(&two.a, move || {
        pressing.set_muted(false);
        assert_eq!(*engine.calls.lock().unwrap(), Vec::<String>::new());
    });

    within(connect(&b)).await.unwrap();

    assert_eq!(
        two.engine_calls(),
        ["deafened false", "muted false", "connect ws://bare token"]
    );
}

#[tokio::test]
async fn a_leave_while_the_other_call_is_left_does_not_lose_what_the_join_starts_with() {
    let mut two = two().await;
    join(&mut two.a).await;
    let b = Arc::new(two.slot.handle());
    pressed(
        &b,
        MicStart {
            muted: true,
            ..UNMUTED
        },
    );
    two.clear();
    let leaving = b.clone();
    when_left(&two.a, move || {
        let _ = std::pin::pin!(leaving.disconnect()).poll(&mut Context::from_waker(Waker::noop()));
    });

    within(connect(&b)).await.unwrap();

    assert_eq!(
        two.engine_calls(),
        ["deafened false", "muted true", "connect ws://bare token"]
    );
}

#[tokio::test]
async fn a_join_left_before_it_connects_leaves_the_other_call_alone() {
    let mut two = two().await;
    join(&mut two.a).await;
    let b = two.slot.handle();
    pressed(&b, UNMUTED);
    b.disconnect().await;
    two.clear();

    assert!(connect(&b).await.is_err());

    assert_eq!(two.a.core.voice().status, VoiceStatus::Connected);
    assert!(two.engine_calls().is_empty(), "{:?}", two.engine_calls());
}

#[tokio::test]
async fn a_camera_or_screen_that_starts_after_a_takeover_is_stopped() {
    for screen in [false, true] {
        let mut two = two().await;
        join(&mut two.a).await;
        let (release, held) = oneshot::channel();
        let hold = if screen {
            &two.engine.hold_screen
        } else {
            &two.engine.hold_camera
        };
        *hold.lock().unwrap() = Some(held);
        let core = two.a.core.clone();
        let starting = tokio::spawn(async move {
            if screen {
                core.start_screen_share(ScreenShareRequest::default()).await
            } else {
                core.set_camera(true).await
            }
        });
        until(|| hold.lock().unwrap().is_none()).await;
        within(join(&mut two.b)).await;
        two.clear();

        release.send(()).unwrap();
        assert!(within(starting).await.unwrap().is_err());

        let stop = if screen {
            "screen stop"
        } else {
            "camera false"
        };
        assert_eq!(two.engine_calls(), [stop]);
    }
}

#[tokio::test]
async fn closing_a_server_without_the_call_leaves_the_calls_volumes() {
    let mut two = two().await;
    two.a.core.set_participant_volume("u1".into(), 0);
    two.b.core.set_participant_volume("u1".into(), 80);
    join(&mut two.a).await;
    two.clear();

    let Two {
        a: _a, b, engine, ..
    } = two;
    b.core.shutdown();
    drop(b);

    // Taken out first: a failure mustn't hold the lock while the other server is dropped.
    let said = std::mem::take(&mut *engine.calls.lock().unwrap());
    assert_eq!(said, Vec::<String>::new());
}

/// A closing server: it leaves the call it holds, waiting for the engine, and then the slot.
#[tokio::test]
async fn a_closed_handle_leaves_its_call_and_no_one_elses() {
    let two = two().await;
    let held = two.slot.handle();
    let other = two.slot.handle();
    pressed(&held, UNMUTED);
    connect(&held).await.unwrap();
    two.clear();

    within(other.close()).await;
    assert!(two.engine_calls().is_empty(), "{:?}", two.engine_calls());

    let number = two.number();
    assert_eq!(two.slot.member_of(number), Some(held.id()));
    within(held.close()).await;
    assert_eq!(two.engine_calls(), ["disconnect"]);
    assert_eq!(two.slot.member_of(number), None);
    two.clear();

    // What it still asks for goes nowhere, and dropping it says nothing more.
    held.set_muted(true);
    assert!(connect(&held).await.is_err());
    drop(held);
    assert!(two.engine_calls().is_empty(), "{:?}", two.engine_calls());

    // The next server's call is numbered after the closed one's.
    let next = two.slot.handle();
    pressed(&next, UNMUTED);
    connect(&next).await.unwrap();
    assert!(two.number() > number);
}

/// Its "no" may be about a recording still held, so that part does reach the engine.
#[tokio::test]
async fn a_server_without_the_call_cannot_change_who_is_recorded() {
    let engine = Arc::new(FakeMedia::default());
    let slot = CallSlot::new(engine.clone() as Arc<dyn MediaEngine>);
    let (holder, other) = (slot.handle(), slot.handle());
    pressed(&holder, UNMUTED);
    connect(&holder).await.unwrap();
    let rules = |person: &str| ReplayVoiceRules {
        accepted: true,
        people: [person.to_owned()].into(),
        ..ReplayVoiceRules::default()
    };

    other.set_replay_rules(&rules("ana"));
    assert!(engine.replay_rules.lock().unwrap().is_empty());
    assert_eq!(engine.replay_deletes.lock().unwrap().len(), 1);

    holder.set_replay_rules(&rules("ben"));
    assert_eq!(*engine.replay_rules.lock().unwrap(), [rules("ben")]);
    assert_eq!(engine.replay_deletes.lock().unwrap().len(), 1);
}

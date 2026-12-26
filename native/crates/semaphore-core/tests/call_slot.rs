//! Two servers' cores on one engine (`servers::CallSlot`): who gets the call, and what each hears.

mod common;

use common::*;
use semaphore_core::model::{PushedCallRing, ViewKey, VoiceJoinOptions, VoiceStatus, VoiceView};
use semaphore_core::platform::{CoreError, MediaEngine};
use semaphore_core::servers::CallSlot;
use semaphore_core::{CoreEvent, NetworkState};
use semaphore_wire::enums::ErrorCode;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::Ordering;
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
        two.slot.voice_token().await,
        Err(CoreError::Unavailable { .. })
    ));
    join(&mut two.a).await;
    join(&mut two.b).await;

    let asked = |rig: &Rig| rig.backend.tokens_minted.load(Ordering::SeqCst);
    assert_eq!((asked(&two.a), asked(&two.b)), (1, 1));
    two.slot.voice_token().await.unwrap();
    assert_eq!((asked(&two.a), asked(&two.b)), (1, 2));
    assert!(!two.slot.room_close_ends_call());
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

    slot.ingest_media(first, ended());
    slot.refresh_voice_presence().await;
    assert!(slot.voice_token().await.is_err());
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

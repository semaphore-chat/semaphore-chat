//! Voice as a UI sees it: core between presence and the media engine.

mod common;

use common::*;
use semaphore_core::model::{
    CAMERA_NOT_ALLOWED, ConnectionQuality, JoinFailureClass, LoadState, LocalMediaView, LocalShare,
    ParticipantView, SCREEN_NOT_ALLOWED, UserView, VideoDemand, VideoTrackView, ViewKey,
    VoiceEndReason, VoiceJoinOptions, VoiceRoom, VoiceStatus, VoiceView,
};
use semaphore_core::platform::{CoreError, CoreEvent};
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

const ROOM: &str = "room";
/// The first `join_voice` in a test is call 1.
const CALL: u64 = 1;

fn presence(id: &str) -> Value {
    json!({
        "id": id, "username": id, "displayName": format!("{id} name"), "avatarUrl": format!("{id}-file"),
        "joinedAt": "2026-09-22T18:00:00.000Z", "isDeafened": false, "isServerMuted": false,
    })
}

fn track(sid: &str) -> VideoTrackView {
    VideoTrackView {
        track_sid: sid.into(),
        width: 1280,
        height: 720,
    }
}

fn seen(id: &str) -> ParticipantView {
    ParticipantView {
        identity: id.into(),
        user: UserView {
            id: id.into(),
            username: id.into(),
            ..UserView::default()
        },
        ..ParticipantView::default()
    }
}

fn report(status: VoiceStatus, participants: Vec<ParticipantView>) -> VoiceView {
    VoiceView {
        status,
        channel_id: Some(ROOM.into()),
        participants,
        local: LocalMediaView {
            may_speak: status == VoiceStatus::Connected,
            ..LocalMediaView::default()
        },
        ..VoiceView::default()
    }
}

async fn in_call(users: &[&str]) -> Rig {
    let mut rig = Rig::with_media().signed_in().await;
    *rig.backend.voice_users.lock().unwrap() = users.iter().map(|id| presence(id)).collect();
    rig.core.join_voice(ROOM.into()).await.unwrap();
    rig.settle().await;
    rig
}

fn voice_calls(rig: &Rig) -> Vec<String> {
    rig.backend.voice_calls.lock().unwrap().clone()
}

fn media_calls(rig: &Rig) -> Vec<String> {
    rig.media.calls.lock().unwrap().clone()
}

#[tokio::test]
async fn joining_connects_with_a_token_and_announces_presence() {
    let rig = in_call(&["me"]).await;
    assert!(media_calls(&rig).contains(&"connect ws://livekit token-1".to_owned()));
    assert_eq!(voice_calls(&rig), ["join"]);
    let voice = rig.core.voice();
    assert_eq!(voice.status, VoiceStatus::Connected);
    assert_eq!(voice.channel_id.as_deref(), Some(ROOM));
}

#[tokio::test]
async fn a_failed_join_leaves_nothing_behind() {
    let rig = Rig::with_media().signed_in().await;
    *rig.media.connect_fails.lock().unwrap() = true;
    assert!(rig.core.join_voice(ROOM.into()).await.is_err());
    assert_eq!(rig.core.voice(), VoiceView::default());
    assert!(voice_calls(&rig).is_empty());
}

#[tokio::test]
async fn mute_and_deafen_reach_the_engine_and_show_at_once() {
    let mut rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.media.calls.lock().unwrap().clear();

    rig.core.set_muted(true).await.unwrap();
    assert_eq!(media_calls(&rig), ["muted true"]);
    assert!(rig.core.voice().muted);

    rig.core.set_deafened(true).await.unwrap();
    assert_eq!(media_calls(&rig), ["muted true", "deafened true"]);
    assert!(rig.core.voice().deafened);
    // The server hears from the background.
    rig.settle().await;
    assert_eq!(voice_calls(&rig), ["join", "deafen"]);
}

#[tokio::test]
async fn a_call_starts_with_what_was_asked_before_it() {
    let mut rig = Rig::with_media().signed_in().await;
    rig.core.set_muted(true).await.unwrap();
    rig.media.calls.lock().unwrap().clear();
    rig.core.join_voice(ROOM.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(
        media_calls(&rig),
        [
            "muted true",
            "deafened false",
            "muted true",
            "connect ws://livekit token-1"
        ]
    );
    assert!(rig.core.voice().muted);
}

#[tokio::test]
async fn demands_go_to_the_engine_unchanged() {
    let rig = in_call(&["me"]).await;
    let demand = VideoDemand {
        track_sid: "t1".into(),
        width_px: 320,
        height_px: 180,
        focused: false,
    };
    rig.core.set_video_demands(vec![demand.clone()]);
    assert_eq!(*rig.media.demands.lock().unwrap(), [demand]);
}

#[tokio::test]
async fn names_come_from_presence_and_tracks_from_the_engine() {
    let rig = in_call(&["me", "ava"]).await;
    let mut ava = seen("ava");
    ava.speaking = true;
    ava.camera = Some(track("cam"));
    ava.screen_share = Some(track("screen"));
    ava.screen_share_audio = true;
    ava.quality = ConnectionQuality::Poor;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me"), ava]));

    let voice = rig.core.voice();
    let row = voice
        .participants
        .iter()
        .find(|p| p.identity == "ava")
        .unwrap();
    assert_eq!(row.user.display_name.as_deref(), Some("ava name"));
    assert_eq!(row.user.avatar_file_id.as_deref(), Some("ava-file"));
    assert!(row.speaking);
    assert_eq!(row.camera, Some(track("cam")));
    assert_eq!(row.screen_share, Some(track("screen")));
    assert!(row.screen_share_audio);
    assert_eq!(row.quality, ConnectionQuality::Poor);
    let me = voice
        .participants
        .iter()
        .find(|p| p.identity == "me")
        .unwrap();
    assert!(me.is_self);
}

#[tokio::test]
async fn either_side_can_say_someone_is_muted_or_deafened() {
    let rig = Rig::with_media().signed_in().await;
    let mut server_muted = presence("a");
    server_muted["isServerMuted"] = json!(true);
    let mut deafened = presence("b");
    deafened["isDeafened"] = json!(true);
    *rig.backend.voice_users.lock().unwrap() = vec![server_muted, deafened, presence("c")];
    rig.core.join_voice(ROOM.into()).await.unwrap();
    rig.core.run_until_idle().await;
    let mut c = seen("c");
    c.muted = true;
    c.deafened = true;
    rig.core.ingest_media(
        CALL,
        report(VoiceStatus::Connected, vec![seen("a"), seen("b"), c]),
    );

    let voice = rig.core.voice();
    let flags: Vec<(bool, bool)> = voice
        .participants
        .iter()
        .map(|p| (p.muted, p.deafened))
        .collect();
    assert_eq!(flags, [(true, false), (false, true), (true, true)]);
}

#[tokio::test]
async fn someone_only_the_engine_sees_is_still_listed_and_someone_only_presence_sees_has_no_tracks()
{
    let rig = in_call(&["me", "ava"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("bea")]));
    let voice = rig.core.voice();
    let ids: Vec<&str> = voice
        .participants
        .iter()
        .map(|p| p.identity.as_str())
        .collect();
    assert_eq!(ids, ["me", "ava", "bea"]);
    assert_eq!(voice.participants[1].camera, None);
    assert!(!voice.participants[1].speaking);
}

#[tokio::test]
async fn a_rejoin_shows_its_attempt_and_comes_back() {
    let rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core.ingest_media(
        CALL,
        VoiceView {
            reconnect_attempt: Some(3),
            error: Some("no route".into()),
            ..report(VoiceStatus::Reconnecting, Vec::new())
        },
    );
    let voice = rig.core.voice();
    assert_eq!(voice.status, VoiceStatus::Reconnecting);
    assert_eq!(voice.reconnect_attempt, Some(3));
    assert_eq!(voice.error.as_deref(), Some("no route"));

    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    let voice = rig.core.voice();
    assert_eq!(voice.status, VoiceStatus::Connected);
    assert_eq!(voice.reconnect_attempt, None);
    assert_eq!(voice.error, None);
}

#[tokio::test]
async fn the_engine_ending_a_call_ends_it_here_and_on_the_server() {
    let mut rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core.ingest_media(
        CALL,
        VoiceView {
            status: VoiceStatus::Disconnected,
            error: Some("removed from the room".into()),
            ..VoiceView::default()
        },
    );
    rig.settle().await;
    let voice = rig.core.voice();
    assert_eq!(voice.status, VoiceStatus::Disconnected);
    assert_eq!(voice.channel_id, None);
    assert_eq!(voice.error.as_deref(), Some("removed from the room"));
    assert_eq!(voice_calls(&rig), ["join", "leave"]);
    // B11: how it ended, with the room it was in (the view's `room` is gone).
    let ended = voice.ended.expect("ended");
    assert!(matches!(ended.room, VoiceRoom::Channel { .. }));
    assert!(!ended.while_reconnecting);
    assert_eq!(ended.error.as_deref(), Some("removed from the room"));
    // An engine that says nothing a reason can be sorted from: a plain ending.
    assert_eq!(ended.reason, VoiceEndReason::Other);
}

/// The engine names the endings the server meant (LiveKit's `DisconnectReason`), and core sorts
/// them: joined from another device, removed, the room closed. Reconnecting when it ended is a
/// lost connection whatever else it said.
#[tokio::test]
async fn the_engines_reason_sorts_why_the_call_ended() {
    let cases = [
        (
            "DuplicateIdentity",
            VoiceStatus::Connected,
            VoiceEndReason::DuplicateIdentity,
        ),
        (
            "ParticipantRemoved",
            VoiceStatus::Connected,
            VoiceEndReason::ParticipantRemoved,
        ),
        (
            "RoomDeleted",
            VoiceStatus::Connected,
            VoiceEndReason::RoomDeleted,
        ),
        // Android's engine writes LiveKit's names in capitals.
        (
            "DUPLICATE_IDENTITY",
            VoiceStatus::Connected,
            VoiceEndReason::DuplicateIdentity,
        ),
        (
            "PARTICIPANT_REMOVED",
            VoiceStatus::Connected,
            VoiceEndReason::ParticipantRemoved,
        ),
        (
            "ROOM_DELETED",
            VoiceStatus::Connected,
            VoiceEndReason::RoomDeleted,
        ),
        ("no route", VoiceStatus::Connected, VoiceEndReason::Other),
        (
            "no route",
            VoiceStatus::Reconnecting,
            VoiceEndReason::ReconnectFailed,
        ),
        (
            "could not reconnect after 8 attempts: timed out",
            VoiceStatus::Reconnecting,
            VoiceEndReason::ReconnectFailed,
        ),
    ];
    for (error, was, reason) in cases {
        let rig = in_call(&["me"]).await;
        rig.core
            .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
        if was == VoiceStatus::Reconnecting {
            rig.core
                .ingest_media(CALL, report(VoiceStatus::Reconnecting, Vec::new()));
        }
        rig.core.ingest_media(
            CALL,
            VoiceView {
                status: VoiceStatus::Disconnected,
                error: Some(error.into()),
                ..VoiceView::default()
            },
        );
        let ended = rig.core.voice().ended.expect("ended");
        assert_eq!(ended.reason, reason, "{error} while {was:?}");
    }
}

#[tokio::test]
async fn a_rejoin_that_gives_up_ends_the_call_while_reconnecting() {
    let rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Reconnecting, Vec::new()));
    rig.core.ingest_media(
        CALL,
        VoiceView {
            status: VoiceStatus::Disconnected,
            error: Some("no route".into()),
            ..VoiceView::default()
        },
    );
    let ended = rig.core.voice().ended.expect("ended");
    assert!(ended.while_reconnecting);
    assert_eq!(ended.error.as_deref(), Some("no route"));
}

#[tokio::test]
async fn leaving_says_nothing_ended() {
    let rig = in_call(&["me"]).await;
    rig.core.leave_voice().await.unwrap();
    assert_eq!(rig.core.voice().ended, None);
}

fn an_ending() -> VoiceView {
    VoiceView {
        status: VoiceStatus::Disconnected,
        error: Some("removed from the room".into()),
        ..VoiceView::default()
    }
}

#[tokio::test]
async fn a_join_after_an_ending_clears_it() {
    let mut rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core.ingest_media(CALL, an_ending());
    rig.settle().await;
    assert!(rig.core.voice().ended.is_some(), "the call ended");

    rig.core.join_voice(ROOM.into()).await.unwrap();
    assert_eq!(
        rig.core.voice().ended,
        None,
        "the next call must not read as the last one ending"
    );
}

#[tokio::test]
async fn a_leave_after_an_ending_clears_it() {
    let mut rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core.ingest_media(CALL, an_ending());
    rig.settle().await;
    assert!(rig.core.voice().ended.is_some(), "the call ended");

    rig.core.leave_voice().await.unwrap();
    assert_eq!(rig.core.voice().ended, None);
}

#[tokio::test]
async fn an_ending_carries_the_mute_it_ended_with() {
    let rig = in_call(&["me"]).await;
    rig.core.set_muted(true).await.unwrap();
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core.ingest_media(CALL, an_ending());
    let ended = rig.core.voice().ended.expect("ended");
    assert_eq!(
        ended.options,
        VoiceJoinOptions {
            muted: true,
            deafened: false,
            room_muted: false,
        },
        "Retry rejoins with a mic the user had turned off"
    );
}

#[tokio::test]
async fn a_failed_join_to_another_room_takes_the_engine_out_of_the_call_it_was_in() {
    let mut rig = in_call(&["me"]).await;
    rig.media.calls.lock().unwrap().clear();
    // Fails before `media.connect`: the engine would stay in the first room while core forgets
    // the call, leaving the user in a call with no bar and no way out.
    *rig.backend.connection_info_error.lock().unwrap() = Some(refusal(500, "INTERNAL"));
    assert!(rig.core.join_voice("another".into()).await.is_err());
    rig.settle().await;
    assert_eq!(rig.core.voice(), VoiceView::default());
    assert_eq!(
        media_calls(&rig).last().map(String::as_str),
        Some("disconnect"),
        "the engine heard to leave the call it was in"
    );
}

#[tokio::test]
async fn a_report_from_another_call_does_not_end_this_one() {
    let rig = in_call(&["me"]).await;
    // Call 0: the engine's state before any join, or an earlier call's last word.
    rig.core.ingest_media(0, VoiceView::default());
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
    assert_eq!(voice_calls(&rig), ["join"]);
}

#[tokio::test]
async fn a_report_after_leaving_changes_nothing() {
    let rig = in_call(&["me"]).await;
    rig.core.leave_voice().await.unwrap();
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    assert_eq!(rig.core.voice(), VoiceView::default());
    assert_eq!(voice_calls(&rig), ["join", "leave"]);
    assert!(media_calls(&rig).contains(&"disconnect".to_owned()));
}

#[tokio::test]
async fn signing_out_ends_the_call() {
    let rig = in_call(&["me"]).await;
    rig.core.sign_out().await.unwrap();
    assert!(media_calls(&rig).contains(&"disconnect".to_owned()));
    assert_eq!(voice_calls(&rig), ["join", "leave"]);
}

#[tokio::test]
async fn the_heartbeat_only_runs_while_connected() {
    let rig = Rig::with_media().signed_in().await;
    rig.core.refresh_voice_presence().await;
    assert!(voice_calls(&rig).is_empty());

    *rig.backend.voice_users.lock().unwrap() = vec![presence("me")];
    rig.core.join_voice(ROOM.into()).await.unwrap();
    rig.core.refresh_voice_presence().await;
    assert_eq!(voice_calls(&rig), ["join", "refresh"]);

    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Reconnecting, Vec::new()));
    rig.core.refresh_voice_presence().await;
    assert_eq!(voice_calls(&rig), ["join", "refresh"]);

    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core.refresh_voice_presence().await;
    assert_eq!(voice_calls(&rig), ["join", "refresh", "refresh"]);

    rig.core.leave_voice().await.unwrap();
    rig.core.refresh_voice_presence().await;
    assert_eq!(voice_calls(&rig), ["join", "refresh", "refresh", "leave"]);
}

#[tokio::test]
async fn a_voice_token_is_new_each_time_and_only_in_a_call() {
    let rig = Rig::with_media().signed_in().await;
    assert!(rig.core.voice_token().await.is_err());
    rig.core.join_voice(ROOM.into()).await.unwrap();
    assert_eq!(rig.backend.tokens_minted.load(Ordering::SeqCst), 1);
    assert_eq!(rig.core.voice_token().await.unwrap(), "token-2");
    assert_eq!(rig.core.voice_token().await.unwrap(), "token-3");
}

#[tokio::test]
async fn a_call_that_drops_between_two_reports_still_ends() {
    // The engine's reports coalesce: Connected then Disconnected can arrive as Disconnected alone.
    let mut rig = in_call(&["me"]).await;
    assert_eq!(*rig.media.last_call.lock().unwrap(), CALL);
    rig.core.ingest_media(
        CALL,
        VoiceView {
            status: VoiceStatus::Disconnected,
            error: Some("gone".into()),
            ..VoiceView::default()
        },
    );
    rig.settle().await;
    assert_eq!(rig.core.voice().status, VoiceStatus::Disconnected);
    assert_eq!(rig.core.voice().error.as_deref(), Some("gone"));
    assert_eq!(voice_calls(&rig), ["join", "leave"]);
}

#[tokio::test]
async fn a_call_that_ends_while_joining_fails_the_join_and_leaves() {
    let mut rig = Rig::with_media().signed_in().await;
    *rig.backend.voice_users.lock().unwrap() = vec![presence("me")];
    *rig.media.report_during_connect.lock().unwrap() = Some(VoiceView {
        status: VoiceStatus::Disconnected,
        error: Some("kicked".into()),
        ..VoiceView::default()
    });
    let joined = rig.core.join_voice(ROOM.into()).await;
    assert!(joined.is_err(), "{joined:?}");
    rig.settle().await;
    assert_eq!(rig.core.voice().status, VoiceStatus::Disconnected);
    assert_eq!(rig.core.voice().channel_id, None);
    assert_eq!(voice_calls(&rig), ["join", "leave"]);
    // The apps word it as any failed join.
    let failure = rig.core.voice_diagnostics().last_failure.expect("recorded");
    assert_eq!(failure.class, JoinFailureClass::Unknown);
    assert_eq!(failure.message, "kicked");
    assert!(matches!(
        rig.core.voice_last_failure_room(),
        Some(VoiceRoom::Channel { channel_id, .. }) if channel_id == ROOM
    ));
}

#[tokio::test]
async fn the_mic_is_off_for_my_own_mute_and_stays_so_deafened() {
    let rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    assert!(!rig.core.voice().mic_off);
    rig.core.set_deafened(true).await.unwrap();
    assert!(!rig.core.voice().mic_off, "deafening is not a mute");
    rig.core.set_deafened(false).await.unwrap();
    rig.core.set_muted(true).await.unwrap();
    assert!(rig.core.voice().mic_off);
    rig.core.set_deafened(true).await.unwrap();
    assert!(rig.core.voice().mic_off, "my mute stays while deafened");
}

#[tokio::test]
async fn the_mic_stays_off_after_a_rooms_mute_is_lifted_until_i_unmute() {
    let rig = in_call(&["me"]).await;
    // Presence says no moderator holds it any more; the engine keeps the mic shut.
    rig.core.ingest_media(CALL, room_muted());
    assert!(!rig.core.voice().server_muted);
    assert!(rig.core.voice().mic_off);
    rig.core.set_muted(false).await.unwrap();
    assert!(!rig.core.voice().mic_off);
}

/// In push to talk the engine reads muted whenever the key is up.
#[tokio::test]
async fn a_talk_key_that_is_up_does_not_turn_the_mic_off() {
    let rig = in_call(&["me"]).await;
    rig.core.ingest_media(
        CALL,
        VoiceView {
            muted: true,
            ..report(VoiceStatus::Connected, vec![seen("me")])
        },
    );
    let voice = rig.core.voice();
    assert!(voice.muted);
    assert!(!voice.mic_off);
}

/// The reason under the mic is the timeout's once the community's capabilities say so, which can
/// be after the room took the right away.
#[tokio::test]
async fn a_timeout_that_arrives_after_the_rights_change_says_the_call_changed() {
    let rig = Rig::with_media();
    *rig.backend.channels.lock().unwrap() = vec![json!({
        "id": ROOM, "name": "lounge", "communityId": "comm", "type": "VOICE", "position": 0,
        "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })];
    let capabilities = |timed_out_until: Option<&str>| {
        json!({ "communityId": "comm", "channels": [{
            "channelId": ROOM, "view": true, "post": true, "attach": true, "react": true,
            "threadReply": true, "connect": true, "speak": true, "video": true, "share": true,
            "managePermissions": false, "postingRoleNames": [],
            "pin": true, "deleteAny": true, "seeRemoved": true, "restricted": false,
            "timedOutUntil": timed_out_until,
        }] })
    };
    *rig.backend.capabilities.lock().unwrap() = Some(capabilities(None));
    let mut rig = rig.signed_in().await;
    rig.core.channels("comm".into());
    rig.settle().await;
    rig.core.join_voice(ROOM.into()).await.unwrap();
    rig.settle().await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    let mut muted = report(VoiceStatus::Connected, vec![seen("me")]);
    muted.local.may_speak = false;
    rig.core.ingest_media(CALL, muted);
    assert_eq!(rig.core.voice_timed_out_until_ms(), None);
    rig.settle().await;

    *rig.backend.capabilities.lock().unwrap() =
        Some(capabilities(Some("2026-11-11T12:00:00.000Z")));
    rig.core.ingest(event(
        "userTimedOut",
        json!({
            "communityId": "comm", "userId": "me", "moderatorId": "ada", "reason": null,
            "durationSeconds": 60, "expiresAt": "2026-11-11T12:00:00.000Z",
        }),
    ));
    let events = rig.settle().await;
    assert!(rig.core.voice_timed_out_until_ms().is_some());
    assert!(
        events.contains(&CoreEvent::ViewChanged {
            view: ViewKey::Voice
        }),
        "{events:?}"
    );
}

#[tokio::test]
async fn each_join_is_a_new_call_and_the_last_ones_reports_are_ignored() {
    let rig = in_call(&["me"]).await;
    rig.core.leave_voice().await.unwrap();
    rig.core.join_voice(ROOM.into()).await.unwrap();
    assert_eq!(*rig.media.last_call.lock().unwrap(), CALL + 1);
    // The first call's engine says goodbye after the second began.
    rig.core.ingest_media(CALL, VoiceView::default());
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
    rig.core
        .ingest_media(CALL + 1, report(VoiceStatus::Connected, vec![seen("me")]));
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
}

#[tokio::test]
async fn a_lost_session_ends_the_call_in_the_engine() {
    let mut rig = in_call(&["me"]).await;
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::AuthLost { reason: None });
    rig.settle().await;
    assert!(media_calls(&rig).contains(&"disconnect".to_owned()));
    assert_eq!(rig.core.voice(), VoiceView::default());
}

#[tokio::test]
async fn leaving_while_the_room_is_still_connecting_ends_what_the_join_started() {
    let mut rig = Rig::with_media().signed_in().await;
    *rig.backend.voice_users.lock().unwrap() = vec![presence("me")];
    *rig.media.leave_during_connect.lock().unwrap() = true;
    let joined = rig.core.join_voice(ROOM.into()).await;
    assert!(joined.is_err(), "{joined:?}");
    rig.settle().await;
    assert_eq!(rig.core.voice().status, VoiceStatus::Disconnected);
    assert_eq!(rig.core.voice().channel_id, None);
    // The join finished after the leave: the engine hears it's over, and the server never heard
    // of the join (it stops before announcing itself), only of the leave.
    assert_eq!(
        media_calls(&rig).last().map(String::as_str),
        Some("disconnect")
    );
    assert_eq!(voice_calls(&rig), ["leave"]);
}

// Camera and screen share.

fn share(audio: bool) -> semaphore_core::model::ScreenShareRequest {
    semaphore_core::model::ScreenShareRequest {
        audio,
        ..Default::default()
    }
}

fn local(rig: &Rig) -> LocalMediaView {
    rig.core.voice().local
}

fn failed(message: &str) -> LocalShare {
    LocalShare::Failed {
        message: message.into(),
    }
}

/// An engine report saying what it sends and what the room allows.
fn sending(camera: bool, screen: bool) -> VoiceView {
    let on = |yes: bool| if yes { LocalShare::On } else { LocalShare::Off };
    VoiceView {
        local: LocalMediaView {
            camera: on(camera),
            screen: on(screen),
            may_camera: true,
            may_share: true,
            may_speak: true,
            ..LocalMediaView::default()
        },
        ..report(VoiceStatus::Connected, vec![seen("me")])
    }
}

#[tokio::test]
async fn the_camera_starts_and_stops_through_the_engine() {
    let rig = in_call(&["me"]).await;
    rig.media.calls.lock().unwrap().clear();
    rig.core.set_camera(true).await.unwrap();
    assert_eq!(local(&rig).camera, LocalShare::On);
    rig.core.set_camera(false).await.unwrap();
    assert_eq!(local(&rig).camera, LocalShare::Off);
    assert_eq!(media_calls(&rig), ["camera true", "camera false"]);
}

#[tokio::test]
async fn a_screen_share_starts_with_its_audio_and_stops_with_it() {
    let rig = in_call(&["me"]).await;
    rig.media.calls.lock().unwrap().clear();
    rig.core.start_screen_share(share(true)).await.unwrap();
    let shown = local(&rig);
    assert_eq!(
        (shown.screen, shown.screen_audio),
        (LocalShare::On, LocalShare::On)
    );
    rig.core.stop_screen_share().await.unwrap();
    let shown = local(&rig);
    assert_eq!(
        (shown.screen, shown.screen_audio),
        (LocalShare::Off, LocalShare::Off)
    );
    assert_eq!(
        media_calls(&rig),
        ["screen picker P1080 60 audio true", "screen stop"]
    );
}

#[tokio::test]
async fn a_share_without_audio_leaves_the_audio_off() {
    let rig = in_call(&["me"]).await;
    rig.core.start_screen_share(share(false)).await.unwrap();
    assert_eq!(local(&rig).screen_audio, LocalShare::Off);
}

#[tokio::test]
async fn audio_that_fails_leaves_the_screen_shared() {
    let rig = in_call(&["me"]).await;
    *rig.media.screen_audio_fails.lock().unwrap() = Some("PipeWire isn't running".into());
    rig.core.start_screen_share(share(true)).await.unwrap();
    let shown = local(&rig);
    assert_eq!(shown.screen, LocalShare::On);
    assert_eq!(shown.screen_audio, failed("PipeWire isn't running"));
}

#[tokio::test]
async fn a_failed_camera_shows_why_and_can_be_retried() {
    let rig = in_call(&["me"]).await;
    *rig.media.camera_fails.lock().unwrap() = Some("the camera is busy".into());
    assert!(rig.core.set_camera(true).await.is_err());
    assert_eq!(local(&rig).camera, failed("the camera is busy"));
    rig.core.set_camera(true).await.unwrap();
    assert_eq!(local(&rig).camera, LocalShare::On);
}

#[tokio::test]
async fn a_cancelled_picker_shows_why_and_can_be_retried() {
    let rig = in_call(&["me"]).await;
    *rig.media.screen_fails.lock().unwrap() = Some("the picker was cancelled".into());
    assert!(rig.core.start_screen_share(share(true)).await.is_err());
    let shown = local(&rig);
    assert_eq!(shown.screen, failed("the picker was cancelled"));
    assert_eq!(shown.screen_audio, LocalShare::Off);
    rig.core.start_screen_share(share(true)).await.unwrap();
    assert_eq!(local(&rig).screen, LocalShare::On);
}

#[tokio::test]
async fn neither_starts_outside_a_call() {
    let rig = Rig::with_media().signed_in().await;
    assert!(rig.core.set_camera(true).await.is_err());
    assert!(rig.core.start_screen_share(share(true)).await.is_err());
    assert_eq!(local(&rig), LocalMediaView::default());
    assert!(
        !media_calls(&rig)
            .iter()
            .any(|call| call.starts_with("camera") || call.starts_with("screen"))
    );
}

#[tokio::test]
async fn leaving_ends_both() {
    let mut rig = in_call(&["me"]).await;
    rig.core.set_camera(true).await.unwrap();
    rig.core.start_screen_share(share(true)).await.unwrap();
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    assert_eq!(local(&rig), LocalMediaView::default());
    // The engine stops both when it leaves the room.
    assert_eq!(
        media_calls(&rig).last().map(String::as_str),
        Some("disconnect")
    );
}

#[tokio::test]
async fn signing_out_ends_both() {
    let mut rig = in_call(&["me"]).await;
    rig.core.set_camera(true).await.unwrap();
    rig.core.start_screen_share(share(true)).await.unwrap();
    rig.core.sign_out().await.unwrap();
    rig.settle().await;
    assert_eq!(local(&rig), LocalMediaView::default());
    assert!(media_calls(&rig).contains(&"disconnect".to_owned()));
}

#[tokio::test]
async fn the_next_call_starts_with_nothing_shared() {
    let mut rig = in_call(&["me"]).await;
    rig.core.set_camera(true).await.unwrap();
    // The engine drops the call on its own.
    rig.core.ingest_media(CALL, sending(true, false));
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Disconnected, Vec::new()));
    rig.settle().await;
    assert_eq!(local(&rig), LocalMediaView::default());
    rig.core.join_voice(ROOM.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(local(&rig).camera, LocalShare::Off);
}

#[tokio::test]
async fn a_share_that_ends_on_its_own_turns_off() {
    let rig = in_call(&["me"]).await;
    rig.core.start_screen_share(share(true)).await.unwrap();
    rig.core.ingest_media(CALL, sending(false, true));
    assert_eq!(local(&rig).screen, LocalShare::On);
    // The shared window closed.
    rig.core.ingest_media(CALL, sending(false, false));
    let shown = local(&rig);
    assert_eq!(
        (shown.screen, shown.screen_audio),
        (LocalShare::Off, LocalShare::Off)
    );
}

#[tokio::test]
async fn a_camera_the_engine_takes_away_turns_off_and_says_why() {
    let rig = in_call(&["me"]).await;
    rig.core.set_camera(true).await.unwrap();
    rig.core.ingest_media(CALL, sending(true, false));
    let mut lost = sending(false, false);
    lost.local.camera = failed("the camera was not published again");
    rig.core.ingest_media(CALL, lost);
    assert_eq!(
        local(&rig).camera,
        failed("the camera was not published again")
    );
}

#[tokio::test]
async fn a_report_from_before_a_start_finished_does_not_undo_it() {
    let rig = in_call(&["me"]).await;
    rig.core.ingest_media(CALL, sending(false, false));
    rig.core.set_camera(true).await.unwrap();
    // Sent before the camera was published; it only ever said Off.
    rig.core.ingest_media(
        CALL,
        VoiceView {
            muted: true,
            ..sending(false, false)
        },
    );
    assert_eq!(local(&rig).camera, LocalShare::On);
}

/// Starts the camera with the engine holding it, and hands back the start and its release.
async fn held_camera(
    rig: &Rig,
) -> (
    tokio::task::JoinHandle<Result<(), CoreError>>,
    tokio::sync::oneshot::Sender<()>,
) {
    let (release, hold) = tokio::sync::oneshot::channel();
    *rig.media.hold_camera.lock().unwrap() = Some(hold);
    let core = rig.core.clone();
    let start = tokio::spawn(async move { core.set_camera(true).await });
    while local(rig).camera != LocalShare::Starting {
        tokio::task::yield_now().await;
    }
    (start, release)
}

fn lost(message: &str) -> VoiceView {
    let mut view = sending(false, false);
    view.local.camera = failed(message);
    view
}

#[tokio::test]
async fn a_camera_lost_while_it_is_starting_is_not_shown_on() {
    let rig = in_call(&["me"]).await;
    rig.core.ingest_media(CALL, sending(false, false));
    let (start, release) = held_camera(&rig).await;
    rig.core
        .ingest_media(CALL, lost("the camera was not published again"));
    assert_eq!(local(&rig).camera, LocalShare::Starting);
    release.send(()).unwrap();
    start.await.unwrap().unwrap();
    assert_eq!(
        local(&rig).camera,
        failed("the camera was not published again")
    );
}

#[tokio::test]
async fn a_camera_published_again_before_the_start_returns_is_on() {
    let rig = in_call(&["me"]).await;
    let (start, release) = held_camera(&rig).await;
    rig.core
        .ingest_media(CALL, lost("the camera was not published again"));
    rig.core.ingest_media(CALL, sending(true, false));
    release.send(()).unwrap();
    start.await.unwrap().unwrap();
    assert_eq!(local(&rig).camera, LocalShare::On);
}

#[tokio::test]
async fn a_camera_loss_is_taken_though_it_was_never_reported_on() {
    let rig = in_call(&["me"]).await;
    rig.core.set_camera(true).await.unwrap();
    rig.core
        .ingest_media(CALL, lost("the camera was not published again"));
    assert_eq!(
        local(&rig).camera,
        failed("the camera was not published again")
    );
}

#[tokio::test]
async fn an_old_camera_failure_does_not_undo_a_new_attempt() {
    let rig = in_call(&["me"]).await;
    rig.core.set_camera(true).await.unwrap();
    let old = lost("the camera was not published again");
    rig.core.ingest_media(CALL, old.clone());
    let (start, release) = held_camera(&rig).await;
    // Sent before the engine heard of the new attempt.
    rig.core.ingest_media(
        CALL,
        VoiceView {
            muted: true,
            ..old.clone()
        },
    );
    release.send(()).unwrap();
    start.await.unwrap().unwrap();
    assert_eq!(local(&rig).camera, LocalShare::On);
    rig.core.ingest_media(CALL, old);
    assert_eq!(local(&rig).camera, LocalShare::On);
}

#[tokio::test]
async fn a_withdrawn_camera_right_coming_back_clears_the_failure() {
    let rig = in_call(&["me"]).await;
    rig.core.set_camera(true).await.unwrap();
    rig.core.ingest_media(CALL, sending(true, false));
    let mut withdrawn = lost(CAMERA_NOT_ALLOWED);
    withdrawn.local.may_camera = false;
    rig.core.ingest_media(CALL, withdrawn);
    assert_eq!(local(&rig).camera, failed(CAMERA_NOT_ALLOWED));
    let mut back = lost(CAMERA_NOT_ALLOWED);
    back.local.may_camera = true;
    rig.core.ingest_media(CALL, back);
    assert_eq!(local(&rig).camera, LocalShare::Off);
}

#[tokio::test]
async fn other_camera_failures_stay_when_the_right_comes_back() {
    let rig = in_call(&["me"]).await;
    rig.core.set_camera(true).await.unwrap();
    rig.core.ingest_media(CALL, sending(true, false));
    let mut gone = lost("the camera was not published again");
    gone.local.may_camera = false;
    rig.core.ingest_media(CALL, gone);
    rig.core.ingest_media(CALL, sending(false, false));
    assert_eq!(
        local(&rig).camera,
        failed("the camera was not published again")
    );
}

/// An engine report of a share it took away, saying why.
fn lost_share(message: &str) -> VoiceView {
    let mut view = sending(false, false);
    view.local.screen = failed(message);
    view
}

#[tokio::test]
async fn a_share_the_engine_takes_away_turns_off_with_its_audio_and_says_why() {
    for reported_on in [true, false] {
        let rig = in_call(&["me"]).await;
        rig.core.start_screen_share(share(true)).await.unwrap();
        if reported_on {
            rig.core.ingest_media(CALL, sending(false, true));
        }
        let mut withdrawn = lost_share(SCREEN_NOT_ALLOWED);
        withdrawn.local.may_share = false;
        rig.core.ingest_media(CALL, withdrawn);
        let shown = local(&rig);
        assert_eq!(shown.screen, failed(SCREEN_NOT_ALLOWED));
        assert_eq!(shown.screen_audio, LocalShare::Off);
        // The right is back: the reason goes, the share stays off.
        rig.core.ingest_media(CALL, lost_share(SCREEN_NOT_ALLOWED));
        assert_eq!(local(&rig).screen, LocalShare::Off);
    }
}

#[tokio::test]
async fn a_share_lost_while_it_is_starting_is_not_shown_on() {
    let rig = in_call(&["me"]).await;
    let (release, hold) = tokio::sync::oneshot::channel();
    *rig.media.hold_screen.lock().unwrap() = Some(hold);
    let core = rig.core.clone();
    let start = tokio::spawn(async move { core.start_screen_share(share(true)).await });
    while local(&rig).screen != LocalShare::Starting {
        tokio::task::yield_now().await;
    }
    let why = "the screen was not published again";
    rig.core.ingest_media(CALL, lost_share(why));
    release.send(()).unwrap();
    start.await.unwrap().unwrap();
    let shown = local(&rig);
    assert_eq!(
        (shown.screen, shown.screen_audio),
        (failed(why), LocalShare::Off)
    );
}

#[tokio::test]
async fn share_audio_that_fails_after_the_start_says_so() {
    let rig = in_call(&["me"]).await;
    rig.core.start_screen_share(share(true)).await.unwrap();
    let mut report = sending(false, true);
    report.local.screen_audio = LocalShare::On;
    rig.core.ingest_media(CALL, report.clone());
    report.local.screen_audio = failed("the call refused it");
    rig.core.ingest_media(CALL, report);
    let shown = local(&rig);
    assert_eq!(shown.screen, LocalShare::On);
    assert_eq!(shown.screen_audio, failed("the call refused it"));
}

/// The audio is published behind the start's back, so its refusal can be reported first.
#[tokio::test]
async fn share_audio_refused_while_the_share_is_starting_says_so() {
    let rig = in_call(&["me"]).await;
    let (release, hold) = tokio::sync::oneshot::channel();
    *rig.media.hold_screen.lock().unwrap() = Some(hold);
    let core = rig.core.clone();
    let start = tokio::spawn(async move { core.start_screen_share(share(true)).await });
    while local(&rig).screen != LocalShare::Starting {
        tokio::task::yield_now().await;
    }
    let mut report = sending(false, true);
    report.local.screen_audio = failed("the call refused it");
    rig.core.ingest_media(CALL, report);
    release.send(()).unwrap();
    start.await.unwrap().unwrap();
    let shown = local(&rig);
    assert_eq!(shown.screen, LocalShare::On);
    assert_eq!(shown.screen_audio, failed("the call refused it"));
}

#[tokio::test]
async fn what_the_room_allows_comes_from_the_engine() {
    let rig = in_call(&["me"]).await;
    assert!(!local(&rig).may_camera && !local(&rig).may_share);
    rig.core.ingest_media(CALL, sending(false, false));
    assert!(local(&rig).may_camera && local(&rig).may_share);
}

#[tokio::test]
async fn a_share_that_finishes_starting_after_leaving_changes_nothing() {
    let rig = in_call(&["me"]).await;
    let (release, hold) = tokio::sync::oneshot::channel();
    *rig.media.hold_screen.lock().unwrap() = Some(hold);
    let core = rig.core.clone();
    let start = tokio::spawn(async move { core.start_screen_share(share(true)).await });
    // The picker is open.
    while local(&rig).screen != LocalShare::Starting {
        tokio::task::yield_now().await;
    }
    rig.core.leave_voice().await.unwrap();
    release.send(()).unwrap();
    assert!(start.await.unwrap().is_err());
    assert_eq!(local(&rig), LocalMediaView::default());
}

/// A rejoin whose token the API refuses for good (access lost, 403; the channel gone, 404) ends
/// the call at once and stops the engine, as the web does, instead of "Reconnecting" for minutes
/// against a refusal that can't change.
#[tokio::test]
async fn a_rejoin_token_refused_for_good_ends_the_call_and_stops_the_engine() {
    for (status, code) in [(403, ErrorCode::Forbidden), (404, ErrorCode::NotFound)] {
        let mut rig = in_call(&["me"]).await;
        rig.core
            .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
        rig.core
            .ingest_media(CALL, report(VoiceStatus::Reconnecting, Vec::new()));
        *rig.backend.token_error.lock().unwrap() = Some(api_error(status, code, "no access"));

        // `Unavailable`, so the engine stops before connecting again with its old token.
        assert!(
            matches!(
                rig.core.voice_token().await,
                Err(CoreError::Unavailable { .. })
            ),
            "{status}"
        );
        rig.settle().await;

        let voice = rig.core.voice();
        assert_eq!(voice.status, VoiceStatus::Disconnected, "{status}");
        let ended = voice.ended.expect("the call says how it ended");
        assert!(ended.while_reconnecting, "{status}");
        // Core knows why better than the engine: access lost, or the channel is gone.
        assert_eq!(
            ended.reason,
            if status == 403 {
                VoiceEndReason::AccessLost
            } else {
                VoiceEndReason::ChannelNotFound
            },
            "{status}"
        );
        assert_eq!(ended.error.as_deref(), Some("no access"), "{status}");
        assert!(
            media_calls(&rig).contains(&"disconnect".to_owned()),
            "the engine stops rejoining ({status})"
        );
        assert!(voice_calls(&rig).contains(&"leave".to_owned()), "{status}");
        assert!(matches!(
            rig.core.voice_token().await,
            Err(CoreError::Unavailable { .. })
        ));
    }
}

/// A passing failure is the engine's to retry, and the call stays: the server down, a 5xx, a
/// rate limit, and a 404 or 403 that a proxy wrote rather than the API (Traefik answers
/// `404 page not found` while a restarting backend has no ready endpoint), as the web counts only
/// the API's own body.
#[tokio::test]
async fn a_rejoin_token_that_fails_for_now_leaves_the_call_rejoining() {
    let passing = [
        unparsed_error(0, "connection refused"),
        api_error(500, ErrorCode::Internal, "boom"),
        api_error(503, ErrorCode::Unavailable, "try later"),
        api_error(429, ErrorCode::RateLimited, "slow down"),
        unparsed_error(404, "404 page not found"),
        unparsed_error(403, "<html>Forbidden</html>"),
        unparsed_error(503, "no available server"),
    ];
    for error in passing {
        let what = format!("{} {}", error.status, error.message);
        let mut rig = in_call(&["me"]).await;
        rig.core
            .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
        rig.core
            .ingest_media(CALL, report(VoiceStatus::Reconnecting, Vec::new()));
        *rig.backend.token_error.lock().unwrap() = Some(error);

        assert!(
            matches!(rig.core.voice_token().await, Err(CoreError::Server { .. })),
            "{what}: the engine keeps trying"
        );
        rig.settle().await;

        assert_eq!(rig.core.voice().status, VoiceStatus::Reconnecting, "{what}");
        assert!(
            !media_calls(&rig).contains(&"disconnect".to_owned()),
            "{what}"
        );
    }
}

/// The engine hears the network as core knows it, and a wake from sleep, so a rejoin waits while
/// offline and tries at once when the network is back (the web listens to `online` and to wake).
#[tokio::test]
async fn the_engine_hears_the_network_and_waking() {
    let rig = in_call(&["me"]).await;
    rig.core
        .network_changed(semaphore_core::NetworkState::Unavailable);
    rig.core
        .network_changed(semaphore_core::NetworkState::Available);
    rig.core.suspend();
    rig.core.resume();
    assert_eq!(*rig.media.connectivity.lock().unwrap(), [false, true, true]);
}

/// Two threads can tell the engine about the network (a wake and the platform's callback). What
/// reaches it last must be what's true now, or a rejoin waits for a network that is there.
#[tokio::test]
async fn an_older_word_on_the_network_never_reaches_the_engine_after_a_newer_one() {
    use semaphore_core::NetworkState::{Available, Unavailable};
    let rig = in_call(&["me"]).await;
    let (entered, at_the_engine) = std::sync::mpsc::channel();
    let (release, held) = std::sync::mpsc::channel();
    *rig.media.hold_connectivity.lock().unwrap() = Some((entered, held));
    std::thread::scope(|scope| {
        let core = &rig.core;
        scope.spawn(move || core.network_changed(Unavailable));
        at_the_engine.recv().unwrap();
        let (done, newer) = std::sync::mpsc::channel();
        scope.spawn(move || {
            core.network_changed(Available);
            // Waiting its turn, it gets here after the other end has stopped listening.
            let _ = done.send(());
        });
        // It waits its turn; unordered, it would be done well within this.
        let _ = newer.recv_timeout(std::time::Duration::from_millis(500));
        release.send(()).unwrap();
    });
    assert_eq!(*rig.media.connectivity.lock().unwrap(), [false, true]);
}

#[tokio::test]
async fn a_voice_rooms_people_are_loading_or_failed_rather_than_nobody() {
    let rig = Rig::new().signed_in().await;
    assert!(matches!(
        rig.core.voice_people_state("vc"),
        LoadState::Loading
    ));
    *rig.backend.voice_presence_error.lock().unwrap() =
        Some(api_error(500, ErrorCode::Internal, "offline"));
    rig.core.voice_prejoin("c".into(), "vc".into());
    rig.core.run_until_idle().await;
    assert!(matches!(
        rig.core.voice_people_state("vc"),
        LoadState::Failed { .. }
    ));
    *rig.backend.voice_presence_error.lock().unwrap() = None;
    rig.core.retry_failed();
    rig.core.voice_prejoin("c".into(), "vc".into());
    rig.core.run_until_idle().await;
    assert!(matches!(
        rig.core.voice_people_state("vc"),
        LoadState::Ready
    ));
}

#[tokio::test]
async fn a_communitys_banner_comes_from_the_list_already_read() {
    let rig = Rig::new();
    *rig.backend.community_banner.lock().unwrap() = Some("file-banner".into());
    let rig = rig.signed_in().await;
    rig.core.communities();
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.core.community_banner("comm").as_deref(),
        Some("file-banner")
    );
    assert_eq!(rig.core.community_banner("other"), None);
}

// Calls that end, or are replaced, while something of theirs is still on its way.

/// Starts the camera (or a share) and holds it there; the sender lets it finish.
async fn starting(
    rig: &Rig,
    camera: bool,
) -> (
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<Result<(), CoreError>>,
) {
    let (release, hold) = tokio::sync::oneshot::channel();
    let slot = if camera {
        &rig.media.hold_camera
    } else {
        &rig.media.hold_screen
    };
    *slot.lock().unwrap() = Some(hold);
    let core = rig.core.clone();
    let start = tokio::spawn(async move {
        if camera {
            core.set_camera(true).await
        } else {
            core.start_screen_share(share(true)).await
        }
    });
    let asked = if camera { "camera true" } else { "screen " };
    while !media_calls(rig).iter().any(|c| c.starts_with(asked)) {
        tokio::task::yield_now().await;
    }
    (release, start)
}

#[tokio::test]
async fn a_start_that_outlives_its_call_is_stopped_in_the_engine() {
    for (camera, stop) in [(true, "camera false"), (false, "screen stop")] {
        let rig = in_call(&["me"]).await;
        let (release, start) = starting(&rig, camera).await;
        rig.core.leave_voice().await.unwrap();
        release.send(()).unwrap();
        assert!(start.await.unwrap().is_err());
        assert_eq!(media_calls(&rig).last().map(String::as_str), Some(stop));
    }
}

#[tokio::test]
async fn a_start_that_outlives_a_move_is_stopped_in_the_engine() {
    for (camera, stop) in [(true, "camera false"), (false, "screen stop")] {
        let rig = in_call(&["me"]).await;
        let (release, start) = starting(&rig, camera).await;
        rig.core.join_voice("another".into()).await.unwrap();
        release.send(()).unwrap();
        assert!(start.await.unwrap().is_err());
        assert_eq!(media_calls(&rig).last().map(String::as_str), Some(stop));
    }
}

#[tokio::test]
async fn an_old_start_does_not_stop_what_the_next_call_shares() {
    let rig = in_call(&["me"]).await;
    let (release, start) = starting(&rig, true).await;
    rig.core.join_voice("another".into()).await.unwrap();
    rig.core.set_camera(true).await.unwrap();
    release.send(()).unwrap();
    assert!(start.await.unwrap().is_err());
    assert!(!media_calls(&rig).contains(&"camera false".to_owned()));
    assert_eq!(local(&rig).camera, LocalShare::On);
}

/// What the engine reports of a mic the room muted: a moderator, or lost permission.
fn room_muted() -> VoiceView {
    VoiceView {
        muted: true,
        server_muted: true,
        ..report(VoiceStatus::Connected, vec![seen("me")])
    }
}

#[tokio::test]
async fn an_ending_carries_a_mute_the_room_applied() {
    let rig = in_call(&["me"]).await;
    rig.core.ingest_media(CALL, room_muted());
    // The rejoin has no room, so lists nobody; the mute is still the engine's.
    rig.core.ingest_media(
        CALL,
        VoiceView {
            status: VoiceStatus::Reconnecting,
            participants: Vec::new(),
            ..room_muted()
        },
    );
    rig.core.ingest_media(CALL, an_ending());
    let ended = rig.core.voice().ended.expect("ended");
    assert!(
        ended.options.room_muted,
        "Retry joins muted, as the mic showed"
    );
    assert!(!ended.options.muted, "but not as the user's own mute");
}

#[tokio::test]
async fn retrying_after_a_rooms_mute_gives_it_to_the_engine_as_the_rooms() {
    let mut rig = in_call(&["me"]).await;
    rig.core.ingest_media(CALL, room_muted());
    rig.core.ingest_media(CALL, an_ending());
    let options = rig.core.voice().ended.expect("ended").options;
    rig.settle().await;
    rig.media.calls.lock().unwrap().clear();
    rig.core
        .join_voice_with(ROOM.into(), options)
        .await
        .unwrap();
    rig.settle().await;
    assert_eq!(
        media_calls(&rig),
        [
            "deafened false",
            "muted false",
            "room muted",
            "connect ws://livekit token-2"
        ]
    );
    assert!(!rig.core.voice().muted);
}

#[tokio::test]
async fn an_unmute_after_the_rooms_mute_is_what_an_ending_carries() {
    let rig = in_call(&["me"]).await;
    rig.core.ingest_media(CALL, room_muted());
    rig.core.set_muted(false).await.unwrap();
    rig.core.ingest_media(CALL, an_ending());
    assert!(!rig.core.voice().ended.expect("ended").options.muted);
}

/// In push to talk the mic reads muted whenever the key is up. Retrying muted would leave the key
/// dead.
#[tokio::test]
async fn an_ending_with_the_talk_key_up_does_not_join_muted() {
    let rig = in_call(&["me"]).await;
    rig.core.ingest_media(
        CALL,
        VoiceView {
            muted: true,
            ..report(VoiceStatus::Connected, vec![seen("me")])
        },
    );
    rig.core.ingest_media(CALL, an_ending());
    assert!(!rig.core.voice().ended.expect("ended").options.muted);
}

#[tokio::test]
async fn ending_one_call_leaves_the_next_one_alone() {
    let mut rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Reconnecting, Vec::new()));
    *rig.backend.token_error.lock().unwrap() =
        Some(api_error(403, ErrorCode::Forbidden, "no access"));
    // Ends the call, and queues the engine's disconnect.
    assert!(rig.core.voice_token().await.is_err());
    *rig.backend.token_error.lock().unwrap() = None;
    rig.core.join_voice("another".into()).await.unwrap();
    rig.media.calls.lock().unwrap().clear();
    rig.settle().await;
    assert!(!media_calls(&rig).contains(&"disconnect".to_owned()));
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
}

/// The engine stays in the old call until `connect`: an unmute or undeafen for the next one,
/// asked with the join or while it waits on the server, must not open the mic in the old one.
#[tokio::test]
async fn nothing_opens_in_the_old_call_while_the_next_join_waits() {
    let rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    rig.core.set_deafened(true).await.unwrap();
    rig.media.calls.lock().unwrap().clear();
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.token_gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let join = tokio::spawn(async move {
        let options = VoiceJoinOptions::default();
        core.join_voice_with("another".into(), options).await
    });
    while rig.core.voice().status != VoiceStatus::Connecting {
        tokio::task::yield_now().await;
    }
    rig.core.set_muted(false).await.unwrap();
    rig.core.set_deafened(false).await.unwrap();
    assert_eq!(media_calls(&rig), [] as [&str; 0]);
    rig.core.set_muted(true).await.unwrap();
    rig.core.set_muted(false).await.unwrap();
    assert_eq!(media_calls(&rig), ["muted true"], "a mute goes at once");
    release.send(()).unwrap();
    join.await.unwrap().unwrap();
    let calls = media_calls(&rig);
    assert_eq!(calls[1..3], ["deafened false", "muted false"]);
    assert!(calls[3].starts_with("connect "), "{calls:?}");
}

/// Deafening while the join waits for its token: the call starts deafened with the user's own mute
/// apart from it, and unmuting meanwhile shows no open mic.
#[tokio::test]
async fn deafening_while_a_join_waits_for_its_token_keeps_the_mic_shut() {
    let mut rig = Rig::with_media().signed_in().await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.token_gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.join_voice(ROOM.into()).await });
    while rig.core.voice().status != VoiceStatus::Connecting {
        tokio::task::yield_now().await;
    }
    rig.core.set_deafened(true).await.unwrap();
    rig.core.set_muted(false).await.unwrap();
    assert!(rig.core.voice().muted, "deafened shows muted");
    rig.media.calls.lock().unwrap().clear();
    release.send(()).unwrap();
    join.await.unwrap().unwrap();
    rig.settle().await;
    assert_eq!(
        media_calls(&rig)[..2],
        ["deafened true", "muted false"],
        "handed over together: the engine keeps a deafened mic shut"
    );
}

/// A press while the join hands the engine its starting mic reaches the engine after it.
#[tokio::test]
async fn a_mute_pressed_while_a_join_hands_over_the_mic_is_not_overwritten() {
    let rig = Rig::with_media().signed_in().await;
    let core = rig.core.clone();
    let (done, pressed) = std::sync::mpsc::channel();
    *rig.media.on_deafen.lock().unwrap() = Some(Box::new(move || {
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap();
            runtime.block_on(core.set_muted(true)).unwrap();
            done.send(()).unwrap();
        });
        // Long enough for a press that nothing holds back.
        std::thread::sleep(std::time::Duration::from_millis(300));
    }));
    rig.core.join_voice(ROOM.into()).await.unwrap();
    pressed.recv().unwrap();
    let calls = media_calls(&rig);
    let last = calls.iter().rfind(|call| call.starts_with("muted"));
    assert_eq!(last.map(String::as_str), Some("muted true"), "{calls:?}");
}

/// Ends the call muted by the room, with the user deafened or not.
async fn ended_muted_by_the_room(deafened: bool) -> (Rig, VoiceJoinOptions) {
    let mut rig = in_call(&["me"]).await;
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    if deafened {
        rig.core.set_deafened(true).await.unwrap();
    }
    rig.core.ingest_media(CALL, room_muted());
    rig.core.ingest_media(CALL, an_ending());
    let options = rig.core.voice().ended.expect("ended").options;
    rig.settle().await;
    rig.media.calls.lock().unwrap().clear();
    (rig, options)
}

#[tokio::test]
async fn a_deafened_retry_keeps_the_rooms_mute_apart_from_the_users_own() {
    let (mut rig, options) = ended_muted_by_the_room(true).await;
    assert_eq!(
        options,
        VoiceJoinOptions {
            muted: false,
            deafened: true,
            room_muted: true,
        }
    );
    rig.core
        .join_voice_with(ROOM.into(), options)
        .await
        .unwrap();
    rig.settle().await;
    assert_eq!(
        media_calls(&rig)[1..4],
        ["deafened true", "muted false", "room muted"]
    );
    assert!(rig.core.voice().muted, "shown shut while deafened");
}

#[tokio::test]
async fn an_unmute_during_a_retry_drops_the_rooms_mute() {
    let (rig, options) = ended_muted_by_the_room(false).await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.token_gate.lock().unwrap() = Some(gate);
    let core = rig.core.clone();
    let join = tokio::spawn(async move { core.join_voice_with(ROOM.into(), options).await });
    while rig.core.voice().status != VoiceStatus::Connecting {
        tokio::task::yield_now().await;
    }
    rig.core.set_muted(false).await.unwrap();
    release.send(()).unwrap();
    join.await.unwrap().unwrap();
    let calls = media_calls(&rig);
    assert!(!calls.contains(&"room muted".to_owned()), "{calls:?}");
}

/// LiveKit can drop us for a reason it names before the join has finished (answered on two
/// devices): that is an ending with its own words, not "Couldn't join voice", and has no Retry.
#[tokio::test]
async fn a_named_ending_while_joining_a_channel_says_why_the_call_ended() {
    let mut rig = Rig::with_media().signed_in().await;
    *rig.media.report_during_connect.lock().unwrap() = Some(VoiceView {
        status: VoiceStatus::Disconnected,
        error: Some("DuplicateIdentity".into()),
        ..VoiceView::default()
    });
    assert!(rig.core.join_voice(ROOM.into()).await.is_err());
    rig.settle().await;
    let ended = rig.core.voice().ended.expect("says why");
    assert_eq!(ended.reason, VoiceEndReason::DuplicateIdentity);
    assert!(!semaphore_core::model::call_ended_notice(ended.reason).retry);
    assert_eq!(rig.core.voice_diagnostics().last_failure, None);
    assert_eq!(voice_calls(&rig), ["join", "leave"]);
}

#[tokio::test]
async fn rights_are_known_once_the_connected_engine_reports() {
    let rig = in_call(&["me"]).await;
    assert!(!rig.core.voice().rights_known);
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Connected, vec![seen("me")]));
    assert!(rig.core.voice().rights_known);
    rig.core
        .ingest_media(CALL, report(VoiceStatus::Reconnecting, Vec::new()));
    assert!(!rig.core.voice().rights_known);
}

/// "Join muted": the mic is off from the start, before the engine says so.
#[tokio::test]
async fn the_mic_is_off_after_join_muted_before_the_engines_first_report() {
    let rig = Rig::with_media().signed_in().await;
    let options = VoiceJoinOptions {
        room_muted: true,
        ..VoiceJoinOptions::default()
    };
    rig.core
        .join_voice_with(ROOM.into(), options)
        .await
        .unwrap();
    assert!(rig.core.voice().mic_off);
    rig.core.set_muted(false).await.unwrap();
    assert!(!rig.core.voice().mic_off);
}

#[tokio::test]
async fn a_timeout_that_has_passed_is_not_reported() {
    let rig = Rig::with_media();
    *rig.backend.channels.lock().unwrap() = vec![json!({
        "id": ROOM, "name": "lounge", "communityId": "comm", "type": "VOICE", "position": 0,
        "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })];
    *rig.backend.capabilities.lock().unwrap() = Some(json!({ "communityId": "comm", "channels": [{
        "channelId": ROOM, "view": true, "post": true, "attach": true, "react": true,
        "threadReply": true, "connect": true, "speak": false, "video": true, "share": true,
        "managePermissions": false, "postingRoleNames": [],
        "pin": true, "deleteAny": true, "seeRemoved": true, "restricted": false,
        "timedOutUntil": "2026-11-11T12:00:00.000Z",
    }] }));
    let mut rig = rig.signed_in().await;
    rig.core.channels("comm".into());
    rig.settle().await;
    rig.core.join_voice(ROOM.into()).await.unwrap();
    rig.settle().await;
    let until = rig.core.voice_timed_out_until_ms().expect("runs");
    let now = rig.clock.0.load(Ordering::SeqCst);
    rig.clock.advance(until as u64 - now - 1);
    assert_eq!(rig.core.voice_timed_out_until_ms(), Some(until));
    rig.clock.advance(1);
    assert_eq!(rig.core.voice_timed_out_until_ms(), None);
}

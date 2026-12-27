//! This app keeping voices: what the server is told, again after every reconnect and until it
//! takes it, and who may be recorded meanwhile. Without a current list, or without the server's
//! yes, nobody.

mod common;

use common::*;
use semaphore_core::backend::BackendError;
use semaphore_core::model::{ReplayVoiceRules, VoiceStatus, VoiceView};
use semaphore_core::realtime::RealtimeEvent;
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::oneshot;

const VOICE: &str = "00000000-0000-4000-8000-000000000001";
const COMMUNITY: &str = "comm";

fn user(id: &str, allows: bool, records: bool) -> Value {
    json!({
        "id": id, "username": id, "displayName": format!("{id} name"), "avatarUrl": null,
        "joinedAt": "2026-09-22T18:00:00.000Z", "isDeafened": false, "isServerMuted": false,
        "recordsVoices": records, "voiceInReplays": allows,
    })
}

/// A user as an older server sends them.
fn old_user(id: &str) -> Value {
    let mut user = user(id, false, false);
    let fields = user.as_object_mut().unwrap();
    fields.remove("recordsVoices");
    fields.remove("voiceInReplays");
    user
}

fn changed(name: &str, user: Value) -> RealtimeEvent {
    event(
        name,
        json!({ "channelId": VOICE, "userId": user["id"], "user": user }),
    )
}

fn updated(id: &str, allows: bool) -> RealtimeEvent {
    changed("voiceChannelUserUpdated", user(id, allows, false))
}

fn refusal(status: u16) -> BackendError {
    BackendError {
        status,
        code: ErrorCode::Unknown("NO".into()),
        message: "not in this call".into(),
        retryable: false,
        retry_after_ms: None,
    }
}

async fn rig_in_call(users: Vec<Value>) -> Rig {
    let rig = Rig::with_media();
    rig.backend.channels.lock().unwrap().push(json!({
        "id": VOICE, "name": "v", "communityId": COMMUNITY, "type": "VOICE", "position": 1,
        "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    }));
    *rig.backend.voice_users.lock().unwrap() = users;
    let mut rig = rig.signed_in().await;
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    rig
}

async fn keeping(users: Vec<Value>) -> Rig {
    let mut rig = rig_in_call(users).await;
    rig.core.set_keeps_voices(true);
    rig.settle().await;
    rig
}

fn people(rig: &Rig) -> Vec<String> {
    rig.core.replay_voice_rules().people.into_iter().collect()
}

/// What the engine was last handed.
fn handed(rig: &Rig) -> ReplayVoiceRules {
    let rules = rig.media.replay_rules.lock().unwrap();
    rules.last().cloned().unwrap_or_default()
}

fn told(rig: &Rig) -> Vec<bool> {
    let told = rig.backend.replay_voices.lock().unwrap();
    assert!(told.iter().all(|(room, _)| room == VOICE));
    told.iter().map(|(_, recording)| *recording).collect()
}

async fn feed(rig: &mut Rig, event: RealtimeEvent) {
    rig.core.ingest(event);
    rig.settle().await;
}

async fn report(rig: &mut Rig, status: VoiceStatus) {
    let call = *rig.media.last_call.lock().unwrap();
    rig.report(
        call,
        VoiceView {
            status,
            ..VoiceView::default()
        },
    );
    rig.settle().await;
}

#[tokio::test(start_paused = true)]
async fn without_the_switch_the_server_hears_nothing_and_nobody_is_recorded() {
    let rig = rig_in_call(vec![user("ana", true, false)]).await;
    assert!(told(&rig).is_empty());
    assert!(people(&rig).is_empty() && handed(&rig).people.is_empty());
    assert!(!rig.core.replay_voice_rules().accepted);
}

#[tokio::test(start_paused = true)]
async fn the_server_is_told_and_only_those_who_allow_it_are_recorded() {
    let rig = keeping(vec![
        user(ME, true, false),
        user("ana", true, false),
        user("cam", false, false),
        old_user("old"),
    ])
    .await;
    assert_eq!(told(&rig), [true]);
    let rules = handed(&rig);
    assert!(rules.accepted);
    assert_eq!(rules.people.iter().collect::<Vec<_>>(), ["ana"]);
    assert_eq!(rules.left_out.iter().collect::<Vec<_>>(), ["cam", "old"]);
    assert_eq!(rules.refused.keys().collect::<Vec<_>>(), ["cam", "old"]);
    assert_eq!(rules.names["cam"], "cam name");
    assert_eq!(rules, rig.core.replay_voice_rules());
}

#[tokio::test(start_paused = true)]
async fn nobody_is_recorded_until_the_server_takes_it() {
    let mut rig = rig_in_call(vec![user("ana", true, false)]).await;
    let (answer, hold) = oneshot::channel();
    *rig.backend.hold_replay_voices.lock().unwrap() = Some(hold);
    rig.core.set_keeps_voices(true);
    let core = rig.core.clone();
    let sending = tokio::spawn(async move { core.run_until_idle().await });
    while told(&rig).is_empty() {
        tokio::task::yield_now().await;
    }
    assert!(people(&rig).is_empty() && !rig.core.replay_voice_rules().accepted);
    answer.send(()).unwrap();
    sending.await.unwrap();
    rig.settle().await;
    assert_eq!(people(&rig), ["ana"]);
}

#[tokio::test(start_paused = true)]
async fn a_409_is_tried_again_and_nobody_is_recorded_before_the_yes() {
    let mut rig = rig_in_call(vec![user("ana", true, false)]).await;
    rig.backend.replay_voice_errors.lock().unwrap().extend([
        refusal(409),
        refusal(409),
        refusal(503),
    ]);
    let began = tokio::time::Instant::now();
    rig.core.set_keeps_voices(true);
    rig.settle().await;
    assert_eq!(told(&rig), [true, true, true, true]);
    assert_eq!(began.elapsed(), Duration::from_secs(1 + 2 + 4));
    assert_eq!(handed(&rig).people.len(), 1);
    // Nobody was handed to the engine on the way.
    let rules = rig.media.replay_rules.lock().unwrap();
    assert!(rules.iter().all(|r| r.accepted || r.people.is_empty()));
}

#[tokio::test(start_paused = true)]
async fn every_reconnect_of_the_call_says_it_again() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    report(&mut rig, VoiceStatus::Reconnecting).await;
    assert!(people(&rig).is_empty() && handed(&rig).people.is_empty());
    assert_eq!(told(&rig), [true], "nothing is said from between rooms");
    report(&mut rig, VoiceStatus::Connected).await;
    assert_eq!(told(&rig), [true, true]);
    assert_eq!(people(&rig), ["ana"]);
}

#[tokio::test(start_paused = true)]
async fn after_the_socket_returns_the_list_is_read_again_before_anyone_is_recorded() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    feed(
        &mut rig,
        RealtimeEvent::Disconnected {
            reason: "gone".into(),
        },
    )
    .await;
    assert!(people(&rig).is_empty() && handed(&rig).people.is_empty());
    // Changed while we weren't told.
    *rig.backend.voice_users.lock().unwrap() =
        vec![user("ana", false, false), user("ben", true, false)];
    rig.core.ingest(connected());
    assert!(people(&rig).is_empty(), "the old list isn't used again");
    rig.core.ingest(subscribed());
    rig.settle().await;
    assert_eq!(told(&rig), [true, true]);
    assert_eq!(people(&rig), ["ben"]);
    assert!(handed(&rig).left_out.contains("ana"));
}

#[tokio::test(start_paused = true)]
async fn an_answer_from_before_a_reconnect_does_not_count() {
    let mut rig = rig_in_call(vec![user("ana", true, false)]).await;
    let (answer, hold) = oneshot::channel();
    *rig.backend.hold_replay_voices.lock().unwrap() = Some(hold);
    rig.core.set_keeps_voices(true);
    let core = rig.core.clone();
    let sending = tokio::spawn(async move { core.run_until_idle().await });
    while told(&rig).is_empty() {
        tokio::task::yield_now().await;
    }
    let call = *rig.media.last_call.lock().unwrap();
    for status in [VoiceStatus::Reconnecting, VoiceStatus::Connected] {
        rig.report(
            call,
            VoiceView {
                status,
                ..VoiceView::default()
            },
        );
    }
    // Refused from here on, so only the old yes could let anyone in.
    rig.backend
        .replay_voice_errors
        .lock()
        .unwrap()
        .extend([refusal(409), refusal(409)]);
    answer.send(()).unwrap();
    sending.await.unwrap();
    rig.settle().await;
    // The old yes didn't count: it was asked again, through both refusals.
    assert_eq!(told(&rig), [true, true, true, true]);
    assert_eq!(people(&rig), ["ana"]);
}

#[tokio::test(start_paused = true)]
async fn switching_a_permission_off_takes_them_out_at_once() {
    let mut rig = keeping(vec![user("ana", true, false), user("ben", true, false)]).await;
    feed(&mut rig, updated("ana", false)).await;
    let first = handed(&rig);
    assert_eq!(first.people.iter().collect::<Vec<_>>(), ["ben"]);
    assert!(first.left_out.contains("ana") && first.refused.contains_key("ana"));
    assert_eq!(people(&rig), ["ben"]);
    // On and off again is a new refusal: what was recorded in between goes too.
    feed(&mut rig, updated("ana", true)).await;
    assert_eq!(people(&rig), ["ana", "ben"]);
    assert!(handed(&rig).left_out.is_empty());
    assert_eq!(handed(&rig).refused["ana"], first.refused["ana"]);
    feed(&mut rig, updated("ana", false)).await;
    assert!(handed(&rig).refused["ana"] > first.refused["ana"]);
}

#[tokio::test(start_paused = true)]
async fn a_list_that_could_not_be_read_again_records_nobody() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    *rig.backend.voice_presence_error.lock().unwrap() = Some(refusal(503));
    rig.core.invalidate(&semaphore_core::cache::keys::scoped(
        semaphore_core::cache::keys::VOICE_PRESENCE,
        VOICE,
    ));
    rig.settle().await;
    assert!(people(&rig).is_empty() && handed(&rig).people.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_refusal_counts_while_the_call_is_reconnecting() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    report(&mut rig, VoiceStatus::Reconnecting).await;
    feed(&mut rig, updated("ana", false)).await;
    assert!(handed(&rig).left_out.contains("ana"));
    feed(&mut rig, updated("ana", true)).await;
    assert!(handed(&rig).left_out.contains("ana"), "a yes waits");
    report(&mut rig, VoiceStatus::Connected).await;
    assert!(handed(&rig).left_out.is_empty());
}

#[tokio::test(start_paused = true)]
async fn joining_and_leaving_change_the_list_and_leaving_is_no_refusal() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    feed(
        &mut rig,
        changed("voiceChannelUserJoined", user("ben", true, false)),
    )
    .await;
    assert_eq!(people(&rig), ["ana", "ben"]);
    feed(
        &mut rig,
        changed("voiceChannelUserLeft", user("ana", true, false)),
    )
    .await;
    assert_eq!(people(&rig), ["ben"]);
    assert!(handed(&rig).refused.is_empty() && handed(&rig).left_out.is_empty());
    assert_eq!(handed(&rig).names["ana"], "ana name");
}

#[tokio::test(start_paused = true)]
async fn a_mark_the_server_dropped_is_said_again() {
    let mut rig = keeping(vec![user(ME, true, false), user("ana", true, false)]).await;
    feed(
        &mut rig,
        changed("voiceChannelUserUpdated", user(ME, true, true)),
    )
    .await;
    assert_eq!(told(&rig), [true]);
    feed(
        &mut rig,
        changed("voiceChannelUserUpdated", user(ME, true, false)),
    )
    .await;
    assert_eq!(told(&rig), [true, true]);
}

#[tokio::test(start_paused = true)]
async fn switching_off_and_leaving_take_it_back() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    rig.core.set_keeps_voices(false);
    rig.settle().await;
    assert_eq!(told(&rig), [true, false]);
    assert!(people(&rig).is_empty() && handed(&rig).people.is_empty());

    rig.core.set_keeps_voices(true);
    rig.settle().await;
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    assert_eq!(told(&rig), [true, false, true, false]);
    assert!(handed(&rig).people.is_empty());
}

#[tokio::test(start_paused = true)]
async fn signing_out_takes_it_back_while_the_session_can() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    rig.core.sign_out().await.unwrap();
    rig.settle().await;
    assert_eq!(told(&rig), [true, false]);
    assert!(handed(&rig).people.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_call_the_engine_lost_takes_it_back_too() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    report(&mut rig, VoiceStatus::Disconnected).await;
    assert_eq!(told(&rig), [true, false]);
    assert!(handed(&rig).people.is_empty());
}

#[tokio::test(start_paused = true)]
async fn switched_off_while_refused_it_still_takes_back_and_stops_asking() {
    let mut rig = rig_in_call(vec![user("ana", true, false)]).await;
    rig.backend
        .replay_voice_errors
        .lock()
        .unwrap()
        .extend([refusal(409), refusal(409)]);
    rig.core.set_keeps_voices(true);
    let core = rig.core.clone();
    let sending = tokio::spawn(async move { core.run_until_idle().await });
    while told(&rig).len() < 2 {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let off = tokio::time::Instant::now();
    rig.core.set_keeps_voices(false);
    sending.await.unwrap();
    rig.settle().await;
    assert_eq!(told(&rig), [true, true, false]);
    assert!(
        off.elapsed() < Duration::from_secs(1),
        "no wait was sat out"
    );
    assert!(people(&rig).is_empty());
}

fn gone() -> RealtimeEvent {
    RealtimeEvent::Disconnected {
        reason: "gone".into(),
    }
}

/// Sends, without letting the driver run, until the request is out.
async fn sending_held(rig: &Rig) -> (oneshot::Sender<()>, tokio::task::JoinHandle<()>) {
    let (answer, hold) = oneshot::channel();
    *rig.backend.hold_replay_voices.lock().unwrap() = Some(hold);
    rig.core.set_keeps_voices(true);
    let core = rig.core.clone();
    let sending = tokio::spawn(async move {
        core.run_until_idle().await;
    });
    while told(rig).is_empty() {
        tokio::task::yield_now().await;
    }
    (answer, sending)
}

#[tokio::test(start_paused = true)]
async fn nobody_is_recorded_until_the_server_has_put_us_in_its_rooms() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    feed(&mut rig, gone()).await;
    feed(&mut rig, connected()).await;
    assert!(people(&rig).is_empty() && handed(&rig).people.is_empty());
    assert_eq!(told(&rig), [true]);
    feed(&mut rig, subscribed()).await;
    assert_eq!(people(&rig), ["ana"]);
}

#[tokio::test(start_paused = true)]
async fn the_first_time_in_the_rooms_the_list_is_read_again() {
    let mut rig = Rig::with_media();
    *rig.backend.voice_users.lock().unwrap() = vec![user("ana", true, false)];
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    feed(&mut rig, connected()).await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.core.set_keeps_voices(true);
    rig.settle().await;
    assert!(people(&rig).is_empty(), "not in the rooms yet");
    // Changed while nobody told us.
    *rig.backend.voice_users.lock().unwrap() = vec![user("ana", false, false)];
    feed(&mut rig, subscribed()).await;
    assert!(people(&rig).is_empty());
    assert!(handed(&rig).left_out.contains("ana"));
}

/// The call hears "recording", then "not recording", and only then does the yes arrive.
#[tokio::test(start_paused = true)]
async fn a_mark_dropped_before_the_answer_arrives_is_said_again() {
    let mut rig = rig_in_call(vec![user(ME, true, false), user("ana", true, false)]).await;
    let (answer, sending) = sending_held(&rig).await;
    for records in [true, false] {
        rig.core
            .ingest(changed("voiceChannelUserUpdated", user(ME, true, records)));
        tokio::task::yield_now().await;
    }
    answer.send(()).unwrap();
    sending.await.unwrap();
    rig.settle().await;
    assert_eq!(told(&rig), [true, true]);
}

#[tokio::test(start_paused = true)]
async fn a_no_followed_at_once_by_a_yes_still_reaches_the_engine() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    rig.core.ingest(updated("ana", false));
    rig.core.ingest(updated("ana", true));
    rig.settle().await;
    let rules = handed(&rig);
    assert!(rules.refused.contains_key("ana"));
    assert!(rules.left_out.is_empty());
    assert_eq!(people(&rig), ["ana"]);
}

#[tokio::test(start_paused = true)]
async fn who_is_missing_after_a_gap_counts_as_refusing() {
    let mut rig = keeping(vec![user("ana", true, false), user("ben", true, false)]).await;
    feed(&mut rig, gone()).await;
    assert!(handed(&rig).refused.is_empty(), "not before the new list");
    *rig.backend.voice_users.lock().unwrap() = vec![user("ben", true, false)];
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    let rules = handed(&rig);
    assert_eq!(rules.refused.keys().collect::<Vec<_>>(), ["ana"]);
    assert!(rules.left_out.contains("ana"));
    assert_eq!(people(&rig), ["ben"]);
}

/// Leaves the call with voices still held, as with a capture dialog open.
async fn left_holding(users: Vec<Value>) -> Rig {
    let mut rig = keeping(users).await;
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    rig
}

#[tokio::test(start_paused = true)]
async fn a_no_after_we_left_the_call_still_counts_and_a_yes_never_does() {
    let mut rig = left_holding(vec![user("ana", true, false), user("ben", true, false)]).await;
    assert!(handed(&rig).refused.is_empty() && handed(&rig).people.is_empty());
    let call = handed(&rig).call;
    feed(&mut rig, updated("ana", false)).await;
    let rules = handed(&rig);
    assert_eq!(rules.refused.keys().collect::<Vec<_>>(), ["ana"]);
    assert_eq!(rules.call, call, "still that call's");
    feed(&mut rig, updated("ana", true)).await;
    assert!(handed(&rig).left_out.contains("ana") && handed(&rig).people.is_empty());
    // Someone leaving, heard, deletes nothing.
    feed(
        &mut rig,
        changed("voiceChannelUserLeft", user("ben", true, false)),
    )
    .await;
    assert!(!handed(&rig).refused.contains_key("ben"));
}

#[tokio::test(start_paused = true)]
async fn once_the_room_we_left_cannot_be_heard_everyone_recorded_there_is_deleted() {
    // The socket goes.
    let mut rig = left_holding(vec![user("ana", true, false)]).await;
    feed(&mut rig, gone()).await;
    assert!(handed(&rig).refused.contains_key("ana"));

    // The server no longer lets us read the room.
    let mut rig = left_holding(vec![user("ana", true, false)]).await;
    *rig.backend.voice_presence_error.lock().unwrap() = Some(refusal(403));
    feed(
        &mut rig,
        event(
            "privateChannelRemoved",
            json!({ "communityId": COMMUNITY, "channelId": VOICE }),
        ),
    )
    .await;
    assert!(handed(&rig).refused.contains_key("ana"));

    // Signed out.
    let mut rig = left_holding(vec![user("ana", true, false)]).await;
    rig.core.sign_out().await.unwrap();
    rig.settle().await;
    assert!(handed(&rig).refused.contains_key("ana"));
}

#[tokio::test(start_paused = true)]
async fn leaving_before_the_list_is_read_after_a_gap_deletes_everyone_recorded() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    feed(&mut rig, gone()).await;
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    assert!(handed(&rig).refused.contains_key("ana"));
}

#[tokio::test(start_paused = true)]
async fn without_held_voices_a_room_we_left_is_not_followed() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    rig.core.set_keeps_voices(false);
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    feed(&mut rig, gone()).await;
    feed(&mut rig, updated("ana", false)).await;
    assert!(handed(&rig).refused.is_empty());
}

#[tokio::test(start_paused = true)]
async fn another_call_deletes_whoever_the_last_one_recorded() {
    let mut rig = keeping(vec![user("ana", true, false)]).await;
    let first = handed(&rig).call;
    *rig.backend.voice_users.lock().unwrap() = vec![user("ben", true, false)];
    let other = "00000000-0000-4000-8000-000000000002";
    rig.core.join_voice(other.into()).await.unwrap();
    rig.settle().await;
    let rules = handed(&rig);
    assert!(rules.refused.contains_key("ana"));
    assert!(
        !rules.left_out.contains("ana"),
        "that list is the last call's"
    );
    assert_ne!(rules.call, first);
}

#[tokio::test(start_paused = true)]
async fn a_server_without_the_request_is_asked_again_only_on_a_change() {
    let mut rig = rig_in_call(vec![user("ana", true, false)]).await;
    rig.backend
        .replay_voice_errors
        .lock()
        .unwrap()
        .push_back(refusal(404));
    rig.core.set_keeps_voices(true);
    rig.settle().await;
    tokio::time::sleep(Duration::from_secs(600)).await;
    rig.settle().await;
    assert_eq!(told(&rig), [true]);
    assert!(people(&rig).is_empty());
    assert!(rig.core.replay_voice_rules().unsupported);
    report(&mut rig, VoiceStatus::Reconnecting).await;
    report(&mut rig, VoiceStatus::Connected).await;
    assert_eq!(told(&rig), [true, true]);
    assert!(!rig.core.replay_voice_rules().unsupported);
}

#[tokio::test(start_paused = true)]
async fn a_failed_request_is_not_a_server_without_one() {
    let mut rig = rig_in_call(vec![user("ana", true, false)]).await;
    let (answer, hold) = oneshot::channel();
    rig.backend
        .replay_voice_errors
        .lock()
        .unwrap()
        .push_back(refusal(500));
    *rig.backend.hold_replay_voices.lock().unwrap() = Some(hold);
    rig.core.set_keeps_voices(true);
    let core = rig.core.clone();
    let sending = tokio::spawn(async move { core.run_until_idle().await });
    while told(&rig).is_empty() {
        tokio::task::yield_now().await;
    }
    assert!(!rig.core.replay_voice_rules().unsupported);
    answer.send(()).unwrap();
    sending.await.unwrap();
    rig.settle().await;
    assert!(!rig.core.replay_voice_rules().unsupported);
}

#[tokio::test(start_paused = true)]
async fn voices_from_another_rooms_call_are_not_said_in_this_one() {
    let mut rig = rig_in_call(vec![user("ana", true, false)]).await;
    rig.core.set_keeps_voices_of(Some("another".into()));
    rig.core.set_keeps_voices(true);
    rig.settle().await;
    assert!(told(&rig).is_empty() && people(&rig).is_empty());
    rig.core.set_keeps_voices_of(Some(VOICE.into()));
    rig.settle().await;
    assert_eq!(told(&rig), [true]);
    assert_eq!(people(&rig), ["ana"]);
    rig.core.set_keeps_voices_of(Some("another".into()));
    rig.settle().await;
    assert_eq!(told(&rig), [true, false]);
    assert!(people(&rig).is_empty());
}

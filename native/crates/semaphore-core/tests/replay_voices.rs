//! Voices in replays: the marks in voice presence, the notice for each person, the setting that
//! keeps this account's voice out, and what token requests say.

mod common;

use common::w3::appearance_json;
use common::*;
use semaphore_core::backend::BackendError;
use semaphore_core::model::LoadState;
use semaphore_core::realtime::RealtimeEvent;
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};

fn error(status: u16, code: &str) -> BackendError {
    BackendError {
        status,
        code: ErrorCode::Unknown(code.into()),
        message: format!("{code} from the server"),
        retryable: false,
        retry_after_ms: None,
    }
}

const VOICE: &str = "00000000-0000-4000-8000-000000000001";
const DM: &str = "dm-1";
const COMMUNITY: &str = "comm";

fn user(id: &str, records: bool) -> Value {
    json!({
        "id": id, "username": id, "displayName": format!("{id} name"), "avatarUrl": null,
        "joinedAt": "2026-09-22T18:00:00.000Z", "isDeafened": false, "isServerMuted": false,
        "recordsVoices": records, "voiceInReplays": true,
    })
}

/// A user as an older server sends them.
fn old_user(id: &str) -> Value {
    let mut user = user(id, false);
    let fields = user.as_object_mut().unwrap();
    fields.remove("recordsVoices");
    fields.remove("voiceInReplays");
    user
}

fn updated(id: &str, records: bool) -> RealtimeEvent {
    event(
        "voiceChannelUserUpdated",
        json!({ "channelId": VOICE, "userId": id, "user": user(id, records) }),
    )
}

fn joined(id: &str, records: bool) -> RealtimeEvent {
    event(
        "voiceChannelUserJoined",
        json!({ "channelId": VOICE, "userId": id, "user": user(id, records) }),
    )
}

fn left(id: &str) -> RealtimeEvent {
    event(
        "voiceChannelUserLeft",
        json!({ "channelId": VOICE, "userId": id, "user": user(id, false) }),
    )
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

fn notices(rig: &Rig) -> Vec<String> {
    rig.core
        .voice()
        .replay_notices
        .into_iter()
        .map(|notice| notice.text)
        .collect()
}

async fn feed(rig: &mut Rig, event: RealtimeEvent) {
    rig.core.ingest(event);
    rig.settle().await;
}

#[tokio::test]
async fn joining_later_shows_one_notice_per_person_and_absent_marks_mean_no() {
    let rig = rig_in_call(vec![user("mike", true), user("ana", true), old_user("ben")]).await;
    assert_eq!(
        notices(&rig),
        [
            "mike name's replay includes voices",
            "ana name's replay includes voices"
        ]
    );
    let voice = rig.core.voice();
    let ben = voice.participants.iter().find(|p| p.identity == "ben");
    let ben = ben.unwrap();
    assert!(ben.replay_label.is_none() && !ben.voice_in_replays);
    let mike = voice.participants.iter().find(|p| p.identity == "mike");
    assert!(mike.unwrap().voice_in_replays);
    let marks = &rig.core.channels(COMMUNITY.into())[0].voice_replays;
    assert_eq!(marks.len(), 2);
}

#[tokio::test]
async fn my_own_mark_says_your() {
    let rig = rig_in_call(vec![user(ME, true)]).await;
    assert_eq!(notices(&rig), ["Your replay includes voices"]);
}

#[tokio::test]
async fn a_notice_left_open_goes_with_the_mark_and_returns_with_it() {
    let mut rig = rig_in_call(vec![user("mike", false)]).await;
    assert!(notices(&rig).is_empty());
    for _ in 0..2 {
        feed(&mut rig, updated("mike", true)).await;
        assert_eq!(notices(&rig).len(), 1);
        feed(&mut rig, updated("mike", false)).await;
        assert!(notices(&rig).is_empty());
    }
}

#[tokio::test]
async fn a_dismissed_notice_stays_closed_for_the_call() {
    let mut rig = rig_in_call(vec![user("mike", true)]).await;
    rig.core.dismiss_replay_notice("mike".into());
    feed(&mut rig, updated("mike", false)).await;
    feed(&mut rig, updated("mike", true)).await;
    assert!(notices(&rig).is_empty());
    feed(&mut rig, left("mike")).await;
    feed(&mut rig, joined("mike", true)).await;
    assert!(notices(&rig).is_empty());
    // The mark in the people list still says it.
    let voice = rig.core.voice();
    let mike = voice.participants.iter().find(|p| p.identity == "mike");
    assert!(mike.unwrap().replay_label.is_some());
}

#[tokio::test]
async fn joining_again_shows_it_again() {
    let mut rig = rig_in_call(vec![user("mike", true)]).await;
    rig.core.dismiss_replay_notice("mike".into());
    rig.core.leave_voice().await.unwrap();
    rig.settle().await;
    assert!(notices(&rig).is_empty());
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(notices(&rig).len(), 1);
}

#[tokio::test]
async fn a_dm_call_carries_the_marks_through_its_read_and_its_events() {
    let mut rig = Rig::with_media().signed_in().await;
    rig.backend
        .w4
        .answer("dm_users", json!([user("bob", false)]));
    rig.core.join_dm_call(DM.into()).await.unwrap();
    rig.settle().await;
    assert!(notices(&rig).is_empty());
    let event_for = |name: &str, id: &str, records| {
        event(
            name,
            json!({ "dmGroupId": DM, "userId": id, "user": user(id, records) }),
        )
    };
    feed(&mut rig, event_for("dmVoiceUserUpdated", "bob", true)).await;
    feed(&mut rig, event_for("dmVoiceUserJoined", "cat", true)).await;
    assert_eq!(
        notices(&rig),
        [
            "bob name's replay includes voices",
            "cat name's replay includes voices"
        ]
    );
}

#[tokio::test]
async fn a_host_that_shows_no_notice_asks_for_tokens_without_it() {
    let rig = rig_in_call(vec![]).await;
    rig.core.voice_token().await.unwrap();
    assert_eq!(
        *rig.backend.asked_replay_notice.lock().unwrap(),
        [None, None]
    );
}

#[tokio::test]
async fn a_host_that_shows_the_notice_says_so_on_every_token() {
    let rig = Rig::with_media().signed_in().await;
    rig.core.set_shows_replay_notice(true);
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.core.voice_token().await.unwrap();
    rig.backend.w4.answer("dm_users", json!([]));
    rig.core.join_dm_call(DM.into()).await.unwrap();
    assert_eq!(
        *rig.backend.asked_replay_notice.lock().unwrap(),
        [Some(true), Some(true), Some(true)]
    );
}

fn settings(keep_out: Option<bool>) -> Value {
    let mut answer = appearance_json("dark", "teal", "minimal");
    if let Some(on) = keep_out {
        answer["keepVoiceOutOfReplays"] = json!(on);
    }
    answer
}

async fn with_setting(keep_out: Option<bool>) -> Rig {
    let rig = Rig::new();
    rig.backend.w3.answer("appearance", settings(keep_out));
    let mut rig = rig.signed_in().await;
    rig.core.replay_voice_setting();
    rig.settle().await;
    rig
}

#[tokio::test]
async fn a_server_that_does_not_know_the_setting_makes_it_unavailable() {
    let rig = with_setting(None).await;
    let view = rig.core.replay_voice_setting();
    assert_eq!(view.state, LoadState::Ready);
    assert!(!view.available && !view.on);
    assert_eq!(
        view.problem.as_deref(),
        Some("This server needs an update before you can turn this on.")
    );
    assert!(rig.core.set_keep_voice_out_of_replays(true).await.is_err());
    assert_eq!(rig.backend.w3.count("update_appearance"), 0);
}

#[tokio::test]
async fn a_confirmed_save_is_saved() {
    let rig = with_setting(Some(false)).await;
    rig.backend
        .w3
        .answer("update_appearance", settings(Some(true)));
    rig.core.set_keep_voice_out_of_replays(true).await.unwrap();
    let view = rig.core.replay_voice_setting();
    assert!(view.on && view.available && !view.saving);
    assert_eq!(view.problem, None);
}

#[tokio::test]
async fn an_answer_without_the_new_value_is_not_saved() {
    for answer in [None, Some(false)] {
        let rig = with_setting(Some(false)).await;
        rig.backend.w3.answer("update_appearance", settings(answer));
        assert!(rig.core.set_keep_voice_out_of_replays(true).await.is_err());
        let view = rig.core.replay_voice_setting();
        assert!(!view.on && !view.saving);
        assert_eq!(
            view.problem.as_deref(),
            Some("Couldn't save. Your setting wasn't changed.")
        );
    }
}

#[tokio::test]
async fn a_refused_save_goes_back() {
    let rig = with_setting(Some(true)).await;
    rig.backend
        .w3
        .fail_next("update_appearance", error(400, "VALIDATION"));
    assert!(rig.core.set_keep_voice_out_of_replays(false).await.is_err());
    let view = rig.core.replay_voice_setting();
    assert!(view.on && view.problem.is_some());
}

#[tokio::test]
async fn toggling_while_saving_ends_at_the_last_choice() {
    let rig = with_setting(Some(false)).await;
    let hold = rig.backend.w3.hold("update_appearance");
    rig.backend
        .w3
        .answer("update_appearance", settings(Some(true)));
    let core = rig.core.clone();
    let first = tokio::spawn(async move { core.set_keep_voice_out_of_replays(true).await });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while rig.backend.w3.count("update_appearance") == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(rig.core.replay_voice_setting().saving);
    rig.core.set_keep_voice_out_of_replays(false).await.unwrap();
    assert!(!rig.core.replay_voice_setting().on);
    rig.backend
        .w3
        .answer("update_appearance", settings(Some(false)));
    hold.send(()).unwrap();
    // The held request answers with whatever is set at release: the retry settles it.
    let _ = first.await.unwrap();
    let view = rig.core.replay_voice_setting();
    assert!(!view.on && !view.saving);
    assert_eq!(rig.backend.w3.count("update_appearance"), 2);
}

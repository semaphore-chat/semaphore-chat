//! N1: entrance sounds in core. The dialog's states, the choice and its picks, events and
//! reconnects, against `FakeBackend`.

mod common;

use common::w3::profile_json;
use common::w4::sound_json;
use common::w5b::{role_json, user_roles_json};
use common::*;
use semaphore_core::entrance;
use semaphore_core::model::{EntranceState, ViewKey};
use semaphore_core::platform::CoreEvent;
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};

const COMMUNITY: &str = "comm";
const S1: &str = "00000000-0000-4000-8000-0000000000a1";
const S2: &str = "00000000-0000-4000-8000-0000000000a2";
const RIGHT: &[&str] = &["READ_SOUNDBOARD_SOUND", "SPEAK"];

fn entrance_json(sound: Option<&str>, deleted: bool) -> Value {
    json!({
        "communityId": COMMUNITY,
        "soundId": sound,
        "soundDeleted": deleted,
    })
}

fn server_error() -> semaphore_core::backend::BackendError {
    api_error(
        500,
        ErrorCode::Unknown("INTERNAL".into()),
        "The server had a problem",
    )
}

fn forbidden() -> semaphore_core::backend::BackendError {
    api_error(
        403,
        ErrorCode::Unknown("FORBIDDEN".into()),
        "You cannot use the soundboard in this community",
    )
}

fn not_found() -> semaphore_core::backend::BackendError {
    api_error(404, ErrorCode::Unknown("NOT_FOUND".into()), "Cannot GET")
}

async fn rig_with(entrance: Value, sounds: Value, actions: &[&str], owner: bool) -> Rig {
    let rig = Rig::new();
    rig.backend.w4.answer("entrance", entrance);
    rig.backend.w4.answer("sounds", sounds);
    if owner {
        let mut profile = profile_json("Me", None, None);
        profile["role"] = json!("OWNER");
        rig.backend.w3.answer("profile", profile);
    } else {
        rig.backend.w5b.answer(
            "my_roles comm",
            user_roles_json(ME, COMMUNITY, &[role_json("member", 1, actions)]),
        );
    }
    let mut rig = rig.signed_in().await;
    rig.core.communities();
    rig.settle().await;
    rig
}

async fn loaded(entrance: Value, sounds: Value, actions: &[&str]) -> Rig {
    let mut rig = rig_with(entrance, sounds, actions, false).await;
    rig.core.entrance_sound(COMMUNITY.into());
    rig.settle().await;
    rig
}

async fn wait_for_set_calls(rig: &Rig, count: usize) {
    for _ in 0..10_000 {
        if rig.backend.w4.count("set_entrance") >= count {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the set_entrance call didn't start");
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

#[tokio::test(start_paused = true)]
async fn loading_is_the_first_state() {
    let rig = rig_with(
        entrance_json(Some(S1), false),
        json!([sound_json(S1, "f1")]),
        RIGHT,
        false,
    )
    .await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::Loading);
    assert!(view.selected.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_404_on_the_choice_means_an_old_server() {
    let rig = rig_with(entrance_json(None, false), json!([]), RIGHT, false).await;
    rig.backend.w4.script_error("entrance", not_found());
    let mut rig = rig;
    rig.core.entrance_sound(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::OldServer);
    assert_eq!(rig.backend.w4.count("entrance"), 1);
    assert_eq!(rig.backend.w5b.count("my_roles"), 0);
    assert_eq!(rig.backend.w4.count("sounds"), 0);
}

#[tokio::test(start_paused = true)]
async fn no_right_keeps_a_stored_choice_and_allows_clearing_it() {
    let rig = loaded(
        entrance_json(Some(S1), false),
        json!([sound_json(S1, "f1")]),
        &["READ_MESSAGE"],
    )
    .await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::NoRight);
    assert_eq!(view.selected.as_deref(), Some(S1));
    assert!(view.sounds.is_empty());
    assert_eq!(rig.backend.w4.count("sounds"), 0);
    assert_eq!(entrance::YOUR_SOUND, "Your sound");

    rig.backend
        .w4
        .answer("set_entrance", entrance_json(None, false));
    rig.core
        .set_entrance_sound(COMMUNITY.into(), None)
        .await
        .unwrap();
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::NoRight);
    assert!(view.selected.is_none());
    assert!(view.error.is_none());
}

#[tokio::test(start_paused = true)]
async fn the_no_sounds_and_deleted_states_keep_their_order() {
    let rig = loaded(entrance_json(Some(S1), false), json!([]), RIGHT).await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::NoSounds);
    assert_eq!(view.selected.as_deref(), Some(S1));

    // Empty sounds come before a deleted choice.
    let rig = loaded(entrance_json(None, true), json!([]), RIGHT).await;
    assert_eq!(
        rig.core.entrance_sound(COMMUNITY.into()).state,
        EntranceState::NoSounds
    );

    let rig = loaded(
        entrance_json(None, true),
        json!([sound_json(S1, "f1")]),
        RIGHT,
    )
    .await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::Deleted);
    assert!(view.selected.is_none());
}

#[tokio::test(start_paused = true)]
async fn ready_shows_the_sounds_the_choice_and_the_community_note() {
    let rig = loaded(
        entrance_json(Some(S2), false),
        json!([sound_json(S1, "f1"), sound_json(S2, "f2")]),
        RIGHT,
    )
    .await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::Ready);
    assert_eq!(
        view.sounds
            .iter()
            .map(|sound| sound.id.as_str())
            .collect::<Vec<_>>(),
        [S1, S2]
    );
    assert_eq!(view.selected.as_deref(), Some(S2));
    assert_eq!(view.note, entrance::note("Community"));
    assert!(view.error.is_none());
}

#[tokio::test(start_paused = true)]
async fn the_server_owner_has_both_rights_with_no_roles_read() {
    let rig = rig_with(
        entrance_json(Some(S1), false),
        json!([sound_json(S1, "f1")]),
        &[],
        true,
    )
    .await;
    let mut rig = rig;
    rig.core.entrance_sound(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::Ready);
    assert_eq!(rig.backend.w5b.count("my_roles"), 0);
    assert_eq!(rig.backend.w4.count("sounds"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_failed_choice_or_sounds_read_shows_failed() {
    let rig = rig_with(entrance_json(None, false), json!([]), RIGHT, false).await;
    rig.backend.w4.script_error("entrance", server_error());
    let mut rig = rig;
    rig.core.entrance_sound(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::Failed);
    assert!(view.error.is_some());

    let mut rig = loaded(
        entrance_json(Some(S1), false),
        json!([sound_json(S1, "f1")]),
        RIGHT,
    )
    .await;
    // A fresh fetch of the sounds fails.
    rig.backend.w4.script_error("sounds", server_error());
    rig.core.invalidate(&semaphore_core::cache::keys::scoped(
        semaphore_core::cache::keys::SOUNDBOARD,
        COMMUNITY,
    ));
    rig.settle().await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::Failed);
    assert_eq!(view.selected.as_deref(), Some(S1));
    assert!(view.error.is_some());
}

#[tokio::test(start_paused = true)]
async fn the_updated_event_reads_the_choice_again() {
    let mut rig = loaded(
        entrance_json(Some(S1), false),
        json!([sound_json(S1, "f1"), sound_json(S2, "f2")]),
        RIGHT,
    )
    .await;
    assert_eq!(rig.backend.w4.count("entrance"), 1);
    rig.backend
        .w4
        .answer("entrance", entrance_json(Some(S2), false));
    rig.core.ingest(event(
        "entranceSoundUpdated",
        entrance_json(Some(S2), false),
    ));
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("entrance"), 2);
    assert_eq!(
        rig.core
            .entrance_sound(COMMUNITY.into())
            .selected
            .as_deref(),
        Some(S2)
    );
}

#[tokio::test(start_paused = true)]
async fn a_deleted_sound_event_reads_the_choice_as_deleted() {
    let mut rig = loaded(
        entrance_json(Some(S1), false),
        json!([sound_json(S1, "f1"), sound_json(S2, "f2")]),
        RIGHT,
    )
    .await;
    rig.backend.w4.answer("entrance", entrance_json(None, true));
    rig.backend
        .w4
        .answer("sounds", json!([sound_json(S2, "f2")]));
    rig.core.ingest(event(
        "soundboardSoundDeleted",
        json!({ "communityId": COMMUNITY, "soundId": S1 }),
    ));
    rig.settle().await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::Deleted);
    assert!(view.selected.is_none());
    assert_eq!(view.sounds.len(), 1);
    assert_eq!(rig.backend.w4.count("entrance"), 2);
}

#[tokio::test(start_paused = true)]
async fn reconnecting_marks_the_choice_for_a_new_read() {
    let mut rig = loaded(
        entrance_json(Some(S1), false),
        json!([sound_json(S1, "f1")]),
        RIGHT,
    )
    .await;
    assert_eq!(rig.backend.w4.count("entrance"), 1);
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let events = rig.settle().await;
    assert!(views(&events).contains(&ViewKey::EntranceSound {
        community_id: COMMUNITY.into()
    }));
    rig.core.entrance_sound(COMMUNITY.into());
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("entrance"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_pick_shows_at_once_and_goes_back_when_refused() {
    let rig = loaded(
        entrance_json(Some(S1), false),
        json!([sound_json(S1, "f1"), sound_json(S2, "f2")]),
        RIGHT,
    )
    .await;
    let release = rig
        .backend
        .w4
        .script_held("set_entrance", Some(forbidden()), None);
    let core = rig.core.clone();
    let pick = tokio::spawn(async move {
        core.set_entrance_sound(COMMUNITY.into(), Some(S2.into()))
            .await
    });
    wait_for_set_calls(&rig, 1).await;
    let optimistic = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(optimistic.selected.as_deref(), Some(S2));
    assert!(optimistic.error.is_none());
    release.send(()).unwrap();
    assert!(pick.await.unwrap().is_err());
    let restored = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(restored.selected.as_deref(), Some(S1));
    assert!(restored.error.is_some());

    rig.backend
        .w4
        .answer("set_entrance", entrance_json(Some(S2), false));
    rig.core
        .set_entrance_sound(COMMUNITY.into(), Some(S2.into()))
        .await
        .unwrap();
    let saved = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(saved.selected.as_deref(), Some(S2));
    assert!(saved.error.is_none());
}

#[tokio::test(start_paused = true)]
async fn two_quick_picks_end_at_the_server_after_the_first_fails() {
    let rig = loaded(
        entrance_json(None, false),
        json!([sound_json(S1, "f1"), sound_json(S2, "f2")]),
        RIGHT,
    )
    .await;
    let release = rig
        .backend
        .w4
        .script_held("set_entrance", Some(forbidden()), None);
    rig.backend
        .w4
        .script("set_entrance", entrance_json(Some(S2), false));
    let core = rig.core.clone();
    let first = tokio::spawn(async move {
        core.set_entrance_sound(COMMUNITY.into(), Some(S1.into()))
            .await
    });
    wait_for_set_calls(&rig, 1).await;
    let core = rig.core.clone();
    let second = tokio::spawn(async move {
        core.set_entrance_sound(COMMUNITY.into(), Some(S2.into()))
            .await
    });
    second.await.unwrap().unwrap();
    release.send(()).unwrap();
    assert!(first.await.unwrap().is_err());
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.selected.as_deref(), Some(S2));
    assert!(view.error.is_none());
}

#[tokio::test(start_paused = true)]
async fn two_quick_picks_keep_the_error_only_when_the_last_fails() {
    let rig = loaded(
        entrance_json(None, false),
        json!([sound_json(S1, "f1"), sound_json(S2, "f2")]),
        RIGHT,
    )
    .await;
    let release =
        rig.backend
            .w4
            .script_held("set_entrance", None, Some(entrance_json(Some(S1), false)));
    let core = rig.core.clone();
    let first = tokio::spawn(async move {
        core.set_entrance_sound(COMMUNITY.into(), Some(S1.into()))
            .await
    });
    wait_for_set_calls(&rig, 1).await;
    rig.backend.w4.script_error("set_entrance", forbidden());
    let core = rig.core.clone();
    let second = tokio::spawn(async move {
        core.set_entrance_sound(COMMUNITY.into(), Some(S2.into()))
            .await
    });
    assert!(second.await.unwrap().is_err());
    release.send(()).unwrap();
    first.await.unwrap().unwrap();
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.selected.as_deref(), Some(S1));
    assert!(view.error.is_some());
    // The saved error is shown only for the last pick.
    rig.backend
        .w4
        .answer("set_entrance", entrance_json(Some(S1), false));
    rig.core
        .set_entrance_sound(COMMUNITY.into(), Some(S1.into()))
        .await
        .unwrap();
    assert!(rig.core.entrance_sound(COMMUNITY.into()).error.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_missing_role_list_is_a_failed_read() {
    let rig = rig_with(
        entrance_json(Some(S1), false),
        json!([sound_json(S1, "f1")]),
        RIGHT,
        false,
    )
    .await;
    rig.backend.w5b.fail_next("my_roles comm", server_error());
    let mut rig = rig;
    rig.core.entrance_sound(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.entrance_sound(COMMUNITY.into());
    assert_eq!(view.state, EntranceState::Failed);
    assert_eq!(rig.backend.w4.count("sounds"), 0);
}

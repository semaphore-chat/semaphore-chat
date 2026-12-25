//! W2: sessions and change numbers, direct messages, friends, notifications and the notify decision.

mod common;

use common::*;
use semaphore_core::model::{
    Conversation, FriendshipState, LoadState, MentionKind, NotificationKind,
    NotificationSettingsPatch, NotifyLevel, NotifySound, ViewKey,
};
use semaphore_core::platform::{CoreError, CoreEvent};
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const PARENT: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c0001";

// --- Sessions and change numbers ---

/// A change numbered in one session must not be mistaken for one numbered in the next: before W2,
/// sign-out reset the counter, so the old session's answer settled the new session's change.
#[tokio::test]
async fn an_answer_from_before_sign_out_does_not_settle_a_change_after_sign_in() {
    let rig = Rig::new().signed_in().await;
    rig.backend.reading.set_meta(PARENT, false, 2);
    rig.core.thread_info(PARENT.into());
    rig.core.run_until_idle().await;

    let (release_old, gate) = oneshot::channel();
    *rig.backend.reading.subscribe_gate.lock().unwrap() = Some(gate);
    let old = rig.core.set_thread_subscribed(PARENT.into(), true);
    let (_old_result, ()) = tokio::join!(old, async {
        tokio::task::yield_now().await;
        rig.core.sign_out().await.unwrap();
        rig.core
            .sign_in("http://server".into(), "me".into(), "pw".into())
            .await
            .unwrap();
        rig.core.run_until_idle().await;
        rig.core.thread_info(PARENT.into());
        rig.core.run_until_idle().await;

        let (release_new, gate) = oneshot::channel();
        *rig.backend.reading.subscribe_gate.lock().unwrap() = Some(gate);
        let new = rig.core.set_thread_subscribed(PARENT.into(), false);
        let (new_result, ()) = tokio::join!(new, async {
            tokio::task::yield_now().await;
            release_old.send(()).unwrap();
            for _ in 0..5 {
                tokio::task::yield_now().await;
            }
            assert!(
                !rig.core.thread_info(PARENT.into()).subscribed,
                "the old session's answer settled this session's change"
            );
            release_new.send(()).unwrap();
        });
        new_result.unwrap();
    });
}

// --- Fixtures ---

const ALICE: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c00a1";
const BOB: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c00b2";
const CAROL: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c00c3";
const DAVE: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c00d4";
const DM_ALICE: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c0d01";
const GROUP: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c0d02";
const NEW_GROUP: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c0d03";

fn member(user: &str) -> Value {
    json!({
        "id": format!("m-{user}"), "userId": user, "joinedAt": "2026-09-22T18:00:00.000Z",
        "user": { "id": user, "username": format!("user-{}", &user[user.len() - 2..]), "displayName": null, "avatarUrl": null },
    })
}

fn named_member(user: &str, username: &str, display_name: Option<&str>) -> Value {
    json!({
        "id": format!("m-{user}"), "userId": user, "joinedAt": "2026-09-22T18:00:00.000Z",
        "user": {
            "id": user, "username": username, "displayName": display_name, "avatarUrl": null,
        },
    })
}

fn group(
    id: &str,
    is_group: bool,
    name: Option<&str>,
    users: &[&str],
    last: Option<(&str, &str)>,
) -> Value {
    let mut members = vec![member(ME)];
    members.extend(users.iter().map(|user| member(user)));
    json!({
        "id": id, "name": name, "isGroup": is_group, "createdAt": "2026-09-20T10:00:00.000Z",
        "members": members,
        "lastMessage": last.map(|(text, at)| json!({
            "id": format!("last-{id}"), "authorId": users[0], "sentAt": at,
            "spans": [{ "type": "PLAINTEXT", "text": text }],
        })),
    })
}

fn dm_message(id: &str, group: &str, author: &str, text: &str, at: &str) -> Value {
    let mut message = message_json(id, author, text);
    message["channelId"] = Value::Null;
    message["directMessageGroupId"] = json!(group);
    message["sentAt"] = json!(at);
    message
}

fn settings_json(overrides: Value) -> Value {
    let mut settings = json!({
        "id": "s", "userId": ME, "desktopEnabled": true, "playSound": true, "soundType": "default",
        "doNotDisturb": false, "dndStartTime": null, "dndEndTime": null, "dndTimezone": null,
        "defaultChannelLevel": "mentions", "dmNotifications": true,
        "createdAt": "2026-09-20T10:00:00.000Z", "updatedAt": "2026-09-20T10:00:00.000Z",
    });
    for (key, value) in overrides.as_object().cloned().unwrap_or_default() {
        settings[key] = value;
    }
    settings
}

fn notification(
    id: &str,
    kind: &str,
    channel: Option<&str>,
    dm: Option<&str>,
    read: bool,
) -> Value {
    json!({
        "id": id, "userId": ME, "type": kind, "messageId": format!("msg-{id}"),
        "channelId": channel, "directMessageGroupId": dm, "communityId": channel.map(|_| "comm"),
        "authorId": ALICE, "parentMessageId": null, "read": read, "dismissed": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
        "author": { "id": ALICE, "username": "alice", "displayName": "Alice", "avatarUrl": null },
        "message": { "id": format!("msg-{id}"), "spans": [{ "type": "PLAINTEXT", "text": format!("text {id}") }], "channelId": channel, "directMessageGroupId": dm },
    })
}

fn new_notification(
    id: &str,
    kind: &str,
    channel: Option<&str>,
    dm: Option<&str>,
    author: &str,
) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "newNotification",
        json!({
            "notificationId": id, "type": kind, "messageId": format!("msg-{id}"),
            "channelId": channel, "communityId": channel.map(|_| "comm"), "channelName": channel.map(|_| "general"),
            "directMessageGroupId": dm, "authorId": author,
            "author": { "id": author, "username": "alice", "displayName": "Alice", "avatarUrl": null },
            "message": { "id": format!("msg-{id}"), "spans": [{ "type": "PLAINTEXT", "text": "hello there" }], "channelId": channel, "directMessageGroupId": dm },
            "createdAt": "2026-09-22T18:00:00.000Z", "read": false,
        }),
    )
}

fn user_entity(id: &str, name: &str) -> Value {
    json!({ "id": id, "username": name, "role": "USER", "displayName": null })
}

fn request(id: &str, from: &str, to: &str) -> Value {
    json!({
        "id": id, "userAId": from, "userBId": to, "status": "PENDING", "createdAt": "2026-09-22T18:00:00.000Z",
        "userA": user_entity(from, if from == ME { "me" } else { "them" }),
        "userB": user_entity(to, if to == ME { "me" } else { "them" }),
    })
}

fn friend(friendship: &str, user: &str, name: &str) -> Value {
    json!({ "friendshipId": friendship, "id": user, "username": name, "role": "USER", "displayName": null })
}

fn viewed(events: &[CoreEvent], wanted: &ViewKey) -> bool {
    events
        .iter()
        .any(|event| matches!(event, CoreEvent::ViewChanged { view } if view == wanted))
}

fn withdrawn(events: &[CoreEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::WithdrawNotifications { tag, .. } => Some(tag.clone()),
            _ => None,
        })
        .collect()
}

fn notifies(events: &[CoreEvent]) -> Vec<semaphore_core::model::OsNotification> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::Notify { notification } => Some(notification.clone()),
            _ => None,
        })
        .collect()
}

fn played_sounds(events: &[CoreEvent]) -> Vec<NotifySound> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::NotificationSound { sound } => Some(*sound),
            _ => None,
        })
        .collect()
}

fn server_error() -> semaphore_core::backend::BackendError {
    semaphore_core::backend::BackendError {
        status: 500,
        code: semaphore_wire::enums::ErrorCode::Unknown("INTERNAL".into()),
        message: "boom".into(),
        retryable: true,
        retry_after_ms: None,
    }
}

async fn w2_rig() -> Rig {
    w2_unsigned().signed_in().await
}

/// Scripted, not yet signed in: what sign-in reads can still be changed.
fn w2_unsigned() -> Rig {
    let rig = Rig::new();
    rig.backend.w2.answer("settings", settings_json(json!({})));
    rig.backend.w2.answer(
        "dms",
        json!([
            group(
                DM_ALICE,
                false,
                None,
                &[ALICE],
                Some(("hi", "2026-09-22T17:00:00.000Z"))
            ),
            group(
                GROUP,
                true,
                Some("Trip"),
                &[ALICE, BOB],
                Some(("plans", "2026-09-22T16:00:00.000Z"))
            ),
        ]),
    );
    rig.backend
        .w2
        .answer("notifications", json!({ "notifications": [] }));
    rig
}

// --- Direct messages ---

#[tokio::test]
async fn the_dm_list_shows_members_unread_and_presence() {
    let rig = w2_unsigned();
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert(ALICE.into(), true);
    rig.backend.unread.lock().unwrap().push(json!({
        "directMessageGroupId": GROUP, "unreadCount": 3, "mentionCount": 1,
    }));
    let rig = rig.signed_in().await;
    assert_eq!(rig.core.dm_list().state, LoadState::Loading);
    rig.core.run_until_idle().await;
    let list = rig.core.dm_list();
    assert_eq!(list.state, LoadState::Ready);
    let ids: Vec<&str> = list.rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, [DM_ALICE, GROUP]);
    let (dm, trip) = (&list.rows[0], &list.rows[1]);
    assert_eq!(dm.members.len(), 1, "me left out");
    assert_eq!(dm.members[0].id, ALICE);
    assert!(dm.online && !dm.is_group, "{dm:?}");
    assert_eq!(dm.last_message.as_ref().unwrap().text, "hi");
    assert_eq!((trip.unread, trip.mentions), (3, 1));
    assert_eq!(trip.name.as_deref(), Some("Trip"));
    assert!(!trip.online, "a group is never online");

    rig.events.take();
    rig.core
        .ingest(event("userOffline", json!({ "userId": ALICE })));
    assert!(viewed(&rig.events.take(), &ViewKey::DirectMessages));
    assert!(!rig.core.dm(DM_ALICE.into()).unwrap().online);
    rig.core
        .ingest(event("userOnline", json!({ "userId": ALICE })));
    assert!(rig.core.dm(DM_ALICE.into()).unwrap().online);
}

#[tokio::test]
async fn a_group_says_who_is_around_and_follows_status_changes() {
    let rig = w2_unsigned();
    {
        let mut presence = rig.backend.bulk_presence.lock().unwrap();
        presence.insert(ALICE.into(), true);
    }
    rig.backend.bulk_idle.lock().unwrap().insert(ALICE.into());
    let rig = rig.signed_in().await;
    assert_eq!(rig.core.dm_presence(GROUP.into()), None, "no list yet");
    rig.core.run_until_idle().await;
    let presence = rig.core.dm_presence(GROUP.into()).unwrap();
    assert_eq!(presence.state, LoadState::Ready);
    let of = |presence: &semaphore_core::model::DmPresence, user: &str| {
        let person = presence
            .people
            .iter()
            .find(|person| person.user_id == user)
            .unwrap_or_else(|| panic!("{user} is in the group"));
        (person.online, person.idle)
    };
    assert_eq!(presence.people.len(), 3, "this user too");
    assert_eq!(of(&presence, ME), (true, false), "me: connected");
    assert_eq!(of(&presence, ALICE), (true, true));
    assert_eq!(of(&presence, BOB), (false, false));

    rig.events.take();
    rig.core
        .ingest(event("userOnline", json!({ "userId": BOB })));
    assert!(viewed(&rig.events.take(), &ViewKey::DirectMessages));
    let presence = rig.core.dm_presence(GROUP.into()).unwrap();
    assert_eq!(of(&presence, BOB), (true, false));
    rig.core
        .ingest(event("userOffline", json!({ "userId": ALICE })));
    let presence = rig.core.dm_presence(GROUP.into()).unwrap();
    assert_eq!(of(&presence, ALICE), (false, false));
}

#[tokio::test]
async fn a_group_is_loading_until_the_online_map_is_in() {
    let rig = w2_unsigned();
    let (release, gate) = oneshot::channel();
    *rig.backend.presence_gate.lock().unwrap() = Some(gate);
    let rig = rig.signed_in().await;
    rig.core.dm_list();
    let core = rig.core.clone();
    let settle = tokio::spawn(async move { core.run_until_idle().await });
    while rig.core.dm_presence(GROUP.into()).is_none() {
        tokio::task::yield_now().await;
    }
    let loading = rig.core.dm_presence(GROUP.into()).unwrap();
    assert_eq!(loading.state, LoadState::Loading, "not everyone offline");
    release.send(()).unwrap();
    settle.await.unwrap();
    assert_eq!(
        rig.core.dm_presence(GROUP.into()).unwrap().state,
        LoadState::Ready
    );
}

#[tokio::test]
async fn dm_mentions_offer_the_groups_members_by_name_or_username() {
    let rig = w2_unsigned();
    rig.backend.w2.answer(
        "dms",
        json!([{
            "id": GROUP, "name": "Trip", "isGroup": true,
            "createdAt": "2026-09-20T10:00:00.000Z", "lastMessage": null,
            "members": [
                named_member(ME, "me", Some("Me")),
                named_member(ALICE, "alice", Some("Alice")),
                named_member(BOB, "bob", Some("Bobby")),
            ],
        }]),
    );
    let rig = rig.signed_in().await;

    assert!(
        rig.core
            .dm_mention_candidates(GROUP.into(), "ali".into())
            .is_empty(),
        "nothing until the DM list arrives"
    );
    rig.core.run_until_idle().await;

    let texts = |query: &str| {
        rig.core
            .dm_mention_candidates(GROUP.into(), query.into())
            .into_iter()
            .map(|candidate| candidate.insert_text)
            .collect::<Vec<_>>()
    };
    // By display name and by username, case-insensitive, with or without the trigger.
    assert_eq!(texts("ali"), ["@alice"]);
    assert_eq!(texts("@ALI"), ["@alice"]);
    assert_eq!(texts("bobb"), ["@bob"]);
    assert_eq!(texts("ali bob"), Vec::<String>::new());
    assert_eq!(texts("BO"), ["@bob"]);

    let found = rig.core.dm_mention_candidates(GROUP.into(), "ali".into());
    assert_eq!(found[0].kind, MentionKind::User);
    assert_eq!(found[0].label, "Alice");
    // The web's DM list includes this user among the group's members.
    assert_eq!(texts(""), ["@me", "@alice", "@bob"]);
}

#[tokio::test]
async fn dm_mentions_rank_best_match_first() {
    let rig = w2_unsigned();
    rig.backend.w2.answer(
        "dms",
        json!([{
            "id": GROUP, "name": "Trip", "isGroup": true,
            "createdAt": "2026-09-20T10:00:00.000Z", "lastMessage": null,
            "members": [
                named_member("u-pal", "pal", Some("Pal")),
                named_member("u-zed", "zed", Some("Alfred")),
                named_member("u-alice", "alice", Some("Alice")),
                named_member("u-cal", "cal", Some("Cal")),
                named_member("u-al", "al", Some("Al")),
            ],
        }]),
    );
    let rig = rig.signed_in().await;
    rig.core.dm_mention_candidates(GROUP.into(), "AL".into());
    rig.core.run_until_idle().await;
    let texts = |query: &str| {
        rig.core
            .dm_mention_candidates(GROUP.into(), query.into())
            .into_iter()
            .map(|candidate| candidate.insert_text)
            .collect::<Vec<_>>()
    };
    assert_eq!(texts("AL"), ["@al", "@alice", "@zed", "@cal", "@pal"]);
    // An empty query keeps the group's member order.
    assert_eq!(texts(""), ["@pal", "@zed", "@alice", "@cal", "@al"]);
}

#[tokio::test]
async fn a_dm_message_moves_its_group_up_and_an_unknown_group_reads_the_list() {
    let rig = w2_rig().await;
    rig.core.dm_list();
    rig.core.run_until_idle().await;
    rig.core.ingest(event(
        "newDirectMessage",
        json!({
            "message": dm_message("m-9", GROUP, BOB, "on my way", "2026-09-22T18:30:00.000Z"),
        }),
    ));
    let list = rig.core.dm_list();
    assert_eq!(list.rows[0].id, GROUP);
    assert_eq!(
        list.rows[0].last_message.as_ref().unwrap().text,
        "on my way"
    );
    assert_eq!(rig.backend.w2.count("dms"), 1, "known group: no refetch");

    rig.core.ingest(event(
        "newDirectMessage",
        json!({
            "message": dm_message("m-10", NEW_GROUP, CAROL, "hello", "2026-09-22T18:31:00.000Z"),
        }),
    ));
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w2.count("dms"), 2, "a new group: read again");
}

fn preview(rig: &Rig, dm_id: &str) -> String {
    rig.core
        .dm(dm_id.into())
        .unwrap()
        .last_message
        .unwrap()
        .text
}

#[tokio::test]
async fn the_preview_follows_an_edit_and_a_delete_over_the_socket() {
    let rig = w2_rig().await;
    rig.core.dm_list();
    rig.core.run_until_idle().await;
    let last = format!("last-{GROUP}");

    // Another message in the group changes nothing.
    rig.core.ingest(event(
        "updateMessage",
        json!({ "message": dm_message("m-old", GROUP, BOB, "older", "2026-09-22T15:00:00.000Z") }),
    ));
    assert_eq!(preview(&rig, GROUP), "plans");

    rig.events.take();
    rig.core.ingest(event(
        "updateMessage",
        json!({ "message": dm_message(&last, GROUP, ALICE, "new plans", "2026-09-22T16:00:00.000Z") }),
    ));
    assert!(viewed(&rig.events.take(), &ViewKey::DirectMessages));
    assert_eq!(preview(&rig, GROUP), "new plans");
    assert_eq!(
        rig.core.dm_list().rows[1].id,
        GROUP,
        "an edit doesn't move the row"
    );

    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": "m-old", "channelId": null, "directMessageGroupId": GROUP }),
    ));
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.backend.w2.count("dms"),
        1,
        "not the preview: no refetch"
    );
    rig.core.ingest(event(
        "deleteMessage",
        json!({ "messageId": last, "channelId": null, "directMessageGroupId": GROUP }),
    ));
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.backend.w2.count("dms"),
        2,
        "the preview went: the list says what came before it"
    );
}

#[tokio::test]
async fn the_preview_follows_my_own_edit_and_delete() {
    let rig = w2_unsigned();
    let mine = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c0e01";
    let mut dms = rig.backend.w2.answers.lock().unwrap()["dms"].clone();
    dms[0]["lastMessage"]["id"] = json!(mine);
    dms[0]["lastMessage"]["authorId"] = json!(ME);
    rig.backend.w2.answer("dms", dms);
    let dto = serde_json::from_value(dm_message(
        mine,
        DM_ALICE,
        ME,
        "hi",
        "2026-09-22T17:00:00.000Z",
    ))
    .unwrap();
    rig.backend
        .messages
        .lock()
        .unwrap()
        .insert(DM_ALICE.into(), vec![dto]);
    let rig = rig.signed_in().await;
    rig.core.dm_list();
    rig.core
        .open_conversation(Conversation::DirectMessage {
            id: DM_ALICE.into(),
        })
        .await
        .unwrap();
    rig.core.run_until_idle().await;

    let draft = semaphore_core::model::MessageDraft {
        text: "hi there".into(),
        ..Default::default()
    };
    rig.core
        .edit_message(mine.into(), draft, None)
        .await
        .unwrap();
    assert_eq!(preview(&rig, DM_ALICE), "hi there");

    rig.core.delete_message(mine.into(), None).await.unwrap();
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.backend.w2.count("dms"),
        2,
        "read again for what came before"
    );
}

#[tokio::test]
async fn creating_a_dm_puts_it_first_and_an_existing_one_is_not_repeated() {
    let rig = w2_rig().await;
    rig.core.dm_list();
    rig.core.run_until_idle().await;
    rig.backend
        .w2
        .answer("create_dm", group(DM_ALICE, false, None, &[ALICE], None));
    let id = rig.core.create_dm(vec![ALICE.into()], None).await.unwrap();
    assert_eq!(id, DM_ALICE);
    let list = rig.core.dm_list();
    assert_eq!(list.rows.len(), 2, "the existing DM, not a copy");

    rig.backend.w2.answer(
        "create_dm",
        group(NEW_GROUP, true, Some("Crew"), &[BOB, CAROL], None),
    );
    let id = rig
        .core
        .create_dm(vec![BOB.into(), CAROL.into()], Some("  Crew ".into()))
        .await
        .unwrap();
    assert_eq!(id, NEW_GROUP);
    assert_eq!(rig.core.dm_list().rows[0].id, NEW_GROUP);
    assert!(
        rig.backend
            .w2
            .calls()
            .contains(&format!("create_dm {BOB},{CAROL} Crew"))
    );

    let error = rig
        .core
        .create_dm(vec!["bob".into()], None)
        .await
        .unwrap_err();
    assert!(matches!(error, CoreError::Failed { .. }));
    assert_eq!(
        rig.backend.w2.count("create_dm"),
        2,
        "a bad id never reaches the server"
    );
}

#[tokio::test]
async fn leaving_a_group_takes_it_off_the_list_and_adding_members_updates_it() {
    let rig = w2_rig().await;
    rig.core.dm_list();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer(
        "add_members",
        group(GROUP, true, Some("Trip"), &[ALICE, BOB, CAROL], None),
    );
    rig.core
        .add_dm_members(GROUP.into(), vec![CAROL.into()])
        .await
        .unwrap();
    assert_eq!(rig.core.dm(GROUP.into()).unwrap().members.len(), 3);
    rig.backend.w2.answer("leave_dm", Value::Null);
    rig.core.leave_dm(GROUP.into()).await.unwrap();
    assert!(rig.core.dm(GROUP.into()).is_none());
    assert_eq!(rig.core.dm_list().rows.len(), 1);
}

#[tokio::test]
async fn a_failed_dm_list_reads_as_failed_until_retried() {
    let rig = w2_rig().await;
    rig.backend.w2.fail_next("dms", server_error());
    rig.core.dm_list();
    rig.core.run_until_idle().await;
    assert!(matches!(rig.core.dm_list().state, LoadState::Failed { .. }));
    assert!(matches!(
        rig.core.load_state(ViewKey::DirectMessages),
        LoadState::Failed { .. }
    ));
    rig.core.retry_failed();
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.dm_list().state, LoadState::Ready);
}

/// A list fetched for one session, answering after the next has begun, isn't the next one's.
#[tokio::test]
async fn a_fetch_from_before_sign_out_is_not_cached_for_the_next_session() {
    let rig = w2_rig().await;
    let release = rig.backend.w2.hold("dms");
    rig.core.dm_list();
    let (_, ()) = tokio::join!(rig.core.run_until_idle(), async {
        tokio::task::yield_now().await;
        rig.core.sign_out().await.unwrap();
        rig.backend.w2.answer("dms", json!([]));
        rig.core
            .sign_in("http://server".into(), "me".into(), "pw".into())
            .await
            .unwrap();
        // The old session's fetch, answering now with the old session's list.
        rig.backend.w2.answer(
            "dms",
            json!([group(GROUP, true, Some("Old"), &[ALICE, BOB], None)]),
        );
        release.send(()).unwrap();
    });
    rig.backend.w2.answer("dms", json!([]));
    rig.core.dm_list();
    rig.core.run_until_idle().await;
    assert!(
        rig.core.dm_list().rows.is_empty(),
        "the old session's answer was cached"
    );
}

#[tokio::test]
async fn user_search_leaves_me_out() {
    let rig = w2_rig().await;
    rig.backend.w2.answer(
        "search_users",
        json!([user_entity(ME, "me"), user_entity(ALICE, "alice")]),
    );
    let users = rig.core.search_users("al".into(), None).await.unwrap();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].id, ALICE);
}

// --- Friends ---

fn script_friends(rig: &Rig) {
    rig.backend
        .w2
        .answer("friends", json!([friend("f-1", ALICE, "alice")]));
    rig.backend.w2.answer(
        "requests",
        json!({
            "sent": [request("r-out", ME, CAROL)],
            "received": [request("r-in", BOB, ME)],
        }),
    );
}

#[tokio::test]
async fn idle_presence_reaches_friends_and_dms() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert(ALICE.into(), true);
    rig.backend.bulk_idle.lock().unwrap().insert(ALICE.into());
    rig.core.friends();
    rig.core.dm_list();
    rig.core.run_until_idle().await;
    let view = rig.core.friends();
    assert!(view.friends[0].online && view.friends[0].idle);
    let list = rig.core.dm_list();
    assert!(list.rows[0].online && list.rows[0].idle);
    assert!(
        !list.rows[1].online && !list.rows[1].idle,
        "a group is never idle"
    );

    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": ALICE, "status": "online" }),
    ));
    assert!(!rig.core.friends().friends[0].idle);
    assert!(!rig.core.dm(DM_ALICE.into()).unwrap().idle);
    assert!(rig.core.friends().friends[0].online);

    rig.core.ingest(event(
        "userOnline",
        json!({ "userId": ALICE, "status": "idle" }),
    ));
    assert!(rig.core.friends().friends[0].idle);
    assert!(rig.core.dm(DM_ALICE.into()).unwrap().idle);

    rig.core.ingest(event(
        "userOffline",
        json!({ "userId": ALICE, "status": "offline" }),
    ));
    let friend = &rig.core.friends().friends[0];
    assert!(!friend.online && !friend.idle);
    let dm = rig.core.dm(DM_ALICE.into()).unwrap();
    assert!(!dm.online && !dm.idle);
}

#[tokio::test]
async fn friends_and_requests_both_ways() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.backend
        .bulk_presence
        .lock()
        .unwrap()
        .insert(ALICE.into(), true);
    rig.core.friends();
    rig.core.run_until_idle().await;
    let view = rig.core.friends();
    assert_eq!(view.state, LoadState::Ready);
    assert_eq!(view.friends[0].user.id, ALICE);
    assert!(view.friends[0].online);
    assert_eq!(
        view.incoming[0].user.id, BOB,
        "an incoming request shows its sender"
    );
    assert_eq!(
        view.outgoing[0].user.id, CAROL,
        "an outgoing one who it went to"
    );
}

#[tokio::test]
async fn accepting_shows_busy_then_settles_from_the_server() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.core.friends();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer("accept", json!({
        "id": "r-in", "userAId": BOB, "userBId": ME, "status": "ACCEPTED", "createdAt": "2026-09-22T18:00:00.000Z",
    }));
    let release = rig.backend.w2.hold("accept");
    let (result, ()) = tokio::join!(rig.core.accept_friend_request("r-in".into()), async {
        tokio::task::yield_now().await;
        assert!(rig.core.friends().incoming[0].busy);
        rig.backend.w2.answer(
            "requests",
            json!({ "sent": [request("r-out", ME, CAROL)], "received": [] }),
        );
        rig.backend.w2.answer(
            "friends",
            json!([friend("f-1", ALICE, "alice"), friend("r-in", BOB, "bob")]),
        );
        release.send(()).unwrap();
    });
    result.unwrap();
    assert!(rig.core.friends().incoming.is_empty(), "gone at once");
    rig.core.run_until_idle().await;
    let view = rig.core.friends();
    assert_eq!(view.friends.len(), 2, "read again");
    assert!(view.friends.iter().all(|row| !row.busy));
}

#[tokio::test]
async fn a_refused_decline_keeps_the_request() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.core.friends();
    rig.core.run_until_idle().await;
    rig.backend.w2.fail_next("decline", server_error());
    assert!(
        rig.core
            .decline_friend_request("r-in".into())
            .await
            .is_err()
    );
    let view = rig.core.friends();
    assert_eq!(view.incoming.len(), 1);
    assert!(!view.incoming[0].busy);
}

#[tokio::test]
async fn neither_time_nor_presence_reads_the_friends_again() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.core.friends();
    rig.core.run_until_idle().await;
    let reads = rig.backend.w2.calls().len();
    rig.clock.advance(10 * 60 * 1000);
    rig.events.take();
    rig.core
        .ingest(event("userOnline", json!({ "userId": ALICE })));
    assert!(viewed(&rig.events.take(), &ViewKey::Friends));
    let view = rig.core.friends();
    rig.core.run_until_idle().await;
    assert!(view.friends[0].online, "presence laid over the cached list");
    rig.core
        .ingest(event("userOffline", json!({ "userId": ALICE })));
    assert!(!rig.core.friends().friends[0].online);
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.backend.w2.calls()[reads..],
        [] as [String; 0],
        "a presence event makes no request"
    );
    assert_eq!(rig.backend.w2.count("friends"), 1);
}

#[tokio::test]
async fn a_reconnect_reads_the_friends_again() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.core.friends();
    rig.core.run_until_idle().await;
    rig.core.ingest(dropped());
    rig.events.take();
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    assert!(viewed(&rig.events.take(), &ViewKey::Friends));
    rig.core.friends();
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.backend.w2.count("friends"),
        2,
        "a gap may have hidden a friend event"
    );
}

#[tokio::test]
async fn a_friend_row_carries_status_and_last_seen() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.backend.w2.answer(
        "friends",
        json!([
            { "friendshipId": "f-1", "id": ALICE, "username": "alice", "role": "USER", "displayName": null,
              "status": "  back at 9 ", "lastSeen": "2026-09-22T18:00:00.000Z" },
            { "friendshipId": "f-2", "id": BOB, "username": "bob", "role": "USER", "displayName": null,
              "status": "   ", "lastSeen": null },
        ]),
    );
    rig.core.friends();
    rig.core.run_until_idle().await;
    let view = rig.core.friends();
    assert_eq!(
        view.friends[0].status.as_deref(),
        Some("back at 9"),
        "trimmed"
    );
    assert_eq!(
        view.friends[0].last_seen_ms,
        Some(
            "2026-09-22T18:00:00Z"
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_millisecond()
        )
    );
    assert_eq!(view.friends[1].status, None, "a blank status is none");
    assert_eq!(view.friends[1].last_seen_ms, None);
}

#[tokio::test]
async fn blocked_users_are_read_with_the_friends() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.backend
        .w2
        .answer("blocked", json!([user_entity(DAVE, "dave")]));
    rig.core.friends();
    rig.core.run_until_idle().await;
    let view = rig.core.friends();
    assert_eq!(view.state, LoadState::Ready);
    assert_eq!(view.blocked.len(), 1);
    assert_eq!(view.blocked[0].user.id, DAVE);
    assert!(!view.blocked[0].busy);
}

#[tokio::test]
async fn a_failed_blocked_list_fails_the_view() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.backend.w2.fail_next("blocked", server_error());
    rig.core.friends();
    rig.core.run_until_idle().await;
    assert!(matches!(rig.core.friends().state, LoadState::Failed { .. }));
}

#[tokio::test]
async fn blocking_a_friend_is_one_call_and_the_friend_moves_to_blocked() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.core.friends();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer("block", json!({ "success": true }));
    let release = rig.backend.w2.hold("block");
    let (result, ()) = tokio::join!(rig.core.block_user(ALICE.into()), async {
        tokio::task::yield_now().await;
        assert!(rig.core.friends().friends[0].busy, "busy while it goes");
        // What the server holds after the block: the friendship is gone, the user is blocked.
        rig.backend.w2.answer("friends", json!([]));
        rig.backend
            .w2
            .answer("blocked", json!([user_entity(ALICE, "alice")]));
        release.send(()).unwrap();
    });
    result.unwrap();
    assert!(rig.core.friends().friends.is_empty(), "gone at once");
    assert_eq!(
        rig.backend.w2.count("remove_friend"),
        0,
        "no separate removal"
    );
    assert!(rig.backend.w2.calls().contains(&format!("block {ALICE}")));
    rig.core.run_until_idle().await;
    let view = rig.core.friends();
    assert_eq!(view.blocked[0].user.id, ALICE, "read again");
    assert!(view.friends.is_empty());
}

#[tokio::test]
async fn blocking_someone_with_a_request_drops_the_request() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.core.friends();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer("block", json!({ "success": true }));
    let release = rig.backend.w2.hold("friends");
    rig.core.block_user(BOB.into()).await.unwrap();
    let view = rig.core.friends();
    assert!(
        view.incoming.is_empty(),
        "BOB's request went with the block"
    );
    assert_eq!(view.outgoing.len(), 1, "CAROL's stays");
    drop(release);
}

#[tokio::test]
async fn unblocking_shows_busy_and_a_refusal_keeps_the_row() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.backend
        .w2
        .answer("blocked", json!([user_entity(DAVE, "dave")]));
    rig.core.friends();
    rig.core.run_until_idle().await;
    rig.backend.w2.fail_next("unblock", server_error());
    assert!(rig.core.unblock_user(DAVE.into()).await.is_err());
    let view = rig.core.friends();
    assert_eq!(view.blocked.len(), 1);
    assert!(!view.blocked[0].busy);
    rig.core.run_until_idle().await;

    rig.backend.w2.answer("unblock", json!({ "success": true }));
    let release = rig.backend.w2.hold("unblock");
    let (result, ()) = tokio::join!(rig.core.unblock_user(DAVE.into()), async {
        tokio::task::yield_now().await;
        assert!(rig.core.friends().blocked[0].busy);
        rig.backend.w2.answer("blocked", json!([]));
        release.send(()).unwrap();
    });
    result.unwrap();
    assert!(rig.core.friends().blocked.is_empty());
}

#[tokio::test]
async fn friendship_status_reads_both_directions() {
    let rig = w2_rig().await;
    rig.backend.w2.answer(
        "friendship_status",
        json!({ "status": "PENDING", "direction": "received", "friendshipId": "r-in" }),
    );
    assert_eq!(
        rig.core.friendship_status(BOB.into()).await.unwrap(),
        FriendshipState::RequestReceived {
            friendship_id: "r-in".into()
        }
    );
    rig.backend.w2.answer(
        "friendship_status",
        json!({ "status": null, "direction": null, "friendshipId": null }),
    );
    assert_eq!(
        rig.core.friendship_status(BOB.into()).await.unwrap(),
        FriendshipState::None
    );
}

// --- Notifications ---

fn script_notifications(rig: &Rig, rows: Vec<Value>) {
    rig.backend
        .w2
        .answer("notifications", json!({ "notifications": rows }));
}

#[tokio::test]
async fn the_centre_asks_for_undismissed_rows_and_pages() {
    let rig = w2_rig().await;
    let mut rows: Vec<Value> = (0..60)
        .map(|n| {
            notification(
                &format!("n-{n}"),
                "USER_MENTION",
                Some(CHANNEL),
                None,
                n % 2 == 0,
            )
        })
        .collect();
    // The server leaves a dismissed row out of its pages (`includeDismissed=false`), so neither
    // page holds one, and the second begins where the first ended.
    rows[1]["dismissed"] = json!(true);
    script_notifications(&rig, rows);
    rig.core.notifications();
    rig.core.run_until_idle().await;
    let list = rig.core.notifications();
    assert_eq!(list.state, LoadState::Ready);
    assert_eq!(
        list.rows.len(),
        50,
        "a page of 50, the dismissed one left out"
    );
    assert!(list.has_more);
    assert_eq!(list.rows[0].kind, NotificationKind::Mention);
    assert_eq!(list.rows[0].author.display_name.as_deref(), Some("Alice"));
    assert_eq!(list.rows[0].preview, "text n-0");
    rig.core.load_more_notifications().await.unwrap();
    let list = rig.core.notifications();
    assert_eq!(list.rows.len(), 59, "the other 59");
    assert!(!list.has_more);
}

#[tokio::test]
async fn a_row_carries_the_servers_channel_name_and_thread_parent() {
    let rig = w2_rig().await;
    let mut row = notification("n-1", "THREAD_REPLY", Some(CHANNEL), None, false);
    row["channelName"] = json!("general");
    row["parentMessageId"] = json!("parent-1");
    script_notifications(&rig, vec![row]);
    rig.core.notifications();
    rig.core.run_until_idle().await;
    let list = rig.core.notifications();
    assert_eq!(
        list.rows[0].channel_name.as_deref(),
        Some("general"),
        "from the row: the channel list isn't loaded here"
    );
    assert_eq!(list.rows[0].parent_message_id.as_deref(), Some("parent-1"));
}

#[tokio::test]
async fn a_new_notifications_thread_parent_reaches_the_row_and_the_raise() {
    let rig = w2_rig().await;
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.events.take();
    rig.core.ingest(event(
        "newNotification",
        json!({
            "notificationId": "n-1", "type": "THREAD_REPLY", "messageId": "msg-n-1",
            "channelId": CHANNEL, "communityId": "comm", "channelName": "general",
            "directMessageGroupId": null, "authorId": ALICE, "parentMessageId": "parent-1",
            "author": { "id": ALICE, "username": "alice", "displayName": "Alice", "avatarUrl": null },
            "message": { "id": "msg-n-1", "spans": [{ "type": "PLAINTEXT", "text": "a reply" }], "channelId": CHANNEL, "directMessageGroupId": null },
            "createdAt": "2026-09-22T18:00:00.000Z", "read": false,
        }),
    ));
    let raised = notifies(&rig.events.take());
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0].parent_message_id.as_deref(), Some("parent-1"));
    let list = rig.core.notifications();
    assert_eq!(list.rows[0].parent_message_id.as_deref(), Some("parent-1"));
    assert_eq!(list.rows[0].channel_name.as_deref(), Some("general"));
}

#[tokio::test]
async fn a_dismissed_notification_leaves_the_centre() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![
            notification("n-1", "USER_MENTION", Some(CHANNEL), None, false),
            notification("n-2", "USER_MENTION", Some(CHANNEL), None, false),
        ],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.notifications().rows.len(), 2);
    rig.backend.w2.answer(
        "mark_read",
        notification("n-1", "USER_MENTION", Some(CHANNEL), None, true),
    );
    rig.backend.w2.answer(
        "dismiss",
        notification("n-1", "USER_MENTION", Some(CHANNEL), None, true),
    );
    rig.core.dismiss_notification("n-1".into()).await.unwrap();
    let ids: Vec<String> = rig
        .core
        .notifications()
        .rows
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, vec!["n-2"]);
}

#[tokio::test]
async fn dismissing_an_unread_notification_reads_it_first() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![notification(
            "n-1",
            "USER_MENTION",
            Some(CHANNEL),
            None,
            false,
        )],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer(
        "mark_read",
        notification("n-1", "USER_MENTION", Some(CHANNEL), None, true),
    );
    rig.backend.w2.answer(
        "dismiss",
        notification("n-1", "USER_MENTION", Some(CHANNEL), None, true),
    );
    rig.core.dismiss_notification("n-1".into()).await.unwrap();
    let calls: Vec<String> = rig
        .backend
        .w2
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("mark_read ") || call.starts_with("dismiss "))
        .collect();
    assert_eq!(
        calls,
        ["mark_read n-1".to_owned(), "dismiss n-1".to_owned()]
    );
    assert!(rig.core.notifications().rows.is_empty());
}

#[tokio::test]
async fn dismissing_a_read_notification_only_dismisses_it() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![notification(
            "n-1",
            "USER_MENTION",
            Some(CHANNEL),
            None,
            true,
        )],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer(
        "dismiss",
        notification("n-1", "USER_MENTION", Some(CHANNEL), None, true),
    );
    rig.core.dismiss_notification("n-1".into()).await.unwrap();
    assert_eq!(rig.backend.w2.count("mark_read"), 0);
    assert_eq!(rig.backend.w2.count("dismiss"), 1);
    assert!(rig.core.notifications().rows.is_empty());
}

#[tokio::test]
async fn a_failed_read_leaves_the_dismissed_row() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![notification(
            "n-1",
            "USER_MENTION",
            Some(CHANNEL),
            None,
            false,
        )],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.backend.w2.fail_next("mark_read", server_error());
    rig.backend.w2.answer(
        "dismiss",
        notification("n-1", "USER_MENTION", Some(CHANNEL), None, true),
    );
    assert!(rig.core.dismiss_notification("n-1".into()).await.is_err());
    assert_eq!(rig.backend.w2.count("dismiss"), 0);
    let rows = rig.core.notifications().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "n-1");
    assert!(!rows[0].read);
}

#[tokio::test]
async fn a_special_mention_is_mentioned_everyone_with_the_same_fallback() {
    let rig = w2_rig().await;
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.events.take();
    rig.core.ingest(new_notification(
        "n-1",
        "SPECIAL_MENTION",
        Some(CHANNEL),
        None,
        ALICE,
    ));
    let raised = notifies(&rig.events.take());
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0].kind, NotificationKind::MentionEveryone);
    assert_eq!(raised[0].title, "Alice mentioned everyone in #general");
    assert_eq!(raised[0].body, "hello there");
    assert_eq!(raised[0].sound, Some(NotifySound::Mention));

    let mut blank = new_notification("n-2", "SPECIAL_MENTION", Some(CHANNEL), None, ALICE);
    if let semaphore_core::realtime::RealtimeEvent::Event { payload, .. } = &mut blank {
        payload["message"]["spans"] = json!([]);
    }
    rig.core.ingest(blank);
    let raised = notifies(&rig.events.take());
    assert_eq!(raised[0].body, "New mention");
}

#[tokio::test]
async fn with_popups_off_a_sound_plays_once_per_id_and_no_notification_is_raised() {
    let rig = w2_rig().await;
    rig.backend.w2.answer(
        "settings",
        settings_json(json!({ "desktopEnabled": false })),
    );
    rig.core.invalidate(&semaphore_core::QueryKey::new(&[
        "notificationsControllerGetSettings",
    ]));
    rig.core.run_until_idle().await;
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.events.take();
    rig.core.ingest(new_notification(
        "n-1",
        "USER_MENTION",
        Some(CHANNEL),
        None,
        ALICE,
    ));
    rig.core.ingest(new_notification(
        "n-1",
        "USER_MENTION",
        Some(CHANNEL),
        None,
        ALICE,
    ));
    let events = rig.events.take();
    assert_eq!(
        played_sounds(&events),
        vec![NotifySound::Mention],
        "one sound per id"
    );
    assert!(
        notifies(&events).is_empty(),
        "no notification with pop-ups off"
    );
}

#[tokio::test]
async fn a_new_notification_joins_the_centre_and_raises_once() {
    let rig = w2_rig().await;
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.events.take();
    rig.core.ingest(new_notification(
        "n-1",
        "DIRECT_MESSAGE",
        None,
        Some(GROUP),
        ALICE,
    ));
    rig.core.ingest(new_notification(
        "n-1",
        "DIRECT_MESSAGE",
        None,
        Some(GROUP),
        ALICE,
    ));
    let raised = notifies(&rig.events.take());
    assert_eq!(raised.len(), 1, "once per id");
    let shown = &raised[0];
    assert_eq!(shown.tag, format!("dm:{GROUP}"));
    assert_eq!(shown.kind, NotificationKind::DirectMessage);
    assert_eq!(shown.body, "hello there");
    assert_eq!(shown.sound, Some(NotifySound::Dm));
    assert_eq!(
        shown.link.conversation,
        Conversation::DirectMessage { id: GROUP.into() }
    );
    assert_eq!(rig.core.notifications().rows.len(), 1);

    rig.core.ingest(new_notification(
        "n-2",
        "USER_MENTION",
        Some(CHANNEL),
        None,
        ALICE,
    ));
    let raised = notifies(&rig.events.take());
    assert_eq!(raised[0].title, "Alice mentioned you in #general");
    assert_eq!(raised[0].kind, NotificationKind::Mention);
    assert_eq!(raised[0].tag, format!("channel:{CHANNEL}"));
    // For a conversation-style notification: who sent it, and the channel's name.
    assert_eq!(
        raised[0].sender.as_ref().map(|sender| sender.id.as_str()),
        Some(ALICE)
    );
    assert_eq!(raised[0].conversation_title.as_deref(), Some("#general"));
    assert!(raised[0].is_group);
    // The DM's sender too; its group list isn't cached here, so no group name.
    assert_eq!(
        shown.sender.as_ref().map(|sender| sender.id.as_str()),
        Some(ALICE)
    );
    assert!(!shown.is_group);
}

/// #1224: a row that arrives while a refetch of the centre is on its way stays in the list when
/// that refetch's answer (from before the row) lands. Before, the old answer replaced the list
/// and the row was gone until the next read came back.
#[tokio::test]
async fn a_new_row_survives_an_older_answer_landing_after_it() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![notification(
            "n-old",
            "USER_MENTION",
            Some(CHANNEL),
            None,
            false,
        )],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.notifications().rows.len(), 1);

    let ids = |rig: &Rig| -> Vec<String> {
        rig.core
            .notifications()
            .rows
            .into_iter()
            .map(|row| row.id)
            .collect()
    };
    let notifications = semaphore_core::cache::keys::op("notificationsControllerGetNotifications");
    // The refetch on its way was answered before n-new existed.
    let release_stale = rig.backend.w2.hold("notifications");
    rig.core.invalidate(&notifications);
    let ((), ()) = tokio::join!(rig.core.run_until_idle(), async {
        while rig.backend.w2.count("notifications") < 2 {
            tokio::task::yield_now().await;
        }
        // Made after the answer on its way was: a second later than n-old.
        let mut arrived = new_notification("n-new", "USER_MENTION", Some(CHANNEL), None, ALICE);
        if let semaphore_core::realtime::RealtimeEvent::Event { payload, .. } = &mut arrived {
            payload["createdAt"] = json!("2026-09-22T18:00:01.000Z");
        }
        rig.core.ingest(arrived);
        assert_eq!(ids(&rig), vec!["n-new", "n-old"], "the event's row");
        // The read again that the old answer sets off is held.
        let release_fresh = rig.backend.w2.hold("notifications");
        release_stale.send(()).unwrap();
        while rig.backend.w2.count("notifications") < 3 {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            ids(&rig),
            vec!["n-new", "n-old"],
            "the old answer has landed: the row that came after it is still there"
        );
        let mut fresh = notification("n-new", "USER_MENTION", Some(CHANNEL), None, false);
        fresh["createdAt"] = json!("2026-09-22T18:00:01.000Z");
        script_notifications(
            &rig,
            vec![
                fresh,
                notification("n-old", "USER_MENTION", Some(CHANNEL), None, false),
            ],
        );
        release_fresh.send(()).unwrap();
    });
    assert_eq!(ids(&rig), vec!["n-new", "n-old"]);
}

#[tokio::test]
async fn a_notification_for_the_open_conversation_waits_for_the_window() {
    // On the conversation's screen but in the background: the OS notification stands, and the row
    // stays unread until the window comes back to it.
    let rig = w2_rig().await.open_channel(vec![]).await;
    rig.core.run_until_idle().await;
    rig.core.set_focused(false);
    rig.events.take();
    rig.core.ingest(new_notification(
        "n-1",
        "USER_MENTION",
        Some(CHANNEL),
        None,
        ALICE,
    ));
    assert_eq!(
        notifies(&rig.events.take()).len(),
        1,
        "raised in the background"
    );
    assert!(
        rig.core.notifications().rows.iter().all(|row| !row.read),
        "left unread"
    );
    assert_eq!(rig.backend.w2.count("mark_read"), 0, "nothing read");

    rig.backend.w2.answer(
        "mark_read",
        notification("n-1", "USER_MENTION", Some(CHANNEL), None, true),
    );
    rig.core.set_focused(true);
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w2.count("mark_read"), 1, "read on return");
    assert!(rig.core.notifications().rows.iter().all(|row| row.read));
}

#[tokio::test]
async fn nothing_is_raised_for_the_conversation_on_screen_or_my_own_message() {
    let rig = w2_rig().await.open_channel(vec![]).await;
    rig.events.take();
    rig.core.ingest(new_notification(
        "n-1",
        "USER_MENTION",
        Some(CHANNEL),
        None,
        ALICE,
    ));
    assert!(notifies(&rig.events.take()).is_empty(), "focused on it");
    rig.core.set_focused(false);
    rig.core.ingest(new_notification(
        "n-2",
        "USER_MENTION",
        Some(CHANNEL),
        None,
        ALICE,
    ));
    assert_eq!(notifies(&rig.events.take()).len(), 1, "not focused");
    rig.core.ingest(new_notification(
        "n-3",
        "DIRECT_MESSAGE",
        None,
        Some(GROUP),
        ME,
    ));
    assert!(notifies(&rig.events.take()).is_empty(), "my own");
}

#[tokio::test]
async fn do_not_disturb_and_a_muted_channel_raise_nothing() {
    let rig = w2_rig().await;
    rig.backend
        .w2
        .answer("settings", settings_json(json!({ "doNotDisturb": true })));
    rig.core.invalidate(&semaphore_core::QueryKey::new(&[
        "notificationsControllerGetSettings",
    ]));
    rig.core.run_until_idle().await;
    rig.events.take();
    rig.core.ingest(new_notification(
        "n-1",
        "DIRECT_MESSAGE",
        None,
        Some(GROUP),
        ALICE,
    ));
    assert!(notifies(&rig.events.take()).is_empty(), "DND");

    rig.backend.w2.answer("settings", settings_json(json!({})));
    rig.core.invalidate(&semaphore_core::QueryKey::new(&[
        "notificationsControllerGetSettings",
    ]));
    rig.backend.w2.answer(
        "channel_level",
        json!({
            "id": "o", "userId": ME, "channelId": CHANNEL, "level": "none",
            "createdAt": "2026-09-20T10:00:00.000Z", "updatedAt": "2026-09-20T10:00:00.000Z",
        }),
    );
    rig.core.channel_notify_level(CHANNEL.into());
    rig.core.run_until_idle().await;
    rig.events.take();
    rig.core.ingest(new_notification(
        "n-2",
        "USER_MENTION",
        Some(CHANNEL),
        None,
        ALICE,
    ));
    assert!(notifies(&rig.events.take()).is_empty(), "muted");
}

#[tokio::test]
async fn marking_read_shows_at_once_and_a_refusal_puts_it_back() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![notification(
            "n-1",
            "USER_MENTION",
            Some(CHANNEL),
            None,
            false,
        )],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.backend.w2.fail_next("mark_read", server_error());
    let release = rig.backend.w2.hold("mark_read");
    let (result, ()) = tokio::join!(rig.core.mark_notification_read("n-1".into()), async {
        tokio::task::yield_now().await;
        assert!(rig.core.notifications().rows[0].read, "optimistic");
        release.send(()).unwrap();
    });
    assert!(result.is_err());
    assert!(!rig.core.notifications().rows[0].read, "rolled back");
}

/// The event for a change can beat the change's own answer: then the server has spoken, and a
/// failed answer (a timeout after it applied the change) must not undo it.
#[tokio::test]
async fn a_read_event_before_a_failed_answer_keeps_it_read() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![notification(
            "n-1",
            "USER_MENTION",
            Some(CHANNEL),
            None,
            false,
        )],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.backend.w2.fail_next("mark_read", server_error());
    let release = rig.backend.w2.hold("mark_read");
    let (result, ()) = tokio::join!(rig.core.mark_notification_read("n-1".into()), async {
        tokio::task::yield_now().await;
        rig.core.ingest(event(
            "notificationRead",
            json!({ "notificationId": "n-1" }),
        ));
        release.send(()).unwrap();
    });
    assert!(result.is_err());
    assert!(rig.core.notifications().rows[0].read);
}

#[tokio::test]
async fn an_answer_then_its_event_is_still_one_read() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![notification(
            "n-1",
            "USER_MENTION",
            Some(CHANNEL),
            None,
            false,
        )],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer(
        "mark_read",
        notification("n-1", "USER_MENTION", Some(CHANNEL), None, true),
    );
    rig.core.mark_notification_read("n-1".into()).await.unwrap();
    rig.core.ingest(event(
        "notificationRead",
        json!({ "notificationId": "n-1" }),
    ));
    assert!(rig.core.notifications().rows[0].read);
}

#[tokio::test]
async fn mark_all_shows_zero_meanwhile_and_withdraws_what_was_raised() {
    let rig = w2_unsigned();
    *rig.backend.notification_count.lock().unwrap() = 4;
    let rig = rig.signed_in().await;
    rig.core.badge_count();
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.badge_count(), 4);
    rig.core.ingest(new_notification(
        "n-1",
        "DIRECT_MESSAGE",
        None,
        Some(GROUP),
        ALICE,
    ));
    rig.events.take();
    rig.backend
        .w2
        .answer("mark_all_read", json!({ "count": 0 }));
    let release = rig.backend.w2.hold("mark_all_read");
    let (result, ()) = tokio::join!(rig.core.mark_all_notifications_read(), async {
        tokio::task::yield_now().await;
        assert_eq!(rig.core.badge_count(), 0);
        *rig.backend.notification_count.lock().unwrap() = 0;
        release.send(()).unwrap();
    });
    result.unwrap();
    let events = rig.events.take();
    assert!(events.iter().any(|event| matches!(event, CoreEvent::WithdrawNotifications { tag, .. } if *tag == format!("dm:{GROUP}"))));
    assert!(viewed(&events, &ViewKey::Badge));
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.badge_count(), 0);
}

#[tokio::test]
async fn reading_a_conversation_reads_its_notifications_and_withdraws_them() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![
            notification("n-1", "DIRECT_MESSAGE", None, Some(GROUP), false),
            notification("n-2", "USER_MENTION", Some(CHANNEL), None, false),
        ],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.core.ingest(new_notification(
        "n-3",
        "DIRECT_MESSAGE",
        None,
        Some(GROUP),
        ALICE,
    ));
    rig.events.take();
    let counts_before = rig
        .backend
        .notification_requests
        .load(std::sync::atomic::Ordering::SeqCst);
    rig.core.ingest(event(
        "readReceiptUpdated",
        json!({
            "channelId": null, "directMessageGroupId": GROUP, "lastReadMessageId": "msg-n-3",
            "lastReadAt": "2026-09-22T18:40:00.000Z",
        }),
    ));
    let events = rig.events.take();
    assert!(events.iter().any(|event| matches!(event, CoreEvent::WithdrawNotifications { tag, .. } if *tag == format!("dm:{GROUP}"))));
    let rows = rig.core.notifications().rows;
    assert!(
        rows.iter()
            .filter(|row| row.id != "n-2")
            .all(|row| row.read)
    );
    assert!(
        !rows.iter().find(|row| row.id == "n-2").unwrap().read,
        "another conversation"
    );
    rig.core.run_until_idle().await;
    assert!(
        rig.backend
            .notification_requests
            .load(std::sync::atomic::Ordering::SeqCst)
            > counts_before,
        "the count is read again"
    );

    // A peer's read of the same DM changes nothing of mine.
    rig.core.ingest(new_notification(
        "n-4",
        "DIRECT_MESSAGE",
        None,
        Some(GROUP),
        ALICE,
    ));
    rig.core.ingest(event(
        "readReceiptUpdated",
        json!({
            "channelId": null, "directMessageGroupId": GROUP, "lastReadMessageId": "msg-n-4",
            "lastReadAt": "2026-09-22T18:41:00.000Z", "userId": ALICE,
        }),
    ));
    assert!(
        !rig.core
            .notifications()
            .rows
            .iter()
            .find(|row| row.id == "n-4")
            .unwrap()
            .read
    );
}

#[tokio::test]
async fn reading_a_conversation_withdraws_even_with_no_raised_notification() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![notification(
            "n-1",
            "DIRECT_MESSAGE",
            None,
            Some(GROUP),
            false,
        )],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.events.take();
    let mark = event(
        "readReceiptUpdated",
        json!({
            "channelId": null, "directMessageGroupId": GROUP, "lastReadMessageId": "msg-n-1",
            "lastReadAt": "2026-09-22T18:40:00.000Z",
        }),
    );
    rig.core.ingest(mark.clone());
    assert_eq!(withdrawn(&rig.events.take()), [format!("dm:{GROUP}")]);
    rig.core.ingest(mark);
    assert!(
        withdrawn(&rig.events.take()).is_empty(),
        "the same mark again says nothing"
    );
}

#[tokio::test]
async fn opening_and_focusing_withdraw_only_when_focused() {
    let rig = w2_rig().await;
    rig.core.set_focused(false);
    rig.core.open_conversation(channel()).await.unwrap();
    assert!(
        withdrawn(&rig.events.take()).is_empty(),
        "not while unfocused"
    );
    rig.core.set_focused(true);
    assert_eq!(
        withdrawn(&rig.events.take()),
        [format!("channel:{CHANNEL}")]
    );
    rig.core.set_focused(false);
    assert!(
        withdrawn(&rig.events.take()).is_empty(),
        "losing focus withdraws nothing"
    );

    rig.core.set_focused(true);
    rig.events.take();
    rig.core
        .open_conversation(Conversation::DirectMessage { id: GROUP.into() })
        .await
        .unwrap();
    assert_eq!(withdrawn(&rig.events.take()), [format!("dm:{GROUP}")]);
}

#[tokio::test]
async fn opening_a_thread_does_not_withdraw_its_channels_notifications() {
    let rig = w2_rig().await;
    rig.core.open_conversation(channel()).await.unwrap();
    rig.events.take();
    rig.core
        .open_conversation(Conversation::Thread {
            parent_message_id: "parent-1".into(),
        })
        .await
        .unwrap();
    assert!(withdrawn(&rig.events.take()).is_empty());
}

#[tokio::test]
async fn a_refused_settings_change_puts_back_only_its_own_fields() {
    let rig = w2_rig().await;
    rig.core.notification_settings();
    rig.core.run_until_idle().await;
    rig.backend.w2.fail_next("update_settings", server_error());
    let release_first = rig.backend.w2.hold("update_settings");
    let first = rig
        .core
        .update_notification_settings(NotificationSettingsPatch {
            dnd: Some(true),
            ..Default::default()
        });
    let (first_result, ()) = tokio::join!(first, async {
        tokio::task::yield_now().await;
        let second_answer = settings_json(json!({ "playSound": false }));
        rig.backend.w2.answer("update_settings", second_answer);
        let release_second = rig.backend.w2.hold("update_settings");
        let second = rig
            .core
            .update_notification_settings(NotificationSettingsPatch {
                play_sound: Some(false),
                ..Default::default()
            });
        let (second_result, ()) = tokio::join!(second, async {
            tokio::task::yield_now().await;
            let shown = rig.core.notification_settings().settings;
            assert!(shown.dnd && !shown.play_sound, "both shown");
            release_first.send(()).unwrap();
            for _ in 0..5 {
                tokio::task::yield_now().await;
            }
            let shown = rig.core.notification_settings().settings;
            assert!(!shown.dnd, "the refused change went back");
            assert!(!shown.play_sound, "the other is still shown");
            release_second.send(()).unwrap();
        });
        second_result.unwrap();
    });
    assert!(first_result.is_err());
    let shown = rig.core.notification_settings().settings;
    assert!(!shown.dnd && !shown.play_sound);
    let body = rig
        .backend
        .w2
        .calls()
        .into_iter()
        .find(|call| call.contains("playSound"))
        .unwrap();
    assert!(
        !body.contains("doNotDisturb"),
        "only the fields the change sets: {body}"
    );
}

#[tokio::test]
async fn clearing_a_dnd_time_sends_null_and_a_bad_time_is_refused_here() {
    let rig = w2_rig().await;
    rig.backend
        .w2
        .answer("update_settings", settings_json(json!({})));
    rig.core
        .update_notification_settings(NotificationSettingsPatch {
            dnd_start: Some(String::new()),
            dnd_end: Some(String::new()),
            dnd_timezone: Some(String::new()),
            ..Default::default()
        })
        .await
        .unwrap();
    let body = rig
        .backend
        .w2
        .calls()
        .into_iter()
        .find(|call| call.starts_with("update_settings"))
        .expect("the change reached the server");
    for field in [
        r#""dndStartTime":null"#,
        r#""dndEndTime":null"#,
        r#""dndTimezone":null"#,
    ] {
        assert!(body.contains(field), "{field} in {body}");
    }
    let error = rig
        .core
        .update_notification_settings(NotificationSettingsPatch {
            dnd_end: Some("8am".into()),
            ..Default::default()
        })
        .await;
    assert!(error.is_err());
    assert_eq!(rig.backend.w2.count("update_settings"), 1);
}

#[tokio::test]
async fn a_channel_level_shows_at_once_and_clearing_it_follows_the_default() {
    let rig = w2_rig().await;
    rig.backend.w2.answer("channel_level", Value::Null);
    rig.core.channel_notify_level(CHANNEL.into());
    rig.core.run_until_idle().await;
    let view = rig.core.channel_notify_level(CHANNEL.into());
    assert_eq!(
        (view.state.clone(), view.level, view.effective),
        (LoadState::Ready, None, NotifyLevel::Mentions)
    );
    rig.backend.w2.answer(
        "set_channel_level",
        json!({
            "id": "o", "userId": ME, "channelId": CHANNEL, "level": "all",
            "createdAt": "2026-09-20T10:00:00.000Z", "updatedAt": "2026-09-20T10:00:00.000Z",
        }),
    );
    rig.core
        .set_channel_notify_level(CHANNEL.into(), Some(NotifyLevel::All))
        .await
        .unwrap();
    assert_eq!(
        rig.core.channel_notify_level(CHANNEL.into()).effective,
        NotifyLevel::All
    );
    assert!(
        rig.backend
            .w2
            .calls()
            .contains(&format!("set_channel_level {CHANNEL} all"))
    );
    rig.backend.w2.answer("clear_channel_level", Value::Null);
    rig.core
        .set_channel_notify_level(CHANNEL.into(), None)
        .await
        .unwrap();
    let view = rig.core.channel_notify_level(CHANNEL.into());
    assert_eq!((view.level, view.effective), (None, NotifyLevel::Mentions));

    rig.backend
        .w2
        .fail_next("set_channel_level", server_error());
    assert!(
        rig.core
            .set_channel_notify_level(CHANNEL.into(), Some(NotifyLevel::Muted))
            .await
            .is_err()
    );
    assert_eq!(
        rig.core.channel_notify_level(CHANNEL.into()).level,
        None,
        "rolled back"
    );
}

#[tokio::test]
async fn an_answer_after_sign_out_changes_nothing() {
    let rig = w2_rig().await;
    script_notifications(
        &rig,
        vec![notification(
            "n-1",
            "USER_MENTION",
            Some(CHANNEL),
            None,
            false,
        )],
    );
    rig.core.notifications();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer(
        "mark_read",
        notification("n-1", "USER_MENTION", Some(CHANNEL), None, true),
    );
    let release = rig.backend.w2.hold("mark_read");
    let (result, ()) = tokio::join!(rig.core.mark_notification_read("n-1".into()), async {
        tokio::task::yield_now().await;
        rig.core.sign_out().await.unwrap();
        release.send(()).unwrap();
    });
    result.unwrap();
    assert_eq!(rig.core.badge_count(), 0);
    assert!(rig.core.notifications().rows.is_empty());
}

#[tokio::test]
async fn the_badge_follows_the_count_and_is_zero_signed_out() {
    let rig = w2_unsigned();
    *rig.backend.notification_count.lock().unwrap() = 2;
    let rig = rig.signed_in().await;
    rig.core.badge_count();
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.badge_count(), 2);
    rig.events.take();
    rig.core.ingest(new_notification(
        "n-1",
        "USER_MENTION",
        Some(CHANNEL),
        None,
        ALICE,
    ));
    assert!(viewed(&rig.events.take(), &ViewKey::Badge));
    assert_eq!(rig.core.badge_count(), 3);
    rig.core.sign_out().await.unwrap();
    assert!(viewed(&rig.events.take(), &ViewKey::Badge));
    assert_eq!(rig.core.badge_count(), 0);
}

// --- Presence ---

#[tokio::test]
async fn going_idle_tells_the_transport_and_the_server_once() {
    let rig = w2_rig().await;
    rig.core.set_idle(true);
    rig.core.set_idle(true);
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.realtime
            .calls()
            .iter()
            .filter(|call| *call == "set_idle(true)")
            .count(),
        2
    );
    let sent: Vec<(String, Value)> = rig.realtime.emitted.lock().unwrap().clone();
    let idle: Vec<&Value> = sent
        .iter()
        .filter(|(name, _)| name == "presenceOnline")
        .map(|(_, payload)| payload)
        .collect();
    assert_eq!(idle, [&json!({ "idle": true })]);
    rig.core.set_idle(false);
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.realtime.emitted.lock().unwrap().last().unwrap().1,
        json!({ "idle": false })
    );
}

#[tokio::test]
async fn coming_back_is_sent_at_once_after_signing_in_while_idle() {
    let rig = w2_unsigned();
    rig.core.set_idle(true);
    let rig = rig.signed_in().await;
    rig.core.set_idle(false);
    rig.core.run_until_idle().await;
    let sent = rig.realtime.emitted.lock().unwrap().clone();
    let idle: Vec<&Value> = sent
        .iter()
        .filter(|(name, _)| name == "presenceOnline")
        .map(|(_, payload)| payload)
        .collect();
    assert_eq!(idle, [&json!({ "idle": false })]);
}

#[tokio::test]
async fn a_session_lost_over_the_socket_clears_the_transports_idle() {
    let rig = w2_rig().await;
    rig.core.set_idle(true);
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::AuthLost { reason: None });
    let calls = rig.realtime.calls();
    let last = calls.iter().rfind(|call| call.starts_with("set_idle"));
    assert_eq!(last.map(String::as_str), Some("set_idle(false)"));
}

#[tokio::test]
async fn a_friend_request_from_someone_else_reads_the_list_again_at_once() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.core.friends();
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w2.count("requests"), 1);
    rig.backend.w2.answer(
        "requests",
        json!({
            "sent": [request("r-out", ME, CAROL)],
            "received": [request("r-in", BOB, ME), request("r-dave", DAVE, ME)],
        }),
    );
    rig.events.take();
    for name in [
        "friendRequestSent",
        "friendRequestAccepted",
        "friendRequestDeclined",
        "friendRequestCancelled",
        "friendRemoved",
    ] {
        rig.core.ingest(event(
            name,
            json!({ "friendshipId": "r-dave", "userAId": DAVE, "userBId": ME }),
        ));
        rig.core.run_until_idle().await;
    }
    assert_eq!(
        rig.backend.w2.count("requests"),
        6,
        "each friend event reads the requests again, without the list being shown"
    );
    assert!(viewed(&rig.events.take(), &ViewKey::Friends));
    assert_eq!(rig.core.friends().incoming.len(), 2);
}

#[tokio::test]
async fn a_friend_event_reads_nothing_while_no_list_was_read() {
    let rig = w2_rig().await;
    script_friends(&rig);
    for name in ["friendRequestSent", "friendRemoved"] {
        rig.core.ingest(event(
            name,
            json!({ "friendshipId": "r-dave", "userAId": DAVE, "userBId": ME }),
        ));
        rig.core.run_until_idle().await;
    }
    assert_eq!(rig.backend.w2.count("friends"), 0);
    assert_eq!(rig.backend.w2.count("requests"), 0);
    assert_eq!(rig.backend.w2.count("blocked"), 0);
}

// --- A blocked one-to-one DM (#1259) ---

#[tokio::test]
async fn a_dm_partner_i_blocked_is_named_and_a_group_never_is() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.backend
        .w2
        .answer("blocked", json!([user_entity(ALICE, "alice")]));
    // The first read asks for the block list too, so the DM screen needs no Friends visit.
    assert_eq!(rig.core.dm_blocked_partner(DM_ALICE.into()), None);
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w2.count("blocked"), 1);
    let partner = rig.core.dm_blocked_partner(DM_ALICE.into()).unwrap();
    assert_eq!(partner.id, ALICE);
    // ALICE is in the group too, but a block doesn't stop a group DM.
    assert_eq!(rig.core.dm_blocked_partner(GROUP.into()), None);
    assert_eq!(rig.core.dm_blocked_partner("unknown".into()), None);
}

#[tokio::test]
async fn a_dm_partner_not_blocked_is_none() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.backend
        .w2
        .answer("blocked", json!([user_entity(DAVE, "dave")]));
    rig.core.dm_blocked_partner(DM_ALICE.into());
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.dm_blocked_partner(DM_ALICE.into()), None);
}

#[tokio::test]
async fn blocking_and_unblocking_here_name_and_clear_the_dm_partner() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.core.dm_blocked_partner(DM_ALICE.into());
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.dm_blocked_partner(DM_ALICE.into()), None);

    rig.backend.w2.answer("block", json!({ "success": true }));
    rig.backend
        .w2
        .answer("blocked", json!([user_entity(ALICE, "alice")]));
    rig.events.take();
    rig.core.block_user(ALICE.into()).await.unwrap();
    rig.core.run_until_idle().await;
    assert!(viewed(&rig.events.take(), &ViewKey::Friends));
    assert_eq!(
        rig.core
            .dm_blocked_partner(DM_ALICE.into())
            .map(|user| user.id),
        Some(ALICE.to_owned())
    );

    rig.backend.w2.answer("unblock", json!({ "success": true }));
    rig.backend.w2.answer("blocked", json!([]));
    rig.core.unblock_user(ALICE.into()).await.unwrap();
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.dm_blocked_partner(DM_ALICE.into()), None);
}

#[tokio::test]
async fn a_block_on_another_device_reads_the_block_list_again() {
    let rig = w2_rig().await;
    script_friends(&rig);
    rig.core.dm_blocked_partner(DM_ALICE.into());
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.dm_blocked_partner(DM_ALICE.into()), None);
    let reads = rig.backend.w2.count("blocked");

    // Blocked on the phone: only this user's sessions hear it.
    rig.backend
        .w2
        .answer("blocked", json!([user_entity(ALICE, "alice")]));
    rig.events.take();
    rig.core.ingest(event(
        "userBlocksChanged",
        json!({ "blockedUserId": ALICE, "blocked": true }),
    ));
    rig.core.dm_blocked_partner(DM_ALICE.into());
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w2.count("blocked"), reads + 1);
    assert!(viewed(&rig.events.take(), &ViewKey::Friends));
    assert_eq!(
        rig.core
            .dm_blocked_partner(DM_ALICE.into())
            .map(|user| user.id),
        Some(ALICE.to_owned())
    );

    // And unblocked there.
    rig.backend.w2.answer("blocked", json!([]));
    rig.core.ingest(event(
        "userBlocksChanged",
        json!({ "blockedUserId": ALICE, "blocked": false }),
    ));
    rig.core.dm_blocked_partner(DM_ALICE.into());
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.dm_blocked_partner(DM_ALICE.into()), None);
}

/// A rig whose community `id` lists these text channels, read into core.
async fn with_channels(communities: &[(&str, &[&str])]) -> Rig {
    let rig = w2_rig().await;
    rig.backend.w2.answer("channel_level", Value::Null);
    for (community, channels) in communities {
        *rig.backend.channels.lock().unwrap() = channels
            .iter()
            .map(|id| {
                json!({
                    "id": id, "name": id, "communityId": community, "type": "TEXT",
                    "position": 1, "slowmodeSeconds": 0, "preset": "NORMAL",
                    "isPrivate": false, "createdAt": "2026-09-22T18:00:00.000Z",
                })
            })
            .collect();
        rig.core.channels((*community).into());
        rig.core.run_until_idle().await;
    }
    rig
}

async fn after(rig: &Rig, ms: u64) -> usize {
    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
    rig.core.run_until_idle().await;
    rig.backend.w2.count("channel_level")
}

#[tokio::test(start_paused = true)]
async fn channel_levels_load_one_at_a_time_and_once() {
    let rig = with_channels(&[("one", &["a", "b", "c"])]).await;
    assert_eq!(rig.core.channel_notify_level_known("a".into()), None);
    assert_eq!(after(&rig, 0).await, 0, "looking asks for nothing");

    let core = rig.core.clone();
    let task = tokio::spawn(async move { core.load_channel_levels("one".into()).await });
    assert_eq!(after(&rig, 10).await, 1);
    assert_eq!(after(&rig, 250).await, 2);
    task.await.unwrap();
    assert_eq!(after(&rig, 0).await, 3);
    let known = rig.core.channel_notify_level_known("a".into()).unwrap();
    assert_eq!(known.effective, NotifyLevel::Mentions);

    rig.core.load_channel_levels("one".into()).await;
    assert_eq!(after(&rig, 0).await, 3, "once a session");
}

#[tokio::test(start_paused = true)]
async fn another_community_stops_the_channel_levels_loading() {
    let rig = with_channels(&[("one", &["a", "b", "c"]), ("two", &["d"])]).await;
    let core = rig.core.clone();
    let first = tokio::spawn(async move { core.load_channel_levels("one".into()).await });
    assert_eq!(after(&rig, 10).await, 1);
    rig.core.load_channel_levels("two".into()).await;
    first.await.unwrap();
    assert_eq!(after(&rig, 1000).await, 2, "a, then d");
    assert_eq!(rig.core.channel_notify_level_known("b".into()), None);
}

fn override_json(channel: &str, level: &str) -> Value {
    json!({
        "id": format!("o-{channel}"), "userId": "me", "channelId": channel, "level": level,
        "createdAt": "2026-09-22T18:00:00.000Z", "updatedAt": "2026-09-22T18:00:00.000Z",
    })
}

#[tokio::test(start_paused = true)]
async fn channel_levels_come_in_one_request() {
    let rig = with_channels(&[("one", &["a", "b", "c"])]).await;
    rig.backend.w2.answer(
        "channel_overrides",
        json!([
            override_json("b", "none"),
            override_json("elsewhere", "all")
        ]),
    );
    rig.core.load_channel_levels("one".into()).await;
    assert_eq!(after(&rig, 0).await, 0, "none asked for one by one");
    assert_eq!(rig.backend.w2.count("channel_overrides"), 1);
    let level = |id: &str| rig.core.channel_notify_level_known(id.into()).unwrap();
    assert_eq!(level("b").effective, NotifyLevel::Muted);
    assert_eq!(level("a").level, None);
    assert_eq!(level("c").effective, NotifyLevel::Mentions);

    rig.core.load_channel_levels("one".into()).await;
    assert_eq!(
        rig.backend.w2.count("channel_overrides"),
        1,
        "once a session"
    );
}

#[tokio::test(start_paused = true)]
async fn a_failed_read_of_the_channel_levels_is_asked_again() {
    let rig = with_channels(&[("one", &["a"])]).await;
    rig.backend.w2.answer("channel_overrides", json!([]));
    rig.backend.w2.fail_next(
        "channel_overrides",
        api_error(500, ErrorCode::Unknown("X".into()), "boom"),
    );
    rig.core.load_channel_levels("one".into()).await;
    assert_eq!(after(&rig, 0).await, 0, "not an older server");
    assert_eq!(rig.core.channel_notify_level_known("a".into()), None);

    after(&rig, 0).await;
    rig.clock.advance(5_000);
    rig.core.load_channel_levels("one".into()).await;
    assert!(rig.core.channel_notify_level_known("a".into()).is_some());
}

/// The desktop asks on every unread change: a failure waits, at least as long as the server said.
#[tokio::test(start_paused = true)]
async fn a_failed_read_of_the_channel_levels_waits_as_long_as_the_server_asks() {
    let rig = with_channels(&[("one", &["a"])]).await;
    rig.backend.w2.answer("channel_overrides", json!([]));
    let mut limited = api_error(429, ErrorCode::Unknown("X".into()), "slow down");
    limited.retry_after_ms = Some(30_000);
    rig.backend.w2.fail_next("channel_overrides", limited);
    rig.core.load_channel_levels("one".into()).await;
    rig.core.load_channel_levels("one".into()).await;
    rig.clock.advance(29_000);
    rig.core.load_channel_levels("one".into()).await;
    assert_eq!(rig.backend.w2.count("channel_overrides"), 1);
    rig.clock.advance(1_000);
    rig.core.load_channel_levels("one".into()).await;
    assert_eq!(rig.backend.w2.count("channel_overrides"), 2);
    assert!(rig.core.channel_notify_level_known("a".into()).is_some());
}

#[tokio::test(start_paused = true)]
async fn a_level_set_here_while_all_of_them_are_read_is_not_overwritten() {
    let rig = with_channels(&[("one", &["a"])]).await;
    rig.backend
        .w2
        .answer("channel_overrides", json!([override_json("a", "none")]));
    rig.backend
        .w2
        .answer("set_channel_level", override_json("a", "all"));
    let release = rig.backend.w2.hold("channel_overrides");
    tokio::join!(rig.core.load_channel_levels("one".into()), async {
        tokio::task::yield_now().await;
        rig.core
            .set_channel_notify_level("a".into(), Some(NotifyLevel::All))
            .await
            .unwrap();
        release.send(()).unwrap();
    });
    rig.core.run_until_idle().await;
    let level = rig.core.channel_notify_level_known("a".into()).unwrap();
    assert_eq!(level.level, Some(NotifyLevel::All));
}

#[tokio::test]
async fn marking_a_community_leaves_another_community_and_a_dm_unread() {
    let rig = w2_unsigned();
    rig.backend.unread.lock().unwrap().extend(
        [
            ("channelId", "here"),
            ("channelId", "far"),
            ("directMessageGroupId", GROUP),
        ]
        .map(|(field, id)| json!({ field: id, "unreadCount": 2, "mentionCount": 1 })),
    );
    let rig = rig.signed_in().await;
    for (community, id) in [("one", "here"), ("two", "far")] {
        *rig.backend.channels.lock().unwrap() = vec![json!({
            "id": id, "name": id, "communityId": community, "type": "TEXT", "position": 1,
            "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        })];
        rig.core.channels(community.into());
        rig.core.run_until_idle().await;
    }
    rig.core.dm_list();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer(
        "mark_community",
        json!([{ "channelId": "here", "lastReadMessageId": "h-1",
                 "lastReadAt": "2026-09-22T19:00:00.000Z" }]),
    );
    *rig.backend.unread_error.lock().unwrap() = Some(server_error());

    rig.core.mark_community_read("one".into()).await.unwrap();
    rig.core.run_until_idle().await;
    let unread = |community: &str| rig.core.channels(community.into())[0].unread_count;
    assert_eq!((unread("one"), unread("two")), (0, 2));
    let dms = rig.core.dm_list();
    let trip = dms.rows.iter().find(|row| row.id == GROUP).unwrap();
    assert_eq!((trip.unread, trip.mentions), (2, 1));
}

#[tokio::test(start_paused = true)]
async fn channel_levels_answered_after_sign_out_leave_nothing_behind() {
    let rig = with_channels(&[("one", &["a"])]).await;
    rig.backend.w2.answer("channel_overrides", json!([]));
    let release = rig.backend.w2.hold("channel_overrides");
    tokio::join!(rig.core.load_channel_levels("one".into()), async {
        tokio::task::yield_now().await;
        rig.core.sign_out().await.unwrap();
        release.send(()).unwrap();
    });
    assert_eq!(rig.core.channel_notify_level_known("a".into()), None);
}

// Levels and settings changed on another device (#1556).

fn level_event(channel: &str, level: Option<&str>) -> semaphore_core::realtime::RealtimeEvent {
    event(
        "channelNotificationLevelUpdated",
        json!({ "channelId": channel, "level": level }),
    )
}

fn settings_event(overrides: Value) -> semaphore_core::realtime::RealtimeEvent {
    event("notificationSettingsUpdated", settings_json(overrides))
}

fn known(rig: &Rig, id: &str) -> (Option<NotifyLevel>, NotifyLevel) {
    let view = rig.core.channel_notify_level_known(id.into()).unwrap();
    (view.level, view.effective)
}

#[tokio::test(start_paused = true)]
async fn a_level_and_the_default_changed_elsewhere_apply_without_a_read() {
    let rig = with_channels(&[("one", &["a", "b"])]).await;
    rig.backend.w2.answer("channel_overrides", json!([]));
    rig.backend.w2.answer("settings", settings_json(json!({})));
    rig.core.load_channel_levels("one".into()).await;
    rig.core.run_until_idle().await;
    let reads = rig.backend.w2.calls().len();

    rig.core.ingest(level_event("a", Some("all")));
    rig.core
        .ingest(settings_event(json!({ "defaultChannelLevel": "none" })));
    rig.core.run_until_idle().await;
    assert_eq!(known(&rig, "a"), (Some(NotifyLevel::All), NotifyLevel::All));
    assert_eq!(known(&rig, "b"), (None, NotifyLevel::Muted));

    rig.core.ingest(level_event("a", None));
    rig.core.run_until_idle().await;
    assert_eq!(known(&rig, "a"), (None, NotifyLevel::Muted));
    assert_eq!(rig.backend.w2.calls().len(), reads, "nothing was read");
}

#[tokio::test]
async fn an_older_answer_does_not_replace_a_level_changed_while_it_was_read() {
    let rig = w2_rig().await;
    rig.backend.w2.answer("channel_level", Value::Null);
    let release = rig.backend.w2.hold_answer("channel_level");
    rig.core.channel_notify_level(CHANNEL.into());
    tokio::task::yield_now().await;
    rig.core.ingest(level_event(CHANNEL, Some("none")));
    release.send(()).unwrap();
    rig.core.run_until_idle().await;
    assert_eq!(known(&rig, CHANNEL).0, Some(NotifyLevel::Muted));
    assert_eq!(rig.backend.w2.count("channel_level"), 1);
}

#[tokio::test(start_paused = true)]
async fn an_older_answer_for_all_the_levels_does_not_replace_a_newer_one() {
    let rig = with_channels(&[("one", &["a"])]).await;
    rig.backend
        .w2
        .answer("channel_overrides", json!([override_json("a", "all")]));
    let release = rig.backend.w2.hold_answer("channel_overrides");
    tokio::join!(rig.core.load_channel_levels("one".into()), async {
        tokio::task::yield_now().await;
        rig.core.ingest(level_event("a", Some("none")));
        release.send(()).unwrap();
    });
    rig.core.run_until_idle().await;
    assert_eq!(known(&rig, "a").0, Some(NotifyLevel::Muted));
}

#[tokio::test]
async fn an_older_answer_does_not_replace_settings_saved_while_they_were_read() {
    let rig = w2_rig().await;
    let release = rig.backend.w2.hold_answer("settings");
    rig.core.invalidate(&semaphore_core::cache::keys::op(
        "notificationsControllerGetSettings",
    ));
    tokio::task::yield_now().await;
    rig.core
        .ingest(settings_event(json!({ "defaultChannelLevel": "none" })));
    release.send(()).unwrap();
    rig.core.run_until_idle().await;
    let view = rig.core.notification_settings();
    assert_eq!(view.settings.default_level, NotifyLevel::Muted);
}

#[tokio::test]
async fn the_answer_of_a_change_here_does_not_replace_a_later_one_heard_meanwhile() {
    let rig = w2_rig().await;
    rig.backend
        .w2
        .answer("set_channel_level", override_json(CHANNEL, "all"));
    let release = rig.backend.w2.hold("set_channel_level");
    let (result, ()) = tokio::join!(
        rig.core
            .set_channel_notify_level(CHANNEL.into(), Some(NotifyLevel::All)),
        async {
            tokio::task::yield_now().await;
            // Ours, then another device's after it: both before our answer.
            rig.core.ingest(level_event(CHANNEL, Some("all")));
            rig.core.ingest(level_event(CHANNEL, Some("none")));
            release.send(()).unwrap();
        }
    );
    result.unwrap();
    assert_eq!(known(&rig, CHANNEL).0, Some(NotifyLevel::Muted));
}

#[tokio::test(start_paused = true)]
async fn a_channel_that_arrives_after_the_levels_gets_its_own() {
    let rig = with_channels(&[("one", &["a"])]).await;
    rig.core
        .ingest(settings_event(json!({ "defaultChannelLevel": "none" })));
    rig.backend.w2.answer("channel_overrides", json!([]));
    rig.core.load_channel_levels("one".into()).await;
    rig.core.run_until_idle().await;

    // "new" is new; "back" was hidden when the levels were read and has an override.
    let mut list = rig.backend.channels.lock().unwrap().clone();
    for id in ["new", "back"] {
        let mut channel = list[0].clone();
        channel["id"] = json!(id);
        channel["name"] = json!(id);
        list.push(channel);
    }
    *rig.backend.channels.lock().unwrap() = list;
    rig.core.invalidate(&semaphore_core::cache::keys::scoped(
        "channelsControllerFindAllForCommunity",
        "one",
    ));
    rig.core.channels("one".into());
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.channel_notify_level_known("new".into()), None);

    rig.backend
        .w2
        .answer("channel_overrides", json!([override_json("back", "all")]));
    rig.core.load_channel_levels("one".into()).await;
    rig.core.run_until_idle().await;
    assert_eq!(known(&rig, "new"), (None, NotifyLevel::Muted));
    assert_eq!(known(&rig, "back").0, Some(NotifyLevel::All));
    assert_eq!(rig.backend.w2.count("channel_overrides"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_reconnect_reads_the_stale_levels_of_every_community_in_one_request() {
    let rig = with_channels(&[("one", &["a"]), ("two", &["b"])]).await;
    rig.backend
        .w2
        .answer("channel_overrides", json!([override_json("a", "none")]));
    rig.backend.w2.answer("settings", settings_json(json!({})));
    rig.core.load_channel_levels("one".into()).await;
    rig.core.load_channel_levels("two".into()).await;
    rig.core.run_until_idle().await;
    let settings_reads = rig.backend.w2.count("settings");
    let level_reads = rig.backend.w2.count("channel_overrides");

    // Unmuted here and muted there while offline; nothing asks for either community afterwards.
    rig.backend
        .w2
        .answer("channel_overrides", json!([override_json("b", "none")]));
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.core.run_until_idle().await;
    assert!(rig.backend.w2.count("settings") > settings_reads);
    assert_eq!(known(&rig, "a").0, None);
    assert_eq!(known(&rig, "b").0, Some(NotifyLevel::Muted));
    assert_eq!(rig.backend.w2.count("channel_overrides"), level_reads + 1);
}

#[tokio::test(start_paused = true)]
async fn a_reconnect_tells_the_channel_list_of_a_stale_level() {
    // No unread counts, whose going stale would tell every list anyway.
    let rig = w2_unsigned();
    *rig.backend.unread_error.lock().unwrap() = Some(server_error());
    let rig = rig.signed_in().await;
    *rig.backend.channels.lock().unwrap() = vec![json!({
        "id": "a", "name": "a", "communityId": "one", "type": "TEXT", "position": 1,
        "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })];
    rig.core.channels("one".into());
    rig.core.run_until_idle().await;
    // A level heard, so nothing but the level itself is cached for the channel.
    rig.core.ingest(level_event("a", Some("none")));
    rig.core.run_until_idle().await;
    rig.events.take();

    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    let list = ViewKey::Channels {
        community_id: "one".into(),
    };
    assert!(viewed(&rig.events.take(), &list));
}

#[tokio::test(start_paused = true)]
async fn a_list_of_levels_asked_for_before_a_gap_is_read_again() {
    let rig = with_channels(&[("one", &["a"])]).await;
    rig.backend.w2.answer("channel_overrides", json!([]));
    let release = rig.backend.w2.hold_answer("channel_overrides");
    tokio::join!(rig.core.load_channel_levels("one".into()), async {
        tokio::task::yield_now().await;
        rig.core.ingest(dropped());
        rig.backend
            .w2
            .answer("channel_overrides", json!([override_json("a", "none")]));
        rig.core.ingest(connected());
        rig.core.ingest(subscribed());
        release.send(()).unwrap();
    });
    rig.core.run_until_idle().await;
    assert_eq!(known(&rig, "a").0, Some(NotifyLevel::Muted));
    assert_eq!(rig.backend.w2.count("channel_overrides"), 2);
}

#[tokio::test(start_paused = true)]
async fn several_communities_asking_at_once_share_one_request() {
    let rig = with_channels(&[("one", &["a"]), ("two", &["b"])]).await;
    rig.backend.w2.answer("channel_overrides", json!([]));
    let release = rig.backend.w2.hold("channel_overrides");
    let ask = |community: &str| rig.core.load_channel_levels(community.into());
    tokio::join!(
        ask("one"),
        ask("two"),
        ask("one"),
        ask("two"),
        ask("one"),
        async {
            tokio::task::yield_now().await;
            release.send(()).unwrap();
        }
    );
    assert_eq!(rig.backend.w2.count("channel_overrides"), 1);
    assert_eq!(known(&rig, "a").0, None);
    assert_eq!(known(&rig, "b").0, None);
}

#[tokio::test(start_paused = true)]
async fn leaving_a_community_forgets_its_channel_levels() {
    let rig = with_channels(&[("one", &["a"])]).await;
    rig.backend
        .w2
        .answer("channel_overrides", json!([override_json("a", "none")]));
    rig.core.load_channel_levels("one".into()).await;
    // Heard for a channel no list here has: whose it is isn't known, so it goes too.
    rig.core.ingest(level_event("unlisted", Some("none")));
    rig.core.run_until_idle().await;

    rig.core.ingest(event(
        "userKicked",
        json!({ "communityId": "one", "userId": ME, "moderatorId": "mod", "reason": null }),
    ));
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.channel_notify_level_known("a".into()), None);
    assert_eq!(rig.core.channel_notify_level_known("unlisted".into()), None);

    // Back in: the server removed the override with the membership.
    rig.backend.w2.answer("channel_overrides", json!([]));
    rig.core.channels("one".into());
    rig.core.run_until_idle().await;
    rig.core.load_channel_levels("one".into()).await;
    assert_eq!(known(&rig, "a").0, None);
}

#[tokio::test]
async fn two_quick_level_changes_never_show_the_first_again() {
    let rig = w2_rig().await;
    rig.backend
        .w2
        .answer("set_channel_level", override_json(CHANNEL, "all"));
    rig.core
        .set_channel_notify_level(CHANNEL.into(), Some(NotifyLevel::All))
        .await
        .unwrap();
    rig.backend
        .w2
        .answer("set_channel_level", override_json(CHANNEL, "none"));
    let release = rig.backend.w2.hold("set_channel_level");
    let (result, ()) = tokio::join!(
        rig.core
            .set_channel_notify_level(CHANNEL.into(), Some(NotifyLevel::Muted)),
        async {
            tokio::task::yield_now().await;
            // The first one's echo, before the second is answered or echoed.
            rig.core.ingest(level_event(CHANNEL, Some("all")));
            release.send(()).unwrap();
        }
    );
    result.unwrap();
    assert_eq!(known(&rig, CHANNEL).0, Some(NotifyLevel::Muted));
}

/// A settings row saved `seconds` after the rig's first one.
fn saved_at(seconds: u8, level: &str) -> Value {
    settings_json(json!({
        "defaultChannelLevel": level,
        "updatedAt": format!("2026-09-20T10:00:0{seconds}.000Z"),
    }))
}

/// A change made here, answered after `events` were heard: the default level shown then.
async fn level_after_a_change(answer: Value, events: Vec<Value>) -> NotifyLevel {
    let rig = w2_rig().await;
    rig.core.notification_settings();
    rig.core.run_until_idle().await;
    rig.backend.w2.answer("update_settings", answer);
    let release = rig.backend.w2.hold("update_settings");
    let patch = NotificationSettingsPatch {
        default_level: Some(NotifyLevel::Muted),
        ..Default::default()
    };
    let (result, ()) = tokio::join!(rig.core.update_notification_settings(patch), async {
        tokio::task::yield_now().await;
        for row in events {
            rig.core.ingest(event("notificationSettingsUpdated", row));
        }
        release.send(()).unwrap();
    });
    result.unwrap();
    rig.core.notification_settings().settings.default_level
}

#[tokio::test]
async fn the_answer_of_a_settings_change_here_does_not_replace_a_later_one_heard_meanwhile() {
    let events = vec![saved_at(1, "none"), saved_at(2, "all")];
    let shown = level_after_a_change(saved_at(1, "none"), events).await;
    assert_eq!(shown, NotifyLevel::All);
}

#[tokio::test]
async fn an_earlier_settings_echo_does_not_replace_a_later_change_here() {
    // The first switch's echo arrives before the second one's answer.
    let shown = level_after_a_change(saved_at(2, "none"), vec![saved_at(1, "all")]).await;
    assert_eq!(shown, NotifyLevel::Muted);
}

/// A group made, joined or left elsewhere has no message to bring it: the events read the list again.
#[tokio::test]
async fn a_dm_group_event_reads_the_list_again() {
    let rig = w2_rig().await;
    rig.core.dm_list();
    rig.core.run_until_idle().await;
    let events = [
        (
            "dmGroupCreated",
            json!({ "groupId": "g-new", "memberIds": [ME] }),
        ),
        (
            "dmGroupMemberAdded",
            json!({ "groupId": GROUP, "userIds": [BOB] }),
        ),
        (
            "dmGroupMemberLeft",
            json!({ "groupId": GROUP, "userId": BOB }),
        ),
    ];
    for (read, (name, payload)) in events.into_iter().enumerate() {
        rig.core.ingest(event(name, payload));
        rig.core.run_until_idle().await;
        assert_eq!(rig.backend.w2.count("dms"), read + 2, "{name}");
    }
}

//! Role colours and groups (#1285): the styles and online members joined into the member list,
//! kept by socket events, and a role's colour in the editor. The winner rules' table is a unit
//! test in `commands/role_styles.rs`.

mod common;

use common::w5a::channel_json;
use common::w5b::{refusal, role_json, user_roles_json};
use common::*;
use semaphore_core::cache::keys;
use semaphore_core::model::{ColourChange, LoadState, MemberList, MemberView, RolePatch, ViewKey};
use semaphore_core::platform::{CoreError, CoreEvent};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const C: &str = "comm";
const AT: &str = "2026-09-22T18:00:00.000Z";

fn user(id: &str) -> Value {
    json!({ "id": id, "username": id, "role": "USER", "displayName": null,
            "avatarUrl": null, "bannerUrl": null, "lastSeen": null, "bio": null, "status": null })
}

fn role(id: &str, position: i64, colour: Option<&str>, hoist: Option<bool>) -> Value {
    let mut role = json!({
        "id": id, "name": id, "position": position, "isDefault": false, "hoist": false,
        "actions": [], "createdAt": AT, "colour": colour,
    });
    if let Some(hoist) = hoist {
        role["hoist"] = hoist.into();
    }
    role
}

fn membership(id: &str, roles: Value) -> Value {
    json!({ "id": format!("m-{id}"), "userId": id, "communityId": C, "joinedAt": AT,
            "roles": roles, "user": user(id) })
}

fn style(id: &str, position: i64, colour: Option<&str>, hoist: bool, users: &[&str]) -> Value {
    json!({ "id": id, "name": id, "position": position, "colour": colour, "hoist": hoist,
            "userIds": users })
}

fn online(ids: &[&str], total: usize) -> Value {
    let members: Vec<Value> = ids
        .iter()
        .map(|id| json!({ "userId": id, "joinedAt": AT, "idle": false, "user": user(id) }))
        .collect();
    json!({ "members": members, "total": total, "truncated": total > ids.len() })
}

fn styles(rig: &Rig, roles: Value) {
    *rig.backend.role_styles.lock().unwrap() = Some(json!({ "roles": roles }));
}

/// `ann` (an admin, coloured) and `bo` loaded; `late` online beyond the loaded page.
async fn rig() -> Rig {
    let rig = Rig::new().signed_in().await;
    *rig.backend.members.lock().unwrap() =
        vec![membership("ann", json!([])), membership("bo", json!([]))];
    styles(
        &rig,
        json!([
            style("admin", 10, Some("#e5484d"), true, &["ann", "late"]),
            style("plain", 30, None, true, &[]),
        ]),
    );
    *rig.backend.online_members.lock().unwrap() = Some(online(&["ann", "late"], 2));
    rig
}

async fn read(rig: &mut Rig) -> MemberList {
    rig.core.members(C.into());
    rig.settle().await;
    rig.core.members(C.into()).expect("members")
}

fn find<'a>(list: &'a MemberList, id: &str) -> &'a MemberView {
    list.members
        .iter()
        .find(|member| member.user.id == id)
        .unwrap_or_else(|| panic!("{id} listed"))
}

fn group(member: &MemberView) -> Option<&str> {
    member.display_role.as_ref().map(|role| role.id.as_str())
}

fn send(rig: &Rig, name: &str, payload: Value) {
    rig.core.ingest(event(name, payload));
}

fn assigned(rig: &Rig, name: &str, role: &str, user: &str) {
    send(
        rig,
        name,
        json!({ "communityId": C, "userId": user, "roleId": role, "roleName": role }),
    );
}

#[tokio::test]
async fn a_late_joiner_is_in_their_group_and_nobody_is_listed_twice() {
    let mut rig = rig().await;
    let list = read(&mut rig).await;
    assert_eq!(list.members.len(), 3);
    assert_eq!(list.online_total, Some(2));
    assert!(!list.online_truncated);
    let late = find(&list, "late");
    assert!(late.online);
    assert_eq!(group(late), Some("admin"));
    assert_eq!(late.colour.as_deref(), Some("#e5484d"));
    assert_eq!(late.roles.len(), 1);
    assert_eq!(group(find(&list, "bo")), None);
    assert_eq!(find(&list, "bo").colour, None);
    assert_eq!(
        rig.core
            .author_colours(C.into())
            .get("ann")
            .map(String::as_str),
        Some("#e5484d")
    );
}

#[tokio::test]
async fn a_refusal_groups_by_the_rows_own_roles_and_is_not_asked_twice() {
    let mut rig = Rig::new().signed_in().await;
    *rig.backend.members.lock().unwrap() = vec![membership(
        "ann",
        json!([
            role("mod", 20, None, Some(true)),
            role("fan", 50, None, None)
        ]),
    )];
    let list = read(&mut rig).await;
    assert_eq!(group(find(&list, "ann")), Some("mod"));
    assert_eq!(find(&list, "ann").colour, None);
    assert_eq!(list.online_total, None);
    assert!(rig.core.author_colours(C.into()).is_empty());
    read(&mut rig).await;
    assert_eq!(rig.backend.w5b.count("styles"), 1);
    assert_eq!(rig.backend.w5b.count("online"), 1);
    assert_eq!(
        rig.core.load_state(ViewKey::Members {
            community_id: C.into()
        }),
        LoadState::Ready
    );
}

#[tokio::test]
async fn without_styles_the_rows_hoist_and_colour_decide() {
    let mut rig = Rig::new().signed_in().await;
    *rig.backend.members.lock().unwrap() = vec![membership(
        "ann",
        json!([
            role("quiet", 20, Some("#111111"), Some(false)),
            role("shown", 30, Some("#222222"), Some(true)),
        ]),
    )];
    *rig.backend.role_styles_error.lock().unwrap() = Some(refusal(403, "no"));
    let list = read(&mut rig).await;
    assert_eq!(group(find(&list, "ann")), Some("shown"));
    assert_eq!(find(&list, "ann").colour.as_deref(), Some("#111111"));
}

#[tokio::test]
async fn a_passing_failure_is_retried_rather_than_taken_as_final() {
    let mut rig = rig().await;
    *rig.backend.role_styles_error.lock().unwrap() = Some(refusal(500, "boom"));
    let list = read(&mut rig).await;
    assert_eq!(find(&list, "ann").colour, None);
    let key = keys::scoped(keys::ROLE_STYLES, C);
    assert_eq!(rig.core.query_state(&key), None);
    assert!(rig.core.query_retry_at(&key).is_some());

    *rig.backend.role_styles_error.lock().unwrap() = None;
    rig.clock
        .0
        .fetch_add(3_600_000, std::sync::atomic::Ordering::SeqCst);
    rig.core.retry_due_queries();
    rig.settle().await;
    let list = read(&mut rig).await;
    assert_eq!(find(&list, "ann").colour.as_deref(), Some("#e5484d"));
}

#[tokio::test]
async fn assigning_patches_the_styles_and_a_role_change_reads_them_again() {
    let mut rig = rig().await;
    read(&mut rig).await;

    assigned(&rig, "roleAssigned", "admin", "bo");
    let events = rig.settle().await;
    assert!(events.contains(&CoreEvent::ViewChanged {
        view: ViewKey::RoleStyles {
            community_id: C.into()
        }
    }));
    assert_eq!(group(find(&read(&mut rig).await, "bo")), Some("admin"));
    assigned(&rig, "roleUnassigned", "admin", "bo");
    // A role that isn't listed has no style.
    assigned(&rig, "roleAssigned", "unlisted", "bo");
    rig.settle().await;
    assert_eq!(group(find(&read(&mut rig).await, "bo")), None);
    assert_eq!(rig.backend.w5b.count("styles"), 1);

    styles(
        &rig,
        json!([style("admin", 10, Some("#30a46c"), false, &["ann"])]),
    );
    send(
        &rig,
        "roleUpdated",
        json!({ "communityId": C, "roleId": "admin", "roleName": "admin" }),
    );
    rig.settle().await;
    let list = read(&mut rig).await;
    assert_eq!(rig.backend.w5b.count("styles"), 2);
    assert_eq!(find(&list, "ann").colour.as_deref(), Some("#30a46c"));
    assert_eq!(group(find(&list, "ann")), None);
}

#[tokio::test]
async fn an_event_during_the_first_load_is_not_lost() {
    let mut rig = rig().await;
    let (release, gate) = tokio::sync::oneshot::channel();
    *rig.backend.styles_gate.lock().unwrap() = Some(gate);
    rig.core.members(C.into());
    let core = rig.core.clone();
    let drive = async move { core.run_until_idle().await };
    let meanwhile = async {
        tokio::task::yield_now().await;
        // Nothing is drawn until the first styles are in.
        assert!(rig.core.members(C.into()).is_none());
        styles(
            &rig,
            json!([style("admin", 10, None, true, &["ann", "bo"])]),
        );
        assigned(&rig, "roleAssigned", "admin", "bo");
        release.send(()).unwrap();
    };
    tokio::join!(drive, meanwhile);
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("styles"), 2);
    assert_eq!(group(find(&read(&mut rig).await, "bo")), Some("admin"));
}

#[tokio::test(start_paused = true)]
async fn leaving_drops_the_member_and_reads_the_online_list_again_later() {
    let mut rig = rig().await;
    read(&mut rig).await;
    *rig.backend.online_members.lock().unwrap() = Some(online(&["ann"], 1));
    send(
        &rig,
        "userKicked",
        json!({ "communityId": C, "userId": "late",
        "moderatorId": "ann", "reason": null }),
    );
    // At once, before the refetch.
    let list = rig.core.members(C.into()).unwrap();
    assert_eq!(list.online_total, Some(1));
    assert!(!rig.core.author_colours(C.into()).contains_key("late"));
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("online"), 2);
}

#[tokio::test(start_paused = true)]
async fn presence_moves_known_people_and_strangers_ask_for_nothing() {
    let mut rig = rig().await;
    read(&mut rig).await;
    send(&rig, "userOffline", json!({ "userId": "late" }));
    send(
        &rig,
        "userOnline",
        json!({ "userId": "ann", "status": "idle" }),
    );
    // A friend in no community of ours: all members are loaded, so they aren't one.
    send(
        &rig,
        "userOnline",
        json!({ "userId": "stranger", "status": "online" }),
    );
    rig.settle().await;
    let list = read(&mut rig).await;
    assert_eq!(list.online_total, Some(1));
    assert!(find(&list, "ann").idle);
    assert_eq!(rig.backend.w5b.count("online"), 1);
    assert_eq!(rig.backend.w5b.count("community_presence"), 0);

    // A loaded member the online list lacks: it is read again.
    send(
        &rig,
        "userOnline",
        json!({ "userId": "bo", "status": "online" }),
    );
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("online"), 2);
}

#[tokio::test(start_paused = true)]
async fn with_more_members_than_are_loaded_the_server_says_who_belongs() {
    let mut rig = Rig::new().signed_in().await;
    *rig.backend.members.lock().unwrap() = (0..1200)
        .map(|n| membership(&format!("u{n}"), json!([])))
        .collect();
    styles(&rig, json!([style("admin", 10, None, true, &["u1100"])]));
    *rig.backend.online_members.lock().unwrap() = Some(online(&["u1100"], 1));
    let list = read(&mut rig).await;
    assert_eq!(list.members.len(), 1001);
    assert!(list.truncated);
    assert_eq!(group(find(&list, "u1100")), Some("admin"));

    send(
        &rig,
        "userOnline",
        json!({ "userId": "stranger", "status": "online" }),
    );
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("community_presence"), 1);
    assert_eq!(rig.backend.w5b.count("online"), 1);

    *rig.backend.community_online.lock().unwrap() = vec!["u1150".into()];
    send(
        &rig,
        "userOnline",
        json!({ "userId": "u1150", "status": "online" }),
    );
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("online"), 2);
}

#[tokio::test]
async fn a_patch_keeps_an_off_screen_entry_stale() {
    let mut rig = rig().await;
    read(&mut rig).await;
    let key = keys::scoped(keys::ROLE_STYLES, C);
    // A gap marks it stale and reads nothing until it is shown.
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    assert_eq!(rig.core.query_state(&key), Some(true));
    assigned(&rig, "roleAssigned", "admin", "bo");
    rig.settle().await;
    assert_eq!(rig.core.query_state(&key), Some(true));
    read(&mut rig).await;
    assert_eq!(rig.backend.w5b.count("styles"), 2);
}

async fn editor() -> Rig {
    let mut rig = Rig::new().signed_in().await;
    rig.backend.w5b.answer(
        "my_roles comm",
        user_roles_json("me", C, &[role_json("admin", 1, &["UPDATE_ROLE"])]),
    );
    let mut stored = role_json("crew", 5, &["SPEAK"]);
    stored["colour"] = "#111111".into();
    stored["hoist"] = false.into();
    rig.backend
        .w5b
        .answer("roles comm", json!({ "communityId": C, "roles": [stored] }));
    rig.core.roles(C.into());
    rig.settle().await;
    let row = rig.core.roles(C.into()).roles.remove(0);
    assert_eq!((row.colour.as_deref(), row.hoist), (Some("#111111"), false));
    rig
}

fn set(value: &str) -> ColourChange {
    ColourChange::Set {
        value: value.into(),
    }
}

async fn saved(rig: &Rig, patch: RolePatch) -> (Result<bool, CoreError>, Value) {
    let mut answer = role_json("crew", 5, &["SPEAK"]);
    answer["colour"] = Value::Null;
    rig.backend.w5b.answer("update_role comm crew", answer);
    let result = rig.core.update_role(C.into(), "crew".into(), patch).await;
    let body = rig
        .backend
        .w5b
        .calls()
        .iter()
        .rev()
        .find_map(|call| call.strip_prefix("update_role comm crew "))
        .map(|body| serde_json::from_str(body).expect("a JSON body"))
        .expect("sent");
    (result, body)
}

#[tokio::test]
async fn a_colour_edit_sends_what_changed_with_what_it_started_from() {
    let rig = editor().await;
    let (_, body) = saved(
        &rig,
        RolePatch {
            colour: set("#AABBCC"),
            base_colour: set("#111111"),
            hoist: Some(true),
            base_hoist: Some(false),
            ..RolePatch::default()
        },
    )
    .await;
    assert_eq!(
        body,
        json!({ "colour": "#aabbcc", "baseColour": "#111111", "hoist": true, "baseHoist": false })
    );
    // Cleared, with the base taken from the role core read.
    let (_, body) = saved(
        &rig,
        RolePatch {
            colour: ColourChange::Clear,
            ..RolePatch::default()
        },
    )
    .await;
    assert_eq!(body, json!({ "colour": null, "baseColour": "#111111" }));
    // As opened: neither is sent.
    let (_, body) = saved(
        &rig,
        RolePatch {
            colour: ColourChange::Clear,
            base_colour: ColourChange::Clear,
            hoist: Some(false),
            ..RolePatch::default()
        },
    )
    .await;
    assert_eq!(body, json!({}));
}

#[tokio::test]
async fn a_role_that_changed_comes_back_with_what_is_saved_now() {
    let rig = editor().await;
    let patch = || RolePatch {
        colour: set("#222222"),
        ..RolePatch::default()
    };
    rig.backend.w5b.fail_next(
        "update_role comm crew",
        refusal(409, "The role changed, reload and try again"),
    );
    let mut now = role_json("crew", 5, &["SPEAK"]);
    now["colour"] = "#333333".into();
    now["hoist"] = true.into();
    rig.backend
        .w5b
        .answer("roles comm", json!({ "communityId": C, "roles": [now] }));
    let error = rig
        .core
        .update_role(C.into(), "crew".into(), patch())
        .await
        .unwrap_err();
    assert_eq!(
        error,
        CoreError::RoleChanged {
            message: "The role changed, reload and try again".into(),
            colour: Some("#333333".into()),
            hoist: Some(true),
        }
    );
    // A taken name is the server's other 409.
    rig.backend.w5b.fail_next(
        "update_role comm crew",
        refusal(409, "Role with name \"x\" already exists in this community"),
    );
    let error = rig
        .core
        .update_role(C.into(), "crew".into(), patch())
        .await
        .unwrap_err();
    assert!(matches!(error, CoreError::Refused { .. }), "{error:?}");
}

/// 5,000 holders of one styled role: joined, not scanned per member.
#[tokio::test]
async fn five_thousand_holders() {
    let mut rig = Rig::new().signed_in().await;
    let ids: Vec<String> = (0..5000).map(|n| format!("u{n}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    *rig.backend.members.lock().unwrap() = ids[..1000]
        .iter()
        .map(|id| membership(id, json!([])))
        .collect();
    styles(
        &rig,
        json!([style("admin", 10, Some("#e5484d"), true, &ids)]),
    );
    *rig.backend.online_members.lock().unwrap() = Some(online(&ids[4000..], 5000));
    let list = read(&mut rig).await;
    assert_eq!(list.members.len(), 2000);
    assert!(list.online_truncated);
    assert_eq!(list.online_total, Some(5000));
    assert_eq!(rig.core.author_colours(C.into()).len(), 5000);
}

fn members_view() -> ViewKey {
    ViewKey::Members {
        community_id: C.into(),
    }
}

fn changed(view: ViewKey) -> CoreEvent {
    CoreEvent::ViewChanged { view }
}

/// A few turns for everything that isn't held at a gate to finish.
async fn turns() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

fn gate(slot: &std::sync::Mutex<Option<oneshot::Receiver<()>>>) -> oneshot::Sender<()> {
    let (release, gate) = oneshot::channel();
    *slot.lock().unwrap() = Some(gate);
    release
}

#[tokio::test]
async fn a_failed_styles_read_tells_the_member_list() {
    let mut rig = rig().await;
    *rig.backend.role_styles_error.lock().unwrap() = Some(refusal(500, "boom"));
    let release = gate(&rig.backend.styles_gate);
    rig.core.members(C.into());
    let core = rig.core.clone();
    let meanwhile = async {
        turns().await;
        assert!(rig.core.members(C.into()).is_none());
        rig.events.take();
        release.send(()).unwrap();
    };
    tokio::join!(core.run_until_idle(), meanwhile);
    assert!(rig.settle().await.contains(&changed(members_view())));
    assert!(rig.core.members(C.into()).is_some());
}

#[tokio::test]
async fn a_reconnect_after_a_failed_first_load_keeps_the_list_drawn() {
    let mut rig = rig().await;
    *rig.backend.role_styles_error.lock().unwrap() = Some(refusal(500, "boom"));
    read(&mut rig).await;
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    // Before the reads it started have landed.
    assert!(rig.core.members(C.into()).is_some());
    assert_eq!(rig.core.load_state(members_view()), LoadState::Ready);
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("styles"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_cut_online_list_is_read_again_for_someone_coming_back() {
    let mut rig = rig().await;
    // `bo`, loaded, is one of those online; more are than the list holds.
    *rig.backend.online_members.lock().unwrap() = Some(online(&["ann", "bo"], 3));
    read(&mut rig).await;
    send(&rig, "userOffline", json!({ "userId": "bo" }));
    rig.settle().await;
    assert_eq!(read(&mut rig).await.online_total, Some(2));
    send(
        &rig,
        "userOnline",
        json!({ "userId": "bo", "status": "online" }),
    );
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("online"), 2);
    let list = read(&mut rig).await;
    assert_eq!(list.online_total, Some(3));
    assert!(find(&list, "bo").online);
}

#[tokio::test]
async fn a_role_edit_reads_the_online_list_again() {
    let mut rig = rig().await;
    // Refused, as without READ_MEMBER.
    let answer = rig.backend.online_members.lock().unwrap().take();
    assert_eq!(read(&mut rig).await.online_total, None);
    let edited = json!({ "communityId": C, "roleId": "plain", "roleName": "plain" });

    *rig.backend.online_members.lock().unwrap() = answer;
    send(&rig, "roleUpdated", edited.clone());
    rig.settle().await;
    let list = read(&mut rig).await;
    assert_eq!(list.online_total, Some(2));
    assert!(find(&list, "late").online);

    *rig.backend.online_members.lock().unwrap() = None;
    send(&rig, "roleDeleted", edited);
    rig.settle().await;
    assert_eq!(read(&mut rig).await.online_total, None);
}

#[tokio::test(start_paused = true)]
async fn going_offline_during_an_online_read_is_not_undone_by_its_answer() {
    let mut rig = rig().await;
    let release = gate(&rig.backend.online_gate);
    rig.core.members(C.into());
    let core = rig.core.clone();
    let meanwhile = async {
        turns().await;
        *rig.backend.online_members.lock().unwrap() = Some(online(&["ann"], 1));
        send(&rig, "userOffline", json!({ "userId": "late" }));
        release.send(()).unwrap();
    };
    tokio::join!(core.run_until_idle(), meanwhile);
    rig.settle().await;
    assert_eq!(read(&mut rig).await.online_total, Some(1));
}

#[tokio::test]
async fn an_older_styles_answer_does_not_undo_a_patch() {
    let mut rig = rig().await;
    read(&mut rig).await;
    let first = gate(&rig.backend.styles_gate);
    send(
        &rig,
        "roleUpdated",
        json!({ "communityId": C, "roleId": "admin", "roleName": "admin" }),
    );
    let core = rig.core.clone();
    let meanwhile = async {
        turns().await;
        assigned(&rig, "roleUnassigned", "admin", "ann");
        styles(
            &rig,
            json!([style("admin", 10, Some("#e5484d"), true, &["late"])]),
        );
        // Holds the repeat read, to look between the two answers.
        let second = gate(&rig.backend.styles_gate);
        first.send(()).unwrap();
        turns().await;
        assert!(!rig.core.author_colours(C.into()).contains_key("ann"));
        second.send(()).unwrap();
    };
    tokio::join!(core.run_until_idle(), meanwhile);
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("styles"), 3);
    assert!(!rig.core.author_colours(C.into()).contains_key("ann"));
}

/// More members than are loaded, so the server is asked who belongs.
async fn crowded() -> Rig {
    let mut rig = Rig::new().signed_in().await;
    *rig.backend.members.lock().unwrap() = (0..1200)
        .map(|n| membership(&format!("u{n}"), json!([])))
        .collect();
    styles(&rig, json!([]));
    *rig.backend.online_members.lock().unwrap() = Some(online(&[], 0));
    read(&mut rig).await;
    rig
}

#[tokio::test(start_paused = true)]
async fn a_failed_presence_check_is_tried_again() {
    let mut rig = crowded().await;
    *rig.backend.community_presence_error.lock().unwrap() = Some(refusal(500, "boom"));
    *rig.backend.community_online.lock().unwrap() = vec!["u1150".into()];
    send(
        &rig,
        "userOnline",
        json!({ "userId": "u1150", "status": "online" }),
    );
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("community_presence"), 2);
    assert_eq!(rig.backend.w5b.count("online"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_burst_reads_once_and_the_next_read_waits_the_interval() {
    let mut rig = Rig::new().signed_in().await;
    *rig.backend.members.lock().unwrap() = ["ann", "bo", "cy", "dee"]
        .iter()
        .map(|id| membership(id, json!([])))
        .collect();
    styles(&rig, json!([]));
    *rig.backend.online_members.lock().unwrap() = Some(online(&[], 0));
    read(&mut rig).await;
    let came = |rig: &Rig, id: &str| {
        send(
            rig,
            "userOnline",
            json!({ "userId": id, "status": "online" }),
        )
    };
    came(&rig, "ann");
    came(&rig, "bo");
    came(&rig, "cy");
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("online"), 2);
    let after_first = tokio::time::Instant::now();
    came(&rig, "dee");
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("online"), 3);
    assert!(after_first.elapsed() >= std::time::Duration::from_secs(10));
}

#[tokio::test(start_paused = true)]
async fn an_account_switch_drops_a_waiting_online_read() {
    let mut rig = rig().await;
    read(&mut rig).await;
    // The jitter is mixed from the start time and now: apart, so that there is a wait.
    rig.clock
        .0
        .fetch_add(1_234, std::sync::atomic::Ordering::SeqCst);
    send(
        &rig,
        "userOnline",
        json!({ "userId": "bo", "status": "online" }),
    );
    let core = rig.core.clone();
    // Signs out before the wait is over.
    let meanwhile = async {
        rig.core.sign_out().await.unwrap();
    };
    tokio::join!(core.run_until_idle(), meanwhile);
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("online"), 1);
}

#[tokio::test]
async fn a_private_channels_members_are_coloured_unless_styles_are_refused() {
    for refused in [false, true] {
        let mut rig = rig().await;
        if refused {
            *rig.backend.role_styles_error.lock().unwrap() = Some(refusal(403, "no"));
        }
        *rig.backend.channels.lock().unwrap() = vec![channel_json("secret", "secret", "TEXT", 0)];
        rig.backend.channels.lock().unwrap()[0]["isPrivate"] = true.into();
        rig.backend.channels.lock().unwrap()[0]["communityId"] = C.into();
        rig.backend.w4.answer(
            "private_members",
            json!([{ "id": "cm-ann", "userId": "ann", "channelId": "secret", "joinedAt": AT,
                     "addedBy": null, "user": user("ann") }]),
        );
        // The channel's community comes from the channel list.
        rig.core.channels(C.into());
        rig.settle().await;
        // In case the list was read before it was scripted.
        rig.core.invalidate(&keys::scoped(keys::CHANNELS, C));
        rig.settle().await;
        assert_eq!(rig.core.channels(C.into()).len(), 1);
        rig.core.channel_members("secret".into());
        rig.settle().await;
        let view = rig.core.channel_members("secret".into());
        assert_eq!(view.members.len(), 1);
        assert_eq!(view.members[0].display_role, None);
        assert_eq!(
            view.members[0].colour.as_deref(),
            (!refused).then_some("#e5484d")
        );
    }
}

/// A restricted channel lists those who see it, drawn like the community's list: never anyone
/// else, however online or coloured.
#[tokio::test]
async fn a_restricted_channels_viewers_are_coloured_grouped_and_nobody_else_is_listed() {
    let mut rig = rig().await;
    let mut channel = channel_json("secret", "secret", "TEXT", 0);
    channel["isPrivate"] = true.into();
    channel["communityId"] = C.into();
    *rig.backend.channels.lock().unwrap() = vec![channel];
    *rig.backend.capabilities.lock().unwrap() = Some(json!({ "communityId": C,
        "channels": [{ "channelId": "secret", "view": true, "post": true, "attach": true,
            "react": true, "connect": true, "speak": true, "video": true, "share": true,
            "threadReply": true, "managePermissions": false, "postingRoleNames": [],
            "pin": true, "deleteAny": true, "seeRemoved": true, "restricted": true }] }));
    // `ann` and `bo` see the channel; `late` is coloured and online but does not.
    rig.backend.w4.answer(
        "viewers",
        json!({ "members": [membership("ann", json!([])), membership("bo", json!([]))] }),
    );
    rig.core.channels(C.into());
    rig.settle().await;
    // In case the list was read before it was scripted.
    rig.core.invalidate(&keys::scoped(keys::CHANNELS, C));
    rig.core.channels(C.into());
    rig.core.member_source("secret".into());
    rig.settle().await;
    read(&mut rig).await;

    let view = rig.core.channel_members("secret".into());
    assert_eq!(view.state, LoadState::Loading);
    rig.settle().await;
    send(
        &rig,
        "userOnline",
        json!({ "userId": "ann", "status": "idle" }),
    );
    let view = rig.core.channel_members("secret".into());
    assert_eq!(view.state, LoadState::Ready);
    let ids: Vec<&str> = view.members.iter().map(|m| m.user.id.as_str()).collect();
    assert_eq!(ids, ["ann", "bo"]);
    let ann = &view.members[0];
    assert_eq!(ann.colour.as_deref(), Some("#e5484d"));
    assert_eq!(group(ann), Some("admin"));
    assert!(ann.online && ann.idle);
    assert_eq!(view.members[1].colour, None);
    assert_eq!(group(&view.members[1]), None);

    // A role given to a viewer redraws the restricted list.
    assigned(&rig, "roleAssigned", "admin", "bo");
    let events = rig.settle().await;
    let redraw = changed(ViewKey::PrivateMembers {
        channel_id: "secret".into(),
    });
    assert!(events.contains(&redraw), "{events:?}");
    let view = rig.core.channel_members("secret".into());
    assert_eq!(view.members.len(), 2);
    assert_eq!(view.members[1].colour.as_deref(), Some("#e5484d"));
}

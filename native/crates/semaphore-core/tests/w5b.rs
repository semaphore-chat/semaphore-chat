//! W5-B in core, on `FakeBackend`: the community permission set (a table of who may do what), the
//! rank rules for a member and for roles, unknown actions surviving a save, overrides, and this
//! user being kicked, banned or timed out.

mod common;

use common::w5b::{refusal, role_json, user_roles_json};
use common::*;
use semaphore_core::model::{
    BanDuration, BanRequest, ChannelPreset, CommunityCaps, LoadState, NotAllowed, OverrideState,
    OverwriteRow, OverwriteTarget, OverwritesDraft, RemovalCause, RoleDraft, RolePatch, ViewKey,
    VoiceStatus,
};
use semaphore_core::platform::{CoreError, CoreEvent};
use serde_json::{Value, json};

const COMMUNITY: &str = "comm";
const VOICE: &str = "00000000-0000-4000-8000-000000000001";
const ROLE_ID: &str = "00000000-0000-4000-8000-0000000000aa";
const BOB: &str = "00000000-0000-4000-8000-0000000000b0";
const CHANNEL: &str = "chan";

/// Every action a `CommunityCaps` flag reads.
const ADMIN: &[&str] = &[
    "UPDATE_COMMUNITY",
    "DELETE_COMMUNITY",
    "CREATE_CHANNEL",
    "UPDATE_CHANNEL",
    "DELETE_CHANNEL",
    "CREATE_MEMBER",
    "DELETE_MEMBER",
    "MANAGE_CHANNEL_PERMISSIONS",
    "READ_ROLE",
    "CREATE_ROLE",
    "UPDATE_ROLE",
    "DELETE_ROLE",
    "UPDATE_MEMBER",
    "READ_MEMBER",
    "READ_ALIAS_GROUP",
    "CREATE_ALIAS_GROUP",
    "UPDATE_ALIAS_GROUP",
    "DELETE_ALIAS_GROUP",
    "UPDATE_ALIAS_GROUP_MEMBER",
    "MANAGE_EMOJIS",
    "READ_SOUNDBOARD_SOUND",
    "CREATE_SOUNDBOARD_SOUND",
    "DELETE_SOUNDBOARD_SOUND",
    "MANAGE_WEBHOOKS",
    "CREATE_INVITE",
    "BAN_USER",
    "UNBAN_USER",
    "KICK_USER",
    "TIMEOUT_USER",
    "VIEW_BAN_LIST",
    "VIEW_MODERATION_LOGS",
];
const MODERATOR: &[&str] = &[
    "READ_ROLE",
    "READ_MEMBER",
    "KICK_USER",
    "TIMEOUT_USER",
    "VIEW_BAN_LIST",
    "UPDATE_MEMBER",
    "CREATE_INVITE",
];
const MEMBER: &[&str] = &["READ_MEMBER", "READ_ALIAS_GROUP", "READ_SOUNDBOARD_SOUND"];

fn all_roles() -> Value {
    json!({ "communityId": COMMUNITY, "roles": [
        role_json("admin", 10, ADMIN),
        role_json("moderator", 20, MODERATOR),
        role_json("member", 100, MEMBER),
    ] })
}

/// This user holds these roles; the community's roles are the three above.
fn script_me(rig: &Rig, roles: &[Value]) {
    rig.backend
        .w5b
        .answer("my_roles comm", user_roles_json(ME, COMMUNITY, roles));
    rig.backend.w5b.answer("roles comm", all_roles());
}

fn script_member(rig: &Rig, user: &str, roles: &[Value]) {
    rig.backend.w5b.answer(
        &format!("user_roles comm {user}"),
        user_roles_json(user, COMMUNITY, roles),
    );
    rig.backend.w5b.answer(
        &format!("timeout_status comm {user}"),
        json!({ "isTimedOut": false }),
    );
}

/// Signed in as the instance owner, after `setup` scripted what sign-in already reads.
async fn owner_with(setup: impl FnOnce(&Rig)) -> Rig {
    let rig = Rig::with_media();
    let mut me = user_json(ME);
    me["role"] = json!("OWNER");
    rig.backend.w3.answer("profile", me);
    setup(&rig);
    rig.signed_in().await
}

async fn owner() -> Rig {
    owner_with(|_| {}).await
}

/// Signed in, after `setup` scripted what sign-in already reads (channels, instance roles).
async fn member_with(setup: impl FnOnce(&Rig)) -> Rig {
    let rig = Rig::new();
    setup(&rig);
    rig.signed_in().await
}

/// Reads the view until it has arrived.
async fn caps(rig: &mut Rig) -> (LoadState, CommunityCaps) {
    // Its own roles first, then (for `is_top`) the community's.
    rig.core.community_permissions(COMMUNITY.into());
    rig.settle().await;
    rig.core.community_permissions(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.community_permissions(COMMUNITY.into());
    (view.state, view.caps)
}

fn every(value: bool) -> CommunityCaps {
    CommunityCaps {
        update_community: value,
        delete_community: value,
        create_channel: value,
        update_channel: value,
        delete_channel: value,
        manage_channel_permissions: value,
        read_roles: value,
        create_role: value,
        update_role: value,
        delete_role: value,
        assign_roles: value,
        read_members: value,
        add_members: value,
        remove_members: value,
        read_alias_groups: value,
        create_alias_group: value,
        update_alias_group: value,
        delete_alias_group: value,
        manage_alias_members: value,
        manage_emoji: value,
        read_sounds: value,
        create_sound: value,
        delete_sound: value,
        manage_webhooks: value,
        create_invite: value,
        delete_invite: value,
        ban: value,
        unban: value,
        kick: value,
        timeout: value,
        view_bans: value,
        view_moderation_log: value,
    }
}

// --- The permission set ---

#[tokio::test]
async fn the_gating_table_owner_top_holder_mid_rank_member_and_no_roles() {
    // The instance owner: everything, at once, with no role here (RbacGuard's bypass).
    let mut rig = owner().await;
    script_me(&rig, &[]);
    let (state, got) = caps(&mut rig).await;
    assert_eq!(state, LoadState::Ready);
    assert_eq!(got, every(true));

    // The top holder: what the role holds. It has CREATE_INVITE but not DELETE_INVITE, and no
    // instance invite action: it may invite and delete its own invites only.
    let mut rig = member_with(|rig| {
        rig.backend
            .w3
            .answer("instance_roles", json!({ "userId": ME, "roles": [] }));
    })
    .await;
    script_me(&rig, &[role_json("admin", 10, ADMIN)]);
    let (state, got) = caps(&mut rig).await;
    assert_eq!(state, LoadState::Ready);
    assert_eq!(
        got,
        CommunityCaps {
            delete_invite: false,
            ..every(true)
        }
    );
    assert!(rig.core.community_permissions(COMMUNITY.into()).is_top);

    // A mid rank: only the moderator's flags.
    let mut rig = member_with(|rig| {
        rig.backend
            .w3
            .answer("instance_roles", json!({ "userId": ME, "roles": [] }));
    })
    .await;
    script_me(&rig, &[role_json("moderator", 20, MODERATOR)]);
    let (_, got) = caps(&mut rig).await;
    assert_eq!(
        got,
        CommunityCaps {
            read_roles: true,
            read_members: true,
            kick: true,
            timeout: true,
            view_bans: true,
            assign_roles: true,
            create_invite: true,
            ..every(false)
        }
    );
    let view = rig.core.community_permissions(COMMUNITY.into());
    assert_eq!(view.best_position, Some(20));
    assert!(!view.is_top);

    // Member only.
    let mut rig = Rig::new().signed_in().await;
    script_me(&rig, &[role_json("member", 100, MEMBER)]);
    let (_, got) = caps(&mut rig).await;
    assert_eq!(
        got,
        CommunityCaps {
            read_members: true,
            read_alias_groups: true,
            read_sounds: true,
            ..every(false)
        }
    );
    // A member can't read the community's roles: core doesn't ask.
    assert_eq!(rig.backend.w5b.count("roles"), 0);

    // No roles: nothing, and no rank.
    let mut rig = Rig::new().signed_in().await;
    script_me(&rig, &[]);
    let (state, got) = caps(&mut rig).await;
    assert_eq!(state, LoadState::Ready);
    assert_eq!(got, every(false));
    assert_eq!(
        rig.core
            .community_permissions(COMMUNITY.into())
            .best_position,
        None
    );
}

#[tokio::test]
async fn create_member_alone_gives_add_members_only() {
    let mut rig = member_with(|rig| {
        rig.backend
            .w3
            .answer("instance_roles", json!({ "userId": ME, "roles": [] }));
    })
    .await;
    script_me(&rig, &[role_json("adder", 40, &["CREATE_MEMBER"])]);
    let (_, got) = caps(&mut rig).await;
    assert_eq!(
        got,
        CommunityCaps {
            add_members: true,
            ..every(false)
        }
    );
}

#[tokio::test]
async fn delete_member_alone_gives_remove_members_only() {
    let mut rig = member_with(|rig| {
        rig.backend
            .w3
            .answer("instance_roles", json!({ "userId": ME, "roles": [] }));
    })
    .await;
    script_me(&rig, &[role_json("remover", 40, &["DELETE_MEMBER"])]);
    let (_, got) = caps(&mut rig).await;
    assert_eq!(
        got,
        CommunityCaps {
            remove_members: true,
            ..every(false)
        }
    );
}

#[tokio::test]
async fn invites_follow_the_community_and_deleting_any_also_the_instance() {
    // The server's rules since #685: the community's CREATE_INVITE alone makes invites; deleting
    // someone else's needs the community's DELETE_INVITE or the instance's DELETE_INSTANCE_INVITE.
    let no_instance = |rig: &Rig| {
        rig.backend
            .w3
            .answer("instance_roles", json!({ "userId": ME, "roles": [] }));
    };
    let mut rig = member_with(no_instance).await;
    script_me(&rig, &[role_json("inviter", 40, &["CREATE_INVITE"])]);
    let (_, got) = caps(&mut rig).await;
    assert!(got.create_invite);
    assert!(!got.delete_invite);

    let mut rig = member_with(no_instance).await;
    script_me(&rig, &[role_json("cleaner", 40, &["DELETE_INVITE"])]);
    let (_, got) = caps(&mut rig).await;
    assert!(!got.create_invite);
    assert!(got.delete_invite);

    // The instance's invite actions don't make invites to a community without its own.
    let mut rig = member_with(|rig| {
        rig.backend.w3.answer(
            "instance_roles",
            json!({ "userId": ME, "roles": [role_json("inviter", 40, &["CREATE_INSTANCE_INVITE", "DELETE_INSTANCE_INVITE"])] }),
        );
    })
    .await;
    script_me(&rig, &[role_json("member", 100, MEMBER)]);
    let (_, got) = caps(&mut rig).await;
    assert!(!got.create_invite);
    assert!(got.delete_invite);
}

/// `deleteInvite` per row: mine, the instance's delete action, or DELETE_INVITE in every
/// community the invite names; a named community whose roles aren't known counts as not held.
#[tokio::test]
async fn an_invite_is_deletable_only_where_the_server_would_let_it_go() {
    use common::w5a::invite_json;
    let rows = |rig: &mut Rig| {
        rig.core
            .community_invites(COMMUNITY.into())
            .invites
            .iter()
            .map(|row| (row.code.clone(), row.deletable))
            .collect::<Vec<_>>()
    };
    let theirs = |code: &str, communities: &[&str]| {
        let mut invite = invite_json(code, COMMUNITY);
        invite["createdById"] = json!("u-other");
        invite["defaultCommunities"] = json!(
            communities
                .iter()
                .map(|community| json!({ "id": format!("{code}-{community}"), "communityId": community }))
                .collect::<Vec<_>>()
        );
        invite
    };
    let mut mine = invite_json("mine", COMMUNITY);
    mine["defaultCommunities"] =
        theirs("x", &[COMMUNITY, "elsewhere"])["defaultCommunities"].clone();
    let listed = json!([
        mine,
        theirs("here", &[COMMUNITY]),
        theirs("both", &[COMMUNITY, "elsewhere"])
    ]);
    let no_instance = |rig: &Rig| {
        rig.backend
            .w3
            .answer("instance_roles", json!({ "userId": ME, "roles": [] }));
    };

    // DELETE_INVITE here only: this community's invite goes; one also naming a community whose
    // roles are unknown doesn't; mine always does.
    let mut rig = member_with(no_instance).await;
    script_me(
        &rig,
        &[role_json(
            "cleaner",
            40,
            &["CREATE_INVITE", "DELETE_INVITE"],
        )],
    );
    rig.backend.w4.answer("community_invites", listed.clone());
    caps(&mut rig).await;
    rows(&mut rig);
    rig.settle().await;
    assert_eq!(
        rows(&mut rig),
        [
            ("mine".into(), true),
            ("here".into(), true),
            ("both".into(), false)
        ]
    );

    // CREATE_INVITE only: just mine.
    let mut rig = member_with(no_instance).await;
    script_me(&rig, &[role_json("inviter", 40, &["CREATE_INVITE"])]);
    rig.backend.w4.answer("community_invites", listed.clone());
    caps(&mut rig).await;
    rows(&mut rig);
    rig.settle().await;
    assert_eq!(
        rows(&mut rig),
        [
            ("mine".into(), true),
            ("here".into(), false),
            ("both".into(), false)
        ]
    );

    // The instance's DELETE_INSTANCE_INVITE: all of them.
    let mut rig = member_with(|rig| {
        rig.backend.w3.answer(
            "instance_roles",
            json!({ "userId": ME, "roles": [role_json("cleaner", 40, &["DELETE_INSTANCE_INVITE"])] }),
        );
    })
    .await;
    script_me(&rig, &[role_json("inviter", 40, &["CREATE_INVITE"])]);
    rig.backend.w4.answer("community_invites", listed);
    caps(&mut rig).await;
    rows(&mut rig);
    rig.settle().await;
    assert!(rows(&mut rig).iter().all(|(_, deletable)| *deletable));
}

/// Full instance authority (every Instance Admin action, not only the owner) invites to a
/// community where the user holds no role (`firstCommunityNotInvitableTo`).
#[tokio::test]
async fn full_instance_authority_invites_without_a_community_role() {
    let admin = &[
        "READ_INSTANCE_SETTINGS",
        "UPDATE_INSTANCE_SETTINGS",
        "READ_INSTANCE_STATS",
        "MANAGE_USER_STORAGE",
        "READ_USER",
        "UPDATE_USER",
        "BAN_USER",
        "DELETE_USER",
        "READ_INSTANCE_INVITE",
        "CREATE_INSTANCE_INVITE",
        "DELETE_INSTANCE_INVITE",
        "UPDATE_INSTANCE_INVITE",
    ];
    let mut rig = member_with(|rig| {
        rig.backend.w3.answer(
            "instance_roles",
            json!({ "userId": ME, "roles": [role_json("Instance Admin", 1, admin)] }),
        );
    })
    .await;
    script_me(&rig, &[]);
    let (_, got) = caps(&mut rig).await;
    assert!(got.create_invite && got.delete_invite);

    // One action short of full authority: no.
    let mut rig = member_with(|rig| {
        rig.backend.w3.answer(
            "instance_roles",
            json!({ "userId": ME, "roles": [role_json("almost", 1, &admin[1..])] }),
        );
    })
    .await;
    script_me(&rig, &[]);
    let (_, got) = caps(&mut rig).await;
    assert!(!got.create_invite);
}

#[tokio::test]
async fn nothing_is_offered_while_the_roles_load_or_after_they_fail() {
    let mut rig = Rig::new().signed_in().await;
    rig.backend
        .w5b
        .fail_next("my_roles comm", refusal(500, "boom"));
    let first = rig.core.community_permissions(COMMUNITY.into());
    assert_eq!(first.state, LoadState::Loading);
    assert_eq!(first.caps, every(false));
    rig.settle().await;
    let failed = rig.core.community_permissions(COMMUNITY.into());
    assert!(matches!(failed.state, LoadState::Failed { .. }));
    assert_eq!(failed.caps, every(false));
}

// --- One member ---

async fn target(rig: &mut Rig, user: &str) -> semaphore_core::model::ModerationTargetView {
    rig.core.moderation_target(COMMUNITY.into(), user.into());
    rig.settle().await;
    rig.core.moderation_target(COMMUNITY.into(), user.into())
}

#[tokio::test]
async fn moderating_a_member_needs_a_strictly_higher_role() {
    let mut rig = Rig::new().signed_in().await;
    script_me(&rig, &[role_json("moderator", 20, MODERATOR)]);
    script_member(&rig, "pat", &[role_json("member", 100, MEMBER)]);
    script_member(&rig, "ada", &[role_json("admin", 10, ADMIN)]);
    script_member(&rig, "peer", &[role_json("moderator", 20, MODERATOR)]);
    script_member(&rig, "nobody", &[]);

    let pat = target(&mut rig, "pat").await;
    assert_eq!(pat.state, LoadState::Ready);
    assert!(pat.can_kick && pat.can_timeout);
    assert!(!pat.can_ban, "the moderator role holds no BAN_USER");
    assert!(pat.can_change_roles);
    assert_eq!(pat.not_allowed, None);

    for user in ["ada", "peer"] {
        let view = target(&mut rig, user).await;
        assert!(
            !view.can_kick && !view.can_timeout && !view.can_change_roles,
            "{user}"
        );
        assert_eq!(view.not_allowed, Some(NotAllowed::Rank), "{user}");
    }
    // No role ranks below everyone.
    assert!(target(&mut rig, "nobody").await.can_kick);
    assert_eq!(
        target(&mut rig, ME).await.not_allowed,
        Some(NotAllowed::SelfTarget)
    );
}

#[tokio::test]
async fn a_member_only_has_nothing_to_offer_and_the_owner_moderates_past_rank() {
    let mut rig = Rig::new().signed_in().await;
    script_me(&rig, &[role_json("member", 100, MEMBER)]);
    script_member(&rig, "pat", &[role_json("member", 100, MEMBER)]);
    assert_eq!(
        target(&mut rig, "pat").await.not_allowed,
        Some(NotAllowed::Missing)
    );

    // #722: the owner moderates past rank (`assertMayModerate`), with no role of their own.
    let mut rig = owner().await;
    script_me(&rig, &[]);
    script_member(&rig, "pat", &[role_json("member", 100, MEMBER)]);
    let pat = target(&mut rig, "pat").await;
    assert_eq!(pat.not_allowed, None);
    assert!(pat.can_ban && pat.can_kick && pat.can_timeout);
    // Roles they may change: the owner stands as the top holder there.
    assert!(pat.can_change_roles);
}

// --- Roles ---

#[tokio::test]
async fn roles_are_flagged_by_rank_and_by_what_this_user_holds() {
    let mut rig = Rig::new().signed_in().await;
    let lead = role_json(
        "lead",
        15,
        &[
            "READ_ROLE",
            "UPDATE_ROLE",
            "DELETE_ROLE",
            "UPDATE_MEMBER",
            "KICK_USER",
            "READ_MEMBER",
            "TIMEOUT_USER",
            "VIEW_BAN_LIST",
            "CREATE_INVITE",
        ],
    );
    rig.backend.w5b.answer(
        "my_roles comm",
        user_roles_json(ME, COMMUNITY, std::slice::from_ref(&lead)),
    );
    rig.backend.w5b.answer(
        "roles comm",
        json!({ "communityId": COMMUNITY, "roles": [
            role_json("admin", 10, ADMIN), lead,
            role_json("moderator", 20, MODERATOR), role_json("member", 100, MEMBER),
        ] }),
    );
    rig.core.roles(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.roles(COMMUNITY.into());
    assert_eq!(view.state, LoadState::Ready);
    let flags: Vec<(&str, bool, bool, bool)> = view
        .roles
        .iter()
        .map(|role| {
            (
                role.id.as_str(),
                role.editable,
                role.deletable,
                role.assignable,
            )
        })
        .collect();
    assert_eq!(
        flags,
        [
            ("admin", false, false, false),
            ("lead", false, false, false),
            // Below, and every action of it held.
            ("moderator", true, true, true),
            // Below, but it holds READ_ALIAS_GROUP and READ_SOUNDBOARD_SOUND, which `lead` lacks:
            // the server refuses the whole list (`assertHolds`); defaults can't be deleted.
            ("member", false, false, false),
        ]
    );
    assert!(view.grantable.contains(&"KICK_USER".to_owned()));
    assert!(!view.grantable.contains(&"BAN_USER".to_owned()));
    assert!(!view.can_create);
    assert!(view.can_reorder);

    let catalog = rig.core.permission_catalog();
    assert_eq!(catalog[0].id, "messages");
    assert!(
        catalog
            .iter()
            .any(|group| group.actions.contains(&"CAPTURE_REPLAY".to_owned()))
    );
}

#[tokio::test]
async fn an_action_this_build_does_not_know_survives_a_save() {
    let mut rig = owner().await;
    let future = role_json("custom", 30, &["KICK_USER", "FUTURE_ACTION"]);
    script_me(&rig, &[]);
    rig.backend.w5b.answer(
        "roles comm",
        json!({ "communityId": COMMUNITY, "roles": [future, role_json("member", 100, MEMBER)] }),
    );
    rig.core.roles(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.roles(COMMUNITY.into());
    let custom = &view.roles[0];
    assert_eq!(custom.actions, ["KICK_USER", "FUTURE_ACTION"]);
    assert!(custom.editable);

    rig.backend
        .w5b
        .answer("update_role", role_json("custom", 30, &["FUTURE_ACTION"]));
    rig.core
        .update_role(
            COMMUNITY.into(),
            "custom".into(),
            RolePatch {
                name: Some("Renamed".into()),
                // A change to the list sends the whole list, the unknown action with it.
                actions: Some(
                    custom
                        .actions
                        .iter()
                        .cloned()
                        .chain(["BAN_USER".to_owned()])
                        .collect(),
                ),
                base_actions: None,
                ..RolePatch::default()
            },
        )
        .await
        .unwrap();
    let sent = rig
        .backend
        .w5b
        .calls()
        .into_iter()
        .find(|call| call.starts_with("update_role"))
        .unwrap();
    assert!(sent.contains("\"FUTURE_ACTION\""), "{sent}");
    assert!(sent.contains("\"Renamed\""), "{sent}");
    // Saved: the view isn't busy and the roles are read again.
    rig.settle().await;
    let after = rig.core.roles(COMMUNITY.into());
    assert!(!after.op.busy);
    assert_eq!(after.op.error, None);
    assert!(rig.backend.w5b.count("roles") >= 2);
}

#[tokio::test]
async fn a_refused_save_keeps_the_servers_message_on_the_view() {
    let rig = owner().await;
    script_me(&rig, &[]);
    rig.backend.w5b.fail_next(
        "create_role",
        refusal(403, "Cannot grant permissions you do not have: BAN_USER"),
    );
    let result = rig
        .core
        .create_role(
            COMMUNITY.into(),
            RoleDraft {
                name: "New".into(),
                actions: vec!["BAN_USER".into()],
                ..RoleDraft::default()
            },
        )
        .await;
    assert!(result.is_err());
    let view = rig.core.roles(COMMUNITY.into());
    assert_eq!(
        view.op.error.map(|error| error.message),
        Some("Cannot grant permissions you do not have: BAN_USER".to_owned())
    );
}

#[tokio::test]
async fn assigning_sends_uuids_and_reads_the_member_again() {
    let mut rig = owner().await;
    script_me(&rig, &[]);
    script_member(&rig, BOB, &[]);
    rig.core
        .assign_role(COMMUNITY.into(), BOB.into(), ROLE_ID.into())
        .await
        .unwrap();
    let calls = rig.backend.w5b.calls();
    assert!(
        calls.iter().any(|call| call
            == &format!("assign comm {{\"roleId\":\"{ROLE_ID}\",\"userId\":\"{BOB}\"}}")),
        "{calls:?}"
    );
    // A role id that isn't one is refused before any request.
    assert!(
        rig.core
            .assign_role(COMMUNITY.into(), BOB.into(), "nope".into())
            .await
            .is_err()
    );
    rig.settle().await;
}

// --- Overrides ---

#[tokio::test]
async fn overrides_are_replaced_whole_and_named_from_the_roles() {
    let mut rig = owner_with(|rig| {
        rig.backend.channels.lock().unwrap().push(json!({
            "id": CHANNEL, "name": "general", "communityId": COMMUNITY, "type": "TEXT",
            "position": 0, "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        }));
    })
    .await;
    script_me(&rig, &[]);
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig.backend.w5b.answer(
        "overwrites chan",
        json!({ "channelId": CHANNEL, "preset": "READ_ONLY", "overwrites": [
            { "targetType": "EVERYONE", "roleId": null, "allow": [], "deny": ["CREATE_MESSAGE"] },
            { "targetType": "ROLE", "roleId": "moderator", "allow": ["CREATE_MESSAGE"], "deny": [] },
        ] }),
    );
    rig.core.channel_overwrites(CHANNEL.into());
    rig.settle().await;
    let view = rig.core.channel_overwrites(CHANNEL.into());
    assert_eq!(view.state, LoadState::Ready);
    assert!(view.editable);
    assert_eq!(view.preset, ChannelPreset::ReadOnly);
    assert_eq!(
        view.overwrites[1].target,
        OverwriteTarget::Role {
            role_id: "moderator".into(),
            name: "moderator name".into()
        }
    );

    rig.backend.w5b.answer(
        "replace_overwrites",
        json!({ "channelId": CHANNEL, "preset": "CUSTOM", "overwrites": [] }),
    );
    rig.core
        .replace_channel_overwrites(
            CHANNEL.into(),
            OverwritesDraft {
                preset: ChannelPreset::Custom,
                overwrites: vec![OverwriteRow {
                    target: OverwriteTarget::Everyone,
                    allow: vec![],
                    deny: vec!["SPEAK".into()],
                    role_missing: false,
                }],
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let sent = rig
        .backend
        .w5b
        .calls()
        .into_iter()
        .find(|call| call.starts_with("replace_overwrites"))
        .unwrap();
    assert_eq!(
        sent,
        "replace_overwrites chan {\"overwrites\":[{\"allow\":[],\"deny\":[\"SPEAK\"],\"targetType\":\"EVERYONE\"}],\"preset\":\"CUSTOM\"}"
    );
}

#[tokio::test]
async fn a_conflicting_access_save_says_so_and_the_draft_rebases_onto_theirs() {
    let mut rig = owner_with(|rig| {
        rig.backend.channels.lock().unwrap().push(json!({
            "id": CHANNEL, "name": "general", "communityId": COMMUNITY, "type": "TEXT",
            "position": 0, "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        }))
    })
    .await;
    script_me(&rig, &[]);
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    let stored = |revision: &str| {
        json!({ "channelId": CHANNEL, "preset": "NORMAL", "overwrites": [],
            "revision": revision, "isPrivate": false,
            "overridableActions": ["READ_CHANNEL", "CREATE_MESSAGE"] })
    };
    rig.backend.w5b.answer("overwrites chan", stored("r1"));
    rig.core.channel_overwrites(CHANNEL.into());
    rig.settle().await;
    let draft = rig.core.access_draft(CHANNEL.into()).expect("loaded");
    let draft =
        rig.core
            .set_access_override(draft, None, "CREATE_MESSAGE".into(), OverrideState::Deny);
    assert!(rig.core.access_preview(draft.clone()).expect("known").dirty);

    rig.backend
        .w5b
        .fail_next("replace_overwrites", refusal(409, "reload"));
    rig.backend.w5b.answer("overwrites chan", stored("r2"));
    let error = rig
        .core
        .save_channel_access(draft.clone())
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("Someone else changed"),
        "{error}"
    );
    rig.settle().await;
    let rebased = rig.core.rebase_access_draft(draft.clone());
    assert_eq!(rebased.base.revision.as_deref(), Some("r2"));
    assert_eq!(rebased.rows, draft.rows);
}

// --- Channel access: what a save sends ---

/// An owner with `#general` open and its stored set answered.
async fn access_rig(private: bool, stored: Value) -> Rig {
    let mut rig = owner_with(|rig| {
        rig.backend.channels.lock().unwrap().push(json!({
            "id": CHANNEL, "name": "general", "communityId": COMMUNITY, "type": "TEXT",
            "position": 0, "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": private,
            "createdAt": "2026-09-22T18:00:00.000Z",
        }))
    })
    .await;
    script_me(&rig, &[]);
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig.backend.w5b.answer("overwrites chan", stored);
    rig.core.channel_overwrites(CHANNEL.into());
    rig.core.access_draft(CHANNEL.into());
    rig.settle().await;
    rig
}

fn current_server(private: bool) -> Value {
    json!({ "channelId": CHANNEL, "preset": "NORMAL", "overwrites": [], "revision": "r1",
        "isPrivate": private, "overridableActions": ["READ_CHANNEL", "CREATE_MESSAGE"] })
}

fn old_server() -> Value {
    json!({ "channelId": CHANNEL, "preset": "NORMAL", "overwrites": [] })
}

fn channel_json(private: bool) -> Value {
    json!({ "id": CHANNEL, "name": "general", "communityId": COMMUNITY, "type": "TEXT",
        "position": 0, "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": private,
        "createdAt": "2026-09-22T18:00:00.000Z" })
}

fn puts(rig: &Rig) -> Vec<Value> {
    rig.backend
        .w5b
        .calls()
        .iter()
        .filter_map(|call| call.strip_prefix("replace_overwrites chan "))
        .map(|body| serde_json::from_str(body).unwrap())
        .collect()
}

fn patches(rig: &Rig) -> Vec<String> {
    rig.backend
        .w4
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("update_channel"))
        .collect()
}

/// A draft that denies @everyone posting, and switches the privacy if `private` says.
fn drafted(rig: &Rig, private: Option<bool>) -> semaphore_core::model::AccessDraft {
    let draft = rig.core.access_draft(CHANNEL.into()).expect("loaded");
    let mut draft =
        rig.core
            .set_access_override(draft, None, "CREATE_MESSAGE".into(), OverrideState::Deny);
    draft.is_private = private;
    draft
}

fn deny_everyone() -> Value {
    json!([{ "allow": [], "deny": ["CREATE_MESSAGE"], "targetType": "EVERYONE" }])
}

fn answer_save(rig: &Rig) {
    rig.backend.w5b.answer(
        "replace_overwrites",
        json!({ "channelId": CHANNEL, "preset": "CUSTOM", "overwrites": [] }),
    );
}

#[tokio::test]
async fn a_save_of_overrides_alone_sends_one_put_with_what_it_expects() {
    let mut rig = access_rig(false, current_server(false)).await;
    answer_save(&rig);
    let draft = drafted(&rig, None);
    rig.core.save_channel_access(draft).await.unwrap();
    rig.settle().await;
    assert_eq!(
        puts(&rig),
        [
            json!({ "expectedIsPrivate": false, "expectedRevision": "r1", "includesView": true,
            "overwrites": deny_everyone(), "preset": "CUSTOM" })
        ]
    );
    assert!(patches(&rig).is_empty());
}

#[tokio::test]
async fn a_save_of_privacy_and_view_is_one_put() {
    let mut rig = access_rig(false, current_server(false)).await;
    answer_save(&rig);
    // A role whose id the wire takes.
    let mut roles = all_roles();
    roles["roles"]
        .as_array_mut()
        .unwrap()
        .push(role_json(ROLE_ID, 200, MEMBER));
    rig.backend.w5b.answer("roles comm", roles);
    rig.core.ingest(event(
        "roleCreated",
        json!({ "communityId": COMMUNITY, "roleId": ROLE_ID, "roleName": "extra" }),
    ));
    rig.settle().await;
    let draft = rig.core.access_draft(CHANNEL.into()).unwrap();
    let mut draft = rig.core.set_access_view(draft, ROLE_ID.into(), true);
    draft.is_private = Some(true);
    rig.core.save_channel_access(draft).await.unwrap();
    rig.settle().await;
    assert_eq!(
        puts(&rig),
        [
            json!({ "expectedIsPrivate": false, "expectedRevision": "r1", "includesView": true,
            "isPrivate": true, "preset": "NORMAL",
            "overwrites": [{ "allow": ["READ_CHANNEL"], "deny": [], "roleId": ROLE_ID,
                "targetType": "ROLE" }] })
        ]
    );
    assert!(patches(&rig).is_empty());
}

#[tokio::test]
async fn an_old_server_takes_the_privacy_and_the_permissions_apart() {
    for (private, want) in [(false, true), (true, false)] {
        let mut rig = access_rig(private, old_server()).await;
        answer_save(&rig);
        rig.backend.w4.answer("update_channel", channel_json(want));
        let draft = drafted(&rig, Some(want));
        rig.core.save_channel_access(draft).await.unwrap();
        rig.settle().await;
        assert_eq!(
            puts(&rig),
            [json!({ "overwrites": deny_everyone(), "preset": "CUSTOM" })]
        );
        assert_eq!(
            patches(&rig),
            [format!("update_channel chan {{\"isPrivate\":{want}}}")]
        );
    }
}

/// Opening a channel: the permissions are written first, so a refusal leaves it private.
#[tokio::test]
async fn a_refused_old_server_save_does_not_open_the_channel() {
    let rig = access_rig(true, old_server()).await;
    rig.backend
        .w5b
        .fail_next("replace_overwrites", refusal(403, "Not above you"));
    rig.backend.w4.answer("update_channel", channel_json(false));
    let draft = drafted(&rig, Some(false));
    let error = rig.core.save_channel_access(draft).await.unwrap_err();
    assert!(error.to_string().contains("Not above you"), "{error}");
    assert!(patches(&rig).is_empty(), "{:?}", patches(&rig));
}

#[tokio::test]
async fn a_half_finished_save_says_which_half_was_saved() {
    // Opening: the permissions landed, the channel did not.
    let mut rig = access_rig(true, old_server()).await;
    answer_save(&rig);
    rig.backend
        .w4
        .fail_next("update_channel", refusal(500, "boom"));
    let draft = drafted(&rig, Some(false));
    let error = rig.core.save_channel_access(draft).await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("The permissions were saved, but the channel wasn't."),
        "{error}"
    );
    rig.settle().await;
    assert_eq!(puts(&rig).len(), 1);

    // Hiding: the channel landed, the permissions did not; the server's reason follows a 403.
    let mut rig = access_rig(false, old_server()).await;
    rig.backend.w4.answer("update_channel", channel_json(true));
    rig.backend
        .w5b
        .fail_next("replace_overwrites", refusal(403, "Not above you"));
    let reads = rig.backend.w5b.count("overwrites");
    let draft = drafted(&rig, Some(true));
    let error = rig.core.save_channel_access(draft).await.unwrap_err();
    assert!(
        error.to_string().contains(
            "The channel was saved, but its permissions weren't. Try again. Not above you"
        ),
        "{error}"
    );
    rig.settle().await;
    assert_eq!(patches(&rig).len(), 1);
    assert!(rig.backend.w5b.count("overwrites") > reads, "read again");
}

#[tokio::test]
async fn a_row_of_a_role_not_yet_known_holds_the_save_until_the_roles_are_read() {
    let mut rig = access_rig(false, current_server(false)).await;
    let mut stored = current_server(false);
    stored["overwrites"] = json!([{ "targetType": "ROLE", "roleId": "contractors",
        "allow": [], "deny": ["READ_CHANNEL"] }]);
    let draft = drafted(&rig, None);
    rig.backend.w5b.answer("overwrites chan", stored);
    rig.core.ingest(event(
        "channelPermissionsUpdated",
        json!({ "channelId": CHANNEL, "communityId": COMMUNITY }),
    ));
    let reads = rig.backend.w5b.count("roles");
    rig.backend
        .w5b
        .fail_next("roles comm", refusal(503, "unavailable"));
    rig.settle().await;
    rig.core.channel_overwrites(CHANNEL.into());
    rig.core.access_editor(CHANNEL.into());
    rig.settle().await;
    let (context, _) = rig.core.access_editor(CHANNEL.into()).expect("loaded");
    assert!(context.role_unknown, "also after the refetch failed");
    assert!(
        rig.core.access_preview(draft.clone()).is_none(),
        "Save is off: nothing is known"
    );
    assert!(rig.core.access_matrix(draft.clone(), None).is_none());
    let error = rig
        .core
        .save_channel_access(draft.clone())
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("A new role is still loading."),
        "{error}"
    );
    assert!(puts(&rig).is_empty());

    let mut roles = all_roles();
    roles["roles"]
        .as_array_mut()
        .unwrap()
        .push(role_json("contractors", 200, MEMBER));
    rig.backend.w5b.answer("roles comm", roles);
    rig.core.retry_access(CHANNEL.into());
    rig.settle().await;
    assert!(rig.backend.w5b.count("roles") > reads, "roles read again");
    let (context, _) = rig.core.access_editor(CHANNEL.into()).expect("loaded");
    assert!(!context.role_unknown);
    assert!(rig.core.access_preview(draft).expect("known").dirty);
}

#[tokio::test]
async fn a_channel_the_loaded_capabilities_leave_out_is_one_i_cant_view() {
    let mut rig = owner_with(|rig| {
        rig.backend
            .channels
            .lock()
            .unwrap()
            .push(channel_json(false));
        *rig.backend.capabilities.lock().unwrap() =
            Some(json!({ "communityId": COMMUNITY, "channels": [] }));
    })
    .await;
    script_me(&rig, &[]);
    rig.core.channels(COMMUNITY.into());
    rig.core.member_source(CHANNEL.into());
    rig.settle().await;
    rig.core.member_source(CHANNEL.into());
    rig.settle().await;
    rig.backend
        .w5b
        .answer("overwrites chan", current_server(false));
    rig.core.channel_overwrites(CHANNEL.into());
    rig.settle().await;
    assert!(!rig.core.channel_overwrites(CHANNEL.into()).can_view);
    let (context, _) = rig.core.access_editor(CHANNEL.into()).expect("loaded");
    assert!(!context.can_view);
}

fn capabilities_of(ids: &[&str]) -> Value {
    let channels: Vec<Value> = ids
        .iter()
        .map(|id| {
            let mut channel = capabilities(None)["channels"][0].clone();
            channel["channelId"] = json!(id);
            channel
        })
        .collect();
    json!({ "communityId": COMMUNITY, "channels": channels })
}

fn new_channel(id: &str) -> Value {
    let mut channel = channel_json(true);
    channel["id"] = json!(id);
    channel["name"] = json!(id);
    channel
}

/// A rig whose loaded capabilities are of `CHANNEL` alone.
async fn capabilities_loaded() -> Rig {
    let mut rig = owner_with(|rig| {
        rig.backend
            .channels
            .lock()
            .unwrap()
            .push(channel_json(false));
        *rig.backend.capabilities.lock().unwrap() = Some(capabilities_of(&[CHANNEL]));
    })
    .await;
    script_me(&rig, &[]);
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig
}

async fn can_view(rig: &mut Rig, id: &str) -> bool {
    rig.backend
        .w5b
        .answer(&format!("overwrites {id}"), current_server(true));
    rig.core.channel_overwrites(id.into());
    rig.settle().await;
    rig.core
        .access_editor(id.into())
        .expect("loaded")
        .0
        .can_view
}

fn capability_reads(rig: &Rig) -> u64 {
    rig.backend
        .capability_requests
        .load(std::sync::atomic::Ordering::SeqCst)
}

#[tokio::test]
async fn a_channel_created_elsewhere_reads_the_capabilities_again() {
    let mut rig = capabilities_loaded().await;
    let ids = ["one", "two", "three", "four", "five"];
    *rig.backend.capabilities.lock().unwrap() = Some(capabilities_of(&ids));
    let reads = capability_reads(&rig);
    for id in ids {
        rig.backend.channels.lock().unwrap().push(new_channel(id));
        rig.core.ingest(event(
            "channelCreated",
            json!({ "communityId": COMMUNITY, "channel": new_channel(id) }),
        ));
    }
    rig.settle().await;
    // The read on its way, and one more for what arrived while it was out.
    assert!(
        capability_reads(&rig) - reads <= 2,
        "{} reads",
        capability_reads(&rig) - reads
    );
    assert!(can_view(&mut rig, "five").await);
}

/// An older server has no revision, and the privacy comes back with the channel list: "Try
/// again" sends only the half that didn't land.
#[tokio::test]
async fn trying_a_half_finished_save_again_sends_only_the_missing_half() {
    // Hiding: the channel landed, the permissions did not.
    let mut rig = access_rig(false, old_server()).await;
    rig.backend.w4.answer("update_channel", channel_json(true));
    rig.backend
        .w5b
        .fail_next("replace_overwrites", refusal(500, "boom"));
    let draft = drafted(&rig, Some(true));
    rig.core
        .save_channel_access(draft.clone())
        .await
        .unwrap_err();
    rig.backend.channels.lock().unwrap()[0] = channel_json(true);
    rig.settle().await;
    let retry = rig.core.rebase_access_draft(draft);
    assert!(retry.base.is_private && retry.base.revision.is_none());
    answer_save(&rig);
    rig.core.save_channel_access(retry).await.unwrap();
    rig.settle().await;
    assert_eq!(patches(&rig).len(), 1, "{:?}", patches(&rig));
    assert_eq!(
        puts(&rig).last(),
        Some(&json!({ "overwrites": deny_everyone(), "preset": "CUSTOM" }))
    );
    assert_eq!(puts(&rig).len(), 2);

    // Opening: the permissions landed, the channel did not.
    let mut rig = access_rig(true, old_server()).await;
    answer_save(&rig);
    rig.backend
        .w4
        .fail_next("update_channel", refusal(500, "boom"));
    let draft = drafted(&rig, Some(false));
    let mut stored = old_server();
    stored["preset"] = json!("CUSTOM");
    stored["overwrites"] = deny_everyone();
    rig.backend.w5b.answer("overwrites chan", stored);
    rig.core
        .save_channel_access(draft.clone())
        .await
        .unwrap_err();
    rig.settle().await;
    let retry = rig.core.rebase_access_draft(draft);
    rig.backend.w4.answer("update_channel", channel_json(false));
    rig.core.save_channel_access(retry).await.unwrap();
    rig.settle().await;
    assert_eq!(puts(&rig).len(), 1, "{:?}", puts(&rig));
    assert_eq!(patches(&rig).len(), 2);
}

#[tokio::test]
async fn a_member_list_with_no_source_yet_is_loading_and_reads_nothing() {
    let mut rig = owner_with(|rig| {
        rig.backend
            .channels
            .lock()
            .unwrap()
            .push(channel_json(true));
    })
    .await;
    // The channel list, which says whose members it shows, has not been read.
    let view = rig.core.channel_members(CHANNEL.into());
    assert_eq!(view.state, LoadState::Loading);
    assert!(view.members.is_empty());
    assert_eq!(
        rig.core.member_source(CHANNEL.into()),
        semaphore_core::model::MemberSource::Pending
    );
    // Nothing was asked for while it was pending.
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("private_members"), 0);
}

/// The owner in a community whose channel is restricted, seen by `sam` alone.
async fn restricted_channel() -> Rig {
    let rig = owner_with(|rig| {
        rig.backend
            .channels
            .lock()
            .unwrap()
            .push(channel_json(true));
        *rig.backend.capabilities.lock().unwrap() = Some(json!({ "communityId": COMMUNITY,
            "channels": [{ "channelId": CHANNEL, "view": true, "post": true, "attach": true,
                "react": true, "connect": true, "speak": true, "video": true, "share": true,
                "threadReply": true, "managePermissions": true, "postingRoleNames": [],
                "restricted": true }] }));
    })
    .await;
    rig.backend.w4.answer(
        "viewers",
        json!({ "members": [{
            "id": "membership-1", "userId": "sam", "communityId": COMMUNITY,
            "joinedAt": "2026-09-22T18:00:00.000Z", "roles": [],
            "user": { "id": "sam", "username": "sam", "role": "USER", "displayName": null,
                      "avatarUrl": null, "bannerUrl": null, "lastSeen": null, "bio": null,
                      "status": null },
        }] }),
    );
    rig
}

#[tokio::test]
async fn a_deleted_channel_forgets_its_viewers() {
    let mut rig = restricted_channel().await;
    rig.core.channels(COMMUNITY.into());
    rig.core.member_source(CHANNEL.into());
    rig.settle().await;
    rig.core.channel_members(CHANNEL.into());
    rig.settle().await;
    assert!(rig.core.channel_member_ids(CHANNEL.into()).is_some());

    rig.core.ingest(event(
        "channelDeleted",
        json!({ "communityId": COMMUNITY, "channelId": CHANNEL }),
    ));
    rig.settle().await;
    // The same id is listed again: nothing of the old channel's answers for it.
    rig.core.ingest(event(
        "channelCreated",
        json!({ "communityId": COMMUNITY, "channel": channel_json(true) }),
    ));
    rig.settle().await;
    assert_eq!(rig.core.channel_member_ids(CHANNEL.into()), None);
}

#[tokio::test]
async fn a_restricted_channels_members_are_its_viewers_and_a_role_change_reads_them_again() {
    let mut rig = restricted_channel().await;
    rig.core.channels(COMMUNITY.into());
    rig.core.member_source(CHANNEL.into());
    rig.settle().await;
    rig.core.channel_members(CHANNEL.into());
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("viewers"), 1);
    assert_eq!(rig.backend.w4.count("private_members"), 0);
    let offered =
        rig.core
            .channel_mention_candidates(COMMUNITY.into(), CHANNEL.into(), "@sa".into());
    let people: Vec<_> = offered.iter().map(|c| c.insert_text.as_str()).collect();
    assert_eq!(people, ["@sam"], "the channel's viewers, not the community");
    assert_eq!(
        rig.core.channel_member_ids(CHANNEL.into()),
        Some(["sam".to_owned()].into())
    );
    rig.core.ingest(event(
        "roleUpdated",
        json!({ "communityId": COMMUNITY, "roleId": "moderator", "roleName": "moderator" }),
    ));
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("viewers"), 2);

    rig.backend
        .w4
        .fail_next("viewers", refusal(403, "Not yours to see"));
    rig.core.ingest(event(
        "roleUpdated",
        json!({ "communityId": COMMUNITY, "roleId": "moderator", "roleName": "moderator" }),
    ));
    rig.settle().await;
    assert!(
        matches!(
            rig.core.channel_members(CHANNEL.into()).state,
            LoadState::Failed { .. }
        ),
        "a refusal is a failure, not the community's list"
    );
    assert_eq!(
        rig.core.channel_member_ids(CHANNEL.into()),
        None,
        "a list that may be out of date vouches for nobody"
    );
}

#[tokio::test]
async fn capabilities_that_cant_be_read_dont_leave_the_member_list_loading() {
    let mut rig = owner_with(|rig| {
        rig.backend
            .channels
            .lock()
            .unwrap()
            .push(channel_json(true));
        *rig.backend.capabilities_error.lock().unwrap() = Some(refusal(500, "boom"));
    })
    .await;
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    // A permissions change forgets the failure; the next read asks, and fails, again.
    rig.core.ingest(event(
        "channelPermissionsUpdated",
        json!({ "channelId": CHANNEL, "communityId": COMMUNITY }),
    ));
    rig.settle().await;
    rig.core.member_source(CHANNEL.into());
    let events = rig.settle().await;
    assert!(
        events.iter().any(|event| matches!(
            event,
            CoreEvent::ViewChanged {
                view: ViewKey::Channels { .. }
            }
        )),
        "the lists waiting on it read again: {events:?}"
    );
    assert_eq!(
        rig.core.member_source(CHANNEL.into()),
        semaphore_core::model::MemberSource::Channel
    );
}

// --- Being moderated ---

fn voice_channel() -> Value {
    json!({
        "id": VOICE, "name": "voice", "communityId": COMMUNITY, "type": "VOICE", "position": 1,
        "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    })
}

async fn in_call() -> Rig {
    let rig = Rig::with_media();
    rig.backend.channels.lock().unwrap().push(voice_channel());
    let mut rig = rig.signed_in().await;
    rig.core.communities();
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    rig.core.join_voice(VOICE.into()).await.unwrap();
    rig.settle().await;
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
    rig
}

fn removed(events: &[CoreEvent]) -> Vec<(String, String, RemovalCause)> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::CommunityRemoved {
                community_id,
                name,
                cause,
            } => Some((community_id.clone(), name.clone(), cause.clone())),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn banned_twice_over_is_announced_once_the_call_left_and_the_community_dropped() {
    let mut rig = in_call().await;
    rig.events.take();
    let payload = json!({
        "communityId": COMMUNITY, "userId": ME, "moderatorId": "ada", "reason": "spam",
        "expiresAt": "2026-12-01T00:00:00.000Z",
    });
    // #673: the user's own room and the community's both carry it.
    rig.core.ingest(event("userBanned", payload.clone()));
    rig.core.ingest(event("userBanned", payload));
    let events = rig.settle().await;
    assert_eq!(
        removed(&events),
        [(
            COMMUNITY.to_owned(),
            "Community".to_owned(),
            RemovalCause::Banned {
                reason: Some("spam".into()),
                until_ms: Some(1_796_083_200_000),
            }
        )]
    );
    assert_eq!(rig.core.voice().status, VoiceStatus::Disconnected);
    assert!(
        rig.media
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call == "disconnect"),
        "{:?}",
        rig.media.calls.lock().unwrap()
    );
    assert_eq!(rig.core.voice().room, None);
}

#[tokio::test]
async fn kicked_or_deleted_say_why_and_someone_elses_kick_only_refreshes() {
    let mut rig = Rig::new().signed_in().await;
    rig.core.communities();
    rig.settle().await;
    rig.core.ingest(event(
        "userKicked",
        json!({ "communityId": COMMUNITY, "userId": "pat", "moderatorId": ME }),
    ));
    assert!(removed(&rig.settle().await).is_empty());

    rig.core.ingest(event(
        "userKicked",
        json!({ "communityId": COMMUNITY, "userId": ME, "moderatorId": "ada" }),
    ));
    assert_eq!(
        removed(&rig.settle().await)[0].2,
        RemovalCause::Kicked { reason: None }
    );

    let mut rig = Rig::new().signed_in().await;
    rig.core.ingest(event(
        "communityDeleted",
        json!({ "communityId": COMMUNITY }),
    ));
    assert_eq!(removed(&rig.settle().await)[0].2, RemovalCause::Deleted);
}

#[tokio::test]
async fn leaving_drops_the_community_and_its_call_once_without_a_moderators_cause() {
    let mut rig = in_call().await;
    rig.events.take();
    rig.core.leave_community(COMMUNITY.into()).await.unwrap();
    let mut events = rig.settle().await;
    assert_eq!(rig.backend.w4.count("leave_community"), 1);
    // The server tells every session of this user, this one too: nothing more happens.
    rig.core.ingest(event(
        "memberLeftCommunity",
        json!({ "communityId": COMMUNITY, "userId": ME }),
    ));
    events.extend(rig.settle().await);
    assert_eq!(
        removed(&events),
        [(
            COMMUNITY.to_owned(),
            "Community".to_owned(),
            RemovalCause::Left
        )]
    );
    assert_eq!(rig.core.voice().status, VoiceStatus::Disconnected);
    assert_eq!(rig.core.voice().room, None);
}

#[tokio::test]
async fn a_leave_the_server_answers_not_a_member_drops_the_community_as_left() {
    // Left or removed while this client didn't hear it: the 404 is the same as leaving.
    let mut rig = in_call().await;
    rig.events.take();
    rig.backend
        .w4
        .fail_next("leave_community", refusal(404, "Membership not found"));
    rig.core.leave_community(COMMUNITY.into()).await.unwrap();
    assert_eq!(
        removed(&rig.settle().await),
        [(
            COMMUNITY.to_owned(),
            "Community".to_owned(),
            RemovalCause::Left
        )]
    );
    assert_eq!(rig.core.voice().status, VoiceStatus::Disconnected);
}

#[tokio::test]
async fn the_owner_is_refused_in_the_servers_words_and_keeps_the_call() {
    let mut rig = in_call().await;
    rig.events.take();
    let words =
        "The owner can't leave the community. Transfer ownership first, or delete the community.";
    rig.backend
        .w4
        .fail_next("leave_community", refusal(403, words));
    let error = rig
        .core
        .leave_community(COMMUNITY.into())
        .await
        .unwrap_err();
    assert_eq!(
        error,
        CoreError::Refused {
            code: "FORBIDDEN".into(),
            message: words.into(),
        }
    );
    assert!(removed(&rig.settle().await).is_empty());
    assert!(rig.core.communities().iter().any(|c| c.id == COMMUNITY));
    assert_eq!(rig.core.voice().status, VoiceStatus::Connected);
}

#[tokio::test]
async fn leaving_in_another_session_drops_the_community_and_someone_elses_leave_does_not() {
    let mut rig = Rig::new().signed_in().await;
    rig.core.communities();
    rig.settle().await;
    rig.core.ingest(event(
        "memberLeftCommunity",
        json!({ "communityId": COMMUNITY, "userId": "pat" }),
    ));
    assert!(removed(&rig.settle().await).is_empty());
    assert!(rig.core.communities().iter().any(|c| c.id == COMMUNITY));

    rig.core.ingest(event(
        "memberLeftCommunity",
        json!({ "communityId": COMMUNITY, "userId": ME }),
    ));
    assert_eq!(removed(&rig.settle().await)[0].2, RemovalCause::Left);
}

fn capabilities(timed_out_until: Option<&str>) -> Value {
    json!({ "communityId": COMMUNITY, "channels": [{
        "channelId": CHANNEL, "view": true, "post": timed_out_until.is_none(), "attach": true,
        "react": true, "threadReply": true, "connect": true, "speak": true, "video": true,
        "share": true, "managePermissions": false, "postingRoleNames": [],
        "pin": true, "deleteAny": true, "seeRemoved": true,
        "timedOutUntil": timed_out_until,
    }] })
}

#[tokio::test]
async fn when_a_timeout_runs_out_the_capabilities_are_read_again() {
    let rig = Rig::new();
    rig.backend.channels.lock().unwrap().push(json!({
        "id": CHANNEL, "name": "general", "communityId": COMMUNITY, "type": "TEXT", "position": 0,
        "slowmodeSeconds": 0, "preset": "NORMAL", "isPrivate": false,
        "createdAt": "2026-09-22T18:00:00.000Z",
    }));
    *rig.backend.capabilities.lock().unwrap() =
        Some(capabilities(Some("2026-11-11T12:00:00.000Z")));
    let mut rig = rig.signed_in().await;
    rig.core.channels(COMMUNITY.into());
    rig.settle().await;
    let locked = rig.core.channels(COMMUNITY.into())[0]
        .permissions
        .clone()
        .unwrap();
    assert!(locked.timed_out_until_ms.is_some());
    assert!(!locked.post);
    // The server says nothing when it runs out; the host's timer does.
    *rig.backend.capabilities.lock().unwrap() = Some(capabilities(None));
    rig.core.timeout_elapsed(COMMUNITY.into());
    rig.settle().await;
    let open = rig.core.channels(COMMUNITY.into())[0]
        .permissions
        .clone()
        .unwrap();
    assert_eq!(open.timed_out_until_ms, None);
    assert!(open.post);
}

#[tokio::test]
async fn banning_sends_the_end_as_a_date_and_refreshes_the_lists() {
    let mut rig = Rig::new().signed_in().await;
    rig.backend.w5b.answer("bans comm", json!([]));
    rig.core.bans(COMMUNITY.into());
    rig.settle().await;
    rig.core
        .ban_member(
            COMMUNITY.into(),
            "pat".into(),
            BanRequest {
                reason: Some("  ".into()),
                duration: BanDuration::Seconds { seconds: 3600 },
            },
        )
        .await
        .unwrap();
    let sent = rig
        .backend
        .w5b
        .calls()
        .into_iter()
        .find(|call| call.starts_with("ban "))
        .unwrap();
    // The fake clock is at 1,000,000 ms; a blank reason is left out.
    assert_eq!(
        sent,
        "ban comm pat {\"expiresAt\":\"1970-01-01T01:16:40.000Z\"}"
    );
    rig.settle().await;
    assert_eq!(rig.backend.w5b.count("bans"), 2);
    let _ = ViewKey::Bans {
        community_id: COMMUNITY.into(),
    };
}

// --- Role names (failing first: blank names used to be sent) ---

#[tokio::test]
async fn a_role_name_is_one_to_fifty_characters_once_trimmed() {
    let cases: &[(&str, bool)] = &[
        ("", false),
        ("   ", false),
        ("\t\n", false),
        ("a", true),
        ("  a  ", true),
        (&"x".repeat(50), true),
        (&"x".repeat(51), false),
        // Counted in characters, as the wire type counts: 50 two-byte letters fit.
        (&"é".repeat(50), true),
        (&"é".repeat(51), false),
    ];
    for (name, ok) in cases {
        let rig = owner().await;
        script_me(&rig, &[]);
        rig.backend
            .w5b
            .answer("create_role", role_json("new", 50, &["KICK_USER"]));
        let result = rig
            .core
            .create_role(
                COMMUNITY.into(),
                RoleDraft {
                    name: (*name).to_owned(),
                    actions: vec!["KICK_USER".into()],
                    ..RoleDraft::default()
                },
            )
            .await;
        assert_eq!(result.is_ok(), *ok, "{name:?}");
        assert_eq!(
            rig.backend.w5b.count("create_role"),
            usize::from(*ok),
            "{name:?}: refused before any request"
        );
    }
}

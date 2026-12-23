//! W5-B: roles, assignment, channel overrides, bans, timeouts and the moderation log, over real
//! HTTP and sockets, with the backend's rules. Each test names the rule it keeps.

mod common;

use common::*;
use semaphore_fake_server::{FakeServer, entity_uuid};
use serde_json::{Value, json};

fn id(readable: &str) -> String {
    entity_uuid(readable)
}

fn role(readable: &str) -> String {
    entity_uuid(readable)
}

async fn showcase() -> (FakeServer, reqwest::Client, String) {
    let server = start("showcase").await;
    let base = server.base_url();
    (server, http(), base)
}

/// A bearer for a session as another scenario user (`sign_in_as`, then a login).
async fn bearer_for(client: &reqwest::Client, base: &str, username: &str, user_id: &str) -> String {
    let (status, _) = post(
        client,
        base,
        "/__control/sign_in_as",
        json!({ "username": username, "userId": user_id }),
    )
    .await;
    assert_eq!(status, 200);
    let response = client
        .post(format!("{base}/api/auth/login"))
        .json(&json!({ "username": username, "password": "pw" }))
        .send()
        .await
        .unwrap();
    let body: Value = response.json().await.unwrap();
    format!("Bearer {}", body["accessToken"].as_str().expect("a token"))
}

async fn send(
    client: &reqwest::Client,
    method: reqwest::Method,
    base: &str,
    path: &str,
    bearer: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let mut builder = client
        .request(method, format!("{base}{path}"))
        .header("Authorization", bearer);
    if let Some(body) = body {
        builder = builder.json(&body);
    }
    let response = builder.send().await.unwrap();
    let status = response.status().as_u16();
    let text = response.text().await.unwrap();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

#[tokio::test]
async fn the_owner_never_moderates_themselves_and_others_keep_the_rank_rule() {
    let (server, client, base) = showcase().await;
    let couch = id("c-couch");
    // The owner: everyone else, but not themselves (`assertMayModerate`).
    let (_, profile) = get(&client, &base, "/api/users/profile").await;
    let me = profile["id"].as_str().unwrap().to_owned();
    let (status, body) = post(
        &client,
        &base,
        &format!("/api/moderation/timeout/{couch}/{me}"),
        json!({ "durationSeconds": 60 }),
    )
    .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        body["message"],
        "Cannot timeout a user with equal or higher role"
    );
    // A non-owner admin against an equal admin: the strict rank rule.
    server.act_as(
        &couch,
        Some(&id("u-aiko")),
        &["role-community-admin-c-couch"],
    );
    server.act_as(
        &couch,
        Some(&id("u-priya")),
        &["role-community-admin-c-couch"],
    );
    let aiko = bearer_for(&client, &base, "aiko", &id("u-aiko")).await;
    let (status, body) = send(
        &client,
        reqwest::Method::POST,
        &base,
        &format!("/api/moderation/timeout/{couch}/{}", id("u-priya")),
        &aiko,
        Some(json!({ "durationSeconds": 60 })),
    )
    .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        body["message"],
        "Cannot timeout a user with equal or higher role"
    );
}

#[tokio::test]
async fn the_guard_lets_the_instance_owner_through_and_past_the_moderation_rank_rule() {
    let (_server, client, base) = showcase().await;
    let couch = id("c-couch");
    // `me` is the instance owner and only a Member here: RbacGuard lets them read roles...
    let (status, body) = get(&client, &base, &format!("/api/roles/community/{couch}")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["roles"].as_array().unwrap().len(), 4);
    assert_eq!(body["roles"][0]["id"], role("role-community-admin-c-couch"));
    // ...and `assertMayModerate` lets the owner moderate past rank (#722): a Member times out a Member.
    let (status, body) = post(
        &client,
        &base,
        &format!("/api/moderation/timeout/{couch}/{}", id("u-priya")),
        json!({ "durationSeconds": 60 }),
    )
    .await;
    assert!(status < 300, "{status} {body}");

    // A plain member lacks READ_ROLE: the guard's refusal.
    let aiko = bearer_for(&client, &base, "aiko", &id("u-aiko")).await;
    let (status, body) = send(
        &client,
        reqwest::Method::GET,
        &base,
        &format!("/api/roles/community/{couch}"),
        &aiko,
        None,
    )
    .await;
    assert_eq!(status, 403);
    assert_eq!(body["errorCode"], "FORBIDDEN");
    assert_eq!(body["message"], "Forbidden resource");
    // Their own roles need nothing.
    let (status, body) = send(
        &client,
        reqwest::Method::GET,
        &base,
        &format!("/api/roles/my/community/{couch}"),
        &aiko,
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["roles"][0]["name"], "Member");
}

#[tokio::test]
async fn channel_roles_are_community_roles_and_hidden_channels_answer_none() {
    // `RolesController.getMyRolesForChannel`: the channel's community roles for the caller, no
    // channel overwrites (issue #644), and an empty list for a channel they can't see — exactly
    // what a missing channel answers.
    let (server, client, base) = showcase().await;
    let couch = id("c-couch");
    let general = id("cc-general");
    let path = format!("/api/roles/my/channel/{general}");

    let (status, body) = get(&client, &base, &path).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["userId"], id("me").as_str());
    assert_eq!(body["resourceId"], general.as_str());
    assert_eq!(body["resourceType"], "CHANNEL");
    assert_eq!(
        body["roles"].as_array().unwrap().len(),
        1,
        "me is only a Member in c-couch: {body}"
    );
    assert_eq!(body["roles"][0]["id"], role("role-member-c-couch"));

    // Another member's own roles, with their own session.
    let samira = bearer_for(&client, &base, "samira", &id("u-samira")).await;
    let (status, body) = send(&client, reqwest::Method::GET, &base, &path, &samira, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["roles"][0]["id"], role("role-community-admin-c-couch"));

    // A non-member of the community sees no roles, as they see no channel.
    let mateo = bearer_for(&client, &base, "mateo", &id("u-mateo")).await;
    let (status, body) = send(&client, reqwest::Method::GET, &base, &path, &mateo, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["roles"], json!([]));

    // act_as changes what the route answers, from the same RBAC model the guard uses.
    server.act_as(&couch, None, &[&role("role-mods-c-couch")]);
    let (_, body) = get(&client, &base, &path).await;
    assert_eq!(body["roles"][0]["id"], role("role-mods-c-couch"));
    // Overwrites are not applied here (issue #644): the role keeps its actions.
    let (status, _) = put(
        &client,
        &base,
        &format!("/api/channels/{general}/overwrites"),
        json!({ "preset": "CUSTOM", "overwrites": [
            { "targetType": "EVERYONE", "allow": [], "deny": ["PIN_MESSAGE"] }
        ] }),
    )
    .await;
    assert_eq!(status, 200);
    let (_, body) = get(&client, &base, &path).await;
    assert!(
        body["roles"][0]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "PIN_MESSAGE"),
        "the role as stored, not the channel's effective actions: {body}"
    );

    // A private channel with no list: a member who isn't on it gets nothing; the instance owner
    // still sees the channel (and their community roles there).
    let (status, made) = post(
        &client,
        &base,
        "/api/channels",
        json!({ "name": "secret", "communityId": couch, "type": "TEXT", "isPrivate": true }),
    )
    .await;
    assert_eq!(status, 201, "{made}");
    let secret = made["id"].as_str().unwrap().to_owned();
    let secret_path = format!("/api/roles/my/channel/{secret}");
    let (status, body) = send(
        &client,
        reqwest::Method::GET,
        &base,
        &secret_path,
        &samira,
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["roles"], json!([]));
    let (_, body) = get(&client, &base, &secret_path).await;
    assert_eq!(body["roles"][0]["id"], role("role-mods-c-couch"));

    // On its list, that member gets their roles again.
    let (status, body) = post(
        &client,
        &base,
        "/api/channel-membership",
        json!({ "channelId": secret, "userId": id("u-samira") }),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let (_, body) = send(
        &client,
        reqwest::Method::GET,
        &base,
        &secret_path,
        &samira,
        None,
    )
    .await;
    assert_eq!(body["roles"][0]["id"], role("role-community-admin-c-couch"));
}

#[tokio::test]
async fn roles_are_managed_below_your_own_with_only_what_you_hold() {
    let (server, client, base) = showcase().await;
    let couch = id("c-couch");
    // The owner makes a "Lead" role between Admin (10) and Moderator (20) and hands it to Marcus.
    let (status, lead) = post(
        &client,
        &base,
        &format!("/api/roles/community/{couch}"),
        json!({ "name": "Lead", "position": 15, "actions": ["READ_ROLE", "CREATE_ROLE", "UPDATE_ROLE", "UPDATE_MEMBER", "KICK_USER", "BAN_USER", "READ_MEMBER"] }),
    )
    .await;
    assert_eq!(status, 201, "{lead}");
    assert_eq!(lead["position"], 15);
    let lead_id = lead["id"].as_str().unwrap().to_owned();
    server.act_as(&couch, Some(&id("u-marcus")), &[&lead_id]);
    let marcus = bearer_for(&client, &base, "dropbear", &id("u-marcus")).await;
    let put_role = |role_id: String, body: Value| {
        let (client, base, marcus) = (client.clone(), base.clone(), marcus.clone());
        let couch = couch.clone();
        async move {
            send(
                &client,
                reqwest::Method::PUT,
                &base,
                &format!("/api/roles/community/{couch}/{role_id}"),
                &marcus,
                Some(body),
            )
            .await
        }
    };

    // Below him, with actions he holds: fine.
    let (status, body) = put_role(
        role("role-moderator-c-couch"),
        json!({ "actions": ["KICK_USER", "BAN_USER"] }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    // An action he lacks.
    let (status, body) = put_role(
        role("role-moderator-c-couch"),
        json!({ "actions": ["KICK_USER", "DELETE_COMMUNITY"] }),
    )
    .await;
    assert_eq!(status, 403);
    assert_eq!(
        body["message"],
        "Cannot grant permissions you do not have: DELETE_COMMUNITY"
    );
    // A role above him.
    let (status, body) = put_role(
        role("role-community-admin-c-couch"),
        json!({ "actions": ["KICK_USER"] }),
    )
    .await;
    assert_eq!(status, 403);
    assert_eq!(
        body["message"],
        "You can only manage roles below your highest role"
    );
    // A default role keeps its name.
    let (status, body) = put_role(
        role("role-member-c-couch"),
        json!({ "name": "Folks", "actions": [] }),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(
        body["message"],
        "Cannot change the name of default roles. Only permissions can be modified."
    );
    // A new role of his lands just below him when no position is asked for.
    let (status, made) = send(
        &client,
        reqwest::Method::POST,
        &base,
        &format!("/api/roles/community/{couch}"),
        &marcus,
        Some(json!({ "name": "Helpers", "actions": ["KICK_USER"] })),
    )
    .await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(made["position"], 31);
    // A name taken.
    let (status, _) = send(
        &client,
        reqwest::Method::POST,
        &base,
        &format!("/api/roles/community/{couch}"),
        &marcus,
        Some(json!({ "name": "Helpers", "actions": [] })),
    )
    .await;
    assert_eq!(status, 409);

    // Reordering may not move what is at or above him.
    let all: Vec<String> = [
        role("role-moderator-c-couch"),
        role("role-community-admin-c-couch"),
        lead_id.clone(),
        role("role-mods-c-couch"),
        made["id"].as_str().unwrap().to_owned(),
    ]
    .into();
    let (status, body) = send(
        &client,
        reqwest::Method::PATCH,
        &base,
        &format!("/api/roles/community/{couch}/reorder"),
        &marcus,
        Some(json!({ "roleIds": all })),
    )
    .await;
    assert_eq!(status, 403);
    assert_eq!(
        body["message"],
        "You can only reorder roles below your highest role"
    );
    // The owner may, and positions become 10, 20, ... with Member at 100.
    let (status, body) = request(
        &client,
        reqwest::Method::PATCH,
        &base,
        &format!("/api/roles/community/{couch}/reorder"),
        Some(json!({ "roleIds": all })),
        true,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let positions: Vec<(String, i64)> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["name"].as_str().unwrap().to_owned(),
                r["position"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        positions,
        [
            ("Moderator".to_owned(), 10),
            ("Community Admin".to_owned(), 20),
            ("Lead".to_owned(), 30),
            ("mods".to_owned(), 40),
            ("Helpers".to_owned(), 50),
            ("Member".to_owned(), 100),
        ]
    );
}

#[tokio::test]
async fn assigning_needs_the_role_below_you_and_a_member_you_outrank() {
    let (server, client, base) = showcase().await;
    let couch = id("c-couch");
    server.act_as(
        &couch,
        Some(&id("u-marcus")),
        &["role-moderator-c-couch", "role-member-c-couch"],
    );
    let marcus = bearer_for(&client, &base, "dropbear", &id("u-marcus")).await;
    let mut priya = connect_as(&base, &id("u-priya")).await;
    let assign = |user: &str, role_id: &str| {
        let (client, base, marcus) = (client.clone(), base.clone(), marcus.clone());
        let path = format!("/api/roles/community/{couch}/assign");
        let body = json!({ "userId": id(user), "roleId": role(role_id) });
        async move {
            send(
                &client,
                reqwest::Method::POST,
                &base,
                &path,
                &marcus,
                Some(body),
            )
            .await
        }
    };
    // Moderator (20, and Member) gives a Member "mods" (30): it holds CREATE_INVITE, which he
    // doesn't, so it is refused (`assertHolds` on the role's actions).
    let (status, body) = assign("u-priya", "role-mods-c-couch").await;
    assert_eq!(status, 403);
    assert!(
        body["message"]
            .as_str()
            .unwrap()
            .starts_with("Cannot grant permissions you do not have:"),
        "{body}"
    );
    // The Member role: fine, and the community hears of it.
    server.act_as(&couch, Some(&id("u-priya")), &[]);
    let (status, body) = assign("u-priya", "role-member-c-couch").await;
    assert_eq!(status, 204, "{body}");
    let heard = settle(&server, &mut [&mut priya]).await;
    assert_eq!(names(&heard[0]), ["roleAssigned"]);
    assert_eq!(heard[0][0].1["roleName"], "Member");
    // Someone above him.
    let (status, body) = assign("u-samira", "role-member-c-couch").await;
    assert_eq!(status, 403);
    assert_eq!(
        body["message"],
        "You can only change the roles of members ranked below you"
    );
    // Roles of a non-member.
    let (status, body) = assign("u-mateo", "role-member-c-couch").await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["message"], "User is not a member of this community");
}

#[tokio::test]
async fn a_ban_removes_the_member_tells_them_first_and_is_logged() {
    let (server, client, base) = showcase().await;
    let couch = id("c-couch");
    let (status, banner) = post(
        &client,
        &base,
        &format!("/api/roles/community/{couch}"),
        json!({ "name": "Bouncer", "position": 15, "actions": ["BAN_USER", "UNBAN_USER", "TIMEOUT_USER", "VIEW_BAN_LIST", "VIEW_MODERATION_LOGS", "READ_MEMBER"] }),
    )
    .await;
    assert_eq!(status, 201);
    server.act_as(&couch, None, &[banner["id"].as_str().unwrap()]);
    let mut me = connect_as(&base, &id("me")).await;
    let mut kwame = connect_as(&base, &id("u-kwame")).await;
    let (status, body) = post(
        &client,
        &base,
        &format!("/api/moderation/ban/{couch}/{}", id("u-kwame")),
        json!({ "reason": "spam" }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["message"], "User banned successfully");
    let heard = settle(&server, &mut [&mut me, &mut kwame]).await;
    // Theirs first, from their own room, with who banned them and why; the community only that
    // they are gone.
    assert_eq!(names(&heard[1]), ["userBanned"]);
    assert_eq!(
        heard[1][0].1,
        json!({ "communityId": couch, "userId": id("u-kwame"), "moderatorId": id("me"), "reason": "spam" })
    );
    // `me` also sees kwame leave the call they were in; the ban is what follows.
    assert_eq!(names(&heard[0]).last(), Some(&"userBanned"));
    assert_eq!(
        heard[0].last().expect("an event").1,
        json!({ "communityId": couch, "userId": id("u-kwame") })
    );
    // Banned again: no longer a member (with no role left, the rank rule passes first).
    let (status, body) = post(
        &client,
        &base,
        &format!("/api/moderation/ban/{couch}/{}", id("u-kwame")),
        json!({}),
    )
    .await;
    assert_eq!(status, 404, "{body}");
    // Above or level with a non-owner moderator: refused (the owner above skips the rank rule).
    server.act_as(
        &couch,
        Some(&id("u-aiko")),
        &[banner["id"].as_str().unwrap()],
    );
    let aiko = bearer_for(&client, &base, "aiko", &id("u-aiko")).await;
    let (status, body) = send(
        &client,
        reqwest::Method::POST,
        &base,
        &format!("/api/moderation/ban/{couch}/{}", id("u-samira")),
        &aiko,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        body["message"],
        "Cannot ban a user with equal or higher role"
    );

    let (status, list) = get(&client, &base, &format!("/api/moderation/bans/{couch}")).await;
    assert_eq!(status, 200);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["user"]["id"], id("u-kwame"));
    assert_eq!(list[0]["moderator"]["id"], id("me"));
    let (_, logs) = get(
        &client,
        &base,
        &format!("/api/moderation/logs/{couch}?action=BAN_USER"),
    )
    .await;
    assert_eq!(logs["total"], 1);
    assert_eq!(logs["logs"][0]["targetUser"]["id"], id("u-kwame"));

    // Lifting: by the instance owner, whatever set it.
    let (status, body) = delete(
        &client,
        &base,
        &format!("/api/moderation/ban/{couch}/{}", id("u-kwame")),
        json!({}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (_, list) = get(&client, &base, &format!("/api/moderation/bans/{couch}")).await;
    assert_eq!(list, json!([]));
    let (status, _) = delete(
        &client,
        &base,
        &format!("/api/moderation/ban/{couch}/{}", id("u-kwame")),
        json!({}),
    )
    .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_timeout_set_by_a_higher_rank_is_not_yours_to_lift() {
    let (server, client, base) = showcase().await;
    let couch = id("c-couch");
    // Samira (Admin, 10) times Priya out; Marcus (Moderator, 20) may not lift it.
    let samira = bearer_for(&client, &base, "samira", &id("u-samira")).await;
    server.act_as(&couch, Some(&id("u-marcus")), &["role-moderator-c-couch"]);
    let marcus = bearer_for(&client, &base, "dropbear", &id("u-marcus")).await;
    let mut priya = connect_as(&base, &id("u-priya")).await;
    let path = format!("/api/moderation/timeout/{couch}/{}", id("u-priya"));
    let (status, body) = send(
        &client,
        reqwest::Method::POST,
        &base,
        &path,
        &samira,
        Some(json!({ "durationSeconds": 30 })),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    let (status, body) = send(
        &client,
        reqwest::Method::POST,
        &base,
        &path,
        &samira,
        Some(json!({ "durationSeconds": 600, "reason": "cool off" })),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    // Her own room's first, with who timed her out and why, then the community's, with only
    // until when.
    let heard = settle(&server, &mut [&mut priya]).await;
    assert_eq!(names(&heard[0]), ["userTimedOut", "userTimedOut"]);
    let own = &heard[0][0].1;
    assert_eq!(own["durationSeconds"], 600);
    assert_eq!(own["moderatorId"], id("u-samira").as_str());
    assert_eq!(own["reason"], "cool off");
    assert!(own["expiresAt"].is_string(), "{own}");
    let community = &heard[0][1].1;
    assert_eq!(community["communityId"], couch.as_str());
    assert_eq!(community["userId"], id("u-priya").as_str());
    assert_eq!(community["durationSeconds"], 600);
    assert_eq!(community["expiresAt"], own["expiresAt"]);
    assert!(community.get("moderatorId").is_none(), "{community}");
    assert!(community.get("reason").is_none(), "{community}");
    let (_, status_body) = get(
        &client,
        &base,
        &format!("/api/moderation/timeout-status/{couch}/{}", id("u-priya")),
    )
    .await;
    assert_eq!(status_body["isTimedOut"], true);

    let (status, body) = send(
        &client,
        reqwest::Method::DELETE,
        &base,
        &path,
        &marcus,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, 403);
    assert_eq!(
        body["message"],
        "Cannot lift a timeout set by a higher role"
    );
    let (status, _) = send(
        &client,
        reqwest::Method::DELETE,
        &base,
        &path,
        &samira,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, 200);
    // The same two audiences: who lifted it and why for her, that it is lifted for the community.
    let heard = settle(&server, &mut [&mut priya]).await;
    assert_eq!(names(&heard[0]), ["timeoutRemoved", "timeoutRemoved"]);
    assert_eq!(
        heard[0][0].1,
        json!({ "communityId": couch, "userId": id("u-priya"), "moderatorId": id("u-samira") })
    );
    assert_eq!(
        heard[0][1].1,
        json!({ "communityId": couch, "userId": id("u-priya") })
    );
}

#[tokio::test]
async fn overrides_are_replaced_whole_and_checked_like_the_backend() {
    let (server, client, base) = showcase().await;
    let general = id("cc-general");
    let mut aiko = connect_as(&base, &id("u-aiko")).await;
    let path = format!("/api/channels/{general}/overwrites");
    let (status, body) = get(&client, &base, &path).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["overwrites"], json!([]));
    let (status, body) = put(
        &client,
        &base,
        &path,
        json!({ "preset": "READ_ONLY", "overwrites": [
            { "targetType": "EVERYONE", "allow": [], "deny": ["CREATE_MESSAGE"] },
            { "targetType": "ROLE", "roleId": role("role-moderator-c-couch"), "allow": ["CREATE_MESSAGE"], "deny": [] }
        ] }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["preset"], "READ_ONLY");
    assert_eq!(body["overwrites"].as_array().unwrap().len(), 2);
    let heard = settle(&server, &mut [&mut aiko]).await;
    assert_eq!(names(&heard[0]), ["channelPermissionsUpdated"]);
    let (status, body) = put(
        &client,
        &base,
        &path,
        json!({ "preset": "CUSTOM", "overwrites": [
            { "targetType": "EVERYONE", "allow": ["READ_CHANNEL"], "deny": [] }
        ] }),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(
        body["message"],
        "EVERYONE can’t be allowed or denied View: make the channel private instead"
    );
    let (status, body) = put(
        &client,
        &base,
        &path,
        json!({ "preset": "CUSTOM", "overwrites": [] }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["overwrites"], json!([]));
}

#[tokio::test]
async fn overrides_work_on_a_channel_made_at_runtime() {
    let (_server, client, base) = showcase().await;
    let couch = id("c-couch");
    let (status, made) = post(
        &client,
        &base,
        "/api/channels",
        json!({ "name": "fresh", "communityId": couch, "type": "TEXT", "isPrivate": false }),
    )
    .await;
    assert!(status == 201 || status == 200, "{made}");
    let channel = made["id"].as_str().unwrap().to_owned();
    let path = format!("/api/channels/{channel}/overwrites");
    let (status, body) = get(&client, &base, &path).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["channelId"], channel.as_str());
    let (status, body) = put(
        &client,
        &base,
        &path,
        json!({ "preset": "ANNOUNCEMENT", "overwrites": [
            { "targetType": "EVERYONE", "allow": [], "deny": ["CREATE_MESSAGE", "ATTACH_FILES"] }
        ] }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["preset"], "ANNOUNCEMENT");
    // A channel nobody made.
    let (status, _) = get(
        &client,
        &base,
        "/api/channels/00000000-0000-4000-8000-00000000dead/overwrites",
    )
    .await;
    assert_eq!(status, 404);
}

/// View entries, the private switch in the same save and who sees the channel afterwards; and a
/// server before View entries, which knows none of it.
#[tokio::test]
async fn view_and_privacy_are_saved_together_and_older_servers_refuse_them() {
    let (_server, client, base) = showcase().await;
    let general = id("cc-general");
    let path = format!("/api/channels/{general}/overwrites");
    let viewers = format!("/api/membership/channel/{general}/viewers");
    let (_, body) = get(&client, &base, &path).await;
    assert_eq!(body["isPrivate"], false);
    assert!(
        body["overridableActions"]
            .as_array()
            .unwrap()
            .contains(&json!("READ_CHANNEL"))
    );
    let (_, everyone) = get(&client, &base, &viewers).await;
    let everyone = everyone["members"].as_array().unwrap().len();

    let change = |expected_private: bool| {
        json!({ "preset": "CUSTOM", "includesView": true, "isPrivate": true,
            "expectedIsPrivate": expected_private, "overwrites": [
                { "targetType": "ROLE", "roleId": role("role-moderator-c-couch"),
                  "allow": ["READ_CHANNEL"], "deny": [] }
            ] })
    };
    // Loaded before the channel's privacy changed: nothing is saved.
    let (status, body) = put(&client, &base, &path, change(true)).await;
    assert_eq!(status, 409, "{body}");
    let (status, body) = put(&client, &base, &path, change(false)).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["isPrivate"], true);
    let (_, seen) = get(&client, &base, &viewers).await;
    assert!(seen["members"].as_array().unwrap().len() <= everyone);

    // An old web client's save (no `includesView`) keeps the View entries.
    let (status, body) = put(
        &client,
        &base,
        &path,
        json!({ "preset": "NORMAL", "overwrites": [] }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["overwrites"][0]["allow"], json!(["READ_CHANNEL"]));

    let (status, _) = post(
        &client,
        &base,
        "/__control/legacy_channel_permissions",
        json!({ "on": true }),
    )
    .await;
    assert_eq!(status, 200);
    let (_, body) = get(&client, &base, &path).await;
    assert!(body.get("overridableActions").is_none(), "{body}");
    assert!(body.get("isPrivate").is_none(), "{body}");
    let (status, _) = put(&client, &base, &path, change(true)).await;
    assert_eq!(status, 400);
    // Nor a revision: it sends none and takes none.
    assert!(body.get("revision").is_none(), "{body}");
    let (status, body) = put(
        &client,
        &base,
        &path,
        json!({ "preset": "NORMAL", "overwrites": [], "expectedRevision": "r1" }),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    let (status, _) = get(&client, &base, &viewers).await;
    assert_eq!(status, 404);
}

/// As the backend's `RequiredAnyActions(VIEW_BAN_LIST, TIMEOUT_USER)` on the timeout list: a
/// moderator who can only set timeouts reads who is timed out, not the bans.
#[tokio::test]
async fn a_timeout_only_moderator_reads_the_timeouts_but_not_the_bans() {
    let (server, client, base) = showcase().await;
    let couch = id("c-couch");
    let (status, role) = post(
        &client,
        &base,
        &format!("/api/roles/community/{couch}"),
        json!({ "name": "Timer", "position": 15, "actions": ["TIMEOUT_USER", "READ_MEMBER"] }),
    )
    .await;
    assert_eq!(status, 201);
    let role = role["id"].as_str().unwrap().to_owned();
    server.act_as(&couch, Some(&id("u-marcus")), &[&role]);
    let bearer = bearer_for(&client, &base, "marcus", &id("u-marcus")).await;
    let read = |path: String| {
        let (client, base, bearer) = (client.clone(), base.clone(), bearer.clone());
        async move { send(&client, reqwest::Method::GET, &base, &path, &bearer, None).await }
    };
    let (status, body) = read(format!("/api/moderation/timeouts/{couch}")).await;
    assert_eq!(status, 200, "{body}");
    let (status, _) = read(format!("/api/moderation/bans/{couch}")).await;
    assert_eq!(status, 403);
}

#[tokio::test]
async fn moderate_as_acts_with_the_moderators_own_checks_and_events() {
    let (server, client, base) = showcase().await;
    let couch = id("c-couch");
    let (status, bouncer) = post(
        &client,
        &base,
        &format!("/api/roles/community/{couch}"),
        json!({ "name": "Bouncer", "position": 15, "actions": ["BAN_USER", "TIMEOUT_USER", "KICK_USER", "VIEW_BAN_LIST", "READ_MEMBER"] }),
    )
    .await;
    assert_eq!(status, 201);
    let bouncer = bouncer["id"].as_str().unwrap().to_owned();
    server.act_as(&couch, Some(&id("u-marcus")), &[&bouncer]);
    let mut kwame = connect_as(&base, &id("u-kwame")).await;
    let control = |body: Value| {
        let (client, base) = (client.clone(), base.clone());
        async move { post(&client, &base, "/__control/moderate_as", body).await }
    };

    // A timeout, as marcus: the room hears it, the list has it, with marcus as the moderator.
    let (status, body) = control(json!({
        "moderatorId": id("u-marcus"), "action": "timeout", "communityId": couch,
        "userId": id("u-kwame"), "durationSeconds": 600, "reason": "cool off",
    }))
    .await;
    assert_eq!(status, 200, "{body}");
    let heard = settle(&server, &mut [&mut kwame]).await;
    assert_eq!(
        names(&heard[0]),
        ["userTimedOut", "userTimedOut"],
        "{heard:?}"
    );
    assert_eq!(heard[0][0].1["moderatorId"], id("u-marcus").as_str());
    assert_eq!(heard[0][0].1["reason"], "cool off");
    let community = &heard[0][1].1;
    assert_eq!(community["durationSeconds"], 600);
    assert!(community.get("moderatorId").is_none(), "{community}");
    assert!(community.get("reason").is_none(), "{community}");
    let (_, list) = get(&client, &base, &format!("/api/moderation/timeouts/{couch}")).await;
    assert_eq!(list[0]["user"]["id"], id("u-kwame"));
    assert_eq!(list[0]["moderator"]["id"], id("u-marcus"));
    // Their channel capabilities say until when, as the composer's lock reads it.
    let kwame_bearer = bearer_for(&client, &base, "kwam3", &id("u-kwame")).await;
    let (status, caps) = send(
        &client,
        reqwest::Method::GET,
        &base,
        &format!("/api/channels/community/{couch}/permissions/me"),
        &kwame_bearer,
        None,
    )
    .await;
    assert_eq!(status, 200, "{caps}");
    assert!(caps["channels"][0]["timedOutUntil"].is_string(), "{caps}");
    // As the backend's `TIMEOUT_BLOCKED_ACTIONS`: they can still connect and listen, not speak,
    // turn the camera on or share a screen.
    let first = &caps["channels"][0];
    assert_eq!(first["connect"], true, "{caps}");
    assert_eq!(first["speak"], false, "{caps}");
    assert_eq!(first["video"], false, "{caps}");
    assert_eq!(first["share"], false, "{caps}");
    let (_, mine) = get(
        &client,
        &base,
        &format!("/api/channels/community/{couch}/permissions/me"),
    )
    .await;
    assert!(mine["channels"][0]["timedOutUntil"].is_null(), "{mine}");
    assert_eq!(mine["channels"][0]["speak"], true, "{mine}");

    // The checks are the moderator's: no ban on someone ranked above them, nothing without the
    // action.
    let (status, body) = control(json!({
        "moderatorId": id("u-marcus"), "action": "ban", "communityId": couch,
        "userId": id("u-samira"),
    }))
    .await;
    assert_eq!(status, 403, "{body}");
    let (status, _) = control(json!({
        "moderatorId": id("u-kwame"), "action": "kick", "communityId": couch,
        "userId": id("u-marcus"),
    }))
    .await;
    assert_eq!(status, 403);

    // A ban: they hear it first, then they're gone.
    let (status, body) = control(json!({
        "moderatorId": id("u-marcus"), "action": "ban", "communityId": couch,
        "userId": id("u-kwame"), "reason": "spam",
    }))
    .await;
    assert_eq!(status, 200, "{body}");
    let heard = settle(&server, &mut [&mut kwame]).await;
    assert_eq!(names(&heard[0])[0], "userBanned");
    assert_eq!(heard[0][0].1["reason"], "spam");
    // Their community list no longer has it.
    let (_, mine) = send(
        &client,
        reqwest::Method::GET,
        &base,
        "/api/community/mine",
        &kwame_bearer,
        None,
    )
    .await;
    assert!(
        mine.as_array()
            .unwrap()
            .iter()
            .all(|community| community["id"] != couch.as_str()),
        "{mine}"
    );

    // Bad requests.
    for body in [
        json!({ "action": "ban", "communityId": couch, "userId": id("u-kwame") }),
        json!({ "moderatorId": id("u-marcus"), "action": "mute", "communityId": couch, "userId": id("u-kwame") }),
        json!({ "moderatorId": id("u-marcus"), "action": "timeout", "communityId": couch, "userId": id("u-kwame"), "durationSeconds": 5 }),
    ] {
        let (status, _) = control(body).await;
        assert_eq!(status, 400);
    }
}

/// As the backend: a channel the caller can't view isn't in their capabilities at all.
#[tokio::test]
async fn capabilities_leave_hidden_channels_out() {
    let (server, client, base) = showcase().await;
    let couch = id("c-couch");
    let general = id("cc-general");
    let path = format!("/api/channels/community/{couch}/permissions/me");
    let listed = |body: &Value| {
        body["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|channel| channel["channelId"] == general.as_str())
    };
    let (status, body) = get(&client, &base, &path).await;
    assert_eq!(status, 200, "{body}");
    assert!(listed(&body), "{body}");
    let (status, role) = post(
        &client,
        &base,
        &format!("/api/roles/community/{couch}"),
        json!({ "name": "Guest", "position": 50, "actions": ["READ_CHANNEL"] }),
    )
    .await;
    assert_eq!(status, 201, "{role}");
    let role = role["id"].as_str().unwrap().to_owned();
    let (status, body) = put(
        &client,
        &base,
        &format!("/api/channels/{general}/overwrites"),
        json!({ "preset": "CUSTOM", "includesView": true, "overwrites": [
            { "targetType": "ROLE", "roleId": role, "allow": [], "deny": ["READ_CHANNEL"] }
        ] }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    server.act_as(&couch, Some(&id("u-marcus")), &[&role]);
    let marcus = bearer_for(&client, &base, "dropbear", &id("u-marcus")).await;
    let (status, body) = send(&client, reqwest::Method::GET, &base, &path, &marcus, None).await;
    assert_eq!(status, 200);
    assert!(!listed(&body), "{body}");
}

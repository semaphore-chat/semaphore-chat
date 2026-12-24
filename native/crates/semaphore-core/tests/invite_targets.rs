//! `Core::invite_targets`: which communities an invite may name, and what it asks the server for.

mod common;

use common::w5b::{role_json, user_roles_json};
use common::*;
use semaphore_core::invites::InviteTargets;
use semaphore_core::model::LoadState;
use serde_json::json;

const EVERY_ADMIN_ACTION: &[&str] = &semaphore_core::model::INSTANCE_ADMIN_ACTIONS;

fn ids() -> Vec<String> {
    vec!["open".into(), "shut".into()]
}

fn script(rig: &Rig, instance: &[&str]) {
    rig.backend.w3.answer(
        "instance_roles",
        json!({ "userId": ME, "roles": [role_json("mine", 40, instance)] }),
    );
    for (community, actions) in [("open", "CREATE_INVITE"), ("shut", "READ_MEMBER")] {
        rig.backend.w5b.answer(
            &format!("my_roles {community}"),
            user_roles_json(ME, community, &[role_json("r", 40, &[actions])]),
        );
    }
}

/// Asks until the answer has arrived.
async fn targets(rig: &mut Rig) -> InviteTargets {
    for _ in 0..3 {
        rig.core.invite_targets(ids());
        rig.settle().await;
    }
    rig.core.invite_targets(ids())
}

#[tokio::test]
async fn only_communities_with_create_invite_and_no_role_list_is_read() {
    let rig = Rig::new();
    script(&rig, &["CREATE_INSTANCE_INVITE"]);
    let release = rig.backend.w3.hold("instance_roles");
    let mut rig = rig.signed_in().await;
    // While the instance roles are out, this user may still turn out to have full authority:
    // the answer stays `Loading` and locks nothing.
    rig.core.invite_targets(ids());
    // Driven beside the checks: the held read keeps the core from ever going idle.
    tokio::join!(rig.core.run_until_idle(), async {
        for _ in 0..20 {
            tokio::task::yield_now().await;
            let early = rig.core.invite_targets(ids());
            assert_eq!((early.state, early.refused.len()), (LoadState::Loading, 0));
        }
        release.send(()).unwrap();
    });
    let got = targets(&mut rig).await;
    assert_eq!(got.state, LoadState::Ready);
    assert_eq!(got.refused, ["shut"]);
    let calls = rig.backend.w5b.calls();
    assert!(
        calls.iter().all(|call| call.starts_with("my_roles ")),
        "{calls:?}"
    );
}

#[tokio::test]
async fn full_authority_asks_nothing_about_communities() {
    let rig = Rig::new();
    script(&rig, EVERY_ADMIN_ACTION);
    let mut rig = rig.signed_in().await;
    let got = targets(&mut rig).await;
    assert_eq!((got.state, got.refused.len()), (LoadState::Ready, 0));
    assert!(rig.backend.w5b.calls().is_empty());
}

#[tokio::test]
async fn the_owner_asks_nothing_at_all() {
    let rig = Rig::with_media();
    let mut me = user_json(ME);
    me["role"] = json!("OWNER");
    rig.backend.w3.answer("profile", me);
    let rig = rig.signed_in().await;
    let got = rig.core.invite_targets(ids());
    assert_eq!((got.state, got.refused.len()), (LoadState::Ready, 0));
    assert!(rig.backend.w5b.calls().is_empty());
}

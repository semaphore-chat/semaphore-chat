//! A community's custom invite link: the shared name rules, its words, and reading, setting and
//! removing the link.

mod common;

use common::w5a::{COMMUNITY, invite_json};
use common::*;
use semaphore_core::custom_links::{
    CustomLinkProblem, custom_link_change_warning, custom_link_joined, custom_link_no_account_text,
    custom_link_note, custom_link_problem, custom_link_problem_text, custom_link_sign_in_text,
    custom_link_turn_off_text,
};
use semaphore_core::model::{AdminActionKind, LoadState, RegistrationMode};
use semaphore_core::platform::CoreError;
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};

fn custom_link_json(name: Option<&str>, uses: i64, allows_sign_up: bool) -> Value {
    json!({
        "communityId": COMMUNITY,
        "name": name,
        "uses": uses,
        "allowsSignUp": allows_sign_up,
    })
}

#[test]
fn names_follow_the_shared_rule() {
    for (name, expected) in [
        ("ab", Some(CustomLinkProblem::Short)),
        ("xyz", None),
        (&"b".repeat(32), None),
        (&"a".repeat(33), Some(CustomLinkProblem::Long)),
        ("-ab", Some(CustomLinkProblem::Hyphens)),
        ("ab-", Some(CustomLinkProblem::Hyphens)),
        ("a--b", Some(CustomLinkProblem::Hyphens)),
        ("café", Some(CustomLinkProblem::Characters)),
        ("a_bc", Some(CustomLinkProblem::Characters)),
        ("a bc", Some(CustomLinkProblem::Characters)),
        ("ABC", Some(CustomLinkProblem::Characters)),
    ] {
        assert_eq!(custom_link_problem(name), expected, "{name:?}");
    }
    assert_eq!(
        custom_link_problem_text(CustomLinkProblem::Characters),
        "Use only letters, numbers and hyphens."
    );
    assert_eq!(
        custom_link_problem_text(CustomLinkProblem::Short),
        "Use at least 3 characters."
    );
    assert_eq!(
        custom_link_problem_text(CustomLinkProblem::Long),
        "Use 32 characters or fewer."
    );
    assert_eq!(
        custom_link_problem_text(CustomLinkProblem::Hyphens),
        "Start and end with a letter or number, and use one hyphen at a time."
    );
}

#[test]
fn the_words_match_the_section_five_copy() {
    assert_eq!(
        custom_link_note(RegistrationMode::Open, false),
        "Anyone who knows or guesses this link can join this community, including people new to this server."
    );
    assert_eq!(
        custom_link_note(RegistrationMode::InviteOnly, false),
        "Anyone with an account on this server who knows or guesses this link can join this community. People without an account still need an invite link."
    );
    assert_eq!(
        custom_link_note(RegistrationMode::Closed, false),
        "Anyone with an account on this server who knows or guesses this link can join this community. This server isn't taking new accounts."
    );
    assert_eq!(
        custom_link_change_warning("old-name"),
        "\u{201c}old-name\u{201d} stops working at once, and another community can take it."
    );
    assert_eq!(
        custom_link_turn_off_text("our-name"),
        "\u{201c}our-name\u{201d} stops working at once, and another community can take the name. People who joined with it stay."
    );
    assert_eq!(custom_link_joined(0), "0 joined with this link");
    assert_eq!(custom_link_joined(1), "1 joined with this link");
    assert_eq!(custom_link_joined(1_204), "1,204 joined with this link");
    assert_eq!(
        custom_link_no_account_text(RegistrationMode::InviteOnly, None),
        "No account yet? Ask someone on this server for an invite link."
    );
    assert_eq!(
        custom_link_no_account_text(RegistrationMode::Closed, None),
        "This server isn't taking new accounts."
    );
    assert_eq!(
        custom_link_no_account_text(RegistrationMode::Open, None),
        ""
    );
    // With a sign-in provider
    for mode in [RegistrationMode::InviteOnly, RegistrationMode::Closed] {
        assert_eq!(
            custom_link_note(mode, true),
            "Anyone who can sign in to this server and knows or guesses this link can join this community."
        );
        assert_eq!(
            custom_link_no_account_text(mode, Some("Sign in with Acme")),
            "No account yet? \u{201c}Sign in with Acme\u{201d} may create one."
        );
    }
    assert_eq!(
        custom_link_note(RegistrationMode::Open, true),
        custom_link_note(RegistrationMode::Open, false)
    );
    assert_eq!(
        custom_link_no_account_text(RegistrationMode::Open, Some("Acme")),
        ""
    );
    assert_eq!(custom_link_sign_in_text(true), "Sign in to join.");
    assert_eq!(
        custom_link_sign_in_text(false),
        "Sign in to join with your account on this server."
    );
}

#[test]
fn the_card_note_believes_the_link_over_the_mode() {
    use RegistrationMode::{Closed, InviteOnly, Open};
    use semaphore_core::custom_links::custom_link_card_note;
    for mode in [Open, InviteOnly, Closed] {
        assert_eq!(
            custom_link_card_note(true, mode, false),
            custom_link_note(Open, false)
        );
    }
    assert_eq!(
        custom_link_card_note(false, Open, false),
        custom_link_note(InviteOnly, false)
    );
    assert_eq!(
        custom_link_card_note(false, Closed, false),
        custom_link_note(Closed, false)
    );
    assert_eq!(
        custom_link_card_note(false, Closed, true),
        custom_link_note(Closed, true)
    );
}

#[tokio::test]
async fn a_plain_404_means_no_card_and_a_proxy_page_or_502_is_a_failed_read() {
    // A current server without the link answers 200 with name null; an older server answers 404
    // with an API code.
    let mut rig = Rig::new().signed_in().await;
    rig.backend.w4.answer("community_invites", json!([]));
    rig.backend
        .w4
        .fail_next("custom_link", refusal(404, "NOT_FOUND"));
    rig.core.community_invites(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.community_invites(COMMUNITY.into());
    assert_eq!(view.state, LoadState::Ready);
    assert_eq!(view.custom.state, LoadState::Ready);
    assert!(!view.custom.supported);
    assert_eq!(view.custom.name, None);

    for (status, body) in [
        (404, "<html>proxy not found</html>"),
        (502, "<html>bad gateway</html>"),
    ] {
        let mut rig = Rig::new().signed_in().await;
        rig.backend.w4.answer("community_invites", json!([]));
        rig.backend
            .w4
            .fail_next("custom_link", unparsed_error(status, body));
        rig.core.community_invites(COMMUNITY.into());
        rig.settle().await;
        let view = rig.core.community_invites(COMMUNITY.into());
        assert_eq!(view.state, LoadState::Ready, "{status}");
        assert!(
            matches!(view.custom.state, LoadState::Failed { .. }),
            "{status}: {:?}",
            view.custom.state
        );
        assert!(
            view.custom.supported,
            "{status}: not hidden as an older server"
        );
    }
}

#[tokio::test]
async fn the_list_and_the_custom_link_load_independently() {
    // The list loads while the custom link fails.
    let mut rig = Rig::new().signed_in().await;
    rig.backend
        .w4
        .answer("community_invites", json!([invite_json("abc", COMMUNITY)]));
    rig.backend.w4.fail_next(
        "custom_link",
        unparsed_error(502, "<html>bad gateway</html>"),
    );
    rig.core.community_invites(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.community_invites(COMMUNITY.into());
    assert_eq!(view.state, LoadState::Ready);
    assert_eq!(view.invites.len(), 1);
    assert!(matches!(view.custom.state, LoadState::Failed { .. }));

    // The custom link loads while the list fails.
    let mut rig = Rig::new().signed_in().await;
    rig.backend
        .w4
        .answer("custom_link", custom_link_json(Some("our-name"), 14, true));
    rig.backend.w4.fail_next(
        "community_invites",
        unparsed_error(502, "<html>bad gateway</html>"),
    );
    rig.core.community_invites(COMMUNITY.into());
    rig.settle().await;
    let view = rig.core.community_invites(COMMUNITY.into());
    assert!(matches!(view.state, LoadState::Failed { .. }));
    assert!(view.invites.is_empty());
    assert_eq!(view.custom.state, LoadState::Ready);
    assert!(view.custom.supported);
    assert_eq!(view.custom.name.as_deref(), Some("our-name"));
    assert_eq!(
        view.custom.link.as_deref(),
        Some("http://server/#/join/our-name")
    );
    assert_eq!(view.custom.uses, 14);
    assert!(view.custom.allows_sign_up);
}

#[tokio::test]
async fn a_custom_link_reads_again_on_a_new_connection() {
    let mut rig = Rig::new().signed_in().await;
    rig.backend.w4.answer("community_invites", json!([]));
    rig.backend
        .w4
        .answer("custom_link", custom_link_json(Some("our-name"), 2, false));
    rig.core.community_invites(COMMUNITY.into());
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("community_invites"), 1);
    assert_eq!(rig.backend.w4.count("custom_link"), 1);
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.settle().await;
    assert_eq!(rig.backend.w4.count("community_invites"), 2);
    assert_eq!(rig.backend.w4.count("custom_link"), 2);
}

#[tokio::test]
async fn set_taken_and_remove_change_the_view_only_when_the_server_answers() {
    let mut rig = Rig::new().signed_in().await;
    rig.backend.w4.answer("community_invites", json!([]));
    rig.backend
        .w4
        .answer("custom_link", custom_link_json(None, 0, false));
    rig.core.community_invites(COMMUNITY.into());
    rig.settle().await;

    rig.backend.w4.answer(
        "set_custom_link",
        custom_link_json(Some("our-name"), 0, true),
    );
    rig.core
        .set_custom_link(COMMUNITY.into(), " Our-Name ".into())
        .await
        .unwrap();
    let call = rig
        .backend
        .w4
        .calls()
        .into_iter()
        .find(|call| call.starts_with("set_custom_link"))
        .expect("set call");
    let sent: Value = serde_json::from_str(call.splitn(3, ' ').nth(2).unwrap()).unwrap();
    assert_eq!(sent["name"], "our-name", "{call}");
    let view = rig.core.community_invites(COMMUNITY.into());
    assert_eq!(view.custom.name.as_deref(), Some("our-name"));
    assert_eq!(
        view.custom.link.as_deref(),
        Some("http://server/#/join/our-name")
    );
    assert!(view.custom.allows_sign_up);

    // A bad name is refused before any request and shown on the view.
    let before = rig.backend.w4.count("set_custom_link");
    let error = rig
        .core
        .set_custom_link(COMMUNITY.into(), "a--b".into())
        .await
        .unwrap_err();
    assert_eq!(
        error,
        CoreError::Failed {
            message: "Start and end with a letter or number, and use one hyphen at a time.".into()
        }
    );
    assert_eq!(rig.backend.w4.count("set_custom_link"), before);
    let view = rig.core.community_invites(COMMUNITY.into());
    assert_eq!(
        view.op.action.as_ref().map(|action| action.kind),
        Some(AdminActionKind::SetCustomLink)
    );
    assert_eq!(
        view.op.error.as_ref().map(|error| error.message.as_str()),
        Some("Start and end with a letter or number, and use one hyphen at a time.")
    );

    // A name the server refuses leaves the saved link alone.
    rig.backend.w4.fail_next(
        "set_custom_link",
        api_error(
            409,
            ErrorCode::CustomLinkTaken,
            "That name is taken. Try another.",
        ),
    );
    let refused = rig
        .core
        .set_custom_link(COMMUNITY.into(), "taken".into())
        .await
        .unwrap_err();
    assert!(
        matches!(&refused, CoreError::Refused { code, message } if code == "CUSTOM_LINK_TAKEN" && message == "That name is taken. Try another."),
        "{refused:?}"
    );
    let view = rig.core.community_invites(COMMUNITY.into());
    assert_eq!(view.custom.name.as_deref(), Some("our-name"));
    assert_eq!(
        view.op.error.as_ref().map(|error| error.message.as_str()),
        Some("That name is taken. Try another.")
    );

    rig.core.remove_custom_link(COMMUNITY.into()).await.unwrap();
    let view = rig.core.community_invites(COMMUNITY.into());
    assert_eq!(view.custom.name, None);
    assert_eq!(view.custom.link, None);
    assert_eq!(view.custom.uses, 0);
}

#[tokio::test]
async fn an_invite_answer_without_allows_sign_up_reads_as_true() {
    let rig = Rig::new();
    rig.core.probe_server("http://server".into()).await.ok();
    for (code, allows, expected) in [
        ("one", None, true),
        ("two", Some(false), false),
        ("three", Some(true), true),
    ] {
        let mut body = json!({
            "code": code, "uses": 0, "maxUses": null, "validUntil": null,
            "disabled": false, "createdBy": null,
        });
        if let Some(allows) = allows {
            body["allowsSignUp"] = json!(allows);
        }
        rig.backend.w3.answer("invite", body);
        rig.core.invite_preview(code.into());
        rig.core.run_until_idle().await;
        let view = rig.core.invite_preview(code.into());
        assert_eq!(
            view.invite.map(|invite| invite.allows_sign_up),
            Some(expected),
            "{allows:?}"
        );
    }
}

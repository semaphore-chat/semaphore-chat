//! Changing server: the order of the steps and what each answer does, with attempt numbers and no
//! clock. The steps' effects (`Core::test_server`, `sign_out`, `adopt_server`) are the root's.

use super::super::inbox::tests::app_rig;
use super::*;
use core::prelude::v1::test;
use semaphore_core::model::ErrorView;

fn info(url: &str) -> ServerInfo {
    ServerInfo {
        url: url.into(),
        name: Some("Ladle".into()),
        ..ServerInfo::default()
    }
}

fn answered(url: &str) -> Result<ProbeOutcome, CoreError> {
    Ok(ProbeOutcome::Ok { info: info(url) })
}

fn nothing_there() -> Result<ProbeOutcome, CoreError> {
    Ok(ProbeOutcome::Unreachable {
        message: "connection refused".into(),
    })
}

#[test]
fn a_failed_test_keeps_the_session_and_can_be_tried_again() {
    let mut switch = Switch::default();
    let attempt = switch.begin().expect("a first try");
    let shown = after_test(&mut switch, attempt, nothing_there());
    let Tested::Show(message) = shown else {
        panic!("a failure is shown, and nothing signs out: {shown:?}");
    };
    assert!(message.starts_with("Can't reach that server"), "{message}");
    assert!(
        !message.contains("refused"),
        "the transport's words stay out"
    );
    assert!(!switch.signing_out());
    // The person edits the address and tries again.
    assert!(switch.begin().is_some());
    // A server that is still to be set up is a failure too, with its own words.
    let setup = ServerInfo {
        needs_setup: true,
        ..info("https://new.example.org")
    };
    let mut switch = Switch::default();
    let attempt = switch.begin().unwrap();
    let Tested::Show(message) =
        after_test(&mut switch, attempt, Ok(ProbeOutcome::Ok { info: setup }))
    else {
        panic!("a server to set up stays where we are");
    };
    assert_eq!(message, SETUP_NEEDED_NOTICE);
    // And an error the core could not even make a request of.
    let mut switch = Switch::default();
    let attempt = switch.begin().unwrap();
    let error = Err(CoreError::Failed {
        message: "bad address".into(),
    });
    assert!(matches!(
        after_test(&mut switch, attempt, error),
        Tested::Show(_)
    ));
}

#[test]
fn cancel_then_a_late_success_changes_nothing() {
    let mut switch = Switch::default();
    let attempt = switch.begin().unwrap();
    assert!(switch.cancel(), "Cancel works while testing");
    assert_eq!(
        after_test(&mut switch, attempt, answered("https://new.example.org")),
        Tested::Dropped,
        "the answer finds another attempt: no sign-out"
    );
    assert!(!switch.signing_out());
    // Cancelled, then tried again: the first answer is still stale, the second is the wanted one.
    let first = switch.begin().unwrap();
    assert!(switch.cancel());
    let second = switch.begin().unwrap();
    assert_eq!(
        after_test(&mut switch, first, answered("https://one.example.org")),
        Tested::Dropped
    );
    assert!(matches!(
        after_test(&mut switch, second, answered("https://two.example.org")),
        Tested::SignOut(info) if info.url == "https://two.example.org"
    ));
    // A failure that arrives late is as dropped as a success.
    let mut switch = Switch::default();
    let attempt = switch.begin().unwrap();
    switch.cancel();
    assert_eq!(
        after_test(&mut switch, attempt, nothing_there()),
        Tested::Dropped
    );
}

#[test]
fn the_same_server_is_not_signed_out_of() {
    let current = Some("https://chat.example.com");
    for typed in [
        "https://chat.example.com",
        "chat.example.com",
        "https://Chat.Example.com/",
    ] {
        assert_eq!(plan(current, typed), Plan::SameServer, "{typed}");
    }
    for typed in [
        "https://chat.example.org",
        "http://chat.example.com",
        "https://chat.example.com:8443",
        "https://chat.example.com.evil.net",
    ] {
        assert_eq!(plan(current, typed), Plan::Test, "{typed}");
    }
    assert_eq!(plan(None, "https://chat.example.com"), Plan::Test);
}

#[test]
fn a_different_server_signs_out_first_and_adopts_only_after() {
    let mut switch = Switch::default();
    let attempt = switch.begin().unwrap();
    let Tested::SignOut(info) =
        after_test(&mut switch, attempt, answered("https://new.example.org"))
    else {
        panic!("a server that answered goes on to the sign-out");
    };
    assert_eq!(info.url, "https://new.example.org");
    // From here there is no way back, and no second change starts.
    assert!(switch.signing_out());
    assert!(!switch.cancel(), "the sign-out is under way");
    assert!(switch.signing_out(), "still under way");
    assert!(switch.begin().is_none());
    // Only the end of the sign-out says to adopt.
    assert_eq!(after_sign_out(&mut switch, &Ok(())), SignedOut::Adopt);
    assert!(!switch.signing_out());
    assert!(switch.begin().is_some(), "free for another change");
}

#[test]
fn a_sign_out_that_fails_adopts_nothing_and_says_so() {
    let mut switch = Switch::default();
    let attempt = switch.begin().unwrap();
    assert!(matches!(
        after_test(&mut switch, attempt, answered("https://new.example.org")),
        Tested::SignOut(_)
    ));
    let failed = Err(CoreError::Failed {
        message: "no backend".into(),
    });
    assert_eq!(
        after_sign_out(&mut switch, &failed),
        SignedOut::Show(SIGN_OUT_FAILED)
    );
    assert!(!switch.signing_out(), "the dialog can be used again");
}

#[test]
fn the_connect_steps_cancel_leaves_the_old_server_and_drops_a_late_answer() {
    let mut connect = Switch::default();
    let attempt = connect.begin().unwrap();
    // Cancel: the owner returns to the server in use, and the test's answer is stale.
    connect.cancel();
    assert!(!connect.end(attempt), "a late success adopts nothing");
    // The step opened again and answered in time.
    let attempt = connect.begin().unwrap();
    assert!(connect.end(attempt));
    assert!(!connect.end(attempt), "an answer counts once");
    // A press on Connect while testing starts no second test.
    let _ = connect.begin().unwrap();
    assert!(connect.begin().is_none());
}

#[test]
fn a_failure_is_ended_with_the_probe_outcomes_words() {
    let mut switch = Switch::default();
    let attempt = switch.begin().unwrap();
    let failed = Ok(ProbeOutcome::Failed {
        error: ErrorView {
            code: "SERVER".into(),
            message: "Maintenance".into(),
            retryable: true,
            retry_after_ms: None,
        },
    });
    let Tested::Show(message) = after_test(&mut switch, attempt, failed) else {
        panic!("shown");
    };
    assert!(message.contains("Maintenance"));
}

#[gpui_kit::test]
fn the_name_is_saved_after_sign_in_for_its_own_server_only(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    rig.root.update(cx, |root, _| {
        // Typed on the connect step, for a server not signed in to yet: nothing is saved.
        root.server_change.named = Some("  My server  ".into());
        assert_eq!(
            root.saved_server_label("https://chat.example.com"),
            "chat.example.com"
        );
        // Signed in: saved with the address, trimmed.
        root.remember_server_name("https://chat.example.com");
        assert_eq!(
            root.settings.get().name_for("https://chat.example.com"),
            Some("My server")
        );
        assert_eq!(
            root.saved_server_label("https://chat.example.com"),
            "My server"
        );
        assert_eq!(
            root.saved_server_label("https://other.example.org"),
            "other.example.org",
            "another address has its own label"
        );
        // A later sign-in with no new name keeps the one saved.
        root.remember_server_name("https://chat.example.com");
        assert_eq!(
            root.settings.get().name_for("https://chat.example.com"),
            Some("My server")
        );
        // A name that cleans to nothing is none.
        root.server_change.named = Some("   ".into());
        root.remember_server_name("https://other.example.org");
        assert_eq!(
            root.settings.get().name_for("https://other.example.org"),
            None
        );
    });
}

#[gpui_kit::test]
fn the_typed_name_waits_for_the_sign_out_to_finish(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    rig.root.update(cx, |root, cx| {
        let old = Some(("https://chat.example.com".to_owned(), "Old".to_owned()));
        let new = info("https://new.example.org");
        let failed = Err(CoreError::Failed {
            message: "no backend".into(),
        });
        root.server = Some((new.url.clone(), "New".into()));
        let before = (old.clone(), None);
        root.change_server_signed_out(new.clone(), Some("New".into()), before, failed, cx);
        assert_eq!(root.server, old, "still on the old server");
        assert_eq!(root.server_change.named, None, "and nothing to save for it");

        root.change_server_signed_out(new, Some("New".into()), (old, None), Ok(()), cx);
        assert_eq!(root.server_change.named.as_deref(), Some("New"));
    });
}

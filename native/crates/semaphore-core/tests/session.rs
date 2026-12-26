//! U13's additions: list load states, a refused session ending as `AuthLost` does, why a session
//! ended, and typing.

mod common;

use common::*;
use semaphore_core::backend::{BackendError, SessionStorage};
use semaphore_core::model::{
    LoadState, ProbeOutcome, RegistrationMode, RestoreOutcome, ServerInfo, SessionState,
    SignOutReason, ViewKey,
};
use semaphore_core::{ConnectionState, CoreEvent, NetworkState};
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

fn error(status: u16, code: &str) -> BackendError {
    BackendError {
        status,
        code: ErrorCode::Unknown(code.into()),
        message: format!("{status} {code}"),
        retryable: status >= 500,
        retry_after_ms: None,
    }
}

fn community_requests(rig: &Rig) -> u64 {
    rig.backend.community_requests.load(Ordering::SeqCst)
}

#[tokio::test]
async fn a_list_is_loading_then_ready() {
    let rig = Rig::new().signed_in().await;
    // Sign-in already asked for communities, so they are on their way or here.
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.load_state(ViewKey::Communities), LoadState::Ready);
    // Communities bring their channels with them.
    let channels = |id: &str| ViewKey::Channels {
        community_id: id.into(),
    };
    assert_eq!(rig.core.load_state(channels("comm")), LoadState::Ready);
    // Nothing has asked for this one yet.
    assert_eq!(rig.core.load_state(channels("other")), LoadState::Loading);
    rig.core.channels("other".into());
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.load_state(channels("other")), LoadState::Ready);
    // Anything without a list of its own reads as ready.
    assert_eq!(rig.core.load_state(ViewKey::Voice), LoadState::Ready);
}

#[tokio::test]
async fn a_failed_list_says_so_and_waits_for_a_retry() {
    let rig = Rig::new();
    *rig.backend.communities_error.lock().unwrap() = Some(error(500, "INTERNAL"));
    let rig = rig.signed_in().await;
    rig.core.run_until_idle().await;
    let LoadState::Failed { error } = rig.core.load_state(ViewKey::Communities) else {
        panic!("expected a failure");
    };
    // A 500's words say nothing: the view keeps the code alone.
    assert_eq!(
        (error.code.as_str(), error.message.as_str()),
        ("INTERNAL", ""),
        "{error:?}"
    );
    let before = community_requests(&rig);
    // A UI reading every frame must not turn one failure into a request per frame.
    for _ in 0..5 {
        rig.core.communities();
        rig.core.run_until_idle().await;
    }
    assert_eq!(community_requests(&rig), before);
    // Still signed in: a 500 says nothing about the session.
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));

    *rig.backend.communities_error.lock().unwrap() = None;
    rig.events.take();
    rig.core.retry_failed();
    rig.core.run_until_idle().await;
    assert_eq!(community_requests(&rig), before + 1);
    assert_eq!(rig.core.load_state(ViewKey::Communities), LoadState::Ready);
    assert!(rig.events.take().iter().any(|event| matches!(
        event,
        semaphore_core::CoreEvent::ViewChanged {
            view: ViewKey::Communities
        }
    )));
}

#[tokio::test]
async fn a_new_connection_retries_what_failed() {
    let rig = Rig::new();
    *rig.backend.communities_error.lock().unwrap() = Some(error(0, "UNKNOWN"));
    let rig = rig.signed_in().await;
    rig.core.run_until_idle().await;
    assert!(matches!(
        rig.core.load_state(ViewKey::Communities),
        LoadState::Failed { .. }
    ));
    *rig.backend.communities_error.lock().unwrap() = None;
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.load_state(ViewKey::Communities), LoadState::Ready);
}

#[tokio::test]
async fn a_401_after_the_backend_refreshed_ends_the_session_as_auth_lost_does() {
    let rig = Rig::new();
    *rig.backend.communities_error.lock().unwrap() = Some(error(401, "UNAUTHENTICATED"));
    let rig = rig.signed_in().await;
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Expired));
    assert!(
        rig.realtime.calls().contains(&"disconnect".to_owned()),
        "{:?}",
        rig.realtime.calls()
    );
    // Nothing of the session is left to show.
    assert!(rig.core.communities().is_empty());
}

#[tokio::test]
async fn a_403_is_not_a_lost_session() {
    let rig = Rig::new();
    *rig.backend.communities_error.lock().unwrap() = Some(error(403, "FORBIDDEN"));
    let rig = rig.signed_in().await;
    rig.core.run_until_idle().await;
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert_eq!(rig.core.last_sign_out(), None);
}

#[tokio::test]
async fn auth_lost_and_sign_out_say_why_and_a_sign_in_forgets_it() {
    let rig = Rig::new().signed_in().await;
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::AuthLost { reason: None });
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Expired));

    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    assert_eq!(rig.core.last_sign_out(), None);
    rig.core.sign_out().await.unwrap();
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::SignedOut));
}

#[tokio::test]
async fn typing_goes_over_the_socket_for_channels_only() {
    let rig = Rig::new().signed_in().await;
    rig.core.send_typing(channel(), true).await.unwrap();
    rig.core.send_typing(channel(), false).await.unwrap();
    rig.core
        .send_typing(
            semaphore_core::model::Conversation::Thread {
                parent_message_id: "m".into(),
            },
            true,
        )
        .await
        .unwrap();
    let emitted = rig.realtime.emitted.lock().unwrap().clone();
    let names: Vec<&str> = emitted.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["typingStart", "typingStop"]);
    assert_eq!(emitted[0].1["channelId"], CHANNEL);
}

#[tokio::test]
async fn restore_without_a_stored_session_asks_for_a_sign_in() {
    let rig = Rig::new();
    let outcome = rig
        .core
        .restore_session("http://server/".into())
        .await
        .unwrap();
    assert_eq!(outcome, RestoreOutcome::NoSession);
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert_eq!(rig.backend.refreshes.load(Ordering::SeqCst), 0);
    // The URL is normalised as sign-in's is.
    assert_eq!(
        rig.backend.server_url.lock().unwrap().as_deref(),
        Some("http://server")
    );
}

#[tokio::test]
async fn restore_signs_in_with_the_stored_session_and_connects() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    let outcome = rig
        .core
        .restore_session("http://server".into())
        .await
        .unwrap();
    assert_eq!(outcome, RestoreOutcome::SignedIn);
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert_eq!(rig.backend.refreshes.load(Ordering::SeqCst), 1);
    assert!(rig.realtime.calls().contains(&"connect".to_owned()));
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.load_state(ViewKey::Communities), LoadState::Ready);
}

#[tokio::test]
async fn a_restore_that_finishes_while_suspended_connects_on_resume_not_before() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    rig.core.suspend();
    let outcome = rig
        .core
        .restore_session("http://server".into())
        .await
        .unwrap();
    assert_eq!(outcome, RestoreOutcome::SignedIn);
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert!(
        !rig.realtime.calls().contains(&"connect".to_owned()),
        "no socket while suspended: {:?}",
        rig.realtime.calls()
    );
    assert_eq!(rig.core.connection(), ConnectionState::Suspended);

    assert!(rig.core.resume().reconnect_socket);
    let calls = rig.realtime.calls();
    assert_eq!(
        calls.last().map(String::as_str),
        Some("connect"),
        "{calls:?}"
    );
    // Once: the next resume resumes the socket that now exists.
    rig.core.suspend();
    rig.core.resume();
    assert_eq!(
        rig.realtime.calls().last().map(String::as_str),
        Some("resume(false)")
    );
}

#[tokio::test]
async fn a_sign_in_while_suspended_and_offline_connects_when_the_network_returns() {
    let rig = Rig::new();
    rig.core.suspend();
    rig.core.network_changed(NetworkState::Unavailable);
    *rig.backend.stored_session.lock().unwrap() = true;
    rig.core
        .restore_session("http://server".into())
        .await
        .unwrap();
    // Resumed offline: nothing to connect yet.
    assert!(!rig.core.resume().reconnect_socket);
    assert!(!rig.realtime.calls().contains(&"connect".to_owned()));
    assert!(
        rig.core
            .network_changed(NetworkState::Available)
            .reconnect_socket
    );
    assert_eq!(
        rig.realtime.calls().last().map(String::as_str),
        Some("connect")
    );
}

#[tokio::test]
async fn a_sign_out_while_suspended_forgets_the_pending_connect() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    rig.core.suspend();
    rig.core
        .restore_session("http://server".into())
        .await
        .unwrap();
    rig.core.sign_out().await.unwrap();
    rig.core.resume();
    assert!(
        !rig.realtime.calls().contains(&"connect".to_owned()),
        "{:?}",
        rig.realtime.calls()
    );
}

#[tokio::test]
async fn a_refused_stored_session_signs_out_with_the_reason() {
    for status in [401, 403] {
        let rig = Rig::new();
        *rig.backend.stored_session.lock().unwrap() = true;
        *rig.backend.refresh_error.lock().unwrap() = Some(error(status, "UNAUTHENTICATED"));
        let outcome = rig
            .core
            .restore_session("http://server".into())
            .await
            .unwrap();
        assert_eq!(outcome, RestoreOutcome::Refused, "{status}");
        assert_eq!(rig.core.session(), SessionState::SignedOut);
        assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Expired));
        assert!(!rig.realtime.calls().contains(&"connect".to_owned()));
    }
}

#[tokio::test]
async fn an_unreachable_server_keeps_the_session_for_a_retry() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    *rig.backend.refresh_error.lock().unwrap() = Some(error(0, "UNKNOWN"));
    let outcome = rig
        .core
        .restore_session("http://server".into())
        .await
        .unwrap();
    let RestoreOutcome::Unreachable { error } = outcome else {
        panic!("expected unreachable, got {outcome:?}");
    };
    assert_eq!(error.code, "UNKNOWN");
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    // Not a refusal: the sign-in screen has nothing to explain.
    assert_eq!(rig.core.last_sign_out(), None);

    *rig.backend.refresh_error.lock().unwrap() = Some(error_503());
    assert!(matches!(
        rig.core
            .restore_session("http://server".into())
            .await
            .unwrap(),
        RestoreOutcome::Unreachable { .. }
    ));
    *rig.backend.refresh_error.lock().unwrap() = None;
    assert_eq!(
        rig.core
            .restore_session("http://server".into())
            .await
            .unwrap(),
        RestoreOutcome::SignedIn
    );
}

fn error_503() -> BackendError {
    error(503, "SERVICE_UNAVAILABLE")
}

/// What a probe reads: every field the app cares about.
fn public_settings(name: &str, registration: &str) -> Value {
    json!({
        "name": name,
        "maxFileSizeBytes": 1024,
        "appBrowserLogin": false, "attachmentTypeCaps": { "imageBytes": 1000, "videoBytes": 1000, "audioBytes": 1000, "documentBytes": 1000 }, "maxMessageLength": 4000, "passwordResetEnabled": false,
        "registrationMode": registration,
        "desktopBrowserLogin": true,
        "gifSearchEnabled": false,
    })
}

fn session_views(events: &[CoreEvent]) -> usize {
    events
        .iter()
        .filter(|event| {
            matches!(
                event,
                CoreEvent::ViewChanged {
                    view: ViewKey::Session
                }
            )
        })
        .count()
}

#[tokio::test]
async fn a_restored_session_probes_the_server_for_its_settings() {
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", public_settings("Couch Co-op", "OPEN"));
    *rig.backend.stored_session.lock().unwrap() = true;
    rig.events.take();
    // Held, so what the restore announced before the server answered can be told apart.
    let release = rig.backend.w3.hold("public_settings");
    let restore = rig.core.restore_session("http://server".into());
    let (outcome, before) = tokio::join!(restore, async {
        for _ in 0..1000 {
            if rig.backend.w3.count("public_settings") > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        let before = rig.events.take();
        // The session is not used until the server has been asked how old it is.
        assert_eq!(rig.backend.refreshes.load(Ordering::SeqCst), 0);
        release.send(()).unwrap();
        before
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::SignedIn);
    assert_eq!(
        session_views(&rig.events.take()),
        2,
        "the probe's answer announced the session once, and then the sign-in did"
    );
    // The whole session has the server's settings, not an empty record: capabilities, version and
    // the register screen read them.
    let info = rig
        .core
        .server_info()
        .expect("the restored server was probed");
    assert_eq!(info.url, "http://server");
    assert_eq!(info.name.as_deref(), Some("Couch Co-op"));
    assert_eq!(
        rig.core.register_requirements().mode,
        RegistrationMode::Open
    );
    assert!(rig.core.register_requirements().can_register);
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    // The restore announced that it was signing in before the probe was asked.
    assert!(!before.is_empty());
}

#[tokio::test]
async fn a_closed_restored_server_closes_registration() {
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", public_settings("Closed Shop", "CLOSED"));
    *rig.backend.stored_session.lock().unwrap() = true;
    rig.core
        .restore_session("http://server".into())
        .await
        .unwrap();
    assert_eq!(
        rig.core.register_requirements().mode,
        RegistrationMode::Closed
    );
    assert!(!rig.core.register_requirements().can_register);
}

#[tokio::test]
async fn a_probe_that_fails_leaves_the_restored_session_signed_in() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    rig.backend
        .w3
        .fail_next("public_settings", error(500, "INTERNAL"));
    let outcome = rig
        .core
        .restore_session("http://server".into())
        .await
        .unwrap();
    assert_eq!(outcome, RestoreOutcome::SignedIn);
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert_eq!(rig.core.server_info(), None);
    assert!(rig.realtime.calls().contains(&"connect".to_owned()));
}

#[tokio::test]
async fn a_restore_probe_answering_after_sign_out_writes_nothing() {
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", public_settings("Couch Co-op", "OPEN"));
    *rig.backend.stored_session.lock().unwrap() = true;
    let release = rig.backend.w3.hold("public_settings");
    rig.events.take();
    let restore = rig.core.restore_session("http://server".into());
    let (outcome, ()) = tokio::join!(restore, async {
        for _ in 0..1000 {
            if rig.backend.w3.count("public_settings") > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        rig.core.sign_out().await.unwrap();
        // Whatever the sign-out itself announced is not this probe's.
        rig.events.take();
        release.send(()).unwrap();
    });
    assert_eq!(
        outcome.unwrap(),
        RestoreOutcome::NoSession,
        "a restore signed out of while it asked goes no further"
    );
    assert_eq!(rig.backend.refreshes.load(Ordering::SeqCst), 0);
    assert_eq!(rig.core.server_info(), None);
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert_eq!(session_views(&rig.events.take()), 0);
}

#[tokio::test]
async fn a_restore_that_gets_no_answer_about_the_server_stops_there() {
    for code in ["CLIENT_UNREACHABLE", "CLIENT_TLS"] {
        let rig = Rig::new();
        *rig.backend.stored_session.lock().unwrap() = true;
        rig.backend.w3.fail_next("public_settings", error(0, code));
        let outcome = rig
            .core
            .restore_session("http://server".into())
            .await
            .unwrap();
        let RestoreOutcome::Unreachable { error } = outcome else {
            panic!("{code}: {outcome:?}");
        };
        assert_eq!(error.code, code);
        assert_eq!(rig.backend.refreshes.load(Ordering::SeqCst), 0, "{code}");
        assert_eq!(rig.core.session(), SessionState::SignedOut);
    }
}

#[tokio::test]
async fn a_restore_does_not_wait_for_the_setup_status() {
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", public_settings("Couch Co-op", "OPEN"));
    *rig.backend.stored_session.lock().unwrap() = true;
    let _held = rig.backend.w3.hold("onboarding_status");
    let restore = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        rig.core.restore_session("http://server".into()),
    );
    assert_eq!(
        restore.await.expect("not held up").unwrap(),
        RestoreOutcome::SignedIn
    );
}

#[tokio::test]
async fn a_restore_cancelled_while_the_server_answers_too_old_says_nothing_of_it() {
    let rig = Rig::new();
    let mut settings = public_settings("Couch Co-op", "OPEN");
    settings["apiLevel"] = json!(0);
    rig.backend.w3.answer("public_settings", settings);
    *rig.backend.stored_session.lock().unwrap() = true;
    let release = rig.backend.w3.hold("public_settings");
    let restore = rig.core.restore_session("http://server".into());
    let (outcome, ()) = tokio::join!(restore, async {
        until_started(&rig, "public_settings").await;
        rig.core.cancel_restore();
        release.send(()).unwrap();
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::NoSession);
    assert_eq!(rig.backend.refreshes.load(Ordering::SeqCst), 0);
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert_eq!(rig.core.last_sign_out(), None);
    assert!(*rig.backend.stored_session.lock().unwrap());
}

// ---- why a session ended, and which attempt owns the session ----

fn connect_calls(rig: &Rig) -> usize {
    rig.realtime
        .calls()
        .iter()
        .filter(|call| *call == "connect")
        .count()
}

async fn until_started(rig: &Rig, op: &str) {
    for _ in 0..10_000 {
        if rig.backend.w3.count(op) > 0 {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("{op} never started");
}

fn terminated(reason: &str) -> semaphore_core::realtime::RealtimeEvent {
    event("sessionTerminated", json!({ "reason": reason }))
}

/// Makes the next communities read fail with a 401, as a REST call refused after the refresh.
async fn rest_401(rig: &Rig) {
    *rig.backend.communities_error.lock().unwrap() = Some(error(401, "UNAUTHENTICATED"));
    rig.core.invalidate(&semaphore_core::cache::keys::op(
        semaphore_core::cache::keys::COMMUNITIES,
    ));
    rig.core.communities();
    rig.core.run_until_idle().await;
}

#[tokio::test]
async fn a_rest_401_after_session_terminated_keeps_the_reason() {
    for (wire, expected) in [
        ("PASSWORD_CHANGED", SignOutReason::PasswordChanged),
        ("ACCOUNT_BANNED", SignOutReason::Banned),
        ("ACCOUNT_DELETED", SignOutReason::Deleted),
        ("LOGGED_OUT", SignOutReason::SignedOutElsewhere),
        ("SESSION_REVOKED", SignOutReason::SignedOutElsewhere),
        ("TOKEN_EXPIRED", SignOutReason::Expired),
        ("SOMETHING_NEW", SignOutReason::Expired),
    ] {
        let rig = Rig::new().signed_in().await;
        rig.core.ingest(terminated(wire));
        // The event ends nothing by itself.
        assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
        assert_eq!(rig.core.last_sign_out(), None);
        rest_401(&rig).await;
        assert_eq!(rig.core.session(), SessionState::SignedOut, "{wire}");
        assert_eq!(rig.core.last_sign_out(), Some(expected), "{wire}");
    }
}

#[tokio::test]
async fn an_expired_token_does_not_hide_why_the_refresh_was_refused() {
    let rig = Rig::new().signed_in().await;
    rig.core.ingest(terminated("TOKEN_EXPIRED"));
    *rig.backend.communities_error.lock().unwrap() = Some(error(401, "ACCOUNT_BANNED"));
    rig.core.invalidate(&semaphore_core::cache::keys::op(
        semaphore_core::cache::keys::COMMUNITIES,
    ));
    rig.core.communities();
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Banned));
}

#[tokio::test]
async fn auth_lost_says_the_terminated_reason_unless_it_brings_its_own() {
    let rig = Rig::new().signed_in().await;
    rig.core.ingest(terminated("ACCOUNT_BANNED"));
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::AuthLost { reason: None });
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Banned));

    let rig = Rig::new().signed_in().await;
    rig.core.ingest(terminated("ACCOUNT_BANNED"));
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::AuthLost {
            reason: Some("PASSWORD_CHANGED".into()),
        });
    assert_eq!(
        rig.core.last_sign_out(),
        Some(SignOutReason::PasswordChanged)
    );

    // An unknown reason only falls back.
    let rig = Rig::new().signed_in().await;
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::AuthLost {
            reason: Some("mystery <b>text</b>".into()),
        });
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Expired));
}

#[tokio::test]
async fn a_reason_the_session_survived_is_forgotten() {
    // The socket reconnects: the session lives on, and so the reason is no longer true.
    let rig = Rig::new().signed_in().await;
    rig.core.ingest(terminated("ACCOUNT_BANNED"));
    rig.core.ingest(dropped());
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    rest_401(&rig).await;
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Expired));

    // A later sign-out of the user's own is a plain one.
    let rig = Rig::new().signed_in().await;
    rig.core.ingest(terminated("PASSWORD_CHANGED"));
    rig.core.sign_out().await.unwrap();
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::SignedOut));
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rest_401(&rig).await;
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Expired));

    // A reason that arrives with no session is not kept for the next one.
    let rig = Rig::new();
    rig.core.ingest(terminated("ACCOUNT_BANNED"));
    let rig = rig.signed_in().await;
    rest_401(&rig).await;
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Expired));
}

#[tokio::test]
async fn two_terminations_in_a_row_say_the_last_one() {
    let rig = Rig::new().signed_in().await;
    rig.core.ingest(terminated("ACCOUNT_BANNED"));
    rig.core.ingest(terminated("PASSWORD_CHANGED"));
    rest_401(&rig).await;
    assert_eq!(
        rig.core.last_sign_out(),
        Some(SignOutReason::PasswordChanged)
    );
    // And that one is spent: the next session ends plainly.
    let rig = Rig::new().signed_in().await;
    rig.core.ingest(terminated("ACCOUNT_BANNED"));
    rig.core.ingest(terminated("TOKEN_EXPIRED"));
    rest_401(&rig).await;
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Expired));
}

#[tokio::test]
async fn a_banned_restore_says_banned() {
    for (code, expected) in [
        ("ACCOUNT_BANNED", SignOutReason::Banned),
        ("ACCOUNT_DELETED", SignOutReason::Deleted),
        ("SOMETHING_NEW", SignOutReason::Expired),
    ] {
        let rig = Rig::new();
        *rig.backend.stored_session.lock().unwrap() = true;
        *rig.backend.refresh_error.lock().unwrap() = Some(error(401, code));
        let outcome = rig
            .core
            .restore_session("http://server".into())
            .await
            .unwrap();
        assert_eq!(outcome, RestoreOutcome::Refused, "{code}");
        assert_eq!(rig.core.session(), SessionState::SignedOut);
        assert_eq!(rig.core.last_sign_out(), Some(expected), "{code}");
    }
}

#[tokio::test]
async fn an_old_server_says_expired() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    *rig.backend.refresh_error.lock().unwrap() = Some(error(401, "UNAUTHENTICATED"));
    rig.core
        .restore_session("http://server".into())
        .await
        .unwrap();
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Expired));
}

#[tokio::test]
async fn a_late_failed_restore_does_not_end_a_new_session() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    *rig.backend.refresh_error.lock().unwrap() = Some(error(401, "ACCOUNT_BANNED"));
    let release = rig.backend.w3.hold("refresh");
    let restore = rig.core.restore_session("http://server".into());
    let (outcome, ()) = tokio::join!(restore, async {
        until_started(&rig, "refresh").await;
        rig.core
            .sign_in("http://server".into(), "me".into(), "pw".into())
            .await
            .unwrap();
        rig.events.take();
        release.send(()).unwrap();
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::NoSession);
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert_eq!(rig.core.last_sign_out(), None);
    assert_eq!(session_views(&rig.events.take()), 0);
    assert_eq!(connect_calls(&rig), 1);
}

#[tokio::test]
async fn a_late_successful_restore_does_not_replace_a_new_session() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    let release = rig.backend.w3.hold("refresh");
    let restore = rig.core.restore_session("http://server".into());
    let (outcome, ()) = tokio::join!(restore, async {
        until_started(&rig, "refresh").await;
        rig.core
            .sign_in("http://server".into(), "me".into(), "pw".into())
            .await
            .unwrap();
        rig.events.take();
        release.send(()).unwrap();
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::NoSession);
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert_eq!(session_views(&rig.events.take()), 0);
    assert_eq!(connect_calls(&rig), 1, "one session, one connect");
}

#[tokio::test]
async fn a_late_failed_sign_in_does_not_end_a_restored_session() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    let release = rig.backend.w3.hold("login");
    let sign_in = rig
        .core
        .sign_in("http://server".into(), "me".into(), "pw".into());
    let (result, ()) = tokio::join!(sign_in, async {
        until_started(&rig, "login").await;
        let outcome = rig
            .core
            .restore_session("http://server".into())
            .await
            .unwrap();
        assert_eq!(outcome, RestoreOutcome::SignedIn);
        rig.events.take();
        *rig.backend.login_fails.lock().unwrap() = true;
        release.send(()).unwrap();
    });
    result.unwrap();
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert_eq!(session_views(&rig.events.take()), 0);
}

#[tokio::test]
async fn a_late_successful_sign_in_does_not_replace_a_restored_session() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    let release = rig.backend.w3.hold("login");
    let sign_in = rig
        .core
        .sign_in("http://server".into(), "me".into(), "pw".into());
    let (result, ()) = tokio::join!(sign_in, async {
        until_started(&rig, "login").await;
        rig.core
            .restore_session("http://server".into())
            .await
            .unwrap();
        rig.events.take();
        release.send(()).unwrap();
    });
    result.unwrap();
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert_eq!(session_views(&rig.events.take()), 0);
    assert_eq!(connect_calls(&rig), 1);
}

#[tokio::test]
async fn a_sign_out_during_a_restore_wins() {
    let rig = Rig::new().signed_in().await;
    rig.core.sign_out().await.unwrap();
    *rig.backend.stored_session.lock().unwrap() = true;
    let release = rig.backend.w3.hold("refresh");
    let restore = rig.core.restore_session("http://server".into());
    let connects = connect_calls(&rig);
    let (outcome, ()) = tokio::join!(restore, async {
        until_started(&rig, "refresh").await;
        rig.core.sign_out().await.unwrap();
        rig.events.take();
        release.send(()).unwrap();
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::NoSession);
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::SignedOut));
    assert_eq!(connect_calls(&rig), connects);
    assert_eq!(session_views(&rig.events.take()), 0);
}

#[tokio::test]
async fn cancel_restore_keeps_the_stored_session() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    let release = rig.backend.w3.hold("refresh");
    let restore = rig.core.restore_session("http://server".into());
    let (outcome, ()) = tokio::join!(restore, async {
        until_started(&rig, "refresh").await;
        assert_eq!(rig.core.session(), SessionState::SigningIn);
        rig.core.cancel_restore();
        assert_eq!(rig.core.session(), SessionState::SignedOut);
        assert_eq!(rig.core.last_sign_out(), None);
        release.send(()).unwrap();
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::NoSession);
    // Not signed in by the late success, and nothing was forgotten or logged out.
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert_eq!(connect_calls(&rig), 0);
    assert_eq!(rig.backend.logged_out.load(Ordering::SeqCst), 0);
    assert!(*rig.backend.stored_session.lock().unwrap());
    // A later restore still finds it.
    assert_eq!(
        rig.core
            .restore_session("http://server".into())
            .await
            .unwrap(),
        RestoreOutcome::SignedIn
    );
}

#[tokio::test]
async fn cancel_restore_leaves_a_signed_in_session_alone() {
    let rig = Rig::new().signed_in().await;
    rig.core.cancel_restore();
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
}

#[tokio::test]
async fn a_restore_that_replaces_another_and_finds_nothing_does_not_leave_it_signing_in() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    let release = rig.backend.w3.hold("refresh");
    let first = rig.core.restore_session("http://server".into());
    let (outcome, ()) = tokio::join!(first, async {
        until_started(&rig, "refresh").await;
        assert_eq!(rig.core.session(), SessionState::SigningIn);
        // Another server, with no session stored for it.
        *rig.backend.stored_session.lock().unwrap() = false;
        assert_eq!(
            rig.core
                .restore_session("http://other".into())
                .await
                .unwrap(),
            RestoreOutcome::NoSession
        );
        assert_eq!(rig.core.session(), SessionState::SignedOut);
        release.send(()).unwrap();
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::NoSession);
    assert_eq!(rig.core.session(), SessionState::SignedOut);
}

// ---- testing another server, and whether the session is stored ----

const OTHER: &str = "http://other";

fn other_answers(rig: &Rig) {
    rig.backend
        .w3
        .answer("probe_other", public_settings("Other Place", "CLOSED"));
}

fn other_info() -> ServerInfo {
    ServerInfo {
        url: OTHER.into(),
        name: Some("Other Place".into()),
        registration: RegistrationMode::Closed,
        ..ServerInfo::default()
    }
}

/// Everything a test of another server must leave alone, in one comparable value.
fn core_state(
    rig: &Rig,
) -> (
    SessionState,
    Option<ServerInfo>,
    Option<SignOutReason>,
    Option<String>,
) {
    (
        rig.core.session(),
        rig.core.server_info(),
        rig.core.last_sign_out(),
        rig.backend.server_url.lock().unwrap().clone(),
    )
}

#[tokio::test]
async fn test_server_changes_no_state() {
    for signed_in in [false, true] {
        let mut rig = Rig::new();
        if signed_in {
            rig = rig.signed_in().await;
        }
        other_answers(&rig);
        rig.events.take();
        let before = core_state(&rig);

        let outcome = rig.core.test_server(OTHER.into()).await.unwrap();
        let ProbeOutcome::Ok { info } = outcome else {
            panic!("expected the server to answer: {outcome:?}");
        };
        assert_eq!(info.url, OTHER);
        assert_eq!(info.name.as_deref(), Some("Other Place"));
        assert_eq!(info.registration, RegistrationMode::Closed);

        assert_eq!(core_state(&rig), before, "signed in: {signed_in}");
        assert!(
            rig.events.take().is_empty(),
            "nothing is announced (signed in: {signed_in})"
        );
        assert_eq!(rig.backend.w3.count("public_settings"), 0);
        assert_eq!(rig.backend.logged_out.load(Ordering::SeqCst), 0);
        assert_eq!(rig.backend.w3.count("probe_other"), 1);
    }
}

#[tokio::test]
async fn test_server_says_what_a_failed_test_means() {
    let rig = Rig::new().signed_in().await;
    let before = core_state(&rig);
    let failures = [
        (error(0, "CLIENT_UNREACHABLE"), "unreachable"),
        (error(0, "CLIENT_TLS"), "tls"),
        (error(404, "NOT_FOUND"), "not semaphore"),
        (error(500, "INTERNAL"), "failed"),
    ];
    for (failure, what) in failures {
        rig.backend.w3.fail_next("probe_other", failure);
        let outcome = rig.core.test_server(OTHER.into()).await.unwrap();
        let ok = matches!(
            (&outcome, what),
            (ProbeOutcome::Unreachable { .. }, "unreachable")
                | (ProbeOutcome::TlsRefused { .. }, "tls")
                | (ProbeOutcome::NotSemaphore, "not semaphore")
                | (ProbeOutcome::Failed { .. }, "failed")
        );
        assert!(ok, "{what}: {outcome:?}");
    }
    assert_eq!(core_state(&rig), before);
    // An address that isn't one is refused before anything is sent.
    assert!(
        rig.core
            .test_server("not a url at all".into())
            .await
            .is_err()
    );
    assert_eq!(rig.backend.w3.count("probe_other"), 4);
}

#[tokio::test]
async fn adopt_server_does_nothing_while_signed_in() {
    let rig = Rig::new().signed_in().await;
    let before = core_state(&rig);
    rig.events.take();
    rig.core.adopt_server(other_info());
    assert_eq!(core_state(&rig), before);
    assert!(rig.events.take().is_empty());
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
}

#[tokio::test]
async fn adopt_server_moves_a_signed_out_core_without_a_request() {
    let rig = Rig::new();
    other_answers(&rig);
    let ProbeOutcome::Ok { info } = rig.core.test_server(OTHER.into()).await.unwrap() else {
        panic!("the server answers");
    };
    rig.events.take();
    rig.core.adopt_server(info.clone());

    assert_eq!(rig.core.server_info(), Some(info));
    assert_eq!(
        rig.backend.server_url.lock().unwrap().as_deref(),
        Some(OTHER)
    );
    assert_eq!(session_views(&rig.events.take()), 1);
    // The one request was the test; adopting asked nothing.
    assert_eq!(rig.backend.w3.count("probe_other"), 1);
    assert_eq!(rig.backend.w3.count("public_settings"), 0);
    // And signing in goes to the adopted server.
    assert_eq!(
        rig.core.register_requirements().mode,
        RegistrationMode::Closed
    );
}

#[tokio::test]
async fn adopting_a_server_during_a_restore_drops_the_old_servers_session() {
    let rig = Rig::new();
    other_answers(&rig);
    *rig.backend.stored_session.lock().unwrap() = true;
    let ProbeOutcome::Ok { info } = rig.core.test_server(OTHER.into()).await.unwrap() else {
        panic!("the server answers");
    };
    let release = rig.backend.w3.hold("refresh");
    let restore = rig.core.restore_session("http://server".into());
    let (outcome, ()) = tokio::join!(restore, async {
        until_started(&rig, "refresh").await;
        rig.core.adopt_server(info.clone());
        assert_eq!(rig.core.session(), SessionState::SignedOut);
        release.send(()).unwrap();
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::NoSession);
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert_eq!(rig.core.server_info(), Some(info));
    assert_eq!(connect_calls(&rig), 0);
}

#[tokio::test]
async fn a_test_server_answer_after_a_sign_in_changes_nothing() {
    let rig = Rig::new();
    other_answers(&rig);
    let release = rig.backend.w3.hold("probe_other");
    let test = rig.core.test_server(OTHER.into());
    let (outcome, ()) = tokio::join!(test, async {
        until_started(&rig, "probe_other").await;
        rig.core
            .sign_in("http://server".into(), "me".into(), "pw".into())
            .await
            .unwrap();
        rig.core.run_until_idle().await;
        rig.events.take();
        release.send(()).unwrap();
    });
    // Late, and still an answer for the caller to look at.
    assert!(matches!(outcome.unwrap(), ProbeOutcome::Ok { .. }));
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert_eq!(
        rig.backend.server_url.lock().unwrap().as_deref(),
        Some("http://server")
    );
    assert_eq!(rig.core.server_info(), None);
    assert!(rig.events.take().is_empty());
    // Adopting that late answer would be refused too.
    rig.core.adopt_server(other_info());
    assert_eq!(
        rig.backend.server_url.lock().unwrap().as_deref(),
        Some("http://server")
    );
}

#[tokio::test]
async fn session_storage_is_what_the_backend_says() {
    let rig = Rig::new();
    assert_eq!(rig.core.session_storage(), SessionStorage::Unknown);
    *rig.backend.storage.lock().unwrap() = SessionStorage::Unavailable;
    assert_eq!(rig.core.session_storage(), SessionStorage::Unavailable);
    let reread = rig.core.reread_session("https://chat.example".into()).await;
    assert_eq!(reread.unwrap(), SessionStorage::Unavailable);
    *rig.backend.storage.lock().unwrap() = SessionStorage::Stored;
    assert_eq!(rig.core.session_storage(), SessionStorage::Stored);
}

#[tokio::test]
async fn abandon_is_called_only_for_a_running_new_sign_in() {
    // Cancelling a password sign-in abandons it once.
    let rig = Rig::new();
    let release = rig.backend.w3.hold("login");
    let sign_in = rig
        .core
        .sign_in("http://server".into(), "me".into(), "pw".into());
    let (result, ()) = tokio::join!(sign_in, async {
        until_started(&rig, "login").await;
        assert_eq!(rig.core.session(), SessionState::SigningIn);
        rig.core.cancel_restore();
        assert_eq!(rig.backend.abandoned.load(Ordering::SeqCst), 1);
        release.send(()).unwrap();
    });
    result.unwrap();

    // Cancelling a restore never abandons it: its rotated token must be kept.
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    let release = rig.backend.w3.hold("refresh");
    let restore = rig.core.restore_session("http://server".into());
    let (outcome, ()) = tokio::join!(restore, async {
        until_started(&rig, "refresh").await;
        assert_eq!(rig.core.session(), SessionState::SigningIn);
        rig.core.cancel_restore();
        assert_eq!(rig.backend.abandoned.load(Ordering::SeqCst), 0);
        release.send(()).unwrap();
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::NoSession);

    // Cancelling while signed in abandons nothing.
    let rig = Rig::new().signed_in().await;
    rig.core.cancel_restore();
    assert_eq!(rig.backend.abandoned.load(Ordering::SeqCst), 0);

    // A new sign-in over a running one abandons the old one once.
    let rig = Rig::new();
    let release = rig.backend.w3.hold("login");
    let first = rig
        .core
        .sign_in("http://server".into(), "me".into(), "pw".into());
    let (first_result, ()) = tokio::join!(first, async {
        until_started(&rig, "login").await;
        rig.core
            .sign_in("http://server".into(), "me".into(), "pw".into())
            .await
            .unwrap();
        assert_eq!(rig.backend.abandoned.load(Ordering::SeqCst), 1);
        release.send(()).unwrap();
    });
    first_result.unwrap();
}

#[tokio::test]
async fn a_new_sign_in_restore_or_adopt_forgets_the_last_reason() {
    // Ended as banned, a sign-in starts, then is cancelled: no stale reason.
    let rig = Rig::new().signed_in().await;
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::AuthLost {
            reason: Some("ACCOUNT_BANNED".into()),
        });
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Banned));
    let release = rig.backend.w3.hold("login");
    let sign_in = rig
        .core
        .sign_in("http://server".into(), "me".into(), "pw".into());
    let (result, ()) = tokio::join!(sign_in, async {
        until_started(&rig, "login").await;
        rig.core.cancel_restore();
        assert_eq!(rig.core.last_sign_out(), None);
        release.send(()).unwrap();
    });
    result.unwrap();

    // The same over adopt_server.
    let rig = Rig::new().signed_in().await;
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::AuthLost {
            reason: Some("ACCOUNT_BANNED".into()),
        });
    let release = rig.backend.w3.hold("login");
    let sign_in = rig
        .core
        .sign_in("http://server".into(), "me".into(), "pw".into());
    let (result, ()) = tokio::join!(sign_in, async {
        until_started(&rig, "login").await;
        rig.core.adopt_server(other_info());
        assert_eq!(rig.core.last_sign_out(), None);
        release.send(()).unwrap();
    });
    result.unwrap();

    // A restore forgets it too as it starts; a refusal still sets its own.
    let rig = Rig::new();
    rig.core
        .ingest(semaphore_core::realtime::RealtimeEvent::AuthLost {
            reason: Some("ACCOUNT_BANNED".into()),
        });
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Banned));
    *rig.backend.stored_session.lock().unwrap() = true;
    *rig.backend.refresh_error.lock().unwrap() = Some(error(401, "ACCOUNT_DELETED"));
    let outcome = rig
        .core
        .restore_session("http://server".into())
        .await
        .unwrap();
    assert_eq!(outcome, RestoreOutcome::Refused);
    assert_eq!(rig.core.last_sign_out(), Some(SignOutReason::Deleted));
}

#[tokio::test]
async fn a_rest_401_takes_its_reason_from_the_code() {
    for (code, expected) in [
        ("ACCOUNT_BANNED", SignOutReason::Banned),
        ("ACCOUNT_DELETED", SignOutReason::Deleted),
        ("PASSWORD_CHANGED", SignOutReason::PasswordChanged),
        ("SOMETHING_NEW", SignOutReason::Expired),
        ("UNAUTHENTICATED", SignOutReason::Expired),
    ] {
        let rig = Rig::new();
        *rig.backend.communities_error.lock().unwrap() = Some(error(401, code));
        let rig = rig.signed_in().await;
        rig.core.run_until_idle().await;
        assert_eq!(rig.core.session(), SessionState::SignedOut, "{code}");
        assert_eq!(rig.core.last_sign_out(), Some(expected), "{code}");
    }
}

#[tokio::test]
async fn restore_session_with_a_stale_ticket_changes_nothing() {
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    *rig.backend.server_url.lock().unwrap() = Some("http://server".into());
    let ticket = rig.core.restore_ticket();
    rig.core.cancel_restore();
    let outcome = rig
        .core
        .restore_session_with("http://other".into(), ticket)
        .await
        .unwrap();
    assert_eq!(outcome, RestoreOutcome::NoSession);
    assert_eq!(rig.backend.refreshes.load(Ordering::SeqCst), 0);
    assert_eq!(rig.backend.w3.count("refresh"), 0);
    assert_eq!(
        rig.backend.server_url.lock().unwrap().as_deref(),
        Some("http://server")
    );
    assert_eq!(rig.core.session(), SessionState::SignedOut);

    // With no cancel since the ticket was taken, the restore runs.
    let rig = Rig::new();
    *rig.backend.stored_session.lock().unwrap() = true;
    let ticket = rig.core.restore_ticket();
    let outcome = rig
        .core
        .restore_session_with("http://server".into(), ticket)
        .await
        .unwrap();
    assert_eq!(outcome, RestoreOutcome::SignedIn);
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
}

#[tokio::test]
async fn a_sign_out_that_ends_late_leaves_the_new_session_alone() {
    let rig = Rig::new().signed_in().await;
    let release = rig.backend.w3.hold("logout");
    let logout = tokio::spawn({
        let core = rig.core.clone();
        async move { core.sign_out().await }
    });
    until_started(&rig, "logout").await;
    rest_401(&rig).await;
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    *rig.backend.communities_error.lock().unwrap() = None;
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    let connects = connect_calls(&rig);
    release.send(()).unwrap();
    logout.await.unwrap().unwrap();

    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));
    assert_eq!(connect_calls(&rig), connects);
    let calls = rig.realtime.calls();
    assert_eq!(
        calls.last().map(String::as_str),
        Some("connect"),
        "{calls:?}"
    );
}

fn connection_changes(rig: &Rig) -> Vec<ConnectionState> {
    rig.events
        .take()
        .into_iter()
        .filter_map(|event| match event {
            CoreEvent::ConnectionChanged { state } => Some(state),
            _ => None,
        })
        .collect()
}

async fn sign_in_again(rig: &Rig) {
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.core.run_until_idle().await;
}

/// The transport stops delivering before its own `Disconnected`, so core says it itself: the
/// next session must not start "Connected".
#[tokio::test]
async fn the_session_after_a_sign_out_starts_disconnected_and_hears_its_connection() {
    let rig = Rig::new().signed_in().await;
    rig.core.sign_out().await.unwrap();
    assert_eq!(rig.core.connection(), ConnectionState::Disconnected);
    assert_eq!(connection_changes(&rig), [ConnectionState::Disconnected]);

    sign_in_again(&rig).await;
    for _ in 0..3 {
        rig.core
            .ingest(semaphore_core::realtime::RealtimeEvent::ConnectError {
                message: "refused".into(),
            });
    }
    assert_eq!(rig.core.connection(), ConnectionState::Disconnected);
    // The network comes back during the backoff: skip it, don't replace a socket there is none of.
    rig.core.network_changed(NetworkState::Available);
    assert_eq!(
        rig.realtime.calls().last().map(String::as_str),
        Some("resume(false)")
    );
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    assert_eq!(connection_changes(&rig), [ConnectionState::Connected]);
}

#[tokio::test]
async fn a_lost_session_is_disconnected_but_offline_and_suspended_stand() {
    let rig = Rig::new();
    *rig.backend.communities_error.lock().unwrap() = Some(error(401, "UNAUTHENTICATED"));
    // Signed in by hand: the socket connects before the queries sign-in queued have run.
    rig.core
        .sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    rig.core.ingest(connected());
    rig.core.ingest(subscribed());
    assert_eq!(rig.core.connection(), ConnectionState::Connected);
    rig.core.run_until_idle().await;
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert_eq!(rig.core.connection(), ConnectionState::Disconnected);

    let offline = Rig::new().signed_in().await;
    offline.core.network_changed(NetworkState::Unavailable);
    offline.core.sign_out().await.unwrap();
    assert_eq!(offline.core.connection(), ConnectionState::Offline);

    let asleep = Rig::new().signed_in().await;
    asleep.core.suspend();
    asleep.core.sign_out().await.unwrap();
    assert_eq!(asleep.core.connection(), ConnectionState::Suspended);
}

/// Another sign-in or restore over a live session ends its socket before the backend moves, even
/// if it then fails.
#[tokio::test]
async fn signing_in_over_a_live_session_ends_its_socket_first() {
    let rig = Rig::new().signed_in().await;
    rig.backend
        .w3
        .errors
        .lock()
        .unwrap()
        .insert("login", error(401, "INVALID_CREDENTIALS"));
    sign_in_again(&rig).await;
    assert_eq!(
        rig.realtime.calls().last().map(String::as_str),
        Some("disconnect")
    );
    assert_eq!(rig.core.connection(), ConnectionState::Disconnected);

    let rig = Rig::new().signed_in().await;
    *rig.backend.stored_session.lock().unwrap() = false;
    rig.core
        .restore_session("http://other".into())
        .await
        .unwrap();
    assert_eq!(
        rig.realtime.calls().last().map(String::as_str),
        Some("disconnect")
    );
    assert_eq!(rig.core.connection(), ConnectionState::Disconnected);
}

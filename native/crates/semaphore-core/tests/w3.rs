//! W3: sign in with browser, registering, invites, profiles, sessions, appearance, creating a
//! community and instance permissions, against the in-memory fakes. The same flows over real HTTP
//! and sockets are in `semaphore-net/tests/w3.rs`.

mod common;

use std::sync::Arc;

use common::w3::{FakeLoopback, appearance_json, profile_json, session_json};
use common::*;
use semaphore_core::backend::BackendError;
use semaphore_core::model::{
    AccentColor, Appearance, AppearancePatch, BrowserSignInFailure, BrowserSignInView, DraftFile,
    ImageChange, LoadState, NewCommunity, ProfileImage, ProfilePatch, RegisterForm,
    RegistrationMode, RestoreOutcome, Rgb, SessionState, ThemeIntensity, ThemeMode, ViewKey,
};
use semaphore_core::platform::{CoreError, CoreEvent, LoopbackPage};
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CODE: &str = "c0deC0deC0deC0deC0deC0deC0deC0deC0deC0de_-x";
const SESSION_A: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c5001";
const SESSION_B: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0c5002";
const COMMUNITY: &str = "6f0c3a52-1c1e-4b0e-9d43-2b8a5e0cc001";

fn settings(browser: bool, mode: &str) -> Value {
    json!({
        "name": "Test", "registrationMode": mode, "maxFileSizeBytes": 1000,
        "gifSearchEnabled": false, "passwordResetEnabled": true, "desktopBrowserLogin": browser,
    })
}

fn error(status: u16, code: &str) -> BackendError {
    BackendError {
        status,
        code: ErrorCode::Unknown(code.into()),
        message: format!("{code} from the server"),
        retryable: false,
        retry_after_ms: None,
    }
}

/// Runs `drive` beside the test, for work that waits on something the test does next.
fn drive(core: &semaphore_core::Core) -> tokio::task::JoinHandle<()> {
    let core = core.clone();
    tokio::spawn(async move { core.drive().await })
}

/// Lets the driver run until `done` holds. Bounded: a stuck flow fails the test.
async fn until(mut done: impl FnMut() -> bool) {
    for _ in 0..10_000 {
        if done() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("condition never held");
}

fn query(url: &str, name: &str) -> String {
    let query = url.split_once('?').unwrap().1;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
        .unwrap()
        .to_owned()
}

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..=chunk.len() {
            out.push(ALPHABET[((n >> (18 - 6 * index)) & 63) as usize] as char);
        }
    }
    out
}

struct Browser {
    rig: Rig,
    loopback: Arc<FakeLoopback>,
    driver: tokio::task::JoinHandle<()>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.rig.core.shutdown();
        self.driver.abort();
    }
}

async fn browser_rig(offered: bool) -> Browser {
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", settings(offered, "INVITE_ONLY"));
    let info = rig
        .core
        .probe_server("http://server/".into())
        .await
        .unwrap();
    assert_eq!(info.browser_sign_in, offered);
    assert_eq!(info.registration, RegistrationMode::InviteOnly);
    let loopback = Arc::new(FakeLoopback::default());
    rig.core.set_loopback(loopback.clone());
    let driver = drive(&rig.core);
    Browser {
        rig,
        loopback,
        driver,
    }
}

fn no_secret_in(events: &[CoreEvent], secrets: &[&str]) {
    let shown = format!("{events:?}");
    for secret in secrets {
        assert!(!shown.contains(secret), "an event shows a secret: {shown}");
    }
}

// --- Sign in with browser ---

#[tokio::test]
async fn browser_sign_in_redeems_the_code_with_the_verifier_of_the_challenge() {
    let b = browser_rig(true).await;
    let core = &b.rig.core;
    b.rig
        .backend
        .w3
        .answer("redeem", json!({ "accessToken": "a.b.c" }));
    let url = core.start_browser_sign_in().await.unwrap();
    assert!(url.starts_with("http://server/#/desktop-login?"), "{url}");
    let listener = b.loopback.last();
    assert_eq!(query(&url, "port"), listener.port.to_string());
    let state = query(&url, "state");
    let challenge = query(&url, "challenge");
    assert_eq!(state.len(), 43);
    assert!(matches!(
        core.browser_sign_in(),
        BrowserSignInView::Waiting { .. }
    ));

    // A page that guessed the port, without the state, gets nowhere; the attempt keeps waiting.
    let guessed = listener.get(&format!("/callback?code={CODE}&state=nope"));
    let other = listener.get("/");
    until(|| listener.reply_to(other).is_some()).await;
    assert_eq!(listener.reply_to(guessed), Some(LoopbackPage::BadRequest));
    assert_eq!(listener.reply_to(other), Some(LoopbackPage::BadRequest));
    assert!(!listener.is_closed());

    let good = listener.get(&format!("/callback?code={CODE}&state={state}"));
    until(|| matches!(core.session(), SessionState::SignedIn { .. })).await;
    assert_eq!(listener.reply_to(good), Some(LoopbackPage::SignedIn));
    assert!(listener.is_closed());
    assert_eq!(core.browser_sign_in(), BrowserSignInView::Idle);

    let redeem = b
        .rig
        .backend
        .w3
        .calls()
        .into_iter()
        .find(|call| call.starts_with("redeem "))
        .unwrap();
    let parts: Vec<&str> = redeem.split(' ').collect();
    assert_eq!(parts[1], CODE);
    let verifier = parts[2];
    assert_eq!(base64url(&Sha256::digest(verifier.as_bytes())), challenge);
    assert_ne!(verifier, challenge);
    no_secret_in(&b.rig.events.take(), &[verifier, &state, CODE]);
}

#[tokio::test]
async fn cancel_on_the_browser_page_fails_the_attempt_as_denied() {
    let b = browser_rig(true).await;
    let url = b.rig.core.start_browser_sign_in().await.unwrap();
    let listener = b.loopback.last();
    let state = query(&url, "state");
    let id = listener.get(&format!("/callback?error=access_denied&state={state}"));
    until(|| listener.is_closed()).await;
    assert_eq!(listener.reply_to(id), Some(LoopbackPage::Denied));
    assert_eq!(
        b.rig.core.browser_sign_in(),
        BrowserSignInView::Failed {
            reason: BrowserSignInFailure::Denied
        }
    );
    assert_eq!(b.rig.backend.w3.count("redeem"), 0);
}

#[tokio::test]
async fn an_attempt_times_out_and_closes_its_listener() {
    let b = browser_rig(true).await;
    b.rig.core.start_browser_sign_in().await.unwrap();
    let listener = b.loopback.last();
    until(|| !listener.timeouts_asked.lock().unwrap().is_empty()).await;
    assert_eq!(
        listener.timeouts_asked.lock().unwrap()[0],
        semaphore_core::commands::browser_sign_in::BROWSER_SIGN_IN_TIMEOUT_MS
    );
    listener.expire();
    until(|| listener.is_closed()).await;
    assert_eq!(
        b.rig.core.browser_sign_in(),
        BrowserSignInView::Failed {
            reason: BrowserSignInFailure::TimedOut
        }
    );
}

#[tokio::test]
async fn a_second_attempt_replaces_the_first_and_the_first_code_is_dropped() {
    let b = browser_rig(true).await;
    let core = &b.rig.core;
    let first_url = core.start_browser_sign_in().await.unwrap();
    let first = b.loopback.last();
    let second_url = core.start_browser_sign_in().await.unwrap();
    let second = b.loopback.last();
    assert!(first.is_closed());
    assert!(!second.is_closed());
    assert_ne!(query(&first_url, "state"), query(&second_url, "state"));

    // The first tab comes back to the second listener: its state doesn't match.
    let stale = second.get(&format!(
        "/callback?code={CODE}&state={}",
        query(&first_url, "state")
    ));
    until(|| second.reply_to(stale).is_some()).await;
    assert_eq!(second.reply_to(stale), Some(LoopbackPage::BadRequest));
    assert!(matches!(
        core.browser_sign_in(),
        BrowserSignInView::Waiting { .. }
    ));
    assert_eq!(b.rig.backend.w3.count("redeem"), 0);

    core.cancel_browser_sign_in();
    assert!(second.is_closed());
    assert_eq!(core.browser_sign_in(), BrowserSignInView::Idle);
}

#[tokio::test]
async fn a_password_sign_in_ends_a_waiting_browser_sign_in() {
    let b = browser_rig(true).await;
    let core = &b.rig.core;
    let url = core.start_browser_sign_in().await.unwrap();
    let listener = b.loopback.last();
    core.sign_in("http://server".into(), "me".into(), "pw".into())
        .await
        .unwrap();
    assert!(listener.is_closed());
    assert_eq!(core.browser_sign_in(), BrowserSignInView::Idle);
    // A code arriving now is answered with nothing that signs anyone in.
    listener.get(&format!(
        "/callback?code={CODE}&state={}",
        query(&url, "state")
    ));
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert_eq!(b.rig.backend.w3.count("redeem"), 0);
}

#[tokio::test]
async fn a_refused_code_fails_the_attempt_and_signs_nobody_in() {
    let b = browser_rig(true).await;
    let core = &b.rig.core;
    b.rig
        .backend
        .w3
        .fail_next("redeem", error(401, "UNAUTHENTICATED"));
    let url = core.start_browser_sign_in().await.unwrap();
    let listener = b.loopback.last();
    listener.get(&format!(
        "/callback?code={CODE}&state={}",
        query(&url, "state")
    ));
    until(|| matches!(core.browser_sign_in(), BrowserSignInView::Failed { .. })).await;
    let BrowserSignInView::Failed {
        reason: BrowserSignInFailure::Refused { error },
    } = core.browser_sign_in()
    else {
        panic!("{:?}", core.browser_sign_in());
    };
    assert_eq!(error.code, "UNAUTHENTICATED");
    assert_eq!(core.session(), SessionState::SignedOut);
}

#[tokio::test]
async fn a_server_without_browser_sign_in_says_so_and_binds_nothing() {
    let b = browser_rig(false).await;
    assert!(b.rig.core.start_browser_sign_in().await.is_err());
    assert_eq!(
        b.rig.core.browser_sign_in(),
        BrowserSignInView::Failed {
            reason: BrowserSignInFailure::NotOffered
        }
    );
    assert!(b.loopback.listeners.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_listener_that_cant_start_fails_the_attempt() {
    let b = browser_rig(true).await;
    *b.loopback.bind_fails.lock().unwrap() = Some("port in use".into());
    assert!(b.rig.core.start_browser_sign_in().await.is_err());
    assert!(matches!(
        b.rig.core.browser_sign_in(),
        BrowserSignInView::Failed {
            reason: BrowserSignInFailure::ListenFailed { .. }
        }
    ));
}

#[tokio::test]
async fn without_a_loopback_browser_sign_in_is_unavailable() {
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", settings(true, "OPEN"));
    rig.core.probe_server("http://server".into()).await.unwrap();
    assert!(matches!(
        rig.core.start_browser_sign_in().await,
        Err(CoreError::Unavailable { .. })
    ));
}

// --- The connection probe's setup status ---

// --- Sign in with browser through an app link (Android) ---

struct AppBrowser {
    rig: Rig,
    driver: tokio::task::JoinHandle<()>,
}

impl Drop for AppBrowser {
    fn drop(&mut self) {
        self.rig.core.shutdown();
        self.driver.abort();
    }
}

/// A probed server that says `appBrowserLogin` (`Some`) or is older than it (`None`). No loopback:
/// the app-link way needs none.
async fn app_rig(app: Option<bool>) -> AppBrowser {
    let rig = Rig::new();
    let mut answer = settings(true, "OPEN");
    if let Some(app) = app {
        answer["appBrowserLogin"] = json!(app);
    }
    rig.backend.w3.answer("public_settings", answer);
    let info = rig
        .core
        .probe_server("http://server/".into())
        .await
        .unwrap();
    assert_eq!(info.app_browser_sign_in, app == Some(true));
    let driver = drive(&rig.core);
    AppBrowser { rig, driver }
}

#[tokio::test]
async fn an_app_link_sign_in_goes_straight_to_a_servers_provider() {
    let rig = Rig::new();
    let mut answer = settings(true, "OPEN");
    answer["appBrowserLogin"] = json!(true);
    answer["passwordSignIn"] = json!(true);
    answer["oidc"] = json!({
        "buttonText": "Sign in with Acme",
        "autoLaunch": false,
        "startUrl": "http://server/api/auth/oidc/start"
    });
    rig.backend.w3.answer("public_settings", answer);
    rig.core
        .probe_server("http://server/".into())
        .await
        .unwrap();
    let driver = drive(&rig.core);
    let b = AppBrowser { rig, driver };
    let url = b.rig.core.start_app_browser_sign_in().await.unwrap();
    assert!(
        url.ends_with("&return=android&via=oidc"),
        "{}",
        query(&url, "return")
    );
}

fn app_link(code: &str, state: &str) -> String {
    format!("app.semaphorechat.android://sign-in?code={code}&state={state}")
}

#[tokio::test]
async fn a_refused_app_link_during_a_restore_does_not_leave_the_app_signing_in() {
    let b = app_rig(Some(true)).await;
    let core = &b.rig.core;
    let url = core.start_app_browser_sign_in().await.unwrap();
    let link = app_link(CODE, &query(&url, "state"));
    *b.rig.backend.stored_session.lock().unwrap() = true;
    let release = b.rig.backend.w3.hold("refresh");
    b.rig
        .backend
        .w3
        .fail_next("redeem", error(401, "UNAUTHENTICATED"));
    let restore = core.restore_session("http://server".into());
    let (outcome, ()) = tokio::join!(restore, async {
        until(|| b.rig.backend.w3.count("refresh") > 0).await;
        assert_eq!(core.session(), SessionState::SigningIn);
        assert!(core.finish_browser_sign_in(link).await);
        assert!(matches!(
            core.browser_sign_in(),
            BrowserSignInView::Failed { .. }
        ));
        assert_eq!(core.session(), SessionState::SignedOut);
        release.send(()).unwrap();
    });
    assert_eq!(outcome.unwrap(), RestoreOutcome::NoSession);
    assert_eq!(core.session(), SessionState::SignedOut);
}

#[tokio::test]
async fn an_app_link_sign_in_redeems_the_code_with_the_verifier_of_the_challenge() {
    let b = app_rig(Some(true)).await;
    let core = &b.rig.core;
    b.rig
        .backend
        .w3
        .answer("redeem", json!({ "accessToken": "a.b.c" }));
    let url = core.start_app_browser_sign_in().await.unwrap();
    assert!(url.starts_with("http://server/#/desktop-login?"), "{url}");
    assert_eq!(query(&url, "return"), "android");
    assert!(!url.contains("port="), "{url}");
    let state = query(&url, "state");
    let challenge = query(&url, "challenge");
    assert!(matches!(
        core.browser_sign_in(),
        BrowserSignInView::Waiting { .. }
    ));

    // A link with another state, or of another shape, changes nothing.
    assert!(!core.finish_browser_sign_in(app_link(CODE, "nope")).await);
    assert!(
        !core
            .finish_browser_sign_in(format!(
                "app.semaphorechat.android://join?code={CODE}&state={state}"
            ))
            .await
    );
    assert!(matches!(
        core.browser_sign_in(),
        BrowserSignInView::Waiting { .. }
    ));
    assert_eq!(b.rig.backend.w3.count("redeem"), 0);

    assert!(core.finish_browser_sign_in(app_link(CODE, &state)).await);
    assert!(matches!(core.session(), SessionState::SignedIn { .. }));
    assert_eq!(core.browser_sign_in(), BrowserSignInView::Idle);
    // The same link again (a recreated activity) finds no attempt.
    assert!(!core.finish_browser_sign_in(app_link(CODE, &state)).await);
    assert_eq!(b.rig.backend.w3.count("redeem"), 1);

    let redeem = b
        .rig
        .backend
        .w3
        .calls()
        .into_iter()
        .find(|call| call.starts_with("redeem "))
        .unwrap();
    let parts: Vec<&str> = redeem.split(' ').collect();
    assert_eq!(parts[1], CODE);
    let verifier = parts[2];
    assert_eq!(base64url(&Sha256::digest(verifier.as_bytes())), challenge);
    no_secret_in(&b.rig.events.take(), &[verifier, &state, CODE]);
}

#[tokio::test]
async fn cancel_on_the_page_comes_back_as_denied() {
    let b = app_rig(Some(true)).await;
    let core = &b.rig.core;
    let url = core.start_app_browser_sign_in().await.unwrap();
    let state = query(&url, "state");
    assert!(
        core.finish_browser_sign_in(format!(
            "app.semaphorechat.android://sign-in?error=access_denied&state={state}"
        ))
        .await
    );
    assert_eq!(
        core.browser_sign_in(),
        BrowserSignInView::Failed {
            reason: BrowserSignInFailure::Denied
        }
    );
    assert_eq!(b.rig.backend.w3.count("redeem"), 0);
}

#[tokio::test(start_paused = true)]
async fn an_app_link_attempt_times_out_and_a_late_link_is_ignored() {
    let b = app_rig(Some(true)).await;
    let core = &b.rig.core;
    let url = core.start_app_browser_sign_in().await.unwrap();
    // Let the driver start the deadline's wait before the clock moves.
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(matches!(
        core.browser_sign_in(),
        BrowserSignInView::Waiting { .. }
    ));
    tokio::time::advance(std::time::Duration::from_millis(
        semaphore_core::commands::browser_sign_in::BROWSER_SIGN_IN_TIMEOUT_MS + 1,
    ))
    .await;
    until(|| matches!(core.browser_sign_in(), BrowserSignInView::Failed { .. })).await;
    assert_eq!(
        core.browser_sign_in(),
        BrowserSignInView::Failed {
            reason: BrowserSignInFailure::TimedOut
        }
    );
    assert!(
        !core
            .finish_browser_sign_in(app_link(CODE, &query(&url, "state")))
            .await
    );
    assert_eq!(b.rig.backend.w3.count("redeem"), 0);
}

/// The link's own expiry check, apart from the deadline's timer: with the wall clock past the
/// deadline and tokio's time not moved (the timer has not fired), a valid link still fails the
/// attempt as timed out and redeems nothing.
#[tokio::test(start_paused = true)]
async fn a_valid_link_after_the_deadline_times_out_even_before_the_timer_fires() {
    let b = app_rig(Some(true)).await;
    let core = &b.rig.core;
    b.rig
        .backend
        .w3
        .answer("redeem", json!({ "accessToken": "a.b.c" }));
    let url = core.start_app_browser_sign_in().await.unwrap();
    b.rig
        .clock
        .advance(semaphore_core::commands::browser_sign_in::BROWSER_SIGN_IN_TIMEOUT_MS + 1);
    assert!(matches!(
        core.browser_sign_in(),
        BrowserSignInView::Waiting { .. }
    ));
    assert!(
        !core
            .finish_browser_sign_in(app_link(CODE, &query(&url, "state")))
            .await
    );
    assert_eq!(
        core.browser_sign_in(),
        BrowserSignInView::Failed {
            reason: BrowserSignInFailure::TimedOut
        }
    );
    assert_eq!(b.rig.backend.w3.count("redeem"), 0);
    assert!(!matches!(core.session(), SessionState::SignedIn { .. }));
}

#[tokio::test]
async fn a_second_app_link_attempt_replaces_the_first_and_cancel_ends_it() {
    let b = app_rig(Some(true)).await;
    let core = &b.rig.core;
    let first = core.start_app_browser_sign_in().await.unwrap();
    let second = core.start_app_browser_sign_in().await.unwrap();
    assert_ne!(query(&first, "state"), query(&second, "state"));
    assert!(
        !core
            .finish_browser_sign_in(app_link(CODE, &query(&first, "state")))
            .await
    );
    assert!(matches!(
        core.browser_sign_in(),
        BrowserSignInView::Waiting { .. }
    ));
    core.cancel_browser_sign_in();
    assert_eq!(core.browser_sign_in(), BrowserSignInView::Idle);
    assert!(
        !core
            .finish_browser_sign_in(app_link(CODE, &query(&second, "state")))
            .await
    );
    assert_eq!(b.rig.backend.w3.count("redeem"), 0);
}

#[tokio::test]
async fn a_refused_app_link_code_fails_the_attempt_in_the_servers_words() {
    let b = app_rig(Some(true)).await;
    let core = &b.rig.core;
    b.rig
        .backend
        .w3
        .fail_next("redeem", error(401, "UNAUTHENTICATED"));
    let url = core.start_app_browser_sign_in().await.unwrap();
    assert!(
        core.finish_browser_sign_in(app_link(CODE, &query(&url, "state")))
            .await
    );
    let BrowserSignInView::Failed {
        reason: BrowserSignInFailure::Refused { error },
    } = core.browser_sign_in()
    else {
        panic!("{:?}", core.browser_sign_in());
    };
    assert_eq!(error.code, "UNAUTHENTICATED");
    assert_eq!(core.session(), SessionState::SignedOut);
}

#[tokio::test]
async fn a_server_without_app_browser_sign_in_says_not_offered() {
    for app in [None, Some(false)] {
        let b = app_rig(app).await;
        assert!(b.rig.core.start_app_browser_sign_in().await.is_err());
        assert_eq!(
            b.rig.core.browser_sign_in(),
            BrowserSignInView::Failed {
                reason: BrowserSignInFailure::NotOffered
            }
        );
    }
}

#[tokio::test]
async fn an_app_link_never_finishes_a_loopback_attempt() {
    let b = browser_rig(true).await;
    let core = &b.rig.core;
    let url = core.start_browser_sign_in().await.unwrap();
    assert!(
        !core
            .finish_browser_sign_in(app_link(CODE, &query(&url, "state")))
            .await
    );
    assert!(!b.loopback.last().is_closed());
    assert_eq!(b.rig.backend.w3.count("redeem"), 0);
}

#[tokio::test]
async fn the_probe_learns_an_instance_with_no_users_needs_setup() {
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", settings(false, "OPEN"));
    rig.backend.w3.answer(
        "onboarding_status",
        json!({
            "needsSetup": true,
            "hasUsers": false,
            "setupToken": "a-setup-token",
            "setupTokenRequired": false,
        }),
    );
    let info = rig.core.probe_server("http://server".into()).await.unwrap();
    assert!(info.needs_setup);
    // The rest of the probe still answers.
    assert_eq!(info.name.as_deref(), Some("Test"));
    assert_eq!(info.registration, RegistrationMode::Open);
    // A token is never kept or shown.
    assert!(!format!("{info:?}").contains("a-setup-token"));
    assert!(!format!("{:?}", rig.events.take()).contains("a-setup-token"));
}

#[tokio::test]
async fn a_server_older_than_the_setup_token_switch_still_needs_setup() {
    // `setupTokenRequired` came with the setup-token switch, so a server older than it sends
    // `needsSetup` and `hasUsers` only. Failing the whole read over the missing field made a fresh
    // instance look set up, and the app would try to sign in to it.
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", settings(false, "OPEN"));
    rig.backend.w3.answer(
        "onboarding_status",
        json!({ "needsSetup": true, "hasUsers": false }),
    );
    let info = rig.core.probe_server("http://server".into()).await.unwrap();
    assert!(info.needs_setup);
}

#[test]
fn the_setup_status_carries_the_token_requirement_when_it_is_sent() {
    fn status(value: Value) -> semaphore_wire::types::OnboardingStatusDto {
        serde_json::from_value(value).expect("a status decodes")
    }
    let asking = json!({ "needsSetup": true, "hasUsers": false, "setupTokenRequired": true });
    assert!(status(asking).setup_token_required);
    let open = json!({ "needsSetup": true, "hasUsers": false, "setupTokenRequired": false });
    assert!(!status(open).setup_token_required);
}

#[tokio::test]
async fn a_server_that_cannot_say_whether_it_needs_setup_still_probes() {
    // An older build without the route, or a failed read: the settings already answered, and a
    // signed-in instance is what the rest of the app assumes.
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", settings(false, "INVITE_ONLY"));
    rig.backend
        .w3
        .fail_next("onboarding_status", error(404, "NOT_FOUND"));
    let info = rig.core.probe_server("http://server".into()).await.unwrap();
    assert!(!info.needs_setup);
    assert_eq!(info.registration, RegistrationMode::InviteOnly);
}

// --- Registering, forgot password, invites ---

#[tokio::test]
async fn register_creates_the_account_then_signs_in_with_it() {
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", settings(false, "INVITE_ONLY"));
    let info = rig.core.probe_server("http://server".into()).await.unwrap();
    assert_eq!(info.registration, RegistrationMode::InviteOnly);
    rig.backend.w3.answer("register", user_json(ME));
    let form = RegisterForm {
        username: " me ".into(),
        password: "a long password".into(),
        email: Some(" ".into()),
        invite_code: "INVITE".into(),
    };
    assert!(!format!("{form:?}").contains("a long password"));
    rig.core.register(form.clone()).await.unwrap();
    assert_eq!(
        rig.backend.w3.calls(),
        vec!["public_settings", "onboarding_status", "register me INVITE"]
    );
    assert!(matches!(rig.core.session(), SessionState::SignedIn { .. }));

    // Signed in, an invite can't be applied to the account.
    let refused = rig.core.register(form).await.unwrap_err();
    assert_eq!(
        refused,
        CoreError::Failed {
            message: semaphore_core::commands::onboarding::ALREADY_SIGNED_IN.into()
        }
    );
}

#[tokio::test]
async fn a_refused_registration_says_the_servers_words_and_signs_nobody_in() {
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("public_settings", settings(false, "OPEN"));
    rig.core.probe_server("http://server".into()).await.unwrap();
    rig.backend
        .w3
        .fail_next("register", error(404, "NOT_FOUND"));
    let failure = rig
        .core
        .register(RegisterForm {
            username: "me".into(),
            password: "a long password".into(),
            email: None,
            invite_code: String::new(),
        })
        .await
        .unwrap_err();
    assert_eq!(
        failure,
        CoreError::Failed {
            message: "NOT_FOUND from the server".into()
        }
    );
    assert_eq!(rig.core.session(), SessionState::SignedOut);
}

#[tokio::test]
async fn forgot_password_asks_for_the_email() {
    let rig = Rig::new();
    rig.core.probe_server("http://server".into()).await.ok();
    rig.backend.w3.answer(
        "forgot",
        json!({ "message": "If it exists, a link is on its way" }),
    );
    rig.core
        .forgot_password(" me@example.com ".into())
        .await
        .unwrap();
    assert!(
        rig.backend
            .w3
            .calls()
            .contains(&"forgot me@example.com".to_owned())
    );
}

#[tokio::test]
async fn reset_password_redeems_its_token_without_a_session_or_storage() {
    let rig = Rig::new();
    rig.core.probe_server("http://server".into()).await.ok();
    rig.backend.w3.answer(
        "reset_password",
        json!({ "message": "Password has been reset." }),
    );
    rig.core
        .reset_password(" tok3n ".into(), "a new password".into())
        .await
        .unwrap();
    assert!(
        rig.backend
            .w3
            .calls()
            .contains(&"reset_password tok3n a new password".to_owned())
    );
    // Nothing signed in, nothing stored: the token and password leave and are forgotten.
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert!(!*rig.backend.stored_session.lock().unwrap());

    // A refused token is the server's message.
    rig.backend.w3.answer(
        "reset_password",
        json!({ "message": "Invalid or expired reset token" }),
    );
    rig.backend.w3.fail_next(
        "reset_password",
        error(400, "Invalid or expired reset token"),
    );
    assert_eq!(
        rig.core
            .reset_password("bad".into(), "a new password".into())
            .await,
        Err(CoreError::Failed {
            message: "Invalid or expired reset token from the server".into()
        })
    );

    // A server that fails is the same `Failed`, in our words, not the server's.
    rig.backend
        .w3
        .fail_next("reset_password", error(503, "UNAVAILABLE"));
    assert_eq!(
        rig.core
            .reset_password("tok".into(), "a new password".into())
            .await,
        Err(CoreError::Failed {
            message: "The server had a problem. Try again in a moment.".into()
        })
    );

    // Too short or too long is refused here, in the server's own words, without a request.
    let before = rig.backend.w3.calls().len();
    assert_eq!(
        rig.core.reset_password("tok".into(), "short".into()).await,
        Err(CoreError::Failed {
            message: "Password must be at least 8 characters".into()
        })
    );
    assert_eq!(
        rig.core.reset_password("tok".into(), "a".repeat(129)).await,
        Err(CoreError::Failed {
            message: "Password must be at most 128 characters".into()
        })
    );
    assert_eq!(rig.backend.w3.calls().len(), before);
}

#[tokio::test]
async fn an_invite_preview_loads_says_why_and_fails_until_retried() {
    let rig = Rig::new();
    rig.core.probe_server("http://server".into()).await.ok();
    rig.backend.w3.answer(
        "invite",
        json!({ "code": "ok", "uses": 3, "maxUses": 5, "validUntil": null, "disabled": false,
                "createdBy": { "username": "ann" } }),
    );
    assert_eq!(
        rig.core.invite_preview("ok".into()).state,
        LoadState::Loading
    );
    rig.core.run_until_idle().await;
    let view = rig.core.invite_preview("ok".into());
    assert_eq!(view.state, LoadState::Ready);
    let invite = view.invite.unwrap();
    assert_eq!((invite.uses, invite.max_uses), (3, Some(5)));
    assert_eq!(invite.created_by.as_deref(), Some("ann"));

    // One the server won't honour, answered the older way: an empty body, with no reason said.
    // Today's backend names the reason instead (w9_invite).
    rig.backend.w3.answer("invite", Value::Null);
    rig.core.invite_preview("used".into());
    rig.core.run_until_idle().await;
    let view = rig.core.invite_preview("used".into());
    assert_eq!((view.state, view.invite), (LoadState::Ready, None));
    assert_eq!(view.reason, None);

    rig.backend.w3.fail_next("invite", error(0, "UNKNOWN"));
    rig.core.invite_preview("gone".into());
    rig.core.run_until_idle().await;
    assert!(matches!(
        rig.core.invite_preview("gone".into()).state,
        LoadState::Failed { .. }
    ));
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.backend.w3.count("invite"),
        3,
        "a failure isn't read again by itself"
    );
    rig.core.retry_failed();
    rig.core.invite_preview("gone".into());
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w3.count("invite"), 4);
    assert_eq!(
        rig.core.invite_preview("gone".into()).state,
        LoadState::Ready
    );
}

// --- Profiles ---

fn edit(display_name: Option<&str>, bio: Option<&str>) -> ProfilePatch {
    ProfilePatch {
        display_name: display_name.map(Into::into),
        bio: bio.map(Into::into),
        ..ProfilePatch::default()
    }
}

#[tokio::test]
async fn a_failed_edit_takes_back_only_its_own_fields() {
    let rig = Rig::new().signed_in().await;
    let core = &rig.core;
    assert_eq!(core.profile(ME.into()).state, LoadState::Ready);

    // The first edit sets the bio and waits; the second sets the name and succeeds.
    let hold = rig.backend.w3.hold("update_profile");
    let first = core.update_profile(edit(None, Some("first bio")));
    let (first_result, ()) = tokio::join!(first, async {
        tokio::task::yield_now().await;
        let shown = core.profile(ME.into()).profile.unwrap();
        assert_eq!(shown.bio.as_deref(), Some("first bio"));
        assert!(core.profile_edit().saving);
        rig.backend
            .w3
            .answer("update_profile", profile_json("New name", None, None));
        let second = core.update_profile(edit(Some(" New name "), None));
        let (second_result, _) = tokio::join!(second, async {
            tokio::task::yield_now().await;
            let shown = core.profile(ME.into()).profile.unwrap();
            assert_eq!(shown.user.display_name.as_deref(), Some("New name"));
            assert_eq!(shown.bio.as_deref(), Some("first bio"));
            rig.backend
                .w3
                .fail_next("update_profile", error(400, "VALIDATION"));
            hold.send(()).unwrap();
        });
        second_result.unwrap();
    });
    // The second's answer came first and stays; the first's failure took only the bio away.
    assert!(first_result.is_err());
    let shown = core.profile(ME.into()).profile.unwrap();
    assert_eq!(shown.user.display_name.as_deref(), Some("New name"));
    assert_eq!(shown.bio, None);
    assert!(!core.profile_edit().saving);
    assert!(core.profile_edit().error.is_some());
    // `me` follows the profile, for the rail and the account menu.
    let SessionState::SignedIn { me } = core.session() else {
        panic!()
    };
    assert_eq!(me.display_name.as_deref(), Some("New name"));
}

#[tokio::test]
async fn the_reply_and_user_profile_updated_land_in_either_order() {
    // Reply first, then the event: the profile is read again and stays the new one.
    let rig = Rig::new().signed_in().await;
    rig.backend
        .w3
        .answer("update_profile", profile_json("Reply", Some("bio"), None));
    rig.core
        .update_profile(edit(Some("Reply"), Some("bio")))
        .await
        .unwrap();
    rig.backend
        .w3
        .answer("profile", profile_json("Reply", Some("bio"), None));
    rig.core.ingest(event(
        "userProfileUpdated",
        json!({ "userId": ME, "displayName": "Reply", "avatarUrl": null, "bannerUrl": null, "bio": "bio" }),
    ));
    rig.core.run_until_idle().await;
    let shown = rig.core.profile(ME.into()).profile.unwrap();
    assert_eq!(shown.user.display_name.as_deref(), Some("Reply"));
    assert_eq!(shown.bio.as_deref(), Some("bio"));

    // The event first: its refetch answers the new profile while the reply is still out.
    let hold = rig.backend.w3.hold("update_profile");
    rig.backend
        .w3
        .answer("update_profile", profile_json("Event", None, None));
    let update = rig.core.update_profile(edit(Some("Event"), Some("")));
    let (result, ()) = tokio::join!(update, async {
        tokio::task::yield_now().await;
        rig.backend
            .w3
            .answer("profile", profile_json("Event", None, None));
        rig.core.ingest(event(
            "userProfileUpdated",
            json!({ "userId": ME, "displayName": "Event", "avatarUrl": null, "bannerUrl": null, "bio": null }),
        ));
        rig.core.run_until_idle().await;
        let shown = rig.core.profile(ME.into()).profile.unwrap();
        assert_eq!(shown.user.display_name.as_deref(), Some("Event"));
        assert_eq!(shown.bio, None);
        hold.send(()).unwrap();
    });
    result.unwrap();
    rig.core.run_until_idle().await;
    let shown = rig.core.profile(ME.into()).profile.unwrap();
    assert_eq!(shown.user.display_name.as_deref(), Some("Event"));
    assert_eq!(shown.bio, None);
}

#[tokio::test]
async fn images_upload_first_with_progress_and_a_failed_upload_changes_nothing() {
    let rig = Rig::new().signed_in().await;
    let file = DraftFile {
        name: "me.png".into(),
        mime_type: "image/png".into(),
        bytes: vec![7; 64],
    };
    rig.backend
        .w3
        .answer("update_profile", profile_json("me", None, Some("x")));
    rig.core
        .update_profile(ProfilePatch {
            avatar: Some(ImageChange::Set { file: file.clone() }),
            banner: Some(ImageChange::Remove),
            ..ProfilePatch::default()
        })
        .await
        .unwrap();
    let uploads = rig.backend.uploads.lock().unwrap().clone();
    assert_eq!(uploads.len(), 1);
    let patch = rig
        .backend
        .w3
        .calls()
        .into_iter()
        .find(|call| call.starts_with("update_profile"))
        .unwrap();
    let body: Value = serde_json::from_str(patch.split_once(' ').unwrap().1).unwrap();
    assert!(body["avatar"].as_str().unwrap().len() == 36, "{body}");
    assert_eq!(body["banner"], "");
    assert!(rig.core.profile_edit().upload.is_none());

    // The upload fails: no update goes out, and the form says why, for the avatar.
    let before = rig.backend.w3.count("update_profile");
    *rig.backend.upload_error.lock().unwrap() = Some(error(413, "PAYLOAD_TOO_LARGE"));
    let failed = rig
        .core
        .update_profile(ProfilePatch {
            display_name: Some("Not saved".into()),
            avatar: Some(ImageChange::Set { file }),
            ..ProfilePatch::default()
        })
        .await;
    assert!(failed.is_err());
    assert_eq!(rig.backend.w3.count("update_profile"), before);
    let edit_view = rig.core.profile_edit();
    assert_eq!(edit_view.error.unwrap().code, "PAYLOAD_TOO_LARGE");
    assert_ne!(
        rig.core
            .profile(ME.into())
            .profile
            .unwrap()
            .user
            .display_name
            .as_deref(),
        Some("Not saved")
    );
}

#[tokio::test]
async fn the_upload_slot_says_which_image_it_is() {
    let rig = Rig::new().signed_in().await;
    let hold = rig.backend.w3.hold("update_profile");
    rig.backend
        .w3
        .answer("update_profile", profile_json("me", None, None));
    let file = DraftFile {
        name: "banner.png".into(),
        mime_type: "image/png".into(),
        bytes: vec![1; 10],
    };
    let update = rig.core.update_profile(ProfilePatch {
        banner: Some(ImageChange::Set { file }),
        ..ProfilePatch::default()
    });
    let (result, ()) = tokio::join!(update, async {
        tokio::task::yield_now().await;
        let upload = rig.core.profile_edit().upload.unwrap();
        assert_eq!(upload.image, ProfileImage::Banner);
        assert_eq!(upload.upload.sent_bytes, 10);
        hold.send(()).unwrap();
    });
    result.unwrap();
}

#[tokio::test]
async fn an_edit_answered_after_sign_out_changes_nothing() {
    let rig = Rig::new().signed_in().await;
    let hold = rig.backend.w3.hold("update_profile");
    rig.backend
        .w3
        .answer("update_profile", profile_json("Late", None, None));
    let update = rig.core.update_profile(edit(Some("Late"), None));
    let (result, ()) = tokio::join!(update, async {
        tokio::task::yield_now().await;
        rig.core.sign_out().await.unwrap();
        hold.send(()).unwrap();
    });
    assert!(result.is_err());
    assert_eq!(rig.core.profile(ME.into()).profile, None);
    assert!(!rig.core.profile_edit().saving);
}

#[tokio::test]
async fn another_users_profile_loads_and_tells_failed_from_loading() {
    let rig = Rig::new().signed_in().await;
    let view = rig.core.profile("ann".into());
    assert_eq!(view.state, LoadState::Loading);
    rig.core.run_until_idle().await;
    let view = rig.core.profile("ann".into());
    assert_eq!(view.state, LoadState::Ready);
    let profile = view.profile.unwrap();
    assert!(!profile.is_me);
    assert_eq!(profile.user.username, "ann");
    assert!(rig.events.take().iter().any(|event| matches!(
        event,
        CoreEvent::ViewChanged { view: ViewKey::Profile { user_id } } if user_id == "ann"
    )));
}

// --- Sessions ---

#[tokio::test]
async fn revoking_a_session_shows_it_busy_then_gone_and_refuses_this_one() {
    let rig = Rig::new().signed_in().await;
    rig.backend.w3.answer(
        "sessions",
        json!([
            session_json(SESSION_A, true, "2026-11-10T00:00:00Z"),
            session_json(SESSION_B, false, "2026-11-11T00:00:00Z")
        ]),
    );
    assert_eq!(rig.core.sessions().state, LoadState::Loading);
    rig.core.run_until_idle().await;
    let view = rig.core.sessions();
    assert_eq!(view.sessions.len(), 2);
    assert!(view.sessions[0].is_current, "this device comes first");

    assert!(rig.core.revoke_session(SESSION_A.into()).await.is_err());
    assert_eq!(rig.backend.w3.count("revoke"), 0);

    let hold = rig.backend.w3.hold("revoke");
    rig.backend.w3.answer(
        "revoke",
        json!({ "message": "Session revoked successfully" }),
    );
    let revoke = rig.core.revoke_session(SESSION_B.into());
    let (result, ()) = tokio::join!(revoke, async {
        tokio::task::yield_now().await;
        let row = rig
            .core
            .sessions()
            .sessions
            .into_iter()
            .find(|row| row.id == SESSION_B);
        assert!(row.unwrap().busy);
        rig.backend.w3.answer(
            "sessions",
            json!([session_json(SESSION_A, true, "2026-11-10T00:00:00Z")]),
        );
        hold.send(()).unwrap();
    });
    result.unwrap();
    assert_eq!(rig.core.sessions().sessions.len(), 1);
    rig.core.run_until_idle().await;
    assert_eq!(
        rig.backend.w3.count("sessions"),
        2,
        "read again after the revoke"
    );
}

#[tokio::test]
async fn revoke_others_keeps_this_session_even_when_the_server_refuses() {
    let rig = Rig::new().signed_in().await;
    rig.backend.w3.answer(
        "sessions",
        json!([
            session_json(SESSION_A, true, "2026-11-10T00:00:00Z"),
            session_json(SESSION_B, false, "2026-11-11T00:00:00Z")
        ]),
    );
    rig.core.sessions();
    rig.core.run_until_idle().await;
    rig.backend
        .w3
        .fail_next("revoke_others", error(401, "UNAUTHENTICATED"));
    assert!(rig.core.revoke_other_sessions().await.is_err());
    assert!(
        matches!(rig.core.session(), SessionState::SignedIn { .. }),
        "a 401 here says the server couldn't tell which session asked, not that this one ended"
    );
    rig.backend.w3.answer(
        "revoke_others",
        json!({ "revokedCount": 1, "message": "Revoked 1 session" }),
    );
    assert_eq!(rig.core.revoke_other_sessions().await.unwrap(), 1);
    let view = rig.core.sessions();
    assert_eq!(view.sessions.len(), 1);
    assert!(view.sessions[0].is_current);
    assert!(!view.revoking_others);
}

#[tokio::test]
async fn a_desktop_sign_in_warns_and_reads_the_sessions_again() {
    let rig = Rig::new().signed_in().await;
    rig.backend.w3.answer("sessions", json!([]));
    rig.core.sessions();
    rig.core.run_until_idle().await;
    rig.events.take();
    rig.core.ingest(event(
        "desktopSignIn",
        json!({ "ipAddress": "10.1.2.3", "signedInAt": "2026-11-11T10:00:00Z" }),
    ));
    rig.core.run_until_idle().await;
    let events = rig.events.take();
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::DesktopSignedIn { ip_address: Some(ip), .. } if ip == "10.1.2.3"
    )));
    assert_eq!(rig.backend.w3.count("sessions"), 2);
}

#[tokio::test]
async fn sessions_older_than_the_stale_limit_are_read_again_when_shown() {
    let rig = Rig::new().signed_in().await;
    rig.backend.w3.answer("sessions", json!([]));
    rig.core.sessions();
    rig.core.run_until_idle().await;
    rig.core.sessions();
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w3.count("sessions"), 1);
    rig.clock
        .advance(semaphore_core::commands::account::SESSIONS_STALE_MS + 1);
    rig.core.sessions();
    rig.core.run_until_idle().await;
    assert_eq!(rig.backend.w3.count("sessions"), 2);
}

// --- Appearance ---

#[tokio::test]
async fn appearance_is_read_at_sign_in_and_a_refused_change_goes_back_alone() {
    let rig = Rig::new().signed_in().await;
    assert_eq!(rig.backend.w3.count("appearance"), 1);
    let view = rig.core.appearance();
    assert_eq!(view.state, LoadState::Ready);
    assert_eq!(view.appearance.mode, ThemeMode::Dark);

    let hold = rig.backend.w3.hold("update_appearance");
    let first = rig.core.update_appearance(AppearancePatch {
        mode: Some(ThemeMode::Light),
        ..AppearancePatch::default()
    });
    let (first_result, ()) = tokio::join!(first, async {
        tokio::task::yield_now().await;
        assert_eq!(rig.core.appearance().appearance.mode, ThemeMode::Light);
        rig.backend.w3.answer(
            "update_appearance",
            appearance_json("dark", "rose", "vibrant"),
        );
        let second = rig.core.update_appearance(AppearancePatch {
            accent: Some(AccentColor::Rose),
            intensity: Some(ThemeIntensity::Vibrant),
            ..AppearancePatch::default()
        });
        let (second_result, ()) = tokio::join!(second, async {
            tokio::task::yield_now().await;
            let shown = rig.core.appearance().appearance;
            assert_eq!(
                (shown.mode, shown.accent),
                (ThemeMode::Light, AccentColor::Rose)
            );
            rig.backend
                .w3
                .fail_next("update_appearance", error(400, "VALIDATION"));
            hold.send(()).unwrap();
        });
        second_result.unwrap();
    });
    assert!(first_result.is_err());
    let shown = rig.core.appearance().appearance;
    assert_eq!(shown.mode, ThemeMode::Dark);
    assert_eq!(shown.accent, AccentColor::Rose);
    assert_eq!(shown.intensity, ThemeIntensity::Vibrant);
    let sent: Vec<String> = rig.backend.w3.calls();
    assert!(
        sent.iter()
            .any(|call| call.contains("\"themeMode\":\"light\""))
    );
}

#[tokio::test]
async fn the_base_colour_is_parsed_and_falls_back_to_the_accent() {
    // What the server sends is the base the theme derives from.
    let rig = Rig::new();
    let mut served = appearance_json("dark", "rose", "minimal");
    served["baseColor"] = json!("#123456");
    rig.backend.w3.answer("appearance", served);
    let rig = rig.signed_in().await;
    assert!(rig.core.appearance().appearance.base_colour_settings);
    assert_eq!(
        rig.core.appearance().appearance.base,
        Rgb {
            r: 0x12,
            g: 0x34,
            b: 0x56
        }
    );

    // A server older than the field sends no base, and an unreadable one is no better: the
    // accent's own primary (rose) is the base either way.
    let mut malformed = appearance_json("dark", "rose", "minimal");
    malformed["baseColor"] = json!("pink");
    for served in [appearance_json("dark", "rose", "minimal"), malformed] {
        let rig = Rig::new();
        rig.backend.w3.answer("appearance", served);
        let rig = rig.signed_in().await;
        // No base colour served: the server stores neither it nor `matchSystem`.
        assert!(!rig.core.appearance().appearance.base_colour_settings);
        assert_eq!(
            rig.core.appearance().appearance.base,
            Rgb {
                r: 0xf4,
                g: 0x3f,
                b: 0x5e
            }
        );
    }
}

#[tokio::test]
async fn an_appearance_patch_sends_a_base_with_its_nearest_accent() {
    let rig = Rig::new().signed_in().await;
    rig.backend.w3.answer(
        "update_appearance",
        appearance_json("dark", "rose", "minimal"),
    );
    fn sent(rig: &Rig) -> Value {
        let call = rig
            .backend
            .w3
            .calls()
            .into_iter()
            .rev()
            .find(|call| call.starts_with("update_appearance "))
            .expect("a PATCH was sent");
        serde_json::from_str(call.trim_start_matches("update_appearance "))
            .expect("the body is JSON")
    }

    // A base goes with its nearest accent, never the patch's own: a server with the base colour
    // derives the accent from the base (ignoring the one beside it), and an older server, which
    // drops `baseColor`, takes the accent, so the pick lands there too.
    let base = Rgb {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    };
    rig.core
        .update_appearance(AppearancePatch {
            base: Some(base),
            accent: Some(AccentColor::Rose),
            ..AppearancePatch::default()
        })
        .await
        .unwrap();
    assert_eq!(
        sent(&rig),
        json!({ "baseColor": "#123456", "accentColor": AccentColor::nearest_to(base).name() })
    );
    // The default base goes with purple, the accent an older server shows for it.
    rig.core
        .update_appearance(AppearancePatch {
            base: Some(semaphore_core::model::DEFAULT_BASE),
            ..AppearancePatch::default()
        })
        .await
        .unwrap();
    assert_eq!(
        sent(&rig),
        json!({ "baseColor": "#8e75ff", "accentColor": "purple" })
    );

    // A named accent goes alone, as the accent picker sends it.
    rig.core
        .update_appearance(AppearancePatch {
            accent: Some(AccentColor::Rose),
            ..AppearancePatch::default()
        })
        .await
        .unwrap();
    assert_eq!(sent(&rig), json!({ "accentColor": "rose" }));

    // Neither: no colour field at all.
    rig.core
        .update_appearance(AppearancePatch {
            mode: Some(ThemeMode::Light),
            ..AppearancePatch::default()
        })
        .await
        .unwrap();
    assert_eq!(sent(&rig), json!({ "themeMode": "light" }));
}

#[tokio::test]
async fn the_remote_content_switch_is_read_saved_and_rolled_back() {
    // Read: the server's answer is the Privacy switch's value.
    let rig = Rig::new();
    let mut served = appearance_json("dark", "teal", "minimal");
    served["loadRemoteContent"] = json!(false);
    rig.backend.w3.answer("appearance", served);
    let rig = rig.signed_in().await;
    let view = rig.core.privacy();
    assert_eq!(view.state, LoadState::Ready);
    assert!(!view.load_remote_content);
    assert!(!view.saving && !view.save_failed);

    fn sent(rig: &Rig) -> Value {
        let call = rig
            .backend
            .w3
            .calls()
            .into_iter()
            .rev()
            .find(|call| call.starts_with("update_appearance "))
            .expect("a PATCH was sent");
        serde_json::from_str(call.trim_start_matches("update_appearance "))
            .expect("the body is JSON")
    }

    // Saved with nothing else, and shown at once while the answer is on its way.
    let hold = rig.backend.w3.hold("update_appearance");
    let pending = rig.core.update_appearance(AppearancePatch {
        load_remote_content: Some(true),
        ..AppearancePatch::default()
    });
    let (result, ()) = tokio::join!(pending, async {
        tokio::task::yield_now().await;
        let shown = rig.core.privacy();
        assert!(shown.load_remote_content, "the switch moves at once");
        assert!(shown.saving, "and says it is saving");
        assert_eq!(sent(&rig), json!({ "loadRemoteContent": true }));
        let mut answer = appearance_json("dark", "teal", "minimal");
        answer["loadRemoteContent"] = json!(true);
        rig.backend.w3.answer("update_appearance", answer);
        hold.send(()).unwrap();
    });
    result.expect("the server accepts it");
    let view = rig.core.privacy();
    assert!(view.load_remote_content);
    assert!(!view.saving && !view.save_failed);

    // A refused "off" fails closed: the switch stays off, held for the session though the
    // server still says on, and the failure is shown until the next try.
    let hold = rig.backend.w3.hold("update_appearance");
    let pending = rig.core.update_appearance(AppearancePatch {
        load_remote_content: Some(false),
        ..AppearancePatch::default()
    });
    let (result, ()) = tokio::join!(pending, async {
        tokio::task::yield_now().await;
        assert!(!rig.core.privacy().load_remote_content);
        rig.backend
            .w3
            .fail_next("update_appearance", error(400, "VALIDATION"));
        hold.send(()).unwrap();
    });
    assert!(result.is_err());
    let view = rig.core.privacy();
    assert!(!view.load_remote_content, "a refused off stays off");
    assert!(view.held_off);
    assert!(!view.saving);
    assert!(view.save_failed);
    assert!(
        !rig.core.appearance().appearance.load_remote_content,
        "the appearance the host gates on says off too"
    );

    // A refused "on" while held keeps it off.
    rig.backend
        .w3
        .fail_next("update_appearance", error(400, "VALIDATION"));
    let refused_on = rig
        .core
        .update_appearance(AppearancePatch {
            load_remote_content: Some(true),
            ..AppearancePatch::default()
        })
        .await;
    assert!(refused_on.is_err());
    assert!(!rig.core.privacy().load_remote_content);
    assert!(rig.core.privacy().held_off);

    // The next try clears the failure and the hold once it saves.
    rig.backend.w3.answer(
        "update_appearance",
        appearance_json("dark", "teal", "minimal"),
    );
    rig.core
        .update_appearance(AppearancePatch {
            load_remote_content: Some(false),
            ..AppearancePatch::default()
        })
        .await
        .expect("the server accepts it");
    assert!(!rig.core.privacy().save_failed);
    assert!(!rig.core.privacy().held_off);
}

#[tokio::test]
async fn a_theme_answer_never_undoes_a_privacy_save_sent_before_it() {
    // The privacy "off" goes out first, then a theme change. The server handles the theme first
    // (answering with the old "on") and the privacy save after it. The theme's answer arrives
    // first and the privacy answer last: "off" is what stays.
    let mut on = appearance_json("dark", "teal", "minimal");
    on["loadRemoteContent"] = json!(true);
    let rig = Rig::new();
    rig.backend.w3.answer("appearance", on.clone());
    let rig = rig.signed_in().await;
    let hold = rig.backend.w3.hold("update_appearance");
    let privacy = rig.core.update_appearance(AppearancePatch {
        load_remote_content: Some(false),
        ..AppearancePatch::default()
    });
    let (privacy_result, ()) = tokio::join!(privacy, async {
        tokio::task::yield_now().await;
        let mut light = on.clone();
        light["themeMode"] = json!("light");
        rig.backend.w3.answer("update_appearance", light);
        rig.core
            .update_appearance(AppearancePatch {
                mode: Some(ThemeMode::Light),
                ..AppearancePatch::default()
            })
            .await
            .expect("the theme saves");
        assert!(
            !rig.core.privacy().load_remote_content,
            "the theme's answer doesn't undo the privacy save on its way"
        );
        let mut off = appearance_json("light", "teal", "minimal");
        off["loadRemoteContent"] = json!(false);
        rig.backend.w3.answer("update_appearance", off);
        hold.send(()).unwrap();
    });
    privacy_result.expect("the privacy save lands");
    assert!(!rig.core.privacy().load_remote_content, "off stays");
    assert!(!rig.core.appearance().appearance.load_remote_content);
    assert_eq!(rig.core.appearance().appearance.mode, ThemeMode::Light);

    // And the reverse: a privacy answer first, then a theme answer that still carries the old
    // value. The theme's answer leaves the privacy field alone.
    let mut stale = appearance_json("dark", "teal", "minimal");
    stale["loadRemoteContent"] = json!(true);
    rig.backend.w3.answer("update_appearance", stale);
    rig.core
        .update_appearance(AppearancePatch {
            mode: Some(ThemeMode::Dark),
            ..AppearancePatch::default()
        })
        .await
        .expect("the theme saves");
    assert!(!rig.core.privacy().load_remote_content);
    assert_eq!(rig.core.appearance().appearance.mode, ThemeMode::Dark);
}

#[tokio::test]
async fn a_refused_on_goes_back_to_off() {
    let rig = Rig::new();
    let mut served = appearance_json("dark", "teal", "minimal");
    served["loadRemoteContent"] = json!(false);
    rig.backend.w3.answer("appearance", served);
    let rig = rig.signed_in().await;
    rig.backend
        .w3
        .fail_next("update_appearance", error(400, "VALIDATION"));
    let result = rig
        .core
        .update_appearance(AppearancePatch {
            load_remote_content: Some(true),
            ..AppearancePatch::default()
        })
        .await;
    assert!(result.is_err());
    let view = rig.core.privacy();
    assert!(!view.load_remote_content, "back to the server's off");
    assert!(view.save_failed && !view.held_off);
}

#[tokio::test]
async fn a_server_without_the_remote_content_setting_is_never_sent_it() {
    // The field came with the switch (v0.11.0); an older server sends none and drops it from an
    // update. Core says so, so the host keeps the switch on the device, and never sends it.
    let rig = Rig::new();
    rig.backend
        .w3
        .answer("appearance", appearance_json("dark", "teal", "minimal"));
    let rig = rig.signed_in().await;
    assert!(!rig.core.appearance().appearance.remote_content_setting);
    assert!(!rig.core.privacy().synced);
    let updates = |rig: &Rig| {
        rig.backend
            .w3
            .calls()
            .into_iter()
            .filter(|call| call.starts_with("update_appearance "))
            .collect::<Vec<_>>()
    };
    rig.core
        .update_appearance(AppearancePatch {
            load_remote_content: Some(false),
            ..AppearancePatch::default()
        })
        .await
        .expect("nothing to send");
    assert!(updates(&rig).is_empty(), "the switch alone sends nothing");

    // Beside another change, that change goes and the switch doesn't.
    rig.backend.w3.answer(
        "update_appearance",
        appearance_json("light", "teal", "minimal"),
    );
    rig.core
        .update_appearance(AppearancePatch {
            mode: Some(ThemeMode::Light),
            load_remote_content: Some(false),
            ..AppearancePatch::default()
        })
        .await
        .expect("the server accepts it");
    let sent = updates(&rig);
    assert_eq!(sent.len(), 1);
    let body: Value =
        serde_json::from_str(sent[0].trim_start_matches("update_appearance ")).unwrap();
    assert_eq!(body, json!({ "themeMode": "light" }));
    assert!(!rig.core.privacy().held_off);
}

#[tokio::test]
async fn the_remote_content_switch_is_off_until_the_settings_are_read() {
    // Before the server's answer (and after a failed read) the switch reads off, whatever the
    // server's default: nothing from another site loads on a guess.
    let rig = Rig::new();
    rig.backend
        .w3
        .fail_next("appearance", error(403, "FORBIDDEN"));
    let rig = rig.signed_in().await;
    let view = rig.core.privacy();
    assert!(!view.load_remote_content);
    assert!(view.state != LoadState::Ready);
}

#[tokio::test]
async fn an_appearance_change_shows_its_colour_pair_before_the_server_answers() {
    // The server keeps the pair in step; while its answer is on its way the overlay does the same,
    // so the theme never shows an accent beside a base colour that does not belong to it.
    let rig = Rig::new().signed_in().await;
    async fn shown_while_pending(rig: &Rig, patch: AppearancePatch) -> Appearance {
        let hold = rig.backend.w3.hold("update_appearance");
        let pending = rig.core.update_appearance(patch);
        let (result, shown) = tokio::join!(pending, async {
            tokio::task::yield_now().await;
            let shown = rig.core.appearance().appearance;
            hold.send(()).unwrap();
            shown
        });
        result.unwrap();
        shown
    }

    let rgb = |hex: &str| Rgb::parse(hex).expect("`#rrggbb`");
    // Each answer is the pair the server would store for its request.
    let answer = |accent: &str, base: &str| {
        let mut value = appearance_json("dark", accent, "minimal");
        value["baseColor"] = json!(base);
        value
    };

    // A named accent derives its primary as the base, as the server will.
    rig.backend
        .w3
        .answer("update_appearance", answer("rose", "#f43f5e"));
    let shown = shown_while_pending(
        &rig,
        AppearancePatch {
            accent: Some(AccentColor::Rose),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(shown.accent, AccentColor::Rose);
    assert_eq!(shown.base, rgb("#f43f5e"));

    // A base colour derives the nearest accent, as the server will.
    rig.backend
        .w3
        .answer("update_appearance", answer("amber", "#ff9a6b"));
    let shown = shown_while_pending(
        &rig,
        AppearancePatch {
            base: Some(rgb("#ff9a6b")),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(shown.base, rgb("#ff9a6b"));
    assert_eq!(shown.accent, AccentColor::Amber);

    // An accent beside a base never reaches the server, so the base's accent is the one shown.
    let custom = rgb("#123456");
    let derived = AccentColor::nearest_to(custom);
    assert_ne!(derived, AccentColor::Rose);
    rig.backend
        .w3
        .answer("update_appearance", answer(derived.name(), "#123456"));
    let shown = shown_while_pending(
        &rig,
        AppearancePatch {
            base: Some(custom),
            accent: Some(AccentColor::Rose),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(shown.base, custom);
    assert_eq!(shown.accent, derived);

    // An accent equal to the stored one changes nothing: an older client's echo must not reset a
    // custom base colour, as on the server.
    rig.backend
        .w3
        .answer("update_appearance", answer(derived.name(), "#123456"));
    let shown = shown_while_pending(
        &rig,
        AppearancePatch {
            accent: Some(derived),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(shown.base, custom);
    assert_eq!(shown.accent, derived);
}

// --- Creating a community, instance permissions ---
fn created() -> Value {
    json!({ "id": COMMUNITY, "name": "New", "description": null, "avatar": null, "banner": null,
            "createdAt": "2026-11-11T00:00:00Z" })
}

#[tokio::test]
async fn a_created_community_is_listed_at_once_and_once() {
    let mut rig = Rig::new().signed_in().await;
    rig.core.communities();
    rig.settle().await;
    rig.backend.w3.answer("create_community", created());
    let made = rig
        .core
        .create_community(NewCommunity {
            name: " New ".into(),
            description: None,
        })
        .await
        .unwrap();
    assert_eq!(made.id, COMMUNITY);
    assert!(
        rig.backend
            .w3
            .calls()
            .contains(&"create_community New".to_owned())
    );
    let ids: Vec<String> = rig
        .core
        .communities()
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(
        ids.iter().filter(|id| *id == COMMUNITY).count(),
        1,
        "{ids:?}"
    );

    // The event first, then the reply: still once.
    let hold = rig.backend.w3.hold("create_community");
    let create = rig.core.create_community(NewCommunity {
        name: "New".into(),
        description: Some("d".into()),
    });
    let (result, ()) = tokio::join!(create, async {
        tokio::task::yield_now().await;
        rig.core.ingest(event(
            "memberAddedToCommunity",
            json!({ "communityId": COMMUNITY, "userId": ME }),
        ));
        hold.send(()).unwrap();
    });
    result.unwrap();
    let ids: Vec<String> = rig
        .core
        .communities()
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert!(
        ids.iter().filter(|id| *id == COMMUNITY).count() <= 1,
        "{ids:?}"
    );
}

fn roles(actions: &[&str]) -> Value {
    json!({ "resourceType": "INSTANCE", "userId": ME, "resourceId": null, "roles": [{
        "id": "r", "name": "Member", "position": 1, "isDefault": true, "actions": actions,
        "createdAt": "2026-09-22T18:00:00.000Z",
    }]})
}

#[tokio::test]
async fn creating_communities_is_allowed_by_an_instance_role_or_ownership() {
    let rig = Rig::new().signed_in().await;
    rig.backend
        .w3
        .answer("instance_roles", roles(&["READ_MESSAGE"]));
    let view = rig.core.instance_permissions();
    assert_eq!(view.state, LoadState::Loading);
    assert!(!view.can_create_community);
    rig.core.run_until_idle().await;
    let view = rig.core.instance_permissions();
    assert_eq!(view.state, LoadState::Ready);
    assert!(!view.can_create_community);

    let rig = Rig::new().signed_in().await;
    rig.backend
        .w3
        .answer("instance_roles", roles(&["CREATE_COMMUNITY"]));
    rig.core.instance_permissions();
    rig.core.run_until_idle().await;
    assert!(rig.core.instance_permissions().can_create_community);

    let rig = Rig::new().signed_in().await;
    rig.backend
        .w3
        .fail_next("instance_roles", error(500, "INTERNAL"));
    rig.core.instance_permissions();
    rig.core.run_until_idle().await;
    assert!(matches!(
        rig.core.instance_permissions().state,
        LoadState::Failed { .. }
    ));

    let rig = Rig::new();
    let mut owner = user_json(ME);
    owner["role"] = json!("OWNER");
    rig.backend.w3.answer("profile", owner);
    let rig = rig.signed_in().await;
    let view = rig.core.instance_permissions();
    assert!(view.can_create_community);
    assert_eq!(rig.backend.w3.count("instance_roles"), 0);
}

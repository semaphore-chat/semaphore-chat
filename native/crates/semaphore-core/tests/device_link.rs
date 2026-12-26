//! Signing in with a code, both halves, against a scripted backend: every step, every refusal,
//! and leaving at each one. Time is tokio's paused clock, so the 2 s waits take none.

mod common;

use common::*;
use semaphore_core::backend::BackendError;
use semaphore_core::model::{
    CodeSignInFailure, CodeSignInStep, SessionState, ShowCodeStep, ViewKey,
};
use semaphore_core::wording;
use semaphore_core::{Core, CoreEvent};
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};
use std::time::Duration;

const SECRET: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJ012-_89";
const CODE: &str = "ZZZZZZZZZZyyyyyyyyyyxxxxxxxxxxwwwwwwwwwwvvv";
const SERVER: &str = "https://chat.example.com";

fn link(server: &str) -> String {
    format!("{server}/#/link?v=1&s={SECRET}")
}

fn settings(link: Option<bool>) -> Value {
    let mut settings = json!({
        "name": "Test", "registrationMode": "OPEN", "maxFileSizeBytes": 1000,
        "gifSearchEnabled": false, "appBrowserLogin": false,
        "attachmentTypeCaps": { "imageBytes": 1, "videoBytes": 1, "audioBytes": 1, "documentBytes": 1 },
        "maxMessageLength": 4000, "passwordResetEnabled": true, "desktopBrowserLogin": true,
        "apiLevel": 1,
    });
    if let Some(on) = link {
        settings["deviceLinkSignIn"] = json!(on);
    }
    settings
}

fn methods(password: bool, passwords_on: bool, linked: bool) -> Value {
    json!({
        "hasPassword": password, "passwordSignIn": passwords_on,
        "provider": linked.then(|| json!({ "buttonText": "SSO", "linked": true, "label": null })),
    })
}

fn started(server_url: Option<&str>) -> Value {
    json!({
        "id": "link-1", "secret": SECRET, "userCode": "KXRTWMPB",
        "serverUrl": server_url, "expiresInSeconds": 300,
    })
}

fn status(status: &str) -> Value {
    let claimed = status != "waiting";
    json!({
        "status": status,
        "device": claimed.then(|| json!({ "name": "Pixel 8", "clientType": "mobile" })),
        "digits": claimed.then_some("482913"),
        "expiresInSeconds": 120,
    })
}

fn claimed() -> Value {
    json!({ "code": CODE, "digits": "482913", "expiresInSeconds": 120 })
}

fn coded(status: u16, code: ErrorCode) -> BackendError {
    api_error(status, code, "from the server")
}

fn offline() -> BackendError {
    unparsed_error(0, "no answer")
}

/// A rig whose driver runs beside the test.
struct Flow {
    rig: Rig,
    driver: tokio::task::JoinHandle<()>,
}

impl Drop for Flow {
    fn drop(&mut self) {
        self.rig.core.shutdown();
        self.driver.abort();
    }
}

async fn settle() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

/// One wait between two polls goes by.
async fn tick() {
    tokio::time::sleep(Duration::from_millis(2_001)).await;
    settle().await;
}

impl Flow {
    fn new(rig: Rig) -> Self {
        let core = rig.core.clone();
        let driver = tokio::spawn(async move { core.drive().await });
        Self { rig, driver }
    }

    fn core(&self) -> &Core {
        &self.rig.core
    }

    fn count(&self, op: &str) -> usize {
        self.rig.backend.w3.count(op)
    }

    fn answer(&self, op: &'static str, value: Value) {
        self.rig.backend.w3.answer(op, value);
    }

    fn show(&self) -> ShowCodeStep {
        self.core().show_code().step
    }

    fn join(&self) -> CodeSignInStep {
        self.core().code_sign_in().step
    }

    // ----- the signed-in device --------------------------------------------------------------

    async fn signed_in() -> Self {
        let rig = Rig::new().signed_in().await;
        let flow = Self::new(rig);
        flow.answer("public_settings", settings(Some(true)));
        flow.answer("sign_in_methods", methods(true, true, false));
        flow.answer("link_start", started(Some(SERVER)));
        flow.answer("link_status", status("waiting"));
        flow.answer("link_approve", Value::Null);
        flow.answer("link_refuse", Value::Null);
        settle().await;
        flow
    }

    async fn waiting() -> Self {
        let flow = Self::signed_in().await;
        flow.core().open_show_code().await.unwrap();
        flow.core().prove_with_password("pw".into()).await.unwrap();
        settle().await;
        assert!(
            matches!(flow.show(), ShowCodeStep::Waiting { .. }),
            "{:?}",
            flow.show()
        );
        flow
    }

    async fn scanned() -> Self {
        let flow = Self::waiting().await;
        flow.answer("link_status", status("scanned"));
        tick().await;
        assert!(
            matches!(flow.show(), ShowCodeStep::Scanned { .. }),
            "{:?}",
            flow.show()
        );
        flow
    }

    async fn approving() -> Self {
        let flow = Self::scanned().await;
        flow.core().approve_show_code().await.unwrap();
        assert!(matches!(flow.show(), ShowCodeStep::Approving { .. }));
        flow
    }

    // ----- the new device --------------------------------------------------------------------

    fn signed_out() -> Self {
        let flow = Self::new(Rig::new());
        flow.answer("public_settings", settings(Some(true)));
        flow.answer("link_claim", claimed());
        flow.answer("link_poll", json!({ "status": "waiting" }));
        flow.answer("redeem", json!({ "accessToken": "token" }));
        flow
    }

    async fn scan(&self) {
        self.core().scan_sign_in_code(link(SERVER)).unwrap();
        settle().await;
    }

    async fn joining() -> Self {
        let flow = Self::signed_out();
        flow.scan().await;
        assert!(
            matches!(flow.join(), CodeSignInStep::Waiting { .. }),
            "{:?}",
            flow.join()
        );
        flow
    }

    fn failed(&self) -> CodeSignInFailure {
        match self.join() {
            CodeSignInStep::Failed { failure, .. } => failure,
            other => panic!("not failed: {other:?}"),
        }
    }
}

// ===== the signed-in device =====================================================================

#[tokio::test(start_paused = true)]
async fn a_server_with_the_feature_off_or_without_it_never_asks_for_a_password() {
    for offered in [Some(false), None] {
        let flow = Flow::signed_in().await;
        flow.answer("public_settings", settings(offered));
        flow.core().open_show_code().await.unwrap();
        assert_eq!(flow.show(), ShowCodeStep::Off, "{offered:?}");
        assert_eq!(flow.core().show_code().body, wording::CODE_OFF);
        assert_eq!(flow.count("sign_in_methods"), 0);
        flow.core().prove_with_password("pw".into()).await.unwrap();
        assert_eq!(flow.count("link_start"), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn the_ways_to_prove_it_follow_the_account() {
    let cases = [
        ((true, true, false), Some((true, false))),
        ((true, true, true), Some((true, true))),
        ((false, true, true), Some((false, true))),
        ((true, false, true), Some((false, true))),
        ((false, true, false), None),
        ((true, false, false), None),
    ];
    for ((password, on, linked), expected) in cases {
        let flow = Flow::signed_in().await;
        flow.answer("sign_in_methods", methods(password, on, linked));
        flow.core().open_show_code().await.unwrap();
        match (flow.show(), expected) {
            (
                ShowCodeStep::Prove {
                    password,
                    browser_url,
                    busy: false,
                },
                Some((field, button)),
            ) => {
                assert_eq!(password, field);
                assert_eq!(
                    browser_url.as_deref(),
                    button.then_some("http://server/#/settings/sessions")
                );
            }
            (ShowCodeStep::NoWayToProve, None) => {
                let expected = if on {
                    wording::SHOW_CODE_NO_PROOF
                } else {
                    wording::SHOW_CODE_NO_PROOF_PASSWORDS_OFF
                };
                assert_eq!(flow.core().show_code().body, expected);
            }
            other => panic!("{password} {on} {linked}: {other:?}"),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_check_that_cannot_reach_the_server_says_so_and_can_be_tried_again() {
    let flow = Flow::signed_in().await;
    flow.rig.backend.w3.fail_next("public_settings", offline());
    flow.core().open_show_code().await.unwrap();
    assert_eq!(flow.show(), ShowCodeStep::CheckFailed);
    assert!(flow.core().show_code().alert.is_some());
    flow.core().open_show_code().await.unwrap();
    assert!(matches!(flow.show(), ShowCodeStep::Prove { .. }));
}

#[tokio::test(start_paused = true)]
async fn a_refused_password_stays_on_the_field_with_the_reason() {
    let cases = [
        (coded(403, ErrorCode::Forbidden), wording::WRONG_PASSWORD),
        (coded(429, ErrorCode::RateLimited), wording::TOO_MANY_TRIES),
        (offline(), wording::SHOW_CODE_UNREACHABLE),
    ];
    for (error, alert) in cases {
        let flow = Flow::signed_in().await;
        flow.core().open_show_code().await.unwrap();
        flow.rig.backend.w3.fail_next("link_start", error);
        flow.core().prove_with_password("no".into()).await.unwrap();
        assert!(matches!(
            flow.show(),
            ShowCodeStep::Prove { busy: false, .. }
        ));
        assert_eq!(flow.core().show_code().alert.as_deref(), Some(alert));
    }
    let flow = Flow::signed_in().await;
    flow.core().open_show_code().await.unwrap();
    // Longer than the server takes: refused here.
    flow.core()
        .prove_with_password("x".repeat(129))
        .await
        .unwrap();
    assert_eq!(flow.count("link_start"), 0);
    assert!(flow.core().show_code().alert.is_some());
}

#[tokio::test(start_paused = true)]
async fn switched_off_between_the_dialog_and_the_password_says_so() {
    let flow = Flow::signed_in().await;
    flow.core().open_show_code().await.unwrap();
    flow.rig
        .backend
        .w3
        .fail_next("link_start", coded(403, ErrorCode::DeviceLinkOff));
    flow.core().prove_with_password("pw".into()).await.unwrap();
    assert_eq!(flow.show(), ShowCodeStep::Off);
    assert_eq!(flow.core().show_code().body, wording::SHOW_CODE_JUST_OFF);
}

#[tokio::test(start_paused = true)]
async fn the_code_holds_the_address_and_secret_and_debug_shows_neither() {
    let flow = Flow::waiting().await;
    let ShowCodeStep::Waiting { code } = flow.show() else {
        unreachable!()
    };
    assert_eq!(code.qr_text.text(), link(SERVER));
    assert_eq!(code.letters.text(), "KXRT-WMPB");
    assert_eq!(code.server, "chat.example.com");
    assert_eq!(
        code.qr_label.text(),
        "Code for your phone. You can type KXRT-WMPB instead."
    );
    let debug = format!("{:?} {:?}", flow.core().show_code(), flow.rig.events.take());
    for secret in [SECRET, "KXRT", "WMPB"] {
        assert!(!debug.contains(secret), "{debug}");
    }
}

#[tokio::test(start_paused = true)]
async fn without_a_public_address_the_code_names_the_one_in_use() {
    let flow = Flow::signed_in().await;
    flow.answer("link_start", started(None));
    flow.core().open_show_code().await.unwrap();
    flow.core().prove_with_password("pw".into()).await.unwrap();
    let ShowCodeStep::Waiting { code } = flow.show() else {
        panic!("{:?}", flow.show())
    };
    assert_eq!(code.qr_text.text(), link("http://server"));
    assert_eq!(code.server, "http://server");
}

#[tokio::test(start_paused = true)]
async fn an_address_only_this_computer_reaches_shows_no_code_and_leaves_none_open() {
    for address in [
        "http://localhost:3000",
        "http://127.0.0.1",
        "https://[::1]:8443",
        "http://0.0.0.0",
        "http://app.localhost",
    ] {
        let flow = Flow::signed_in().await;
        flow.answer("link_start", started(Some(address)));
        flow.core().open_show_code().await.unwrap();
        flow.core().prove_with_password("pw".into()).await.unwrap();
        assert_eq!(flow.show(), ShowCodeStep::LocalAddress, "{address}");
        assert_eq!(flow.count("link_refuse"), 1);
        tick().await;
        assert_eq!(flow.count("link_status"), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn the_whole_way_waiting_scanned_approved_done() {
    let flow = Flow::scanned().await;
    let ShowCodeStep::Scanned {
        device_name,
        digits,
    } = flow.show()
    else {
        unreachable!()
    };
    assert_eq!(
        (device_name.as_str(), digits.text()),
        ("Pixel 8", "482 913")
    );
    assert!(
        flow.core()
            .show_code()
            .body
            .contains("Pixel 8 wants to sign in as you.")
    );
    flow.core().approve_show_code().await.unwrap();
    assert!(matches!(flow.show(), ShowCodeStep::Approving { .. }));
    assert_eq!(
        flow.rig.backend.w3.calls().last().unwrap(),
        "link_approve link-1"
    );
    flow.answer("link_status", status("done"));
    tick().await;
    assert_eq!(flow.show(), ShowCodeStep::Done);
    assert_eq!(
        flow.core().show_code().body,
        wording::device_signed_in("Pixel 8")
    );
    let asked = flow.count("link_status");
    tick().await;
    tick().await;
    assert_eq!(flow.count("link_status"), asked, "done is the end of it");
}

#[tokio::test(start_paused = true)]
async fn approve_counts_only_once_and_only_for_a_scanned_code() {
    let flow = Flow::waiting().await;
    flow.core().approve_show_code().await.unwrap();
    assert_eq!(flow.count("link_approve"), 0);
    let flow = Flow::approving().await;
    flow.core().approve_show_code().await.unwrap();
    assert_eq!(flow.count("link_approve"), 1);
}

#[tokio::test(start_paused = true)]
async fn an_answer_from_before_the_approval_does_not_bring_the_question_back() {
    let flow = Flow::approving().await;
    flow.answer("link_status", status("scanned"));
    tick().await;
    assert!(matches!(flow.show(), ShowCodeStep::Approving { .. }));
}

#[tokio::test(start_paused = true)]
async fn a_code_that_ran_out_says_so_and_a_new_one_asks_for_the_password_again() {
    for flow in [Flow::waiting().await, Flow::scanned().await] {
        flow.rig
            .backend
            .w3
            .fail_next("link_status", coded(404, ErrorCode::DeviceLinkExpired));
        tick().await;
        assert_eq!(flow.show(), ShowCodeStep::Expired);
        flow.core().open_show_code().await.unwrap();
        assert!(matches!(flow.show(), ShowCodeStep::Prove { .. }));
    }
}

#[tokio::test(start_paused = true)]
async fn an_approved_device_that_never_finishes_says_the_phone_did_not_finish() {
    let flow = Flow::approving().await;
    flow.rig
        .backend
        .w3
        .fail_next("link_status", coded(404, ErrorCode::DeviceLinkExpired));
    tick().await;
    assert_eq!(flow.show(), ShowCodeStep::DeviceDidNotFinish);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_cannot_be_reached_is_asked_less_often_until_it_answers() {
    let flow = Flow::waiting().await;
    flow.rig.backend.w3.fail_always("link_status", offline());
    tick().await;
    assert_eq!(
        flow.core().show_code().alert.as_deref(),
        Some(wording::SHOW_CODE_OFFLINE)
    );
    assert!(matches!(flow.show(), ShowCodeStep::Waiting { .. }));
    let after_first = flow.count("link_status");
    // 60 s of failures: far fewer tries than one every 2 s.
    tokio::time::sleep(Duration::from_secs(60)).await;
    settle().await;
    let tries = flow.count("link_status") - after_first;
    assert!((1..=6).contains(&tries), "{tries}");
    flow.rig.backend.w3.always_errors.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_secs(31)).await;
    settle().await;
    assert_eq!(flow.core().show_code().alert, None);
}

#[tokio::test(start_paused = true)]
async fn an_old_copy_of_the_server_is_retried_and_an_expiry_passed_offline_ends() {
    let flow = Flow::waiting().await;
    flow.rig
        .backend
        .w3
        .fail_always("link_status", coded(404, ErrorCode::NotFound));
    tick().await;
    assert!(matches!(flow.show(), ShowCodeStep::Waiting { .. }));
    flow.rig.clock.advance(301_000);
    tokio::time::sleep(Duration::from_secs(31)).await;
    settle().await;
    assert_eq!(flow.show(), ShowCodeStep::Expired);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_asked_while_the_dialog_is_hidden_and_at_once_when_it_is_back() {
    let flow = Flow::waiting().await;
    flow.core().set_show_code_shown(false);
    tick().await;
    let asked = flow.count("link_status");
    tick().await;
    tick().await;
    assert_eq!(flow.count("link_status"), asked);
    flow.core().set_show_code_shown(true);
    settle().await;
    assert_eq!(flow.count("link_status"), asked + 1);
}

#[tokio::test(start_paused = true)]
async fn closing_closes_the_code_on_the_server_and_stops_asking() {
    for flow in [Flow::waiting().await, Flow::scanned().await] {
        flow.core().close_show_code().await.unwrap();
        assert_eq!(flow.show(), ShowCodeStep::Closed);
        assert_eq!(
            flow.rig.backend.w3.calls().last().unwrap(),
            "link_refuse link-1"
        );
        let asked = flow.count("link_status");
        tick().await;
        tick().await;
        assert_eq!(flow.count("link_status"), asked);
    }
}

#[tokio::test(start_paused = true)]
async fn a_status_answer_that_arrives_after_closing_changes_nothing() {
    let flow = Flow::waiting().await;
    flow.answer("link_status", status("scanned"));
    let held = flow.rig.backend.w3.hold("link_status");
    tick().await;
    flow.core().close_show_code().await.unwrap();
    held.send(()).unwrap();
    settle().await;
    assert_eq!(flow.show(), ShowCodeStep::Closed);
}

#[tokio::test(start_paused = true)]
async fn closing_while_the_password_is_checked_closes_the_code_it_made() {
    let flow = Flow::signed_in().await;
    flow.core().open_show_code().await.unwrap();
    let held = flow.rig.backend.w3.hold("link_start");
    let core = flow.core().clone();
    let proving = tokio::spawn(async move { core.prove_with_password("pw".into()).await });
    settle().await;
    flow.core().close_show_code().await.unwrap();
    held.send(()).unwrap();
    proving.await.unwrap().unwrap();
    assert_eq!(flow.show(), ShowCodeStep::Closed);
    assert_eq!(flow.count("link_refuse"), 1);
    tick().await;
    assert_eq!(flow.count("link_status"), 0);
}

#[tokio::test(start_paused = true)]
async fn closing_while_checking_leaves_the_dialog_closed() {
    let flow = Flow::signed_in().await;
    let held = flow.rig.backend.w3.hold("public_settings");
    let core = flow.core().clone();
    let opening = tokio::spawn(async move { core.open_show_code().await });
    settle().await;
    assert_eq!(flow.show(), ShowCodeStep::Checking);
    flow.core().close_show_code().await.unwrap();
    held.send(()).unwrap();
    opening.await.unwrap().unwrap();
    assert_eq!(flow.show(), ShowCodeStep::Closed);
}

#[tokio::test(start_paused = true)]
async fn dont_sign_in_after_approving_says_what_came_of_it() {
    // Taken back in time.
    let flow = Flow::approving().await;
    flow.core().close_show_code().await.unwrap();
    assert_eq!(flow.show(), ShowCodeStep::Closed);
    assert_eq!(flow.count("link_refuse"), 1);
    // Too late: it has signed in.
    let flow = Flow::approving().await;
    flow.rig
        .backend
        .w3
        .fail_next("link_refuse", coded(409, ErrorCode::Conflict));
    flow.core().close_show_code().await.unwrap();
    assert_eq!(flow.show(), ShowCodeStep::Done);
    // The server can't be told: the approval stands, so the dialog stays and watches.
    let flow = Flow::approving().await;
    flow.rig.backend.w3.fail_next("link_refuse", offline());
    flow.core().close_show_code().await.unwrap();
    assert!(matches!(flow.show(), ShowCodeStep::Approving { .. }));
    assert_eq!(
        flow.core().show_code().alert.as_deref(),
        Some(wording::SHOW_CODE_UNREACHABLE)
    );
    flow.answer("link_status", status("done"));
    tick().await;
    assert_eq!(flow.show(), ShowCodeStep::Done);
}

#[tokio::test(start_paused = true)]
async fn an_approval_that_may_have_arrived_is_still_taken_back_when_closed() {
    let flow = Flow::scanned().await;
    flow.rig.backend.w3.fail_next("link_approve", offline());
    flow.core().approve_show_code().await.unwrap();
    assert!(matches!(flow.show(), ShowCodeStep::Scanned { .. }));
    assert!(flow.core().show_code().alert.is_some());
    // The server can't be told either: it may be approved, so the dialog stays.
    flow.rig.backend.w3.fail_next("link_refuse", offline());
    flow.core().close_show_code().await.unwrap();
    assert!(matches!(flow.show(), ShowCodeStep::Scanned { .. }));
}

#[tokio::test(start_paused = true)]
async fn approving_an_expired_or_switched_off_code_says_so() {
    for (error, step) in [
        (
            coded(404, ErrorCode::DeviceLinkExpired),
            ShowCodeStep::Expired,
        ),
        (coded(403, ErrorCode::DeviceLinkOff), ShowCodeStep::Off),
    ] {
        let flow = Flow::scanned().await;
        flow.rig.backend.w3.fail_next("link_approve", error);
        flow.core().approve_show_code().await.unwrap();
        assert_eq!(flow.show(), step);
    }
}

#[tokio::test(start_paused = true)]
async fn signing_out_closes_the_code_and_late_answers_change_nothing() {
    let flow = Flow::waiting().await;
    flow.answer("link_status", status("scanned"));
    let held = flow.rig.backend.w3.hold("link_status");
    tick().await;
    flow.core().sign_out().await.unwrap();
    assert_eq!(flow.count("link_refuse"), 1);
    held.send(()).unwrap();
    settle().await;
    assert_eq!(flow.show(), ShowCodeStep::Closed);
    assert!(flow.core().open_show_code().await.is_err());
}

// ===== the new device ===========================================================================

#[tokio::test(start_paused = true)]
async fn a_scanned_code_signs_in_once_approved() {
    let flow = Flow::joining().await;
    let view = flow.core().code_sign_in();
    assert_eq!(view.title, wording::CODE_APPROVE_TITLE);
    let CodeSignInStep::Waiting { server, digits } = view.step else {
        unreachable!()
    };
    assert_eq!(
        (server.as_str(), digits.text()),
        ("chat.example.com", "482 913")
    );
    flow.answer("link_poll", json!({ "status": "approved" }));
    tick().await;
    assert_eq!(flow.join(), CodeSignInStep::SignedIn);
    assert_eq!(flow.core().code_sign_in().title, "Signed in as me");
    assert!(matches!(
        flow.core().session(),
        SessionState::SignedIn { .. }
    ));
    assert_eq!(
        flow.rig.backend.server_url.lock().unwrap().as_deref(),
        Some(SERVER)
    );
    // The challenge claimed with is the verifier's, and the verifier redeems the code.
    let calls = flow.rig.backend.w3.calls();
    let claim = calls
        .iter()
        .find(|call| call.starts_with("link_claim "))
        .unwrap();
    let body: Value = serde_json::from_str(claim.split_once(' ').unwrap().1).unwrap();
    assert_eq!(body["secret"], SECRET);
    assert!(body.get("userCode").is_none());
    let redeem = calls
        .iter()
        .find(|call| call.starts_with("redeem "))
        .unwrap();
    let mut parts = redeem.split(' ').skip(1);
    assert_eq!(parts.next(), Some(CODE));
    let verifier = parts.next().unwrap();
    assert_eq!(body["codeChallenge"], challenge_of(verifier));
    // Nothing secret in events or Debug.
    let shown = format!("{:?}", flow.rig.events.take());
    for secret in [SECRET, CODE, verifier, "482913"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    flow.core().cancel_code_sign_in();
    assert_eq!(flow.join(), CodeSignInStep::Idle);
    assert!(matches!(
        flow.core().session(),
        SessionState::SignedIn { .. }
    ));
}

fn challenge_of(verifier: &str) -> String {
    use sha2::{Digest, Sha256};
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let bytes = Sha256::digest(verifier.as_bytes());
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

#[tokio::test(start_paused = true)]
async fn waiting_screen_digits_are_hidden_from_debug() {
    let flow = Flow::joining().await;
    let debug = format!("{:?}", flow.core().code_sign_in());
    assert!(!debug.contains("482") && !debug.contains("913"), "{debug}");
}

#[tokio::test(start_paused = true)]
async fn typed_letters_go_to_the_server_in_use_without_the_dash() {
    let flow = Flow::signed_out();
    flow.core().probe_server(SERVER.into()).await.unwrap();
    flow.core().type_sign_in_code(" kxrt-wmpb ".into()).unwrap();
    settle().await;
    let calls = flow.rig.backend.w3.calls();
    let claim = calls
        .iter()
        .find(|call| call.starts_with("link_claim "))
        .unwrap();
    let body: Value = serde_json::from_str(claim.split_once(' ').unwrap().1).unwrap();
    assert_eq!(body["userCode"], "KXRTWMPB");
    assert!(body.get("secret").is_none());
    assert!(matches!(flow.join(), CodeSignInStep::Waiting { .. }));
}

#[tokio::test(start_paused = true)]
async fn what_is_not_a_code_starts_nothing() {
    let flow = Flow::signed_out();
    for text in ["hello", "https://chat.example.com/#/invite/abc"] {
        let error = flow.core().scan_sign_in_code(text.into()).unwrap_err();
        assert_eq!(error.to_string(), wording::NOT_A_SIGN_IN_CODE);
        assert_eq!(flow.core().open_sign_in_link(text.into()), Ok(false));
    }
    flow.core().probe_server(SERVER.into()).await.unwrap();
    assert!(flow.core().type_sign_in_code("KXRT".into()).is_err());
    settle().await;
    assert_eq!(flow.join(), CodeSignInStep::Idle);
    assert_eq!(flow.count("link_claim"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_newer_code_asks_for_a_newer_app() {
    let flow = Flow::signed_out();
    flow.core()
        .scan_sign_in_code(format!("{SERVER}/#/link?v=2&s=x"))
        .unwrap();
    assert_eq!(flow.failed(), CodeSignInFailure::NeedsNewerApp);
    assert_eq!(
        flow.core().code_sign_in().title,
        wording::CODE_NEEDS_NEWER_APP
    );
}

#[tokio::test(start_paused = true)]
async fn plain_http_and_links_from_outside_are_asked_about_before_anything_is_sent() {
    let outside = format!(
        "app.semaphorechat.android://link?server=https%3A%2F%2Fchat.example.com&v=1&s={SECRET}"
    );
    for (start, insecure, from_outside) in [
        (link("http://chat.local"), true, false),
        (outside.clone(), false, true),
        (link(SERVER), false, true),
    ] {
        let flow = Flow::signed_out();
        if from_outside {
            assert_eq!(flow.core().open_sign_in_link(start), Ok(true));
        } else {
            flow.core().scan_sign_in_code(start).unwrap();
        }
        settle().await;
        let CodeSignInStep::Confirm {
            insecure: shown_insecure,
            from_outside: shown_outside,
            ..
        } = flow.join()
        else {
            panic!("{:?}", flow.join())
        };
        assert_eq!((shown_insecure, shown_outside), (insecure, from_outside));
        assert_eq!(flow.count("public_settings"), 0);
        assert_eq!(flow.count("link_claim"), 0);
        flow.core().continue_code_sign_in();
        settle().await;
        assert!(
            matches!(flow.join(), CodeSignInStep::Waiting { .. }),
            "{:?}",
            flow.join()
        );
    }
    let flow = Flow::signed_out();
    flow.core().open_sign_in_link(outside).unwrap();
    flow.core().cancel_code_sign_in();
    flow.core().continue_code_sign_in();
    settle().await;
    assert_eq!(flow.join(), CodeSignInStep::Idle);
    assert_eq!(flow.count("link_claim"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_signed_in_app_takes_no_code() {
    let flow = Flow::signed_in().await;
    for result in [
        flow.core().scan_sign_in_code(link(SERVER)),
        flow.core().open_sign_in_link(link(SERVER)).map(|_| ()),
        flow.core().type_sign_in_code("KXRTWMPB".into()),
    ] {
        assert_eq!(result.unwrap_err().to_string(), wording::ALREADY_SIGNED_IN);
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_without_the_feature_is_never_sent_the_code() {
    for offered in [Some(false), None] {
        let flow = Flow::signed_out();
        flow.answer("public_settings", settings(offered));
        flow.scan().await;
        assert_eq!(flow.failed(), CodeSignInFailure::Off);
        assert_eq!(flow.count("link_claim"), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn each_refused_claim_ends_with_its_reason() {
    use CodeSignInFailure as F;
    for (error, failure, scan_again, use_password) in [
        (
            coded(409, ErrorCode::DeviceLinkUsed),
            F::AlreadyUsed,
            true,
            false,
        ),
        (
            coded(404, ErrorCode::DeviceLinkExpired),
            F::Expired,
            true,
            false,
        ),
        (coded(403, ErrorCode::DeviceLinkOff), F::Off, false, true),
        (
            coded(429, ErrorCode::RateLimited),
            F::TooManyTries,
            true,
            false,
        ),
        (coded(400, ErrorCode::BadRequest), F::Unusable, false, false),
    ] {
        let flow = Flow::signed_out();
        flow.rig.backend.w3.fail_next("link_claim", error);
        flow.scan().await;
        assert_eq!(
            flow.join(),
            CodeSignInStep::Failed {
                failure,
                scan_again,
                use_password
            }
        );
        tick().await;
        assert_eq!(flow.count("link_poll"), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn refused_and_expired_answers_end_the_wait() {
    for (answer, failure, words) in [
        ("refused", CodeSignInFailure::Refused, wording::CODE_REFUSED),
        ("expired", CodeSignInFailure::Expired, wording::CODE_EXPIRED),
    ] {
        let flow = Flow::joining().await;
        flow.answer("link_poll", json!({ "status": answer }));
        tick().await;
        assert_eq!(flow.failed(), failure);
        assert_eq!(flow.core().code_sign_in().title, words);
        let asked = flow.count("link_poll");
        tick().await;
        assert_eq!(flow.count("link_poll"), asked);
        assert_eq!(flow.count("redeem"), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn an_unreachable_server_is_retried_while_connecting_and_waiting() {
    let flow = Flow::signed_out();
    flow.rig.backend.w3.fail_next("public_settings", offline());
    flow.scan().await;
    assert!(matches!(flow.join(), CodeSignInStep::Connecting { .. }));
    assert_eq!(
        flow.core().code_sign_in().alert.as_deref(),
        Some("Can't reach chat.example.com. Trying again.")
    );
    tokio::time::sleep(Duration::from_secs(5)).await;
    settle().await;
    assert!(matches!(flow.join(), CodeSignInStep::Waiting { .. }));
    assert_eq!(flow.core().code_sign_in().alert, None);

    flow.rig.backend.w3.fail_next("link_poll", offline());
    tick().await;
    assert!(flow.core().code_sign_in().alert.is_some());
    tokio::time::sleep(Duration::from_secs(5)).await;
    settle().await;
    assert_eq!(flow.core().code_sign_in().alert, None);
}

#[tokio::test(start_paused = true)]
async fn trying_stops_when_the_code_cannot_still_be_good() {
    // Connecting: the code's five minutes.
    let flow = Flow::signed_out();
    flow.rig
        .backend
        .w3
        .fail_always("public_settings", offline());
    flow.scan().await;
    flow.rig.clock.advance(301_000);
    tokio::time::sleep(Duration::from_secs(31)).await;
    settle().await;
    assert_eq!(flow.failed(), CodeSignInFailure::Expired);
    // Waiting: the claim's two minutes and the approval's one.
    let flow = Flow::joining().await;
    flow.rig.backend.w3.fail_always("link_poll", offline());
    flow.rig.clock.advance(179_000);
    tick().await;
    assert!(matches!(flow.join(), CodeSignInStep::Waiting { .. }));
    flow.rig.clock.advance(2_000);
    tokio::time::sleep(Duration::from_secs(31)).await;
    settle().await;
    assert_eq!(flow.failed(), CodeSignInFailure::Expired);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_asked_while_the_waiting_screen_is_hidden() {
    let flow = Flow::joining().await;
    flow.core().set_code_sign_in_shown(false);
    tick().await;
    let asked = flow.count("link_poll");
    tick().await;
    tick().await;
    assert_eq!(flow.count("link_poll"), asked);
    flow.core().set_code_sign_in_shown(true);
    settle().await;
    assert_eq!(flow.count("link_poll"), asked + 1);
}

#[tokio::test(start_paused = true)]
async fn cancel_while_connecting_sends_no_claim() {
    let flow = Flow::signed_out();
    let held = flow.rig.backend.w3.hold("public_settings");
    flow.scan().await;
    flow.core().cancel_code_sign_in();
    // Nobody waits for it any more: the request was dropped.
    let _ = held.send(());
    settle().await;
    assert_eq!(flow.join(), CodeSignInStep::Idle);
    assert_eq!(flow.count("link_claim"), 0);
}

#[tokio::test(start_paused = true)]
async fn cancel_while_claiming_drops_the_request_and_never_polls() {
    let flow = Flow::signed_out();
    let held = flow.rig.backend.w3.hold("link_claim");
    flow.scan().await;
    flow.core().cancel_code_sign_in();
    settle().await;
    assert!(held.send(()).is_err(), "the claim was not dropped");
    tick().await;
    assert_eq!(flow.join(), CodeSignInStep::Idle);
    assert_eq!(flow.count("link_poll"), 0);
}

#[tokio::test(start_paused = true)]
async fn cancel_while_waiting_ignores_an_approval_on_its_way() {
    let flow = Flow::joining().await;
    flow.answer("link_poll", json!({ "status": "approved" }));
    let held = flow.rig.backend.w3.hold("link_poll");
    tick().await;
    flow.core().cancel_code_sign_in();
    let _ = held.send(());
    tick().await;
    assert_eq!(flow.join(), CodeSignInStep::Idle);
    assert_eq!(flow.count("redeem"), 0);
    assert!(!matches!(
        flow.core().session(),
        SessionState::SignedIn { .. }
    ));
}

#[tokio::test(start_paused = true)]
async fn cancel_while_signing_in_abandons_the_login() {
    let flow = Flow::joining().await;
    let held = flow.rig.backend.w3.hold("redeem");
    flow.answer("link_poll", json!({ "status": "approved" }));
    tick().await;
    assert!(matches!(flow.join(), CodeSignInStep::SigningIn { .. }));
    flow.core().cancel_code_sign_in();
    held.send(()).unwrap();
    settle().await;
    assert_eq!(flow.join(), CodeSignInStep::Idle);
    assert!(!matches!(
        flow.core().session(),
        SessionState::SignedIn { .. }
    ));
    assert!(
        flow.rig
            .backend
            .abandoned
            .load(std::sync::atomic::Ordering::SeqCst)
            >= 1
    );
}

#[tokio::test(start_paused = true)]
async fn a_redeem_the_server_refuses_says_the_sign_in_did_not_finish() {
    let flow = Flow::joining().await;
    flow.rig.backend.w3.fail_next("redeem", refused());
    flow.answer("link_poll", json!({ "status": "approved" }));
    tick().await;
    assert_eq!(flow.failed(), CodeSignInFailure::DidNotFinish);
    assert!(!matches!(
        flow.core().session(),
        SessionState::SignedIn { .. }
    ));
}

#[tokio::test(start_paused = true)]
async fn another_server_or_a_password_sign_in_ends_the_wait() {
    let flow = Flow::joining().await;
    flow.core()
        .probe_server("https://other.example.com".into())
        .await
        .unwrap();
    assert_eq!(flow.join(), CodeSignInStep::Idle);
    let asked = flow.count("link_poll");
    tick().await;
    assert_eq!(flow.count("link_poll"), asked);

    let flow = Flow::joining().await;
    flow.core()
        .sign_in(SERVER.into(), "me".into(), "pw".into())
        .await
        .unwrap();
    settle().await;
    assert_eq!(flow.join(), CodeSignInStep::Idle);
    let asked = flow.count("link_poll");
    tick().await;
    assert_eq!(flow.count("link_poll"), asked);
    assert!(flow.rig.events.take().iter().any(|event| matches!(
        event,
        CoreEvent::ViewChanged {
            view: ViewKey::CodeSignIn
        }
    )));
}

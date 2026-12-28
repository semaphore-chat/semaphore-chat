//! Signing in with a code over the real transports: two cores on `HttpBackend` against
//! `semaphore-fake-server`, one signed in and showing the code, one new and reading it. Every
//! device-link call is made and answered here.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::until;
use semaphore_core::backend::{BackendError, SessionBackend};
use semaphore_core::model::{
    CodeSignInFailure, CodeSignInStep, CodeToShow, SessionState, ShowCodeStep,
};
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};
use semaphore_core::{Core, Services};
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_net::socket::SocketConfig;
use semaphore_net::{ClientInfo, HttpBackend, SocketRealtime};
use semaphore_wire::enums::DeviceLinkPollStatus;
use semaphore_wire::types as wire;

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemSecrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn save(&self, key: String, value: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn delete(&self, key: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }
}

struct WallClock;
impl Clock for WallClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64)
    }
}

struct Ignored;
impl EventSink for Ignored {
    fn on_event(&self, _: CoreEvent) {}
}

fn client() -> Core {
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), ClientInfo::desktop());
    let mut config = SocketConfig::new("unused");
    config.reconnect_delay = Duration::from_millis(50);
    let realtime = SocketRealtime::new(config, backend.clone());
    let core = Core::with_services(
        Arc::new(WallClock),
        Arc::new(Ignored),
        Services {
            backend: Arc::new(backend.clone()),
            realtime: realtime.clone(),
            media: None,
        },
    );
    realtime.attach(core.clone());
    let driver = core.clone();
    tokio::spawn(async move { driver.drive().await });
    core
}

/// A server with a signed-in device showing a code.
async fn showing() -> (FakeServer, Core, CodeToShow) {
    let server = FakeServer::start(ScenarioSource::Named("showcase"))
        .await
        .expect("the scenario loads");
    server.set_public_url(Some("https://chat.example.com"));
    let computer = client();
    computer
        .sign_in(server.base_url(), "me".into(), "pw".into())
        .await
        .unwrap();
    until("sign-in", || {
        matches!(computer.session(), SessionState::SignedIn { .. })
    })
    .await;
    computer.open_show_code().await.unwrap();
    computer.prove_with_password("wrong".into()).await.unwrap();
    assert!(computer.show_code().alert.is_some());
    computer.prove_with_password("pw".into()).await.unwrap();
    let ShowCodeStep::Waiting { code } = computer.show_code().step else {
        panic!("{:?}", computer.show_code().step)
    };
    (server, computer, code)
}

/// The scanned text, with the fake's address in place of the public one.
fn scanned(server: &FakeServer, code: &CodeToShow) -> String {
    let (_, fragment) = code.qr_text.text().split_once('#').unwrap();
    format!("{}/#{fragment}", server.base_url())
}

/// The new device scans; the fake is on plain http, so it asks first.
async fn scan(server: &FakeServer, code: &CodeToShow) -> Core {
    let phone = client();
    phone.scan_sign_in_code(scanned(server, code)).unwrap();
    phone.continue_code_sign_in();
    until("the claim", || {
        !matches!(phone.code_sign_in().step, CodeSignInStep::Connecting { .. })
    })
    .await;
    phone
}

#[tokio::test]
async fn a_code_shown_and_scanned_signs_the_new_device_in() {
    let (server, computer, code) = showing().await;
    let phone = scan(&server, &code).await;
    let CodeSignInStep::Waiting { digits, .. } = phone.code_sign_in().step else {
        panic!("{:?}", phone.code_sign_in().step)
    };
    until("the scan to show", || {
        matches!(computer.show_code().step, ShowCodeStep::Scanned { .. })
    })
    .await;
    let ShowCodeStep::Scanned { digits: shown, .. } = computer.show_code().step else {
        unreachable!()
    };
    assert_eq!(digits, shown);
    computer.approve_show_code(false).await.unwrap();
    until("the new device", || {
        phone.code_sign_in().step == CodeSignInStep::SignedIn
    })
    .await;
    assert!(matches!(phone.session(), SessionState::SignedIn { .. }));
    until("done", || computer.show_code().step == ShowCodeStep::Done).await;
}

#[tokio::test]
async fn typed_letters_and_a_refusal_over_the_wire() {
    let (server, computer, code) = showing().await;
    let phone = client();
    phone.probe_server(server.base_url()).await.unwrap();
    phone
        .type_sign_in_code(code.letters.text().to_lowercase())
        .unwrap();
    until("the scan to show", || {
        matches!(computer.show_code().step, ShowCodeStep::Scanned { .. })
    })
    .await;
    computer.close_show_code().await.unwrap();
    until("the refusal", || {
        matches!(
            phone.code_sign_in().step,
            CodeSignInStep::Failed {
                failure: CodeSignInFailure::Refused,
                ..
            }
        )
    })
    .await;
    assert!(!matches!(phone.session(), SessionState::SignedIn { .. }));
}

#[tokio::test]
async fn a_used_an_expired_and_a_switched_off_code_say_which() {
    let failure = |phone: &Core| match phone.code_sign_in().step {
        CodeSignInStep::Failed { failure, .. } => failure,
        other => panic!("{other:?}"),
    };
    let (server, _computer, code) = showing().await;
    let _first = scan(&server, &code).await;
    let second = scan(&server, &code).await;
    assert_eq!(failure(&second), CodeSignInFailure::AlreadyUsed);

    let (server, _computer, code) = showing().await;
    server.advance_clock(Duration::from_secs(301));
    let late = scan(&server, &code).await;
    assert_eq!(failure(&late), CodeSignInFailure::Expired);

    let (server, computer, code) = showing().await;
    server.set_device_link_sign_in(Some(false));
    let phone = scan(&server, &code).await;
    assert_eq!(failure(&phone), CodeSignInFailure::Off);
    computer.open_show_code().await.unwrap();
    assert_eq!(computer.show_code().step, ShowCodeStep::Off);
    server.set_device_link_sign_in(None);
    computer.open_show_code().await.unwrap();
    assert_eq!(computer.show_code().step, ShowCodeStep::Off);
}

// ===== the fake server's rules, asked directly ==================================================

const VERIFIER: &str = "vvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv";
/// `VERIFIER`'s S256 challenge.
const CHALLENGE: &str = "7w_YNF9DSfIdPf_pRjSq646_kPr-2-o9NAl16JGghdM";

async fn fake() -> FakeServer {
    FakeServer::start(ScenarioSource::Named("showcase"))
        .await
        .expect("the scenario loads")
}

fn backend(server: &FakeServer, info: ClientInfo) -> HttpBackend {
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), info);
    backend.set_server_url(server.base_url());
    backend
}

async fn signed_in(server: &FakeServer) -> HttpBackend {
    let computer = backend(server, ClientInfo::desktop());
    let body = wire::LoginRequestDto {
        username: "me".into(),
        password: "pw".into(),
    };
    computer.auth_controller_login(body).await.expect("sign-in");
    computer
}

async fn start(
    computer: &HttpBackend,
    password: &str,
) -> Result<wire::StartDeviceLinkResponseDto, BackendError> {
    let body = wire::StartDeviceLinkRequestDto {
        oidc_flow: None,
        password: Some(password.parse().unwrap()),
        proof_nonce: None,
    };
    computer.device_link_controller_start(body).await
}

fn claim_body(secret: Option<&str>, letters: Option<&str>) -> wire::ClaimDeviceLinkRequestDto {
    wire::ClaimDeviceLinkRequestDto {
        code_challenge: CHALLENGE.into(),
        code_challenge_method: None,
        device_note: None,
        secret: secret.map(|secret| secret.parse().unwrap()),
        user_code: letters.map(|letters| letters.parse().unwrap()),
    }
}

async fn claim(phone: &HttpBackend, secret: &str) -> String {
    phone
        .device_link_controller_claim(claim_body(Some(secret), None))
        .await
        .expect("the claim")
        .code
}

async fn poll(phone: &HttpBackend, code: &str) -> DeviceLinkPollStatus {
    let body = wire::PollDeviceLinkRequestDto {
        code: code.into(),
        code_verifier: VERIFIER.into(),
    };
    phone
        .device_link_controller_poll(body)
        .await
        .expect("the poll")
        .status
}

async fn redeem(phone: &HttpBackend, code: &str) -> Result<(), u16> {
    let body = wire::DesktopLoginTokenRequestDto {
        code: code.parse().unwrap(),
        code_verifier: VERIFIER.parse().unwrap(),
    };
    phone
        .auth_controller_redeem_desktop_login(body)
        .await
        .map(drop)
        .map_err(|error| error.status)
}

fn phone_info() -> ClientInfo {
    ClientInfo::mobile("Semaphore-Android/1", "Ana Pixel 8").unwrap()
}

#[tokio::test]
async fn the_fake_reads_a_phones_name_as_the_server_does() {
    let server = fake().await;
    let computer = signed_in(&server).await;
    let phone = backend(&server, phone_info());
    let code = start(&computer, "pw").await.unwrap();
    claim(&phone, &code.secret).await;
    let status = computer
        .device_link_controller_status(code.id)
        .await
        .unwrap();
    assert_eq!(status.device.unwrap().name, "Ana Pixel 8");
}

#[tokio::test]
async fn a_new_code_refuses_a_waiting_phone_and_keeps_an_approved_one() {
    let server = fake().await;
    let computer = signed_in(&server).await;
    let phone = backend(&server, phone_info());

    let first = start(&computer, "pw").await.unwrap();
    let waiting = claim(&phone, &first.secret).await;
    let second = start(&computer, "pw").await.unwrap();
    assert_eq!(poll(&phone, &waiting).await, DeviceLinkPollStatus::Refused);

    let approved = claim(&phone, &second.secret).await;
    computer
        .device_link_controller_approve(second.id.clone())
        .await
        .unwrap();
    start(&computer, "pw").await.unwrap();
    assert!(
        computer
            .device_link_controller_status(second.id)
            .await
            .is_ok()
    );
    assert_eq!(
        poll(&phone, &approved).await,
        DeviceLinkPollStatus::Approved
    );
    assert_eq!(redeem(&phone, &approved).await, Ok(()));
}

#[tokio::test]
async fn ten_wrong_passwords_are_the_limit_for_a_while() {
    let server = fake().await;
    let computer = signed_in(&server).await;
    let refused = async |password: &str| start(&computer, password).await.map_err(|e| e.status);
    for _ in 0..9 {
        assert_eq!(refused("wrong").await.unwrap_err(), 403);
    }
    // A right one forgets them.
    assert!(refused("pw").await.is_ok());
    for _ in 0..10 {
        assert_eq!(refused("wrong").await.unwrap_err(), 403);
    }
    assert_eq!(refused("pw").await.unwrap_err(), 429);
    server.advance_clock(Duration::from_secs(15 * 60));
    assert!(refused("pw").await.is_ok());
}

#[tokio::test]
async fn an_ended_approver_and_a_taken_back_approval_sign_nobody_in() {
    let server = fake().await;
    let phone = backend(&server, phone_info());
    for end in ["sign-out", "take back"] {
        let computer = signed_in(&server).await;
        let link = start(&computer, "pw").await.unwrap();
        let code = claim(&phone, &link.secret).await;
        computer
            .device_link_controller_approve(link.id.clone())
            .await
            .unwrap();
        if end == "sign-out" {
            let body = wire::LogoutRequestDto {
                refresh_token: None,
            };
            computer.auth_controller_logout(body).await.unwrap();
        } else {
            computer
                .device_link_controller_refuse(link.id)
                .await
                .unwrap();
        }
        assert_eq!(redeem(&phone, &code).await, Err(401), "{end}");
    }
}

#[tokio::test]
async fn only_the_session_that_showed_a_code_sees_it() {
    let server = fake().await;
    let computer = signed_in(&server).await;
    let other = signed_in(&server).await;
    let link = start(&computer, "pw").await.unwrap();
    for result in [
        other
            .device_link_controller_status(link.id.clone())
            .await
            .map(drop),
        other.device_link_controller_approve(link.id.clone()).await,
        other.device_link_controller_refuse(link.id.clone()).await,
    ] {
        assert_eq!(result.unwrap_err().status, 404);
    }
    assert!(
        computer
            .device_link_controller_status(link.id)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn the_eleventh_wrong_typed_code_is_refused() {
    let server = fake().await;
    let phone = backend(&server, phone_info());
    let typed = async || {
        phone
            .device_link_controller_claim(claim_body(None, Some("BBBBBBBB")))
            .await
            .unwrap_err()
            .status
    };
    for _ in 0..10 {
        assert_eq!(typed().await, 404);
    }
    assert_eq!(typed().await, 429);
}

//! Signing in with a code over the real transports: two cores on `HttpBackend` against
//! `semaphore-fake-server`, one signed in and showing the code, one new and reading it. Every
//! device-link call is made and answered here.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::until;
use semaphore_core::model::{
    CodeSignInFailure, CodeSignInStep, CodeToShow, SessionState, ShowCodeStep,
};
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};
use semaphore_core::{Core, Services};
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_net::socket::SocketConfig;
use semaphore_net::{ClientInfo, HttpBackend, SocketRealtime};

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
    computer.approve_show_code().await.unwrap();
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

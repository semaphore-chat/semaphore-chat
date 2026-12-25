//! A server older than this app works with, by `Core` on `HttpBackend` against
//! `semaphore-fake-server` and a scripted stub: what is told apart, what never blocks, and that the
//! stored session outlives it.

mod common;

use std::sync::Arc;

use common::*;
use semaphore_core::backend::SessionBackend;
use semaphore_core::compat::SERVER_TOO_OLD_TITLE;
use semaphore_core::model::{ProbeOutcome, RestoreOutcome, SessionState};
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink};
use semaphore_core::{Core, Services};
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_net::socket::SocketConfig;
use semaphore_net::{ClientInfo, HttpBackend, SocketRealtime};
use serde_json::{Value, json};

struct TestClock;
impl Clock for TestClock {
    fn now_ms(&self) -> u64 {
        1_000_000
    }
}

struct NoEvents;
impl EventSink for NoEvents {
    fn on_event(&self, _: CoreEvent) {}
}

/// A run of the app over `secrets`, as a fresh start is.
fn app(secrets: &Arc<Secrets>) -> (Core, HttpBackend) {
    // reqwest 0.13 builds a client over rustls without a provider; the transport picks ring.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let backend = HttpBackend::new(secrets.clone(), ClientInfo::desktop());
    let realtime = SocketRealtime::new(SocketConfig::new("unused"), backend.clone());
    let core = Core::with_services(
        Arc::new(TestClock),
        Arc::new(NoEvents),
        Services {
            backend: Arc::new(backend.clone()),
            realtime: realtime.clone(),
            media: None,
        },
    );
    realtime.attach(core.clone());
    (core, backend)
}

async fn fake() -> FakeServer {
    FakeServer::start(ScenarioSource::Named("showcase"))
        .await
        .expect("the scenario loads")
}

async fn public_settings(server: &FakeServer, fields: Value) {
    reqwest::Client::new()
        .post(format!("{}/__control/public_settings", server.base_url()))
        .json(&fields)
        .send()
        .await
        .expect("the control answers")
        .error_for_status()
        .expect("accepted");
}

/// What the connect screen (`check_server`) and the change of server (`test_server`) say.
async fn outcomes(url: &str) -> [ProbeOutcome; 2] {
    let (core, _) = app(&Arc::new(Secrets::default()));
    [
        core.check_server(url.to_owned()).await.unwrap(),
        core.test_server(url.to_owned()).await.unwrap(),
    ]
}

async fn assert_new_enough(url: &str, what: &str) {
    for outcome in outcomes(url).await {
        assert!(
            matches!(outcome, ProbeOutcome::Ok { .. }),
            "{what}: {outcome:?}"
        );
    }
}

async fn assert_too_old(url: &str, what: &str) {
    for outcome in outcomes(url).await {
        let ProbeOutcome::TooOld { url: at, name } = outcome else {
            panic!("{what}: {outcome:?}");
        };
        assert_eq!(at, url, "{what}");
        assert!(name.is_some_and(|name| !name.is_empty()), "{what}");
    }
}

#[tokio::test]
async fn a_server_that_says_its_level_is_new_enough() {
    let server = fake().await;
    assert_new_enough(&server.base_url(), "apiLevel 1").await;
}

#[tokio::test]
async fn without_a_level_the_route_decides() {
    let server = fake().await;
    public_settings(&server, json!({ "apiLevel": null })).await;
    assert_new_enough(&server.base_url(), "0.16.x").await;
    server.set_old_server(true);
    assert_too_old(&server.base_url(), "0.15.x").await;

    let (core, _) = app(&Arc::new(Secrets::default()));
    let Err(CoreError::Failed { message }) = core.probe_server(server.base_url()).await else {
        panic!("a probe of an old server fails");
    };
    assert!(
        message.contains("needs to update it to 0.16"),
        "{message} ({SERVER_TOO_OLD_TITLE})"
    );
}

#[tokio::test]
async fn settings_too_old_to_decode_are_still_a_semaphore_server() {
    let server = fake().await;
    public_settings(
        &server,
        json!({ "apiLevel": null, "attachmentTypeCaps": null }),
    )
    .await;
    assert_too_old(&server.base_url(), "0.14.x").await;
}

#[tokio::test]
async fn what_cannot_be_told_never_blocks() {
    const SETTINGS: &str = r#"{"name":"Home","maxFileSizeBytes":2048,"appBrowserLogin":false,"attachmentTypeCaps":{"imageBytes":1000,"videoBytes":1000,"audioBytes":1000,"documentBytes":1000},"maxMessageLength":4000,"passwordResetEnabled":false,"registrationMode":"CLOSED","desktopBrowserLogin":false,"gifSearchEnabled":false}"#;
    const PAGE: &str = "<html>Not here</html>";
    const FORBIDDEN: &str =
        r#"{"statusCode":403,"message":"no","errorCode":"FORBIDDEN","retryable":false}"#;
    const LIMITED: &str =
        r#"{"statusCode":429,"message":"slow","errorCode":"RATE_LIMITED","retryable":true}"#;
    for (status, body) in [
        (401, "{}"),
        (403, FORBIDDEN),
        (404, PAGE),
        (429, LIMITED),
        (500, "{}"),
        (502, PAGE),
        (200, PAGE),
    ] {
        let stub = Stub::start(move |request| {
            if request.is("get /api/instance/settings/public") {
                (200, SETTINGS.to_owned())
            } else if request.is("get /api/onboarding/status") {
                (
                    200,
                    r#"{"needsSetup":false,"hasUsers":true,"setupTokenRequired":true}"#.to_owned(),
                )
            } else {
                (status, body.to_owned())
            }
        })
        .await;
        assert_new_enough(&stub.url, &format!("{status} {body}")).await;
    }
}

#[tokio::test]
async fn the_stored_session_outlives_a_server_too_old_and_resumes_after_the_update() {
    let server = fake().await;
    let url = server.base_url();
    let secrets = Arc::new(Secrets::default());
    let (core, _) = app(&secrets);
    core.sign_in(url.clone(), "me".into(), "pw".into())
        .await
        .unwrap();
    let key = format!("refresh-token:{url}");
    until("the token to be stored", || secrets.get(&key).is_some()).await;
    let stored = secrets.get(&key);
    drop(core);

    server.set_old_server(true);
    let (core, backend) = app(&secrets);
    backend.set_server_url(url.clone());
    backend.reread_session(url.clone()).await;
    for attempt in ["first", "again"] {
        let outcome = core.restore_session(url.clone()).await.unwrap();
        assert!(
            matches!(outcome, RestoreOutcome::TooOld { .. }),
            "{attempt}: {outcome:?}"
        );
        assert_eq!(core.session(), SessionState::SignedOut, "{attempt}");
        assert_eq!(core.last_sign_out(), None, "{attempt}: not a sign-out");
        assert_eq!(secrets.get(&key), stored, "{attempt}: nothing is touched");
    }

    server.set_old_server(false);
    let outcome = core.restore_session(url.clone()).await.unwrap();
    assert_eq!(outcome, RestoreOutcome::SignedIn);
}

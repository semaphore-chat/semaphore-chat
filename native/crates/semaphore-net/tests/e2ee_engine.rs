//! The device engine as an app runs it ([`open_server`]): real transport and real files, against
//! `semaphore-fake-server`, also with answers lost after the server did the work. The engine's
//! own cases, on a virtual clock, are in `semaphore-core/tests/e2ee.rs`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semaphore_core::model::{
    CodeSignInStep, E2eeAnswer, E2eePhase, E2eeSignOut, E2eeView, ShowCodeStep,
};
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource};
use semaphore_net::{ClientInfo, ServerAt, ServerStack, Shared, open_server};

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

impl MemSecrets {
    fn keys(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .find(|(key, _)| key.starts_with("e2ee:"))
            .map(|(_, value)| value.clone())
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

struct NoEvents;
impl EventSink for NoEvents {
    fn on_event(&self, _: CoreEvent) {}
}

/// A device: its secret store, its data folder, and the app open on it.
struct App {
    secrets: Arc<MemSecrets>,
    folder: PathBuf,
    stack: ServerStack,
}

impl App {
    async fn start(server: &FakeServer) -> Self {
        let app = Self::open();
        app.stack
            .core()
            .sign_in(server.base_url(), "mike".into(), "Password123!".into())
            .await
            .unwrap();
        app
    }

    /// Opened and not signed in.
    fn open() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let folder = std::env::temp_dir().join(format!(
            "semaphore-e2ee-engine-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let secrets = Arc::new(MemSecrets::default());
        let shared = Shared::new(
            tokio::runtime::Handle::current(),
            Arc::new(WallClock),
            secrets.clone(),
            ClientInfo::desktop(),
            "test".into(),
            None,
        )
        .with_data_dir(folder.clone());
        let at = ServerAt::Movable { last_server: None };
        let stack = open_server(&shared, at, Arc::new(NoEvents), None).unwrap();
        Self {
            secrets,
            folder,
            stack,
        }
    }

    async fn phase(&self, phase: E2eePhase) -> E2eeView {
        let mut view = self.stack.core().e2ee_changes();
        let reached = tokio::time::timeout(
            Duration::from_secs(30),
            view.wait_for(|view| view.phase == phase),
        )
        .await;
        match reached {
            Ok(view) => view.unwrap().clone(),
            Err(_) => panic!(
                "waiting for {phase:?}, at {:?}",
                self.stack.core().e2ee().phase
            ),
        }
    }

    fn end(self) {
        self.stack.close();
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

async fn server() -> FakeServer {
    semaphore_net::install_crypto_provider();
    let server = FakeServer::start(ScenarioSource::Named("showcase"))
        .await
        .unwrap();
    server.set_encrypted_dms(true);
    server
}

fn asked(server: &FakeServer, wanted: &str) -> Vec<u16> {
    server
        .requests()
        .iter()
        .filter_map(|record| match record {
            Record::Http {
                operation: Some(operation),
                status,
                ..
            } if *operation == wanted => Some(*status),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_device_is_listed_and_a_second_one_waits() {
    let server = server().await;
    let first = App::start(&server).await;
    let view = first.phase(E2eePhase::Listed).await;
    assert_eq!(view.devices.len(), 1);
    assert!(view.devices[0].this_device);
    assert!(first.secrets.keys().is_some());
    assert!(first.folder.join("e2ee").is_dir());

    let second = App::start(&server).await;
    let view = second.phase(E2eePhase::Waiting).await;
    assert_eq!(view.devices.len(), 1);
    assert!(!view.devices[0].this_device);
    assert_eq!(asked(&server, "E2eeController_createList").len(), 1);
    second.end();
    first.end();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_answer_to_any_call_ends_in_one_list_with_the_same_keys() {
    for operation in [
        "E2eeController_getMe",
        "E2eeController_registerDevice",
        "E2eeController_createList",
    ] {
        let server = server().await;
        server.lose_route_answers(operation, 1);
        let app = App::start(&server).await;
        let view = app.phase(E2eePhase::Listed).await;
        assert_eq!(asked(&server, operation)[0], 502, "{operation}");
        assert_eq!(view.devices.len(), 1);
        let secret = app.secrets.keys().unwrap();
        assert_eq!(secret.split(';').count(), 4, "one pair, and `old`");
        // A second first list, or other keys, would have been refused.
        for status in asked(&server, "E2eeController_createList")
            .into_iter()
            .chain(asked(&server, "E2eeController_registerDevice"))
        {
            assert!(status < 300 || status == 502, "{operation}: {status}");
        }
        app.end();
    }
}

/// Waits until the view satisfies `wanted`.
async fn view(app: &App, what: &str, wanted: impl Fn(&E2eeView) -> bool) -> E2eeView {
    let mut view = app.stack.core().e2ee_changes();
    tokio::time::timeout(Duration::from_secs(30), view.wait_for(|view| wanted(view)))
        .await
        .unwrap_or_else(|_| panic!("never: {what}, at {:?}", app.stack.core().e2ee()))
        .unwrap()
        .clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_device_is_let_in_takes_its_note_and_signs_out() {
    let server = server().await;
    let first = App::start(&server).await;
    first.phase(E2eePhase::Listed).await;
    let second = App::start(&server).await;
    second.phase(E2eePhase::Waiting).await;

    let waiting = view(&first, "asked", |view| {
        view.waiting.first().is_some_and(|w| w.name.is_some())
    })
    .await
    .waiting[0]
        .clone();
    assert_eq!(yes(&first, waiting.id).await, E2eeAnswer::Taken);

    let listed = second.phase(E2eePhase::Listed).await;
    assert_eq!(listed.devices.len(), 2);
    view(&first, "both listed", |view| view.devices.len() == 2).await;
    tokio::time::timeout(Duration::from_secs(30), async {
        while asked(&server, "E2eeKeysController_getHandover")
            .iter()
            .all(|status| *status != 200)
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the note arrives");
    assert_eq!(asked(&server, "E2eeKeysController_putHandover"), [200]);
    assert!(second.secrets.keys().is_some());

    let answer = second.stack.core().e2ee_sign_out(E2eeSignOut::Ask).await;
    assert_eq!(answer, E2eeAnswer::Taken);
    assert!(second.secrets.keys().is_none());
    view(&first, "one left", |view| view.devices.len() == 1).await;
    let answer = first.stack.core().e2ee_sign_out(E2eeSignOut::Ask).await;
    assert_eq!(answer, E2eeAnswer::LastDevice);
    assert!(first.secrets.keys().is_some());
    second.end();
    first.end();
}

/// Waits until `done`.
async fn until(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("never: {what}"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_signed_in_with_a_scanned_code_is_added_without_a_question() {
    let server = server().await;
    server.set_public_url(Some("https://chat.example.com"));
    let first = App::start(&server).await;
    first.phase(E2eePhase::Listed).await;
    let computer = first.stack.core();
    computer.open_show_code().await.unwrap();
    computer
        .prove_with_password("Password123!".into())
        .await
        .unwrap();
    let ShowCodeStep::Waiting { code } = computer.show_code().step else {
        panic!("{:?}", computer.show_code().step)
    };
    // The fake's address in place of the public one.
    let (_, fragment) = code.qr_text.text().split_once('#').unwrap();

    let second = App::open();
    let phone = second.stack.core();
    phone
        .scan_sign_in_code(format!("{}/#{fragment}", server.base_url()))
        .unwrap();
    // The fake is on plain http, so it asks first.
    phone.continue_code_sign_in();
    until("the scan to show", || {
        matches!(computer.show_code().step, ShowCodeStep::Scanned { .. })
    })
    .await;
    // Only a note about the new device's keys, passed on by the server, offers them.
    assert!(computer.show_code_offers_older());
    computer.approve_show_code(false).await.unwrap();
    until("the new device", || {
        phone.code_sign_in().step == CodeSignInStep::SignedIn
    })
    .await;
    second.phase(E2eePhase::Listed).await;
    view(&first, "both listed", |view| view.devices.len() == 2).await;
    assert_eq!(computer.e2ee().question, None);
    assert_eq!(asked(&server, ADD).len(), 1);
    second.end();
    first.end();
}

/// Opens the question about `device` and presses yes on it.
async fn yes(app: &App, device: String) -> E2eeAnswer {
    let core = app.stack.core();
    assert_eq!(core.e2ee_ask(device.clone()).await, E2eeAnswer::Taken);
    let question = core.e2ee().question.expect("a question");
    core.e2ee_yes(device, question.revision, false).await
}

/// A first and a second device, both listed.
async fn two_listed(server: &FakeServer) -> (App, App) {
    let first = App::start(server).await;
    first.phase(E2eePhase::Listed).await;
    let second = App::start(server).await;
    second.phase(E2eePhase::Waiting).await;
    let waiting = view(&first, "asked", |view| {
        view.waiting.first().is_some_and(|w| w.name.is_some())
    })
    .await
    .waiting[0]
        .clone();
    assert_eq!(yes(&first, waiting.id).await, E2eeAnswer::Taken);
    second.phase(E2eePhase::Listed).await;
    view(&first, "both listed", |view| view.devices.len() == 2).await;
    (first, second)
}

/// Waits until the app is signed out: the server has ended its session.
async fn signed_out(app: &App) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while app.stack.core().e2ee().phase != E2eePhase::Off {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the session ends");
}

const ADD: &str = "E2eeController_addEntries";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signing_out_is_finished_when_the_server_ends_the_session_before_it_answers() {
    for choice in [E2eeSignOut::Ask, E2eeSignOut::Delete] {
        let server = server().await;
        let (first, second) = two_listed(&server).await;
        server.hold_responses(ADD, Some(Duration::from_secs(30)));
        let core = second.stack.core().clone();
        let tap = tokio::spawn(async move { core.e2ee_sign_out(choice).await });
        signed_out(&second).await;
        server.release_responses();
        assert_eq!(tap.await.unwrap(), E2eeAnswer::Taken, "{choice:?}");
        assert!(second.secrets.keys().is_none(), "{choice:?}");
        view(&first, "one left", |view| view.devices.len() == 1).await;
        second.end();
        first.end();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signing_out_with_the_removals_answer_lost_is_finished() {
    let server = server().await;
    let (first, second) = two_listed(&server).await;
    server.lose_route_answers(ADD, 1);
    let answer = second.stack.core().e2ee_sign_out(E2eeSignOut::Ask).await;
    assert_eq!(answer, E2eeAnswer::Taken);
    assert!(second.secrets.keys().is_none());
    view(&first, "one left", |view| view.devices.len() == 1).await;
    second.end();
    first.end();
}

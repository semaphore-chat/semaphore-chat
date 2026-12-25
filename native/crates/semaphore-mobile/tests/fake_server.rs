//! `semaphore-mobile` end to end: `start`, then the exported `SemaphoreCore` over the real
//! transports, against `semaphore-fake-server`'s showcase on loopback.
//!
//! The test thread plays the foreign app. It has no Tokio runtime: every async export is awaited
//! with [`block_on`], a plain thread-parking executor, and every sync export is called straight
//! from the thread, exactly as Kotlin or Swift would. A command that needed the caller to be
//! inside a runtime would panic here.

use semaphore_core::model::{Conversation, ListOp, ProbeOutcome, RestoreOutcome, SessionState};
use semaphore_core::{ConnectionState, CoreError, CoreEvent, NetworkState};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource, entity_uuid};
use semaphore_ffi::{CoreListener, SemaphoreCore, WallClock};
use semaphore_mobile::{
    LAST_SERVER_FILE, MobileConfig, MobileHost, SecretStore, SecretStoreError, ThirdPartyError,
    ThirdPartyKind, decline_pushed_call, start,
};
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ----- the foreign side --------------------------------------------------------------------------

struct ThreadWaker(std::thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs a future to the end on this thread, with no runtime: how a foreign caller awaits.
fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::park_timeout(Duration::from_millis(50));
    }
}

/// Polls once, then gives up on it: a cancelled coroutine.
fn poll_once_and_drop<F: Future>(future: F) {
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    let _ = future.as_mut().poll(&mut context);
}

/// Waits for a condition, polling, for at most 10 s.
fn until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemSecrets {
    fn load(&self, key: String) -> Result<Option<String>, SecretStoreError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn save(&self, key: String, value: String) -> Result<(), SecretStoreError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn delete(&self, key: String) -> Result<(), SecretStoreError> {
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }
}

/// A store that fails every call, as a broken Keystore would.
struct FailingSecrets;

impl SecretStore for FailingSecrets {
    fn load(&self, _key: String) -> Result<Option<String>, SecretStoreError> {
        Err(failed())
    }
    fn save(&self, _key: String, _value: String) -> Result<(), SecretStoreError> {
        Err(failed())
    }
    fn delete(&self, _key: String) -> Result<(), SecretStoreError> {
        Err(failed())
    }
}

fn failed() -> SecretStoreError {
    SecretStoreError::Failed {
        reason: "the keystore is broken".into(),
    }
}

impl MemSecrets {
    fn refresh_token(&self, server: &Server) -> Option<String> {
        self.0
            .lock()
            .unwrap()
            .get(&format!("refresh-token:{}", server.url()))
            .cloned()
    }
}

struct SystemClock;
impl WallClock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64)
    }
}

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);
impl CoreListener for Recorder {
    fn on_event(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Recorder {
    /// Whether any row that reached `conversation` reads `text`.
    fn saw_row(&self, conversation: &Conversation, text: &str) -> bool {
        self.0.lock().unwrap().iter().any(|event| match event {
            CoreEvent::MessagesChanged {
                conversation: changed,
                ops,
            } if changed == conversation => ops.iter().any(|op| match op {
                ListOp::Reset { rows }
                | ListOp::Insert { rows, .. }
                | ListOp::Replace { rows, .. } => rows.iter().any(|row| row.display == text),
                _ => false,
            }),
            _ => false,
        })
    }
}

// ----- the rig -----------------------------------------------------------------------------------

/// The fake server, on a runtime of its own that the test thread never enters.
struct Server {
    server: FakeServer,
    runtime: tokio::runtime::Runtime,
}

impl Server {
    fn start() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let server = runtime
            .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
            .expect("the scenario loads");
        Self { server, runtime }
    }

    fn url(&self) -> String {
        self.server.base_url()
    }

    /// How many requests of this operation the server has answered with this status.
    fn answered(&self, operation: &str, status: u16) -> usize {
        self.server
            .requests()
            .iter()
            .filter(|record| {
                matches!(record, Record::Http { operation: Some(op), status: answered, .. }
                    if *op == operation && *answered == status)
            })
            .count()
    }

    /// A fake-server control with a JSON body (`POST /__control/{name}`).
    fn control(&self, name: &str, body: serde_json::Value) {
        let url = format!("{}/__control/{name}", self.url());
        let status = self.runtime.block_on(async move {
            reqwest::Client::new()
                .post(url)
                .json(&body)
                .send()
                .await
                .unwrap()
                .status()
        });
        assert!(status.is_success(), "{name}: {status}");
    }

    /// Something that answers HTTP, but isn't Semaphore: an HTML page for every path, with
    /// `status`. Returns its base URL.
    fn not_semaphore(&self, status: u16) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = self
            .runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let address = listener.local_addr().unwrap();
        self.runtime.spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buffer = [0u8; 4096];
                    let _ = stream.read(&mut buffer).await;
                    let page = "<html><body>It works!</body></html>";
                    let response = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
                        page.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        format!("http://{address}")
    }

    /// Another member posts in a channel (the fake server's `post_as` control).
    fn post_as(&self, channel: &str, author: &str, text: &str) {
        let url = format!("{}/__control/post_as", self.url());
        let body = serde_json::json!({
            "channelId": entity_uuid(channel),
            "authorId": entity_uuid(author),
            "text": text,
        });
        let status = self.runtime.block_on(async move {
            reqwest::Client::new()
                .post(url)
                .json(&body)
                .send()
                .await
                .unwrap()
                .status()
        });
        assert!(status.is_success(), "post_as: {status}");
    }
}

static DIRS: AtomicU64 = AtomicU64::new(0);

fn fresh_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "semaphore-mobile-test-{}-{}",
        std::process::id(),
        DIRS.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

struct App {
    host: Arc<MobileHost>,
    core: Arc<SemaphoreCore>,
    events: Arc<Recorder>,
}

fn launch(dir: &std::path::Path, secrets: Arc<MemSecrets>) -> App {
    launch_with(dir, secrets, Arc::new(Recorder::default()))
}

fn launch_with(dir: &std::path::Path, secrets: Arc<dyn SecretStore>, events: Arc<Recorder>) -> App {
    launch_listening(dir, secrets, events.clone(), events)
}

fn launch_listening(
    dir: &std::path::Path,
    secrets: Arc<dyn SecretStore>,
    events: Arc<Recorder>,
    listener: Arc<dyn CoreListener>,
) -> App {
    let host = block_on(start(
        MobileConfig {
            data_dir: dir.to_string_lossy().into_owned(),
            user_agent: "Semaphore-Test/1.0 (JVM)".into(),
            device_name: "Test phone\r\n".into(),
            app_version: "0.0.0-test".into(),
        },
        secrets,
        Arc::new(SystemClock),
        listener,
        None,
    ))
    .expect("the core starts");
    let core = host.core();
    App { host, core, events }
}

fn sign_in(app: &App, server: &Server) {
    block_on(app.core.sign_in(server.url(), "me".into(), "pw".into())).expect("signed in");
    wait_signed_in_and_connected(app);
}

fn wait_signed_in_and_connected(app: &App) {
    until("sign-in", || {
        matches!(app.core.session(), SessionState::SignedIn { .. })
    });
    until("the socket", || {
        app.core.connection() == ConnectionState::Connected
    });
}

// ----- tests -------------------------------------------------------------------------------------

#[test]
fn a_pushed_ring_is_declined_with_its_token_and_no_core_or_session() {
    let server = Server::start();
    let dm = entity_uuid("dm-priya");
    let me = entity_uuid("me");
    assert!(server.server.dm_call_join(&dm, &entity_uuid("u-priya")));
    let token = server.server.issue_decline_token(&dm, &me);

    let forged = block_on(decline_pushed_call(
        server.url(),
        "forged".into(),
        "Semaphore-Test".into(),
    ));
    let reason = forged
        .expect_err("a token the server never issued")
        .to_string();
    assert!(reason.contains("(401)"), "{reason}");
    assert!(
        !reason.contains("forged"),
        "the token stays out of the error: {reason}"
    );

    block_on(decline_pushed_call(
        format!("{}/", server.url()),
        token,
        "Semaphore-Test".into(),
    ))
    .expect("declined");
    assert_eq!(server.server.token_declines(), vec![(dm, me)]);
    assert_eq!(
        server.answered("VoicePresencePushController_declineDmCall", 200),
        1
    );
}

#[test]
fn signs_in_lists_communities_and_hears_a_live_message() {
    let server = Server::start();
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    sign_in(&app, &server);

    until("the communities", || !app.core.communities().is_empty());
    let channel = Conversation::Channel {
        id: entity_uuid("cc-general"),
    };
    block_on(app.core.open_conversation(channel.clone())).expect("the channel opens");

    server.post_as("cc-general", "u-priya", "hello from the fake server");
    until("the live message", || {
        app.events.saw_row(&channel, "hello from the fake server")
    });
    app.host.shutdown();
}

#[test]
fn the_next_start_restores_the_session_on_the_remembered_server() {
    let server = Server::start();
    let dir = fresh_dir();
    let secrets = Arc::new(MemSecrets::default());

    let first = launch(&dir, secrets.clone());
    assert_eq!(first.host.last_server(), None);
    sign_in(&first, &server);
    until("the server to be remembered", || {
        semaphore_mobile::read_last_server(&dir).as_deref() == Some(server.url().as_str())
    });
    first.host.shutdown();
    drop(first);

    let second = launch(&dir, secrets);
    let last = second.host.last_server().expect("a remembered server");
    assert_eq!(last, server.url());
    assert_eq!(
        block_on(second.core.restore_session(last)),
        Ok(RestoreOutcome::SignedIn)
    );
    wait_signed_in_and_connected(&second);
    until("the communities", || !second.core.communities().is_empty());
    assert!(dir.join(LAST_SERVER_FILE).exists());
    second.host.shutdown();
}

#[test]
fn lifecycle_calls_from_a_thread_with_no_runtime_reach_the_socket() {
    let server = Server::start();
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    sign_in(&app, &server);

    // Each of these reaches the socket, which spawns: outside the runtime that would panic.
    app.core.suspend();
    assert_eq!(app.core.connection(), ConnectionState::Suspended);
    app.core.resume();
    wait_signed_in_and_connected(&app);

    app.core.network_changed(NetworkState::Unavailable);
    until("offline", || {
        app.core.connection() == ConnectionState::Offline
    });
    app.core.network_changed(NetworkState::Available);
    wait_signed_in_and_connected(&app);
    app.host.shutdown();
}

#[test]
fn a_command_whose_caller_gives_up_still_runs_to_the_end() {
    let server = Server::start();
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    // A cancelled coroutine drops the future after its first poll: the sign-in goes on.
    poll_once_and_drop(app.core.sign_in(server.url(), "me".into(), "pw".into()));
    wait_signed_in_and_connected(&app);
    app.host.shutdown();
}

#[test]
fn after_shutdown_commands_are_unavailable_and_nothing_panics() {
    let server = Server::start();
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    sign_in(&app, &server);
    app.host.shutdown();
    // A second shutdown does nothing.
    app.host.shutdown();

    let result = block_on(app.core.sign_in(server.url(), "me".into(), "pw".into()));
    assert!(
        matches!(result, Err(CoreError::Unavailable { .. })),
        "{result:?}"
    );
    // Views still read; lifecycle calls on a stopped runtime are no-ops, not panics.
    let _ = app.core.communities();
    app.core.suspend();
    let _ = app.core.resume();
    let _ = app.core.network_changed(NetworkState::Available);
    // The service-less `drive` contract: a networked core drives itself, so this returns at once.
    block_on(app.core.drive());
}

#[test]
fn the_secrets_reach_the_hosts_store() {
    let server = Server::start();
    let secrets = Arc::new(MemSecrets::default());
    let app = launch(&fresh_dir(), secrets.clone());
    sign_in(&app, &server);
    app.host.shutdown();
    let stored = secrets.0.lock().unwrap();
    let key = format!("refresh-token:{}", server.url());
    assert!(stored.contains_key(&key), "stored: {:?}", stored.keys());
}

#[test]
fn the_push_commands_reach_the_mobile_library() {
    let server = Server::start();
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    sign_in(&app, &server);

    let key = block_on(app.core.push_vapid_key())
        .expect("the server answers")
        .expect("the fake has push configured");
    assert!(!key.is_empty());

    // The fake stores keys as given and only reads them when building a message, so the shape
    // here doesn't matter: the commands and their routes do.
    let endpoint = "https://push.example.com/a-secret-topic".to_owned();
    block_on(app.core.push_subscribe(
        endpoint.clone(),
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORc".into(),
        "BTBZMqHH6r4Tts7J_aSIgg".into(),
        Some("Semaphore-Test/1.0".into()),
    ))
    .expect("the fake accepts the subscription");
    // The test push reaches the one subscription (these keys are not a real point, so the fake
    // counts it as one it could not encrypt to; either way it was tried).
    let outcome = block_on(app.core.push_test()).expect("the fake answers");
    assert_eq!(outcome.sent + outcome.failed, 1);
    block_on(app.core.push_unsubscribe(endpoint)).expect("the fake answers");
    app.host.shutdown();
}

#[test]
fn a_user_agent_the_server_would_refuse_fails_start() {
    let result = block_on(start(
        MobileConfig {
            data_dir: fresh_dir().to_string_lossy().into_owned(),
            user_agent: "Semaphore-Test/é".into(),
            device_name: "Test phone".into(),
            app_version: "0.0.0-test".into(),
        },
        Arc::new(MemSecrets::default()),
        Arc::new(SystemClock),
        Arc::new(Recorder::default()),
        None,
    ));
    let Err(error) = result else {
        panic!("a non-ASCII user agent must not start the core");
    };
    assert!(error.to_string().contains("user agent"), "{error}");
}

// ----- review fixes: retries, rotation, failures, shutdown --------------------------------------

#[test]
fn a_failed_communities_fetch_comes_back_on_the_retry_timer_without_a_reconnect() {
    let server = Server::start();
    // No socket at all, so no new connection can be what retries it.
    server.server.refuse_connections(true);
    // A 429 is transient: retried after about a second.
    server
        .server
        .fail_route("CommunityController_findAllMine", 429, "RATE_LIMITED");
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    block_on(app.core.sign_in(server.url(), "me".into(), "pw".into())).expect("signed in");
    until("sign-in", || {
        matches!(app.core.session(), SessionState::SignedIn { .. })
    });
    until("the failed fetch", || {
        server.answered("CommunityController_findAllMine", 429) == 1
    });
    // The screen read it once and shows the failure; nothing reads it again.
    assert!(app.core.communities().is_empty());
    until("the retry", || {
        server.answered("CommunityController_findAllMine", 200) == 1
    });
    until("the communities", || !app.core.communities().is_empty());
    assert_ne!(app.core.connection(), ConnectionState::Connected);
    app.host.shutdown();
}

#[test]
fn with_rotation_every_restore_stores_the_new_token_and_a_third_start_restores() {
    let server = Server::start();
    server.server.rotate_refresh_tokens(true);
    let dir = fresh_dir();
    let secrets = Arc::new(MemSecrets::default());

    let first = launch(&dir, secrets.clone());
    sign_in(&first, &server);
    first.host.shutdown();
    drop(first);
    let signed_in = secrets.refresh_token(&server).expect("stored at sign-in");

    let mut previous = signed_in;
    for start in ["second", "third"] {
        let app = launch(&dir, secrets.clone());
        let last = app.host.last_server().expect("a remembered server");
        assert_eq!(
            block_on(app.core.restore_session(last)),
            Ok(RestoreOutcome::SignedIn),
            "the {start} start restores"
        );
        wait_signed_in_and_connected(&app);
        app.host.shutdown();
        let stored = secrets.refresh_token(&server).expect("still stored");
        assert_ne!(
            stored, previous,
            "the {start} start stored the rotated token"
        );
        previous = stored;
    }
    assert!(server.server.refresh_rotations() >= 2);
}

#[test]
fn a_refresh_token_the_server_never_issued_is_refused_and_forgotten() {
    let server = Server::start();
    server.server.rotate_refresh_tokens(true);
    let dir = fresh_dir();
    semaphore_mobile::write_last_server(&dir, &server.url()).unwrap();
    let secrets = Arc::new(MemSecrets::default());
    secrets.0.lock().unwrap().insert(
        format!("refresh-token:{}", server.url()),
        "garbage-never-issued".into(),
    );

    let app = launch(&dir, secrets.clone());
    let last = app.host.last_server().expect("a remembered server");
    assert_eq!(
        block_on(app.core.restore_session(last)),
        Ok(RestoreOutcome::Refused)
    );
    assert!(app.host.flush(3_000));
    assert_eq!(
        secrets.refresh_token(&server),
        None,
        "the refused token is deleted"
    );
    app.host.shutdown();
}

#[test]
fn a_failing_secret_store_costs_persistence_not_the_session() {
    let server = Server::start();
    let dir = fresh_dir();
    let first = launch_with(
        &dir,
        Arc::new(FailingSecrets),
        Arc::new(Recorder::default()),
    );
    sign_in(&first, &server);
    let failure = first.host.secret_store_failure().expect("reported");
    assert!(failure.contains("the keystore is broken"), "{failure}");
    until("the communities", || !first.core.communities().is_empty());
    until("the server to be remembered", || {
        semaphore_mobile::read_last_server(&dir).is_some()
    });
    first.host.shutdown();
    drop(first);

    let second = launch_with(
        &dir,
        Arc::new(FailingSecrets),
        Arc::new(Recorder::default()),
    );
    let last = second
        .host
        .last_server()
        .expect("the server is still remembered");
    assert_eq!(
        block_on(second.core.restore_session(last)),
        Ok(RestoreOutcome::NoSession)
    );
    assert!(second.host.secret_store_failure().is_some());
    second.host.shutdown();
}

#[test]
fn a_working_store_reports_no_failure() {
    let server = Server::start();
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    sign_in(&app, &server);
    app.host.shutdown();
    assert_eq!(app.host.secret_store_failure(), None);
}

#[test]
fn a_shutdown_while_a_rotation_is_answered_keeps_the_rotated_token() {
    let server = Server::start();
    server.server.rotate_refresh_tokens(true);
    let dir = fresh_dir();
    let secrets = Arc::new(MemSecrets::default());
    let first = launch(&dir, secrets.clone());
    sign_in(&first, &server);
    first.host.shutdown();
    drop(first);

    let second = launch(&dir, secrets.clone());
    // The server rotates, then holds its answer: shutdown starts with the new token on the wire.
    server
        .server
        .hold_responses("AuthController_refresh", Some(Duration::from_secs(1)));
    let rotations = server.server.refresh_rotations();
    poll_once_and_drop(second.core.restore_session(server.url()));
    until("the rotation", || {
        server.server.refresh_rotations() == rotations + 1
    });
    second.host.shutdown();
    drop(second);
    server.server.hold_responses("AuthController_refresh", None);

    let third = launch(&dir, secrets);
    assert_eq!(
        block_on(third.core.restore_session(server.url())),
        Ok(RestoreOutcome::SignedIn),
        "the token rotated during shutdown was kept"
    );
    third.host.shutdown();
}

/// Throws (panics, as UniFFI turns a foreign exception into) on its first event.
struct ThrowsFirst {
    thrown: AtomicBool,
    events: Arc<Recorder>,
}

impl CoreListener for ThrowsFirst {
    fn on_event(&self, event: CoreEvent) {
        if !self.thrown.swap(true, Ordering::SeqCst) {
            panic!("the listener threw");
        }
        self.events.on_event(event);
    }
}

#[test]
fn a_listener_that_throws_loses_that_event_and_nothing_else() {
    let server = Server::start();
    let events = Arc::new(Recorder::default());
    let listener = Arc::new(ThrowsFirst {
        thrown: AtomicBool::new(false),
        events: events.clone(),
    });
    let app = launch_listening(
        &fresh_dir(),
        Arc::new(MemSecrets::default()),
        events,
        listener.clone(),
    );
    sign_in(&app, &server);
    assert!(listener.thrown.load(Ordering::SeqCst));
    let channel = Conversation::Channel {
        id: entity_uuid("cc-general"),
    };
    block_on(app.core.open_conversation(channel.clone())).expect("the channel opens");
    server.post_as("cc-general", "u-priya", "still delivered");
    until("the live message", || {
        app.events.saw_row(&channel, "still delivered")
    });
    app.host.shutdown();
}

/// Shuts the host down from inside its callback, once signed in: on a runtime worker.
#[derive(Default)]
struct ShutsDown {
    host: Mutex<Option<Arc<MobileHost>>>,
    core: Mutex<Option<Arc<SemaphoreCore>>>,
    done: AtomicBool,
}

impl CoreListener for ShutsDown {
    fn on_event(&self, event: CoreEvent) {
        let signed_in = matches!(
            event,
            CoreEvent::ConnectionChanged {
                state: ConnectionState::Connected
            }
        );
        if signed_in && let Some(host) = self.host.lock().unwrap().take() {
            host.shutdown();
            self.done.store(true, Ordering::SeqCst);
        }
    }
}

#[test]
fn shutdown_from_a_listener_callback_does_not_panic() {
    let server = Server::start();
    let listener = Arc::new(ShutsDown::default());
    let app = launch_listening(
        &fresh_dir(),
        Arc::new(MemSecrets::default()),
        Arc::new(Recorder::default()),
        listener.clone(),
    );
    *listener.host.lock().unwrap() = Some(app.host.clone());
    *listener.core.lock().unwrap() = Some(app.core.clone());
    block_on(app.core.sign_in(server.url(), "me".into(), "pw".into())).expect("signed in");
    until("the shutdown from the callback", || {
        listener.done.load(Ordering::SeqCst)
    });
    let result = block_on(app.core.sign_in(server.url(), "me".into(), "pw".into()));
    assert!(
        matches!(result, Err(CoreError::Unavailable { .. })),
        "{result:?}"
    );
    listener.core.lock().unwrap().take();
}

#[test]
fn after_shutdown_and_drop_the_core_and_its_store_are_freed() {
    let server = Server::start();
    let secrets = Arc::new(MemSecrets::default());
    let app = launch(&fresh_dir(), secrets.clone());
    sign_in(&app, &server);
    assert!(Arc::strong_count(&secrets) > 1, "the store thread holds it");
    app.host.shutdown();
    drop(app);
    // The store thread ends once the last backend handle goes, and drops its Arc then.
    until("the store to be released", || {
        Arc::strong_count(&secrets) == 1
    });
}

#[test]
fn the_exported_shutdown_is_refused_on_a_networked_core() {
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    assert!(matches!(
        app.core.shutdown(),
        Err(CoreError::Unavailable { .. })
    ));
    app.host.shutdown();
}

#[test]
fn the_last_server_file_is_replaced_whole() {
    let dir = fresh_dir();
    semaphore_mobile::write_last_server(&dir, "https://one.example").unwrap();
    semaphore_mobile::write_last_server(&dir, "https://two.example").unwrap();
    assert_eq!(
        semaphore_mobile::read_last_server(&dir).as_deref(),
        Some("https://two.example")
    );
    assert!(!dir.join(format!("{LAST_SERVER_FILE}.tmp")).exists());
}

#[test]
fn a_probe_says_what_answered_at_the_address() {
    let server = Server::start();
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));

    match block_on(app.core.probe_server(format!("{}/", server.url()))).expect("probed") {
        ProbeOutcome::Ok { info } => {
            assert_eq!(info.url, server.url());
            assert!(!info.needs_setup);
        }
        other => panic!("the fake server is a Semaphore server: {other:?}"),
    }

    server.control("onboarding", serde_json::json!({ "needsSetup": true }));
    match block_on(app.core.probe_server(server.url())).expect("probed") {
        ProbeOutcome::Ok { info } => assert!(info.needs_setup, "{info:?}"),
        other => panic!("a fresh instance still answers: {other:?}"),
    }

    // A port nothing listens on: bound but not listening, so no test running in parallel can be
    // given it while `socket` lives.
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
    let closed = socket.local_addr().unwrap().port();
    let outcome = block_on(app.core.probe_server(format!("http://127.0.0.1:{closed}")));
    assert!(
        matches!(outcome, Ok(ProbeOutcome::Unreachable { .. })),
        "{outcome:?}"
    );

    // A web server's page where the settings should be: a success that isn't JSON, and a 404.
    for status in [200, 404] {
        let other = server.not_semaphore(status);
        let outcome = block_on(app.core.probe_server(other));
        assert_eq!(outcome, Ok(ProbeOutcome::NotSemaphore), "status {status}");
    }

    // A TLS client hello to a plain-HTTP port fails the handshake.
    let outcome = block_on(
        app.core
            .probe_server(server.url().replacen("http://", "https://", 1)),
    );
    assert!(
        matches!(outcome, Ok(ProbeOutcome::TlsRefused { .. })),
        "{outcome:?}"
    );
    app.host.shutdown();
}

// ----- pictures from other sites -----------------------------------------------------------------

/// The fake server's stand-ins for a third-party site.
fn fixture(server: &Server, name: &str) -> String {
    format!("{}/__fixtures/{name}", server.url())
}

fn fixture_requests(server: &Server) -> usize {
    server.answered("Fixture_image", 200)
}

/// Off from start, before and after sign-in, until the host turns it on: no request at all.
#[test]
fn pictures_from_other_sites_are_never_fetched_while_off() {
    let server = Server::start();
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    app.host.allow_private_media_for_tests();
    assert!(!app.host.third_party(), "off from start");
    for kind in [ThirdPartyKind::LinkImage, ThirdPartyKind::Gif] {
        let refused = block_on(app.host.third_party_image(fixture(&server, "a.png"), kind));
        assert!(
            matches!(refused, Err(ThirdPartyError::Refused { .. })),
            "{refused:?}"
        );
    }
    sign_in(&app, &server);
    let refused = block_on(
        app.host
            .third_party_image(fixture(&server, "gif-1.gif"), ThirdPartyKind::Gif),
    );
    assert!(refused.is_err());
    assert_eq!(fixture_requests(&server), 0, "nothing asked while off");

    app.host.set_third_party(true);
    let gif = block_on(
        app.host
            .third_party_image(fixture(&server, "gif-1.gif"), ThirdPartyKind::Gif),
    )
    .expect("fetched while on");
    assert!(gif.starts_with(b"GIF8"), "the GIF's bytes");
    assert_eq!(fixture_requests(&server), 1);

    app.host.set_third_party(false);
    assert!(
        block_on(
            app.host
                .third_party_image(fixture(&server, "b.png"), ThirdPartyKind::LinkImage)
        )
        .is_err()
    );
    assert_eq!(fixture_requests(&server), 1, "nothing more once off again");
    app.host.shutdown();
}

/// A picture server on 127.0.0.1 that holds its one answer until released: says when the request
/// arrived, then answers with a small PNG.
fn held_picture() -> (
    String,
    std::sync::mpsc::Receiver<()>,
    std::sync::mpsc::Sender<()>,
) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/held.png", listener.local_addr().unwrap());
    let (arrived_tx, arrived) = std::sync::mpsc::channel();
    let (release, release_rx) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut buffer = [0u8; 4096];
        let _ = stream.read(&mut buffer);
        let _ = arrived_tx.send(());
        let _ = release_rx.recv_timeout(Duration::from_secs(30));
        let body = b"\x89PNG\r\n\x1a\nheld";
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body);
    });
    (url, arrived, release)
}

/// What a fetch in flight gets when `between` runs while its request is held at the server.
fn held_fetch(between: impl FnOnce(&MobileHost)) -> Result<Vec<u8>, ThirdPartyError> {
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    app.host.allow_private_media_for_tests();
    app.host.set_third_party(true);
    let (url, arrived, release) = held_picture();
    let landed = std::thread::scope(|scope| {
        let host = app.host.clone();
        let fetching =
            scope.spawn(move || block_on(host.third_party_image(url, ThirdPartyKind::LinkImage)));
        arrived
            .recv_timeout(Duration::from_secs(10))
            .expect("the request reached the server");
        between(&app.host);
        release.send(()).unwrap();
        fetching.join().unwrap()
    });
    app.host.shutdown();
    landed
}

#[test]
fn a_held_picture_arrives_while_the_setting_stays_on() {
    let landed = held_fetch(|_| {});
    assert!(landed.expect("fetched").starts_with(b"\x89PNG"));
}

/// Off while the fetch was on its way: the answer never reaches the host.
#[test]
fn an_answer_that_lands_after_off_is_refused() {
    let landed = held_fetch(|host| host.set_third_party(false));
    assert!(
        matches!(landed, Err(ThirdPartyError::Refused { .. })),
        "{landed:?}"
    );
}

/// Off and on again while the fetch was on its way (an account switch): the answer asked for
/// under the old setting is still refused, though the setting is on when it lands.
#[test]
fn an_answer_that_lands_after_off_and_on_again_is_refused() {
    let landed = held_fetch(|host| {
        host.set_third_party(false);
        host.set_third_party(true);
    });
    assert!(
        matches!(landed, Err(ThirdPartyError::Refused { .. })),
        "{landed:?}"
    );
}

/// Saying "on" again while on changes nothing: a fetch in flight still lands.
#[test]
fn saying_on_again_keeps_a_fetch_in_flight() {
    let landed = held_fetch(|host| host.set_third_party(true));
    assert!(landed.is_ok(), "{landed:?}");
}

/// Without the tests' own allowance, the fetcher reaches public addresses only: the fake server
/// on 127.0.0.1 is never asked, even with the setting on.
#[test]
fn the_mobile_fetcher_reaches_public_addresses_only() {
    let server = Server::start();
    let app = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    app.host.set_third_party(true);
    for name in ["a.png", "gif-1.gif"] {
        let refused = block_on(
            app.host
                .third_party_image(fixture(&server, name), ThirdPartyKind::LinkImage),
        );
        assert!(refused.is_err(), "{name}");
    }
    let not_http = block_on(
        app.host
            .third_party_image("file:///etc/hosts".into(), ThirdPartyKind::LinkImage),
    );
    assert!(not_http.is_err());
    assert_eq!(fixture_requests(&server), 0);
    app.host.shutdown();
}

/// Joining and resetting a password through the exports, signed out, as the Android account
/// screens drive them: an invite-only server refuses an account without a code (core, before
/// asking) and with an unknown code (the server), and makes one with a seeded code (signed in after); a reset token planted for that account changes its password
/// once, and only once.
#[test]
fn registers_with_an_invite_and_resets_a_password_through_the_exports() {
    let server = Server::start();
    // First: starting the mobile library installs the TLS provider the control client needs.
    let joining = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    server.control(
        "public_settings",
        serde_json::json!({ "registrationMode": "INVITE_ONLY" }),
    );
    server.control("seed_invite", serde_json::json!({ "code": "WELCOME1" }));
    let probe = block_on(joining.core.probe_server(server.url())).expect("probed");
    assert!(matches!(probe, ProbeOutcome::Ok { .. }), "{probe:?}");
    let requirements = joining.core.register_requirements();
    assert!(requirements.can_register && requirements.invite_required);
    let form = |code: &str| semaphore_core::model::RegisterForm {
        username: "newcomer".into(),
        password: "a-long-password".into(),
        email: Some("newcomer@example.com".into()),
        invite_code: code.into(),
    };
    // Core refuses an empty code itself, in the server's words, without a request.
    let empty = block_on(joining.core.register(form("")))
        .expect_err("invite-only needs a code")
        .to_string();
    assert_eq!(empty, "No invite found for the provided code.");
    assert_eq!(server.answered("UserController_register", 404), 0);
    // A code the server doesn't know reaches it, and it refuses.
    let unknown = block_on(joining.core.register(form("NOPE")))
        .expect_err("an unknown code")
        .to_string();
    assert_eq!(unknown, "No invite found for the provided code.");
    assert_eq!(server.answered("UserController_register", 404), 1);
    block_on(joining.core.register(form("WELCOME1"))).expect("registered");
    wait_signed_in_and_connected(&joining);
    joining.host.shutdown();

    // The account just made, whose password the fake server checks ("me" takes any).
    server.control(
        "reset_token",
        serde_json::json!({ "token": "tok-123", "email": "newcomer@example.com" }),
    );
    let resetting = launch(&fresh_dir(), Arc::new(MemSecrets::default()));
    block_on(resetting.core.probe_server(server.url())).expect("probed");
    block_on(
        resetting
            .core
            .forgot_password("newcomer@example.com".into()),
    )
    .expect("mail asked for");
    let short = block_on(
        resetting
            .core
            .reset_password("tok-123".into(), "short".into()),
    )
    .expect_err("too short")
    .to_string();
    assert_eq!(short, "Password must be at least 8 characters");
    let wrong = block_on(
        resetting
            .core
            .reset_password("nope".into(), "brand-new-pw".into()),
    )
    .expect_err("an unknown token");
    assert_eq!(wrong.to_string(), "Invalid or expired reset token");
    block_on(
        resetting
            .core
            .reset_password("tok-123".into(), "brand-new-pw".into()),
    )
    .expect("reset");
    let reused = block_on(
        resetting
            .core
            .reset_password("tok-123".into(), "another-pw-1".into()),
    )
    .expect_err("single use");
    assert_eq!(reused.to_string(), "Invalid or expired reset token");

    let _ = block_on(resetting.core.sign_in(
        server.url(),
        "newcomer".into(),
        "a-long-password".into(),
    ));
    assert!(
        matches!(resetting.core.session(), SessionState::SignInFailed { .. }),
        "the old password no longer signs in: {:?}",
        resetting.core.session()
    );
    block_on(
        resetting
            .core
            .sign_in(server.url(), "newcomer".into(), "brand-new-pw".into()),
    )
    .expect("signed in with the new password");
    wait_signed_in_and_connected(&resetting);
    resetting.host.shutdown();
}

/// `servers.json` from data folders as 0.17.0 leaves them, and through sign-out and a change of
/// server (`semaphore_core::servers`).
#[test]
fn the_server_list_is_made_from_last_server_and_follows_the_session() {
    use semaphore_core::servers::ServerList;
    let (server, other) = (Server::start(), Server::start());
    let secrets = Arc::new(MemSecrets::default());
    let list = |dir: &std::path::Path| {
        ServerList::load(dir, semaphore_mobile::read_last_server(dir).as_deref())
    };

    // None: no list.
    let dir = fresh_dir();
    launch(&dir, secrets.clone()).host.shutdown();
    assert!(!dir.join("servers.json").exists());

    // Signed out: `last-server` and no token.
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(LAST_SERVER_FILE), format!("{}\n", server.url())).unwrap();
    let app = launch(&dir, secrets.clone());
    assert!(dir.join("servers.json").exists(), "made at the start");
    let entry = list(&dir).servers.remove(0);
    assert!(entry.legacy && entry.account.is_none());
    sign_in(&app, &server);
    until("the account", || list(&dir).servers[0].account.is_some());
    app.host.shutdown();
    drop(app);

    // Signed in, as 0.17.0 leaves it: a token and `last-server`, no list.
    std::fs::remove_file(dir.join("servers.json")).unwrap();
    let app = launch(&dir, secrets);
    block_on(app.core.restore_session(server.url())).expect("restored");
    until("the account", || list(&dir).servers[0].account.is_some());
    let id = list(&dir).servers[0].id.clone();
    assert!(list(&dir).servers[0].legacy);

    block_on(app.core.sign_out()).expect("signed out");
    until("the sign-out", || list(&dir).servers[0].account.is_none());
    assert_eq!(list(&dir).servers[0].id, id, "the entry stays");

    // Another server: its entry replaces the old one.
    sign_in(&app, &other);
    until("the other server", || {
        let now = list(&dir);
        now.servers.len() == 1
            && now.servers[0].url == other.url()
            && now.servers[0].account.is_some()
    });
    assert!(!list(&dir).servers[0].legacy);
    app.host.shutdown();
}

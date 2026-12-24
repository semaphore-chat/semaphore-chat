//! Core over the real transports: `Core::with_services` on `HttpBackend` and `SocketRealtime`,
//! against `semaphore-fake-server` on loopback. Secrets live in memory.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use semaphore_core::backend::{SearchBackend, SessionBackend, ThreadsBackend};
use semaphore_core::lifecycle::ConnectionState;
use semaphore_core::model::{
    Conversation, FileBody, ListOp, LoadState, MessageDraft, MessageRow, OutgoingFile, SearchScope,
    SendState, SessionState,
};
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};
use semaphore_core::{Core, Services};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource};
use semaphore_net::socket::SocketConfig;
use semaphore_net::{ClientInfo, HttpBackend, SocketRealtime};
use semaphore_wire::types as wire;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const CHANNEL: &str = "channel-13";
const COMMUNITY: &str = "community-1";

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl MemSecrets {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }
}

impl SecretStore for MemSecrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        Ok(self.get(&key))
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

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);
impl EventSink for Recorder {
    fn on_event(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

/// Waits for a condition, polling, for at most 10 s.
async fn until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn refresh_calls(server: &FakeServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|record| {
            matches!(
                record,
                Record::Http {
                    operation: Some("AuthController_refresh"),
                    ..
                }
            )
        })
        .count()
}

fn status_count(server: &FakeServer, status: u16) -> usize {
    server
        .requests()
        .iter()
        .filter(|record| matches!(record, Record::Http { status: s, .. } if *s == status))
        .count()
}

fn handshakes(server: &FakeServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|record| matches!(record, Record::Socket { event, .. } if event == "handshake"))
        .count()
}

struct Rig {
    server: FakeServer,
    core: Core,
    backend: HttpBackend,
    secrets: Arc<MemSecrets>,
    events: Arc<Recorder>,
}

impl Rig {
    async fn new() -> Self {
        let server = FakeServer::start(ScenarioSource::Named("big-community"))
            .await
            .expect("the scenario loads");
        let secrets = Arc::new(MemSecrets::default());
        let backend = HttpBackend::new(secrets.clone(), ClientInfo::desktop());
        let mut config = SocketConfig::new("unused");
        config.reconnect_delay = Duration::from_millis(50);
        config.reconnect_delay_max = Duration::from_millis(200);
        let realtime = SocketRealtime::new(config, backend.clone());
        let events = Arc::new(Recorder::default());
        let core = Core::with_services(
            Arc::new(WallClock),
            events.clone(),
            Services {
                backend: Arc::new(backend.clone()),
                realtime: realtime.clone(),
                media: None,
            },
        );
        realtime.attach(core.clone());
        let driver = core.clone();
        tokio::spawn(async move { driver.drive().await });
        Self {
            server,
            core,
            backend,
            secrets,
            events,
        }
    }

    async fn sign_in(&self) {
        self.core
            .sign_in(self.server.base_url(), "me".into(), "pw".into())
            .await
            .unwrap();
        until("sign-in", || {
            matches!(self.core.session(), SessionState::SignedIn { .. })
        })
        .await;
        until("the socket", || {
            self.core.connection() == ConnectionState::Connected
        })
        .await;
    }

    fn refresh_key(&self) -> String {
        format!("refresh-token:{}", self.server.base_url())
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.core.shutdown();
    }
}

/// The rows a UI would show, built from `MessagesChanged` ops.
fn rows(events: &Recorder, conversation: &Conversation) -> Vec<MessageRow> {
    let mut rows: Vec<MessageRow> = Vec::new();
    for event in events.0.lock().unwrap().iter() {
        let CoreEvent::MessagesChanged {
            conversation: changed,
            ops,
        } = event
        else {
            continue;
        };
        if changed != conversation {
            continue;
        }
        for op in ops {
            match op {
                ListOp::Reset { rows: new } => rows = new.clone(),
                ListOp::Insert { index, rows: new } => {
                    rows.splice(*index as usize..*index as usize, new.clone());
                }
                ListOp::Remove { index, count } => {
                    rows.drain(*index as usize..(*index + *count) as usize);
                }
                ListOp::Replace { index, rows: new } => {
                    for (offset, row) in new.iter().enumerate() {
                        rows[*index as usize + offset] = row.clone();
                    }
                }
            }
        }
    }
    rows
}

#[tokio::test]
async fn signs_in_loads_channels_and_sends_a_message_to_its_ack() {
    let rig = Rig::new().await;
    rig.sign_in().await;

    until("communities", || !rig.core.communities().is_empty()).await;
    until("channels", || {
        !rig.core.channels(COMMUNITY.into()).is_empty()
    })
    .await;

    let conversation = Conversation::Channel { id: CHANNEL.into() };
    rig.core
        .open_conversation(conversation.clone())
        .await
        .unwrap();
    let nonce = rig
        .core
        .send_message(
            conversation.clone(),
            MessageDraft {
                text: "hello over the wire".into(),
                ..MessageDraft::default()
            },
        )
        .await
        .unwrap();
    until("the ack", || {
        rows(&rig.events, &conversation).iter().any(|row| {
            row.client_nonce.as_deref() == Some(nonce.as_str())
                && row.id.is_some()
                && row.send_state == SendState::Sent
        })
    })
    .await;
    let row = rows(&rig.events, &conversation)
        .into_iter()
        .find(|row| row.client_nonce.as_deref() == Some(nonce.as_str()))
        .unwrap();
    assert_eq!(row.display, "hello over the wire");

    // The refresh token is kept per server, and never reaches core.
    assert_eq!(
        rig.secrets.get(&rig.refresh_key()).as_deref(),
        Some("fake-refresh-token")
    );

    // Signing out forgets it, here and in the store.
    rig.core.sign_out().await.unwrap();
    assert_eq!(rig.core.session(), SessionState::SignedOut);
    assert_eq!(rig.secrets.get(&rig.refresh_key()), None);
    assert!(rig.backend.access_token().is_none());
}

/// The upload's reply is decoded as the server sends it (no storage paths), and the file is then
/// attached to the message.
#[tokio::test]
async fn sends_a_message_with_a_file_to_its_attachment() {
    let rig = Rig::new().await;
    rig.sign_in().await;
    let conversation = Conversation::Channel { id: CHANNEL.into() };
    rig.core
        .open_conversation(conversation.clone())
        .await
        .unwrap();
    let nonce = rig
        .core
        .send_message(
            conversation.clone(),
            MessageDraft {
                text: "a file over the wire".into(),
                files: vec![OutgoingFile {
                    name: "notes.txt".into(),
                    mime_type: "text/plain".into(),
                    body: FileBody::Bytes(b"notes".to_vec()),
                }],
                ..MessageDraft::default()
            },
        )
        .await
        .unwrap();
    until("the attachment", || {
        rows(&rig.events, &conversation).iter().any(|row| {
            row.client_nonce.as_deref() == Some(nonce.as_str())
                && row.send_state == SendState::Sent
                && row.pending_attachments == 0
                && row.attachments.iter().any(|a| a.filename == "notes.txt")
        })
    })
    .await;
}

#[tokio::test]
async fn a_dropped_socket_reconnects_and_resyncs() {
    let rig = Rig::new().await;
    rig.sign_in().await;
    rig.core
        .open_conversation(Conversation::Channel { id: CHANNEL.into() })
        .await
        .unwrap();
    let before = handshakes(&rig.server);
    let events_before = rig.events.0.lock().unwrap().len();

    rig.server.drop_connections().await;

    until("a second handshake", || handshakes(&rig.server) > before).await;
    until("the resync", || {
        rig.events.0.lock().unwrap()[events_before..]
            .iter()
            .any(|event| matches!(event, CoreEvent::QueriesInvalidated { .. }))
    })
    .await;
    until("the socket back", || {
        rig.core.connection() == ConnectionState::Connected
    })
    .await;
    // The open window was refetched, not just marked.
    until("the window refetch", || {
        rig.server
            .requests()
            .iter()
            .filter(|record| {
                matches!(
                    record,
                    Record::Http {
                        operation: Some("MessagesController_findAllForChannel"),
                        ..
                    }
                )
            })
            .count()
            >= 2
    })
    .await;
}

#[tokio::test]
async fn an_expired_access_token_refreshes_once_for_concurrent_callers() {
    let rig = Rig::new().await;
    rig.sign_in().await;
    assert_eq!(refresh_calls(&rig.server), 0);
    let held = rig.backend.access_token().unwrap();

    rig.server.expire_access_token();
    let callers: Vec<_> = (0..8)
        .map(|_| {
            let backend = rig.backend.clone();
            tokio::spawn(async move { backend.user_controller_get_profile().await })
        })
        .collect();
    for caller in callers {
        caller
            .await
            .unwrap()
            .expect("each caller retries after the refresh");
    }

    assert_eq!(
        refresh_calls(&rig.server),
        1,
        "one refresh for eight callers"
    );
    assert!(status_count(&rig.server, 401) >= 1);
    assert_ne!(rig.backend.access_token().unwrap(), held);
    // The new token is in use: no more 401s.
    let refused = status_count(&rig.server, 401);
    rig.backend.user_controller_get_profile().await.unwrap();
    assert_eq!(status_count(&rig.server, 401), refused);
    assert_eq!(refresh_calls(&rig.server), 1);
}

#[tokio::test]
async fn a_rejected_refresh_returns_its_error_and_does_not_loop() {
    let rig = Rig::new().await;
    rig.sign_in().await;
    let access = rig.backend.access_token().unwrap();

    rig.server.expire_access_token();
    rig.server
        .fail_route("AuthController_refresh", 401, "UNAUTHENTICATED");
    let callers: Vec<_> = (0..4)
        .map(|_| {
            let backend = rig.backend.clone();
            tokio::spawn(async move { backend.user_controller_get_profile().await })
        })
        .collect();
    for caller in callers {
        let error = caller.await.unwrap().expect_err("the session is gone");
        assert_eq!(error.status, 401);
        assert_eq!(error.code.as_str(), "UNAUTHENTICATED");
        assert!(!error.to_string().contains(&access));
    }

    assert_eq!(refresh_calls(&rig.server), 1, "no second attempt");
    // The session ended here: tokens dropped, stored token deleted, and a later call fails
    // without a refresh to attempt.
    assert!(rig.backend.access_token().is_none());
    assert_eq!(rig.secrets.get(&rig.refresh_key()), None);
    let error = rig.backend.user_controller_get_profile().await.unwrap_err();
    assert_eq!(error.status, 401);
    assert_eq!(refresh_calls(&rig.server), 1);
}

#[tokio::test]
async fn auth_lost_on_the_socket_signs_core_out() {
    let rig = Rig::new().await;
    rig.sign_in().await;

    // The server stops accepting the token, refuses the refresh, and cuts the socket.
    rig.server.expire_access_token();
    rig.server
        .fail_route("AuthController_refresh", 401, "UNAUTHENTICATED");
    rig.server.drop_connections().await;

    until("the forced sign-out", || {
        rig.core.session() == SessionState::SignedOut
    })
    .await;
    assert!(rig.core.communities().is_empty());
    assert_eq!(refresh_calls(&rig.server), 1);
}

/// Answers each request with `respond(request line)` and keeps what it was sent.
struct Stub {
    url: String,
    requests: Arc<Mutex<Vec<(String, String)>>>,
    /// The same request heads as `requests`, in the case they arrived in.
    raw_heads: Arc<Mutex<Vec<String>>>,
}

async fn stub(respond: fn(&str) -> (u16, &'static str)) -> Stub {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    let raw_heads = Arc::new(Mutex::new(Vec::new()));
    let raw_seen = raw_heads.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let seen = seen.clone();
            let raw_seen = raw_seen.clone();
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let (head_end, length) = loop {
                    let mut chunk = [0u8; 4096];
                    let read = stream.read(&mut chunk).await.unwrap_or(0);
                    if read == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&buffer).to_lowercase();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text[..end]
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length: "))
                            .and_then(|value| value.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        break (end + 4, length);
                    }
                };
                while buffer.len() < head_end + length {
                    let mut chunk = [0u8; 4096];
                    let read = stream.read(&mut chunk).await.unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                }
                let raw_head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
                let head = raw_head.to_lowercase();
                let body = String::from_utf8_lossy(&buffer[head_end..]).into_owned();
                let (status, reply) = respond(head.lines().next().unwrap_or_default());
                seen.lock().unwrap().push((head, body));
                raw_seen.lock().unwrap().push(raw_head);
                let response = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    Stub {
        url,
        requests,
        raw_heads,
    }
}

fn auth_stub(line: &str) -> (u16, &'static str) {
    if line.starts_with("post /api/auth/login") {
        (
            200,
            r#"{"accessToken":"access-1","refreshToken":"refresh-1"}"#,
        )
    } else if line.starts_with("post /api/auth/refresh") {
        (
            200,
            r#"{"accessToken":"access-2","refreshToken":"refresh-2"}"#,
        )
    } else {
        (
            404,
            r#"{"statusCode":404,"message":"none","errorCode":"NOT_FOUND","retryable":false}"#,
        )
    }
}

#[tokio::test]
async fn requests_carry_the_native_client_identity_and_the_held_tokens() {
    let stub = stub(auth_stub).await;
    let secrets = Arc::new(MemSecrets::default());
    let backend = HttpBackend::new(secrets.clone(), ClientInfo::desktop());
    backend.set_server_url(stub.url.clone());

    let login = backend
        .auth_controller_login(wire::LoginRequestDto {
            username: "me".into(),
            password: "pw".into(),
        })
        .await
        .unwrap();
    assert_eq!(login.access_token, "access-1");
    assert!(
        login.refresh_token.is_none(),
        "core never sees the refresh token"
    );
    let _ = backend.user_controller_get_profile().await;
    // An empty refresh token means the held one.
    let refreshed = backend
        .auth_controller_refresh(wire::RefreshRequestDto {
            refresh_token: None,
        })
        .await
        .unwrap();
    assert_eq!(refreshed.access_token, "access-2");
    assert!(refreshed.refresh_token.is_none());
    let _ = backend.user_controller_get_profile().await;

    let requests = stub.requests.lock().unwrap().clone();
    let (login_head, _) = &requests[0];
    assert!(
        login_head.contains("x-client-type: desktop-native"),
        "{login_head}"
    );
    // The desktop identity, as literals: changing the constants must fail this. The stub's
    // `requests` are lowercased, so these lines are read from `raw_heads`, which keep their case.
    let raw_login = stub.raw_heads.lock().unwrap()[0].clone();
    let raw_lines: Vec<&str> = raw_login.split("\r\n").collect();
    let user_agent = format!("user-agent: Semaphore-Native/{}", env!("CARGO_PKG_VERSION"));
    assert!(raw_lines.contains(&user_agent.as_str()), "{raw_login}");
    #[cfg(target_os = "linux")]
    assert!(
        raw_lines.contains(&"x-device-name: Semaphore Desktop on Linux"),
        "{raw_login}"
    );
    let device_id = login_head
        .lines()
        .find_map(|line| line.strip_prefix("x-device-id: "))
        .expect("a device id");
    assert!(device_id.parse::<uuid::Uuid>().is_ok(), "{device_id}");
    assert!(!login_head.contains("authorization"), "{login_head}");

    let (profile_head, _) = &requests[1];
    assert!(
        profile_head.contains("authorization: bearer access-1"),
        "{profile_head}"
    );
    // The identity headers are the sign-in and refresh operations' parameters, nobody else's.
    assert!(!profile_head.contains("x-client-type"), "{profile_head}");
    assert!(!profile_head.contains("x-device-id"), "{profile_head}");
    let raw_profile = stub.raw_heads.lock().unwrap()[1].clone();
    assert!(
        raw_profile.split("\r\n").any(|line| line == user_agent),
        "{raw_profile}"
    );

    let (refresh_head, refresh_body) = &requests[2];
    assert!(refresh_body.contains("refresh-1"), "{refresh_body}");
    assert!(!refresh_head.contains("authorization"), "{refresh_head}");
    assert!(refresh_head.contains("x-client-type: desktop-native"));
    assert!(
        refresh_head.contains(&format!("x-device-id: {device_id}")),
        "{refresh_head}"
    );

    let (profile_head, _) = &requests[3];
    assert!(
        profile_head.contains("authorization: bearer access-2"),
        "{profile_head}"
    );

    // Rotated tokens replaced the held ones, and the store has the latest.
    assert_eq!(
        secrets
            .get(&format!("refresh-token:{}", stub.url))
            .as_deref(),
        Some("refresh-2")
    );
    // The same install keeps its device id.
    let again = HttpBackend::new(secrets.clone(), ClientInfo::desktop());
    again.set_server_url(stub.url.clone());
    let _ = again
        .auth_controller_login(wire::LoginRequestDto {
            username: "me".into(),
            password: "pw".into(),
        })
        .await;
    let (head, _) = stub.requests.lock().unwrap().last().unwrap().clone();
    assert!(
        head.contains(&format!("x-device-id: {device_id}")),
        "{head}"
    );
}

#[tokio::test]
async fn a_mobile_client_sends_its_own_identity_on_every_operation_that_takes_one() {
    let stub = stub(auth_stub).await;
    let backend = HttpBackend::new(
        Arc::new(MemSecrets::default()),
        ClientInfo::mobile("Semaphore-Android/0.0.0", "María’s Galaxy").unwrap(),
    );
    backend.set_server_url(stub.url.clone());

    backend
        .auth_controller_login(wire::LoginRequestDto {
            username: "me".into(),
            password: "pw".into(),
        })
        .await
        .unwrap();
    backend
        .auth_controller_refresh(wire::RefreshRequestDto {
            refresh_token: None,
        })
        .await
        .unwrap();
    // The contract's third operation that takes the identity headers: its answer doesn't matter
    // here, only that the headers went out.
    let _ = backend
        .auth_controller_redeem_desktop_login(wire::DesktopLoginTokenRequestDto {
            code: "a".repeat(43).parse().expect("a code the contract accepts"),
            code_verifier: "b".repeat(43).parse().expect("a verifier it accepts"),
        })
        .await;

    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 3, "{requests:?}");
    let operations = [
        "post /api/auth/login",
        "post /api/auth/refresh",
        "post /api/auth/desktop/token",
    ];
    for ((head, _), operation) in requests.iter().zip(operations) {
        assert!(head.starts_with(operation), "{operation}: {head}");
        // The backend's own spelling: `isNativeClientType` in
        // backend/src/auth/client-type.util.ts.
        assert!(head.contains("x-client-type: mobile-native"), "{head}");
        assert!(
            head.contains("user-agent: semaphore-android/0.0.0"),
            "{head}"
        );
    }
    // The name goes out as the contract's percent-encoded UTF-8, in the case it was encoded in.
    let raw_heads = stub.raw_heads.lock().unwrap().clone();
    for head in &raw_heads {
        assert!(
            head.split("\r\n")
                .any(|line| line == "x-device-name: Mar%C3%ADa%E2%80%99s%20Galaxy"),
            "{head}"
        );
    }
}

#[tokio::test]
async fn tokens_stay_out_of_debug_output_and_errors() {
    let stub = stub(auth_stub).await;
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), ClientInfo::desktop());
    backend.set_server_url(stub.url.clone());
    backend
        .auth_controller_login(wire::LoginRequestDto {
            username: "me".into(),
            password: "pw".into(),
        })
        .await
        .unwrap();

    let debug = format!("{backend:?}");
    assert!(debug.contains("HttpBackend"));
    for secret in ["access-1", "refresh-1"] {
        assert!(!debug.contains(secret), "{debug}");
    }
    let error = backend.user_controller_get_profile().await.unwrap_err();
    for text in [error.to_string(), format!("{error:?}")] {
        for secret in ["access-1", "refresh-1"] {
            assert!(!text.contains(secret), "{text}");
        }
    }
}

// --- W1 part B: threads, search and links ---

const PARENT: &str = "msg-48";

/// How many requests to an operation answered with this status.
fn answered(server: &FakeServer, operation: &str, status: u16) -> usize {
    server
        .requests()
        .iter()
        .filter(|record| {
            matches!(record, Record::Http { operation: Some(op), status: s, .. }
                if *op == operation && *s == status)
        })
        .count()
}

#[tokio::test]
async fn thread_metadata_and_subscriptions_round_trip() {
    let rig = Rig::new().await;
    rig.sign_in().await;
    rig.core.thread_info(PARENT.into());
    until("metadata", || {
        rig.core.thread_info(PARENT.into()).state == LoadState::Ready
    })
    .await;
    let info = rig.core.thread_info(PARENT.into());
    assert!(!info.subscribed, "I wrote neither the parent nor a reply");
    assert_eq!(info.reply_count, 4);
    assert!(info.last_reply_at_ms.is_some());

    rig.core
        .set_thread_subscribed(PARENT.into(), true)
        .await
        .unwrap();
    assert!(rig.core.thread_info(PARENT.into()).subscribed);
    until("the refetch", || {
        answered(&rig.server, "ThreadsController_getMetadata", 200) == 2
    })
    .await;
    assert_eq!(answered(&rig.server, "ThreadsController_subscribe", 204), 1);
    assert!(rig.core.thread_info(PARENT.into()).subscribed);

    rig.core
        .set_thread_subscribed(PARENT.into(), false)
        .await
        .unwrap();
    assert_eq!(
        answered(&rig.server, "ThreadsController_unsubscribe", 204),
        1
    );
    until("the second refetch", || {
        answered(&rig.server, "ThreadsController_getMetadata", 200) == 3
    })
    .await;
    assert!(!rig.core.thread_info(PARENT.into()).subscribed);

    // A 204 decodes as `()`, straight from the backend too.
    assert_eq!(
        rig.backend
            .threads_controller_subscribe(PARENT.into())
            .await,
        Ok(())
    );
    assert_eq!(
        rig.backend
            .threads_controller_unsubscribe(PARENT.into())
            .await,
        Ok(())
    );
    let meta = rig
        .backend
        .threads_controller_get_metadata(PARENT.into())
        .await
        .unwrap();
    assert!(!meta.is_subscribed);
}

#[tokio::test]
async fn a_failed_subscribe_rolls_back() {
    let rig = Rig::new().await;
    rig.sign_in().await;
    rig.core.thread_info(PARENT.into());
    until("metadata", || {
        rig.core.thread_info(PARENT.into()).state == LoadState::Ready
    })
    .await;
    rig.server
        .fail_route("ThreadsController_subscribe", 503, "SERVICE_UNAVAILABLE");
    let error = rig
        .core
        .set_thread_subscribed(PARENT.into(), true)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("SERVICE_UNAVAILABLE"), "{error}");
    assert!(!rig.core.thread_info(PARENT.into()).subscribed);
    until("the refetch", || {
        answered(&rig.server, "ThreadsController_getMetadata", 200) == 2
    })
    .await;
    assert!(!rig.core.thread_info(PARENT.into()).subscribed);
}

#[tokio::test]
async fn a_missing_thread_reads_as_not_found() {
    let rig = Rig::new().await;
    rig.sign_in().await;
    rig.core.thread_info("no-such-message".into());
    until("the failure", || {
        matches!(rig.core.thread_info("no-such-message".into()).state,
            LoadState::Failed { error } if error.code == "NOT_FOUND")
    })
    .await;
    let error = rig
        .core
        .set_thread_subscribed("no-such-message".into(), true)
        .await
        .unwrap_err();
    assert!(error.to_string().starts_with("NOT_FOUND"), "{error}");
}

#[tokio::test]
async fn a_thread_opens_with_its_replies() {
    let rig = Rig::new().await;
    rig.sign_in().await;
    let thread = Conversation::Thread {
        parent_message_id: PARENT.into(),
    };
    rig.core.open_conversation(thread.clone()).await.unwrap();
    let ids: Vec<String> = rows(&rig.events, &thread)
        .into_iter()
        .filter_map(|row| row.id)
        .collect();
    assert_eq!(ids, ["msg-197", "msg-198", "msg-199", "msg-200"]);
    assert_eq!(
        answered(&rig.server, "ThreadsController_getReplies", 200),
        1
    );
}

#[tokio::test]
async fn search_finds_messages_in_each_scope() {
    let rig = Rig::new().await;
    rig.sign_in().await;

    let hits = rig
        .core
        .search_messages(
            SearchScope::Channel { id: CHANNEL.into() },
            "plan before next WEEK".into(),
            Some(10),
        )
        .await
        .unwrap();
    let ids: Vec<&str> = hits
        .iter()
        .filter_map(|hit| hit.row.id.as_deref())
        .collect();
    assert_eq!(hits.len(), 3, "{ids:?}");
    assert!(
        ids.contains(&"msg-197") && ids.contains(&"msg-198"),
        "{ids:?}"
    );
    let reply = hits
        .iter()
        .find(|hit| hit.row.id.as_deref() == Some("msg-197"))
        .unwrap();
    assert_eq!(reply.parent_message_id.as_deref(), Some(PARENT));
    assert!(
        hits.iter()
            .all(|hit| hit.conversation == Conversation::Channel { id: CHANNEL.into() })
    );
    assert!(
        hits.windows(2)
            .all(|pair| pair[0].row.sent_at_ms >= pair[1].row.sent_at_ms)
    );

    let hits = rig
        .core
        .search_messages(
            SearchScope::DirectMessage { id: "dm-1".into() },
            "step away for lunch".into(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].row.id.as_deref(), Some("msg-203"));
    assert_eq!(
        hits[0].conversation,
        Conversation::DirectMessage { id: "dm-1".into() }
    );

    let hits = rig
        .core
        .search_messages(
            SearchScope::Community {
                id: COMMUNITY.into(),
            },
            "plan before next week".into(),
            Some(50),
        )
        .await
        .unwrap();
    let general: Vec<_> = hits
        .iter()
        .filter(|hit| hit.conversation == Conversation::Channel { id: CHANNEL.into() })
        .collect();
    assert_eq!(general.len(), 3);
    assert!(
        general
            .iter()
            .all(|hit| hit.channel_name.as_deref() == Some("general"))
    );

    // The raw calls, as the backend sees them.
    assert_eq!(
        rig.backend
            .messages_controller_search_channel_messages(
                CHANNEL.into(),
                "zzz-nothing".into(),
                None,
                None,
            )
            .await
            .unwrap()
            .items
            .len(),
        0
    );
    for operation in [
        "MessagesController_searchChannelMessages",
        "MessagesController_searchDirectMessages",
        "MessagesController_searchCommunityMessages",
    ] {
        assert!(answered(&rig.server, operation, 200) >= 1, "{operation}");
    }

    // A blank query never reaches the server.
    let before = rig.server.requests().len();
    let hits = rig
        .core
        .search_messages(
            SearchScope::Channel { id: CHANNEL.into() },
            "  ".into(),
            None,
        )
        .await
        .unwrap();
    assert!(hits.is_empty());
    assert_eq!(rig.server.requests().len(), before);

    rig.server.fail_route(
        "MessagesController_searchCommunityMessages",
        500,
        "INTERNAL_ERROR",
    );
    assert!(
        rig.core
            .search_messages(
                SearchScope::Community {
                    id: COMMUNITY.into()
                },
                "plan".into(),
                None,
            )
            .await
            .is_err()
    );
}

/// The search routes page through the real client: the cursor comes back in a response header,
/// which the generated client keeps, and the second page continues after the first.
#[tokio::test]
async fn search_pages_through_the_real_backend() {
    let rig = Rig::new().await;
    rig.sign_in().await;

    let first = rig
        .backend
        .messages_controller_search_channel_messages(
            CHANNEL.into(),
            "plan before next week".into(),
            Some(2),
            None,
        )
        .await
        .unwrap();
    let ids: Vec<&str> = first
        .items
        .iter()
        .map(|message| message.id.as_str())
        .collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    let cursor = first
        .next
        .clone()
        .expect("a full page carries the next page's cursor");

    let second = rig
        .backend
        .messages_controller_search_channel_messages(
            CHANNEL.into(),
            "plan before next week".into(),
            Some(2),
            Some(cursor),
        )
        .await
        .unwrap();
    let second_ids: Vec<&str> = second
        .items
        .iter()
        .map(|message| message.id.as_str())
        .collect();
    assert_eq!(second_ids.len(), 1, "{second_ids:?}");
    assert!(second.next.is_none(), "a short page is the last one");
    assert!(
        ids.iter().all(|id| !second_ids.contains(id)),
        "the pages don't overlap: {ids:?} then {second_ids:?}"
    );
}

#[tokio::test]
async fn a_message_link_opens_the_message_and_its_thread() {
    let rig = Rig::new().await;
    rig.sign_in().await;
    let base = rig.server.base_url();
    let channel = Conversation::Channel { id: CHANNEL.into() };
    let thread = Conversation::Thread {
        parent_message_id: PARENT.into(),
    };
    let opened = rig
        .core
        .open_message_link(
            format!("{base}/community/{COMMUNITY}/channel/{CHANNEL}?highlight=msg-197"),
            Some(PARENT.into()),
        )
        .await
        .unwrap();
    assert_eq!(opened, channel);
    assert!(
        rows(&rig.events, &channel)
            .iter()
            .any(|row| row.id.as_deref() == Some(PARENT))
    );
    assert_eq!(rows(&rig.events, &thread).len(), 4);
    assert_eq!(
        answered(&rig.server, "MessagesController_findAroundForChannel", 200),
        1
    );

    let error = rig
        .core
        .open_message_link(
            format!("{base}/community/{COMMUNITY}/channel/{CHANNEL}?highlight=msg-gone"),
            None,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&error, CoreError::Server { code, status: 404, .. } if code == "NOT_FOUND"),
        "{error:?}"
    );
}

/// An uploaded picture's measurements travel over the real HTTP upload and the socket's
/// `updateMessage` into the row, and the thumbnail route answers what the row says exists.
#[tokio::test]
async fn an_uploaded_large_image_comes_back_measured_on_its_message() {
    const PORTRAIT: &[u8] = include_bytes!("../../../rigs/slice/fixtures/portrait.png");
    let rig = Rig::new().await;
    rig.sign_in().await;
    let conversation = Conversation::Channel { id: CHANNEL.into() };
    rig.core
        .open_conversation(conversation.clone())
        .await
        .unwrap();
    let nonce = rig
        .core
        .send_message(
            conversation.clone(),
            MessageDraft {
                text: "a portrait".into(),
                files: vec![semaphore_core::model::OutgoingFile {
                    name: "portrait.png".into(),
                    mime_type: "image/png".into(),
                    body: semaphore_core::model::FileBody::Bytes(PORTRAIT.to_vec()),
                }],
                ..MessageDraft::default()
            },
        )
        .await
        .unwrap();
    until("the picture attached and acked", || {
        rows(&rig.events, &conversation).iter().any(|row| {
            row.client_nonce.as_deref() == Some(nonce.as_str())
                && row.send_state == SendState::Sent
                && row.attachments.len() == 1
                && row.attachments[0].has_thumbnail
        })
    })
    .await;
    let row = rows(&rig.events, &conversation)
        .into_iter()
        .find(|row| row.client_nonce.as_deref() == Some(nonce.as_str()))
        .expect("the sent row");
    let attachment = &row.attachments[0];
    assert_eq!(attachment.filename, "portrait.png");
    assert_eq!(
        (attachment.width, attachment.height),
        (Some(600), Some(1200))
    );

    let thumbnail = rig
        .core
        .file(attachment.file_id.clone(), true)
        .await
        .unwrap();
    assert_eq!(&thumbnail[..8], b"\x89PNG\r\n\x1a\n");
    assert!(rig.server.requests().iter().any(|record| matches!(
        record,
        Record::Http {
            operation: Some("FileController_getFileThumbnail"),
            status: 200,
            ..
        }
    )));
}

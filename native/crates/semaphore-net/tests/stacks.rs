//! Several servers at once ([`open_server`]): two `semaphore-fake-server`s whose data sets hand
//! out the same ids, each behind a proxy that keeps every byte sent to it.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use semaphore_core::Core;
use semaphore_core::backend::SessionStorage;
use semaphore_core::lifecycle::ConnectionState;
use semaphore_core::model::{
    Conversation, FileBody, ListOp, MessageDraft, MessageRow, OutgoingFile, SendState, SessionState,
};
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};
use semaphore_core::servers::{self, ServerEntry, ServerList};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource};
use semaphore_net::socket::SocketConfig;
use semaphore_net::{AlreadyOpen, ClientInfo, ServerAt, ServerStack, Shared, open_server};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::sync::watch;

const CHANNEL: &str = "channel-13";

#[derive(Default)]
struct MemSecrets(
    Mutex<HashMap<String, String>>,
    /// A key that cannot be read.
    Mutex<Option<String>>,
);

impl MemSecrets {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }
}

impl SecretStore for MemSecrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        if self.1.lock().unwrap().as_ref() == Some(&key) {
            return Err(CoreError::Failed {
                message: "locked".into(),
            });
        }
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

#[derive(Clone, Copy, PartialEq)]
enum Line {
    Up,
    /// Connections stay, nothing more gets through.
    Stalled,
    /// Connections are dropped, new ones too.
    Down,
}

/// Stands in front of a fake server.
struct Proxy {
    url: String,
    sent: Arc<Mutex<Vec<u8>>>,
    open: Arc<AtomicUsize>,
    line: watch::Sender<Line>,
}

impl Proxy {
    async fn new(server: &FakeServer) -> Self {
        let upstream = server.base_url().trim_start_matches("http://").to_owned();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let open = Arc::new(AtomicUsize::new(0));
        let line = watch::Sender::new(Line::Up);
        let (kept, counted, watched) = (sent.clone(), open.clone(), line.clone());
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                if *watched.borrow() == Line::Down {
                    continue;
                }
                let server = TcpStream::connect(&upstream).await.unwrap();
                let (kept, counted) = (kept.clone(), counted.clone());
                let mut down = watched.subscribe();
                let (up, back) = (watched.subscribe(), watched.subscribe());
                tokio::spawn(async move {
                    counted.fetch_add(1, Ordering::SeqCst);
                    let (from_client, to_client) = client.into_split();
                    let (from_server, to_server) = server.into_split();
                    tokio::select! {
                        () = pipe(from_client, to_server, up, Some(kept)) => {}
                        () = pipe(from_server, to_client, back, None) => {}
                        _ = down.wait_for(|line| *line == Line::Down) => {}
                    }
                    counted.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Self {
            url,
            sent,
            open,
            line,
        }
    }

    fn open(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }

    fn set(&self, line: Line) {
        self.line.send_replace(line);
    }

    /// Everything the server was told: the bytes of every request (a socket's frames are masked
    /// there, so its records too).
    fn heard(&self, server: &FakeServer) -> String {
        let bytes = String::from_utf8_lossy(&self.sent.lock().unwrap()).into_owned();
        bytes + &serde_json::to_string(&server.requests()).unwrap()
    }
}

async fn pipe(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    mut line: watch::Receiver<Line>,
    kept: Option<Arc<Mutex<Vec<u8>>>>,
) {
    let mut buffer = vec![0; 16 * 1024];
    while let Ok(read @ 1..) = from.read(&mut buffer).await {
        if line.wait_for(|line| *line != Line::Stalled).await.is_err() {
            return;
        }
        if let Some(kept) = &kept {
            kept.lock().unwrap().extend_from_slice(&buffer[..read]);
        }
        if to.write_all(&buffer[..read]).await.is_err() {
            return;
        }
    }
}

async fn until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The servers run on the test's runtime, the stacks on one of their own, as an app's do.
fn run<F: Future<Output = ()>>(test: impl FnOnce(tokio::runtime::Handle) -> F) {
    semaphore_net::install_crypto_provider();
    let net = runtime();
    let servers = runtime();
    servers.block_on(async {
        tokio::time::timeout(Duration::from_secs(60), test(net.handle().clone()))
            .await
            .expect("the test finishes");
    });
    net.shutdown_background();
}

fn runtime() -> Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

struct Server {
    fake: FakeServer,
    proxy: Proxy,
}

impl Server {
    async fn new(source: ScenarioSource) -> Self {
        let fake = FakeServer::start(source).await.expect("the scenario loads");
        let proxy = Proxy::new(&fake).await;
        Self { fake, proxy }
    }

    async fn pair() -> (Self, Self) {
        let named = || ScenarioSource::Named("big-community");
        (
            Self::new(named()).await,
            Self::new(ScenarioSource::Second(Box::new(named()))).await,
        )
    }

    fn entry(&self) -> ServerEntry {
        let mut list = ServerList::default();
        list.signed_in(&self.proxy.url, "someone", "me", None);
        list.servers.remove(0)
    }

    fn handshakes(&self) -> usize {
        self.fake
            .requests()
            .iter()
            .filter(|record| matches!(record, Record::Socket { event, .. } if event == "handshake"))
            .count()
    }
}

fn shared(net: &tokio::runtime::Handle, secrets: &Arc<MemSecrets>, legacy: Option<&str>) -> Shared {
    let mut socket = SocketConfig::new("unused");
    socket.reconnect_delay = Duration::from_millis(50);
    socket.reconnect_delay_max = Duration::from_millis(200);
    Shared::new(
        net.clone(),
        Arc::new(WallClock),
        secrets.clone(),
        ClientInfo::desktop(),
        "test".into(),
        legacy,
    )
    .with_socket_config(socket)
}

struct App {
    stack: ServerStack,
    events: Arc<Recorder>,
}

impl App {
    fn open(shared: &Shared, at: ServerAt<'_>) -> Self {
        let events = Arc::new(Recorder::default());
        let stack = open_server(shared, at, events.clone(), None).expect("not open yet");
        Self { stack, events }
    }

    fn listed(shared: &Shared, server: &Server) -> Self {
        Self::open(shared, ServerAt::Listed(&server.entry()))
    }

    fn core(&self) -> &Core {
        self.stack.core()
    }

    async fn connected(&self) {
        until("a session", || {
            matches!(self.core().session(), SessionState::SignedIn { .. })
        })
        .await;
        until("the socket", || {
            self.core().connection() == ConnectionState::Connected
        })
        .await;
    }

    async fn sign_in(&self, server: &Server) {
        self.core()
            .sign_in(server.proxy.url.clone(), "me".into(), "pw".into())
            .await
            .unwrap();
        self.connected().await;
    }

    async fn open_channel(&self) {
        self.core().open_conversation(channel()).await.unwrap();
        until("the channel", || !self.rows().is_empty()).await;
    }

    async fn send(&self, text: &str, files: Vec<OutgoingFile>) {
        let nonce = self
            .core()
            .send_message(
                channel(),
                MessageDraft {
                    text: text.into(),
                    files,
                    ..MessageDraft::default()
                },
            )
            .await
            .unwrap();
        until("the send", || {
            self.rows().iter().any(|row| {
                row.client_nonce.as_deref() == Some(nonce.as_str())
                    && row.send_state == SendState::Sent
                    && row.pending_attachments == 0
            })
        })
        .await;
    }

    /// The channel's rows as a UI would show them.
    fn rows(&self) -> Vec<MessageRow> {
        let mut rows: Vec<MessageRow> = Vec::new();
        for event in self.events.0.lock().unwrap().iter() {
            let CoreEvent::MessagesChanged { conversation, ops } = event else {
                continue;
            };
            if *conversation != channel() {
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
}

fn channel() -> Conversation {
    Conversation::Channel { id: CHANNEL.into() }
}

fn file(name: &str) -> OutgoingFile {
    OutgoingFile {
        name: name.into(),
        mime_type: "text/plain".into(),
        body: FileBody::Bytes(b"notes".to_vec()),
    }
}

/// Claims the tokens every fake hands its first sign-in, so this server's next are its own.
async fn own_tokens(server: &Server) {
    reqwest::Client::new()
        .post(format!("{}/api/auth/login", server.fake.base_url()))
        .header("Content-Type", "application/json")
        .body(r#"{"username":"first","password":"pw"}"#)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
}

#[test]
fn nothing_of_one_server_reaches_the_other() {
    run(|net| async move {
        let (a, b) = Server::pair().await;
        own_tokens(&a).await;
        let secrets = Arc::new(MemSecrets::default());
        let shared = shared(&net, &secrets, Some(&a.proxy.url));
        let on_a = App::listed(&shared, &a);
        let on_b = App::listed(&shared, &b);
        on_a.sign_in(&a).await;
        on_b.sign_in(&b).await;
        on_a.open_channel().await;
        on_b.open_channel().await;
        let push = |app: &App, name: &str| {
            let core = app.core().clone();
            let endpoint = format!("https://push.example/{name}-endpoint");
            async move {
                core.push_subscribe(endpoint, "p256dh".into(), "auth".into(), None)
                    .await
                    .unwrap();
            }
        };
        push(&on_a, "first").await;
        push(&on_b, "other").await;
        on_a.send("to the first", vec![file("first.txt")]).await;
        on_b.send("to the other", vec![]).await;

        let file_id = on_a
            .rows()
            .iter()
            .flat_map(|row| row.attachments.clone())
            .find(|attachment| attachment.filename == "first.txt")
            .expect("the uploaded file")
            .file_id;
        let key = |what: &str, url: &str| secrets.get(&format!("{what}:{url}")).unwrap();
        let access = on_a.stack.backend().access_token().unwrap();
        let refresh = key("refresh-token", &a.proxy.url);
        let device = key("device-id", &a.proxy.url);
        assert_ne!(device, key("device-id", &b.proxy.url));

        let (heard_a, heard_b) = (a.proxy.heard(&a.fake), b.proxy.heard(&b.fake));
        for (what, value) in [
            ("access token", access.as_str()),
            ("refresh token", &refresh),
            ("device id", &device),
            ("file id", &file_id),
            ("push endpoint", "first-endpoint"),
        ] {
            assert!(!heard_b.contains(value), "the other server got A's {what}");
        }
        // The same things are seen where they belong.
        assert!(heard_a.contains(&access), "A's requests are recorded");
        assert!(heard_a.contains(&device) && heard_a.contains("first-endpoint"));
        assert!(heard_b.contains(&key("device-id", &b.proxy.url)));
        assert!(heard_b.contains("other-endpoint"));
    });
}

#[test]
fn a_listed_servers_stack_cannot_be_moved() {
    run(|net| async move {
        let (a, b) = Server::pair().await;
        let secrets = Arc::new(MemSecrets::default());
        let shared = shared(&net, &secrets, None);
        let on_a = App::listed(&shared, &a);
        on_a.sign_in(&a).await;
        let heard = a.proxy.heard(&a.fake).len();

        on_a.core()
            .sign_in(b.proxy.url.clone(), "me".into(), "for-b-only".into())
            .await
            .unwrap();
        assert!(matches!(
            on_a.core().session(),
            SessionState::SignInFailed { .. }
        ));
        assert_eq!(on_a.stack.backend().server_url(), None);
        assert!(b.fake.requests().is_empty());
        assert!(!a.proxy.heard(&a.fake)[heard..].contains("for-b-only"));

        // Back at its own address it works, and the movable stack follows core anywhere.
        on_a.sign_in(&a).await;
        let moving = App::open(&shared, ServerAt::Movable { last_server: None });
        moving.sign_in(&a).await;
        moving.sign_in(&b).await;
        assert_eq!(
            moving.stack.backend().server_url(),
            Some(b.proxy.url.clone())
        );
    });
}

#[test]
fn a_slow_or_stopped_server_leaves_the_other_working() {
    run(|net| async move {
        let (a, b) = Server::pair().await;
        let secrets = Arc::new(MemSecrets::default());
        let shared = shared(&net, &secrets, None);
        let on_a = App::listed(&shared, &a);
        let on_b = App::listed(&shared, &b);
        on_a.sign_in(&a).await;
        on_b.sign_in(&b).await;
        on_a.open_channel().await;
        // Another device of the same account on A, to hear from.
        let other_secrets = Arc::new(MemSecrets::default());
        let other = self::shared(&net, &other_secrets, None);
        let elsewhere = App::listed(&other, &a);
        elsewhere.sign_in(&a).await;
        elsewhere.open_channel().await;

        for line in [Line::Stalled, Line::Down] {
            b.proxy.set(line);
            // B has a command waiting on it.
            let waiting = on_b.core().clone();
            net.spawn(async move { waiting.open_conversation(channel()).await });
            let text = if line == Line::Down { "down" } else { "slow" };
            on_a.send(&format!("sent while B is {text}"), vec![]).await;
            elsewhere
                .send(&format!("heard while B is {text}"), vec![])
                .await;
            until("A to receive", || {
                on_a.rows()
                    .iter()
                    .any(|row| row.display == format!("heard while B is {text}"))
            })
            .await;
            assert_eq!(on_a.core().connection(), ConnectionState::Connected);
        }
    });
}

#[test]
fn closing_one_ends_its_tasks_and_sockets_and_it_opens_again() {
    run(|net| async move {
        let (a, b) = Server::pair().await;
        let secrets = Arc::new(MemSecrets::default());
        let shared = shared(&net, &secrets, None);
        let on_a = App::listed(&shared, &a);
        on_a.sign_in(&a).await;
        on_a.open_channel().await;
        let tasks = || net.metrics().num_alive_tasks();
        let mut alone = 0;
        until("A alone to settle", || {
            let now = tasks();
            std::mem::replace(&mut alone, now) == now
        })
        .await;

        let on_b = App::listed(&shared, &b);
        on_b.sign_in(&b).await;
        assert!(tasks() > alone);
        let with_socket = b.proxy.open();
        on_b.stack.close();
        on_b.stack.close();
        // The socket goes at once; pooled HTTP connections go with the backend.
        until("B's socket to go", || b.proxy.open() < with_socket).await;
        drop(on_b);
        until("B's tasks to end", || tasks() <= alone).await;
        until("B's connections to close", || b.proxy.open() == 0).await;
        assert_eq!(on_a.core().connection(), ConnectionState::Connected);
        on_a.send("after B closed", vec![]).await;

        // It opens again, on the session stored for it.
        let again = App::listed(&shared, &b);
        again
            .core()
            .restore_session(b.proxy.url.clone())
            .await
            .unwrap();
        again.connected().await;

        // Any order, A first.
        drop(on_a);
        assert_eq!(again.core().connection(), ConnectionState::Connected);
        drop(again);
        until("every connection to close", || {
            a.proxy.open() + b.proxy.open() == 0
        })
        .await;
    });
}

#[test]
fn closing_while_connecting_leaves_nothing_behind() {
    run(|net| async move {
        let (a, b) = Server::pair().await;
        let secrets = Arc::new(MemSecrets::default());
        let shared = shared(&net, &secrets, None);
        let tasks = || net.metrics().num_alive_tasks();
        until("the timer", || tasks() == 1).await;

        // While the sign-in waits for its answer.
        let on_a = App::listed(&shared, &a);
        a.fake
            .hold_responses("AuthController_login", Some(Duration::from_secs(2)));
        let (core, url) = (on_a.core().clone(), a.proxy.url.clone());
        let signing_in =
            net.spawn(async move { core.sign_in(url, "me".into(), "pw".into()).await });
        until("the request", || a.fake.held_responses() == 1).await;
        on_a.stack.close();
        signing_in.await.unwrap().unwrap();
        drop(on_a);

        // While the socket connects.
        let on_b = App::listed(&shared, &b);
        on_b.core()
            .sign_in(b.proxy.url.clone(), "me".into(), "pw".into())
            .await
            .unwrap();
        drop(on_b);

        until("only the timer to be left", || tasks() == 1).await;
        until("every connection to close", || {
            a.proxy.open() + b.proxy.open() == 0
        })
        .await;
        assert_eq!(a.handshakes(), 0);
    });
}

#[test]
fn the_one_timer_wakes_the_retries_of_every_server() {
    run(|net| async move {
        let (a, b) = Server::pair().await;
        let secrets = Arc::new(MemSecrets::default());
        let shared = shared(&net, &secrets, None);
        let apps = [
            (App::listed(&shared, &a), &a),
            (App::listed(&shared, &b), &b),
        ];
        // The timer lives as long as a stack does, not as long as `Shared` is held.
        drop(shared);
        let answered = |server: &Server, wanted: u16| {
            server
                .fake
                .requests()
                .iter()
                .filter(|record| {
                    matches!(record, Record::Http { operation, status, .. }
                        if operation.as_deref() == Some("CommunityController_findAllMine")
                            && *status == wanted)
                })
                .count()
        };
        for (app, server) in &apps {
            // No socket at all, so no new connection can be what retries it.
            server.fake.refuse_connections(true);
            // Transient, once: only a retry brings the list.
            server
                .fake
                .fail_route("CommunityController_findAllMine", 429, "RATE_LIMITED");
            app.core()
                .sign_in(server.proxy.url.clone(), "me".into(), "pw".into())
                .await
                .unwrap();
            until("a session", || {
                matches!(app.core().session(), SessionState::SignedIn { .. })
            })
            .await;
            until("the failed fetch", || answered(server, 429) == 1).await;
            // A screen read it once and shows the failure; nothing reads it again.
            assert!(app.core().communities().is_empty());
        }
        for (_, server) in &apps {
            until("the retry", || answered(server, 200) == 1).await;
        }
        for (app, _) in &apps {
            until("the communities", || !app.core().communities().is_empty()).await;
            assert_ne!(app.core().connection(), ConnectionState::Connected);
        }
    });
}

#[test]
fn what_one_servers_store_read_said_stays_that_servers() {
    run(|net| async move {
        let (a, b) = Server::pair().await;
        let secrets = Arc::new(MemSecrets::default());
        *secrets.1.lock().unwrap() = Some(format!("refresh-token:{}", a.proxy.url));
        let shared = shared(&net, &secrets, None);
        let on_a = App::listed(&shared, &a);
        assert_eq!(on_a.core().session_storage(), SessionStorage::Unavailable);
        let on_b = App::listed(&shared, &b);
        assert_eq!(on_b.core().session_storage(), SessionStorage::Stored);
        assert_eq!(on_a.core().session_storage(), SessionStorage::Unavailable);
        // Nor does B's saved token.
        on_b.sign_in(&b).await;
        assert_eq!(on_a.core().session_storage(), SessionStorage::Unavailable);
    });
}

#[test]
fn a_listed_server_is_open_only_once_at_a_time() {
    run(|net| async move {
        let (a, b) = Server::pair().await;
        let secrets = Arc::new(MemSecrets::default());
        let shared = shared(&net, &secrets, None);
        let again = |url: &str| {
            let mut entry = a.entry();
            entry.url = url.into();
            open_server(
                &shared,
                ServerAt::Listed(&entry),
                Arc::new(Recorder::default()),
                None,
            )
        };
        let first = App::listed(&shared, &a);
        assert_eq!(again(&a.proxy.url).err(), Some(AlreadyOpen));
        assert_eq!(again(&format!("{}/", a.proxy.url)).err(), Some(AlreadyOpen));
        // Another server is another address.
        let _other = App::listed(&shared, &b);
        // The refusal took nothing from the open one, and closing frees the address.
        first.sign_in(&a).await;
        first.stack.close();
        let second = again(&a.proxy.url).expect("free again");
        // Closing the old one once more leaves the address with the new one.
        first.stack.close();
        assert_eq!(again(&a.proxy.url).err(), Some(AlreadyOpen));
        drop(second);
        assert!(again(&a.proxy.url).is_ok());
    });
}

/// What 0.17.0 left: `last-server`, its refresh token and the one device id.
#[test]
fn an_upgraded_install_keeps_its_session_and_device_id_for_that_server_only() {
    run(|net| async move {
        let (a, b) = Server::pair().await;
        const DEVICE: &str = "6f1c2a9e-3b4d-4c8e-9a7b-0d1e2f3a4b5c";
        let dir = data_dir("upgrade");
        std::fs::write(dir.join("last-server"), format!("{}\n", a.proxy.url)).unwrap();
        let secrets = Arc::new(MemSecrets::default());
        for (key, value) in [
            (
                format!("refresh-token:{}", a.proxy.url),
                "fake-refresh-token",
            ),
            ("device-id".into(), DEVICE),
        ] {
            secrets.save(key, value.into()).unwrap();
        }

        servers::start(&dir, |_| None);
        let legacy = servers::legacy_address(&dir);
        assert_eq!(legacy.as_deref(), Some(a.proxy.url.as_str()));
        let shared = shared(&net, &secrets, legacy.as_deref());
        // B opens first: the old id still isn't its.
        let on_b = App::listed(&shared, &b);
        on_b.sign_in(&b).await;
        let on_a = App::open(
            &shared,
            ServerAt::Movable {
                last_server: legacy.as_deref(),
            },
        );
        on_a.core()
            .restore_session(a.proxy.url.clone())
            .await
            .unwrap();
        on_a.connected().await;

        assert!(a.proxy.heard(&a.fake).contains(DEVICE));
        assert!(!b.proxy.heard(&b.fake).contains(DEVICE));
        assert_eq!(
            secrets.get("device-id-server").as_deref(),
            Some(a.proxy.url.as_str())
        );
        assert_eq!(secrets.get("device-id").as_deref(), Some(DEVICE));
        let _ = std::fs::remove_dir_all(dir);
    });
}

fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("semaphore-stacks-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

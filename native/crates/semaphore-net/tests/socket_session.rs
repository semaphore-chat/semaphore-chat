//! A socket belongs to the session it was started for: the server and the sign-in. What the
//! backend holds later, for another server or another user, is never its to send or refresh.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{REFRESH, Secrets, credentials};
use futures_util::{SinkExt, StreamExt};
use semaphore_core::backend::SessionBackend;
use semaphore_core::platform::{Clock, CoreEvent, EventSink};
use semaphore_core::realtime::Realtime;
use semaphore_core::{ConnectionState, Core, Services};
use semaphore_net::socket::SocketConfig;
use semaphore_net::{ClientInfo, HttpBackend, SocketRealtime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

type Ws = WebSocketStream<TcpStream>;

/// One port answering sign-in and refresh over HTTP, and handing each WebSocket to the test
/// before the server has said anything on it. The `n`th sign-in answers `name-access-l<n>`.
struct Server {
    url: String,
    sockets: mpsc::UnboundedReceiver<Ws>,
    refreshes: Arc<AtomicUsize>,
}

impl Server {
    async fn start(name: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (sender, sockets) = mpsc::unbounded_channel();
        let refreshes = Arc::new(AtomicUsize::new(0));
        let logins = Arc::new(AtomicUsize::new(0));
        let counted = refreshes.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let (sender, logins, refreshes) = (sender.clone(), logins.clone(), counted.clone());
                tokio::spawn(async move {
                    let mut head = [0u8; 4096];
                    let text = loop {
                        let read = stream.peek(&mut head).await.unwrap_or(0);
                        if read == 0 {
                            return;
                        }
                        let text = String::from_utf8_lossy(&head[..read]).to_lowercase();
                        if text.contains("\r\n\r\n") {
                            break text;
                        }
                    };
                    if text.contains("upgrade: websocket") {
                        if let Ok(ws) = accept_async(stream).await {
                            let _ = sender.send(ws);
                        }
                        return;
                    }
                    let token = if text.starts_with("post /api/auth/login") {
                        Some(("l", logins.fetch_add(1, Ordering::SeqCst) + 1))
                    } else if text.starts_with(REFRESH) {
                        Some(("r", refreshes.fetch_add(1, Ordering::SeqCst) + 1))
                    } else {
                        None
                    };
                    let body = token.map_or_else(
                        || r#"{"message":"ok"}"#.to_owned(),
                        |(kind, n)| {
                            format!(
                                r#"{{"accessToken":"{name}-access-{kind}{n}","refreshToken":"{name}-refresh-{kind}{n}"}}"#
                            )
                        },
                    );
                    // Read what was peeked before answering, so closing doesn't reset.
                    let mut read = [0u8; 4096];
                    let _ = stream.read(&mut read).await;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        Self {
            url,
            sockets,
            refreshes,
        }
    }

    async fn socket(&mut self) -> Ws {
        timeout(Duration::from_secs(5), self.sockets.recv())
            .await
            .expect("a socket in time")
            .expect("the server runs")
    }
}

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

fn session() -> (HttpBackend, Arc<SocketRealtime>, Arc<Core>) {
    let backend = HttpBackend::new(Arc::new(Secrets::default()), ClientInfo::desktop());
    let mut config = SocketConfig::new("unused");
    config.reconnect_delay = Duration::from_millis(5);
    config.token_refresh_jitter = Duration::ZERO;
    let realtime = SocketRealtime::new(config, backend.clone());
    let core = Arc::new(Core::with_services(
        Arc::new(TestClock),
        Arc::new(NoEvents),
        Services {
            backend: Arc::new(backend.clone()),
            realtime: realtime.clone(),
            media: None,
        },
    ));
    realtime.attach((*core).clone());
    (backend, realtime, core)
}

async fn sign_in(backend: &HttpBackend, server: &Server) {
    backend.set_server_url(server.url.clone());
    backend.auth_controller_login(credentials()).await.unwrap();
}

/// The server's half of the Engine.IO open, which the client answers with its token.
async fn open(ws: &mut Ws) {
    // The client may have gone already.
    let _ = ws
        .send(Message::text(
            r#"0{"sid":"e1","upgrades":[],"pingInterval":25000,"pingTimeout":20000}"#,
        ))
        .await;
}

/// The next text the client sends, or `None` once it has closed or dropped the socket.
async fn next_text(ws: &mut Ws) -> Option<String> {
    loop {
        match timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("text or the end in time")
        {
            Some(Ok(Message::Text(text))) => return Some(text.to_string()),
            Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
            Some(Ok(_)) => {}
        }
    }
}

/// The whole handshake: the token, the namespace, then what a client says on connecting.
async fn handshake(ws: &mut Ws, token: &str) {
    open(ws).await;
    assert!(next_text(ws).await.unwrap().contains(token));
    ws.send(Message::text(r#"40{"sid":"s1"}"#)).await.unwrap();
    assert_eq!(
        next_text(ws).await.as_deref(),
        Some(r#"421["subscribeAll"]"#)
    );
    assert!(next_text(ws).await.unwrap().contains("presenceOnline"));
}

/// Signed in on A with a socket A has not yet opened.
async fn held_on(a: &mut Server, backend: &HttpBackend, realtime: &SocketRealtime) -> Ws {
    sign_in(backend, a).await;
    realtime.connect();
    a.socket().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_socket_started_for_one_server_stops_when_the_session_moves_to_another() {
    let (mut a, mut b) = (Server::start("a").await, Server::start("b").await);
    let (backend, realtime, _core) = session();
    let mut old = held_on(&mut a, &backend, &realtime).await;

    realtime.disconnect();
    sign_in(&backend, &b).await;
    realtime.connect();

    open(&mut old).await;
    assert_eq!(next_text(&mut old).await, None);
    let mut new = b.socket().await;
    open(&mut new).await;
    assert!(next_text(&mut new).await.unwrap().contains("b-access-l1"));
}

/// The same with nothing telling the socket: the token it asks for is no longer there for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_socket_is_given_no_token_of_a_later_session() {
    let (mut a, b) = (Server::start("a").await, Server::start("b").await);
    let (backend, realtime, _core) = session();
    let mut old = held_on(&mut a, &backend, &realtime).await;

    sign_in(&backend, &b).await;
    open(&mut old).await;

    assert_eq!(next_text(&mut old).await, None);
    assert!(
        timeout(Duration::from_millis(300), a.sockets.recv())
            .await
            .is_err(),
        "it came back"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_socket_does_not_refresh_a_later_session() {
    let (mut a, b) = (Server::start("a").await, Server::start("b").await);
    let (backend, realtime, core) = session();
    // Whatever core queues on hearing the event runs, as in a host.
    let driver = core.clone();
    tokio::spawn(async move { driver.drive().await });
    let mut old = held_on(&mut a, &backend, &realtime).await;
    handshake(&mut old, "a-access-l1").await;

    sign_in(&backend, &b).await;
    old.send(Message::text(
        r#"42["tokenExpiring",{"expiresAt":"2026-09-22T18:02:00.000Z"}]"#,
    ))
    .await
    .unwrap();

    // The session is over for this socket: it leaves rather than reauthenticating.
    while let Some(text) = next_text(&mut old).await {
        assert_eq!(text, "41");
    }
    // A refresh of core's own would be running by now: give it time to reach the server.
    assert!(
        timeout(Duration::from_millis(300), async {
            while b.refreshes.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .is_err(),
        "the later session was refreshed"
    );
}

/// No `disconnect()` first: `connect()` itself must end the earlier sign-in's socket.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connecting_after_another_sign_in_replaces_the_socket() {
    for another_server in [false, true] {
        let (mut a, mut b) = (Server::start("a").await, Server::start("b").await);
        let (backend, realtime, core) = session();
        let mut old = held_on(&mut a, &backend, &realtime).await;
        handshake(&mut old, "a-access-l1").await;

        let (server, token) = if another_server {
            (&mut b, "b-access-l1")
        } else {
            (&mut a, "a-access-l2")
        };
        sign_in(&backend, server).await;
        realtime.connect();

        let mut new = server.socket().await;
        handshake(&mut new, token).await;
        // A goodbye, not a connection merely dropped.
        assert_eq!(next_text(&mut old).await.as_deref(), Some("41"));
        assert_eq!(next_text(&mut old).await, None);
        timeout(Duration::from_secs(5), async {
            while core.connection() != ConnectionState::Connected {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the new socket's Connected, and nothing of the old one's after it");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connecting_again_for_the_same_session_keeps_the_socket() {
    let mut a = Server::start("a").await;
    let (backend, realtime, _core) = session();
    let mut socket = held_on(&mut a, &backend, &realtime).await;
    handshake(&mut socket, "a-access-l1").await;

    realtime.connect();

    assert!(
        timeout(Duration::from_millis(300), a.sockets.recv())
            .await
            .is_err(),
        "a second socket"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn signing_in_as_another_user_on_the_same_server_takes_a_new_socket() {
    let mut a = Server::start("a").await;
    let (backend, realtime, _core) = session();
    let mut old = held_on(&mut a, &backend, &realtime).await;

    realtime.disconnect();
    sign_in(&backend, &a).await;
    realtime.connect();

    let mut new = a.socket().await;
    open(&mut old).await;
    assert_eq!(next_text(&mut old).await, None);
    open(&mut new).await;
    assert!(next_text(&mut new).await.unwrap().contains("a-access-l2"));
}

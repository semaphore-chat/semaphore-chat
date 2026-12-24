//! The Socket.IO session: one logical connection that outlives any number of WebSockets.
//!
//! This is `frontend/src/utils/SocketProvider.tsx`, `socketSingleton.ts` and the connection half
//! of `socket-hub/useSocketHub.ts` as one actor, with the same rules: reconnect forever with
//! backoff, take the latest token on each attempt, `subscribeAll` and `presenceOnline` on every
//! connect, presence every 30 s, refresh then `reauthenticate` after `tokenExpiring`.
//!
//! A socket belongs to one session, the one its [`TokenSource`] is bound to. Commands are read
//! ahead of frames and while connecting or recovering, so a disconnect never waits for a server.
//!
//! One deliberate difference: socket.io-client buffers `emit` while disconnected and flushes the
//! buffer on connect. This returns [`EmitError::NotConnected`] instead, so that the caller, who
//! knows whether a send is safe to repeat, decides.

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use semaphore_core::socketio::{self, DISCONNECT, Frame, PONG};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_tls_with_config};

pub const SUBSCRIBE_ALL: &str = "subscribeAll";
pub const PRESENCE_ONLINE: &str = "presenceOnline";
pub const REAUTHENTICATE: &str = "reauthenticate";
pub const TOKEN_EXPIRING: &str = "tokenExpiring";
pub const SESSION_TERMINATED: &str = "sessionTerminated";

/// The wait after the server ends a connection without saying why, before connecting again.
///
/// `SocketProvider.tsx` counts these and signs out at three, backing off 1 s, 2 s, 4 s, but it
/// resets the count on every connect, and every reconnect connects first, so the count never
/// passes one: it always waits 1 s and never signs out. This says that directly. A server that
/// keeps refusing the session refuses the handshake instead (AUTH_FAILED), and that path signs out.
const SERVER_DISCONNECT_DELAY: Duration = Duration::from_secs(1);
const SESSION_REFRESH_DELAYS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

pub enum Refresh {
    Refreshed(String),
    /// The server refused the session (401 or 403), with its refusal code (never its message):
    /// signed out.
    Rejected(String),
    /// Network or server error: worth retrying.
    Unavailable,
    /// The session this socket was started for is over (signed out, another sign-in or server):
    /// the socket stops, saying nothing about whatever replaced it.
    Ended,
}

/// The `sessionTerminated` reasons this client knows; any other is not one of ours.
fn is_known_end_reason(reason: &str) -> bool {
    matches!(
        reason,
        "TOKEN_EXPIRED"
            | "LOGGED_OUT"
            | "SESSION_REVOKED"
            | "PASSWORD_CHANGED"
            | "ACCOUNT_BANNED"
            | "ACCOUNT_DELETED"
    )
}

/// Where tokens come from. Keeping this outside the socket keeps the refresh mechanism, which is
/// a platform and auth decision, out of the transport.
#[async_trait]
pub trait TokenSource: Send + Sync {
    /// `None` once the session is over, as [`Refresh::Ended`].
    async fn access_token(&self) -> Option<String>;
    async fn refresh(&self) -> Refresh;
}

/// `SOCKET_PROTOCOL_SEND_ACK` in `@semaphore-chat/shared`: the handshake's `auth.protocol` that gets
/// typed send acks.
pub const SOCKET_PROTOCOL_SEND_ACK: u32 = 2;

#[derive(Clone)]
pub struct SocketConfig {
    pub base_url: String,
    pub reconnect_delay: Duration,
    pub reconnect_delay_max: Duration,
    pub randomization: f64,
    pub connect_timeout: Duration,
    pub presence_interval: Duration,
    /// How long to wait for the answer to `subscribeAll` before reporting
    /// [`SocketEvent::Subscribed`] anyway: an older server never answers.
    pub subscribe_timeout: Duration,
    /// The longest waits before `subscribeAll` is sent again when the server answers that it
    /// couldn't join every room. After the last it gives up until the next connection.
    pub subscribe_retry_delays: Vec<Duration>,
    pub reauthenticate_timeout: Duration,
    /// How long a socket that survived a suspend gets to answer before it is replaced.
    pub resume_probe_timeout: Duration,
    pub token_refresh_jitter: Duration,
}

impl SocketConfig {
    /// The values in `socketSingleton.ts` and `SocketProvider.tsx`.
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            reconnect_delay: Duration::from_millis(1000),
            reconnect_delay_max: Duration::from_millis(30_000),
            randomization: 0.5,
            connect_timeout: Duration::from_secs(20),
            presence_interval: Duration::from_secs(30),
            subscribe_timeout: Duration::from_secs(5),
            subscribe_retry_delays: [1, 3, 10, 30].map(Duration::from_secs).to_vec(),
            reauthenticate_timeout: Duration::from_secs(10),
            resume_probe_timeout: Duration::from_secs(5),
            token_refresh_jitter: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SocketEvent {
    Connected {
        sid: String,
    },
    /// The server answered this connection's `subscribeAll`, so its rooms are joined, or
    /// [`SocketConfig::subscribe_timeout`] passed first. Then it comes again if the server
    /// does answer: at most twice per connection.
    Subscribed,
    /// `reason` uses socket.io-client's words, so transcripts line up.
    Disconnected {
        reason: String,
    },
    ConnectError {
        message: String,
    },
    Event {
        name: String,
        payload: Value,
    },
    /// After `resume()`: the socket survived the suspend and answered, so it was kept. There is
    /// no `Connected` for it, and nothing that reached this socket was lost.
    Resumed,
    Reauthenticated {
        result: Value,
    },
    /// The session can't be recovered: the app must sign in again.
    AuthLost {
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmitError {
    NotConnected,
    /// The socket dropped before the server answered. The server may still have acted on it.
    ConnectionLost,
    Timeout,
    Closed,
}

enum Command {
    Emit {
        event: String,
        payload: Value,
        ack: Option<oneshot::Sender<Result<Vec<Value>, EmitError>>>,
        sent: Option<oneshot::Sender<Result<(), EmitError>>>,
    },
    Connect,
    Disconnect,
    RestartTransport,
    Suspend,
    Resume {
        refresh: bool,
    },
    TokenRefreshed(String),
    /// Tests: how many acks the actor is holding a place for.
    #[cfg(test)]
    PendingAcks(oneshot::Sender<usize>),
}

/// Handle to the session actor. Cheap to clone.
#[derive(Clone)]
pub struct SocketClient {
    commands: mpsc::UnboundedSender<Command>,
    idle: Arc<AtomicBool>,
}

impl SocketClient {
    /// Starts the actor, stopped. Call [`connect`](Self::connect).
    pub fn start(
        config: SocketConfig,
        tokens: Arc<dyn TokenSource>,
    ) -> (Self, mpsc::UnboundedReceiver<SocketEvent>) {
        let (commands, command_rx) = mpsc::unbounded_channel();
        let (events, event_rx) = mpsc::unbounded_channel();
        let idle = Arc::new(AtomicBool::new(false));
        let actor = Actor {
            config,
            tokens,
            commands: commands.downgrade(),
            command_rx,
            events,
            idle: idle.clone(),
            want: Want::Stopped,
            next_ack_id: 0,
            pending: HashMap::new(),
            attempts: 0,
            session_end_reason: None,
            refresh_at: None,
            last_ping: Instant::now(),
            resume_probe: None,
            refreshing: Arc::new(AtomicBool::new(false)),
            refresh_first: false,
        };
        tokio::spawn(actor.run());
        (Self { commands, idle }, event_rx)
    }

    pub fn connect(&self) {
        let _ = self.commands.send(Command::Connect);
    }

    /// Leave for good, with a clean `41`. No reconnect until [`connect`](Self::connect).
    pub fn disconnect(&self) {
        let _ = self.commands.send(Command::Disconnect);
    }

    /// Drop the WebSocket with no goodbye and reconnect with backoff: what a network change
    /// calls for, and what the chaos rig uses to cut a connection.
    pub fn restart_transport(&self) {
        let _ = self.commands.send(Command::RestartTransport);
    }

    /// The OS is about to suspend us: leave cleanly and stop all timers.
    pub fn suspend(&self) {
        let _ = self.commands.send(Command::Suspend);
    }

    /// The OS woke us. A socket we still hold may be dead or alive, and replacing a live one
    /// would throw away whatever the kernel has buffered for it, so it is asked first: it stays
    /// on [`SocketEvent::Resumed`], and is replaced at once, with no backoff, if it doesn't
    /// answer. With no socket, this connects. `refresh` comes from core's `ResyncPlan`.
    pub fn resume(&self, refresh: bool) {
        let _ = self.commands.send(Command::Resume { refresh });
    }

    /// How many acks the actor is holding a place for.
    #[cfg(test)]
    async fn pending_acks(&self) -> usize {
        let (answer, count) = oneshot::channel();
        let _ = self.commands.send(Command::PendingAcks(answer));
        count.await.unwrap_or(usize::MAX)
    }

    pub fn set_idle(&self, idle: bool) {
        self.idle.store(idle, Ordering::Relaxed);
    }

    /// Fire and forget. Errs if not connected right now.
    pub async fn emit(&self, event: &str, payload: Value) -> Result<(), EmitError> {
        let (sent, result) = oneshot::channel();
        self.commands
            .send(Command::Emit {
                event: event.to_owned(),
                payload,
                ack: None,
                sent: Some(sent),
            })
            .map_err(|_| EmitError::Closed)?;
        result.await.map_err(|_| EmitError::Closed)?
    }

    /// Emit and wait for the server's ack arguments.
    pub async fn emit_with_ack(
        &self,
        event: &str,
        payload: Value,
        wait: Duration,
    ) -> Result<Vec<Value>, EmitError> {
        let (ack, result) = oneshot::channel();
        self.commands
            .send(Command::Emit {
                event: event.to_owned(),
                payload,
                ack: Some(ack),
                sent: None,
            })
            .map_err(|_| EmitError::Closed)?;
        match timeout(wait, result).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(EmitError::Closed),
            Err(_) => Err(EmitError::Timeout),
        }
    }
}

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Stopped,
    Connected,
    Suspended,
}

enum ConnectFailure {
    Auth,
    /// No token: the session is over.
    Ended,
    Other(String),
}

/// How a live connection ended, and so what happens next.
enum Ended {
    Transport(&'static str),
    Server,
    ClientLeft,
    Restart,
}

/// A connected socket, the server's ping interval and timeout, and its `sid`.
type Opened = (Ws, u64, u64, String);

struct Actor {
    config: SocketConfig,
    tokens: Arc<dyn TokenSource>,
    // Weak, so that dropping every handle ends the actor.
    commands: mpsc::WeakUnboundedSender<Command>,
    command_rx: mpsc::UnboundedReceiver<Command>,
    events: mpsc::UnboundedSender<SocketEvent>,
    idle: Arc<AtomicBool>,
    want: Want,
    next_ack_id: u64,
    pending: HashMap<u64, oneshot::Sender<Result<Vec<Value>, EmitError>>>,
    attempts: u32,
    session_end_reason: Option<String>,
    refresh_at: Option<Instant>,
    last_ping: Instant,
    resume_probe: Option<ResumeProbe>,
    /// A refresh started by `tokenExpiring` or `resume` is running. Another is not started meanwhile:
    /// each would rotate the refresh token and send its own `reauthenticate`.
    refreshing: Arc<AtomicBool>,
    /// A `resume` with no socket asked for a fresh token before connecting.
    refresh_first: bool,
}

/// An ack-requested `presenceOnline` sent to a socket that survived a suspend. TCP keeps order, so
/// by the time its ack arrives, everything buffered ahead of it has been delivered.
struct ResumeProbe {
    ack_id: u64,
    deadline: Instant,
}

impl Actor {
    async fn run(mut self) {
        loop {
            match self.want {
                Want::Stopped | Want::Suspended => {
                    let Some(command) = self.command_rx.recv().await else {
                        return;
                    };
                    self.handle_idle_command(command);
                }
                Want::Connected => self.attempt().await,
            }
        }
    }

    /// Connects once, and stays with the connection until it ends.
    async fn attempt(&mut self) {
        if std::mem::take(&mut self.refresh_first) {
            let tokens = self.tokens.clone();
            // A refused refresh surfaces as AUTH_FAILED on the connect that follows.
            match self
                .unless_told(async move { tokens.refresh().await })
                .await
            {
                None => return,
                Some(Refresh::Ended) => {
                    self.want = Want::Stopped;
                    return;
                }
                Some(_) => {}
            }
        }
        log::debug!("socket connecting");
        let opening = open(self.config.clone(), self.tokens.clone());
        match self.unless_told(opening).await {
            None => {}
            Some(Ok(ws)) => self.after_connection(ws).await,
            Some(Err(ConnectFailure::Ended)) => {
                log::debug!("socket stopped: its session is over");
                self.want = Want::Stopped;
            }
            Some(Err(ConnectFailure::Auth)) => {
                log::debug!("socket connect failed reason=auth");
                self.emit_event(SocketEvent::ConnectError {
                    message: "AUTH_FAILED".into(),
                });
                self.recover_session().await;
            }
            Some(Err(ConnectFailure::Other(message))) => {
                log::debug!("socket connect failed");
                self.emit_event(SocketEvent::ConnectError { message });
                let delay = self.next_backoff();
                self.wait(delay).await;
            }
        }
    }

    /// Awaits `work` while still taking commands. `None` if one changed the plan first: a
    /// disconnect or a suspend, or a restart or a resume, which call for a fresh attempt.
    async fn unless_told<T>(&mut self, work: impl Future<Output = T>) -> Option<T> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                biased;
                command = self.command_rx.recv() => {
                    let Some(command) = command else {
                        self.want = Want::Stopped;
                        return None;
                    };
                    let again = matches!(command, Command::RestartTransport | Command::Resume { .. });
                    self.handle_idle_command(command);
                    if again || self.want != Want::Connected {
                        return None;
                    }
                }
                done = &mut work => return Some(done),
            }
        }
    }

    fn emit_event(&self, event: SocketEvent) {
        let _ = self.events.send(event);
    }

    /// While there is no socket: emits fail at once and lifecycle commands take effect.
    fn handle_idle_command(&mut self, command: Command) {
        match command {
            Command::Emit { ack, sent, .. } => {
                if let Some(ack) = ack {
                    let _ = ack.send(Err(EmitError::NotConnected));
                }
                if let Some(sent) = sent {
                    let _ = sent.send(Err(EmitError::NotConnected));
                }
            }
            Command::Connect => {
                log::debug!("socket connect requested");
                self.want = Want::Connected;
                self.attempts = 0;
            }
            Command::Disconnect => {
                log::debug!("socket disconnect requested");
                self.want = Want::Stopped;
            }
            Command::Suspend => {
                log::debug!("socket suspended");
                self.want = Want::Suspended;
            }
            Command::Resume { refresh } => {
                log::debug!("socket resume refresh={refresh}");
                self.refresh_first |= refresh;
                self.want = Want::Connected;
                self.attempts = 0;
            }
            Command::RestartTransport | Command::TokenRefreshed(_) => {}
            #[cfg(test)]
            Command::PendingAcks(answer) => {
                let _ = answer.send(self.pending.len());
            }
        }
    }

    /// Waits out a delay while still answering commands. Ends early if the plan changes.
    async fn wait(&mut self, delay: Duration) {
        let deadline = Instant::now() + delay;
        loop {
            tokio::select! {
                _ = sleep_until(deadline) => return,
                command = self.command_rx.recv() => {
                    let Some(command) = command else {
                        self.want = Want::Stopped;
                        return;
                    };
                    let was_connecting = self.want == Want::Connected;
                    let resumed = matches!(command, Command::Resume { .. });
                    self.handle_idle_command(command);
                    if self.want != Want::Connected || (was_connecting && resumed) {
                        return;
                    }
                }
            }
        }
    }

    /// socket.io-client's backoff: base times 2^attempts, randomized, capped.
    fn next_backoff(&mut self) -> Duration {
        let delay = backoff_delay(&self.config, self.attempts, jitter_unit());
        self.attempts += 1;
        log::debug!(
            "socket reconnect attempt={} delay_ms={}",
            self.attempts,
            delay.as_millis()
        );
        delay
    }

    async fn after_connection(&mut self, (ws, interval, ping_timeout, sid): Opened) {
        self.attempts = 0;
        self.session_end_reason = None;
        log::debug!("socket connected");
        self.emit_event(SocketEvent::Connected { sid });
        let ended = self
            .drive(ws, Duration::from_millis(interval + ping_timeout))
            .await;
        for (_, ack) in self.pending.drain() {
            let _ = ack.send(Err(EmitError::ConnectionLost));
        }
        self.refresh_at = None;
        // A socket found dead on resume is replaced at once: we just woke, nothing is failing.
        let resuming = self.resume_probe.take().is_some();
        match ended {
            Ended::Transport(reason) => {
                log::debug!("socket disconnected reason={reason}");
                self.emit_event(SocketEvent::Disconnected {
                    reason: reason.into(),
                });
                if !resuming {
                    let delay = self.next_backoff();
                    self.wait(delay).await;
                }
            }
            Ended::Restart => {
                log::debug!("socket disconnected reason=transport close restart=true");
                self.emit_event(SocketEvent::Disconnected {
                    reason: "transport close".into(),
                });
                if !resuming {
                    let delay = self.next_backoff();
                    self.wait(delay).await;
                }
            }
            Ended::ClientLeft => {
                log::debug!("socket disconnected reason=io client disconnect");
                self.emit_event(SocketEvent::Disconnected {
                    reason: "io client disconnect".into(),
                });
            }
            Ended::Server => {
                log::debug!("socket disconnected reason=io server disconnect");
                self.emit_event(SocketEvent::Disconnected {
                    reason: "io server disconnect".into(),
                });
                self.after_server_disconnect().await;
            }
        }
    }

    /// `SocketProvider.onDisconnect` for "io server disconnect".
    async fn after_server_disconnect(&mut self) {
        if self.session_end_reason.is_some() {
            self.recover_session().await;
            return;
        }
        self.wait(SERVER_DISCONNECT_DELAY).await;
    }

    /// `SocketProvider.recoverSession`: a fresh token is the only way back. Signs out only when
    /// the server refuses. After the retries it reconnects anyway: if the server is out of reach
    /// the connect fails and backs off, and once it answers, AUTH_FAILED brings us back here.
    async fn recover_session(&mut self) {
        for (attempt, delay) in SESSION_REFRESH_DELAYS
            .iter()
            .copied()
            .map(Some)
            .chain([None])
            .enumerate()
        {
            log::debug!("socket session refresh attempt={}", attempt + 1);
            let tokens = self.tokens.clone();
            let Some(refreshed) = self
                .unless_told(async move { tokens.refresh().await })
                .await
            else {
                return;
            };
            match refreshed {
                Refresh::Ended => {
                    self.want = Want::Stopped;
                    return;
                }
                Refresh::Refreshed(_) => {
                    log::debug!("socket session refresh ok");
                    return;
                }
                Refresh::Rejected(code) => {
                    log::debug!("socket session refresh rejected");
                    // An expired token is why we refreshed, not why the server refused.
                    let reason = self
                        .session_end_reason
                        .take()
                        .filter(|reason| is_known_end_reason(reason) && reason != "TOKEN_EXPIRED")
                        .or_else(|| (!code.is_empty()).then_some(code));
                    self.emit_event(SocketEvent::AuthLost { reason });
                    self.want = Want::Stopped;
                    return;
                }
                Refresh::Unavailable => match delay {
                    Some(delay) => {
                        self.wait(delay).await;
                        if self.want != Want::Connected {
                            return;
                        }
                    }
                    None => {
                        let delay = self.next_backoff();
                        self.wait(delay).await;
                        return;
                    }
                },
            }
        }
    }

    fn on_connect_frames(&self, subscribe_ack: u64) -> [String; 2] {
        [
            socketio::encode_event(SUBSCRIBE_ALL, &Value::Null, Some(subscribe_ack)),
            self.presence_frame(),
        ]
    }

    fn presence_frame(&self) -> String {
        let idle = self.idle.load(Ordering::Relaxed);
        socketio::encode_event(PRESENCE_ONLINE, &json!({ "idle": idle }), None)
    }

    async fn drive(&mut self, mut ws: Ws, liveness: Duration) -> Ended {
        // The server answers once the socket is in its rooms. All of these belong to this
        // connection, so nothing left over from an earlier one can report anything here.
        self.next_ack_id += 1;
        let mut subscribe_ack = Some(self.next_ack_id);
        let mut subscribe_by = Some(Instant::now() + self.config.subscribe_timeout);
        let mut subscribe_again: Option<Instant> = None;
        let mut subscribe_retries = self.config.subscribe_retry_delays.clone().into_iter();
        for frame in self.on_connect_frames(self.next_ack_id) {
            if ws.send(Message::text(frame)).await.is_err() {
                return Ended::Transport("transport error");
            }
        }
        self.last_ping = Instant::now();
        let mut presence_at = Instant::now() + self.config.presence_interval;
        loop {
            // Far enough away never to fire when nothing is scheduled.
            let refresh_at = self
                .refresh_at
                .unwrap_or_else(|| Instant::now() + Duration::from_secs(86_400));
            let probe_deadline = self.resume_probe.as_ref().map_or_else(
                || Instant::now() + Duration::from_secs(86_400),
                |probe| probe.deadline,
            );
            tokio::select! {
                // Biased. Commands first: they are ours and few, and a server that never stops
                // sending must not keep a disconnect waiting. Then frames: after a freeze every
                // timer is already due, and what is buffered on the socket has to be read before
                // any of them can end the connection.
                biased;
                command = self.command_rx.recv() => {
                    let Some(command) = command else {
                        self.want = Want::Stopped;
                        return Ended::ClientLeft;
                    };
                    if let Some(ended) = self.handle_live_command(&mut ws, command).await {
                        return ended;
                    }
                }
                frame = ws.next() => {
                    let text = match frame {
                        None | Some(Err(_)) => return Ended::Transport("transport close"),
                        Some(Ok(Message::Text(text))) => text,
                        Some(Ok(Message::Close(_))) => return Ended::Transport("transport close"),
                        // WebSocket pings are answered by tungstenite; there is no binary.
                        Some(Ok(_)) => continue,
                    };
                    match socketio::parse_frame(text.as_str()) {
                        Ok(Frame::Ping) => {
                            self.last_ping = Instant::now();
                            if send_text(&mut ws, PONG.to_owned()).await.is_err() {
                                return Ended::Transport("transport error");
                            }
                        }
                        Ok(Frame::ServerDisconnect) => return Ended::Server,
                        Ok(Frame::EngineClose) => return Ended::Transport("transport close"),
                        Ok(Frame::Event { name, payload, .. }) => self.on_event(name, payload),
                        Ok(Frame::Ack { id, .. }) if self.resume_probe.as_ref().is_some_and(|probe| probe.ack_id == id) => {
                            self.resume_probe = None;
                            self.last_ping = Instant::now();
                            self.emit_event(SocketEvent::Resumed);
                        }
                        Ok(Frame::Ack { id, args }) if subscribe_ack == Some(id) => {
                            subscribe_ack = None;
                            if joined_every_room(&args) {
                                // Also after the limit: what was read then came too early.
                                subscribe_by = None;
                                self.emit_event(SocketEvent::Subscribed);
                            } else if let Some(longest) = subscribe_retries.next() {
                                // Spread out: the server may have failed everyone at once.
                                let delay = longest.mul_f64(0.5 + jitter_unit() / 2.0);
                                log::debug!("socket rooms not joined retry_in_ms={}", delay.as_millis());
                                subscribe_again = Some(Instant::now() + delay);
                            } else {
                                log::warn!("the server couldn't join every room");
                            }
                        }
                        Ok(Frame::Ack { id, args }) => {
                            if let Some(ack) = self.pending.remove(&id) {
                                let _ = ack.send(Ok(args));
                            }
                        }
                        Ok(_) => {}
                        // A frame we can't read must not end a live session.
                        Err(error) => self.emit_event(SocketEvent::ConnectError { message: format!("bad frame: {error}") }),
                    }
                }
                _ = sleep_until(self.last_ping + liveness) => return Ended::Transport("ping timeout"),
                _ = sleep_until(subscribe_by.unwrap_or_else(Instant::now)), if subscribe_by.is_some() => {
                    subscribe_by = None;
                    self.emit_event(SocketEvent::Subscribed);
                }
                _ = sleep_until(subscribe_again.unwrap_or_else(Instant::now)), if subscribe_again.is_some() => {
                    subscribe_again = None;
                    self.next_ack_id += 1;
                    subscribe_ack = Some(self.next_ack_id);
                    let frame = socketio::encode_event(SUBSCRIBE_ALL, &Value::Null, subscribe_ack);
                    if send_text(&mut ws, frame).await.is_err() {
                        return Ended::Transport("transport error");
                    }
                }
                _ = sleep_until(presence_at) => {
                    presence_at = Instant::now() + self.config.presence_interval;
                    if send_text(&mut ws, self.presence_frame()).await.is_err() {
                        return Ended::Transport("transport error");
                    }
                }
                _ = sleep_until(refresh_at), if self.refresh_at.is_some() => {
                    self.refresh_at = None;
                    self.start_refresh();
                }
                _ = sleep_until(probe_deadline), if self.resume_probe.is_some() => return Ended::Restart,
            }
        }
    }

    fn on_event(&mut self, name: String, payload: Value) {
        match name.as_str() {
            TOKEN_EXPIRING
                if self.refresh_at.is_none() && !self.refreshing.load(Ordering::SeqCst) =>
            {
                let jitter = self.config.token_refresh_jitter.as_secs_f64() * jitter_unit();
                log::debug!(
                    "socket token expiring refresh_in_ms={}",
                    Duration::from_secs_f64(jitter).as_millis()
                );
                self.refresh_at = Some(Instant::now() + Duration::from_secs_f64(jitter));
            }
            SESSION_TERMINATED => {
                self.session_end_reason = payload
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                // The server's own words never reach the log: a known reason, or `other`.
                let reason = match self.session_end_reason.as_deref() {
                    Some(known) if is_known_end_reason(known) => known,
                    Some(_) => "other",
                    None => "unknown",
                };
                log::debug!("socket session terminated reason={reason}");
            }
            _ => {}
        }
        self.emit_event(SocketEvent::Event { name, payload });
    }

    /// Refreshing can take seconds, and the socket must keep answering pings meanwhile.
    fn start_refresh(&self) {
        if self.refreshing.swap(true, Ordering::SeqCst) {
            return;
        }
        let tokens = self.tokens.clone();
        let commands = self.commands.clone();
        let refreshing = self.refreshing.clone();
        tokio::spawn(async move {
            log::debug!("socket token refresh started");
            let refreshed = tokens.refresh().await;
            refreshing.store(false, Ordering::SeqCst);
            match &refreshed {
                Refresh::Refreshed(_) => log::debug!("socket token refresh ok"),
                Refresh::Rejected(_) => log::debug!("socket token refresh rejected"),
                Refresh::Unavailable => log::debug!("socket token refresh unavailable"),
                Refresh::Ended => log::debug!("socket token refresh: its session is over"),
            }
            // A failure is left to the expiry: the server ends the session and
            // `recover_session` refreshes again, as SocketProvider does.
            let next = match refreshed {
                Refresh::Refreshed(token) => Command::TokenRefreshed(token),
                Refresh::Ended => Command::Disconnect,
                Refresh::Rejected(_) | Refresh::Unavailable => return,
            };
            if let Some(commands) = commands.upgrade() {
                let _ = commands.send(next);
            }
        });
    }

    async fn handle_live_command(&mut self, ws: &mut Ws, command: Command) -> Option<Ended> {
        match command {
            Command::Emit {
                event,
                payload,
                ack,
                sent,
            } => {
                let ack_id = ack.map(|ack| {
                    // A caller that stopped waiting (`emit_with_ack` timed out) dropped its
                    // receiver: its place goes, or each timeout would hold one until the socket
                    // closed.
                    self.pending.retain(|_, waiting| !waiting.is_closed());
                    self.next_ack_id += 1;
                    self.pending.insert(self.next_ack_id, ack);
                    self.next_ack_id
                });
                let frame = socketio::encode_event(&event, &payload, ack_id);
                let result = send_text(ws, frame).await;
                if let Some(sent) = sent {
                    let _ = sent.send(if result.is_ok() {
                        Ok(())
                    } else {
                        Err(EmitError::ConnectionLost)
                    });
                }
                result.err().map(|_| Ended::Transport("transport error"))
            }
            Command::Connect => None,
            Command::Disconnect => {
                let _ = send_text(ws, DISCONNECT.to_owned()).await;
                let _ = ws.close(None).await;
                self.want = Want::Stopped;
                Some(Ended::ClientLeft)
            }
            Command::RestartTransport => Some(Ended::Restart),
            Command::Suspend => {
                log::debug!("socket suspended");
                let _ = send_text(ws, DISCONNECT.to_owned()).await;
                let _ = ws.close(None).await;
                self.want = Want::Suspended;
                Some(Ended::ClientLeft)
            }
            Command::Resume { refresh } => {
                if refresh {
                    self.start_refresh();
                }
                self.next_ack_id += 1;
                let ack_id = self.next_ack_id;
                self.resume_probe = Some(ResumeProbe {
                    ack_id,
                    deadline: Instant::now() + self.config.resume_probe_timeout,
                });
                // The ping clock didn't run usefully while we were away: the probe decides now.
                self.last_ping = Instant::now();
                let idle = self.idle.load(Ordering::Relaxed);
                let frame =
                    socketio::encode_event(PRESENCE_ONLINE, &json!({ "idle": idle }), Some(ack_id));
                send_text(ws, frame)
                    .await
                    .err()
                    .map(|_| Ended::Transport("transport error"))
            }
            Command::TokenRefreshed(token) => {
                self.next_ack_id += 1;
                let id = self.next_ack_id;
                let (ack, result) = oneshot::channel();
                self.pending.insert(id, ack);
                let frame = socketio::encode_event(
                    REAUTHENTICATE,
                    &json!({ "token": format!("Bearer {token}") }),
                    Some(id),
                );
                let events = self.events.clone();
                let wait = self.config.reauthenticate_timeout;
                tokio::spawn(async move {
                    // Neither failure is fatal: at worst the server ends the session at the old
                    // expiry and we reconnect with the fresh token.
                    let result = match timeout(wait, result).await {
                        Ok(Ok(Ok(args))) => args.into_iter().next().unwrap_or(Value::Null),
                        Ok(_) => json!({ "ok": false, "error": "connection lost" }),
                        Err(_) => json!({ "ok": false, "error": "timeout" }),
                    };
                    let _ = events.send(SocketEvent::Reauthenticated { result });
                });
                send_text(ws, frame)
                    .await
                    .err()
                    .map(|_| Ended::Transport("transport error"))
            }
            #[cfg(test)]
            Command::PendingAcks(answer) => {
                let _ = answer.send(self.pending.len());
                None
            }
        }
    }
}

const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

async fn send_text(ws: &mut Ws, text: String) -> Result<(), ()> {
    match timeout(WRITE_TIMEOUT, ws.send(Message::text(text))).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

/// One attempt: WebSocket, Engine.IO open, namespace connect with the latest token.
async fn open(
    config: SocketConfig,
    tokens: Arc<dyn TokenSource>,
) -> Result<Opened, ConnectFailure> {
    let connect_timeout = config.connect_timeout;
    match timeout(connect_timeout, open_inner(&config, tokens.as_ref())).await {
        Ok(result) => result,
        Err(_) => Err(ConnectFailure::Other("timeout".into())),
    }
}

async fn open_inner(
    config: &SocketConfig,
    tokens: &dyn TokenSource,
) -> Result<Opened, ConnectFailure> {
    let other = |error: String| ConnectFailure::Other(error);
    let url = socketio::websocket_url(&config.base_url);
    // Nagle off, as `ws` does for socket.io-client. subscribeAll and presenceOnline are two
    // small writes in a row, so with it on, presenceOnline waits for the first to be
    // acknowledged by TCP, which the server delays by up to 40 ms: it has nothing to send
    // until it has joined the rooms and answers.
    let connector =
        crate::websocket_connector().map_err(|error| other(format!("websocket error: {error}")))?;
    let (mut ws, _) = connect_async_tls_with_config(url.as_str(), None, true, Some(connector))
        .await
        .map_err(|error| other(format!("websocket error: {error}")))?;
    let open = match next_frame(&mut ws).await {
        Some(Ok(Frame::EngineOpen(open))) => open,
        other_frame => return Err(other(format!("expected engine open, got {other_frame:?}"))),
    };
    let Some(token) = tokens.access_token().await else {
        return Err(ConnectFailure::Ended);
    };
    // `protocol` asks for typed send acks (`SendAckDto`), as the web's `socketSingleton.ts` does.
    // Without it the server acks a send with a bare id, and a refused one gets no ack at all,
    // only an `exception` event: core then waits out its 10 s ack timeout.
    let hello = socketio::encode_connect(&json!({
        "token": format!("Bearer {token}"),
        "protocol": SOCKET_PROTOCOL_SEND_ACK,
    }));
    ws.send(Message::text(hello))
        .await
        .map_err(|error| other(format!("websocket error: {error}")))?;
    loop {
        match next_frame(&mut ws).await {
            Some(Ok(Frame::Connected { sid })) => {
                return Ok((ws, open.ping_interval_ms, open.ping_timeout_ms, sid));
            }
            Some(Ok(Frame::ConnectRefused { message })) if message == "AUTH_FAILED" => {
                return Err(ConnectFailure::Auth);
            }
            Some(Ok(Frame::ConnectRefused { message })) => return Err(other(message)),
            Some(Ok(Frame::Ping)) => {
                ws.send(Message::text(PONG))
                    .await
                    .map_err(|error| other(format!("websocket error: {error}")))?;
            }
            Some(Ok(Frame::Noop)) => {}
            frame => return Err(other(format!("expected connect, got {frame:?}"))),
        }
    }
}

async fn next_frame(ws: &mut Ws) -> Option<Result<Frame, socketio::FrameError>> {
    loop {
        match ws.next().await? {
            Ok(Message::Text(text)) => return Some(socketio::parse_frame(text.as_str())),
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

/// The `attempts`th reconnect delay for a `jitter` in [0, 1): base times 2^attempts, spread by
/// `randomization` either way, capped at the maximum.
fn backoff_delay(config: &SocketConfig, attempts: u32, jitter: f64) -> Duration {
    let exponential = config.reconnect_delay.as_secs_f64() * 2f64.powi(attempts.min(20) as i32);
    let spread = (2.0 * jitter - 1.0) * config.randomization;
    let delay = exponential * (1.0 + spread);
    Duration::from_secs_f64(delay.min(config.reconnect_delay_max.as_secs_f64()))
}

/// What an answer to `subscribeAll` says. Only a plain `ok: false` asks for another try.
fn joined_every_room(args: &[Value]) -> bool {
    args.first().and_then(|result| result.get("ok")) != Some(&Value::Bool(false))
}

/// Uniform in [0, 1). Backoff jitter needs spread, not quality, and this avoids a rand dependency.
fn jitter_unit() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    let mixed = nanos.wrapping_mul(2_654_435_761);
    f64::from(mixed) / (f64::from(u32::MAX) + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A connect packet's auth, whatever order serde_json keeps keys in: `preserve_order` is on when
    /// the whole workspace builds and off for this crate alone.
    fn handshake(packet: &str) -> Value {
        let body = packet.strip_prefix("40").expect("a connect packet");
        serde_json::from_str(body).expect("its auth is JSON")
    }
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    struct FixedToken(std::sync::Mutex<String>);

    #[async_trait]
    impl TokenSource for FixedToken {
        async fn access_token(&self) -> Option<String> {
            Some(self.0.lock().unwrap().clone())
        }
        async fn refresh(&self) -> Refresh {
            *self.0.lock().unwrap() = "fresh".into();
            Refresh::Refreshed("fresh".into())
        }
    }

    type ServerWs = WebSocketStream<TcpStream>;

    /// The gateway's side of a handshake. Returns the auth packet the client sent.
    async fn accept(listener: &TcpListener, ping_interval_ms: u64) -> (ServerWs, String) {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = accept_async(stream).await.unwrap();
        let open = format!(
            r#"0{{"sid":"e1","upgrades":[],"pingInterval":{ping_interval_ms},"pingTimeout":200,"maxPayload":1000000}}"#
        );
        ws.send(Message::text(open)).await.unwrap();
        let Some(Ok(Message::Text(auth))) = ws.next().await else {
            panic!("no auth packet");
        };
        ws.send(Message::text(r#"40{"sid":"s1"}"#)).await.unwrap();
        (ws, auth.to_string())
    }

    async fn next_text(ws: &mut ServerWs) -> String {
        loop {
            let frame = timeout(Duration::from_secs(5), ws.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            if let Message::Text(text) = frame {
                return text.to_string();
            }
        }
    }

    async fn client_for(
        listener: &TcpListener,
        presence: Duration,
    ) -> (SocketClient, mpsc::UnboundedReceiver<SocketEvent>) {
        let mut config = SocketConfig::new(format!("http://{}", listener.local_addr().unwrap()));
        config.reconnect_delay = Duration::from_millis(1);
        config.presence_interval = presence;
        config.token_refresh_jitter = Duration::ZERO;
        let tokens = Arc::new(FixedToken(std::sync::Mutex::new("first".into())));
        let (client, events) = SocketClient::start(config, tokens);
        client.connect();
        (client, events)
    }

    #[tokio::test]
    async fn sends_what_the_web_client_sends_on_connect_and_repeats_presence() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, _events) = client_for(&listener, Duration::from_millis(30)).await;
        let (mut ws, auth) = accept(&listener, 25_000).await;

        assert_eq!(
            handshake(&auth),
            json!({ "token": "Bearer first", "protocol": 2 })
        );
        assert_eq!(next_text(&mut ws).await, r#"421["subscribeAll"]"#);
        for _ in 0..3 {
            assert_eq!(
                next_text(&mut ws).await,
                r#"42["presenceOnline",{"idle":false}]"#
            );
        }
    }

    /// The handshake, then the two frames of a connect. Returns the server's end.
    async fn subscribing(
        listener: &TcpListener,
        events: &mut mpsc::UnboundedReceiver<SocketEvent>,
        ack_id: u64,
    ) -> ServerWs {
        let (mut ws, _) = accept(listener, 25_000).await;
        assert_eq!(
            next_text(&mut ws).await,
            format!(r#"42{ack_id}["subscribeAll"]"#)
        );
        next_text(&mut ws).await;
        assert!(matches!(
            events.recv().await,
            Some(SocketEvent::Connected { .. })
        ));
        ws
    }

    fn marker(n: u32) -> String {
        format!(r#"42["marker",{n}]"#)
    }

    async fn expect_marker(events: &mut mpsc::UnboundedReceiver<SocketEvent>, n: u32) {
        assert_eq!(
            events.recv().await,
            Some(SocketEvent::Event {
                name: "marker".into(),
                payload: json!(n)
            })
        );
    }

    async fn expect_subscribed(events: &mut mpsc::UnboundedReceiver<SocketEvent>) {
        let event = timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap();
        assert_eq!(event, Some(SocketEvent::Subscribed));
    }

    /// A client whose answer limit is `wait`.
    async fn client_waiting(
        listener: &TcpListener,
        wait: Duration,
    ) -> (SocketClient, mpsc::UnboundedReceiver<SocketEvent>) {
        let mut config = SocketConfig::new(format!("http://{}", listener.local_addr().unwrap()));
        config.reconnect_delay = Duration::from_millis(1);
        config.presence_interval = Duration::from_secs(3600);
        config.subscribe_timeout = wait;
        let tokens = Arc::new(FixedToken(std::sync::Mutex::new("first".into())));
        let (client, events) = SocketClient::start(config, tokens);
        client.connect();
        (client, events)
    }

    #[tokio::test]
    async fn reports_subscribed_only_once_the_server_answers() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = client_waiting(&listener, Duration::from_secs(3600)).await;
        let mut ws = subscribing(&listener, &mut events, 1).await;

        ws.send(Message::text(marker(1))).await.unwrap();
        expect_marker(&mut events, 1).await;
        ws.send(Message::text(r#"431[{"ok":true}]"#)).await.unwrap();

        expect_subscribed(&mut events).await;
    }

    #[tokio::test]
    async fn reports_subscribed_without_an_answer_and_again_if_one_comes_late() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = client_waiting(&listener, Duration::from_millis(50)).await;
        let mut ws = subscribing(&listener, &mut events, 1).await;

        expect_subscribed(&mut events).await;
        // Once: without an answer, nothing more is said.
        assert!(
            timeout(Duration::from_millis(200), events.recv())
                .await
                .is_err()
        );
        ws.send(Message::text(r#"431[{"ok":true}]"#)).await.unwrap();
        expect_subscribed(&mut events).await;
        // The same answer twice is one answer.
        ws.send(Message::text(r#"431[{"ok":true}]"#)).await.unwrap();
        ws.send(Message::text(marker(1))).await.unwrap();
        expect_marker(&mut events, 1).await;
    }

    /// A client whose limit never comes, and which subscribes again after these waits.
    async fn client_retrying(
        listener: &TcpListener,
        delays: &[u64],
    ) -> (SocketClient, mpsc::UnboundedReceiver<SocketEvent>) {
        let mut config = SocketConfig::new(format!("http://{}", listener.local_addr().unwrap()));
        config.reconnect_delay = Duration::from_millis(1);
        config.presence_interval = Duration::from_secs(3600);
        config.subscribe_timeout = Duration::from_secs(3600);
        config.subscribe_retry_delays = delays.iter().copied().map(Duration::from_millis).collect();
        let tokens = Arc::new(FixedToken(std::sync::Mutex::new("first".into())));
        let (client, events) = SocketClient::start(config, tokens);
        client.connect();
        (client, events)
    }

    #[tokio::test]
    async fn subscribes_again_when_the_server_could_not_join_every_room() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = client_retrying(&listener, &[20, 20]).await;
        let mut ws = subscribing(&listener, &mut events, 1).await;

        ws.send(Message::text(r#"431[{"ok":false}]"#))
            .await
            .unwrap();
        assert_eq!(next_text(&mut ws).await, r#"422["subscribeAll"]"#);
        // Nothing was reported meanwhile, and the first try's answer says nothing now.
        ws.send(Message::text(r#"431[{"ok":true}]"#)).await.unwrap();
        ws.send(Message::text(marker(1))).await.unwrap();
        expect_marker(&mut events, 1).await;
        ws.send(Message::text(r#"432[{"ok":true}]"#)).await.unwrap();
        expect_subscribed(&mut events).await;
    }

    #[tokio::test]
    async fn stops_subscribing_after_a_few_failures() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = client_retrying(&listener, &[10, 10]).await;
        let mut ws = subscribing(&listener, &mut events, 1).await;

        for id in 1..=3 {
            ws.send(Message::text(format!(r#"43{id}[{{"ok":false}}]"#)))
                .await
                .unwrap();
            if id < 3 {
                let again = format!(r#"42{}["subscribeAll"]"#, id + 1);
                assert_eq!(next_text(&mut ws).await, again);
            }
        }
        assert!(
            timeout(Duration::from_millis(200), ws.next())
                .await
                .is_err()
        );
        // The connection goes on.
        ws.send(Message::text(marker(1))).await.unwrap();
        expect_marker(&mut events, 1).await;
    }

    #[tokio::test]
    async fn does_not_subscribe_again_once_told_to_disconnect() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, mut events) = client_retrying(&listener, &[400]).await;
        let mut ws = subscribing(&listener, &mut events, 1).await;

        ws.send(Message::text(r#"431[{"ok":false}]"#))
            .await
            .unwrap();
        ws.send(Message::text(marker(1))).await.unwrap();
        expect_marker(&mut events, 1).await;
        client.disconnect();
        let mut sent = Vec::new();
        while let Ok(Some(Ok(frame))) = timeout(Duration::from_secs(1), ws.next()).await {
            sent.extend(frame.into_text().ok().map(|text| text.to_string()));
        }
        assert!(
            sent.iter().all(|text| !text.contains(SUBSCRIBE_ALL)),
            "{sent:?}"
        );
    }

    #[tokio::test]
    async fn an_earlier_connection_reports_nothing() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = client_waiting(&listener, Duration::from_secs(3600)).await;
        drop(subscribing(&listener, &mut events, 1).await);
        assert!(matches!(
            events.recv().await,
            Some(SocketEvent::Disconnected { .. })
        ));
        let mut ws = subscribing(&listener, &mut events, 2).await;

        // The first connection's answer, on the second: not its own.
        ws.send(Message::text(r#"431[{"ok":true}]"#)).await.unwrap();
        ws.send(Message::text(marker(1))).await.unwrap();
        expect_marker(&mut events, 1).await;

        ws.send(Message::text(r#"432[{"ok":true}]"#)).await.unwrap();
        expect_subscribed(&mut events).await;
    }

    #[tokio::test]
    async fn answers_pings() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, _events) = client_for(&listener, Duration::from_secs(3600)).await;
        let (mut ws, _) = accept(&listener, 25_000).await;
        next_text(&mut ws).await;
        next_text(&mut ws).await;

        ws.send(Message::text("2")).await.unwrap();

        assert_eq!(next_text(&mut ws).await, "3");
    }

    #[tokio::test]
    async fn a_silent_server_ends_the_connection_and_the_client_reconnects() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = client_for(&listener, Duration::from_secs(3600)).await;
        // pingInterval + pingTimeout = 250 ms with no ping sent.
        let (_ws, _) = accept(&listener, 50).await;

        let (_second, _) = accept(&listener, 25_000).await;

        let mut seen = Vec::new();
        while seen.len() < 3 {
            seen.push(events.recv().await.unwrap());
        }
        assert_eq!(
            seen[1],
            SocketEvent::Disconnected {
                reason: "ping timeout".into()
            }
        );
        assert!(matches!(seen[2], SocketEvent::Connected { .. }));
    }

    #[tokio::test]
    async fn a_pending_ack_fails_when_the_connection_drops() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, _events) = client_for(&listener, Duration::from_secs(3600)).await;
        let (mut ws, _) = accept(&listener, 25_000).await;
        next_text(&mut ws).await;
        next_text(&mut ws).await;

        let call = tokio::spawn({
            let client = client.clone();
            async move {
                client
                    .emit_with_ack("sendMessage", json!({}), Duration::from_secs(5))
                    .await
            }
        });
        assert_eq!(next_text(&mut ws).await, r#"422["sendMessage",{}]"#);
        drop(ws);

        assert_eq!(call.await.unwrap(), Err(EmitError::ConnectionLost));
    }

    #[tokio::test]
    async fn emit_while_stopped_errs_instead_of_buffering() {
        let config = SocketConfig::new("http://127.0.0.1:9");
        let tokens = Arc::new(FixedToken(std::sync::Mutex::new("t".into())));
        let (client, _events) = SocketClient::start(config, tokens);
        assert_eq!(
            client.emit("x", Value::Null).await,
            Err(EmitError::NotConnected)
        );
    }

    #[tokio::test]
    async fn token_expiring_leads_to_refresh_and_reauthenticate_with_the_new_token() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = client_for(&listener, Duration::from_secs(3600)).await;
        let (mut ws, _) = accept(&listener, 25_000).await;
        next_text(&mut ws).await;
        next_text(&mut ws).await;

        ws.send(Message::text(r#"42["tokenExpiring",{"expiresAt":1}]"#))
            .await
            .unwrap();

        assert_eq!(
            next_text(&mut ws).await,
            r#"422["reauthenticate",{"token":"Bearer fresh"}]"#
        );
        ws.send(Message::text(r#"432[{"ok":true}]"#)).await.unwrap();
        loop {
            if let SocketEvent::Reauthenticated { result } = events.recv().await.unwrap() {
                assert_eq!(result, json!({"ok":true}));
                return;
            }
        }
    }

    #[tokio::test]
    async fn server_ending_the_session_refreshes_before_reconnecting() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, _events) = client_for(&listener, Duration::from_secs(3600)).await;
        let (mut ws, _) = accept(&listener, 25_000).await;
        next_text(&mut ws).await;
        next_text(&mut ws).await;

        ws.send(Message::text(
            r#"42["sessionTerminated",{"reason":"TOKEN_EXPIRED"}]"#,
        ))
        .await
        .unwrap();
        ws.send(Message::text("41")).await.unwrap();

        let (_second, auth) = accept(&listener, 25_000).await;
        assert_eq!(
            handshake(&auth),
            json!({ "token": "Bearer fresh", "protocol": 2 })
        );
    }

    #[tokio::test]
    async fn resume_keeps_a_socket_that_answers() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, mut events) = client_for(&listener, Duration::from_secs(3600)).await;
        let (mut ws, _) = accept(&listener, 25_000).await;
        next_text(&mut ws).await;
        next_text(&mut ws).await;
        assert!(matches!(
            events.recv().await,
            Some(SocketEvent::Connected { .. })
        ));

        client.resume(false);

        assert_eq!(
            next_text(&mut ws).await,
            r#"422["presenceOnline",{"idle":false}]"#
        );
        ws.send(Message::text(r#"42["buffered",1]"#)).await.unwrap();
        ws.send(Message::text(r#"432["ACK"]"#)).await.unwrap();
        assert_eq!(
            events.recv().await,
            Some(SocketEvent::Event {
                name: "buffered".into(),
                payload: json!(1)
            })
        );
        assert_eq!(events.recv().await, Some(SocketEvent::Resumed));
        // Still the same connection.
        ws.send(Message::text(r#"42["after",2]"#)).await.unwrap();
        assert_eq!(
            events.recv().await,
            Some(SocketEvent::Event {
                name: "after".into(),
                payload: json!(2)
            })
        );
    }

    #[tokio::test]
    async fn resume_replaces_a_socket_that_does_not_answer_without_backoff() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = SocketConfig::new(format!("http://{}", listener.local_addr().unwrap()));
        // Long enough that a backoff would fail the timeout below.
        config.reconnect_delay = Duration::from_secs(60);
        config.resume_probe_timeout = Duration::from_millis(50);
        let tokens = Arc::new(FixedToken(std::sync::Mutex::new("first".into())));
        let (client, mut events) = SocketClient::start(config, tokens);
        client.connect();
        let (mut ws, _) = accept(&listener, 25_000).await;
        next_text(&mut ws).await;
        next_text(&mut ws).await;

        client.resume(false);

        // The old socket stays open and silent. A new connection arrives anyway.
        let (_second, _) = timeout(Duration::from_secs(5), accept(&listener, 25_000))
            .await
            .unwrap();
        let mut seen = Vec::new();
        while seen.len() < 3 {
            seen.push(events.recv().await.unwrap());
        }
        assert!(matches!(seen[1], SocketEvent::Disconnected { .. }));
        assert!(matches!(seen[2], SocketEvent::Connected { .. }));
    }

    #[tokio::test]
    async fn resume_with_no_socket_connects() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, _events) = client_for(&listener, Duration::from_secs(3600)).await;
        let (mut ws, _) = accept(&listener, 25_000).await;
        next_text(&mut ws).await;
        next_text(&mut ws).await;

        client.suspend();
        assert_eq!(next_text(&mut ws).await, "41");
        client.resume(false);

        let (_second, auth) = timeout(Duration::from_secs(5), accept(&listener, 25_000))
            .await
            .unwrap();
        assert_eq!(
            handshake(&auth),
            json!({ "token": "Bearer first", "protocol": 2 })
        );
    }

    /// A token source that answers refreshes from a script (then `Refreshed("fresh")`), counts
    /// them, and can hold them until released.
    #[derive(Default)]
    struct ScriptedTokens {
        token: std::sync::Mutex<String>,
        script: std::sync::Mutex<std::collections::VecDeque<&'static str>>,
        calls: std::sync::atomic::AtomicUsize,
        gate: Option<tokio::sync::Semaphore>,
    }

    impl ScriptedTokens {
        fn new(script: &[&'static str]) -> Arc<Self> {
            Arc::new(Self {
                token: std::sync::Mutex::new("first".into()),
                script: std::sync::Mutex::new(script.iter().copied().collect()),
                ..Self::default()
            })
        }

        fn held() -> Arc<Self> {
            Arc::new(Self {
                token: std::sync::Mutex::new("first".into()),
                gate: Some(tokio::sync::Semaphore::new(0)),
                ..Self::default()
            })
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl TokenSource for ScriptedTokens {
        async fn access_token(&self) -> Option<String> {
            Some(self.token.lock().unwrap().clone())
        }
        async fn refresh(&self) -> Refresh {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(gate) = &self.gate {
                gate.acquire().await.unwrap().forget();
            }
            let next = self.script.lock().unwrap().pop_front();
            match next {
                Some("rejected") => Refresh::Rejected("UNAUTHENTICATED".into()),
                Some("rejected_banned") => Refresh::Rejected("ACCOUNT_BANNED".into()),
                Some("rejected_unknown") => Refresh::Rejected("SOMETHING_NEW".into()),
                Some("unavailable") => Refresh::Unavailable,
                _ => {
                    *self.token.lock().unwrap() = "fresh".into();
                    Refresh::Refreshed("fresh".into())
                }
            }
        }
    }

    fn start_client(
        listener: &TcpListener,
        tokens: Arc<ScriptedTokens>,
        tweak: impl FnOnce(&mut SocketConfig),
    ) -> (SocketClient, mpsc::UnboundedReceiver<SocketEvent>) {
        let mut config = SocketConfig::new(format!("http://{}", listener.local_addr().unwrap()));
        config.reconnect_delay = Duration::from_millis(1);
        config.presence_interval = Duration::from_secs(3600);
        config.token_refresh_jitter = Duration::ZERO;
        tweak(&mut config);
        let (client, events) = SocketClient::start(config, tokens);
        client.connect();
        (client, events)
    }

    /// The WebSocket alone, with nothing sent.
    async fn accept_raw(listener: &TcpListener) -> ServerWs {
        let (stream, _) = timeout(Duration::from_secs(5), listener.accept())
            .await
            .expect("a connection")
            .unwrap();
        accept_async(stream).await.unwrap()
    }

    /// The Engine.IO open, then the client's auth packet.
    async fn accept_opened(listener: &TcpListener) -> (ServerWs, String) {
        let mut ws = accept_raw(listener).await;
        ws.send(Message::text(
            r#"0{"sid":"e1","upgrades":[],"pingInterval":25000,"pingTimeout":200}"#,
        ))
        .await
        .unwrap();
        let auth = next_text(&mut ws).await;
        (ws, auth)
    }

    /// A handshake the middleware refuses with `message`. Returns the auth the client sent.
    async fn accept_refusing(listener: &TcpListener, message: &str) -> String {
        let (mut ws, auth) = accept_opened(listener).await;
        ws.send(Message::text(format!(r#"44{{"message":"{message}"}}"#)))
            .await
            .unwrap();
        auth
    }

    /// A handshake, and the two frames every connect sends.
    async fn accept_live(listener: &TcpListener) -> (ServerWs, String) {
        let (mut ws, auth) = accept(listener, 25_000).await;
        next_text(&mut ws).await;
        next_text(&mut ws).await;
        (ws, auth)
    }

    async fn next_event(events: &mut mpsc::UnboundedReceiver<SocketEvent>) -> SocketEvent {
        timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("an event in time")
            .expect("the actor is alive")
    }

    /// The next event `wanted` accepts, skipping others.
    async fn event_where(
        events: &mut mpsc::UnboundedReceiver<SocketEvent>,
        wanted: impl Fn(&SocketEvent) -> bool,
    ) -> SocketEvent {
        loop {
            let event = next_event(events).await;
            if wanted(&event) {
                return event;
            }
        }
    }

    /// No connection is made for a while: what "it doesn't come back" means in a test.
    async fn assert_no_connection(listener: &TcpListener) {
        assert!(
            timeout(Duration::from_millis(300), listener.accept())
                .await
                .is_err(),
            "the client connected again"
        );
    }

    #[tokio::test]
    async fn auth_failed_with_a_refused_refresh_signs_out_and_stays_out() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tokens = ScriptedTokens::new(&["rejected"]);
        let (client, mut events) = start_client(&listener, tokens.clone(), |_| {});

        accept_refusing(&listener, "AUTH_FAILED").await;

        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::ConnectError {
                message: "AUTH_FAILED".into()
            }
        );
        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::AuthLost {
                reason: Some("UNAUTHENTICATED".into())
            }
        );
        assert_eq!(tokens.calls(), 1);
        assert_no_connection(&listener).await;
        assert_eq!(
            client.emit("x", Value::Null).await,
            Err(EmitError::NotConnected)
        );
    }

    #[tokio::test]
    async fn a_refused_refresh_carries_its_code_when_no_known_reason_came_first() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tokens = ScriptedTokens::new(&["rejected_banned"]);
        let (_client, mut events) = start_client(&listener, tokens, |_| {});
        accept_refusing(&listener, "AUTH_FAILED").await;
        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::ConnectError {
                message: "AUTH_FAILED".into()
            }
        );
        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::AuthLost {
                reason: Some("ACCOUNT_BANNED".into())
            }
        );
        assert_no_connection(&listener).await;

        // An unknown code still travels as it is; core reads it as Expired.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tokens = ScriptedTokens::new(&["rejected_unknown"]);
        let (_client, mut events) = start_client(&listener, tokens, |_| {});
        accept_refusing(&listener, "AUTH_FAILED").await;
        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::ConnectError {
                message: "AUTH_FAILED".into()
            }
        );
        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::AuthLost {
                reason: Some("SOMETHING_NEW".into())
            }
        );
    }

    #[tokio::test]
    async fn auth_lost_after_session_terminated_carries_the_servers_reason() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tokens = ScriptedTokens::new(&["rejected_banned"]);
        let (_client, mut events) = start_client(&listener, tokens, |_| {});
        let (mut ws, _) = accept_live(&listener).await;

        ws.send(Message::text(
            r#"42["sessionTerminated",{"reason":"ACCOUNT_DELETED"}]"#,
        ))
        .await
        .unwrap();
        ws.send(Message::text("41")).await.unwrap();

        let lost = event_where(&mut events, |event| {
            matches!(event, SocketEvent::AuthLost { .. })
        })
        .await;
        assert_eq!(
            lost,
            SocketEvent::AuthLost {
                reason: Some("ACCOUNT_DELETED".into())
            }
        );
        assert_no_connection(&listener).await;
    }

    #[tokio::test]
    async fn auth_lost_with_no_known_server_reason_uses_the_refusal_code() {
        // Not one of ours, and one that only says why we refreshed.
        for told in ["REVOKED", "TOKEN_EXPIRED"] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let tokens = ScriptedTokens::new(&["rejected_banned"]);
            let (_client, mut events) = start_client(&listener, tokens, |_| {});
            let (mut ws, _) = accept_live(&listener).await;

            ws.send(Message::text(format!(
                r#"42["sessionTerminated",{{"reason":"{told}"}}]"#
            )))
            .await
            .unwrap();
            ws.send(Message::text("41")).await.unwrap();

            let lost = event_where(&mut events, |event| {
                matches!(event, SocketEvent::AuthLost { .. })
            })
            .await;
            assert_eq!(
                lost,
                SocketEvent::AuthLost {
                    reason: Some("ACCOUNT_BANNED".into())
                }
            );
            assert_no_connection(&listener).await;
        }
    }

    #[tokio::test]
    async fn auth_failed_with_an_unreachable_refresh_retries_then_reconnects_with_the_new_token() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tokens = ScriptedTokens::new(&["unavailable"]);
        let (_client, mut events) = start_client(&listener, tokens.clone(), |_| {});

        assert_eq!(
            handshake(&accept_refusing(&listener, "AUTH_FAILED").await)["token"],
            "Bearer first"
        );
        // The first refresh fails, the one a second later works, and then it connects.
        let (_ws, auth) = accept_live(&listener).await;

        assert_eq!(handshake(&auth)["token"], "Bearer fresh");
        assert_eq!(tokens.calls(), 2);
        assert!(matches!(
            event_where(&mut events, |event| matches!(
                event,
                SocketEvent::Connected { .. } | SocketEvent::AuthLost { .. }
            ))
            .await,
            SocketEvent::Connected { .. }
        ));
    }

    #[tokio::test]
    async fn a_refusal_other_than_auth_backs_off_without_a_refresh() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tokens = ScriptedTokens::new(&[]);
        let (_client, mut events) = start_client(&listener, tokens.clone(), |_| {});

        accept_refusing(&listener, "RATE_LIMITED").await;
        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::ConnectError {
                message: "RATE_LIMITED".into()
            }
        );
        let (_ws, auth) = accept_live(&listener).await;

        assert_eq!(handshake(&auth)["token"], "Bearer first");
        assert_eq!(tokens.calls(), 0);
    }

    #[tokio::test]
    async fn a_server_disconnect_without_a_reason_waits_a_second_each_time_and_never_signs_out() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tokens = ScriptedTokens::new(&[]);
        let (_client, mut events) = start_client(&listener, tokens.clone(), |_| {});
        let (mut ws, _) = accept_live(&listener).await;

        // More than the three the web's dead cap would have allowed.
        for _ in 0..4 {
            ws.send(Message::text("41")).await.unwrap();
            let cut = Instant::now();
            ws = accept_live(&listener).await.0;
            let waited = cut.elapsed();
            assert!(
                (Duration::from_millis(900)..Duration::from_secs(3)).contains(&waited),
                "{waited:?}"
            );
        }

        let mut seen = Vec::new();
        while let Ok(event) = events.try_recv() {
            seen.push(event);
        }
        assert!(
            !seen
                .iter()
                .any(|event| matches!(event, SocketEvent::AuthLost { .. }))
        );
        assert_eq!(
            seen.iter()
                .filter(|event| **event
                    == SocketEvent::Disconnected {
                        reason: "io server disconnect".into()
                    })
                .count(),
            4
        );
        assert_eq!(
            tokens.calls(),
            0,
            "a plain disconnect is no reason to refresh"
        );
    }

    #[tokio::test]
    async fn disconnect_says_goodbye_and_does_not_come_back() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});
        let (mut ws, _) = accept_live(&listener).await;

        client.disconnect();

        assert_eq!(next_text(&mut ws).await, "41");
        assert_eq!(
            event_where(&mut events, |event| matches!(
                event,
                SocketEvent::Disconnected { .. }
            ))
            .await,
            SocketEvent::Disconnected {
                reason: "io client disconnect".into()
            }
        );
        assert_no_connection(&listener).await;
        assert_eq!(
            client.emit("x", Value::Null).await,
            Err(EmitError::NotConnected)
        );
        // And connect brings it back.
        client.connect();
        accept_live(&listener).await;
    }

    #[tokio::test]
    async fn disconnect_ends_a_connection_attempt_at_once() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, _events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});
        // A server that takes the WebSocket and then says nothing.
        let mut ws = accept_raw(&listener).await;

        client.disconnect();

        let ended = timeout(Duration::from_secs(2), ws.next())
            .await
            .expect("the attempt ended");
        assert!(!matches!(ended, Some(Ok(Message::Text(_)))), "{ended:?}");
        assert_no_connection(&listener).await;
    }

    #[tokio::test]
    async fn disconnect_ends_a_session_recovery_at_once() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tokens = ScriptedTokens::held();
        let (client, _events) = start_client(&listener, tokens.clone(), |_| {});
        accept_refusing(&listener, "AUTH_FAILED").await;
        for _ in 0..500 {
            if tokens.calls() == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(tokens.calls(), 1, "the recovery's refresh started");

        client.disconnect();

        // Answered by an actor that is no longer waiting on the refresh.
        assert_eq!(
            timeout(Duration::from_secs(2), client.emit("x", Value::Null))
                .await
                .expect("the recovery ended"),
            Err(EmitError::NotConnected)
        );
        tokens.gate.as_ref().unwrap().add_permits(1);
        assert_no_connection(&listener).await;
    }

    // Unix: the flood is written from a thread of its own, on a copy of the socket.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_flood_of_frames_does_not_hold_up_a_disconnect() {
        use std::io::{Read, Write};
        use std::os::fd::AsFd;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});
        let (ws, _) = accept_live(&listener).await;
        let fd = ws.get_ref().as_fd().try_clone_to_owned().unwrap();
        let mut write = std::net::TcpStream::from(fd);
        write.set_nonblocking(false).unwrap();
        let mut read = write.try_clone().unwrap();
        // Under the WebSocket: thousands of frames a write, far faster than they are read, so
        // there is always another one waiting.
        let flood = std::thread::spawn(move || {
            let text = br#"42["n",1]"#;
            let mut frame = vec![0x81, text.len() as u8];
            frame.extend_from_slice(text);
            let batch = frame.repeat(6_000);
            while write.write_all(&batch).is_ok() {}
        });
        // Well into it.
        for _ in 0..20_000 {
            next_event(&mut events).await;
        }
        // Keeps memory flat while the test waits.
        let drain = tokio::spawn(async move { while events.recv().await.is_some() {} });

        client.disconnect();

        // The client sends nothing else here, so its first byte is the goodbye.
        let goodbye = tokio::task::spawn_blocking(move || {
            read.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let got = read.read(&mut [0u8; 1]).map(|_| ());
            let _ = read.shutdown(std::net::Shutdown::Both);
            got
        })
        .await
        .unwrap();
        drain.abort();
        flood.join().unwrap();
        assert!(goodbye.is_ok(), "the disconnect waited behind the frames");
    }

    #[tokio::test]
    async fn a_bad_frame_is_reported_and_the_session_carries_on() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});
        let (mut ws, _) = accept_live(&listener).await;
        assert!(matches!(
            next_event(&mut events).await,
            SocketEvent::Connected { .. }
        ));

        for bad in ["42{not json", "451-[\"x\"]", "9", "42/admin,[\"x\"]"] {
            ws.send(Message::text(bad)).await.unwrap();
            let SocketEvent::ConnectError { message } = next_event(&mut events).await else {
                panic!("{bad:?} was not reported");
            };
            assert!(message.starts_with("bad frame"), "{message}");
        }
        // A binary frame isn't an event either.
        ws.send(Message::binary(vec![1, 2, 3])).await.unwrap();
        ws.send(Message::text(r#"42["after",1]"#)).await.unwrap();

        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::Event {
                name: "after".into(),
                payload: json!(1)
            }
        );
        assert_no_connection(&listener).await;
    }

    #[tokio::test]
    async fn a_bad_engine_open_fails_the_attempt_and_the_next_one_connects() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});

        let mut ws = accept_raw(&listener).await;
        ws.send(Message::text(r#"0{"sid":"e1"}"#)).await.unwrap();
        let SocketEvent::ConnectError { message } = next_event(&mut events).await else {
            panic!("no connect error");
        };
        assert!(message.starts_with("expected engine open"), "{message}");

        accept_live(&listener).await;
    }

    #[tokio::test]
    async fn an_event_before_the_namespace_connect_fails_the_attempt() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});

        let (mut ws, _) = accept_opened(&listener).await;
        ws.send(Message::text(r#"42["early",1]"#)).await.unwrap();
        let SocketEvent::ConnectError { message } = next_event(&mut events).await else {
            panic!("no connect error");
        };
        assert!(message.starts_with("expected connect"), "{message}");

        accept_live(&listener).await;
    }

    #[tokio::test]
    async fn a_ping_during_the_handshake_is_answered() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});

        let (mut ws, _) = accept_opened(&listener).await;
        ws.send(Message::text("2")).await.unwrap();
        assert_eq!(next_text(&mut ws).await, "3");
        ws.send(Message::text("6")).await.unwrap();
        ws.send(Message::text(r#"40{"sid":"s9"}"#)).await.unwrap();

        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::Connected { sid: "s9".into() }
        );
    }

    #[tokio::test]
    async fn a_server_that_never_opens_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |config| {
            config.connect_timeout = Duration::from_millis(100);
        });

        let _silent = accept_raw(&listener).await;

        assert_eq!(
            next_event(&mut events).await,
            SocketEvent::ConnectError {
                message: "timeout".into()
            }
        );
        accept_live(&listener).await;
    }

    #[tokio::test]
    async fn an_engine_close_or_a_websocket_close_reconnects() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (_client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});

        let (mut ws, _) = accept_live(&listener).await;
        ws.send(Message::text("1")).await.unwrap();
        let (mut ws, _) = accept_live(&listener).await;
        ws.close(None).await.unwrap();
        accept_live(&listener).await;

        let mut reasons = Vec::new();
        while reasons.len() < 2 {
            if let SocketEvent::Disconnected { reason } = next_event(&mut events).await {
                reasons.push(reason);
            }
        }
        assert_eq!(reasons, ["transport close", "transport close"]);
    }

    #[tokio::test]
    async fn restart_transport_drops_the_socket_and_connects_again() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});
        let (mut ws, _) = accept_live(&listener).await;

        client.restart_transport();

        // No goodbye: the old socket just ends.
        let ended = timeout(Duration::from_secs(5), ws.next()).await.unwrap();
        assert!(
            !matches!(&ended, Some(Ok(Message::Text(text))) if text.as_str() == "41"),
            "{ended:?}"
        );
        accept_live(&listener).await;
        assert_eq!(
            event_where(&mut events, |event| matches!(
                event,
                SocketEvent::Disconnected { .. }
            ))
            .await,
            SocketEvent::Disconnected {
                reason: "transport close".into()
            }
        );
    }

    #[tokio::test]
    async fn a_late_or_unknown_ack_changes_nothing() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, mut events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});
        let (mut ws, _) = accept_live(&listener).await;

        let gave_up = client
            .emit_with_ack("slow", json!({}), Duration::from_millis(20))
            .await;
        assert_eq!(gave_up, Err(EmitError::Timeout));
        assert_eq!(next_text(&mut ws).await, r#"422["slow",{}]"#);
        ws.send(Message::text(r#"432["late"]"#)).await.unwrap();
        ws.send(Message::text(r#"43999["unknown"]"#)).await.unwrap();

        // The next call gets its own answer, not a stale one.
        let call = tokio::spawn({
            let client = client.clone();
            async move {
                client
                    .emit_with_ack("next", json!({}), Duration::from_secs(5))
                    .await
            }
        });
        assert_eq!(next_text(&mut ws).await, r#"423["next",{}]"#);
        ws.send(Message::text(r#"433["mine"]"#)).await.unwrap();
        assert_eq!(call.await.unwrap(), Ok(vec![json!("mine")]));
        assert!(matches!(
            next_event(&mut events).await,
            SocketEvent::Connected { .. }
        ));
        assert!(events.try_recv().is_err(), "an ack is not an event");
    }

    #[tokio::test]
    async fn acks_that_timed_out_are_not_kept() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (client, _events) = start_client(&listener, ScriptedTokens::new(&[]), |_| {});
        let (mut ws, _) = accept_live(&listener).await;

        for _ in 0..3 {
            let result = client
                .emit_with_ack("slow", json!({}), Duration::from_millis(10))
                .await;
            assert_eq!(result, Err(EmitError::Timeout));
            next_text(&mut ws).await;
        }
        let waiting = tokio::spawn({
            let client = client.clone();
            async move {
                client
                    .emit_with_ack("waiting", json!({}), Duration::from_secs(5))
                    .await
            }
        });
        next_text(&mut ws).await;

        // Only the call still waiting holds a place.
        assert_eq!(client.pending_acks().await, 1);
        ws.send(Message::text(r#"435["ok"]"#)).await.unwrap();
        assert_eq!(waiting.await.unwrap(), Ok(vec![json!("ok")]));
        assert_eq!(client.pending_acks().await, 0);
    }

    #[tokio::test]
    async fn a_second_token_expiring_during_a_refresh_does_not_start_another() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tokens = ScriptedTokens::held();
        let (_client, mut events) = start_client(&listener, tokens.clone(), |_| {});
        let (mut ws, _) = accept_live(&listener).await;

        ws.send(Message::text(r#"42["tokenExpiring",{"expiresAt":1}]"#))
            .await
            .unwrap();
        for _ in 0..500 {
            if tokens.calls() == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(tokens.calls(), 1, "the first refresh started");
        ws.send(Message::text(r#"42["tokenExpiring",{"expiresAt":1}]"#))
            .await
            .unwrap();
        // Both reached the actor.
        for _ in 0..2 {
            event_where(
                &mut events,
                |event| matches!(event, SocketEvent::Event { name, .. } if name == TOKEN_EXPIRING),
            )
            .await;
        }
        ws.send(Message::text("2")).await.unwrap();
        assert_eq!(next_text(&mut ws).await, "3");
        // A second refresh would start within a few ticks of the actor's loop.
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            assert_eq!(tokens.calls(), 1, "a second refresh started");
        }
        tokens.gate.as_ref().unwrap().add_permits(2);
        assert_eq!(
            next_text(&mut ws).await,
            r#"422["reauthenticate",{"token":"Bearer fresh"}]"#
        );
        // A tokenExpiring after it finished refreshes again.
        ws.send(Message::text(r#"42["tokenExpiring",{"expiresAt":2}]"#))
            .await
            .unwrap();
        assert_eq!(
            next_text(&mut ws).await,
            r#"423["reauthenticate",{"token":"Bearer fresh"}]"#
        );
        assert_eq!(tokens.calls(), 2);
    }

    #[test]
    fn backoff_doubles_from_the_base_and_stops_at_the_cap() {
        let mut config = SocketConfig::new("http://x");
        config.randomization = 0.0;
        let delays: Vec<u64> = (0..8)
            .map(|attempts| backoff_delay(&config, attempts, 0.5).as_millis() as u64)
            .collect();
        assert_eq!(
            delays,
            [1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000, 30_000]
        );
        // However many attempts: the exponent stops growing, and nothing overflows.
        assert_eq!(
            backoff_delay(&config, u32::MAX, 0.5),
            Duration::from_secs(30)
        );
    }

    #[test]
    fn backoff_jitter_spreads_by_the_randomization_either_way() {
        let config = SocketConfig::new("http://x");
        // Randomization 0.5: from half to one and a half times the step.
        assert_eq!(backoff_delay(&config, 1, 0.0), Duration::from_millis(1_000));
        assert_eq!(backoff_delay(&config, 1, 0.5), Duration::from_millis(2_000));
        assert_eq!(backoff_delay(&config, 1, 0.999_999).as_millis(), 2_999);
        // Spread never lifts a delay past the cap.
        assert_eq!(
            backoff_delay(&config, 5, 0.999_999),
            Duration::from_secs(30)
        );
    }

    #[test]
    fn backoff_with_a_zero_base_is_zero() {
        let mut config = SocketConfig::new("http://x");
        config.reconnect_delay = Duration::ZERO;
        for attempts in [0, 1, 30] {
            assert_eq!(backoff_delay(&config, attempts, 0.9), Duration::ZERO);
        }
    }

    #[test]
    fn jitter_stays_in_range() {
        for _ in 0..1000 {
            assert!((0.0..1.0).contains(&jitter_unit()));
        }
    }
}

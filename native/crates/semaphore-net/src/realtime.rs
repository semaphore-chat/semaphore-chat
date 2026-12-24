//! [`Realtime`] over the Socket.IO session in [`crate::socket`].
//!
//! The session is started on `connect()`, against the server [`HttpBackend`] holds then, because
//! core sets the server URL at sign-in and the socket config fixes a base URL when it starts.
//! Its events go to [`Core::ingest`] once [`SocketRealtime::attach`] has given it the core, which
//! can't exist before the services it is built from.
//!
//! A socket is started for one session (a server and a sign-in) and ends with it: it is given no
//! other's tokens, and once replaced or disconnected none of its events reach core.
//!
//! Tokens come from the backend, so the socket's reauthentication and a REST call that finds the
//! access token expired share one refresh.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use semaphore_core::Core;
use semaphore_core::realtime::{Realtime, RealtimeError, RealtimeEvent};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::backend::HttpBackend;
use crate::socket::{EmitError, Refresh, SocketClient, SocketConfig, SocketEvent, TokenSource};

/// The tokens of the one session the socket was started for.
struct BackendTokens {
    backend: HttpBackend,
    session: u64,
}

#[async_trait]
impl TokenSource for BackendTokens {
    async fn access_token(&self) -> Option<String> {
        self.backend.access_token_of(self.session)
    }

    async fn refresh(&self) -> Refresh {
        let Some(result) = self.backend.refresh_access_token_of(self.session).await else {
            return Refresh::Ended;
        };
        match result {
            Ok(token) => Refresh::Refreshed(token),
            // The same words as the rig: the server refused the session; only its code travels.
            Err(error) if matches!(error.status, 401 | 403) => {
                Refresh::Rejected(error.code.as_str().into_owned())
            }
            Err(_) => Refresh::Unavailable,
        }
    }
}

struct Live {
    session: u64,
    client: SocketClient,
    /// Whether this socket's events still go to core.
    open: Arc<AtomicBool>,
}

impl Live {
    /// Disconnects. Nothing more of this socket's is applied to core from here on.
    fn end(self) {
        self.open.store(false, Ordering::SeqCst);
        self.client.set_idle(false);
        self.client.disconnect();
    }
}

#[derive(Default)]
struct State {
    core: Option<Core>,
    live: Option<Live>,
    idle: bool,
}

pub struct SocketRealtime {
    config: SocketConfig,
    backend: HttpBackend,
    state: Mutex<State>,
}

impl SocketRealtime {
    /// `config` supplies the timings; its `base_url` is replaced with the backend's server URL
    /// at each `connect()`.
    pub fn new(config: SocketConfig, backend: HttpBackend) -> Arc<Self> {
        Arc::new(Self {
            config,
            backend,
            state: Mutex::new(State::default()),
        })
    }

    /// Where socket events go. Call once, after building the core with this as its realtime.
    pub fn attach(&self, core: Core) {
        self.lock().core = Some(core);
    }

    /// Forgets the core and ends the socket session, for a host that is done with both. The core
    /// holds this as its realtime, so without it neither is ever freed: what a host that starts
    /// more than one core in a process (a test, a restart) calls when it shuts one down.
    pub fn detach(&self) {
        self.lock().core = None;
        self.disconnect();
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn client(&self) -> Option<SocketClient> {
        self.lock().live.as_ref().map(|live| live.client.clone())
    }
}

fn forward(core: Core, mut events: UnboundedReceiver<SocketEvent>, open: Arc<AtomicBool>) {
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            let event = match event {
                SocketEvent::Connected { sid } => RealtimeEvent::Connected { sid },
                SocketEvent::Disconnected { reason } => RealtimeEvent::Disconnected { reason },
                SocketEvent::ConnectError { message } => RealtimeEvent::ConnectError { message },
                SocketEvent::Event { name, payload } => RealtimeEvent::Event { name, payload },
                SocketEvent::Resumed => RealtimeEvent::Resumed,
                SocketEvent::Subscribed => RealtimeEvent::Subscribed,
                SocketEvent::Reauthenticated { result } => {
                    RealtimeEvent::Reauthenticated { result }
                }
                SocketEvent::AuthLost { reason } => RealtimeEvent::AuthLost { reason },
            };
            core.ingest_while(event, || open.load(Ordering::SeqCst));
            if !open.load(Ordering::SeqCst) {
                break;
            }
        }
    });
}

#[async_trait]
impl Realtime for SocketRealtime {
    fn connect(&self) {
        // Read under the lock: a concurrent `connect` must not replace a later session's socket
        // with one for what was read before it.
        let mut state = self.lock();
        let Some((base_url, session)) = self.backend.session() else {
            log::warn!("realtime connect with no server URL set");
            return;
        };
        if let Some(live) = &state.live
            && live.session == session
        {
            live.client.connect();
            return;
        }
        let Some(core) = state.core.clone() else {
            log::warn!("realtime connect before attach: no core to send events to");
            return;
        };
        let mut config = self.config.clone();
        config.base_url = base_url;
        let tokens = BackendTokens {
            backend: self.backend.clone(),
            session,
        };
        let (client, events) = SocketClient::start(config, Arc::new(tokens));
        let open = Arc::new(AtomicBool::new(true));
        forward(core, events, open.clone());
        client.set_idle(state.idle);
        client.connect();
        let replaced = state.live.replace(Live {
            session,
            client,
            open,
        });
        drop(state);
        // Another server or sign-in: the old socket ends with its session.
        if let Some(replaced) = replaced {
            replaced.end();
        }
    }

    fn disconnect(&self) {
        let live = {
            let mut state = self.lock();
            state.idle = false;
            state.live.take()
        };
        if let Some(live) = live {
            live.end();
        }
    }

    fn set_idle(&self, idle: bool) {
        let mut state = self.lock();
        state.idle = idle;
        if let Some(live) = &state.live {
            live.client.set_idle(idle);
        }
    }

    fn restart_transport(&self) {
        if let Some(client) = self.client() {
            client.restart_transport();
        }
    }

    fn suspend(&self) {
        if let Some(client) = self.client() {
            client.suspend();
        }
    }

    fn resume(&self, refresh: bool) {
        if let Some(client) = self.client() {
            client.resume(refresh);
        }
    }

    async fn emit(&self, event: String, payload: Value) -> Result<(), RealtimeError> {
        let client = self.client().ok_or(RealtimeError::NotConnected)?;
        client.emit(&event, payload).await.map_err(map_error)
    }

    async fn emit_with_ack(
        &self,
        event: String,
        payload: Value,
        wait_ms: u64,
    ) -> Result<Vec<Value>, RealtimeError> {
        let client = self.client().ok_or(RealtimeError::NotConnected)?;
        client
            .emit_with_ack(&event, payload, Duration::from_millis(wait_ms))
            .await
            .map_err(map_error)
    }
}

/// `ConnectionLost` means the server may have acted, so it must not read as `NotConnected`, which
/// core treats as safe to send again unchanged.
fn map_error(error: EmitError) -> RealtimeError {
    match error {
        EmitError::NotConnected => RealtimeError::NotConnected,
        EmitError::ConnectionLost | EmitError::Timeout => RealtimeError::AckTimedOut,
        EmitError::Closed => RealtimeError::Closed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use semaphore_core::ConnectionState;
    use semaphore_core::Services;
    use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};

    struct Nothing;
    impl Clock for Nothing {
        fn now_ms(&self) -> u64 {
            0
        }
    }
    impl EventSink for Nothing {
        fn on_event(&self, _: CoreEvent) {}
    }
    impl SecretStore for Nothing {
        fn load(&self, _: String) -> Result<Option<String>, CoreError> {
            Ok(None)
        }
        fn save(&self, _: String, _: String) -> Result<(), CoreError> {
            Ok(())
        }
        fn delete(&self, _: String) -> Result<(), CoreError> {
            Ok(())
        }
    }

    /// Events already queued when a socket ends stay where they are.
    #[tokio::test]
    async fn an_ended_socket_delivers_nothing_more_to_core() {
        let backend = HttpBackend::new(Arc::new(Nothing), crate::ClientInfo::desktop());
        let realtime = SocketRealtime::new(SocketConfig::new("unused"), backend.clone());
        let core = Core::with_services(
            Arc::new(Nothing),
            Arc::new(Nothing),
            Services {
                backend: Arc::new(backend),
                realtime,
                media: None,
            },
        );
        let (events, receiver) = tokio::sync::mpsc::unbounded_channel();
        let (client, _) = SocketClient::start(
            SocketConfig::new("unused"),
            Arc::new(BackendTokens {
                backend: HttpBackend::new(Arc::new(Nothing), crate::ClientInfo::desktop()),
                session: 0,
            }),
        );
        let open = Arc::new(AtomicBool::new(true));
        forward(core.clone(), receiver, open.clone());
        let live = Live {
            session: 0,
            client,
            open,
        };
        events
            .send(SocketEvent::Connected { sid: "s".into() })
            .unwrap();
        while core.connection() != ConnectionState::Connected {
            tokio::task::yield_now().await;
        }

        // What a sign-out leaves, with a late event of the old socket still queued.
        core.ingest(RealtimeEvent::Disconnected {
            reason: "signed out".into(),
        });
        events
            .send(SocketEvent::Connected { sid: "late".into() })
            .unwrap();
        live.end();
        // The forwarder lets go of the queue once it has seen that the socket ended.
        let _ = tokio::time::timeout(Duration::from_secs(2), events.closed()).await;

        assert_eq!(core.connection(), ConnectionState::Disconnected);
    }
}

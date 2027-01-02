//! One server's whole network half: its backend, socket and core, with core's driver running
//! ([`open_server`]), and what an app has once for all of them ([`Shared`]).
//!
//! Each stack has its own session, tokens, socket and core; a stack made for a listed server
//! ([`ServerAt::Listed`]) talks to that address and no other. What they share holds nothing of any
//! server's answers: the runtime, the secret store's thread (keys name their server) and the timer
//! that wakes failed queries.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use semaphore_core::platform::{Clock, EventSink, MediaEngine, SecretStore};
use semaphore_core::retry::MAX_TIMER_MS;
use semaphore_core::servers::ServerEntry;
use semaphore_core::{Core, Services};
use tokio::runtime::Handle;

use crate::backend::{Secrets, server_address};
use crate::e2ee_store::DeviceStore;
use crate::socket::SocketConfig;
use crate::{ClientInfo, HttpBackend, SocketRealtime, Timeouts};
use semaphore_core::e2ee::store::E2eeStore;

/// The cores the retry timer looks at, by their stack's number.
type Retrying = Mutex<Vec<(u64, Core)>>;

/// The listed servers that have a stack open, by address, with that stack's number.
type Claims = Mutex<HashMap<String, u64>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What an app has once, however many servers it has open. The app owns the runtime, and stops it
/// after closing its stacks.
pub struct Shared {
    runtime: Handle,
    clock: Arc<dyn Clock>,
    client: ClientInfo,
    app_version: String,
    secrets: Secrets,
    socket: SocketConfig,
    retrying: Arc<Retrying>,
    listed: Arc<Claims>,
    opened: AtomicU64,
    data_dir: Option<PathBuf>,
}

impl Shared {
    /// `legacy_server` is the address this install's unnamed files belong to
    /// (`semaphore_core::servers::legacy_address`). `app_version` goes into diagnostics reports.
    /// Starts the retry timer on `runtime` and the secret store's thread.
    pub fn new(
        runtime: Handle,
        clock: Arc<dyn Clock>,
        secrets: Arc<dyn SecretStore>,
        client: ClientInfo,
        app_version: String,
        legacy_server: Option<&str>,
    ) -> Self {
        let retrying = Arc::new(Retrying::default());
        runtime.spawn(retry_timer(Arc::downgrade(&retrying)));
        Self {
            runtime,
            clock,
            client,
            app_version,
            secrets: Secrets::start(secrets, legacy_server, Timeouts::default().store_retry),
            socket: SocketConfig::new("unused"),
            retrying,
            listed: Arc::default(),
            opened: AtomicU64::new(0),
            data_dir: None,
        }
    }

    /// Where the app keeps its files: encryption keys need it for their state.
    pub fn with_data_dir(mut self, data_dir: PathBuf) -> Self {
        self.data_dir = Some(data_dir);
        self
    }

    /// Where encryption keys and state are kept; `None` without a data folder, and then there is
    /// no encryption.
    pub fn e2ee_store(&self) -> Option<Arc<dyn E2eeStore>> {
        let data_dir = self.data_dir.as_deref()?;
        Some(Arc::new(DeviceStore::new(data_dir, self.secrets.clone())))
    }

    /// Deletes what the secret store holds for a removed server. Its stack is closed first.
    /// **Blocks** for at most `limit`: not on the UI thread.
    pub fn forget(&self, url: &str, limit: Duration) -> bool {
        self.secrets.forget(url, limit)
    }

    /// Other socket timings, for tests. Its `base_url` is never used.
    pub fn with_socket_config(mut self, socket: SocketConfig) -> Self {
        self.socket = socket;
        self
    }
}

/// Fetches again, in every open core, the failed queries a view shows whose wait is over
/// (`semaphore_core::retry`). Never sleeps longer than `MAX_TIMER_MS`, so a failure recorded or a
/// server opened meanwhile is seen in time. Ends once [`Shared`] and every stack are gone.
async fn retry_timer(retrying: Weak<Retrying>) {
    loop {
        let Some(open) = retrying.upgrade() else {
            return;
        };
        let due_in = retry_due(&open, |core| {
            let queries = core.retry_due_queries();
            let replay = core.poll_warming_replay();
            queries.into_iter().chain(replay).min()
        });
        drop(open);
        tokio::time::sleep(Duration::from_millis(due_in)).await;
    }
}

/// One turn of the timer: `retry` on each open core, and how long until the next turn. A core
/// that panics must not stop the others' retries, and is left out from then on: it would panic
/// every time, and each panic writes a crash report over an older one.
fn retry_due<C: Clone>(open: &Mutex<Vec<(u64, C)>>, retry: impl Fn(&C) -> Option<u64>) -> u64 {
    let cores = lock(open).clone();
    cores
        .iter()
        .filter_map(|(number, core)| {
            catch_unwind(AssertUnwindSafe(|| retry(core))).unwrap_or_else(|_| {
                log::error!("a server's retries panicked; they stop");
                lock(open).retain(|(known, _)| known != number);
                None
            })
        })
        .min()
        .unwrap_or(MAX_TIMER_MS)
        .clamp(1, MAX_TIMER_MS)
}

/// Which server a stack is for.
pub enum ServerAt<'a> {
    /// A server of the list. The stack talks to its address and no other, for as long as it
    /// lives, and has read the session stored for it: the host calls `Core::restore_session`.
    /// One at a time per address: two would present the same refresh token.
    Listed(&'a ServerEntry),
    /// The one stack of an app that shows one server, and the exception to the rule above: core's
    /// `sign_in`, `restore_session`, `probe_server` and `use_server` move it, which the connect
    /// step and "Change server" need while the screens hold one core. The backend drops the old
    /// server's tokens at each move. `last_server` is the address whose stored session to read
    /// now. Goes away when the screens are split per server (#1575).
    Movable { last_server: Option<&'a str> },
}

/// [`open_server`] was asked for a listed server that already has a stack open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlreadyOpen;

impl fmt::Display for AlreadyOpen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("this server is already open")
    }
}

impl std::error::Error for AlreadyOpen {}

/// One server's backend, socket and core, with core's driver running on the shared runtime.
/// Closed when dropped.
pub struct ServerStack {
    core: Core,
    backend: HttpBackend,
    realtime: Arc<SocketRealtime>,
    runtime: Handle,
    /// Its place in the retry timer, which this keeps running: an app may drop [`Shared`] once
    /// its stacks are open.
    timed: Option<(Arc<Retrying>, u64)>,
    /// A listed server's address, held until closed.
    claim: Option<(Arc<Claims>, u64)>,
}

impl ServerStack {
    /// A stack around parts a test built itself: no driver and no retry timer.
    #[doc(hidden)]
    pub fn from_parts(
        core: Core,
        backend: HttpBackend,
        realtime: Arc<SocketRealtime>,
        runtime: Handle,
    ) -> Self {
        Self {
            core,
            backend,
            realtime,
            runtime,
            timed: None,
            claim: None,
        }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    pub fn backend(&self) -> &HttpBackend {
        &self.backend
    }

    /// Ends core's driver (and with it what it was fetching or sending), the socket and the
    /// retries, and lets the core and backend be freed once the host's handles go. Not a
    /// sign-out: the stored session stays. Safe at any time, also while connecting, from any
    /// thread, and more than once. It does not leave a call, and a command the host is still
    /// running finishes on its own; a host that leaves a call or waits for a token refresh does
    /// so first.
    pub fn close(&self) {
        if let Some((retrying, number)) = &self.timed {
            lock(retrying).retain(|(known, _)| known != number);
        }
        self.core.shutdown();
        // The socket's goodbye is spawned.
        let _entered = self.runtime.enter();
        self.realtime.detach();
        // By number: closing again must not free the address a later stack holds.
        if let Some((listed, number)) = &self.claim {
            lock(listed).retain(|_, holder| holder != number);
        }
    }
}

impl Drop for ServerStack {
    fn drop(&mut self) {
        self.close();
    }
}

/// Builds the backend, socket and core for one server, and starts core's driver. `sink` gets this
/// core's events and no other's. `media` is the voice engine, `None` for no voice.
///
/// **Blocks while the server's stored session is read**, which on a locked keyring means until its
/// unlock prompt is answered: not on the UI thread.
///
/// Only [`ServerAt::Listed`] can fail, with [`AlreadyOpen`], until the open stack is closed.
pub fn open_server(
    shared: &Shared,
    at: ServerAt<'_>,
    sink: Arc<dyn EventSink>,
    media: Option<Arc<dyn MediaEngine>>,
) -> Result<ServerStack, AlreadyOpen> {
    let number = shared.opened.fetch_add(1, Ordering::Relaxed);
    let claim = match &at {
        ServerAt::Listed(entry) => match lock(&shared.listed).entry(server_address(&entry.url)) {
            Entry::Occupied(_) => return Err(AlreadyOpen),
            Entry::Vacant(free) => {
                free.insert(number);
                Some((shared.listed.clone(), number))
            }
        },
        ServerAt::Movable { .. } => None,
    };
    let (restore, pin) = match at {
        ServerAt::Listed(entry) => (Some(entry.url.as_str()), Some(entry.url.as_str())),
        ServerAt::Movable { last_server } => (last_server, None),
    };
    let backend = HttpBackend::on(
        &shared.secrets,
        Timeouts::default(),
        shared.client.clone(),
        restore.map(str::to_owned),
        pin,
    );
    let realtime = SocketRealtime::new(shared.socket.clone(), backend.clone());
    let core = Core::with_services(
        shared.clock.clone(),
        sink,
        Services {
            backend: Arc::new(backend.clone()),
            realtime: realtime.clone(),
            media,
        },
    );
    realtime.attach(core.clone());
    core.set_app_version(shared.app_version.clone());
    let store = shared.e2ee_store();
    // Said before anything can be sent: the engine's task may run later than the first send.
    if store.is_some() {
        core.expect_e2ee();
    }
    let driver = core.clone();
    shared.runtime.spawn(async move { driver.drive().await });
    if let Some(store) = store {
        let engine = core.clone();
        shared
            .runtime
            .spawn(async move { engine.drive_e2ee(store).await });
    }
    lock(&shared.retrying).push((number, core.clone()));
    Ok(ServerStack {
        core,
        backend,
        realtime,
        runtime: shared.runtime.clone(),
        timed: Some((shared.retrying.clone(), number)),
        claim,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_that_panics_is_asked_once_and_the_others_keep_being_retried() {
        let calls = [AtomicU64::new(0), AtomicU64::new(0)];
        let open = Mutex::new(vec![(0, 0_usize), (1, 1)]);
        for _ in 0..3 {
            let due_in = retry_due(&open, |&core| {
                calls[core].fetch_add(1, Ordering::Relaxed);
                assert!(core != 0, "a broken core");
                Some(7)
            });
            assert_eq!(due_in, 7);
        }
        assert_eq!(calls[0].load(Ordering::Relaxed), 1);
        assert_eq!(calls[1].load(Ordering::Relaxed), 3);
    }
}

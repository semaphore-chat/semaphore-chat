//! [`Backend`] over the generated `semaphore-api` client.
//!
//! What lives here, and not in core: the tokens, their single-flight refresh, and their
//! persistence in a [`SecretStore`].
//!
//! - **Client identity.** The host supplies a [`ClientInfo`]: sign-in and refresh carry its
//!   `X-Client-Type` (`desktop-native` or `mobile-native`), an `X-Device-Id` and the install's
//!   `X-Device-Name`, as the contract's header parameters on those operations (the only ones the
//!   backend reads them on). The backend (`backend/src/auth/client-type.util.ts`,
//!   `isNativeClientType`) answers them with the refresh token in the body, and refuses a native
//!   one without the device id and a user agent. The contract doesn't model `User-Agent`, so every
//!   request carries [`ClientInfo::user_agent`] as a default header.
//! - **Authorization.** The generated client has no per-request hook, so the reqwest client
//!   behind it carries `Authorization` as a default header, and is rebuilt when the access token
//!   changes. That is at most once per refresh.
//! - **Refresh.** A 401 `UNAUTHENTICATED` on an authenticated call starts one refresh. Callers that
//!   fail meanwhile wait for it and share its result, then each retries once. A rejected refresh
//!   (401 or 403) ends the session here: tokens dropped, stored token deleted.
//! - **Sessions.** A signed-in session has a generation, which sign-out, a server change and a new
//!   login each move on. Anything that started under an older generation (a refresh, a login, a
//!   call about to retry) drops its result and gets an error: it never touches the tokens or the
//!   store, so one server's token can't reach another and a sign-out can't be undone.
//! - **Secrets.** Tokens are wrapped in [`Token`], whose `Debug` is redacted, and never logged or
//!   put into an error. The login response core receives has its refresh token removed.
//! - **The store.** A keyring can block on D-Bus or sit at an unlock prompt, so it is only ever
//!   touched on its own thread. Writes are queued in the same critical section that changes the
//!   session, so they reach the store in the order the session changed: a sign-out can't lose a
//!   race to a save. Callers wait [`Timeouts::store_wait`] for their write at most, and it stays
//!   queued after that. A save that fails is kept in memory and tried again, or, when the store is
//!   locked or not running, with the next save.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue, USER_AGENT};
use semaphore_api::error::from_progenitor_without_page;
use semaphore_api::{ByteStream, Client, Error, ResponseValue};
use semaphore_core::backend::{BackendError, BackendResult, SessionStorage};
use semaphore_core::platform::{CoreError, SecretStore};
use semaphore_wire::enums::ErrorCode;
use semaphore_wire::types as wire;
use tokio::sync::oneshot;
use tokio::time::timeout;

use crate::{Timeouts, http_client_with_timeouts};

mod client_info;
pub use client_info::{ClientInfo, ClientInfoError, ClientKind};

/// Each server has its own device id, under this and its address (see [`server_address`]).
const DEVICE_ID_PREFIX: &str = "device-id:";
/// The one device id an install had before each server got its own, which an older version still
/// reads. It belongs to the server [`DEVICE_ID_OWNER_KEY`] names; written once, by a new install,
/// and never changed or deleted.
const SHARED_DEVICE_ID_KEY: &str = "device-id";
/// The address of the server that keeps [`SHARED_DEVICE_ID_KEY`]'s id: the one signed in to last
/// when this was first settled, or a new install's first. Written once.
const DEVICE_ID_OWNER_KEY: &str = "device-id-server";

pub(crate) use semaphore_core::links::server_address;

/// Device ids by [`server_address`].
type DeviceIds = Arc<Mutex<HashMap<String, DeviceId>>>;

/// What the desktop app puts in `User-Agent`: this crate's version, which the app's release
/// version follows.
pub const DESKTOP_USER_AGENT: &str = concat!("Semaphore-Native/", env!("CARGO_PKG_VERSION"));

/// What `X-Device-Name` says for the desktop app: how this install shows in its owner's sessions
/// list. ASCII, so it needs no percent-encoding, and well under the contract's 64 characters.
pub const DESKTOP_DEVICE_NAME: &str = if cfg!(windows) {
    "Semaphore Desktop on Windows"
} else if cfg!(target_os = "macos") {
    "Semaphore Desktop on macOS"
} else {
    "Semaphore Desktop on Linux"
};

/// A token that cannot be printed.
#[derive(Clone, PartialEq)]
struct Token(String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

#[derive(Default)]
struct Session {
    server_url: Option<String>,
    /// For calls that carry no access token: login and refresh.
    anon: Option<Arc<Client>>,
    /// Carries the access token, when there is one.
    authed: Option<Arc<Client>>,
    access: Option<Token>,
    refresh: Option<Token>,
    /// Moves on at a sign-out, a server change and a new login. What started under an older one
    /// has lost its session, and drops its result.
    generation: u64,
    /// Numbers each login and browser redeem as it starts, so one that lands after an abandon (or
    /// after another login) is dropped and logged out on the server.
    sign_in: u64,
    /// The number of the login whose session this is, once it has landed.
    established_by: Option<u64>,
    /// Counts finished refreshes, so a caller that started before one can tell it ran.
    epoch: u64,
    last_refresh: Option<Result<Token, BackendError>>,
    /// Set by [`HttpBackend::retire`]: no sign-in is sent, kept or stored from then on.
    retired: bool,
}

/// A client and what the session looked like when it was taken.
type Snapshot = (Arc<Client>, Seen);

/// Where a caller stood when it started.
#[derive(Clone, Copy)]
struct Seen {
    generation: u64,
    epoch: u64,
}

impl Session {
    fn seen(&self) -> Seen {
        Seen {
            generation: self.generation,
            epoch: self.epoch,
        }
    }

    /// Everything from here on belongs to a new session.
    fn next_generation(&mut self) {
        self.generation += 1;
        self.last_refresh = None;
        self.established_by = None;
    }
}

enum StoreOp {
    /// Everything kept for one server; answers whether all of it is gone.
    Forget {
        address: String,
        key: String,
        answer: oneshot::Sender<bool>,
    },
    Save {
        key: String,
        value: String,
    },
    Delete {
        key: String,
    },
    /// Reads this server's device id, unless it is known by now.
    DeviceId {
        address: String,
    },
    /// Reads the session's token again, and its server's device id; the answer is `Err` when the
    /// token can't be read.
    Load {
        address: String,
        key: String,
        answer: oneshot::Sender<Result<Option<Token>, ()>>,
    },
    /// What a backend that resumes a session reads before it is handed out: the device id and the
    /// token, `None` when there is none or it can't be read.
    Restore {
        address: String,
        key: String,
        answer: mpsc::Sender<Option<Token>>,
    },
    /// Writes nothing: answers once everything queued before it has been written.
    /// Saves that wait for their next try get it now; `false` when any is still not stored.
    Flush(mpsc::Sender<bool>),
    /// One read, write or delete for the encryption keys, answered with how it went. A failed
    /// write is **not** kept and tried again: its caller's writes are in an order, and one that
    /// landed later would break it.
    Once {
        key: String,
        change: SecretChange,
        /// Dropped once the store has been asked: the account's lock.
        keep: Keep,
        answer: oneshot::Sender<Result<Option<String>, CoreError>>,
    },
}

pub(crate) enum SecretChange {
    Read,
    Write(String),
    Delete,
}

/// Held until a queued job is done.
pub(crate) type Keep = Option<Arc<dyn std::any::Any + Send + Sync>>;

struct StoreJob {
    op: StoreOp,
    done: oneshot::Sender<()>,
    /// The asking backend's: told how the read or write of its token went.
    storage: Arc<StorageState>,
}

/// Resolves when a queued store write has finished.
type Stored = Option<oneshot::Receiver<()>>;

/// What the store thread last saw of one backend's token, readable without waiting on it: a
/// [`SessionStorage`] as a byte.
#[derive(Default)]
struct StorageState(AtomicU8);

impl StorageState {
    fn set(&self, storage: SessionStorage) {
        self.0.store(storage as u8, Ordering::SeqCst);
    }

    fn get(&self) -> SessionStorage {
        match self.0.load(Ordering::SeqCst) {
            x if x == SessionStorage::Stored as u8 => SessionStorage::Stored,
            x if x == SessionStorage::Unavailable as u8 => SessionStorage::Unavailable,
            _ => SessionStorage::Unknown,
        }
    }

    /// A read or write of the session's token: it worked, or it didn't. A missing entry is a
    /// success.
    fn saw<T>(&self, result: &Result<T, CoreError>) {
        self.set(if result.is_ok() {
            SessionStorage::Stored
        } else {
            SessionStorage::Unavailable
        });
    }
}

/// What a store failure was, for the log: never its text, which a keyring may fill with names.
fn error_kind(error: &CoreError) -> &'static str {
    match error {
        CoreError::Unavailable { .. } => "unavailable",
        CoreError::Failed { .. } => "failed",
        CoreError::Server { .. } => "server",
        CoreError::Cancelled { .. } => "cancelled",
        CoreError::Refused { .. } => "refused",
        CoreError::RoleChanged { .. } => "role changed",
    }
}

/// A save that failed, waiting for its next try.
struct Unsaved {
    value: String,
    tries: u32,
    /// The backend whose token it is; `None` for a device id, which no backend reports on.
    storage: Option<Arc<StorageState>>,
    /// `None`: with the next save that works. A desktop keyring that is locked may ask its user on
    /// every try, so nothing but a new save asks it.
    due: Option<Instant>,
}

/// The id this install sends one server.
struct DeviceId {
    id: uuid::Uuid,
    /// False while the stored one can't be read: `id` is a random one then, and not saved.
    known: bool,
}

impl DeviceId {
    fn temporary() -> Self {
        Self {
            id: uuid::Uuid::new_v4(),
            known: false,
        }
    }
}

/// What [`StoreThread::stored_device_id`] found for a server.
struct StoredId {
    id: Option<uuid::Uuid>,
    /// It has yet to be saved under the server's own key.
    save: bool,
    /// This install has no device id at all yet.
    first: bool,
}

/// The one thread that touches the store, and what it remembers between jobs.
struct StoreThread {
    secrets: Arc<dyn SecretStore>,
    device_ids: DeviceIds,
    /// The server signed in to at the last run, as the app gave it.
    last_server: Option<String>,
    /// [`DEVICE_ID_OWNER_KEY`], once the store has answered.
    device_id_owner: Option<Option<String>>,
    /// The saves that failed, by key.
    unsaved: HashMap<String, Unsaved>,
    /// [`Timeouts::store_retry`].
    retry: Duration,
}

impl StoreThread {
    /// Does the jobs until the last backend and [`Secrets`] are gone.
    fn run(mut self, jobs: mpsc::Receiver<StoreJob>) {
        loop {
            let job = match self
                .unsaved
                .values()
                .filter_map(|unsaved| unsaved.due)
                .min()
            {
                None => jobs
                    .recv()
                    .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
                Some(due) => jobs.recv_timeout(due.saturating_duration_since(Instant::now())),
            };
            match job {
                Ok(StoreJob { op, done, storage }) => {
                    self.run_op(op, storage);
                    let _ = done.send(());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let now = Instant::now();
                    self.save_again(|unsaved| unsaved.due.is_some_and(|due| due <= now));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    // The last chance before the process goes.
                    self.save_again(|unsaved| unsaved.due.is_some());
                    return;
                }
            }
        }
    }

    fn run_op(&mut self, op: StoreOp, storage: Arc<StorageState>) {
        match op {
            StoreOp::Flush(flushed) => {
                self.save_again(|unsaved| unsaved.due.is_some());
                let _ = flushed.send(self.unsaved.is_empty());
            }
            StoreOp::DeviceId { address } => self.load_device_id(address),
            StoreOp::Once {
                key,
                change,
                keep,
                answer,
            } => {
                let done = match change {
                    SecretChange::Read => self.secrets.load(key),
                    SecretChange::Write(value) => self.secrets.save(key, value).map(|()| None),
                    SecretChange::Delete => self.secrets.delete(key).map(|()| None),
                };
                if let Err(error) = &done {
                    log::warn!("a secret store call failed ({})", error_kind(error));
                }
                drop(keep);
                let _ = answer.send(done);
            }
            StoreOp::Forget {
                address,
                key,
                answer,
            } => {
                let _ = answer.send(self.forget(&address, &key));
            }
            StoreOp::Restore {
                address,
                key,
                answer,
            } => {
                self.load_device_id(address);
                let _ = answer.send(self.load(&key, &storage).ok().flatten());
            }
            StoreOp::Load {
                address,
                key,
                answer,
            } => {
                self.load_device_id(address);
                let _ = answer.send(self.load(&key, &storage));
            }
            // A sign-in's: stored with the token queued behind it, so a locked store is asked once.
            StoreOp::Save { key, value } if key.starts_with(DEVICE_ID_PREFIX) => {
                let unsaved = Unsaved {
                    value,
                    tries: 0,
                    storage: None,
                    due: None,
                };
                self.unsaved.insert(key, unsaved);
            }
            StoreOp::Save { key, value } => {
                self.unsaved.remove(&key);
                self.save(key, value, 0, Some(storage));
            }
            StoreOp::Delete { key } => {
                // Also what was still to be saved: a sign-out has the last word.
                self.unsaved.remove(&key);
                if let Err(error) = self.secrets.delete(key) {
                    log::warn!(
                        "the stored refresh token was not deleted ({})",
                        error_kind(&error)
                    );
                }
            }
        }
    }

    /// A removed server: its refresh token, its device id and, where it is the one that has it,
    /// the id older versions share. `false` if something couldn't be deleted, for the caller
    /// to ask again.
    fn forget(&mut self, address: &str, key: &str) -> bool {
        let mut gone = true;
        let mut shared = false;
        let mut keys = vec![key.to_owned(), format!("{DEVICE_ID_PREFIX}{address}")];
        match self.device_id_owner() {
            Ok(Some(owner)) if owner == address => {
                keys.push(SHARED_DEVICE_ID_KEY.into());
                keys.push(DEVICE_ID_OWNER_KEY.into());
                shared = true;
            }
            Ok(_) => {}
            Err(error) => {
                gone = false;
                log::warn!(
                    "cannot tell whose the shared device id is ({})",
                    error_kind(&error)
                );
            }
        }
        lock(&self.device_ids).remove(address);
        for key in keys {
            self.unsaved.remove(&key);
            if let Err(error) = self.secrets.delete(key) {
                gone = false;
                log::warn!("a secret was not deleted ({})", error_kind(&error));
            }
        }
        // Only once it is all gone: until then the next try must still see whose it was.
        if shared && gone {
            self.device_id_owner = Some(None);
            self.last_server = None;
        }
        gone
    }

    /// The token under `key`: one still to be saved comes first.
    fn load(&self, key: &str, storage: &StorageState) -> Result<Option<Token>, ()> {
        if let Some(unsaved) = self.unsaved.get(key) {
            return Ok(Some(Token(unsaved.value.clone())));
        }
        let loaded = self.secrets.load(key.to_owned());
        storage.saw(&loaded);
        loaded
            .map(|token| token.filter(|token| !token.is_empty()).map(Token))
            .map_err(|error| {
                log::warn!("cannot read the stored session ({})", error_kind(&error));
            })
    }

    /// Saves, or keeps the value for another try. `tries` have failed already.
    fn save(&mut self, key: String, value: String, tries: u32, storage: Option<Arc<StorageState>>) {
        let saved = self.secrets.save(key.clone(), value.clone());
        if let Some(storage) = &storage {
            storage.saw(&saved);
        }
        match saved {
            Ok(()) => {
                if tries > 0 {
                    log::info!("a secret is stored after {tries} failed tries");
                }
                self.save_again(|unsaved| unsaved.due.is_none());
            }
            Err(error) => {
                if tries == 0 {
                    log::warn!(
                        "a secret was not stored ({}); it is tried again",
                        error_kind(&error)
                    );
                }
                let wait = self.retry.saturating_mul(1 << tries.min(5));
                let locked = matches!(error, CoreError::Unavailable { .. });
                let unsaved = Unsaved {
                    value,
                    tries: tries.saturating_add(1),
                    storage,
                    due: (!locked).then(|| Instant::now() + wait),
                };
                self.unsaved.insert(key, unsaved);
            }
        }
    }

    /// Tries the failed saves that `which` picks once more.
    fn save_again(&mut self, which: impl Fn(&Unsaved) -> bool) {
        let again: Vec<_> = self
            .unsaved
            .extract_if(|_, unsaved| which(unsaved))
            .collect();
        for (key, unsaved) in again {
            self.save(key, unsaved.value, unsaved.tries, unsaved.storage);
        }
    }

    /// The id for the server at `address`, from the store, unless it is known already. A server
    /// with none stored gets a new one, apart from the one [`DEVICE_ID_OWNER_KEY`] names.
    fn load_device_id(&mut self, address: String) {
        if lock(&self.device_ids)
            .get(&address)
            .is_some_and(|device_id| device_id.known)
        {
            return;
        }
        let StoredId {
            id: stored,
            save,
            first,
        } = match self.stored_device_id(&address) {
            Ok(read) => read,
            Err(error) => {
                log::warn!(
                    "cannot read the device id ({}), using a temporary one",
                    error_kind(&error)
                );
                return;
            }
        };
        let mut device_ids = lock(&self.device_ids);
        let device_id = device_ids
            .entry(address.clone())
            .or_insert_with(DeviceId::temporary);
        // A sign-in settled it meanwhile.
        if device_id.known {
            return;
        }
        device_id.known = true;
        device_id.id = stored.unwrap_or(device_id.id);
        let id = device_id.id.to_string();
        drop(device_ids);
        if save {
            self.save(format!("{DEVICE_ID_PREFIX}{address}"), id.clone(), 0, None);
        }
        // Also under the shared key, so that an older version run here sends this server the id
        // it knows.
        if first {
            self.device_id_owner = Some(Some(address.clone()));
            self.save(DEVICE_ID_OWNER_KEY.into(), address, 0, None);
            self.save(SHARED_DEVICE_ID_KEY.into(), id, 0, None);
        }
    }

    /// What the store holds for `address`. A value the contract's `format: uuid` would refuse
    /// counts as none.
    fn stored_device_id(&mut self, address: &str) -> Result<StoredId, CoreError> {
        let parse = |id: Option<String>| id.and_then(|id| id.parse().ok());
        let own = parse(self.secrets.load(format!("{DEVICE_ID_PREFIX}{address}"))?);
        // Settled at the first chance, whether or not this address needs it.
        let owner = self.device_id_owner();
        let mut read = StoredId {
            id: own,
            save: false,
            first: false,
        };
        if own.is_some() {
            return Ok(read);
        }
        read.save = true;
        match owner? {
            Some(owner) if owner == address => {
                read.id = parse(self.secrets.load(SHARED_DEVICE_ID_KEY.into())?);
            }
            Some(_) => {}
            // No id of any kind yet: a new install.
            None => read.first = self.secrets.load(SHARED_DEVICE_ID_KEY.into())?.is_none(),
        }
        Ok(read)
    }

    /// The server that keeps the shared id. Settled once: the one signed in to at the last run,
    /// if there is a shared id and nothing names its server yet.
    fn device_id_owner(&mut self) -> Result<Option<String>, CoreError> {
        if let Some(owner) = &self.device_id_owner {
            return Ok(owner.clone());
        }
        let mut owner = self.secrets.load(DEVICE_ID_OWNER_KEY.into())?;
        if owner.is_none()
            && let Some(last) = self.last_server.clone()
            && self.secrets.load(SHARED_DEVICE_ID_KEY.into())?.is_some()
        {
            self.save(DEVICE_ID_OWNER_KEY.into(), last.clone(), 0, None);
            owner = Some(last);
        }
        self.device_id_owner = Some(owner.clone());
        Ok(owner)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The one thread that reads and writes the secret store, and what it knows. An app with several
/// servers has one for all of their backends, so the store is asked one thing at a time and only
/// one server is ever given the install's old shared device id.
#[derive(Clone)]
pub(crate) struct Secrets {
    jobs: mpsc::Sender<StoreJob>,
    device_ids: DeviceIds,
}

impl Secrets {
    /// Whether no failed save is waiting to be tried again.
    #[cfg(test)]
    pub(crate) fn flushed(&self) -> bool {
        let (flushed, answered) = mpsc::channel();
        let job = StoreJob {
            op: StoreOp::Flush(flushed),
            done: oneshot::channel().0,
            storage: Arc::default(),
        };
        self.jobs.send(job).is_ok() && answered.recv().unwrap_or(false)
    }

    /// Queues one call behind the writes already queued and waits for its answer, however long
    /// an unlock prompt takes. The call is made even if the caller stops waiting.
    pub(crate) async fn once(
        &self,
        key: String,
        change: SecretChange,
        keep: Keep,
    ) -> Result<Option<String>, CoreError> {
        let stopped = || CoreError::Failed {
            message: "the secret store's thread has stopped".into(),
        };
        let (answer, answered) = oneshot::channel();
        let (done, _) = oneshot::channel();
        let job = StoreJob {
            op: StoreOp::Once {
                key,
                change,
                keep,
                answer,
            },
            done,
            storage: Arc::default(),
        };
        self.jobs.send(job).map_err(|_| stopped())?;
        answered.await.map_err(|_| stopped())?
    }

    /// Deletes what the store holds for the server at `url`, after the writes already queued, and
    /// waits for it for at most `limit`. `false` if it didn't finish in time, or something is
    /// still there.
    pub(crate) fn forget(&self, url: &str, limit: Duration) -> bool {
        let (done, _) = oneshot::channel();
        let (answer, mut finished) = oneshot::channel();
        let job = StoreJob {
            op: StoreOp::Forget {
                address: server_address(url),
                key: secret_key(url),
                answer,
            },
            done,
            storage: Arc::default(),
        };
        if self.jobs.send(job).is_err() {
            return false;
        }
        let deadline = Instant::now() + limit;
        loop {
            match finished.try_recv() {
                Ok(gone) => return gone,
                Err(oneshot::error::TryRecvError::Empty) if Instant::now() < deadline => {
                    std::thread::park_timeout(Duration::from_millis(5));
                }
                Err(_) => return false,
            }
        }
    }

    /// `last_server` is the server signed in to at the last run: the one that keeps the shared
    /// device id of an install that had only that. `retry` is [`Timeouts::store_retry`].
    pub(crate) fn start(
        secrets: Arc<dyn SecretStore>,
        last_server: Option<&str>,
        retry: Duration,
    ) -> Self {
        let (sender, jobs) = mpsc::channel();
        let device_ids = DeviceIds::default();
        let thread = StoreThread {
            secrets,
            device_ids: device_ids.clone(),
            last_server: last_server.map(server_address),
            device_id_owner: None,
            unsaved: HashMap::new(),
            retry,
        };
        // A thread rather than the runtime's blocking pool: a store stuck at a prompt must not
        // hold up the runtime shutting down, and this runs before a runtime need exist.
        std::thread::Builder::new()
            .name("semaphore-secrets".into())
            .spawn(move || thread.run(jobs))
            .expect("the OS starts a thread for the secret store");
        Self {
            jobs: sender,
            device_ids,
        }
    }
}

struct Inner {
    store: mpsc::Sender<StoreJob>,
    device_ids: DeviceIds,
    /// The only server this backend talks to, by [`server_address`]; `None` for the one backend of
    /// an app whose connect step and "Change server" move it (see [`crate::stack::ServerAt`]).
    pin: Option<String>,
    /// The host's answer to "who is this", sent on every request and every sign-in.
    client: ClientInfo,
    timeouts: Timeouts,
    /// Set by the store thread, read by [`SessionBackend::session_storage`].
    storage: Arc<StorageState>,
    state: Mutex<Session>,
    /// The session stored at the last run: its server and refresh token, until `set_server_url`
    /// takes it up for that server.
    stored: Mutex<Option<(String, Token)>>,
    /// Held across a refresh or a sign-out: callers queue here and share a refresh's result. It
    /// is owned, so the task doing the work holds it, and a caller that stops waiting can't open
    /// it while a token is still being rotated.
    refresh_gate: Arc<tokio::sync::Mutex<()>>,
}

/// From [`HttpBackend::pause_refreshes`]: no refresh starts while this lives.
pub struct RefreshesPaused(
    // Held for its drop, which lets refreshes run again.
    #[allow(dead_code)] tokio::sync::OwnedMutexGuard<()>,
);

/// Cheap to clone: clones share one session.
#[derive(Clone)]
pub struct HttpBackend {
    inner: Arc<Inner>,
}

impl fmt::Debug for HttpBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.inner.lock();
        f.debug_struct("HttpBackend")
            .field("server_url", &state.server_url)
            .field("signed_in", &state.access.is_some())
            .finish_non_exhaustive()
    }
}

fn failure(message: &str) -> BackendError {
    BackendError {
        status: 0,
        code: ErrorCode::Unknown("UNKNOWN".into()),
        message: message.into(),
        retryable: false,
        retry_after_ms: None,
    }
}

/// The session this call belonged to ended while it ran.
fn session_changed() -> BackendError {
    failure("the session changed while this call was running")
}

/// Took longer than anyone should wait, which says nothing about the session.
fn timed_out(message: &str) -> BackendError {
    BackendError {
        retryable: true,
        ..failure(message)
    }
}

async fn convert(error: Error<()>) -> BackendError {
    // A body that isn't the server's own error (a proxy's HTML page) is nothing to show.
    let error = from_progenitor_without_page(error).await;
    BackendError {
        status: error.status,
        code: error.code,
        message: error.message,
        retryable: error.retryable,
        retry_after_ms: error.retry_after_ms,
    }
}

/// A 401 on an authenticated call: the access token ran out or was revoked. The backend gives
/// the same code for both, and a refresh tells them apart.
fn is_unauthenticated(error: &BackendError) -> bool {
    error.status == 401 && error.code.as_str() == "UNAUTHENTICATED"
}

/// The refresh endpoint refusing the session, as opposed to being unreachable.
fn is_rejection(error: &BackendError) -> bool {
    matches!(error.status, 401 | 403)
}

fn secret_key(url: &str) -> String {
    format!("refresh-token:{}", url.trim_end_matches('/'))
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Session> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The id to send the server at `url`. While it isn't known the store is asked once more, for
    /// as long as is reasonable to keep a caller waiting.
    async fn device_id(&self, url: &str) -> uuid::Uuid {
        let address = server_address(url);
        let known = lock(&self.device_ids)
            .get(&address)
            .is_some_and(|device_id| device_id.known);
        // Asked under the lock: a retired backend's server is being forgotten, and nothing new
        // may be written for it after that.
        let read = (!known)
            .then(|| {
                let state = self.lock();
                (!state.retired)
                    .then(|| {
                        self.store(StoreOp::DeviceId {
                            address: address.clone(),
                        })
                    })
                    .flatten()
            })
            .flatten();
        if let Some(read) = read {
            let _ = timeout(self.timeouts.store_wait, read).await;
        }
        lock(&self.device_ids)
            .entry(address)
            .or_insert_with(DeviceId::temporary)
            .id
    }

    /// A sign-in at `url` went out with the id `used`: it is that server's from here on. Called
    /// before the sign-in's token is queued.
    fn keep_device_id(&self, url: &str, used: uuid::Uuid) {
        let address = server_address(url);
        let key = format!("{DEVICE_ID_PREFIX}{address}");
        let mut device_ids = lock(&self.device_ids);
        if device_ids
            .get(&address)
            .is_some_and(|device_id| device_id.known && device_id.id == used)
        {
            return;
        }
        device_ids.insert(
            address,
            DeviceId {
                id: used,
                known: true,
            },
        );
        self.store(StoreOp::Save {
            key,
            value: used.to_string(),
        });
    }

    /// [`ClientInfo::kind`] as the header type of whichever operation sends it.
    fn client_type<T: std::str::FromStr>(&self) -> Option<T> {
        self.client.kind().as_str().parse().ok()
    }

    /// [`ClientInfo::device_name`] as the header type of whichever operation sends it. A mobile
    /// name is already encoded to fit the type, and the desktop one is a short constant, so the
    /// parse only fails if one of those invariants is broken (the unit tests pin them).
    fn device_name<T: std::str::FromStr>(&self) -> Option<T> {
        self.client.device_name().parse().ok()
    }

    fn base_headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        match HeaderValue::from_str(self.client.user_agent()) {
            Ok(user_agent) => {
                headers.insert(USER_AGENT, user_agent);
            }
            // `ClientInfo` only holds visible ASCII, so this cannot happen; say so if it does
            // rather than let a native sign-in be refused unnoticed.
            Err(error) => log::error!(
                "the client's user agent is not a valid header value, so requests carry none: {error}"
            ),
        }
        headers
    }

    fn build(&self, url: &str, access: Option<&Token>) -> Option<Arc<Client>> {
        self.build_with(url, access, self.timeouts)
    }

    fn build_with(
        &self,
        url: &str,
        access: Option<&Token>,
        timeouts: Timeouts,
    ) -> Option<Arc<Client>> {
        self.build_client(url, access, |headers| {
            http_client_with_timeouts(headers, timeouts)
        })
    }

    fn build_client(
        &self,
        url: &str,
        access: Option<&Token>,
        http: impl FnOnce(HeaderMap) -> Result<reqwest::Client, CoreError>,
    ) -> Option<Arc<Client>> {
        let mut headers = self.base_headers();
        if let Some(Token(access)) = access {
            let mut value = HeaderValue::from_str(&format!("Bearer {access}")).ok()?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        match http(headers) {
            Ok(http) => Some(Arc::new(Client::new_with_client(url, http))),
            Err(error) => {
                log::error!("cannot build the HTTP client: {error}");
                None
            }
        }
    }

    /// [`build`](Self::build) for an upload: no read deadline, `upload::watched` keeps time.
    fn build_uploader(&self, url: &str, access: Option<&Token>) -> Option<Arc<Client>> {
        self.build_client(url, access, |headers| {
            crate::build_http_client(headers, self.timeouts.connect, None)
        })
    }

    /// Queues a write. Never blocks, so it is safe under the session lock, and it should be called
    /// there: that is what keeps writes in the order the session changed.
    fn store(&self, op: StoreOp) -> Stored {
        let (done, finished) = oneshot::channel();
        let storage = self.storage.clone();
        match self.store.send(StoreJob { op, done, storage }) {
            Ok(()) => Some(finished),
            Err(_) => {
                log::warn!("the secret store's thread has stopped, so this write is lost");
                None
            }
        }
    }

    /// Waits for a queued write, for as long as is reasonable to keep a caller waiting.
    async fn stored(&self, stored: Stored) {
        let Some(finished) = stored else { return };
        if timeout(self.timeouts.store_wait, finished).await.is_err() {
            log::warn!("the secret store is locked or slow; its write stays queued");
        }
    }

    /// Forgets the tokens, here and in the secret store.
    fn forget_tokens(&self, state: &mut Session) -> Stored {
        state.access = None;
        state.refresh = None;
        state.authed = state.anon.clone();
        state.established_by = None;
        let key = secret_key(state.server_url.as_deref()?);
        self.store(StoreOp::Delete { key })
    }

    /// Logs out a login that was dropped (landed late, or landed and then abandoned), on a client
    /// of its own for the server it went to and with its own tokens. Best effort, never touching
    /// the current session; a failure is logged by kind, never with a token.
    fn log_out_dropped(&self, url: Option<String>, access: Token, refresh: Option<Token>) {
        let Some(url) = url else {
            return;
        };
        let Some(client) = self.build(&url, Some(&access)) else {
            log::warn!("logging out a dropped sign-in: cannot build the HTTP client");
            return;
        };
        let refresh = refresh.map(|token| token.0);
        let limit = self.timeouts.refresh_total;
        let work = async move {
            match timeout(limit, send_logout(&client, refresh)).await {
                Ok(Ok(_)) => {}
                Ok(Err(error)) if is_rejection(&error) => log::warn!(
                    "logging out a dropped sign-in was refused: status={}",
                    error.status
                ),
                Ok(Err(error)) => log::warn!(
                    "logging out a dropped sign-in failed: status={} retryable={}",
                    error.status,
                    error.retryable
                ),
                Err(_) => log::warn!("logging out a dropped sign-in timed out"),
            }
        };
        spawn_detached(work);
    }

    /// One refresh, on behalf of `generation`. The caller holds the gate, and is a task of its
    /// own, so a caller that stops waiting cannot lose a rotated token between the server's answer
    /// and our keeping it.
    async fn perform_refresh(
        &self,
        generation: u64,
        explicit: Option<String>,
    ) -> (Result<Token, BackendError>, Stored) {
        let (anon, held, url) = {
            let state = self.lock();
            if state.generation != generation {
                return (Err(session_changed()), None);
            }
            (
                state.anon.clone(),
                state.refresh.clone(),
                state.server_url.clone(),
            )
        };
        let device_id = self.device_id(url.as_deref().unwrap_or_default()).await;
        let exchange = async {
            match (anon, explicit.map(Token).or(held)) {
                (Some(anon), Some(Token(refresh))) => {
                    let body = wire::RefreshRequestDto {
                        refresh_token: Some(refresh),
                    };
                    match anon
                        .auth_controller_refresh(
                            self.client_type(),
                            Some(&device_id),
                            self.device_name().as_ref(),
                            &body,
                        )
                        .await
                    {
                        Ok(response) => Ok(response.into_inner()),
                        Err(error) => Err(convert(error).await),
                    }
                }
                (None, _) => Err(failure("no server URL is set")),
                (_, None) => Err(failure("not signed in")),
            }
        };
        log::debug!("token refresh attempt");
        let result = match timeout(self.timeouts.refresh_total, exchange).await {
            Ok(result) => result,
            Err(_) => Err(timed_out("the token refresh took too long")),
        };
        match &result {
            Ok(_) => log::debug!("token refresh ok"),
            Err(error) if is_rejection(error) => {
                log::info!(
                    "token refresh failed: session rejected status={}",
                    error.status
                );
            }
            Err(error) => {
                log::info!(
                    "token refresh failed: status={} retryable={}",
                    error.status,
                    error.retryable
                );
            }
        }
        let authed = match (&result, &url) {
            (Ok(response), Some(url)) => {
                self.build(url, Some(&Token(response.access_token.clone())))
            }
            _ => None,
        };

        let mut state = self.lock();
        if state.generation != generation {
            log::info!("dropping a refresh from a session that has ended");
            return (Err(session_changed()), None);
        }
        state.epoch += 1;
        let (outcome, stored) = match result {
            Ok(response) => {
                let access = Token(response.access_token);
                state.authed = authed;
                state.access = Some(access.clone());
                let stored = match response.refresh_token.map(Token) {
                    Some(refresh) => {
                        let stored = url.as_deref().and_then(|url| {
                            self.store(StoreOp::Save {
                                key: secret_key(url),
                                value: refresh.0.clone(),
                            })
                        });
                        state.refresh = Some(refresh);
                        stored
                    }
                    None => None,
                };
                (Ok(access), stored)
            }
            // The session died by itself, so this is no new generation: a login in flight still
            // counts, and callers queued behind this refresh share the refusal below.
            Err(error) => {
                let stored = if is_rejection(&error) {
                    self.forget_tokens(&mut state)
                } else {
                    None
                };
                (Err(error), stored)
            }
        };
        state.last_refresh = Some(outcome.clone());
        (outcome, stored)
    }

    /// Asks the server to end the session. `POST /auth/logout` is not `@Public()`, so the global
    /// `JwtAuthGuard` refuses a stale access token before the handler can revoke anything, which
    /// is why a refused attempt refreshes and goes again, with the rotated token.
    async fn revoke(
        &self,
        generation: u64,
        explicit: Option<String>,
    ) -> BackendResult<wire::LogoutResponseDto> {
        let (client, held) = {
            let state = self.lock();
            (state.authed.clone(), state.refresh.clone())
        };
        let client = client.ok_or_else(|| failure("no server URL is set"))?;
        let can_refresh = held.is_some();
        let presented = explicit.or(held.map(|token| token.0));
        match send_logout(&client, presented).await {
            Err(error) if is_unauthenticated(&error) && can_refresh => {}
            other => return other,
        }
        // Its save, if any, is queued ahead of the delete that follows.
        let (refreshed, _) = self.perform_refresh(generation, None).await;
        refreshed?;
        let (client, held) = {
            let state = self.lock();
            if state.generation != generation {
                return Err(session_changed());
            }
            (state.authed.clone(), state.refresh.clone())
        };
        let client = client.ok_or_else(|| failure("no server URL is set"))?;
        send_logout(&client, held.map(|token| token.0)).await
    }

    /// Runs on its own task, so a caller that stops waiting can't leave the session half ended.
    async fn logout(
        self: Arc<Self>,
        explicit: Option<String>,
    ) -> BackendResult<wire::LogoutResponseDto> {
        // A refresh in flight finishes first: the token it brings is the one to revoke. Holding
        // the gate from here on means no other refresh starts.
        let gate = self.refresh_gate.clone().lock_owned().await;
        let (generation, url) = {
            let state = self.lock();
            (state.generation, state.server_url.clone())
        };
        // One go, whatever it answers: the user asked to leave.
        let revoked = timeout(
            self.timeouts.refresh_total,
            self.revoke(generation, explicit),
        );
        let result = match revoked.await {
            Ok(result) => result,
            Err(_) => Err(timed_out("the server took too long to sign out")),
        };
        let stored = {
            let mut state = self.lock();
            if state.generation == generation {
                state.next_generation();
                self.forget_tokens(&mut state)
            } else if state.server_url != url {
                // The user moved on to another server meanwhile. That session isn't this one to
                // end, but what's stored for the server being left still goes.
                url.as_deref().and_then(|url| {
                    self.store(StoreOp::Delete {
                        key: secret_key(url),
                    })
                })
            } else {
                // A new login on this server meanwhile: the store and the session are its own.
                None
            }
        };
        drop(gate);
        self.stored(stored).await;
        result
    }
}

async fn send_logout(
    client: &Client,
    refresh_token: Option<String>,
) -> BackendResult<wire::LogoutResponseDto> {
    let body = wire::LogoutRequestDto { refresh_token };
    match client.auth_controller_logout(&body).await {
        Ok(value) => Ok(value.into_inner()),
        Err(error) => Err(convert(error).await),
    }
}

/// Runs a best-effort task on the current runtime, or on a small runtime of its own when called
/// from a thread without one (a UI thread cancelling a sign-in).
fn spawn_detached(work: impl Future<Output = ()> + Send + 'static) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(work);
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("semaphore-logout".into())
        .spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                runtime.block_on(work);
            }
        });
    if let Err(error) = spawned {
        log::warn!("logging out a dropped sign-in: cannot start a thread: {error}");
    }
}

impl HttpBackend {
    /// Ends this backend for good, for a server that is given up or removed. A session it holds is
    /// logged out on the server (best effort) and forgotten here, and nothing that is still
    /// running can send, keep or store another. Never blocks.
    pub fn retire(&self) {
        let (held, stored) = {
            let mut state = self.inner.lock();
            state.retired = true;
            let held = (
                state.server_url.clone(),
                state.access.clone(),
                state.refresh.clone(),
            );
            state.next_generation();
            let stored = (held.1.is_some() || held.2.is_some())
                .then(|| self.inner.forget_tokens(&mut state));
            (held, stored)
        };
        if let (url, Some(access), refresh) = held {
            self.inner.log_out_dropped(url, access, refresh);
        }
        drop(stored);
    }

    /// `secrets` keeps the refresh token and the device id between runs, both per server URL. `client` is who this install says it is: the desktop app passes
    /// [`ClientInfo::desktop`], unchanged from what it always sent; a mobile app passes
    /// [`ClientInfo::mobile`]. A store that fails costs the session its persistence, not its
    /// function.
    ///
    /// **Blocks until the store thread has started**, and with a server to restore until it has
    /// been read, which on a locked keyring means until its unlock prompt is answered. Don't call this on the UI thread: build the backend during
    /// startup, before the window opens, or on a thread of its own. After this returns, nothing
    /// here waits on the store except for a bounded time ([`Timeouts::store_wait`]).
    pub fn new(secrets: Arc<dyn SecretStore>, client: ClientInfo) -> Self {
        Self::with_timeouts(secrets, Timeouts::default(), client)
    }

    /// [`new`](Self::new), and also reads the refresh token stored for `server`, in the same wait,
    /// so a later `set_server_url(server)` resumes that session: `Backend::has_stored_session`
    /// says so, and the first refresh uses it. The server is the app's to remember; it isn't a
    /// secret.
    pub fn restoring(
        secrets: Arc<dyn SecretStore>,
        server: Option<String>,
        client: ClientInfo,
    ) -> Self {
        Self::build(secrets, Timeouts::default(), server, client)
    }

    /// [`new`](Self::new) with other limits. It blocks the same way.
    pub fn with_timeouts(
        secrets: Arc<dyn SecretStore>,
        timeouts: Timeouts,
        client: ClientInfo,
    ) -> Self {
        Self::build(secrets, timeouts, None, client)
    }

    fn build(
        secrets: Arc<dyn SecretStore>,
        timeouts: Timeouts,
        server: Option<String>,
        client: ClientInfo,
    ) -> Self {
        let secrets = Secrets::start(secrets, server.as_deref(), timeouts.store_retry);
        Self::on(&secrets, timeouts, client, server, None)
    }

    /// A backend over a store thread that others may share. `restore` is the server whose stored
    /// session to read (which blocks, as [`new`](Self::new) says), `pin` the only server this
    /// backend will ever talk to.
    pub(crate) fn on(
        secrets: &Secrets,
        timeouts: Timeouts,
        client: ClientInfo,
        restore: Option<String>,
        pin: Option<&str>,
    ) -> Self {
        let restore = restore.map(|url| url.trim_end_matches('/').to_owned());
        let storage = Arc::new(StorageState::default());
        let stored = restore.as_deref().and_then(|url| {
            let (answer, read) = mpsc::channel();
            let (done, _) = oneshot::channel();
            let op = StoreOp::Restore {
                address: server_address(url),
                key: secret_key(url),
                answer,
            };
            let storage = storage.clone();
            secrets.jobs.send(StoreJob { op, done, storage }).ok()?;
            read.recv().ok().flatten()
        });
        Self {
            inner: Arc::new(Inner {
                store: secrets.jobs.clone(),
                device_ids: secrets.device_ids.clone(),
                pin: pin.map(server_address),
                client,
                timeouts,
                storage,
                state: Mutex::new(Session::default()),
                stored: Mutex::new(restore.zip(stored)),
                refresh_gate: Arc::new(tokio::sync::Mutex::new(())),
            }),
        }
    }

    /// Waits until every write queued so far has reached the secret store, or `limit` passes, and
    /// says which. For shutdown: a refresh token rotated just before exit and not yet written would
    /// be lost, and the next start would present the old one, which the server's reuse detection
    /// treats as theft. Blocks, so not on a Tokio worker.
    /// Also `false` when a write failed and its next try, made now, failed too.
    pub fn flush(&self, limit: std::time::Duration) -> bool {
        let (flushed, done) = mpsc::channel();
        let (sender, _) = oneshot::channel();
        if self
            .inner
            .store
            .send(StoreJob {
                op: StoreOp::Flush(flushed),
                done: sender,
                storage: self.inner.storage.clone(),
            })
            .is_err()
        {
            return true;
        }
        done.recv_timeout(limit).unwrap_or(false)
    }

    /// Waits up to `limit` for a refresh (or a sign-out) in flight to finish, then holds off any
    /// new one for as long as the returned guard lives. `None` if `limit` passed first. For
    /// shutdown: a refresh the server has answered queues its new token's write before it lets
    /// go, so after this a [`flush`](Self::flush) writes the newest token, and stopping the
    /// runtime can no longer cut a rotation in half.
    pub async fn pause_refreshes(&self, limit: std::time::Duration) -> Option<RefreshesPaused> {
        timeout(limit, self.inner.refresh_gate.clone().lock_owned())
            .await
            .ok()
            .map(RefreshesPaused)
    }

    /// The server requests go to now.
    pub fn server_url(&self) -> Option<String> {
        self.inner.lock().server_url.clone()
    }

    /// The access token held now, for the socket's handshake.
    pub fn access_token(&self) -> Option<String> {
        self.inner
            .lock()
            .access
            .as_ref()
            .map(|token| token.0.clone())
    }

    /// The server requests go to now, and which session on it: for the socket, which stays with
    /// the one it was started for. A sign-out, a server change and a new sign-in each end it.
    pub(crate) fn session(&self) -> Option<(String, u64)> {
        let state = self.inner.lock();
        Some((state.server_url.clone()?, state.generation))
    }

    /// `session`'s access token, empty when it holds none. `None` once the session is over.
    pub(crate) fn access_token_of(&self, session: u64) -> Option<String> {
        let state = self.inner.lock();
        (state.generation == session).then(|| {
            state
                .access
                .as_ref()
                .map_or_else(String::new, |token| token.0.clone())
        })
    }

    /// [`refresh_access_token`](Self::refresh_access_token) for `session` only. `None` once the
    /// session is over, and no refresh of a later one is started for it.
    pub(crate) async fn refresh_access_token_of(
        &self,
        session: u64,
    ) -> Option<BackendResult<String>> {
        let seen = self.inner.lock().seen();
        if seen.generation != session {
            return None;
        }
        let result = self.refresh_shared(seen, None).await.map(|token| token.0);
        (self.inner.lock().generation == session).then_some(result)
    }

    /// Refreshes the session, or joins the refresh already running, and returns the new access
    /// token. What the socket's reauthentication calls.
    pub async fn refresh_access_token(&self) -> BackendResult<String> {
        let seen = self.inner.lock().seen();
        self.refresh_shared(seen, None).await.map(|token| token.0)
    }

    /// Runs a refresh unless one finished since `seen`, whose result is then shared. An error if
    /// the session it was for has ended, rather than a token from whatever replaced it.
    async fn refresh_shared(
        &self,
        seen: Seen,
        explicit: Option<String>,
    ) -> Result<Token, BackendError> {
        let gate = self.inner.refresh_gate.clone().lock_owned().await;
        {
            let state = self.inner.lock();
            if state.generation != seen.generation {
                return Err(session_changed());
            }
            if state.epoch != seen.epoch
                && let Some(shared) = &state.last_refresh
            {
                return shared.clone();
            }
        }
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let (outcome, stored) = inner.perform_refresh(seen.generation, explicit).await;
            // Callers queued here have what they need, whatever the store is doing.
            drop(gate);
            inner.stored(stored).await;
            outcome
        })
        .await
        .unwrap_or_else(|_| Err(failure("the refresh was interrupted")))
    }

    fn snapshot(&self) -> BackendResult<Snapshot> {
        let state = self.inner.lock();
        state
            .authed
            .clone()
            .map(|client| (client, state.seen()))
            .ok_or_else(|| failure("no server URL is set"))
    }

    /// [`snapshot`](Self::snapshot) on a client with the long read deadline, for a call that
    /// takes minutes. Built per call, like an upload's.
    fn long_snapshot(&self) -> BackendResult<Snapshot> {
        self.snapshot_within(crate::LONG_READ)
    }

    /// [`long_snapshot`](Self::long_snapshot) for the replay preview's snapshot.
    fn preview_snapshot(&self) -> BackendResult<Snapshot> {
        self.snapshot_within(self.inner.timeouts.snapshot)
    }

    fn snapshot_within(&self, deadline: Duration) -> BackendResult<Snapshot> {
        let state = self.inner.lock();
        let url = state
            .server_url
            .clone()
            .ok_or_else(|| failure("no server URL is set"))?;
        let timeouts = Timeouts {
            read: self.inner.timeouts.read.max(deadline),
            ..self.inner.timeouts
        };
        let client = self
            .inner
            .build_with(&url, state.access.as_ref(), timeouts)
            .ok_or_else(|| failure("cannot build the HTTP client"))?;
        Ok((client, state.seen()))
    }

    /// An authenticated call, retried once after a refresh when the access token was refused.
    async fn call<T, F, Fut>(&self, call: F) -> BackendResult<ResponseValue<T>>
    where
        F: Fn(Arc<Client>) -> Fut,
        Fut: Future<Output = Result<ResponseValue<T>, Error<()>>>,
    {
        self.call_via(Self::snapshot, call).await
    }

    /// [`call`](Self::call) with the long read deadline.
    async fn call_long<T, F, Fut>(&self, call: F) -> BackendResult<ResponseValue<T>>
    where
        F: Fn(Arc<Client>) -> Fut,
        Fut: Future<Output = Result<ResponseValue<T>, Error<()>>>,
    {
        self.call_via(Self::long_snapshot, call).await
    }

    /// [`call`](Self::call) with the preview snapshot's read deadline.
    async fn call_snapshot<T, F, Fut>(&self, call: F) -> BackendResult<ResponseValue<T>>
    where
        F: Fn(Arc<Client>) -> Fut,
        Fut: Future<Output = Result<ResponseValue<T>, Error<()>>>,
    {
        self.call_via(Self::preview_snapshot, call).await
    }

    async fn call_via<T, F, Fut>(
        &self,
        snapshot: fn(&Self) -> BackendResult<Snapshot>,
        call: F,
    ) -> BackendResult<ResponseValue<T>>
    where
        F: Fn(Arc<Client>) -> Fut,
        Fut: Future<Output = Result<ResponseValue<T>, Error<()>>>,
    {
        let (client, seen) = snapshot(self)?;
        let error = match call(client).await {
            Ok(value) => return Ok(value),
            Err(error) => convert(error).await,
        };
        if !is_unauthenticated(&error) {
            return Err(error);
        }
        {
            let state = self.inner.lock();
            // A refusal from before a sign-out or a server change says nothing about the session
            // there is now, and this call must not go on to its server.
            if state.generation != seen.generation {
                return Err(session_changed());
            }
            if state.refresh.is_none() {
                return Err(error);
            }
        }
        self.refresh_shared(seen, None).await?;
        let (client, now) = snapshot(self)?;
        if now.generation != seen.generation {
            return Err(session_changed());
        }
        match call(client).await {
            Ok(value) => Ok(value),
            Err(error) => Err(convert(error).await),
        }
    }
}

async fn bytes(stream: ByteStream) -> BackendResult<Vec<u8>> {
    let mut stream = stream.into_inner();
    let mut out = Vec::new();
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(chunk) => out.extend_from_slice(&chunk),
            Err(error) => {
                return Err(BackendError {
                    status: 0,
                    code: ErrorCode::Unknown("UNKNOWN".into()),
                    message: error.to_string(),
                    retryable: true,
                    retry_after_ms: None,
                });
            }
        }
    }
    Ok(out)
}

/// One authenticated call. Arguments are borrowed from the method, so they are `Copy` references
/// and the closure can run twice.
macro_rules! rpc {
    ($self:ident, $c:ident => $call:expr) => {
        $self
            .call(|$c: Arc<Client>| async move { $call.await })
            .await
            .map(ResponseValue::into_inner)
    };
}

// The `Backend` impl, one area trait per file. Declared after `rpc!` so they can use it.
mod account;
mod admin_content;
mod admin_storage;
mod admin_users;
mod communities;
mod community_admin;
mod dms;
mod download;
mod e2ee;
mod files;
mod gifs;
mod instance_admin;
mod instance_roles;
mod messages;
mod moderation;
mod notify;
mod onboarding;
mod replay;
mod roles;
mod search;
mod session;
mod social;
mod soundboard;
mod threads;
mod upload;
pub mod voice;

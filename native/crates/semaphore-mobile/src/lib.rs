//! The mobile apps' native library: `semaphore-ffi`'s core, built over the real transports.
//!
//! `semaphore-ffi` stays core-only, so it builds anywhere with no C toolchain. This crate links
//! `semaphore-net` (which compiles ring) and builds what a working core needs: the secret-backed
//! `HttpBackend`, the `SocketRealtime` socket, and a Tokio runtime that both run on
//! (`semaphore_net::open_server`). It then hands the core to `semaphore-ffi` with
//! [`SemaphoreCore::with_runtime`], which runs every command there too.
//!
//! The app loads this one library. Its UniFFI exports and `semaphore-ffi`'s end up in the same
//! `.so` (the `pub use` below keeps ffi's linked), and `uniffi-bindgen --library` writes the
//! Kotlin for both crates from it: `uniffi.semaphore` (the core) and `uniffi.semaphore_mobile`
//! (this file).
//!
//! Nothing here is Kotlin-only: a Swift app uses the same `start`, the same foreign traits and
//! the same `MobileHost`.
//!
//! What the host does with it:
//! - implements [`SecretStore`] (Android: Keystore-sealed files), `WallClock` and `CoreListener`;
//! - calls [`start`] once, off the main thread or from a coroutine, and keeps the [`MobileHost`];
//! - if [`MobileHost::last_server`] names a server, calls `restore_session` with it;
//! - maps its lifecycle onto `suspend`/`resume`/`network_changed`, and calls
//!   [`MobileHost::flush`] with a short bound when it goes to the background, while the OS still
//!   counts it as visible: once backgrounded it may end the process without another word;
//! - may ask [`MobileHost::secret_store_failure`] whether persistence was lost, to say so.
//!
//! The server signed in to is remembered here, in `data_dir`, as the desktop app does, so a
//! Swift app gets the same for free.

uniffi::setup_scaffolding!("semaphore_mobile");

mod logging;
mod update;

/// Linked into this library so its exports (the whole core surface) are in the same `.so`.
pub use semaphore_ffi;

use semaphore_core::Core;
use semaphore_core::model::{SessionState, ViewKey};
use semaphore_core::platform::{
    Clock, CoreError, CoreEvent, EventSink, MediaEngine, SecretStore as CoreSecretStore,
};
use semaphore_core::servers;
use semaphore_core::servers::CallHandle;
use semaphore_ffi::{CoreListener, SemaphoreCallSlot, SemaphoreCore, WallClock};
use semaphore_net::third_party::PreviewFetcher;
pub use semaphore_net::third_party::ThirdPartyKind;
#[cfg(feature = "test-support")]
use semaphore_net::third_party::destinations::Destinations;
use semaphore_net::{ClientInfo, HttpBackend, ServerAt, ServerStack, Shared, open_server};
use std::io::Write as _;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use semaphore_core::servers::{LAST_SERVER_FILE, read_last_server};

/// Keeps secrets between runs: the refresh token per server, and this install's device id.
///
/// Called on a thread of the library's own, never the UI thread, one call at a time. `save` and
/// `delete` must be durable when they return: the refresh token rotates on every refresh, and the
/// server treats an old one presented again as theft and ends the session. A process killed
/// after a rotation must still find the new token next time.
#[uniffi::export(with_foreign)]
pub trait SecretStore: Send + Sync {
    fn load(&self, key: String) -> Result<Option<String>, SecretStoreError>;
    fn save(&self, key: String, value: String) -> Result<(), SecretStoreError>;
    fn delete(&self, key: String) -> Result<(), SecretStoreError>;
}

/// A [`SecretStore`] that failed. It costs the session its persistence, not its function.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SecretStoreError {
    // Not `message`: uniffi 0.32's Kotlin template clashes with Throwable.message.
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for SecretStoreError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed {
            reason: error.reason,
        }
    }
}

/// Why [`start`] failed. The OS refusing a thread or the runtime, or a user agent the server would refuse.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum StartError {
    #[error("{reason}")]
    Failed { reason: String },
}

/// Why [`decline_pushed_call`] failed: `reason` is the server's answer (`CODE (status): message`)
/// or why no request could be made. Never the token.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum PushDeclineError {
    #[error("{reason}")]
    Failed { reason: String },
}

/// Declines a ringing DM call from its ring push's Decline button, with the push's decline token
/// (`POST /api/voice-presence/push/decline`), for a device whose app has no core running. No
/// session, socket or core is needed: the token is the authorization (this user, this call, 60 s).
/// The server then tells the caller and this account's other devices, as a decline in the app
/// does. Runs on a thread and runtime of its own, so it is safe to await from anywhere.
#[uniffi::export]
pub async fn decline_pushed_call(
    server_url: String,
    token: String,
    user_agent: String,
) -> Result<(), PushDeclineError> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("semaphore-decline".into())
        .spawn(move || {
            semaphore_net::install_crypto_provider();
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| format!("cannot start the runtime: {error}"))
                .and_then(|runtime| {
                    runtime
                        .block_on(semaphore_net::decline_pushed_call(
                            &server_url,
                            &token,
                            &user_agent,
                        ))
                        .map_err(|error| error.to_string())
                });
            let _ = sender.send(result);
        })
        .map_err(|error| PushDeclineError::Failed {
            reason: format!("cannot start a thread: {error}"),
        })?;
    match receiver.await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(reason)) => Err(PushDeclineError::Failed { reason }),
        Err(_) => Err(PushDeclineError::Failed {
            reason: "declining the call panicked".to_owned(),
        }),
    }
}

/// What the host knows about itself.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileConfig {
    /// A private directory of the app's that survives restarts (Android: `noBackupFilesDir`).
    pub data_dir: String,
    /// `User-Agent` on every request, e.g. `Semaphore-Android/0.1.0 (Android 15)`. Must be
    /// non-empty visible ASCII: [`start`] fails otherwise ([`ClientInfo::mobile`]).
    pub user_agent: String,
    /// How this install shows in its owner's sessions list. Anything the platform has: it is
    /// normalised and percent-encoded by `semaphore-net` ([`ClientInfo::mobile`]).
    pub device_name: String,
    /// This build's version, for diagnostics reports.
    pub app_version: String,
}

/// How long [`MobileHost::shutdown`] waits for a token refresh in flight.
const REFRESH_WAIT: Duration = Duration::from_secs(3);

/// The running core and what it runs on.
#[derive(uniffi::Object)]
pub struct MobileHost {
    core: Arc<SemaphoreCore>,
    /// This core's place in the app's call slot: `None` without voice.
    call: Option<(Arc<SemaphoreCallSlot>, Arc<CallHandle>)>,
    stack: ServerStack,
    remember: Arc<Remember>,
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    last_server: Option<String>,
    store_failure: Arc<Mutex<Option<String>>>,
    /// The one fetcher for pictures from other sites ([`MobileHost::third_party_image`]). Off
    /// from the start: the host turns it on ([`MobileHost::set_third_party`]) only once core's
    /// rule (`remote_content_allowed`) says so for the account signed in.
    previews: Mutex<Arc<PreviewFetcher>>,
    /// Bumped by every change of [`MobileHost::set_third_party`]: a fetch started under another
    /// generation is refused when it lands, so an off-then-on (an account switch) mid-flight
    /// still drops the answer asked for before it.
    third_party_generation: AtomicU64,
}

/// A picture from another site: which cap it is fetched under. `semaphore_net::third_party`'s.
#[uniffi::remote(Enum)]
pub enum ThirdPartyKind {
    /// A link preview's picture.
    LinkImage,
    /// A GIF message's picture.
    Gif,
}

/// Why [`MobileHost::third_party_image`] gave no picture. Never carries the URL's path or query.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum ThirdPartyError {
    /// The setting is off, the URL isn't one that may be fetched, or the fetch failed (its
    /// status, type, size or the network).
    #[error("{reason}")]
    Refused { reason: String },
}

/// Builds the core over the real transports, and starts its driver.
///
/// Reading the device id and the last server's refresh token waits on `secrets`, so this does its
/// work on a thread of its own and is safe to await from the UI thread's coroutine scope.
///
/// `call` is the app's call slot, over its voice engine, the same one for every server; `None` for
/// a build without voice (`join_voice` is then unavailable).
#[uniffi::export]
pub async fn start(
    config: MobileConfig,
    secrets: Arc<dyn SecretStore>,
    clock: Arc<dyn WallClock>,
    listener: Arc<dyn CoreListener>,
    call: Option<Arc<SemaphoreCallSlot>>,
) -> Result<Arc<MobileHost>, StartError> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("semaphore-start".into())
        .spawn(move || {
            let _ = sender.send(build(config, secrets, clock, listener, call));
        })
        .map_err(|error| StartError::Failed {
            reason: format!("cannot start a thread: {error}"),
        })?;
    receiver.await.unwrap_or_else(|_| {
        Err(StartError::Failed {
            reason: "starting the core panicked".to_owned(),
        })
    })
}

fn build(
    config: MobileConfig,
    secrets: Arc<dyn SecretStore>,
    clock: Arc<dyn WallClock>,
    listener: Arc<dyn CoreListener>,
    call: Option<Arc<SemaphoreCallSlot>>,
) -> Result<Arc<MobileHost>, StartError> {
    semaphore_net::install_crypto_provider();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        // Plenty for one user's REST calls and one socket, as on desktop.
        .worker_threads(2)
        .thread_name("semaphore-net")
        .enable_all()
        .build()
        .map_err(|error| StartError::Failed {
            reason: format!("cannot start the runtime: {error}"),
        })?;
    let data_dir = PathBuf::from(config.data_dir);
    // Before anything signs in: `servers.json` comes to name what `last-server` does.
    servers::start(&data_dir, |_| None);
    let last_server = read_last_server(&data_dir);
    let client = ClientInfo::mobile(config.user_agent, config.device_name).map_err(|error| {
        StartError::Failed {
            reason: format!("invalid client identity: {error}"),
        }
    })?;
    let store_failure = Arc::new(Mutex::new(None));
    let shared = Shared::new(
        runtime.handle().clone(),
        Arc::new(ForeignClock(clock)),
        Arc::new(Secrets {
            store: secrets,
            failure: store_failure.clone(),
        }),
        client,
        config.app_version,
        servers::legacy_address(&data_dir).as_deref(),
    )
    .with_data_dir(data_dir.clone());
    let remember = Arc::new(Remember {
        stack: Mutex::new(None),
        data_dir,
        runtime: runtime.handle().clone(),
        remembered: Mutex::new(last_server.clone()),
        writing: Mutex::new(()),
    });
    // Every core of the app goes through the app's one call slot to the one engine.
    let call = call.map(|slot| {
        let member = slot.member(runtime.handle().clone());
        (slot, member)
    });
    let stack = open_server(
        &shared,
        ServerAt::Movable {
            last_server: last_server.as_deref(),
        },
        Arc::new(Sink {
            listener,
            remember: remember.clone(),
        }),
        call.as_ref()
            .map(|(_, member)| member.clone() as Arc<dyn MediaEngine>),
    )
    .map_err(|error| {
        if let Some((slot, member)) = &call {
            slot.forget(member);
        }
        StartError::Failed {
            reason: error.to_string(),
        }
    })?;
    if let Some((_, member)) = &call {
        member.attach(stack.core());
    }
    *lock(&remember.stack) = Some((stack.core().clone(), stack.backend().clone()));
    let core = SemaphoreCore::with_runtime(stack.core().clone(), runtime.handle().clone());
    Ok(Arc::new(MobileHost {
        core,
        call,
        stack,
        remember,
        runtime: Mutex::new(Some(runtime)),
        last_server,
        store_failure,
        previews: Mutex::new(Arc::new(PreviewFetcher::new(false))),
        third_party_generation: AtomicU64::new(0),
    }))
}

#[uniffi::export]
impl MobileHost {
    /// The core: every command and every view.
    pub fn core(&self) -> Arc<SemaphoreCore> {
        self.core.clone()
    }

    /// The server signed in to last, as it was at start: pass it to `restore_session`.
    pub fn last_server(&self) -> Option<String> {
        self.last_server.clone()
    }

    /// Waits until every secret written so far has reached the [`SecretStore`], or `timeout_ms`
    /// passes, and says which. Call it when the app goes to the background. Blocks: not on the UI
    /// thread.
    pub fn flush(&self, timeout_ms: u32) -> bool {
        self.stack
            .backend()
            .flush(Duration::from_millis(u64::from(timeout_ms)))
    }

    /// The first failure of the [`SecretStore`] since start, if any: the session then won't
    /// survive a restart (and the device id may be new each start). Logged at error level once,
    /// too. For the host to say so; nothing else changes.
    pub fn secret_store_failure(&self) -> Option<String> {
        lock(&self.store_failure).clone()
    }

    /// Whether pictures from other sites may be fetched: the host calls this with core's
    /// `remote_content_allowed` every time the appearance settings, the session or its own
    /// device switch change, and with `false` at sign-out. Off from [`start`]. Turning it off
    /// also drops every fetch still on its way (its answer is refused when it lands, and a
    /// redirect it is sent is not followed); the host drops what it decoded. Any change, off or
    /// on, refuses the answers of fetches started before it.
    pub fn set_third_party(&self, on: bool) {
        let previews = lock(&self.previews);
        if previews.allowed() != on {
            self.third_party_generation.fetch_add(1, Ordering::SeqCst);
        }
        previews.set_allowed(on);
    }

    /// Whether [`MobileHost::set_third_party`] last said on.
    pub fn third_party(&self) -> bool {
        lock(&self.previews).allowed()
    }

    /// THE way a mobile host gets a picture from another site: its bytes, under the kind's cap,
    /// from a public address only, with nothing of the session. While the setting is off it
    /// refuses with no request, and an answer that lands after it changed (went off, or off and
    /// on again) is refused too. Dropping the call (a cancelled coroutine) stops the fetch.
    /// Decoding is the host's.
    ///
    /// The host must check its own state again after the await: the setting can change between
    /// this returning and the host using the bytes, so a host that drops pictures on "off" checks
    /// it still wants them before keeping them.
    pub async fn third_party_image(
        &self,
        url: String,
        kind: ThirdPartyKind,
    ) -> Result<Vec<u8>, ThirdPartyError> {
        let refused = |reason: String| ThirdPartyError::Refused { reason };
        let (previews, generation) = {
            let previews = lock(&self.previews);
            (
                previews.clone(),
                self.third_party_generation.load(Ordering::SeqCst),
            )
        };
        // Before anything else, so an off switch never even reaches the runtime.
        if !previews.allowed() {
            return Err(refused("pictures from other sites are off".into()));
        }
        let handle = lock(&self.runtime)
            .as_ref()
            .map(|runtime| runtime.handle().clone())
            .ok_or_else(|| refused("shut down".into()))?;
        let mut fetching = AbortOnDrop(handle.spawn(async move {
            semaphore_net::third_party::fetch_third_party(&previews, kind, &url).await
        }));
        let bytes = (&mut fetching.0)
            .await
            .map_err(|_| refused("the fetch was canceled".into()))?
            .map_err(refused)?;
        // At the point of return: the setting as it is now, and unchanged since the fetch began.
        let current = lock(&self.previews);
        if !current.allowed() || self.third_party_generation.load(Ordering::SeqCst) != generation {
            return Err(refused(
                "pictures from other sites changed while fetching".into(),
            ));
        }
        Ok(bytes)
    }

    /// Stops everything `start` began. Not a sign-out: the stored session stays for the next
    /// start. Every command after this fails with `Unavailable`. Blocks for a few seconds at
    /// most: not on the UI thread. Safe from a listener callback (a thread of the runtime it
    /// stops), where it does the work on a thread of its own and waits for it; safe to call twice.
    ///
    /// In order:
    /// 1. core's driver ends;
    /// 2. a token refresh in flight is waited for, up to 3 s, and no new one may start: a refresh
    ///    the server has answered has queued its new token's write by then;
    /// 3. the socket is told to leave (its clean goodbye is best effort: the runtime stops next);
    /// 4. the runtime stops, dropping every command still running;
    /// 5. the secret store's queue is drained, up to 3 s.
    ///
    /// So the newest refresh token reaches the store, unless a refresh takes longer than 3 s to
    /// finish (that one is dropped, and the next start may present a token the server has
    /// rotated away, which ends the session) or the store itself takes longer than 3 s.
    pub fn shutdown(&self) {
        if tokio::runtime::Handle::try_current().is_ok() {
            // Inside a runtime (a listener callback, on this runtime's worker): blocking on the
            // runtime here would panic. Our worker waits; stopping the runtime waits for it at
            // most 2 s.
            std::thread::scope(|scope| {
                let stopping = std::thread::Builder::new()
                    .name("semaphore-shutdown".into())
                    .spawn_scoped(scope, || self.shutdown_outside_runtime());
                match stopping {
                    Ok(stopping) => {
                        if stopping.join().is_err() {
                            log::error!("shutting down panicked");
                        }
                    }
                    Err(error) => log::error!("cannot start a thread to shut down: {error}"),
                }
            });
        } else {
            self.shutdown_outside_runtime();
        }
    }
}

/// How long [`MobileHost::shutdown`] waits for the engine to leave this server's call.
const LEAVE_WAIT: Duration = Duration::from_secs(5);

impl MobileHost {
    fn shutdown_outside_runtime(&self) {
        let runtime = lock(&self.runtime).take();
        let Some(runtime) = runtime else {
            return;
        };
        // A call this server holds is left first, while its core still runs.
        if let Some((slot, member)) = &self.call {
            let left =
                runtime.block_on(async { tokio::time::timeout(LEAVE_WAIT, member.close()).await });
            if left.is_err() {
                log::warn!("the engine didn't leave a closing server's call in time");
                member.retire();
            }
            slot.forget(member);
        }
        self.core.core().shutdown();
        let backend = self.stack.backend();
        let paused = runtime.block_on(backend.pause_refreshes(REFRESH_WAIT));
        self.stack.close();
        if paused.is_none() {
            log::warn!("a token refresh was still running at shutdown; its new token may be lost");
        }
        runtime.shutdown_timeout(Duration::from_secs(2));
        if !backend.flush(Duration::from_secs(3)) {
            log::warn!("the secret store didn't finish its writes before shutdown");
        }
        self.release();
        drop(paused);
    }

    /// Breaks the references back to the core (the socket's and the remembered server's), so the
    /// core, the backend and its store thread are freed once the host's last handle goes.
    fn release(&self) {
        self.stack.close();
        lock(&self.remember.stack).take();
    }
}

/// Tests only, behind the `test-support` feature: never in the library the APK ships (android.sh
/// fails if its bindings name it), on in the host build for the JVM tests and in the emulator
/// test build.
#[cfg(feature = "test-support")]
#[uniffi::export]
impl MobileHost {
    /// Tests only (the JVM flow tests against the fake server on 127.0.0.1): let the fetcher
    /// reach private addresses too, as desktop's rig does (`media_allow_private`). The app never
    /// calls it; a JVM test checks that no main source does.
    pub fn allow_private_media_for_tests(&self) {
        let mut previews = lock(&self.previews);
        let allowed = previews.allowed();
        *previews = Arc::new(PreviewFetcher::with_destinations(
            allowed,
            Destinations::AlsoPrivate,
        ));
    }
}

/// Aborts the spawned fetch when the FFI call is dropped (the coroutine was cancelled).
struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Drop for MobileHost {
    fn drop(&mut self) {
        if let Some(runtime) = lock(&self.runtime).take() {
            self.core.core().shutdown();
            // Never blocks, so it's safe on a runtime thread too.
            runtime.shutdown_background();
        }
        self.release();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One server as a notification, a push registration or a tap names it
/// (`semaphore_core::servers::KnownServer`).
#[derive(Debug, Clone, uniffi::Record)]
pub struct ServerRef {
    pub id: String,
    pub url: String,
    /// It owns what names no server: the push registration and notifications this install had
    /// before there were ids.
    pub legacy: bool,
}

impl From<servers::KnownServer> for ServerRef {
    fn from(server: servers::KnownServer) -> Self {
        Self {
            id: server.id.to_string(),
            url: server.url,
            legacy: server.legacy,
        }
    }
}

/// A notification tag and the server it names.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ServerTag {
    pub server: String,
    pub tag: String,
}

/// Every server in the list under `data_dir`. Reads files only: no runtime, no core.
#[uniffi::export]
pub fn known_servers(data_dir: String) -> Vec<ServerRef> {
    let known = servers::known_servers(Path::new(&data_dir));
    known.into_iter().map(ServerRef::from).collect()
}

/// The server at `url` (`semaphore_core::servers::known_server`).
#[uniffi::export]
pub fn known_server(data_dir: String, url: String) -> Option<ServerRef> {
    servers::known_server(Path::new(&data_dir), &url).map(ServerRef::from)
}

/// `tag` naming `server_id` (`semaphore_core::servers::scoped_tag`). One that names a server
/// already, and one for an id that isn't a server's, comes back as it was.
#[uniffi::export]
pub fn server_tag(server_id: String, tag: String) -> String {
    match servers::ServerId::try_from(server_id) {
        Ok(id) if servers::split_tag(&tag).is_none() => servers::scoped_tag(&id, &tag),
        _ => tag,
    }
}

/// `semaphore_core::servers::split_tag`. `None`: a tag that names no server.
#[uniffi::export]
pub fn split_server_tag(tag: String) -> Option<ServerTag> {
    servers::split_tag(&tag).map(|(server, tag)| ServerTag {
        server: server.to_string(),
        tag: tag.to_owned(),
    })
}

/// Durable when it returns `Ok`: the temp file is synced before it replaces the old one, and
/// the directory after, so a power loss leaves the old name or the new one, never an empty file.
pub fn write_last_server(data_dir: &Path, url: &str) -> std::io::Result<()> {
    let path = data_dir.join(LAST_SERVER_FILE);
    let temp = data_dir.join(format!("{LAST_SERVER_FILE}.tmp"));
    std::fs::create_dir_all(data_dir)?;
    let mut file = std::fs::File::create(&temp)?;
    file.write_all(format!("{url}\n").as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temp, &path)?;
    // The rename itself, on filesystems that need the directory synced for it. Not every
    // platform can open a directory; the file's own sync above is what matters most.
    if let Ok(dir) = std::fs::File::open(data_dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// Keeps `servers.json` with the session, and remembers the server once a session on it is
/// signed in: desktop's `record_server`.
struct Remember {
    /// Set right after the stack is open, before anything can sign in; cleared at shutdown,
    /// because the core holds this (through its sink) and would otherwise never be freed.
    stack: Mutex<Option<(Core, HttpBackend)>>,
    data_dir: PathBuf,
    runtime: tokio::runtime::Handle,
    /// The server last written to the file: set only once a write has succeeded, so a failed one
    /// is tried again at the next session change.
    remembered: Mutex<Option<String>>,
    /// One write at a time, so the newest always lands last.
    writing: Mutex<()>,
}

impl Remember {
    fn session_changed(self: &Arc<Self>) {
        let Some((core, backend)) = lock(&self.stack).clone() else {
            return;
        };
        // Off the caller's thread, which may be the UI's. One job at a time, each writing what
        // holds when it runs, so two quick changes can't land out of order.
        let this = self.clone();
        // Detached: the job holds its own Arc, and a runtime already shut down just drops it.
        drop(self.runtime.spawn_blocking(move || {
            let _writing = lock(&this.writing);
            let Some(url) = backend.server_url() else {
                return;
            };
            // Before `last-server` changes: a list rebuilt now is rebuilt from the old one.
            servers::record_session(&this.data_dir, &core, &url, None);
            if !matches!(core.session(), SessionState::SignedIn { .. })
                || lock(&this.remembered).as_deref() == Some(url.as_str())
            {
                return;
            }
            match write_last_server(&this.data_dir, &url) {
                Ok(()) => *lock(&this.remembered) = Some(url),
                Err(error) => log::warn!("cannot remember the server for next time: {error}"),
            }
        }));
    }
}

/// Core's events to the host's listener, and the session's to [`Remember`].
struct Sink {
    listener: Arc<dyn CoreListener>,
    remember: Arc<Remember>,
}

impl EventSink for Sink {
    fn on_event(&self, event: CoreEvent) {
        let session = matches!(
            event,
            CoreEvent::ViewChanged {
                view: ViewKey::Session
            }
        );
        // A foreign listener that throws arrives here as a panic (UniFFI's callback contract).
        // Catch it, so it costs that one event and not core's delivery or the task it ran on.
        if let Err(panic) =
            std::panic::catch_unwind(AssertUnwindSafe(|| self.listener.on_event(event)))
        {
            log::error!(
                "the app's listener failed on an event, which is lost: {}",
                panic_message(panic.as_ref())
            );
        }
        if session {
            self.remember.session_changed();
        }
    }
}

struct ForeignClock(Arc<dyn WallClock>);

impl Clock for ForeignClock {
    fn now_ms(&self) -> u64 {
        self.0.now_ms()
    }
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("no message")
}

/// The host's store, as `HttpBackend` asks for it. Its first failure is kept for
/// [`MobileHost::secret_store_failure`] and logged at error level; `HttpBackend` logs each one
/// as a warning, and carries on without persistence. The encryption keys' entries (`e2ee:`) are
/// not the sign-in's: their failures are only returned, for their caller to report.
struct Secrets {
    store: Arc<dyn SecretStore>,
    failure: Arc<Mutex<Option<String>>>,
}

impl Secrets {
    fn failed(&self, what: &str, key: &str, error: SecretStoreError) -> CoreError {
        let mut failure = lock(&self.failure);
        if failure.is_none() && !key.starts_with("e2ee:") {
            log::error!(
                "the secret store failed to {what}: {error}. The session won't survive a restart."
            );
            *failure = Some(format!("{what}: {error}"));
        }
        CoreError::Failed {
            message: error.to_string(),
        }
    }
}

impl CoreSecretStore for Secrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        self.store
            .load(key.clone())
            .map_err(|error| self.failed("load", &key, error))
    }
    fn save(&self, key: String, value: String) -> Result<(), CoreError> {
        self.store
            .save(key.clone(), value)
            .map_err(|error| self.failed("save", &key, error))
    }
    fn delete(&self, key: String) -> Result<(), CoreError> {
        self.store
            .delete(key.clone())
            .map_err(|error| self.failed("delete", &key, error))
    }
}

#[cfg(test)]
mod secrets_tests {
    use super::*;

    struct Broken;

    impl SecretStore for Broken {
        fn load(&self, _: String) -> Result<Option<String>, SecretStoreError> {
            Err(SecretStoreError::Failed { reason: "x".into() })
        }
        fn save(&self, _: String, _: String) -> Result<(), SecretStoreError> {
            Err(SecretStoreError::Failed { reason: "x".into() })
        }
        fn delete(&self, _: String) -> Result<(), SecretStoreError> {
            Err(SecretStoreError::Failed { reason: "x".into() })
        }
    }

    #[test]
    fn an_encryption_entry_that_fails_is_not_a_lost_sign_in() {
        let failure = Arc::default();
        let secrets = Secrets {
            store: Arc::new(Broken),
            failure: Arc::clone(&failure),
        };
        assert!(secrets.load("e2ee:a".into()).is_err());
        assert!(secrets.save("e2ee:a".into(), "v".into()).is_err());
        assert!(secrets.delete("e2ee:a".into()).is_err());
        assert_eq!(*lock(&failure), None);
        assert!(secrets.load("session".into()).is_err());
        assert!(lock(&failure).is_some());
    }
}

/// The Android app's entry point into rustls-platform-verifier.
#[cfg(target_os = "android")]
mod android {
    use jni::EnvUnowned;
    use jni::errors::ThrowRuntimeExAndDefault;
    use jni::objects::{JObject, JString};
    use std::path::Path;
    use std::sync::Arc;

    /// `NativeLib.nativeInit(applicationContext, logsDir)`: installs this library's logger over
    /// `logsDir` (rotating files there, logcat tag `semaphore` as its console, and a panic hook
    /// that logs there too), then gives rustls-platform-verifier the JVM and the application
    /// `Context` it needs to read the system trust store. `NativeLib.init` passes
    /// `<filesDir>/logs` and calls it once, before anything builds a TLS client; calling it again
    /// does nothing more.
    ///
    /// A JNI failure throws a `RuntimeException` into Kotlin rather than aborting.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_app_semaphorechat_android_NativeLib_nativeInit<'caller>(
        mut unowned_env: EnvUnowned<'caller>,
        _this: JObject<'caller>,
        context: JObject<'caller>,
        logs_dir: JString<'caller>,
    ) {
        unowned_env
            .with_env(|env| {
                let logs_dir = logs_dir.try_to_string(env)?;
                install_logging(Path::new(&logs_dir));
                semaphore_net::init_android(env, context)
            })
            .resolve::<ThrowRuntimeExAndDefault>();
    }

    fn install_logging(logs_dir: &Path) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            crate::logging::init(logs_dir, Arc::new(crate::logging::LogcatEcho));
            // Logcat has no stderr: without this a panic (a listener that threw, a bug) leaves
            // no trace. The default hook still runs after.
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                log::error!("panic: {info}");
                previous(info);
            }));
        });
    }
}

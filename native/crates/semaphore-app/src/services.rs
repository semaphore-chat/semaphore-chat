//! Building core and its transports, off the main thread.
//!
//! `HttpBackend::new` blocks until the secret store has read this install's device id, which on a
//! locked keyring means until its unlock prompt is answered. So the window opens first, on a splash,
//! and everything here is built on a thread of its own, then handed to the main thread.

use crate::local_replays::LocalReplays;
use crate::runtime::{Activity, Exec, net_runtime};
use crate::voice::{self, FramesSink};
use semaphore_core::platform::{Clock, ScreenCapture, SecretStore};
use semaphore_core::servers::{
    self, CallSlot, LAST_SERVER_FILE, ServerEntry, ServerId, ServerList,
};
use semaphore_core::{Core, CoreEvent, EventSink};
use semaphore_media_livekit::audio::AudioIo;
use semaphore_media_livekit::audio::system::SystemAudioCapture;
use semaphore_media_livekit::{DesktopScreenCapture, EngineOptions, LiveKitEngine, VideoSources};
use semaphore_net::{ClientInfo, HttpBackend, ServerAt, ServerStack, Shared, open_server};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

pub use semaphore_core::servers::read_last_server;

/// Remembers the server for the next start.
pub fn write_last_server(data_dir: &Path, url: &str) {
    let written = std::fs::create_dir_all(data_dir)
        .and_then(|()| std::fs::write(data_dir.join(LAST_SERVER_FILE), format!("{url}\n")));
    if let Err(error) = written {
        log::warn!("cannot remember the server for next time: {error}");
    }
}

/// The old desktop app takes this file's age to tell that this app is in use (`nativeMoveStatus`
/// in `frontend/electron/native-move.ts`, 30 days), and a running app writes it only once.
const LAST_SERVER_FRESH: Duration = Duration::from_secs(24 * 60 * 60);

/// Sets `last-server`'s modification time to `now` if it is a day old. A missing file stays
/// missing.
pub fn touch_last_server(data_dir: &Path, now: SystemTime) {
    let path = data_dir.join(LAST_SERVER_FILE);
    let touched = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .and_then(|modified| {
            if now
                .duration_since(modified)
                .is_ok_and(|age| age < LAST_SERVER_FRESH)
            {
                return Ok(());
            }
            std::fs::File::options()
                .write(true)
                .open(&path)?
                .set_modified(now)
        });
    match touched {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => log::warn!("cannot mark the app as in use: {error}"),
    }
}

/// Core's events, on their way to the main thread. Never blocks: whatever thread changed core
/// state, possibly the main thread itself, only queues here.
struct ChannelSink {
    sender: async_channel::Sender<CoreEvent>,
    activity: Arc<Activity>,
}

impl EventSink for ChannelSink {
    fn on_event(&self, event: CoreEvent) {
        let _ = self.sender.try_send(event);
        self.activity.bump();
    }
}

pub struct Services {
    pub core: Arc<Core>,
    pub exec: Exec,
    pub backend: HttpBackend,
    /// The server signed in to last, read before the backend was built.
    pub last_server: Option<String>,
    pub data_dir: PathBuf,
    pub engine: Arc<LiveKitEngine>,
    /// Where the engine's frames go once the window's `VideoFrames` is attached.
    pub frames: Arc<FramesSink>,
    /// Who picks what to share, and what there is.
    pub screens: Arc<dyn ScreenCapture>,
    /// Where sound goes: the call's, and the app's own sounds (`sounds`). The rig's virtual device
    /// in rigs and tests.
    pub audio: Arc<dyn AudioIo>,
    /// The other servers of the list, each with its own stack over the same engine and runtime
    /// (#1575). Only the first server's services hand them over, once, at start.
    pub others: Vec<Other>,
    /// Servers whose removal this start finished: what is left of them in the settings and the
    /// folders is the app's to take away. Handed over once, at start.
    pub removed: Vec<ServerEntry>,
    /// Replays recorded on this computer, when switched on (`local_replays`): the process's
    /// one, the same in every server's services.
    pub local_replays: Option<Arc<LocalReplays>>,
    /// Opens more servers over the same engine and runtime; `None` in a test's own services.
    pub builder: Option<Arc<Builder>>,
    /// The one stack core can move to another address ("Change server", one server only).
    pub movable: bool,
    /// Kept for the engine's reports and the heartbeat, which hold it weakly.
    _call_slot: Option<Arc<CallSlot>>,
    stack: ServerStack,
    runtime: Arc<Net>,
}

/// What every server's stack is built from. Kept while the app runs, so that a server added
/// later is set up as those there at the start.
pub struct Builder {
    shared: Shared,
    slot: Arc<CallSlot>,
    engine: Arc<LiveKitEngine>,
    frames: Arc<FramesSink>,
    screens: Arc<dyn ScreenCapture>,
    audio: Arc<dyn AudioIo>,
    data_dir: PathBuf,
    activity: Arc<Activity>,
    net: Arc<Net>,
    handle: tokio::runtime::Handle,
    replays: std::sync::OnceLock<Arc<LocalReplays>>,
}

impl Builder {
    fn build(
        self: &Arc<Self>,
        at: ServerAt<'_>,
        sender: async_channel::Sender<CoreEvent>,
        last_server: Option<String>,
    ) -> Result<Services, semaphore_net::AlreadyOpen> {
        let movable = matches!(at, ServerAt::Movable { .. });
        let sink = Arc::new(ChannelSink {
            sender,
            activity: self.activity.clone(),
        });
        let call = self.slot.handle();
        let stack = open_server(&self.shared, at, sink, Some(call.clone()))?;
        call.attach(stack.core());
        Ok(Services {
            core: Arc::new(stack.core().clone()),
            exec: Exec::new(self.handle.clone(), self.activity.clone()),
            backend: stack.backend().clone(),
            last_server,
            data_dir: self.data_dir.clone(),
            engine: self.engine.clone(),
            frames: self.frames.clone(),
            screens: self.screens.clone(),
            audio: self.audio.clone(),
            others: Vec::new(),
            removed: Vec::new(),
            local_replays: None,
            builder: Some(self.clone()),
            movable,
            _call_slot: Some(self.slot.clone()),
            stack,
            runtime: self.net.clone(),
        })
    }

    /// A stack for a server added while the app runs: the listed one of `entry`, or with `None`
    /// the blank one of an app with no server left. It records replays like the others.
    /// **Blocks** while the secret store is read: not on the UI thread.
    pub fn open(self: &Arc<Self>, entry: Option<&ServerEntry>) -> Result<Other, String> {
        let (sender, events) = async_channel::unbounded();
        let (at, url, entry) = match entry {
            Some(entry) => (
                ServerAt::Listed(entry),
                Some(entry.url.clone()),
                entry.clone(),
            ),
            None => {
                let id = ServerId::random().ok_or("no random id")?;
                (
                    ServerAt::Movable { last_server: None },
                    None,
                    blank_entry(id),
                )
            }
        };
        let mut services = self
            .build(at, sender, url)
            .map_err(|error| error.to_string())?;
        if let Some(replays) = self.replays.get() {
            services.core.set_shows_replay_notice(true);
            replays.attach(Arc::downgrade(&services.core));
            services.local_replays = Some(replays.clone());
        }
        Ok(Other {
            entry,
            services,
            events,
        })
    }

    /// Deletes a removed server's secrets. Its stack is closed first. **Blocks** for a while at
    /// most. `false` if something is still there.
    pub fn forget(&self, url: &str) -> bool {
        let gone = self.shared.forget(url, Duration::from_secs(5));
        if !gone {
            log::warn!("a removed server's secrets are not all deleted");
        }
        gone
    }
}

/// The entry of a stack that has no server yet.
fn blank_entry(id: ServerId) -> ServerEntry {
    ServerEntry {
        id,
        url: String::new(),
        name: None,
        account: None,
        communities: Vec::new(),
        legacy: false,
        notifications: true,
        removing: false,
        extra: Default::default(),
    }
}

/// A server of the list beside the one the app starts on.
pub struct Other {
    pub entry: ServerEntry,
    pub services: Services,
    pub events: async_channel::Receiver<CoreEvent>,
}

/// The one runtime every server's services run on. Stopped with the last of them.
struct Net(Mutex<Option<tokio::runtime::Runtime>>);

impl Net {
    fn lock(&self) -> MutexGuard<'_, Option<tokio::runtime::Runtime>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn new(runtime: tokio::runtime::Runtime) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Some(runtime))))
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        let runtime = self.0.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Some(runtime) = runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Services {
    /// Ends core's driver and the socket, stops the runtime, then waits for the secret store. A
    /// sign-out is not implied: the stored session stays for the next start.
    ///
    /// In that order: once the runtime has stopped nothing can rotate the refresh token again, and
    /// a rotation that finished has already queued its write, so waiting on the store last is what
    /// keeps the newest token. Losing it would present an old one next time, which the server's
    /// reuse detection treats as theft and ends the session.
    pub fn shutdown(&self) {
        self.leave_call();
        self.close();
        self.stop();
    }

    /// Closing the window during a call leaves it, so the server drops this client from the
    /// roster now rather than when presence expires. Any call, a DM's too.
    pub fn leave_call(&self) {
        if self.core.voice().room.is_some()
            && let Some(runtime) = self.runtime.lock().as_ref()
        {
            // Leaving stops the camera and the screen share with it.
            let core = self.core.clone();
            let left = runtime.block_on(async move {
                tokio::time::timeout(Duration::from_secs(2), core.leave_voice()).await
            });
            if !matches!(left, Ok(Ok(()))) {
                log::warn!("leaving the call at exit didn't finish: {left:?}");
            }
        }
    }

    /// Gives this server up, before [`close`](Self::close): a sign-in of any kind still under way
    /// comes to nothing, and a session the server already made is logged out.
    pub fn end_sessions(&self) {
        self.core.cancel_browser_sign_in();
        self.core.cancel_code_sign_in();
        self.core.cancel_restore();
        self.backend.retire();
    }

    /// Ends this server's driver and socket. The other servers' go on.
    pub fn close(&self) {
        self.stack.close();
    }

    /// Records replays on this computer for every server here: one recording, which follows
    /// whichever server holds the call.
    pub(crate) fn record_replays(&mut self, replays: Arc<LocalReplays>) {
        replays.start(Arc::downgrade(&self.core));
        // This app shows who keeps voices, so its own may be in others' replays.
        self.core.set_shows_replay_notice(true);
        for other in &mut self.others {
            other.services.core.set_shows_replay_notice(true);
            replays.attach(Arc::downgrade(&other.services.core));
            other.services.local_replays = Some(replays.clone());
        }
        if let Some(builder) = &self.builder {
            let _ = builder.replays.set(replays.clone());
        }
        self.local_replays = Some(replays);
    }

    /// Closes the recording and stops the runtime every server shares, then waits for the secret
    /// store: after every server's [`close`](Self::close).
    pub fn stop(&self) {
        if let Some(replays) = &self.local_replays {
            replays.close();
        }
        let runtime = self.runtime.lock().take();
        if let Some(runtime) = runtime {
            runtime.shutdown_timeout(Duration::from_secs(2));
        }
        if !self.backend.flush(Duration::from_secs(3)) {
            log::warn!("the secret store didn't finish its writes before exit");
        }
    }
}

#[cfg(test)]
pub(crate) fn test_services(
    backend: HttpBackend,
    clock: Arc<dyn Clock>,
    activity: Arc<Activity>,
) -> (Services, Arc<Core>) {
    let (services, core, _) = test_services_heard(backend, clock, activity);
    (services, core)
}

/// [`test_services`] with what core announces, for a test that passes it on to the screens.
#[cfg(test)]
pub(crate) fn test_services_heard(
    backend: HttpBackend,
    clock: Arc<dyn Clock>,
    activity: Arc<Activity>,
) -> (Services, Arc<Core>, async_channel::Receiver<CoreEvent>) {
    let runtime = net_runtime();
    let realtime = semaphore_net::SocketRealtime::new(
        semaphore_net::socket::SocketConfig::new("unused"),
        backend.clone(),
    );
    let (events_sender, events) = async_channel::unbounded();
    let sink = Arc::new(ChannelSink {
        sender: events_sender,
        activity: activity.clone(),
    });
    let core = Arc::new(Core::with_services(
        clock,
        sink,
        semaphore_core::Services {
            backend: Arc::new(backend.clone()),
            realtime: realtime.clone(),
            media: None,
        },
    ));
    realtime.attach((*core).clone());
    let stack = ServerStack::from_parts(
        (*core).clone(),
        backend.clone(),
        realtime,
        runtime.handle().clone(),
    );
    let engine = Arc::new(LiveKitEngine::new(EngineOptions {
        audio_io: Arc::new(semaphore_media_livekit::audio::virtual_io::VirtualIo::new()),
        openh264_from_env: false,
        ..EngineOptions::default()
    }));
    let frames = Arc::new(FramesSink::default());
    let screens: Arc<dyn ScreenCapture> = Arc::new(DesktopScreenCapture);
    let audio: Arc<dyn AudioIo> =
        Arc::new(semaphore_media_livekit::audio::virtual_io::VirtualIo::new());
    let services = Services {
        core: core.clone(),
        exec: Exec::new(runtime.handle().clone(), activity).without_foreground(),
        backend,
        last_server: None,
        // Made by no one: a test that records its server writes nothing, here or in the sources.
        data_dir: std::env::temp_dir().join(format!("semaphore-app-none-{}", std::process::id())),
        engine,
        frames,
        screens,
        audio,
        others: Vec::new(),
        removed: Vec::new(),
        local_replays: None,
        builder: None,
        movable: true,
        _call_slot: None,
        stack,
        runtime: Net::new(runtime),
    };
    (services, core, events)
}

/// Takes out of the secret store and the list every server marked for removal, and points
/// `last-server` away from them. Returns their entries.
fn finish_removals(data_dir: &Path, builder: &Builder) -> Vec<ServerEntry> {
    let list = ServerList::load(data_dir, read_last_server(data_dir).as_deref());
    let going: Vec<ServerEntry> = list
        .servers
        .iter()
        .filter(|entry| entry.removing)
        .cloned()
        .collect();
    if going.is_empty() {
        return going;
    }
    let next = list.servers.iter().find(|entry| !entry.removing);
    for entry in &going {
        let shared = shares_address(&list, entry);
        let next = next.map(|next| next.url.as_str());
        forget_server(data_dir, builder, entry, next, shared);
    }
    // What is kept by address stays while another entry has that address.
    let mut going = going;
    going.retain(|entry| !shares_address(&list, entry));
    going
}

/// Whether another entry that stays has `entry`'s address.
pub(crate) fn shares_address(list: &ServerList, entry: &ServerEntry) -> bool {
    list.servers.iter().any(|other| {
        other.id != entry.id && !other.removing && servers::same_address(&other.url, &entry.url)
    })
}

/// The part of a removal that is safe off the main thread and may be done again: the secrets,
/// the server's folders, `last-server` and its entry in the list. The list goes last, and only
/// once secrets and folders are gone, so that a removal cut short or refused is taken up again.
/// `shared`: another entry has the address, so what is kept by address stays.
pub(crate) fn forget_server(
    data_dir: &Path,
    builder: &Builder,
    entry: &ServerEntry,
    next: Option<&str>,
    shared: bool,
) {
    let secrets = shared || builder.forget(&entry.url);
    let files = delete_folders(data_dir, &entry.id);
    // Before the entry goes: a `last-server` no entry has would bring one back.
    if servers::read_last_server(data_dir)
        .is_some_and(|last| servers::same_address(&last, &entry.url))
    {
        match next {
            Some(next) => write_last_server(data_dir, next),
            None => {
                if let Err(error) = std::fs::remove_file(data_dir.join(LAST_SERVER_FILE)) {
                    log::warn!("cannot forget the last server: {error}");
                }
            }
        }
    }
    if secrets && files {
        servers::record_removed(data_dir, &entry.id);
    }
}

/// The folders kept under a server's id. `false` if one is still there.
pub(crate) fn delete_folders(data_dir: &Path, id: &ServerId) -> bool {
    let mut gone = true;
    for folder in ["servers", "open"] {
        let path = data_dir.join(folder).join(id.as_str());
        match std::fs::remove_dir_all(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                gone = false;
                log::warn!("cannot delete a removed server's files: {error}");
            }
        }
    }
    gone
}

/// The list's entry for the server the app starts on, and those beside it.
struct Listed {
    own: Option<ServerEntry>,
    others: Vec<ServerEntry>,
}

fn other_servers(data_dir: &Path, last_server: Option<&str>) -> Listed {
    let list = ServerList::load(data_dir, last_server);
    // An entry still being removed is neither opened nor shown.
    let own = last_server
        .and_then(|url| list.entry(url))
        .filter(|entry| !entry.removing)
        .cloned();
    let others = match &own {
        Some(own) => list
            .servers
            .iter()
            .filter(|entry| !entry.removing)
            .filter(|entry| entry.id != own.id && entry.url != own.url)
            .cloned()
            .collect(),
        None => Vec::new(),
    };
    Listed { own, others }
}

pub struct Started {
    pub services: async_channel::Receiver<Services>,
    pub events: async_channel::Receiver<CoreEvent>,
}

/// Starts building on a thread of its own. The events channel exists at once, so nothing core says
/// while starting is lost.
pub struct StartOptions {
    pub secrets: Arc<dyn SecretStore>,
    pub clock: Arc<dyn Clock>,
    pub data_dir: PathBuf,
    /// Where replays recorded on this computer go.
    pub cache_dir: PathBuf,
    pub audio: Option<Arc<dyn AudioIo>>,
    pub heartbeat: Duration,
    /// Cameras and screens: `None` for the platform's, or the rig's fakes.
    pub video_sources: Option<Arc<dyn VideoSources>>,
    /// The screen list for our picker: `None` for the platform's.
    pub screen_capture: Option<Arc<dyn ScreenCapture>>,
    /// A screen share's system sound: `None` for the platform's, or the rig's tone.
    pub system_audio: Option<Arc<dyn SystemAudioCapture>>,
}

pub fn start(options: StartOptions, activity: Arc<Activity>) -> Started {
    let StartOptions {
        secrets,
        clock,
        data_dir,
        audio,
        heartbeat,
        video_sources,
        screen_capture,
        system_audio,
        cache_dir,
    } = options;
    let (events_sender, events) = async_channel::unbounded();
    let (services_sender, services) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("semaphore-start".into())
        .spawn(move || {
            semaphore_net::install_crypto_provider();
            let runtime = net_runtime();
            // Diagnostics reports (`ReportJoinFailureDto.appVersion`) carry what `--version` says.
            let shared = Shared::new(
                runtime.handle().clone(),
                clock,
                secrets,
                ClientInfo::desktop(),
                crate::version().to_owned(),
                servers::legacy_address(&data_dir).as_deref(),
            )
            .with_data_dir(data_dir.clone());
            // Its own runtime: the SDK spawns on whatever runtime it was entered from.
            let mut engine_options = EngineOptions::default();
            if let Some(audio) = audio {
                engine_options.audio_io = audio;
            }
            let audio = engine_options.audio_io.clone();
            if let Some(sources) = video_sources {
                engine_options.video_sources = sources;
            }
            // Soundboard sounds the engine doesn't decode itself (MP3, AAC, Vorbis): the player's
            // decoder, in a build with it.
            engine_options.sound_decoder = crate::player::sound_decoder();
            // A screen share carries the system's audio: everything but our own call.
            engine_options.system_audio =
                system_audio.or_else(|| semaphore_sysaudio::platform_capture().map(Arc::from));
            let screens: Arc<dyn ScreenCapture> =
                screen_capture.unwrap_or_else(|| Arc::new(DesktopScreenCapture));
            let engine = Arc::new(LiveKitEngine::new(engine_options));
            // Every core of the app goes through one call slot to the engine.
            let slot = CallSlot::new(engine.clone());
            let frames = voice::wire(&engine, &slot, &runtime, heartbeat, activity.clone());
            let handle = runtime.handle().clone();
            let net = Net::new(runtime);
            let builder = Arc::new(Builder {
                shared,
                slot: slot.clone(),
                engine: engine.clone(),
                frames,
                screens,
                audio,
                data_dir: data_dir.clone(),
                activity: activity.clone(),
                net,
                handle: handle.clone(),
                replays: Default::default(),
            });
            // Removals an earlier run didn't finish.
            let removing = finish_removals(&data_dir, &builder);
            let last_server = read_last_server(&data_dir);
            let listed = other_servers(&data_dir, last_server.as_deref());
            // Reads the device id and the last server's refresh token in one wait on the store.
            // With other servers beside it, the one the app starts on is pinned to its address
            // like them: no core may move to a server another one holds the token of.
            let (at, own) = match &listed.own {
                Some(entry) if !listed.others.is_empty() => {
                    (ServerAt::Listed(entry), Some(entry.url.clone()))
                }
                _ => (
                    ServerAt::Movable {
                        last_server: last_server.as_deref(),
                    },
                    last_server.clone(),
                ),
            };
            let mut services = builder
                .build(at, events_sender, own)
                .expect("nothing else is open yet");
            for entry in listed.others {
                let (sender, events) = async_channel::unbounded();
                match builder.build(ServerAt::Listed(&entry), sender, Some(entry.url.clone())) {
                    Ok(services_of) => services.others.push(Other {
                        entry,
                        services: services_of,
                        events,
                    }),
                    // Two accounts on one address: one token is stored for it.
                    Err(error) => {
                        log::warn!("a second account on one server isn't opened: {error}")
                    }
                }
            }
            services.removed = removing;
            if crate::local_replays::switched_on() {
                let replays =
                    LocalReplays::new(engine.clone(), &cache_dir, handle.clone(), activity.clone());
                services.record_replays(replays);
            } else {
                // What was recorded while the switch was on doesn't stay.
                handle.spawn_blocking(move || crate::local_replays::sweep_left(&cache_dir));
            }
            if services_sender.send_blocking(services).is_err() {
                log::warn!("the app went away while it was starting");
            }
            activity.bump();
        })
        .expect("the OS starts a thread");
    Started { services, events }
}

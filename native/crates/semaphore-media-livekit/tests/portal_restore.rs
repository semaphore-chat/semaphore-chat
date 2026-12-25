//! "Same as last time" on Wayland (#1034), through libwebrtc's own portal and PipeWire code: a fake
//! ScreenCast portal on a private session bus, which files its restore tokens by the caller's bus
//! name and honours each once, as xdg-desktop-portal does with transient ones.
//!
//! `scripts/capture-probe.sh` runs it, with a PipeWire of its own and the screen node the portal
//! hands out. Without that script's `SEMAPHORE_PORTAL_TEST_NODE` it does nothing, so it can't reach
//! a desktop's own bus or portal. One test function: the bus address is process-wide.
#![cfg(target_os = "linux")]

use semaphore_core::model::{ScreenShareRequest, ShareResolution};
use semaphore_core::platform::{LAST_SYSTEM_PICK, ScreenCapture as _};
use semaphore_media_livekit::{
    Capturing, DesktopScreenCapture, Ended, PlatformVideoSources, VideoSources as _,
};
use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use zbus::message::Header;
use zbus::object_server::ResponseDispatchNotifier;
use zbus::zvariant::{OwnedFd, OwnedObjectPath, OwnedValue, Value};

const PATIENCE: Duration = Duration::from_secs(10);
const DESKTOP: &str = "/org/freedesktop/portal/desktop";
/// No such PipeWire node: a stream that never has a frame.
const NO_NODE: u32 = 999_999;

/// What the user does in the portal's picker.
#[derive(Debug, Clone, Copy, PartialEq)]
enum User {
    Picks,
    PicksIdle,
    PicksUnrestorable,
    Cancels,
}

struct State {
    node: u32,
    user: User,
    dialogs: u32,
    /// Bus names, one for each share that got as far as starting.
    senders: Vec<String>,
    /// Token to the bus name it was given to.
    tokens: HashMap<String, String>,
    /// The token the current share sent, if it was good.
    restoring: bool,
    persist_mode: u32,
    next: u32,
    /// PipeWire connections handed out: the portal's last step.
    opened: u32,
}

struct Portal(Arc<Mutex<State>>);

type Options = HashMap<String, OwnedValue>;
type Reply = ResponseDispatchNotifier<OwnedObjectPath>;

fn string(options: &Options, key: &str) -> Option<String> {
    options
        .get(key)
        .and_then(|value| String::try_from(value.clone()).ok())
}

/// The request's path, with its `Response` signal sent once the caller has that path.
fn respond(
    connection: &zbus::Connection,
    sender: &str,
    options: &Options,
    code: u32,
    results: HashMap<&'static str, Value<'static>>,
) -> Reply {
    let name = sender.trim_start_matches(':').replace('.', "_");
    let token = string(options, "handle_token").expect("a handle token");
    let path = OwnedObjectPath::try_from(format!("{DESKTOP}/request/{name}/{token}")).unwrap();
    let (reply, sent) = ResponseDispatchNotifier::new(path.clone());
    let (to, bus) = (sender.to_owned(), connection.clone());
    connection
        .executor()
        .spawn(
            async move {
                sent.await;
                bus.emit_signal(
                    Some(to.as_str()),
                    &path,
                    "org.freedesktop.portal.Request",
                    "Response",
                    &(code, results),
                )
                .await
                .expect("the response is sent");
            },
            "response",
        )
        .detach();
    reply
}

#[zbus::interface(name = "org.freedesktop.portal.ScreenCast")]
impl Portal {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        4
    }

    #[zbus(property)]
    fn available_source_types(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        7
    }

    fn create_session(
        &self,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> Reply {
        let sender = header.sender().unwrap().to_string();
        let session = format!(
            "{DESKTOP}/session/{}/{}",
            sender.trim_start_matches(':').replace('.', "_"),
            string(&options, "session_handle_token").expect("a session token"),
        );
        let results = HashMap::from([("session_handle", Value::from(session))]);
        respond(connection, &sender, &options, 0, results)
    }

    fn select_sources(
        &self,
        _session: OwnedObjectPath,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> Reply {
        let sender = header.sender().unwrap().to_string();
        let mut state = self.0.lock().unwrap();
        state.persist_mode = options
            .get("persist_mode")
            .map_or(0, |mode| u32::try_from(mode).unwrap());
        // Spent by asking, and only good for the connection it was given to.
        let owner = string(&options, "restore_token").and_then(|token| state.tokens.remove(&token));
        state.restoring = owner.as_ref() == Some(&sender);
        drop(state);
        respond(connection, &sender, &options, 0, HashMap::new())
    }

    fn start(
        &self,
        _session: OwnedObjectPath,
        _parent: String,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> Reply {
        let sender = header.sender().unwrap().to_string();
        let mut state = self.0.lock().unwrap();
        state.senders.push(sender.clone());
        if !state.restoring {
            state.dialogs += 1;
            if state.user == User::Cancels {
                return respond(connection, &sender, &options, 1, HashMap::new());
            }
        }
        let node = if state.user == User::PicksIdle {
            NO_NODE
        } else {
            state.node
        };
        let stream: HashMap<String, Value<'static>> =
            HashMap::from([("source_type".to_owned(), Value::from(1u32))]);
        let mut results = HashMap::from([("streams", Value::from(vec![(node, stream)]))]);
        if state.user != User::PicksUnrestorable {
            assert_eq!(state.persist_mode, 1, "a token for this run only");
            state.next += 1;
            let token = format!("token-{}", state.next);
            state.tokens.insert(token.clone(), sender.clone());
            results.insert("restore_token", Value::from(token));
        }
        drop(state);
        respond(connection, &sender, &options, 0, results)
    }

    fn open_pipe_wire_remote(&self, _session: OwnedObjectPath, _options: Options) -> OwnedFd {
        self.0.lock().unwrap().opened += 1;
        let dir = std::env::var("XDG_RUNTIME_DIR").unwrap();
        let socket = UnixStream::connect(Path::new(&dir).join("pipewire-0")).unwrap();
        std::os::fd::OwnedFd::from(socket).into()
    }
}

/// A session bus at the address the environment names, and the portal on it.
struct Desktop {
    daemon: Child,
    _portal: Option<zbus::blocking::Connection>,
}

impl Desktop {
    fn start(address: &str, state: &Arc<Mutex<State>>) -> Self {
        let socket = address.strip_prefix("unix:path=").expect("a socket path");
        // Never a bus that was there already.
        assert!(!Path::new(socket).exists(), "{socket} is in use");
        let daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile"])
            .arg(format!("--address={address}"))
            .spawn()
            .expect("dbus-daemon runs");
        let mut desktop = Self {
            daemon,
            _portal: None,
        };
        until("the bus", || UnixStream::connect(socket).is_ok());
        desktop._portal = Some(
            zbus::blocking::connection::Builder::address(address)
                .unwrap()
                .serve_at(DESKTOP, Portal(state.clone()))
                .unwrap()
                .name("org.freedesktop.portal.Desktop")
                .unwrap()
                .build()
                .expect("the portal is on the bus"),
        );
        desktop
    }

    fn die(mut self) {
        self.daemon.kill().unwrap();
        self.daemon.wait().unwrap();
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
        let _ = std::fs::remove_file(address.strip_prefix("unix:path=").unwrap());
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// Polls `check` until it holds.
fn until(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Share {
    capturing: Option<Capturing>,
    frames: Arc<AtomicUsize>,
    ended: mpsc::Receiver<Ended>,
}

impl Share {
    fn start(again: bool) -> Self {
        let request = ScreenShareRequest {
            source_id: again.then(|| LAST_SYSTEM_PICK.to_owned()),
            resolution: ShareResolution::P720,
            fps: 30,
            audio: false,
        };
        let frames = Arc::new(AtomicUsize::new(0));
        let (ended_tx, ended) = mpsc::channel();
        let seen = frames.clone();
        let source = PlatformVideoSources.screen(&request).expect("a source");
        let capturing = source
            .start(
                Box::new(move |_| {
                    seen.fetch_add(1, Ordering::Relaxed);
                }),
                Box::new(move |why| {
                    let _ = ended_tx.send(why);
                }),
            )
            .expect("it starts");
        Self {
            capturing: Some(capturing),
            frames,
            ended,
        }
    }

    fn until_frames(self) -> Self {
        // More than one: the choice is settled in the tick that delivered the first.
        until("frames", || self.frames.load(Ordering::Relaxed) > 2);
        self
    }

    fn stop(mut self) {
        drop(self.capturing.take());
    }
}

#[test]
fn the_last_choice_is_restored_while_the_app_runs() {
    let Some(node) = std::env::var("SEMAPHORE_PORTAL_TEST_NODE")
        .ok()
        .and_then(|node| node.parse().ok())
    else {
        eprintln!("skipped: scripts/capture-probe.sh runs this");
        return;
    };
    semaphore_media_livekit::pipewire_stubs::ensure().expect("libpipewire");
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").expect("a private bus address");
    let state = Arc::new(Mutex::new(State {
        node,
        user: User::Picks,
        dialogs: 0,
        senders: Vec::new(),
        tokens: HashMap::new(),
        restoring: false,
        persist_mode: 0,
        next: 0,
        opened: 0,
    }));
    let desktop = Desktop::start(&address, &state);
    let user = |user| state.lock().unwrap().user = user;
    let dialogs = || state.lock().unwrap().dialogs;
    let opened = || state.lock().unwrap().opened;
    let can_repeat = || DesktopScreenCapture.can_repeat();
    let share = |again| Share::start(again).until_frames().stop();

    assert!(!can_repeat());
    share(false);
    assert_eq!(dialogs(), 1);
    for _ in 0..3 {
        assert!(can_repeat());
        share(true);
    }
    assert_eq!(dialogs(), 1, "restored without asking");
    let senders = state.lock().unwrap().senders.clone();
    assert!(senders.iter().all(|s| *s == senders[0]), "{senders:?}");
    println!("restored 3 times, all as {}", senders[0]);

    // The portal forgot: it asks, and the new choice is the one restored next.
    state.lock().unwrap().tokens.clear();
    share(true);
    assert_eq!(dialogs(), 2);
    assert!(can_repeat());
    share(true);
    assert_eq!(dialogs(), 2, "the new token, not the dead one");
    println!("a stale token was replaced");

    // It forgot, and gives no token this time: nothing left to offer.
    state.lock().unwrap().tokens.clear();
    user(User::PicksUnrestorable);
    share(true);
    assert_eq!(dialogs(), 3);
    assert!(!can_repeat());

    // Closing the picker isn't a choice.
    user(User::Picks);
    share(false);
    user(User::Cancels);
    let cancelled = Share::start(false);
    assert_eq!(cancelled.ended.recv_timeout(PATIENCE), Ok(Ended::Cancelled));
    cancelled.stop();
    assert!(can_repeat());
    share(true);
    assert_eq!(dialogs(), 5);

    // Something else that never showed a frame is one. The connection to PipeWire is asked for after
    // the app has heard the choice.
    user(User::PicksIdle);
    let before = opened();
    let idle = Share::start(false);
    until("the idle pick", || opened() > before);
    assert_eq!(idle.frames.load(Ordering::Relaxed), 0);
    idle.stop();
    assert!(!can_repeat());
    println!("an idle choice dropped the old one");

    // Losing the bus doesn't end the app (GDBus's default for a shared connection), and the next
    // share says so rather than hang.
    user(User::Picks);
    let running = Share::start(false).until_frames();
    desktop.die();
    running.stop();
    let refused = Share::start(true);
    assert_eq!(refused.ended.recv_timeout(PATIENCE), Ok(Ended::Cancelled));
    refused.stop();
    // Back, it's connected to again.
    let _desktop = Desktop::start(&address, &state);
    share(false);
    share(true);
    println!("survived losing the bus");
}

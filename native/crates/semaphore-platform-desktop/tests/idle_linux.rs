//! The Linux idle probes against headless servers in the build container: never the host's
//! session. `scripts/desktop-probe.sh` sets `SEMAPHORE_IDLE_PROBE` (`wayland` under headless
//! sway, `x11` under Xvfb) and `SEMAPHORE_REQUIRE_DBUS`; anywhere else these skip without
//! connecting to anything.
#![cfg(target_os = "linux")]

use semaphore_platform_desktop::idle::linux::{IdleTime, LogindLock, Mutter, Wayland, X11};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::MOTION_NOTIFY_EVENT;
use x11rb::protocol::xtest::ConnectionExt as _;

const PATIENCE: Duration = Duration::from_secs(10);

fn under(server: &str) -> bool {
    std::env::var("SEMAPHORE_IDLE_PROBE").is_ok_and(|value| value == server)
}

/// Polls until the probe reports at least `ms`.
fn idle_reaches(probe: &mut impl IdleTime, ms: u64) {
    let deadline = Instant::now() + PATIENCE;
    while probe.idle_ms().expect("an idle time") < ms {
        assert!(Instant::now() < deadline, "never idle for {ms} ms");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Polls until the probe reports less than `ms`.
fn idle_drops_below(probe: &mut impl IdleTime, ms: u64) {
    let deadline = Instant::now() + PATIENCE;
    while probe.idle_ms().expect("an idle time") >= ms {
        assert!(Instant::now() < deadline, "input never ended the idle time");
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Input;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Input {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Input: ignore wl_seat::WlSeat);
delegate_noop!(Input: ZwlrVirtualPointerManagerV1);
delegate_noop!(Input: ZwlrVirtualPointerV1);

/// Moves a virtual pointer on `WAYLAND_DISPLAY`.
fn move_wayland_pointer() {
    let connection = Connection::connect_to_env().unwrap();
    let (globals, mut queue) = registry_queue_init::<Input>(&connection).unwrap();
    let handle = queue.handle();
    let manager: ZwlrVirtualPointerManagerV1 = globals.bind(&handle, 1..=1, ()).unwrap();
    let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=1, ()).unwrap();
    let pointer = manager.create_virtual_pointer(Some(&seat), &handle, ());
    pointer.motion(0, 5.0, 5.0);
    pointer.frame();
    queue.roundtrip(&mut Input).unwrap();
    pointer.destroy();
    queue.roundtrip(&mut Input).unwrap();
}

/// Moves the pointer on `DISPLAY` through XTEST.
fn move_x11_pointer() {
    let (connection, screen) = x11rb::connect(None).unwrap();
    let root = connection.setup().roots[screen].root;
    connection
        .xtest_fake_input(MOTION_NOTIFY_EVENT, 1, 0, root, 5, 5, 0)
        .unwrap()
        .check()
        .unwrap();
}

#[test]
fn wayland_reports_idle_once_the_compositor_says_so() {
    if !under("wayland") {
        return;
    }
    let mut probe = Wayland::connect(Duration::from_secs(1)).expect("ext-idle-notify");
    assert_eq!(probe.idle_ms(), Some(0), "not idle yet");
    idle_reaches(&mut probe, 1_000);
    move_wayland_pointer();
    idle_drops_below(&mut probe, 1);
}

#[test]
fn x11_reports_the_time_since_input() {
    if !under("x11") {
        return;
    }
    let mut probe = X11::connect().expect("MIT-SCREEN-SAVER");
    let first = probe.idle_ms().expect("an idle time");
    idle_reaches(&mut probe, first + 1_000);
    move_x11_pointer();
    idle_drops_below(&mut probe, 1_000);
}

struct Bus(Child);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn private_bus(name: &str) -> Option<(Bus, String)> {
    let dir = std::env::temp_dir().join(format!("semaphore-idle-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut child = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .arg(format!("--address=unix:path={}", dir.join("bus").display()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let mut address = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut address)
        .ok()?;
    let bus = Bus(child);
    let address = address.trim().to_owned();
    (!address.is_empty()).then_some((bus, address))
}

struct FakeMutter;

#[zbus::interface(name = "org.gnome.Mutter.IdleMonitor")]
impl FakeMutter {
    #[zbus(name = "GetIdletime")]
    fn get_idletime(&self) -> u64 {
        42_000
    }
}

struct FakeSession(Arc<AtomicBool>);

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl FakeSession {
    #[zbus(property)]
    fn locked_hint(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Takes every call and never answers.
struct SilentMutter;

#[zbus::interface(name = "org.gnome.Mutter.IdleMonitor")]
impl SilentMutter {
    #[zbus(name = "GetIdletime")]
    async fn get_idletime(&self) -> u64 {
        std::future::pending().await
    }
}

struct SilentSession;

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl SilentSession {
    #[zbus(property)]
    async fn locked_hint(&self) -> bool {
        std::future::pending().await
    }
}

/// Runs `call` on a thread of its own, and fails if it has not given up well after the 2 s limit.
fn gives_up(what: &str, call: impl FnOnce() -> bool + Send + 'static) {
    let (done, result) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(call()));
    let failed = result
        .recv_timeout(Duration::from_secs(8))
        .unwrap_or_else(|_| panic!("{what} is still waiting for an answer"));
    assert!(failed, "{what} got an answer");
}

/// The probes against services that are there and never answer.
fn silent_services_are_given_up_on() {
    let Some((_bus, address)) = private_bus("silent") else {
        return;
    };
    let connect = || zbus::connection::Builder::address(address.as_str()).unwrap();
    let _gnome = zbus::block_on(
        connect()
            .name("org.gnome.Mutter.IdleMonitor")
            .unwrap()
            .serve_at("/org/gnome/Mutter/IdleMonitor/Core", SilentMutter)
            .unwrap()
            .build(),
    )
    .unwrap();
    let _logind = zbus::block_on(
        connect()
            .name("org.freedesktop.login1")
            .unwrap()
            .serve_at("/org/freedesktop/login1/session/auto", SilentSession)
            .unwrap()
            .build(),
    )
    .unwrap();
    // SAFETY: only called by the one test in this binary that reads or writes these variables.
    unsafe {
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &address);
        std::env::set_var("DBUS_SYSTEM_BUS_ADDRESS", &address);
    }
    gives_up("GNOME's idle monitor", || Mutter::connect().is_err());
    gives_up("logind", || LogindLock::connect().is_err());
}

/// One test: the bus addresses are process-wide.
#[test]
fn gnome_and_logind_on_a_private_bus() {
    let Some((_bus, address)) = private_bus("fakes") else {
        assert!(
            std::env::var_os("SEMAPHORE_REQUIRE_DBUS").is_none(),
            "dbus-daemon did not start"
        );
        return;
    };
    silent_services_are_given_up_on();
    // SAFETY: the only test in this binary that reads or writes this variable.
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &address) };
    assert!(Mutter::connect().is_err(), "nobody there yet");

    let locked = Arc::new(AtomicBool::new(false));
    let connect = || zbus::connection::Builder::address(address.as_str()).unwrap();
    let _gnome = zbus::block_on(
        connect()
            .name("org.gnome.Mutter.IdleMonitor")
            .unwrap()
            .serve_at("/org/gnome/Mutter/IdleMonitor/Core", FakeMutter)
            .unwrap()
            .build(),
    )
    .unwrap();
    let _logind = zbus::block_on(
        connect()
            .name("org.freedesktop.login1")
            .unwrap()
            .serve_at(
                "/org/freedesktop/login1/session/auto",
                FakeSession(locked.clone()),
            )
            .unwrap()
            .build(),
    )
    .unwrap();

    assert_eq!(Mutter::connect().unwrap().idle_ms(), Some(42_000));
    let client = zbus::block_on(connect().build()).unwrap();
    let lock = LogindLock::on(client).unwrap();
    assert_eq!(lock.locked(), Some(false));
    locked.store(true, Ordering::SeqCst);
    assert_eq!(lock.locked(), Some(true));
}

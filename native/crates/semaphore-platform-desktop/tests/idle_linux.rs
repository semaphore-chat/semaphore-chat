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

#[test]
fn wayland_reports_idle_once_the_compositor_says_so() {
    if !under("wayland") {
        return;
    }
    let mut probe = Wayland::connect(Duration::from_secs(1)).expect("ext-idle-notify");
    assert_eq!(probe.idle_ms(), Some(0), "not idle yet");
    idle_reaches(&mut probe, 1_000);
}

#[test]
fn x11_reports_the_time_since_input() {
    if !under("x11") {
        return;
    }
    let mut probe = X11::connect().expect("MIT-SCREEN-SAVER");
    let first = probe.idle_ms().expect("an idle time");
    idle_reaches(&mut probe, first + 200);
}

struct Bus(Child);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn private_bus() -> Option<(Bus, String)> {
    let dir = std::env::temp_dir().join(format!("semaphore-idle-bus-{}", std::process::id()));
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

/// One test: the session bus address is process-wide.
#[test]
fn gnome_and_logind_on_a_private_bus() {
    let Some((_bus, address)) = private_bus() else {
        assert!(
            std::env::var_os("SEMAPHORE_REQUIRE_DBUS").is_none(),
            "dbus-daemon did not start"
        );
        return;
    };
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
    assert!(!lock.locked());
    locked.store(true, Ordering::SeqCst);
    assert!(lock.locked());
}

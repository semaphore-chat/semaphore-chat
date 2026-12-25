//! The Linux probes of [`super`]. Each asks one service and answers `None` or `false` when it
//! can't: the app then counts its own window.

use super::{Probe, Session, session};
use semaphore_core::platform::IdleReading;
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;
use x11rb::protocol::screensaver::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// How long without input before the Wayland compositor says so. It only says "idle for at least
/// this long" from then on, so this is what the app waits for.
const WAYLAND_AFTER: Duration =
    Duration::from_millis(semaphore_core::commands::social::IDLE_AFTER_MS);

/// Where the idle time comes from.
pub trait IdleTime: Send {
    fn idle_ms(&mut self) -> Option<u64>;
}

/// How long a D-Bus call may go unanswered.
const BUS_WITHIN: Duration = crate::keep_awake::LOGIND_WITHIN;
/// How long a source that is missing or broke is left alone.
const RETRY_EVERY: Duration = Duration::from_secs(60);

/// The session's probe: its idle time and its lock. Each is connected on the first sample.
pub fn connect() -> Option<Box<dyn Probe>> {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let session_type = std::env::var("XDG_SESSION_TYPE").ok();
    let idle = match session(
        set("WAYLAND_DISPLAY"),
        session_type.as_deref(),
        set("DISPLAY"),
    ) {
        Session::Wayland => Some(Retried::new("idle time from the compositor", wayland_idle)),
        Session::X11 => Some(Retried::new("X11 screensaver extension", || {
            X11::connect().map(|x11| Box::new(x11) as Box<dyn IdleTime>)
        })),
        Session::Unknown => {
            log::info!("the computer's idle time is unknown; idle counts this window only");
            None
        }
    };
    let lock = Retried::new("lock state from logind", LogindLock::connect);
    Some(Box::new(LinuxProbe { idle, lock }))
}

/// ext-idle-notify, or GNOME's idle monitor where the compositor has none.
fn wayland_idle() -> Result<Box<dyn IdleTime>, String> {
    let wayland = match Wayland::connect(WAYLAND_AFTER) {
        Ok(wayland) => return Ok(Box::new(wayland)),
        Err(error) => error,
    };
    match Mutter::connect() {
        Ok(mutter) => Ok(Box::new(mutter)),
        Err(mutter) => Err(format!(
            "ext-idle-notify: {wayland}; GNOME's idle monitor: {mutter}"
        )),
    }
}

/// A source that is connected when first asked, and again [`RETRY_EVERY`] after it was missing or
/// stopped answering. The failure is logged once, until it answers again.
struct Retried<T> {
    what: &'static str,
    connect: Box<dyn FnMut() -> Result<T, String> + Send>,
    source: Option<T>,
    not_before: Option<Instant>,
    failed: bool,
}

impl<T> Retried<T> {
    fn new(
        what: &'static str,
        connect: impl FnMut() -> Result<T, String> + Send + 'static,
    ) -> Self {
        Self {
            what,
            connect: Box::new(connect),
            source: None,
            not_before: None,
            failed: false,
        }
    }

    fn ask<V>(&mut self, now: Instant, ask: impl FnOnce(&mut T) -> Option<V>) -> Option<V> {
        if self.source.is_none() {
            if self.not_before.is_some_and(|at| now < at) {
                return None;
            }
            match (self.connect)() {
                Ok(source) => self.source = Some(source),
                Err(error) => {
                    self.fail(now, &error);
                    return None;
                }
            }
        }
        let answer = self.source.as_mut().and_then(ask);
        if answer.is_none() {
            self.source = None;
            self.fail(now, "it stopped answering");
        } else if std::mem::take(&mut self.failed) {
            log::info!("the {} is back", self.what);
        }
        answer
    }

    fn fail(&mut self, now: Instant, error: &str) {
        self.not_before = Some(now + RETRY_EVERY);
        if !std::mem::replace(&mut self.failed, true) {
            log::warn!("no {}, trying again every minute: {error}", self.what);
        }
    }
}

struct LinuxProbe {
    idle: Option<Retried<Box<dyn IdleTime>>>,
    lock: Retried<LogindLock>,
}

impl Probe for LinuxProbe {
    fn sample(&mut self) -> IdleReading {
        let now = Instant::now();
        IdleReading {
            idle_ms: self
                .idle
                .as_mut()
                .and_then(|idle| idle.ask(now, |idle| idle.idle_ms())),
            locked: self.lock.ask(now, |lock| lock.locked()).unwrap_or(false),
        }
    }
}

/// A bus connection whose calls give up after [`BUS_WITHIN`]: zbus has no limit of its own.
fn bus(builder: zbus::Result<zbus::connection::Builder<'_>>) -> Result<zbus::Connection, String> {
    let builder = builder
        .map_err(|e| e.to_string())?
        .method_timeout(BUS_WITHIN);
    zbus::block_on(builder.build()).map_err(|e| e.to_string())
}

// ---- Wayland: ext-idle-notify-v1. ----

#[derive(Default)]
struct Notified {
    idled_at: Option<Instant>,
}

pub struct Wayland {
    queue: EventQueue<Notified>,
    state: Notified,
    after: Duration,
}

impl Wayland {
    /// Connects to `WAYLAND_DISPLAY` and asks to be told after `after` without input.
    pub fn connect(after: Duration) -> Result<Self, String> {
        let connection = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let (globals, mut queue) =
            registry_queue_init::<Notified>(&connection).map_err(|e| e.to_string())?;
        let handle = queue.handle();
        let notifier: ExtIdleNotifierV1 = globals
            .bind(&handle, 1..=2, ())
            .map_err(|e| format!("ext_idle_notifier_v1: {e}"))?;
        let seat: wl_seat::WlSeat = globals
            .bind(&handle, 1..=1, ())
            .map_err(|e| format!("wl_seat: {e}"))?;
        let timeout = u32::try_from(after.as_millis()).unwrap_or(u32::MAX);
        if wayland_client::Proxy::version(&notifier) >= 2 {
            notifier.get_input_idle_notification(timeout, &seat, &handle, ());
        } else {
            notifier.get_idle_notification(timeout, &seat, &handle, ());
        }
        let mut state = Notified::default();
        queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        Ok(Self {
            queue,
            state,
            after,
        })
    }
}

impl IdleTime for Wayland {
    /// 0 until the compositor says idle, then at least `after`.
    fn idle_ms(&mut self) -> Option<u64> {
        // Reads what the compositor sent since last time.
        self.queue.roundtrip(&mut self.state).ok()?;
        let idle = self
            .state
            .idled_at
            .map_or(Duration::ZERO, |at| self.after + at.elapsed());
        Some(idle.as_millis() as u64)
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for Notified {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => state.idled_at = Some(Instant::now()),
            ext_idle_notification_v1::Event::Resumed => state.idled_at = None,
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Notified {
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

delegate_noop!(Notified: ignore wl_seat::WlSeat);
delegate_noop!(Notified: ExtIdleNotifierV1);

// ---- X11: MIT-SCREEN-SAVER. ----

pub struct X11 {
    connection: RustConnection,
    root: u32,
}

impl X11 {
    /// Connects to `DISPLAY`.
    pub fn connect() -> Result<Self, String> {
        let (connection, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let root = x11rb::connection::Connection::setup(&connection).roots[screen].root;
        let mut x11 = Self { connection, root };
        x11.idle_ms().ok_or("no MIT-SCREEN-SAVER extension")?;
        Ok(x11)
    }
}

impl IdleTime for X11 {
    fn idle_ms(&mut self) -> Option<u64> {
        let info = self.connection.screensaver_query_info(self.root).ok()?;
        Some(u64::from(info.reply().ok()?.ms_since_user_input))
    }
}

// ---- GNOME: org.gnome.Mutter.IdleMonitor. ----

pub struct Mutter {
    bus: zbus::Connection,
}

impl Mutter {
    /// On the session bus.
    pub fn connect() -> Result<Self, String> {
        let bus = bus(zbus::connection::Builder::session())?;
        let mut mutter = Self { bus };
        mutter.idle_ms().ok_or("no org.gnome.Mutter.IdleMonitor")?;
        Ok(mutter)
    }
}

impl IdleTime for Mutter {
    fn idle_ms(&mut self) -> Option<u64> {
        zbus::block_on(async {
            let reply = self
                .bus
                .call_method(
                    Some("org.gnome.Mutter.IdleMonitor"),
                    "/org/gnome/Mutter/IdleMonitor/Core",
                    Some("org.gnome.Mutter.IdleMonitor"),
                    "GetIdletime",
                    &(),
                )
                .await?;
            reply.body().deserialize::<u64>()
        })
        .ok()
    }
}

// ---- logind's LockedHint. ----

pub struct LogindLock {
    bus: zbus::Connection,
}

impl LogindLock {
    /// On the system bus.
    pub fn connect() -> Result<Self, String> {
        Self::on(bus(zbus::connection::Builder::system())?)
    }

    /// On `bus`: tests have their own.
    pub fn on(bus: zbus::Connection) -> Result<Self, String> {
        let lock = Self { bus };
        lock.hint().map_err(|e| e.to_string())?;
        Ok(lock)
    }

    /// `auto` is the caller's session, or for an app started by the user's service manager, the
    /// user's graphical one.
    fn hint(&self) -> zbus::Result<bool> {
        zbus::block_on(async {
            let reply = self
                .bus
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1/session/auto",
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.freedesktop.login1.Session", "LockedHint"),
                )
                .await?;
            let value: zbus::zvariant::OwnedValue = reply.body().deserialize()?;
            Ok(bool::try_from(value)?)
        })
    }

    /// `None` when logind can't say.
    pub fn locked(&self) -> Option<bool> {
        self.hint().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_missing_or_broken_source_is_tried_again_after_a_minute() {
        let connects = Arc::new(AtomicUsize::new(0));
        let count = connects.clone();
        // The first attempt finds nothing there.
        let mut source = Retried::new("fake", move || match count.fetch_add(1, Ordering::SeqCst) {
            0 => Err("not there".to_owned()),
            attempt => Ok(attempt),
        });
        let connects = || connects.load(Ordering::SeqCst);
        let answer = |source: &mut usize| Some(*source);
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);

        assert_eq!(source.ask(at(0), answer), None);
        assert_eq!(source.ask(at(59), answer), None);
        assert_eq!(connects(), 1, "not before a minute is up");
        assert_eq!(source.ask(at(60), answer), Some(1));
        assert_eq!(source.ask(at(65), answer), Some(1), "the same connection");

        // It breaks: dropped, left alone for a minute, then connected anew.
        assert_eq!(source.ask(at(70), |_| None::<usize>), None);
        assert_eq!(source.ask(at(129), answer), None);
        assert_eq!(connects(), 2);
        assert_eq!(source.ask(at(130), answer), Some(2));
    }
}

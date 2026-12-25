//! How long the whole computer has been idle, and whether its screen is locked
//! ([`SystemIdle`]), for idle presence: someone using another program is not idle. Only those two
//! facts are read, never what was typed or which program is in use.
//!
//! - **Wayland:** `ext-idle-notify-v1`, on a connection of this module's own (the input-only
//!   notification where offered, so a playing video doesn't count as someone there). GNOME has no
//!   such protocol: its `org.gnome.Mutter.IdleMonitor` on the session bus. Never X11's answer,
//!   which under XWayland only knows about X windows.
//! - **X11:** the MIT-SCREEN-SAVER extension.
//! - **Lock (Linux):** logind's `LockedHint` for the session. Not every screen locker sets it.
//! - **Windows:** `GetLastInputInfo`, and the session's lock flag from
//!   `WTSQuerySessionInformationW`.
//! - **Anything else, or nothing of the above:** nothing to report, and the app counts only its
//!   own window.
//!
//! [`SystemIdle::read`] never blocks. A thread of this module's own samples every
//! [`SAMPLE_EVERY`] (on Linux, zbus with async-io, never on a Tokio worker); a sample older than
//! [`STALE_AFTER`] is not used, so a hung bus or compositor can't keep anyone "active". On Linux
//! a D-Bus call that goes unanswered is given up after 2 s, and a source that is missing or breaks
//! is tried again every minute.

use semaphore_core::platform::{IdleReading, SystemIdle};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the computer is asked.
pub const SAMPLE_EVERY: Duration = Duration::from_secs(5);
/// A sample older than this is not used.
pub const STALE_AFTER: Duration = Duration::from_secs(30);

/// One way of asking the computer. Called on the sampler's thread only.
pub trait Probe: Send {
    fn sample(&mut self) -> IdleReading;
}

/// Samples a [`Probe`] on a thread and keeps the latest answer. The thread ends when this drops.
pub struct Sampled {
    latest: Arc<Mutex<Option<(IdleReading, Instant)>>>,
    _stop: mpsc::Sender<()>,
}

impl Sampled {
    /// `connect` runs on the sampler's thread; `None` when there is nothing to ask.
    pub fn start(
        connect: impl FnOnce() -> Option<Box<dyn Probe>> + Send + 'static,
        every: Duration,
    ) -> Self {
        let latest = Arc::new(Mutex::new(None));
        let (stop, stopped) = mpsc::channel::<()>();
        let out = latest.clone();
        let spawned = std::thread::Builder::new()
            .name("semaphore-idle".into())
            .spawn(move || {
                let Some(mut probe) = connect() else {
                    return;
                };
                loop {
                    let reading = probe.sample();
                    *out.lock().unwrap_or_else(|p| p.into_inner()) =
                        Some((reading, Instant::now()));
                    // A sampling interval, ended early when the owner goes.
                    if stopped.recv_timeout(every) != Err(mpsc::RecvTimeoutError::Timeout) {
                        return;
                    }
                }
            });
        if let Err(error) = spawned {
            log::warn!("cannot start the idle thread: {error}");
        }
        Self {
            latest,
            _stop: stop,
        }
    }
}

impl SystemIdle for Sampled {
    fn read(&self) -> Option<IdleReading> {
        let latest = *self.latest.lock().unwrap_or_else(|p| p.into_inner());
        latest
            .filter(|(_, at)| at.elapsed() < STALE_AFTER)
            .map(|(reading, _)| reading)
    }
}

/// This computer's [`SystemIdle`].
pub struct DesktopIdle {
    #[cfg(any(target_os = "linux", windows))]
    sampled: Sampled,
}

impl Default for DesktopIdle {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopIdle {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            sampled: Sampled::start(linux::connect, SAMPLE_EVERY),
            #[cfg(windows)]
            sampled: Sampled::start(windows::connect, SAMPLE_EVERY),
        }
    }
}

impl SystemIdle for DesktopIdle {
    fn read(&self) -> Option<IdleReading> {
        #[cfg(any(target_os = "linux", windows))]
        return self.sampled.read();
        #[cfg(not(any(target_os = "linux", windows)))]
        None
    }
}

/// Which display system the session runs, from its environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Wayland,
    X11,
    Unknown,
}

/// Wayland wins over X11: a Wayland session has `DISPLAY` too (XWayland), whose idle time would be
/// wrong.
pub fn session(wayland_display: bool, session_type: Option<&str>, x_display: bool) -> Session {
    if wayland_display || session_type == Some("wayland") {
        Session::Wayland
    } else if x_display {
        Session::X11
    } else {
        Session::Unknown
    }
}

/// Milliseconds since `last`, both from `GetTickCount`, which wraps every 49.7 days. `last` can be
/// slightly ahead of `now` (injected input carries its own tick count), so a difference above
/// `i32::MAX` counts as 0.
pub fn ticks_since(now: u32, last: u32) -> u64 {
    let since = now.wrapping_sub(last);
    if since > i32::MAX as u32 {
        0
    } else {
        u64::from(since)
    }
}

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(windows)]
mod windows {
    use super::{Probe, ticks_since};
    use semaphore_core::platform::IdleReading;
    use windows_sys::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory,
        WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
    };
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    /// Asked on the sampler's thread: the lock query goes to the Remote Desktop service, which
    /// can be slow to answer.
    struct WindowsProbe;

    impl Probe for WindowsProbe {
        fn sample(&mut self) -> IdleReading {
            IdleReading {
                idle_ms: idle_ms(),
                locked: locked(),
            }
        }
    }

    pub fn connect() -> Option<Box<dyn Probe>> {
        Some(Box::new(WindowsProbe))
    }

    fn idle_ms() -> Option<u64> {
        let mut last = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: `last` is a valid struct with its size set, for the call to fill in.
        if unsafe { GetLastInputInfo(&mut last) } == 0 {
            return None;
        }
        // SAFETY: no arguments, no state.
        Some(ticks_since(unsafe { GetTickCount() }, last.dwTime))
    }

    /// Unknown reads as unlocked.
    fn locked() -> bool {
        let mut buffer = std::ptr::null_mut();
        let mut bytes = 0;
        // SAFETY: the out pointers are valid; on success the buffer is freed below.
        let read = unsafe {
            WTSQuerySessionInformationW(
                WTS_CURRENT_SERVER_HANDLE,
                WTS_CURRENT_SESSION,
                WTSSessionInfoEx,
                &mut buffer,
                &mut bytes,
            )
        };
        if read == 0 || buffer.is_null() {
            return false;
        }
        let locked = bytes as usize >= size_of::<WTSINFOEXW>() && {
            // SAFETY: for `WTSSessionInfoEx` the buffer is a `WTSINFOEXW`, and it is that big.
            let info = unsafe { &*buffer.cast::<WTSINFOEXW>() };
            // SAFETY: level 1 is the union's only member.
            info.Level == 1
                && unsafe { info.Data.WTSInfoExLevel1.SessionFlags } as u32 == WTS_SESSIONSTATE_LOCK
        };
        // SAFETY: the buffer came from the query above.
        unsafe { WTSFreeMemory(buffer.cast()) };
        locked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wayland_session_is_never_asked_through_xwayland() {
        assert_eq!(session(true, None, true), Session::Wayland);
        assert_eq!(session(false, Some("wayland"), true), Session::Wayland);
        assert_eq!(session(false, Some("x11"), true), Session::X11);
        assert_eq!(session(false, None, true), Session::X11);
        assert_eq!(session(false, Some("tty"), false), Session::Unknown);
    }

    #[test]
    fn the_windows_tick_count_may_wrap() {
        assert_eq!(ticks_since(5_000, 2_000), 3_000);
        assert_eq!(ticks_since(1_000, u32::MAX - 999), 2_000);
    }

    #[test]
    fn input_ticked_ahead_of_the_clock_is_not_49_days_idle() {
        assert_eq!(ticks_since(2_000, 2_001), 0);
        assert_eq!(ticks_since(u32::MAX, 500), 0);
        assert_eq!(ticks_since(i32::MAX as u32, 0), i32::MAX as u64);
    }

    struct Fake(Arc<Mutex<IdleReading>>);

    impl Probe for Fake {
        fn sample(&mut self) -> IdleReading {
            *self.0.lock().unwrap()
        }
    }

    fn until(mut check: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !check() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::yield_now();
        }
    }

    #[test]
    fn the_latest_sample_is_read_without_asking_again() {
        let now = Arc::new(Mutex::new(IdleReading {
            idle_ms: Some(0),
            locked: false,
        }));
        let probe = Fake(now.clone());
        let sampled = Sampled::start(
            move || Some(Box::new(probe) as Box<dyn Probe>),
            Duration::from_millis(1),
        );
        until(|| sampled.read().is_some_and(|r| r.idle_ms == Some(0)));
        now.lock().unwrap().locked = true;
        until(|| sampled.read().is_some_and(|r| r.locked));
    }

    #[test]
    fn nothing_to_ask_reads_as_nothing() {
        let (done, connected) = mpsc::channel();
        let sampled = Sampled::start(
            move || {
                done.send(()).unwrap();
                None
            },
            Duration::from_millis(1),
        );
        connected.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(sampled.read(), None);
    }

    #[test]
    fn an_old_sample_is_not_used() {
        let reading = IdleReading {
            idle_ms: Some(0),
            locked: false,
        };
        let Some(old) = Instant::now().checked_sub(STALE_AFTER) else {
            return;
        };
        let sampled = Sampled {
            latest: Arc::new(Mutex::new(Some((reading, old)))),
            _stop: mpsc::channel().0,
        };
        assert_eq!(sampled.read(), None);
    }
}

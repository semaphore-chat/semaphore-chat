//! Giving memory back to the OS at quiet moments.
//!
//! - **At startup** ([`tune_process`]): transparent huge pages off, and glibc's arenas capped
//!   (`semaphore_ui::messages::tune_allocator`), before any thread allocates.
//! - **When things go quiet** ([`trim_soon`]): a call ended, or the window went to the tray. glibc
//!   keeps what a thread freed in that thread's arena; `malloc_trim` hands the free pages back.
//! - **After a minute with nothing from core** ([`trim_when_idle`]): once per quiet spell.
//!
//! The footprint numbers behind each are in #1085, the PR that added this.

use crate::runtime::Activity;
use gpui_kit::App;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long core must say nothing before an idle trim.
pub const IDLE_TRIM_AFTER: Duration = Duration::from_secs(60);
/// How often the idle trimmer looks at the activity counter: the trim comes 60 to 75 s into a
/// quiet spell.
const IDLE_LOOK_EVERY: Duration = Duration::from_secs(15);
/// How long after a call ends or the window hides: what they let go is dropped by then.
pub const TRIM_DELAY: Duration = Duration::from_secs(2);

/// The process-wide settings. `main` calls this first, before GPUI starts its threads.
pub fn tune_process() {
    if !semaphore_platform_desktop::memory::disable_transparent_huge_pages()
        && cfg!(target_os = "linux")
    {
        log::info!("transparent huge pages stay as the system has them");
    }
    semaphore_ui::messages::tune_allocator();
}

/// Hands freed memory back now, on the calling thread. A few milliseconds.
pub fn trim() {
    let started = Instant::now();
    let released = semaphore_ui::messages::trim_allocator();
    // Where the trim is a no-op (not Linux, or not glibc) there is nothing worth a line in the log.
    let level = if cfg!(all(target_os = "linux", target_env = "gnu")) {
        log::Level::Info
    } else {
        log::Level::Debug
    };
    log::log!(
        level,
        "allocator trim: released {released} in {:?}",
        started.elapsed()
    );
}

/// Trims on a background thread after [`TRIM_DELAY`].
pub fn trim_soon(cx: &App) {
    let executor = cx.background_executor().clone();
    executor
        .clone()
        .spawn(async move {
            executor.timer(TRIM_DELAY).await;
            trim();
        })
        .detach();
}

/// What [`trim_when_idle`] does with each look at the activity counter.
#[derive(Debug, Default)]
pub struct IdleTrim {
    /// The count last seen, and when it was first seen.
    since: Option<(u64, Instant)>,
    /// The quiet spell already trimmed, by its count.
    trimmed: Option<u64>,
}

impl IdleTrim {
    /// The counter as it reads at `now`. True once it has held still for [`IDLE_TRIM_AFTER`],
    /// and only once per quiet spell. A live call is never quiet: the minute starts over when it
    /// ends (the after-call trim covers what it held).
    pub fn should_trim(&mut self, count: u64, in_call: bool, now: Instant) -> bool {
        if in_call {
            self.since = None;
            return false;
        }
        let since = match self.since {
            Some((seen, since)) if seen == count => since,
            _ => {
                self.since = Some((count, now));
                return false;
            }
        };
        if now.duration_since(since) >= IDLE_TRIM_AFTER && self.trimmed != Some(count) {
            self.trimmed = Some(count);
            return true;
        }
        false
    }
}

/// Looks at core's activity counter every [`IDLE_LOOK_EVERY`], and trims once it hasn't moved
/// for [`IDLE_TRIM_AFTER`]. Then not again until something happens and goes quiet again.
pub fn trim_when_idle(activity: Arc<Activity>, in_call: Arc<AtomicBool>, cx: &App) {
    let executor = cx.background_executor().clone();
    executor
        .clone()
        .spawn(async move {
            let mut idle = IdleTrim::default();
            loop {
                if idle.should_trim(
                    activity.current(),
                    in_call.load(Ordering::Relaxed),
                    Instant::now(),
                ) {
                    trim();
                }
                executor.timer(IDLE_LOOK_EVERY).await;
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_trim_waits_for_a_whole_quiet_minute_and_happens_once() {
        let mut idle = IdleTrim::default();
        let t0 = Instant::now();
        let at = |seconds: u64| t0 + Duration::from_secs(seconds);
        // The first look only notes the counter.
        assert!(!idle.should_trim(5, false, at(0)));
        assert!(!idle.should_trim(5, false, at(45)));
        // Still for a minute: trim.
        assert!(idle.should_trim(5, false, at(60)));
        // Still quiet: already trimmed this spell.
        assert!(!idle.should_trim(5, false, at(75)));
        assert!(!idle.should_trim(5, false, at(600)));
        // Activity restarts the minute.
        assert!(!idle.should_trim(9, false, at(615)));
        assert!(!idle.should_trim(9, false, at(660)));
        assert!(idle.should_trim(9, false, at(675)));
    }

    #[test]
    fn a_live_call_holds_the_idle_trim_off_and_restarts_the_minute() {
        let mut idle = IdleTrim::default();
        let t0 = Instant::now();
        let at = |seconds: u64| t0 + Duration::from_secs(seconds);
        assert!(!idle.should_trim(5, false, at(0)));
        // In a call for ten minutes with a still counter: no trim.
        assert!(!idle.should_trim(5, true, at(60)));
        assert!(!idle.should_trim(5, true, at(600)));
        // The call ends: a whole quiet minute from here.
        assert!(!idle.should_trim(5, false, at(615)));
        assert!(!idle.should_trim(5, false, at(660)));
        assert!(idle.should_trim(5, false, at(675)));
    }

    #[test]
    fn a_busy_session_never_trims() {
        let mut idle = IdleTrim::default();
        let t0 = Instant::now();
        for look in 0..20 {
            assert!(!idle.should_trim(look, false, t0 + Duration::from_secs(look * 15)));
        }
    }
}

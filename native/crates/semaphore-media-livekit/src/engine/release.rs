//! Freeing what a call used once it is over: LiveKit's WebRTC runtime and the allocator's memory.

use super::*;

/// How long after a call ends the engine keeps watching for the WebRTC runtime to go. Past a
/// lost room's background close, it goes within a second.
const RELEASE_WATCH: Duration = Duration::from_secs(120);

/// How often it looks.
const RELEASE_POLL: Duration = Duration::from_secs(1);

/// Hands what the call freed back to the OS: glibc keeps a thread's freed memory in its arena, and
/// a call's WebRTC threads are gone by now. A few milliseconds. Whether there was a trim to do
/// (glibc only).
fn trim_allocator() -> bool {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: `malloc_trim` takes each arena's lock itself and only releases free pages.
        let released = unsafe { libc::malloc_trim(0) } == 1;
        log::info!("allocator trim after a call: released {released}");
        true
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    false
}

impl Inner {
    pub(super) fn webrtc_alive(&self) -> bool {
        lock(&self.webrtc).strong_count() > 0
    }

    /// After `call` ended: waits for the WebRTC runtime to go, then gives the freed memory back to
    /// the OS. Trimming earlier would miss it: a lost room's close can still be running in the
    /// background (`close_lost`), holding the runtime until it finishes. Stops as soon as another
    /// call begins, which has the runtime and its memory now.
    pub(super) fn release_after(&self, call: u64) {
        // A call ran on the media runtime, so it has started; never start one just for this.
        let Some(runtime) = self.runtime.started() else {
            return;
        };
        // Weak: the watch must not keep the engine (its sources, audio device and sockets) alive
        // for the two minutes it may run.
        let me = self.me.clone();
        runtime.spawn(async move {
            let started = tokio::time::Instant::now();
            loop {
                let Some(inner) = me.upgrade() else {
                    return;
                };
                if !inner.idle_since(call) {
                    log::debug!("call {call}: another call began; not trimming");
                    return;
                }
                if !inner.webrtc_alive() {
                    break;
                }
                if started.elapsed() >= RELEASE_WATCH {
                    log::info!(
                        "call {call}: the WebRTC runtime is still alive {RELEASE_WATCH:?} after \
                         the call ended; not trimming"
                    );
                    return;
                }
                drop(inner);
                tokio::time::sleep(RELEASE_POLL).await;
            }
            log::info!(
                "call {call}: the WebRTC runtime is gone {} ms after the call ended",
                started.elapsed().as_millis()
            );
            if tokio::task::spawn_blocking(trim_allocator)
                .await
                .unwrap_or(false)
                && let Some(inner) = me.upgrade()
            {
                inner.allocator_trims.fetch_add(1, Ordering::Relaxed);
            }
        });
    }

    /// Whether `call` is still the last one and nothing is connected or connecting: a join reports
    /// `Connecting` under its own number before it connects.
    fn idle_since(&self, call: u64) -> bool {
        let last = {
            let snapshot = self.snapshot.borrow();
            snapshot.call == call && snapshot.voice.status == VoiceStatus::Disconnected
        };
        last && self.current_room().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The probe only looks: a fresh engine has never seen a runtime, and asking makes none.
    #[test]
    fn a_fresh_engine_has_no_webrtc_runtime() {
        let (engine, _) = engine();
        assert!(!engine.webrtc_alive());
        assert!(Weak::ptr_eq(&lock(&engine.inner.webrtc), &Weak::new()));
    }

    /// The trim after a call never runs once another call has begun, even before it connects.
    #[test]
    fn a_call_that_ended_is_idle_until_the_next_one_begins() {
        let (engine, _) = engine();
        let inner = &engine.inner;
        inner.set_status(1, VoiceStatus::Connected, None);
        assert!(!inner.idle_since(1), "a live call isn't idle");
        inner.set_status(1, VoiceStatus::Disconnected, None);
        assert!(inner.idle_since(1));
        inner.set_status(2, VoiceStatus::Connecting, None);
        assert!(!inner.idle_since(1), "the next call is connecting");
        inner.set_status(2, VoiceStatus::Disconnected, None);
        assert!(!inner.idle_since(1), "call 1's trim is stale");
        assert!(inner.idle_since(2));
    }
}

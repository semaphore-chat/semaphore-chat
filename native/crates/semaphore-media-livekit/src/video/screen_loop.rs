//! One screen or window share: the loop that paces a capturer, and what "Same as last time"
//! shares on Wayland (#1034).
//!
//! libwebrtc keeps the portal's restore token itself, in memory only, under a source id: it asks
//! for a token that lasts as long as the app's connection to the session bus, and sends it when a
//! new capturer starts with that id selected. This keeps the id and no token; a dropped id can't
//! be selected again. Nothing here is written to disk or logged.
//!
//! "Last time" is always the last thing the user picked. The choice goes when it is asked for
//! again (its token is spent), and comes back, under the new capturer's id, once that share runs
//! and the portal gave a token for it.

use super::local::{Ended, OnEnded, OnFrame, SourceFrame};
use livekit::webrtc::desktop_capturer::CaptureError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScreenKind {
    /// `again`: the portal's last choice, not a new one.
    Portal {
        again: bool,
    },
    Screen(u64),
    Window(u64),
}

pub(super) type OnResult = Box<dyn FnMut(Result<SourceFrame<'_>, CaptureError>) + Send>;

/// What the loop needs of libwebrtc's screen capturer.
pub(super) trait ScreenCapturer {
    /// Before a portal share: keeps the app's connection to the portal for later shares too (the
    /// portal forgets a connection's tokens when it closes), and listens for its answer.
    fn open_portal(&mut self);
    /// The ids that can be selected. The portal's capturer has one, its own, new each time.
    fn sources(&self) -> Vec<u64>;
    /// Before `start`: what to capture; for the portal, whose token to send. After it, for the
    /// portal: the id its answer's token is filed under, unless that id has one already.
    fn select(&self, id: u64);
    fn start(&mut self, fps: u32, on_result: OnResult);
    fn capture_frame(&mut self);
    /// The portal's answer, once it has one to share: the user's choice, or a restored one. Known
    /// before the first frame.
    fn picked(&self) -> Option<Picked>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Picked {
    /// The answer came with a restore token.
    pub(super) restorable: bool,
}

/// The portal's last choice, as the source id its restore token is filed under.
pub(super) struct PortalPicks {
    state: Mutex<State>,
}

struct State {
    last: Option<u64>,
    /// Counts `forget`s: a share that began before one can't bring its choice back.
    generation: u64,
}

impl PortalPicks {
    pub(super) const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                last: None,
                generation: 0,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Whether a share can be asked to repeat the last choice.
    pub(super) fn can_repeat(&self) -> bool {
        self.state().last.is_some()
    }

    /// Signed out: no choice carries over to another account.
    pub(super) fn forget(&self) {
        let mut state = self.state();
        state.last = None;
        state.generation += 1;
    }

    /// Starts a share: the id to restore (`None`: the portal asks), and the generation for `set`.
    /// A choice is taken, not copied: asking for it spends its token, whatever comes of it.
    fn begin(&self, again: bool) -> (Option<u64>, u64) {
        let mut state = self.state();
        let select = if again { state.last.take() } else { None };
        (select, state.generation)
    }

    /// The user picked something: `last` if it can be repeated.
    fn set(&self, generation: u64, last: Option<u64>) {
        let mut state = self.state();
        if state.generation == generation {
            state.last = last;
        }
    }
}

/// Why a screen capture stopped: the portal's picker closed before any frame is a cancel, the
/// rest (a closed window, a lost screen, a portal stopped later) is lost.
///
/// A trade-off: the portal answers its request with a response code (1: the user cancelled, 2:
/// anything else), but libwebrtc folds every portal end into `ErrorPermanent` and passes no code
/// on. So a portal that refuses before the first frame (no ScreenCast backend, permission denied,
/// a PipeWire stream that won't start) reads as a cancel too: no "failed" sound, no error text.
/// `capture` logs it at warn, so such a refusal can still be told apart from the log. Errors
/// that surface while starting (no capturer, a failed start) are still failures.
fn ended_why(portal: bool, framed: bool) -> Ended {
    if portal && !framed {
        Ended::Cancelled
    } else {
        Ended::Lost("the shared screen or window went away".into())
    }
}

/// Captures until `stop` closes or the source ends. `ready` hears whether it started.
#[allow(clippy::too_many_arguments)]
pub(super) fn capture(
    mut capturer: impl ScreenCapturer,
    picks: &PortalPicks,
    kind: ScreenKind,
    fps: u32,
    on_frame: OnFrame,
    on_ended: OnEnded,
    ready: &mpsc::Sender<Result<(), String>>,
    stop: mpsc::Receiver<()>,
) {
    let select;
    // The portal's capture until its outcome is known: the capturer's own id, and the generation.
    let mut unsettled = None;
    match kind {
        ScreenKind::Portal { again } => {
            capturer.open_portal();
            let (last, generation) = picks.begin(again);
            select = last;
            unsettled = Some((capturer.sources().first().copied(), generation));
        }
        ScreenKind::Screen(id) | ScreenKind::Window(id) => {
            if !capturer.sources().contains(&id) {
                let _ = ready.send(Err("that screen or window is gone".into()));
                return;
            }
            select = Some(id);
        }
    }
    // The portal's picker is the one the user can close before any frame: that's a cancel.
    let portal = unsettled.is_some();
    if let Some(id) = select {
        capturer.select(id);
    }
    let ended = Arc::new(AtomicBool::new(false));
    let framed = Arc::new(AtomicBool::new(false));
    let callback_ended = ended.clone();
    let callback_framed = framed.clone();
    let mut on_frame = on_frame;
    capturer.start(
        fps,
        Box::new(move |result| match result {
            Ok(frame) => {
                callback_framed.store(true, Ordering::Relaxed);
                on_frame(frame);
            }
            // Nothing new yet, or a portal still waiting for the user.
            Err(CaptureError::Temporary) => {}
            Err(CaptureError::Permanent) => callback_ended.store(true, Ordering::Relaxed),
        }),
    );
    // The old token has been sent. File the answer's under this capturer's own id: the old id
    // would keep the spent one.
    if let Some((Some(own), _)) = unsettled
        && select.is_some()
    {
        capturer.select(own);
    }
    let _ = ready.send(Ok(()));
    // The pacer: one `capture_frame` per tick. It waits on the stop channel, so a stop is
    // immediate; the timeout is the next frame's due time.
    let period = Duration::from_secs_f64(1.0 / fps as f64);
    let mut due = Instant::now();
    loop {
        capturer.capture_frame();
        if framed.load(Ordering::Relaxed)
            && let Some((own, generation)) = unsettled.take()
        {
            // No token (a portal below version 4, or the user didn't allow one): nothing to
            // repeat, and the choice before this one isn't it.
            let restorable = capturer.picked().is_some_and(|picked| picked.restorable);
            picks.set(generation, own.filter(|_| restorable));
        }
        let has_ended = ended.load(Ordering::Relaxed);
        due += period;
        let now = Instant::now();
        if due < now {
            // Behind: skip the ticks that are already gone rather than burst to catch up.
            due = now;
        }
        if !has_ended && stop.recv_timeout(due - now) == Err(mpsc::RecvTimeoutError::Timeout) {
            continue;
        }
        // Picked, and over before anything was shared: the choice before it is no longer the
        // last. A picker that was closed, or is still open, leaves that one alone.
        if let Some((_, generation)) = unsettled.take()
            && capturer.picked().is_some()
        {
            picks.set(generation, None);
        }
        if has_ended {
            let why = ended_why(portal, framed.load(Ordering::Relaxed));
            if why == Ended::Cancelled {
                log::warn!(
                    "screen share: the portal ended before its first frame; taken as its picker \
                     cancelled (libwebrtc gives no response code, so a refusing portal looks the \
                     same)"
                );
            }
            on_ended(why);
        }
        return;
    }
}

#[cfg(test)]
mod tests;

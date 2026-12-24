//! Which of the system portal's past choices can be shared again without its dialog (#1034).
//!
//! libwebrtc keeps the portal's restore token itself, in memory only, under a source id: it asks
//! for a token that lasts as long as the app (`PersistMode::kTransient`), and sends it when a new
//! capturer selects that id. This keeps the id and no token; a dropped id can't be selected
//! again. Nothing here is written to disk or logged.

use std::sync::{Mutex, MutexGuard};

/// The last choice, as the portal capturer names it (`P`: a source of libwebrtc's).
pub(crate) struct PortalPicks<P> {
    state: Mutex<State<P>>,
}

struct State<P> {
    last: Option<P>,
    /// Counts `forget`s: a share that began before one can't bring its choice back.
    generation: u64,
}

/// One start of a portal capture.
#[derive(Debug, Clone)]
pub(crate) struct Attempt<P> {
    /// What to select before starting; `None` opens the portal's dialog.
    pub(crate) select: Option<P>,
    generation: u64,
}

impl<P: Clone> PortalPicks<P> {
    pub(crate) const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                last: None,
                generation: 0,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State<P>> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Whether a share can be asked to repeat the last choice.
    pub(crate) fn can_repeat(&self) -> bool {
        self.state().last.is_some()
    }

    /// `again`: share the last choice rather than asking.
    pub(crate) fn begin(&self, again: bool) -> Attempt<P> {
        let state = self.state();
        Attempt {
            select: state.last.clone().filter(|_| again),
            generation: state.generation,
        }
    }

    /// The first frame arrived. `pick` is what a later capturer would select for this same
    /// choice: what was selected, else the capturer's own source. `restorable` says whether the
    /// portal gave a token for it (none below version 4, or if the user didn't allow one).
    pub(crate) fn shared(
        &self,
        attempt: &Attempt<P>,
        pick: Option<P>,
        restorable: impl FnOnce(&P) -> bool,
    ) {
        // A share with no token leaves nothing to repeat: the old choice isn't it.
        let pick = pick.filter(restorable);
        let mut state = self.state();
        if state.generation == attempt.generation {
            state.last = pick;
        }
    }

    /// The capture ended before any frame: the dialog was cancelled, or the portal refused.
    pub(crate) fn unshared(&self, attempt: &Attempt<P>) {
        // Only the choice it tried to repeat: cancelling a new one keeps the old one.
        if attempt.select.is_some() {
            let mut state = self.state();
            if state.generation == attempt.generation {
                state.last = None;
            }
        }
    }

    /// Signed out: no choice carries over to another account.
    pub(crate) fn forget(&self) {
        let mut state = self.state();
        state.last = None;
        state.generation += 1;
    }
}

#[cfg(test)]
mod tests;

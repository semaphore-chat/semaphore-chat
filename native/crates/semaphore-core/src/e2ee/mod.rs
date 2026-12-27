//! End-to-end encryption on a device.
//!
//! - [`account`]: what is stored for one account, what is done at opening, and in which order it
//!   is written. No input or output: it takes what was read and says what to write.
//! - [`store`]: the two places it is stored (the platform's secret store for the private keys, a
//!   file for everything else), and the driver that does what [`account`] says.
//! - `engine`: [`Core::drive_e2ee`](crate::Core::drive_e2ee), which keeps this device's keys and
//!   list right by carrying out the tasks of the rules.

pub mod account;
mod engine;
pub mod question;
pub mod store;
mod tap;
pub mod words;

use std::collections::BTreeSet;
use std::sync::Mutex;

use tokio::sync::watch;

use crate::model::E2eeView;

/// What the engine listens to, and what it says.
pub(crate) struct Signals {
    wake: watch::Sender<Counts>,
    view: watch::Sender<E2eeView>,
    /// The way to the running engine.
    taps: Mutex<Option<(engine::Key, tap::Taps)>>,
    /// A sign-out is telling the server: it is finished also if its session ends.
    leaving: watch::Sender<bool>,
    /// The question about a new device; what was closed or answered outlives the runs.
    questions: Mutex<question::Questions>,
    /// Users whose lists the server said changed, not yet looked at.
    changed: Mutex<BTreeSet<String>>,
}

/// How often each thing happened.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counts {
    /// The socket joined its rooms: the server's setting is read again.
    reconnects: u64,
    /// Something may have changed on the server: it is read again.
    nudges: u64,
    /// The person asked to try again, also what only they can.
    retries: u64,
}

impl Default for Signals {
    fn default() -> Self {
        Self {
            wake: watch::Sender::new(Counts::default()),
            view: watch::Sender::new(E2eeView::default()),
            taps: Mutex::default(),
            leaving: watch::Sender::new(false),
            questions: Mutex::default(),
            changed: Mutex::default(),
        }
    }
}

impl Signals {
    /// The session, the connection or the core's life changed: look again.
    pub(crate) fn wake(&self) {
        self.wake.send_modify(|_| {});
    }

    pub(crate) fn nudge(&self) {
        self.wake.send_modify(|counts| counts.nudges += 1);
    }

    pub(crate) fn list_changed(&self, user: &str) {
        lock(&self.changed).insert(user.to_owned());
        self.nudge();
    }

    fn take_changed(&self) -> BTreeSet<String> {
        std::mem::take(&mut lock(&self.changed))
    }

    fn questions(&self) -> std::sync::MutexGuard<'_, question::Questions> {
        lock(&self.questions)
    }

    fn taps(&self) -> Option<(engine::Key, tap::Taps)> {
        lock(&self.taps).clone()
    }

    fn set_taps(&self, taps: Option<(engine::Key, tap::Taps)>) {
        *lock(&self.taps) = taps;
    }

    fn leaving(&self) -> watch::Receiver<bool> {
        self.leaving.subscribe()
    }

    fn set_leaving(&self, leaving: bool) {
        self.leaving.send_replace(leaving);
    }

    /// The person asked to try again.
    fn retry(&self) {
        self.wake.send_modify(|counts| {
            counts.nudges += 1;
            counts.retries += 1;
        });
    }

    pub(crate) fn reconnected(&self) {
        self.wake.send_modify(|counts| {
            counts.reconnects += 1;
            counts.nudges += 1;
        });
    }

    /// True if the view was not already empty.
    pub(crate) fn clear_view(&self) -> bool {
        self.publish(E2eeView::default())
    }

    fn shows(&self, view: &E2eeView) -> bool {
        *self.view.borrow() == *view
    }

    fn publish(&self, view: E2eeView) -> bool {
        self.view.send_if_modified(|current| {
            let changed = *current != view;
            if changed {
                *current = view;
            }
            changed
        })
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

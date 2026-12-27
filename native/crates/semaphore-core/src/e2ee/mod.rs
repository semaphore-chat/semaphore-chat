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
pub mod store;

use tokio::sync::watch;

use crate::model::E2eeView;

/// What the engine listens to, and what it says.
pub(crate) struct Signals {
    wake: watch::Sender<Counts>,
    view: watch::Sender<E2eeView>,
}

/// How often each thing happened.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counts {
    /// The socket joined its rooms: the server's setting is read again.
    reconnects: u64,
    /// Something may have changed on the server: it is read again.
    nudges: u64,
}

impl Default for Signals {
    fn default() -> Self {
        Self {
            wake: watch::Sender::new(Counts::default()),
            view: watch::Sender::new(E2eeView::default()),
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

    pub(crate) fn reconnected(&self) {
        self.wake.send_modify(|counts| {
            counts.reconnects += 1;
            counts.nudges += 1;
        });
    }

    pub(crate) fn clear_view(&self) {
        self.publish(E2eeView::default());
    }

    fn publish(&self, view: E2eeView) {
        self.view.send_if_modified(|current| {
            let changed = *current != view;
            if changed {
                *current = view;
            }
            changed
        });
    }
}

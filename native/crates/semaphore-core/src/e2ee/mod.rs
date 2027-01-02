//! End-to-end encryption on a device.
//!
//! - [`account`]: what is stored for one account, what is done at opening, and in which order it
//!   is written. No input or output: it takes what was read and says what to write.
//! - [`store`]: the two places it is stored (the platform's secret store for the private keys, a
//!   file for everything else), and the driver that does what [`account`] says.
//! - `engine`: [`Core::drive_e2ee`](crate::Core::drive_e2ee), which keeps this device's keys and
//!   list right by carrying out the tasks of the rules.

pub mod account;
pub(crate) mod chat;
mod engine;
pub mod question;
pub(crate) mod scan;
pub mod store;
mod tap;
pub mod words;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

use semaphore_e2ee::rules::Seen;
use semaphore_wire::types as wire;
use tokio::sync::{mpsc, watch};

use crate::client::{Core, State};
use crate::model::{E2eePhase, E2eeView};
use chat::gate::Ask;
use chat::way::Need;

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
    /// The chats a screen has shown, and those whose records are to be read anew.
    chats: Mutex<chat::records::OpenChats>,
    /// The recovery key being made, until it is on the list.
    recovery: Mutex<engine::Drafts>,
    /// The keys a device signing in with a code made, until the engine takes them.
    made: Mutex<Option<scan::Made>>,
    /// The device a code of this one signs in, which is let in without a question.
    expected: Mutex<Option<scan::Expected>>,
    /// A host runs the device engine here.
    driven: bool,
    /// How DMs go.
    need: watch::Sender<Need>,
    /// Where a write that has to ask the rules is taken, while a session's run is there.
    asks: Option<mpsc::UnboundedSender<Ask>>,
    /// What the screen of each chat this device holds is drawn with.
    drawn: HashMap<String, Seen>,
    /// Chats the server refused a readable write to, until the session ends or the rules know
    /// them.
    refused: HashSet<String>,
    /// How many DMs wait to learn how they have to go.
    waiting: watch::Sender<usize>,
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
    /// A DM waits to learn how it has to go.
    asked: u64,
    /// The server said something that makes its setting worth reading at once.
    reread: u64,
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
            chats: Mutex::default(),
            recovery: Mutex::default(),
            made: Mutex::default(),
            expected: Mutex::default(),
            driven: false,
            need: watch::Sender::new(Need::None),
            asks: None,
            drawn: HashMap::new(),
            refused: HashSet::new(),
            waiting: watch::Sender::new(0),
        }
    }
}

impl Core {
    /// For a host that will run [`Core::drive_e2ee`]: from here on no DM goes before it is
    /// known how it has to. Without it a send made before the engine first ran would go as on
    /// a core that has none.
    pub fn expect_e2ee(&self) {
        self.write(|state, _| {
            if !std::mem::replace(&mut state.e2ee.driven, true) {
                state.e2ee.set_need(Need::Unknown { no_file: false });
            }
        });
    }

    /// The chats this device holds changed. A message that waits in one that is now encrypted
    /// never goes readable.
    pub(crate) fn set_drawn(&self, epoch: u64, drawn: HashMap<String, Seen>) {
        if self.read(|state| state.e2ee.drawn == drawn) {
            return;
        }
        self.write(|state, _| {
            if state.session_epoch == epoch {
                state
                    .e2ee
                    .refused
                    .retain(|chat| !drawn.get(chat).is_some_and(|seen| seen.encrypted));
                state.e2ee.drawn = drawn;
                state.bind_sends();
            }
        });
    }
}

impl State {
    /// Whether a write to `home` is one of an encrypted chat, as far as this device knows
    /// without asking the rules.
    pub(crate) fn counts_encrypted(&self, home: &crate::model::Conversation) -> bool {
        matches!(home, crate::model::Conversation::DirectMessage { id }
            if self.e2ee.refused.contains(id))
    }

    pub(crate) fn bind_sends(&mut self) {
        let bound: Vec<String> = self
            .sends
            .iter()
            .filter(|(_, send)| {
                let conversation = &send.conversation;
                let home = self.thread_home(conversation);
                let home = home.as_ref().unwrap_or(conversation);
                self.counts_encrypted(home)
                    || matches!(home, crate::model::Conversation::DirectMessage { id }
                        if self.e2ee.drawn(id).is_some_and(|seen| seen.encrypted))
            })
            .map(|(nonce, _)| nonce.clone())
            .collect();
        for nonce in bound {
            if let Some(send) = self.sends.get_mut(&nonce) {
                send.bound = true;
            }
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

    /// The server said a chat's encryption records changed.
    pub(crate) fn records_changed(&self, chat: &str) {
        lock(&self.chats).changed(chat);
        self.wake();
    }

    fn chats(&self) -> std::sync::MutexGuard<'_, chat::records::OpenChats> {
        lock(&self.chats)
    }

    fn take_changed(&self) -> BTreeSet<String> {
        std::mem::take(&mut lock(&self.changed))
    }

    fn questions(&self) -> std::sync::MutexGuard<'_, question::Questions> {
        lock(&self.questions)
    }

    fn recovery(&self) -> std::sync::MutexGuard<'_, engine::Drafts> {
        lock(&self.recovery)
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

    pub(crate) fn need(&self) -> Need {
        *self.need.borrow()
    }

    pub(crate) fn need_changes(&self) -> watch::Receiver<Need> {
        self.need.subscribe()
    }

    fn set_need(&self, need: Need) {
        self.need
            .send_if_modified(|now| std::mem::replace(now, need) != need);
    }

    /// A DM waits to learn how it has to go.
    pub(crate) fn asked(&self) {
        self.wake.send_modify(|counts| counts.asked += 1);
    }

    pub(crate) fn signals(&self) -> watch::Receiver<Counts> {
        self.wake.subscribe()
    }

    pub(crate) fn waiting(&self) -> watch::Sender<usize> {
        self.waiting.clone()
    }

    pub(crate) fn any_refused(&self) -> bool {
        !self.refused.is_empty()
    }

    /// See [`Self::refused`]. Where an engine runs, how DMs go is open again until the
    /// setting is read.
    pub(crate) fn refuse(&mut self, chat: &str) {
        self.refused.insert(chat.to_owned());
        if self.driven {
            // Encryption was read as off, so nothing is kept.
            self.set_need(Need::Unknown { no_file: true });
            self.wake.send_modify(|counts| counts.reread += 1);
        }
    }

    pub(crate) fn asks(&self) -> Option<mpsc::UnboundedSender<Ask>> {
        self.asks.clone()
    }

    /// What the screen of `chat` is drawn with, if this device holds it.
    pub(crate) fn drawn(&self, chat: &str) -> Option<&Seen> {
        self.drawn.get(chat)
    }

    /// The session is over. True if the view was not already empty.
    pub(crate) fn clear_view(&mut self) -> bool {
        if self.driven {
            self.set_need(Need::Unknown { no_file: false });
        }
        self.asks = None;
        self.drawn.clear();
        self.refused.clear();
        *lock(&self.made) = None;
        *lock(&self.chats) = Default::default();
        self.take_expected();
        self.publish(E2eeView::default())
    }

    /// Whether this device is on its list, as far as the screens know.
    pub(crate) fn listed(&self) -> bool {
        self.view.borrow().phase == E2eePhase::Listed
    }

    pub(crate) fn hand_keys(&self, made: scan::Made) {
        *lock(&self.made) = Some(made);
    }

    /// The attempt the keys were handed over for did not sign in.
    pub(crate) fn drop_keys(&self, attempt: u64) {
        lock(&self.made).take_if(|made| made.attempt == attempt);
    }

    /// The handed keys if they are this account's. Another account's are dropped.
    fn take_keys(&self, who: &store::Account) -> Option<account::Pair> {
        let made = lock(&self.made).take()?;
        (made.who == *who).then_some(made.pair)
    }

    pub(crate) fn expect(&self, expected: scan::Expected) {
        *lock(&self.expected) = Some(expected);
        self.wake();
    }

    pub(crate) fn take_expected(&self) -> Option<scan::Expected> {
        lock(&self.expected).take()
    }

    /// Takes the approval if it is for this waiting device. One that is too late, or
    /// another account's, is dropped.
    fn take_expected_for(
        &self,
        who: &store::Account,
        row: &wire::EeDeviceDto,
        now_ms: u64,
    ) -> Option<scan::Expected> {
        let mut expected = lock(&self.expected);
        expected.take_if(|expected| !expected.still_stands(who, now_ms));
        expected.take_if(|expected| expected.is_for(row))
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

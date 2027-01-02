//! The engine of this device: it keeps the keys and the device list right by carrying out the
//! tasks of the rules, which decide everything.
//!
//! Nothing is acted on, and nothing is sent that depends on it, before the state it came from is
//! stored. After a write that failed, what is in memory is dropped and the account is opened again.
//!
//! At most one call to the server and one to the secret store are under way, so a secret store
//! waiting for its unlock prompt stops only what needs the keys. What a call brings is applied to
//! the state as it is then. Ending a run drops it where it is: the order of the writes makes any
//! stop safe, and a file write that has begun finishes by itself.
//!
//! - `devices`: my other devices. Who waits, letting one in, notes, sessions, leaving.
//! - `records`: a chat's on/off records, read and signed, and what is handed back to a server that
//!   lost it.
//! - `history`: older messages for another device, a request at a time and after everything else.
//! - `recovery`: making my recovery key and taking it off.
//! - `recover`: coming back with a typed recovery key.
//! - `ways`: the ways out of a state in which this device can't go on.
//! - `taps`: what a person tapped. One at a time; a call under way for a task is given up for it,
//!   which is as if its answer were lost.
//!
//! Never logged: keys, the state, ids, names.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::future::{Future, pending, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use semaphore_e2ee::rules::{
    Action, Answer, Event, ListFact, State, Status, StoppedBy, Task, Tell,
};
use semaphore_e2ee::{List, Outcome, Role, SessionId, UserId, base64url, from_base64url};
use semaphore_wire::types as wire;
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until, timeout};

use super::Counts;
use super::account::{self, Device, Opening, Pair, Plan, Registered, Stop};
use super::chat::gate::{self, Ask};
use super::chat::way::Need;
use super::question::NAME_WAIT;
use super::store::{Account, E2eeAccountStore, E2eeStore, ExecuteError, StoreError, execute};
use super::tap::{Tapped, Taps};
use super::{question, words};
use crate::Core;
use crate::backend::{Backend, E2eeCallError, E2eeSession};
use crate::lifecycle::ConnectionState;
use crate::model::{
    E2eeDevice, E2eeNotice, E2eePhase, E2eeStopped, E2eeUnavailable, E2eeView, E2eeWayOut,
    SessionState, ViewKey,
};

/// The pauses before trying again. After the last one, only something new tries again.
const PAUSES: [u64; 6] = [1, 2, 5, 15, 60, 300];
/// The longest one call to the server may take.
const CALL_LIMIT: Duration = Duration::from_secs(45);
/// For a reading of the server's setting while a DM waits for it.
const WAITED_CALL_LIMIT: Duration = Duration::from_secs(4);
/// The longest a sign-out under way is waited for once its session is gone.
const LEAVE_LIMIT: Duration = Duration::from_secs(30);
/// How long a removed device's session stays open for its removal from the list.
const END_LIMIT: Duration = Duration::from_secs(30);

mod devices;
mod history;
mod opening;
mod records;
mod recover;
mod recovery;
mod taps;
mod ways;

use devices::{Session, Waiting};
pub(super) use recovery::Drafts;
use taps::{maybe_taken, session_over};
use ways::Unreadable;

type Pending<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type Asks = tokio::sync::mpsc::UnboundedReceiver<Ask>;

/// Whose run this is: another session, or another account, ends it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Key {
    epoch: u64,
    session: E2eeSession,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RetryKey {
    Settings,
    Lock,
    Open,
    Sync,
    SignIn,
    Sessions,
    /// Older keys for this device, which no task of the rules asks for.
    Reseal,
    /// Older messages to be moved from this device's earlier keys.
    Old,
    /// The sending keys that rows on screen want.
    Keys,
    /// Seals another of my devices lacks, made without being asked.
    Repair,
    /// The lists of a writer that a key waits for.
    Lists(uuid::Uuid),
    /// The post of a recovery key whose answer is not known.
    Recovery,
    /// The records of a chat that are to be read.
    Records(uuid::Uuid),
    /// Posts to a chat, which pause by kind and chat: a record signed, records handed back.
    Sign(uuid::Uuid),
    HandBack(uuid::Uuid),
    /// Entries of a person's list, and my whole list, handed back: by person, as the task for
    /// it is another one whenever the server shows another length.
    Entries(uuid::Uuid),
    HandList,
    Task(u64),
}

/// Attempts and when the next is due; `None` for only after something new.
#[derive(Default)]
struct Retries(HashMap<RetryKey, (usize, Option<Instant>)>);

impl Retries {
    fn due(&self, key: RetryKey) -> bool {
        self.0
            .get(&key)
            .is_none_or(|(_, due)| due.is_some_and(|due| due <= Instant::now()))
    }

    fn fail(&mut self, key: RetryKey) {
        let entry = self.0.entry(key).or_default();
        entry.0 += 1;
        entry.1 = PAUSES
            .get(entry.0 - 1)
            .map(|secs| Instant::now() + Duration::from_secs(*secs));
    }

    /// [`Self::fail`], and no earlier than the server asked; what it named is waited for also
    /// past the last pause.
    fn fail_after(&mut self, key: RetryKey, asked: Option<Duration>) {
        self.fail(key);
        if let Some(asked) = asked {
            let entry = self.0.entry(key).or_default();
            let until = Instant::now() + asked;
            entry.1 = Some(entry.1.map_or(until, |due| due.max(until)));
        }
    }

    /// Given up until something new happens.
    fn held(&self, key: RetryKey) -> bool {
        self.0.get(&key).is_some_and(|(_, due)| due.is_none())
    }

    fn hold(&mut self, key: RetryKey) {
        self.0.insert(key, (0, None));
    }

    fn done(&mut self, key: RetryKey) {
        self.0.remove(&key);
    }

    fn tries(&self, key: RetryKey) -> usize {
        self.0.get(&key).map_or(0, |(tries, _)| *tries)
    }

    /// The first retry due after `began`, read before the work that looked for due ones: one
    /// that fell due during that work is not passed over.
    fn next(&self, began: Instant) -> Option<Instant> {
        self.0
            .values()
            .filter_map(|(_, due)| *due)
            .filter(|due| *due > began)
            .min()
    }
}

/// Which tasks each one waits for while they are in the list; every other task passes.
fn waits_for(task: &Action, other: &Action) -> bool {
    use Action as A;
    match task {
        // On the way out, in this order.
        A::DeleteKeys => matches!(other, A::RemoveSelf),
        // A removed device is off the list before its session ends.
        A::EndSession { device } => {
            matches!(other, A::RemoveSelf | A::DeleteKeys)
                || matches!(other, A::RemoveEntry { device: removed } if removed == device)
        }
        A::DeleteState => matches!(other, A::RemoveSelf | A::DeleteKeys | A::EndSession { .. }),
        // Nothing is sent or read for keys that are about to be replaced.
        A::StartList { .. } | A::FetchNote | A::AddEntry { .. } | A::WriteNote { .. } => {
            matches!(other, A::NewKeys { .. })
        }
        A::Register { .. } => matches!(other, A::NewKeys { .. } | A::StartList { .. }),
        A::HandBackList { .. } | A::HandBackEntries { .. } => matches!(other, A::NewKeys { .. }),
        // The server has to know the signer's list before it takes a record of theirs.
        A::HandBackRecords { .. } => matches!(
            other,
            A::NewKeys { .. }
                | A::Register { .. }
                | A::HandBackList { .. }
                | A::HandBackEntries { .. }
        ),
        A::SignRecord { .. } => matches!(other, A::NewKeys { .. } | A::Register { .. }),
        _ => false,
    }
}

/// Whether the rules' order has it after the reading of chats.
fn comes_after_reading(action: &Action) -> bool {
    matches!(
        action,
        Action::SignRecord { .. }
            | Action::AddEntry { .. }
            | Action::WriteNote { .. }
            | Action::SealHistory { .. }
            | Action::DeleteOwnSeal { .. }
            | Action::Tell { .. }
    )
}

/// Whether this engine carries such a task out; the others stay in the list.
fn has_runner(action: &Action) -> bool {
    match action {
        Action::FetchLists { .. }
        | Action::Register { .. }
        | Action::NewKeys { .. }
        | Action::FetchNote
        | Action::AddEntry { .. }
        | Action::RemoveEntry { .. }
        | Action::WriteNote { .. }
        | Action::RemoveSelf
        | Action::EndSession { .. }
        | Action::DeleteKeys
        | Action::DeleteState
        | Action::SealHistory { .. }
        | Action::DeleteOwnSeal { .. }
        | Action::SignRecord { .. }
        | Action::HandBackRecords { .. }
        | Action::HandBackEntries { .. } => true,
        // One that replaces another list needs a password, which only a tap has.
        Action::HandBackList { proof, .. } => !proof,
        // Starting over is carried out by its tap only.
        Action::StartList { proof, .. } => !proof,
        _ => false,
    }
}

/// A task's kind, for the log: its content holds ids.
fn kind(action: &Action) -> &'static str {
    match action {
        Action::FetchLists { .. } => "fetch_lists",
        Action::Register { .. } => "register",
        Action::StartList { .. } => "start_list",
        Action::EndSession { .. } => "end_session",
        Action::AddEntry { .. } => "add_entry",
        Action::RemoveEntry { .. } => "remove_entry",
        Action::WriteNote { .. } => "write_note",
        Action::SealHistory { .. } => "seal_history",
        Action::FetchNote => "fetch_note",
        Action::DeleteOwnSeal { .. } => "delete_own_seal",
        _ => "other",
    }
}

/// What a refusal means.
enum Refusal {
    /// No answer, or one to try again later.
    Retry,
    /// The server says it has no encrypted chats.
    Off,
    /// The session does not stand on the device the server knows it by: register again.
    NotOnDevice,
    Failed(String),
}

fn refusal(error: &E2eeCallError) -> Refusal {
    match error {
        E2eeCallError::SessionChanged | E2eeCallError::NotSent => Refusal::Retry,
        E2eeCallError::Failed { status, code, .. } => match (*status, code.as_deref()) {
            (_, Some("E2EE_OFF")) => Refusal::Off,
            (_, Some("E2EE_SESSION_NOT_ON_DEVICE")) => Refusal::NotOnDevice,
            // The limit of a day, unlike the limit of a second, is not waited out.
            (_, Some("E2EE_CHANGE_LIMIT")) => Refusal::Failed("too_many_changes".to_owned()),
            (None | Some(401 | 429 | 500..), _) => Refusal::Retry,
            (Some(status), code) => {
                Refusal::Failed(code.map_or_else(|| status.to_string(), str::to_owned))
            }
        },
    }
}

/// What a call to the server brought.
enum Answered {
    Sessions(Result<Vec<wire::SessionInfoDto>, E2eeCallError>),
    /// A chat's records were read or posted, or something handed back.
    Chat(Box<records::Brought>),
    /// One request of sending older messages.
    Older(history::Brought),
    /// A recovery key was sent again.
    Recovery(Result<(), E2eeCallError>),
    /// Another user's lists, after the server said they changed.
    Other {
        user: String,
        result: Result<Vec<wire::EeDeviceListDto>, E2eeCallError>,
    },
    /// My devices and the live sessions, read before a list is added to.
    AddLook {
        task: u64,
        device: String,
        result: Result<(wire::EeMeResponseDto, Vec<wire::SessionInfoDto>), E2eeCallError>,
    },
    UnlistLook {
        task: u64,
        result: Result<wire::EeMeResponseDto, E2eeCallError>,
    },
    /// Removals of other devices were sent.
    Unlisted {
        task: u64,
        result: Result<(), E2eeCallError>,
    },
    /// An entry was sent.
    Added {
        task: u64,
        result: Result<(), E2eeCallError>,
    },
    NoteLook {
        task: u64,
        device: String,
        result: Result<wire::EeMeResponseDto, E2eeCallError>,
    },
    Noted {
        task: u64,
        result: Result<(), E2eeCallError>,
    },
    Note {
        task: u64,
        result: Result<wire::EeHandoverDto, E2eeCallError>,
    },
    RemoveLook {
        task: u64,
        result: Result<wire::EeMeResponseDto, E2eeCallError>,
    },
    Removed {
        task: u64,
        result: Result<(), E2eeCallError>,
    },
    /// Another device's session was ended.
    OtherEnded {
        task: u64,
        result: Result<(), E2eeCallError>,
    },
    Me(Result<wire::EeMeResponseDto, E2eeCallError>),
    Lists {
        task: u64,
        user: String,
        result: Result<Vec<wire::EeDeviceListDto>, E2eeCallError>,
    },
    /// `task` is `None` for registering again after a sign-in.
    Registered {
        task: Option<u64>,
        registered: Registered,
        result: Result<(), E2eeCallError>,
    },
    Created {
        task: u64,
        result: Result<(), E2eeCallError>,
    },
    Ended {
        task: u64,
        result: Result<(), E2eeCallError>,
    },
    SealDeleted {
        task: u64,
        result: Result<(), E2eeCallError>,
    },
}

impl Answered {
    fn session_changed(&self) -> bool {
        let error = match self {
            Self::Me(result) => result.as_ref().err(),
            Self::Sessions(result) => result.as_ref().err(),
            Self::Older(brought) => brought.error(),
            Self::Chat(brought) => brought.error(),
            Self::Recovery(result) => result.as_ref().err(),
            Self::Other { result, .. } => result.as_ref().err(),
            Self::AddLook { result, .. } => result.as_ref().err(),
            Self::NoteLook { result, .. }
            | Self::RemoveLook { result, .. }
            | Self::UnlistLook { result, .. } => result.as_ref().err(),
            Self::Note { result, .. } => result.as_ref().err(),
            Self::Added { result, .. }
            | Self::Noted { result, .. }
            | Self::Removed { result, .. }
            | Self::Unlisted { result, .. }
            | Self::OtherEnded { result, .. }
            | Self::SealDeleted { result, .. } => result.as_ref().err(),
            Self::Lists { result, .. } => result.as_ref().err(),
            Self::Registered { result, .. }
            | Self::Created { result, .. }
            | Self::Ended { result, .. } => result.as_ref().err(),
        };
        matches!(
            error,
            Some(E2eeCallError::SessionChanged | E2eeCallError::NotSent)
        )
    }
}

/// What a call to the secret store brought.
enum Kept {
    Secret(Result<Option<String>, StoreError>),
    Written(Result<Option<Box<Device>>, ExecuteError>),
    Tidied(Result<(), ExecuteError>),
}

async fn answered<T>(
    call: impl Future<Output = Result<T, E2eeCallError>>,
) -> Result<T, E2eeCallError> {
    timeout(CALL_LIMIT, call)
        .await
        .unwrap_or(Err(E2eeCallError::Failed {
            status: None,
            code: None,
            retry_after_ms: None,
        }))
}

async fn finished<T>(slot: &mut Option<Pending<T>>) -> T {
    match slot {
        Some(call) => {
            let result = call.await;
            *slot = None;
            result
        }
        None => pending().await,
    }
}

/// Lets the core's other work in, between two long checks.
async fn give_way() {
    let mut given = false;
    poll_fn(|context| {
        if given {
            Poll::Ready(())
        } else {
            given = true;
            context.waker().wake_by_ref();
            Poll::Pending
        }
    })
    .await;
}

async fn at(due: Option<Instant>) {
    match due {
        Some(due) => sleep_until(due).await,
        None => pending().await,
    }
}

fn user_id(text: &str) -> Option<UserId> {
    uuid::Uuid::parse_str(text)
        .ok()
        .map(|id| UserId::new(id.into_bytes()))
}

/// The server's lists of a user, read. `Err` if the newest does not pass, with whether it is too
/// new: a bad older one says nothing about the newest and is left out.
async fn read_lists(user: &str, rows: &[(u64, &str)]) -> Result<Vec<List>, bool> {
    let newest = rows.iter().map(|row| row.0).max();
    let Some(user) = user_id(user) else {
        return Err(false);
    };
    let mut lists = Vec::new();
    for (generation, entries) in rows {
        let read = from_base64url(entries)
            .ok_or(None)
            .and_then(|bytes| List::read(user, &bytes).map_err(Some));
        match read {
            Ok(list) => lists.push(list),
            Err(error) => {
                let too_new = error.is_some_and(|error| error.outcome() == Outcome::TooNew);
                log::warn!("e2ee: a device list was refused (too new: {too_new})");
                if Some(*generation) == newest {
                    return Err(too_new);
                }
            }
        }
        give_way().await;
    }
    Ok(lists)
}

/// A hash as the rules write it.
fn mark(list: &List) -> Option<String> {
    let hash = list.hash_at(1)?;
    Some(base64url(hash.as_bytes()))
}

/// While this lives, taps reach the run.
struct TapWay<'a>(&'a Core);

impl<'a> TapWay<'a> {
    fn open(core: &'a Core, key: Key, taps: Taps) -> Self {
        core.read(|state| {
            state.e2ee.set_taps(Some((key, taps)));
            state.e2ee.questions().new_run();
        });
        Self(core)
    }
}

impl Drop for TapWay<'_> {
    fn drop(&mut self) {
        self.0.read(|state| {
            state.e2ee.set_taps(None);
            state.e2ee.recovery().clear();
            state.e2ee.set_leaving(false);
        });
        // No run, no key: a page that waits goes on.
        self.0.write(|state, _| state.set_keys_coming(None));
    }
}

/// One account's run.
struct Run<'a> {
    core: &'a Core,
    backend: Arc<dyn Backend>,
    key: &'a Key,
    who: Account,
    store: Arc<dyn E2eeAccountStore>,
    /// The session a task of this account ended: nothing more is done in it.
    ended: &'a mut Option<String>,
    signals: watch::Receiver<Counts>,
    nudges: u64,
    asked_again: u64,
    taps: tokio::sync::mpsc::UnboundedReceiver<Tapped>,
    _way: TapWay<'a>,

    device: Option<Device>,
    /// The secret has not answered yet: `device` is the file's state without keys.
    waiting_for_keys: bool,
    held: Option<Stop>,
    /// Why there is no device.
    problem: Option<E2eeUnavailable>,
    /// The secret store is not to be asked again in this run.
    secret_off: bool,
    /// Whether the secret never reads.
    unreadable: Unreadable,

    /// My lists as the server last gave them.
    lists: Vec<List>,
    /// The session of each of my devices, as the server last said.
    sessions: HashMap<String, Option<String>>,
    /// My own list could not be read in the newest reading.
    bad_list: bool,
    /// The newest reading of my devices: those waiting, and the server's `sealed`.
    waiting: Vec<Waiting>,
    sealed: bool,
    /// The server's time at that reading, in seconds.
    server_now: u64,
    /// The signed-in sessions, once asked.
    live: Option<HashMap<String, Session>>,
    need_sessions: bool,
    /// The sessions are being read: a name that is not there yet may still come.
    reading_sessions: bool,
    /// When the server last saw each of my devices.
    last_used: HashMap<String, u64>,
    /// Sessions of my devices that were asked about for their names.
    named: HashSet<String>,
    /// This run sent the removal of this device by itself: an ended session does not stop the
    /// keys going. `removal_unanswered`: the server may have taken it.
    removal_sent: bool,
    removal_unanswered: bool,
    /// The consent each yes was given for.
    shown: HashMap<String, String>,
    /// Since when each removal has been under way here, and whether its time being up has
    /// been acted on.
    removing_since: HashMap<String, (Instant, bool)>,
    /// Since when each notice of a new device has been waiting.
    told_since: HashMap<u64, Instant>,
    /// Sessions of my devices that were asked about and are not signed in.
    gone: HashSet<String>,
    /// Other users whose lists are to be read again, and those where that did not work.
    others: BTreeSet<String>,
    unread: BTreeSet<String>,
    /// The user whose lists are being read: one of `others` until the answer is stored.
    reading: Option<String>,
    /// A start-over's tap is under way, so reading the server does not end it.
    starting_over: bool,
    need_sync: bool,
    sign_in_refused: bool,
    /// The server answered that it has no encrypted chats.
    off: bool,
    retries: Retries,
    server: Option<Pending<Answered>>,
    /// The writes that ask the rules (`chat::gate`).
    asks: &'a mut Asks,
    opening: opening::Opening,
    chats: records::Chats,
    history: history::History,
    /// The typed recovery key, while older messages are brought back with it.
    recovering: Option<recover::Recovering>,
    /// The entry id of the recovery key being typed, while the list is read for it.
    typed: Option<String>,
    /// Until when the server asked not to be sent a recovery key again.
    recovery_wait: Option<Instant>,
    secret: Option<Pending<Kept>>,
}

impl Run<'_> {
    /// Answers a write's question, or keeps it from going where there is no state.
    async fn asked(&mut self, ask: Ask) {
        let Some(device) = &self.device else {
            return gate::no_state(ask);
        };
        match gate::serve(self.core, self.key.epoch, &*self.store, device, ask).await {
            Ok(Some(next)) => {
                self.device = Some(next);
                self.retries.done(RetryKey::Open);
            }
            Ok(None) => {}
            Err(error) => self.write_failed(error),
        }
    }

    async fn run(mut self) {
        while !self.off {
            let began = Instant::now();
            let counts = *self.signals.borrow_and_update();
            self.history.joins = counts.reconnects;
            if counts.nudges != self.nudges {
                self.nudges = counts.nudges;
                self.need_sync = true;
                self.sign_in_refused = false;
                self.retries = Retries::default();
                self.history.asked = None;
                // A device may have signed out since its name was read.
                self.need_sessions |= !self.sessions.is_empty();
                let changed = self.core.read(|state| state.e2ee.take_changed());
                self.others.extend(std::mem::take(&mut self.unread));
                let me = self.who.user();
                self.others
                    .extend(changed.into_iter().filter(|user| user != me));
                self.retry_keys();
            }
            if counts.retries != self.asked_again {
                self.asked_again = counts.retries;
                self.secret_off = false;
                self.unreadable = self.unreadable.asked();
                // A locked store is opened anew, which asks it again.
                if matches!(self.held, Some(Stop::KeysUnreadable(_))) {
                    self.forget();
                }
            }
            let suspended = self
                .core
                .read(|state| state.connection == ConnectionState::Suspended);
            self.cut_short_overdue();
            self.take_chat_news(counts.reconnects);
            let working = !suspended && self.ended.as_ref() != Some(&self.key.session.session);
            if working {
                self.open_wanted().await;
                while !self.off && (self.add_scanned().await || self.step().await) {}
            }
            self.hold_for_removal();
            self.say_may_open();
            self.say_keys_coming(working);
            if let Some(device) = &self.device {
                self.core
                    .set_drawn(self.key.epoch, gate::drawn(&device.state));
            }
            let question_due = self.publish();
            if self.off {
                break;
            }
            let asked_wait = self.history.waits_until().filter(|due| *due > began);
            let recovery_wait = self.recovery_wait.filter(|due| *due > began);
            let keys_again = self.opening.again_at().filter(|_| working);
            let waits = asked_wait
                .into_iter()
                .chain(recovery_wait)
                .chain(keys_again)
                .min();
            let next = [self.retries.next(began), question_due, waits]
                .into_iter()
                .flatten()
                .min();
            // While the account is still being opened, writes wait.
            let answering = self.device.is_some() || self.problem.is_some();
            tokio::select! {
                Some(ask) = self.asks.recv(), if answering => self.asked(ask).await,
                brought = finished(&mut self.server) => self.apply_answer(brought).await,
                brought = finished(&mut self.secret) => self.apply_kept(brought).await,
                brought = self.opening.call() => self.keys_brought(brought).await,
                Some(tapped) = self.taps.recv() => self.tapped(tapped).await,
                changed = self.signals.changed() => if changed.is_err() {
                    return;
                },
                () = at(next) => {}
            }
        }
    }

    // The store

    /// Forgets what is in memory, so that the account is opened again.
    fn forget(&mut self) {
        self.device = None;
        self.waiting_for_keys = false;
        self.held = None;
        self.lists.clear();
        self.sessions.clear();
        self.waiting.clear();
        self.live = None;
        self.named.clear();
        self.need_sessions = false;
        self.drop_call();
        self.opening.forget();
        self.history.forget();
        self.secret = None;
    }

    /// Drops the call under way. Lists it was reading are still to be read.
    fn drop_call(&mut self) -> bool {
        self.others.extend(self.reading.take());
        self.need_sessions |= std::mem::take(&mut self.reading_sessions);
        self.server.take().is_some()
    }

    fn write_failed(&mut self, error: ExecuteError) {
        self.forget();
        log::warn!("e2ee: a write failed ({error})");
        self.problem = Some(match error {
            ExecuteError::KeysUnreadable | ExecuteError::Store(StoreError::Locked) => {
                self.secret_off = true;
                E2eeUnavailable::KeysUnreadable
            }
            ExecuteError::Store(_) => E2eeUnavailable::CannotSave,
        });
        self.retries.fail(RetryKey::Open);
    }

    /// Carries out a plan that writes only the file. False if it failed.
    async fn commit(&mut self, plan: Plan) -> bool {
        match execute(&*self.store, plan).await {
            Ok(device) => {
                self.device = device;
                true
            }
            Err(error) => {
                self.write_failed(error);
                false
            }
        }
    }

    /// Applies an event to the newest state and stores it. False if nothing was stored.
    async fn change(&mut self, event: Event) -> bool {
        self.answer_to(event).await.is_some()
    }

    /// [`Self::change`], with the rules' answer to a tap.
    async fn answer_to(&mut self, event: Event) -> Option<Answer> {
        let mut next = self.device.clone()?;
        let answer = next.apply(event);
        if !self.commit(account::save(next)).await {
            return None;
        }
        // Only now: what fails again and again has to reach the end of its pauses.
        self.retries.done(RetryKey::Open);
        Some(answer)
    }

    /// Writes a plan that goes to the secret store, which may wait for its user.
    fn write_keys(&mut self, plan: Plan) {
        let store = self.store.clone();
        self.secret = Some(Box::pin(async move {
            Kept::Written(execute(&*store, plan).await.map(|d| d.map(Box::new)))
        }));
    }

    /// Writes a plan that changes only the secret, whose outcome is in memory already.
    fn tidy_secret(&mut self, plan: Plan) {
        let store = self.store.clone();
        self.secret = Some(Box::pin(async move {
            Kept::Tidied(execute(&*store, plan).await.map(drop))
        }));
    }

    /// Whether new keys that keep the old ones can be stored.
    fn can_keep_old_keys(&self) -> bool {
        Pair::random().is_ok_and(|pair| {
            account::new_keys(&self.who, self.device.as_ref(), pair, true).is_ok()
        })
    }

    fn make_keys(&mut self, keep_old: bool, made: Option<Pair>) {
        let pair = made.map_or_else(Pair::random, Ok);
        let plan = pair.ok().and_then(|pair| {
            account::new_keys(&self.who, self.device.as_ref(), pair, keep_old).ok()
        });
        match plan {
            Some(plan) => self.write_keys(plan),
            None => {
                log::warn!("e2ee: new keys could not be made");
                self.problem = Some(E2eeUnavailable::CannotSave);
                self.retries.hold(RetryKey::Open);
                if let Some(task) = self.task_where(|a| matches!(a, Action::NewKeys { .. })) {
                    self.retries.hold(RetryKey::Task(task.id));
                }
            }
        }
    }

    async fn read_file(&mut self) -> Result<Option<account::StoredFile>, ()> {
        account::read_file(&self.who, self.store.read_file().await).map_err(|why| {
            self.forget();
            if matches!(why, Stop::StateUnreadable(_)) {
                self.unreadable = Unreadable::No;
            }
            let (problem, again) = stopped(why);
            self.problem = Some(problem);
            if again {
                self.retries.fail(RetryKey::Open);
            } else {
                self.retries.hold(RetryKey::Open);
            }
        })
    }

    /// Reads the file, and asks the secret store while the file's state can already be used.
    async fn open(&mut self) {
        let Ok(file) = self.read_file().await else {
            return;
        };
        if let Some(file) = file
            && self.device.is_none()
            && let Opening::Held { device, .. } =
                account::open(&self.who, Some(file), Err(StoreError::Locked))
        {
            self.device = Some(*device);
            self.waiting_for_keys = true;
            self.need_sync = true;
        }
        let store = self.store.clone();
        self.secret = Some(Box::pin(
            async move { Kept::Secret(store.read_secret().await) },
        ));
    }

    /// The opening table, with the file as it is now that the secret store has answered.
    async fn opened(&mut self, secret: Result<Option<String>, StoreError>) {
        if secret == Err(StoreError::Locked) {
            self.secret_off = true;
        }
        let failed = match &secret {
            Err(error) => *error == StoreError::Failed,
            Ok(text) => text.as_deref().is_some_and(account::damaged_secret),
        };
        self.unreadable = self.unreadable.read(failed);
        let Ok(file) = self.read_file().await else {
            return;
        };
        // Keys made for a sign-in with a code are used only where there is nothing yet.
        let made = self.core.read(|state| state.e2ee.take_keys(&self.who));
        match account::open(&self.who, file, secret) {
            Opening::MakeKeys => {
                self.forget();
                self.make_keys(false, made);
            }
            Opening::Open(plan) => {
                self.held = None;
                let only_tidies = plan
                    .steps
                    .iter()
                    .all(|step| matches!(step.write, account::Write::Secret(_)));
                if plan.steps.is_empty() {
                    self.adopt(plan.then);
                } else if only_tidies {
                    // Taken at once: what the server says while the secret store writes is
                    // stored on this state, not on one from before it.
                    self.adopt(plan.then.clone());
                    self.tidy_secret(*plan);
                } else {
                    self.write_keys(*plan);
                }
            }
            Opening::Held { why, device } => {
                let fresh = self.device.is_none();
                self.device = Some(*device);
                self.waiting_for_keys = false;
                self.held = Some(why);
                self.problem = None;
                self.need_sync |= fresh;
                if stopped(why).1 {
                    self.retries.fail(RetryKey::Open);
                }
            }
            Opening::Stopped(why) => {
                self.forget();
                let (problem, again) = stopped(why);
                self.problem = Some(problem);
                if again {
                    self.retries.fail(RetryKey::Open);
                } else {
                    self.retries.hold(RetryKey::Open);
                }
            }
        }
    }

    fn adopt(&mut self, device: Option<Device>) {
        self.device = device;
        self.waiting_for_keys = false;
        self.held = None;
        self.problem = None;
        self.need_sync = true;
    }

    async fn apply_kept(&mut self, kept: Kept) {
        match kept {
            Kept::Secret(secret) => self.opened(secret).await,
            Kept::Written(Ok(device)) => self.adopt(device.map(|device| *device)),
            Kept::Tidied(Ok(())) => {}
            Kept::Tidied(Err(error)) => self.write_failed(error),
            Kept::Written(Err(error)) => self.write_failed(error),
        }
    }

    /// Keeps the run alive past its session while a removal it sent leaves keys to delete;
    /// otherwise lets go of a tap's hold.
    fn hold_for_removal(&mut self) {
        self.removal_sent &= self.device.is_none() && self.problem.is_some()
            || self
                .task_where(|a| matches!(a, Action::RemoveSelf | Action::DeleteKeys))
                .is_some();
        let owed = self.removal_sent;
        self.core.read(|state| state.e2ee.set_leaving(owed));
    }

    // Time limits

    /// Notes when each removal and each notice of a new device was first there.
    fn track(&mut self) {
        let Some(device) = &self.device else {
            return;
        };
        let now = Instant::now();
        let removing = &device.state.own().removing;
        self.removing_since
            .retain(|id, _| removing.iter().any(|r| r.device == *id));
        for removal in removing {
            self.removing_since
                .entry(removal.device.clone())
                .or_insert((now, false));
        }
        for task in device.state.todo() {
            if matches!(task.action, Action::Tell { .. }) {
                self.told_since.entry(task.id).or_insert(now);
            }
        }
    }

    /// Whether a removal has had its time: the session no longer waits for it.
    fn overdue(&self, device: &str) -> bool {
        self.removing_since
            .get(device)
            .is_some_and(|(since, _)| since.elapsed() >= END_LIMIT)
    }

    /// A removal whose time is up: the call under way, which may be its own and not end for
    /// long, is given up once, so that the session is ended now.
    fn cut_short_overdue(&mut self) {
        let ends: Vec<String> = device_todo(&self.device)
            .iter()
            .filter_map(|task| match &task.action {
                Action::EndSession { device } => Some(device.clone()),
                _ => None,
            })
            .filter(|device| self.overdue(device))
            .collect();
        for device in ends {
            if let Some((_, acted)) = self.removing_since.get_mut(&device)
                && !std::mem::replace(acted, true)
                && self.drop_call()
            {
                self.need_sync = true;
            }
        }
    }

    // Starting work

    fn task_where(&self, wanted: impl Fn(&Action) -> bool) -> Option<Task> {
        let state = &self.device.as_ref()?.state;
        state
            .todo()
            .iter()
            .find(|task| wanted(&task.action))
            .cloned()
    }

    fn has_task(&self, id: u64) -> bool {
        device_todo(&self.device).iter().any(|task| task.id == id)
    }

    fn keys_usable(&self) -> bool {
        !self.waiting_for_keys && self.held.is_none()
    }

    /// Starts what can be started. True if something was done at once, so there may be more.
    async fn step(&mut self) -> bool {
        let reopen = self.device.is_none()
            || matches!(self.held, Some(Stop::KeysUnreadable(StoreError::Failed)));
        if reopen && self.secret.is_none() && !self.secret_off && self.retries.due(RetryKey::Open) {
            self.open().await;
        }
        let Some(device) = &self.device else {
            return false;
        };
        let own = device.state.own();
        let (status, own) = (own.status, own.device.clone());
        if self.need_sync && status != Status::Removed {
            if self.server.is_none() && self.retries.due(RetryKey::Sync) {
                self.sync();
            }
            return false;
        }
        if self.server.is_none() && self.register_after_sign_in() {
            return false;
        }
        if self.server.is_none() && self.read_beside() {
            return false;
        }
        let todo: Vec<Task> = device_todo(&self.device)
            .iter()
            .filter(|task| has_runner(&task.action))
            // A removal given up for now does not keep the session alive, and what can't be
            // handed back does not hold up the records.
            .filter(|task| {
                !matches!(
                    task.action,
                    Action::RemoveEntry { .. }
                        | Action::HandBackEntries { .. }
                        | Action::HandBackList { .. }
                ) || !(self.retries.held(RetryKey::Task(task.id))
                    || self.retries.held(records::pause_of(task)))
            })
            .filter(|task| !self.left_behind(&task.action))
            .cloned()
            .collect();
        // The chats someone waits for are read once nothing that comes before them can be
        // started, and the others once nothing else can.
        let mut read_waited = false;
        for task in &todo {
            if !read_waited && comes_after_reading(&task.action) {
                read_waited = true;
                if self.server.is_none() && self.read_chat(false) {
                    return false;
                }
            }
            let overdue = match &task.action {
                Action::EndSession { device } => self.overdue(device),
                _ => false,
            };
            if !self.retries.due(RetryKey::Task(task.id))
                || !self.retries.due(records::pause_of(task))
                || todo.iter().any(|other| {
                    waits_for(&task.action, &other.action)
                        && self.holds_up(&task.action, &other.action)
                        && !(overdue && matches!(other.action, Action::RemoveEntry { .. }))
                })
            {
                continue;
            }
            match &task.action {
                Action::NewKeys { keep_old } if self.secret.is_none() && self.keys_usable() => {
                    self.make_keys(*keep_old, None);
                }
                Action::DeleteKeys if self.secret.is_none() && self.keys_usable() => {
                    let plan = self
                        .device
                        .clone()
                        .and_then(|device| account::delete_keys(device, task.id).ok());
                    match plan {
                        Some(plan) => self.write_keys(plan),
                        None => self.retries.hold(RetryKey::Task(task.id)),
                    }
                }
                Action::DeleteState if self.secret.is_none() && self.keys_usable() => {
                    let Some(plan) = self.device.as_ref().map(account::delete_state) else {
                        return false;
                    };
                    if self.commit(plan).await {
                        self.forget();
                        self.retries = Retries::default();
                    }
                    return true;
                }
                Action::FetchLists { user } if self.server.is_none() => {
                    if *user == self.who.user() {
                        self.need_sync = true;
                        return self.change(Event::Did { id: task.id }).await;
                    }
                    self.fetch_lists(task.id, user.clone());
                }
                Action::Register { identity } if self.server.is_none() => {
                    if identity.is_none() && self.is_registered() {
                        return self.change(Event::Did { id: task.id }).await;
                    }
                    self.register(Some(task.id), identity.clone());
                }
                Action::StartList { generation, .. } if self.server.is_none() => {
                    // Registered before the first list, so the server knows the session.
                    if self.is_registered() {
                        self.create_list(task.id, *generation);
                    } else {
                        self.register(Some(task.id), None);
                    }
                }
                Action::FetchNote if self.server.is_none() && self.keys_usable() => {
                    self.fetch_note(task.id);
                }
                Action::AddEntry { device } if self.server.is_none() && self.keys_usable() => {
                    self.look_to_add(task.id, device.clone());
                }
                Action::RemoveEntry { .. } if self.server.is_none() => {
                    self.look_to_unlist(task.id);
                }
                Action::WriteNote { device } if self.unwanted(device) => {}
                Action::WriteNote { device } if self.server.is_none() && self.keys_usable() => {
                    self.look_to_note(task.id, device.clone());
                }
                Action::RemoveSelf if self.server.is_none() && self.keys_usable() => {
                    self.look_to_leave(task.id);
                }
                Action::DeleteOwnSeal { key } if self.server.is_none() => {
                    self.delete_seal(task.id, key.clone());
                }
                Action::SignRecord { .. }
                | Action::HandBackRecords { .. }
                | Action::HandBackEntries { .. }
                | Action::HandBackList { .. }
                    if self.server.is_none() && self.chat_task(task).await =>
                {
                    return true;
                }
                Action::EndSession { device } if self.server.is_none() && *device != own => {
                    self.end_other(task.id, device.clone());
                }
                Action::EndSession { .. } if self.server.is_none() => {
                    let session = &self.key.session.session;
                    let mine = self
                        .device
                        .as_ref()
                        .and_then(|device| device.registered.as_ref())
                        .is_some_and(|reg| reg.device == own && reg.session == *session);
                    // In any other session the person signed in again after being removed.
                    if !mine {
                        return self.change(Event::Did { id: task.id }).await;
                    }
                    self.end_session(task.id);
                }
                _ => {}
            }
        }
        if !read_waited && self.server.is_none() && self.read_chat(false) {
            return false;
        }
        if self.server.is_none() && self.read_chat(true) {
            return false;
        }
        if self.server.is_none() {
            self.post_recovery();
        }
        // Older messages come after everything else, and only with the server free.
        self.server.is_none() && self.send_older()
    }

    fn is_registered(&self) -> bool {
        self.device.as_ref().is_some_and(|device| {
            device.registered.as_ref().is_some_and(|registered| {
                registered.session == self.key.session.session
                    && registered.device == device.state.own().device
            })
        })
    }

    fn sync(&mut self) {
        self.need_sync = false;
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            Answered::Me(answered(backend.e2ee_controller_get_me(&session)).await)
        }));
    }

    fn fetch_lists(&mut self, task: u64, user: String) {
        let Ok(id) = uuid::Uuid::parse_str(&user) else {
            self.retries.hold(RetryKey::Task(task));
            return;
        };
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_controller_get_lists(&session, Some(vec![id]));
            let result = answered(call).await;
            Answered::Lists { task, user, result }
        }));
    }

    /// The request that registers this device's keys for the session, with the consent for the
    /// list whose entry 1 has the hash `identity`. `None` if it can't be written.
    fn registration(&self, identity: Option<&str>) -> Option<wire::RegisterEeDeviceDto> {
        let keys = self.device.as_ref()?.keys()?;
        let user = user_id(self.who.user())?;
        let session = uuid::Uuid::parse_str(&self.key.session.session).ok()?;
        let (sign, seal) = (keys.signing_key(), keys.seal_secret().public());
        let consent = match identity {
            Some(identity) => {
                let list = self
                    .lists
                    .iter()
                    .find(|list| mark(list).as_deref() == Some(identity))?;
                Some(sign.consent(user, list.identity(), Role::App, &seal))
            }
            None => None,
        };
        let proof = sign.sign_session(user, SessionId::new(session.into_bytes()), Role::App, &seal);
        let mut body = json!({
            "signKey": base64url(sign.public().as_bytes()),
            "sealKey": base64url(seal.as_bytes()),
            "proof": base64url(&proof),
        });
        if let Some(consent) = consent {
            body["consent"] = Value::String(base64url(&consent));
        }
        serde_json::from_value(body).ok()
    }

    /// False if nothing could be started.
    fn register(&mut self, task: Option<u64>, identity: Option<String>) -> bool {
        let key = task.map_or(RetryKey::SignIn, RetryKey::Task);
        let Some(device) = &self.device else {
            return false;
        };
        // Keys that can't be had are waited for, not tried.
        if device.keys().is_none() {
            return false;
        }
        let Some(body) = self.registration(identity.as_deref()) else {
            // The list to consent to is not at hand: read it again.
            self.need_sync = true;
            self.retries.fail(key);
            return false;
        };
        let registered = Registered {
            session: self.key.session.session.clone(),
            device: device.state.own().device.clone(),
            identity: identity.unwrap_or_default(),
        };
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_controller_register_device(&session, body);
            let result = answered(call).await.map(drop);
            Answered::Registered {
                task,
                registered,
                result,
            }
        }));
        true
    }

    /// A listed device in a new session registers again, so the server knows which session is
    /// its own. Waiting and starting devices get the task from the rules.
    fn register_after_sign_in(&mut self) -> bool {
        let Some(device) = &self.device else {
            return false;
        };
        if device.state.own().status != Status::Listed
            || self.is_registered()
            || self.sign_in_refused
            || !self.retries.due(RetryKey::SignIn)
            || self
                .task_where(|a| matches!(a, Action::Register { .. }))
                .is_some()
        {
            return false;
        }
        let first = newest_own(&device.state)
            .and_then(|list| list.entries.first())
            .map(|entry| entry.hash.clone())
            .filter(|hash| {
                self.lists
                    .iter()
                    .any(|list| mark(list).as_ref() == Some(hash))
            });
        self.register(None, first)
    }

    fn create_list(&mut self, task: u64, generation: u64) {
        let Some(keys) = self.device.as_ref().and_then(Device::keys) else {
            return;
        };
        let list = user_id(self.who.user())
            .zip(u32::try_from(generation).ok())
            .and_then(|(user, generation)| {
                let seal = keys.seal_secret().public();
                List::start(user, generation, &keys.signing_key(), &seal, &[]).ok()
            });
        let body: Option<wire::CreateEeListDto> = list.and_then(|list| {
            serde_json::from_value(json!({ "entries": base64url(list.bytes()) })).ok()
        });
        let Some(body) = body else {
            self.retries.hold(RetryKey::Task(task));
            return;
        };
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_controller_create_list(&session, body);
            let result = answered(call).await.map(drop);
            Answered::Created { task, result }
        }));
    }

    fn end_session(&mut self, task: u64) {
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_end_session(&session, session.session.clone());
            let result = match answered(call).await {
                Ok(_) => Ok(()),
                // A session that was ended already, its answer lost, is refused from then on.
                Err(E2eeCallError::Failed {
                    status: Some(401 | 404),
                    ..
                }) => Ok(()),
                Err(error) => Err(error),
            };
            Answered::Ended { task, result }
        }));
    }

    // What a call brought

    async fn apply_answer(&mut self, answered: Answered) {
        if answered.session_changed() {
            // Whose run this is gets looked at again.
            self.core.read(|state| state.e2ee.wake());
        }
        match answered {
            Answered::Older(brought) => self.older_brought(brought).await,
            Answered::Chat(brought) => self.chat_brought(*brought).await,
            Answered::Recovery(result) => self.recovery_posted(result).await,
            Answered::Me(Ok(me)) => {
                self.synced(me).await;
            }
            Answered::Me(Err(error)) => {
                self.need_sync = true;
                if let Refusal::Off = refusal(&error) {
                    self.off = true;
                } else {
                    self.retries.fail(RetryKey::Sync);
                }
            }
            Answered::Sessions(result) => self.read_sessions(result),
            Answered::Other { user, result } => match result {
                Ok(rows) => {
                    // A write that fails puts the user back among those to read.
                    self.listed(None, user, rows).await;
                    self.reading = None;
                }
                Err(_) => {
                    self.reading = None;
                    // Lists a key waits for are asked for again by themselves.
                    match uuid::Uuid::parse_str(&user) {
                        Ok(id) if self.opening.awaiting.contains(&user) => {
                            self.retries.fail(RetryKey::Lists(id));
                            self.others.insert(user);
                        }
                        _ => {
                            self.unread.insert(user);
                        }
                    }
                }
            },
            Answered::AddLook {
                task,
                device,
                result,
            } => match result {
                Ok((me, sessions)) => self.add(task, &device, me, sessions).await,
                Err(error) => self.refused(task, &error).await,
            },
            Answered::Added { task, result } => self.added(task, result).await,
            Answered::SealDeleted { task, result } => match result {
                Ok(()) => self.done(task).await,
                Err(error) => self.refused(task, &error).await,
            },
            Answered::NoteLook {
                task,
                device,
                result,
            } => match result {
                Ok(me) => self.note(task, &device, me).await,
                Err(error) => self.refused(task, &error).await,
            },
            Answered::Noted { task, result } => self.noted(task, result).await,
            Answered::Note { task, result } => self.take_note(task, result).await,
            Answered::RemoveLook { task, result } => match result {
                Ok(me) => self.remove_self(task, me).await,
                // The server ends the session of a device it has taken off.
                Err(error) if self.removal_unanswered && session_over(&error) => {
                    self.finish_leaving().await;
                }
                Err(error) => self.not_removed(task, &error).await,
            },
            Answered::Removed { task, result } => match result {
                Ok(()) => self.done(task).await,
                // One refused before it was sent took nothing off.
                Err(error)
                    if session_over(&error)
                        && (self.removal_unanswered || error != E2eeCallError::NotSent) =>
                {
                    self.finish_leaving().await;
                }
                Err(error) => {
                    self.removal_unanswered |= maybe_taken(&error);
                    self.not_removed(task, &error).await;
                }
            },
            Answered::UnlistLook { task, result } => match result {
                Ok(me) => self.unlist(task, me).await,
                Err(error) => self.refused(task, &error).await,
            },
            Answered::Unlisted { task, result } => self.unlisted(task, result),
            Answered::OtherEnded { task, result } => match result {
                Ok(()) => {
                    // It is not waiting anymore, and the question wants to see it gone.
                    self.need_sync = true;
                    self.need_sessions = true;
                    self.done(task).await;
                }
                Err(error) => self.refused(task, &error).await,
            },
            Answered::Lists { task, user, result } => match result {
                Ok(rows) => {
                    self.listed(Some(task), user, rows).await;
                }
                Err(error) => self.refused(task, &error).await,
            },
            Answered::Registered {
                task,
                registered,
                result,
            } => match result {
                Ok(()) => self.registered(task, registered).await,
                Err(error) => match task {
                    Some(task) => {
                        let starting = self
                            .task_where(|a| matches!(a, Action::StartList { .. }))
                            .is_some_and(|found| found.id == task);
                        match refusal(&error) {
                            // The server has a list by now and wants a consent for it: reading
                            // it drops the task.
                            Refusal::Failed(_) if starting => {
                                self.need_sync = true;
                                self.retries.fail(RetryKey::Task(task));
                            }
                            _ => self.refused(task, &error).await,
                        }
                    }
                    None => match refusal(&error) {
                        Refusal::Retry | Refusal::NotOnDevice => {
                            self.retries.fail(RetryKey::SignIn);
                        }
                        Refusal::Off => self.off = true,
                        Refusal::Failed(_) => self.sign_in_refused = true,
                    },
                },
            },
            Answered::Created { task, result } => match result {
                Ok(()) => {
                    self.need_sync = true;
                    self.done(task).await;
                }
                // Another device started one first: reading it drops this task.
                Err(E2eeCallError::Failed { code, .. }) if code.as_deref() == Some("CONFLICT") => {
                    self.need_sync = true;
                    self.retries.fail(RetryKey::Task(task));
                }
                Err(error) => self.refused(task, &error).await,
            },
            Answered::Ended { task, result } => match result {
                Ok(()) => {
                    *self.ended = Some(self.key.session.session.clone());
                    // What is left needs no server, and the session is gone for the rest.
                    self.done(task).await;
                    if let Some(device) = &self.device
                        && self.task_where(|a| *a == Action::DeleteState).is_some()
                    {
                        let plan = account::delete_state(device);
                        if self.commit(plan).await {
                            self.forget();
                        }
                    }
                }
                Err(error) => self.refused(task, &error).await,
            },
        }
    }

    async fn done(&mut self, task: u64) {
        if self.has_task(task) && self.change(Event::Did { id: task }).await {
            self.retries.done(RetryKey::Task(task));
        }
    }

    async fn refused(&mut self, task: u64, error: &E2eeCallError) {
        let refused = refusal(error);
        if let Refusal::Off = refused {
            self.off = true;
            return;
        }
        // A task that is gone meanwhile has no use for the answer.
        let Some(found) = device_todo(&self.device)
            .iter()
            .find(|t| t.id == task)
            .cloned()
        else {
            return;
        };
        match refused {
            Refusal::Failed(why) => {
                log::warn!("e2ee: a task was refused ({}: {why})", kind(&found.action));
                if self.change(Event::Failed { id: task, why }).await {
                    self.retries.done(RetryKey::Task(task));
                }
            }
            Refusal::NotOnDevice => {
                self.forget_registration().await;
                self.retries.fail(RetryKey::Task(task));
            }
            _ => self.retries.fail(RetryKey::Task(task)),
        }
    }

    /// The session is registered again, as after a sign-in.
    async fn forget_registration(&mut self) {
        if let Some(mut next) = self.device.clone() {
            next.registered = None;
            self.commit(account::save(next)).await;
        }
    }

    async fn registered(&mut self, task: Option<u64>, registered: Registered) {
        let Some(mut next) = self.device.clone() else {
            return;
        };
        // Keys that were replaced meanwhile are not the ones registered.
        if next.state.own().device != registered.device {
            return;
        }
        next.registered = Some(registered);
        // Starting a list goes on: only a register task is done with this.
        if let Some(id) = task
            && next
                .state
                .todo()
                .iter()
                .any(|t| t.id == id && matches!(t.action, Action::Register { .. }))
        {
            let _answer = next.apply(Event::Did { id });
        }
        if self.commit(account::save(next)).await {
            self.retries
                .done(task.map_or(RetryKey::SignIn, RetryKey::Task));
        }
    }

    /// True if what was read is stored.
    async fn synced(&mut self, me: wire::EeMeResponseDto) -> bool {
        self.sealed = me.sealed;
        self.server_now = u64::try_from(me.now).unwrap_or(0);
        let user = self.who.user().to_owned();
        let rows: Vec<(u64, &str)> = me
            .lists
            .iter()
            .map(|list| (list.generation.get(), list.entries.as_str()))
            .collect();
        let mine = user.clone();
        let stored = match read_lists(&user, &rows).await {
            Err(too_new) => {
                self.bad_list = true;
                self.lists.clear();
                self.sessions.clear();
                self.change(Event::BadList { user, too_new }).await
            }
            Ok(lists) => {
                let facts = lists.iter().map(ListFact::of).collect();
                self.bad_list = false;
                self.lists = lists;
                self.sessions = me
                    .devices
                    .iter()
                    .map(|device| (device.id.clone(), device.session_id.clone()))
                    .collect();
                self.last_used = me
                    .devices
                    .iter()
                    .filter_map(|device| {
                        let at = device.last_used_at?.as_millisecond();
                        Some((device.id.clone(), u64::try_from(at).ok()?))
                    })
                    .collect();
                // Each session is asked about once for its name.
                for session in self.sessions.values().flatten() {
                    let known = self
                        .live
                        .as_ref()
                        .is_some_and(|live| live.contains_key(session));
                    if !known && self.named.insert(session.clone()) {
                        self.need_sessions = true;
                    }
                }
                let clock = self.core.now_ms() / 1000;
                let now = self.server_now;
                self.change(Event::Lists {
                    user,
                    lists: facts,
                    now,
                    clock,
                })
                .await
            }
        };
        if stored {
            let lists = self.lists.clone();
            self.lists_stored(&mine, &lists);
            self.retries.done(RetryKey::Sync);
            self.read_waiting(&me.devices);
            self.settle_pending_recovery();
            self.drop_stale_mark().await;
            self.drop_stale_move().await;
            self.end_stale_start().await;
        }
        stored
    }

    /// A start-over lives as long as its tap: one that the lists just read don't show is
    /// canceled.
    async fn end_stale_start(&mut self) {
        let starting = self
            .device
            .as_ref()
            .is_some_and(|device| device.state.own().starting.is_some());
        if starting && !self.starting_over {
            self.change(Event::CancelStartOver).await;
            // Keys asked for only for this start, which can't be stored, would be waited for
            // by everything else.
            if let Some(task) = self.task_where(|a| *a == Action::NewKeys { keep_old: true })
                && !self.can_keep_old_keys()
            {
                self.problem = None;
                self.retries.done(RetryKey::Open);
                self.done(task.id).await;
            }
        }
    }

    async fn listed(&mut self, task: Option<u64>, user: String, rows: Vec<wire::EeDeviceListDto>) {
        let rows: Vec<(u64, &str)> = rows
            .iter()
            .map(|list| (list.generation.get(), list.entries.as_str()))
            .collect();
        let of = user.clone();
        let mut read = Vec::new();
        let event = match read_lists(&user, &rows).await {
            Err(too_new) => Event::BadList { user, too_new },
            Ok(lists) => {
                let clock = self.core.now_ms() / 1000;
                let facts = lists.iter().map(ListFact::of).collect();
                read = lists;
                Event::Lists {
                    user,
                    lists: facts,
                    now: clock,
                    clock,
                }
            }
        };
        if self.change(event).await {
            self.lists_stored(&of, &read);
            if let Some(task) = task {
                self.done(task).await;
            }
        }
    }

    // What the screens read

    /// Publishes the view; gives when the question is to be looked at again.
    fn publish(&mut self) -> Option<Instant> {
        self.track();
        self.drop_stale_draft();
        self.drop_stale_recovery();
        let mut view = self.view();
        let now_ms = self.core.now_ms();
        let (question, notices, due) = self.core.read(|state| {
            let mut questions = state.e2ee.questions();
            let seen = question::Seen {
                starting: view.phase == E2eePhase::Starting,
                waiting: &view.waiting,
                devices: &view.devices,
                live: self
                    .live
                    .as_ref()
                    .map(|live| live.keys().map(String::as_str).collect()),
                offline: matches!(
                    state.connection,
                    ConnectionState::Offline | ConnectionState::Disconnected
                ),
                adding: self
                    .device
                    .iter()
                    .flat_map(|device| device.state.own().adding.keys())
                    .map(String::as_str)
                    .collect(),
                now: Instant::now(),
                now_ms,
            };
            let (question, due) = questions.update(&seen);
            (
                question,
                self.notices(&view.devices, questions.ready()),
                due,
            )
        });
        view.question = question;
        view.notices = notices;
        view.line = words::line(view.phase, self.secret_off).map(str::to_owned);
        view.can_retry = words::can_retry(view.phase);
        self.core.publish_e2ee(self.key.epoch, view);
        let now = Instant::now();
        let removals = self
            .removing_since
            .values()
            .map(|(since, _)| *since + END_LIMIT);
        let notices = self.told_since.values().map(|since| *since + NAME_WAIT);
        let later = removals.chain(notices).filter(|due| *due > now);
        later.chain(due).min()
    }

    /// The devices that can read now, and those this run let in.
    fn notices(&self, devices: &[E2eeDevice], ready: &[(String, String)]) -> Vec<E2eeNotice> {
        let Some(own) = self.device.as_ref().map(|d| &d.state.own().device) else {
            return Vec::new();
        };
        // A notice waits a moment for its device's name. One that "is ready" covers is left out.
        let told = device_todo(&self.device).iter().filter_map(|task| {
            let Action::Tell {
                what: Tell::DeviceAdded { device, .. },
            } = &task.action
            else {
                return None;
            };
            let key = format!("{own}:{}", task.id);
            if self.is_recovery_key(device) {
                // One that is off the list again opens nothing: nothing to say.
                if self.recovery_on_list().as_deref() != Some(device.as_str()) {
                    return None;
                }
                return Some(E2eeNotice {
                    key,
                    text: words::RECOVERY_ADDED.to_owned(),
                    action: Some(words::SEE_DEVICES.to_owned()),
                    danger: true,
                });
            }
            let added = devices.iter().find(|d| d.id == *device)?;
            if ready.iter().any(|(id, _)| id == device) {
                return None;
            }
            let known = added.session_id.as_deref().is_some_and(|session| {
                self.live
                    .as_ref()
                    .is_some_and(|live| live.contains_key(session))
            });
            let name = if known || self.live.is_some() && !self.names_coming() {
                added.name.as_str()
            } else if self
                .told_since
                .get(&task.id)
                .is_some_and(|since| since.elapsed() >= NAME_WAIT)
            {
                words::NEW_DEVICE
            } else {
                return None;
            };
            Some(E2eeNotice {
                key,
                text: words::can_read_now(name),
                action: None,
                danger: false,
            })
        });
        let ready = ready.iter().map(|(device, name)| E2eeNotice {
            key: format!("{own}:ready:{device}"),
            text: words::is_ready(name),
            action: None,
            danger: false,
        });
        told.chain(ready).collect()
    }

    /// Whether sessions are still to be read.
    fn names_coming(&self) -> bool {
        self.need_sessions || self.reading_sessions
    }

    /// The name of the session a listed device is in.
    fn device_name(&self, session: Option<&str>) -> String {
        match (&self.live, session) {
            (Some(live), Some(id)) if live.contains_key(id) => live[id].name.clone(),
            (None, Some(_)) => words::NEW_DEVICE.to_owned(),
            (_, Some(id)) if self.gone.contains(id) => words::SIGNED_OUT_DEVICE.to_owned(),
            (_, Some(_)) if self.names_coming() => words::NEW_DEVICE.to_owned(),
            _ => words::SIGNED_OUT_DEVICE.to_owned(),
        }
    }

    fn view(&self) -> E2eeView {
        if self.ended.as_ref() == Some(&self.key.session.session) {
            return E2eeView {
                phase: E2eePhase::Stopped(E2eeStopped::Removed),
                ..E2eeView::default()
            };
        }
        let Some(device) = &self.device else {
            let phase = self
                .problem
                .map_or(E2eePhase::Starting, E2eePhase::Unavailable);
            return E2eeView {
                phase,
                ways_out: self.ways_out(phase),
                ..E2eeView::default()
            };
        };
        let own = device.state.own();
        let phase = match (self.held, own.status) {
            (_, Status::Removed) => E2eePhase::Stopped(E2eeStopped::Removed),
            (Some(why), _) => E2eePhase::Unavailable(stopped(why).0),
            (None, Status::Unstarted) => E2eePhase::Starting,
            (None, Status::Waiting) => E2eePhase::Waiting,
            (None, Status::Listed) => E2eePhase::Listed,
            (None, Status::Stopped) => E2eePhase::Stopped(match device.state.stopped_by() {
                Some(StoppedBy::Forked) => E2eeStopped::Forked,
                _ => E2eeStopped::StartedOver,
            }),
        };
        let mut devices: Vec<E2eeDevice> = Vec::new();
        for entry in newest_own(&device.state)
            .into_iter()
            .flat_map(|list| &list.entries)
        {
            let before = devices.iter().position(|d| d.id == entry.device);
            let added_by = before.map(|at| devices.remove(at).added_by);
            // A recovery key is no device.
            if entry.kind == semaphore_e2ee::Kind::Remove || entry.role == Role::Recovery {
                continue;
            }
            let session_id = self.sessions.get(&entry.device).cloned().flatten();
            devices.push(E2eeDevice {
                id: entry.device.clone(),
                name: self.device_name(session_id.as_deref()),
                last_used_at_ms: self.last_used.get(&entry.device).copied(),
                session_id,
                role: entry.role,
                this_device: entry.device == own.device,
                added_by: added_by.unwrap_or_else(|| entry.by.clone()),
                removing: own.removing.iter().any(|r| r.device == entry.device),
                note: None,
                sending_older: false,
                can_send_older: false,
            });
        }
        // "Still being removed": past its time, or its session is ended already.
        for device in devices.iter_mut().filter(|device| device.removing) {
            let ending = device_todo(&self.device)
                .iter()
                .any(|task| matches!(&task.action, Action::EndSession { device: of } if *of == device.id));
            if self.overdue(&device.id) || !ending {
                device.note = Some(words::STILL_REMOVING.to_owned());
            }
        }
        for device in devices.iter_mut().filter(|device| !device.this_device) {
            device.sending_older = device_todo(&self.device).iter().any(
                |task| matches!(&task.action, Action::SealHistory { device: to } if *to == device.id),
            );
            let some_missing = self.older_missing(&device.id) == Some(true);
            if some_missing && !device.sending_older && device.note.is_none() {
                device.note = Some(words::SOME_NOT_SENT.to_owned());
            }
            device.can_send_older = phase == E2eePhase::Listed
                && device.role == semaphore_e2ee::Role::App
                && !device.sending_older
                && self.hand_over(&device.id).is_some();
            // Android stops the sending with the app.
            if device.sending_older && device.note.is_none() && cfg!(target_os = "android") {
                device.note = Some(words::OLDER_KEEP_OPEN.to_owned());
            }
        }
        for device in devices.iter_mut().filter(|device| !device.this_device) {
            if self.moving_from(&device.id) {
                device.note = Some(self.moving_words().to_owned());
            }
        }
        let ways_out = self.ways_out(phase);
        let doubt = ways_out
            .contains(&E2eeWayOut::UseServerDevices)
            .then(|| self.doubt())
            .flatten();
        E2eeView {
            ways_out,
            doubt,
            recovery: self.recovery_view(phase),
            older: self.older_view(phase),
            phase,
            device_id: Some(own.device.clone()),
            devices,
            waiting: self.waiting_view(),
            ..E2eeView::default()
        }
    }
}

fn device_todo(device: &Option<Device>) -> &[Task] {
    device.as_ref().map_or(&[], |device| device.state.todo())
}

fn newest_own(state: &State) -> Option<&semaphore_e2ee::rules::List> {
    state.person(&state.own().user)?.lists.last()
}

/// What a stopped opening shows, and whether it is tried again by itself.
fn stopped(why: Stop) -> (E2eeUnavailable, bool) {
    match why {
        Stop::StateUnreadable(_) => (E2eeUnavailable::KeysUnreadable, true),
        Stop::KeysUnreadable(error) => {
            (E2eeUnavailable::KeysUnreadable, error == StoreError::Failed)
        }
        Stop::KeysMissing => (E2eeUnavailable::KeysMissing, false),
        Stop::StateMissing => (E2eeUnavailable::StateMissing, false),
        Stop::StateDamaged => (E2eeUnavailable::StateDamaged, false),
        Stop::StateTooNew => (E2eeUnavailable::TooNew, false),
    }
}

impl Core {
    /// Where this device stands with encrypted chats.
    pub fn e2ee(&self) -> E2eeView {
        self.read(|state| state.e2ee.view.borrow().clone())
    }

    /// [`Self::e2ee`], told of every change.
    pub fn e2ee_changes(&self) -> watch::Receiver<E2eeView> {
        self.read(|state| state.e2ee.view.subscribe())
    }

    /// Runs the encrypted-chat device engine until [`Core::shutdown`]. A host runs at most one
    /// of these per core, beside [`Core::drive`], with where the device keeps its keys.
    pub async fn drive_e2ee(&self, store: Arc<dyn E2eeStore>) {
        self.expect_e2ee();
        let Some(backend) = self.services().map(|services| services.backend.clone()) else {
            return;
        };
        let mut signals = self.read(|state| state.e2ee.wake.subscribe());
        let mut ended = None;
        loop {
            signals.borrow_and_update();
            if self.read(|state| state.shutdown) {
                return;
            }
            match self.e2ee_key(&backend) {
                Some(key) => {
                    tokio::select! {
                        () = self.e2ee_session_run(&backend, &store, &key, &mut ended) => {}
                        () = async {
                            self.e2ee_gone(&backend, &key).await;
                            self.e2ee_left().await;
                        } => {}
                    }
                    self.publish_e2ee(key.epoch, E2eeView::default());
                }
                // Signed in with a session that can't have keys: whether DMs wait for the
                // engine is still the server's to say.
                None if self.e2ee_signed_in() => {
                    let (setting, _read) = watch::channel((0, false));
                    let epoch = self.read(|state| state.session_epoch);
                    tokio::select! {
                        () = self.e2ee_setting(&backend, &store, epoch, setting) => {}
                        changed = signals.changed() => if changed.is_err() {
                            return;
                        },
                    }
                }
                None => {
                    if signals.changed().await.is_err() {
                        return;
                    }
                }
            }
        }
    }

    fn e2ee_signed_in(&self) -> bool {
        self.read(|state| matches!(state.session, SessionState::SignedIn { .. }))
    }

    fn publish_e2ee(&self, epoch: u64, view: E2eeView) {
        // Asked first: a write does more than publishing.
        if self.read(|state| state.e2ee.shows(&view)) {
            return;
        }
        self.write(|state, _| {
            // A run of an earlier session says nothing anymore.
            if state.session_epoch == epoch && state.e2ee.publish(view) {
                state.view_changed(ViewKey::E2ee);
            }
        });
    }

    pub(crate) fn e2ee_key(&self, backend: &Arc<dyn Backend>) -> Option<Key> {
        let epoch = self.read(|state| {
            matches!(state.session, SessionState::SignedIn { .. }).then_some(state.session_epoch)
        })?;
        let session = backend.e2ee_session()?;
        Some(Key { epoch, session })
    }

    /// Returns once `key` is not the current session, or the core is shut down.
    async fn e2ee_gone(&self, backend: &Arc<dyn Backend>, key: &Key) {
        let mut signals = self.read(|state| state.e2ee.wake.subscribe());
        loop {
            signals.borrow_and_update();
            if self.read(|state| state.shutdown) || self.e2ee_key(backend).as_ref() != Some(key) {
                return;
            }
            if signals.changed().await.is_err() {
                return;
            }
        }
    }

    /// A sign-out that has told the server goes on without the session, which the server ends
    /// for it: what is left needs only the store. Not when the core is shut down.
    async fn e2ee_left(&self) {
        let (mut leaving, mut signals) =
            self.read(|state| (state.e2ee.leaving(), state.e2ee.wake.subscribe()));
        let done = async {
            loop {
                signals.borrow_and_update();
                if !*leaving.borrow_and_update() || self.read(|state| state.shutdown) {
                    return;
                }
                tokio::select! {
                    changed = leaving.changed() => if changed.is_err() {
                        return;
                    },
                    changed = signals.changed() => if changed.is_err() {
                        return;
                    },
                }
            }
        };
        // A limit, so that another session's run is not kept waiting.
        let _ = timeout(LEAVE_LIMIT, done).await;
    }

    /// One session: the server's setting is read beside the account's run, which goes on only
    /// while the setting is on.
    async fn e2ee_session_run(
        &self,
        backend: &Arc<dyn Backend>,
        store: &Arc<dyn E2eeStore>,
        key: &Key,
        ended: &mut Option<String>,
    ) {
        let (setting, read) = watch::channel((0u64, false));
        let (asks, mut asked) = tokio::sync::mpsc::unbounded_channel();
        self.write(|state, _| {
            if state.session_epoch == key.epoch {
                state.e2ee.asks = Some(asks);
            }
        });
        tokio::select! {
            () = self.e2ee_setting(backend, store, key.epoch, setting) => {}
            () = self.e2ee_account(backend, store, key, ended, read, &mut asked) => {}
        }
    }

    fn e2ee_need(&self, epoch: u64, need: Need) {
        self.write(|state, _| {
            if state.session_epoch == epoch {
                state.e2ee.set_need(need);
            }
        });
    }

    /// Reads whether the server has encrypted chats: at the start and at each reconnect.
    /// Whether DMs go through the engine follows from it, and from what is kept for `kept`.
    async fn e2ee_setting(
        &self,
        backend: &Arc<dyn Backend>,
        store: &Arc<dyn E2eeStore>,
        epoch: u64,
        setting: watch::Sender<(u64, bool)>,
    ) {
        // The file is the signed-in user's on this server, with or without a session id.
        let address = || {
            let session = backend.e2ee_session();
            session
                .map(|session| session.address)
                .or_else(|| backend.e2ee_address())
        };
        // Anything but "no file" is a file. With another account's token, or no name to look
        // by, there is no telling that nothing is kept.
        let has_file = async || {
            let me = self.read(|state| state.me_id().to_owned());
            let session = backend.e2ee_session();
            if session.is_some_and(|session| session.user != me) {
                return true;
            }
            let Some(address) = address() else {
                return false;
            };
            let who = Account::new(&address, &me);
            me.is_empty() || !matches!(store.read_file(&who).await, Ok(None))
        };
        let can_look = address().is_some();
        if matches!(self.dm_need(), Need::Unknown { .. }) {
            let known = if has_file().await {
                Need::Engine
            } else {
                Need::Unknown { no_file: can_look }
            };
            self.e2ee_need(epoch, known);
        }
        let mut asked = 0;
        let mut signals = self.read(|state| state.e2ee.wake.subscribe());
        let mut retries = Retries::default();
        let mut read_at = None;
        loop {
            let began = Instant::now();
            let counts = *signals.borrow_and_update();
            let reconnects = counts.reconnects;
            let waited_for = std::mem::replace(&mut asked, counts.asked) != counts.asked;
            let suspended = self.read(|state| state.connection == ConnectionState::Suspended);
            let new = read_at != Some((reconnects, counts.reread));
            if new {
                retries = Retries::default();
            }
            let again = retries.0.contains_key(&RetryKey::Settings)
                && (retries.due(RetryKey::Settings) || waited_for);
            if !suspended && (new || again) {
                read_at = Some((reconnects, counts.reread));
                let call = backend.instance_controller_get_public_settings();
                let mut waiting = self.read(|state| state.e2ee.waiting()).subscribe();
                let hurried = async {
                    let _ = waiting.wait_for(|waiting| *waiting > 0).await;
                    tokio::time::sleep_until(began + WAITED_CALL_LIMIT).await;
                };
                let answer = tokio::select! {
                    biased;
                    answer = timeout(CALL_LIMIT, call) => answer,
                    // A DM waits for this: it is asked anew.
                    () = hurried => {
                        read_at = None;
                        continue;
                    }
                };
                match answer {
                    Ok(Ok(settings)) => {
                        retries.done(RetryKey::Settings);
                        let on = settings.encrypted_dms == Some(true);
                        // A session without keys says nothing against one that had them.
                        let need = if on || has_file().await {
                            Some(Need::Engine)
                        } else if can_look || matches!(self.dm_need(), Need::Unknown { .. }) {
                            Some(Need::None)
                        } else {
                            None
                        };
                        if let Some(need) = need {
                            self.e2ee_need(epoch, need);
                        }
                        setting.send_modify(|read| *read = (read.0 + 1, on));
                    }
                    // What was read before stands.
                    _ => retries.fail(RetryKey::Settings),
                }
                continue;
            }
            let next = retries.next(began);
            tokio::select! {
                changed = signals.changed() => if changed.is_err() {
                    return;
                },
                () = at(next) => {}
            }
        }
    }

    async fn e2ee_account(
        &self,
        backend: &Arc<dyn Backend>,
        store: &Arc<dyn E2eeStore>,
        key: &Key,
        ended: &mut Option<String>,
        mut setting: watch::Receiver<(u64, bool)>,
        asks: &mut Asks,
    ) {
        loop {
            let on = setting.wait_for(|read| read.1);
            if self.e2ee_keep(store, key, asks, on).await.is_err() {
                return;
            }
            let mut while_on = setting.clone();
            let off = tokio::select! {
                () = self.e2ee_open_account(backend, store, key, ended, asks) => true,
                read = while_on.wait_for(|read| !read.1) => {
                    if read.is_err() {
                        return;
                    }
                    false
                }
            };
            self.publish_e2ee(key.epoch, E2eeView::default());
            // The server refused a call although its setting reads on: the next reading decides.
            if off {
                setting.borrow_and_update();
                let next = setting.changed();
                if self.e2ee_keep(store, key, asks, next).await.is_err() {
                    return;
                }
            }
        }
    }

    /// Answers writes while the account doesn't run, because the server has encrypted chats off
    /// or hasn't said: from the stored state alone, which is opened for the first write that
    /// asks. No key is read and the server is not asked. Ends with `until`, which is looked at
    /// before each write; a write begun is finished.
    async fn e2ee_keep<T>(
        &self,
        store: &Arc<dyn E2eeStore>,
        key: &Key,
        asks: &mut Asks,
        until: impl Future<Output = T>,
    ) -> T {
        let who = Account::new(&key.session.address, &key.session.user);
        let mut kept: Option<(Box<dyn E2eeAccountStore>, Device)> = None;
        tokio::pin!(until);
        loop {
            let ask = tokio::select! {
                biased;
                done = &mut until => return done,
                Some(ask) = asks.recv() => ask,
            };
            if kept.is_none()
                && let Ok(account) = store.open(&who).await
            {
                let file = account::read_file(&who, account.read_file().await);
                if let Ok(Some(file)) = file
                    && let Opening::Held { device, .. } =
                        account::open(&who, Some(file), Err(StoreError::Locked))
                {
                    self.set_drawn(key.epoch, gate::drawn(&device.state));
                    kept = Some((account, *device));
                }
            }
            let Some((account, device)) = &mut kept else {
                gate::no_state(ask);
                continue;
            };
            match gate::serve(self, key.epoch, &**account, device, ask).await {
                Ok(Some(next)) => *device = next,
                Ok(None) => {}
                Err(error) => {
                    log::warn!("e2ee: a write failed ({error})");
                    kept = None;
                }
            }
        }
    }

    /// Takes the account's lock and runs it. Returns only if the server says it has no
    /// encrypted chats.
    async fn e2ee_open_account(
        &self,
        backend: &Arc<dyn Backend>,
        store: &Arc<dyn E2eeStore>,
        key: &Key,
        ended: &mut Option<String>,
        asks: &mut Asks,
    ) {
        let who = Account::new(&key.session.address, &key.session.user);
        let mut signals = self.read(|state| state.e2ee.wake.subscribe());
        let mut retries = Retries::default();
        let mut nudges = signals.borrow().nudges;
        let account = loop {
            let began = Instant::now();
            let now = signals.borrow_and_update().nudges;
            if now != nudges {
                nudges = now;
                retries = Retries::default();
            }
            if retries.due(RetryKey::Lock) {
                let unavailable = match store.open(&who).await {
                    Ok(account) => break account,
                    Err(StoreError::OtherRun) => E2eeUnavailable::OtherRun,
                    Err(_) => E2eeUnavailable::CannotSave,
                };
                retries.fail(RetryKey::Lock);
                self.publish_e2ee(
                    key.epoch,
                    E2eeView {
                        phase: E2eePhase::Unavailable(unavailable),
                        ..E2eeView::default()
                    },
                );
            }
            let next = retries.next(began);
            tokio::select! {
                // Open elsewhere, or not to be saved: there is no state to write by.
                Some(ask) = asks.recv() => gate::no_state(ask),
                changed = signals.changed() => if changed.is_err() {
                    return;
                },
                () = at(next) => {}
            }
        };
        let (way, taps) = tokio::sync::mpsc::unbounded_channel();
        let asked_again = signals.borrow().retries;
        // Joins of connections that are gone bring no repair; the one that is up does.
        let before = self.read(|state| {
            if state.rooms.is_some_and(|rooms| rooms.joined) {
                0
            } else {
                state.e2ee.wake.borrow().reconnects
            }
        });
        Run {
            _way: TapWay::open(self, key.clone(), way),
            taps,
            asked_again,
            waiting: Vec::new(),
            sealed: false,
            server_now: 0,
            live: None,
            need_sessions: false,
            reading_sessions: false,
            shown: HashMap::new(),
            last_used: HashMap::new(),
            named: HashSet::new(),
            removal_sent: false,
            removal_unanswered: false,
            removing_since: HashMap::new(),
            told_since: HashMap::new(),
            gone: HashSet::new(),
            others: BTreeSet::new(),
            unread: BTreeSet::new(),
            reading: None,
            bad_list: false,
            starting_over: false,
            core: self,
            asks,
            backend: backend.clone(),
            key,
            who,
            store: Arc::from(account),
            ended,
            nudges,
            signals,
            device: None,
            waiting_for_keys: false,
            held: None,
            problem: None,
            secret_off: false,
            unreadable: Unreadable::No,
            lists: Vec::new(),
            sessions: HashMap::new(),
            need_sync: false,
            sign_in_refused: false,
            off: false,
            retries: Retries::default(),
            server: None,
            opening: Default::default(),
            chats: Default::default(),
            history: history::History::new(before),
            recovering: None,
            typed: None,
            recovery_wait: None,
            secret: None,
        }
        .run()
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_retry_that_falls_due_during_the_work_is_still_waited_for() {
        let mut retries = Retries::default();
        retries.fail(RetryKey::Sync);
        let began = Instant::now();
        tokio::time::advance(Duration::from_secs(2)).await;
        assert!(retries.next(began).is_some_and(|due| due <= Instant::now()));
        assert_eq!(retries.next(Instant::now()), None);
    }
}

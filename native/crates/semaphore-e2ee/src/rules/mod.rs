//! The rules of an encrypted chat: what state a chat is in, what may be sent and how, and what a
//! device does with lists, records, headers, taps and notes.
//!
//! Pure: no network, clock, storage or randomness. An app keeps one [`State`] per account.
//! [`State::apply`] takes an [`Event`] and gives the state back only when it was saved
//! ([`Unsaved::save`]). The work to do is in the state ([`State::todo`]) until it is seen to be
//! done. [`State::outgoing`] is asked at the moment of every send, retries included, and what
//! posts a message wants the [`Release`] made from its answer. The state holds no message
//! contents and no key.
//!
//! What a chat is, is computed from the facts in the state ([`State::mode`]); only a tap on this
//! device makes one readable that was ever encrypted.
//!
//! The rules work on [`facts`]: what is left of a list, a record or a header after its reader
//! passed it. Ids and hashes are the strings they are in JSON. `tests/vectors/rules.json` holds
//! every implementation to the same cases.
//!
//! Two limits of the handover note:
//!
//! - `left_out` counts chats. People cut from a full note are not counted: the new device learns
//!   their lists and doubts from the server and from headers, as for anybody it has not met.
//! - The order of contact, which decides what a full note cuts, can be moved by others (a header
//!   shown again, many accounts writing). It decides only what is cut; a cut chat is counted and
//!   stays held.
//!
//! What compiles not:
//!
//! ```compile_fail
//! use semaphore_e2ee::rules::{Event, State};
//! let state = State::new("me".into(), "d1".into(), "s".into());
//! let unsaved = state.apply(Event::TapThatWasMe);
//! let tasks = unsaved.todo(); // no state before it is saved
//! ```
//!
//! ```compile_fail
//! use semaphore_e2ee::rules::{Event, State};
//! let state = State::new("me".into(), "d1".into(), "s".into());
//! let unsaved = state.apply(Event::TapThatWasMe);
//! let tasks = state.todo(); // `apply` took the state
//! ```
//!
//! ```compile_fail
//! fn copy<T: Clone>() {}
//! copy::<semaphore_e2ee::rules::Plan>();
//! ```
//!
//! ```compile_fail
//! use semaphore_e2ee::rules::{Record, RecordFact, RecordKind};
//! let record = Record {
//!     number: 1,
//!     hash: "h".into(),
//!     kind: RecordKind::Off,
//!     user: "me".into(),
//!     device: "d1".into(),
//!     generation: 1,
//!     bytes: String::new(),
//! };
//! let fact = RecordFact(record); // no fact by hand
//! ```

mod chat;
mod facts;
mod header;
mod outgoing;
mod own;
mod person;
mod save;
mod switch;
#[cfg(test)]
mod tests;

pub use chat::Mode;
pub use facts::{
    ConsentFact, Entry, HeaderFact, ListFact, Note, NoteFact, RecordFact, read_records,
};
pub use outgoing::{
    Blocked, Gate, KEY_SECONDS, KEY_USES, Opening, Plan, Release, STALE_ROUNDS, Seals, Seen,
};
pub use own::Ask;
pub use save::Unsaved;

use crate::Role;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use switch::off;

/// A user, device, chat or message id, as it is written in JSON.
pub type Id = String;
/// A hash or public key, as it is written in JSON.
pub type Mark = String;

/// The form the state is saved in. Raised when a saved state would be read wrongly.
pub const STATE_VERSION: u64 = 3;
/// The largest number in a saved state: what every implementation can hold exactly.
pub const MAX_NUMBER: u64 = (1 << 53) - 1;
/// The most often a bad seal of one key is deleted to be made again.
pub const BAD_SEAL_TRIES: u64 = 3;

const MAX_LISTS: usize = 16;
/// The most heads remembered per person: those named and not reached, and those contradicted.
const MAX_CLAIMS: usize = 16;
/// The most entries in all lists of one person that are not gone by.
const MAX_OLDER_ENTRIES: usize = 4096;
const MAX_RECORDS: usize = 1000;
const MAX_BAD_KEYS: usize = 1000;
const MAX_REMOVING: usize = 1024;
const MAX_ADDING: usize = 10;
const MAX_REFUSED: usize = 20;

/// A field that may be `null` but not missing.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

/// A limit of 2.1.
fn cap(limit: usize) -> usize {
    if off("limits") { usize::MAX } else { limit }
}

fn bump(number: u64) -> u64 {
    number.saturating_add(1).min(MAX_NUMBER)
}

/// Why a saved state was not loaded. The app says so and waits: it never starts from nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    #[error("written by a newer version")]
    TooNew,
    #[error("damaged")]
    Damaged,
}

/// Give a state of the version before the fields it has no trace of. What is not shaped as
/// expected is left for the reader to refuse.
fn upgrade(value: &mut serde_json::Value) {
    use serde_json::{Value, json};
    let Some(root) = value.as_object_mut() else {
        return;
    };
    root.insert("v".into(), json!(STATE_VERSION));
    root.insert("contacts".into(), json!(0));
    if let Some(own) = root.get_mut("own").and_then(Value::as_object_mut) {
        own.insert("left_out".into(), json!(0));
    }
    let people = root.get_mut("people").and_then(Value::as_object_mut);
    for person in people.into_iter().flat_map(|people| people.values_mut()) {
        if let Some(person) = person.as_object_mut() {
            person.insert("met".into(), json!(0));
        }
    }
}

/// Everything one account on one device remembers for the rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    v: u64,
    /// Goes up by one at every save.
    saves: u64,
    next_task: u64,
    /// The highest `met` given out.
    contacts: u64,
    own: Own,
    people: BTreeMap<Id, Person>,
    chats: BTreeMap<Id, Chat>,
    outbox: BTreeMap<Id, Draft>,
    keys: BTreeMap<Id, KeyUse>,
    todo: Vec<Task>,
}

/// Where this device stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Has keys and has not seen its own list.
    Unstarted,
    Waiting,
    Listed,
    /// The list was started over elsewhere: no writing and no vouching.
    Stopped,
    /// Removed, or signed out.
    Removed,
}

/// What this device remembers of itself. Its lists are in the person of its user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    pub user: Id,
    pub device: Id,
    pub seal: Mark,
    pub status: Status,
    /// The secret store can't be read.
    pub unreadable: bool,
    /// The handover note is wanted: set when another device added this one, until one is taken.
    pub awaits_note: bool,
    /// How many chats the note this device took did not fit.
    pub left_out: u64,
    /// The generation of the list this device is starting.
    #[serde(deserialize_with = "present")]
    pub starting: Option<u64>,
    /// Devices this person removed, until a list of their generation shows them removed or this
    /// device starts over.
    pub removing: Vec<Removing>,
    /// Devices that got a yes and are not on the list, with "show older messages".
    pub adding: BTreeMap<Id, bool>,
    /// Devices this person said no to, the oldest first. One that an accepted list of mine names
    /// as active is removed, until the list shows that, a yes is given here or the list is
    /// started over without it. A state without this reads as none.
    #[serde(default)]
    pub refused: Vec<Id>,
    /// Tries per key whose own seal did not open.
    pub bad_seals: BTreeMap<Mark, u64>,
}

/// A device to be removed from the list of one generation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removing {
    pub device: Id,
    pub generation: u64,
}

/// Why this device is stopped, for what the screen says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StoppedBy {
    /// Started over on another device: "That was me", or "Start over".
    StartedOver,
    /// My devices don't agree about my list: "Use the devices the server has now", or "Start
    /// over".
    Forked,
}

/// An accepted list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub generation: u64,
    pub entries: Vec<Entry>,
}

/// The newest entry of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub generation: u64,
    pub number: u64,
    pub hash: Mark,
}

impl Head {
    /// Of a later generation, or longer in the same one.
    fn after(&self, other: &Head) -> bool {
        (self.generation, self.number) > (other.generation, other.number)
    }
}

/// What the server has of a person's devices that this device does not go by, as drawn on a
/// screen. [`Event::TapUseServerDevices`] takes the same values back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DevicesOffer {
    pub user: Id,
    /// The head gone by.
    pub head: Option<Head>,
    pub claims: Vec<Head>,
    pub claims_over: bool,
    /// The head of an offered list; number 0 if the server has none.
    pub offered: Option<Head>,
}

/// A head somebody named, and who did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pub head: Head,
    /// The user whose device wrote the header; this account for the note. A head about me is
    /// named "by me" if this is my user.
    pub by: Id,
}

/// What this device remembers of one person's lists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// Accepted lists, the one gone by last.
    pub lists: Vec<List>,
    /// How often this person's list was started over, or forked, since first seen.
    pub restarts: u64,
    /// Newer heads that somebody trusted named and the list gone by does not reach.
    pub claims: Vec<Claim>,
    /// A claim no list settles: more heads were named than `claims` holds, or the list was seen
    /// on two branches of one generation.
    pub claims_over: bool,
    /// Named heads that a list here contradicts: each is counted once.
    pub contradicted: Vec<Claim>,
    /// Older heads from the handover note.
    pub wanted: Vec<Head>,
    /// The server's newest list when it is an older generation than the one gone by; without
    /// entries if the server has none.
    #[serde(deserialize_with = "present")]
    pub offered: Option<List>,
    /// The server's newest list was too new to read.
    pub too_new: bool,
    /// When there was last contact: the higher, the later. 0 for never.
    pub met: u64,
}

/// What a record says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordKind {
    On,
    Off,
    /// A kind this build does not know.
    Other,
}

/// An accepted record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub number: u64,
    pub hash: Mark,
    pub kind: RecordKind,
    /// The signer.
    pub user: Id,
    pub device: Id,
    /// Of the highest list that names the signing device.
    pub generation: u64,
    /// As stored, to hand back.
    pub bytes: String,
}

/// A record by number and hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub number: u64,
    pub hash: Mark,
}

/// After the last fetch, the server has records after the chain that couldn't be checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rest {
    Unchecked,
    TooNew,
}

/// The person tapped on or off and the record is not back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turning {
    pub on: bool,
    #[serde(deserialize_with = "present")]
    pub after: Option<Point>,
    /// Signed in place of a record the server refused.
    pub instead: bool,
}

/// What this device remembers of one chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    /// The other person.
    pub with: Id,
    /// The accepted chain from number 1.
    pub records: Vec<Record>,
    /// The highest record somebody named beyond the chain.
    #[serde(deserialize_with = "present")]
    pub named: Option<Point>,
    /// This device was ever shown that the chat is or was encrypted. Never goes back to false.
    pub was_on: bool,
    /// This person let it be readable, by a tap here.
    pub let_go: bool,
    #[serde(deserialize_with = "present")]
    pub rest: Option<Rest>,
    #[serde(deserialize_with = "present")]
    pub turning: Option<Turning>,
}

/// A message, edit or reaction that waits. Its content is kept by the app, as written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub chat: Id,
    /// It was written in a chat that counted as encrypted.
    pub encrypted: bool,
    /// Per member, how often they had started over on the screen it was written or sent on.
    pub seen: BTreeMap<Id, u64>,
    pub rounds: u64,
}

/// The sending key this device made last for a chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyUse {
    pub key: Mark,
    pub record: Point,
    pub heads: BTreeMap<Id, Head>,
    pub uses: u64,
    pub made_at: u64,
    pub stale: bool,
}

/// Something to do, until it is seen to be done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    #[serde(rename = "do")]
    pub action: Action,
}

/// What the app does for a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Get all generations, give [`Event::Lists`].
    FetchLists {
        user: Id,
    },
    /// Get and read the chain, give [`Event::Records`].
    FetchRecords {
        chat: Id,
    },
    /// Post own keys, with the consent for the list whose entry 1 has this hash if given.
    Register {
        #[serde(deserialize_with = "present")]
        identity: Option<Mark>,
    },
    /// Post a new list, with the password if `proof`.
    StartList {
        generation: u64,
        proof: bool,
    },
    /// Make new keys, give [`Event::Keys`]; old seal keys stay for reading if `keep_old`.
    NewKeys {
        keep_old: bool,
    },
    /// Get the handover note, give [`Event::Note`].
    FetchNote,
    /// Sign and post, then give own lists.
    AddEntry {
        device: Id,
    },
    /// Write and put the note from [`State::note`].
    WriteNote {
        device: Id,
    },
    /// Seal the keys the device lacks, where [`State::may_hand_over`] says so.
    SealHistory {
        device: Id,
    },
    /// Sign and post, then give own lists.
    RemoveEntry {
        device: Id,
    },
    /// Post the entries after `from` of the list with this head.
    HandBackEntries {
        user: Id,
        head: Head,
        from: u64,
    },
    /// Post my whole list with this head.
    HandBackList {
        head: Head,
        proof: bool,
    },
    /// Post the records after number `from`.
    HandBackRecords {
        chat: Id,
        from: u64,
    },
    /// Sign the record after `after`, post it, give the records the server has now.
    SignRecord {
        chat: Id,
        on: bool,
        #[serde(deserialize_with = "present")]
        after: Option<Point>,
    },
    EndSession {
        device: Id,
    },
    /// One try of 10 seconds.
    RemoveSelf,
    DeleteKeys,
    DeleteState,
    /// Delete the own seal of this key.
    DeleteOwnSeal {
        key: Mark,
    },
    /// Write one line or notice into the app's own store.
    Tell {
        what: Tell,
    },
}

impl Action {
    /// The order in which tasks are done.
    fn rank(&self) -> u8 {
        match self {
            Self::RemoveSelf => 0,
            Self::DeleteKeys => 1,
            Self::EndSession { .. } => 2,
            Self::DeleteState => 3,
            Self::NewKeys { .. } => 4,
            Self::StartList { .. } => 5,
            Self::Register { .. } => 6,
            Self::FetchNote => 7,
            Self::HandBackList { .. } => 8,
            Self::HandBackEntries { .. } => 9,
            Self::FetchLists { .. } => 10,
            Self::RemoveEntry { .. } => 11,
            Self::HandBackRecords { .. } => 12,
            Self::FetchRecords { .. } => 13,
            Self::SignRecord { .. } => 14,
            Self::AddEntry { .. } => 15,
            Self::WriteNote { .. } => 16,
            Self::SealHistory { .. } => 17,
            Self::DeleteOwnSeal { .. } => 18,
            Self::Tell { .. } => 19,
        }
    }

    fn leaving(&self) -> bool {
        self.rank() <= 3
    }
}

/// A line or notice for the person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Tell {
    StartedOver {
        user: Id,
        count: u64,
    },
    SettingsChanged {
        chat: Id,
    },
    CouldNotTurnOn {
        chat: Id,
        why: String,
    },
    CouldNotTurnOff {
        chat: Id,
    },
    /// A friend named a head of my list that the list here contradicts.
    OwnDevicesQuestioned {
        by: Id,
    },
    DeviceAdded {
        device: Id,
        by: Id,
    },
}

/// What the server said to a refused message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    Stale,
    Encrypted,
}

/// Something that happened. A network error is not an event: the task stays.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    test,
    derive(Deserialize, Serialize),
    serde(tag = "type", rename_all = "snake_case")
)]
pub enum Event {
    /// The server's lists of a person that passed the reader, one per generation. `now` is the
    /// server's time and `clock` the device's, in seconds.
    Lists {
        user: Id,
        lists: Vec<ListFact>,
        now: u64,
        clock: u64,
    },
    /// The server's newest list of a person did not pass the reader.
    BadList {
        user: Id,
        too_new: bool,
    },
    /// A header. Give it once per key; again does no harm.
    Header(HeaderFact),
    /// The handover note.
    Note(NoteFact),
    /// The server's chain from 1, as far as [`read_records`] could check it.
    Records {
        chat: Id,
        with: Id,
        chain: Vec<RecordFact>,
        rest: Option<Rest>,
    },
    /// "Turn it on" or "Turn off".
    TapTurn {
        chat: Id,
        with: Id,
        on: bool,
    },
    TapCancelTurn {
        chat: Id,
        with: Id,
    },
    /// "Write without encryption", on the question about this record, or with none while
    /// finishing setup.
    TapWriteReadable {
        chat: Id,
        with: Id,
        record: Option<Point>,
    },
    /// This device has new keys.
    Keys {
        device: Id,
        seal: Mark,
    },
    /// The secret store could not be read, or can again.
    KeysReadable {
        readable: bool,
    },
    /// "Yes" to a waiting device; `history` is "show older messages".
    TapYes {
        device: Id,
        consent_for: ConsentFact,
        history: bool,
    },
    TapNo {
        device: Id,
    },
    TapRemove {
        device: Id,
    },
    /// "Send older messages to this device".
    TapSendHistory {
        device: Id,
    },
    /// "Sign out", before any question.
    TapSignOut,
    /// "Sign out and keep this device's keys".
    TapSignOutKeep,
    /// "Sign out and delete them".
    TapSignOutDelete,
    TapThatWasMe,
    /// Give up a start-over whose list the server has not shown.
    CancelStartOver,
    /// "Start over". `proven` once the person showed who they are, `sealed` if anything was ever
    /// sealed.
    TapStartOver {
        proven: bool,
        sealed: bool,
        now: u64,
        clock: u64,
    },
    /// A recovery key was made with this device id. Never `native` in a browser.
    TapMakeRecovery {
        device: Id,
        native: bool,
    },
    /// The person typed a recovery key, whose device id this is, with the consent in its entry.
    Recovery {
        device: Id,
        consent_for: ConsentFact,
    },
    /// The own seal of this key did not open.
    BadSeal {
        key: Mark,
    },
    Did {
        id: u64,
    },
    Failed {
        id: u64,
        why: String,
    },
    /// The person pressed Send. `seen` is what the screen was drawn with.
    Write {
        message: Id,
        chat: Id,
        with: Id,
        seen: Seen,
    },
    /// The button "Send" on a message that was not sent.
    TapSend {
        message: Id,
        seen: Seen,
    },
    /// The button "Try again".
    TapRetry {
        message: Id,
    },
    /// "Use the devices the server has now", with what was on the screen.
    TapUseServerDevices {
        user: Id,
        /// The head gone by.
        head: Option<Head>,
        claims: Vec<Head>,
        claims_over: bool,
        offered: Option<Head>,
        message: Option<Id>,
    },
    Refused {
        message: Id,
        why: Refusal,
    },
    /// The server took the message, or the person threw it away.
    Done {
        message: Id,
    },
}

/// The immediate answer to a tap. Not saved: the tap can be done again.
#[must_use]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    #[default]
    None,
    /// The screen was old: draw it again.
    Stale,
    /// The chat is held with somebody else than the one named. Nothing changed; the screen stops.
    OtherPerson,
    LastDevice,
    /// The app ends this device's session now. Nothing is kept to do it later.
    SignOut,
    /// Only the device's session is ended: this device can't remove it from the list now.
    SessionOnly,
    Doubt,
    ListFull,
    PickDeviceToRemove,
    NeedsProof {
        warn: bool,
    },
    NoNextGeneration,
    /// The device's clock and the server's are more than a day apart.
    ClockWrong,
    RecoveryNeedsApp,
    RecoveryReplaced,
    /// Post the remove of `old` and the add of `new` in one request.
    AddRecovery {
        old: Option<Id>,
        new: Id,
    },
    /// Sign the recovery key's add entry if `add`, seal from the recovery key, forget it.
    UseRecovery {
        add: bool,
    },
}

impl State {
    /// A device of `user` that knows nothing yet, with the keys it just made. Only when there is
    /// no saved state and no key.
    pub fn new(user: Id, device: Id, seal: Mark) -> Self {
        Self {
            v: STATE_VERSION,
            saves: 0,
            next_task: 1,
            contacts: 0,
            own: Own {
                user,
                device,
                seal,
                status: Status::Unstarted,
                unreadable: false,
                awaits_note: false,
                left_out: 0,
                starting: None,
                removing: Vec::new(),
                adding: BTreeMap::new(),
                refused: Vec::new(),
                bad_seals: BTreeMap::new(),
            },
            people: BTreeMap::new(),
            chats: BTreeMap::new(),
            outbox: BTreeMap::new(),
            keys: BTreeMap::new(),
            todo: Vec::new(),
        }
    }

    /// Read a saved state.
    pub fn load(json: &str) -> Result<Self, LoadError> {
        let mut value: serde_json::Value =
            serde_json::from_str(json).map_err(|_| LoadError::Damaged)?;
        let version = value.get("v").and_then(serde_json::Value::as_u64);
        match version {
            Some(v) if v == STATE_VERSION || v == STATE_VERSION - 1 => {}
            Some(v) if v > STATE_VERSION => return Err(LoadError::TooNew),
            _ => return Err(LoadError::Damaged),
        }
        if !numbers_fit(&value) && !off("limits") {
            return Err(LoadError::Damaged);
        }
        if version != Some(STATE_VERSION) {
            upgrade(&mut value);
        }
        serde_json::from_value(value).map_err(|_| LoadError::Damaged)
    }

    pub fn own(&self) -> &Own {
        &self.own
    }

    /// Why this device is stopped.
    pub fn stopped_by(&self) -> Option<StoppedBy> {
        let forked = self
            .people
            .get(&self.own.user)
            .is_some_and(|person| person.claims_over);
        (self.own.status == Status::Stopped).then_some(if forked {
            StoppedBy::Forked
        } else {
            StoppedBy::StartedOver
        })
    }

    /// The active devices of my list that this one let in: the Remove dialog names them.
    pub fn added_by(&self, device: &str) -> Vec<Id> {
        self.mine().map_or_else(Vec::new, |list| {
            list.active()
                .into_values()
                .filter(|entry| entry.by == device && entry.device != device)
                .map(|entry| entry.device.clone())
                .collect()
        })
    }

    pub fn chat(&self, chat: &str) -> Option<&Chat> {
        self.chats.get(chat)
    }

    /// Everybody this device knows of.
    pub fn person_ids(&self) -> Vec<Id> {
        self.people.keys().cloned().collect()
    }

    pub fn person(&self, user: &str) -> Option<&Person> {
        self.people.get(user)
    }

    pub fn draft(&self, message: &str) -> Option<&Draft> {
        self.outbox.get(message)
    }

    /// The chats this device knows of.
    pub fn chat_ids(&self) -> Vec<Id> {
        self.chats.keys().cloned().collect()
    }

    /// The messages being sent.
    pub fn drafts(&self) -> Vec<Id> {
        self.outbox.keys().cloned().collect()
    }

    /// The tap on this device whose record is not back: `true` for "on". `None` if there is
    /// none.
    pub fn turning(&self, chat: &str) -> Option<bool> {
        let turning = self.chats.get(chat)?.turning.as_ref()?;
        Some(turning.on)
    }

    /// Whether this device can't tell yet if a chat it knows of is encrypted.
    pub fn finishing(&self, chat: &str) -> bool {
        self.chats
            .get(chat)
            .is_some_and(|chat| self.finishing_of(chat))
    }

    /// What [`State::finishing`] would say of a chat nothing is known of yet.
    pub fn finishing_unknown(&self) -> bool {
        self.finishing_of(&Chat::new(Id::new()))
    }

    /// Whether a list is one this device accepted, or a shorter form of one.
    pub fn accepts(&self, list: &crate::List) -> bool {
        let head = Head::from(list.head());
        self.people
            .get(&facts::text(&list.user()))
            .is_some_and(|person| person.lists.iter().any(|ours| ours.contains(&head)))
    }

    /// The devices of `user` that a tap on [`Event::TapUseServerDevices`] would take, as the
    /// screen shows them. `None` if there is nothing of this person's to use.
    pub fn devices_offer(&self, user: &str) -> Option<DevicesOffer> {
        let person = self.people.get(user)?;
        let offered = person.offered.as_ref().map(List::head);
        let usable = !person.claims.is_empty()
            || person.claims_over
            || user != self.own.user && offered.as_ref().is_some_and(|head| head.number > 0);
        usable.then(|| DevicesOffer {
            user: user.to_owned(),
            head: person.newest().map(List::head),
            claims: person
                .claims
                .iter()
                .map(|claim| claim.head.clone())
                .collect(),
            claims_over: person.claims_over,
            offered,
        })
    }

    /// What is to be done, in order, one at a time per subject.
    pub fn todo(&self) -> &[Task] {
        &self.todo
    }

    /// Take the state, change it, and give it back once saved.
    pub fn apply(mut self, event: Event) -> Unsaved<Answer> {
        let answer = self.event(event);
        self.goals();
        Unsaved::new(self, answer)
    }

    /// A send or a tap that names somebody else than the one the chat is held with.
    fn names_another(&self, event: &Event) -> bool {
        let (Event::TapTurn { chat, with, .. }
        | Event::TapCancelTurn { chat, with }
        | Event::TapWriteReadable { chat, with, .. }
        | Event::Write { chat, with, .. }) = event
        else {
            return false;
        };
        self.chats
            .get(chat)
            .is_some_and(|held| !held.with.is_empty() && held.with != *with)
    }

    fn event(&mut self, event: Event) -> Answer {
        if self.names_another(&event) && !off("other_person_stops") {
            return Answer::OtherPerson;
        }
        match event {
            Event::Lists {
                user,
                lists,
                now,
                clock,
            } => self.lists(user, lists, now, clock),
            Event::BadList { user, too_new } => self.bad_list(user, too_new),
            Event::Header(header) => self.header(header.0),
            Event::Note(note) => self.take_note(note.0),
            Event::Records {
                chat,
                with,
                chain,
                rest,
            } => self.records(chat, with, chain, rest),
            Event::TapTurn { chat, with, on } => self.tap_turn(chat, with, on),
            Event::TapCancelTurn { chat, with } => self.chat_entry(&chat, &with).turning = None,
            Event::TapWriteReadable { chat, with, record } => {
                return self.tap_write_readable(chat, with, record);
            }
            Event::Keys { device, seal } => self.keys_made(device, seal),
            Event::KeysReadable { readable } => self.own.unreadable = !readable,
            Event::TapYes {
                device,
                consent_for,
                history,
            } => return self.tap_yes(device, &consent_for, history),
            Event::TapNo { device } => self.tap_no(device),
            Event::TapRemove { device } => return self.tap_remove(device),
            Event::TapSendHistory { device } => self.tap_send_history(device),
            Event::TapSignOut => return self.tap_sign_out(),
            Event::TapSignOutKeep => {
                if off("sign_out_keep_is_not_kept") {
                    let device = self.own.device.clone();
                    self.task(Action::EndSession { device });
                }
                return Answer::SignOut;
            }
            Event::TapSignOutDelete => self.leave(self.own.status == Status::Listed),
            Event::TapThatWasMe => {
                if self.own.status == Status::Stopped {
                    self.task(Action::NewKeys { keep_old: true });
                }
            }
            Event::CancelStartOver => self.cancel_start_over(),
            Event::TapStartOver {
                proven,
                sealed,
                now,
                clock,
            } => return self.tap_start_over(proven, sealed, now, clock),
            Event::TapMakeRecovery { device, native } => {
                return self.tap_make_recovery(device, native);
            }
            Event::Recovery {
                device,
                consent_for,
            } => return self.recovery(&device, &consent_for),
            Event::BadSeal { key } => self.bad_seal(key),
            Event::Did { id } => self.did(id),
            Event::Failed { id, why } => self.failed(id, why),
            Event::Write {
                message,
                chat,
                with,
                seen,
            } => self.write(message, chat, with, seen),
            Event::TapSend { message, seen } => self.tap_send(&message, seen),
            Event::TapRetry { message } => self.retry(&message),
            Event::TapUseServerDevices {
                user,
                head,
                claims,
                claims_over,
                offered,
                message,
            } => {
                let claims = (claims, claims_over);
                return self.tap_use_server_devices(user, head, claims, offered, message);
            }
            Event::Refused { message, why } => self.refused(&message, why),
            Event::Done { message } => {
                self.outbox.remove(&message);
            }
        }
        Answer::None
    }

    /// Add a task unless one like it is there: that one keeps its id and place.
    fn task(&mut self, action: Action) {
        if off("tasks_keep_place") {
            self.todo.retain(|task| task.action != action);
        } else if self.todo.iter().any(|task| task.action == action) {
            return;
        }
        self.todo.push(Task {
            id: self.next_task,
            action,
        });
        self.next_task = bump(self.next_task);
    }

    fn tell(&mut self, what: Tell) {
        self.task(Action::Tell { what });
    }

    fn drop_tasks(&mut self, gone: impl Fn(&Action) -> bool) {
        self.todo.retain(|task| !gone(&task.action));
    }

    fn mine(&self) -> Option<&List> {
        self.people
            .get(&self.own.user)
            .and_then(|person| person.newest())
    }

    fn claimed_me(&self) -> bool {
        self.people.get(&self.own.user).is_some_and(Person::claimed)
    }

    fn readable_keys(&self) -> bool {
        self.own.status == Status::Listed && !self.own.unreadable
    }

    /// Whether this device may speak for the list.
    pub fn vouches(&self) -> bool {
        self.readable_keys() && !self.claimed_me()
    }

    /// The entries of `removing` that are active on the list gone by: of its generation, and
    /// the device still on it.
    fn removing_active(&self) -> impl Iterator<Item = &Id> {
        let active = self.mine().map(List::active).unwrap_or_default();
        self.own
            .removing
            .iter()
            .map(|removing| &removing.device)
            .filter(move |device| self.is_removing(device) && active.contains_key(device.as_str()))
    }

    /// 2.2: no note for a device that is being removed or got a No.
    fn drop_unwanted_notes(&mut self) {
        let unwanted: Vec<Id> = self
            .todo
            .iter()
            .filter_map(|task| match &task.action {
                Action::WriteNote { device }
                    if self.is_removing(device) && !off("no_note_while_removing")
                        || self.own.refused.contains(device) && !off("no_note_while_refused") =>
                {
                    Some(device.clone())
                }
                _ => None,
            })
            .collect();
        self.drop_tasks(
            |action| matches!(action, Action::WriteNote { device } if unwanted.contains(device)),
        );
    }

    /// 2.2, "Goals make tasks": at the end of every event.
    fn goals(&mut self) {
        self.refusals();
        self.drop_unwanted_notes();
        let mut wanted = Vec::new();
        if self.readable_keys() {
            for device in self.removing_active() {
                wanted.push(Action::RemoveEntry {
                    device: device.clone(),
                });
            }
            if self.vouches() {
                for device in self.own.adding.keys() {
                    wanted.push(Action::AddEntry {
                        device: device.clone(),
                    });
                }
            }
            for (chat, entry) in &self.chats {
                if let Some(turning) = &entry.turning
                    && entry.rest.is_none()
                {
                    wanted.push(Action::SignRecord {
                        chat: chat.clone(),
                        on: turning.on,
                        after: turning.after.clone(),
                    });
                }
            }
        }
        if let Some(generation) = self.own.starting
            && self.own.status == Status::Unstarted
            && !self
                .todo
                .iter()
                .any(|task| matches!(task.action, Action::NewKeys { .. }))
        {
            wanted.push(Action::StartList {
                generation,
                proof: true,
            });
        }
        self.drop_tasks(|action| {
            matches!(
                action,
                Action::RemoveEntry { .. }
                    | Action::AddEntry { .. }
                    | Action::SignRecord { .. }
                    | Action::StartList { proof: true, .. }
            ) && !wanted.contains(action)
        });
        for action in wanted {
            self.task(action);
        }
        self.todo.sort_by_key(|task| (task.action.rank(), task.id));
        if self.own.status == Status::Removed {
            self.drop_tasks(|action| !action.leaving());
        }
    }

    /// 2.3, "Ends when": the app did the task.
    fn did(&mut self, id: u64) {
        self.todo.retain(|task| task.id != id);
    }

    /// 2.7, `Failed`.
    fn failed(&mut self, id: u64, why: String) {
        let Some(action) = self
            .todo
            .iter()
            .find(|task| task.id == id)
            .map(|task| task.action.clone())
        else {
            return;
        };
        self.did(id);
        match action {
            Action::AddEntry { device } => {
                self.own.adding.remove(&device);
            }
            Action::SignRecord { chat, on, .. } => {
                if let Some(entry) = self.chats.get_mut(&chat) {
                    entry.turning = None;
                }
                self.tell(if on {
                    Tell::CouldNotTurnOn { chat, why }
                } else {
                    Tell::CouldNotTurnOff { chat }
                });
            }
            Action::HandBackRecords { chat, from }
                if why == "signer_unknown"
                    && self.readable_keys()
                    && !off("new_on_after_signer_unknown") =>
            {
                if let Some(entry) = self.chats.get_mut(&chat)
                    && let Ok(from) = usize::try_from(from)
                    && from <= entry.records.len()
                {
                    let after = from.checked_sub(1).map(|at| entry.records[at].point());
                    entry.turning = Some(Turning {
                        on: true,
                        after,
                        instead: true,
                    });
                }
            }
            _ => {}
        }
    }

    fn room(&self, list: &List) -> Option<Answer> {
        let active = list.active();
        // An add is only taken while there is room left to remove every active device.
        if list.entries.len() + 1 + active.len() + 1 > 1024 {
            Some(Answer::ListFull)
        } else if active.values().filter(|e| e.role == Role::App).count() >= 10
            || self.own.adding.len() >= cap(MAX_ADDING)
        {
            Some(Answer::PickDeviceToRemove)
        } else {
            None
        }
    }
}

/// Every number is a whole one no larger than [`MAX_NUMBER`].
fn numbers_fit(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Number(n) => n.as_u64().is_some_and(|n| n <= MAX_NUMBER),
        serde_json::Value::Array(all) => all.iter().all(numbers_fit),
        serde_json::Value::Object(all) => all.values().all(numbers_fit),
        _ => true,
    }
}

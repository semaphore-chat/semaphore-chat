//! The rules of an encrypted chat: what state a chat is in, what may be sent and how, and what a
//! device does with lists, taps and notes.
//!
//! Pure: no network, clock, storage or randomness. An app keeps one [`State`] per account, feeds
//! it every [`Event`] and does the [`Action`]s it gets back, in their order, after saving the
//! state. [`State::outgoing`] is asked at the moment of every send, retries included, and nothing
//! leaves without it. The state holds no message contents, and no key.
//!
//! The rules work on [`facts`]: what is left of a list or a record after its reader passed it.
//! Ids and hashes are the strings they are in JSON, so that `tests/vectors/rules.json` holds the
//! other half to the same cases.

mod chat;
mod devices;
mod facts;
mod outgoing;

pub use chat::{Chat, ChatEvent, Mode, Point};
pub use devices::{Own, Person, Status};
pub use facts::{EntryFact, Head, ListFact, RecordFact, Switching};
pub use outgoing::{Blocked, Draft, Gate, KeyPlan, KeyUse, Opening, Seals};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A user, device, chat or message id, as it is written in JSON.
pub type Id = String;
/// A hash or public key, as it is written in JSON.
pub type Mark = String;

/// The form the state is saved in. Raised when a saved state would be read wrongly.
pub const STATE_VERSION: u32 = 1;

/// The most often a bad seal of one key is deleted to be made again.
pub const BAD_SEAL_TRIES: u8 = 3;

/// Why a saved state was not loaded. The app says so and waits: it never starts from nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    #[error("written by a newer version")]
    TooNew,
    #[error("damaged")]
    Damaged,
}

/// Everything one account on one device remembers for the rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    v: u32,
    pub(crate) own: Own,
    #[serde(default)]
    pub(crate) people: BTreeMap<Id, Person>,
    #[serde(default)]
    pub(crate) chats: BTreeMap<Id, Chat>,
    #[serde(default)]
    pub(crate) outbox: BTreeMap<Id, Draft>,
    #[serde(default)]
    pub(crate) keys: BTreeMap<Id, KeyUse>,
}

/// Something that happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// Something about the chat with `with`.
    Chat {
        chat: Id,
        with: Id,
        event: ChatEvent,
    },

    /// The server's lists of a person, those that passed the reader, one per generation. `now`
    /// is the server's time and `clock` the device's, in seconds.
    Lists {
        user: Id,
        lists: Vec<ListFact>,
        now: u64,
        clock: u64,
    },
    /// The server's newest list of a person did not pass the reader.
    BadList { user: Id, too_new: bool },
    /// A header signed by a device of this person, which names a head of their own list.
    NamedHead { user: Id, head: Head },
    /// A header of the other person that names a head of my list. `newest` if its message is the
    /// newest in the chat, `at` the time of the message.
    NamedMyHead {
        chat: Id,
        head: Head,
        newest: bool,
        at: u64,
    },

    /// This device has new keys.
    Keys { device: Id, seal: Mark },
    /// The secret store could not be read, or can again.
    KeysReadable { readable: bool },
    /// The handover note, read and checked.
    Note {
        chats: Vec<(Id, Id, Point)>,
        people: Vec<(Id, Head)>,
    },
    /// A device asks to be let in. `consent_ok` if its consent fits my list.
    DeviceWaiting { device: Id, consent_ok: bool },
    /// The person said yes to that device.
    TapYes {
        device: Id,
        consent_ok: bool,
        history: bool,
    },
    /// The person said no.
    TapNo { device: Id },
    /// The button "Send older messages to this device".
    TapSendHistory { device: Id },
    /// Sealed keys of the history up to `done` reached the server; `rest` if more are left.
    HistorySent { device: Id, done: u32, rest: bool },
    /// The person removed a device.
    TapRemove { device: Id },
    /// "Sign out", before any question.
    TapSignOut,
    /// "Sign out and keep this device's keys".
    TapSignOutKeep,
    /// "Sign out and delete them".
    TapSignOutDelete,
    /// The server ended the session.
    SessionEnded,
    /// "That was me", after the list was started over elsewhere.
    TapThatWasMe,
    /// "Start over". `proven` once the person showed who they are.
    TapStartOver {
        proven: bool,
        anything_sealed: bool,
        now: u64,
        clock: u64,
    },
    /// The person asked for a recovery key, which was made with this device id. Never `native` in
    /// a browser.
    TapMakeRecovery { device: Id, native: bool },
    /// The person typed a recovery key, whose device id this is. `consent_ok` if the consent in
    /// its entry fits this list's identity.
    Recovery { device: Id, consent_ok: bool },
    /// The own seal of this key did not open.
    BadSeal { key: Mark },

    /// The person pressed Send.
    Write { message: Id, chat: Id, with: Id },
    /// The button "Send" on a message that was not sent.
    TapSend { message: Id },
    /// A key was made as [`KeyPlan::Make`] said, and uploaded or about to be.
    KeyMade {
        chat: Id,
        key: Mark,
        record: Point,
        heads: Vec<(Id, Head)>,
        now: u64,
    },
    /// The server refused a send with `E2EE_KEY_STALE`.
    KeyStale { message: Id },
    /// The server took the message, or the person threw it away.
    Done { message: Id },
}

/// Something the app does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// "Messages from here on are encrypted".
    Line {
        chat: Id,
    },
    /// "The other person turned encryption off", with its two buttons.
    AskTurnedOff {
        chat: Id,
    },
    DropQuestion {
        chat: Id,
    },
    FetchRecords {
        chat: Id,
    },
    /// Give the server these records, as stored.
    HandBackRecords {
        chat: Id,
        records: Vec<String>,
    },
    /// Sign an "on" or "off" as the next record after `after`, and post it.
    SignRecord {
        chat: Id,
        on: bool,
        after: Option<Point>,
    },

    FetchLists {
        user: Id,
    },
    /// Give the server the entries of this list after `from`.
    HandBackEntries {
        user: Id,
        generation: u32,
        from: u32,
    },
    /// Give the server my whole list again, after asking for the password if `proof`.
    HandBackList {
        proof: bool,
    },
    /// "Anna started over on new devices."
    StartedOver {
        user: Id,
    },

    Register,
    StartList {
        generation: u32,
    },
    Consent {
        identity: Mark,
    },
    /// Delete the keys and make new ones; old seal keys stay, for reading, if `keep_old`.
    NewKeys {
        keep_old: bool,
    },
    DeleteKeys,
    SignOut,
    FetchNote,
    /// "Your encrypted chats were started over on another device."
    SayStartedElsewhere,
    SayCantReadKeys,
    AskNewDevice {
        device: Id,
    },
    AddEntry {
        device: Id,
    },
    WriteNote {
        device: Id,
    },
    /// Seal the sending keys, newest first, from the `from`th on, to this device.
    SealHistory {
        device: Id,
        from: u32,
    },
    SayPickDeviceToRemove,
    SayListFull,
    EndSession {
        device: Id,
    },
    WarnLastDevice,
    RemoveEntry {
        device: Id,
    },
    AskProof {
        warn: bool,
    },
    SayNoNextGeneration,
    SayRecoveryNeedsApp,
    SayRecoveryReplaced,
    AddRecovery {
        device: Id,
    },
    /// Sign the add entry for this device with the recovery key.
    AddSelfByRecovery,
    /// Open the seals made for the recovery key and seal each to this device.
    SealFromRecovery,
    ForgetRecovery,
    /// "This chat may still reach a device you removed."
    HintRemovedDevice {
        chat: Id,
    },
    DeleteOwnSeal {
        key: Mark,
    },
    MarkDamaged {
        key: Mark,
    },
    SayCouldNotSend {
        message: Id,
    },
    Log {
        reason: String,
    },
}

impl State {
    /// A device of `user` that knows nothing yet, with the keys it just made.
    pub fn new(user: Id, device: Id, seal: Mark) -> Self {
        Self {
            v: STATE_VERSION,
            own: Own::new(user, device, seal),
            people: BTreeMap::new(),
            chats: BTreeMap::new(),
            outbox: BTreeMap::new(),
            keys: BTreeMap::new(),
        }
    }

    /// Read a saved state.
    pub fn load(json: &str) -> Result<Self, LoadError> {
        let value: serde_json::Value =
            serde_json::from_str(json).map_err(|_| LoadError::Damaged)?;
        match value.get("v").and_then(serde_json::Value::as_u64) {
            Some(v) if v == u64::from(STATE_VERSION) => {
                serde_json::from_value(value).map_err(|_| LoadError::Damaged)
            }
            Some(v) if v > u64::from(STATE_VERSION) => Err(LoadError::TooNew),
            _ => Err(LoadError::Damaged),
        }
    }

    pub fn save(&self) -> String {
        serde_json::to_string(self).expect("strings, numbers and maps with string keys")
    }

    pub fn own(&self) -> &Own {
        &self.own
    }

    pub fn chat(&self, chat: &str) -> Option<&Chat> {
        self.chats.get(chat)
    }

    pub fn person(&self, user: &str) -> Option<&Person> {
        self.people.get(user)
    }

    pub fn draft(&self, message: &str) -> Option<&Draft> {
        self.outbox.get(message)
    }

    pub fn apply(&mut self, event: Event) -> Vec<Action> {
        let mut out = Vec::new();
        match event {
            Event::Chat { chat, with, event } => {
                self.chat_entry(&chat, &with).apply(&chat, event, &mut out)
            }
            Event::Write {
                message,
                chat,
                with,
            } => self.write(message, chat, with),
            Event::TapSend { message } => self.tap_send(&message),
            Event::KeyMade {
                chat,
                key,
                record,
                heads,
                now,
            } => {
                self.keys.insert(chat, KeyUse::new(key, record, heads, now));
            }
            Event::KeyStale { message } => self.key_stale(&message, &mut out),
            Event::Done { message } => {
                self.outbox.remove(&message);
            }
            other => self.apply_devices(other, &mut out),
        }
        out
    }

    fn chat_entry(&mut self, chat: &str, with: &str) -> &mut Chat {
        self.chats
            .entry(chat.to_owned())
            .or_insert_with(|| Chat::new(with.to_owned()))
    }
}

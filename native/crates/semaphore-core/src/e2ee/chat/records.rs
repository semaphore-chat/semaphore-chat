//! A chat's on/off records on this device: which chats are to be read, the record it signs, and
//! the calls for the apps. Nothing here does input or output; the engine reads and posts
//! (`engine/records.rs`), and the rules decide what a chat is.

use std::collections::{BTreeSet, HashMap, VecDeque};

use semaphore_e2ee::rules::Point;
use semaphore_e2ee::{Change, ChatId, Hash, List, SigningKey, UserId, base64url, from_base64url};
use semaphore_wire::types as wire;
use serde_json::json;

use crate::Core;
use crate::client::State;
use crate::e2ee::tap::Tap;
use crate::model::{Conversation, E2eeAnswer, RecordPoint};

/// The most chats read again on a new connection; the ones shown longest ago go first.
const MAX_OPEN: usize = 32;
/// The most records and entries in one request (the server's limit).
pub(crate) const PER_REQUEST: usize = 200;

/// The chats a screen has shown this session.
#[derive(Default)]
pub(crate) struct OpenChats {
    on_screen: Option<String>,
    open: VecDeque<String>,
    news: BTreeSet<String>,
}

impl OpenChats {
    /// A chat came on the screen.
    pub(crate) fn opened(&mut self, chat: &str) {
        self.open.retain(|open| open != chat);
        self.open.push_back(chat.to_owned());
        if self.open.len() > MAX_OPEN {
            self.open.pop_front();
        }
        self.news.insert(chat.to_owned());
    }

    pub(crate) fn changed(&mut self, chat: &str) {
        self.news.insert(chat.to_owned());
    }

    /// True if `chat` was not on the screen before.
    fn shows(&mut self, chat: Option<&str>) -> bool {
        if self.on_screen.as_deref() == chat {
            return false;
        }
        self.on_screen = chat.map(str::to_owned);
        if let Some(chat) = chat {
            self.opened(chat);
        }
        chat.is_some()
    }

    pub(crate) fn take_news(&mut self) -> BTreeSet<String> {
        std::mem::take(&mut self.news)
    }

    pub(crate) fn open(&self) -> impl Iterator<Item = &String> {
        self.open.iter()
    }

    /// The one shown last.
    pub(crate) fn newest(&self) -> Option<&String> {
        self.open.back()
    }
}

/// What one run of the engine still has to read, and what it has seen.
#[derive(Default)]
pub(crate) struct ToRead {
    pub wanted: BTreeSet<String>,
    /// The chat of the request under way, for as long as nothing newer came about it: only then
    /// does its answer take it off `wanted`.
    pub asked: Option<String>,
    /// Chats that the list of chats doesn't have (a DM it has yet to get, or a group), oldest
    /// first, at most [`MAX_OPEN`].
    pub unlisted: VecDeque<String>,
    /// The newest list the server showed of each person: its generation and number of entries.
    pub served: HashMap<String, (u64, u32)>,
    /// Chats whose records named an unknown signer: the lists are read again and they are
    /// checked once more.
    pub again: BTreeSet<String>,
    /// The connection the open chats were last asked for.
    pub joins: Option<u64>,
    /// The most records of each chat that passed the check.
    pub longest: HashMap<String, usize>,
}

impl ToRead {
    /// Keeps `chat` until the list of chats has it.
    pub(crate) fn put_by(&mut self, chat: String) {
        self.wanted.remove(&chat);
        if !self.unlisted.contains(&chat) {
            self.unlisted.push_back(chat);
        }
        if self.unlisted.len() > MAX_OPEN {
            self.unlisted.pop_front();
        }
    }
}

/// The record after `after`, signed by this device. `None` if it can't be written.
pub(crate) fn sign(
    key: &SigningKey,
    chat: ChatId,
    (me, other): (UserId, UserId),
    after: Option<&Point>,
    on: bool,
) -> Option<String> {
    let after = match after {
        Some(point) => {
            let hash: [u8; 32] = from_base64url(&point.hash)?.as_slice().try_into().ok()?;
            Some((u32::try_from(point.number).ok()?, Hash(hash)))
        }
        None => None,
    };
    let change = if on {
        Change::On([me, other])
    } else {
        Change::Off
    };
    let record = semaphore_e2ee::write_record_after(key, me, chat, after, change, &[]).ok()?;
    Some(base64url(&record))
}

/// The request that gives the server the entries after `from` of `list`, as many as one takes.
/// `None` if there are none.
pub(crate) fn entries_after(list: &List, from: u64) -> Option<wire::AddEeListEntriesDto> {
    let first = u32::try_from(from).ok()?.checked_add(1)?;
    let last = list
        .number()
        .min(first.saturating_add(PER_REQUEST as u32 - 1));
    let entries = (first..=last)
        .map(|number| list.entry(number).map(base64url))
        .collect::<Option<Vec<_>>>()?;
    if entries.is_empty() {
        return None;
    }
    serde_json::from_value(
        json!({ "generation": list.generation(), "from": first, "entries": entries }),
    )
    .ok()
}

impl State {
    /// A DM that has just come on the screen is one whose records are read.
    pub(crate) fn note_chat_on_screen(&mut self) {
        let chat = match &self.main_conversation {
            Some(Conversation::DirectMessage { id }) => Some(id.as_str()),
            _ => None,
        };
        if self.e2ee.chats().shows(chat) {
            self.e2ee.wake();
        }
    }
}

impl Core {
    /// A chat came on the screen: its records and the other person's lists are read, and again
    /// on each new connection. Opening a conversation does this by itself.
    pub fn e2ee_open_chat(&self, chat: &str) {
        self.read(|state| {
            state.e2ee.chats().opened(chat);
            state.e2ee.wake();
        });
    }

    /// "Turn it on" or "Turn off". [`E2eeAnswer::Taken`] once it is stored as to be done; the
    /// record is signed and sent after that. [`E2eeAnswer::Stale`]: there is nothing to turn
    /// off. [`E2eeAnswer::OtherPerson`]: this device holds the chat with someone else.
    pub async fn e2ee_turn(&self, chat: String, on: bool) -> E2eeAnswer {
        self.e2ee_tap(Tap::Turn { chat, on }, E2eeAnswer::Failed)
            .await
    }

    /// Takes back a turn that is under way. [`E2eeAnswer::Stale`]: none is, so what the chat is
    /// stands. A record that is on its way to the server already may still be stored.
    pub async fn e2ee_cancel_turn(&self, chat: String) -> E2eeAnswer {
        self.e2ee_tap(Tap::CancelTurn { chat }, E2eeAnswer::Failed)
            .await
    }

    /// "Write without encryption", on the question about `record`, or with none while this
    /// device is finishing setup. [`E2eeAnswer::Stale`] unless that is still what is asked.
    pub async fn e2ee_write_readable(
        &self,
        chat: String,
        record: Option<RecordPoint>,
    ) -> E2eeAnswer {
        let tap = Tap::WriteReadable { chat, record };
        self.e2ee_tap(tap, E2eeAnswer::Failed).await
    }
}

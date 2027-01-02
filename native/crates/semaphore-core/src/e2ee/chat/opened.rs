//! The overlay: what was opened of sealed messages, by chat and message id.
//! [`State::content_of`] is the only way to read a message's text.

use std::collections::{BTreeSet, HashMap, HashSet};

use semaphore_e2ee::{
    Content as Sealed, Expected, FileRef, Outcome, ReadError, SealedKind, base64url,
    from_base64url, read_message,
};
use semaphore_wire::types::{MessageDto, SpanDto};

use super::keys::{KeyCache, KeyState, chat_id, user_id, user_text};
use crate::Core;
use crate::cache::keys;
use crate::client::State;

/// What the server writes where a sealed message's text would be.
const STAND_IN: &str = "Update Semaphore Chat to read this";
/// The most messages kept open, and the most kept as not open.
const MAX_OPENED: usize = 5000;

/// Why a sealed row shows no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// "Encrypted message". Tried again when lists or keys change.
    Waiting,
    /// "Update Semaphore Chat to read this".
    TooNew,
    /// "Can't open this message on this device".
    Damaged,
}

impl From<Outcome> for Closed {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::TooNew => Self::TooNew,
            Outcome::Waiting => Self::Waiting,
            _ => Self::Damaged,
        }
    }
}

/// A message that was opened.
pub(crate) struct Opened {
    pub author: String,
    pub revision: u32,
    /// The bytes it was opened from.
    sealed: String,
    pub spans: Vec<SpanDto>,
    /// Kept so that an edit seals them again.
    pub files: Vec<FileRef>,
    pub reply_to: Option<String>,
    /// The device that wrote it.
    pub device: String,
    /// A newer revision is here and can't be opened yet.
    pub newer_waits: bool,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Opened(..)")
    }
}

/// A sealed row that is not open.
struct ClosedRow {
    chat: String,
    author: Option<String>,
    revision: i64,
    sealed: String,
    /// The ref of its key, once the row's bytes were read.
    key_ref: Option<String>,
    state: Closed,
}

/// What the screens may read of a message.
pub(crate) enum Content<'a> {
    Plain(&'a [SpanDto]),
    Open(&'a Opened),
    Closed {
        state: Closed,
        #[expect(dead_code, reason = "read by the views")]
        revision: i64,
    },
    Deleted,
}

/// A row's name: the chat and the message id. The same id in another chat is another row.
type RowName = (String, String);

/// The core's part of encrypted chats. A session's end replaces it whole.
#[derive(Default)]
pub(crate) struct Chats {
    opened: HashMap<RowName, Opened>,
    closed: HashMap<RowName, ClosedRow>,
    pub(super) keys: KeyCache,
    /// Keys to be asked for, by chat and ref, until something is known of them.
    wanted: BTreeSet<(String, String)>,
    /// Devices a list says are removed, by user.
    removed: HashSet<(String, String)>,
    /// This device may not open anything now, whatever keys it holds.
    locked: bool,
}

/// Opens a row with a key; `shown` is the author its id was shown under before.
fn open_row(
    id: &str,
    row: &ClosedRow,
    shown: Option<&str>,
    keys: &KeyCache,
    locked: bool,
    key_ref: &mut Option<String>,
) -> Result<Option<Opened>, Closed> {
    let damaged = Closed::Damaged;
    let bytes = from_base64url(&row.sealed).ok_or(damaged)?;
    let optional = |author: Option<&str>| match author {
        Some(author) => user_id(author).map(Some).ok_or(damaged),
        None => Ok(None),
    };
    let message = uuid::Uuid::parse_str(id).map_err(|_| damaged)?;
    let expected = Expected {
        kind: SealedKind::Message,
        chat: chat_id(&row.chat).ok_or(damaged)?,
        message: semaphore_e2ee::MessageId::new(message.into_bytes()),
        revision: u32::try_from(row.revision).map_err(|_| damaged)?,
        row_author: optional(row.author.as_deref())?,
        shown_author: optional(shown)?,
    };
    let refused = |error: ReadError| Closed::from(error.outcome());
    let unopened = read_message(&bytes, &expected).map_err(refused)?;
    let reference = base64url(unopened.key_ref().as_bytes());
    *key_ref = Some(reference.clone());
    let key = match keys.get(&(row.chat.clone(), reference)) {
        Some(KeyState::Open(_)) if locked => return Err(Closed::Waiting),
        Some(KeyState::Open(key)) => key,
        Some(KeyState::Closed(state)) => return Err(*state),
        None => return Ok(None),
    };
    let (header, key) = &**key;
    let read = unopened.open(header, key).map_err(refused)?;
    let Sealed::Message(body) = read.content else {
        return Err(damaged);
    };
    let spans = serde_json::to_value(&body.spans)
        .and_then(serde_json::from_value)
        .map_err(|_| damaged)?;
    Ok(Some(Opened {
        author: user_text(read.author),
        revision: expected.revision,
        sealed: row.sealed.clone(),
        spans,
        files: body.files,
        reply_to: body
            .reply_to
            .map(|reply| uuid::Uuid::from_bytes(*reply.as_bytes()).to_string()),
        device: uuid::Uuid::from_bytes(*read.device.as_bytes()).to_string(),
        newer_waits: false,
    }))
}

impl Chats {
    /// Takes a sealed row in. True if a key is wanted that was not before.
    fn take(&mut self, id: &str, row: ClosedRow) -> bool {
        let name = (row.chat.clone(), id.to_owned());
        if let Some(opened) = self.opened.get(&name)
            && (i64::from(opened.revision) > row.revision || opened.sealed == row.sealed)
        {
            return false;
        }
        // Only bytes that fit their row hold a lower revision off.
        if self
            .closed
            .get(&name)
            .is_some_and(|held| held.key_ref.is_some() && held.revision > row.revision)
        {
            return false;
        }
        self.closed.insert(name.clone(), row);
        self.open(&name)
    }

    /// Opens a row that is not open, as far as it can be. True if its key is wanted anew.
    fn open(&mut self, name: &RowName) -> bool {
        let Some(row) = self.closed.get_mut(name) else {
            return false;
        };
        let before = self.opened.get(name);
        let mut key_ref = None;
        let result = open_row(
            &name.1,
            row,
            before.map(|opened| opened.author.as_str()),
            &self.keys,
            self.locked,
            &mut key_ref,
        );
        row.key_ref = key_ref;
        match result {
            Ok(Some(opened)) => {
                self.closed.remove(name);
                self.opened.insert(name.clone(), opened);
                false
            }
            other => {
                let wanted = other.is_ok();
                row.state = other.err().unwrap_or(Closed::Waiting);
                // A format that is too new can't be checked, and is still worth a word.
                let newer =
                    (row.key_ref.is_some() || row.state == Closed::TooNew).then_some(row.revision);
                let key = row.key_ref.clone().map(|key| (row.chat.clone(), key));
                if let (Some(revision), Some(opened)) = (newer, self.opened.get_mut(name)) {
                    opened.newer_waits |= revision > i64::from(opened.revision);
                }
                match key {
                    Some(key) if wanted => self.wanted.insert(key),
                    _ => false,
                }
            }
        }
    }

    fn forget(&mut self, name: &RowName) {
        self.opened.remove(name);
        self.closed.remove(name);
    }

    /// The rows that name this key.
    fn rows_of(&self, key: &(String, String)) -> Vec<RowName> {
        let rows = self.closed.iter();
        rows.filter(|(_, row)| row.chat == key.0 && row.key_ref.as_ref() == Some(&key.1))
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The keys that are waited for are wanted again, also those the cache has let go of while
    /// their rows were waiting.
    fn retry_waiting(&mut self) {
        let waiting = self.keys.take_waiting();
        self.wanted.extend(waiting);
        let rows = self.closed.values();
        let lost = rows
            .filter(|row| row.state == Closed::Waiting)
            .filter_map(|row| Some((row.chat.clone(), row.key_ref.clone()?)))
            .filter(|key| self.keys.get(key).is_none());
        self.wanted.extend(lost);
    }

    pub(crate) fn wanted(&self) -> impl Iterator<Item = &(String, String)> {
        self.wanted.iter()
    }

    /// Drops opened messages nothing names any more, past the limit. Their bytes are still in
    /// the stores, to be opened again.
    fn trim(&mut self, named: &HashSet<String>) {
        if self.opened.len() <= MAX_OPENED {
            return;
        }
        let quoted: HashSet<String> = self
            .opened
            .iter()
            .filter(|(name, _)| named.contains(&name.1))
            .filter_map(|(_, opened)| opened.reply_to.clone())
            .collect();
        self.opened
            .retain(|name, _| named.contains(&name.1) || quoted.contains(&name.1));
    }

    /// Whether there is no room for this row among those not open.
    fn is_full(&self, name: &RowName) -> bool {
        self.closed.len() >= MAX_OPENED && !self.closed.contains_key(name)
    }

    /// Lets rows that are not open go: those nothing names first. One that comes again is taken
    /// as new, and its key asked for.
    fn make_room(&mut self, named: &HashSet<String>) {
        self.closed.retain(|name, _| named.contains(&name.1));
        if self.closed.len() >= MAX_OPENED
            && let Some(any) = self.closed.keys().next().cloned()
        {
            self.closed.remove(&any);
        }
    }

    pub(crate) fn is_removed(&self, user: &str, device: &str) -> bool {
        self.removed.contains(&(user.to_owned(), device.to_owned()))
    }
}

impl State {
    /// Opens a row if its key is here, else notes the key as wanted. Called wherever rows of a
    /// direct message come in.
    pub(crate) fn take_sealed(&mut self, dto: &MessageDto) {
        if dto.deleted_at.is_some() {
            if let Some(chat) = &dto.direct_message_group_id {
                self.sealed.forget(&(chat.clone(), dto.id.clone()));
            }
            return;
        }
        let (Some(sealed), Some(chat), None) =
            (&dto.sealed, &dto.direct_message_group_id, &dto.channel_id)
        else {
            return;
        };
        let row = ClosedRow {
            chat: chat.clone(),
            author: dto.author_id.clone(),
            revision: dto.revision.unwrap_or(0),
            sealed: sealed.clone(),
            key_ref: None,
            state: Closed::Waiting,
        };
        if self.sealed.is_full(&(chat.clone(), dto.id.clone())) {
            let named = self.named_messages();
            self.sealed.make_room(&named);
        }
        if self.sealed.take(&dto.id, row) {
            self.e2ee.wake();
        }
    }

    /// What a message says. Never the server's stand-in for a sealed one.
    pub(crate) fn content_of<'a>(&'a self, dto: &'a MessageDto) -> Content<'a> {
        if dto.deleted_at.is_some() {
            return Content::Deleted;
        }
        // Channels have no sealed messages.
        let name = dto.direct_message_group_id.as_ref();
        let name = name
            .filter(|_| dto.channel_id.is_none())
            .map(|chat| (chat.clone(), dto.id.clone()));
        // What was opened stands, also against a readable or an older copy.
        if let Some(opened) = name.as_ref().and_then(|name| self.sealed.opened.get(name)) {
            return Content::Open(opened);
        }
        // There the words are somebody's own.
        let stands_in = dto.channel_id.is_none()
            && matches!(
                dto.spans.as_slice(),
                [span] if span.text.as_deref() == Some(STAND_IN)
            );
        // A row seen sealed stays so, whatever a readable copy of it says.
        let row = name.as_ref().and_then(|name| self.sealed.closed.get(name));
        if dto.sealed.is_none() && !stands_in && row.is_none() {
            return Content::Plain(&dto.spans);
        }
        let state = if dto.channel_id.is_some() {
            Closed::Damaged
        } else {
            row.map_or(Closed::Waiting, |row| row.state)
        };
        Content::Closed {
            state,
            revision: dto.revision.unwrap_or(0),
        }
    }

    /// The messages something shown names: the rows of the windows and what they quote, and the
    /// last message of each direct chat. Pins are of channels, which have no sealed messages.
    fn named_messages(&self) -> HashSet<String> {
        let mut named = HashSet::new();
        for row in self.windows.values().flat_map(|window| window.rows()) {
            let dto = &row.message.dto;
            named.insert(dto.id.clone());
            named.extend(dto.reply_to.as_ref().map(|reply| reply.id.clone()));
        }
        let groups = self.cache.dm_groups(&keys::op(keys::DMS));
        let last = groups.into_iter().flatten();
        named.extend(last.filter_map(|group| Some(group.last_message.as_ref()?.id.clone())));
        named
    }

    /// Keeps what is opened within its limit.
    pub(crate) fn trim_sealed(&mut self) {
        if self.sealed.opened.len() > MAX_OPENED {
            let named = self.named_messages();
            self.sealed.trim(&named);
        }
    }

    /// Something is known of a key: its rows are opened, or say why not, and are drawn again.
    pub(crate) fn settle_key(&mut self, name: (String, String), key: KeyState) {
        self.sealed.wanted.remove(&name);
        let rows = self.sealed.rows_of(&name);
        self.sealed.keys.insert(name, key);
        self.open_rows(&rows);
    }

    fn open_rows(&mut self, rows: &[RowName]) {
        for name in rows {
            self.sealed.open(name);
        }
        let ids: Vec<String> = rows.iter().map(|name| name.1.clone()).collect();
        self.redraw(&ids);
    }

    /// The keys that are waited for are asked for again.
    pub(crate) fn retry_waiting_keys(&mut self) {
        self.sealed.retry_waiting();
    }

    /// Whether this device may open anything now: not once it is removed, for one. Rows that
    /// waited for that are opened when it may again.
    pub(crate) fn set_may_open(&mut self, may: bool) {
        if self.sealed.locked != may {
            return;
        }
        self.sealed.locked = !may;
        if may {
            let rows = self.sealed.closed.iter();
            let held: Vec<RowName> = rows
                .filter(|(_, row)| {
                    let key = row.key_ref.clone().map(|key| (row.chat.clone(), key));
                    let key = key.and_then(|key| self.sealed.keys.get(&key));
                    matches!(key, Some(KeyState::Open(_)))
                })
                .map(|(name, _)| name.clone())
                .collect();
            self.open_rows(&held);
        }
    }

    pub(crate) fn set_removed_devices(&mut self, removed: HashSet<(String, String)>) {
        if self.sealed.removed == removed {
            return;
        }
        let changed: HashSet<&(String, String)> =
            self.sealed.removed.symmetric_difference(&removed).collect();
        let rows: Vec<String> = self
            .sealed
            .opened
            .iter()
            .filter(|(_, row)| changed.contains(&(row.author.clone(), row.device.clone())))
            .map(|(name, _)| name.1.clone())
            .collect();
        self.sealed.removed = removed;
        self.redraw(&rows);
    }

    fn redraw(&mut self, ids: &[String]) {
        for window in self.windows.values_mut() {
            for id in ids {
                window.edit(id, |_| {});
            }
        }
    }
}

/// [`State::content_of`], owned, for tests until the views read it.
#[doc(hidden)]
#[derive(Clone, PartialEq, Eq)]
pub enum E2eeRow {
    Plain(String),
    Open {
        text: String,
        author: String,
        revision: u32,
        reply_to: Option<String>,
        files: usize,
        removed_device: bool,
        newer_waits: bool,
    },
    Closed(Closed),
    Deleted,
}

// The text is never printed.
impl std::fmt::Debug for E2eeRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plain(_) => f.write_str("Plain(..)"),
            Self::Open {
                revision,
                newer_waits,
                removed_device,
                ..
            } => write!(
                f,
                "Open(revision {revision}, newer waits {newer_waits}, removed {removed_device})"
            ),
            Self::Closed(state) => write!(f, "{state:?}"),
            Self::Deleted => f.write_str("Deleted"),
        }
    }
}

fn text_of(spans: &[SpanDto]) -> String {
    spans
        .iter()
        .filter_map(|span| span.text.as_deref())
        .collect()
}

impl Core {
    /// [`State::take_sealed`] for tests, until the pages and events call it.
    #[doc(hidden)]
    pub fn e2ee_take_rows(&self, rows: &[MessageDto]) {
        self.write(|state, _| rows.iter().for_each(|row| state.take_sealed(row)));
    }

    #[doc(hidden)]
    pub fn e2ee_row(&self, dto: &MessageDto) -> E2eeRow {
        self.read(|state| match state.content_of(dto) {
            Content::Plain(spans) => E2eeRow::Plain(text_of(spans)),
            Content::Open(opened) => E2eeRow::Open {
                text: text_of(&opened.spans),
                author: opened.author.clone(),
                revision: opened.revision,
                reply_to: opened.reply_to.clone(),
                files: opened.files.len(),
                removed_device: state.sealed.is_removed(&opened.author, &opened.device),
                newer_waits: opened.newer_waits,
            },
            Content::Closed { state, .. } => E2eeRow::Closed(state),
            Content::Deleted => E2eeRow::Deleted,
        })
    }

    /// "Try again" on a message that is not open: its key is asked for anew.
    pub fn e2ee_open_again(&self, message_id: &str) {
        self.write(|state, _| {
            let rows = state.sealed.closed.iter();
            let names: Vec<(String, String)> = rows
                .filter(|(name, _)| name.1 == message_id)
                .filter_map(|(_, row)| Some((row.chat.clone(), row.key_ref.clone()?)))
                .collect();
            for name in names {
                if !matches!(state.sealed.keys.get(&name), Some(KeyState::Open(_))) {
                    state.sealed.keys.remove(&name);
                    state.sealed.wanted.insert(name);
                    state.e2ee.nudge();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use semaphore_e2ee::{ChatId, Hash, Header, HeaderContext, List, SendingKey, UserId};
    use serde_json::Value;

    use super::*;
    use crate::platform::{Clock, EventSink};

    fn hex(value: &Value) -> Vec<u8> {
        let text = value.as_str().unwrap();
        let byte = |at| u8::from_str_radix(&text[at..at + 2], 16).unwrap();
        (0..text.len()).step_by(2).map(byte).collect()
    }

    fn array<const N: usize>(value: &Value) -> [u8; N] {
        hex(value).try_into().unwrap()
    }

    fn id(value: &Value) -> Option<String> {
        (!value.is_null()).then(|| uuid::Uuid::from_bytes(array(value)).to_string())
    }

    fn header(file: &Value, name: &str) -> Header {
        let context = &file["headers"][name]["context"];
        let list = |name: &Value| {
            let stored = &file["lists"][name.as_str().unwrap()];
            List::read(UserId::new(array(&stored["user"])), &hex(&stored["bytes"])).unwrap()
        };
        let lists: Vec<List> = context["lists"]
            .as_array()
            .unwrap()
            .iter()
            .map(list)
            .collect();
        let lists: Vec<&List> = lists.iter().collect();
        let people = [0, 1].map(|at| UserId::new(array(&context["people"][at])));
        Header::read(
            &hex(&file["headers"][name]["bytes"]),
            &HeaderContext {
                key_ref: Hash(array(&context["key_ref"])),
                chat: ChatId::new(array(&context["chat"])),
                people,
                me: UserId::new(array(&context["me"])),
                lists: &lists,
            },
        )
        .unwrap()
    }

    /// The cases the web's reader is held to, through the overlay's own opening.
    #[test]
    fn the_shared_cases_of_sealed_messages_open_or_say_why_not() {
        let file: Value = serde_json::from_str(include_str!(
            "../../../../semaphore-e2ee/tests/vectors/message.json"
        ))
        .unwrap();
        let (mut opened, mut refused) = (0, 0);
        for (which, good) in [("good", true), ("bad", false)] {
            for case in file[which].as_array().unwrap() {
                let context = &case["context"];
                let expected = &context["expected"];
                // 1 is a message; what is longer than its few bytes is held as a hash.
                if expected["kind"] != 1 || case.get("bytes").is_none() {
                    continue;
                }
                let bytes = match case["bytes"].as_str() {
                    Some(_) => hex(&case["bytes"]),
                    None => continue,
                };
                let row = ClosedRow {
                    chat: id(&expected["chat"]).unwrap(),
                    author: id(&expected["row_author"]),
                    revision: expected["revision"].as_i64().unwrap(),
                    sealed: base64url(&bytes),
                    key_ref: None,
                    state: Closed::Waiting,
                };
                let message = id(&expected["message"]).unwrap();
                let header = header(&file, context["header"].as_str().unwrap());
                let key = SendingKey::for_tests(&array(&context["key"]));
                let mut keys = KeyCache::default();
                let shown = id(&expected["shown_author"]);
                let mut reference = None;
                // The first look names the key the bytes ask for.
                let _ = open_row(
                    &message,
                    &row,
                    shown.as_deref(),
                    &keys,
                    false,
                    &mut reference,
                );
                if let Some(reference) = reference.clone() {
                    let name = (row.chat.clone(), reference);
                    keys.insert(name, KeyState::Open(Arc::new((header, key))));
                }
                let read = open_row(
                    &message,
                    &row,
                    shown.as_deref(),
                    &keys,
                    false,
                    &mut reference,
                );
                let name = &case["name"];
                if good {
                    let read = read.ok().flatten().unwrap_or_else(|| panic!("{name}"));
                    if let Some(spans) = case["out"]["content"]["spans"].as_array() {
                        let words = |span: &Value| span["text"].as_str().map(str::to_owned);
                        let expected: String = spans.iter().filter_map(words).collect();
                        assert_eq!(text_of(&read.spans), expected, "{name}");
                    }
                    opened += 1;
                } else {
                    let why = match case["error"].as_str().unwrap() {
                        "too new" => Closed::TooNew,
                        "waiting" => Closed::Waiting,
                        _ => Closed::Damaged,
                    };
                    assert_eq!(read.err(), Some(why), "{name}");
                    refused += 1;
                }
            }
        }
        assert!(opened > 5 && refused > 20, "{opened} {refused}");
    }

    fn name(n: usize) -> RowName {
        ("chat".into(), n.to_string())
    }

    fn waiting(key: &str) -> ClosedRow {
        ClosedRow {
            chat: "chat".into(),
            author: None,
            revision: 0,
            sealed: String::new(),
            key_ref: Some(key.into()),
            state: Closed::Waiting,
        }
    }

    #[test]
    fn a_waiting_row_has_its_key_asked_for_after_the_cache_let_go_of_it() {
        let mut chats = Chats::default();
        chats.closed.insert(name(1), waiting("gone"));
        chats.closed.insert(name(2), waiting("held"));
        let damaged = KeyState::Closed(Closed::Damaged);
        chats.keys.insert(("chat".into(), "held".into()), damaged);
        chats.retry_waiting();
        let wanted: Vec<&str> = chats.wanted().map(|key| key.1.as_str()).collect();
        assert_eq!(wanted, ["gone"]);
    }

    #[test]
    fn rows_that_nothing_names_go_first_past_the_limit() {
        let mut chats = Chats::default();
        for n in 0..MAX_OPENED {
            chats.closed.insert(name(n), waiting("key"));
        }
        assert!(chats.is_full(&name(MAX_OPENED)) && !chats.is_full(&name(1)));
        let named = HashSet::from(["7".to_owned(), "4999".to_owned()]);
        chats.make_room(&named);
        assert_eq!(chats.closed.len(), 2);
        assert!(chats.closed.contains_key(&name(7)) && chats.closed.contains_key(&name(4999)));
    }

    struct Quiet;

    impl Clock for Quiet {
        fn now_ms(&self) -> u64 {
            0
        }
    }

    impl EventSink for Quiet {
        fn on_event(&self, _: crate::CoreEvent) {}
    }

    fn opened(reply_to: Option<&str>) -> Opened {
        Opened {
            author: "them".into(),
            revision: 0,
            sealed: String::new(),
            spans: Vec::new(),
            files: Vec::new(),
            reply_to: reply_to.map(str::to_owned),
            device: "device".into(),
            newer_waits: false,
        }
    }

    #[test]
    fn what_the_chat_list_names_and_what_that_quotes_stay_open() {
        let core = Core::new(Arc::new(Quiet), Arc::new(Quiet));
        let groups = serde_json::json!([{
            "id": "chat", "name": null, "isGroup": false,
            "createdAt": "2026-09-20T10:00:00.000Z", "members": [],
            "lastMessage": { "id": "1", "authorId": null, "sentAt": "2026-09-20T10:00:00.000Z",
                "spans": [] },
        }]);
        let groups = serde_json::from_value(groups).unwrap();
        core.write(|state, _| {
            let key = keys::op(keys::DMS);
            state
                .cache
                .set(key, crate::cache::CacheValue::DmGroups(groups), 0);
            state.sealed.opened.insert(name(1), opened(Some("2")));
            for n in 2..=MAX_OPENED + 1 {
                state.sealed.opened.insert(name(n), opened(None));
            }
            state.trim_sealed();
            let mut left: Vec<&str> = state.sealed.opened.keys().map(|n| n.1.as_str()).collect();
            left.sort_unstable();
            assert_eq!(left, ["1", "2"]);
        });
    }
}

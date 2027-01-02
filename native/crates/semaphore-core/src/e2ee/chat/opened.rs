//! The overlay: what was opened of sealed messages, by message id. [`State::content_of`] is the
//! only way to read a message's text.

use std::collections::{BTreeSet, HashMap, HashSet};

use semaphore_e2ee::{
    Content as Sealed, Expected, FileRef, Outcome, ReadError, SealedKind, base64url,
    from_base64url, read_message,
};
use semaphore_wire::types::{MessageDto, SpanDto};

use super::keys::{KeyCache, KeyState, chat_id, user_id, user_text};
use crate::Core;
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
    pub chat: String,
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

/// The core's part of encrypted chats. A session's end replaces it whole.
#[derive(Default)]
pub(crate) struct Chats {
    opened: HashMap<String, Opened>,
    closed: HashMap<String, ClosedRow>,
    pub(super) keys: KeyCache,
    /// Keys to be asked for, by chat and ref, until something is known of them.
    wanted: BTreeSet<(String, String)>,
    /// Devices a list says are removed, by user.
    removed: HashSet<(String, String)>,
}

/// Opens a row with a key; `shown` is the author its id was shown under before.
fn open_row(
    id: &str,
    row: &ClosedRow,
    shown: Option<&str>,
    keys: &KeyCache,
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
        chat: row.chat.clone(),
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
        if let Some(opened) = self.opened.get(id)
            && opened.chat == row.chat
            && (i64::from(opened.revision) > row.revision || opened.sealed == row.sealed)
        {
            return false;
        }
        if self
            .closed
            .get(id)
            .is_some_and(|held| held.chat == row.chat && held.revision > row.revision)
        {
            return false;
        }
        if self.closed.len() >= MAX_OPENED
            && !self.closed.contains_key(id)
            && let Some(any) = self.closed.keys().next().cloned()
        {
            self.closed.remove(&any);
        }
        self.closed.insert(id.to_owned(), row);
        self.open(id)
    }

    /// Opens a row that is not open, as far as it can be. True if its key is wanted anew.
    fn open(&mut self, id: &str) -> bool {
        let Some(row) = self.closed.get_mut(id) else {
            return false;
        };
        let before = self.opened.get(id).filter(|opened| opened.chat == row.chat);
        let mut key_ref = None;
        let result = open_row(
            id,
            row,
            before.map(|opened| opened.author.as_str()),
            &self.keys,
            &mut key_ref,
        );
        row.key_ref = key_ref;
        match result {
            Ok(Some(opened)) => {
                self.closed.remove(id);
                self.opened.insert(id.to_owned(), opened);
                false
            }
            other => {
                let wanted = other.is_ok();
                row.state = other.err().unwrap_or(Closed::Waiting);
                let revision = row.revision;
                let name = row.key_ref.clone().map(|key| (row.chat.clone(), key));
                if let Some(opened) = self.opened.get_mut(id) {
                    opened.newer_waits |= revision > i64::from(opened.revision);
                }
                match name {
                    Some(name) if wanted => self.wanted.insert(name),
                    _ => false,
                }
            }
        }
    }

    fn forget(&mut self, id: &str) {
        self.opened.remove(id);
        self.closed.remove(id);
    }

    /// The rows that name this key.
    fn rows_of(&self, name: &(String, String)) -> Vec<String> {
        let rows = self.closed.iter();
        rows.filter(|(_, row)| row.chat == name.0 && row.key_ref.as_ref() == Some(&name.1))
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub(crate) fn wanted(&self) -> impl Iterator<Item = &(String, String)> {
        self.wanted.iter()
    }

    /// Drops messages nothing names any more, past the limit. Their bytes are still in the
    /// stores, to be opened again.
    pub(crate) fn trim<'a>(&mut self, named: impl Iterator<Item = &'a str>) {
        if self.opened.len() > MAX_OPENED {
            let named: HashSet<&str> = named.collect();
            self.opened.retain(|id, _| named.contains(id.as_str()));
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
            self.sealed.forget(&dto.id);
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
        if self.sealed.take(&dto.id, row) {
            self.e2ee.wake();
        }
    }

    /// What a message says. Never the server's stand-in for a sealed one.
    pub(crate) fn content_of<'a>(&'a self, dto: &'a MessageDto) -> Content<'a> {
        if dto.deleted_at.is_some() {
            return Content::Deleted;
        }
        let chat = dto.direct_message_group_id.as_deref();
        // What was opened stands, also against a readable or an older copy.
        if dto.channel_id.is_none()
            && let Some(opened) = self.sealed.opened.get(&dto.id)
            && chat == Some(opened.chat.as_str())
        {
            return Content::Open(opened);
        }
        // Channels have no sealed messages: there the words are somebody's own.
        let stands_in = dto.channel_id.is_none()
            && matches!(
                dto.spans.as_slice(),
                [span] if span.text.as_deref() == Some(STAND_IN)
            );
        if dto.sealed.is_none() && !stands_in {
            return Content::Plain(&dto.spans);
        }
        let state = if dto.channel_id.is_some() {
            Closed::Damaged
        } else {
            let row = self.sealed.closed.get(&dto.id);
            row.filter(|row| chat == Some(row.chat.as_str()))
                .map_or(Closed::Waiting, |row| row.state)
        };
        Content::Closed {
            state,
            revision: dto.revision.unwrap_or(0),
        }
    }

    /// Something is known of a key: its rows are opened, or say why not, and are drawn again.
    pub(crate) fn settle_key(&mut self, name: (String, String), key: KeyState) {
        self.sealed.wanted.remove(&name);
        let rows = self.sealed.rows_of(&name);
        self.sealed.keys.insert(name, key);
        for id in &rows {
            self.sealed.open(id);
        }
        self.redraw(&rows);
    }

    /// The keys that are waited for are asked for again.
    pub(crate) fn retry_waiting_keys(&mut self) {
        let waiting = self.sealed.keys.take_waiting();
        self.sealed.wanted.extend(waiting);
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
            .map(|(id, _)| id.clone())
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
            let row = state.sealed.closed.get(message_id);
            let Some((chat, Some(key))) = row.map(|row| (row.chat.clone(), row.key_ref.clone()))
            else {
                return;
            };
            let name = (chat, key);
            if !matches!(state.sealed.keys.get(&name), Some(KeyState::Open(_))) {
                state.sealed.keys.remove(&name);
                state.sealed.wanted.insert(name);
                state.e2ee.nudge();
            }
        });
    }
}

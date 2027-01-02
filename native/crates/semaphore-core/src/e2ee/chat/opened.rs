//! The overlay: what was opened of sealed messages, by chat and message id.
//! [`State::content_of`] is the only way to read a message's text.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use semaphore_e2ee::{
    Content as Sealed, Expected, FileRef, Outcome, ReadError, SealedKind, base64url,
    from_base64url, read_message,
};
use semaphore_wire::types::{MessageDto, SpanDto};
use tokio::sync::Notify;
use tokio::time::{Instant, timeout_at};

use super::keys::{KeyCache, KeyState, chat_id, user_id, user_text};
use crate::Core;
use crate::cache::keys;
use crate::client::State;
use crate::e2ee::words;
use crate::model::ViewKey;

/// The longest a page waits for the keys of its sealed rows before it is shown without them.
const OPEN_WAIT: Duration = Duration::from_millis(1500);
/// The most messages kept open, and the most kept as not open.
const MAX_OPENED: usize = 5000;
/// The most deleted message ids remembered of one chat.
const MAX_DELETED: usize = 500;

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
    /// A readable message, removed or not.
    Plain(&'a [SpanDto]),
    Open(&'a Opened),
    /// Sealed, and not open here. `retry`: asking for its key again may help.
    Closed {
        state: Closed,
        retry: bool,
    },
    /// A sealed message that was deleted: nobody reads it.
    Deleted,
}

/// Whether the spans are this one text and nothing else.
fn is_only(spans: &[SpanDto], words: &str) -> bool {
    matches!(spans, [span] if span.text.as_deref() == Some(words))
}

/// Whether the spans are what the server writes where a sealed message's text would be. In a
/// channel the same words are somebody's own.
pub(crate) fn is_stand_in(spans: &[SpanDto]) -> bool {
    is_only(spans, words::UPDATE_TO_READ)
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
    /// The engine's answer to whether a key can come: `None` if none can, else the keys that
    /// can't for now.
    coming: Option<BTreeSet<(String, String)>>,
    /// Keys a page has waited for in vain, until they are asked for anew.
    vain: HashSet<(String, String)>,
    /// Ids of deleted messages by chat, oldest first: none of them is opened or kept.
    deleted: HashMap<String, VecDeque<String>>,
    /// Told each time something is known of a key, or of whether keys can come.
    settled: Arc<Notify>,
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
        if self.is_deleted(&name) {
            return false;
        }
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

    /// A deleted message: its text goes, and it is not taken in again.
    fn forget(&mut self, name: &RowName) {
        self.opened.remove(name);
        self.closed.remove(name);
        if !self.is_deleted(name) {
            let ids = self.deleted.entry(name.0.clone()).or_default();
            if ids.len() == MAX_DELETED {
                ids.pop_front();
            }
            ids.push_back(name.1.clone());
        }
    }

    fn is_deleted(&self, name: &RowName) -> bool {
        self.deleted
            .get(&name.0)
            .is_some_and(|ids| ids.contains(&name.1))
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

    /// Whether nothing sealed was seen.
    fn is_empty(&self) -> bool {
        self.opened.is_empty() && self.closed.is_empty()
    }

    /// What a message says. Never the server's stand-in for a sealed one.
    pub(crate) fn content_of<'a>(&'a self, dto: &'a MessageDto) -> Content<'a> {
        // Channels have no sealed messages.
        let chat = dto.direct_message_group_id.as_ref();
        let chat = chat.filter(|_| dto.channel_id.is_none());
        let stands_in = chat.is_some() && is_stand_in(&dto.spans);
        if dto.deleted_at.is_some() {
            return if dto.sealed.is_some() || stands_in {
                Content::Deleted
            } else {
                Content::Plain(&dto.spans)
            };
        }
        let name = chat
            .filter(|_| !self.is_empty())
            .map(|chat| (chat.clone(), dto.id.clone()));
        // What was opened stands, also against a readable or an older copy.
        if let Some(opened) = name.as_ref().and_then(|name| self.opened.get(name)) {
            return Content::Open(opened);
        }
        // A row seen sealed stays so, whatever a readable copy of it says.
        let row = name.as_ref().and_then(|name| self.closed.get(name));
        if dto.sealed.is_none() && !stands_in && row.is_none() {
            return Content::Plain(&dto.spans);
        }
        let state = if dto.channel_id.is_some() {
            Closed::Damaged
        } else {
            row.map_or(Closed::Waiting, |row| row.state)
        };
        let retry = state == Closed::Damaged
            && row.is_some_and(|row| {
                let key = row.key_ref.clone().map(|key| (row.chat.clone(), key));
                key.is_some_and(|key| !matches!(self.keys.get(&key), Some(KeyState::Open(_))))
            });
        Content::Closed { state, retry }
    }

    /// The opened message of this id in this chat.
    pub(crate) fn opened_in(&self, chat: &str, id: &str) -> Option<&Opened> {
        if self.opened.is_empty() {
            return None;
        }
        self.opened.get(&(chat.to_owned(), id.to_owned()))
    }

    /// Whether this id of this chat was seen sealed.
    pub(crate) fn is_sealed(&self, chat: &str, id: &str) -> bool {
        if self.is_empty() {
            return false;
        }
        let name = (chat.to_owned(), id.to_owned());
        self.opened.contains_key(&name) || self.closed.contains_key(&name)
    }

    /// The message this row quotes by its sealed content, or by a quote of a sealed one.
    pub(crate) fn quoted_by<'a>(&'a self, dto: &'a MessageDto) -> Option<&'a str> {
        let chat = dto.direct_message_group_id.as_deref()?;
        if dto.channel_id.is_some() {
            return None;
        }
        match self.content_of(dto) {
            Content::Open(opened) => opened.reply_to.as_deref(),
            Content::Plain(_) => {
                let reply = dto.reply_to.as_ref()?;
                (is_stand_in(&reply.spans) || self.is_sealed(chat, &reply.id))
                    .then_some(reply.id.as_str())
            }
            _ => None,
        }
    }

    /// The keys that are asked for and that one of these rows waits on.
    fn wanted_by<'a>(
        &'a self,
        rows: &'a [MessageDto],
    ) -> impl Iterator<Item = (String, String)> + 'a {
        rows.iter().filter_map(|dto| {
            let chat = dto.direct_message_group_id.as_ref()?;
            let row = self.closed.get(&(chat.clone(), dto.id.clone()))?;
            let key = (row.chat.clone(), row.key_ref.clone()?);
            self.wanted.contains(&key).then_some(key)
        })
    }

    /// Whether a page of these rows has something to wait for: a key that can come.
    fn waits(&self, rows: &[MessageDto]) -> bool {
        let Some(held_up) = &self.coming else {
            return false;
        };
        !self.wanted.is_empty()
            && self
                .wanted_by(rows)
                .any(|key| !held_up.contains(&key) && !self.vain.contains(&key))
    }

    /// A page waited for these rows' keys and they did not come.
    fn gave_up(&mut self, rows: &[MessageDto]) {
        let keys: Vec<_> = self.wanted_by(rows).collect();
        self.vain.extend(keys);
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
        self.take_bytes(chat, &dto.id, dto.author_id.as_ref(), dto.revision, sealed);
    }

    /// [`State::take_sealed`] for each row. Rows on screen that quote one of them are drawn again
    /// with what is known of it now: called in the write that puts the rows in their window.
    pub(crate) fn take_rows<'a>(&mut self, rows: impl IntoIterator<Item = &'a MessageDto>) {
        let mut ids: HashSet<&str> = HashSet::new();
        for dto in rows {
            self.take_sealed(dto);
            if dto.channel_id.is_none() && dto.direct_message_group_id.is_some() {
                ids.insert(dto.id.as_str());
            }
        }
        if !self.sealed.is_empty() {
            self.touch_quoting(&ids);
        }
    }

    fn touch_quoting(&mut self, ids: &HashSet<&str>) {
        if ids.is_empty() {
            return;
        }
        for window in self.windows.values_mut() {
            window.touch_quoting(ids, &self.sealed);
        }
    }

    fn take_bytes(
        &mut self,
        chat: &str,
        id: &str,
        author: Option<&String>,
        revision: Option<i64>,
        sealed: &str,
    ) {
        let row = ClosedRow {
            chat: chat.to_owned(),
            author: author.cloned(),
            revision: revision.unwrap_or(0),
            sealed: sealed.to_owned(),
            key_ref: None,
            state: Closed::Waiting,
        };
        if self.sealed.is_full(&(chat.to_owned(), id.to_owned())) {
            let named = self.named_messages();
            self.sealed.make_room(&named);
        }
        if self.sealed.take(id, row) {
            self.e2ee.wake();
        }
    }

    /// The last messages of the chat list that are sealed.
    pub(crate) fn take_previews(&mut self) {
        let groups = self.cache.dm_groups(&keys::op(keys::DMS));
        let sealed: Vec<_> = groups
            .into_iter()
            .flatten()
            .filter_map(|group| {
                let last = group.last_message.as_ref()?;
                let bytes = last.sealed.clone()?;
                Some((group.id.clone(), last.clone(), bytes))
            })
            .collect();
        for (chat, last, bytes) in sealed {
            self.take_bytes(
                &chat,
                &last.id,
                last.author_id.as_ref(),
                last.revision,
                &bytes,
            );
        }
    }

    /// [`Chats::content_of`].
    pub(crate) fn content_of<'a>(&'a self, dto: &'a MessageDto) -> Content<'a> {
        self.sealed.content_of(dto)
    }

    /// A deleted message: nothing of it is kept.
    pub(crate) fn forget_sealed(&mut self, chat: &str, id: &str) {
        // Rows that quote it are told first: afterwards nothing says that they do.
        if !self.sealed.is_empty() {
            self.touch_quoting(&HashSet::from([id]));
        }
        self.sealed.forget(&(chat.to_owned(), id.to_owned()));
    }

    /// Whether a notification or its list row is about a sealed message.
    pub(crate) fn is_sealed_notice(
        &self,
        chat: Option<&str>,
        channel: Option<&str>,
        id: &str,
        spans: &[SpanDto],
    ) -> bool {
        channel.is_none()
            && chat.is_some_and(|chat| {
                is_stand_in(spans)
                    || is_only(spans, words::SEALED_NOTIFICATION_TEXT)
                    || self.sealed.is_sealed(chat, id)
            })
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
        self.sealed.vain.remove(&name);
        let rows = self.sealed.rows_of(&name);
        self.sealed.keys.insert(name, key);
        self.open_rows(&rows);
        self.sealed.settled.notify_waiters();
    }

    fn open_rows(&mut self, rows: &[RowName]) {
        for name in rows {
            self.sealed.open(name);
        }
        let ids: Vec<String> = rows.iter().map(|name| name.1.clone()).collect();
        self.redraw(&ids);
    }

    /// The engine's answer to whether a key can come; see [`Chats::coming`].
    pub(crate) fn set_keys_coming(&mut self, coming: Option<BTreeSet<(String, String)>>) {
        if self.sealed.coming != coming {
            self.sealed.coming = coming;
            self.sealed.settled.notify_waiters();
        }
    }

    /// These keys are asked for anew: a page may wait for them again.
    pub(crate) fn asking_keys(&mut self, names: &[(String, String)]) {
        for name in names {
            self.sealed.vain.remove(name);
        }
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

    /// Draws again all that shows one of these messages: their rows, the rows that quote them,
    /// the chat list and search results.
    fn redraw(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        for window in self.windows.values_mut() {
            for id in ids {
                window.edit(id, |_| {});
            }
        }
        let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.touch_quoting(&ids);
        let groups = self.cache.dm_groups(&keys::op(keys::DMS));
        let listed = groups.into_iter().flatten().any(|group| {
            let last = group.last_message.as_ref();
            last.is_some_and(|last| ids.contains(last.id.as_str()))
        });
        if listed {
            self.view_changed(ViewKey::DirectMessages);
        }
        // A hit is drawn when its page is read, so one of these is read again.
        let stale: Vec<_> = self
            .cache
            .keys_with_op(keys::SEARCH_DM)
            .into_iter()
            .filter(|key| {
                let hits = self.cache.search(key);
                hits.is_some_and(|pages| {
                    pages.hits.iter().any(|hit| {
                        hit.row.sealed.is_some()
                            && hit.row.id.as_deref().is_some_and(|id| ids.contains(id))
                    })
                })
            })
            .collect();
        for key in stale {
            self.invalidate(&key);
        }
    }
}

impl Core {
    /// Waits for the keys of a page's sealed rows, so that a chat doesn't open as a wall of
    /// unopened messages: only while they can come, and until `deadline` at the latest. The first
    /// wait of a load sets it to [`OPEN_WAIT`] from then, so that a load which reads more than
    /// once waits no longer than that in all.
    pub(crate) async fn await_keys(
        &self,
        rows: &[MessageDto],
        session: u64,
        deadline: &mut Option<Instant>,
    ) {
        if rows.iter().all(|dto| dto.sealed.is_none()) {
            return;
        }
        let waiting = |state: &State| state.session_epoch == session && state.sealed.waits(rows);
        let settled = self.write(|state, _| {
            if state.session_epoch == session {
                rows.iter().for_each(|dto| state.take_sealed(dto));
            }
            waiting(state).then(|| state.sealed.settled.clone())
        });
        let Some(settled) = settled else {
            return;
        };
        let until = *deadline.get_or_insert_with(|| Instant::now() + OPEN_WAIT);
        if until <= Instant::now() {
            return;
        }
        let all = async {
            loop {
                let told = settled.notified();
                let mut told = std::pin::pin!(told);
                told.as_mut().enable();
                if !self.read(waiting) {
                    break;
                }
                told.await;
            }
        };
        if timeout_at(until, all).await.is_err() {
            self.write(|state, _| {
                if state.session_epoch == session {
                    state.sealed.gave_up(rows);
                }
            });
        }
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
                    state.sealed.vain.remove(&name);
                    state.sealed.wanted.insert(name);
                    state.e2ee.nudge();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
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
                        let read: String = read
                            .spans
                            .iter()
                            .filter_map(|s| s.text.as_deref())
                            .collect();
                        assert_eq!(read, expected, "{name}");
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
    fn a_deleted_message_and_a_session_that_ends_leave_nothing() {
        let core = Core::new(Arc::new(Quiet), Arc::new(Quiet));
        core.write(|state, _| {
            state.sealed.opened.insert(name(1), opened(None));
            state.sealed.opened.insert(name(2), opened(None));
            state.sealed.closed.insert(name(3), waiting("key"));
            state.forget_sealed("chat", "1");
            assert!(!state.sealed.is_sealed("chat", "1") && state.sealed.is_sealed("chat", "2"));
            state.end_session(crate::model::SignOutReason::SignedOut);
            assert!(state.sealed.is_empty() && state.sealed.wanted.is_empty());
        });
    }

    /// Nobody reads a deleted sealed message, whatever a server leaves in its row. A readable
    /// removed one stays as it was sent, for those who may see it.
    #[test]
    fn a_deleted_sealed_message_has_no_text() {
        let row = |channel: Option<&str>, sealed: Option<&str>| -> MessageDto {
            serde_json::from_value(serde_json::json!({
                "id": "m", "authorId": "them", "channelId": channel,
                "directMessageGroupId": channel.is_none().then_some("chat"),
                "sentAt": "2026-09-22T18:00:00.000Z", "deletedAt": "2026-09-22T19:00:00.000Z",
                "spans": [{ "type": "PLAINTEXT", "text": "left in the row" }], "sealed": sealed,
                "attachments": [], "reactions": [], "replyCount": 0, "pinned": false,
            }))
            .unwrap()
        };
        let chats = Chats::default();
        let sealed = row(None, Some("AAAA"));
        assert!(matches!(chats.content_of(&sealed), Content::Deleted));
        for readable in [row(None, None), row(Some("channel"), None)] {
            assert!(matches!(chats.content_of(&readable), Content::Plain(_)));
        }
    }

    /// What a notification says of a sealed message is an ordinary sentence in a message.
    #[test]
    fn the_notification_text_as_a_message_is_readable() {
        let dto: MessageDto = serde_json::from_value(serde_json::json!({
            "id": "m", "authorId": "them", "channelId": null, "directMessageGroupId": "chat",
            "sentAt": "2026-09-22T18:00:00.000Z",
            "spans": [{ "type": "PLAINTEXT", "text": words::SEALED_NOTIFICATION_TEXT }],
            "attachments": [], "reactions": [], "replyCount": 0, "pinned": false,
        }))
        .unwrap();
        assert!(matches!(
            Chats::default().content_of(&dto),
            Content::Plain(_)
        ));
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

    #[test]
    fn only_so_many_deleted_ids_of_a_chat_are_remembered() {
        let mut chats = Chats::default();
        for n in 0..=MAX_DELETED {
            chats.forget(&name(n));
        }
        assert!(!chats.is_deleted(&name(0)));
        assert!(chats.is_deleted(&name(1)) && chats.is_deleted(&name(MAX_DELETED)));
        assert!(!chats.is_deleted(&("other".into(), "1".into())));
    }
}

//! A conversation's loaded window of rows: `seq` assignment, the id index, older-page loading, and
//! eviction, which waits while a span is held by `Core::hold_rows`.
//!
//! The updaters mirror `messageCacheUpdaters.ts` on a flat list instead of pages, and are tested by
//! that file's own test cases, exported to `fixtures/cache/message-cache-updaters.json`. Rows run
//! oldest first, because `ListOp::Insert { index: 0 }` is what older rows arrive as.
//!
//! **`seq`.** Spaced out, because a resync has to slot missed messages between rows that keep
//! theirs: a selection is held by `seq`, and must survive a reconnect.

use crate::backend::BackendError;
use crate::cache::{QueryCache, QueryKey, keys};
use crate::e2ee::chat::opened::{Chats, Closed, Content};
use crate::e2ee::words;
use crate::model::{
    AttachmentKind, AttachmentView, ChannelRef, ErrorView, LinkPreviewView, ListOp, MessageRow,
    ReactionView, ReplyToView, SealedRow, SealedState, SendState, TextStyle, UserView, WebhookView,
};
use crate::retry::{self, RetryClass};
use crate::text::{SpanInput, layout_spans};
use semaphore_wire::enums::SpanType;
use semaphore_wire::types::{MessageDto, ReactionDto, SpanDto};
use std::collections::{HashMap, HashSet, VecDeque};

/// A page, as the web client asks for one.
pub const PAGE_SIZE: i64 = 25;
/// Thread replies come in larger pages, oldest first.
pub const THREAD_PAGE_SIZE: i64 = 50;
/// The web client's `MESSAGE_MAX_PAGES`: 40 pages of 25.
pub const MAX_ROWS: usize = 1000;
const SEQ_STEP: i64 = 1 << 20;
/// Left before rows still being sent when a window opens in history: a million rows' worth.
const HISTORY_ROOM: i64 = SEQ_STEP << 20;
/// How many deleted ids a window remembers, so a message that arrives after its delete stays gone.
pub const TOMBSTONES: usize = 128;

/// Where a local row stands. Absent on the web, where it's `sendStatus`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SendStatus {
    #[default]
    Settled,
    Pending,
    Failed(ErrorView),
}

/// A message and what only this client knows about it.
#[derive(Debug, Clone)]
pub struct StoredMessage {
    pub dto: MessageDto,
    /// The local key of a row that began as a send. Kept after it settles. While the row is
    /// unsettled, `dto.id` equals it, which is what `is_placeholder` means.
    pub client_id: Option<String>,
    pub send: SendStatus,
}

impl StoredMessage {
    pub fn from_server(dto: MessageDto) -> Self {
        Self {
            dto,
            client_id: None,
            send: SendStatus::Settled,
        }
    }

    /// Still the optimistic row: the server's id hasn't replaced the local one.
    pub fn is_placeholder(&self) -> bool {
        self.client_id.as_deref() == Some(self.dto.id.as_str())
    }

    fn is_placeholder_for(&self, client_id: &str) -> bool {
        self.client_id.as_deref() == Some(client_id) && self.dto.id == client_id
    }

    /// `sent_at` is the server's. A send settled by its ack alone still has this device's clock.
    fn is_server_dated(&self) -> bool {
        self.client_id.is_none()
    }

    pub(crate) fn is_optimistic(&self) -> bool {
        self.send != SendStatus::Settled
    }
}

#[derive(Debug, Clone)]
pub struct Row {
    pub seq: i64,
    pub revision: u64,
    pub message: StoredMessage,
}

/// Where the conversation is, as the client says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Presence {
    /// On screen.
    Shown,
    /// Still underneath what is on screen: coming back moves nothing.
    Covered,
    /// Gone from there: choosing it again is a new visit.
    #[default]
    Left,
}

/// What a load reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadTarget {
    /// The live edge; a whole thread.
    Newest,
    /// Whatever the new-visit rule gives when it runs.
    Visit,
    /// The rows around a message.
    Around(String),
}

/// The one load that may replace a window's rows.
#[derive(Debug)]
pub struct Load {
    /// Never reused: only the load with this number may replace rows or land.
    pub id: u64,
    /// `Newest` or `Around`.
    pub target: LoadTarget,
    /// Asked by an open rather than a jump: a failed read around the unread reads the newest, and
    /// the newest page lands at the divider when it holds it.
    pub visit: bool,
    /// The old rows must not reach the UI.
    pub hides_rows: bool,
    /// Reads again after a gap, so it takes the divider again from the counts.
    pub reset: bool,
    /// A gap opened while it ran: what it reads may be from before it.
    pub gapped: bool,
    /// It was asked for before the server had joined the rooms: rows that end at the newest may
    /// miss a message.
    pub before_rooms: bool,
    /// The [`Window::touch_mark`] when its rows were asked for.
    pub asked_at: usize,
    /// Where calls joining this load hear how it ended.
    pub done: tokio::sync::watch::Sender<Option<Result<(), crate::platform::CoreError>>>,
}

/// What an event did while a fetch was running: applied again over the response, which may be older.
#[derive(Debug, Clone)]
enum Touch {
    /// A new message: a row if the response didn't include it.
    Upsert(Box<MessageDto>),
    /// A change to a message. One the response doesn't include is outside the rows: leave it out.
    Update(Box<MessageDto>),
    Delete(String),
    /// A send the server took, its row renamed to the message's id: put back if a reset whose
    /// answer predates it dropped the row.
    Sent(Box<StoredMessage>),
}

/// What a resync of the loaded rows found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResyncOutcome {
    Merged,
    /// The server's rows don't connect to the loaded ones.
    NeedsReset,
}

/// The oldest row from before a gap. An answer reaches it by holding it or, as it may have been
/// deleted meanwhile, by holding a message sent before it.
#[derive(Debug, Clone, Default)]
pub(crate) struct ResyncFloor {
    pub id: Option<String>,
    /// When the oldest row with a date from the server was sent.
    pub sent_at: Option<jiff::Timestamp>,
}

impl ResyncFloor {
    pub fn is_reached_by(&self, page: &[MessageDto]) -> bool {
        // Not at an equal time: the page may end between messages sent in the same millisecond.
        page.iter().any(|dto| {
            self.id.as_ref() == Some(&dto.id) || self.sent_at.is_some_and(|at| dto.sent_at < at)
        })
    }
}

/// The catch-up a stale window is owed: who is reading, and when to try again after a failure.
#[derive(Debug, Default)]
pub struct CatchUp {
    /// `Window::gaps` when the running resync began.
    pub reading: Option<u64>,
    /// Failures in a row.
    pub attempts: u32,
    /// The timer leaves the window alone until then.
    pub retry_at_ms: u64,
    /// From a 429 or `Retry-After`. No catch-up starts before it, whoever asks.
    pub server_wait_until_ms: u64,
    /// 403 or 404: no more tries until a new gap or an open.
    pub ended: bool,
    /// The newest settled row's seq when the first unhealed gap opened (`i64::MIN` if none).
    pub anchor: Option<i64>,
}

/// What a failed read of a conversation's rows, other than a refusal, says about asking again.
pub(crate) fn read_failure_class(failure: Option<&BackendError>) -> RetryClass {
    let retry_after_ms = failure.and_then(|error| error.retry_after_ms);
    let worth_it = failure.is_none_or(|error| {
        // A 5xx is worth asking again, whatever its body says.
        error.retryable || matches!(error.status, 429 | 408 | 500..)
    });
    if worth_it || retry_after_ms.is_some() {
        RetryClass::Transient { retry_after_ms }
    } else {
        RetryClass::Permanent
    }
}

#[derive(Debug, Default)]
pub struct Window {
    rows: VecDeque<Row>,
    by_id: HashMap<String, i64>,
    loaded: bool,
    detached: bool,
    older_token: Option<String>,
    at_start: bool,
    high: i64,
    low: i64,
    held: Option<(i64, i64)>,
    /// Older rows came in during a hold, or a reader up in the history has to keep their place, so
    /// the newest are the ones to drop when it ends.
    drops_newest_after_hold: bool,
    /// A reset was due while a span was held. It runs when the hold is released.
    pub reset_deferred: Option<LoadTarget>,
    /// A landing that fell due while `Covered`, sent on return (`commands`, "The landing rule").
    pub owed: Option<crate::model::Landing>,
    /// The last landing sent: owed again if a cover comes before the client places it.
    pub sent: Option<crate::model::Landing>,
    /// Whether the reader was at the newest row when the conversation was last covered.
    pub followed: bool,
    /// Where the reader is as far as core knows: at the newest row, by the client's last report, or
    /// about to be put there or at the divider by a landing it hasn't reported on.
    pub at_end: bool,
    /// Core put the reader past unread messages, or added some while a selection kept the list
    /// where it was: being at the newest row doesn't mean they were seen (`State::mark_if_reading`).
    pub passed_unread: bool,
    pub place: Presence,
    pub load: Option<Load>,
    /// The number of the last `CoreEvent::Landed`; 0 for none.
    pub landing: u64,
    /// Whether the reader is at the newest row, as the client said for `landing`.
    pub at_newest: Option<bool>,
    /// The newest message sent as read.
    pub marked: Option<String>,
    pub mark_failed: bool,
    /// Messages that arrived on screen while the reader was scrolled up: not counted as unread,
    /// and not seen.
    pub unseen: u32,
    /// An open failed for a reason a reconnect can fix.
    pub retry_on_connect: bool,
    /// Rows may have missed events. Refetched when on screen, or when next opened.
    pub stale: bool,
    /// Gaps so far: a resync asked before the latest one may be older than rows held.
    pub gaps: u64,
    pub catch_up: CatchUp,
    /// Ids an ack gave to a row in a detached window. Such a row sits where it was typed, past
    /// rows that aren't loaded, so no newer page may start from it, and the page that holds it
    /// moves it to its place.
    off_path: Vec<String>,
    /// Changes when the rows are replaced, so a response to an older request is dropped. The high
    /// half is the window's own number (`Window::numbered`), which is never used again: a read
    /// made for a window since dropped, by a sign-out or to save room, matches no other.
    pub epoch: u64,
    pub loading_older: bool,
    pub loading_newer: bool,
    /// What the UI has, by `(seq, revision)`. `None` until the conversation is opened.
    shown: Option<Vec<(i64, u64)>>,
    /// Whether the UI was last told of a detached window.
    shown_detached: bool,
    send_reset: bool,
    fetching: u32,
    touched: Vec<Touch>,
    /// How much of `touched` is from before the latest gap: see `arrived_since_gap`.
    gap_mark: usize,
    /// How many touches have left `touched`, so a mark into it stays valid as older ones go.
    dropped: usize,
    pub last_used: u64,
    /// The last revision handed out. Revisions are unique within a window, not per row: a resync
    /// can slot a missed row at the seq of a row it just deleted, and the UI tells rows apart by
    /// `(seq, revision)`, so a fresh row must never repeat a pair the UI holds.
    revisions: u64,
    /// Ids deleted lately, newest last, at most [`TOMBSTONES`]. A delete can overtake its message
    /// (the echo of a send, a reply), and the late message must not bring the row back.
    tombstones: VecDeque<String>,
    /// Instead of [`MAX_ROWS`]. For tests.
    pub(crate) row_cap: Option<usize>,
}

/// What an answer read after a gap has that the rows don't.
#[derive(Debug, Default)]
pub(crate) struct Missed {
    /// The loaded row that the first of them follows: the newest one from before the gap that is
    /// still there. A send of ours, which needn't be where the server has it, only for want of
    /// another.
    pub after: Option<String>,
    /// How many of them others wrote.
    pub count: usize,
}

impl Window {
    /// The web's `old`, when it's `undefined`: nothing loaded, so every updater does nothing.
    pub fn unloaded() -> Self {
        Self::default()
    }

    /// An unloaded window, numbered from `State::next_load`.
    pub(crate) fn numbered(number: u64) -> Self {
        Self {
            epoch: number << 32,
            ..Self::default()
        }
    }

    /// Whether a read that began at `epoch` was for this window.
    pub(crate) fn is_own_read(&self, epoch: u64) -> bool {
        self.epoch >> 32 == epoch >> 32
    }

    /// Whether load `id` was started before this window was made: loads and windows are
    /// numbered from one counter.
    pub(crate) fn predates(&self, load: u64) -> bool {
        load < self.epoch >> 32
    }

    /// A loaded window from rows newest first, as a page holds them. `detached` is the web's
    /// `pageParams[0]` being a cursor.
    pub fn with_rows(newest_first: Vec<StoredMessage>, detached: bool) -> Self {
        let mut window = Self {
            loaded: true,
            detached,
            ..Self::default()
        };
        for message in newest_first.into_iter().rev() {
            window.push_back(message);
        }
        window
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn is_detached_from_live_edge(&self) -> bool {
        self.detached
    }

    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn find(&self, id: &str) -> Option<&StoredMessage> {
        self.index_of(id).map(|index| &self.rows[index].message)
    }

    /// How far back a resync must read to cover every row from before the gap.
    pub(crate) fn resync_floor(&self) -> ResyncFloor {
        let anchor = self.catch_up.anchor;
        // Not a send of ours: it keeps the place where it was typed, which can be above messages
        // that the server puts before it.
        let oldest = self.rows.iter().find(|row| {
            row.message.is_server_dated() && anchor.is_none_or(|anchor| row.seq <= anchor)
        });
        ResyncFloor {
            id: oldest.map(|row| row.message.dto.id.clone()),
            sent_at: oldest.map(|row| row.message.dto.sent_at),
        }
    }

    /// What this answer, newest first from the live edge, has after the rows from before the gap.
    pub(crate) fn missed_in(&self, server: &[MessageDto], me: &str) -> Missed {
        let mut missed = Missed::default();
        let mut mine = None;
        for dto in server {
            match self.index_of(&dto.id).map(|index| &self.rows[index]) {
                Some(row) if row.message.is_server_dated() => {
                    missed.after.get_or_insert_with(|| dto.id.clone());
                    if self.catch_up.anchor.is_none_or(|anchor| row.seq <= anchor) {
                        break;
                    }
                    // It came live since the gap: more may be missing before it.
                }
                Some(_) => mine = mine.or(Some(&dto.id)),
                // One of mine isn't missed.
                None if dto.author_id.as_deref() == Some(me) => {}
                None => {
                    (missed.after, mine) = (None, None);
                    missed.count += 1;
                }
            }
        }
        missed.after = missed.after.or(mine.cloned());
        missed
    }

    /// The newest row the server knows about.
    pub fn newest_settled_id(&self) -> Option<&str> {
        self.rows
            .iter()
            .rev()
            .find(|row| !row.message.is_placeholder() && !row.message.is_optimistic())
            .map(|row| row.message.dto.id.as_str())
    }

    pub fn has_unsettled_rows(&self) -> bool {
        self.rows.iter().any(|row| row.message.is_optimistic())
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        let seq = *self.by_id.get(id)?;
        self.rows.binary_search_by_key(&seq, |row| row.seq).ok()
    }

    fn next_revision(&mut self) -> u64 {
        self.revisions += 1;
        self.revisions
    }

    fn push_back(&mut self, message: StoredMessage) {
        self.high += SEQ_STEP;
        self.by_id.insert(message.dto.id.clone(), self.high);
        let revision = self.next_revision();
        self.rows.push_back(Row {
            seq: self.high,
            revision,
            message,
        });
    }

    fn push_front(&mut self, message: StoredMessage) {
        self.low -= SEQ_STEP;
        self.by_id.insert(message.dto.id.clone(), self.low);
        let revision = self.next_revision();
        self.rows.push_front(Row {
            seq: self.low,
            revision,
            message,
        });
    }

    fn set_at(&mut self, index: usize, message: StoredMessage) {
        let revision = self.next_revision();
        let row = &mut self.rows[index];
        if row.message.dto.id != message.dto.id {
            self.by_id.remove(&row.message.dto.id);
            self.by_id.insert(message.dto.id.clone(), row.seq);
        }
        row.message = message;
        row.revision = revision;
    }

    fn remove_at(&mut self, index: usize) {
        if let Some(row) = self.rows.remove(index) {
            self.by_id.remove(&row.message.dto.id);
        }
    }

    // --- The updaters, from messageCacheUpdaters.ts. Each returns whether anything changed. ---

    /// `prependMessageToInfinite`.
    pub fn prepend(&mut self, message: StoredMessage) -> bool {
        // Never insert into a detached window: the newest row loaded isn't the newest there is.
        if !self.loaded
            || self.detached
            || self.by_id.contains_key(&message.dto.id)
            || self.is_tombstoned(&message.dto.id)
        {
            return false;
        }
        self.push_back(message);
        true
    }

    /// `updateMessageInInfinite`. A row that was sent keeps its `client_id`.
    pub fn update(&mut self, dto: MessageDto, client_id: Option<String>) -> bool {
        let Some(index) = self.index_of(&dto.id) else {
            return false;
        };
        let client_id = client_id.or_else(|| self.rows[index].message.client_id.clone());
        self.set_at(
            index,
            StoredMessage {
                dto,
                client_id,
                send: SendStatus::Settled,
            },
        );
        true
    }

    /// `deleteMessageFromInfinite`. The id is remembered either way, so the message can't come
    /// back if it arrives after its delete.
    pub fn delete(&mut self, id: &str) -> bool {
        if !self.is_tombstoned(id) {
            if self.tombstones.len() == TOMBSTONES {
                self.tombstones.pop_front();
            }
            self.tombstones.push_back(id.to_owned());
        }
        let Some(index) = self.index_of(id) else {
            return false;
        };
        self.remove_at(index);
        true
    }

    /// `prependOrReconcileOptimistic`: an echo merges into a row with its id, replaces the
    /// optimistic row with its nonce, or else is a new row. Never swaps a row out and back, so no
    /// list can show both.
    pub fn reconcile_echo(&mut self, dto: MessageDto) -> bool {
        if !self.loaded || self.detached || self.is_tombstoned(&dto.id) {
            return false;
        }
        if let Some(index) = self.index_of(&dto.id) {
            let existing = &self.rows[index].message;
            let client_nonce = dto
                .client_nonce
                .clone()
                .or(existing.dto.client_nonce.clone());
            let merged = StoredMessage {
                dto: MessageDto {
                    client_nonce,
                    ..dto
                },
                client_id: existing.client_id.clone(),
                send: existing.send.clone(),
            };
            self.set_at(index, merged);
            return true;
        }
        let optimistic = dto.client_nonce.as_ref().and_then(|nonce| {
            self.rows.iter().position(|row| {
                row.message.is_optimistic()
                    && row.message.dto.author_id == dto.author_id
                    && row.message.dto.client_nonce.as_ref() == Some(nonce)
            })
        });
        match optimistic {
            Some(index) => {
                let client_id = self.rows[index].message.client_id.clone();
                self.set_at(
                    index,
                    StoredMessage {
                        dto,
                        client_id,
                        send: SendStatus::Settled,
                    },
                );
            }
            None => self.push_back(StoredMessage::from_server(dto)),
        }
        true
    }

    pub(crate) fn is_tombstoned(&self, id: &str) -> bool {
        self.tombstones.iter().any(|gone| gone == id)
    }

    /// The row still waiting under `client_id`. A row that settled keeps its `client_id`, so this
    /// is what stops a late ack from touching a real message.
    fn placeholder_index(&self, client_id: &str) -> Option<usize> {
        self.index_of(client_id)
            .filter(|index| self.rows[*index].message.is_placeholder_for(client_id))
    }

    /// `replaceOptimisticMessage`.
    pub fn replace_optimistic(&mut self, client_id: &str, real: StoredMessage) -> bool {
        let Some(index) = self.placeholder_index(client_id) else {
            return false;
        };
        self.set_at(index, real);
        true
    }

    /// `removeOptimisticMessage`.
    pub fn remove_optimistic(&mut self, client_id: &str) -> bool {
        let Some(index) = self.placeholder_index(client_id) else {
            return false;
        };
        self.remove_at(index);
        true
    }

    fn set_send(&mut self, client_id: &str, send: SendStatus) -> bool {
        let Some(index) = self.placeholder_index(client_id) else {
            return false;
        };
        let mut message = self.rows[index].message.clone();
        message.send = send;
        self.set_at(index, message);
        true
    }

    /// `markOptimisticFailed`.
    pub fn mark_failed(&mut self, client_id: &str, error: ErrorView) -> bool {
        self.set_send(client_id, SendStatus::Failed(error))
    }

    /// `markOptimisticPending`.
    pub fn mark_pending(&mut self, client_id: &str) -> bool {
        self.set_send(client_id, SendStatus::Pending)
    }

    // --- Field updates from socket events ---

    /// Changes one row, if it's loaded.
    pub fn edit(&mut self, id: &str, change: impl FnOnce(&mut MessageDto)) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        let revision = self.next_revision();
        let row = &mut self.rows[index];
        change(&mut row.message.dto);
        row.revision = revision;
        true
    }

    /// Asks for each row `changed` picks to be sent again.
    fn touch(&mut self, changed: impl Fn(&MessageDto) -> bool) {
        for row in &mut self.rows {
            if changed(&row.message.dto) {
                self.revisions += 1;
                row.revision = self.revisions;
            }
        }
    }

    /// Asks for a row to be sent again, when something it's drawn from changed.
    pub(crate) fn touch_author(&mut self, author_id: &str, chats: &Chats) {
        let loaded: HashMap<String, String> = self
            .rows
            .iter()
            .filter_map(|row| {
                let dto = &row.message.dto;
                let Content::Open(opened) = chats.content_of(dto) else {
                    return None;
                };
                Some((dto.id.clone(), opened.author.clone()))
            })
            .collect();
        self.touch(|dto| {
            let reply_author = dto
                .reply_to
                .as_ref()
                .and_then(|reply| reply.author_id.as_deref());
            dto.author_id.as_deref() == Some(author_id)
                || reply_author == Some(author_id)
                || loaded.get(&dto.id).is_some_and(|id| id == author_id)
                || chats
                    .quoted_by(dto)
                    .and_then(|id| loaded.get(id))
                    .is_some_and(|id| id == author_id)
        });
    }

    /// A channel list changed: rows mentioning a channel (or quoting one) draw their name from it,
    /// so ask for them to be projected again.
    pub(crate) fn touch_channel_mentions(&mut self, chats: &Chats) {
        let mentions = |dto: &MessageDto| match chats.content_of(dto) {
            Content::Plain(spans) => has_channel_mention(spans),
            Content::Open(opened) => has_channel_mention(&opened.spans),
            Content::Closed { .. } | Content::Deleted => false,
        };
        let named: HashSet<String> = self
            .rows
            .iter()
            .filter(|row| mentions(&row.message.dto))
            .map(|row| row.message.dto.id.clone())
            .collect();
        self.touch(|dto| {
            let reply_has_channel = dto
                .reply_to
                .as_ref()
                .is_some_and(|reply| has_channel_mention(&reply.spans));
            named.contains(&dto.id)
                || reply_has_channel
                || chats.quoted_by(dto).is_some_and(|id| named.contains(id))
        });
    }

    /// Rows that quote one of these by what was sealed show what is now known of it.
    pub(crate) fn touch_quoting(&mut self, ids: &HashSet<&str>, chats: &Chats) {
        self.touch(|dto| chats.quoted_by(dto).is_some_and(|id| ids.contains(id)));
    }

    // --- Loading ---

    pub fn begin_fetch(&mut self) -> u64 {
        self.fetching += 1;
        self.epoch
    }

    /// Ends a fetch, and applies again what events did while it ran: its response may predate them.
    pub fn end_fetch(&mut self) {
        self.fetching = self.fetching.saturating_sub(1);
        let touches = if self.fetching == 0 {
            self.gap_mark = 0;
            self.dropped += self.touched.len();
            std::mem::take(&mut self.touched)
        } else {
            self.touched.clone()
        };
        for touch in touches {
            match touch {
                Touch::Upsert(dto) => {
                    if self.by_id.contains_key(&dto.id) {
                        self.update_keeping_send(*dto);
                    } else {
                        self.reconcile_echo(*dto);
                    }
                }
                Touch::Update(dto) => self.update_keeping_send(*dto),
                Touch::Delete(id) => {
                    self.delete(&id);
                }
                Touch::Sent(message) => {
                    if self.loaded
                        && !self.detached
                        && !self.by_id.contains_key(&message.dto.id)
                        && !self.is_tombstoned(&message.dto.id)
                    {
                        self.place_before_waiting(vec![*message]);
                    }
                }
            }
        }
    }

    fn update_keeping_send(&mut self, dto: MessageDto) {
        if let Some(index) = self.index_of(&dto.id) {
            let message = &self.rows[index].message;
            let merged = StoredMessage {
                client_id: message.client_id.clone(),
                send: message.send.clone(),
                dto,
            };
            self.set_at(index, merged);
        }
    }

    /// Records an event's result, if a fetch is running.
    pub fn note_upsert(&mut self, id: &str, dto: Option<MessageDto>) {
        if self.fetching == 0 {
            return;
        }
        let dto = dto.or_else(|| self.find(id).map(|message| message.dto.clone()));
        if let Some(dto) = dto {
            self.touched.push(Touch::Upsert(Box::new(dto)));
        }
    }

    /// Records a change to a message that may be outside the rows, if a fetch is running.
    pub fn note_update(&mut self, id: &str, dto: Option<MessageDto>) {
        if self.fetching == 0 {
            return;
        }
        let dto = dto.or_else(|| self.find(id).map(|message| message.dto.clone()));
        if let Some(dto) = dto {
            self.touched.push(Touch::Update(Box::new(dto)));
        }
    }

    /// Records that a send of ours is now this message, if a fetch is running.
    pub fn note_sent(&mut self, message: &StoredMessage) {
        if self.fetching > 0 {
            self.touched.push(Touch::Sent(Box::new(message.clone())));
        }
    }

    /// The rows may have missed events from here on.
    pub fn mark_stale(&mut self) {
        self.set_behind();
        self.catch_up.attempts = 0;
        self.catch_up.retry_at_ms = 0;
        self.catch_up.ended = false;
        self.gap_mark = self.touched.len();
    }

    /// The rows are behind the server from their newest on, if they weren't already.
    pub(crate) fn set_behind(&mut self) {
        if !self.stale {
            let newest = self
                .rows
                .iter()
                .rev()
                .find(|row| !row.message.is_placeholder() && !row.message.is_optimistic());
            self.catch_up.anchor = Some(newest.map_or(i64::MIN, |row| row.seq));
        }
        self.stale = true;
    }

    /// Books a failed read of a stale window: when it may be tried again. `failure` is the REST
    /// failure, if there was one. Returns the status when the server says there's nothing here for
    /// this user (403, 404), which ends the retries.
    pub(crate) fn catch_up_failed(
        &mut self,
        failure: Option<&BackendError>,
        now: u64,
        key: &QueryKey,
        seed: u64,
    ) -> Option<u16> {
        let status = failure.map(|error| error.status);
        let retry_after_ms = failure.and_then(|error| error.retry_after_ms);
        match status {
            // The session has ended already.
            Some(401) => return None,
            Some(403 | 404) => {
                self.catch_up.ended = true;
                return status;
            }
            _ => {}
        }
        let class = read_failure_class(failure);
        self.catch_up.attempts += 1;
        let attempts = self.catch_up.attempts;
        let delay = retry::delay_ms(attempts, class, retry::jitter(seed, key, attempts));
        self.catch_up.retry_at_ms = now.saturating_add(delay);
        if status == Some(429) || retry_after_ms.is_some() {
            self.catch_up.server_wait_until_ms = self.catch_up.retry_at_ms;
        }
        None
    }

    /// My message with this nonce, when the server's copy of it is among the rows.
    pub(crate) fn delivered(&self, nonce: &str, me: &str) -> Option<&StoredMessage> {
        self.rows
            .iter()
            .rev()
            .map(|row| &row.message)
            .find(|message| {
                !message.is_placeholder()
                    && message.dto.author_id.as_deref() == Some(me)
                    && message.dto.client_nonce.as_deref() == Some(nonce)
            })
    }

    /// The send's message is here: its own row goes, and the message's row takes its `client_id`,
    /// which is how that row finds its upload tiles.
    pub(crate) fn adopt(&mut self, client_id: &str, message_id: &str) {
        self.remove_optimistic(client_id);
        if let Some(index) = self.index_of(message_id) {
            let mut message = self.rows[index].message.clone();
            message.client_id = Some(client_id.to_owned());
            self.set_at(index, message);
        }
    }

    /// Whether the row a send added is still waiting.
    pub(crate) fn holds_placeholder(&self, client_id: &str) -> bool {
        self.placeholder_index(client_id).is_some()
    }

    /// An ack named a row of this detached window.
    pub(crate) fn note_off_path(&mut self, id: &str) {
        self.off_path.push(id.to_owned());
    }

    /// Messages that came in while a fetch ran: a resync's answer may be from before them, so one
    /// it lacks wasn't deleted. What came before the latest gap doesn't count: it may have been
    /// deleted unheard.
    fn arrived_since_gap(&self) -> HashSet<String> {
        self.touched[self.gap_mark..]
            .iter()
            .filter_map(|touch| match touch {
                Touch::Upsert(dto) => Some(dto.id.clone()),
                Touch::Sent(message) => Some(message.dto.id.clone()),
                Touch::Update(_) | Touch::Delete(_) => None,
            })
            .collect()
    }

    /// An answer read since the latest gap has replaced or merged the rows. What was noted before
    /// the gap is older than it: replayed, it could bring back an old text, or a message deleted
    /// unheard. Any other answer from before the gap is dropped (`Window::gaps`), so nothing needs
    /// it.
    pub fn drop_before_gap(&mut self) {
        self.drop_before(self.dropped + self.gap_mark);
    }

    /// Where the next event is noted: what was noted before this came before whatever is asked
    /// for now.
    pub fn touch_mark(&self) -> usize {
        self.dropped + self.touched.len()
    }

    /// An answer asked for at `mark` has replaced the rows: what was noted before it is in that
    /// answer, or older than its page. Replayed, a message older than the page would land below
    /// newer ones.
    pub fn drop_before(&mut self, mark: usize) {
        let count = mark.saturating_sub(self.dropped).min(self.touched.len());
        self.touched.drain(..count);
        self.gap_mark = self.gap_mark.saturating_sub(count);
        self.dropped += count;
    }

    pub fn note_delete(&mut self, id: &str) {
        if self.fetching > 0 {
            self.touched.push(Touch::Delete(id.to_owned()));
        }
    }

    /// Replaces everything with the live edge. Rows still being sent stay, after the page.
    pub fn apply_live_page(&mut self, newest_first: Vec<MessageDto>, token: Option<String>) {
        self.replace_rows(newest_first, token, false);
    }

    /// Replaces everything with the rows around a message. `more_newer` is whether the server has
    /// rows past them, which detaches the window.
    pub fn apply_around_page(
        &mut self,
        newest_first: Vec<MessageDto>,
        older_token: Option<String>,
        more_newer: bool,
    ) {
        self.replace_rows(newest_first, older_token, more_newer);
    }

    fn replace_rows(
        &mut self,
        newest_first: Vec<MessageDto>,
        token: Option<String>,
        detached: bool,
    ) {
        let unsettled: Vec<StoredMessage> = self
            .rows
            .drain(..)
            .filter(|row| row.message.is_optimistic())
            .map(|row| row.message)
            .collect();
        self.by_id.clear();
        self.off_path.clear();
        self.epoch += 1;
        self.loaded = true;
        self.detached = detached;
        self.reset_deferred = None;
        self.stale = false;
        self.catch_up = CatchUp::default();
        self.at_start = token.is_none();
        self.older_token = token;
        for dto in once_each(newest_first).into_iter().rev() {
            self.push_back(StoredMessage::from_server(dto));
        }
        if detached {
            // Every newer page goes before the rows still being sent.
            self.high += HISTORY_ROOM;
        }
        for message in unsettled {
            if !self.by_id.contains_key(&message.dto.id) {
                self.push_back(message);
            }
        }
        self.send_reset = self.shown.is_some();
    }

    /// Adds a page of older rows, newest first as a page holds them. Past the cap the newest rows
    /// go, which is what detaches a window, as on the web (#404).
    pub fn apply_older_page(&mut self, newest_first: Vec<MessageDto>, token: Option<String>) {
        self.at_start = token.is_none();
        self.older_token = token;
        for dto in newest_first {
            if self.by_id.contains_key(&dto.id) {
                self.update_keeping_send(dto);
            } else {
                self.push_front(StoredMessage::from_server(dto));
            }
        }
        self.drops_newest_after_hold |= self.held.is_some();
        self.evict_newest();
    }

    /// Where a page toward the live edge starts: the newest row the server knows about. `None` when
    /// the window is at the live edge already, or has nothing to start from.
    pub fn newer_cursor(&self) -> Option<String> {
        if !self.loaded || !self.detached {
            return None;
        }
        self.rows
            .iter()
            .rev()
            .find(|row| {
                !row.message.is_placeholder() && !self.off_path.contains(&row.message.dto.id)
            })
            .map(|row| row.message.dto.id.clone())
    }

    /// Adds a page of newer rows, newest first as a page holds them. With no more after it, the
    /// window has reached the live edge. Past the cap the oldest rows go. Rows still being sent stay
    /// last, in the gap before them: false when that has run out, and only a reset can fix it.
    pub fn apply_newer_page(&mut self, newest_first: Vec<MessageDto>, more: bool) -> bool {
        let mut run = Vec::new();
        for dto in once_each(newest_first).into_iter().rev() {
            let off_path = self.off_path.iter().position(|id| *id == dto.id);
            match self.index_of(&dto.id) {
                Some(index) => {
                    if let Some(at) = off_path {
                        // The rows up to it are loaded now, so it goes where the server has it.
                        self.off_path.swap_remove(at);
                        let message = self.rows[index].message.clone();
                        self.remove_at(index);
                        run.push(StoredMessage { dto, ..message });
                    } else {
                        self.update_keeping_send(dto);
                    }
                }
                None => run.push(StoredMessage::from_server(dto)),
            }
        }
        if !self.place_before_waiting(run) {
            return false;
        }
        if !more {
            self.detached = false;
            self.off_path.clear();
        }
        self.evict_oldest();
        true
    }

    /// Puts rows after the last one in the server's order: rows still being sent, and those an ack
    /// named past rows that aren't loaded, stay after them. False if there's no room.
    fn place_before_waiting(&mut self, run: Vec<StoredMessage>) -> bool {
        let last = self.rows.iter().rposition(|row| {
            !row.message.is_optimistic() && !self.off_path.contains(&row.message.dto.id)
        });
        let after = last.map(|index| self.rows[index].seq);
        let next = last.map_or(0, |index| index + 1);
        let before = self.rows.get(next).map(|row| row.seq);
        self.slot_between(after, before, run)
    }

    pub fn holds_id(&self, id: &str) -> bool {
        self.by_id.contains_key(id)
    }

    /// The `seq` of a row, if it's held.
    pub fn seq_of(&self, id: &str) -> Option<i64> {
        self.by_id.get(id).copied()
    }

    /// Whether this row is held along with one the server knows about after it.
    pub fn holds_row_after(&self, id: &str) -> bool {
        self.seq_of(id).is_some_and(|seq| {
            self.rows
                .iter()
                .rev()
                .take_while(|row| row.seq > seq)
                .any(|row| !row.message.is_placeholder())
        })
    }

    /// Rows that have missed events and can't be refetched: they stop short of the newest.
    pub fn is_stale_and_detached(&self) -> bool {
        self.stale && self.detached
    }

    /// Forgets the rows of a load that failed to replace them. Rows still being sent stay.
    pub fn unload(&mut self) {
        self.rows.retain(|row| row.message.is_optimistic());
        self.by_id = self
            .rows
            .iter()
            .map(|row| (row.message.dto.id.clone(), row.seq))
            .collect();
        self.off_path.clear();
        self.epoch += 1;
        self.loaded = false;
        self.owed = None;
        self.detached = false;
        self.stale = false;
        self.catch_up = CatchUp::default();
        self.at_start = false;
        self.older_token = None;
    }

    /// Thread replies come oldest first, and the token walks forward, so a thread is read to its
    /// end and has nothing older to load. Pass every reply loaded so far, oldest first.
    pub fn apply_thread(&mut self, oldest_first: Vec<MessageDto>) {
        self.apply_live_page(oldest_first.into_iter().rev().collect(), None);
    }

    /// The oldest row loaded is the conversation's first: nothing older is left to load.
    pub fn at_history_start(&self) -> bool {
        self.loaded && self.at_start
    }

    /// Takes the rows an older page should follow: `(token, or None at the start)`.
    pub fn older_cursor(&self) -> Option<Option<String>> {
        if self.at_start || !self.loaded {
            return None;
        }
        Some(self.older_token.clone())
    }

    /// Merges what the server says after a gap, keeping each surviving row's `seq`. `server` runs
    /// newest first from the live edge, read since the latest gap. When `reaches_oldest` it goes
    /// back to the start of the history, so a row it doesn't have was deleted during the gap, unless
    /// it arrived while the answer was on its way: that one stays, with its `seq`, after the rows
    /// the gap missed.
    ///
    /// Past the row cap the oldest rows go. For a reader who `stays` up among them it is the newest,
    /// which detaches the window: they would lose their place, and what they haven't read below it.
    pub fn apply_resync(
        &mut self,
        server: Vec<MessageDto>,
        reaches_oldest: bool,
        stays: bool,
    ) -> ResyncOutcome {
        let server = once_each(server);
        let known: HashSet<&str> = server.iter().map(|dto| dto.id.as_str()).collect();
        let arrived = self.arrived_since_gap();
        // A row that arrived live says nothing about what lies between it and the older rows:
        // one that came while this read was out, or since the gap, before a read that failed.
        // An answer back to the start has no hole for it to hide.
        let anchor = self.catch_up.anchor;
        let live = |row: &Row| {
            arrived.contains(&row.message.dto.id) || anchor.is_some_and(|anchor| row.seq > anchor)
        };
        let connects = self.rows.iter().any(|row| {
            known.contains(row.message.dto.id.as_str()) && (reaches_oldest || !live(row))
        });
        let has_settled = self
            .rows
            .iter()
            .any(|row| !row.message.is_placeholder() && !live(row));
        if has_settled && !connects {
            return ResyncOutcome::NeedsReset;
        }

        // Rows the server no longer has, within the span its answer covers. A send of ours says
        // nothing of that span: it can sit above messages older than it.
        let oldest_covered = if reaches_oldest {
            i64::MIN
        } else {
            server
                .iter()
                .rev()
                .filter_map(|dto| self.index_of(&dto.id))
                .map(|index| &self.rows[index])
                .find(|row| row.message.is_server_dated())
                .map_or(i64::MAX, |row| row.seq)
        };
        // A deleted row older than all of those is told by its date.
        let back_to = server.last().map(|dto| dto.sent_at);
        let gone: Vec<String> = self
            .rows
            .iter()
            .filter(|row| {
                let sent_within = row.message.is_server_dated()
                    && back_to.is_some_and(|back_to| row.message.dto.sent_at > back_to);
                (row.seq >= oldest_covered || sent_within)
                    && !row.message.is_placeholder()
                    && !known.contains(row.message.dto.id.as_str())
                    && !arrived.contains(&row.message.dto.id)
            })
            .map(|row| row.message.dto.id.clone())
            .collect();
        for id in gone {
            self.delete(&id);
        }

        // Walk oldest to newest, updating known rows and gathering runs of missed ones.
        let mut run: Vec<StoredMessage> = Vec::new();
        let mut before: Option<i64> = None;
        let mut oldest_first = server;
        oldest_first.reverse();
        for dto in oldest_first {
            if let Some(seq) = self.by_id.get(&dto.id).copied() {
                // Our own row stays where it was while pending, which can be before messages the
                // server has ahead of it. Missed rows go by the rows that are in order.
                if Some(seq) > before {
                    if !self.slot_between(before, Some(seq), std::mem::take(&mut run)) {
                        return ResyncOutcome::NeedsReset;
                    }
                    before = Some(seq);
                }
                if self.differs(&dto) {
                    self.update_keeping_send(dto);
                }
            } else {
                run.push(StoredMessage::from_server(dto));
            }
        }
        // What's left is newer than every known row, but goes before rows still being sent and
        // rows that arrived after the answer was read.
        let first_later = self
            .rows
            .iter()
            .find(|row| {
                Some(row.seq) > before
                    && (row.message.is_placeholder() || arrived.contains(&row.message.dto.id))
            })
            .map(|row| row.seq);
        if !self.slot_between(before, first_later, run) {
            return ResyncOutcome::NeedsReset;
        }
        self.stale = false;
        self.catch_up = CatchUp::default();
        self.drop_before_gap();
        if stays {
            self.drops_newest_after_hold |= self.held.is_some();
            self.evict_newest();
        } else {
            self.evict_oldest();
        }
        ResyncOutcome::Merged
    }

    fn differs(&self, dto: &MessageDto) -> bool {
        self.find(&dto.id).is_none_or(|message| {
            serde_json::to_value(&message.dto).ok() != serde_json::to_value(dto).ok()
        })
    }

    /// Places rows between two seqs, either of which may be open. False if there's no room.
    fn slot_between(
        &mut self,
        after: Option<i64>,
        before: Option<i64>,
        run: Vec<StoredMessage>,
    ) -> bool {
        if run.is_empty() {
            return true;
        }
        let count = run.len() as i64;
        let (start, step) = match (after, before) {
            (_, None) => {
                // Past the end: ordinary new rows.
                for message in run {
                    self.push_back(message);
                }
                return true;
            }
            (None, Some(before)) => {
                self.low = self.low.min(before) - SEQ_STEP * (count + 1);
                (self.low, SEQ_STEP)
            }
            (Some(after), Some(before)) => {
                // Rows the walk passed over (still being sent, or newer than the answer) stay
                // after the run.
                let next = self.rows.partition_point(|row| row.seq <= after);
                let before = self
                    .rows
                    .get(next)
                    .map_or(before, |row| row.seq.min(before));
                let step = ((before - after) / (count + 1)).min(SEQ_STEP);
                if step < 1 {
                    return false;
                }
                (after, step)
            }
        };
        let first = start + step;
        let at = self.rows.partition_point(|row| row.seq < first);
        for (offset, message) in run.into_iter().enumerate() {
            let seq = start + step * (offset as i64 + 1);
            self.by_id.insert(message.dto.id.clone(), seq);
            let revision = self.next_revision();
            self.rows.insert(
                at + offset,
                Row {
                    seq,
                    revision,
                    message,
                },
            );
        }
        true
    }

    // --- Eviction ---

    /// While a selection is held, core keeps every row: the span stays and so does everything
    /// around it. Eviction catches up when the hold is released.
    pub fn hold(&mut self, span: Option<(i64, i64)>) {
        self.held = span;
        if span.is_none() {
            if std::mem::take(&mut self.drops_newest_after_hold) {
                self.evict_newest();
            } else {
                self.evict_oldest();
            }
        }
    }

    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    pub(crate) fn max_rows(&self) -> usize {
        self.row_cap.unwrap_or(MAX_ROWS)
    }

    fn over_cap(&self) -> Option<usize> {
        if self.held.is_some() || self.rows.len() <= self.max_rows() {
            return None;
        }
        Some(self.rows.len() - self.max_rows())
    }

    /// After older rows arrive, drop the newest. The window no longer holds the live edge.
    fn evict_newest(&mut self) {
        let Some(excess) = self.over_cap() else {
            return;
        };
        for _ in 0..excess {
            if let Some(row) = self.rows.pop_back() {
                self.by_id.remove(&row.message.dto.id);
            }
        }
        self.detached = true;
    }

    /// After a live row arrives, drop the oldest. The oldest remaining row becomes the cursor:
    /// the server's token is a message id.
    pub fn evict_oldest(&mut self) {
        let Some(excess) = self.over_cap() else {
            return;
        };
        for _ in 0..excess {
            if let Some(row) = self.rows.pop_front() {
                self.by_id.remove(&row.message.dto.id);
            }
        }
        self.at_start = false;
        self.older_token = self.rows.front().map(|row| row.message.dto.id.clone());
    }

    // --- What the UI sees ---

    /// The UI starts following this window, from a full list of its rows.
    pub fn show(&mut self) {
        self.send_reset = true;
        if self.shown.is_none() {
            self.shown = Some(Vec::new());
        }
    }

    /// Nothing new lands here until a reset: what happens when a gap can't be bridged during a hold.
    pub fn mark_detached(&mut self) {
        self.detached = true;
    }

    pub fn hide(&mut self) {
        self.shown = None;
        self.send_reset = false;
    }

    pub fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// Whether the window has moved away from the live edge, or back to it, since the UI last heard
    /// of it. It rereads that on any change to the list, so one is owed even with no row changed.
    pub fn take_edge_change(&mut self) -> bool {
        if self.shown.is_none()
            || !self.loaded
            || self.load.as_ref().is_some_and(|load| load.hides_rows)
        {
            return false;
        }
        std::mem::replace(&mut self.shown_detached, self.detached) != self.detached
    }

    /// The smallest ops that take the UI from what it has to what's here. However many changes a
    /// batch made, a burst to one row is one `Replace`, and rows added and removed again are nothing.
    pub fn take_ops(
        &mut self,
        mut project: impl FnMut(&Row, &Window) -> MessageRow,
    ) -> Vec<ListOp> {
        if self.shown.is_none()
            || !self.loaded
            || self.load.as_ref().is_some_and(|load| load.hides_rows)
        {
            return Vec::new();
        }
        let current: Vec<(i64, u64)> = self
            .rows
            .iter()
            .map(|row| (row.seq, row.revision))
            .collect();
        let reset = std::mem::take(&mut self.send_reset);
        // Most writes change nothing of most windows.
        if !reset && self.shown.as_ref() == Some(&current) {
            return Vec::new();
        }
        let shown = self.shown.take().unwrap_or_default();
        let this = &*self;
        let mut project = |row: &Row| project(row, this);
        if reset {
            let rows = this.rows.iter().map(&mut project).collect();
            self.shown = Some(current);
            return vec![ListOp::Reset { rows }];
        }
        let mut ops = Vec::new();
        let (mut old, mut new) = (0, 0);
        while old < shown.len() || new < current.len() {
            if new >= current.len() || (old < shown.len() && shown[old].0 < current[new].0) {
                let start = old;
                while old < shown.len() && (new >= current.len() || shown[old].0 < current[new].0) {
                    old += 1;
                }
                ops.push(ListOp::Remove {
                    index: new as u32,
                    count: (old - start) as u32,
                });
            } else if old >= shown.len() || current[new].0 < shown[old].0 {
                let start = new;
                while new < current.len() && (old >= shown.len() || current[new].0 < shown[old].0) {
                    new += 1;
                }
                ops.push(ListOp::Insert {
                    index: start as u32,
                    rows: this.rows.range(start..new).map(&mut project).collect(),
                });
            } else if shown[old].1 == current[new].1 {
                old += 1;
                new += 1;
            } else {
                let start = new;
                while old < shown.len()
                    && new < current.len()
                    && shown[old].0 == current[new].0
                    && shown[old].1 != current[new].1
                {
                    old += 1;
                    new += 1;
                }
                ops.push(ListOp::Replace {
                    index: start as u32,
                    rows: this.rows.range(start..new).map(&mut project).collect(),
                });
            }
        }
        self.shown = Some(current);
        ops
    }
}

/// A page with each message once, where it first appears. A server that repeats a row in a page
/// would otherwise leave a second row the id index doesn't know, which no delete could remove.
fn once_each(rows: Vec<MessageDto>) -> Vec<MessageDto> {
    let mut seen = HashSet::new();
    rows.into_iter()
        .filter(|dto| seen.insert(dto.id.clone()))
        .collect()
}

fn has_channel_mention(spans: &[SpanDto]) -> bool {
    spans
        .iter()
        .any(|span| span.type_ == SpanType::ChannelMention)
}

/// The channel a reader can see by its id, from the community channel lists in the cache.
pub fn channel_ref(cache: &QueryCache, channel_id: &str) -> Option<ChannelRef> {
    cache
        .keys_with_op(keys::CHANNELS)
        .into_iter()
        .find_map(|key| {
            cache
                .channels(&key)?
                .iter()
                .find(|channel| channel.id == channel_id)
                .map(|channel| ChannelRef {
                    community_id: channel.community_id.clone(),
                    name: channel.name.clone(),
                })
        })
}

pub fn span_input(span: &SpanDto) -> SpanInput {
    SpanInput {
        kind: span.type_.as_str().into_owned(),
        text: span.text.clone(),
        user_id: span.user_id.clone(),
        special_kind: span.special_kind.clone(),
        community_id: span.community_id.clone(),
        alias_id: span.alias_id.clone(),
        channel_id: span.channel_id.clone(),
        emoji_id: span.emoji_id.clone(),
        style: TextStyle {
            bold: span.bold.unwrap_or(false),
            italic: span.italic.unwrap_or(false),
            strikethrough: span.strikethrough.unwrap_or(false),
            code: span.code.unwrap_or(false),
        },
    }
}

fn attachment_kind(mime_type: &str) -> AttachmentKind {
    match mime_type.split('/').next().unwrap_or_default() {
        "image" => AttachmentKind::Image,
        "video" => AttachmentKind::Video,
        "audio" => AttachmentKind::Audio,
        "application" | "text" => AttachmentKind::Document,
        _ => AttachmentKind::Other,
    }
}

/// A dimension the server measured, as the view's pixels: an unknown or impossible one is none.
fn pixels(value: i64) -> Option<u32> {
    u32::try_from(value).ok().filter(|pixels| *pixels > 0)
}

/// The prefix the web gives a community emoji's reaction: `custom:{emojiId}`.
pub const CUSTOM_REACTION_PREFIX: &str = "custom:";

/// The community emoji a reaction names, if it names one.
pub fn custom_emoji_id(emoji: &str) -> Option<String> {
    emoji
        .strip_prefix(CUSTOM_REACTION_PREFIX)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

fn reaction_view(reaction: &ReactionDto, me_id: &str) -> ReactionView {
    ReactionView {
        emoji: reaction.emoji.clone(),
        count: reaction.user_ids.len() as u32,
        me: reaction.user_ids.iter().any(|id| id == me_id),
        user_ids: reaction.user_ids.clone(),
        custom_emoji_id: custom_emoji_id(&reaction.emoji),
    }
}

fn words_only(text: &str) -> SpanInput {
    SpanInput {
        kind: SpanType::Plaintext.as_str().into_owned(),
        text: Some(text.to_owned()),
        ..SpanInput::default()
    }
}

/// What a quote shows as text: a channel mention by the channel's name.
fn quote_text(spans: &[SpanDto], channels: &dyn Fn(&str) -> Option<ChannelRef>) -> String {
    spans
        .iter()
        .map(|span| {
            if span.type_ == SpanType::ChannelMention {
                crate::text::resolve_channel_mention(span.channel_id.as_deref(), channels).0
            } else {
                span.text.clone().unwrap_or_default()
            }
        })
        .collect()
}

/// The quote of an encrypted message, or by one. Only the loaded message says anything: nothing
/// of what the server puts in a quote is used.
fn sealed_quote(
    id: &str,
    chat: Option<&str>,
    chats: &Chats,
    window: Option<&Window>,
    view_of: &mut dyn FnMut(&Option<String>) -> UserView,
    channels: &dyn Fn(&str) -> Option<ChannelRef>,
) -> ReplyToView {
    let unopened = || (words::ENCRYPTED_MESSAGE.to_owned(), true);
    let parent = window
        .and_then(|window| window.find(id))
        .map(|message| &message.dto)
        .filter(|parent| parent.direct_message_group_id.as_deref() == chat);
    let mut view = ReplyToView {
        message_id: id.to_owned(),
        ..ReplyToView::default()
    };
    let Some(parent) = parent else {
        (view.text, view.closed) = unopened();
        return view;
    };
    let mut author = &parent.author_id;
    let opened_author;
    view.deleted = parent.deleted_at.is_some();
    match chats.content_of(parent) {
        Content::Open(opened) => {
            opened_author = Some(opened.author.clone());
            author = &opened_author;
            view.text = quote_text(&opened.spans, channels);
            if view.text.is_empty() && !opened.files.is_empty() {
                view.text = words::ATTACHMENT.to_owned();
            }
        }
        Content::Plain(spans) if !view.deleted => view.text = quote_text(spans, channels),
        Content::Closed { .. } => (view.text, view.closed) = unopened(),
        Content::Plain(_) | Content::Deleted => {}
    }
    view.author = view_of(author);
    view.author_name = crate::model::quote_author_name(None, &view.author);
    view
}

/// A row as a UI renders it. A removed message shows what the server sent of it: the server blanks
/// it for readers who may not see removed messages (contract rule 5), and sends it whole to
/// moderators, who keep seeing what they removed.
///
/// Text is read through [`Chats::content_of`]; `window` is where a quoted message is looked for.
pub(crate) fn project(
    row: &Row,
    me_id: &str,
    author: &mut dyn FnMut(&str) -> Option<UserView>,
    uploads: &std::collections::HashMap<String, Vec<crate::model::UploadView>>,
    channels: &dyn Fn(&str) -> Option<ChannelRef>,
    chats: &Chats,
    window: Option<&Window>,
) -> MessageRow {
    let message = &row.message;
    let dto = &message.dto;
    let removed = dto.deleted_at.is_some();
    let content = chats.content_of(dto);
    // Whether what the server says beside the text may be shown.
    let plain = matches!(content, Content::Plain(_));
    let mut author_id = &dto.author_id;
    let opened_author;
    let (spans, sealed): (Vec<SpanInput>, Option<SealedRow>) = match &content {
        Content::Plain(spans) => (spans.iter().map(span_input).collect(), None),
        Content::Open(opened) => {
            opened_author = Some(opened.author.clone());
            author_id = &opened_author;
            let only_files = opened.spans.is_empty() && !opened.files.is_empty();
            let text = only_files.then(|| words::ATTACHMENT.to_owned());
            let spans = match &text {
                Some(text) => vec![words_only(text)],
                None => opened.spans.iter().map(span_input).collect(),
            };
            let row = SealedRow {
                state: SealedState::Open,
                text,
                can_try_again: false,
                newer_waits: opened.newer_waits,
                removed_device: chats.is_removed(&opened.author, &opened.device),
                files: opened.files.len() as u32,
            };
            (spans, Some(row))
        }
        Content::Closed { state, retry } => {
            let (state, text) = match state {
                Closed::Waiting => (SealedState::Waiting, words::ENCRYPTED_MESSAGE),
                Closed::TooNew => (SealedState::TooNew, words::UPDATE_TO_READ),
                Closed::Damaged => (SealedState::Damaged, words::CANT_OPEN_MESSAGE),
            };
            let row = SealedRow {
                state,
                text: Some(text.to_owned()),
                can_try_again: *retry,
                ..SealedRow::default()
            };
            (vec![words_only(text)], Some(row))
        }
        Content::Deleted => (Vec::new(), None),
    };
    let (display, segs) = layout_spans(&spans, channels);
    let mut view_of = |id: &Option<String>| {
        id.as_deref()
            .map(|id| {
                author(id).unwrap_or_else(|| UserView {
                    id: id.to_owned(),
                    ..UserView::default()
                })
            })
            .unwrap_or_default()
    };
    let chat = dto.direct_message_group_id.as_deref();
    // A sealed message names what it answers itself; a readable one may quote a sealed one.
    let quotes_sealed = chats.quoted_by(dto);
    let sealed_reply =
        quotes_sealed.map(|id| sealed_quote(id, chat, chats, window, &mut view_of, channels));
    let readable_reply = dto
        .reply_to
        .as_ref()
        .filter(|_| plain && sealed_reply.is_none());
    let reply_to = sealed_reply.or_else(|| {
        readable_reply.map(|reply| {
            let deleted = reply.deleted_at.is_some();
            let author = view_of(&reply.author_id);
            ReplyToView {
                message_id: reply.id.clone(),
                author_mark: crate::model::quote_author_mark(
                    reply.webhook.as_ref().map(|webhook| webhook.name.as_str()),
                ),
                author_name: crate::model::quote_author_name(
                    reply.webhook.as_ref().map(|webhook| webhook.name.as_str()),
                    &author,
                ),
                author,
                text: if deleted {
                    String::new()
                } else {
                    quote_text(&reply.spans, channels)
                },
                deleted,
                closed: false,
            }
        })
    });
    let author = view_of(author_id);
    let removed_by = dto.deleted_by.is_some().then(|| view_of(&dto.deleted_by));
    let pinned_by = dto.pinned_by.is_some().then(|| view_of(&dto.pinned_by));
    let link_previews = dto
        .link_previews
        .iter()
        .filter(|_| plain)
        .flatten()
        // A card's click hands its link to the OS: only http(s) links are kept.
        .filter(|preview| crate::links::is_web_url(&preview.url))
        .map(|preview| LinkPreviewView {
            url: preview.url.clone(),
            title: preview.title.clone(),
            description: preview.description.clone(),
            image_host: preview
                .image_url
                .as_deref()
                .and_then(crate::text::gif::url_host),
            image_url: preview.image_url.clone(),
            site_name: preview.site_name.clone(),
            favicon_url: preview.favicon_url.clone(),
            author_name: preview.author_name.clone(),
        })
        .collect();
    let webhook = dto.webhook.as_ref().filter(|_| plain);
    let webhook = webhook.map(|webhook| WebhookView {
        id: webhook.id.clone(),
        name: webhook.name.clone(),
        avatar_url: webhook.avatar_url.clone(),
    });
    let gif = if removed || matches!(content, Content::Closed { .. }) {
        None
    } else {
        crate::text::gif::lone_gif_url(&display)
    };
    MessageRow {
        author_name: crate::model::author_name(webhook.as_ref(), &author),
        // Which mention groups the reader is in isn't read by core yet.
        mentions_me: crate::model::mentions_user(&segs, me_id, &[]),
        seq: row.seq,
        id: (!message.is_placeholder()).then(|| dto.id.clone()),
        client_nonce: dto.client_nonce.clone(),
        author,
        sent_at_ms: dto.sent_at.as_millisecond(),
        edited: dto.edited_at.is_some(),
        mine: !me_id.is_empty() && author_id.as_deref() == Some(me_id),
        edit_pending: false,
        removed,
        removed_by: removed_by.filter(|_| removed),
        removed_reason: dto.deleted_by_reason.clone().filter(|_| removed),
        display,
        segs,
        attachments: dto
            .attachments
            .iter()
            .filter(|_| plain)
            .map(|file| AttachmentView {
                file_id: file.id.clone(),
                filename: file.filename.clone(),
                mime_type: file.mime_type.clone(),
                size_bytes: file.size.max(0) as u64,
                kind: attachment_kind(&file.mime_type),
                has_thumbnail: file.has_thumbnail,
                // The server measures images and videos at upload (U12); older files have none.
                width: file.width.and_then(pixels),
                height: file.height.and_then(pixels),
            })
            .collect(),
        reactions: dto
            .reactions
            .iter()
            .map(|reaction| reaction_view(reaction, me_id))
            .collect(),
        reply_count: dto.reply_count.max(0) as u32,
        last_reply_at_ms: dto.last_reply_at.map(|at| at.as_millisecond()),
        reply_to,
        link_previews,
        gif,
        pinned: dto.pinned,
        pinned_by: pinned_by.filter(|_| dto.pinned),
        pinned_at_ms: dto.pinned_at.map(|at| at.as_millisecond()),
        webhook,
        send_state: match &message.send {
            SendStatus::Settled => SendState::Sent,
            SendStatus::Pending => SendState::Pending,
            SendStatus::Failed(error) => SendState::Failed {
                error: error.clone(),
            },
        },
        pending_attachments: dto
            .pending_attachments
            .filter(|_| plain)
            .map_or(0, |count| count.max(0) as u32),
        uploads: message
            .client_id
            .as_ref()
            .and_then(|client_id| uploads.get(client_id))
            .or_else(|| uploads.get(&dto.id))
            .cloned()
            .unwrap_or_default(),
        revision: row.revision,
        sealed,
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

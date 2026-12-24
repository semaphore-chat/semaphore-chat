//! Conversations: opening, paging, sending, reactions, read state and typing.

use super::queries::route_missing;
use super::reading::OPEN_COUNTS_WAIT_MS;
use super::{Step, Want};
use crate::cache::keys;
use crate::client::{Core, State};
use crate::lifecycle::ConnectionState;
use crate::model::{Conversation, MessageDraft, SendState};
use crate::platform::{CoreError, ReadMark};
use crate::resync::unavailable;
use crate::send::is_optimistic_id;
use crate::store::{LoadTarget, Presence, SendStatus};
use semaphore_wire::enums::MessagePageDirection;
use semaphore_wire::events::{MARK_AS_READ, TYPING_START, TYPING_STOP};
use semaphore_wire::types as wire;
use serde_json::json;
use std::collections::HashMap;

/// Why a conversation's first page didn't load: the list shows a different face for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenFailure {
    NotFound,
    NoAccess,
    Other,
}

/// Reads the failure a first page load got as the three faces the list draws. Backend errors
/// carry the server's code and status at the front of their message (`NOT_FOUND (404): ...`),
/// where a refusal carries the code itself.
pub fn open_failure(error: &CoreError) -> OpenFailure {
    match error {
        CoreError::Failed { message } => {
            let (code, status) = match message.split_once(' ') {
                Some((code, rest)) => {
                    let status = rest
                        .strip_prefix('(')
                        .and_then(|rest| rest.split_once(')'))
                        .and_then(|(status, _)| status.parse::<u16>().ok());
                    (code, status)
                }
                None => (message.as_str(), None),
            };
            match code {
                "NOT_FOUND" => OpenFailure::NotFound,
                "FORBIDDEN" => OpenFailure::NoAccess,
                _ => match status {
                    Some(404) => OpenFailure::NotFound,
                    Some(403) => OpenFailure::NoAccess,
                    _ => OpenFailure::Other,
                },
            }
        }
        CoreError::Refused { code, .. } => match code.as_str() {
            "NOT_FOUND" => OpenFailure::NotFound,
            "FORBIDDEN" => OpenFailure::NoAccess,
            _ => OpenFailure::Other,
        },
        _ => OpenFailure::Other,
    }
}

/// At most four channels a second: the server allows 100 requests in 10 s, and 50 socket events
/// in 10 s, which sending messages shares.
const MARK_PACE: std::time::Duration = std::time::Duration::from_millis(250);

/// Ends a community's "mark all as read", also when the command is dropped.
struct MarkingCommunity {
    core: Core,
    community_id: String,
    epoch: u64,
}

impl Drop for MarkingCommunity {
    fn drop(&mut self) {
        self.core.write(|state, _| {
            if state.session_epoch == self.epoch {
                state.reading.marking_communities.remove(&self.community_id);
            }
        });
    }
}

/// What "Mark all as read" says when its one request fails without the server saying why.
const COMMUNITY_READ_FAILED: &str = "Couldn't mark this community as read. Try again.";
/// What it says on a server without that request, when some of the channels fail.
const CHANNELS_READ_FAILED: &str = "Some channels couldn't be marked as read. Try again.";

impl State {
    /// Each channel's unread and mention counts, by id.
    fn channel_counts(&self) -> HashMap<String, (i64, i64)> {
        self.cache
            .unread_counts(&keys::op(keys::UNREAD))
            .into_iter()
            .flatten()
            .filter_map(|count| {
                let id = count.channel_id.clone()?;
                Some((id, (count.unread_count, count.mention_count)))
            })
            .collect()
    }

    /// The community request's answer, laid over the counts. A channel already at the answered
    /// position had its `readReceiptUpdated` first: what it counts now arrived since. Otherwise
    /// only what was counted when the request left (`before`) is taken off.
    fn community_read(
        &mut self,
        before: &HashMap<String, (i64, i64)>,
        positions: &[wire::ChannelReadPositionDto],
    ) {
        let key = keys::op(keys::UNREAD);
        self.note_direct_update(&key);
        for position in positions {
            let Some(count) = self.cache.unread_counts_mut(&key).and_then(|counts| {
                counts
                    .iter_mut()
                    .find(|count| count.channel_id.as_ref() == Some(&position.channel_id))
            }) else {
                continue;
            };
            if count.last_read_message_id.as_ref() == Some(&position.last_read_message_id) {
                continue;
            }
            let (unread, mentions) = before
                .get(&position.channel_id)
                .copied()
                .unwrap_or_default();
            count.unread_count = (count.unread_count - unread).max(0);
            count.mention_count = (count.mention_count - mentions).max(0);
            count.last_read_at = Some(position.last_read_at);
            count.last_read_message_id = Some(position.last_read_message_id.clone());
            self.unread_views_changed(&position.channel_id);
            let conversation = Conversation::Channel {
                id: position.channel_id.clone(),
            };
            let mark = ReadMark {
                message_id: position.last_read_message_id.clone(),
                at_ms: position.last_read_at.as_millisecond(),
            };
            self.w2_on_context_read(&conversation, &mark);
        }
    }
}

impl Core {
    /// Makes this the conversation on screen, and sends its rows as `ListOp::Reset`. A thread opens
    /// beside the channel it's in. Returns once a first page has loaded, or failed to. Rows core
    /// holds are shown as they are: a reader choosing a channel or DM wants
    /// [`Core::open_conversation_unread`].
    pub async fn open_conversation(&self, conversation: Conversation) -> Result<(), CoreError> {
        let step = self.write(|state, _| state.begin_open(&conversation, Want::Plain));
        self.finish_open(&conversation, step).await
    }

    /// Does what [`State::begin_open`] left to do, and returns how it ended.
    async fn finish_open(&self, conversation: &Conversation, step: Step) -> Result<(), CoreError> {
        match step {
            Step::Done => Ok(()),
            Step::Refused(error) => Err(error),
            // Another call is loading the rows: its outcome is this call's.
            Step::Wait(mut outcome) => match outcome.wait_for(|outcome| outcome.is_some()).await {
                Ok(outcome) => outcome.clone().expect("waited for a value"),
                // The window went away (trimmed, or the session ended) before the load settled.
                Err(_) => Err(CoreError::Failed {
                    message: "the conversation closed while it loaded".into(),
                }),
            },
            Step::Load(id) => self.run_load(conversation, id).await,
        }
    }

    /// Nothing is on screen in the main column any more (a phone showing a list instead of the
    /// chat): the conversation's window is hidden, and its new messages count as unread and notify
    /// again. The same path as [`Core::close_conversation`], for whatever is main.
    pub fn close_main_conversation(&self) {
        self.write(|state, _| {
            if let Some(main) = state.main_conversation.clone() {
                state.leave(&main, Presence::Left);
            }
        });
    }

    /// Loads older rows, sent as `ListOp::Insert { index: 0, .. }`. A no-op at the start.
    pub async fn load_older(&self, conversation: Conversation) -> Result<(), CoreError> {
        // Asked again while a gap opens under it.
        loop {
            let begun = self.write(|state, _| {
                let window = state.windows.get_mut(&conversation)?;
                if window.loading_older {
                    return None;
                }
                let cursor = window.older_cursor()?;
                window.loading_older = true;
                Some((window.begin_fetch(), window.gaps, cursor))
            });
            let Some((epoch, gaps, cursor)) = begun else {
                return Ok(());
            };
            let page = self.fetch_page(&conversation, cursor.clone()).await;
            let again = self.write(|state, _| {
                let Some(window) = state
                    .windows
                    .get_mut(&conversation)
                    .filter(|window| window.is_own_read(epoch))
                else {
                    return false;
                };
                let mut again = false;
                if let Ok((rows, token)) = &page
                    && window.epoch == epoch
                {
                    // Read before a gap, it could bring back what was changed unheard. Read before
                    // the oldest rows made way for new ones, it would leave a hole.
                    again = window.gaps != gaps || window.older_cursor() != Some(cursor);
                    if !again {
                        window.apply_older_page(rows.clone(), token.clone());
                    }
                }
                window.loading_older = false;
                window.end_fetch();
                again
            });
            if !again {
                return page.map(|_| ());
            }
        }
    }

    /// Loads newer rows into a window that has moved away from the live edge, sent as a `ListOp::Insert`
    /// at the end. A no-op at the live edge. [`Core::at_live_edge`] turns true with the last page.
    pub async fn load_newer(&self, conversation: Conversation) -> Result<(), CoreError> {
        loop {
            let begun = self.write(|state, _| {
                // Coming back down from the history: this page may drop the divider's row.
                if let Some(window) = state.windows.get(&conversation)
                    && window.is_detached_from_live_edge()
                {
                    state.reader_was_up(&conversation);
                }
                let window = state.windows.get_mut(&conversation)?;
                if window.loading_newer || !window.is_detached_from_live_edge() {
                    return None;
                }
                let Some(cursor) = window.newer_cursor() else {
                    // Nothing the server knows about to start from.
                    state.request_reset(&conversation, LoadTarget::Newest);
                    return None;
                };
                window.loading_newer = true;
                Some((window.begin_fetch(), window.gaps, cursor))
            });
            let Some((epoch, gaps, cursor)) = begun else {
                return Ok(());
            };
            let page = self
                .fetch_page_toward(
                    &conversation,
                    Some(cursor.clone()),
                    Some(MessagePageDirection::Newer),
                )
                .await;
            let again = self.write(|state, _| {
                let mut out_of_room = false;
                let mut again = false;
                let mut behind = false;
                if let Some(window) = state
                    .windows
                    .get_mut(&conversation)
                    .filter(|window| window.is_own_read(epoch))
                {
                    if let Ok((rows, token)) = &page
                        && window.epoch == epoch
                    {
                        again = window.newer_cursor().as_ref() != Some(&cursor);
                        out_of_room =
                            !again && !window.apply_newer_page(rows.clone(), token.is_some());
                        // Read before a gap or before the rooms were joined, its end may no
                        // longer be the newest.
                        behind = window.gaps != gaps && !window.is_detached_from_live_edge();
                    }
                    window.loading_newer = false;
                    window.end_fetch();
                    window.evict_oldest();
                }
                if behind {
                    state.catch_up_live_edge(&conversation);
                }
                if out_of_room {
                    state.request_reset(&conversation, LoadTarget::Newest);
                }
                again
            });
            if !again {
                return page.map(|_| ());
            }
        }
    }

    /// Whether the newest rows loaded are the newest there are. If not, nothing new lands in this list
    /// until [`Core::load_newer`] reaches the edge or [`Core::jump_to_present`] returns to it. Read it
    /// again after `CoreEvent::MessagesChanged`.
    pub fn at_live_edge(&self, conversation: Conversation) -> bool {
        self.read(|state| {
            state
                .windows
                .get(&conversation)
                .is_none_or(|window| !window.is_detached_from_live_edge())
        })
    }

    /// The conversation is gone from the screen for good: core stops treating it as read as it
    /// arrives (no unread bump skipped, no notification marked read for it), and choosing it again
    /// is a new visit, which sends its rows as a reset. Also ends a [`Core::cover_conversation`].
    pub fn close_conversation(&self, conversation: Conversation) {
        self.write(|state, _| state.leave(&conversation, Presence::Left));
    }

    /// Something that Back returns from is on top of the conversation (a thread, search,
    /// settings, a call). It stops counting as read, keeps sending its changes, and the next open
    /// moves nothing. Does nothing for a conversation that isn't on screen.
    pub fn cover_conversation(&self, conversation: Conversation) {
        self.write(|state, _| state.leave(&conversation, Presence::Covered));
    }

    /// The client's word on whether the newest row is in view, for the landing numbered `landing`
    /// (`CoreEvent::Landed`). Nothing is marked read without it. A report for an older landing is
    /// ignored.
    pub fn set_at_newest(&self, conversation: Conversation, landing: u64, at: bool) {
        self.write(|state, _| {
            let Some(window) = state
                .windows
                .get_mut(&conversation)
                .filter(|window| landing != 0 && window.landing == landing)
            else {
                return;
            };
            window.at_newest = Some(at);
            let was_up = !std::mem::replace(&mut window.at_end, at);
            if was_up || !at {
                state.reader_was_up(&conversation);
            }
            if at {
                state.retry_failed_marks();
            }
        });
    }

    /// Whether the oldest row loaded is the conversation's first, so [`Core::load_older`] has
    /// nothing left to load: a UI shows the conversation's start there. False before the first
    /// page has loaded. Read it again after `CoreEvent::MessagesChanged`.
    pub fn at_history_start(&self, conversation: Conversation) -> bool {
        self.read(|state| {
            state
                .windows
                .get(&conversation)
                .is_some_and(|window| window.at_history_start())
        })
    }

    /// Replaces a detached window's rows with the live edge, as `ListOp::Reset`, and lands there.
    /// If a selection holds the rows, that happens when it lets go.
    pub async fn jump_to_present(&self, conversation: Conversation) -> Result<(), CoreError> {
        let step = self.write(|state, _| state.begin_open(&conversation, Want::Newest));
        self.finish_open(&conversation, step).await
    }

    /// Chooses a channel or DM, as Discord does. One still underneath the screen (covered, or
    /// only replaced) is shown where it was. Otherwise it is a new visit: it lands at the first
    /// unread message, else at the newest, and `CoreEvent::Landed` says which. Rows are read only
    /// when those held don't serve: around the message last read with 25 or more unread, else the
    /// newest, also when that message can't be read around (it was deleted). A thread opens.
    /// Opened before the unread counts have arrived (just after sign-in), it waits for them, for
    /// at most [`OPEN_COUNTS_WAIT_MS`]: the place to open depends on them, and a newest page short
    /// of the first unread would leave the divider out of reach (#1246). It sends no read of its
    /// own: it waits for the one on its way (sign-in's), or asks for one as any view does
    /// ([`State::ensure_query`], which keeps a failed read's backoff). It doesn't wait offline,
    /// while a failed read backs off, or once a wait has timed out this session; then it opens at
    /// the newest and the divider lands with the counts. Another open started meanwhile wins, and
    /// so does leaving: this one then opens nothing.
    pub async fn open_conversation_unread(
        &self,
        conversation: Conversation,
    ) -> Result<(), CoreError> {
        let counts = keys::op(keys::UNREAD);
        // Made before the read can end, so an end between the check and the wait isn't missed.
        let ended = self.counts_read_ended().notified();
        let mut ended = std::pin::pin!(ended);
        ended.as_mut().enable();
        let (session, waiting_as) = self.write(|state, now| {
            let session = state.session_epoch;
            let waiting_as = (|| {
                if matches!(conversation, Conversation::Thread { .. }) {
                    return None;
                }
                state.reading.opens += 1;
                let wait = state.main_conversation.as_ref() != Some(&conversation)
                    && state.cache.unread_counts(&counts).is_none()
                    && !state.reading.counts_wait_spent
                    && !state.failed_queries.waiting(&counts, now)
                    && !matches!(
                        state.connection,
                        ConnectionState::Offline | ConnectionState::Suspended
                    );
                if !wait {
                    return None;
                }
                state.ensure_query(counts.clone());
                // No read on its way (no backend, or nobody signed in): nothing to wait for.
                if !state.fetching.contains_key(&counts) {
                    return None;
                }
                state.reading.waiting = Some(conversation.clone());
                Some(state.reading.opens)
            })();
            (session, waiting_as)
        });
        let mut timed_out = false;
        if waiting_as.is_some() {
            let wait = std::time::Duration::from_millis(OPEN_COUNTS_WAIT_MS);
            timed_out = tokio::time::timeout(wait, ended).await.is_err();
        }
        let step = self.write(|state, _| {
            // Signed out meanwhile: the count of opens starts over, and says nothing.
            if state.session_epoch != session {
                return Step::Done;
            }
            if let Some(mine) = waiting_as {
                if timed_out {
                    state.reading.counts_wait_spent = true;
                }
                if state.reading.opens != mine {
                    return Step::Done;
                }
                state.reading.waiting = None;
            }
            state.begin_open(&conversation, Want::Visit)
        });
        self.finish_open(&conversation, step).await
    }

    /// Makes this the conversation on screen with a message's rows loaded, for a reply or a pin to jump
    /// to. If they're loaded already nothing is fetched, and the UI scrolls to the row. Otherwise rows
    /// come as `ListOp::Reset`, and if they don't reach the live edge the window is detached: see
    /// [`Core::at_live_edge`]. Fails if a selection holds the rows it would replace: release it first.
    /// A jump that fails with nothing to show opens the conversation as a visit, and still fails.
    /// A thread reads to its end, so it only opens.
    pub async fn open_conversation_at(
        &self,
        conversation: Conversation,
        message_id: String,
    ) -> Result<(), CoreError> {
        if matches!(conversation, Conversation::Thread { .. }) {
            return self.open_conversation(conversation).await;
        }
        self.services().ok_or_else(|| unavailable("the backend"))?;
        let step = self.write(|state, _| state.begin_open(&conversation, Want::At(message_id)));
        let result = self.finish_open(&conversation, step).await;
        if result.is_err() {
            let step = self.write(|state, _| {
                let nothing = state.main_conversation.as_ref() == Some(&conversation)
                    && state
                        .windows
                        .get(&conversation)
                        .is_some_and(|window| !window.is_loaded() && window.load.is_none());
                nothing.then(|| {
                    // The jump took its divider when it began: more may be unread by now.
                    state.retake_marker(&conversation);
                    state.begin_open(&conversation, Want::Visit)
                })
            });
            if let Some(step) = step
                && let Err(error) = self.finish_open(&conversation, step).await
            {
                log::debug!("opening after a failed jump failed: {error}");
            }
        }
        result
    }

    /// While a selection is held, core keeps that span of rows loaded. `None` releases it, and a
    /// reset that was waiting on it then runs.
    pub fn hold_rows(&self, conversation: Conversation, seq_range: Option<(i64, i64)>) {
        self.write(|state, _| {
            let Some(window) = state.windows.get_mut(&conversation) else {
                return;
            };
            window.hold(seq_range);
            if seq_range.is_some() {
                return;
            }
            let owes_divider = window.passed_unread && window.at_newest == Some(true);
            if let Some(target) = window.reset_deferred.take() {
                state.request_reset(&conversation, target);
            } else if owes_divider {
                // Messages missed in a gap were added under the selection.
                let at = state.newest_landing(&conversation);
                if matches!(at, crate::model::Landing::Unread { .. }) {
                    state.land(&conversation, at);
                }
            }
        });
    }

    /// Adds a pending row at once and returns its client nonce.
    pub async fn send_message(
        &self,
        conversation: Conversation,
        draft: MessageDraft,
    ) -> Result<String, CoreError> {
        self.begin_send(conversation, draft, false)
    }

    /// As [`Self::send_message`], but only when the pending row can be shown at once: the
    /// conversation is loaded at its newest messages. Otherwise nothing is sent and it fails, so
    /// a client that clears its field on send can keep the text instead of losing it.
    pub async fn send_message_with_row(
        &self,
        conversation: Conversation,
        draft: MessageDraft,
    ) -> Result<String, CoreError> {
        self.begin_send(conversation, draft, true)
    }

    /// Where a send stands: `Pending` while it waits or is in flight, `Failed` once an attempt
    /// failed (until a retry) or when the session ended before it settled (`SESSION_ENDED`), and
    /// `None` once it is gone: delivered, discarded, deleted while sending, or never made here.
    /// For a send with no row to watch: a notification's reply.
    pub fn send_state(&self, client_nonce: &str) -> Option<SendState> {
        self.read(|state| {
            if state.ended_sends.iter().any(|nonce| nonce == client_nonce) {
                return Some(SendState::Failed {
                    error: crate::send::session_ended(),
                });
            }
            state
                .sends
                .get(client_nonce)
                .map(|send| match &send.failed {
                    Some(error) => SendState::Failed {
                        error: error.clone(),
                    },
                    None => SendState::Pending,
                })
        })
    }

    /// Retries with the same nonce, so the server can't create a second message.
    pub async fn retry_send(&self, client_nonce: String) -> Result<(), CoreError> {
        self.services().ok_or_else(|| unavailable("sending"))?;
        self.begin_retry(&client_nonce);
        Ok(())
    }

    /// Throws a failed send away: its row goes, as a `ListOp::Remove`, and it can't be retried. A send
    /// still pending, or one that has settled, is left alone. If the failed send had really reached
    /// the server, its message still arrives as anyone's would.
    pub async fn discard_failed_send(&self, client_nonce: String) -> Result<(), CoreError> {
        self.write(|state, _| {
            let Some(send) = state.sends.get(&client_nonce) else {
                return;
            };
            if send.in_flight || send.parked_since.is_some() {
                return;
            }
            let (conversation, client_id) = (send.conversation.clone(), send.client_id.clone());
            let window = state.windows.get_mut(&conversation);
            let row = window.as_deref().and_then(|window| window.find(&client_id));
            // Pending with no attempt running: a retry has been queued.
            if row.is_some_and(|row| !matches!(row.send, SendStatus::Failed(_))) {
                return;
            }
            if let Some(window) = window {
                window.remove_optimistic(&client_id);
            }
            state.sends.remove(&client_nonce);
            // Its files go with it, bytes and all: the message was never made.
            state.uploads.remove(&client_nonce);
        });
        Ok(())
    }

    /// Adds my reaction, or removes it if it's there: [`Core::add_reaction`] or
    /// [`Core::remove_reaction`].
    pub async fn toggle_reaction(
        &self,
        message_id: String,
        emoji: String,
    ) -> Result<(), CoreError> {
        if self.reacted(&message_id, &emoji) {
            self.remove_reaction(message_id, emoji).await
        } else {
            self.add_reaction(message_id, emoji).await
        }
    }

    /// Over the socket, as the web's visible-range marks are, because the REST path types the id
    /// as a UUID. A pending row's id means nothing to the server, so it's never sent.
    pub async fn mark_read(
        &self,
        conversation: Conversation,
        message_id: String,
    ) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("read marks"))?;
        if is_optimistic_id(&message_id) {
            return Ok(());
        }
        let payload = match &conversation {
            Conversation::Channel { id } => {
                json!({ "lastReadMessageId": message_id, "channelId": id })
            }
            Conversation::DirectMessage { id } => {
                json!({ "lastReadMessageId": message_id, "directMessageGroupId": id })
            }
            // Read state is per channel: a thread has none of its own.
            Conversation::Thread { .. } => return Ok(()),
        };
        services
            .realtime
            .emit(MARK_AS_READ.to_owned(), payload)
            .await
            .map_err(|error| CoreError::Failed {
                message: error.to_string(),
            })
    }

    /// The mark core owes for what the reader has seen (`Effect::MarkRead`).
    pub(crate) async fn send_read_mark(&self, conversation: Conversation, message_id: String) {
        let session = self.read(|state| state.session_epoch);
        if self
            .mark_read(conversation.clone(), message_id)
            .await
            .is_err()
        {
            self.write(|state, _| {
                if state.session_epoch == session
                    && let Some(window) = state.windows.get_mut(&conversation)
                {
                    window.mark_failed = true;
                }
            });
        }
    }

    /// "Mark all as read" for a community, in one request. The counts drop by what was unread
    /// when it left, so a message that arrives meanwhile stays unread; then they and the
    /// notifications are read again.
    ///
    /// A server without the request: every channel of the cached list with unread messages, each
    /// as [`Core::mark_conversation_read`], `MARK_PACE` apart to stay under the server's rate
    /// limits. One that fails doesn't stop the rest.
    ///
    /// An error's message is what to show: a refusal of the one request in the server's words,
    /// any other failure of it, or of some channel, in core's.
    ///
    /// Stops when the session ends. Does nothing while the community is already being marked.
    pub async fn mark_community_read(&self, community_id: String) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("read marks"))?;
        let begun = self.write(|state, _| {
            if !state
                .reading
                .marking_communities
                .insert(community_id.clone())
            {
                return None;
            }
            let channels: Vec<String> = state
                .cache
                .channels(&keys::scoped(keys::CHANNELS, &community_id))
                .into_iter()
                .flatten()
                .map(|channel| channel.id.clone())
                .filter(|id| state.unread_for(id).0 > 0)
                .collect();
            Some((state.session_epoch, channels))
        });
        let Some((epoch, channels)) = begun else {
            return Ok(());
        };
        let _marking = MarkingCommunity {
            core: self.clone(),
            community_id: community_id.clone(),
            epoch,
        };
        let _turn = self.mark_turn().lock().await;
        if self.read(|state| state.session_epoch) != epoch {
            return Ok(());
        }
        let before = self.read(|state| state.channel_counts());
        let result = services
            .backend
            .read_receipts_controller_mark_community_as_read(community_id)
            .await;
        if self.read(|state| state.session_epoch) != epoch {
            return Ok(());
        }
        let result = match result {
            Err(error) if route_missing(&error) => {
                return self.mark_channels_read(channels, epoch).await;
            }
            Err(error) => {
                // A body that isn't the API's (a proxy's page) is not the server's own words.
                let own_words = error.code.as_str() != "UNKNOWN";
                Err(match self.backend_refused(error) {
                    refused @ CoreError::Refused { .. } if own_words => refused,
                    other => {
                        log::warn!("marking a community read failed: {other}");
                        CoreError::Failed {
                            message: COMMUNITY_READ_FAILED.into(),
                        }
                    }
                })
            }
            Ok(positions) => {
                self.write(|state, _| state.community_read(&before, &positions));
                Ok(())
            }
        };
        // The server read notifications too, and says nothing about those of a channel whose
        // position didn't move.
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            for name in [keys::UNREAD, keys::NOTIFICATIONS] {
                state.invalidate(&keys::op(name));
            }
            state.recount_notifications();
        });
        result
    }

    /// Each channel marked on its own, for a server without the community request.
    async fn mark_channels_read(&self, channels: Vec<String>, epoch: u64) -> Result<(), CoreError> {
        let mut failed = None;
        for id in channels {
            if self.read(|state| state.session_epoch) != epoch {
                return Ok(());
            }
            match self
                .mark_conversation_read(Conversation::Channel { id })
                .await
            {
                // Read meanwhile: nothing was asked of the server.
                Ok(false) => continue,
                Ok(true) => {}
                Err(error) => {
                    failed.get_or_insert(error);
                }
            }
            tokio::time::sleep(MARK_PACE).await;
        }
        failed.map_or(Ok(()), |error| {
            log::warn!("marking a community's channels read failed: {error}");
            Err(CoreError::Failed {
                message: CHANNELS_READ_FAILED.into(),
            })
        })
    }

    /// Marks a channel or DM read up to its newest message, whatever is on screen: the web's
    /// `markConversationRead`, behind Escape. Nothing unread does nothing (`Ok(false)`). The newest
    /// id is the loaded window's when it reaches the live edge; a window detached from it (after a
    /// jump into history) doesn't hold the newest, so it is read from the server, one message. The
    /// count drops when the server's read receipt comes back, as for any read mark.
    pub async fn mark_conversation_read(
        &self,
        conversation: Conversation,
    ) -> Result<bool, CoreError> {
        let services = self.services().ok_or_else(|| unavailable("read marks"))?;
        let context_id = match &conversation {
            Conversation::Channel { id } | Conversation::DirectMessage { id } => id.clone(),
            Conversation::Thread { .. } => return Ok(false),
        };
        let (unread, loaded, epoch) = self.read(|state| {
            let loaded = state
                .windows
                .get(&conversation)
                .filter(|window| window.is_loaded() && !window.is_detached_from_live_edge())
                .and_then(|window| window.newest_settled_id().map(str::to_owned));
            (state.unread_for(&context_id).0, loaded, state.session_epoch)
        });
        if unread == 0 {
            return Ok(false);
        }
        let newest = match loaded {
            Some(id) => Some(id),
            None => {
                let page = match &conversation {
                    Conversation::Channel { id } => {
                        services
                            .backend
                            .messages_controller_find_all_for_channel(
                                id.clone(),
                                None,
                                None,
                                Some(1),
                            )
                            .await
                    }
                    _ => {
                        services
                            .backend
                            .messages_controller_find_all_for_group(
                                context_id.clone(),
                                None,
                                None,
                                Some(1),
                            )
                            .await
                    }
                }
                .map_err(|error| self.backend_failed(error))?;
                // A session has ended since: its read mark isn't the next one's.
                if self.read(|state| state.session_epoch) != epoch {
                    return Ok(false);
                }
                page.messages
                    .into_iter()
                    .map(|message| message.id)
                    .find(|id| !is_optimistic_id(id))
            }
        };
        let Some(newest) = newest else {
            return Ok(false);
        };
        self.mark_read(conversation, newest).await?;
        Ok(true)
    }

    /// The user is typing here (`started`), or stopped. The owner debounces: the web sends a start at
    /// most every few seconds while keys arrive, and a stop when the draft is sent or cleared. Over
    /// the socket; nothing happens while it's down, because typing is worthless late.
    pub async fn send_typing(
        &self,
        conversation: Conversation,
        started: bool,
    ) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("typing"))?;
        let payload = match &conversation {
            Conversation::Channel { id } => json!({ "channelId": id }),
            Conversation::DirectMessage { id } => json!({ "directMessageGroupId": id }),
            Conversation::Thread { .. } => return Ok(()),
        };
        let name = if started { TYPING_START } else { TYPING_STOP };
        services
            .realtime
            .emit(name.to_owned(), payload)
            .await
            .map_err(|error| CoreError::Failed {
                message: error.to_string(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_failure_reads_the_server_code_and_status() {
        let failed = |message: &str| CoreError::Failed {
            message: message.into(),
        };
        assert_eq!(
            open_failure(&failed("NOT_FOUND (404): Channel not found")),
            OpenFailure::NotFound
        );
        assert_eq!(
            open_failure(&failed("FORBIDDEN (403): Missing permission")),
            OpenFailure::NoAccess
        );
        assert_eq!(
            open_failure(&failed("INTERNAL_SERVER_ERROR (500): boom")),
            OpenFailure::Other
        );
        assert_eq!(
            open_failure(&failed("SOMETHING_NEW (404): gone")),
            OpenFailure::NotFound
        );
        assert_eq!(
            open_failure(&failed("SOMETHING_NEW (403): off limits")),
            OpenFailure::NoAccess
        );
        assert_eq!(
            open_failure(&failed("not available on this platform: the backend")),
            OpenFailure::Other
        );
        assert_eq!(
            open_failure(&CoreError::Refused {
                code: "NOT_FOUND".into(),
                message: "Channel not found".into(),
            }),
            OpenFailure::NotFound
        );
        assert_eq!(
            open_failure(&CoreError::Refused {
                code: "FORBIDDEN".into(),
                message: "Missing permission".into(),
            }),
            OpenFailure::NoAccess
        );
        assert_eq!(
            open_failure(&CoreError::Refused {
                code: "RATE_LIMITED".into(),
                message: "Slow down".into(),
            }),
            OpenFailure::Other
        );
        assert_eq!(
            open_failure(&CoreError::Unavailable {
                what: "the backend".into()
            }),
            OpenFailure::Other
        );
    }
}

//! Sending: nonce, pending row, the ack or echo that settles it (whichever comes first), retry
//! with the same nonce. From `useOptimisticSendMessage.ts`, `optimisticSend.ts` and `sendAck.ts`.
//!
//! The payload is built as JSON instead of through `CreateMessageDto`: the contract types ids as
//! UUIDs and the generated DTO would reject anything else, but ids are opaque to a client, and the
//! exported scenarios the fake server runs on use readable ones.

use crate::client::{Core, Effect, State};
use crate::dm_post;
use crate::e2ee::chat::opened::Content;
use crate::e2ee::chat::way::{NotSent, SETTLE, Sending};
use crate::e2ee::words;
use crate::model::{Conversation, ErrorView, MessageDraft};
use crate::platform::CoreError;
use crate::realtime::RealtimeError;
use crate::resync::unavailable;
use crate::store::{SendStatus, StoredMessage};
use crate::text::{NamedRef, SpanInput, draft_to_spans_with};
use semaphore_wire::enums::ErrorCode;
use semaphore_wire::events::{SEND_DIRECT_MESSAGE, SEND_MESSAGE, SEND_THREAD_REPLY};
use semaphore_wire::types::{MessageDto, ReplyToPreviewDto, SendAckDto};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio::time::{Instant, timeout_at};

/// How long the server gets to answer: the web's `SEND_ACK_TIMEOUT_MS`.
pub const SEND_ACK_TIMEOUT_MS: u64 = 10_000;
/// How long a send waits for the socket to come back: the web's `waitForReconnection`.
pub const SEND_RECONNECT_WAIT_MS: u64 = 5_000;

/// How many sends a session's end left unsettled `send_state` remembers.
pub const ENDED_SENDS_KEPT: usize = 64;

/// The error `send_state` gives a send the session's end cleared.
pub fn session_ended() -> ErrorView {
    ErrorView {
        code: "SESSION_ENDED".into(),
        message: "Not sent: the session ended".into(),
        retryable: false,
        retry_after_ms: None,
    }
}
/// The prefix of an optimistic row's id, which the server has never seen.
pub const OPTIMISTIC_ID_PREFIX: &str = "pending-";

/// What a message is made of. Its payload is built from this at every attempt.
#[derive(Clone)]
pub(crate) struct SendDraft {
    spans: Vec<Value>,
    reply_to: Option<String>,
    files: usize,
}

/// A send that hasn't settled.
#[derive(Clone)]
pub struct PendingSend {
    pub conversation: Conversation,
    /// The channel whose slow mode this counts against.
    pub slowmode_channel: Option<String>,
    /// When it was first put on the socket.
    pub first_attempt_at: Option<u64>,
    /// An attempt went unanswered, so the server may hold the message since the first one.
    pub unanswered: bool,
    pub client_id: String,
    /// The order it was written in. A retry keeps it, as its row stays where it is.
    pub(crate) number: u64,
    pub(crate) draft: SendDraft,
    /// Per member, how often they had started over on the screen it was written on.
    pub(crate) restarts: BTreeMap<String, u64>,
    /// It was written in, held by or refused by an encrypted chat, or the chat turned so while
    /// it waited: it never goes readable.
    pub(crate) bound: bool,
    /// An attempt asked for leave to go, so the next one is a retry.
    pub(crate) tried: bool,
    pub in_flight: bool,
    /// The socket was down when this was due. It goes when the socket returns, or fails after
    /// [`SEND_RECONNECT_WAIT_MS`].
    pub parked_since: Option<u64>,
    /// Why the last attempt failed, until a retry starts another. Kept here as well as on the
    /// row, so a send made without a loaded window (a notification's reply) can be asked about.
    pub failed: Option<ErrorView>,
}

/// Neither prints anything that was written.
impl std::fmt::Debug for SendDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SendDraft(..)")
    }
}

impl std::fmt::Debug for PendingSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PendingSend(..)")
    }
}

/// True for an id the server has never seen, which must never go over the wire.
pub fn is_optimistic_id(id: &str) -> bool {
    id.starts_with(OPTIMISTIC_ID_PREFIX)
}

pub(crate) fn span_json(span: &SpanInput) -> Value {
    let mut value = json!({ "type": span.kind, "text": span.text });
    let object = value.as_object_mut().expect("just built as an object");
    let mut set = |key: &str, field: &Option<String>| {
        if let Some(field) = field {
            object.insert(key.to_owned(), json!(field));
        }
    };
    set("userId", &span.user_id);
    set("specialKind", &span.special_kind);
    set("communityId", &span.community_id);
    set("aliasId", &span.alias_id);
    set("channelId", &span.channel_id);
    set("emojiId", &span.emoji_id);
    for (key, on) in [
        ("bold", span.style.bold),
        ("italic", span.style.italic),
        ("strikethrough", span.style.strikethrough),
        ("code", span.style.code),
    ] {
        if on {
            object.insert(key.to_owned(), json!(true));
        }
    }
    value
}

/// A draft's spans as sent, with the community's custom emoji resolved. A message with no words
/// but [has_files] still carries one empty `PLAINTEXT` span, as the web's `MessageInput` sends it:
/// the backend requires at least one. Nothing at all (no words, no files) is nothing to send:
/// [`Core::begin_send`] refuses it rather than putting an empty message on the wire.
pub(crate) fn wire_spans(draft: &MessageDraft, emojis: &[NamedRef], has_files: bool) -> Vec<Value> {
    let spans: Vec<Value> = draft_to_spans_with(draft, emojis)
        .iter()
        .map(span_json)
        .collect();
    if spans.is_empty() && has_files {
        return vec![json!({ "type": "PLAINTEXT", "text": "" })];
    }
    spans
}

/// The event and payload for a send. `nonce` makes a retry safe.
fn wire_send(conversation: &Conversation, draft: &SendDraft, nonce: &str) -> (&'static str, Value) {
    let mut payload = json!({
        "spans": draft.spans,
        "attachments": [],
        "clientNonce": nonce,
    });
    if draft.files > 0 {
        payload["pendingAttachments"] = json!(draft.files);
    }
    let object = payload.as_object_mut().expect("just built as an object");
    let event = match conversation {
        Conversation::Channel { id } => {
            object.insert("channelId".into(), json!(id));
            SEND_MESSAGE
        }
        Conversation::DirectMessage { id } => {
            object.insert("directMessageGroupId".into(), json!(id));
            SEND_DIRECT_MESSAGE
        }
        Conversation::Thread { parent_message_id } => {
            object.insert("parentMessageId".into(), json!(parent_message_id));
            SEND_THREAD_REPLY
        }
    };
    if !matches!(conversation, Conversation::Thread { .. })
        && let Some(reply_to) = &draft.reply_to
    {
        object.insert("replyToId".into(), json!(reply_to));
    }
    (event, payload)
}

/// What a row shows until the server answers. Decoding through JSON keeps the fields in one place:
/// the wire type, whose required nullable fields read a missing value as null.
fn optimistic_dto(
    conversation: &Conversation,
    client_id: &str,
    nonce: &str,
    author_id: &str,
    draft: &MessageDraft,
    spans: &[Value],
    now_ms: u64,
) -> Result<MessageDto, CoreError> {
    let sent_at =
        jiff::Timestamp::from_millisecond(now_ms as i64).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    let (channel_id, group_id, parent_id) = match conversation {
        Conversation::Channel { id } => (Some(id), None, None),
        Conversation::DirectMessage { id } => (None, Some(id), None),
        Conversation::Thread { parent_message_id } => (None, None, Some(parent_message_id)),
    };
    serde_json::from_value(json!({
        "id": client_id,
        "clientNonce": nonce,
        "authorId": author_id,
        "channelId": channel_id,
        "directMessageGroupId": group_id,
        "parentMessageId": parent_id,
        "replyToId": draft.reply_to_message_id,
        "spans": spans,
        "attachments": [],
        "pendingAttachments": draft.files.len(),
        "reactions": [],
        "pinned": false,
        "replyCount": 0,
        "sentAt": sent_at,
    }))
    .map_err(|error| CoreError::Failed {
        message: format!("building the pending row: {error}"),
    })
}

/// The quote a pending row shows for the message it replies to, when that message is loaded: the
/// same preview the server sends back as `replyTo` once it settles. Without it the quote is absent
/// until then.
fn reply_to_preview(parent: &MessageDto, sealed: bool) -> ReplyToPreviewDto {
    ReplyToPreviewDto {
        id: parent.id.clone(),
        author_id: parent.author_id.clone(),
        sent_at: parent.sent_at,
        // A removed message has no words to quote, as the server's `toReplyToPreview` has it.
        spans: if parent.deleted_at.is_some() {
            Vec::new()
        } else if sealed {
            // As the server quotes it: the row's quote is drawn from what was opened.
            let span = json!({ "type": "PLAINTEXT", "text": crate::e2ee::words::UPDATE_TO_READ });
            serde_json::from_value(span).into_iter().collect()
        } else {
            parent.spans.clone()
        },
        deleted_at: parent.deleted_at,
        webhook: parent.webhook.clone(),
    }
}

/// What a send's outcome means, in the words of `readSendAck`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    Delivered {
        message_id: String,
    },
    /// The message was deleted before the sender heard it was sent: nothing to retry.
    DeletedWhileSending,
    Failed(ErrorView),
    /// The socket is down: wait for it, briefly.
    NoSocket,
}

/// What to tell the sender. Generic refusals read badly as the server words them.
fn describe_refusal(code: &ErrorCode, message: &str) -> String {
    match code.as_str().as_ref() {
        // A blocked DM, either way, reads as Discord's: it doesn't say who blocked whom (#1259).
        "DM_BLOCKED" => "Your message could not be delivered.".to_owned(),
        "FORBIDDEN" => "You can't send messages here".to_owned(),
        // An encrypted chat shows our own words only.
        "CHAT_ENCRYPTED" => words::COULD_NOT_SEND.to_owned(),
        "VALIDATION_FAILED" | "INTERNAL" | "UNKNOWN" => "Failed to send".to_owned(),
        _ if message.is_empty() => "Failed to send".to_owned(),
        _ => message.to_owned(),
    }
}

fn failure(code: &str, message: &str, retryable: bool) -> ErrorView {
    ErrorView {
        code: code.to_owned(),
        message: message.to_owned(),
        retryable,
        retry_after_ms: None,
    }
}

/// An ack: a v2 `SendAck`.
pub fn read_ack(args: &[Value]) -> SendOutcome {
    let unreadable = || SendOutcome::Failed(failure("UNKNOWN", "Failed to send", true));
    let Some(first) = args.first() else {
        return unreadable();
    };
    let Ok(ack) = serde_json::from_value::<SendAckDto>(first.clone()) else {
        return unreadable();
    };
    if let (true, Some(message_id)) = (ack.ok, ack.message_id) {
        if message_id.is_empty() {
            return unreadable();
        }
        return SendOutcome::Delivered { message_id };
    }
    let Some(error) = ack.error else {
        return unreadable();
    };
    if error.error_code.as_str() == "MESSAGE_DELETED" {
        return SendOutcome::DeletedWhileSending;
    }
    SendOutcome::Failed(ErrorView {
        code: error.error_code.as_str().into_owned(),
        message: describe_refusal(&error.error_code, &error.message),
        retryable: error.retryable,
        retry_after_ms: error
            .retry_after_ms
            .filter(|ms| ms.is_finite() && *ms >= 0.0)
            .map(|ms| ms as u64),
    })
}

fn timed_out() -> ErrorView {
    failure(
        "ACK_TIMEOUT",
        "Message send timed out. Please try again.",
        true,
    )
}

fn no_connection() -> ErrorView {
    failure("NOT_CONNECTED", "Not connected. Please try again.", true)
}

impl State {
    /// `reconcileAfterSend`. Ack and echo can come in either order, and whichever is second finds
    /// the work done: a row that settled is no longer a placeholder.
    pub fn settle_send(&mut self, nonce: &str, outcome: SendOutcome, now: u64) {
        // Before the check below: an echo may have settled the send already, and its files still
        // wait for the message's id.
        if let SendOutcome::Delivered { message_id } = &outcome {
            self.uploads_may_start(nonce, message_id);
        }
        let Some(send) = self.sends.get_mut(nonce) else {
            return;
        };
        send.in_flight = false;
        let conversation = send.conversation.clone();
        let client_id = send.client_id.clone();
        let slowmode_channel = send.slowmode_channel.clone();
        // A retry of a stored message is answered with the old one: it was sent back then.
        let sent_at = send
            .first_attempt_at
            .filter(|_| send.unanswered)
            .unwrap_or(now);
        match outcome {
            SendOutcome::NoSocket => {
                send.parked_since.get_or_insert(now);
                if self.connection == crate::lifecycle::ConnectionState::Offline {
                    self.fail_send(nonce, no_connection());
                }
            }
            SendOutcome::Failed(error) => {
                self.slowmode_refused(slowmode_channel.as_deref(), &error, now);
                self.fail_send(nonce, error);
            }
            SendOutcome::DeletedWhileSending => {
                self.end_send(nonce);
                // Its files have nowhere to go.
                self.uploads.remove(nonce);
                if let Some(window) = self.windows.get_mut(&conversation) {
                    window.remove_optimistic(&client_id);
                }
            }
            SendOutcome::Delivered { message_id } => {
                self.end_send(nonce);
                self.slowmode_delivered(slowmode_channel.as_deref(), sent_at);
                let Some(window) = self.windows.get_mut(&conversation) else {
                    return;
                };
                if window.find(&message_id).is_some() {
                    // The echo got there first as a row of its own, from a server that doesn't
                    // echo the nonce. This one is redundant.
                    window.remove_optimistic(&client_id);
                } else if let Some(row) = window.find(&client_id).cloned() {
                    let promoted = StoredMessage {
                        dto: MessageDto {
                            id: message_id,
                            ..row.dto
                        },
                        client_id: row.client_id,
                        send: SendStatus::Settled,
                    };
                    if window.is_detached_from_live_edge() {
                        window.note_off_path(&promoted.dto.id);
                    }
                    window.note_sent(&promoted);
                    window.replace_optimistic(&client_id, promoted);
                }
            }
        }
    }

    /// A send whose message is among its conversation's rows has been delivered, however it got
    /// there: an ack or echo can be lost, and a page brings the message. Runs on every change of
    /// state, so it does nothing while no send is unsettled.
    pub(crate) fn settle_loaded_sends(&mut self, now: u64) {
        if self.sends.is_empty() || self.me_id().is_empty() {
            return;
        }
        let me = self.me_id().to_owned();
        let landed: Vec<_> = self
            .sends
            .iter()
            .filter_map(|(nonce, send)| {
                let row = self
                    .windows
                    .get(&send.conversation)?
                    .delivered(nonce, &me)?;
                Some((
                    nonce.clone(),
                    send.conversation.clone(),
                    send.client_id.clone(),
                    row.dto.id.clone(),
                    row.dto.deleted_at.is_some(),
                    u64::try_from(row.dto.sent_at.as_millisecond()).unwrap_or(0),
                ))
            })
            .collect();
        for (nonce, conversation, client_id, message_id, deleted, row_sent_at) in landed {
            if let Some(send) = self.end_send(&nonce) {
                // The row's time is the server's clock: held between the first attempt and now,
                // both this device's.
                let first = send.first_attempt_at.unwrap_or(0).min(now);
                let sent_at = row_sent_at.clamp(first, now);
                self.slowmode_delivered(send.slowmode_channel.as_deref(), sent_at);
            }
            if let Some(window) = self.windows.get_mut(&conversation) {
                window.adopt(&client_id, &message_id);
            }
            if deleted {
                self.uploads.remove(&nonce);
            } else {
                self.uploads_may_start(&nonce, &message_id);
            }
        }
    }

    /// A send that is over for good: the rules keep nothing of it.
    pub(crate) fn end_send(&mut self, nonce: &str) -> Option<PendingSend> {
        let send = self.sends.remove(nonce)?;
        if send.tried && !matches!(send.conversation, Conversation::Channel { .. }) {
            self.push_effect(Effect::DmDone(nonce.to_owned()));
        }
        Some(send)
    }

    fn fail_send(&mut self, nonce: &str, error: ErrorView) {
        let Some(send) = self.sends.get_mut(nonce) else {
            return;
        };
        send.parked_since = None;
        send.failed = Some(error.clone());
        let conversation = send.conversation.clone();
        let client_id = send.client_id.clone();
        if let Some(window) = self.windows.get_mut(&conversation) {
            window.mark_failed(&client_id, error);
        }
    }

    /// The socket is back: send what was waiting for it, in the order it was written.
    pub fn release_parked_sends(&mut self) {
        let mut parked: Vec<(u64, String)> = self
            .sends
            .iter_mut()
            .filter(|(_, send)| send.parked_since.is_some())
            .map(|(nonce, send)| {
                send.parked_since = None;
                (send.number, nonce.clone())
            })
            .collect();
        parked.sort_unstable();
        for (_, nonce) in parked {
            self.push_effect(Effect::Send(nonce));
        }
    }

    /// Core has no timers, but a failed reconnect attempt is a tick: sends that have waited long
    /// enough fail on it.
    pub fn expire_parked_sends(&mut self, now: u64) {
        let due: Vec<String> = self
            .sends
            .iter()
            .filter(|(_, send)| {
                send.parked_since
                    .is_some_and(|since| now.saturating_sub(since) >= SEND_RECONNECT_WAIT_MS)
            })
            .map(|(nonce, _)| nonce.clone())
            .collect();
        for nonce in due {
            self.fail_send(&nonce, no_connection());
        }
    }

    /// The network is gone, so there's nothing to wait for.
    pub fn fail_parked_sends(&mut self) {
        let parked: Vec<String> = self
            .sends
            .iter()
            .filter(|(_, send)| send.parked_since.is_some())
            .map(|(nonce, _)| nonce.clone())
            .collect();
        for nonce in parked {
            self.fail_send(&nonce, no_connection());
        }
    }
}

impl Core {
    /// Adds the pending row and queues the send. While detached from the live edge there's no row
    /// to add it to: the web sends without one, and its echo resets the window.
    pub(crate) fn begin_send(
        &self,
        conversation: Conversation,
        mut draft: MessageDraft,
        needs_row: bool,
    ) -> Result<String, CoreError> {
        self.services().ok_or_else(|| unavailable("sending"))?;
        let emojis = self.read(|state| state.emojis_for(&conversation));
        // Nothing is not a message: an empty span would be a blank message on the wire.
        if draft_to_spans_with(&draft, &emojis).is_empty() && draft.files.is_empty() {
            return Err(CoreError::Failed {
                message: "nothing to send".into(),
            });
        }
        self.refuse_too_long(&draft)?;
        // The bytes go to the upload job; the send itself only needs how many.
        let files = std::mem::take(&mut draft.files);
        let file_count = files.len();
        let nonce = uuid::Uuid::new_v4().to_string();
        let client_id = format!("{OPTIMISTIC_ID_PREFIX}{nonce}");
        // Measured out here: a drive that has stopped answering would hang this, and the UI thread
        // takes the state's lock too. Not yet an `UploadSource`, whose drop deletes a copy that a
        // refused send must leave.
        let files: Vec<_> = files
            .into_iter()
            .map(|file| {
                let size = file.body.size();
                (file, size)
            })
            .collect();
        let spans = wire_spans(&draft, &emojis, file_count > 0);
        let written = SendDraft {
            spans: spans.clone(),
            reply_to: draft.reply_to_message_id.clone(),
            files: file_count,
        };
        self.write(|state, now| {
            // A pending row is only added to a loaded window at the live edge. A caller that
            // shows the message only through that row asks for nothing to be sent without one.
            if needs_row
                && !state.windows.get(&conversation).is_some_and(|window| {
                    window.is_loaded() && !window.is_detached_from_live_edge()
                })
            {
                return Err(CoreError::Failed {
                    message: "The conversation isn't loaded at its newest messages yet".into(),
                });
            }
            let me = state.me_id().to_owned();
            // A thread reply carries no quote: `wire_send` leaves its `replyToId` out.
            let reply_parent = if matches!(&conversation, Conversation::Thread { .. }) {
                None
            } else {
                draft
                    .reply_to_message_id
                    .as_deref()
                    .and_then(|id| state.find_message(id))
            };
            let mut dto =
                optimistic_dto(&conversation, &client_id, &nonce, &me, &draft, &spans, now)?;
            dto.reply_to = reply_parent.as_ref().map(|parent| {
                let sealed = !matches!(state.content_of(parent), Content::Plain(_));
                reply_to_preview(parent, sealed)
            });
            dto.pending_attachments = Some(file_count as i64);
            if file_count > 0 {
                let job = crate::uploads::UploadJob::new(
                    conversation.clone(),
                    state.thread_home(&conversation),
                    client_id.clone(),
                    files,
                    crate::uploads::has_text(&dto),
                    &mut state.next_upload_id,
                );
                state.uploads.insert(nonce.clone(), job);
            }
            if let Some(window) = state.windows.get_mut(&conversation) {
                window.prepend(StoredMessage {
                    dto,
                    client_id: Some(client_id.clone()),
                    send: SendStatus::Pending,
                });
                window.evict_oldest();
            }
            // What is on the screen as the message is written.
            let chat = state.thread_home(&conversation);
            let chat = chat.as_ref().unwrap_or(&conversation);
            let encrypted = state.counts_encrypted(chat);
            let drawn = match chat {
                Conversation::DirectMessage { id } => state.e2ee.drawn(id).cloned(),
                _ => None,
            };
            state.send_count += 1;
            state.sends.insert(
                nonce.clone(),
                PendingSend {
                    conversation: conversation.clone(),
                    slowmode_channel: state.slowmode_channel(&conversation),
                    first_attempt_at: None,
                    unanswered: false,
                    client_id: client_id.clone(),
                    number: state.send_count,
                    draft: written,
                    bound: encrypted || drawn.as_ref().is_some_and(|seen| seen.encrypted),
                    restarts: drawn.map(|seen| seen.restarts).unwrap_or_default(),
                    tried: false,
                    in_flight: false,
                    parked_since: None,
                    failed: None,
                },
            );
            state.push_effect(Effect::Send(nonce.clone()));
            Ok(nonce.clone())
        })
    }

    /// Sends again with the same nonce, so the server can't make a second message. A retry while
    /// one is in flight, or of a send that has since settled, does nothing.
    pub(crate) fn begin_retry(&self, nonce: &str) {
        self.write(|state, now| {
            let Some(send) = state.sends.get_mut(nonce) else {
                return;
            };
            if send.in_flight {
                return;
            }
            send.parked_since = None;
            send.failed = None;
            let conversation = send.conversation.clone();
            let client_id = send.client_id.clone();
            if let Some(window) = state.windows.get_mut(&conversation) {
                window.mark_pending(&client_id);
                if let Ok(sent_at) = jiff::Timestamp::from_millisecond(now as i64) {
                    window.edit(&client_id, |dto| dto.sent_at = sent_at);
                }
            }
            state.push_effect(Effect::Send(nonce.to_owned()));
        });
    }

    pub(crate) async fn run_send(&self, nonce: String) {
        let Some(services) = self.services() else {
            return;
        };
        let job = self.write(|state, now| {
            let session = state.session_epoch;
            let connected = state.connection == crate::lifecycle::ConnectionState::Connected;
            let offline = state.connection == crate::lifecycle::ConnectionState::Offline;
            let send = state.sends.get_mut(&nonce)?;
            if send.in_flight {
                return None;
            }
            if !connected {
                send.parked_since.get_or_insert(now);
                if offline {
                    state.fail_send(&nonce, no_connection());
                }
                return None;
            }
            send.in_flight = true;
            send.first_attempt_at.get_or_insert(now);
            let sending = Sending {
                id: nonce.clone(),
                bound: send.bound,
                restarts: send.restarts.clone(),
                retry: std::mem::replace(&mut send.tried, true),
                session,
            };
            let (event, payload) = wire_send(&send.conversation, &send.draft, &nonce);
            let conversation = send.conversation.clone();
            // A channel never waits, so nothing in it can be overtaken.
            let turn = (!matches!(conversation, Conversation::Channel { .. })).then(|| {
                let chat = state.thread_home(&conversation);
                let chat = chat.unwrap_or_else(|| conversation.clone());
                state.send_turns.entry(chat).or_default().clone()
            });
            Some((conversation, sending, event, payload, turn))
        });
        let Some((conversation, sending, event, payload, turn)) = job else {
            return;
        };
        let session = sending.session;
        let services = services.clone();
        let post = Box::new(move |leave| -> dm_post::Pending<_> {
            Box::pin(async move { dm_post::post(&services, leave, event, payload).await })
        });
        let until = Instant::now() + SETTLE;
        let waits = turn.is_some();
        let request = async {
            // Held until the request is on its way. A free turn is taken without waiting.
            let _turn = match turn {
                Some(turn) => Some(match turn.clone().try_lock_owned() {
                    Ok(held) => held,
                    Err(_) => timeout_at(until, turn.lock_owned())
                        .await
                        .map_err(|_| NotSent { encrypted: false })?,
                }),
                None => None,
            };
            self.through(&conversation, sending, until, post).await
        };
        let request = self.while_session(session, request).await;
        if waits {
            // A turn nobody holds or waits for is not kept.
            self.write(|state, _| {
                state
                    .send_turns
                    .retain(|_, turn| std::sync::Arc::strong_count(turn) > 1);
            });
        }
        // The session is over: its sends went with it.
        let Some(request) = request else {
            return;
        };
        let answer = match request {
            Ok(request) => request.await,
            Err(why) => {
                self.write(|state, now| {
                    if state.session_epoch != session {
                        return;
                    }
                    if let Some(send) = state.sends.get_mut(&nonce) {
                        send.bound |= why.encrypted;
                    }
                    let not_sent = failure("E2EE_NOT_SENT", words::COULD_NOT_SEND, true);
                    state.settle_send(&nonce, SendOutcome::Failed(not_sent), now);
                });
                return;
            }
        };
        // It left and nothing came back: the server may have stored it.
        let unanswered = matches!(
            answer,
            Err(RealtimeError::AckTimedOut | RealtimeError::Closed)
        );
        let outcome = match answer {
            Ok(args) => read_ack(&args),
            Err(RealtimeError::NotConnected) => SendOutcome::NoSocket,
            Err(RealtimeError::AckTimedOut) => SendOutcome::Failed(timed_out()),
            Err(RealtimeError::Closed) => SendOutcome::Failed(no_connection()),
        };
        let refused = match &outcome {
            SendOutcome::Failed(error) => Some(error.code.as_str()),
            _ => None,
        };
        let encrypted = refused == Some("CHAT_ENCRYPTED");
        // Anything else leaves the draft, for the next try; a delivery drops it as the send
        // settles.
        if self.session_is(session) && (encrypted || refused == Some("DM_BLOCKED")) {
            self.dm_answered(&nonce, encrypted);
            let home = self.read(|state| state.thread_home(&conversation));
            if encrypted
                && let Conversation::DirectMessage { id } = home.as_ref().unwrap_or(&conversation)
            {
                self.dm_refused(id);
            }
        }
        self.write(|state, now| {
            if let Some(send) = state.sends.get_mut(&nonce) {
                send.unanswered |= unanswered;
                send.bound |= encrypted;
            }
            state.settle_send(&nonce, outcome, now);
        });
    }
}

#[cfg(test)]
#[path = "send_tests.rs"]
mod tests;

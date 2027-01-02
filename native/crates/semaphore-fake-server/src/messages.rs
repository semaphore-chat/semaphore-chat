//! Sending, pagination and reactions, over the in-memory message store.

use crate::scenario::sorted;
use crate::{Inner, lock};
use semaphore_wire::enums::{FileType, SpanType};
use semaphore_wire::types::{
    AttachmentDto, MessageDto, MessageReactionsDto, NewMessagePayloadDto, NewThreadReplyPayloadDto,
    ReactionDto, ReplyToPreviewDto, SpanDto, WebhookInfoDto,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// Where a send puts its message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SendTarget {
    Channel(String),
    DirectMessage(String),
    Thread(String),
}

impl SendTarget {
    fn matches(&self, other: &SendTarget) -> bool {
        self == other
    }
}

/// The parts of a create request the fake uses. Ids stay strings: the scenarios use
/// readable ids like `channel-13`, while the contract declares `format: uuid`.
#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct SendBody {
    #[serde(rename = "channelId", default)]
    pub channel_id: Option<String>,
    #[serde(rename = "directMessageGroupId", default)]
    pub direct_message_group_id: Option<String>,
    #[serde(default)]
    pub spans: Vec<SendSpan>,
    #[serde(default)]
    pub attachments: Vec<String>,
    #[serde(rename = "pendingAttachments", default)]
    pub pending_attachments: Option<i64>,
    #[serde(rename = "clientNonce", default)]
    pub client_nonce: Option<String>,
    #[serde(rename = "replyToId", default)]
    pub reply_to_id: Option<String>,
    #[serde(rename = "parentMessageId", default)]
    pub parent_message_id: Option<String>,
    /// An encrypted message, base64url. It comes with no spans.
    #[serde(default)]
    pub sealed: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct SendSpan {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(rename = "userId", default)]
    pub user_id: Option<String>,
    #[serde(rename = "specialKind", default)]
    pub special_kind: Option<String>,
    #[serde(rename = "communityId", default)]
    pub community_id: Option<String>,
    #[serde(rename = "channelId", default)]
    pub channel_id: Option<String>,
    #[serde(rename = "aliasId", default)]
    pub alias_id: Option<String>,
    #[serde(rename = "emojiId", default)]
    pub emoji_id: Option<String>,
    #[serde(default)]
    pub bold: Option<bool>,
    #[serde(default)]
    pub italic: Option<bool>,
    #[serde(default)]
    pub strikethrough: Option<bool>,
    #[serde(default)]
    pub code: Option<bool>,
}

/// A failed send, with the numbers an ack or a REST error needs.
#[derive(Clone, Debug)]
pub(crate) struct SendFailure {
    pub status: u16,
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub retry_after_ms: Option<u64>,
}

impl SendFailure {
    pub fn new(status: u16, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.to_owned(),
            message: message.into(),
            retryable: false,
            retry_after_ms: None,
        }
    }
}

/// Parse the query parameters shared by the message list endpoints.
pub(crate) fn page_params(
    query: &std::collections::HashMap<String, String>,
) -> Result<(usize, Option<String>, String), SendFailure> {
    let limit = match query.get("limit") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| SendFailure::new(400, "VALIDATION_FAILED", "limit must be an integer"))?,
        None => 50,
    };
    let limit = limit.min(100);
    let direction = match query.get("direction").map(String::as_str) {
        Some("newer" | "older") => query["direction"].clone(),
        Some(_) => {
            return Err(SendFailure::new(
                400,
                "VALIDATION_FAILED",
                "direction must be older or newer",
            ));
        }
        None => "older".to_owned(),
    };
    Ok((limit, query.get("continuationToken").cloned(), direction))
}

/// One page of top-level messages, newest first, as the real backend serves it.
pub(crate) fn page(
    messages: &[MessageDto],
    limit: usize,
    continuation_token: Option<&str>,
    direction: &str,
) -> (Vec<MessageDto>, Option<String>) {
    let ordered: Vec<&MessageDto> = messages
        .iter()
        .filter(|message| message.parent_message_id.is_none())
        .collect();
    if limit == 0 {
        return (Vec::new(), None);
    }
    if direction == "newer" {
        let start = match continuation_token {
            Some(token) => match ordered.iter().position(|message| message.id == token) {
                Some(index) => index + 1,
                None => return (Vec::new(), None),
            },
            None => 0,
        };
        let mut out: Vec<MessageDto> = ordered
            .iter()
            .skip(start)
            .take(limit)
            .map(|message| (*message).clone())
            .collect();
        let next = if out.len() == limit {
            out.last().map(|message| message.id.clone())
        } else {
            None
        };
        out.reverse();
        return (out, next);
    }

    let end = match continuation_token {
        Some(token) => match ordered.iter().position(|message| message.id == token) {
            Some(index) => index.checked_sub(1),
            None => None,
        },
        None => ordered.len().checked_sub(1),
    };
    let mut out = Vec::new();
    if let Some(mut index) = end {
        loop {
            out.push(ordered[index].clone());
            if out.len() == limit || index == 0 {
                break;
            }
            index -= 1;
        }
    }
    let next = if out.len() == limit {
        out.last().map(|message| message.id.clone())
    } else {
        None
    };
    (out, next)
}

/// Messages around one anchor, newest first: newer, the anchor, then older.
pub(crate) fn around(
    messages: &[MessageDto],
    message_id: &str,
    limit: usize,
) -> Option<(Vec<MessageDto>, Option<String>, Option<String>)> {
    let ordered: Vec<&MessageDto> = messages
        .iter()
        .filter(|message| message.parent_message_id.is_none())
        .collect();
    let index = ordered
        .iter()
        .position(|message| message.id == message_id)?;
    let half = limit.saturating_sub(1) / 2;
    let older: Vec<MessageDto> = ordered[..index]
        .iter()
        .rev()
        .take(half)
        .map(|message| (*message).clone())
        .collect();
    let newer: Vec<MessageDto> = ordered[index + 1..]
        .iter()
        .take(half)
        .map(|message| (*message).clone())
        .collect();
    let older_token = if older.len() == half {
        older.last().map(|message| message.id.clone())
    } else {
        None
    };
    let newer_token = if newer.len() == half {
        newer.last().map(|message| message.id.clone())
    } else {
        None
    };
    let mut out: Vec<MessageDto> = newer.into_iter().rev().collect();
    out.push(ordered[index].clone());
    out.extend(older);
    Some((out, older_token, newer_token))
}

fn span_type(kind: &str) -> SpanType {
    SpanType::Unknown(kind.to_owned())
}

pub(crate) fn span_from(send: &SendSpan) -> SpanDto {
    SpanDto {
        alias_id: send.alias_id.clone(),
        bold: send.bold,
        channel_id: send.channel_id.clone(),
        code: send.code,
        community_id: send.community_id.clone(),
        emoji_id: send.emoji_id.clone(),
        italic: send.italic,
        special_kind: send.special_kind.clone(),
        strikethrough: send.strikethrough,
        text: send.text.clone(),
        type_: span_type(&send.kind),
        user_id: send.user_id.clone(),
    }
}

fn attachment_from(data: &crate::Data, id: &str) -> AttachmentDto {
    if let Some(file) = data.files.get(id) {
        return AttachmentDto {
            file_type: file_type_for(&file.mime_type),
            filename: file.filename.clone(),
            has_thumbnail: file.has_thumbnail(),
            height: file.height,
            id: id.to_owned(),
            mime_type: file.mime_type.clone(),
            size: file.bytes.len() as i64,
            width: file.width,
        };
    }
    AttachmentDto {
        file_type: FileType::Document,
        filename: id.to_owned(),
        has_thumbnail: false,
        height: None,
        id: id.to_owned(),
        mime_type: "application/octet-stream".to_owned(),
        size: 0,
        width: None,
    }
}

fn reply_preview(message: &MessageDto) -> ReplyToPreviewDto {
    ReplyToPreviewDto {
        author_id: message.author_id.clone(),
        deleted_at: message.deleted_at,
        id: message.id.clone(),
        sent_at: message.sent_at,
        spans: message.spans.clone(),
        webhook: message.webhook.clone(),
    }
}

fn context_of(target: &SendTarget) -> (Option<&str>, Option<&str>, Option<&str>) {
    match target {
        SendTarget::Channel(id) => (Some(id), None, None),
        SendTarget::DirectMessage(id) => (None, Some(id), None),
        SendTarget::Thread(id) => (None, None, Some(id)),
    }
}

/// Create (or find, for a retried nonce) one message, then broadcast it.
///
/// Returns the message. The caller decides how to ack it.
pub(crate) fn send(
    inner: &Inner,
    author: &str,
    target: SendTarget,
    body: &SendBody,
    fault: Option<crate::SendFault>,
) -> Result<MessageDto, SendFailure> {
    if let Some(fault) = fault {
        let status = if fault.retryable { 429 } else { 400 };
        let mut failure = SendFailure::new(status, &fault.code, "Injected send failure");
        failure.retryable = fault.retryable;
        failure.retry_after_ms = fault.retry_after_ms;
        return Err(failure);
    }

    if body.spans.is_empty() && body.attachments.is_empty() {
        return Err(SendFailure::new(
            400,
            "VALIDATION_FAILED",
            "spans must not be empty",
        ));
    }
    let nonce = match body.client_nonce.as_deref() {
        Some(nonce) => {
            if uuid::Uuid::parse_str(nonce).is_err() {
                return Err(SendFailure::new(
                    400,
                    "VALIDATION_FAILED",
                    "clientNonce must be a UUID",
                ));
            }
            Some(nonce)
        }
        None => None,
    };

    if body.sealed.is_some() {
        crate::chat_rules::nothing_readable(!body.spans.is_empty(), false)
            .map_err(|r| SendFailure::new(r.status, r.code, r.message))?;
    }

    let author = author.to_owned();
    let now = inner.now();
    let _writes = lock(&inner.chat_writes);
    let mut data = lock(&inner.data);

    if let Some(nonce) = nonce
        && let Some(entry) = data.nonces.get(&(author.clone(), nonce.to_owned()))
    {
        return earlier_send(&data, entry, &target)
            .map_err(|r| SendFailure::new(r.status, r.code, r.message));
    }

    // A block comes before what the chat takes.
    let to_dm = match &target {
        SendTarget::Channel(_) => None,
        SendTarget::DirectMessage(id) => Some(id.clone()),
        SendTarget::Thread(id) => find_message(&data, id).and_then(|m| m.direct_message_group_id),
    };
    if to_dm.is_some_and(|dm| crate::e2ee::chat::dm_blocked(&data, &dm)) {
        let refused = crate::chat_rules::DM_BLOCKED;
        return Err(SendFailure::new(
            refused.status,
            refused.code,
            refused.message,
        ));
    }

    let message_id = inner.next_message_id();
    let (channel_id, dm_id, parent_id) = context_of(&target);

    let reply_to = match body.reply_to_id.as_deref() {
        Some(reply_id) => match find_message(&data, reply_id) {
            Some(parent) => Some(reply_preview(&parent)),
            None => {
                return Err(SendFailure::new(
                    404,
                    "QUOTE_NOT_FOUND",
                    "The message being replied to does not exist",
                ));
            }
        },
        None => None,
    };

    let thread_parent = match &target {
        SendTarget::Thread(parent_id) => match find_message(&data, parent_id) {
            Some(parent) => Some(parent),
            None => {
                return Err(SendFailure::new(
                    404,
                    "NOT_FOUND",
                    "The parent message does not exist",
                ));
            }
        },
        _ => None,
    };
    // A reply lives in its parent's context, like the real `toMessageDto`.
    let (channel_id, dm_id) = match &thread_parent {
        Some(parent) => (
            parent.channel_id.clone(),
            parent.direct_message_group_id.clone(),
        ),
        None => (channel_id.map(str::to_owned), dm_id.map(str::to_owned)),
    };
    if dm_id
        .as_deref()
        .is_some_and(|dm| crate::e2ee::chat::refuses_readable(inner, dm))
    {
        let refused = crate::chat_rules::CHAT_ENCRYPTED;
        return Err(SendFailure::new(
            refused.status,
            refused.code,
            refused.message,
        ));
    }

    let message = MessageDto {
        attachments: body
            .attachments
            .iter()
            .map(|id| attachment_from(&data, id))
            .collect(),
        author_id: Some(author.clone()),
        channel_id,
        client_nonce: nonce.map(str::to_owned),
        deleted_at: None,
        deleted_by: None,
        deleted_by_reason: None,
        direct_message_group_id: dm_id,
        edited_at: None,
        id: message_id.clone(),
        last_reply_at: None,
        link_previews: None,
        parent_message_id: parent_id.map(str::to_owned),
        pending_attachments: Some(body.pending_attachments.unwrap_or(0)),
        pinned: false,
        pinned_at: None,
        pinned_by: None,
        reactions: Vec::new(),
        reply_count: 0,
        reply_to,
        reply_to_id: body.reply_to_id.clone(),
        revision: None,
        sealed: None,
        sealed_reactions: Vec::new(),
        sent_at: now,
        spans: body.spans.iter().map(span_from).collect(),
        webhook: None,
    };

    let mut count_update = None;
    match &target {
        SendTarget::Channel(id) => {
            let messages = data.channel_messages.entry(id.clone()).or_default();
            messages.push(message.clone());
            sorted(messages);
        }
        SendTarget::DirectMessage(id) => {
            let messages = data.dm_messages.entry(id.clone()).or_default();
            messages.push(message.clone());
            sorted(messages);
        }
        SendTarget::Thread(parent_id) => {
            let replies = data.threads.entry(parent_id.clone()).or_default();
            replies.push(message.clone());
            sorted(replies);
            if let Some(parent) = find_message_mut(&mut data, parent_id) {
                parent.reply_count += 1;
                parent.last_reply_at = Some(now);
                // The parent's badge, as the backend's `announceReply` sends it after the reply.
                count_update = Some(serde_json::json!({
                    "parentMessageId": parent_id,
                    "replyCount": parent.reply_count,
                    "lastReplyAt": parent.last_reply_at,
                    "channelId": parent.channel_id,
                    "directMessageGroupId": parent.direct_message_group_id,
                }));
            }
        }
    }

    if let Some(nonce) = nonce {
        data.nonces.insert(
            (author, nonce.to_owned()),
            crate::NonceEntry {
                message_id: message_id.clone(),
                target: target.clone(),
            },
        );
    }

    let payload = match &target {
        SendTarget::Channel(_) | SendTarget::DirectMessage(_) => {
            let payload = NewMessagePayloadDto {
                message: message.clone(),
            };
            let event = match &target {
                SendTarget::Channel(_) => "newMessage",
                SendTarget::DirectMessage(_) => "newDirectMessage",
                SendTarget::Thread(_) => unreachable!(),
            };
            (
                event,
                serde_json::to_value(&payload).expect("a payload serializes"),
            )
        }
        SendTarget::Thread(parent_id) => {
            let payload = NewThreadReplyPayloadDto {
                parent_message_id: parent_id.clone(),
                reply: message.clone(),
            };
            (
                "newThreadReply",
                serde_json::to_value(&payload).expect("a payload serializes"),
            )
        }
    };
    // A DM goes to its members; a group the store doesn't know goes to every socket.
    let dm_members = match &target {
        SendTarget::DirectMessage(group) => crate::social::dm_member_ids(&data, group),
        _ => None,
    };
    let notifications = crate::social::notify_message(inner, &mut data, &message);
    drop(data);
    match dm_members {
        Some(members) => inner.emit_to_users(&members, payload.0, payload.1),
        None => inner.broadcast(payload.0, payload.1),
    }
    if let Some(count) = count_update {
        inner.broadcast("threadReplyCountUpdated", count);
    }
    crate::social::flush(inner, notifications);
    Ok(message)
}

/// The DM message this author's earlier send of `nonce` made, if any.
pub(crate) fn sent_before(
    inner: &Inner,
    author: &str,
    dm_id: &str,
    nonce: &str,
) -> Result<Option<MessageDto>, crate::e2ee::Refusal> {
    let data = lock(&inner.data);
    let Some(entry) = data.nonces.get(&(author.to_owned(), nonce.to_owned())) else {
        return Ok(None);
    };
    let target = SendTarget::DirectMessage(dm_id.to_owned());
    Ok(Some(earlier_send(&data, entry, &target)?))
}

/// What a repeat of a send gets, as `findSentMessage`: the message, unless it is gone or the
/// nonce was used somewhere else.
fn earlier_send(
    data: &crate::Data,
    entry: &crate::NonceEntry,
    target: &SendTarget,
) -> Result<MessageDto, crate::chat_rules::Refused> {
    use crate::chat_rules::refused;
    let gone = refused(410, "MESSAGE_DELETED", "This message has been deleted");
    let message = find_message(data, &entry.message_id).ok_or_else(|| gone.clone())?;
    if !entry.target.matches(target) {
        return Err(refused(
            409,
            "NONCE_CONFLICT",
            "This clientNonce was used for a different message",
        ));
    }
    if message.deleted_at.is_some() {
        return Err(gone);
    }
    Ok(message)
}

/// A quoted message must be in the same DM.
pub(crate) fn check_quote(
    inner: &Inner,
    dm_id: &str,
    reply_to: Option<&str>,
) -> Result<(), crate::e2ee::Refusal> {
    let Some(reply_to) = reply_to else {
        return Ok(());
    };
    match find_message(&lock(&inner.data), reply_to) {
        None => Err(crate::e2ee::Refusal::new(
            404,
            "QUOTE_NOT_FOUND",
            "The message being replied to does not exist",
        )),
        Some(quoted) if quoted.direct_message_group_id.as_deref() != Some(dm_id) => {
            Err(crate::e2ee::Refusal::new(
                403,
                "QUOTE_OTHER_CONTEXT",
                "Cannot quote a message from a different channel",
            ))
        }
        Some(_) => Ok(()),
    }
}

/// Store a checked sealed message under its own id and tell the DM's members. Its one span is
/// the stand-in, as `toMessageDto` gives it.
pub(crate) fn store_sealed(
    inner: &Inner,
    author: &str,
    dm_id: &str,
    id: &str,
    bytes: &[u8],
    reply_to_id: Option<String>,
) -> MessageDto {
    let stand_in = SendSpan {
        kind: "PLAINTEXT".into(),
        text: Some(crate::chat_rules::STAND_IN.to_owned()),
        ..SendSpan::default()
    };
    let mut data = lock(&inner.data);
    let reply_to = reply_to_id
        .as_deref()
        .and_then(|id| find_message(&data, id))
        .map(|quoted| reply_preview(&quoted));
    let message = MessageDto {
        attachments: Vec::new(),
        author_id: Some(author.to_owned()),
        channel_id: None,
        client_nonce: Some(id.to_owned()),
        deleted_at: None,
        deleted_by: None,
        deleted_by_reason: None,
        direct_message_group_id: Some(dm_id.to_owned()),
        edited_at: None,
        id: id.to_owned(),
        last_reply_at: None,
        link_previews: None,
        parent_message_id: None,
        pending_attachments: Some(0),
        pinned: false,
        pinned_at: None,
        pinned_by: None,
        reactions: Vec::new(),
        reply_count: 0,
        reply_to,
        reply_to_id,
        revision: Some(0),
        sealed: Some(semaphore_e2ee::base64url(bytes)),
        sealed_reactions: Vec::new(),
        sent_at: inner.now(),
        spans: vec![span_from(&stand_in)],
        webhook: None,
    };
    let messages = data.dm_messages.entry(dm_id.to_owned()).or_default();
    messages.push(message.clone());
    sorted(messages);
    data.nonces.insert(
        (author.to_owned(), id.to_owned()),
        crate::NonceEntry {
            message_id: id.to_owned(),
            target: SendTarget::DirectMessage(dm_id.to_owned()),
        },
    );
    let members = crate::social::dm_member_ids(&data, dm_id).unwrap_or_default();
    let notifications = crate::social::notify_message(inner, &mut data, &message);
    drop(data);
    let payload = serde_json::to_value(NewMessagePayloadDto {
        message: message.clone(),
    })
    .expect("a payload serializes");
    inner.emit_to_users(&members, "newDirectMessage", payload);
    crate::social::flush(inner, notifications);
    message
}

/// The checked next revision of a sealed message.
pub(crate) fn store_sealed_edit(
    inner: &Inner,
    id: &str,
    bytes: &[u8],
    revision: u32,
) -> Option<MessageDto> {
    let now = inner.now();
    let mut data = lock(&inner.data);
    let message = find_message_mut(&mut data, id)?;
    message.sealed = Some(semaphore_e2ee::base64url(bytes));
    message.revision = Some(i64::from(revision));
    message.edited_at = Some(now);
    Some(message.clone())
}

/// A channel message from someone other than the signed-in user, as if another client sent it. With
/// `broadcast` false nobody hears of it, which is what a client misses while disconnected: only a
/// resync finds it.
/// What a `post_as` message carries besides its text.
#[derive(Default)]
pub(crate) struct PostExtras {
    /// The message's spans as given, instead of the plain text (and any emoji or mention) built
    /// from `text`.
    pub spans: Vec<SendSpan>,
    /// A custom emoji after the text: its id and name.
    pub emoji: Option<(String, String)>,
    /// A link preview, as the server's unfurler would have made it.
    pub link_preview: Option<serde_json::Value>,
    /// A `@mention` of this user after the text, which notifies them.
    pub mention: Option<(String, String)>,
    /// Files it carries (a replay clip's, W4).
    pub attachments: Vec<AttachmentDto>,
    /// The webhook a post came through: its name and picture, with no author.
    pub webhook: Option<WebhookInfoDto>,
}

/// Where a `post_as` message goes.
pub(crate) enum PostTarget<'a> {
    Channel(&'a str),
    DirectMessage(&'a str),
    /// A reply in the thread of this parent message, as its author's socket send would make it.
    Thread(&'a str),
}

pub(crate) fn post_as(
    inner: &Inner,
    target: PostTarget<'_>,
    author_id: Option<&str>,
    text: &str,
    broadcast: bool,
    extras: PostExtras,
) -> Result<MessageDto, SendFailure> {
    let webhook = extras.webhook.clone();
    let spans = if !extras.spans.is_empty() {
        extras.spans.iter().map(span_from).collect()
    } else {
        let mut spans = vec![span_from(&SendSpan {
            kind: "PLAINTEXT".into(),
            text: Some(text.to_owned()),
            ..SendSpan::default()
        })];
        if let Some((id, name)) = &extras.emoji {
            spans.push(span_from(&SendSpan {
                kind: "EMOJI".into(),
                text: Some(format!(":{name}:")),
                emoji_id: Some(id.clone()),
                ..SendSpan::default()
            }));
        }
        if let Some((user_id, username)) = &extras.mention {
            spans.push(span_from(&SendSpan {
                kind: "USER_MENTION".into(),
                text: Some(format!("@{username}")),
                user_id: Some(user_id.clone()),
                ..SendSpan::default()
            }));
        }
        spans
    };
    let link_previews = extras
        .link_preview
        .and_then(|preview| serde_json::from_value(preview).ok())
        .map(|preview| vec![preview]);
    // A thread reply lives in its parent's context, as the socket's send makes it.
    let (channel_id, dm_id, parent_id) = match target {
        PostTarget::Channel(id) => (Some(id.to_owned()), None, None),
        PostTarget::DirectMessage(id) => (None, Some(id.to_owned()), None),
        PostTarget::Thread(parent) => {
            let found = find_message(&lock(&inner.data), parent).ok_or_else(|| {
                SendFailure::new(404, "NOT_FOUND", "The parent message does not exist")
            })?;
            (
                found.channel_id,
                found.direct_message_group_id,
                Some(parent.to_owned()),
            )
        }
    };
    let message = MessageDto {
        attachments: extras.attachments,
        author_id: author_id.map(str::to_owned),
        channel_id: channel_id.clone(),
        client_nonce: None,
        deleted_at: None,
        deleted_by: None,
        deleted_by_reason: None,
        direct_message_group_id: dm_id.clone(),
        edited_at: None,
        id: inner.next_message_id(),
        last_reply_at: None,
        link_previews,
        parent_message_id: parent_id.clone(),
        pending_attachments: Some(0),
        pinned: false,
        pinned_at: None,
        pinned_by: None,
        reactions: Vec::new(),
        reply_count: 0,
        reply_to: None,
        reply_to_id: None,
        revision: None,
        sealed: None,
        sealed_reactions: Vec::new(),
        sent_at: inner.now(),
        spans,
        webhook,
    };
    let mut count_update = None;
    let (notifications, dm_members) = {
        let mut data = lock(&inner.data);
        match &parent_id {
            Some(parent) => {
                let replies = data.threads.entry(parent.clone()).or_default();
                replies.push(message.clone());
                sorted(replies);
                if let Some(found) = find_message_mut(&mut data, parent) {
                    found.reply_count += 1;
                    found.last_reply_at = Some(message.sent_at);
                    // The parent's badge, as the backend's `announceReply` sends it after the reply.
                    count_update = Some(json!({
                        "parentMessageId": parent,
                        "replyCount": found.reply_count,
                        "lastReplyAt": found.last_reply_at,
                        "channelId": found.channel_id,
                        "directMessageGroupId": found.direct_message_group_id,
                    }));
                }
            }
            None => {
                let messages = match (&channel_id, &dm_id) {
                    (Some(channel), _) => data.channel_messages.entry(channel.clone()).or_default(),
                    (_, Some(group)) => data.dm_messages.entry(group.clone()).or_default(),
                    (None, None) => unreachable!("a post has a target"),
                };
                messages.push(message.clone());
                sorted(messages);
            }
        }
        let dm_members = dm_id
            .as_deref()
            .and_then(|group| crate::social::dm_member_ids(&data, group));
        // The notification is made whether or not anyone hears the message (a client that is
        // disconnected misses both).
        (
            crate::social::notify_message(inner, &mut data, &message),
            dm_members,
        )
    };
    if broadcast {
        if let Some(parent) = &parent_id {
            let payload = serde_json::to_value(NewThreadReplyPayloadDto {
                parent_message_id: parent.clone(),
                reply: message.clone(),
            })
            .expect("a payload serializes");
            inner.broadcast("newThreadReply", payload);
            if let Some(count) = count_update {
                inner.broadcast("threadReplyCountUpdated", count);
            }
        } else {
            let payload = serde_json::to_value(NewMessagePayloadDto {
                message: message.clone(),
            })
            .expect("a payload serializes");
            match (dm_id.is_some(), dm_members) {
                (false, _) => inner.broadcast("newMessage", payload),
                (true, Some(members)) => inner.emit_to_users(&members, "newDirectMessage", payload),
                (true, None) => inner.broadcast("newDirectMessage", payload),
            }
        }
        crate::social::flush(inner, notifications);
    }
    Ok(message)
}

/// The backend's `FileUploadService::getFileTypeFromMimeType`, rule for rule.
pub(crate) fn file_type_for(mime: &str) -> FileType {
    const DOCUMENT_PREFIXES: [&str; 8] = [
        "application/pdf",
        "application/msword",
        "application/vnd.openxmlformats-officedocument.wordprocessingml",
        "application/vnd.ms-excel",
        "application/vnd.openxmlformats-officedocument.spreadsheetml",
        "application/vnd.ms-powerpoint",
        "application/vnd.openxmlformats-officedocument.presentationml",
        "text/",
    ];
    if mime.starts_with("image/") {
        FileType::Image
    } else if mime.starts_with("video/") {
        FileType::Video
    } else if mime.starts_with("audio/") {
        FileType::Audio
    } else if DOCUMENT_PREFIXES
        .iter()
        .any(|prefix| mime.starts_with(prefix))
    {
        FileType::Document
    } else {
        FileType::Other
    }
}

/// Adds an uploaded file to a message, or with none just releases a pending slot, and broadcasts
/// the message as `updateMessage`. `None` if the message or the file isn't there.
pub(crate) fn add_attachment(
    inner: &Inner,
    message_id: &str,
    file_id: Option<&str>,
) -> Option<MessageDto> {
    let mut data = lock(&inner.data);
    let attachment = match file_id {
        Some(file_id) => {
            // `MessagesService.addAttachment` points the file at the message, which is how the
            // file routes decide who may download it.
            let file = data.files.get_mut(file_id)?;
            file.message_id = Some(message_id.to_owned());
            Some(AttachmentDto {
                file_type: file_type_for(&file.mime_type),
                filename: file.filename.clone(),
                has_thumbnail: file.has_thumbnail(),
                height: file.height,
                id: file_id.to_owned(),
                mime_type: file.mime_type.clone(),
                size: file.bytes.len() as i64,
                width: file.width,
            })
        }
        None => None,
    };
    let message = find_message_mut(&mut data, message_id)?;
    if let Some(attachment) = attachment {
        message.attachments.push(attachment);
    }
    message.pending_attachments = Some(message.pending_attachments.unwrap_or(0).saturating_sub(1));
    let message = message.clone();
    drop(data);
    inner.broadcast("updateMessage", serde_json::json!({ "message": message }));
    Some(message)
}

/// Custom emoji used by any message in a community's channels, as `CustomEmojiDto`s.
pub(crate) fn emojis_in_use(inner: &Inner, community_id: &str) -> Vec<serde_json::Value> {
    let channels: Vec<String> = inner
        .scenario
        .communities
        .iter()
        .filter(|community| community.id == community_id)
        .flat_map(|community| community.channels.iter().map(|channel| channel.id.clone()))
        .collect();
    let data = lock(&inner.data);
    let mut seen = std::collections::BTreeMap::new();
    // One every community has, so a test can post it without a scenario that uses it.
    // A UUID where the scenario's ids are (`entity_uuid`), as the contract types an emoji id.
    let party = if inner.scenario.uuid_message_ids {
        crate::scenario::entity_uuid("emoji-party")
    } else {
        "emoji-party".to_owned()
    };
    seen.insert(party, "party".to_owned());
    for channel in &channels {
        for message in data.channel_messages.get(channel).into_iter().flatten() {
            for span in &message.spans {
                if let (Some(id), Some(text)) = (&span.emoji_id, &span.text) {
                    let name = text.trim_matches(':').to_owned();
                    seen.entry(id.clone()).or_insert(name);
                }
            }
        }
    }
    seen.into_iter()
        .map(|(id, name)| {
            serde_json::json!({
                "id": id, "name": name, "fileId": id, "communityId": community_id,
                "createdAt": inner.scenario.epoch, "createdBy": null,
            })
        })
        .collect()
}

pub(crate) fn find_message(data: &crate::Data, id: &str) -> Option<MessageDto> {
    data.channel_messages
        .values()
        .chain(data.dm_messages.values())
        .chain(data.threads.values())
        .flatten()
        .find(|message| message.id == id)
        .cloned()
}

pub(crate) fn find_message_mut<'a>(
    data: &'a mut crate::Data,
    id: &str,
) -> Option<&'a mut MessageDto> {
    data.channel_messages
        .values_mut()
        .chain(data.dm_messages.values_mut())
        .chain(data.threads.values_mut())
        .flatten()
        .find(|message| message.id == id)
}

/// Find the message store a reaction endpoint applies to.
pub(crate) fn message_map<'a>(
    data: &'a mut crate::Data,
    id: &str,
) -> Option<&'a mut Vec<MessageDto>> {
    for map in [
        &mut data.channel_messages,
        &mut data.dm_messages,
        &mut data.threads,
    ] {
        for messages in map.values_mut() {
            if messages.iter().any(|message| message.id == id) {
                return Some(messages);
            }
        }
    }
    None
}

/// Add `me` to a message's reaction, returning the DTO the REST route sends.
/// Whether a message is in a DM, which takes no custom emoji reactions (`validateCustomReaction`).
pub(crate) fn is_direct_message(inner: &Inner, id: &str) -> bool {
    let mut data = lock(&inner.data);
    message_map(&mut data, id)
        .and_then(|messages| messages.iter().find(|message| message.id == id))
        .is_some_and(|message| message.channel_id.is_none())
}

pub(crate) fn add_reaction(inner: &Inner, id: &str, emoji: &str) -> Option<MessageReactionsDto> {
    let author = inner.scenario.me.id.clone();
    let mut data = lock(&inner.data);
    let messages = message_map(&mut data, id)?;
    let message = messages.iter_mut().find(|message| message.id == id)?;
    match message
        .reactions
        .iter_mut()
        .find(|reaction| reaction.emoji == emoji)
    {
        Some(reaction) => {
            if !reaction.user_ids.contains(&author) {
                reaction.user_ids.push(author);
            }
        }
        None => message.reactions.push(ReactionDto {
            emoji: emoji.to_owned(),
            user_ids: vec![author],
        }),
    }
    Some(reactions_dto(message))
}

pub(crate) fn remove_reaction(inner: &Inner, id: &str, emoji: &str) -> Option<MessageReactionsDto> {
    let author = inner.scenario.me.id.clone();
    let mut data = lock(&inner.data);
    let messages = message_map(&mut data, id)?;
    let message = messages.iter_mut().find(|message| message.id == id)?;
    if let Some(reaction) = message
        .reactions
        .iter_mut()
        .find(|reaction| reaction.emoji == emoji)
    {
        reaction.user_ids.retain(|user| user != &author);
    }
    message
        .reactions
        .retain(|reaction| !reaction.user_ids.is_empty());
    Some(reactions_dto(message))
}

fn reactions_dto(message: &MessageDto) -> MessageReactionsDto {
    MessageReactionsDto {
        channel_id: message.channel_id.clone(),
        deleted_at: message.deleted_at,
        direct_message_group_id: message.direct_message_group_id.clone(),
        id: message.id.clone(),
        parent_message_id: message.parent_message_id.clone(),
        reactions: message.reactions.clone(),
    }
}

/// The scenario's unread counts, plus anything `markAsRead` cleared. With some unread, the last
/// read message is the one before them, as the backend's read receipt says.
pub(crate) fn unread_counts(inner: &Inner) -> Value {
    let data = lock(&inner.data);
    let counts: Vec<Value> = data
        .unread
        .iter()
        .map(|(context, (unread, mentions))| {
            let mut body = json!({
                "unreadCount": unread,
                "mentionCount": mentions,
            });
            let messages = data
                .channel_messages
                .get(context)
                .or_else(|| data.dm_messages.get(context));
            if let Some(messages) = messages
                && *unread > 0
            {
                let mut ordered: Vec<_> = messages.iter().collect();
                ordered.sort_by_key(|message| message.sent_at);
                let read = ordered.len().checked_sub(*unread as usize + 1);
                if let Some(last_read) = read.and_then(|index| ordered.get(index)) {
                    body["lastReadMessageId"] = Value::from(last_read.id.clone());
                }
            }
            if inner.scenario.dm_ids.contains(context) {
                body["directMessageGroupId"] = Value::from(context.clone());
                body["mentionCount"] = Value::from(crate::social::dm_mention_count(
                    &data,
                    &inner.scenario.me.id,
                    context,
                ));
            } else {
                body["channelId"] = Value::from(context.clone());
            }
            body
        })
        .collect();
    Value::Array(counts)
}

pub(crate) fn mark_read(
    inner: &Inner,
    user: &str,
    channel_id: Option<&str>,
    dm_id: Option<&str>,
    last_read_message_id: &str,
) -> Value {
    let now = inner.now();
    let context = channel_id.or(dm_id);
    {
        let mut data = lock(&inner.data);
        if let Some(context) = context {
            if let Some(counts) = data.unread.get_mut(context) {
                *counts = (0, 0);
            }
            // The watermark the readers routes compare with: `markAsRead` stamps the caller's
            // receipt, as the backend's does (a script may sign in as anyone, `sign_in_as`).
            data.receipts
                .insert((context.to_owned(), user.to_owned()), now);
        }
    }
    let mut body = json!({
        "id": inner.next_receipt_id(),
        "userId": user,
        "channelId": channel_id,
        "directMessageGroupId": dm_id,
        "lastReadMessageId": last_read_message_id,
        "lastReadAt": now,
    });
    if channel_id.is_none() && dm_id.is_none() {
        body["channelId"] = Value::Null;
        body["directMessageGroupId"] = Value::Null;
    }
    body
}

/// Voice presence for one channel, with `me`'s changes applied.
pub(crate) fn voice_presence(inner: &Inner, channel_id: &str) -> Value {
    let data = lock(&inner.data);
    let users = data.voice.get(channel_id).cloned().unwrap_or_default();
    json!({
        "channelId": channel_id,
        "users": users,
        "count": users.len(),
    })
}

pub(crate) fn voice_join(inner: &Inner, channel_id: &str) -> Value {
    voice_join_as(inner, channel_id, &inner.scenario.me.clone())
}

/// W9 (`voice_join_as`): `me`'s join into a channel's presence, with the same events to the same
/// people as the signed-in user's own join. A test's second client.
pub(crate) fn voice_join_as(
    inner: &Inner,
    channel_id: &str,
    me: &semaphore_wire::types::UserEntity,
) -> Value {
    let now = inner.now();
    // A server mute outlives the call: the next join lists them muted (W4).
    let server_muted = crate::calls::is_server_muted(inner, channel_id, &me.id);
    let joined = {
        let mut data = lock(&inner.data);
        let users = data.voice.entry(channel_id.to_owned()).or_default();
        match users.iter_mut().find(|user| user.id == me.id) {
            Some(user) => {
                user.joined_at = now;
                None
            }
            None => {
                let user = semaphore_wire::VoicePresenceUserDto {
                    avatar_url: me.avatar_url.clone(),
                    display_name: me.display_name.clone(),
                    id: me.id.clone(),
                    is_deafened: false,
                    is_server_muted: server_muted,
                    joined_at: now,
                    records_voices: Some(false),
                    voice_in_replays: Some(false),
                    username: me.username.clone(),
                };
                users.push(user.clone());
                Some(user)
            }
        }
    };
    // As the backend's `handleWebhookChannelParticipantJoined`: a new participant is announced to
    // the channel, and a standing server mute is announced again in an update so the client
    // learns its own mute; one already listed only has its presence refreshed.
    if let Some(user) = joined {
        let audience = crate::admin::audience_of(inner, channel_id);
        inner.emit_to_users(
            &audience,
            "voiceChannelUserJoined",
            serde_json::json!({ "channelId": channel_id, "user": user }),
        );
        if server_muted {
            inner.emit_to_users(
                &audience,
                "voiceChannelUserUpdated",
                serde_json::json!({ "channelId": channel_id, "userId": me.id, "user": user }),
            );
        }
    }
    presence_result(channel_id, "Joined voice channel")
}

pub(crate) fn voice_leave(inner: &Inner, channel_id: &str) -> Value {
    voice_leave_as(inner, channel_id, &inner.scenario.me.id.clone())
}

/// W9 (`voice_leave_as`): `user_id`'s leave, as the signed-in user's own.
pub(crate) fn voice_leave_as(inner: &Inner, channel_id: &str, user_id: &str) -> Value {
    // `VoicePresenceService.leaveVoiceChannel`: a user not listed left silently; one listed is
    // removed and `voiceChannelUserLeft` goes to the channel.
    let left = {
        let mut data = lock(&inner.data);
        data.voice.get_mut(channel_id).and_then(|users| {
            let index = users.iter().position(|user| user.id == user_id)?;
            Some(users.remove(index))
        })
    };
    if let Some(user) = left {
        inner.emit_to_users(
            &crate::admin::audience_of(inner, channel_id),
            "voiceChannelUserLeft",
            serde_json::json!({
                "channelId": channel_id,
                "userId": user_id,
                "user": user,
            }),
        );
    }
    presence_result(channel_id, "Left voice channel")
}

pub(crate) fn voice_refresh(_inner: &Inner, channel_id: &str) -> Value {
    presence_result(channel_id, "Presence refreshed")
}

pub(crate) fn voice_deafen(inner: &Inner, channel_id: &str, deafened: bool) -> Value {
    // `VoicePresenceService.updateDeafenState`: a user not listed changes nothing and sends no
    // event; one listed is updated and `voiceChannelUserUpdated` goes to the channel.
    let updated = {
        let mut data = lock(&inner.data);
        data.voice
            .get_mut(channel_id)
            .and_then(|users| {
                users
                    .iter_mut()
                    .find(|user| user.id == inner.scenario.me.id)
            })
            .map(|user| {
                user.is_deafened = deafened;
                user.clone()
            })
    };
    if let Some(user) = updated {
        inner.emit_to_users(
            &crate::admin::audience_of(inner, channel_id),
            "voiceChannelUserUpdated",
            serde_json::json!({
                "channelId": channel_id,
                "userId": inner.scenario.me.id,
                "user": user,
            }),
        );
    }
    presence_result(channel_id, "Deafen state updated")
}

fn presence_result(channel_id: &str, message: &str) -> Value {
    json!({
        "success": true,
        "message": message,
        "channelId": channel_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_types_follow_the_backend() {
        for (mime, expected) in [
            ("image/png", FileType::Image),
            ("video/webm", FileType::Video),
            ("audio/ogg", FileType::Audio),
            ("text/plain", FileType::Document),
            ("application/pdf", FileType::Document),
            ("application/zip", FileType::Other),
            ("application/octet-stream", FileType::Other),
            ("application/json", FileType::Other),
        ] {
            assert_eq!(file_type_for(mime), expected, "{mime}");
        }
    }
}

//! The one way out for what a person writes. Every new message and every edit is posted here and
//! nowhere else, and each post takes a [`Leave`]: from the encryption rules, or because
//! encryption is off here and nothing is kept, or because it is no chat of two. Anything else
//! that goes into a DM asks [`Core::guard_dm`] first (`e2ee/chat/way.rs`).
//!
//! Which leave a write gets is decided in `e2ee/chat/way.rs`, and for one that goes through the
//! rules in `e2ee/chat/gate.rs`, at the moment it leaves.

use std::future::{Future, poll_fn, ready};
use std::pin::Pin;
use std::task::Poll;

use semaphore_e2ee::rules::Release;
use semaphore_wire::types as wire;
use serde_json::Value;

use crate::backend::BackendError;
use crate::client::{Services, State};
use crate::e2ee::chat::gate::Held;
use crate::e2ee::chat::way::Need;
use crate::model::Conversation;
use crate::realtime::RealtimeError;
use crate::send::SEND_ACK_TIMEOUT_MS;

pub(crate) type Pending<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// A request on its way, and what the server says to it.
pub(crate) type Posted<T> = Result<Pending<T>, WrongKind>;

/// Leave to post one message. Only this file makes one.
pub(crate) struct Leave {
    message: String,
    sealed: bool,
}

/// What was about to be posted is not what the leave is for.
#[derive(Debug)]
pub(crate) struct WrongKind;

impl Leave {
    fn readable(id: &str) -> Self {
        Self {
            message: id.to_owned(),
            sealed: false,
        }
    }

    /// A channel's message: channels are not encrypted. `None` where `home` is no channel, and
    /// for a message that was to go encrypted.
    pub(crate) fn channel(home: &Conversation, id: &str, bound: bool) -> Option<Self> {
        (matches!(home, Conversation::Channel { .. }) && !bound).then(|| Self::readable(id))
    }

    /// A group's: groups are not encrypted. `None` for a chat this device holds as one of two,
    /// whatever the server calls it, and for a message that was to go encrypted.
    pub(crate) fn group(held: &Held, id: &str, bound: bool) -> Option<Self> {
        (!held.held && !bound).then(|| Self::readable(id))
    }

    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

impl From<Release> for Leave {
    fn from(release: Release) -> Self {
        Self {
            message: release.message().to_owned(),
            sealed: release.key().is_some(),
        }
    }
}

impl State {
    /// Leave to write a readable message without the rules: only with encryption off here and
    /// nothing kept, and never for a message that was to go encrypted.
    pub(crate) fn off_leave(&self, id: &str, bound: bool) -> Option<Leave> {
        (self.e2ee.need() == Need::None && !bound).then(|| Leave::readable(id))
    }
}

/// The request as far as its first poll takes it: a socket event is then on its way. Nothing is
/// awaited before that poll, and nothing of it after.
async fn started<T: Send + 'static>(mut request: Pending<T>) -> Pending<T> {
    let first = poll_fn(|context| Poll::Ready(request.as_mut().poll(context))).await;
    match first {
        Poll::Ready(answer) => Box::pin(ready(answer)),
        Poll::Pending => request,
    }
}

/// A new message, on the socket: `payload` from `send::wire_send`, with the leave's id as its
/// nonce.
pub(crate) async fn post(
    services: &Services,
    leave: Leave,
    event: &'static str,
    payload: Value,
) -> Posted<Result<Vec<Value>, RealtimeError>> {
    if leave.sealed || payload["clientNonce"] != leave.message.as_str() {
        return Err(WrongKind);
    }
    let realtime = services.realtime.clone();
    Ok(started(Box::pin(async move {
        realtime
            .emit_with_ack(event.to_owned(), payload, SEND_ACK_TIMEOUT_MS)
            .await
    }))
    .await)
}

/// An edit of `message`. `id` is what the leave was asked for: the message itself, or for one
/// that went through the rules, that of this try.
pub(crate) async fn edit(
    services: &Services,
    leave: Leave,
    id: &str,
    message: String,
    body: wire::UpdateMessageDto,
) -> Posted<Result<wire::MessageDto, BackendError>> {
    if leave.sealed || leave.message() != id || body.sealed.is_some() {
        return Err(WrongKind);
    }
    let backend = services.backend.clone();
    Ok(started(Box::pin(async move {
        backend.messages_controller_update(message, body).await
    }))
    .await)
}

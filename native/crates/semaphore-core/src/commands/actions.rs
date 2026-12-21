//! Acting on a message: edit, delete, pin and react, and the reads that go with them (pins, who
//! reacted, what this user may moderate). Unit W1-core part A.
//!
//! From the web's `useMessageActions`, `useMessagePermissions` and `PinnedMessagesPanel`, with two
//! differences, both decided for W1 (`docs/parity-plan.md`, "W1 defaults"):
//!
//! - An edit keeps every span's formatting and target. The web's re-parses the edited text and
//!   sends only some span fields, so bold, italic, strike, code, `#channel` and alias mentions
//!   don't survive an edit there. Here mentions travel as id-carrying ranges of the draft
//!   ([`Core::edit_draft`]) and every flag is sent.
//! - A moderator deleting someone else's message removes it (the moderation endpoint), so
//!   moderators keep its text and reason. The author's own delete is a hard delete, as on the web.
//!
//! Edits, pins and reactions show at once and go back if the server refuses. Whatever the server
//! sends last wins: a response, or an event that arrived meanwhile, replaces the local guess.

use crate::cache::keys;
use crate::client::{Core, State, user_view};
use crate::model::{
    ChannelModeration, ChannelModerationView, Conversation, LoadState, MentionKind, MessageDraft,
    PinnedList, PinnedRow, ReactionUsers, UserView, ViewKey,
};
use crate::platform::CoreError;
use crate::resync::unavailable;
use crate::send::{is_optimistic_id, span_json};
use crate::store::{Row, StoredMessage, channel_ref, project, span_input};
use crate::text::{draft_to_spans_with, spans_to_text};
use semaphore_wire::enums::{InstanceRole, MessageRemoval, RbacAction};
use semaphore_wire::types::{self as wire, MessageDto};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

/// How many reactors a tooltip names: the web's `ReactionTooltip`.
pub const REACTION_USERS_SHOWN: usize = 15;
/// How many reaction tooltips are told when their users change.
const WATCHED_REACTIONS: usize = 16;

/// The newest edit of a message on its way: what the server last agreed the message was, and
/// the fields core showed instead.
#[derive(Debug, Clone)]
pub(crate) struct PendingEdit {
    /// Which edit this is: a second edit before the first answers replaces the entry, and the
    /// first's answer then only updates `original`.
    change: u64,
    original: MessageDto,
    shown: Value,
}

/// What the server last confirmed about a message's pin, while commands of mine are unfinished.
#[derive(Debug, Clone)]
struct ConfirmedPin {
    pinned: bool,
    pinned_by: Option<String>,
    pinned_at: Option<jiff::Timestamp>,
}

impl ConfirmedPin {
    fn of(dto: &MessageDto) -> Self {
        Self {
            pinned: dto.pinned,
            pinned_by: dto.pinned_by.clone(),
            pinned_at: dto.pinned_at,
        }
    }

    fn wish(pinned: bool, me: &str, at: jiff::Timestamp) -> Self {
        Self {
            pinned,
            pinned_by: pinned.then(|| me.to_owned()),
            pinned_at: pinned.then_some(at),
        }
    }
}

fn apply_pin(dto: &mut MessageDto, pin: &ConfirmedPin) {
    dto.pinned = pin.pinned;
    dto.pinned_by = pin.pinned_by.clone();
    dto.pinned_at = pin.pinned_at;
}

/// A pin or unpin on its way.
#[derive(Debug)]
struct PendingPinCommand {
    change: u64,
    pinned: bool,
    /// My own event for this command arrived since it was sent.
    heard: bool,
    /// It has its turn and its request is out.
    sent: bool,
}

#[derive(Debug)]
struct PendingPin {
    /// What the server last confirmed: events from anyone, and my own finished calls.
    confirmed: ConfirmedPin,
    /// Unfinished commands, in call order.
    commands: Vec<PendingPinCommand>,
}

/// A reaction on its way, by message id and emoji.
#[derive(Debug)]
struct PendingReactionCommand {
    change: u64,
    add: bool,
    sent: bool,
}

#[derive(Debug)]
struct PendingReaction {
    /// Whether I had reacted with this emoji as last confirmed, events included: where a failed
    /// request goes back to, so one that timed out after the server applied it stays.
    confirmed: bool,
    /// Unfinished commands for this emoji, in call order.
    commands: Vec<PendingReactionCommand>,
}

type TurnQueue = Arc<tokio::sync::Mutex<()>>;
type TurnQueues = HashMap<String, Weak<tokio::sync::Mutex<()>>>;

fn turn_queue(queues: &mut TurnQueues, message_id: &str) -> TurnQueue {
    forget_unused_queues(queues);
    if let Some(queue) = queues.get(message_id).and_then(Weak::upgrade) {
        return queue;
    }
    let queue = Arc::new(tokio::sync::Mutex::new(()));
    queues.insert(message_id.to_owned(), Arc::downgrade(&queue));
    queue
}

fn forget_unused_queues(queues: &mut TurnQueues) {
    queues.retain(|_, queue| queue.strong_count() > 0);
}

/// Cleans up after a pin/unpin command whose future was dropped, and releases its turn.
struct PinTurn {
    core: Core,
    message_id: String,
    change: u64,
    epoch: u64,
    queue: Option<TurnQueue>,
    locked: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl PinTurn {
    fn new(core: Core, message_id: String, change: u64, epoch: u64, queue: TurnQueue) -> Self {
        Self {
            core,
            message_id,
            change,
            epoch,
            queue: Some(queue),
            locked: None,
        }
    }

    async fn lock(&mut self) {
        if let Some(queue) = self.queue.take() {
            self.locked = Some(queue.lock_owned().await);
        }
    }
}

impl Drop for PinTurn {
    fn drop(&mut self) {
        self.core.write(|state, _| {
            if state.session_epoch != self.epoch {
                return;
            }
            state
                .actions
                .remove_pin_command(&self.message_id, self.change);
        });
        self.locked = None;
        self.queue = None;
        self.core.write(|state, _| {
            if state.session_epoch != self.epoch {
                return;
            }
            forget_unused_queues(&mut state.actions.pin_queues);
        });
    }
}

/// Cleans up after a reaction command whose future was dropped, and releases its turn.
struct ReactionTurn {
    core: Core,
    message_id: String,
    emoji: String,
    change: u64,
    epoch: u64,
    queue: Option<TurnQueue>,
    locked: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl ReactionTurn {
    fn new(
        core: Core,
        message_id: String,
        emoji: String,
        change: u64,
        epoch: u64,
        queue: TurnQueue,
    ) -> Self {
        Self {
            core,
            message_id,
            emoji,
            change,
            epoch,
            queue: Some(queue),
            locked: None,
        }
    }

    async fn lock(&mut self) {
        if let Some(queue) = self.queue.take() {
            self.locked = Some(queue.lock_owned().await);
        }
    }
}

impl Drop for ReactionTurn {
    fn drop(&mut self) {
        self.core.write(|state, _| {
            if state.session_epoch != self.epoch {
                return;
            }
            state
                .actions
                .remove_reaction_command(&self.message_id, &self.emoji, self.change);
        });
        self.locked = None;
        self.queue = None;
        self.core.write(|state, _| {
            if state.session_epoch != self.epoch {
                return;
            }
            forget_unused_queues(&mut state.actions.reaction_queues);
        });
    }
}

/// What these commands keep between calls. Forgotten at sign-out.
#[derive(Debug, Default)]
pub(crate) struct ActionsState {
    /// By message id, the newest edit. A row here shows `edit_pending`.
    pub pending_edits: HashMap<String, PendingEdit>,
    pending_pins: HashMap<String, PendingPin>,
    pin_queues: TurnQueues,
    pending_reactions: HashMap<(String, String), PendingReaction>,
    reaction_queues: TurnQueues,
    /// Counts reaction events per message while a reaction command of mine is unfinished.
    reaction_events: HashMap<String, u64>,
    /// The reaction tooltips read lately, by message id and emoji, newest last.
    watched_reactions: Vec<(String, String)>,
}

impl ActionsState {
    fn remove_pin_command(&mut self, message_id: &str, change: u64) {
        let Some(pending) = self.pending_pins.get_mut(message_id) else {
            return;
        };
        pending.commands.retain(|command| command.change != change);
        let empty = pending.commands.is_empty();
        if empty {
            self.pending_pins.remove(message_id);
        }
    }

    fn remove_reaction_command(&mut self, message_id: &str, emoji: &str, change: u64) {
        let key = (message_id.to_owned(), emoji.to_owned());
        let Some(pending) = self.pending_reactions.get_mut(&key) else {
            return;
        };
        pending.commands.retain(|command| command.change != change);
        let empty = pending.commands.is_empty();
        if empty {
            self.pending_reactions.remove(&key);
            if !self
                .pending_reactions
                .keys()
                .any(|(id, _)| id == message_id)
            {
                self.reaction_events.remove(message_id);
            }
        }
    }

    fn reaction_wishes(&self, message_id: &str) -> Vec<(String, bool)> {
        self.pending_reactions
            .iter()
            .filter(|((id, _), _)| id == message_id)
            .filter_map(|((_, emoji), pending)| {
                pending
                    .commands
                    .last()
                    .map(|command| (emoji.clone(), command.add))
            })
            .collect()
    }
}

fn set_reaction_membership(dto: &mut MessageDto, me: &str, emoji: &str, mine: bool) {
    match dto
        .reactions
        .iter_mut()
        .find(|reaction| reaction.emoji == emoji)
    {
        Some(reaction) => {
            reaction.user_ids.retain(|id| id != me);
            if mine {
                reaction.user_ids.push(me.to_owned());
            }
        }
        None if mine => dto.reactions.push(wire::ReactionDto {
            emoji: emoji.to_owned(),
            user_ids: vec![me.to_owned()],
        }),
        None => {}
    }
    dto.reactions
        .retain(|reaction| !reaction.user_ids.is_empty());
}

fn has_my_reaction(reactions: &[wire::ReactionDto], emoji: &str, me: &str) -> bool {
    reactions
        .iter()
        .any(|reaction| reaction.emoji == emoji && reaction.user_ids.iter().any(|id| id == me))
}

fn failed(message: impl Into<String>) -> CoreError {
    CoreError::Failed {
        message: message.into(),
    }
}

fn timestamp(now_ms: u64) -> jiff::Timestamp {
    jiff::Timestamp::from_millisecond(now_ms as i64).unwrap_or(jiff::Timestamp::UNIX_EPOCH)
}

/// A pinned message as a message: the same fields, plus an author the message doesn't carry.
fn pinned_message(pinned: &wire::PinnedMessageDto) -> Option<MessageDto> {
    serde_json::to_value(pinned)
        .ok()
        .and_then(|value| serde_json::from_value(value).ok())
}

/// The fields an edit writes: what a refused edit puts back, and what must still be as core
/// showed it for that to happen. Anything else on the row (reactions, replies, previews) may change
/// meanwhile without stopping it.
fn edit_fields(dto: &MessageDto) -> Value {
    serde_json::json!([dto.spans, dto.edited_at, dto.attachments])
}

fn copy_edit_fields(from: &MessageDto, to: &mut MessageDto) {
    to.spans = from.spans.clone();
    to.edited_at = from.edited_at;
    to.attachments = from.attachments.clone();
}

/// The conversation a message belongs to, for looking up its community's emoji.
fn message_conversation(dto: &MessageDto) -> Option<Conversation> {
    // A thread reply carries its channel: that needs no parent, which may not be loaded.
    if let Some(id) = &dto.channel_id {
        return Some(Conversation::Channel { id: id.clone() });
    }
    if let Some(parent_message_id) = &dto.parent_message_id {
        return Some(Conversation::Thread {
            parent_message_id: parent_message_id.clone(),
        });
    }
    dto.direct_message_group_id
        .clone()
        .map(|id| Conversation::DirectMessage { id })
}

fn draft_kind(kind: &str) -> Option<MentionKind> {
    Some(match kind {
        "USER_MENTION" => MentionKind::User,
        "SPECIAL_MENTION" => MentionKind::Special,
        "ALIAS_MENTION" => MentionKind::Alias,
        "CHANNEL_MENTION" => MentionKind::Channel,
        "COMMUNITY_MENTION" => MentionKind::Community,
        "EMOJI" => MentionKind::Emoji,
        _ => return None,
    })
}

impl State {
    /// A message as loaded anywhere: a window, or a channel's pins.
    pub(crate) fn find_message(&self, id: &str) -> Option<MessageDto> {
        self.windows
            .values()
            .find_map(|window| window.find(id))
            .map(|message| message.dto.clone())
            .or_else(|| {
                self.cache.keys_with_op(keys::PINS).iter().find_map(|key| {
                    self.cache
                        .pins(key)?
                        .iter()
                        .find(|pinned| pinned.id == id)
                        .and_then(pinned_message)
                })
            })
    }

    /// Changes a message wherever it's loaded, its channel's cached pins included.
    pub(crate) fn edit_everywhere(&mut self, id: &str, change: impl Fn(&mut MessageDto)) {
        for window in self.windows.values_mut() {
            if window.edit(id, &change) {
                window.note_update(id, None);
            }
        }
        self.edit_pins(id, &change);
        if let Some(dto) = self.find_message(id) {
            self.w2_dm_message_changed(&dto);
        }
    }

    /// Replaces a message wherever it's loaded, with what the server sent.
    pub(crate) fn replace_everywhere(&mut self, dto: &MessageDto) {
        for window in self.windows.values_mut() {
            window.note_update(&dto.id, Some(dto.clone()));
            window.update(dto.clone(), None);
        }
        self.edit_pins(&dto.id, |pinned| *pinned = dto.clone());
        self.w2_dm_message_changed(dto);
    }

    /// Changes a message in any cached pins list that holds it, keeping what only a pin carries
    /// (its author). One no longer pinned, or removed, leaves the list, as the server's would.
    pub(crate) fn edit_pins(&mut self, id: &str, change: impl Fn(&mut MessageDto)) {
        for key in self.cache.keys_with_op(keys::PINS) {
            let Some(pins) = self.cache.pins_mut(&key) else {
                continue;
            };
            let Some(index) = pins.iter().position(|pin| pin.id == id) else {
                continue;
            };
            let Some(mut dto) = pinned_message(&pins[index]) else {
                continue;
            };
            change(&mut dto);
            if !dto.pinned || dto.deleted_at.is_some() {
                pins.remove(index);
            } else {
                let mut value = serde_json::to_value(&pins[index]).unwrap_or_default();
                if let (Some(object), Ok(Value::Object(fields))) =
                    (value.as_object_mut(), serde_json::to_value(&dto))
                {
                    object.extend(fields);
                }
                match serde_json::from_value(value) {
                    Ok(pin) => pins[index] = pin,
                    Err(error) => log::warn!("a pin can't take an update: {error}"),
                }
            }
            self.note_direct_update(&key);
            self.view_changed(ViewKey::Pins {
                channel_id: key.segments.get(1).cloned().unwrap_or_default(),
            });
        }
    }

    /// Whether `fields` of a loaded message are still what core showed for them.
    fn still_shown(&self, id: &str, fields: fn(&MessageDto) -> Value, shown: &Value) -> bool {
        self.find_message(id)
            .is_some_and(|dto| fields(&dto) == *shown)
    }

    /// A `reactionAdded` or `reactionRemoved` arrived: an answer to a request sent before it may
    /// carry an older list.
    pub(crate) fn heard_reaction(&mut self, message_id: &str) {
        if let Some(events) = self.actions.reaction_events.get_mut(message_id) {
            *events += 1;
        }
    }

    pub(crate) fn confirm_reaction_added(
        &mut self,
        message_id: &str,
        reaction: &wire::ReactionDto,
    ) {
        let mine = reaction.user_ids.iter().any(|id| id == self.me_id());
        if let Some(pending) = self
            .actions
            .pending_reactions
            .get_mut(&(message_id.to_owned(), reaction.emoji.clone()))
        {
            pending.confirmed = mine;
        }
    }

    pub(crate) fn confirm_reactions(&mut self, message_id: &str, reactions: &[wire::ReactionDto]) {
        let me = self.me_id().to_owned();
        for ((id, emoji), pending) in &mut self.actions.pending_reactions {
            if id == message_id {
                pending.confirmed = has_my_reaction(reactions, emoji, &me);
            }
        }
    }

    /// Re-applies my unfinished reaction wishes on top of a whole reaction list.
    pub(crate) fn reapply_pending_reactions(&mut self, message_id: &str) {
        let wishes = self.actions.reaction_wishes(message_id);
        if wishes.is_empty() {
            return;
        }
        let me = self.me_id().to_owned();
        self.edit_everywhere(message_id, |dto| {
            for (emoji, mine) in &wishes {
                set_reaction_membership(dto, &me, emoji, *mine);
            }
        });
    }

    /// A `messagePinned`/`messageUnpinned` arrived. While a pin command of mine is unfinished,
    /// it updates what the server confirmed instead of the row; true when it did.
    pub(crate) fn pin_event(
        &mut self,
        message_id: &str,
        pinned: bool,
        by: &str,
        at: Option<jiff::Timestamp>,
    ) -> bool {
        let me = self.me_id().to_owned();
        let Some(pending) = self.actions.pending_pins.get_mut(message_id) else {
            return false;
        };
        pending.confirmed = if pinned {
            ConfirmedPin {
                pinned: true,
                pinned_by: Some(by.to_owned()),
                pinned_at: at,
            }
        } else {
            ConfirmedPin {
                pinned: false,
                pinned_by: None,
                pinned_at: None,
            }
        };
        if by == me {
            for command in pending
                .commands
                .iter_mut()
                .filter(|command| command.sent && command.pinned == pinned)
            {
                command.heard = true;
            }
        }
        true
    }

    /// Takes this command's turn for a pin: true when it should send.
    fn begin_pin_command(&mut self, message_id: &str, change: u64, pinned: bool) -> bool {
        let no_send = {
            let Some(pending) = self.actions.pending_pins.get_mut(message_id) else {
                return false;
            };
            let Some(index) = pending
                .commands
                .iter()
                .position(|command| command.change == change)
            else {
                return false;
            };
            if index + 1 < pending.commands.len() {
                pending.commands.remove(index);
                return false;
            }
            if pending.confirmed.pinned == pinned {
                let confirmed = pending.confirmed.clone();
                pending.commands.remove(index);
                let last = pending.commands.is_empty();
                Some((last, confirmed))
            } else {
                pending.commands[index].sent = true;
                None
            }
        };
        if let Some((last, confirmed)) = no_send {
            if last {
                self.actions.pending_pins.remove(message_id);
                self.edit_everywhere(message_id, |dto| apply_pin(dto, &confirmed));
            }
            return false;
        }
        true
    }

    /// Takes this command's turn for a reaction: Some(event count) when it should send.
    fn begin_reaction_command(
        &mut self,
        message_id: &str,
        emoji: &str,
        change: u64,
        add: bool,
    ) -> Option<u64> {
        let events = self
            .actions
            .reaction_events
            .get(message_id)
            .copied()
            .unwrap_or(0);
        let key = (message_id.to_owned(), emoji.to_owned());
        let remove_entry = {
            let pending = self.actions.pending_reactions.get_mut(&key)?;
            let index = pending
                .commands
                .iter()
                .position(|command| command.change == change)?;
            if index + 1 < pending.commands.len() {
                pending.commands.remove(index);
                false
            } else if pending.confirmed == add {
                pending.commands.remove(index);
                pending.commands.is_empty()
            } else {
                pending.commands[index].sent = true;
                return Some(events);
            }
        };
        if remove_entry {
            self.actions.pending_reactions.remove(&key);
            if !self
                .actions
                .pending_reactions
                .keys()
                .any(|(id, _)| id == message_id)
            {
                self.actions.reaction_events.remove(message_id);
            }
        }
        None
    }

    pub(crate) fn is_instance_owner(&self) -> bool {
        self.cache
            .profile(&keys::op(keys::PROFILE))
            .is_some_and(|profile| profile.role == InstanceRole::Owner)
    }

    /// What this user may do to others' messages in a channel. An instance owner may do
    /// everything, as `RbacGuard` lets them.
    ///
    /// Pin and remove come from the channel's effective capabilities when the community's list
    /// is loaded: those know the channel's own overwrites, which the roles alone don't. On an
    /// older server, whose list has no such flags (below the contract's floor), each missing flag
    /// comes from the roles. Unpin has no capability of its own, so it stays the roles'
    /// `UNPIN_MESSAGE` either way. `None` while a flag the roles must answer waits for them.
    pub(crate) fn moderation_of(&self, channel_id: &str) -> Option<ChannelModeration> {
        if self.is_instance_owner() {
            return Some(ChannelModeration {
                pin: true,
                unpin: true,
                remove_any: true,
            });
        }
        let roles = self
            .cache
            .channel_roles(&keys::scoped(keys::CHANNEL_ROLES, channel_id));
        // `None` until the roles are read.
        let has = |action: &RbacAction| {
            roles.map(|roles| {
                roles
                    .roles
                    .iter()
                    .any(|role| role.actions.iter().any(|held| held == action))
            })
        };
        let capability = self.channel_capability(channel_id);
        let pin = capability
            .and_then(|capability| capability.pin)
            .or_else(|| has(&RbacAction::PinMessage))?;
        let remove_any = capability
            .and_then(|capability| capability.delete_any)
            .or_else(|| has(&RbacAction::DeleteAnyMessage))?;
        Some(ChannelModeration {
            pin,
            unpin: has(&RbacAction::UnpinMessage).unwrap_or(false),
            remove_any,
        })
    }

    /// This user's effective capabilities in a channel: the community's list, once it's loaded,
    /// and only when it names the channel.
    fn channel_capability(&self, channel_id: &str) -> Option<&wire::ChannelCapabilitiesDto> {
        let community_id = self.community_of_channel(channel_id)?;
        self.cache
            .capabilities(&keys::scoped(keys::CAPABILITIES, &community_id))?
            .channels
            .iter()
            .find(|capability| capability.channel_id == channel_id)
    }

    /// The channel capability's `seeRemoved`, when the list is loaded and the server sends it.
    fn capability_sees_removed(&self, channel_id: &str) -> Option<bool> {
        self.channel_capability(channel_id)?.see_removed
    }

    /// Whether this user keeps seeing the text of a message a moderator removed in this channel.
    /// The channel's capability when the server sends one; on an older server the roles'
    /// `DELETE_ANY_MESSAGE`, which is the action the server's `canSeeRemovedMessages` asks for.
    pub(crate) fn may_see_removed(&self, channel_id: &str) -> bool {
        if self.is_instance_owner() {
            return true;
        }
        if let Some(see_removed) = self.capability_sees_removed(channel_id) {
            return see_removed;
        }
        self.cache
            .channel_roles(&keys::scoped(keys::CHANNEL_ROLES, channel_id))
            .is_some_and(|roles| {
                roles.roles.iter().any(|role| {
                    role.actions
                        .iter()
                        .any(|held| held == &RbacAction::DeleteAnyMessage)
                })
            })
    }

    /// A removed message as this reader may see it, the server's rule (`blankRemovedMessage`)
    /// applied again to what comes over the socket: the server blanks only what it answers over
    /// REST, so an event about a removed message could carry its text to anyone.
    pub(crate) fn blank_for_reader(&self, dto: &mut MessageDto) {
        if dto.deleted_at.is_none() {
            return;
        }
        let may_see = dto
            .channel_id
            .as_deref()
            .is_some_and(|channel_id| self.may_see_removed(channel_id));
        if may_see {
            return;
        }
        dto.spans.clear();
        dto.attachments.clear();
        dto.reactions.clear();
        dto.link_previews = None;
        dto.pending_attachments = Some(0);
        dto.reply_to_id = None;
        dto.reply_to = None;
        dto.deleted_by = None;
        dto.deleted_by_reason = None;
    }

    /// Takes a message out of its channel's pins, if they're loaded.
    pub(crate) fn drop_from_pins(&mut self, channel_id: Option<&str>, message_id: &str) {
        let Some(channel_id) = channel_id else {
            return;
        };
        let key = keys::scoped(keys::PINS, channel_id);
        self.note_direct_update(&key);
        let Some(pins) = self.cache.pins_mut(&key) else {
            return;
        };
        let before = pins.len();
        pins.retain(|pinned| pinned.id != message_id);
        if pins.len() != before {
            self.view_changed(ViewKey::Pins {
                channel_id: channel_id.to_owned(),
            });
        }
    }

    /// A `deleteMessage` for a reader who may see removed messages in that channel: the row turns
    /// removed, keeping its text, and is read again to learn which it was. False when the reader
    /// may not, or the row isn't loaded: then it goes, as on the web.
    pub(crate) fn removal_kept(
        &mut self,
        payload: &wire::DeleteMessagePayloadDto,
        now: u64,
    ) -> bool {
        let Some(channel_id) = payload.channel_id.as_deref() else {
            return false;
        };
        let id = &payload.message_id;
        let loaded = self
            .windows
            .values()
            .any(|window| window.find(id).is_some());
        let allowed = self.may_see_removed(channel_id);
        if !allowed && self.capability_sees_removed(channel_id).is_none() {
            // For the next one: the roles weren't asked for yet, or say no. A channel whose
            // capability list has already answered (a server at the floor or newer) asks nothing.
            self.ensure_query(keys::scoped(keys::CHANNEL_ROLES, channel_id));
        }
        if !loaded || !allowed {
            return false;
        }
        let at = timestamp(now);
        self.edit_everywhere(id, |dto| {
            if dto.deleted_at.is_none() {
                dto.deleted_at = Some(at);
            }
        });
        self.push_effect(crate::client::Effect::RefetchMessage(id.clone()));
        true
    }

    /// The reaction tooltips that show this message, or all of them, should read again.
    pub(crate) fn reaction_users_changed(&mut self, message_id: Option<&str>) {
        let watched: Vec<(String, String)> = self
            .actions
            .watched_reactions
            .iter()
            .filter(|(id, _)| message_id.is_none_or(|message_id| id == message_id))
            .cloned()
            .collect();
        for (message_id, emoji) in watched {
            self.view_changed(ViewKey::ReactionUsers { message_id, emoji });
        }
    }

    /// Adds or takes away this user's reaction on a loaded message.
    fn set_my_reaction(&mut self, message_id: &str, emoji: &str, mine: bool) {
        let me = self.me_id().to_owned();
        self.edit_everywhere(message_id, |dto| {
            set_reaction_membership(dto, &me, emoji, mine);
        });
        self.reaction_users_changed(Some(message_id));
    }
}

impl Core {
    /// The message as an editable draft: its text, with each mention and custom emoji as a range
    /// that keeps its id, and formatting as the composer's markers. `None` if it isn't loaded.
    /// Pass the draft, changed, to [`Core::edit_message`].
    pub fn edit_draft(&self, message_id: String) -> Option<MessageDraft> {
        self.read(|state| {
            let dto = state.find_message(&message_id)?;
            let channel_name =
                |id: &str| -> Option<String> { channel_ref(&state.cache, id).map(|c| c.name) };
            let mut draft = MessageDraft {
                reply_to_message_id: dto.reply_to_id.clone(),
                ..MessageDraft::default()
            };
            for span in &dto.spans {
                let input = span_input(span);
                let label = spans_to_text(std::slice::from_ref(&input), Some(&channel_name));
                let id = match input.kind.as_str() {
                    "USER_MENTION" => input.user_id.clone(),
                    // A kind the server no longer takes (`everyone`) stays as plain text, so the
                    // edit can be saved.
                    "SPECIAL_MENTION" => input
                        .special_kind
                        .clone()
                        .filter(|kind| crate::text::SPECIAL_MENTION_KINDS.contains(&kind.as_str())),
                    "ALIAS_MENTION" => input.alias_id.clone(),
                    "CHANNEL_MENTION" => input.channel_id.clone(),
                    "COMMUNITY_MENTION" => input.community_id.clone(),
                    "EMOJI" => input.emoji_id.clone(),
                    _ => None,
                };
                let start = draft.text.len() as u32;
                draft.text.push_str(&label);
                if let (Some(kind), Some(id)) = (draft_kind(&input.kind), id)
                    && !label.is_empty()
                {
                    draft.mentions.push(crate::model::DraftMention {
                        start,
                        end: draft.text.len() as u32,
                        kind,
                        id,
                    });
                }
            }
            Some(draft)
        })
    }

    /// Replaces a message's text with `draft`'s, at once; the row shows `edit_pending` until the
    /// server answers, and goes back if it refuses. Only the author may edit. `draft.files` must be
    /// empty: an edit can't add files. `keep_attachment_ids` lists the attachments to keep (any
    /// left out are removed; an empty list removes them all); `None` leaves them as the server has
    /// them, including any that finish uploading meanwhile.
    pub async fn edit_message(
        &self,
        message_id: String,
        draft: MessageDraft,
        keep_attachment_ids: Option<Vec<String>>,
    ) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("editing"))?;
        if !draft.files.is_empty() {
            return Err(failed("an edit can't add files"));
        }
        if is_optimistic_id(&message_id) {
            return Err(failed("this message hasn't been sent yet"));
        }
        self.refuse_too_long(&draft)?;
        let emojis = self.read(|state| {
            state
                .find_message(&message_id)
                .and_then(|dto| message_conversation(&dto))
                .map(|conversation| state.emojis_for(&conversation))
                .unwrap_or_default()
        });
        let mut spans: Vec<Value> = draft_to_spans_with(&draft, &emojis)
            .iter()
            .map(span_json)
            .collect();
        if spans.is_empty() {
            // The web's rule: an edit always has a span.
            spans.push(serde_json::json!({ "type": "PLAINTEXT", "text": draft.text }));
        }
        let wire_spans: Vec<wire::CreateMessageSpanDto> =
            serde_json::from_value(Value::Array(spans.clone()))
                .map_err(|error| failed(format!("the edit can't be sent: {error}")))?;
        let shown_spans: Vec<wire::SpanDto> = serde_json::from_value(Value::Array(spans))
            .map_err(|error| failed(format!("the edit can't be shown: {error}")))?;
        let change = self.write(|state, now| {
            let current = state
                .find_message(&message_id)
                .ok_or_else(|| failed("that message isn't loaded"))?;
            if current.author_id.as_deref() != Some(state.me_id()) {
                return Err(failed("only the author can edit a message"));
            }
            if current.deleted_at.is_some() {
                return Err(failed("this message was removed"));
            }
            let mut shown = current.clone();
            shown.spans = shown_spans.clone();
            shown.edited_at = Some(timestamp(now));
            if let Some(keep) = &keep_attachment_ids {
                shown.attachments.retain(|file| keep.contains(&file.id));
            }
            state.edit_everywhere(&message_id, |dto| copy_edit_fields(&shown, dto));
            // An edit already on its way hasn't been agreed yet: what the server last agreed is
            // what a refusal of this one goes back to.
            let original = match state.actions.pending_edits.remove(&message_id) {
                Some(earlier) => earlier.original,
                None => current,
            };
            let change = state.next_change();
            state.actions.pending_edits.insert(
                message_id.clone(),
                PendingEdit {
                    change,
                    original,
                    shown: edit_fields(&shown),
                },
            );
            Ok(change)
        })?;
        let body = wire::UpdateMessageDto {
            // Absent leaves the attachments as they are on the server, files that finished
            // uploading meanwhile included; a list, even an empty one, keeps only those named.
            attachments: keep_attachment_ids,
            channel_id: None,
            direct_message_group_id: None,
            pending_attachments: None,
            reply_to_id: None,
            spans: wire_spans,
        };
        let result = services
            .backend
            .messages_controller_update(message_id.clone(), body)
            .await
            .map_err(|error| self.backend_refused(error));
        self.write(|state, _| {
            let Some(pending) = state.actions.pending_edits.get_mut(&message_id) else {
                return;
            };
            if pending.change != change {
                // A later edit is on its way and owns the row. If this one went through, a refusal
                // of the later one comes back to it.
                if let Ok(dto) = &result {
                    pending.original = dto.clone();
                }
                return;
            }
            let Some(pending) = state.actions.pending_edits.remove(&message_id) else {
                return;
            };
            let still_shown = state.still_shown(&message_id, edit_fields, &pending.shown);
            match &result {
                Ok(dto) if still_shown => {
                    state.edit_everywhere(&message_id, |row| copy_edit_fields(dto, row));
                }
                Err(_) if still_shown => {
                    let original = &pending.original;
                    state.edit_everywhere(&message_id, |row| copy_edit_fields(original, row));
                }
                // Something newer from the server replaced the text meanwhile, and stands. The row
                // is sent again, to clear `edit_pending`.
                _ => state.edit_everywhere(&message_id, |_| {}),
            }
        });
        result.map(|_| ())
    }

    /// Deletes a message. The author's own goes for everyone (a hard delete). Someone else's, in a
    /// channel where this user may remove messages, is removed: moderators keep seeing its text
    /// and `reason`. Nothing changes until the server agrees.
    pub async fn delete_message(
        &self,
        message_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("deleting"))?;
        if is_optimistic_id(&message_id) {
            return Err(failed("this message hasn't been sent yet"));
        }
        let (dto, mine) = self.read(|state| {
            let dto = state.find_message(&message_id);
            let mine = dto
                .as_ref()
                .is_some_and(|dto| dto.author_id.as_deref() == Some(state.me_id()));
            (dto, mine)
        });
        let dto = dto.ok_or_else(|| failed("that message isn't loaded"))?;
        if mine {
            services
                .backend
                .messages_controller_remove(message_id.clone())
                .await
                .map_err(|error| self.backend_failed(error))?;
            self.write(|state, _| {
                let payload = wire::DeleteMessagePayloadDto {
                    channel_id: dto.channel_id.clone(),
                    direct_message_group_id: dto.direct_message_group_id.clone(),
                    message_id: message_id.clone(),
                    // The author's own delete leaves no row behind, on the server or here.
                    removal: Some(MessageRemoval::Hard),
                };
                state.drop_from_pins(dto.channel_id.as_deref(), &message_id);
                state.remove_message(&payload);
            });
            return Ok(());
        }
        let channel_id = dto
            .channel_id
            .clone()
            .ok_or_else(|| failed("only the author can delete this message"))?;
        if !self.moderation(&channel_id).await?.remove_any {
            return Err(failed("you can't remove other people's messages here"));
        }
        services
            .backend
            .moderation_controller_delete_message_as_mod(
                message_id.clone(),
                wire::DeleteMessageAsModDto {
                    reason: reason.clone(),
                },
            )
            .await
            .map_err(|error| self.backend_failed(error))?;
        self.write(|state, now| {
            let me = state.me_id().to_owned();
            let at = timestamp(now);
            state.edit_everywhere(&message_id, |dto| {
                dto.deleted_at = Some(at);
                dto.deleted_by = Some(me.clone());
                dto.deleted_by_reason = reason.clone();
            });
            state.drop_from_pins(Some(&channel_id), &message_id);
        });
        Ok(())
    }

    /// After a `deleteMessage`, for a reader who may see removed messages: the row as the server
    /// now shows it, or gone if it was deleted.
    pub(crate) async fn refetch_message(&self, message_id: String) {
        let Some(services) = self.services() else {
            return;
        };
        let result = services
            .backend
            .messages_controller_find_one(message_id.clone())
            .await;
        self.write(|state, _| {
            let dto = state.find_message(&message_id);
            match result {
                Ok(fresh) => state.replace_everywhere(&fresh),
                // Gone: it was deleted, so it goes, as it would on the web.
                Err(error) if error.status == 404 => {
                    if let Some(dto) = dto {
                        state.drop_from_pins(dto.channel_id.as_deref(), &message_id);
                        state.remove_message(&wire::DeleteMessagePayloadDto {
                            channel_id: dto.channel_id,
                            direct_message_group_id: dto.direct_message_group_id,
                            message_id,
                            removal: Some(MessageRemoval::Hard),
                        });
                    }
                }
                // Unreadable for now (offline, a timeout, a server error): the row stays as it is
                // rather than vanish for a message that may still be there.
                Err(error) => log::warn!("reading message {message_id} again failed: {error}"),
            }
        });
    }

    /// What this user may do to others' messages in a channel, reading their roles if needed.
    async fn moderation(&self, channel_id: &str) -> Result<ChannelModeration, CoreError> {
        if let Some(moderation) = self.read(|state| state.moderation_of(channel_id)) {
            return Ok(moderation);
        }
        let services = self.services().ok_or_else(|| unavailable("roles"))?;
        let roles = services
            .backend
            .roles_controller_get_my_roles_for_channel(channel_id.to_owned())
            .await
            .map_err(|error| self.backend_failed(error))?;
        Ok(self.write(|state, now| {
            let key = keys::scoped(keys::CHANNEL_ROLES, channel_id);
            state.cache.set(
                key.clone(),
                crate::cache::CacheValue::ChannelRoles(roles),
                now,
            );
            state.query_changed(&key);
            state.moderation_of(channel_id).unwrap_or_default()
        }))
    }

    /// What this user may do to others' messages in a channel. `Loading` until their roles there
    /// arrive, `Failed` if they couldn't be read (`Core::retry_failed` reads them again):
    /// `ViewChanged(ChannelModeration)` says when to read again. Nothing is allowed until `Ready`.
    pub fn channel_moderation(&self, channel_id: String) -> ChannelModerationView {
        self.write(|state, _| {
            let key = keys::scoped(keys::CHANNEL_ROLES, &channel_id);
            if !state.is_instance_owner() {
                state.ensure_query(key.clone());
            }
            if let Some(allowed) = state.moderation_of(&channel_id) {
                return ChannelModerationView {
                    state: LoadState::Ready,
                    allowed,
                };
            }
            let load = match state.failed_queries.get(&key) {
                Some(error) => LoadState::Failed {
                    error: error.clone(),
                },
                None => LoadState::Loading,
            };
            ChannelModerationView {
                state: load,
                allowed: ChannelModeration::default(),
            }
        })
    }

    /// Pins a channel message, at once; it goes back if the server refuses. `reason` goes to the
    /// moderation log.
    pub async fn pin_message(
        &self,
        message_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        self.set_pinned(message_id, true, reason).await
    }

    /// Unpins a channel message, at once, and takes it out of the pins list; both go back if the
    /// server refuses.
    pub async fn unpin_message(
        &self,
        message_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        self.set_pinned(message_id, false, reason).await
    }

    async fn set_pinned(
        &self,
        message_id: String,
        pinned: bool,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("pins"))?;
        let begun = self.write(|state, now| {
            let dto = state
                .find_message(&message_id)
                .ok_or_else(|| failed("that message isn't loaded"))?;
            let channel_id = dto
                .channel_id
                .clone()
                .ok_or_else(|| failed("only channel messages can be pinned"))?;
            let confirmed = ConfirmedPin::of(&dto);
            // An unpin leaves the pins list at once; kept to put back.
            let key = keys::scoped(keys::PINS, &channel_id);
            let unlisted = if pinned {
                None
            } else {
                state.note_direct_update(&key);
                let pins = state.cache.pins_mut(&key);
                let found = pins.and_then(|pins| {
                    let index = pins.iter().position(|pin| pin.id == message_id)?;
                    Some((index, pins.remove(index)))
                });
                if found.is_some() {
                    state.view_changed(ViewKey::Pins {
                        channel_id: channel_id.clone(),
                    });
                }
                found
            };
            let me = state.me_id().to_owned();
            let at = timestamp(now);
            state.edit_everywhere(&message_id, |dto| {
                dto.pinned = pinned;
                dto.pinned_by = pinned.then(|| me.clone());
                dto.pinned_at = pinned.then_some(at);
            });
            let change = state.next_change();
            let epoch = state.session_epoch;
            let queue = turn_queue(&mut state.actions.pin_queues, &message_id);
            let pending = state
                .actions
                .pending_pins
                .entry(message_id.clone())
                .or_insert_with(|| PendingPin {
                    confirmed,
                    commands: Vec::new(),
                });
            pending.commands.push(PendingPinCommand {
                change,
                pinned,
                heard: false,
                sent: false,
            });
            Ok((channel_id, unlisted, change, epoch, queue, at))
        })?;
        let (channel_id, unlisted, change, epoch, queue, at) = begun;
        let mut turn = PinTurn::new(self.clone(), message_id.clone(), change, epoch, queue);
        turn.lock().await;
        let step = self.write(|state, _| {
            if state.session_epoch != epoch {
                return None;
            }
            Some(state.begin_pin_command(&message_id, change, pinned))
        });
        match step {
            None => return self.same_session(epoch),
            Some(false) => return Ok(()),
            Some(true) => {}
        }
        let outcome = if pinned {
            services
                .backend
                .moderation_controller_pin_message(
                    message_id.clone(),
                    wire::PinMessageDto { reason },
                )
                .await
        } else {
            services
                .backend
                .moderation_controller_unpin_message(
                    message_id.clone(),
                    wire::UnpinMessageDto { reason },
                )
                .await
        }
        .map(|_| ());
        // A 409 here means the server is already in the state asked for.
        let result = match outcome {
            Ok(()) => Ok(()),
            Err(error) if error.status == 409 => Ok(()),
            Err(error) => Err(self.backend_failed(error)),
        };
        let succeeded = result.is_ok();
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            let me = state.me_id().to_owned();
            let wanted = ConfirmedPin::wish(pinned, &me, at);
            let step = {
                let Some(pending) = state.actions.pending_pins.get_mut(&message_id) else {
                    return;
                };
                let Some(index) = pending
                    .commands
                    .iter()
                    .position(|command| command.change == change)
                else {
                    return;
                };
                if !pending.commands[index].sent {
                    return;
                }
                let heard = pending.commands[index].heard;
                if succeeded && !heard {
                    pending.confirmed = wanted.clone();
                }
                pending.commands.remove(index);
                let last = pending.commands.is_empty();
                let confirmed = pending.confirmed.clone();
                (last, confirmed, heard)
            };
            let (last, confirmed, heard) = step;
            if last {
                state.actions.pending_pins.remove(&message_id);
                let show = if succeeded && !heard {
                    wanted
                } else {
                    confirmed
                };
                state.edit_everywhere(&message_id, |dto| apply_pin(dto, &show));
            }
            let key = keys::scoped(keys::PINS, &channel_id);
            if succeeded {
                state.invalidate(&key);
            } else if let Some((index, pin)) = unlisted
                && let Some(pins) = state.cache.pins_mut(&key)
                && !pins.iter().any(|listed| listed.id == pin.id)
            {
                pins.insert(index.min(pins.len()), pin);
                state.view_changed(ViewKey::Pins {
                    channel_id: channel_id.clone(),
                });
            }
        });
        self.same_session(epoch)?;
        result
    }

    /// A channel's pinned messages, oldest pin first. Fetched on first read; re-read after
    /// `ViewChanged(Pins)`.
    pub fn pinned_messages(&self, channel_id: String) -> PinnedList {
        self.write(|state, _| {
            let key = keys::scoped(keys::PINS, &channel_id);
            state.ensure_query(key.clone());
            let Some(pins) = state.cache.pins(&key).cloned() else {
                let state_now = match state.failed_queries.get(&key) {
                    Some(error) => LoadState::Failed {
                        error: error.clone(),
                    },
                    None => LoadState::Loading,
                };
                return PinnedList {
                    state: state_now,
                    rows: Vec::new(),
                };
            };
            let me_id = state.me_id().to_owned();
            let embedded: HashMap<String, UserView> = pins
                .iter()
                .filter_map(|pin| pin.author.as_ref())
                .map(|author| {
                    let view = UserView {
                        id: author.id.clone(),
                        username: author.username.clone(),
                        display_name: author.display_name.clone(),
                        avatar_file_id: author.avatar_url.clone(),
                    };
                    (author.id.clone(), view)
                })
                .collect();
            let mut missing = Vec::new();
            let rows = {
                let cache = &state.cache;
                let me = state.me.clone();
                let mut author = |id: &str| -> Option<UserView> {
                    if id == me_id {
                        return me.clone();
                    }
                    let known = cache.user(&keys::scoped(keys::USER, id)).map(user_view);
                    if known.is_none() && !embedded.contains_key(id) {
                        missing.push(id.to_owned());
                    }
                    known.or_else(|| embedded.get(id).cloned())
                };
                let uploads = HashMap::new();
                let channels = |id: &str| channel_ref(cache, id);
                pins.iter()
                    .filter_map(|pin| Some((pinned_message(pin)?, pin.parent_message_id.clone())))
                    .enumerate()
                    .map(|(index, (dto, parent_message_id))| {
                        let row = Row {
                            seq: index as i64,
                            revision: 0,
                            message: StoredMessage::from_server(dto),
                        };
                        PinnedRow {
                            row: project(&row, &me_id, &mut author, &uploads, &channels),
                            parent_message_id,
                        }
                    })
                    .collect()
            };
            for id in missing {
                state.ensure_query(keys::scoped(keys::USER, &id));
            }
            PinnedList {
                state: LoadState::Ready,
                rows,
            }
        })
    }

    /// Adds this user's reaction, at once; it goes back if the server refuses. A no-op if it's
    /// there already. `emoji` is the character, or `custom:{emojiId}` for a community emoji.
    pub async fn add_reaction(&self, message_id: String, emoji: String) -> Result<(), CoreError> {
        self.react(message_id, emoji, true).await
    }

    /// Takes this user's reaction away, at once; it comes back if the server refuses.
    pub async fn remove_reaction(
        &self,
        message_id: String,
        emoji: String,
    ) -> Result<(), CoreError> {
        self.react(message_id, emoji, false).await
    }

    /// Whether this user has reacted with `emoji` on a loaded message.
    pub(crate) fn reacted(&self, message_id: &str, emoji: &str) -> bool {
        self.read(|state| {
            state.find_message(message_id).is_some_and(|dto| {
                dto.reactions.iter().any(|reaction| {
                    reaction.emoji == emoji
                        && reaction.user_ids.iter().any(|id| id == state.me_id())
                })
            })
        })
    }

    async fn react(&self, message_id: String, emoji: String, add: bool) -> Result<(), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("reactions"))?;
        // The contract types this request's id as a UUID, so unlike a send it can't carry a
        // scenario's readable id.
        let parsed = message_id
            .parse()
            .map_err(|error| failed(format!("message id {message_id}: {error}")))?;
        // The contract's emoji fields take a string of at most 64 characters, the server's limit;
        // refusing here keeps a refused reaction from showing.
        let add_emoji = add
            .then(|| emoji.parse::<wire::AddReactionDtoEmoji>())
            .transpose()
            .map_err(|_| failed("an emoji is at most 64 characters"))?;
        let remove_emoji = (!add)
            .then(|| emoji.parse::<wire::RemoveReactionDtoEmoji>())
            .transpose()
            .map_err(|_| failed("an emoji is at most 64 characters"))?;
        if self.reacted(&message_id, &emoji) == add {
            return Ok(());
        }
        let begun = self.write(|state, _| {
            let epoch = state.session_epoch;
            let key = (message_id.clone(), emoji.clone());
            let confirmed = if state.actions.pending_reactions.contains_key(&key) {
                false
            } else {
                let me = state.me_id().to_owned();
                state.find_message(&message_id).is_some_and(|dto| {
                    dto.reactions.iter().any(|reaction| {
                        reaction.emoji == emoji && reaction.user_ids.iter().any(|id| id == &me)
                    })
                })
            };
            state.set_my_reaction(&message_id, &emoji, add);
            let change = state.next_change();
            let queue = turn_queue(&mut state.actions.reaction_queues, &message_id);
            state
                .actions
                .reaction_events
                .entry(message_id.clone())
                .or_insert(0);
            let pending = state
                .actions
                .pending_reactions
                .entry(key)
                .or_insert_with(|| PendingReaction {
                    confirmed,
                    commands: Vec::new(),
                });
            pending.commands.push(PendingReactionCommand {
                change,
                add,
                sent: false,
            });
            (change, epoch, queue)
        });
        let (change, epoch, queue) = begun;
        let mut turn = ReactionTurn::new(
            self.clone(),
            message_id.clone(),
            emoji.clone(),
            change,
            epoch,
            queue,
        );
        turn.lock().await;
        let step = self.write(|state, _| {
            if state.session_epoch != epoch {
                return None;
            }
            Some(state.begin_reaction_command(&message_id, &emoji, change, add))
        });
        let events_at_send = match step {
            None => return self.same_session(epoch),
            Some(None) => return Ok(()),
            Some(Some(events)) => events,
        };
        let result = if add {
            services
                .backend
                .messages_controller_add_reaction(wire::AddReactionDto {
                    emoji: add_emoji.expect("parsed for this branch"),
                    message_id: parsed,
                })
                .await
        } else {
            services
                .backend
                .messages_controller_remove_reaction(wire::RemoveReactionDto {
                    emoji: remove_emoji.expect("parsed for this branch"),
                    message_id: parsed,
                })
                .await
        }
        .map_err(|error| self.backend_failed(error));
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            let me = state.me_id().to_owned();
            let key = (message_id.clone(), emoji.clone());
            let current_events = state
                .actions
                .reaction_events
                .get(&message_id)
                .copied()
                .unwrap_or(0);
            let answer_membership = match &result {
                Ok(answer) => Some(has_my_reaction(&answer.reactions, &emoji, &me)),
                Err(_) => None,
            };
            let step = {
                let Some(pending) = state.actions.pending_reactions.get_mut(&key) else {
                    return;
                };
                let Some(index) = pending
                    .commands
                    .iter()
                    .position(|command| command.change == change)
                else {
                    return;
                };
                if !pending.commands[index].sent {
                    return;
                }
                let confirmed = pending.confirmed;
                pending.commands.remove(index);
                let remaining = !pending.commands.is_empty();
                if remaining && let Some(mine) = answer_membership {
                    pending.confirmed = mine;
                }
                (confirmed, remaining)
            };
            let (confirmed, remaining) = step;
            if !remaining {
                state.actions.pending_reactions.remove(&key);
                if !state
                    .actions
                    .pending_reactions
                    .keys()
                    .any(|(id, _)| id == &message_id)
                {
                    state.actions.reaction_events.remove(&message_id);
                }
            }
            match &result {
                Ok(answer) => {
                    if current_events > events_at_send {
                        let mine = answer_membership.unwrap_or(false);
                        state.edit_everywhere(&answer.id, |dto| {
                            set_reaction_membership(dto, &me, &emoji, mine);
                        });
                    } else {
                        let reactions = answer.reactions.clone();
                        state.edit_everywhere(&answer.id, |dto| {
                            dto.reactions = reactions.clone();
                        });
                    }
                    state.reapply_pending_reactions(&answer.id);
                    state.reaction_users_changed(Some(&answer.id));
                }
                // Back only my membership of this emoji, to what was last confirmed, and only
                // when no newer command for it is waiting.
                Err(_) => {
                    if !remaining {
                        state.edit_everywhere(&message_id, |dto| {
                            set_reaction_membership(dto, &me, &emoji, confirmed);
                        });
                        state.reaction_users_changed(Some(&message_id));
                    }
                }
            }
        });
        self.same_session(epoch)?;
        result.map(|_| ())
    }

    /// Who reacted with `emoji`, named, up to [`REACTION_USERS_SHOWN`]. Names not cached yet are
    /// fetched and show as ids meanwhile: re-read after `ViewChanged(ReactionUsers)`.
    pub fn reaction_users(&self, message_id: String, emoji: String) -> ReactionUsers {
        self.write(|state, _| {
            let watched = &mut state.actions.watched_reactions;
            watched.retain(|(id, e)| !(*id == message_id && *e == emoji));
            watched.push((message_id.clone(), emoji.clone()));
            if watched.len() > WATCHED_REACTIONS {
                watched.remove(0);
            }
            let ids: Vec<String> = state
                .find_message(&message_id)
                .and_then(|dto| {
                    dto.reactions
                        .into_iter()
                        .find(|reaction| reaction.emoji == emoji)
                })
                .map(|reaction| reaction.user_ids)
                .unwrap_or_default();
            let shown = ids.len().min(REACTION_USERS_SHOWN);
            let mut users = Vec::with_capacity(shown);
            for id in &ids[..shown] {
                let key = keys::scoped(keys::USER, id);
                if id != state.me_id() && state.cache.user(&key).is_none() {
                    state.ensure_query(key);
                }
                users.push(state.user_or_stub(id));
            }
            ReactionUsers {
                users,
                more: (ids.len() - shown) as u32,
            }
        })
    }
}

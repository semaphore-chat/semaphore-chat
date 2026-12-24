//! The slow-mode wait: how long until this person may send in a channel again.
//!
//! The server counts from the reader's last message in the channel, threads included, and refuses
//! an early one with `SLOWMODE` and the time left. Core remembers when its own sends were
//! delivered and what a refusal said; a send still in flight holds the channel too.

use std::collections::HashMap;

use crate::cache::keys;
use crate::client::{Core, State};
use crate::model::{Conversation, ErrorView};

/// What core knows about one channel's wait.
#[derive(Debug, Clone, Copy, Default)]
pub struct SlowmodeMark {
    /// When the newest message sent from here was sent, by this device's clock.
    sent_at: Option<u64>,
    /// Until when the server said to wait.
    told_until: Option<u64>,
}

pub type SlowmodeMarks = HashMap<String, SlowmodeMark>;

impl State {
    /// The channel a send counts against: its own, or a thread's parent's. `None` in a DM.
    pub(crate) fn slowmode_channel(&self, conversation: &Conversation) -> Option<String> {
        match conversation {
            Conversation::Channel { id } => Some(id.clone()),
            Conversation::DirectMessage { .. } => None,
            // A thread opened without its parent loaded: its replies say the channel too.
            Conversation::Thread { parent_message_id } => self
                .find_message(parent_message_id)
                .and_then(|parent| parent.channel_id)
                .or_else(|| {
                    self.windows
                        .get(conversation)?
                        .rows()
                        .find_map(|row| row.message.dto.channel_id.clone())
                }),
        }
    }

    pub(crate) fn slowmode_delivered(&mut self, channel_id: Option<&str>, sent_at: u64) {
        if let Some(channel_id) = channel_id {
            let mark = self.slowmode.entry(channel_id.to_owned()).or_default();
            mark.sent_at = mark.sent_at.max(Some(sent_at));
            // The delivery is newer word than an earlier refusal.
            mark.told_until = None;
        }
    }

    pub(crate) fn slowmode_refused(
        &mut self,
        channel_id: Option<&str>,
        error: &ErrorView,
        now: u64,
    ) {
        if let (Some(channel_id), "SLOWMODE", Some(left)) =
            (channel_id, error.code.as_str(), error.retry_after_ms)
        {
            let mark = self.slowmode.entry(channel_id.to_owned()).or_default();
            mark.told_until = Some(now.saturating_add(left));
        }
    }

    fn slowmode_left_ms(&self, community_id: &str, channel_id: &str, now: u64) -> u64 {
        let gap = self
            .cache
            .channels(&keys::scoped(keys::CHANNELS, community_id))
            .and_then(|channels| channels.iter().find(|channel| channel.id == channel_id))
            .map_or(0, |channel| channel.slowmode_seconds.max(0) as u64 * 1000);
        // No slow mode (or turned off since): nothing to wait for.
        if gap == 0 {
            return 0;
        }
        let pending = self.sends.values().any(|send| {
            send.failed.is_none() && send.slowmode_channel.as_deref() == Some(channel_id)
        });
        let mark = self.slowmode.get(channel_id).copied().unwrap_or_default();
        let after_send = mark
            .sent_at
            .map_or(0, |sent| sent.saturating_add(gap).saturating_sub(now));
        // Capped: the limit may have been lowered since the server said.
        let told = mark
            .told_until
            .map_or(0, |until| until.saturating_sub(now).min(gap));
        after_send.max(told).max(if pending { gap } else { 0 })
    }
}

impl Core {
    /// The line to show while this person may not send in the channel yet, `None` when they may.
    /// It counts down: read it again each second while it is there.
    pub fn slowmode_wait(&self, community_id: &str, channel_id: &str) -> Option<String> {
        let now = self.now_ms();
        let left = self.read(|state| state.slowmode_left_ms(community_id, channel_id, now));
        (left > 0).then(|| crate::wording::slowmode_line(left))
    }
}

//! What a DM row says, with no GPUI in it: its name and preview (core's `inbox`), its time (`formatLastMessageTime`) and its unread badge (`DmListItem`).

use semaphore_core::model::DmRow;

use semaphore_core::inbox::dm_words;
pub use semaphore_core::inbox::{CompactName, dm_name, dm_title, user_name};

/// What the empty composer says, as `DirectMessageContainer`: "Message <name>" for a named group,
/// "Message the group" for an unnamed one (its title is a list of names), "Message @Ava" for a 1:1.
pub fn dm_placeholder(row: &DmRow) -> String {
    let named = row
        .name
        .as_deref()
        .is_some_and(|name| !name.trim().is_empty());
    let name = dm_name(row).full;
    if named {
        format!("Message {name}")
    } else if row.is_group {
        "Message the group".to_owned()
    } else {
        format!("Message @{name}")
    }
}

/// The row's second line: the newest message's words, or "No messages yet".
pub fn dm_preview(row: &DmRow) -> String {
    dm_words(row).unwrap_or_else(|| "No messages yet".to_owned())
}

/// `formatLastMessageTime`: "Just now", "5m ago", "3h ago", "2d ago".
pub fn last_message_time(now_ms: i64, sent_at_ms: i64) -> String {
    let diff = (now_ms - sent_at_ms).max(0);
    let hours = diff / 3_600_000;
    let days = hours / 24;
    if days > 0 {
        format!("{days}d ago")
    } else if hours > 0 {
        format!("{hours}h ago")
    } else {
        let minutes = diff / 60_000;
        if minutes > 0 {
            format!("{minutes}m ago")
        } else {
            "Just now".to_owned()
        }
    }
}

/// `DmListItem`'s single unread mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreadMark {
    /// One unread message.
    Dot,
    /// More: drawn capped at "99+".
    Count(u32),
}

/// The larger of the two counts, none on the open conversation.
pub fn unread_mark(unread: u32, mentions: u32, selected: bool) -> Option<UnreadMark> {
    let count = unread.max(mentions);
    match count {
        _ if selected => None,
        0 => None,
        1 => Some(UnreadMark::Dot),
        count => Some(UnreadMark::Count(count)),
    }
}

/// The accessible name of a row, which carries what the badge shows.
pub fn row_label(row: &DmRow, selected: bool) -> String {
    let mut label = dm_name(row).full;
    if let Some(mark) = unread_mark(row.unread, row.mentions, selected) {
        let count = match mark {
            UnreadMark::Dot => 1,
            UnreadMark::Count(count) => count,
        };
        label.push_str(&format!(", {count} unread"));
    }
    label
}

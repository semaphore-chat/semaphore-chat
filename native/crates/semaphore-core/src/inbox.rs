//! The inbox's rows and the names of direct messages and groups, as every client shows them:
//! titles, preview lines, mention lines, their order and the tabs' words. All of it is pure over
//! what it is given, so lists from several sources can be put together before asking.

use crate::model::{Conversation, DmRow, MessageLink, NotificationKind, NotificationRow, UserView};

/// A group of more than this many is folded: the first [`COLLAPSED_NAMES`] and "+ N".
const MAX_FULL_NAMES: usize = 3;
const COLLAPSED_NAMES: usize = 2;

/// A 1:1 whose other person isn't known.
const UNKNOWN_USER: &str = "Unknown User";
/// A group with no name and nobody else known in it.
const GROUP_CHAT: &str = "Group Chat";
/// A notification with no author.
const SOMEONE: &str = "Someone";

/// The title of the inbox's failed face, for the tabs that show messages.
pub const MESSAGES_FAILED: &str = "Couldn't load your messages";
/// The same on the Mentions tab.
pub const MENTIONS_FAILED: &str = "Couldn't load mentions";

/// A DM's one-line name: `names` may be cut with an ellipsis, `+ extra` never is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactName {
    /// "Ava, Ben", or the whole name when nothing is folded.
    pub names: String,
    /// How many members "+ N" stands for; 0 when none.
    pub extra: usize,
    /// Every name, for the accessible label.
    pub full: String,
}

impl CompactName {
    /// The line a list row and a header show: "Ava, Ben", "Ava, Ben + 12".
    pub fn label(&self) -> String {
        match self.extra {
            0 => self.names.clone(),
            extra => format!("{} + {extra}", self.names),
        }
    }
}

/// A user's name as the web shows it: the display name, else the username.
pub fn user_name(user: &UserView) -> String {
    shown_name(user.display_name.as_deref(), &user.username)
}

pub(crate) fn shown_name(display_name: Option<&str>, username: &str) -> String {
    display_name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(username)
        .to_owned()
}

/// `getCompactDmName`: a group's own name, the other person in a 1:1, or the members' names.
/// `DmRow::members` already leaves this user out.
pub fn dm_name(row: &DmRow) -> CompactName {
    compact_name(
        row.name.as_deref(),
        row.is_group,
        row.members.iter().map(user_name).collect(),
    )
}

/// [`dm_name`] from a conversation's own name and its other members' names.
pub(crate) fn compact_name(name: Option<&str>, is_group: bool, names: Vec<String>) -> CompactName {
    let whole = |name: String| CompactName {
        names: name.clone(),
        extra: 0,
        full: name,
    };
    if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
        return whole(name.to_owned());
    }
    if !is_group {
        return whole(
            names
                .into_iter()
                .next()
                .unwrap_or_else(|| UNKNOWN_USER.to_owned()),
        );
    }
    if names.is_empty() {
        return whole(GROUP_CHAT.to_owned());
    }
    let full = names.join(", ");
    if names.len() <= MAX_FULL_NAMES {
        return whole(full);
    }
    CompactName {
        names: names[..COLLAPSED_NAMES].join(", "),
        extra: names.len() - COLLAPSED_NAMES,
        full,
    }
}

/// [`dm_name`] with every name in it.
pub fn dm_title(row: &DmRow) -> String {
    dm_name(row).full
}

/// A preview is one line.
fn flatten(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The newest message's words, "Message" for one with none (only a file); `None` with no
/// messages.
pub fn dm_words(row: &DmRow) -> Option<String> {
    let last = row.last_message.as_ref()?;
    let words = flatten(&last.text);
    Some(if words.is_empty() {
        "Message".to_owned()
    } else {
        words
    })
}

/// An inbox row's second line: [`dm_words`], prefixed in a group by who sent it ("You: "). `None`
/// with no messages.
pub fn dm_preview(row: &DmRow, me: Option<&str>) -> Option<String> {
    let words = dm_words(row)?;
    let author = &row.last_message.as_ref()?.author_id;
    if !row.is_group {
        return Some(words);
    }
    if me == Some(author.as_str()) {
        return Some(format!("You: {words}"));
    }
    Some(
        row.members
            .iter()
            .find(|member| &member.id == author)
            .map(|member| format!("{}: {words}", user_name(member)))
            .unwrap_or(words),
    )
}

/// The inbox's tabs, in the web's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum InboxTab {
    #[default]
    All,
    Messages,
    Mentions,
}

impl InboxTab {
    pub fn label(self) -> &'static str {
        match self {
            InboxTab::All => "All",
            InboxTab::Messages => "Messages",
            InboxTab::Mentions => "Mentions",
        }
    }

    /// The empty face's title and body, in the web's words.
    pub fn empty(self) -> (&'static str, &'static str) {
        match self {
            InboxTab::All => (
                "Nothing here yet",
                "Direct messages and mentions of you show up here.",
            ),
            InboxTab::Messages => (
                "No messages yet",
                "Your direct messages and group chats show up here.",
            ),
            InboxTab::Mentions => (
                "No mentions yet",
                "When someone @mentions you or replies in your thread, it shows up here.",
            ),
        }
    }
}

/// A mention's row: "aiko in #general", the message, when, and where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionItem {
    pub id: String,
    pub title: String,
    pub preview: String,
    /// `None` for a notification with no author.
    pub author: Option<UserView>,
    pub at_ms: i64,
    pub read: bool,
    /// A `@user`/`@everyone` mention: the only kinds the Mentions count includes.
    pub is_mention: bool,
    pub link: MessageLink,
    pub parent_message_id: Option<String>,
}

/// What happened, for a notification with no words of its own.
fn kind_line(kind: NotificationKind) -> &'static str {
    match kind {
        NotificationKind::Mention => "Mentioned you",
        NotificationKind::MentionEveryone => "Mentioned everyone",
        NotificationKind::DirectMessage => "Sent a message",
        NotificationKind::ChannelMessage => "New message",
        NotificationKind::ThreadReply => "Replied in a thread",
        NotificationKind::IncomingCall => "Called you",
    }
}

/// A reply in a thread. In a DM or group, one that mentions this user arrives as a
/// `DirectMessage` with the thread's parent.
fn is_thread_reply(row: &NotificationRow) -> bool {
    row.kind == NotificationKind::ThreadReply
        || (row.kind == NotificationKind::DirectMessage && row.parent_message_id.is_some())
}

/// Whether a notification belongs on the Mentions tab: a reply in a thread wherever it is (a
/// conversation's unread count skips replies, so no other tab has it), and anything else but a
/// DM's or group's (that is the Messages tab's, and counted once there) or an incoming call.
pub fn is_mention_notification(row: &NotificationRow) -> bool {
    if is_thread_reply(row) {
        return true;
    }
    !matches!(
        row.kind,
        NotificationKind::DirectMessage | NotificationKind::IncomingCall
    ) && !matches!(row.link.conversation, Conversation::DirectMessage { .. })
}

/// A notification as a mention row, or none when it isn't the Mentions tab's.
pub fn mention_item(row: &NotificationRow) -> Option<MentionItem> {
    if !is_mention_notification(row) {
        return None;
    }
    let author = Some(row.author.clone()).filter(|author| !author.id.is_empty());
    let who = author
        .as_ref()
        .map_or_else(|| SOMEONE.to_owned(), user_name);
    let channel = row
        .channel_name
        .as_deref()
        .filter(|name| !name.trim().is_empty());
    // What happened: the kind, but a DM's mention in a thread is a thread reply.
    let happened = if is_thread_reply(row) {
        NotificationKind::ThreadReply
    } else {
        row.kind
    };
    let title = match channel {
        None => format!("{who} {}", kind_line(happened).to_lowercase()),
        Some(channel) if happened == NotificationKind::ThreadReply => {
            format!("{who} replied in #{channel}")
        }
        Some(channel) => format!("{who} in #{channel}"),
    };
    let preview = flatten(&row.preview);
    Some(MentionItem {
        id: row.id.clone(),
        title,
        // `@here` and `@channel` say so here: the title has no room for it beside the channel.
        preview: if preview.is_empty() {
            kind_line(happened).to_owned()
        } else if row.kind == NotificationKind::MentionEveryone && channel.is_some() {
            format!("{}: {preview}", kind_line(row.kind))
        } else {
            preview
        },
        author,
        at_ms: row.created_at_ms,
        read: row.read,
        is_mention: matches!(
            row.kind,
            NotificationKind::Mention | NotificationKind::MentionEveryone
        ),
        link: row.link.clone(),
        parent_message_id: row.parent_message_id.clone(),
    })
}

/// One row of the list: a conversation or a mention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboxRow {
    Dm { key: String, dm: DmRow },
    Mention { key: String, mention: MentionItem },
}

impl InboxRow {
    pub fn key(&self) -> &str {
        match self {
            InboxRow::Dm { key, .. } | InboxRow::Mention { key, .. } => key,
        }
    }

    /// What the list is ordered by; a conversation with no messages is last.
    pub fn at_ms(&self) -> i64 {
        match self {
            InboxRow::Dm { dm, .. } => dm.last_message.as_ref().map_or(0, |last| last.sent_at_ms),
            InboxRow::Mention { mention, .. } => mention.at_ms,
        }
    }
}

/// The rows a tab shows, newest first; All merges both, a conversation before a mention of the
/// same time.
pub fn inbox_rows(tab: InboxTab, dms: &[DmRow], mentions: &[NotificationRow]) -> Vec<InboxRow> {
    let mut rows: Vec<InboxRow> = Vec::new();
    if tab != InboxTab::Mentions {
        rows.extend(dms.iter().map(|dm| InboxRow::Dm {
            key: format!("dm:{}", dm.id),
            dm: dm.clone(),
        }));
    }
    if tab != InboxTab::Messages {
        rows.extend(mentions.iter().filter_map(|row| {
            mention_item(row).map(|mention| InboxRow::Mention {
                key: format!("mention:{}", mention.id),
                mention,
            })
        }));
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.at_ms()));
    rows
}

#[cfg(test)]
mod tests;

//! Direct messages and groups: the list, and one group for a conversation header. The messages
//! themselves are `Conversation::DirectMessage` with the message commands. Unit W2-core.

use super::{LoadState, UserView};

/// The newest message of a DM, for its list row.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct DmPreview {
    pub author_id: String,
    /// Plain text of its spans, as a row shows it.
    pub text: String,
    pub sent_at_ms: i64,
}

/// The text can be that of an encrypted message, so it is never printed.
impl std::fmt::Debug for DmPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DmPreview")
            .field("author_id", &self.author_id)
            .field("sent_at_ms", &self.sent_at_ms)
            .finish_non_exhaustive()
    }
}

/// One direct message or group.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DmRow {
    pub id: String,
    /// A group's name, if it was given one. Otherwise the UI names it after `members`.
    pub name: Option<String>,
    pub is_group: bool,
    /// Everyone in it but this user, in the order the server lists them.
    pub members: Vec<UserView>,
    pub last_message: Option<DmPreview>,
    pub unread: u32,
    pub mentions: u32,
    /// A one-to-one DM whose other member is online now. Always false for a group.
    pub online: bool,
    /// The other member is online and idle. Always false for a group or when offline.
    pub idle: bool,
}

/// This user's DMs and groups, the most recently active first. `ViewKey::DirectMessages` says when
/// to read again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DmList {
    pub state: LoadState,
    pub rows: Vec<DmRow>,
}

/// One person's presence in a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmPersonPresence {
    pub user_id: String,
    pub online: bool,
    /// Online and idle. Never true when offline.
    pub idle: bool,
}

/// Who in a conversation is around, this user included (`Core::dm_presence`). `ViewKey::
/// DirectMessages` says when to read again. Until `state` is `Ready` the online map hasn't
/// loaded, so everyone but this user would read as offline: show a loading face instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmPresence {
    pub state: LoadState,
    pub people: Vec<DmPersonPresence>,
}

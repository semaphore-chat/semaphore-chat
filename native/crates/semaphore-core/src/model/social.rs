//! Friends, friend requests and blocked users. Unit W2-core.

use super::{LoadState, UserView};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FriendRow {
    pub friendship_id: String,
    pub user: UserView,
    /// Online now (idle included).
    pub online: bool,
    /// Online, but idle: the server shows them away.
    pub idle: bool,
    /// The friend's own status line ("back at 9"), if they set one.
    pub status: Option<String>,
    /// When the server last saw them, for "seen 2h ago" on an offline row.
    pub last_seen_ms: Option<i64>,
    /// A removal or a block is on its way: show the row disabled.
    pub busy: bool,
}

/// This user's own presence, as the server reports it (`Core::own_presence`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnPresence {
    /// Online now (idle included).
    pub online: bool,
    /// Online, but idle: the server shows this user away.
    pub idle: bool,
}

impl Default for OwnPresence {
    /// Until the server's map arrives: online and active, as a signed-in session is.
    fn default() -> Self {
        Self {
            online: true,
            idle: false,
        }
    }
}

/// Someone this user blocked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlockedRow {
    pub user: UserView,
    /// An unblock is on its way: show the row disabled.
    pub busy: bool,
}

/// A pending request, either way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FriendRequestRow {
    pub friendship_id: String,
    /// The other person: who sent it for an incoming request, who it went to for an outgoing one.
    pub user: UserView,
    pub sent_at_ms: i64,
    /// An accept, decline or cancel is on its way: show the row disabled.
    pub busy: bool,
}

/// Friends, pending requests and blocked users. The server sends no events for any of it, so core reads it again
/// after each change made here, on reconnect, and when read while more than 30 s old.
/// `ViewKey::Friends` says when to read again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FriendsView {
    pub state: LoadState,
    pub friends: Vec<FriendRow>,
    /// Sent to this user: accept or decline.
    pub incoming: Vec<FriendRequestRow>,
    /// Sent by this user: cancel.
    pub outgoing: Vec<FriendRequestRow>,
    /// Blocked by this user: unblock.
    pub blocked: Vec<BlockedRow>,
}

/// Where this user stands with another, for an "Add friend" button.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FriendshipState {
    #[default]
    None,
    Friends {
        friendship_id: String,
    },
    RequestSent {
        friendship_id: String,
    },
    RequestReceived {
        friendship_id: String,
    },
}

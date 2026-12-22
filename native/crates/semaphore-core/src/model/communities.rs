//! Communities, channels, permissions, members and the rail's counters.

use super::{ChannelPreset, UserView};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunityRow {
    pub id: String,
    pub name: String,
    pub avatar_file_id: Option<String>,
    pub unread_count: u32,
    pub mention_count: u32,
}

/// Enums grow on the server, so each has a variant for what this build doesn't know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelKind {
    Text,
    Voice,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelRow {
    pub id: String,
    pub community_id: String,
    pub name: String,
    pub kind: ChannelKind,
    pub is_private: bool,
    pub position: i32,
    pub unread_count: u32,
    pub mention_count: u32,
    /// Who is in the channel, for a voice channel.
    pub voice_users: Vec<UserView>,
    /// Who of `voice_users` is deafened, by user id, from voice presence: known for rooms you are
    /// not in too.
    pub voice_deafened: Vec<String>,
    /// Who of `voice_users` a moderator has muted, by user id, from voice presence.
    pub voice_server_muted: Vec<String>,
    /// The gap the server enforces between this user's messages. 0 means none.
    pub slowmode_seconds: u32,
    /// `None` while they load, or if they failed to. Fail open then, as the web does: the server
    /// enforces them either way.
    pub permissions: Option<ChannelPermissions>,
    /// W5: the permission preset's label, for the channels tab.
    pub preset: ChannelPreset,
}

/// What this user may do in a channel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelPermissions {
    pub post: bool,
    pub attach: bool,
    pub react: bool,
    pub thread_reply: bool,
    pub connect: bool,
    pub speak: bool,
    pub video: bool,
    pub share: bool,
    pub manage_permissions: bool,
    /// Roles whose holders can post here, by rank, for the read-only notice.
    pub posting_role_names: Vec<String>,
    /// The end of this user's community timeout, if one is active.
    pub timed_out_until_ms: Option<i64>,
}

/// A custom emoji, so a UI can turn `SegKind::Emoji`'s id into a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmojiView {
    pub id: String,
    pub name: String,
    pub file_id: String,
}

/// A member's highest role other than the community's default. Lower positions rank higher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayRole {
    pub name: String,
    pub position: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberView {
    pub user: UserView,
    pub status: Option<String>,
    pub online: bool,
    /// Online, but idle: the server shows them away.
    pub idle: bool,
    pub display_role: Option<DisplayRole>,
    /// Every role they hold but the default Member one, highest first (the profile's "Roles").
    pub roles: Vec<DisplayRole>,
    /// W5: when they joined the community (`MembershipResponseDto.joinedAt`).
    pub joined_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemberList {
    pub members: Vec<MemberView>,
    /// The community has more members than core reads (1000), so this isn't all of them.
    pub truncated: bool,
}

/// The rail's counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RailCounts {
    pub dm_unread: u32,
    pub notifications_unread: u32,
}

/// The tray, dock and Inbox counters: unread DM messages, channel mentions and replies, and
/// incoming friend requests. The Inbox entry's own badge leaves the requests out: Friends counts
/// them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InboxUnread {
    pub direct_messages: u32,
    pub mentions: u32,
    pub friend_requests: u32,
    pub total: u32,
}

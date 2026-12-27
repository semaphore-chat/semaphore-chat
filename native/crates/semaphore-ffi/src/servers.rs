//! Several servers' views put together (`semaphore_core::servers::merge`). A server is named by
//! its id on this device.

use semaphore_core::friends::{FriendsList, FriendsTab};
use semaphore_core::inbox::InboxTab;
use semaphore_core::model::{
    CommunityRow, DmList, FriendsView, InboxUnread, LoadState, NotificationList,
};
use semaphore_core::servers::merge::{
    self, AllGroup, DockEntry, DockModel, FriendsGroup, MergedFriends, ServerCommunities,
    ServerFriends, ServerInbox, ServerState, ServerStatus, ServerUnread,
};
use semaphore_core::servers::{Pin, ServerId};

uniffi::custom_type!(ServerId, String, {
    remote,
    lower: |id| id.into(),
    try_lift: |id| ServerId::try_from(id).map_err(uniffi::deps::anyhow::Error::msg),
});

#[uniffi::remote(Enum)]
pub enum ServerState {
    Online,
    Offline,
    SignedOut,
    TooOld,
}

#[uniffi::remote(Record)]
pub struct ServerStatus {
    pub id: ServerId,
    pub name: String,
    pub state: ServerState,
    pub notifications: bool,
}

#[uniffi::remote(Record)]
pub struct InboxUnread {
    pub direct_messages: u32,
    pub mentions: u32,
    pub friend_requests: u32,
    pub total: u32,
}

#[uniffi::remote(Record)]
pub struct ServerInbox {
    pub server: ServerStatus,
    pub dms: DmList,
    pub notifications: NotificationList,
    pub page_failed: bool,
}

#[uniffi::remote(Record)]
pub struct ServerFriends {
    pub server: ServerStatus,
    pub view: FriendsView,
}

#[uniffi::remote(Record)]
pub struct ServerUnread {
    pub server: ServerStatus,
    pub unread: InboxUnread,
}

#[uniffi::remote(Record)]
pub struct ServerCommunities {
    pub server: ServerStatus,
    pub username: Option<String>,
    pub communities: Vec<CommunityRow>,
}

#[uniffi::remote(Record)]
pub struct FriendsGroup {
    pub server: ServerId,
    pub name: String,
    pub state: LoadState,
    pub list: FriendsList,
}

#[uniffi::remote(Record)]
pub struct MergedFriends {
    pub groups: Vec<FriendsGroup>,
    pub state: LoadState,
    pub any_friends: bool,
    pub online: u32,
    pub incoming: u32,
    pub notice: Option<String>,
    pub show_server: bool,
}

#[uniffi::remote(Record)]
pub struct DockEntry {
    pub server: ServerId,
    pub server_name: String,
    pub key: String,
    pub community: CommunityRow,
}

#[uniffi::remote(Record)]
pub struct DockModel {
    pub pins: Vec<DockEntry>,
    pub rest_mentions: u32,
    pub rest_unread: u32,
    pub show_server: bool,
}

#[uniffi::remote(Record)]
pub struct AllGroup {
    pub server: ServerId,
    pub name: String,
    pub username: Option<String>,
    pub state: ServerState,
    pub state_label: Option<String>,
    pub communities: Vec<CommunityRow>,
}

/// Which row comes where: its words are that server's `inbox_lines`.
#[derive(uniffi::Record)]
pub struct MergedRowRef {
    pub server: ServerId,
    /// Unlike any other server's.
    pub key: String,
    /// The key in that server's `inbox_lines` ("dm:<id>", "mention:<id>").
    pub row_key: String,
}

#[derive(uniffi::Record)]
pub struct MergedInbox {
    pub rows: Vec<MergedRowRef>,
    pub load_more: Vec<ServerId>,
    pub more_when_back: Vec<ServerId>,
    pub shown_to: Option<i64>,
    pub failed: Vec<ServerId>,
    pub dms: LoadState,
    pub mentions: LoadState,
    pub notice: Option<String>,
    pub show_server: bool,
}

/// A community on the dock, by id.
#[derive(uniffi::Record)]
pub struct DockPinRef {
    pub server: ServerId,
    pub community_id: String,
}

#[uniffi::export]
pub fn merge_inbox(tab: InboxTab, servers: Vec<ServerInbox>, shown_to: Option<i64>) -> MergedInbox {
    let merged = merge::merge_inbox(tab, &servers, shown_to);
    MergedInbox {
        rows: merged
            .rows
            .into_iter()
            .map(|row| MergedRowRef {
                server: row.server,
                key: row.key,
                row_key: row.row.key().to_owned(),
            })
            .collect(),
        load_more: merged.load_more,
        more_when_back: merged.more_when_back,
        shown_to: merged.shown_to,
        failed: merged.failed,
        dms: merged.dms,
        mentions: merged.mentions,
        notice: merged.notice,
        show_server: merged.show_server,
    }
}

#[uniffi::export]
pub fn merge_friends(tab: FriendsTab, query: String, servers: Vec<ServerFriends>) -> MergedFriends {
    merge::merge_friends(tab, &query, &servers)
}

#[uniffi::export]
pub fn badge_total(servers: Vec<ServerUnread>) -> InboxUnread {
    merge::badge_total(&servers)
}

#[uniffi::export]
pub fn default_pins(server: ServerId, communities: Vec<CommunityRow>) -> Vec<DockPinRef> {
    merge::default_pins(&server, &communities)
        .into_iter()
        .map(|pin| DockPinRef {
            server: pin.server,
            community_id: pin.community_id,
        })
        .collect()
}

#[uniffi::export]
pub fn dock_model(pins: Vec<DockPinRef>, servers: Vec<ServerCommunities>, limit: u32) -> DockModel {
    let pins: Vec<Pin> = pins
        .into_iter()
        .map(|pin| Pin {
            server: pin.server,
            community_id: pin.community_id,
            extra: Default::default(),
        })
        .collect();
    merge::dock_model(&pins, &servers, limit as usize)
}

#[uniffi::export]
pub fn all_sheet_model(servers: Vec<ServerCommunities>) -> Vec<AllGroup> {
    merge::all_sheet_model(&servers)
}

#[cfg(test)]
mod tests;

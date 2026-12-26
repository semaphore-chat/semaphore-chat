//! The inbox's, friends' and DM names' rules and words (`semaphore_core::inbox` and `friends`).
//! A whole list is worked out in one call.

use semaphore_core::friends::{self, FriendsList, FriendsTab, Tie};
use semaphore_core::inbox::{self, InboxRow, InboxTab, MentionItem};
use semaphore_core::model::{
    BlockedRow, DmRow, FriendRequestRow, FriendRow, FriendsView, FriendshipState, MessageLink,
    NotificationRow, UserView,
};

#[uniffi::remote(Enum)]
pub enum InboxTab {
    All,
    Messages,
    Mentions,
}

#[uniffi::remote(Record)]
pub struct MentionItem {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub author: Option<UserView>,
    pub at_ms: i64,
    pub read: bool,
    pub is_mention: bool,
    pub link: MessageLink,
    pub parent_message_id: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum FriendsTab {
    Online,
    All,
    Pending,
    Blocked,
}

#[uniffi::remote(Record)]
pub struct FriendsList {
    pub friends: Vec<FriendRow>,
    pub incoming: Vec<FriendRequestRow>,
    pub outgoing: Vec<FriendRequestRow>,
    pub blocked: Vec<BlockedRow>,
}

#[uniffi::remote(Record)]
pub struct Tie {
    pub user_id: String,
    pub blocked: bool,
    pub friendship: FriendshipState,
}

/// What one DM's inbox row says.
#[derive(uniffi::Record)]
pub struct DmLines {
    pub title: String,
    /// `None` with no messages.
    pub preview: Option<String>,
    /// The members' names, in the row's order.
    pub names: Vec<String>,
}

/// The inbox's rows from core's two lists.
#[derive(uniffi::Record)]
pub struct InboxLines {
    /// One per DM, in the order given.
    pub dms: Vec<DmLines>,
    /// The Mentions tab's rows, in the order given.
    pub mentions: Vec<MentionItem>,
    /// The keys of the All tab, newest first ("dm:<id>", "mention:<id>"). The other tabs are its
    /// parts.
    pub order: Vec<String>,
}

#[uniffi::export]
pub fn inbox_lines(
    dms: Vec<DmRow>,
    notifications: Vec<NotificationRow>,
    me: Option<String>,
) -> InboxLines {
    InboxLines {
        order: inbox::inbox_rows(InboxTab::All, &dms, &notifications)
            .iter()
            .map(|row: &InboxRow| row.key().to_owned())
            .collect(),
        dms: dms
            .iter()
            .map(|row| DmLines {
                title: inbox::dm_name(row).label(),
                preview: inbox::dm_preview(row, me.as_deref()),
                names: row.members.iter().map(inbox::user_name).collect(),
            })
            .collect(),
        mentions: notifications
            .iter()
            .filter_map(inbox::mention_item)
            .collect(),
    }
}

/// A DM's or group's one-line name, long member lists folded.
#[uniffi::export]
pub fn dm_label(row: DmRow) -> String {
    inbox::dm_name(&row).label()
}

/// A title and the line under it.
#[derive(uniffi::Record)]
pub struct EmptyWords {
    pub title: String,
    pub body: String,
}

fn words((title, body): (&str, &str)) -> EmptyWords {
    EmptyWords {
        title: title.to_owned(),
        body: body.to_owned(),
    }
}

#[uniffi::export]
pub fn inbox_empty_words(tab: InboxTab) -> EmptyWords {
    words(tab.empty())
}

#[uniffi::export]
pub fn inbox_failed_title(tab: InboxTab) -> String {
    match tab {
        InboxTab::Mentions => inbox::MENTIONS_FAILED,
        InboxTab::All | InboxTab::Messages => inbox::MESSAGES_FAILED,
    }
    .to_owned()
}

#[uniffi::export]
pub fn friends_empty_words(tab: FriendsTab) -> EmptyWords {
    words(tab.empty())
}

/// The tab whose empty state `tab` shows.
#[uniffi::export]
pub fn friends_empty_face(tab: FriendsTab, any_friends: bool) -> FriendsTab {
    tab.empty_face(any_friends)
}

#[uniffi::export]
pub fn friends_search_placeholder(tab: FriendsTab) -> String {
    tab.search_placeholder().to_owned()
}

#[uniffi::export]
pub fn friends_no_match(query: String) -> String {
    friends::no_match(&query)
}

#[uniffi::export]
pub fn friends_add_idle_text() -> String {
    friends::ADD_IDLE.to_owned()
}

#[uniffi::export]
pub fn friends_list(view: FriendsView, tab: FriendsTab, query: String) -> FriendsList {
    friends::friends_list(&view, tab, &query)
}

#[uniffi::export]
pub fn friends_online_count(view: FriendsView) -> u32 {
    friends::online_count(&view)
}

#[uniffi::export]
pub fn friend_ties(view: FriendsView) -> Vec<Tie> {
    friends::ties(&view)
}

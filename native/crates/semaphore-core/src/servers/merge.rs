//! What several servers' cores give, put together for the screens that show them all: one inbox,
//! one friends page, the badge, the dock and "All" (#1575). Pure over what each core already
//! answers; each server's own rows, order and words are [`crate::inbox`]'s and
//! [`crate::friends`]'s.
//!
//! Servers are taken in the order given (the list's), which settles ties. With one server every
//! result is what that core alone gives.

use super::{Pin, ServerId, scoped_tag};
use crate::friends::{FriendsList, FriendsTab, friends_list, online_count};
use crate::inbox::{InboxRow, InboxTab, inbox_rows};
use crate::model::{CommunityRow, DmList, FriendsView, InboxUnread, LoadState, NotificationList};
use std::borrow::Cow;

/// The settings list's group for what belongs to the app, not to one server.
pub const THIS_APP: &str = "This app";

/// What the Appearance page says with several servers: one theme, from the first server's account.
pub fn appearance_source(name: &str) -> String {
    format!("Colors follow your account on {name}.")
}

/// The most communities the dock holds.
pub const DOCK_PINS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerState {
    Online,
    /// Unreachable: what was loaded stays.
    Offline,
    SignedOut,
    /// Runs a version older than this app works with: not asked again until it is updated.
    TooOld,
}

impl ServerState {
    /// What a server's heading says beside its name; nothing when all is well.
    pub fn label(self) -> Option<&'static str> {
        match self {
            ServerState::Online => None,
            ServerState::Offline => Some("Reconnecting"),
            ServerState::SignedOut => Some("Signed out"),
            ServerState::TooOld => Some("Needs an update"),
        }
    }
}

/// One server, as the app knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStatus {
    pub id: ServerId,
    pub name: String,
    pub state: ServerState,
    /// This device's notification switch for it.
    pub notifications: bool,
}

/// "A", "A and B", "A, B and C".
fn name_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The one line over a combined list naming the servers it can't read; `None` when it can read
/// them all, and with one server (the app already says so there).
pub fn servers_notice<'a>(servers: impl IntoIterator<Item = &'a ServerStatus>) -> Option<String> {
    notice(&servers.into_iter().collect::<Vec<_>>(), &[])
}

/// [`servers_notice`], also naming the servers in `failed`: reached, but their list didn't load.
fn notice(servers: &[&ServerStatus], failed: &[ServerId]) -> Option<String> {
    if servers.len() < 2 {
        return None;
    }
    let names = |state: ServerState| {
        let names: Vec<&str> = servers
            .iter()
            .filter(|server| server.state == state)
            .map(|server| server.name.as_str())
            .collect();
        (!names.is_empty()).then(|| name_list(&names))
    };
    let failed: Vec<&str> = servers
        .iter()
        .filter(|server| failed.contains(&server.id))
        .map(|server| server.name.as_str())
        .collect();
    let too_old = servers.iter().filter(|s| s.state == ServerState::TooOld);
    let needs = if too_old.count() == 1 {
        "needs"
    } else {
        "need"
    };
    let lines: Vec<String> = [
        names(ServerState::Offline).map(|names| format!("Can't reach {names}.")),
        names(ServerState::TooOld).map(|names| format!("{names} {needs} an update.")),
        names(ServerState::SignedOut).map(|names| format!("Signed out of {names}.")),
        (!failed.is_empty()).then(|| format!("Can't load {}.", name_list(&failed))),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!lines.is_empty()).then(|| lines.join(" "))
}

/// The load of a combined list: ready as soon as one server's is, else loading while one is
/// still on its way, else the first failure. Only online servers count, if there are any.
fn combined_load<'a>(loads: impl Iterator<Item = (ServerState, &'a LoadState)>) -> LoadState {
    let loads: Vec<_> = loads.collect();
    let any_online = loads.iter().any(|(state, _)| *state == ServerState::Online);
    let counted = || {
        loads
            .iter()
            .filter(|(state, _)| !any_online || *state == ServerState::Online)
            .map(|(_, load)| *load)
    };
    counted()
        .find(|load| **load == LoadState::Ready)
        .or_else(|| counted().find(|load| **load == LoadState::Loading))
        .or_else(|| counted().next())
        .cloned()
        .unwrap_or_default()
}

/// What one server's core gives the inbox (`dm_list` and `notifications`).
#[derive(Debug, Clone)]
pub struct ServerInbox {
    pub server: ServerStatus,
    pub dms: DmList,
    pub notifications: NotificationList,
    /// Its last `load_more_notifications` failed.
    pub page_failed: bool,
}

impl ServerInbox {
    /// Its oldest loaded notification, when older ones are still to be loaded and can be: a
    /// server that isn't online, or whose last page failed, holds nothing back.
    fn floor(&self) -> Option<i64> {
        if !self.online() || !self.notifications.has_more || self.page_failed {
            return None;
        }
        self.notifications
            .rows
            .iter()
            .map(|row| row.created_at_ms)
            .min()
    }

    fn online(&self) -> bool {
        self.server.state == ServerState::Online
    }

    /// Online, and a list `tab` shows didn't load.
    fn failed(&self, tab: InboxTab) -> bool {
        let failed = |load: &LoadState| matches!(load, LoadState::Failed { .. });
        self.online()
            && (tab != InboxTab::Mentions && failed(&self.dms.state)
                || tab != InboxTab::Messages && failed(&self.notifications.state))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedRow {
    pub server: ServerId,
    /// Unlike any other server's: `<server>/<row key>`.
    pub key: String,
    pub row: InboxRow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedInbox {
    /// Newest first; at the same time, in the servers' order and then each server's own.
    pub rows: Vec<MergedRow>,
    /// The servers to read a page from (`load_more_notifications`) to see further down.
    pub load_more: Vec<ServerId>,
    /// With several servers, those that have more but are offline or signed out.
    pub more_when_back: Vec<ServerId>,
    /// How far down the list goes: hand it back as `shown_to` next time. `None` on the Messages
    /// tab and for a list with nothing in it and nothing to load.
    pub shown_to: Option<i64>,
    /// The online servers where a list of this tab's didn't load (`Core::retry_failed`).
    pub failed: Vec<ServerId>,
    /// The DM lists' load together, and the notifications'.
    pub dms: LoadState,
    pub mentions: LoadState,
    pub notice: Option<String>,
    /// Whether rows say which server they are from.
    pub show_server: bool,
}

/// A tab's rows from every server. With more than one, the list stops at the newest point where
/// some server still has notifications to load, so that its next page adds nothing above what is
/// on screen. (The Messages tab has no pages: every DM is loaded.)
///
/// `shown_to` is how far the list on screen goes ([`MergedInbox::shown_to`]; `None` for a new
/// screen). The list never stops above it, so it gets no shorter under the reader: the rows of a
/// server that comes back, or whose first page is late, can then appear above the oldest visible
/// row, in time order.
pub fn merge_inbox(tab: InboxTab, servers: &[ServerInbox], shown_to: Option<i64>) -> MergedInbox {
    let show_server = servers.len() > 1;
    let paged = tab != InboxTab::Messages;
    let cut = if paged && show_server {
        servers
            .iter()
            .filter_map(ServerInbox::floor)
            .max()
            .map(|floor| shown_to.map_or(floor, |shown| floor.min(shown)))
    } else {
        None
    };
    let mut rows: Vec<MergedRow> = servers
        .iter()
        .flat_map(|source| {
            let id = &source.server.id;
            inbox_rows(tab, &source.dms.rows, &source.notifications.rows)
                .into_iter()
                .map(move |row| MergedRow {
                    server: id.clone(),
                    key: scoped_tag(id, row.key()),
                    row,
                })
        })
        .filter(|merged| cut.is_none_or(|cut| merged.row.at_ms() >= cut))
        .collect();
    rows.sort_by_key(|merged| std::cmp::Reverse(merged.row.at_ms()));
    let has_more = |source: &&ServerInbox| paged && source.notifications.has_more;
    // One server is read whatever its state, as its own screen does.
    let readable = |source: &ServerInbox| !show_server || source.online();
    let load_more = servers
        .iter()
        .filter(has_more)
        .filter(|source| readable(source))
        // Not those that have loaded past where the list stops.
        .filter(|source| {
            source
                .floor()
                .is_none_or(|floor| cut.is_none_or(|cut| floor >= cut))
        })
        .map(|source| source.server.id.clone())
        .collect();
    let more_when_back = servers
        .iter()
        .filter(has_more)
        .filter(|source| !readable(source))
        .map(|source| source.server.id.clone())
        .collect();
    let reached = cut.or_else(|| rows.last().map(|merged| merged.row.at_ms()));
    let failed: Vec<ServerId> = servers
        .iter()
        .filter(|source| source.failed(tab))
        .map(|source| source.server.id.clone())
        .collect();
    let statuses: Vec<&ServerStatus> = servers.iter().map(|s| &s.server).collect();
    MergedInbox {
        rows,
        load_more,
        more_when_back,
        shown_to: [reached, shown_to]
            .into_iter()
            .flatten()
            .min()
            .filter(|_| paged),
        dms: combined_load(servers.iter().map(|s| (s.server.state, &s.dms.state))),
        mentions: combined_load(
            servers
                .iter()
                .map(|s| (s.server.state, &s.notifications.state)),
        ),
        notice: notice(&statuses, &failed),
        failed,
        show_server,
    }
}

/// What one server's core gives the friends page.
#[derive(Debug, Clone)]
pub struct ServerFriends {
    pub server: ServerStatus,
    pub view: FriendsView,
}

impl ServerFriends {
    /// Its lists as they may be shown: nobody on a server that can't be reached is known to be
    /// online.
    pub fn shown(&self) -> Cow<'_, FriendsView> {
        if self.server.state == ServerState::Online {
            return Cow::Borrowed(&self.view);
        }
        let mut view = self.view.clone();
        for row in &mut view.friends {
            (row.online, row.idle) = (false, false);
        }
        Cow::Owned(view)
    }
}

/// One server's part of the friends page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FriendsGroup {
    pub server: ServerId,
    pub name: String,
    pub state: LoadState,
    pub list: FriendsList,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedFriends {
    /// One per server, in the servers' order.
    pub groups: Vec<FriendsGroup>,
    pub state: LoadState,
    /// Anyone's friends at all, whatever the tab and search (`FriendsTab::empty_face`).
    pub any_friends: bool,
    pub online: u32,
    /// Requests waiting for an answer.
    pub incoming: u32,
    pub notice: Option<String>,
    pub show_server: bool,
}

/// A tab of the friends page, grouped by server. The same person on two servers is two rows.
pub fn merge_friends(tab: FriendsTab, query: &str, servers: &[ServerFriends]) -> MergedFriends {
    let sum = |count: fn(&FriendsView) -> u32| {
        servers
            .iter()
            .fold(0u32, |sum, s| sum.saturating_add(count(&s.shown())))
    };
    MergedFriends {
        groups: servers
            .iter()
            .map(|source| FriendsGroup {
                server: source.server.id.clone(),
                name: source.server.name.clone(),
                state: source.view.state.clone(),
                list: friends_list(&source.shown(), tab, query),
            })
            .collect(),
        state: combined_load(servers.iter().map(|s| (s.server.state, &s.view.state))),
        any_friends: servers.iter().any(|s| !s.view.friends.is_empty()),
        online: sum(online_count),
        incoming: sum(|view| u32::try_from(view.incoming.len()).unwrap_or(u32::MAX)),
        notice: servers_notice(servers.iter().map(|s| &s.server)),
        show_server: servers.len() > 1,
    }
}

/// One server's counters (`inbox_unread`).
#[derive(Debug, Clone)]
pub struct ServerUnread {
    pub server: ServerStatus,
    pub unread: InboxUnread,
}

/// The badge: the sum over the servers with notifications on. Not capped; the badge that draws
/// it says "99+".
pub fn badge_total(servers: &[ServerUnread]) -> InboxUnread {
    servers
        .iter()
        .filter(|source| source.server.notifications)
        .fold(InboxUnread::default(), |sum, source| InboxUnread {
            direct_messages: sum
                .direct_messages
                .saturating_add(source.unread.direct_messages),
            mentions: sum.mentions.saturating_add(source.unread.mentions),
            friend_requests: sum
                .friend_requests
                .saturating_add(source.unread.friend_requests),
            total: sum.total.saturating_add(source.unread.total),
        })
}

/// One server's communities (`communities`), or those last known.
#[derive(Debug, Clone)]
pub struct ServerCommunities {
    pub server: ServerStatus,
    /// Who is signed in there, for the heading.
    pub username: Option<String>,
    pub communities: Vec<CommunityRow>,
}

/// The pins a server's communities start with: the first six, in its order.
pub fn default_pins(server: &ServerId, communities: &[CommunityRow]) -> Vec<Pin> {
    communities
        .iter()
        .take(DOCK_PINS)
        .map(|community| Pin {
            server: server.clone(),
            community_id: community.id.clone(),
            extra: Default::default(),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockEntry {
    pub server: ServerId,
    pub server_name: String,
    /// Unlike any other server's: `<server>/<community id>`.
    pub key: String,
    pub community: CommunityRow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockModel {
    /// In the pins' order, at most the limit asked for.
    pub pins: Vec<DockEntry>,
    /// What waits in the communities that aren't on the dock, for the "All" button.
    pub rest_mentions: u32,
    pub rest_unread: u32,
    pub show_server: bool,
}

/// The dock, with room for `limit` pins and never more than [`DOCK_PINS`]. A pin whose community
/// isn't known (left, or not loaded) takes no place.
pub fn dock_model(pins: &[Pin], servers: &[ServerCommunities], limit: usize) -> DockModel {
    let limit = limit.min(DOCK_PINS);
    let mut shown: Vec<DockEntry> = Vec::new();
    for pin in pins {
        if shown.len() == limit {
            break;
        }
        let Some(source) = servers.iter().find(|s| s.server.id == pin.server) else {
            continue;
        };
        let Some(community) = source.communities.iter().find(|c| c.id == pin.community_id) else {
            continue;
        };
        let key = scoped_tag(&pin.server, &community.id);
        if shown.iter().any(|entry| entry.key == key) {
            continue;
        }
        shown.push(DockEntry {
            server: pin.server.clone(),
            server_name: source.server.name.clone(),
            key,
            community: community.clone(),
        });
    }
    let (mut rest_mentions, mut rest_unread) = (0u32, 0u32);
    for source in servers {
        for community in &source.communities {
            let key = scoped_tag(&source.server.id, &community.id);
            if shown.iter().all(|entry| entry.key != key) {
                rest_mentions = rest_mentions.saturating_add(community.mention_count);
                rest_unread = rest_unread.saturating_add(community.unread_count);
            }
        }
    }
    DockModel {
        pins: shown,
        rest_mentions,
        rest_unread,
        show_server: servers.len() > 1,
    }
}

/// One server's group in "All".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllGroup {
    pub server: ServerId,
    pub name: String,
    pub username: Option<String>,
    pub state: ServerState,
    /// [`ServerState::label`].
    pub state_label: Option<String>,
    pub communities: Vec<CommunityRow>,
}

/// "All": every community, grouped by server, each in its server's order. A server with none
/// keeps its heading.
pub fn all_sheet_model(servers: &[ServerCommunities]) -> Vec<AllGroup> {
    servers
        .iter()
        .map(|source| AllGroup {
            server: source.server.id.clone(),
            name: source.server.name.clone(),
            username: source.username.clone(),
            state: source.server.state,
            state_label: source.server.state.label().map(str::to_owned),
            communities: source.communities.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests;

//! The Friends screen's rules and words, as every client shows them: what each tab lists, in
//! which order, and where this user stands with someone. Pure over core's `FriendsView`.

use crate::inbox::user_name;
use crate::model::{
    BlockedRow, FriendRequestRow, FriendRow, FriendsView, FriendshipState, UserView,
};

/// The line under the add search before anything is typed.
pub const ADD_IDLE: &str = "Type part of a username. People you add get a request to accept.";

/// The page's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FriendsTab {
    #[default]
    Online,
    All,
    Pending,
    Blocked,
}

impl FriendsTab {
    pub const ALL: [FriendsTab; 4] = [
        FriendsTab::Online,
        FriendsTab::All,
        FriendsTab::Pending,
        FriendsTab::Blocked,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FriendsTab::Online => "Online",
            FriendsTab::All => "All",
            FriendsTab::Pending => "Pending",
            FriendsTab::Blocked => "Blocked",
        }
    }

    /// The tab whose empty state this one shows: with no friends at all, Online says what All
    /// does (and offers what it does), not that nobody is online.
    pub fn empty_face(self, any_friends: bool) -> FriendsTab {
        match self {
            FriendsTab::Online if !any_friends => FriendsTab::All,
            tab => tab,
        }
    }

    /// The title and hint of a tab with nothing to list.
    pub fn empty(self) -> (&'static str, &'static str) {
        match self {
            FriendsTab::Online => (
                "No friends online",
                "Nobody's around right now. Friends show up here when they come online.",
            ),
            FriendsTab::All => (
                "No friends yet",
                "Add someone by their username and they'll show up here once they accept.",
            ),
            FriendsTab::Pending => (
                "No pending requests",
                "Requests you send and receive wait here until someone answers.",
            ),
            FriendsTab::Blocked => (
                "You haven't blocked anyone",
                "People you block show up here. You can unblock them at any time.",
            ),
        }
    }

    /// What the search field over the tab says.
    pub fn search_placeholder(self) -> &'static str {
        match self {
            FriendsTab::Online | FriendsTab::All => "Search friends",
            FriendsTab::Pending => "Search requests",
            FriendsTab::Blocked => "Search blocked users",
        }
    }
}

/// When a search leaves a tab with nothing.
pub fn no_match(query: &str) -> String {
    format!("No one matches \u{201c}{}\u{201d}.", query.trim())
}

/// What a tab lists. Only the lists that tab has are filled.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FriendsList {
    /// Online and All: online first (idle included), then by name.
    pub friends: Vec<FriendRow>,
    /// Pending, in the server's order.
    pub incoming: Vec<FriendRequestRow>,
    pub outgoing: Vec<FriendRequestRow>,
    /// Blocked, in the server's order.
    pub blocked: Vec<BlockedRow>,
}

/// Whether `user`'s name or username has `query` (already trimmed and lower case) in it.
fn matches(user: &UserView, query: &str) -> bool {
    query.is_empty()
        || user.username.to_lowercase().contains(query)
        || user_name(user).to_lowercase().contains(query)
}

/// What `tab` lists of `view`, only those whose name or username has `query` in it (any case).
pub fn friends_list(view: &FriendsView, tab: FriendsTab, query: &str) -> FriendsList {
    let query = query.trim().to_lowercase();
    let mut list = FriendsList::default();
    let requests = |rows: &[FriendRequestRow]| {
        rows.iter()
            .filter(|row| matches(&row.user, &query))
            .cloned()
            .collect()
    };
    match tab {
        FriendsTab::Online | FriendsTab::All => {
            list.friends = view
                .friends
                .iter()
                .filter(|row| tab == FriendsTab::All || row.online)
                .filter(|row| matches(&row.user, &query))
                .cloned()
                .collect();
            list.friends
                .sort_by_cached_key(|row| (!row.online, user_name(&row.user).to_lowercase()));
        }
        FriendsTab::Pending => {
            list.incoming = requests(&view.incoming);
            list.outgoing = requests(&view.outgoing);
        }
        FriendsTab::Blocked => {
            list.blocked = view
                .blocked
                .iter()
                .filter(|row| matches(&row.user, &query))
                .cloned()
                .collect();
        }
    }
    list
}

/// How many friends are online (idle included).
pub fn online_count(view: &FriendsView) -> u32 {
    view.friends.iter().filter(|row| row.online).count() as u32
}

/// Where this user stands with one person on the friends lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tie {
    pub user_id: String,
    /// Blocking ends the rest, so it wins over a friendship the server is still ending.
    pub blocked: bool,
    pub friendship: FriendshipState,
}

/// Everyone on the lists, a person on two of them twice: blocked first, then friends, then
/// requests, so the first is their tie.
fn listed(view: &FriendsView) -> impl Iterator<Item = (&UserView, bool, FriendshipState)> {
    let blocked = view
        .blocked
        .iter()
        .map(|row| (&row.user, true, FriendshipState::None));
    let friends = view.friends.iter().map(|row| {
        let friendship_id = row.friendship_id.clone();
        (&row.user, false, FriendshipState::Friends { friendship_id })
    });
    let incoming = view.incoming.iter().map(|row| {
        let friendship_id = row.friendship_id.clone();
        (
            &row.user,
            false,
            FriendshipState::RequestReceived { friendship_id },
        )
    });
    let outgoing = view.outgoing.iter().map(|row| {
        let friendship_id = row.friendship_id.clone();
        (
            &row.user,
            false,
            FriendshipState::RequestSent { friendship_id },
        )
    });
    blocked.chain(friends).chain(incoming).chain(outgoing)
}

fn tie((user, blocked, friendship): (&UserView, bool, FriendshipState)) -> Tie {
    Tie {
        user_id: user.id.clone(),
        blocked,
        friendship,
    }
}

/// The tie with everyone on the lists, one each: blocked, else friends, else a request.
pub fn ties(view: &FriendsView) -> Vec<Tie> {
    let mut seen = std::collections::HashSet::new();
    listed(view)
        .filter(|(user, ..)| seen.insert(user.id.as_str()))
        .map(tie)
        .collect()
}

/// [`ties`] for one person, without working out everyone else's.
pub fn tie_with(view: &FriendsView, user_id: &str) -> Option<Tie> {
    listed(view).find(|(user, ..)| user.id == user_id).map(tie)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: &str, name: &str) -> UserView {
        UserView {
            id: id.to_owned(),
            username: id.to_owned(),
            display_name: Some(name.to_owned()),
            avatar_file_id: None,
        }
    }

    fn friend(id: &str, name: &str, online: bool) -> FriendRow {
        FriendRow {
            friendship_id: format!("f-{id}"),
            user: user(id, name),
            online,
            ..FriendRow::default()
        }
    }

    fn request(id: &str, name: &str) -> FriendRequestRow {
        FriendRequestRow {
            friendship_id: format!("r-{id}"),
            user: user(id, name),
            ..FriendRequestRow::default()
        }
    }

    fn view() -> FriendsView {
        FriendsView {
            friends: vec![
                friend("zed", "Zed", true),
                friend("bo", "bo", false),
                friend("ava", "Ava Stone", true),
            ],
            incoming: vec![request("cy", "Cy")],
            outgoing: vec![request("dee", "Dee")],
            blocked: vec![BlockedRow {
                user: user("eve", "Eve"),
                busy: false,
            }],
            ..FriendsView::default()
        }
    }

    fn ids(list: &FriendsList) -> Vec<String> {
        list.friends
            .iter()
            .map(|row| row.user.id.clone())
            .chain(list.incoming.iter().map(|row| row.user.id.clone()))
            .chain(list.outgoing.iter().map(|row| row.user.id.clone()))
            .chain(list.blocked.iter().map(|row| row.user.id.clone()))
            .collect()
    }

    #[test]
    fn each_tab_lists_its_own_online_first_then_by_name() {
        let view = view();
        let shown = |tab, query| ids(&friends_list(&view, tab, query));
        assert_eq!(shown(FriendsTab::Online, ""), ["ava", "zed"]);
        assert_eq!(shown(FriendsTab::All, ""), ["ava", "zed", "bo"]);
        assert_eq!(shown(FriendsTab::Pending, ""), ["cy", "dee"]);
        assert_eq!(shown(FriendsTab::Blocked, ""), ["eve"]);
        assert_eq!(online_count(&view), 2);
    }

    #[test]
    fn the_search_matches_name_or_username_on_every_tab() {
        let view = view();
        let shown = |tab, query| ids(&friends_list(&view, tab, query));
        assert_eq!(shown(FriendsTab::All, " STONE "), ["ava"]);
        assert_eq!(shown(FriendsTab::All, "bo"), ["bo"]);
        assert!(shown(FriendsTab::Online, "bo").is_empty());
        assert_eq!(shown(FriendsTab::Pending, "de"), ["dee"]);
        assert!(shown(FriendsTab::Blocked, "zz").is_empty());
        assert_eq!(no_match(" zz "), "No one matches \u{201c}zz\u{201d}.");
    }

    #[test]
    fn only_online_with_no_friends_borrows_alls_empty_state() {
        for tab in FriendsTab::ALL {
            assert_eq!(tab.empty_face(true), tab);
            let bare = if tab == FriendsTab::Online {
                FriendsTab::All
            } else {
                tab
            };
            assert_eq!(tab.empty_face(false), bare);
        }
    }

    #[test]
    fn everyone_has_one_tie_and_blocked_wins() {
        let mut view = view();
        view.blocked.push(BlockedRow {
            user: user("ava", "Ava Stone"),
            busy: false,
        });
        let ties = ties(&view);
        let of = |id: &str| {
            let mut found = ties.iter().filter(|tie| tie.user_id == id);
            let tie = found.next().cloned();
            assert!(found.next().is_none());
            tie
        };
        assert!(of("ava").unwrap().blocked);
        let friendship = |id: &str| of(id).unwrap().friendship;
        let sent = FriendshipState::RequestSent {
            friendship_id: "r-dee".to_owned(),
        };
        assert_eq!(friendship("dee"), sent);
        let received = FriendshipState::RequestReceived {
            friendship_id: "r-cy".to_owned(),
        };
        assert_eq!(friendship("cy"), received);
        let friends = FriendshipState::Friends {
            friendship_id: "f-zed".to_owned(),
        };
        assert_eq!(friendship("zed"), friends);
        assert_eq!(of("nobody"), None);
        for id in ["ava", "zed", "bo", "cy", "dee", "eve", "nobody"] {
            assert_eq!(tie_with(&view, id), of(id), "{id}");
        }
    }
}

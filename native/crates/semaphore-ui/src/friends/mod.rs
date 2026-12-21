//! The Friends page (`/friends`), after the Lounge canvas mock-up: a header with Online, All,
//! Pending and Blocked tabs and an "Add friend" button, a search over the list, and the list.
//! Reads `FriendsView`.
//!
//! - Online and All: friends grouped under their instance, each row with its presence dot, its
//!   status line ("seen 2h ago" when offline), Message and a More menu (View profile, Remove
//!   friend, Block; the last two ask first). Idle counts as online: an idle friend
//!   shows the away dot and "Idle", and stays in the Online tab.
//! - Pending: one list, Incoming (accept, decline) then Sent (cancel).
//! - Blocked: the people this user blocked, each with Unblock.
//! - Add friend (`AddFriendForm`): in place of the list, a user search on this instance with each
//!   match's state (Send request, Request sent, Accept, Friends) and the requests still waiting.
//!
//! Like every view here they emit what the user asked for; the owner calls core.

mod add;
mod panel;
#[cfg(feature = "stories")]
pub(crate) mod stories;
#[cfg(test)]
mod tests;

pub use add::{AddOutcome, MatchState, friendly_error, match_state};
pub use panel::{filter_friends, last_seen, request_date};

use crate::dms::picker::PickerModel;
use crate::messages::TimeFormat;
use crate::panel::PanelClock;
use gpui_kit::component::input::InputState;
use gpui_kit::*;
use semaphore_core::model::FriendsView;
use std::collections::HashSet;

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FriendsEvent {
    /// A friend's row or its Message button: the owner opens (or creates) the DM with them,
    /// `Core::create_dm(vec![user_id], None)`.
    Message {
        user_id: String,
    },
    /// "View profile" in a friend's menu.
    OpenProfile {
        user_id: String,
    },
    /// "Remove friend", confirmed.
    Remove {
        friendship_id: String,
    },
    /// "Block", confirmed: `Core::block_user`. The server ends the friendship with it.
    Block {
        user_id: String,
    },
    /// "Unblock" on the Blocked tab: `Core::unblock_user`.
    Unblock {
        user_id: String,
    },
    Accept {
        friendship_id: String,
    },
    Decline {
        friendship_id: String,
    },
    Cancel {
        friendship_id: String,
    },
    /// "Add friend" opened the search in the page. Nothing for the owner to do.
    AddFriend,
    /// The add friend search asked for something.
    Add(AddFriendEvent),
    /// The view failed and the user asked again: `Core::retry_failed`.
    Retry,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddFriendEvent {
    /// Debounced, as `UserPickerEvent::Search`: `Core::search_users(query, Some(25))`, answered
    /// with `FriendsPanel::set_add_results`.
    Search { query: String },
    /// "Send request" on a match: `Core::send_friend_request(user_id)`; answer with
    /// `FriendsPanel::set_add_outcome`.
    Send { user_id: String },
}

/// What the confirm dialog over the page is asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Confirming {
    Remove { friendship_id: String, name: String },
    Block { user_id: String, name: String },
}

pub struct FriendsPanel {
    view: FriendsView,
    tab: FriendsTab,
    /// "Add friend" is open in place of the list.
    adding: bool,
    /// The instance the friends live on, for the group header and the add search ("moss.social").
    instance: SharedString,
    /// The friend whose More menu is open, by friendship.
    menu: Option<String>,
    confirming: Option<Confirming>,
    /// The search over the list, made on first draw (it needs a window).
    search: Option<Entity<InputState>>,
    query: String,
    add: Option<Entity<AddFriendForm>>,
    /// Never offered by the add search: this user.
    excluded: Vec<String>,
    clock: PanelClock,
    time: TimeFormat,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FriendsEvent> for FriendsPanel {}

/// The add friend search: an instance chip, the username field, the matches with their states,
/// and the requests still waiting for an answer.
pub struct AddFriendForm {
    field: Entity<InputState>,
    model: PickerModel,
    debounce: Option<Task<()>>,
    view: FriendsView,
    instance: SharedString,
    /// Users a request is on its way to.
    sending: HashSet<String>,
    /// Users the server took a request to, until the requests are read again.
    sent: HashSet<String>,
    /// The last request's refusal, said as the web says it.
    error: Option<String>,
    clock: PanelClock,
    time: TimeFormat,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FriendsEvent> for AddFriendForm {}

impl FriendsPanel {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self {
            view: FriendsView::default(),
            tab: FriendsTab::Online,
            adding: false,
            instance: SharedString::default(),
            menu: None,
            confirming: None,
            search: None,
            query: String::new(),
            add: None,
            excluded: Vec::new(),
            clock: PanelClock::default(),
            time: TimeFormat::default(),
            _subscriptions: Vec::new(),
        }
    }

    /// `Core::friends`, read again on `ViewChanged { Friends }`.
    pub fn set_view(&mut self, view: FriendsView, cx: &mut Context<Self>) {
        if let Some(open) = &self.menu
            && !view.friends.iter().any(|row| &row.friendship_id == open)
        {
            self.menu = None;
        }
        if let Some(add) = &self.add {
            let view = view.clone();
            add.update(cx, |form, cx| form.set_view(view, cx));
        }
        self.view = view;
        cx.notify();
    }

    pub fn view(&self) -> &FriendsView {
        &self.view
    }

    /// Shows a tab, closing "Add friend".
    pub fn set_tab(&mut self, tab: FriendsTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.adding = false;
        self.menu = None;
        cx.notify();
    }

    pub fn tab(&self) -> FriendsTab {
        self.tab
    }

    pub fn adding(&self) -> bool {
        self.adding
    }

    /// Opens "Add friend" in place of the list, its field focused.
    pub fn open_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = true;
        self.menu = None;
        let form = self.add_form(window, cx);
        form.update(cx, |form, cx| form.focus_field(window, cx));
        cx.emit(FriendsEvent::AddFriend);
        cx.notify();
    }

    /// The instance's host, as the group header and the add search name it.
    pub fn set_instance(&mut self, host: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.instance = host.into();
        if let Some(add) = &self.add {
            let host = self.instance.clone();
            add.update(cx, |form, cx| form.set_instance(host, cx));
        }
        cx.notify();
    }

    /// Users the add search never offers: this user.
    pub fn set_excluded(&mut self, user_ids: Vec<String>, cx: &mut Context<Self>) {
        self.excluded = user_ids.clone();
        if let Some(add) = &self.add {
            add.update(cx, |form, cx| form.set_excluded(user_ids, cx));
        }
    }

    /// What "Today" and "seen 2h ago" are measured from. The real clock unless a story fixes it.
    pub fn set_clock(&mut self, clock: PanelClock, cx: &mut Context<Self>) {
        self.clock = clock;
        if let Some(add) = &self.add {
            add.update(cx, |form, _| form.clock = clock);
        }
        cx.notify();
    }

    /// The zone a request's date past a week is written in: the app's, unless a story fixes it.
    pub fn set_time(&mut self, time: TimeFormat, cx: &mut Context<Self>) {
        self.time = time;
        if let Some(add) = &self.add {
            add.update(cx, |form, _| form.time = time);
        }
        cx.notify();
    }

    /// Requests sent to this user, for a badge on whatever opens this page.
    pub fn incoming_count(&self) -> usize {
        self.view.incoming.len()
    }

    /// What `Core::search_users` returned for `query`.
    pub fn set_add_results(
        &mut self,
        query: &str,
        results: Result<Vec<semaphore_core::model::UserView>, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(add) = &self.add {
            add.update(cx, |form, cx| form.set_results(query, results, cx));
        }
    }

    /// Where the request to `user_id` got to.
    pub fn set_add_outcome(&mut self, user_id: &str, outcome: AddOutcome, cx: &mut Context<Self>) {
        if let Some(add) = &self.add {
            add.update(cx, |form, cx| form.set_outcome(user_id, outcome, cx));
        }
    }

    /// The add search, made the first time it is wanted.
    pub fn add_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<AddFriendForm> {
        if let Some(add) = &self.add {
            return add.clone();
        }
        let (view, instance, excluded, clock, time) = (
            self.view.clone(),
            self.instance.clone(),
            self.excluded.clone(),
            self.clock,
            self.time,
        );
        let form = cx.new(|cx| {
            let mut form = AddFriendForm::new(window, cx);
            form.view = view;
            form.instance = instance;
            form.clock = clock;
            form.time = time;
            form.model.set_excluded(excluded);
            form
        });
        self._subscriptions
            .push(cx.subscribe(&form, |_, _, event: &FriendsEvent, cx| {
                cx.emit(event.clone());
            }));
        self.add = Some(form.clone());
        form
    }

    /// The list's search field, made the first time the page is drawn.
    pub(crate) fn search_field(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(search) = &self.search {
            return search.clone();
        }
        let field = cx.new(|cx| InputState::new(window, cx));
        self._subscriptions.push(
            cx.subscribe_in(&field, window, |panel, field, event, _, cx| {
                if let gpui_kit::component::input::InputEvent::Change = event {
                    panel.query = field.read(cx).value().trim().to_owned();
                    cx.notify();
                }
            }),
        );
        self.search = Some(field.clone());
        field
    }

    /// Filters the list as if `query` were typed: for stories and tests.
    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.search_field(window, cx);
        field.update(cx, |field, cx| {
            field.set_value(query.to_owned(), window, cx)
        });
        self.query = query.trim().to_owned();
        cx.notify();
    }

    /// Opens a friend's More menu: for stories.
    pub fn open_menu(&mut self, friendship_id: &str, cx: &mut Context<Self>) {
        self.menu = Some(friendship_id.to_owned());
        cx.notify();
    }

    /// Asks to remove or block: for stories and the menu.
    pub(crate) fn confirm(&mut self, confirming: Confirming, cx: &mut Context<Self>) {
        self.menu = None;
        self.confirming = Some(confirming);
        cx.notify();
    }

    /// The Block confirm for a friend, as their menu's "Block" opens it: for stories.
    pub fn confirm_block(&mut self, user_id: &str, cx: &mut Context<Self>) {
        let Some(row) = self.view.friends.iter().find(|row| row.user.id == user_id) else {
            return;
        };
        let name = crate::dms::names::user_name(&row.user);
        self.confirm(
            Confirming::Block {
                user_id: user_id.to_owned(),
                name,
            },
            cx,
        );
    }
}

/// The toast a failed friend action shows, named from `view` as it was when the user asked (the
/// change may have taken the row away since): "Couldn't block aiko. Try again." `None` for
/// events that change nothing on the server, or whose screens say it themselves (Add friend).
pub fn failure_message(event: &FriendsEvent, view: &FriendsView) -> Option<String> {
    use crate::dms::names::user_name;
    let by_user = |user_id: &str| {
        view.friends
            .iter()
            .map(|row| &row.user)
            .chain(view.blocked.iter().map(|row| &row.user))
            .chain(view.incoming.iter().map(|row| &row.user))
            .chain(view.outgoing.iter().map(|row| &row.user))
            .find(|user| user.id == user_id)
            .map(user_name)
    };
    let by_friendship = |friendship_id: &str| {
        view.friends
            .iter()
            .find(|row| row.friendship_id == friendship_id)
            .map(|row| &row.user)
            .or_else(|| {
                view.incoming
                    .iter()
                    .chain(view.outgoing.iter())
                    .find(|row| row.friendship_id == friendship_id)
                    .map(|row| &row.user)
            })
            .map(user_name)
    };
    let someone = |name: Option<String>| name.unwrap_or_else(|| "this person".to_owned());
    let what = match event {
        FriendsEvent::Block { user_id } => format!("block {}", someone(by_user(user_id))),
        FriendsEvent::Unblock { user_id } => format!("unblock {}", someone(by_user(user_id))),
        FriendsEvent::Remove { friendship_id } => format!(
            "remove {} from your friends",
            someone(by_friendship(friendship_id))
        ),
        FriendsEvent::Accept { friendship_id } => format!(
            "accept {}'s friend request",
            someone(by_friendship(friendship_id))
        ),
        FriendsEvent::Decline { friendship_id } => format!(
            "decline {}'s friend request",
            someone(by_friendship(friendship_id))
        ),
        FriendsEvent::Cancel { friendship_id } => format!(
            "cancel your friend request to {}",
            someone(by_friendship(friendship_id))
        ),
        _ => return None,
    };
    Some(format!("Couldn't {what}. Try again."))
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}

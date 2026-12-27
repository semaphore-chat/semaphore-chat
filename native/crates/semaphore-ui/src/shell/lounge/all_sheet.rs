//! The "All communities" sheet the dock's All button opens (design §3.2, the web's
//! `AllCommunitiesSheet`): the instance heading, every community as a row with its state line, a
//! filter field above eight communities, "Create a community" when you may, and the foot.
//!
//! Native's foot (B10 decision): Notifications at every width until the unified inbox (B14) takes
//! it over, because the old rail's bell is gone; on a phone also Settings, Your profile and Sign
//! out… (a phone has no user card). One keyboard list over the rows.

use super::lines::{
    ALL_LABEL, CommunityState, FILTER_ANNOUNCE_DELAY_MS, FILTER_THRESHOLD, filter_announcement,
    matches_filter, mention_text, notification_count_text, state_line,
};
use super::{Face, IdAct, Rows, ServerAct, ServerIdAct, column, focused, text_line};
use crate::kit::{
    Avatar, AvatarShape, AvatarSize, Badge, BadgeTone, ControlSize, FieldShape, Icon, IconButton,
    ListRow, RowSize, ServerHeading, ServerMark, Sheet, SheetCloseReason, TextField,
};
use crate::shell::ServerAction;
use crate::shell::servers::server_menu;
use crate::theme::SemTheme;
use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::servers::merge::ServerState;
use semaphore_core::servers::{ServerId, scoped_tag};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{self as t, LAYOUT_GUTTER, SPACE_MD, SPACE_XS};
use std::rc::Rc;

/// A community in the sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetCommunity {
    pub id: String,
    pub name: String,
    pub file: Option<String>,
    pub mentions: u32,
    pub new_messages: bool,
    /// Your call is in this community.
    pub in_your_call: bool,
}

/// One server's group, while there are two or more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetGroup {
    pub server: ServerId,
    pub mark: ServerMark,
    pub username: Option<String>,
    /// "Reconnecting" or "Signed out"; nothing when all is well.
    pub state: Option<String>,
    pub communities: Vec<SheetCommunity>,
    /// This device's notification switch for it.
    pub notifications: bool,
    pub signed_out: bool,
}

/// A row at the sheet's foot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootRow {
    /// Another server, beside those there.
    AddServer,
    Create,
    Notifications,
    Settings,
    Profile,
    /// The instance admin, for someone allowed in (the phone's stand-in for the account menu's).
    Admin,
    SignOut,
}

impl FootRow {
    /// The row's id in the list and its element id: `sheet-<id>`.
    pub fn id(self) -> &'static str {
        match self {
            FootRow::AddServer => "add-server",
            FootRow::Create => "create-community",
            FootRow::Notifications => "notifications",
            FootRow::Settings => "settings",
            FootRow::Profile => "profile",
            FootRow::Admin => "admin",
            FootRow::SignOut => "sign-out",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FootRow::AddServer => "Add a server",
            FootRow::Create => "Create a community",
            FootRow::Notifications => "Notifications",
            FootRow::Settings => "Settings",
            FootRow::Profile => "Your profile",
            FootRow::Admin => "Admin",
            FootRow::SignOut => "Sign out…",
        }
    }

    fn icon(self) -> LoungeIcon {
        match self {
            FootRow::AddServer => LoungeIcon::Plus,
            FootRow::Create => LoungeIcon::Plus,
            FootRow::Notifications => LoungeIcon::Bell,
            FootRow::Settings => LoungeIcon::Settings,
            FootRow::Profile => LoungeIcon::User,
            FootRow::Admin => LoungeIcon::Shield,
            FootRow::SignOut => LoungeIcon::LogOut,
        }
    }
}

/// The foot's rows: Create when you may, Notifications always, the phone's account rows (Admin
/// among them when `admin`: the account menu isn't drawn on a phone).
pub fn foot_rows(can_create: bool, phone: bool, admin: bool) -> Vec<FootRow> {
    let mut rows = vec![FootRow::AddServer];
    if can_create {
        rows.push(FootRow::Create);
    }
    rows.push(FootRow::Notifications);
    if phone {
        rows.extend([FootRow::Settings, FootRow::Profile]);
        if admin {
            rows.push(FootRow::Admin);
        }
        rows.push(FootRow::SignOut);
    }
    rows
}

/// The id of a community's row: `sheet-community-<id>`.
pub fn sheet_row_id(community_id: &str) -> String {
    format!("sheet-community-{community_id}")
}

type ServerMenuAct = Rc<dyn Fn(&ServerId, ServerAction, &mut Window, &mut App)>;
type ServerToggle = Rc<dyn Fn(Option<ServerId>, &mut Window, &mut App)>;
type CloseAct = Rc<dyn Fn(SheetCloseReason, &mut Window, &mut App)>;
type FootAct = Rc<dyn Fn(FootRow, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct AllCommunitiesSheet {
    instance: SharedString,
    username: Option<SharedString>,
    communities: Vec<SheetCommunity>,
    current: Option<String>,
    can_create: bool,
    face: Face,
    filter: Option<Entity<InputState>>,
    phone_foot: bool,
    admin: bool,
    notification_count: u32,
    on_close: Option<CloseAct>,
    on_community: Option<IdAct>,
    on_foot: Option<FootAct>,
    groups: Option<(Vec<SheetGroup>, ServerId)>,
    on_server_community: Option<ServerIdAct>,
    on_server: Option<ServerAct>,
    sole: Option<(ServerId, bool)>,
    menu_open: Option<ServerId>,
    on_menu_toggle: Option<ServerToggle>,
    on_server_action: Option<ServerMenuAct>,
}

impl AllCommunitiesSheet {
    /// `instance` heads the sheet ("moss.social"), `username` under it ("as alexk").
    pub fn new(
        instance: impl Into<SharedString>,
        communities: Vec<SheetCommunity>,
        face: Face,
    ) -> Self {
        Self {
            instance: instance.into(),
            username: None,
            communities,
            current: None,
            can_create: false,
            face,
            filter: None,
            phone_foot: false,
            admin: false,
            notification_count: 0,
            on_close: None,
            on_community: None,
            on_foot: None,
            groups: None,
            on_server_community: None,
            on_server: None,
            sole: None,
            menu_open: None,
            on_menu_toggle: None,
            on_server_action: None,
        }
    }

    /// Several servers: these groups stand in place of the one heading and list. `on_screen` is
    /// the server whose community may be current.
    pub fn groups(mut self, groups: Vec<SheetGroup>, on_screen: ServerId) -> Self {
        self.groups = Some((groups, on_screen));
        self
    }

    pub fn on_server_community(
        mut self,
        handler: impl Fn(&ServerId, &str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_server_community = Some(Rc::new(handler));
        self
    }

    /// A group's "Open" or "Sign in" row: the server with nothing else to press (signed out, or none yet).
    pub fn on_server(
        mut self,
        handler: impl Fn(&ServerId, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_server = Some(Rc::new(handler));
        self
    }

    /// With one server: its id and notification switch, for the menu beside its name.
    pub fn sole_server(mut self, sole: Option<(ServerId, bool)>) -> Self {
        self.sole = sole;
        self
    }

    /// The server menus: whose is open, and who hears it opening, closing and being picked from.
    pub fn server_menus(
        mut self,
        open: Option<ServerId>,
        toggle: impl Fn(Option<ServerId>, &mut Window, &mut App) + 'static,
        act: impl Fn(&ServerId, ServerAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.menu_open = open;
        self.on_menu_toggle = Some(Rc::new(toggle));
        self.on_server_action = Some(Rc::new(act));
        self
    }

    pub fn username(mut self, username: Option<impl Into<SharedString>>) -> Self {
        self.username = username.map(Into::into);
        self
    }

    pub fn current(mut self, id: Option<String>) -> Self {
        self.current = id;
        self
    }

    pub fn can_create(mut self, can: bool) -> Self {
        self.can_create = can;
        self
    }

    /// The filter field's state; the field shows above `FILTER_THRESHOLD` communities. The owner
    /// keeps it (and re-renders on its changes).
    pub fn filter(mut self, state: &Entity<InputState>) -> Self {
        self.filter = Some(state.clone());
        self
    }

    /// The phone's foot: Settings, Your profile and Sign out… too.
    pub fn phone_foot(mut self, phone: bool) -> Self {
        self.phone_foot = phone;
        self
    }

    /// Admin in the phone's foot: you may open the instance admin.
    pub fn admin(mut self, admin: bool) -> Self {
        self.admin = admin;
        self
    }

    /// Unread notifications, on the Notifications row.
    pub fn notification_count(mut self, count: u32) -> Self {
        self.notification_count = count;
        self
    }

    pub fn on_close(
        mut self,
        handler: impl Fn(SheetCloseReason, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    pub fn on_community(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_community = Some(Rc::new(handler));
        self
    }

    pub fn on_foot(mut self, handler: impl Fn(FootRow, &mut Window, &mut App) + 'static) -> Self {
        self.on_foot = Some(Rc::new(handler));
        self
    }
}

/// The button that opens a server's menu, with the menu while it is open.
fn server_menu_button(
    server: &ServerId,
    name: &str,
    notifications: bool,
    signed_out: bool,
    open: bool,
    toggle: ServerToggle,
    act: ServerMenuAct,
) -> Div {
    let of = server.clone();
    let press = toggle.clone();
    let button = IconButton::new(
        SharedString::from(format!("server-menu-{server}")),
        LoungeIcon::Ellipsis,
        format!("{name}, server menu"),
    )
    .size(ControlSize::Sm)
    .on_click(move |_, window, cx| press((!open).then(|| of.clone()), window, cx));
    let menu = open.then(|| {
        let (of, close, picked) = (server.clone(), toggle.clone(), toggle);
        let menu = server_menu(
            name,
            notifications,
            signed_out,
            Rc::new(move |action, window, cx| {
                picked(None, window, cx);
                act(&of, action, window, cx)
            }),
        )
        .on_close(move |_, window, cx| close(None, window, cx));
        div().absolute().top_full().right_0().child(
            deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(px(LAYOUT_GUTTER))
                    .child(div().occlude().child(menu)),
            )
            // Over the sheet, whose own priority is higher than a menu's usual one.
            .with_priority(POPUP_PRIORITY),
        )
    });
    div().relative().flex_none().child(button).children(menu)
}

impl RenderOnce for AllCommunitiesSheet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let secondary = cx.sem().role.text_secondary;
        let total = match &self.groups {
            Some((groups, _)) => groups.iter().map(|group| group.communities.len()).sum(),
            None => self.communities.len(),
        };
        let filtering = total > FILTER_THRESHOLD;
        let query = match (&self.filter, filtering) {
            (Some(state), true) => state.read(cx).value().to_string(),
            _ => String::new(),
        };
        let ready = matches!(self.face, Face::Ready) || self.groups.is_some();
        let shown: Vec<Entry> = match &self.groups {
            Some((groups, on_screen)) => grouped_entries(groups, on_screen, &query),
            None if ready => self
                .communities
                .iter()
                .filter(|community| matches_filter(&community.name, &query))
                .map(|community| Entry::Community {
                    key: community.id.clone(),
                    server: None,
                    community: community.clone(),
                })
                .collect(),
            None => Vec::new(),
        };
        let found = shown
            .iter()
            .filter(|entry| matches!(entry, Entry::Community { .. }))
            .count();
        speak_filter_result(filtering && ready, &query, found, window, cx);
        let current = match &self.groups {
            Some((_, on_screen)) => self.current.as_deref().map(|id| scoped_tag(on_screen, id)),
            None => self.current.clone(),
        };
        let foot = foot_rows(self.can_create, self.phone_foot, self.admin);
        // The body's scroll, kept while the sheet is open: rows that take focus are brought into
        // view, and the current community is in the middle when the list first shows.
        let scroll = window
            .use_keyed_state("all-communities-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let rows = Rows::new(
            "all-communities-list",
            shown
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Community { key, community, .. } => {
                        Some((key.clone(), community.name.clone()))
                    }
                    Entry::Open { key, label, .. } => Some((key.clone(), (*label).to_owned())),
                    Entry::Heading(_) => None,
                })
                .chain(
                    foot.iter()
                        .map(|row| (row.id().to_owned(), row.label().to_owned())),
                )
                .collect(),
            current.clone(),
            Some(scroll.clone()),
            window,
            cx,
        );
        let current_shown = current.as_deref().filter(|current| {
            shown
                .iter()
                .any(|entry| matches!(entry, Entry::Community { key, .. } if key == current))
        });
        rows.centre_once(current_shown, window, cx);

        let community_rows: Vec<AnyElement> = shown
            .iter()
            .map(|entry| {
                let (key, server, community) = match entry {
                    Entry::Heading(group) => {
                        let mut heading = ServerHeading::new(group.mark.clone())
                            .username(group.username.clone())
                            .state(group.state.clone());
                        if let (Some(toggle), Some(act)) =
                            (&self.on_menu_toggle, &self.on_server_action)
                        {
                            heading = heading.end(server_menu_button(
                                &group.server,
                                &group.mark.name,
                                group.notifications,
                                group.signed_out,
                                self.menu_open.as_ref() == Some(&group.server),
                                toggle.clone(),
                                act.clone(),
                            ));
                        }
                        return heading.into_any_element();
                    }
                    Entry::Open { key, server, label } => {
                        let (open, server) = (self.on_server.clone(), server.clone());
                        let row = ListRow::new(SharedString::from(sheet_row_id(key)), *label)
                            .leading(Icon::new(LoungeIcon::LogOut))
                            .on_click(move |window, cx| {
                                if let Some(open) = &open {
                                    open(&server, window, cx);
                                }
                            });
                        return focused(row, &rows, key, cx).into_any_element();
                    }
                    Entry::Community {
                        key,
                        server,
                        community,
                    } => (key, server, community),
                };
                let state = CommunityState {
                    mentions: community.mentions,
                    new_messages: community.new_messages,
                    in_your_call: community.in_your_call,
                };
                let open = self.on_community.clone();
                let open_on = self.on_server_community.clone();
                let id = community.id.clone();
                let of = server.clone();
                let mut row = ListRow::new(
                    SharedString::from(sheet_row_id(key)),
                    community.name.clone(),
                )
                .size(RowSize::Lg)
                .secondary(state_line(&state))
                .selected(current.as_deref() == Some(key.as_str()))
                .unread(community.mentions > 0 || community.new_messages)
                .leading(
                    Avatar::new(community.name.clone())
                        .shape(AvatarShape::Rounded)
                        .file(community.file.as_deref())
                        .of_server(server.clone())
                        .decorative(true),
                )
                .on_click(move |window, cx| match (&of, &open_on, &open) {
                    (Some(server), Some(open), _) => open(server, &id, window, cx),
                    (None, _, Some(open)) => open(&id, window, cx),
                    _ => {}
                });
                if community.mentions > 0 {
                    row = row.trailing(
                        Badge::new(mention_text(community.mentions))
                            .count(community.mentions)
                            .tone(BadgeTone::Danger)
                            .decorative(true),
                    );
                    // The state line says the mentions, unless the call takes it.
                    if community.in_your_call {
                        row = row.trailing_label(mention_text(community.mentions));
                    }
                }
                focused(row, &rows, key, cx).into_any_element()
            })
            .collect();
        let no_match = (filtering && ready && found == 0).then(|| {
            text_line(
                t::TEXT_BODY,
                format!("No community called “{}”", query.trim()),
            )
            .text_color(secondary)
        });
        let empty = if self.can_create {
            "You're not in any community yet. Create one, or join one with an invite link."
        } else {
            "You're not in any community yet. Join one with an invite link."
        };
        // With several servers the groups say their own states, so the list is always drawn.
        let face = match self.groups {
            Some(_) => Face::Ready,
            None => self.face,
        };
        let list = face
            .view("all-communities-load")
            .lines(4)
            .empty(empty)
            .error_title("Couldn't load your communities")
            .content(column().children(community_rows).children(no_match));

        let foot_rows: Vec<AnyElement> = foot
            .iter()
            .map(|&foot_row| {
                let act = self.on_foot.clone();
                let mut row = ListRow::new(
                    SharedString::from(format!("sheet-{}", foot_row.id())),
                    foot_row.label(),
                )
                .leading(Icon::new(foot_row.icon()))
                .on_click(move |window, cx| {
                    if let Some(act) = &act {
                        act(foot_row, window, cx);
                    }
                });
                if foot_row == FootRow::Notifications
                    && let Some(words) = notification_count_text(self.notification_count)
                {
                    row = row
                        .trailing(
                            Badge::new(words.clone())
                                .count(self.notification_count)
                                .tone(BadgeTone::Danger)
                                .decorative(true),
                        )
                        .trailing_label(words);
                }
                focused(row, &rows, foot_row.id(), cx)
            })
            .collect();

        let heading = self.groups.is_none().then(|| {
            let mut heading = ListRow::new("all-communities-instance", self.instance.clone())
                .leading(
                    Avatar::new(self.instance.clone())
                        .size(AvatarSize::Sm)
                        .shape(AvatarShape::Rounded)
                        .decorative(true),
                );
            if let Some(username) = &self.username {
                heading = heading.secondary(format!("as {username}"));
            }
            if let (Some((server, notifications)), Some(toggle), Some(act)) =
                (&self.sole, &self.on_menu_toggle, &self.on_server_action)
            {
                heading = heading.trailing(server_menu_button(
                    server,
                    &self.instance,
                    *notifications,
                    false,
                    self.menu_open.as_ref() == Some(server),
                    toggle.clone(),
                    act.clone(),
                ));
            }
            heading
        });
        let top = column().gap(px(SPACE_MD)).children(heading).when_some(
            self.filter.clone().filter(|_| filtering),
            |top, state| {
                top.child(
                    TextField::new("all-communities-filter", &state, "Find a community")
                        .label_hidden()
                        .shape(FieldShape::Round)
                        .start_icon(LoungeIcon::Search)
                        .placeholder("Find a community"),
                )
            },
        );
        let body = rows.keys(column().gap(px(SPACE_XS)).child(list).children(foot_rows));
        let on_close = self.on_close.clone();
        Sheet::new("all-communities", ALL_LABEL)
            .scroll_handle(&scroll)
            .top(top)
            .body(body)
            .on_request_close(move |reason, window, cx| {
                if let Some(close) = &on_close {
                    close(reason, window, cx);
                }
            })
    }
}

/// A line of the sheet's list.
enum Entry {
    Heading(Box<SheetGroup>),
    Community {
        /// The row's id in the keyboard list and, after `sheet-community-`, its element's.
        key: String,
        /// Its server, with several.
        server: Option<ServerId>,
        community: SheetCommunity,
    },
    /// A server with no community to press.
    Open {
        key: String,
        server: ServerId,
        label: &'static str,
    },
}

/// The row of a server with no community to press: it shows that server's screens.
fn open_server_label(state: Option<&str>) -> &'static str {
    if state.is_some() && state == ServerState::SignedOut.label() {
        "Sign in"
    } else {
        "Open"
    }
}

/// Each server's heading and its communities that match; a group the filter empties goes.
fn grouped_entries(groups: &[SheetGroup], on_screen: &ServerId, query: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    for group in groups {
        let shown: Vec<&SheetCommunity> = group
            .communities
            .iter()
            .filter(|community| matches_filter(&community.name, query))
            .collect();
        if shown.is_empty() && !query.is_empty() {
            continue;
        }
        entries.push(Entry::Heading(Box::new(group.clone())));
        if group.communities.is_empty() && group.server != *on_screen {
            entries.push(Entry::Open {
                key: scoped_tag(&group.server, "open"),
                server: group.server.clone(),
                label: open_server_label(group.state.as_deref()),
            });
        }
        entries.extend(shown.into_iter().map(|community| Entry::Community {
            key: scoped_tag(&group.server, &community.id),
            server: Some(group.server.clone()),
            community: community.clone(),
        }));
    }
    entries
}

/// What the filter last said, and the pause before it says the next.
#[derive(Default)]
struct FilterSpeech {
    query: String,
    pause: Option<Task<()>>,
}

/// Says the filter's result once typing pauses (`FILTER_ANNOUNCE_DELAY_MS`): the count, or that
/// nothing matches, as the web's sheet does. A cleared field says nothing.
fn speak_filter_result(
    filtering: bool,
    query: &str,
    count: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let state = window.use_keyed_state("all-communities-filter-speech", cx, |_, _| {
        FilterSpeech::default()
    });
    let query = query.trim().to_owned();
    if !filtering || state.read(cx).query == query {
        return;
    }
    let words = (!query.is_empty()).then(|| filter_announcement(&query, count));
    let pause = words.map(|words| {
        window.spawn(cx, async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(FILTER_ANNOUNCE_DELAY_MS))
                .await;
            cx.update(|window, cx| {
                crate::kit::announce(words, crate::kit::Politeness::Polite, window, cx)
            })
            .ok();
        })
    });
    state.update(cx, |state, _| {
        state.query = query;
        state.pause = pause;
    });
}

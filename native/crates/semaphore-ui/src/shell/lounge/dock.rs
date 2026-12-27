//! The community switcher in the frame's dock slot (design §3.1, the web's `ShellDock`): Home, the
//! Inbox, every community the server lists for this user (a mention count, or the new-messages dot), and
//! "All communities", which opens the sheet. The kit's Dock makes it one keyboard list. On a phone
//! ThreeIslands puts it at the bottom edge; at compact and wide above the left island.

use super::lines::{ALL_LABEL, DOCK_LABEL};
use super::{Act, IdAct, ServerIdAct};
use crate::kit::ReorderAct;
use crate::kit::{
    AvatarSize, CountMeaning, Dock, DockDivider, DockEntry, DockItem, IconButton,
    IconButtonVariant, ServerMark, Skeleton, count_words,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::servers::{ServerId, scoped_tag};
use semaphore_design::LoungeIcon;

/// A community on the dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockCommunity {
    pub id: String,
    pub name: String,
    /// The community's picture (a file id).
    pub file: Option<String>,
    /// Mentions in its channels: the count on the item.
    pub mentions: u32,
    /// Unread messages that do not mention you: the dot (the count wins).
    pub new_messages: bool,
}

/// A pin on the dock while there are two or more servers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockPin {
    pub server: ServerId,
    pub mark: ServerMark,
    pub community: DockCommunity,
    /// Its server can't be reached.
    pub reconnecting: bool,
}

/// What waits in the communities that aren't on the dock, for the "All" button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DockRest {
    pub mentions: u32,
    pub unread: u32,
}

/// What the dock marks as current, from the route.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DockCurrent {
    Community(String),
    Inbox,
    Home,
    #[default]
    None,
}

/// The communities' load, as the dock shows it: placeholders while loading; after a failed first
/// load only Inbox and All (the owner's toast offers to try again).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockStatus {
    Loading,
    Error,
    Ready,
}

/// The id of a community's dock item: what the slice E2E steps click.
pub fn dock_item_id(community_id: &str) -> String {
    format!("community-{community_id}")
}

/// How many placeholder circles stand for the communities while they load.
const SKELETONS: usize = 3;

#[derive(IntoElement)]
pub struct ShellDock {
    communities: Vec<DockCommunity>,
    current: DockCurrent,
    inbox_count: u32,
    status: DockStatus,
    pins: Option<(Vec<DockPin>, ServerId)>,
    rest: DockRest,
    on_server_community: Option<ServerIdAct>,
    on_reorder: Option<ReorderAct>,
    on_home: Option<Act>,
    on_inbox: Option<Act>,
    on_all: Option<Act>,
    on_community: Option<IdAct>,
}

impl ShellDock {
    pub fn new(communities: Vec<DockCommunity>, current: DockCurrent, status: DockStatus) -> Self {
        Self {
            communities,
            current,
            inbox_count: 0,
            status,
            pins: None,
            rest: DockRest::default(),
            on_server_community: None,
            on_reorder: None,
            on_home: None,
            on_inbox: None,
            on_all: None,
            on_community: None,
        }
    }

    /// Several servers: these pins stand in place of the communities. `on_screen` is the server
    /// whose community may be current.
    pub fn pins(mut self, pins: Vec<DockPin>, rest: DockRest, on_screen: ServerId) -> Self {
        self.pins = Some((pins, on_screen));
        self.rest = rest;
        self
    }

    /// A pin dragged onto another, both by their dock keys.
    pub fn on_reorder(
        mut self,
        handler: impl Fn(&str, &str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_reorder = Some(std::rc::Rc::new(handler));
        self
    }

    pub fn on_server_community(
        mut self,
        handler: impl Fn(&ServerId, &str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_server_community = Some(std::rc::Rc::new(handler));
        self
    }

    /// DM unread plus channel mentions (design PA-6, `lines::inbox_count`).
    pub fn inbox_count(mut self, count: u32) -> Self {
        self.inbox_count = count;
        self
    }

    pub fn on_home(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_home = Some(std::rc::Rc::new(handler));
        self
    }

    pub fn on_inbox(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_inbox = Some(std::rc::Rc::new(handler));
        self
    }

    /// Opens the "All communities" sheet, whose state is the frame's.
    pub fn on_all(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_all = Some(std::rc::Rc::new(handler));
        self
    }

    pub fn on_community(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_community = Some(std::rc::Rc::new(handler));
        self
    }
}

impl RenderOnce for ShellDock {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let shown: &[DockCommunity] = if self.status == DockStatus::Ready {
            &self.communities
        } else {
            &[]
        };
        let (shown, pins): (&[DockCommunity], _) = match &self.pins {
            Some(pins) => (&[], Some(pins)),
            None => (shown, None),
        };
        let loading = self.status == DockStatus::Loading && pins.is_none();
        let has_items =
            !shown.is_empty() || loading || pins.is_some_and(|(pins, _)| !pins.is_empty());
        let on_home = self.on_home.clone();
        let home = IconButton::new("dock-home", LoungeIcon::House, "Home")
            .variant(IconButtonVariant::Soft)
            .current(self.current == DockCurrent::Home)
            .on_click(move |_, window, cx| {
                if let Some(open) = &on_home {
                    open(window, cx);
                }
            });
        let on_inbox = self.on_inbox.clone();
        let inbox = IconButton::new("dock-inbox", LoungeIcon::Inbox, "Inbox")
            .variant(IconButtonVariant::Primary)
            .badge(
                self.inbox_count,
                count_words(self.inbox_count, CountMeaning::Unread),
            )
            .current(self.current == DockCurrent::Inbox)
            .on_click(move |_, window, cx| {
                if let Some(open) = &on_inbox {
                    open(window, cx);
                }
            });
        let on_all = self.on_all.clone();
        let all = IconButton::new("dock-all", LoungeIcon::LayoutGrid, ALL_LABEL)
            .variant(IconButtonVariant::Soft)
            .on_click(move |_, window, cx| {
                if let Some(open) = &on_all {
                    open(window, cx);
                }
            });
        let all = match self.rest {
            DockRest {
                mentions: 0,
                unread: 0,
            } => all,
            DockRest {
                mentions: 0,
                unread,
            } => all.badge(unread, count_words(unread, CountMeaning::Unread)),
            DockRest { mentions, .. } => {
                all.badge(mentions, count_words(mentions, CountMeaning::Mentions))
            }
        };
        let mut dock = Dock::new("shell-dock", DOCK_LABEL)
            .start(DockEntry::button("home", home))
            .start(DockEntry::button("inbox", inbox));
        if has_items {
            dock = dock.start(DockDivider);
        }
        if loading {
            dock = dock.items((0..SKELETONS).map(|index| {
                DockEntry::Element(
                    Skeleton::circle(("dock-skeleton", index), AvatarSize::Md).into_any_element(),
                )
            }));
        }
        let items: Vec<DockEntry> = shown
            .iter()
            .map(|community| {
                let open = self.on_community.clone();
                let id = community.id.clone();
                DockItem::new(community.id.clone(), community.name.clone())
                    .id(SharedString::from(dock_item_id(&community.id)))
                    .file(community.file.clone().map(SharedString::from))
                    .current(self.current == DockCurrent::Community(community.id.clone()))
                    .unread(community.mentions)
                    .meaning(CountMeaning::Mentions)
                    .new_messages(community.new_messages)
                    .on_click(move |window, cx| {
                        if let Some(open) = &open {
                            open(&id, window, cx);
                        }
                    })
                    .into()
            })
            .collect();
        dock = dock.items(items);
        if let Some((pins, on_screen)) = pins {
            let items: Vec<DockEntry> = pins
                .iter()
                .map(|pin| {
                    let open = self.on_server_community.clone();
                    let (server, id) = (pin.server.clone(), pin.community.id.clone());
                    let key = scoped_tag(&server, &id);
                    let current = pin.server == *on_screen
                        && self.current == DockCurrent::Community(id.clone());
                    DockItem::new(key.clone(), pin.community.name.clone())
                        .id(SharedString::from(dock_item_id(&key)))
                        .file(pin.community.file.clone().map(SharedString::from))
                        .files_of(Some(server.clone()))
                        .server(pin.mark.clone())
                        .current(current)
                        .unread(pin.community.mentions)
                        .meaning(CountMeaning::Mentions)
                        .new_messages(pin.community.new_messages)
                        .reconnecting(pin.reconnecting)
                        .when_some(self.on_reorder.clone(), |item, reorder| {
                            item.reorder(reorder)
                        })
                        .on_click(move |window, cx| {
                            if let Some(open) = &open {
                                open(&server, &id, window, cx);
                            }
                        })
                        .into()
                })
                .collect();
            dock = dock.items(items);
        }
        if has_items {
            dock = dock.end(DockDivider);
        }
        dock.end(DockEntry::button("all", all))
    }
}

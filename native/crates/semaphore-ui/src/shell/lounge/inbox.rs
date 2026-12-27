//! The inbox (design §3, the web's `InboxLeft`, `InboxRows` and `DmConversationScreen`): one list
//! of conversations and mentions on the left, the open conversation in the centre, and the other
//! person's profile or the group's members on the right.
//!
//! - [`InboxLeft`]: the All / Messages / Mentions tabs and one keyboard list, newest first. A
//!   conversation opens its own route; a mention opens the channel at its message.
//! - [`InboxHome`]: the quiet centre while no conversation is open ("Your inbox").
//! - [`DmAside`]: a 1:1's other person, or a group's members.
//!
//! The model is pure ([`inbox_rows`], [`inbox_counts`], [`mention_item`], [`inbox_time`]) so tests
//! pin the tabs, ordering, badge sum and mention wording without a window.

use super::lines::{MemberGroups, group_summaries};
use super::{Act, Face, MemberSummary, MembersIsland, Retry, Rows, column, focused};
use crate::dms::face::presence_of;
use crate::dms::names::{dm_name, user_name};
use crate::kit::tipped_mark;
use crate::kit::{
    Avatar, AvatarSize, AvatarStack, Badge, Button, ButtonSize, ChatPane, ControlSize, IconButton,
    IconButtonVariant, ListRow, RowSize, ServerDot, ServerMark, Skeleton, StackPerson, TabItem,
    Tabs, Variant, spacing, text,
};
use crate::messages::TimeFormat;
use crate::panel::common::design_icon;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use jiff::ToSpan as _;
use semaphore_core::inbox::{MENTIONS_FAILED, MESSAGES_FAILED, dm_preview};
use semaphore_core::model::{
    DmList, DmPresence, DmRow, LoadState, MessageLink, NotificationList, ProfileView, UserView,
    VoiceRoom, VoiceStatus, VoiceView,
};
use semaphore_core::servers::ServerId;
use semaphore_core::servers::merge::MergedInbox;
use semaphore_design::lounge::ICON_SM;
use semaphore_design::{LoungeIcon, person_colour};
use std::rc::Rc;

// ---------------------------------------------------------------------------------------------
// The model

pub use semaphore_core::inbox::{
    InboxRow, InboxTab, MentionItem, inbox_rows, is_mention_notification, mention_item,
};

pub const INBOX_TABS: [InboxTab; 3] = [InboxTab::All, InboxTab::Messages, InboxTab::Mentions];

/// Unread messages in DMs and groups, channel mentions, and their sum (the inbox badge;
/// design F5: a DM is counted once).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InboxCounts {
    pub direct_messages: u32,
    pub mentions: u32,
    pub total: u32,
}

/// The tab counts: every unread DM, plus the channel mentions core counts. Pure.
pub fn inbox_counts(dms: &[DmRow], mentions: u32) -> InboxCounts {
    let direct_messages = dms
        .iter()
        .fold(0u32, |sum, row| sum.saturating_add(row.unread));
    InboxCounts {
        direct_messages,
        mentions,
        total: unread_total(direct_messages, mentions),
    }
}

/// What the list shows of its loads: an error wins, then loading; with everything settled the rows
/// decide between empty and ready. Pure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboxLoad {
    Loading,
    Empty,
    Error(String),
    Ready,
}

/// The load a tab shows: Messages reads the DM list alone, Mentions the notifications alone, All
/// both. Pure.
pub fn tab_load(tab: InboxTab, dm: &LoadState, mentions: &LoadState, has_rows: bool) -> InboxLoad {
    match tab {
        InboxTab::All => inbox_load(dm, mentions, has_rows),
        InboxTab::Messages => inbox_load(dm, &LoadState::Ready, has_rows),
        InboxTab::Mentions => inbox_load(&LoadState::Ready, mentions, has_rows),
    }
}

pub fn inbox_load(dm: &LoadState, mentions: &LoadState, has_rows: bool) -> InboxLoad {
    let failure = |state: &LoadState| match state {
        LoadState::Failed { error } => Some(error.line().to_owned()),
        _ => None,
    };
    if let Some(message) = failure(dm).or_else(|| failure(mentions)) {
        return InboxLoad::Error(message);
    }
    if matches!(dm, LoadState::Loading) || matches!(mentions, LoadState::Loading) {
        return InboxLoad::Loading;
    }
    if has_rows {
        InboxLoad::Ready
    } else {
        InboxLoad::Empty
    }
}

/// A row's time, as Discord's lists show it: the clock today, "Yesterday", the day this year
/// ("Nov 3"), else with the year. Pure.
pub fn inbox_time(time: &TimeFormat, ms: i64) -> String {
    let now = time.day(time.now.now_ms());
    let day = time.day(ms);
    if day == now {
        time.clock(ms)
    } else if now.checked_sub(1.day()).ok() == Some(day) {
        "Yesterday".to_owned()
    } else if day.year() == now.year() {
        time.format_at(ms, "%b %-d")
    } else {
        time.format_at(ms, "%b %-d, %Y")
    }
}

/// "1 new message", "4 new messages". Pure.
pub fn new_messages(count: u32) -> String {
    if count == 1 {
        "1 new message".to_owned()
    } else {
        format!("{count} new messages")
    }
}

/// A DM row's second line. Pure.
pub fn dm_preview_line(row: &DmRow, me: Option<&str>) -> String {
    dm_preview(row, me).unwrap_or_else(|| "No messages yet".to_owned())
}

/// The DM whose call this device is in (connecting or connected). Pure.
pub fn dm_in_call(voice: &VoiceView) -> Option<String> {
    match &voice.room {
        Some(VoiceRoom::Dm { dm_group_id }) if voice.status != VoiceStatus::Disconnected => {
            Some(dm_group_id.clone())
        }
        _ => None,
    }
}

/// The Friends row's accessible name: "Friends", or with the pending requests "Friends, 2 pending
/// requests". Pure.
pub fn friends_label(requests: u32) -> String {
    match requests {
        0 => "Friends".to_owned(),
        1 => "Friends, 1 pending request".to_owned(),
        count => format!("Friends, {count} pending requests"),
    }
}

/// The Friends row's name with how many friends are online: "Friends, 7 online, 2 pending
/// requests".
pub fn friends_row_label(online: u32, requests: u32) -> String {
    let label = friends_label(requests);
    if online == 0 {
        return label;
    }
    match label.split_once(", ") {
        Some((name, rest)) => format!("{name}, {online} online, {rest}"),
        None => format!("{label}, {online} online"),
    }
}

/// A conversation row's accessible name, carrying what its trailing slot shows. Pure.
pub fn dm_row_label(row: &DmRow, me: Option<&str>) -> String {
    let mut parts = vec![dm_name(row).full];
    if row.unread > 0 {
        parts.push(new_messages(row.unread));
    }
    if !row.is_group {
        parts.push(
            match (row.online, row.idle) {
                (false, _) => "offline",
                (true, true) => "idle",
                (true, false) => "online",
            }
            .to_owned(),
        );
    }
    if let Some(last) = &row.last_message
        && !last.text.trim().is_empty()
    {
        parts.push(dm_preview_line(row, me));
    }
    parts.join(", ")
}

/// The badge's sum: unread DMs plus channel mentions, a DM counted once. The dock and the inbox
/// tabs both read this (design F5, PA-6).
pub fn badge_sum(dms: &[DmRow], mentions: u32) -> u32 {
    inbox_counts(dms, mentions).total
}

/// The one sum behind every inbox count: the dock's badge, the All tab and [`badge_sum`]. Never
/// wraps. Pure.
pub fn unread_total(dm_unread: u32, mentions: u32) -> u32 {
    dm_unread.saturating_add(mentions)
}

// ---------------------------------------------------------------------------------------------
// The left island

/// What the inbox asks of its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboxLeftEvent {
    /// A tab was chosen.
    Tab(InboxTab),
    /// A conversation's row: open its route.
    OpenDm { dm_id: String },
    /// A mention's row: mark it read and open its message.
    OpenMention {
        notification_id: String,
        link: MessageLink,
        parent_message_id: Option<String>,
    },
    /// A mention row's dismiss button: take it off the list without opening it.
    DismissMention { notification_id: String },
    /// The header's pencil.
    NewMessage,
    /// The Friends row above the list: open `Route::Friends`.
    OpenFriends,
    /// Mentions: "Load more" at the end of the loaded notifications.
    LoadMore,
    /// Mentions: "Mark all read".
    MarkAllRead,
    /// A failed load's Try again.
    Retry,
    /// With several servers, what a row asks of the server it is from.
    On {
        server: ServerId,
        event: Box<InboxLeftEvent>,
    },
}

/// One server, as its rows are drawn (#1575).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxServer {
    pub id: ServerId,
    pub mark: ServerMark,
    /// The user signed in there.
    pub me: Option<String>,
    /// Whether it can be reached: if not, nobody on it shows as online.
    pub reached: bool,
}

/// The one inbox of several servers, as the owner put it together
/// (`semaphore_core::servers::merge::merge_inbox`). With one server there is none.
#[derive(Debug, Clone, PartialEq)]
pub struct InboxServers {
    /// The server on screen: only its conversation is the current row.
    pub current: ServerId,
    pub merged: MergedInbox,
    pub servers: Vec<InboxServer>,
    /// Unread messages and mentions on every server, for the tabs' counts.
    pub direct_messages: u32,
    pub mentions: u32,
    pub friend_requests: u32,
    pub friends_online: u32,
    /// The DM whose call this device is in, and its server.
    pub in_call: Option<(ServerId, String)>,
}

/// The longest server name a row's second line starts with.
const ROW_SERVER_CHARS: usize = 16;

fn short_name(name: &str) -> String {
    if name.chars().count() <= ROW_SERVER_CHARS {
        return name.to_owned();
    }
    let cut: String = name.chars().take(ROW_SERVER_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Where a row is drawn from, and what it is called there.
struct At {
    /// Its key in the keyboard list.
    key: String,
    /// What tells its element ids from another server's: empty with one server.
    scope: String,
    server: Option<InboxServer>,
    selected: bool,
    in_call: bool,
    me: Option<String>,
}

impl At {
    fn server_id(&self) -> Option<ServerId> {
        self.server.as_ref().map(|server| server.id.clone())
    }

    /// `event`, for the row's own server.
    fn event(server: Option<ServerId>, event: InboxLeftEvent) -> InboxLeftEvent {
        match server {
            Some(server) => InboxLeftEvent::On {
                server,
                event: Box::new(event),
            },
            None => event,
        }
    }

    /// The row's avatar, with its server's dot when there are several.
    fn marked(&self, face: AnyElement) -> AnyElement {
        match &self.server {
            Some(server) => div()
                .relative()
                .child(face)
                .child(
                    div()
                        .absolute()
                        .top(-spacing(0.5))
                        .left(-spacing(0.5))
                        .child(ServerDot::new(server.mark.clone())),
                )
                .into_any_element(),
            None => face,
        }
    }

    /// The row's second line, led by its server's name.
    fn line(&self, preview: &str) -> String {
        match &self.server {
            Some(server) => format!("{} · {preview}", short_name(&server.mark.name)),
            None => preview.to_owned(),
        }
    }

    fn label(&self, label: String) -> String {
        match &self.server {
            Some(server) => format!("{label}, on {}", server.mark.name),
            None => label,
        }
    }
}

/// The inbox's left island: tabs with their counts, and one keyboard list (design "Left island,
/// inbox").
pub struct InboxLeft {
    tab: InboxTab,
    dms: DmList,
    notifications: NotificationList,
    /// The mentions core counts (`Core::inbox_unread().mentions`), the Mentions tab's count.
    mention_count: u32,
    /// Friend requests waiting for an answer: the Friends row's badge.
    friend_requests: u32,
    /// Friends online (idle included): "7 online" on the Friends row.
    friends_online: u32,
    /// The Friends page is open: its row is the selected pill.
    friends_open: bool,
    /// A `load_more_notifications` is on its way: "Load more" shows its spinner.
    loading_more: bool,
    selected: Option<String>,
    /// The conversation whose call this device is in: its row carries a phone.
    in_call: Option<String>,
    me: Option<String>,
    clock: TimeFormat,
    scroll: ScrollHandle,
    /// Every server's rows, while there are two or more.
    servers: Option<Rc<InboxServers>>,
}

impl EventEmitter<InboxLeftEvent> for InboxLeft {}

impl InboxLeft {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self {
            tab: InboxTab::All,
            dms: DmList::default(),
            notifications: NotificationList::default(),
            mention_count: 0,
            friend_requests: 0,
            friends_online: 0,
            friends_open: false,
            loading_more: false,
            selected: None,
            in_call: None,
            me: None,
            clock: TimeFormat::default(),
            scroll: ScrollHandle::new(),
            servers: None,
        }
    }

    /// The one inbox of several servers, drawn in place of this server's own rows.
    pub fn set_servers(&mut self, servers: Option<Rc<InboxServers>>, cx: &mut Context<Self>) {
        if self.servers != servers {
            self.servers = servers;
            cx.notify();
        }
    }

    /// What the list draws from several servers.
    pub fn servers(&self) -> Option<&InboxServers> {
        self.servers.as_deref()
    }

    /// The list's scroll, shared by the servers' copies of this list: opening another server's
    /// row leaves it where it was.
    pub fn set_scroll(&mut self, scroll: ScrollHandle) {
        self.scroll = scroll;
    }

    pub fn tab(&self) -> InboxTab {
        self.tab
    }

    /// `Core::dm_list()` and this user's id (a group's preview says "You: ").
    pub fn set_dms(&mut self, dms: DmList, me: Option<String>, cx: &mut Context<Self>) {
        self.dms = dms;
        self.me = me;
        cx.notify();
    }

    /// `Core::notifications()` and `Core::inbox_unread().mentions`.
    pub fn set_notifications(
        &mut self,
        notifications: NotificationList,
        mentions: u32,
        cx: &mut Context<Self>,
    ) {
        self.notifications = notifications;
        self.mention_count = mentions;
        cx.notify();
    }

    /// The incoming friend requests (`Core::friends().incoming.len()`), the Friends row's badge.
    pub fn set_friend_requests(&mut self, count: u32, cx: &mut Context<Self>) {
        if self.friend_requests != count {
            self.friend_requests = count;
            cx.notify();
        }
    }

    /// Friends online now (`Core::friends()` rows with `online`), for "7 online".
    pub fn set_friends_online(&mut self, count: u32, cx: &mut Context<Self>) {
        if self.friends_online != count {
            self.friends_online = count;
            cx.notify();
        }
    }

    /// Whether the Friends page is the route: its row is then the selected pill.
    pub fn set_friends_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.friends_open != open {
            self.friends_open = open;
            cx.notify();
        }
    }

    /// A page of older notifications is loading.
    pub fn set_loading_more(&mut self, loading: bool, cx: &mut Context<Self>) {
        if self.loading_more != loading {
            self.loading_more = loading;
            cx.notify();
        }
    }

    /// The conversation open beside the list: its row is the current one.
    pub fn set_selected(&mut self, selected: Option<String>, cx: &mut Context<Self>) {
        if self.selected != selected {
            self.selected = selected;
            cx.notify();
        }
    }

    /// The DM whose call this device is in, if any.
    pub fn set_in_call(&mut self, dm_id: Option<String>, cx: &mut Context<Self>) {
        if self.in_call != dm_id {
            self.in_call = dm_id;
            cx.notify();
        }
    }

    pub fn set_tab(&mut self, tab: InboxTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            cx.notify();
        }
    }

    /// The app's display clock: what "Today" is and what the rows' times are measured from.
    pub fn set_time(&mut self, time: TimeFormat, cx: &mut Context<Self>) {
        self.clock = time;
        cx.notify();
    }

    /// Emits after this update: a handler may navigate, which comes back to this view.
    fn emit_soon(&mut self, event: InboxLeftEvent, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        cx.defer(move |cx| {
            view.update(cx, |_, cx| cx.emit(event)).ok();
        });
    }

    fn counts(&self) -> InboxCounts {
        match &self.servers {
            Some(servers) => InboxCounts {
                direct_messages: servers.direct_messages,
                mentions: servers.mentions,
                total: unread_total(servers.direct_messages, servers.mentions),
            },
            None => inbox_counts(&self.dms.rows, self.mention_count),
        }
    }

    /// The tab's rows, each with where it is from.
    fn placed_rows(&self) -> Vec<(At, InboxRow)> {
        let (rows, servers): (Vec<(String, Option<ServerId>, InboxRow)>, _) = match &self.servers {
            Some(servers) => (
                servers
                    .merged
                    .rows
                    .iter()
                    .map(|row| (row.key.clone(), Some(row.server.clone()), row.row.clone()))
                    .collect(),
                Some(servers),
            ),
            None => (
                inbox_rows(self.tab, &self.dms.rows, &self.notifications.rows)
                    .into_iter()
                    .map(|row| (row.key().to_owned(), None, row))
                    .collect(),
                None,
            ),
        };
        rows.into_iter()
            .map(|(key, server, row)| {
                let dm = match &row {
                    InboxRow::Dm { dm, .. } => Some(dm.id.as_str()),
                    InboxRow::Mention { .. } => None,
                };
                let server = server.and_then(|id| {
                    servers?
                        .servers
                        .iter()
                        .find(|server| server.id == id)
                        .cloned()
                });
                // The conversation and the call are one server's: the same id elsewhere is not.
                let here = match (&server, servers) {
                    (Some(server), Some(all)) => server.id == all.current,
                    _ => true,
                };
                let in_call = match (&server, servers) {
                    (Some(server), Some(all)) => all
                        .in_call
                        .as_ref()
                        .is_some_and(|(on, call)| *on == server.id && dm == Some(call)),
                    _ => dm.is_some() && self.in_call.as_deref() == dm,
                };
                let at = At {
                    scope: server
                        .as_ref()
                        .map(|server| format!("{}-", server.id))
                        .unwrap_or_default(),
                    selected: here && dm.is_some() && self.selected.as_deref() == dm,
                    in_call,
                    me: match &server {
                        Some(server) => server.me.clone(),
                        None => self.me.clone(),
                    },
                    server,
                    key,
                };
                (at, row)
            })
            .collect()
    }

    fn avatar(&self, user: &UserView, presence: Option<crate::kit::Presence>) -> Avatar {
        Avatar::new(user_name(user))
            .size(AvatarSize::Md)
            .file(user.avatar_file_id.as_deref())
            .colour(person_colour(Some(user.id.as_str())))
            .presence(presence)
            .decorative(true)
    }

    fn group_avatar(&self, row: &DmRow, at: &At) -> AvatarStack {
        AvatarStack::new(
            ElementId::Name(format!("inbox-stack-{}{}", at.scope, row.id).into()),
            row.members
                .iter()
                .map(|member| {
                    StackPerson::new(user_name(member))
                        .id(member.id.clone())
                        .colour(person_colour(Some(member.id.as_str())))
                        .file(member.avatar_file_id.as_deref())
                })
                .collect(),
        )
        .max(2)
        .size(AvatarSize::Sm)
        .of_server(at.server_id())
    }

    fn dm_row(&self, row: &DmRow, at: &At, rows: &Rows, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let selected = at.selected;
        let name = dm_name(row);
        let in_call = at.in_call;
        let preview = at.line(&dm_preview_line(row, at.me.as_deref()));
        let time = row
            .last_message
            .as_ref()
            .map(|last| inbox_time(&self.clock, last.sent_at_ms))
            .unwrap_or_default();
        let leading: AnyElement = if row.is_group || row.members.is_empty() {
            self.group_avatar(row, at).into_any_element()
        } else {
            self.avatar(
                &row.members[0],
                (!row.is_group && at.server.as_ref().is_none_or(|server| server.reached))
                    .then(|| presence_of(row.online, row.idle)),
            )
            .of_server(at.server_id())
            .into_any_element()
        };
        let leading = at.marked(leading);
        // The time over the badge, as Discord's dense list: side by side, the two leave too
        // little of the island for a group's name.
        let trailing: AnyElement = {
            let mut line = div().flex().flex_col().items_end().gap(px(2.));
            if !time.is_empty() {
                line = line.child(
                    text(Variant::Caption, time)
                        .text_color(if selected {
                            sem.role.text
                        } else {
                            sem.role.text_secondary
                        })
                        .whitespace_nowrap(),
                );
            }
            if in_call || row.unread > 0 {
                let mut marks = div().flex().items_center().gap(spacing(0.5));
                if in_call {
                    // A selected row is the accent pill: green would not read on it.
                    marks = marks.child(tipped_mark(
                        SharedString::from(format!("dm-call-mark-{}{}", at.scope, row.id)),
                        design_icon(
                            LoungeIcon::Phone,
                            ICON_SM,
                            if selected {
                                sem.role.on_accent
                            } else {
                                sem.role.positive
                            },
                        ),
                        "You're in this call",
                    ));
                }
                if row.unread > 0 {
                    marks = marks.child(
                        Badge::new(new_messages(row.unread))
                            .count(row.unread)
                            .tone(crate::kit::BadgeTone::Danger)
                            .decorative(true),
                    );
                }
                line = line.child(marks);
            }
            line.into_any_element()
        };
        let id = row.id.clone();
        let mut label = at.label(dm_row_label(row, at.me.as_deref()));
        if in_call {
            label.push_str(", you are in its call");
        }
        let id_name = SharedString::from(format!("dm-row-{}{}", at.scope, row.id));
        let server = at.server_id();
        let mut row_element = ListRow::new(id_name, name.names);
        if name.extra > 0 {
            row_element = row_element.primary_keep(format!("+ {}", name.extra));
        }
        let row_element = row_element
            .size(RowSize::Lg)
            .secondary(preview)
            .leading(leading)
            .trailing(trailing)
            .label(label)
            .unread(row.unread > 0)
            .selected(selected)
            .on_click({
                let view = cx.weak_entity();
                move |_, cx| {
                    view.update(cx, |inbox, cx| {
                        let event = InboxLeftEvent::OpenDm { dm_id: id.clone() };
                        inbox.emit_soon(At::event(server.clone(), event), cx)
                    })
                    .ok();
                }
            });
        focused(row_element, rows, &at.key, cx)
    }

    fn mention_row(
        &self,
        mention: &MentionItem,
        at: &At,
        rows: &Rows,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let time = inbox_time(&self.clock, mention.at_ms);
        let leading: AnyElement = match &mention.author {
            Some(author) => self
                .avatar(author, None)
                .of_server(at.server_id())
                .into_any_element(),
            None => Avatar::new("Someone").decorative(true).into_any_element(),
        };
        let leading = at.marked(leading);
        // The time over the mark and Dismiss, as a DM row's time is over its badge: side by side,
        // the three leave too little room for the channel's name.
        let trailing: AnyElement = {
            let mut line = div().flex().items_center().gap(spacing(0.5));
            if !mention.read && mention.is_mention {
                line = line.child(tipped_mark(
                    SharedString::from(format!("mention-mark-{}{}", at.scope, mention.id)),
                    design_icon(LoungeIcon::AtSign, 16., sem.role.accent),
                    "Mentioned you",
                ));
            }
            let id = mention.id.clone();
            let view = cx.weak_entity();
            let server = at.server_id();
            line = line.child(
                IconButton::new(
                    SharedString::from(format!("mention-dismiss-{}{}", at.scope, mention.id)),
                    LoungeIcon::X,
                    "Dismiss",
                )
                .size(ControlSize::Sm)
                .on_click(move |_, _, cx| {
                    view.update(cx, |inbox, cx| {
                        let event = InboxLeftEvent::DismissMention {
                            notification_id: id.clone(),
                        };
                        inbox.emit_soon(At::event(server.clone(), event), cx)
                    })
                    .ok();
                }),
            );
            div()
                .flex()
                .flex_col()
                .items_end()
                .child(
                    text(Variant::Caption, time)
                        .text_color(sem.role.text_secondary)
                        .whitespace_nowrap(),
                )
                .child(line)
                .into_any_element()
        };
        let id = mention.id.clone();
        let link = mention.link.clone();
        let parent = mention.parent_message_id.clone();
        let server = at.server_id();
        let mut row = ListRow::new(
            SharedString::from(format!("mention-row-{}{}", at.scope, mention.id)),
            mention.title.clone(),
        )
        .size(RowSize::Lg)
        .secondary(at.line(&mention.preview))
        .leading(leading)
        .trailing(trailing)
        .unread(!mention.read)
        .on_click({
            let view = cx.weak_entity();
            move |_, cx| {
                view.update(cx, |inbox, cx| {
                    let event = InboxLeftEvent::OpenMention {
                        notification_id: id.clone(),
                        link: link.clone(),
                        parent_message_id: parent.clone(),
                    };
                    inbox.emit_soon(At::event(server.clone(), event), cx)
                })
                .ok();
            }
        });
        if at.server.is_some() {
            row = row.label(at.label(mention.title.clone()));
        }
        focused(row, rows, &at.key, cx)
    }

    /// Whether there are older mentions to ask for.
    fn has_more(&self) -> bool {
        self.tab != InboxTab::Messages
            && match &self.servers {
                Some(servers) => !servers.merged.load_more.is_empty(),
                None => self.notifications.has_more,
            }
    }

    fn body(
        &mut self,
        placed: &[(At, InboxRow)],
        rows: &Rows,
        load: &InboxLoad,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, body) = self.tab.empty();
        match load {
            InboxLoad::Loading => div()
                .id("inbox-loading")
                .role(Role::Status)
                .aria_label("Loading")
                .flex()
                .flex_col()
                .gap(spacing(2.))
                .children((0..6usize).map(|index| {
                    div()
                        .flex()
                        .items_center()
                        .gap(spacing(2.))
                        .child(Skeleton::circle(
                            ("inbox-face", index),
                            crate::kit::AvatarSize::Lg,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    Skeleton::text(("inbox-name", index), 1)
                                        .width(relative(0.6))
                                        .line(crate::kit::SkeletonLine::Meta),
                                )
                                .child(
                                    Skeleton::text(("inbox-text", index), 1)
                                        .width(relative(0.9))
                                        .line(crate::kit::SkeletonLine::Small),
                                ),
                        )
                }))
                .into_any_element(),
            InboxLoad::Empty if self.has_more() => rows
                .keys(column().gap(spacing(1.)).child(self.load_more_row(cx)))
                .into_any_element(),
            InboxLoad::Empty => column()
                .id("inbox-empty")
                .test_support()
                .gap(spacing(1.))
                .px(spacing(1.))
                .py(spacing(4.))
                .child(text(Variant::H6, title).text_color(cx.sem().role.text))
                .child(
                    text(Variant::Body2, body)
                        .text_color(cx.sem().role.text_secondary)
                        .whitespace_normal(),
                )
                .into_any_element(),
            InboxLoad::Error(message) => {
                let view = cx.entity().downgrade();
                let retry = Retry::new(move |_, cx| {
                    view.update(cx, |inbox, cx| {
                        inbox.emit_soon(InboxLeftEvent::Retry, cx);
                        cx.notify();
                    })
                    .ok();
                });
                let title = if self.tab == InboxTab::Mentions {
                    MENTIONS_FAILED
                } else {
                    MESSAGES_FAILED
                };
                Face::Error(message.clone(), retry)
                    .view("inbox-load")
                    .error_title(title)
                    .lines(6)
                    .into_any_element()
            }
            InboxLoad::Ready => {
                let mut items: Vec<AnyElement> = placed
                    .iter()
                    .map(|(at, row)| match row {
                        InboxRow::Dm { dm, .. } => self.dm_row(dm, at, rows, cx),
                        InboxRow::Mention { mention, .. } => {
                            self.mention_row(mention, at, rows, cx)
                        }
                    })
                    .collect();
                if self.has_more() {
                    items.push(self.load_more_row(cx));
                }
                rows.keys(column().gap(spacing(1.)).children(items))
                    .into_any_element()
            }
        }
    }

    /// The end of the loaded mentions: older ones are on the server (as the notification centre).
    fn load_more_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.weak_entity();
        div()
            .flex()
            .justify_center()
            .p(spacing(2.))
            .child(
                Button::new("inbox-more", "Load more")
                    .soft()
                    .loading(self.loading_more)
                    .on_click(move |_, _, cx| {
                        view.update(cx, |inbox, cx| {
                            if !inbox.loading_more {
                                inbox.emit_soon(InboxLeftEvent::LoadMore, cx);
                            }
                        })
                        .ok();
                    }),
            )
            .into_any_element()
    }

    /// The Friends row above the tabs, as Discord's: the people, and their pending requests.
    fn friends_row(&self, cx: &mut Context<Self>) -> ListRow {
        let sem = cx.sem().clone();
        let (requests, online) = match &self.servers {
            Some(servers) => (servers.friend_requests, servers.friends_online),
            None => (self.friend_requests, self.friends_online),
        };
        let open = self.friends_open;
        let ink = if open {
            sem.role.on_accent
        } else {
            sem.role.text_secondary
        };
        let mut row = ListRow::new("inbox-friends", "Friends")
            .size(RowSize::Md)
            .selected(open)
            .leading(design_icon(LoungeIcon::Users, 24., ink))
            .label(friends_row_label(online, requests))
            .on_click({
                let view = cx.weak_entity();
                move |_, cx| {
                    view.update(cx, |inbox, cx| {
                        inbox.emit_soon(InboxLeftEvent::OpenFriends, cx)
                    })
                    .ok();
                }
            });
        if online > 0 || requests > 0 {
            row = row.trailing(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(1.))
                    .when(online > 0, |trailing| {
                        trailing
                            .child(text(Variant::Body2, format!("{online} online")).text_color(ink))
                    })
                    .when(requests > 0, |trailing| {
                        trailing.child(
                            Badge::new(friends_label(requests))
                                .count(requests)
                                .tone(crate::kit::BadgeTone::Danger)
                                .decorative(true),
                        )
                    }),
            );
        }
        row
    }

    /// The line naming the servers whose rows can't be read, with a retry for a failed load.
    fn notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let merged = &self.servers.as_ref()?.merged;
        let notice = merged.notice.clone()?;
        let retry = (!merged.failed.is_empty()).then(|| {
            let view = cx.weak_entity();
            Button::new("inbox-servers-retry", "Try again")
                .text()
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| {
                    view.update(cx, |inbox, cx| inbox.emit_soon(InboxLeftEvent::Retry, cx))
                        .ok();
                })
        });
        Some(
            div()
                .id("inbox-servers-notice")
                .test_support()
                .role(Role::Status)
                .aria_label(notice.clone())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(spacing(1.))
                .px(spacing(1.))
                .child(
                    text(Variant::Body2, notice)
                        .whitespace_normal()
                        .text_color(cx.sem().role.text_secondary),
                )
                .children(retry)
                .into_any_element(),
        )
    }
}

impl Render for InboxLeft {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let counts = self.counts();
        let placed = self.placed_rows();
        let selected_index = INBOX_TABS
            .iter()
            .position(|tab| *tab == self.tab)
            .unwrap_or(0);
        let items: Vec<TabItem> = INBOX_TABS
            .iter()
            .map(|tab| {
                let count = match tab {
                    InboxTab::All => counts.total,
                    InboxTab::Messages => counts.direct_messages,
                    InboxTab::Mentions => counts.mentions,
                };
                let item = TabItem::new(tab.label()).id(match tab {
                    InboxTab::All => "dm-tab-all",
                    InboxTab::Messages => "dm-tab-messages",
                    InboxTab::Mentions => "dm-tab-mentions",
                });
                if count > 0 { item.count(count) } else { item }
            })
            .collect();
        let (dm_load, mention_load) = match &self.servers {
            Some(servers) => (&servers.merged.dms, &servers.merged.mentions),
            None => (&self.dms.state, &self.notifications.state),
        };
        let load = tab_load(self.tab, dm_load, mention_load, !placed.is_empty());
        let list_rows = placed
            .iter()
            .map(|(at, row)| match row {
                InboxRow::Dm { dm, .. } => (at.key.clone(), dm_name(dm).full),
                InboxRow::Mention { mention, .. } => (at.key.clone(), mention.title.clone()),
            })
            .collect::<Vec<_>>();
        let row_host = Rows::new(
            "inbox-list",
            list_rows,
            row_host_selection(&placed),
            Some(self.scroll.clone()),
            window,
            cx,
        );
        let body = self.body(&placed, &row_host, &load, cx);
        let friends_row = self.friends_row(cx);
        let notice = self.notice(cx);
        let mention_count = counts.mentions;
        let (has_mention_rows, unread_row) = match &self.servers {
            Some(_) => {
                let mentions = || {
                    placed.iter().filter_map(|(_, row)| match row {
                        InboxRow::Mention { mention, .. } => Some(mention),
                        InboxRow::Dm { .. } => None,
                    })
                };
                (
                    mentions().next().is_some(),
                    mentions().any(|mention| !mention.read),
                )
            }
            None => (
                self.notifications.rows.iter().any(is_mention_notification),
                (self.notifications.rows.iter())
                    .any(|row| !row.read && is_mention_notification(row)),
            ),
        };
        // A DM thread reply that mentions this user is listed but not in the count.
        let unread_mentions = mention_count > 0 || unread_row;
        let mark_all = (self.tab == InboxTab::Mentions && (has_mention_rows || mention_count > 0))
            .then(|| {
                let view = cx.weak_entity();
                Button::new("inbox-mark-all", "Mark all read")
                    .text()
                    .size(ButtonSize::Sm)
                    .disabled(!unread_mentions)
                    .on_click(move |_, _, cx| {
                        view.update(cx, |inbox, cx| {
                            inbox.emit_soon(InboxLeftEvent::MarkAllRead, cx)
                        })
                        .ok();
                    })
            });
        div()
            .id("dm-sidebar")
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .bg(sem.role.surface)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(spacing(1.))
                    .child(
                        text(Variant::H6, "Inbox")
                            .font_weight(FontWeight(700.))
                            .text_color(sem.role.text)
                            .truncate(),
                    )
                    .child({
                        let view = cx.weak_entity();
                        IconButton::new("dm-new", LoungeIcon::Pencil, "New message")
                            .variant(IconButtonVariant::Soft)
                            .on_click(move |_, _, cx| {
                                view.update(cx, |inbox, cx| {
                                    inbox.emit_soon(InboxLeftEvent::NewMessage, cx)
                                })
                                .ok();
                            })
                    }),
            )
            .child(friends_row)
            .child(
                Tabs::items("inbox-tabs", items, selected_index)
                    .segmented()
                    .compact()
                    .on_select({
                        let view = cx.weak_entity();
                        move |index, _, cx| {
                            if let Some(tab) = INBOX_TABS.get(index).copied() {
                                view.update(cx, |inbox, cx| {
                                    inbox.set_tab(tab, cx);
                                    inbox.emit_soon(InboxLeftEvent::Tab(tab), cx);
                                })
                                .ok();
                            }
                        }
                    }),
            )
            .children(mark_all)
            .children(notice)
            .child(
                div()
                    .id("inbox-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(body),
            )
    }
}

/// The list host's Tab stop: the open conversation's row, else the first row.
fn row_host_selection(rows: &[(At, InboxRow)]) -> Option<String> {
    rows.iter()
        .find(|(at, _)| at.selected)
        .or_else(|| rows.first())
        .map(|(at, _)| at.key.clone())
}

// ---------------------------------------------------------------------------------------------
// The quiet centre

/// The centre while no conversation is open ("Your inbox").
#[derive(Default, IntoElement)]
pub struct InboxHome {
    on_new_message: Option<Act>,
}

impl InboxHome {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_new_message(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_new_message = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for InboxHome {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let button = self.on_new_message.map(|handler| {
            Button::new("inbox-home-new", "New message")
                .soft()
                .start_icon(LoungeIcon::Pencil)
                .on_click(move |_, window, cx| handler(window, cx))
        });
        ChatPane::new("inbox-home").state(
            column()
                .items_start()
                .gap(spacing(2.))
                .child(
                    text(Variant::H5, "Your inbox")
                        .font_weight(FontWeight(700.))
                        .text_color(sem.role.text),
                )
                .child(
                    text(
                        Variant::Body1,
                        "Pick a conversation or a mention from the list.",
                    )
                    .text_color(sem.role.text_secondary),
                )
                .children(button),
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The right island

/// What a conversation's right island shows.
#[derive(Debug, Clone, PartialEq)]
pub enum DmAsideState {
    Loading,
    Missing,
    Ready {
        row: Box<DmRow>,
        profile: Option<Box<ProfileView>>,
    },
}

/// A conversation's right content: the other person (a 1:1) or the group's members.
pub struct DmAside {
    state: DmAsideState,
    me: Option<UserView>,
    /// Who in a group is around: `None` until the owner says (shown as loading, never as
    /// everyone offline).
    presence: Option<DmPresence>,
    scroll: ScrollHandle,
}

impl EventEmitter<DmAsideEvent> for DmAside {}

impl DmAside {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self {
            state: DmAsideState::Loading,
            me: None,
            presence: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn set_state(&mut self, state: DmAsideState, me: Option<UserView>, cx: &mut Context<Self>) {
        self.state = state;
        self.me = me;
        cx.notify();
    }

    /// Who in a group is around (`Core::dm_presence`); `None` while that isn't known yet.
    pub fn set_presence(&mut self, presence: Option<DmPresence>, cx: &mut Context<Self>) {
        if self.presence != presence {
            self.presence = presence;
            cx.notify();
        }
    }

    /// Emits after this update, so the owner may rebuild this island.
    fn emit_soon(&mut self, event: DmAsideEvent, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        cx.defer(move |cx| {
            view.update(cx, |_, cx| cx.emit(event)).ok();
        });
    }

    pub fn is_group(&self) -> bool {
        matches!(&self.state, DmAsideState::Ready { row, .. } if row.is_group)
    }

    fn person(&self, user: &UserView, presence: Option<crate::kit::Presence>) -> Avatar {
        Avatar::new(user_name(user))
            .size(AvatarSize::Lg)
            .file(user.avatar_file_id.as_deref())
            .colour(person_colour(Some(user.id.as_str())))
            .presence(presence)
            .decorative(true)
    }
}

/// What the right island asks of its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DmAsideEvent {
    OpenProfile {
        user_id: String,
    },
    /// Try again, after who is around failed to load.
    RetryPresence,
}

/// A group's members as the members island groups them: Online and Offline with counts, this
/// user in them, each by name. Everyone is offline until `presence` says otherwise; the face is
/// loading until it has loaded (as the channel member list waits for the online map), and the
/// error with Try again if it failed.
pub fn group_members(
    row: &DmRow,
    me: Option<&UserView>,
    presence: Option<&DmPresence>,
) -> MemberGroups {
    let state_of = |id: &str| {
        presence
            .and_then(|presence| presence.people.iter().find(|person| person.user_id == id))
            .map_or((false, false), |person| {
                (person.online, person.online && person.idle)
            })
    };
    group_summaries(row.members.iter().chain(me).map(|user| {
        let (online, idle) = state_of(&user.id);
        let online = online || me.is_some_and(|me| me.id == user.id);
        (
            MemberSummary {
                id: user.id.clone(),
                name: user_name(user),
                file: user.avatar_file_id.clone(),
                role: None,
                colour: None,
                online,
                idle: online && idle,
                status: None,
                in_room: None,
            },
            None,
        )
    }))
}

fn group_face(
    row: &DmRow,
    me: Option<&UserView>,
    presence: Option<&DmPresence>,
    cx: &mut Context<DmAside>,
) -> (MemberGroups, Face) {
    match presence.map(|presence| &presence.state) {
        None | Some(LoadState::Loading) => (MemberGroups::default(), Face::Loading),
        Some(LoadState::Failed { error }) => {
            let view = cx.weak_entity();
            let retry = Retry::new(move |_, cx| {
                view.update(cx, |aside, cx| {
                    aside.emit_soon(DmAsideEvent::RetryPresence, cx)
                })
                .ok();
            });
            (
                MemberGroups::default(),
                Face::Error(error.line().to_owned(), retry),
            )
        }
        Some(LoadState::Ready) => {
            let groups = group_members(row, me, presence);
            let face = if groups.groups.is_empty() {
                Face::Empty
            } else {
                Face::Ready
            };
            (groups, face)
        }
    }
}

impl Render for DmAside {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let body: AnyElement = match &self.state {
            DmAsideState::Loading => div()
                .id("dm-aside-loading")
                .role(Role::Status)
                .aria_label("Loading")
                .flex()
                .flex_col()
                .gap(spacing(3.))
                .children((0..4usize).map(|index| {
                    div()
                        .flex()
                        .items_center()
                        .gap(spacing(2.))
                        .child(Skeleton::circle(
                            ("dm-aside-face", index),
                            crate::kit::AvatarSize::Lg,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    Skeleton::text(("dm-aside-name", index), 1)
                                        .width(relative(0.6))
                                        .line(crate::kit::SkeletonLine::Meta),
                                )
                                .child(
                                    Skeleton::text(("dm-aside-line", index), 1)
                                        .width(relative(0.9))
                                        .line(crate::kit::SkeletonLine::Small),
                                ),
                        )
                }))
                .into_any_element(),
            DmAsideState::Missing => column()
                .gap(spacing(1.))
                .child(text(Variant::H6, "Conversation not found").text_color(sem.role.text))
                .child(
                    text(
                        Variant::Body2,
                        "It may have been deleted, or the link is wrong.",
                    )
                    .text_color(sem.role.text_secondary),
                )
                .into_any_element(),
            DmAsideState::Ready { row, .. } if row.is_group => {
                let (groups, face) = group_face(row, self.me.as_ref(), self.presence.as_ref(), cx);
                let on_profile = {
                    let view = cx.weak_entity();
                    move |id: &str, _: &mut Window, cx: &mut App| {
                        let id = id.to_owned();
                        view.update(cx, |aside, cx| {
                            aside.emit_soon(DmAsideEvent::OpenProfile { user_id: id }, cx)
                        })
                        .ok();
                    }
                };
                let online = groups.online();
                div()
                    .id("dm-aside-members")
                    .child(
                        MembersIsland::new(groups, face)
                            .around(
                                matches!(self.presence, Some(ref p) if p.state == LoadState::Ready)
                                    .then_some(online),
                            )
                            .on_profile(on_profile)
                            .scroll(&self.scroll),
                    )
                    .into_any_element()
            }
            DmAsideState::Ready { row, profile } => {
                let other = row.members.first();
                let mut details = column().gap(spacing(2.));
                if let Some(user) = other {
                    details = details
                        .child(self.person(user, Some(presence_of(row.online, row.idle))))
                        .child(
                            text(Variant::H5, user_name(user))
                                .font_weight(FontWeight(700.))
                                .text_color(sem.role.text)
                                .truncate(),
                        )
                        .child(
                            text(Variant::Body2, format!("@{}", user.username))
                                .text_color(sem.role.text_secondary),
                        )
                        .child(
                            text(
                                Variant::Caption,
                                match (row.online, row.idle) {
                                    (false, _) => "Offline",
                                    (true, true) => "Idle",
                                    (true, false) => "Online",
                                },
                            )
                            .text_color(if row.online && !row.idle {
                                sem.role.positive
                            } else {
                                sem.role.text_secondary
                            }),
                        );
                }
                if let Some(profile) = profile
                    && let Some(profile) = &profile.profile
                {
                    if let Some(status) = &profile.status {
                        details = details
                            .child(text(Variant::Body2, status.clone()).text_color(sem.role.text));
                    }
                    if let Some(bio) = &profile.bio {
                        details = details.child(
                            text(Variant::Body2, bio.clone())
                                .text_color(sem.role.text_secondary)
                                .whitespace_normal(),
                        );
                    }
                }
                if let Some(user) = other {
                    let id = user.id.clone();
                    details = details.child(
                        Button::new("dm-aside-profile", "View profile")
                            .soft()
                            .size(ButtonSize::Sm)
                            .full_width()
                            .on_click({
                                let view = cx.weak_entity();
                                move |_, _, cx| {
                                    view.update(cx, |aside, cx| {
                                        aside.emit_soon(
                                            DmAsideEvent::OpenProfile {
                                                user_id: id.clone(),
                                            },
                                            cx,
                                        )
                                    })
                                    .ok();
                                }
                            }),
                    );
                }
                details.into_any_element()
            }
        };
        div()
            .id("dm-aside")
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("dm-aside-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(body),
            )
    }
}

#[cfg(feature = "stories")]
mod stories;

#[cfg(feature = "stories")]
pub(crate) fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}

#[cfg(test)]
mod tests;

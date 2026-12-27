//! The app shell: the Lounge frame (design §4, epic #848 B10). `AppFrame` with the banner row
//! (connection, update) around `ThreeIslands`: the dock and the community's left island (or the
//! inbox's), the centre, and the members island or the side panel on the right, with the call
//! slot. The pieces are `lounge`'s views; `frame` reads the source and builds them.
//!
//! The centre belongs to other units: the shell draws what [`ContentSlot`] returns for the route,
//! under the channel header. It reads through [`ShellSource`] and tells its owner what happened
//! through [`ShellEvent`].

mod faces;
#[cfg(feature = "stories")]
pub mod fixtures;
mod frame;
#[cfg(test)]
mod frame_tests;
pub mod lounge;
pub(crate) mod press;
mod servers;
mod source;
#[cfg(feature = "stories")]
pub mod stories_impl;

use crate::kit::PhonePane;
use crate::kit::tipped_mark;
use frame::pane_for;
pub(crate) use servers::ServerChooser;
pub use servers::{ServerAction, ServersView, server_labels};
pub use source::{CoreSource, Load, MemberPage, MemberRow, OnlineCount, RailCounts, ShellSource};

use crate::kit::{Icon, IconButton, Menu, MenuCloseReason, MenuItem, on_core_event};
use crate::nav::{NavModel, Route};
use crate::theme::SemTheme;
pub(crate) use faces::{community_avatar, user_avatar};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    ChannelKind, ChannelRow, CommunityRow, NotifyLevel, SessionState, ViewKey, VoiceRoom, VoiceView,
};
use semaphore_core::servers::ServerId;
use semaphore_core::{ConnectionState, CoreEvent};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{LAYOUT_GUTTER, SPACE_SM, SPACE_XS, TEXT_TITLE};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// From `constants/layout.ts`: the width of the old channel sidebar, which some stories still
/// frame their views at.
pub const CHANNEL_SIDEBAR_WIDTH: f32 = 280.;
/// `DEVICE_BREAKPOINTS.PHONE`: under this, one pane at a time.
pub const PHONE: f32 = 600.;
/// `SIDE_PANEL_WIDTH`: the pins, search and thread panel's drawer below wide.
pub const SIDE_PANEL_WIDTH: f32 = 400.;

/// Draws the centre for a route. Messages (U9) and the composer (U10) arrive here.
pub type ContentSlot = Rc<dyn Fn(&ContentProps, &mut Window, &mut App) -> AnyElement>;
/// Draws the frame's call slot (B11): the call bar with the call surface above it while there is a
/// call, the voice notice after one, or nothing.
pub type VoiceBarSlot = Rc<dyn Fn(&mut Window, &mut App) -> Option<crate::kit::CallSlot>>;
/// Draws the floating call card (over the frame, under the shell's drawers and dialogs) while
/// there is one.
pub type CallCardSlot = Rc<dyn Fn(&mut Window, &mut App) -> Option<AnyElement>>;
/// Draws the update card in the frame's banner row, when there's an update to talk about.
pub type UpdateBannerSlot = Rc<dyn Fn(&mut Window, &mut App) -> Option<AnyElement>>;

/// Leaves the community with this id: the owner's call to core (`Core::leave_community`).
/// `Err(message)` is the refusal to show in the question, the server's words for the owner.
pub type LeaveCommunitySlot = Rc<dyn Fn(String, &mut Window, &mut App) -> Task<Result<(), String>>>;

/// Draws the inbox's left island, outside a community: the DM list and friends. `None` leaves it
/// with a placeholder.
pub type RouteSidebarSlot =
    Rc<dyn Fn(&RouteSidebarProps, &mut Window, &mut App) -> Option<AnyElement>>;

/// Draws the right content a route brings with it (a conversation's profile or members), and the
/// label of its landmark. `None` leaves the right island to the members or the side panel.
pub type RouteAsideSlot =
    Rc<dyn Fn(&RouteAsideProps, &mut Window, &mut App) -> Option<(AnyElement, SharedString)>>;

/// What the shell knows when asking for a route's right content.
#[derive(Debug, Clone)]
pub struct RouteAsideProps {
    pub route: Route,
}

/// What the shell knows when asking for a route's sidebar.
#[derive(Debug, Clone)]
pub struct RouteSidebarProps {
    pub route: Route,
}

/// What the shell knows when asking for the middle column.
#[derive(Debug, Clone)]
pub struct ContentProps {
    pub route: Route,
    pub channel: Option<ChannelRow>,
    pub community: Option<CommunityRow>,
    /// Whether the middle column is drawn now. On a phone one pane shows at a time: with the left
    /// pane in front the route stays, but this column and the stage in it aren't on screen.
    pub centre_drawn: bool,
    /// The shell just appeared or navigated: the owner moves keyboard focus into what it shows (the
    /// composer), as it does on opening another conversation. Set on the first drawing of a channel
    /// after it, even when the conversation is the one already open: the shell's first render, and
    /// a click on a rail or channel row, took the focus.
    pub take_focus: bool,
    /// What the owner draws is on screen. False while a phone shows the left pane, and while the
    /// shell draws the community home in its place: the owner draws nothing then, and shows no
    /// conversation, so nothing is marked read or counted as seen.
    pub shown: bool,
}

impl ContentProps {
    /// Whether the middle column is showing the call's own view: the route is the room of the call
    /// that's up, *and* the centre is drawn. A phone's left pane can leave the route on the call
    /// while the stage isn't on screen; then nothing of the call is drawn, so the frame's call
    /// slot must keep the call bar.
    pub fn call_stage_drawn(&self, voice: &VoiceView) -> bool {
        if !self.centre_drawn {
            return false;
        }
        match (&self.route, &self.channel, &voice.room) {
            (_, Some(channel), _) => voice.channel_id.as_deref() == Some(channel.id.as_str()),
            (Route::DirectMessage { dm_group_id }, _, Some(VoiceRoom::Dm { dm_group_id: id })) => {
                id == dm_group_id
            }
            _ => false,
        }
    }
}

/// The sign-out question's words, the web's `signOutText.ts`.
/// How long a row's join press holds off a repeat for the same room while core says nothing.
pub(crate) const JOIN_REPEAT_GUARD: std::time::Duration = std::time::Duration::from_secs(2);

pub const SIGN_OUT_TITLE: &str = "Sign out?";
pub const SIGN_OUT_DESCRIPTION: &str =
    "You'll leave any call you're in, and you'll need to sign in again on this device.";
pub const SIGN_OUT_LABEL: &str = "Sign out";

/// Leaving a community: the menu item and the confirm button.
pub const LEAVE_COMMUNITY: &str = "Leave community";
/// What leaving loses.
pub const LEAVE_DESCRIPTION: &str =
    "You'll lose access to its channels and messages. To come back, you'll need a new invite.";
/// Added when this user is in a call there: leaving ends it.
pub const LEAVE_IN_CALL: &str = "You'll also leave the voice call.";

/// The leave question's title: "Leave Couch Co-op?".
pub fn leave_title(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        "Leave this community?".to_owned()
    } else {
        format!("Leave {name}?")
    }
}

/// The leave question's text, with the call's line when `in_call`.
pub fn leave_description(in_call: bool) -> String {
    if in_call {
        format!("{LEAVE_DESCRIPTION} {LEAVE_IN_CALL}")
    } else {
        LEAVE_DESCRIPTION.to_owned()
    }
}

/// What the owner acts on. Core's commands are the owner's to call, so stories need no core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellEvent {
    /// A community on another server, from the dock or "All": the owner shows that server.
    OpenServerCommunity {
        server: ServerId,
        community_id: String,
    },
    /// Another server itself, from "All": it has no community to press.
    OpenServer {
        server: ServerId,
    },
    /// "Add a server" at the foot of "All".
    AddServer,
    /// A choice in a server's menu in "All".
    Server {
        server: ServerId,
        action: ServerAction,
    },
    /// The community menu's "Pin to dock" (`pin`) or "Unpin from dock", with several servers.
    PinCommunity {
        community_id: String,
        pin: bool,
    },
    /// A dock pin was dragged onto another: `from` takes `to`'s place. Both as the dock keys them.
    MovePin {
        from: String,
        to: String,
    },
    Navigated(Route),
    /// A voice room row's press, for a room you aren't in: the owner joins it (the row opens
    /// its route too). Leaving is the call bar's.
    JoinVoice {
        channel_id: String,
    },
    OpenNotifications,
    /// The channel list's Live or camera button on someone in your call: watch that stream, or
    /// stop (`on` false). The same as the call view's Watch.
    WatchStream {
        watch: crate::voice::Watch,
        on: bool,
    },
    /// The dock's Inbox: open the inbox on its All tab (even when its route is already current).
    OpenInbox,
    /// Sign out, after the user confirmed it.
    SignOut,
    /// The account menu's Keyboard shortcuts: the owner opens the shortcut sheet.
    OpenShortcuts,
    /// The account menu's About Semaphore Chat.
    OpenAbout,
    OpenCommunitySettings {
        community_id: String,
    },
    /// The community menu's "Entrance sound": the owner opens the dialog.
    OpenEntranceSound {
        community_id: String,
    },
    /// W5: the channel list's "+" (shown with `CommunityCaps::create_channel`): the owner opens
    /// the settings' Channels tab with its create dialog (`ChannelsTab::open_create`).
    CreateChannel {
        community_id: String,
    },
    /// W5: a member row was secondary-clicked or long-pressed in the members panel: the owner
    /// opens `moderation::ModerationMenu` for them at `position` (window coordinates).
    MemberMenu {
        community_id: String,
        user_id: String,
        position: Point<Pixels>,
    },
    /// A person's row in a voice room in the channel list was secondary-clicked: the owner
    /// opens the participant menu for them at `position` (window coordinates), as a tile's does.
    VoicePersonMenu {
        community_id: String,
        channel_id: String,
        user_id: String,
        position: Point<Pixels>,
    },
    CreateCommunity,
    /// The community menu's "Mark all as read".
    MarkCommunityRead {
        community_id: String,
    },
    /// A channel row's menu: "Mark as read".
    MarkChannelRead {
        channel_id: String,
    },
    /// A channel row's menu: the channel's own notification level; `None` is the default.
    SetChannelLevel {
        channel_id: String,
        level: Option<NotifyLevel>,
    },
    /// A member's row: their profile.
    OpenProfile {
        user_id: String,
    },
    /// The user asked to retry a failed list.
    Retry,
    /// The header's pin button: the owner shows the pins panel with [`Shell::set_side_panel`].
    OpenPins,
    /// The header's search button: likewise for the search panel.
    OpenSearch,
    /// The side panel asked to close (Escape or the scrim of its drawer below wide, or Members
    /// replacing it): the owner closes it.
    CloseSidePanel,
    /// The text channel to reopen in a community changed (`Some`), or there is none to reopen
    /// any more (`None`): the owner keeps it across restarts, for this server and account.
    LastChannel {
        community_id: String,
        channel_id: Option<String>,
    },
}

/// The channel row whose menu is open, and where it was asked for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChannelMenu {
    pub channel_id: String,
    pub position: Point<Pixels>,
}

pub struct Shell {
    /// Whose screens these are.
    pub(crate) server: ServerId,
    /// What the dock and "All" show with two or more servers. Fed by the owner.
    pub(crate) servers: Option<Rc<ServersView>>,
    /// With one server: its id and notification switch, for its menu in "All".
    pub(crate) sole_server: Option<(ServerId, bool)>,
    /// The server whose menu is open in "All".
    pub(crate) server_menu: Option<ServerId>,
    pub(crate) source: Rc<dyn ShellSource>,
    pub(crate) nav: NavModel,
    pub(crate) connection: ConnectionState,
    /// The right content: `None` until the user chooses (shown at wide, closed below).
    pub(crate) right_open: Option<bool>,
    /// Which pane a phone shows.
    pub(crate) phone_pane: PhonePane,
    /// The pane each Back entry was left on, in step with the history (`NavModel::depth`).
    pub(crate) pane_back: Vec<PhonePane>,
    /// The "All communities" sheet is open.
    pub(crate) sheet_open: bool,
    /// The community header's menu is open.
    pub(crate) menu_open: bool,
    /// A channel row's menu.
    pub(crate) channel_menu: Option<ChannelMenu>,
    /// The channel header's More menu is open.
    pub(crate) more_open: bool,
    /// The channel header's More button: where focus goes back to when a panel it opened closes.
    pub(crate) more_focus: FocusHandle,
    /// Your card's ⋯, the account menu's opener: focus goes back there when it closes unchosen.
    pub(crate) account_focus: FocusHandle,
    /// The sheet's filter field.
    pub(crate) filter: Entity<InputState>,
    /// The left island's and the right content's scrolling parts.
    pub(crate) left_scroll: ScrollHandle,
    pub(crate) right_scroll: ScrollHandle,
    /// The instance the user is on ("moss.social"), the sheet's heading.
    pub(crate) instance_label: SharedString,
    /// `lastChannel`: the channel to reopen in each community.
    pub(crate) last_channel: HashMap<String, String>,
    /// With nothing focused GPUI sends keys past the kit's root, and Tab does nothing, so the shell
    /// holds focus until the user moves it.
    pub(crate) focus: FocusHandle,
    pub(crate) took_focus: bool,
    /// [`ContentProps::take_focus`] for the next drawing of a channel.
    pub(crate) focus_content: Cell<bool>,
    pub(crate) content: ContentSlot,
    pub(crate) voice_bar: Option<VoiceBarSlot>,
    pub(crate) call_card: Option<CallCardSlot>,
    /// The update card, in the frame's banner row (W13).
    pub(crate) update_banner: Option<UpdateBannerSlot>,
    /// A notice about the whole app (settings that can't be saved), in the banner row.
    pub(crate) app_notice: Option<UpdateBannerSlot>,
    /// The account menu over your own card (the web's `AccountMenu`).
    pub account_menu_open: bool,
    /// What Sign out (the account menu's, the phone sheet's) runs: the confirmation's request,
    /// set each render.
    pub(crate) sign_out_request: Option<lounge::Act>,
    /// What leaving runs (set by the owner); without it the menu offers no Leave community.
    pub(crate) leave_community: Option<LeaveCommunitySlot>,
    /// The leave question's request for the community on screen, set each render.
    pub(crate) leave_request: Option<lounge::Act>,
    /// Stories: open the leave question on the first frame (`Some(true)`: and confirm it, to
    /// show a refusal). Taken once.
    pub(crate) leave_story: Option<bool>,
    /// The room a row press last asked to join, and when: a second press (a double-click)
    /// before core reports the join is ignored. Cleared by core's next voice change.
    pub(crate) join_pending: Option<(String, std::time::Instant)>,
    /// How many pinned messages the header's badge shows. Fed by the owner.
    pub pinned_count: u32,
    /// Pins, search or a thread, beside the messages. Set by the owner.
    pub(crate) side_panel: Option<AnyView>,
    /// The panel covers the conversation on a phone (a thread, drawn by the conversation's
    /// `ChatPane`): no drawer, and no channel header over it.
    pub(crate) side_panel_covers_centre: bool,
    pub(crate) route_sidebar: Option<RouteSidebarSlot>,
    pub(crate) route_aside: Option<RouteAsideSlot>,
    /// The channel header's notification level control. Set by the owner.
    pub(crate) header_accessory: Option<AnyView>,
    /// The streams watched in the call you are in, fed by the owner: the channel list's Live and
    /// camera buttons show them pressed.
    pub(crate) watched: crate::voice::WatchSet,
}

impl EventEmitter<ShellEvent> for Shell {}

impl Shell {
    /// `server`: whose core's events this shell hears.
    pub fn new(
        server: &ServerId,
        source: Rc<dyn ShellSource>,
        route: Route,
        content: ContentSlot,
        connection: ConnectionState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let signed_in = matches!(source.session(), SessionState::SignedIn { .. });
        on_core_event(server, cx.entity().downgrade(), Self::on_core, cx);
        let filter = crate::kit::text_state(window, cx, false);
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        let phone_pane = pane_for(&route);
        let mut shell = Self {
            server: server.clone(),
            servers: None,
            sole_server: None,
            server_menu: None,
            source,
            nav: NavModel::new(route, signed_in),
            connection,
            right_open: None,
            phone_pane,
            pane_back: Vec::new(),
            sheet_open: false,
            menu_open: false,
            channel_menu: None,
            more_open: false,
            more_focus: cx.focus_handle(),
            account_focus: cx.focus_handle(),
            filter,
            left_scroll: ScrollHandle::new(),
            right_scroll: ScrollHandle::new(),
            instance_label: SharedString::default(),
            last_channel: HashMap::new(),
            focus: cx.focus_handle(),
            took_focus: false,
            focus_content: Cell::new(true),
            content,
            voice_bar: None,
            call_card: None,
            update_banner: None,
            app_notice: None,
            account_menu_open: false,
            sign_out_request: None,
            leave_community: None,
            leave_request: None,
            leave_story: None,
            join_pending: None,
            pinned_count: 0,
            side_panel: None,
            side_panel_covers_centre: false,
            route_sidebar: None,
            route_aside: None,
            header_accessory: None,
            watched: crate::voice::WatchSet::new(),
        };
        shell.settle_route(cx);
        shell
    }

    /// The dock and "All" across several servers; `None` with one.
    pub fn set_servers(&mut self, servers: Option<Rc<ServersView>>, cx: &mut Context<Self>) {
        if self.servers != servers {
            self.servers = servers;
            cx.notify();
        }
    }

    /// With one server, what its menu in "All" acts on: its id and notification switch.
    pub fn set_server_menu(&mut self, server: (ServerId, bool), cx: &mut Context<Self>) {
        if self.sole_server.as_ref() != Some(&server) {
            self.sole_server = Some(server);
            cx.notify();
        }
    }

    /// The streams watched in the call, so the channel list's watch buttons show their state.
    pub fn set_watched(&mut self, watched: crate::voice::WatchSet, cx: &mut Context<Self>) {
        if self.watched != watched {
            self.watched = watched;
            cx.notify();
        }
    }

    /// The channel list's Live or camera button for the person with this user id: the owner
    /// watches (or stops watching) that stream, as the call view's tile does.
    pub(crate) fn watch_person(
        &mut self,
        user_id: &str,
        kind: crate::voice::StreamKind,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let voice = self.source.voice();
        let Some(person) = voice
            .participants
            .iter()
            .find(|person| person.user.id == user_id)
        else {
            return;
        };
        cx.emit(ShellEvent::WatchStream {
            watch: crate::voice::Watch::new(&person.identity, kind),
            on,
        });
    }

    pub fn with_voice_bar(mut self, slot: VoiceBarSlot) -> Self {
        self.voice_bar = Some(slot);
        self
    }

    pub fn with_call_card(mut self, slot: CallCardSlot) -> Self {
        self.call_card = Some(slot);
        self
    }

    pub fn with_route_sidebar(mut self, slot: RouteSidebarSlot) -> Self {
        self.route_sidebar = Some(slot);
        self
    }

    /// The right content a route brings with it (a conversation's profile or members).
    pub fn with_route_aside(mut self, slot: RouteAsideSlot) -> Self {
        self.route_aside = Some(slot);
        self
    }

    /// Leave community, in the community menu: asks first, then runs `slot`; a refusal stays in
    /// the question. Core's `CommunityRemoved { Left }` takes the user home.
    pub fn with_leave_community(mut self, slot: LeaveCommunitySlot) -> Self {
        self.leave_community = Some(slot);
        self
    }

    /// A notice about the whole app, in the frame's banner row under the connection's.
    pub fn with_app_notice(mut self, slot: UpdateBannerSlot) -> Self {
        self.app_notice = Some(slot);
        self
    }

    /// The update card, in the frame's banner row under the connection notice.
    pub fn with_update_banner(mut self, slot: UpdateBannerSlot) -> Self {
        self.update_banner = Some(slot);
        self
    }

    /// The instance the user is on, the "All communities" sheet's heading ("moss.social").
    /// The text channel last viewed in each community, by community id, as the owner kept it for
    /// this server and account: where a community opens, until a newer visit.
    pub fn with_last_channels(mut self, channels: HashMap<String, String>) -> Self {
        self.last_channel = channels;
        self
    }

    pub fn with_instance_label(mut self, label: impl Into<SharedString>) -> Self {
        self.instance_label = label.into();
        self
    }

    /// Draws `view` in the channel header in place of the notification level button, and in the
    /// phone app bar beside the members button: the owner's level menu for the channel on screen.
    /// `None` puts the plain button back (and nothing on a phone).
    pub fn set_header_accessory(&mut self, view: Option<AnyView>, cx: &mut Context<Self>) {
        self.header_accessory = view;
        cx.notify();
    }

    /// Shows or closes the right island (the members, or a conversation's profile) at every
    /// width: a Sheet below wide, as its header button asks.
    pub fn set_right_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.right_open = Some(open);
        cx.notify();
    }

    /// Shows `panel` beside the messages (the right island at wide, a drawer below it, a
    /// full-screen layer on a phone), or closes it. While open it takes the members' place.
    pub fn set_side_panel(&mut self, panel: Option<AnyView>, cx: &mut Context<Self>) {
        self.side_panel_covers_centre = false;
        self.side_panel = panel;
        cx.notify();
    }

    /// A thread: the right island at wide and the drawer at compact, as any panel; on a phone
    /// the conversation's `ChatPane` covers the channel with it, so the shell draws no layer and
    /// no channel header over it.
    pub fn set_side_panel_over_chat(&mut self, panel: Option<AnyView>, cx: &mut Context<Self>) {
        self.side_panel_covers_centre = panel.is_some();
        self.side_panel = panel;
        cx.notify();
    }

    /// Focus on the channel header's More, the opener of the pins and search panels: where it
    /// goes back to when one of them closes, as on the web.
    pub fn focus_more(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.more_focus, cx);
    }

    pub fn side_panel_open(&self) -> bool {
        self.side_panel.is_some()
    }

    pub fn nav(&self) -> &NavModel {
        &self.nav
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        let (depth, leaving) = (self.nav.depth(), self.phone_pane);
        // The pane is the asked-for route's: a phone opening a community shows its home (the left
        // pane) even though the route settles on a channel, as the web's phone home does.
        self.phone_pane = pane_for(&route);
        self.nav.navigate(route);
        self.keep_pane(depth, leaving);
        self.settle_route(cx);
        self.sheet_open = false;
        self.menu_open = false;
        self.channel_menu = None;
        self.more_open = false;
        self.focus_content.set(true);
        cx.emit(ShellEvent::Navigated(self.nav.current().clone()));
        cx.notify();
    }

    /// Goes to `route` in place, adding no history: a settings tab, say.
    pub fn replace_route(&mut self, route: Route, cx: &mut Context<Self>) {
        self.nav.replace(route);
        cx.emit(ShellEvent::Navigated(self.nav.current().clone()));
        cx.notify();
    }

    /// Back to where the user was before, as a page's Back or Close does; Home if nowhere.
    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        let (depth, leaving) = (self.nav.depth(), self.phone_pane);
        let back = self.nav.go_back();
        if !back {
            self.nav.navigate(Route::Home);
        }
        self.phone_pane = pane_for(self.nav.current());
        // Back restores the pane the user left that entry on: the community's home, or its chat.
        if let Some(pane) = self.keep_pane(depth, leaving) {
            self.phone_pane = pane;
        }
        self.settle_route(cx);
        self.focus_content.set(true);
        cx.emit(ShellEvent::Navigated(self.nav.current().clone()));
        cx.notify();
    }

    /// `semaphore://` handed to us by the OS. A bad link does nothing, and returns false.
    pub fn open_deep_link(&mut self, raw: &str, cx: &mut Context<Self>) -> bool {
        let (depth, leaving) = (self.nav.depth(), self.phone_pane);
        let handled = self.nav.open_deep_link(raw);
        if handled {
            self.phone_pane = pane_for(self.nav.current());
            self.keep_pane(depth, leaving);
            self.settle_route(cx);
            self.focus_content.set(true);
            cx.emit(ShellEvent::Navigated(self.nav.current().clone()));
            cx.notify();
        }
        handled
    }

    /// Keeps [`Self::pane_back`] in step with the history after a move from `depth` entries: the
    /// pane the user `left` goes with a new entry, and a step back returns the one it was left on.
    fn keep_pane(&mut self, depth: usize, left: PhonePane) -> Option<PhonePane> {
        let now = self.nav.depth();
        let restored = if now > depth {
            self.pane_back.push(left);
            None
        } else if now < depth {
            self.pane_back.pop()
        } else {
            None
        };
        // Signing out clears the history; nothing else does without the shell.
        self.pane_back.truncate(now);
        restored
    }

    /// `CommunityPage`: a community with no channel selected goes to the last-viewed text channel,
    /// or the first, in place.
    fn settle_route(&mut self, cx: &mut Context<Self>) {
        match self.nav.current().clone() {
            Route::Community { community_id } => {
                let Load::Ready(channels) = self.source.channels(&community_id) else {
                    return;
                };
                let mut text: Vec<&ChannelRow> = channels
                    .iter()
                    .filter(|channel| channel.kind == ChannelKind::Text)
                    .collect();
                text.sort_by_key(|channel| channel.position);
                let last = self.last_channel.get(&community_id);
                let chosen = text
                    .iter()
                    .find(|channel| Some(&channel.id) == last)
                    .or(text.first());
                if let Some(channel) = chosen {
                    self.nav.replace(Route::Channel {
                        community_id,
                        channel_id: channel.id.clone(),
                    });
                }
            }
            Route::Channel {
                community_id,
                channel_id,
            } => {
                // A channel that isn't in the loaded list (deleted, or not the user's to see): a
                // phone shows the community's list, not a centre that points at it.
                let Load::Ready(channels) = self.source.channels(&community_id) else {
                    return;
                };
                let Some(channel) = channels.iter().find(|channel| channel.id == channel_id) else {
                    self.phone_pane = PhonePane::Left;
                    return;
                };
                // Only a text channel is one to come back to (a voice room is a call, not a
                // place), and a repeat is no change: nothing to save.
                if channel.kind == ChannelKind::Text
                    && self.last_channel.get(&community_id) != Some(&channel_id)
                {
                    self.last_channel
                        .insert(community_id.clone(), channel_id.clone());
                    cx.emit(ShellEvent::LastChannel {
                        community_id,
                        channel_id: Some(channel_id),
                    });
                }
            }
            _ => {}
        }
    }

    fn forget_last_channel(&mut self, community_id: &str, cx: &mut Context<Self>) {
        if self.last_channel.remove(community_id).is_some() {
            cx.emit(ShellEvent::LastChannel {
                community_id: community_id.to_owned(),
                channel_id: None,
            });
        }
    }

    fn on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::ConnectionChanged { state } => self.connection = *state,
            CoreEvent::ViewChanged { view } => {
                // A channel list may just have arrived for the community on screen.
                if matches!(view, ViewKey::Channels { .. }) {
                    self.settle_route(cx);
                }
                // Core has the join (or its failure): a row may ask again.
                if matches!(view, ViewKey::Voice) {
                    self.join_pending = None;
                }
                // The account menu goes with the session.
                if matches!(view, ViewKey::Session) {
                    self.account_menu_open = false;
                }
            }
            CoreEvent::QueriesInvalidated { .. }
            | CoreEvent::MessagesChanged { .. }
            | CoreEvent::Landed { .. }
            | CoreEvent::Notify { .. }
            | CoreEvent::FriendRequestNotify { .. }
            | CoreEvent::NotificationSound { .. }
            | CoreEvent::WithdrawNotifications { .. }
            | CoreEvent::DesktopSignedIn { .. }
            | CoreEvent::ReplayClipFinished { .. }
            | CoreEvent::ReplayBusy { .. }
            | CoreEvent::Sound { .. } => {}
            // W5: the community has gone for this user (the owner shows why): home, if it's on
            // screen, and nothing of it to reopen.
            CoreEvent::CommunityRemoved { community_id, .. } => {
                self.forget_last_channel(community_id, cx);
                if self.nav.current().community_id() == Some(community_id.as_str()) {
                    self.navigate(Route::Home, cx);
                }
            }
            // W5: a channel went: leave it if it's open, for the community's next channel.
            CoreEvent::ChannelRemoved {
                community_id,
                channel_id,
            } => {
                if self.last_channel.get(community_id) == Some(channel_id) {
                    self.forget_last_channel(community_id, cx);
                }
                if self.nav.current().channel_id() == Some(channel_id.as_str()) {
                    self.navigate(
                        Route::Community {
                            community_id: community_id.clone(),
                        },
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn community(&self) -> Option<CommunityRow> {
        let id = self.nav.current().community_id()?;
        match self.source.communities() {
            Load::Ready(communities) => communities.into_iter().find(|row| row.id == id),
            _ => None,
        }
    }

    pub(crate) fn channel(&self) -> Option<ChannelRow> {
        let community = self.nav.current().community_id()?;
        let id = self.nav.current().channel_id()?;
        match self.source.channels(community) {
            Load::Ready(channels) => channels.into_iter().find(|row| row.id == id),
            _ => None,
        }
    }

    /// The middle column. The owner draws it, except for the community home (B12): a community
    /// with no channel chosen, and any community route while the communities load or fail.
    pub(crate) fn content_element(
        &self,
        centre_drawn: bool,
        members_shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let home = self.nav.current().community_id().is_some()
            && (!matches!(self.source.communities(), Load::Ready(_))
                || match self.nav.current() {
                    Route::Community { .. } => true,
                    Route::Channel { .. } => self.channel().is_none(),
                    _ => false,
                });
        let channel = self.channel();
        let shown = centre_drawn && !home;
        // Kept until a channel is drawn: a route still loading has nothing to focus yet.
        let take_focus = channel.is_some() && shown && self.focus_content.take();
        let props = ContentProps {
            route: self.nav.current().clone(),
            channel,
            community: self.community(),
            centre_drawn,
            take_focus,
            shown,
        };
        // The owner is told even when what it draws isn't on screen, so it can stop showing a
        // conversation.
        let content = (self.content)(&props, window, cx);
        match (home, self.nav.current().community_id()) {
            (true, Some(community_id)) if centre_drawn => {
                let community_id = community_id.to_owned();
                self.community_home(&community_id, members_shown, cx)
                    .into_any_element()
            }
            _ if !shown => div().into_any_element(),
            _ => content,
        }
    }

    /// Shows the members, the action of the header's Members button and the community header's
    /// members button. They replace an open side panel, as on the web: the owner closes it.
    pub(crate) fn show_members(&mut self, cx: &mut Context<Self>) {
        self.right_open = Some(true);
        if self.side_panel.is_some() {
            cx.emit(ShellEvent::CloseSidePanel);
        }
        cx.notify();
    }

    /// The channel header, or `None` when the route has no channel, as the web Lounge's
    /// `ChatHeader`: Back on a phone, the channel's name as the screen's heading (a lock when it
    /// is private), the notification level, Members (pressed while the members show; it hides
    /// them, or replaces an open side panel with them) and, in a text channel, More with Search
    /// messages and Pinned messages. More is the opener: focus goes back to it when the panel it
    /// opened closes.
    pub(crate) fn header(
        &self,
        phone: bool,
        right_shown: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let channel = self.channel()?;
        let sem = cx.sem();
        let secondary = sem.role.text_secondary;
        let voice = channel.kind == ChannelKind::Voice;
        let title = header_title(channel.kind, &channel.name);
        let members = {
            let view = cx.entity().downgrade();
            IconButton::new("members-toggle", LoungeIcon::Users, "Members")
                .selected(right_shown)
                .on_click(move |_, _, cx| {
                    view.update(cx, |shell, cx| {
                        if shell.side_panel.is_some() || !right_shown {
                            shell.show_members(cx);
                        } else {
                            shell.right_open = Some(false);
                            cx.notify();
                        }
                    })
                    .ok();
                })
        };
        let more = (!voice).then(|| self.more_menu(cx));
        let notifications = match self.header_accessory.clone() {
            Some(accessory) => accessory.into_any_element(),
            // Until the app's level menu is ready, a stand-in drawn exactly as that menu's
            // button for the default level, so which arrives first never shows.
            None => IconButton::new(
                "header-notifications",
                LoungeIcon::AtSign,
                "Channel notifications",
            )
            .small()
            .into_any_element(),
        };
        Some(
            div()
                .id("channel-header")
                .test_support()
                .w_full()
                .flex_shrink_0()
                .px(px(SPACE_SM))
                .pt(px(SPACE_SM))
                .pb(px(SPACE_XS))
                .flex()
                .items_center()
                .gap(px(SPACE_SM))
                .when(phone, |header| header.child(self.phone_back(cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SPACE_XS))
                        .min_w_0()
                        .flex_1()
                        .when(voice, |row| {
                            // A voice channel's header, as the web's pre-join: the voice
                            // icon, not the text channel's hash.
                            row.child(tipped_mark(
                                "channel-header-voice",
                                Icon::new(LoungeIcon::Volume2).size(18.).color(secondary),
                                "Voice channel",
                            ))
                        })
                        .child(
                            crate::kit::type_text(TEXT_TITLE, title.clone())
                                .id("channel-header-title")
                                .test_support()
                                .role(Role::Heading)
                                .aria_label(title)
                                .min_w_0()
                                .truncate(),
                        )
                        .when(channel.is_private, |row| {
                            row.child(tipped_mark(
                                "channel-header-private",
                                Icon::new(LoungeIcon::Lock).size(18.).color(secondary),
                                "Private channel",
                            ))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(SPACE_XS))
                        .child(notifications)
                        .child(members)
                        .children(more),
                ),
        )
    }

    /// The header's More and, while open, its menu: Search messages and Pinned messages (with
    /// their count), anchored under the button's end as the web's `placement="bottom-end"`.
    fn more_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let pinned = self.pinned_count;
        let toggle = cx.entity().downgrade();
        let button = IconButton::new("header-more", LoungeIcon::Ellipsis, "More")
            .selected(self.more_open)
            .popup_open(self.more_open)
            .track_focus(&self.more_focus)
            .on_click(move |_, _, cx| {
                toggle
                    .update(cx, |shell, cx| {
                        shell.more_open = !shell.more_open;
                        cx.notify();
                    })
                    .ok();
            });
        let open = self.more_open.then(|| {
            let (search, pins, close) = (
                cx.entity().downgrade(),
                cx.entity().downgrade(),
                cx.entity().downgrade(),
            );
            let items = vec![
                MenuItem::new("header-more-search", "Search messages", move |_, cx| {
                    open_from_menu(&search, ShellEvent::OpenSearch, cx);
                })
                .icon(LoungeIcon::Search),
                MenuItem::new(
                    "header-more-pins",
                    if pinned > 0 {
                        format!("Pinned messages ({pinned})")
                    } else {
                        "Pinned messages".to_owned()
                    },
                    move |_, cx| {
                        open_from_menu(&pins, ShellEvent::OpenPins, cx);
                    },
                )
                .icon(LoungeIcon::Pin),
            ];
            let menu = Menu::new("Channel menu", items)
                .id("header-more-menu")
                .on_close(move |reason, window, cx| {
                    close
                        .update(cx, |shell, cx| {
                            shell.more_open = false;
                            // A choice opens a panel, which takes focus itself.
                            if reason != MenuCloseReason::Selected {
                                shell.focus_more(window, cx);
                            }
                            cx.notify();
                        })
                        .ok();
                });
            div()
                .absolute()
                .top_full()
                .right_0()
                .mt(px(crate::kit::ANCHOR_GAP))
                .child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopRight)
                            .snap_to_window_with_margin(px(LAYOUT_GUTTER))
                            .child(div().occlude().child(menu)),
                    )
                    .with_priority(1),
                )
        });
        div()
            .relative()
            .flex_none()
            .child(button)
            .children(open)
            .into_any_element()
    }
}

/// A More item: the menu closes and the shell asks for the item's panel.
fn open_from_menu(shell: &WeakEntity<Shell>, event: ShellEvent, cx: &mut App) {
    shell
        .update(cx, |shell, cx| {
            shell.more_open = false;
            cx.emit(event);
            cx.notify();
        })
        .ok();
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    let mut all = stories_impl::stories();
    all.extend(lounge::stories::stories());
    all.extend(lounge::inbox::stories());
    all.extend(lounge::entrance_stories());
    all.extend(lounge::call::stories::stories());
    all
}

/// A channel's header label: a text channel's hash and name, or a voice channel's name alone,
/// drawn after the voice icon (the web's pre-join), as the channel list draws it.
fn header_title(kind: ChannelKind, name: &str) -> String {
    match kind {
        ChannelKind::Voice => name.to_owned(),
        _ => format!("# {name}"),
    }
}

#[cfg(test)]
mod header_tests {
    // Not `super::*`: its `gpui_kit::*` glob brings a `test` attribute of its own.
    use super::header_title;
    use semaphore_core::model::ChannelKind;

    #[test]
    fn a_voice_channels_header_has_a_voice_icon_not_a_hash() {
        assert_eq!(header_title(ChannelKind::Voice, "AFK"), "AFK");
        assert_eq!(header_title(ChannelKind::Voice, "Squad Up"), "Squad Up");
    }

    #[test]
    fn a_text_channels_header_keeps_its_hash() {
        assert_eq!(header_title(ChannelKind::Text, "general"), "# general");
        // A kind this build doesn't know is drawn as a text channel, as the channel list does.
        assert_eq!(header_title(ChannelKind::Unknown, "x"), "# x");
    }
}

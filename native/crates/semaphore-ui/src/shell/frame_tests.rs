//! The Lounge frame as a view, at a phone's, a tablet's and a desktop's width: the dock, the
//! sheet's foot, the Members button and the right content's close, the side panel's height, the
//! phone's panes and focus, the side panel's drawer (Escape, the scrim, focus), and the members'
//! long press. The shell is inside a `BehaviourRoot`, as in the app, so Escape, presses and focus
//! go through the window's overlay stack.

use super::lounge::lines::MemberGroups;
use super::lounge::{Face, Retry};
use super::press::LONG_PRESS;
use super::source::{Load, MemberRow, OnlineCount, RailCounts, ShellSource};
use super::{ContentSlot, Shell, ShellEvent};
use crate::kit::{BehaviourRoot, PhonePane};
use crate::messages::fixture::{self, Body};
use crate::messages::{ListData, ListOptions, ListStatus, MessageList, NoMedia};
use crate::nav::Route;
use core::prelude::v1::test;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::TextareaState;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::*;
use semaphore_core::model::{
    ChannelKind, ChannelNotifyLevelView, ChannelRow, CommunityCaps, CommunityRow, DisplayRole,
    ErrorView, LoadState, LocalMediaView, MemberSource, NotifyLevel, OwnPresence, SessionState,
    UserView, VoiceRoom, VoiceStatus, VoiceView,
};
use semaphore_core::{ConnectionState, CoreEvent};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

const WIDTHS: [f32; 3] = [390., 900., 1280.];

struct Couch;

fn user(id: &str) -> UserView {
    UserView {
        id: id.into(),
        username: id.into(),
        display_name: None,
        avatar_file_id: None,
    }
}

fn channel(id: &str, kind: ChannelKind, position: i32) -> ChannelRow {
    ChannelRow {
        id: id.into(),
        community_id: "c1".into(),
        name: id.into(),
        kind,
        is_private: false,
        position,
        unread_count: 0,
        mention_count: 0,
        voice_users: Vec::new(),
        voice_deafened: Vec::new(),
        voice_server_muted: Vec::new(),
        voice_replays: Vec::new(),
        slowmode_seconds: 0,
        voice_bitrate_kbps: None,
        permissions: None,
        preset: Default::default(),
    }
}

impl ShellSource for Couch {
    fn session(&self) -> SessionState {
        SessionState::SignedIn { me: user("me") }
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Load::Ready(vec![CommunityRow {
            id: "c1".into(),
            name: "Couch Co-op".into(),
            avatar_file_id: None,
            unread_count: 0,
            mention_count: 0,
        }])
    }
    fn channels(&self, _: &str) -> Load<Vec<ChannelRow>> {
        Load::Ready(vec![
            channel("general", ChannelKind::Text, 0),
            channel("squad", ChannelKind::Voice, 1),
        ])
    }
    fn members(&self, _: &str) -> Load<Vec<MemberRow>> {
        Load::Ready(vec![MemberRow {
            user: user("ana"),
            status: None,
            online: true,
            idle: false,
            display_role: None,
            colour: None,
        }])
    }
    fn rail_counts(&self) -> RailCounts {
        RailCounts::default()
    }
    fn voice(&self) -> VoiceView {
        VoiceView::default()
    }
    fn has_own_entrance(&self, _: &str) -> bool {
        true
    }
    fn can_create_community(&self) -> bool {
        true
    }
}

/// [`Couch`] for someone allowed into the instance admin.
struct AdminCouch;

impl ShellSource for AdminCouch {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Couch.communities()
    }
    fn channels(&self, community_id: &str) -> Load<Vec<ChannelRow>> {
        Couch.channels(community_id)
    }
    fn members(&self, community_id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(community_id)
    }
    fn rail_counts(&self) -> RailCounts {
        Couch.rail_counts()
    }
    fn voice(&self) -> VoiceView {
        Couch.voice()
    }
    fn show_instance_admin(&self) -> bool {
        true
    }
}

/// [`Couch`] with someone listed in its voice room, for the room person row's menu.
struct Voiced;

impl ShellSource for Voiced {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Couch.communities()
    }
    fn channels(&self, community_id: &str) -> Load<Vec<ChannelRow>> {
        let mut rows = Couch.channels(community_id);
        if let Load::Ready(rows) = &mut rows {
            for row in rows {
                if row.id == "squad" {
                    row.voice_users = vec![user("ana")];
                }
            }
        }
        rows
    }
    fn members(&self, community_id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(community_id)
    }
    fn rail_counts(&self) -> RailCounts {
        Couch.rail_counts()
    }
    fn voice(&self) -> VoiceView {
        Couch.voice()
    }
    fn can_create_community(&self) -> bool {
        Couch.can_create_community()
    }
}

type Events = Rc<RefCell<Vec<ShellEvent>>>;
type Asked = Rc<RefCell<Vec<bool>>>;

/// The window's root, as the app's: the shell inside a `BehaviourRoot`.
struct Host {
    shell: Entity<Shell>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        BehaviourRoot::new(div().size_full().child(self.shell.clone()))
    }
}

/// A shell on `route` in a `width` x 800 window, recording its events and every content slot's
/// `take_focus`.
fn shell(
    cx: &mut TestAppContext,
    width: f32,
    route: Route,
) -> (Entity<Shell>, &mut VisualTestContext, Events, Asked) {
    shell_on(cx, width, route, Rc::new(Couch))
}

/// [`shell`] on another source.
fn shell_on(
    cx: &mut TestAppContext,
    width: f32,
    route: Route,
    source: Rc<dyn ShellSource>,
) -> (Entity<Shell>, &mut VisualTestContext, Events, Asked) {
    let asked: Asked = Rc::default();
    let seen = asked.clone();
    let content: ContentSlot = Rc::new(move |props, _, _| {
        // Only what's on screen: the owner is also told when its content isn't.
        if props.shown {
            seen.borrow_mut().push(props.take_focus);
        }
        div().size_full().into_any_element()
    });
    shell_with(cx, width, route, source, content, None, asked)
}

/// [`shell_on`], with the content slot and the frame's call slot the test chooses.
fn shell_with(
    cx: &mut TestAppContext,
    width: f32,
    route: Route,
    source: Rc<dyn ShellSource>,
    content: ContentSlot,
    voice_bar: Option<crate::shell::VoiceBarSlot>,
    asked: Asked,
) -> (Entity<Shell>, &mut VisualTestContext, Events, Asked) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::kit::set_reduced_motion(true, cx);
        crate::messages::init(cx);
    });
    // Under gpui-kit's window root, as `gpui_kit::open_window` puts every app view: it moves
    // focus on Tab.
    let made: Rc<RefCell<Option<Entity<Shell>>>> = Rc::default();
    let keep = made.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let shell = cx.new(|cx| {
            let shell = Shell::new(
                &crate::kit::story_server(),
                source,
                route,
                content,
                ConnectionState::Connected,
                window,
                cx,
            )
            .with_instance_label("moss.social");
            match voice_bar {
                Some(bar) => shell.with_voice_bar(bar),
                None => shell,
            }
        });
        *keep.borrow_mut() = Some(shell.clone());
        let host = cx.new(|_| Host { shell });
        gpui_kit::base::Root::new(host, window, cx)
    });
    let view = made.borrow().clone().expect("built");
    // An active window, as the app's: keys reach focus and Tab moves it.
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(width), px(800.)));
    let events: Events = Rc::default();
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &ShellEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
        .detach();
    });
    draw(cx);
    (view, cx, events, asked)
}

fn general() -> Route {
    Route::Channel {
        community_id: "c1".into(),
        channel_id: "general".into(),
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn has(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn click(cx: &mut VisualTestContext, id: &str) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    draw(cx);
}

fn count(events: &Events, matches: impl Fn(&ShellEvent) -> bool) -> usize {
    events
        .borrow()
        .iter()
        .filter(|event| matches(event))
        .count()
}

// ---------------------------------------------------------------------------------------------
// The dock and the sheet

#[gpui_kit::test]
fn the_dock_opens_a_community_and_the_inbox_at_every_width(cx: &mut TestAppContext) {
    for width in WIDTHS {
        let (view, cx, _, _) = shell(cx, width, Route::DirectMessages);
        click(cx, "community-c1");
        let route = view.read_with(cx, |shell, _| shell.nav().current().clone());
        assert_eq!(route.community_id(), Some("c1"), "at {width}");
        click(cx, "dock-inbox");
        let route = view.read_with(cx, |shell, _| shell.nav().current().clone());
        assert_eq!(route, Route::DirectMessages, "at {width}");
    }
}

#[gpui_kit::test]
fn the_dock_goes_home_from_anywhere_at_every_width(cx: &mut TestAppContext) {
    for width in WIDTHS {
        for start in [general(), Route::DirectMessages, Route::Friends] {
            let (view, cx, _, _) = shell(cx, width, start.clone());
            // A phone shows the dock in its left pane.
            if width < 600. && !has(cx, "dock-home") {
                click(cx, "phone-back");
            }
            click(cx, "dock-home");
            let route = view.read_with(cx, |shell, _| shell.nav().current().clone());
            assert_eq!(route, Route::Home, "at {width} from {start:?}");
        }
    }
}

#[gpui_kit::test]
fn the_docks_home_works_from_the_keyboard(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell(cx, 1280., general());
    // The dock is one keyboard list: its first stop is Home.
    click(cx, "dock-inbox");
    cx.update(|window, cx| window.press("home", cx));
    draw(cx);
    cx.update(|window, cx| window.press("enter", cx));
    draw(cx);
    let route = view.read_with(cx, |shell, _| shell.nav().current().clone());
    assert_eq!(route, Route::Home);
}

#[gpui_kit::test]
fn the_sheets_foot_has_notifications_everywhere_and_the_account_on_a_phone(
    cx: &mut TestAppContext,
) {
    for width in WIDTHS {
        let (_, cx, events, _) = shell(cx, width, general());
        click(cx, "dock-all");
        assert!(has(cx, "sheet-notifications"), "at {width}");
        assert!(has(cx, "sheet-create-community"), "at {width}");
        assert_eq!(has(cx, "sheet-settings"), width < 600., "at {width}");
        click(cx, "sheet-notifications");
        assert_eq!(
            count(&events, |event| matches!(
                event,
                ShellEvent::OpenNotifications
            )),
            1,
            "at {width}"
        );
        assert!(!has(cx, "sheet-notifications"), "the row closes the sheet");
    }
}

// ---------------------------------------------------------------------------------------------
// The account menu

#[gpui_kit::test]
fn the_account_menu_opens_over_the_card_and_sign_out_is_asked_first(cx: &mut TestAppContext) {
    let (view, cx, events, _) = shell(cx, 1280., general());
    assert!(!has(cx, "account-menu"));
    click(cx, "user-card-menu");
    assert!(has(cx, "account-menu"));
    for item in [
        "account-profile",
        "account-settings",
        "account-about",
        "account-sign-out",
    ] {
        assert!(has(cx, item), "{item}");
    }
    assert!(
        !has(cx, "account-admin"),
        "no admin entry without the permission"
    );
    assert!(
        !has(cx, "account-cancel"),
        "a menu, not a dialog with Cancel"
    );
    click(cx, "account-settings");
    assert!(!has(cx, "account-menu"), "a choice closes the menu");
    let route = view.read_with(cx, |shell, _| shell.nav().current().clone());
    assert!(matches!(route, Route::Settings { .. }));

    click(cx, "user-card-menu");
    click(cx, "account-sign-out");
    assert!(!has(cx, "account-menu"));
    assert!(has(cx, "confirm-run"), "Sign out asks first");
    assert_eq!(
        count(&events, |event| matches!(event, ShellEvent::SignOut)),
        0
    );
    click(cx, "confirm-run");
    assert_eq!(
        count(&events, |event| matches!(event, ShellEvent::SignOut)),
        1
    );
}

/// Admin is in the account menu, and in the phone sheet's foot (no account menu there), only for
/// someone allowed in; either opens the dashboard.
#[gpui_kit::test]
fn admin_shows_with_the_permission_and_opens_the_dashboard(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell_on(cx, 1280., general(), Rc::new(AdminCouch));
    click(cx, "user-card-menu");
    assert!(has(cx, "account-admin"));
    click(cx, "account-admin");
    assert!(!has(cx, "account-menu"));
    let route = view.read_with(cx, |shell, _| shell.nav().current().clone());
    assert!(matches!(route, Route::Admin { .. }), "{route:?}");
}

#[gpui_kit::test]
fn the_phone_sheet_has_admin_only_with_the_permission(cx: &mut TestAppContext) {
    let (_, cx, _, _) = shell(cx, 390., general());
    click(cx, "dock-all");
    assert!(has(cx, "sheet-sign-out"));
    assert!(!has(cx, "sheet-admin"), "no permission, no Admin");

    let (view, cx, _, _) = shell_on(cx, 390., general(), Rc::new(AdminCouch));
    click(cx, "dock-all");
    click(cx, "sheet-admin");
    assert!(!has(cx, "sheet-admin"), "the row closes the sheet");
    let route = view.read_with(cx, |shell, _| shell.nav().current().clone());
    assert!(matches!(route, Route::Admin { .. }), "{route:?}");
}

/// Escape closes the account menu and gives focus back to your card's ⋯, as More's menu does.
#[gpui_kit::test]
fn the_account_menu_closed_by_escape_gives_focus_back_to_its_button(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell(cx, 1280., general());
    click(cx, "user-card-menu");
    assert!(has(cx, "account-menu"));
    cx.update(|window, cx| window.press("escape", cx));
    draw(cx);
    assert!(!has(cx, "account-menu"), "Escape closes the menu");
    assert!(
        cx.update(|window, cx| view.read(cx).account_focus.is_focused(window)),
        "focus back on the ⋯"
    );
}

/// A double-click on a room's row asks to join once: the second press lands before core has
/// the first join. Once core reports a voice change, a press may ask again.
#[gpui_kit::test]
fn a_double_click_on_a_room_row_joins_once(cx: &mut TestAppContext) {
    let (view, cx, events, _) = shell(cx, 1280., general());
    let joins = |events: &Events| {
        count(events, |event| {
            matches!(event, ShellEvent::JoinVoice { .. })
        })
    };
    click(cx, "channel-squad");
    click(cx, "channel-squad");
    assert_eq!(joins(&events), 1);
    let route = view.read_with(cx, |shell, _| shell.nav().current().clone());
    assert_eq!(route.channel_id(), Some("squad"), "the row opens the room");
    // What core's voice change does.
    view.update(cx, |shell, _| shell.join_pending = None);
    click(cx, "channel-squad");
    assert_eq!(joins(&events), 2);
}

#[gpui_kit::test]
fn the_update_card_sits_under_the_left_islands_list_not_over_it(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell(cx, 1280., general());
    cx.update(|_, cx| {
        let banner = cx.new(|cx| {
            let mut banner = crate::update::UpdateBanner::new(cx);
            banner.set_status(
                Some(crate::update::UpdateStatus::Ready {
                    version: "1.4.0".into(),
                    how: crate::update::ReadyHow::Restart,
                }),
                cx,
            );
            banner
        });
        view.update(cx, |shell, _| {
            shell.update_banner = Some(Rc::new(move |_: &mut Window, _: &mut App| {
                Some(banner.clone().into_any_element())
            }));
        });
    });
    draw(cx);
    let card = bounds_of(cx, "update-banner");
    // The left island's scrolling list: the left scroll handle's viewport.
    let body = view.read_with(cx, |shell, _| shell.left_scroll.bounds());
    let user = bounds_of(cx, "user-card");
    assert!(body.size.height > px(100.), "the list keeps room: {body:?}");
    assert!(
        body.bottom() <= card.top(),
        "the list ends above the card: {body:?} / {card:?}"
    );
    assert!(
        card.bottom() <= user.top(),
        "the card is above your own card"
    );
}

#[gpui_kit::test]
fn the_phone_sheets_sign_out_is_asked_first_too(cx: &mut TestAppContext) {
    let (_, cx, events, _) = shell(cx, 390., general());
    click(cx, "dock-all");
    click(cx, "sheet-sign-out");
    assert!(has(cx, "confirm-run"));
    click(cx, "confirm-cancel");
    assert!(!has(cx, "confirm-run"));
    assert_eq!(
        count(&events, |event| matches!(event, ShellEvent::SignOut)),
        0
    );
}

// ---------------------------------------------------------------------------------------------
// The members and the right content

#[gpui_kit::test]
fn the_members_show_beside_at_wide_and_on_request_below(cx: &mut TestAppContext) {
    for width in WIDTHS {
        let (_, cx, _, _) = shell(cx, width, general());
        if width < 600. {
            // A phone on a channel shows the centre, whose header has Members.
            assert!(has(cx, "phone-back"));
        }
        assert_eq!(has(cx, "member-ana"), width >= 1200., "default at {width}");
        click(cx, "members-toggle");
        assert_eq!(has(cx, "member-ana"), width < 1200., "toggled at {width}");
    }
}

#[gpui_kit::test]
fn escape_closes_the_members_sheet_below_wide(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell(cx, 900., general());
    click(cx, "members-toggle");
    assert!(has(cx, "member-ana"));
    cx.update(|window, cx| window.press("escape", cx));
    draw(cx);
    assert!(!has(cx, "member-ana"));
    assert_eq!(view.read_with(cx, |shell, _| shell.right_open), Some(false));
}

/// Stands in for pins: the side panel the owner opens.
struct Pins;

impl Render for Pins {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id("pins-panel").test_support().size_full()
    }
}

fn closes(events: &Events) -> usize {
    count(events, |event| matches!(event, ShellEvent::CloseSidePanel))
}

fn open_pins(view: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        let pins = cx.new(|_| Pins);
        view.update(cx, |shell, cx| shell.set_side_panel(Some(pins.into()), cx));
    });
    draw(cx);
}

/// The members were hidden, so they show only because Members asked for them.
#[gpui_kit::test]
fn members_replace_an_open_side_panel(cx: &mut TestAppContext) {
    let (view, cx, events, _) = shell(cx, 1280., general());
    click(cx, "members-toggle");
    assert!(!has(cx, "member-ana"), "hidden first");
    cx.update(|window, cx| {
        let pins = cx.new(|_| Pins);
        view.update(cx, |shell, cx| shell.set_side_panel(Some(pins.into()), cx));
        window.refresh();
    });
    draw(cx);
    assert!(has(cx, "pins-panel"));
    assert!(!has(cx, "member-ana"), "the panel takes the members' place");
    click(cx, "members-toggle");
    assert_eq!(closes(&events), 1);
    view.update(cx, |shell, cx| shell.set_side_panel(None, cx));
    draw(cx);
    assert!(
        has(cx, "member-ana"),
        "and the members show once it's closed"
    );
}

/// The community header's members button is the same action as the centre header's.
#[gpui_kit::test]
fn the_community_headers_members_button_replaces_an_open_side_panel(cx: &mut TestAppContext) {
    let (view, cx, events, _) = shell(cx, 1280., general());
    click(cx, "members-toggle");
    open_pins(&view, cx);
    assert!(has(cx, "community-members"), "offered while pins show");
    click(cx, "community-members");
    assert_eq!(closes(&events), 1, "it asks the owner to close pins");
    view.update(cx, |shell, cx| shell.set_side_panel(None, cx));
    draw(cx);
    assert!(has(cx, "member-ana"), "the members replace the panel");
}

fn member(id: &str, online: bool) -> MemberRow {
    MemberRow {
        user: user(id),
        status: None,
        online,
        idle: false,
        display_role: None,
        colour: None,
    }
}

fn private_channel(id: &str, position: i32) -> ChannelRow {
    ChannelRow {
        is_private: true,
        ..channel(id, ChannelKind::Text, position)
    }
}

fn load_error<T>(message: &str) -> Load<T> {
    Load::Failed(ErrorView {
        code: "NETWORK".into(),
        message: message.into(),
        retryable: true,
        retry_after_ms: None,
    })
}

fn secret() -> Route {
    Route::Channel {
        community_id: "c1".into(),
        channel_id: "secret".into(),
    }
}

/// A community (`ana`) with a public and a private channel (`bob` in the private one), whose
/// channel list and private members each load as the test asks.
struct MembersSource {
    community_members: RefCell<Vec<MemberRow>>,
    /// Set while core doesn't know whose list the open channel shows.
    pending: Cell<bool>,
    channel_list: RefCell<Load<Vec<ChannelRow>>>,
    channel_members: RefCell<Load<Vec<MemberRow>>>,
    channel_list_reads: Cell<usize>,
    channel_members_reads: Cell<usize>,
}

impl MembersSource {
    fn new(channel_list: Load<Vec<ChannelRow>>, channel_members: Load<Vec<MemberRow>>) -> Self {
        Self {
            community_members: RefCell::new(vec![member("ana", true)]),
            pending: Cell::new(false),
            channel_list: RefCell::new(channel_list),
            channel_members: RefCell::new(channel_members),
            channel_list_reads: Cell::default(),
            channel_members_reads: Cell::default(),
        }
    }

    fn set_channel_list(&self, channels: Load<Vec<ChannelRow>>) {
        *self.channel_list.borrow_mut() = channels;
    }

    fn set_channel_members(&self, members: Load<Vec<MemberRow>>) {
        *self.channel_members.borrow_mut() = members;
    }
}

impl ShellSource for MembersSource {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Couch.communities()
    }
    fn channels(&self, _: &str) -> Load<Vec<ChannelRow>> {
        self.channel_list_reads
            .set(self.channel_list_reads.get() + 1);
        self.channel_list.borrow().clone()
    }
    fn members(&self, _: &str) -> Load<Vec<MemberRow>> {
        Load::Ready(self.community_members.borrow().clone())
    }
    fn member_source(&self, _: &str, channel_id: &str) -> MemberSource {
        let private = matches!(&*self.channel_list.borrow(), Load::Ready(rows)
            if rows.iter().any(|row| row.id == channel_id && row.is_private));
        match (self.pending.get(), private) {
            (true, _) => MemberSource::Pending,
            (false, true) => MemberSource::Channel,
            (false, false) => MemberSource::Community,
        }
    }
    fn channel_members(&self, _: &str) -> Load<Vec<MemberRow>> {
        self.channel_members_reads
            .set(self.channel_members_reads.get() + 1);
        self.channel_members.borrow().clone()
    }
    fn rail_counts(&self) -> RailCounts {
        RailCounts::default()
    }
    fn voice(&self) -> VoiceView {
        VoiceView::default()
    }
    fn can_create_community(&self) -> bool {
        true
    }
}

fn channel_rows() -> Vec<ChannelRow> {
    vec![
        channel("general", ChannelKind::Text, 0),
        private_channel("secret", 1),
    ]
}

fn shows_couldnt_load_members(cx: &mut VisualTestContext, message: &str) -> bool {
    let label = format!("Couldn't load members. {message}");
    cx.update(|window, _| window.try_find_by_label(&label).is_some())
        && has(cx, "members-load-error-action")
}

fn members_loading(cx: &mut VisualTestContext) -> bool {
    !has(cx, "member-ana") && !has(cx, "member-bob") && !has(cx, "members-load-error-action")
}

#[test]
fn the_members_online_count_shows_only_for_ready_or_empty_lists() {
    let groups = MemberGroups::default();
    assert_eq!(
        super::frame::members_around(&Face::Ready, &groups, false, OnlineCount::default()),
        Some(0)
    );
    assert_eq!(
        super::frame::members_around(&Face::Empty, &groups, false, OnlineCount::default()),
        Some(0)
    );
    assert_eq!(
        super::frame::members_around(&Face::Loading, &groups, false, OnlineCount::default()),
        None,
        "no count while loading"
    );
    assert_eq!(
        super::frame::members_around(
            &Face::Error("Nope".into(), Retry::new(|_, _| {})),
            &groups,
            false,
            OnlineCount::default()
        ),
        None,
        "no count when the list failed"
    );
}

#[gpui_kit::test]
fn public_and_private_channels_show_their_own_members(cx: &mut TestAppContext) {
    let source = Rc::new(MembersSource::new(
        Load::Ready(channel_rows()),
        Load::Ready(vec![member("bob", true)]),
    ));
    let (_, cx, _, _) = shell_on(cx, 1280., general(), source);
    assert!(
        has(cx, "member-ana"),
        "a public channel lists the community"
    );
    assert!(!has(cx, "member-bob"));
    click(cx, "channel-secret");
    assert!(has(cx, "member-bob"), "a private channel lists its own");
    assert!(!has(cx, "member-ana"));
    click(cx, "channel-general");
    assert!(has(cx, "member-ana"), "back to the community");
    assert!(!has(cx, "member-bob"));
}

#[gpui_kit::test]
fn a_channel_turning_private_and_public_again_while_open_switches_its_members(
    cx: &mut TestAppContext,
) {
    let source = Rc::new(MembersSource::new(
        Load::Ready(vec![
            channel("general", ChannelKind::Text, 0),
            channel("secret", ChannelKind::Text, 1),
        ]),
        Load::Ready(vec![member("bob", true)]),
    ));
    let (_, cx, _, _) = shell_on(cx, 1280., secret(), source.clone());
    assert!(has(cx, "member-ana"), "public: the community's members");
    assert!(!has(cx, "member-bob"));
    source.set_channel_list(Load::Ready(channel_rows()));
    draw(cx);
    assert!(has(cx, "member-bob"), "turned private: its own members");
    assert!(!has(cx, "member-ana"));
    source.set_channel_list(Load::Ready(vec![
        channel("general", ChannelKind::Text, 0),
        channel("secret", ChannelKind::Text, 1),
    ]));
    draw(cx);
    assert!(has(cx, "member-ana"), "public again: the community's");
    assert!(!has(cx, "member-bob"));
}

#[gpui_kit::test]
fn a_loading_channel_list_shows_the_members_skeleton(cx: &mut TestAppContext) {
    let source = Rc::new(MembersSource::new(
        Load::Loading,
        Load::Ready(vec![member("bob", true)]),
    ));
    let (_, cx, _, _) = shell_on(cx, 1280., general(), source);
    assert!(members_loading(cx), "the members panel shows its skeleton");
    assert!(!has(cx, "member-ana"));
    assert!(!has(cx, "member-bob"));
}

#[gpui_kit::test]
fn a_failed_channel_list_shows_couldnt_load_members_and_try_again(cx: &mut TestAppContext) {
    let source = Rc::new(MembersSource::new(
        load_error("Couldn't reach the server"),
        Load::Ready(vec![member("bob", true)]),
    ));
    let (_, cx, events, _) = shell_on(cx, 1280., general(), source.clone());
    assert!(shows_couldnt_load_members(cx, "Couldn't reach the server"));
    assert!(!has(cx, "member-ana"));
    assert!(!has(cx, "member-bob"));
    let reads = source.channel_list_reads.get();
    click(cx, "members-load-error-action");
    assert_eq!(
        count(&events, |event| matches!(event, ShellEvent::Retry)),
        1
    );
    assert!(
        source.channel_list_reads.get() > reads,
        "Try again reads the channel list again"
    );
}

#[gpui_kit::test]
fn a_private_channels_loading_or_failed_members_never_show_the_community(cx: &mut TestAppContext) {
    let source = Rc::new(MembersSource::new(
        Load::Ready(channel_rows()),
        Load::Loading,
    ));
    let (_, cx, _, _) = shell_on(cx, 1280., secret(), source.clone());
    assert!(members_loading(cx));
    assert!(!has(cx, "member-ana"));
    assert!(!has(cx, "member-bob"));
    source.set_channel_members(load_error("The server didn't answer."));
    draw(cx);
    assert!(shows_couldnt_load_members(cx, "The server didn't answer."));
    assert!(!has(cx, "member-ana"));
    assert!(!has(cx, "member-bob"));
}

#[gpui_kit::test]
fn a_private_channels_failed_members_offer_try_again_that_reads_again(cx: &mut TestAppContext) {
    let source = Rc::new(MembersSource::new(
        Load::Ready(channel_rows()),
        load_error("Forbidden"),
    ));
    let (_, cx, events, _) = shell_on(cx, 1280., secret(), source.clone());
    assert!(shows_couldnt_load_members(cx, "Forbidden"));
    assert!(!has(cx, "member-ana"));
    let reads = source.channel_members_reads.get();
    click(cx, "members-load-error-action");
    assert_eq!(
        count(&events, |event| matches!(event, ShellEvent::Retry)),
        1
    );
    assert!(
        source.channel_members_reads.get() > reads,
        "Try again reads the channel members again"
    );
    source.set_channel_members(Load::Ready(vec![member("bob", true)]));
    draw(cx);
    assert!(has(cx, "member-bob"));
    assert!(!has(cx, "member-ana"));
}

/// A member holding a coloured role that is listed on its own.
fn coloured(id: &str, role: &str, position: i32) -> MemberRow {
    MemberRow {
        display_role: Some(DisplayRole {
            id: role.into(),
            name: role.into(),
            position,
            colour: Some("#3366ff".into()),
        }),
        colour: Some("#3366ff".into()),
        ..member(id, true)
    }
}

fn row_label(cx: &mut VisualTestContext, id: &str) -> String {
    let id = format!("member-row-{id}");
    cx.update(|window, _| window.find(id).label().unwrap_or_default().to_owned())
}

#[gpui_kit::test]
fn a_restricted_channel_groups_its_coloured_viewers_by_role(cx: &mut TestAppContext) {
    let source = Rc::new(MembersSource::new(
        Load::Ready(channel_rows()),
        Load::Ready(vec![
            member("cy", true),
            coloured("bob", "Mods", 2),
            coloured("dee", "Admins", 1),
        ]),
    ));
    *source.community_members.borrow_mut() = vec![coloured("ana", "Admins", 1)];
    let (_, cx, _, _) = shell_on(cx, 1280., secret(), source);
    assert!(!has(cx, "member-ana"), "not a viewer");
    assert!(row_label(cx, "dee").contains("Admins, online"));
    assert!(row_label(cx, "bob").contains("Mods, online"));
    let top = |cx: &mut VisualTestContext, id: &str| bounds_of(cx, id).top();
    let (dee, bob, cy) = (
        top(cx, "member-dee"),
        top(cx, "member-bob"),
        top(cx, "member-cy"),
    );
    assert!(dee < bob && bob < cy, "by role position, then Online");
}

#[gpui_kit::test]
fn switching_to_a_restricted_channel_never_draws_anyone_outside_its_viewers(
    cx: &mut TestAppContext,
) {
    let source = Rc::new(MembersSource::new(
        Load::Ready(channel_rows()),
        Load::Loading,
    ));
    *source.community_members.borrow_mut() =
        vec![coloured("ana", "Admins", 1), coloured("bob", "Mods", 2)];
    let (_, cx, _, _) = shell_on(cx, 1280., general(), source.clone());
    assert!(has(cx, "member-ana") && has(cx, "member-bob"));

    // Whose list it is isn't known, then its viewers are being read, then the read failed.
    source.pending.set(true);
    click(cx, "channel-secret");
    assert!(members_loading(cx), "pending");
    source.pending.set(false);
    draw(cx);
    assert!(members_loading(cx), "loading");
    source.set_channel_members(load_error("Forbidden"));
    draw(cx);
    assert!(shows_couldnt_load_members(cx, "Forbidden"));
    assert!(!has(cx, "member-ana") && !has(cx, "member-bob"));

    source.set_channel_members(Load::Ready(vec![coloured("bob", "Mods", 2)]));
    draw(cx);
    assert!(has(cx, "member-bob"));
    assert!(!has(cx, "member-ana"), "not a viewer");
}

fn bounds_of(cx: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id.clone()).expect("drawn").bounds())
}

/// Below wide the side panel is a drawer: 400 px at the right edge, full height, or the whole
/// window on a phone; a press on the dimmed page asks the owner to close it.
#[gpui_kit::test]
fn a_side_panels_drawer_and_its_scrim_below_wide(cx: &mut TestAppContext) {
    for width in [599., 900.] {
        let (view, cx, events, _) = shell(cx, width, general());
        open_pins(&view, cx);
        let drawer = bounds_of(cx, "drawer-panel");
        let expected_width = if width < 600. { width } else { 400. };
        assert_eq!(drawer.size.width, px(expected_width), "at {width}");
        assert_eq!(drawer.size.height, px(800.), "full height at {width}");
        assert_eq!(drawer.right(), px(width), "at the right edge at {width}");
        assert!(has(cx, "pins-panel"));
        if width >= 600. {
            // The scrim's left part, clear of the drawer.
            let at = point(px(40.), px(400.));
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
            draw(cx);
            assert_eq!(closes(&events), 1, "the scrim at {width}");
        } else {
            cx.update(|window, cx| window.press("escape", cx));
            draw(cx);
            assert_eq!(closes(&events), 1, "Escape closes the phone's at {width}");
        }
    }
}

/// A thread is the right island at wide, the drawer at compact, and on a phone the conversation's
/// cover: the shell draws no layer for it and leaves the channel's header to the cover.
#[gpui_kit::test]
fn a_thread_is_the_island_the_drawer_or_the_phones_cover(cx: &mut TestAppContext) {
    for width in WIDTHS {
        let (view, cx, _, _) = shell(cx, width, general());
        cx.update(|_, cx| {
            let thread = cx.new(|_| Pins);
            view.update(cx, |shell, cx| {
                shell.set_side_panel_over_chat(Some(thread.into()), cx)
            });
        });
        draw(cx);
        assert_eq!(
            has(cx, "side-panel"),
            width >= 600.,
            "the shell draws the panel beside the chat at {width}"
        );
        assert_eq!(
            has(cx, "drawer-panel"),
            (600. ..1200.).contains(&width),
            "at {width}"
        );
        assert_eq!(
            has(cx, "channel-header"),
            width >= 600.,
            "a phone's cover replaces the channel header at {width}"
        );
        if width < 600. {
            // The shell would draw a full-window drawer for any other panel; a cover is the
            // conversation's own.
            assert!(!has(cx, "drawer-panel"), "no drawer on a phone's cover");
        }
    }
    // Any other panel on a phone is still the full-window drawer, with the header above it.
    let (view, cx, _, _) = shell(cx, 390., general());
    open_pins(&view, cx);
    assert!(has(cx, "drawer-panel"));
}

/// A panel with two controls that take focus, as pins' Close and a row.
struct FocusPanel {
    root: FocusHandle,
    inner: FocusHandle,
    second: FocusHandle,
}

impl Render for FocusPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("pins-panel")
            .test_support()
            .track_focus(&self.root)
            .size_full()
            .child(
                div()
                    .id("panel-inner")
                    .track_focus(&self.inner)
                    .child("inner"),
            )
            .child(
                div()
                    .id("panel-second")
                    .track_focus(&self.second)
                    .child("second"),
            )
    }
}

/// The drawer is a modal layer: Escape closes it from wherever focus is, focus moves in as it
/// opens, Tab stays inside, and focus goes back to the opener as it closes.
#[gpui_kit::test]
fn the_drawer_takes_focus_traps_tab_closes_on_escape_and_gives_focus_back(cx: &mut TestAppContext) {
    for width in [390., 900.] {
        let (view, cx, events, _) = shell(cx, width, general());
        // Escape from outside the panel: focus is on the shell, not in the drawer.
        open_pins(&view, cx);
        cx.update(|window, cx| {
            let shell_focus = view.read(cx).focus.clone();
            window.focus(&shell_focus, cx);
        });
        draw(cx);
        cx.update(|window, cx| window.press("escape", cx));
        draw(cx);
        assert_eq!(closes(&events), 1, "Escape from anywhere at {width}");
        view.update(cx, |shell, cx| shell.set_side_panel(None, cx));
        draw(cx);

        let opener = cx
            .update(|window, cx| window.focused(cx))
            .expect("focus somewhere");
        let (root, inner, second) = cx.update(|_, cx| {
            let root = cx.focus_handle();
            let inner = cx.focus_handle().tab_stop(true);
            let second = cx.focus_handle().tab_stop(true);
            let panel = cx.new(|_| FocusPanel {
                root: root.clone(),
                inner: inner.clone(),
                second: second.clone(),
            });
            view.update(cx, |shell, cx| shell.set_side_panel(Some(panel.into()), cx));
            (root, inner, second)
        });
        draw(cx);
        assert!(
            cx.update(|window, _| inner.is_focused(window)),
            "focus moves to the drawer's first control at {width}"
        );
        // Tab moves between the two and wraps round inside, never to the shell under the scrim.
        for press in 1..=6 {
            cx.update(|window, cx| window.press("tab", cx));
            draw(cx);
            let on = if press % 2 == 1 { &second } else { &inner };
            assert!(
                cx.update(|window, _| on.is_focused(window)),
                "Tab {press} stays in the drawer at {width}"
            );
        }
        assert!(cx.update(|window, cx| root.contains_focused(window, cx)));
        cx.update(|window, cx| window.press("escape", cx));
        draw(cx);
        assert_eq!(closes(&events), 2, "Escape from inside at {width}");
        view.update(cx, |shell, cx| shell.set_side_panel(None, cx));
        draw(cx);
        assert!(
            cx.update(|window, _| opener.is_focused(window)),
            "focus goes back to the opener at {width}"
        );
    }
}

/// A thread's panel: a header over a real message list that fills the rest, as `ThreadPane`.
struct Thread {
    list: Entity<MessageList>,
}

impl Render for Thread {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().h(px(48.)).child("Thread"))
            .child(div().flex_1().min_h_0().child(self.list.clone()))
    }
}

#[gpui_kit::test]
fn a_side_panels_list_gets_the_height_at_every_width(cx: &mut TestAppContext) {
    for width in WIDTHS {
        let (view, cx, _, _) = shell(cx, width, general());
        cx.update(|_, cx| {
            let list = cx.new(|cx| {
                let rows = (0..20)
                    .map(|seq| {
                        fixture::message(
                            seq,
                            fixture::me(),
                            fixture::NOW_MS + seq * 60_000,
                            Body::default().text(&format!("reply {seq}")),
                        )
                    })
                    .collect();
                MessageList::new(
                    ListData {
                        me_id: "me".into(),
                        rows,
                        replies: HashMap::new(),
                        status: ListStatus::Ready,
                    },
                    Rc::new(NoMedia),
                    ListOptions {
                        scrollbar: false,
                        ..ListOptions::default()
                    },
                    cx,
                )
            });
            let thread = cx.new(|_| Thread { list });
            view.update(cx, |shell, cx| {
                shell.set_side_panel(Some(thread.into()), cx)
            });
        });
        draw(cx);
        // A list with no height draws one row (its bottom padding is all it gets); with the
        // panel's height it draws many.
        let drawn = cx.update(|window, _| {
            (0..20u64)
                .filter(|index| {
                    window
                        .try_find(ElementId::NamedInteger("message".into(), *index))
                        .is_some_and(|row| row.visible())
                })
                .count()
        });
        assert!(
            drawn >= 10,
            "the replies get the panel's height at {width}: {drawn} rows drawn"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The phone's panes and focus

/// A source in a call in Squad Up, for the frame's call slot.
struct InCall;

fn call_voice() -> VoiceView {
    VoiceView {
        status: VoiceStatus::Connected,
        channel_id: Some("squad".into()),
        room: Some(VoiceRoom::Channel {
            channel_id: "squad".into(),
            community_id: Some("c1".into()),
        }),
        local: LocalMediaView {
            may_speak: true,
            ..LocalMediaView::default()
        },
        ..VoiceView::default()
    }
}

impl ShellSource for InCall {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Couch.communities()
    }
    fn channels(&self, community_id: &str) -> Load<Vec<ChannelRow>> {
        Couch.channels(community_id)
    }
    fn members(&self, community_id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(community_id)
    }
    fn rail_counts(&self) -> RailCounts {
        Couch.rail_counts()
    }
    fn voice(&self) -> VoiceView {
        call_voice()
    }
    fn can_create_community(&self) -> bool {
        Couch.can_create_community()
    }
}

#[gpui_kit::test]
fn a_phone_back_from_the_call_view_keeps_the_call_bar(cx: &mut TestAppContext) {
    // The app's content slot: it reports the stage as shown only while the centre is drawn.
    let voice = call_voice();
    let stage_shown: Rc<Cell<bool>> = Rc::default();
    let showing = stage_shown.clone();
    let content: ContentSlot = Rc::new(move |props, _, _| {
        showing.set(props.call_stage_drawn(&voice));
        div().size_full().into_any_element()
    });
    // The app's call slot: no bar while the stage draws its own controls.
    let drawn = stage_shown.clone();
    let bar: crate::shell::VoiceBarSlot = Rc::new(move |_, _| {
        (!drawn.get()).then(|| div().id("frame-call-bar").test_support().into())
    });
    let route = Route::Channel {
        community_id: "c1".into(),
        channel_id: "squad".into(),
    };
    let (view, cx, _, _) = shell_with(
        cx,
        390.,
        route,
        Rc::new(InCall),
        content,
        Some(bar),
        Rc::default(),
    );
    assert!(has(cx, "phone-back"));
    assert!(!has(cx, "frame-call-bar"), "the stage's own bar");
    // Back to the left pane: the route is still the call's channel, nothing of the stage shows,
    // so the bar must.
    click(cx, "phone-back");
    assert_eq!(
        view.read_with(cx, |shell, _| shell.phone_pane),
        PhonePane::Left
    );
    assert!(
        has(cx, "frame-call-bar"),
        "left pane in front: nobody loses Mute, Deafen and Leave"
    );
    // Its channel row shows the centre again, with the stage.
    click(cx, "channel-squad");
    assert!(!has(cx, "frame-call-bar"));
}

#[gpui_kit::test]
fn a_phone_asks_the_composer_for_focus_only_when_the_centre_shows(cx: &mut TestAppContext) {
    let (view, cx, _, asked) = shell(cx, 390., Route::DirectMessages);
    asked.borrow_mut().clear();
    // What the dock's community does: the community's home, its left pane.
    click(cx, "community-c1");
    assert_eq!(
        view.read_with(cx, |shell, _| shell.phone_pane),
        PhonePane::Left
    );
    assert!(
        !asked.borrow().contains(&true),
        "no focus for a centre that isn't drawn: {:?}",
        asked.borrow()
    );
    // Tab still moves focus, onto a control that is drawn.
    let before = cx.update(|window, cx| window.focused(cx));
    cx.update(|window, cx| window.press("tab", cx));
    draw(cx);
    let after = cx.update(|window, cx| window.focused(cx));
    assert!(after.is_some() && after != before, "Tab moved focus");
    // Its channel row shows the centre, which takes the focus then.
    click(cx, "channel-general");
    assert_eq!(
        view.read_with(cx, |shell, _| shell.phone_pane),
        PhonePane::Centre
    );
    assert!(asked.borrow().contains(&true), "{:?}", asked.borrow());
}

#[gpui_kit::test]
fn a_right_click_on_a_room_person_asks_for_their_menu(cx: &mut TestAppContext) {
    let (_, cx, events, _) = shell_on(cx, 1280., general(), Rc::new(Voiced));
    cx.update(|window, cx| window.right_click("room-person-squad-ana", cx));
    draw(cx);
    let menus: Vec<_> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            ShellEvent::VoicePersonMenu {
                community_id,
                channel_id,
                user_id,
                ..
            } => Some((community_id.clone(), channel_id.clone(), user_id.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(menus, [("c1".into(), "squad".into(), "ana".into())]);
}

// ---------------------------------------------------------------------------------------------
// The members' long press

fn row_centre(cx: &mut VisualTestContext) -> Point<Pixels> {
    cx.update(|window, _| {
        window
            .try_find("member-ana")
            .expect("ana's row is drawn")
            .bounds()
            .center()
    })
}

fn menus(events: &Events) -> usize {
    count(
        events,
        |event| matches!(event, ShellEvent::MemberMenu { user_id, .. } if user_id == "ana"),
    )
}

fn profiles(events: &Events) -> usize {
    count(events, |event| {
        matches!(event, ShellEvent::OpenProfile { .. })
    })
}

#[gpui_kit::test]
fn a_long_press_on_a_phone_opens_the_menu_and_its_release_isnt_a_click(cx: &mut TestAppContext) {
    let (_, cx, events, _) = shell(cx, 390., general());
    click(cx, "members-toggle");
    let at = row_centre(cx);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.executor()
        .advance_clock(LONG_PRESS - Duration::from_millis(1));
    draw(cx);
    assert_eq!(menus(&events), 0, "not yet");
    cx.executor().advance_clock(Duration::from_millis(2));
    draw(cx);
    assert_eq!(menus(&events), 1, "held long enough");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert_eq!(
        profiles(&events),
        0,
        "the release that ends it opens nothing"
    );

    // A short tap is a click: the profile, and no menu after it.
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.executor().advance_clock(LONG_PRESS * 2);
    draw(cx);
    assert_eq!((menus(&events), profiles(&events)), (1, 1));

    // A drag past the slop cancels it.
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    let away = point(at.x, at.y + px(40.));
    cx.simulate_mouse_move(away, Some(MouseButton::Left), Modifiers::default());
    cx.executor().advance_clock(LONG_PRESS * 2);
    draw(cx);
    assert_eq!(menus(&events), 1, "a drag isn't a long press");
}

#[gpui_kit::test]
fn a_held_mouse_on_a_desktop_is_no_long_press(cx: &mut TestAppContext) {
    let (_, cx, events, _) = shell(cx, 1280., general());
    let at = row_centre(cx);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.executor().advance_clock(LONG_PRESS * 2);
    draw(cx);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert_eq!((menus(&events), profiles(&events)), (0, 1));
}

// ---------------------------------------------------------------------------------------------
// The community home (B12)

/// Couch Co-op with only its voice room, where the user may create channels; or, with `lists`
/// set, every list in that load state.
struct RoomsOnly {
    lists: Option<Load<()>>,
}

fn rooms_only() -> Rc<dyn ShellSource> {
    Rc::new(RoomsOnly { lists: None })
}

fn as_load<T>(lists: &Load<()>, ready: impl FnOnce() -> T) -> Load<T> {
    match lists {
        Load::Loading => Load::Loading,
        Load::Failed(error) => Load::Failed(error.clone()),
        Load::Ready(()) => Load::Ready(ready()),
    }
}

impl ShellSource for RoomsOnly {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        match &self.lists {
            Some(lists) => as_load(lists, Vec::new),
            None => Couch.communities(),
        }
    }
    fn channels(&self, _: &str) -> Load<Vec<ChannelRow>> {
        Load::Ready(vec![channel("squad", ChannelKind::Voice, 1)])
    }
    fn members(&self, id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(id)
    }
    fn rail_counts(&self) -> RailCounts {
        RailCounts::default()
    }
    fn voice(&self) -> VoiceView {
        VoiceView::default()
    }
    fn community_caps(&self, _: &str) -> CommunityCaps {
        CommunityCaps {
            create_channel: true,
            ..CommunityCaps::default()
        }
    }
}

/// Couch Co-op's channels loaded while the communities are still on their way.
struct CommunitiesLoading;

impl ShellSource for CommunitiesLoading {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Load::Loading
    }
    fn channels(&self, id: &str) -> Load<Vec<ChannelRow>> {
        Couch.channels(id)
    }
    fn members(&self, id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(id)
    }
    fn rail_counts(&self) -> RailCounts {
        RailCounts::default()
    }
    fn voice(&self) -> VoiceView {
        VoiceView::default()
    }
}

fn couch() -> Route {
    Route::Community {
        community_id: "c1".into(),
    }
}

fn pane(view: &Entity<Shell>, cx: &mut VisualTestContext) -> PhonePane {
    view.read_with(cx, |shell, _| shell.phone_pane)
}

#[gpui_kit::test]
fn a_phone_opening_a_community_shows_its_home_though_the_route_settles(cx: &mut TestAppContext) {
    // Opening the community (the app's first landing does this) settles on its first text
    // channel, and a phone shows the home: its channels and rooms.
    let (view, cx, _, _) = shell(cx, 390., Route::DirectMessages);
    view.update(cx, |shell, cx| shell.navigate(couch(), cx));
    draw(cx);
    assert_eq!(
        view.read_with(cx, |shell, _| shell.nav().current().clone()),
        general()
    );
    assert_eq!(pane(&view, cx), PhonePane::Left);
    assert!(has(cx, "channel-general"));
    // A channel shows the chat; Back from it is the home again.
    click(cx, "channel-general");
    assert_eq!(pane(&view, cx), PhonePane::Centre);
    click(cx, "phone-back");
    assert_eq!(pane(&view, cx), PhonePane::Left);
}

#[gpui_kit::test]
fn a_phone_deep_link_to_a_community_shows_its_home(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell(cx, 390., Route::DirectMessages);
    let opened = view.update(cx, |shell, cx| {
        shell.open_deep_link(
            "semaphore://community/00000000-0000-4000-8000-000000000001",
            cx,
        )
    });
    draw(cx);
    assert!(opened);
    assert_eq!(pane(&view, cx), PhonePane::Left);
}

#[gpui_kit::test]
fn a_phone_home_shows_the_owner_nothing(cx: &mut TestAppContext) {
    // The home settles on #general, but its chat isn't on screen: the owner is never asked to
    // show it, so it marks nothing read (only `shown` calls are recorded).
    let (view, cx, _, asked) = shell(cx, 390., Route::DirectMessages);
    asked.borrow_mut().clear();
    view.update(cx, |shell, cx| shell.navigate(couch(), cx));
    draw(cx);
    assert_eq!(pane(&view, cx), PhonePane::Left);
    assert!(asked.borrow().is_empty(), "{:?}", asked.borrow());
    // The chat is.
    click(cx, "channel-general");
    assert!(!asked.borrow().is_empty());
}

#[gpui_kit::test]
fn back_returns_to_the_pane_each_entry_was_left_on(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell(cx, 390., Route::DirectMessages);
    let settings = || Route::Settings {
        tab: Default::default(),
    };
    // Left from the home: Back is the home, though its route is the channel's.
    view.update(cx, |shell, cx| shell.navigate(couch(), cx));
    view.update(cx, |shell, cx| shell.navigate(settings(), cx));
    assert_eq!(pane(&view, cx), PhonePane::Centre);
    view.update(cx, |shell, cx| shell.go_back(cx));
    assert_eq!(
        view.read_with(cx, |shell, _| shell.nav().current().clone()),
        general()
    );
    assert_eq!(pane(&view, cx), PhonePane::Left);
    // Left from the chat: Back is the chat.
    view.update(cx, |shell, cx| shell.navigate(general(), cx));
    view.update(cx, |shell, cx| {
        shell.phone_pane = PhonePane::Centre;
        shell.navigate(settings(), cx)
    });
    view.update(cx, |shell, cx| shell.go_back(cx));
    assert_eq!(pane(&view, cx), PhonePane::Centre);
    // And Back again, to the inbox's list.
    view.update(cx, |shell, cx| shell.go_back(cx));
    assert_eq!(
        view.read_with(cx, |shell, _| shell.nav().current().clone()),
        Route::DirectMessages
    );
    assert_eq!(pane(&view, cx), PhonePane::Left);
}

#[gpui_kit::test]
fn a_phone_on_a_channel_that_isnt_in_the_list_shows_the_list(cx: &mut TestAppContext) {
    let (view, cx, _, asked) = shell(cx, 390., Route::DirectMessages);
    asked.borrow_mut().clear();
    let gone = Route::Channel {
        community_id: "c1".into(),
        channel_id: "gone".into(),
    };
    view.update(cx, |shell, cx| shell.navigate(gone, cx));
    draw(cx);
    assert_eq!(pane(&view, cx), PhonePane::Left);
    assert!(has(cx, "channel-general"));
    assert!(!has(cx, "community-home"));
    assert!(asked.borrow().is_empty());
}

#[gpui_kit::test]
fn the_home_shows_in_the_centre_for_a_community_with_no_text_channel(cx: &mut TestAppContext) {
    for width in WIDTHS {
        let (view, cx, events, asked) = shell_on(cx, width, couch(), rooms_only());
        // Nothing to settle on: the route stays the community's, and the shell draws its home.
        assert_eq!(
            view.read_with(cx, |shell, _| shell.nav().current().clone()),
            couch()
        );
        asked.borrow_mut().clear();
        draw(cx);
        assert!(asked.borrow().is_empty(), "the owner draws no centre here");
        if width < 600. {
            // A phone shows the left pane, never this centre.
            assert_eq!(pane(&view, cx), PhonePane::Left);
            continue;
        }
        assert!(has(cx, "community-home"), "at {width}");
        assert!(has(cx, "community-home-title"), "at {width}");
        click(cx, "community-home-create");
        assert_eq!(
            count(&events, |event| matches!(
                event,
                ShellEvent::CreateChannel { community_id } if community_id == "c1"
            )),
            1,
            "at {width}"
        );
        // Members: beside the home at wide, a button below it that shows them.
        assert_eq!(
            has(cx, "community-home-members"),
            width < 1000.,
            "at {width}"
        );
        if width < 1000. {
            click(cx, "community-home-members");
            assert!(view.read_with(cx, |shell, _| shell.right_open == Some(true)));
            assert!(!has(cx, "community-home-members"), "at {width}");
        }
    }
}

#[gpui_kit::test]
fn the_home_has_the_load_faces_while_the_communities_load_or_fail(cx: &mut TestAppContext) {
    let (_, cx, _, _) = shell_on(
        cx,
        1280.,
        couch(),
        Rc::new(RoomsOnly {
            lists: Some(Load::Loading),
        }),
    );
    assert!(has(cx, "community-home-face"));
    assert!(!has(cx, "community-home-create"));
    // A channel's route too, with the channel in a loaded list: nothing of the community is
    // drawn until the communities are in, and the owner shows nothing.
    let (_, cx, _, asked) = shell_on(cx, 1280., general(), Rc::new(CommunitiesLoading));
    assert!(has(cx, "community-home-face"));
    assert!(asked.borrow().is_empty(), "{:?}", asked.borrow());
    let failed = Load::Failed(semaphore_core::model::ErrorView {
        code: "UNAVAILABLE".into(),
        message: "The server didn't answer.".into(),
        retryable: true,
        retry_after_ms: None,
    });
    let (_, cx, events, _) = shell_on(
        cx,
        1280.,
        couch(),
        Rc::new(RoomsOnly {
            lists: Some(failed),
        }),
    );
    click(cx, "community-home-load-error-action");
    assert_eq!(
        count(&events, |event| matches!(event, ShellEvent::Retry)),
        1
    );
}

// ---------------------------------------------------------------------------------------------
// The header's More

/// A press and a release at the centre of `id`, dispatched as the platform does: no frame is
/// forced between them, the app settles after each.
fn raw_click(cx: &mut VisualTestContext, id: &str) {
    let at = bounds_of(cx, id).center();
    cx.update(|window, cx| window.pointer_down(at, MouseButton::Left, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.pointer_up(at, MouseButton::Left, cx));
    cx.run_until_parked();
}

fn more_focused(view: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).more_focus.is_focused(window))
}

/// More's menu closed by Escape or by Tab gives focus back to More.
#[gpui_kit::test]
fn more_closed_by_escape_or_tab_gives_focus_back_to_more(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell(cx, 1280., general());
    for key in ["escape", "tab"] {
        cx.update(|window, cx| {
            let more = view.read(cx).more_focus.clone();
            window.focus(&more, cx);
        });
        draw(cx);
        click(cx, "header-more");
        assert!(has(cx, "header-more-menu"), "{key}: the menu is open");
        assert!(!more_focused(&view, cx), "{key}: focus is in the menu");
        cx.update(|window, cx| window.press(key, cx));
        draw(cx);
        assert!(!has(cx, "header-more-menu"), "{key} closes the menu");
        assert!(more_focused(&view, cx), "{key}: focus back on More");
    }
}

/// More's Search messages and Pinned messages: the owner mounts the panel and moves focus into
/// it as it hears the event, and focus stays there as the menu goes, with no frame forced, at
/// every width the header has More.
#[gpui_kit::test]
fn a_panel_opened_from_more_keeps_the_focus_its_owner_gave_it(cx: &mut TestAppContext) {
    for width in [900., 1280.] {
        for item in ["header-more-search", "header-more-pins"] {
            let (view, cx, _, _) = shell(cx, width, general());
            let inner: Rc<RefCell<Option<FocusHandle>>> = Rc::default();
            let mounted = inner.clone();
            let _subscription = cx.update(|window, cx| {
                window.subscribe(&view, cx, move |shell, event: &ShellEvent, window, cx| {
                    if !matches!(event, ShellEvent::OpenSearch | ShellEvent::OpenPins) {
                        return;
                    }
                    let (root, field, second) = (
                        cx.focus_handle(),
                        cx.focus_handle().tab_stop(true),
                        cx.focus_handle().tab_stop(true),
                    );
                    let panel = cx.new(|_| FocusPanel {
                        root,
                        inner: field.clone(),
                        second,
                    });
                    shell.update(cx, |shell, cx| shell.set_side_panel(Some(panel.into()), cx));
                    window.focus(&field, cx);
                    *mounted.borrow_mut() = Some(field);
                })
            });
            cx.update(|window, cx| {
                let more = view.read(cx).more_focus.clone();
                window.focus(&more, cx);
            });
            draw(cx);
            raw_click(cx, "header-more");
            assert!(has(cx, "header-more-menu"));
            raw_click(cx, item);
            let field = inner.borrow().clone().expect("the panel was mounted");
            assert!(
                cx.update(|window, _| field.is_focused(window)),
                "{item} at {width}: focus stays in the panel"
            );
            // Frames that have nothing to do with it leave it there.
            for _ in 0..4 {
                draw(cx);
            }
            assert!(
                cx.update(|window, _| field.is_focused(window)),
                "{item} at {width}: still in the panel later"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Leave community

#[gpui_kit::test]
fn leave_community_is_asked_first_and_the_owners_refusal_stays_in_the_question(
    cx: &mut TestAppContext,
) {
    let owner =
        "The owner can't leave the community. Transfer ownership first, or delete the community.";
    let (view, cx, _, _) = shell(cx, 1280., general());
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let seen = asked.clone();
    let refuse = Rc::new(std::cell::Cell::new(true));
    let refusing = refuse.clone();
    cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.leave_community = Some(Rc::new(move |community_id, _, _| {
                seen.borrow_mut().push(community_id);
                Task::ready(if refusing.get() {
                    Err(owner.to_owned())
                } else {
                    Ok(())
                })
            }));
        })
    });
    draw(cx);
    click(cx, "community-menu");
    assert!(has(cx, "community-leave"));
    click(cx, "community-leave");
    assert!(
        !has(cx, "community-menu-list"),
        "the choice closes the menu"
    );
    assert!(has(cx, "confirm-run"), "Leave asks first");
    assert!(asked.borrow().is_empty());
    let title = cx.update(|window, _| window.try_find_by_label("Leave Couch Co-op?").is_some());
    assert!(title, "the question names the community");

    click(cx, "confirm-run");
    assert_eq!(*asked.borrow(), ["c1"]);
    let refusal = cx.update(|window, _| window.try_find_by_label(owner).is_some());
    assert!(refusal, "the server's words show in the question");
    assert!(has(cx, "confirm-run"), "still open, to try again or cancel");

    refuse.set(false);
    click(cx, "confirm-run");
    assert_eq!(*asked.borrow(), ["c1", "c1"]);
    assert!(!has(cx, "confirm-run"), "done: the question closes");
}

#[gpui_kit::test]
fn the_leave_question_adds_the_call_when_in_one(cx: &mut TestAppContext) {
    let call = super::leave_description(true);
    for (source, in_call) in [
        (Rc::new(InCall) as Rc<dyn ShellSource>, true),
        (Rc::new(Couch) as Rc<dyn ShellSource>, false),
    ] {
        let (view, cx, _, _) = shell_on(cx, 1280., general(), source);
        cx.update(|_, cx| {
            view.update(cx, |shell, _| {
                shell.leave_community = Some(Rc::new(|_, _, _| Task::ready(Ok(()))));
            })
        });
        draw(cx);
        click(cx, "community-menu");
        click(cx, "community-leave");
        // The question's panel carries its description (the dialog's `aria_description`).
        let said = cx.update(|window, _| {
            window
                .elements()
                .iter()
                .any(|element| element.description() == Some(call.as_str()))
        });
        assert_eq!(said, in_call, "the call line only in a call here");
    }
    assert_eq!(super::leave_title("Couch Co-op"), "Leave Couch Co-op?");
    assert_eq!(super::leave_title("  "), "Leave this community?");
    assert_eq!(super::leave_description(false), super::LEAVE_DESCRIPTION);
    assert!(super::leave_description(true).ends_with("You'll also leave the voice call."));
}

#[gpui_kit::test]
fn the_account_menu_opens_the_shortcuts(cx: &mut TestAppContext) {
    let (_, cx, events, _) = shell(cx, 1280., general());
    click(cx, "user-card-menu");
    assert!(has(cx, "account-shortcuts"));
    click(cx, "account-shortcuts");
    assert!(!has(cx, "account-menu"), "a choice closes the menu");
    assert_eq!(
        count(&events, |event| matches!(event, ShellEvent::OpenShortcuts)),
        1
    );
}

/// [`Couch`] whose channel list the test can change: two text channels and a voice room.
struct Changing(Rc<RefCell<Vec<ChannelRow>>>);

fn changing() -> (Rc<dyn ShellSource>, Rc<RefCell<Vec<ChannelRow>>>) {
    let list = Rc::new(RefCell::new(vec![
        channel("general", ChannelKind::Text, 0),
        channel("news", ChannelKind::Text, 1),
        channel("squad", ChannelKind::Voice, 2),
    ]));
    (Rc::new(Changing(list.clone())), list)
}

impl ShellSource for Changing {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Couch.communities()
    }
    fn channels(&self, _: &str) -> Load<Vec<ChannelRow>> {
        Load::Ready(self.0.borrow().clone())
    }
    fn members(&self, community_id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(community_id)
    }
    fn rail_counts(&self) -> RailCounts {
        Couch.rail_counts()
    }
    fn voice(&self) -> VoiceView {
        VoiceView::default()
    }
}

fn community() -> Route {
    Route::Community {
        community_id: "c1".into(),
    }
}

fn open(cx: &mut VisualTestContext, view: &Entity<Shell>, route: Route) -> Route {
    cx.update(|_, cx| view.update(cx, |shell, cx| shell.navigate(route, cx)));
    cx.update(|_, cx| view.read(cx).nav().current().clone())
}

fn remembered(events: &Events) -> Vec<(String, Option<String>)> {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            ShellEvent::LastChannel {
                community_id,
                channel_id,
            } => Some((community_id.clone(), channel_id.clone())),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn a_community_opens_on_the_channel_the_owner_kept_and_says_when_it_changes(
    cx: &mut TestAppContext,
) {
    let (source, _) = changing();
    let (view, cx, events, _) = shell_on(cx, 1280., Route::Home, source);
    // What the owner kept from the last run.
    cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.last_channel.insert("c1".into(), "news".into());
        })
    });
    let at = |channel: &str| Route::Channel {
        community_id: "c1".into(),
        channel_id: channel.into(),
    };
    assert_eq!(open(cx, &view, community()), at("news"));
    assert!(remembered(&events).is_empty(), "nothing new to keep");
    // Another text channel is the new one to come back to, once.
    assert_eq!(open(cx, &view, at("general")), at("general"));
    assert_eq!(open(cx, &view, at("general")), at("general"));
    assert_eq!(remembered(&events), [("c1".into(), Some("general".into()))]);
    assert_eq!(open(cx, &view, Route::Home), Route::Home);
    assert_eq!(open(cx, &view, community()), at("general"));
    // A voice room is a call, not a place to come back to.
    open(cx, &view, at("squad"));
    assert_eq!(remembered(&events).len(), 1);
    assert_eq!(open(cx, &view, community()), at("general"));
}

#[gpui_kit::test]
fn a_kept_channel_that_is_gone_or_hidden_falls_back_to_the_first_text_channel(
    cx: &mut TestAppContext,
) {
    let (source, list) = changing();
    let (view, cx, events, _) = shell_on(cx, 1280., Route::Home, source);
    let first = Route::Channel {
        community_id: "c1".into(),
        channel_id: "general".into(),
    };
    for kept in ["deleted", "squad"] {
        cx.update(|_, cx| {
            view.update(cx, |shell, _| {
                shell.last_channel.insert("c1".into(), kept.into());
            })
        });
        assert_eq!(open(cx, &view, community()), first, "{kept}");
        open(cx, &view, Route::Home);
    }
    // One the user can no longer see leaves the list the same way.
    list.borrow_mut().retain(|channel| channel.id != "news");
    cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.last_channel.insert("c1".into(), "news".into());
        })
    });
    assert_eq!(open(cx, &view, community()), first);
    // And a channel that goes while kept is forgotten, for the owner too.
    cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.last_channel.insert("c1".into(), "general".into());
        })
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.on_core(
                &CoreEvent::ChannelRemoved {
                    community_id: "c1".into(),
                    channel_id: "general".into(),
                },
                cx,
            )
        })
    });
    assert_eq!(remembered(&events), [("c1".into(), None)]);
}

/// [`Couch`] with your own presence and status the test chooses.
struct Me {
    presence: OwnPresence,
    status: Option<&'static str>,
}

impl ShellSource for Me {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Couch.communities()
    }
    fn channels(&self, id: &str) -> Load<Vec<ChannelRow>> {
        Couch.channels(id)
    }
    fn members(&self, id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(id)
    }
    fn rail_counts(&self) -> RailCounts {
        Couch.rail_counts()
    }
    fn voice(&self) -> VoiceView {
        VoiceView::default()
    }
    fn own_presence(&self) -> OwnPresence {
        self.presence
    }
    fn own_status(&self) -> Option<String> {
        self.status.map(str::to_owned)
    }
}

#[gpui_kit::test]
fn the_account_card_shows_your_status_else_how_you_are(cx: &mut TestAppContext) {
    let (online, idle) = (
        OwnPresence {
            online: true,
            idle: false,
        },
        OwnPresence {
            online: true,
            idle: true,
        },
    );
    for (presence, status, word) in [
        (online, None, "Online"),
        (idle, None, "Idle"),
        (online, Some("back at 9"), "back at 9"),
        (idle, Some("back at 9"), "back at 9"),
        (idle, Some("   "), "Idle"),
    ] {
        let source = Rc::new(Me { presence, status });
        let (_, cx, _, _) = shell_on(cx, 1280., general(), source);
        let label = cx.update(|window, _| {
            window
                .try_find("user-card-line")
                .and_then(|found| found.label().map(str::to_owned))
        });
        assert_eq!(label.as_deref(), Some(word), "{status:?} {presence:?}");
    }
}

#[gpui_kit::test]
fn without_a_connection_the_account_card_says_offline(cx: &mut TestAppContext) {
    let source = Rc::new(Me {
        presence: OwnPresence::default(),
        status: None,
    });
    let (view, cx, _, _) = shell_on(cx, 1280., general(), source);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.on_core(
                &CoreEvent::ConnectionChanged {
                    state: ConnectionState::Offline,
                },
                cx,
            )
        })
    });
    draw(cx);
    let label = cx.update(|window, _| {
        window
            .try_find("user-card-line")
            .and_then(|found| found.label().map(str::to_owned))
    });
    assert_eq!(label.as_deref(), Some("Offline"));
}

// ---------------------------------------------------------------------------------------------
// The voice rooms' people: marks for rooms you are not in (#1120), and the watch buttons

fn voice_row() -> ChannelRow {
    ChannelRow {
        voice_users: vec![user("ana"), user("bo"), user("cy"), user("di")],
        voice_deafened: vec!["ana".into(), "cy".into()],
        voice_server_muted: vec!["bo".into(), "cy".into()],
        voice_replays: Vec::new(),
        ..channel("squad", ChannelKind::Voice, 1)
    }
}

#[test]
fn a_room_you_are_not_in_shows_deafened_and_moderator_muted_from_presence() {
    let row = voice_row();
    let marks: Vec<(String, bool, bool)> = row
        .voice_users
        .iter()
        .map(|user| {
            let person = super::frame::room_person(
                &row,
                user,
                None,
                &Default::default(),
                &Default::default(),
            );
            (person.id, person.muted, person.deafened)
        })
        .collect();
    assert_eq!(
        marks,
        [
            ("ana".into(), false, true),
            ("bo".into(), true, false),
            ("cy".into(), true, true),
            ("di".into(), false, false),
        ]
    );
    // Presence has no Live, camera or watch state: nothing to watch from there.
    let ana = super::frame::room_person(
        &row,
        &row.voice_users[0],
        None,
        &Default::default(),
        &Default::default(),
    );
    assert!(!ana.streaming && !ana.camera && !ana.watchable);
}

#[test]
fn a_room_you_are_not_in_takes_the_replay_mark_from_presence() {
    let row = ChannelRow {
        voice_replays: vec![semaphore_core::model::ReplayNotice {
            user_id: "bo".into(),
            name: "Bo".into(),
            text: "Bo's replay includes voices".into(),
        }],
        ..voice_row()
    };
    let marks: Vec<Option<String>> = row
        .voice_users
        .iter()
        .map(|user| {
            super::frame::room_person(&row, user, None, &Default::default(), &Default::default())
                .replay
        })
        .collect();
    assert_eq!(
        marks,
        [None, Some("Bo's replay includes voices".into()), None, None]
    );
}

#[test]
fn your_own_room_takes_the_replay_mark_from_the_call() {
    let row = voice_row();
    let ana = semaphore_core::model::ParticipantView {
        identity: "ana-identity".into(),
        user: user("ana"),
        replay_label: Some("Ana's replay includes voices".into()),
        ..Default::default()
    };
    let person = super::frame::room_person(
        &row,
        &row.voice_users[0],
        Some(&ana),
        &Default::default(),
        &Default::default(),
    );
    assert_eq!(
        person.replay.as_deref(),
        Some("Ana's replay includes voices")
    );
}

#[test]
fn your_own_room_takes_its_marks_from_the_call_and_offers_the_streams_of_others() {
    use crate::voice::{StreamKind, Watch};
    let row = voice_row();
    let track = || {
        Some(semaphore_core::model::VideoTrackView {
            track_sid: "TR".into(),
            width: 1,
            height: 1,
        })
    };
    let ana = semaphore_core::model::ParticipantView {
        identity: "ana-identity".into(),
        user: user("ana"),
        screen_share: track(),
        camera: track(),
        // Presence says deafened; the call says the same, and a self-mute only it knows.
        deafened: true,
        muted: true,
        ..Default::default()
    };
    let mut watched = crate::voice::WatchSet::new();
    watched.insert(Watch::new("ana-identity", StreamKind::Screen));
    let person = super::frame::room_person(
        &row,
        &row.voice_users[0],
        Some(&ana),
        &watched,
        &Default::default(),
    );
    assert!(person.streaming && person.camera && person.watchable);
    assert!(person.watching_screen && !person.watching_camera);
    assert!(person.muted && person.deafened);
    // Your own streams are on your screen already.
    let me = semaphore_core::model::ParticipantView {
        is_self: true,
        ..ana
    };
    let mine = super::frame::room_person(
        &row,
        &row.voice_users[0],
        Some(&me),
        &watched,
        &Default::default(),
    );
    assert!(mine.streaming && !mine.watchable);
}

/// [`InCall`] with Ana, sharing her screen and showing her camera, in Squad Up.
struct Streaming;

impl ShellSource for Streaming {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Couch.communities()
    }
    fn channels(&self, community_id: &str) -> Load<Vec<ChannelRow>> {
        let mut rows = Couch.channels(community_id);
        if let Load::Ready(rows) = &mut rows {
            for row in rows {
                if row.id == "squad" {
                    row.voice_users = vec![user("ana")];
                }
            }
        }
        rows
    }
    fn members(&self, community_id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(community_id)
    }
    fn rail_counts(&self) -> RailCounts {
        Couch.rail_counts()
    }
    fn voice(&self) -> VoiceView {
        let track = |sid: &str| {
            Some(semaphore_core::model::VideoTrackView {
                track_sid: sid.into(),
                width: 1,
                height: 1,
            })
        };
        VoiceView {
            participants: vec![semaphore_core::model::ParticipantView {
                identity: "ana-identity".into(),
                user: user("ana"),
                screen_share: track("TR_s"),
                camera: track("TR_c"),
                ..Default::default()
            }],
            ..call_voice()
        }
    }
    fn can_create_community(&self) -> bool {
        Couch.can_create_community()
    }
}

fn watch_events(events: &Events) -> Vec<(crate::voice::Watch, bool)> {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            ShellEvent::WatchStream { watch, on } => Some((watch.clone(), *on)),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn the_live_and_camera_buttons_of_your_room_watch_and_stop_watching(cx: &mut TestAppContext) {
    use crate::voice::{StreamKind, Watch};
    let (view, cx, events, _) = shell_on(cx, 1280., general(), Rc::new(Streaming));
    assert!(has(cx, "room-watch-screen-ana"));
    assert!(has(cx, "room-watch-camera-ana"));
    click(cx, "room-watch-screen-ana");
    click(cx, "room-watch-camera-ana");
    assert_eq!(
        watch_events(&events),
        [
            (Watch::new("ana-identity", StreamKind::Screen), true),
            (Watch::new("ana-identity", StreamKind::Camera), true),
        ]
    );
    // The row's own press still joins or opens the room, and the owner's watch list reaches the
    // buttons: now a press stops watching.
    view.update(cx, |shell, cx| {
        let mut watched = crate::voice::WatchSet::new();
        watched.insert(Watch::new("ana-identity", StreamKind::Screen));
        shell.set_watched(watched, cx);
    });
    draw(cx);
    click(cx, "room-watch-screen-ana");
    assert_eq!(
        watch_events(&events).last(),
        Some(&(Watch::new("ana-identity", StreamKind::Screen), false))
    );
    click(cx, "channel-squad");
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| matches!(event, ShellEvent::Navigated(_))),
        "the row still opens the room"
    );
}

fn right_click(cx: &mut VisualTestContext, id: &str) {
    let id = id.to_owned();
    cx.update(|window, cx| window.right_click(id, cx));
    draw(cx);
}

#[gpui_kit::test]
fn a_channel_rows_menu_marks_it_read_and_sets_its_level(cx: &mut TestAppContext) {
    let (_, cx, events, _) = shell_on(cx, 1280., general(), Rc::new(Noisy));
    right_click(cx, "channel-general");
    assert!(has(cx, "channel-menu"), "a right-click opens the menu");
    click(cx, "channel-mark-read");
    assert!(!has(cx, "channel-menu"), "the choice closes it");
    right_click(cx, "channel-general");
    click(cx, "channel-level-muted");
    let sent = events.borrow();
    assert!(sent.contains(&ShellEvent::MarkChannelRead {
        channel_id: "general".into()
    }));
    assert!(sent.contains(&ShellEvent::SetChannelLevel {
        channel_id: "general".into(),
        level: Some(NotifyLevel::Muted),
    }));
}

#[gpui_kit::test]
fn the_community_menu_marks_everything_read(cx: &mut TestAppContext) {
    let (view, cx, events, _) = shell(cx, 1280., general());
    click(cx, "community-menu");
    click(cx, "community-mark-read");
    assert_eq!(
        count(&events, |event| matches!(
            event,
            ShellEvent::MarkCommunityRead { community_id } if community_id == "c1"
        )),
        1
    );
    click(cx, "community-menu");
    click(cx, "community-notifications");
    let route = cx.update(|_, cx| view.read(cx).nav().current().clone());
    assert_eq!(
        route,
        Route::Settings {
            tab: crate::settings::SettingsTab::Notifications
        }
    );
}

#[gpui_kit::test]
fn a_muted_channel_is_dimmed_and_says_so(cx: &mut TestAppContext) {
    let (_, cx, _, _) = shell_on(cx, 1280., general(), Rc::new(Noisy));
    let label = cx.update(|window, _| {
        window
            .find("channel-random")
            .label()
            .unwrap_or_default()
            .to_owned()
    });
    assert!(label.contains("muted"), "{label}");
    assert!(!label.contains("unread"), "{label}");
}

#[gpui_kit::test]
fn dimming_reads_only_levels_already_known(cx: &mut TestAppContext) {
    let fetched = Rc::new(std::cell::Cell::new(0));
    let source = Rc::new(Quiet(fetched.clone()));
    let (_, cx, _, _) = shell_on(cx, 1280., general(), source);
    let label = cx.update(|window, _| {
        window
            .find("channel-random")
            .label()
            .unwrap_or_default()
            .to_owned()
    });
    assert!(label.contains("muted"), "{label}");
    assert_eq!(fetched.get(), 0, "no level was asked for");
}

/// [`Noisy`] whose levels are known, counting the reads that would fetch one.
struct Quiet(Rc<std::cell::Cell<u32>>);

impl ShellSource for Quiet {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Couch.communities()
    }
    fn channels(&self, community_id: &str) -> Load<Vec<ChannelRow>> {
        Noisy.channels(community_id)
    }
    fn members(&self, community_id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(community_id)
    }
    fn rail_counts(&self) -> RailCounts {
        Couch.rail_counts()
    }
    fn voice(&self) -> VoiceView {
        Couch.voice()
    }
    fn channel_notify(&self, _: &str) -> Option<ChannelNotifyLevelView> {
        self.0.set(self.0.get() + 1);
        None
    }
    fn channel_notify_known(&self, channel_id: &str) -> Option<ChannelNotifyLevelView> {
        Noisy.channel_notify(channel_id)
    }
}

/// [`Couch`] with an unread channel that is muted, and levels it can read.
struct Noisy;

impl ShellSource for Noisy {
    fn session(&self) -> SessionState {
        Couch.session()
    }
    fn communities(&self) -> Load<Vec<CommunityRow>> {
        Couch.communities()
    }
    fn channels(&self, _: &str) -> Load<Vec<ChannelRow>> {
        let mut muted = channel("random", ChannelKind::Text, 1);
        muted.unread_count = 3;
        let mut general = channel("general", ChannelKind::Text, 0);
        general.unread_count = 1;
        Load::Ready(vec![general, muted])
    }
    fn members(&self, community_id: &str) -> Load<Vec<MemberRow>> {
        Couch.members(community_id)
    }
    fn rail_counts(&self) -> RailCounts {
        Couch.rail_counts()
    }
    fn voice(&self) -> VoiceView {
        Couch.voice()
    }
    fn channel_notify(&self, channel_id: &str) -> Option<ChannelNotifyLevelView> {
        let level = (channel_id == "random").then_some(NotifyLevel::Muted);
        Some(ChannelNotifyLevelView {
            state: LoadState::Ready,
            level,
            effective: level.unwrap_or(NotifyLevel::Mentions),
        })
    }
}

#[test]
fn a_row_says_whose_mute_it_is_and_that_you_muted_them() {
    let row = voice_row();
    let for_you = std::collections::HashSet::from(["di".to_string()]);
    let marks: Vec<(String, bool, bool)> = row
        .voice_users
        .iter()
        .map(|user| {
            let person = super::frame::room_person(&row, user, None, &Default::default(), &for_you);
            (person.id, person.server_muted, person.muted_for_you)
        })
        .collect();
    assert_eq!(
        marks,
        [
            ("ana".into(), false, false),
            ("bo".into(), true, false),
            ("cy".into(), true, false),
            ("di".into(), false, true),
        ]
    );
}

/// A thread's island is `layout.threadColumn` wide; the other panels keep `layout.rightColumn`.
#[gpui_kit::test]
fn only_a_threads_island_is_the_wider_one(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell(cx, 1280., general());
    let island = |cx: &mut VisualTestContext| bounds_of(cx, "three-islands-right").size.width;
    assert_eq!(island(cx), px(264.), "the members");
    open_pins(&view, cx);
    assert_eq!(island(cx), px(264.), "pins");
    cx.update(|_, cx| {
        let thread = cx.new(|_| Pins);
        view.update(cx, |shell, cx| {
            shell.set_side_panel_over_chat(Some(thread.into()), cx)
        });
    });
    draw(cx);
    assert_eq!(island(cx), px(400.), "a thread");
    open_pins(&view, cx);
    assert_eq!(island(cx), px(264.), "pins after a thread");
}

/// The thread's island turns into the drawer below wide and back: the reply box keeps its focus,
/// its text and its selection.
#[gpui_kit::test]
fn a_thread_reply_survives_the_width_crossing_the_island(cx: &mut TestAppContext) {
    let (view, cx, _, _) = shell(cx, 1280., general());
    let field = cx.update(|window, cx| {
        let field = cx.new(|cx| TextareaState::new(window, cx));
        let thread = cx.new(|_| Reply {
            field: field.clone(),
        });
        view.update(cx, |shell, cx| {
            shell.set_side_panel_over_chat(Some(thread.into()), cx)
        });
        field
    });
    draw(cx);
    cx.update(|window, cx| field.update(cx, |field, cx| field.focus(window, cx)));
    draw(cx);
    cx.update(|window, cx| window.input("half a reply", cx));
    draw(cx);
    cx.update(|window, cx| {
        window.press("shift-left", cx);
        window.press("shift-left", cx);
    });
    draw(cx);
    for width in [1100., 900., 1280.] {
        cx.simulate_resize(size(px(width), px(800.)));
        draw(cx);
        draw(cx);
        cx.update(|window, cx| {
            let state = field.read(cx);
            assert!(
                state.focus_handle(cx).is_focused(window),
                "focus at {width}"
            );
            assert_eq!(state.value().as_ref(), "half a reply", "text at {width}");
            assert_eq!(state.selected_range(), 10..12, "selection at {width}");
        });
    }
}

struct Reply {
    field: Entity<TextareaState>,
}

impl Render for Reply {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_end()
            .child(crate::kit::Composer::new(
                "reply",
                "Reply in thread",
                self.field.clone(),
            ))
    }
}

#[gpui_kit::test]
fn the_community_menu_offers_the_entrance_sound(cx: &mut TestAppContext) {
    let (_, cx, events, _) = shell(cx, 1280., general());
    click(cx, "community-menu");
    click(cx, "community-entrance-sound");
    assert!(!has(cx, "community-menu-list"), "the menu closes");
    assert_eq!(
        count(&events, |event| matches!(
            event,
            ShellEvent::OpenEntranceSound { community_id } if community_id == "c1"
        )),
        1
    );
}

/// An instance owner looking into a community they aren't in has no entrance sound to pick.
#[gpui_kit::test]
fn the_community_menu_hides_the_entrance_sound_without_one(cx: &mut TestAppContext) {
    let (_, cx, _, _) = shell_on(cx, 1280., general(), Rc::new(AdminCouch));
    click(cx, "community-menu");
    assert!(has(cx, "community-menu-list"));
    assert!(!has(cx, "community-entrance-sound"));
}

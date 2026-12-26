//! Shell stories, on the web's own scenarios, plus a stand-in for the middle column until U9 and U10.

use super::fixtures::{Fake, Fixture, FixtureSource};
use super::*;
use crate::kit::{
    Button as KitButton, ButtonSize, Paper, Variant, WidthRange, on_core_event as subscribe,
    spacing, text,
};
use crate::stories::{Story, StoryEnv};
use semaphore_core::model::{CommunityCaps, DisplayRole};
use semaphore_core::model::{Conversation, ListOp, MessageRow};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// The fixture on screen, so `rig-shot`'s `emit` steps can change what a story reads.
pub struct ActiveFixture(pub Rc<FixtureSource>);

impl Global for ActiveFixture {}

/// A plain list of what core has sent for the conversation on screen. Not the real message list:
/// that's U9's. It proves `MessagesChanged` reaches the UI and fills the column for review.
pub struct StubConversation {
    rows: BTreeMap<Conversation, Vec<MessageRow>>,
}

struct GlobalStub(Entity<StubConversation>);

impl Global for GlobalStub {}

impl StubConversation {
    fn apply(&mut self, conversation: &Conversation, ops: &[ListOp]) {
        let rows = self.rows.entry(conversation.clone()).or_default();
        for op in ops {
            match op {
                ListOp::Reset { rows: next } => rows.clone_from(next),
                ListOp::Insert { index, rows: next } => {
                    let at = (*index as usize).min(rows.len());
                    rows.splice(at..at, next.iter().cloned());
                }
                ListOp::Remove { index, count } => {
                    let start = (*index as usize).min(rows.len());
                    let end = (start + *count as usize).min(rows.len());
                    rows.drain(start..end);
                }
                ListOp::Replace { index, rows: next } => {
                    for (offset, row) in next.iter().enumerate() {
                        if let Some(slot) = rows.get_mut(*index as usize + offset) {
                            slot.clone_from(row);
                        }
                    }
                }
            }
        }
    }
}

fn stub_rows(props: &ContentProps, _: &mut Window, cx: &mut App) -> AnyElement {
    let sem = cx.sem().clone();
    let conversation = props.route.conversation();
    let rows = conversation.as_ref().and_then(|conversation| {
        let stub = cx.try_global::<GlobalStub>()?.0.read(cx);
        stub.rows.get(conversation).cloned()
    });
    match (rows, props.channel.as_ref()) {
        (Some(rows), _) if !rows.is_empty() => div()
            .id("stub-messages")
            .size_full()
            .flex()
            .flex_col()
            .justify_end()
            .overflow_hidden()
            .p(spacing(2.))
            .children(rows.iter().rev().take(14).rev().map(|row| {
                let name = row
                    .author
                    .display_name
                    .clone()
                    .unwrap_or_else(|| row.author.username.clone());
                div()
                    .flex()
                    .gap(spacing(1.5))
                    .py(spacing(0.75))
                    .child(user_avatar(
                        &name,
                        row.author.avatar_file_id.as_deref(),
                        crate::kit::AvatarSize::Md,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text(Variant::Body2, name).font_weight(FontWeight(600.)))
                            .child(text(Variant::Body1, row.display.clone())),
                    )
            }))
            .into_any_element(),
        (_, Some(channel)) => div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_color(sem.role.text_secondary)
            .child(text(Variant::H5, format!("Welcome to #{}", channel.name)))
            .child(text(Variant::Body1, "No messages yet"))
            .into_any_element(),
        (_, None) => home_card(props, &sem).into_any_element(),
    }
}

/// `HomePage`'s empty state.
fn home_card(props: &ContentProps, sem: &crate::theme::Sem) -> impl IntoElement + use<> {
    let (primary, secondary) = (sem.role.accent, sem.role.text_secondary);
    let heading = match props.route {
        Route::DirectMessages => "Direct messages",
        _ => "Home",
    };
    div()
        .id("home")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .justify_center()
        .px(spacing(3.))
        .child(
            div()
                .w_full()
                .max_w(px(960.))
                .pt(spacing(3.))
                .flex()
                .flex_col()
                .gap(spacing(3.))
                .child(text(Variant::H5, heading).font_weight(FontWeight(700.)))
                .child(
                    Paper::new().w_full().child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(spacing(1.))
                            .px(spacing(3.))
                            .py(spacing(4.))
                            .child(Icon::new(LoungeIcon::LayoutGrid).size(32.).color(primary))
                            .child(
                                text(Variant::Body1, "You're not in any communities yet")
                                    .text_size(px(20.))
                                    .font_weight(FontWeight(600.)),
                            )
                            .child(
                                text(
                                    Variant::Body2,
                                    "Ask an admin of this server to add you to a community. You can still send direct messages in the meantime.",
                                )
                                .text_color(secondary)
                                .text_center(),
                            )
                            .child(
                                div().pt(spacing(1.5)).child(
                                    KitButton::new("home-message-someone", "Message someone")
                                        .soft()
                                        .size(ButtonSize::Lg)
                                        .start_icon(LoungeIcon::MessageSquare),
                                ),
                            ),
                    ),
                ),
        )
}

pub(crate) struct Options {
    pub scenario: &'static str,
    pub channel: Option<&'static str>,
    /// Open this community id instead of the scenario's first (one the user isn't in, say).
    pub community: Option<&'static str>,
    pub connection: ConnectionState,
    pub edit: fn(&mut Fixture),
    /// The members shown (below wide, their Sheet open).
    pub members_open: bool,
    pub messages: bool,
    /// A phone shows the centre rather than the left island.
    pub phone_content: bool,
    pub side_panel: bool,
    /// Open `/direct-messages` instead of a channel, with a stand-in route sidebar.
    pub dm_route: bool,
    /// A stand-in in the channel header's level button slot.
    pub header_accessory: bool,
    /// The channel header's More menu open.
    pub more_open: bool,
    /// W13: the update card at the foot of the left island.
    pub update: Option<AnyView>,
    /// The account menu open over your own card.
    pub account_menu: bool,
    /// The community menu open (Leave community at its end).
    pub community_menu: bool,
    /// The menu of this channel open, as after a right-click on its row.
    pub channel_menu: Option<&'static str>,
    /// The Leave community question open on the first frame; `Some(true)`: the owner, refused.
    pub leave: Option<bool>,
    /// The left island scrolled to its end (a long list under the update card).
    pub left_at_end: bool,
    /// Real views in place of the stand-ins, for the W2 stories that show them in the shell.
    pub route_sidebar: Option<RouteSidebarSlot>,
    pub accessory: Option<AnyView>,
    pub content: Option<ContentSlot>,
    pub panel: Option<AnyView>,
    /// A thread: on a phone the conversation's cover draws it instead of the shell.
    pub panel_covers_centre: bool,
    /// The route the shell shows, when it isn't the channel (or community) the scenario opens on.
    pub route: Option<Route>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scenario: "big-community",
            channel: Some("general"),
            community: None,
            connection: ConnectionState::Connected,
            edit: |_| {},
            members_open: false,
            messages: true,
            phone_content: false,
            side_panel: false,
            dm_route: false,
            header_accessory: false,
            more_open: false,
            update: None,
            account_menu: false,
            community_menu: false,
            channel_menu: None,
            leave: None,
            left_at_end: false,
            route_sidebar: None,
            accessory: None,
            content: None,
            panel: None,
            panel_covers_centre: false,
            route: None,
        }
    }
}

pub(crate) fn shell_view(
    env: &StoryEnv,
    options: Options,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let views = env.scenario(options.scenario).unwrap_or_else(|error| {
        panic!("story scenario {}: {error}", options.scenario);
    });
    let json = env.scenarios_dir.join(format!("{}.json", options.scenario));
    let mut fixture = Fixture::load(views, &json).unwrap_or_else(|error| panic!("{error}"));
    (options.edit)(&mut fixture);
    let community = options
        .community
        .map(str::to_owned)
        .unwrap_or_else(|| fixture.first_community());
    let channel_id = options.channel.and_then(|name| {
        fixture
            .channel_named(&community, name)
            .map(|channel| channel.id.clone())
    });
    let rows: BTreeMap<Conversation, Vec<MessageRow>> = if options.messages {
        fixture.views.messages.iter().cloned().collect()
    } else {
        BTreeMap::new()
    };
    let menu_channel = options.channel_menu.and_then(|name| {
        fixture
            .channel_named(&community, name)
            .map(|channel| channel.id.clone())
    });
    let source = Rc::new(FixtureSource(RefCell::new(fixture)));
    cx.set_global(ActiveFixture(source.clone()));

    let route = options.route.clone().unwrap_or_else(|| match &channel_id {
        _ if options.dm_route => Route::DirectMessages,
        Some(channel_id) => Route::Channel {
            community_id: community.clone(),
            channel_id: channel_id.clone(),
        },
        None if community.is_empty() => Route::Home,
        None => Route::Community {
            community_id: community.clone(),
        },
    });

    let stub = cx.new(|_| StubConversation { rows });
    subscribe(
        &crate::kit::story_server(),
        stub.downgrade(),
        |stub, event, _| {
            if let CoreEvent::MessagesChanged { conversation, ops } = event {
                stub.apply(conversation, ops);
            }
        },
        cx,
    );
    cx.set_global(GlobalStub(stub));

    let more_open = options.more_open;
    let account_menu = options.account_menu;
    let (community_menu, leave) = (options.community_menu, options.leave);
    let left_at_end = options.left_at_end;
    let (connection, members_open, phone_content, side_panel) = (
        options.connection,
        options.members_open,
        options.phone_content,
        options.side_panel,
    );
    let panel: Option<AnyView> = options
        .panel
        .or_else(|| side_panel.then(|| cx.new(|_| PlaceholderPanel).into()));
    let panel_covers_centre = options.panel_covers_centre;
    let accessory: Option<AnyView> = options.accessory.or_else(|| {
        options
            .header_accessory
            .then(|| cx.new(|_| PlaceholderAccessory).into())
    });
    let route_sidebar = options.route_sidebar.or_else(|| {
        options
            .dm_route
            .then(|| Rc::new(placeholder_sidebar) as RouteSidebarSlot)
    });
    let content: ContentSlot = options.content.unwrap_or_else(|| Rc::new(stub_rows));
    let update: Option<UpdateBannerSlot> = options.update.map(|banner| {
        Rc::new(move |_: &mut Window, _: &mut App| Some(banner.clone().into_any_element()))
            as UpdateBannerSlot
    });
    cx.new(|cx| {
        let mut shell = Shell::new(
            &crate::kit::story_server(),
            source,
            route,
            content,
            connection,
            window,
            cx,
        )
        .with_instance_label("moss.social");
        if let Some(slot) = route_sidebar {
            shell = shell.with_route_sidebar(slot);
        }
        if let Some(slot) = update {
            shell = shell.with_update_banner(slot);
        }
        shell.header_accessory = accessory;
        if members_open {
            shell.right_open = Some(true);
        }
        shell.phone_pane = if phone_content {
            crate::kit::PhonePane::Centre
        } else {
            crate::kit::PhonePane::Left
        };
        shell.pinned_count = 1;
        shell.more_open = more_open;
        shell.account_menu_open = account_menu;
        shell.menu_open = community_menu;
        shell.channel_menu = menu_channel.map(|channel_id| super::ChannelMenu {
            channel_id,
            position: point(px(160.), px(180.)),
        });
        // Leaving answers at once: the owner's refusal in the server's words, else done.
        shell.leave_community = Some(Rc::new(move |_, _, _| {
            Task::ready(match leave {
                Some(true) => Err(OWNER_CANT_LEAVE.to_owned()),
                _ => Ok(()),
            })
        }));
        shell.leave_story = leave;
        if left_at_end {
            shell.left_scroll.scroll_to_bottom();
        }
        shell.side_panel = panel;
        shell.side_panel_covers_centre = panel_covers_centre;
        shell
    })
    .into()
}

/// `view` with a toast showing from its first frame, as the app shows one through the queue.
fn with_toast(view: AnyView, cx: &mut App) -> AnyView {
    cx.new(|_| WithToast { view, shown: false }).into()
}

struct WithToast {
    view: AnyView,
    shown: bool,
}

impl Render for WithToast {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.shown, true) {
            let toasts = crate::kit::Toasts::for_window(window.window_handle());
            // After this frame: never show a toast while rendering.
            window.defer(cx, move |_, cx| {
                toasts.show(
                    crate::kit::ToastRequest::new("Clip saved to your library").id("story-toast"),
                    cx,
                );
            });
        }
        div().size_full().child(self.view.clone())
    }
}

/// Stands in for the pins, search or thread panel, which draw their own stories.
struct PlaceholderPanel;

impl Render for PlaceholderPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem();
        div()
            .size_full()
            .p(px(16.))
            .bg(sem.role.surface)
            .child(crate::kit::text(crate::kit::Variant::H6, "Side panel"))
    }
}

/// Stands in for the DM sidebar, which draws its own stories.
fn placeholder_sidebar(_: &RouteSidebarProps, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let sem = cx.sem();
    Some(
        div()
            .size_full()
            .p(px(16.))
            .bg(sem.role.surface)
            .child(crate::kit::text(crate::kit::Variant::H6, "Route sidebar"))
            .into_any_element(),
    )
}

/// Stands in for the channel notification level menu.
struct PlaceholderAccessory;

impl Render for PlaceholderAccessory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem();
        div()
            .px(px(8.))
            .py(px(2.))
            .rounded(px(4.))
            .border_1()
            .border_color(sem.role.accent)
            .child(crate::kit::text(crate::kit::Variant::Caption, "Level"))
    }
}

/// Mirrors `unreadCommunityScenario`: `resources` unread, and two mentions in `help-desk`.
/// Twenty more text channels in the first community: a list longer than the left island.
fn mute_channels(fixture: &mut Fixture) {
    let community = fixture.first_community();
    for name in ["announcements", "off-topic"] {
        let id = fixture
            .channel_named(&community, name)
            .map(|channel| channel.id.clone());
        fixture.muted_channels.extend(id);
    }
}

fn many_channels(fixture: &mut Fixture) {
    let community = fixture.first_community();
    let Some(template) = fixture.channel_named(&community, "events").cloned() else {
        return;
    };
    for index in 0..20 {
        let mut channel = template.clone();
        channel.id = format!("{}-more-{index}", template.id);
        channel.name = format!("more-channel-{index}");
        channel.position = 100 + index;
        fixture.views.channels.push(channel);
    }
}

/// A private channel (`resources`) with its own members, fewer than the community's.
fn private_members(fixture: &mut Fixture) {
    let community = fixture.first_community();
    let Some(channel_id) = fixture
        .channel_named(&community, "resources")
        .map(|channel| {
            channel.is_private = true;
            channel.id.clone()
        })
    else {
        return;
    };
    let mut members = fixture.members.get(&community).cloned().unwrap_or_default();
    members.truncate(2);
    if let Some(second) = members.get_mut(1) {
        second.online = false;
        second.status = None;
    }
    fixture.channel_members.insert(channel_id, members);
}

/// [`private_members`], with role colours: one viewer under a role of their own, one without.
fn private_members_coloured(fixture: &mut Fixture) {
    private_members(fixture);
    for rows in fixture.channel_members.values_mut() {
        if let Some(first) = rows.first_mut() {
            first.colour = Some("#e03131".into());
            first.display_role = Some(DisplayRole {
                id: "role-raiders".into(),
                name: "Raiders".into(),
                position: 1,
                colour: first.colour.clone(),
            });
            first.online = true;
        }
        if let Some(second) = rows.get_mut(1) {
            second.colour = Some("#1971c2".into());
            second.display_role = None;
            second.online = true;
        }
    }
}

fn mark_unread(fixture: &mut Fixture) {
    let community = fixture.first_community();
    if let Some(channel) = fixture.channel_named(&community, "resources") {
        channel.unread_count = 4;
    }
    if let Some(channel) = fixture.channel_named(&community, "help-desk") {
        channel.unread_count = 9;
        channel.mention_count = 2;
    }
}

fn long_names(fixture: &mut Fixture) {
    let community = fixture.first_community();
    let long = "A community whose name just keeps on going well past any sensible rail or header";
    if let Some(row) = fixture.views.communities.first_mut() {
        row.name = long.to_owned();
    }
    if let Some(channel) = fixture.channel_named(&community, "resources") {
        channel.name =
            "a-channel-name-that-keeps-on-going-long-past-the-right-edge-of-the-sidebar".into();
        channel.is_private = true;
        channel.unread_count = 3;
        channel.mention_count = 150;
    }
    if let Some(rows) = fixture.members.get_mut(&community) {
        for (index, row) in rows.iter_mut().enumerate() {
            if index % 3 == 1 {
                row.user.display_name =
                    Some("Somebody with a really very extremely long display name indeed".into());
                row.status =
                    Some("And a long status message that can't possibly fit in 240px".into());
            }
        }
    }
    if let Some(user) = fixture
        .views
        .channels
        .iter_mut()
        .flat_map(|channel| channel.voice_users.iter_mut())
        .next()
    {
        user.display_name =
            Some("A voice user with a name that runs on far too long to fit".into());
    }
    fixture.counts.dm_unread = 1500;
    fixture.counts.notifications_unread = 150;
}

/// W4: in the call, one person muted by a moderator and one deafened: the rows' badges.
fn connect_hangout_moderated(fixture: &mut Fixture) {
    connect_hangout(fixture);
    let voice = &mut fixture.views.voice;
    for (index, participant) in voice.participants.iter_mut().enumerate().skip(1) {
        match index {
            1 => participant.server_muted = true,
            2 => {
                participant.muted = false;
                participant.deafened = true;
            }
            _ => participant.muted = false,
        }
    }
}

/// In the call and talking, with one person talking back and one whose mic is off: the green ring
/// on the first two rows' faces only (a muted mic's speaking never shows, as on the web).
fn connect_hangout_speaking(fixture: &mut Fixture) {
    connect_hangout(fixture);
    let voice = &mut fixture.views.voice;
    voice.muted = false;
    for (index, participant) in voice.participants.iter_mut().enumerate() {
        participant.speaking = index <= 2;
        participant.muted = index == 2;
    }
}

fn connect_hangout(fixture: &mut Fixture) {
    let community = fixture.first_community();
    if let Some(id) = fixture
        .channel_named(&community, "Hangout")
        .map(|channel| channel.id.clone())
    {
        fixture.connect_voice(&id);
    }
}

/// W13: the update card in a given state, as the app hands it over.
fn update_card(status: crate::update::UpdateStatus, manual: bool, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        let mut banner = crate::update::UpdateBanner::new(cx);
        banner.set_manual(manual, cx);
        banner.set_status(Some(status), cx);
        banner
    })
    .into()
}

fn ready_appimage() -> crate::update::UpdateStatus {
    crate::update::UpdateStatus::Ready {
        version: "1.4.0".into(),
        how: crate::update::ReadyHow::Restart,
    }
}

fn ready_package() -> crate::update::UpdateStatus {
    crate::update::UpdateStatus::Ready {
        version: "1.4.0".into(),
        how: crate::update::ReadyHow::Package {
            command: Some("sudo apt install '/home/mike/.cache/semaphore/updates/semaphore-chat-native_1.4.0_amd64.deb'".into()),
        },
    }
}

/// The server's refusal when the owner leaves (`MembershipService.remove`).
const OWNER_CANT_LEAVE: &str =
    "The owner can't leave the community. Transfer ownership first, or delete the community.";

macro_rules! shell_story {
    ($name:literal, $($field:ident: $value:expr),* $(,)?) => {
        Story::new($name, |env, window, cx| {
            #[allow(clippy::needless_update)]
            let options = Options { $($field: $value,)* ..Options::default() };
            shell_view(env, options, window, cx)
        })
    };
}

pub fn stories() -> Vec<Story> {
    vec![
        Story::new("shell-connected", |env, window, cx| {
            shell_view(env, Options::default(), window, cx)
        }),
        shell_story!("shell-offline", connection: ConnectionState::Offline),
        // The account menu over your own card (the web's `AccountMenu`): places, then Sign out.
        shell_story!("shell-account-menu", account_menu: true),
        // The community menu: any member may leave, after a question naming the community.
        shell_story!("shell-community-menu", community_menu: true),
        // A channel row's right-click menu, and muted channels dimmed in the list.
        shell_story!("shell-channel-menu", channel_menu: Some("general")),
        shell_story!(
            "shell-channel-menu-muted",
            channel_menu: Some("announcements"),
            edit: mute_channels,
        ),
        shell_story!("shell-channels-muted", edit: mute_channels),
        shell_story!("shell-leave-community", leave: Some(false)),
        shell_story!(
            "shell-leave-community-in-call",
            leave: Some(false),
            edit: connect_hangout,
        ),
        shell_story!("shell-leave-community-owner-refused", leave: Some(true)),
        // W13: the update card beside the connection chip's corner; the settings row draws "up to
        // date" (there is no card for it).
        Story::new("shell-update-available", |env, window, cx| {
            shell_view(
                env,
                Options {
                    update: Some(update_card(
                        crate::update::UpdateStatus::Available {
                            version: "1.4.0".into(),
                            notes_url: Some(
                                "https://github.com/semaphore-chat/semaphore-chat/releases/tag/v1.4.0"
                                    .into(),
                            ),
                        },
                        false,
                        cx,
                    )),
                    phone_content: true,
                    ..Options::default()
                },
                window, cx
            )
        }),
        Story::new("shell-update-downloading", |env, window, cx| {
            shell_view(
                env,
                Options {
                    update: Some(update_card(
                        crate::update::UpdateStatus::Downloading {
                            received: 12_138_288,
                            total: 30_345_720,
                        },
                        false,
                        cx,
                    )),
                    ..Options::default()
                },
                window,
                cx,
            )
        }),
        Story::new("shell-update-ready-appimage", |env, window, cx| {
            shell_view(
                env,
                Options {
                    update: Some(update_card(ready_appimage(), false, cx)),
                    ..Options::default()
                },
                window,
                cx,
            )
        }),
        // The card is in the left island's flow: a long channel list scrolls above it, and its end
        // (the voice rooms) is reachable, not hidden under the card.
        Story::new("shell-update-ready-long-list", |env, window, cx| {
            shell_view(
                env,
                Options {
                    update: Some(update_card(ready_appimage(), false, cx)),
                    edit: many_channels,
                    left_at_end: true,
                    ..Options::default()
                },
                window,
                cx,
            )
        }),
        Story::new("shell-update-ready-package", |env, window, cx| {
            shell_view(
                env,
                Options {
                    update: Some(update_card(ready_package(), false, cx)),
                    ..Options::default()
                },
                window,
                cx,
            )
        }),
        Story::new(
            "shell-update-ready-package-copied-light",
            |env, window, cx| {
                crate::stories::light_theme(cx);
                let status = ready_package();
                let card = cx.new(|cx| {
                    let mut banner = crate::update::UpdateBanner::new(cx);
                    if let crate::update::UpdateStatus::Ready {
                        how:
                            crate::update::ReadyHow::Package {
                                command: Some(command),
                            },
                        ..
                    } = &status
                    {
                        banner.mark_copied(command);
                    }
                    banner.set_status(Some(status), cx);
                    banner
                });
                shell_view(
                    env,
                    Options {
                        update: Some(card.into()),
                        ..Options::default()
                    },
                    window,
                    cx,
                )
            },
        ),
        Story::new(
            "shell-update-ready-package-no-command",
            |env, window, cx| {
                let status = crate::update::UpdateStatus::Ready {
                    version: "1.4.0".into(),
                    how: crate::update::ReadyHow::Package { command: None },
                };
                shell_view(
                    env,
                    Options {
                        update: Some(update_card(status, false, cx)),
                        ..Options::default()
                    },
                    window,
                    cx,
                )
            },
        ),
        Story::new("shell-update-failed", |env, window, cx| {
            shell_view(
                env,
                Options {
                    update: Some(update_card(
                        crate::update::UpdateStatus::Failed {
                            message: "The download didn't match the release's SHA-256, so it was discarded.".into(),
                            retryable: true,
                            release_url: None,
                        },
                        false,
                        cx,
                    )),
                    ..Options::default()
                },
                window, cx
            )
        }),
        // The Windows installer copy: the installer couldn't be started, so the card links the
        // release page as well as Retry.
        Story::new("shell-update-failed-installer", |env, window, cx| {
            shell_view(
                env,
                Options {
                    update: Some(update_card(
                        crate::update::UpdateStatus::Failed {
                            message: "The installer couldn't be started (the downloaded installer no longer matches the release's SHA-256, so it was not run). Retry downloads it again, or get the update from the release page.".into(),
                            retryable: true,
                            release_url: Some("https://github.com/semaphore-chat/semaphore-chat/releases/tag/v1.4.0".into()),
                        },
                        false,
                        cx,
                    )),
                    ..Options::default()
                },
                window,
                cx,
            )
        }),
        Story::new("shell-update-available-manual", |env, window, cx| {
            shell_view(
                env,
                Options {
                    update: Some(update_card(
                        crate::update::UpdateStatus::Available {
                            version: "1.4.0".into(),
                            notes_url: Some(
                                "https://github.com/semaphore-chat/semaphore-chat/releases/tag/v1.4.0"
                                    .into(),
                            ),
                        },
                        true,
                        cx,
                    )),
                    ..Options::default()
                },
                window, cx
            )
        }),
        Story::new("shell-update-over-offline", |env, window, cx| {
            shell_view(
                env,
                Options {
                    connection: ConnectionState::Offline,
                    update: Some(update_card(ready_appimage(), false, cx)),
                    ..Options::default()
                },
                window,
                cx,
            )
        }),
        shell_story!("shell-reconnecting", connection: ConnectionState::Disconnected),
        shell_story!("shell-unread", edit: mark_unread),
        shell_story!("shell-members-open", members_open: true, phone_content: true),
        shell_story!(
            "shell-members-private",
            channel: Some("resources"),
            members_open: true,
            phone_content: true,
            edit: private_members,
        ),
        shell_story!(
            "shell-members-private-colours",
            channel: Some("resources"),
            members_open: true,
            phone_content: true,
            edit: private_members_coloured,
        ),
        shell_story!(
            "shell-members-private-failed",
            channel: Some("resources"),
            members_open: true,
            phone_content: true,
            edit: |fixture| {
                private_members(fixture);
                fixture.channel_members_state = Fake::Failed;
            },
        ),
        shell_story!("shell-channel-pane", phone_content: true),
        shell_story!("shell-side-panel", side_panel: true, phone_content: true),
        // A real thread in the side panel: the right island at wide, a drawer below.
        // B11: a toast over a screen that pins something to the centre's foot sits above it.
        Story::new("shell-toast-over-stage", |env, window, cx| {
            let stage = crate::voice::recording_stage(window, cx);
            let content: ContentSlot = Rc::new(move |_, _, _| stage.clone().into_any_element());
            let shell = shell_view(
                env,
                Options {
                    content: Some(content),
                    phone_content: true,
                    ..Options::default()
                },
                window,
                cx,
            );
            with_toast(shell, cx)
        }),
        Story::new("shell-toast-over-composer", |env, window, cx| {
            let composer = crate::composer::story_composer(window, cx);
            let content: ContentSlot = Rc::new(move |props, window, cx| {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(stub_rows(props, window, cx))
                            .child(crate::kit::ToastAnchor::new()),
                    )
                    .child(div().flex_shrink_0().child(composer.clone()))
                    .into_any_element()
            });
            let shell = shell_view(
                env,
                Options {
                    content: Some(content),
                    phone_content: true,
                    ..Options::default()
                },
                window,
                cx,
            );
            with_toast(shell, cx)
        }),
        Story::new("shell-side-panel-thread", |env, window, cx| {
            let thread = crate::thread::stories::in_shell(window, cx);
            let panel = Some(thread.clone());
            let cover = thread;
            // On a phone the thread is the conversation's cover, as the app draws it; the shell
            // adds no drawer and no channel header.
            let content: ContentSlot = Rc::new(move |props, window, cx| {
                let pane = crate::kit::ChatPane::new("story-thread-host")
                    .list(stub_rows(props, window, cx));
                if WidthRange::current(window).is_phone() {
                    pane.cover(cover.clone()).into_any_element()
                } else {
                    pane.into_any_element()
                }
            });
            shell_view(
                env,
                Options {
                    panel,
                    content: Some(content),
                    panel_covers_centre: true,
                    phone_content: true,
                    ..Options::default()
                },
                window,
                cx,
            )
        }),
        shell_story!("shell-route-sidebar", dm_route: true),
        shell_story!("shell-header-accessory", header_accessory: true, phone_content: true),
        shell_story!("shell-header-more", more_open: true, phone_content: true),
        Story::new("shell-side-panel-pins", |env, window, cx| {
            let panel = crate::panel::stories::pins_view(cx);
            let options = Options {
                panel: Some(panel),
                phone_content: true,
                ..Options::default()
            };
            shell_view(env, options, window, cx)
        }),
        Story::new("shell-side-panel-search", |env, window, cx| {
            let panel = crate::panel::stories::search_view(window, cx);
            let options = Options {
                panel: Some(panel),
                phone_content: true,
                ..Options::default()
            };
            shell_view(env, options, window, cx)
        }),
        shell_story!("shell-long-content", edit: long_names),
        shell_story!("shell-voice-connected", edit: connect_hangout),
        shell_story!("shell-voice-server-muted", edit: connect_hangout_moderated),
        shell_story!("shell-voice-speaking", edit: connect_hangout_speaking),
        // A voice channel's header: the voice icon and the name, as the web's pre-join, in both
        // the desktop header and the phone app bar.
        shell_story!("shell-voice-channel", channel: Some("Hangout")),
        shell_story!(
            "shell-voice-channel-phone",
            channel: Some("Hangout"),
            phone_content: true
        ),
        shell_story!("shell-empty-user", scenario: "empty-user", channel: None),
        shell_story!(
            "shell-empty-community",
            channel: None,
            edit: |fixture| {
                fixture.views.channels.clear();
                fixture.members.clear();
            },
        ),
        shell_story!("shell-empty-channel", messages: false),
        // W5: the sidebar's settings button (some change allowed) and the channel list's "+"
        // (`create_channel`). The scenarios' `me` is an owner, so every other story has both.
        shell_story!("shell-caps-reader", edit: |fixture| fixture.caps = Some(reader_caps())),
        shell_story!(
            "shell-caps-settings-only",
            edit: |fixture| {
                fixture.caps = Some(CommunityCaps {
                    update_community: true,
                    ..reader_caps()
                })
            },
        ),
        shell_story!(
            "shell-caps-create-channel",
            edit: |fixture| {
                fixture.caps = Some(CommunityCaps {
                    create_channel: true,
                    ..reader_caps()
                })
            },
        ),
        shell_story!(
            "shell-caps-voice-only-create",
            channel: None,
            edit: |fixture| fixture.views.channels.retain(|c| c.kind == ChannelKind::Voice),
        ),
        shell_story!(
            "shell-empty-community-reader",
            channel: None,
            edit: |fixture| {
                fixture.views.channels.clear();
                fixture.members.clear();
                fixture.caps = Some(reader_caps());
            },
        ),
        shell_story!(
            "shell-loading",
            edit: |fixture| {
                fixture.communities_state = Fake::Loading;
                fixture.members_state = Fake::Loading;
            },
        ),
        shell_story!(
            "shell-loading-channels",
            channel: None,
            edit: |fixture| {
                fixture.channels_state = Fake::Loading;
                fixture.members_state = Fake::Loading;
            },
        ),
        // B12: the community home's centre (compact and wide; a phone shows the left pane).
        shell_story!(
            "shell-community-home-not-member",
            channel: None,
            community: Some("c-not-yours"),
        ),
        shell_story!(
            "shell-community-home-channels-error",
            channel: None,
            edit: |fixture| fixture.channels_state = Fake::Failed,
        ),
        shell_story!(
            "shell-community-home-long-name",
            channel: None,
            edit: |fixture| {
                fixture.views.channels.retain(|c| c.kind == ChannelKind::Voice);
                fixture.caps = Some(reader_caps());
                if let Some(row) = fixture.views.communities.first_mut() {
                    row.name = "The Late-Night Speedrunners, Tinkerers and Occasional Bakers Society".into();
                }
            },
        ),
        shell_story!(
            "shell-community-home-members-open",
            channel: None,
            members_open: true,
            edit: |fixture| fixture.views.channels.retain(|c| c.kind == ChannelKind::Voice),
        ),
        shell_story!(
            "shell-error",
            channel: None,
            edit: |fixture| {
                fixture.communities_state = Fake::Failed;
                fixture.channels_state = Fake::Failed;
                fixture.members_state = Fake::Failed;
            },
        ),
    ]
}

/// What the default Member role holds: reading, plus `delete_invite` (which on its own doesn't open
/// the settings page), so neither the settings button nor the "+".
fn reader_caps() -> CommunityCaps {
    CommunityCaps {
        read_members: true,
        read_roles: true,
        read_alias_groups: true,
        read_sounds: true,
        delete_invite: true,
        ..CommunityCaps::default()
    }
}

//! The Lounge shell's pieces in the real template (AppFrame and ThreeIslands), on the web stories'
//! sample data (`frontend/src/stories/fixtures/loungeCommunity.ts`, `loungeCommunities.ts`) and
//! under their ids (`shell-dock--twelve` is `shell-dock-twelve` here). Each fills the window, so
//! the UI review's phone, tablet and desktop sizes show the three width ranges. The dock's All
//! button, the members button and the header's menu work.

use super::lines::{CallStatus, MemberGroups, Mic, group_summaries};
use super::{
    AllCommunitiesSheet, ChannelItem, ChannelSection, CommunityHeader, CommunityLeft,
    CommunityLeftAccess, DockCommunity, DockCurrent, DockPin, DockRest, DockStatus, Face,
    MemberSummary, MembersIsland, Retry, RoomPeople, RoomPerson, SheetCommunity, SheetGroup,
    ShellDock, UserCard, VoiceRoomCard, column, text_line,
};
use crate::kit::ServerMark;
use crate::kit::{AppFrame, Avatar, PhonePane, ThreeIslands, WidthRange, text_state};
use crate::shell::ServersView;
use crate::stories::Story;
use crate::theme::{self, DEFAULT_BASE, SemTheme, ThemeInput};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::servers::ServerId;
use semaphore_design::lounge::{self as t, SPACE_LG, SPACE_MD, SPACE_XL};
use semaphore_design::{Intensity, Mode, person_colour};
use std::collections::HashSet;

// ---------------------------------------------------------------------------------------------
// Sample data

const NAMES: [&str; 12] = [
    "Couch Co-op",
    "Trailheads",
    "Lumen Studio",
    "Friday LAN",
    "Wavelength",
    "Retro Night",
    "Pixel Pushers",
    "Book Nook",
    "Synth Garden",
    "Design Guild",
    "Night Owls",
    "Tabletop Tuesdays",
];

const LONG_NAME: &str = "The Late-Night Speedrunners, Tinkerers and Occasional Bakers Society";
const LONG_CHANNEL: &str =
    "the-extremely-long-channel-name-that-somebody-thought-was-a-good-idea-at-the-time";
const YOU: &str = "u-alexk";

#[derive(Clone)]
struct Community {
    id: String,
    name: String,
    mentions: u32,
    new_messages: bool,
    in_call: bool,
}

/// `count` communities, c-1 (Couch Co-op) on; quiet.
fn communities(count: usize) -> Vec<Community> {
    (0..count)
        .map(|index| {
            let base = NAMES[index % NAMES.len()];
            let round = index / NAMES.len();
            Community {
                id: format!("c-{}", index + 1),
                name: if round == 0 {
                    base.to_owned()
                } else {
                    format!("{base} {}", round + 1)
                },
                mentions: 0,
                new_messages: false,
                in_call: false,
            }
        })
        .collect()
}

/// The mock-ups' mix: Couch Co-op your call, Lumen Studio 2 mentions, Friday LAN new messages,
/// Wavelength both (the count wins).
fn mockup(count: usize) -> Vec<Community> {
    let mut all = communities(count);
    for (index, community) in all.iter_mut().enumerate() {
        match index {
            0 => community.in_call = true,
            2 => community.mentions = 2,
            3 => community.new_messages = true,
            4 => {
                community.mentions = 3;
                community.new_messages = true;
            }
            _ => {}
        }
    }
    all
}

fn channel(id: &str, name: &str, unread: bool, mentions: u32) -> ChannelItem {
    ChannelItem {
        id: id.into(),
        name: name.into(),
        unread,
        mentions,
        private: false,
        announcement: false,
    }
}

fn channels() -> Vec<ChannelItem> {
    vec![
        channel("ch-general", "general", false, 0),
        channel("ch-clips", "clips", true, 2),
        channel("ch-lfg", "lfg", false, 0),
        channel("ch-memes", "memes", false, 0),
    ]
}

/// Five, with a private channel and unread without a mention beside a mention.
fn five_channels() -> Vec<ChannelItem> {
    let mut all = channels()[..2].to_vec();
    all.push(ChannelItem {
        announcement: true,
        ..channel("ch-news", "news", true, 0)
    });
    all.push(channel("ch-lfg", "lfg", true, 0));
    all.push(ChannelItem {
        private: true,
        ..channel("ch-mods", "mods", true, 1)
    });
    all.push(ChannelItem {
        private: true,
        ..channel("ch-staff", "staff-room", false, 0)
    });
    all
}

fn many_channels(count: usize) -> Vec<ChannelItem> {
    (0..count)
        .map(|i| ChannelItem {
            id: format!("ch-{}", i + 1),
            name: if i == 0 {
                "general".into()
            } else {
                format!("channel-{}", i + 1)
            },
            unread: i % 7 == 3,
            mentions: if i % 23 == 5 { (i % 4) as u32 + 1 } else { 0 },
            private: i % 11 == 9,
            announcement: i == 1,
        })
        .collect()
}

fn person(id: &str, name: &str) -> RoomPerson {
    RoomPerson {
        id: id.into(),
        name: name.into(),
        ..RoomPerson::default()
    }
}

fn squad() -> Vec<RoomPerson> {
    vec![
        person("u-dropbear", "dropbear"),
        person("u-pri", "pri"),
        person(YOU, "alexk"),
    ]
}

fn twelve() -> Vec<RoomPerson> {
    let mut all = squad();
    for name in [
        "aiko",
        "gracie",
        "kwam3",
        "Samira",
        "chlo",
        "tomatillo",
        "Diego",
        "noahbody",
        "zara",
    ] {
        all.push(person(&format!("u-{}", name.to_lowercase()), name));
    }
    all
}

#[derive(Clone)]
struct Room {
    id: &'static str,
    name: String,
    people: Vec<RoomPerson>,
    here: bool,
    speaking: Vec<&'static str>,
    can_join: bool,
    people_state: RoomPeople,
}

fn room(id: &'static str, name: &str, people: Vec<RoomPerson>) -> Room {
    Room {
        id,
        name: name.into(),
        people,
        here: false,
        speaking: Vec::new(),
        can_join: true,
        people_state: RoomPeople::Known,
    }
}

fn squad_here() -> Room {
    Room {
        here: true,
        speaking: vec!["u-dropbear"],
        ..room("vc-squad", "Squad Up", squad())
    }
}

fn afk() -> Room {
    room("vc-afk", "AFK", vec![person("u-kwam3", "kwam3")])
}

#[derive(Clone)]
struct You {
    line: Option<&'static str>,
    call: Option<CallStatus>,
    /// Online but idle: the away dot and "Idle".
    idle: bool,
    /// No connection: the grey dot and "Offline".
    offline: bool,
}

fn in_call(mic: Mic, deafened: bool) -> You {
    You {
        idle: false,
        offline: false,
        line: Some("In Squad Up"),
        call: Some(CallStatus {
            mic,
            deafened,
            key_label: (mic == Mic::PushToTalk).then(|| "V".into()),
        }),
    }
}

fn member(id: &str, name: &str) -> MemberSummary {
    MemberSummary {
        id: id.into(),
        name: name.into(),
        file: None,
        role: None,
        colour: None,
        online: true,
        idle: false,
        status: None,
        in_room: None,
    }
}

fn with(
    mut member: MemberSummary,
    role: Option<&str>,
    status: Option<&str>,
    room: Option<&str>,
) -> MemberSummary {
    member.role = role.map(Into::into);
    member.status = status.map(Into::into);
    member.in_room = room.map(Into::into);
    member
}

fn away(id: &str, name: &str) -> MemberSummary {
    MemberSummary {
        online: false,
        ..member(id, name)
    }
}

/// A lower position ranks higher; a role the stories don't know sorts last.
/// An online member who is idle: the away dot, still in the Online groups.
fn idle(member: MemberSummary) -> MemberSummary {
    MemberSummary {
        idle: true,
        ..member
    }
}

fn role_position(role: &str) -> i32 {
    match role {
        "Admin" => 0,
        "Moderators" => 1,
        "Event hosts" => 2,
        _ => 9,
    }
}

/// Members as the island lists them: `group_summaries` over their roles.
fn grouped(members: Vec<MemberSummary>) -> MemberGroups {
    group_summaries(members.into_iter().map(|member| {
        let rank = member
            .role
            .as_deref()
            .map(|role| (role_position(role), role.to_owned()));
        (member, rank)
    }))
}

fn mockup_people() -> Vec<MemberSummary> {
    vec![
        with(
            member("u-samira", "Samira"),
            Some("Admin"),
            Some("keeping the server warm"),
            None,
        ),
        with(
            member("u-dropbear", "dropbear"),
            Some("Moderators"),
            Some("back at 9"),
            Some("Squad Up"),
        ),
        with(
            member("u-gracie", "gracie"),
            Some("Moderators"),
            Some("work tomorrow"),
            None,
        ),
        with(
            member("u-aiko", "aiko"),
            None,
            Some("needs her headset back"),
            None,
        ),
        with(member(YOU, "alexk"), None, None, Some("Squad Up")),
        with(
            member("u-chlo", "chlo"),
            None,
            Some("listening to lo-fi"),
            None,
        ),
        with(member("u-kwam3", "kwam3"), None, None, Some("AFK")),
        with(
            member("u-pri", "pri"),
            None,
            Some("downloading 40gb update"),
            Some("Squad Up"),
        ),
        with(
            member("u-tomatillo", "tomatillo"),
            None,
            Some("playing Deep Rock"),
            None,
        ),
        away("u-diego", "Diego"),
        away("u-noahbody", "noahbody"),
        away("u-zara", "zara"),
        // A moderator who is offline sits under Offline, role pill kept.
        MemberSummary {
            role: Some("Moderators".into()),
            ..away("u-lena", "Lena")
        },
    ]
}

/// The mock-up: Admin (1), Moderators (2), Online (6) and Offline (4, one a moderator).
fn mockup_members() -> MemberGroups {
    grouped(mockup_people())
}

/// `count` members: three roles, a third online, the rest offline (the roles' people included).
fn many_members(count: usize) -> MemberGroups {
    grouped(
        (0..count)
            .map(|i| {
                let mut one = member(&format!("u-{}", i + 1), &format!("member-{}", i + 1));
                one.online = i % 3 == 0;
                if i % 5 == 0 {
                    one.status = Some("around tonight".into());
                }
                one.role = match i {
                    0 => Some("Admin".into()),
                    1..=3 => Some("Moderators".into()),
                    4..=7 => Some("Event hosts".into()),
                    _ => None,
                };
                one
            })
            .collect(),
    )
}

/// The mock-up with role colours, some picked badly on purpose (near black, near white): Admin
/// is coloured and hoisted, "Event hosts" is hoisted only, aiko and chlo are coloured only, and
/// offline Lena keeps the dim ink.
fn coloured_people() -> Vec<MemberSummary> {
    let mut people = mockup_people();
    people.push(with(
        member("u-tess", "Tess"),
        Some("Event hosts"),
        None,
        None,
    ));
    for person in &mut people {
        person.colour = match person.id.as_str() {
            "u-samira" => Some("#e0564f"),
            "u-dropbear" | "u-gracie" => Some("#6fb1f5"),
            "u-aiko" => Some("#000080"),
            "u-chlo" => Some("#fffff0"),
            "u-pri" => Some("#c9a227"),
            "u-lena" => Some("#6fb1f5"),
            _ => None,
        }
        .map(Into::into);
    }
    people
}

/// More online than the server sends, with groups past the first hundred rows.
fn truncated_members() -> Scene {
    let mut groups = many_members(400);
    groups.count_left_out(1234);
    let mut scene = members(groups, Some(1234));
    if let Some(members) = &mut scene.members {
        members.online_truncated = true;
    }
    scene
}

// ---------------------------------------------------------------------------------------------
// The scene a story shows

#[derive(Clone)]
struct Members {
    groups: MemberGroups,
    around: Option<u32>,
    truncated: bool,
    online_truncated: bool,
    face: Face,
}

#[derive(Clone)]
struct Scene {
    /// The server, by its place in the list, whose menu is open in "All".
    server_menu: Option<usize>,
    mode: Mode,
    communities: Vec<Community>,
    current: DockCurrent,
    inbox: u32,
    dock: DockStatus,
    /// The sheet starts open.
    sheet: bool,
    sheet_face: Face,
    can_create: bool,
    filter: &'static str,
    notifications: u32,
    header: Option<String>,
    /// How several servers are drawn; none is one server.
    servers: Option<ServersView>,
    around: Option<u32>,
    can_settings: bool,
    menu: bool,
    access: CommunityLeftAccess,
    channels: Vec<ChannelItem>,
    selected: Option<&'static str>,
    channel_face: Face,
    busy: Option<&'static str>,
    rooms: Vec<Room>,
    you: Option<You>,
    members: Option<Members>,
    members_button: bool,
    right_open: Option<bool>,
    pane: PhonePane,
    /// Channels with notifications off.
    muted: &'static [&'static str],
    /// The banner picture behind the community header, as a gradient.
    banner: Option<([u8; 3], [u8; 3])>,
}

/// `count` servers over the first communities: each has the same ids. `states` in order.
fn several(count: usize, states: &[Option<&str>], long: bool) -> ServersView {
    const SERVERS: [&str; 5] = ["moss.social", "Harbor", "Attic", "Studio", "Family"];
    const LONG: &str = "The server with a name far longer than its heading can hold";
    let groups: Vec<SheetGroup> = (0..count)
        .map(|index| {
            let state = states.get(index).copied().flatten();
            let name = if long && index == 1 {
                LONG
            } else {
                SERVERS[index % SERVERS.len()]
            };
            SheetGroup {
                server: ServerId::try_from(format!("{:016x}", index + 1)).expect("an id"),
                mark: ServerMark {
                    name: name.into(),
                    index,
                },
                username: (state != Some("Signed out")).then(|| "alexk".into()),
                notifications: index != 1,
                signed_out: state == Some("Signed out"),
                state: state.map(str::to_owned),
                communities: if state == Some("Signed out") {
                    Vec::new()
                } else {
                    mockup(if count > 2 { 2 } else { 4 })
                        .into_iter()
                        .map(|community| SheetCommunity {
                            id: community.id,
                            name: community.name,
                            file: None,
                            mentions: community.mentions,
                            new_messages: community.new_messages,
                            in_your_call: community.in_call && index == 0,
                        })
                        .collect()
                },
            }
        })
        .collect();
    let pins = groups
        .iter()
        .flat_map(|group| {
            group.communities.iter().map(|community| DockPin {
                server: group.server.clone(),
                mark: group.mark.clone(),
                community: DockCommunity {
                    id: community.id.clone(),
                    name: community.name.clone(),
                    file: None,
                    mentions: community.mentions,
                    new_messages: community.new_messages,
                },
                reconnecting: group.state.as_deref() == Some("Reconnecting"),
            })
        })
        .take(6)
        .collect();
    ServersView {
        pins,
        rest: DockRest {
            mentions: 4,
            unread: 9,
        },
        inbox_count: 12,
        groups,
    }
}

fn base() -> Scene {
    Scene {
        server_menu: None,
        servers: None,
        mode: Mode::Dark,
        communities: mockup(5),
        current: DockCurrent::Community("c-1".into()),
        inbox: 9,
        dock: DockStatus::Ready,
        sheet: false,
        sheet_face: Face::Ready,
        can_create: true,
        filter: "",
        notifications: 0,
        header: Some("Couch Co-op".into()),
        around: Some(9),
        can_settings: true,
        menu: false,
        access: CommunityLeftAccess::Member,
        channels: channels(),
        selected: Some("ch-general"),
        channel_face: Face::Ready,
        busy: None,
        rooms: vec![squad_here(), afk()],
        you: Some(in_call(Mic::On, false)),
        members: None,
        members_button: false,
        right_open: None,
        pane: PhonePane::Left,
        muted: &[],
        banner: None,
    }
}

fn members_scene() -> Members {
    Members {
        groups: mockup_members(),
        around: Some(9),
        truncated: false,
        online_truncated: false,
        face: Face::Ready,
    }
}

/// The community left island's stories: the members beside it, as the web's `Left members`.
fn left() -> Scene {
    Scene {
        members: Some(members_scene()),
        members_button: true,
        ..base()
    }
}

fn sheet() -> Scene {
    Scene {
        communities: mockup(12),
        sheet: true,
        ..base()
    }
}

fn members(groups: MemberGroups, around: Option<u32>) -> Scene {
    Scene {
        rooms: Vec::new(),
        members: Some(Members {
            groups,
            around,
            truncated: false,
            online_truncated: false,
            face: Face::Ready,
        }),
        right_open: Some(true),
        pane: PhonePane::Centre,
        ..base()
    }
}

// ---------------------------------------------------------------------------------------------
// The view

struct Demo {
    scene: Scene,
    filter: Entity<InputState>,
    sheet: bool,
    menu: bool,
    right_open: Option<bool>,
    left_scroll: ScrollHandle,
    right_scroll: ScrollHandle,
}

pub(crate) fn sample_centre(cx: &App) -> Div {
    let secondary = cx.sem().role.text_secondary;
    let lines = [
        (
            "u-dropbear",
            "dropbear",
            "found the clip from last night, it is even better slowed down",
        ),
        ("u-pri", "pri", "send it over, the couch demands it"),
        (
            "u-aiko",
            "aiko",
            "lfg for tonight? we are one short for the co-op run",
        ),
    ];
    column()
        .size_full()
        .gap(px(SPACE_LG))
        .p(px(SPACE_XL))
        .child(text_line(t::TEXT_TITLE, "general"))
        .children(lines.iter().map(|(id, who, line)| {
            div()
                .flex()
                .gap(px(SPACE_MD))
                .child(
                    Avatar::new(*who)
                        .colour(person_colour(Some(id)))
                        .decorative(true),
                )
                .child(
                    column()
                        .child(text_line(t::TEXT_NAME, *who))
                        .child(text_line(t::TEXT_BODY, *line).text_color(secondary)),
                )
        }))
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.scene.clone();
        let range = WidthRange::current(window);
        let this = cx.entity().downgrade();
        let wide = range.is_wide();
        let right_shown = self.right_open.unwrap_or(wide);

        let open_all = {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |demo, cx| {
                    demo.sheet = true;
                    cx.notify();
                });
            }
        };
        let mut dock = ShellDock::new(
            s.communities
                .iter()
                .map(|community| DockCommunity {
                    id: community.id.clone(),
                    name: community.name.clone(),
                    file: None,
                    mentions: community.mentions,
                    new_messages: community.new_messages,
                })
                .collect(),
            s.current.clone(),
            s.dock,
        )
        .inbox_count(s.inbox)
        .on_all(open_all);
        if let Some(servers) = &s.servers {
            dock = dock.inbox_count(servers.inbox_count).pins(
                servers.pins.clone(),
                servers.rest,
                servers.groups[0].server.clone(),
            );
        }

        let show_members = {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |demo, cx| {
                    demo.right_open = Some(true);
                    cx.notify();
                });
            }
        };
        let toggle_menu = {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |demo, cx| {
                    demo.menu = !demo.menu;
                    cx.notify();
                });
            }
        };
        let close_menu = {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |demo, cx| {
                    demo.menu = false;
                    cx.notify();
                });
            }
        };
        let mut header = CommunityHeader::new(s.header.clone())
            .around(s.around)
            .can_settings(s.can_settings)
            .menu_open(self.menu)
            .members_shown(wide && right_shown)
            .on_menu(toggle_menu)
            .on_menu_close(close_menu.clone())
            .on_settings(close_menu.clone())
            .on_mark_read(close_menu.clone())
            .on_notifications(close_menu.clone())
            .banner_preview(
                s.banner
                    .map(|(from, to)| crate::profile::stories::picture(900, 200, from, to)),
            )
            .on_leave(close_menu);
        if s.members_button && s.members.is_some() {
            header = header.on_show_members(show_members);
        }
        let channels = ChannelSection::new(s.channels.clone(), s.channel_face.clone())
            .selected(s.selected.map(Into::into))
            .busy(s.busy.map(Into::into))
            .muted(s.muted.iter().map(|id| (*id).to_owned()).collect())
            .has_rooms(!s.rooms.is_empty())
            .scroll(&self.left_scroll);
        let rooms = s
            .rooms
            .iter()
            .map(|room| {
                VoiceRoomCard::new(room.id, room.name.clone(), room.people.clone())
                    .you(Some(YOU.into()))
                    .you_are_here(room.here)
                    .open(s.selected == Some(room.id))
                    .can_join(room.can_join)
                    .people_state(room.people_state.clone())
                    .speaking(
                        room.speaking
                            .iter()
                            .map(|id| (*id).to_owned())
                            .collect::<HashSet<_>>(),
                    )
            })
            .collect();
        let left = CommunityLeft::new(header, channels)
            .access(s.access)
            .rooms(rooms);

        let close_right = {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |demo, cx| {
                    demo.right_open = Some(false);
                    cx.notify();
                });
            }
        };
        let mut islands = ThreeIslands::new(left, "Couch Co-op", sample_centre(cx), "general")
            .dock(dock)
            .phone_pane(s.pane)
            .left_scroll(&self.left_scroll)
            .right_scroll(&self.right_scroll)
            .right_open(self.right_open)
            .on_right_close(close_right);
        if let Some(members) = &s.members {
            islands = islands
                .right(
                    MembersIsland::new(members.groups.clone(), members.face.clone())
                        .around(members.around)
                        .truncated(members.truncated)
                        .online_truncated(members.online_truncated)
                        .scroll(&self.right_scroll)
                        .on_profile(|_, _, _| {}),
                )
                .right_label("Members");
        }
        if let (Some(you), false) = (&s.you, range.is_phone()) {
            islands = islands.left_footer(
                UserCard::new(Some("alexk"))
                    .person(YOU, None)
                    .online(!you.offline)
                    .idle(you.idle)
                    .line(you.line)
                    .call(you.call.clone()),
            );
        }

        let servers = s.servers.clone();
        let sheet = self.sheet.then(|| {
            let close = move |_, _: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |demo, cx| {
                    demo.sheet = false;
                    cx.notify();
                });
            };
            let current = match &s.current {
                DockCurrent::Community(id) => Some(id.clone()),
                _ => None,
            };
            let mut sheet = AllCommunitiesSheet::new(
                "moss.social",
                s.communities
                    .iter()
                    .map(|community| SheetCommunity {
                        id: community.id.clone(),
                        name: community.name.clone(),
                        file: None,
                        mentions: community.mentions,
                        new_messages: community.new_messages,
                        in_your_call: community.in_call,
                    })
                    .collect(),
                s.sheet_face.clone(),
            )
            .username(Some("alexk"))
            .current(current)
            .can_create(s.can_create)
            .filter(&self.filter)
            .phone_foot(range.is_phone())
            .notification_count(s.notifications)
            .on_close(close);
            let id =
                |index: usize| ServerId::try_from(format!("{:016x}", index + 1)).expect("an id");
            sheet = sheet.server_menus(s.server_menu.map(id), |_, _, _| {}, |_, _, _, _| {});
            if servers.is_none() {
                sheet = sheet.sole_server(Some((id(0), true)));
            }
            if let Some(servers) = servers {
                let on_screen = servers.groups[0].server.clone();
                sheet = sheet.groups(servers.groups, on_screen);
            }
            sheet
        });
        div()
            .size_full()
            .child(AppFrame::new(islands))
            .children(sheet)
    }
}

fn demo(scene: fn() -> Scene, window: &mut Window, cx: &mut App) -> AnyView {
    let scene = scene();
    theme::apply(
        ThemeInput::new(DEFAULT_BASE, scene.mode, Intensity::Minimal),
        cx,
    );
    let filter = text_state(window, cx, false);
    if !scene.filter.is_empty() {
        let value = scene.filter;
        filter.update(cx, |state, cx| state.set_value(value, window, cx));
    }
    cx.new(|cx| {
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        Demo {
            sheet: scene.sheet,
            menu: scene.menu,
            right_open: scene.right_open,
            left_scroll: ScrollHandle::new(),
            right_scroll: ScrollHandle::new(),
            scene,
            filter,
        }
    })
    .into()
}

pub fn stories() -> Vec<Story> {
    macro_rules! story {
        ($name:literal, $scene:expr) => {
            Story::new($name, |_, window, cx| demo($scene, window, cx))
        };
    }
    vec![
        // The dock (`ShellDock.stories.tsx`).
        story!("shell-dock-mentions-and-new", base),
        story!("shell-dock-light", || Scene {
            mode: Mode::Light,
            ..base()
        }),
        story!("shell-dock-loading", || Scene {
            dock: DockStatus::Loading,
            ..base()
        }),
        story!("shell-dock-load-error", || Scene {
            dock: DockStatus::Error,
            ..base()
        }),
        story!("shell-dock-none", || Scene {
            communities: Vec::new(),
            current: DockCurrent::None,
            inbox: 0,
            ..base()
        }),
        story!("shell-dock-one", || Scene {
            communities: communities(1),
            ..base()
        }),
        story!("shell-dock-twelve", || Scene {
            communities: mockup(12),
            ..base()
        }),
        story!("shell-dock-sixty", || Scene {
            communities: mockup(60),
            current: DockCurrent::Community("c-55".into()),
            ..base()
        }),
        story!("shell-dock-home-current", || Scene {
            current: DockCurrent::Home,
            ..base()
        }),
        story!("shell-dock-home-current-light", || Scene {
            current: DockCurrent::Home,
            mode: Mode::Light,
            ..base()
        }),
        story!("shell-dock-inbox-current", || Scene {
            current: DockCurrent::Inbox,
            ..base()
        }),
        story!("shell-dock-long-names", || {
            let mut all = mockup(5);
            all[0].name = LONG_NAME.into();
            Scene {
                communities: all,
                ..base()
            }
        }),
        // Several servers (#1575): the dock's marks and "All" grouped. One server is every
        // other story here.
        story!("shell-dock-servers-two", || Scene {
            servers: Some(several(2, &[], false)),
            ..base()
        }),
        story!("shell-dock-servers-two-light", || Scene {
            servers: Some(several(2, &[], false)),
            mode: Mode::Light,
            ..base()
        }),
        story!("shell-dock-servers-five-offline", || Scene {
            servers: Some(several(5, &[None, Some("Reconnecting")], false)),
            ..base()
        }),
        story!("all-communities-sheet-servers-two", || Scene {
            servers: Some(several(2, &[], false)),
            ..sheet()
        }),
        // A heading with too little room: the name is cut and "as ..." goes.
        story!("all-communities-sheet-servers-long", || Scene {
            servers: Some(several(2, &[None, Some("Reconnecting")], true)),
            ..sheet()
        }),
        story!("all-communities-sheet-servers-offline-signed-out", || {
            Scene {
                servers: Some(several(
                    5,
                    &[None, Some("Reconnecting"), Some("Signed out")],
                    true,
                )),
                ..sheet()
            }
        }),
        story!(
            "all-communities-sheet-servers-offline-signed-out-light",
            || Scene {
                servers: Some(several(
                    5,
                    &[None, Some("Reconnecting"), Some("Signed out")],
                    true
                )),
                mode: Mode::Light,
                ..sheet()
            }
        ),
        story!("all-communities-sheet-servers-five", || Scene {
            servers: Some(several(5, &[], false)),
            ..sheet()
        }),
        story!("all-communities-sheet-server-menu", || Scene {
            servers: Some(several(2, &[], false)),
            server_menu: Some(1),
            ..sheet()
        }),
        story!("all-communities-sheet-server-menu-signed-out", || Scene {
            servers: Some(several(2, &[Some("Signed out")], false)),
            server_menu: Some(0),
            ..sheet()
        }),
        story!("all-communities-sheet-one-server-menu", || Scene {
            server_menu: Some(0),
            ..sheet()
        }),
        // The "All communities" sheet (`AllCommunitiesSheet.stories.tsx`).
        story!("all-communities-sheet-twelve", sheet),
        story!("all-communities-sheet-twelve-light", || Scene {
            mode: Mode::Light,
            ..sheet()
        }),
        story!("all-communities-sheet-few", || Scene {
            communities: mockup(5),
            ..sheet()
        }),
        story!("all-communities-sheet-sixty", || Scene {
            communities: mockup(60),
            current: DockCurrent::Community("c-55".into()),
            ..sheet()
        }),
        story!("all-communities-sheet-filtered", || Scene {
            filter: "lan",
            ..sheet()
        }),
        story!("all-communities-sheet-no-match", || Scene {
            filter: "zebra",
            ..sheet()
        }),
        story!("all-communities-sheet-empty", || Scene {
            communities: Vec::new(),
            current: DockCurrent::None,
            sheet_face: Face::Empty,
            ..sheet()
        }),
        story!("all-communities-sheet-no-create", || Scene {
            communities: mockup(5),
            can_create: false,
            ..sheet()
        }),
        story!("all-communities-sheet-loading", || Scene {
            sheet_face: Face::Loading,
            ..sheet()
        }),
        story!("all-communities-sheet-load-error", || Scene {
            sheet_face: Face::Error("The server didn't answer.".into(), Retry::new(|_, _| {})),
            ..sheet()
        }),
        story!("all-communities-sheet-long-names", || {
            let mut all = mockup(5);
            all[1].name = LONG_NAME.into();
            Scene {
                communities: all,
                ..sheet()
            }
        }),
        story!("all-communities-sheet-foot-notifications", || Scene {
            communities: mockup(3),
            notifications: 7,
            ..sheet()
        }),
        // The community left island (`CommunityLeft.stories.tsx`).
        story!("community-left-default", left),
        story!("community-left-light", || Scene {
            mode: Mode::Light,
            ..left()
        }),
        story!("community-left-not-in-call", || Scene {
            rooms: vec![room("vc-squad", "Squad Up", squad()[..2].to_vec()), afk()],
            you: Some(You {
                line: Some("keeping it chill"),
                call: None,
                idle: false,
                offline: false,
            }),
            ..left()
        }),
        story!("community-left-user-card-idle", || Scene {
            rooms: Vec::new(),
            you: Some(You {
                line: None,
                call: None,
                idle: true,
                offline: false,
            }),
            ..left()
        }),
        story!("community-left-user-card-offline", || Scene {
            rooms: Vec::new(),
            you: Some(You {
                line: None,
                call: None,
                idle: false,
                offline: true,
            }),
            ..left()
        }),
        story!("community-left-user-card-long-status", || Scene {
            rooms: Vec::new(),
            you: Some(You {
                line: Some(
                    "Out for the afternoon, back around five, ping me if the build breaks again"
                ),
                call: None,
                idle: false,
                offline: false,
            }),
            ..left()
        }),
        story!("community-left-here-with-twelve", || Scene {
            rooms: vec![
                Room {
                    people: twelve(),
                    ..squad_here()
                },
                afk()
            ],
            ..left()
        }),
        // Discord-style rows: everyone in every room, with your room's mic, ears and screen marks.
        story!("community-left-voice-people", || Scene {
            rooms: vec![
                Room {
                    people: vec![
                        RoomPerson {
                            streaming: true,
                            ..person("u-dropbear", "dropbear")
                        },
                        RoomPerson {
                            muted: true,
                            ..person("u-pri", "pri")
                        },
                        RoomPerson {
                            muted: true,
                            deafened: true,
                            ..person("u-gracie", "gracie")
                        },
                        person(YOU, "alexk"),
                    ],
                    ..squad_here()
                },
                room(
                    "vc-lfg",
                    "LFG",
                    vec![person("u-aiko", "aiko"), person("u-tomatillo", "tomatillo")]
                ),
                afk(),
                room("vc-empty", "Quiet room", Vec::new()),
            ],
            ..left()
        }),
        // The room you are in: a stream you can open is a button, pressed while you watch it.
        story!("community-left-voice-watch", || Scene {
            rooms: vec![
                Room {
                    people: vec![
                        RoomPerson {
                            streaming: true,
                            watchable: true,
                            ..person("u-dropbear", "dropbear")
                        },
                        RoomPerson {
                            streaming: true,
                            watchable: true,
                            watching_screen: true,
                            ..person("u-pri", "pri")
                        },
                        RoomPerson {
                            camera: true,
                            watchable: true,
                            ..person("u-gracie", "gracie")
                        },
                        RoomPerson {
                            camera: true,
                            streaming: true,
                            watchable: true,
                            watching_camera: true,
                            muted: true,
                            ..person("u-aiko", "aiko")
                        },
                        RoomPerson {
                            camera: true,
                            streaming: true,
                            ..person(YOU, "alexk")
                        },
                    ],
                    ..squad_here()
                },
                afk(),
            ],
            ..left()
        }),
        // Who keeps voices for a replay, beside the other marks and a long name.
        story!("community-left-voice-replay", || Scene {
            rooms: vec![
                Room {
                    people: vec![
                        RoomPerson {
                            replay: Some("dropbear's replay includes voices".into()),
                            streaming: true,
                            ..person("u-dropbear", "dropbear")
                        },
                        RoomPerson {
                            replay: Some("pri's replay includes voices".into()),
                            muted: true,
                            deafened: true,
                            muted_for_you: true,
                            ..person("u-pri", "Bartholomew Featherstonehaugh-Worthington")
                        },
                        person(YOU, "alexk"),
                    ],
                    ..squad_here()
                },
                afk(),
            ],
            ..left()
        }),
        // Rooms you are not in carry what voice presence says: headphones off, and a moderator's
        // mute. No Live and no camera mark there.
        story!("community-left-voice-other-room-marks", || Scene {
            rooms: vec![
                squad_here(),
                room(
                    "vc-lfg",
                    "LFG",
                    vec![
                        RoomPerson {
                            deafened: true,
                            ..person("u-aiko", "aiko")
                        },
                        RoomPerson {
                            muted: true,
                            ..person("u-tomatillo", "tomatillo")
                        },
                        RoomPerson {
                            muted: true,
                            server_muted: true,
                            deafened: true,
                            ..person("u-gracie", "gracie")
                        },
                        RoomPerson {
                            muted_for_you: true,
                            ..person("u-pri", "pri")
                        },
                    ]
                ),
            ],
            ..left()
        }),
        story!("community-left-cannot-join", || Scene {
            rooms: vec![
                squad_here(),
                Room {
                    can_join: false,
                    ..afk()
                }
            ],
            ..left()
        }),
        story!("community-left-no-permission", || Scene {
            can_settings: false,
            ..left()
        }),
        story!("community-left-no-around-count", || Scene {
            around: None,
            ..left()
        }),
        story!("community-left-five-channels", || Scene {
            channels: five_channels(),
            selected: Some("ch-lfg"),
            ..left()
        }),
        story!("community-left-zero-channels", || Scene {
            channels: Vec::new(),
            channel_face: Face::Empty,
            rooms: Vec::new(),
            ..left()
        }),
        story!("community-left-two-hundred-channels", || Scene {
            channels: many_channels(200),
            selected: Some("ch-3"),
            ..left()
        }),
        story!("community-left-long-names", || {
            let mut all = channels();
            all[1].name = LONG_CHANNEL.into();
            Scene {
                header: Some(LONG_NAME.into()),
                channels: all,
                rooms: vec![Room {
                    name: LONG_NAME.into(),
                    ..squad_here()
                }],
                ..left()
            }
        }),
        story!("community-left-loading", || Scene {
            header: None,
            channel_face: Face::Loading,
            rooms: Vec::new(),
            ..left()
        }),
        story!("community-left-load-error", || Scene {
            channel_face: Face::Error("The server didn't answer.".into(), Retry::new(|_, _| {})),
            rooms: Vec::new(),
            ..left()
        }),
        story!("community-left-not-member", || Scene {
            access: CommunityLeftAccess::NotMember,
            you: None,
            ..left()
        }),
        // Who is in a voice room is still loading, or could not be loaded.
        story!("community-left-voice-people-loading", || Scene {
            rooms: vec![Room {
                people_state: RoomPeople::Loading,
                ..room("vc-squad", "Squad Up", Vec::new())
            }],
            ..left()
        }),
        story!("community-left-voice-people-failed", || Scene {
            rooms: vec![
                Room {
                    people_state: RoomPeople::Failed(Retry::new(|_, _| {})),
                    ..room("vc-squad", "Squad Up", Vec::new())
                },
                afk(),
            ],
            ..left()
        }),
        story!("community-left-voice-people-failed-light", || Scene {
            mode: Mode::Light,
            rooms: vec![Room {
                people_state: RoomPeople::Failed(Retry::new(|_, _| {})),
                ..room("vc-squad", "Squad Up", Vec::new())
            }],
            ..left()
        }),
        // Muted channels are dimmed and show no unread mark.
        story!("community-left-muted-channels", || Scene {
            muted: &["ch-lfg", "ch-clips"],
            ..left()
        }),
        // A banner behind the header, the worst case for the text included (white, then black).
        story!("community-left-banner", || Scene {
            banner: Some(([230, 90, 60], [70, 40, 160])),
            ..left()
        }),
        story!("community-left-banner-light", || Scene {
            mode: Mode::Light,
            banner: Some(([230, 90, 60], [70, 40, 160])),
            ..left()
        }),
        story!("community-left-banner-white", || Scene {
            banner: Some(([255, 255, 255], [255, 255, 255])),
            ..left()
        }),
        story!("community-left-banner-black-light", || Scene {
            mode: Mode::Light,
            banner: Some(([0, 0, 0], [0, 0, 0])),
            ..left()
        }),
        story!("community-left-user-muted", || Scene {
            you: Some(in_call(Mic::Muted, false)),
            ..left()
        }),
        story!("community-left-user-deafened", || Scene {
            you: Some(in_call(Mic::Muted, true)),
            ..left()
        }),
        story!("community-left-user-server-muted", || Scene {
            you: Some(in_call(Mic::ServerMuted, false)),
            ..left()
        }),
        story!("community-left-user-push-to-talk", || Scene {
            you: Some(in_call(Mic::PushToTalk, false)),
            ..left()
        }),
        story!("community-left-members-button-island-closed", || Scene {
            right_open: Some(false),
            ..left()
        }),
        story!("community-left-busy-channel-row", || Scene {
            busy: Some("ch-lfg"),
            ..left()
        }),
        story!("community-left-menu-open", || Scene {
            menu: true,
            ..left()
        }),
        // A member without settings rights: the menu holds Leave community alone.
        story!("community-left-menu-open-member", || Scene {
            menu: true,
            can_settings: false,
            ..left()
        }),
        // The members island (`MembersIsland.stories.tsx`).
        story!("members-island-default", || members(
            mockup_members(),
            Some(9)
        )),
        story!("members-island-role-colours", || members(
            grouped(coloured_people()),
            Some(10)
        )),
        story!("members-island-role-colours-light", || Scene {
            mode: Mode::Light,
            ..members(grouped(coloured_people()), Some(10))
        }),
        story!("members-island-role-colours-long", || {
            let mut people = coloured_people();
            for person in &mut people {
                if person.id == "u-samira" {
                    person.name = LONG_NAME.into();
                    person.role = Some("Very Long Role Name For Event Organisers".into());
                }
            }
            members(grouped(people), Some(10))
        }),
        story!("members-island-online-truncated", truncated_members),
        story!("members-island-idle", || {
            // Idle people sit with the online ones: a role's group, the Online group, and with
            // a status line, a voice room or nothing under the name.
            let mut people = mockup_people();
            for person in &mut people {
                if matches!(
                    person.id.as_str(),
                    "u-samira" | "u-aiko" | "u-chlo" | "u-kwam3"
                ) {
                    person.idle = person.online;
                }
            }
            members(grouped(people), Some(9))
        }),
        story!("members-island-idle-light", || {
            let mut people = mockup_people();
            people[0] = idle(people[0].clone());
            Scene {
                mode: Mode::Light,
                ..members(grouped(people), Some(9))
            }
        }),
        story!("members-island-light", || Scene {
            mode: Mode::Light,
            ..members(mockup_members(), Some(9))
        }),
        story!("members-island-sixty", || {
            let groups = many_members(60);
            let around = groups.online();
            members(groups, Some(around))
        }),
        story!("members-island-three-hundred", || {
            let mut scene = members(many_members(300), None);
            if let Some(members) = &mut scene.members {
                members.truncated = true;
            }
            scene
        }),
        story!("members-island-several-roles", || {
            let mut people = mockup_people();
            people.push(with(
                member("u-tess", "Tess"),
                Some("Event hosts"),
                None,
                None,
            ));
            people.push(with(
                member("u-bo", "bo"),
                Some("Event hosts"),
                Some("running trivia"),
                None,
            ));
            members(grouped(people), Some(11))
        }),
        story!("members-island-no-roles", || {
            let people = mockup_people()
                .into_iter()
                .filter(|member| member.role.is_none())
                .collect();
            members(grouped(people), Some(6))
        }),
        story!("members-island-all-offline", || {
            let people = mockup_people()
                .into_iter()
                .filter(|member| !member.online)
                .collect();
            members(grouped(people), Some(0))
        }),
        story!("members-island-long-status", || {
            let mut people = mockup_people();
            people[3].status = Some(
                "back in a bit, the cat knocked the router off the shelf again and it is somehow my fault".into(),
            );
            people[0].name = LONG_NAME.into();
            members(grouped(people), Some(9))
        }),
        story!("members-island-loading", || {
            let mut scene = members(MemberGroups::default(), None);
            if let Some(members) = &mut scene.members {
                members.face = Face::Loading;
            }
            scene
        }),
        story!("members-island-empty", || {
            let mut scene = members(MemberGroups::default(), None);
            if let Some(members) = &mut scene.members {
                members.face = Face::Empty;
            }
            scene
        }),
        story!("members-island-load-error", || {
            let mut scene = members(MemberGroups::default(), None);
            if let Some(members) = &mut scene.members {
                members.face =
                    Face::Error("The server didn't answer.".into(), Retry::new(|_, _| {}));
            }
            scene
        }),
    ]
}

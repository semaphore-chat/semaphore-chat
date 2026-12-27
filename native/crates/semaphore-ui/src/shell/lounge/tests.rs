//! The Lounge pieces: their words (pure) and what each view draws and reports.

use super::all_sheet::{foot_rows, sheet_row_id};
use super::dock::dock_item_id;
use super::lines::*;
use super::*;
use crate::dms::rig::{Rig, rig};
use crate::kit::{Button, text_state};
use crate::shell::{MemberRow, OnlineCount};
use core::prelude::v1::test;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::*;
use semaphore_core::model::{
    ChannelKind, ChannelPreset, ChannelRow, CommunityRow, DisplayRole, UserView,
};
use semaphore_design::LoungeIcon;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

// ---------------------------------------------------------------------------------------------
// The words

#[test]
fn counts_are_grouped_as_english_locale_strings() {
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(999), "999");
    assert_eq!(grouped(1000), "1,000");
    assert_eq!(grouped(1234567), "1,234,567");
    assert_eq!(mention_text(1), "1 mention");
    assert_eq!(mention_text(1200), "1,200 mentions");
    assert_eq!(notification_count_text(0), None);
    assert_eq!(notification_count_text(7).as_deref(), Some("7 unread"));
}

#[test]
fn a_sheet_rows_state_line_puts_the_call_first() {
    let state = |mentions, new_messages, in_your_call| CommunityState {
        mentions,
        new_messages,
        in_your_call,
    };
    assert_eq!(state_line(&state(3, true, true)), "You're in a call here");
    assert_eq!(state_line(&state(2, true, false)), "2 mentions");
    assert_eq!(state_line(&state(0, true, false)), "New messages");
    assert_eq!(state_line(&state(0, false, false)), "Quiet");
}

#[test]
fn the_filter_matches_part_of_a_name_in_any_case() {
    assert!(matches_filter("Friday LAN", "lan"));
    assert!(matches_filter("Friday LAN", "  FRI "));
    assert!(matches_filter("Friday LAN", ""));
    assert!(matches_filter("Friday LAN", "   "));
    assert!(!matches_filter("Friday LAN", "zebra"));
    assert_eq!(
        filter_announcement(" zebra ", 0),
        "No community called “zebra”"
    );
    assert_eq!(filter_announcement("lan", 1), "1 community");
    assert_eq!(filter_announcement("a", 1500), "1,500 communities");
}

fn community_row(id: &str, mentions: u32) -> CommunityRow {
    CommunityRow {
        id: id.into(),
        name: id.into(),
        avatar_file_id: None,
        unread_count: 5,
        mention_count: mentions,
    }
}

#[test]
fn the_inbox_counts_dm_unread_and_every_communitys_mentions_once() {
    let rows = [
        community_row("a", 2),
        community_row("b", 0),
        community_row("c", 3),
    ];
    assert_eq!(inbox_count(4, &rows), 9);
    assert_eq!(inbox_count(0, &[]), 0);
    assert_eq!(inbox_count(u32::MAX, &rows), u32::MAX, "never wraps");
}

#[test]
fn online_and_the_members_button_words_say_a_number_only_when_known() {
    assert_eq!(around_line(Some(9)).as_deref(), Some("9 online"));
    assert_eq!(around_line(None), None);
    assert_eq!(
        members_button_text(Some(12)),
        ("12 online".into(), "12 online, show members".into())
    );
    assert_eq!(
        members_button_text(None),
        ("Members".into(), "Members".into())
    );
}

#[test]
fn a_channel_rows_trailing_words_name_kind_privacy_and_mentions() {
    assert_eq!(channel_trailing_label(false, false, 0), "");
    assert_eq!(
        channel_trailing_label(true, true, 2),
        "announcement channel, private, 2 mentions"
    );
    assert_eq!(channel_trailing_label(false, true, 1), "private, 1 mention");
}

fn people(names: &[(&str, &str)]) -> Vec<RoomPerson> {
    names
        .iter()
        .map(|(id, name)| RoomPerson {
            id: (*id).into(),
            name: (*name).into(),
            ..RoomPerson::default()
        })
        .collect()
}

#[test]
fn the_people_line_puts_you_first_and_counts_the_rest() {
    let squad = people(&[("d", "dropbear"), ("p", "pri"), ("me", "alexk")]);
    assert_eq!(
        people_line(&squad, Some("me"), true),
        "You, dropbear and pri"
    );
    assert_eq!(
        people_line(&squad, Some("me"), false),
        "You on another device, dropbear and pri"
    );
    assert_eq!(people_line(&squad[..1], None, true), "dropbear");
    assert_eq!(people_line(&squad[..2], None, true), "dropbear and pri");
    assert_eq!(people_line(&[], None, true), "");
    let many = people(&[
        ("a", "aiko"),
        ("b", "bo"),
        ("c", "cy"),
        ("d", "di"),
        ("e", ""),
    ]);
    assert_eq!(people_line(&many, None, true), "aiko, bo and 3 more");
    assert_eq!(people_line(&many[4..], None, true), "Unknown user");
}

#[test]
fn the_talking_line_leaves_you_out() {
    let room = people(&[
        ("d", "dropbear"),
        ("p", "pri"),
        ("me", "alexk"),
        ("k", "kwam3"),
    ]);
    let speaking = |ids: &[&str]| {
        ids.iter()
            .map(|id| (*id).to_owned())
            .collect::<HashSet<_>>()
    };
    assert_eq!(talking_line(&room, &speaking(&[]), Some("me")), None);
    assert_eq!(talking_line(&room, &speaking(&["me"]), Some("me")), None);
    assert_eq!(
        talking_line(&room, &speaking(&["d", "me"]), Some("me")).as_deref(),
        Some("dropbear is talking")
    );
    assert_eq!(
        talking_line(&room, &speaking(&["d", "p"]), Some("me")).as_deref(),
        Some("dropbear and pri are talking")
    );
    assert_eq!(
        talking_line(&room, &speaking(&["d", "p", "k"]), Some("me")).as_deref(),
        Some("dropbear, pri and 1 more are talking")
    );
}

#[test]
fn the_user_cards_call_state_says_deafened_before_the_mic() {
    let call = |mic, deafened| CallStatus {
        mic,
        deafened,
        key_label: None,
    };
    assert_eq!(
        call_state(&call(Mic::On, true)),
        (LoungeIcon::HeadphoneOff, "Deafened".into())
    );
    assert_eq!(
        call_state(&call(Mic::On, false)),
        (LoungeIcon::Mic, "Mic on".into())
    );
    assert_eq!(call_state(&call(Mic::Muted, false)).1, "Muted");
    assert_eq!(
        call_state(&call(Mic::ServerMuted, false)).1,
        "Muted by a moderator"
    );
    assert_eq!(call_state(&call(Mic::Blocked, false)).1, "Listening only");
    assert_eq!(call_state(&call(Mic::PushToTalk, false)).1, "Push to talk");
    let ptt = CallStatus {
        key_label: Some("V".into()),
        ..call(Mic::PushToTalk, false)
    };
    assert_eq!(call_state(&ptt).1, "Push to talk (V)");
}

fn user(id: &str, username: &str, display: Option<&str>) -> UserView {
    UserView {
        id: id.into(),
        username: username.into(),
        display_name: display.map(Into::into),
        avatar_file_id: None,
    }
}

fn row(id: &str, name: &str, online: bool, role: Option<(&str, i32)>) -> MemberRow {
    MemberRow {
        user: user(id, name, None),
        status: None,
        online,
        idle: false,
        display_role: role.map(|(name, position)| DisplayRole {
            id: name.into(),
            name: name.into(),
            position,
            colour: None,
        }),
        colour: None,
    }
}

fn voice(id: &str, name: &str, users: &[&str]) -> ChannelRow {
    ChannelRow {
        id: id.into(),
        community_id: "c".into(),
        name: name.into(),
        kind: ChannelKind::Voice,
        is_private: false,
        position: 0,
        unread_count: 0,
        mention_count: 0,
        voice_users: users.iter().map(|id| user(id, id, None)).collect(),
        voice_deafened: Vec::new(),
        voice_server_muted: Vec::new(),
        voice_replays: Vec::new(),
        slowmode_seconds: 0,
        voice_bitrate_kbps: None,
        permissions: None,
        preset: ChannelPreset::default(),
    }
}

/// A group's title and its members' names.
fn shape(groups: &MemberGroups) -> Vec<(String, Vec<String>)> {
    groups
        .groups
        .iter()
        .map(|group| {
            (
                group.title.clone(),
                group.members.iter().map(|m| m.name.clone()).collect(),
            )
        })
        .collect()
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn members_group_by_role_then_online_then_offline_each_by_name() {
    let rows = vec![
        row("z", "zara", false, None),
        row("g", "gracie", true, Some(("Mods", 2))),
        row("s", "Samira", true, Some(("Admins", 1))),
        row("d", "dropbear", false, Some(("Mods", 2))),
        row("k", "kwam3", true, None),
        row("a", "aiko", true, None),
        row("b", "Bo", false, None),
    ];
    let groups = group_members(&rows, &[voice("vc", "AFK", &["k"])]);
    assert_eq!(
        shape(&groups),
        [
            ("Admins".to_owned(), strings(&["Samira"])),
            ("Mods".to_owned(), strings(&["gracie"])),
            ("Online".to_owned(), strings(&["aiko", "kwam3"])),
            // dropbear is offline: Offline, role kept
            ("Offline".to_owned(), strings(&["Bo", "dropbear", "zara"])),
        ]
    );
    assert_eq!(groups.groups[2].members[1].in_room.as_deref(), Some("AFK"));
    let dropbear = &groups.groups[3].members[1];
    assert_eq!(dropbear.role.as_deref(), Some("Mods"));
    assert!(!dropbear.online);
    assert_eq!(groups.online(), 4);
    assert_eq!(around_count(&groups, false, count(None, false)), Some(4));
    assert_eq!(
        around_count(&groups, true, count(None, false)),
        None,
        "a part of the list knows no total"
    );
}

#[test]
fn role_groups_follow_the_roles_order_and_hold_online_members_only() {
    // A lower position ranks higher, as core's `DisplayRole` says.
    let rows = vec![
        row("m", "Mia", true, Some(("Mods", 20))),
        row("c", "Cy", true, Some(("Crew", 30))),
        row("a", "al", true, Some(("Admins", 10))),
        row("n", "Nell", true, Some(("Mods", 20))),
        row("x", "Xan", false, Some(("Admins", 10))),
    ];
    let groups = group_members(&rows, &[]);
    assert_eq!(
        shape(&groups),
        [
            ("Admins".to_owned(), strings(&["al"])),
            ("Mods".to_owned(), strings(&["Mia", "Nell"])),
            ("Crew".to_owned(), strings(&["Cy"])),
            ("Offline".to_owned(), strings(&["Xan"])),
        ],
        "Online is empty and hidden"
    );
}

#[test]
fn roles_that_share_a_position_stay_separate_groups_by_name() {
    let rows = vec![
        row("1", "x", true, Some(("Zebras", 3))),
        row("2", "y", true, Some(("Apes", 3))),
    ];
    let titles: Vec<_> = group_members(&rows, &[])
        .groups
        .iter()
        .map(|group| group.title.clone())
        .collect();
    assert_eq!(titles, ["Apes", "Zebras"]);
}

#[test]
fn every_group_sorts_by_name_ignoring_case_and_empty_groups_are_hidden() {
    let rows = vec![
        row("1", "bram", true, None),
        row("2", "Aiko", true, None),
        row("3", "Zed", true, None),
        row("4", "chlo", true, None),
        row("5", "yara", false, None),
        row("6", "Xavi", false, None),
        row("7", "adam", false, None),
    ];
    assert_eq!(
        shape(&group_members(&rows, &[])),
        [
            (
                "Online".to_owned(),
                strings(&["Aiko", "bram", "chlo", "Zed"])
            ),
            ("Offline".to_owned(), strings(&["adam", "Xavi", "yara"])),
        ]
    );
    assert!(group_members(&[], &[]).groups.is_empty());
    let only_offline = group_members(&[row("1", "a", false, Some(("Admins", 1)))], &[]);
    assert_eq!(
        only_offline
            .groups
            .iter()
            .map(|group| group.title.as_str())
            .collect::<Vec<_>>(),
        ["Offline"]
    );
}

#[test]
fn a_member_is_shown_by_display_name_unless_it_is_blank() {
    let mut named = row("p", "pri", true, None);
    named.user.display_name = Some("Priya".into());
    let mut blank = row("q", "quinn", true, None);
    blank.user.display_name = Some("  ".into());
    let groups = group_members(&[named, blank], &[]);
    assert_eq!(shape(&groups)[0].1, ["Priya", "quinn"]);
}

#[test]
fn a_members_line_is_their_status_then_their_room() {
    let mut member = MemberSummary {
        id: "a".into(),
        name: "aiko".into(),
        file: None,
        role: None,
        colour: None,
        online: true,
        idle: false,
        status: None,
        in_room: None,
    };
    assert_eq!(member_line(&member), None);
    member.in_room = Some("Squad Up".into());
    assert_eq!(member_line(&member).as_deref(), Some("In Squad Up"));
    member.status = Some(" ".into());
    assert_eq!(
        member_line(&member).as_deref(),
        Some("In Squad Up"),
        "a blank status is none"
    );
    member.status = Some("brb".into());
    assert_eq!(member_line(&member).as_deref(), Some("brb"));
}

#[test]
fn the_sheets_foot_has_notifications_at_every_width_and_the_account_on_a_phone() {
    assert_eq!(
        foot_rows(false, false, true),
        [FootRow::AddServer, FootRow::Notifications]
    );
    assert_eq!(
        foot_rows(true, false, true),
        [FootRow::AddServer, FootRow::Create, FootRow::Notifications]
    );
    assert_eq!(
        foot_rows(true, true, false),
        [
            FootRow::AddServer,
            FootRow::Create,
            FootRow::Notifications,
            FootRow::Settings,
            FootRow::Profile,
            FootRow::SignOut
        ]
    );
    // Admin only for someone allowed in: the phone has no account menu to hold it.
    assert_eq!(
        foot_rows(false, true, true),
        [
            FootRow::AddServer,
            FootRow::Notifications,
            FootRow::Settings,
            FootRow::Profile,
            FootRow::Admin,
            FootRow::SignOut
        ]
    );
}

// ---------------------------------------------------------------------------------------------
// The views

type Log = Rc<RefCell<Vec<String>>>;
type Body = Box<dyn Fn(&Log, &Entity<InputState>, &mut Window, &mut App) -> AnyElement>;

struct Host {
    body: Body,
    log: Log,
    filter: Entity<InputState>,
}

impl EventEmitter<()> for Host {}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child((self.body)(&self.log, &self.filter, window, cx))
    }
}

fn host(
    cx: &mut TestAppContext,
    width: f32,
    body: impl Fn(&Log, &Entity<InputState>, &mut Window, &mut App) -> AnyElement + 'static,
) -> (Rig<Host, ()>, Log) {
    let log: Log = Rc::default();
    let shared = log.clone();
    let rig = rig(cx, width, move |window, cx| {
        let filter = text_state(window, cx, false);
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        Host {
            body: Box::new(body),
            log: shared,
            filter,
        }
    });
    (rig, log)
}

fn logs(log: &Log, line: impl Into<String>) -> Act {
    let log = log.clone();
    let line = line.into();
    Rc::new(move |_, _| log.borrow_mut().push(line.clone()))
}

fn entries(log: &Log) -> Vec<String> {
    log.borrow().clone()
}

fn dock_communities(count: usize) -> Vec<DockCommunity> {
    (1..=count)
        .map(|n| DockCommunity {
            id: format!("c{n}"),
            name: format!("Community {n}"),
            file: None,
            mentions: if n == 2 { 3 } else { 0 },
            new_messages: n == 3,
        })
        .collect()
}

#[gpui_kit::test]
fn the_dock_reports_inbox_all_and_each_community_by_its_id(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let (inbox, all) = (logs(log, "inbox"), logs(log, "all"));
        let log = log.clone();
        ShellDock::new(
            dock_communities(3),
            DockCurrent::Community("c1".into()),
            DockStatus::Ready,
        )
        .inbox_count(4)
        .on_inbox(move |window, cx| inbox(window, cx))
        .on_all(move |window, cx| all(window, cx))
        .on_community(move |id, _, _| log.borrow_mut().push(id.to_owned()))
        .into_any_element()
    });
    assert_eq!(dock_item_id("c2"), "community-c2");
    rig.click(cx, "community-c2");
    rig.click(cx, "dock-inbox");
    rig.click(cx, "dock-all");
    assert_eq!(entries(&log), ["c2", "inbox", "all"]);
}

#[gpui_kit::test]
fn a_loading_or_failed_dock_keeps_inbox_and_all(cx: &mut TestAppContext) {
    for status in [DockStatus::Loading, DockStatus::Error] {
        let (rig, _) = host(cx, 1280., move |_, _, _, _| {
            ShellDock::new(dock_communities(3), DockCurrent::None, status).into_any_element()
        });
        assert!(rig.has(cx, "dock-inbox"));
        assert!(rig.has(cx, "dock-all"));
        assert!(
            !rig.has(cx, "community-c1"),
            "{status:?} shows no community"
        );
    }
}

fn sheet_communities(count: usize) -> Vec<SheetCommunity> {
    let names = ["Couch Co-op", "Friday LAN", "Lumen Studio", "Wavelength"];
    (1..=count)
        .map(|n| SheetCommunity {
            id: format!("c{n}"),
            name: format!("{} {n}", names[n % names.len()]),
            file: None,
            mentions: 0,
            new_messages: false,
            in_your_call: false,
        })
        .collect()
}

#[gpui_kit::test]
fn the_sheet_lists_communities_and_reports_rows_and_the_foot(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, filter, _, _| {
        let (on_row, on_foot) = (log.clone(), log.clone());
        AllCommunitiesSheet::new("moss.social", sheet_communities(3), Face::Ready)
            .can_create(true)
            .filter(filter)
            .on_community(move |id, _, _| on_row.borrow_mut().push(id.to_owned()))
            .on_foot(move |row, _, _| on_foot.borrow_mut().push(row.id().to_owned()))
            .into_any_element()
    });
    assert!(
        !rig.has(cx, "all-communities-filter"),
        "no filter for three"
    );
    assert!(
        !rig.has(cx, "sheet-settings"),
        "the account rows are a phone's"
    );
    rig.click(cx, &sheet_row_id("c2"));
    rig.click(cx, "sheet-create-community");
    rig.click(cx, "sheet-notifications");
    assert_eq!(entries(&log), ["c2", "create-community", "notifications"]);
}

#[gpui_kit::test]
fn the_sheet_filters_above_eight_communities(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |_, filter, _, _| {
        AllCommunitiesSheet::new("moss.social", sheet_communities(12), Face::Ready)
            .filter(filter)
            .into_any_element()
    });
    assert!(rig.has(cx, "all-communities-filter"));
    assert!(rig.has(cx, &sheet_row_id("c1")));
    rig.with(cx, |host, window, cx| {
        let filter = host.read(cx).filter.clone();
        filter.update(cx, |state, cx| state.set_value("lan", window, cx));
    });
    // "Friday LAN" is every fourth from c1: c1, c5, c9.
    assert!(rig.has(cx, &sheet_row_id("c5")));
    assert!(!rig.has(cx, &sheet_row_id("c2")));
}

#[gpui_kit::test]
fn the_phone_sheet_adds_settings_profile_and_sign_out(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 390., |log, filter, _, _| {
        let on_foot = log.clone();
        AllCommunitiesSheet::new("moss.social", sheet_communities(2), Face::Ready)
            .filter(filter)
            .phone_foot(true)
            .notification_count(3)
            .on_foot(move |row, _, _| on_foot.borrow_mut().push(row.id().to_owned()))
            .into_any_element()
    });
    rig.click(cx, "sheet-settings");
    rig.click(cx, "sheet-profile");
    rig.click(cx, "sheet-sign-out");
    assert_eq!(entries(&log), ["settings", "profile", "sign-out"]);
    assert!(
        !rig.has(cx, "sheet-create-community"),
        "create only when allowed"
    );
}

#[gpui_kit::test]
fn the_sheet_asks_to_close_with_its_reason(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, filter, _, _| {
        let closes = log.clone();
        AllCommunitiesSheet::new("moss.social", sheet_communities(2), Face::Ready)
            .filter(filter)
            .on_close(move |reason, _, _| closes.borrow_mut().push(format!("{reason:?}")))
            .into_any_element()
    });
    rig.with(cx, |_, window, _| window.activate_window());
    rig.with(cx, |_, window, cx| window.press("escape", cx));
    assert_eq!(entries(&log), ["Escape"]);
}

fn items() -> Vec<ChannelItem> {
    ["general", "clips", "lfg"]
        .iter()
        .map(|name| ChannelItem {
            id: format!("ch-{name}"),
            name: (*name).into(),
            unread: false,
            mentions: 0,
            private: false,
            announcement: false,
        })
        .collect()
}

fn left_island(log: &Log) -> CommunityLeft {
    let (on_channel, on_settings, on_menu) =
        (log.clone(), logs(log, "settings"), logs(log, "menu"));
    let header = CommunityHeader::new(Some("Couch Co-op"))
        .around(Some(9))
        .can_settings(true)
        .menu_open(true)
        .on_menu(move |window, cx| on_menu(window, cx))
        .on_settings(move |window, cx| on_settings(window, cx));
    let channels = ChannelSection::new(items(), Face::Ready)
        .selected(Some("ch-general".into()))
        .on_channel(move |id, _, _| on_channel.borrow_mut().push(id.to_owned()));
    let (join, open, open_here) = (logs(log, "join"), logs(log, "open"), logs(log, "open-here"));
    let squad = VoiceRoomCard::new(
        "vc-squad",
        "Squad Up",
        people(&[("u-pri", "pri"), ("u-kwam3", "kwam3")]),
    )
    .on_join(move |window, cx| join(window, cx))
    .on_open(move |window, cx| open(window, cx));
    // Still connecting: the row shows a spinner, and a press still opens the room.
    let here = VoiceRoomCard::new("vc-afk", "AFK", Vec::new())
        .you_are_here(true)
        .joining(true)
        .on_open(move |window, cx| open_here(window, cx));
    let (closed_join, closed_open) = (logs(log, "closed-join"), logs(log, "closed-open"));
    let closed = VoiceRoomCard::new("vc-mods", "Mods", Vec::new())
        .can_join(false)
        .on_join(move |window, cx| closed_join(window, cx))
        .on_open(move |window, cx| closed_open(window, cx));
    CommunityLeft::new(header, channels).rooms(vec![squad, here, closed])
}

#[gpui_kit::test]
fn the_left_island_reports_channels_rooms_and_the_menu(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        left_island(log).into_any_element()
    });
    rig.click(cx, "channel-ch-clips");
    // A room you aren't in: the row joins, then opens the room.
    rig.click(cx, "channel-vc-squad");
    // The room you are in (still connecting): the row only opens it.
    assert!(
        rig.has(cx, "channel-vc-afk-busy"),
        "connecting shows a spinner"
    );
    rig.click(cx, "channel-vc-afk");
    // No CONNECT: the row only opens the room, never joins.
    rig.click(cx, "channel-vc-mods");
    rig.click(cx, "community-menu");
    rig.click(cx, "community-settings");
    assert_eq!(
        entries(&log),
        [
            "ch-clips",
            "join",
            "open",
            "open-here",
            "closed-open",
            "menu",
            "settings"
        ]
    );
    assert!(rig.has(cx, "room-person-vc-squad-u-pri"));
    assert!(rig.has(cx, "room-person-vc-squad-u-kwam3"));
}

#[gpui_kit::test]
fn a_room_persons_row_reports_a_right_click_with_their_id(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let menu = log.clone();
        VoiceRoomCard::new(
            "vc-squad",
            "Squad Up",
            people(&[("u-pri", "pri"), ("u-kwam3", "kwam3")]),
        )
        .on_menu(move |id, _, _, _| menu.borrow_mut().push(format!("menu {id}")))
        .into_any_element()
    });
    rig.with(cx, |_, window, cx| {
        window.right_click("room-person-vc-squad-u-pri", cx)
    });
    assert_eq!(entries(&log), ["menu u-pri"]);
}

#[gpui_kit::test]
fn a_room_whose_people_failed_to_load_says_so_and_retries(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let retry = logs(log, "retry");
        VoiceRoomCard::new("vc-squad", "Squad Up", Vec::new())
            .people_state(RoomPeople::Failed(Retry::new(move |window, cx| {
                retry(window, cx)
            })))
            .into_any_element()
    });
    assert!(rig.has(cx, "room-vc-squad-failed"));
    rig.click(cx, "room-vc-squad-retry");
    assert_eq!(entries(&log), ["retry"]);
}

#[gpui_kit::test]
fn a_room_still_loading_its_people_does_not_look_empty(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |_, _, _, _| {
        VoiceRoomCard::new("vc-squad", "Squad Up", Vec::new())
            .people_state(RoomPeople::Loading)
            .into_any_element()
    });
    assert!(rig.has(cx, "room-vc-squad-loading"));
}

#[test]
fn a_watch_button_says_what_it_does_next() {
    use crate::voice::StreamKind;
    assert_eq!(
        watch_label("Ann", StreamKind::Screen, false),
        "Watch Ann's screen"
    );
    assert_eq!(
        watch_label("Ann", StreamKind::Screen, true),
        "Stop watching Ann's screen"
    );
    assert_eq!(
        watch_label("Ann", StreamKind::Camera, false),
        "Watch Ann's camera"
    );
}

#[gpui_kit::test]
fn a_person_in_your_room_has_buttons_to_watch_their_streams(cx: &mut TestAppContext) {
    use crate::voice::StreamKind;
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let watch = log.clone();
        let person = |id: &str, name: &str| RoomPerson {
            id: id.into(),
            name: name.into(),
            streaming: true,
            camera: true,
            ..RoomPerson::default()
        };
        VoiceRoomCard::new(
            "vc-squad",
            "Squad Up",
            vec![
                RoomPerson {
                    watchable: true,
                    ..person("u-pri", "pri")
                },
                RoomPerson {
                    watchable: true,
                    watching_screen: true,
                    ..person("u-ann", "Ann")
                },
                // Yours: a mark only, nothing to watch.
                person("u-me", "me"),
            ],
        )
        .you_are_here(true)
        .on_watch(move |id, kind, on, _, _| {
            let kind = if kind == StreamKind::Screen {
                "screen"
            } else {
                "camera"
            };
            watch.borrow_mut().push(format!("{id} {kind} {on}"));
        })
        .into_any_element()
    });
    rig.click(cx, "room-watch-screen-u-pri");
    rig.click(cx, "room-watch-camera-u-pri");
    // Watching it already: the press stops.
    rig.click(cx, "room-watch-screen-u-ann");
    assert_eq!(
        entries(&log),
        [
            "u-pri screen true",
            "u-pri camera true",
            "u-ann screen false"
        ]
    );
    assert!(!rig.has(cx, "room-watch-screen-u-me"));
    assert!(!rig.has(cx, "room-watch-camera-u-me"));
    // Each says what it does, and what it undoes once pressed.
    rig.with(cx, |_, window, _| {
        let names: Vec<String> = window
            .find_all_by_role(Role::Button)
            .iter()
            .filter_map(|node| node.label().map(str::to_owned))
            .collect();
        for name in [
            "Watch pri's screen",
            "Watch pri's camera",
            "Stop watching Ann's screen",
            "Watch Ann's camera",
        ] {
            assert!(names.iter().any(|have| have == name), "{name} in {names:?}");
        }
    });
}

#[gpui_kit::test]
fn a_header_without_settings_has_no_menu_button(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |_, _, _, _| {
        CommunityHeader::new(Some("Couch Co-op"))
            .can_settings(false)
            .into_any_element()
    });
    assert!(rig.has(cx, "community-header-name"));
    assert!(!rig.has(cx, "community-menu"));
}

#[gpui_kit::test]
fn any_member_may_leave_from_the_menu(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let leave = logs(log, "leave");
        CommunityHeader::new(Some("Couch Co-op"))
            .can_settings(false)
            .menu_open(true)
            .on_leave(move |window, cx| leave(window, cx))
            .into_any_element()
    });
    assert!(rig.has(cx, "community-menu"), "Leave alone opens a menu");
    assert!(!rig.has(cx, "community-settings"));
    rig.click(cx, "community-leave");
    assert_eq!(entries(&log), ["leave"]);
}

#[gpui_kit::test]
fn the_members_button_shows_until_the_members_are_beside_the_list(cx: &mut TestAppContext) {
    for shown in [false, true] {
        let (rig, log) = host(cx, 1280., move |log, _, _, _| {
            let show = logs(log, "show");
            CommunityHeader::new(Some("Couch Co-op"))
                .around(Some(12))
                .members_shown(shown)
                .on_show_members(move |window, cx| show(window, cx))
                .into_any_element()
        });
        assert_eq!(rig.has(cx, "community-members"), !shown);
        if !shown {
            rig.click(cx, "community-members");
            assert_eq!(entries(&log), ["show"]);
        }
    }
}

#[gpui_kit::test]
fn a_not_member_island_offers_only_the_way_out(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let leave = logs(log, "leave");
        left_island(log)
            .access(CommunityLeftAccess::NotMember)
            .on_leave(move |window, cx| leave(window, cx))
            .into_any_element()
    });
    assert!(!rig.has(cx, "channel-ch-general"));
    rig.click(cx, "community-leave");
    assert_eq!(entries(&log), ["leave"]);
}

#[gpui_kit::test]
fn the_channel_list_is_one_tab_stop_moved_with_the_arrows(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let (on_channel, before, after) = (log.clone(), logs(log, "before"), logs(log, "after"));
        div()
            .child(
                Button::new("before", "Before").on_click(move |_, window, cx| before(window, cx)),
            )
            .child(
                ChannelSection::new(items(), Face::Ready)
                    .selected(Some("ch-clips".into()))
                    .on_channel(move |id, _, _| on_channel.borrow_mut().push(id.to_owned())),
            )
            .child(Button::new("after", "After").on_click(move |_, window, cx| after(window, cx)))
            .into_any_element()
    });
    rig.click(cx, "before");
    rig.with(cx, |_, window, _| window.activate_window());
    // Tab enters on the selected row, the list's one stop; Tab again leaves the list, so no
    // other row is a stop.
    for key in [
        "tab", "enter", "down", "enter", "home", "enter", "end", "enter", "tab", "enter",
    ] {
        rig.with(cx, move |_, window, cx| window.press(key, cx));
    }
    assert_eq!(
        entries(&log),
        [
            "before",
            "ch-clips",
            "ch-lfg",
            "ch-general",
            "ch-lfg",
            "after"
        ]
    );
}

#[gpui_kit::test]
fn a_failed_channel_load_offers_try_again(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let retry = logs(log, "retry");
        ChannelSection::new(
            items(),
            Face::Error(
                "down".into(),
                Retry::new(move |window, cx| retry(window, cx)),
            ),
        )
        .into_any_element()
    });
    assert!(!rig.has(cx, "channel-ch-general"));
    rig.click(cx, "channels-load-error-action");
    assert_eq!(entries(&log), ["retry"]);
}

fn summary(id: &str, online: bool, role: Option<&str>) -> MemberSummary {
    MemberSummary {
        id: id.into(),
        name: id.into(),
        file: None,
        role: role.map(Into::into),
        colour: None,
        online,
        idle: false,
        status: None,
        in_room: None,
    }
}

#[gpui_kit::test]
fn a_member_row_opens_the_profile_and_a_right_click_the_menu(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let (profile, menu) = (log.clone(), log.clone());
        let groups = group_summaries([
            (
                summary("samira", true, Some("admin")),
                Some((1, "admin".into())),
            ),
            (summary("aiko", true, None), None),
            (summary("zara", false, None), None),
        ]);
        MembersIsland::new(groups, Face::Ready)
            .around(Some(2))
            .on_profile(move |id, _, _| profile.borrow_mut().push(format!("profile {id}")))
            .on_menu(move |id, _, _, _| menu.borrow_mut().push(format!("menu {id}")))
            .into_any_element()
    });
    rig.click(cx, "member-row-aiko");
    rig.with(cx, |_, window, cx| window.right_click("member-zara", cx));
    assert_eq!(entries(&log), ["profile aiko", "menu zara"]);
    assert!(rig.has(cx, "member-samira"));
    // Offline rows keep their accessible names, and say so.
    assert_eq!(
        label_of(&rig, cx, "member-row-zara").as_deref(),
        Some("zara, offline")
    );
    assert_eq!(
        label_of(&rig, cx, "member-row-samira").as_deref(),
        Some("samira, admin, online")
    );
}

#[test]
fn an_idle_member_gets_the_away_dot_and_stays_in_the_online_groups() {
    use super::members_island::member_presence;
    use crate::kit::Presence;
    let idle = |id: &str, online: bool, role: Option<&str>| MemberSummary {
        idle: online,
        ..summary(id, online, role)
    };
    assert_eq!(member_presence(&idle("a", true, None)), Presence::Away);
    assert_eq!(member_presence(&summary("b", true, None)), Presence::Online);
    assert_eq!(
        member_presence(&summary("c", false, None)),
        Presence::Offline
    );
    let groups = group_summaries([
        (
            idle("samira", true, Some("admin")),
            Some((1, "admin".into())),
        ),
        (idle("aiko", true, None), None),
        (summary("ben", true, None), None),
        (summary("zara", false, None), None),
    ]);
    let titles: Vec<_> = groups.groups.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, ["admin", "Online", "Offline"]);
    assert_eq!(groups.online(), 3, "idle people count as online");
}

#[test]
fn the_core_idle_flag_reaches_the_member_summary_only_when_online() {
    let mut row = row("ana", "Ana", true, None);
    row.idle = true;
    let groups = group_members(std::slice::from_ref(&row), &[]);
    assert!(groups.members().next().is_some_and(|member| member.idle));
    row.online = false;
    let groups = group_members(&[row], &[]);
    assert!(groups.members().next().is_some_and(|member| !member.idle));
}

#[gpui_kit::test]
fn an_idle_members_row_says_idle(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |_, _, _, _| {
        let groups = group_summaries([
            (
                MemberSummary {
                    idle: true,
                    ..summary("samira", true, Some("admin"))
                },
                Some((1, "admin".into())),
            ),
            (
                MemberSummary {
                    idle: true,
                    ..summary("aiko", true, None)
                },
                None,
            ),
        ]);
        MembersIsland::new(groups, Face::Ready)
            .around(Some(2))
            .into_any_element()
    });
    assert_eq!(
        label_of(&rig, cx, "member-row-samira").as_deref(),
        Some("samira, admin, idle")
    );
    assert_eq!(
        label_of(&rig, cx, "member-row-aiko").as_deref(),
        Some("aiko, idle")
    );
}

#[test]
fn the_user_card_says_idle_when_idle_and_online_otherwise() {
    use super::user_card::state_word;
    assert_eq!(state_word(true, true), "Idle");
    assert_eq!(state_word(true, false), "Online");
    assert_eq!(state_word(false, false), "Offline");
    assert_eq!(
        state_word(false, true),
        "Offline",
        "idle never outlives online"
    );
}

#[test]
fn the_account_card_says_where_you_are_then_your_status_then_how_you_are() {
    let state = |call: Option<&str>, status: Option<&str>, connected, online, idle| {
        account_state(call.map(str::to_owned), status, connected, online, idle)
    };
    let said = |line: &str| Some(line.to_owned());
    // In a call, the room beats a status.
    assert_eq!(
        state(Some("In Squad Up"), Some("back at 9"), true, true, false),
        (said("In Squad Up"), true, false)
    );
    // A status beats the word; a blank one is none.
    assert_eq!(
        state(None, Some("  back at 9 "), true, true, false),
        (said("back at 9"), true, false)
    );
    assert_eq!(
        state(None, Some("  "), true, true, false),
        (None, true, false)
    );
    // No status: the card's word (`state_word`) goes with these flags.
    assert_eq!(state(None, None, true, true, true), (None, true, true));
    assert_eq!(state(None, None, true, true, false), (None, true, false));
    // No connection: offline, never idle, but a status still shows.
    assert_eq!(state(None, None, false, true, true), (None, false, false));
    assert_eq!(
        state(None, Some("back at 9"), false, true, false),
        (said("back at 9"), false, false)
    );
}

#[gpui_kit::test]
fn the_account_card_draws_its_status_or_the_word_for_each_state(cx: &mut TestAppContext) {
    for (line, online, idle, word) in [
        (None, true, false, "Online"),
        (None, true, true, "Idle"),
        (None, false, false, "Offline"),
        (Some("back at 9"), true, true, "back at 9"),
    ] {
        let (rig, _) = host(cx, 1280., move |_, _, _, _| {
            UserCard::new(Some("alexk"))
                .online(online)
                .idle(idle)
                .line(line)
                .into_any_element()
        });
        assert!(
            label_of(&rig, cx, "user-card-line").as_deref() == Some(word),
            "{word}"
        );
    }
}

#[gpui_kit::test]
fn the_user_cards_button_opens_the_account_menu(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let account = logs(log, "account");
        UserCard::new(Some("alexk"))
            .call(Some(CallStatus {
                mic: Mic::Muted,
                deafened: false,
                key_label: None,
            }))
            .on_account(move |window, cx| account(window, cx))
            .into_any_element()
    });
    rig.click(cx, "user-card-menu");
    assert_eq!(entries(&log), ["account"]);
}

fn label_of(rig: &Rig<Host, ()>, cx: &mut TestAppContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    rig.with(cx, move |_, window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn bounds_of(rig: &Rig<Host, ()>, cx: &mut TestAppContext, id: &str) -> Bounds<Pixels> {
    let id = id.to_owned();
    rig.with(cx, move |_, window, _| window.find(id).bounds())
}

fn inside(row: Bounds<Pixels>, view: Bounds<Pixels>) -> bool {
    row.top() >= view.top() && row.bottom() <= view.bottom()
}

#[gpui_kit::test]
fn the_members_button_is_named_as_an_action(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |_, _, _, _| {
        CommunityHeader::new(Some("Couch Co-op"))
            .around(Some(12))
            .on_show_members(|_, _| {})
            .into_any_element()
    });
    assert_eq!(
        label_of(&rig, cx, "community-members").as_deref(),
        Some("12 online, show members")
    );
}

#[gpui_kit::test]
fn a_room_row_says_what_a_press_does(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |log, _, _, _| {
        left_island(log).into_any_element()
    });
    assert_eq!(
        label_of(&rig, cx, "channel-vc-squad").as_deref(),
        Some("Join Squad Up")
    );
    assert_eq!(
        label_of(&rig, cx, "channel-vc-afk").as_deref(),
        Some("AFK, open the room")
    );
    assert_eq!(
        label_of(&rig, cx, "channel-vc-mods").as_deref(),
        Some("Mods, you can't join this room")
    );
}

#[gpui_kit::test]
fn a_press_on_the_community_menu_reaches_nothing_beneath(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 390., |log, _, _, _| {
        let (show, settings) = (logs(log, "show"), logs(log, "settings"));
        CommunityHeader::new(Some("Couch Co-op"))
            .around(Some(9))
            .can_settings(true)
            .menu_open(true)
            .on_show_members(move |window, cx| show(window, cx))
            .on_settings(move |window, cx| settings(window, cx))
            .into_any_element()
    });
    // Its top edge, where it could lie over the header's members button.
    rig.with(cx, |_, window, cx| {
        window.click_at("community-settings", point(px(8.), px(1.)), cx)
    });
    assert_eq!(entries(&log), ["settings"]);
}

#[gpui_kit::test]
fn end_brings_the_last_of_many_channels_into_view(cx: &mut TestAppContext) {
    let channels: Vec<ChannelItem> = (1..=200)
        .map(|n| ChannelItem {
            id: format!("ch-{n}"),
            name: format!("channel-{n}"),
            unread: false,
            mentions: 0,
            private: false,
            announcement: false,
        })
        .collect();
    let scroll = ScrollHandle::new();
    let (rig, _) = host(cx, 1280., move |_, _, _, _| {
        div()
            .h(px(400.))
            .flex()
            .child(
                crate::kit::Island::new("test-island")
                    .scroll(true)
                    .track_scroll(&scroll)
                    .child(
                        ChannelSection::new(channels.clone(), Face::Ready)
                            .selected(Some("ch-1".into()))
                            .scroll(&scroll),
                    ),
            )
            .into_any_element()
    });
    let island = bounds_of(&rig, cx, "test-island");
    assert!(
        !inside(bounds_of(&rig, cx, "channel-ch-200"), island),
        "off screen at first"
    );
    rig.click(cx, "channel-ch-1");
    rig.with(cx, |_, window, _| window.activate_window());
    rig.with(cx, |_, window, cx| window.press("end", cx));
    rig.with(cx, |_, _, _| {});
    assert!(inside(bounds_of(&rig, cx, "channel-ch-200"), island));
    rig.with(cx, |_, window, cx| window.press("home", cx));
    rig.with(cx, |_, _, _| {});
    assert!(inside(bounds_of(&rig, cx, "channel-ch-1"), island));
}

#[gpui_kit::test]
fn the_sheet_opens_with_the_current_community_in_view(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |_, filter, _, _| {
        AllCommunitiesSheet::new("moss.social", sheet_communities(60), Face::Ready)
            .current(Some("c55".into()))
            .filter(filter)
            .into_any_element()
    });
    rig.with(cx, |_, _, _| {});
    let body = bounds_of(&rig, cx, "sheet-body");
    assert!(inside(bounds_of(&rig, cx, &sheet_row_id("c55")), body));
    assert!(!inside(bounds_of(&rig, cx, &sheet_row_id("c1")), body));
}

#[gpui_kit::test]
fn a_sheet_row_says_its_mentions_once(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |_, filter, _, _| {
        let mut communities = sheet_communities(3);
        communities[1].mentions = 2;
        communities[2].mentions = 3;
        communities[2].in_your_call = true;
        AllCommunitiesSheet::new("moss.social", communities, Face::Ready)
            .filter(filter)
            .into_any_element()
    });
    let quiet = label_of(&rig, cx, &sheet_row_id("c2")).unwrap_or_default();
    assert_eq!(quiet.matches("2 mentions").count(), 1, "{quiet}");
    let in_call = label_of(&rig, cx, &sheet_row_id("c3")).unwrap_or_default();
    assert!(in_call.contains("You're in a call here"), "{in_call}");
    assert_eq!(in_call.matches("3 mentions").count(), 1, "{in_call}");
}

#[gpui_kit::test]
fn the_inbox_on_its_route_is_current_and_says_so(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |_, _, _, _| {
        ShellDock::new(dock_communities(2), DockCurrent::Inbox, DockStatus::Ready)
            .inbox_count(9)
            .into_any_element()
    });
    assert_eq!(
        label_of(&rig, cx, "dock-inbox").as_deref(),
        Some("Inbox, current, 9 unread")
    );
}

#[gpui_kit::test]
fn typing_in_the_dock_jumps_to_a_community_by_name(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let on_community = log.clone();
        let communities = ["Couch Co-op", "Friday LAN", "Lumen Studio"]
            .iter()
            .enumerate()
            .map(|(n, name)| DockCommunity {
                id: format!("c{}", n + 1),
                name: (*name).into(),
                file: None,
                mentions: 0,
                new_messages: false,
            })
            .collect();
        ShellDock::new(communities, DockCurrent::None, DockStatus::Ready)
            .on_community(move |id, _, _| on_community.borrow_mut().push(id.to_owned()))
            .into_any_element()
    });
    rig.click(cx, "community-c1");
    rig.with(cx, |_, window, _| window.activate_window());
    for key in ["l", "enter"] {
        rig.with(cx, move |_, window, cx| window.press(key, cx));
    }
    assert_eq!(entries(&log), ["c1", "c3"]);
}

// ---------------------------------------------------------------------------------------------
// The community home (B12)

#[test]
fn the_homes_line_says_what_will_show_and_the_first_step() {
    let ready = |text_channels, rooms| HomeState::Ready {
        text_channels,
        rooms,
    };
    assert_eq!(
        home_line(&ready(true, true), false),
        Some("Pick a channel or a room on the left.")
    );
    assert_eq!(
        home_line(&ready(true, false), true),
        Some("Pick a channel on the left.")
    );
    assert_eq!(
        home_line(&ready(false, true), true),
        Some("No text channels yet. Pick a room on the left, or create a channel.")
    );
    assert_eq!(
        home_line(&ready(false, true), false),
        Some("No text channels yet. Pick a room on the left to talk.")
    );
    assert_eq!(
        home_line(&ready(false, false), true),
        Some("No channels yet. Create the first one to get everyone talking.")
    );
    assert_eq!(
        home_line(&ready(false, false), false),
        Some("No channels yet. They show here once someone creates one.")
    );
    assert!(home_line(&HomeState::NotMember, true).is_some());
    assert_eq!(home_line(&HomeState::Loading, true), None);
}

fn home(log: &Log, state: HomeState, can_create: bool, members_shown: bool) -> AnyElement {
    let (show, create) = (logs(log, "members"), logs(log, "create"));
    CommunityHome::new(Some("Couch Co-op"), state)
        .can_create_channel(can_create)
        .members_shown(members_shown)
        .on_show_members(move |window, cx| show(window, cx))
        .on_create_channel(move |window, cx| create(window, cx))
        .into_any_element()
}

#[gpui_kit::test]
fn the_home_offers_create_channel_only_when_allowed_and_there_is_no_text_channel(
    cx: &mut TestAppContext,
) {
    let cases = [
        (false, true, true),
        (false, false, false),
        (true, true, false),
    ];
    for (text_channels, can_create, offered) in cases {
        let (rig, log) = host(cx, 1280., move |log, _, _, _| {
            home(
                log,
                HomeState::Ready {
                    text_channels,
                    rooms: true,
                },
                can_create,
                true,
            )
        });
        assert!(rig.has(cx, "community-home-title"));
        assert_eq!(rig.has(cx, "community-home-create"), offered);
        if offered {
            rig.click(cx, "community-home-create");
            assert_eq!(entries(&log), ["create"]);
        }
    }
}

#[gpui_kit::test]
fn the_homes_members_button_shows_while_they_are_not_on_screen(cx: &mut TestAppContext) {
    for shown in [false, true] {
        let (rig, log) = host(cx, 900., move |log, _, _, _| {
            home(
                log,
                HomeState::Ready {
                    text_channels: false,
                    rooms: true,
                },
                false,
                shown,
            )
        });
        assert_eq!(rig.has(cx, "community-home-members"), !shown);
        if !shown {
            rig.click(cx, "community-home-members");
            assert_eq!(entries(&log), ["members"]);
        }
    }
}

#[gpui_kit::test]
fn a_not_member_or_failed_home_has_no_actions_and_a_failed_one_tries_again(
    cx: &mut TestAppContext,
) {
    let (rig, _) = host(cx, 900., |log, _, _, _| {
        home(log, HomeState::NotMember, true, false)
    });
    assert!(rig.has(cx, "community-home-line"));
    assert!(!rig.has(cx, "community-home-members"));
    assert!(!rig.has(cx, "community-home-create"));
    for community in [true, false] {
        let (rig, log) = host(cx, 900., move |log, _, _, _| {
            let retry = logs(log, "retry");
            let retry = Retry::new(move |window, cx| retry(window, cx));
            let state = if community {
                HomeState::CommunityError("down".into(), retry)
            } else {
                HomeState::ChannelsError("down".into(), retry)
            };
            home(log, state, true, false)
        });
        assert!(!rig.has(cx, "community-home-create"));
        // Only a member's home offers the members.
        assert_eq!(rig.has(cx, "community-home-members"), !community);
        rig.click(cx, "community-home-load-error-action");
        assert_eq!(entries(&log), ["retry"]);
    }
}

#[gpui_kit::test]
fn a_loading_home_shows_the_skeleton(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |log, _, _, _| {
        home(log, HomeState::Loading, true, true)
    });
    assert!(rig.has(cx, "community-home-face"));
    assert!(!rig.has(cx, "community-home-line"));
}

#[gpui_kit::test]
fn a_channel_row_asks_for_its_menu_from_the_keyboard(cx: &mut TestAppContext) {
    let (rig, log) = host(cx, 1280., |log, _, _, _| {
        let menu = log.clone();
        ChannelSection::new(items(), Face::Ready)
            .on_menu(move |id, _, _, _| menu.borrow_mut().push(format!("menu {id}")))
            .into_any_element()
    });
    rig.with(cx, |_, window, _| window.activate_window());
    rig.click(cx, "channel-ch-clips");
    rig.with(cx, |_, window, cx| window.press("shift-f10", cx));
    assert_eq!(entries(&log), ["menu ch-clips"]);
}

#[gpui_kit::test]
fn a_cards_backdrop_asks_the_app_for_the_banner(cx: &mut TestAppContext) {
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let log = asked.clone();
    let cache = cx.update(|cx| {
        let cache = crate::messages::LruImageCache::new(1 << 20, cx);
        cx.set_global(crate::kit::AvatarImages {
            server: crate::kit::story_server(),
            resolve: Rc::new(move |_, file_id| {
                log.borrow_mut().push(file_id.to_owned());
                Some(gpui_kit::Resource::Embedded(file_id.to_owned().into()))
            }),
            cache: cache.clone(),
        });
        cache
    });
    let (rig, _) = host(cx, 320., |_, _, _, _| {
        CommunityHeader::new(Some("Couch Co-op"))
            .banner(Some("banner-file".into()))
            .into_any_element()
    });
    rig.with(cx, |_, _, _| {});
    assert!(asked.borrow().iter().any(|id| id == "banner-file"));
    // Decoded at the card's size, not a profile page's: one stays cached for every community.
    let keys = rig.with(cx, |_, _, cx| cache.read(cx).keys());
    let scaled = |key: &gpui_kit::Resource| matches!(key, gpui_kit::Resource::Embedded(path) if path.starts_with("banner-file#288x72c3@"));
    assert!(keys.len() == 1 && keys.iter().all(scaled), "{keys:?}");
}

#[gpui_kit::test]
fn a_persons_marks_have_names(cx: &mut TestAppContext) {
    let (rig, _) = host(cx, 1280., |_, _, _, _| {
        let person = |id: &str| RoomPerson {
            id: id.into(),
            name: id.into(),
            ..RoomPerson::default()
        };
        VoiceRoomCard::new(
            "vc-squad",
            "Squad Up",
            vec![
                RoomPerson {
                    muted: true,
                    server_muted: true,
                    ..person("u-mod")
                },
                RoomPerson {
                    muted: true,
                    deafened: true,
                    ..person("u-self")
                },
                RoomPerson {
                    muted_for_you: true,
                    ..person("u-you")
                },
            ],
        )
        .into_any_element()
    });
    assert_eq!(
        label_of(&rig, cx, "room-muted-u-mod").as_deref(),
        Some("Muted by a moderator")
    );
    assert_eq!(
        label_of(&rig, cx, "room-muted-u-self").as_deref(),
        Some("Muted")
    );
    assert_eq!(
        label_of(&rig, cx, "room-deafened-u-self").as_deref(),
        Some("Deafened")
    );
    assert_eq!(
        label_of(&rig, cx, "room-muted-for-you-u-you").as_deref(),
        Some("Muted for you")
    );
}

#[test]
fn roles_that_share_a_name_and_position_stay_two_groups_by_id() {
    let mut rows = vec![
        row("a", "amy", true, Some(("Crew", 5))),
        row("b", "ben", true, Some(("Crew", 5))),
    ];
    for (row, id) in rows.iter_mut().zip(["r-2", "r-1"]) {
        if let Some(role) = row.display_role.as_mut() {
            role.id = id.into();
        }
    }
    let groups = group_members(&rows, &[]);
    assert_eq!(
        shape(&groups),
        [
            ("Crew".to_owned(), strings(&["ben"])),
            ("Crew".to_owned(), strings(&["amy"])),
        ]
    );
}

#[test]
fn a_truncated_list_heads_online_with_everyone_without_a_role_group() {
    let mut groups = group_summaries([
        (
            summary("samira", true, Some("admin")),
            Some((1, "r".into())),
        ),
        (summary("aiko", true, None), None),
        (summary("zara", false, None), None),
    ]);
    groups.count_left_out(1234);
    let totals: Vec<_> = groups.groups.iter().map(|g| g.total).collect();
    assert_eq!(totals, [None, Some(1233), None]);
    assert_eq!(
        around_count(&groups, true, count(Some(1234), true)),
        Some(1234)
    );
}

fn count(total: Option<u32>, truncated: bool) -> OnlineCount {
    OnlineCount { total, truncated }
}

#[test]
fn a_list_that_is_not_the_whole_says_so_once() {
    let members = (0..1240).map(|i| (summary(&format!("u{i}"), i < 240, None), None));
    let groups = group_summaries(members);
    assert_eq!(
        listed_notice(true, false, &groups).as_deref(),
        Some("Showing 1,240 members")
    );
    assert_eq!(
        listed_notice(true, true, &groups).as_deref(),
        Some("Showing 240 online members")
    );
    assert_eq!(listed_notice(false, false, &groups), None);
}

#[test]
fn online_counts_the_rows_unless_the_server_cut_the_list() {
    let members = (0..5).map(|i| (summary(&format!("u{i}"), true, None), None));
    let groups = group_summaries(members);
    assert_eq!(around_count(&groups, false, count(Some(4), false)), Some(5));
    // Cut: the server's count, never less than the rows.
    assert_eq!(around_count(&groups, false, count(Some(9), true)), Some(9));
    assert_eq!(around_count(&groups, false, count(Some(4), true)), Some(5));
    // Members paged, online complete: the rows hold everyone online.
    assert_eq!(around_count(&groups, true, count(Some(5), false)), Some(5));
}

#[gpui_kit::test]
fn a_long_group_draws_a_hundred_rows_and_show_more_adds_the_next(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let drawn = scroll.clone();
    let (rig, _) = host(cx, 1280., move |_, _, _, _| {
        let members = (0..150).map(|i| (summary(&format!("u{i:03}"), true, None), None));
        div()
            .id("scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&drawn)
            .child(
                MembersIsland::new(group_summaries(members), Face::Ready).on_profile(|_, _, _| {}),
            )
            .into_any_element()
    });
    assert!(rig.has(cx, "member-u099"));
    assert!(!rig.has(cx, "member-u100"));
    assert_eq!(
        label_of(&rig, cx, "members-more-online").as_deref(),
        Some("Show more Online members")
    );
    rig.with(cx, move |_, _, _| scroll.scroll_to_bottom());
    rig.click(cx, "members-more-online");
    assert!(
        rig.with(cx, |_, window, _| window.find("member-row-u100").focused()
            == Some(true)),
        "focus moves to the first new row"
    );
    assert!(rig.has(cx, "member-u149"));
    assert!(!rig.has(cx, "members-more-online"));
}

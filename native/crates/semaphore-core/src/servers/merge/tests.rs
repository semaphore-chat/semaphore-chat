use super::*;
use crate::model::{
    DmPreview, DmRow, ErrorView, FriendRequestRow, FriendRow, MessageLink, NotificationKind,
    NotificationRow, UserView,
};

fn id(n: usize) -> ServerId {
    ServerId::try_from(format!("{n:016x}")).unwrap()
}

fn server(n: usize, state: ServerState) -> ServerStatus {
    ServerStatus {
        id: id(n),
        name: format!("s{n}"),
        state,
        notifications: true,
    }
}

fn user(id: &str) -> UserView {
    UserView {
        id: id.to_owned(),
        username: id.to_owned(),
        display_name: None,
        avatar_file_id: None,
    }
}

fn dm(id: &str, at: i64) -> DmRow {
    DmRow {
        id: id.to_owned(),
        members: vec![user("ava")],
        last_message: (at > 0).then(|| DmPreview {
            author_id: "ava".to_owned(),
            text: "hi".to_owned(),
            sent_at_ms: at,
        }),
        ..DmRow::default()
    }
}

fn mention(id: &str, at: i64) -> NotificationRow {
    NotificationRow {
        id: id.to_owned(),
        kind: NotificationKind::Mention,
        author: user("ben"),
        link: MessageLink {
            conversation: crate::model::Conversation::Channel { id: "c".to_owned() },
            message_id: Some(id.to_owned()),
            community_id: None,
        },
        parent_message_id: None,
        channel_name: Some("general".to_owned()),
        preview: "yo".to_owned(),
        created_at_ms: at,
        read: false,
    }
}

fn inbox(n: usize, dms: &[(&str, i64)], mentions: &[(&str, i64)], has_more: bool) -> ServerInbox {
    ServerInbox {
        server: server(n, ServerState::Online),
        dms: DmList {
            state: LoadState::Ready,
            rows: dms.iter().map(|(id, at)| dm(id, *at)).collect(),
        },
        notifications: NotificationList {
            state: LoadState::Ready,
            rows: mentions.iter().map(|(id, at)| mention(id, *at)).collect(),
            unread_count: 0,
            has_more,
        },
        page_failed: false,
    }
}

/// "<server number>:<row key>" of each row.
fn shown(merged: &MergedInbox) -> Vec<String> {
    merged
        .rows
        .iter()
        .map(|m| {
            let n = u64::from_str_radix(m.server.as_str(), 16).unwrap();
            format!("{n}:{}", m.row.key())
        })
        .collect()
}

const TABS: [InboxTab; 3] = [InboxTab::All, InboxTab::Messages, InboxTab::Mentions];

#[test]
fn no_server_gives_nothing() {
    for tab in TABS {
        let merged = merge_inbox(tab, &[], None);
        assert!(merged.rows.is_empty() && merged.load_more.is_empty());
        assert_eq!((merged.notice, merged.show_server), (None, false));
    }
    let friends = merge_friends(FriendsTab::All, "", &[]);
    assert!(friends.groups.is_empty() && !friends.any_friends);
    assert_eq!(badge_total(&[]), InboxUnread::default());
    let dock = dock_model(&[], &[], DOCK_PINS);
    assert!(dock.pins.is_empty() && dock.rest_mentions == 0);
    assert!(all_sheet_model(&[]).is_empty());
}

#[test]
fn one_server_is_what_its_core_alone_gives() {
    // More to load, a DM older than the oldest notification and one with no messages: all shown.
    let one = inbox(
        1,
        &[("a", 50), ("old", 1), ("empty", 0)],
        &[("m", 40)],
        true,
    );
    for tab in TABS {
        let merged = merge_inbox(tab, std::slice::from_ref(&one), None);
        let alone = inbox_rows(tab, &one.dms.rows, &one.notifications.rows);
        let rows: Vec<InboxRow> = merged.rows.iter().map(|m| m.row.clone()).collect();
        assert_eq!(rows, alone, "{tab:?}");
        assert_eq!((merged.notice, merged.show_server), (None, false));
        assert_eq!(merged.dms, LoadState::Ready);
        let more = if tab == InboxTab::Messages {
            vec![]
        } else {
            vec![id(1)]
        };
        assert_eq!(merged.load_more, more);
    }
    for state in [ServerState::Offline, ServerState::SignedOut] {
        let mut alone = one.clone();
        alone.server.state = state;
        let merged = merge_inbox(InboxTab::All, &[alone], None);
        assert_eq!((merged.rows.len(), merged.notice), (4, None));
    }
}

#[test]
fn rows_merge_by_time_and_ties_keep_server_order() {
    let servers = [
        inbox(1, &[("x", 10)], &[("m", 20), ("n", 5)], false),
        inbox(2, &[("x", 20)], &[("m", 10)], false),
    ];
    let merged = merge_inbox(InboxTab::All, &servers, None);
    assert_eq!(
        shown(&merged),
        [
            "1:mention:m",
            "2:dm:x",
            "1:dm:x",
            "2:mention:m",
            "1:mention:n"
        ]
    );
    assert!(merged.show_server);
    let keys: std::collections::HashSet<_> = merged.rows.iter().map(|m| &m.key).collect();
    assert_eq!(keys.len(), merged.rows.len(), "the same ids on two servers");
    assert_eq!(merge_inbox(InboxTab::All, &servers, None), merged);
}

#[test]
fn five_servers_merge_into_one_order() {
    let servers: Vec<ServerInbox> = (1..=5)
        .map(|n| inbox(n, &[("x", 100 - n as i64)], &[("m", n as i64)], false))
        .collect();
    let merged = merge_inbox(InboxTab::All, &servers, None);
    assert_eq!(merged.rows.len(), 10);
    let times: Vec<i64> = merged.rows.iter().map(|m| m.row.at_ms()).collect();
    assert_eq!(times, [99, 98, 97, 96, 95, 5, 4, 3, 2, 1]);
}

#[test]
fn the_list_stops_where_a_server_has_more_to_load() {
    // 1 has loaded back to 30, 2 back to 50: the list stops at 50.
    let mut servers = vec![
        inbox(
            1,
            &[("a", 60), ("b", 40), ("e", 0)],
            &[("m", 55), ("n", 30)],
            true,
        ),
        inbox(2, &[("c", 10)], &[("m", 70), ("n", 50)], true),
    ];
    let merged = merge_inbox(InboxTab::All, &servers, None);
    assert_eq!(
        shown(&merged),
        ["2:mention:m", "1:dm:a", "1:mention:m", "2:mention:n"]
    );
    assert_eq!(merged.load_more, [id(2)]);
    // A row at the point itself is shown.
    assert_eq!(merged.rows.last().unwrap().row.at_ms(), 50);
    let mentions = merge_inbox(InboxTab::Mentions, &servers, None);
    assert_eq!(
        shown(&mentions),
        ["2:mention:m", "1:mention:m", "2:mention:n"]
    );
    // DMs are all loaded, so Messages is never cut.
    let messages = merge_inbox(InboxTab::Messages, &servers, None);
    assert_eq!(messages.rows.len(), 4);
    assert!(messages.load_more.is_empty());
    // 2 is done: the list stops at 1's point.
    servers[1].notifications.has_more = false;
    let merged = merge_inbox(InboxTab::All, &servers, None);
    assert_eq!(merged.rows.len(), 6);
    assert_eq!(merged.load_more, [id(1)]);
    // Nothing left to load: everything, the empty DM last.
    servers[0].notifications.has_more = false;
    let merged = merge_inbox(InboxTab::All, &servers, None);
    assert_eq!(merged.rows.len(), 8);
    assert_eq!(shown(&merged).last().unwrap(), "1:dm:e");
    assert!(merged.load_more.is_empty());
}

#[test]
fn two_servers_stopping_at_the_same_time_are_both_read() {
    let servers = [
        inbox(1, &[], &[("m", 5)], true),
        inbox(2, &[], &[("m", 5)], true),
    ];
    let merged = merge_inbox(InboxTab::All, &servers, None);
    assert_eq!(merged.load_more, [id(1), id(2)]);
    assert_eq!(merged.rows.len(), 2);
}

#[test]
fn an_offline_or_signed_out_server_keeps_its_rows_and_holds_nothing_back() {
    for state in [ServerState::Offline, ServerState::SignedOut] {
        let mut away = inbox(2, &[("c", 10)], &[("m", 90)], true);
        away.server.state = state;
        away.dms.state = LoadState::Loading;
        let servers = [inbox(1, &[("a", 20)], &[], false), away];
        let merged = merge_inbox(InboxTab::All, &servers, None);
        assert_eq!(shown(&merged), ["2:mention:m", "1:dm:a", "2:dm:c"]);
        assert!(merged.load_more.is_empty());
        assert_eq!(merged.dms, LoadState::Ready);
        let line = match state {
            ServerState::Offline => "Can't reach s2.",
            _ => "Signed out of s2.",
        };
        assert_eq!(merged.notice.as_deref(), Some(line));
    }
}

#[test]
fn the_notice_is_one_line_naming_every_server_it_cant_read() {
    use ServerState::{Offline, Online, SignedOut};
    let of = |states: &[ServerState]| {
        let servers: Vec<_> = states
            .iter()
            .enumerate()
            .map(|(n, state)| server(n + 1, *state))
            .collect();
        servers_notice(&servers)
    };
    assert_eq!(of(&[Online, Online]), None);
    assert_eq!(of(&[Offline]), None);
    assert_eq!(
        of(&[Offline, Offline, Online, Offline, SignedOut]).as_deref(),
        Some("Can't reach s1, s2 and s4. Signed out of s5.")
    );
}

#[test]
fn a_combined_load_waits_for_nobody() {
    use ServerState::{Offline, Online};
    let failed = LoadState::Failed {
        error: ErrorView {
            code: "x".to_owned(),
            message: String::new(),
            retryable: false,
            retry_after_ms: None,
        },
    };
    let of = |loads: &[(ServerState, LoadState)]| {
        combined_load(loads.iter().map(|(state, load)| (*state, load)))
    };
    let (ready, loading) = (LoadState::Ready, LoadState::Loading);
    assert_eq!(
        of(&[(Online, failed.clone()), (Online, ready.clone())]),
        ready
    );
    assert_eq!(
        of(&[(Online, failed.clone()), (Online, loading.clone())]),
        loading
    );
    assert_eq!(
        of(&[(Online, failed.clone()), (Offline, loading.clone())]),
        failed
    );
    assert_eq!(of(&[(Offline, loading.clone())]), loading);
    assert_eq!(of(&[(Offline, ready.clone()), (Offline, loading)]), ready);
}

fn friends(n: usize, friends: &[(&str, bool)], incoming: &[&str]) -> ServerFriends {
    ServerFriends {
        server: server(n, ServerState::Online),
        view: FriendsView {
            state: LoadState::Ready,
            friends: friends
                .iter()
                .map(|(id, online)| FriendRow {
                    user: user(id),
                    online: *online,
                    ..FriendRow::default()
                })
                .collect(),
            incoming: incoming
                .iter()
                .map(|id| FriendRequestRow {
                    user: user(id),
                    ..FriendRequestRow::default()
                })
                .collect(),
            ..FriendsView::default()
        },
    }
}

#[test]
fn friends_are_grouped_by_server_in_each_ones_order() {
    let mut sources = vec![
        friends(1, &[("zed", false), ("ava", true)], &["cy"]),
        friends(2, &[("ava", true)], &["cy", "dee"]),
    ];
    let merged = merge_friends(FriendsTab::All, "", &sources);
    for (group, source) in merged.groups.iter().zip(&sources) {
        assert_eq!(group.server, source.server.id);
        assert_eq!(group.list, friends_list(&source.view, FriendsTab::All, ""));
    }
    assert_eq!((merged.online, merged.incoming), (2, 3));
    assert!(merged.any_friends && merged.show_server);
    let found = merge_friends(FriendsTab::All, "zed", &sources);
    assert!(found.any_friends && found.groups[1].list.friends.is_empty());

    let one = merge_friends(FriendsTab::Online, "", &sources[..1]);
    assert_eq!(
        one.groups[0].list,
        friends_list(&sources[0].view, FriendsTab::Online, "")
    );
    assert_eq!((one.notice, one.show_server), (None, false));

    sources[1].server.state = ServerState::Offline;
    let away = merge_friends(FriendsTab::All, "", &sources);
    assert_eq!(away.groups[1].list.friends.len(), 1);
    assert_eq!(away.notice.as_deref(), Some("Can't reach s2."));

    let five: Vec<_> = (1..=5).map(|n| friends(n, &[("ava", true)], &[])).collect();
    let merged = merge_friends(FriendsTab::All, "", &five);
    assert_eq!((merged.groups.len(), merged.online), (5, 5));
}

fn unread(n: usize, dms: u32, mentions: u32, requests: u32) -> ServerUnread {
    ServerUnread {
        server: server(n, ServerState::Online),
        unread: InboxUnread {
            direct_messages: dms,
            mentions,
            friend_requests: requests,
            total: dms + mentions + requests,
        },
    }
}

#[test]
fn the_badge_sums_the_servers_with_notifications_on() {
    let one = unread(1, 60, 50, 1);
    assert_eq!(badge_total(std::slice::from_ref(&one)), one.unread);
    let mut muted = unread(2, 7, 7, 7);
    muted.server.notifications = false;
    let mut away = unread(3, 1, 0, 0);
    away.server.state = ServerState::Offline;
    let sum = badge_total(&[one.clone(), muted.clone(), away, unread(4, 100, 0, 0)]);
    assert_eq!(sum, unread(9, 161, 50, 1).unread);
    assert_eq!(badge_total(&[muted]), InboxUnread::default());
    let five: Vec<_> = (1..=5).map(|n| unread(n, 100, 0, 0)).collect();
    assert_eq!(badge_total(&five).total, 500);
    let mut huge = one;
    huge.unread.total = u32::MAX;
    assert_eq!(badge_total(&[huge, unread(2, 1, 0, 0)]).total, u32::MAX);
}

fn community(id: &str, unread: u32, mentions: u32) -> CommunityRow {
    CommunityRow {
        id: id.to_owned(),
        name: id.to_uppercase(),
        avatar_file_id: None,
        unread_count: unread,
        mention_count: mentions,
    }
}

fn communities(n: usize, rows: &[CommunityRow]) -> ServerCommunities {
    ServerCommunities {
        server: server(n, ServerState::Online),
        username: Some("alexk".to_owned()),
        communities: rows.to_vec(),
    }
}

#[test]
fn one_servers_dock_and_all_are_its_own_communities() {
    let rows: Vec<_> = ["b", "a", "c"]
        .iter()
        .map(|id| community(id, 1, 0))
        .collect();
    let one = [communities(1, &rows)];
    let dock = dock_model(&default_pins(&id(1), &rows), &one, DOCK_PINS);
    let shown: Vec<_> = dock.pins.iter().map(|p| p.community.clone()).collect();
    assert_eq!(shown, rows);
    assert_eq!(
        (dock.rest_mentions, dock.rest_unread, dock.show_server),
        (0, 0, false)
    );
    let all = all_sheet_model(&one);
    assert_eq!(all[0].communities, rows);
    assert_eq!(all[0].state_label, None);
}

#[test]
fn the_dock_holds_six_pins_and_all_counts_the_rest() {
    let rows: Vec<_> = (0..8)
        .map(|n| community(&format!("c{n}"), 120, 100))
        .collect();
    let pins = default_pins(&id(1), &rows);
    assert_eq!(pins.len(), DOCK_PINS);
    let dock = dock_model(&pins, &[communities(1, &rows)], DOCK_PINS);
    assert_eq!(dock.pins.len(), 6);
    assert_eq!((dock.rest_mentions, dock.rest_unread), (200, 240));
}

#[test]
fn pins_from_two_servers_with_the_same_ids_stay_apart() {
    let servers = [
        communities(1, &[community("x", 1, 1), community("y", 2, 0)]),
        communities(2, &[community("x", 4, 3)]),
    ];
    let pin = |n, community: &str| Pin {
        server: id(n),
        community_id: community.to_owned(),
        extra: Default::default(),
    };
    // Unknown community, unknown server and a repeat take no place.
    let pins = [
        pin(2, "x"),
        pin(1, "gone"),
        pin(3, "x"),
        pin(1, "x"),
        pin(2, "x"),
    ];
    let dock = dock_model(&pins, &servers, DOCK_PINS);
    let shown: Vec<_> = dock
        .pins
        .iter()
        .map(|p| (p.server.clone(), p.community.mention_count))
        .collect();
    assert_eq!(shown, [(id(2), 3), (id(1), 1)]);
    assert_ne!(dock.pins[0].key, dock.pins[1].key);
    assert_eq!((dock.rest_mentions, dock.rest_unread), (0, 2));
    assert!(dock.show_server);
}

#[test]
fn all_groups_every_server_and_says_its_state() {
    let mut servers: Vec<_> = (1..=5)
        .map(|n| communities(n, &[community("x", 0, 0)]))
        .collect();
    servers[1].server.state = ServerState::Offline;
    servers[2].server.state = ServerState::SignedOut;
    servers[3].communities.clear();
    let all = all_sheet_model(&servers);
    assert_eq!(all.len(), 5);
    let labels: Vec<_> = all.iter().map(|g| g.state_label.as_deref()).collect();
    assert_eq!(
        labels,
        [None, Some("Reconnecting"), Some("Signed out"), None, None]
    );
    assert_eq!(all[1].communities.len(), 1, "what is known stays");
    assert!(all[3].communities.is_empty());
}

/// `after` has every row `before` had.
fn keeps(before: &MergedInbox, after: &MergedInbox) {
    let after = shown(after);
    for row in shown(before) {
        assert!(after.contains(&row), "{row} left the list: {after:?}");
    }
}

/// The All tab of `before`, then of `after` with what `before` said it reached.
fn then(before: &[ServerInbox], after: &[ServerInbox]) -> (MergedInbox, MergedInbox) {
    let first = merge_inbox(InboxTab::All, before, None);
    let next = merge_inbox(InboxTab::All, after, first.shown_to);
    keeps(&first, &next);
    (first, next)
}

#[test]
fn a_server_that_reconnects_shortens_nothing() {
    let mut before = [
        inbox(1, &[("a", 10)], &[("m", 40)], false),
        inbox(2, &[], &[("m", 50)], true),
    ];
    before[1].server.state = ServerState::Offline;
    let mut after = before.clone();
    after[1].server.state = ServerState::Online;
    let (first, next) = then(&before, &after);
    assert_eq!((first.shown_to, next.shown_to), (Some(10), Some(10)));
    // It is still to be read from: its floor is above where the list goes.
    assert_eq!((first.load_more, next.load_more), (vec![], vec![id(2)]));
}

#[test]
fn a_first_page_that_is_late_shortens_nothing_and_lands_in_time_order() {
    let mut before = [
        inbox(1, &[], &[("m", 40), ("n", 20)], true),
        inbox(2, &[], &[], false),
    ];
    before[1].notifications.state = LoadState::Loading;
    let mut after = before.clone();
    after[1] = inbox(2, &[], &[("m", 90), ("n", 60)], true);
    let (first, next) = then(&before, &after);
    assert_eq!(shown(&first), ["1:mention:m", "1:mention:n"]);
    assert_eq!(
        shown(&next),
        ["2:mention:m", "2:mention:n", "1:mention:m", "1:mention:n"]
    );
    assert_eq!((first.shown_to, next.shown_to), (Some(20), Some(20)));
}

#[test]
fn a_dismissed_row_shortens_nothing_else() {
    let before = [
        inbox(1, &[("a", 35)], &[("m", 50), ("n", 30)], true),
        inbox(2, &[], &[("m", 40), ("n", 10)], true),
    ];
    let mut after = before.clone();
    // 1's oldest goes: its floor rises to 50, above 2's row at 40.
    after[0].notifications.rows.pop();
    let first = merge_inbox(InboxTab::All, &before, None);
    let next = merge_inbox(InboxTab::All, &after, first.shown_to);
    assert_eq!(first.shown_to, Some(30));
    assert_eq!(
        shown(&next),
        ["1:mention:m", "2:mention:m", "1:dm:a"],
        "only the dismissed row left"
    );
    assert_eq!((next.shown_to, next.load_more), (Some(30), vec![id(1)]));
}

#[test]
fn a_page_takes_the_list_further_down() {
    let before = [
        inbox(1, &[], &[("m", 50)], true),
        inbox(2, &[], &[("m", 40)], true),
    ];
    let mut after = before.clone();
    after[0] = inbox(1, &[], &[("m", 50), ("n", 20)], true);
    let (first, next) = then(&before, &after);
    assert_eq!((first.shown_to, next.shown_to), (Some(50), Some(40)));
    assert_eq!(next.load_more, [id(2)]);
}

#[test]
fn a_server_with_more_and_nothing_loaded_cuts_nothing_and_is_read() {
    let before = [
        inbox(1, &[("a", 10)], &[("m", 40)], false),
        inbox(2, &[], &[("m", 50)], true),
    ];
    let mut after = before.clone();
    after[1].notifications.rows.clear();
    let first = merge_inbox(InboxTab::All, &before, None);
    let next = merge_inbox(InboxTab::All, &after, None);
    assert_eq!(shown(&first), ["2:mention:m"]);
    assert_eq!(shown(&next), ["1:mention:m", "1:dm:a"]);
    assert_eq!(
        (first.load_more, next.load_more),
        (vec![id(2)], vec![id(2)])
    );
}

#[test]
fn a_failed_page_holds_the_others_back_no_longer_and_is_retried() {
    let before = [
        inbox(1, &[("a", 10)], &[("m", 40)], false),
        inbox(2, &[], &[("m", 50)], true),
    ];
    let mut after = before.clone();
    after[1].page_failed = true;
    let (first, next) = then(&before, &after);
    assert_eq!(shown(&first), ["2:mention:m"]);
    assert_eq!(shown(&next), ["2:mention:m", "1:mention:m", "1:dm:a"]);
    assert_eq!(
        (first.load_more, next.load_more),
        (vec![id(2)], vec![id(2)])
    );
    // The retry goes through: what the failure let through stays.
    let retried = merge_inbox(InboxTab::All, &before, next.shown_to);
    assert_eq!(shown(&retried), ["2:mention:m", "1:mention:m", "1:dm:a"]);
}

#[test]
fn a_server_whose_first_load_failed_is_named() {
    let failed = || LoadState::Failed {
        error: ErrorView {
            code: "x".to_owned(),
            message: String::new(),
            retryable: true,
            retry_after_ms: None,
        },
    };
    let mut servers: Vec<_> = (1..=4)
        .map(|n| inbox(n, &[("a", 10)], &[], false))
        .collect();
    servers[0].dms.state = failed();
    servers[2].notifications.state = failed();
    servers[3].notifications.state = failed();
    servers[3].server.state = ServerState::Offline;
    for (tab, ids, line) in [
        (InboxTab::All, vec![id(1), id(3)], "Can't load s1 and s3."),
        (InboxTab::Messages, vec![id(1)], "Can't load s1."),
        (InboxTab::Mentions, vec![id(3)], "Can't load s3."),
    ] {
        let merged = merge_inbox(tab, &servers, None);
        assert_eq!(merged.failed, ids, "{tab:?}");
        assert_eq!(
            merged.notice,
            Some(format!("Can't reach s4. {line}")),
            "{tab:?}"
        );
    }
    let alone = merge_inbox(InboxTab::All, &servers[..1], None);
    assert_eq!((alone.failed, alone.notice), (vec![id(1)], None));
}

#[test]
fn one_server_offers_more_whenever_it_has_more_and_several_say_who_is_away() {
    for state in [ServerState::Offline, ServerState::SignedOut] {
        let mut away = inbox(2, &[], &[("m", 5)], true);
        away.server.state = state;
        let alone = merge_inbox(InboxTab::All, std::slice::from_ref(&away), None);
        assert_eq!(
            (alone.load_more, alone.more_when_back),
            (vec![id(2)], vec![])
        );
        let servers = [inbox(1, &[], &[("m", 9)], true), away];
        let both = merge_inbox(InboxTab::All, &servers, None);
        assert_eq!(
            (both.load_more, both.more_when_back),
            (vec![id(1)], vec![id(2)])
        );
        let messages = merge_inbox(InboxTab::Messages, &servers, Some(1));
        assert!(messages.load_more.is_empty() && messages.more_when_back.is_empty());
        assert_eq!(messages.shown_to, None);
    }
}

#[test]
fn a_notification_the_tab_doesnt_show_still_stops_the_list() {
    let mut servers = [
        inbox(1, &[], &[("m", 60)], true),
        inbox(2, &[], &[("m", 40)], false),
    ];
    let mut call = mention("call", 50);
    call.kind = NotificationKind::IncomingCall;
    servers[0].notifications.rows.push(call);
    let merged = merge_inbox(InboxTab::Mentions, &servers, None);
    assert_eq!(shown(&merged), ["1:mention:m"]);
    assert_eq!(merged.shown_to, Some(50));
}

#[test]
fn a_dock_with_less_room_counts_the_rest_under_all() {
    let rows: Vec<_> = (0..8).map(|n| community(&format!("c{n}"), 2, 1)).collect();
    let pins: Vec<Pin> = rows
        .iter()
        .map(|c| Pin {
            server: id(1),
            community_id: c.id.clone(),
            extra: Default::default(),
        })
        .collect();
    let one = [communities(1, &rows)];
    for (limit, held) in [(0, 0), (4, 4), (DOCK_PINS, 6), (20, 6)] {
        let dock = dock_model(&pins, &one, limit);
        assert_eq!(dock.pins.len(), held, "limit {limit}");
        let rest = 8 - held as u32;
        assert_eq!((dock.rest_mentions, dock.rest_unread), (rest, 2 * rest));
    }
}

#[test]
fn an_away_servers_pins_stay_and_five_servers_share_the_dock() {
    let mut servers: Vec<_> = (1..=5)
        .map(|n| communities(n, &[community("x", 1, 1), community("y", 1, 0)]))
        .collect();
    servers[1].server.state = ServerState::Offline;
    let pins: Vec<Pin> = ["x", "y"]
        .iter()
        .flat_map(|community| {
            (1..=5).map(move |n| Pin {
                server: id(n),
                community_id: (*community).to_owned(),
                extra: Default::default(),
            })
        })
        .collect();
    let dock = dock_model(&pins, &servers, DOCK_PINS);
    let held: Vec<_> = dock
        .pins
        .iter()
        .map(|p| (p.server_name.as_str(), p.community.id.as_str()))
        .collect();
    assert_eq!(
        held,
        [
            ("s1", "x"),
            ("s2", "x"),
            ("s3", "x"),
            ("s4", "x"),
            ("s5", "x"),
            ("s1", "y")
        ]
    );
    assert_eq!((dock.rest_mentions, dock.rest_unread), (0, 4));
}

#[test]
fn friends_name_a_signed_out_server_and_keep_its_rows() {
    let mut sources = [
        friends(1, &[("ava", true)], &[]),
        friends(2, &[("ben", false)], &["cy"]),
    ];
    sources[1].server.state = ServerState::SignedOut;
    sources[1].view.state = LoadState::Loading;
    let merged = merge_friends(FriendsTab::All, "", &sources);
    assert_eq!(merged.notice.as_deref(), Some("Signed out of s2."));
    assert_eq!(merged.state, LoadState::Ready);
    assert_eq!(merged.groups[1].list.friends.len(), 1);
    assert_eq!(merged.incoming, 1);
}

#[test]
fn nobody_on_a_server_that_cant_be_reached_is_online() {
    let mut sources = [
        friends(1, &[("ann", true)], &[]),
        friends(2, &[("bea", true), ("cal", false)], &[]),
    ];
    for state in [ServerState::Offline, ServerState::TooOld] {
        sources[1].server.state = state;
        let all = merge_friends(FriendsTab::All, "", &sources);
        assert_eq!(all.online, 1);
        assert_eq!(all.groups[1].list.friends.len(), 2);
        assert!(all.groups[1].list.friends.iter().all(|row| !row.online));
        let online = merge_friends(FriendsTab::Online, "", &sources);
        assert_eq!(online.groups[0].list.friends.len(), 1);
        assert!(online.groups[1].list.friends.is_empty());
    }
}

#[test]
fn a_server_too_old_is_named_as_needing_an_update() {
    assert_eq!(ServerState::TooOld.label(), Some("Needs an update"));
    let one = [
        server(1, ServerState::Online),
        server(2, ServerState::TooOld),
    ];
    assert_eq!(servers_notice(&one).as_deref(), Some("s2 needs an update."));
    let two = [
        server(1, ServerState::TooOld),
        server(2, ServerState::TooOld),
    ];
    assert_eq!(
        servers_notice(&two).as_deref(),
        Some("s1 and s2 need an update.")
    );
}

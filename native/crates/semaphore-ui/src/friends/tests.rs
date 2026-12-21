//! The pure parts (dates, "seen", filters, match states, the 409 messages), then the page and
//! the add search in a window.

use super::panel::where_and_when;
use super::*;
use crate::dms::picker::Found;
use crate::dms::rig::rig;
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use semaphore_core::model::{
    BlockedRow, ErrorView, FriendRequestRow, FriendRow, LoadState, UserView,
};

const DAY: i64 = 24 * 60 * 60 * 1000;
const MIN: i64 = 60 * 1000;

fn user(key: &str) -> UserView {
    UserView {
        id: format!("u-{key}"),
        username: key.into(),
        display_name: None,
        avatar_file_id: None,
    }
}

fn request(key: &str, busy: bool) -> FriendRequestRow {
    FriendRequestRow {
        friendship_id: format!("r-{key}"),
        user: user(key),
        sent_at_ms: 0,
        busy,
    }
}

fn friend(key: &str, online: bool, busy: bool) -> FriendRow {
    FriendRow {
        friendship_id: format!("f-{key}"),
        user: user(key),
        online,
        idle: false,
        status: None,
        last_seen_ms: None,
        busy,
    }
}

fn view() -> FriendsView {
    FriendsView {
        state: LoadState::Ready,
        friends: vec![
            friend("ava", true, false),
            friend("ben", false, true),
            FriendRow {
                user: UserView {
                    display_name: Some("Gus Grey".into()),
                    ..user("gus")
                },
                ..friend("gus", false, false)
            },
        ],
        incoming: vec![request("cleo", false), request("dev", true)],
        outgoing: vec![request("emma", false)],
        blocked: vec![
            BlockedRow {
                user: user("troll"),
                busy: false,
            },
            BlockedRow {
                user: user("spam"),
                busy: true,
            },
        ],
    }
}

fn error(message: &str) -> ErrorView {
    ErrorView {
        code: "CONFLICT".into(),
        message: message.into(),
        retryable: false,
        retry_after_ms: None,
    }
}

#[test]
fn request_dates_read_like_the_web() {
    let now = 100 * DAY;
    let utc = crate::messages::TimeFormat::fixed(now);
    assert_eq!(request_date(&utc, now, now - 1000), "Today");
    assert_eq!(request_date(&utc, now, now - DAY - 1000), "Yesterday");
    assert_eq!(request_date(&utc, now, now - 3 * DAY), "3 days ago");
    // 1970-01-11 for 10 days after the epoch.
    assert_eq!(request_date(&utc, now, 10 * DAY), "1/11/1970");
}

#[test]
fn a_fixed_display_clock_decides_each_request_date() {
    let clock = PanelClock::fixed(100 * DAY);
    let now = clock.now_ms();
    // A minute, an hour and a day: one millisecond either side of the label.
    assert_eq!(
        request_date(&TimeFormat::fixed(now), now, now - 60_000),
        "Today"
    );
    assert_eq!(
        request_date(&TimeFormat::fixed(now), now, now - 3_600_000),
        "Today"
    );
    assert_eq!(
        request_date(&TimeFormat::fixed(now), now, now - DAY + 1),
        "Today"
    );
    assert_eq!(
        request_date(&TimeFormat::fixed(now), now, now - DAY),
        "Yesterday"
    );
}

#[test]
fn old_request_dates_are_written_in_the_users_zone() {
    use crate::messages::TimeFormat;

    // Zone minutes east of UTC, the instant, the local date, and the UTC date.
    let cases = [
        (9 * 60, 1_793_804_340_000, "11/4/2026", "11/4/2026"),
        (9 * 60, 1_793_804_460_000, "11/5/2026", "11/4/2026"),
        (-8 * 60, 1_793_865_540_000, "11/4/2026", "11/5/2026"),
        (-8 * 60, 1_793_865_660_000, "11/5/2026", "11/5/2026"),
        // 2026-12-31 15:30 UTC: New Year's Day in +09:00.
        (9 * 60, 1_798_731_000_000, "1/1/2027", "12/31/2026"),
        // 2026-11-05 18:31 UTC: 00:01 the 6th in +05:30.
        (5 * 60 + 30, 1_793_903_460_000, "11/6/2026", "11/5/2026"),
        // 2026-11-05 18:16 UTC: 00:01 the 6th in +05:45.
        (5 * 60 + 45, 1_793_902_560_000, "11/6/2026", "11/5/2026"),
    ];
    for (minutes, ms, local, utc_date) in cases {
        let zone = jiff::tz::Offset::from_seconds(minutes * 60).expect("a zone");
        let time = TimeFormat {
            zone: Some(zone),
            now: PanelClock::fixed(ms + 8 * DAY),
        };
        assert_eq!(
            request_date(&time, ms + 8 * DAY, ms),
            local,
            "{minutes} minutes east"
        );
        assert_eq!(
            TimeFormat::fixed(ms).format_at(ms, "%-m/%-d/%Y"),
            utc_date,
            "{minutes} minutes east: the UTC date"
        );
    }
}

#[test]
fn conflicts_are_said_as_the_web_says_them() {
    assert_eq!(
        friendly_error(&error("Already friends with this user")),
        "You are already friends with this user."
    );
    assert_eq!(
        friendly_error(&error("Friend request already sent")),
        "You have already sent a friend request to this user."
    );
    assert_eq!(friendly_error(&error("Nope")), "Nope");
    assert_eq!(friendly_error(&error("")), "Failed to send friend request");
}

#[test]
fn offline_rows_say_when_they_were_seen() {
    let now = 100 * DAY;
    assert_eq!(last_seen(now, None), "Offline");
    assert_eq!(last_seen(now, Some(now)), "seen just now");
    assert_eq!(last_seen(now, Some(now - 59_999)), "seen just now");
    assert_eq!(last_seen(now, Some(now - MIN)), "seen 1m ago");
    assert_eq!(last_seen(now, Some(now - 59 * MIN)), "seen 59m ago");
    assert_eq!(last_seen(now, Some(now - 60 * MIN)), "seen 1h ago");
    assert_eq!(last_seen(now, Some(now - DAY + 1)), "seen 23h ago");
    assert_eq!(last_seen(now, Some(now - DAY)), "seen 1d ago");
    assert_eq!(last_seen(now, Some(now - 40 * DAY)), "seen 40d ago");
    assert_eq!(
        last_seen(now, Some(now + 5 * MIN)),
        "seen just now",
        "a clock ahead of ours is not the future"
    );
}

#[test]
fn a_requests_line_names_the_instance_and_the_day_in_lower_case() {
    assert_eq!(
        where_and_when("moss.social", "Today"),
        "moss.social · today"
    );
    assert_eq!(
        where_and_when("moss.social", "Yesterday"),
        "moss.social · yesterday"
    );
    assert_eq!(
        where_and_when("moss.social", "3 days ago"),
        "moss.social · 3 days ago"
    );
    assert_eq!(where_and_when("", "Today"), "today");
}

#[test]
fn online_keeps_the_online_ones_and_search_matches_name_or_username_in_any_case() {
    let rows = view().friends;
    let ids =
        |rows: Vec<FriendRow>| -> Vec<String> { rows.into_iter().map(|row| row.user.id).collect() };
    assert_eq!(ids(filter_friends(&rows, true, "")), ["u-ava"]);
    assert_eq!(
        ids(filter_friends(&rows, false, "")),
        ["u-ava", "u-ben", "u-gus"]
    );
    assert_eq!(
        ids(filter_friends(&rows, false, "GREY")),
        ["u-gus"],
        "display name"
    );
    assert_eq!(
        ids(filter_friends(&rows, false, "Be")),
        ["u-ben"],
        "username"
    );
    assert!(
        filter_friends(&rows, true, "gus").is_empty(),
        "offline and Online"
    );
}

#[test]
fn each_match_offers_what_fits_where_this_user_stands() {
    let view = view();
    assert_eq!(
        match_state(&view, "u-ava", false, false),
        MatchState::Friends
    );
    assert_eq!(
        match_state(&view, "u-cleo", false, false),
        MatchState::RequestReceived {
            friendship_id: "r-cleo".into()
        }
    );
    assert_eq!(
        match_state(&view, "u-emma", false, false),
        MatchState::RequestSent {
            friendship_id: Some("r-emma".into())
        }
    );
    assert_eq!(match_state(&view, "u-zed", false, false), MatchState::None);
    assert_eq!(
        match_state(&view, "u-zed", true, false),
        MatchState::Sending
    );
    assert_eq!(
        match_state(&view, "u-zed", false, true),
        MatchState::RequestSent {
            friendship_id: None
        },
        "taken by the server, not read again yet"
    );
    assert_eq!(
        match_state(&view, "u-emma", true, false),
        MatchState::RequestSent {
            friendship_id: Some("r-emma".into())
        },
        "the server's answer wins over a send on its way"
    );
    assert_eq!(
        match_state(&view, "u-troll", false, false),
        MatchState::Blocked { busy: false }
    );
    assert_eq!(
        match_state(&view, "u-spam", false, false),
        MatchState::Blocked { busy: true },
        "unblocking"
    );
}

#[test]
fn a_blocked_pairs_refusal_is_said_plainly() {
    assert_eq!(
        friendly_error(&error("Cannot send friend request to this user")),
        "You can't send this person a friend request."
    );
}

#[test]
fn a_failed_friend_action_is_said_with_their_name() {
    let view = view();
    let says = |event: FriendsEvent| failure_message(&event, &view);
    assert_eq!(
        says(FriendsEvent::Block {
            user_id: "u-ava".into()
        })
        .as_deref(),
        Some("Couldn't block ava. Try again.")
    );
    assert_eq!(
        says(FriendsEvent::Unblock {
            user_id: "u-troll".into()
        })
        .as_deref(),
        Some("Couldn't unblock troll. Try again.")
    );
    assert_eq!(
        says(FriendsEvent::Remove {
            friendship_id: "f-gus".into()
        })
        .as_deref(),
        Some("Couldn't remove Gus Grey from your friends. Try again.")
    );
    assert_eq!(
        says(FriendsEvent::Accept {
            friendship_id: "r-cleo".into()
        })
        .as_deref(),
        Some("Couldn't accept cleo's friend request. Try again.")
    );
    assert_eq!(
        says(FriendsEvent::Decline {
            friendship_id: "r-dev".into()
        })
        .as_deref(),
        Some("Couldn't decline dev's friend request. Try again.")
    );
    assert_eq!(
        says(FriendsEvent::Cancel {
            friendship_id: "r-emma".into()
        })
        .as_deref(),
        Some("Couldn't cancel your friend request to emma. Try again.")
    );
    assert_eq!(
        says(FriendsEvent::Block {
            user_id: "u-gone".into()
        })
        .as_deref(),
        Some("Couldn't block this person. Try again."),
        "someone the view no longer has"
    );
    for quiet in [
        FriendsEvent::Message {
            user_id: "u-ava".into(),
        },
        FriendsEvent::Retry,
        FriendsEvent::AddFriend,
    ] {
        assert_eq!(says(quiet.clone()), None, "{quiet:?}");
    }
}

#[test]
fn the_instance_mark_and_people_count_read_plainly() {
    assert_eq!(add::instance_initials("moss.social"), "MS");
    assert_eq!(add::instance_initials("127.0.0.1:3999"), "12");
    assert_eq!(add::instance_initials("localhost"), "LO");
    assert_eq!(add::instance_initials(""), "");
    assert_eq!(add::people_on(1, "moss.social"), "1 person on moss.social");
    assert_eq!(add::people_on(5, "moss.social"), "5 people on moss.social");
    assert_eq!(add::people_on(2, ""), "2 people");
}

fn panel(cx: &mut TestAppContext) -> crate::dms::rig::Rig<FriendsPanel, FriendsEvent> {
    rig(cx, 1000., |_, cx| {
        let mut panel = FriendsPanel::new(cx);
        panel.set_instance("moss.social", cx);
        panel.set_view(view(), cx);
        panel
    })
}

fn label_of(
    rig: &crate::dms::rig::Rig<FriendsPanel, FriendsEvent>,
    cx: &mut TestAppContext,
    id: &str,
) -> Option<String> {
    let id = id.to_owned();
    rig.with(cx, move |_, window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn show(
    rig: &crate::dms::rig::Rig<FriendsPanel, FriendsEvent>,
    cx: &mut TestAppContext,
    tab: FriendsTab,
) {
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| panel.set_tab(tab, cx))
    });
}

#[test]
fn an_idle_friend_stays_in_the_online_tab() {
    let mut rows = view().friends;
    rows[0].idle = true;
    let online = filter_friends(&rows, true, "");
    assert_eq!(online.len(), 1);
    assert!(online[0].idle, "idle is online, still listed under Online");
}

#[gpui_kit::test]
fn an_idle_friend_reads_idle_with_no_status_and_the_status_with_one(cx: &mut TestAppContext) {
    let rig = rig(cx, 1000., |_, cx| {
        let mut panel = FriendsPanel::new(cx);
        panel.set_instance("moss.social", cx);
        let mut idle = view();
        idle.friends[0].idle = true;
        idle.friends.insert(
            1,
            FriendRow {
                status: Some("brb".into()),
                idle: true,
                ..friend("cat", true, false)
            },
        );
        panel.set_view(idle, cx);
        panel
    });
    assert_eq!(
        label_of(&rig, cx, "friend-f-ava").as_deref(),
        Some("ava, Idle")
    );
    assert_eq!(
        label_of(&rig, cx, "friend-f-cat").as_deref(),
        Some("cat, brb")
    );
}

#[gpui_kit::test]
fn online_is_the_first_tab_and_lists_only_the_online(cx: &mut TestAppContext) {
    let rig = panel(cx);
    assert!(rig.has(cx, "friend-f-ava"));
    assert!(!rig.has(cx, "friend-f-gus"), "offline: All only");
    assert!(rig.has(cx, "friends-group"), "under the instance's heading");
    rig.click(cx, "friends-tabs-1");
    assert!(rig.has(cx, "friend-f-gus"));
    assert!(rig.has(cx, "friend-f-ben"));
}

#[gpui_kit::test]
fn a_friend_row_and_its_button_message_them(cx: &mut TestAppContext) {
    let rig = panel(cx);
    rig.click(cx, "friend-f-ava");
    rig.click(cx, "friend-message-f-ava");
    assert_eq!(
        rig.events(),
        [
            FriendsEvent::Message {
                user_id: "u-ava".into()
            },
            FriendsEvent::Message {
                user_id: "u-ava".into()
            }
        ]
    );
}

#[gpui_kit::test]
fn the_more_menu_views_a_profile(cx: &mut TestAppContext) {
    let rig = panel(cx);
    assert!(!rig.has(cx, "friend-menu"));
    rig.click(cx, "friend-more-f-ava");
    assert!(rig.has(cx, "friend-menu"), "the more button opens the menu");
    rig.click(cx, "friend-profile-f-ava");
    assert!(!rig.has(cx, "friend-menu"), "choosing closes it");
    assert_eq!(
        rig.events(),
        [FriendsEvent::OpenProfile {
            user_id: "u-ava".into()
        }]
    );
}

#[gpui_kit::test]
fn remove_and_block_ask_first_and_cancel_does_nothing(cx: &mut TestAppContext) {
    let rig = panel(cx);
    rig.click(cx, "friend-more-f-ava");
    rig.click(cx, "friend-remove-f-ava");
    assert!(rig.events().is_empty(), "nothing until confirmed");
    assert!(rig.has(cx, "friend-remove-confirm"));
    rig.click(cx, "friend-remove-cancel");
    assert!(!rig.has(cx, "friend-remove-confirm"));
    assert!(rig.events().is_empty());

    rig.click(cx, "friend-more-f-ava");
    rig.click(cx, "friend-remove-f-ava");
    rig.click(cx, "friend-remove-confirm");
    rig.click(cx, "friend-more-f-ava");
    rig.click(cx, "friend-block-f-ava");
    assert!(rig.has(cx, "friend-block-confirm"));
    rig.click(cx, "friend-block-confirm");
    assert!(!rig.has(cx, "friend-block-confirm"));
    assert_eq!(
        rig.events(),
        [
            FriendsEvent::Remove {
                friendship_id: "f-ava".into()
            },
            FriendsEvent::Block {
                user_id: "u-ava".into()
            }
        ],
        "one Block, no separate removal"
    );
}

#[gpui_kit::test]
fn a_busy_friend_does_nothing(cx: &mut TestAppContext) {
    let rig = panel(cx);
    show(&rig, cx, FriendsTab::All);
    rig.click(cx, "friend-f-ben");
    rig.click(cx, "friend-message-f-ben");
    rig.click(cx, "friend-more-f-ben");
    assert!(rig.events().is_empty());
    assert!(!rig.has(cx, "friend-menu"));
}

#[gpui_kit::test]
fn pending_is_one_list_incoming_then_sent(cx: &mut TestAppContext) {
    let rig = panel(cx);
    // The tabs are clicked by id, as the slice rig does: `<tabs id>-<index>`.
    rig.click(cx, "friends-tabs-2");
    assert!(rig.has(cx, "requests-incoming"));
    assert!(rig.has(cx, "requests-sent"));
    rig.click(cx, "request-accept-r-cleo");
    rig.click(cx, "request-decline-r-cleo");
    rig.click(cx, "request-accept-r-dev");
    rig.click(cx, "request-cancel-r-emma");
    assert_eq!(
        rig.events(),
        [
            FriendsEvent::Accept {
                friendship_id: "r-cleo".into()
            },
            FriendsEvent::Decline {
                friendship_id: "r-cleo".into()
            },
            FriendsEvent::Cancel {
                friendship_id: "r-emma".into()
            }
        ],
        "the busy request emits nothing"
    );
}

#[gpui_kit::test]
fn blocked_lists_them_with_unblock(cx: &mut TestAppContext) {
    let rig = panel(cx);
    rig.click(cx, "friends-tabs-3");
    assert!(rig.has(cx, "blocked-u-troll"));
    rig.click(cx, "blocked-unblock-u-troll");
    rig.click(cx, "blocked-unblock-u-spam");
    assert_eq!(
        rig.events(),
        [FriendsEvent::Unblock {
            user_id: "u-troll".into()
        }],
        "the busy one is on its way already"
    );
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_view(
                FriendsView {
                    blocked: Vec::new(),
                    ..view()
                },
                cx,
            )
        })
    });
    assert!(rig.has(cx, "friends-blocked-empty"));
}

#[gpui_kit::test]
fn every_tab_has_its_empty_state(cx: &mut TestAppContext) {
    let rig = panel(cx);
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_view(
                FriendsView {
                    state: LoadState::Ready,
                    ..FriendsView::default()
                },
                cx,
            )
        })
    });
    assert!(
        rig.has(cx, "friends-empty"),
        "Online with no friends at all"
    );
    rig.click(cx, "friends-empty-add");
    assert!(
        rig.has(cx, "add-friend-form"),
        "its button opens Add friend"
    );
    show(&rig, cx, FriendsTab::Pending);
    assert!(rig.has(cx, "friends-pending-empty"));
    show(&rig, cx, FriendsTab::Blocked);
    assert!(rig.has(cx, "friends-blocked-empty"));
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_view(
                FriendsView {
                    friends: vec![friend("gus", false, false)],
                    ..FriendsView::default()
                },
                cx,
            );
            panel.set_tab(FriendsTab::Online, cx);
        })
    });
    // `state` defaulted to Loading above: back to Ready with one offline friend.
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| {
            let mut view = panel.view().clone();
            view.state = LoadState::Ready;
            panel.set_view(view, cx)
        })
    });
    assert!(rig.has(cx, "friends-online-empty"));
}

#[gpui_kit::test]
fn the_search_filters_the_list(cx: &mut TestAppContext) {
    let rig = panel(cx);
    show(&rig, cx, FriendsTab::All);
    rig.with(cx, |panel, window, cx| {
        panel.update(cx, |panel, cx| panel.set_query("grey", window, cx))
    });
    assert!(rig.has(cx, "friend-f-gus"));
    assert!(!rig.has(cx, "friend-f-ava"));
    rig.with(cx, |panel, window, cx| {
        panel.update(cx, |panel, cx| panel.set_query("nobody", window, cx))
    });
    assert!(!rig.has(cx, "friends-group"), "no heading over nothing");
}

#[gpui_kit::test]
fn a_failed_panel_retries(cx: &mut TestAppContext) {
    let rig = panel(cx);
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_view(
                FriendsView {
                    state: LoadState::Failed {
                        error: error("down"),
                    },
                    ..FriendsView::default()
                },
                cx,
            )
        })
    });
    rig.click(cx, "friends-retry");
    assert_eq!(rig.events(), [FriendsEvent::Retry]);
}

#[gpui_kit::test]
fn add_friend_opens_in_place_and_a_tab_closes_it(cx: &mut TestAppContext) {
    let rig = panel(cx);
    rig.click(cx, "friends-add");
    assert!(rig.has(cx, "add-friend-form"));
    assert!(!rig.has(cx, "friend-f-ava"), "in place of the list");
    assert!(rig.has(cx, "add-friend-instance"), "names the instance");
    assert!(
        rig.has(cx, "add-friend-waiting-r-emma"),
        "the requests still waiting"
    );
    assert_eq!(rig.events(), [FriendsEvent::AddFriend]);
    rig.click(cx, "friends-tabs-1");
    assert!(!rig.has(cx, "add-friend-form"));
    assert!(rig.has(cx, "friend-f-ava"));
}

#[gpui_kit::test]
fn the_add_search_debounces_and_each_match_acts_by_its_state(cx: &mut TestAppContext) {
    let rig = panel(cx);
    rig.click(cx, "friends-add");
    rig.clear();
    let form = rig.with(cx, |panel, window, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_excluded(vec!["u-me".into()], cx);
            panel.add_form(window, cx)
        })
    });
    rig.with(cx, |_, _, cx| {
        form.update(cx, |form, cx| form.query_changed("a", cx))
    });
    cx.executor().advance_clock(crate::dms::picker::DEBOUNCE);
    cx.run_until_parked();
    assert_eq!(
        rig.events(),
        [FriendsEvent::Add(AddFriendEvent::Search {
            query: "a".into()
        })]
    );
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_add_results(
                "a",
                Ok(vec![
                    user("ava"),
                    user("cleo"),
                    user("emma"),
                    user("zed"),
                    user("me"),
                ]),
                cx,
            )
        })
    });
    assert!(rig.has(cx, "add-friend-friends-u-ava"));
    assert!(rig.has(cx, "add-friend-sent-u-emma"));
    assert!(!rig.has(cx, "add-friend-match-u-me"), "never this user");
    rig.click(cx, "add-friend-accept-u-cleo");
    rig.click(cx, "add-friend-send-u-zed");
    rig.click(cx, "add-friend-cancel-r-emma");
    assert_eq!(
        rig.events()[1..],
        [
            FriendsEvent::Accept {
                friendship_id: "r-cleo".into()
            },
            FriendsEvent::Add(AddFriendEvent::Send {
                user_id: "u-zed".into()
            }),
            FriendsEvent::Cancel {
                friendship_id: "r-emma".into()
            }
        ]
    );
    rig.clear();
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_add_outcome("u-zed", AddOutcome::Sending, cx)
        })
    });
    rig.click(cx, "add-friend-send-u-zed");
    assert!(rig.events().is_empty(), "one request at a time");
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_add_outcome(
                "u-zed",
                AddOutcome::Failed(error("Friend request already sent")),
                cx,
            )
        })
    });
    assert!(rig.has(cx, "add-friend-error"));
    let message = rig.with(cx, |_, _, cx| form.read(cx).error().map(str::to_owned));
    assert_eq!(
        message.as_deref(),
        Some("You have already sent a friend request to this user.")
    );
}

/// The add search with `found` shown for "a".
fn add_search(
    cx: &mut TestAppContext,
    found: Vec<UserView>,
) -> (
    crate::dms::rig::Rig<FriendsPanel, FriendsEvent>,
    Entity<AddFriendForm>,
) {
    let rig = panel(cx);
    rig.click(cx, "friends-add");
    let form = rig.with(cx, |panel, window, cx| {
        panel.update(cx, |panel, cx| panel.add_form(window, cx))
    });
    rig.with(cx, |_, window, cx| {
        form.update(cx, |form, cx| {
            form.preset("a", Found::Ready(found), window, cx)
        })
    });
    rig.clear();
    (rig, form)
}

#[gpui_kit::test]
fn a_sent_request_stays_sent_until_the_requests_are_read_again(cx: &mut TestAppContext) {
    let (rig, form) = add_search(cx, vec![user("zed")]);
    let outcome = |cx: &mut TestAppContext, outcome: AddOutcome| {
        rig.with(cx, |panel, _, cx| {
            panel.update(cx, |panel, cx| panel.set_add_outcome("u-zed", outcome, cx))
        })
    };
    outcome(cx, AddOutcome::Sending);
    outcome(cx, AddOutcome::Sent);
    assert!(rig.has(cx, "add-friend-sent-u-zed"), "the server took it");
    assert!(!rig.has(cx, "add-friend-send-u-zed"), "no second send");
    // The read that follows fails, or hasn't landed: still sent.
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| panel.set_view(view(), cx))
    });
    assert!(rig.has(cx, "add-friend-sent-u-zed"));
    // The requests read again, with zed: the view says it from here on.
    let mut read = view();
    read.outgoing.push(request("zed", false));
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| panel.set_view(read, cx))
    });
    assert!(rig.has(cx, "add-friend-sent-u-zed"));
    // Cancelled since: Send request again.
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| panel.set_view(view(), cx))
    });
    assert!(rig.has(cx, "add-friend-send-u-zed"));
    let _ = form;
    assert!(rig.events().is_empty());
}

#[gpui_kit::test]
fn a_blocked_match_offers_unblock_not_a_request(cx: &mut TestAppContext) {
    let (rig, _form) = add_search(cx, vec![user("troll"), user("spam")]);
    assert!(!rig.has(cx, "add-friend-send-u-troll"));
    rig.click(cx, "add-friend-unblock-u-troll");
    rig.click(cx, "add-friend-unblock-u-spam");
    assert_eq!(
        rig.events(),
        [FriendsEvent::Unblock {
            user_id: "u-troll".into()
        }],
        "one already unblocking does nothing"
    );
}

#[gpui_kit::test]
fn the_add_search_drops_answers_to_older_queries(cx: &mut TestAppContext) {
    let rig = panel(cx);
    rig.click(cx, "friends-add");
    let form = rig.with(cx, |panel, window, cx| {
        panel.update(cx, |panel, cx| panel.add_form(window, cx))
    });
    rig.with(cx, |_, window, cx| {
        form.update(cx, |form, cx| {
            form.preset("zed", Found::Loading, window, cx)
        })
    });
    rig.with(cx, |panel, _, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_add_results("ze", Ok(vec![user("zed")]), cx)
        })
    });
    assert!(
        rig.has(cx, "add-friend-searching"),
        "still waiting for \"zed\""
    );
    assert!(!rig.has(cx, "add-friend-match-u-zed"));
}

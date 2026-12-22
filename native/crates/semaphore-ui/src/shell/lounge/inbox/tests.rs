//! The inbox model: tabs, ordering, the badge sum, mention rows and times.

use super::*;
use crate::dms::rig::{Rig, rig};
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use semaphore_core::model::{Conversation, DmPreview, NotificationKind};

const NOW: i64 = 1_793_895_120_000; // 2026-11-05 16:12 UTC
const DAY: i64 = 86_400_000;

fn person(id: &str, name: &str) -> UserView {
    UserView {
        id: format!("u-{id}"),
        username: id.to_owned(),
        display_name: Some(name.to_owned()),
        avatar_file_id: None,
    }
}

fn dm(
    id: &str,
    group: bool,
    members: Vec<UserView>,
    last: Option<(&str, i64)>,
    unread: u32,
) -> DmRow {
    let author = members
        .first()
        .map(|user| user.id.clone())
        .unwrap_or_default();
    DmRow {
        id: id.to_owned(),
        name: None,
        is_group: group,
        members,
        last_message: last.map(|(text, at)| DmPreview {
            author_id: author,
            text: text.to_owned(),
            sent_at_ms: at,
        }),
        unread,
        mentions: 0,
        online: false,
        idle: false,
    }
}

fn notification(
    id: &str,
    kind: NotificationKind,
    channel: Option<&str>,
    at: i64,
    read: bool,
) -> NotificationRow {
    NotificationRow {
        id: id.to_owned(),
        kind,
        author: person("aiko", "aiko"),
        link: MessageLink {
            community_id: Some("c-1".into()),
            conversation: channel
                .map(|channel| Conversation::Channel {
                    id: channel.to_owned(),
                })
                .unwrap_or(Conversation::DirectMessage { id: "dm-1".into() }),
            message_id: Some(format!("m-{id}")),
        },
        parent_message_id: None,
        channel_name: channel.map(|channel| channel.trim_start_matches("ch-").to_owned()),
        preview: "hello there".into(),
        created_at_ms: at,
        read,
    }
}

#[test]
fn the_tabs_read_all_messages_mentions_and_say_what_is_empty() {
    assert_eq!(
        INBOX_TABS.map(InboxTab::label),
        ["All", "Messages", "Mentions"]
    );
    assert_eq!(InboxTab::All.empty().0, "Nothing here yet");
    assert_eq!(InboxTab::Messages.empty().0, "No messages yet");
    assert_eq!(InboxTab::Mentions.empty().0, "No mentions yet");
    assert_eq!(InboxTab::default(), InboxTab::All);
}

#[test]
fn all_merges_dms_and_mentions_newest_first() {
    let dms = vec![
        dm(
            "dm-1",
            false,
            vec![person("ava", "Ava")],
            Some(("first", NOW - 3_000)),
            0,
        ),
        dm(
            "dm-2",
            false,
            vec![person("ben", "Ben")],
            Some(("newest", NOW - 1_000)),
            2,
        ),
    ];
    let mentions = vec![notification(
        "n-1",
        NotificationKind::Mention,
        Some("ch-general"),
        NOW - 2_000,
        false,
    )];
    let rows = inbox_rows(InboxTab::All, &dms, &mentions);
    let keys: Vec<&str> = rows.iter().map(InboxRow::key).collect();
    assert_eq!(keys, ["dm:dm-2", "mention:n-1", "dm:dm-1"]);
    // Messages and Mentions each show only their own kind.
    assert_eq!(
        inbox_rows(InboxTab::Messages, &dms, &mentions),
        vec![
            InboxRow::Dm {
                key: "dm:dm-2".into(),
                dm: dms[1].clone()
            },
            InboxRow::Dm {
                key: "dm:dm-1".into(),
                dm: dms[0].clone()
            }
        ]
    );
    assert_eq!(
        inbox_rows(InboxTab::Mentions, &dms, &mentions)
            .iter()
            .map(InboxRow::key)
            .collect::<Vec<_>>(),
        ["mention:n-1"]
    );
}

#[test]
fn a_dm_notification_is_not_a_mention_row() {
    let dms_only = notification("n-dm", NotificationKind::DirectMessage, None, NOW, false);
    assert!(!is_mention_notification(&dms_only));
    assert_eq!(mention_item(&dms_only), None);
    assert!(inbox_rows(InboxTab::Mentions, &[], &[dms_only]).is_empty());
    let dm_message = notification(
        "n-dm-msg",
        NotificationKind::ChannelMessage,
        None,
        NOW,
        false,
    );
    assert!(!is_mention_notification(&dm_message));
    let call = notification(
        "n-call",
        NotificationKind::IncomingCall,
        Some("ch-general"),
        NOW,
        false,
    );
    assert!(!is_mention_notification(&call));
}

#[test]
fn a_mention_of_everyone_says_so_under_the_channels_name() {
    let mut row = notification(
        "n-all",
        NotificationKind::MentionEveryone,
        Some("ch-general"),
        NOW,
        false,
    );
    row.preview = "lunch?".into();
    let item = mention_item(&row).expect("a mentions row");
    assert_eq!(item.title, "aiko in #general");
    assert_eq!(item.preview, "Mentioned everyone: lunch?");
    assert!(item.is_mention);
    row.preview = String::new();
    assert_eq!(mention_item(&row).unwrap().preview, "Mentioned everyone");
    row.preview = "lunch?".into();
    row.channel_name = None;
    let item = mention_item(&row).unwrap();
    assert_eq!(item.title, "aiko mentioned everyone");
    assert_eq!(item.preview, "lunch?");
}

#[test]
fn a_dm_thread_reply_is_a_mention_row() {
    let mut reply = notification(
        "n-dm-reply",
        NotificationKind::ThreadReply,
        None,
        NOW,
        false,
    );
    reply.parent_message_id = Some("p".into());
    assert!(is_mention_notification(&reply));
    let item = mention_item(&reply).expect("a DM thread reply is a mentions row");
    assert_eq!(item.title, "aiko replied in a thread");
    assert_eq!(item.parent_message_id.as_deref(), Some("p"));
    assert!(!item.is_mention);
}

#[test]
fn counts_are_unread_dms_plus_channel_mentions_once() {
    let dms = vec![
        dm("dm-1", false, vec![person("ava", "Ava")], None, 2),
        dm("dm-2", true, vec![person("ben", "Ben")], None, 3),
    ];
    let counts = inbox_counts(&dms, 4);
    assert_eq!(
        counts,
        InboxCounts {
            direct_messages: 5,
            mentions: 4,
            total: 9
        }
    );
    assert_eq!(badge_sum(&dms, 4), 9);
    // A DM notification is outside the mention count: core's `inbox_mentions` names channel
    // mentions only.
    assert_eq!(badge_sum(&dms, 0), 5);
}

#[test]
fn a_mention_reads_who_and_where() {
    let in_channel = notification(
        "n-1",
        NotificationKind::Mention,
        Some("ch-general"),
        NOW,
        false,
    );
    let item = mention_item(&in_channel).expect("a mention row");
    assert_eq!(item.title, "aiko in #general");
    assert_eq!(item.preview, "hello there");
    assert!(item.is_mention);
    assert!(!item.read);
    assert_eq!(
        item.author.as_ref().map(|author| author.id.as_str()),
        Some("u-aiko")
    );

    let thread = notification(
        "n-2",
        NotificationKind::ThreadReply,
        Some("ch-general"),
        NOW,
        true,
    );
    assert_eq!(
        mention_item(&thread).expect("a thread row").title,
        "aiko replied in #general"
    );

    let mut nowhere = notification("n-3", NotificationKind::Mention, None, NOW, false);
    nowhere.link.conversation = Conversation::Channel {
        id: "ch-general".into(),
    };
    let nowhere = mention_item(&nowhere).expect("a mention with no channel name");
    assert_eq!(nowhere.title, "aiko mentioned you");
    assert!(matches!(
        nowhere.link.conversation,
        Conversation::Channel { .. }
    ));
}

#[test]
fn a_notification_without_words_says_what_happened() {
    let mut row = notification(
        "n-1",
        NotificationKind::ChannelMessage,
        Some("ch-general"),
        NOW,
        true,
    );
    row.preview = "   ".into();
    let item = mention_item(&row).expect("a row");
    assert_eq!(item.preview, "New message");
    assert!(!item.is_mention);
}

#[test]
fn a_load_shows_an_error_first_then_loading_then_empty() {
    use semaphore_core::model::ErrorView;
    let failed = LoadState::Failed {
        error: ErrorView {
            code: "NETWORK".into(),
            message: "network unreachable".into(),
            retryable: true,
            retry_after_ms: None,
        },
    };
    assert_eq!(
        inbox_load(&failed, &LoadState::Loading, false),
        InboxLoad::Error("network unreachable".into())
    );
    assert_eq!(
        inbox_load(&LoadState::Loading, &LoadState::Ready, true),
        InboxLoad::Loading
    );
    assert_eq!(
        inbox_load(&LoadState::Ready, &LoadState::Ready, false),
        InboxLoad::Empty
    );
    assert_eq!(
        inbox_load(&LoadState::Ready, &LoadState::Ready, true),
        InboxLoad::Ready
    );
}

#[test]
fn a_tab_reads_only_its_own_load() {
    use semaphore_core::model::ErrorView;
    let failed = LoadState::Failed {
        error: ErrorView {
            code: "NETWORK".into(),
            message: "network unreachable".into(),
            retryable: true,
            retry_after_ms: None,
        },
    };
    // The Mentions tab has mentions even when the DM list failed, and the reverse.
    assert_eq!(
        tab_load(InboxTab::Mentions, &failed, &LoadState::Ready, true),
        InboxLoad::Ready
    );
    assert_eq!(
        tab_load(InboxTab::Messages, &LoadState::Ready, &failed, true),
        InboxLoad::Ready
    );
    assert_eq!(
        tab_load(InboxTab::All, &failed, &LoadState::Ready, true),
        InboxLoad::Error("network unreachable".into())
    );
}

#[test]
fn times_read_the_clock_today_yesterday_the_date_and_the_year() {
    let time = TimeFormat::fixed(NOW);
    assert_eq!(inbox_time(&time, NOW), "4:12 PM");
    assert_eq!(inbox_time(&time, NOW - DAY), "Yesterday");
    assert_eq!(inbox_time(&time, NOW - 2 * DAY), "Nov 3");
    assert_eq!(inbox_time(&time, NOW - 365 * DAY), "Nov 5, 2025");
}

#[test]
fn a_group_preview_says_who_and_you() {
    let mut row = dm(
        "dm-1",
        true,
        vec![person("ava", "Ava"), person("ben", "Ben")],
        Some(("ship it", NOW)),
        0,
    );
    assert_eq!(dm_preview_line(&row, Some("u-me")), "Ava: ship it");
    row.last_message = Some(DmPreview {
        author_id: "u-me".into(),
        text: "ship it".into(),
        sent_at_ms: NOW,
    });
    assert_eq!(dm_preview_line(&row, Some("u-me")), "You: ship it");
    row.last_message = None;
    assert_eq!(dm_preview_line(&row, None), "No messages yet");
}

#[test]
fn a_conversation_rows_name_carries_its_badge_and_presence() {
    let mut row = dm(
        "dm-1",
        false,
        vec![person("ava", "Ava")],
        Some(("see you", NOW)),
        2,
    );
    row.online = true;
    assert_eq!(
        dm_row_label(&row, None),
        "Ava, 2 new messages, online, see you"
    );
    row.idle = true;
    assert_eq!(
        dm_row_label(&row, None),
        "Ava, 2 new messages, idle, see you",
        "idle says idle, not online"
    );
    row.online = false;
    assert_eq!(
        dm_row_label(&row, None),
        "Ava, 2 new messages, offline, see you",
        "idle never outlives online"
    );
    assert_eq!(new_messages(1), "1 new message");
    assert_eq!(new_messages(3), "3 new messages");
}

#[test]
fn idle_maps_to_the_away_dot_and_only_when_online() {
    use crate::dms::face::presence_of;
    use crate::kit::Presence;
    assert_eq!(presence_of(true, false), Presence::Online);
    assert_eq!(presence_of(true, true), Presence::Away);
    assert_eq!(presence_of(false, false), Presence::Offline);
    assert_eq!(presence_of(false, true), Presence::Offline);
}

#[test]
fn only_a_live_dm_call_marks_a_conversation() {
    let view = |room, status| VoiceView {
        room,
        status,
        ..VoiceView::default()
    };
    let dm = || {
        Some(VoiceRoom::Dm {
            dm_group_id: "dm-1".into(),
        })
    };
    assert_eq!(
        dm_in_call(&view(dm(), VoiceStatus::Connected)),
        Some("dm-1".into())
    );
    assert_eq!(dm_in_call(&view(dm(), VoiceStatus::Disconnected)), None);
    let room = Some(VoiceRoom::Channel {
        channel_id: "dm-1".into(),
        community_id: None,
    });
    assert_eq!(dm_in_call(&view(room, VoiceStatus::Connected)), None);
}

#[test]
fn the_dock_and_the_tabs_share_one_sum() {
    assert_eq!(unread_total(5, 4), 9);
    assert_eq!(unread_total(u32::MAX, 4), u32::MAX, "never wraps");
    let dms = [dm("dm-1", false, vec![person("ava", "Ava")], None, 5)];
    assert_eq!(inbox_counts(&dms, 4).total, unread_total(5, 4));
    assert_eq!(badge_sum(&dms, 4), unread_total(5, 4));
}

#[test]
fn the_friends_row_names_its_pending_requests() {
    assert_eq!(friends_label(0), "Friends");
    assert_eq!(friends_label(1), "Friends, 1 pending request");
    assert_eq!(friends_label(3), "Friends, 3 pending requests");
}

#[test]
fn the_friends_row_says_how_many_are_online() {
    assert_eq!(friends_row_label(0, 0), "Friends");
    assert_eq!(friends_row_label(7, 0), "Friends, 7 online");
    assert_eq!(
        friends_row_label(7, 2),
        "Friends, 7 online, 2 pending requests"
    );
    assert_eq!(friends_row_label(0, 1), "Friends, 1 pending request");
}

fn inbox_rig(
    cx: &mut TestAppContext,
    friend_requests: u32,
    has_more: bool,
) -> Rig<InboxLeft, InboxLeftEvent> {
    rig(cx, 360., move |_, cx| {
        let mut left = InboxLeft::new(cx);
        left.dms = DmList {
            state: LoadState::Ready,
            rows: vec![
                dm(
                    "dm-1",
                    false,
                    vec![person("ava", "Ava")],
                    Some(("one", NOW)),
                    0,
                ),
                dm(
                    "dm-2",
                    false,
                    vec![person("ben", "Ben")],
                    Some(("two", NOW - 1000)),
                    0,
                ),
            ],
        };
        left.notifications = NotificationList {
            state: LoadState::Ready,
            rows: vec![notification(
                "n-1",
                NotificationKind::Mention,
                Some("ch-general"),
                NOW - 2000,
                false,
            )],
            unread_count: 1,
            has_more,
        };
        left.friend_requests = friend_requests;
        left
    })
}

fn row_focused(rig: &Rig<InboxLeft, InboxLeftEvent>, cx: &mut TestAppContext, id: &str) -> bool {
    let id = id.to_owned();
    rig.with(cx, move |_, window, _| {
        window.find(id).focused() == Some(true)
    })
}

#[gpui_kit::test]
fn down_moves_focus_to_the_next_row_and_the_list_is_one_tab_stop(cx: &mut TestAppContext) {
    let rig = inbox_rig(cx, 0, false);
    rig.with(cx, |_, window, _| window.activate_window());
    // Focus the first row as a click or Tab into the list would.
    rig.with(cx, |view, window, cx| {
        let first = view.read(cx).scroll.clone();
        drop(first);
        window.click("dm-row-dm-1", cx);
    });
    assert!(row_focused(&rig, cx, "dm-row-dm-1"));
    cx.simulate_keystrokes(rig.window, "down");
    rig.with(cx, |_, _, _| {});
    assert!(
        row_focused(&rig, cx, "dm-row-dm-2"),
        "Down moves to the next row"
    );
    cx.simulate_keystrokes(rig.window, "down");
    rig.with(cx, |_, _, _| {});
    assert!(
        row_focused(&rig, cx, "mention-row-n-1"),
        "a mention row takes arrows too"
    );
    // Tab from the first row leaves the list at once: the other rows are out of the Tab order, so
    // it lands on none of them.
    rig.with(cx, |_, window, cx| window.click("dm-row-dm-1", cx));
    assert!(row_focused(&rig, cx, "dm-row-dm-1"));
    rig.with(cx, |_, window, cx| window.focus_next(cx));
    for id in ["dm-row-dm-1", "dm-row-dm-2", "mention-row-n-1"] {
        assert!(!row_focused(&rig, cx, id), "{id} took the Tab");
    }
}

#[gpui_kit::test]
fn the_friends_row_opens_friends_and_load_more_asks_for_a_page(cx: &mut TestAppContext) {
    let rig = inbox_rig(cx, 2, true);
    assert!(rig.has(cx, "inbox-friends"));
    rig.click(cx, "inbox-friends");
    assert_eq!(rig.events(), [InboxLeftEvent::OpenFriends]);
    rig.clear();
    rig.click(cx, "inbox-more");
    assert_eq!(rig.events(), [InboxLeftEvent::LoadMore]);
    let rig = inbox_rig(cx, 0, false);
    assert!(rig.has(cx, "inbox-friends"), "there with no requests too");
    assert!(!rig.has(cx, "inbox-more"), "no more pages, no row");
}

fn empty_rig(
    cx: &mut TestAppContext,
    tab: InboxTab,
    has_more: bool,
) -> Rig<InboxLeft, InboxLeftEvent> {
    rig(cx, 360., move |_, cx| {
        let mut left = InboxLeft::new(cx);
        left.tab = tab;
        left.dms = DmList {
            state: LoadState::Ready,
            rows: Vec::new(),
        };
        left.notifications = NotificationList {
            state: LoadState::Ready,
            rows: Vec::new(),
            unread_count: 0,
            has_more,
        };
        left
    })
}

#[gpui_kit::test]
fn an_empty_all_or_mentions_tab_with_more_draws_load_more(cx: &mut TestAppContext) {
    for tab in [InboxTab::All, InboxTab::Mentions] {
        let rig = empty_rig(cx, tab, true);
        assert!(rig.has(cx, "inbox-more"), "{tab:?} has a Load more row");
        assert!(!rig.has(cx, "inbox-empty"), "{tab:?} shows no empty text");
        rig.click(cx, "inbox-more");
        assert_eq!(rig.events(), [InboxLeftEvent::LoadMore]);
    }
    let rig = empty_rig(cx, InboxTab::Messages, true);
    assert!(!rig.has(cx, "inbox-more"), "Messages has no older pages");
    assert!(rig.has(cx, "inbox-empty"));
    let rig = empty_rig(cx, InboxTab::Mentions, false);
    assert!(rig.has(cx, "inbox-empty"));
    assert!(!rig.has(cx, "inbox-more"));
}

#[gpui_kit::test]
fn mark_all_shows_with_mention_rows_and_follows_the_count(cx: &mut TestAppContext) {
    let count_only = rig(cx, 360., |_, cx| {
        let mut left = InboxLeft::new(cx);
        left.tab = InboxTab::Mentions;
        left.notifications = NotificationList {
            state: LoadState::Ready,
            rows: Vec::new(),
            unread_count: 0,
            has_more: false,
        };
        left.mention_count = 2;
        left
    });
    assert!(
        count_only.has(cx, "inbox-mark-all"),
        "shown by the count alone"
    );
    count_only.click(cx, "inbox-mark-all");
    assert_eq!(count_only.events(), [InboxLeftEvent::MarkAllRead]);

    let rows_only = rig(cx, 360., |_, cx| {
        let mut left = InboxLeft::new(cx);
        left.tab = InboxTab::Mentions;
        left.notifications = NotificationList {
            state: LoadState::Ready,
            rows: vec![notification(
                "n-1",
                NotificationKind::Mention,
                Some("ch-general"),
                NOW,
                true,
            )],
            unread_count: 0,
            has_more: false,
        };
        left.mention_count = 0;
        left
    });
    assert!(
        rows_only.has(cx, "inbox-mark-all"),
        "shown with a mention row"
    );
    rows_only.click(cx, "inbox-mark-all");
    assert!(
        rows_only.events().is_empty(),
        "disabled while the count is zero"
    );
}

#[gpui_kit::test]
fn a_mentions_dismiss_does_not_open_it_and_is_in_the_tab_order(cx: &mut TestAppContext) {
    let rig = inbox_rig(cx, 0, false);
    rig.click(cx, "mention-dismiss-n-1");
    assert_eq!(
        rig.events(),
        [InboxLeftEvent::DismissMention {
            notification_id: "n-1".into()
        }],
        "the X dismisses and does not open the mention"
    );

    rig.clear();
    rig.with(cx, |_, window, _| window.activate_window());
    let mut reached = false;
    for _ in 0..32 {
        rig.with(cx, |_, window, cx| window.focus_next(cx));
        if rig.with(cx, |_, window, _| {
            window.find("mention-dismiss-n-1").focused() == Some(true)
        }) {
            reached = true;
            break;
        }
    }
    assert!(reached, "the dismiss button takes Tab");
}

// ---------------------------------------------------------------------------------------------
// A group's members beside it

mod aside {
    use super::*;
    use semaphore_core::model::{DmPersonPresence, DmPresence, ErrorView};

    fn group() -> DmRow {
        dm(
            "g",
            true,
            vec![
                person("ava", "Ava"),
                person("ben", "Ben"),
                person("cleo", "Cleo"),
            ],
            None,
            0,
        )
    }

    fn me() -> UserView {
        person("me", "Me")
    }

    fn status(user: &str, online: bool, idle: bool) -> DmPersonPresence {
        DmPersonPresence {
            user_id: format!("u-{user}"),
            online,
            idle,
        }
    }

    fn ready(people: Vec<DmPersonPresence>) -> DmPresence {
        DmPresence {
            state: LoadState::Ready,
            people,
        }
    }

    fn names(groups: &super::super::MemberGroups) -> Vec<(String, Vec<String>)> {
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

    #[test]
    fn online_and_offline_people_are_grouped_by_name_with_me_in_them() {
        let presence = ready(vec![
            status("ava", false, false),
            status("ben", true, true),
            status("cleo", true, false),
        ]);
        let groups = group_members(&group(), Some(&me()), Some(&presence));
        assert_eq!(
            names(&groups),
            [
                (
                    "Online".to_owned(),
                    vec!["Ben".into(), "Cleo".into(), "Me".into()]
                ),
                ("Offline".to_owned(), vec!["Ava".into()]),
            ]
        );
        let idle: Vec<_> = groups
            .members()
            .filter(|m| m.idle)
            .map(|m| &*m.name)
            .collect();
        assert_eq!(idle, ["Ben"], "only an online, idle person shows idle");
        assert_eq!(groups.online(), 3);
    }

    #[test]
    fn when_everyone_else_is_offline_only_i_am_online() {
        let presence = ready(vec![]);
        let groups = group_members(&group(), Some(&me()), Some(&presence));
        assert_eq!(
            names(&groups),
            [
                ("Online".to_owned(), vec!["Me".into()]),
                (
                    "Offline".to_owned(),
                    vec!["Ava".into(), "Ben".into(), "Cleo".into()]
                ),
            ]
        );
    }

    #[test]
    fn without_me_signed_in_nobody_is_made_up() {
        let groups = group_members(&group(), None, Some(&ready(vec![])));
        assert_eq!(groups.members().count(), 3);
        assert_eq!(groups.online(), 0);
    }

    fn aside_rig(
        cx: &mut TestAppContext,
        presence: Option<DmPresence>,
    ) -> Rig<DmAside, DmAsideEvent> {
        rig(cx, 320., move |_, cx| {
            let mut aside = DmAside::new(cx);
            aside.presence = presence;
            aside.me = Some(me());
            aside.state = DmAsideState::Ready {
                row: Box::new(group()),
                profile: None,
            };
            aside
        })
    }

    #[gpui_kit::test]
    fn the_island_lists_people_by_presence_and_a_click_opens_the_profile(cx: &mut TestAppContext) {
        let rig = aside_rig(
            cx,
            Some(ready(vec![
                status("ava", true, false),
                status("cleo", false, false),
            ])),
        );
        for id in ["u-ava", "u-ben", "u-cleo", "u-me"] {
            assert!(rig.has(cx, &format!("member-row-{id}")), "{id}");
        }
        assert!(!rig.has(cx, "members-load"));
        rig.click(cx, "member-row-u-cleo");
        cx.run_until_parked();
        assert_eq!(
            rig.events(),
            [DmAsideEvent::OpenProfile {
                user_id: "u-cleo".into()
            }]
        );
    }

    #[gpui_kit::test]
    fn until_presence_has_loaded_nobody_is_listed_as_offline(cx: &mut TestAppContext) {
        for presence in [
            None,
            Some(DmPresence {
                state: LoadState::Loading,
                people: vec![],
            }),
        ] {
            let rig = aside_rig(cx, presence);
            for id in ["u-ava", "u-ben", "u-cleo", "u-me"] {
                assert!(!rig.has(cx, &format!("member-row-{id}")), "{id}");
            }
        }
    }

    #[gpui_kit::test]
    fn a_failed_presence_offers_try_again(cx: &mut TestAppContext) {
        let rig = aside_rig(
            cx,
            Some(DmPresence {
                state: LoadState::Failed {
                    error: ErrorView {
                        code: "NETWORK".into(),
                        message: "network unreachable".into(),
                        retryable: true,
                        retry_after_ms: None,
                    },
                },
                people: vec![],
            }),
        );
        assert!(!rig.has(cx, "member-row-u-ava"), "not everyone offline");
        rig.with(cx, |_, window, _| {
            use gpui_kit::test::TestQueryExt as _;
            assert!(window.try_find_by_label("Try again").is_some());
        });
    }

    #[gpui_kit::test]
    fn people_moving_between_groups_follow_set_presence(cx: &mut TestAppContext) {
        let rig = aside_rig(cx, Some(ready(vec![status("ava", true, false)])));
        rig.with(cx, |view, _, cx| {
            view.update(cx, |aside, cx| {
                aside.set_presence(Some(ready(vec![status("ava", false, false)])), cx)
            })
        });
        let offline = rig.with(cx, |view, _, cx| {
            let aside = view.read(cx);
            group_members(&group(), aside.me.as_ref(), aside.presence.as_ref())
        });
        assert_eq!(offline.online(), 1, "only me");
    }
}

#[gpui_kit::test]
fn the_row_of_the_call_you_are_in_says_so(cx: &mut TestAppContext) {
    let rig = inbox_rig(cx, 0, false);
    rig.with(cx, |inbox, _, cx| {
        inbox.update(cx, |inbox, cx| inbox.set_in_call(Some("dm-2".into()), cx))
    });
    rig.with(cx, |_, window, _| {
        let name = |id: &'static str| window.find(id).label().unwrap_or_default().to_owned();
        assert!(name("dm-row-dm-2").contains("you are in its call"));
        assert!(!name("dm-row-dm-1").contains("you are in its call"));
    });
}

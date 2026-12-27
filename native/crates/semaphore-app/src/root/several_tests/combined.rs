//! The one inbox, the one friends page, "New message" and the settings groups: each doing
//! reaches its own server and no other. Both servers hold the same ids.

use super::*;
use gpui_kit::Entity;
use gpui_kit::test::TestWindowExt as _;
use semaphore_core::model::MessageLink;
use semaphore_fake_server::Record;
use semaphore_fake_server::load_named;
use semaphore_ui::dms::CreateDmEvent;
use semaphore_ui::friends::{AddFriendEvent, FriendsEvent};
use semaphore_ui::settings::{PrivacyEvent, ServerPage, SettingsShellEvent, SettingsTab};
use semaphore_ui::shell::lounge::{InboxLeft, InboxLeftEvent, InboxServers, InboxTab};

const DISMISS: &str = "NotificationsController_dismissNotification";
const READ_ALL: &str = "NotificationsController_markAllAsRead";
const PAGE: &str = "NotificationsController_getNotifications";
const ACCEPT: &str = "FriendsController_acceptFriendRequest";
const SEND: &str = "FriendsController_sendFriendRequest";
const SEARCH: &str = "UserController_searchUsers";
const CREATE_DM: &str = "DirectMessagesController_createDmGroup";
const APPEARANCE: &str = "AppearanceSettingsController_updateSettings";

/// How often a server was asked for `operation`.
fn asked(server: &FakeServer, operation: &str) -> usize {
    server
        .requests()
        .iter()
        .filter(
            |record| matches!(record, Record::Http { operation: Some(o), .. } if *o == operation),
        )
        .count()
}

fn counts(two: &Two, operation: &str) -> (usize, usize) {
    (asked(&two.a, operation), asked(&two.b, operation))
}

fn list(root: &AppRoot, cx: &App) -> Option<Entity<InboxLeft>> {
    root.server_root.read(cx).inbox.inbox.clone()
}

fn combined(root: &AppRoot, cx: &App) -> Option<InboxServers> {
    list(root, cx)?.read(cx).servers().cloned()
}

/// The inbox open, with both servers' rows in it.
fn inbox_ready(cx: &mut TestAppContext, two: &Two) -> AppRig {
    let rig = both_ready(cx, two);
    let (a, b) = two.ids.clone();
    rig.root
        .update(cx, |root, cx| root.navigate(Route::DirectMessages, cx));
    until(cx, &rig, "both servers' rows", |root, cx| {
        combined(root, cx).is_some_and(|view| {
            [&a, &b].iter().all(|id| {
                view.merged.rows.iter().any(|row| row.server == **id)
                    && view
                        .merged
                        .rows
                        .iter()
                        .any(|row| row.server == **id && row.row.key().starts_with("mention:"))
            })
        })
    });
    rig
}

fn emit_inbox(cx: &mut TestAppContext, rig: &AppRig, event: InboxLeftEvent) {
    let list = rig
        .root
        .update(cx, |root, cx| list(root, cx).expect("the inbox"));
    list.update(cx, |_, cx| cx.emit(event));
    cx.run_until_parked();
}

fn on(server: &ServerId, event: InboxLeftEvent) -> InboxLeftEvent {
    InboxLeftEvent::On {
        server: server.clone(),
        event: Box::new(event),
    }
}

/// The first DM and the first mention of `id` in the combined list.
fn a_row(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) -> (String, String) {
    rig.root.update(cx, |root, cx| {
        let core = core_of(root, id, cx);
        (
            core.dm_list().rows[0].id.clone(),
            core.notifications().rows[0].id.clone(),
        )
    })
}

#[gpui_kit::test]
fn the_one_inbox_opens_marks_and_dismisses_on_the_rows_own_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = inbox_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (dm, mention) = a_row(cx, &rig, &b);

    emit_inbox(
        cx,
        &rig,
        on(
            &b,
            InboxLeftEvent::DismissMention {
                notification_id: mention,
            },
        ),
    );
    until(cx, &rig, "dismissed", |_, _| asked(&two.b, DISMISS) == 1);
    settle(cx, &rig);
    assert_eq!(counts(&two, DISMISS), (0, 1));
    rig.root
        .update(cx, |root, cx| assert_eq!(root.server_id(cx), a));

    let before = counts(&two, READ_ALL);
    emit_inbox(cx, &rig, InboxLeftEvent::MarkAllRead);
    until(cx, &rig, "read everywhere", |_, _| {
        counts(&two, READ_ALL) == (before.0 + 1, before.1 + 1)
    });

    let scroll_of = |cx: &mut TestAppContext| {
        rig.root
            .update(cx, |root, cx| combined(root, cx).map(|view| view.current))
    };
    assert_eq!(scroll_of(cx), Some(a.clone()));
    emit_inbox(
        cx,
        &rig,
        on(&b, InboxLeftEvent::OpenDm { dm_id: dm.clone() }),
    );
    until(cx, &rig, "the second server's conversation", |root, cx| {
        root.server_id(cx) == b
            && route(root, cx)
                == Route::DirectMessage {
                    dm_group_id: dm.clone(),
                }
            && combined(root, cx).is_some_and(|view| view.current == b)
    });
    rig.root.update(cx, |root, cx| {
        let view = combined(root, cx).expect("still the one inbox");
        assert!(view.merged.rows.iter().any(|row| row.server == a));
        assert_eq!(
            list(root, cx).expect("the list").read(cx).tab(),
            InboxTab::All
        );
    });
}

#[gpui_kit::test]
fn a_mention_opens_its_message_on_its_own_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = inbox_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (id, link): (String, MessageLink) = rig.root.update(cx, |root, cx| {
        let row = core_of(root, &b, cx)
            .notifications()
            .rows
            .into_iter()
            .find(|row| row.link.community_id.is_some())
            .expect("a channel mention");
        (row.id, row.link)
    });
    emit_inbox(
        cx,
        &rig,
        on(
            &b,
            InboxLeftEvent::OpenMention {
                notification_id: id,
                link: link.clone(),
                parent_message_id: None,
            },
        ),
    );
    until(cx, &rig, "its channel", |root, cx| {
        root.server_id(cx) == b && route(root, cx).community_id() == link.community_id.as_deref()
    });
    settle(cx, &rig);
    let read = "NotificationsController_markAsRead";
    assert_eq!(counts(&two, read), (0, 1));
    assert_ne!(a, b);
}

#[gpui_kit::test]
fn a_tabs_choice_and_the_badge_cover_both_servers(cx: &mut TestAppContext) {
    let two = two();
    let rig = inbox_ready(cx, &two);
    let (a, b) = two.ids.clone();
    emit_inbox(cx, &rig, InboxLeftEvent::Tab(InboxTab::Mentions));
    until(cx, &rig, "the mentions of both", |root, cx| {
        combined(root, cx).is_some_and(|view| {
            [&a, &b]
                .iter()
                .all(|id| view.merged.rows.iter().any(|row| row.server == **id))
                && view
                    .merged
                    .rows
                    .iter()
                    .all(|row| row.row.key().starts_with("mention:"))
        })
    });
    rig.root.update(cx, |root, cx| {
        let each: u32 = [&a, &b]
            .iter()
            .map(|id| core_of(root, id, cx).badge_count())
            .sum();
        assert!(each > 0);
        assert_eq!(root.combined_unread(cx).total, each);
    });
}

/// The showcase with more notifications than a page holds.
fn many_notifications() -> ScenarioSource {
    let mut json: serde_json::Value =
        serde_json::from_str(&load_named("showcase").expect("the showcase")).expect("JSON");
    let rows = json["notifications"].as_array_mut().expect("notifications");
    let one = rows[0].clone();
    for index in 0..80 {
        let mut row = one.clone();
        row["id"] = format!("old-{index}").into();
        row["createdAt"] = format!("2026-01-01T00:{:02}:{:02}.000Z", index / 60, index % 60).into();
        rows.push(row);
    }
    ScenarioSource::Json(json.to_string())
}

#[gpui_kit::test]
fn load_more_reads_a_page_only_from_the_server_that_has_one(cx: &mut TestAppContext) {
    let two = two_of(
        ScenarioSource::Named("showcase"),
        ScenarioSource::Second(Box::new(many_notifications())),
    );
    let rig = inbox_ready(cx, &two);
    let (_, b) = two.ids.clone();
    until(cx, &rig, "one has more", |root, cx| {
        combined(root, cx).is_some_and(|view| view.merged.load_more == [b.clone()])
    });
    settle(cx, &rig);
    let before = counts(&two, PAGE);
    emit_inbox(cx, &rig, InboxLeftEvent::LoadMore);
    until(cx, &rig, "the page", |root, cx| {
        combined(root, cx).is_some_and(|view| view.merged.load_more.is_empty())
    });
    assert_eq!(counts(&two, PAGE), (before.0, before.1 + 1));
}

fn friends_ready(cx: &mut TestAppContext, two: &Two) -> AppRig {
    let rig = both_ready(cx, two);
    let (a, b) = two.ids.clone();
    rig.root
        .update(cx, |root, cx| root.navigate(Route::Friends, cx));
    until(cx, &rig, "both servers' friends", |root, cx| {
        root.u9.friends_panel().is_some_and(|panel| {
            let panel = panel.read(cx);
            [&a, &b].iter().all(|id| {
                panel.server(id).is_some_and(|server| {
                    server.friends.view.state == LoadState::Ready
                        && !server.friends.view.incoming.is_empty()
                })
            })
        })
    });
    rig
}

fn emit_friends(cx: &mut TestAppContext, rig: &AppRig, server: &ServerId, event: FriendsEvent) {
    let panel = rig
        .root
        .update(cx, |root, _| root.u9.friends_panel().expect("the page"));
    let event = FriendsEvent::On {
        server: server.clone(),
        event: Box::new(event),
    };
    panel.update(cx, |_, cx| cx.emit(event));
    cx.run_until_parked();
}

fn incoming(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) -> String {
    rig.root.update(cx, |root, cx| {
        core_of(root, id, cx).friends().incoming[0]
            .friendship_id
            .clone()
    })
}

#[gpui_kit::test]
fn a_friend_request_is_answered_and_sent_on_its_own_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = friends_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let friendship_id = incoming(cx, &rig, &b);
    emit_friends(cx, &rig, &b, FriendsEvent::Accept { friendship_id });
    until(cx, &rig, "accepted", |_, _| asked(&two.b, ACCEPT) == 1);
    emit_friends(
        cx,
        &rig,
        &b,
        FriendsEvent::Add(AddFriendEvent::Search { query: "a".into() }),
    );
    until(cx, &rig, "searched", |_, _| asked(&two.b, SEARCH) == 1);
    emit_friends(
        cx,
        &rig,
        &b,
        FriendsEvent::Add(AddFriendEvent::Send {
            user_id: "u-nobody".into(),
        }),
    );
    until(cx, &rig, "sent", |_, _| asked(&two.b, SEND) == 1);
    settle(cx, &rig);
    assert_eq!(counts(&two, ACCEPT), (0, 1));
    assert_eq!(counts(&two, SEARCH), (0, 1));
    assert_eq!(counts(&two, SEND), (0, 1));
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_id(cx), a, "answering stays where it was");
        assert_eq!(route(root, cx), Route::Friends);
    });
}

#[gpui_kit::test]
fn messaging_a_friend_opens_the_conversation_on_their_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = friends_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let user_id = rig.root.update(cx, |root, cx| {
        core_of(root, &b, cx).friends().friends[0].user.id.clone()
    });
    emit_friends(cx, &rig, &b, FriendsEvent::Message { user_id });
    until(cx, &rig, "their server's DM", |root, cx| {
        root.server_id(cx) == b
            && root.shell.is_some()
            && matches!(route(root, cx), Route::DirectMessage { .. })
    });
    assert_eq!(counts(&two, CREATE_DM), (0, 1));
}

fn new_message(
    cx: &mut TestAppContext,
    rig: &AppRig,
) -> (ServerId, Entity<semaphore_ui::dms::CreateDmDialog>) {
    rig.root.update(cx, |root, _| {
        let new = root.several.new_message.as_ref().expect("the dialog");
        (new.server.clone(), new.dialog.clone())
    })
}

#[gpui_kit::test]
fn a_new_message_starts_on_the_chosen_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = inbox_ready(cx, &two);
    let (a, b) = two.ids.clone();
    emit_inbox(cx, &rig, InboxLeftEvent::NewMessage);
    let (server, dialog) = new_message(cx, &rig);
    assert_eq!(server, a, "the one on screen first");
    let chosen = CreateDmEvent::Server(b.clone());
    dialog.update(cx, |_, cx| cx.emit(chosen));
    cx.run_until_parked();
    let (server, second) = new_message(cx, &rig);
    assert_eq!(server, b);
    assert_ne!(dialog, second, "nothing typed carries over");
    second.update(cx, |_, cx| {
        cx.emit(CreateDmEvent::Search { query: "a".into() })
    });
    until(cx, &rig, "searched", |_, _| asked(&two.b, SEARCH) == 1);
    let user_id = rig.root.update(cx, |root, cx| {
        core_of(root, &b, cx).friends().friends[0].user.id.clone()
    });
    second.update(cx, |_, cx| {
        cx.emit(CreateDmEvent::Create {
            user_ids: vec![user_id],
            name: None,
        })
    });
    until(cx, &rig, "the conversation", |root, cx| {
        root.server_id(cx) == b
            && root.several.new_message.is_none()
            && matches!(route(root, cx), Route::DirectMessage { .. })
    });
    assert_eq!(counts(&two, SEARCH), (0, 1));
    assert_eq!(counts(&two, CREATE_DM), (0, 1));
}

fn settings(
    cx: &mut TestAppContext,
    rig: &AppRig,
) -> Entity<semaphore_ui::settings::SettingsScreen> {
    rig.root
        .update(cx, |root, _| root.account_settings().expect("settings"))
}

#[gpui_kit::test]
fn each_servers_settings_page_acts_on_its_own_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    rig.root.update(cx, |root, cx| {
        root.open_settings(SettingsTab::Notifications, cx)
    });
    until(cx, &rig, "the groups", |root, cx| {
        root.account_settings().is_some_and(|screen| {
            screen.read(cx).servers().is_some_and(|all| {
                all.current == a
                    && all.servers.len() == 2
                    && all.servers.iter().all(|s| s.signed_in)
            })
        })
    });
    let screen = settings(cx, &rig);
    let server = b.clone();
    screen.update(cx, |_, cx| {
        cx.emit(SettingsShellEvent::OpenServer {
            server,
            page: ServerPage::Tab(SettingsTab::Privacy),
        })
    });
    until(cx, &rig, "the second server's privacy", |root, cx| {
        root.server_id(cx) == b
            && route(root, cx)
                == Route::Settings {
                    tab: SettingsTab::Privacy,
                }
    });
    let screen = settings(cx, &rig);
    screen.update(cx, |screen, _| {
        assert_eq!(screen.tab(), SettingsTab::Privacy)
    });
    let before = counts(&two, APPEARANCE);
    let privacy = screen.update(cx, |screen, _| screen.privacy());
    privacy.update(cx, |_, cx| {
        cx.emit(PrivacyEvent::SetLoadRemoteContent(false))
    });
    until(cx, &rig, "saved", |_, _| {
        asked(&two.b, APPEARANCE) > before.1
    });
    settle(cx, &rig);
    assert_eq!(asked(&two.a, APPEARANCE), before.0);

    // The Appearance page, under "This app", is the first server's wherever the screen is.
    let before = counts(&two, APPEARANCE);
    let appearance = screen.update(cx, |screen, _| screen.appearance());
    appearance.update(cx, |_, cx| {
        cx.emit(semaphore_ui::settings::AppearanceEvent::Update(
            semaphore_core::model::AppearancePatch {
                load_remote_content: Some(true),
                ..Default::default()
            },
        ))
    });
    until(cx, &rig, "saved on the first", |_, _| {
        asked(&two.a, APPEARANCE) > before.0
    });
    settle(cx, &rig);
    assert_eq!(asked(&two.b, APPEARANCE), before.1);
}

#[gpui_kit::test]
fn what_was_started_on_a_server_that_signed_out_does_nothing_elsewhere(cx: &mut TestAppContext) {
    let two = two();
    let rig = inbox_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (dm, mention) = a_row(cx, &rig, &b);
    until(cx, &rig, "the friends", |root, cx| {
        core_of(root, &a, cx).friends().friends.len() >= 2
    });
    // The dialog is open on the server that then goes.
    emit_inbox(cx, &rig, InboxLeftEvent::NewMessage);
    let (_, dialog) = new_message(cx, &rig);
    let server = b.clone();
    dialog.update(cx, |_, cx| cx.emit(CreateDmEvent::Server(server)));
    cx.run_until_parked();
    let (_, dialog) = new_message(cx, &rig);
    let other = rig.root.update(cx, |root, cx| core_of(root, &b, cx));
    let operations = [
        DISMISS,
        ACCEPT,
        CREATE_DM,
        SEARCH,
        "NotificationsController_markAsRead",
    ];
    let before: Vec<_> = operations.iter().map(|o| counts(&two, o)).collect();
    two.net.block_on(other.sign_out()).expect("signed out");
    // Two people: always a new group, never a conversation already held.
    let user_ids: Vec<String> = rig.root.update(cx, |root, cx| {
        let friends = core_of(root, &a, cx).friends().friends;
        friends
            .iter()
            .take(2)
            .map(|row| row.user.id.clone())
            .collect()
    });
    assert_eq!(user_ids.len(), 2);
    // Pressed before the dialog has heard of it.
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            let create = CreateDmEvent::Create {
                user_ids,
                name: None,
            };
            root.on_new_message(&dialog, &create, window, cx)
        })
    })
    .expect("window");
    until(cx, &rig, "its dialog gone", |root, _| {
        root.several.new_message.is_none()
    });
    let route_before = rig.root.update(cx, |root, cx| route(root, cx));

    emit_inbox(cx, &rig, on(&b, InboxLeftEvent::OpenDm { dm_id: dm }));
    emit_inbox(
        cx,
        &rig,
        on(
            &b,
            InboxLeftEvent::DismissMention {
                notification_id: mention,
            },
        ),
    );
    settle(cx, &rig);
    let after: Vec<_> = operations.iter().map(|o| counts(&two, o)).collect();
    assert_eq!(before, after);
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_id(cx), a);
        assert_eq!(route(root, cx), route_before);
        let view = combined(root, cx).expect("the inbox");
        assert!(view.merged.rows.iter().all(|row| row.server == a));
        assert_eq!(view.merged.notice.as_deref(), Some("Signed out of Beta."));
    });
}

#[gpui_kit::test]
fn a_friend_request_of_a_signed_out_server_is_not_answered_anywhere(cx: &mut TestAppContext) {
    let two = two();
    let rig = friends_ready(cx, &two);
    let (a, b) = two.ids.clone();
    // Both hold the same ids: one that fell through to another server would be taken there.
    let friendship_id = incoming(cx, &rig, &b);
    let other = rig.root.update(cx, |root, cx| core_of(root, &b, cx));
    two.net.block_on(other.sign_out()).expect("signed out");
    settle(cx, &rig);
    let before = counts(&two, ACCEPT);
    emit_friends(
        cx,
        &rig,
        &b,
        FriendsEvent::Accept {
            friendship_id: friendship_id.clone(),
        },
    );
    settle(cx, &rig);
    assert_eq!(counts(&two, ACCEPT), before);
    // The page is heard: the same answer for a signed-in server goes out.
    emit_friends(cx, &rig, &a, FriendsEvent::Accept { friendship_id });
    until(cx, &rig, "accepted", |_, _| {
        asked(&two.a, ACCEPT) == before.0 + 1
    });
}

/// The showcase with a mention older than anything else.
fn one_very_old() -> ScenarioSource {
    let mut json: serde_json::Value =
        serde_json::from_str(&load_named("showcase").expect("the showcase")).expect("JSON");
    let rows = json["notifications"].as_array_mut().expect("notifications");
    let mut row = rows
        .iter()
        .find(|row| row["type"] == "USER_MENTION")
        .expect("a mention")
        .clone();
    row["id"] = "ancient".into();
    row["createdAt"] = "2025-12-01T00:00:00.000Z".into();
    rows.push(row);
    ScenarioSource::Json(json.to_string())
}

/// The list's oldest row is no older than what `b`, with more to load, has loaded.
fn stops_at(cx: &mut TestAppContext, rig: &AppRig, b: &ServerId, when: &str) {
    rig.root.update(cx, |root, cx| {
        let view = combined(root, cx).expect("the inbox");
        let floor = core_of(root, b, cx)
            .notifications()
            .rows
            .iter()
            .map(|row| row.created_at_ms)
            .min();
        let last = view.merged.rows.last().map(|row| row.row.at_ms());
        assert!(
            floor.is_some() && last >= floor,
            "{when}: {last:?} {floor:?}"
        );
    });
}

#[gpui_kit::test]
fn the_list_stops_where_a_server_has_more_however_its_pages_came_in(cx: &mut TestAppContext) {
    let two = two_of(
        one_very_old(),
        ScenarioSource::Second(Box::new(many_notifications())),
    );
    // The second server's first page is late.
    two.b.hold_responses(PAGE, Some(Duration::from_secs(3)));
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    rig.root
        .update(cx, |root, cx| root.navigate(Route::DirectMessages, cx));
    until(cx, &rig, "the first server's rows", |root, cx| {
        combined(root, cx).is_some_and(|view| view.merged.rows.iter().any(|r| r.server == a))
    });
    settle(cx, &rig);
    until(cx, &rig, "one has more", |root, cx| {
        combined(root, cx).is_some_and(|view| view.merged.load_more == [b.clone()])
    });
    settle(cx, &rig);
    stops_at(cx, &rig, &b, "after a late first page");
    // A list that had gone further down starts from the top when opened from the dock.
    rig.root.update(cx, |root, cx| {
        root.several.inbox.shown_to = Some(0);
        root.inbox_opened(cx);
    });
    stops_at(cx, &rig, &b, "opened again");
}

#[gpui_kit::test]
fn new_messages_faces_come_from_the_chosen_server(cx: &mut TestAppContext) {
    let b_data = load_named("showcase")
        .expect("the showcase")
        .replace("sc-avatar-u-priya", "file-only-on-b");
    let two = two_of(
        ScenarioSource::Named("showcase"),
        ScenarioSource::Second(Box::new(ScenarioSource::Json(b_data))),
    );
    let rig = friends_ready(cx, &two);
    let b = two.ids.1.clone();
    // From the friends page, where nothing else draws the second server's DMs.
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.open_new_message(window, cx))
    })
    .expect("window");
    let (_, dialog) = new_message(cx, &rig);
    dialog.update(cx, |_, cx| cx.emit(CreateDmEvent::Server(b.clone())));
    cx.run_until_parked();
    let (server, dialog) = new_message(cx, &rig);
    assert_eq!(server, b);
    frame(cx, &rig);
    cx.update_window(rig.window, |_, window, cx| {
        dialog.update(cx, |dialog, cx| dialog.focus_field(window, cx));
        window.render_frame(cx);
        window.input("pri", cx);
    })
    .expect("window");
    cx.executor().advance_clock(Duration::from_secs(1));
    until(cx, &rig, "searched", |_, _| asked(&two.b, SEARCH) >= 1);
    settle(cx, &rig);
    let wanted = |server: &FakeServer| {
        server
            .requests()
            .iter()
            .filter(|record| {
                matches!(record, Record::Http { path, .. } if path.contains("file-only-on-b"))
            })
            .count()
    };
    assert!(wanted(&two.b) > 0, "the face was asked for");
    assert_eq!(wanted(&two.a), 0);
}

#[gpui_kit::test]
fn colors_follow_when_the_first_server_signs_out(cx: &mut TestAppContext) {
    use semaphore_core::model::{AppearancePatch, ThemeMode};
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let first = rig.root.update(cx, |root, cx| core_of(root, &a, cx));
    two.net
        .block_on(first.update_appearance(AppearancePatch {
            mode: Some(ThemeMode::Light),
            match_system: Some(false),
            ..Default::default()
        }))
        .expect("saved");
    settle(cx, &rig);
    show(cx, &rig, &b);
    settle(cx, &rig);
    let drawn = |root: &AppRoot, cx: &App| {
        let look = core_of(root, &root.look_server(cx), cx).appearance();
        let wanted = semaphore_ui::settings::theme_input(
            &look.appearance,
            semaphore_ui::theme::system_mode(cx),
        );
        (
            wanted.name(),
            cx.global::<semaphore_ui::theme::Sem>().input.name(),
        )
    };
    let (wanted, shown) = rig.root.update(cx, |root, cx| drawn(root, cx));
    assert_eq!(wanted, shown);
    two.net.block_on(first.sign_out()).expect("signed out");
    settle(cx, &rig);
    rig.root
        .update(cx, |root, cx| assert_eq!(root.look_server(cx), b));
    let (wanted, shown) = rig.root.update(cx, |root, cx| drawn(root, cx));
    assert_eq!(wanted, shown);
}

#[gpui_kit::test]
fn the_inboxs_own_new_message_button_asks_which_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = inbox_ready(cx, &two);
    frame(cx, &rig);
    cx.update_window(rig.window, |_, window, cx| {
        window.click("inbox-home-new", cx)
    })
    .expect("window");
    cx.run_until_parked();
    rig.root
        .update(cx, |root, _| assert!(root.several.new_message.is_some()));
}

#[gpui_kit::test]
fn settings_opened_on_another_server_shows_this_devices_language_and_zoom(cx: &mut TestAppContext) {
    use semaphore_ui::settings::LanguageEvent;
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let open = |cx: &mut TestAppContext, id: &ServerId| {
        let id = id.clone();
        cx.update_window(rig.window, |_, window, cx| {
            rig.root.update(cx, |root, cx| {
                let page = ServerPage::Tab(SettingsTab::Privacy);
                root.open_server_settings(&id, page, window, cx)
            })
        })
        .expect("window");
        cx.run_until_parked();
    };
    let shown = |cx: &mut TestAppContext| {
        let screen = settings(cx, &rig);
        screen.update(cx, |screen, cx| {
            let language = screen.language().read(cx).state().clone();
            let zoom = screen.appearance().read(cx).shown_zoom(cx);
            (language, zoom)
        })
    };
    // Both servers' screens are open on Settings.
    open(cx, &b);
    open(cx, &a);
    let (mut language, _) = shown(cx);
    language.check_spelling = !language.check_spelling;
    let tab = settings(cx, &rig).update(cx, |screen, _| screen.language());
    let changed = language.clone();
    tab.update(cx, |_, cx| cx.emit(LanguageEvent::Changed(changed)));
    cx.run_until_parked();
    cx.update_window(rig.window, |_, _, cx| {
        rig.root.update(cx, |root, cx| root.set_zoom(150, cx))
    })
    .expect("window");
    cx.run_until_parked();
    open(cx, &b);
    assert_eq!(shown(cx), (language, Some("150%".into())));
}

#[gpui_kit::test]
fn a_server_too_old_says_so_and_leads_to_its_own_message(cx: &mut TestAppContext) {
    let two = two();
    two.b.set_old_server(true);
    let rig = launch(cx, &two);
    let (a, b) = two.ids.clone();
    until(cx, &rig, "too old", |root, cx| {
        root.servers_view(cx).is_some_and(|view| {
            view.groups
                .iter()
                .any(|group| group.server == b && group.state.as_deref() == Some("Needs an update"))
        })
    });
    rig.root
        .update(cx, |root, cx| root.navigate(Route::DirectMessages, cx));
    until(cx, &rig, "the notice", |root, cx| {
        combined(root, cx)
            .is_some_and(|view| view.merged.notice.as_deref() == Some("Beta needs an update."))
    });
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.open_server_settings(&b, ServerPage::SignIn, window, cx)
        })
    })
    .expect("window");
    until(cx, &rig, "its own message", |root, cx| {
        root.server_id(cx) == b && matches!(root.restore, crate::root::Restore::TooOld { .. })
    });
    assert_ne!(a, b);
}

#[gpui_kit::test]
fn the_tray_is_given_the_count_after_a_mention_and_after_signing_out(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    settle(cx, &rig);
    let each = |cx: &mut TestAppContext, id: &ServerId| {
        rig.root
            .update(cx, |root, cx| core_of(root, id, cx).badge_count())
    };
    let given = |cx: &mut TestAppContext| {
        rig.root.update(cx, |root, _| {
            root.several.built.badges.borrow().last().copied()
        })
    };
    let (on_a, on_b) = (each(cx, &a), each(cx, &b));
    assert_eq!(given(cx), Some(on_a + on_b));
    let me = rig
        .root
        .update(cx, |root, cx| match core_of(root, &b, cx).session() {
            semaphore_core::model::SessionState::SignedIn { me } => me.id,
            other => panic!("{other:?}"),
        });
    let core = rig.root.update(cx, |root, cx| core_of(root, &b, cx));
    let (community, channel) = voice_channel(cx, &rig, &core);
    let seen = rig
        .root
        .update(cx, |root, _| root.several.built.badges.borrow().len());
    // The count's own read is held back, so that what the event says is what is counted.
    two.b.hold_responses(
        "NotificationsController_getUnreadCount",
        Some(Duration::from_secs(5)),
    );
    two.net.block_on(two.b.emit_to_user(
        &me,
        "newNotification",
        serde_json::json!({
            "notificationId": "n-new",
            "type": "USER_MENTION",
            "authorId": "u-priya",
            "communityId": community,
            "channelId": channel,
            "createdAt": "2026-12-26T00:00:00.000Z",
            "read": false,
        }),
    ));
    settle(cx, &rig);
    until(cx, &rig, "one more", |root, _| {
        root.several.built.badges.borrow()[seen..].last() == Some(&(on_a + on_b + 1))
    });
    let other = rig.root.update(cx, |root, cx| core_of(root, &b, cx));
    two.net.block_on(other.sign_out()).expect("signed out");
    until(cx, &rig, "only the first's", |root, _| {
        root.several.built.badges.borrow().last() == Some(&on_a)
    });
}

#[gpui_kit::test]
fn a_burst_of_events_builds_once_a_frame_and_only_what_is_on_screen(cx: &mut TestAppContext) {
    use semaphore_core::CoreEvent;
    use semaphore_core::model::ViewKey;
    let two = two();
    let rig = inbox_ready(cx, &two);
    let b = two.ids.1.clone();
    settle(cx, &rig);
    let burst = |cx: &mut TestAppContext| {
        rig.root.update(cx, |root, cx| {
            let views = || {
                [
                    ViewKey::Badge,
                    ViewKey::Communities,
                    ViewKey::DirectMessages,
                    ViewKey::Notifications,
                ]
            };
            for view in (0..5).flat_map(|_| views()) {
                root.on_server_core(&b, &CoreEvent::ViewChanged { view }, cx);
            }
        });
        cx.run_until_parked();
    };
    let built = |cx: &mut TestAppContext| {
        rig.root.update(cx, |root, _| {
            (root.several.built.servers, root.several.built.inbox)
        })
    };
    frame(cx, &rig);
    let before = built(cx);
    burst(cx);
    assert_eq!(built(cx), before, "nothing before the frame");
    frame(cx, &rig);
    assert_eq!(built(cx), (before.0 + 1, before.1 + 1));
    // Away from the inbox: its list is left alone, and built fresh when opened.
    rig.root
        .update(cx, |root, cx| root.navigate(Route::Friends, cx));
    cx.run_until_parked();
    frame(cx, &rig);
    let away = built(cx);
    burst(cx);
    frame(cx, &rig);
    assert_eq!(built(cx), (away.0 + 1, away.1));
    rig.root.update(cx, |root, cx| root.inbox_opened(cx));
    rig.root
        .update(cx, |root, cx| root.navigate(Route::DirectMessages, cx));
    cx.run_until_parked();
    frame(cx, &rig);
    assert!(built(cx).1 > away.1);
}

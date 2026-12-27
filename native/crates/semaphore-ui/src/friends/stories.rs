//! The Friends page stories, in the shell's centre island beside the inbox (or filling a phone):
//! every tab with its rows and its empty state, the search, the More menu and the Block confirm,
//! and Add friend with each match's state.

use super::{AddOutcome, FriendsPanel, FriendsServer, FriendsTab};
use crate::dms::picker::Found;
use crate::dms::stories::{DAY, HOUR, failed, long_user, person};
use crate::kit::ServerMark;
use crate::messages::fixture::NOW_MS;
use crate::nav::Route;
use crate::panel::PanelClock;
use crate::shell::stories_impl::{Options, shell_view};
use crate::shell::{ContentProps, RouteSidebarProps};
use crate::stories::{Story, StoryEnv, story_servers};
use gpui_kit::*;
use semaphore_core::model::{
    BlockedRow, ErrorView, FriendRequestRow, FriendRow, FriendsView, LoadState, UserView,
};
use semaphore_core::servers::merge::{ServerFriends, ServerState, ServerStatus};
use std::rc::Rc;

const INSTANCE: &str = "moss.social";
const MINUTE: i64 = 60 * 1000;

fn friend(user: UserView, online: bool, status: Option<&str>, seen_ago: Option<i64>) -> FriendRow {
    FriendRow {
        friendship_id: format!("f-{}", user.id),
        user,
        online,
        idle: false,
        status: status.map(str::to_owned),
        last_seen_ms: seen_ago.map(|ago| NOW_MS - ago),
        busy: false,
    }
}

/// The same people with four of the online ones idle: two with status text, two without.
fn idle_view() -> FriendsView {
    let mut view = page_view();
    for friend in &mut view.friends {
        friend.idle = friend.online
            && matches!(
                friend.user.id.as_str(),
                "u-aiko" | "u-chloe" | "u-kwame" | "u-priya"
            );
    }
    view
}

fn request(user: UserView, ago: i64) -> FriendRequestRow {
    FriendRequestRow {
        friendship_id: format!("r-{}", user.id),
        user,
        sent_at_ms: NOW_MS - ago,
        busy: false,
    }
}

/// The mock-up's people: six online (one with no status), two offline, two requests each way.
fn page_view() -> FriendsView {
    FriendsView {
        state: LoadState::Ready,
        friends: vec![
            friend(person("aiko", "aiko", None), true, None, None),
            friend(
                person("chloe", "chlo", None),
                true,
                Some("painting minis"),
                None,
            ),
            friend(
                person("marcus", "dropbear", None),
                true,
                Some("back at 9"),
                None,
            ),
            friend(
                person("grace", "gracie", None),
                true,
                Some("work tomorrow"),
                None,
            ),
            friend(person("kwame", "kwam3", None), true, None, None),
            friend(
                person("priya", "pri", None),
                true,
                Some("downloading 40gb update"),
                None,
            ),
            friend(
                person("mira", "mira", Some("Mira Okafor")),
                false,
                Some("heads down till 6"),
                Some(2 * HOUR),
            ),
            friend(person("noah", "noahbody", None), false, None, Some(3 * DAY)),
        ],
        incoming: vec![
            request(person("tomas", "tomatillo", None), 2 * HOUR),
            request(person("samira", "Samira", None), DAY + HOUR),
        ],
        outgoing: vec![
            request(person("lowpoly", "lowpoly", None), 3 * DAY),
            request(person("beanz", "beanz", None), 5 * DAY),
        ],
        blocked: vec![
            BlockedRow {
                user: person("troll", "troll_account", None),
                busy: false,
            },
            BlockedRow {
                user: person("spam", "spammy", Some("Totally Real Giveaways")),
                busy: true,
            },
        ],
    }
}

fn long_view() -> FriendsView {
    let mut view = page_view();
    let many: Vec<FriendRow> = (0..14)
        .map(|index| FriendRow {
            busy: index == 4,
            ..friend(
                person(
                    &format!("many{index}"),
                    &format!("someone_with_a_long_username_{index}"),
                    Some(&format!(
                        "A Friend With An Unreasonably Long Display Name {index}"
                    )),
                ),
                index % 3 != 0,
                Some("a status line that goes on and on well past the width of any row it is in"),
                Some(index * 7 * MINUTE),
            )
        })
        .collect();
    view.friends.splice(0..0, many);
    view.friends
        .push(friend(long_user(), false, None, Some(40 * DAY)));
    view.incoming.push(FriendRequestRow {
        busy: true,
        ..request(long_user(), 30 * DAY)
    });
    view
}

fn ready() -> FriendsView {
    FriendsView {
        state: LoadState::Ready,
        ..FriendsView::default()
    }
}

type Setup = Box<dyn FnOnce(&mut FriendsPanel, &mut Window, &mut Context<FriendsPanel>)>;

/// The friends page in the shell's centre island, with the dock and the inbox's left island, as
/// the app draws `/friends`. `setup` runs on the panel once it has its view and tab.
fn page(
    view: FriendsView,
    tab: FriendsTab,
    setup: Option<Setup>,
    env: &StoryEnv,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let panel = cx.new(|cx| {
        let mut panel = FriendsPanel::new(cx);
        panel.set_clock(PanelClock::fixed(NOW_MS), cx);
        panel.set_time(crate::messages::TimeFormat::fixed(NOW_MS), cx);
        panel.set_instance(INSTANCE, cx);
        panel.set_view(view, cx);
        panel.set_tab(tab, cx);
        panel
    });
    if let Some(setup) = setup {
        panel.update(cx, |panel, cx| setup(panel, window, cx));
    }
    let content = panel.clone();
    shell_view(
        env,
        Options {
            route: Some(Route::Friends),
            content: Some(Rc::new(
                move |_: &ContentProps, _: &mut Window, _: &mut App| {
                    content.clone().into_any_element()
                },
            )),
            phone_content: true,
            route_sidebar: Some(Rc::new(
                |_: &RouteSidebarProps, _: &mut Window, _cx: &mut App| {
                    Some(
                        crate::kit::text(crate::kit::Variant::H6, "Inbox")
                            .p(crate::kit::spacing(2.))
                            .into_any_element(),
                    )
                },
            )),
            ..Options::default()
        },
        window,
        cx,
    )
}

/// Add friend open, with `query` searched and `found` under it.
fn adding(
    view: FriendsView,
    query: &'static str,
    found: Found,
    outcomes: Vec<(&'static str, AddOutcome)>,
    env: &StoryEnv,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    page(
        view,
        FriendsTab::Online,
        Some(Box::new(move |panel, window, cx| {
            panel.open_add(window, cx);
            let form = panel.add_form(window, cx);
            form.update(cx, |form, cx| {
                form.preset(query, found, window, cx);
                for (user_id, outcome) in outcomes {
                    form.set_outcome(user_id, outcome, cx);
                }
            });
        })),
        env,
        window,
        cx,
    )
}

/// Five matches for "tom": one who asked first, one already asked, three to ask.
fn tom_matches() -> Found {
    Found::Ready(vec![
        person("tomas", "tomatillo", None),
        person("tombraider", "tomb.raider", None),
        person("tommyk", "tommy_k", None),
        person("tomoko", "tomoko", None),
        person("atomic", "atomic.ash", None),
    ])
}

fn tom_view() -> FriendsView {
    let mut view = page_view();
    view.outgoing
        .insert(0, request(person("tommyk", "tommy_k", None), 10 * MINUTE));
    view
}

/// How the last server of a story differs from what its state says.
#[derive(Clone, Copy, PartialEq)]
enum Last {
    Same,
    /// Its friends are still on their way.
    Loading,
    /// Its friends didn't load.
    Failed,
}

/// The page over several servers: each with the same friends, but one signed out or too old
/// (cleared), and the last as `last` says. Without `people`, nobody has any.
#[allow(clippy::too_many_arguments)]
fn servers_page(
    states: &[ServerState],
    long: bool,
    last_server: Last,
    people: bool,
    tab: FriendsTab,
    env: &StoryEnv,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let known = story_servers(states, long);
    let last = known.len() - 1;
    let current = known[0].0.id.clone();
    let servers = story_friends(known, last, last_server, people);
    page(
        ready(),
        tab,
        Some(Box::new(move |panel, _, cx| {
            panel.set_servers(servers, current, LoadState::Ready, cx)
        })),
        env,
        window,
        cx,
    )
}

fn story_friends(
    known: Vec<(ServerStatus, ServerMark)>,
    last: usize,
    last_server: Last,
    people: bool,
) -> Vec<FriendsServer> {
    known
        .into_iter()
        .enumerate()
        .map(|(index, (status, mark))| {
            let signed_out = matches!(status.state, ServerState::SignedOut | ServerState::TooOld);
            let view = if last_server == Last::Failed && index == last {
                FriendsView {
                    state: failed(),
                    ..FriendsView::default()
                }
            } else if last_server == Last::Loading && index == last || signed_out {
                FriendsView::default()
            } else if people {
                page_view()
            } else {
                ready()
            };
            FriendsServer {
                instance: format!("{}.example", index + 1),
                username: (!signed_out).then(|| "alexk".to_owned()),
                me: (!signed_out).then(|| "u-me".to_owned()),
                friends: ServerFriends {
                    server: status,
                    view,
                },
                mark,
            }
        })
        .collect()
}

const ON: ServerState = ServerState::Online;

macro_rules! servers_story {
    ($name:literal, $states:expr, $long:expr, $loading:expr, $people:expr, $tab:expr) => {
        Story::new($name, |env, window, cx| {
            servers_page($states, $long, $loading, $people, $tab, env, window, cx)
        })
    };
}

pub fn stories() -> Vec<Story> {
    vec![
        servers_story!(
            "friends-page-servers-two",
            &[ON, ON],
            false,
            Last::Same,
            true,
            FriendsTab::Online
        ),
        servers_story!(
            "friends-page-servers-five",
            &[ON; 5],
            false,
            Last::Same,
            true,
            FriendsTab::All
        ),
        servers_story!(
            "friends-page-servers-offline",
            &[ON, ServerState::Offline],
            false,
            Last::Same,
            true,
            FriendsTab::Online
        ),
        servers_story!(
            "friends-page-servers-offline-all",
            &[ON, ServerState::Offline],
            false,
            Last::Same,
            true,
            FriendsTab::All
        ),
        servers_story!(
            "friends-page-servers-signed-out",
            &[ON, ServerState::SignedOut],
            false,
            Last::Same,
            true,
            FriendsTab::Online
        ),
        servers_story!(
            "friends-page-servers-loading",
            &[ON, ON],
            false,
            Last::Loading,
            true,
            FriendsTab::Online
        ),
        servers_story!(
            "friends-page-servers-long-names",
            &[ON, ON],
            true,
            Last::Same,
            true,
            FriendsTab::All
        ),
        servers_story!(
            "friends-page-servers-empty",
            &[ON, ON],
            false,
            Last::Same,
            false,
            FriendsTab::Online
        ),
        servers_story!(
            "friends-page-servers-failed",
            &[ON, ON],
            false,
            Last::Failed,
            true,
            FriendsTab::All
        ),
        servers_story!(
            "friends-page-servers-too-old",
            &[ON, ServerState::TooOld],
            false,
            Last::Same,
            true,
            FriendsTab::All
        ),
        Story::new("friends-page-servers-add", |env, window, cx| {
            let known = story_servers(&[ON, ON], false);
            let current = known[0].0.id.clone();
            let servers = story_friends(known, 1, Last::Same, true);
            page(
                ready(),
                FriendsTab::Online,
                Some(Box::new(move |panel, window, cx| {
                    panel.set_servers(servers, current, LoadState::Ready, cx);
                    panel.open_add(window, cx);
                    let form = panel.add_form(window, cx);
                    form.update(cx, |form, cx| form.preset("tom", tom_matches(), window, cx));
                })),
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-page-loading", |env, window, cx| {
            page(
                FriendsView::default(),
                FriendsTab::Online,
                None,
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-page-failed", |env, window, cx| {
            let view = FriendsView {
                state: failed(),
                ..FriendsView::default()
            };
            page(view, FriendsTab::Online, None, env, window, cx)
        }),
        Story::new("friends-page-online", |env, window, cx| {
            page(page_view(), FriendsTab::Online, None, env, window, cx)
        }),
        Story::new("friends-page-online-light", |env, window, cx| {
            crate::stories::light_theme(cx);
            page(page_view(), FriendsTab::Online, None, env, window, cx)
        }),
        Story::new("friends-page-idle", |env, window, cx| {
            page(idle_view(), FriendsTab::Online, None, env, window, cx)
        }),
        Story::new("friends-page-idle-light", |env, window, cx| {
            crate::stories::light_theme(cx);
            page(idle_view(), FriendsTab::Online, None, env, window, cx)
        }),
        Story::new("friends-page-all", |env, window, cx| {
            page(page_view(), FriendsTab::All, None, env, window, cx)
        }),
        Story::new("friends-page-all-light", |env, window, cx| {
            crate::stories::light_theme(cx);
            page(page_view(), FriendsTab::All, None, env, window, cx)
        }),
        Story::new("friends-page-pending", |env, window, cx| {
            page(page_view(), FriendsTab::Pending, None, env, window, cx)
        }),
        Story::new("friends-page-pending-light", |env, window, cx| {
            crate::stories::light_theme(cx);
            page(page_view(), FriendsTab::Pending, None, env, window, cx)
        }),
        Story::new("friends-page-pending-sent-only", |env, window, cx| {
            let view = FriendsView {
                incoming: Vec::new(),
                ..page_view()
            };
            page(view, FriendsTab::Pending, None, env, window, cx)
        }),
        Story::new("friends-page-blocked", |env, window, cx| {
            page(page_view(), FriendsTab::Blocked, None, env, window, cx)
        }),
        Story::new("friends-page-blocked-empty", |env, window, cx| {
            let view = FriendsView {
                blocked: Vec::new(),
                ..page_view()
            };
            page(view, FriendsTab::Blocked, None, env, window, cx)
        }),
        Story::new("friends-page-empty", |env, window, cx| {
            page(ready(), FriendsTab::All, None, env, window, cx)
        }),
        Story::new("friends-page-online-empty", |env, window, cx| {
            let mut view = page_view();
            for row in &mut view.friends {
                row.online = false;
                row.last_seen_ms = Some(NOW_MS - 5 * HOUR);
            }
            page(view, FriendsTab::Online, None, env, window, cx)
        }),
        Story::new("friends-page-pending-empty", |env, window, cx| {
            let view = FriendsView {
                incoming: Vec::new(),
                outgoing: Vec::new(),
                ..page_view()
            };
            page(view, FriendsTab::Pending, None, env, window, cx)
        }),
        Story::new("friends-page-search", |env, window, cx| {
            page(
                page_view(),
                FriendsTab::All,
                Some(Box::new(|panel, window, cx| {
                    panel.set_query("MI", window, cx)
                })),
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-page-search-none", |env, window, cx| {
            page(
                page_view(),
                FriendsTab::All,
                Some(Box::new(|panel, window, cx| {
                    panel.set_query("zzz", window, cx)
                })),
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-page-menu", |env, window, cx| {
            page(
                page_view(),
                FriendsTab::Online,
                Some(Box::new(|panel, _, cx| panel.open_menu("f-u-marcus", cx))),
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-page-confirm-block", |env, window, cx| {
            page(
                page_view(),
                FriendsTab::Online,
                Some(Box::new(|panel, _, cx| panel.confirm_block("u-marcus", cx))),
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-page-long", |env, window, cx| {
            page(long_view(), FriendsTab::All, None, env, window, cx)
        }),
        Story::new("friends-page-long-pending", |env, window, cx| {
            page(long_view(), FriendsTab::Pending, None, env, window, cx)
        }),
        Story::new("friends-add-empty", |env, window, cx| {
            let view = FriendsView {
                outgoing: Vec::new(),
                ..page_view()
            };
            adding(view, "", Found::Idle, Vec::new(), env, window, cx)
        }),
        Story::new("friends-add-results", |env, window, cx| {
            adding(
                tom_view(),
                "tom",
                tom_matches(),
                Vec::new(),
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-add-results-light", |env, window, cx| {
            crate::stories::light_theme(cx);
            adding(
                tom_view(),
                "tom",
                tom_matches(),
                Vec::new(),
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-add-sending", |env, window, cx| {
            adding(
                tom_view(),
                "tom",
                tom_matches(),
                vec![("u-tomoko", AddOutcome::Sending)],
                env,
                window,
                cx,
            )
        }),
        // Just sent (before the requests are read again) and someone this user blocked.
        Story::new("friends-add-sent-and-blocked", |env, window, cx| {
            let found = Found::Ready(vec![
                person("tombraider", "tomb.raider", None),
                person("troll", "troll_account", None),
                person("spam", "spammy", Some("Totally Real Giveaways")),
                person("tomoko", "tomoko", None),
            ]);
            adding(
                tom_view(),
                "t",
                found,
                vec![("u-tombraider", AddOutcome::Sent)],
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-add-searching", |env, window, cx| {
            adding(
                page_view(),
                "tom",
                Found::Loading,
                Vec::new(),
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-add-no-match", |env, window, cx| {
            adding(
                page_view(),
                "qqq",
                Found::Ready(Vec::new()),
                Vec::new(),
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-add-failed", |env, window, cx| {
            let error = ErrorView {
                code: "CONFLICT".into(),
                message: "Friend request already sent".into(),
                retryable: false,
                retry_after_ms: None,
            };
            adding(
                tom_view(),
                "tom",
                tom_matches(),
                vec![("u-tomoko", AddOutcome::Failed(error))],
                env,
                window,
                cx,
            )
        }),
        Story::new("friends-add-long", |env, window, cx| {
            let stranger = person(
                "longer",
                "a_stranger_with_an_extremely_long_username_indeed",
                Some("Bartholomew Maximilian Featherstonehaugh-Wolfeschlegelsteinhausen III"),
            );
            adding(
                long_view(),
                "bart",
                Found::Ready(vec![stranger, long_user()]),
                Vec::new(),
                env,
                window,
                cx,
            )
        }),
    ]
}

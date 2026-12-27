//! The inbox in the real frame: All / Messages / Mentions, empty, loading, error, long names, and a
//! 1:1 and a group conversation with their right island. Dark and light.

use super::*;
use crate::kit::{AppFrame, PhonePane, ThreeIslands};
use crate::shell::lounge::{DockCommunity, DockCurrent, DockStatus, ShellDock};
use crate::stories::Story;
use crate::theme::{self, DEFAULT_BASE, SemTheme, ThemeInput};
use semaphore_core::model::{Conversation, NotificationRow};
use semaphore_core::model::{
    DmList, ErrorView, LoadState, NotificationKind, NotificationList, Profile, ProfileView,
};
use semaphore_core::servers::merge::{ServerInbox, ServerState, merge_inbox};
use semaphore_design::{Intensity, Mode, person_colour};
use std::rc::Rc;

const NOW: i64 = 1_793_895_120_000; // 2026-11-05 16:12 UTC
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

fn person(key: &str, username: &str, display: &str) -> UserView {
    UserView {
        id: format!("u-{key}"),
        username: username.into(),
        display_name: Some(display.into()),
        avatar_file_id: None,
    }
}

fn ava() -> UserView {
    person("ava", "ava", "Ava Chen")
}
fn ben() -> UserView {
    person("ben", "ben", "Ben Okafor")
}
fn cleo() -> UserView {
    person("cleo", "cleo", "Cleo Martin")
}
fn dev() -> UserView {
    person("dev", "devraj", "Devraj Patel")
}
fn aiko() -> UserView {
    person("aiko", "aiko", "aiko")
}

fn dm(
    id: &str,
    name: Option<&str>,
    members: Vec<UserView>,
    last: Option<(&str, &str, i64)>,
    unread: u32,
    online: bool,
) -> DmRow {
    DmRow {
        id: id.into(),
        name: name.map(str::to_owned),
        is_group: members.len() > 1,
        members,
        last_message: last.map(|(author, text, at)| semaphore_core::model::DmPreview {
            author_id: author.into(),
            text: text.into(),
            sent_at_ms: at,
        }),
        unread,
        mentions: 0,
        online,
        idle: false,
    }
}

fn conversations() -> Vec<DmRow> {
    vec![
        dm(
            "dm-ava",
            None,
            vec![ava()],
            Some(("u-ava", "See you at standup", NOW - 4 * MINUTE)),
            1,
            true,
        ),
        dm(
            "dm-launch",
            Some("Launch crew"),
            vec![ava(), ben(), cleo()],
            Some(("u-ben", "Ship it on Thursday, then.", NOW - 25 * MINUTE)),
            4,
            false,
        ),
        dm(
            "dm-ben",
            None,
            vec![ben()],
            Some(("u-ben", "lunch at noon?", NOW - 2 * HOUR)),
            0,
            false,
        ),
        dm(
            "dm-many",
            Some("Weekend plan"),
            vec![dev(), cleo(), ben(), ava()],
            Some(("u-cleo", "I'll bring snacks", NOW - 3 * HOUR)),
            12,
            false,
        ),
    ]
}

fn mentions() -> Vec<NotificationRow> {
    let row = |id: &str,
               kind: NotificationKind,
               channel: Option<&str>,
               preview: &str,
               at: i64,
               read: bool| {
        NotificationRow {
            id: id.into(),
            kind,
            author: aiko(),
            link: MessageLink {
                community_id: Some("c-couch".into()),
                conversation: channel
                    .map(|channel| Conversation::Channel { id: channel.into() })
                    .unwrap_or(Conversation::DirectMessage {
                        id: "dm-ava".into(),
                    }),
                message_id: Some(format!("m-{id}")),
            },
            parent_message_id: None,
            channel_name: channel.map(|channel| channel.trim_start_matches("ch-").to_owned()),
            preview: preview.into(),
            created_at_ms: at,
            read,
        }
    };
    vec![
        row(
            "n-1",
            NotificationKind::Mention,
            Some("ch-general"),
            "look at this",
            NOW - 2 * MINUTE,
            false,
        ),
        row(
            "n-2",
            NotificationKind::ThreadReply,
            Some("ch-clips"),
            "that clip is perfect",
            NOW - 45 * MINUTE,
            false,
        ),
        row(
            "n-3",
            NotificationKind::ChannelMessage,
            Some("ch-lfg"),
            "one more for the co-op run",
            NOW - DAY,
            true,
        ),
        row(
            "n-5",
            NotificationKind::MentionEveryone,
            Some("ch-general"),
            "@channel the release is live",
            NOW - 5 * MINUTE,
            false,
        ),
        // A DM's notification is the Messages tab's, not a mention row.
        row(
            "n-4",
            NotificationKind::DirectMessage,
            None,
            "are you around later?",
            NOW - 3 * HOUR,
            false,
        ),
    ]
}

fn replies() -> Vec<NotificationRow> {
    let mut channel = mentions().into_iter().find(|row| row.id == "n-2").unwrap();
    channel.channel_name = Some("clips".into());
    let mut dm = channel.clone();
    dm.id = "n-dm-reply".into();
    dm.kind = NotificationKind::ThreadReply;
    dm.link = MessageLink {
        community_id: None,
        conversation: Conversation::DirectMessage {
            id: "dm-ava".into(),
        },
        message_id: Some("m-dm-reply".into()),
    };
    dm.parent_message_id = Some("m-parent".into());
    dm.channel_name = None;
    dm.preview = "aiko replied in the thread about the weekend".into();
    dm.created_at_ms = NOW - 12 * MINUTE;
    dm.read = false;
    vec![dm, channel]
}

/// The conversations with Ava online but idle (her row and, selected, her details).
fn idle_conversations() -> Vec<DmRow> {
    let mut rows = conversations();
    rows[0].idle = true;
    rows
}

fn long_mentions() -> Vec<NotificationRow> {
    let long_author = person(
        "long",
        "the_longest_username_anyone_ever_chose",
        "The Very Long Display Name of an Extremely Verbose Person",
    );
    let mut rows = mentions();
    rows.retain(|row| row.kind != NotificationKind::DirectMessage);
    rows[0].author = long_author.clone();
    rows[0].channel_name =
        Some("a-channel-name-that-keeps-on-going-long-past-the-right-edge".into());
    rows[0].preview =
        "A mention long enough that the preview has to stop at the end of its line with an \
         ellipsis instead of wrapping, however narrow the island happens to be"
            .into();
    rows[1].author = long_author;
    rows[1].channel_name =
        Some("a-channel-name-that-keeps-on-going-long-past-the-right-edge".into());
    rows[1].preview =
        "Another long reply that keeps going and going across the whole island".into();
    rows
}

fn long_names() -> Vec<DmRow> {
    let mut all = conversations();
    all[1].name =
        Some("The Late-Night Speedrunners, Tinkerers and Occasional Bakers Society".into());
    all[3].name = Some(
        "Weekend plan, but the one with the extremely long name and every cousin in it".into(),
    );
    all
}

fn failing() -> LoadState {
    LoadState::Failed {
        error: ErrorView {
            code: "NETWORK".into(),
            message: "network unreachable".into(),
            retryable: true,
            retry_after_ms: None,
        },
    }
}

fn profile_for(user: UserView) -> ProfileView {
    ProfileView {
        state: LoadState::Ready,
        profile: Some(Profile {
            user,
            bio: Some("Usually in the co-op channel. Ask me about speedruns.".into()),
            status: Some("playing Deep Rock".into()),
            banner_file_id: None,
            is_me: false,
        }),
    }
}

#[derive(Clone)]
struct Scene {
    mode: Mode,
    tab: InboxTab,
    dms: Vec<DmRow>,
    mentions: Vec<NotificationRow>,
    mentions_count: u32,
    dm_state: LoadState,
    mention_state: LoadState,
    selected: Option<&'static str>,
    /// Friend requests waiting: the Friends row's badge.
    friend_requests: u32,
    /// Friends online: "7 online" on the Friends row.
    friends_online: u32,
    /// The Friends page is open: its row is the selected pill.
    friends_open: bool,
    /// More mentions on the server: the "Load more" row.
    has_more: bool,
    /// Who in a group is around, as the group aside shows it.
    around: Around,
    /// The conversation whose call this device is in.
    in_call: Option<&'static str>,
    /// Several servers, merged as the app merges them; none for one.
    servers: Option<Several>,
}

/// The servers of a story: each holds the scene's rows, but for one signed out (cleared) or
/// still loading.
#[derive(Clone, Copy)]
struct Several {
    states: &'static [ServerState],
    long: bool,
    /// The last server's lists are on their way.
    loading_last: bool,
    /// The last server is reached, but its lists didn't load.
    failed_last: bool,
}

const ON: ServerState = ServerState::Online;
const TWO: Several = Several {
    states: &[ON, ON],
    long: false,
    loading_last: false,
    failed_last: false,
};
const FIVE: Several = Several {
    states: &[ON; 5],
    ..TWO
};

fn several(servers: Several) -> Scene {
    Scene {
        servers: Some(servers),
        ..base()
    }
}

fn inbox_servers(scene: &Scene, servers: Several) -> InboxServers {
    let known = crate::stories::story_servers(servers.states, servers.long);
    let last = known.len() - 1;
    let sources: Vec<ServerInbox> = known
        .iter()
        .enumerate()
        .map(|(index, (status, _))| {
            let loading = servers.loading_last && index == last;
            let none = loading
                || servers.failed_last && index == last
                || matches!(status.state, ServerState::SignedOut | ServerState::TooOld);
            let failed = servers.failed_last && index == last;
            let load = |of: &LoadState| {
                if failed {
                    failing()
                } else if loading {
                    LoadState::Loading
                } else {
                    of.clone()
                }
            };
            // A little apart in time, so that the servers' rows interleave.
            let later = index as i64 * 7 * MINUTE;
            let mut dms = if none { Vec::new() } else { scene.dms.clone() };
            for dm in &mut dms {
                if let Some(last) = &mut dm.last_message {
                    last.sent_at_ms -= later;
                }
            }
            let mut mentions = if none {
                Vec::new()
            } else {
                scene.mentions.clone()
            };
            for mention in &mut mentions {
                mention.created_at_ms -= later;
            }
            ServerInbox {
                server: status.clone(),
                dms: DmList {
                    state: load(&scene.dm_state),
                    rows: dms,
                },
                notifications: NotificationList {
                    state: load(&scene.mention_state),
                    rows: mentions,
                    unread_count: scene.mentions_count,
                    has_more: scene.has_more,
                },
                page_failed: false,
            }
        })
        .collect();
    let direct_messages = sources
        .iter()
        .flat_map(|source| &source.dms.rows)
        .map(|row| row.unread)
        .sum();
    let mentions = sources
        .iter()
        .filter(|source| !source.notifications.rows.is_empty())
        .map(|_| scene.mentions_count)
        .sum();
    InboxServers {
        current: known[0].0.id.clone(),
        merged: merge_inbox(scene.tab, &sources, None),
        servers: known
            .into_iter()
            .map(|(status, mark)| InboxServer {
                reached: status.state == ServerState::Online,
                id: status.id,
                mark,
                me: Some("u-me".into()),
            })
            .collect(),
        direct_messages,
        mentions,
        friend_requests: scene.friend_requests,
        friends_online: scene.friends_online,
        in_call: None,
    }
}

/// How a group's presence reads in a story.
#[derive(Clone, Copy, PartialEq)]
enum Around {
    /// Some online, some idle, some offline, in turn.
    Mixed,
    AllOffline,
    /// The online map hasn't loaded.
    Loading,
    Failed,
}

/// A group that scrolls: forty people.
fn big_group() -> DmRow {
    let members = (0..40)
        .map(|n| {
            person(
                &format!("big{n}"),
                &format!("person{n}"),
                &format!("Person {n:02}"),
            )
        })
        .collect();
    dm(
        "dm-big",
        Some("Everyone"),
        members,
        Some(("u-big1", "see you all there", NOW - 5 * HOUR)),
        0,
        false,
    )
}

fn presence_of_scene(row: &DmRow, around: Around) -> Option<semaphore_core::model::DmPresence> {
    use semaphore_core::model::{DmPersonPresence, DmPresence};
    let people = |state: LoadState, mix: bool| {
        let people = row
            .members
            .iter()
            .enumerate()
            .map(|(index, user)| DmPersonPresence {
                user_id: user.id.clone(),
                online: mix && index % 3 != 2,
                idle: mix && index % 3 == 1,
            })
            .chain([DmPersonPresence {
                user_id: "u-me".into(),
                online: true,
                idle: false,
            }])
            .collect();
        Some(DmPresence { state, people })
    };
    match around {
        Around::Mixed => people(LoadState::Ready, true),
        Around::AllOffline => people(LoadState::Ready, false),
        Around::Loading => None,
        Around::Failed => people(failing(), false),
    }
}

/// An unnamed group of six (the viewer and five others), the newest conversation.
fn with_unnamed_group() -> Vec<DmRow> {
    let mut all = conversations();
    all.push(dm(
        "dm-unnamed",
        None,
        vec![ava(), ben(), cleo(), dev(), aiko()],
        Some(("u-ben", "who's in?", NOW - MINUTE)),
        0,
        false,
    ));
    all
}

/// An unnamed group of six with names too long for the row: "+ N" stays whole.
fn with_long_unnamed_group() -> Vec<DmRow> {
    let members = (1..=5)
        .map(|n| {
            person(
                &format!("long{n}"),
                &format!("member{n}"),
                &format!("Somebody With A Long Name {n}"),
            )
        })
        .collect();
    let mut all = conversations();
    all.push(dm(
        "dm-long-unnamed",
        None,
        members,
        Some(("u-long1", "who's in?", NOW - MINUTE)),
        0,
        false,
    ));
    all
}

fn base() -> Scene {
    Scene {
        mode: Mode::Dark,
        tab: InboxTab::All,
        dms: conversations(),
        mentions: mentions(),
        mentions_count: 4,
        dm_state: LoadState::Ready,
        mention_state: LoadState::Ready,
        selected: None,
        friend_requests: 0,
        friends_online: 0,
        friends_open: false,
        has_more: false,
        in_call: None,
        servers: None,
        around: Around::Mixed,
    }
}

fn light(scene: Scene) -> Scene {
    Scene {
        mode: Mode::Light,
        ..scene
    }
}

fn empty() -> Scene {
    Scene {
        dms: Vec::new(),
        mentions: Vec::new(),
        mentions_count: 0,
        ..base()
    }
}

struct Demo {
    inbox: Entity<InboxLeft>,
    aside: Entity<DmAside>,
    scene: Scene,
}

impl Render for Demo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dock = ShellDock::new(
            vec![
                DockCommunity {
                    id: "c-couch".into(),
                    name: "Couch Co-op".into(),
                    file: None,
                    mentions: 0,
                    new_messages: false,
                },
                DockCommunity {
                    id: "c-lumen".into(),
                    name: "Lumen Studio".into(),
                    file: None,
                    mentions: 2,
                    new_messages: false,
                },
                DockCommunity {
                    id: "c-lan".into(),
                    name: "Friday LAN".into(),
                    file: None,
                    mentions: 0,
                    new_messages: true,
                },
            ],
            DockCurrent::Inbox,
            DockStatus::Ready,
        )
        .inbox_count(
            self.scene.dms.iter().map(|row| row.unread).sum::<u32>() + self.scene.mentions_count,
        );
        let selected = self
            .scene
            .selected
            .and_then(|id| self.scene.dms.iter().find(|row| row.id == id).cloned());
        let centre: AnyElement = match &selected {
            Some(row) => conversation(row, cx).into_any_element(),
            None => InboxHome::new().into_any_element(),
        };
        let pane = if selected.is_some() {
            PhonePane::Centre
        } else {
            PhonePane::Left
        };
        let centre_label = selected
            .as_ref()
            .map(dm_title)
            .unwrap_or_else(|| "Inbox".to_owned());
        let mut islands = ThreeIslands::new(self.inbox.clone(), "Inbox", centre, centre_label)
            .dock(dock)
            .phone_pane(pane);
        if selected.is_some() {
            islands = islands
                .right(self.aside.clone())
                .right_label(if selected.as_ref().is_some_and(|row| row.is_group) {
                    "Members"
                } else {
                    "Profile"
                })
                .right_open(Some(true));
        }
        div().size_full().child(AppFrame::new(islands))
    }
}

fn dm_title(row: &DmRow) -> String {
    crate::dms::names::dm_name(row).full
}

fn conversation(row: &DmRow, cx: &App) -> Div {
    let sem = cx.sem().clone();
    let name = dm_title(row);
    let lines = [
        ("u-ava", "ava", "the usual place?"),
        ("u-ben", "ben", "works for me, I'll grab the table"),
        ("u-cleo", "cleo", "give me ten minutes"),
    ];
    column()
        .size_full()
        .gap(px(16.))
        .p(px(24.))
        .child(text(Variant::H5, name).text_color(sem.role.text))
        .children(lines.iter().map(|(id, who, line)| {
            div()
                .flex()
                .gap(px(12.))
                .child(
                    Avatar::new(*who)
                        .colour(person_colour(Some(*id)))
                        .decorative(true),
                )
                .child(
                    column()
                        .child(text(Variant::Body1, *who).text_color(sem.role.text))
                        .child(text(Variant::Body2, *line).text_color(sem.role.text_secondary)),
                )
        }))
}

fn demo(scene: fn() -> Scene, window: &mut Window, cx: &mut App) -> AnyView {
    let scene = scene();
    theme::apply(
        ThemeInput::new(DEFAULT_BASE, scene.mode, Intensity::Minimal),
        cx,
    );
    let dms = DmList {
        state: scene.dm_state.clone(),
        rows: scene.dms.clone(),
    };
    let notifications = NotificationList {
        state: scene.mention_state.clone(),
        rows: scene.mentions.clone(),
        unread_count: scene.mentions_count,
        has_more: scene.has_more,
    };
    let selected = scene
        .selected
        .and_then(|id| scene.dms.iter().find(|row| row.id == id).cloned());
    let aside_state = match &selected {
        Some(row) if row.is_group => DmAsideState::Ready {
            row: Box::new(row.clone()),
            profile: None,
        },
        Some(row) => DmAsideState::Ready {
            row: Box::new(row.clone()),
            profile: row
                .members
                .first()
                .map(|user| Box::new(profile_for(user.clone()))),
        },
        None => DmAsideState::Missing,
    };
    let me = person("me", "alexk", "alexk");
    let inbox = cx.new(InboxLeft::new);
    inbox.update(cx, |inbox, cx| {
        inbox.set_time(TimeFormat::fixed(NOW), cx);
        inbox.set_dms(dms, Some(me.id.clone()), cx);
        inbox.set_notifications(notifications, scene.mentions_count, cx);
        inbox.set_friend_requests(scene.friend_requests, cx);
        inbox.set_friends_online(scene.friends_online, cx);
        inbox.set_friends_open(scene.friends_open, cx);
        inbox.set_tab(scene.tab, cx);
        inbox.set_selected(scene.selected.map(str::to_owned), cx);
        inbox.set_in_call(scene.in_call.map(str::to_owned), cx);
        if let Some(servers) = scene.servers {
            inbox.set_servers(Some(Rc::new(inbox_servers(&scene, servers))), cx);
        }
    });
    let aside = cx.new(DmAside::new);
    let presence = selected
        .as_ref()
        .and_then(|row| presence_of_scene(row, scene.around));
    aside.update(cx, |aside, cx| {
        aside.set_presence(presence, cx);
        aside.set_state(aside_state, Some(me), cx)
    });
    let _ = window;
    cx.new(|_| Demo {
        inbox,
        aside,
        scene,
    })
    .into()
}

pub(crate) fn stories() -> Vec<Story> {
    macro_rules! story {
        ($name:literal, $scene:expr) => {
            Story::new($name, |_, window, cx| demo($scene, window, cx))
        };
    }
    vec![
        story!("shell-inbox-all", base),
        story!("shell-inbox-all-light", || light(base())),
        story!("shell-inbox-friend-requests", || Scene {
            friend_requests: 2,
            ..base()
        }),
        story!("shell-inbox-friend-requests-light", || light(Scene {
            friend_requests: 2,
            ..base()
        })),
        story!("shell-inbox-friends-online", || Scene {
            friend_requests: 2,
            friends_online: 7,
            ..base()
        }),
        story!("shell-inbox-friends-open", || Scene {
            friend_requests: 2,
            friends_online: 7,
            friends_open: true,
            ..base()
        }),
        story!("shell-inbox-friends-open-light", || light(Scene {
            friend_requests: 2,
            friends_online: 7,
            friends_open: true,
            ..base()
        })),
        story!("shell-inbox-mentions-more", || Scene {
            tab: InboxTab::Mentions,
            has_more: true,
            ..base()
        }),
        story!("shell-inbox-mentions-empty-more", || Scene {
            tab: InboxTab::Mentions,
            mentions: Vec::new(),
            mentions_count: 0,
            has_more: true,
            ..base()
        }),
        story!("shell-inbox-mentions-replies", || Scene {
            tab: InboxTab::Mentions,
            mentions: replies(),
            mentions_count: 2,
            ..base()
        }),
        story!("shell-inbox-mentions-long", || Scene {
            tab: InboxTab::Mentions,
            mentions: long_mentions(),
            mentions_count: 3,
            ..base()
        }),
        story!("shell-inbox-messages", || Scene {
            tab: InboxTab::Messages,
            ..base()
        }),
        story!("shell-inbox-messages-light", || light(Scene {
            tab: InboxTab::Messages,
            ..base()
        })),
        story!("shell-inbox-mentions", || Scene {
            tab: InboxTab::Mentions,
            ..base()
        }),
        story!("shell-inbox-mentions-light", || light(Scene {
            tab: InboxTab::Mentions,
            ..base()
        })),
        story!("shell-inbox-empty", empty),
        story!("shell-inbox-empty-light", || light(empty())),
        story!("shell-inbox-loading", || Scene {
            dm_state: LoadState::Loading,
            mention_state: LoadState::Loading,
            dms: Vec::new(),
            mentions: Vec::new(),
            ..base()
        }),
        story!("shell-inbox-loading-light", || light(Scene {
            dm_state: LoadState::Loading,
            mention_state: LoadState::Loading,
            dms: Vec::new(),
            mentions: Vec::new(),
            ..base()
        })),
        story!("shell-inbox-error", || Scene {
            dm_state: failing(),
            ..base()
        }),
        story!("shell-inbox-error-light", || light(Scene {
            dm_state: failing(),
            ..base()
        })),
        story!("shell-inbox-in-call", || Scene {
            dms: with_unnamed_group(),
            in_call: Some("dm-unnamed"),
            ..base()
        }),
        story!("shell-inbox-in-call-selected-light", || light(Scene {
            dms: with_unnamed_group(),
            in_call: Some("dm-ava"),
            selected: Some("dm-ava"),
            ..base()
        })),
        story!("shell-inbox-servers-two", || several(TWO)),
        story!("shell-inbox-servers-two-light", || light(several(TWO))),
        story!("shell-inbox-servers-five", || several(FIVE)),
        story!("shell-inbox-servers-offline", || several(Several {
            states: &[ON, ServerState::Offline],
            ..TWO
        })),
        story!("shell-inbox-servers-signed-out", || several(Several {
            states: &[ON, ServerState::SignedOut],
            ..TWO
        })),
        story!("shell-inbox-servers-loading", || several(Several {
            loading_last: true,
            ..TWO
        })),
        story!("shell-inbox-servers-failed", || several(Several {
            failed_last: true,
            ..TWO
        })),
        story!("shell-inbox-servers-too-old", || several(Several {
            states: &[ON, ServerState::TooOld],
            ..TWO
        })),
        story!("shell-inbox-servers-long-names", || Scene {
            dms: long_names(),
            ..several(Several { long: true, ..TWO })
        }),
        story!("shell-inbox-servers-empty", || Scene {
            servers: Some(Several {
                states: &[ON, ServerState::Offline],
                ..TWO
            }),
            ..empty()
        }),
        story!("shell-inbox-servers-mentions-more", || Scene {
            tab: InboxTab::Mentions,
            has_more: true,
            ..several(TWO)
        }),
        story!("shell-inbox-long-names", || Scene {
            dms: long_names(),
            ..base()
        }),
        story!("shell-inbox-long-group", || Scene {
            dms: with_long_unnamed_group(),
            ..base()
        }),
        story!("shell-inbox-long-names-light", || light(Scene {
            dms: long_names(),
            ..base()
        })),
        story!("shell-inbox-dm-one", || Scene {
            selected: Some("dm-ava"),
            ..base()
        }),
        story!("shell-inbox-dm-one-light", || light(Scene {
            selected: Some("dm-ava"),
            ..base()
        })),
        story!("shell-inbox-dm-idle", || Scene {
            dms: idle_conversations(),
            selected: Some("dm-ava"),
            ..base()
        }),
        story!("shell-inbox-dm-idle-light", || light(Scene {
            dms: idle_conversations(),
            selected: Some("dm-ava"),
            ..base()
        })),
        story!("shell-inbox-dm-group", || Scene {
            selected: Some("dm-launch"),
            ..base()
        }),
        story!("shell-inbox-dm-group-light", || light(Scene {
            selected: Some("dm-launch"),
            ..base()
        })),
        story!("shell-inbox-dm-group-all-offline", || Scene {
            selected: Some("dm-launch"),
            around: Around::AllOffline,
            ..base()
        }),
        story!("shell-inbox-dm-group-presence-loading", || Scene {
            selected: Some("dm-launch"),
            around: Around::Loading,
            ..base()
        }),
        story!("shell-inbox-dm-group-presence-failed", || Scene {
            selected: Some("dm-launch"),
            around: Around::Failed,
            ..base()
        }),
        story!("shell-inbox-dm-group-big", || {
            let mut dms = conversations();
            dms.push(big_group());
            Scene {
                dms,
                selected: Some("dm-big"),
                ..base()
            }
        }),
    ]
}

//! The Lounge frame (design §4): what the shell draws. `AppFrame` with the banner row around
//! `ThreeIslands`; the dock, the left island (the community's, or the inbox's), the centre (the
//! channel header over the owner's content), the right content (the side panel while one is open,
//! else the community's members) and the call slot. Each piece is a `lounge` view built here from
//! the source, as the web's `ThreeIslandsFrame` builds its `*Connected` pieces.

use super::lounge::ACCOUNT_MENU_LABEL;
use super::lounge::inbox::unread_total;
use super::lounge::lines::{CallStatus, MemberGroups, Mic, around_count, group_members};
use super::lounge::{
    AllCommunitiesSheet, ChannelItem, ChannelSection, CommunityHeader, CommunityHome,
    CommunityLeft, CommunityLeftAccess, DockCommunity, DockCurrent, DockStatus, Face, FootRow,
    HomeState, MembersIsland, Retry, RoomPeople, RoomPerson, SheetCommunity, ShellDock, UserCard,
    VoiceRoomCard,
};
use super::{
    ChannelMenu, JOIN_REPEAT_GUARD, Load, MemberPage, OnlineCount, RouteAsideProps,
    RouteSidebarProps, Shell, ShellEvent,
};
use crate::community_settings::rules::opens_settings;
use crate::kit::{
    Alert, AppFrame, IconButton, Menu, MenuCloseReason, MenuEntry, MenuItem, MenuTone, PhonePane,
    Severity, ThreeIslands, Variant, WidthRange, text,
};
use crate::nav::Route;
use crate::notifications::{level_icon, level_label};
use crate::settings::SettingsTab;
use crate::theme::SemTheme;
use crate::voice::{StreamKind, Watch, WatchSet};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::ConnectionState;
use semaphore_core::model::{
    ChannelKind, ChannelNotifyLevelView, ChannelPreset, ChannelRow, CommunityRow, LoadState,
    MemberSource, NotifyLevel, ParticipantView, SessionState, UserView, VoiceRoom, VoiceStatus,
};
use semaphore_core::servers::ServerId;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{LAYOUT_GUTTER, SPACE_SM};
use std::borrow::Cow;
use std::collections::HashSet;
use std::time::Instant;

/// A channel whose notifications are known to be off. Unknown yet is not muted, so the list
/// does not dim and light up again while the levels arrive.
fn is_muted(view: &ChannelNotifyLevelView) -> bool {
    view.state == LoadState::Ready && view.effective == NotifyLevel::Muted
}

/// Which pane a phone shows for a route: a place's list (a community without a channel, the DM
/// list), or the centre.
pub(crate) fn pane_for(route: &Route) -> PhonePane {
    match route {
        Route::Community { .. } | Route::DirectMessages | Route::Notifications => PhonePane::Left,
        _ => PhonePane::Centre,
    }
}

/// Whether the route is in the inbox's place: the DMs (and, until their screens convert, the
/// pages the old shell drew outside a community).
fn dock_current(route: &Route) -> DockCurrent {
    match route {
        Route::DirectMessages | Route::DirectMessage { .. } | Route::Notifications => {
            DockCurrent::Inbox
        }
        Route::Home => DockCurrent::Home,
        route => route
            .community_id()
            .map(|id| DockCurrent::Community(id.to_owned()))
            .unwrap_or_default(),
    }
}

fn shown_name(display: Option<&str>, username: &str) -> String {
    display
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(username)
        .to_owned()
}

/// The community's "N online": only once the list is in (even empty), never while loading or failed.
pub(super) fn members_around(
    face: &Face,
    groups: &MemberGroups,
    truncated: bool,
    online: OnlineCount,
) -> Option<u32> {
    if matches!(face, Face::Ready | Face::Empty) {
        around_count(groups, truncated, online)
    } else {
        None
    }
}

impl Shell {
    /// Back to the left pane, on a phone.
    pub(crate) fn phone_back(&self, cx: &mut Context<Self>) -> IconButton {
        let view = cx.entity().downgrade();
        IconButton::new("phone-back", LoungeIcon::ArrowLeft, "Back").on_click(move |_, _, cx| {
            view.update(cx, |shell, cx| {
                shell.phone_pane = PhonePane::Left;
                cx.notify();
            })
            .ok();
        })
    }

    fn dock(&self, cx: &mut Context<Self>) -> ShellDock {
        let (communities, status) = match self.source.communities() {
            Load::Ready(rows) => (rows, DockStatus::Ready),
            Load::Loading => (Vec::new(), DockStatus::Loading),
            Load::Failed(_) => (Vec::new(), DockStatus::Error),
        };
        let counts = self.source.rail_counts();
        let items = communities
            .iter()
            .map(|row| DockCommunity {
                id: row.id.clone(),
                name: row.name.clone(),
                file: row.avatar_file_id.clone(),
                mentions: row.mention_count,
                new_messages: row.unread_count > 0 && row.mention_count == 0,
            })
            .collect();
        let home = cx.entity().downgrade();
        let (inbox, all, open) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let inbox_count = unread_total(counts.dm_unread, self.source.inbox_mentions(&communities));
        let mut dock = ShellDock::new(items, dock_current(self.nav.current()), status)
            .inbox_count(inbox_count);
        if let Some(servers) = &self.servers {
            let other = cx.entity().downgrade();
            dock = dock
                .inbox_count(servers.inbox_count)
                .pins(servers.pins.clone(), servers.rest, self.server.clone())
                .on_server_community(move |server, id, _, cx| {
                    other
                        .update(cx, |shell, cx| shell.open_on_server(server, id, cx))
                        .ok();
                });
            let drag = cx.entity().downgrade();
            dock = dock.on_reorder(move |from, to, _, cx| {
                let (from, to) = (from.to_owned(), to.to_owned());
                drag.update(cx, |_, cx| cx.emit(ShellEvent::MovePin { from, to }))
                    .ok();
            });
        }
        dock.on_home(move |_, cx| {
            home.update(cx, |shell, cx| shell.navigate(Route::Home, cx))
                .ok();
        })
        .on_inbox(move |_, cx| {
            inbox
                .update(cx, |shell, cx| {
                    shell.navigate(Route::DirectMessages, cx);
                    cx.emit(ShellEvent::OpenInbox);
                })
                .ok();
        })
        .on_all(move |_, cx| {
            all.update(cx, |shell, cx| {
                shell.sheet_open = true;
                cx.notify();
            })
            .ok();
        })
        .on_community(move |id, _, cx| {
            let community_id = id.to_owned();
            open.update(cx, |shell, cx| {
                // A phone opens the community's home: its channels and rooms (`navigate`
                // takes the pane from the route asked for).
                shell.navigate(Route::Community { community_id }, cx);
            })
            .ok();
        })
    }

    /// A community of any server: this one's opens here, another's is the owner's to show.
    fn open_on_server(&mut self, server: &ServerId, community_id: &str, cx: &mut Context<Self>) {
        let community_id = community_id.to_owned();
        if *server == self.server {
            self.navigate(Route::Community { community_id }, cx);
        } else {
            self.sheet_open = false;
            cx.emit(ShellEvent::OpenServerCommunity {
                server: server.clone(),
                community_id,
            });
            cx.notify();
        }
    }

    fn sheet(&self, window: &mut Window, cx: &mut Context<Self>) -> AllCommunitiesSheet {
        let (communities, face) = match self.source.communities() {
            Load::Ready(rows) if rows.is_empty() => (rows, Face::Empty),
            Load::Ready(rows) => (rows, Face::Ready),
            Load::Loading => (Vec::new(), Face::Loading),
            Load::Failed(error) => (
                Vec::new(),
                Face::Error(error.line().to_owned(), Retry::new(self.retry(cx))),
            ),
        };
        let call_community = match self.source.voice().room {
            Some(VoiceRoom::Channel { community_id, .. }) => community_id,
            _ => None,
        };
        let rows = communities
            .iter()
            .map(|row: &CommunityRow| SheetCommunity {
                id: row.id.clone(),
                name: row.name.clone(),
                file: row.avatar_file_id.clone(),
                mentions: row.mention_count,
                new_messages: row.unread_count > 0,
                in_your_call: call_community.as_deref() == Some(row.id.as_str()),
            })
            .collect();
        let username = match self.source.session() {
            SessionState::SignedIn { me } => Some(me.username),
            _ => None,
        };
        let (close, open, foot) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let (toggle, act) = (cx.entity().downgrade(), cx.entity().downgrade());
        let mut sheet = AllCommunitiesSheet::new(self.instance_label.clone(), rows, face)
            .server_menus(
                self.server_menu.clone(),
                move |open, _, cx| {
                    toggle
                        .update(cx, |shell, cx| {
                            shell.server_menu = open;
                            cx.notify();
                        })
                        .ok();
                },
                move |server, action, _, cx| {
                    let server = server.clone();
                    act.update(cx, |shell, cx| {
                        shell.sheet_open = false;
                        cx.emit(ShellEvent::Server { server, action });
                        cx.notify();
                    })
                    .ok();
                },
            )
            .sole_server(self.sole_server.clone().filter(|_| self.servers.is_none()));
        if let Some(servers) = &self.servers {
            let (other, whole) = (cx.entity().downgrade(), cx.entity().downgrade());
            sheet = sheet
                .groups(servers.groups.clone(), self.server.clone())
                .on_server_community(move |server, id, _, cx| {
                    other
                        .update(cx, |shell, cx| shell.open_on_server(server, id, cx))
                        .ok();
                })
                .on_server(move |server, _, cx| {
                    let server = server.clone();
                    whole
                        .update(cx, |shell, cx| {
                            shell.sheet_open = false;
                            cx.emit(ShellEvent::OpenServer { server });
                            cx.notify();
                        })
                        .ok();
                });
        }
        sheet
            .username(username)
            .current(self.nav.current().community_id().map(str::to_owned))
            .can_create(self.source.can_create_community())
            .filter(&self.filter)
            .phone_foot(WidthRange::current(window).is_phone())
            .admin(self.source.show_instance_admin())
            .notification_count(self.source.rail_counts().notifications_unread)
            .on_close(move |_, _, cx| {
                close
                    .update(cx, |shell, cx| {
                        shell.sheet_open = false;
                        cx.notify();
                    })
                    .ok();
            })
            .on_community(move |id, _, cx| {
                let community_id = id.to_owned();
                open.update(cx, |shell, cx| {
                    shell.navigate(Route::Community { community_id }, cx);
                })
                .ok();
            })
            .on_foot(move |row, window, cx| {
                foot.update(cx, |shell, cx| {
                    shell.sheet_open = false;
                    match row {
                        FootRow::AddServer => cx.emit(ShellEvent::AddServer),
                        FootRow::Create => cx.emit(ShellEvent::CreateCommunity),
                        FootRow::Notifications => cx.emit(ShellEvent::OpenNotifications),
                        FootRow::Settings => shell.navigate(
                            Route::Settings {
                                tab: Default::default(),
                            },
                            cx,
                        ),
                        FootRow::Profile => shell.navigate(Route::OwnProfile, cx),
                        FootRow::Admin => shell.navigate(
                            Route::Admin {
                                page: semaphore_core::model::AdminPage::Dashboard,
                            },
                            cx,
                        ),
                        // Asked first, as the account menu's Sign out.
                        FootRow::SignOut => {
                            if let Some(request) = shell.sign_out_request.clone() {
                                request(window, cx);
                            }
                        }
                    }
                    cx.notify();
                })
                .ok();
            })
    }

    /// Try again for a failed list: the owner retries what failed.
    fn retry(&self, cx: &mut Context<Self>) -> impl Fn(&mut Window, &mut App) + 'static {
        let view = cx.entity().downgrade();
        move |_, cx| {
            view.update(cx, |_, cx| cx.emit(ShellEvent::Retry)).ok();
        }
    }

    fn left_island(
        &self,
        community_id: &str,
        right_beside: bool,
        page: &MemberPage,
        cx: &mut Context<Self>,
    ) -> CommunityLeft {
        let community = self.community();
        let missing = matches!(self.source.communities(), Load::Ready(_)) && community.is_none();
        let channels = self.source.channels(community_id);
        let caps = self.source.community_caps(community_id);
        let voice = self.source.voice();
        let me = match self.source.session() {
            SessionState::SignedIn { me } => Some(me.id),
            _ => None,
        };
        let rows: Vec<ChannelRow> = match &channels {
            Load::Ready(rows) => {
                let mut rows = rows.clone();
                rows.sort_by_key(|row| row.position);
                rows
            }
            _ => Vec::new(),
        };
        let around = match &page.rows {
            Load::Ready(list) => {
                around_count(&group_members(list, &rows), page.truncated, page.online)
            }
            _ => None,
        };

        let view = cx.entity().downgrade();
        let menu_view = view.clone();
        let close_view = view.clone();
        let settings_view = view.clone();
        let create_view = view.clone();
        let members_view = view.clone();
        let (settings_id, create_id) = (community_id.to_owned(), community_id.to_owned());
        let header = CommunityHeader::new(community.as_ref().map(|row| row.name.clone()))
            .file(
                community
                    .as_ref()
                    .and_then(|row| row.avatar_file_id.clone()),
            )
            .around(around)
            .can_settings(opens_settings(&caps))
            .can_create_channel(caps.create_channel)
            .menu_open(self.menu_open)
            .members_shown(right_beside)
            .on_show_members(move |_, cx| {
                members_view
                    .update(cx, |shell, cx| shell.show_members(cx))
                    .ok();
            })
            .on_menu(move |_, cx| {
                menu_view
                    .update(cx, |shell, cx| {
                        shell.menu_open = !shell.menu_open;
                        cx.notify();
                    })
                    .ok();
            })
            .on_menu_close(move |_, cx| {
                close_view
                    .update(cx, |shell, cx| {
                        shell.menu_open = false;
                        cx.notify();
                    })
                    .ok();
            })
            .on_settings(move |_, cx| {
                let community_id = settings_id.clone();
                settings_view
                    .update(cx, |shell, cx| {
                        shell.menu_open = false;
                        cx.emit(ShellEvent::OpenCommunitySettings { community_id });
                    })
                    .ok();
            })
            .on_create_channel(move |_, cx| {
                let community_id = create_id.clone();
                create_view
                    .update(cx, |shell, cx| {
                        shell.menu_open = false;
                        cx.emit(ShellEvent::CreateChannel { community_id });
                    })
                    .ok();
            });
        let header = if self.source.has_own_entrance(community_id) {
            let (entrance_view, entrance_id) = (view.clone(), community_id.to_owned());
            header.on_entrance_sound(move |_, cx| {
                let community_id = entrance_id.clone();
                entrance_view
                    .update(cx, |shell, cx| {
                        shell.menu_open = false;
                        cx.emit(ShellEvent::OpenEntranceSound { community_id });
                        cx.notify();
                    })
                    .ok();
            })
        } else {
            header
        };
        let (read_view, read_id) = (view.clone(), community_id.to_owned());
        let settings_view = view.clone();
        let header = header
            .banner(self.source.community_banner(community_id))
            .on_mark_read(move |_, cx| {
                let community_id = read_id.clone();
                read_view
                    .update(cx, |shell, cx| {
                        shell.menu_open = false;
                        cx.emit(ShellEvent::MarkCommunityRead { community_id });
                        cx.notify();
                    })
                    .ok();
            })
            .on_notifications(move |_, cx| {
                settings_view
                    .update(cx, |shell, cx| {
                        shell.menu_open = false;
                        let tab = SettingsTab::Notifications;
                        shell.navigate(Route::Settings { tab }, cx);
                    })
                    .ok();
            });
        let header = match &self.servers {
            Some(servers) => {
                let pinned = servers
                    .pins
                    .iter()
                    .any(|pin| pin.server == self.server && pin.community.id == community_id);
                let (pin_view, pin_id) = (view.clone(), community_id.to_owned());
                header.pin(pinned, move |_, cx| {
                    let community_id = pin_id.clone();
                    pin_view
                        .update(cx, |shell, cx| {
                            shell.menu_open = false;
                            cx.emit(ShellEvent::PinCommunity {
                                community_id,
                                pin: !pinned,
                            });
                            cx.notify();
                        })
                        .ok();
                })
            }
            None => header,
        };
        let header = match self.leave_request.clone() {
            Some(request) => {
                let leave_view = view.clone();
                header.on_leave(move |window, cx| {
                    leave_view
                        .update(cx, |shell, cx| {
                            shell.menu_open = false;
                            cx.notify();
                        })
                        .ok();
                    request(window, cx);
                })
            }
            None => header,
        };

        let text_rows: Vec<&ChannelRow> = rows
            .iter()
            .filter(|row| row.kind == ChannelKind::Text)
            .collect();
        let voice_rows: Vec<&ChannelRow> = rows
            .iter()
            .filter(|row| row.kind == ChannelKind::Voice)
            .collect();
        let face = match &channels {
            Load::Loading => Face::Loading,
            Load::Failed(error) => Face::Error(error.line().to_owned(), Retry::new(self.retry(cx))),
            Load::Ready(_) if text_rows.is_empty() => Face::Empty,
            Load::Ready(_) => Face::Ready,
        };
        let items = text_rows
            .iter()
            .map(|row| ChannelItem {
                id: row.id.clone(),
                name: row.name.clone(),
                unread: row.unread_count > 0,
                mentions: row.mention_count,
                private: row.is_private,
                announcement: row.preset == ChannelPreset::Announcement,
            })
            .collect();
        let pick = view.clone();
        let pick_community = community_id.to_owned();
        let muted: HashSet<String> = text_rows
            .iter()
            .filter(|row| {
                self.source
                    .channel_notify_known(&row.id)
                    .is_some_and(|view| is_muted(&view))
            })
            .map(|row| row.id.clone())
            .collect();
        let menu_view = view.clone();
        let channels_view = ChannelSection::new(items, face)
            .muted(muted)
            .on_menu(move |id, position, _, cx| {
                let channel_id = id.to_owned();
                menu_view
                    .update(cx, |shell, cx| {
                        shell.channel_menu = Some(ChannelMenu {
                            channel_id,
                            position,
                        });
                        cx.notify();
                    })
                    .ok();
            })
            .selected(self.nav.current().channel_id().map(str::to_owned))
            .has_rooms(!voice_rows.is_empty())
            .scroll(&self.left_scroll)
            .on_channel(move |id, _, cx| {
                let route = Route::Channel {
                    community_id: pick_community.clone(),
                    channel_id: id.to_owned(),
                };
                pick.update(cx, |shell, cx| shell.navigate(route, cx)).ok();
            });

        let speaking: HashSet<String> = voice
            .participants
            .iter()
            // Only someone who can be heard, as the old voice row's ring.
            .filter(|participant| {
                participant.speaking && !participant.muted && !participant.deafened
            })
            .map(|participant| participant.user.id.clone())
            .collect();
        let muted_for_you = self.source.muted_for_you();
        let rooms = voice_rows
            .iter()
            .map(|row| {
                let here = voice.channel_id.as_deref() == Some(row.id.as_str())
                    && voice.status != VoiceStatus::Disconnected;
                let people = row
                    .voice_users
                    .iter()
                    .map(|user| {
                        // Your own room's call knows each person's mic, ears and screen.
                        let live = here
                            .then(|| {
                                voice
                                    .participants
                                    .iter()
                                    .find(|participant| participant.user.id == user.id)
                            })
                            .flatten();
                        room_person(row, user, live, &self.watched, &muted_for_you)
                    })
                    .collect();
                let (join_id, open_route) = (
                    row.id.clone(),
                    Route::Channel {
                        community_id: community_id.to_owned(),
                        channel_id: row.id.clone(),
                    },
                );
                let (join, open) = (view.clone(), view.clone());
                let watch_view = view.clone();
                let (menu, menu_community, menu_channel) =
                    (view.clone(), community_id.to_owned(), row.id.clone());
                let state = match self.source.voice_people_state(&row.id) {
                    LoadState::Loading => RoomPeople::Loading,
                    LoadState::Failed { .. } => RoomPeople::Failed(Retry::new(self.retry(cx))),
                    LoadState::Ready => RoomPeople::Known,
                };
                VoiceRoomCard::new(row.id.clone(), row.name.clone(), people)
                    .people_state(state)
                    .you(me.clone())
                    .you_are_here(here)
                    .open(self.nav.current().channel_id() == Some(row.id.as_str()))
                    .speaking(if here {
                        speaking.clone()
                    } else {
                        HashSet::new()
                    })
                    .can_join(row.permissions.as_ref().is_none_or(|perms| perms.connect))
                    .joining(
                        voice.status == VoiceStatus::Connecting
                            && voice.channel_id.as_deref() == Some(row.id.as_str()),
                    )
                    .on_join(move |_, cx| {
                        let channel_id = join_id.clone();
                        join.update(cx, |shell, cx| {
                            // A double-click: the first press's join hasn't reached core yet.
                            if shell.join_pending.as_ref().is_some_and(|(id, at)| {
                                *id == channel_id && at.elapsed() < JOIN_REPEAT_GUARD
                            }) {
                                return;
                            }
                            shell.join_pending = Some((channel_id.clone(), Instant::now()));
                            cx.emit(ShellEvent::JoinVoice { channel_id });
                        })
                        .ok();
                    })
                    .on_open(move |_, cx| {
                        let route = open_route.clone();
                        open.update(cx, |shell, cx| shell.navigate(route, cx)).ok();
                    })
                    .on_watch(move |user_id, kind, on, _, cx| {
                        let user_id = user_id.to_owned();
                        watch_view
                            .update(cx, |shell, cx| shell.watch_person(&user_id, kind, on, cx))
                            .ok();
                    })
                    .on_menu(move |user_id, position, _, cx| {
                        let (community_id, channel_id, user_id) = (
                            menu_community.clone(),
                            menu_channel.clone(),
                            user_id.to_owned(),
                        );
                        menu.update(cx, |_, cx| {
                            cx.emit(ShellEvent::VoicePersonMenu {
                                community_id,
                                channel_id,
                                user_id,
                                position,
                            })
                        })
                        .ok();
                    })
            })
            .collect();
        let home = view.clone();
        CommunityLeft::new(header, channels_view)
            .access(if missing {
                CommunityLeftAccess::NotMember
            } else {
                CommunityLeftAccess::Member
            })
            .rooms(rooms)
            .on_leave(move |_, cx| {
                home.update(cx, |shell, cx| shell.navigate(Route::Home, cx))
                    .ok();
            })
    }

    /// The menu of the channel row that was right-clicked, at the pointer.
    fn channel_menu_layer(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let ChannelMenu {
            channel_id,
            position,
        } = self.channel_menu.clone()?;
        let community_id = self.nav.current().community_id()?.to_owned();
        let row = match self.source.channels(&community_id) {
            Load::Ready(rows) => rows.into_iter().find(|row| row.id == channel_id)?,
            _ => return None,
        };
        let shell = cx.entity().downgrade();
        let choose = |event: ShellEvent| {
            let shell = shell.clone();
            move |_: &mut Window, cx: &mut App| {
                let event = event.clone();
                shell
                    .update(cx, |shell, cx| {
                        shell.channel_menu = None;
                        cx.emit(event);
                        cx.notify();
                    })
                    .ok();
            }
        };
        let mut entries: Vec<MenuEntry> = vec![
            MenuItem::new(
                "channel-mark-read",
                "Mark as read",
                choose(ShellEvent::MarkChannelRead {
                    channel_id: channel_id.clone(),
                }),
            )
            .icon(LoungeIcon::Check)
            .disabled(row.unread_count == 0)
            .into(),
        ];
        if let Some(view) = self.source.channel_notify(&channel_id) {
            let default_level = view.level.is_none().then_some(view.effective);
            let default_label = match default_level {
                Some(level) => format!("Use default ({})", level_label(level)),
                None => "Use default".to_owned(),
            };
            entries.push(MenuEntry::divider("channel-menu-divider"));
            let levels = [
                ("channel-level-all", Some(NotifyLevel::All)),
                ("channel-level-mentions", Some(NotifyLevel::Mentions)),
                ("channel-level-muted", Some(NotifyLevel::Muted)),
                ("channel-level-default", None),
            ];
            for (id, level) in levels {
                let chosen = view.state == LoadState::Ready && view.level == level;
                let (label, icon) = match level {
                    Some(level) => (level_label(level).to_owned(), level_icon(level)),
                    None => (default_label.clone(), LoungeIcon::Bell),
                };
                let item = MenuItem::new(
                    id,
                    label,
                    choose(ShellEvent::SetChannelLevel {
                        channel_id: channel_id.clone(),
                        level,
                    }),
                )
                .icon(if chosen { LoungeIcon::Check } else { icon })
                .selected(chosen)
                // A change over a level not read yet could not be told from the old one.
                .disabled(view.state != LoadState::Ready);
                entries.push(item.into());
            }
        }
        let close = shell.clone();
        let menu = Menu::new(format!("{} channel menu", row.name), entries)
            .id("channel-menu")
            .on_close(move |_, _, cx| {
                close
                    .update(cx, |shell, cx| {
                        shell.channel_menu = None;
                        cx.notify();
                    })
                    .ok();
            });
        Some(
            deferred(
                anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(LAYOUT_GUTTER))
                    .child(div().occlude().child(menu)),
            )
            .with_priority(1),
        )
    }

    /// The community home's centre (B12), for a community with no channel chosen.
    pub(crate) fn community_home(
        &self,
        community_id: &str,
        members_shown: bool,
        cx: &mut Context<Self>,
    ) -> CommunityHome {
        let community = self.community();
        let state = match (
            self.source.communities(),
            self.source.channels(community_id),
        ) {
            (Load::Loading, _) => HomeState::Loading,
            (Load::Failed(error), _) => {
                HomeState::CommunityError(error.line().to_owned(), Retry::new(self.retry(cx)))
            }
            (Load::Ready(_), _) if community.is_none() => HomeState::NotMember,
            (Load::Ready(_), Load::Loading) => HomeState::Loading,
            (Load::Ready(_), Load::Failed(error)) => {
                HomeState::ChannelsError(error.line().to_owned(), Retry::new(self.retry(cx)))
            }
            (Load::Ready(_), Load::Ready(rows)) => HomeState::Ready {
                text_channels: rows.iter().any(|row| row.kind == ChannelKind::Text),
                rooms: rows.iter().any(|row| row.kind == ChannelKind::Voice),
            },
        };
        let caps = self.source.community_caps(community_id);
        let (members_view, create_view) = (cx.entity().downgrade(), cx.entity().downgrade());
        let create_id = community_id.to_owned();
        CommunityHome::new(community.map(|row| row.name), state)
            .can_create_channel(caps.create_channel)
            .members_shown(members_shown)
            .on_show_members(move |_, cx| {
                members_view
                    .update(cx, |shell, cx| shell.show_members(cx))
                    .ok();
            })
            .on_create_channel(move |_, cx| {
                let community_id = create_id.clone();
                create_view
                    .update(cx, |_, cx| {
                        cx.emit(ShellEvent::CreateChannel { community_id })
                    })
                    .ok();
            })
    }

    fn members_island(
        &self,
        community_id: &str,
        page: &MemberPage,
        cx: &mut Context<Self>,
    ) -> MembersIsland {
        let channel_id = self.nav.current().channel_id().map(str::to_owned);
        // A restricted channel's members are those who see it: never the whole community, its
        // list or its count. Until the channel list is in, or when listing it failed, there is no
        // safe list to show.
        // What the list holds: the whole community's, or a restricted channel's own.
        let mut online = OnlineCount::default();
        let mut scope = community_id.to_owned();
        let own_page;
        let (channels, list, truncated) = match self.source.channels(community_id) {
            Load::Loading => (Vec::new(), Cow::Owned(Load::Loading), false),
            Load::Failed(error) => (Vec::new(), Cow::Owned(Load::Failed(error)), false),
            Load::Ready(channels) => {
                let source = channel_id
                    .as_deref()
                    .map(|id| (id, self.source.member_source(community_id, id)));
                match source {
                    Some((_, MemberSource::Pending)) => {
                        (channels, Cow::Owned(Load::Loading), false)
                    }
                    Some((id, MemberSource::Channel)) => {
                        scope = id.to_owned();
                        own_page = self.source.channel_list(id);
                        (channels, Cow::Borrowed(&own_page.rows), own_page.truncated)
                    }
                    Some((_, MemberSource::Community)) | None => {
                        online = page.online;
                        (channels, Cow::Borrowed(&page.rows), page.truncated)
                    }
                }
            }
        };
        let (mut groups, face) = match list.as_ref() {
            Load::Ready(rows) if rows.is_empty() => (Default::default(), Face::Empty),
            Load::Ready(rows) => (group_members(rows, &channels), Face::Ready),
            Load::Loading => (Default::default(), Face::Loading),
            Load::Failed(error) => (
                Default::default(),
                Face::Error(error.line().to_owned(), Retry::new(self.retry(cx))),
            ),
        };
        if let Some(total) = online.total.filter(|_| online.truncated) {
            groups.count_left_out(total);
        }
        let around = members_around(&face, &groups, truncated, online);
        let (profile, menu) = (cx.entity().downgrade(), cx.entity().downgrade());
        let menu_community = community_id.to_owned();
        MembersIsland::new(groups, face)
            .around(around)
            .truncated(truncated)
            .online_truncated(online.truncated)
            .scope(scope)
            .scroll(&self.right_scroll)
            .on_profile(move |id, _, cx| {
                let user_id = id.to_owned();
                profile
                    .update(cx, |_, cx| cx.emit(ShellEvent::OpenProfile { user_id }))
                    .ok();
            })
            .on_menu(move |id, position, _, cx| {
                let (community_id, user_id) = (menu_community.clone(), id.to_owned());
                menu.update(cx, |_, cx| {
                    cx.emit(ShellEvent::MemberMenu {
                        community_id,
                        user_id,
                        position,
                    })
                })
                .ok();
            })
    }

    fn user_card(&self, cx: &mut Context<Self>) -> Option<UserCard> {
        let SessionState::SignedIn { me } = self.source.session() else {
            return None;
        };
        let voice = self.source.voice();
        let in_call = voice.room.is_some() && voice.status != VoiceStatus::Disconnected;
        let room_name = voice.channel_id.as_ref().and_then(|channel_id| {
            let community = match &voice.room {
                Some(VoiceRoom::Channel { community_id, .. }) => community_id.clone(),
                _ => None,
            }?;
            match self.source.channels(&community) {
                Load::Ready(rows) => rows
                    .into_iter()
                    .find(|row| &row.id == channel_id)
                    .map(|row| row.name),
                _ => None,
            }
        });
        let in_call_line = in_call.then(|| match room_name {
            Some(name) => format!("In {name}"),
            None => "In a call".to_owned(),
        });
        let presence = self.source.own_presence();
        let (line, online, idle) = super::lounge::account_state(
            in_call_line,
            self.source.own_status().as_deref(),
            !matches!(
                self.connection,
                ConnectionState::Disconnected | ConnectionState::Offline
            ),
            presence.online,
            presence.idle,
        );
        let call = in_call.then_some(CallStatus {
            mic: if voice.server_muted {
                Mic::ServerMuted
            } else if voice.muted {
                Mic::Muted
            } else {
                Mic::On
            },
            deafened: voice.deafened,
            key_label: None,
        });
        let account = cx.entity().downgrade();
        Some(
            UserCard::new(Some(shown_name(me.display_name.as_deref(), &me.username)))
                .person(me.id.clone(), me.avatar_file_id.clone())
                .line(line)
                .online(online)
                .idle(idle)
                .call(call)
                .menu_focus(&self.account_focus)
                .account_menu(
                    self.account_menu_open
                        .then(|| self.account_menu(cx).into_any_element()),
                )
                .on_account(move |_, cx| {
                    account
                        .update(cx, |shell, cx| {
                            shell.account_menu_open = !shell.account_menu_open;
                            cx.notify();
                        })
                        .ok();
                }),
        )
    }

    /// The account menu (the web's `AccountMenu`): your places, then Sign out, asked first.
    /// Escape, a press outside and a choice close it.
    fn account_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity().downgrade();
        // Closes the menu, then does what the item is for.
        let item = |id: &'static str,
                    label: &'static str,
                    icon: LoungeIcon,
                    act: fn(&mut Shell, &mut Window, &mut Context<Shell>)| {
            let view = view.clone();
            MenuItem::new(id, label, move |window, cx| {
                view.update(cx, |shell, cx| {
                    shell.account_menu_open = false;
                    act(shell, window, cx);
                    cx.notify();
                })
                .ok();
            })
            .icon(icon)
        };
        let mut entries: Vec<MenuEntry> = vec![
            item(
                "account-profile",
                "Your profile",
                LoungeIcon::User,
                |shell, _, cx| shell.navigate(Route::OwnProfile, cx),
            )
            .into(),
            item(
                "account-settings",
                "Settings",
                LoungeIcon::Settings,
                |shell, _, cx| {
                    shell.navigate(
                        Route::Settings {
                            tab: Default::default(),
                        },
                        cx,
                    )
                },
            )
            .into(),
        ];
        if self.source.show_instance_admin() {
            entries.push(
                item(
                    "account-admin",
                    "Admin",
                    LoungeIcon::Shield,
                    |shell, _, cx| {
                        shell.navigate(
                            Route::Admin {
                                page: semaphore_core::model::AdminPage::Dashboard,
                            },
                            cx,
                        )
                    },
                )
                .into(),
            );
        }
        entries.push(
            item(
                "account-shortcuts",
                "Keyboard shortcuts",
                LoungeIcon::Keyboard,
                |_, _, cx| cx.emit(ShellEvent::OpenShortcuts),
            )
            .shortcut([
                if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl"
                },
                "/",
            ])
            .into(),
        );
        entries.push(
            item(
                "account-about",
                "About Semaphore Chat",
                LoungeIcon::Info,
                |_, _, cx| cx.emit(ShellEvent::OpenAbout),
            )
            .into(),
        );
        entries.push(MenuEntry::divider("account-divider"));
        entries.push(
            item(
                "account-sign-out",
                super::SIGN_OUT_LABEL,
                LoungeIcon::LogOut,
                |shell, window, cx| {
                    if let Some(request) = shell.sign_out_request.clone() {
                        request(window, cx);
                    }
                },
            )
            .tone(MenuTone::Danger)
            .into(),
        );
        let (close, outside) = (view.clone(), view);
        div()
            .id("account-menu")
            .test_support()
            .w(px(272.))
            .occlude()
            .on_mouse_down_out(move |_, _, cx| {
                outside
                    .update(cx, |shell, cx| {
                        shell.account_menu_open = false;
                        cx.notify();
                    })
                    .ok();
            })
            .child(
                Menu::new(ACCOUNT_MENU_LABEL, entries)
                    .id("account-menu-list")
                    .on_close(move |reason, window, cx| {
                        close
                            .update(cx, |shell, cx| {
                                shell.account_menu_open = false;
                                // Escape: back to the ⋯, as the header's More. A choice moves on.
                                if reason != MenuCloseReason::Selected {
                                    window.focus(&shell.account_focus, cx);
                                }
                                cx.notify();
                            })
                            .ok();
                    }),
            )
    }

    /// Sign out, asked first (the web's `SignOutQuestionHost`): stores the request for the
    /// account menu and the phone sheet, and returns the dialog while it is open.
    fn sign_out_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<crate::kit::ConfirmDialog> {
        let view = cx.entity().downgrade();
        let confirm = crate::kit::confirm_destructive(
            "sign-out-confirm",
            crate::kit::ConfirmOptions::new(
                super::SIGN_OUT_TITLE,
                super::SIGN_OUT_DESCRIPTION,
                super::SIGN_OUT_LABEL,
                move |_, cx| {
                    view.update(cx, |_, cx| cx.emit(ShellEvent::SignOut)).ok();
                    Task::ready(Ok(()))
                },
            ),
            window,
            cx,
        );
        self.sign_out_request = Some(confirm.request);
        confirm.dialog
    }

    /// Leave community, asked first: stores the request for the community menu, and returns the
    /// question while it is open. Nothing without the owner's slot or outside a community.
    fn leave_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<crate::kit::ConfirmDialog> {
        self.leave_request = None;
        let slot = self.leave_community.clone()?;
        let community_id = self.nav.current().community_id()?.to_owned();
        let name = self.community().map(|row| row.name).unwrap_or_default();
        // A channel call here: the room's community, else its channel among this community's.
        let voice = self.source.voice();
        let (call_channel, call_community) = match voice.room {
            Some(semaphore_core::model::VoiceRoom::Channel {
                channel_id,
                community_id,
            }) => (Some(channel_id), community_id),
            Some(_) => (None, None),
            None => (voice.channel_id, None),
        };
        let in_call = call_community.as_deref() == Some(community_id.as_str())
            || call_channel.is_some_and(|channel| {
                matches!(
                    self.source.channels(&community_id),
                    Load::Ready(rows) if rows.iter().any(|row| row.id == channel)
                )
            });
        let leaving = community_id.clone();
        let confirm = crate::kit::confirm_destructive(
            SharedString::from(format!("leave-community-{community_id}")),
            crate::kit::ConfirmOptions::new(
                super::leave_title(&name),
                super::leave_description(in_call),
                super::LEAVE_COMMUNITY,
                move |window, cx| slot(leaving.clone(), window, cx),
            ),
            window,
            cx,
        );
        if let Some(answer) = self.leave_story.take() {
            let (request, run) = (confirm.request.clone(), confirm.confirm.clone());
            window.defer(cx, move |window, cx| {
                request(window, cx);
                if answer {
                    run(window, cx);
                }
            });
        }
        self.leave_request = Some(confirm.request);
        confirm.dialog
    }

    /// The inbox's left island: the DM list the owner draws for the DM routes, the settings nav
    /// on the settings routes, shown on every route outside a community until those screens
    /// convert (B14). Community settings use it too: their nav replaces the community's channels.
    fn inbox_left(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let route = match self.nav.current() {
            route @ (Route::DirectMessages
            | Route::DirectMessage { .. }
            | Route::Notifications
            | Route::Settings { .. }
            | Route::CommunitySettings { .. }
            | Route::Admin { .. }) => route.clone(),
            _ => Route::DirectMessages,
        };
        let props = RouteSidebarProps { route };
        self.route_sidebar
            .clone()
            .and_then(|slot| slot(&props, window, cx))
            .unwrap_or_else(|| {
                text(Variant::Body1, "Inbox")
                    .text_color(cx.sem().role.text_secondary)
                    .into_any_element()
            })
    }

    /// The update card, when the app has one to show.
    fn update_notice(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.update_banner
            .as_ref()
            .and_then(|slot| slot(window, cx))
    }

    /// Notices over the whole layout: the connection's, and on a phone (no left island foot) the
    /// update card's.
    fn banners(&self, notice: Option<AnyElement>, update: Option<AnyElement>) -> Vec<AnyElement> {
        let mut banners = Vec::new();
        let connection = match self.connection {
            ConnectionState::Connected | ConnectionState::Suspended => None,
            ConnectionState::Disconnected => Some((
                "Reconnecting",
                "Reconnecting to the server. Messages you send will wait until it's back.",
            )),
            ConnectionState::Offline => Some((
                "You're offline",
                "Messages you send will wait until the connection is back.",
            )),
        };
        if let Some((title, message)) = connection {
            banners.push(
                div()
                    .id("connection-banner")
                    .test_support()
                    .child(
                        Alert::new("connection-alert", Severity::Warning, message)
                            .title(title)
                            .announce(true),
                    )
                    .into_any_element(),
            );
        }
        banners.extend(notice);
        banners.extend(update);
        banners
    }
}

impl Shell {
    /// The side panel below wide: a kit [`Drawer`](crate::kit::Drawer), a modal layer of the
    /// window's overlay stack at the right edge (`SIDE_PANEL_WIDTH`) or, on a phone, over the
    /// whole window. Escape and the scrim ask the owner to close it; focus moves in on open and
    /// back to the opener on close. The panel brings its own header and Close, and fills the
    /// drawer's height.
    fn side_panel_drawer(&self, panel: AnyView, phone: bool, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        crate::kit::Drawer::new("side-panel-drawer", "Details", super::SIDE_PANEL_WIDTH)
            .full(phone)
            .on_request_close(move |_, _, cx| {
                view.update(cx, |_, cx| cx.emit(ShellEvent::CloseSidePanel))
                    .ok();
            })
            .child(
                div()
                    .id("side-panel")
                    .test_support()
                    .size_full()
                    .child(panel),
            )
            .into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.took_focus {
            self.took_focus = true;
            window.focus(&self.focus, cx);
        }
        let range = WidthRange::current(window);
        let phone = range.is_phone();
        let sign_out_dialog = self.sign_out_confirm(window, cx);
        let leave_dialog = self.leave_confirm(window, cx);
        let route = self.nav.current().clone();
        let community_id = route.community_id().map(str::to_owned);
        // Community settings draws its nav in the left island in place of the community's
        // channels, as user settings do.
        let community_settings = matches!(&route, Route::CommunitySettings { .. });
        // The side panel (pins, search, a thread) the owner opens: the right island at wide; below
        // it a drawer over the frame (a full-screen layer on a phone), whose definite height its
        // own list and header need (a Sheet's body takes its height from its content).
        // A thread on a phone is a cover the conversation draws, over the channel and under no
        // header: the shell adds no drawer and no channel header for it.
        let covered = phone && self.side_panel_covers_centre;
        let panel = self.side_panel.clone();
        let (island_panel, drawer_panel) = match panel {
            Some(panel) if range.is_wide() => (Some(panel), None),
            Some(_) if covered => (None, None),
            Some(panel) => (None, Some(panel)),
            None => (None, None),
        };
        // The members follow the user's choice; an open side panel takes their place.
        let members_shown = self.side_panel.is_none()
            && community_id.is_some()
            && self.right_open.unwrap_or(range.is_wide());
        // A conversation's own right content (its profile or members): its route provides it.
        let aside = (self.side_panel.is_none() && community_id.is_none())
            .then_some(self.route_aside.as_ref())
            .flatten()
            .and_then(|slot| {
                slot(
                    &RouteAsideProps {
                        route: route.clone(),
                    },
                    window,
                    cx,
                )
            });
        let aside_shown = aside.is_some() && self.right_open.unwrap_or(range.is_wide());
        let right_shown = island_panel.is_some() || members_shown || aside_shown;
        let right_beside = range.is_wide() && members_shown;

        // Read once a frame: the left island's count and the members island share it.
        let member_page = community_id
            .as_deref()
            .map(|id| self.source.member_list(id));
        let left = match &community_id {
            Some(id) if !community_settings => {
                let page = member_page.as_ref().expect("a community is open");
                self.left_island(id, right_beside, page, cx)
                    .into_any_element()
            }
            _ => self.inbox_left(window, cx),
        };
        let left_label = match &community_id {
            Some(_) => self
                .community()
                .map(|row| row.name)
                .unwrap_or_else(|| "Community".into()),
            None if matches!(route, Route::Settings { .. }) => "Settings".into(),
            None if matches!(route, Route::Admin { .. }) => "Admin".into(),
            None => "Inbox".into(),
        };

        let header = (!covered)
            .then(|| self.header(phone, members_shown, cx))
            .flatten();
        let has_header = header.is_some();
        // The composer takes focus only when the centre is drawn: a phone showing the left pane
        // keeps the request for when it shows the centre.
        let centre_drawn = !phone || self.phone_pane == PhonePane::Centre;
        let content = self.content_element(centre_drawn, members_shown, window, cx);
        let centre = div()
            .id("shell-centre")
            .size_full()
            .flex()
            .flex_col()
            .children(header)
            // The admin shell draws its own phone bar with Back to the page list.
            .when(
                phone && !has_header && !covered && !matches!(route, Route::Admin { .. }),
                |centre| centre.child(div().flex_none().p(px(4.)).child(self.phone_back(cx))),
            )
            .child(div().flex_1().min_h_0().child(content));
        let centre_label = match (self.channel(), &community_id) {
            (Some(channel), _) => channel.name,
            // The community home: the community's name, as its heading.
            (None, Some(_)) => self
                .community()
                .map(|row| row.name)
                .unwrap_or_else(|| "Community".into()),
            (None, None) if matches!(route, Route::Admin { .. }) => "Admin".into(),
            (None, None) if route == Route::Home => "Home".into(),
            (None, None) => "Conversation".into(),
        };

        let mut islands = ThreeIslands::new(left, left_label, centre, centre_label)
            .dock(self.dock(cx))
            .phone_pane(self.phone_pane)
            .left_scroll(&self.left_scroll)
            .right_scroll(&self.right_scroll)
            .right_open(Some(right_shown));
        // The update card sits at the foot of the left island, over your own card, where it
        // pushes nothing but the (scrolling) channel list. A phone has no foot: it goes over the
        // layout as a strip.
        let update = self.update_notice(window, cx);
        let (update_foot, update_banner) = if phone {
            (None, update)
        } else {
            (update, None)
        };
        let card = (!phone).then(|| self.user_card(cx)).flatten();
        if update_foot.is_some() || card.is_some() {
            islands = islands.left_footer(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_SM))
                    .children(update_foot)
                    .children(card),
            );
        }
        let close = cx.entity().downgrade();
        islands = islands.on_right_close(move |_, cx| {
            close
                .update(cx, |shell, cx| {
                    if shell.side_panel.is_some() {
                        cx.emit(ShellEvent::CloseSidePanel);
                    } else {
                        shell.right_open = Some(false);
                        cx.notify();
                    }
                })
                .ok();
        });
        if let Some(panel) = island_panel {
            islands = islands
                .right(
                    div()
                        .id("side-panel")
                        .test_support()
                        .size_full()
                        .child(panel),
                )
                .right_fill(true)
                // A thread is the panel that lies over the chat on a phone: it is written in, so
                // its island is the wider one.
                .right_wide(self.side_panel_covers_centre)
                .right_label("Details");
        } else if let Some((element, label)) = aside {
            islands = islands.right(element).right_label(label);
        } else if let (Some(id), Some(page)) = (&community_id, &member_page) {
            islands = islands
                .right(self.members_island(id, page, cx))
                .right_label("Members");
        }
        if let Some(bar) = self.voice_bar.clone().and_then(|slot| slot(window, cx)) {
            islands = islands.call_bar(bar);
        }
        // After the call slot, which reads the same call.
        let call_card = self.call_card.clone().and_then(|slot| slot(window, cx));

        let mut frame = AppFrame::new(islands);
        let notice = self.app_notice.as_ref().and_then(|slot| slot(window, cx));
        for banner in self.banners(notice, update_banner) {
            frame = frame.banner(banner);
        }
        let sheet = self.sheet_open.then(|| self.sheet(window, cx));
        let drawer = drawer_panel.map(|panel| self.side_panel_drawer(panel, phone, cx));
        div()
            .id("shell")
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .child(frame)
            .children(call_card)
            .children(drawer)
            .children(sheet)
            .children(sign_out_dialog)
            .children(leave_dialog)
            .children(self.channel_menu_layer(cx))
    }
}

/// A person's row in a voice room. In the room you are in (`live`: their entry in the call) it
/// has their mic, ears, screen and camera, and what you watch. In another room it has what voice
/// presence says: headphones off, and a moderator's mute (#1120). A self-mute is the call's to
/// know, and so are Live and the camera.
pub(super) fn room_person(
    row: &ChannelRow,
    user: &UserView,
    live: Option<&ParticipantView>,
    watched: &WatchSet,
    muted_for_you: &HashSet<String>,
) -> RoomPerson {
    let watching = |p: &ParticipantView, kind| watched.contains(&Watch::new(&p.identity, kind));
    RoomPerson {
        id: user.id.clone(),
        name: shown_name(user.display_name.as_deref(), &user.username),
        file: user.avatar_file_id.clone(),
        muted: match live {
            Some(p) => p.muted || p.server_muted,
            None => row.voice_server_muted.contains(&user.id),
        },
        server_muted: match live {
            Some(p) => p.server_muted,
            None => row.voice_server_muted.contains(&user.id),
        },
        muted_for_you: muted_for_you.contains(&user.id),
        deafened: match live {
            Some(p) => p.deafened,
            None => row.voice_deafened.contains(&user.id),
        },
        streaming: live.is_some_and(|p| p.screen_share.is_some()),
        camera: live.is_some_and(|p| p.camera.is_some()),
        // Your own streams are on your screen already.
        watchable: live.is_some_and(|p| !p.is_self),
        watching_screen: live.is_some_and(|p| watching(p, StreamKind::Screen)),
        watching_camera: live.is_some_and(|p| watching(p, StreamKind::Camera)),
        replay: match live {
            Some(p) => p.replay_label.clone(),
            None => row
                .voice_replays
                .iter()
                .find(|mark| mark.user_id == user.id)
                .map(|mark| mark.text.clone()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{DockCurrent, dock_current, pane_for};
    use crate::kit::PhonePane;
    use crate::nav::Route;
    use core::prelude::v1::test;

    fn channel() -> Route {
        Route::Channel {
            community_id: "c".into(),
            channel_id: "ch".into(),
        }
    }

    #[test]
    fn a_phone_shows_a_places_list_or_the_centre_by_route() {
        assert_eq!(
            pane_for(&Route::Community {
                community_id: "c".into()
            }),
            PhonePane::Left
        );
        assert_eq!(pane_for(&Route::DirectMessages), PhonePane::Left);
        assert_eq!(pane_for(&channel()), PhonePane::Centre);
        assert_eq!(
            pane_for(&Route::DirectMessage {
                dm_group_id: "d".into()
            }),
            PhonePane::Centre
        );
        assert_eq!(pane_for(&Route::Notifications), PhonePane::Left);
    }

    #[test]
    fn the_dock_marks_the_community_or_the_inbox_it_is_in() {
        assert_eq!(dock_current(&channel()), DockCurrent::Community("c".into()));
        assert_eq!(dock_current(&Route::DirectMessages), DockCurrent::Inbox);
        assert_eq!(dock_current(&Route::Notifications), DockCurrent::Inbox);
        assert_eq!(
            dock_current(&Route::DirectMessage {
                dm_group_id: "d".into()
            }),
            DockCurrent::Inbox
        );
        assert_eq!(dock_current(&Route::Home), DockCurrent::Home);
        assert_eq!(dock_current(&Route::Friends), DockCurrent::None);
    }
}

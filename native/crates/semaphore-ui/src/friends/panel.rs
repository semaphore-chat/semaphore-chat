//! `FriendsPanel` drawn: the header (title, tabs, Add friend), the search, and the tab's list.

use super::{Confirming, FriendsEvent, FriendsPanel, FriendsServer, FriendsTab};
use crate::community_settings::common::Confirm;
use crate::dms::face::{presence_of, user_face_of};
use crate::dms::names::user_name;
use crate::kit::{
    AvatarSize, Button, ControlSize, FieldShape, Icon, IconButton, IconButtonVariant, Menu,
    MenuItem, Presence, ServerHeading, Skeleton, TabItem, Tabs, TextField, Variant, spacing, text,
};
use crate::messages::TimeFormat;
use crate::panel::common::{error_block_lounge, is_phone};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::friends::{friends_list, no_match};
use semaphore_core::model::{FriendRequestRow, FriendRow, LoadState, UserView};
use semaphore_core::servers::ServerId;
use semaphore_core::servers::merge::ServerState;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{
    DENSITY_TOUCH_LIST_ROW_MD, ICON_LG, ICON_XL, RADIUS_FULL, RADIUS_MD,
};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// `FriendRequestCard`'s `formatDate`: "Today", "Yesterday", "3 days ago", then the date in
/// `time`'s zone.
pub fn request_date(time: &TimeFormat, now_ms: i64, sent_at_ms: i64) -> String {
    let days = (now_ms - sent_at_ms).max(0) / DAY_MS;
    match days {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        days if days < 7 => format!("{days} days ago"),
        _ => time.format_at(sent_at_ms, "%-m/%-d/%Y"),
    }
}

/// A request's second line: "moss.social · today".
pub(crate) fn where_and_when(instance: &str, when: &str) -> String {
    let when = match when {
        "Today" => "today",
        "Yesterday" => "yesterday",
        other => other,
    };
    if instance.is_empty() {
        when.to_owned()
    } else {
        format!("{instance} · {when}")
    }
}

/// An offline friend's line: "seen just now", "seen 5m ago", "seen 2h ago", "seen 3d ago", or
/// "Offline" when the server never saw them.
pub fn last_seen(now_ms: i64, seen_ms: Option<i64>) -> String {
    let Some(seen_ms) = seen_ms else {
        return "Offline".to_owned();
    };
    let minutes = (now_ms - seen_ms).max(0) / 60_000;
    let (hours, days) = (minutes / 60, minutes / (60 * 24));
    if days > 0 {
        format!("seen {days}d ago")
    } else if hours > 0 {
        format!("seen {hours}h ago")
    } else if minutes > 0 {
        format!("seen {minutes}m ago")
    } else {
        "seen just now".to_owned()
    }
}

/// A list section's heading: "Incoming 2", or an instance with its dot and count.
pub(crate) fn section_label(
    id: SharedString,
    label: String,
    count: Option<usize>,
    dot: Option<Hsla>,
    cx: &App,
) -> AnyElement {
    let sem = cx.sem();
    div()
        .id(id)
        .test_support()
        .role(Role::Heading)
        .aria_label(match count {
            Some(count) => format!("{label}, {count}"),
            None => label.clone(),
        })
        .flex()
        .items_center()
        .gap(spacing(1.))
        .px(spacing(1.5))
        .pt(spacing(1.5))
        .pb(spacing(0.5))
        .children(dot.map(|dot| div().size(px(8.)).rounded_full().bg(dot)))
        .child(
            text(Variant::Body2, label)
                .font_weight(FontWeight(600.))
                .text_color(sem.role.text_secondary),
        )
        .children(
            count
                .map(|count| text(Variant::Body2, count.to_string()).text_color(sem.role.text_dim)),
        )
        .into_any_element()
}

/// A row's press handler.
pub(crate) type RowClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One person's row: their face (with a presence dot when `online` is known), name, a second
/// line, and the actions at the end. Hovering fills it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn person_row(
    id: SharedString,
    user: &UserView,
    online: Option<Presence>,
    secondary: String,
    busy: bool,
    touch: bool,
    actions: Vec<AnyElement>,
    on_click: Option<RowClick>,
    server: Option<&ServerId>,
    cx: &App,
) -> AnyElement {
    let sem = cx.sem();
    let name = user_name(user);
    let hover = sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER);
    div()
        .id(ElementId::Name(id))
        .when_some(on_click.filter(|_| !busy), |row, on_click| {
            row.cursor_pointer().on_click(on_click)
        })
        .test_support()
        .role(Role::ListItem)
        .aria_label(format!("{name}, {secondary}"))
        .w_full()
        .min_h(px(if touch {
            DENSITY_TOUCH_LIST_ROW_MD
        } else {
            56.
        }))
        .px(spacing(1.25))
        .py(spacing(0.75))
        .flex()
        .items_center()
        .gap(spacing(1.5))
        .rounded(px(RADIUS_MD))
        .when(busy, |row| row.opacity(0.5))
        .when(!busy, |row| row.hover(move |style| style.bg(hover)))
        .child(user_face_of(server, user, AvatarSize::Lg, online, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    text(Variant::Body1, name)
                        .font_weight(FontWeight(600.))
                        .text_color(sem.role.text)
                        .truncate(),
                )
                .child(
                    text(Variant::Body2, secondary)
                        .text_color(sem.role.text_secondary)
                        .truncate(),
                ),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(spacing(1.))
                .children(actions),
        )
        .into_any_element()
}

/// A tab's empty state: an icon in a circle, a title, a hint, and maybe a button.
pub(crate) fn empty_state(
    id: &'static str,
    icon: LoungeIcon,
    title: &'static str,
    hint: &'static str,
    action: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let sem = cx.sem();
    div()
        .id(id)
        .test_support()
        .role(Role::Status)
        .aria_label(format!("{title}. {hint}"))
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(spacing(1.))
        .py(spacing(6.))
        .px(spacing(3.))
        .child(
            div()
                .size(px(56.))
                .mb(spacing(0.5))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(sem.role.text.opacity(0.06))
                .child(Icon::new(icon).size(ICON_XL).color(sem.role.accent)),
        )
        .child(
            text(Variant::H6, title)
                .font_weight(FontWeight(700.))
                .text_color(sem.role.text),
        )
        .child(
            text(Variant::Body2, hint)
                .max_w(px(360.))
                .text_center()
                .text_color(sem.role.text_secondary),
        )
        .children(action.map(|action| div().mt(spacing(1.)).child(action)))
        .into_any_element()
}

impl FriendsPanel {
    fn control(touch: bool) -> ControlSize {
        if touch {
            ControlSize::Lg
        } else {
            ControlSize::Md
        }
    }

    fn friend_row(
        &self,
        row: &FriendRow,
        now: i64,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let name = user_name(&row.user);
        // With several servers the same ids can be on each: the server tells them apart.
        let server = self.drawing.clone();
        let id = row.friendship_id.clone();
        let key = self.key(&id);
        let user_id = row.user.id.clone();
        let busy = row.busy;
        // Nothing is known of who is online on a server that can't be reached.
        let unreached = server.as_ref().is_some_and(|id| {
            self.server(id)
                .is_some_and(|server| server.friends.server.state != ServerState::Online)
        });
        let secondary = if unreached {
            row.status
                .clone()
                .unwrap_or_else(|| format!("@{}", row.user.username))
        } else if row.online {
            let word = if row.idle { "Idle" } else { "Online" };
            row.status.clone().unwrap_or_else(|| word.to_owned())
        } else {
            last_seen(now, row.last_seen_ms)
        };
        let message = IconButton::new(
            ElementId::Name(format!("friend-message-{key}").into()),
            LoungeIcon::MessageSquare,
            format!("Message {name}"),
        )
        .variant(IconButtonVariant::Soft)
        .size(Self::control(touch))
        .color(sem.role.text_secondary)
        .disabled(busy)
        .on_click(cx.listener({
            let user_id = user_id.clone();
            let server = server.clone();
            move |_, _, _, cx| {
                cx.stop_propagation();
                let event = FriendsEvent::Message {
                    user_id: user_id.clone(),
                };
                cx.emit(event.on(server.clone()))
            }
        }));
        let menu_open = self.menu.as_deref() == Some(key.as_str());
        let more = IconButton::new(
            ElementId::Name(format!("friend-more-{key}").into()),
            LoungeIcon::Ellipsis,
            format!("More for {name}"),
        )
        .variant(IconButtonVariant::Soft)
        .size(Self::control(touch))
        .color(sem.role.text_secondary)
        .selected(menu_open)
        .popup_open(menu_open)
        .disabled(busy)
        .on_click(cx.listener({
            let key = key.clone();
            move |panel, _, _, cx| {
                cx.stop_propagation();
                panel.menu = if panel.menu.as_deref() == Some(key.as_str()) {
                    None
                } else {
                    Some(key.clone())
                };
                cx.notify();
            }
        }));
        let menu = menu_open.then(|| self.friend_menu(row, touch, cx));
        let actions = vec![
            message.into_any_element(),
            div()
                .relative()
                .child(more)
                .children(menu)
                .into_any_element(),
        ];
        let on_click: RowClick = Box::new(cx.listener({
            let server = server.clone();
            move |_, _, _, cx| {
                let event = FriendsEvent::Message {
                    user_id: user_id.clone(),
                };
                cx.emit(event.on(server.clone()))
            }
        }));
        person_row(
            SharedString::from(format!("friend-{key}")),
            &row.user,
            (!unreached).then(|| presence_of(row.online, row.idle)),
            secondary,
            busy,
            touch,
            actions,
            Some(on_click),
            server.as_ref(),
            cx,
        )
    }

    fn friend_menu(&self, row: &FriendRow, touch: bool, cx: &mut Context<Self>) -> AnyElement {
        let name = user_name(&row.user);
        let id = row.friendship_id.clone();
        let user_id = row.user.id.clone();
        let server = self.drawing.clone();
        let key = self.key(&id);
        let height = if touch { 48. } else { 36. };
        let (profile, remove, block, close) = (
            cx.weak_entity(),
            cx.weak_entity(),
            cx.weak_entity(),
            cx.weak_entity(),
        );
        let items = vec![
            MenuItem::new(format!("friend-profile-{key}"), "View profile", {
                let user_id = user_id.clone();
                let server = server.clone();
                move |_, cx| {
                    profile
                        .update(cx, |panel, cx| {
                            panel.menu = None;
                            let event = FriendsEvent::OpenProfile {
                                user_id: user_id.clone(),
                            };
                            cx.emit(event.on(server.clone()));
                            cx.notify();
                        })
                        .ok();
                }
            })
            .icon(LoungeIcon::User)
            .min_height(height),
            MenuItem::new(format!("friend-remove-{key}"), "Remove friend", {
                let (id, name) = (id.clone(), name.clone());
                let server = server.clone();
                move |_, cx| {
                    remove
                        .update(cx, |panel, cx| {
                            panel.confirming_on = server.clone();
                            panel.confirm(
                                Confirming::Remove {
                                    friendship_id: id.clone(),
                                    name: name.clone(),
                                },
                                cx,
                            )
                        })
                        .ok();
                }
            })
            .icon(LoungeIcon::UserMinus)
            .destructive()
            .min_height(height),
            MenuItem::new(format!("friend-block-{key}"), "Block", {
                let name = name.clone();
                let server = server.clone();
                move |_, cx| {
                    block
                        .update(cx, |panel, cx| {
                            panel.confirming_on = server.clone();
                            panel.confirm(
                                Confirming::Block {
                                    user_id: user_id.clone(),
                                    name: name.clone(),
                                },
                                cx,
                            )
                        })
                        .ok();
                }
            })
            .icon(LoungeIcon::Ban)
            .destructive()
            .min_height(height),
        ];
        div()
            .absolute()
            .top(px(if touch { 52. } else { 44. }))
            .right_0()
            .child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .snap_to_window_with_margin(px(8.))
                        .child(
                            div()
                                .id("friend-menu")
                                .test_support()
                                .w(px(200.))
                                .occlude()
                                .on_mouse_down_out(cx.listener(|panel, _, _, cx| {
                                    panel.menu = None;
                                    cx.notify();
                                }))
                                .child(Menu::new(format!("Actions for {name}"), items).on_close(
                                    move |_, _, cx| {
                                        close
                                            .update(cx, |panel, cx| {
                                                panel.menu = None;
                                                cx.notify();
                                            })
                                            .ok();
                                    },
                                )),
                        ),
                )
                .with_priority(1),
            )
            .into_any_element()
    }

    fn request_row(
        &self,
        row: &FriendRequestRow,
        incoming: bool,
        now_ms: i64,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let name = user_name(&row.user);
        let id = row.friendship_id.clone();
        let server = self.drawing.clone();
        let key_of_row = self.key(&id);
        let busy = row.busy;
        let secondary = where_and_when(
            &self.instance,
            &request_date(&self.time, now_ms, row.sent_at_ms),
        );
        let action = |key: &str,
                      icon: LoungeIcon,
                      label: String,
                      color: Hsla,
                      event: FriendsEvent,
                      cx: &mut Context<Self>| {
            IconButton::new(
                ElementId::Name(format!("request-{key}-{key_of_row}").into()),
                icon,
                label,
            )
            .variant(IconButtonVariant::Soft)
            .size(Self::control(touch))
            .color(color)
            .disabled(busy)
            .on_click(cx.listener({
                let server = server.clone();
                move |_, _, _, cx| cx.emit(event.clone().on(server.clone()))
            }))
            .into_any_element()
        };
        let actions = if incoming {
            vec![
                action(
                    "accept",
                    LoungeIcon::Check,
                    format!("Accept {name}"),
                    sem.role.positive,
                    FriendsEvent::Accept {
                        friendship_id: id.clone(),
                    },
                    cx,
                ),
                action(
                    "decline",
                    LoungeIcon::X,
                    format!("Decline {name}"),
                    sem.role.danger,
                    FriendsEvent::Decline {
                        friendship_id: id.clone(),
                    },
                    cx,
                ),
            ]
        } else {
            vec![action(
                "cancel",
                LoungeIcon::X,
                format!("Cancel request to {name}"),
                sem.role.text_secondary,
                FriendsEvent::Cancel {
                    friendship_id: id.clone(),
                },
                cx,
            )]
        };
        person_row(
            SharedString::from(format!("request-{key_of_row}")),
            &row.user,
            None,
            secondary,
            busy,
            touch,
            actions,
            None,
            server.as_ref(),
            cx,
        )
    }

    fn add_friend_button(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
        Button::new(id, "Add friend")
            .primary()
            .size(ControlSize::Sm)
            .start_icon(LoungeIcon::UserPlus)
            .on_click(cx.listener(|panel, _, window, cx| panel.open_add(window, cx)))
    }

    fn no_match(&self, cx: &App) -> AnyElement {
        text(Variant::Body2, no_match(&self.query))
            .px(spacing(1.5))
            .py(spacing(2.))
            .text_color(cx.sem().role.text_secondary)
            .into_any_element()
    }

    fn friends_body(
        &self,
        tab: FriendsTab,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows = friends_list(&self.view, tab, &self.query).friends;
        if rows.is_empty() {
            // A search that found nothing, unless the tab has nothing to search.
            if !self.query.is_empty() && !friends_list(&self.view, tab, "").friends.is_empty() {
                return vec![self.no_match(cx)];
            }
            let face = tab.empty_face(!self.view.friends.is_empty());
            let (title, hint) = face.empty();
            let (id, icon, action) = if face == FriendsTab::Online {
                ("friends-online-empty", LoungeIcon::Smile, None)
            } else {
                let add = self.add_friend_button("friends-empty-add", cx);
                (
                    "friends-empty",
                    LoungeIcon::Users,
                    Some(add.into_any_element()),
                )
            };
            return vec![empty_state(id, icon, title, hint, action, cx).into_any_element()];
        }
        let now = self.clock.now_ms();
        let instance = if self.instance.is_empty() {
            "Friends".to_owned()
        } else {
            self.instance.to_string()
        };
        // A server's group has the server's heading instead.
        let mut body = Vec::new();
        if self.drawing.is_none() {
            body.push(section_label(
                "friends-group".into(),
                instance,
                Some(rows.len()),
                Some(cx.sem().role.positive),
                cx,
            ));
        }
        body.extend(rows.iter().map(|row| self.friend_row(row, now, touch, cx)));
        body
    }

    fn requests_body(&self, touch: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.view.incoming.is_empty() && self.view.outgoing.is_empty() {
            return vec![
                empty_state(
                    "friends-pending-empty",
                    LoungeIcon::History,
                    FriendsTab::Pending.empty().0,
                    FriendsTab::Pending.empty().1,
                    None,
                    cx,
                )
                .into_any_element(),
            ];
        }
        let now = self.clock.now_ms();
        let list = friends_list(&self.view, FriendsTab::Pending, &self.query);
        let (incoming, outgoing) = (list.incoming, list.outgoing);
        if incoming.is_empty() && outgoing.is_empty() {
            return vec![self.no_match(cx)];
        }
        let mut body = Vec::new();
        if !incoming.is_empty() {
            body.push(
                section_label(
                    self.key("requests-incoming").into(),
                    "Incoming".into(),
                    Some(incoming.len()),
                    None,
                    cx,
                )
                .into_any_element(),
            );
            body.extend(
                incoming
                    .iter()
                    .map(|row| self.request_row(row, true, now, touch, cx)),
            );
        }
        if !outgoing.is_empty() {
            body.push(
                section_label(
                    self.key("requests-sent").into(),
                    "Sent".into(),
                    Some(outgoing.len()),
                    None,
                    cx,
                )
                .into_any_element(),
            );
            body.extend(
                outgoing
                    .iter()
                    .map(|row| self.request_row(row, false, now, touch, cx)),
            );
        }
        body
    }

    fn blocked_body(&self, touch: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.view.blocked.is_empty() {
            return vec![
                empty_state(
                    "friends-blocked-empty",
                    LoungeIcon::Ban,
                    FriendsTab::Blocked.empty().0,
                    FriendsTab::Blocked.empty().1,
                    None,
                    cx,
                )
                .into_any_element(),
            ];
        }
        let rows = friends_list(&self.view, FriendsTab::Blocked, &self.query).blocked;
        if rows.is_empty() {
            return vec![self.no_match(cx)];
        }
        let mut body = vec![section_label(
            self.key("blocked-count").into(),
            "Blocked".into(),
            Some(rows.len()),
            None,
            cx,
        )];
        let server = self.drawing.clone();
        for row in rows {
            let name = user_name(&row.user);
            let user_id = row.user.id.clone();
            let key = self.key(&row.user.id);
            let unblock = Button::new(
                SharedString::from(format!("blocked-unblock-{key}")),
                "Unblock",
            )
            .accessibility_label(format!("Unblock {name}"))
            .soft()
            .size(if touch {
                ControlSize::Md
            } else {
                ControlSize::Sm
            })
            .loading(row.busy)
            .on_click(cx.listener({
                let server = server.clone();
                move |_, _, _, cx| {
                    let event = FriendsEvent::Unblock {
                        user_id: user_id.clone(),
                    };
                    cx.emit(event.on(server.clone()))
                }
            }))
            .into_any_element();
            body.push(person_row(
                SharedString::from(format!("blocked-{key}")),
                &row.user,
                None,
                format!("@{}", row.user.username),
                row.busy,
                touch,
                vec![unblock],
                None,
                server.as_ref(),
                cx,
            ));
        }
        body
    }

    fn confirm_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let confirming = self.confirming.clone()?;
        let server = self.confirming_on.clone();
        let (confirm, cancel) = (cx.weak_entity(), cx.weak_entity());
        let (dialog, event) = match confirming {
            Confirming::Remove {
                friendship_id,
                name,
            } => (
                Confirm {
                    id: "friend-remove",
                    title: "Remove friend",
                    message: format!("Remove {name} from your friends?"),
                    confirm: "Remove friend",
                    busy: false,
                },
                FriendsEvent::Remove { friendship_id },
            ),
            Confirming::Block { user_id, name } => (
                Confirm {
                    id: "friend-block",
                    title: "Block",
                    message: format!("Block {name}? They'll be removed from your friends."),
                    confirm: "Block",
                    busy: false,
                },
                FriendsEvent::Block { user_id },
            ),
        };
        Some(
            dialog
                .dialog(
                    move |_, cx| {
                        confirm
                            .update(cx, |panel, cx| {
                                panel.confirming = None;
                                cx.emit(event.clone().on(server.clone()));
                                cx.notify();
                            })
                            .ok();
                    },
                    move |_, cx| {
                        cancel
                            .update(cx, |panel, cx| {
                                panel.confirming = None;
                                cx.notify();
                            })
                            .ok();
                    },
                    cx,
                )
                .into_any_element(),
        )
    }

    /// A row's id, apart from the same one on another server.
    fn key(&self, id: &str) -> String {
        match &self.drawing {
            Some(server) => format!("{server}-{id}"),
            None => id.to_owned(),
        }
    }

    fn tab_body(&self, tab: FriendsTab, touch: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match tab {
            FriendsTab::Online | FriendsTab::All => self.friends_body(tab, touch, cx),
            FriendsTab::Pending => self.requests_body(touch, cx),
            FriendsTab::Blocked => self.blocked_body(touch, cx),
        }
    }

    /// The tab over several servers: each with something to show, under its heading. A search
    /// filters what is loaded and sends nothing.
    fn grouped_body(&mut self, touch: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let tab = self.tab;
        let lists = |list: semaphore_core::friends::FriendsList| {
            !list.friends.is_empty()
                || !list.incoming.is_empty()
                || !list.outgoing.is_empty()
                || !list.blocked.is_empty()
        };
        // Nothing anywhere: the tab's own empty state, as with one server.
        if !lists(friends_list(&self.view, tab, "")) && !self.servers.iter().any(unsettled) {
            return self.tab_body(tab, touch, cx);
        }
        let mut body = Vec::new();
        for server in self.servers.clone() {
            let status = &server.friends.server;
            let view = &server.friends.view;
            let shown = lists(friends_list(view, tab, &self.query));
            if !shown && !unsettled(&server) {
                continue;
            }
            let heading = ServerHeading::new(server.mark.clone())
                .username(server.username.clone())
                .state(status.state.label());
            body.push(
                div()
                    .id(SharedString::from(format!("friends-server-{}", status.id)))
                    .child(heading)
                    .into_any_element(),
            );
            if !shown {
                let line = match view.state {
                    LoadState::Failed { .. } => "Couldn't load friends",
                    _ => "Loading friends…",
                };
                body.push(
                    text(Variant::Body2, line)
                        .px(spacing(1.5))
                        .py(spacing(1.))
                        .text_color(cx.sem().role.text_secondary)
                        .into_any_element(),
                );
                if matches!(view.state, LoadState::Failed { .. }) {
                    body.push(
                        Button::new(
                            SharedString::from(format!("friends-retry-{}", status.id)),
                            "Try again",
                        )
                        .text()
                        .size(ControlSize::Sm)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(FriendsEvent::Retry)))
                        .into_any_element(),
                    );
                }
                continue;
            }
            let all = std::mem::replace(&mut self.view, view.clone());
            let instance = std::mem::replace(&mut self.instance, server.instance.clone().into());
            self.drawing = Some(status.id.clone());
            body.extend(self.tab_body(tab, touch, cx));
            self.drawing = None;
            self.instance = instance;
            self.view = all;
        }
        if body.is_empty() {
            return vec![self.no_match(cx)];
        }
        body
    }

    fn header(&self, touch: bool, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let selected = if self.adding {
            // No tab is "here" while Add friend is open.
            usize::MAX
        } else {
            FriendsTab::ALL
                .iter()
                .position(|tab| *tab == self.tab)
                .unwrap_or(0)
        };
        let incoming = self.view.incoming.len() as u32;
        let items: Vec<TabItem> = FriendsTab::ALL
            .iter()
            .map(|tab| {
                let item = TabItem::new(tab.label());
                if *tab == FriendsTab::Pending {
                    item.badge(incoming)
                } else {
                    item
                }
            })
            .collect();
        let tabs = Tabs::items("friends-tabs", items, selected)
            .segmented()
            .on_select({
                let view = cx.weak_entity();
                move |index, _, cx| {
                    if let Some(tab) = FriendsTab::ALL.get(index).copied() {
                        view.update(cx, |panel, cx| panel.set_tab(tab, cx)).ok();
                    }
                }
            });
        // "You are here": a ring round the button while Add friend is open.
        let ring = |child: AnyElement| {
            div()
                .flex_shrink_0()
                .p(px(2.))
                .rounded(px(RADIUS_FULL))
                .border_2()
                .border_color(if self.adding {
                    sem.role.accent
                } else {
                    gpui_kit::transparent_black()
                })
                .child(child)
        };
        let title = |icon: bool| {
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(spacing(1.5))
                .when(icon, |title| {
                    title.child(
                        div()
                            .size(px(32.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(sem.role.text.opacity(0.06))
                            .child(
                                Icon::new(LoungeIcon::Users)
                                    .size(ICON_LG)
                                    .color(sem.role.text_secondary),
                            ),
                    )
                })
                .child(
                    text(Variant::H5, "Friends")
                        .font_weight(FontWeight(700.))
                        .text_color(sem.role.text),
                )
        };
        if touch {
            // A phone: the title and a round Add friend, then the tabs across the width.
            let add = IconButton::new("friends-add", LoungeIcon::UserPlus, "Add friend")
                .variant(IconButtonVariant::Primary)
                .size(ControlSize::Lg)
                .on_click(cx.listener(|panel, _, window, cx| panel.open_add(window, cx)));
            return div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(spacing(1.))
                .px(spacing(2.))
                .pt(spacing(1.5))
                .pb(spacing(1.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(title(false))
                        .child(ring(add.into_any_element())),
                )
                .child(tabs.full_width());
        }
        let add = self.add_friend_button("friends-add", cx);
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(spacing(1.5))
            .px(spacing(2.))
            .pt(spacing(1.5))
            .pb(spacing(1.))
            .child(title(true).child(div().w(px(1.)).h(px(20.)).bg(sem.role.hairline)))
            .child(div().flex_1().min_w_0().child(tabs.bare()))
            .child(ring(add.into_any_element()))
    }
}

impl Render for FriendsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let touch = is_phone(window);
        let search = self.search_field(window, cx);
        let add = self.adding.then(|| self.add_form(window, cx));
        let header = self.header(touch, cx);
        let placeholder = self.tab.search_placeholder();
        // Nothing to search on an empty tab: its empty state says so.
        let something = match self.tab {
            FriendsTab::Online | FriendsTab::All => !self.view.friends.is_empty(),
            FriendsTab::Pending => !self.view.incoming.is_empty() || !self.view.outgoing.is_empty(),
            FriendsTab::Blocked => !self.view.blocked.is_empty(),
        };
        let search =
            (!self.adding && something && self.view.state == LoadState::Ready).then(|| {
                div().px(spacing(2.)).pb(spacing(0.5)).child(
                    TextField::new("friends-search", &search, "Search")
                        .label_hidden()
                        .shape(FieldShape::Round)
                        .start_icon(LoungeIcon::Search)
                        .placeholder(placeholder),
                )
            });
        let body: Vec<AnyElement> = match (&self.view.state, add) {
            (_, Some(add)) => vec![add.into_any_element()],
            (LoadState::Loading, None) => vec![
                div()
                    .id("friends-loading")
                    .test_support()
                    .role(Role::ProgressIndicator)
                    .aria_label("Loading friends")
                    .p(spacing(1.5))
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .children((0..5usize).map(|index| {
                        div()
                            .flex()
                            .items_center()
                            .gap(spacing(1.5))
                            .child(Skeleton::circle(
                                ("friend-loading-face", index),
                                AvatarSize::Lg,
                            ))
                            .child(
                                Skeleton::text(("friend-loading-name", index), 1)
                                    .width(relative(0.4))
                                    .line(crate::kit::SkeletonLine::Meta),
                            )
                    }))
                    .into_any_element(),
            ],
            (LoadState::Failed { .. }, None) => vec![error_block_lounge(
                "friends-retry",
                "Couldn't load friends",
                "Check your connection and try again.",
                cx.listener(|_, _, _, cx| cx.emit(FriendsEvent::Retry)),
                cx,
            )],
            (LoadState::Ready, None) if self.servers.is_empty() => {
                self.tab_body(self.tab, touch, cx)
            }
            (LoadState::Ready, None) => self.grouped_body(touch, cx),
        };
        // The servers whose friends can't be read, on one line over the list.
        let notice = semaphore_core::servers::merge::servers_notice(
            self.servers.iter().map(|server| &server.friends.server),
        )
        .map(|notice| {
            div()
                .id("friends-servers-notice")
                .test_support()
                .role(Role::Status)
                .aria_label(notice.clone())
                .px(spacing(2.))
                .pb(spacing(0.5))
                .child(
                    text(Variant::Body2, notice)
                        .whitespace_normal()
                        .text_color(cx.sem().role.text_secondary),
                )
        });
        let confirm = self.confirm_dialog(cx);
        div()
            .id("friends-panel")
            .test_support()
            .role(Role::Region)
            .aria_label("Friends")
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(notice)
            .children(search)
            .child(
                div()
                    .id("friends-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(spacing(1.))
                    .pb(spacing(2.))
                    .flex()
                    .flex_col()
                    .children(body),
            )
            .children(confirm)
    }
}

/// A server that is reached but hasn't listed its friends: its group says so.
fn unsettled(server: &FriendsServer) -> bool {
    server.me.is_some()
        && server.friends.server.state == ServerState::Online
        && server.friends.view.state != LoadState::Ready
}

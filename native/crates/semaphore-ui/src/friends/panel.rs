//! `FriendsPanel` drawn: the header (title, tabs, Add friend), the search, and the tab's list.

use super::{Confirming, FriendsEvent, FriendsPanel, FriendsTab};
use crate::community_settings::common::Confirm;
use crate::dms::face::user_face;
use crate::dms::names::user_name;
use crate::kit::{
    AvatarSize, Button, ControlSize, FieldShape, Icon, IconButton, IconButtonVariant, Menu,
    MenuItem, Skeleton, TabItem, Tabs, TextField, Variant, spacing, text,
};
use crate::messages::TimeFormat;
use crate::panel::common::{error_block_lounge, is_phone};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{FriendRequestRow, FriendRow, LoadState, UserView};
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

/// Whether `user` matches what was typed in the list's search: their name or username, any case.
fn matches(user: &UserView, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let query = query.to_lowercase();
    user.username.to_lowercase().contains(&query)
        || user
            .display_name
            .as_deref()
            .is_some_and(|name| name.to_lowercase().contains(&query))
}

/// The friends a tab lists, in the server's order: everyone for All, the online ones (idle
/// included) for Online, and only those matching `query`.
pub fn filter_friends(rows: &[FriendRow], online_only: bool, query: &str) -> Vec<FriendRow> {
    rows.iter()
        .filter(|row| !online_only || row.online)
        .filter(|row| matches(&row.user, query))
        .cloned()
        .collect()
}

/// A list section's heading: "Incoming 2", or an instance with its dot and count.
pub(crate) fn section_label(
    id: &'static str,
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
    online: Option<bool>,
    secondary: String,
    busy: bool,
    touch: bool,
    actions: Vec<AnyElement>,
    on_click: Option<RowClick>,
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
        .child(user_face(user, AvatarSize::Lg, online, cx))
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
        let id = row.friendship_id.clone();
        let user_id = row.user.id.clone();
        let busy = row.busy;
        let secondary = if row.online {
            row.status.clone().unwrap_or_else(|| "Online".to_owned())
        } else {
            last_seen(now, row.last_seen_ms)
        };
        let message = IconButton::new(
            ElementId::Name(format!("friend-message-{id}").into()),
            LoungeIcon::MessageSquare,
            format!("Message {name}"),
        )
        .variant(IconButtonVariant::Soft)
        .size(Self::control(touch))
        .color(sem.role.text_secondary)
        .disabled(busy)
        .on_click(cx.listener({
            let user_id = user_id.clone();
            move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(FriendsEvent::Message {
                    user_id: user_id.clone(),
                })
            }
        }));
        let menu_open = self.menu.as_deref() == Some(id.as_str());
        let more = IconButton::new(
            ElementId::Name(format!("friend-more-{id}").into()),
            LoungeIcon::Ellipsis,
            format!("More for {name}"),
        )
        .variant(IconButtonVariant::Soft)
        .size(Self::control(touch))
        .color(sem.role.text_secondary)
        .selected(menu_open)
        .disabled(busy)
        .on_click(cx.listener({
            let id = id.clone();
            move |panel, _, _, cx| {
                cx.stop_propagation();
                panel.menu = if panel.menu.as_deref() == Some(id.as_str()) {
                    None
                } else {
                    Some(id.clone())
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
        let on_click: RowClick = Box::new(cx.listener(move |_, _, _, cx| {
            cx.emit(FriendsEvent::Message {
                user_id: user_id.clone(),
            })
        }));
        person_row(
            SharedString::from(format!("friend-{id}")),
            &row.user,
            Some(row.online),
            secondary,
            busy,
            touch,
            actions,
            Some(on_click),
            cx,
        )
    }

    fn friend_menu(&self, row: &FriendRow, touch: bool, cx: &mut Context<Self>) -> AnyElement {
        let name = user_name(&row.user);
        let id = row.friendship_id.clone();
        let user_id = row.user.id.clone();
        let height = if touch { 48. } else { 36. };
        let (profile, remove, block, close) = (
            cx.weak_entity(),
            cx.weak_entity(),
            cx.weak_entity(),
            cx.weak_entity(),
        );
        let items = vec![
            MenuItem::new(format!("friend-profile-{id}"), "View profile", {
                let user_id = user_id.clone();
                move |_, cx| {
                    profile
                        .update(cx, |panel, cx| {
                            panel.menu = None;
                            cx.emit(FriendsEvent::OpenProfile {
                                user_id: user_id.clone(),
                            });
                            cx.notify();
                        })
                        .ok();
                }
            })
            .icon(LoungeIcon::User)
            .min_height(height),
            MenuItem::new(format!("friend-remove-{id}"), "Remove friend", {
                let (id, name) = (id.clone(), name.clone());
                move |_, cx| {
                    remove
                        .update(cx, |panel, cx| {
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
            MenuItem::new(format!("friend-block-{id}"), "Block", {
                let name = name.clone();
                move |_, cx| {
                    block
                        .update(cx, |panel, cx| {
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
                ElementId::Name(format!("request-{key}-{id}").into()),
                icon,
                label,
            )
            .variant(IconButtonVariant::Soft)
            .size(Self::control(touch))
            .color(color)
            .disabled(busy)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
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
            SharedString::from(format!("request-{id}")),
            &row.user,
            None,
            secondary,
            busy,
            touch,
            actions,
            None,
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
        text(
            Variant::Body2,
            format!("No one matches \u{201c}{}\u{201d}.", self.query),
        )
        .px(spacing(1.5))
        .py(spacing(2.))
        .text_color(cx.sem().role.text_secondary)
        .into_any_element()
    }

    fn friends_body(
        &self,
        online_only: bool,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.view.friends.is_empty() {
            return vec![
                empty_state(
                    "friends-empty",
                    LoungeIcon::Users,
                    "No friends yet",
                    "Add someone by their username and they'll show up here once they accept.",
                    Some(
                        self.add_friend_button("friends-empty-add", cx)
                            .into_any_element(),
                    ),
                    cx,
                )
                .into_any_element(),
            ];
        }
        let rows = filter_friends(&self.view.friends, online_only, &self.query);
        if rows.is_empty() {
            if !self.query.is_empty() {
                return vec![self.no_match(cx)];
            }
            return vec![
                empty_state(
                    "friends-online-empty",
                    LoungeIcon::Smile,
                    "No friends online",
                    "Nobody's around right now. Friends show up here when they come online.",
                    None,
                    cx,
                )
                .into_any_element(),
            ];
        }
        let now = self.clock.now_ms();
        let instance = if self.instance.is_empty() {
            "Friends".to_owned()
        } else {
            self.instance.to_string()
        };
        let mut body = vec![
            section_label(
                "friends-group",
                instance,
                Some(rows.len()),
                Some(cx.sem().role.positive),
                cx,
            )
            .into_any_element(),
        ];
        body.extend(rows.iter().map(|row| self.friend_row(row, now, touch, cx)));
        body
    }

    fn requests_body(&self, touch: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.view.incoming.is_empty() && self.view.outgoing.is_empty() {
            return vec![
                empty_state(
                    "friends-pending-empty",
                    LoungeIcon::History,
                    "No pending requests",
                    "Requests you send and receive wait here until someone answers.",
                    None,
                    cx,
                )
                .into_any_element(),
            ];
        }
        let now = self.clock.now_ms();
        let keep = |rows: &[FriendRequestRow]| -> Vec<FriendRequestRow> {
            rows.iter()
                .filter(|row| matches(&row.user, &self.query))
                .cloned()
                .collect()
        };
        let (incoming, outgoing) = (keep(&self.view.incoming), keep(&self.view.outgoing));
        if incoming.is_empty() && outgoing.is_empty() {
            return vec![self.no_match(cx)];
        }
        let mut body = Vec::new();
        if !incoming.is_empty() {
            body.push(
                section_label(
                    "requests-incoming",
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
                    "requests-sent",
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
                    "You haven't blocked anyone",
                    "People you block show up here. You can unblock them at any time.",
                    None,
                    cx,
                )
                .into_any_element(),
            ];
        }
        let rows: Vec<_> = self
            .view
            .blocked
            .iter()
            .filter(|row| matches(&row.user, &self.query))
            .cloned()
            .collect();
        if rows.is_empty() {
            return vec![self.no_match(cx)];
        }
        let mut body = vec![
            section_label(
                "blocked-count",
                "Blocked".into(),
                Some(rows.len()),
                None,
                cx,
            )
            .into_any_element(),
        ];
        for row in rows {
            let name = user_name(&row.user);
            let user_id = row.user.id.clone();
            let unblock = Button::new(
                SharedString::from(format!("blocked-unblock-{}", row.user.id)),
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
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(FriendsEvent::Unblock {
                    user_id: user_id.clone(),
                })
            }))
            .into_any_element();
            body.push(person_row(
                SharedString::from(format!("blocked-{}", row.user.id)),
                &row.user,
                None,
                format!("@{}", row.user.username),
                row.busy,
                touch,
                vec![unblock],
                None,
                cx,
            ));
        }
        body
    }

    fn confirm_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let confirming = self.confirming.clone()?;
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
                                cx.emit(event.clone());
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
        if touch || !self.show_title {
            // A phone, or a narrow column with no title of its own (the DM sidebar): the title and
            // a round Add friend, then the tabs across the width.
            let add = IconButton::new("friends-add", LoungeIcon::UserPlus, "Add friend")
                .variant(IconButtonVariant::Primary)
                .size(if touch {
                    ControlSize::Lg
                } else {
                    ControlSize::Md
                })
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
                        .children(self.show_title.then(|| title(false)))
                        .when(!self.show_title, |row| row.justify_end())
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
            .children(
                self.show_title
                    .then(|| title(true).child(div().w(px(1.)).h(px(20.)).bg(sem.role.hairline))),
            )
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
        let placeholder = match self.tab {
            FriendsTab::Pending => "Search requests",
            FriendsTab::Blocked => "Search blocked users",
            _ => "Search friends",
        };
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
            (LoadState::Ready, None) => match self.tab {
                FriendsTab::Online => self.friends_body(true, touch, cx),
                FriendsTab::All => self.friends_body(false, touch, cx),
                FriendsTab::Pending => self.requests_body(touch, cx),
                FriendsTab::Blocked => self.blocked_body(touch, cx),
            },
        };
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

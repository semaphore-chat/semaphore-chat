//! US2: the notifications page (`/notifications`), the centre's list full width with a title, the
//! All / Unread filter, "Mark all read", dismiss and "Load more", after
//! `pages/NotificationsPage.tsx` and `NotificationList.tsx`. It emits the centre's events.
//!
//! Frozen by the UI freeze: the public API below (`new`, the setters and `NotificationsPageEvent`) is what the app
//! wiring lane builds against while US2 draws the screen; change it only with the coordinator.

use super::{NotificationEvent, kind_label, notification_label};
use crate::dms::face::user_face;
use crate::dms::names::{last_message_time, user_name};
use crate::kit::{
    Button, ButtonSize, Icon, IconButton, Skeleton, Tabs, Variant, spacing, text, with_tip,
};
use crate::messages::TimeFormat;
use crate::panel::PanelClock;
use crate::panel::common::{error_block_lounge, is_phone, preview_text};
use crate::theme::SemTheme;
use gpui_kit::base;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{LoadState, NotificationKind, NotificationList, NotificationRow};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{
    BORDER_SELECTED, DENSITY_TOUCH_LIST_ROW_MD, ICON_MD, ICON_XL, ICON_XS, SPACE_SM, SPACE_XS,
};

/// `PAGE_FEED_MAX_WIDTH`: the web's list pages cap their column here.
const PAGE_WIDTH: f32 = 960.;

#[derive(Debug, Clone, PartialEq)]
pub enum NotificationsPageEvent {
    /// Every action is the centre's (`NotificationEvent`), handled the same way.
    Notification(super::NotificationEvent),
}

/// Which rows the page shows: the Unread tab hides the ones already read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Filter {
    #[default]
    All,
    Unread,
}

impl Filter {
    fn index(self) -> usize {
        match self {
            Filter::All => 0,
            Filter::Unread => 1,
        }
    }
}

pub struct NotificationsPage {
    list: NotificationList,
    clock: PanelClock,
    time: TimeFormat,
    filter: Filter,
}

impl EventEmitter<NotificationsPageEvent> for NotificationsPage {}

impl NotificationsPage {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            list: NotificationList::default(),
            clock: PanelClock::default(),
            time: TimeFormat::default(),
            filter: Filter::All,
        }
    }

    /// `Core::notifications()`.
    pub fn set_list(&mut self, list: NotificationList, cx: &mut Context<Self>) {
        self.list = list;
        cx.notify();
    }

    /// What "2 hours ago" is measured from.
    pub fn set_clock(&mut self, clock: PanelClock, cx: &mut Context<Self>) {
        self.clock = clock;
        cx.notify();
    }

    /// The zone dates are written in.
    pub fn set_time(&mut self, time: TimeFormat, cx: &mut Context<Self>) {
        self.time = time;
        cx.notify();
    }

    /// A story's filter tab, without an owner to press it.
    #[cfg(feature = "stories")]
    pub(crate) fn show_tab(&mut self, unread: bool, cx: &mut Context<Self>) {
        self.filter = if unread { Filter::Unread } else { Filter::All };
        cx.notify();
    }

    /// The rows the open tab shows: the Unread tab leaves the read ones out.
    fn visible_rows(&self) -> Vec<NotificationRow> {
        self.list
            .rows
            .iter()
            .filter(|row| self.filter == Filter::All || !row.read)
            .cloned()
            .collect()
    }

    fn face(&self, row: &NotificationRow, cx: &App) -> Div {
        let sem = cx.sem();
        // A read row's badge is neutral, an unread one the accent; each with its on-colour.
        let (tint, ink) = if row.read {
            (sem.role.fill, sem.role.text_secondary)
        } else {
            (sem.role.accent, sem.role.on_accent)
        };
        let icon = kind_icon(row.kind);
        div()
            .relative()
            .flex_shrink_0()
            .child(user_face(&row.author, crate::kit::AvatarSize::Lg, None, cx))
            .child(with_tip(
                div()
                    .id(SharedString::from(format!("notification-kind-{}", row.id)))
                    .absolute()
                    .bottom(px(-SPACE_XS))
                    .right(px(-SPACE_XS))
                    .size(px(ICON_MD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border(px(BORDER_SELECTED))
                    .border_color(sem.role.surface)
                    .bg(tint)
                    .child(Icon::new(icon).size(ICON_XS).color(ink)),
                kind_label(row.kind),
            ))
    }

    fn row(
        &self,
        row: &NotificationRow,
        now_ms: i64,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let unread = !row.read;
        let id = row.id.clone();
        let author = user_name(&row.author);
        // The channel is in the row's accessible name; the line keeps the web's short label.
        let label_line = kind_label(row.kind);
        let preview = preview_text(&row.preview, Some(100));
        let when = last_message_time(now_ms, row.created_at_ms);
        // The page knows the zone dates are written in, so the time carries the exact one.
        let at = format!(
            "{} at {}",
            self.time.day_label(row.created_at_ms),
            self.time.clock(row.created_at_ms)
        );
        let (hover, unread_bg) = (
            sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER),
            sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER),
        );
        let open = {
            let id = id.clone();
            let link = row.link.clone();
            let parent = row.parent_message_id.clone();
            cx.listener(move |_, _, _, cx| {
                if unread {
                    cx.emit(NotificationsPageEvent::Notification(
                        NotificationEvent::MarkRead { id: id.clone() },
                    ));
                }
                cx.emit(NotificationsPageEvent::Notification(
                    NotificationEvent::Open {
                        notification_id: id.clone(),
                        link: link.clone(),
                        parent_message_id: parent.clone(),
                    },
                ));
            })
        };
        // A phone's row is narrower than the panel's, and tapping it already marks it read: the
        // check would only squeeze the name. Dismiss stays, since it is the only way to clear one.
        let action_size = if touch {
            crate::kit::ControlSize::Lg
        } else {
            crate::kit::ControlSize::Md
        };
        let mark = (unread && !touch).then(|| {
            let id = id.clone();
            IconButton::new(
                ElementId::Name(format!("notification-read-{id}").into()),
                LoungeIcon::Check,
                "Mark as read",
            )
            .size(action_size)
            .color(sem.role.text_secondary)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(NotificationsPageEvent::Notification(
                    NotificationEvent::MarkRead { id: id.clone() },
                ));
            }))
        });
        let dismiss = IconButton::new(
            ElementId::Name(format!("notification-dismiss-{id}").into()),
            LoungeIcon::X,
            "Dismiss",
        )
        .size(action_size)
        .color(sem.role.text_secondary)
        .on_click(cx.listener({
            let id = id.clone();
            move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(NotificationsPageEvent::Notification(
                    NotificationEvent::Dismiss { id: id.clone() },
                ));
            }
        }));
        div()
            .w_full()
            .flex()
            .items_center()
            .pr(spacing(1.))
            .when(unread, |row| row.bg(unread_bg))
            .child(
                base::Button::new(ElementId::Name(format!("notification-{id}").into()))
                    .accessibility_label(notification_label(row, now_ms))
                    .flex_1()
                    .min_w_0()
                    .min_h(px(DENSITY_TOUCH_LIST_ROW_MD))
                    .px(spacing(2.))
                    .py(spacing(1.))
                    .flex()
                    .items_center()
                    .gap(spacing(1.5))
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .focus_visible(move |style| style.bg(hover))
                    .child(self.face(row, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(spacing(0.25))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(spacing(0.75))
                                    .min_w_0()
                                    .child(
                                        // The name stays (to a point) and the label gives way, as
                                        // in the panel: who it was says more than what they did.
                                        text(Variant::Body1, author)
                                            .flex_shrink_0()
                                            .max_w(relative(0.55))
                                            .truncate()
                                            .font_weight(FontWeight(if unread {
                                                700.
                                            } else {
                                                500.
                                            }))
                                            .text_color(sem.role.text),
                                    )
                                    .child(
                                        text(Variant::Body2, label_line)
                                            .min_w_0()
                                            .truncate()
                                            .text_color(sem.role.text_secondary),
                                    )
                                    .child(with_tip(
                                        text(Variant::Caption, when)
                                            .id(ElementId::Name(
                                                format!("notification-time-{id}").into(),
                                            ))
                                            .ml_auto()
                                            .pl(px(SPACE_SM))
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .text_color(if unread {
                                                sem.role.text
                                            } else {
                                                sem.role.text_secondary
                                            })
                                            .when(unread, |time| {
                                                time.font_weight(FontWeight(600.))
                                            }),
                                        at,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(spacing(1.))
                                    .min_w_0()
                                    .child(
                                        text(
                                            Variant::Body2,
                                            if preview.is_empty() {
                                                "\u{a0}".to_owned()
                                            } else {
                                                preview
                                            },
                                        )
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(
                                            if unread {
                                                sem.role.text
                                            } else {
                                                sem.role.text_secondary
                                            },
                                        ),
                                    )
                                    .when(unread, |line| {
                                        line.child(
                                            div()
                                                .size(px(SPACE_SM))
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .bg(sem.role.accent),
                                        )
                                    }),
                            ),
                    )
                    .on_click(open),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .children(mark)
                    .child(dismiss),
            )
            .into_any_element()
    }

    /// What the tab shows: the skeleton, the error, the empty line or the rows.
    fn body(&self, touch: bool, cx: &mut Context<Self>) -> AnyElement {
        let now = self.clock.now_ms();
        let unread_tab = self.filter == Filter::Unread;
        match &self.list.state {
            LoadState::Loading => div()
                .id("notifications-loading")
                .test_support()
                .role(Role::ProgressIndicator)
                .aria_label("Loading notifications")
                .p(spacing(2.))
                .flex()
                .flex_col()
                .gap(spacing(2.))
                .children((0..8usize).map(|index| {
                    div()
                        .flex()
                        .items_center()
                        .gap(spacing(1.5))
                        .child(Skeleton::circle(
                            ("notification-loading-face", index),
                            crate::kit::AvatarSize::Lg,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(spacing(0.75))
                                .child(
                                    Skeleton::text(("notification-loading-name", index), 1)
                                        .width(relative(0.6))
                                        .line(crate::kit::SkeletonLine::Meta),
                                )
                                .child(
                                    Skeleton::text(("notification-loading-text", index), 1)
                                        .width(relative(0.9))
                                        .line(crate::kit::SkeletonLine::Small),
                                ),
                        )
                }))
                .into_any_element(),
            LoadState::Failed { .. } => error_block_lounge(
                "notifications-retry",
                "Couldn't load notifications",
                "Check your connection and try again.",
                cx.listener(|_, _, _, cx| {
                    cx.emit(NotificationsPageEvent::Notification(
                        NotificationEvent::Retry,
                    ))
                }),
                cx,
            ),
            LoadState::Ready => {
                let rows = self.visible_rows();
                if rows.is_empty() {
                    return div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .pt(spacing(4.))
                        .child(empty_lounge(
                            LoungeIcon::Bell,
                            if unread_tab {
                                "No unread notifications"
                            } else {
                                "No notifications"
                            },
                            if unread_tab {
                                "You're all caught up."
                            } else {
                                "You'll see mentions, replies, and direct messages here."
                            },
                            cx,
                        ))
                        .child(
                            Button::new("notifications-refresh", "Refresh")
                                .soft()
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(NotificationsPageEvent::Notification(
                                        NotificationEvent::Retry,
                                    ))
                                })),
                        )
                        .into_any_element();
                }
                let mut body: Vec<AnyElement> = rows
                    .iter()
                    .map(|row| self.row(row, now, touch, cx))
                    .collect();
                if self.list.has_more {
                    body.push(
                        div()
                            .flex()
                            .justify_center()
                            .p(spacing(2.))
                            .child(
                                Button::new("notifications-more", "Load more")
                                    .soft()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(NotificationsPageEvent::Notification(
                                            NotificationEvent::LoadMore,
                                        ))
                                    })),
                            )
                            .into_any_element(),
                    );
                }
                div()
                    .id("notifications-list")
                    .test_support()
                    .role(Role::List)
                    .aria_label("Notifications")
                    .w_full()
                    .flex()
                    .flex_col()
                    .children(body)
                    .into_any_element()
            }
        }
    }
}

fn kind_icon(kind: NotificationKind) -> LoungeIcon {
    match kind {
        NotificationKind::Mention | NotificationKind::MentionEveryone => LoungeIcon::AtSign,
        NotificationKind::DirectMessage => LoungeIcon::MessageSquare,
        NotificationKind::ChannelMessage => LoungeIcon::Hash,
        NotificationKind::ThreadReply => LoungeIcon::Reply,
        NotificationKind::IncomingCall => LoungeIcon::Phone,
    }
}

/// The list's empty state with one of the design system's icons.
fn empty_lounge(icon: LoungeIcon, title: &'static str, hint: &'static str, cx: &App) -> Div {
    let sem = cx.sem();
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(spacing(0.5))
        .py(spacing(4.))
        .px(spacing(2.))
        .child(Icon::new(icon).size(ICON_XL).color(sem.role.text_dim))
        .child(text(Variant::Body2, title).text_color(sem.role.text_secondary))
        .child(text(Variant::Caption, hint).text_color(sem.role.text_secondary))
}

impl Render for NotificationsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let touch = is_phone(window);
        let sem = cx.sem().clone();
        let ready = matches!(self.list.state, LoadState::Ready);
        let unread = self.list.unread_count;
        let tabs = Tabs::new(
            "notifications-tabs",
            vec![SharedString::from("All"), SharedString::from("Unread")],
            self.filter.index(),
        )
        .on_select({
            let view = cx.weak_entity();
            move |index, _, cx| {
                view.update(cx, |page, cx| {
                    let filter = if index == 1 {
                        Filter::Unread
                    } else {
                        Filter::All
                    };
                    if page.filter != filter {
                        page.filter = filter;
                        cx.notify();
                    }
                })
                .ok();
            }
        });
        let mark_all = (ready && unread > 0).then(|| {
            div()
                .flex_shrink_0()
                .flex()
                .justify_end()
                .px(spacing(1.))
                .py(spacing(0.5))
                .child(
                    Button::new("notifications-mark-all", "Mark all as read")
                        .text()
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(NotificationsPageEvent::Notification(
                                NotificationEvent::MarkAllRead,
                            ))
                        })),
                )
        });
        let body = self.body(touch, cx);
        div()
            .id("notifications-page")
            .test_support()
            .role(Role::Region)
            .aria_label("Notifications")
            .size_full()
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(sem.role.text)
            .child(
                div()
                    .w_full()
                    .max_w(px(PAGE_WIDTH))
                    .mx_auto()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .p(spacing(if touch { 2. } else { 3. }))
                    .child(
                        div().mb(spacing(3.)).child(
                            text(Variant::H5, "Notifications")
                                .font_weight(FontWeight(700.))
                                .text_color(sem.role.text),
                        ),
                    )
                    .child(
                        // The tabs' own rule ends with them; this one carries it across the page.
                        div()
                            .w_full()
                            .border_b_1()
                            .border_color(sem.role.hairline)
                            .child(tabs),
                    )
                    .children(mark_all)
                    .child(
                        div()
                            .id("notifications-page-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .child(body),
                    ),
            )
    }
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    super::stories::page_stories()
}

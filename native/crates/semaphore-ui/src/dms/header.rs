//! The conversation header, after `DMChatHeader.tsx`. US2 adds a group's overflow menu: "Add people"
//! and "Leave group" (the latter behind a confirm).

use super::names::{dm_name, dm_title};
use super::{DmHeader, DmHeaderEvent, DmHeaderState};
use crate::community_settings::common::Confirm;
use crate::kit::with_tip;
use crate::kit::{Menu, MenuItem, Skeleton, Variant, spacing, text};
use crate::panel::common::{icon_button, is_phone, untipped_icon_button};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;

impl DmHeader {
    /// The conversation's name, when it is a group that has one.
    fn group_name(&self) -> Option<String> {
        match &self.state {
            DmHeaderState::Ready(row) if row.is_group => Some(dm_title(row)),
            _ => None,
        }
    }

    /// US2: "Add people" picked: the owner opens the user picker.
    fn add_people(&mut self, cx: &mut Context<Self>) {
        self.menu_open = false;
        cx.emit(DmHeaderEvent::AddPeople);
        cx.notify();
    }

    /// US2: "Leave group" picked: ask, as the web's ConfirmDialog would.
    fn confirm_leave(&mut self, cx: &mut Context<Self>) {
        self.menu_open = false;
        self.leave_open = true;
        cx.notify();
    }

    /// The overflow button and its menu, below it at the header's end.
    fn group_menu(&self, touch: bool, cx: &mut Context<Self>) -> AnyElement {
        let height = if touch { 48. } else { 36. };
        let add = cx.weak_entity();
        let leave = cx.weak_entity();
        let close = cx.weak_entity();
        let items = vec![
            MenuItem::new("dm-add-people", "Add people", move |_, cx| {
                add.update(cx, |header, cx| header.add_people(cx)).ok();
            })
            .icon(LoungeIcon::UserPlus)
            .min_height(height),
            MenuItem::new("dm-leave", "Leave group", move |_, cx| {
                leave.update(cx, |header, cx| header.confirm_leave(cx)).ok();
            })
            .icon(LoungeIcon::LogOut)
            .destructive()
            .min_height(height),
        ];
        div()
            .relative()
            .flex_shrink_0()
            .child(
                untipped_icon_button(
                    "dm-header-more",
                    LoungeIcon::EllipsisVertical,
                    "Conversation actions",
                    touch,
                    cx.sem().role.text_secondary,
                    cx,
                )
                .selected(self.menu_open)
                .when(!self.menu_open, |button| {
                    with_tip(button, "Conversation actions")
                })
                .on_click(cx.listener(|header, _, _, cx| {
                    header.menu_open = !header.menu_open;
                    cx.notify();
                })),
            )
            .children(self.menu_open.then(|| {
                div()
                    .absolute()
                    .top(px(if touch { 48. } else { 38. }))
                    .right_0()
                    .child(
                        deferred(
                            anchored()
                                .anchor(Anchor::TopRight)
                                .snap_to_window_with_margin(px(8.))
                                .child(
                                    div()
                                        .w(px(220.))
                                        .occlude()
                                        .on_mouse_down_out(cx.listener(|header, _, _, cx| {
                                            header.menu_open = false;
                                            cx.notify();
                                        }))
                                        .child(Menu::new("Conversation actions", items).on_close(
                                            move |_, _, cx| {
                                                close
                                                    .update(cx, |header, cx| {
                                                        header.menu_open = false;
                                                        cx.notify();
                                                    })
                                                    .ok();
                                            },
                                        )),
                                ),
                        )
                        .with_priority(1),
                    )
            }))
            .into_any_element()
    }
}

impl Render for DmHeader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let touch = is_phone(window);
        let sem = cx.sem().clone();
        let back = self.back.then(|| {
            icon_button(
                "dm-header-back",
                LoungeIcon::ArrowLeft,
                "Back to conversations",
                touch,
                sem.role.text_secondary,
                cx,
            )
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DmHeaderEvent::Back)))
        });
        let title: AnyElement = match &self.state {
            DmHeaderState::Loading => div()
                .id("dm-header-loading")
                .test_support()
                .role(Role::ProgressIndicator)
                .aria_label("Loading conversation")
                .w(px(160.))
                .max_w_full()
                .child(
                    Skeleton::text("dm-header-skeleton", 1)
                        .width(relative(1.))
                        .line(crate::kit::SkeletonLine::Body),
                )
                .into_any_element(),
            DmHeaderState::Unavailable => text(Variant::H6, "Conversation unavailable")
                .font_weight(FontWeight(600.))
                .text_color(sem.role.text)
                .truncate()
                .into_any_element(),
            DmHeaderState::Ready(row) => {
                // The names may be cut; "+ N" never is.
                let name = dm_name(row);
                let title = div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .child(
                        text(Variant::H6, name.names)
                            .font_weight(FontWeight(600.))
                            .text_color(sem.role.text)
                            .min_w_0()
                            .truncate(),
                    )
                    .when(name.extra > 0, |line| {
                        line.child(
                            div()
                                .id("dm-header-extra")
                                .test_support()
                                .flex_shrink_0()
                                .child(
                                    text(Variant::H6, format!("+ {}", name.extra))
                                        .whitespace_nowrap()
                                        .font_weight(FontWeight(600.))
                                        .text_color(sem.role.text_secondary),
                                ),
                        )
                    });
                match row.members.first().filter(|_| !row.is_group) {
                    Some(other) => {
                        let user_id = other.id.clone();
                        div()
                            .id("dm-header-title")
                            .test_support()
                            .role(Role::Button)
                            .aria_label(SharedString::from(format!(
                                "View {}'s profile",
                                dm_title(row)
                            )))
                            .min_w_0()
                            .cursor_pointer()
                            .child(title)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(DmHeaderEvent::OpenProfile {
                                    user_id: user_id.clone(),
                                })
                            }))
                            .into_any_element()
                    }
                    None => title.into_any_element(),
                }
            }
        };
        let ready = matches!(self.state, DmHeaderState::Ready(_));
        let view = cx.entity().downgrade();
        let call = self.call.filter(|_| ready).map(|state| {
            let (voice, video) = (view.clone(), view);
            crate::voice::dm_call_controls(
                state,
                crate::voice::DmCallActions {
                    on_voice: std::rc::Rc::new(move |_, cx| {
                        voice
                            .update(cx, |_, cx| cx.emit(DmHeaderEvent::Call { video: false }))
                            .ok();
                    }),
                    on_video: std::rc::Rc::new(move |_, cx| {
                        video
                            .update(cx, |_, cx| cx.emit(DmHeaderEvent::Call { video: true }))
                            .ok();
                    }),
                },
                cx,
            )
        });
        let search = (ready && self.search).then(|| {
            icon_button(
                "dm-header-search",
                LoungeIcon::Search,
                "Search messages",
                touch,
                sem.role.text_secondary,
                cx,
            )
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DmHeaderEvent::Search)))
        });
        let members = (ready && self.members_button).then(|| {
            icon_button(
                "dm-header-members",
                if self.group {
                    LoungeIcon::Users
                } else {
                    LoungeIcon::User
                },
                if self.group { "Members" } else { "Profile" },
                touch,
                sem.role.text_secondary,
                cx,
            )
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DmHeaderEvent::OpenMembers)))
        });
        let more = (ready && self.group).then(|| self.group_menu(touch, cx));
        let leave = (self.group && self.leave_open).then(|| {
            let name = self.group_name().unwrap_or_else(|| "this group".to_owned());
            let confirm = cx.weak_entity();
            let cancel = cx.weak_entity();
            Confirm {
                id: "dm-leave",
                title: "Leave group",
                message: format!("Leave {name}? You won't get its messages."),
                confirm: "Leave group",
                busy: false,
            }
            .dialog(
                move |_, cx| {
                    confirm
                        .update(cx, |header, cx| {
                            header.leave_open = false;
                            cx.emit(DmHeaderEvent::Leave);
                            cx.notify();
                        })
                        .ok();
                },
                move |_, cx| {
                    cancel
                        .update(cx, |header, cx| {
                            header.leave_open = false;
                            cx.notify();
                        })
                        .ok();
                },
                cx,
            )
        });
        div()
            .id("dm-header")
            .test_support()
            .role(Role::Banner)
            .w_full()
            .flex_shrink_0()
            .min_h(px(64.))
            .px(spacing(2.))
            .py(spacing(1.5))
            .flex()
            .items_center()
            .justify_between()
            .gap(spacing(1.))
            .bg(sem.role.surface)
            .border_b_1()
            .border_color(sem.role.hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(spacing(1.5))
                    .children(back)
                    .child(div().flex_1().min_w_0().flex().child(title)),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.))
                    .children(search)
                    .children(call)
                    .children(members)
                    .children(more),
            )
            .children(leave)
    }
}

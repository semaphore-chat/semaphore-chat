//! `ProfileModal` and `ProfilePage` drawn.

use super::header::{HeaderSize, banner, profile_skeleton, profile_text, ringed_avatar};
use super::{FriendAction, ProfileActions, ProfileEvent, ProfileMember, ProfileModal, ProfilePage};
use crate::community_settings::rules::date_label;
use crate::dms::names::user_name;
use crate::kit::{Button, ButtonSize, Icon, IconButton, Paper, Pill, Variant, spacing, text};
use crate::messages::TimeFormat;
use crate::panel::common::{error_block_lounge, is_phone};
use crate::theme::{FONT_FAMILY, SemTheme};
use gpui_kit::base;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{LoadState, Profile, ProfileView};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{ICON_XL, RADIUS_CARD, RADIUS_MD};

/// What a profile view shows, from its `ProfileView`.
pub(crate) enum Shown<'a> {
    Loading,
    NotFound,
    Failed,
    Ready(&'a Profile),
}

pub(crate) fn shown(view: &ProfileView) -> Shown<'_> {
    match (&view.state, &view.profile) {
        (_, Some(profile)) => Shown::Ready(profile),
        (LoadState::Loading, None) => Shown::Loading,
        (LoadState::Failed { error }, None) if error.code == "NOT_FOUND" => Shown::NotFound,
        (LoadState::Failed { .. }, None) => Shown::Failed,
        (LoadState::Ready, None) => Shown::NotFound,
    }
}

/// "Message", "Add Friend" and the like, for someone else's profile.
fn other_actions<V: EventEmitter<ProfileEvent>>(
    user_id: &str,
    actions: ProfileActions,
    small: bool,
    cx: &mut Context<V>,
) -> Vec<AnyElement> {
    let size = if small {
        ButtonSize::Sm
    } else {
        ButtonSize::Md
    };
    let mut out = Vec::new();
    if actions.can_message {
        let user_id = user_id.to_owned();
        out.push(
            Button::new("profile-message", "Message")
                .primary()
                .size(size)
                .full_width()
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(ProfileEvent::Message {
                        user_id: user_id.clone(),
                    })
                }))
                .into_any_element(),
        );
    }
    match actions.friend {
        FriendAction::None => {}
        FriendAction::Add => {
            let user_id = user_id.to_owned();
            out.push(
                Button::new("profile-add-friend", "Add Friend")
                    .soft()
                    .size(size)
                    .full_width()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ProfileEvent::AddFriend {
                            user_id: user_id.clone(),
                        })
                    }))
                    .into_any_element(),
            );
        }
        FriendAction::Pending => out.push(
            Button::new("profile-friend-pending", "Request pending")
                .soft()
                .size(size)
                .full_width()
                .disabled(true)
                .into_any_element(),
        ),
        FriendAction::Friends => out.push(
            div()
                .id("profile-friends")
                .test_support()
                .flex()
                .items_center()
                .child(Pill::new("Friends"))
                .into_any_element(),
        ),
    }
    out
}

/// A section of the card: its caption ("ABOUT ME"'s look), then its content.
fn section(id: &'static str, caption: &'static str, content: impl IntoElement, cx: &App) -> Div {
    let sem = cx.sem();
    div()
        .mt(spacing(2.))
        .flex()
        .flex_col()
        .gap(spacing(0.5))
        .child(
            text(Variant::Caption, caption)
                .font_weight(FontWeight(600.))
                .text_color(sem.role.text_secondary),
        )
        .child(div().id(id).test_support().child(content))
}

/// "MEMBER SINCE" and "ROLES", from the community it was opened in. A member with only the
/// default role has no "ROLES".
fn member_sections(member: &ProfileMember, time: &TimeFormat, cx: &App) -> Div {
    let sem = cx.sem();
    div()
        .flex()
        .flex_col()
        .children(member.joined_at_ms.map(|ms| {
            section(
                "profile-member-since",
                "MEMBER SINCE",
                text(Variant::Body2, date_label(time, ms)).text_color(sem.role.text),
                cx,
            )
        }))
        .when(!member.roles.is_empty(), |sections| {
            sections.child(section(
                "profile-roles",
                "ROLES",
                div()
                    .flex()
                    .flex_wrap()
                    .gap(spacing(0.5))
                    .children(member.roles.iter().map(|role| {
                        Pill::new(role.name.clone())
                            .dot_colour(sem.role_colour(role.colour.as_deref()))
                    })),
                cx,
            ))
        })
}

impl Render for ProfileModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let size = HeaderSize::Modal;
        let width = if is_phone(window) {
            (f32::from(window.viewport_size().width) - 32.).max(0.)
        } else {
            444.
        };
        let close = IconButton::new("profile-close", LoungeIcon::X, "Close")
            .size(crate::kit::ControlSize::Md)
            .color(hsla(0., 0., 1., 1.))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ProfileEvent::Close)));
        let close = div()
            .absolute()
            .top(spacing(1.))
            .right(spacing(1.))
            .rounded_full()
            .bg(hsla(0., 0., 0., 0.5))
            .child(close);
        let body: AnyElement = match shown(&self.view) {
            Shown::Loading => profile_skeleton(size, cx).into_any_element(),
            Shown::Failed => div()
                .pt(px(size.banner_height()))
                .child(error_block_lounge(
                    "profile-retry",
                    "Couldn't load this profile",
                    "Check your connection and try again.",
                    cx.listener(|_, _, _, cx| cx.emit(ProfileEvent::Retry)),
                    cx,
                ))
                .into_any_element(),
            Shown::NotFound => div()
                .id("profile-not-found")
                .test_support()
                .w_full()
                .flex()
                .flex_col()
                .child(banner(
                    "profile-banner",
                    None,
                    None,
                    size.banner_height(),
                    None,
                    cx,
                ))
                .child(
                    div()
                        .p(spacing(3.))
                        .text_color(sem.role.danger)
                        .child(text(Variant::Body1, "User not found")),
                )
                .into_any_element(),
            Shown::Ready(profile) => {
                let avatar = size.avatar();
                let name = user_name(&profile.user);
                let user_id = profile.user.id.clone();
                let mut buttons = if profile.is_me {
                    Vec::new()
                } else {
                    other_actions(&user_id, self.actions, true, cx)
                };
                buttons.push(
                    Button::new("profile-view-page", "View Profile")
                        .soft()
                        .size(ButtonSize::Sm)
                        .full_width()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ProfileEvent::OpenPage {
                                user_id: user_id.clone(),
                            })
                        }))
                        .into_any_element(),
                );
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(banner(
                        "profile-banner",
                        profile.banner_file_id.as_deref(),
                        self.images.1.clone(),
                        size.banner_height(),
                        None,
                        cx,
                    ))
                    .child(
                        div()
                            .relative()
                            .px(spacing(3.))
                            .pb(spacing(3.))
                            .pt(px(avatar * 0.5 + 12.))
                            .child(
                                div()
                                    .absolute()
                                    .top(px(-avatar * 0.5 - f32::from(crate::kit::spacing(0.5))))
                                    .left(spacing(3.))
                                    .child(ringed_avatar(
                                        &name,
                                        profile.user.avatar_file_id.as_deref(),
                                        self.images.0.clone(),
                                        size.avatar_size(),
                                        cx,
                                    )),
                            )
                            .child(profile_text(profile, size, cx))
                            .children(
                                self.member
                                    .as_ref()
                                    .map(|member| member_sections(member, &self.time, cx)),
                            )
                            .child(
                                div()
                                    .mt(spacing(2.))
                                    .flex()
                                    .flex_wrap()
                                    .gap(spacing(1.))
                                    .children(buttons.into_iter().map(|button| {
                                        div().flex_1().min_w(px(120.)).flex().child(button)
                                    })),
                            ),
                    )
                    .into_any_element()
            }
        };
        let card = Paper::new()
            .elevated()
            .radius(RADIUS_CARD)
            .w(px(width))
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .relative()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("profile-modal-body")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(close);
        let popup = div()
            .id("profile-modal")
            .test_support()
            .role(Role::Dialog)
            .aria_label("Profile")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(spacing(2.))
            .font_family(FONT_FAMILY)
            .text_color(sem.role.text)
            .child(card);
        let view = cx.weak_entity();
        base::Dialog::new(cx)
            .open(true)
            .on_open_change(move |open, _, _, cx| {
                if !open {
                    view.update(cx, |_, cx| cx.emit(ProfileEvent::Close)).ok();
                }
            })
            .backdrop(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(hsla(0., 0., 0., 0.5)),
            )
            .popup(popup)
    }
}

impl Render for ProfilePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let phone = is_phone(window);
        // The phone's header is the modal's size: 120 px beside a name doesn't fit 390 px.
        let size = if phone {
            HeaderSize::Modal
        } else {
            HeaderSize::Page
        };
        let is_me = matches!(shown(&self.view), Shown::Ready(profile) if profile.is_me);
        let clips = matches!(shown(&self.view), Shown::Ready(_))
            .then(|| self.clips.clone())
            .flatten();
        let top = div()
            .w_full()
            .mb(spacing(3.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                Button::new("profile-back", "Back")
                    .ghost()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ProfileEvent::Back))),
            )
            .when(is_me, |top| {
                top.child(
                    Button::new("profile-edit", "Edit Profile")
                        .primary()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ProfileEvent::Edit))),
                )
            });
        let body: AnyElement = match shown(&self.view) {
            Shown::Loading => profile_skeleton(size, cx).into_any_element(),
            Shown::Failed => error_block_lounge(
                "profile-retry",
                "Couldn't load this profile",
                "Check your connection and try again.",
                cx.listener(|_, _, _, cx| cx.emit(ProfileEvent::Retry)),
                cx,
            ),
            Shown::NotFound => div()
                .id("profile-not-found")
                .test_support()
                .flex()
                .flex_col()
                .items_center()
                .py(spacing(4.))
                .gap(spacing(1.))
                .child(
                    Icon::new(LoungeIcon::User)
                        .size(ICON_XL)
                        .color(sem.role.text_dim),
                )
                .child(text(Variant::H6, "User not found").text_color(sem.role.text))
                .child(
                    text(
                        Variant::Body2,
                        "This account doesn't exist, or was removed.",
                    )
                    .text_color(sem.role.text_secondary),
                )
                .into_any_element(),
            Shown::Ready(profile) => {
                let avatar = size.avatar();
                let name = user_name(&profile.user);
                let actions = if profile.is_me {
                    Vec::new()
                } else {
                    other_actions(&profile.user.id, self.actions, false, cx)
                };
                let text_block = profile_text(profile, size, cx);
                let content = if phone {
                    div()
                        .relative()
                        .px(spacing(2.))
                        .pb(spacing(3.))
                        .pt(px(avatar * 0.5 + 12.))
                        .child(
                            div()
                                .absolute()
                                .top(px(-avatar * 0.5 - f32::from(crate::kit::spacing(0.5))))
                                .left(spacing(2.))
                                .child(ringed_avatar(
                                    &name,
                                    profile.user.avatar_file_id.as_deref(),
                                    self.images.0.clone(),
                                    size.avatar_size(),
                                    cx,
                                )),
                        )
                        .child(text_block)
                } else {
                    // `ProfileContent`: the avatar overlaps the banner by 60 px, the text beside it.
                    div()
                        .relative()
                        .p(spacing(3.))
                        .pt(spacing(2.))
                        .child(div().absolute().top(px(-60.)).left(spacing(3.)).child(
                            ringed_avatar(
                                &name,
                                profile.user.avatar_file_id.as_deref(),
                                self.images.0.clone(),
                                size.avatar_size(),
                                cx,
                            ),
                        ))
                        .child(
                            div()
                                .ml(px(avatar + 24.))
                                .min_h(px(avatar))
                                .child(text_block),
                        )
                };
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(banner(
                        "profile-banner",
                        profile.banner_file_id.as_deref(),
                        self.images.1.clone(),
                        size.banner_height(),
                        Some(RADIUS_MD),
                        cx,
                    ))
                    .child(content.when(!actions.is_empty(), |content| {
                        content.child(
                            div()
                                .mt(spacing(2.))
                                .flex()
                                .flex_wrap()
                                .gap(spacing(1.))
                                .when(!phone, |row| row.ml(px(avatar + 24.)))
                                .max_w(px(420.))
                                .children(actions.into_iter().map(|button| {
                                    div().flex_1().min_w(px(140.)).flex().child(button)
                                })),
                        )
                    }))
                    .into_any_element()
            }
        };
        div()
            .id("profile-page")
            .test_support()
            .role(Role::Region)
            .aria_label("Profile")
            .size_full()
            .font_family(FONT_FAMILY)
            .text_color(sem.role.text)
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .max_w(px(900.))
                    .mx_auto()
                    .p(spacing(if phone { 2. } else { 3. }))
                    .child(top)
                    .child(body)
                    .children(clips.map(|clips| div().w_full().mt(spacing(3.)).child(clips))),
            )
    }
}

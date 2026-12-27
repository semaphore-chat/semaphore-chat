//! Faces for DM and friend rows: `UserAvatar` with its presence dot, and the group icon.

use super::names::user_name;
use crate::kit::{AvatarSize, Presence};
use crate::panel::common::design_icon;
use crate::shell::user_avatar;
use crate::theme::SemTheme;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::UserView;
use semaphore_core::servers::ServerId;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::BORDER_SELECTED;

/// The web's online green, as the members list draws it, and a solid grey for offline.
const ONLINE: u32 = 0x43b581;
const OFFLINE: u32 = 0x747f8d;

/// What a person's dot shows: idle is online but away; an idle person who is not online is offline.
pub(crate) fn presence_of(online: bool, idle: bool) -> Presence {
    match (online, idle) {
        (false, _) => Presence::Offline,
        (true, true) => Presence::Away,
        (true, false) => Presence::Online,
    }
}

/// A user's avatar; with `presence` set, the dot at its bottom right on `surface`: away is amber
/// with a bar across it, as the kit's avatar draws it.
pub(crate) fn user_face(
    user: &UserView,
    size: AvatarSize,
    presence: Option<Presence>,
    cx: &App,
) -> Div {
    user_face_of(None, user, size, presence, cx)
}

/// [`user_face`], its picture from `server` rather than the server on screen.
pub(crate) fn user_face_of(
    server: Option<&ServerId>,
    user: &UserView,
    size: AvatarSize,
    presence: Option<Presence>,
    cx: &App,
) -> Div {
    let surface = cx.sem().role.surface;
    let warning = cx.sem().role.warning;
    let dot = (size.px() * 0.3).clamp(10., 14.);
    div()
        .relative()
        .flex_shrink_0()
        .child(
            user_avatar(&user_name(user), user.avatar_file_id.as_deref(), size)
                .of_server(server.cloned()),
        )
        .when_some(presence, |face, presence| {
            let away = presence == Presence::Away;
            face.child(
                div()
                    .absolute()
                    .bottom(px(-1.))
                    .right(px(-1.))
                    .size(px(dot))
                    .rounded_full()
                    .border_2()
                    .border_color(surface)
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .bg(match presence {
                        Presence::Away => warning,
                        Presence::Offline => rgb(OFFLINE).into(),
                        _ => rgb(ONLINE).into(),
                    })
                    .when(away, |dot| {
                        dot.child(div().w_full().h(px(BORDER_SELECTED)).bg(surface))
                    }),
            )
        })
}

/// A group's avatar: the secondary colour with the Users icon.
pub(crate) fn group_face(size: AvatarSize, cx: &App) -> Div {
    let sem = cx.sem();
    div()
        .size(px(size.px()))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(sem.role.accent)
        .child(design_icon(
            LoungeIcon::Users,
            size.px() * 0.6,
            sem.role.on_accent,
        ))
}

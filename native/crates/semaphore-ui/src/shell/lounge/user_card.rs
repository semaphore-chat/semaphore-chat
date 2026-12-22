//! Your own card at the foot of the left island (design §3.3, the web's `UserCard`; compact and
//! wide only, a phone has none): avatar with presence, name, a line ("In Squad Up" in a call, else
//! your status), and in a call the mic and deafen state as status, not buttons (the call controls
//! live on the call bar).
//!
//! Native (B10): its one button opens the app's account menu (Settings, the admin area, Sign out),
//! where the web's opens a Menu of Settings, Your profile and Sign out…. On every place, the inbox
//! too, as Discord shows its user panel everywhere.

use super::lines::{CallStatus, Mic, call_state};
use super::{Act, column, text_line};
use crate::dms::face::presence_of;
use crate::kit::{
    Avatar, AvatarSize, Card, ControlSize, Icon, IconButton, Padding, Skeleton, with_tip,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{self as t, ICON_XS, SPACE_SM, SPACE_XS};
use semaphore_design::{LoungeIcon, person_colour};
use std::rc::Rc;

/// The account button's name.
pub const ACCOUNT_MENU_LABEL: &str = "Account menu";

/// The word under your name when there is no status line: Idle is Discord's word for away.
pub(crate) fn state_word(online: bool, idle: bool) -> &'static str {
    match (online, idle) {
        (false, _) => "Offline",
        (true, true) => "Idle",
        (true, false) => "Online",
    }
}

/// What the card shows for your own account: the line under your name, then the dot's state
/// `(line, online, idle)`. In a call it says where; else your custom status; else none, and the
/// card says Online, Idle or Offline. Without a connection you are offline, whatever the server
/// last said, and an idle word only goes with being online.
pub(crate) fn account_state(
    in_call: Option<String>,
    status: Option<&str>,
    connected: bool,
    online: bool,
    idle: bool,
) -> (Option<String>, bool, bool) {
    let online = connected && online;
    let status = status.map(str::trim).filter(|status| !status.is_empty());
    let line = in_call.or_else(|| status.map(str::to_owned));
    (line, online, online && idle)
}

#[derive(IntoElement)]
pub struct UserCard {
    /// None while your profile loads.
    name: Option<SharedString>,
    id: Option<String>,
    file: Option<String>,
    online: bool,
    idle: bool,
    line: Option<SharedString>,
    call: Option<CallStatus>,
    on_account: Option<Act>,
    /// The open account menu, anchored above the account button.
    account_menu: Option<AnyElement>,
    menu_focus: Option<FocusHandle>,
}

impl UserCard {
    pub fn new(name: Option<impl Into<SharedString>>) -> Self {
        Self {
            name: name.map(Into::into),
            id: None,
            file: None,
            online: true,
            idle: false,
            line: None,
            call: None,
            on_account: None,
            account_menu: None,
            menu_focus: None,
        }
    }

    /// Your user id (your avatar's colour) and picture.
    pub fn person(mut self, id: impl Into<String>, file: Option<String>) -> Self {
        self.id = Some(id.into());
        self.file = file;
        self
    }

    pub fn online(mut self, online: bool) -> Self {
        self.online = online;
        self
    }

    /// Online but idle: the away dot and "Idle".
    pub fn idle(mut self, idle: bool) -> Self {
        self.idle = idle;
        self
    }

    /// "In Squad Up", or your status text; none says Online, Idle or Offline.
    pub fn line(mut self, line: Option<impl Into<SharedString>>) -> Self {
        self.line = line.map(Into::into);
        self
    }

    /// In a call: how your mic and sound are.
    pub fn call(mut self, call: Option<CallStatus>) -> Self {
        self.call = call;
        self
    }

    /// The account menu, while it is open: drawn over the page, its bottom-right corner at the
    /// account button's top-right, so it opens upward from the card.
    pub fn account_menu(mut self, menu: Option<AnyElement>) -> Self {
        self.account_menu = menu;
        self
    }

    /// The ⋯ button's focus handle: where focus goes back to when the menu closes unchosen.
    pub fn menu_focus(mut self, focus: &FocusHandle) -> Self {
        self.menu_focus = Some(focus.clone());
        self
    }

    pub fn on_account(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_account = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for UserCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let account = self.on_account.clone();
        let button = IconButton::new("user-card-menu", LoungeIcon::Ellipsis, ACCOUNT_MENU_LABEL)
            .size(ControlSize::Sm)
            .popup_open(self.account_menu.is_some())
            .when_some(self.menu_focus.as_ref(), |button, focus| {
                button.track_focus(focus)
            })
            .on_click(move |_, window, cx| {
                if let Some(open) = &account {
                    open(window, cx);
                }
            });
        let menu = div()
            .relative()
            .flex_shrink_0()
            .child(button)
            .children(self.account_menu.map(|menu| {
                div().absolute().top_0().right_0().child(
                    deferred(
                        anchored()
                            .anchor(Anchor::BottomRight)
                            .snap_to_window_with_margin(px(SPACE_SM))
                            .child(div().pb(px(SPACE_XS)).child(menu)),
                    )
                    .with_priority(1),
                )
            }));
        let Some(name) = self.name else {
            return Card::new("user-card").padding(Padding::Md).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACE_SM))
                    .child(Skeleton::circle("user-card-avatar", AvatarSize::Md))
                    .child(div().flex_1().child(Skeleton::text("user-card-lines", 2)))
                    .child(menu),
            );
        };
        let state = self.call.as_ref().map(call_state);
        let live = self
            .call
            .as_ref()
            .is_some_and(|call| call.mic == Mic::On && !call.deafened);
        let line = self
            .line
            .unwrap_or_else(|| state_word(self.online, self.idle).into());
        let presence = presence_of(self.online, self.idle);
        Card::new("user-card").padding(Padding::Md).child(
            div()
                .flex()
                .items_center()
                .gap(px(SPACE_SM))
                .child(
                    Avatar::new(name.clone())
                        .colour(person_colour(self.id.as_deref()))
                        .file(self.file.as_deref())
                        .presence(presence),
                )
                .child(
                    column()
                        .flex_1()
                        .gap(px(SPACE_XS))
                        .child(text_line(t::TEXT_NAME, name).truncate())
                        .child(with_tip(
                            text_line(t::TEXT_META, line.clone())
                                .id("user-card-line")
                                .test_support()
                                .aria_label(line.clone())
                                .text_color(sem.role.text_secondary)
                                .truncate(),
                            line,
                        ))
                        .when_some(state, |column, (icon, words)| {
                            column.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(SPACE_XS))
                                    .child(Icon::new(icon).size(ICON_XS).color(if live {
                                        sem.role.positive
                                    } else {
                                        sem.role.text_secondary
                                    }))
                                    .child(
                                        text_line(t::TEXT_META, words)
                                            .text_color(sem.role.text_secondary)
                                            .truncate(),
                                    ),
                            )
                        }),
                )
                .child(menu),
        )
    }
}

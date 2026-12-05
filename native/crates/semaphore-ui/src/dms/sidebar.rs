//! `DirectMessagesPage`'s sidebar: "Direct Messages", a "+" for a new conversation, and the list.
//! Friends live on their own page (`friends::FriendsPanel`, `/friends`).

use super::{DmListEvent, DmListView, DmSidebar, DmSidebarEvent};
use crate::kit::{Variant, spacing, text};
use crate::panel::common::{icon_button, is_phone};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;

impl DmSidebar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let list = cx.new(DmListView::new);
        let subscriptions = vec![cx.subscribe(&list, |_, _, event: &DmListEvent, cx| {
            cx.emit(DmSidebarEvent::List(event.clone()));
        })];
        Self {
            list,
            _subscriptions: subscriptions,
        }
    }

    pub fn list(&self) -> &Entity<DmListView> {
        &self.list
    }
}

impl Render for DmSidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let touch = is_phone(window);
        let sem = cx.sem().clone();
        let add = icon_button(
            "dm-new",
            LoungeIcon::Plus,
            "New conversation",
            touch,
            sem.role.text_secondary,
            cx,
        )
        .on_click(
            cx.listener(|_, _, _, cx| cx.emit(DmSidebarEvent::List(DmListEvent::NewMessage))),
        );
        // On a phone the app bar already says "Direct Messages".
        let header = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(spacing(1.))
            .px(spacing(2.))
            .min_h(px(if touch { 48. } else { 64. }))
            .border_b_1()
            .border_color(sem.role.hairline)
            .child(if touch {
                div().flex_1().into_any_element()
            } else {
                text(Variant::H6, "Direct Messages")
                    .font_weight(FontWeight(700.))
                    .text_color(sem.role.text)
                    .truncate()
                    .into_any_element()
            })
            .child(add);
        div()
            .id("dm-sidebar")
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .bg(sem.role.surface)
            .child(header)
            .child(div().flex_1().min_h_0().child(self.list.clone()))
    }
}

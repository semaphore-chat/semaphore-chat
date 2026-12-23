//! `UnreadBar`: the bar across the top of a message list while the first unread message is above
//! the view (Discord's "new messages since" bar; Android's `UnreadBar`).

use crate::kit::look::{focus_handle, outer_focus_ring, shows_focus};
use crate::kit::{Action, Button, ControlSize, Surface};
use crate::theme::SemTheme;
use crate::theme::color::hsla_of;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::chat::{UNREAD_BAR_JUMP, UNREAD_BAR_MARK_READ};
use semaphore_design::lounge::{CONTROL_MD, RADIUS_MD, SPACE_MD, SPACE_SM, SPACE_XS, TEXT_SMALL};
use std::rc::Rc;

use super::{child_id, one_line};

/// One line on the accent fill: the label ([`semaphore_design::chat::unread_bar_text`]), which
/// with the rest of the bar goes to the first unread message, and "Mark as read" at the end. It
/// places itself across the top edge of its positioned container (the message list), over the
/// rows.
#[derive(IntoElement)]
pub struct UnreadBar {
    id: ElementId,
    label: SharedString,
    on_jump: Action,
    on_mark_read: Action,
}

impl UnreadBar {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on_jump: impl Fn(&mut Window, &mut App) + 'static,
        on_mark_read: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on_jump: Rc::new(on_jump),
            on_mark_read: Rc::new(on_mark_read),
        }
    }
}

impl RenderOnce for UnreadBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let jump_id = child_id(&self.id, "jump");
        let focus = focus_handle(&jump_id, window, cx);
        let ring = shows_focus(&focus, window);
        let (on_jump, on_mark_read) = (self.on_jump, self.on_mark_read);
        let jump = base::Button::new(jump_id)
            .track_focus(&focus)
            .accessibility_label(self.label.clone())
            .aria_description(UNREAD_BAR_JUMP)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_start()
            .self_stretch()
            .pl(px(SPACE_MD))
            .cursor_pointer()
            .on_click(move |_, window, cx| on_jump(window, cx))
            .child(one_line(TEXT_SMALL, self.label).text_color(sem.role.on_accent));
        let bar = div()
            .id(self.id.clone())
            .test_support()
            .relative()
            // Nothing under it takes the pointer, and a press here starts no text selection.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .flex()
            .items_center()
            .gap(px(SPACE_SM))
            .h(px(CONTROL_MD))
            .pr(px(SPACE_XS))
            .rounded(px(RADIUS_MD))
            .bg(hsla_of(sem.roles.accent))
            .when(ring, |bar| {
                bar.child(outer_focus_ring(&sem.roles, RADIUS_MD))
            })
            .child(jump)
            .child(
                Button::new(child_id(&self.id, "mark-read"), UNREAD_BAR_MARK_READ)
                    .size(ControlSize::Sm)
                    .on_surface(Surface::Accent)
                    .on_click(move |_, window, cx| on_mark_read(window, cx)),
            );
        div()
            .absolute()
            .top(px(SPACE_XS))
            .left_0()
            .right_0()
            .px(px(SPACE_SM))
            .child(bar)
    }
}

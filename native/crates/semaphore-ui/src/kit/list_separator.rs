//! `ListSeparator`: a break in a list of messages (`frontend/src/kit/lists/ListSeparator.tsx`).
//!
//! A thin rule, not a pill: the day's rule is a hairline across the message column with its date
//! centred on it, and the unread rule is the accent one with its name at the end. Both are the text
//! line (16 px) plus 2 px above and below, so the slot the list reserves is exactly what is drawn.

use crate::kit::surface::{Surface, tint_base};
use crate::theme::SemTheme;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{
    BORDER_HAIRLINE, SPACE_2XS, SPACE_MD, SPACE_SM, TEXT_BODY_STRONG, TEXT_SMALL, TEXT_TAG,
};

/// Where a new day starts, or where the unread messages start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSeparatorVariant {
    /// A hairline with the day's name centred on it ("Today", "Monday 3 March").
    Day,
    /// An accent line with its name at the end, above the first message not read yet ("New").
    Unread,
}

/// A break in a list of messages: a separator named by its label, so a screen reader moving
/// through the list hears "Today" or "New".
#[derive(IntoElement)]
pub struct ListSeparator {
    id: ElementId,
    variant: ListSeparatorVariant,
    label: SharedString,
    on: Option<Surface>,
}

impl ListSeparator {
    pub fn new(
        id: impl Into<ElementId>,
        variant: ListSeparatorVariant,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            variant,
            label: label.into(),
            on: None,
        }
    }

    pub fn day(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id, ListSeparatorVariant::Day, label)
    }

    pub fn unread(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id, ListSeparatorVariant::Unread, label)
    }

    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }

    /// The height a separator draws: the text line (`text.small`'s or `text.tag`'s 16 px) and
    /// `space.2xs` above and below it. What the list reserves for it is exactly this.
    pub const HEIGHT: f32 = TEXT_SMALL.line_height + 2. * SPACE_2XS;
}

impl RenderOnce for ListSeparator {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let on = Surface::or_current(self.on, cx);
        let day = self.variant == ListSeparatorVariant::Day;
        let (style, ink, line) = if day {
            (TEXT_SMALL, sem.role.text_secondary, sem.role.hairline)
        } else {
            (TEXT_TAG, sem.role.accent, sem.role.accent)
        };
        let rule = || div().flex_1().min_w(px(0.)).h(px(BORDER_HAIRLINE)).bg(line);
        let label = crate::kit::overlays::type_text(style, self.label.clone())
            .flex_initial()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .px(px(SPACE_SM))
            // The layer itself behind the text only: the rule breaks around the name.
            .bg(tint_base(&sem, on))
            .text_color(ink)
            .font_weight(FontWeight(TEXT_BODY_STRONG.weight as f32));
        div()
            .id(self.id)
            .test_support()
            .role(Role::Splitter)
            .aria_label(self.label)
            .flex()
            .items_center()
            .min_w_0()
            .w_full()
            .px(px(SPACE_MD))
            .py(px(SPACE_2XS))
            .child(rule())
            .child(label)
            // Discord's unread rule ends at its name; the day's runs on the other side of it too.
            .when(day, |row| row.child(rule()))
    }
}

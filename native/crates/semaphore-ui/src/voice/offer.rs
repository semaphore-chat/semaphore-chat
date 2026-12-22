//! The Watch row: one share or camera nobody has opened yet, with a Watch button. The call surface
//! above the call bar draws it for each offered stream, and the call view's Spotlight draws it
//! over the stage for a share that started out of sight (with a Dismiss as well).

use crate::kit::{Button, ButtonSize, Icon, IconButton, IconButtonVariant, ListRow, RowSize};
use crate::theme::SemTheme;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::SPACE_XS;
use std::rc::Rc;

type Press = Rc<dyn Fn(&mut Window, &mut App)>;

/// One offered stream: what it is, a Watch button, and optionally a Dismiss.
#[derive(IntoElement)]
pub struct OfferRow {
    id: ElementId,
    title: SharedString,
    status: Option<SharedString>,
    icon: LoungeIcon,
    watch_id: ElementId,
    watch_label: SharedString,
    on_watch: Press,
    dismiss: Option<(ElementId, SharedString, Press)>,
    size: RowSize,
}

impl OfferRow {
    /// `title` is the row's text ("pri", "Ann is sharing their screen"); `watch_label` names the
    /// button ("Watch pri's screen").
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        icon: LoungeIcon,
        watch_id: impl Into<ElementId>,
        watch_label: impl Into<SharedString>,
        on_watch: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            status: None,
            icon,
            watch_id: watch_id.into(),
            watch_label: watch_label.into(),
            on_watch: Rc::new(on_watch),
            dismiss: None,
            size: RowSize::default(),
        }
    }

    /// The line under the title ("Sharing screen").
    pub fn status(mut self, status: impl Into<SharedString>) -> Self {
        self.status = Some(status.into());
        self
    }

    pub fn size(mut self, size: RowSize) -> Self {
        self.size = size;
        self
    }

    /// An X after Watch: leave this one alone. `label` names it ("Dismiss Ann's screen share").
    pub fn dismiss(
        mut self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.dismiss = Some((id.into(), label.into(), Rc::new(on_dismiss)));
        self
    }
}

impl RenderOnce for OfferRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let watch = self.on_watch;
        let dismiss = self.dismiss.map(|(id, label, press)| {
            IconButton::new(id, LoungeIcon::X, label)
                .small()
                .variant(IconButtonVariant::Ghost)
                .on_click(move |_, window, cx| press(window, cx))
        });
        let trailing = div()
            .flex()
            .items_center()
            .gap(px(SPACE_XS))
            .child(
                Button::new(self.watch_id, "Watch")
                    .accessibility_label(self.watch_label)
                    .soft()
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| watch(window, cx)),
            )
            .children(dismiss);
        let row = ListRow::new(self.id, self.title)
            .size(self.size)
            .leading(Icon::new(self.icon).color(sem.role.text_secondary))
            .trailing(trailing);
        match self.status {
            Some(status) => row.secondary(status),
            None => row,
        }
    }
}

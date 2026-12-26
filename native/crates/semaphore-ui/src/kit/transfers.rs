//! The stack of running transfers: a card in the corner where toasts show, above them, with one
//! row each (name, progress bar, amount or state, Cancel), at most [`SHOWN_TRANSFERS`] rows and a
//! count of the rest, and Hide. It stays as long as its owner keeps it there
//! (`Toasts::set_standing`), so unlike a toast it can be acted on for as long as the work runs.
//! Nothing in it is a live region: the owner announces the start, a wait and the end.

use super::{Button, ControlSize, LinearProgress, Surface, SurfaceScope, Variant, text};
use crate::theme::{FONT_FAMILY, SemTheme as _};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{BORDER_HAIRLINE, RADIUS_CARD, SPACE_MD, SPACE_SM, SPACE_XS};
use std::rc::Rc;

/// Rows drawn before the rest are only counted.
pub const SHOWN_TRANSFERS: usize = 3;

/// What can be done with a row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RowControls {
    #[default]
    Cancel,
    /// Too late to stop it.
    None,
    /// It stopped and waits: no bar, and `detail` says why.
    Stopped { retry: bool, library: bool },
}

/// What was pressed on a stopped row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Retry,
    Download,
    Library,
    Discard,
}

/// One transfer: running, or stopped and waiting to be dealt with.
#[derive(Debug, Clone, PartialEq)]
pub struct TransferRow {
    pub id: u64,
    pub name: SharedString,
    /// 0 to 100; `None` when the length is unknown.
    pub percent: Option<f32>,
    /// The amount so far, or what it is waiting for.
    pub detail: SharedString,
    pub controls: RowControls,
}

impl TransferRow {
    fn stopped(&self) -> bool {
        matches!(self.controls, RowControls::Stopped { .. })
    }
}

/// The words the stack shows.
#[derive(Clone, Copy)]
pub struct TransferWords {
    pub title: &'static str,
    pub cancel: &'static str,
    pub hide: &'static str,
    /// The buttons of a stopped row.
    pub retry: &'static str,
    pub download: &'static str,
    pub library: &'static str,
    pub discard: &'static str,
    /// The line for the rows not drawn.
    pub more: fn(usize) -> String,
}

type Cancel = Rc<dyn Fn(u64, &mut Window, &mut App)>;
type Hide = Rc<dyn Fn(&mut Window, &mut App)>;
type Act = Rc<dyn Fn(u64, RowAction, &mut Window, &mut App)>;

/// The card. An entity, so the toast area can draw it wherever that area is.
pub struct TransferStack {
    words: TransferWords,
    rows: Vec<TransferRow>,
    cancel: Cancel,
    hide: Hide,
    act: Act,
}

impl TransferStack {
    pub fn new(
        words: TransferWords,
        cancel: impl Fn(u64, &mut Window, &mut App) + 'static,
        hide: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            words,
            rows: Vec::new(),
            cancel: Rc::new(cancel),
            hide: Rc::new(hide),
            act: Rc::new(|_, _, _, _| {}),
        }
    }

    /// Runs a stopped row's buttons.
    pub fn on_stopped(
        mut self,
        act: impl Fn(u64, RowAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.act = Rc::new(act);
        self
    }

    pub fn rows(&self) -> &[TransferRow] {
        &self.rows
    }

    pub fn set_words(&mut self, words: TransferWords, cx: &mut Context<Self>) {
        if self.words.title != words.title {
            self.words = words;
            cx.notify();
        }
    }

    pub fn set_rows(&mut self, rows: Vec<TransferRow>, cx: &mut Context<Self>) {
        if self.rows != rows {
            self.rows = rows;
            cx.notify();
        }
    }
}

impl Render for TransferStack {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem();
        let more = self.rows.len().saturating_sub(SHOWN_TRANSFERS);
        let hide = self.hide.clone();
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(SPACE_MD))
            .child(text(Variant::Subtitle2, self.words.title))
            // A stopped row can't be hidden, so with only those there is nothing to hide.
            .when(self.rows.iter().any(|row| !row.stopped()), |head| {
                head.child(
                    Button::new("transfers-hide", self.words.hide)
                        .ghost()
                        .size(ControlSize::Sm)
                        .on_click(move |_, window, cx| hide(window, cx)),
                )
            });
        let rows = self.rows.iter().take(SHOWN_TRANSFERS).map(|row| {
            let (id, cancel) = (row.id, self.cancel.clone());
            let act = |key: &'static str, label: &'static str, action: RowAction| {
                let act = self.act.clone();
                Button::new(SharedString::from(format!("transfer-{id}-{key}")), label)
                    .ghost()
                    .size(ControlSize::Sm)
                    .on_click(move |_, window, cx| act(id, action, window, cx))
            };
            let name = div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(text(Variant::Body2, row.name.clone()).truncate());
            let caption =
                text(Variant::Caption, row.detail.clone()).text_color(sem.role.text_secondary);
            let entry = div().flex().flex_col().gap(px(SPACE_XS));
            if let RowControls::Stopped { retry, library } = row.controls {
                let words = self.words;
                return entry.child(name.flex_none()).child(caption).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(SPACE_XS))
                        .children(retry.then(|| act("retry", words.retry, RowAction::Retry)))
                        .child(act("download", words.download, RowAction::Download))
                        .children(
                            library.then(|| act("library", words.library, RowAction::Library)),
                        )
                        .child(act("discard", words.discard, RowAction::Discard)),
                );
            }
            let button = (row.controls == RowControls::Cancel).then(|| {
                div().flex_shrink_0().child(
                    Button::new(
                        SharedString::from(format!("transfer-{id}-cancel")),
                        self.words.cancel,
                    )
                    .ghost()
                    .size(ControlSize::Sm)
                    .on_click(move |_, window, cx| cancel(id, window, cx)),
                )
            });
            entry
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SPACE_SM))
                        .child(name)
                        .children(button),
                )
                .child(LinearProgress::new(
                    SharedString::from(format!("transfer-{id}-progress")),
                    row.percent,
                    row.name.clone(),
                ))
                .child(caption)
        });
        let card = div()
            .id("transfer-stack")
            .test_support()
            .occlude()
            .flex()
            .flex_col()
            .gap(px(SPACE_MD))
            .w_full()
            .p(px(SPACE_MD))
            .border(px(BORDER_HAIRLINE))
            .border_color(sem.role.hairline)
            .rounded(px(RADIUS_CARD))
            .bg(sem.role.surface)
            .text_color(sem.role.text)
            .shadow(super::overlays::shadow(
                sem,
                super::overlays::ShadowKind::Overlay,
            ))
            .font_family(FONT_FAMILY)
            .child(head)
            .children(rows)
            .when(more > 0, |card| {
                card.child(
                    text(Variant::Caption, (self.words.more)(more))
                        .text_color(sem.role.text_secondary),
                )
            });
        SurfaceScope::new(Surface::Surface, card)
    }
}

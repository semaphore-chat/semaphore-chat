//! The download toasts, as the app shows them: saved, failed (every reason) and no save window.
//! A toast is a floating panel, so each story sets it on a page-coloured stage.

use super::{
    CANCEL, NO_DIALOG, OPEN_FOLDER, SAVE_TO_DOWNLOADS, SaveReason, download_failed, downloading,
    downloading_amount, open_failed, save_failed, saved,
};
use crate::kit::{Toast, ToastTone};
use crate::stories::Story;
use crate::theme::SemTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::SPACE_MD;

/// A page with its toasts stacked, as the toast region would queue them.
struct Stage {
    toasts: fn() -> Vec<Toast>,
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        div()
            .size_full()
            .p(px(SPACE_MD))
            .flex()
            .flex_col()
            .items_start()
            .justify_end()
            .gap(px(SPACE_MD))
            .bg(sem.role.ground)
            .children(
                (self.toasts)()
                    .into_iter()
                    .map(|toast| div().max_w_full().child(toast)),
            )
    }
}

/// A long name, as a server may send one: the toast wraps it instead of running off the window.
const LONG_NAME: &str = "quarterly-report-final-final-reviewed-by-everyone-v2-really-final.pdf";

fn stage(toasts: fn() -> Vec<Toast>, cx: &mut App) -> AnyView {
    cx.new(|_| Stage { toasts }).into()
}

fn saved_toasts() -> Vec<Toast> {
    vec![
        Toast::new("saved", saved("holiday.png"))
            .tone(ToastTone::Positive)
            .action(OPEN_FOLDER, |_, _| {}),
        Toast::new("saved-long", saved(LONG_NAME))
            .tone(ToastTone::Positive)
            .action(OPEN_FOLDER, |_, _| {}),
    ]
}

fn failed_toasts() -> Vec<Toast> {
    let mut toasts =
        vec![Toast::new("download", download_failed("holiday.png")).tone(ToastTone::Danger)];
    for (id, reason) in [
        ("permission", SaveReason::Permission),
        ("full", SaveReason::Full),
        ("other", SaveReason::Other),
    ] {
        toasts.push(Toast::new(id, save_failed("holiday.png", reason)).tone(ToastTone::Danger));
    }
    toasts
        .push(Toast::new("long", save_failed(LONG_NAME, SaveReason::Full)).tone(ToastTone::Danger));
    toasts.push(Toast::new("open", open_failed("clip.mp4")).tone(ToastTone::Danger));
    toasts
}

fn no_dialog_toast() -> Vec<Toast> {
    vec![
        Toast::new("no-dialog", NO_DIALOG)
            .tone(ToastTone::Danger)
            .action(SAVE_TO_DOWNLOADS, |_, _| {}),
    ]
}

fn progress_toasts() -> Vec<Toast> {
    vec![
        Toast::new("progress", downloading("holiday.mp4", 42)).action(CANCEL, |_, _| {}),
        Toast::new(
            "progress-amount",
            downloading_amount(LONG_NAME, 12 * 1024 * 1024),
        )
        .action(CANCEL, |_, _| {}),
    ]
}

pub fn stories() -> Vec<Story> {
    vec![
        Story::new("toast-download-saved", |_, _, cx| stage(saved_toasts, cx)),
        Story::new("toast-download-failed", |_, _, cx| stage(failed_toasts, cx)),
        Story::new("toast-download-no-dialog", |_, _, cx| {
            stage(no_dialog_toast, cx)
        }),
        Story::new("toast-download-progress", |_, _, cx| {
            stage(progress_toasts, cx)
        }),
    ]
}

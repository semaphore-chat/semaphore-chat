//! The download toasts, as the app shows them: saved, failed (every reason) and no save window,
//! and the stack of running downloads. A toast is a floating panel, so each story sets it on a page-coloured stage.

use super::{
    NO_DIALOG, OPEN_FOLDER, RECONNECTING, SAVE_TO_DOWNLOADS, STACK_WORDS, SaveReason, WAITING,
    amount, download_failed, open_failed, save_failed, saved,
};
use crate::kit::{Toast, ToastTone, TransferRow, TransferStack};
use crate::stories::Story;
use crate::theme::SemTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{LAYOUT_DIALOG_SM, SPACE_MD};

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

/// The notices of a clip that stopped: refused where it was to be posted, and lost.
fn clip_notices() -> Vec<Toast> {
    use crate::downloads::{DOWNLOAD_INSTEAD, RETRY, SAVE_TO_LIBRARY};
    vec![
        Toast::new(
            "refused",
            "Couldn't upload your clip: You don't have permission to post in that channel.",
        )
        .tone(ToastTone::Danger)
        .action(RETRY, |_, _| {})
        .also(DOWNLOAD_INSTEAD, |_, _| {})
        .also(SAVE_TO_LIBRARY, |_, _| {})
        .on_close(|_, _| {}),
        Toast::new(
            "gone",
            "Couldn't upload your clip: The server no longer has this upload. It may already be \
             saved or posted. Check your library.",
        )
        .tone(ToastTone::Danger)
        .action(DOWNLOAD_INSTEAD, |_, _| {})
        .on_close(|_, _| {}),
    ]
}

/// The stack in the corner above a toast, which is centred, as the toast area places them.
struct StackStage {
    stack: Entity<TransferStack>,
    narrow: bool,
}

impl Render for StackStage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let width = if self.narrow {
            LAYOUT_DIALOG_SM * 0.6
        } else {
            LAYOUT_DIALOG_SM * 0.8
        };
        div()
            .size_full()
            .p(px(SPACE_MD))
            .flex()
            .flex_col()
            .justify_end()
            .items_end()
            .gap(px(SPACE_MD))
            .bg(sem.role.ground)
            .child(div().w(px(width)).child(self.stack.clone()))
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(Toast::new("saved", saved("holiday.png")).tone(ToastTone::Positive)),
            )
    }
}

fn row(id: u64, name: &str, written: u64, length: Option<u64>) -> TransferRow {
    TransferRow {
        controls: crate::kit::RowControls::Cancel,
        id,
        name: name.to_owned().into(),
        percent: length.map(|total| (written as f64 / total as f64 * 100.) as f32),
        detail: amount(written, length).into(),
    }
}

const MB: u64 = 1024 * 1024;

fn some_rows(count: u64) -> Vec<TransferRow> {
    (1..=count)
        .map(|n| {
            row(
                n,
                &format!("holiday-{n}.mp4"),
                n * 120 * MB,
                Some(2048 * MB),
            )
        })
        .collect()
}

fn stack(rows: Vec<TransferRow>, narrow: bool, cx: &mut App) -> AnyView {
    let stack = cx.new(|cx| {
        let mut stack = TransferStack::new(STACK_WORDS, |_, _, _| {}, |_, _| {});
        stack.set_rows(rows, cx);
        stack
    });
    cx.new(|_| StackStage { stack, narrow }).into()
}

fn waiting_rows() -> Vec<TransferRow> {
    let mut rows = some_rows(2);
    rows[0].detail = WAITING.into();
    rows[1].detail = RECONNECTING.into();
    rows
}

/// The stack under other words than the downloads'.
fn titled(rows: Vec<TransferRow>, words: crate::kit::TransferWords, cx: &mut App) -> AnyView {
    let view = stack(rows, false, cx);
    if let Ok(stage) = view.clone().downcast::<StackStage>() {
        let stack = stage.read(cx).stack.clone();
        stack.update(cx, |stack, cx| stack.set_words(words, cx));
    }
    view
}

pub fn stories() -> Vec<Story> {
    vec![
        Story::new("toast-download-saved", |_, _, cx| stage(saved_toasts, cx)),
        Story::new("toast-download-failed", |_, _, cx| stage(failed_toasts, cx)),
        Story::new("toast-download-no-dialog", |_, _, cx| {
            stage(no_dialog_toast, cx)
        }),
        Story::new("upload-stack-clip", |_, _, cx| {
            titled(
                vec![row(1, "Replay, Nov 8, 3:04 PM", 34 * MB, Some(84 * MB))],
                crate::downloads::UPLOAD_STACK_WORDS,
                cx,
            )
        }),
        Story::new("upload-notice-clip", |_, _, cx| stage(clip_notices, cx)),
        Story::new("upload-stack-clip-saving", |_, _, cx| {
            let mut saving = row(1, "Replay, Nov 8, 3:04 PM", 84 * MB, Some(84 * MB));
            saving.controls = crate::kit::RowControls::None;
            saving.detail = semaphore_core::model::CLIP_SAVING.into();
            titled(vec![saving], crate::downloads::UPLOAD_STACK_WORDS, cx)
        }),
        Story::new("upload-stack-clip-stopped", |_, _, cx| {
            let stopped = |id, name: &str, why: &str, retry, library| {
                let mut row = row(id, name, 0, None);
                row.controls = crate::kit::RowControls::Stopped { retry, library };
                row.detail = why.to_owned().into();
                row
            };
            titled(
                vec![
                    stopped(
                        1,
                        "Replay, Nov 8, 3:04 PM",
                        "You don't have permission to post in that channel.",
                        true,
                        true,
                    ),
                    stopped(
                        2,
                        "The last round, the whole of it, with everyone shouting at the end",
                        "The server no longer has this upload. It may already be saved or posted. \
                         Check your library.",
                        false,
                        false,
                    ),
                ],
                crate::downloads::STOPPED_STACK_WORDS,
                cx,
            )
        }),
        Story::new("download-stack-one", |_, _, cx| {
            stack(some_rows(1), false, cx)
        }),
        Story::new("download-stack-three", |_, _, cx| {
            stack(some_rows(3), false, cx)
        }),
        Story::new("download-stack-five", |_, _, cx| {
            stack(some_rows(5), false, cx)
        }),
        Story::new("download-stack-unknown-length", |_, _, cx| {
            stack(vec![row(1, "replay.mp4", 12 * MB, None)], false, cx)
        }),
        Story::new("download-stack-waiting", |_, _, cx| {
            stack(waiting_rows(), false, cx)
        }),
        Story::new("download-stack-long-name", |_, _, cx| {
            stack(
                vec![row(1, LONG_NAME, 120 * MB, Some(2048 * MB))],
                false,
                cx,
            )
        }),
        Story::new("download-stack-light", |_, _, cx| {
            crate::stories::light_theme(cx);
            stack(some_rows(3), false, cx)
        }),
        Story::new("download-stack-narrow", |_, _, cx| {
            stack(vec![row(1, LONG_NAME, 120 * MB, Some(2048 * MB))], true, cx)
        }),
    ]
}

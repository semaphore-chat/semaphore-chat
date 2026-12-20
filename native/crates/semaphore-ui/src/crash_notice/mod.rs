//! The crash notice: shown at start when the last run ended in a panic of the app's own code and
//! left a report. Drawn like About (a kit [`Dialog`], over whatever is on screen, signed in or
//! not).
//!
//! It says what is true: a report was saved on this computer and nothing was sent to anyone.
//! "Open folder" emits [`CrashNoticeEvent::OpenFolder`]; the owner opens the logs folder through
//! its `open_path` seam, and when that can't be done calls [`CrashNoticeDialog::set_folder_path`],
//! which shows the path as text to select and copy.

#[cfg(feature = "stories")]
pub mod stories;
#[cfg(test)]
mod tests;

use crate::kit::{Button, Dialog, TextField, Variant, spacing, text, text_state};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;

pub const TITLE: &str = "Semaphore Chat closed unexpectedly";

/// The notice's body, naming the report's file.
pub fn body(file_name: &str) -> String {
    format!(
        "The last time it ran, the app crashed. A report was saved on this computer. Nothing was \
         sent to anyone. If you report the problem, you can attach it: {file_name}."
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrashNoticeEvent {
    /// Escape, the backdrop or Close: the owner takes the dialog out of its tree.
    Close,
    /// "Open folder": the owner opens the folder the report is in.
    OpenFolder,
}

pub struct CrashNoticeDialog {
    file_name: SharedString,
    /// Set when the folder couldn't be opened: where it is, as text to select.
    folder: Option<Entity<InputState>>,
    /// Escape is the dialog's only while the focus is inside it, so it takes the focus on its
    /// first draw, as About does.
    focus: FocusHandle,
    took_focus: bool,
}

impl EventEmitter<CrashNoticeEvent> for CrashNoticeDialog {}

impl CrashNoticeDialog {
    pub fn new(
        file_name: impl Into<SharedString>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            file_name: file_name.into(),
            folder: None,
            focus: cx.focus_handle(),
            took_focus: false,
        }
    }

    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// The folder couldn't be opened: show where it is, so it can be copied.
    pub fn set_folder_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let state = text_state(window, cx, false);
        state.update(cx, |state, cx| state.set_value(path.to_owned(), window, cx));
        self.folder = Some(state);
        cx.notify();
    }

    /// Whether the folder's path is shown (the folder couldn't be opened).
    pub fn shows_folder_path(&self) -> bool {
        self.folder.is_some()
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(CrashNoticeEvent::Close);
    }
}

impl Render for CrashNoticeDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.took_focus {
            self.took_focus = true;
            window.focus(&self.focus, cx);
        }
        let width = if crate::panel::common::is_phone(window) {
            f32::from(window.viewport_size().width)
        } else {
            444.
        };
        let message = body(&self.file_name);
        let close = cx.entity().downgrade();
        let open = cx.entity().downgrade();
        let backdrop = cx.entity().downgrade();
        Dialog::new("crash-notice-dialog", TITLE)
            .width(width)
            .body(
                div()
                    .id("crash-notice")
                    .test_support()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(spacing(1.))
                    .child(div().absolute().size_0().track_focus(&self.focus))
                    .child(
                        text(Variant::Body2, message.clone())
                            .id("crash-notice-text")
                            .test_support()
                            .aria_label(message),
                    )
                    .children(
                        self.folder
                            .as_ref()
                            .map(|state| TextField::new("crash-notice-folder", state, "Folder")),
                    ),
            )
            // Close first: focus starts on the first action, so a stray Enter is safe.
            .action(
                Button::new("crash-notice-close", "Close")
                    .primary()
                    .on_click(move |_, _, cx| {
                        close.update(cx, |dialog, cx| dialog.close(cx)).ok();
                    }),
            )
            .action(
                Button::new("crash-notice-open-folder", "Open folder")
                    .text()
                    .on_click(move |_, _, cx| {
                        open.update(cx, |_, cx| cx.emit(CrashNoticeEvent::OpenFolder))
                            .ok();
                    }),
            )
            .on_close(move |_, cx| {
                backdrop.update(cx, |dialog, cx| dialog.close(cx)).ok();
            })
    }
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}

//! The crash notice's stories: as shown at start, and with the folder's path when it couldn't be
//! opened. Desktop and phone widths come from the review's sizes.

use super::CrashNoticeDialog;
use crate::dms::stories::dialog_framed;
use crate::stories::Story;
use gpui_kit::*;

/// A report's name, as `crash.rs` writes it.
const REPORT: &str = "crash-20261220-091500-123-4242.txt";
const FOLDER: &str = "/home/aiko/.local/share/semaphore-chat/logs";

fn notice(window: &mut Window, cx: &mut App, folder: Option<&str>) -> AnyView {
    let dialog = cx.new(|cx| CrashNoticeDialog::new(REPORT, window, cx));
    if let Some(folder) = folder {
        dialog.update(cx, |dialog, cx| dialog.set_folder_path(folder, window, cx));
    }
    dialog_framed(dialog.into(), cx)
}

pub fn stories() -> Vec<Story> {
    vec![
        Story::new("crash-notice", |_, window, cx| notice(window, cx, None)),
        Story::new("crash-notice-no-folder", |_, window, cx| {
            notice(window, cx, Some(FOLDER))
        }),
    ]
}

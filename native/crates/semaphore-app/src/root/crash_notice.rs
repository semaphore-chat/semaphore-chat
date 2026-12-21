//! The crash notice: the last run ended in a panic of the app's own code and left a report.
//!
//! The dialog is the UI crate's (`semaphore_ui::crash_notice`), drawn over whatever is on screen,
//! signed in or not. The report is the one `main` read before anything wrote another
//! (`AppConfig::crash_report`); showing the notice marks it seen, so it is said once even if this
//! run also ends badly. Nothing is sent anywhere: "Open folder" opens the logs folder through the
//! `open_path` seam, and a folder that isn't there shows its path instead.

use super::AppRoot;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_ui::crash_notice::{CrashNoticeDialog, CrashNoticeEvent};
use std::path::PathBuf;

/// The crash notice on the root.
#[derive(Default)]
pub(super) struct CrashNotice {
    pub dialog: Option<Entity<CrashNoticeDialog>>,
    _subscription: Option<Subscription>,
}

impl CrashNotice {
    /// The notice for `report`, if there is one. Marks the report seen.
    pub(super) fn open(
        report: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<AppRoot>,
    ) -> Self {
        let Some(report) = report else {
            return Self::default();
        };
        let folder = report.parent().map(PathBuf::from);
        if let Some(folder) = &folder {
            crate::crash::mark_seen(folder);
        }
        let file_name = report
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dialog = cx.new(|cx| CrashNoticeDialog::new(file_name, window, cx));
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            move |root, dialog, event: &CrashNoticeEvent, window, cx| match event {
                CrashNoticeEvent::Close => {
                    root.crash_notice = CrashNotice::default();
                    cx.notify();
                }
                CrashNoticeEvent::OpenFolder => match &folder {
                    Some(folder) if folder.is_dir() => crate::open_path(folder, cx),
                    other => {
                        let shown = other
                            .as_ref()
                            .map(|folder| folder.display().to_string())
                            .unwrap_or_default();
                        dialog.update(cx, |dialog, cx| dialog.set_folder_path(&shown, window, cx));
                    }
                },
            },
        );
        Self {
            dialog: Some(dialog),
            _subscription: Some(subscription),
        }
    }
}

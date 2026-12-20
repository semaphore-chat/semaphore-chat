//! The crash notice on the root: shown once, and "Open folder" opens the logs folder.

use super::crash_notice::CrashNotice;
use super::inbox::tests::{AppRig, app_rig};
use crate::{SavePath, Seams};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// A logs folder of its own under the temp directory, removed when the test ends.
struct Logs(PathBuf);

impl Logs {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "semaphore-crash-notice-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn report(&self) -> PathBuf {
        let path = self.0.join(format!(
            "{}20261220-091500-123-4242.txt",
            crate::crash::PREFIX
        ));
        std::fs::write(&path, "report").unwrap();
        path
    }
}

impl Drop for Logs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The opener the app would use, replaced by a recorder; returns what was opened.
fn recording_opener(cx: &mut TestAppContext) -> Rc<RefCell<Vec<PathBuf>>> {
    let opened = Rc::new(RefCell::new(Vec::new()));
    let recorded = opened.clone();
    let save_path: SavePath = Rc::new(|_, _| Task::ready(Ok(None)));
    cx.update(|cx| {
        cx.set_global(Seams {
            pick_files: Rc::new(|_, _| Task::ready(None)),
            save_path,
            open_url: Rc::new(|_: &str, _: &mut App| {}),
            open_path: Rc::new(move |path: &Path, _: &mut App| {
                recorded.borrow_mut().push(path.to_owned())
            }),
        })
    });
    opened
}

fn show(cx: &mut TestAppContext, rig: &AppRig, report: Option<PathBuf>) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.crash_notice = CrashNotice::open(report, window, cx)
        });
        window.render_frame(cx);
    })
    .expect("window");
    cx.run_until_parked();
}

fn has(cx: &mut TestAppContext, rig: &AppRig, id: &str) -> bool {
    let id = id.to_owned();
    cx.update_window(rig.window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .expect("window")
}

#[gpui_kit::test]
fn no_report_shows_no_notice(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    show(cx, &rig, None);
    assert!(!has(cx, &rig, "crash-notice"));
}

#[gpui_kit::test]
fn the_notice_is_shown_once_even_if_this_run_ends_badly(cx: &mut TestAppContext) {
    let logs = Logs::new();
    let report = logs.report();
    assert_eq!(crate::crash::unseen_report(&logs.0), Some(report.clone()));
    let rig = app_rig(cx, false);
    show(cx, &rig, Some(report));
    assert!(has(cx, &rig, "crash-notice"));
    // Showing it marked the report: a start after a run that crashed again before any clean exit
    // doesn't say it a second time.
    assert_eq!(crate::crash::unseen_report(&logs.0), None);
    // Close takes it away.
    cx.update_window(rig.window, |_, window, cx| {
        window.click("crash-notice-close", cx)
    })
    .expect("window");
    cx.run_until_parked();
    assert!(!has(cx, &rig, "crash-notice"));
}

#[gpui_kit::test]
fn open_folder_opens_the_logs_folder(cx: &mut TestAppContext) {
    let logs = Logs::new();
    let report = logs.report();
    let rig = app_rig(cx, false);
    let opened = recording_opener(cx);
    show(cx, &rig, Some(report));
    cx.update_window(rig.window, |_, window, cx| {
        window.click("crash-notice-open-folder", cx)
    })
    .expect("window");
    cx.run_until_parked();
    assert_eq!(*opened.borrow(), std::slice::from_ref(&logs.0));
    assert!(
        !has(cx, &rig, "crash-notice-folder"),
        "opened, so no path is shown"
    );
}

#[gpui_kit::test]
fn a_folder_that_cannot_be_opened_shows_its_path(cx: &mut TestAppContext) {
    let gone = std::env::temp_dir().join("semaphore-crash-notice-gone");
    let rig = app_rig(cx, false);
    let opened = recording_opener(cx);
    show(
        cx,
        &rig,
        Some(gone.join(format!(
            "{}20261220-091500-123-4242.txt",
            crate::crash::PREFIX
        ))),
    );
    cx.update_window(rig.window, |_, window, cx| {
        window.click("crash-notice-open-folder", cx)
    })
    .expect("window");
    cx.run_until_parked();
    assert!(opened.borrow().is_empty());
    assert!(has(cx, &rig, "crash-notice-folder"));
}

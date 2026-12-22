//! Saving a download: one test for each row of the outcome table, a cancelled dialog being
//! silent, the system's dialog starting in Downloads, and the fetch-and-write path itself.

use super::downloads::{Download, SaveOutcome, Target, fetch_and_write};
use super::inbox::tests::{AppRig, app_rig};
use crate::files::{self, WriteError};
use crate::{OpenPath, SavePath, Seams};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use semaphore_ui::downloads as words;
use semaphore_ui::kit::Toasts;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

fn download(id: &str, name: &str) -> Download {
    let mut download = Download::new(name, "file-1");
    download.toast_id = Some(id.to_owned());
    download
}

/// The save dialog and the opener the app would use, replaced by fakes; returns what was opened.
fn seams(cx: &mut TestAppContext, save_path: SavePath) -> Rc<RefCell<Vec<PathBuf>>> {
    let opened = Rc::new(RefCell::new(Vec::new()));
    let recorded = opened.clone();
    let open_path: OpenPath = Rc::new(move |path: &std::path::Path, _: &mut App| {
        recorded.borrow_mut().push(path.to_owned())
    });
    cx.update(|cx| {
        cx.set_global(Seams {
            pick_files: Rc::new(|_, _| Task::ready(None)),
            save_path,
            open_url: Rc::new(|_: &str, _: &mut App| {}),
            open_path,
        })
    });
    opened
}

/// What the toast `id` says, after a frame so the window has its toast region.
fn said(cx: &mut TestAppContext, rig: &AppRig, id: &str) -> Option<String> {
    cx.update_window(rig.window, |_, window, cx| {
        window.render_frame(cx);
        Toasts::of(window, cx).and_then(|toasts| toasts.message_of(id, cx))
    })
    .expect("window")
}

fn finish(cx: &mut TestAppContext, rig: &AppRig, id: &str, outcome: SaveOutcome) -> Option<String> {
    let subject = download(id, "holiday.png");
    rig.root
        .update(cx, |root, cx| root.finish_download(&subject, outcome, cx));
    cx.run_until_parked();
    said(cx, rig, id)
}

#[gpui_kit::test]
fn a_saved_file_says_so_and_opens_its_folder(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    let opened = seams(cx, Rc::new(|_, _| Task::ready(Ok(None))));
    let saved = SaveOutcome::Saved(PathBuf::from("/home/aiko/Downloads/holiday.png"));
    assert_eq!(
        finish(cx, &rig, "saved", saved).as_deref(),
        Some("Saved holiday.png")
    );
    cx.update_window(rig.window, |_, window, cx| window.click("saved-action", cx))
        .expect("window");
    cx.run_until_parked();
    assert_eq!(*opened.borrow(), [PathBuf::from("/home/aiko/Downloads")]);
}

#[gpui_kit::test]
fn a_failed_download_names_the_file_and_the_remedy(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    assert_eq!(
        finish(cx, &rig, "failed", SaveOutcome::DownloadFailed).as_deref(),
        Some("Couldn't download holiday.png. Check your connection and try again.")
    );
}

#[gpui_kit::test]
fn a_failed_write_says_why(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    for (reason, line) in [
        (
            WriteError::Permission,
            "Couldn't save holiday.png. You don't have permission to save there.",
        ),
        (
            WriteError::Full,
            "Couldn't save holiday.png. The disk is full.",
        ),
        (
            WriteError::Other,
            "Couldn't save holiday.png. Try another folder.",
        ),
    ] {
        let id = format!("not-saved-{reason:?}");
        assert_eq!(
            finish(cx, &rig, &id, SaveOutcome::NotSaved(reason)).as_deref(),
            Some(line)
        );
    }
}

#[gpui_kit::test]
fn no_save_window_says_so_and_offers_downloads(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    seams(
        cx,
        Rc::new(|_, _| Task::ready(Err("no portal on this desktop".to_owned()))),
    );
    let subject = download("no-window", "holiday.png");
    rig.root.update(cx, |root, cx| root.download(subject, cx));
    cx.run_until_parked();
    assert_eq!(
        said(cx, &rig, "no-window").as_deref(),
        Some("Couldn't open the save window.")
    );
    // The action is there: "Save to Downloads".
    let offered = cx
        .update_window(rig.window, |_, window, _| {
            window.try_find("no-window-action").is_some()
        })
        .expect("window");
    assert!(offered, "the toast offers {:?}", words::SAVE_TO_DOWNLOADS);
}

#[gpui_kit::test]
fn a_cancelled_dialog_is_silent(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    // The system's dialog (no seam installed), answered "cancelled".
    let subject = download("cancelled", "holiday.png");
    rig.root.update(cx, |root, cx| root.download(subject, cx));
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert_eq!(said(cx, &rig, "cancelled"), None);
    let showing = cx
        .update_window(rig.window, |_, window, cx| {
            Toasts::of(window, cx).and_then(|toasts| toasts.showing(cx))
        })
        .expect("window");
    assert_eq!(showing, None, "nothing at all is said");
}

#[gpui_kit::test]
fn a_clip_whose_session_ended_during_the_dialog_is_dropped(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    seams(
        cx,
        Rc::new(|_, _| Task::ready(Err("no portal on this desktop".to_owned()))),
    );
    let session = Rc::new(());
    for (id, ended, line) in [
        ("running", false, Some(words::NO_DIALOG)),
        ("ended", true, None),
    ] {
        let mut subject = download(id, "clip.mp4");
        let its_session = if ended { Rc::new(()) } else { session.clone() };
        subject.clip = Some(("clip-1".to_owned(), Rc::downgrade(&its_session)));
        rig.root.update(cx, |root, cx| root.download(subject, cx));
        drop(its_session);
        cx.run_until_parked();
        assert_eq!(said(cx, &rig, id).as_deref(), line, "{id}");
    }
}

#[gpui_kit::test]
fn the_save_dialog_starts_in_downloads(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    let subject = download("starts", "holiday.png");
    rig.root.update(cx, |root, cx| root.download(subject, cx));
    let started_in = Rc::new(RefCell::new(None));
    let seen = started_in.clone();
    cx.simulate_new_path_selection(move |directory| {
        *seen.borrow_mut() = Some(directory.to_owned());
        None
    });
    cx.run_until_parked();
    assert_eq!(started_in.borrow().clone(), Some(files::downloads_dir()));
}

/// A folder of its own under the temp directory, removed when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "semaphore-downloads-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn a_fetched_file_is_written_where_the_user_chose() {
    let folder = Folder::new();
    let path = folder.0.join("picked.png");
    let outcome = run(fetch_and_write(
        async { Ok(b"bytes".to_vec()) },
        "holiday.png",
        Target::Chosen(path.clone()),
    ));
    assert_eq!(outcome, SaveOutcome::Saved(path.clone()));
    assert_eq!(std::fs::read(path).unwrap(), b"bytes");
}

#[test]
fn a_fetch_that_fails_writes_nothing_and_keeps_the_old_file() {
    let folder = Folder::new();
    let path = folder.0.join("picked.png");
    std::fs::write(&path, b"old").unwrap();
    let outcome = run(fetch_and_write(
        async { Err("the connection dropped".to_owned()) },
        "holiday.png",
        Target::Chosen(path.clone()),
    ));
    assert_eq!(outcome, SaveOutcome::DownloadFailed);
    assert_eq!(std::fs::read(path).unwrap(), b"old");
}

#[test]
fn a_write_that_fails_is_not_saved_and_names_a_reason() {
    let folder = Folder::new();
    let path = folder.0.join("missing-folder").join("picked.png");
    let outcome = run(fetch_and_write(
        async { Ok(Vec::new()) },
        "holiday.png",
        Target::Chosen(path),
    ));
    assert_eq!(outcome, SaveOutcome::NotSaved(WriteError::Other));
}

#[test]
fn save_to_downloads_takes_a_free_name_and_cleans_the_server_name() {
    let folder = Folder::new();
    std::fs::write(folder.0.join("report.pdf"), b"mine").unwrap();
    let outcome = run(fetch_and_write(
        async { Ok(b"theirs".to_vec()) },
        "../../etc/report.pdf",
        Target::Downloads(folder.0.clone()),
    ));
    let expected = folder.0.join("report (1).pdf");
    assert_eq!(outcome, SaveOutcome::Saved(expected.clone()));
    assert_eq!(std::fs::read(expected).unwrap(), b"theirs");
    assert_eq!(std::fs::read(folder.0.join("report.pdf")).unwrap(), b"mine");
}

#[test]
fn a_download_is_named_by_the_clean_name() {
    let download = Download::new("..\\..\\evil\u{202E}fdp.exe", "f");
    assert_eq!(download.name, "evilfdp.exe");
}

/// A picture that failed while the connection was away is asked for again once it is back.
#[gpui_kit::test]
fn a_reconnect_lets_failed_pictures_be_asked_for_again(cx: &mut TestAppContext) {
    use semaphore_core::ConnectionState;
    use semaphore_core::platform::CoreEvent;
    let rig = app_rig(cx, false);
    let path = "semaphore-file/file/failed-before-a-reconnect";
    let store = files::store();
    assert!(store.begin(path));
    store.finish(path, Err(files::FetchFailure::passing("offline", None)));
    let connection = |cx: &mut TestAppContext, state| {
        rig.root.update(cx, |root, cx| {
            root.on_core(&CoreEvent::ConnectionChanged { state }, cx)
        });
    };

    connection(cx, ConnectionState::Disconnected);
    assert_eq!(store.have(path), files::Have::Unavailable);
    connection(cx, ConnectionState::Connected);
    assert_eq!(store.have(path), files::Have::Nothing);
}

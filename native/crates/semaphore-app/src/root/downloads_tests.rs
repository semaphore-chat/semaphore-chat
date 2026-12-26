//! Saving a download: one test for each row of the outcome table, a cancelled dialog being
//! silent, the system's dialog starting in Downloads, and the fetch-and-write path itself.

use super::downloads::{Download, ProgressGate, Running, SaveOutcome, Target, fetch_and_write};
use super::inbox::tests::{AppRig, app_rig};
use crate::files::{self, WriteError};
use crate::{OpenPath, SavePath, Seams};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use semaphore_core::backend::FileWriteError;
use semaphore_core::platform::CoreError;
use semaphore_core::uploads::FileSaveError;
use semaphore_ui::downloads as words;
use semaphore_ui::kit::Toasts;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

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

fn run<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn a_streamed_file_is_written_where_the_user_chose() {
    let folder = Folder::new();
    let path = folder.0.join("picked.png");
    let outcome = run(fetch_and_write(
        |writer| async move {
            for piece in b"bytes".chunks(2) {
                writer.write(piece).await.map_err(FileSaveError::Write)?;
            }
            Ok(())
        },
        "holiday.png",
        Target::Chosen(path.clone()),
        None,
    ));
    assert_eq!(outcome, SaveOutcome::Saved(path.clone()));
    assert_eq!(std::fs::read(path).unwrap(), b"bytes");
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1);
}

#[test]
fn a_fetch_that_fails_writes_nothing_and_keeps_the_old_file() {
    let folder = Folder::new();
    let path = folder.0.join("picked.png");
    std::fs::write(&path, b"old").unwrap();
    let outcome = run(fetch_and_write(
        |_writer| async {
            Err::<(), _>(FileSaveError::Download(CoreError::Failed {
                message: "the connection dropped".to_owned(),
            }))
        },
        "holiday.png",
        Target::Chosen(path.clone()),
        None,
    ));
    assert_eq!(outcome, SaveOutcome::DownloadFailed);
    assert_eq!(std::fs::read(path).unwrap(), b"old");
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1);
}

#[test]
fn a_write_that_fails_is_not_saved_and_names_a_reason() {
    let folder = Folder::new();
    let path = folder.0.join("missing-folder").join("picked.png");
    let outcome = run(fetch_and_write(
        |_writer| async { Ok::<(), FileSaveError>(()) },
        "holiday.png",
        Target::Chosen(path),
        None,
    ));
    assert_eq!(outcome, SaveOutcome::NotSaved(WriteError::Other));
}

#[test]
fn a_disk_write_error_leaves_no_file_behind() {
    let folder = Folder::new();
    let path = folder.0.join("picked.png");
    let outcome = run(fetch_and_write(
        |writer| async move {
            writer
                .write(b"half a file")
                .await
                .map_err(FileSaveError::Write)?;
            Err(FileSaveError::Write(FileWriteError::Full))
        },
        "holiday.png",
        Target::Chosen(path.clone()),
        None,
    ));
    assert_eq!(outcome, SaveOutcome::NotSaved(WriteError::Full));
    assert!(!path.exists());
    assert_eq!(
        std::fs::read_dir(&folder.0).unwrap().count(),
        0,
        "no temporary file is left"
    );

    let folder = Folder::new();
    let outcome = run(fetch_and_write(
        |writer| async move {
            writer
                .write(b"half a file")
                .await
                .map_err(FileSaveError::Write)?;
            Err(FileSaveError::Write(FileWriteError::Full))
        },
        "report.pdf",
        Target::Downloads(folder.0.clone()),
        None,
    ));
    assert_eq!(outcome, SaveOutcome::NotSaved(WriteError::Full));
    assert_eq!(
        std::fs::read_dir(&folder.0).unwrap().count(),
        0,
        "no reserved name is left"
    );
}

#[test]
fn a_cancelled_fetch_leaves_nothing_behind() {
    let folder = Folder::new();
    let path = folder.0.join("picked.bin");
    let outcome = run(fetch_and_write(
        |writer| async move {
            writer
                .write(b"partial")
                .await
                .map_err(FileSaveError::Write)?;
            Err(FileSaveError::Write(FileWriteError::Cancelled))
        },
        "holiday.bin",
        Target::Chosen(path.clone()),
        None,
    ));
    assert_eq!(outcome, SaveOutcome::Cancelled);
    assert!(!path.exists());
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 0);
}

#[test]
fn a_dropped_download_removes_its_temporary_file() {
    let folder = Folder::new();
    let path = folder.0.join("picked.bin");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (started, hearing) = tokio::sync::oneshot::channel();
        let target = path.clone();
        let task = tokio::spawn(async move {
            fetch_and_write(
                move |writer| async move {
                    writer
                        .write(b"some bytes")
                        .await
                        .map_err(FileSaveError::Write)?;
                    let _ = started.send(());
                    std::future::pending::<()>().await;
                    Ok::<(), FileSaveError>(())
                },
                "big.bin",
                Target::Chosen(target),
                None,
            )
            .await
        });
        let _ = tokio::time::timeout(Duration::from_secs(5), hearing)
            .await
            .expect("some bytes were written");
        assert!(std::fs::read_dir(&folder.0).unwrap().next().is_some());
        task.abort();
        let _ = task.await;
        tokio::task::yield_now().await;
        assert!(!path.exists());
        assert_eq!(
            std::fs::read_dir(&folder.0).unwrap().count(),
            0,
            "no temporary file is left"
        );
    });
}

#[test]
fn progress_updates_at_most_four_times_a_second() {
    let start = Instant::now();
    let mut gate = ProgressGate::new();
    assert!(gate.due(start));
    assert!(!gate.due(start + Duration::from_millis(249)));
    assert!(gate.due(start + Duration::from_millis(250)));
    assert!(!gate.due(start + Duration::from_millis(499)));
    assert!(gate.due(start + Duration::from_millis(500)));
    let mut sent = 0;
    let mut gate = ProgressGate::new();
    for ms in 0..1000 {
        if gate.due(start + Duration::from_millis(ms)) {
            sent += 1;
        }
    }
    assert!(sent <= 4, "{sent} updates in a second");
}

#[test]
fn save_to_downloads_takes_a_free_name_and_cleans_the_server_name() {
    let folder = Folder::new();
    std::fs::write(folder.0.join("report.pdf"), b"mine").unwrap();
    let outcome = run(fetch_and_write(
        |writer| async move {
            writer
                .write(b"theirs")
                .await
                .map_err(FileSaveError::Write)?;
            Ok(())
        },
        "../../etc/report.pdf",
        Target::Downloads(folder.0.clone()),
        None,
    ));
    let expected = folder.0.join("report (1).pdf");
    assert_eq!(outcome, SaveOutcome::Saved(expected.clone()));
    assert_eq!(std::fs::read(expected).unwrap(), b"theirs");
    assert_eq!(std::fs::read(folder.0.join("report.pdf")).unwrap(), b"mine");
}

/// A download writing into `path` and waiting there, for the app's Cancel and sign-out paths.
fn live_download(path: PathBuf) -> (tokio::runtime::Runtime, tokio::task::AbortHandle) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (started, hearing) = tokio::sync::oneshot::channel();
    let abort = runtime.block_on(async move {
        let task = tokio::spawn(async move {
            let _ = fetch_and_write(
                move |writer| async move {
                    writer
                        .write(b"some bytes")
                        .await
                        .map_err(FileSaveError::Write)?;
                    let _ = started.send(());
                    std::future::pending::<()>().await;
                    Ok::<(), FileSaveError>(())
                },
                "big.bin",
                Target::Chosen(path),
                None,
            )
            .await;
        });
        let abort = task.abort_handle();
        let _ = tokio::time::timeout(Duration::from_secs(5), hearing)
            .await
            .expect("some bytes were written");
        abort
    });
    (runtime, abort)
}

fn wait_empty(runtime: &tokio::runtime::Runtime, dir: &std::path::Path) {
    runtime.block_on(async {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while std::fs::read_dir(dir).unwrap().next().is_some() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "a temporary file was left behind"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
}

#[gpui_kit::test]
fn cancelling_a_download_from_the_toast_stops_it_and_leaves_nothing(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    let folder = Folder::new();
    let path = folder.0.join("big.bin");
    let (runtime, abort) = live_download(path.clone());
    let subject = download("cancel-me", "big.bin");
    rig.root.update(cx, |root, cx| {
        root.downloads.insert(
            subject.id,
            Running {
                abort,
                download: subject.clone(),
            },
        );
        root.download_progress(&subject, 11 * 1024 * 1024, Some(20 * 1024 * 1024), cx);
    });
    cx.run_until_parked();
    assert_eq!(
        said(cx, &rig, "cancel-me").as_deref(),
        Some("Downloading big.bin, 55%")
    );
    cx.update_window(rig.window, |_, window, cx| {
        window.click("cancel-me-action", cx)
    })
    .expect("window");
    cx.run_until_parked();
    wait_empty(&runtime, &folder.0);
    assert!(!path.exists());
    assert_eq!(said(cx, &rig, "cancel-me"), None);
}

#[gpui_kit::test]
fn signing_out_stops_a_download_and_leaves_nothing(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    let folder = Folder::new();
    let path = folder.0.join("big.bin");
    let (runtime, abort) = live_download(path.clone());
    let subject = download("sign-out", "big.bin");
    rig.root.update(cx, |root, cx| {
        root.downloads.insert(
            subject.id,
            Running {
                abort,
                download: subject.clone(),
            },
        );
        root.download_progress(&subject, 11 * 1024 * 1024, Some(20 * 1024 * 1024), cx);
    });
    cx.run_until_parked();
    rig.root.update(cx, |root, cx| root.sign_out(cx));
    cx.run_until_parked();
    wait_empty(&runtime, &folder.0);
    assert!(!path.exists());
    assert_eq!(said(cx, &rig, "sign-out"), None);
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

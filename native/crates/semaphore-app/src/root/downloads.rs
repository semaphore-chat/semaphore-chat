//! Saving a download: an attachment, a picture or a clip, through one streaming path
//! ([`AppRoot::save_bytes`]).
//!
//! The user picks where (`crate::ask_save_path`), the bytes are streamed off the UI thread into a
//! temporary file beside the target (`files::PendingDownload`: `create_new` with a random name,
//! fsync, then renamed into place, so a failure, cancel or sign-out leaves no half file and keeps
//! any existing one), and a toast says how it went. For a file over 10 MB the toast shows progress
//! and offers Cancel while it runs. A save dialog the user cancels is silent. When the system can't
//! open the dialog, the toast offers "Save to Downloads", which never replaces a file
//! (`files::PendingDownload::begin_new`).
//!
//! What a name is, and what the toasts say, are `files::safe_file_name` and
//! `semaphore_ui::downloads`. Logs carry file ids and error kinds, never names.

use super::AppRoot;
use crate::files::{self, WriteError};
use gpui_kit::*;
use semaphore_core::backend::{FileWriteError, FileWriter};
use semaphore_core::uploads::FileSaveError;
use semaphore_ui::downloads as words;
use semaphore_ui::kit::ToastRequest;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Weak;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Progress goes to the toast at most this often: four times a second.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// Files larger than this show a progress toast with Cancel.
const PROGRESS_ABOVE: u64 = 10 * 1024 * 1024;

static NEXT_DOWNLOAD: AtomicU64 = AtomicU64::new(1);

/// A file to save: what the toast calls it, and where the server keeps it.
#[derive(Clone)]
pub(super) struct Download {
    /// Stable while the download runs, so progress and Cancel land on the right one.
    pub id: u64,
    /// The name shown and suggested, already cleaned ([`files::safe_file_name`]).
    pub name: String,
    pub file_id: String,
    /// One id per subject: a clip's toasts replace each other. Default: a fresh id each.
    pub toast_id: Option<String>,
    /// A clip of the library: its row shows "downloading" meanwhile, and nothing is said once the
    /// session it belongs to is gone.
    pub clip: Option<(String, Weak<()>)>,
}

impl Download {
    pub(super) fn new(filename: &str, file_id: &str) -> Self {
        Self {
            id: NEXT_DOWNLOAD.fetch_add(1, Ordering::Relaxed),
            name: files::safe_file_name(filename),
            file_id: file_id.to_owned(),
            toast_id: None,
            clip: None,
        }
    }

    /// The clip's session ended: nothing more is fetched, written or said for it.
    fn is_stale(&self) -> bool {
        matches!(&self.clip, Some((_, session)) if session.upgrade().is_none())
    }
}

/// Where a download goes.
#[derive(Clone)]
pub(super) enum Target {
    /// The path the user confirmed in the save dialog (replacing what is there was their call).
    Chosen(PathBuf),
    /// A free name in this folder, the Downloads folder.
    Downloads(PathBuf),
}

/// How a download ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SaveOutcome {
    Saved(PathBuf),
    DownloadFailed,
    NotSaved(WriteError),
    Cancelled,
}

/// A download running now: its task can be stopped, and it knows its toast and clip.
pub(super) struct Running {
    pub(super) abort: tokio::task::AbortHandle,
    pub(super) download: Download,
}

/// The downloads that can be cancelled, by id.
#[derive(Default)]
pub(super) struct Active {
    by_id: HashMap<u64, Running>,
}

impl Active {
    pub(super) fn insert(&mut self, id: u64, running: Running) {
        self.by_id.insert(id, running);
    }

    fn remove(&mut self, id: u64) -> Option<Running> {
        self.by_id.remove(&id)
    }

    fn contains(&self, id: u64) -> bool {
        self.by_id.contains_key(&id)
    }

    fn ids(&self) -> Vec<u64> {
        self.by_id.keys().copied().collect()
    }
}

/// Sends progress at most four times a second.
pub(super) struct ProgressGate {
    last: Option<Instant>,
}

impl ProgressGate {
    pub(super) fn new() -> Self {
        Self { last: None }
    }

    pub(super) fn due(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < PROGRESS_EVERY)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

fn toast_id(download: &Download) -> String {
    download
        .toast_id
        .clone()
        .unwrap_or_else(|| format!("download-{}", download.id))
}

fn percent(written: u64, total: u64) -> u8 {
    ((u128::from(written.min(total)) * 100) / u128::from(total)).min(100) as u8
}

fn write_reason(reason: FileWriteError) -> WriteError {
    match reason {
        FileWriteError::Permission => WriteError::Permission,
        FileWriteError::Full => WriteError::Full,
        FileWriteError::Other | FileWriteError::Cancelled => WriteError::Other,
    }
}

/// Streams the file to `target` through `fetch`, which writes into the writer it is given, then
/// commits it into place.
pub(super) async fn fetch_and_write<F, Fut>(
    fetch: F,
    name: &str,
    target: Target,
    progress: Option<files::SaveProgress>,
) -> SaveOutcome
where
    F: FnOnce(Arc<dyn FileWriter>) -> Fut,
    Fut: Future<Output = Result<(), FileSaveError>>,
{
    let pending = match target {
        Target::Chosen(path) => files::PendingDownload::begin_at(path, progress).await,
        Target::Downloads(dir) => {
            files::PendingDownload::begin_new(dir, name.to_owned(), progress).await
        }
    };
    let pending = match pending {
        Ok(pending) => Arc::new(pending),
        Err(reason) => return SaveOutcome::NotSaved(reason),
    };
    let writer: Arc<dyn FileWriter> = pending.clone();
    match fetch(writer).await {
        Ok(()) => match pending.commit().await {
            Ok(path) => SaveOutcome::Saved(path),
            Err(reason) => SaveOutcome::NotSaved(reason),
        },
        Err(FileSaveError::Write(FileWriteError::Cancelled)) => SaveOutcome::Cancelled,
        Err(FileSaveError::Write(reason)) => SaveOutcome::NotSaved(write_reason(reason)),
        Err(FileSaveError::Download(error)) => {
            log::warn!("downloading a file: {error}");
            SaveOutcome::DownloadFailed
        }
    }
}

enum Update {
    Progress { written: u64, length: Option<u64> },
    Finished(SaveOutcome),
}

impl AppRoot {
    /// Asks where to save `download`, then saves it. Cancelling does nothing; a dialog that can't
    /// open says so, with "Save to Downloads".
    pub(super) fn download(&mut self, download: Download, cx: &mut Context<Self>) {
        let chosen = crate::ask_save_path(&download.name, cx);
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            // The session can end while the dialog is open.
            if download.is_stale() {
                return;
            }
            match chosen {
                Ok(None) => {}
                Ok(Some(path)) => {
                    this.update(cx, |root, cx| {
                        root.save_bytes(download, Target::Chosen(path), cx)
                    })
                    .ok();
                }
                Err(error) => {
                    log::warn!("the save window: {error}");
                    this.update(cx, |root, cx| root.say_no_save_window(download, cx))
                        .ok();
                }
            }
        })
        .detach();
    }

    /// The one save path: streams the file off the UI thread, writes it where `target` says and
    /// says how it went.
    pub(super) fn save_bytes(
        &mut self,
        download: Download,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        // "Save to Downloads" can be pressed after the session ended.
        if download.is_stale() {
            return;
        }
        let Some(services) = self.services(cx) else {
            return;
        };
        let (core, handle) = (services.core.clone(), services.exec.handle().clone());
        self.mark_clip_downloading(&download, true, cx);
        let (file_id, name) = (download.file_id.clone(), download.name.clone());
        let (sender, receiver) = async_channel::bounded::<Update>(8);
        let progress_sender = sender.clone();
        let running = download.clone();
        let task_target = target.clone();
        let id = download.id;
        let task = handle.spawn(async move {
            let gate = std::sync::Mutex::new(ProgressGate::new());
            let progress: files::SaveProgress = Arc::new(move |written, length| {
                let mut gate = gate.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if gate.due(Instant::now()) {
                    let _ = progress_sender.try_send(Update::Progress { written, length });
                }
            });
            let fetch_core = core.clone();
            let fetch_id = file_id.clone();
            let outcome = fetch_and_write(
                move |writer| async move { fetch_core.file_to(fetch_id, writer).await },
                &name,
                task_target,
                Some(progress),
            )
            .await;
            let _ = sender.send(Update::Finished(outcome)).await;
        });
        self.downloads.insert(
            id,
            Running {
                abort: task.abort_handle(),
                download: running,
            },
        );
        cx.spawn(async move |this, cx| {
            while let Ok(update) = receiver.recv().await {
                match update {
                    Update::Progress { written, length } => {
                        this.update(cx, |root, cx| {
                            root.download_progress(&download, written, length, cx)
                        })
                        .ok();
                    }
                    Update::Finished(outcome) => {
                        this.update(cx, |root, cx| {
                            root.finish_tracked_download(&download, outcome, cx)
                        })
                        .ok();
                        break;
                    }
                }
            }
        })
        .detach();
    }

    /// Shows how far a large download is, and offers Cancel.
    pub(super) fn download_progress(
        &mut self,
        download: &Download,
        written: u64,
        length: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if !self.downloads.contains(download.id) {
            return;
        }
        let large = match length {
            Some(total) => total > PROGRESS_ABOVE,
            None => written > PROGRESS_ABOVE,
        };
        if !large {
            return;
        }
        let message = match length {
            Some(total) if total > 0 => words::downloading(&download.name, percent(written, total)),
            _ => words::downloading_amount(&download.name, written),
        };
        let root = cx.weak_entity();
        let id = download.id;
        let request = ToastRequest::new(message).id(toast_id(download)).action(
            words::CANCEL,
            move |_, cx| {
                root.update(cx, |root, cx| root.cancel_download(id, cx))
                    .ok();
            },
        );
        self.toasts().show(request, cx);
    }

    /// The user pressed Cancel: stop the task and say nothing; dropping the writer removes the
    /// temporary file.
    pub(super) fn cancel_download(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(running) = self.downloads.remove(id) else {
            return;
        };
        running.abort.abort();
        self.mark_clip_downloading(&running.download, false, cx);
        self.toasts().dismiss(&toast_id(&running.download), cx);
    }

    /// Signing out stops every download still running; their temporary files go with the tasks.
    pub(super) fn cancel_downloads(&mut self, cx: &mut Context<Self>) {
        for id in self.downloads.ids() {
            self.cancel_download(id, cx);
        }
    }

    /// A started download finished: ignore it if it was cancelled meanwhile.
    pub(super) fn finish_tracked_download(
        &mut self,
        download: &Download,
        outcome: SaveOutcome,
        cx: &mut Context<Self>,
    ) {
        if self.downloads.remove(download.id).is_none() {
            return;
        }
        let signed_out = self.core().is_some_and(|core| {
            !matches!(
                core.session(),
                semaphore_core::model::SessionState::SignedIn { .. }
            )
        });
        if signed_out {
            self.mark_clip_downloading(download, false, cx);
            self.toasts().dismiss(&toast_id(download), cx);
            return;
        }
        self.finish_download(download, outcome, cx);
    }

    /// Says how a download ended, unless the session it belonged to has ended.
    pub(super) fn finish_download(
        &mut self,
        download: &Download,
        outcome: SaveOutcome,
        cx: &mut Context<Self>,
    ) {
        if download.is_stale() {
            return;
        }
        self.mark_clip_downloading(download, false, cx);
        if outcome == SaveOutcome::Cancelled {
            self.toasts().dismiss(&toast_id(download), cx);
            return;
        }
        let name = &download.name;
        let request = match outcome {
            SaveOutcome::Saved(path) => {
                log::info!("saved a download, file {}", download.file_id);
                let request = ToastRequest::new(words::saved(name)).positive();
                match path.parent().map(PathBuf::from) {
                    Some(folder) => request.action(words::OPEN_FOLDER, move |_, cx| {
                        crate::open_path(&folder, cx)
                    }),
                    None => request,
                }
            }
            SaveOutcome::DownloadFailed => ToastRequest::new(words::download_failed(name)).danger(),
            SaveOutcome::NotSaved(reason) => {
                log::warn!(
                    "a download wasn't saved, file {}: {reason:?}",
                    download.file_id
                );
                ToastRequest::new(words::save_failed(name, reason)).danger()
            }
            SaveOutcome::Cancelled => unreachable!("handled above"),
        };
        self.show_download_toast(download, request, cx);
    }

    /// The system's save window couldn't open: say so, and offer Downloads.
    pub(super) fn say_no_save_window(&mut self, download: Download, cx: &mut Context<Self>) {
        let root = cx.weak_entity();
        let retry = download.clone();
        let request = ToastRequest::new(words::NO_DIALOG).danger().action(
            words::SAVE_TO_DOWNLOADS,
            move |_, cx| {
                root.update(cx, |root, cx| {
                    root.save_bytes(retry.clone(), Target::Downloads(files::downloads_dir()), cx)
                })
                .ok();
            },
        );
        self.show_download_toast(&download, request, cx);
    }

    /// "Open externally" couldn't hand the file over.
    pub(super) fn say_open_failed(&mut self, name: &str, cx: &mut Context<Self>) {
        self.toasts()
            .show(ToastRequest::new(words::open_failed(name)).danger(), cx);
    }

    fn show_download_toast(
        &mut self,
        download: &Download,
        request: ToastRequest,
        cx: &mut Context<Self>,
    ) {
        self.toasts().show(request.id(toast_id(download)), cx);
    }
}

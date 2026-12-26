//! Saving a download: an attachment, a picture or a clip, through one streaming path
//! ([`AppRoot::save_bytes`]).
//!
//! The user picks where (`crate::ask_save_path`), the bytes are streamed off the UI thread into a
//! temporary file beside the target (`files::PendingDownload`: `create_new` with a random name,
//! fsync, then renamed into place, so a failure, cancel or sign-out leaves no half file and keeps
//! any existing one), and a toast says how it went. While it runs, a file over 10 MB, or one that
//! has taken two seconds, has a row with its progress and Cancel in the stack above the toasts
//! (`kit::TransferStack`). "Open externally" goes the same way. Signing out stops them all, and
//! nothing is opened after it. A save dialog the user cancels is silent. When the system can't
//! open the dialog, the toast offers "Save to Downloads", which never replaces a file
//! (`files::PendingDownload::begin_new`).
//!
//! What a name is, and what the toasts say, are `files::safe_file_name` and
//! `semaphore_ui::downloads`. Logs carry file ids and error kinds, never names.

use super::AppRoot;
use super::server_root::ServerRoot;
use crate::files::{self, WriteError};
use gpui_kit::*;
use semaphore_core::backend::{DownloadPause, FileWriteError, FileWriter};
use semaphore_core::platform::CoreError;
use semaphore_core::servers::ServerId;
use semaphore_core::uploads::FileSaveError;
use semaphore_ui::downloads as words;
use semaphore_ui::kit::{
    Politeness, RowAction, RowControls, ToastRequest, TransferRow, TransferStack,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Weak;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Progress goes to the stack at most this often: four times a second.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// Files larger than this show in the stack at once; smaller ones after [`SHOW_AFTER`].
const SHOW_ABOVE: u64 = 10 * 1024 * 1024;
const SHOW_AFTER: Duration = Duration::from_secs(2);
/// The longest wait a server may ask for before the download says so and stops
/// (`semaphore_net`'s own limit).
const LONGEST_WAIT_MS: u64 = 60_000;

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
    /// "Open externally": the finished file is opened, not announced.
    pub open: bool,
    /// The server it was asked of, from the click to the end; the one on screen then, if unset.
    pub server: Option<ServerId>,
}

impl Download {
    pub(super) fn new(filename: &str, file_id: &str) -> Self {
        Self {
            id: NEXT_DOWNLOAD.fetch_add(1, Ordering::Relaxed),
            name: files::safe_file_name(filename),
            file_id: file_id.to_owned(),
            toast_id: None,
            clip: None,
            open: false,
            server: None,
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
    /// The app's own folder, for a file that is about to be opened: the folder is made, and the
    /// file is kept only with the downloaded mark.
    ToOpen(PathBuf),
}

/// How a download ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SaveOutcome {
    Saved(PathBuf),
    DownloadFailed,
    /// The server asked for a longer wait than a download sits through.
    AskedToWait,
    NotSaved(WriteError),
    Cancelled,
}

/// A download running now: its task can be stopped, and its row knows how far it is.
pub(super) struct Running {
    pub(super) abort: tokio::task::AbortHandle,
    pub(super) download: Download,
    /// Stops Cancel from landing once the file is going into place.
    pub(super) gate: Arc<files::CommitGate>,
    written: u64,
    length: Option<u64>,
    pause: Option<DownloadPause>,
    /// It has run for [`SHOW_AFTER`].
    slow: bool,
    /// A screen reader has heard that it started, and that it is waiting.
    said_started: bool,
    said_waiting: bool,
    /// The session ended while the file was already going into place.
    signed_out: bool,
    /// The server the file is from.
    server: Option<semaphore_core::servers::ServerId>,
}

impl Running {
    pub(super) fn new(abort: tokio::task::AbortHandle, download: Download) -> Self {
        Self {
            abort,
            download,
            gate: Arc::default(),
            written: 0,
            length: None,
            pause: None,
            slow: false,
            said_started: false,
            said_waiting: false,
            signed_out: false,
            server: None,
        }
    }

    fn shows(&self) -> bool {
        self.slow
            || self.written > SHOW_ABOVE
            || self.length.is_some_and(|total| total > SHOW_ABOVE)
    }

    fn row(&self) -> TransferRow {
        let percent = self
            .length
            .filter(|total| *total > 0)
            .map(|total| (self.written as f64 / total as f64 * 100.).min(100.) as f32);
        let detail = match self.pause {
            Some(why) => pause_words(why).to_owned(),
            None => words::amount(self.written, self.length),
        };
        TransferRow {
            id: self.download.id,
            name: self.download.name.clone().into(),
            percent,
            detail: detail.into(),
            controls: RowControls::Cancel,
        }
    }
}

fn pause_words(why: DownloadPause) -> &'static str {
    match why {
        DownloadPause::Waiting => words::WAITING,
        DownloadPause::Reconnecting => words::RECONNECTING,
    }
}

/// The downloads that can be cancelled, by id, and the stack that shows them.
#[derive(Default)]
pub(super) struct Active {
    by_id: BTreeMap<u64, Running>,
    /// Work with no row that signing out of its server still stops (a replay saved from its
    /// dialog).
    quiet: Vec<(ServerId, tokio::task::AbortHandle)>,
    /// Downloads up to this id were there when the stack was hidden.
    hidden_up_to: u64,
    stack: Option<Entity<TransferStack>>,
}

impl Active {
    pub(super) fn insert(&mut self, id: u64, running: Running) {
        self.by_id.insert(id, running);
    }

    pub(super) fn stop_on_sign_out(&mut self, server: ServerId, abort: tokio::task::AbortHandle) {
        self.quiet.retain(|(_, task)| !task.is_finished());
        self.quiet.push((server, abort));
    }

    fn ids(&self) -> Vec<u64> {
        self.by_id.keys().copied().collect()
    }

    /// The rows the stack shows now: none while it is hidden and nothing newer has come.
    pub(super) fn rows(&self) -> Vec<TransferRow> {
        let new = self
            .by_id
            .values()
            .any(|running| running.shows() && running.download.id > self.hidden_up_to);
        if !new {
            return Vec::new();
        }
        self.by_id
            .values()
            .filter(|running| running.shows())
            .map(Running::row)
            .collect()
    }

    /// As the save's task does when it puts the file in place.
    #[cfg(test)]
    pub(super) fn start_commit(&self, id: u64) {
        self.by_id[&id].gate.start_commit();
    }

    fn hide(&mut self) {
        if let Some(last) = self.by_id.keys().next_back() {
            self.hidden_up_to = *last;
        }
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
    mut options: files::SaveOptions,
) -> SaveOutcome
where
    F: FnOnce(Arc<dyn FileWriter>) -> Fut,
    Fut: Future<Output = Result<(), FileSaveError>>,
{
    let pending = match target {
        Target::Chosen(path) => files::PendingDownload::begin_at(path, options).await,
        Target::Downloads(dir) => {
            files::PendingDownload::begin_new(dir, name.to_owned(), options).await
        }
        Target::ToOpen(path) => {
            let folder = path.parent().map(PathBuf::from).unwrap_or_default();
            match tokio::task::spawn_blocking(move || files::create_private_dir(&folder)).await {
                Ok(Ok(())) => {}
                other => {
                    log::warn!("preparing where to open a file externally: {other:?}");
                    return SaveOutcome::NotSaved(WriteError::Other);
                }
            }
            options.require_mark = true;
            files::PendingDownload::begin_at(path, options).await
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
            match error {
                CoreError::Server {
                    retry_after_ms: Some(ms),
                    ..
                } if ms > LONGEST_WAIT_MS => SaveOutcome::AskedToWait,
                _ => SaveOutcome::DownloadFailed,
            }
        }
    }
}

enum Update {
    Progress {
        written: u64,
        length: Option<u64>,
        pause: Option<DownloadPause>,
    },
    Finished(SaveOutcome),
}

impl AppRoot {
    /// Asks where to save `download`, then saves it. Cancelling does nothing; a dialog that can't
    /// open says so, with "Save to Downloads".
    pub(super) fn download(&mut self, mut download: Download, cx: &mut Context<Self>) {
        download.server.get_or_insert_with(|| self.server_id(cx));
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
        mut download: Download,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        // "Save to Downloads" can be pressed after the session ended.
        if download.is_stale() {
            return;
        }
        let server = download
            .server
            .get_or_insert_with(|| self.server_id(cx))
            .clone();
        let Some(services) = self.services_of(&server, cx) else {
            return;
        };
        let (core, handle) = (services.core.clone(), services.exec.handle().clone());
        let data_dir = services.data_dir.clone();
        let file_id = download.file_id.clone();
        let fetch = move |writer| async move { core.file_to(file_id, writer).await };
        self.start_download(download, target, data_dir, handle, fetch, cx);
    }

    /// Runs `fetch` into `target` on `handle`, with a row in the stack while it does.
    pub(super) fn start_download<F, Fut>(
        &mut self,
        download: Download,
        target: Target,
        data_dir: PathBuf,
        handle: tokio::runtime::Handle,
        fetch: F,
        cx: &mut Context<Self>,
    ) where
        F: FnOnce(Arc<dyn FileWriter>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), FileSaveError>> + Send,
    {
        self.mark_clip_downloading(&download, true, cx);
        let (sender, receiver) = async_channel::unbounded::<Update>();
        let progress_sender = sender.clone();
        let gate_of_commit = Arc::<files::CommitGate>::default();
        let gate = std::sync::Mutex::new((ProgressGate::new(), false));
        let progress: files::SaveProgress = Arc::new(move |written, length, pause| {
            let mut gate = gate.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let (rate, paused) = &mut *gate;
            // A wait, and its end, are never held back.
            let changed = *paused != pause.is_some();
            *paused = pause.is_some();
            if rate.due(Instant::now()) || changed || pause.is_some() {
                let _ = progress_sender.try_send(Update::Progress {
                    written,
                    length,
                    pause,
                });
            }
        });
        let options = files::SaveOptions {
            progress: Some(progress),
            data_dir: Some(data_dir),
            gate: gate_of_commit.clone(),
            ..files::SaveOptions::default()
        };
        let name = download.name.clone();
        let task = handle.spawn(async move {
            let outcome = fetch_and_write(fetch, &name, target, options).await;
            let _ = sender.send(Update::Finished(outcome)).await;
        });
        let id = download.id;
        let mut running = Running::new(task.abort_handle(), download.clone());
        running.server = Some(
            download
                .server
                .clone()
                .unwrap_or_else(|| self.server_id(cx)),
        );
        running.gate = gate_of_commit;
        self.downloads.insert(id, running);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            this.update(cx, |root, cx| root.download_is_slow(id, cx))
                .ok();
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(update) = receiver.recv().await {
                match update {
                    Update::Progress {
                        written,
                        length,
                        pause,
                    } => {
                        this.update(cx, |root, cx| {
                            root.download_progress(id, written, length, pause, cx)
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

    /// Where a download has got to.
    pub(super) fn download_progress(
        &mut self,
        id: u64,
        written: u64,
        length: Option<u64>,
        pause: Option<DownloadPause>,
        cx: &mut Context<Self>,
    ) {
        let Some(running) = self.downloads.by_id.get_mut(&id) else {
            return;
        };
        running.written = written;
        running.length = length;
        running.pause = pause;
        self.show_downloads(cx);
    }

    /// A download has run long enough to be shown whatever its size.
    fn download_is_slow(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(running) = self.downloads.by_id.get_mut(&id) else {
            return;
        };
        running.slow = true;
        self.show_downloads(cx);
    }

    /// Puts the running downloads' rows above the toasts, and says what a screen reader should
    /// hear of them: that one started, and that one is waiting.
    pub(super) fn show_downloads(&mut self, cx: &mut Context<Self>) {
        let mut said = Vec::new();
        for running in self.downloads.by_id.values_mut() {
            if !running.shows() {
                continue;
            }
            let name = &running.download.name;
            if !running.said_started {
                running.said_started = true;
                said.push(words::started(name));
            }
            match running.pause {
                Some(why) if !running.said_waiting => {
                    running.said_waiting = true;
                    said.push(words::paused(name, pause_words(why)));
                }
                _ => {}
            }
        }
        if !said.is_empty() {
            let (text, window) = (said.join(". "), self.window);
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        semaphore_ui::kit::announce(text, Politeness::Polite, window, cx)
                    })
                    .ok();
            });
        }
        let downloads = self.downloads.rows();
        // Only a few rows are drawn: the clips that wait to be dealt with come first.
        let (stopped, sending): (Vec<_>, Vec<_>) = self
            .server_roots()
            .flat_map(|server| server.read(cx).clip_rows())
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .partition(|row| matches!(row.controls, RowControls::Stopped { .. }));
        let words = match (downloads.is_empty(), sending.is_empty(), stopped.is_empty()) {
            (_, true, true) => words::STACK_WORDS,
            (true, false, true) => words::UPLOAD_STACK_WORDS,
            (true, true, false) => words::STOPPED_STACK_WORDS,
            _ => words::TRANSFER_STACK_WORDS,
        };
        let rows: Vec<TransferRow> = stopped
            .into_iter()
            .chain(downloads)
            .chain(sending)
            .collect();
        let showing = !rows.is_empty();
        if !showing && self.downloads.stack.is_none() {
            return;
        }
        let stack = match &self.downloads.stack {
            Some(stack) => stack.clone(),
            None => {
                let (cancel, hide) = (cx.weak_entity(), cx.weak_entity());
                let act = cx.weak_entity();
                let stack = cx.new(|_| {
                    TransferStack::new(
                        words::STACK_WORDS,
                        move |id, _, cx| {
                            cancel
                                .update(cx, |root, cx| root.cancel_transfer(id, cx))
                                .ok();
                        },
                        move |_, cx| {
                            hide.update(cx, |root, cx| root.hide_downloads(cx)).ok();
                        },
                    )
                    .on_stopped(move |id, action, window, cx| {
                        act.update(cx, |root, cx| root.stopped_clip_row(id, action, window, cx))
                            .ok();
                    })
                });
                self.downloads.stack = Some(stack.clone());
                stack
            }
        };
        stack.update(cx, |stack, cx| {
            stack.set_words(words, cx);
            stack.set_rows(rows, cx);
        });
        self.toasts()
            .set_standing(showing.then(|| stack.into()), cx);
    }

    fn hide_downloads(&mut self, cx: &mut Context<Self>) {
        self.downloads.hide();
        for server in self.server_roots().cloned().collect::<Vec<_>>() {
            server.update(cx, |server, _| server.hide_clip_rows());
        }
        self.show_downloads(cx);
    }

    /// The server whose clip a row of the transfer stack is. A clip's number is never used
    /// twice in the app.
    fn clip_row_server(&self, row: u64, cx: &App) -> Option<Entity<ServerRoot>> {
        self.server_roots()
            .find(|server| server.read(cx).clip_rows().iter().any(|r| r.id == row))
            .cloned()
    }

    /// A stopped clip's button on its row of the transfer stack.
    pub(super) fn stopped_clip_row(
        &mut self,
        row: u64,
        action: RowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(server) = self.clip_row_server(row, cx) {
            let id = row & !super::replay::CLIP_ROW;
            server.update(cx, |server, cx| server.stopped_clip(id, action, window, cx));
        }
    }

    /// The rows the transfer stack has.
    #[cfg(test)]
    pub(super) fn transfer_rows(&self, cx: &App) -> usize {
        self.downloads
            .stack
            .as_ref()
            .map_or(0, |stack| stack.read(cx).rows().len())
    }

    /// Cancel on a row of the transfer stack: a clip's upload, or a download.
    pub(super) fn cancel_transfer(&mut self, id: u64, cx: &mut Context<Self>) {
        match id & super::replay::CLIP_ROW {
            0 => self.cancel_download(id, cx),
            _ => {
                if let Some(core) = self
                    .clip_row_server(id, cx)
                    .and_then(|server| server.read(cx).core())
                {
                    core.cancel_clip_upload(id & !super::replay::CLIP_ROW);
                }
            }
        }
    }

    /// The user pressed Cancel: stop the task and say nothing; dropping the writer removes the
    /// temporary file. Once the file is going into place it is too late, and it is saved.
    pub(super) fn cancel_download(&mut self, id: u64, cx: &mut Context<Self>) {
        let cancels = self
            .downloads
            .by_id
            .get(&id)
            .is_some_and(|running| running.gate.cancel());
        if !cancels {
            return;
        }
        if let Some(running) = self.downloads.by_id.remove(&id) {
            running.abort.abort();
            self.mark_clip_downloading(&running.download, false, cx);
            self.show_downloads(cx);
        }
    }

    /// Signing out stops every download still running; their temporary files go with the tasks.
    /// One whose file is already going into place finishes, and nothing opens or says it.
    /// `only`: with several servers, the one whose session ended; the others' go on.
    pub(super) fn cancel_downloads(
        &mut self,
        only: Option<&semaphore_core::servers::ServerId>,
        cx: &mut Context<Self>,
    ) {
        self.downloads.quiet.retain(|(server, abort)| {
            let stops = only.is_none_or(|only| only == server);
            if stops {
                abort.abort();
            }
            !stops
        });
        for id in self.downloads.ids() {
            if let Some(running) = self.downloads.by_id.get_mut(&id) {
                if only.is_some() && running.server.as_ref() != only {
                    continue;
                }
                running.signed_out = true;
            }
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
        let Some(running) = self.downloads.by_id.remove(&download.id) else {
            return;
        };
        self.show_downloads(cx);
        // The session asked is its own server's, whatever is on screen.
        let signed_out = running.signed_out
            || match &download.server {
                Some(server) => self.server_root_of(server, cx),
                None => Some(self.server_root.clone()),
            }
            .is_none_or(|server| {
                server.read(cx).core().is_some_and(|core| {
                    !matches!(
                        core.session(),
                        semaphore_core::model::SessionState::SignedIn { .. }
                    )
                })
            });
        if signed_out {
            self.mark_clip_downloading(download, false, cx);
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
            return;
        }
        let name = &download.name;
        if download.open {
            match outcome {
                SaveOutcome::Saved(path) => crate::open_path(&path, cx),
                other => {
                    log::warn!("opening file {} externally: {other:?}", download.file_id);
                    self.say_open_failed(name, cx);
                }
            }
            return;
        }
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
            SaveOutcome::AskedToWait => ToastRequest::new(words::asked_to_wait(name)).danger(),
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

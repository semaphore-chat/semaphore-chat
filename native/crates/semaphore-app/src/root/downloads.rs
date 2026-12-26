//! Saving a download: an attachment, a picture or a clip, through one path ([`AppRoot::save_bytes`]).
//!
//! The user picks where (`crate::ask_save_path`), the file is fetched and written off the UI thread
//! (`files::write_file`: a temp file beside the target, renamed into place, so a failure leaves no
//! half file and keeps any existing one), and a toast says how it went. A save dialog the user
//! cancels is silent. When the system can't open the dialog, the toast offers "Save to
//! Downloads", which never replaces a file (`files::write_new`).
//!
//! What a name is, and what the toasts say, are `files::safe_file_name` and
//! `semaphore_ui::downloads`. Logs carry file ids and error kinds, never names.

use super::AppRoot;
use crate::files::{self, WriteError};
use gpui_kit::*;
use semaphore_ui::downloads as words;
use semaphore_ui::kit::ToastRequest;
use std::path::PathBuf;
use std::rc::Weak;

/// A file to save: what the toast calls it, and where the server keeps it.
#[derive(Clone)]
pub(super) struct Download {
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
}

/// Fetches the bytes, then writes them where `target` says.
pub(super) async fn fetch_and_write(
    fetch: impl std::future::Future<Output = Result<Vec<u8>, String>>,
    name: &str,
    target: Target,
) -> SaveOutcome {
    let bytes = match fetch.await {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("downloading a file: {error}");
            return SaveOutcome::DownloadFailed;
        }
    };
    let written = match target {
        Target::Chosen(path) => files::write_file(path.clone(), bytes).await.map(|()| path),
        Target::Downloads(dir) => files::write_new(dir, name.to_owned(), bytes).await,
    };
    match written {
        Ok(path) => SaveOutcome::Saved(path),
        Err(reason) => SaveOutcome::NotSaved(reason),
    }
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

    /// The one save path: fetches the file off the UI thread, writes it to `target` and says how
    /// it went.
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
        cx.spawn(async move |this, cx| {
            let saved = handle
                .spawn(async move {
                    let fetch = async move {
                        core.file(file_id, false)
                            .await
                            .map_err(|error| error.to_string())
                    };
                    fetch_and_write(fetch, &name, target).await
                })
                .await;
            let outcome = saved.unwrap_or(SaveOutcome::NotSaved(WriteError::Other));
            this.update(cx, |root, cx| root.finish_download(&download, outcome, cx))
                .ok();
        })
        .detach();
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
        let request = match &download.toast_id {
            Some(id) => request.id(id.clone()),
            None => request,
        };
        self.toasts().show(request, cx);
    }
}

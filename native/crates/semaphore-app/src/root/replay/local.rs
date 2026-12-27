//! The capture dialog when the replay is recorded on this computer (`local_replays`): the buffer's
//! length and the trim's preview come from the recording's files, and the clip is made here.
//! "Download only" saves it as a download is saved; the library, a channel or a DM get it sent
//! ([`Core::run_clip_upload`]).
//!
//! The dialog's hold on the recording outlasts the share and goes with the dialog, which closes
//! with the call and with the session. A save or a send asked for finishes after the dialog
//! closes, and says how it went; a sign-out calls it off. A clip on its way with no dialog to show
//! it is a row of the transfer stack, with Cancel. One that stopped is said in a notice and stays
//! a row, whose buttons retry it, download it, save it to the library or discard it, until one of
//! those is done; it never holds up another capture.

use super::super::server_root::{ServerEvent, ServerRoot};
use super::{CaptureReplayDialog, screen_replay_note};
use crate::files::{self, WriteError};
use crate::local_replays::{
    ClipFailure, ClipFile, Files, Held, LocalReplays, Part, TrimSnapshot, Watch,
};
use crate::runtime::Exec;
use gpui_kit::*;
use semaphore_core::Core;
use semaphore_core::backend::{FileWriteError, FileWriter};
use semaphore_core::model::{
    CLIP_MAYBE_SAVED, CLIP_SAVING, CaptureRequest, ClipUpload, ClipUploadEnd, ClipUploadView,
    ErrorView, LOCAL_REPLAY_FAILED, LOCAL_REPLAY_LOW_DISK, LoadState, LocalReplayStatus,
    ReplaySessionView, ReplaySnapshot, ReplaySnapshotResult, ReplayState, ReplayTrim, VoiceRoom,
    VoiceStatus, clip_not_posted_line,
};
use semaphore_replay::ClipSound;
use semaphore_ui::downloads as words;
use semaphore_ui::kit::{RowAction, RowControls, ToastRequest, TransferRow};
use semaphore_ui::replay::{CLIP_UPLOADING, PREVIEW_ERROR};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::AsyncReadExt as _;

/// What a save that failed says.
const SAVE_FAILED: &str = "Failed to download replay clip";
/// What a clip that couldn't be made to send says.
const CLIP_FAILED: &str = "Failed to save the clip";
/// How much of the finished clip is copied at a time.
const PIECE: usize = 1 << 20;

pub(in crate::root) struct LocalCapture {
    pub(super) replays: Arc<LocalReplays>,
    watch: Watch,
    /// The call the dialog was opened in: leaving it closes the dialog.
    call: Option<String>,
    /// That call's voice channel; none for a DM call. A clip is saved as recorded there.
    channel: Option<String>,
    /// The snapshot the trim is set on.
    pub(super) trim: Option<TrimSnapshot>,
    /// The film strip being made of that snapshot; dropping it stops that.
    #[cfg(feature = "player")]
    pub(super) film: Option<super::film::Film>,
    sounds: sounds::Sounds,
    _updates: Task<()>,
}

impl LocalCapture {
    /// The files and the part of them a capture asks for, chosen now. `None`: a trim of a
    /// preview that is no longer held, or nothing recorded.
    fn choose(
        &self,
        exec: &Exec,
        (seconds, trim, snapshot_id): (u32, Option<ReplayTrim>, Option<String>),
    ) -> Option<(Taking, Part, ClipSound)> {
        // What goes in is settled now too: a save window may stay open for long.
        let sound = self.replays.clip_sound();
        let chosen = match trim {
            Some(trim) => self
                .trim
                .as_ref()
                .filter(|held| Some(&held.id) == snapshot_id.as_ref())
                .map(|held| {
                    let part = Part::Trim {
                        start_us: held.start_us,
                        start_ms: trim.start_ms,
                        end_ms: trim.end_ms,
                        length_seconds: held.seconds,
                    };
                    let files = held.files.clone();
                    (exec.handle().spawn_blocking(move || Some(files)), part)
                }),
            None => self.watch.source().map(|source| {
                let part = Part::Last { seconds };
                (exec.handle().spawn_blocking(move || source.files()), part)
            }),
        };
        chosen.map(|(taking, part)| (taking, part, sound))
    }
}

/// A clip this session is sending.
pub(super) struct Sending {
    pub(super) id: u64,
    /// The dialog that shows it, while it is the open one.
    dialog: WeakEntity<CaptureReplayDialog>,
    /// It stopped and that has been seen: said in a notice, or shown in its dialog.
    said: bool,
}

/// Marks a transfer row as a clip's: downloads count up from 1.
pub(in crate::root) const CLIP_ROW: u64 = 1 << 63;

/// Calls a clip being written off when the save that wanted it is gone.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn call_of(room: &Option<VoiceRoom>, status: VoiceStatus) -> Option<String> {
    matches!(status, VoiceStatus::Connected | VoiceStatus::Reconnecting)
        .then(|| room.as_ref().map(|room| room.id().to_owned()))
        .flatten()
}

/// What the save dialog is offered: the typed name, else the time.
fn file_name(typed: Option<String>, now_ms: u64) -> String {
    match typed {
        Some(name) => files::safe_file_name(&format!("{name}.mp4")),
        None => format!("replay-{now_ms}.mp4"),
    }
}

impl ServerRoot {
    pub(super) fn local_replays(&self) -> Option<Arc<LocalReplays>> {
        self.services.as_ref()?.local_replays.clone()
    }

    pub(super) fn local_capture(&self) -> Option<&LocalCapture> {
        self.replay.capture.as_ref()?.local.as_ref()
    }

    /// A capture dialog opening: hold the recording, and follow what it holds.
    pub(super) fn watch_local(
        &mut self,
        replays: Arc<LocalReplays>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> LocalCapture {
        let (watch, changed) = replays.watch();
        let updates = cx.spawn_in(window, async move |this, cx| {
            while changed.recv().await.is_ok() {
                let updated = this.update(cx, |root, cx| {
                    if let Some(core) = root.core() {
                        root.refresh_capture(&core, cx);
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        });
        let voice = self.core().map(|core| core.voice());
        let call = voice
            .as_ref()
            .and_then(|voice| call_of(&voice.room, voice.status));
        let channel = voice.and_then(|voice| match voice.room {
            Some(VoiceRoom::Channel { channel_id, .. }) => Some(channel_id),
            _ => None,
        });
        LocalCapture {
            replays,
            watch,
            call,
            channel,
            trim: None,
            #[cfg(feature = "player")]
            film: None,
            sounds: sounds::Sounds::new(window, cx),
            _updates: updates,
        }
    }

    /// The dialog's buffer, from the voice view and what is held of the recording.
    pub(super) fn refresh_local(&mut self, core: &Core, cx: &mut Context<Self>) {
        let voice = core.voice();
        let low_disk = matches!(
            core.local_replay(),
            Some(LocalReplayStatus::DiskFull { .. })
        );
        let Some(capture) = &mut self.replay.capture else {
            return;
        };
        let Some(local) = &mut capture.local else {
            return;
        };
        if local.call != call_of(&voice.room, voice.status) {
            // Out of that call: what the dialog held goes with it.
            self.replay.capture = None;
            cx.notify();
            self.sync_clip_uploads(cx);
            return;
        }
        let held = local.watch.held();
        let length = local.replays.minutes();
        let bits = local.replays.share_bits(voice.local.screen_video);
        let note = if low_disk {
            Some(LOCAL_REPLAY_LOW_DISK.to_owned())
        } else {
            screen_replay_note(&voice)
        };
        let share_over = voice.replay == ReplayState::Off;
        let takes = core.takes_clip_uploads();
        let limit = core.max_clip_bytes();
        capture.dialog.update(cx, |dialog, cx| {
            dialog.set_clip_server(takes, cx);
            dialog.set_local_length(length, bits, cx);
            dialog.set_local_limit(limit, cx);
            match held {
                // Named for the recording the dialog holds, whatever is shared now: its trim
                // stays.
                Some(Held {
                    recording,
                    seconds,
                    ended,
                }) => dialog.set_local_buffer(
                    format!("local-{recording}"),
                    seconds,
                    ended || share_over,
                    cx,
                ),
                None => {
                    let session = ReplaySessionView {
                        state: LoadState::Ready,
                        active: true,
                        ..ReplaySessionView::default()
                    };
                    dialog.set_state(voice.replay, session, cx)
                }
            }
            dialog.set_screen_replay_note(note, cx);
        });
    }

    /// The trim asked for a snapshot: a preview of what is held now.
    pub(super) fn local_snapshot(
        &mut self,
        dialog: &Entity<CaptureReplayDialog>,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(local), Some(exec)) = (
            self.local_capture(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let Some(source) = local.watch.source() else {
            dialog.update(cx, |dialog, cx| {
                dialog.set_snapshot(generation, Err(PREVIEW_ERROR.to_owned()), cx)
            });
            return;
        };
        let replays = local.replays.clone();
        let weak = dialog.downgrade();
        exec.run(
            window,
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    let files = source.files().ok_or(semaphore_replay::ClipError::NoVideo)?;
                    replays.prepare_preview(files)
                })
                .await
            },
            move |root, result, window, cx| {
                let Some(capture) = root
                    .replay
                    .capture
                    .as_mut()
                    .filter(|capture| capture.dialog.entity_id() == weak.entity_id())
                else {
                    return;
                };
                let result = match result {
                    Ok(Ok(trim)) => {
                        // On the recording's own clock: what two previews of it are lined up by.
                        let start_ms = i64::try_from(trim.start_us / 1_000).unwrap_or(i64::MAX);
                        let snapshot = ReplaySnapshot {
                            snapshot_id: trim.id.clone(),
                            duration_seconds: trim.seconds,
                            start_ms,
                        };
                        if let Some(local) = &mut capture.local {
                            local.trim = Some(trim);
                        }
                        Ok(ReplaySnapshotResult::Ready { snapshot })
                    }
                    Ok(Err(error)) => {
                        log::warn!("replay: making the preview: {error}");
                        Err(PREVIEW_ERROR.to_owned())
                    }
                    Err(_) => Err(PREVIEW_ERROR.to_owned()),
                };
                capture
                    .dialog
                    .update(cx, |dialog, cx| dialog.set_snapshot(generation, result, cx));
                #[cfg(feature = "player")]
                root.start_film(cx);
                root.look_at_sounds(window, cx);
            },
        );
    }

    /// "Download only": ask where, make the clip in the cache folder, and put it there.
    pub(super) fn save_local(
        &mut self,
        dialog: &Entity<CaptureReplayDialog>,
        (trim, snapshot_id): (Option<ReplayTrim>, Option<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(local), Some(exec)) = (
            self.local_capture(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        // The part and the files are chosen now: the save window may stay open for long.
        let seconds = dialog.read(cx).last_seconds(cx);
        let Some((taking, part, sound)) = local.choose(&exec, (seconds, trim, snapshot_id)) else {
            dialog.update(cx, |dialog, cx| {
                dialog.set_failed(Some(SAVE_FAILED.to_owned()), cx)
            });
            return;
        };
        let replays = local.replays.clone();
        let name = file_name(dialog.read(cx).typed_name(cx), self.clock.now_ms());
        let chosen = files::ask_save_path(&name, cx);
        let weak = dialog.downgrade();
        let session = Rc::downgrade(&self.replay.session);
        cx.spawn_in(window, async move |this, cx| {
            let path = match chosen.await {
                Ok(Some(path)) => path,
                // Cancelled: silent.
                Ok(None) => return,
                Err(error) => {
                    log::warn!("the save window: {error}");
                    this.update(cx, |root, cx| {
                        root.show_failure_toast(semaphore_ui::downloads::NO_DIALOG, cx)
                    })
                    .ok();
                    return;
                }
            };
            this.update_in(cx, |root, window, cx| {
                if session.upgrade().is_some() {
                    root.write_local(weak, (replays, taking, (part, sound)), path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn write_local(
        &mut self,
        dialog: WeakEntity<CaptureReplayDialog>,
        (replays, taking, asked): (Arc<LocalReplays>, Taking, (Part, ClipSound)),
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(exec) = self.services.as_ref().map(|services| services.exec.clone()) else {
            return;
        };
        dialog
            .update(cx, |dialog, cx| {
                dialog.set_failed(None, cx);
                dialog.set_busy(true, cx);
            })
            .ok();
        let options = files::SaveOptions {
            data_dir: self
                .services
                .as_ref()
                .map(|services| services.data_dir.clone()),
            ..files::SaveOptions::default()
        };
        let session = Rc::downgrade(&self.replay.session);
        let abort = exec.run_abortable(
            window,
            cx,
            async move { save_clip(replays, taking, asked, path, options).await },
            move |root, result, _, cx| {
                if session.upgrade().is_none() {
                    return;
                }
                match result {
                    Ok(()) => {
                        root.close_capture(&dialog, cx);
                        root.show_toast("Replay clip downloaded successfully!", cx);
                    }
                    Err(failure) => {
                        log::warn!("saving the replay: {failure:?}");
                        let line = match failure {
                            ClipFailure::LowDisk => LOCAL_REPLAY_LOW_DISK,
                            ClipFailure::Other(_) => SAVE_FAILED,
                        };
                        let open = root
                            .replay
                            .capture
                            .as_ref()
                            .is_some_and(|c| c.dialog.entity_id() == dialog.entity_id());
                        if !open {
                            root.show_failure_toast(line, cx);
                        }
                        dialog
                            .update(cx, |dialog, cx| {
                                dialog.set_busy(false, cx);
                                dialog.set_failed(Some(line.to_owned()), cx);
                            })
                            .ok();
                    }
                }
            },
        );
        cx.emit(ServerEvent::StopOnSignOut(abort));
    }

    /// "Capture" to the library, a channel or a DM: make the clip, then send it.
    pub(super) fn send_local(
        &mut self,
        dialog: &Entity<CaptureReplayDialog>,
        request: CaptureRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(local), Some(exec)) = (
            self.core(),
            self.local_capture(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let asked = (
            dialog.read(cx).last_seconds(cx),
            request.trim,
            request.snapshot_id,
        );
        let Some((taking, part, sound)) = local.choose(&exec, asked) else {
            dialog.update(cx, |dialog, cx| {
                dialog.set_failed(Some(CLIP_FAILED.to_owned()), cx)
            });
            return;
        };
        let replays = local.replays.clone();
        let title = request
            .name
            .clone()
            .unwrap_or_else(|| self.default_clip_name());
        dialog.update(cx, |dialog, cx| {
            dialog.set_sent_name(title.clone());
            dialog.set_failed(None, cx);
            dialog.set_busy(true, cx);
        });
        // Whom it goes as is settled now, whatever happens while it is written.
        let clip = ClipUpload {
            path: PathBuf::new(),
            size_bytes: 0,
            title,
            name: request.name,
            channel_id: local.channel.clone(),
            has_voices: false,
            destination: request.destination,
        };
        // A stopped clip the dialog still shows is left to its row.
        for sent in &mut self.replay.sending {
            if sent.dialog.entity_id() == dialog.entity_id() {
                sent.dialog = WeakEntity::new_invalid();
                sent.said = true;
            }
        }
        dialog.update(cx, |dialog, cx| dialog.set_upload(None, cx));
        let clips_session = core.clip_session();
        let session = Rc::downgrade(&self.replay.session);
        // Quitting asks first from here on.
        let preparing = crate::root::quit::preparing(cx);
        let weak = dialog.downgrade();
        let abort = exec.run_abortable(
            window,
            cx,
            async move {
                let written = make_clip(replays, taking, (part, sound)).await?;
                let size = tokio::fs::metadata(written.path())
                    .await
                    .map_err(|error| ClipFailure::Other(error.kind().to_string()))?
                    .len();
                Ok((written, size))
            },
            move |root, result: Result<(ClipFile, u64), ClipFailure>, window, cx| {
                let _preparing = preparing;
                if session.upgrade().is_none() {
                    return;
                }
                let added = result.map(|(written, size)| {
                    let clip = ClipUpload {
                        size_bytes: size,
                        has_voices: written.has_voices(),
                        path: written.hand_over(),
                        ..clip
                    };
                    core.add_clip_upload(clip, clips_session)
                        .map_err(|_| CLIP_FAILED.to_owned())
                });
                match added {
                    Ok(Ok(id)) => root.follow_clip(id, weak, window, cx),
                    Ok(Err(line)) => root.clip_not_sent(&weak, line, cx),
                    Err(failure) => {
                        log::warn!("making the clip: {failure:?}");
                        let line = match failure {
                            ClipFailure::LowDisk => LOCAL_REPLAY_LOW_DISK,
                            ClipFailure::Other(_) => CLIP_FAILED,
                        };
                        root.clip_not_sent(&weak, line.to_owned(), cx);
                    }
                }
            },
        );
        cx.emit(ServerEvent::StopOnSignOut(abort));
    }

    fn open_dialog(
        &self,
        dialog: &WeakEntity<CaptureReplayDialog>,
    ) -> Option<Entity<CaptureReplayDialog>> {
        self.replay
            .capture
            .as_ref()
            .filter(|capture| capture.dialog.entity_id() == dialog.entity_id())
            .map(|capture| capture.dialog.clone())
    }

    /// A clip that never got on its way.
    fn clip_not_sent(
        &mut self,
        dialog: &WeakEntity<CaptureReplayDialog>,
        line: String,
        cx: &mut Context<Self>,
    ) {
        match self.open_dialog(dialog) {
            Some(dialog) => dialog.update(cx, |dialog, cx| {
                dialog.set_busy(false, cx);
                dialog.set_failed(Some(line), cx);
            }),
            None => self.show_failure_toast(&line, cx),
        }
    }

    pub(in crate::root) fn follow_clip(
        &mut self,
        id: u64,
        dialog: WeakEntity<CaptureReplayDialog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        self.replay.sending.push(Sending {
            id,
            dialog,
            said: false,
        });
        self.sync_clip_uploads(cx);
        let session = Rc::downgrade(&self.replay.session);
        exec.run(
            window,
            cx,
            async move { core.run_clip_upload(id).await },
            move |root, end, _, cx| {
                if session.upgrade().is_some() {
                    root.clip_ended(id, end, cx);
                }
            },
        );
    }

    fn clip_ended(&mut self, id: u64, end: ClipUploadEnd, cx: &mut Context<Self>) {
        let Some(at) = self.replay.sending.iter().position(|sent| sent.id == id) else {
            return;
        };
        let sent = self.replay.sending.remove(at);
        self.toasts().dismiss(&notice_id(id), cx);
        let dialog = self.open_dialog(&sent.dialog);
        if let Some(dialog) = &dialog {
            dialog.update(cx, |dialog, cx| dialog.set_upload(None, cx));
        }
        match end {
            ClipUploadEnd::Saved {
                clip_id,
                not_posted,
                ..
            } => {
                let note = not_posted.as_deref().map(clip_not_posted_line);
                match dialog {
                    Some(dialog) => dialog.update(cx, |dialog, cx| {
                        dialog.set_saved(clip_id, cx);
                        dialog.set_saved_note(note, cx);
                    }),
                    None => match note {
                        Some(note) => self.show_failure_toast(&note, cx),
                        None => self.show_toast("Recording saved", cx),
                    },
                }
            }
            ClipUploadEnd::Cancelled => {}
        }
        self.sync_clip_uploads(cx);
    }

    /// The clips on their way changed, or the dialog did: each is shown in its dialog, or as a
    /// row of the transfer stack, or (stopped) said once with Retry.
    pub(super) fn sync_clip_uploads(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        let uploads = core.clip_uploads();
        let takes = core.takes_clip_uploads();
        if let Some(capture) = self.replay.capture.as_ref().filter(|c| c.local.is_some()) {
            capture
                .dialog
                .update(cx, |dialog, cx| dialog.set_clip_server(takes, cx));
        }
        let mut rows = Vec::new();
        let mut stopped = Vec::new();
        let mut gone = Vec::new();
        for index in 0..self.replay.sending.len() {
            let id = self.replay.sending[index].id;
            let dialog = self.open_dialog(&self.replay.sending[index].dialog);
            // Cancelled: its end is on the way.
            let view = uploads.iter().find(|upload| upload.id == id).cloned();
            let failed = view.as_ref().and_then(|view| view.failed.clone());
            // No longer stopped: retried, or over.
            if failed.is_none() && std::mem::take(&mut self.replay.sending[index].said) {
                gone.push(id);
            }
            let shown = dialog.is_some();
            if let Some(dialog) = dialog {
                dialog.update(cx, |dialog, cx| dialog.set_upload(view.clone(), cx));
            }
            let Some(view) = view else {
                continue;
            };
            match failed {
                None => {
                    if !shown && id > self.replay.rows_hidden_up_to {
                        rows.push(clip_row(&view));
                    }
                }
                // Hide doesn't put a stopped clip away: the row is the way back to it.
                Some(error) => {
                    rows.push(clip_row(&view));
                    let said = &mut self.replay.sending[index].said;
                    if shown {
                        // Its dialog says it: a notice already up is left.
                        *said = true;
                    } else if !std::mem::replace(said, true) {
                        stopped.push((id, error, view));
                    }
                }
            }
        }
        for id in gone {
            self.toasts().dismiss(&notice_id(id), cx);
        }
        for (id, error, view) in stopped {
            self.say_stopped(id, &error, &view, cx);
        }
        if self.replay.rows != rows {
            self.replay.rows = rows;
            cx.emit(ServerEvent::ClipRows);
        }
    }

    /// The notice of a clip that stopped with no dialog to show it.
    fn say_stopped(
        &mut self,
        id: u64,
        error: &ErrorView,
        view: &ClipUploadView,
        cx: &mut Context<Self>,
    ) {
        let mut line = format!("Couldn't upload your clip: {}", error.line());
        if view.maybe_saved {
            line = format!("{line} {CLIP_MAYBE_SAVED}");
        }
        let root = cx.weak_entity();
        let act = move |action: RowAction| {
            let root = root.clone();
            move |window: &mut Window, cx: &mut App| {
                root.update(cx, |root, cx| root.stopped_clip(id, action, window, cx))
                    .ok();
            }
        };
        let mut request = ToastRequest::new(line).id(notice_id(id)).danger();
        if error.retryable {
            request = request
                .action(words::RETRY, act(RowAction::Retry))
                .also(words::DOWNLOAD_INSTEAD, act(RowAction::Download));
        } else {
            request = request.action(words::DOWNLOAD_INSTEAD, act(RowAction::Download));
        }
        if view.destination_refused {
            request = request.also(words::SAVE_TO_LIBRARY, act(RowAction::Library));
        }
        self.toasts().show(request, cx);
    }

    /// A stopped clip's button, in its row, its notice or its dialog.
    pub(in crate::root) fn stopped_clip(
        &mut self,
        id: u64,
        action: RowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match action {
            RowAction::Retry => core.retry_clip_upload(id),
            RowAction::Library => core.save_clip_to_library(id),
            RowAction::Discard => {
                core.cancel_clip_upload(id);
            }
            RowAction::Download => self.download_stopped_clip(id, window, cx),
        }
    }

    /// Ask where, copy the finished file there, and then the clip is dealt with.
    fn download_stopped_clip(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(services)) = (self.core(), self.services.as_ref()) else {
            return;
        };
        let Some((file, held)) = core.stopped_clip_file(id) else {
            return;
        };
        let Some(title) = core
            .clip_uploads()
            .into_iter()
            .find(|upload| upload.id == id)
            .map(|upload| upload.title)
        else {
            return;
        };
        let exec = services.exec.clone();
        let options = files::SaveOptions {
            data_dir: Some(services.data_dir.clone()),
            ..files::SaveOptions::default()
        };
        let name = file_name(Some(title), self.clock.now_ms());
        let chosen = files::ask_save_path(&name, cx);
        let session = Rc::downgrade(&self.replay.session);
        cx.spawn_in(window, async move |this, cx| {
            let path = match chosen.await {
                Ok(Some(path)) => path,
                // Cancelled: silent, and the clip stays.
                Ok(None) => return,
                Err(error) => {
                    log::warn!("the save window: {error}");
                    this.update(cx, |root, cx| {
                        root.show_failure_toast(semaphore_ui::downloads::NO_DIALOG, cx)
                    })
                    .ok();
                    return;
                }
            };
            this.update_in(cx, |_, window, cx| {
                if session.upgrade().is_none() {
                    return;
                }
                let abort = exec.run_abortable(
                    window,
                    cx,
                    async move {
                        // The file stays while this is held.
                        let _held = held;
                        let pending = files::PendingDownload::begin_at(path, options)
                            .await
                            .map_err(write_failure)?;
                        copy(&file, &pending).await?;
                        pending.commit().await.map_err(write_failure)?;
                        Ok::<(), ClipFailure>(())
                    },
                    move |root, result, _, cx| {
                        if session.upgrade().is_none() {
                            return;
                        }
                        match result {
                            Ok(()) => {
                                core.cancel_clip_upload(id);
                                root.show_toast("Replay clip downloaded successfully!", cx);
                            }
                            Err(failure) => {
                                log::warn!("saving the clip: {failure:?}");
                                root.show_failure_toast(
                                    match failure {
                                        ClipFailure::LowDisk => LOCAL_REPLAY_LOW_DISK,
                                        ClipFailure::Other(_) => SAVE_FAILED,
                                    },
                                    cx,
                                );
                            }
                        }
                    },
                );
                cx.emit(ServerEvent::StopOnSignOut(abort));
            })
            .ok();
        })
        .detach();
    }

    /// The dialog was closed by the user: say that its clip goes on.
    pub(super) fn note_closed_on_clip(
        &mut self,
        dialog: &Entity<CaptureReplayDialog>,
        cx: &mut Context<Self>,
    ) {
        let going = dialog
            .read(cx)
            .upload()
            .is_some_and(|upload| upload.failed.is_none());
        if going {
            self.show_toast(CLIP_UPLOADING, cx);
        }
    }

    /// The voice view changed: the recording's task looks again, and a recording that couldn't
    /// be made, or has no room to go on, is said once.
    pub(super) fn note_local_failure(&mut self, core: &Core, cx: &mut Context<Self>) {
        let Some(replays) = self.local_replays() else {
            return;
        };
        replays.wake();
        let failed = match core.local_replay() {
            Some(LocalReplayStatus::DiskFull { recording, .. }) => {
                Some((recording, LOCAL_REPLAY_LOW_DISK))
            }
            Some(LocalReplayStatus::Failed { recording }) => Some((recording, LOCAL_REPLAY_FAILED)),
            _ => None,
        };
        if let Some((recording, line)) = failed
            && core.voice().room.is_some()
            && self.replay.said_local_failure != Some(recording)
        {
            self.show_failure_toast(line, cx);
            self.replay.said_local_failure = Some(recording);
        }
    }
}

/// The files a save asked for, on their way.
type Taking = tokio::task::JoinHandle<Option<Arc<Files>>>;

/// The clip, made in the cache folder and put at `path` the way a download is written: moved
/// there on the same disk, else copied. The reason it failed names no path.
pub(crate) async fn save_clip(
    replays: Arc<LocalReplays>,
    taking: Taking,
    asked: (Part, ClipSound),
    path: PathBuf,
    options: files::SaveOptions,
) -> Result<(), ClipFailure> {
    let destination = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."))
        .to_owned();
    let clip = make_clip_at(replays, taking, asked, Some(destination)).await?;
    let pending = files::PendingDownload::begin_at(path, options)
        .await
        .map_err(write_failure)?;
    if !pending
        .take_over(clip.path())
        .await
        .map_err(write_failure)?
    {
        copy(clip.path(), &pending).await?;
    }
    pending.commit().await.map_err(write_failure)?;
    Ok(())
}

/// The clip in the cache folder, deleted when dropped.
async fn make_clip(
    replays: Arc<LocalReplays>,
    taking: Taking,
    asked: (Part, ClipSound),
) -> Result<ClipFile, ClipFailure> {
    make_clip_at(replays, taking, asked, None).await
}

/// As [`make_clip`], checking there is room for it at `destination` too.
async fn make_clip_at(
    replays: Arc<LocalReplays>,
    taking: Taking,
    (part, sound): (Part, ClipSound),
    destination: Option<PathBuf>,
) -> Result<ClipFile, ClipFailure> {
    let cancel = Arc::new(AtomicBool::new(false));
    let _off = CancelOnDrop(cancel.clone());
    let taken = taking
        .await
        .ok()
        .flatten()
        .ok_or_else(|| ClipFailure::Other("nothing is recorded any more".to_owned()))?;
    tokio::task::spawn_blocking(move || {
        replays.check_room(&taken, part, destination.as_deref())?;
        replays.write_clip(&taken, part, sound, &cancel)
    })
    .await
    .map_err(|_| ClipFailure::Other("the writer stopped".to_owned()))?
}

fn clip_row(upload: &ClipUploadView) -> TransferRow {
    let total = upload.size_bytes.max(1);
    let (controls, detail) = match &upload.failed {
        Some(error) => {
            let mut line = error.line().to_owned();
            if upload.maybe_saved {
                line = format!("{line} {CLIP_MAYBE_SAVED}");
            }
            let stopped = RowControls::Stopped {
                retry: error.retryable,
                library: upload.destination_refused,
            };
            (stopped, line)
        }
        None if upload.saving => (RowControls::None, CLIP_SAVING.to_owned()),
        None => (
            RowControls::Cancel,
            semaphore_ui::downloads::amount(upload.sent_bytes, Some(upload.size_bytes)),
        ),
    };
    TransferRow {
        id: CLIP_ROW | upload.id,
        name: upload.title.clone().into(),
        percent: Some((upload.sent_bytes as f32 / total as f32 * 100.).clamp(0., 100.)),
        detail: detail.into(),
        controls,
    }
}

/// A clip's notice, by its number: numbers are never used twice.
pub(super) fn notice_id(id: u64) -> String {
    format!("clip-upload-{id}")
}

fn write_failure(error: WriteError) -> ClipFailure {
    match error {
        WriteError::Full => ClipFailure::LowDisk,
        error => ClipFailure::Other(format!("{error:?}")),
    }
}

async fn copy(from: &std::path::Path, to: &files::PendingDownload) -> Result<(), ClipFailure> {
    let kind = |error: std::io::Error| ClipFailure::Other(error.kind().to_string());
    let written = |error: FileWriteError| match error {
        FileWriteError::Full => ClipFailure::LowDisk,
        error => ClipFailure::Other(format!("{error:?}")),
    };
    let mut file = tokio::fs::File::open(from).await.map_err(kind)?;
    let length = file.metadata().await.map_err(kind)?.len();
    to.set_length(Some(length)).await.map_err(written)?;
    let mut piece = vec![0; PIECE];
    loop {
        let read = file.read(&mut piece).await.map_err(kind)?;
        if read == 0 {
            return Ok(());
        }
        to.write(&piece[..read]).await.map_err(written)?;
    }
}

mod sounds;
pub(super) use sounds::choices as sound_choices;

#[cfg(test)]
mod tests {
    use super::{VoiceRoom, VoiceStatus, call_of, file_name};

    #[test]
    fn the_typed_name_is_made_safe_for_a_file() {
        assert_eq!(file_name(None, 5), "replay-5.mp4");
        assert_eq!(file_name(Some("ace round".into()), 5), "ace round.mp4");
        let odd = file_name(Some("../../a:b".into()), 5);
        assert!(!odd.contains('/') && !odd.contains(':'), "{odd}");
        assert!(odd.ends_with(".mp4"), "{odd}");
    }

    #[test]
    fn a_call_is_one_only_while_connected() {
        let room = Some(VoiceRoom::Dm {
            dm_group_id: "d".into(),
        });
        assert_eq!(call_of(&room, VoiceStatus::Reconnecting), Some("d".into()));
        assert_eq!(call_of(&room, VoiceStatus::Disconnected), None);
        assert_eq!(call_of(&None, VoiceStatus::Connected), None);
    }
}

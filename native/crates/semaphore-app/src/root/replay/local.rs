//! The capture dialog when the replay is recorded on this computer (`local_replays`): the buffer's
//! length and the trim's preview come from the recording's files, and "Download only" makes the
//! clip here and saves it as a download is saved. The server is asked for nothing.
//!
//! The dialog's hold on the recording outlasts the share and goes with the dialog, which closes
//! with the call and with the session. A save the user has chosen a place for finishes after the
//! dialog closes, and says how it went; a sign-out calls it off.

use super::super::server_root::{ServerEvent, ServerRoot};
use super::{CaptureReplayDialog, screen_replay_note};
use crate::files::{self, WriteError};
use crate::local_replays::{ClipFailure, Files, Held, LocalReplays, Part, TrimSnapshot, Watch};
use gpui_kit::*;
use semaphore_core::Core;
use semaphore_core::backend::{FileWriteError, FileWriter};
use semaphore_core::model::{
    LOCAL_REPLAY_FAILED, LOCAL_REPLAY_LOW_DISK, LoadState, LocalReplayStatus, ReplayMinutes,
    ReplaySessionView, ReplaySnapshot, ReplaySnapshotResult, ReplayState, ReplayTrim, VoiceRoom,
    VoiceStatus,
};
use semaphore_ui::replay::PREVIEW_ERROR;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::AsyncReadExt as _;

/// What a save that failed says.
const SAVE_FAILED: &str = "Failed to download replay clip";
/// How much of the finished clip is copied at a time.
const PIECE: usize = 1 << 20;

pub(in crate::root) struct LocalCapture {
    replays: Arc<LocalReplays>,
    watch: Watch,
    /// The call the dialog was opened in: leaving it closes the dialog.
    call: Option<String>,
    /// The snapshot the trim is set on.
    trim: Option<TrimSnapshot>,
    _updates: Task<()>,
}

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
        let call = self.core().and_then(|core| {
            let voice = core.voice();
            call_of(&voice.room, voice.status)
        });
        LocalCapture {
            replays,
            watch,
            call,
            trim: None,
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
            return;
        }
        let held = local.watch.held();
        let note = if low_disk {
            Some(LOCAL_REPLAY_LOW_DISK.to_owned())
        } else {
            screen_replay_note(&voice)
        };
        let share_over = voice.replay == ReplayState::Off;
        capture.dialog.update(cx, |dialog, cx| {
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
        let start_ms = i64::try_from(self.clock.now_ms()).unwrap_or(i64::MAX);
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
            move |root, result, _, cx| {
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
            },
        );
    }

    /// "Download only": ask where, make the clip in the cache folder, and put it there.
    pub(super) fn save_local(
        &mut self,
        dialog: &Entity<CaptureReplayDialog>,
        (minutes, trim, snapshot_id): (ReplayMinutes, Option<ReplayTrim>, Option<String>),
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
        let chosen = match trim {
            Some(trim) => local
                .trim
                .as_ref()
                .filter(|held| Some(&held.id) == snapshot_id.as_ref())
                .map(|held| {
                    let part = Part::Trim {
                        start_us: held.start_us,
                        start_seconds: trim.start_seconds,
                        end_seconds: trim.end_seconds,
                        length_seconds: held.seconds,
                    };
                    let files = held.files.clone();
                    (exec.handle().spawn_blocking(move || Some(files)), part)
                }),
            None => local.watch.source().map(|source| {
                let part = Part::Last {
                    minutes: minutes.minutes(),
                };
                (exec.handle().spawn_blocking(move || source.files()), part)
            }),
        };
        let Some((taking, part)) = chosen else {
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
                    root.write_local(weak, (replays, taking, part), path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn write_local(
        &mut self,
        dialog: WeakEntity<CaptureReplayDialog>,
        (replays, taking, part): (Arc<LocalReplays>, Taking, Part),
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
            async move { save_clip(replays, taking, part, path, options).await },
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
    part: Part,
    path: PathBuf,
    options: files::SaveOptions,
) -> Result<(), ClipFailure> {
    let cancel = Arc::new(AtomicBool::new(false));
    let _off = CancelOnDrop(cancel.clone());
    let taken = taking
        .await
        .ok()
        .flatten()
        .ok_or_else(|| ClipFailure::Other("nothing is recorded any more".to_owned()))?;
    let destination = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."))
        .to_owned();
    let clip = tokio::task::spawn_blocking(move || {
        replays.check_room(&taken, part, &destination)?;
        replays.write_clip(&taken, part, &cancel)
    })
    .await
    .map_err(|_| ClipFailure::Other("the writer stopped".to_owned()))??;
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

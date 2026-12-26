//! The capture dialog when the replay is recorded on this computer (`local_replays`): the buffer's
//! length and the trim's preview come from the recording's files, and "Download only" makes the
//! clip here and saves it as a download is saved. The server is asked for nothing.
//!
//! The dialog's hold on the recording outlasts the share and goes with the dialog, which closes
//! with the call and with the session. A save the user has chosen a place for finishes after the
//! dialog closes, and says how it went; a sign-out calls it off.

use super::super::server_root::{ServerEvent, ServerRoot};
use super::{CaptureReplayDialog, screen_replay_note};
use crate::files;
use crate::local_replays::{Held, LocalReplays, Part, TrimSnapshot, Watch};
use gpui_kit::*;
use semaphore_core::Core;
use semaphore_core::backend::FileWriter;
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
    /// The share the buffer is of, as the voice view last named it.
    recording: String,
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
            recording: String::new(),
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
        if let ReplayState::Recording { session_id } = &voice.replay {
            local.recording = session_id.clone();
        }
        let (held, recording) = (local.watch.held(), local.recording.clone());
        let note = if low_disk {
            Some(LOCAL_REPLAY_LOW_DISK.to_owned())
        } else {
            screen_replay_note(&voice)
        };
        let share_over = voice.replay == ReplayState::Off;
        capture.dialog.update(cx, |dialog, cx| {
            match held {
                Some(Held { seconds, ended, .. }) => {
                    dialog.set_local_buffer(recording, seconds, ended || share_over, cx)
                }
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
        let Some(held) = local.watch.held() else {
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
            async move { tokio::task::spawn_blocking(move || replays.prepare_preview(&held)).await },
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
                capture.dialog.update(cx, |dialog, cx| {
                    dialog.set_snapshot(generation, result, cx)
                });
            },
        );
    }

    /// "Download only": ask where, make the clip in the data folder, and copy it there.
    pub(super) fn save_local(
        &mut self,
        dialog: &Entity<CaptureReplayDialog>,
        (minutes, trim, snapshot_id): (ReplayMinutes, Option<ReplayTrim>, Option<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(local) = self.local_capture() else {
            return;
        };
        // The part is chosen now: the save window may stay open for long.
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
                    (held.snapshot.clone(), part)
                }),
            None => local.watch.held().map(|held| {
                let part = Part::Last {
                    minutes: minutes.minutes(),
                };
                (held.snapshot, part)
            }),
        };
        let Some((snapshot, part)) = chosen else {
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
                    root.write_local(weak, (replays, snapshot, part), path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn write_local(
        &mut self,
        dialog: WeakEntity<CaptureReplayDialog>,
        (replays, snapshot, part): (Arc<LocalReplays>, Arc<semaphore_replay::Snapshot>, Part),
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
            async move { save_clip(replays, snapshot, part, path, options).await },
            move |root, result, _, cx| {
                if session.upgrade().is_none() {
                    return;
                }
                match result {
                    Ok(()) => {
                        root.close_capture(&dialog, cx);
                        root.show_toast("Replay clip downloaded successfully!", cx);
                    }
                    Err(reason) => {
                        log::warn!("saving the replay: {reason}");
                        let open = root
                            .replay
                            .capture
                            .as_ref()
                            .is_some_and(|c| c.dialog.entity_id() == dialog.entity_id());
                        if !open {
                            root.show_failure_toast(SAVE_FAILED, cx);
                        }
                        dialog
                            .update(cx, |dialog, cx| {
                                dialog.set_busy(false, cx);
                                dialog.set_failed(Some(SAVE_FAILED.to_owned()), cx);
                            })
                            .ok();
                    }
                }
            },
        );
        cx.emit(ServerEvent::StopOnSignOut(abort));
    }

    /// A recording that couldn't be made, or has no room to go on: said once.
    pub(super) fn note_local_failure(&mut self, core: &Core, cx: &mut Context<Self>) {
        let line = match core.local_replay() {
            Some(LocalReplayStatus::DiskFull { .. }) => Some(LOCAL_REPLAY_LOW_DISK),
            Some(LocalReplayStatus::Failed) => Some(LOCAL_REPLAY_FAILED),
            _ => None,
        };
        match line {
            Some(line) if !self.replay.said_local_failure => {
                self.show_failure_toast(line, cx);
                self.replay.said_local_failure = true;
            }
            Some(_) => {}
            None => self.replay.said_local_failure = false,
        }
    }
}

/// The clip, made in the data folder and copied to `path` the way a download is written. The
/// reason it failed names no path.
async fn save_clip(
    replays: Arc<LocalReplays>,
    snapshot: Arc<semaphore_replay::Snapshot>,
    part: Part,
    path: PathBuf,
    options: files::SaveOptions,
) -> Result<(), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let _off = CancelOnDrop(cancel.clone());
    let clip = tokio::task::spawn_blocking(move || replays.write_clip(&snapshot, part, &cancel))
        .await
        .map_err(|_| "the writer stopped".to_owned())?
        .map_err(|error| error.to_string())?;
    let kind = |error: std::io::Error| error.kind().to_string();
    let mut file = tokio::fs::File::open(clip.path()).await.map_err(kind)?;
    let length = file.metadata().await.map_err(kind)?.len();
    let pending = files::PendingDownload::begin_at(path, options)
        .await
        .map_err(|reason| format!("{reason:?}"))?;
    pending
        .set_length(Some(length))
        .await
        .map_err(|reason| format!("{reason:?}"))?;
    let mut piece = vec![0; PIECE];
    loop {
        let read = file.read(&mut piece).await.map_err(kind)?;
        if read == 0 {
            break;
        }
        pending
            .write(&piece[..read])
            .await
            .map_err(|reason| format!("{reason:?}"))?;
    }
    pending
        .commit()
        .await
        .map_err(|reason| format!("{reason:?}"))?;
    Ok(())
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

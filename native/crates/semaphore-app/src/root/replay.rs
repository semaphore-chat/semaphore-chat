//! W4: the replay buffer in the app: the capture dialog (from the voice bar's Capture button), the
//! replay audio-wait timer, the clip library on profile pages and the share dialog.
//!
//! - **Capture** (`CaptureReplayDialog`): the buffer's state from `VoiceView::replay` and
//!   `Core::replay_session`; the window's `Players` for the trim's preview (none without the
//!   player feature); the destinations from the call's community's text channels or my DMs;
//!   `Core::capture_replay`, or `Core::download_replay` saved where the user chooses
//!   (`files::ask_save_path`: the config's save dialog, the system's or the rig's queue).
//! - **The trim's snapshot**: from `Core::replay_snapshot`, and the clip it trims queued
//!   (`Core::queue_replay_capture`). The dialog says it's being made until
//!   `CoreEvent::ReplayClipFinished`: "Recording saved" and closed, or the failure in it. Closed
//!   before then, the end comes as a toast, as the web's snackbar does.
//! - **Clip libraries** (`ClipLibrary`) on profile pages: mine (`Core::clips`) on my page, the
//!   user's public ones (`Core::user_clips`) on theirs, played by the window's `Players`.
//! - **Sharing** a clip (`ShareClipDialog`) to a channel of one of my communities or a DM.
//! - **Toasts** for what the web says with a snackbar ("Recording saved", "Clip shared
//!   successfully"): through the window's toast queue (`kit::Toasts`), under one id,
//!   [`REPLAY_TOAST`], so a newer one replaces the last.
//! - **The audio wait**: while `VoiceView::replay_audio_wait_until_ms` is set, a timer calls
//!   `Core::expire_replay_audio_wait` at it.
//! - **Sessions**: everything here is the session's. Results that land after a sign-out find their
//!   session's token gone ([`Replay::session`]) and are dropped.

#[cfg(feature = "player")]
mod film;
mod jobs;
mod local;
pub(super) use local::CLIP_ROW;
#[cfg(test)]
mod local_tests;

#[cfg(test)]
pub(crate) use local::save_clip;

use super::AppRoot;
use super::calls::call_community;
use super::downloads::Download;
use super::server_root::{ServerEvent, ServerRoot};
use crate::files;
use gpui_kit::prelude::*;
use gpui_kit::*;
use jobs::{ClipEnd, ClipJobs};
use semaphore_core::backend::{FileWriteError, FileWriter};
use semaphore_core::model::{
    ChannelKind, ClipDestination, LoadState, QueuedCapture, ReplayClipResult, ReplayMinutes,
    ReplayState, ReplayTrim, ReplayWait, ShareVp8Reason, ViewKey, replay_unsupported_line,
};
use semaphore_core::platform::CoreError;
use semaphore_core::uploads::FileSaveError;
use semaphore_core::{Core, CoreEvent};
use semaphore_ui::kit::RowAction;
use semaphore_ui::kit::ToastRequest;
use semaphore_ui::player::Players;
use semaphore_ui::profile::ProfilePage;
use semaphore_ui::replay::model::BufferStatus;
use semaphore_ui::replay::{
    CaptureEvent, CaptureReplayDialog, Choices, ClipEvent, ClipLibrary, DestinationKind,
    PickOption, ShareClipDialog, ShareEvent,
};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// The replay toasts' subject: one at a time, a newer one replaces the last.
pub const REPLAY_TOAST: &str = "replay-toast";

/// What the open capture dialog shows, for rigs.
pub struct CaptureSeen {
    pub status: BufferStatus,
    /// The trim's `(start, end, length)`, in seconds.
    pub trim: Option<(u32, u32, u32)>,
}

/// This session's replay UI for one server. Rebuilt empty on sign-out (`drop_replay`).
#[derive(Default)]
pub(super) struct Replay {
    /// This session, for results on their way: they hold a `Weak` of it and are dropped once it's
    /// gone (`drop_replay` makes a new one).
    session: Rc<()>,
    capture: Option<Capture>,
    share: Option<Share>,
    library: Option<Library>,
    /// Clips whose download is on its way.
    downloading: Vec<String>,
    /// The audio wait the timer is for, and the timer.
    audio_wait: Option<(u64, Task<()>)>,
    /// Queued clips (`Core::queue_replay_capture`) and ends that beat their 202 here.
    jobs: ClipJobs,
    /// Whether the last voice view had a share replay can't record: the failure toast shows once
    /// per share, not on every voice change.
    unsupported: bool,
    /// Local replays: the recording whose failure has been said.
    said_local_failure: Option<u64>,
    /// One film strip is made at a time: a new worker waits here for the last to end.
    #[cfg(feature = "player")]
    film_lane: crate::replay_overview::Lane,
    /// Local replays: the clips on their way.
    sending: Vec<local::Sending>,
    /// Their rows in the transfer stack, and the last one there when it was hidden.
    rows: Vec<semaphore_ui::kit::TransferRow>,
    rows_hidden_up_to: u64,
}

struct Capture {
    dialog: Entity<CaptureReplayDialog>,
    /// Asked for the call's channels or my DMs: kept fresh as they load.
    wants_channels: bool,
    wants_dms: bool,
    /// The queued clip this dialog waits for.
    job: Option<String>,
    /// The busy waits of the requests asked for here, one per request (a snapshot, a capture, a
    /// download), so a newer request doesn't forget an older one still waiting.
    waits: Waits,
    /// Recording on this computer: the dialog's hold on it.
    local: Option<local::LocalCapture>,
    _subscription: Subscription,
}

/// A capture dialog's busy waits, called off when the dialog closes: a retry not yet sent is
/// dropped, while a request already on the wire (or a download being written) finishes and says
/// how it went.
#[derive(Default)]
struct Waits(Vec<ReplayWait>);

impl Waits {
    fn register(&mut self, wait: ReplayWait) {
        self.0.push(wait);
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        for wait in &self.0 {
            wait.cancel();
        }
    }
}

struct Share {
    dialog: Entity<ShareClipDialog>,
    /// The community whose channels are asked for.
    community_id: Option<String>,
    wants_dms: bool,
    _subscription: Subscription,
}

struct Library {
    user_id: String,
    own: bool,
    entity: Entity<ClipLibrary>,
    _subscription: Subscription,
}

/// The toast for a capture that failed, when its dialog is no longer there to show it. A call
/// that was called off says nothing.
fn closed_dialog_failure<'a>(
    error: &CoreError,
    dialog_open: bool,
    message: &'a str,
) -> Option<&'a str> {
    (!dialog_open && !matches!(error, CoreError::Cancelled { .. })).then_some(message)
}

/// What a dialog says when the server refused: its words, else what failed.
fn refusal(what: &str, error: &CoreError) -> String {
    match error {
        CoreError::Failed { message }
        | CoreError::Refused { message, .. }
        | CoreError::RoleChanged { message, .. }
            if !message.trim().is_empty() =>
        {
            message.clone()
        }
        CoreError::Failed { .. }
        | CoreError::Refused { .. }
        | CoreError::RoleChanged { .. }
        | CoreError::Cancelled { .. } => what.to_owned(),
        CoreError::Unavailable { what: why } => format!("{what}: {why}"),
        server @ CoreError::Server { .. } => server.shown().unwrap_or(what).to_owned(),
    }
}

/// A community's text channels as `#name`; `None` while they load.
fn channel_choices(core: &Core, community_id: &str) -> Choices {
    let channels = core.channels(community_id.to_owned());
    let state = core.load_state(ViewKey::Channels {
        community_id: community_id.to_owned(),
    });
    if channels.is_empty() && state == LoadState::Loading {
        return None;
    }
    Some(
        channels
            .into_iter()
            .filter(|channel| channel.kind == ChannelKind::Text)
            .map(|channel| PickOption::new(channel.id, format!("#{}", channel.name)))
            .collect(),
    )
}

/// My DMs and groups, named as the DM list names them; `None` while they load.
fn dm_choices(core: &Core) -> Choices {
    let list = core.dm_list();
    if list.rows.is_empty() && list.state == LoadState::Loading {
        return None;
    }
    Some(
        list.rows
            .iter()
            .map(|row| PickOption::new(row.id.clone(), semaphore_ui::dms::names::dm_title(row)))
            .collect(),
    )
}

/// The capture dialog's info note for a share the server can't replay: why it wasn't H.264. An
/// encoder failure isn't a note: the dialog's failed status line says that, with the size to
/// lower.
fn screen_replay_note(voice: &semaphore_core::model::VoiceView) -> Option<String> {
    voice
        .local
        .screen_vp8_reason
        .filter(|reason| *reason != ShareVp8Reason::EncoderFailed)
        .map(|reason| reason.replay_note().to_owned())
}

/// My communities; `None` while they load.
fn community_choices(core: &Core) -> Choices {
    let communities = core.communities();
    if communities.is_empty() && core.load_state(ViewKey::Communities) == LoadState::Loading {
        return None;
    }
    Some(
        communities
            .into_iter()
            .map(|community| PickOption::new(community.id, community.name))
            .collect(),
    )
}

impl AppRoot {
    /// The voice bar's (or the "more" sheet's) Capture: the server's dialog, with the window's
    /// players for its preview.
    pub(super) fn open_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let players = self.players.clone();
        self.server_root
            .update(cx, |server, cx| server.open_capture(players, window, cx));
    }

    /// The capture dialog's trim preview, while one is open (rigs).
    pub fn trim_preview(&self, cx: &App) -> Option<Entity<semaphore_ui::replay::TrimPreview>> {
        let capture = self.server_root.read(cx).replay.capture.as_ref()?;
        let trim = capture.dialog.read(cx).trim().clone();
        trim.read(cx).preview_entity().cloned()
    }

    /// The open capture dialog's buffer status and trim, `(start, end, length)` (rigs).
    pub fn capture_status(&self, cx: &App) -> Option<CaptureSeen> {
        let capture = self.server_root.read(cx).replay.capture.as_ref()?;
        let dialog = capture.dialog.read(cx);
        let range = dialog.trim().read(cx).clip();
        Some(CaptureSeen {
            status: dialog.status(cx),
            trim: range.map(|clip| (clip.start as u32, clip.end as u32, clip.max as u32)),
        })
    }

    /// A clip's row shows "downloading" from the moment its save starts until it ends.
    pub(super) fn mark_clip_downloading(
        &mut self,
        download: &Download,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        if download.clip.is_none() {
            return;
        }
        let server = match &download.server {
            Some(server) => self.server_root_of(server, cx),
            None => Some(self.server_root.clone()),
        };
        if let Some(server) = server {
            server.update(cx, |server, cx| {
                server.mark_clip_downloading(download, on, cx)
            });
        }
    }
}

impl ServerRoot {
    pub(super) fn replay_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        if let CoreEvent::ReplayClipFinished { job_id, result } = event {
            return self.clip_finished(job_id, result.clone(), cx);
        }
        if let CoreEvent::ReplayBusy { busy } = event {
            if let Some(capture) = &self.replay.capture {
                capture
                    .dialog
                    .update(cx, |dialog, cx| dialog.set_replay_busy(*busy, cx));
            }
            return;
        }
        let CoreEvent::ViewChanged { view } = event else {
            return;
        };
        let Some(core) = self.core() else {
            return;
        };
        match view {
            ViewKey::Voice => {
                self.schedule_audio_wait(&core, cx);
                self.note_unsupported_share(&core, cx);
                self.refresh_capture(&core, cx);
            }
            ViewKey::ReplaySession => self.refresh_capture(&core, cx),
            ViewKey::Clips => {
                self.sync_clip_uploads(cx);
                if let Some(library) = self.replay.library.as_ref().filter(|l| l.own) {
                    let view = core.clips();
                    library
                        .entity
                        .update(cx, |library, cx| library.set_view(view, cx));
                }
            }
            ViewKey::UserClips { user_id } => {
                if let Some(library) = self
                    .replay
                    .library
                    .as_ref()
                    .filter(|l| !l.own && &l.user_id == user_id)
                {
                    let view = core.user_clips(user_id.clone());
                    library
                        .entity
                        .update(cx, |library, cx| library.set_view(view, cx));
                }
            }
            ViewKey::Channels { community_id } => {
                if let Some(capture) = self.replay.capture.as_ref().filter(|c| c.wants_channels)
                    && call_community(&core).as_deref() == Some(community_id.as_str())
                {
                    let (dialog, choices) =
                        (capture.dialog.clone(), channel_choices(&core, community_id));
                    self.in_window(cx, move |window, cx| {
                        dialog.update(cx, |dialog, cx| dialog.set_channels(choices, window, cx));
                    });
                }
                if let Some(share) = &self.replay.share
                    && share.community_id.as_deref() == Some(community_id.as_str())
                {
                    let (dialog, choices) =
                        (share.dialog.clone(), channel_choices(&core, community_id));
                    let community_id = community_id.clone();
                    self.in_window(cx, move |window, cx| {
                        dialog.update(cx, |dialog, cx| {
                            dialog.set_channels(&community_id, choices, window, cx)
                        });
                    });
                }
            }
            ViewKey::DirectMessages => {
                let choices = dm_choices(&core);
                let capture = self
                    .replay
                    .capture
                    .as_ref()
                    .filter(|capture| capture.wants_dms)
                    .map(|capture| capture.dialog.clone());
                let share = self
                    .replay
                    .share
                    .as_ref()
                    .filter(|share| share.wants_dms)
                    .map(|share| share.dialog.clone());
                if capture.is_some() || share.is_some() {
                    self.in_window(cx, move |window, cx| {
                        if let Some(dialog) = capture {
                            let choices = choices.clone();
                            dialog.update(cx, |dialog, cx| dialog.set_dms(choices, window, cx));
                        }
                        if let Some(dialog) = share {
                            dialog.update(cx, |dialog, cx| dialog.set_dms(choices, window, cx));
                        }
                    });
                }
            }
            ViewKey::Communities => {
                if let Some(share) = &self.replay.share {
                    let (dialog, choices) = (share.dialog.clone(), community_choices(&core));
                    self.in_window(cx, move |window, cx| {
                        dialog.update(cx, |dialog, cx| dialog.set_communities(choices, window, cx));
                    });
                }
            }
            _ => {}
        }
    }

    /// Hide on the transfer stack: these rows stay away, newer ones show.
    pub(super) fn hide_clip_rows(&mut self) {
        let newest = self
            .replay
            .rows
            .iter()
            .filter(|row| !matches!(row.controls, semaphore_ui::kit::RowControls::Stopped { .. }))
            .map(|row| row.id & !local::CLIP_ROW)
            .max();
        self.replay.rows_hidden_up_to = newest.unwrap_or(self.replay.rows_hidden_up_to);
        // A stopped clip's row is the way back to it.
        self.replay
            .rows
            .retain(|row| matches!(row.controls, semaphore_ui::kit::RowControls::Stopped { .. }));
    }

    /// Signed out: no dialog, library, timer or notice of this session stays, and nothing on
    /// its way lands in the next one.
    pub(super) fn drop_replay(&mut self, cx: &mut Context<Self>) {
        for sent in &self.replay.sending {
            self.toasts().dismiss(&local::notice_id(sent.id), cx);
        }
        let had_rows = !self.replay.rows.is_empty();
        // A film strip still ending keeps its turn across sessions.
        #[cfg(feature = "player")]
        let film_lane = std::mem::take(&mut self.replay.film_lane);
        self.replay = Replay {
            #[cfg(feature = "player")]
            film_lane,
            ..Replay::default()
        };
        // The stack also holds other servers' rows, so nothing else may redraw it.
        if had_rows {
            cx.emit(ServerEvent::ClipRows);
        }
    }

    /// The open capture dialog.
    #[cfg(test)]
    pub(super) fn capture_dialog(&self) -> Option<Entity<CaptureReplayDialog>> {
        Some(self.replay.capture.as_ref()?.dialog.clone())
    }

    /// The clips' rows in the transfer stack.
    pub(super) fn clip_rows(&self) -> &[semaphore_ui::kit::TransferRow] {
        &self.replay.rows
    }

    /// The capture and share dialogs over the shell.
    pub(super) fn replay_overlays(&self) -> Vec<AnyElement> {
        let mut overlays: Vec<AnyElement> = Vec::new();
        if let Some(capture) = &self.replay.capture {
            overlays.push(capture.dialog.clone().into_any_element());
        }
        if let Some(share) = &self.replay.share {
            overlays.push(share.dialog.clone().into_any_element());
        }
        overlays
    }

    /// What a clip captured now is called when it is given no name.
    fn default_clip_name(&self) -> String {
        let now_ms = i64::try_from(self.clock.now_ms()).unwrap_or(i64::MAX);
        semaphore_ui::replay::model::default_name(&self.time, now_ms)
    }

    /// The voice bar's (or the "more" sheet's) Capture: open the capture dialog.
    pub(super) fn open_capture(
        &mut self,
        players: Option<Players>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        if self.replay.capture.is_some() {
            return;
        }
        let dialog = cx.new(|cx| CaptureReplayDialog::new(window, cx));
        let default_name = self.default_clip_name();
        let local = self.local_replays().map(|replays| {
            let sound = local::sound_choices(replays.clip_sound());
            dialog.update(cx, |dialog, cx| {
                dialog.set_local(cx);
                dialog.set_sound(Some(sound), cx);
            });
            self.watch_local(replays, window, cx)
        });
        dialog.update(cx, |dialog, cx| {
            dialog.set_default_name(default_name, cx);
            dialog.set_players(players, cx);
        });
        let subscription = cx.subscribe_in(&dialog, window, Self::on_capture);
        self.replay.capture = Some(Capture {
            dialog,
            wants_channels: false,
            wants_dms: false,
            job: None,
            waits: Waits::default(),
            local,
            _subscription: subscription,
        });
        // The buffer as it is now; a recording on this computer never asks the server for one.
        self.refresh_capture(&core, cx);
        if self.local_capture().is_some() {
            self.refresh_clip_server(core, window, cx);
        }
        cx.notify();
    }

    /// Asks the server again what it takes: it may have been updated since sign-in.
    fn refresh_clip_server(
        &mut self,
        core: Arc<Core>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(exec) = self.services.as_ref().map(|s| s.exec.clone()) else {
            return;
        };
        let session = Rc::downgrade(&self.replay.session);
        exec.run(
            window,
            cx,
            async move { core.refresh_clip_server().await },
            move |root, (), _, cx| {
                if session.upgrade().is_some() {
                    root.sync_clip_uploads(cx);
                }
            },
        );
    }

    /// A profile page was made for `user_id` (`own`: mine): give it its clip library.
    pub(super) fn replay_profile_opened(
        &mut self,
        page: &Entity<ProfilePage>,
        user_id: &str,
        own: bool,
        players: Option<Players>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        let entity = cx.new(|cx| ClipLibrary::new(own, players, cx));
        let view = if own {
            core.clips()
        } else {
            core.user_clips(user_id.to_owned())
        };
        let downloading = self.replay.downloading.clone();
        entity.update(cx, |library, cx| {
            library.set_view(view, cx);
            library.set_downloading(downloading, cx);
        });
        let subscription = cx.subscribe_in(&entity, window, Self::on_clips);
        page.update(cx, |page, cx| page.set_clips(entity.clone(), cx));
        self.replay.library = Some(Library {
            user_id: user_id.to_owned(),
            own,
            entity,
            _subscription: subscription,
        });
    }

    // ---- Capture. ----

    fn refresh_capture(&mut self, core: &Core, cx: &mut Context<Self>) {
        let Some(capture) = &self.replay.capture else {
            return;
        };
        if capture.local.is_some() {
            return self.refresh_local(core, cx);
        }
        let (voice, session) = (core.voice(), core.replay_session());
        let note = screen_replay_note(&voice);
        capture.dialog.update(cx, |dialog, cx| {
            dialog.set_state(voice.replay, session, cx);
            dialog.set_screen_replay_note(note, cx);
        });
    }

    fn on_capture(
        &mut self,
        dialog: &Entity<CaptureReplayDialog>,
        event: &CaptureEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event.clone() {
            CaptureEvent::NeedDestinations(DestinationKind::Channel) => {
                let choices = match call_community(&core) {
                    Some(community_id) => channel_choices(&core, &community_id),
                    None => Some(Vec::new()),
                };
                if let Some(capture) = &mut self.replay.capture {
                    capture.wants_channels = true;
                }
                dialog.update(cx, |dialog, cx| dialog.set_channels(choices, window, cx));
            }
            CaptureEvent::NeedDestinations(DestinationKind::Dm) => {
                if let Some(capture) = &mut self.replay.capture {
                    capture.wants_dms = true;
                }
                let choices = dm_choices(&core);
                dialog.update(cx, |dialog, cx| dialog.set_dms(choices, window, cx));
            }
            CaptureEvent::NeedSnapshot(generation) if self.local_capture().is_some() => {
                self.local_snapshot(dialog, generation, window, cx);
            }
            CaptureEvent::DownloadOnly {
                minutes: _,
                trim,
                snapshot_id,
            } if self.local_capture().is_some() => {
                let part = (trim, snapshot_id);
                self.save_local(dialog, part, window, cx);
            }
            CaptureEvent::NeedSnapshot(generation) => {
                let Some(exec) = self.services.as_ref().map(|s| s.exec.clone()) else {
                    return;
                };
                let wait = ReplayWait::default();
                let (session, weak, task_wait) = (
                    Rc::downgrade(&self.replay.session),
                    dialog.downgrade(),
                    wait.clone(),
                );
                exec.run(
                    window,
                    cx,
                    async move { core.replay_snapshot_waiting(&task_wait).await },
                    move |_, result, _, cx| {
                        if session.upgrade().is_none() {
                            return;
                        }
                        let result = match result {
                            // The dialog closed while the server was busy: nothing was asked again.
                            Err(CoreError::Cancelled { .. }) => return,
                            result => result.map_err(|error| {
                                refusal(semaphore_ui::replay::PREVIEW_ERROR, &error)
                            }),
                        };
                        weak.update(cx, |dialog, cx| dialog.set_snapshot(generation, result, cx))
                            .ok();
                    },
                );
                if let Some(capture) = &mut self.replay.capture {
                    capture.waits.register(wait);
                }
            }
            CaptureEvent::SetPublic { clip_id, public } => {
                let Some(exec) = self.services.as_ref().map(|s| s.exec.clone()) else {
                    return;
                };
                let weak = dialog.downgrade();
                exec.run(
                    window,
                    cx,
                    async move { core.set_clip_public(clip_id, public).await },
                    move |_, result, _, cx| {
                        let error = result
                            .err()
                            .map(|error| refusal("Failed to update clip visibility", &error));
                        weak.update(cx, |dialog, cx| dialog.set_public_result(public, error, cx))
                            .ok();
                    },
                );
            }
            CaptureEvent::RetryUpload(id) => core.retry_clip_upload(id),
            CaptureEvent::CancelUpload(id) => {
                core.cancel_clip_upload(id);
            }
            CaptureEvent::DownloadUpload(id) => {
                self.stopped_clip(id, RowAction::Download, window, cx)
            }
            CaptureEvent::UploadToLibrary(id) => core.save_clip_to_library(id),
            CaptureEvent::Capture(request) if self.local_capture().is_some() => {
                self.send_local(dialog, request, window, cx);
            }
            CaptureEvent::Capture(request) => {
                self.queue_capture(dialog, request, window, cx);
            }
            CaptureEvent::DownloadOnly {
                minutes,
                trim,
                snapshot_id,
            } => {
                let now_ms = self.clock.now_ms();
                // The share's codec decides the name before the dialog opens it, so the path the
                // user confirms is the one written, overwrite prompt included.
                let extension = files::replay_extension(core.voice().local.screen_codec);
                let name = format!("replay-{now_ms}.{extension}");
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
                            let part = (minutes, trim, snapshot_id);
                            root.download_replay(weak, part, path, window, cx);
                        }
                    })
                    .ok();
                })
                .detach();
            }
            CaptureEvent::Retry => core.retry_failed(),
            CaptureEvent::RangeChanged => self.look_at_sounds(window, cx),
            CaptureEvent::SoundChanged(choices) => self.choose_sounds(choices, cx),
            CaptureEvent::Close => {
                // Closed while a queued clip is made: it still is, and its end comes as a toast.
                if let Some(line) = jobs::closing_toast(dialog.read(cx).processing()) {
                    self.show_toast(line, cx);
                }
                self.note_closed_on_clip(dialog, cx);
                self.close_capture(&dialog.downgrade(), cx);
                self.sync_clip_uploads(cx);
            }
        }
    }

    /// A capture: queued, then the dialog waits for its end.
    fn queue_capture(
        &mut self,
        dialog: &Entity<CaptureReplayDialog>,
        mut request: semaphore_core::model::CaptureRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let default_name = self.default_clip_name();
        let name = request.name.get_or_insert(default_name).clone();
        dialog.update(cx, |dialog, cx| {
            dialog.set_sent_name(name);
            dialog.set_failed(None, cx);
            dialog.set_busy(true, cx);
        });
        let (session, weak) = (Rc::downgrade(&self.replay.session), dialog.downgrade());
        exec.run(
            window,
            cx,
            async move { core.queue_replay_capture(request).await },
            move |root, result, _, cx| {
                if session.upgrade().is_none() {
                    return;
                }
                match result {
                    Ok(QueuedCapture::Queued { job_id }) => root.clip_queued(&weak, job_id, cx),
                    Ok(QueuedCapture::SnapshotGone { message }) => {
                        log::info!("the trim's snapshot is gone ({message}): taking a fresh one");
                        weak.update(cx, |dialog, cx| dialog.snapshot_gone(cx)).ok();
                    }
                    // The dialog closed while the server was busy: nothing was asked again.
                    Err(CoreError::Cancelled { .. }) => {}
                    Err(error) => {
                        let message = refusal("Failed to capture replay", &error);
                        let open = root
                            .replay
                            .capture
                            .as_ref()
                            .is_some_and(|c| c.dialog.entity_id() == weak.entity_id());
                        // A capture asked for stays asked for when its dialog closes: say how it
                        // ended, since nothing else will.
                        if let Some(toast) = closed_dialog_failure(&error, open, &message) {
                            root.show_failure_toast(toast, cx);
                        }
                        weak.update(cx, |dialog, cx| {
                            dialog.set_busy(false, cx);
                            dialog.set_failed(Some(message), cx);
                        })
                        .ok();
                    }
                }
            },
        );
    }

    /// The server took the clip: the dialog (if still open) waits for its end, unless that came.
    fn clip_queued(
        &mut self,
        dialog: &WeakEntity<CaptureReplayDialog>,
        job_id: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(capture) = self
            .replay
            .capture
            .as_mut()
            .filter(|capture| capture.dialog.entity_id() == dialog.entity_id())
        {
            capture.job = Some(job_id.clone());
            capture
                .dialog
                .update(cx, |dialog, cx| dialog.set_processing(true, cx));
        }
        if let Some(result) = self.replay.jobs.queued(&job_id) {
            self.end_clip(&job_id, result, cx);
        }
    }

    /// `CoreEvent::ReplayClipFinished`: a queued clip was saved or failed.
    fn clip_finished(&mut self, job_id: &str, result: ReplayClipResult, cx: &mut Context<Self>) {
        if let Some(result) = self.replay.jobs.finished(job_id, result) {
            self.end_clip(job_id, result, cx);
        }
    }

    /// A queued clip's end: in its dialog if that's open and waits for it, else as a toast.
    fn end_clip(&mut self, job_id: &str, result: ReplayClipResult, cx: &mut Context<Self>) {
        let waiting = self
            .replay
            .capture
            .as_ref()
            .and_then(|capture| capture.job.clone());
        let dialog = self
            .replay
            .capture
            .as_ref()
            .map(|capture| capture.dialog.clone());
        match (jobs::route(job_id, result, waiting.as_deref()), dialog) {
            (ClipEnd::ShowSaved(clip_id), Some(dialog)) => {
                if let Some(capture) = &mut self.replay.capture {
                    capture.job = None;
                }
                dialog.update(cx, |dialog, cx| dialog.set_saved(clip_id, cx));
            }
            (ClipEnd::DialogFailed(message), Some(dialog)) => {
                if let Some(capture) = &mut self.replay.capture {
                    capture.job = None;
                }
                dialog.update(cx, |dialog, cx| {
                    dialog.set_processing(false, cx);
                    dialog.set_failed(Some(message), cx);
                });
            }
            (ClipEnd::ShowSaved(_) | ClipEnd::SavedToast, _) => {
                self.show_toast("Recording saved", cx)
            }
            (ClipEnd::DialogFailed(message) | ClipEnd::FailureToast(message), _) => {
                self.show_failure_toast(&message, cx)
            }
        }
    }

    /// "Download only", once the user chose where: the stream, written there.
    fn download_replay(
        &mut self,
        dialog: WeakEntity<CaptureReplayDialog>,
        (minutes, trim, snapshot_id): (ReplayMinutes, Option<ReplayTrim>, Option<String>),
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        dialog
            .update(cx, |dialog, cx| {
                dialog.set_failed(None, cx);
                dialog.set_busy(true, cx);
            })
            .ok();
        let session = Rc::downgrade(&self.replay.session);
        let wait = ReplayWait::default();
        let task_wait = wait.clone();
        let options = files::SaveOptions {
            data_dir: self
                .services
                .as_ref()
                .map(|services| services.data_dir.clone()),
            ..files::SaveOptions::default()
        };
        let abort = exec.run_abortable(
            window,
            cx,
            async move {
                let pending = Arc::new(
                    files::PendingDownload::begin_at(path.clone(), options)
                        .await
                        .map_err(|reason| CoreError::Failed {
                            message: format!("couldn't save the replay: {reason:?}"),
                        })?,
                );
                let writer: Arc<dyn FileWriter> = pending.clone();
                let content_type = match core
                    .download_replay_to_waiting(
                        minutes,
                        trim,
                        snapshot_id,
                        &task_wait,
                        writer,
                    )
                    .await
                {
                    Ok(content_type) => content_type,
                    Err(FileSaveError::Write(FileWriteError::Cancelled))
                    | Err(FileSaveError::Download(CoreError::Cancelled { .. })) => {
                        return Err(CoreError::Cancelled {
                            what: "the replay download".to_owned(),
                        });
                    }
                    Err(FileSaveError::Write(reason)) => {
                        return Err(CoreError::Failed {
                            message: format!("couldn't save the replay: {reason:?}"),
                        });
                    }
                    Err(FileSaveError::Download(error)) => return Err(error),
                };
                // The name came from the share's codec, so the server should agree. If it
                // doesn't, keep the path the user confirmed: it's theirs to choose.
                if let Some(content_type) = content_type.as_deref()
                    && !files::replay_content_type_matches(&path, content_type)
                {
                    log::warn!(
                        "the replay saved as {} came back as {content_type}; keeping the chosen name",
                        path.display()
                    );
                }
                pending.commit().await.map_err(|reason| CoreError::Failed {
                    message: format!("couldn't save the replay: {reason:?}"),
                })
            },
            move |root, result, _, cx| {
                if session.upgrade().is_none() {
                    return;
                }
                match result {
                    Ok(_) => {
                        root.close_capture(&dialog, cx);
                        root.show_toast("Replay clip downloaded successfully!", cx);
                    }
                    // The dialog closed while the server was busy: nothing was asked again.
                    Err(CoreError::Cancelled { .. }) => {}
                    Err(error) => {
                        log::warn!("downloading the replay: {error}");
                        dialog
                            .update(cx, |dialog, cx| {
                                dialog.set_busy(false, cx);
                                dialog
                                    .set_failed(Some("Failed to download replay clip".into()), cx);
                            })
                            .ok();
                    }
                }
            },
        );
        cx.emit(ServerEvent::StopOnSignOut(abort));
        if let Some(capture) = &mut self.replay.capture {
            capture.waits.register(wait);
        }
    }

    /// Drops the capture dialog if it's still this one.
    fn close_capture(&mut self, dialog: &WeakEntity<CaptureReplayDialog>, cx: &mut Context<Self>) {
        if self
            .replay
            .capture
            .as_ref()
            .is_some_and(|capture| capture.dialog.entity_id() == dialog.entity_id())
        {
            self.replay.capture = None;
            cx.notify();
        }
    }

    // ---- The clip library. ----

    fn on_clips(
        &mut self,
        _: &Entity<ClipLibrary>,
        event: &ClipEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        match event.clone() {
            ClipEvent::SetPublic { clip_id, public } => exec.fire(async move {
                // A failure shows in the library (`ClipsView::error`).
                if let Err(error) = core.set_clip_public(clip_id, public).await {
                    log::warn!("changing a clip's visibility: {error}");
                }
            }),
            ClipEvent::Rename { clip_id, name } => exec.fire(async move {
                // A failure shows in the library (`ClipsView::error`).
                if let Err(error) = core.rename_clip(clip_id, name).await {
                    log::warn!("renaming a clip: {error}");
                }
            }),
            ClipEvent::Delete { clip_id } => exec.fire(async move {
                if let Err(error) = core.delete_clip(clip_id).await {
                    log::warn!("deleting a clip: {error}");
                }
            }),
            ClipEvent::Download {
                clip_id,
                file_id,
                filename,
            } => {
                if self.replay.downloading.contains(&clip_id) {
                    return;
                }
                let mut download = Download::new(&filename, &file_id);
                download.toast_id = Some(REPLAY_TOAST.to_owned());
                download.clip = Some((clip_id, Rc::downgrade(&self.replay.session)));
                cx.emit(ServerEvent::ClipDownload(download));
            }
            ClipEvent::Share { clip_id } => self.open_share(clip_id, window, cx),
            ClipEvent::Retry => core.retry_failed(),
        }
    }

    /// A clip's row shows "downloading" from the moment its save starts until it ends.
    pub(super) fn mark_clip_downloading(
        &mut self,
        download: &Download,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((clip_id, _)) = &download.clip else {
            return;
        };
        if on {
            self.replay.downloading.push(clip_id.clone());
        } else {
            self.replay.downloading.retain(|id| id != clip_id);
        }
        self.push_downloading(cx);
    }

    fn push_downloading(&mut self, cx: &mut Context<Self>) {
        if let Some(library) = &self.replay.library {
            let downloading = self.replay.downloading.clone();
            library
                .entity
                .update(cx, |library, cx| library.set_downloading(downloading, cx));
        }
    }

    // ---- Sharing. ----

    fn open_share(&mut self, clip_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        let dialog = cx.new(|cx| ShareClipDialog::new(clip_id, window, cx));
        let communities = community_choices(&core);
        dialog.update(cx, |dialog, cx| {
            dialog.set_communities(communities, window, cx)
        });
        let subscription = cx.subscribe_in(&dialog, window, Self::on_share);
        self.replay.share = Some(Share {
            dialog,
            community_id: None,
            wants_dms: false,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn on_share(
        &mut self,
        dialog: &Entity<ShareClipDialog>,
        event: &ShareEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event.clone() {
            ShareEvent::PickCommunity { community_id } => {
                if let Some(share) = &mut self.replay.share {
                    share.community_id = Some(community_id.clone());
                }
                let choices = channel_choices(&core, &community_id);
                dialog.update(cx, |dialog, cx| {
                    dialog.set_channels(&community_id, choices, window, cx)
                });
            }
            ShareEvent::NeedDms => {
                if let Some(share) = &mut self.replay.share {
                    share.wants_dms = true;
                }
                let choices = dm_choices(&core);
                dialog.update(cx, |dialog, cx| dialog.set_dms(choices, window, cx));
            }
            ShareEvent::Share {
                clip_id,
                destination,
            } => {
                let Some(exec) = self.services.as_ref().map(|s| s.exec.clone()) else {
                    return;
                };
                if destination == ClipDestination::Library {
                    return;
                }
                dialog.update(cx, |dialog, cx| {
                    dialog.set_failed(None, cx);
                    dialog.set_busy(true, cx);
                });
                let (session, weak) = (Rc::downgrade(&self.replay.session), dialog.downgrade());
                exec.run(
                    window,
                    cx,
                    async move { core.share_clip(clip_id, destination).await },
                    move |root, result, _, cx| {
                        if session.upgrade().is_none() {
                            return;
                        }
                        match result {
                            Ok(()) => {
                                root.close_share(&weak, cx);
                                root.show_toast("Clip shared successfully", cx);
                            }
                            Err(error) => {
                                let message = refusal("Failed to share clip", &error);
                                weak.update(cx, |dialog, cx| {
                                    dialog.set_busy(false, cx);
                                    dialog.set_failed(Some(message), cx);
                                })
                                .ok();
                            }
                        }
                    },
                );
            }
            ShareEvent::Close => self.close_share(&dialog.downgrade(), cx),
        }
    }

    fn close_share(&mut self, dialog: &WeakEntity<ShareClipDialog>, cx: &mut Context<Self>) {
        if self
            .replay
            .share
            .as_ref()
            .is_some_and(|share| share.dialog.entity_id() == dialog.entity_id())
        {
            self.replay.share = None;
            cx.notify();
        }
    }

    // ---- Toasts, timers, posters. ----

    fn show_toast(&mut self, message: &str, cx: &mut Context<Self>) {
        let request = ToastRequest::new(message).id(REPLAY_TOAST);
        self.toasts().show(request, cx);
    }

    /// A failure's toast: danger, read out at once.
    fn show_failure_toast(&mut self, message: &str, cx: &mut Context<Self>) {
        let request = ToastRequest::new(message).id(REPLAY_TOAST).danger();
        self.toasts().show(request, cx);
    }

    /// A share the encoder couldn't encode went out as VP8: say once, while it is shared, that
    /// replay can't record it and what to lower. The capture dialog says the same while it's open.
    fn note_unsupported_share(&mut self, core: &Core, cx: &mut Context<Self>) {
        self.note_local_failure(core, cx);
        let state = core.voice().replay;
        let unsupported = matches!(state, ReplayState::Unsupported { .. });
        if unsupported == self.replay.unsupported {
            return;
        }
        self.replay.unsupported = unsupported;
        if let ReplayState::Unsupported { format } = state {
            let message = replay_unsupported_line(format);
            self.show_failure_toast(&message, cx);
        }
    }

    /// While a share's audio track is awaited, `Core::expire_replay_audio_wait` at its deadline.
    fn schedule_audio_wait(&mut self, core: &Arc<Core>, cx: &mut Context<Self>) {
        let until = core.voice().replay_audio_wait_until_ms;
        let scheduled = self.replay.audio_wait.as_ref().map(|(at, _)| *at);
        if until == scheduled {
            return;
        }
        let Some(until) = until else {
            self.replay.audio_wait = None;
            return;
        };
        let delay = Duration::from_millis(until.saturating_sub(self.clock.now_ms()));
        let core = Arc::downgrade(core);
        let timer = cx.spawn(async move |_, cx| {
            cx.background_executor().timer(delay).await;
            if let Some(core) = core.upgrade() {
                core.expire_replay_audio_wait();
            }
        });
        self.replay.audio_wait = Some((until, timer));
    }

    /// Runs `update` with the window, after the event being handled (core events come without
    /// one): the dialogs' pickers need it.
    fn in_window(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut Window, &mut App) + 'static,
    ) {
        let handle = self.window;
        cx.defer(move |cx| {
            handle.update(cx, |_, window, cx| update(window, cx)).ok();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    #[test]
    fn a_capture_failing_after_its_dialog_closed_is_toasted() {
        let failed = CoreError::Failed {
            message: "boom".into(),
        };
        assert_eq!(closed_dialog_failure(&failed, false, "boom"), Some("boom"));
        assert_eq!(closed_dialog_failure(&failed, true, "boom"), None);
        let cancelled = CoreError::Cancelled { what: "x".into() };
        assert_eq!(closed_dialog_failure(&cancelled, false, "x"), None);
    }

    #[test]
    fn closing_the_dialog_calls_off_every_requests_wait() {
        let (snapshot, capture, download) = (
            ReplayWait::default(),
            ReplayWait::default(),
            ReplayWait::default(),
        );
        let unregistered = ReplayWait::default();
        {
            let mut waits = Waits::default();
            waits.register(snapshot.clone());
            waits.register(capture.clone());
            waits.register(download.clone());
        }
        assert!(snapshot.cancelled(), "the snapshot still waiting");
        assert!(capture.cancelled(), "a capture asked for after it");
        assert!(download.cancelled(), "the download in its wait");
        assert!(!unregistered.cancelled(), "a wait the dialog never held");
    }
}

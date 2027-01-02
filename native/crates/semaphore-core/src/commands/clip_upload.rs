//! A clip the app made on this computer: uploaded as `REPLAY_CLIP`, then registered with `POST
//! /api/livekit/clips`, which names it, puts it in the library and posts it if asked.
//!
//! One future per clip ([`Core::run_clip_upload`]) outlives whatever dialog started it and ends
//! only when the clip is saved or called off. Anything else, a refusal too, stays on the clip as
//! its failure with the file kept: it can be downloaded or discarded, or retried the way an
//! attachment is (`uploads`): by hand, and by itself once the network comes back when no answer
//! came. A retry sends only what is missing: registering the same file again gives the same clip
//! and the same message. The file is sent again only when the server says the upload is gone and
//! no earlier register can have used it. While the server is asked to register it, it can't be
//! cancelled.
//!
//! The session owns the clips: signing out drops them, which stops what is running, and a clip
//! made in an earlier session is never taken.

use crate::backend::{BackendError, FileUpload, UploadProgress, UploadSource};
use crate::cache::keys;
use crate::client::{Core, State};
use crate::lifecycle::{ConnectionState, NetworkState};
use crate::model::{
    ClipDestination, ClipUpload, ClipUploadEnd, ClipUploadView, ErrorView, FileBody, ViewKey,
};
use crate::platform::CoreError;
use crate::resync::unavailable;
use crate::uploads::MAX_AUTO_RETRIES;
use semaphore_wire::enums::{ErrorCode, RegisterClipDestination, ResourceType};
use semaphore_wire::types as wire;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, oneshot};

/// How often a busy (503) answer is waited out before it is shown.
pub(crate) const CLIP_BUSY_RETRIES: u32 = 3;
/// Progress goes out at most this often, or every this fraction of the file, whichever comes first.
const PROGRESS_EVERY_MS: u64 = 100;
const PROGRESS_EVERY_FRACTION: u64 = 20;
const REFUSED: &str = "The server didn't accept this clip.";
const UPLOAD_NAME: &str = "replay.mp4";
/// Never reused while the app runs: a notice about an earlier session's clip names no other one.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) struct Job {
    id: u64,
    clip: ClipUpload,
    source: UploadSource,
    sent: u64,
    /// The server's id for the bytes, once they're up: a retry only registers them.
    uploaded: Option<uuid::Uuid>,
    failed: Option<ErrorView>,
    /// `failed` is for want of any answer, so trying again by itself may help.
    unanswered: bool,
    auto_retries: u8,
    /// [`State::network_epoch`] when the last attempt began.
    attempt_network: u64,
    /// A register is being asked for now.
    registering: bool,
    /// A register got no clear answer (none, or a 5xx): the clip may be saved and posted.
    unclear: bool,
    destination_refused: bool,
    wake: Arc<Notify>,
    /// Dropped with the job, which stops its future. The receiver is the future's.
    _stop: oneshot::Sender<()>,
    stopped: Option<oneshot::Receiver<()>>,
}

impl Job {
    fn view(&self) -> ClipUploadView {
        ClipUploadView {
            id: self.id,
            title: self.clip.title.clone(),
            size_bytes: self.clip.size_bytes,
            sent_bytes: self.sent,
            failed: self.failed.clone(),
            saving: self.registering && self.failed.is_none(),
            maybe_saved: self.failed.is_some() && self.unclear,
            destination_refused: self.failed.is_some() && self.destination_refused,
        }
    }
}

/// Why an attempt didn't save the clip.
enum Stop {
    /// Stays on the clip. `unanswered`: no answer came at all.
    Failed { error: ErrorView, unanswered: bool },
    /// The clip is gone.
    Gone,
}

fn view_of(error: &BackendError) -> ErrorView {
    let mut view = error.view();
    if error.status == 413 && view.message.is_empty() {
        view.message = "The file is too large for this server".into();
    }
    view
}

fn kept(error: &BackendError) -> Stop {
    Stop::Failed {
        error: view_of(error),
        unanswered: error.status == 0 && error.retryable,
    }
}

fn plain(message: &str) -> ErrorView {
    ErrorView {
        code: "FAILED".into(),
        message: message.into(),
        retryable: true,
        retry_after_ms: None,
    }
}

impl State {
    fn clip_job(&mut self, id: u64) -> Option<&mut Job> {
        self.w4.clip_uploads.iter_mut().find(|job| job.id == id)
    }

    /// As [`State::retry_unanswered_uploads`] does for attachments.
    pub(crate) fn retry_unanswered_clips(&mut self) {
        if self.network != NetworkState::Available || self.connection == ConnectionState::Suspended
        {
            return;
        }
        let epoch = self.network_epoch;
        let mut due = false;
        for job in &mut self.w4.clip_uploads {
            if job.failed.is_some()
                && job.unanswered
                && job.auto_retries < MAX_AUTO_RETRIES
                && job.attempt_network < epoch
            {
                job.failed = None;
                job.auto_retries += 1;
                job.wake.notify_one();
                due = true;
            }
        }
        if due {
            self.view_changed(ViewKey::Clips);
        }
    }
}

impl Core {
    /// The session a clip is made in, for [`Core::add_clip_upload`].
    pub fn clip_session(&self) -> u64 {
        self.read(|state| state.session_epoch)
    }

    /// Whether this server takes a clip made here: `apiLevel` 2, and not found missing since. A
    /// server not asked yet is taken to.
    pub fn takes_clip_uploads(&self) -> bool {
        self.server_info().is_none_or(|info| info.clip_upload)
            && !self.read(|state| state.w4.clip_route_missing)
    }

    /// The largest file this server takes, once it has said.
    pub fn max_clip_bytes(&self) -> Option<u64> {
        self.server_info()?.max_file_bytes
    }

    /// Why a clip of `size_bytes` can't be sent, said before any of it is.
    pub fn clip_too_large(&self, size_bytes: u64) -> Option<String> {
        let limit = self.max_clip_bytes()?;
        (size_bytes > limit).then(|| crate::model::clip_too_large_line(size_bytes, limit))
    }

    /// Takes a finished clip to send: [`Core::run_clip_upload`] does the sending. `session` is
    /// what [`Core::clip_session`] said when the clip was asked for; another one since (signed
    /// out, or in as someone else) and nothing is taken. Either way the file is core's now, and
    /// deleted when core is done with it.
    pub fn add_clip_upload(&self, clip: ClipUpload, session: u64) -> Result<u64, CoreError> {
        let source = UploadSource::new(FileBody::Path {
            path: clip.path.clone(),
            delete_when_done: true,
        });
        if self.services().is_none() {
            return Err(unavailable("saving the clip"));
        }
        self.write(|state, _| {
            if state.session_epoch != session {
                return Err(CoreError::Cancelled {
                    what: "saving the clip".into(),
                });
            }
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let (stop, stopped) = oneshot::channel();
            state.w4.clip_uploads.push(Job {
                id,
                clip,
                source,
                sent: 0,
                uploaded: None,
                failed: None,
                unanswered: false,
                auto_retries: 0,
                attempt_network: state.network_epoch,
                registering: false,
                unclear: false,
                destination_refused: false,
                wake: Arc::new(Notify::new()),
                _stop: stop,
                stopped: Some(stopped),
            });
            state.view_changed(ViewKey::Clips);
            Ok(id)
        })
    }

    /// Sends the clip, waiting through its failures for a retry, until it is saved or
    /// called off. Run once per clip.
    pub async fn run_clip_upload(&self, id: u64) -> ClipUploadEnd {
        let taken = self.write(|state, _| {
            let job = state.clip_job(id)?;
            Some((job.stopped.take()?, job.wake.clone()))
        });
        let Some((mut stopped, wake)) = taken else {
            return ClipUploadEnd::Cancelled;
        };
        let work = async {
            loop {
                match self.send_clip(id).await {
                    Ok(end) => return end,
                    Err(Stop::Gone) => return ClipUploadEnd::Cancelled,
                    Err(Stop::Failed { error, unanswered }) => {
                        self.write(|state, _| {
                            if let Some(job) = state.clip_job(id) {
                                job.failed = Some(error);
                                job.registering = false;
                                job.unanswered = unanswered;
                                state.view_changed(ViewKey::Clips);
                                // The network may be back already.
                                state.retry_unanswered_clips();
                            }
                        });
                        wake.notified().await;
                    }
                }
            }
        };
        let end = tokio::select! {
            biased;
            _ = &mut stopped => ClipUploadEnd::Cancelled,
            end = work => end,
        };
        self.write(|state, _| {
            let had = state.w4.clip_uploads.len();
            state.w4.clip_uploads.retain(|job| job.id != id);
            if state.w4.clip_uploads.len() != had {
                state.view_changed(ViewKey::Clips);
            }
            if matches!(end, ClipUploadEnd::Saved { .. }) {
                state.invalidate(&keys::op(keys::CLIPS));
            }
        });
        end
    }

    /// One try: the upload, unless the bytes are up, then the register.
    async fn send_clip(&self, id: u64) -> Result<ClipUploadEnd, Stop> {
        let Some(services) = self.services().cloned() else {
            return Err(Stop::Gone);
        };
        let (session, clip, source, uploaded) = self
            .write(|state, _| {
                let session = state.session_epoch;
                let network = state.network_epoch;
                let job = state.clip_job(id)?;
                job.attempt_network = network;
                job.destination_refused = false;
                if job.uploaded.is_none() {
                    job.sent = 0;
                }
                Some((session, job.clip.clone(), job.source.clone(), job.uploaded))
            })
            .ok_or(Stop::Gone)?;
        let channel = parse(clip.channel_id.as_deref())?;
        let (destination, target_channel, target_dm) = match &clip.destination {
            ClipDestination::Library => (RegisterClipDestination::Library, None, None),
            ClipDestination::Channel { channel_id } => (
                RegisterClipDestination::Channel,
                parse(Some(channel_id))?,
                None,
            ),
            ClipDestination::Dm { dm_group_id } => {
                (RegisterClipDestination::Dm, None, parse(Some(dm_group_id))?)
            }
        };
        let name = clip
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::parse::<wire::RegisterClipDtoName>)
            .transpose()
            .map_err(|_| stopped_with("A clip name is 1 to 100 characters."))?;

        let file_id = match uploaded {
            Some(file_id) => file_id,
            None => {
                // Asked each time: the limit may be known, or changed, since the last try.
                if let Some(line) = self.clip_too_large(clip.size_bytes) {
                    return Err(stopped_with(&line));
                }
                let mut busy = 0;
                let answer = loop {
                    self.allow_clip_upload(id, &clip.destination, session)
                        .await?;
                    let upload = FileUpload {
                        filename: UPLOAD_NAME.into(),
                        mime_type: "video/mp4".into(),
                        source: source.clone(),
                        resource_type: ResourceType::ReplayClip,
                        resource_id: None,
                    };
                    let progress = self.clip_progress(id, clip.size_bytes);
                    match services
                        .backend
                        .file_upload_controller_upload_file(upload, progress)
                        .await
                    {
                        Ok(file) => break file,
                        Err(error) if error.status == 413 => {
                            // The limit held is out of date.
                            self.refresh_clip_server().await;
                            let line = self.clip_too_large(clip.size_bytes).unwrap_or_else(|| {
                                crate::model::clip_size_refused_line(clip.size_bytes)
                            });
                            return Err(stopped_with(&line));
                        }
                        Err(error) => self.wait_out_busy(id, error, &mut busy).await?,
                    }
                };
                let file_id = uuid::Uuid::parse_str(&answer.id).map_err(|_| Stop::Failed {
                    error: plain("The server named the upload oddly."),
                    unanswered: false,
                })?;
                self.write(|state, _| {
                    let job = state.clip_job(id)?;
                    job.uploaded = Some(file_id);
                    job.sent = job.clip.size_bytes;
                    state.view_changed(ViewKey::Clips);
                    Some(())
                })
                .ok_or(Stop::Gone)?;
                file_id
            }
        };

        let body = wire::RegisterClipDto {
            channel_id: channel,
            destination: Some(destination),
            file_id,
            has_voices: clip.has_voices,
            name,
            target_channel_id: target_channel,
            target_direct_message_group_id: target_dm,
        };
        let mut busy = 0;
        loop {
            self.allow_clip_upload(id, &clip.destination, session)
                .await?;
            // Signed out or discarded since the last answer: this would go as someone else.
            // From here the server may act, so the clip can't be cancelled any more.
            self.write(|state, _| {
                let job = state.clip_job(id)?;
                job.registering = true;
                state.view_changed(ViewKey::Clips);
                Some(())
            })
            .ok_or(Stop::Gone)?;
            let error = match services
                .backend
                .livekit_controller_register_clip(body.clone())
                .await
            {
                Ok(saved) => {
                    return Ok(ClipUploadEnd::Saved {
                        clip_id: saved.id,
                        message_id: saved.message_id,
                        not_posted: saved.not_posted,
                    });
                }
                Err(error) => error,
            };
            if error.status == 0 || error.status >= 500 {
                self.write(|state, _| {
                    if let Some(job) = state.clip_job(id) {
                        job.unclear = true;
                    }
                });
            }
            match (error.status, &error.code) {
                (404, _) if error.message.starts_with("Cannot POST") => {
                    self.write(|state, _| {
                        state.w4.clip_route_missing = true;
                        state.view_changed(ViewKey::Clips);
                    });
                    return Err(stopped_with(crate::model::CLIP_SERVER_TOO_OLD));
                }
                // The upload is gone. Sending it again makes a new file, which the server
                // can't tell from a new clip.
                (404, ErrorCode::ClipUploadNotFound) => {
                    let unclear = self
                        .write(|state, _| {
                            let job = state.clip_job(id)?;
                            if !job.unclear {
                                job.uploaded = None;
                            }
                            Some(job.unclear)
                        })
                        .ok_or(Stop::Gone)?;
                    if !unclear {
                        return Err(kept(&error));
                    }
                    let mut gone = plain(crate::model::CLIP_UPLOAD_GONE);
                    gone.retryable = false;
                    return Err(Stop::Failed {
                        error: gone,
                        unanswered: false,
                    });
                }
                (status, code) if (400..500).contains(&status) => {
                    let refused_there = *code == ErrorCode::ClipDestinationRefused;
                    self.write(|state, _| {
                        if let Some(job) = state.clip_job(id) {
                            job.destination_refused = refused_there;
                        }
                    });
                    let mut view = view_of(&error);
                    if view.message.trim().is_empty() {
                        view.message = REFUSED.into();
                    }
                    view.retryable = true;
                    return Err(Stop::Failed {
                        error: view,
                        unanswered: false,
                    });
                }
                _ => self.wait_out_busy(id, error, &mut busy).await?,
            }
        }
    }

    /// [`Core::allow_clip`] for a clip being sent: a refused one can still go to the library.
    async fn allow_clip_upload(
        &self,
        id: u64,
        destination: &ClipDestination,
        session: u64,
    ) -> Result<(), Stop> {
        let Err(refused) = self.allow_clip(destination, session).await else {
            return Ok(());
        };
        self.write(|state, _| {
            if let Some(job) = state.clip_job(id) {
                job.destination_refused = true;
            }
        });
        Err(match refused {
            CoreError::Failed { message } => stopped_with(&message),
            _ => Stop::Gone,
        })
    }

    /// Waits for a busy server, a few times; anything else is the attempt's failure.
    async fn wait_out_busy(
        &self,
        id: u64,
        error: BackendError,
        tried: &mut u32,
    ) -> Result<(), Stop> {
        if error.status != 503 || *tried >= CLIP_BUSY_RETRIES {
            return Err(kept(&error));
        }
        *tried += 1;
        let wait = crate::model::replay_busy_wait_ms(error.retry_after_ms);
        tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
        match self.read(|state| state.w4.clip_uploads.iter().any(|job| job.id == id)) {
            true => Ok(()),
            false => Err(Stop::Gone),
        }
    }

    fn clip_progress(&self, id: u64, total: u64) -> UploadProgress {
        let core = self.clone();
        let last = Mutex::new((0u64, 0u64));
        Arc::new(move |sent: u64| {
            let now = core.now_ms();
            {
                let mut last = last.lock().unwrap_or_else(|p| p.into_inner());
                let step = (total / PROGRESS_EVERY_FRACTION).max(1);
                let onward = sent >= last.0 && sent < last.0 + step;
                if sent < total && onward && now < last.1 + PROGRESS_EVERY_MS {
                    return;
                }
                *last = (sent, now);
            }
            core.write(|state, _| {
                if let Some(job) = state.clip_job(id) {
                    job.sent = sent.min(total);
                    state.view_changed(ViewKey::Clips);
                }
            });
        })
    }

    /// Tries a failed clip again.
    pub fn retry_clip_upload(&self, id: u64) {
        self.write(|state, _| {
            if let Some(job) = state.clip_job(id)
                && job.failed.is_some()
            {
                job.failed = None;
                // Asked for: the next drop may try again by itself.
                job.auto_retries = 0;
                job.wake.notify_one();
                state.view_changed(ViewKey::Clips);
            }
        });
    }

    /// Gives up on a clip: what is running stops and the file goes. An upload already made is
    /// left to the server's clean-up. Refused (`false`) while the server is being asked to save
    /// it, which stopping here would not stop.
    pub fn cancel_clip_upload(&self, id: u64) -> bool {
        self.write(|state, _| {
            let saving = state
                .clip_job(id)
                .is_some_and(|job| job.registering && job.failed.is_none());
            if saving {
                return false;
            }
            let had = state.w4.clip_uploads.len();
            state.w4.clip_uploads.retain(|job| job.id != id);
            if state.w4.clip_uploads.len() != had {
                state.view_changed(ViewKey::Clips);
            }
            true
        })
    }

    /// Saves a clip that stopped to the library only: for one refused where it was to be posted.
    pub fn save_clip_to_library(&self, id: u64) {
        self.write(|state, _| {
            if let Some(job) = state.clip_job(id)
                && job.failed.is_some()
            {
                job.clip.destination = ClipDestination::Library;
            }
        });
        self.retry_clip_upload(id);
    }

    /// The finished file of a clip that stopped, to copy it elsewhere. It stays while the
    /// returned source is held, whatever happens to the clip.
    pub fn stopped_clip_file(&self, id: u64) -> Option<(PathBuf, UploadSource)> {
        self.read(|state| {
            let job = state
                .w4
                .clip_uploads
                .iter()
                .find(|job| job.id == id && job.failed.is_some())?;
            Some((job.clip.path.clone(), job.source.clone()))
        })
    }

    /// Asks the server's settings again, which a server updated or reconfigured since sign-in
    /// answers differently: the size limit, and whether it takes a clip made here.
    pub async fn refresh_clip_server(&self) {
        let Some(url) = self.read(|state| state.reading.server_url.clone()) else {
            return;
        };
        if let Ok(info) = self.probe_server(url).await
            && info.clip_upload
        {
            self.write(|state, _| {
                if std::mem::take(&mut state.w4.clip_route_missing) {
                    state.view_changed(ViewKey::Clips);
                }
            });
        }
    }

    /// The clips on their way, oldest first.
    pub fn clip_uploads(&self) -> Vec<ClipUploadView> {
        self.read(|state| state.w4.clip_uploads.iter().map(Job::view).collect())
    }
}

fn stopped_with(message: &str) -> Stop {
    Stop::Failed {
        error: plain(message),
        unanswered: false,
    }
}

fn parse(id: Option<&str>) -> Result<Option<uuid::Uuid>, Stop> {
    id.map(uuid::Uuid::parse_str)
        .transpose()
        .map_err(|_| stopped_with(REFUSED))
}

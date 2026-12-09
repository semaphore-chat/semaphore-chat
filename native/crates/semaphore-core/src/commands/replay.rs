//! The replay buffer, capturing clips, and the clip library. Unit W4-core.
//!
//! The buffer starts by itself once our screen share in a channel call is published with its track
//! sids (`LocalMediaView::screen_tracks`; with its audio track's too when the share has audio), and
//! stops with the share or the call, as on the web (chosen for the owner, 2026-11-11).
//! `VoiceView::replay` shows it; `replayBufferStopped` and `replayBufferFailed` end it, and it isn't
//! started again for the same share; `egressSegmentsReady` reads the session again. The start
//! itself is in `State::w4_replay` (`calls.rs`).

use crate::backend::BackendError;
use crate::cache::keys;
use crate::client::{Core, State};
use crate::commands::calls::ReplayOp;
use crate::model::{
    CaptureRequest, CapturedClip, Clip, ClipDestination, ClipsView, ErrorView, PreviewSegment,
    QueuedCapture, REPLAY_RETRY_DELAYS_MS, ReplayClipResult, ReplayMinutes, ReplayPreviewKind,
    ReplaySessionView, ReplaySnapshot, ReplaySnapshotResult, ReplayState, ReplayTrim, ReplayWait,
    SegmentFailure, ViewKey, VoiceRoom,
};
use crate::platform::CoreError;
use crate::platform::CoreEvent;
use crate::resync::unavailable;
use semaphore_wire::enums::{
    CaptureReplayDestination, ReplayDurationMinutes, ReplayRecording, ShareClipDestination,
};
use std::future::Future;

/// Ends of queued clips kept for a job not known yet (`W4State::clip_results`).
pub(crate) const CLIP_RESULTS_KEPT: usize = 16;
/// While the buffer records but has no seconds yet, `session-info` is read this often.
pub(crate) const REPLAY_WARMUP_POLL_MS: u64 = 5_000;
use semaphore_wire::types as wire;

fn ended_state(error: Option<String>) -> ReplayState {
    match error {
        Some(message) => ReplayState::Failed { message },
        None => ReplayState::Off,
    }
}

fn clip_view(dto: &wire::ClipResponseDto) -> Clip {
    Clip {
        id: dto.id.clone(),
        file_id: dto.file_id.clone(),
        channel_id: dto.channel_id.clone(),
        duration_seconds: dto.duration_seconds.clamp(0, i64::from(u32::MAX)) as u32,
        is_public: dto.is_public,
        captured_at_ms: dto.captured_at.as_millisecond(),
        download_url: dto.download_url.clone(),
        size_bytes: dto.size_bytes.max(0) as u64,
        filename: dto.filename.clone(),
        // `ClipResponseDto` names no type and no thumbnail: every clip the server makes is MP4.
        mime_type: "video/mp4".into(),
        has_thumbnail: false,
    }
}

fn uuid(id: &str, what: &str) -> Result<uuid::Uuid, CoreError> {
    id.parse().map_err(|_| CoreError::Failed {
        message: format!("{what} isn't a valid id"),
    })
}

fn wire_minutes(minutes: ReplayMinutes) -> ReplayDurationMinutes {
    match minutes {
        ReplayMinutes::One => ReplayDurationMinutes::M1,
        ReplayMinutes::Two => ReplayDurationMinutes::M2,
        ReplayMinutes::Five => ReplayDurationMinutes::M5,
        ReplayMinutes::Ten => ReplayDurationMinutes::M10,
    }
}

/// The segments of an HLS playlist, in order, with their `#EXTINF` lengths. Each URI's file name
/// is all the server's segment route needs, so a relative or absolute URI alike becomes
/// `{base}/api/livekit/replay/preview/segment/{file}`.
/// Whether a segment fetch that failed with this status is worth trying again.
fn segment_transient(status: u16, retryable: bool) -> bool {
    retryable || status == 0 || status == 429 || status >= 500
}

pub(crate) fn parse_playlist(text: &str, base: &str) -> Vec<PreviewSegment> {
    let mut segments = Vec::new();
    let mut duration_ms = None;
    for line in text.lines().map(str::trim) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            let seconds = info.split(',').next().unwrap_or("").trim();
            duration_ms = seconds
                .parse::<f64>()
                .ok()
                .map(|seconds| (seconds * 1000.0).round().max(0.0) as u32);
        } else if !line.is_empty() && !line.starts_with('#') {
            let path = line.split(['?', '#']).next().unwrap_or(line);
            let file = path.rsplit('/').next().unwrap_or(path);
            segments.push(PreviewSegment {
                url: format!("{base}/api/livekit/replay/preview/segment/{file}"),
                duration_ms: duration_ms.take().unwrap_or(0),
            });
        }
    }
    segments
}

impl State {
    /// `replayBufferStopped` (no `error`) or `replayBufferFailed`: the server has no buffer now.
    /// While ours is starting its session isn't known yet, so the ended one is kept for the start
    /// to compare with its own.
    pub(crate) fn w4_replay_ended(&mut self, session_id: &str, error: Option<String>) {
        self.invalidate(&keys::op(keys::REPLAY_SESSION));
        match &self.voice.replay {
            ReplayState::Recording { session_id: ours } if ours == session_id => {
                self.w4.replay_live = false;
                self.voice.replay = ended_state(error);
                self.view_changed(ViewKey::Voice);
            }
            ReplayState::Starting => {
                self.w4.replay_ended.push((session_id.to_owned(), error));
            }
            _ => {}
        }
    }

    /// `replayClipReady` / `replayClipFailed`: the library is read again (a failed post may
    /// still have saved the clip, as the web assumes); a job queued here hears its end once. One
    /// whose 202 hasn't come home yet keeps it until it does.
    pub(crate) fn w4_clip_finished(&mut self, job_id: &str, result: ReplayClipResult) {
        self.invalidate(&keys::op(keys::CLIPS));
        if let Some(at) = self.w4.clip_jobs.iter().position(|job| job == job_id) {
            self.w4.clip_jobs.remove(at);
            self.push_event(CoreEvent::ReplayClipFinished {
                job_id: job_id.to_owned(),
                result,
            });
        } else {
            let early = &mut self.w4.clip_results;
            early.retain(|(job, _)| job != job_id);
            early.push((job_id.to_owned(), result));
            if early.len() > CLIP_RESULTS_KEPT {
                early.remove(0);
            }
        }
    }

    /// A job's 202 came home: it waits for its end, or hears the end that came first.
    fn w4_clip_queued(&mut self, job_id: &str) {
        match self
            .w4
            .clip_results
            .iter()
            .position(|(job, _)| job == job_id)
        {
            Some(at) => {
                let (job_id, result) = self.w4.clip_results.remove(at);
                self.push_event(CoreEvent::ReplayClipFinished { job_id, result });
            }
            None => self.w4.clip_jobs.push(job_id.to_owned()),
        }
    }

    fn clip_changed(&mut self, clip_id: &str, change: impl Fn(&mut Vec<wire::ClipResponseDto>)) {
        for key in self
            .cache
            .keys_with_op(keys::CLIPS)
            .into_iter()
            .chain(self.cache.keys_with_op(keys::USER_CLIPS))
        {
            let Some(clips) = self.cache.clips_mut(&key) else {
                continue;
            };
            if !clips.iter().any(|clip| clip.id == clip_id) {
                continue;
            }
            change(clips);
            self.note_direct_update(&key);
            match key.op() {
                keys::CLIPS => self.view_changed(ViewKey::Clips),
                _ => self.view_changed(ViewKey::UserClips {
                    user_id: key.segments.get(1).cloned().unwrap_or_default(),
                }),
            }
        }
    }

    fn clips_view(&self, key: &crate::cache::QueryKey, mine: bool) -> ClipsView {
        ClipsView {
            state: self.load_of(key),
            clips: self
                .cache
                .clips(key)
                .map(|clips| clips.iter().map(clip_view).collect())
                .unwrap_or_default(),
            busy: if mine {
                self.w4.clips_busy.clone()
            } else {
                Vec::new()
            },
            error: if mine {
                self.w4.clips_error.clone()
            } else {
                None
            },
        }
    }
}

/// What servers v0.3 to v0.11 answer (400) when a start finds the previous session's egress still
/// ending: `LivekitReplayService.startReplayBuffer` stops the old row first and throws this when
/// that stop fails (backend/src/livekit/livekit-replay.service.ts).
const STOP_WEDGE_MESSAGE: &str = "Could not stop the replay recorder";

/// Clears the busy notice on the way out, including when the request's future is dropped (the
/// dialog closed, the session ended).
struct ReplayBusyNotice(Core);

impl Drop for ReplayBusyNotice {
    fn drop(&mut self) {
        self.0.set_replay_busy(false);
    }
}

/// Why a replay request didn't finish: its dialog closed during the busy wait, or the server
/// refused it.
enum ReplayFailure {
    /// The wait was called off (`ReplayWait::cancel`): no retry is sent.
    Cancelled,
    Request(BackendError),
}

impl Core {
    /// Runs one replay request, retrying it once when the server is busy (503): the busy notice
    /// goes out, the wait is the server's `Retry-After` clamped by [`replay_busy_wait_ms`], and the
    /// second answer is returned as it is. Every other failure is returned at once. Cancelling
    /// `wait` drops the retry and nothing else: a first attempt already on the wire, and the
    /// retry's own request once sent, run to their answer.
    async fn replay_request<T, F, Fut>(
        &self,
        wait: &ReplayWait,
        mut attempt: F,
    ) -> Result<T, ReplayFailure>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, BackendError>>,
    {
        let error = match attempt().await {
            Ok(value) => return Ok(value),
            Err(error) if error.status == 503 => error,
            Err(error) => return Err(ReplayFailure::Request(error)),
        };
        let wait_ms = crate::model::replay_busy_wait_ms(error.retry_after_ms);
        let notice = ReplayBusyNotice(self.clone());
        self.set_replay_busy(true);
        let wait_for = std::time::Duration::from_millis(wait_ms);
        log::info!("replay request busy; trying once more in {wait_for:?}");
        tokio::select! {
            biased;
            () = wait.wait() => {
                drop(notice);
                log::info!("the dialog closed; the busy replay isn't tried again");
                return Err(ReplayFailure::Cancelled);
            }
            () = tokio::time::sleep(wait_for) => {}
        }
        drop(notice);
        wait.settled();
        // The session may have ended while waiting: there is nothing left to ask with.
        if !self.read(|state| matches!(state.session, crate::model::SessionState::SignedIn { .. }))
        {
            return Err(ReplayFailure::Request(BackendError {
                status: 401,
                code: semaphore_wire::enums::ErrorCode::Unauthenticated,
                message: "the session ended while the replay was busy".into(),
                retryable: false,
                retry_after_ms: None,
            }));
        }
        attempt().await.map_err(ReplayFailure::Request)
    }

    /// A replay request's [`CoreError`]: called off, or the server's refusal in the web's words.
    fn replay_error(&self, failure: ReplayFailure, what: &str) -> CoreError {
        match failure {
            ReplayFailure::Cancelled => CoreError::Cancelled {
                what: what.to_owned(),
            },
            ReplayFailure::Request(error) => self.replay_failure(error),
        }
    }

    /// The busy notice for the capture dialog, while a 503's wait runs.
    fn set_replay_busy(&self, busy: bool) {
        self.write(|state, _| {
            state.push_event(CoreEvent::ReplayBusy { busy });
        });
    }

    /// A replay request's final failure, in the words the web uses: the server was busy (503), the
    /// share's codec can't be replayed (422 `REPLAY_UNSUPPORTED_CODEC`), or its own message.
    fn replay_failure(&self, error: BackendError) -> CoreError {
        if error.code.as_str() == crate::model::REPLAY_UNSUPPORTED_CODEC {
            CoreError::Failed {
                message: crate::model::REPLAY_UNSUPPORTED_CODEC_MESSAGE.into(),
            }
        } else if error.status == 503 {
            CoreError::Failed {
                message: crate::model::REPLAY_BUSY_MESSAGE.into(),
            }
        } else {
            self.backend_failed(error)
        }
    }

    /// The effect `State::w4_replay` queues: tell the server to buffer this call's share.
    pub(crate) async fn start_replay(&self, call: u64) {
        let services = self.services().cloned();
        let request = self.read(|state| {
            let Some(VoiceRoom::Channel { channel_id, .. }) = &state.voice.room else {
                return None;
            };
            let tracks = state.media.as_ref()?.local.screen_tracks.clone()?;
            (state.call == call && state.w4.replay_live)
                .then(|| (channel_id.clone(), tracks, state.me_id().to_owned()))
        });
        let (Some(services), Some((channel_id, tracks, me))) = (services, request) else {
            self.write(|state, _| state.w4_replay_op_done());
            return;
        };
        let result = match uuid(&channel_id, "the channel") {
            Ok(channel) => services
                .backend
                .livekit_controller_start_replay_buffer(wire::StartReplayBufferDto {
                    channel_id: channel,
                    room_name: Some(channel_id.clone()),
                    video_track_id: tracks.video_sid.clone(),
                    audio_track_id: tracks.audio_sid.clone(),
                    participant_identity: Some(me),
                })
                .await
                .map_err(|error| {
                    // Only the old servers' stop wedge passes: servers before #876 refuse every
                    // start for up to a minute after a share ends. Any other 400 fails at once.
                    let retry = error.status == 400 && error.message.contains(STOP_WEDGE_MESSAGE);
                    (self.backend_failed(error), retry)
                }),
            Err(error) => Err((error, false)),
        };
        self.write(|state, now| {
            state.w4_replay_op_done();
            let current = state.call == call
                && state.w4.replay_live
                && state.w4.replay_done_for.as_deref() == Some(tracks.video_sid.as_str());
            let ended = std::mem::take(&mut state.w4.replay_ended);
            match result {
                // The share or the call ended while this ran: stop what it started.
                Ok(_) if !current => state.w4_replay_op(ReplayOp::Stop),
                Ok(started) => {
                    let ended_already = ended
                        .into_iter()
                        .find(|(session, _)| *session == started.session_id);
                    state.voice.replay = match ended_already {
                        // It ended as it began: nothing to stop, and no restart for this share.
                        Some((_, error)) => {
                            state.w4.replay_live = false;
                            ended_state(error)
                        }
                        // The share's encoder failed while this ran (the outbound stats caught
                        // the fallback): the session is real, but it can't record the share, so
                        // the dialog keeps saying so instead of "Recording".
                        None if matches!(state.voice.replay, ReplayState::Unsupported { .. }) => {
                            state.voice.replay.clone()
                        }
                        None => ReplayState::Recording {
                            session_id: started.session_id,
                        },
                    };
                    state.view_changed(ViewKey::Voice);
                }
                Err(_) if !current => {}
                Err((error, retry)) => {
                    state.w4.replay_live = false;
                    let delay = retry
                        .then(|| REPLAY_RETRY_DELAYS_MS.get(state.w4.replay_retries).copied())
                        .flatten();
                    if let Some(delay) = delay {
                        // Still `Starting`: `retry_replay` asks again at `replay_retry_at_ms`.
                        log::info!(
                            "starting the replay buffer failed: {error}; asking again in {delay} ms"
                        );
                        state.w4.replay_retries += 1;
                        state.w4_replay_retry(Some((tracks.video_sid.clone(), now + delay)));
                    } else {
                        log::warn!("starting the replay buffer failed: {error}");
                        state.voice.replay = ReplayState::Failed {
                            message: error.to_string(),
                        };
                    }
                    state.view_changed(ViewKey::Voice);
                }
            }
        });
    }

    pub(crate) async fn stop_replay(&self) {
        if let Some(services) = self.services()
            && let Err(error) = services
                .backend
                .livekit_controller_stop_replay_buffer()
                .await
        {
            log::warn!("stopping the replay buffer failed: {error}");
        }
        self.write(|state, _| state.w4_replay_op_done());
    }

    /// The host calls this at `VoiceView::replay_retry_at_ms`: the start the server refused is
    /// asked again, for the same share in the same call. Harmless early or twice.
    pub fn retry_replay(&self) {
        self.write(|state, now| {
            let Some((video, at)) = state.w4.replay_retry.clone() else {
                return;
            };
            if now < at {
                return;
            }
            state.w4_replay_retry(None);
            // `w4_replay` drops the retry when the share or the call ends; this is the backstop.
            if state.w4.replay_done_for.as_deref() != Some(video.as_str()) {
                return;
            }
            state.w4.replay_live = true;
            state.w4.replay_ended.clear();
            state.voice.replay = ReplayState::Starting;
            state.view_changed(ViewKey::Voice);
            let call = state.call;
            state.w4_replay_op(ReplayOp::Start(call));
        });
    }

    /// The host calls this at `VoiceView::replay_audio_wait_until_ms`: past it, the buffer starts
    /// with the share's video alone. Harmless early or twice.
    pub fn expire_replay_audio_wait(&self) {
        self.write(|state, now| {
            if let Some((video, until)) = state.w4.replay_audio_wait.clone()
                && now >= until
            {
                state.w4.replay_audio_waived = Some(video);
            }
        });
    }

    /// What the buffer holds now, for the trim timeline (`ViewKey::ReplaySession`).
    pub fn replay_session(&self) -> ReplaySessionView {
        self.write(|state, _| {
            let key = keys::op(keys::REPLAY_SESSION);
            state.ensure_query(key.clone());
            let load = state.load_of(&key);
            let Some(info) = state.cache.replay_session(&key) else {
                return ReplaySessionView {
                    state: load,
                    ..ReplaySessionView::default()
                };
            };
            ReplaySessionView {
                state: load,
                active: info.has_active_session,
                total_segments: info
                    .total_segments
                    .unwrap_or(0)
                    .clamp(0, i64::from(u32::MAX)) as u32,
                total_seconds: info
                    .total_duration_seconds
                    .unwrap_or(0)
                    .clamp(0, i64::from(u32::MAX)) as u32,
                start_ms: info.buffer_start_time.map(|at| at.as_millisecond()),
                end_ms: info.buffer_end_time.map(|at| at.as_millisecond()),
                preview: match info.recording {
                    Some(ReplayRecording::Passthrough) => ReplayPreviewKind::Snapshot,
                    _ => ReplayPreviewKind::Hls,
                },
            }
        })
    }

    /// While a recording buffer has no seconds yet, `replay/session-info` is read again every
    /// [`REPLAY_WARMUP_POLL_MS`]. The passthrough recorder's first chunk can land after the
    /// server's one-shot segment event (or that event may never come), and nothing else would say
    /// the buffer grew; the trim timeline and the capture button read this. Returns how long until
    /// the next look, or `None` when the buffer isn't warming up. A host calls it on a timer, like
    /// [`Core::retry_due_queries`].
    pub fn poll_warming_replay(&self) -> Option<u64> {
        self.write(|state, now| {
            let key = keys::op(keys::REPLAY_SESSION);
            let warming = matches!(state.voice.replay, ReplayState::Recording { .. })
                && state.cache.replay_session(&key).is_some_and(|info| {
                    info.has_active_session && info.total_duration_seconds.unwrap_or(0) == 0
                });
            if !warming {
                state.w4.replay_session_poll_at = None;
                return None;
            }
            match state.w4.replay_session_poll_at {
                Some(at) if now < at => Some(at - now),
                _ => {
                    state.w4.replay_session_poll_at = Some(now + REPLAY_WARMUP_POLL_MS);
                    state.invalidate(&key);
                    Some(REPLAY_WARMUP_POLL_MS)
                }
            }
        })
    }

    /// The buffer's preview: its HLS segments in order, with URLs on this server that need the
    /// session's `Authorization`.
    pub async fn replay_preview(&self) -> Result<Vec<PreviewSegment>, CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("the replay preview"))?;
        let base = self
            .read(|state| state.reading.server_url.clone())
            .ok_or_else(|| unavailable("the replay preview while signed out"))?;
        let playlist = services
            .backend
            .livekit_controller_get_preview_playlist()
            .await
            .map_err(|error| self.backend_failed(error))?;
        Ok(parse_playlist(&playlist, base.trim_end_matches('/')))
    }

    /// One preview segment's bytes (MPEG-TS), fetched with this session's token, for a player
    /// that can't add `Authorization` itself.
    pub async fn replay_segment(&self, segment: PreviewSegment) -> Result<Vec<u8>, CoreError> {
        self.fetch_replay_segment(segment)
            .await
            .map_err(|failure| failure.error)
    }

    /// [`Core::replay_segment`], saying whether a failure is worth retrying: no response, a 5xx
    /// or a 429 is; a refusal (4xx), a URL that isn't a segment or no session isn't. For the
    /// desktop player's segment reader.
    pub async fn fetch_replay_segment(
        &self,
        segment: PreviewSegment,
    ) -> Result<Vec<u8>, SegmentFailure> {
        let lasting = |error| SegmentFailure {
            transient: false,
            error,
        };
        let services = self
            .services()
            .ok_or_else(|| lasting(unavailable("the replay preview")))?;
        let file = segment
            .url
            .rsplit('/')
            .next()
            .filter(|file| !file.is_empty())
            .ok_or_else(|| {
                lasting(CoreError::Failed {
                    message: "not a replay segment".into(),
                })
            })?;
        services
            .backend
            .livekit_controller_get_preview_segment(file.to_owned())
            .await
            .map_err(|error| SegmentFailure {
                transient: segment_transient(error.status, error.retryable),
                error: self.backend_failed(error),
            })
    }

    /// The last `minutes` of the buffer, or the `trim` over it, saved nowhere on the server
    /// ("Download only", `GET replay/stream`), with the response's type: MP4 for an H.264 share,
    /// WebM for VP8. The host writes them where the user chose, as it does an attachment's bytes
    /// from `Core::file`. A busy server (503) is asked once more after its `Retry-After`.
    pub async fn download_replay(
        &self,
        minutes: ReplayMinutes,
        trim: Option<ReplayTrim>,
    ) -> Result<crate::model::ReplayDownload, CoreError> {
        self.download_replay_waiting(minutes, trim, &ReplayWait::default())
            .await
    }

    /// [`Core::download_replay`], with the busy wait `wait` calls off when the dialog closes: no
    /// retry is sent then, but a request already on the wire finishes.
    pub async fn download_replay_waiting(
        &self,
        minutes: ReplayMinutes,
        trim: Option<ReplayTrim>,
        wait: &ReplayWait,
    ) -> Result<crate::model::ReplayDownload, CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("downloading a replay"))?;
        // With a trim the server takes the range and ignores the preset, as a capture does.
        let duration_minutes = trim.is_none().then(|| wire_minutes(minutes));
        let end_seconds =
            trim.and_then(|trim| std::num::NonZeroU64::new(u64::from(trim.end_seconds)));
        let start_seconds = trim.map(|trim| u64::from(trim.start_seconds));
        self.replay_request(wait, || {
            services.backend.livekit_controller_stream_replay(
                duration_minutes.clone(),
                end_seconds,
                start_seconds,
            )
        })
        .await
        .map_err(|failure| self.replay_error(failure, "the replay download"))
    }

    /// The capture's body, checked: a trim must end after it starts, and (against the HLS
    /// buffer's length, when it's been read) within it. A trim on a snapshot counts in the
    /// snapshot's seconds, which the server checks.
    fn capture_body(&self, request: &CaptureRequest) -> Result<wire::CaptureReplayDto, CoreError> {
        // A trim counts from the buffer's start, which holds about 20 minutes: it's checked
        // against the buffer's length when that's been read, not against `minutes`.
        let buffered = self.read(|state| {
            state
                .cache
                .replay_session(&keys::op(keys::REPLAY_SESSION))
                .filter(|info| info.has_active_session)
                .and_then(|info| info.total_duration_seconds)
                .filter(|seconds| *seconds > 0)
        });
        if let Some(trim) = request.trim
            && (trim.end_seconds <= trim.start_seconds
                || (request.snapshot_id.is_none()
                    && buffered.is_some_and(|seconds| i64::from(trim.end_seconds) > seconds)))
        {
            return Err(CoreError::Failed {
                message: "The trim has to end after it starts, within the replay".into(),
            });
        }
        let (destination, channel, dm) = match &request.destination {
            ClipDestination::Library => (CaptureReplayDestination::Library, None, None),
            ClipDestination::Channel { channel_id } => (
                CaptureReplayDestination::Channel,
                Some(uuid(channel_id, "the channel")?),
                None,
            ),
            ClipDestination::Dm { dm_group_id } => (
                CaptureReplayDestination::Dm,
                None,
                Some(uuid(dm_group_id, "the DM")?),
            ),
        };
        // The snapshot names the range's timeline, so it goes with a trim only (as on the web).
        let snapshot_id = match (&request.snapshot_id, request.trim) {
            (Some(id), Some(_)) => Some(uuid(id, "the replay preview")?),
            _ => None,
        };
        Ok(wire::CaptureReplayDto {
            destination,
            // With a range the server ignores the preset, and checks the range only without one
            // (by truthiness, #669: a start of 0 counts as absent there, but the range is still
            // taken, since the server tests `!== undefined`, and the end is never 0).
            duration_minutes: request
                .trim
                .is_none()
                .then(|| wire_minutes(request.minutes)),
            start_seconds: request.trim.map(|trim| u64::from(trim.start_seconds)),
            end_seconds: request
                .trim
                .and_then(|trim| std::num::NonZeroU64::new(u64::from(trim.end_seconds))),
            snapshot_id,
            target_channel_id: channel,
            target_direct_message_group_id: dm,
        })
    }

    /// Saves the last `minutes` (trimmed when asked) as a clip, to the library or posted to a
    /// channel or DM, and answers once it's made: an HLS ([`ReplayPreviewKind::Hls`]) buffer's
    /// way. A trim must end after it starts, within the window.
    pub async fn capture_replay(&self, request: CaptureRequest) -> Result<CapturedClip, CoreError> {
        self.capture_replay_waiting(request, &ReplayWait::default())
            .await
    }

    /// [`Core::capture_replay`], with the busy wait `wait` calls off when the dialog closes.
    pub async fn capture_replay_waiting(
        &self,
        request: CaptureRequest,
        wait: &ReplayWait,
    ) -> Result<CapturedClip, CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("capturing a replay"))?;
        let body = self.capture_body(&request)?;
        let clip = self
            .replay_request(wait, || {
                services
                    .backend
                    .livekit_controller_capture_replay(body.clone())
            })
            .await
            .map_err(|failure| self.replay_error(failure, "the replay capture"))?;
        self.write(|state, _| {
            state.invalidate(&keys::op(keys::CLIPS));
        });
        Ok(CapturedClip {
            clip_id: clip.clip_id,
            file_id: clip.file_id,
            duration_seconds: clip.duration_seconds.clamp(0, i64::from(u32::MAX)) as u32,
            size_bytes: clip.size_bytes.max(0) as u64,
            download_url: clip.download_url,
            message_id: clip.message_id,
        })
    }

    /// A passthrough ([`ReplayPreviewKind::Snapshot`]) buffer's capture: the server queues the
    /// encode and answers with its job id at once. Its end comes as
    /// `CoreEvent::ReplayClipFinished` with that id, once, even when it beat this answer home.
    /// Checked as [`Core::capture_replay`] checks.
    pub async fn queue_replay_capture(
        &self,
        request: CaptureRequest,
    ) -> Result<QueuedCapture, CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("capturing a replay"))?;
        let body = self.capture_body(&request)?;
        let with_snapshot = body.snapshot_id.is_some();
        let job = match services
            .backend
            .livekit_controller_capture_replay_async(body)
            .await
        {
            Ok(job) => job,
            Err(error) if with_snapshot && snapshot_gone(&error) => {
                return Ok(QueuedCapture::SnapshotGone {
                    message: error.message,
                });
            }
            Err(error) => return Err(self.backend_failed(error)),
        };
        self.write(|state, _| state.w4_clip_queued(&job.job_id));
        Ok(QueuedCapture::Queued { job_id: job.job_id })
    }

    /// A passthrough buffer's preview: the server copies the buffer as it is now into one WebM.
    /// One at a time per user (a second while one is made: 429).
    pub async fn replay_snapshot(&self) -> Result<ReplaySnapshotResult, CoreError> {
        self.replay_snapshot_waiting(&ReplayWait::default()).await
    }

    /// [`Core::replay_snapshot`], with the busy wait `wait` calls off when the dialog closes.
    pub async fn replay_snapshot_waiting(
        &self,
        wait: &ReplayWait,
    ) -> Result<ReplaySnapshotResult, CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("the replay preview"))?;
        let snapshot = match self
            .replay_request(wait, || {
                services
                    .backend
                    .livekit_controller_create_preview_snapshot()
            })
            .await
        {
            Ok(snapshot) => snapshot,
            Err(ReplayFailure::Cancelled) => {
                return Err(CoreError::Cancelled {
                    what: "the replay snapshot".into(),
                });
            }
            Err(ReplayFailure::Request(error)) if error.status == 429 => {
                return Ok(ReplaySnapshotResult::Busy {
                    message: error.message,
                });
            }
            Err(ReplayFailure::Request(error)) => return Err(self.replay_failure(error)),
        };
        let seconds = snapshot.duration_seconds;
        let snapshot = ReplaySnapshot {
            snapshot_id: snapshot.snapshot_id,
            duration_seconds: if seconds.is_finite() {
                seconds.clamp(0.0, f64::from(u32::MAX)).floor() as u32
            } else {
                0
            },
            start_ms: snapshot.buffer_start_time.as_millisecond(),
        };
        Ok(ReplaySnapshotResult::Ready { snapshot })
    }

    /// My clip library (`ViewKey::Clips`).
    pub fn clips(&self) -> ClipsView {
        self.write(|state, _| {
            let key = keys::op(keys::CLIPS);
            state.ensure_query(key.clone());
            state.clips_view(&key, true)
        })
    }

    /// Another user's public clips (`ViewKey::UserClips`).
    pub fn user_clips(&self, user_id: String) -> ClipsView {
        self.write(|state, _| {
            let key = keys::scoped(keys::USER_CLIPS, &user_id);
            state.ensure_query(key.clone());
            state.clips_view(&key, false)
        })
    }

    /// Runs one change to a clip, showing it busy meanwhile and the failure after.
    async fn clip_change<T>(
        &self,
        clip_id: &str,
        call: impl std::future::Future<Output = Result<T, crate::backend::BackendError>>,
    ) -> Result<T, CoreError> {
        self.write(|state, _| {
            state.w4.clips_busy.push(clip_id.to_owned());
            state.w4.clips_error = None;
            state.view_changed(ViewKey::Clips);
        });
        let result = call.await.map_err(|error| self.backend_failed(error));
        self.write(|state, _| {
            state.w4.clips_busy.retain(|busy| busy != clip_id);
            if let Err(error) = &result {
                state.w4.clips_error = Some(ErrorView {
                    code: "FAILED".into(),
                    message: error.to_string(),
                    retryable: true,
                    retry_after_ms: None,
                });
            }
            state.view_changed(ViewKey::Clips);
        });
        result
    }

    pub async fn set_clip_public(&self, clip_id: String, public: bool) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("updating a clip"))?;
        let updated = self
            .clip_change(
                &clip_id,
                services.backend.livekit_controller_update_clip(
                    clip_id.clone(),
                    wire::UpdateClipDto {
                        is_public: Some(public),
                    },
                ),
            )
            .await?;
        self.write(|state, _| {
            state.clip_changed(&clip_id, |clips| {
                for clip in clips.iter_mut().filter(|clip| clip.id == updated.id) {
                    *clip = updated.clone();
                }
            });
        });
        Ok(())
    }

    pub async fn delete_clip(&self, clip_id: String) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("deleting a clip"))?;
        self.clip_change(
            &clip_id,
            services
                .backend
                .livekit_controller_delete_clip(clip_id.clone()),
        )
        .await?;
        self.write(|state, _| {
            state.clip_changed(&clip_id, |clips| clips.retain(|clip| clip.id != clip_id));
        });
        Ok(())
    }

    /// Posts a clip to a channel or DM. `ClipDestination::Library` is refused.
    pub async fn share_clip(
        &self,
        clip_id: String,
        destination: ClipDestination,
    ) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| unavailable("sharing a clip"))?;
        let body = match &destination {
            ClipDestination::Library => {
                return Err(CoreError::Failed {
                    message: "A clip is shared to a channel or a DM".into(),
                });
            }
            ClipDestination::Channel { channel_id } => wire::ShareClipDto {
                destination: ShareClipDestination::Channel,
                target_channel_id: Some(uuid(channel_id, "the channel")?),
                target_direct_message_group_id: None,
            },
            ClipDestination::Dm { dm_group_id } => wire::ShareClipDto {
                destination: ShareClipDestination::Dm,
                target_channel_id: None,
                target_direct_message_group_id: Some(uuid(dm_group_id, "the DM")?),
            },
        };
        self.clip_change(
            &clip_id,
            services
                .backend
                .livekit_controller_share_clip(clip_id.clone(), body),
        )
        .await?;
        Ok(())
    }
}

/// The capture's snapshot can't be used: expired or unknown (404, `getSnapshot`), or of an
/// earlier share (400; the server says so only in its message, which this reads).
fn snapshot_gone(error: &crate::backend::BackendError) -> bool {
    error.status == 404 || (error.status == 400 && error.message.contains("earlier screen share"))
}

#[cfg(test)]
mod tests {
    use super::{parse_playlist, segment_transient};

    #[test]
    fn only_no_answer_5xx_and_429_are_worth_another_try() {
        for (status, retryable, want) in [
            (0, false, true),
            (429, false, true),
            (500, false, true),
            (503, false, true),
            (400, false, false),
            (401, false, false),
            (404, false, false),
            (404, true, true),
        ] {
            assert_eq!(segment_transient(status, retryable), want, "{status}");
        }
    }

    #[test]
    fn a_playlist_without_lengths_or_with_queries_still_lists_its_segments() {
        let segments = parse_playlist(
            "#EXTM3U\nseg_1.ts?x=1\n\n#EXTINF:2,\nseg_2.ts\n",
            "http://s",
        );
        assert_eq!(segments.len(), 2);
        assert_eq!(
            segments[0].url,
            "http://s/api/livekit/replay/preview/segment/seg_1.ts"
        );
        assert_eq!(segments[0].duration_ms, 0);
        assert_eq!(segments[1].duration_ms, 2000);
    }
}

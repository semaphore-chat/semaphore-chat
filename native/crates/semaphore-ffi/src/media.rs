//! Voice media, supplied by the host: a Swift or Kotlin `MediaEngineHost` behind core's
//! `MediaEngine`, and the report it hands back with `SemaphoreCallSlot::ingest_media_report`.
//!
//! Core asks the engine to join, mute, publish a camera or a share, and never sees a frame: the
//! host's LiveKit SDK keeps the tracks. What core needs from it is [`MediaReport`], which says what
//! the call looks like now (status, who speaks, what we send). It carries only the fields the
//! engine owns; core keeps the room, the replay buffer and what a call's end leaves behind.

use crate::{Abandoned, SemaphoreCore};
use semaphore_core::Core;
use semaphore_core::model::{
    ConnectionQuality, LocalMediaView, LocalShare, MediaDiagnostics, ParticipantView,
    ScreenShareRequest, ShareTracks, UserView, VideoDemand, VideoTrackView, VoiceStatus, VoiceView,
    WatchedStream,
};
use semaphore_core::platform::{CoreError, MediaEngine, MicStart, ScreenShareStarted};
use semaphore_core::servers::{CallHandle, CallSlot};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

#[uniffi::remote(Record)]
pub struct MicStart {
    pub muted: bool,
    pub deafened: bool,
    pub room_muted: bool,
    #[uniffi(default = None)]
    pub channel_kbps: Option<u32>,
}

/// Why a host's voice engine couldn't do what core asked. A callback can't return core's
/// `CoreError` (it is a remote type), so this is the error it returns instead, mapped into core's
/// by [`ForeignMedia`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum MediaError {
    #[error("{reason}")]
    Failed { reason: String },
    #[error("not available on this platform: {what}")]
    Unavailable { what: String },
}

/// A failed callback: a panic in the host, or a return UniFFI couldn't lift.
impl From<uniffi::UnexpectedUniFFICallbackError> for MediaError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed {
            reason: error.reason,
        }
    }
}

impl From<MediaError> for CoreError {
    fn from(error: MediaError) -> Self {
        match error {
            MediaError::Failed { reason } => CoreError::Failed { message: reason },
            MediaError::Unavailable { what } => CoreError::Unavailable { what },
        }
    }
}

/// The host's voice engine: core's `MediaEngine`, over UniFFI.
///
/// The setters are called from a UI's thread and must not block. `connect` numbers each join with
/// `call`; every [`MediaReport`] handed to `SemaphoreCallSlot::ingest_media_report` carries the number
/// of the `connect` it belongs to. A dropped connection is the engine's to rejoin: core hands it
/// `SemaphoreCallSlot::voice_token` for the fresh token that takes.
///
/// A setter that fails returns the `Err`: core's `MediaEngine` setters return nothing, so
/// [`ForeignMedia`] logs it and carries on. `ingest_media_report` may be called from any thread,
/// including from inside these callbacks.
#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait MediaEngineHost: Send + Sync {
    /// Joins the room at `url` with `token`, as the call numbered `call`.
    ///
    /// Returns once connected (the room's connect has resumed); a failure before that is the Err.
    async fn connect(&self, url: String, token: String, call: u64) -> Result<(), MediaError>;
    /// Leaves the room, stopping the camera with it.
    async fn disconnect(&self) -> Result<(), MediaError>;
    fn set_muted(&self, muted: bool) -> Result<(), MediaError>;
    /// Deafening mutes the mic too. Undeafening restores what the mic was.
    fn set_deafened(&self, deafened: bool) -> Result<(), MediaError>;
    /// Mutes for the room, not the user; see core's `MediaEngine::set_room_muted`.
    fn set_room_muted(&self) -> Result<(), MediaError>;
    /// What the call about to `connect` (numbered `call`) starts its mic as; see core's
    /// `MediaEngine::start_with`.
    fn start_with(&self, call: u64, start: MicStart) -> Result<(), MediaError>;
    /// The network came or went, or the phone woke; see core's `MediaEngine`.
    fn connectivity_changed(&self, available: bool) -> Result<(), MediaError>;
    /// The call's channel changed its bitrate: applied to the running microphone without a
    /// republish, and kept for the next one. See `voice_bitrate_bps`.
    fn set_channel_bitrate(&self, kbps: Option<u32>) -> Result<(), MediaError>;
    /// Replaces what's on screen. An SDK that chooses layers by itself can use this for pausing
    /// alone.
    fn set_video_demands(&self, demands: Vec<VideoDemand>) -> Result<(), MediaError>;
    /// Replaces the streams the user watches (Watch / Stop watching): only a watched camera or
    /// screen, and a watched screen's audio, is received. See `track_reception`.
    fn set_watched_streams(&self, watched: Vec<WatchedStream>) -> Result<(), MediaError>;
    /// Sends the camera, or stops it. Only during a call; a rejoin republishes it.
    async fn set_camera(&self, on: bool) -> Result<(), MediaError>;
    /// How loud this participant plays here, 0 to 200 percent (100 is as sent). Remembered across
    /// calls.
    fn set_participant_volume(&self, identity: String, percent: u32) -> Result<(), MediaError>;
    /// The same for the audio of their screen share, which is kept apart from the mic's.
    fn set_screen_share_volume(&self, identity: String, percent: u32) -> Result<(), MediaError>;
    /// What the engine measures about the call now, for the call details panel: candidate types
    /// (never addresses), RTT, loss, jitter, what video we send, the audio codec and bitrates.
    /// `None` outside a call or when it can't tell. Core asks on `refresh_voice_diagnostics`.
    async fn diagnostics(&self) -> Option<MediaDiagnostics>;
    /// Plays a soundboard sound into the call and on our own speakers. `bytes` is the sound's
    /// file as uploaded (MP3, WAV, OGG, WebM or AAC, at most 1 MiB); the engine decodes it and may
    /// keep it by `sound_id`. A sound playing already stops. Returns once it has started; while it
    /// plays, reports carry `local.soundboard`. Only during a call.
    async fn play_soundboard(&self, sound_id: String, bytes: Vec<u8>) -> Result<(), MediaError>;
    /// Stops the soundboard sound playing, if any.
    fn stop_soundboard(&self) -> Result<(), MediaError>;
    /// Whether the engine plays other people's (and our own) sounds from the server's events
    /// (#1309); see core's `MediaEngine` for each of these.
    fn plays_sound_events(&self) -> bool;
    async fn play_sound_event(
        &self,
        play_id: String,
        identity: String,
        file_id: String,
        bytes: Vec<u8>,
        start_within_ms: u64,
    ) -> Result<Option<u32>, MediaError>;
    fn stop_sound_event(&self, play_id: String) -> Result<(), MediaError>;
    fn set_soundboard_volume(&self, percent: u32) -> Result<(), MediaError>;
    fn set_soundboard_muted(&self, identity: String, muted: bool) -> Result<(), MediaError>;
    fn can_send_soundboard_track(&self) -> bool;
}

/// The call's state, as the engine sees it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MediaStatus {
    /// Joining. `ingest_media_report` before `connect` returns is fine, and a `Disconnected`
    /// while joining fails the join with its reason.
    Connecting,
    Connected,
    /// The connection dropped and the engine is rejoining. `attempt` is which try this is, for
    /// "Reconnecting voice (3)...".
    Reconnecting {
        attempt: u32,
    },
    /// The call is over. `reason` is why, when the SDK said.
    Disconnected {
        reason: Option<String>,
    },
}

/// One person in the call, as the engine sees them.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MediaParticipant {
    /// The LiveKit identity: core's user id.
    pub identity: String,
    /// Whether this is us: the local participant, which the report lists first.
    pub is_self: bool,
    /// Their display name as the engine knows it, or empty. Core shows its own when presence lists
    /// them, and this otherwise.
    pub name: String,
    pub speaking: bool,
    pub muted: bool,
    pub deafened: bool,
    pub camera: Option<VideoTrackView>,
    pub screen_share: Option<VideoTrackView>,
    /// Whether they're sending the audio that goes with their screen.
    pub screen_share_audio: bool,
    pub quality: ConnectionQuality,
    /// A moderator server-muted them, as the room shows it. Core also merges presence's, which
    /// outlives the call.
    pub server_muted: bool,
}

/// What this client sends, and what the room lets it send.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MediaLocal {
    /// The camera is published.
    pub camera_on: bool,
    /// The screen is published.
    pub screen_on: bool,
    /// The screen's system audio is published too. Its absence leaves the screen on.
    pub screen_audio_on: bool,
    /// Why the screen's system audio didn't start, or stopped. Set with the screen still on; core
    /// shows the failure in place of the audio, as the desktop engine does.
    pub screen_audio_error: Option<String>,
    /// The room's publish permissions. False until the engine has heard otherwise.
    pub may_camera: bool,
    pub may_share: bool,
    /// Whether the room lets us send the mic: false while server-muted or without SPEAK.
    pub may_speak: bool,
    /// Our published screen share's tracks while one runs, for the replay buffer. The audio sid
    /// can come later than the video's.
    pub screen_tracks: Option<ShareTracks>,
    /// The soundboard sound playing now, by its id, until it ends or is stopped.
    pub soundboard: Option<String>,
}

/// The engine's view of the call, handed to `SemaphoreCallSlot::ingest_media_report`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MediaReport {
    pub status: MediaStatus,
    /// The mic is muted: the voice bar's mute button.
    pub muted: bool,
    pub deafened: bool,
    /// The room muted the mic (a moderator, or no right to speak) and the user hasn't unmuted
    /// since: a retry of the call starts muted the same way.
    pub room_muted: bool,
    /// Everyone in the call, the local participant first: their own speaking, camera and screen
    /// share are in their entry like anyone else's.
    pub participants: Vec<MediaParticipant>,
    pub local: MediaLocal,
}

fn share(on: bool) -> LocalShare {
    if on { LocalShare::On } else { LocalShare::Off }
}

/// The screen share's audio as core shows it: a failure first, with the screen still on, then
/// what's being sent. The desktop engine reports it the same way.
fn share_audio(on: bool, error: Option<String>) -> LocalShare {
    match (on, error) {
        (_, Some(message)) => LocalShare::Failed { message },
        (true, None) => LocalShare::On,
        (false, None) => LocalShare::Off,
    }
}

impl MediaParticipant {
    fn into_view(self) -> ParticipantView {
        ParticipantView {
            identity: self.identity.clone(),
            user: UserView {
                id: self.identity,
                username: self.name,
                display_name: None,
                avatar_file_id: None,
            },
            is_self: self.is_self,
            speaking: self.speaking,
            muted: self.muted,
            deafened: self.deafened,
            camera: self.camera,
            screen_share: self.screen_share,
            screen_share_audio: self.screen_share_audio,
            quality: self.quality,
            server_muted: self.server_muted,
            volume_percent: 100,
            screen_share_volume_percent: 100,
            // Only voice presence says.
            can_moderate: None,
            voice_in_replays: false,
            replay_label: None,
        }
    }
}

impl MediaReport {
    /// Core's view of this report. The fields core owns (the room, the replay buffer, `ended`,
    /// the server mute) keep their empty defaults: `Core::ingest_media` leaves its own in place.
    fn into_voice_view(self) -> VoiceView {
        let (status, reconnect_attempt, error) = match self.status {
            MediaStatus::Connecting => (VoiceStatus::Connecting, None, None),
            MediaStatus::Connected => (VoiceStatus::Connected, None, None),
            MediaStatus::Reconnecting { attempt } => {
                (VoiceStatus::Reconnecting, Some(attempt), None)
            }
            MediaStatus::Disconnected { reason } => (VoiceStatus::Disconnected, None, reason),
        };
        VoiceView {
            status,
            muted: self.muted,
            deafened: self.deafened,
            server_muted: self.room_muted,
            participants: self
                .participants
                .into_iter()
                .map(MediaParticipant::into_view)
                .collect(),
            reconnect_attempt,
            error,
            local: LocalMediaView {
                camera: share(self.local.camera_on),
                screen: share(self.local.screen_on),
                screen_codec: semaphore_core::model::ShareVideoCodec::H264,
                screen_vp8_reason: None,
                screen_video: None,
                screen_audio: share_audio(
                    self.local.screen_audio_on,
                    self.local.screen_audio_error,
                ),
                may_camera: self.local.may_camera,
                may_share: self.local.may_share,
                may_speak: self.local.may_speak,
                screen_tracks: self.local.screen_tracks,
                soundboard: self.local.soundboard,
            },
            ..VoiceView::default()
        }
    }
}

/// A setter's failure: core's `MediaEngine` setters return nothing, so the log keeps the reason
/// and the engine's next report shows the state.
fn logged(what: &str, result: Result<(), MediaError>) {
    if let Err(error) = result {
        log::warn!(target: "voice", "the media engine's {what} failed: {error}");
    }
}

/// Core's `MediaEngine`, over the host's [`MediaEngineHost`].
pub struct ForeignMedia(Arc<dyn MediaEngineHost>);

impl ForeignMedia {
    pub fn new(host: Arc<dyn MediaEngineHost>) -> Self {
        Self(host)
    }
}

#[async_trait::async_trait]
impl MediaEngine for ForeignMedia {
    async fn connect(&self, url: String, token: String, call: u64) -> Result<(), CoreError> {
        self.0
            .connect(url, token, call)
            .await
            .map_err(CoreError::from)
    }

    async fn disconnect(&self) {
        logged("disconnect", self.0.disconnect().await);
    }

    fn set_muted(&self, muted: bool) {
        logged("set_muted", self.0.set_muted(muted));
    }

    fn set_deafened(&self, deafened: bool) {
        logged("set_deafened", self.0.set_deafened(deafened));
    }

    fn set_room_muted(&self) {
        logged("set_room_muted", self.0.set_room_muted());
    }

    fn start_with(&self, call: u64, start: MicStart) {
        logged("start_with", self.0.start_with(call, start));
    }

    fn connectivity_changed(&self, available: bool) {
        logged(
            "connectivity_changed",
            self.0.connectivity_changed(available),
        );
    }

    fn set_channel_bitrate(&self, kbps: Option<u32>) {
        logged("set_channel_bitrate", self.0.set_channel_bitrate(kbps));
    }

    fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        logged("set_video_demands", self.0.set_video_demands(demands));
    }

    fn set_watched_streams(&self, watched: Vec<WatchedStream>) {
        logged("set_watched_streams", self.0.set_watched_streams(watched));
    }

    async fn set_camera(&self, on: bool) -> Result<(), CoreError> {
        self.0.set_camera(on).await.map_err(CoreError::from)
    }

    // The mobile apps don't share their screen: core's commands for it are not exported, so
    // neither is ever called.
    async fn start_screen_share(
        &self,
        _request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, CoreError> {
        Err(CoreError::Unavailable {
            what: "screen share".into(),
        })
    }

    async fn stop_screen_share(&self) {}

    fn set_participant_volume(&self, identity: String, percent: u32) {
        logged(
            "set_participant_volume",
            self.0.set_participant_volume(identity, percent),
        );
    }

    fn set_screen_share_volume(&self, identity: String, percent: u32) {
        logged(
            "set_screen_share_volume",
            self.0.set_screen_share_volume(identity, percent),
        );
    }

    async fn diagnostics(&self) -> Option<MediaDiagnostics> {
        self.0.diagnostics().await
    }

    async fn play_soundboard(&self, sound_id: String, bytes: Vec<u8>) -> Result<(), CoreError> {
        self.0
            .play_soundboard(sound_id, bytes)
            .await
            .map_err(CoreError::from)
    }

    fn stop_soundboard(&self) {
        logged("stop_soundboard", self.0.stop_soundboard());
    }

    fn plays_sound_events(&self) -> bool {
        self.0.plays_sound_events()
    }

    async fn play_sound_event(
        &self,
        play_id: String,
        identity: String,
        file_id: String,
        bytes: Vec<u8>,
        start_within_ms: u64,
    ) -> Result<Option<u32>, CoreError> {
        self.0
            .play_sound_event(play_id, identity, file_id, bytes, start_within_ms)
            .await
            .map_err(CoreError::from)
    }

    fn stop_sound_event(&self, play_id: String) {
        logged("stop_sound_event", self.0.stop_sound_event(play_id));
    }

    fn set_soundboard_volume(&self, percent: u32) {
        logged(
            "set_soundboard_volume",
            self.0.set_soundboard_volume(percent),
        );
    }

    fn set_soundboard_muted(&self, identity: String, muted: bool) {
        logged(
            "set_soundboard_muted",
            self.0.set_soundboard_muted(identity, muted),
        );
    }

    fn can_send_soundboard_track(&self) -> bool {
        self.0.can_send_soundboard_track()
    }
}

/// The app's one call, for networked hosts (`semaphore_core::servers::CallSlot`): made once, with
/// the engine, and handed to every server's start (`semaphore-mobile`'s `start`). The engine's
/// reports and token requests go through it, to the core the call belongs to. A report's `call` is
/// the number `connect` got, which is the slot's and not any core's.
#[derive(uniffi::Object)]
pub struct SemaphoreCallSlot {
    slot: Arc<CallSlot>,
    /// Each member's core runs on its host's runtime, by [`CallHandle::id`].
    runtimes: Mutex<HashMap<u64, tokio::runtime::Handle>>,
}

impl SemaphoreCallSlot {
    /// A new core's engine, on the runtime that core runs on: give it to the core as its media,
    /// then [`CallHandle::attach`] the core.
    pub fn member(&self, runtime: tokio::runtime::Handle) -> Arc<CallHandle> {
        let member = self.slot.handle();
        self.runtimes().insert(member.id(), runtime);
        member
    }

    /// A member that has left the slot: its runtime is let go.
    pub fn forget(&self, member: &CallHandle) {
        self.runtimes().remove(&member.id());
    }

    fn runtimes(&self) -> MutexGuard<'_, HashMap<u64, tokio::runtime::Handle>> {
        self.runtimes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The runtime of the core whose call `call` is.
    fn runtime_of(&self, call: u64) -> Option<tokio::runtime::Handle> {
        let id = self.slot.member_of(call)?;
        self.runtimes().get(&id).cloned()
    }

    /// As `SemaphoreCore::run`, on the core whose call `call` is.
    async fn run<F, Fut, R>(&self, call: u64, command: F) -> Result<R, CoreError>
    where
        F: FnOnce(Core) -> Fut,
        Fut: std::future::Future<Output = Result<R, CoreError>> + Send + 'static,
        R: Send + 'static,
        Result<R, CoreError>: Abandoned,
    {
        let (Some(core), Some(runtime)) = (self.slot.core_of(call), self.runtime_of(call)) else {
            return Err(CoreError::Unavailable {
                what: "a voice token outside a call".into(),
            });
        };
        SemaphoreCore::with_runtime(core, runtime)
            .run(command)
            .await
    }
}

#[uniffi::export]
impl SemaphoreCallSlot {
    #[uniffi::constructor]
    pub fn new(engine: Arc<dyn MediaEngineHost>) -> Arc<Self> {
        Arc::new(Self {
            slot: CallSlot::new(Arc::new(ForeignMedia::new(engine))),
            runtimes: Mutex::default(),
        })
    }

    /// Hands the core whose call `call` is the engine's view of it. A report carrying another
    /// call's number is ignored: that call is over.
    pub fn ingest_media_report(&self, call: u64, report: MediaReport) {
        let Some(runtime) = self.runtime_of(call) else {
            return;
        };
        let _entered = runtime.enter();
        self.slot.ingest_media(call, report.into_voice_view());
    }

    /// As `SemaphoreCore::voice_token`.
    pub async fn voice_token(&self, call: u64) -> Result<String, CoreError> {
        self.run(call, |core| async move { core.voice_token().await })
            .await
    }

    /// As `SemaphoreCore::room_close_ends_call`.
    pub fn room_close_ends_call(&self, call: u64) -> bool {
        self.slot.room_close_ends_call(call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use semaphore_core::backend::{
        AccountBackend, AdminContentBackend, AdminStorageBackend, AdminUsersBackend, BackendResult,
        CommunitiesBackend, CommunityAdminBackend, DmsBackend, E2eeBackend, FilesBackend,
        GifsBackend, InstanceAdminBackend, InstanceRolesBackend, MessagesBackend,
        ModerationBackend, NotifyBackend, OnboardingBackend, ReplayBackend, RolesBackend,
        SearchBackend, SessionBackend, SocialBackend, SoundboardBackend, ThreadsBackend,
        VoiceBackend,
    };
    use semaphore_core::lifecycle::NetworkState;
    use semaphore_core::model::{ConnectionQuality, LocalShare};
    use semaphore_core::platform::{Clock, CoreEvent, EventSink};
    use semaphore_core::realtime::{Realtime, RealtimeError};
    use semaphore_core::{Core, Services};
    use semaphore_wire::enums::MessagePageDirection;
    use semaphore_wire::types as wire;
    use serde_json::json;
    use std::sync::{Mutex, Weak};

    /// For this crate's tests, whose engine is a core's own: a host reports through
    /// [`SemaphoreCallSlot`].
    impl SemaphoreCore {
        /// The engine's report, straight to this core.
        pub fn ingest_media_report(&self, call: u64, report: MediaReport) {
            self.sync(move |core| core.ingest_media(call, report.into_voice_view()));
        }
    }

    /// Every call core's join makes reaches the host, in order.
    #[derive(Default)]
    struct RecordingHost {
        connects: Mutex<Vec<(String, String, u64)>>,
        muted: Mutex<Vec<bool>>,
        deafened: Mutex<Vec<bool>>,
        connect_error: Mutex<Option<MediaError>>,
        disconnect_error: Mutex<Option<MediaError>>,
        camera_error: Mutex<Option<MediaError>>,
        /// A report to hand core from inside `connect`: a call that ends as it starts.
        early_report: Mutex<Option<MediaReport>>,
        /// The core to report into, for `early_report`.
        core: Mutex<Option<Weak<SemaphoreCore>>>,
        /// What `diagnostics` measures.
        diagnostics: Mutex<Option<MediaDiagnostics>>,
        /// Each `play_soundboard`: the sound and its file's length.
        plays: Mutex<Vec<(String, usize)>>,
        play_error: Mutex<Option<MediaError>>,
        stops: Mutex<u32>,
        /// Each `set_watched_streams`.
        watched: Mutex<Vec<Vec<WatchedStream>>>,
        /// `start_with`, `set_room_muted` and `connectivity_changed`, in order.
        told: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl MediaEngineHost for RecordingHost {
        async fn connect(&self, url: String, token: String, call: u64) -> Result<(), MediaError> {
            self.connects.lock().unwrap().push((url, token, call));
            if let Some(report) = self.early_report.lock().unwrap().take() {
                let core = self
                    .core
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(Weak::upgrade)
                    .expect("the test wires the core in before the join");
                core.ingest_media_report(call, report);
            }
            match self.connect_error.lock().unwrap().take() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        async fn disconnect(&self) -> Result<(), MediaError> {
            match self.disconnect_error.lock().unwrap().take() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        fn set_muted(&self, muted: bool) -> Result<(), MediaError> {
            self.muted.lock().unwrap().push(muted);
            Ok(())
        }

        fn set_deafened(&self, deafened: bool) -> Result<(), MediaError> {
            self.deafened.lock().unwrap().push(deafened);
            Ok(())
        }

        fn set_room_muted(&self) -> Result<(), MediaError> {
            self.told.lock().unwrap().push("room muted".into());
            Ok(())
        }

        fn start_with(&self, call: u64, start: MicStart) -> Result<(), MediaError> {
            self.told.lock().unwrap().push(format!(
                "start {call} muted={} deafened={} room_muted={}",
                start.muted, start.deafened, start.room_muted
            ));
            Ok(())
        }

        fn connectivity_changed(&self, available: bool) -> Result<(), MediaError> {
            self.told
                .lock()
                .unwrap()
                .push(format!("network {available}"));
            Ok(())
        }

        fn set_channel_bitrate(&self, _kbps: Option<u32>) -> Result<(), MediaError> {
            Ok(())
        }

        fn set_video_demands(&self, _demands: Vec<VideoDemand>) -> Result<(), MediaError> {
            Ok(())
        }

        fn set_watched_streams(&self, watched: Vec<WatchedStream>) -> Result<(), MediaError> {
            self.watched.lock().unwrap().push(watched);
            Ok(())
        }

        async fn set_camera(&self, _on: bool) -> Result<(), MediaError> {
            match self.camera_error.lock().unwrap().take() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        fn set_participant_volume(
            &self,
            _identity: String,
            _percent: u32,
        ) -> Result<(), MediaError> {
            Ok(())
        }

        fn set_screen_share_volume(
            &self,
            _identity: String,
            _percent: u32,
        ) -> Result<(), MediaError> {
            Ok(())
        }

        async fn diagnostics(&self) -> Option<MediaDiagnostics> {
            self.diagnostics.lock().unwrap().clone()
        }

        async fn play_soundboard(
            &self,
            sound_id: String,
            bytes: Vec<u8>,
        ) -> Result<(), MediaError> {
            self.plays.lock().unwrap().push((sound_id, bytes.len()));
            match self.play_error.lock().unwrap().take() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        fn stop_soundboard(&self) -> Result<(), MediaError> {
            *self.stops.lock().unwrap() += 1;
            Err(MediaError::Failed {
                reason: "a stop's failure is only logged".into(),
            })
        }

        fn plays_sound_events(&self) -> bool {
            true
        }

        async fn play_sound_event(
            &self,
            _play_id: String,
            _identity: String,
            _file_id: String,
            bytes: Vec<u8>,
            _start_within_ms: u64,
        ) -> Result<Option<u32>, MediaError> {
            Ok(Some(bytes.len() as u32))
        }

        fn stop_sound_event(&self, _play_id: String) -> Result<(), MediaError> {
            Ok(())
        }

        fn set_soundboard_volume(&self, _percent: u32) -> Result<(), MediaError> {
            Ok(())
        }

        fn set_soundboard_muted(&self, _identity: String, _muted: bool) -> Result<(), MediaError> {
            Ok(())
        }

        fn can_send_soundboard_track(&self) -> bool {
            true
        }
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn now_ms(&self) -> u64 {
            1_000_000
        }
    }

    struct NoEvents;

    impl EventSink for NoEvents {
        fn on_event(&self, _event: CoreEvent) {}
    }

    #[async_trait]
    impl Realtime for FakeRealtime {
        fn connect(&self) {}
        fn disconnect(&self) {}
        fn restart_transport(&self) {}
        fn suspend(&self) {}
        fn resume(&self, _refresh: bool) {}
        fn set_idle(&self, _idle: bool) {}
        async fn emit(
            &self,
            _event: String,
            _payload: serde_json::Value,
        ) -> Result<(), RealtimeError> {
            Ok(())
        }
        async fn emit_with_ack(
            &self,
            _event: String,
            _payload: serde_json::Value,
            _wait_ms: u64,
        ) -> Result<Vec<serde_json::Value>, RealtimeError> {
            Ok(Vec::new())
        }
    }

    struct FakeRealtime;

    /// Only what signing in, joining a channel call and reading its presence touch; everything
    /// else is a default the call never reaches.
    #[derive(Default)]
    struct FakeBackend {
        /// The roster the channel-presence read answers with.
        presence: Mutex<Vec<wire::ChannelVoicePresenceUserDto>>,
        /// Every channel whose presence core asked to leave, in order.
        leaves: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl SessionBackend for FakeBackend {
        fn set_server_url(&self, _server_url: String) {}

        async fn auth_controller_login(
            &self,
            body: wire::LoginRequestDto,
        ) -> BackendResult<wire::LoginResponseDto> {
            assert_eq!(body.username, "me");
            Ok(serde_json::from_value(json!({ "accessToken": "access-token" })).unwrap())
        }

        async fn auth_controller_refresh(
            &self,
            _body: wire::RefreshRequestDto,
        ) -> BackendResult<wire::LoginResponseDto> {
            unreachable!("a password sign-in doesn't refresh")
        }

        async fn auth_controller_logout(
            &self,
            _body: wire::LogoutRequestDto,
        ) -> BackendResult<wire::LogoutResponseDto> {
            unreachable!("the test never signs out")
        }

        async fn user_controller_get_profile(&self) -> BackendResult<wire::UserEntity> {
            Ok(
                serde_json::from_value(json!({ "id": "me", "username": "me", "role": "USER" }))
                    .unwrap(),
            )
        }

        async fn user_controller_get_user_by_id(
            &self,
            id: String,
        ) -> BackendResult<wire::UserEntity> {
            Ok(
                serde_json::from_value(json!({ "id": id, "username": id, "role": "USER" }))
                    .unwrap(),
            )
        }
    }

    #[async_trait]
    impl CommunitiesBackend for FakeBackend {
        async fn community_controller_find_all_mine(
            &self,
        ) -> BackendResult<Vec<wire::CommunityResponseDto>> {
            Ok(Vec::new())
        }
        async fn channels_controller_find_all_for_community(
            &self,
            _community_id: String,
        ) -> BackendResult<Vec<wire::ChannelDto>> {
            Ok(Vec::new())
        }
        async fn channel_permissions_controller_get_my_community_channel_permissions(
            &self,
            _community_id: String,
        ) -> BackendResult<wire::CommunityChannelCapabilitiesDto> {
            unreachable!("the test never reads channel permissions")
        }
        async fn read_receipts_controller_get_unread_counts(
            &self,
        ) -> BackendResult<Vec<wire::UnreadCountDto>> {
            Ok(Vec::new())
        }
        async fn membership_controller_find_all_for_community(
            &self,
            _community_id: String,
            _limit: Option<i64>,
            _continuation_token: Option<String>,
        ) -> BackendResult<wire::PaginatedMembershipsResponseDto> {
            unreachable!("the test never lists members")
        }
        async fn membership_controller_find_viewers_for_channel(
            &self,
            _channel_id: String,
            _limit: Option<i64>,
            _continuation_token: Option<String>,
        ) -> BackendResult<wire::PaginatedMembershipsResponseDto> {
            unreachable!("the test never lists members")
        }
        async fn presence_controller_get_bulk_presence(
            &self,
        ) -> BackendResult<wire::BulkPresenceResponseDto> {
            unreachable!("the test never reads bulk presence")
        }
        async fn notifications_controller_get_unread_count(
            &self,
        ) -> BackendResult<wire::UnreadCountResponseDto> {
            Ok(serde_json::from_value(json!({ "count": 0 })).unwrap())
        }
        async fn membership_controller_search_community_members(
            &self,
            _community_id: String,
            _query: String,
            _limit: Option<i64>,
        ) -> BackendResult<Vec<wire::MembershipResponseDto>> {
            unreachable!("the test never searches members")
        }
        async fn channels_controller_get_mentionable_channels(
            &self,
            _community_id: String,
        ) -> BackendResult<Vec<wire::ChannelDto>> {
            unreachable!("the test never reads mentionable channels")
        }
        async fn custom_emoji_controller_list_community_emojis(
            &self,
            _community_id: String,
        ) -> BackendResult<Vec<wire::CustomEmojiDto>> {
            unreachable!("the test never reads emojis")
        }
    }

    #[async_trait]
    impl MessagesBackend for FakeBackend {
        async fn messages_controller_find_all_for_channel(
            &self,
            _channel_id: String,
            _continuation_token: Option<String>,
            _direction: Option<MessagePageDirection>,
            _limit: Option<i64>,
        ) -> BackendResult<wire::PaginatedMessagesResponseDto> {
            unreachable!("the test never reads messages")
        }
        async fn messages_controller_find_around_for_channel(
            &self,
            _channel_id: String,
            _message_id: String,
            _limit: Option<i64>,
        ) -> BackendResult<wire::AnchoredMessagesResponseDto> {
            unreachable!("the test never reads messages")
        }
        async fn messages_controller_find_around_for_group(
            &self,
            _group_id: String,
            _message_id: String,
            _limit: Option<i64>,
        ) -> BackendResult<wire::AnchoredMessagesResponseDto> {
            unreachable!("the test never reads messages")
        }
        async fn messages_controller_find_all_for_group(
            &self,
            _group_id: String,
            _continuation_token: Option<String>,
            _direction: Option<MessagePageDirection>,
            _limit: Option<i64>,
        ) -> BackendResult<wire::PaginatedMessagesResponseDto> {
            unreachable!("the test never reads messages")
        }
        async fn threads_controller_get_replies(
            &self,
            _parent_message_id: String,
            _continuation_token: Option<String>,
            _limit: Option<i64>,
        ) -> BackendResult<wire::ThreadRepliesResponseDto> {
            unreachable!("the test never reads a thread")
        }
        async fn messages_controller_create(
            &self,
            _body: wire::CreateMessageDto,
        ) -> BackendResult<wire::MessageDto> {
            unreachable!("the test never sends")
        }
        async fn messages_controller_create_direct_message(
            &self,
            _body: wire::CreateMessageDto,
        ) -> BackendResult<wire::MessageDto> {
            unreachable!("the test never sends")
        }
        async fn messages_controller_add_reaction(
            &self,
            _body: wire::AddReactionDto,
        ) -> BackendResult<wire::MessageReactionsDto> {
            unreachable!("the test never reacts")
        }
        async fn messages_controller_remove_reaction(
            &self,
            _body: wire::RemoveReactionDto,
        ) -> BackendResult<wire::MessageReactionsDto> {
            unreachable!("the test never reacts")
        }
        async fn read_receipts_controller_mark_as_read(
            &self,
            _body: wire::MarkAsReadDto,
        ) -> BackendResult<wire::ReadReceiptDto> {
            unreachable!("the test never marks read")
        }
    }

    #[async_trait]
    impl VoiceBackend for FakeBackend {
        async fn livekit_controller_get_connection_info(
            &self,
        ) -> BackendResult<wire::ConnectionInfoResponseDto> {
            Ok(serde_json::from_value(json!({ "url": "wss://livekit.test" })).unwrap())
        }

        async fn livekit_controller_generate_token(
            &self,
            body: wire::CreateTokenDto,
        ) -> BackendResult<wire::TokenResponseDto> {
            Ok(serde_json::from_value(json!({
                "token": "token-1",
                "identity": body.identity,
                "roomId": body.room_id,
            }))
            .unwrap())
        }

        async fn voice_presence_controller_get_channel_presence(
            &self,
            channel_id: String,
        ) -> BackendResult<wire::ChannelVoicePresenceResponseDto> {
            let users = self.presence.lock().unwrap().clone();
            Ok(wire::ChannelVoicePresenceResponseDto {
                channel_id,
                count: users.len() as i64,
                users,
            })
        }

        async fn voice_presence_controller_join_presence(
            &self,
            channel_id: String,
        ) -> BackendResult<wire::RefreshPresenceResponseDto> {
            Ok(serde_json::from_value(json!({
                "channelId": channel_id,
                "message": "ok",
                "success": true,
            }))
            .unwrap())
        }

        async fn voice_presence_controller_refresh_presence(
            &self,
            _channel_id: String,
        ) -> BackendResult<wire::RefreshPresenceResponseDto> {
            unreachable!("the test never refreshes presence")
        }

        async fn voice_presence_controller_leave_presence(
            &self,
            channel_id: String,
        ) -> BackendResult<wire::RefreshPresenceResponseDto> {
            self.leaves.lock().unwrap().push(channel_id.clone());
            Ok(serde_json::from_value(json!({
                "channelId": channel_id,
                "message": "ok",
                "success": true,
            }))
            .unwrap())
        }

        async fn voice_presence_controller_update_deafen_state(
            &self,
            _channel_id: String,
            _body: wire::UpdateDeafenStateDto,
        ) -> BackendResult<wire::RefreshPresenceResponseDto> {
            unreachable!("the test never deafens through the server")
        }
    }

    #[async_trait]
    impl FilesBackend for FakeBackend {
        async fn file_controller_get_file(&self, _id: String) -> BackendResult<Vec<u8>> {
            unreachable!("the test never reads a file")
        }
        async fn file_controller_get_file_thumbnail(&self, _id: String) -> BackendResult<Vec<u8>> {
            unreachable!("the test never reads a thumbnail")
        }
    }

    // Every other area is wholly defaulted by core: nothing here can reach it.
    impl AccountBackend for FakeBackend {}
    impl AdminContentBackend for FakeBackend {}
    impl AdminStorageBackend for FakeBackend {}
    impl AdminUsersBackend for FakeBackend {}
    impl CommunityAdminBackend for FakeBackend {}
    impl DmsBackend for FakeBackend {}
    impl E2eeBackend for FakeBackend {}
    impl GifsBackend for FakeBackend {}
    impl InstanceAdminBackend for FakeBackend {}
    impl InstanceRolesBackend for FakeBackend {}
    impl ModerationBackend for FakeBackend {}
    impl NotifyBackend for FakeBackend {}
    impl OnboardingBackend for FakeBackend {}
    impl ReplayBackend for FakeBackend {}
    impl RolesBackend for FakeBackend {}
    impl SearchBackend for FakeBackend {}
    impl SocialBackend for FakeBackend {}
    impl SoundboardBackend for FakeBackend {}
    impl ThreadsBackend for FakeBackend {}

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    /// A core with the host as its media engine, through the adapter, and the backend it reads
    /// presence through.
    fn core_over_with(host: Arc<RecordingHost>, backend: Arc<FakeBackend>) -> SemaphoreCore {
        let media: Arc<dyn MediaEngine> = Arc::new(ForeignMedia::new(host));
        let core = Core::with_services(
            Arc::new(FixedClock),
            Arc::new(NoEvents),
            Services {
                backend,
                realtime: Arc::new(FakeRealtime),
                media: Some(media),
            },
        );
        SemaphoreCore {
            core,
            runtime: None,
        }
    }

    fn core_over(host: Arc<RecordingHost>) -> SemaphoreCore {
        core_over_with(host, Arc::new(FakeBackend::default()))
    }

    fn participant(identity: &str) -> MediaParticipant {
        MediaParticipant {
            identity: identity.into(),
            name: identity.into(),
            speaking: true,
            quality: ConnectionQuality::Good,
            camera: Some(VideoTrackView {
                track_sid: "cam".into(),
                width: 640,
                height: 360,
            }),
            ..MediaParticipant::default()
        }
    }

    fn connected(participants: Vec<MediaParticipant>) -> MediaReport {
        MediaReport {
            status: MediaStatus::Connected,
            muted: false,
            deafened: false,
            room_muted: false,
            participants,
            local: MediaLocal {
                camera_on: true,
                may_speak: true,
                ..MediaLocal::default()
            },
        }
    }

    #[test]
    fn media_adapter_forwards_connect_and_reports() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost::default());
            let core = core_over(host.clone());
            core.sign_in("http://server".into(), "me".into(), "pw".into())
                .await
                .unwrap();
            core.join_voice("chan".into()).await.unwrap();

            // Core's join handed the engine the address, the token and the call's number, and the
            // mute state the call started with.
            let connects = host.connects.lock().unwrap().clone();
            assert_eq!(
                connects,
                vec![("wss://livekit.test".to_owned(), "token-1".to_owned(), 1)]
            );
            assert_eq!(
                *host.told.lock().unwrap(),
                ["start 1 muted=false deafened=false room_muted=false"]
            );

            // The engine's report shows in the view a UI reads.
            let mut report = connected(vec![participant("me")]);
            report.local.may_camera = true;
            report.local.screen_tracks = Some(ShareTracks {
                video_sid: "share-video".into(),
                audio_sid: None,
            });
            core.ingest_media_report(1, report);
            let voice = core.voice();
            assert_eq!(voice.status, VoiceStatus::Connected);
            assert_eq!(voice.participants.len(), 1);
            let me = &voice.participants[0];
            assert_eq!(me.identity, "me");
            assert!(me.speaking);
            assert_eq!(me.user.username, "me");
            assert_eq!(me.quality, ConnectionQuality::Good);
            assert_eq!(
                me.camera.as_ref().map(|track| track.track_sid.as_str()),
                Some("cam")
            );
            assert!(voice.local.may_camera);
            assert_eq!(
                voice
                    .local
                    .screen_tracks
                    .as_ref()
                    .map(|tracks| tracks.video_sid.as_str()),
                Some("share-video")
            );
        });
    }

    /// A retry of a call the room muted says so to the host, apart from the user's own mute.
    #[test]
    fn a_retry_after_a_room_mute_reaches_the_host_as_the_rooms() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost::default());
            let core = core_over(host.clone());
            core.sign_in("http://server".into(), "me".into(), "pw".into())
                .await
                .unwrap();
            core.join_voice("chan".into()).await.unwrap();
            let muted = MediaReport {
                muted: true,
                room_muted: true,
                ..connected(vec![participant("me")])
            };
            core.ingest_media_report(1, muted.clone());
            core.ingest_media_report(
                1,
                MediaReport {
                    status: MediaStatus::Disconnected { reason: None },
                    ..muted
                },
            );
            let options = core.voice().ended.expect("offers Retry").options;
            host.told.lock().unwrap().clear();

            core.join_voice_with("chan".into(), options).await.unwrap();

            assert_eq!(
                *host.told.lock().unwrap(),
                ["start 2 muted=false deafened=false room_muted=true"]
            );
        });
    }

    #[test]
    fn the_network_coming_and_going_reaches_the_host() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost::default());
            let core = core_over(host.clone());
            core.network_changed(NetworkState::Unavailable);
            core.network_changed(NetworkState::Available);
            assert_eq!(
                *host.told.lock().unwrap(),
                ["network false", "network true"]
            );
        });
    }

    #[test]
    fn a_room_mute_reaches_the_host() {
        let host = Arc::new(RecordingHost::default());
        ForeignMedia::new(host.clone()).set_room_muted();
        assert_eq!(*host.told.lock().unwrap(), ["room muted"]);
    }

    /// Watch and Stop watching reach the host's engine through core, in order.
    #[test]
    fn watched_streams_reach_the_host() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost::default());
            let core = core_over(host.clone());
            core.sign_in("http://server".into(), "me".into(), "pw".into())
                .await
                .unwrap();
            core.join_voice("chan".into()).await.unwrap();
            let bob = WatchedStream {
                identity: "bob".into(),
                kind: semaphore_core::model::WatchKind::Screen,
            };
            core.set_watched_streams(vec![bob.clone()]);
            core.set_watched_streams(Vec::new());
            assert_eq!(*host.watched.lock().unwrap(), vec![vec![bob], Vec::new()]);
        });
    }

    #[test]
    fn diagnostics_come_from_the_host() {
        runtime().block_on(async {
            let measured = MediaDiagnostics {
                candidate_types: vec!["relay".into()],
                rtt_ms: Some(42),
                ..MediaDiagnostics::default()
            };
            let host = Arc::new(RecordingHost {
                diagnostics: Mutex::new(Some(measured.clone())),
                ..RecordingHost::default()
            });
            assert_eq!(ForeignMedia::new(host).diagnostics().await, Some(measured));
            let silent = ForeignMedia::new(Arc::new(RecordingHost::default()));
            assert_eq!(silent.diagnostics().await, None);
        });
    }

    #[test]
    fn the_soundboard_goes_to_the_host() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost::default());
            let media = ForeignMedia::new(host.clone());
            assert_eq!(media.play_soundboard("s1".into(), vec![0; 7]).await, Ok(()));
            media.stop_soundboard();
            assert_eq!(*host.plays.lock().unwrap(), vec![("s1".to_string(), 7)]);
            assert_eq!(*host.stops.lock().unwrap(), 1);

            let refusing = Arc::new(RecordingHost {
                play_error: Mutex::new(Some(MediaError::Failed {
                    reason: "the call refused the soundboard".into(),
                })),
                ..RecordingHost::default()
            });
            assert_eq!(
                ForeignMedia::new(refusing)
                    .play_soundboard("s1".into(), vec![1])
                    .await,
                Err(CoreError::Failed {
                    message: "the call refused the soundboard".into()
                })
            );
        });
    }

    #[test]
    fn the_report_says_which_sound_plays() {
        let mut report = MediaReport {
            status: MediaStatus::Connected,
            muted: false,
            deafened: false,
            room_muted: false,
            participants: vec![],
            local: MediaLocal {
                may_speak: true,
                ..MediaLocal::default()
            },
        };
        assert_eq!(report.clone().into_voice_view().local.soundboard, None);
        report.local.soundboard = Some("s1".into());
        assert_eq!(
            report.into_voice_view().local.soundboard,
            Some("s1".to_string())
        );
    }

    #[test]
    fn foreign_error_maps_to_core_error() {
        runtime().block_on(async {
            let failing = Arc::new(RecordingHost {
                connect_error: Mutex::new(Some(MediaError::Failed {
                    reason: "no room".into(),
                })),
                ..RecordingHost::default()
            });
            let media = ForeignMedia::new(failing);
            assert_eq!(
                media.connect("url".into(), "token".into(), 1).await,
                Err(CoreError::Failed {
                    message: "no room".into()
                })
            );

            let refusing = Arc::new(RecordingHost {
                camera_error: Mutex::new(Some(MediaError::Unavailable {
                    what: "camera".into(),
                })),
                ..RecordingHost::default()
            });
            let media = ForeignMedia::new(refusing);
            assert_eq!(
                media.set_camera(true).await,
                Err(CoreError::Unavailable {
                    what: "camera".into()
                })
            );
        });
    }

    #[test]
    fn stale_call_report_ignored() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost::default());
            let core = core_over(host);
            core.sign_in("http://server".into(), "me".into(), "pw".into())
                .await
                .unwrap();
            core.join_voice("chan".into()).await.unwrap();

            // Calls 0 and 2 are some other call's: this one is 1.
            let mut stale = connected(vec![participant("me")]);
            stale.muted = true;
            core.ingest_media_report(0, stale.clone());
            core.ingest_media_report(2, stale);

            let voice = core.voice();
            assert_eq!(voice.status, VoiceStatus::Connected);
            assert!(!voice.muted);
            assert!(voice.participants.is_empty());
        });
    }

    /// Signed in and in channel `chan`, as call 1.
    async fn in_call(host: Arc<RecordingHost>, backend: Arc<FakeBackend>) -> SemaphoreCore {
        let core = core_over_with(host, backend);
        core.sign_in("http://server".into(), "me".into(), "pw".into())
            .await
            .unwrap();
        core.join_voice("chan".into()).await.unwrap();
        core
    }

    /// The engine's first entry is us, and it says so. With no presence read there is no other
    /// list, so `voice()` shows exactly the engine's.
    #[test]
    fn the_reports_self_entry_is_marked_self() {
        runtime().block_on(async {
            let core = in_call(
                Arc::new(RecordingHost::default()),
                Arc::new(FakeBackend::default()),
            )
            .await;
            core.ingest_media_report(
                1,
                connected(vec![MediaParticipant {
                    is_self: true,
                    server_muted: true,
                    ..participant("me")
                }]),
            );

            let voice = core.voice();
            assert_eq!(voice.participants.len(), 1);
            assert!(voice.participants[0].is_self);
            assert!(voice.participants[0].server_muted);
        });
    }

    /// Core's `LocalShare` for the screen's audio: a failure first, with the screen still on, then
    /// what's published. The desktop engine reports it this way too.
    #[test]
    fn screen_audio_maps_a_failure_before_what_is_on() {
        let cases = [
            (false, None, LocalShare::Off),
            (true, None, LocalShare::On),
            (
                true,
                Some("the call refused the screen's audio"),
                LocalShare::Failed {
                    message: "the call refused the screen's audio".into(),
                },
            ),
            (
                false,
                Some("the system muted it"),
                LocalShare::Failed {
                    message: "the system muted it".into(),
                },
            ),
        ];
        for (on, error, expected) in cases {
            let mut report = connected(Vec::new());
            report.local.screen_audio_on = on;
            report.local.screen_audio_error = error.map(str::to_owned);
            assert_eq!(report.into_voice_view().local.screen_audio, expected);
        }
    }

    /// A rejoin and then the call's own end reach the view: the attempt counting up, and the reason
    /// once the room is gone.
    #[test]
    fn reconnecting_and_a_kick_show_in_the_view() {
        runtime().block_on(async {
            let core = in_call(
                Arc::new(RecordingHost::default()),
                Arc::new(FakeBackend::default()),
            )
            .await;
            core.ingest_media_report(1, connected(Vec::new()));
            core.ingest_media_report(
                1,
                MediaReport {
                    status: MediaStatus::Reconnecting { attempt: 3 },
                    ..connected(Vec::new())
                },
            );

            let voice = core.voice();
            assert_eq!(voice.status, VoiceStatus::Reconnecting);
            assert_eq!(voice.reconnect_attempt, Some(3));

            core.ingest_media_report(
                1,
                MediaReport {
                    status: MediaStatus::Disconnected {
                        reason: Some("kicked".into()),
                    },
                    ..connected(Vec::new())
                },
            );

            let voice = core.voice();
            assert_eq!(voice.status, VoiceStatus::Disconnected);
            assert_eq!(voice.room, None);
            assert_eq!(
                voice
                    .ended
                    .as_ref()
                    .and_then(|ended| ended.error.as_deref()),
                Some("kicked")
            );
        });
    }

    /// Core's setters can't fail, so a host whose `disconnect` errors is logged and swallowed: the
    /// leave still reaches the server.
    #[test]
    fn a_disconnect_that_fails_still_leaves_the_call() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost {
                disconnect_error: Mutex::new(Some(MediaError::Failed {
                    reason: "the room is already gone".into(),
                })),
                ..RecordingHost::default()
            });
            let backend = Arc::new(FakeBackend::default());
            let core = in_call(host, backend.clone()).await;

            core.leave_voice().await.unwrap();
            assert_eq!(*backend.leaves.lock().unwrap(), ["chan"]);
            assert_eq!(core.voice().room, None);
        });
    }

    /// Core's `MediaStatus::Connecting` contract: a `Disconnected` while joining fails the join with
    /// its reason, even though `connect` itself returned Ok. Core remembers it
    /// (`call_ended_early`) and `join_voice` returns it once the connect is back.
    #[test]
    fn a_call_that_ends_inside_connect_fails_the_join() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost {
                early_report: Mutex::new(Some(MediaReport {
                    status: MediaStatus::Disconnected {
                        reason: Some("kicked".into()),
                    },
                    muted: false,
                    deafened: false,
                    room_muted: false,
                    participants: Vec::new(),
                    local: MediaLocal::default(),
                })),
                ..RecordingHost::default()
            });
            let core = Arc::new(core_over(host.clone()));
            *host.core.lock().unwrap() = Some(Arc::downgrade(&core));
            core.sign_in("http://server".into(), "me".into(), "pw".into())
                .await
                .unwrap();

            assert_eq!(
                core.join_voice("chan".into()).await,
                Err(CoreError::Failed {
                    message: "kicked".into()
                })
            );
            let voice = core.voice();
            assert_eq!(voice.room, None);
            assert_eq!(voice.error.as_deref(), Some("kicked"));
        });
    }

    /// Presence names the people in the call; the engine's own name for the same identity doesn't
    /// replace it.
    #[test]
    fn presence_names_win_over_the_engines() {
        runtime().block_on(async {
            let backend = Arc::new(FakeBackend::default());
            *backend.presence.lock().unwrap() = vec![
                serde_json::from_value(json!({
                    "id": "me",
                    "username": "me",
                    "displayName": "Me Myself",
                    "avatarUrl": null,
                    "joinedAt": "2026-09-22T18:00:00.000Z",
                    "isDeafened": false,
                    "isServerMuted": false,
                }))
                .unwrap(),
            ];
            let core = in_call(Arc::new(RecordingHost::default()), backend).await;
            // Presence is the driver's to read; a host runs it, so run it here.
            core.core.run_until_idle().await;

            core.ingest_media_report(
                1,
                connected(vec![MediaParticipant {
                    name: "the engine's name".into(),
                    ..participant("me")
                }]),
            );

            let voice = core.voice();
            assert_eq!(voice.participants.len(), 1);
            let me = &voice.participants[0];
            assert_eq!(me.user.username, "me");
            assert_eq!(me.user.display_name.as_deref(), Some("Me Myself"));
        });
    }
}

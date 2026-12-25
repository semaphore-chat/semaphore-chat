//! The voice session: join, leave, mic, mute, deafen, per-person volume (the mic's and the screen
//! share's), devices, speaking, video demand, and rejoining when the SDK gives up.
//!
//! **Why an app-level rejoin.** The SDK retries a dead connection for about 60 s and then emits
//! `Disconnected` and stops. T7 proved that a longer outage (a laptop lid, a train) otherwise ends
//! the call silently, so this crate treats any disconnect it didn't ask for as "try again".
//! Only a kick, a deleted room or a second session for the same user end the call, as on the web.
//!
//! **What starts a rejoin:** the SDK's `Disconnected`, or the SDK stuck in `Reconnecting` for
//! `RejoinPolicy::stuck_after` (75 s: its own 60 s budget is checked only between attempts). A
//! rejoin fetches a fresh token each attempt, waits while the host says the network is down
//! (`connectivity_changed`, spending no attempts), tries at once when it comes back or the machine
//! wakes, and gives up after `max_attempts` (about 4 minutes, as the web). Proof against a real
//! server that is frozen or restarted mid-call: `proof/test-blip.sh`.

use crate::audio::apm::{Apm, AudioProcessing};
use crate::audio::cpal_io::CpalIo;
use crate::audio::mixer::{AudioSource, MAX_VOLUME_PERCENT, Mixer, MixerInput};
use crate::audio::system::{
    CaptureScope, STEREO_FRAME_SAMPLES, SYSTEM_AUDIO_CHANNELS, StereoChunker, SystemAudioCapture,
};
use crate::audio::vad::{SpeakingIndicator, VadGate, VoiceLevel};
use crate::audio::{
    AudioDevices, AudioIo, AudioStream, Chunker, ErrorCallback, FRAME_SAMPLES, SAMPLE_RATE,
};
use crate::camera_test::{CAMERA_IN_USE, CameraTestSetup, CameraTestShared};
use crate::diagnostics::{self, Totals};
use crate::input_test::TestShared;
use crate::soundboard::{self, SoundCache, SoundDecoder};
use crate::video::local::{
    Capturing, FramePipeline, VideoCaptureSource, VideoSources, may_publish,
};
use crate::video::platform::{PlatformVideoSources, uses_portal};
use crate::video::publish::{
    self, ScreenSharePublish, ShareCodecChoice, ShareCodecInputs, ShareResolution,
    camera_publish_options, fit_capture,
};
use crate::video::{TrackCounters, TrackVideoStats, VideoDemand, layer_for, pump_frames};
use crate::{ShownAt, VideoSink};
use async_trait::async_trait;
use futures_util::StreamExt;
use livekit::options::{AudioEncoding, TrackPublishOptions};
use livekit::participant::ConnectionQuality;
use livekit::prelude::*;
use livekit::rtc_engine::lk_runtime::LkRuntime;
use livekit::track::{
    LocalAudioTrack, LocalTrack, LocalVideoTrack, RemoteAudioTrack, RemoteTrack, TrackDimension,
    TrackSource, VideoQuality,
};
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_source::{AudioSourceOptions, RtcAudioSource};
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use livekit::webrtc::video_source::RtcVideoSource;
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::{DisconnectReason, Room, RoomEvent, RoomOptions};
use livekit_protocol::TrackSource as ProtoSource;
use semaphore_core::CoreError;
pub use semaphore_core::model::ConnectionQuality as ConnectionQualityView;
use semaphore_core::model::{
    CAMERA_NOT_ALLOWED, LocalMediaView, LocalShare, MediaDiagnostics, ParticipantView,
    SCREEN_NOT_ALLOWED, ScreenShareRequest, ShareTracks, ShareVideoCodec, ShareVideoFormat,
    ShareVp8Reason, UserView, VideoTrackView, ViewKey, VoiceStatus, VoiceView, WatchedStream,
};
use semaphore_core::platform::{CoreEvent, EventSink, MediaEngine, MicStart, ScreenShareStarted};
use semaphore_core::reception::{Reception, RemoteSource, RemoteTrackInfo, reception};
use std::borrow::Cow;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, TryLockError, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

/// Why a camera or screen didn't start: a failure, or the user closing the system's picker.
#[derive(Debug)]
enum StartError {
    Failed(String),
    Cancelled,
}

impl From<String> for StartError {
    fn from(message: String) -> Self {
        StartError::Failed(message)
    }
}

impl From<&str> for StartError {
    fn from(message: &str) -> Self {
        StartError::Failed(message.to_owned())
    }
}

impl From<crate::video::local::Ended> for StartError {
    fn from(ended: crate::video::local::Ended) -> Self {
        match ended {
            crate::video::local::Ended::Cancelled => StartError::Cancelled,
            crate::video::local::Ended::Lost(why) => StartError::Failed(why),
        }
    }
}

impl From<StartError> for String {
    fn from(error: StartError) -> Self {
        match error {
            StartError::Failed(message) => message,
            StartError::Cancelled => crate::video::local::Ended::Cancelled.to_string(),
        }
    }
}

/// A share's start, as core takes it: a cancelled picker is `Cancelled`, typed, not a failure.
fn share_start_error(error: StartError) -> CoreError {
    match error {
        StartError::Cancelled => CoreError::Cancelled {
            what: "screen share".into(),
        },
        StartError::Failed(message) => failed(message),
    }
}

fn failed(message: impl ToString) -> CoreError {
    CoreError::Failed {
        message: message.to_string(),
    }
}

/// The runtime the SDK and our call tasks run on, started by the first thing that needs it (a join,
/// a camera, a soundboard sound, a share). A session that never calls doesn't pay for its four
/// threads. Setters that only matter inside a call ([`MediaRuntime::enter_started`]) and the ones
/// with nothing to stop outside one ([`MediaRuntime::started`]) don't start it.
struct MediaRuntime {
    handle: OnceLock<tokio::runtime::Handle>,
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
}

impl MediaRuntime {
    fn new() -> Self {
        Self {
            handle: OnceLock::new(),
            runtime: Mutex::new(None),
        }
    }

    /// The runtime's handle, starting it if it hasn't.
    fn handle(&self) -> &tokio::runtime::Handle {
        self.handle.get_or_init(|| {
            // The SDK spawns on the ambient tokio runtime from its callbacks, and GPUI doesn't run
            // one.
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .thread_name("semaphore-media")
                .enable_all()
                .build()
                .expect("the media runtime starts");
            let handle = runtime.handle().clone();
            *lock(&self.runtime) = Some(runtime);
            handle
        })
    }

    /// The handle if it runs, without starting it.
    fn started(&self) -> Option<&tokio::runtime::Handle> {
        self.handle.get()
    }

    /// Enters the runtime if it runs. Without one there's no room, so nothing spawns.
    fn enter_started(&self) -> Option<tokio::runtime::EnterGuard<'_>> {
        self.started().map(tokio::runtime::Handle::enter)
    }

    /// In the background, so dropping the engine from async code doesn't panic.
    fn shut_down(&self) {
        if let Some(runtime) = lock(&self.runtime).take() {
            runtime.shutdown_background();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// Whether libwebrtc's encoder list has H.264 now. Cheap; it never opens a device or loads a
/// library, and after `openh264::probe_hardware` has run it is exact.
fn h264_encodable_now() -> bool {
    LkRuntime::instance()
        .pc_factory()
        .video_encoder_codecs(VideoEncoderBackend::Auto)
        .contains(&livekit::webrtc::video_codec::VideoCodec::H264)
}

/// The web client's "Microphone quality" setting, with the same numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MicPreset {
    Standard,
    #[default]
    High,
    Music,
}

impl MicPreset {
    fn encoding(self) -> (u64, bool) {
        match self {
            Self::Standard => (48_000, true),
            Self::High => (96_000, true),
            Self::Music => (128_000, false),
        }
    }
}

fn quality_view(quality: ConnectionQuality) -> ConnectionQualityView {
    match quality {
        ConnectionQuality::Excellent => ConnectionQualityView::Excellent,
        ConnectionQuality::Good => ConnectionQualityView::Good,
        ConnectionQuality::Poor => ConnectionQualityView::Poor,
        ConnectionQuality::Lost => ConnectionQualityView::Lost,
    }
}

/// Everything a voice UI draws. `voice` is what goes to `Core::ingest_media`; the rest is for this
/// crate's rigs, and for settings that don't pass through core.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaSnapshot {
    /// Which `connect` this report belongs to: core's number for the call. Written together with
    /// `voice.status`, so it always names the call that status was produced for. Goes with `voice`
    /// to `Core::ingest_media`, so a report from an earlier call, or one core never saw begin,
    /// can't be mistaken for this one's.
    pub call: u64,
    pub voice: VoiceView,
    /// By identity. Absent until the server has said.
    pub quality: HashMap<String, ConnectionQualityView>,
    pub local_quality: ConnectionQualityView,
    /// App-level rejoins since `connect`, so 0 means the SDK handled everything.
    pub rejoins: u32,
    /// Which attempt a rejoin is on while one runs, for "Reconnecting voice (3)...".
    pub rejoin_attempt: Option<u32>,
    pub devices: AudioDevices,
    /// The mic or speakers couldn't open. The call goes on without them.
    pub audio_error: Option<String>,
    /// The last reason a rejoin failed, for "Reconnecting" to explain itself.
    pub last_error: Option<String>,
}

/// Mints a new token for a rejoin, because the one from `connect` may have expired by then. Without
/// one, the engine reuses that token, and a server that refuses it ends the call.
///
/// `CoreError::Unavailable` means there is no call to rejoin any more (core ended it, or the
/// session went): the engine stops. Any other error is passing, and the old token is tried.
pub trait TokenSource: Send + Sync {
    fn token(&self) -> Pin<Box<dyn Future<Output = Result<String, CoreError>> + Send>>;
    /// Whether the call in progress ends when its room is closed (`Core::room_close_ends_call`),
    /// rather than being rejoined.
    fn room_close_ends_call(&self) -> bool;
}

#[derive(Debug, Clone, Copy)]
pub struct RejoinPolicy {
    pub first_delay: Duration,
    pub max_delay: Duration,
    /// Failed attempts in a row before the call ends, "could not reconnect". 20 is about 4 minutes
    /// of waits (0.5, 1, 2, 4, 8, then 15 s), where the web gives up. No attempt is spent while
    /// the network is down (`connectivity_changed`), so time offline alone never ends the call.
    pub max_attempts: u32,
    /// How long the SDK may stay `Reconnecting` before the engine closes the room and rejoins with
    /// a fresh token. The SDK's own budget is 60 s, but it checks it only between attempts, so one
    /// hung attempt can hold the call there with nothing to end it. Under the server's 90 s presence
    /// TTL, because the heartbeat pauses while reconnecting.
    pub stuck_after: Duration,
}

impl Default for RejoinPolicy {
    fn default() -> Self {
        Self {
            first_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(15),
            max_attempts: 20,
            stuck_after: Duration::from_secs(75),
        }
    }
}

pub struct EngineOptions {
    pub audio_io: Arc<dyn AudioIo>,
    pub processing: AudioProcessing,
    pub mic_preset: MicPreset,
    pub rejoin: RejoinPolicy,
    pub device_poll: Duration,
    /// Cameras and screens: libwebrtc's by default, fakes in tests.
    pub video_sources: Arc<dyn VideoSources>,
    /// The system audio a screen share sends when asked to. `None`: asking for it fails, and the
    /// screen is shared without it. The app passes `semaphore_sysaudio::platform_capture()`.
    pub system_audio: Option<Arc<dyn SystemAudioCapture>>,
    /// Soundboard formats beyond the built-in WAV, Ogg Opus and WebM Opus (MP3, AAC, Vorbis). The
    /// app passes the player's decoder when it has the player feature; `None` refuses them.
    pub sound_decoder: Option<Arc<dyn SoundDecoder>>,
    /// Load Cisco's OpenH264 from `SEMAPHORE_OPENH264_PATH` when this engine starts, before its
    /// first peer connection. On by default; a test that needs the library to arrive after a call
    /// has connected turns it off.
    pub openh264_from_env: bool,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            audio_io: Arc::new(CpalIo::default()),
            processing: AudioProcessing::default(),
            mic_preset: MicPreset::default(),
            rejoin: RejoinPolicy::default(),
            device_poll: Duration::from_secs(2),
            video_sources: Arc::new(PlatformVideoSources),
            system_audio: None,
            sound_decoder: None,
            openh264_from_env: true,
        }
    }
}

struct VideoPump {
    identity: String,
    is_screen_share: bool,
    counters: Arc<TrackCounters>,
    task: JoinHandle<()>,
}

/// `LiveKitEngine::choices`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineChoices {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub camera_device: Option<String>,
    pub ptt_mode: bool,
    pub preset: MicPreset,
    pub processing: AudioProcessing,
}

/// What the user asked for. Outlives any one `Room`, so a rejoin puts it all back.
#[derive(Default)]
struct Wanted {
    muted: bool,
    /// `muted` was set by the room (a moderator's mute, or no permission to speak), not by the
    /// user. The user's own mute or unmute clears it.
    forced_mute: bool,
    /// Whether the mic was muted when deafen went on, which is what undeafening restores.
    muted_before_deafen: bool,
    deafened: bool,
    ptt_mode: bool,
    ptt_pressed: bool,
    input_device: Option<String>,
    output_device: Option<String>,
    /// The chosen mic isn't plugged in: the call is on the system default until it is back. The
    /// choice itself stays, so its return can be told from a stranger's.
    input_gone: bool,
    output_gone: bool,
    demands: HashMap<String, VideoDemand>,
    /// The streams the user watches: only those are received, besides mics and the soundboard.
    watched: Vec<WatchedStream>,
    preset: MicPreset,
    /// A camera's unique id from `cameras()`, or `None` for the first one.
    camera_device: Option<String>,
    /// Voice activity's threshold, 0..=100; 0 is no gate. Not applied in push-to-talk mode.
    vad_threshold: u8,
    /// The app's OpenH264 setting: whether Cisco's library may encode H.264 screen shares. On by
    /// default, as the settings file is.
    openh264: bool,
    /// The Video encoder setting: a stable id from `video_encoder_options()`, or `None` for
    /// Automatic. A screen share tries it first and falls back to the automatic order.
    video_encoder: Option<String>,
}

impl Wanted {
    fn mic_open(&self) -> bool {
        !self.muted && !self.deafened && (!self.ptt_mode || self.ptt_pressed)
    }

    /// The mute and deafen a call begins with, in place of what the last one left.
    fn begin(&mut self, start: MicStart) {
        self.deafened = start.deafened;
        self.muted_before_deafen = start.muted;
        self.muted = start.muted || start.deafened;
        self.forced_mute = false;
        // The user's own mute is the stronger one: the room's must not be what lifts it.
        if start.room_muted && !start.muted {
            self.force_mute();
        }
    }

    /// Muted by the room: push to talk lifts it by itself (`release_forced_mute`).
    fn force_mute(&mut self) {
        // A mute that is already the user's stays theirs: push to talk must not lift it later.
        let users = if self.deafened {
            self.muted_before_deafen
        } else {
            self.muted
        };
        if !users || self.forced_mute {
            self.forced_mute = true;
        }
        self.muted = true;
        // Undeafening mustn't bring back a mic the server shut.
        self.muted_before_deafen = true;
    }

    /// Whether a tile on screen asked for `track_sid`.
    fn shows(&self, track_sid: &str) -> bool {
        self.demands.contains_key(track_sid)
    }

    /// Where a tile shows `track_sid`: the largest size asked for, focused if any demand is.
    fn shown_at(&self, track_sid: &str) -> Option<ShownAt> {
        let mut shown: Option<ShownAt> = None;
        for demand in self.demands.values().filter(|d| d.track_sid == track_sid) {
            shown = Some(match shown {
                None => ShownAt {
                    width_px: demand.width_px,
                    height_px: demand.height_px,
                    focused: demand.focused,
                },
                Some(current) => ShownAt {
                    width_px: current.width_px.max(demand.width_px),
                    height_px: current.height_px.max(demand.height_px),
                    focused: current.focused || demand.focused,
                },
            });
        }
        shown
    }
}

/// Our own camera or screen, on its way to our preview tile. It is made and sent only while a tile
/// asks for it, as the stage does with a `VideoDemand` under our publication's sid, the same as for
/// anyone else's picture. A window that isn't drawing it (the call view closed, the window hidden)
/// costs no preview frames.
struct DemandedPreview {
    sink: Arc<dyn VideoSink>,
    engine: Weak<Inner>,
}

impl VideoSink for DemandedPreview {
    fn on_frame(&self, track_sid: &str, frame: &crate::VideoFrameRef<'_>) {
        self.sink.on_frame(track_sid, frame);
    }

    fn on_track_ended(&self, track_sid: &str) {
        self.sink.on_track_ended(track_sid);
    }

    fn wants(&self, track_sid: &str) -> bool {
        self.engine
            .upgrade()
            .is_some_and(|engine| lock(&engine.wanted).shows(track_sid))
    }

    fn shown_at(&self, track_sid: &str) -> Option<ShownAt> {
        self.engine
            .upgrade()
            .and_then(|engine| lock(&engine.wanted).shown_at(track_sid))
    }
}

/// Tests: where the engine can be made to wait ([`LiveKitEngine::hold_for_test`]).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestPoint {
    /// A join's `Room::connect` has returned.
    Connected,
    /// A room, joined or rejoined, is about to be set up.
    SetUp,
    /// A room the call is done with is about to be closed.
    Close,
    /// A rejoin is about to publish the camera or screen again.
    Republish,
    /// A camera or screen start is about to publish.
    VideoPublish,
    /// A camera or screen start has published, and is about to answer.
    VideoPublished,
    /// A share is about to publish its audio.
    ShareAudioPublish,
    /// A share's audio is published, and the engine is about to note which track it is.
    ShareAudioPublished,
    /// A play is about to publish the soundboard's track.
    SoundboardPublish,
    /// `drop_room_for_test` has closed the room, and the rejoin is about to begin.
    LostClosed,
}

/// Tests: one wait made by [`LiveKitEngine::hold_for_test`].
#[doc(hidden)]
pub struct TestHold {
    /// Sent once the engine is waiting there.
    pub entered: tokio::sync::oneshot::Receiver<()>,
    /// Sending on it, or dropping it, lets the engine go on.
    pub release: tokio::sync::oneshot::Sender<()>,
}

type PendingHold = (
    TestPoint,
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

/// Connects we gave up on that the SDK may still finish. Each joins as us, and LiveKit then throws
/// out whichever session of ours is newer (`DuplicateIdentity`), in that room only.
#[derive(Default)]
struct Abandoned {
    /// The rooms of the ones still running.
    running: Vec<String>,
    /// The rooms of the finished ones, and when each did.
    ended: Vec<(String, std::time::Instant)>,
}

impl Abandoned {
    fn finish(&mut self, room: &str, now: std::time::Instant) {
        if let Some(index) = self.running.iter().position(|running| running == room) {
            let room = self.running.swap_remove(index);
            self.ended.push((room, now));
        }
    }

    /// Whether a `DuplicateIdentity` in `room` at `now` can be our own doing: one of ours for it is
    /// still running, or finished within `FORGIVE_FOR`. A finished one answers once.
    fn forgive(&mut self, room: &str, now: std::time::Instant) -> bool {
        if self.running.iter().any(|running| running == room) {
            return true;
        }
        self.ended
            .retain(|(_, ended)| now.saturating_duration_since(*ended) <= FORGIVE_FOR);
        let ours = self.ended.iter().position(|(ended, _)| ended == room);
        if let Some(index) = ours {
            self.ended.swap_remove(index);
        }
        ours.is_some()
    }
}

/// How long after an abandoned connect ended its eviction can still be found out: a publish into
/// the room it threw us out of takes 10 s to say so.
const FORGIVE_FOR: Duration = Duration::from_secs(20);

/// The room a LiveKit token is for (its `video.room` claim). A token that can't be read stands for
/// itself, and so matches no room.
fn token_room(token: &str) -> String {
    use base64::Engine as _;
    token
        .split('.')
        .nth(1)
        .and_then(|claims| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(claims)
                .ok()
        })
        .and_then(|claims| serde_json::from_slice::<serde_json::Value>(&claims).ok())
        .and_then(|claims| claims["video"]["room"].as_str().map(str::to_owned))
        .unwrap_or_else(|| token.to_owned())
}

/// One `Room::connect`, and whether its caller stopped waiting before it finished.
#[derive(Default)]
struct Connecting {
    room: String,
    done: bool,
    given_up: bool,
}

/// Held by whoever waits for a connect; dropped early, the connect counts as abandoned.
struct Waiting<'a> {
    inner: &'a Inner,
    connecting: Arc<Mutex<Connecting>>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut connecting = lock(&self.connecting);
        if !connecting.done {
            connecting.given_up = true;
            lock(&self.inner.abandoned)
                .running
                .push(connecting.room.clone());
        }
    }
}

/// Held by the connect's own task: however it ends, a panic in the SDK included, it is no longer
/// running.
struct Running {
    inner: Arc<Inner>,
    connecting: Arc<Mutex<Connecting>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut connecting = lock(&self.connecting);
        connecting.done = true;
        if connecting.given_up {
            lock(&self.inner.abandoned).finish(&connecting.room, std::time::Instant::now());
        }
    }
}

struct Session {
    leave: watch::Sender<bool>,
    task: JoinHandle<()>,
    device_task: JoinHandle<()>,
    /// Republishes the view when our own ring flips.
    ring_task: JoinHandle<()>,
    mic_pump: JoinHandle<()>,
}

struct Inner {
    runtime: MediaRuntime,
    io: Arc<dyn AudioIo>,
    processing: Mutex<AudioProcessing>,
    apm: Mutex<Option<Arc<Apm>>>,
    rejoin_policy: RejoinPolicy,
    device_poll: Duration,
    mixer: Arc<Mixer>,
    wanted: Mutex<Wanted>,
    room: RwLock<Option<Arc<Room>>>,
    /// Bumped at every change of `room`.
    room_changes: watch::Sender<u64>,
    abandoned: Mutex<Abandoned>,
    /// What the call now joining starts with its mic as, until its join has ended the call before.
    /// Held while a setter records a press, so none is lost between here and `wanted`.
    next_call: Mutex<Option<(u64, MicStart)>>,
    /// Tests: the next connect's task panics.
    #[cfg(test)]
    panic_next_connect: AtomicBool,
    mic_source: Mutex<Option<NativeAudioSource>>,
    /// Where the mic's audio goes while a call has audio, `None` otherwise. Held while a stream
    /// is kept or dropped (never while one opens), so a device that opens late isn't kept.
    mic_tx: Mutex<Option<mpsc::Sender<Vec<i16>>>>,
    /// Held for the whole of `apply_mic_state`, so a run that read an older mute can't apply it
    /// after a newer one.
    mic_apply: Mutex<()>,
    /// Closed while muted: audio stops here, ahead of the encoder.
    mic_gate: Arc<AtomicBool>,
    /// Latency of the render side, read by the capture side as the APM's delay hint.
    render_latency: Arc<AtomicU32>,
    input_stream: Mutex<Option<AudioStream>>,
    output_stream: Mutex<Option<AudioStream>>,
    /// A stream died; the device watcher reopens it.
    input_lost: Arc<AtomicBool>,
    output_lost: Arc<AtomicBool>,
    /// Held while lost streams are reopened, so only one run opens devices at a time. Only ever
    /// tried, never waited for.
    reopening: Mutex<()>,
    /// A pick or setting changed: whoever holds `reopening` runs once more.
    reopen_asked: AtomicBool,
    /// Why each stream isn't open, while it isn't.
    input_error: Mutex<Option<String>>,
    output_error: Mutex<Option<String>>,
    audio_tasks: Mutex<HashMap<String, JoinHandle<()>>>,
    video_pumps: Mutex<HashMap<String, VideoPump>>,
    video_sink: RwLock<Option<Arc<dyn VideoSink>>>,
    /// What we last told the SFU per track, so a layer isn't re-requested on every UI frame.
    applied_quality: Mutex<HashMap<String, VideoQuality>>,
    /// Held for the whole of `apply_reception`, from reading `wanted` to the last subscribe: the
    /// UI thread (a watch, a tile) and the room's task both run it, and a run that read an older
    /// watch list must not apply it after a newer one.
    reception: Mutex<()>,
    /// Our own ring, worked out on the mic's thread from the level it already has (as the web does
    /// on its own mic): the server's speaker updates come late, and only for audio it heard loud.
    /// Read only with a voice-activity threshold or in push to talk (`ring_follows_server`).
    local_speaking: Arc<AtomicBool>,
    /// Rung by the mic's thread when `local_speaking` flips, never per frame.
    local_speaking_changed: Arc<tokio::sync::Notify>,
    /// What the ring is measured against: the voice-activity threshold as set (also in push to
    /// talk, as on the web), with `RING_PTT` set in push-to-talk mode.
    ring_config: Arc<AtomicU32>,
    snapshot: watch::Sender<MediaSnapshot>,
    event_sink: RwLock<Option<Arc<dyn EventSink>>>,
    token_source: RwLock<Option<Arc<dyn TokenSource>>>,
    /// The call in progress, once it is up. Written under `lifecycle`.
    session: Mutex<Option<Session>>,
    /// Held while a join or a leave changes which call is on. Every wait under it gives way to a
    /// newer join or a leave (`until_superseded`) or is bounded by one, so none of them queues
    /// behind a slow server. Mute, deafen and the other setters never take it.
    lifecycle: tokio::sync::Mutex<()>,
    /// The number of the latest join or leave asked for. An older one gives up.
    joins: watch::Sender<u64>,
    /// Bumped whenever a call's captures are dropped: a camera or share start from before then
    /// belongs to a call that's over.
    captures_dropped: watch::Sender<u64>,
    /// Held while a camera or screen is published or unpublished, so a stop and a rejoin's
    /// republish don't cross.
    video_publish: tokio::sync::Mutex<()>,
    /// The screen share's system audio, while it runs. Outlives a `Room`, so a rejoin republishes.
    system_audio: Mutex<Option<SystemAudioShare>>,
    /// One `settle_share_audio` at a time.
    share_audio_publish: tokio::sync::Mutex<()>,
    /// 10 ms system audio frames dropped because the publisher fell behind, since the engine began.
    system_audio_dropped: Arc<AtomicU64>,
    video_sources: Arc<dyn VideoSources>,
    system_audio_capture: Option<Arc<dyn SystemAudioCapture>>,
    camera: Mutex<Option<LocalVideo>>,
    /// Why the call took the camera or the screen away, until it is asked for again or the call
    /// ends.
    camera_lost: Mutex<Option<&'static str>>,
    screen_lost: Mutex<Option<&'static str>>,
    /// Tests: the SDK's `Reconnected` events so far.
    sdk_reconnects: AtomicU64,
    screen: Mutex<Option<LocalVideo>>,
    /// One camera or screen change at a time.
    local_ops: tokio::sync::Mutex<()>,
    /// `drop_room_for_test`: the room is treated as lost, and the engine rejoins.
    lose_room: tokio::sync::Notify,
    /// The network as the host last said (`connectivity_changed`). A rejoin waits while it's down.
    network_up: watch::Sender<bool>,
    /// The network came back or the machine woke: a rejoin waiting out its backoff tries now.
    retry_now: tokio::sync::Notify,
    next_capture: AtomicU64,
    /// Ourselves, for tasks spawned from `&self` that report back.
    me: Weak<Inner>,
    /// The voice-activity threshold the mic's callback applies now: 0 while off or in PTT mode.
    vad_threshold: Arc<AtomicU32>,
    /// Why the screen share's audio didn't start or stopped, until the next share or its end.
    screen_audio_failed: Mutex<Option<String>>,
    sound_decoder: Option<Arc<dyn SoundDecoder>>,
    sounds: Mutex<SoundCache>,
    /// This call's `soundboard` track source, made (and published) by the first play.
    soundboard_source: Mutex<Option<NativeAudioSource>>,
    soundboard: Mutex<Option<PlayingSound>>,
    /// One soundboard start at a time.
    soundboard_ops: tokio::sync::Mutex<()>,
    /// Held while making sure the room has the `soundboard` track, by a play and by a (re)join's
    /// setup alike, so it's published once.
    soundboard_publish: tokio::sync::Mutex<()>,
    /// Bumped, under the `soundboard` lock, by every stop and by leaving: a play that began
    /// before it doesn't start.
    soundboard_generation: AtomicU64,
    next_sound: AtomicU64,
    /// The soundboard sounds of events, by play id: heard here only, never published.
    event_sounds: Mutex<HashMap<String, EventSound>>,
    /// The last `diagnostics()` byte totals, for its bitrates.
    last_totals: Mutex<Option<Totals>>,
    /// The server has muted our mic's publication (`on_local_mic_mute`).
    server_muted: AtomicBool,
    /// One `reconcile_mic` at a time per room: a publish can take 10 s, and two must not both
    /// publish. Replaced when a room is set up, so a publish pending in a room we left doesn't
    /// hold the next room's.
    mic_reconcile: Mutex<Arc<tokio::sync::Mutex<()>>>,
    /// Our publications a permission change refused, for `reconcile_mic` to take down: the server
    /// has dropped them, also when the right was back before the reconcile looked.
    refused: Mutex<Vec<TrackSid>>,
    /// Tests: the next rejoin's publish of this one, the camera or the screen, fails.
    fail_republish: Mutex<Option<TrackSource>>,
    /// Tests: the next rejoin's publish of this gets no answer.
    unanswered_republish: Mutex<Option<TrackSource>>,
    /// Times the right to speak was lost: one during a mic publish means the server dropped it.
    mic_losses: AtomicU64,
    /// Mic publishes begun and under way, and publishes tests make fail (`*_for_test`).
    mic_publishes_started: AtomicU64,
    mic_publishes_in_flight: AtomicU64,
    fail_mic_publishes: AtomicU64,
    delay_mic_publish_ms: AtomicU64,
    /// Run once by the next `apply_mic_state`, between reading what is wanted and applying it.
    #[cfg(test)]
    mic_apply_pause: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// `hold_for_test`, oldest first.
    test_holds: Mutex<Vec<PendingHold>>,
    /// The settings page's mic test while it runs: a call stops it.
    input_test: Mutex<Option<std::sync::Weak<TestShared>>>,
    /// The settings page's camera test while it runs: a call sending the camera stops it.
    camera_test: Mutex<Option<std::sync::Weak<CameraTestShared>>>,
    /// `set_camera(true)` calls under way (waiting their turn or opening the camera): the camera
    /// is the call's from the moment it is asked for, before `camera` is set.
    camera_starting: AtomicUsize,
    /// What we last asked of the mic's publication: muted or not.
    mic_asked_muted: AtomicBool,
    /// LiveKit's WebRTC runtime (its `PeerConnectionFactory` and threads), as of our last room.
    /// Never a strong reference: the runtime lives exactly as long as some room's engine holds it,
    /// and must go when the call does.
    webrtc: Mutex<Weak<LkRuntime>>,
    /// Allocator trims run after a call's runtime went (`release_after`), for tests.
    allocator_trims: AtomicU64,
    /// Whether libwebrtc's encoder list had H.264 when this call's peer connection was created.
    /// It is read once per connection, so a library loaded later can't add it to this call.
    pc_had_h264: AtomicBool,
    /// The codec the 10 s outbound line last found the sender using while an H.264 screen
    /// share asked for H.264: the error is reported once per change, not every 10 s.
    screen_codec_mismatch: Mutex<Option<String>>,
    /// The share bitrate line's state (rates and how often it is written). Reset per share.
    share_bitrate_log: Mutex<diagnostics::ShareBitrateLog>,
    /// What the running screen share actually sends, as the codec choice and the first frame's
    /// top layer decided it, then as the outbound stats see it. `None` without a share.
    screen_codec: Mutex<Option<ScreenShareCodec>>,
}

/// What our screen share sends: the codec the sender settled on, why it isn't H.264 when it
/// isn't, and the top layer it encodes. Reported in `VoiceView::local`, which core turns into
/// the replay state when the H.264 encoder failed.
#[derive(Debug, Clone, Copy)]
struct ScreenShareCodec {
    codec: ShareVideoCodec,
    reason: Option<ShareVp8Reason>,
    /// The top layer after any H.264 cap, and its frame rate.
    format: Option<ShareVideoFormat>,
}

struct PlayingSound {
    id: u64,
    sound_id: String,
    task: JoinHandle<()>,
}

/// How long after publishing the `soundboard` track its first clip starts.
const SOUNDBOARD_SUBSCRIBE_WAIT: Duration = Duration::from_millis(500);

/// One event sound: asked for (`task` is `None` while it is decoded) or playing.
struct EventSound {
    ticket: u64,
    task: Option<JoinHandle<()>>,
}

/// The mixer's key for an event sound: no LiveKit sid looks like it.
fn event_input(play_id: &str) -> String {
    format!("\u{1}event:{play_id}")
}

/// The mixer's key and identity for our own soundboard: no LiveKit sid or identity looks like it.
const SOUNDBOARD_MONITOR: &str = "\u{1}soundboard";

struct SystemAudioShare {
    /// Which share this is, so a publish that fails late stops no later share.
    id: u64,
    source: NativeAudioSource,
    /// Its publication's sid in the current room, for the replay buffer.
    sid: Arc<Mutex<Option<String>>>,
    _capture: AudioStream,
    pump: JoinHandle<()>,
}

/// Our camera or screen while it runs. Outlives a `Room`, so a rejoin republishes it.
struct LocalVideo {
    /// Which capture this is, so a late "ended" from an earlier one stops nothing.
    id: u64,
    kind: TrackSource,
    source: NativeVideoSource,
    options: TrackPublishOptions,
    /// The publication's sid in the current room, for the preview and the participant view.
    sid: Arc<Mutex<Option<String>>>,
    /// The size frames are sent at (the capture's, capped for H.264 where needed) and the frame
    /// rate: what the share's top layer is, for the replay dialog.
    size: (u32, u32),
    fps: u32,
    /// A rejoin's publish of it got no answer: the SDK's own reconnect publishes it.
    unanswered: bool,
    _capture: Capturing,
}

impl LocalVideo {
    fn track_name(&self) -> &'static str {
        if self.kind == TrackSource::Screenshare {
            "screen_share"
        } else {
            "camera"
        }
    }
}

/// The largest H.264 frame the encoder a share will use takes, from the probe's caps: NVENC's
/// `NV_ENC_CAPS_WIDTH_MAX`/`HEIGHT_MAX` and VA-API's `VAConfigAttribMaxPictureWidth`/`Height`.
/// Media Foundation, Cisco's OpenH264 and macOS's VideoToolbox are 4096x2304. Automatic follows
/// the factory's own order. Nothing here probes: a share's start has run the probe already.
fn h264_encoder_max(backend: VideoEncoderBackend) -> (u32, u32) {
    /// The H.264 frame limit of the encoders that don't report one.
    const OTHER: (u32, u32) = (4096, 2304);
    #[cfg(target_os = "linux")]
    {
        use livekit::webrtc::native::{nvenc, vaapi};
        let nvenc_max = || {
            let probe = nvenc::state();
            (probe.available && probe.max_width > 0 && probe.max_height > 0)
                .then_some((probe.max_width, probe.max_height))
        };
        let vaapi_max = || {
            let probe = vaapi::state();
            (probe.available && probe.max_width > 0 && probe.max_height > 0)
                .then_some((probe.max_width, probe.max_height))
        };
        match backend {
            // NVENC's documented maximum until its probe has said otherwise.
            VideoEncoderBackend::Nvenc => return nvenc_max().unwrap_or((4096, 4096)),
            VideoEncoderBackend::Vaapi => return vaapi_max().unwrap_or(OTHER),
            VideoEncoderBackend::Auto => {
                if let Some(caps) = nvenc_max() {
                    return caps;
                }
                if let Some(caps) = vaapi_max() {
                    return caps;
                }
            }
            _ => {}
        }
    }
    let _ = backend;
    OTHER
}

/// How long a source may take to give its first frame. A system picker waits for the user.
/// `ring_config`'s push-to-talk bit, above the threshold's byte.
const RING_PTT: u32 = 1 << 8;

/// Whether our own ring is the server's speaker detection rather than our mic's level: voice
/// activity with no threshold, where any mic's noise floor is "above silence" and the level alone
/// would keep the ring lit for the whole call. The web does the same (`useSpeakingDetection`).
fn ring_follows_server(ptt_mode: bool, vad_threshold: u8) -> bool {
    !ptt_mode && vad_threshold == 0
}
/// How long `disconnect` waits for the room to close. Everything local has stopped by then.
const CLOSE_WAIT: Duration = Duration::from_secs(3);
const JOIN_ABANDONED: &str = "the call was left while joining";
/// Why the camera went off by itself, as the Android app words it.
const CAMERA_NOT_REPUBLISHED: &str = "the camera was not published again";
const SCREEN_NOT_REPUBLISHED: &str = "the screen was not published again";

const CALL_OVER: &str = "the call ended while it was starting";
const FIRST_FRAME: Duration = Duration::from_secs(10);
const FIRST_FRAME_AFTER_PICKER: Duration = Duration::from_secs(300);

pub struct LiveKitEngine {
    inner: Arc<Inner>,
}

impl Default for LiveKitEngine {
    fn default() -> Self {
        Self::new(EngineOptions::default())
    }
}

impl Drop for LiveKitEngine {
    fn drop(&mut self) {
        self.inner.runtime.shut_down();
    }
}

impl LiveKitEngine {
    pub fn new(options: EngineOptions) -> Self {
        // Before any peer connection exists, so their encoder lists include it. A no-op unless
        // SEMAPHORE_OPENH264_PATH is set, and only the first engine of a process tries.
        if options.openh264_from_env {
            crate::openh264::load_from_env();
        }
        let (snapshot, _) = watch::channel(MediaSnapshot::default());
        let wanted = Wanted {
            preset: options.mic_preset,
            openh264: true,
            ..Wanted::default()
        };
        Self {
            inner: Arc::new_cyclic(|me| Inner {
                runtime: MediaRuntime::new(),
                io: options.audio_io,
                processing: Mutex::new(options.processing),
                apm: Mutex::new(None),
                rejoin_policy: options.rejoin,
                device_poll: options.device_poll,
                mixer: Arc::new(Mixer::default()),
                wanted: Mutex::new(wanted),
                room: RwLock::new(None),
                room_changes: watch::channel(0).0,
                abandoned: Mutex::default(),
                next_call: Mutex::default(),
                #[cfg(test)]
                panic_next_connect: AtomicBool::new(false),
                mic_source: Mutex::new(None),
                mic_tx: Mutex::new(None),
                mic_apply: Mutex::default(),
                mic_gate: Arc::new(AtomicBool::new(true)),
                render_latency: Arc::new(AtomicU32::new(0)),
                input_stream: Mutex::new(None),
                output_stream: Mutex::new(None),
                input_lost: Arc::new(AtomicBool::new(false)),
                output_lost: Arc::new(AtomicBool::new(false)),
                reopening: Mutex::new(()),
                reopen_asked: AtomicBool::new(false),
                input_error: Mutex::default(),
                output_error: Mutex::default(),
                audio_tasks: Mutex::default(),
                video_pumps: Mutex::default(),
                video_sink: RwLock::new(None),
                applied_quality: Mutex::default(),
                reception: Mutex::default(),
                local_speaking: Arc::new(AtomicBool::new(false)),
                local_speaking_changed: Arc::new(tokio::sync::Notify::new()),
                ring_config: Arc::new(AtomicU32::new(0)),
                snapshot,
                event_sink: RwLock::new(None),
                token_source: RwLock::new(None),
                session: Mutex::new(None),
                lifecycle: tokio::sync::Mutex::new(()),
                joins: watch::channel(0).0,
                captures_dropped: watch::channel(0).0,
                video_publish: tokio::sync::Mutex::new(()),
                system_audio: Mutex::new(None),
                share_audio_publish: tokio::sync::Mutex::new(()),
                system_audio_dropped: Arc::new(AtomicU64::new(0)),
                video_sources: options.video_sources,
                system_audio_capture: options.system_audio,
                camera: Mutex::new(None),
                camera_lost: Mutex::new(None),
                screen_lost: Mutex::new(None),
                sdk_reconnects: AtomicU64::new(0),
                screen: Mutex::new(None),
                local_ops: tokio::sync::Mutex::new(()),
                lose_room: tokio::sync::Notify::new(),
                network_up: watch::channel(true).0,
                retry_now: tokio::sync::Notify::new(),
                next_capture: AtomicU64::new(1),
                me: me.clone(),
                vad_threshold: Arc::new(AtomicU32::new(0)),
                screen_audio_failed: Mutex::new(None),
                sound_decoder: options.sound_decoder,
                sounds: Mutex::default(),
                soundboard_source: Mutex::new(None),
                soundboard: Mutex::new(None),
                soundboard_ops: tokio::sync::Mutex::new(()),
                soundboard_publish: tokio::sync::Mutex::new(()),
                soundboard_generation: AtomicU64::new(0),
                next_sound: AtomicU64::new(1),
                event_sounds: Mutex::default(),
                last_totals: Mutex::new(None),
                server_muted: AtomicBool::new(false),
                mic_reconcile: Mutex::new(Arc::new(tokio::sync::Mutex::new(()))),
                refused: Mutex::new(Vec::new()),
                fail_republish: Mutex::new(None),
                unanswered_republish: Mutex::new(None),
                mic_losses: AtomicU64::new(0),
                mic_publishes_started: AtomicU64::new(0),
                mic_publishes_in_flight: AtomicU64::new(0),
                fail_mic_publishes: AtomicU64::new(0),
                delay_mic_publish_ms: AtomicU64::new(0),
                test_holds: Mutex::default(),
                #[cfg(test)]
                mic_apply_pause: Mutex::default(),
                input_test: Mutex::new(None),
                camera_test: Mutex::new(None),
                camera_starting: AtomicUsize::new(0),
                mic_asked_muted: AtomicBool::new(false),
                webrtc: Mutex::new(Weak::new()),
                allocator_trims: AtomicU64::new(0),
                pc_had_h264: AtomicBool::new(false),
                screen_codec_mismatch: Mutex::new(None),
                share_bitrate_log: Mutex::default(),
                screen_codec: Mutex::new(None),
            }),
        }
    }

    /// Whether LiveKit's WebRTC runtime from our last call is still alive. Never makes one.
    pub fn webrtc_alive(&self) -> bool {
        self.inner.webrtc_alive()
    }

    /// How many times the engine has trimmed the allocator after a call's WebRTC runtime went.
    /// For tests.
    #[doc(hidden)]
    pub fn allocator_trims(&self) -> u64 {
        self.inner.allocator_trims.load(Ordering::Relaxed)
    }

    /// Set this before `connect`. Frames only flow to a track that is also demanded.
    pub fn set_video_sink(&self, sink: Arc<dyn VideoSink>) {
        *self
            .inner
            .video_sink
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(sink);
    }

    /// Told `ViewChanged { Voice }` whenever `snapshot()` would read differently.
    pub fn set_event_sink(&self, sink: Arc<dyn EventSink>) {
        *self
            .inner
            .event_sink
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(sink);
    }

    pub fn set_token_source(&self, source: Arc<dyn TokenSource>) {
        *self
            .inner
            .token_source
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(source);
    }

    pub fn snapshot(&self) -> MediaSnapshot {
        self.inner.snapshot.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<MediaSnapshot> {
        self.inner.snapshot.subscribe()
    }

    /// What call `call`'s mic starts as, given just before its `connect`. It takes effect once the
    /// call it replaces has ended: until then a mute or deafen shuts that call's mic at once, and
    /// nothing opens it.
    pub fn start_with(&self, call: u64, start: MicStart) {
        *lock(&self.inner.next_call) = Some((call, start));
    }

    /// The user's mute. Unmuting is also how a lifted server mute ends here (`set_server_muted`):
    /// as on the web, the user unmutes themselves once the server lets them.
    pub fn set_muted(&self, muted: bool) {
        let _enter = self.inner.runtime.enter_started();
        if let Some((_, next)) = lock(&self.inner.next_call).as_mut() {
            next.muted = muted;
            if !muted {
                next.room_muted = false;
                return;
            }
        }
        let room = self.inner.current_room();
        // Without the right to speak an unmute changes nothing: the mic stays muted, and the lift
        // doesn't open it, as only an unmute after the lift does.
        if !muted && room.as_ref().is_some_and(|room| !mic_permitted(room)) {
            return;
        }
        let unmuting = {
            let mut wanted = lock(&self.inner.wanted);
            let unmuting = wanted.muted && !muted;
            // Deafened, the mic stays shut: this is what undeafening restores.
            if wanted.deafened {
                wanted.muted_before_deafen = muted;
                wanted.muted = true;
            } else {
                wanted.muted = muted;
            }
            wanted.forced_mute = false;
            unmuting
        };
        if unmuting {
            self.inner.server_muted.store(false, Ordering::SeqCst);
        }
        self.inner.apply_mic_state();
        self.inner.publish_snapshot();
        // A publish that failed in the background leaves nothing to unmute: try again.
        if !muted
            && let Some(room) = room
            && !has_mic_publication(&room)
        {
            self.inner.reconcile_in_background(&room);
        }
    }

    /// What core knows of a server mute (presence's `isServerMuted`), for when LiveKit's own mute
    /// event isn't seen. On, the mic is muted and stays so whatever else is set; off, it stays
    /// muted until the user unmutes, as on the web.
    pub fn set_server_muted(&self, server_muted: bool) {
        let _enter = self.inner.runtime.enter_started();
        self.inner.apply_server_mute(server_muted);
    }

    /// A call that starts with the room's mute carried over from the one before: as a moderator's
    /// mute, but one the publish lifts in push-to-talk, and presence reapplies if it still stands.
    pub fn set_room_muted(&self) {
        let _enter = self.inner.runtime.enter_started();
        if let Some((_, next)) = lock(&self.inner.next_call).as_mut() {
            next.room_muted = true;
        }
        self.inner.force_mute();
        self.inner.apply_mic_state();
        self.inner.publish_snapshot();
    }

    /// Deafening mutes the mic too, and undeafening restores what it was, like the web client.
    pub fn set_deafened(&self, deafened: bool) {
        let _enter = self.inner.runtime.enter_started();
        if let Some((_, next)) = lock(&self.inner.next_call).as_mut() {
            next.deafened = deafened;
            if !deafened {
                return;
            }
        }
        {
            let mut wanted = lock(&self.inner.wanted);
            if wanted.deafened == deafened {
                return;
            }
            wanted.deafened = deafened;
            if deafened {
                wanted.muted_before_deafen = wanted.muted;
                wanted.muted = true;
            } else {
                wanted.muted = wanted.muted_before_deafen;
            }
        }
        self.inner.mixer.set_deafened(deafened);
        self.inner.apply_mic_state();
        self.inner.send_deafen_metadata();
        self.inner.publish_snapshot();
    }

    /// With push-to-talk on, the mic only opens while `set_ptt_pressed(true)` holds. Catching the
    /// key press while the app is in the background is the platform layer's job.
    pub fn set_ptt_mode(&self, enabled: bool) {
        let _enter = self.inner.runtime.enter_started();
        let entered =
            !std::mem::replace(&mut lock(&self.inner.wanted).ptt_mode, enabled) && enabled;
        // A mute the room left on after its lift goes now: the bar's button can't unmute here.
        if entered
            && !self.inner.server_muted.load(Ordering::SeqCst)
            && self
                .inner
                .current_room()
                .is_none_or(|room| mic_permitted(&room))
        {
            self.inner.release_forced_mute();
        }
        self.inner.apply_mic_state();
        self.inner.publish_snapshot();
    }

    pub fn set_ptt_pressed(&self, pressed: bool) {
        let _enter = self.inner.runtime.enter_started();
        lock(&self.inner.wanted).ptt_pressed = pressed;
        self.inner.apply_mic_state();
        self.inner.publish_snapshot();
    }

    /// Whether the push-to-talk key is held, as the mic gate reads it.
    pub fn ptt_pressed(&self) -> bool {
        lock(&self.inner.wanted).ptt_pressed
    }

    /// Voice activity's threshold, 0 to 100 on the web's scale (`audio::vad`): below it the mic
    /// sends nothing. 0, the default, is no gate. Push-to-talk mode ignores it. Remembered across
    /// calls, and a live call follows at once.
    pub fn set_vad_threshold(&self, threshold: u8) {
        let _enter = self.inner.runtime.enter_started();
        lock(&self.inner.wanted).vad_threshold = threshold.min(100);
        self.inner.apply_mic_state();
    }

    /// 0 to 200, by identity. Survives the person's track ending, and a rejoin.
    pub fn set_participant_volume(&self, identity: &str, percent: u32) {
        self.inner
            .mixer
            .set_volume(identity, percent.min(MAX_VOLUME_PERCENT));
    }

    pub fn participant_volume(&self, identity: &str) -> u32 {
        self.inner.mixer.volume(identity)
    }

    /// 0 to 200, by identity, for the audio of their screen share only: the mic has its own.
    /// Survives the share's track ending, and a rejoin.
    pub fn set_screen_share_volume(&self, identity: &str, percent: u32) {
        self.inner
            .mixer
            .set_screen_share_volume(identity, percent.min(MAX_VOLUME_PERCENT));
    }

    pub fn screen_share_volume(&self, identity: &str) -> u32 {
        self.inner.mixer.screen_share_volume(identity)
    }

    /// Applies at the next join, like the web setting.
    pub fn set_mic_preset(&self, preset: MicPreset) {
        lock(&self.inner.wanted).preset = preset;
    }

    /// The app's OpenH264 setting: whether Cisco's library may be used to encode H.264 screen
    /// shares. Off means VP8 for a computer with no H.264 encoder of its own, even while the
    /// library stays loaded (it is unloaded only at restart).
    pub fn set_openh264(&self, on: bool) {
        lock(&self.inner.wanted).openh264 = on;
    }

    /// The Video encoder setting: which H.264 encoder a screen share tries first. `None` is
    /// Automatic. Applies to the next share; a rejoin republishes with the same choice.
    pub fn set_video_encoder(&self, choice: Option<String>) {
        lock(&self.inner.wanted).video_encoder = choice;
    }

    /// Takes effect for the mic and playout at once, without dropping the call.
    pub fn set_processing(&self, processing: AudioProcessing) {
        *lock(&self.inner.processing) = processing;
        if self.inner.input_stream_open() {
            let apm = Arc::new(Apm::new(processing));
            *lock(&self.inner.apm) = Some(apm.clone());
            self.inner.mixer.set_apm(Some(apm));
            // The mic's callback holds the module it was opened with.
            self.inner.input_lost.store(true, Ordering::Relaxed);
            self.inner.reopen_now();
        }
    }

    /// Whether this build can capture the system's audio: what decides if the share dialog offers
    /// its "Share audio" switch.
    pub fn can_share_system_audio(&self) -> bool {
        self.inner.system_audio_capture.is_some()
    }

    /// Starts capturing system audio (everything but our own call) and publishes it as the screen
    /// share's audio track, in stereo with no voice processing, as the web client does. During a
    /// call: a rejoin republishes it, and leaving or joining ends it.
    pub fn start_system_audio(&self, capture: &dyn SystemAudioCapture) -> Result<(), String> {
        self.inner.start_system_audio(capture)
    }

    pub fn system_audio_dropped_frames(&self) -> u64 {
        self.inner.system_audio_dropped.load(Ordering::Relaxed)
    }

    /// Stops the capture and unpublishes the track. Nothing is left in the OS audio graph.
    pub fn stop_system_audio(&self) {
        self.inner.stop_system_audio();
    }

    /// Tests: connects given up on that are still running.
    #[doc(hidden)]
    pub fn abandoned_connects_for_test(&self) -> usize {
        lock(&self.inner.abandoned).running.len()
    }

    /// Tests and rigs: closes the room as if the network had dropped it for good, so the engine
    /// rejoins as it would after the SDK gives up.
    #[doc(hidden)]
    pub fn drop_room_for_test(&self) {
        self.inner.lose_room.notify_one();
    }

    /// Tests: says the room is reconnecting, as the SDK's own event does.
    #[doc(hidden)]
    pub fn report_reconnecting_for_test(&self) {
        let call = self.snapshot().call;
        self.inner.set_status(call, VoiceStatus::Reconnecting, None);
    }

    /// Tests: mic publishes begun so far, and under way now.
    #[doc(hidden)]
    pub fn mic_publishes_for_test(&self) -> (u64, u64) {
        (
            self.inner.mic_publishes_started.load(Ordering::SeqCst),
            self.inner.mic_publishes_in_flight.load(Ordering::SeqCst),
        )
    }

    /// Tests: the next mic publish waits this long before it is sent (counted as under way), so
    /// a grant can change while it is in flight.
    #[doc(hidden)]
    pub fn delay_next_mic_publish_for_test(&self, ms: u64) {
        self.inner.delay_mic_publish_ms.store(ms, Ordering::SeqCst);
    }

    /// Tests: event sounds asked for or playing now.
    #[doc(hidden)]
    pub fn event_sounds_for_test(&self) -> usize {
        lock(&self.inner.event_sounds).len()
    }

    /// Tests: a mic the room took away is taken down here too, and nothing is still at it.
    #[doc(hidden)]
    pub fn mic_withdrawn_for_test(&self) -> bool {
        let gate = lock(&self.inner.mic_reconcile).clone();
        self.inner
            .current_room()
            .is_some_and(|room| !has_mic_publication(&room))
            && gate.try_lock().is_ok()
    }

    /// Tests: the next rejoin's publish of the camera (or the screen) fails.
    #[doc(hidden)]
    pub fn fail_next_republish_for_test(&self, screen: bool) {
        *lock(&self.inner.fail_republish) = Some(camera_or_screen(screen));
    }

    /// Tests: the next rejoin's publish of the screen (or of its audio) gets no answer from the
    /// server, as when the network drops again while it waits.
    #[doc(hidden)]
    pub fn leave_next_republish_unanswered_for_test(&self, audio: bool) {
        *lock(&self.inner.unanswered_republish) = Some(if audio {
            TrackSource::ScreenshareAudio
        } else {
            TrackSource::Screenshare
        });
    }

    /// Tests: publishes a second camera (or screen) track with nothing behind it, which is what
    /// the SDK's full reconnect leaves of one that was stopped or replaced while it had it down.
    #[doc(hidden)]
    pub async fn publish_stray_video_for_test(&self, screen: bool) {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let room = inner.current_room().expect("in a call");
            let source = NativeVideoSource::new(
                livekit::webrtc::video_source::VideoResolution {
                    width: 640,
                    height: 360,
                },
                screen,
            );
            let options = TrackPublishOptions {
                source: camera_or_screen(screen),
                ..camera_publish_options()
            };
            let published = publish_video(&room, "stray", source, options, &Mutex::new(None)).await;
            assert!(published.is_ok(), "the stray track is published");
        });
        task.await.expect("the stray track is published");
    }

    /// Tests: publishes our camera (or screen) anew, as when the server dropped it and lets us
    /// send it again.
    #[doc(hidden)]
    pub fn publish_anew_for_test(&self, screen: bool) {
        let room = self.inner.current_room().expect("in a call");
        let _runtime = self.inner.runtime.handle().enter();
        self.inner
            .publish_anew_in_background(&room, camera_or_screen(screen));
    }

    /// Tests: the SDK reconnects and our camera (or screen) isn't published afterwards, as when
    /// its own republish fails.
    #[doc(hidden)]
    pub async fn reconnect_without_for_test(&self, screen: bool) {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let room = inner.current_room().expect("in a call");
            unpublish_source(&room, camera_or_screen(screen)).await;
            room.simulate_scenario(livekit::SimulateScenario::SignalReconnect)
                .await
                .expect("the SDK reconnects");
        });
        task.await.expect("the reconnect is asked for");
    }

    /// Tests: what the room we're in says about our camera (or screen) right now.
    #[doc(hidden)]
    pub fn may_send_for_test(&self, screen: bool) -> bool {
        self.inner
            .current_room()
            .is_some_and(|room| may_send(&room, camera_or_screen(screen)))
    }

    /// Tests: has the SDK reconnect on its own, quickly or with a new peer connection.
    #[doc(hidden)]
    pub async fn sdk_reconnect_for_test(&self, full: bool) {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let room = inner.current_room().expect("in a call");
            let scenario = if full {
                livekit::SimulateScenario::FullReconnect
            } else {
                livekit::SimulateScenario::SignalReconnect
            };
            room.simulate_scenario(scenario)
                .await
                .expect("the SDK reconnects");
        });
        task.await.expect("the reconnect is asked for");
    }

    /// Tests: how often the SDK has said it reconnected.
    #[doc(hidden)]
    pub fn sdk_reconnects_for_test(&self) -> u64 {
        self.inner.sdk_reconnects.load(Ordering::SeqCst)
    }

    /// Tests: the next `count` mic publishes fail at once, as a publish that errors would.
    #[doc(hidden)]
    pub fn fail_mic_publishes_for_test(&self, count: u64) {
        self.inner.fail_mic_publishes.store(count, Ordering::SeqCst);
    }

    /// Tests: the next time the engine reaches `point` it waits there.
    #[doc(hidden)]
    pub fn hold_for_test(&self, point: TestPoint) -> TestHold {
        let (entered_tx, entered) = tokio::sync::oneshot::channel();
        let (release, release_rx) = tokio::sync::oneshot::channel();
        lock(&self.inner.test_holds).push((point, entered_tx, release_rx));
        TestHold { entered, release }
    }

    /// The network came or went, or the machine woke (`available`: the network as the host knows
    /// it). While it's down a rejoin waits and spends no attempts; when it's up, one waiting out its
    /// backoff tries at once, as the web's rejoin does on `online` and on wake.
    pub fn connectivity_changed(&self, available: bool) {
        self.inner.network_up.send_replace(available);
        if available {
            // Only a wait in progress: nothing is stored for a later one.
            self.inner.retry_now.notify_waiters();
        }
    }

    /// Cameras for a settings list: unique id and name.
    pub fn cameras(&self) -> Vec<(String, String)> {
        self.inner.video_sources.cameras()
    }

    /// The camera to use from the next `set_camera(true)`; `None` for the first one.
    pub fn select_camera(&self, device: Option<String>) {
        log::debug!(
            "video device changed kind=camera default={}",
            device.is_none()
        );
        lock(&self.inner.wanted).camera_device = device;
    }

    /// What the settings set: devices, processing, push-to-talk mode and the mic preset, as the
    /// engine holds them now. For a settings screen to show, and for rigs to check.
    pub fn choices(&self) -> EngineChoices {
        let wanted = lock(&self.inner.wanted);
        EngineChoices {
            input_device: wanted.input_device.clone(),
            output_device: wanted.output_device.clone(),
            camera_device: wanted.camera_device.clone(),
            ptt_mode: wanted.ptt_mode,
            preset: wanted.preset,
            processing: *lock(&self.inner.processing),
        }
    }

    /// For `start_input_test`: the audio IO, the chosen devices and processing, and whether a
    /// call holds the mic.
    pub(crate) fn input_test_setup(
        &self,
    ) -> (
        Arc<dyn AudioIo>,
        Option<String>,
        Option<String>,
        AudioProcessing,
        bool,
    ) {
        let wanted = lock(&self.inner.wanted);
        (
            self.inner.io.clone(),
            wanted.input_device.clone(),
            wanted.output_device.clone(),
            *lock(&self.inner.processing),
            self.inner.input_stream_open() || self.inner.current_room().is_some(),
        )
    }

    /// Remembers the mic test now running, stopping any older one.
    pub(crate) fn track_input_test(&self, test: &Arc<TestShared>) {
        let older = lock(&self.inner.input_test).replace(Arc::downgrade(test));
        if let Some(older) = older.and_then(|older| older.upgrade()) {
            older.stop();
        }
    }

    /// For `start_camera_test`: this window's video surface, the chosen camera and a capture
    /// source for it. Stops a test already running first, so its camera is free before the next
    /// opens. Fails while the call sends the camera, or when there is no surface to draw on.
    pub(crate) fn camera_test_setup(&self) -> Result<CameraTestSetup, String> {
        if self.inner.call_wants_camera() {
            return Err(CAMERA_IN_USE.into());
        }
        let older = lock(&self.inner.camera_test).take();
        if let Some(older) = older.and_then(|older| older.upgrade()) {
            older.stop();
        }
        let sink = self
            .inner
            .video_sink
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or("this window has no video surface")?;
        let device = lock(&self.inner.wanted).camera_device.clone();
        let source = self.inner.video_sources.camera(device.as_deref())?;
        Ok(CameraTestSetup {
            sink,
            device,
            source,
        })
    }

    /// Remembers the camera test about to open its camera, for a call sending the camera to stop,
    /// unless the call has the camera or is asking for it. Checked and registered under one lock,
    /// which `set_camera` takes after announcing itself, so one of the two always sees the other.
    pub(crate) fn track_camera_test(&self, test: &Arc<CameraTestShared>) -> Result<(), String> {
        let mut current = lock(&self.inner.camera_test);
        if self.inner.call_wants_camera() {
            return Err(CAMERA_IN_USE.into());
        }
        *current = Some(Arc::downgrade(test));
        Ok(())
    }

    /// A `set_camera(true)` is waiting or opening the camera.
    #[cfg(test)]
    pub(crate) fn camera_start_pending(&self) -> bool {
        self.inner.camera_starting.load(Ordering::SeqCst) > 0
    }

    /// Holds the camera and screen operations' turn, so a `set_camera` waits for it.
    #[cfg(test)]
    pub(crate) fn hold_local_ops(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.inner.local_ops.try_lock().expect("local ops free")
    }

    pub fn output_latency_ms(&self) -> u32 {
        self.inner.render_latency.load(Ordering::Relaxed)
    }

    pub fn devices(&self) -> AudioDevices {
        self.inner.io.devices().unwrap_or_default()
    }

    /// `None` follows the system default. Switches a live call over.
    pub fn select_input(&self, device: Option<String>) {
        log::debug!(
            "audio device changed kind=input default={}",
            device.is_none()
        );
        {
            let mut wanted = lock(&self.inner.wanted);
            wanted.input_device = device;
            // A new choice starts afresh: the next poll finds out whether it is plugged in.
            wanted.input_gone = false;
        }
        self.inner.input_lost.store(true, Ordering::Relaxed);
        self.inner.reopen_now();
    }

    pub fn select_output(&self, device: Option<String>) {
        log::debug!(
            "audio device changed kind=output default={}",
            device.is_none()
        );
        {
            let mut wanted = lock(&self.inner.wanted);
            wanted.output_device = device;
            wanted.output_gone = false;
        }
        self.inner.output_lost.store(true, Ordering::Relaxed);
        self.inner.reopen_now();
    }

    /// The video tiles on screen right now. Everything else is paused at the SFU.
    pub fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        let _enter = self.inner.runtime.enter_started();
        lock(&self.inner.wanted).demands = demands
            .into_iter()
            .map(|demand| (demand.track_sid.clone(), demand))
            .collect();
        self.inner.apply_reception(false);
    }

    /// The streams the user watches. Stopping a watch stops receiving the stream (and a screen's
    /// audio with it).
    pub fn set_watched_streams(&self, watched: Vec<WatchedStream>) {
        let _enter = self.inner.runtime.enter_started();
        lock(&self.inner.wanted).watched = watched;
        self.inner.apply_reception(false);
    }

    /// The remote tracks this engine receives now, by sid: audio playing into the mix and video
    /// being decoded. For tests.
    pub fn receiving(&self) -> Vec<String> {
        let mut sids: Vec<String> = lock(&self.inner.audio_tasks).keys().cloned().collect();
        sids.extend(lock(&self.inner.video_pumps).keys().cloned());
        sids.sort();
        sids
    }

    pub fn video_stats(&self) -> Vec<TrackVideoStats> {
        lock(&self.inner.video_pumps)
            .iter()
            .map(|(sid, pump)| TrackVideoStats {
                track_sid: sid.clone(),
                identity: pump.identity.clone(),
                is_screen_share: pump.is_screen_share,
                frames: pump.counters.frames.load(Ordering::Relaxed),
                width: pump.counters.width.load(Ordering::Relaxed),
                height: pump.counters.height.load(Ordering::Relaxed),
            })
            .collect()
    }

    /// The codec each received video track decodes ("h264", "vp8"), from WebRTC's inbound stats.
    /// For rigs checking which sender a viewer ended up with.
    pub async fn inbound_video_codecs(&self) -> HashMap<String, String> {
        self.inbound_video()
            .await
            .into_iter()
            .map(|(sid, (codec, _))| (sid, codec))
            .collect()
    }

    /// The codec of each received video track and the frames its receive stream has decoded, from
    /// WebRTC's inbound stats. The count starts again at zero if WebRTC recreates the stream.
    pub async fn inbound_video(&self) -> HashMap<String, (String, u32)> {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let Some(room) = inner.current_room() else {
                return HashMap::new();
            };
            let mut codecs = HashMap::new();
            for participant in room.remote_participants().values() {
                for (sid, publication) in participant.track_publications() {
                    let Some(RemoteTrack::Video(track)) = publication.track() else {
                        continue;
                    };
                    let Ok(stats) = track.get_stats().await else {
                        continue;
                    };
                    let inbound = stats.iter().find_map(|stat| match stat {
                        livekit::webrtc::stats::RtcStats::InboundRtp(inbound)
                            if inbound.stream.kind == "video" =>
                        {
                            Some((
                                inbound.stream.codec_id.clone(),
                                inbound.inbound.frames_decoded,
                            ))
                        }
                        _ => None,
                    });
                    let Some((codec_id, frames_decoded)) = inbound else {
                        continue;
                    };
                    let codec = stats.iter().find_map(|stat| match stat {
                        livekit::webrtc::stats::RtcStats::Codec(codec)
                            if codec.rtc.id == codec_id =>
                        {
                            codec
                                .codec
                                .mime_type
                                .split_once('/')
                                .map_or(codec.codec.mime_type.clone(), |(_, name)| name.to_owned())
                                .to_lowercase()
                                .into()
                        }
                        _ => None,
                    });
                    if let Some(codec) = codec {
                        codecs.insert(sid.to_string(), (codec, frames_decoded));
                    }
                }
            }
            codecs
        });
        task.await.unwrap_or_default()
    }

    /// The screen share's sending side from WebRTC's stats, so a rig can check what really went
    /// out: each layer's bytes and target, and the publisher's `availableOutgoingBitrate`. `None`
    /// without a share.
    pub async fn share_send_stats(&self) -> Option<ShareSendStats> {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            use livekit::webrtc::stats::RtcStats;
            let (room, track) = inner.share_track()?;
            let stats = track.get_stats().await.ok()?;
            let publisher = room.get_stats().await.ok()?.publisher_stats;
            let available_outgoing_bps = publisher
                .iter()
                .filter_map(|stat| match stat {
                    RtcStats::CandidatePair(pair) => {
                        Some(pair.candidate_pair.available_outgoing_bitrate)
                    }
                    _ => None,
                })
                .fold(0.0, f64::max);
            let layers = stats
                .iter()
                .filter_map(|stat| match stat {
                    RtcStats::OutboundRtp(outbound) if outbound.stream.kind == "video" => {
                        Some(ShareLayerStats {
                            rid: outbound.outbound.rid.clone(),
                            width: outbound.outbound.frame_width,
                            height: outbound.outbound.frame_height,
                            bytes_sent: outbound.sent.bytes_sent,
                            target_bps: outbound.outbound.target_bitrate,
                            encoder: outbound.outbound.encoder_implementation.clone(),
                        })
                    }
                    _ => None,
                })
                .collect();
            Some(ShareSendStats {
                available_outgoing_bps,
                layers,
            })
        });
        task.await.ok().flatten()
    }

    /// Inbound bytes per video track from WebRTC's stats, so a rig can check what really arrived.
    pub async fn inbound_video_bytes(&self) -> HashMap<String, u64> {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let Some(room) = inner.current_room() else {
                return HashMap::new();
            };
            let mut totals = HashMap::new();
            for participant in room.remote_participants().values() {
                for (sid, publication) in participant.track_publications() {
                    let Some(RemoteTrack::Video(track)) = publication.track() else {
                        continue;
                    };
                    if let Ok(stats) = track.get_stats().await {
                        let bytes = stats
                            .iter()
                            .filter_map(|stat| match stat {
                                livekit::webrtc::stats::RtcStats::InboundRtp(inbound) => {
                                    Some(inbound.inbound.bytes_received)
                                }
                                _ => None,
                            })
                            .sum();
                        totals.insert(sid.to_string(), bytes);
                    }
                }
            }
            totals
        });
        task.await.unwrap_or_default()
    }
}

#[async_trait]
impl MediaEngine for LiveKitEngine {
    /// Returns once joined, with the mic published if there is one. A failure here isn't retried:
    /// the app is still on its join screen and can say so. Only a call in progress rejoins.
    async fn connect(&self, url: String, token: String, call: u64) -> Result<(), CoreError> {
        // Numbered before any wait, so joins and leaves count in the order they were asked.
        let join = self.inner.next_join();
        let inner = self.inner.clone();
        self.inner
            .runtime
            .handle()
            .spawn(async move { inner.join(url, token, call, join).await })
            .await
            .map_err(failed)?
    }

    /// Everything is stopped when this returns; the room may still be closing.
    async fn disconnect(&self) {
        let join = self.inner.next_join();
        // Never started: never joined.
        let Some(runtime) = self.inner.runtime.started() else {
            return;
        };
        let inner = self.inner.clone();
        let _ = runtime.spawn(async move { inner.leave(join).await }).await;
    }

    fn set_muted(&self, muted: bool) {
        LiveKitEngine::set_muted(self, muted);
    }

    fn set_room_muted(&self) {
        LiveKitEngine::set_room_muted(self);
    }

    fn start_with(&self, call: u64, start: MicStart) {
        LiveKitEngine::start_with(self, call, start);
    }

    fn set_deafened(&self, deafened: bool) {
        LiveKitEngine::set_deafened(self, deafened);
    }

    fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        LiveKitEngine::set_video_demands(self, demands);
    }

    fn set_watched_streams(&self, watched: Vec<WatchedStream>) {
        LiveKitEngine::set_watched_streams(self, watched);
    }

    fn connectivity_changed(&self, available: bool) {
        LiveKitEngine::connectivity_changed(self, available);
    }

    async fn set_camera(&self, on: bool) -> Result<(), CoreError> {
        let inner = self.inner.clone();
        self.inner
            .runtime
            .handle()
            .spawn(async move { inner.set_camera(on).await })
            .await
            .map_err(failed)?
            .map_err(failed)
    }

    async fn start_screen_share(
        &self,
        request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, CoreError> {
        let inner = self.inner.clone();
        self.inner
            .runtime
            .handle()
            .spawn(async move { inner.start_screen_share(request).await })
            .await
            .map_err(failed)?
            .map_err(share_start_error)
    }

    async fn stop_screen_share(&self) {
        let Some(runtime) = self.inner.runtime.started() else {
            return;
        };
        let inner = self.inner.clone();
        let _ = runtime
            .spawn(async move { inner.stop_screen_share().await })
            .await;
    }

    async fn play_soundboard(&self, sound_id: String, bytes: Vec<u8>) -> Result<(), CoreError> {
        let inner = self.inner.clone();
        // Taken now, so a stop that comes right after this call cancels it.
        let generation = self.inner.soundboard_generation();
        self.inner
            .runtime
            .handle()
            .spawn(async move { inner.play_soundboard(generation, sound_id, bytes).await })
            .await
            .map_err(failed)?
            .map_err(failed)
    }

    fn stop_soundboard(&self) {
        self.inner.stop_soundboard();
    }

    fn plays_sound_events(&self) -> bool {
        true
    }

    async fn play_sound_event(
        &self,
        play_id: String,
        identity: String,
        file_id: String,
        bytes: Vec<u8>,
        start_within_ms: u64,
    ) -> Result<Option<u32>, CoreError> {
        let inner = self.inner.clone();
        // Registered now, so a stop that comes right after this call cancels it.
        let Some(ticket) = inner.expect_sound(&play_id) else {
            return Ok(None);
        };
        let deadline = Instant::now() + Duration::from_millis(start_within_ms);
        self.inner
            .runtime
            .handle()
            .spawn(async move {
                inner
                    .play_sound_event(ticket, play_id, identity, file_id, bytes, deadline)
                    .await
            })
            .await
            .map_err(failed)?
            .map_err(failed)
    }

    fn stop_sound_event(&self, play_id: String) {
        self.inner.stop_sound_event(&play_id);
    }

    fn set_soundboard_volume(&self, percent: u32) {
        self.inner.mixer.set_soundboard_volume(percent);
    }

    fn set_soundboard_muted(&self, identity: String, muted: bool) {
        self.inner.mixer.set_soundboard_muted(&identity, muted);
    }

    fn can_send_soundboard_track(&self) -> bool {
        // A reconnecting room keeps its `Room`, and may not get the track out.
        self.snapshot().voice.status == VoiceStatus::Connected
            && self.inner.current_room().is_some_and(|room| {
                may_publish_source(
                    room.local_participant().permission().as_ref(),
                    TrackSource::Unknown,
                )
            })
    }

    fn set_participant_volume(&self, identity: String, percent: u32) {
        LiveKitEngine::set_participant_volume(self, &identity, percent);
    }

    fn set_screen_share_volume(&self, identity: String, percent: u32) {
        LiveKitEngine::set_screen_share_volume(self, &identity, percent);
    }

    async fn diagnostics(&self) -> Option<MediaDiagnostics> {
        let runtime = self.inner.runtime.started()?;
        let inner = self.inner.clone();
        runtime
            .spawn(async move { inner.diagnostics().await })
            .await
            .ok()
            .flatten()
    }
}

/// What [`LiveKitEngine::share_send_stats`] reads.
#[derive(Debug, Clone, Default)]
pub struct ShareSendStats {
    /// The publisher's bandwidth estimate (its candidate pairs' highest `availableOutgoingBitrate`).
    pub available_outgoing_bps: f64,
    pub layers: Vec<ShareLayerStats>,
}

/// One simulcast layer of the share, as its outbound RTP stats report it.
#[derive(Debug, Clone, Default)]
pub struct ShareLayerStats {
    pub rid: String,
    pub width: u32,
    pub height: u32,
    pub bytes_sent: u64,
    pub target_bps: f64,
    pub encoder: String,
}

/// How often a failed connect is tried again, as the SDK would by itself.
const JOIN_RETRIES: u32 = 3;

/// The server said this token won't do (401 or 403), so another try won't either. The SDK's own
/// rule, read from the error's text: it doesn't export the type to match on.
fn token_refused(error: &livekit::RoomError) -> bool {
    let error = format!("{error:?}");
    error.contains("Client(401") || error.contains("Client(403")
}

fn room_options() -> RoomOptions {
    let mut options = RoomOptions::default();
    // We subscribe by hand (`apply_reception`): mics and the soundboard always; a camera, a screen
    // and the screen's audio only once watched, as the web's `autoSubscribe: false`. Streams are
    // opt-in: joining doesn't download every share in the room.
    options.auto_subscribe = false;
    // Layers nobody asks for aren't encoded, which matters to whoever is on the other end of this.
    options.dynacast = true;
    // Adaptive stream starts video paused and expects sizes from attached elements. We have no
    // elements: `VideoDemand` drives layers and pausing explicitly.
    options.adaptive_stream = false;
    // `connect_room` does the retrying, and stops once nobody waits.
    options.join_retries = 0;
    // Lets libwebrtc's bandwidth probes go above their 5 Mbps default (#1156).
    options.publisher_max_bitrate_bps = Some(publish::PUBLISHER_MAX_BITRATE_BPS);
    options
}

impl Inner {
    /// Waits here if a test asked for it (`hold_for_test`).
    async fn held(&self, point: TestPoint) {
        let hold = {
            let mut holds = lock(&self.test_holds);
            holds
                .iter()
                .position(|(at, ..)| *at == point)
                .map(|index| holds.remove(index))
        };
        if let Some((_, entered, release)) = hold {
            let _ = entered.send(());
            let _ = release.await;
        }
    }

    fn start_system_audio(&self, capture: &dyn SystemAudioCapture) -> Result<(), String> {
        self.stop_system_audio();
        let source = NativeAudioSource::new(
            // Music and game sound, not speech: no echo cancelling, suppression or gain.
            AudioSourceOptions::default(),
            SAMPLE_RATE,
            SYSTEM_AUDIO_CHANNELS as u32,
            SYSTEM_AUDIO_QUEUE_MS,
        );
        let (frames_tx, frames_rx) = mpsc::channel::<Vec<i16>>(16);
        let mut chunker = StereoChunker::new();
        let dropped = self.system_audio_dropped.clone();
        let on_audio = Box::new(move |samples: &[f32]| {
            chunker.push(samples, |frame| {
                // Full means the pump is behind by 160 ms: dropping 10 ms beats growing latency.
                if frames_tx.try_send(frame.to_vec()).is_err() {
                    dropped.fetch_add(1, Ordering::Relaxed);
                }
            });
        });
        let on_error: ErrorCallback =
            Arc::new(|message| log::warn!("system audio capture: {message}"));
        let capture = capture.start(CaptureScope::EverythingExceptOurs, on_audio, on_error)?;
        let pump = self
            .runtime
            .handle()
            .spawn(pump_system_audio(source.clone(), frames_rx));
        let sid = Arc::new(Mutex::new(None));
        let id = self.next_capture.fetch_add(1, Ordering::Relaxed);
        *lock(&self.system_audio) = Some(SystemAudioShare {
            id,
            source: source.clone(),
            sid: sid.clone(),
            _capture: capture,
            pump,
        });
        *lock(&self.screen_audio_failed) = None;
        self.settle_share_audio_in_background();
        Ok(())
    }

    /// Makes the room's share audio that of the share running now: takes down what an earlier one
    /// left, and publishes this one's unless it is out. `anew`: the server dropped it, so what is
    /// there is dead. `rejoin`: this is a new room being set up.
    ///
    /// A refusal ends the capture, and the report says why. A room that is gone refuses nothing:
    /// the next one, or the SDK's own reconnect, brings this here again.
    async fn settle_share_audio(&self, room: &Arc<Room>, anew: bool, rejoin: bool) {
        let _one_at_a_time = self.share_audio_publish.lock().await;
        if !self.is_current(room) {
            return;
        }
        let share = lock(&self.system_audio)
            .as_ref()
            .map(|share| (share.id, share.source.clone(), share.sid.clone()));
        let mut stale = publication_sids(room, TrackSource::ScreenshareAudio);
        if let Some((_, _, sid)) = &share {
            let mut sid = lock(sid);
            // Out already, maybe under a new sid: the SDK's full reconnect gives it one.
            let out = sid.take().filter(|_| !anew).and_then(|ours| {
                let same = stale.iter().position(|sid| sid.to_string() == ours);
                same.or((!stale.is_empty()).then_some(0))
            });
            *sid = out.map(|index| stale.remove(index).to_string());
        }
        for sid in stale {
            if let Err(error) = room.local_participant().unpublish_track(&sid).await {
                log::warn!("system audio unpublish failed: {error}");
            }
        }
        let Some((id, source, sid)) = share else {
            return;
        };
        if lock(&sid).is_some() {
            return;
        }
        let publish = async {
            self.held(TestPoint::ShareAudioPublish).await;
            let unanswered = lock(&self.unanswered_republish)
                .take_if(|unanswered| *unanswered == TrackSource::ScreenshareAudio)
                .is_some();
            if unanswered {
                return Err(PublishError {
                    message: UNANSWERED_FOR_TEST.into(),
                    room_closed: false,
                });
            }
            let published = publish_system_audio(room, source).await;
            self.held(TestPoint::ShareAudioPublished).await;
            published
        };
        match self.while_in(room, publish).await {
            // Should the share have stopped meanwhile, its stop is waiting to take this down.
            Some(Ok(published)) => *lock(&sid) = Some(published.to_string()),
            Some(Err(error)) if self.refused_by(room, &error, rejoin) => {
                log::warn!("system audio publish failed: {}", error.message);
                let mut running = lock(&self.system_audio);
                let refused = running.take_if(|share| share.id == id);
                if let Some(share) = &refused {
                    share.pump.abort();
                    *lock(&self.screen_audio_failed) = Some(format!(
                        "the call refused the screen's audio: {}",
                        error.message
                    ));
                }
                drop(running);
                // Closes the capture, which can block: not under the lock.
                drop(refused);
            }
            Some(Err(error)) => {
                log::info!(
                    "the screen's audio waits for the next room: {}",
                    error.message
                );
            }
            None => {}
        }
        self.publish_snapshot();
    }

    fn settle_share_audio_in_background(&self) {
        if let (Some(room), Some(this)) = (self.current_room(), self.me.upgrade()) {
            self.runtime
                .handle()
                .spawn(async move { this.settle_share_audio(&room, false, false).await });
        }
    }

    /// Stops the capture and unpublishes the track. Nothing is left in the OS audio graph.
    fn stop_system_audio(&self) {
        let Some(share) = lock(&self.system_audio).take() else {
            return;
        };
        share.pump.abort();
        self.settle_share_audio_in_background();
    }

    /// How far ahead of the speakers the mixer is working right now.
    fn current_room(&self) -> Option<Arc<Room>> {
        self.room.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn is_current(&self, room: &Arc<Room>) -> bool {
        self.current_room()
            .is_some_and(|current| Arc::ptr_eq(&current, room))
    }

    /// Runs a publish into `room`, given up (`None`) once `room` is no longer the call's: in a
    /// room that is gone it can hang for 10 s, and its result is about nothing any more. The next
    /// room's setup publishes what is running.
    async fn while_in<T>(
        &self,
        room: &Arc<Room>,
        publish: impl std::future::Future<Output = T>,
    ) -> Option<T> {
        let mut room_changes = self.room_changes.subscribe();
        if !self.is_current(room) {
            return None;
        }
        tokio::select! {
            biased;
            _ = room_changes.changed() => None,
            published = publish => Some(published),
        }
    }

    /// Whether `error` is `room`'s answer, rather than a sign that it is going away: a closing
    /// room is still the engine's until its close is done, and fails every publish. Nor is silence
    /// an answer while a `rejoin` sets the room up: the network can drop again under it, and the
    /// SDK's reconnect, which waits for the publish to give up, hasn't said so yet.
    fn refused_by(&self, room: &Arc<Room>, error: &PublishError, rejoin: bool) -> bool {
        !error.room_closed && !(rejoin && error.unanswered()) && self.room_there(room)
    }

    fn set_room(&self, room: Option<Arc<Room>>) {
        if room.is_some() {
            // A connected room holds the runtime, so this finds it rather than making one.
            *lock(&self.webrtc) = Arc::downgrade(&LkRuntime::instance());
            *lock(&self.mic_reconcile) = Arc::new(tokio::sync::Mutex::new(()));
        }
        *self.room.write().unwrap_or_else(|p| p.into_inner()) = room;
        self.room_changes.send_modify(|changes| *changes += 1);
    }

    fn webrtc_alive(&self) -> bool {
        lock(&self.webrtc).strong_count() > 0
    }

    /// After `call` ended: waits for the WebRTC runtime to go, then gives the freed memory back to
    /// the OS. Trimming earlier would miss it: a lost room's close can still be running in the
    /// background (`close_lost`), holding the runtime until it finishes. Stops as soon as another
    /// call begins, which has the runtime and its memory now.
    fn release_after(&self, call: u64) {
        // A call ran on the media runtime, so it has started; never start one just for this.
        let Some(runtime) = self.runtime.started() else {
            return;
        };
        // Weak: the watch must not keep the engine (its sources, audio device and sockets) alive
        // for the two minutes it may run.
        let me = self.me.clone();
        runtime.spawn(async move {
            let started = tokio::time::Instant::now();
            loop {
                let Some(inner) = me.upgrade() else {
                    return;
                };
                if !inner.idle_since(call) {
                    log::debug!("call {call}: another call began; not trimming");
                    return;
                }
                if !inner.webrtc_alive() {
                    break;
                }
                if started.elapsed() >= RELEASE_WATCH {
                    log::info!(
                        "call {call}: the WebRTC runtime is still alive {RELEASE_WATCH:?} after \
                         the call ended; not trimming"
                    );
                    return;
                }
                drop(inner);
                tokio::time::sleep(RELEASE_POLL).await;
            }
            log::info!(
                "call {call}: the WebRTC runtime is gone {} ms after the call ended",
                started.elapsed().as_millis()
            );
            if tokio::task::spawn_blocking(trim_allocator)
                .await
                .unwrap_or(false)
                && let Some(inner) = me.upgrade()
            {
                inner.allocator_trims.fetch_add(1, Ordering::Relaxed);
            }
        });
    }

    /// Whether `call` is still the last one and nothing is connected or connecting: a join reports
    /// `Connecting` under its own number before it connects.
    fn idle_since(&self, call: u64) -> bool {
        let last = {
            let snapshot = self.snapshot.borrow();
            snapshot.call == call && snapshot.voice.status == VoiceStatus::Disconnected
        };
        last && self.current_room().is_none()
    }

    fn input_stream_open(&self) -> bool {
        lock(&self.input_stream).is_some()
    }

    fn next_join(&self) -> u64 {
        let mut number = 0;
        self.joins.send_modify(|latest| {
            *latest += 1;
            number = *latest;
        });
        number
    }

    /// Whether a join or a leave was asked for after number `join`.
    fn superseded(&self, join: u64) -> bool {
        *self.joins.borrow() != join
    }

    async fn until_superseded(&self, join: u64) {
        let mut joins = self.joins.subscribe();
        // The sender is ours, so this only returns once a newer number is there.
        let _ = joins.wait_for(|latest| *latest != join).await;
    }

    /// Makes `wanted` what `call` was asked to start with, if that is still waiting.
    fn begin_call(&self, call: u64) {
        // Held until it is applied: a press meanwhile lands on top, not underneath.
        let mut next = lock(&self.next_call);
        let Some((_, start)) = next.take_if(|(starting, _)| *starting == call) else {
            return;
        };
        lock(&self.wanted).begin(start);
        self.mixer.set_deafened(start.deafened);
        if !start.muted {
            self.server_muted.store(false, Ordering::SeqCst);
        }
        self.apply_mic_state();
    }

    /// `call` isn't going to start: nothing is left waiting for it.
    fn drop_start(&self, call: u64) {
        lock(&self.next_call).take_if(|(starting, _)| *starting == call);
    }

    async fn join(
        self: Arc<Self>,
        url: String,
        token: String,
        call: u64,
        join: u64,
    ) -> Result<(), CoreError> {
        // The call takes the mic: a settings-page test still running stops first.
        let test = lock(&self.input_test).take();
        if let Some(test) = test.and_then(|test| test.upgrade()) {
            test.stop();
        }
        let _lifecycle = self.lifecycle.lock().await;
        if self.superseded(join) {
            self.drop_start(call);
            return Err(failed(JOIN_ABANDONED));
        }
        // The call this one replaces ends first, and everything it reports on its way out carries
        // its own number: its teardown is never stamped with the call that replaced it. Its room
        // closes in its own time.
        self.end_current(None).await;
        // With no room left, what this call starts with can't open the old one's mic, and the old
        // one's refusal can't drop it.
        self.begin_call(call);
        // Only now does a report say this call: `set_status` writes the number with the status, so
        // no report pairs `call` with what the replaced call left behind.
        log::debug!("voice room connecting call={call}");
        self.set_status(call, VoiceStatus::Connecting, None);
        // Given up on, whatever this got to is ended by the join or leave that superseded it,
        // which is next to hold `lifecycle`.
        let attempts = async {
            let joined = self.connect_call(url.clone(), token.clone(), call).await;
            // A room that connected and then failed to set up may have been thrown out by a
            // connect of ours that we gave up on: once more, then.
            if joined.is_err()
                && let Some(room) = self.current_room()
                && lock(&self.abandoned).forgive(&room.name(), std::time::Instant::now())
            {
                log::info!("join failed with an abandoned connect of ours about: trying once more");
                self.set_room(None);
                self.end_media();
                tokio::spawn(async move {
                    let _ = room.close().await;
                });
                return self.connect_call(url, token, call).await;
            }
            joined
        };
        let joined = tokio::select! {
            biased;
            () = self.until_superseded(join) => return Err(failed(JOIN_ABANDONED)),
            joined = attempts => joined,
        };
        if let Err(error) = joined {
            self.end_current(Some(error.clone())).await;
            return Err(failed(error));
        }
        Ok(())
    }

    /// Connects `call`'s room and sets it up. Under `lifecycle`, and dropped at any wait if the
    /// call is no longer wanted: what it has made by then is where `end_current` finds it.
    async fn connect_call(
        self: &Arc<Self>,
        url: String,
        token: String,
        call: u64,
    ) -> Result<(), String> {
        // libwebrtc reads its encoder list when a peer connection is made: this is what this
        // connection can offer H.264 with, whatever loads later.
        self.pc_had_h264
            .store(h264_encodable_now(), Ordering::Relaxed);
        let (room, events) = match self.connect_room(&url, &token).await {
            Ok(connected) => connected,
            Err(error) => {
                log::debug!("voice room connect failed call={call}");
                return Err(error);
            }
        };
        let room = Arc::new(room);
        log::debug!("voice room connected call={call}");
        // The peer connection factory was made inside Room::connect: whatever
        // its encoder factory recorded belongs in the voice log before it is
        // lost to another share's traffic.
        crate::encoder_log::drain();

        let (mic_tx, mic_rx) = mpsc::channel::<Vec<i16>>(32);
        let source = NativeAudioSource::new(
            // Processing is ours, ahead of this source.
            AudioSourceOptions::default(),
            SAMPLE_RATE,
            1,
            100,
        );
        *lock(&self.mic_source) = Some(source.clone());
        // Ends by itself once the call's audio, and with it every sender, is gone.
        let mic_pump = tokio::spawn(pump_mic(source, mic_rx));
        self.start_audio(mic_tx);
        self.set_room(Some(room.clone()));
        self.setup_room(&room).await?;
        self.set_status(call, VoiceStatus::Connected, None);

        let (leave, leave_rx) = watch::channel(false);
        // Held from before the supervisor starts: a call it ends at once finds the session here.
        let mut session = lock(&self.session);
        let task = tokio::spawn(
            self.clone()
                .supervise(room, events, url, token, call, leave_rx),
        );
        let device_task = tokio::spawn(self.clone().watch_devices());
        let ring_task = tokio::spawn(self.clone().watch_ring());
        *session = Some(Session {
            leave,
            task,
            device_task,
            ring_task,
            mic_pump,
        });
        Ok(())
    }

    /// `Room::connect` on a task of its own: a join or rejoin that gives up on it doesn't wait,
    /// and the room it then makes is closed.
    async fn connect_room(
        self: &Arc<Self>,
        url: &str,
        token: &str,
    ) -> Result<(Room, mpsc::UnboundedReceiver<RoomEvent>), String> {
        let (url, token) = (url.to_owned(), token.to_owned());
        let (send, receive) = tokio::sync::oneshot::channel();
        let this = self.clone();
        let waiting = Waiting {
            inner: self,
            connecting: Arc::new(Mutex::new(Connecting {
                room: token_room(&token),
                ..Connecting::default()
            })),
        };
        let connecting = waiting.connecting.clone();
        tokio::spawn(async move {
            let running = Running {
                inner: this.clone(),
                connecting: connecting.clone(),
            };
            #[cfg(test)]
            if this.panic_next_connect.swap(false, Ordering::SeqCst) {
                panic!("the connect panicked (test)");
            }
            // The retries are ours, not the SDK's (`room_options`), to stop once the caller has
            // given up: every one that reaches the server joins as us again.
            let mut retries = 0;
            let connected = loop {
                match Room::connect(&url, &token, room_options()).await {
                    Err(error)
                        if retries < JOIN_RETRIES
                            && !token_refused(&error)
                            && !lock(&connecting).given_up =>
                    {
                        retries += 1;
                        log::warn!(
                            "connecting failed, trying again ({retries}/{JOIN_RETRIES}): {error}"
                        );
                    }
                    connected => break connected,
                }
            };
            let connected = connected
                .map(|connected| Unclaimed(Some(connected)))
                .map_err(|error| error.to_string());
            drop(running);
            this.held(TestPoint::Connected).await;
            // Nobody left to take it: `Unclaimed` closes it.
            let _ = send.send(connected);
        });
        let mut connected = receive.await.map_err(|error| error.to_string())??;
        connected
            .0
            .take()
            .ok_or_else(|| "the room was already closed".to_owned())
    }

    async fn leave(self: Arc<Self>, join: u64) {
        let closing = {
            let _lifecycle = self.lifecycle.lock().await;
            // A newer join or leave ends this call itself.
            if self.superseded(join) {
                return;
            }
            self.end_current(None).await
        };
        // The call is over already; this only gives the server a moment to hear so.
        if let Some(closing) = closing
            && tokio::time::timeout(CLOSE_WAIT, closing).await.is_err()
        {
            log::warn!("closing the room takes over {CLOSE_WAIT:?}; it goes on in the background");
        }
    }

    /// Ends whatever is on or half made, under `lifecycle`: whatever it reports on its way out is
    /// stamped with its own call's number. Waits for nothing that can hang; returns the close of
    /// its room, already under way.
    async fn end_current(self: &Arc<Self>, error: Option<String>) -> Option<JoinHandle<()>> {
        // Watches are by person: one from this call must not receive their stream in the next
        // (a move from room to room joins without a leave in between).
        lock(&self.wanted).watched.clear();
        let (call, live) = {
            let snapshot = self.snapshot.borrow();
            (
                snapshot.call,
                snapshot.voice.status != VoiceStatus::Disconnected,
            )
        };
        let session = self.take_session();
        if let Some(session) = session {
            log::debug!("voice room disconnect call={call} reason=left");
            let _ = session.leave.send(true);
            let _ = session.task.await;
        }
        let room = self.current_room();
        self.set_room(None);
        self.end_media();
        let closing = room.map(|room| {
            let this = self.clone();
            tokio::spawn(async move {
                this.held(TestPoint::Close).await;
                let _ = room.close().await;
            })
        });
        if live {
            self.set_status(call, VoiceStatus::Disconnected, error);
            self.release_after(call);
        } else {
            self.publish_snapshot();
        }
        closing
    }

    /// Takes the session, with the tasks that would outlive the call stopped. Its supervisor is
    /// the caller's: to wait for (leaving), or it is the caller (the call ended by itself).
    fn take_session(&self) -> Option<Session> {
        let session = lock(&self.session).take()?;
        session.device_task.abort();
        session.ring_task.abort();
        session.mic_pump.abort();
        Some(session)
    }

    /// Stops everything of a call's that captures or plays, however it ended.
    fn end_media(&self) {
        self.drop_local_captures();
        *lock(&self.screen_audio_failed) = None;
        *lock(&self.soundboard_source) = None;
        *lock(&self.last_totals) = None;
        self.clear_media();
        self.stop_audio();
        lock(&self.applied_quality).clear();
    }

    /// Publishes our mic and subscribes to what's there. Run for each new `Room`.
    async fn setup_room(self: &Arc<Self>, room: &Arc<Room>) -> Result<(), String> {
        self.held(TestPoint::SetUp).await;
        lock(&self.applied_quality).clear();
        // A new room: a new mic publication, which no server has muted yet.
        self.server_muted.store(false, Ordering::SeqCst);
        self.mic_asked_muted.store(false, Ordering::SeqCst);
        // Joining without the right to speak joins and listens; only other failures fail the join.
        self.reconcile_mic(room).await?;
        self.send_deafen_metadata();
        self.apply_mic_state();
        self.settle_share_audio(room, false, true).await;
        let soundboard = lock(&self.soundboard_source).clone();
        if let Some(source) = soundboard
            && let Err(error) = self.ensure_soundboard_track(room, source).await
        {
            log::warn!("republishing the soundboard failed: {error}");
        }
        // A rejoin puts the camera and the screen back.
        for kind in [TrackSource::Camera, TrackSource::Screenshare] {
            let publishing = self.video_publish.lock().await;
            self.republish_video(room, kind, true, &publishing).await;
        }
        self.apply_reception(true);
        Ok(())
    }

    /// Publishes a running camera or screen into `room`, unless it is there already. `rejoin`: as
    /// in `settle_share_audio`.
    async fn republish_video(
        &self,
        room: &Arc<Room>,
        kind: TrackSource,
        rejoin: bool,
        _publishing: &tokio::sync::MutexGuard<'_, ()>,
    ) {
        let video = lock(self.slot(kind)).as_mut().map(|video| {
            video.unanswered = false;
            (
                video.id,
                video.track_name(),
                video.source.clone(),
                video.options.clone(),
                video.sid.clone(),
            )
        });
        if let Some((id, name, source, options, sid)) = video {
            // A start that finished after this room was made has published into it already.
            if has_publication(room, kind) {
                return;
            }
            // The old room's sid is gone with it: the preview moves to the new one.
            let old = lock(&sid).take();
            if let Some(old) = old {
                self.notify_track_ended(&old);
            }
            self.held(TestPoint::Republish).await;
            // The right may have gone while we were away: that is the reason to give, and the
            // server would only refuse the publish.
            if !may_send(room, kind) {
                self.lose_video(kind, not_allowed(kind));
                return;
            }
            let failing = lock(&self.fail_republish)
                .take_if(|failing| *failing == kind)
                .is_some();
            let unanswered = lock(&self.unanswered_republish)
                .take_if(|unanswered| *unanswered == kind)
                .is_some();
            let published = if unanswered {
                Err(PublishError {
                    message: UNANSWERED_FOR_TEST.into(),
                    room_closed: false,
                })
            } else if failing {
                Err(PublishError {
                    message: "the publish failed (test)".into(),
                    room_closed: false,
                })
            } else {
                let publish = publish_video(room, name, source, options.clone(), &sid);
                match self.while_in(room, publish).await {
                    Some(published) => published,
                    None => return,
                }
            };
            // Taken away while it was published: what landed has nothing behind it.
            if lock(self.slot(kind))
                .as_ref()
                .is_none_or(|video| video.id != id)
            {
                if let Ok(publication) = published
                    && let Err(error) = room
                        .local_participant()
                        .unpublish_track(&publication.sid())
                        .await
                {
                    log::warn!("unpublishing {name} failed: {error}");
                }
                return;
            }
            match published {
                Ok(publication) if requested_h264_screenshare(&options) => {
                    // A republished share can land on VP8 too (the H.264 encoder failed to
                    // initialize in the new connection). Core's report still says H.264, so
                    // the log is where this shows.
                    if let Some(track) = publication.track()
                        && let Some(mime) = negotiated_video_codec(&track).await
                        && !mime.eq_ignore_ascii_case("video/h264")
                    {
                        log::error!(
                            "screen share: republished as H.264 but the sender negotiated {mime}; replay cannot copy this share"
                        );
                        if let Some(codec) = lock(&self.screen_codec).as_mut() {
                            codec.codec = ShareVideoCodec::Vp8;
                            codec.reason = Some(ShareVp8Reason::EncoderFailed);
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    log::warn!("republishing {name} failed: {}", error.message);
                    // A room that is gone too: the next one tries again.
                    if rejoin
                        && kind == TrackSource::Screenshare
                        && error.unanswered()
                        && let Some(video) = lock(self.slot(kind)).as_mut()
                    {
                        video.unanswered = true;
                    } else if self.refused_by(room, &error, false) {
                        self.lose_video(
                            kind,
                            if may_send(room, kind) {
                                not_republished(kind)
                            } else {
                                not_allowed(kind)
                            },
                        );
                    }
                }
            }
        }
    }

    /// The server dropped our camera or screen and lets us send one again: publish it anew.
    fn publish_anew_in_background(self: &Arc<Self>, room: &Arc<Room>, kind: TrackSource) {
        let (this, room) = (self.clone(), room.clone());
        tokio::spawn(async move {
            {
                // Held throughout: a reconnect's check must not see the gap.
                let publishing = this.video_publish.lock().await;
                if !this.room_there(&room) {
                    return;
                }
                unpublish_source(&room, kind).await;
                this.republish_video(&room, kind, false, &publishing).await;
            }
            if kind == TrackSource::Screenshare {
                this.settle_share_audio(&room, true, false).await;
            }
            this.publish_snapshot();
        });
    }

    /// Runs until `disconnect`, rejoining across any disconnect we didn't ask for. Every report it
    /// makes is stamped with `call`, the number of the `connect` it serves.
    async fn supervise(
        self: Arc<Self>,
        room: Arc<Room>,
        events: mpsc::UnboundedReceiver<RoomEvent>,
        url: String,
        token: String,
        call: u64,
        mut leave: watch::Receiver<bool>,
    ) {
        let mut room = room;
        let mut events = events;
        let mut token = token;
        loop {
            match self
                .run_room(&room, &mut events, &mut token, &mut leave, call)
                .await
            {
                // Whoever asked us to leave closes the room.
                RoomEnd::Left => return,
                RoomEnd::Ended(reason) => {
                    self.end_call(call, reason);
                    return;
                }
                RoomEnd::Lost => {}
            }
            // The room is dead, so everything hanging off it is. Its tasks would only ever wait.
            self.clear_media();
            self.set_room(None);
            self.set_status(call, VoiceStatus::Reconnecting, None);
            let (next_room, next_events) = match self.rejoin(&url, &mut token, &mut leave).await {
                Ok(joined) => joined,
                Err(RejoinEnd::Left) => return,
                Err(RejoinEnd::GaveUp(reason)) => {
                    if !*leave.borrow() {
                        self.end_call(call, reason);
                    }
                    return;
                }
            };
            room = next_room;
            events = next_events;
            self.update_snapshot(|snapshot| {
                snapshot.rejoins += 1;
                snapshot.rejoin_attempt = None;
            });
            log::debug!("voice rejoined call={call}");
            self.set_status(call, VoiceStatus::Connected, None);
        }
    }

    /// The call is over and no one here asked for that.
    fn end_call(&self, call: u64, reason: String) {
        log::debug!("voice room disconnect call={call} reason=ended");
        self.set_room(None);
        self.end_media();
        self.set_status(call, VoiceStatus::Disconnected, Some(reason));
        self.release_after(call);
        // Last: a leave that got here first waits for this task, so nothing above can land on
        // the call after this one.
        drop(self.take_session());
    }

    /// Joins the room again with backoff, until it works, the user leaves, or it's hopeless.
    async fn rejoin(
        self: &Arc<Self>,
        url: &str,
        token: &mut String,
        leave: &mut watch::Receiver<bool>,
    ) -> Result<(Arc<Room>, mpsc::UnboundedReceiver<RoomEvent>), RejoinEnd> {
        let policy = self.rejoin_policy;
        let mut delay = policy.first_delay;
        let mut failures = 0u32;
        let mut network = self.network_up.subscribe();
        loop {
            if *leave.borrow() {
                return Err(RejoinEnd::Left);
            }
            self.update_snapshot(|snapshot| snapshot.rejoin_attempt = Some(failures + 1));
            log::debug!("voice rejoin attempt={}", failures + 1);
            // Offline: an attempt could only fail, so wait for the network without spending one.
            if !*network.borrow_and_update() {
                log::info!("rejoin: waiting for the network");
                tokio::select! {
                    _ = network.wait_for(|up| *up) => {}
                    _ = leave.changed() => return Err(RejoinEnd::Left),
                }
            }
            let source = self
                .token_source
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            if let Some(source) = &source {
                // A token fetch against a frozen backend can take its whole 30 s read timeout.
                let fetched = tokio::select! {
                    fetched = source.token() => fetched,
                    _ = leave.changed() => return Err(RejoinEnd::Left),
                };
                match fetched {
                    Ok(fresh) => *token = fresh,
                    // Core has no call to give a token for: it ended it (access lost, the channel
                    // gone, the session over), so there's nothing to rejoin.
                    Err(CoreError::Unavailable { what }) => {
                        log::warn!("rejoin: no call to rejoin ({what})");
                        return Err(RejoinEnd::GaveUp(format!("not available: {what}")));
                    }
                    Err(error) => log::warn!("rejoin: no fresh token: {error}"),
                }
            }
            // A connect can take its whole timeout, and hanging up mustn't wait for that. The
            // encoder list is read again here: this attempt makes a new peer connection.
            self.pc_had_h264
                .store(h264_encodable_now(), Ordering::Relaxed);
            let attempt = tokio::select! {
                attempt = self.connect_room(url, token) => attempt,
                () = asked_to_leave(leave) => return Err(RejoinEnd::Left),
            };
            let error = match attempt {
                Ok((room, events)) => {
                    let room = Arc::new(room);
                    self.set_room(Some(room.clone()));
                    let set_up = tokio::select! {
                        set_up = self.setup_room(&room) => set_up,
                        () = asked_to_leave(leave) => return Err(RejoinEnd::Left),
                    };
                    match set_up {
                        Ok(()) => return Ok((room, events)),
                        Err(error) => {
                            if let RoomEnd::Left = close_lost(&room, leave).await {
                                return Err(RejoinEnd::Left);
                            }
                            self.set_room(None);
                            error
                        }
                    }
                }
                Err(error) => error,
            };
            failures += 1;
            log::warn!("rejoin attempt {failures} failed: {error}");
            self.update_snapshot(|snapshot| snapshot.last_error = Some(error.clone()));
            if failures >= policy.max_attempts {
                return Err(RejoinEnd::GaveUp(format!(
                    "could not reconnect after {failures} attempts: {error}"
                )));
            }
            // ±20% so a room that lost the same server doesn't come back in step.
            let jitter = f64::from(jitter_percent(80, 120)) / 100.0;
            tokio::select! {
                _ = tokio::time::sleep(delay.mul_f64(jitter)) => {}
                _ = self.retry_now.notified() => log::info!("rejoin: trying now"),
                _ = leave.changed() => return Err(RejoinEnd::Left),
            }
            delay = (delay * 2).min(policy.max_delay);
        }
    }

    async fn run_room(
        self: &Arc<Self>,
        room: &Arc<Room>,
        events: &mut mpsc::UnboundedReceiver<RoomEvent>,
        token: &mut String,
        leave: &mut watch::Receiver<bool>,
        call: u64,
    ) -> RoomEnd {
        self.publish_snapshot();
        // Since when the SDK has been reconnecting, for `RejoinPolicy::stuck_after`.
        let mut reconnecting_since: Option<tokio::time::Instant> = None;
        // The last quality logged per participant: the server resends every participant's
        // quality whenever one changes, and only a change is worth a line.
        let mut last_quality: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let stuck_after = self.rejoin_policy.stuck_after;
        loop {
            let stuck = async {
                match reconnecting_since {
                    Some(since) => tokio::time::sleep_until(since + stuck_after).await,
                    None => std::future::pending().await,
                }
            };
            let event = tokio::select! {
                event = events.recv() => event,
                _ = leave.changed() => return RoomEnd::Left,
                _ = self.lose_room.notified() => {
                    let end = close_lost(room, leave).await;
                    self.held(TestPoint::LostClosed).await;
                    return end;
                }
                _ = stuck => {
                    log::warn!("the SDK has been reconnecting for {stuck_after:?}: rejoining instead");
                    return close_lost(room, leave).await;
                }
            };
            let Some(event) = event else {
                return RoomEnd::Lost;
            };
            match event {
                RoomEvent::LocalTrackPublished {
                    publication,
                    participant,
                    ..
                } => {
                    log::debug!(
                        "track published local=true kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                }
                RoomEvent::LocalTrackUnpublished {
                    publication,
                    participant,
                } => {
                    log::debug!(
                        "track unpublished local=true kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                }
                RoomEvent::LocalTrackRepublished {
                    publication,
                    participant,
                    ..
                } => {
                    log::debug!(
                        "track republished local=true kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                }
                RoomEvent::TrackPublished {
                    publication,
                    participant,
                } => {
                    log::debug!(
                        "track published kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    self.apply_reception(false);
                }
                RoomEvent::TrackSubscribed {
                    track,
                    publication,
                    participant,
                } => match track {
                    RemoteTrack::Audio(track) => {
                        log::debug!(
                            "track subscribed kind={:?} source={:?} sid={} participant={}",
                            publication.kind(),
                            publication.source(),
                            publication.sid(),
                            participant.identity()
                        );
                        self.start_audio_track(
                            track,
                            publication.sid().to_string(),
                            participant,
                            audio_source_of(&publication.name(), publication.source()),
                        );
                        // One we stopped wanting while it was on its way goes again.
                        self.apply_reception(false);
                    }
                    RemoteTrack::Video(track) => {
                        log::debug!(
                            "track subscribed kind={:?} source={:?} sid={} participant={}",
                            publication.kind(),
                            publication.source(),
                            publication.sid(),
                            participant.identity()
                        );
                        let sid = publication.sid().to_string();
                        let counters = Arc::new(TrackCounters::default());
                        let sink = self
                            .video_sink
                            .read()
                            .unwrap_or_else(|p| p.into_inner())
                            .clone();
                        let task =
                            tokio::spawn(pump_frames(track, sid.clone(), sink, counters.clone()));
                        if let Some(old) = lock(&self.video_pumps).insert(
                            sid.clone(),
                            VideoPump {
                                identity: participant.identity().to_string(),
                                is_screen_share: publication.source() == TrackSource::Screenshare,
                                counters,
                                task,
                            },
                        ) {
                            old.task.abort();
                        }
                        // A layer asked for before the track existed may have been forgotten.
                        lock(&self.applied_quality).remove(&sid);
                        self.apply_reception(false);
                    }
                },
                RoomEvent::TrackUnsubscribed {
                    publication,
                    participant,
                    ..
                } => {
                    log::debug!(
                        "track unsubscribed kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    self.stop_track(&publication.sid().to_string());
                }
                RoomEvent::TrackUnpublished {
                    publication,
                    participant,
                } => {
                    log::debug!(
                        "track unpublished kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    self.stop_track(&publication.sid().to_string());
                }
                // The snapshot below reads each participant's `is_speaking()`. Not the event's
                // list: the server sends only who changed, and the SDK (0.10.1) lists only the
                // active ones among those, so a speaker whose level held steady drops out of it
                // whenever someone else starts or stops.
                RoomEvent::ActiveSpeakersChanged { .. } => {}
                RoomEvent::TrackMuted {
                    participant,
                    publication,
                } => {
                    log::debug!(
                        "track muted kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    if publication.source() == TrackSource::Microphone
                        && matches!(&participant, Participant::Local(_))
                    {
                        self.on_local_mic_mute(publication.is_muted());
                    }
                }
                RoomEvent::TrackUnmuted {
                    participant,
                    publication,
                } => {
                    log::debug!(
                        "track unmuted kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    if publication.source() == TrackSource::Microphone
                        && matches!(&participant, Participant::Local(_))
                    {
                        self.on_local_mic_mute(publication.is_muted());
                    }
                }
                RoomEvent::ConnectionStateChanged(state) => {
                    log::debug!("livekit connection state={state:?}");
                }
                RoomEvent::ConnectionQualityChanged {
                    quality,
                    participant,
                } => {
                    let identity = participant.identity().to_string();
                    let quality = format!("{quality:?}");
                    if last_quality.get(&identity) != Some(&quality) {
                        log::debug!("livekit quality participant={identity} quality={quality}");
                        last_quality.insert(identity, quality);
                    }
                }
                RoomEvent::TokenRefreshed { token: fresh } => {
                    log::debug!("livekit token refreshed");
                    *token = fresh;
                }
                RoomEvent::Reconnecting => {
                    log::debug!("livekit reconnecting");
                    reconnecting_since.get_or_insert_with(tokio::time::Instant::now);
                    self.set_status(call, VoiceStatus::Reconnecting, None);
                }
                RoomEvent::Reconnected => {
                    log::debug!("livekit reconnected");
                    self.sdk_reconnects.fetch_add(1, Ordering::SeqCst);
                    reconnecting_since = None;
                    self.set_status(call, VoiceStatus::Connected, None);
                    // The SDK's full reconnect doesn't tell the new server session about tracks we
                    // subscribed to by hand, and every layer choice went with the old one.
                    lock(&self.applied_quality).clear();
                    self.apply_reception(true);
                    // The new server session may have another idea of what we may publish.
                    self.reconcile_in_background(room);
                    self.check_video_in_background(room);
                }
                RoomEvent::ParticipantPermissionChanged {
                    participant,
                    permission,
                } => {
                    if participant.identity() == room.local_participant().identity() {
                        self.own_permission_changed(room, permission.as_ref());
                    }
                }
                RoomEvent::Disconnected { reason } => {
                    log::debug!("livekit room disconnected reason={reason:?}");
                    log::info!("room disconnected: {reason:?}");
                    let our_own = reason == DisconnectReason::DuplicateIdentity
                        && lock(&self.abandoned).forgive(&room.name(), std::time::Instant::now());
                    if our_own {
                        log::info!("thrown out by a connect of ours that we gave up on: rejoining");
                    }
                    return if self.ends_the_call(reason) && !our_own {
                        RoomEnd::Ended(format!("{reason:?}"))
                    } else {
                        RoomEnd::Lost
                    };
                }
                _ => {}
            }
            self.publish_snapshot();
        }
    }

    /// Whether `reason` ends the call in progress for good, rather than losing it.
    fn ends_the_call(&self, reason: DisconnectReason) -> bool {
        server_meant_it(reason)
            || (reason == DisconnectReason::RoomClosed
                && self
                    .token_source
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .as_ref()
                    .is_some_and(|source| source.room_close_ends_call()))
    }

    fn start_audio_track(
        &self,
        track: RemoteAudioTrack,
        sid: String,
        participant: RemoteParticipant,
        source: AudioSource,
    ) {
        let identity = participant.identity().to_string();
        let input = self.mixer.add_input(&sid, &identity, source);
        let task = tokio::spawn(pump_track_audio(track, input));
        if let Some(old) = lock(&self.audio_tasks).insert(sid, task) {
            old.abort();
        }
    }

    fn stop_track(&self, sid: &str) {
        self.mixer.remove_input(sid);
        if let Some(task) = lock(&self.audio_tasks).remove(sid) {
            task.abort();
        }
        if let Some(pump) = lock(&self.video_pumps).remove(sid) {
            pump.task.abort();
            self.notify_track_ended(sid);
        }
        lock(&self.applied_quality).remove(sid);
    }

    fn notify_track_ended(&self, sid: &str) {
        if let Some(sink) = self
            .video_sink
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            sink.on_track_ended(sid);
        }
    }

    /// Everything tied to the room's tracks, but not the devices or what the user wants.
    fn clear_media(&self) {
        // A sound playing goes with the room it played into, and one starting doesn't start.
        self.cancel_soundboard();
        self.cancel_event_sounds();
        self.mixer.clear_inputs();
        for (_, task) in lock(&self.audio_tasks).drain() {
            task.abort();
        }
        let pumps: Vec<_> = lock(&self.video_pumps).drain().collect();
        for (sid, pump) in pumps {
            pump.task.abort();
            self.notify_track_ended(&sid);
        }
    }

    /// Makes the room's mic match what it lets us do: no publication where we may not speak
    /// (the SDK keeps a publication the server dropped, and the mic would show open to no one),
    /// one, muted if the mic should be closed, where we may. Dead camera, share and soundboard
    /// publications go too (the soundboard's grant, source `unknown`, goes with the mic's), but
    /// nothing of those restarts by itself.
    ///
    /// A publish the server refuses for lack of permission is no failure: the call goes on
    /// listening. Any other publish failure is.
    async fn reconcile_mic(&self, room: &Arc<Room>) -> Result<(), String> {
        let gate = lock(&self.mic_reconcile).clone();
        let _one_at_a_time = gate.lock().await;
        let is_current = || {
            self.current_room()
                .is_some_and(|current| Arc::ptr_eq(&current, room))
        };
        if !is_current() {
            return Ok(());
        }
        let local = room.local_participant();
        let refused = std::mem::take(&mut *lock(&self.refused));
        drop_refused_publications(&local, &refused).await;
        if !mic_permitted(room) {
            self.lose_mic();
            return Ok(());
        }
        let has_mic = has_mic_publication(room);
        let Some(source) = lock(&self.mic_source).clone() else {
            return Ok(());
        };
        if has_mic {
            return Ok(());
        }
        if self
            .fail_mic_publishes
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok()
        {
            return Err("the mic publish failed (test)".into());
        }
        let losses = self.mic_losses.load(Ordering::SeqCst);
        self.mic_publishes_started.fetch_add(1, Ordering::SeqCst);
        self.mic_publishes_in_flight.fetch_add(1, Ordering::SeqCst);
        let delay = self.delay_mic_publish_ms.swap(0, Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        let track =
            LocalAudioTrack::create_audio_track("microphone", RtcAudioSource::Native(source));
        let (max_bitrate, dtx) = lock(&self.wanted).preset.encoding();
        let published = local
            .publish_track(
                LocalTrack::Audio(track),
                TrackPublishOptions {
                    source: TrackSource::Microphone,
                    audio_encoding: Some(AudioEncoding { max_bitrate }),
                    dtx,
                    red: true,
                    ..Default::default()
                },
            )
            .await;
        self.mic_publishes_in_flight.fetch_sub(1, Ordering::SeqCst);
        // The permission can go while the publish is in flight (it then times out, or lands on
        // a server that has just dropped it): look again.
        let still_ours = is_current();
        // Lost and back during the publish: this track may be dead, and the reconcile of that
        // change, which waits for this one, publishes the next.
        let permitted = mic_permitted(room) && self.mic_losses.load(Ordering::SeqCst) == losses;
        match published {
            Ok(_) if still_ours && permitted => {
                // Muted or not as the mic should be; push-to-talk gets its key back.
                self.release_forced_mute();
                self.apply_mic_state();
                Ok(())
            }
            Ok(publication) => {
                if let Err(error) = local.unpublish_track(&publication.sid()).await {
                    log::warn!("taking down the mic published without permission failed: {error}");
                }
                if still_ours {
                    self.lose_mic();
                }
                Ok(())
            }
            Err(error) if still_ours && permitted => Err(error.to_string()),
            Err(error) => {
                log::debug!("the mic wasn't published, we may not speak: {error}");
                if still_ours {
                    self.lose_mic();
                }
                Ok(())
            }
        }
    }

    /// Reconciles from the event loop, which a publish (up to 10 s) must not block.
    fn reconcile_in_background(self: &Arc<Self>, room: &Arc<Room>) {
        let (this, room) = (self.clone(), room.clone());
        tokio::spawn(async move {
            if let Err(error) = this.reconcile_mic(&room).await {
                log::warn!("publishing the mic failed: {error}");
            }
            this.publish_snapshot();
        });
    }

    /// What the room lets us publish changed. Losing the mic shows at once: the mic is muted
    /// before the (possibly slow) reconcile gets its turn.
    ///
    /// Goes by the event's permission, not the room's latest: the right can be back by now, but
    /// the server has dropped the tracks all the same. The camera and the screen are the exception:
    /// events queue while a rejoin sets the room up, so they are judged by the rights that hold
    /// now, and published anew if the server may have dropped them.
    fn own_permission_changed(
        self: &Arc<Self>,
        room: &Arc<Room>,
        permission: Option<&livekit_protocol::ParticipantPermission>,
    ) {
        // First: a publish finishing meanwhile must see the loss.
        let lost = !may_publish(permission, ProtoSource::Microphone);
        if lost {
            self.mic_losses.fetch_add(1, Ordering::SeqCst);
        }
        let local = room.local_participant();
        let mut refused = refused_publications(&local, permission);
        let withdrawn = [TrackSource::Camera, TrackSource::Screenshare]
            .into_iter()
            .filter(|kind| !may_publish_source(permission, *kind));
        let (back, gone): (Vec<_>, Vec<_>) = withdrawn.partition(|kind| may_send(room, *kind));
        // Not the reconcile's to take down: it could take the one published anew.
        let publications = local.track_publications();
        refused.retain(|sid| {
            publications
                .get(sid)
                .is_none_or(|publication| match publication.source() {
                    TrackSource::ScreenshareAudio => !back.contains(&TrackSource::Screenshare),
                    source => !back.contains(&source),
                })
        });
        lock(&self.refused).extend(refused);
        if lost {
            self.lose_mic();
        }
        for kind in back {
            self.publish_anew_in_background(room, kind);
        }
        for kind in gone {
            // The reconcile below takes down its publication.
            self.lose_video(kind, not_allowed(kind));
        }
        self.reconcile_in_background(room);
    }

    /// The room is still ours and connected: what it refuses, it refuses for good.
    fn room_there(&self, room: &Arc<Room>) -> bool {
        room.connection_state() == ConnectionState::Connected && self.is_current(room)
    }

    fn slot(&self, kind: TrackSource) -> &Mutex<Option<LocalVideo>> {
        if kind == TrackSource::Camera {
            &self.camera
        } else {
            &self.screen
        }
    }

    fn lost(&self, kind: TrackSource) -> &Mutex<Option<&'static str>> {
        if kind == TrackSource::Camera {
            &self.camera_lost
        } else {
            &self.screen_lost
        }
    }

    /// The call takes the camera or the screen away: the capture is released at once, and the
    /// report says why.
    fn lose_video(&self, kind: TrackSource, why: &'static str) {
        let video = {
            let mut slot = lock(self.slot(kind));
            let video = slot.take();
            if video.is_some() {
                *lock(self.lost(kind)) = Some(why);
            }
            video
        };
        let Some(video) = video else {
            return;
        };
        log::info!("{kind:?} off: {why}");
        let sid = lock(&video.sid).take();
        drop(video);
        if kind == TrackSource::Screenshare {
            self.end_share();
        }
        if let Some(sid) = sid {
            self.notify_track_ended(&sid);
        }
        self.publish_snapshot();
    }

    /// What goes with a screen share, once its picture has.
    fn end_share(&self) {
        self.stop_system_audio();
        *lock(&self.screen_audio_failed) = None;
        *lock(&self.screen_codec_mismatch) = None;
        *lock(&self.share_bitrate_log) = diagnostics::ShareBitrateLog::default();
        *lock(&self.screen_codec) = None;
    }

    /// After the SDK's own reconnect. It republishes our tracks itself, under new sids after a
    /// full one, and only logs one that fails; it also brings back one we stopped while it had it
    /// down. The right to send video can have gone while we were away.
    fn check_video_in_background(self: &Arc<Self>, room: &Arc<Room>) {
        let (this, room) = (self.clone(), room.clone());
        tokio::spawn(async move {
            {
                // A publish under way finishes first.
                let publishing = this.video_publish.lock().await;
                if !this.room_there(&room) {
                    return;
                }
                for kind in [TrackSource::Camera, TrackSource::Screenshare] {
                    let running = lock(this.slot(kind))
                        .as_ref()
                        .map(|video| (video.sid.clone(), video.unanswered));
                    let Some((sid, unanswered)) = running else {
                        unpublish_source(&room, kind).await;
                        continue;
                    };
                    if !may_send(&room, kind) {
                        this.lose_video(kind, not_allowed(kind));
                        continue;
                    }
                    // One of the source stays: ours, or under the new sid the SDK gave it. The
                    // others are of captures stopped while it had them down.
                    let mut published = publication_sids(&room, kind);
                    let before = lock(&sid).clone();
                    let ours = published
                        .iter()
                        .position(|sid| before.as_deref() == Some(sid.to_string().as_str()))
                        .or((!published.is_empty()).then_some(0));
                    if let Some(index) = ours {
                        let now = published.remove(index).to_string();
                        *lock(&sid) = Some(now.clone());
                        if let Some(before) = before.filter(|before| *before != now) {
                            this.notify_track_ended(&before);
                        }
                        for stray in published {
                            if let Err(error) =
                                room.local_participant().unpublish_track(&stray).await
                            {
                                log::warn!("unpublishing {kind:?} failed: {error}");
                            }
                        }
                    } else if unanswered {
                        this.republish_video(&room, kind, false, &publishing).await;
                    } else {
                        this.lose_video(kind, not_republished(kind));
                    }
                }
            }
            this.settle_share_audio(&room, false, false).await;
            this.publish_snapshot();
        });
    }

    /// We may not speak: the mic shows muted and stays so when the right comes back (the user
    /// unmutes), as after a moderator's mute.
    fn lose_mic(&self) {
        self.force_mute();
        self.apply_mic_state();
        self.publish_snapshot();
    }

    /// We may speak again. In push-to-talk the bar's button doesn't unmute, so a `muted` the room
    /// set must not outlive the lift, or the key stays dead; the mic still opens only while the
    /// key is held. Otherwise the user unmutes.
    fn release_forced_mute(&self) {
        let mut wanted = lock(&self.wanted);
        // Outside push to talk the mic stays muted, and marked as the room's doing, until the
        // user unmutes.
        if !wanted.forced_mute || !wanted.ptt_mode {
            return;
        }
        wanted.forced_mute = false;
        // Undeafening restores this: it must not leave the key dead.
        wanted.muted_before_deafen = false;
        if !wanted.deafened {
            wanted.muted = false;
        }
    }

    /// Mutes the publication, for the SFU and other people's UIs, and closes the gate in front of
    /// the encoder, so a muted mic's audio isn't even handed to WebRTC.
    ///
    /// While the server has muted us (`server_muted`), the publication is never unmuted here and
    /// the gate stays shut: only the server's own unmute lifts it.
    fn apply_mic_state(&self) {
        // The SDK's mute and unmute spawn on the ambient runtime, and callers can be UI threads.
        let _enter = self.runtime.enter_started();
        let _one_at_a_time = lock(&self.mic_apply);
        let server_muted = self.server_muted.load(Ordering::SeqCst);
        let (open, threshold, ring) = {
            let wanted = lock(&self.wanted);
            let threshold = if wanted.ptt_mode {
                0
            } else {
                wanted.vad_threshold
            };
            let ring = u32::from(wanted.vad_threshold) | if wanted.ptt_mode { RING_PTT } else { 0 };
            (wanted.mic_open(), threshold, ring)
        };
        #[cfg(test)]
        {
            let pause = lock(&self.mic_apply_pause).take();
            if let Some(pause) = pause {
                pause();
            }
        }
        self.ring_config.store(ring, Ordering::Relaxed);
        self.mic_gate
            .store(open && !server_muted, Ordering::Relaxed);
        self.vad_threshold
            .store(u32::from(threshold), Ordering::Relaxed);
        let Some(room) = self.current_room() else {
            return;
        };
        let want_muted = !open || server_muted;
        // Recorded first, so `run_room` can tell our changes (and a state we hold, such as during
        // a server mute) from the server's.
        self.mic_asked_muted.store(want_muted, Ordering::SeqCst);
        for publication in room.local_participant().track_publications().values() {
            if publication.source() == TrackSource::Microphone
                && publication.is_muted() != want_muted
            {
                if want_muted {
                    publication.mute();
                } else {
                    publication.unmute();
                }
            }
        }
    }

    /// A mute or unmute of our mic's publication that we didn't ask for is the server's (the
    /// backend's `mutePublishedTrack`): the SDK applies it to the publication and reports it like
    /// ours. So: the publication is muted now but we last asked for it unmuted, or the other way
    /// round. (The SDK reports each of our changes more than once, and a late copy of ours finds
    /// the publication already changed back, so neither is mistaken for the server.) A server mute
    /// while we have it muted anyway isn't seen here; core's presence covers it
    /// (`set_server_muted`). LiveKit refuses a server *unmute* unless `room.enable_remote_unmute`
    /// is set, so usually only the mute is seen.
    fn on_local_mic_mute(&self, now_muted: bool) {
        let asked_muted = self.mic_asked_muted.load(Ordering::SeqCst);
        if now_muted == asked_muted {
            return;
        }
        log::info!(
            "the server {} our mic",
            if now_muted { "muted" } else { "unmuted" }
        );
        self.apply_server_mute(now_muted);
    }

    fn force_mute(&self) {
        lock(&self.wanted).force_mute();
    }

    /// A server mute mutes the mic as the user's mute does (the web's `setMicrophoneEnabled(false)`)
    /// and holds the publication muted and the gate shut until it's lifted. Lifting it leaves the
    /// mic muted: the user unmutes.
    fn apply_server_mute(&self, server_muted: bool) {
        self.server_muted.store(server_muted, Ordering::SeqCst);
        if server_muted {
            self.force_mute();
        } else if self.current_room().is_none_or(|room| mic_permitted(&room)) {
            self.release_forced_mute();
        }
        self.apply_mic_state();
        self.publish_snapshot();
    }

    /// `{ isDeafened }` in the participant metadata is what the web client's tiles read.
    fn send_deafen_metadata(&self) {
        let Some(room) = self.current_room() else {
            return;
        };
        let deafened = lock(&self.wanted).deafened;
        let local = room.local_participant();
        let mut metadata: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&local.metadata()).unwrap_or_default();
        metadata.insert("isDeafened".into(), deafened.into());
        let text = serde_json::Value::Object(metadata).to_string();
        self.runtime.handle().spawn(async move {
            if let Err(error) = local.set_metadata(text).await {
                // Tokens without `canUpdateOwnMetadata` land here. Only other people's badges suffer.
                log::warn!("couldn't publish deafen state: {error}");
            }
        });
    }

    /// Subscribes, pauses and unsubscribes by `semaphore_core::reception`: every mic and the
    /// soundboard; a camera, a screen and the screen's audio only while watched, video flowing only
    /// while a tile shows it. `resubscribe`: a new room or a full reconnect, after which the server
    /// knows nothing of what we subscribed to by hand, so everything wanted is asked for again.
    fn apply_reception(&self, resubscribe: bool) {
        let _one_at_a_time = lock(&self.reception);
        let Some(room) = self.current_room() else {
            return;
        };
        let (demands, watched) = {
            let wanted = lock(&self.wanted);
            (wanted.demands.clone(), wanted.watched.clone())
        };
        let publications: Vec<(String, RemoteTrackPublication)> = room
            .remote_participants()
            .values()
            .flat_map(|participant| {
                let identity = participant.identity().to_string();
                participant
                    .track_publications()
                    .into_values()
                    .map(move |publication| (identity.clone(), publication))
            })
            .collect();
        let tracks: Vec<RemoteTrackInfo> = publications
            .iter()
            .map(|(identity, publication)| RemoteTrackInfo {
                identity: identity.clone(),
                track_sid: publication.sid().to_string(),
                name: publication.name(),
                source: remote_source(publication.source()),
                video: publication.kind() == TrackKind::Video,
            })
            .collect();
        let shown: Vec<VideoDemand> = demands.values().cloned().collect();
        let answers = reception(&tracks, &watched, &shown);
        let mut stop = Vec::new();
        let mut applied = lock(&self.applied_quality);
        for ((_, publication), answer) in publications.iter().zip(answers) {
            let sid = publication.sid().to_string();
            let video = publication.kind() == TrackKind::Video;
            match answer {
                Reception::Receive => {
                    if resubscribe || !publication.is_desired() {
                        publication.set_subscribed(true);
                    }
                    let Some(demand) = demands.get(&sid).filter(|_| video) else {
                        continue;
                    };
                    if publication.is_subscribed() && !publication.is_enabled() {
                        publication.set_enabled(true);
                        // SDK: re-enabling sends the track's full dimensions, which resets the
                        // SFU to the top layer, so the choice below must go out again after it.
                        applied.remove(&sid);
                    }
                    if !publication.simulcasted() {
                        continue;
                    }
                    let TrackDimension(width, height) = publication.dimension();
                    let quality = layer_for(
                        width,
                        height,
                        demand.width_px,
                        demand.height_px,
                        demand.focused,
                    );
                    if applied.get(&sid) != Some(&quality) {
                        publication.set_video_quality(quality);
                        applied.insert(sid, quality);
                    }
                }
                Reception::Pause => {
                    // Pause rather than unsubscribe: a watched tile flaps as a strip scrolls, and
                    // resuming is one signal message, against a renegotiation.
                    if publication.is_subscribed() && publication.is_enabled() {
                        publication.set_enabled(false);
                    } else if resubscribe && publication.is_desired() {
                        publication.set_subscribed(true);
                    }
                    applied.remove(&sid);
                }
                Reception::Drop => {
                    if publication.is_desired() || publication.is_subscribed() {
                        publication.set_subscribed(false);
                    }
                    applied.remove(&sid);
                    stop.push(sid);
                }
            }
        }
        drop(applied);
        for sid in stop {
            let receiving = lock(&self.audio_tasks).contains_key(&sid)
                || lock(&self.video_pumps).contains_key(&sid);
            if receiving {
                self.stop_track(&sid);
            }
        }
    }

    fn start_audio(&self, mic_tx: mpsc::Sender<Vec<i16>>) {
        let processing = *lock(&self.processing);
        let apm = Arc::new(Apm::new(processing));
        *lock(&self.apm) = Some(apm.clone());
        self.mixer.set_apm(Some(apm));
        {
            // A new call starts on the chosen devices, whatever the last call saw go away.
            let mut wanted = lock(&self.wanted);
            wanted.input_gone = false;
            wanted.output_gone = false;
        }
        *lock(&self.mic_tx) = Some(mic_tx.clone());
        self.open_output(&mic_tx);
        self.open_input(mic_tx);
    }

    fn stop_audio(&self) {
        let mut call = lock(&self.mic_tx);
        *call = None;
        *lock(&self.input_stream) = None;
        self.local_speaking.store(false, Ordering::Relaxed);
        *lock(&self.output_stream) = None;
        *lock(&self.mic_source) = None;
        // Nothing of this call's is left to try again, or to say.
        self.input_lost.store(false, Ordering::Relaxed);
        self.output_lost.store(false, Ordering::Relaxed);
        *lock(&self.input_error) = None;
        *lock(&self.output_error) = None;
        drop(call);
        self.mixer.set_apm(None);
        *lock(&self.apm) = None;
    }

    fn open_input(&self, mic_tx: mpsc::Sender<Vec<i16>>) {
        let device = {
            let wanted = lock(&self.wanted);
            wanted.input_device.clone().filter(|_| !wanted.input_gone)
        };
        // A retry of a stream that is already failing says nothing new.
        let retry = lock(&self.input_error).is_some();
        if !retry {
            log::debug!("audio device pick kind=input default={}", device.is_none());
        }
        let open = |device: Option<&str>| {
            let mic_tx = mic_tx.clone();
            let gate = self.mic_gate.clone();
            let apm = lock(&self.apm).clone();
            let render_latency = self.render_latency.clone();
            let lost = self.input_lost.clone();
            let on_error: ErrorCallback = Arc::new(move |error| {
                log::warn!("mic stream lost: {error}");
                lost.store(true, Ordering::Relaxed);
            });
            let mut chunker = Chunker::new();
            let threshold = self.vad_threshold.clone();
            let mut level = VoiceLevel::default();
            let mut vad = VadGate::default();
            let ring_config = self.ring_config.clone();
            let mut ring = SpeakingIndicator::default();
            let speaking = self.local_speaking.clone();
            let speaking_changed = self.local_speaking_changed.clone();
            self.io.open_input(
                device,
                Box::new(move |samples, capture_latency| {
                    let delay = capture_latency + render_latency.load(Ordering::Relaxed);
                    chunker.push(samples, |frame| {
                        // Always through the APM, so the echo canceller stays converged during mute.
                        if let Some(apm) = &apm {
                            apm.process_capture(frame, delay);
                        }
                        // The web gates on what it would send, after processing; so does this.
                        let threshold = threshold.load(Ordering::Relaxed) as u8;
                        let level = level.push(frame);
                        let voiced = threshold == 0 || vad.step(level, threshold);
                        let open = gate.load(Ordering::Relaxed);
                        let config = ring_config.load(Ordering::Relaxed);
                        let shown =
                            ring.step(level, open, config & RING_PTT != 0, (config & 0xff) as u8);
                        if speaking.swap(shown, Ordering::Relaxed) != shown {
                            speaking_changed.notify_one();
                        }
                        if open && voiced {
                            // Never block the device thread: a full queue drops 10 ms instead.
                            let _ = mic_tx.try_send(frame.to_vec());
                        }
                    });
                }),
                on_error,
            )
        };
        let mut result = open(device.as_deref());
        if device.is_some() && result.is_err() {
            // The chosen device is listed but won't open (busy, no config): the default.
            {
                // Unless another was picked while this one was opening: that one isn't gone.
                let mut wanted = lock(&self.wanted);
                if wanted.input_device == device {
                    wanted.input_gone = true;
                }
            }
            if !retry {
                log::warn!("chosen mic failed to open, using the default");
            }
            result = open(None);
        }
        self.record_stream(result, &self.input_stream, "microphone", &mic_tx);
    }

    fn open_output(&self, call: &mpsc::Sender<Vec<i16>>) {
        let device = {
            let wanted = lock(&self.wanted);
            wanted.output_device.clone().filter(|_| !wanted.output_gone)
        };
        // A retry of a stream that is already failing says nothing new.
        let retry = lock(&self.output_error).is_some();
        if !retry {
            log::debug!("audio device pick kind=output default={}", device.is_none());
        }
        let open = |device: Option<&str>| {
            let mixer = self.mixer.clone();
            let render_latency = self.render_latency.clone();
            let lost = self.output_lost.clone();
            let on_error: ErrorCallback = Arc::new(move |error| {
                log::warn!("speaker stream lost: {error}");
                lost.store(true, Ordering::Relaxed);
            });
            self.io.open_output(
                device,
                Box::new(move |out, latency| {
                    render_latency.store(latency, Ordering::Relaxed);
                    mixer.render(out);
                }),
                on_error,
            )
        };
        let mut result = open(device.as_deref());
        if device.is_some() && result.is_err() {
            // The chosen device is listed but won't open (busy, no config): the default.
            {
                // Unless another was picked while this one was opening: that one isn't gone.
                let mut wanted = lock(&self.wanted);
                if wanted.output_device == device {
                    wanted.output_gone = true;
                }
            }
            if !retry {
                log::warn!("chosen speakers failed to open, using the default");
            }
            result = open(None);
        }
        self.record_stream(result, &self.output_stream, "speakers", call);
    }

    /// A call with no sound card still shows video and chat, so this reports rather than fails. A
    /// stream that didn't open is marked lost again: the next device poll tries it.
    fn record_stream(
        &self,
        result: Result<AudioStream, String>,
        slot: &Mutex<Option<AudioStream>>,
        what: &str,
        call: &mpsc::Sender<Vec<i16>>,
    ) {
        let (failure, lost) = if std::ptr::eq(slot, &self.input_stream) {
            (&self.input_error, &self.input_lost)
        } else {
            (&self.output_error, &self.output_lost)
        };
        {
            let current = lock(&self.mic_tx);
            // The call ended while the device was opening: neither its stream (dropping it closes
            // it) nor its failure is this call's.
            if !current.as_ref().is_some_and(|tx| tx.same_channel(call)) {
                return;
            }
            match result {
                Ok(stream) => {
                    *lock(slot) = Some(stream);
                    *lock(failure) = None;
                }
                Err(error) => {
                    let error = format!("{what}: {error}");
                    let mut failure = lock(failure);
                    if failure.as_ref() != Some(&error) {
                        log::warn!("couldn't open {error}");
                        *failure = Some(error);
                    }
                    *lock(slot) = None;
                    lost.store(true, Ordering::Relaxed);
                }
            }
        }
        // One field for both: the mic's first, and either's stays while the other opens.
        self.update_snapshot(|snapshot| {
            let input = lock(&self.input_error).clone();
            snapshot.audio_error = input.or_else(|| lock(&self.output_error).clone());
        });
    }

    /// Reopens what the user just changed. Doesn't wait for a run already opening devices: that
    /// run goes round again, so the newest pick is the one that stays.
    fn reopen_now(&self) {
        self.reopen_asked.store(true, Ordering::SeqCst);
        self.reopen_lost_streams();
    }

    /// One run at a time. A retry that finds one at work leaves its streams marked lost for the
    /// next poll.
    fn reopen_lost_streams(&self) {
        loop {
            {
                let _one = match self.reopening.try_lock() {
                    Ok(guard) => guard,
                    Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                    Err(TryLockError::WouldBlock) => return,
                };
                self.reopen_asked.store(false, Ordering::SeqCst);
                self.open_lost_streams();
            }
            // Asked while this ran, or just as it let go.
            if !self.reopen_asked.load(Ordering::SeqCst) {
                return;
            }
        }
    }

    fn open_lost_streams(&self) {
        // The call is read for each half: it can have changed while the mic was opening. A flag
        // is used up with no call too: the next one opens both streams itself.
        if self.input_lost.swap(false, Ordering::Relaxed) {
            *lock(&self.input_stream) = None;
            let call = lock(&self.mic_tx).clone();
            if let Some(tx) = call {
                self.open_input(tx);
            }
        }
        if self.output_lost.swap(false, Ordering::Relaxed) {
            let call = lock(&self.mic_tx).clone();
            if let Some(tx) = call {
                *lock(&self.output_stream) = None;
                self.open_output(&tx);
            }
        }
    }

    /// Our own ring flipped on the mic's thread: the view says so. One wake-up may stand for
    /// several flips; the snapshot reads the latest.
    async fn watch_ring(self: Arc<Self>) {
        loop {
            self.local_speaking_changed.notified().await;
            self.publish_snapshot();
        }
    }

    /// Hot-plug. Neither cpal nor the SDK has a device-changed event we can trust everywhere, so
    /// this polls: a plugged-in headset shows in the list within `device_poll`, and if the device
    /// in use goes away the call falls back to the system default, and goes back to the chosen
    /// one when it returns (`apply_devices`).
    async fn watch_devices(self: Arc<Self>) {
        let mut interval = tokio::time::interval(self.device_poll);
        let mut watch = DeviceWatch::default();
        loop {
            interval.tick().await;
            let io = self.io.clone();
            let Ok(Ok(devices)) = tokio::task::spawn_blocking(move || io.devices()).await else {
                continue;
            };
            self.apply_devices(&mut watch, devices);
        }
    }

    /// One poll's list of devices: what the call does about it.
    ///
    /// - The chosen device is gone: its stream moves to the default at once (the choice is kept).
    /// - The chosen device is back: the stream returns to it once it has been listed on
    ///   `DEVICE_BACK_POLLS` polls in a row, so a headset that drops in and out doesn't restart
    ///   the stream each time. Only the chosen device's return matters: another device coming
    ///   and going touches nothing.
    /// - The system default moved: a stream on "the default" (chosen, or fallen back to) moves
    ///   with it.
    fn apply_devices(&self, watch: &mut DeviceWatch, devices: AudioDevices) {
        let default_changed = watch.last.as_ref().is_some_and(|previous| {
            default_of(&previous.inputs) != default_of(&devices.inputs)
                || default_of(&previous.outputs) != default_of(&devices.outputs)
        });
        {
            let mut wanted = lock(&self.wanted);
            let wanted = &mut *wanted;
            let input = track_choice(
                wanted.input_device.as_deref(),
                &mut wanted.input_gone,
                &mut watch.input_back,
                &devices.inputs,
            );
            let output = track_choice(
                wanted.output_device.as_deref(),
                &mut wanted.output_gone,
                &mut watch.output_back,
                &devices.outputs,
            );
            if input != ChoiceChange::None {
                log::info!("the chosen mic is {input:?}");
                self.input_lost.store(true, Ordering::Relaxed);
            }
            if output != ChoiceChange::None {
                log::info!("the chosen speakers are {output:?}");
                self.output_lost.store(true, Ordering::Relaxed);
            }
            if default_changed {
                log::debug!("audio default device changed");
                // A stream on "the default" must move when the default does.
                if wanted.input_device.is_none() || wanted.input_gone {
                    self.input_lost.store(true, Ordering::Relaxed);
                }
                if wanted.output_device.is_none() || wanted.output_gone {
                    self.output_lost.store(true, Ordering::Relaxed);
                }
            }
        }
        if watch.last.as_ref() != Some(&devices) {
            self.update_snapshot(|snapshot| snapshot.devices = devices.clone());
            watch.last = Some(devices);
        }
        self.reopen_lost_streams();
    }

    /// Says what `call` is doing, with its number written in the same report: a reader can never
    /// see this call's number on a status the call it replaced left behind.
    fn set_status(&self, call: u64, status: VoiceStatus, error: Option<String>) {
        self.update_snapshot(|snapshot| {
            snapshot.call = call;
            snapshot.voice.status = status;
            if status == VoiceStatus::Connected {
                snapshot.last_error = None;
            } else if error.is_some() {
                snapshot.last_error = error;
            }
        });
        self.publish_snapshot();
    }

    fn update_snapshot(&self, change: impl FnOnce(&mut MediaSnapshot)) {
        let changed = self.snapshot.send_if_modified(|snapshot| {
            let before = snapshot.clone();
            change(snapshot);
            snapshot.voice.reconnect_attempt = snapshot.rejoin_attempt;
            snapshot.voice.error = snapshot.last_error.clone();
            before != *snapshot
        });
        if changed {
            self.notify_view_changed();
        }
    }

    fn notify_view_changed(&self) {
        if let Some(sink) = self
            .event_sink
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            sink.on_event(CoreEvent::ViewChanged {
                view: ViewKey::Voice,
            });
        }
    }

    /// Rebuilds the view from the room. Cheap enough to do per event, and it can't drift.
    fn publish_snapshot(&self) {
        let room = self.current_room();
        let wanted_muted;
        let wanted_deafened;
        let ring_from_server;
        let forced_mute;
        {
            let wanted = lock(&self.wanted);
            wanted_muted = !wanted.mic_open();
            wanted_deafened = wanted.deafened;
            ring_from_server = ring_follows_server(wanted.ptt_mode, wanted.vad_threshold);
            forced_mute = wanted.forced_mute;
        }
        let server_muted = self.server_muted.load(Ordering::SeqCst);
        // With no threshold there is nothing on our side to tell speech from a mic's noise floor,
        // which is always above silence: the ring is the server's word, as everyone else's ring
        // of us is. Otherwise the mic's thread decides, and catches up within 10 ms. Either way a
        // mute shows at once.
        let mic_says_speaking = |room: &Room| {
            if ring_from_server {
                room.local_participant().is_speaking()
            } else {
                self.local_speaking.load(Ordering::Relaxed)
            }
        };
        let local_media = self.local_media(room.as_deref());
        let (own_camera, own_screen) = room
            .as_deref()
            .map(|room| self.local_tracks(room))
            .unwrap_or_default();
        self.update_snapshot(|snapshot| {
            snapshot.voice.muted = wanted_muted;
            snapshot.voice.deafened = wanted_deafened;
            snapshot.voice.local = local_media;
            // A mute the room applied and the user hasn't undone, which push to talk's `muted`
            // doesn't tell apart: core keeps it over a lost call.
            snapshot.voice.server_muted = server_muted || forced_mute;
            let Some(room) = &room else {
                snapshot.voice.participants.clear();
                // A rejoin is still this call, in this channel.
                if snapshot.voice.status != VoiceStatus::Reconnecting {
                    snapshot.voice.channel_id = None;
                }
                snapshot.quality.clear();
                snapshot.local_quality = ConnectionQualityView::Unknown;
                return;
            };
            snapshot.voice.channel_id = Some(room.name());
            let local = room.local_participant();
            let local_identity = local.identity().to_string();
            let local_speaking = mic_says_speaking(room) && !wanted_muted && !server_muted;
            let mut people = vec![ParticipantView {
                identity: local_identity.clone(),
                user: user_view(&local_identity, &local.name()),
                is_self: true,
                speaking: local_speaking,
                muted: wanted_muted,
                deafened: wanted_deafened,
                camera: own_camera,
                screen_share: own_screen,
                screen_share_audio: false,
                quality: quality_view(local.connection_quality()),
                // Presence knows a server mute and core merges it; the engine also sees its own.
                server_muted,
                volume_percent: 100,
                screen_share_volume_percent: 100,
                // Only voice presence says.
                can_moderate: None,
            }];
            snapshot.local_quality = quality_view(local.connection_quality());
            snapshot.quality.clear();
            let mut remote: Vec<ParticipantView> = room
                .remote_participants()
                .values()
                .map(|participant| {
                    let identity = participant.identity().to_string();
                    snapshot.quality.insert(
                        identity.clone(),
                        quality_view(participant.connection_quality()),
                    );
                    remote_view(participant, participant.is_speaking(), identity)
                })
                .collect();
            remote.sort_by(|a, b| a.identity.cmp(&b.identity));
            people.extend(remote);
            snapshot.voice.participants = people;
        });
    }
}

/// Why a rejoin stopped without a room.
#[derive(Debug, PartialEq, Eq)]
enum RejoinEnd {
    /// We asked to leave.
    Left,
    /// It's hopeless, and this says why: the call ends.
    GaveUp(String),
}

/// Returns once the call is being left.
async fn asked_to_leave(leave: &mut watch::Receiver<bool>) {
    let _ = leave.wait_for(|left| *left).await;
}

/// A connected room nobody has taken yet: closed if nobody does.
struct Unclaimed(Option<(Room, mpsc::UnboundedReceiver<RoomEvent>)>);

impl Drop for Unclaimed {
    fn drop(&mut self) {
        if let Some((room, _)) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let _ = room.close().await;
            });
        }
    }
}

/// Closes a room we're abandoning, then says how `run_room` ends: `Lost` (rejoin), or `Left` if
/// the user hung up meanwhile.
///
/// The close must finish: only its end (`RtcEngine::close`) cancels the SDK's own reconnect, and an
/// SDK reconnect that succeeded later would join a second session as us and throw the rejoined one
/// out (`DuplicateIdentity`, which ends the call). So it runs as its own task, never dropped: a
/// close stuck on a dead connection goes on in the background while the rejoin starts after 10 s,
/// and hanging up isn't held up by it at all.
async fn close_lost(room: &Arc<Room>, leave: &mut watch::Receiver<bool>) -> RoomEnd {
    let room = room.clone();
    let closing = tokio::spawn(async move {
        let _ = room.close().await;
    });
    tokio::select! {
        closed = tokio::time::timeout(Duration::from_secs(10), closing) => {
            if closed.is_err() {
                log::warn!("closing the lost room takes over 10 s; it goes on in the background");
            }
            RoomEnd::Lost
        }
        () = asked_to_leave(leave) => RoomEnd::Left,
    }
}

/// How long after a call ends the engine keeps watching for the WebRTC runtime to go. Past a
/// lost room's background close, it goes within a second.
const RELEASE_WATCH: Duration = Duration::from_secs(120);
/// How often it looks.
const RELEASE_POLL: Duration = Duration::from_secs(1);

/// Hands what the call freed back to the OS: glibc keeps a thread's freed memory in its arena, and
/// a call's WebRTC threads are gone by now. A few milliseconds. Whether there was a trim to do
/// (glibc only).
fn trim_allocator() -> bool {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: `malloc_trim` takes each arena's lock itself and only releases free pages.
        let released = unsafe { libc::malloc_trim(0) } == 1;
        log::info!("allocator trim after a call: released {released}");
        true
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    false
}

#[derive(Debug, PartialEq, Eq)]
enum RoomEnd {
    /// We asked to leave.
    Left,
    /// The network or the server failed: worth rejoining.
    Lost,
    /// Someone decided this: rejoining would fight them.
    Ended(String),
}

/// A kick has to stick, a deleted room is gone, and with a second session for the same user, the
/// two clients would otherwise take turns throwing each other out forever. The web's list exactly
/// (`useVoiceForegroundResync`'s `FINAL_DISCONNECT_REASONS`). Everything else rejoins:
/// `ClientInitiated` here was never ours (our own leave ends the room as `RoomEnd::Left` before
/// any event), and `RoomClosed` is a room that emptied, e.g. when everyone in it lost the
/// server at once: rejoining opens it again. A DM call is the exception
/// ([`EngineInner::ends_the_call`]): joining its empty room starts a new call, which rings.
fn server_meant_it(reason: DisconnectReason) -> bool {
    matches!(
        reason,
        DisconnectReason::DuplicateIdentity
            | DisconnectReason::ParticipantRemoved
            | DisconnectReason::RoomDeleted
    )
}

/// How many polls in a row a chosen device must be listed before the call goes back to it.
const DEVICE_BACK_POLLS: u8 = 2;

/// What `watch_devices` remembers between polls.
#[derive(Default)]
struct DeviceWatch {
    last: Option<AudioDevices>,
    /// Polls in a row the chosen mic has been listed again since it went.
    input_back: u8,
    output_back: u8,
}

/// What a poll did to the chosen device's standing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChoiceChange {
    None,
    /// It was listed and isn't now.
    Gone,
    /// It has been listed again, steadily.
    Back,
}

/// Updates `gone` from this poll's list for the device the user chose (`None`: the default,
/// nothing to track).
fn track_choice(
    chosen: Option<&str>,
    gone: &mut bool,
    back_polls: &mut u8,
    listed: &[crate::audio::AudioDevice],
) -> ChoiceChange {
    let Some(id) = chosen else {
        *gone = false;
        *back_polls = 0;
        return ChoiceChange::None;
    };
    let present = listed.iter().any(|device| device.id == id);
    match (present, *gone) {
        (false, false) => {
            *gone = true;
            *back_polls = 0;
            ChoiceChange::Gone
        }
        (true, true) => {
            *back_polls += 1;
            if *back_polls >= DEVICE_BACK_POLLS {
                *gone = false;
                *back_polls = 0;
                ChoiceChange::Back
            } else {
                ChoiceChange::None
            }
        }
        // Still away: a glitch's return doesn't count.
        (false, true) => {
            *back_polls = 0;
            ChoiceChange::None
        }
        (true, false) => ChoiceChange::None,
    }
}

fn default_of(devices: &[crate::audio::AudioDevice]) -> Option<&str> {
    devices
        .iter()
        .find(|device| device.is_default)
        .map(|device| device.id.as_str())
}

fn jitter_percent(low: u32, high: u32) -> u32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    low + nanos % (high - low + 1)
}

fn user_view(identity: &str, name: &str) -> UserView {
    UserView {
        id: identity.to_owned(),
        username: identity.to_owned(),
        display_name: (!name.is_empty()).then(|| name.to_owned()),
        avatar_file_id: None,
    }
}

fn remote_source(source: TrackSource) -> RemoteSource {
    match source {
        TrackSource::Microphone => RemoteSource::Microphone,
        TrackSource::Camera => RemoteSource::Camera,
        TrackSource::Screenshare => RemoteSource::ScreenShare,
        TrackSource::ScreenshareAudio => RemoteSource::ScreenShareAudio,
        TrackSource::Unknown => RemoteSource::Unknown,
    }
}

/// The mixer's gains: a person's mic, the audio of their screen share, and their `soundboard`
/// track (which the soundboard's volume and mute apply to). A track with no source plays as the
/// mic (nobody sets its volume).
fn audio_source_of(name: &str, source: TrackSource) -> AudioSource {
    if name == soundboard::TRACK_NAME {
        return AudioSource::Soundboard;
    }
    match source {
        TrackSource::ScreenshareAudio => AudioSource::ScreenShare,
        _ => AudioSource::Microphone,
    }
}

fn remote_view(
    participant: &RemoteParticipant,
    speaking: bool,
    identity: String,
) -> ParticipantView {
    let mut mic_live = false;
    let mut camera = None;
    let mut screen_share = None;
    let mut screen_share_audio = false;
    for (sid, publication) in participant.track_publications() {
        let TrackDimension(width, height) = publication.dimension();
        let video = || VideoTrackView {
            track_sid: sid.to_string(),
            width,
            height,
        };
        match publication.source() {
            TrackSource::Microphone => mic_live = !publication.is_muted(),
            TrackSource::Camera if !publication.is_muted() => camera = Some(video()),
            TrackSource::Screenshare if !publication.is_muted() => screen_share = Some(video()),
            TrackSource::ScreenshareAudio if !publication.is_muted() => screen_share_audio = true,
            _ => {}
        }
    }
    let deafened = serde_json::from_str::<serde_json::Value>(&participant.metadata())
        .ok()
        .and_then(|metadata| metadata.get("isDeafened")?.as_bool())
        .unwrap_or(false);
    ParticipantView {
        user: user_view(&identity, &participant.name()),
        identity,
        is_self: false,
        speaking,
        muted: !mic_live,
        deafened,
        camera,
        screen_share,
        screen_share_audio,
        quality: quality_view(participant.connection_quality()),
        server_muted: false,
        volume_percent: 100,
        screen_share_volume_percent: 100,
        // Only voice presence says.
        can_moderate: None,
    }
}

async fn pump_mic(source: NativeAudioSource, mut frames: mpsc::Receiver<Vec<i16>>) {
    while let Some(data) = frames.recv().await {
        let frame = AudioFrame {
            data: Cow::Owned(data),
            sample_rate: SAMPLE_RATE,
            num_channels: 1,
            samples_per_channel: FRAME_SAMPLES as u32,
        };
        if let Err(error) = source.capture_frame(&frame).await {
            log::warn!("mic frame refused: {error}");
        }
    }
}

/// 50 ms: enough to ride out one late capture quantum, and libwebrtc sends silence when it runs dry.
const SYSTEM_AUDIO_QUEUE_MS: u32 = 50;

async fn pump_system_audio(source: NativeAudioSource, mut frames: mpsc::Receiver<Vec<i16>>) {
    while let Some(data) = frames.recv().await {
        let frame = AudioFrame {
            data: Cow::Owned(data),
            sample_rate: SAMPLE_RATE,
            num_channels: SYSTEM_AUDIO_CHANNELS as u32,
            samples_per_channel: (STEREO_FRAME_SAMPLES / SYSTEM_AUDIO_CHANNELS) as u32,
        };
        if let Err(error) = source.capture_frame(&frame).await {
            log::warn!("system audio frame refused: {error}");
        }
    }
}

/// The web client's `SCREEN_SHARE_AUDIO_PUBLISH_OPTIONS`: 128 kbps, no DTX (it would gate quiet
/// passages), RED on.
async fn publish_system_audio(
    room: &Room,
    source: NativeAudioSource,
) -> Result<TrackSid, PublishError> {
    let track =
        LocalAudioTrack::create_audio_track("screen_share_audio", RtcAudioSource::Native(source));
    let publication = room
        .local_participant()
        .publish_track(
            LocalTrack::Audio(track),
            TrackPublishOptions {
                source: TrackSource::ScreenshareAudio,
                audio_encoding: Some(AudioEncoding {
                    max_bitrate: 128_000,
                }),
                dtx: false,
                red: true,
                ..Default::default()
            },
        )
        .await?;
    Ok(publication.sid())
}

/// The web's soundboard track: `Source.Unknown`, found by its name; no DTX or RED, as there.
async fn publish_soundboard(room: &Room, source: NativeAudioSource) -> Result<(), String> {
    let track =
        LocalAudioTrack::create_audio_track(soundboard::TRACK_NAME, RtcAudioSource::Native(source));
    room.local_participant()
        .publish_track(
            LocalTrack::Audio(track),
            TrackPublishOptions {
                source: TrackSource::Unknown,
                dtx: false,
                red: false,
                ..Default::default()
            },
        )
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn soundboard_published(room: &Room) -> bool {
    room.local_participant()
        .track_publications()
        .values()
        .any(|publication| publication.name() == soundboard::TRACK_NAME)
}

async fn pump_track_audio(track: RemoteAudioTrack, mut input: MixerInput) {
    let mut stream = NativeAudioStream::new(track.rtc_track(), SAMPLE_RATE as i32, 1);
    while let Some(frame) = stream.next().await {
        input.push(&frame.data);
    }
}

/// The soundboard, and what the debug panel reads.
impl Inner {
    fn soundboard_generation(&self) -> u64 {
        let _playing = lock(&self.soundboard);
        self.soundboard_generation.load(Ordering::SeqCst)
    }

    /// Publishes the `soundboard` track into `room` unless it's there already, or `room` goes
    /// first: then the next one's setup does.
    async fn ensure_soundboard_track(
        &self,
        room: &Arc<Room>,
        source: NativeAudioSource,
    ) -> Result<(), String> {
        let _once = self.soundboard_publish.lock().await;
        if soundboard_published(room) {
            return Ok(());
        }
        let publish = async {
            self.held(TestPoint::SoundboardPublish).await;
            publish_soundboard(room, source).await
        };
        self.while_in(room, publish).await.unwrap_or(Ok(()))
    }

    /// Stops what plays and cancels a play still starting. True if one was playing.
    fn cancel_soundboard(&self) -> bool {
        let mut playing = lock(&self.soundboard);
        self.soundboard_generation.fetch_add(1, Ordering::SeqCst);
        let Some(stopped) = playing.take() else {
            return false;
        };
        stopped.task.abort();
        self.mixer.remove_input(SOUNDBOARD_MONITOR);
        true
    }

    /// `generation` is `soundboard_generation()` when the play was asked for.
    async fn play_soundboard(
        self: Arc<Self>,
        generation: u64,
        sound_id: String,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        let _one_at_a_time = self.soundboard_ops.lock().await;
        let room = self.current_room().ok_or("not in a call")?;
        let cached = lock(&self.sounds).get(&sound_id);
        let sound = match cached {
            Some(sound) => sound,
            None => {
                let decoder = self.sound_decoder.clone();
                let sound = tokio::task::spawn_blocking(move || {
                    soundboard::decode(&bytes, decoder.as_deref())
                })
                .await
                .map_err(|error| error.to_string())??;
                lock(&self.sounds).insert(sound_id.clone(), sound.clone());
                sound
            }
        };
        let source = {
            let mut source = lock(&self.soundboard_source);
            // Decoding can outlast the call, whose end drops this source.
            if self
                .current_room()
                .is_none_or(|current| !Arc::ptr_eq(&current, &room))
            {
                return Err("the call ended while the sound was starting".into());
            }
            source
                .get_or_insert_with(|| {
                    // 100 ms of queue, as the mic: the pacing is ours, so it stays near empty.
                    NativeAudioSource::new(AudioSourceOptions::default(), SAMPLE_RATE, 1, 100)
                })
                .clone()
        };
        let fresh = !soundboard_published(&room);
        self.ensure_soundboard_track(&room, source.clone())
            .await
            .map_err(|error| format!("the call refused the soundboard: {error}"))?;
        // Listeners subscribe to a new track before the clip starts, or lose its beginning. The
        // checks below see a stop or a leave that came during the wait.
        if fresh {
            tokio::time::sleep(SOUNDBOARD_SUBSCRIBE_WAIT).await;
        }
        {
            // The checks, the start and the record all under this lock, which a stop and a leave
            // (`clear_media`) take too: either they see this sound and stop it, or it sees them.
            // Held while spawning, too, so a sound that ends at once can't end before it's
            // recorded.
            let mut playing = lock(&self.soundboard);
            if self
                .current_room()
                .is_none_or(|current| !Arc::ptr_eq(&current, &room))
            {
                return Err("the call ended while the sound was starting".into());
            }
            if self.soundboard_generation.load(Ordering::SeqCst) != generation {
                // Stopped before it started: that's what was asked for.
                return Ok(());
            }
            if let Some(previous) = playing.take() {
                previous.task.abort();
            }
            let id = self.next_sound.fetch_add(1, Ordering::Relaxed);
            let monitor = self.mixer.add_input(
                SOUNDBOARD_MONITOR,
                SOUNDBOARD_MONITOR,
                AudioSource::Soundboard,
            );
            let weak = self.me.clone();
            let task = self.runtime.handle().spawn(async move {
                soundboard::play(source, sound, monitor).await;
                if let Some(inner) = weak.upgrade() {
                    inner.sound_ended(id);
                }
            });
            *playing = Some(PlayingSound { id, sound_id, task });
        }
        self.publish_snapshot();
        Ok(())
    }

    fn stop_soundboard(&self) {
        if self.cancel_soundboard() {
            self.publish_snapshot();
        }
    }

    /// Notes that `play_id` is to play, and returns what tells this ask from a later one.
    /// `None` when it is here already.
    fn expect_sound(&self, play_id: &str) -> Option<u64> {
        let mut sounds = lock(&self.event_sounds);
        if sounds.contains_key(play_id) {
            return None;
        }
        let ticket = self.next_sound.fetch_add(1, Ordering::Relaxed);
        sounds.insert(play_id.to_owned(), EventSound { ticket, task: None });
        Some(ticket)
    }

    fn stop_sound_event(&self, play_id: &str) {
        let mut sounds = lock(&self.event_sounds);
        if let Some(sound) = sounds.remove(play_id) {
            if let Some(task) = sound.task {
                task.abort();
            }
            self.mixer.remove_input(&event_input(play_id));
        }
    }

    fn cancel_event_sounds(&self) {
        let mut sounds = lock(&self.event_sounds);
        for (play_id, sound) in sounds.drain() {
            if let Some(task) = sound.task {
                task.abort();
            }
            self.mixer.remove_input(&event_input(&play_id));
        }
    }

    /// Decodes and starts one event's sound into the mixer alone, unless it was stopped, the call
    /// ended or `deadline` passed meanwhile.
    async fn play_sound_event(
        self: Arc<Self>,
        ticket: u64,
        play_id: String,
        identity: String,
        file_id: String,
        bytes: Vec<u8>,
        deadline: Instant,
    ) -> Result<Option<u32>, String> {
        let cached = lock(&self.sounds).get(&file_id);
        let decoded = match cached {
            Some(sound) => Ok(sound),
            None => {
                let decoder = self.sound_decoder.clone();
                tokio::task::spawn_blocking(move || soundboard::decode(&bytes, decoder.as_deref()))
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|decoded| decoded)
                    .inspect(|sound| lock(&self.sounds).insert(file_id, sound.clone()))
            }
        };
        // The checks and the start under the lock a stop and a leave take too.
        let mut sounds = lock(&self.event_sounds);
        let std::collections::hash_map::Entry::Occupied(mut entry) = sounds.entry(play_id.clone())
        else {
            return Ok(None);
        };
        if entry.get().ticket != ticket {
            return Ok(None);
        }
        let sound = match decoded {
            Ok(sound) => sound,
            Err(error) => {
                entry.remove();
                return Err(error);
            }
        };
        if lock(&self.session).is_none() || Instant::now() > deadline {
            entry.remove();
            return Ok(None);
        }
        let ms = (sound.len() as u64 * 1000 / u64::from(SAMPLE_RATE)) as u32;
        let key = event_input(&play_id);
        let input = self
            .mixer
            .add_input(&key, &identity, AudioSource::Soundboard);
        let weak = self.me.clone();
        entry.get_mut().task = Some(self.runtime.handle().spawn(async move {
            soundboard::play_local(sound, input).await;
            if let Some(inner) = weak.upgrade() {
                let mut sounds = lock(&inner.event_sounds);
                if sounds
                    .get(&play_id)
                    .is_some_and(|sound| sound.ticket == ticket)
                {
                    sounds.remove(&play_id);
                    inner.mixer.remove_input(&key);
                }
            }
        }));
        Ok(Some(ms))
    }

    fn sound_ended(&self, id: u64) {
        let ended = {
            let mut playing = lock(&self.soundboard);
            if playing.as_ref().is_some_and(|playing| playing.id == id) {
                playing.take()
            } else {
                None
            }
        };
        if ended.is_some() {
            self.mixer.remove_input(SOUNDBOARD_MONITOR);
            self.publish_snapshot();
        }
    }

    async fn diagnostics(&self) -> Option<MediaDiagnostics> {
        let room = self.current_room()?;
        let stats = match room.get_stats().await {
            Ok(stats) => stats,
            Err(error) => {
                log::debug!("no call stats: {error}");
                return None;
            }
        };
        let previous = *lock(&self.last_totals);
        let (diagnostics, totals) = diagnostics::summarize(
            &stats.publisher_stats,
            &stats.subscriber_stats,
            previous,
            Instant::now(),
        );
        *lock(&self.last_totals) = Some(totals);
        Some(diagnostics)
    }
}

/// Counts a `set_camera(true)` as under way until it returns, however it returns.
struct CameraStarting<'a>(&'a AtomicUsize);

impl<'a> CameraStarting<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for CameraStarting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether the call a start or stop was asked in has ended since.
fn ended(call_over: &watch::Receiver<u64>) -> bool {
    call_over.has_changed().unwrap_or(true)
}

/// Our camera and screen share.
impl Inner {
    /// The call sends the camera, or a `set_camera(true)` is on its way to: no camera test then.
    fn call_wants_camera(&self) -> bool {
        self.camera_starting.load(Ordering::SeqCst) > 0 || lock(&self.camera).is_some()
    }

    async fn set_camera(self: Arc<Self>, on: bool) -> Result<(), String> {
        // Announced before waiting for our turn: a camera test starting meanwhile is refused.
        let _starting = on.then(|| CameraStarting::new(&self.camera_starting));
        // Taken before any wait: a call that ends meanwhile takes this start with it.
        let mut call_over = self.captures_dropped.subscribe();
        let _one_at_a_time = self.local_ops.lock().await;
        if ended(&call_over) {
            return if on { Err(CALL_OVER.into()) } else { Ok(()) };
        }
        if on {
            // A settings-page test lets the camera go before the call opens it, and one still
            // opening its camera finishes (and closes it) first: the two never hold it at once.
            let test = lock(&self.camera_test).take();
            if let Some(test) = test.and_then(|test| test.upgrade()) {
                test.stop();
                let _ = tokio::task::spawn_blocking(move || test.wait_started()).await;
            }
        }
        *lock(&self.camera_lost) = None;
        if !on {
            self.stop_video(TrackSource::Camera).await;
            return Ok(());
        }
        if lock(&self.camera).is_some() {
            return Ok(());
        }
        let room = self.current_room().ok_or("not in a call")?;
        let permission = room.local_participant().permission();
        if !may_publish(permission.as_ref(), ProtoSource::Camera) {
            return Err("this call doesn't let you send video".into());
        }
        let device = lock(&self.wanted).camera_device.clone();
        log::debug!("video device pick kind=camera default={}", device.is_none());
        let source = self.video_sources.camera(device.as_deref())?;
        let video = self
            .clone()
            .start_video(
                source,
                TrackSource::Camera,
                None,
                None,
                livekit::webrtc::rtp_sender::VideoEncoderBackend::Auto,
                &mut call_over,
            )
            .await
            .map_err(String::from)?;
        self.go_live(video, &mut call_over).await.map(|_| ())
    }

    /// This call's screen share codec, with the reasons the decision needs: our own encoder, the
    /// app's OpenH264 setting, whether Cisco's library is loaded, and libwebrtc's H.264 support at
    /// connect time and now. The VA-API probe has already run when a share starts, so `h264_now`
    /// is exact.
    fn share_codec_choice(&self) -> (ShareCodecChoice, ShareCodecInputs) {
        let inputs = ShareCodecInputs {
            own_encoder: crate::openh264::own_encoder().is_some(),
            setting_on: lock(&self.wanted).openh264,
            openh264_loaded: crate::openh264::loaded_version().is_some(),
            pc_had_h264: self.pc_had_h264.load(Ordering::Relaxed),
            h264_now: h264_encodable_now(),
        };
        (publish::screen_share_codec(inputs), inputs)
    }

    /// Writes the encoder diagnostics ring to the voice log every 10 s while a
    /// screen share runs. The ring's lines are what a Windows machine's
    /// `voice.log` needs when a share goes out VP8 instead of H.264.
    fn start_encoder_diagnostics_pump(&self) {
        let me = self.me.clone();
        self.runtime.handle().spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;
                let Some(inner) = me.upgrade() else {
                    return;
                };
                if lock(&inner.screen).is_none() {
                    return;
                }
                crate::encoder_log::drain();
                inner.log_share_outbound_stats().await;
            }
        });
    }

    /// The running screen share's track and the room it is published in.
    fn share_track(&self) -> Option<(Arc<Room>, LocalTrack)> {
        let room = self.current_room()?;
        let sid = {
            let screen = lock(&self.screen);
            lock(&screen.as_ref()?.sid).clone()?
        };
        let track_sid = TrackSid::try_from(sid).ok()?;
        let track = room
            .local_participant()
            .get_track_publication(&track_sid)
            .and_then(|publication| publication.track())?;
        Some((room, track))
    }

    /// One line per simulcast layer from the share's outbound RTP stats: the
    /// codec and payload type the SFU sees, frames and bytes sent, why
    /// libwebrtc limits quality, and NACK/PLI/FIR counts. A share whose sender
    /// fell back to VP8 shows it here as `video/VP8` under the H.264
    /// publication.
    async fn log_share_outbound_stats(&self) {
        let Some(requested_h264) = lock(&self.screen)
            .as_ref()
            .map(|video| requested_h264_screenshare(&video.options))
        else {
            return;
        };
        let Some((room, track)) = self.share_track() else {
            return;
        };
        let Ok(stats) = track.get_stats().await else {
            return;
        };
        use livekit::webrtc::stats::RtcStats;
        let codecs: HashMap<&str, (&str, u32)> = stats
            .iter()
            .filter_map(|stat| match stat {
                RtcStats::Codec(codec) => Some((
                    codec.rtc.id.as_str(),
                    (codec.codec.mime_type.as_str(), codec.codec.payload_type),
                )),
                _ => None,
            })
            .collect();
        let mut layers = Vec::new();
        let mut sent_mime: Option<&str> = None;
        for stat in &stats {
            let RtcStats::OutboundRtp(outbound) = stat else {
                continue;
            };
            if outbound.stream.kind != "video" {
                continue;
            }
            let (mime, payload_type) = codecs
                .get(outbound.stream.codec_id.as_str())
                .copied()
                .unwrap_or(("?", 0));
            sent_mime.get_or_insert(mime);
            layers.push(format!(
                "{mime} pt={payload_type} rid={} ssrc={} frames={} bytes={} \
                 quality={:?} nack={} pli={} fir={}",
                outbound.outbound.rid,
                outbound.stream.ssrc,
                outbound.outbound.frames_sent,
                outbound.sent.bytes_sent,
                outbound.outbound.quality_limitation_reason,
                outbound.outbound.nack_count,
                outbound.outbound.pli_count,
                outbound.outbound.fir_count,
            ));
        }
        if !layers.is_empty() {
            log::info!(
                target: "voice",
                "screen share: outbound {} layer(s): {}",
                layers.len(),
                layers.join("; ")
            );
        }
        // The estimate, each layer's target and actual rate and the path, compactly (#1156):
        // every 10 s for the share's first minute, then once a minute or on a change.
        if let Ok(room_stats) = room.get_stats().await {
            let line = lock(&self.share_bitrate_log).sample(
                &stats,
                &room_stats.publisher_stats,
                Instant::now(),
            );
            if let Some(line) = line {
                log::info!(target: "voice", "{line}");
            }
        }
        // The check at the share's start can be too early: libwebrtc switches to
        // the next codec in the list (our VP8 backup) when the H.264 encoder
        // fails, without renegotiating, and the publication keeps saying H.264.
        // Look at every 10 s line and report a change once, not every time.
        let mismatch = sent_mime
            .filter(|mime| requested_h264 && !mime.eq_ignore_ascii_case("video/h264"))
            .map(str::to_owned);
        let now_mismatched = mismatch.is_some();
        let changed = {
            let mut reported = lock(&self.screen_codec_mismatch);
            let changed = *reported != mismatch;
            if changed {
                if let Some(mime) = &mismatch {
                    log::error!(
                        target: "voice",
                        "screen share: requested H.264 but the sender is sending {mime}; replay will not work for this share"
                    );
                }
                *reported = mismatch;
            }
            changed
        };
        if changed && now_mismatched {
            // The publication still says H.264 but the RTP is VP8: the encoder failed and
            // libwebrtc moved the sender to the backup, without renegotiating. Report the codec
            // the share really sends, so core can say replay can't record it and disable Capture.
            if let Some(codec) = lock(&self.screen_codec).as_mut() {
                codec.codec = ShareVideoCodec::Vp8;
                codec.reason = Some(ShareVp8Reason::EncoderFailed);
            }
            self.publish_snapshot();
        }
    }

    async fn start_screen_share(
        self: Arc<Self>,
        request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, StartError> {
        let mut call_over = self.captures_dropped.subscribe();
        let _one_at_a_time = self.local_ops.lock().await;
        if ended(&call_over) {
            return Err(CALL_OVER.into());
        }
        log::debug!("screen share start");
        self.stop_system_audio();
        *lock(&self.screen_audio_failed) = None;
        *lock(&self.screen_lost) = None;
        self.stop_video(TrackSource::Screenshare).await;
        let room = self.current_room().ok_or("not in a call")?;
        let permission = room.local_participant().permission();
        if !may_publish(permission.as_ref(), ProtoSource::ScreenShare) {
            return Err("this call doesn't let you share your screen".into());
        }
        let source = self.video_sources.screen(&request)?;
        // The Video encoder setting, before anything opens a GPU: a chosen MFT or VA-API render
        // node goes first, NVENC or VA-API as the sender's backend. Enumeration is file and
        // registry checks only.
        let chosen_encoder = lock(&self.wanted).video_encoder.clone();
        let encoder_options = crate::video::encoder_choice::options();
        let encoder =
            crate::video::encoder_choice::select(chosen_encoder.as_deref(), &encoder_options);
        crate::video::encoder_choice::apply(&encoder);
        match &encoder {
            crate::video::encoder_choice::Selection::Chosen { label, .. } => {
                log::info!(target: "voice", "video encoder: trying {label}");
            }
            crate::video::encoder_choice::Selection::Automatic => {
                if let Some(id) = chosen_encoder
                    .as_deref()
                    .filter(|id| *id != crate::video::encoder_choice::AUTOMATIC_ID)
                {
                    log::warn!(
                        target: "voice",
                        "video encoder: chosen {id} failed (not found); using automatic"
                    );
                }
            }
        }
        // The hardware encoders probed only when needed (VA-API, NVENC) are probed now, the
        // first time a share starts, never when a call starts: probing opens GPU devices and
        // loads drivers. Blocking, so off the async threads.
        if crate::openh264::hardware_probe_pending() {
            let _ = tokio::task::spawn_blocking(crate::openh264::probe_hardware).await;
        }
        // The probe records what each backend did; get it into the log before
        // the choice it leads to.
        crate::encoder_log::drain();
        // A pick that the probe found unusable falls back to Automatic before the share starts,
        // so a stale setting never breaks it. The exact line a voice log is searched for.
        let (screen_encoder, failure) = crate::video::encoder_choice::effective(&encoder);
        if let Some(reason) = failure {
            if let crate::video::encoder_choice::Selection::Chosen { label, .. } = &encoder {
                log::warn!(
                    target: "voice",
                    "video encoder: chosen {label} failed ({reason}); using automatic"
                );
            }
            crate::video::encoder_choice::apply(
                &crate::video::encoder_choice::Selection::Automatic,
            );
        }
        let (choice, inputs) = self.share_codec_choice();
        log::info!(
            target: "voice",
            "screen share: own_encoder={} needed={} openh264_setting={} openh264_loaded={} \
             pc_had_h264={} h264_now={} -> {codec:?}{reason}",
            inputs.own_encoder,
            crate::openh264::needed(),
            inputs.setting_on,
            inputs.openh264_loaded,
            inputs.pc_had_h264,
            inputs.h264_now,
            codec = choice.codec,
            reason = match choice.vp8_reason {
                Some(reason) => format!(" ({reason:?})"),
                None => String::new(),
            }
        );
        match choice.codec {
            ShareVideoCodec::H264 => log::info!(
                target: "voice",
                "screen share: publishing H.264 with a VP8 backup (replay can copy it)"
            ),
            ShareVideoCodec::Vp8 => log::info!(
                target: "voice",
                "screen share: publishing VP8 only, so replay can't use it: {:?}",
                choice.vp8_reason
            ),
        }
        let video = self
            .clone()
            .start_video(
                source,
                TrackSource::Screenshare,
                Some(&request),
                Some(choice.codec),
                screen_encoder,
                &mut call_over,
            )
            .await?;
        let layers = video
            .options
            .simulcast_layers
            .as_deref()
            .unwrap_or_default();
        log::info!(
            target: "voice",
            "screen share: source={:?} {:?} at {} fps audio={} simulcast={} \
             layers={}",
            request.source_id,
            request.resolution,
            request.fps,
            request.audio,
            video.options.simulcast,
            layers
                .iter()
                .map(|layer| format!(
                    "{}x{}@{:.0}",
                    layer.width,
                    layer.height,
                    layer.encoding.max_framerate
                ))
                .collect::<Vec<_>>()
                .join(",")
        );
        let negotiated = self.go_live(video, &mut call_over).await?;
        // Whatever InitEncode recorded (settings, the MFT made, a failure) is
        // known now; the 10 s pump takes over from here.
        crate::encoder_log::drain();
        self.log_share_outbound_stats().await;
        // The sender's negotiated codec may not be the one this share asked for:
        // libwebrtc switches to the next codec in the list (our VP8 backup) when the
        // H.264 encoder fails to initialize, without renegotiating. Then the RTP is
        // VP8 while the publication still says H.264, which replay cannot use, so
        // report it as the VP8 share it actually is and say why in the log.
        let requested_h264 = choice.codec == ShareVideoCodec::H264;
        let (codec, vp8_reason) = match (choice.codec, negotiated.as_deref()) {
            (ShareVideoCodec::H264, Some(mime)) if !mime.eq_ignore_ascii_case("video/h264") => {
                log::error!(
                    target: "voice",
                    "screen share: requested H.264 but the sender negotiated {mime}; replay cannot copy this share"
                );
                (ShareVideoCodec::Vp8, Some(ShareVp8Reason::EncoderFailed))
            }
            (ShareVideoCodec::H264, None) => {
                log::warn!(
                    target: "voice",
                    "screen share: could not read the sender's negotiated codec; reporting H.264"
                );
                (ShareVideoCodec::H264, None)
            }
            (codec, _) => (codec, choice.vp8_reason),
        };
        // The 10 s line reports the same mismatch: remember it, so the first
        // one doesn't repeat the error above.
        *lock(&self.screen_codec_mismatch) = negotiated
            .as_deref()
            .filter(|mime| requested_h264 && !mime.eq_ignore_ascii_case("video/h264"))
            .map(str::to_owned);
        // What the share sends, and the top layer it encodes (after any H.264 cap), for the
        // report core reads: the replay state and the capture dialog's line come from it.
        let format = lock(&self.screen).as_ref().map(|video| ShareVideoFormat {
            width: video.size.0,
            height: video.size.1,
            fps: video.fps,
        });
        *lock(&self.screen_codec) = Some(ScreenShareCodec {
            codec,
            reason: vp8_reason,
            format,
        });
        // The screen is shared either way; its audio only if it starts.
        let audio = request.audio.then(|| match &self.system_audio_capture {
            Some(capture) => self.start_system_audio(capture.as_ref()),
            None => Err("sharing system audio isn't available here".into()),
        });
        if let Some(Err(error)) = &audio {
            log::warn!("screen share audio: {error}");
            *lock(&self.screen_audio_failed) = Some(error.clone());
        }
        // Since `go_live` the call may have ended, after its captures were dropped: then what was
        // set up here since goes too.
        if ended(&call_over) {
            self.stop_system_audio();
            *lock(&self.screen_audio_failed) = None;
            *lock(&self.screen_codec) = None;
            return Err(CALL_OVER.into());
        }
        // The same for a share the call took away meanwhile.
        let lost = *lock(&self.screen_lost);
        if let Some(why) = lost {
            self.end_share();
            self.publish_snapshot();
            return Err(why.into());
        }
        self.start_encoder_diagnostics_pump();
        self.publish_snapshot();
        log::debug!(
            "screen share started audio={} codec={codec:?}",
            audio.is_some()
        );
        Ok(ScreenShareStarted {
            audio,
            codec,
            vp8_reason,
        })
    }

    async fn stop_screen_share(self: Arc<Self>) {
        let call_over = self.captures_dropped.subscribe();
        let _one_at_a_time = self.local_ops.lock().await;
        // That call's share went with it, and a later one's isn't this stop's to end.
        if ended(&call_over) {
            return;
        }
        log::debug!("screen share stop");
        self.end_share();
        *lock(&self.screen_lost) = None;
        self.stop_video(TrackSource::Screenshare).await;
    }

    /// Starts `source` and waits for its first frame, whose size sets what is sent.
    async fn start_video(
        self: Arc<Self>,
        source: Box<dyn VideoCaptureSource>,
        kind: TrackSource,
        screen: Option<&ScreenShareRequest>,
        screen_codec: Option<ShareVideoCodec>,
        screen_encoder: livekit::webrtc::rtp_sender::VideoEncoderBackend,
        call_over: &mut watch::Receiver<u64>,
    ) -> Result<LocalVideo, StartError> {
        if ended(call_over) {
            return Err(CALL_OVER.into());
        }
        let id = self.next_capture.fetch_add(1, Ordering::Relaxed);
        let resolution = screen.map_or(ShareResolution::P720, |request| request.resolution);
        let fps = screen.map(|request| publish::normalize_fps(request.fps));
        let sid = Arc::new(Mutex::new(None::<String>));
        let preview = self
            .video_sink
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .map(|sink| {
                Arc::new(DemandedPreview {
                    sink,
                    engine: Arc::downgrade(&self),
                }) as Arc<dyn VideoSink>
            });
        type First = Result<(NativeVideoSource, (u32, u32)), crate::video::local::Ended>;
        let (first_tx, first_rx) = tokio::sync::oneshot::channel::<First>();
        let first = Arc::new(Mutex::new(Some(first_tx)));
        let mut pipeline: Option<FramePipeline> = None;
        let frame_first = first.clone();
        let frame_sid = sid.clone();
        let frame_runtime = self.runtime.handle().clone();
        // libwebrtc configures each simulcast layer with the frame it is sent, and the top layer
        // with the source's own size: a size the H.264 encoder refuses makes its InitEncode fail
        // and libwebrtc moves the share to the VP8 backup, which replay can't copy. Cap the source
        // here, where its size is chosen, to what the encoder and H.264 level 5.2 allow. The
        // probes have run by now (a share's start waits for them), so the caps are exact.
        let h264_max = (kind == TrackSource::Screenshare
            && screen_codec == Some(ShareVideoCodec::H264))
        .then(|| h264_encoder_max(screen_encoder));
        let on_frame = Box::new(move |frame: crate::video::local::SourceFrame<'_>| {
            let pipeline = pipeline.get_or_insert_with(|| {
                // The source spawns its keepalive on the ambient runtime; this is a capture thread.
                let _runtime = frame_runtime.enter();
                let (width, height) = frame.size();
                let target = if kind == TrackSource::Camera {
                    fit_capture(width, height, ShareResolution::P720)
                } else {
                    fit_capture(width, height, resolution)
                };
                let target = match (h264_max, fps) {
                    (Some((max_width, max_height)), Some(fps)) => {
                        let (sent_width, sent_height) = target;
                        match publish::cap_h264_top_layer(
                            sent_width,
                            sent_height,
                            fps,
                            max_width,
                            max_height,
                        ) {
                            Some(capped) => {
                                log::info!(
                                    target: "voice",
                                    "screen share: H.264 top layer capped from {sent_width}x{sent_height} \
                                     to {}x{} ({})",
                                    capped.width,
                                    capped.height,
                                    capped.cap.reason()
                                );
                                (capped.width, capped.height)
                            }
                            None => target,
                        }
                    }
                    _ => target,
                };
                let pipeline = FramePipeline::new(
                    target,
                    kind == TrackSource::Screenshare,
                    preview.clone(),
                    frame_sid.clone(),
                );
                if let Some(first) = lock(&frame_first).take() {
                    let _ = first.send(Ok((pipeline.source(), target)));
                }
                pipeline
            });
            pipeline.push(frame);
        });
        let weak = Arc::downgrade(&self);
        let runtime = self.runtime.handle().clone();
        let on_ended = Box::new(move |why: crate::video::local::Ended| {
            // Before the first frame, the start fails with why (a cancelled picker).
            if let Some(first) = lock(&first).take() {
                let _ = first.send(Err(why));
                return;
            }
            if let Some(inner) = weak.upgrade() {
                let why = why.to_string();
                runtime.spawn(async move { inner.local_ended(kind, id, why).await });
            }
        });
        let capture = source.start(on_frame, on_ended)?;
        let wait = if screen.is_some() && uses_portal() {
            FIRST_FRAME_AFTER_PICKER
        } else {
            FIRST_FRAME
        };
        // Returning drops `capture`: nothing is captured for a call that's over.
        let first = tokio::select! {
            biased;
            _ = call_over.changed() => return Err(CALL_OVER.into()),
            first = tokio::time::timeout(wait, first_rx) => first,
        };
        let (source, (width, height)) = match first {
            Ok(Ok(first)) => first?,
            Ok(Err(_)) => return Err("the capture stopped before its first frame".into()),
            Err(_) => return Err("no picture came in time".into()),
        };
        let options = match (fps, screen_codec) {
            (Some(fps), Some(codec)) => ScreenSharePublish::new(width, height, fps)
                .track_publish_options_for(codec, screen_encoder),
            _ => camera_publish_options(),
        };
        log::info!(
            "{kind:?}: sending {width}x{height}, top layer {:?}",
            options.video_encoding
        );
        Ok(LocalVideo {
            id,
            kind,
            source,
            options,
            sid,
            size: (width, height),
            fps: fps.unwrap_or(30),
            unanswered: false,
            _capture: capture,
        })
    }

    /// Keeps `video` in its slot and publishes it. In the slot first, so a rejoin meanwhile
    /// republishes it; a call that ends meanwhile takes it, and the start fails. Returns the codec
    /// the sender actually negotiated for an H.264 screen share (none otherwise, or when the stats
    /// never say), for the caller to check against what it requested.
    async fn go_live(
        &self,
        video: LocalVideo,
        call_over: &mut watch::Receiver<u64>,
    ) -> Result<Option<String>, String> {
        let kind = video.kind;
        let slot = self.slot(kind);
        let (id, name, source, options, sid) = (
            video.id,
            video.track_name(),
            video.source.clone(),
            video.options.clone(),
            video.sid.clone(),
        );
        let published = {
            let _publishing = self.video_publish.lock().await;
            {
                // Checked under the slot's lock, which dropping the captures takes after it
                // says the call is over.
                let mut slot = lock(slot);
                if ended(call_over) {
                    return Err(CALL_OVER.into());
                }
                *slot = Some(video);
            }
            // The room as it is now, which a rejoin may have changed while the capture started.
            // With none, the rejoin under way publishes it.
            match self.current_room() {
                Some(room) => {
                    let publish = async {
                        self.held(TestPoint::VideoPublish).await;
                        publish_video(&room, name, source, options.clone(), &sid).await
                    };
                    tokio::select! {
                        biased;
                        _ = call_over.changed() => return Err(CALL_OVER.into()),
                        published = self.while_in(&room, publish) => {
                            published.map(|published| (room.clone(), published))
                        }
                    }
                }
                None => None,
            }
        };
        let negotiated = match published {
            Some((_, Ok(publication))) if requested_h264_screenshare(&options) => {
                match publication.track() {
                    Some(track) => negotiated_video_codec(&track).await,
                    None => None,
                }
            }
            Some((room, Err(error))) if self.refused_by(&room, &error, false) => {
                let mut slot = lock(slot);
                if slot.as_ref().is_some_and(|video| video.id == id) {
                    slot.take();
                }
                drop(slot);
                self.publish_snapshot();
                return Err(error.message);
            }
            // Published, or the room it failed in is going and the next one publishes it.
            _ => None,
        };
        self.held(TestPoint::VideoPublished).await;
        if ended(call_over) {
            return Err(CALL_OVER.into());
        }
        let lost = *lock(self.lost(kind));
        if let Some(why) = lost {
            let _publishing = self.video_publish.lock().await;
            if let Some(room) = self.current_room() {
                unpublish_source(&room, kind).await;
            }
            self.publish_snapshot();
            return Err(why.into());
        }
        self.publish_snapshot();
        Ok(negotiated)
    }

    /// Unpublishes and stops one of them. Nothing happens if it isn't running.
    async fn stop_video(&self, kind: TrackSource) {
        let slot = self.slot(kind);
        let Some(video) = lock(slot).take() else {
            return;
        };
        let sid = video.sid.clone();
        // The capture ends at once, whatever the room is busy with.
        drop(video);
        {
            let _publishing = self.video_publish.lock().await;
            if let Some(room) = self.current_room() {
                unpublish_source(&room, kind).await;
            }
        }
        let sid = lock(&sid).take();
        if let Some(sid) = sid {
            self.notify_track_ended(&sid);
        }
        self.publish_snapshot();
    }

    /// The call is over: every capture stops, and a start still on its way gives up. The room's
    /// tracks go with the room.
    fn drop_local_captures(&self) {
        // First, so a start either sees this or has put its capture where it is taken below.
        self.captures_dropped.send_modify(|drops| *drops += 1);
        if let Some(share) = lock(&self.system_audio).take() {
            share.pump.abort();
        }
        *lock(&self.screen_codec) = None;
        *lock(&self.camera_lost) = None;
        *lock(&self.screen_lost) = None;
        for slot in [&self.camera, &self.screen] {
            let video = lock(slot).take();
            if let Some(sid) = video.as_ref().and_then(|video| lock(&video.sid).take()) {
                self.notify_track_ended(&sid);
            }
        }
    }

    /// A capture stopped on its own. The screen's audio goes with it.
    async fn local_ended(self: Arc<Self>, kind: TrackSource, id: u64, why: String) {
        let _one_at_a_time = self.local_ops.lock().await;
        let slot = self.slot(kind);
        if lock(slot).as_ref().is_none_or(|video| video.id != id) {
            return;
        }
        log::info!("{kind:?} ended: {why}");
        if kind == TrackSource::Screenshare {
            self.end_share();
        }
        self.stop_video(kind).await;
    }

    /// What we send, for the report: what runs, and what the room allows.
    fn local_media(&self, room: Option<&Room>) -> LocalMediaView {
        let permission = room.and_then(|room| room.local_participant().permission());
        let audio_sid = lock(&self.system_audio)
            .as_ref()
            .map(|share| lock(&share.sid).clone());
        let screen_audio = match (&audio_sid, lock(&self.screen_audio_failed).clone()) {
            (Some(_), _) => LocalShare::On,
            (None, Some(message)) => LocalShare::Failed { message },
            (None, None) => LocalShare::Off,
        };
        // The replay buffer's: the published share's video, and its audio once that's out too.
        let screen_tracks = lock(&self.screen)
            .as_ref()
            .and_then(|video| lock(&video.sid).clone())
            .map(|video_sid| ShareTracks {
                video_sid,
                audio_sid: audio_sid.flatten(),
            });
        // What the share actually sends: the codec it settled on (which libwebrtc can change
        // behind the publication's back), why not H.264, and the top layer it encodes. Core
        // turns the encoders' failures into the replay state and the capture dialog's line.
        let codec = lock(&self.screen_codec);
        let may = |kind| room.is_some() && may_publish_source(permission.as_ref(), kind);
        let video = |kind| {
            let running = lock(self.slot(kind)).is_some();
            match *lock(self.lost(kind)) {
                _ if running => LocalShare::On,
                // A withdrawn right that is back is no longer why it is off.
                Some(why) if !(why == not_allowed(kind) && may(kind)) => LocalShare::Failed {
                    message: why.into(),
                },
                _ => LocalShare::Off,
            }
        };
        LocalMediaView {
            camera: video(TrackSource::Camera),
            screen: video(TrackSource::Screenshare),
            screen_codec: codec.map_or(ShareVideoCodec::H264, |codec| codec.codec),
            screen_vp8_reason: codec.and_then(|codec| codec.reason),
            screen_video: codec.and_then(|codec| codec.format),
            screen_audio,
            may_camera: may(TrackSource::Camera),
            may_share: may(TrackSource::Screenshare),
            may_speak: room.is_some() && may_publish(permission.as_ref(), ProtoSource::Microphone),
            screen_tracks,
            soundboard: lock(&self.soundboard)
                .as_ref()
                .map(|playing| playing.sound_id.clone()),
        }
    }

    /// Our own camera and screen as tiles: the publications in the room, under their sids.
    fn local_tracks(&self, room: &Room) -> (Option<VideoTrackView>, Option<VideoTrackView>) {
        let (mut camera, mut screen) = (None, None);
        for (sid, publication) in room.local_participant().track_publications() {
            let TrackDimension(width, height) = publication.dimension();
            let view = || VideoTrackView {
                track_sid: sid.to_string(),
                width,
                height,
            };
            match publication.source() {
                TrackSource::Camera => camera = Some(view()),
                TrackSource::Screenshare => screen = Some(view()),
                _ => {}
            }
        }
        (camera, screen)
    }
}

/// The SDK's own words for a publish the server didn't answer.
const UNANSWERED_FOR_TEST: &str =
    "engine: internal error: track publication timed out, no response received from the server";

/// Why a camera, screen or share audio publish failed.
struct PublishError {
    message: String,
    /// The room is closed or closing, which says nothing about what was published.
    room_closed: bool,
}

impl PublishError {
    /// The server never answered. Read from the text, as above.
    fn unanswered(&self) -> bool {
        self.message.contains("track publication timed out")
    }
}

impl From<livekit::RoomError> for PublishError {
    /// Read from the error's text: the SDK doesn't export the type to match on.
    fn from(error: livekit::RoomError) -> Self {
        let message = error.to_string();
        Self {
            room_closed: message.contains("engine is closed"),
            message,
        }
    }
}

/// Whether the room lets us send `kind` right now.
fn may_send(room: &Room, kind: TrackSource) -> bool {
    may_publish_source(room.local_participant().permission().as_ref(), kind)
}

fn not_allowed(kind: TrackSource) -> &'static str {
    if kind == TrackSource::Camera {
        CAMERA_NOT_ALLOWED
    } else {
        SCREEN_NOT_ALLOWED
    }
}

fn not_republished(kind: TrackSource) -> &'static str {
    if kind == TrackSource::Camera {
        CAMERA_NOT_REPUBLISHED
    } else {
        SCREEN_NOT_REPUBLISHED
    }
}

async fn publish_video(
    room: &Room,
    name: &str,
    source: NativeVideoSource,
    options: TrackPublishOptions,
    sid: &Mutex<Option<String>>,
) -> Result<LocalTrackPublication, PublishError> {
    let track = LocalVideoTrack::create_video_track(name, RtcVideoSource::Native(source));
    let publication = room
        .local_participant()
        .publish_track(LocalTrack::Video(track), options)
        .await?;
    *lock(sid) = Some(publication.sid().to_string());
    Ok(publication)
}

/// Whether these publish options ask for an H.264 screen share, the only case where the
/// negotiated codec decides whether replay can copy the share.
fn requested_h264_screenshare(options: &TrackPublishOptions) -> bool {
    options.source == TrackSource::Screenshare
        && options.video_codec == livekit::options::VideoCodec::H264
}

/// The codec a published video track's sender negotiated and encodes with, from its outbound
/// RTP stats (`outbound-rtp.codecId` -> `codec.mimeType`, e.g. "video/H264"). Polls because the
/// stats appear only after the answer and the first frame; `None` if they never do.
async fn negotiated_video_codec(track: &LocalTrack) -> Option<String> {
    const ATTEMPTS: u32 = 30;
    for attempt in 0..ATTEMPTS {
        if let Ok(stats) = track.get_stats().await
            && let Some(mime) = outbound_video_mime(&stats)
        {
            return Some(mime);
        }
        if attempt + 1 < ATTEMPTS {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    None
}

/// The MIME type of the first video outbound-rtp stat's codec.
fn outbound_video_mime(stats: &[livekit::webrtc::stats::RtcStats]) -> Option<String> {
    use livekit::webrtc::stats::RtcStats;
    let codecs: HashMap<&str, &str> = stats
        .iter()
        .filter_map(|stat| match stat {
            RtcStats::Codec(codec) => Some((codec.rtc.id.as_str(), codec.codec.mime_type.as_str())),
            _ => None,
        })
        .collect();
    stats.iter().find_map(|stat| match stat {
        RtcStats::OutboundRtp(outbound) if outbound.stream.kind == "video" => codecs
            .get(outbound.stream.codec_id.as_str())
            .map(|mime| (*mime).to_owned()),
        _ => None,
    })
}

/// For the `*_for_test` calls: `TrackSource` is the SDK's, which the tests don't see.
fn camera_or_screen(screen: bool) -> TrackSource {
    if screen {
        TrackSource::Screenshare
    } else {
        TrackSource::Camera
    }
}

fn has_mic_publication(room: &Room) -> bool {
    room.local_participant()
        .track_publications()
        .values()
        .any(|publication| publication.source() == TrackSource::Microphone)
}

fn has_publication(room: &Room, source: TrackSource) -> bool {
    !publication_sids(room, source).is_empty()
}

fn publication_sids(room: &Room, source: TrackSource) -> Vec<TrackSid> {
    room.local_participant()
        .track_publications()
        .values()
        .filter(|publication| publication.source() == source)
        .map(|publication| publication.sid())
        .collect()
}

fn mic_permitted(room: &Room) -> bool {
    may_publish(
        room.local_participant().permission().as_ref(),
        ProtoSource::Microphone,
    )
}

/// Whether the room lets us publish `source`. The soundboard's track has no source (`Unknown`),
/// which the server checks like any other: the backend's grant lists it only for a member who
/// may speak.
fn may_publish_source(
    permission: Option<&livekit_protocol::ParticipantPermission>,
    source: TrackSource,
) -> bool {
    let source = match source {
        TrackSource::Unknown => ProtoSource::Unknown,
        TrackSource::Camera => ProtoSource::Camera,
        TrackSource::Microphone => ProtoSource::Microphone,
        TrackSource::Screenshare => ProtoSource::ScreenShare,
        TrackSource::ScreenshareAudio => ProtoSource::ScreenShareAudio,
    };
    may_publish(permission, source)
}

/// Our publications that `permission` doesn't allow.
fn refused_publications(
    local: &livekit::participant::LocalParticipant,
    permission: Option<&livekit_protocol::ParticipantPermission>,
) -> Vec<TrackSid> {
    local
        .track_publications()
        .values()
        .filter(|publication| !may_publish_source(permission, publication.source()))
        .map(|publication| publication.sid())
        .collect()
}

/// Takes down our publications the room doesn't let us have, and the `refused` ones it didn't at
/// some point since. The SDK keeps them (it drops the server's "track unpublished"), so they'd sit
/// there dead, and `soundboard_published` and the mic would take them for working ones.
async fn drop_refused_publications(
    local: &livekit::participant::LocalParticipant,
    refused: &[TrackSid],
) {
    let mut dead = refused_publications(local, local.permission().as_ref());
    dead.extend_from_slice(refused);
    for publication in local.track_publications().into_values() {
        let (sid, source) = (publication.sid(), publication.source());
        if !dead.contains(&sid) {
            continue;
        }
        log::info!("dropping our {source:?} track {sid}: the room no longer lets us publish it");
        if let Err(error) = local.unpublish_track(&sid).await {
            log::warn!("dropping {source:?} failed: {error}");
        }
    }
}

async fn unpublish_source(room: &Room, source: TrackSource) {
    let local = room.local_participant();
    for sid in publication_sids(room, source) {
        if let Err(error) = local.unpublish_track(&sid).await {
            log::warn!("unpublishing {source:?} failed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duplicate_identity_is_forgiven_only_with_an_abandoned_connect_of_ours() {
        let now = std::time::Instant::now();
        let mut abandoned = Abandoned::default();
        assert!(!abandoned.forgive("a", now));
        abandoned.running.push("a".into());
        assert!(!abandoned.forgive("b", now), "another room");
        assert!(
            abandoned.forgive("a", now) && abandoned.forgive("a", now),
            "while it runs"
        );
        abandoned.finish("a", now);
        assert!(!abandoned.forgive("b", now), "another room");
        assert!(abandoned.forgive("a", now + FORGIVE_FOR), "soon after it");
        assert!(!abandoned.forgive("a", now + FORGIVE_FOR), "once only");
        abandoned.running.push("a".into());
        abandoned.finish("a", now);
        let later = now + FORGIVE_FOR + Duration::from_secs(1);
        assert!(!abandoned.forgive("a", later), "long after it");
    }

    #[test]
    fn a_tokens_room_is_read_from_its_claims() {
        use base64::Engine as _;
        let claims =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"video":{"room":"a"}}"#);
        assert_eq!(token_room(&format!("h.{claims}.s")), "a");
        assert_eq!(token_room("nonsense"), "nonsense");
    }

    fn mic_shut(engine: &LiveKitEngine) -> bool {
        !engine.inner.mic_gate.load(Ordering::SeqCst)
    }

    #[test]
    fn an_unmute_while_deafened_keeps_the_mic_shut_until_undeafened() {
        let (engine, _reports) = engine();
        engine.set_muted(true);
        engine.set_deafened(true);
        engine.set_muted(false);
        assert!(mic_shut(&engine), "deafened");
        assert!(engine.snapshot().voice.muted);
        engine.set_deafened(false);
        assert!(!mic_shut(&engine), "the unmute counts from here");

        engine.set_deafened(true);
        engine.set_muted(true);
        engine.set_deafened(false);
        assert!(mic_shut(&engine), "muted while deafened stays muted");
    }

    /// Between `start_with` and the end of the call before, nothing opens that call's mic, and no
    /// press is lost.
    #[test]
    fn what_a_call_starts_with_waits_for_the_one_before_and_takes_later_presses() {
        let (engine, _reports) = engine();
        engine.set_muted(true);
        engine.start_with(2, MicStart::default());
        engine.set_muted(false);
        engine.set_deafened(false);
        assert!(mic_shut(&engine), "the old call's mic stays shut");
        engine.inner.begin_call(1);
        assert!(mic_shut(&engine), "another call's join");
        engine.inner.begin_call(2);
        assert!(!mic_shut(&engine));

        engine.start_with(3, MicStart::default());
        engine.set_muted(true);
        assert!(mic_shut(&engine), "a mute shuts at once");
        engine.inner.begin_call(3);
        assert!(mic_shut(&engine), "and is not overwritten");

        engine.set_muted(false);
        engine.start_with(4, MicStart::default());
        engine.set_deafened(true);
        engine.inner.begin_call(4);
        assert!(mic_shut(&engine));
        assert!(engine.snapshot().voice.deafened);
    }

    #[test]
    fn a_rooms_mute_on_a_deafened_retry_leaves_the_talk_key_working() {
        let (engine, _reports) = engine();
        engine.set_ptt_mode(true);
        let start = MicStart {
            muted: false,
            deafened: true,
            room_muted: true,
        };
        engine.start_with(1, start);
        engine.inner.begin_call(1);
        engine.set_deafened(false);
        engine.set_ptt_pressed(true);
        assert!(mic_shut(&engine), "the room's mute holds past undeafening");
        // As the publish of a permitted mic does.
        engine.inner.release_forced_mute();
        engine.set_ptt_pressed(true);
        assert!(!mic_shut(&engine), "the key works");

        // Lifted while still deafened, too.
        engine.start_with(2, start);
        engine.inner.begin_call(2);
        engine.inner.release_forced_mute();
        assert!(mic_shut(&engine), "deafened");
        engine.set_deafened(false);
        engine.set_ptt_pressed(true);
        assert!(!mic_shut(&engine), "the key works");
    }

    /// Changed to push to talk after a moderator's mute was lifted: the bar's button can't unmute
    /// there, so the room's leftover mute goes. A mute that is the user's, a deafen or a
    /// moderator's stays.
    #[test]
    fn changing_to_push_to_talk_releases_only_a_lifted_mute() {
        let changed_and_pressed = |engine: &LiveKitEngine| {
            engine.set_ptt_mode(true);
            engine.set_ptt_pressed(true);
        };
        let lifted = |engine: &LiveKitEngine| {
            engine.set_server_muted(true);
            engine.set_server_muted(false);
        };

        let (engine1, _reports) = engine();
        lifted(&engine1);
        assert!(mic_shut(&engine1), "on voice activity the user unmutes");
        changed_and_pressed(&engine1);
        assert!(!mic_shut(&engine1), "the key works");

        let (held, _reports) = engine();
        held.set_server_muted(true);
        changed_and_pressed(&held);
        assert!(mic_shut(&held), "a moderator holds it");

        let (own, _reports) = engine();
        own.set_muted(true);
        lifted(&own);
        changed_and_pressed(&own);
        assert!(mic_shut(&own), "the user's own mute");

        let (deaf, _reports) = engine();
        deaf.set_deafened(true);
        lifted(&deaf);
        changed_and_pressed(&deaf);
        assert!(mic_shut(&deaf), "deafened");
        deaf.set_deafened(false);
        assert!(!mic_shut(&deaf), "and then the key works");

        let (muted_then_deaf, _reports) = engine();
        muted_then_deaf.set_muted(true);
        muted_then_deaf.set_deafened(true);
        lifted(&muted_then_deaf);
        changed_and_pressed(&muted_then_deaf);
        muted_then_deaf.set_deafened(false);
        assert!(mic_shut(&muted_then_deaf), "their own mute is back");
    }

    #[test]
    fn a_connect_that_panics_is_not_left_running() {
        let (engine, _reports) = engine();
        engine
            .inner
            .panic_next_connect
            .store(true, Ordering::SeqCst);
        let test_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let joined = test_runtime.block_on(MediaEngine::connect(
            &engine,
            "ws://127.0.0.1:9".into(),
            "t".into(),
            1,
        ));
        assert!(joined.is_err());
        assert_eq!(engine.abandoned_connects_for_test(), 0);
    }

    #[test]
    fn a_device_that_fails_to_open_for_an_earlier_call_leaves_this_calls_alone() {
        let io = crate::audio::virtual_io::VirtualIo::new();
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io.clone()),
            ..EngineOptions::default()
        });
        let inner = &engine.inner;
        let (earlier, _earlier_frames) = mpsc::channel(1);
        let (current, _current_frames) = mpsc::channel(1);
        *lock(&inner.mic_tx) = Some(current.clone());
        for (slot, what) in [
            (&inner.input_stream, "microphone"),
            (&inner.output_stream, "speakers"),
        ] {
            let stream = inner
                .io
                .open_output(None, Box::new(|_, _| {}), Arc::new(|_| {}));
            inner.record_stream(stream, slot, what, &current);
            inner.record_stream(Err("busy".into()), slot, what, &earlier);
            assert!(lock(slot).is_some(), "{what}");
            assert_eq!(engine.snapshot().audio_error, None, "{what}");
            inner.record_stream(Err("busy".into()), slot, what, &current);
            assert!(lock(slot).is_none(), "{what}");
            assert!(engine.snapshot().audio_error.is_some(), "{what}");
            *lock(&inner.input_error) = None;
        }
    }

    /// The soundboard's track (source `unknown`) is in the grant only for a member who may speak.
    #[test]
    fn the_soundboard_follows_the_grant_like_every_source() {
        let grant =
            |can_publish, sources: &[ProtoSource]| livekit_protocol::ParticipantPermission {
                can_publish,
                can_publish_sources: sources.iter().map(|source| *source as i32).collect(),
                ..Default::default()
            };
        let allowed = |permission: &livekit_protocol::ParticipantPermission| {
            may_publish_source(Some(permission), TrackSource::Unknown)
        };
        assert!(may_publish_source(None, TrackSource::Unknown));
        assert!(allowed(&grant(true, &[])));
        assert!(allowed(&grant(
            true,
            &[ProtoSource::Microphone, ProtoSource::Unknown]
        )));
        assert!(!allowed(&grant(false, &[])));
        // A mute or a role without the mic: video stays, the soundboard goes.
        assert!(!allowed(&grant(true, &[ProtoSource::Camera])));
    }

    /// Every call's room caps the publisher's estimator at 100 Mbps, which lifts libwebrtc's
    /// 5 Mbps probe ceiling (#1156); the rest is what the engine always asked for.
    #[test]
    fn room_options_cap_the_publisher_estimator_at_100_mbps() {
        let options = room_options();
        assert_eq!(options.publisher_max_bitrate_bps, Some(100_000_000));
        assert!(!options.auto_subscribe && options.dynacast && !options.adaptive_stream);
        assert_eq!(options.join_retries, 0, "`connect_room` does the retrying");
    }

    #[test]
    fn our_ring_is_the_servers_word_only_with_no_threshold() {
        // Voice activity with no threshold: the mic's noise floor is always above it.
        assert!(ring_follows_server(false, 0));
        // A threshold, or push to talk (on while held and above it): the mic's own level.
        assert!(!ring_follows_server(false, 1));
        assert!(!ring_follows_server(false, 40));
        assert!(!ring_follows_server(true, 0));
        assert!(!ring_follows_server(true, 40));
    }

    /// The report stream as the app hands it to core: the whole snapshot as one `(call, voice)`
    /// report, read at every `ViewChanged { Voice }`. That is exactly every point a reader can wake
    /// up between two writes, so a pairing the reader could ever see is recorded here.
    #[derive(Default)]
    struct Reports {
        stream: Mutex<Option<watch::Receiver<MediaSnapshot>>>,
        seen: Mutex<Vec<(u64, VoiceStatus, Option<String>)>>,
    }

    impl Reports {
        fn new(engine: &LiveKitEngine) -> Arc<Self> {
            Arc::new(Self {
                stream: Mutex::new(Some(engine.subscribe())),
                seen: Mutex::new(Vec::new()),
            })
        }

        fn seen(&self) -> Vec<(u64, VoiceStatus, Option<String>)> {
            lock(&self.seen).clone()
        }
    }

    impl EventSink for Reports {
        fn on_event(&self, event: CoreEvent) {
            let CoreEvent::ViewChanged {
                view: ViewKey::Voice,
            } = event
            else {
                return;
            };
            let mut stream = lock(&self.stream);
            let Some(stream) = stream.as_mut() else {
                return;
            };
            let snapshot = stream.borrow_and_update().clone();
            lock(&self.seen).push((snapshot.call, snapshot.voice.status, snapshot.voice.error));
        }
    }

    /// An engine on a virtual sound card, so a test never opens the machine's own.
    fn engine() -> (LiveKitEngine, Arc<Reports>) {
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(crate::audio::virtual_io::VirtualIo::new()),
            ..EngineOptions::default()
        });
        let reports = Reports::new(&engine);
        engine.set_event_sink(reports.clone());
        (engine, reports)
    }

    /// A session that never calls doesn't start the media runtime's four threads: the settings
    /// the app pushes at sign-in (mute, deafen, push-to-talk, voice activity, volumes, demands)
    /// and a leave with nothing joined all work without it. The first join starts it.
    #[test]
    fn the_media_runtime_starts_at_the_first_join_and_not_before() {
        let (engine, _reports) = engine();
        engine.set_muted(true);
        engine.set_deafened(true);
        engine.set_deafened(false);
        engine.set_server_muted(true);
        engine.set_ptt_mode(true);
        engine.set_ptt_pressed(true);
        engine.set_vad_threshold(40);
        engine.set_participant_volume("priya", 150);
        engine.set_video_demands(Vec::new());
        // The test's own runtime, as core's would be: not the engine's.
        let test_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        test_runtime.block_on(MediaEngine::disconnect(&engine));
        test_runtime.block_on(MediaEngine::stop_screen_share(&engine));
        assert!(
            test_runtime
                .block_on(MediaEngine::diagnostics(&engine))
                .is_none()
        );
        assert!(engine.inner.runtime.started().is_none());
        assert!(engine.snapshot().voice.channel_id.is_none());

        // Nothing answers there; the join fails, but on the runtime it started.
        let joined = test_runtime.block_on(MediaEngine::connect(
            &engine,
            "ws://127.0.0.1:1".into(),
            "token".into(),
            1,
        ));
        assert!(joined.is_err());
        assert!(engine.inner.runtime.started().is_some());
    }

    /// A live call has a session; the next `connect` ends it before it joins.
    async fn call_1_connected(engine: &LiveKitEngine) {
        engine.inner.update_snapshot(|snapshot| {
            snapshot.call = 1;
            snapshot.voice.status = VoiceStatus::Connected;
        });
        // No task listens here: `leave_call` only sends, and ignores whether anyone heard.
        let (leave, _) = watch::channel(false);
        *lock(&engine.inner.session) = Some(Session {
            leave,
            device_task: tokio::spawn(async {}),
            ring_task: tokio::spawn(async {}),
            task: tokio::spawn(async {}),
            mic_pump: tokio::spawn(async {}),
        });
    }

    /// A kick, a deleted room or a rejoin given up ends the call with no one calling
    /// `disconnect`: the session's own tasks stop with it.
    #[tokio::test]
    async fn a_call_that_ends_by_itself_stops_its_session_tasks() {
        let (engine, _reports) = engine();
        engine.inner.update_snapshot(|snapshot| {
            snapshot.call = 1;
            snapshot.voice.status = VoiceStatus::Connected;
        });
        let (leave, _) = watch::channel(false);
        let device_task = tokio::spawn(engine.inner.clone().watch_devices());
        let ring_task = tokio::spawn(engine.inner.clone().watch_ring());
        let mic_pump = tokio::spawn(std::future::pending::<()>());
        let tasks = [
            ("device watcher", device_task.abort_handle()),
            ("ring", ring_task.abort_handle()),
            ("mic pump", mic_pump.abort_handle()),
        ];
        *lock(&engine.inner.session) = Some(Session {
            leave,
            task: tokio::spawn(async {}),
            device_task,
            ring_task,
            mic_pump,
        });

        engine.inner.end_call(1, "removed from the call".into());

        assert!(lock(&engine.inner.session).is_none());
        for (what, task) in tasks {
            let stopped = tokio::time::timeout(Duration::from_secs(5), async {
                while !task.is_finished() {
                    tokio::task::yield_now().await;
                }
            })
            .await;
            assert!(stopped.is_ok(), "the {what} task is still running");
        }
    }

    /// A sound server still coming back lists a device it can't open yet: each poll tries again,
    /// saying so meanwhile, and the other stream opening doesn't take the message away.
    #[test]
    fn a_stream_that_fails_to_reopen_is_tried_again_at_the_next_poll() {
        let io = crate::audio::virtual_io::VirtualIo::new();
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io.clone()),
            ..EngineOptions::default()
        });
        let mut watch = DeviceWatch::default();
        let mut poll = || {
            let devices = AudioIo::devices(&io).unwrap();
            engine.inner.apply_devices(&mut watch, devices);
        };
        let (mic_tx, _mic_rx) = tokio::sync::mpsc::channel(1);
        // Busy as the call starts.
        io.set_open_fails("mic-0", true);
        engine.inner.start_audio(mic_tx);
        let error = || engine.snapshot().audio_error;
        assert!(!engine.inner.input_stream_open());
        assert!(error().is_some_and(|error| error.starts_with("microphone:")));
        poll();
        assert!(error().is_some(), "still busy, still said");
        io.set_open_fails("mic-0", false);
        poll();
        assert!(engine.inner.input_stream_open(), "tried again");
        assert_eq!(error(), None);

        // And the speakers, lost mid-call.
        io.set_open_fails("spk-0", true);
        engine.inner.output_lost.store(true, Ordering::Relaxed);
        poll();
        assert!(error().is_some_and(|error| error.starts_with("speakers:")));
        // A mic reopened meanwhile leaves the speakers' message.
        engine.inner.input_lost.store(true, Ordering::Relaxed);
        poll();
        assert!(error().is_some_and(|error| error.starts_with("speakers:")));
        io.set_open_fails("spk-0", false);
        poll();
        assert_eq!(error(), None);
        assert_eq!(io.opened_outputs().len(), 2);
    }

    /// Nothing answers there, so call 2's own connect fails; how the reports on the way there are
    /// stamped is the point of these tests.
    async fn join_2(engine: &LiveKitEngine) -> Result<(), CoreError> {
        let join = engine.inner.next_join();
        engine
            .inner
            .clone()
            .join("ws://127.0.0.1:1".into(), "token".into(), 2, join)
            .await
    }

    /// The teardown of the call a move replaces must carry that call's number. Stamped with the
    /// new call's instead, it reaches core as "the new call connected and dropped at once" while
    /// it is still connecting, and the join fails ("the call ended as it started").
    #[tokio::test]
    async fn a_move_tears_the_old_call_down_under_its_own_number() {
        let (engine, reports) = engine();
        call_1_connected(&engine).await;
        assert!(join_2(&engine).await.is_err(), "no server listens there");

        let seen = reports.seen();
        // Call 1's room went, and the report says it was call 1.
        assert!(
            seen.iter()
                .any(|(call, status, _)| *call == 1 && *status == VoiceStatus::Disconnected),
            "{seen:?}"
        );
        // The first report to bear call 2's number is call 2's own connecting.
        let first = seen
            .iter()
            .find(|(call, ..)| *call == 2)
            .unwrap_or_else(|| panic!("no report for call 2: {seen:?}"));
        assert_eq!(first.1, VoiceStatus::Connecting, "{seen:?}");
    }

    /// The probe only looks: a fresh engine has never seen a runtime, and asking makes none.
    #[test]
    fn a_fresh_engine_has_no_webrtc_runtime() {
        let (engine, _) = engine();
        assert!(!engine.webrtc_alive());
        assert!(Weak::ptr_eq(&lock(&engine.inner.webrtc), &Weak::new()));
    }

    /// The trim after a call never runs once another call has begun, even before it connects.
    #[test]
    fn a_call_that_ended_is_idle_until_the_next_one_begins() {
        let (engine, _) = engine();
        let inner = &engine.inner;
        inner.set_status(1, VoiceStatus::Connected, None);
        assert!(!inner.idle_since(1), "a live call isn't idle");
        inner.set_status(1, VoiceStatus::Disconnected, None);
        assert!(inner.idle_since(1));
        inner.set_status(2, VoiceStatus::Connecting, None);
        assert!(!inner.idle_since(1), "the next call is connecting");
        inner.set_status(2, VoiceStatus::Disconnected, None);
        assert!(!inner.idle_since(1), "call 1's trim is stale");
        assert!(inner.idle_since(2));
    }

    /// Old clients' `soundboard` tracks follow the soundboard's volume and mute.
    #[test]
    fn a_soundboard_track_is_mixed_as_one_whatever_its_source() {
        for source in [TrackSource::Unknown, TrackSource::Microphone] {
            assert_eq!(
                audio_source_of(soundboard::TRACK_NAME, source),
                AudioSource::Soundboard
            );
        }
        assert_eq!(
            audio_source_of("", TrackSource::ScreenshareAudio),
            AudioSource::ScreenShare
        );
        assert_eq!(
            audio_source_of("", TrackSource::Microphone),
            AudioSource::Microphone
        );
    }

    /// Only a decision someone made ends the call; a failure rejoins. The web's list exactly.
    #[test]
    fn only_a_kick_a_deleted_room_or_a_second_session_ends_the_call() {
        for reason in [
            DisconnectReason::DuplicateIdentity,
            DisconnectReason::ParticipantRemoved,
            DisconnectReason::RoomDeleted,
        ] {
            assert!(server_meant_it(reason), "{reason:?} ends the call");
        }
        for reason in [
            // Never our own: our leave ends the room before any event.
            DisconnectReason::ClientInitiated,
            // A room everyone dropped out of at once (a server restart): rejoining reopens it.
            DisconnectReason::RoomClosed,
            DisconnectReason::UnknownReason,
            DisconnectReason::ServerShutdown,
            DisconnectReason::SignalClose,
            DisconnectReason::StateMismatch,
            DisconnectReason::JoinFailure,
            DisconnectReason::Migration,
            DisconnectReason::ConnectionTimeout,
            DisconnectReason::MediaFailure,
        ] {
            assert!(!server_meant_it(reason), "{reason:?} rejoins");
        }
    }

    /// A call whose room closing ends it (a DM's), or doesn't (a voice channel's).
    struct RoomClose(bool);

    impl TokenSource for RoomClose {
        fn token(&self) -> Pin<Box<dyn Future<Output = Result<String, CoreError>> + Send>> {
            Box::pin(async { Ok("token".into()) })
        }

        fn room_close_ends_call(&self) -> bool {
            self.0
        }
    }

    #[test]
    fn a_closed_room_ends_a_dm_call_and_a_channels_is_rejoined() {
        let (engine, _) = engine();
        let closed = DisconnectReason::RoomClosed;
        assert!(!engine.inner.ends_the_call(closed), "no call to ask about");
        engine.set_token_source(Arc::new(RoomClose(true)));
        assert!(engine.inner.ends_the_call(closed), "a DM call ends");
        assert!(
            !engine.inner.ends_the_call(DisconnectReason::ServerShutdown),
            "a lost DM call is still rejoined"
        );
        assert!(engine.inner.ends_the_call(DisconnectReason::RoomDeleted));
        engine.set_token_source(Arc::new(RoomClose(false)));
        assert!(
            !engine.inner.ends_the_call(closed),
            "a voice channel rejoins"
        );
    }

    /// Nothing listens here, so every rejoin attempt fails at once.
    const DEAD: &str = "ws://127.0.0.1:1";

    fn engine_with(policy: RejoinPolicy) -> LiveKitEngine {
        LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(crate::audio::virtual_io::VirtualIo::new()),
            rejoin: policy,
            ..EngineOptions::default()
        })
    }

    fn quick(max_attempts: u32) -> RejoinPolicy {
        RejoinPolicy {
            first_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(1),
            max_attempts,
            ..RejoinPolicy::default()
        }
    }

    /// Runs a rejoin against `DEAD` in the background, as `supervise` would after a lost room.
    fn rejoining(engine: &LiveKitEngine) -> (JoinHandle<RejoinEnd>, watch::Sender<bool>) {
        let inner = engine.inner.clone();
        let (leave, mut leave_rx) = watch::channel(false);
        let task = tokio::spawn(async move {
            let mut token = "token".to_owned();
            match inner.rejoin(DEAD, &mut token, &mut leave_rx).await {
                Ok(_) => panic!("nothing listens there"),
                Err(end) => end,
            }
        });
        (task, leave)
    }

    /// The web gives up after about 4 minutes; so does this, with or without a token source, and
    /// the call ends saying why instead of "Reconnecting" forever.
    #[tokio::test]
    async fn a_rejoin_gives_up_after_its_attempts_and_says_why() {
        let engine = engine_with(quick(3));
        let (task, _leave) = rejoining(&engine);
        let end = tokio::time::timeout(Duration::from_secs(30), task)
            .await
            .expect("gives up in time")
            .unwrap();
        let RejoinEnd::GaveUp(why) = end else {
            panic!("gave up, not left: {end:?}");
        };
        assert!(why.contains("after 3 attempts"), "{why}");
    }

    /// Offline, an attempt could only fail: none is made or counted until the network is back.
    #[tokio::test]
    async fn a_rejoin_waits_for_the_network_without_spending_attempts() {
        let engine = engine_with(quick(2));
        engine.connectivity_changed(false);
        let (task, _leave) = rejoining(&engine);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!task.is_finished(), "still waiting for the network");
        assert_eq!(engine.snapshot().last_error, None, "no attempt was made");
        assert_eq!(engine.snapshot().rejoin_attempt, Some(1));

        engine.connectivity_changed(true);
        let end = tokio::time::timeout(Duration::from_secs(30), task)
            .await
            .expect("tries once the network is back")
            .unwrap();
        assert!(
            matches!(&end, RejoinEnd::GaveUp(why) if why.contains("after 2 attempts")),
            "{end:?}"
        );
    }

    /// The network coming back (or the machine waking) cuts the backoff short.
    #[tokio::test]
    async fn the_network_coming_back_skips_the_rest_of_the_backoff() {
        let engine = engine_with(RejoinPolicy {
            first_delay: Duration::from_secs(120),
            max_delay: Duration::from_secs(120),
            max_attempts: 2,
            ..RejoinPolicy::default()
        });
        let (task, _leave) = rejoining(&engine);
        let started = Instant::now();
        while engine.snapshot().last_error.is_none() {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the first attempt never failed"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // Now in a two-minute wait.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!task.is_finished());
        engine.connectivity_changed(true);
        let end = tokio::time::timeout(Duration::from_secs(30), task)
            .await
            .expect("the second attempt ran without waiting out the backoff")
            .unwrap();
        assert!(matches!(end, RejoinEnd::GaveUp(_)), "{end:?}");
    }

    /// Hanging up ends a rejoin at once, even in the middle of a long wait.
    #[tokio::test]
    async fn leaving_ends_a_rejoin_in_its_backoff() {
        let engine = engine_with(RejoinPolicy {
            first_delay: Duration::from_secs(120),
            max_delay: Duration::from_secs(120),
            ..RejoinPolicy::default()
        });
        let (task, leave) = rejoining(&engine);
        let started = Instant::now();
        while engine.snapshot().last_error.is_none() {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the first attempt never failed"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let _ = leave.send(true);
        let end = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("left at once")
            .unwrap();
        assert_eq!(end, RejoinEnd::Left);
    }

    struct NoCall;

    impl TokenSource for NoCall {
        fn room_close_ends_call(&self) -> bool {
            false
        }

        fn token(&self) -> Pin<Box<dyn Future<Output = Result<String, CoreError>> + Send>> {
            Box::pin(async {
                Err(CoreError::Unavailable {
                    what: "a voice token outside a call".into(),
                })
            })
        }
    }

    /// Core ended the call (access lost, channel gone): the token source says there's no call, and
    /// the rejoin stops without another attempt.
    #[tokio::test]
    async fn a_rejoin_stops_when_core_has_no_call_left() {
        let engine = engine_with(quick(20));
        engine.set_token_source(Arc::new(NoCall));
        let (task, _leave) = rejoining(&engine);
        let end = tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .expect("stops at once")
            .unwrap();
        assert!(
            matches!(&end, RejoinEnd::GaveUp(why) if why.contains("outside a call")),
            "{end:?}"
        );
        assert_eq!(engine.snapshot().last_error, None, "no connect was tried");
    }

    /// A first join has nothing to tear down, but the engine's last word is still a `Disconnected`
    /// from before it. That must not be reported as the new call's.
    #[tokio::test]
    async fn a_first_join_never_inherits_the_disconnected_it_starts_from() {
        let (engine, reports) = engine();
        assert!(join_2(&engine).await.is_err(), "no server listens there");

        let seen = reports.seen();
        let first = seen
            .iter()
            .find(|(call, ..)| *call == 2)
            .unwrap_or_else(|| panic!("no report for call 2: {seen:?}"));
        assert_eq!(first.1, VoiceStatus::Connecting, "{seen:?}");
        assert!(
            !seen.iter().any(|(call, status, error)| *call == 2
                && *status == VoiceStatus::Disconnected
                && error.is_none()),
            "{seen:?}"
        );
    }
    // ---- Hot-plug: a chosen device that comes back. ----

    /// A call's audio on a virtual card with a USB headset, polled by hand.
    struct Plugged {
        io: crate::audio::virtual_io::VirtualIo,
        engine: LiveKitEngine,
        watch: DeviceWatch,
        _mic_rx: mpsc::Receiver<Vec<i16>>,
    }

    impl Plugged {
        /// The headset chosen for both mic and speakers, with audio open on it.
        fn chosen() -> Self {
            let io = crate::audio::virtual_io::VirtualIo::new();
            io.plug_in("usb", true);
            io.plug_in("usb", false);
            let engine = LiveKitEngine::new(EngineOptions {
                audio_io: Arc::new(io.clone()),
                ..EngineOptions::default()
            });
            engine.select_input(Some("usb".into()));
            engine.select_output(Some("usb".into()));
            let (tx, rx) = mpsc::channel(8);
            engine.inner.start_audio(tx);
            let mut plugged = Self {
                io,
                engine,
                watch: DeviceWatch::default(),
                _mic_rx: rx,
            };
            plugged.poll();
            plugged
        }

        /// One poll of the device list.
        fn poll(&mut self) {
            let devices = self.io.devices().expect("devices");
            self.engine.inner.apply_devices(&mut self.watch, devices);
        }

        fn mics(&self) -> Vec<Option<String>> {
            self.io.opened_inputs()
        }

        fn speakers(&self) -> Vec<Option<String>> {
            self.io.opened_outputs()
        }
    }

    fn usb() -> Option<String> {
        Some("usb".into())
    }

    /// The headset drops out and comes back mid-call: the call falls back to the default, then
    /// returns to the headset, both mic and speakers. The choice is never lost.
    #[test]
    fn the_chosen_headset_returns_to_the_call_when_it_is_plugged_back_in() {
        let mut call = Plugged::chosen();
        assert_eq!(call.mics(), [usb()]);
        assert_eq!(call.speakers(), [usb()]);

        call.io.unplug("usb");
        call.poll();
        assert_eq!(call.mics(), [usb(), None], "on the default meanwhile");
        assert_eq!(call.speakers(), [usb(), None]);

        call.io.plug_in("usb", true);
        call.io.plug_in("usb", false);
        // Listed once: not yet trusted.
        call.poll();
        assert_eq!(call.mics(), [usb(), None]);
        call.poll();
        assert_eq!(call.mics(), [usb(), None, usb()], "back on the headset");
        assert_eq!(call.speakers(), [usb(), None, usb()]);
        // And steady from here on: more polls open nothing.
        call.poll();
        call.poll();
        assert_eq!(call.mics().len(), 3);
        assert_eq!(call.speakers().len(), 3);
        let choices = call.engine.choices();
        assert_eq!(
            choices.input_device,
            usb(),
            "the choice outlives the unplug"
        );
        assert_eq!(choices.output_device, usb());
    }

    /// A headset that glitches (listed one poll, gone the next) restarts nothing on its way back,
    /// and each sustained absence costs one move to the default, not one per poll.
    #[test]
    fn a_headset_that_comes_and_goes_does_not_restart_the_audio_each_time() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        call.poll();
        call.poll();
        assert_eq!(call.mics(), [usb(), None], "away for three polls: one move");

        for _ in 0..4 {
            call.io.plug_in("usb", true);
            call.poll();
            call.io.unplug("usb");
            call.poll();
        }
        assert_eq!(
            call.mics(),
            [usb(), None],
            "each glitch was too short to trust"
        );
        assert_eq!(call.speakers().len(), 2);

        // The same list again and again opens nothing either.
        for _ in 0..5 {
            call.poll();
        }
        assert_eq!(call.mics().len(), 2);
    }

    /// The headset returns but won't open (busy): the call goes back to the default, not to
    /// silence.
    #[test]
    fn a_returned_headset_that_will_not_open_leaves_the_call_on_the_default() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        call.io.plug_in("usb", true);
        call.io.plug_in("usb", false);
        call.io.set_open_fails("usb", true);
        call.poll();
        call.poll();
        assert_eq!(call.mics(), [usb(), None, None], "reopened on the default");
        assert_eq!(call.speakers(), [usb(), None, None]);
        assert!(lock(&call.engine.inner.input_stream).is_some());
        assert!(lock(&call.engine.inner.output_stream).is_some());
    }

    /// A call that starts while the chosen device is present opens it, even if the last call
    /// saw it go away.
    #[test]
    fn a_new_call_starts_on_the_chosen_device_after_the_last_call_lost_it() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        call.engine.inner.stop_audio();
        call.io.plug_in("usb", true);
        call.io.plug_in("usb", false);
        let (tx, _rx) = mpsc::channel(8);
        call.engine.inner.start_audio(tx);
        assert_eq!(call.mics().last(), Some(&usb()));
        assert_eq!(call.speakers().last(), Some(&usb()));
    }

    /// Another device appearing, or leaving, does nothing for a call that isn't using it.
    #[test]
    fn a_stranger_device_coming_and_going_touches_nothing() {
        let mut call = Plugged::chosen();
        call.io.plug_in("other", true);
        call.poll();
        call.poll();
        call.io.unplug("other");
        call.poll();
        call.poll();
        assert_eq!(call.mics(), [usb()]);
        assert_eq!(call.speakers(), [usb()]);
    }

    /// Someone who picks another device while the first is away keeps it when the first returns.
    #[test]
    fn a_device_picked_meanwhile_is_kept_when_the_first_one_returns() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        call.io.plug_in("desk", true);
        call.poll();
        call.engine.select_input(Some("desk".into()));
        assert_eq!(call.mics(), [usb(), None, Some("desk".into())]);

        call.io.plug_in("usb", true);
        call.io.plug_in("usb", false);
        call.poll();
        call.poll();
        call.poll();
        assert_eq!(
            call.mics(),
            [usb(), None, Some("desk".into())],
            "the first headset's return changes nothing for the mic"
        );
        // The speakers still wanted the headset, and went back to it.
        assert_eq!(call.speakers(), [usb(), None, usb()]);
    }

    /// The default moving still moves a stream that is on the default, whether chosen or fallen
    /// back to.
    #[test]
    fn a_stream_on_the_fallback_follows_the_default() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        assert_eq!(call.mics(), [usb(), None]);
        call.io.plug_in("dock", true);
        call.io.set_default_input("dock");
        call.poll();
        assert_eq!(
            call.mics(),
            [usb(), None, None],
            "reopened on the new default"
        );
    }

    /// Our preview asks the engine where its tile is: the largest demand for its sid, focused if
    /// any is.
    #[test]
    fn our_preview_is_shown_at_the_largest_demand_for_its_sid() {
        struct NoSink;
        impl VideoSink for NoSink {
            fn on_frame(&self, _: &str, _: &crate::VideoFrameRef<'_>) {}
            fn on_track_ended(&self, _: &str) {}
        }
        let mut wanted = Wanted::default();
        wanted.demands.insert(
            "one".into(),
            VideoDemand {
                track_sid: "own".into(),
                width_px: 320,
                height_px: 180,
                focused: false,
            },
        );
        wanted.demands.insert(
            "two".into(),
            VideoDemand {
                track_sid: "own".into(),
                width_px: 1280,
                height_px: 720,
                focused: true,
            },
        );
        assert_eq!(
            wanted.shown_at("own"),
            Some(ShownAt {
                width_px: 1280,
                height_px: 720,
                focused: true,
            })
        );
        assert_eq!(wanted.shown_at("other"), None);

        let (engine, _reports) = engine();
        let shown = DemandedPreview {
            sink: Arc::new(NoSink),
            engine: Arc::downgrade(&engine.inner),
        };
        assert_eq!(shown.shown_at("own"), None);
        engine.set_video_demands(vec![VideoDemand {
            track_sid: "own".into(),
            width_px: 640,
            height_px: 360,
            focused: false,
        }]);
        assert_eq!(
            shown.shown_at("own"),
            Some(ShownAt {
                width_px: 640,
                height_px: 360,
                focused: false,
            })
        );
        engine.set_video_demands(Vec::new());
        assert_eq!(shown.shown_at("own"), None);
        drop(engine);
        assert_eq!(shown.shown_at("own"), None);
    }

    /// The reason strings the engine writes for the endings the server meant are the ones core
    /// sorts (`VoiceEndReason::from_engine_error`).
    #[test]
    fn the_endings_the_server_meant_are_the_ones_core_names() {
        use semaphore_core::model::VoiceEndReason;
        for (reason, sorted) in [
            (
                DisconnectReason::DuplicateIdentity,
                VoiceEndReason::DuplicateIdentity,
            ),
            (
                DisconnectReason::ParticipantRemoved,
                VoiceEndReason::ParticipantRemoved,
            ),
            (DisconnectReason::RoomDeleted, VoiceEndReason::RoomDeleted),
        ] {
            assert!(server_meant_it(reason));
            assert_eq!(
                VoiceEndReason::from_engine_error(&format!("{reason:?}")),
                Some(sorted),
                "{reason:?}"
            );
        }
    }

    /// A mute lands while another thread, having read the mic as open, is about to apply that:
    /// the mute is what stands.
    #[test]
    fn a_mute_is_not_undone_by_a_run_that_read_an_older_one() {
        use std::sync::mpsc;
        let (engine, _) = engine();
        let (paused_tx, paused) = mpsc::channel();
        let (resume, resume_rx) = mpsc::channel::<()>();
        *lock(&engine.inner.mic_apply_pause) = Some(Box::new(move || {
            let _ = paused_tx.send(());
            let _ = resume_rx.recv();
        }));
        std::thread::scope(|scope| {
            scope.spawn(|| engine.inner.apply_mic_state());
            paused.recv().unwrap();
            let (muted_tx, muted) = mpsc::channel();
            let engine = &engine;
            scope.spawn(move || {
                engine.set_muted(true);
                let _ = muted_tx.send(());
            });
            // The mute either finishes or is waiting its turn behind the paused run.
            let _ = muted.recv_timeout(Duration::from_millis(200));
            resume.send(()).unwrap();
        });
        assert!(!engine.inner.mic_gate.load(Ordering::SeqCst));
    }

    /// A sound card whose next mic open waits to be let go.
    struct SlowIo {
        io: crate::audio::virtual_io::VirtualIo,
        hold: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    }

    impl AudioIo for SlowIo {
        fn devices(&self) -> Result<AudioDevices, String> {
            self.io.devices()
        }

        fn open_input(
            &self,
            device: Option<&str>,
            on_audio: crate::audio::InputCallback,
            on_error: ErrorCallback,
        ) -> Result<AudioStream, String> {
            let hold = lock(&self.hold).take();
            if let Some((entered, release)) = hold {
                let _ = entered.send(());
                let _ = release.recv();
            }
            self.io.open_input(device, on_audio, on_error)
        }

        fn open_output(
            &self,
            device: Option<&str>,
            on_audio: crate::audio::OutputCallback,
            on_error: ErrorCallback,
        ) -> Result<AudioStream, String> {
            self.io.open_output(device, on_audio, on_error)
        }
    }

    /// The device watcher, or a settings change, reopens the mic as the call ends.
    #[test]
    fn a_mic_that_opens_after_the_call_ended_is_closed_again() {
        use std::sync::mpsc;
        let slow = Arc::new(SlowIo {
            io: crate::audio::virtual_io::VirtualIo::new(),
            hold: Mutex::default(),
        });
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: slow.clone(),
            ..EngineOptions::default()
        });
        let (mic_tx, _mic_rx) = tokio::sync::mpsc::channel(1);
        engine.inner.start_audio(mic_tx);
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        *lock(&slow.hold) = Some((entered_tx, release_rx));
        engine.inner.input_lost.store(true, Ordering::Relaxed);
        std::thread::scope(|scope| {
            scope.spawn(|| engine.inner.reopen_lost_streams());
            entered.recv().unwrap();
            // Doesn't wait for the open.
            engine.inner.stop_audio();
            release.send(()).unwrap();
        });
        assert!(!engine.inner.input_stream_open());
        let started = std::time::Instant::now();
        while slow.io.open_streams() > 0 {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the mic stayed open"
            );
            std::thread::yield_now();
        }
    }

    /// A call on a slow sound card whose mic retry is stuck opening; `meanwhile` runs then.
    fn during_a_mic_retry(engine: &LiveKitEngine, slow: &SlowIo, meanwhile: impl FnOnce()) {
        use std::sync::mpsc;
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        *lock(&slow.hold) = Some((entered_tx, release_rx));
        engine.inner.input_lost.store(true, Ordering::Relaxed);
        std::thread::scope(|scope| {
            scope.spawn(|| engine.inner.reopen_lost_streams());
            entered.recv().unwrap();
            meanwhile();
            release.send(()).unwrap();
        });
    }

    fn slow_engine() -> (LiveKitEngine, Arc<SlowIo>) {
        let slow = Arc::new(SlowIo {
            io: crate::audio::virtual_io::VirtualIo::new(),
            hold: Mutex::default(),
        });
        slow.io.plug_in("mic-1", true);
        slow.io.plug_in("mic-2", true);
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: slow.clone(),
            ..EngineOptions::default()
        });
        (engine, slow)
    }

    /// The last stream opened is the one the call keeps.
    #[test]
    fn a_mic_picked_while_a_retry_is_opening_is_the_one_that_stays() {
        for old_fails in [false, true] {
            let (engine, slow) = slow_engine();
            let (mic_tx, _mic_rx) = tokio::sync::mpsc::channel(1);
            engine.inner.start_audio(mic_tx);
            engine.select_input(Some("mic-2".into()));
            during_a_mic_retry(&engine, &slow, || {
                // Doesn't wait for the open in progress.
                engine.select_input(Some("mic-1".into()));
                slow.io.set_open_fails("mic-2", old_fails);
            });
            assert_eq!(
                slow.io.opened_inputs().last(),
                Some(&Some("mic-1".to_owned())),
                "old_fails={old_fails}"
            );
            assert!(!lock(&engine.inner.wanted).input_gone);
            assert!(engine.inner.input_stream_open());
        }
    }

    /// A retry of a call that ended must not use up the next call's lost speakers.
    #[test]
    fn a_retry_outliving_its_call_leaves_the_next_calls_speakers_to_be_opened() {
        let (engine, slow) = slow_engine();
        let (mic_tx, _mic_rx) = tokio::sync::mpsc::channel(1);
        engine.inner.start_audio(mic_tx);
        let (next_tx, _next_rx) = tokio::sync::mpsc::channel(1);
        during_a_mic_retry(&engine, &slow, || {
            engine.inner.stop_audio();
            slow.io.set_open_fails("spk-0", true);
            engine.inner.start_audio(next_tx);
            slow.io.set_open_fails("spk-0", false);
        });
        assert!(lock(&engine.inner.output_stream).is_some());
    }
}

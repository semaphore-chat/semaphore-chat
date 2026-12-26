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
use semaphore_core::voice_bitrate::voice_bitrate_bps;
use std::borrow::Cow;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, TryLockError, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

mod api;
mod camera;
mod connect;
mod devices;
mod local_video;
mod media_engine;
mod mic;
mod options;
mod publishing;
mod rejoin;
mod release;
mod remote;
mod replay;
mod room_events;
mod screen;
mod snapshot;
mod sounds;
mod stats;
mod system_audio;
mod test_hooks;
#[cfg(test)]
mod test_support;
mod wanted;

use connect::*;
use local_video::*;
use mic::*;
use options::*;
pub use options::{
    EngineChoices, EngineOptions, MediaSnapshot, MicPreset, RejoinPolicy, TokenSource,
};
use publishing::PublishError;
use publishing::*;
use rejoin::*;
use remote::*;
use replay::ReplayControl;
pub use replay::{ReplayKeep, ReplayOptions, ReplayRecorded, ReplaySnapshot, ReplayStatus};
use room_events::*;
use screen::*;
use sounds::*;
pub use stats::{ShareLayerStats, ShareSendStats};
use system_audio::*;
use test_hooks::*;
pub use test_hooks::{TestHold, TestPoint};
#[cfg(test)]
use test_support::*;
use wanted::*;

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
    /// Changes to the mic's sender run one at a time, so the newest rate lands last.
    bitrate_order: Mutex<()>,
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
    /// Local replay recording: the switches and the running recording.
    replay: Mutex<ReplayControl>,
    /// Held while the share's top layer is set from the recording's state.
    replay_layer: Mutex<()>,
    /// The sound taps its audio callbacks and track pumps hold.
    replay_taps: Arc<crate::replay::Taps>,
}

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
        self.inner.replay_shutdown();
        self.inner.runtime.shut_down();
    }
}

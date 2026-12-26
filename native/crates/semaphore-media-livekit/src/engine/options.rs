//! What a host hands the engine and reads back from it: options, choices and the snapshot.

use super::*;

/// The web client's "Microphone quality" setting, with the same numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MicPreset {
    Standard,
    #[default]
    High,
    Music,
}

impl MicPreset {
    pub(super) fn encoding(self) -> (u64, bool) {
        match self {
            Self::Standard => (48_000, true),
            Self::High => (96_000, true),
            Self::Music => (128_000, false),
        }
    }
}

pub(super) fn quality_view(quality: ConnectionQuality) -> ConnectionQualityView {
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
    fn token(&self, call: u64) -> Pin<Box<dyn Future<Output = Result<String, CoreError>> + Send>>;
    /// Whether the call in progress ends when its room is closed (`Core::room_close_ends_call`),
    /// rather than being rejoined.
    fn room_close_ends_call(&self, call: u64) -> bool;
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

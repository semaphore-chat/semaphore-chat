//! Voice: the LiveKit engine wired to core and to the stage.
//!
//! - The engine reports to core: a task forwards `LiveKitEngine::subscribe()` to
//!   `CallSlot::ingest_media` with the call number each report carries.
//! - Rejoins get fresh tokens from `CallSlot::voice_token`, on the net runtime where reqwest lives.
//! - The presence heartbeat: `CallSlot::refresh_voice_presence` on an interval while the slot lives.
//! - Frames go from the engine's media threads straight into the window's `VideoFrames`.
//! - The stage's buttons come back here as a `VoiceController`.

use crate::runtime::{Activity, Exec};
use crate::settings::StoredCallView;
use semaphore_core::Core;
use semaphore_core::model::{LocalShare, ScreenShareRequest, VideoDemand};
use semaphore_core::platform::{CaptureSource, CoreError, PickerKind, ScreenCapture};
use semaphore_core::servers::CallSlot;
use semaphore_media_livekit::audio::AudioDevices;
use semaphore_media_livekit::{LiveKitEngine, TokenSource, VideoFrameRef, VideoSink};
use semaphore_ui::voice::{
    CallViewPrefs, StageMode, TileDemand, TileFilter, VideoFrames, VoiceController,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, RwLock, Weak};
use std::time::Duration;

/// How often the server hears this client is still in its call. Its presence TTL is 90 s.
pub const HEARTBEAT: Duration = Duration::from_secs(30);

/// Fresh tokens for the engine's rejoins, from the core whose call it is, on the net runtime. Holds
/// the slot weakly: the slot holds the engine, which holds this.
struct SlotTokens {
    slot: Weak<CallSlot>,
    net: tokio::runtime::Handle,
}

impl TokenSource for SlotTokens {
    fn room_close_ends_call(&self, call: u64) -> bool {
        self.slot
            .upgrade()
            .is_some_and(|slot| slot.room_close_ends_call(call))
    }

    fn token(&self, call: u64) -> Pin<Box<dyn Future<Output = Result<String, CoreError>> + Send>> {
        let slot = self.slot.upgrade();
        let task = self.net.spawn(async move {
            match slot {
                Some(slot) => slot.voice_token(call).await,
                None => Err(CoreError::Unavailable {
                    what: "voice".into(),
                }),
            }
        });
        Box::pin(async move {
            task.await.map_err(|error| CoreError::Failed {
                message: error.to_string(),
            })?
        })
    }
}

/// Frames into whichever window's `VideoFrames` is attached. None until the window exists.
#[derive(Default)]
pub struct FramesSink {
    frames: RwLock<Option<Arc<VideoFrames>>>,
}

impl FramesSink {
    pub fn attach(&self, frames: Arc<VideoFrames>) {
        *self.frames.write().unwrap_or_else(|p| p.into_inner()) = Some(frames);
    }

    fn frames(&self) -> Option<Arc<VideoFrames>> {
        self.frames
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

impl VideoSink for FramesSink {
    fn on_frame(&self, track_sid: &str, frame: &VideoFrameRef<'_>) {
        if let Some(frames) = self.frames() {
            frames.push(
                track_sid,
                &gpui_kit::Nv12Frame {
                    width: frame.width,
                    height: frame.height,
                    y: frame.y,
                    y_stride: frame.y_stride,
                    uv: frame.uv,
                    uv_stride: frame.uv_stride,
                },
            );
        }
    }

    fn on_track_ended(&self, track_sid: &str) {
        if let Some(frames) = self.frames() {
            frames.end(track_sid);
        }
    }
}

/// Wires an engine to the call slot every core goes through. Call once, from the thread that built
/// them, before any join. What it starts holds no core and not the slot either: it ends when they
/// go.
pub fn wire(
    engine: &Arc<LiveKitEngine>,
    slot: &Arc<CallSlot>,
    net: &tokio::runtime::Runtime,
    heartbeat: Duration,
    activity: Arc<Activity>,
) -> Arc<FramesSink> {
    engine.set_token_source(Arc::new(SlotTokens {
        slot: Arc::downgrade(slot),
        net: net.handle().clone(),
    }));
    let sink = Arc::new(FramesSink::default());
    engine.set_video_sink(sink.clone());

    let mut reports = engine.subscribe();
    let forwarded = Arc::downgrade(slot);
    net.spawn(async move {
        loop {
            let (call, voice) = {
                let snapshot = reports.borrow_and_update();
                (snapshot.call, snapshot.voice.clone())
            };
            let Some(slot) = forwarded.upgrade() else {
                return;
            };
            slot.ingest_media(call, voice);
            drop(slot);
            activity.bump();
            if reports.changed().await.is_err() {
                return;
            }
        }
    });

    let beating = Arc::downgrade(slot);
    net.spawn(async move {
        let mut interval = tokio::time::interval(heartbeat);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            let Some(slot) = beating.upgrade() else {
                return;
            };
            // Nothing outside a connected call, so a plain timer is enough.
            slot.refresh_voice_presence().await;
        }
    });
    sink
}

/// Asks of the voice UI the app answers on its own thread.
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceRequest {
    /// W4: a right-click on someone's tile, at this point in the window: the participant menu.
    OpenParticipantMenu {
        identity: String,
        position: gpui_kit::Point<gpui_kit::Pixels>,
    },
    /// W4: the soundboard's button; `open` is what its popover should be now.
    ToggleSoundboard(bool),
    /// The soundboard's "Entrance sound" (`root/entrance.rs`).
    OpenEntranceSound,
    /// W4: Capture, while the replay buffer records: the capture dialog (`root/replay.rs`).
    OpenCapture,
    /// Something the bar shows changed: draw again.
    Redraw,
    OpenDevices,
    /// The narrow bar's "more".
    OpenMore,
    /// B11: the call bar's room name: the call view.
    OpenCallView,
    /// The solo panel's Copy link: the voice channel's web link.
    CopyChannelLink,
    /// The call bar's Connection details: the voice debug panel, opened (never toggled shut).
    OpenVoiceDebug,
    /// The call view's Watch or Stop watching on someone's tile.
    Watching {
        watch: semaphore_ui::voice::Watch,
        on: bool,
    },
    /// A screen-share tile's speaker: that share's audio volume.
    ScreenShareVolume {
        identity: String,
        percent: u32,
    },
    /// The call view's layout or "only show people sharing" choice, to save on this device.
    RememberCallView(CallViewPrefs),
    /// The share dialog: the portal's pick, or our grid while the sources are listed.
    OpenShareDialog(PickerKind),
    /// The sources for the grid, or why they couldn't be listed.
    PickerSources(Result<Vec<CaptureSource>, String>),
}

/// The stage's buttons. Mute, deafen, leave, tiles, the camera and the screen share go through core;
/// push-to-talk and devices are the engine's alone.
/// The core the call's controls talk to: the call's server's (#1575).
pub struct CallCore(Mutex<Arc<Core>>);

impl From<Arc<Core>> for CallCore {
    fn from(core: Arc<Core>) -> Self {
        Self(Mutex::new(core))
    }
}

impl CallCore {
    pub fn get(&self) -> Arc<Core> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set(&self, core: Arc<Core>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = core;
    }
}

pub struct AppVoice {
    pub core: CallCore,
    pub engine: Arc<LiveKitEngine>,
    pub exec: Exec,
    /// Who picks what to share: the system's portal, or our picker over this list.
    pub screens: Arc<dyn ScreenCapture>,
    pub requests: async_channel::Sender<VoiceRequest>,
    /// The voice-activity threshold last handed to the engine, which doesn't report it back.
    pub vad_applied: std::sync::atomic::AtomicU8,
}

impl AppVoice {
    /// Hands the engine the saved voice settings: devices, processing, push to talk and the mic
    /// preset. At start, on every change, and again on each join (the preset applies from a join).
    pub fn apply_settings(&self, voice: &crate::settings::VoiceSettings) {
        let wanted = engine_choices(voice);
        let now = self.engine.choices();
        if now.input_device != wanted.input_device {
            log_device("input", wanted.input_device.as_deref());
            self.engine.select_input(wanted.input_device.clone());
        }
        if now.output_device != wanted.output_device {
            log_device("output", wanted.output_device.as_deref());
            self.engine.select_output(wanted.output_device.clone());
        }
        if now.camera_device != wanted.camera_device {
            log_device("camera", wanted.camera_device.as_deref());
            self.engine.select_camera(wanted.camera_device.clone());
        }
        if now.processing != wanted.processing {
            self.engine.set_processing(wanted.processing);
        }
        if now.ptt_mode != wanted.ptt_mode {
            self.engine.set_ptt_mode(wanted.ptt_mode);
        }
        self.engine.set_mic_preset(wanted.preset);
        // Whether a screen share may use Cisco's OpenH264 on a computer with no H.264 encoder of
        // its own; the setting wins even while an already loaded library stays until restart.
        self.engine.set_openh264(voice.openh264);
        // The Video encoder setting: a screen share tries the chosen encoder first.
        self.engine.set_video_encoder(voice.video_encoder.clone());
        // Voice activity's gate: 0 (always open) under push to talk, which gates on the key.
        let threshold = vad_threshold(voice);
        self.engine.set_vad_threshold(threshold);
        self.vad_applied
            .store(threshold, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn devices(&self) -> AudioDevices {
        self.engine.devices()
    }

    /// Starts the share the dialog described: source (`None` on Wayland, where the portal
    /// chooses), box, frame rate and audio.
    pub fn start_share(&self, request: ScreenShareRequest) {
        let core = self.core.get();
        self.exec.fire(async move {
            if let Err(error) = core.start_screen_share(request).await {
                log::warn!("sharing the screen: {error}");
            }
        });
    }

    /// Lists screens and windows for our picker, off the UI thread: thumbnails take a moment.
    pub fn list_sources(&self) {
        let (screens, requests) = (self.screens.clone(), self.requests.clone());
        // Fired, so the activity the rig waits on moves once the list is in.
        self.exec.fire(async move {
            let listed = tokio::task::spawn_blocking(move || {
                screens
                    .sources(semaphore_ui::voice::THUMBNAIL_PX)
                    .map_err(|error| error.to_string())
            })
            .await
            .unwrap_or_else(|error| Err(error.to_string()));
            let _ = requests.try_send(VoiceRequest::PickerSources(listed));
        });
    }
}

impl VoiceController for AppVoice {
    fn set_muted(&self, muted: bool) {
        let core = self.core.get();
        self.exec.fire(async move {
            // The buttons are a person's press: Unmute while deafened undeafens too.
            let _ = core.press_mute(muted).await;
        });
    }

    fn set_deafened(&self, deafened: bool) {
        let core = self.core.get();
        self.exec.fire(async move {
            if let Err(error) = core.set_deafened(deafened).await {
                log::warn!("deafening: {error}");
            }
        });
    }

    fn leave(&self) {
        let core = self.core.get();
        self.exec.fire(async move {
            if let Err(error) = core.leave_voice().await {
                log::warn!("leaving voice: {error}");
            }
        });
    }

    fn set_video_demands(&self, demands: Vec<TileDemand>) {
        let demands: Vec<VideoDemand> = demands;
        self.core.get().set_video_demands(demands);
    }

    fn ptt_pressed(&self, pressed: bool) {
        self.engine.set_ptt_pressed(pressed);
    }

    fn open_settings(&self) {
        let _ = self.requests.try_send(VoiceRequest::OpenDevices);
    }

    fn open_more(&self) {
        let _ = self.requests.try_send(VoiceRequest::OpenMore);
    }

    fn open_call_view(&self) {
        let _ = self.requests.try_send(VoiceRequest::OpenCallView);
    }

    fn copy_channel_link(&self) {
        let _ = self.requests.try_send(VoiceRequest::CopyChannelLink);
    }

    fn open_voice_debug(&self) {
        let _ = self.requests.try_send(VoiceRequest::OpenVoiceDebug);
    }

    fn remember_call_view(&self, prefs: CallViewPrefs) {
        let _ = self
            .requests
            .try_send(VoiceRequest::RememberCallView(prefs));
    }

    fn set_watching(&self, watch: semaphore_ui::voice::Watch, on: bool) {
        let _ = self.requests.try_send(VoiceRequest::Watching { watch, on });
    }

    fn set_screen_share_volume(&self, identity: String, percent: u32) {
        let _ = self
            .requests
            .try_send(VoiceRequest::ScreenShareVolume { identity, percent });
    }

    fn open_participant_menu(&self, identity: String, position: gpui_kit::Point<gpui_kit::Pixels>) {
        let _ = self
            .requests
            .try_send(VoiceRequest::OpenParticipantMenu { identity, position });
    }

    fn play_sound(&self, sound_id: String) {
        let core = self.core.get();
        self.exec.fire(async move {
            // A refusal shows on the soundboard (`SoundboardView::error`).
            if let Err(error) = core.play_sound(sound_id).await {
                log::warn!("playing a sound: {error}");
            }
        });
    }

    fn stop_sound(&self) {
        self.core.get().stop_sound();
    }

    fn retry_soundboard(&self) {
        self.core.get().retry_failed();
    }

    fn toggle_soundboard(&self, open: bool) {
        let _ = self.requests.try_send(VoiceRequest::ToggleSoundboard(open));
    }

    fn open_entrance_sound(&self) {
        let _ = self.requests.try_send(VoiceRequest::OpenEntranceSound);
    }

    fn open_capture(&self) {
        let _ = self.requests.try_send(VoiceRequest::OpenCapture);
    }

    fn set_camera(&self, on: bool) {
        let core = self.core.get();
        self.exec.fire(async move {
            if let Err(error) = core.set_camera(on).await {
                log::warn!("camera: {error}");
            }
        });
    }

    /// On: stop. Off or failed: the share dialog on every platform, which then either lists our
    /// sources or hands over to the portal.
    fn toggle_screen_share(&self) {
        match self.core.get().voice().local.screen {
            LocalShare::On => {
                let core = self.core.get();
                self.exec.fire(async move {
                    let _ = core.stop_screen_share().await;
                });
            }
            // The bar doesn't offer this, but a stale click mustn't start a second share.
            LocalShare::Starting => {}
            LocalShare::Off | LocalShare::Failed { .. } => {
                let kind = self.screens.picker();
                let _ = self.requests.try_send(VoiceRequest::OpenShareDialog(kind));
                if kind == PickerKind::Listed {
                    self.list_sources();
                }
            }
        }
    }
}

/// Before a join that takes over another server's call: the mute and deafen the person has
/// there, on the core about to join. A moderator's mute there still holds here.
pub async fn take_over_mute(core: &Core, muted: bool, deafened: bool) {
    let _ = core.set_muted(muted || deafened).await;
    let _ = core.set_deafened(deafened).await;
}

/// A chosen device, in the voice event log: `system-default` when the system picks.
fn log_device(which: &str, id: Option<&str>) {
    log::debug!(
        "voice device changed which={} device={} default={}",
        which,
        device_label(id),
        id.is_none()
    );
    log::info!(
        target: "voice",
        "device-changed which={} device={}",
        which,
        device_label(id)
    );
}

/// A device as the voice log names it: `system-default`, or a short hash of its id. The raw id is
/// a stable hardware identifier (a serial number in some), and the log only needs to tell one
/// change from the next.
fn device_label(id: Option<&str>) -> String {
    use std::hash::{Hash as _, Hasher as _};
    let Some(id) = id else {
        return "system-default".to_owned();
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hasher);
    format!("#{:08x}", hasher.finish() as u32)
}

/// The voice-activity threshold the engine gates the mic at, 0..=100.
pub fn vad_threshold(voice: &crate::settings::VoiceSettings) -> u8 {
    match voice.input_mode {
        crate::settings::InputMode::VoiceActivity { threshold } => threshold.min(100),
        crate::settings::InputMode::PushToTalk => 0,
    }
}

/// What the engine should hold for these settings.
pub fn engine_choices(
    voice: &crate::settings::VoiceSettings,
) -> semaphore_media_livekit::EngineChoices {
    use crate::settings::{InputMode, MicQuality};
    use semaphore_media_livekit::MicPreset;
    semaphore_media_livekit::EngineChoices {
        input_device: voice.input_device.clone(),
        output_device: voice.output_device.clone(),
        camera_device: voice.camera_device.clone(),
        ptt_mode: voice.input_mode == InputMode::PushToTalk,
        preset: match voice.mic_quality {
            MicQuality::Standard => MicPreset::Standard,
            MicQuality::High => MicPreset::High,
            MicQuality::Music => MicPreset::Music,
        },
        processing: semaphore_media_livekit::audio::apm::AudioProcessing {
            echo_cancellation: voice.echo_cancellation,
            noise_suppression: voice.noise_suppression,
            auto_gain_control: voice.auto_gain,
            ..Default::default()
        },
    }
}

/// The saved call view choices as the stage takes them: the grid and everyone when nothing was
/// saved, and for a layout this build doesn't know.
pub fn call_view_prefs(stored: Option<&StoredCallView>) -> CallViewPrefs {
    let Some(stored) = stored else {
        return CallViewPrefs::default();
    };
    CallViewPrefs {
        layout: match stored.layout.as_str() {
            "sidebar" => StageMode::Sidebar,
            "spotlight" => StageMode::Spotlight,
            _ => StageMode::Grid,
        },
        tiles: if stored.only_sharing {
            TileFilter::Sharing
        } else {
            TileFilter::Everyone
        },
    }
}

/// What the settings file keeps of the stage's choices ([`call_view_prefs`] reads it back).
pub fn stored_call_view(prefs: CallViewPrefs) -> StoredCallView {
    StoredCallView {
        layout: match prefs.layout {
            StageMode::Grid => "grid",
            StageMode::Sidebar => "sidebar",
            StageMode::Spotlight => "spotlight",
        }
        .into(),
        only_sharing: prefs.tiles == TileFilter::Sharing,
    }
}

#[cfg(test)]
mod call_view_tests {
    use super::*;

    #[test]
    fn the_stages_choices_are_saved_and_read_back() {
        assert_eq!(
            call_view_prefs(None),
            CallViewPrefs::default(),
            "nothing saved"
        );
        for layout in [StageMode::Grid, StageMode::Sidebar, StageMode::Spotlight] {
            for tiles in [TileFilter::Everyone, TileFilter::Sharing] {
                let prefs = CallViewPrefs { layout, tiles };
                assert_eq!(call_view_prefs(Some(&stored_call_view(prefs))), prefs);
            }
        }
        let stored = stored_call_view(CallViewPrefs {
            layout: StageMode::Spotlight,
            tiles: TileFilter::Sharing,
        });
        assert_eq!(
            (stored.layout.as_str(), stored.only_sharing),
            ("spotlight", true)
        );
    }

    #[test]
    fn a_layout_this_build_doesnt_know_is_the_grid() {
        let stored = StoredCallView {
            layout: "carousel".into(),
            only_sharing: true,
        };
        assert_eq!(
            call_view_prefs(Some(&stored)),
            CallViewPrefs {
                layout: StageMode::Grid,
                tiles: TileFilter::Sharing,
            }
        );
    }
}

#[cfg(test)]
mod settings_tests {
    use super::engine_choices;
    use crate::settings::{InputMode, MicQuality, VoiceSettings};
    use semaphore_media_livekit::MicPreset;

    #[test]
    fn the_saved_voice_settings_map_onto_the_engine() {
        let defaults = engine_choices(&VoiceSettings::default());
        assert!(!defaults.ptt_mode);
        assert_eq!(defaults.preset, MicPreset::High);
        assert!(defaults.processing.echo_cancellation && defaults.processing.auto_gain_control);
        let chosen = engine_choices(&VoiceSettings {
            input_device: Some("mic-2".into()),
            output_device: Some("spk-2".into()),
            camera_device: Some("cam-2".into()),
            input_mode: InputMode::PushToTalk,
            mic_quality: MicQuality::Music,
            noise_suppression: false,
            ..VoiceSettings::default()
        });
        assert_eq!(chosen.input_device.as_deref(), Some("mic-2"));
        assert_eq!(chosen.output_device.as_deref(), Some("spk-2"));
        assert_eq!(chosen.camera_device.as_deref(), Some("cam-2"));
        assert!(chosen.ptt_mode);
        assert_eq!(chosen.preset, MicPreset::Music);
        assert!(!chosen.processing.noise_suppression);
        // High-pass stays as the engine's default has it.
        assert_eq!(
            chosen.processing.high_pass_filter,
            semaphore_media_livekit::audio::apm::AudioProcessing::default().high_pass_filter
        );
    }
}

#[cfg(test)]
mod device_label_tests {
    use super::device_label;

    #[test]
    fn a_device_is_logged_by_a_short_hash_never_its_id() {
        let id = "alsa_input.usb-Blue_Microphones_Yeti_Stereo_Microphone_REV8-00.analog-stereo";
        let label = device_label(Some(id));
        assert!(label.starts_with('#') && label.len() == 9, "{label}");
        assert!(!label.contains("Yeti"));
        assert_eq!(
            device_label(Some(id)),
            label,
            "the same device, the same label"
        );
        assert_ne!(device_label(Some("another")), label);
        assert_eq!(device_label(None), "system-default");
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    use semaphore_core::platform::{CoreEvent, EventSink, SecretStore};
    use semaphore_media_livekit::EngineOptions;
    use semaphore_net::{ClientInfo, ServerAt, Shared, open_server};

    struct NoSecrets;

    impl SecretStore for NoSecrets {
        fn load(&self, _key: String) -> Result<Option<String>, CoreError> {
            Ok(None)
        }
        fn save(&self, _key: String, _value: String) -> Result<(), CoreError> {
            Ok(())
        }
        fn delete(&self, _key: String) -> Result<(), CoreError> {
            Ok(())
        }
    }

    struct FixedClock;

    impl semaphore_core::platform::Clock for FixedClock {
        fn now_ms(&self) -> u64 {
            1
        }
    }

    struct NoEvents;

    impl EventSink for NoEvents {
        fn on_event(&self, _event: CoreEvent) {}
    }

    fn freed(what: impl Fn() -> bool) -> bool {
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while !what() && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        what()
    }

    #[test]
    fn what_wire_starts_keeps_neither_a_closed_core_nor_the_slot() {
        semaphore_net::install_crypto_provider();
        let runtime = crate::runtime::net_runtime();
        let engine = Arc::new(LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(semaphore_media_livekit::audio::virtual_io::VirtualIo::new()),
            openh264_from_env: false,
            ..EngineOptions::default()
        }));
        let slot = CallSlot::new(engine.clone());
        let handle = slot.handle();
        let shared = Shared::new(
            runtime.handle().clone(),
            Arc::new(FixedClock),
            Arc::new(NoSecrets),
            ClientInfo::desktop(),
            "0".into(),
            None,
        );
        let sink = Arc::new(NoEvents);
        let core_alive = Arc::downgrade(&sink);
        let stack = open_server(
            &shared,
            ServerAt::Movable { last_server: None },
            sink,
            Some(handle.clone()),
        )
        .expect("a movable stack always opens");
        handle.attach(stack.core());
        drop(handle);
        let frames = wire(
            &engine,
            &slot,
            &runtime,
            Duration::from_millis(1),
            Arc::default(),
        );

        stack.close();
        drop(stack);
        assert!(
            freed(|| core_alive.strong_count() == 0),
            "something keeps the closed core"
        );
        let slot_alive = Arc::downgrade(&slot);
        drop(slot);
        assert!(
            freed(|| slot_alive.strong_count() == 0),
            "something keeps the slot"
        );
        drop(frames);
    }
}

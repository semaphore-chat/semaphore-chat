//! LiveKit behind core's `MediaEngine`. No LiveKit type crosses this crate's public API, so core
//! and the UI stay free of the SDK and a mobile build can bring its own.

pub mod audio;
mod camera_test;
mod diagnostics;
pub mod encoder_log;
mod engine;
mod input_test;
pub mod openh264;
#[cfg(target_os = "linux")]
pub mod pipewire_stubs;
mod replay;
pub mod soundboard;
pub mod testing;
mod video;

pub use camera_test::CameraTest;
pub use engine::{
    ConnectionQualityView, EngineChoices, EngineOptions, LiveKitEngine, MediaSnapshot, MicPreset,
    RejoinPolicy, ReplayKeep, ReplayOptions, ReplayRecorded, ReplaySnapshot, ReplayStatus,
    ShareLayerStats, ShareSendStats, TestHold, TestPoint, TokenSource,
};
pub use input_test::InputTest;
pub use replay::ReplayState;
pub use video::encoder_choice::{EncoderOption, Selection};
pub use video::local::{
    Capturing, Ended, NoVideoSources, OnEnded, OnFrame, SourceFrame, VideoCaptureSource,
    VideoSources,
};
pub use video::platform::{DesktopScreenCapture, PlatformVideoSources};
pub use video::publish;
pub use video::{TrackVideoStats, VideoDemand, layer_for};

/// Every H.264 encoder this machine has, for the Video encoder setting. Nothing is activated.
pub fn video_encoder_options() -> Vec<EncoderOption> {
    video::encoder_choice::options()
}

use semaphore_core::CoreError;
use semaphore_core::platform::MediaEngine as _;

/// Joins a room and leaves it, blocking until done. Used by the app's `--probe-media` mode.
pub fn probe_connection(url: String, token: String) -> Result<(), CoreError> {
    let runtime = tokio::runtime::Runtime::new().map_err(|error| CoreError::Failed {
        message: error.to_string(),
    })?;
    runtime.block_on(async {
        let engine = LiveKitEngine::new(EngineOptions {
            // A probe proves signalling and ICE. It must not open the mic on the machine it runs on.
            audio_io: std::sync::Arc::new(audio::virtual_io::VirtualIo::new()),
            ..EngineOptions::default()
        });
        engine.connect(url, token, 1).await?;
        engine.disconnect().await;
        Ok(())
    })
}

/// One NV12 frame, borrowed from the caller. The media crate converts LiveKit's I420 to this off
/// the UI thread.
pub struct VideoFrameRef<'a> {
    pub width: u32,
    pub height: u32,
    pub y: &'a [u8],
    pub y_stride: u32,
    pub uv: &'a [u8],
    pub uv_stride: u32,
}

/// Where a tile shows a track: its size in physical pixels, and whether it is the main view (a
/// screen share shown large; a camera is never `focused`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownAt {
    pub width_px: u32,
    pub height_px: u32,
    pub focused: bool,
}

/// Where decoded video goes, called from a media thread. This crate can't see GPUI, so the app
/// implements it: over `VideoUploader` where the renderer has one, otherwise as an RGBA image.
/// Core never sees frames, so a mobile build can render with its own LiveKit SDK.
pub trait VideoSink: Send + Sync {
    fn on_frame(&self, track_sid: &str, frame: &VideoFrameRef<'_>);
    fn on_track_ended(&self, track_sid: &str);
    /// Whether anything shows `track_sid` now. Our own preview is skipped, before it's scaled,
    /// while this is false; frames we receive come only for demanded tracks anyway.
    fn wants(&self, _track_sid: &str) -> bool {
        true
    }
    /// Where `track_sid` is shown now; `None` when unknown.
    fn shown_at(&self, _track_sid: &str) -> Option<ShownAt> {
        None
    }
}

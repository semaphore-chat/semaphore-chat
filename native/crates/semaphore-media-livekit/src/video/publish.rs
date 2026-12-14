//! What our camera and screen share publish: the web client's numbers, ported from
//! `frontend/src/utils/screenShareQuality.ts` and `voiceActions.ts` (`toggleCameraUnified`), with
//! the vectors of `screenShareQuality.test.ts`. Pure: nothing here touches a room.
//!
//! - **Screen share:** H.264 with a VP8 backup codec where this computer can encode H.264 (the
//!   web's choice, and what the server's replay can copy without an encode), VP8 alone where it
//!   can't; rid simulcast either way. The top layer is the capture size at the chosen frame rate
//!   with a bitrate sized for both; the lower layers stay cheap, so a weak viewer gets a lower
//!   layer rather than a stall (the SFU forwards, it doesn't transcode).
//! - **Camera:** 1280x720 at 30 fps, VP8 simulcast, with livekit-client's 720p encodings (1.7 Mbps
//!   on top, 180p and 360p below).
//!
//! **Not carried over:** the web gives the screen share's top encoding `priority: 'high'`, so it
//! wins over camera video on a congested uplink. The Rust SDK's `VideoEncoding` has no priority
//! field (`RtpEncodingParameters` has one, but `TrackPublishOptions` never sets it), so here the
//! two compete evenly.

use livekit::options::{
    BackupCodecPolicy, DegradationPreference, TrackPublishOptions, VideoCodec, VideoEncoding,
    VideoPreset,
};
use livekit::track::TrackSource;
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use semaphore_core::model::{ShareVideoCodec, ShareVp8Reason};

/// Frame rates a screen share can be captured at.
pub const SCREEN_SHARE_FPS_OPTIONS: [u32; 3] = [15, 30, 60];
const DEFAULT_FPS: u32 = 30;
/// Floor for any layer: below this VP8 falls apart at any resolution.
const MIN_LAYER_BITRATE: u64 = 150_000;

/// The cap on the publisher connection's bandwidth estimator (`RoomOptions::
/// publisher_max_bitrate_bps`, a patch of ours to the vendored SDK). Far above what any share or
/// camera publishes (a 4K60 share's top layer is 25.5 Mbps), so it never limits a sender. What it
/// changes: without any maximum, libwebrtc never probes above 5 Mbps, so a high-resolution share
/// whose encoders sent less than their targets kept an estimate of about 1.5x what it sent and
/// its top layer stayed near 2 Mbps (#1156). With it, probes reach up to twice what the published
/// encodings may send (libwebrtc caps them there itself).
pub const PUBLISHER_MAX_BITRATE_BPS: u64 = 100_000_000;
/// Ceiling for the top layer (an 8K60 "native" capture would compute more).
const MAX_TOP_BITRATE: u64 = 50_000_000;

/// What the camera is opened at, as the web asks `getUserMedia` for.
pub const CAMERA_CAPTURE_WIDTH: u32 = 1280;
pub const CAMERA_CAPTURE_HEIGHT: u32 = 720;
pub const CAMERA_CAPTURE_FPS: u32 = 30;

/// The screen share's resolution setting, core's: the web's `ResolutionPreset`.
pub use semaphore_core::model::ShareResolution;

/// The box a resolution setting scales the capture to fit, or `None` for the source's size.
pub fn bounds(resolution: ShareResolution) -> Option<(u32, u32)> {
    match resolution {
        ShareResolution::Native => None,
        ShareResolution::P2160 => Some((3840, 2160)),
        ShareResolution::P1440 => Some((2560, 1440)),
        ShareResolution::P1080 => Some((1920, 1080)),
        ShareResolution::P720 => Some((1280, 720)),
        ShareResolution::P480 => Some((854, 480)),
    }
}

/// The size to send a `width` x `height` source at: scaled down to fit `resolution`'s box with its
/// aspect ratio kept, never up, and even, as I420 needs. A browser does the same with the web's
/// ideal width and height.
pub fn fit_capture(width: u32, height: u32, resolution: ShareResolution) -> (u32, u32) {
    let (width, height) = (width.max(2), height.max(2));
    let scale = match bounds(resolution) {
        Some((box_w, box_h)) => (box_w as f64 / width as f64)
            .min(box_h as f64 / height as f64)
            .min(1.0),
        None => 1.0,
    };
    (
        even((width as f64 * scale).round()),
        even((height as f64 * scale).round()),
    )
}

/// The ceiling for an H.264 screen share: level 5.2's Table A-1 limits, which cover 4K60 and
/// little more. An encoder can use a higher level (the previous fix lets it), but replay, browsers
/// and hardware decoders are not dependable above this, so a bigger share is scaled down instead.
pub const H264_MAX_LEVEL_IDC: u32 = 52;
/// Level 5.2's MaxFS, in macroblocks.
const LEVEL_52_MAX_FS: u64 = 36_864;
/// Level 5.2's MaxMBPS, in macroblocks per second.
const LEVEL_52_MAX_MBPS: u64 = 2_073_600;

/// Why a screen share's top layer was capped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopLayerCap {
    /// The encoder takes at most this many pixels across.
    EncoderWidth(u32),
    /// ...or down.
    EncoderHeight(u32),
    /// H.264 level 5.2's limits at this frame rate.
    Level { fps: u32 },
}

impl TopLayerCap {
    /// The log line's parenthesis: `encoder max 4096 wide`.
    pub fn reason(self) -> String {
        match self {
            Self::EncoderWidth(width) => format!("encoder max {width} wide"),
            Self::EncoderHeight(height) => format!("encoder max {height} high"),
            Self::Level { fps } => format!("H.264 level 5.2 at {fps} fps"),
        }
    }
}

/// A share's top layer after capping: smaller than what was asked for, aspect ratio kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CappedTopLayer {
    pub width: u32,
    pub height: u32,
    pub cap: TopLayerCap,
}

/// The largest `width` x `height` at `fps` an H.264 encoder that takes at most `max_width` x
/// `max_height` should be given, or `None` when the frame already fits. The aspect ratio is kept,
/// both sides are even (I420 needs it), and the frame stays within level 5.2 at `fps`. The cap is
/// applied where the share's size and layers are chosen, so libwebrtc never configures an encoder
/// with a frame it refuses, which would make the share fall back to VP8 (and cost replay).
pub fn cap_h264_top_layer(
    width: u32,
    height: u32,
    fps: u32,
    max_width: u32,
    max_height: u32,
) -> Option<CappedTopLayer> {
    let (width, height) = (width.max(2), height.max(2));
    if max_width < 2 || max_height < 2 {
        return None;
    }
    let fps = normalize_fps(fps);
    let mut scale = 1.0;
    let mut cap = None;
    // Each limit offers a scale; the tightest one wins, and names the cap.
    let mut narrow = |limit: f64, what: TopLayerCap| {
        if limit < scale {
            scale = limit;
            cap = Some(what);
        }
    };
    if width > max_width {
        narrow(
            max_width as f64 / width as f64,
            TopLayerCap::EncoderWidth(max_width),
        );
    }
    if height > max_height {
        narrow(
            max_height as f64 / height as f64,
            TopLayerCap::EncoderHeight(max_height),
        );
    }
    if !fits_level_52(width, height, fps) {
        // Macroblocks scale with area; start from the exact area ratio and shave until the
        // rounding (`ceil` per side) fits as well.
        let budget = level_52_budget(fps);
        let exact = (budget as f64 * 256.0 / (width as f64 * height as f64)).sqrt();
        narrow(exact, TopLayerCap::Level { fps });
    }
    let cap = cap?;
    let (mut scaled_width, mut scaled_height) = scale_even(width, height, scale);
    let mut guard = 0;
    while !fits_level_52(scaled_width, scaled_height, fps) && guard < 64 {
        scale *= 0.99;
        (scaled_width, scaled_height) = scale_even(width, height, scale);
        guard += 1;
    }
    ((scaled_width, scaled_height) != (width, height)).then_some(CappedTopLayer {
        width: scaled_width,
        height: scaled_height,
        cap,
    })
}

/// Level 5.2's macroblocks per frame at `fps`: its MaxFS, or what MaxMBPS allows per frame.
fn level_52_budget(fps: u32) -> u64 {
    LEVEL_52_MAX_FS.min(LEVEL_52_MAX_MBPS / u64::from(fps.max(1)))
}

/// Whether a `width` x `height` frame at `fps` stays within level 5.2's Table A-1 limits.
fn fits_level_52(width: u32, height: u32, fps: u32) -> bool {
    livekit::webrtc::native::h264_level::required_level_idc(
        width,
        height,
        fps,
        screen_share_bitrate(width, height, fps).min(u64::from(u32::MAX)) as u32,
    ) <= H264_MAX_LEVEL_IDC
}

/// `width` x `height` scaled by `scale`, each side rounded down to an even number (at least 2).
fn scale_even(width: u32, height: u32, scale: f64) -> (u32, u32) {
    (
        even((width as f64 * scale).floor()),
        even((height as f64 * scale).floor()),
    )
}

/// Bitrate for a VP8 stream of `width` x `height` at `fps`: 7.65 x (pixels per second)^0.75,
/// rounded to 100 kbps, between 150 kbps and 50 Mbps. 1080p30 is about 5.4 Mbps, 1080p60 9 Mbps,
/// 1440p60 13.9 Mbps, 4K60 25.5 Mbps. These are ceilings: the encoder uses less on static content
/// and the congestion controller lowers them on a weak uplink.
pub fn screen_share_bitrate(width: u32, height: u32, fps: u32) -> u64 {
    let pixels_per_second = width.max(1) as f64 * height.max(1) as f64 * fps.max(1) as f64;
    let raw = 7.65 * pixels_per_second.powf(0.75);
    let rounded = (raw / 100_000.0).round() as u64 * 100_000;
    rounded.clamp(MIN_LAYER_BITRATE, MAX_TOP_BITRATE)
}

/// A stored or picked frame rate, with 0 (unset) meaning the default, 30.
pub fn normalize_fps(fps: u32) -> u32 {
    if fps == 0 { DEFAULT_FPS } else { fps }
}

fn even(n: f64) -> u32 {
    ((n / 2.0).floor() as u32 * 2).max(2)
}

/// What the encoder gives up first when CPU or bandwidth runs short: resolution, never frame rate,
/// at every frame rate (the web's `SCREEN_SHARE_DEGRADATION_PREFERENCE`). Screen content is text and
/// UI, which has to stay readable even when a share has to drop frames.
pub fn degradation_preference() -> DegradationPreference {
    DegradationPreference::MaintainResolution
}

/// What a screen share can encode on this machine, at the moment its peer connection was made and
/// now. Pure inputs, so the rule can be tested without a room or a loaded library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareCodecInputs {
    /// A hardware or OS encoder of our own (`openh264::own_encoder`).
    pub own_encoder: bool,
    /// The app's OpenH264 setting (`VoiceSettings.openh264`).
    pub setting_on: bool,
    /// Cisco's OpenH264 is loaded in this process.
    pub openh264_loaded: bool,
    /// H.264 was in libwebrtc's encoder list when this call's peer connection was created. That
    /// list is read once per connection, so a library that loads later can't help this call.
    pub pc_had_h264: bool,
    /// H.264 is in the encoder list now (after the VA-API probe).
    pub h264_now: bool,
}

/// The screen share's codec choice and, for VP8, why H.264 wasn't used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareCodecChoice {
    pub codec: ShareVideoCodec,
    pub vp8_reason: Option<ShareVp8Reason>,
}

/// Picks the screen share's codec: H.264 with a VP8 backup only when this connection can offer it
/// and something on this machine can encode it; VP8 alone otherwise, with the reason the capture
/// dialog shows. The web, Electron and Android publish H.264 because the server's replay can copy
/// it without an encode; VP8 shares can't be replayed that way.
pub fn screen_share_codec(inputs: ShareCodecInputs) -> ShareCodecChoice {
    let h264 = inputs.pc_had_h264
        && inputs.h264_now
        && (inputs.own_encoder || (inputs.setting_on && inputs.openh264_loaded));
    if h264 {
        return ShareCodecChoice {
            codec: ShareVideoCodec::H264,
            vp8_reason: None,
        };
    }
    let vp8_reason = if !inputs.own_encoder && !inputs.setting_on {
        ShareVp8Reason::SettingOff
    } else if !inputs.own_encoder && !inputs.openh264_loaded {
        ShareVp8Reason::OpenH264Unavailable
    } else if !inputs.pc_had_h264 && inputs.h264_now {
        ShareVp8Reason::NextCall
    } else {
        // No encoder at all, or one that was there at connect and is gone now: both leave nothing
        // this call can encode H.264 with.
        ShareVp8Reason::NoEncoder
    };
    ShareCodecChoice {
        codec: ShareVideoCodec::Vp8,
        vp8_reason: Some(vp8_reason),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layer {
    pub width: u32,
    pub height: u32,
    pub max_bitrate: u64,
    pub max_framerate: u32,
}

/// A screen share's encodings: `computeScreenSharePublishOptions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenSharePublish {
    /// The capture size at the chosen frame rate.
    pub top: Layer,
    /// Low to high: quarter size at up to 15 fps and half size at up to 30, or only the half-size
    /// one below 960 px on the long side, so the second layer is useful rather than tiny.
    pub lower: Vec<Layer>,
    pub degradation: DegradationPreference,
}

impl ScreenSharePublish {
    /// For a capture of `width` x `height` sent at `fps`. 4K60 gives 2160p60, 1080p30 and 540p15;
    /// 1080p60 gives 1080p60, 540p30 and 270p15.
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        let top_fps = normalize_fps(fps);
        let (w, h) = (width.max(2), height.max(2));
        let layer = |divisor: u32, layer_fps: u32| {
            let lw = even(w as f64 / divisor as f64);
            let lh = even(h as f64 / divisor as f64);
            Layer {
                width: lw,
                height: lh,
                max_bitrate: screen_share_bitrate(lw, lh, layer_fps),
                max_framerate: layer_fps,
            }
        };
        let mid = layer(2, top_fps.min(30));
        let low = layer(4, top_fps.min(15));
        Self {
            top: Layer {
                width: w,
                height: h,
                max_bitrate: screen_share_bitrate(w, h, top_fps),
                max_framerate: top_fps,
            },
            lower: if w.max(h) >= 960 {
                vec![low, mid]
            } else {
                vec![mid]
            },
            degradation: degradation_preference(),
        }
    }

    /// The share's options for `codec`, with the automatic encoder order.
    pub fn track_publish_options(&self, codec: ShareVideoCodec) -> TrackPublishOptions {
        self.track_publish_options_for(codec, VideoEncoderBackend::Auto)
    }

    /// The share's options for `codec`: H.264 carries a VP8 backup the SFU asks for when a viewer
    /// can't decode H.264 (`BackupCodecPolicy::Simulcast` keeps both flowing for whoever needs
    /// each); VP8 has no backup. Layers and bitrates are the same either way. `video_encoder` is
    /// the Video encoder setting: the backend this sender tries first, Automatic otherwise.
    pub fn track_publish_options_for(
        &self,
        codec: ShareVideoCodec,
        video_encoder: VideoEncoderBackend,
    ) -> TrackPublishOptions {
        let (video_codec, backup) = match codec {
            ShareVideoCodec::H264 => (
                VideoCodec::H264,
                Some((VideoCodec::VP8, BackupCodecPolicy::Simulcast)),
            ),
            ShareVideoCodec::Vp8 => (VideoCodec::VP8, None),
        };
        TrackPublishOptions {
            source: TrackSource::Screenshare,
            video_codec,
            video_encoder,
            backup_codec: backup.map(|(codec, _)| codec),
            backup_codec_policy: backup.map(|(_, policy)| policy).unwrap_or_default(),
            simulcast: true,
            video_encoding: Some(VideoEncoding {
                max_bitrate: self.top.max_bitrate,
                max_framerate: self.top.max_framerate as f64,
            }),
            simulcast_layers: Some(
                self.lower
                    .iter()
                    .map(|layer| {
                        VideoPreset::new(
                            layer.width,
                            layer.height,
                            layer.max_bitrate,
                            layer.max_framerate as f64,
                        )
                    })
                    .collect(),
            ),
            degradation_preference: Some(self.degradation),
            ..Default::default()
        }
    }
}

/// The camera's. The top encoding is given, not left to the SDK: for a 1280 px wide capture the Rust
/// SDK picks the preset above (1080p, 3 Mbps), where livekit-client picks 720p's 1.7 Mbps
/// (`compute_appropriate_encoding` breaks on `preset.width > size`, livekit-client on `>=`). The
/// lower layers are the SDK's defaults, which are livekit-client's.
pub fn camera_publish_options() -> TrackPublishOptions {
    TrackPublishOptions {
        source: TrackSource::Camera,
        video_codec: VideoCodec::VP8,
        simulcast: true,
        video_encoding: Some(livekit::options::video::H720.encoding),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use livekit::options::compute_video_encodings;

    fn bitrate(w: u32, h: u32, fps: u32) -> u64 {
        screen_share_bitrate(w, h, fps)
    }

    // `computeScreenShareBitrate`, as screenShareQuality.test.ts checks it.

    #[test]
    fn bitrate_is_monotonic_in_width_height_and_fps() {
        assert!(bitrate(2560, 1080, 30) > bitrate(1280, 1080, 30));
        assert!(bitrate(1920, 1440, 30) > bitrate(1920, 720, 30));
        assert!(bitrate(1920, 1080, 60) > bitrate(1920, 1080, 30));
        assert!(bitrate(1920, 1080, 30) > bitrate(1920, 1080, 15));
    }

    #[test]
    fn bitrate_lands_in_the_target_range_for_common_captures() {
        assert!((8_000_000..=10_000_000).contains(&bitrate(1920, 1080, 60)));
        assert!((12_000_000..=15_000_000).contains(&bitrate(2560, 1440, 60)));
        assert!((20_000_000..=26_000_000).contains(&bitrate(3840, 2160, 60)));
    }

    #[test]
    fn bitrate_1080p30_is_at_least_double_the_old_default() {
        assert!(bitrate(1920, 1080, 30) >= 5_000_000);
    }

    #[test]
    fn bitrate_has_a_floor_and_a_ceiling() {
        assert_eq!(bitrate(2, 2, 1), 150_000);
        assert_eq!(bitrate(7680, 4320, 120), 50_000_000);
    }

    #[test]
    fn bitrate_is_a_multiple_of_100_kbps() {
        for (w, h, f) in [
            (1920, 1080, 60),
            (1366, 768, 30),
            (853, 480, 15),
            (2560, 1440, 60),
        ] {
            assert_eq!(bitrate(w, h, f) % 100_000, 0);
        }
    }

    /// The figures in the formula's own comment, exactly.
    #[test]
    fn bitrate_matches_the_documented_figures() {
        assert_eq!(bitrate(1920, 1080, 30), 5_400_000);
        assert_eq!(bitrate(1920, 1080, 60), 9_000_000);
        assert_eq!(bitrate(2560, 1440, 60), 13_900_000);
        assert_eq!(bitrate(3840, 2160, 60), 25_500_000);
        assert_eq!(bitrate(1280, 720, 30), 2_900_000);
        assert_eq!(bitrate(960, 540, 15), 1_100_000);
    }

    // The H.264 top layer's cap.

    /// The machine's NVENC H.264 maximum, and the 4096x2304 the other encoders take.
    const NVENC_MAX: (u32, u32) = (4096, 4096);
    const OTHER_MAX: (u32, u32) = (4096, 2304);

    #[test]
    fn a_super_ultrawide_share_is_capped_to_the_encoders_width() {
        let capped = cap_h264_top_layer(5120, 1440, 60, NVENC_MAX.0, NVENC_MAX.1).unwrap();
        assert_eq!((capped.width, capped.height), (4096, 1152));
        assert_eq!(capped.cap, TopLayerCap::EncoderWidth(4096));
        assert_eq!(capped.cap.reason(), "encoder max 4096 wide");
    }

    #[test]
    fn shares_that_fit_level_5_2_are_left_alone() {
        // 3440x1440 is 215x90 macroblocks at 60 fps, within level 5.2's limits.
        assert_eq!(
            cap_h264_top_layer(3440, 1440, 60, NVENC_MAX.0, NVENC_MAX.1),
            None
        );
        // 4K60 is 240x135 at 60 fps: 1,944,000 macroblocks a second, inside 2,073,600.
        assert_eq!(
            cap_h264_top_layer(3840, 2160, 60, NVENC_MAX.0, NVENC_MAX.1),
            None
        );
        assert_eq!(
            cap_h264_top_layer(3840, 2160, 60, OTHER_MAX.0, OTHER_MAX.1),
            None
        );
    }

    #[test]
    fn an_8k_share_is_capped_and_stays_within_level_5_2() {
        let capped = cap_h264_top_layer(7680, 4320, 30, NVENC_MAX.0, NVENC_MAX.1).unwrap();
        assert_eq!((capped.width, capped.height), (4096, 2304));
        assert_eq!(capped.cap, TopLayerCap::EncoderWidth(4096));
        assert!(fits_level_52(capped.width, capped.height, 30));
        // 4096x2304 exactly is level 5.2's MaxFS (256x144 = 36,864), so at 60 fps it does not
        // fit: the level caps it instead, and the result is smaller and still even.
        let at_60 = cap_h264_top_layer(4096, 2304, 60, NVENC_MAX.0, NVENC_MAX.1).unwrap();
        assert_eq!(at_60.cap, TopLayerCap::Level { fps: 60 });
        assert!(at_60.width < 4096 && at_60.height < 2304);
        assert!(fits_level_52(at_60.width, at_60.height, 60));
        assert_eq!((at_60.width % 2, at_60.height % 2), (0, 0));
    }

    #[test]
    fn a_capped_share_keeps_its_aspect_ratio_and_even_sides() {
        // 5121x1441 is the 5120x1440 share one pixel bigger on each side.
        let capped = cap_h264_top_layer(5121, 1441, 60, NVENC_MAX.0, NVENC_MAX.1).unwrap();
        assert_eq!((capped.width, capped.height), (4096, 1152));
        // An odd capture that fits still sends even sides.
        let odd = cap_h264_top_layer(4097, 2049, 30, NVENC_MAX.0, NVENC_MAX.1).unwrap();
        assert_eq!((odd.width, odd.height), (4096, 2048));
        assert_eq!((odd.width % 2, odd.height % 2), (0, 0));
    }

    #[test]
    fn the_lower_layers_keep_their_ratios_to_a_capped_top() {
        let capped = cap_h264_top_layer(5120, 1440, 60, NVENC_MAX.0, NVENC_MAX.1).unwrap();
        let publish = ScreenSharePublish::new(capped.width, capped.height, 60);
        assert_eq!((publish.top.width, publish.top.height), (4096, 1152));
        // Half and quarter of the capped top, as ever.
        assert_eq!(
            publish
                .lower
                .iter()
                .map(|layer| (layer.width, layer.height))
                .collect::<Vec<_>>(),
            vec![(1024, 288), (2048, 576)]
        );
    }

    // `computeScreenSharePublishOptions`.

    #[test]
    fn builds_1080p60_options() {
        let o = ScreenSharePublish::new(1920, 1080, 60);
        assert_eq!(o.top.max_framerate, 60);
        assert_eq!(o.top.max_bitrate, bitrate(1920, 1080, 60));
        let [low, mid] = o.lower[..] else {
            panic!("two lower layers: {:?}", o.lower)
        };
        assert_eq!((mid.width, mid.height, mid.max_framerate), (960, 540, 30));
        assert_eq!((low.width, low.height, low.max_framerate), (480, 270, 15));
        assert_eq!(mid.max_bitrate, bitrate(960, 540, 30));
        assert_eq!(low.max_bitrate, bitrate(480, 270, 15));
        assert!(mid.max_bitrate < o.top.max_bitrate);
        assert!(low.max_bitrate < mid.max_bitrate);
        let options = o.track_publish_options(ShareVideoCodec::Vp8);
        assert!(options.simulcast);
        assert!(matches!(options.video_codec, VideoCodec::VP8));
        assert_eq!(options.source, TrackSource::Screenshare);
    }

    #[test]
    fn builds_4k60_layers() {
        let o = ScreenSharePublish::new(3840, 2160, 60);
        let [low, mid] = o.lower[..] else {
            panic!("two lower layers: {:?}", o.lower)
        };
        assert_eq!((low.width, low.height, low.max_framerate), (960, 540, 15));
        assert_eq!((mid.width, mid.height, mid.max_framerate), (1920, 1080, 30));
    }

    #[test]
    fn caps_layer_fps_at_the_top_fps() {
        let o = ScreenSharePublish::new(1280, 720, 15);
        assert_eq!(o.top.max_framerate, 15);
        for layer in &o.lower {
            assert_eq!(layer.max_framerate, 15);
        }
    }

    #[test]
    fn uses_a_single_half_size_lower_layer_for_small_captures() {
        let o = ScreenSharePublish::new(800, 600, 30);
        assert_eq!(o.lower.len(), 1);
        let mid = o.lower[0];
        assert_eq!((mid.width, mid.height, mid.max_framerate), (400, 300, 30));
    }

    #[test]
    fn keeps_layer_dimensions_even() {
        let o = ScreenSharePublish::new(1366, 769, 60);
        for layer in &o.lower {
            assert_eq!(layer.width % 2, 0);
            assert_eq!(layer.height % 2, 0);
        }
    }

    #[test]
    fn keeps_resolution_at_every_frame_rate() {
        for fps in [15, 30, 60] {
            let publish = ScreenSharePublish::new(1920, 1080, fps);
            assert_eq!(
                publish.degradation,
                DegradationPreference::MaintainResolution
            );
            assert_eq!(
                publish
                    .track_publish_options(ShareVideoCodec::Vp8)
                    .degradation_preference,
                Some(DegradationPreference::MaintainResolution)
            );
        }
    }

    #[test]
    fn h264_options_carry_the_vp8_backup_and_vp8_options_have_none() {
        let publish = ScreenSharePublish::new(1920, 1080, 60);
        let h264 = publish.track_publish_options(ShareVideoCodec::H264);
        assert_eq!(h264.video_codec, VideoCodec::H264);
        assert_eq!(h264.backup_codec, Some(VideoCodec::VP8));
        assert_eq!(h264.backup_codec_policy, BackupCodecPolicy::Simulcast);

        let vp8 = publish.track_publish_options(ShareVideoCodec::Vp8);
        assert_eq!(vp8.video_codec, VideoCodec::VP8);
        assert_eq!(vp8.backup_codec, None);
        assert_eq!(vp8.backup_codec_policy, BackupCodecPolicy::default());

        // The Video encoder setting rides on the sender, Automatic by default.
        assert_eq!(h264.video_encoder, VideoEncoderBackend::Auto);
        assert_eq!(
            publish
                .track_publish_options_for(ShareVideoCodec::H264, VideoEncoderBackend::Nvenc)
                .video_encoder,
            VideoEncoderBackend::Nvenc
        );
    }

    #[test]
    fn both_codecs_use_the_same_layers_and_bitrates() {
        let publish = ScreenSharePublish::new(2560, 1440, 30);
        let h264 = publish.track_publish_options(ShareVideoCodec::H264);
        let vp8 = publish.track_publish_options(ShareVideoCodec::Vp8);
        assert_eq!(h264.simulcast, vp8.simulcast);
        let (h, v) = (
            h264.video_encoding.as_ref().expect("top encoding"),
            vp8.video_encoding.as_ref().expect("top encoding"),
        );
        assert_eq!(
            (h.max_bitrate, h.max_framerate),
            (v.max_bitrate, v.max_framerate)
        );
        let encodings = |options| {
            compute_video_encodings(2560, 1440, options)
                .into_iter()
                .map(|encoding| {
                    (
                        encoding.rid,
                        encoding.max_bitrate,
                        encoding.max_framerate,
                        encoding.scale_resolution_down_by,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(encodings(&h264), encodings(&vp8));
    }

    // The codec decision: one case per reason.

    fn choice(
        own_encoder: bool,
        setting_on: bool,
        openh264_loaded: bool,
        pc_had_h264: bool,
        h264_now: bool,
    ) -> ShareCodecChoice {
        screen_share_codec(ShareCodecInputs {
            own_encoder,
            setting_on,
            openh264_loaded,
            pc_had_h264,
            h264_now,
        })
    }

    #[test]
    fn an_own_encoder_sends_h264_even_with_the_setting_off() {
        assert_eq!(
            choice(true, false, false, true, true),
            ShareCodecChoice {
                codec: ShareVideoCodec::H264,
                vp8_reason: None,
            }
        );
    }

    #[test]
    fn openh264_sends_h264_when_the_setting_is_on_and_it_is_loaded() {
        assert_eq!(
            choice(false, true, true, true, true).codec,
            ShareVideoCodec::H264
        );
    }

    #[test]
    fn a_library_left_loaded_with_the_setting_off_is_not_used() {
        assert_eq!(
            choice(false, false, true, true, true),
            ShareCodecChoice {
                codec: ShareVideoCodec::Vp8,
                vp8_reason: Some(ShareVp8Reason::SettingOff),
            }
        );
    }

    #[test]
    fn a_needed_library_that_is_not_loaded_sends_vp8() {
        assert_eq!(
            choice(false, true, false, true, true).vp8_reason,
            Some(ShareVp8Reason::OpenH264Unavailable)
        );
    }

    #[test]
    fn h264_that_arrived_after_connect_waits_for_the_next_call() {
        assert_eq!(
            choice(false, true, true, false, true),
            ShareCodecChoice {
                codec: ShareVideoCodec::Vp8,
                vp8_reason: Some(ShareVp8Reason::NextCall),
            }
        );
    }

    #[test]
    fn no_h264_encoder_now_sends_vp8() {
        assert_eq!(
            choice(false, true, true, true, false).vp8_reason,
            Some(ShareVp8Reason::NoEncoder)
        );
        assert!(matches!(
            degradation_preference(),
            DegradationPreference::MaintainResolution
        ));
    }

    /// The TS test feeds 0, NaN and undefined; a `u32` can only be 0.
    #[test]
    fn normalizes_an_unset_fps_to_30() {
        assert_eq!(ScreenSharePublish::new(1920, 1080, 0).top.max_framerate, 30);
    }

    // What the SDK builds from them: the same rid layers livekit-client builds.

    #[test]
    fn the_sdk_sends_our_three_screen_layers() {
        let o = ScreenSharePublish::new(1920, 1080, 60);
        let encodings =
            compute_video_encodings(1920, 1080, &o.track_publish_options(ShareVideoCodec::Vp8));
        let got: Vec<_> = encodings
            .iter()
            .map(|e| {
                (
                    e.rid.as_str(),
                    e.max_bitrate.unwrap_or_default(),
                    e.max_framerate.unwrap_or_default(),
                    e.scale_resolution_down_by.unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("f", 9_000_000, 60.0, 1.0),
                ("h", bitrate(960, 540, 30), 30.0, 2.0),
                ("q", 400_000, 15.0, 4.0),
            ]
        );
    }

    #[test]
    fn the_sdk_sends_two_screen_layers_below_960px() {
        let o = ScreenSharePublish::new(800, 600, 30);
        let encodings =
            compute_video_encodings(800, 600, &o.track_publish_options(ShareVideoCodec::Vp8));
        let got: Vec<_> = encodings
            .iter()
            .map(|e| {
                (
                    e.rid.as_str(),
                    e.max_bitrate.unwrap_or_default(),
                    e.scale_resolution_down_by.unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(got, [("h", 1_800_000, 1.0), ("q", 600_000, 2.0)]);
    }

    /// livekit-client's `VideoPresets.h720` on top, `h180` and `h360` below.
    #[test]
    fn the_camera_gets_livekit_clients_720p_encodings() {
        let options = camera_publish_options();
        let encodings =
            compute_video_encodings(CAMERA_CAPTURE_WIDTH, CAMERA_CAPTURE_HEIGHT, &options);
        let got: Vec<_> = encodings
            .iter()
            .map(|e| {
                (
                    e.max_bitrate.unwrap_or_default(),
                    e.max_framerate.unwrap_or_default(),
                    e.scale_resolution_down_by.unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (1_700_000, 30.0, 1.0),
                (450_000, 20.0, 2.0),
                (160_000, 15.0, 4.0)
            ]
        );
        assert_eq!(options.source, TrackSource::Camera);
    }

    // Fitting the capture into the resolution setting.

    #[test]
    fn fits_a_capture_into_its_box_keeping_the_aspect_ratio() {
        assert_eq!(
            fit_capture(3840, 2160, ShareResolution::P1080),
            (1920, 1080)
        );
        assert_eq!(
            fit_capture(2560, 1600, ShareResolution::P1080),
            (1728, 1080)
        );
        assert_eq!(fit_capture(3440, 1440, ShareResolution::P1080), (1920, 804));
        assert_eq!(fit_capture(1920, 1080, ShareResolution::P480), (852, 480));
    }

    #[test]
    fn never_upscales_and_native_keeps_the_size_even() {
        assert_eq!(fit_capture(1280, 720, ShareResolution::P2160), (1280, 720));
        assert_eq!(fit_capture(801, 599, ShareResolution::Native), (800, 598));
        assert_eq!(fit_capture(0, 0, ShareResolution::Native), (2, 2));
    }
}

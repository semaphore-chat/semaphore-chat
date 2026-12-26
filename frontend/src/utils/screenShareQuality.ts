/**
 * Screen share capture and publish quality.
 *
 * Why this exists: livekit-client's `publishDefaults.screenShareEncoding` is
 * `ScreenSharePresets.h1080fps15` (2.5 Mbps, 15 fps). Every screen share that
 * doesn't pass its own encoding gets that, whatever resolution and frame rate
 * the user picked, so "1080p60" (or 4K60) went out at 15 fps and 2.5 Mbps.
 * Here the encoding follows the capture: the top simulcast layer carries the
 * chosen frame rate and a bitrate sized for resolution x fps.
 *
 * Only the top layer is uncapped. Lower simulcast layers stay cheap so that
 * viewers on weak connections (and small tiles, via adaptiveStream) get a
 * lower layer instead of stalling: the SFU forwards, it doesn't transcode.
 *
 * Codec: H.264 with rid simulcast, VP8 as the backup codec. A replay clip of
 * an H.264 share is the recorded packets copied into an MP4, with no encode on
 * the server, and H.264 plays everywhere a clip is posted. H.264 is a
 * non-SVC codec in livekit-client 2.22.3, so it keeps the same three rid
 * layers VP8 had (VP9/AV1 would publish a screen share as one L1T3 layer).
 * Browsers send Constrained Baseline: the hardware encoder where there is one,
 * else OpenH264 (built into Chromium; a plugin Firefox downloads).
 * A browser that can't encode H.264 (Firefox without its OpenH264 plugin)
 * publishes VP8 as before; see canEncodeH264().
 *
 * Viewers that can't decode H.264 (old clients) get the VP8 backup: the SFU
 * asks the sharer for a VP8 copy only while such a viewer subscribes. The
 * backup policy is "simulcast", so the H.264 stream keeps going to everyone
 * else (and to the replay recorder) meanwhile; LiveKit's default policy
 * would switch every viewer to VP8 instead. The VP8 backup is a single layer.
 * See the docs (docs-site/docs/architecture/voice-video-quality.md).
 *
 * Pure functions, no livekit-client runtime import: the livekit chunk stays
 * lazy (bundle budget). Presets are plain `{ width, height, encoding }`
 * objects, the shape livekit-client reads from `VideoPreset`.
 */

export interface ScreenShareQualitySettings {
  resolution: string;
  fps: number;
}

export interface ScreenShareEncodingSpec {
  maxBitrate: number;
  maxFramerate: number;
  priority?: 'very-low' | 'low' | 'medium' | 'high';
}

export interface ScreenSharePresetSpec {
  width: number;
  height: number;
  encoding: ScreenShareEncodingSpec;
}

export interface ScreenSharePublishSpec {
  /** Top layer: the user's resolution and frame rate, generous bitrate. */
  screenShareEncoding: ScreenShareEncodingSpec;
  /** Lower simulcast layers, low to high. */
  screenShareSimulcastLayers: ScreenSharePresetSpec[];
  /** False below SIMULCAST_MIN_LONG_SIDE: one stream, no lower layers. */
  simulcast: boolean;
  videoCodec: ScreenShareVideoCodec;
  /** VP8 for viewers that can't decode H.264; absent when the share is VP8. */
  backupCodec?: { codec: 'vp8' };
  /** livekit-client's `BackupCodecPolicy.SIMULCAST`, with the backup codec. */
  backupCodecPolicy?: typeof BACKUP_CODEC_POLICY_SIMULCAST;
  degradationPreference: RTCDegradationPreference;
}

export type ScreenShareVideoCodec = 'h264' | 'vp8';

/**
 * livekit-client's `BackupCodecPolicy.SIMULCAST` (a numeric enum; not imported
 * here to keep this module free of livekit-client at runtime): the sharer
 * sends the primary codec and, while someone needs it, the backup codec, both
 * at once. The default (PREFER_REGRESSION) would move every viewer, and the
 * replay recorder, to the backup codec as soon as one viewer needs it.
 */
export const BACKUP_CODEC_POLICY_SIMULCAST = 1;

/**
 * Whether this browser can encode H.264 for WebRTC. livekit-client doesn't
 * check before publishing, so a share asks for H.264 only when the sender
 * capabilities list it (Firefox lists it once its OpenH264 plugin is in).
 */
export function canEncodeH264(): boolean {
  try {
    const caps = globalThis.RTCRtpSender?.getCapabilities?.('video');
    return !!caps?.codecs.some((c) => c.mimeType.toLowerCase() === 'video/h264');
  } catch {
    return false;
  }
}

/** Frame rates the app accepts for screen capture. */
export const SCREEN_SHARE_FPS_OPTIONS = [15, 30, 60] as const;

const DEFAULT_FPS = 30;
/**
 * Captures with a shorter long side are published without simulcast. From
 * here up livekit-client publishes three layers; below it two (or, under
 * 480 px, one): `computeVideoEncodings()` in
 * livekit-client 2.22.3 src/room/participant/publishUtils.ts:226-232. With
 * exactly two layers LiveKit never asks the sharer for the VP8 backup, so a
 * viewer without H.264 sees nothing (livekit/livekit#5340, #1537).
 */
const SIMULCAST_MIN_LONG_SIDE = 960;
/** Floor for any layer: below this the picture falls apart at any resolution. */
const MIN_LAYER_BITRATE = 150_000;
/** Ceiling for the top layer (an 8K60 "native" capture would compute more). */
const MAX_TOP_BITRATE = 50_000_000;

/**
 * Bitrate for a screen-share stream of `width` x `height` at `fps` (sized for
 * VP8; H.264 Constrained Baseline, which WebRTC sends, needs about the same).
 *
 * bitrate = 7.65 * (pixels per second)^0.75, rounded to 100 kbps.
 *
 * Bits needed grow sublinearly with pixel rate (more pixels and more frames
 * mean more redundancy between neighbours and frames), and the 0.75 power
 * with this constant lands on generous, Nitro-beating targets:
 *   1080p30 ~5.4 Mbps (LiveKit's own h1080fps30 is 5 Mbps)
 *   1080p60 ~9 Mbps     1440p60 ~13.9 Mbps     4K60 ~25.5 Mbps
 *   720p30 ~2.9 Mbps    540p15 ~1.1 Mbps
 * These are ceilings (maxBitrate); the encoder uses less on static content
 * and the congestion controller lowers them on a weak uplink.
 */
export function computeScreenShareBitrate(width: number, height: number, fps: number): number {
  const pixelsPerSecond = Math.max(1, width) * Math.max(1, height) * Math.max(1, fps);
  const raw = 7.65 * Math.pow(pixelsPerSecond, 0.75);
  const rounded = Math.round(raw / 100_000) * 100_000;
  return Math.min(MAX_TOP_BITRATE, Math.max(MIN_LAYER_BITRATE, rounded));
}

/** Normalises a stored/picked fps to a positive integer (default 30). */
export function normalizeScreenShareFps(fps: unknown): number {
  return typeof fps === 'number' && Number.isFinite(fps) && fps > 0 ? Math.round(fps) : DEFAULT_FPS;
}

function even(n: number): number {
  return Math.max(2, Math.floor(n / 2) * 2);
}

/**
 * Publish options for a captured screen share of `width` x `height`, captured
 * at the user's chosen `fps`, in `codec` (H.264 unless the browser can't
 * encode it, see canEncodeH264()).
 *
 * Layers (rid q / h / f, what livekit-client builds from these):
 *   f: full capture size, chosen fps, computeScreenShareBitrate()
 *   h: half size, min(fps, 30)
 *   q: quarter size, min(fps, 15)
 * e.g. 4K60 -> 2160p60 / 1080p30 / 540p15, 1080p60 -> 1080p60 / 540p30 / 270p15.
 * Below 960 px on the long side there is no simulcast and no lower layer, see
 * SIMULCAST_MIN_LONG_SIDE. The choice is made once, from the size at publish
 * time: a window resized later keeps it. One that grows past 960 px stays a
 * single stream; one that shrinks below it keeps its three layers until a
 * full reconnect republishes it, with `simulcast: true` and two layers, so
 * the backup is missing again until the user shares anew.
 *
 * Upload cost is the sum of the layers (4K60 ~ 25.5 + 5.4 + 1.1 Mbps), but
 * with dynacast on the publisher only encodes layers someone is watching.
 */
export function computeScreenSharePublishOptions(
  width: number,
  height: number,
  fps: number,
  codec: ScreenShareVideoCodec = 'h264',
): ScreenSharePublishSpec {
  const topFps = normalizeScreenShareFps(fps);
  const w = Math.max(2, Math.round(width));
  const h = Math.max(2, Math.round(height));

  const layer = (divisor: number, layerFps: number): ScreenSharePresetSpec => {
    const lw = even(w / divisor);
    const lh = even(h / divisor);
    return {
      width: lw,
      height: lh,
      encoding: {
        maxBitrate: computeScreenShareBitrate(lw, lh, layerFps),
        maxFramerate: layerFps,
      },
    };
  };

  const mid = layer(2, Math.min(topFps, 30));
  const low = layer(4, Math.min(topFps, 15));
  const simulcast = Math.max(w, h) >= SIMULCAST_MIN_LONG_SIDE;

  return {
    screenShareEncoding: {
      maxBitrate: computeScreenShareBitrate(w, h, topFps),
      maxFramerate: topFps,
      // Screen share wins over camera video when the uplink is congested.
      priority: 'high',
    },
    screenShareSimulcastLayers: simulcast ? [low, mid] : [],
    simulcast,
    videoCodec: codec,
    ...(codec === 'h264' && {
      backupCodec: { codec: 'vp8' as const },
      backupCodecPolicy: BACKUP_CODEC_POLICY_SIMULCAST,
    }),
    degradationPreference: SCREEN_SHARE_DEGRADATION_PREFERENCE,
  };
}

/**
 * The most a share of this size uploads, in whole Mbps: the sum of every layer's ceiling, from the same publish
 * options the share uses. Audio is left out (0.13 Mbps), and so is the VP8 copy sent only while a viewer needs it.
 */
export function screenShareUploadMbps(width: number, height: number, fps: number): number {
  const spec = computeScreenSharePublishOptions(width, height, fps);
  const bits = spec.screenShareSimulcastLayers.reduce(
    (sum, layer) => sum + layer.encoding.maxBitrate,
    spec.screenShareEncoding.maxBitrate,
  );
  return Math.max(1, Math.round(bits / 1_000_000));
}

/**
 * Content hint for the capture track.
 *
 * 30 fps and up is a request for smooth motion (games, video): 'motion' also
 * keeps Chromium off its screencast encoder path, which favours sharpness over
 * frame rate and limits screen-content simulcast. 15 fps is a request for
 * sharp, mostly static content (code, documents): 'detail'.
 */
export function getScreenShareContentHint(fps: number): 'motion' | 'detail' {
  return normalizeScreenShareFps(fps) >= 30 ? 'motion' : 'detail';
}

/**
 * What the encoder gives up first when CPU or bandwidth runs short: frame
 * rate, never resolution, at every frame rate. Each resolution step would be a
 * new H.264 SPS in the recording, and a replay clip that crosses one plays
 * less reliably in some players; text also stays readable. (Before H.264,
 * 30 and 60 fps shares used 'balanced'.)
 */
export const SCREEN_SHARE_DEGRADATION_PREFERENCE: RTCDegradationPreference = 'maintain-resolution';

/**
 * Publish options for the screen-share audio track (tab/system audio): music,
 * not speech, so stereo at a high bitrate, no DTX (it would gate quiet passages).
 */
export const SCREEN_SHARE_AUDIO_PUBLISH_OPTIONS = {
  audioPreset: { maxBitrate: 128_000 },
  dtx: false,
  red: true,
  forceStereo: true,
} as const;

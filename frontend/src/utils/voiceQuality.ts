/**
 * Microphone publish quality.
 *
 * LiveKit's default mic preset is `AudioPresets.music` (48 kbps Opus). That is
 * fine for speech, but well below what Opus can deliver, and the point of a
 * self-hosted server is that nobody is paying per kilobit. The user picks one
 * of these in Settings → Voice & Video; the choice becomes the Room's audio
 * `publishDefaults`, so it covers every mic publish path (join, unmute, push
 * to talk) and applies from the next voice join.
 *
 * Pure data, no livekit-client runtime import (the livekit chunk stays lazy).
 */

export type MicQuality = 'standard' | 'high' | 'music';

export interface MicQualityOption {
  label: string;
  description: string;
  /** Opus target bitrate in bits per second. */
  maxBitrate: number;
  /**
   * Discontinuous transmission: stop sending during silence. Right for speech
   * (saves bandwidth, nobody hears the difference); off for music, where DTX
   * gates quiet passages and decaying notes.
   */
  dtx: boolean;
  /** Redundant audio packets: hides packet loss at roughly 2x the bandwidth. */
  red: boolean;
}

export const MIC_QUALITY_OPTIONS: Record<MicQuality, MicQualityOption> = {
  standard: {
    label: 'Standard (48 kbps)',
    description: 'Clear speech with the least bandwidth.',
    maxBitrate: 48_000,
    dtx: true,
    red: true,
  },
  high: {
    label: 'High (96 kbps)',
    description: 'Transparent voice. Recommended.',
    maxBitrate: 96_000,
    dtx: true,
    red: true,
  },
  music: {
    label: 'Music (128 kbps)',
    description: 'For instruments and music: highest bitrate, never gates silence.',
    maxBitrate: 128_000,
    dtx: false,
    red: true,
  },
};

export const MIC_QUALITY_ORDER: MicQuality[] = ['standard', 'high', 'music'];

export const DEFAULT_MIC_QUALITY: MicQuality = 'high';

export function isMicQuality(value: unknown): value is MicQuality {
  // Own keys only: `in` would also accept inherited names like 'toString'
  return typeof value === 'string' && Object.prototype.hasOwnProperty.call(MIC_QUALITY_OPTIONS, value);
}

/**
 * The audio part of the Room's `publishDefaults` for a mic quality setting.
 * A voice channel's own bitrate (kbps) replaces the setting's rate; DTX and RED
 * stay the person's choice. livekit-client publishes mono (`forceStereo` is
 * false by default) and passes the rate to the sender unchanged. Measured: in
 * mono, Chromium stops at about 256 kbps, and RED (which doubles the data)
 * only fits up to about 192 kbps.
 */
export function getMicPublishDefaults(
  quality: unknown,
  channelKbps: number | null = null,
): {
  audioPreset: { maxBitrate: number };
  dtx: boolean;
  red: boolean;
} {
  const option = MIC_QUALITY_OPTIONS[isMicQuality(quality) ? quality : DEFAULT_MIC_QUALITY];
  return {
    audioPreset: { maxBitrate: channelKbps === null ? option.maxBitrate : channelKbps * 1000 },
    dtx: option.dtx,
    red: option.red,
  };
}

/**
 * Replay buffer recording settings (environment variables).
 *
 * - REPLAY_RECORDING: `composite` (default) records each screen share with one
 *   TrackComposite egress that transcodes to H.264 HLS segments. `passthrough`
 *   records the tracks as the publisher encoded them (TrackEgress: VP8 .webm
 *   chunks and an Opus .ogg) and encodes only the clips people make, in the
 *   replay worker (`node dist/src/worker.js`).
 * - REPLAY_AV_OFFSET_MS (default -50): added to the video's position against
 *   the audio when the two passthrough files are muxed. Separate egresses start
 *   their timelines at their own first packet; the startedAt-based alignment
 *   puts video about 50 ms late (docs/replay-passthrough-spike.md).
 * - REPLAY_CHUNK_SECONDS (default 30): how often passthrough rolls the video
 *   over to a new file. Each new file starts on a keyframe.
 * - REPLAY_ENCODER (default libx264): the clip encoder. h264_nvenc, h264_vaapi
 *   and h264_qsv use a hardware encoder; the worker refuses to start if its
 *   ffmpeg doesn't have the one asked for. REPLAY_ENCODER_DEVICE is the render
 *   node for VAAPI/QSV (default /dev/dri/renderD128).
 * - REPLAY_X264_PRESET (default faster) and REPLAY_X264_CRF (default 18): the
 *   libx264 quality. Hardware encoders use a fixed constant-quality setting.
 */
export type ReplayRecordingMode = 'composite' | 'passthrough';

export const REPLAY_ENCODERS = [
  'libx264',
  'h264_nvenc',
  'h264_vaapi',
  'h264_qsv',
] as const;
export type ReplayEncoder = (typeof REPLAY_ENCODERS)[number];

export interface ReplayEncoderSettings {
  encoder: ReplayEncoder;
  device: string;
  x264Preset: string;
  x264Crf: number;
}

type Env = Record<string, string | undefined>;

const X264_PRESETS = [
  'ultrafast',
  'superfast',
  'veryfast',
  'faster',
  'fast',
  'medium',
  'slow',
  'slower',
  'veryslow',
];

function intSetting(
  env: Env,
  name: string,
  fallback: number,
  min: number,
  max: number,
): number {
  const raw = env[name]?.trim();
  if (!raw) return fallback;
  const value = Number(raw);
  if (!Number.isInteger(value) || value < min || value > max) {
    throw new Error(
      `${name} must be an integer from ${min} to ${max} (got "${raw}")`,
    );
  }
  return value;
}

export function replayRecordingMode(env: Env): ReplayRecordingMode {
  const raw = env.REPLAY_RECORDING?.trim().toLowerCase();
  if (!raw || raw === 'composite') return 'composite';
  if (raw === 'passthrough') return 'passthrough';
  throw new Error(
    `REPLAY_RECORDING must be "composite" or "passthrough" (got "${env.REPLAY_RECORDING}")`,
  );
}

export function replayAvOffsetMs(env: Env): number {
  return intSetting(env, 'REPLAY_AV_OFFSET_MS', -50, -2000, 2000);
}

export function replayChunkSeconds(env: Env): number {
  return intSetting(env, 'REPLAY_CHUNK_SECONDS', 30, 10, 300);
}

export function replayEncoderSettings(env: Env): ReplayEncoderSettings {
  const encoder = (env.REPLAY_ENCODER?.trim() || 'libx264') as ReplayEncoder;
  if (!REPLAY_ENCODERS.includes(encoder)) {
    throw new Error(
      `REPLAY_ENCODER must be one of ${REPLAY_ENCODERS.join(', ')} (got "${env.REPLAY_ENCODER}")`,
    );
  }
  const x264Preset = env.REPLAY_X264_PRESET?.trim() || 'faster';
  if (!X264_PRESETS.includes(x264Preset)) {
    throw new Error(
      `REPLAY_X264_PRESET must be one of ${X264_PRESETS.join(', ')} (got "${x264Preset}")`,
    );
  }
  return {
    encoder,
    device: env.REPLAY_ENCODER_DEVICE?.trim() || '/dev/dri/renderD128',
    x264Preset,
    x264Crf: intSetting(env, 'REPLAY_X264_CRF', 18, 0, 51),
  };
}

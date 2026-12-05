/**
 * Replay buffer recording settings (environment variables).
 *
 * - REPLAY_RECORDING: `composite` (default) records each screen share with one
 *   TrackComposite egress that transcodes to H.264 HLS segments. `passthrough`
 *   records the tracks as the publisher encoded them, with the replay recorder
 *   (recorder/: VP8/Opus WebM chunks), and encodes only the clips people make,
 *   in the replay worker (`node dist/src/worker.js`).
 * - REPLAY_CHUNK_SECONDS (default 30): the recorder's chunk length. Each chunk
 *   starts on a keyframe.
 * - REPLAY_ENCODER (default libx264): the clip encoder. h264_nvenc (NVIDIA),
 *   h264_qsv (Intel) and h264_vaapi (Intel or AMD) use a hardware encoder; the
 *   replay worker image has the drivers for all but AMD (derive an image that
 *   adds mesa-va-drivers). The worker picks the best settings tier the GPU
 *   can do (EncoderTier) and refuses to start unless a one-frame test encode
 *   with one works.
 * - REPLAY_ENCODER_DEVICE: the render node for VAAPI/QSV. Empty (default) =
 *   the first Intel (QSV) or Intel/AMD (VAAPI) one under /dev/dri.
 * - REPLAY_HW_QUALITY (default 25): the hardware encoders' constant quality
 *   (NVENC -cq, QSV/VAAPI ICQ -global_quality or -qp; lower is better). 25 is
 *   a little above libx264 crf 18 on screen content with NVENC.
 * - REPLAY_ENCODER_FALLBACK (default true): a clip the hardware encoder fails
 *   on is encoded again with libx264.
 * - REPLAY_X264_PRESET (default faster) and REPLAY_X264_CRF (default 18): the
 *   libx264 quality.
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
  /** VAAPI/QSV render node; '' until the worker picks one (see render-node.ts) */
  device: string;
  x264Preset: string;
  x264Crf: number;
  hwQuality: number;
  fallback: boolean;
  /**
   * The hardware encoder's settings tier (ENCODER_TIERS in replay-media.ts):
   * the worker's startup test encode picks the first one the GPU and driver
   * can do. Unset = the first tier.
   */
  tier?: EncoderTier;
}

/**
 * Hardware encoder tiers, best first. NVENC: `full` (B-frames as references,
 * temporal AQ: Turing and newer), `no-bref` (B-frames, not as references),
 * `no-bframes`, `no-temporal-aq` (older GPUs). VAAPI/QSV: `icq` (intelligent
 * constant quality), `cqp` (constant QP) where the driver has no ICQ.
 */
export type EncoderTier =
  'full' | 'no-bref' | 'no-bframes' | 'no-temporal-aq' | 'icq' | 'cqp';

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
  const fallback = env.REPLAY_ENCODER_FALLBACK?.trim().toLowerCase();
  if (fallback && !['true', 'false', '1', '0'].includes(fallback)) {
    throw new Error(
      `REPLAY_ENCODER_FALLBACK must be true or false (got "${env.REPLAY_ENCODER_FALLBACK}")`,
    );
  }
  return {
    encoder,
    device: env.REPLAY_ENCODER_DEVICE?.trim() || '',
    x264Preset,
    x264Crf: intSetting(env, 'REPLAY_X264_CRF', 18, 0, 51),
    hwQuality: intSetting(env, 'REPLAY_HW_QUALITY', 25, 1, 51),
    fallback: !fallback || fallback === 'true' || fallback === '1',
  };
}

/** Replay worker heartbeats (ReplayWorkerHeartbeatService, TTL 30 s). */
export const REPLAY_WORKER_KEY_PREFIX = 'replay:worker:';

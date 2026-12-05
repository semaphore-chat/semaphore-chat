import type { ReplayEncoderSettings } from '../livekit/replay-recording.config';
import { ENCODER_TIERS, encoderTestArgs } from '../livekit/replay-media';
import { findRenderNode } from './render-node';

type RunFfmpeg = (
  args: string[],
  options: { timeoutMs: number },
) => Promise<string>;

export interface PreparedEncoder {
  /** The settings to encode with: the render node and tier resolved */
  settings: ReplayEncoderSettings;
  /** e.g. "8.1.4" */
  ffmpegVersion: string;
  /** Better tiers the test encode failed on, and why ("full: …") */
  skippedTiers?: string[];
}

/** ffmpeg's noise around a failed encode: not the reason */
const NOISE =
  /Task finished with error code|Terminating thread with return code|Nothing was written into output file|Conversion failed|^Error while (opening encoder|filtering)/i;
const REASON =
  /cannot load|not found|no va display|device creation failed|failed|not supported|unsupported|no device|no such|invalid|error/i;

/** The lines of an ffmpeg failure that say why, not the trailing noise. */
export function ffmpegReason(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error);
  const lines = text
    .replace(/^ffmpeg exited with -?\d+: /, '')
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line && !NOISE.test(line));
  const reasons = [...new Set(lines.filter((line) => REASON.test(line)))];
  return (reasons.length ? reasons.slice(0, 3) : lines.slice(-3)).join(' | ');
}

function hint(settings: ReplayEncoderSettings): string {
  switch (settings.encoder) {
    case 'h264_nvenc':
      return 'NVENC needs an NVIDIA GPU in the container (e.g. the nvidia.com/gpu resource, or the NVIDIA runtime) with NVIDIA_DRIVER_CAPABILITIES including "video".';
    case 'h264_qsv':
      return 'QSV needs an Intel GPU (Tiger Lake or newer for the oneVPL runtime; use h264_vaapi on older ones) and its render node in the container, readable by the worker user.';
    case 'h264_vaapi':
      return "VAAPI needs an Intel GPU (or an AMD GPU, in an image that adds Mesa's VA driver) and its render node in the container, readable by the worker user.";
    default:
      return '';
  }
}

/**
 * Checks at worker start that the clip encoder works, and resolves what it
 * needs: this ffmpeg has the encoder; VAAPI/QSV have a render node (found
 * under /dev/dri unless REPLAY_ENCODER_DEVICE names one); and a one-frame
 * test encode with the final arguments succeeds, trying the encoder's tiers
 * best first (ENCODER_TIERS: NVENC drops the features older GPUs lack;
 * VAAPI/QSV fall back from ICQ to constant QP) and keeping the first that
 * works. Returns the settings to use, or why the encoder can't work:
 * a worker that can't encode must not start, or it would heartbeat, take
 * clip jobs and fail every one.
 */
export async function prepareEncoder(
  requested: ReplayEncoderSettings,
  run: RunFfmpeg,
  findNode: typeof findRenderNode = findRenderNode,
): Promise<
  { ok: true; prepared: PreparedEncoder } | { ok: false; problem: string }
> {
  const settings = { ...requested };
  const { encoder } = settings;
  const version = await run(['-hide_banner', '-version'], {
    timeoutMs: 15_000,
  });
  const ffmpegVersion = /ffmpeg version (\S+)/.exec(version)?.[1] ?? 'unknown';
  const encoders = await run(['-hide_banner', '-encoders'], {
    timeoutMs: 15_000,
  });
  if (!new RegExp(`\\s${encoder}\\s`).test(encoders)) {
    return {
      ok: false,
      problem: `REPLAY_ENCODER=${encoder}, but this ffmpeg (${ffmpegVersion}) has no such encoder. The replay worker image has every supported encoder.`,
    };
  }
  const needsNode = encoder === 'h264_vaapi' || encoder === 'h264_qsv';
  if (needsNode && !settings.device) {
    const node = findNode(encoder);
    if (!node) {
      return {
        ok: false,
        problem: `REPLAY_ENCODER=${encoder}: no ${encoder === 'h264_qsv' ? 'Intel' : 'Intel or AMD'} render node in /dev/dri. ${hint(settings)}`,
      };
    }
    settings.device = node;
  }
  const where = needsNode ? ` on ${settings.device}` : '';
  const tiers = ENCODER_TIERS[encoder];
  const attempts: ReplayEncoderSettings[] = tiers.length
    ? tiers.map((tier) => ({ ...settings, tier }))
    : [settings];
  const failures: { tier?: string; reason: string }[] = [];
  const skippedTiers = () =>
    failures.map(({ tier, reason }) => (tier ? `${tier}: ${reason}` : reason));
  for (const attempt of attempts) {
    try {
      await run(encoderTestArgs(attempt), { timeoutMs: 30_000 });
      return {
        ok: true,
        prepared: {
          settings: attempt,
          ffmpegVersion,
          ...(failures.length ? { skippedTiers: skippedTiers() } : {}),
        },
      };
    } catch (error) {
      failures.push({ tier: attempt.tier, reason: ffmpegReason(error) });
    }
  }
  // One reason when every tier failed the same way (e.g. no GPU at all)
  const reasons = new Set(failures.map(({ reason }) => reason));
  const why = reasons.size === 1 ? [...reasons][0] : skippedTiers().join('; ');
  return {
    ok: false,
    problem:
      `REPLAY_ENCODER=${encoder}: a test encode${where} failed: ${why}. ${hint(settings)}`.trim(),
  };
}

/** One line for the log: what the worker encodes with. */
export function describeEncoder(prepared: PreparedEncoder): string {
  const { settings } = prepared;
  const parts: string[] = [settings.encoder];
  if (settings.device) parts.push(`on ${settings.device}`);
  if (settings.tier) parts.push(`(tier ${settings.tier})`);
  if (settings.encoder === 'libx264') {
    parts.push(`(preset ${settings.x264Preset}, crf ${settings.x264Crf})`);
  } else {
    parts.push(
      `(quality ${settings.hwQuality}, libx264 fallback ${settings.fallback ? 'on' : 'off'})`,
    );
  }
  return `${parts.join(' ')}, ffmpeg ${prepared.ffmpegVersion}`;
}

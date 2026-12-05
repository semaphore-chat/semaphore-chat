/**
 * Replay clip encode benchmark: encodes a sample screen share (VP8/Opus WebM,
 * like the recorder writes) with the worker's own arguments and prints the
 * time, size, SSIM against the sample, and A/V alignment. Bundled into the
 * replay worker image (with a sample) to check a GPU and tune quality:
 *
 *   docker run --rm [GPU flags] <replay-worker image> \
 *     node dist/src/encode-bench.js --encoder h264_qsv
 *
 * Options: --encoder (default REPLAY_ENCODER or libx264), --device (VAAPI/QSV
 * render node; default: found under /dev/dri), --quality 19,23 (hardware
 * constant quality, one run each), --compare (also libx264 at the x264
 * settings), --sample <webm>. Exits 1 if the encoder can't run.
 */
import { promises as fs } from 'fs';
import { tmpdir } from 'os';
import { join } from 'path';
import { clipEncodeArgs, clipSize } from '../livekit/replay-media';
import { runFfmpeg } from '../livekit/ffmpeg-exec';
import {
  replayEncoderSettings,
  type ReplayEncoderSettings,
} from '../livekit/replay-recording.config';
import { describeEncoder, prepareEncoder } from './encoder-check';

const DEFAULT_SAMPLE = '/app/replay-bench/sample.webm';

export interface BenchOptions {
  encoder?: string;
  device?: string;
  qualities: number[];
  compare: boolean;
  sample: string;
}

export function parseBenchArgs(
  argv: string[],
  env: Record<string, string | undefined>,
): BenchOptions {
  const options: BenchOptions = {
    encoder: env.REPLAY_ENCODER,
    device: env.REPLAY_ENCODER_DEVICE,
    qualities: [],
    compare: false,
    sample: env.REPLAY_BENCH_SAMPLE || DEFAULT_SAMPLE,
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    const value = (): string => {
      const next = argv[++i];
      if (next === undefined) throw new Error(`${arg} needs a value`);
      return next;
    };
    if (arg === '--encoder') options.encoder = value();
    else if (arg === '--device') options.device = value();
    else if (arg === '--sample') options.sample = value();
    else if (arg === '--compare') options.compare = true;
    else if (arg === '--quality') {
      options.qualities = value()
        .split(',')
        .map((q) => Number(q.trim()));
      if (options.qualities.some((q) => !Number.isInteger(q))) {
        throw new Error('--quality takes integers, e.g. 19,23');
      }
    } else throw new Error(`unknown option ${arg}`);
  }
  return options;
}

interface Stream {
  codec_type?: string;
  width?: number;
  height?: number;
  start_time?: string;
  duration?: string;
}

async function streams(path: string): Promise<{
  streams: Stream[];
  duration: number;
}> {
  const json = await runFfmpeg(
    [
      '-v',
      'error',
      '-show_entries',
      'stream=codec_type,width,height,start_time,duration:format=duration',
      '-of',
      'json',
      path,
    ],
    { timeoutMs: 30_000, binary: 'ffprobe' },
  );
  const parsed = JSON.parse(json) as {
    streams?: Stream[];
    format?: { duration?: string };
  };
  return {
    streams: parsed.streams ?? [],
    duration: Number(parsed.format?.duration ?? 0),
  };
}

/** SSIM (All) of the clip against the sample, scaled the way the clip was. */
async function ssim(
  clip: string,
  sample: string,
  width: number,
  height: number,
): Promise<string> {
  const fit =
    `scale=${width}:${height}:force_original_aspect_ratio=decrease,` +
    `pad=${width}:${height}:(ow-iw)/2:(oh-ih)/2,format=yuv420p`;
  const out = await runFfmpeg(
    [
      '-hide_banner',
      '-nostdin',
      '-i',
      clip,
      '-i',
      sample,
      '-lavfi',
      `[0:v]setpts=PTS-STARTPTS,format=yuv420p[a];[1:v]${fit},setpts=PTS-STARTPTS[b];[a][b]ssim`,
      '-f',
      'null',
      '-',
    ],
    { timeoutMs: 600_000, stderr: true },
  );
  return (
    /All:([0-9.]+) \(([0-9.inf]+)\)/.exec(out)?.slice(1, 3).join(' (') + ' dB)'
  );
}

async function run(
  label: string,
  settings: ReplayEncoderSettings,
  sample: string,
  plan: { width: number; height: number; hasAudio: boolean; duration: number },
  dir: string,
): Promise<void> {
  const out = join(dir, `${label}.mp4`);
  const concat = join(dir, 'sample.ffconcat');
  await fs.writeFile(
    concat,
    `ffconcat version 1.0\nfile '${sample.replace(/'/g, "'\\''")}'\nduration ${plan.duration.toFixed(3)}\n`,
  );
  const started = Date.now();
  await runFfmpeg(
    clipEncodeArgs({
      plan,
      concatPath: concat,
      startSeconds: 0,
      endSeconds: plan.duration,
      settings,
      outputPath: out,
    }),
    { timeoutMs: 1_800_000 },
  );
  const ms = Date.now() - started;
  const { size } = await fs.stat(out);
  const size2 = clipSize(plan.width, plan.height, settings.encoder);
  const probe = await streams(out);
  const video = probe.streams.find((s) => s.codec_type === 'video');
  const audio = probe.streams.find((s) => s.codec_type === 'audio');
  const av =
    video && audio
      ? ` av_start_diff_ms=${((Number(audio.start_time) - Number(video.start_time)) * 1000).toFixed(0)} av_duration_diff_ms=${((Number(audio.duration) - Number(video.duration)) * 1000).toFixed(0)}`
      : '';
  const quality = await ssim(out, sample, size2.width, size2.height);
  console.log(
    `${label}: ${size2.width}x${size2.height} ${plan.duration.toFixed(1)}s encode=${(ms / 1000).toFixed(2)}s (${((plan.duration * 1000) / ms).toFixed(1)}x realtime) size=${(size / 1048576).toFixed(1)}MiB (${((size * 8) / plan.duration / 1000).toFixed(0)} kbit/s) ssim=${quality}${av}`,
  );
}

async function main(): Promise<void> {
  const options = parseBenchArgs(process.argv.slice(2), process.env);
  const base = replayEncoderSettings({
    ...process.env,
    REPLAY_ENCODER: options.encoder,
    REPLAY_ENCODER_DEVICE: options.device,
  });
  const prepared = await prepareEncoder(base, runFfmpeg);
  if (!prepared.ok) {
    console.error(prepared.problem);
    process.exit(1);
  }
  const settings = prepared.prepared.settings;
  console.log(`encoder: ${describeEncoder(prepared.prepared)}`);
  const probe = await streams(options.sample);
  const video = probe.streams.find((s) => s.codec_type === 'video');
  if (!video?.width || !video.height) {
    throw new Error(`${options.sample} has no video stream`);
  }
  const plan = {
    width: video.width,
    height: video.height,
    hasAudio: probe.streams.some((s) => s.codec_type === 'audio'),
    duration: probe.duration,
  };
  console.log(
    `sample: ${options.sample} ${plan.width}x${plan.height} ${plan.duration.toFixed(1)}s`,
  );
  const dir = await fs.mkdtemp(join(tmpdir(), 'replay-bench-'));
  try {
    if (options.compare && settings.encoder !== 'libx264') {
      await run(
        `libx264-crf${settings.x264Crf}`,
        { ...settings, encoder: 'libx264' },
        options.sample,
        plan,
        dir,
      );
    }
    const qualities =
      settings.encoder === 'libx264' || !options.qualities.length
        ? [settings.hwQuality]
        : options.qualities;
    for (const hwQuality of qualities) {
      const label =
        settings.encoder === 'libx264'
          ? `libx264-crf${settings.x264Crf}`
          : `${settings.encoder}-q${hwQuality}`;
      await run(label, { ...settings, hwQuality }, options.sample, plan, dir);
    }
  } finally {
    await fs.rm(dir, { recursive: true, force: true });
  }
}

if (require.main === module) {
  main().catch((error: unknown) => {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  });
}

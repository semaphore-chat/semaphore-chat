/**
 * Pure planning and ffmpeg argument builders for passthrough replay
 * recordings, shared by the API (snapshot, stream copy) and the replay
 * worker (clip encode).
 *
 * The replay recorder (recorder/) writes each share as WebM chunks, VP8 video
 * and Opus audio as the publisher sent them. Its chunks don't overlap: each
 * starts on a keyframe, and its reported duration is the next chunk's start
 * minus its own. So the chunks join with a plain ffconcat list that gives
 * every file its `duration`: no splicing, and audio and video stay together
 * because they are in the same files.
 *
 * Timeline: chunk start times are seconds from the session's epoch (the first
 * chunk's start). A chunk continues the previous one when the same recorder
 * wrote both, on the same clock, and they line up in time. Otherwise it
 * starts a new segment: another recorder took over after a crash or a
 * restart (a gap of a few seconds), a chunk was lost, or the new owner had to
 * map by arrival time (`sync` differs from `epochSync`, so its start times
 * are off by the sender's clock offset). Segments are played back to back:
 * the gap collapses, and each chunk stays in sync by itself.
 */
import type { ReplayEncoderSettings } from './replay-recording.config';

/** One finished chunk, as reported by the recorder. */
export interface PlanChunk {
  seq: number;
  /** Absolute path of the .webm */
  path: string;
  /** Start on the session timeline, in seconds from its epoch */
  startSeconds: number;
  /** Length in seconds (reported, or read from the file when recovered) */
  durationSeconds: number;
  /** True when the recorder didn't report the duration (crash recovery) */
  recovered?: boolean;
  width: number;
  height: number;
  hasAudio: boolean;
  /** The clock the chunk's start is on ('sr' or 'arrival') */
  sync: string;
  /** The clock the session's epoch is on */
  epochSync: string;
  /** Recorder that wrote it */
  recorder?: string | null;
}

/** One file of a plan. */
export interface PlanEntry {
  seq: number;
  path: string;
  durationSeconds: number;
  /** Index of the segment it belongs to (see the file comment) */
  segment: number;
  /**
   * The plan has audio but this chunk has none (recorded before the audio
   * track was mapped): it must be given a silent audio track first, so that
   * every file of the list has the same streams.
   */
  needsSilence: boolean;
}

/** Everything ffmpeg needs to read a passthrough recording (plain JSON). */
export interface RecordingPlan {
  entries: PlanEntry[];
  /** Total length in seconds (the sum of the entries') */
  durationSeconds: number;
  hasAudio: boolean;
  /** The largest picture of the plan */
  width: number;
  height: number;
  /** Number of segments */
  segments: number;
  /**
   * Session-timeline start of the plan's first chunk, or null when that
   * chunk isn't on the epoch's clock.
   */
  startSeconds: number | null;
}

/** How far apart two chunks' end and start may be and still be one segment. */
const CONTINUITY_TOLERANCE_SECONDS = 0.002;

/** Whether `next` continues `prev` without a break (see the file comment). */
export function continues(prev: PlanChunk, next: PlanChunk): boolean {
  if (prev.recovered) return false;
  if ((prev.recorder ?? null) !== (next.recorder ?? null)) return false;
  const prevOnEpoch = prev.sync === prev.epochSync;
  const nextOnEpoch = next.sync === next.epochSync;
  if (prevOnEpoch !== nextOnEpoch) return false;
  return (
    Math.abs(prev.startSeconds + prev.durationSeconds - next.startSeconds) <=
    CONTINUITY_TOLERANCE_SECONDS
  );
}

/**
 * The plan for the last `windowSeconds` of a recording (all of it when it is
 * shorter). Starts at a chunk boundary, so the plan may be up to one chunk
 * longer than asked: a cut inside a chunk would not start on a keyframe.
 *
 * @param chunks finished chunks in sequence order (gaps in `seq` are fine)
 */
export function buildRecordingPlan(
  chunks: PlanChunk[],
  windowSeconds: number,
): RecordingPlan {
  const usable = chunks.filter((c) => c.durationSeconds > 0);
  if (usable.length === 0) throw new Error('no finished chunks');

  let first = usable.length - 1;
  let total = usable[first].durationSeconds;
  while (first > 0 && total < windowSeconds) {
    first -= 1;
    total += usable[first].durationSeconds;
  }
  const window = usable.slice(first);
  const hasAudio = window.some((c) => c.hasAudio);

  let segment = 0;
  const entries = window.map((chunk, i) => {
    if (i > 0 && !continues(window[i - 1], chunk)) segment += 1;
    return {
      seq: chunk.seq,
      path: chunk.path,
      durationSeconds: chunk.durationSeconds,
      segment,
      needsSilence: hasAudio && !chunk.hasAudio,
    };
  });
  return {
    entries,
    durationSeconds: total,
    hasAudio,
    width: Math.max(...window.map((c) => c.width)),
    height: Math.max(...window.map((c) => c.height)),
    segments: segment + 1,
    startSeconds:
      window[0].sync === window[0].epochSync ? window[0].startSeconds : null,
  };
}

function quote(path: string): string {
  // ffconcat quoting: single quotes, a literal ' written as '\''
  return `'${path.replace(/'/g, "'\\''")}'`;
}

/**
 * The ffconcat list of a plan: each file with its duration, so the next one
 * starts exactly where this one ends.
 */
export function concatList(plan: RecordingPlan): string {
  const lines = ['ffconcat version 1.0'];
  for (const entry of plan.entries) {
    lines.push(`file ${quote(entry.path)}`);
    lines.push(`duration ${entry.durationSeconds.toFixed(6)}`);
  }
  return `${lines.join('\n')}\n`;
}

/**
 * A copy of a chunk with a silent Opus track (48 kHz stereo, like the
 * recorder's) in place of the audio it doesn't have; the video is copied.
 */
export function silenceArgs(
  input: string,
  durationSeconds: number,
  output: string,
): string[] {
  return [
    '-v',
    'error',
    '-y',
    '-i',
    input,
    '-f',
    'lavfi',
    '-t',
    durationSeconds.toFixed(6),
    '-i',
    'anullsrc=r=48000:cl=stereo',
    '-map',
    '0:v:0',
    '-map',
    '1:a:0',
    '-c:v',
    'copy',
    '-c:a',
    'libopus',
    '-b:a',
    '32k',
    '-f',
    'webm',
    output,
  ];
}

/** What reading a plan's chunk list needs to know of the plan. */
export type PlanStreams = Pick<RecordingPlan, 'hasAudio' | 'width' | 'height'>;

function inputArgs(plan: PlanStreams, concatPath: string, from = 0) {
  return [
    '-f',
    'concat',
    '-safe',
    '0',
    ...(from > 0 ? ['-ss', from.toFixed(3)] : []),
    '-i',
    concatPath,
    '-map',
    '0:v:0',
    ...(plan.hasAudio ? ['-map', '0:a:0'] : []),
  ];
}

/** The preview snapshot: the plan's chunks stream-copied into one WebM. */
export function snapshotArgs(
  plan: PlanStreams,
  concatPath: string,
  outputPath: string,
): string[] {
  return [
    '-v',
    'error',
    '-y',
    ...inputArgs(plan, concatPath),
    '-c',
    'copy',
    '-f',
    'webm',
    outputPath,
  ];
}

/** Video encoder arguments: H.264 High in 8-bit 4:2:0 for every encoder. */
export function encoderArgs(settings: ReplayEncoderSettings): {
  global: string[];
  video: string[];
  filter: string;
} {
  switch (settings.encoder) {
    case 'h264_nvenc':
      return {
        global: [],
        filter: 'format=yuv420p',
        video: [
          '-c:v',
          'h264_nvenc',
          '-preset',
          'p6',
          '-tune',
          'hq',
          '-rc',
          'vbr',
          '-cq',
          '19',
          '-b:v',
          '0',
          '-profile:v',
          'high',
        ],
      };
    case 'h264_vaapi':
      return {
        global: ['-vaapi_device', settings.device],
        filter: 'format=nv12,hwupload',
        video: ['-c:v', 'h264_vaapi', '-qp', '19', '-profile:v', 'high'],
      };
    case 'h264_qsv':
      return {
        global: ['-qsv_device', settings.device],
        filter: 'format=nv12',
        video: [
          '-c:v',
          'h264_qsv',
          '-global_quality',
          '19',
          '-profile:v',
          'high',
        ],
      };
    case 'libx264':
    default:
      return {
        global: [],
        filter: 'format=yuv420p',
        video: [
          '-c:v',
          'libx264',
          '-preset',
          settings.x264Preset,
          '-crf',
          String(settings.x264Crf),
          '-profile:v',
          'high',
        ],
      };
  }
}

/**
 * A one-frame test encode with the clip encoder, its device and its filter,
 * to no output: proves the encoder can open (a hardware encoder needs its
 * device, driver and libraries, which `ffmpeg -encoders` doesn't check).
 */
export function encoderTestArgs(settings: ReplayEncoderSettings): string[] {
  const enc = encoderArgs(settings);
  return [
    '-v',
    'error',
    '-nostdin',
    ...enc.global,
    '-f',
    'lavfi',
    '-i',
    'color=c=black:s=256x144:r=30:d=1',
    '-frames:v',
    '1',
    '-vf',
    enc.filter,
    ...enc.video,
    '-f',
    'null',
    '-',
  ];
}

/**
 * The clip: `[start, end)` of the plan's timeline, encoded to H.264 High +
 * AAC-LC MP4 with faststart. Read from the chunks themselves, not the preview
 * snapshot. The picture is scaled into a fixed `width` x `height` (the
 * largest the plan has), so a mid-share size change can't change the
 * encoder's size. Frames keep their recorded timestamps, and audio gaps (lost
 * packets) are filled with silence, so audio and video can't drift apart.
 */
export function clipEncodeArgs(params: {
  plan: PlanStreams;
  concatPath: string;
  startSeconds: number;
  endSeconds: number;
  settings: ReplayEncoderSettings;
  outputPath: string;
}): string[] {
  const { plan, concatPath, startSeconds, endSeconds, settings } = params;
  const width = Math.max(2, Math.floor(plan.width / 2) * 2);
  const height = Math.max(2, Math.floor(plan.height / 2) * 2);
  const enc = encoderArgs(settings);
  const fit =
    `scale=${width}:${height}:force_original_aspect_ratio=decrease,` +
    `pad=${width}:${height}:(ow-iw)/2:(oh-ih)/2`;
  return [
    '-v',
    'error',
    '-y',
    ...enc.global,
    ...inputArgs(plan, concatPath, startSeconds),
    '-vf',
    `${fit},${enc.filter}`,
    // Keep each frame's own timestamp. The WebM demuxer guesses 29.97 fps
    // for these ~30 fps recordings, and by default the encoder's time base
    // is 1/that rate (and MP4 output a constant rate), so frames were moved
    // onto a 29.97 grid: the video ran 0.1% slow against the audio until a
    // dropped frame caught up, a 30 ms A/V sawtooth.
    '-fps_mode',
    'passthrough',
    '-enc_time_base:v',
    'demux',
    ...enc.video,
    ...(plan.hasAudio
      ? [
          '-af',
          'aresample=async=1:first_pts=0',
          '-c:a',
          'aac',
          '-profile:a',
          'aac_low',
          '-b:a',
          '160k',
          '-ac',
          '2',
        ]
      : []),
    '-t',
    (endSeconds - startSeconds).toFixed(3),
    '-movflags',
    '+faststart',
    '-f',
    'mp4',
    params.outputPath,
  ];
}

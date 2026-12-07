/**
 * Pure planning and ffmpeg argument builders for passthrough replay
 * recordings, shared by the API (snapshot, stream copy) and the replay
 * worker (clip encode).
 *
 * The replay recorder (recorder/) writes each share as WebM chunks, VP8 video
 * and Opus audio as the publisher sent them, or, for an H.264 share,
 * Matroska chunks of H.264 as sent and AAC-LC (transcoded live from the Opus).
 * A VP8 clip is encoded by the replay worker; an H.264 clip is the chunks
 * stream-copied into an MP4 (clipCopyArgs). Its chunks don't overlap: each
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
import type { ReplayVideoCodec } from './replay-recorder.util';
import {
  REPLAY_ENCODERS,
  type EncoderTier,
  type ReplayEncoder,
  type ReplayEncoderSettings,
} from './replay-recording.config';

/** One finished chunk, as reported by the recorder. */
export interface PlanChunk {
  seq: number;
  /** Absolute path of the chunk (.webm for VP8, .mkv for H.264) */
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
 * A copy of a chunk with a silent track (48 kHz stereo, like the recorder's:
 * Opus in WebM for VP8, AAC-LC in Matroska for H.264) in place of the audio
 * it doesn't have; the video is copied.
 */
export function silenceArgs(
  input: string,
  durationSeconds: number,
  output: string,
  codec: ReplayVideoCodec = 'vp8',
): string[] {
  const audio =
    codec === 'h264'
      ? [
          '-c:a',
          'aac',
          '-profile:a',
          'aac_low',
          '-b:a',
          '160k',
          '-f',
          'matroska',
        ]
      : ['-c:a', 'libopus', '-b:a', '32k', '-f', 'webm'];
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
    ...audio,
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

/** The container of the preview snapshot (and its file name) per codec. */
export const SNAPSHOT_PREVIEW: Record<
  ReplayVideoCodec,
  { file: string; format: string; contentType: string }
> = {
  vp8: { file: 'preview.webm', format: 'webm', contentType: 'video/webm' },
  h264: { file: 'preview.mp4', format: 'mp4', contentType: 'video/mp4' },
};

/**
 * The preview snapshot: the plan's chunks stream-copied into one WebM (VP8)
 * or MP4 (H.264; one pass, so the index is at the end: the player reads it
 * with a range request).
 */
export function snapshotArgs(
  plan: PlanStreams,
  concatPath: string,
  outputPath: string,
  codec: ReplayVideoCodec = 'vp8',
): string[] {
  return [
    '-v',
    'error',
    '-y',
    ...inputArgs(plan, concatPath),
    '-c',
    'copy',
    '-f',
    SNAPSHOT_PREVIEW[codec].format,
    outputPath,
  ];
}

/**
 * Whether an H.264 download is split where the parameter sets change (a
 * resolution change or an encoder restart), one MP4 per run of chunks with
 * the same `spsHash`.
 *
 * TODO: decide once the in-band parameter set change has been tried on
 * Apple players (QuickTime, Safari, iOS Photos). Every clip is one MP4 until
 * then: its sample entry carries the first chunk's SPS/PPS, and every
 * keyframe after a change carries its own in-band, which other players
 * follow.
 */
export const SPLIT_DOWNLOADS_AT_SPS_CHANGE = false;

/**
 * An H.264 clip without an encode: the plan's chunks stream-copied into an
 * MP4 from `startSeconds` to `endSeconds` of the plan.
 *
 * The input is read from the keyframe at or before the start (the recorder
 * makes one at least every RECORDER_KEYFRAME_SECONDS); FFmpeg keeps the
 * packets before the start, marked to be discarded, and writes an edit list
 * (`elst`) on both tracks, so players start at the asked-for time (within a
 * frame or two: FFmpeg places the edit by the video's packets) with audio and
 * video together. The end is cut at the last packet before it.
 */
export function clipCopyArgs(params: {
  plan: PlanStreams;
  concatPath: string;
  startSeconds: number;
  endSeconds: number;
  outputPath: string;
}): string[] {
  const { plan, concatPath, startSeconds, endSeconds } = params;
  return [
    '-v',
    'error',
    '-y',
    ...inputArgs(plan, concatPath, startSeconds),
    '-c',
    'copy',
    '-t',
    (endSeconds - startSeconds).toFixed(3),
    '-movflags',
    '+faststart',
    '-f',
    'mp4',
    params.outputPath,
  ];
}

/**
 * Video encoder arguments: H.264 High in 8-bit 4:2:0 for every encoder (VP8
 * is always 8-bit 4:2:0, so the input never needs more). Frames are decoded,
 * scaled and padded on the CPU, then handed over in system memory: NVENC and
 * QSV take them as they are, VAAPI after `hwupload`.
 *
 * Quality: libx264 uses its CRF; the hardware encoders a constant quality
 * (`hwQuality`, default 25). On the bundled screen-capture sample NVENC at 25
 * measured a little above the SSIM of x264 crf 18, at about 1.3x the size
 * (hardware encoders spend more bits for the same quality). NVENC preset p4
 * matched p5's SSIM and size there and encoded about 1.65x faster.
 */
/**
 * A failed encode job's message: it names the worker's configured encoder, so
 * the API (which sees only the message) can label the failure metric.
 */
export function encodeFailureMessage(
  encoder: ReplayEncoder,
  message: string,
): string {
  return `${encoder} encode failed: ${message}`;
}

/** The configured encoder an encode failure message names, if any. */
export function failedEncoder(
  reason: string | undefined,
): ReplayEncoder | undefined {
  const name = /^(\S+) encode failed: /.exec(reason ?? '')?.[1];
  return REPLAY_ENCODERS.find((encoder) => encoder === name);
}

/** The hardware encoders' settings tiers, best first (see EncoderTier). */
export const ENCODER_TIERS: Record<ReplayEncoder, readonly EncoderTier[]> = {
  libx264: [],
  h264_nvenc: ['full', 'no-bref', 'no-bframes', 'no-temporal-aq'],
  h264_vaapi: ['icq', 'cqp'],
  h264_qsv: ['icq', 'cqp'],
};

export function encoderArgs(settings: ReplayEncoderSettings): {
  global: string[];
  video: string[];
  filter: string;
} {
  const q = String(settings.hwQuality);
  switch (settings.encoder) {
    case 'h264_nvenc': {
      // Each tier drops what an older NVENC lacks (ffmpeg refuses to open
      // the encoder when a requested feature is missing)
      const tier = settings.tier ?? 'full';
      return {
        global: [],
        filter: 'format=yuv420p',
        video: [
          '-c:v',
          'h264_nvenc',
          '-preset',
          'p4',
          '-tune',
          'hq',
          '-rc',
          'vbr',
          '-cq',
          q,
          '-b:v',
          '0',
          '-spatial-aq',
          '1',
          ...(tier === 'no-temporal-aq' ? [] : ['-temporal-aq', '1']),
          '-rc-lookahead',
          '20',
          '-bf',
          tier === 'full' || tier === 'no-bref' ? '3' : '0',
          ...(tier === 'full' ? ['-b_ref_mode', 'middle'] : []),
          '-profile:v',
          'high',
        ],
      };
    }
    case 'h264_vaapi':
      return {
        global: ['-vaapi_device', settings.device],
        filter: 'format=nv12,hwupload',
        video: [
          '-c:v',
          'h264_vaapi',
          ...(settings.tier === 'cqp'
            ? ['-rc_mode', 'CQP', '-qp', q]
            : ['-rc_mode', 'ICQ', '-global_quality', q]),
          '-profile:v',
          'high',
        ],
      };
    case 'h264_qsv':
      return {
        // QSV on Linux runs on a VAAPI device; derive it so the render node
        // is the one asked for
        global: [
          '-init_hw_device',
          `vaapi=va:${settings.device}`,
          '-init_hw_device',
          'qsv=qs@va',
          '-filter_hw_device',
          'qs',
        ],
        filter: 'format=nv12',
        video: [
          '-c:v',
          'h264_qsv',
          // -q:v selects constant QP; -global_quality alone selects ICQ
          ...(settings.tier === 'cqp' ? ['-q:v', q] : ['-global_quality', q]),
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
 * The size a clip is encoded at: the recording's size, made even, scaled
 * down (aspect kept) to what the encoder can do in H.264, and at least
 * 256x144. NVENC: 4096 a side. Intel (QSV/VAAPI): 4096x2304. libx264: level
 * 5.2's frame size (36864 macroblocks, about 4096x2304) and 8192 a side, so
 * every H.264 decoder plays it.
 */
export function clipSize(
  width: number,
  height: number,
  encoder: ReplayEncoderSettings['encoder'],
): { width: number; height: number } {
  const maxW = encoder === 'libx264' ? 8192 : 4096;
  const maxH =
    encoder === 'libx264' ? 8192 : encoder === 'h264_nvenc' ? 4096 : 2304;
  const maxArea = 36864 * 256;
  let scale = Math.min(1, maxW / width, maxH / height);
  if (encoder !== 'h264_nvenc') {
    scale = Math.min(scale, Math.sqrt(maxArea / (width * height)));
  }
  const even = (v: number, min: number) =>
    Math.max(min, Math.floor((v * scale) / 2 + 1e-6) * 2);
  return { width: even(width, 256), height: even(height, 144) };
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
 * largest the plan has, within what the encoder can do: clipSize), so a
 * mid-share size change can't change the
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
  const { width, height } = clipSize(plan.width, plan.height, settings.encoder);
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

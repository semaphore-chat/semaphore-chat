/**
 * Pure planning and ffmpeg argument builders for replay recordings.
 *
 * The replay recorder (recorder/) writes each H.264 share as Matroska chunks
 * of H.264 as sent and AAC-LC (transcoded live from the Opus). A clip is the
 * chunks stream-copied into an MP4 (clipCopyArgs). Its chunks don't overlap:
 * each starts on a keyframe, and its reported duration is the next chunk's
 * start minus its own. So the chunks join with a plain ffconcat list that
 * gives every file its `duration`: no splicing, and audio and video stay
 * together because they are in the same files.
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

/** One finished chunk, as reported by the recorder. */
export interface PlanChunk {
  seq: number;
  /** Absolute path of the chunk (.mkv, Matroska) */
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
 * A copy of a chunk with a silent track (48 kHz stereo, AAC-LC in Matroska,
 * like the recorder's) in place of the audio it doesn't have; the video is
 * copied.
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
    'aac',
    '-profile:a',
    'aac_low',
    '-b:a',
    '160k',
    '-f',
    'matroska',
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

/** The container of the preview snapshot (and its file name). */
export const SNAPSHOT_PREVIEW = {
  file: 'preview.mp4',
  format: 'mp4',
  contentType: 'video/mp4',
};

/**
 * The preview snapshot: the plan's chunks stream-copied into one MP4 (one
 * pass, so the index is at the end: the player reads it with a range request).
 */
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
    SNAPSHOT_PREVIEW.format,
    outputPath,
  ];
}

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

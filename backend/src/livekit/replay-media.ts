/**
 * Pure ffmpeg argument builders for passthrough replay recordings, shared by
 * the API (snapshot, stream copy) and the replay worker (clip encode).
 *
 * A passthrough session records:
 * - video as TrackEgress .webm chunks, each started before the previous one is
 *   stopped, so neighbours overlap by a few hundred milliseconds and every
 *   chunk starts on a keyframe;
 * - audio as one TrackEgress .ogg for the whole share.
 *
 * LiveKit reports the wall-clock time of each file's timestamp 0
 * (`startedAtNs`): wall time of a packet = startedAtNs + pts. A file's first
 * packet can come after 0 (`startSeconds`, e.g. when the first keyframe was
 * late). The timeline built here starts at the first chunk's first frame:
 * - chunk i plays from its first frame (`inpoint`) until the next chunk's
 *   first frame (`outpoint`), so the splice lands on that frame, a keyframe.
 *   Neighbours record the same track, so that frame is in both files byte for
 *   byte: its timestamp in chunk i (`joinSeconds`, see findJoin) gives an
 *   exact splice. The wall times are only the fallback: they are off by a
 *   frame or two, which shows as a repeated or skipped frame;
 * - the audio is cut so that its sample at time t is the one recorded at the
 *   same wall time as the video frame at t, after moving the video by
 *   avOffsetMs (separate egresses put video about 50 ms late).
 */
import type { ReplayEncoderSettings } from './replay-recording.config';

export interface PlanChunk {
  /** Absolute path of the .webm */
  path: string;
  startedAtNs: bigint;
  /** The file's own duration in seconds (ffprobe) */
  durationSeconds: number;
  /** Timestamp of the file's first packet (ffprobe start_time); default 0 */
  startSeconds?: number;
  /** Timestamp in this file of the next chunk's first frame (findJoin) */
  joinSeconds?: number | null;
}

/** A video packet: its timestamp, whether it is a keyframe, a hash of its bytes. */
export interface PlanPacket {
  ptsSeconds: number;
  key: boolean;
  hash: string;
}

/**
 * Where the next chunk takes over from this one: the timestamp in `prev` of
 * the next chunk's first frame (a keyframe), matched by its bytes and those
 * of the frames after it. The last match wins (the overlap is at the end).
 * Null when the chunks don't overlap.
 */
export function findJoin(
  prev: PlanPacket[],
  next: PlanPacket[],
  confirmFrames = 3,
): number | null {
  if (next.length === 0 || !next[0].key) return null;
  for (let i = prev.length - 1; i >= 0; i--) {
    if (!prev[i].key || prev[i].hash !== next[0].hash) continue;
    let same = true;
    for (let k = 1; k < confirmFrames && i + k < prev.length; k++) {
      if (k >= next.length || prev[i + k].hash !== next[k].hash) {
        same = false;
        break;
      }
    }
    if (same) return prev[i].ptsSeconds;
  }
  return null;
}

export interface PlanAudio {
  path: string;
  startedAtNs: bigint;
  /** Timestamp of the file's first packet (ffprobe start_time); default 0 */
  startSeconds?: number;
}

/** Everything ffmpeg needs to read a stretch of a passthrough recording. */
export interface RecordingPlan {
  /** ffconcat list of the video chunks */
  concat: string;
  /** Length of the video timeline in seconds */
  durationSeconds: number;
  /** Wall-clock time of the timeline's 0, in ms since the epoch */
  startWallMs: number;
  /**
   * Seconds into the audio file (from its first packet, as ffmpeg's input
   * -ss counts) that line up with the timeline's 0; negative when the audio
   * starts after it (the audio is then delayed).
   */
  audioOffsetSeconds: number | null;
  audioPath: string | null;
}

const NS_PER_SECOND = 1_000_000_000n;

function seconds(ns: bigint): number {
  return Number(ns) / Number(NS_PER_SECOND);
}

function quote(path: string): string {
  // ffconcat quoting: single quotes, a literal ' written as '\''
  return `'${path.replace(/'/g, "'\\''")}'`;
}

/**
 * The plan for the last `windowSeconds` of a recording (all of it when the
 * chunks are shorter). Starts at a chunk boundary, so the timeline may be up
 * to one chunk longer than asked: a cut inside a chunk would not start on a
 * keyframe.
 *
 * @param chunks complete video chunks in recording order
 */
export function buildRecordingPlan(params: {
  chunks: PlanChunk[];
  audio: PlanAudio | null;
  windowSeconds: number;
  avOffsetMs: number;
}): RecordingPlan {
  const { chunks, audio, windowSeconds, avOffsetMs } = params;
  if (chunks.length === 0) {
    throw new Error('no complete video chunks');
  }

  // Each chunk's span in its own timestamps: from its first packet until the
  // next chunk's first packet (or its end, for the last).
  const inpoints = chunks.map((chunk) => chunk.startSeconds ?? 0);
  const outpoints = chunks.map((chunk, i) => {
    // ffprobe's duration counts from the first packet
    const end = inpoints[i] + chunk.durationSeconds;
    const next = chunks[i + 1];
    if (!next) return end;
    const nextFirst =
      chunk.joinSeconds ??
      seconds(next.startedAtNs - chunk.startedAtNs) + inpoints[i + 1];
    return Math.max(inpoints[i], Math.min(end, nextFirst));
  });
  const lengths = chunks.map((_, i) => outpoints[i] - inpoints[i]);

  let first = chunks.length - 1;
  let total = lengths[first];
  while (first > 0 && total < windowSeconds) {
    first -= 1;
    total += lengths[first];
  }

  const lines = ['ffconcat version 1.0'];
  for (let i = first; i < chunks.length; i++) {
    lines.push(`file ${quote(chunks[i].path)}`);
    // Always set: without an inpoint the concat demuxer would count the
    // outpoint from the file's first packet, not from its timestamp 0
    lines.push(`inpoint ${inpoints[i].toFixed(6)}`);
    if (i < chunks.length - 1) {
      lines.push(`outpoint ${outpoints[i].toFixed(6)}`);
    }
  }

  // Wall time of the timeline's 0: the first chunk's first packet
  const startNs =
    chunks[first].startedAtNs + BigInt(Math.round(inpoints[first] * 1e9));
  const startWallMs = Number(startNs / 1_000_000n);
  const audioOffsetSeconds = audio
    ? seconds(startNs - audio.startedAtNs) -
      (audio.startSeconds ?? 0) +
      avOffsetMs / 1000
    : null;

  return {
    concat: `${lines.join('\n')}\n`,
    durationSeconds: total,
    startWallMs,
    audioOffsetSeconds,
    audioPath: audio?.path ?? null,
  };
}

/**
 * Input arguments reading the plan from `from` seconds into its timeline.
 * The concat list must have been written to `concatPath`. Video is input 0,
 * audio (if any) input 1.
 */
export function planInputArgs(
  plan: RecordingPlan,
  concatPath: string,
  from = 0,
): string[] {
  const args = ['-f', 'concat', '-safe', '0'];
  if (from > 0) args.push('-ss', from.toFixed(3));
  args.push('-i', concatPath);
  if (plan.audioPath !== null && plan.audioOffsetSeconds !== null) {
    const at = plan.audioOffsetSeconds + from;
    if (at >= 0) {
      if (at > 0) args.push('-ss', at.toFixed(3));
    } else {
      args.push('-itsoffset', (-at).toFixed(3));
    }
    args.push('-i', plan.audioPath);
  }
  return args;
}

function mapArgs(plan: RecordingPlan): string[] {
  const args = ['-map', '0:v:0'];
  if (plan.audioPath !== null) args.push('-map', '1:a:0');
  return args;
}

/**
 * The preview snapshot: the video copied as recorded, the audio cut to the
 * sample (re-encoded to Opus, which is cheap; a copied Opus cut would be off by
 * up to a packet). A WebM both players open.
 */
export function snapshotArgs(
  plan: RecordingPlan,
  concatPath: string,
  outputPath: string,
): string[] {
  return [
    '-v',
    'error',
    '-y',
    ...planInputArgs(plan, concatPath),
    ...mapArgs(plan),
    '-c:v',
    'copy',
    ...(plan.audioPath !== null ? ['-c:a', 'libopus', '-b:a', '160k'] : []),
    '-t',
    plan.durationSeconds.toFixed(3),
    '-avoid_negative_ts',
    'make_zero',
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
 * The clip: `[start, end)` of the plan's timeline, encoded to H.264 High +
 * AAC-LC MP4 with faststart. Read from the recording itself, not the preview
 * snapshot, so the audio is decoded once. The picture is scaled into a fixed
 * `width` x `height` (the largest the recording had), so a mid-share layer or
 * resolution change can't change the encoder's size.
 */
export function clipEncodeArgs(params: {
  plan: RecordingPlan;
  concatPath: string;
  startSeconds: number;
  endSeconds: number;
  width: number;
  height: number;
  settings: ReplayEncoderSettings;
  outputPath: string;
}): string[] {
  const { plan, concatPath, startSeconds, endSeconds, settings } = params;
  const width = Math.max(2, Math.floor(params.width / 2) * 2);
  const height = Math.max(2, Math.floor(params.height / 2) * 2);
  const enc = encoderArgs(settings);
  const fit =
    `scale=${width}:${height}:force_original_aspect_ratio=decrease,` +
    `pad=${width}:${height}:(ow-iw)/2:(oh-ih)/2`;
  return [
    '-v',
    'error',
    '-y',
    ...enc.global,
    ...planInputArgs(plan, concatPath, startSeconds),
    ...mapArgs(plan),
    '-vf',
    `${fit},${enc.filter}`,
    ...enc.video,
    ...(plan.audioPath !== null
      ? ['-c:a', 'aac', '-profile:a', 'aac_low', '-b:a', '160k', '-ac', '2']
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

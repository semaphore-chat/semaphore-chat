/**
 * Pure ffmpeg argument builders for passthrough replay recordings, shared by
 * the API (snapshot, stream copy) and the replay worker (clip encode).
 *
 * A passthrough session records:
 * - video as TrackEgress .webm chunks, each started before the previous one is
 *   stopped, so neighbours overlap by a few hundred milliseconds and every
 *   chunk starts on a keyframe;
 * - audio as TrackEgress .ogg chunks, rolled over with the video. (Egress
 *   v1.14 keeps a recording in its own tmp dir until it ends, so only
 *   finished files can be read.)
 *
 * LiveKit reports the wall-clock time of each file's timestamp 0
 * (`startedAtNs`): wall time of a packet = startedAtNs + pts. A file's first
 * packet can come after 0 (`startSeconds`, e.g. when the first keyframe was
 * late). The timeline built here starts at the first chunk's first frame:
 * - chunk i plays from its first packet (`inpoint`) until the next chunk's
 *   first packet (`outpoint`), so the splice lands on that packet (for video
 *   a keyframe). The two files overlap, and `joinSeconds` is where the next
 *   one starts in this one's timestamps:
 *   - video is recorded as sent, so the next chunk's first frame is in both
 *     files byte for byte (findJoin);
 *   - audio is re-encoded by the egress (each file is its own Opus stream),
 *     so the next chunk's start is found in this one by cross-correlating
 *     the decoded samples (findAudioJoin), and each file is decoded on its
 *     own and the samples are joined (a filter graph, not the concat
 *     demuxer, which would feed one decoder two streams);
 *   the wall times are only the fallback: they are off by up to about 20 ms,
 *   which shows as a repeated or skipped frame, or a click;
 * - the audio timeline is lined up once, at the start: its sample at time t
 *   is the one recorded at the same wall time as the video frame at t, after
 *   moving the video by avOffsetMs (separate egresses don't start their
 *   timelines at the same instant).
 */
import type { ReplayEncoderSettings } from './replay-recording.config';

export interface PlanChunk {
  /** Absolute path of the .webm / .ogg */
  path: string;
  startedAtNs: bigint;
  /** The file's own duration in seconds (ffprobe) */
  durationSeconds: number;
  /** Timestamp of the file's first packet (ffprobe start_time); default 0 */
  startSeconds?: number;
  /** Timestamp in this file of the next chunk's first packet (findJoin) */
  joinSeconds?: number | null;
}

/** A packet: its timestamp, whether it is a keyframe, a hash of its bytes. */
export interface PlanPacket {
  ptsSeconds: number;
  key: boolean;
  hash: string;
}

/**
 * Where the next chunk takes over from this one: the timestamp in `prev` of
 * the next chunk's first packet (for video a keyframe), matched by its bytes
 * and those of the `confirm` packets after it. When `expectedSeconds` (the
 * wall-time estimate) is given, the match nearest to it wins and a match
 * further than `maxOffsetSeconds` from it is refused (repeated packets, e.g.
 * silence or a still screen); otherwise the last match wins (the overlap is
 * at the end). Null when there is no match.
 */
export function findJoin(
  prev: PlanPacket[],
  next: PlanPacket[],
  options: {
    confirm?: number;
    expectedSeconds?: number;
    maxOffsetSeconds?: number;
  } = {},
): number | null {
  const confirm = options.confirm ?? 3;
  if (next.length === 0 || !next[0].key) return null;
  let best: number | null = null;
  for (let i = prev.length - 1; i >= 0; i--) {
    if (!prev[i].key || prev[i].hash !== next[0].hash) continue;
    let same = true;
    for (let k = 1; k < confirm && i + k < prev.length; k++) {
      if (k >= next.length || prev[i + k].hash !== next[k].hash) {
        same = false;
        break;
      }
    }
    if (!same) continue;
    const pts = prev[i].ptsSeconds;
    if (options.expectedSeconds === undefined) return pts;
    if (
      best === null ||
      Math.abs(pts - options.expectedSeconds) <
        Math.abs(best - options.expectedSeconds)
    ) {
      best = pts;
    }
  }
  if (
    best !== null &&
    options.expectedSeconds !== undefined &&
    Math.abs(best - options.expectedSeconds) >
      (options.maxOffsetSeconds ?? Infinity)
  ) {
    return null;
  }
  return best;
}

/**
 * Where an audio chunk starts in the previous one, by its samples: the
 * egress re-encodes audio, so the two files share no packets, but they hold
 * the same sound where they overlap. `prev` is mono 48 kHz PCM of the
 * previous chunk from `prevFromSeconds` (its timestamps); `next` the next
 * chunk's from its start. A stretch of `next` (from `leadSeconds`, skipping
 * the encoder's start-up) is found in `prev` by normalised cross-correlation,
 * first on 6-sample averages, then sample by sample. Returns the time in
 * `prev`'s timestamps of the next chunk's timestamp 0, or null when the
 * stretch is too quiet or no match is good enough (fall back to wall time).
 */
export function findAudioJoin(
  prev: Int16Array,
  prevFromSeconds: number,
  next: Int16Array,
  options: { leadSeconds?: number; templateSeconds?: number } = {},
): number | null {
  const rate = 48_000;
  const lead = Math.round((options.leadSeconds ?? 0.02) * rate);
  const size = Math.round((options.templateSeconds ?? 0.2) * rate);
  if (next.length < lead + size || prev.length < size) return null;
  const template = next.subarray(lead, lead + size);
  const energy = sumSquares(template);
  // Quieter than about -60 dBFS: nothing to match (silence)
  if (energy / size < 32 * 32) return null;

  // Coarse: both sides averaged over 6 samples (a low-pass, so a match
  // a few samples off the grid still scores), every 6 samples
  const coarsePrev = decimate(prev, 6);
  const coarseTemplate = decimate(template, 6);
  const best = 6 * bestOffset(coarsePrev, coarseTemplate, 0, Infinity).offset;
  // Fine: sample by sample around it
  const { offset: fine, score: fineScore } = bestOffset(
    prev,
    template,
    best - 12,
    best + 12,
  );
  if (fine < 0 || fineScore < 0.8) return null;
  return prevFromSeconds + (fine - lead) / rate;
}

function sumSquares(a: ArrayLike<number>): number {
  let e = 0;
  for (let i = 0; i < a.length; i++) e += a[i] * a[i];
  return e;
}

function decimate(a: ArrayLike<number>, factor: number): Float64Array {
  const out = new Float64Array(Math.floor(a.length / factor));
  for (let j = 0; j < out.length; j++) {
    let sum = 0;
    for (let k = 0; k < factor; k++) sum += a[j * factor + k];
    out[j] = sum / factor;
  }
  return out;
}

/** The offset in [from, to] where `template` best matches `signal` (normalised cross-correlation). */
function bestOffset(
  signal: ArrayLike<number>,
  template: ArrayLike<number>,
  from: number,
  to: number,
): { offset: number; score: number } {
  const t = sumSquares(template);
  let offset = -1;
  let score = -Infinity;
  const last = Math.min(to, signal.length - template.length);
  for (let o = Math.max(0, from); o <= last; o++) {
    let dot = 0;
    let e = 0;
    for (let i = 0; i < template.length; i++) {
      const v = signal[o + i];
      dot += v * template[i];
      e += v * v;
    }
    const sc = e > 0 && t > 0 ? dot / Math.sqrt(e * t) : 0;
    if (sc > score) {
      score = sc;
      offset = o;
    }
  }
  return { offset, score };
}

/** The wall-time estimate of where `next` starts in `prev`'s timestamps. */
export function wallJoinSeconds(prev: PlanChunk, next: PlanChunk): number {
  return (
    seconds(next.startedAtNs - prev.startedAtNs) + (next.startSeconds ?? 0)
  );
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
   * Seconds into the audio timeline (its parts joined) that line up with
   * the video timeline's 0; negative when the audio starts after it (the
   * audio is then delayed).
   */
  audioOffsetSeconds: number | null;
  /** The audio chunks' spans, joined in order to make the audio timeline */
  audioParts: AudioPart[] | null;
}

/** One audio chunk's span, in its own timestamps (`outSeconds` null: to its end). */
export interface AudioPart {
  path: string;
  inSeconds: number;
  outSeconds: number | null;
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
  /** Complete audio chunks in recording order (empty: no audio) */
  audio: PlanChunk[];
  windowSeconds: number;
  avOffsetMs: number;
}): RecordingPlan {
  const { chunks, audio, windowSeconds, avOffsetMs } = params;
  if (chunks.length === 0) {
    throw new Error('no complete video chunks');
  }

  const video = spans(chunks);
  let first = chunks.length - 1;
  let total = video.lengths[first];
  while (first > 0 && total < windowSeconds) {
    first -= 1;
    total += video.lengths[first];
  }

  // Wall time of the timeline's 0: the first chunk's first packet
  const startNs = chunks[first].startedAtNs + nanos(video.inpoints[first]);
  const startWallMs = Number(startNs / 1_000_000n);

  let audioParts: AudioPart[] | null = null;
  let audioOffsetSeconds: number | null = null;
  if (audio.length > 0) {
    const sound = spans(audio);
    // From the last audio chunk that started by the video's start (or the
    // first one, which then starts after it and is delayed)
    let from = 0;
    audio.forEach((chunk, i) => {
      if (chunk.startedAtNs + nanos(sound.inpoints[i]) <= startNs) from = i;
    });
    const audioStartNs = audio[from].startedAtNs + nanos(sound.inpoints[from]);
    audioParts = audio.slice(from).map((chunk, k) => ({
      path: chunk.path,
      inSeconds: sound.inpoints[from + k],
      outSeconds:
        from + k < audio.length - 1 ? sound.outpoints[from + k] : null,
    }));
    audioOffsetSeconds = seconds(startNs - audioStartNs) + avOffsetMs / 1000;
  }

  return {
    concat: concatList(chunks, first, video),
    durationSeconds: total,
    startWallMs,
    audioOffsetSeconds,
    audioParts,
  };
}

interface Spans {
  inpoints: number[];
  outpoints: number[];
  lengths: number[];
}

/**
 * Each chunk's span in its own timestamps: from its first packet until the
 * next chunk's first packet (or its end, for the last).
 */
function spans(chunks: PlanChunk[]): Spans {
  const inpoints = chunks.map((chunk) => chunk.startSeconds ?? 0);
  const outpoints = chunks.map((chunk, i) => {
    // ffprobe's duration counts from the first packet
    const end = inpoints[i] + chunk.durationSeconds;
    const next = chunks[i + 1];
    if (!next) return end;
    const nextFirst = chunk.joinSeconds ?? wallJoinSeconds(chunk, next);
    return Math.max(inpoints[i], Math.min(end, nextFirst));
  });
  return {
    inpoints,
    outpoints,
    lengths: chunks.map((_, i) => outpoints[i] - inpoints[i]),
  };
}

/** The ffconcat list of chunks[from..]. */
function concatList(chunks: PlanChunk[], from: number, span: Spans): string {
  const lines = ['ffconcat version 1.0'];
  for (let i = from; i < chunks.length; i++) {
    lines.push(`file ${quote(chunks[i].path)}`);
    // Always set: without an inpoint the concat demuxer would count the
    // outpoint from the file's first packet, not from its timestamp 0
    lines.push(`inpoint ${span.inpoints[i].toFixed(6)}`);
    if (i < chunks.length - 1) {
      lines.push(`outpoint ${span.outpoints[i].toFixed(6)}`);
    }
  }
  return `${lines.join('\n')}\n`;
}

function nanos(secondsValue: number): bigint {
  return BigInt(Math.round(secondsValue * 1e9));
}

function hasAudio(plan: RecordingPlan): boolean {
  return (
    plan.audioParts !== null &&
    plan.audioParts.length > 0 &&
    plan.audioOffsetSeconds !== null
  );
}

/**
 * Inputs, audio filter graph and stream maps reading `length` seconds of the
 * plan from `from` seconds into its timeline. The video concat list must
 * have been written to `concatPath`. Video is input 0; the audio parts the
 * stretch needs are inputs 1.., each trimmed to its span, joined, then cut
 * (or delayed) to line up with the video.
 */
export function planArgs(
  plan: RecordingPlan,
  concatPath: string,
  from: number,
  length: number,
): string[] {
  const args = ['-f', 'concat', '-safe', '0'];
  if (from > 0) args.push('-ss', from.toFixed(3));
  args.push('-i', concatPath);
  if (!hasAudio(plan)) return [...args, '-map', '0:v:0'];

  const parts = plan.audioParts!;
  const at = plan.audioOffsetSeconds! + from;
  // Each part's start on the audio timeline
  const starts: number[] = [];
  let t = 0;
  for (const part of parts) {
    starts.push(t);
    t += part.outSeconds === null ? Infinity : part.outSeconds - part.inSeconds;
  }
  const lengthOf = (i: number) =>
    i + 1 < parts.length ? starts[i + 1] - starts[i] : Infinity;
  const begin = Math.max(0, at);
  const end = at + length;
  let first = parts.findIndex((_, i) => starts[i] + lengthOf(i) > begin);
  if (first < 0) first = parts.length - 1;
  let last = first;
  while (last + 1 < parts.length && starts[last + 1] < end) last += 1;

  const chains: string[] = [];
  let labels = '';
  for (let i = first; i <= last; i++) {
    const k = i - first;
    const part = parts[i];
    args.push('-i', part.path);
    const trim =
      `start=${part.inSeconds.toFixed(6)}` +
      (part.outSeconds !== null ? `:end=${part.outSeconds.toFixed(6)}` : '');
    chains.push(`[${k + 1}:a:0]atrim=${trim},asetpts=PTS-STARTPTS[p${k}]`);
    labels += `[p${k}]`;
  }
  const n = last - first + 1;
  chains.push(
    n > 1 ? `${labels}concat=n=${n}:v=0:a=1[joined]` : `${labels}anull[joined]`,
  );
  chains.push(
    at >= 0
      ? `[joined]atrim=start=${(at - starts[first]).toFixed(6)},asetpts=PTS-STARTPTS[aud]`
      : `[joined]adelay=delays=${Math.round(-at * 1000)}:all=1[aud]`,
  );
  return [
    ...args,
    '-filter_complex',
    chains.join(';'),
    '-map',
    '0:v:0',
    '-map',
    '[aud]',
  ];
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
    ...planArgs(plan, concatPath, 0, plan.durationSeconds),
    '-c:v',
    'copy',
    ...(hasAudio(plan) ? ['-c:a', 'libopus', '-b:a', '160k'] : []),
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
    ...planArgs(plan, concatPath, startSeconds, endSeconds - startSeconds),
    '-vf',
    `${fit},${enc.filter}`,
    ...enc.video,
    ...(hasAudio(plan)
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

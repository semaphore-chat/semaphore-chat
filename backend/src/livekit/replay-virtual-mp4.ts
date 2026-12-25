/**
 * An MP4 over replay chunks without copying them: an index (`ftyp` and `moov`)
 * that points into the chunk files. A Matroska block holds exactly the bytes
 * of an MP4 sample, one frame per block, so the file is
 *
 *   ftyp, moov, mdat header, chunk 1 whole, chunk 2 whole, ...
 *
 * and the Matroska headers between the frames are bytes no sample points to.
 * A chunk without audio, among chunks with it, gets silent AAC frames put
 * into the layout between its video frames, about 0.1 s at a time: the
 * desktop player can find no picture after a seek when they lie further off.
 *
 * Pure: no files are read.
 */
import * as path from 'path';
import { AUDIO_TRACK, ChunkIndex, VIDEO_TRACK } from './replay-chunk-index';

/** A run of the virtual file after its head: from a chunk, or given bytes. */
export type Extent =
  /** `file` is a name in the snapshot's directory */
  | { at: number; length: number; file: string; from: number }
  /** `bytes` is base64 */
  | { at: number; length: number; bytes: string };

export interface VirtualMp4 {
  /** The first bytes of the file */
  head: Buffer;
  /** The rest, in order and without gaps, from head.length to size */
  layout: Extent[];
  size: number;
}

/** What of a RecordingPlan is used. */
export interface VirtualMp4Plan {
  entries: { path: string; durationSeconds: number }[];
}

const VIDEO_TIMESCALE = 90_000;
const AUDIO_TIMESCALE = 48_000;
const AAC_SAMPLES = 1024;
/** AAC-LC silence, 48 kHz stereo (the recorder's, see recorder/internal/aac) */
const SILENT_FRAME = Buffer.from([0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c]);
/** How far ahead of the video each run of silence reaches */
const SILENCE_AHEAD_SECONDS = 0.1;
/** How far audio may be from 1,024-sample steps and still keep them (2 ms) */
const AUDIO_SNAP = AUDIO_TIMESCALE * 0.002;
/** Audio that starts this close to its chunk's end is dropped */
const AUDIO_END_SECONDS = 0.004;
/** How far a chunk's first video may be before the previous chunk's last */
const VIDEO_OVERLAP_SECONDS = 0.1;
const MAX_DURATION_SECONDS = 6 * 3600;
const MAX_SAMPLES = 1_000_000;

interface Track {
  /** In the track's timescale, increasing */
  times: number[];
  /** Of each sample, from the start of the media data */
  offsets: number[];
  sizes: number[];
  /** 1-based numbers of the keyframes */
  keys: number[];
}

const emptyTrack = (): Track => ({
  times: [],
  offsets: [],
  sizes: [],
  keys: [],
});

function add(track: Track, time: number, offset: number, size: number) {
  track.times.push(time);
  track.offsets.push(offset);
  track.sizes.push(size);
}

/**
 * The virtual MP4 of a plan's chunks; `indexes[i]` is the index of
 * `plan.entries[i]`'s file.
 */
export function buildVirtualMp4(
  plan: VirtualMp4Plan,
  indexes: ChunkIndex[],
): VirtualMp4 {
  const { entries } = plan;
  if (entries.length === 0 || entries.length !== indexes.length) {
    throw new Error('one index for each chunk is needed');
  }
  const hasAudio = indexes.some((index) =>
    index.samples.some((s) => s.track === AUDIO_TRACK),
  );
  let count = 0;
  for (const [i, { durationSeconds }] of entries.entries()) {
    if (!(durationSeconds > 0 && durationSeconds <= MAX_DURATION_SECONDS)) {
      throw new Error(`bad chunk duration ${durationSeconds}`);
    }
    count += indexes[i].samples.length;
  }
  const total = entries.reduce((t, e) => t + e.durationSeconds, 0);
  if (total > MAX_DURATION_SECONDS || count > MAX_SAMPLES) {
    throw new Error('the recording is too long');
  }

  const video = emptyTrack();
  const audio = emptyTrack();
  const layout: Extent[] = [];
  /** Length of the media data so far */
  let length = 0;
  /** Start of the current chunk on the plan */
  let base = 0;
  /** The last video time as recorded (before any nudge) */
  let lastVideo = -Infinity;
  const addVideo = (seconds: number, offset: number, size: number) => {
    const time = Math.round(seconds * VIDEO_TIMESCALE);
    if (time < lastVideo - VIDEO_OVERLAP_SECONDS * VIDEO_TIMESCALE) {
      throw new Error('video times go backwards');
    }
    lastVideo = time;
    const previous = video.times.at(-1) ?? -1;
    add(video, Math.max(time, previous + 1), offset, size);
  };
  const addAudio = (time: number, offset: number, size: number) => {
    const previous = audio.times.at(-1);
    if (previous !== undefined) {
      if (Math.abs(time - (previous + AAC_SAMPLES)) <= AUDIO_SNAP) {
        time = previous + AAC_SAMPLES;
      }
      // Overlaps the previous chunk's audio altogether
      if (time <= previous) return;
    }
    add(audio, time, offset, size);
  };

  for (const [i, entry] of entries.entries()) {
    const { samples, size } = indexes[i];
    const file = path.basename(entry.path);
    const duration = entry.durationSeconds;
    /** Bytes of the chunk already in the layout */
    let from = 0;
    const take = (to: number) => {
      if (to <= from) return;
      layout.push({ at: length, length: to - from, file, from });
      length += to - from;
      from = to;
    };
    /** Where a byte of the chunk is, once everything before `from` is taken */
    const where = (offset: number) => length + (offset - from);
    const silent = hasAudio && !samples.some((s) => s.track === AUDIO_TRACK);

    // Silence: the frames of the chunk that have been given to a second
    let filled = 0;
    const frames = Math.ceil(
      ((duration - AUDIO_END_SECONDS) * AUDIO_TIMESCALE) / AAC_SAMPLES,
    );
    const start = Math.round(base * AUDIO_TIMESCALE);
    /** Append silent frames for the audio up to `until` s of the chunk */
    const fill = (until: number) => {
      let count = 0;
      for (
        ;
        filled < frames && (filled * AAC_SAMPLES) / AUDIO_TIMESCALE < until;
        filled++, count++
      ) {
        addAudio(
          start + filled * AAC_SAMPLES,
          length + count * SILENT_FRAME.length,
          SILENT_FRAME.length,
        );
      }
      if (count === 0) return;
      const bytes = Buffer.alloc(count * SILENT_FRAME.length, SILENT_FRAME);
      layout.push({
        at: length,
        length: bytes.length,
        bytes: bytes.toString('base64'),
      });
      length += bytes.length;
    };

    for (const s of samples) {
      if (s.track === VIDEO_TRACK) {
        if (silent && (filled * AAC_SAMPLES) / AUDIO_TIMESCALE <= s.ms / 1000) {
          take(s.offset);
          fill(s.ms / 1000 + SILENCE_AHEAD_SECONDS);
        }
        addVideo(base + s.ms / 1000, where(s.offset), s.size);
        if (s.key) video.keys.push(video.times.length);
      } else if (s.ms / 1000 < duration - AUDIO_END_SECONDS) {
        addAudio(
          Math.round((base + s.ms / 1000) * AUDIO_TIMESCALE),
          where(s.offset),
          s.size,
        );
      }
    }
    if (silent && filled > 0) {
      take(size); // what is left of the chunk first: its frames are placed
      fill(Infinity);
    }
    take(size);
    base += duration;
  }
  if (video.times.length === 0) throw new Error('no video');

  const { avcC, width, height } = indexes[0];
  const tracks = [
    trak(1, video, VIDEO_TIMESCALE, total, { avcC, width, height }),
    ...(audio.times.length ? [trak(2, audio, AUDIO_TIMESCALE, total)] : []),
  ];
  const ftyp = box(
    'ftyp',
    Buffer.from('isom'),
    u32(512),
    Buffer.from('isomiso2avc1mp41'),
  );
  const moov = (headLength: number, large: boolean) =>
    box(
      'moov',
      box(
        'mvhd',
        u32(0, 0, 0, 1000, Math.round(total * 1000), 0x10000),
        u16(0x100, 0),
        u32(0, 0),
        MATRIX,
        Buffer.alloc(24),
        u32(tracks.length + 1),
      ),
      ...tracks.map((t) => t(headLength, large)),
    );
  const mdatHeader = 16;
  let large = false;
  let headLength = ftyp.length + moov(0, large).length + mdatHeader;
  // co64 only when an offset may not fit 32 bits
  if (headLength + length > 0xffffffff) {
    large = true;
    headLength = ftyp.length + moov(0, large).length + mdatHeader;
  }
  const size = headLength + length;
  if (!Number.isSafeInteger(size)) throw new Error('the recording is too big');
  const mdat = Buffer.alloc(mdatHeader);
  mdat.writeUInt32BE(1, 0);
  mdat.write('mdat', 4, 'latin1');
  mdat.writeBigUInt64BE(BigInt(mdatHeader + length), 8);
  for (const extent of layout) extent.at += headLength;
  return {
    head: Buffer.concat([ftyp, moov(headLength, large), mdat]),
    layout,
    size,
  };
}

// MP4 boxes (ISO 14496-12)

function u32(...values: number[]): Buffer {
  const b = Buffer.alloc(4 * values.length);
  values.forEach((v, i) => b.writeUInt32BE(v, 4 * i));
  return b;
}

function u16(...values: number[]): Buffer {
  const b = Buffer.alloc(2 * values.length);
  values.forEach((v, i) => b.writeUInt16BE(v, 2 * i));
  return b;
}

function box(type: string, ...content: Buffer[]): Buffer {
  const length = content.reduce((n, c) => n + c.length, 8);
  return Buffer.concat(
    [u32(length), Buffer.from(type, 'latin1'), ...content],
    length,
  );
}

/** A full box of version 0 with a count and then 32-bit values. */
function table(
  type: string,
  count: number,
  values: number[],
  ...before: number[]
): Buffer {
  const b = Buffer.alloc(4 * values.length);
  for (let i = 0; i < values.length; i++) b.writeUInt32BE(values[i], 4 * i);
  return box(type, u32(0, ...before, count), b);
}

const MATRIX = u32(0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000);

/** ES descriptor: AAC-LC, 48 kHz stereo (AudioSpecificConfig 11 90) */
const ESDS = Buffer.from([
  3, 25, 0, 2, 0, 4, 17, 0x40, 0x15, 0, 0, 0, 0, 2, 0x71, 0, 0, 2, 0x71, 0, 5,
  2, 0x11, 0x90, 6, 1, 2,
]);

interface Picture {
  avcC: Buffer;
  width: number;
  height: number;
}

/**
 * A `trak` box, given the head's length (where the media data starts) and
 * whether chunk offsets are 64-bit. One sample per MP4 chunk. Video when
 * `picture` is given.
 */
function trak(
  id: number,
  track: Track,
  timescale: number,
  total: number,
  picture?: Picture,
): (headLength: number, large: boolean) => Buffer {
  const { times, offsets, sizes, keys } = track;
  const count = times.length;
  // The last sample ends at the plan's end
  const end = Math.round(total * timescale);
  const stts: number[] = [];
  let media = 0;
  for (let i = 0; i < count; i++) {
    const delta =
      (i + 1 < count ? times[i + 1] : Math.max(end, times[i] + 1)) - times[i];
    media += delta;
    if (stts.length && stts[stts.length - 1] === delta) {
      stts[stts.length - 2]++;
    } else {
      stts.push(1, delta);
    }
  }
  const duration = Math.round((media / timescale) * 1000);
  // A track that starts late gets an empty edit first
  const lead = Math.round((times[0] / timescale) * 1000);

  const entry = picture
    ? box(
        'avc1',
        Buffer.alloc(6),
        u16(1),
        Buffer.alloc(16),
        u16(picture.width, picture.height),
        u32(0x480000, 0x480000, 0),
        u16(1),
        Buffer.alloc(32),
        u16(24, 0xffff),
        box('avcC', picture.avcC),
      )
    : box(
        'mp4a',
        Buffer.alloc(6),
        u16(1),
        Buffer.alloc(8),
        u16(2, 16, 0, 0),
        u32(AUDIO_TIMESCALE * 0x10000),
        box('esds', u32(0), ESDS),
      );
  const tkhd = box(
    'tkhd',
    u32(3, 0, 0, id, 0, lead + duration, 0, 0),
    u16(0, picture ? 0 : 1, picture ? 0 : 0x100, 0),
    MATRIX,
    picture
      ? u32(picture.width * 0x10000, picture.height * 0x10000)
      : u32(0, 0),
  );
  const edits = lead
    ? [lead, 0xffffffff, 0x10000, duration, 0, 0x10000]
    : [duration, 0, 0x10000];
  const edts = box('edts', table('elst', edits.length / 3, edits));
  const mdhd = box('mdhd', u32(0, 0, 0, timescale, media), u16(0x55c4, 0));
  const hdlr = box(
    'hdlr',
    u32(0, 0),
    Buffer.from(picture ? 'vide' : 'soun'),
    u32(0, 0, 0),
    Buffer.alloc(1),
  );
  const mediaHeader = picture
    ? box('vmhd', u32(1), Buffer.alloc(8))
    : box('smhd', u32(0, 0));
  const dinf = box('dinf', box('dref', u32(0, 1), box('url ', u32(1))));
  const tables = [
    box('stsd', u32(0, 1), entry),
    table('stts', stts.length / 2, stts),
    ...(picture ? [table('stss', keys.length, keys)] : []),
    table('stsc', 1, [1, 1, 1]),
    table('stsz', count, sizes, 0),
  ];

  return (headLength, large) => {
    let chunkOffsets: Buffer;
    if (large) {
      const b = Buffer.alloc(8 * count);
      for (let i = 0; i < count; i++) {
        b.writeBigUInt64BE(BigInt(offsets[i] + headLength), 8 * i);
      }
      chunkOffsets = box('co64', u32(0, count), b);
    } else {
      const b = Buffer.alloc(4 * count);
      // Modulo 2^32 only while sizing a head that then turns out to need co64
      for (let i = 0; i < count; i++) {
        b.writeUInt32BE((offsets[i] + headLength) >>> 0, 4 * i);
      }
      chunkOffsets = box('stco', u32(0, count), b);
    }
    return box(
      'trak',
      tkhd,
      edts,
      box(
        'mdia',
        mdhd,
        hdlr,
        box('minf', mediaHeader, dinf, box('stbl', ...tables, chunkOffsets)),
      ),
    );
  };
}

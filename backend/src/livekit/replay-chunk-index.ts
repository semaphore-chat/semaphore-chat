/**
 * Where each frame of a replay chunk is: read from the recorder's index
 * (c-<seq>.idx, format in recorder/internal/webm/index.go), or, where that is
 * missing, short or wrong, by walking the Matroska file.
 *
 * Chunks and indexes are untrusted: every offset, size, time and count is
 * checked before it is used or allocated from.
 */
import { randomUUID } from 'crypto';
import { promises as fs } from 'fs';
import type { FileHandle } from 'fs/promises';

export const VIDEO_TRACK = 1;
export const AUDIO_TRACK = 2;

/** One frame of a chunk. */
export interface ChunkSample {
  /** Of the frame's bytes in the chunk file */
  offset: number;
  size: number;
  /** From the chunk's start */
  ms: number;
  track: typeof VIDEO_TRACK | typeof AUDIO_TRACK;
  key: boolean;
}

export interface ChunkIndex {
  /** In file order; per track, times don't go backwards */
  samples: ChunkSample[];
  /** The video's decoder configuration (AVCDecoderConfigurationRecord) */
  avcC: Buffer;
  width: number;
  height: number;
  /** Bytes of the file that are used: up to the end of the last sample */
  size: number;
  /** True when the whole chunk had to be walked (no usable index) */
  walked: boolean;
}

export interface ReadChunkIndexOptions {
  /**
   * The chunk is still being written: only what is indexed is used, and no
   * index is stored.
   */
  open?: boolean;
  /**
   * Of an open chunk, also take the whole frames written after the last
   * indexed one (for a capture, which wants the newest seconds).
   */
  tail?: boolean;
  /** The chunk's index, when it isn't beside `file` (see chunkIndexPath) */
  indexPath?: string;
}

const HEADER = Buffer.from('SRIDX\x00\x00\x01', 'latin1');
const RECORD_SIZE = 20;
/** Far above any chunk: 30 s at 240 fps with audio is under 9,000 frames */
const MAX_SAMPLES = 100_000;
const MAX_MS = 60 * 60 * 1000;
const MAX_DIMENSION = 16_384;
/** The track header is within this many bytes of the start */
const HEAD_BYTES = 4096;
/** Chunks read at once by readChunkIndexes */
const PARALLEL_CHUNKS = 4;
/** 1024 samples at 48 kHz */
const AAC_FRAME_SECONDS = 1024 / 48000;
/** What the walk reads at a time: element headers, between skipped frames */
const WALK_WINDOW = 512;

const ID_EBML_SEGMENT = 0x18538067;
const ID_CLUSTER = 0x1f43b675;
const ID_TRACKS = 0x1654ae6b;
const ID_TRACK_ENTRY = 0xae;
const ID_TRACK_NUMBER = 0xd7;
const ID_CODEC_PRIVATE = 0x63a2;
const ID_VIDEO = 0xe0;
const ID_PIXEL_WIDTH = 0xb0;
const ID_PIXEL_HEIGHT = 0xba;
const ID_TIMECODE = 0xe7;
const ID_SIMPLE_BLOCK = 0xa3;

/** The index belonging to a chunk file, finished (.mkv) or open (.part). */
export function chunkIndexPath(file: string): string {
  return `${file.replace(/\.part$/, '').replace(/\.mkv$/, '')}.idx`;
}

/**
 * The samples of one chunk. Throws when the chunk can't be used: no readable
 * track header or no video frame, or (from the file system) not there.
 *
 * A finished chunk that had no index gets one, written beside it.
 */
export async function readChunkIndex(
  file: string,
  options: ReadChunkIndexOptions = {},
): Promise<ChunkIndex> {
  const indexPath = options.indexPath ?? chunkIndexPath(file);
  const handle = await fs.open(file, 'r');
  try {
    const stat = await handle.stat();
    const fileSize = stat.size;
    const head = await readHead(handle, fileSize);
    const index = await readIndexFile(indexPath);
    let samples: ChunkSample[] | null = null;
    if (
      index.records &&
      (await usable(handle, index.records, head, fileSize, options.open))
    ) {
      samples = index.records;
      if (!options.open) {
        const last = samples[samples.length - 1];
        const cluster = await clusterOf(handle, last);
        try {
          await walk(
            handle,
            fileSize,
            head,
            last.offset + last.size,
            cluster!,
            samples,
          );
        } catch {
          samples = null; // the index misled it: go by the file alone
        }
      }
    }
    const walked = samples === null;
    if (!samples) {
      samples = [];
      await walk(handle, fileSize, head, 0, 0, samples);
    } else if (options.open && options.tail) {
      const indexed = samples.length;
      const last = samples.at(-1);
      try {
        await walk(
          handle,
          fileSize,
          head,
          last ? last.offset + last.size : 0,
          last ? (await clusterOf(handle, last))! : 0,
          samples,
        );
      } catch {
        samples.length = indexed;
      }
    }
    if (!samples.some((s) => s.track === VIDEO_TRACK)) {
      throw new Error('no video frames in the chunk');
    }
    if (walked && index.missing && !options.open) {
      await storeIndex(indexPath, samples);
    }
    const last = samples[samples.length - 1];
    return {
      samples,
      avcC: head.avcC,
      width: head.width,
      height: head.height,
      size: last.offset + last.size,
      walked,
    };
  } finally {
    await handle.close();
  }
}

/** readChunkIndex for several chunks, a few at a time; results in order. */
export async function readChunkIndexes(
  chunks: ({ file: string } & ReadChunkIndexOptions)[],
): Promise<PromiseSettledResult<ChunkIndex>[]> {
  const results: PromiseSettledResult<ChunkIndex>[] = [];
  let next = 0;
  const worker = async () => {
    while (next < chunks.length) {
      const i = next++;
      const { file, ...options } = chunks[i];
      try {
        results[i] = {
          status: 'fulfilled',
          value: await readChunkIndex(file, options),
        };
      } catch (error) {
        results[i] = { status: 'rejected', reason: error as Error };
      }
    }
  };
  await Promise.all(Array.from({ length: PARALLEL_CHUNKS }, worker));
  return results;
}

/**
 * A chunk's length from its frames, for one the recorder reported none for
 * (open, or recovered after a crash): the last video time plus the median
 * frame step.
 */
export function chunkDurationSeconds(index: ChunkIndex): number {
  const times = index.samples
    .filter((s) => s.track === VIDEO_TRACK)
    .map((s) => s.ms);
  const steps = times.slice(1).map((t, i) => t - times[i]);
  steps.sort((a, b) => a - b);
  const step = steps[steps.length >> 1] || 33;
  return (times[times.length - 1] + step) / 1000;
}

/**
 * The open chunk's length: the later of its last video and its last audio end
 * (the video of a still screen can stop while the audio goes on).
 */
export function openChunkDurationSeconds(index: ChunkIndex): number {
  const audio = index.samples.findLast((s) => s.track === AUDIO_TRACK);
  return Math.max(
    chunkDurationSeconds(index),
    audio ? audio.ms / 1000 + AAC_FRAME_SECONDS : 0,
  );
}

interface Head {
  avcC: Buffer;
  width: number;
  height: number;
  hasAudio: boolean;
  /** No frame starts before this */
  end: number;
}

interface Element {
  id: number;
  /** Length of the id and size fields */
  header: number;
  /** -1: unknown */
  size: number;
}

/** An EBML variable-length integer at `at`; null if it isn't one, whole. */
function vint(b: Buffer, at: number, max: number, keepMarker: boolean) {
  const first = b[at];
  if (first === undefined || first === 0) return null;
  const length = Math.clz32(first) - 23;
  if (length > max || at + length > b.length) return null;
  const mask = 0xff >> length;
  let value = keepMarker ? first : first & mask;
  let unknown = !keepMarker && value === mask;
  for (let i = 1; i < length; i++) {
    value = value * 256 + b[at + i];
    unknown &&= b[at + i] === 0xff;
  }
  if (!unknown && !Number.isSafeInteger(value)) return null;
  return { length, value: unknown ? -1 : value };
}

function element(b: Buffer, at: number): Element | null {
  const id = vint(b, at, 4, true);
  if (!id) return null;
  const size = vint(b, at + id.length, 8, false);
  if (!size) return null;
  return { id: id.value, header: id.length + size.length, size: size.value };
}

function uint(b: Buffer): number {
  if (b.length > 8) throw new Error('integer too long');
  let value = 0;
  for (const byte of b) value = value * 256 + byte;
  return value;
}

/** The children of a master element whose content is all of `b`. */
function children(b: Buffer): { id: number; data: Buffer }[] {
  const found: { id: number; data: Buffer }[] = [];
  for (let at = 0; at < b.length;) {
    const e = element(b, at);
    if (!e || e.size < 0 || at + e.header + e.size > b.length) {
      throw new Error('bad track header');
    }
    at += e.header;
    found.push({ id: e.id, data: b.subarray(at, at + e.size) });
    at += e.size;
  }
  return found;
}

async function readAt(
  handle: FileHandle,
  position: number,
  length: number,
): Promise<Buffer> {
  const buffer = Buffer.alloc(length);
  let have = 0;
  while (have < length) {
    const { bytesRead } = await handle.read(
      buffer,
      have,
      length - have,
      position + have,
    );
    if (bytesRead === 0) break;
    have += bytesRead;
  }
  return buffer.subarray(0, have);
}

async function readHead(handle: FileHandle, fileSize: number): Promise<Head> {
  const b = await readAt(handle, 0, Math.min(HEAD_BYTES, fileSize));
  let at = 0;
  let tracks: Buffer | null = null;
  while (!tracks) {
    const e = element(b, at);
    if (!e || e.id === ID_CLUSTER) throw new Error('no track header');
    at += e.header;
    if (e.id === ID_EBML_SEGMENT) continue;
    if (e.size < 0 || at + e.size > b.length) {
      throw new Error('bad track header');
    }
    if (e.id === ID_TRACKS) tracks = b.subarray(at, at + e.size);
    at += e.size;
  }
  let avcC: Buffer | undefined;
  let width = 0;
  let height = 0;
  let hasAudio = false;
  for (const entry of children(tracks)) {
    if (entry.id !== ID_TRACK_ENTRY) continue;
    const fields = children(entry.data);
    const field = (id: number) => fields.find((f) => f.id === id)?.data;
    const number = uint(field(ID_TRACK_NUMBER) ?? Buffer.alloc(0));
    if (number === AUDIO_TRACK) hasAudio = true;
    if (number !== VIDEO_TRACK) continue;
    avcC = field(ID_CODEC_PRIVATE);
    for (const f of children(field(ID_VIDEO) ?? Buffer.alloc(0))) {
      if (f.id === ID_PIXEL_WIDTH) width = uint(f.data);
      if (f.id === ID_PIXEL_HEIGHT) height = uint(f.data);
    }
  }
  if (!avcC || avcC.length < 7 || avcC[0] !== 1) {
    throw new Error('no H.264 configuration');
  }
  if (![width, height].every((n) => n >= 1 && n <= MAX_DIMENSION)) {
    throw new Error('bad picture size');
  }
  return { avcC: Buffer.from(avcC), width, height, hasAudio, end: at };
}

/**
 * The records of an index, without the torn last one. `records` is null when
 * there is no index (`missing`) or it isn't one this code reads.
 */
async function readIndexFile(
  indexPath: string,
): Promise<{ records: ChunkSample[] | null; missing: boolean }> {
  const bad = { records: null, missing: false };
  let data: Buffer;
  try {
    const handle = await fs.open(indexPath, 'r');
    try {
      const { size } = await handle.stat();
      if (size > HEADER.length + RECORD_SIZE * (MAX_SAMPLES + 1)) return bad;
      data = await readAt(handle, 0, size);
    } finally {
      await handle.close();
    }
  } catch (error) {
    const missing = (error as NodeJS.ErrnoException).code === 'ENOENT';
    return { records: null, missing };
  }
  if (!data.subarray(0, HEADER.length).equals(HEADER)) return bad;
  const count = Math.floor((data.length - HEADER.length) / RECORD_SIZE);
  if (count > MAX_SAMPLES) return bad;
  const records: ChunkSample[] = [];
  for (let i = 0; i < count; i++) {
    const at = HEADER.length + i * RECORD_SIZE;
    records.push({
      offset: Number(data.readBigUInt64LE(at)),
      size: data.readUInt32LE(at + 8),
      ms: data.readUInt32LE(at + 12),
      track: data[at + 16] as ChunkSample['track'],
      key: (data[at + 17] & 1) === 1,
    });
  }
  return { records, missing: false };
}

/**
 * Check an index's records against the chunk, and drop those from the first
 * that ends past the file (not yet visible here, or cut off). False: the
 * index is wrong, or lists nothing of a finished chunk. (Of an open chunk
 * only indexed frames are used, so none indexed is none.)
 */
async function usable(
  handle: FileHandle,
  records: ChunkSample[],
  head: Head,
  fileSize: number,
  open = false,
): Promise<boolean> {
  let end = head.end;
  const times = [0, 0, 0];
  for (let i = 0; i < records.length; i++) {
    const { offset, size, ms, track } = records[i];
    if (track !== VIDEO_TRACK && !(track === AUDIO_TRACK && head.hasAudio)) {
      return false;
    }
    if (offset < end || size === 0 || ms < times[track] || ms > MAX_MS) {
      return false;
    }
    if (offset + size > fileSize) {
      records.length = i;
      break;
    }
    end = offset + size;
    times[track] = ms;
  }
  if (records.length === 0) return open;
  // The block header in front of the last frame must say the same
  return (await clusterOf(handle, records[records.length - 1])) !== null;
}

/**
 * The time of the cluster a sample is in, from the SimpleBlock header in front
 * of its bytes; null if there is no header that matches the sample.
 */
async function clusterOf(
  handle: FileHandle,
  sample: ChunkSample,
): Promise<number | null> {
  // Id (1), size (1-8), track (1), time in the cluster (2), flags (1)
  const from = Math.max(0, sample.offset - 13);
  const b = await readAt(handle, from, sample.offset - from);
  const block = b.length - 4;
  if (block < 0 || b[block] !== (0x80 | sample.track)) return null;
  if (b[block + 3] & 0x06) return null;
  for (let length = 1; length <= 8 && block - length >= 1; length++) {
    if (b[block - length - 1] !== ID_SIMPLE_BLOCK) continue;
    const size = vint(b, block - length, 8, false);
    if (size?.length !== length || size.value !== sample.size + 4) continue;
    const cluster = sample.ms - b.readInt16BE(block + 1);
    return cluster >= 0 ? cluster : null;
  }
  return null;
}

/**
 * Append to `samples` the frames of the complete SimpleBlocks from `position`
 * on. Ends at the end of the file or at the first thing that isn't a whole
 * element (cut off, or not written yet). Throws on times going backwards and
 * on absurd counts.
 */
async function walk(
  handle: FileHandle,
  fileSize: number,
  head: Head,
  position: number,
  cluster: number,
  samples: ChunkSample[],
): Promise<void> {
  const times = [0, 0, 0];
  for (const s of samples) times[s.track] = s.ms;
  let window: Buffer = Buffer.alloc(0);
  let windowAt = 0;
  /** `length` bytes at `at` (fewer at the end of the file) */
  const bytes = async (at: number, length: number) => {
    if (at < windowAt || at + length > windowAt + window.length) {
      windowAt = at;
      window = await readAt(
        handle,
        at,
        Math.max(0, Math.min(WALK_WINDOW, fileSize - at)),
      );
    }
    return window.subarray(at - windowAt, at - windowAt + length);
  };
  let at = position;
  while (at < fileSize) {
    const e = element(await bytes(at, 12), 0);
    if (!e) return;
    const data = at + e.header;
    if (e.id === ID_EBML_SEGMENT || e.id === ID_CLUSTER) {
      at = data;
      continue;
    }
    if (e.size < 0 || data + e.size > fileSize) return;
    if (e.id === ID_TIMECODE) {
      if (e.size > 8) return;
      cluster = uint(await bytes(data, e.size));
    } else if (e.id === ID_SIMPLE_BLOCK) {
      if (e.size <= 4) return;
      const b = await bytes(data, 4);
      const track = b[0] & 0x7f;
      if (
        !(b[0] & 0x80) ||
        b[3] & 0x06 || // laced
        !(track === VIDEO_TRACK || (track === AUDIO_TRACK && head.hasAudio))
      ) {
        return;
      }
      // As the recorder indexes it
      const ms = Math.max(0, cluster + b.readInt16BE(1));
      if (ms < times[track] || ms > MAX_MS) {
        throw new Error('bad frame time in the chunk');
      }
      if (samples.length >= MAX_SAMPLES) {
        throw new Error('too many frames in the chunk');
      }
      times[track] = ms;
      samples.push({
        offset: data + 4,
        size: e.size - 4,
        ms,
        track,
        key: (b[3] & 0x80) !== 0,
      });
    }
    at = data + e.size;
  }
}

/** Best effort: without it the chunk is walked again next time. */
async function storeIndex(
  indexPath: string,
  samples: ChunkSample[],
): Promise<void> {
  const data = Buffer.alloc(HEADER.length + samples.length * RECORD_SIZE);
  HEADER.copy(data);
  samples.forEach((s, i) => {
    const at = HEADER.length + i * RECORD_SIZE;
    data.writeBigUInt64LE(BigInt(s.offset), at);
    data.writeUInt32LE(s.size, at + 8);
    data.writeUInt32LE(s.ms, at + 12);
    data[at + 16] = s.track;
    data[at + 17] = s.key ? 1 : 0;
  });
  const temporary = `${indexPath}.${randomUUID()}.tmp`;
  try {
    await fs.writeFile(temporary, data, { flag: 'wx' });
    await fs.rename(temporary, indexPath);
  } catch {
    await fs.rm(temporary, { force: true }).catch(() => undefined);
  }
}

/**
 * The replay preview's virtual MP4 over chunks the recorder wrote, against
 * FFmpeg: packet for packet the same video as FFmpeg's own concat copy.
 */
import { execFile } from 'child_process';
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import { promisify } from 'util';
import { runFfmpeg } from '@/livekit/ffmpeg-exec';
import {
  chunkDurationSeconds,
  chunkIndexPath,
  readChunkIndex,
} from '@/livekit/replay-chunk-index';
import { concatList, RecordingPlan } from '@/livekit/replay-media';
import { buildVirtualMp4, VirtualMp4 } from '@/livekit/replay-virtual-mp4';

const FIXTURES = path.join(__dirname, 'fixtures/replay-chunks');

interface Packet {
  codec_type: 'video' | 'audio';
  pts_time: string;
  size: string;
  flags: string;
  data_hash: string;
}

async function packets(file: string): Promise<Packet[]> {
  const { stdout } = await promisify(execFile)(
    'ffprobe',
    [
      '-v',
      'error',
      '-show_packets',
      '-show_data_hash',
      'md5',
      '-show_entries',
      'packet=codec_type,pts_time,size,flags,data_hash',
      '-of',
      'json',
      file,
    ],
    { maxBuffer: 64 * 1024 * 1024 },
  );
  return (JSON.parse(stdout) as { packets: Packet[] }).packets;
}

const of = (all: Packet[], type: Packet['codec_type']) =>
  all.filter((p) => p.codec_type === type);

/** Same bytes and flags, at the same times give or take `tolerance` s */
function expectSame(actual: Packet[], expected: Packet[], tolerance: number) {
  const content = (p: Packet) => `${p.size} ${p.flags} ${p.data_hash}`;
  expect(actual.length).toBeGreaterThan(0);
  expect(actual.map(content)).toEqual(expected.map(content));
  actual.forEach((p, i) => {
    expect(
      Math.abs(Number(p.pts_time) - Number(expected[i].pts_time)),
    ).toBeLessThanOrEqual(tolerance);
  });
}

describe('Replay virtual preview (e2e)', () => {
  let dir: string;
  let files = 0;

  beforeEach(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-virtual-'));
    for (const name of await fs.readdir(FIXTURES)) {
      await fs.copyFile(path.join(FIXTURES, name), path.join(dir, name));
    }
  });

  afterEach(async () => {
    await fs.rm(dir, { recursive: true, force: true });
  });

  const chunk = (seq: number) => path.join(dir, `c-00000${seq}.mkv`);

  async function plan(chunks: number[]) {
    const indexes = await Promise.all(
      chunks.map((seq) => readChunkIndex(chunk(seq))),
    );
    const entries = chunks.map((seq) => ({
      seq,
      path: chunk(seq),
      durationSeconds: 2,
      segment: 0,
      needsSilence: false,
    }));
    return { entries, indexes };
  }

  /** The virtual file, written out */
  async function materialize(mp4: VirtualMp4, holes = [0, 0]): Promise<string> {
    const output = path.join(dir, `virtual-${files++}.mp4`);
    const out = await fs.open(output, 'w');
    try {
      await out.write(mp4.head, 0, mp4.head.length, 0);
      for (const e of mp4.layout) {
        if ('bytes' in e) {
          const bytes = Buffer.from(e.bytes, 'base64');
          await out.write(bytes, 0, bytes.length, e.at);
          continue;
        }
        const source = await fs.open(path.join(dir, e.file), 'r');
        try {
          // All but the sparse part of a chunk, which stays a hole
          for (const [from, to] of [
            [e.from, Math.min(e.from + e.length, holes[0] || Infinity)],
            [Math.max(e.from, holes[1]), holes[1] ? e.from + e.length : 0],
          ]) {
            if (to <= from) continue;
            const b = Buffer.alloc(to - from);
            await source.read(b, 0, b.length, from);
            await out.write(b, 0, b.length, e.at + from - e.from);
          }
        } finally {
          await source.close();
        }
      }
      await out.truncate(mp4.size);
    } finally {
      await out.close();
    }
    return output;
  }

  async function reference(entries: RecordingPlan['entries']) {
    const list = path.join(dir, 'plan.ffconcat');
    const output = path.join(dir, 'reference.mp4');
    await fs.writeFile(list, concatList({ entries } as RecordingPlan));
    await runFfmpeg(
      ['-v', 'error', '-y', '-f', 'concat', '-safe', '0', '-i', list].concat([
        '-map',
        '0:v:0',
        '-map',
        '0:a:0',
        '-c',
        'copy',
        output,
      ]),
      { timeoutMs: 60_000 },
    );
    return output;
  }

  /** Decodes without a complaint */
  async function decodes(file: string) {
    const { stderr } = await promisify(execFile)('ffmpeg', [
      '-v',
      'error',
      '-i',
      file,
      '-f',
      'null',
      '-',
    ]);
    expect(stderr).toBe('');
  }

  it.each([
    ['plain', [0, 1]],
    ['a size change', [0, 2, 1]],
    ['a chunk missing', [0, 4]],
    ['late audio', [4, 1]],
    ['late audio in the middle', [0, 4, 1]],
  ])("has FFmpeg's own packets: %s", async (_, chunks) => {
    const { entries, indexes } = await plan(chunks);

    const file = await materialize(buildVirtualMp4({ entries }, indexes));

    const actual = await packets(file);
    const expected = await packets(await reference(entries));
    expectSame(of(actual, 'video'), of(expected, 'video'), 1e-6);
    expectSame(of(actual, 'audio'), of(expected, 'audio'), 0.0002);
    await decodes(file);
  });

  it('keeps the video of a chunk without audio, and covers it with silence', async () => {
    const { entries, indexes } = await plan([0, 3, 1]);

    const file = await materialize(buildVirtualMp4({ entries }, indexes));

    const actual = await packets(file);
    const video = of(actual, 'video');
    const source = await packets(chunk(3));
    expectSame(
      video.slice(60, 120),
      source.map((p) => ({ ...p, pts_time: String(Number(p.pts_time) + 2) })),
      0.001,
    );
    const audio = of(actual, 'audio').map((p) => Number(p.pts_time));
    // From the silent chunk's start into the next chunk (the fixtures' own
    // audio stops a frame short of their end)
    const covered = audio.filter((t) => t >= 2 && t < 4.5);
    expect(covered[0]).toBe(2);
    const gaps = covered.slice(1).map((t, i) => t - covered[i]);
    expect(Math.max(...gaps)).toBeLessThanOrEqual(1024 / 48000 + 0.002);
    expect(audio.at(-1)!).toBeGreaterThan(5.9);
    const silent = of(actual, 'audio').filter(
      (p) => Number(p.pts_time) >= 2.03 && Number(p.pts_time) < 3.97,
    );
    expect(silent.length).toBeGreaterThan(85);
    expect(new Set(silent.map((p) => p.size))).toEqual(new Set(['6']));
    await decodes(file);
  });

  it('reads the open chunk, with the duration its frames give', async () => {
    const open = `${chunk(5)}.part`;
    const index = await readChunkIndex(open, { open: true });
    const durationSeconds = chunkDurationSeconds(index);

    const file = await materialize(
      buildVirtualMp4({ entries: [{ path: open, durationSeconds }] }, [index]),
    );

    const source = await packets(open);
    const actual = await packets(file);
    expectSame(of(actual, 'video'), of(source, 'video'), 0.001);
    await decodes(file);
  });

  it.each([
    ['no .idx', (idx: string) => fs.rm(idx)],
    ['a cut-short .idx', (idx: string) => fs.truncate(idx, 8 + 20 * 25 + 7)],
    [
      'a corrupt .idx',
      (idx: string) => fs.writeFile(idx, Buffer.alloc(900, 7)),
    ],
  ])('gives the same file with %s', async (_, spoil) => {
    const chunks = [0, 2, 3, 4];
    const clean = await plan(chunks);
    const expected = buildVirtualMp4({ entries: clean.entries }, clean.indexes);
    for (const seq of chunks) await spoil(chunkIndexPath(chunk(seq)));

    const spoiled = await plan(chunks);
    const actual = buildVirtualMp4(
      { entries: spoiled.entries },
      spoiled.indexes,
    );

    expect(actual.head.equals(expected.head)).toBe(true);
    expect(actual.layout).toEqual(expected.layout);
    expect(actual.size).toBe(expected.size);
  });

  it('reaches past 4 GiB with 64-bit offsets (sparse chunks)', async () => {
    const hole = 2300 * 1024 ** 2;
    const original = await fs.readFile(chunk(0));
    // A Void element of `hole` bytes in front of the first cluster
    const cluster = original.indexOf(Buffer.from('1f43b675', 'hex'));
    const header = Buffer.from('ec0100000000000000', 'hex');
    header.writeUIntBE(hole, 3, 6);
    const holeStart = cluster + header.length;
    for (const seq of [0, 1]) {
      const out = await fs.open(chunk(seq), 'w');
      await out.write(Buffer.concat([original.subarray(0, cluster), header]));
      const rest = original.subarray(cluster);
      await out.write(rest, 0, rest.length, holeStart + hole);
      await out.close();
      await fs.rm(chunkIndexPath(chunk(seq)));
    }
    const { entries, indexes } = await plan([0, 1]);

    const mp4 = buildVirtualMp4({ entries }, indexes);

    expect(mp4.size).toBeGreaterThan(2 ** 32);
    expect(mp4.head.includes('co64')).toBe(true);
    expect(mp4.head.includes('stco')).toBe(false);
    const file = await materialize(mp4, [holeStart, holeStart + hole]);
    const actual = await packets(file);
    await fs.writeFile(chunk(0), original);
    await fs.writeFile(chunk(1), original);
    const expected = await packets(await reference(entries));
    expectSame(of(actual, 'video'), of(expected, 'video'), 1e-6);
    expectSame(of(actual, 'audio'), of(expected, 'audio'), 0.0002);
  }, 120_000);
});

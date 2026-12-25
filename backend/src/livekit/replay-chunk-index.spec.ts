import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import {
  chunkDurationSeconds,
  chunkIndexPath,
  readChunkIndex,
  readChunkIndexes,
} from './replay-chunk-index';

/** Written by the recorder (recorder/scripts/fixtures.sh) */
const FIXTURES = path.join(__dirname, '../../test/fixtures/replay-chunks');
const FINISHED = [0, 1, 2, 3, 4].map((n) => `c-00000${n}.mkv`);
const OPEN = 'c-000005.mkv.part';

describe('replay chunk index', () => {
  let dir: string;

  beforeEach(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), 'chunk-index-'));
    for (const name of await fs.readdir(FIXTURES)) {
      await fs.copyFile(path.join(FIXTURES, name), path.join(dir, name));
    }
  });

  afterEach(async () => {
    await fs.rm(dir, { recursive: true, force: true });
  });

  const at = (name: string) => path.join(dir, name);
  const idxOf = (name: string) => chunkIndexPath(at(name));
  const read = (name: string, open = false) =>
    readChunkIndex(at(name), { open });
  /** Change the index of a chunk; `record(i)` is where record i starts */
  async function edit(
    name: string,
    change: (b: Buffer, record: (i: number) => number) => Buffer | void,
  ) {
    const b = await fs.readFile(idxOf(name));
    const record = (i: number) =>
      8 + 20 * (i < 0 ? (b.length - 8) / 20 + i : i);
    await fs.writeFile(idxOf(name), change(b, record) ?? b);
  }
  /** Where the clusters' time values are: their length byte */
  function timecodes(mkv: Buffer): number[] {
    const found: number[] = [];
    const cluster = Buffer.from('1f43b67501ffffffffffffffe7', 'hex');
    for (let i = mkv.indexOf(cluster); i >= 0; i = mkv.indexOf(cluster, i + 1))
      found.push(i + cluster.length);
    return found;
  }

  it('names the index after the chunk, open or finished', () => {
    expect(chunkIndexPath('/a/c-000001.mkv')).toBe('/a/c-000001.idx');
    expect(chunkIndexPath('/a/c-000001.mkv.part')).toBe('/a/c-000001.idx');
  });

  it("reads the recorder's index and track header", async () => {
    const index = await read('c-000000.mkv');
    const video = index.samples.filter((s) => s.track === 1);
    expect(video).toHaveLength(60);
    expect(video.filter((s) => s.key).map((s) => s.ms)).toEqual([0, 1000]);
    expect(index.samples.some((s) => s.track === 2)).toBe(true);
    expect([index.width, index.height]).toEqual([320, 180]);
    expect(index.avcC[0]).toBe(1);
    const last = index.samples.at(-1)!;
    expect(index.size).toBe(last.offset + last.size);
    expect(index.walked).toBe(false);
    expect((await read('c-000002.mkv')).width).toBe(256);
    expect(
      (await read('c-000003.mkv')).samples.every((s) => s.track === 1),
    ).toBe(true);
    const late = (await read('c-000004.mkv')).samples.find(
      (s) => s.track === 2,
    );
    expect(late?.ms).toBe(600);
  });

  it.each(FINISHED)(
    'walks %s to the same frames, and stores them as the recorder does',
    async (name) => {
      const indexed = await read(name);
      const written = await fs.readFile(idxOf(name));
      await fs.rm(idxOf(name));

      const walked = await read(name);

      expect(walked).toEqual({ ...indexed, walked: true });
      expect((await fs.readFile(idxOf(name))).equals(written)).toBe(true);
      expect((await fs.readdir(dir)).filter((n) => n.endsWith('.tmp'))).toEqual(
        [],
      );
      expect((await read(name)).walked).toBe(false);
    },
  );

  it('takes the index from another place', async () => {
    await fs.rename(at('c-000000.mkv'), at('linked'));
    const index = await readChunkIndex(at('linked'), {
      indexPath: at('c-000000.idx'),
    });
    expect(index.walked).toBe(false);
  });

  it.each([0, 1, 7, 33])(
    'walks the tail of a finished chunk whose index stops after %i records and a torn one',
    async (records) => {
      const whole = await read('c-000000.mkv');
      await edit('c-000000.mkv', (b, record) =>
        b.subarray(0, record(records) + 11),
      );

      const index = await read('c-000000.mkv');

      expect(index.samples).toEqual(whole.samples);
      expect(index.walked).toBe(records === 0);
    },
  );

  const corrupt: [
    string,
    (b: Buffer, record: (i: number) => number) => Buffer | void,
  ][] = [
    ['another magic', (b) => void b.write('XXXXX')],
    ['an unknown version', (b) => void (b[7] = 2)],
    ['an empty file', () => Buffer.alloc(0)],
    ['an unknown track', (b, r) => void (b[r(3) + 16] = 3)],
    ['overlapping offsets', (b, r) => void b.copy(b, r(5), r(4), r(4) + 8)],
    ['an offset in the header', (b, r) => void b.writeBigUInt64LE(4n, r(0))],
    ['a frame of no bytes', (b, r) => void b.writeUInt32LE(0, r(2) + 8)],
    ['times going backwards', (b, r) => void b.writeUInt32LE(0, r(-2) + 12)],
    ['an absurd time', (b, r) => void b.writeUInt32LE(0xffffffff, r(-1) + 12)],
    [
      'offsets one byte off',
      (b, r) => {
        for (let i = 0; r(i) < b.length; i++) {
          b.writeBigUInt64LE(b.readBigUInt64LE(r(i)) + 1n, r(i));
        }
      },
    ],
    [
      'more records than a chunk can have',
      (b) => Buffer.concat([b.subarray(0, 8), Buffer.alloc(20 * 100_002)]),
    ],
  ];
  it.each(corrupt)(
    'walks a chunk whose index has %s, and leaves that index alone',
    async (_, change) => {
      const whole = await read('c-000000.mkv');
      await edit('c-000000.mkv', change);
      const left = await fs.readFile(idxOf('c-000000.mkv'));

      const index = await read('c-000000.mkv');

      expect(index).toEqual({ ...whole, walked: true });
      expect((await fs.readFile(idxOf('c-000000.mkv'))).equals(left)).toBe(
        true,
      );
    },
  );

  it('walks a chunk without audio whose index claims audio', async () => {
    const whole = await read('c-000003.mkv');
    await edit('c-000003.mkv', (b, r) => void (b[r(-1) + 16] = 2));
    expect(await read('c-000003.mkv')).toEqual({ ...whole, walked: true });
  });

  it('recovers from a record pointing past the end', async () => {
    const whole = await read('c-000000.mkv');
    await edit(
      'c-000000.mkv',
      (b, r) => void b.writeBigUInt64LE(1n << 62n, r(9)),
    );
    expect((await read('c-000000.mkv')).samples).toEqual(whole.samples);
  });

  it('walks the whole chunk when the index misleads the tail walk', async () => {
    const whole = await read('c-000000.mkv');
    // The last record's time, moved on: the frames after it in its cluster
    // move with it, and the next cluster then goes back
    await edit('c-000000.mkv', (b, r) => {
      b.writeUInt32LE(b.readUInt32LE(r(9) + 12) + 1500, r(9) + 12);
      return b.subarray(0, r(10));
    });
    expect(await read('c-000000.mkv')).toEqual({ ...whole, walked: true });
  });

  it('keeps the complete frames of a cut-off chunk', async () => {
    const whole = await read('c-000000.mkv');
    const cut = whole.samples[40];
    await fs.truncate(at('c-000000.mkv'), cut.offset + cut.size - 1);

    const indexed = await read('c-000000.mkv');
    await fs.rm(idxOf('c-000000.mkv'));
    const walked = await read('c-000000.mkv');

    for (const index of [indexed, walked]) {
      expect(index.samples).toEqual(whole.samples.slice(0, 40));
      expect(index.size).toBeLessThanOrEqual(cut.offset);
    }
  });

  it('uses only what is indexed of an open chunk', async () => {
    const whole = await read(OPEN, true);
    expect(whole.walked).toBe(false);
    await edit(OPEN, (b, r) => b.subarray(0, r(20) + 3));

    const index = await read(OPEN, true);

    expect(index.samples).toEqual(whole.samples.slice(0, 20));
    // ... where a finished chunk would have been walked to its end
    expect((await read(OPEN)).samples).toEqual(whole.samples);
  });

  it('drops records of an open chunk the file does not reach yet', async () => {
    const whole = await read(OPEN, true);
    const cut = whole.samples[30];
    await fs.truncate(at(OPEN), cut.offset + 2);
    const index = await read(OPEN, true);
    expect(index.samples).toEqual(whole.samples.slice(0, 30));
    // Still the index's: an open chunk is walked only without a usable one
    expect(index.walked).toBe(false);
  });

  it('has nothing of an open chunk with nothing indexed yet', async () => {
    await edit(OPEN, (b) => b.subarray(0, 8));
    await expect(read(OPEN, true)).rejects.toThrow('no video frames');
  });

  it('walks an open chunk without an index, storing none', async () => {
    const whole = await read(OPEN, true);
    await fs.rm(idxOf(OPEN));
    expect(await read(OPEN, true)).toEqual({ ...whole, walked: true });
    await expect(fs.stat(idxOf(OPEN))).rejects.toThrow('ENOENT');
  });

  it('refuses a walked chunk whose times go backwards', async () => {
    const mkv = await fs.readFile(at('c-000000.mkv'));
    // The first cluster with a two-byte time goes back to 0
    const time = timecodes(mkv).find((i) => mkv[i] === 0x82)!;
    mkv.writeUInt16BE(0, time + 1);
    await fs.writeFile(at('c-000000.mkv'), mkv);
    await fs.rm(idxOf('c-000000.mkv'));

    await expect(read('c-000000.mkv')).rejects.toThrow('bad frame time');
  });

  it('refuses a chunk with an absurd number of frames', async () => {
    const mkv = await fs.readFile(at('c-000000.mkv'));
    const head = mkv.subarray(0, timecodes(mkv)[0] - 13);
    // One-byte frames of the video track at 0 ms
    const block = Buffer.from('a3858100008000', 'hex');
    const blocks = Buffer.alloc(block.length * 100_001, block);
    await fs.writeFile(at('big.mkv'), Buffer.concat([head, blocks]));
    await expect(read('big.mkv')).rejects.toThrow('too many frames');
  });

  it.each([
    ['an empty file', () => Buffer.alloc(0)],
    ['not Matroska', () => Buffer.alloc(5000, 0x55)],
    ['a track header cut off', (b: Buffer) => b.subarray(0, 60)],
    ['no frames', (b: Buffer) => b.subarray(0, timecodes(b)[0] - 13)],
    [
      'a configuration that is not H.264',
      (b: Buffer) => {
        const codecPrivate = b.indexOf(Buffer.from('63a2', 'hex'));
        b[codecPrivate + 3] = 9;
        return b;
      },
    ],
    [
      'a track header larger than what is read',
      (b: Buffer) => {
        const tracks = b.indexOf(Buffer.from('1654ae6b', 'hex'));
        return Buffer.concat([
          b.subarray(0, tracks + 4),
          Buffer.from('01000000ffffff00', 'hex'),
          b.subarray(tracks + 4),
        ]);
      },
    ],
  ])('refuses %s', async (_, change) => {
    const b = await fs.readFile(at('c-000000.mkv'));
    await fs.writeFile(at('c-000000.mkv'), change(b));
    await fs.rm(idxOf('c-000000.mkv'));
    await expect(read('c-000000.mkv')).rejects.toThrow();
  });

  it('gives ENOENT for a chunk that is not there', async () => {
    await expect(read('c-000009.mkv')).rejects.toMatchObject({
      code: 'ENOENT',
    });
  });

  it('reads several chunks, in order, reporting each failure', async () => {
    const names = [...FINISHED, 'c-000009.mkv', OPEN];

    const results = await readChunkIndexes(
      names.map((n) => ({ file: at(n), open: n === OPEN })),
    );

    expect(results.map((r) => r.status)).toEqual([
      ...FINISHED.map(() => 'fulfilled'),
      'rejected',
      'fulfilled',
    ]);
    for (const [i, result] of results.entries()) {
      if (result.status === 'fulfilled') {
        expect(result.value).toEqual(await read(names[i], names[i] === OPEN));
      }
    }
  });

  it('gives a duration: the last video time and a median frame step', async () => {
    const index = await read('c-000000.mkv');
    expect(chunkDurationSeconds(index)).toBeCloseTo(2, 2);
    const video = (ms: number) => ({
      ...index.samples[0],
      ms,
      track: 1 as const,
    });
    // Steps 10, 10, 500
    expect(
      chunkDurationSeconds({
        ...index,
        samples: [video(0), video(10), video(20), video(520)],
      }),
    ).toBe(0.53);
    expect(chunkDurationSeconds({ ...index, samples: [video(0)] })).toBe(0.033);
  });
});

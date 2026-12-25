import type { ChunkIndex, ChunkSample } from './replay-chunk-index';
import { buildVirtualMp4, Extent, VirtualMp4 } from './replay-virtual-mp4';

const SILENT = Buffer.from('211004608c1c', 'hex');
const AVCC = Buffer.from([1, 0x42, 0, 0x1f, 0xff, 0xe1, 0]);

type Frame = [track: 1 | 2, ms: number, key?: boolean];

/** A chunk of these frames: each 10 bytes, 7 bytes of block header between */
function chunk(frames: Frame[], extra: Partial<ChunkIndex> = {}): ChunkIndex {
  const samples: ChunkSample[] = frames.map(([track, ms, key], i) => ({
    offset: 100 + i * 17,
    size: 10,
    ms,
    track,
    key: track === 2 || !!key,
  }));
  return {
    samples,
    avcC: AVCC,
    width: 320,
    height: 180,
    size: 100 + frames.length * 17 - 7,
    walked: false,
    ...extra,
  };
}

/** Video at 0, 500, 1000, ... with a keyframe first */
const video = (seconds: number): Frame[] =>
  Array.from({ length: seconds * 2 }, (_, i) => [1, i * 500, i === 0]);

const build = (...chunks: [ChunkIndex, number][]) =>
  buildVirtualMp4(
    {
      entries: chunks.map(([, durationSeconds], i) => ({
        path: `/snap/c-${i}.mkv`,
        durationSeconds,
      })),
    },
    chunks.map(([index]) => index),
  );

/** The boxes of `b`, containers opened: 'moov/trak/...' -> contents */
function boxes(b: Buffer, prefix = '', found = new Map<string, Buffer[]>()) {
  for (let at = 0; at + 8 <= b.length;) {
    let length = b.readUInt32BE(at);
    const type = b.toString('latin1', at + 4, at + 8);
    let header = 8;
    if (length === 1) {
      length = Number(b.readBigUInt64BE(at + 8));
      header = 16;
    }
    const name = prefix + type;
    const content = b.subarray(at + header, at + length);
    found.set(name, [...(found.get(name) ?? []), content]);
    if (/(moov|trak|mdia|minf|stbl|edts)$/.test(type)) {
      boxes(content, `${name}/`, found);
    }
    at += length;
  }
  return found;
}

const words = (b: Buffer, from: number) =>
  Array.from({ length: (b.length - from) / 4 }, (_, i) =>
    b.readUInt32BE(from + 4 * i),
  );

/** The sample tables of track `n` (0: video) */
function tables(mp4: VirtualMp4, n: number) {
  const all = boxes(mp4.head);
  const get = (name: string) => all.get(`moov/trak/${name}`)?.[n] as Buffer;
  const stbl = (name: string) => get(`mdia/minf/stbl/${name}`);
  const stts = words(stbl('stts'), 8);
  const deltas = stts.flatMap((v, i) =>
    i % 2 ? [] : Array<number>(v).fill(stts[i + 1]),
  );
  const times: number[] = [];
  let t = 0;
  for (const d of deltas) {
    times.push(t);
    t += d;
  }
  const offsets = stbl('co64')
    ? words(stbl('co64'), 8).flatMap((v, i, a) =>
        i % 2 ? [] : [v * 2 ** 32 + a[i + 1]],
      )
    : words(stbl('stco'), 8);
  return {
    deltas,
    times,
    total: t,
    offsets,
    sizes: words(stbl('stsz'), 12),
    keys: stbl('stss') && words(stbl('stss'), 8),
    elst: words(get('edts/elst'), 8),
    stbl,
    mdhd: words(get('mdia/mdhd'), 0),
  };
}

/** The bytes of the virtual file's `length` at `offset` */
function extentAt(mp4: VirtualMp4, offset: number): Extent {
  return mp4.layout.find((e) => offset >= e.at && offset < e.at + e.length)!;
}

/** Where each sample comes from: 'silence', or [chunk file, offset in it] */
function sources(mp4: VirtualMp4, n: number) {
  const t = tables(mp4, n);
  return t.offsets.map((offset, i) => {
    const e = extentAt(mp4, offset);
    // A sample never crosses the end of its extent
    expect(offset + t.sizes[i]).toBeLessThanOrEqual(e.at + e.length);
    return 'file' in e
      ? [e.file, e.from + offset - e.at]
      : (expect(
          Buffer.from(e.bytes, 'base64')
            .subarray(offset - e.at)
            .subarray(0, 6),
        ).toEqual(SILENT),
        'silence');
  });
}

function contiguous(mp4: VirtualMp4) {
  let at = mp4.head.length;
  for (const e of mp4.layout) {
    expect(e.at).toBe(at);
    expect(e.length).toBeGreaterThan(0);
    at += e.length;
  }
  expect(mp4.size).toBe(at);
}

const AUDIO: Frame[] = [
  [2, 0],
  [2, 21],
  [2, 43],
];

describe('virtual MP4', () => {
  it('lays out ftyp, moov, a 64-bit mdat and each chunk whole', () => {
    const a = chunk([...video(1), ...AUDIO]);
    const b = chunk(video(1).concat(AUDIO));

    const mp4 = build([a, 1], [b, 1]);

    const head = mp4.head;
    expect(head.toString('latin1', 4, 8)).toBe('ftyp');
    expect(head.toString('latin1', head.length - 12, head.length - 8)).toBe(
      'mdat',
    );
    expect(head.readUInt32BE(head.length - 16)).toBe(1);
    expect(Number(head.readBigUInt64BE(head.length - 8))).toBe(
      16 + a.size + b.size,
    );
    expect(mp4.layout).toEqual([
      { at: head.length, length: a.size, file: 'c-0.mkv', from: 0 },
      { at: head.length + a.size, length: b.size, file: 'c-1.mkv', from: 0 },
    ]);
    contiguous(mp4);
  });

  it('points every sample at its bytes', () => {
    const a = chunk([
      [1, 0, true],
      [2, 0],
      [1, 500],
    ]);

    const mp4 = build([a, 1], [a, 1]);

    expect(sources(mp4, 0)).toEqual([
      ['c-0.mkv', 100],
      ['c-0.mkv', 134],
      ['c-1.mkv', 100],
      ['c-1.mkv', 134],
    ]);
    expect(sources(mp4, 1)).toEqual([
      ['c-0.mkv', 117],
      ['c-1.mkv', 117],
    ]);
    expect(tables(mp4, 0).sizes).toEqual([10, 10, 10, 10]);
    expect(tables(mp4, 0).keys).toEqual([1, 3]);
    expect(tables(mp4, 1).keys).toBeUndefined();
  });

  it('times video in 90 kHz from the plan, ending at the plan end', () => {
    const mp4 = build([chunk(video(1)), 1.001], [chunk(video(1)), 2]);

    const t = tables(mp4, 0);
    expect(t.times).toEqual([0, 45000, 90090, 135090]);
    expect(t.total).toBe(Math.round(3.001 * 90000));
    expect(t.mdhd[3]).toBe(90000);
    expect(t.mdhd[4]).toBe(t.total);
    expect(words(boxes(mp4.head).get('moov/mvhd')![0], 12).slice(0, 2)).toEqual(
      [1000, 3001],
    );
    expect(t.elst).toEqual([3001, 0, 0x10000]);
  });

  it('describes the video with the first chunk', () => {
    const other = Buffer.from([1, 0x4d, 0, 0x28, 0xff, 0xe1, 0]);
    const mp4 = build(
      [chunk(video(1)), 1],
      [chunk(video(1), { avcC: other, width: 640, height: 360 }), 1],
    );

    const stsd = tables(mp4, 0).stbl('stsd');
    expect(stsd.includes(AVCC)).toBe(true);
    expect(stsd.includes(other)).toBe(false);
    const tkhd = boxes(mp4.head).get('moov/trak/tkhd')![0];
    expect(words(tkhd, tkhd.length - 8)).toEqual([320 * 65536, 180 * 65536]);
  });

  it('keeps audio on 1,024-sample steps within 2 ms of the recorded time', () => {
    const a = chunk([
      [1, 0, true],
      [2, 0],
      [2, 21], // 1008: kept at 1024
      [2, 45], // 2160 against 2048: 2.3 ms late, taken as recorded
      [2, 66], // 3168 against 3184: snapped
    ]);

    const t = tables(build([a, 1]), 1);

    expect(t.times).toEqual([0, 1024, 2160, 3184]);
    expect(t.mdhd[3]).toBe(48000);
    expect(t.total).toBe(48000);
  });

  it('drops audio starting within 4 ms of its chunk end, or later', () => {
    const a = chunk([
      [1, 0, true],
      [2, 0],
      [2, 995],
      [2, 996],
      [2, 1200],
    ]);

    expect(sources(build([a, 1], [chunk(video(1)), 1]), 1).slice(0, 2)).toEqual(
      [
        ['c-0.mkv', 117],
        ['c-0.mkv', 134],
      ],
    );
    expect(tables(build([a, 1]), 1).times).toEqual([0, 47760]);
  });

  it("drops audio overlapped altogether by the previous chunk's", () => {
    const a = chunk([
      [1, 0, true],
      [2, 990],
    ]);
    const b = chunk([
      [1, 0, true],
      [2, 0],
      [2, 21],
    ]);
    // The second chunk's first frame is before the first's last + 2 ms
    const t = tables(build([a, 0.995], [b, 1]), 1);
    expect(t.times).toHaveLength(3);
    const early = tables(build([a, 0.99001], [b, 1]), 1);
    expect(early.times.every((v, i, a2) => i === 0 || v > a2[i - 1])).toBe(
      true,
    );
  });

  it('delays late audio with an edit list', () => {
    const mp4 = build([
      chunk([
        [1, 0, true],
        [2, 600],
        [2, 621],
      ]),
      2,
    ]);

    const audio = tables(mp4, 1);
    expect(audio.elst).toEqual([600, 0xffffffff, 0x10000, 1400, 0, 0x10000]);
    expect(audio.times).toEqual([0, 1024]);
    expect(tables(mp4, 0).elst).toEqual([2000, 0, 0x10000]);
  });

  it('fills a chunk without audio with silence that stays by its video', () => {
    const silent = chunk(video(3));

    const mp4 = build([chunk([...video(1), ...AUDIO]), 1], [silent, 3]);

    contiguous(mp4);
    const audio = tables(mp4, 1);
    const from = sources(mp4, 1);
    expect(from.slice(3).every((s) => s === 'silence')).toBe(true);
    // 3 s of frames: 141 starting before the end less 4 ms
    expect(from).toHaveLength(3 + 141);
    expect(audio.times[3]).toBe(48000);
    expect(audio.deltas.slice(3, -1).every((d) => d === 1024)).toBe(true);
    expect(audio.total).toBe(4 * 48000);
    // Each sample has its own bytes
    expect(new Set(audio.offsets).size).toBe(audio.offsets.length);
    // In the file, each comes after the video 0.5 s before it at the latest
    // (the step here) and before the video 0.1 s past it
    const pictures = tables(mp4, 0);
    const offsets = pictures.offsets.slice(2);
    audio.offsets.slice(3).forEach((offset, i) => {
      const second = (audio.times[3 + i] - 48000) / 48000;
      const next = offsets.findIndex((o) => o > offset);
      const before = (next < 0 ? offsets.length : next) - 1;
      expect((before + 1) * 0.5).toBeGreaterThanOrEqual(second - 0.5);
      expect(before * 0.5).toBeLessThanOrEqual(second);
    });
    // The video is where the chunk has it, around the silence
    expect(sources(mp4, 0).slice(2)).toEqual(
      video(3).map((_, i) => ['c-1.mkv', 100 + i * 17]),
    );
  });

  it('covers seconds without a video frame with silence', () => {
    const gap = chunk([
      [1, 0, true],
      [1, 2500],
    ]);
    const mp4 = build(
      [gap, 4],
      [
        chunk([
          [1, 0, true],
          [2, 0],
        ]),
        1,
      ],
    );

    const audio = tables(mp4, 1);
    // All of the first chunk's 4 s, then the recorded frame
    expect(audio.times).toHaveLength(188 + 1);
    expect(audio.deltas.slice(0, 187).every((d) => d === 1024)).toBe(true);
    contiguous(mp4);
  });

  it('has no audio track when no chunk has audio', () => {
    const mp4 = build([chunk(video(1)), 1]);

    expect(boxes(mp4.head).get('moov/trak')).toHaveLength(1);
    expect(mp4.layout.every((e) => 'file' in e)).toBe(true);
    expect(boxes(mp4.head).get('moov/mvhd')![0].readUInt32BE(96)).toBe(2);
  });

  it('keeps video times increasing where they meet', () => {
    const equal = chunk([
      [1, 0, true],
      [1, 500],
      [1, 500],
      [1, 501],
    ]);
    expect(tables(build([equal, 1]), 0).times).toEqual([
      0, 45000, 45001, 45090,
    ]);
    // A chunk ending a little past its plan duration
    const long = chunk([
      [1, 0, true],
      [1, 1005],
    ]);
    expect(tables(build([long, 1], [long, 1.5]), 0).times).toEqual([
      0, 90450, 90451, 180450,
    ]);
  });

  it('refuses times going backwards', () => {
    const long = chunk([
      [1, 0, true],
      [1, 1200],
    ]);
    expect(() => build([long, 1], [chunk(video(1)), 1])).toThrow('backwards');
    expect(() =>
      build([
        chunk([
          [1, 0, true],
          [1, 900],
          [1, 700],
        ]),
        1,
      ]),
    ).toThrow('backwards');
  });

  it.each([0, -1, NaN, Infinity, 6 * 3600 + 1])(
    'refuses a chunk duration of %p',
    (duration) => {
      expect(() => build([chunk(video(1)), duration])).toThrow('duration');
    },
  );

  it('refuses a plan that is too long, empty or short of indexes', () => {
    const c = chunk(video(1));
    expect(() => build([c, 4 * 3600], [c, 4 * 3600])).toThrow('too long');
    expect(() => build()).toThrow('index for each chunk');
    expect(() =>
      buildVirtualMp4({ entries: [{ path: 'a', durationSeconds: 1 }] }, []),
    ).toThrow('index for each chunk');
    expect(() => build([chunk([[2, 0]]), 1])).toThrow('no video');
  });

  it('uses 64-bit chunk offsets only past 4 GiB', () => {
    const one = chunk(video(1));
    const small = build([one, 1], [one, 1]);
    const overhead = small.head.length;
    // The last size that leaves the whole file within 32 bits
    const fits = 0xffffffff - overhead - one.size;
    const at = (size: number) => build([{ ...one, size }, 1], [one, 1]);

    const under = at(fits);
    expect(under.size).toBe(0xffffffff);
    expect(tables(under, 0).stbl('co64')).toBeUndefined();
    expect(tables(under, 0).offsets[2]).toBe(overhead + fits + 100);

    const over = at(fits + 1);
    expect(tables(over, 0).stbl('stco')).toBeUndefined();
    expect(over.head.length).toBe(overhead + 4 * 4);
    expect(tables(over, 0).offsets[2]).toBe(over.head.length + fits + 1 + 100);
    expect(over.size).toBe(over.head.length + fits + 1 + one.size);
  });

  it('refuses a size beyond exact integers', () => {
    const one = chunk(video(1));
    expect(() =>
      build([{ ...one, size: Number.MAX_SAFE_INTEGER }, 1]),
    ).toThrow();
  });
});

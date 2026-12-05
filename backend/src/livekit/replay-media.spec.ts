import {
  PlanChunk,
  PlanPacket,
  buildRecordingPlan,
  findJoin,
  clipEncodeArgs,
  encoderArgs,
  findAudioJoin,
  planArgs,
  snapshotArgs,
} from './replay-media';
import type { ReplayEncoderSettings } from './replay-recording.config';

const s = (seconds: number) => BigInt(Math.round(seconds * 1e9));
const T0 = s(1_700_000_000);

/** Chunks every 30 s, each file 30.3 s long (it overlaps the next). */
function chunks(n: number): PlanChunk[] {
  return Array.from({ length: n }, (_, i) => ({
    path: `/r/v-${i}.webm`,
    startedAtNs: T0 + s(i * 30),
    durationSeconds: 30.3,
  }));
}

const x264: ReplayEncoderSettings = {
  encoder: 'libx264',
  device: '/dev/dri/renderD128',
  x264Preset: 'faster',
  x264Crf: 18,
};

describe('buildRecordingPlan', () => {
  it('cuts each chunk where the next one starts and keeps the last whole', () => {
    const plan = buildRecordingPlan({
      chunks: chunks(3),
      audio: [],
      windowSeconds: 600,
      avOffsetMs: -50,
    });
    expect(plan.concat).toBe(
      [
        'ffconcat version 1.0',
        "file '/r/v-0.webm'",
        'inpoint 0.000000',
        'outpoint 30.000000',
        "file '/r/v-1.webm'",
        'inpoint 0.000000',
        'outpoint 30.000000',
        "file '/r/v-2.webm'",
        'inpoint 0.000000',
        '',
      ].join('\n'),
    );
    expect(plan.durationSeconds).toBeCloseTo(90.3, 6);
    expect(plan.startWallMs).toBe(Number(T0 / 1_000_000n));
    expect(plan.audioParts).toBeNull();
    expect(plan.audioOffsetSeconds).toBeNull();
  });

  it('splices at the shared frame when the join is known', () => {
    const three = chunks(3);
    three[0].joinSeconds = 29.967;
    const plan = buildRecordingPlan({
      chunks: three,
      audio: [],
      windowSeconds: 600,
      avOffsetMs: 0,
    });
    expect(plan.concat).toContain(
      ["file '/r/v-0.webm'", 'inpoint 0.000000', 'outpoint 29.967000'].join(
        '\n',
      ),
    );
    // v-1 has no join: wall times
    expect(plan.concat).toContain(
      ["file '/r/v-1.webm'", 'inpoint 0.000000', 'outpoint 30.000000'].join(
        '\n',
      ),
    );
    expect(plan.durationSeconds).toBeCloseTo(90.267, 6);
  });

  it('starts on the chunk boundary that covers the window', () => {
    const plan = buildRecordingPlan({
      chunks: chunks(10),
      audio: [],
      windowSeconds: 70,
      avOffsetMs: 0,
    });
    // last (30.3) + two before (60) >= 70: starts at chunk 7
    expect(plan.concat).toContain("file '/r/v-7.webm'");
    expect(plan.concat).not.toContain("file '/r/v-6.webm'");
    expect(plan.durationSeconds).toBeCloseTo(90.3, 6);
    expect(plan.startWallMs).toBe(Number((T0 + s(210)) / 1_000_000n));
  });

  it('a chunk shorter than the gap to the next one keeps its own length', () => {
    const c = chunks(2);
    c[0].durationSeconds = 25;
    const plan = buildRecordingPlan({
      chunks: c,
      audio: [],
      windowSeconds: 600,
      avOffsetMs: 0,
    });
    expect(plan.concat).toContain('outpoint 25.000000');
    expect(plan.durationSeconds).toBeCloseTo(55.3, 6);
  });

  it("splices at the next chunk's first packet when a file starts late", () => {
    const c = chunks(3);
    c[1].startSeconds = 1.2; // chunk 1's first keyframe came 1.2 s in
    const plan = buildRecordingPlan({
      chunks: c,
      audio: [
        {
          path: '/r/a-0.ogg',
          startedAtNs: T0,
          durationSeconds: 100,
          startSeconds: 0.02,
        },
      ],
      windowSeconds: 600,
      avOffsetMs: 0,
    });
    expect(plan.concat).toBe(
      [
        'ffconcat version 1.0',
        "file '/r/v-0.webm'",
        'inpoint 0.000000',
        'outpoint 30.300000', // min(file end 30.3, 30 + 1.2)
        "file '/r/v-1.webm'",
        'inpoint 1.200000',
        'outpoint 30.000000', // chunk 2 starts 30 s after chunk 1's timestamp 0
        "file '/r/v-2.webm'",
        'inpoint 0.000000',
        '',
      ].join('\n'),
    );
    expect(plan.durationSeconds).toBeCloseTo(30.3 + 28.8 + 30.3, 6);
    // timeline 0 = chunk 0's first packet; the audio timeline starts at its
    // first packet, 0.02 s after
    expect(plan.audioOffsetSeconds).toBeCloseTo(-0.02, 6);

    const late = buildRecordingPlan({
      chunks: c.slice(1),
      audio: [{ path: '/r/a-0.ogg', startedAtNs: T0, durationSeconds: 100 }],
      windowSeconds: 600,
      avOffsetMs: 0,
    });
    // timeline 0 = chunk 1's first packet: 30 s + 1.2 s after T0
    expect(late.startWallMs).toBe(Number((T0 + s(31.2)) / 1_000_000n));
    expect(late.audioOffsetSeconds).toBeCloseTo(31.2, 6);
  });

  it('lines the audio up by wall time, moved by the A/V offset', () => {
    const plan = buildRecordingPlan({
      chunks: chunks(12).slice(10),
      audio: [
        { path: '/r/a.ogg', startedAtNs: T0 - s(0.4), durationSeconds: 400 },
      ],
      windowSeconds: 600,
      avOffsetMs: -50,
    });
    // timeline 0 = T0 + 300 s; audio started at T0 - 0.4 s
    expect(plan.audioOffsetSeconds).toBeCloseTo(300.4 - 0.05, 6);
  });

  it('splices the audio chunks like the video, from the one covering the start', () => {
    // Audio chunks every 30 s, 0.1 s after the video ones, 30.4 s long
    const audio: PlanChunk[] = Array.from({ length: 4 }, (_, i) => ({
      path: `/r/a-${i}.ogg`,
      startedAtNs: T0 + s(i * 30 + 0.1),
      durationSeconds: 30.4,
    }));
    audio[2].joinSeconds = 29.98; // matched by packet
    const plan = buildRecordingPlan({
      chunks: chunks(4).slice(2), // video from T0 + 60 s
      audio,
      windowSeconds: 600,
      avOffsetMs: 0,
    });
    expect(plan.audioParts).toEqual([
      // a-2 starts 0.1 s after the video: a-1 covers its start
      { path: '/r/a-1.ogg', inSeconds: 0, outSeconds: 30 },
      { path: '/r/a-2.ogg', inSeconds: 0, outSeconds: 29.98 },
      { path: '/r/a-3.ogg', inSeconds: 0, outSeconds: null },
    ]);
    // a-1 started at T0 + 30.1 s, the video at T0 + 60 s
    expect(plan.audioOffsetSeconds).toBeCloseTo(29.9, 6);
  });

  it('quotes paths for ffconcat', () => {
    const plan = buildRecordingPlan({
      chunks: [{ path: "/r/it's.webm", startedAtNs: T0, durationSeconds: 1 }],
      audio: [],
      windowSeconds: 600,
      avOffsetMs: 0,
    });
    expect(plan.concat).toContain("file '/r/it'\\''s.webm'");
  });

  it('refuses an empty recording', () => {
    expect(() =>
      buildRecordingPlan({
        chunks: [],
        audio: [],
        windowSeconds: 600,
        avOffsetMs: 0,
      }),
    ).toThrow();
  });
});

describe('findJoin', () => {
  const packets = (hashes: string, from = 0): PlanPacket[] =>
    [...hashes].map((h, i) => ({
      ptsSeconds: from + i / 30,
      key: h === h.toUpperCase(),
      hash: h,
    }));

  it("finds the next chunk's first keyframe near the end of the previous one", () => {
    // K: a keyframe; the next chunk starts on the second K, then x, y
    const prev = packets('Kabcdefgh' + 'Kxyz' + 'ab');
    const next = packets('Kxyzab');
    expect(findJoin(prev, next)).toBeCloseTo(9 / 30, 9);
  });

  it('needs the packets after the first to match too', () => {
    const prev = packets('KxyzabcKxq');
    const next = packets('Kxyz');
    expect(findJoin(prev, next)).toBe(0);
    expect(findJoin(packets('KxyzabcKxyq'), next, { confirm: 4 })).toBe(0);
  });

  it('is null without an overlap or a leading keyframe', () => {
    expect(findJoin(packets('Kabc'), packets('Kxyz'))).toBeNull();
    expect(findJoin(packets('Kabc'), packets('abc'))).toBeNull();
    expect(findJoin(packets('Kabc'), [])).toBeNull();
  });

  it('accepts a match cut short by the end of the previous chunk', () => {
    expect(findJoin(packets('abcKx'), packets('Kxyz'))).toBeCloseTo(3 / 30, 9);
  });

  it('takes the repeat nearest the wall-time estimate, within the limit', () => {
    // Audio: every packet a "keyframe"; a repeated stretch (silence) S S S
    const audio = (hashes: string): PlanPacket[] =>
      [...hashes].map((h, i) => ({ ptsSeconds: i * 0.02, key: true, hash: h }));
    const prev = audio('SSabSSSSSS');
    const next = audio('SSSS');
    expect(findJoin(prev, next, { confirm: 3 })).toBeCloseTo(0.18, 9); // last
    expect(
      findJoin(prev, next, { confirm: 3, expectedSeconds: 0.085 }),
    ).toBeCloseTo(0.08, 9);
    expect(
      findJoin(prev, next, {
        confirm: 3,
        expectedSeconds: 1,
        maxOffsetSeconds: 0.5,
      }),
    ).toBeNull();
  });
});

/** White noise in [-1000, 1000] from a sample index (a hash, so no pattern) */
function hashNoise(k: number): number {
  let x = Math.imul(k ^ 0x9e3779b9, 0x85ebca6b);
  x = Math.imul(x ^ (x >>> 13), 0xc2b2ae35);
  return (((x ^ (x >>> 16)) >>> 0) % 2001) - 1000;
}

describe('findAudioJoin', () => {
  // Deterministic noise plus a tone: what two encodings of the same sound share
  const sound = (from: number, n: number) =>
    Int16Array.from({ length: n }, (_, i) => {
      const k = from + i;
      const noise = hashNoise(k);
      return Math.round(
        noise + 800 * Math.sin((2 * Math.PI * 440 * k) / 48000),
      );
    });

  it("finds the next chunk's start in the previous one, to the sample", () => {
    // prev decoded from 20.0 s of its timestamps; the next chunk's 0 is
    // prev's 20.4123 s (sample 19790 of the excerpt)
    const prev = sound(0, 48000);
    const next = sound(19790, 14400);
    const join = findAudioJoin(prev, 20, next);
    expect(join).not.toBeNull();
    expect(Math.round((join! - 20) * 48000)).toBe(19790);
  });

  it('is null for silence or no match', () => {
    expect(findAudioJoin(sound(0, 48000), 0, new Int16Array(14400))).toBeNull();
    expect(findAudioJoin(sound(0, 48000), 0, sound(500000, 14400))).toBeNull();
  });
});

describe('planArgs', () => {
  const plan = (audioOffsetSeconds: number | null) => ({
    concat: '',
    durationSeconds: 90,
    startWallMs: 0,
    audioOffsetSeconds,
    audioParts:
      audioOffsetSeconds === null
        ? null
        : [
            { path: '/r/a-0.ogg', inSeconds: 0, outSeconds: 30 },
            { path: '/r/a-1.ogg', inSeconds: 0, outSeconds: 29.98 },
            { path: '/r/a-2.ogg', inSeconds: 0, outSeconds: null },
          ],
  });

  it('joins only the audio parts the stretch needs, then cuts to line up', () => {
    // audio timeline 0.5 s ahead; [40, 50) needs audio [40.5, 50.5): part 1
    const args = planArgs(plan(0.5), '/c', 40, 10);
    expect(args.slice(0, 8)).toEqual([
      '-f',
      'concat',
      '-safe',
      '0',
      '-ss',
      '40.000',
      '-i',
      '/c',
    ]);
    expect(args.slice(8)).toEqual([
      '-i',
      '/r/a-1.ogg',
      '-filter_complex',
      '[1:a:0]atrim=start=0.000000:end=29.980000,asetpts=PTS-STARTPTS[p0];' +
        '[p0]anull[joined];' +
        '[joined]atrim=start=10.500000,asetpts=PTS-STARTPTS[aud]',
      '-map',
      '0:v:0',
      '-map',
      '[aud]',
    ]);
  });

  it('spans parts across a join', () => {
    const args = planArgs(plan(0), '/c', 25, 40).join(' ');
    expect(args).toContain('-i /r/a-0.ogg -i /r/a-1.ogg -i /r/a-2.ogg');
    expect(args).toContain('[p0][p1][p2]concat=n=3:v=0:a=1[joined]');
    expect(args).toContain('[joined]atrim=start=25.000000');
  });

  it('delays audio that starts after the timeline', () => {
    const args = planArgs(plan(-0.3), '/c', 0, 10).join(' ');
    expect(args).toContain('-i /r/a-0.ogg -filter_complex');
    expect(args).toContain('[joined]adelay=delays=300:all=1[aud]');
  });

  it('maps only the video without audio', () => {
    expect(planArgs(plan(null), '/c', 0, 10)).toEqual([
      '-f',
      'concat',
      '-safe',
      '0',
      '-i',
      '/c',
      '-map',
      '0:v:0',
    ]);
  });
});

describe('snapshotArgs', () => {
  it('copies the video and writes WebM of the plan length', () => {
    const args = snapshotArgs(
      {
        concat: '',
        durationSeconds: 90.3,
        startWallMs: 0,
        audioOffsetSeconds: 1,
        audioParts: [{ path: '/r/a-0.ogg', inSeconds: 0, outSeconds: null }],
      },
      '/c',
      '/o.webm',
    );
    expect(args.join(' ')).toContain(
      '-map 0:v:0 -map [aud] -c:v copy -c:a libopus -b:a 160k -t 90.300',
    );
    expect(args.slice(-3)).toEqual(['-f', 'webm', '/o.webm']);
  });
});

describe('encoderArgs and clipEncodeArgs', () => {
  it('makes H.264 High with every encoder', () => {
    for (const encoder of [
      'libx264',
      'h264_nvenc',
      'h264_vaapi',
      'h264_qsv',
    ] as const) {
      const { video } = encoderArgs({ ...x264, encoder });
      expect(video).toEqual(
        expect.arrayContaining(['-c:v', encoder, '-profile:v', 'high']),
      );
    }
    expect(encoderArgs(x264).video).toEqual(
      expect.arrayContaining(['-preset', 'faster', '-crf', '18']),
    );
    const vaapi = encoderArgs({ ...x264, encoder: 'h264_vaapi' });
    expect(vaapi.global).toEqual(['-vaapi_device', '/dev/dri/renderD128']);
    expect(vaapi.filter).toBe('format=nv12,hwupload');
  });

  it('encodes [start, end) into a fixed even size with AAC-LC', () => {
    const args = clipEncodeArgs({
      plan: {
        concat: '',
        durationSeconds: 600,
        startWallMs: 0,
        audioOffsetSeconds: 5,
        audioParts: [{ path: '/r/a-0.ogg', inSeconds: 0, outSeconds: null }],
      },
      concatPath: '/c',
      startSeconds: 100,
      endSeconds: 160,
      width: 3441,
      height: 1439,
      settings: x264,
      outputPath: '/o.mp4',
    });
    const line = args.join(' ');
    expect(line).toContain(
      '-ss 100.000 -i /c -i /r/a-0.ogg -filter_complex [1:a:0]atrim=start=0.000000,asetpts=PTS-STARTPTS[p0];[p0]anull[joined];[joined]atrim=start=105.000000',
    );
    expect(line).toContain(
      'scale=3440:1438:force_original_aspect_ratio=decrease,pad=3440:1438:(ow-iw)/2:(oh-ih)/2,format=yuv420p',
    );
    expect(line).toContain('-c:a aac -profile:a aac_low');
    expect(line).toContain('-t 60.000 -movflags +faststart -f mp4 /o.mp4');
  });
});

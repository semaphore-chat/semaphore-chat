import {
  PlanChunk,
  PlanPacket,
  buildRecordingPlan,
  findJoin,
  clipEncodeArgs,
  encoderArgs,
  planInputArgs,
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
      audio: null,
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
    expect(plan.audioPath).toBeNull();
    expect(plan.audioOffsetSeconds).toBeNull();
  });

  it('splices at the shared frame when the join is known', () => {
    const three = chunks(3);
    three[0].joinSeconds = 29.967;
    const plan = buildRecordingPlan({
      chunks: three,
      audio: null,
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
      audio: null,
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
      audio: null,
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
      audio: { path: '/r/audio.ogg', startedAtNs: T0, startSeconds: 0.02 },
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
    // timeline 0 = chunk 0's first packet; the audio's first packet is 0.02 s
    // into its file, which -ss counts from
    expect(plan.audioOffsetSeconds).toBeCloseTo(-0.02, 6);

    const late = buildRecordingPlan({
      chunks: c.slice(1),
      audio: { path: '/r/audio.ogg', startedAtNs: T0, startSeconds: 0 },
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
      audio: { path: '/r/audio.ogg', startedAtNs: T0 - s(0.4) },
      windowSeconds: 600,
      avOffsetMs: -50,
    });
    // timeline 0 = T0 + 300 s; audio started at T0 - 0.4 s
    expect(plan.audioOffsetSeconds).toBeCloseTo(300.4 - 0.05, 6);
    expect(plan.audioPath).toBe('/r/audio.ogg');
  });

  it('quotes paths for ffconcat', () => {
    const plan = buildRecordingPlan({
      chunks: [{ path: "/r/it's.webm", startedAtNs: T0, durationSeconds: 1 }],
      audio: null,
      windowSeconds: 600,
      avOffsetMs: 0,
    });
    expect(plan.concat).toContain("file '/r/it'\\''s.webm'");
  });

  it('refuses an empty recording', () => {
    expect(() =>
      buildRecordingPlan({
        chunks: [],
        audio: null,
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

  it('needs the frames after the keyframe to match too', () => {
    const prev = packets('KxyzabcKxq');
    const next = packets('Kxyz');
    expect(findJoin(prev, next)).toBe(0);
  });

  it('is null without an overlap or a leading keyframe', () => {
    expect(findJoin(packets('Kabc'), packets('Kxyz'))).toBeNull();
    expect(findJoin(packets('Kabc'), packets('abc'))).toBeNull();
    expect(findJoin(packets('Kabc'), [])).toBeNull();
  });

  it('accepts a match cut short by the end of the previous chunk', () => {
    expect(findJoin(packets('abcKx'), packets('Kxyz'))).toBeCloseTo(3 / 30, 9);
  });
});

describe('planInputArgs', () => {
  const plan = (audioOffsetSeconds: number | null) => ({
    concat: '',
    durationSeconds: 60,
    startWallMs: 0,
    audioOffsetSeconds,
    audioPath: audioOffsetSeconds === null ? null : '/r/audio.ogg',
  });

  it('seeks the audio to its offset plus the start', () => {
    expect(planInputArgs(plan(12.5), '/c', 10)).toEqual([
      '-f',
      'concat',
      '-safe',
      '0',
      '-ss',
      '10.000',
      '-i',
      '/c',
      '-ss',
      '22.500',
      '-i',
      '/r/audio.ogg',
    ]);
  });

  it('delays audio that starts after the timeline', () => {
    expect(planInputArgs(plan(-0.3), '/c')).toEqual([
      '-f',
      'concat',
      '-safe',
      '0',
      '-i',
      '/c',
      '-itsoffset',
      '0.300',
      '-i',
      '/r/audio.ogg',
    ]);
  });

  it('has no audio input without audio', () => {
    expect(planInputArgs(plan(null), '/c')).toEqual([
      '-f',
      'concat',
      '-safe',
      '0',
      '-i',
      '/c',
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
        audioPath: '/r/audio.ogg',
      },
      '/c',
      '/o.webm',
    );
    expect(args.join(' ')).toContain(
      '-map 0:v:0 -map 1:a:0 -c:v copy -c:a libopus -b:a 160k -t 90.300',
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
        audioPath: '/r/audio.ogg',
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
    expect(line).toContain('-ss 100.000 -i /c -ss 105.000 -i /r/audio.ogg');
    expect(line).toContain(
      'scale=3440:1438:force_original_aspect_ratio=decrease,pad=3440:1438:(ow-iw)/2:(oh-ih)/2,format=yuv420p',
    );
    expect(line).toContain('-c:a aac -profile:a aac_low');
    expect(line).toContain('-t 60.000 -movflags +faststart -f mp4 /o.mp4');
  });
});

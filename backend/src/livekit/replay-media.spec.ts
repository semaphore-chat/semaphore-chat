import {
  clipSize,
  PlanChunk,
  buildRecordingPlan,
  clipEncodeArgs,
  concatList,
  continues,
  encoderArgs,
  ENCODER_TIERS,
  encodeFailureMessage,
  failedEncoder,
  clipCopyArgs,
  silenceArgs,
  snapshotArgs,
} from './replay-media';
import type {
  EncoderTier,
  ReplayEncoderSettings,
} from './replay-recording.config';

const x264: ReplayEncoderSettings = {
  encoder: 'libx264',
  device: '/dev/dri/renderD128',
  x264Preset: 'faster',
  x264Crf: 18,
  hwQuality: 25,
  fallback: true,
};

/** A chunk as the recorder reports it: 30 s, on the sender's clock. */
function chunk(seq: number, over: Partial<PlanChunk> = {}): PlanChunk {
  return {
    seq,
    path: `/r/c-${seq}.webm`,
    startSeconds: seq * 30,
    durationSeconds: 30,
    width: 1920,
    height: 1080,
    hasAudio: true,
    sync: 'sr',
    epochSync: 'sr',
    recorder: 'rec-a',
    ...over,
  };
}

describe('continues', () => {
  it('joins chunks of one recorder that line up, on the same clock', () => {
    expect(continues(chunk(0), chunk(1))).toBe(true);
    // the recorder's 6-decimal rounding
    expect(
      continues(
        chunk(0, { durationSeconds: 30.000001 }),
        chunk(1, { startSeconds: 30.0000005 }),
      ),
    ).toBe(true);
  });

  it('breaks on a time gap (a lost chunk, a takeover)', () => {
    expect(continues(chunk(0), chunk(2))).toBe(false);
    expect(continues(chunk(0), chunk(1, { startSeconds: 30.01 }))).toBe(false);
  });

  it('breaks when the recorder changes', () => {
    expect(continues(chunk(0), chunk(1, { recorder: 'rec-b' }))).toBe(false);
  });

  it('breaks when sync and epochSync disagree on one side only', () => {
    const arrival = { sync: 'arrival', epochSync: 'sr' };
    expect(continues(chunk(0), chunk(1, arrival))).toBe(false);
    expect(continues(chunk(0, arrival), chunk(1))).toBe(false);
    // two chunks of the same takeover on the other clock line up with each other
    expect(continues(chunk(0, arrival), chunk(1, arrival))).toBe(true);
  });

  it('breaks after a recovered chunk (its recorder died)', () => {
    expect(continues(chunk(0, { recovered: true }), chunk(1))).toBe(false);
  });
});

describe('buildRecordingPlan', () => {
  it('lists every chunk with its duration, in one segment', () => {
    const plan = buildRecordingPlan([chunk(0), chunk(1), chunk(2)], 600);
    expect(plan).toEqual({
      entries: [0, 1, 2].map((seq) => ({
        seq,
        path: `/r/c-${seq}.webm`,
        durationSeconds: 30,
        segment: 0,
        needsSilence: false,
      })),
      durationSeconds: 90,
      hasAudio: true,
      width: 1920,
      height: 1080,
      segments: 1,
      startSeconds: 0,
    });
    expect(concatList(plan)).toBe(
      [
        'ffconcat version 1.0',
        "file '/r/c-0.webm'",
        'duration 30.000000',
        "file '/r/c-1.webm'",
        'duration 30.000000',
        "file '/r/c-2.webm'",
        'duration 30.000000',
        '',
      ].join('\n'),
    );
  });

  it('starts on the chunk boundary that covers the window', () => {
    const chunks = Array.from({ length: 30 }, (_, i) => chunk(i));
    const plan = buildRecordingPlan(chunks, 600);
    expect(plan.entries[0].seq).toBe(10);
    expect(plan.durationSeconds).toBe(600);
    expect(plan.startSeconds).toBe(300);
    expect(buildRecordingPlan(chunks, 590).entries[0].seq).toBe(10);
    expect(buildRecordingPlan(chunks, 601).entries[0].seq).toBe(9);
  });

  it('tolerates gaps in seq and makes each break a new segment', () => {
    const plan = buildRecordingPlan(
      [
        chunk(0),
        chunk(1),
        // lost chunk 2; chunk 4 after a takeover, on the other clock
        chunk(3),
        chunk(4, { startSeconds: 125, recorder: 'rec-b', sync: 'arrival' }),
        chunk(5, { startSeconds: 155, recorder: 'rec-b', sync: 'arrival' }),
      ],
      600,
    );
    expect(plan.entries.map((e) => [e.seq, e.segment])).toEqual([
      [0, 0],
      [1, 0],
      [3, 1],
      [4, 2],
      [5, 2],
    ]);
    expect(plan.segments).toBe(3);
    // the gaps collapse: the timeline is the sum of the chunks
    expect(plan.durationSeconds).toBe(150);
  });

  it('marks chunks without audio for a silent track when others have audio', () => {
    const plan = buildRecordingPlan(
      [chunk(0, { hasAudio: false }), chunk(1)],
      600,
    );
    expect(plan.hasAudio).toBe(true);
    expect(plan.entries.map((e) => e.needsSilence)).toEqual([true, false]);

    const silent = buildRecordingPlan(
      [chunk(0, { hasAudio: false }), chunk(1, { hasAudio: false })],
      600,
    );
    expect(silent.hasAudio).toBe(false);
    expect(silent.entries.every((e) => !e.needsSilence)).toBe(true);
  });

  it('takes the largest picture and no start off the epoch clock', () => {
    const plan = buildRecordingPlan(
      [
        chunk(0, { width: 1720, height: 720, sync: 'arrival' }),
        chunk(1, { width: 3440, height: 1440, sync: 'arrival' }),
      ],
      600,
    );
    expect([plan.width, plan.height]).toEqual([3440, 1440]);
    expect(plan.startSeconds).toBeNull();
  });

  it('skips chunks without a length and refuses an empty recording', () => {
    expect(
      buildRecordingPlan([chunk(0, { durationSeconds: 0 }), chunk(1)], 600)
        .entries.length,
    ).toBe(1);
    expect(() => buildRecordingPlan([], 600)).toThrow(/no finished chunks/);
  });

  it('quotes paths for ffconcat', () => {
    const plan = buildRecordingPlan([chunk(0, { path: "/r/it's.webm" })], 600);
    expect(concatList(plan)).toContain("file '/r/it'\\''s.webm'");
  });
});

describe('silenceArgs and snapshotArgs', () => {
  it('copies the video and adds 48 kHz stereo silence of the chunk length', () => {
    expect(silenceArgs('/r/c-0.webm', 30, '/s/silent-0.webm').join(' ')).toBe(
      '-v error -y -i /r/c-0.webm -f lavfi -t 30.000000 -i anullsrc=r=48000:cl=stereo ' +
        '-map 0:v:0 -map 1:a:0 -c:v copy -c:a libopus -b:a 32k -f webm /s/silent-0.webm',
    );
  });

  it('stream-copies the list, with the audio only when the plan has it', () => {
    const plan = { hasAudio: false, width: 1920, height: 1080 };
    expect(snapshotArgs(plan, '/s/plan', '/s/p.webm').join(' ')).toBe(
      '-v error -y -f concat -safe 0 -i /s/plan -map 0:v:0 -c copy -f webm /s/p.webm',
    );
    expect(
      snapshotArgs({ ...plan, hasAudio: true }, '/s/plan', '/s/p.webm'),
    ).toEqual(expect.arrayContaining(['-map', '0:a:0']));
  });

  it('H.264: silence is AAC-LC in Matroska, the preview an MP4', () => {
    expect(
      silenceArgs('/r/c-0.mkv', 30, '/s/silent-0.mkv', 'h264').join(' '),
    ).toBe(
      '-v error -y -i /r/c-0.mkv -f lavfi -t 30.000000 -i anullsrc=r=48000:cl=stereo ' +
        '-map 0:v:0 -map 1:a:0 -c:v copy -c:a aac -profile:a aac_low -b:a 160k -f matroska /s/silent-0.mkv',
    );
    const plan = { hasAudio: true, width: 1920, height: 1080 };
    expect(snapshotArgs(plan, '/s/plan', '/s/p.mp4', 'h264').join(' ')).toBe(
      '-v error -y -f concat -safe 0 -i /s/plan -map 0:v:0 -map 0:a:0 -c copy -f mp4 /s/p.mp4',
    );
  });
});

describe('clipCopyArgs', () => {
  it('seeks the list to the start and copies the range into a faststart MP4', () => {
    const plan = { hasAudio: true, width: 1920, height: 1080 };
    expect(
      clipCopyArgs({
        plan,
        concatPath: '/c/1.mp4.ffconcat',
        startSeconds: 15,
        endSeconds: 50.5,
        outputPath: '/c/1.mp4',
      }).join(' '),
    ).toBe(
      '-v error -y -f concat -safe 0 -ss 15.000 -i /c/1.mp4.ffconcat -map 0:v:0 -map 0:a:0 ' +
        '-c copy -t 35.500 -movflags +faststart -f mp4 /c/1.mp4',
    );
    // From the start: no seek; no audio: no audio map
    expect(
      clipCopyArgs({
        plan: { ...plan, hasAudio: false },
        concatPath: '/c/1.mp4.ffconcat',
        startSeconds: 0,
        endSeconds: 10,
        outputPath: '/c/1.mp4',
      }).join(' '),
    ).toBe(
      '-v error -y -f concat -safe 0 -i /c/1.mp4.ffconcat -map 0:v:0 ' +
        '-c copy -t 10.000 -movflags +faststart -f mp4 /c/1.mp4',
    );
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

  it('gives each hardware encoder its constant-quality settings', () => {
    const nvenc = encoderArgs({
      ...x264,
      encoder: 'h264_nvenc',
      hwQuality: 21,
    });
    expect(nvenc.global).toEqual([]);
    expect(nvenc.video.join(' ')).toContain(
      '-c:v h264_nvenc -preset p4 -tune hq -rc vbr -cq 21 -b:v 0 -spatial-aq 1 -temporal-aq 1',
    );
    const vaapi = encoderArgs({ ...x264, encoder: 'h264_vaapi' });
    expect(vaapi.video.join(' ')).toContain('-rc_mode ICQ -global_quality 25');
    const cqp = encoderArgs({
      ...x264,
      encoder: 'h264_vaapi',
      tier: 'cqp',
    });
    expect(cqp.video.join(' ')).toContain('-rc_mode CQP -qp 25');
    const qsv = encoderArgs({
      ...x264,
      encoder: 'h264_qsv',
      device: '/dev/dri/renderD129',
    });
    expect(qsv.global).toEqual([
      '-init_hw_device',
      'vaapi=va:/dev/dri/renderD129',
      '-init_hw_device',
      'qsv=qs@va',
      '-filter_hw_device',
      'qs',
    ]);
    expect(qsv.filter).toBe('format=nv12');
    expect(qsv.video.join(' ')).toContain('-c:v h264_qsv -global_quality 25');
    const qsvCqp = encoderArgs({ ...x264, encoder: 'h264_qsv', tier: 'cqp' });
    expect(qsvCqp.video.join(' ')).toBe(
      '-c:v h264_qsv -q:v 25 -profile:v high',
    );
  });

  it('drops what older NVENC generations lack, tier by tier', () => {
    const nvenc = (tier?: EncoderTier) =>
      encoderArgs({ ...x264, encoder: 'h264_nvenc', tier }).video.join(' ');
    const common =
      '-c:v h264_nvenc -preset p4 -tune hq -rc vbr -cq 25 -b:v 0 -spatial-aq 1';
    expect(nvenc()).toBe(nvenc('full'));
    expect(nvenc('full')).toBe(
      `${common} -temporal-aq 1 -rc-lookahead 20 -bf 3 -b_ref_mode middle -profile:v high`,
    );
    expect(nvenc('no-bref')).toBe(
      `${common} -temporal-aq 1 -rc-lookahead 20 -bf 3 -profile:v high`,
    );
    expect(nvenc('no-bframes')).toBe(
      `${common} -temporal-aq 1 -rc-lookahead 20 -bf 0 -profile:v high`,
    );
    expect(nvenc('no-temporal-aq')).toBe(
      `${common} -rc-lookahead 20 -bf 0 -profile:v high`,
    );
    expect(ENCODER_TIERS.h264_nvenc).toEqual([
      'full',
      'no-bref',
      'no-bframes',
      'no-temporal-aq',
    ]);
  });

  it('names the configured encoder in a failure message, and reads it back', () => {
    const message = encodeFailureMessage('h264_qsv', 'ffmpeg exited with 1');
    expect(message).toBe('h264_qsv encode failed: ffmpeg exited with 1');
    expect(failedEncoder(message)).toBe('h264_qsv');
    expect(failedEncoder('job stalled more than allowable limit')).toBe(
      undefined,
    );
    expect(failedEncoder('rm -rf encode failed: x')).toBe(undefined);
    expect(failedEncoder(undefined)).toBe(undefined);
  });

  it('limits the clip size to what the encoder can do', () => {
    // as recorded, made even
    expect(clipSize(3441, 1439, 'libx264')).toEqual({
      width: 3440,
      height: 1438,
    });
    expect(clipSize(3440, 1440, 'h264_qsv')).toEqual({
      width: 3440,
      height: 1440,
    });
    // NVENC: 4096 a side, aspect kept
    expect(clipSize(5120, 1440, 'h264_nvenc')).toEqual({
      width: 4096,
      height: 1152,
    });
    // Intel: 4096x2304
    expect(clipSize(3840, 3840, 'h264_vaapi')).toEqual({
      width: 2304,
      height: 2304,
    });
    // libx264: level 5.2's frame size
    expect(clipSize(7680, 4320, 'libx264')).toEqual({
      width: 4096,
      height: 2304,
    });
    expect(clipSize(5120, 1440, 'libx264')).toEqual({
      width: 5120,
      height: 1440,
    });
    // at least 256x144
    expect(clipSize(120, 60, 'h264_nvenc')).toEqual({
      width: 256,
      height: 144,
    });
  });

  it('encodes [start, end) into a fixed even size with AAC-LC', () => {
    const args = clipEncodeArgs({
      plan: { hasAudio: true, width: 3441, height: 1439 },
      concatPath: '/c',
      startSeconds: 100,
      endSeconds: 160,
      settings: x264,
      outputPath: '/o.mp4',
    });
    const line = args.join(' ');
    expect(line).toContain(
      '-f concat -safe 0 -ss 100.000 -i /c -map 0:v:0 -map 0:a:0',
    );
    expect(line).toContain(
      'scale=3440:1438:force_original_aspect_ratio=decrease,pad=3440:1438:(ow-iw)/2:(oh-ih)/2,format=yuv420p',
    );
    // the recorded frame timing, not a guessed constant rate
    expect(line).toContain(
      '-fps_mode passthrough -enc_time_base:v demux -c:v libx264',
    );
    expect(line).toContain(
      '-af aresample=async=1:first_pts=0 -c:a aac -profile:a aac_low',
    );
    expect(line).toContain('-t 60.000 -movflags +faststart -f mp4 /o.mp4');
  });

  it('encodes video only when the plan has no audio', () => {
    const args = clipEncodeArgs({
      plan: { hasAudio: false, width: 1920, height: 1080 },
      concatPath: '/c',
      startSeconds: 0,
      endSeconds: 10,
      settings: x264,
      outputPath: '/o.mp4',
    });
    expect(args).not.toContain('0:a:0');
    expect(args).not.toContain('aac');
  });
});

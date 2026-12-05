import { describeEncoder, ffmpegReason, prepareEncoder } from './encoder-check';
import type { ReplayEncoderSettings } from '../livekit/replay-recording.config';

const VERSION =
  'ffmpeg version 8.1.4 Copyright (c) 2000-2026 the FFmpeg developers';
const ENCODERS = `Encoders:
 V....D libx264              libx264 H.264 / AVC / MPEG-4 AVC (codec h264)
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder (codec h264)
 V..... h264_qsv             H.264 (Intel Quick Sync Video acceleration) (codec h264)
 V....D h264_vaapi           H.264/AVC (VAAPI) (codec h264)
`;

const settings = (
  overrides: Partial<ReplayEncoderSettings> = {},
): ReplayEncoderSettings => ({
  encoder: 'libx264',
  device: '',
  x264Preset: 'faster',
  x264Crf: 18,
  hwQuality: 23,
  fallback: true,
  ...overrides,
});

/** run() answering -version and -encoders, then the given test encodes */
function ffmpeg(...encodes: (Error | null)[]) {
  const run = jest
    .fn()
    .mockResolvedValueOnce(VERSION)
    .mockResolvedValueOnce(ENCODERS);
  for (const result of encodes) {
    if (result) run.mockRejectedValueOnce(result);
    else run.mockResolvedValueOnce('');
  }
  return run;
}

const testArgs = (run: jest.Mock, call: number) =>
  (run.mock.calls[call][0] as string[]).join(' ');

describe('prepareEncoder', () => {
  it('passes after a one-frame test encode, with the ffmpeg version', async () => {
    const run = ffmpeg(null);
    const result = await prepareEncoder(settings(), run);
    expect(result).toEqual({
      ok: true,
      prepared: { settings: settings(), ffmpegVersion: '8.1.4' },
    });
    const line = testArgs(run, 2);
    expect(line).toContain('-f lavfi -i color=c=black:s=256x144:r=30:d=1');
    expect(line).toContain('-frames:v 1');
    expect(line).toContain('-c:v libx264 -preset faster -crf 18');
    expect(line).toMatch(/-f null -$/);
  });

  it('finds the render node for QSV and test-encodes on it', async () => {
    const run = ffmpeg(null);
    const findNode = jest.fn().mockReturnValue('/dev/dri/renderD129');
    const result = await prepareEncoder(
      settings({ encoder: 'h264_qsv' }),
      run,
      findNode,
    );
    expect(findNode).toHaveBeenCalledWith('h264_qsv');
    expect(result.ok && result.prepared.settings.device).toBe(
      '/dev/dri/renderD129',
    );
    expect(testArgs(run, 2)).toContain(
      '-init_hw_device vaapi=va:/dev/dri/renderD129 -init_hw_device qsv=qs@va',
    );
  });

  it('keeps a configured render node', async () => {
    const run = ffmpeg(null);
    const findNode = jest.fn();
    await prepareEncoder(
      settings({ encoder: 'h264_vaapi', device: '/dev/dri/renderD130' }),
      run,
      findNode,
    );
    expect(findNode).not.toHaveBeenCalled();
    expect(testArgs(run, 2)).toMatch(
      /^-v error -nostdin -vaapi_device \/dev\/dri\/renderD130 /,
    );
  });

  it('falls back to constant QP when VAAPI has no ICQ', async () => {
    const run = ffmpeg(
      new Error('ffmpeg exited with 1: rc mode not supported'),
      null,
    );
    const result = await prepareEncoder(
      settings({ encoder: 'h264_vaapi', device: '/dev/dri/renderD128' }),
      run,
    );
    expect(testArgs(run, 2)).toContain('-rc_mode ICQ -global_quality 23');
    expect(testArgs(run, 3)).toContain('-rc_mode CQP -qp 23');
    expect(result.ok && result.prepared.settings.tier).toBe('cqp');
    expect(result.ok && result.prepared.skippedTiers).toEqual([
      'icq: rc mode not supported',
    ]);
  });

  it('falls back to constant QP when QSV has no ICQ', async () => {
    const run = ffmpeg(
      new Error(
        'ffmpeg exited with 1: Selected ratecontrol mode is unsupported',
      ),
      null,
    );
    const result = await prepareEncoder(
      settings({ encoder: 'h264_qsv', device: '/dev/dri/renderD128' }),
      run,
    );
    expect(testArgs(run, 2)).toContain('-c:v h264_qsv -global_quality 23');
    expect(testArgs(run, 3)).toContain('-c:v h264_qsv -q:v 23');
    expect(result.ok && result.prepared.settings.tier).toBe('cqp');
  });

  it('uses the full NVENC settings where the GPU has every feature', async () => {
    const run = ffmpeg(null);
    const result = await prepareEncoder(
      settings({ encoder: 'h264_nvenc' }),
      run,
    );
    expect(result.ok && result.prepared.settings.tier).toBe('full');
    expect(result.ok && result.prepared.skippedTiers).toBeUndefined();
    expect(testArgs(run, 2)).toContain('-bf 3 -b_ref_mode middle');
    expect(run).toHaveBeenCalledTimes(3);
  });

  it.each([
    ['no-bref', 1, ['B frames as references are not supported']],
    [
      'no-bframes',
      2,
      ['B frames as references are not supported', 'Max B-frames 3 exceed 0'],
    ],
    [
      'no-temporal-aq',
      3,
      [
        'B frames as references are not supported',
        'Max B-frames 3 exceed 0',
        'Temporal AQ not supported',
      ],
    ],
  ])(
    'steps NVENC down to %s on an older GPU',
    async (tier, failed, reasons: string[]) => {
      const run = ffmpeg(
        ...reasons.map(
          (reason) => new Error(`ffmpeg exited with 1: ${reason}`),
        ),
        null,
      );
      const result = await prepareEncoder(
        settings({ encoder: 'h264_nvenc' }),
        run,
      );
      expect(result.ok && result.prepared.settings.tier).toBe(tier);
      const tiers = ['full', 'no-bref', 'no-bframes', 'no-temporal-aq'];
      expect(result.ok && result.prepared.skippedTiers).toEqual(
        reasons.map((reason, i) => `${tiers[i]}: ${reason}`),
      );
      // the tier that worked is the last test encode
      expect(run).toHaveBeenCalledTimes(3 + failed);
      expect(testArgs(run, 2 + failed)).toContain(
        tier === 'no-temporal-aq' ? '-spatial-aq 1 -rc-lookahead 20 -bf 0' : '',
      );
    },
  );

  it('gives one reason when every NVENC tier fails the same way', async () => {
    const noGpu = () =>
      new Error('ffmpeg exited with 1: Cannot load libnvidia-encode.so.1');
    const run = ffmpeg(noGpu(), noGpu(), noGpu(), noGpu());
    const result = await prepareEncoder(
      settings({ encoder: 'h264_nvenc' }),
      run,
    );
    expect(!result.ok && result.problem).toMatch(
      /^REPLAY_ENCODER=h264_nvenc: a test encode failed: Cannot load libnvidia-encode\.so\.1\. NVENC needs/,
    );
    expect(run).toHaveBeenCalledTimes(6);
  });

  it('lists each tier when they fail differently', async () => {
    const run = ffmpeg(
      new Error(
        'ffmpeg exited with 1: B frames as references are not supported',
      ),
      new Error(
        'ffmpeg exited with 1: OpenEncodeSessionEx failed: out of memory',
      ),
      new Error(
        'ffmpeg exited with 1: OpenEncodeSessionEx failed: out of memory',
      ),
      new Error(
        'ffmpeg exited with 1: OpenEncodeSessionEx failed: out of memory',
      ),
    );
    const result = await prepareEncoder(
      settings({ encoder: 'h264_nvenc' }),
      run,
    );
    expect(!result.ok && result.problem).toContain(
      'failed: full: B frames as references are not supported; no-bref: OpenEncodeSessionEx failed: out of memory;',
    );
  });

  it('fails without a render node', async () => {
    const run = ffmpeg();
    const result = await prepareEncoder(
      settings({ encoder: 'h264_qsv' }),
      run,
      () => null,
    );
    expect(result.ok).toBe(false);
    expect(!result.ok && result.problem).toMatch(
      /^REPLAY_ENCODER=h264_qsv: no Intel render node in \/dev\/dri\. QSV needs an Intel GPU/,
    );
    expect(run).toHaveBeenCalledTimes(2);
  });

  it('fails without a test encode when ffmpeg lacks the encoder', async () => {
    const run = jest
      .fn()
      .mockResolvedValueOnce(VERSION)
      .mockResolvedValueOnce(' V....D libx264  libx264 H.264');
    const result = await prepareEncoder(
      settings({ encoder: 'h264_nvenc' }),
      run,
    );
    expect(!result.ok && result.problem).toBe(
      'REPLAY_ENCODER=h264_nvenc, but this ffmpeg (8.1.4) has no such encoder. The replay worker image has every supported encoder.',
    );
    expect(run).toHaveBeenCalledTimes(2);
  });

  it('names the reason, not the noise, when the test encode fails', async () => {
    const noCuda = () =>
      new Error(
        [
          'ffmpeg exited with 255: [h264_nvenc @ 0x1] Cannot load libcuda.so.1',
          '[h264_nvenc @ 0x1] Failed loading CUDA library',
          '[vost#0:0/h264_nvenc @ 0x2] Task finished with error code: -22 (Invalid argument)',
          '[vost#0:0/h264_nvenc @ 0x2] Terminating thread with return code -22 (Invalid argument)',
          '[out#0/null @ 0x3] Nothing was written into output file, because at least one of its streams received no packets.',
        ].join('\n'),
      );
    // every NVENC tier fails the same way
    const run = ffmpeg(noCuda(), noCuda(), noCuda(), noCuda());
    const result = await prepareEncoder(
      settings({ encoder: 'h264_nvenc' }),
      run,
    );
    expect(!result.ok && result.problem).toBe(
      'REPLAY_ENCODER=h264_nvenc: a test encode failed: [h264_nvenc @ 0x1] Cannot load libcuda.so.1 | [h264_nvenc @ 0x1] Failed loading CUDA library. NVENC needs an NVIDIA GPU in the container (e.g. the nvidia.com/gpu resource, or the NVIDIA runtime) with NVIDIA_DRIVER_CAPABILITIES including "video".',
    );
  });

  it('names the render node when a VAAPI test encode fails both ways', async () => {
    const vaError = new Error(
      'ffmpeg exited with 234: [AVHWDeviceContext @ 0x1] No VA display found for device /dev/dri/renderD128.\nDevice creation failed: -22.',
    );
    const run = ffmpeg(vaError, vaError);
    const result = await prepareEncoder(
      settings({ encoder: 'h264_vaapi', device: '/dev/dri/renderD128' }),
      run,
    );
    expect(!result.ok && result.problem).toContain(
      'REPLAY_ENCODER=h264_vaapi: a test encode on /dev/dri/renderD128 failed: [AVHWDeviceContext @ 0x1] No VA display found for device /dev/dri/renderD128. | Device creation failed: -22.',
    );
  });
});

describe('ffmpegReason', () => {
  it('keeps the last lines when none says why', () => {
    expect(ffmpegReason(new Error('ffmpeg exited with 1: a\nb\nc\nd'))).toBe(
      'b | c | d',
    );
  });
});

describe('describeEncoder', () => {
  it('says what the worker encodes with', () => {
    expect(
      describeEncoder({ settings: settings(), ffmpegVersion: '8.1.4' }),
    ).toBe('libx264 (preset faster, crf 18), ffmpeg 8.1.4');
    expect(
      describeEncoder({
        settings: settings({
          encoder: 'h264_vaapi',
          device: '/dev/dri/renderD128',
          tier: 'icq',
        }),
        ffmpegVersion: '8.1.4',
      }),
    ).toBe(
      'h264_vaapi on /dev/dri/renderD128 (tier icq) (quality 23, libx264 fallback on), ffmpeg 8.1.4',
    );
  });
});

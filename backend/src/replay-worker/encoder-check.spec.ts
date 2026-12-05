import { checkEncoder } from './encoder-check';
import type { ReplayEncoderSettings } from '../livekit/replay-recording.config';

const ENCODERS = `Encoders:
 V....D libx264              libx264 H.264 / AVC / MPEG-4 AVC (codec h264)
 V....D h264_vaapi           H.264/AVC (VAAPI) (codec h264)
`;

const settings = (
  overrides: Partial<ReplayEncoderSettings> = {},
): ReplayEncoderSettings => ({
  encoder: 'libx264',
  device: '/dev/dri/renderD128',
  x264Preset: 'faster',
  x264Crf: 18,
  ...overrides,
});

describe('checkEncoder', () => {
  it('passes after listing the encoder and a one-frame test encode', async () => {
    const run = jest.fn().mockResolvedValue(ENCODERS);
    await expect(checkEncoder(settings(), run)).resolves.toBeNull();
    expect(run).toHaveBeenCalledTimes(2);
    const testArgs: string[] = run.mock.calls[1][0];
    const line = testArgs.join(' ');
    expect(line).toContain('-f lavfi -i color=c=black:s=256x144:r=30:d=1');
    expect(line).toContain('-frames:v 1');
    expect(line).toContain('-c:v libx264 -preset faster -crf 18');
    expect(line).toMatch(/-f null -$/);
  });

  it('test-encodes on the configured device for VAAPI', async () => {
    const run = jest.fn().mockResolvedValue(ENCODERS);
    await checkEncoder(
      settings({ encoder: 'h264_vaapi', device: '/dev/dri/renderD129' }),
      run,
    );
    const line = (run.mock.calls[1][0] as string[]).join(' ');
    expect(line).toMatch(
      /^-v error -nostdin -vaapi_device \/dev\/dri\/renderD129 /,
    );
    expect(line).toContain('-vf format=nv12,hwupload -c:v h264_vaapi');
  });

  it('fails without a test encode when ffmpeg lacks the encoder', async () => {
    const run = jest.fn().mockResolvedValue(ENCODERS);
    await expect(
      checkEncoder(settings({ encoder: 'h264_nvenc' }), run),
    ).resolves.toBe(
      'REPLAY_ENCODER=h264_nvenc, but this ffmpeg has no such encoder',
    );
    expect(run).toHaveBeenCalledTimes(1);
  });

  it('fails with the device and the ffmpeg error when the test encode fails', async () => {
    const run = jest
      .fn()
      .mockResolvedValueOnce(ENCODERS)
      .mockRejectedValueOnce(
        new Error(
          'ffmpeg exited with 234: [AVHWDeviceContext] Failed to initialise VAAPI connection: -1 (unknown libva error).\nDevice creation failed: -5.',
        ),
      );
    const problem = await checkEncoder(
      settings({ encoder: 'h264_vaapi' }),
      run,
    );
    expect(problem).toContain(
      'REPLAY_ENCODER=h264_vaapi: a test encode on /dev/dri/renderD128 (REPLAY_ENCODER_DEVICE) failed',
    );
    expect(problem).toContain('Failed to initialise VAAPI connection');
    expect(problem).toContain('Device creation failed: -5.');
  });

  it('names no device for a failing NVENC or libx264 test encode', async () => {
    const run = jest
      .fn()
      .mockResolvedValueOnce(` V....D h264_nvenc  NVIDIA NVENC H.264 encoder`)
      .mockRejectedValueOnce(
        new Error('ffmpeg exited with 1: Cannot load libnvidia-encode.so.1'),
      );
    const problem = await checkEncoder(
      settings({ encoder: 'h264_nvenc' }),
      run,
    );
    expect(problem).toMatch(
      /^REPLAY_ENCODER=h264_nvenc: a test encode failed\./,
    );
    expect(problem).toContain('Cannot load libnvidia-encode.so.1');
  });
});

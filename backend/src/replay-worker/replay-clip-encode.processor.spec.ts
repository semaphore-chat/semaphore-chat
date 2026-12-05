import { promises as fs } from 'fs';
import { mkdtempSync } from 'fs';
import { tmpdir } from 'os';
import { join } from 'path';
import { runFfmpeg } from '@/livekit/ffmpeg-exec';
import type { ReplayEncoderSettings } from '@/livekit/replay-recording.config';
import { ReplayClipEncodeProcessor } from './replay-clip-encode.processor';

jest.mock('@/livekit/ffmpeg-exec', () => ({ runFfmpeg: jest.fn() }));
const run = runFfmpeg as jest.MockedFunction<typeof runFfmpeg>;

const settings = (
  overrides: Partial<ReplayEncoderSettings> = {},
): ReplayEncoderSettings => ({
  encoder: 'h264_nvenc',
  device: '',
  x264Preset: 'faster',
  x264Crf: 18,
  hwQuality: 23,
  fallback: true,
  ...overrides,
});

function job(dir: string) {
  return {
    id: 'enc-1',
    parent: { id: 'clip-1' },
    data: {
      source: {
        concat: 'ffconcat version 1.0\n',
        hasAudio: true,
        width: 1920,
        height: 1080,
      },
      startSeconds: 0,
      endSeconds: 10,
      outputPath: join(dir, 'clip.mp4'),
    },
  } as any;
}

const encoderOf = (call: number) => {
  const args = run.mock.calls[call][0];
  return args[args.indexOf('-c:v') + 1];
};

describe('ReplayClipEncodeProcessor', () => {
  let dir: string;
  beforeEach(() => {
    run.mockReset();
    dir = mkdtempSync(join(tmpdir(), 'encode-spec-'));
  });
  afterEach(() => fs.rm(dir, { recursive: true, force: true }));

  it('encodes with the prepared encoder and says which', async () => {
    run.mockResolvedValue('');
    const processor = new ReplayClipEncodeProcessor({
      settings: settings(),
      ffmpegVersion: '8.1.4',
    });
    await expect(processor.process(job(dir))).resolves.toEqual({
      outputPath: join(dir, 'clip.mp4'),
      encoder: 'h264_nvenc',
      fallback: false,
    });
    expect(run).toHaveBeenCalledTimes(1);
    expect(encoderOf(0)).toBe('h264_nvenc');
    // the concat list is gone
    await expect(fs.stat(join(dir, 'clip.mp4.ffconcat'))).rejects.toThrow();
  });

  it('encodes again with libx264 when the hardware encoder fails', async () => {
    run
      .mockRejectedValueOnce(
        new Error(
          'ffmpeg exited with 1: OpenEncodeSessionEx failed: out of memory',
        ),
      )
      .mockResolvedValueOnce('');
    const processor = new ReplayClipEncodeProcessor({
      settings: settings(),
      ffmpegVersion: '8.1.4',
    });
    // the configured encoder, with the fallback flagged
    await expect(processor.process(job(dir))).resolves.toMatchObject({
      encoder: 'h264_nvenc',
      fallback: true,
    });
    expect(encoderOf(0)).toBe('h264_nvenc');
    expect(encoderOf(1)).toBe('libx264');
  });

  it('fails the job without a fallback when it is off, or for libx264', async () => {
    for (const s of [
      settings({ fallback: false }),
      settings({ encoder: 'libx264' }),
    ]) {
      run.mockReset();
      run.mockRejectedValue(new Error('ffmpeg exited with 1: broken'));
      await fs.writeFile(join(dir, 'clip.mp4'), 'partial');
      const processor = new ReplayClipEncodeProcessor({
        settings: s,
        ffmpegVersion: '8.1.4',
      });
      // the message names the configured encoder, for the API's metric
      await expect(processor.process(job(dir))).rejects.toThrow(
        `${s.encoder} encode failed: ffmpeg exited with 1: broken`,
      );
      expect(run).toHaveBeenCalledTimes(1);
      // no partial output left behind
      await expect(fs.stat(join(dir, 'clip.mp4'))).rejects.toThrow();
    }
  });
});

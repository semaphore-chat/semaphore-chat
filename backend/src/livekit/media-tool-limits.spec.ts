/**
 * Every caller of ffmpeg and ffprobe, down to the process it starts: each one
 * goes through the shell that sets the memory limit.
 */
import { spawn } from 'child_process';
import { EventEmitter } from 'events';
import { mkdtemp, rm } from 'fs/promises';
import { tmpdir } from 'os';
import { join } from 'path';
import { ServiceUnavailableException } from '@nestjs/common';
import {
  MEDIA_TOOL_MAX_OUTPUT_BYTES,
  MEDIA_TOOL_MEMORY_LIMIT_KIB,
  MEDIA_TOOL_STACK_KIB,
  MEDIA_TOOL_THREADS,
} from '@/common/constants/media-limits.constant';
import { mediaProcessSlots } from '@/common/utils/process-slots.util';
import { MediaDimensionsService } from '@/file/media-dimensions.service';
import { ThumbnailService } from '@/file/thumbnail.service';
import { FileUploadService } from '@/file-upload/file-upload.service';
import { StorageType } from '@/storage/storage.service';
import * as ffmpegExec from './ffmpeg-exec';
import { FfmpegService } from './ffmpeg.service';
import { FfmpegProvider } from './providers/ffmpeg.provider';
import { ReplayPassthroughService } from './replay-passthrough.service';

jest.mock('child_process', () => ({
  ...jest.requireActual<object>('child_process'),
  spawn: jest.fn(),
}));

const spawnMock = spawn as unknown as jest.Mock;

/** A process that prints one JSON probe result and succeeds. */
function fakeChild() {
  const child = Object.assign(new EventEmitter(), {
    stdout: new EventEmitter(),
    stderr: new EventEmitter(),
    kill: jest.fn(),
  });
  setImmediate(() => {
    child.stdout.emit(
      'data',
      Buffer.from(
        JSON.stringify({
          streams: [{ codec_type: 'video', width: 2, height: 2 }],
          format: { duration: '3' },
        }),
      ),
    );
    child.emit('close', 0, null);
  });
  return child;
}

/** The tools started, after checking that each was started with the limit. */
function toolsStarted(): string[] {
  return spawnMock.mock.calls.map(([command, args]) => {
    const [flag, script, tool] = args as string[];
    expect(command).toBe('/bin/sh');
    expect(flag).toBe('-c');
    // 2 MiB of stack per thread, 640 MiB of address space
    expect(script).toBe('ulimit -s 2048 && ulimit -v 655360 && exec "$0" "$@"');
    return tool;
  });
}

describe('media tool limits, the numbers', () => {
  it('keeps one run small enough for the 1 GiB container', () => {
    expect(MEDIA_TOOL_MEMORY_LIMIT_KIB).toBe(640 * 1024);
    expect(MEDIA_TOOL_STACK_KIB).toBe(2 * 1024);
    expect(MEDIA_TOOL_THREADS).toBe(1);
    expect(MEDIA_TOOL_MAX_OUTPUT_BYTES).toBe(8 * 1024 * 1024);
  });
});

describe('media tool limits, per caller', () => {
  const provider = new FfmpegProvider();
  const storage = {
    ensureDirectory: jest.fn().mockResolvedValue(undefined),
    deleteFile: jest.fn().mockResolvedValue(undefined),
  };
  const thumbnails = new ThumbnailService(
    { get: () => undefined } as never,
    storage as never,
    provider,
  );
  let dir: string;
  const run = jest.spyOn(ffmpegExec, 'runFfmpeg');

  /** The time limit of each run, in order. */
  const timeLimits = () => run.mock.calls.map(([, o]) => o.timeoutMs);

  beforeAll(async () => {
    dir = await mkdtemp(join(tmpdir(), 'media-callers-'));
  });

  afterAll(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  beforeEach(() => {
    run.mockClear();
    spawnMock.mockReset().mockImplementation(fakeChild);
  });

  it('attachment dimensions', async () => {
    const dimensions = new MediaDimensionsService(provider);

    await expect(dimensions.read('/f.mp4', 'video/mp4')).resolves.toEqual({
      width: 2,
      height: 2,
    });
    expect(toolsStarted()).toEqual(['ffprobe']);
    expect(timeLimits()).toEqual([10_000]);
  });

  it('video poster', async () => {
    await thumbnails.generateVideoThumbnail('/f.mp4', 'id');

    // The fake writes no picture, so the first one is asked for too
    expect(toolsStarted()).toEqual(['ffmpeg', 'ffmpeg']);
    expect(timeLimits()).toEqual([30_000, 30_000]);
  });

  it('image thumbnail', async () => {
    await thumbnails.generateImageThumbnail(
      '/f.png',
      'id',
      StorageType.LOCAL,
      'image/png',
      null,
    );

    expect(toolsStarted()).toEqual(['ffmpeg']);
    expect(timeLimits()).toEqual([30_000]);
  });

  it('replay clip duration', async () => {
    await expect(
      new FfmpegService(provider).getVideoDuration('/f.mp4'),
    ).resolves.toBe(3);
    expect(toolsStarted()).toEqual(['ffprobe']);
    expect(timeLimits()).toEqual([30_000]);
  });

  it('replay clip copy, with its silent track', async () => {
    const service = new ReplayPassthroughService(
      { get: () => undefined } as never,
      {} as never,
      storage as never,
      {} as never,
      {} as never,
    );

    await service.copyClip(
      {
        source: {
          concat: '',
          entries: [
            {
              seq: 0,
              path: join(dir, 'c.mkv'),
              durationSeconds: 30,
              segment: 0,
              needsSilence: true,
            },
          ],
          durationSeconds: 30,
          hasAudio: true,
          width: 2,
          height: 2,
        },
        startSeconds: 0,
        endSeconds: 10,
        outputPath: join(dir, 'clip.mp4'),
      },
      'clip',
    );

    expect(toolsStarted()).toEqual(['ffmpeg', 'ffmpeg']);
    // The silent track, then the copy
    expect(timeLimits()).toEqual([60_000, 120_000]);
  });

  describe('soundboard sound length', () => {
    const uploads = Object.assign(
      Object.create(FileUploadService.prototype) as object,
      {
        ffmpegProvider: provider,
        logger: { warn: jest.fn() },
        cleanupFile: jest.fn().mockResolvedValue(undefined),
      },
    ) as unknown as {
      assertSoundboardDuration(file: object): Promise<void>;
      cleanupFile: jest.Mock;
    };
    const file = { path: '/s.ogg', originalname: 's.ogg' };

    it('is read under the limit', async () => {
      await uploads.assertSoundboardDuration(file);

      expect(toolsStarted()).toEqual(['ffprobe']);
      expect(timeLimits()).toEqual([30_000]);
    });

    it('waits for the media slot, and says to try again when none comes free', async () => {
      jest.useFakeTimers();
      let free: () => void = () => undefined;
      const holder = mediaProcessSlots.run(
        () => new Promise<void>((resolve) => (free = resolve)),
      );
      try {
        const refused = expect(
          uploads.assertSoundboardDuration(file),
        ).rejects.toThrow(ServiceUnavailableException);
        await jest.advanceTimersByTimeAsync(60_000);
        await refused;

        expect(spawnMock).not.toHaveBeenCalled();
        expect(uploads.cleanupFile).toHaveBeenCalledWith(file.path);
      } finally {
        free();
        await holder;
        jest.useRealTimers();
      }
    });
  });
});

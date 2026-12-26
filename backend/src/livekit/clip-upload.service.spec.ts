import { ServiceUnavailableException } from '@nestjs/common';
import { isUUID } from 'class-validator';
import { existsSync, readFileSync } from 'fs';
import { Readable } from 'stream';
import { MEDIA_SLOT_WAIT_MS } from '@/common/constants/media-limits.constant';
import { mediaProcessSlots } from '@/common/utils/process-slots.util';
import { ClipUploadService, clipPostNonce } from './clip-upload.service';
import { runFfmpeg } from './ffmpeg-exec';

jest.mock('./ffmpeg-exec', () => ({ runFfmpeg: jest.fn() }));

const run = jest.mocked(runFfmpeg);
const STREAMS = JSON.stringify({
  streams: [{ codec_type: 'video', codec_name: 'h264' }],
});
const PACKETS = '0.000000,1.000000\n1.000000,1.000000\n';

describe('ClipUploadService reading a file', () => {
  /** The paths ffprobe was given, and what was in them then. */
  let read: { path: string; bytes: string }[];
  let service: ClipUploadService;
  let getReadStream: jest.Mock;
  let packets: string;
  /** The first video packets' times with the edit list applied. */
  let shown: string;
  let saved: jest.Mock;

  beforeEach(() => {
    read = [];
    packets = PACKETS;
    shown = '0.000000,\n';
    run.mockReset().mockImplementation((args: string[]) => {
      const path = args[args.length - 1];
      read.push({ path, bytes: readFileSync(path, 'utf8') });
      if (args.includes('json')) return Promise.resolve(STREAMS);
      return Promise.resolve(
        args.includes('-ignore_editlist') ? packets : shown,
      );
    });
    saved = jest.fn().mockResolvedValue({ id: 'clip-1' });
    getReadStream = jest.fn(() => Promise.resolve(Readable.from(['video'])));
    const file = {
      id: 'file-1',
      size: 5,
      mimeType: 'video/mp4',
      storageType: 'S3',
      storagePath: 'uploads/file-1',
      thumbnailPath: 'thumbnails/file-1.jpg',
    };
    const db = {
      file: { findFirst: jest.fn().mockResolvedValue(file) },
      replayClip: {
        findFirst: jest.fn().mockResolvedValue(null),
        findUnique: jest.fn().mockResolvedValue({ id: 'clip-1' }),
      },
      $transaction: jest.fn((work: (tx: unknown) => unknown) =>
        work({
          $queryRaw: jest.fn(),
          file: {
            findFirst: jest.fn().mockResolvedValue(file),
            update: jest.fn(),
            updateMany: jest.fn(),
          },
          replayClip: {
            findFirst: jest.fn().mockResolvedValue(null),
            create: saved,
          },
        }),
      ),
    };
    service = new ClipUploadService(
      db as never,
      { getProvider: () => ({ getReadStream }) } as never,
      {} as never,
      {} as never,
      {} as never,
      { toResponse: (clip: unknown) => clip } as never,
    );
  });

  const register = () =>
    service.registerClip('user-1', { fileId: 'file-1', hasVoices: false });

  it('reads a copy of a stored file and removes it', async () => {
    await register();

    expect(read.map((r) => r.bytes)).toEqual(['video', 'video', 'video']);
    expect(existsSync(read[0].path)).toBe(false);
  });

  const storedSeconds = () =>
    (saved.mock.calls[0] as [{ data: { durationSeconds: number } }])[0].data
      .durationSeconds;

  it('lists the length that plays, not what an edit list hides', async () => {
    packets = '0.000000,4.500000\n';
    shown = '-3.500000,\n-3.466678,\n0.000000,\n';

    await register();

    expect(storedSeconds()).toBe(1);
  });

  it('limits everything in the file, hidden part included', async () => {
    packets = '0.000000,1211.000000\n';
    shown = '-600.000000,\n';

    await expect(register()).rejects.toThrow('at most 20 minutes');
  });

  it('removes the copy when the file is refused', async () => {
    packets = '0.000000,1300.000000\n';

    await expect(register()).rejects.toThrow('at most 20 minutes');

    expect(existsSync(read[0].path)).toBe(false);
  });

  it('takes twenty minutes and the keyframe before them', async () => {
    packets = '0.000000,1210.000000\n';

    await expect(register()).resolves.toBeDefined();
  });

  it('reads only as MP4, with the pixel cap and a bounded packet list', async () => {
    await register();

    for (const [args, options] of run.mock.calls) {
      expect(args.join(' ')).toContain('-max_pixels 50000000');
      expect(args.join(' ')).toContain('-f mp4');
      expect(options).toEqual({ timeoutMs: 30_000, binary: 'ffprobe' });
    }
    const list = run.mock.calls[1][0].join(' ');
    expect(list).toContain('-ignore_editlist 1');
    expect(list).toContain('-read_intervals %+#200001');
  });

  it('refuses a file with more packets than it will count', async () => {
    packets = '0.000000,0.000001\n'.repeat(200_001);

    await expect(register()).rejects.toThrow('too many frames');
  });

  it('asks to try again when ffprobe runs out of time', async () => {
    run.mockRejectedValue(new Error('ffprobe timed out'));

    await expect(register()).rejects.toThrow(ServiceUnavailableException);
  });

  it('checks one file at a time', async () => {
    let atOnce = 0;
    let most = 0;
    getReadStream.mockImplementation(async () => {
      most = Math.max(most, ++atOnce);
      await new Promise((done) => setImmediate(done));
      return Readable.from(['video']);
    });
    run.mockImplementation((args: string[]) => {
      if (args.includes('json')) return Promise.resolve(STREAMS);
      if (args.includes('-ignore_editlist')) atOnce--;
      return Promise.resolve(PACKETS);
    });

    await Promise.all([register(), register(), register()]);

    expect(most).toBe(1);
  });

  it('answers try again, without copying, when no slot comes free', async () => {
    jest.useFakeTimers();
    let free!: () => void;
    const busy = mediaProcessSlots.run(
      () => new Promise<void>((resolve) => (free = resolve)),
    );
    try {
      const refused = expect(register()).rejects.toThrow(
        ServiceUnavailableException,
      );
      await jest.advanceTimersByTimeAsync(MEDIA_SLOT_WAIT_MS);
      await refused;
      expect(getReadStream).not.toHaveBeenCalled();
      expect(run).not.toHaveBeenCalled();
    } finally {
      free();
      await busy;
      jest.useRealTimers();
    }
  });
});

describe('ClipUploadService refusals', () => {
  const file = { id: 'file-1' };
  const service = (upload: unknown, channel: unknown) =>
    new ClipUploadService(
      {
        file: { findFirst: jest.fn().mockResolvedValue(upload) },
        replayClip: { findFirst: jest.fn().mockResolvedValue(null) },
        channel: { findUnique: jest.fn().mockResolvedValue(channel) },
      } as never,
      {} as never,
      { userHasChannelActions: () => Promise.resolve(false) } as never,
      {} as never,
      {} as never,
      {} as never,
    );
  const toChannel = {
    fileId: 'file-1',
    hasVoices: false,
    destination: 'channel' as const,
    targetChannelId: 'channel-1',
  };

  it('says the upload is gone with its own code', async () => {
    await expect(
      service(null, null).registerClip('user-1', toChannel),
    ).rejects.toMatchObject({
      status: 404,
      response: { errorCode: 'CLIP_UPLOAD_NOT_FOUND' },
    });
  });

  it.each([
    [404, null],
    [403, { id: 'channel-1' }],
  ])('says the place refused it (%i)', async (status, channel) => {
    await expect(
      service(file, channel).registerClip('user-1', toChannel),
    ).rejects.toMatchObject({
      status,
      response: { errorCode: 'CLIP_DESTINATION_REFUSED' },
    });
  });
});

describe('clipPostNonce', () => {
  it('is a UUID, the same for one clip and place', () => {
    const nonce = clipPostNonce('clip-1', 'channel-1');

    expect(isUUID(nonce)).toBe(true);
    expect(clipPostNonce('clip-1', 'channel-1')).toBe(nonce);
  });

  it('differs by clip and by place', () => {
    const nonce = clipPostNonce('clip-1', 'channel-1');

    expect(clipPostNonce('clip-2', 'channel-1')).not.toBe(nonce);
    expect(clipPostNonce('clip-1', 'channel-2')).not.toBe(nonce);
  });
});

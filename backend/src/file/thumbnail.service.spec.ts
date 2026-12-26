import { Logger } from '@nestjs/common';
import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ThumbnailService } from './thumbnail.service';
import { StorageService, StorageType } from '@/storage/storage.service';
import { FfmpegProvider } from '@/livekit/providers/ffmpeg.provider';
import type { IStorageProvider } from '@/storage/interfaces/storage-provider.interface';
import { mkdir, mkdtemp, readdir, rm, stat, writeFile } from 'fs/promises';
import { tmpdir } from 'os';
import { join } from 'path';
import { MEDIA_MAX_PIXELS } from '@/common/constants/media-limits.constant';

jest.mock('fs/promises', () => ({
  ...jest.requireActual<typeof import('fs/promises')>('fs/promises'),
  stat: jest.fn(),
}));
const written = jest.mocked(stat);

/** A PNG signature and IHDR declaring the given size. */
function pngHeader(width: number, height: number): Buffer {
  const header = Buffer.alloc(33);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(header);
  header.writeUInt32BE(13, 8);
  header.write('IHDR', 12, 'latin1');
  header.writeUInt32BE(width, 16);
  header.writeUInt32BE(height, 20);
  header[24] = 16; // bit depth
  header[25] = 6; // RGBA
  return header;
}

describe('ThumbnailService', () => {
  let service: ThumbnailService;
  let storageService: Mocked<StorageService>;
  const mockFfmpegProvider = {
    run: jest.fn(),
    ffprobe: jest.fn(),
    probeStreams: jest.fn(),
  };

  /** The arguments of the only ffmpeg run. */
  const ranArgs = () => mockFfmpegProvider.run.mock.calls[0][0] as string[];

  beforeEach(async () => {
    jest.clearAllMocks();
    mockFfmpegProvider.run.mockReset().mockResolvedValue(undefined);
    written.mockReset().mockResolvedValue({ size: 1 } as never);
    mockFfmpegProvider.probeStreams
      .mockReset()
      .mockResolvedValue({ streams: [] });

    const { unit, unitRef } = await TestBed.solitary(ThumbnailService)
      .mock(FfmpegProvider)
      .final(mockFfmpegProvider)
      .compile();

    service = unit;
    storageService = unitRef.get(StorageService);

    storageService.ensureDirectory.mockResolvedValue(undefined);
    storageService.deleteFile.mockResolvedValue(undefined);
    storageService.createReadStream.mockReturnValue({} as never);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(service).toBeDefined();
  });

  describe('generateVideoThumbnail', () => {
    const filePath = '/uploads/videos/test-video.mp4';
    const fileId = 'file-abc-123';

    it('should ensure thumbnail directory, run ffmpeg, and return the thumbnail path', async () => {
      const result = await service.generateVideoThumbnail(filePath, fileId);

      expect(storageService.ensureDirectory).toHaveBeenCalledWith(
        'uploads/thumbnails',
      );
      expect(mockFfmpegProvider.run).toHaveBeenCalled();
      expect(result).toBe('uploads/thumbnails/file-abc-123.jpg');
    });

    it('takes the first picture when the video ends before the seek', async () => {
      // ffmpeg succeeds and writes nothing then
      written.mockRejectedValueOnce(new Error('ENOENT'));

      await expect(
        service.generateVideoThumbnail(filePath, fileId),
      ).resolves.toBe('uploads/thumbnails/file-abc-123.jpg');

      const [seeked, first] = mockFfmpegProvider.run.mock.calls.map(
        ([args]) => args as string[],
      );
      expect(seeked.slice(0, 2)).toEqual(['-ss', '1']);
      expect(first).toEqual(seeked.slice(2));
    });

    it('has no thumbnail when there is no picture at all', async () => {
      written.mockRejectedValue(new Error('ENOENT'));

      await expect(
        service.generateVideoThumbnail(filePath, fileId),
      ).resolves.toBeNull();
      expect(mockFfmpegProvider.run).toHaveBeenCalledTimes(2);
    });

    it('should return null when ensureDirectory fails', async () => {
      storageService.ensureDirectory.mockRejectedValueOnce(
        new Error('Permission denied'),
      );

      const result = await service.generateVideoThumbnail(filePath, fileId);

      expect(result).toBeNull();
      expect(mockFfmpegProvider.run).not.toHaveBeenCalled();
    });

    it('should run ffmpeg with the arguments and a time limit', async () => {
      await service.generateVideoThumbnail(filePath, fileId);

      expect(mockFfmpegProvider.run).toHaveBeenCalledWith(
        [
          '-ss',
          '1',
          '-max_pixels',
          String(MEDIA_MAX_PIXELS),
          '-i',
          filePath,
          '-y',
          '-vframes',
          '1',
          '-vf',
          'scale=480:-1',
          '-f',
          'image2',
          '-q:v',
          '5',
          'uploads/thumbnails/file-abc-123.jpg',
        ],
        30_000,
      );
    });

    it('should construct the thumbnail path from uploadsDir and fileId', async () => {
      const result = await service.generateVideoThumbnail(
        '/some/other/video.mp4',
        'unique-file-id',
      );

      // uploadsDir defaults to './uploads' when ConfigService returns undefined;
      // path.join normalizes it to 'uploads/thumbnails'
      expect(result).toBe('uploads/thumbnails/unique-file-id.jpg');
      expect(storageService.ensureDirectory).toHaveBeenCalledWith(
        'uploads/thumbnails',
      );
    });
  });

  describe('generateImageThumbnail', () => {
    const filePath = '/uploads/images/photo.jpg';
    const fileId = 'file-image-1';
    const scaleFilter =
      "scale='min(480,iw)':'min(480,ih)':force_original_aspect_ratio=decrease";

    const generate = (dimensions?: { width: number; height: number } | null) =>
      service.generateImageThumbnail(
        filePath,
        fileId,
        StorageType.LOCAL,
        'image/jpeg',
        dimensions,
      );

    const imageArgs = [
      '-max_pixels',
      String(MEDIA_MAX_PIXELS),
      '-i',
      filePath,
      '-y',
      '-frames:v',
      '1',
      '-filter_complex',
      `${scaleFilter}[thumbnail]`,
      '-map',
      '[thumbnail]',
      '-map_metadata',
      '-1',
      '-f',
      'image2',
      '-q:v',
      '5',
      'uploads/thumbnails/file-image-1.jpg',
    ];

    it('generates a bounded JPEG for a landscape image', async () => {
      const result = await generate({ width: 1600, height: 900 });

      expect(storageService.ensureDirectory).toHaveBeenCalledWith(
        'uploads/thumbnails',
      );
      // Never `-noautorotate`: the default rotates EXIF-oriented photos.
      expect(ranArgs()).toEqual(imageArgs);
      expect(result).toBe('uploads/thumbnails/file-image-1.jpg');
    });

    it('uses the same bound for a portrait image', async () => {
      const result = await generate({ width: 900, height: 1600 });

      expect(ranArgs()).toEqual(imageArgs);
      expect(result).toBe('uploads/thumbnails/file-image-1.jpg');
    });

    it('skips an image whose longest side is already the bound', async () => {
      const result = await generate({ width: 480, height: 320 });

      expect(result).toBeNull();
      expect(mockFfmpegProvider.run).not.toHaveBeenCalled();
      expect(storageService.ensureDirectory).not.toHaveBeenCalled();
    });

    it('generates for an image one pixel over the bound', async () => {
      const result = await generate({ width: 481, height: 100 });

      expect(result).toBe('uploads/thumbnails/file-image-1.jpg');
      expect(mockFfmpegProvider.run).toHaveBeenCalledTimes(1);
    });

    it('generates when the dimensions are unknown, without upscaling in the filter', async () => {
      const result = await generate(null);

      expect(result).toBe('uploads/thumbnails/file-image-1.jpg');
      expect(ranArgs()).toContain(`${scaleFilter}[thumbnail]`);
      expect(mockFfmpegProvider.probeStreams).not.toHaveBeenCalled();
    });

    it('generates a thumbnail from the whole picture of a tiled HEIC', async () => {
      const result = await service.generateImageThumbnail(
        filePath,
        fileId,
        StorageType.LOCAL,
        'image/heic',
        { width: 4032, height: 3024 },
      );

      expect(ranArgs()).toEqual(imageArgs);
      expect(result).toBe('uploads/thumbnails/file-image-1.jpg');
      expect(mockFfmpegProvider.probeStreams).not.toHaveBeenCalled();
    });

    it('probes the whole dimensions when a HEIC has no known dimensions', async () => {
      mockFfmpegProvider.probeStreams.mockResolvedValueOnce({
        streams: [{ codec_type: 'video', width: 512, height: 512 }],
        stream_groups: [
          {
            type: 'Tile Grid',
            components: [{ width: 4032, height: 3024 }],
          },
        ],
      });

      const result = await service.generateImageThumbnail(
        filePath,
        fileId,
        StorageType.LOCAL,
        'image/heic',
        null,
      );

      expect(mockFfmpegProvider.probeStreams).toHaveBeenCalledWith(
        filePath,
        expect.any(Number),
        { tiles: true },
      );
      expect(ranArgs()).toEqual(imageArgs);
      expect(result).toBe('uploads/thumbnails/file-image-1.jpg');
    });

    it('refuses a tiled HEIC whose known dimensions are over the pixel cap', async () => {
      const result = await service.generateImageThumbnail(
        filePath,
        fileId,
        StorageType.LOCAL,
        'image/heic',
        { width: 10000, height: 6000 },
      );

      expect(result).toBeNull();
      expect(mockFfmpegProvider.run).not.toHaveBeenCalled();
    });

    it('refuses a tiled HEIC over the pixel cap when its dimensions were not known', async () => {
      mockFfmpegProvider.probeStreams.mockResolvedValueOnce({
        streams: [],
        stream_groups: [
          {
            type: 'Tile Grid',
            components: [{ width: 10000, height: 6000 }],
          },
        ],
      });

      const result = await service.generateImageThumbnail(
        filePath,
        fileId,
        StorageType.LOCAL,
        'image/heic',
        null,
      );

      expect(result).toBeNull();
      expect(mockFfmpegProvider.run).not.toHaveBeenCalled();
    });

    it('refuses a HEIC when its dimensions cannot be probed', async () => {
      mockFfmpegProvider.probeStreams.mockRejectedValueOnce(
        new Error('Invalid data found when processing input'),
      );

      const result = await service.generateImageThumbnail(
        filePath,
        fileId,
        StorageType.LOCAL,
        'image/heic',
        null,
      );

      expect(result).toBeNull();
      expect(mockFfmpegProvider.run).not.toHaveBeenCalled();
    });

    it('skips SVG, which has no raster pixels to thumbnail', async () => {
      const result = await service.generateImageThumbnail(
        '/uploads/images/logo.svg',
        'file-svg-1',
        StorageType.LOCAL,
        'image/svg+xml',
        { width: 2000, height: 1000 },
      );

      expect(result).toBeNull();
      expect(mockFfmpegProvider.run).not.toHaveBeenCalled();
    });

    it('skips MIME types that are not images', async () => {
      const result = await service.generateImageThumbnail(
        '/uploads/docs/file.pdf',
        'file-pdf-1',
        StorageType.LOCAL,
        'application/pdf',
        { width: 2000, height: 1000 },
      );

      expect(result).toBeNull();
      expect(mockFfmpegProvider.run).not.toHaveBeenCalled();
    });

    it('returns null when ffmpeg cannot decode a corrupt image', async () => {
      mockFfmpegProvider.run.mockRejectedValueOnce(
        new Error('Invalid data found when processing input'),
      );

      const result = await generate({ width: 1600, height: 900 });

      expect(result).toBeNull();
    });

    it('returns null when the thumbnail directory cannot be written', async () => {
      storageService.ensureDirectory.mockRejectedValueOnce(
        new Error('Permission denied'),
      );

      const result = await generate({ width: 1600, height: 900 });

      expect(result).toBeNull();
      expect(mockFfmpegProvider.run).not.toHaveBeenCalled();
    });

    it('uploads the JPEG for S3 storage', async () => {
      const provider = {
        writeStream: jest.fn().mockResolvedValue({ size: 1024 }),
      } as unknown as jest.Mocked<IStorageProvider>;
      storageService.getProvider.mockReturnValue(provider);

      const result = await service.generateImageThumbnail(
        filePath,
        fileId,
        StorageType.S3,
        'image/jpeg',
        { width: 1600, height: 900 },
      );

      expect(provider.writeStream).toHaveBeenCalledWith(
        'thumbnails/file-image-1.jpg',
        expect.anything(),
        { contentType: 'image/jpeg' },
      );
      expect(result).toBe('thumbnails/file-image-1.jpg');
    });

    it('returns null when the S3 upload fails', async () => {
      const provider = {
        writeStream: jest.fn().mockRejectedValue(new Error('S3 unreachable')),
      } as unknown as jest.Mocked<IStorageProvider>;
      storageService.getProvider.mockReturnValue(provider);

      const result = await service.generateImageThumbnail(
        filePath,
        fileId,
        StorageType.S3,
        'image/jpeg',
        { width: 1600, height: 900 },
      );

      expect(result).toBeNull();
    });
  });

  describe('a run that fails', () => {
    let dir: string;
    let local: ThumbnailService;
    let warn: jest.SpyInstance;

    beforeEach(async () => {
      dir = await mkdtemp(join(tmpdir(), 'thumbnail-failed-'));
      await mkdir(join(dir, 'thumbnails'));
      local = new ThumbnailService(
        { get: () => dir } as never,
        storageService as never,
        mockFfmpegProvider as never,
      );
      warn = jest.spyOn(Logger.prototype, 'warn').mockImplementation();
    });

    afterEach(async () => {
      warn.mockRestore();
      await rm(dir, { recursive: true, force: true });
    });

    describe.each([StorageType.LOCAL, StorageType.S3])('(%s)', (storage) => {
      it.each([
        ['wrote part of a file', true],
        ['wrote nothing', false],
      ])(
        'that %s leaves no file and logs one warning without a stack',
        async (_, writes) => {
          mockFfmpegProvider.run.mockImplementationOnce(
            async (args: string[]) => {
              if (writes) await writeFile(args[args.length - 1], 'partial');
              throw new Error('Invalid data found when processing input');
            },
          );

          await expect(
            local.generateVideoThumbnail('/f.mp4', 'id', storage),
          ).resolves.toBeNull();

          await expect(readdir(join(dir, 'thumbnails'))).resolves.toEqual([]);
          // The storage provider logs a failed delete as an error
          expect(storageService.deleteFile).not.toHaveBeenCalled();
          expect(warn.mock.calls).toEqual([
            [
              'Failed to generate thumbnail for file id: Invalid data found when processing input',
            ],
          ]);
        },
      );
    });
  });

  describe('decode limits', () => {
    let dir: string;

    beforeAll(async () => {
      dir = await mkdtemp(join(tmpdir(), 'thumbnail-limits-'));
    });

    afterAll(async () => {
      await rm(dir, { recursive: true, force: true });
    });

    it('passes the pixel cap to ffmpeg for an image', async () => {
      await service.generateImageThumbnail(
        '/uploads/images/photo.jpg',
        'file-image-1',
        StorageType.LOCAL,
        'image/jpeg',
        { width: 1600, height: 900 },
      );

      expect(ranArgs().slice(0, 2)).toEqual([
        '-max_pixels',
        String(MEDIA_MAX_PIXELS),
      ]);
    });

    it('never spawns ffmpeg for an image whose header is over the pixel cap', async () => {
      const bomb = join(dir, 'bomb.png');
      await writeFile(bomb, pngHeader(20000, 20000));

      const result = await service.generateImageThumbnail(
        bomb,
        'file-bomb-1',
        StorageType.LOCAL,
        'image/png',
        null,
      );

      expect(result).toBeNull();
      expect(mockFfmpegProvider.run).not.toHaveBeenCalled();
    });

    it('still thumbnails an image whose header is within the cap', async () => {
      const photo = join(dir, 'photo.png');
      await writeFile(photo, pngHeader(6000, 4000));

      const result = await service.generateImageThumbnail(
        photo,
        'file-photo-1',
        StorageType.LOCAL,
        'image/png',
        null,
      );

      expect(result).toBe('uploads/thumbnails/file-photo-1.jpg');
      expect(mockFfmpegProvider.run).toHaveBeenCalledTimes(1);
    });

    it('runs one ffmpeg at a time: a second thumbnail waits for the first', async () => {
      let finishFirst: () => void = () => undefined;
      mockFfmpegProvider.run.mockImplementationOnce(
        () => new Promise<void>((resolve) => (finishFirst = resolve)),
      );

      const first = service.generateVideoThumbnail('/uploads/a.mp4', 'a');
      const second = service.generateVideoThumbnail('/uploads/b.mp4', 'b');
      await new Promise((resolve) => setImmediate(resolve));

      expect(mockFfmpegProvider.run).toHaveBeenCalledTimes(1);

      finishFirst();
      await expect(first).resolves.toBe('uploads/thumbnails/a.jpg');
      await expect(second).resolves.toBe('uploads/thumbnails/b.jpg');
      expect(mockFfmpegProvider.run).toHaveBeenCalledTimes(2);
    });
  });
});

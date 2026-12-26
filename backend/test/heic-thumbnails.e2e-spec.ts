/**
 * Tiled HEIC dimensions and thumbnails against real ffmpeg/ffprobe. Reading
 * the tile grid needs FFmpeg 7, and putting the tiles together needs 8, which
 * the production image has; what an older one can't do is skipped.
 */
import { spawnSync } from 'child_process';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'fs/promises';
import { tmpdir } from 'os';
import { join } from 'path';
import { ThumbnailService } from '@/file/thumbnail.service';
import { MediaDimensionsService } from '@/file/media-dimensions.service';
import { FfmpegProvider } from '@/livekit/providers/ffmpeg.provider';
import { StorageType } from '@/storage/storage.service';
import { readImageSizeFromFile } from '@/common/utils/image-header.util';

const SAMPLE = join(__dirname, 'fixtures', 'images', 'tiled.heic');

/** The grid item descriptor in the sample: rows-1, columns-1, width, height. */
const GRID_DESCRIPTOR = Buffer.from('000005070fc00bd0', 'hex');

/** True when a JPEG carries an EXIF APP1 segment. */
function hasExifSegment(jpeg: Buffer): boolean {
  let offset = 2;
  while (offset + 4 <= jpeg.length && jpeg[offset] === 0xff) {
    const marker = jpeg[offset + 1];
    if (marker === 0xda || marker === 0xd9) return false;
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd7)) {
      offset += 2;
      continue;
    }
    const length = jpeg.readUInt16BE(offset + 2);
    if (length < 2 || offset + 2 + length > jpeg.length) return false;
    if (
      marker === 0xe1 &&
      jpeg.subarray(offset + 4, offset + 10).toString('latin1') === 'Exif\0\0'
    ) {
      return true;
    }
    offset += 2 + length;
  }
  return false;
}

const readsTiles =
  spawnSync('ffprobe', ['-v', 'quiet', '-show_stream_groups', SAMPLE])
    .status === 0;

const ffmpegMajor = Number(
  /version (\d+)\./.exec(
    spawnSync('ffmpeg', ['-version'], { encoding: 'utf8' }).stdout ?? '',
  )?.[1] ?? 0,
);

(readsTiles ? describe : describe.skip)(
  'Tiled HEIC media handling (e2e)',
  () => {
    const provider = new FfmpegProvider();
    const dimensions = new MediaDimensionsService(provider);
    let dir: string;
    let thumbnails: ThumbnailService;

    beforeAll(async () => {
      dir = await mkdtemp(join(tmpdir(), 'heic-e2e-'));
      await mkdir(join(dir, 'thumbnails'));
      const storage = {
        ensureDirectory: jest.fn().mockResolvedValue(undefined),
      };
      thumbnails = new ThumbnailService(
        { get: () => dir } as never,
        storage as never,
        provider,
      );
    });

    afterAll(async () => {
      await rm(dir, { recursive: true, force: true });
    });

    it('reads the dimensions of the whole tiled picture', async () => {
      await expect(dimensions.read(SAMPLE, 'image/heic')).resolves.toEqual({
        width: 4032,
        height: 3024,
      });
    });

    (ffmpegMajor >= 8 ? it : it.skip)(
      'makes a bounded upright JPEG thumbnail of the whole picture',
      async () => {
        const dims = await dimensions.read(SAMPLE, 'image/heic');
        const result = await thumbnails.generateImageThumbnail(
          SAMPLE,
          'tiled',
          StorageType.LOCAL,
          'image/heic',
          dims,
        );

        expect(result).toBe(join(dir, 'thumbnails', 'tiled.jpg'));
        const bytes = await readFile(result as string);
        expect(bytes[0]).toBe(0xff);
        expect(bytes[1]).toBe(0xd8);
        await expect(readImageSizeFromFile(result as string)).resolves.toEqual({
          width: 480,
          height: 360,
        });
        expect(hasExifSegment(bytes)).toBe(false);
      },
    );

    it('refuses a tiled picture over the pixel cap', async () => {
      const bytes = Buffer.from(await readFile(SAMPLE));
      const grid = bytes.indexOf(GRID_DESCRIPTOR);
      expect(grid).toBeGreaterThanOrEqual(0);
      bytes.writeUInt16BE(10000, grid + 4);
      bytes.writeUInt16BE(6000, grid + 6);
      const big = join(dir, 'over-cap.heic');
      await writeFile(big, bytes);

      await expect(dimensions.read(big, 'image/heic')).resolves.toBeNull();

      const run = jest.spyOn(provider, 'run');
      await expect(
        thumbnails.generateImageThumbnail(
          big,
          'over-cap',
          StorageType.LOCAL,
          'image/heic',
          null,
        ),
      ).resolves.toBeNull();
      expect(run).not.toHaveBeenCalled();
      run.mockRestore();
    });
  },
);

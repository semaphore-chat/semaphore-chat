/**
 * Media tools run with a fixed memory limit (needs ffmpeg, as the backend
 * image has).
 */
import { mkdtemp, rm } from 'fs/promises';
import { tmpdir } from 'os';
import { join } from 'path';
import { MEDIA_TOOL_MEMORY_LIMIT_KIB } from '@/common/constants/media-limits.constant';
import { runFfmpeg } from '@/livekit/ffmpeg-exec';

describe('Media tool limits (e2e)', () => {
  let dir: string;

  beforeAll(async () => {
    dir = await mkdtemp(join(tmpdir(), 'media-limits-e2e-'));
  });

  afterAll(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  it('refuses an allocation over the limit', async () => {
    // One RGBA frame of this size is larger than the limit
    const side = Math.ceil(Math.sqrt((MEDIA_TOOL_MEMORY_LIMIT_KIB * 1024) / 4));
    const output = join(dir, 'huge.raw');

    await expect(
      runFfmpeg(
        [
          '-v',
          'error',
          '-f',
          'lavfi',
          '-i',
          `color=size=${side}x${side},format=rgba`,
          '-frames:v',
          '1',
          '-f',
          'rawvideo',
          output,
        ],
        // Some FFmpeg builds wait instead of exiting when an allocation
        // fails; the time limit ends those
        { timeoutMs: 10_000 },
      ),
    ).rejects.toThrow(/^ffmpeg (exited with|timed out)/);
  });
});

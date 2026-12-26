import { FfmpegProvider } from './ffmpeg.provider';
import { runFfmpeg } from '../ffmpeg-exec';
import {
  MEDIA_MAX_PIXELS,
  MEDIA_PROBE_MAX_MS,
} from '@/common/constants/media-limits.constant';

jest.mock('../ffmpeg-exec');

const runMock = jest.mocked(runFfmpeg);

describe('FfmpegProvider', () => {
  const provider = new FfmpegProvider();
  const pixels = ['-max_pixels', String(MEDIA_MAX_PIXELS)];

  beforeEach(() => {
    jest.resetAllMocks();
  });

  describe('run', () => {
    it('runs ffmpeg with the arguments and the time limit', async () => {
      runMock.mockResolvedValue('');

      await provider.run(['-i', 'a', 'b'], 1000);

      expect(runMock).toHaveBeenCalledWith(['-i', 'a', 'b'], {
        timeoutMs: 1000,
      });
    });
  });

  describe('ffprobe', () => {
    it('reads the duration, with the pixel cap and a time limit', async () => {
      runMock.mockResolvedValue(
        JSON.stringify({ streams: [], format: { duration: '3.5' } }),
      );

      await expect(provider.ffprobe('/uploads/sound.ogg')).resolves.toEqual({
        streams: [],
        format: { duration: 3.5 },
      });
      expect(runMock).toHaveBeenCalledWith(
        [
          '-v',
          'error',
          '-print_format',
          'json',
          '-show_format',
          '-show_streams',
          ...pixels,
          '/uploads/sound.ogg',
        ],
        { timeoutMs: MEDIA_PROBE_MAX_MS, binary: 'ffprobe' },
      );
    });

    it('has no duration when ffprobe reports none', async () => {
      runMock.mockResolvedValue('{}');

      await expect(provider.ffprobe('/uploads/x')).resolves.toEqual({
        streams: [],
        format: { duration: undefined },
      });
    });
  });

  describe('probeStreams', () => {
    it('asks for tiles only when told to, as an older ffprobe refuses the option', async () => {
      runMock.mockResolvedValue(JSON.stringify({ streams: [] }));
      await provider.probeStreams('/uploads/a.jpg', 5000);
      expect(runMock.mock.calls[0][0]).not.toContain('-show_stream_groups');
    });

    it('passes the path as its own argument under the time limit', async () => {
      const streamGroup = {
        type: 'Tile Grid',
        components: [{ width: 4032, height: 3024 }],
      };
      runMock.mockResolvedValue(
        JSON.stringify({
          streams: [{ codec_type: 'video', width: 4 }],
          stream_groups: [streamGroup],
        }),
      );

      await expect(
        provider.probeStreams('/uploads/a b.heic', 5000, { tiles: true }),
      ).resolves.toEqual({
        streams: [{ codec_type: 'video', width: 4 }],
        stream_groups: [streamGroup],
      });
      expect(runMock).toHaveBeenCalledWith(
        [
          '-v',
          'error',
          '-print_format',
          'json',
          '-show_streams',
          '-show_stream_groups',
          ...pixels,
          '/uploads/a b.heic',
        ],
        { timeoutMs: 5000, binary: 'ffprobe' },
      );
    });

    it('rejects when the run fails', async () => {
      runMock.mockRejectedValue(new Error('ffprobe exited with 1: bad'));

      await expect(provider.probeStreams('/x', 5000)).rejects.toThrow(
        'ffprobe exited with 1',
      );
    });

    it('rejects output that is not JSON', async () => {
      runMock.mockResolvedValue('not json');

      await expect(provider.probeStreams('/x', 5000)).rejects.toThrow(
        'ffprobe returned unparsable output',
      );
    });
  });
});

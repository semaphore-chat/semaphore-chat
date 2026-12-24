import { TestBed } from '@suites/unit';
import { FfmpegService } from './ffmpeg.service';
import { FfmpegProvider } from './providers/ffmpeg.provider';

describe('FfmpegService', () => {
  let service: FfmpegService;

  const mockFfmpegProvider = {
    ffprobe: jest.fn(),
  };

  beforeEach(async () => {
    jest.clearAllMocks();

    const { unit } = await TestBed.solitary(FfmpegService)
      .mock(FfmpegProvider)
      .final(mockFfmpegProvider)
      .compile();

    service = unit;
  });

  it('should be defined', () => {
    expect(service).toBeDefined();
  });

  describe('getVideoDuration', () => {
    it('should return duration from ffprobe', async () => {
      mockFfmpegProvider.ffprobe.mockResolvedValue({
        format: { duration: 125.5 },
      });

      const duration = await service.getVideoDuration('/path/to/video.mp4');

      expect(duration).toBe(125.5);
      expect(mockFfmpegProvider.ffprobe).toHaveBeenCalledWith(
        '/path/to/video.mp4',
      );
    });

    it('should return 0 when duration not available', async () => {
      mockFfmpegProvider.ffprobe.mockResolvedValue({ format: {} });

      const duration = await service.getVideoDuration('/path/to/video.mp4');

      expect(duration).toBe(0);
    });

    it('should throw error when ffprobe fails', async () => {
      mockFfmpegProvider.ffprobe.mockRejectedValue(new Error('File not found'));

      await expect(
        service.getVideoDuration('/path/to/missing.mp4'),
      ).rejects.toThrow(
        'Could not process the replay video. Please try again.',
      );
    });
  });
});

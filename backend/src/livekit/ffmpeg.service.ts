import {
  Injectable,
  Logger,
  InternalServerErrorException,
} from '@nestjs/common';
import { getErrorMessage } from '@/common/utils/error.utils';
import { FfmpegProvider } from './providers/ffmpeg.provider';

/**
 * FFmpeg Service
 *
 * Reads a replay clip's duration with FFprobe.
 */
@Injectable()
export class FfmpegService {
  private readonly logger = new Logger(FfmpegService.name);

  constructor(private readonly ffmpegProvider: FfmpegProvider) {}

  /**
   * Get actual video duration from file using FFprobe
   *
   * @param filePath - Path to video file
   * @returns Duration in seconds
   */
  async getVideoDuration(filePath: string): Promise<number> {
    try {
      const metadata = await this.ffmpegProvider.ffprobe(filePath);
      const duration = metadata?.format?.duration || 0;
      this.logger.debug(`Video duration: ${duration}s`);
      return duration;
    } catch (err) {
      this.logger.error(
        `Failed to probe video duration: ${getErrorMessage(err)}`,
      );
      throw new InternalServerErrorException(
        'Could not process the replay video. Please try again.',
      );
    }
  }
}

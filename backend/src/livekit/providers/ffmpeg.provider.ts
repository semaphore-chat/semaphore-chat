import { Injectable } from '@nestjs/common';
import {
  MEDIA_MAX_PIXELS,
  MEDIA_PROBE_MAX_MS,
} from '@/common/constants/media-limits.constant';
import { runFfmpeg } from '../ffmpeg-exec';

/** The `-show_streams` fields the backend reads. */
export interface FfprobeStream {
  codec_type?: string;
  width?: number;
  height?: number;
  tags?: Record<string, string | undefined>;
  side_data_list?: Array<{ rotation?: number | string } | undefined>;
}

/** The parsed output of `ffprobe -print_format json -show_streams`. */
export interface FfprobeStreams {
  streams: FfprobeStream[];
}

/** A probe's streams and the container's fields the backend reads. */
export interface FfprobeData extends FfprobeStreams {
  format?: { duration?: number };
}

/**
 * A decoder option that makes FFmpeg refuse frames over the pixel cap
 * instead of allocating them: a 2 MB PNG can otherwise decode to 2 GB.
 */
const MAX_PIXELS_OPTION = ['-max_pixels', String(MEDIA_MAX_PIXELS)];

/**
 * FFmpeg Provider
 *
 * Makes the media tools injectable, so that services can be unit tested
 * without them. Every process goes through `runFfmpeg`, which sets the limits.
 */
@Injectable()
export class FfmpegProvider {
  /** Run ffmpeg, killed once `timeoutMs` passes. */
  async run(args: string[], timeoutMs: number): Promise<void> {
    await runFfmpeg(args, { timeoutMs });
  }

  /**
   * Probe a media file's container and streams.
   *
   * @param filePath - Path to media file, passed as its own argument
   */
  async ffprobe(filePath: string): Promise<FfprobeData> {
    const { streams, format } = await this.probe(
      filePath,
      ['-show_format', '-show_streams'],
      MEDIA_PROBE_MAX_MS,
    );
    const duration = Number(format?.duration);
    return {
      streams,
      format: { duration: Number.isFinite(duration) ? duration : undefined },
    };
  }

  /**
   * Probe a media file's streams, killing ffprobe once `timeoutMs` passes.
   *
   * @param filePath - Path to media file, passed as its own argument
   * @returns Promise with the parsed `-show_streams` output
   */
  async probeStreams(
    filePath: string,
    timeoutMs: number,
  ): Promise<FfprobeStreams> {
    const { streams } = await this.probe(
      filePath,
      ['-show_streams'],
      timeoutMs,
    );
    return { streams };
  }

  private async probe(
    filePath: string,
    show: string[],
    timeoutMs: number,
  ): Promise<{ streams: FfprobeStream[]; format?: { duration?: string } }> {
    const stdout = await runFfmpeg(
      [
        '-v',
        'error',
        '-print_format',
        'json',
        ...show,
        ...MAX_PIXELS_OPTION,
        filePath,
      ],
      { timeoutMs, binary: 'ffprobe' },
    );
    let parsed: {
      streams?: FfprobeStream[];
      format?: { duration?: string };
    };
    try {
      parsed = JSON.parse(stdout) as typeof parsed;
    } catch {
      throw new Error('ffprobe returned unparsable output');
    }
    return {
      streams: Array.isArray(parsed?.streams) ? parsed.streams : [],
      format: parsed?.format,
    };
  }
}

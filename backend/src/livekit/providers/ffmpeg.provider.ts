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

/** One component of a stream group, such as a tile grid. */
export interface FfprobeStreamGroupComponent {
  nb_tiles?: number;
  width?: number;
  height?: number;
  coded_width?: number;
  coded_height?: number;
}

/** The `-show_stream_groups` fields the backend reads. */
export interface FfprobeStreamGroup {
  type?: string;
  components?: FfprobeStreamGroupComponent[];
  tags?: Record<string, string | undefined>;
  side_data_list?: Array<{ rotation?: number | string } | undefined>;
}

/** The parsed output of `ffprobe -print_format json -show_streams`. */
export interface FfprobeStreams {
  streams: FfprobeStream[];
  stream_groups?: FfprobeStreamGroup[];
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
   * @param options.tiles - Also ask how tiles make up the picture (HEIC;
   *   needs FFmpeg 7 or later, which other files don't)
   * @returns Promise with the parsed `-show_streams` output
   */
  async probeStreams(
    filePath: string,
    timeoutMs: number,
    { tiles = false } = {},
  ): Promise<FfprobeStreams> {
    const { streams, stream_groups } = await this.probe(
      filePath,
      tiles ? ['-show_streams', '-show_stream_groups'] : ['-show_streams'],
      timeoutMs,
    );
    return { streams, stream_groups };
  }

  private async probe(
    filePath: string,
    show: string[],
    timeoutMs: number,
  ): Promise<{
    streams: FfprobeStream[];
    stream_groups: FfprobeStreamGroup[];
    format?: { duration?: string };
  }> {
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
      stream_groups?: FfprobeStreamGroup[];
      format?: { duration?: string };
    };
    try {
      parsed = JSON.parse(stdout) as typeof parsed;
    } catch {
      throw new Error('ffprobe returned unparsable output');
    }
    return {
      streams: Array.isArray(parsed?.streams) ? parsed.streams : [],
      stream_groups: Array.isArray(parsed?.stream_groups)
        ? parsed.stream_groups
        : [],
      format: parsed?.format,
    };
  }
}

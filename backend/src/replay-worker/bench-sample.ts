import { runFfmpeg } from '../livekit/ffmpeg-exec';

/** The screen-share sample bundled into the replay worker image */
export const DEFAULT_SAMPLE = '/app/replay-bench/sample.webm';

export interface Stream {
  codec_type?: string;
  width?: number;
  height?: number;
  start_time?: string;
  duration?: string;
}

/** The sample's streams and duration (ffprobe). */
export async function streams(path: string): Promise<{
  streams: Stream[];
  duration: number;
}> {
  const json = await runFfmpeg(
    [
      '-v',
      'error',
      '-show_entries',
      'stream=codec_type,width,height,start_time,duration:format=duration',
      '-of',
      'json',
      path,
    ],
    { timeoutMs: 30_000, binary: 'ffprobe' },
  );
  const parsed = JSON.parse(json) as {
    streams?: Stream[];
    format?: { duration?: string };
  };
  return {
    streams: parsed.streams ?? [],
    duration: Number(parsed.format?.duration ?? 0),
  };
}

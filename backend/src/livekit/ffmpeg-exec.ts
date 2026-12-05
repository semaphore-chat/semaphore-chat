import { spawn } from 'child_process';

/**
 * Runs ffmpeg (or ffprobe) with exact arguments, no shell. Resolves with
 * stdout (or, with `stderr`, the tail of stderr, where ffmpeg prints filter
 * statistics); rejects with the tail of stderr on a non-zero exit, a spawn
 * error, or when `timeoutMs` passes (the process is killed).
 */
export async function runFfmpeg(
  args: string[],
  options: {
    timeoutMs: number;
    binary?: 'ffmpeg' | 'ffprobe';
    stderr?: boolean;
  },
): Promise<string> {
  return new Promise((resolve, reject) => {
    const child = spawn(options.binary ?? 'ffmpeg', args, {
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    const out: Buffer[] = [];
    let err = '';
    child.stdout.on('data', (d: Buffer) => out.push(d));
    child.stderr.on('data', (d: Buffer) => {
      err = (err + d.toString()).slice(-4000);
    });
    const timer = setTimeout(() => {
      child.kill('SIGKILL');
      reject(new Error(`${options.binary ?? 'ffmpeg'} timed out`));
    }, options.timeoutMs);
    child.on('error', (error) => {
      clearTimeout(timer);
      reject(error);
    });
    child.on('close', (code) => {
      clearTimeout(timer);
      if (code === 0) {
        resolve(options.stderr ? err : Buffer.concat(out).toString());
      } else {
        reject(
          new Error(
            `${options.binary ?? 'ffmpeg'} exited with ${code}: ${err.trim()}`,
          ),
        );
      }
    });
  });
}

/**
 * Duration and start of a media file, and the size of its first video
 * stream (0 without one), via ffprobe. `startSeconds` is the timestamp of the file's first packet.
 */
export async function probeVideo(
  path: string,
  timeoutMs = 15_000,
): Promise<{
  durationSeconds: number;
  startSeconds: number;
  width: number;
  height: number;
}> {
  const json = await runFfmpeg(
    [
      '-v',
      'error',
      '-select_streams',
      'v:0',
      '-show_entries',
      'stream=width,height:format=duration,start_time',
      '-of',
      'json',
      path,
    ],
    { timeoutMs, binary: 'ffprobe' },
  );
  const parsed = JSON.parse(json) as {
    streams?: { width?: number; height?: number }[];
    format?: { duration?: string; start_time?: string };
  };
  return {
    durationSeconds: Number(parsed.format?.duration ?? 0),
    startSeconds: Number(parsed.format?.start_time ?? 0) || 0,
    width: parsed.streams?.[0]?.width ?? 0,
    height: parsed.streams?.[0]?.height ?? 0,
  };
}

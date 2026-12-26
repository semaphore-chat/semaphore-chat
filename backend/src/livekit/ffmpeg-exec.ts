import { spawn } from 'child_process';
import {
  MEDIA_TOOL_MAX_OUTPUT_BYTES,
  MEDIA_TOOL_MEMORY_LIMIT_KIB,
  MEDIA_TOOL_STACK_KIB,
  MEDIA_TOOL_THREADS,
} from '@/common/constants/media-limits.constant';

export type MediaTool = 'ffmpeg' | 'ffprobe';

/**
 * Sets the process's stack and address-space limits, then becomes the tool (same pid, so
 * a kill reaches it). The tool and its arguments are positional parameters:
 * the shell never parses them.
 */
const LIMITED_EXEC = `ulimit -s ${MEDIA_TOOL_STACK_KIB} && ulimit -v ${MEDIA_TOOL_MEMORY_LIMIT_KIB} && exec "$0" "$@"`;

/**
 * `args` with a fixed number of threads, so that memory use doesn't grow with
 * the machine's CPU count: for every input, and for the output, which every
 * ffmpeg call here names last.
 */
function withThreadLimit(tool: MediaTool, args: string[]): string[] {
  const threads = ['-threads', String(MEDIA_TOOL_THREADS)];
  if (tool === 'ffprobe') return [...threads, ...args];

  const limited = [
    '-filter_threads',
    String(MEDIA_TOOL_THREADS),
    '-filter_complex_threads',
    String(MEDIA_TOOL_THREADS),
  ];
  args.forEach((arg, i) => {
    if (arg === '-i' || i === args.length - 1) limited.push(...threads);
    limited.push(arg);
  });
  return limited;
}

/**
 * The one way the backend starts ffmpeg and ffprobe (`FFMPEG_PATH` and
 * `FFPROBE_PATH` when set, otherwise from `PATH`). Every run has a fixed
 * memory limit, a time limit and bounded output. Arguments are passed as
 * they are.
 *
 * Resolves with stdout (or, with `stderr`, the tail of stderr, where ffmpeg
 * prints filter statistics). Rejects with the tail of stderr when the tool
 * fails, including when it is missing or reaches the memory limit, and when
 * `timeoutMs` or the output limit is passed (the process is killed). For an
 * upload's probe or thumbnail a rejection means media that can't be read;
 * a replay clip that gets one fails.
 *
 * Needs `/bin/sh` (Linux).
 */
export async function runFfmpeg(
  args: string[],
  options: {
    timeoutMs: number;
    binary?: MediaTool;
    stderr?: boolean;
  },
): Promise<string> {
  const tool = options.binary ?? 'ffmpeg';
  const path =
    process.env[tool === 'ffmpeg' ? 'FFMPEG_PATH' : 'FFPROBE_PATH']?.trim() ||
    tool;

  return new Promise((resolve, reject) => {
    const child = spawn(
      '/bin/sh',
      ['-c', LIMITED_EXEC, path, ...withThreadLimit(tool, args)],
      {
        stdio: ['ignore', 'pipe', 'pipe'],
        // glibc otherwise reserves address space per thread
        env: { ...process.env, MALLOC_ARENA_MAX: '2' },
      },
    );
    const out: Buffer[] = [];
    let outBytes = 0;
    let err = '';
    let killed: string | undefined;
    const kill = (reason: string) => {
      killed = reason;
      child.kill('SIGKILL');
    };
    child.stdout.on('data', (d: Buffer) => {
      outBytes += d.length;
      if (outBytes > MEDIA_TOOL_MAX_OUTPUT_BYTES) {
        kill('printed too much');
      } else {
        out.push(d);
      }
    });
    child.stderr.on('data', (d: Buffer) => {
      err = (err + d.toString()).slice(-4000);
    });
    const timer = setTimeout(
      () => kill(`timed out after ${options.timeoutMs} ms`),
      options.timeoutMs,
    );
    child.on('error', (error) => {
      clearTimeout(timer);
      reject(error);
    });
    child.on('close', (code, signal) => {
      clearTimeout(timer);
      if (killed) {
        reject(new Error(`${tool} ${killed}`));
      } else if (code === 0) {
        resolve(options.stderr ? err : Buffer.concat(out).toString());
      } else {
        reject(
          new Error(`${tool} exited with ${code ?? signal}: ${err.trim()}`),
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

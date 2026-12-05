import { spawn } from 'child_process';
import type { PlanPacket } from './replay-media';

/**
 * Runs ffmpeg (or ffprobe) with exact arguments, no shell. Resolves with
 * stdout; rejects with the tail of stderr on a non-zero exit, a spawn error,
 * or when `timeoutMs` passes (the process is killed).
 */
export async function runFfmpeg(
  args: string[],
  options: { timeoutMs: number; binary?: 'ffmpeg' | 'ffprobe' },
): Promise<string> {
  return (await runFfmpegRaw(args, options)).toString();
}

/** runFfmpeg, resolving with stdout's bytes. */
export function runFfmpegRaw(
  args: string[],
  options: { timeoutMs: number; binary?: 'ffmpeg' | 'ffprobe' },
): Promise<Buffer> {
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
        resolve(Buffer.concat(out));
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
 * stream (0 without one), via ffprobe. `startSeconds` is the timestamp of the file's first packet: an
 * egress file can start later than 0 (e.g. when its first keyframe came late).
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

/** Timestamp of a media file's first packet (ffprobe format start_time). */
export async function probeStartSeconds(
  path: string,
  timeoutMs = 15_000,
): Promise<number> {
  const json = await runFfmpeg(
    ['-v', 'error', '-show_entries', 'format=start_time', '-of', 'json', path],
    { timeoutMs, binary: 'ffprobe' },
  );
  const parsed = JSON.parse(json) as { format?: { start_time?: string } };
  return Number(parsed.format?.start_time ?? 0) || 0;
}

/** A stream's packets (default the first video): timestamp, keyframe flag, MD5 of the bytes. */
export async function probePackets(
  path: string,
  stream = 'v:0',
  timeoutMs = 30_000,
): Promise<PlanPacket[]> {
  const json = await runFfmpeg(
    [
      '-v',
      'error',
      '-select_streams',
      stream,
      '-show_data_hash',
      'md5',
      '-show_entries',
      'packet=pts_time,flags,data_hash',
      '-of',
      'json',
      path,
    ],
    { timeoutMs, binary: 'ffprobe' },
  );
  const parsed = JSON.parse(json) as {
    packets?: { pts_time?: string; flags?: string; data_hash?: string }[];
  };
  return (parsed.packets ?? [])
    .filter((p) => p.pts_time !== undefined && p.data_hash)
    .map((p) => ({
      ptsSeconds: Number(p.pts_time),
      key: (p.flags ?? '').startsWith('K'),
      hash: p.data_hash!,
    }));
}

/** `seconds` of a file's audio from `fromSeconds` (its timestamps), as mono 48 kHz PCM. */
export async function decodePcm(
  path: string,
  fromSeconds: number,
  seconds: number,
  timeoutMs = 15_000,
): Promise<Int16Array> {
  const out = await runFfmpegRaw(
    [
      '-v',
      'error',
      ...(fromSeconds > 0 ? ['-ss', fromSeconds.toFixed(6)] : []),
      '-i',
      path,
      '-t',
      seconds.toFixed(6),
      '-map',
      '0:a:0',
      '-ac',
      '1',
      '-ar',
      '48000',
      '-f',
      's16le',
      '-',
    ],
    { timeoutMs },
  );
  const copy = new Int16Array(Math.floor(out.length / 2));
  for (let i = 0; i < copy.length; i++) copy[i] = out.readInt16LE(i * 2);
  return copy;
}

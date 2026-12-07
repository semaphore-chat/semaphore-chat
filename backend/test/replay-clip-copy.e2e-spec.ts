/**
 * The H.264 clip copy against real FFmpeg (needs ffmpeg/ffprobe with
 * libx264 on the PATH, as the e2e job has): chunks like the recorder's
 * (Matroska, H.264 Constrained Baseline with a keyframe every 2 s, AAC-LC),
 * joined by the snapshot's concat list and cut with clipCopyArgs. The clip
 * must start where it was asked to, not at the keyframe before: the packets
 * before the start are hidden by an edit list on both tracks.
 */
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import { probeVideo, runFfmpeg } from '@/livekit/ffmpeg-exec';
import {
  PlanChunk,
  buildRecordingPlan,
  clipCopyArgs,
  concatList,
} from '@/livekit/replay-media';

const ffmpeg = (args: string[]) =>
  runFfmpeg(['-v', 'error', '-y', ...args], { timeoutMs: 60_000 });
const ffprobe = (args: string[]) =>
  runFfmpeg(['-v', 'error', ...args], { timeoutMs: 30_000, binary: 'ffprobe' });

/** The edit lists of an MP4: [segment duration, media time] per entry, per track. */
function editLists(mp4: Buffer): [number, number][][] {
  const lists: [number, number][][] = [];
  for (let i = mp4.indexOf('elst'); i >= 0; i = mp4.indexOf('elst', i + 4)) {
    const version = mp4[i + 4];
    const count = mp4.readUInt32BE(i + 8);
    const entries: [number, number][] = [];
    for (let k = 0, at = i + 12; k < count; k++) {
      if (version === 1) {
        entries.push([
          Number(mp4.readBigUInt64BE(at)),
          Number(mp4.readBigInt64BE(at + 8)),
        ]);
        at += 20;
      } else {
        entries.push([mp4.readUInt32BE(at), mp4.readInt32BE(at + 4)]);
        at += 12;
      }
    }
    lists.push(entries);
  }
  return lists;
}

/** The first video frame of `args`' input, as 8-bit gray. */
async function firstFrame(dir: string, name: string, input: string[]) {
  const out = path.join(dir, `${name}.gray`);
  await ffmpeg([
    ...input,
    '-map',
    '0:v:0',
    '-frames:v',
    '1',
    '-pix_fmt',
    'gray',
    '-f',
    'rawvideo',
    out,
  ]);
  return fs.readFile(out);
}

describe('H.264 clip copy (real FFmpeg)', () => {
  let dir: string;
  let source: string;
  const chunks: PlanChunk[] = [];

  beforeAll(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-copy-'));
    // 12 s of moving picture and tone, keyframes at 0, 2, 4, ... s
    source = path.join(dir, 'source.mkv');
    await ffmpeg([
      '-f',
      'lavfi',
      '-i',
      'testsrc2=size=640x360:rate=30',
      '-f',
      'lavfi',
      '-i',
      'sine=frequency=440:sample_rate=48000',
      '-t',
      '12',
      '-c:v',
      'libx264',
      '-profile:v',
      'baseline',
      '-x264-params',
      'keyint=60:min-keyint=60:scenecut=0',
      '-pix_fmt',
      'yuv420p',
      '-c:a',
      'aac',
      '-ac',
      '2',
      '-b:a',
      '160k',
      source,
    ]);
    // Cut into 4 s chunks at keyframes, each starting at 0, as the recorder writes them
    await ffmpeg([
      '-i',
      source,
      '-map',
      '0',
      '-c',
      'copy',
      '-f',
      'segment',
      '-segment_time',
      '4',
      '-reset_timestamps',
      '1',
      path.join(dir, 'c-%06d.mkv'),
    ]);
    let start = 0;
    for (let seq = 0; seq < 3; seq++) {
      const file = path.join(dir, `c-${String(seq).padStart(6, '0')}.mkv`);
      const { durationSeconds } = await probeVideo(file);
      chunks.push({
        seq,
        path: file,
        startSeconds: start,
        durationSeconds,
        width: 640,
        height: 360,
        hasAudio: true,
        sync: 'sr',
        epochSync: 'sr',
        recorder: 'rec-a',
      });
      start += durationSeconds;
    }
  }, 120_000);

  afterAll(() => fs.rm(dir, { recursive: true, force: true }));

  it('copies a range that starts between keyframes and spans chunk joins', async () => {
    const plan = buildRecordingPlan(chunks, 600);
    expect(plan.segments).toBe(1);
    const concatPath = path.join(dir, 'plan.ffconcat');
    await fs.writeFile(concatPath, concatList(plan));
    const clip = path.join(dir, 'clip.mp4');

    await runFfmpeg(
      clipCopyArgs({
        plan,
        concatPath,
        startSeconds: 3,
        endSeconds: 9.5,
        outputPath: clip,
      }),
      { timeoutMs: 60_000 },
    );

    const streams = JSON.parse(
      await ffprobe([
        '-show_entries',
        'stream=codec_name,profile:format=duration',
        '-of',
        'json',
        clip,
      ]),
    ) as {
      streams: { codec_name: string; profile: string }[];
      format: { duration: string };
    };
    expect(streams.streams).toEqual([
      expect.objectContaining({
        codec_name: 'h264',
        profile: 'Constrained Baseline',
      }),
      expect.objectContaining({ codec_name: 'aac', profile: 'LC' }),
    ]);
    expect(Number(streams.format.duration)).toBeCloseTo(6.5, 1);

    // Read from the keyframe at 2 s: an edit list on each track skips the
    // second before 3 s
    const lists = editLists(await fs.readFile(clip));
    expect(lists).toHaveLength(2);
    for (const list of lists) {
      expect(list.at(-1)![1]).toBeGreaterThan(0);
    }

    // ...so the clip's first picture is the source's at 3 s
    const clipFrame = await firstFrame(dir, 'clip', ['-i', clip]);
    const sourceFrame = await firstFrame(dir, 'source', [
      '-ss',
      '3',
      '-i',
      source,
    ]);
    expect(clipFrame.length).toBe(640 * 360);
    expect(clipFrame.equals(sourceFrame)).toBe(true);
  }, 60_000);
});

/**
 * Trimming a running share's chunks against real files, database and FFmpeg:
 * a snapshot taken before the trim still makes its clip after the chunks it
 * was made from are gone from the session's directory.
 */
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import { probeVideo, runFfmpeg } from '@/livekit/ffmpeg-exec';
import { ReplayPassthroughService } from '@/livekit/replay-passthrough.service';
import { ReplaySegmentsService } from '@/livekit/replay-segments.service';
import { StorageService } from '@/storage/storage.service';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

describe('Replay chunk trim (e2e)', () => {
  let f: AuthzFixture<'owner'>;
  let channelId: string;
  let root: string;
  let dir: string;
  const savedRoot = process.env.REPLAY_SEGMENTS_PATH;
  const id = crypto.randomUUID();
  const name = (seq: number) => `c-${String(seq).padStart(6, '0')}.mkv`;

  /** Chunk `seq`: a copy of one short recording, reported as 30 s long. */
  async function addChunks(from: number, to: number) {
    for (let seq = from; seq < to; seq++) {
      if (seq > 0) {
        await fs.copyFile(path.join(dir, name(0)), path.join(dir, name(seq)));
      }
      await f.db.replayChunk.create({
        data: {
          sessionId: id,
          seq,
          filename: name(seq),
          startSeconds: seq * 30,
          durationSeconds: 30,
          width: 320,
          height: 180,
          hasAudio: false,
          sync: 'sr',
          epochSync: 'sr',
        },
      });
    }
  }

  beforeAll(async () => {
    // The default is a path only our containers have
    root = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-trim-'));
    process.env.REPLAY_SEGMENTS_PATH = root;
    f = await authzFixture('replay-trim', ['owner']);
    channelId = (await f.community()).generalChannel;
    dir = f.app.get(StorageService).resolveSegmentPath(id);
    expect(path.dirname(dir)).toBe(root);
    await fs.mkdir(dir, { recursive: true });
    await runFfmpeg(
      [
        '-v',
        'error',
        '-y',
        '-f',
        'lavfi',
        '-i',
        'testsrc2=size=320x180:rate=10',
        '-t',
        '2',
        '-c:v',
        'libx264',
        '-profile:v',
        'baseline',
        '-pix_fmt',
        'yuv420p',
        path.join(dir, name(0)),
      ],
      { timeoutMs: 60_000 },
    );
  }, 120_000);

  afterAll(async () => {
    await f.db.egressSession.deleteMany({ where: { id } });
    await f.app.close();
    await fs.rm(root, { recursive: true, force: true });
    if (savedRoot === undefined) delete process.env.REPLAY_SEGMENTS_PATH;
    else process.env.REPLAY_SEGMENTS_PATH = savedRoot;
  });

  it('removes old chunks and leaves an earlier snapshot usable', async () => {
    const session = await f.db.egressSession.create({
      data: {
        id,
        egressId: `recorder-${id}`,
        userId: f.id.owner,
        roomName: channelId,
        channelId,
        segmentPath: id,
        status: 'active',
        videoCodec: 'h264',
        startedAt: new Date(),
      },
    });
    await addChunks(0, 20);
    const passthrough = f.app.get(ReplayPassthroughService);
    const snapshot = await passthrough.createSnapshot(f.id.owner, session);

    await addChunks(20, 60);
    await f.app.get(ReplaySegmentsService).trimActiveSessions();

    expect((await fs.readdir(dir)).sort()).toEqual(
      Array.from({ length: 25 }, (_, i) => name(35 + i)),
    );
    expect(await f.db.replayChunk.count({ where: { sessionId: id } })).toBe(25);
    const clip = await passthrough.copyClipNow(snapshot, {
      startSeconds: 0,
      endSeconds: snapshot.plan.durationSeconds,
    });
    expect((await probeVideo(clip)).durationSeconds).toBeGreaterThan(0);
    await fs.rm(clip, { force: true });

    // "Download only" from that preview: its range, though the buffer moved
    const download = await f
      .http()
      .get('/api/livekit/replay/stream')
      .query({
        startSeconds: 0,
        endSeconds: 2,
        snapshotId: snapshot.snapshotId,
      })
      .set('Authorization', f.bearer('owner'))
      .expect(200);
    expect(download.headers['content-type']).toContain('video/mp4');
    // The preview is still there for its owner
    await expect(
      passthrough.getSnapshot(f.id.owner, snapshot.snapshotId),
    ).resolves.toBeDefined();
  }, 120_000);
});

/**
 * Which replay snapshots stay, against a real Redis and FFmpeg: the newest
 * two of a session, and older ones only while a clip or a reader needs them.
 */
import { NotFoundException } from '@nestjs/common';
import { getQueueToken } from '@nestjs/bullmq';
import { EgressSession } from '@prisma/client';
import type { Queue } from 'bullmq';
import { promises as fs } from 'fs';
import * as http from 'http';
import type { Server } from 'http';
import type Redis from 'ioredis';
import type { AddressInfo } from 'net';
import * as os from 'os';
import * as path from 'path';
import { REPLAY_CLIP_QUEUE } from '@/jobs/jobs.constants';
import { runFfmpeg } from '@/livekit/ffmpeg-exec';
import {
  ReplayPassthroughService,
  ReplaySnapshot,
} from '@/livekit/replay-passthrough.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

describe('Replay snapshots (e2e)', () => {
  let f: AuthzFixture<'owner'>;
  let root: string;
  let session: EgressSession;
  const savedRoot = process.env.REPLAY_SEGMENTS_PATH;
  const redis = () => f.app.get<Redis>(REDIS_CLIENT);
  const service = () => f.app.get(ReplayPassthroughService);

  const exists = (p: string) =>
    fs.access(p).then(
      () => true,
      () => false,
    );
  const key = (s: ReplaySnapshot) => `replay:snapshot:${s.snapshotId}`;
  const there = async (s: ReplaySnapshot) => ({
    folder: await exists(s.dir),
    key: (await redis().exists(key(s))) === 1,
  });
  const kept = { folder: true, key: true };
  const gone = { folder: false, key: false };

  /** The sweep, whoever ran it last (it runs once in 4 minutes) */
  const sweep = async () => {
    await redis().del('replay:work-sweep-lock');
    await service().sweepWork();
  };

  const make = (preview = true) =>
    service().createSnapshot(f.id.owner, session, { preview });
  const clip = (snapshot: ReplaySnapshot) =>
    service().enqueueClip({
      snapshot,
      range: { startSeconds: 0, endSeconds: 1 },
      finalize: {
        userId: f.id.owner,
        sessionId: session.id,
        channelId: session.channelId,
        destination: 'library',
        requestedDurationSeconds: 1,
        estimatedDurationSeconds: 1,
      },
    });
  const release = (snapshot: ReplaySnapshot, jobId: string) =>
    service().releaseClip(jobId, { snapshotDir: snapshot.dir } as never);

  beforeAll(async () => {
    root = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-snapshots-'));
    process.env.REPLAY_SEGMENTS_PATH = root;
    f = await authzFixture('replay-snapshots', ['owner']);
    // No worker takes these: the test releases them itself
    jest
      .spyOn(f.app.get<Queue>(getQueueToken(REPLAY_CLIP_QUEUE)), 'add')
      .mockResolvedValue({} as never);
  }, 60_000);

  beforeEach(async () => {
    session = await f.db.egressSession.create({
      data: {
        egressId: `e-${Date.now()}-${Math.random()}`,
        userId: f.id.owner,
        roomName: 'room',
        channelId: (await f.community()).generalChannel,
        segmentPath: `seg-${Date.now()}`,
        videoCodec: 'h264',
        status: 'active',
        startedAt: new Date(),
      },
    });
    const dir = path.join(root, session.segmentPath);
    await fs.mkdir(dir, { recursive: true });
    await runFfmpeg(
      [
        ...['-v', 'error', '-y', '-f', 'lavfi', '-i'],
        'testsrc2=size=160x90:rate=10',
        ...['-t', '2', '-c:v', 'libx264', '-profile:v', 'baseline'],
        ...['-pix_fmt', 'yuv420p', path.join(dir, 'c-000000.mkv')],
      ],
      { timeoutMs: 60_000 },
    );
    await f.db.replayChunk.create({
      data: {
        sessionId: session.id,
        seq: 0,
        filename: 'c-000000.mkv',
        startSeconds: 0,
        durationSeconds: 2,
        width: 160,
        height: 90,
        hasAudio: false,
        codec: 'h264',
        sync: 'sr',
        epochSync: 'sr',
      },
    });
  });

  afterAll(async () => {
    jest.restoreAllMocks();
    await f.app.close();
    await fs.rm(root, { recursive: true, force: true });
    if (savedRoot === undefined) delete process.env.REPLAY_SEGMENTS_PATH;
    else process.env.REPLAY_SEGMENTS_PATH = savedRoot;
  });

  it('keeps the newest two previews, folder and record', async () => {
    const [a, b, c] = [await make(), await make(), await make()];

    await expect(there(a)).resolves.toEqual(gone);
    await expect(there(b)).resolves.toEqual(kept);
    await expect(there(c)).resolves.toEqual(kept);
    await expect(
      service().getSnapshot(f.id.owner, a.snapshotId),
    ).rejects.toThrow(NotFoundException);
    await expect(clip(a)).rejects.toThrow(NotFoundException);
  });

  it('a capture without a preview pushes none out, and goes once cut', async () => {
    const a = await make();
    const b = await make();
    const quick = await make(false);
    const jobId = await clip(quick);
    await expect(there(a)).resolves.toEqual(kept);
    await expect(there(b)).resolves.toEqual(kept);

    await release(quick, jobId);

    await expect(there(quick)).resolves.toEqual(gone);
  });

  it('keeps an older one while a clip of it is queued, and no longer', async () => {
    const a = await make();
    const jobId = await clip(a);
    await make();
    await make();
    await sweep();
    await expect(there(a)).resolves.toEqual(kept);

    await release(a, jobId);

    await expect(there(a)).resolves.toEqual(gone);
  });

  it('keeps an older one while its preview is being read', async () => {
    const a = await make();
    const reading = await service().readSnapshot(f.id.owner, a.snapshotId);
    await make();
    await make();
    await expect(there(a)).resolves.toEqual(kept);

    await reading.release();

    await expect(there(a)).resolves.toEqual(gone);
  });

  describe('a clip queued as an older snapshot is removed', () => {
    /** Run `meanwhile` next to the removal's DEL of `snapshot`'s record */
    function atRemoval(
      snapshot: ReplaySnapshot,
      when: 'before' | 'after',
      meanwhile: () => Promise<void>,
    ) {
      const client = redis();
      const del = client.del.bind(client) as (k: string) => Promise<number>;
      const spy = jest.spyOn(client, 'del').mockImplementation((async (
        k: string,
      ) => {
        if (k !== key(snapshot)) return del(k);
        spy.mockRestore();
        if (when === 'before') await meanwhile();
        const removed = await del(k);
        if (when === 'after') await meanwhile();
        return removed;
      }) as never);
    }

    it('first: the files it reads stay', async () => {
      const a = await make();
      await make();
      let jobId = '';
      atRemoval(a, 'before', async () => {
        jobId = await clip(a);
      });

      await make();

      expect(jobId).not.toBe('');
      await expect(exists(path.join(a.dir, 'c-000000.mkv'))).resolves.toBe(
        true,
      );
      await release(a, jobId);
    });

    it('second: it is refused as no longer available', async () => {
      const a = await make();
      await make();
      let refused: unknown;
      atRemoval(a, 'after', async () => {
        refused = await clip(a).catch((error: unknown) => error);
      });

      await make();

      expect(refused).toBeInstanceOf(NotFoundException);
      await expect(there(a)).resolves.toEqual(gone);
    });
  });

  describe('a removal that stopped half-way', () => {
    const age = async (dir: string) => {
      const past = new Date(Date.now() - 10 * 60 * 1000);
      await fs.utimes(path.join(dir, '.used'), past, past);
    };

    it('folder left without its record: the sweep removes it', async () => {
      const a = await make();
      await redis().del(key(a));
      await age(a.dir);

      await sweep();

      await expect(there(a)).resolves.toEqual(gone);
    });

    it('record left without its folder: no longer available, until it expires', async () => {
      const a = await make();
      await fs.rm(a.dir, { recursive: true, force: true });

      await expect(
        service().getSnapshot(f.id.owner, a.snapshotId),
      ).rejects.toThrow(NotFoundException);
      await expect(clip(a)).rejects.toThrow(NotFoundException);
      await expect(there(a)).resolves.toEqual({ folder: false, key: true });
      await expect(redis().ttl(key(a))).resolves.toBeGreaterThan(0);
    });
  });

  describe('a preview request lets go of its snapshot', () => {
    const url = (s: ReplaySnapshot) =>
      `/api/livekit/replay/preview/snapshot/${s.snapshotId}`;
    const refs = async (s: ReplaySnapshot) =>
      (await fs.readdir(s.dir)).filter((name) => name.startsWith('ref-'));
    /** The release runs just after the response ends */
    const letGo = async (s: ReplaySnapshot) => {
      for (let i = 0; i < 500 && (await refs(s)).length > 0; i++) {
        await new Promise((resolve) => setTimeout(resolve, 10));
      }
      return refs(s);
    };
    const get = (s: ReplaySnapshot) =>
      f.http().get(url(s)).set('Authorization', f.bearer('owner'));

    it('after sending all of it', async () => {
      const a = await make();

      await get(a).expect(200);

      await expect(letGo(a)).resolves.toEqual([]);
    });

    it('after sending a range of it', async () => {
      const a = await make();

      await get(a).set('Range', 'bytes=0-99').expect(206);

      await expect(letGo(a)).resolves.toEqual([]);
    });

    it('after the reader goes away half-way', async () => {
      const a = await make();
      // More than the sockets buffer, so it is still being sent
      const length = 64 * 1024 * 1024;
      const headLength = (await fs.stat(path.join(a.dir, 'preview.head'))).size;
      await fs.writeFile(path.join(a.dir, 'big'), Buffer.alloc(length));
      await fs.writeFile(
        path.join(a.dir, 'preview.json'),
        JSON.stringify([{ at: headLength, length, file: 'big', from: 0 }]),
      );
      await redis().set(
        key(a),
        JSON.stringify({ ...a, previewSize: headLength + length }),
        'KEEPTTL',
      );
      const server = f.app.getHttpServer() as unknown as Server;
      if (!server.listening) {
        await new Promise<void>((resolve) => server.listen(0, resolve));
      }
      const { port } = server.address() as AddressInfo;
      const request = http.get({
        port,
        path: url(a),
        headers: { Authorization: f.bearer('owner') },
      });
      const response = await new Promise<http.IncomingMessage>((resolve) =>
        request.on('response', resolve),
      );
      expect(response.statusCode).toBe(200);
      await expect(refs(a)).resolves.toHaveLength(1);

      request.destroy();

      await expect(letGo(a)).resolves.toEqual([]);
    });

    it('after it could not be sent', async () => {
      const a = await make();
      await fs.rm(path.join(a.dir, 'preview.head'));

      await get(a).expect(404);

      await expect(letGo(a)).resolves.toEqual([]);
    });
  });
});

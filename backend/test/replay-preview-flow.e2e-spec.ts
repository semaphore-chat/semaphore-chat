/**
 * The replay preview through the API, over chunks the recorder wrote: the
 * snapshot (links, no copy), ranges of its virtual MP4, what outlives what,
 * and clips that show the same pictures at the same times.
 */
import { getQueueToken } from '@nestjs/bullmq';
import { EgressSession } from '@prisma/client';
import type { Queue } from 'bullmq';
import { promises as fs } from 'fs';
import * as http from 'http';
import type Redis from 'ioredis';
import type { AddressInfo } from 'net';
import * as os from 'os';
import * as path from 'path';
import * as request from 'supertest';
import { REPLAY_CLIP_QUEUE } from '@/jobs/jobs.constants';
import * as ffmpegExec from '@/livekit/ffmpeg-exec';
import {
  ReplayPassthroughService,
  ReplaySnapshot,
} from '@/livekit/replay-passthrough.service';
import { recorderKeys } from '@/livekit/replay-recorder.util';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';
import { createE2eApp, E2eApp } from './helpers/e2e-app';

const FIXTURES = path.join(__dirname, 'fixtures/replay-chunks');
/** Index header and record sizes (recorder/internal/webm/index.go) */
const HEADER = 8;
const RECORD = 20;

const chunkName = (seq: number) => `c-${String(seq).padStart(6, '0')}`;

describe('Replay preview flow (e2e)', () => {
  let f: AuthzFixture<'owner' | 'other'>;
  let second: E2eApp;
  let root: string;
  let dir: string;
  let session: EgressSession;
  const savedRoot = process.env.REPLAY_SEGMENTS_PATH;
  const redis = () => f.app.get<Redis>(REDIS_CLIENT);
  const service = () => f.app.get(ReplayPassthroughService);

  const url = (id: string) => `/api/livekit/replay/preview/snapshot/${id}`;
  const post = async () => {
    const res = await f
      .http()
      .post('/api/livekit/replay/preview/snapshot')
      .set('Authorization', f.bearer('owner'))
      .expect(201);
    return res.body as { snapshotId: string; durationSeconds: number };
  };
  const binary = (
    res: NodeJS.ReadableStream,
    done: (error: Error | null, body: Buffer) => void,
  ) => {
    const chunks: Buffer[] = [];
    res.on('data', (c: Buffer) => chunks.push(c));
    res.on('end', () => done(null, Buffer.concat(chunks)));
  };
  const get = (id: string, headers: Record<string, string> = {}) =>
    f
      .http()
      .get(url(id))
      .set({ Authorization: f.bearer('owner'), ...headers })
      .buffer(true)
      .parse(binary as never);
  const whole = async (id: string) =>
    (await get(id).expect(200)).body as Buffer;

  async function finished(seq: number, startSeconds: number, silent = false) {
    for (const ext of ['.mkv', '.idx']) {
      await fs.copyFile(
        path.join(FIXTURES, chunkName(seq) + ext),
        path.join(dir, chunkName(seq) + ext),
      );
    }
    await f.db.replayChunk.create({
      data: {
        sessionId: session.id,
        seq,
        filename: `${chunkName(seq)}.mkv`,
        startSeconds,
        durationSeconds: 2,
        width: 320,
        height: 180,
        hasAudio: !silent,
        codec: 'h264',
        sync: 'sr',
        epochSync: 'sr',
        recorder: 'rec-a',
      },
    });
  }

  /** The open chunk: all of it, or what its first `records` frames take */
  async function open(startSeconds: number, records?: number) {
    const name = chunkName(5);
    let data = await fs.readFile(path.join(FIXTURES, `${name}.mkv.part`));
    let index = await fs.readFile(path.join(FIXTURES, `${name}.idx`));
    if (records) {
      index = index.subarray(0, HEADER + records * RECORD);
      const last = index.length - RECORD;
      data = data.subarray(
        0,
        Number(index.readBigUInt64LE(last)) + index.readUInt32LE(last + 8),
      );
    }
    await fs.writeFile(path.join(dir, `${name}.mkv.part`), data);
    await fs.writeFile(path.join(dir, `${name}.idx`), index);
    await redis().set(
      recorderKeys.open(session.id),
      JSON.stringify({
        seq: 5,
        file: `${name}.mkv`,
        startSeconds,
        width: 320,
        height: 180,
        hasAudio: true,
        sync: 'sr',
        epochSync: 'sr',
        codec: 'h264',
      }),
    );
  }

  /** 2 s with audio, 2 s with, 2 s without, and 2 s of the open chunk */
  async function share() {
    await finished(0, 0);
    await finished(1, 2);
    await finished(3, 4, true);
    await open(6);
  }

  beforeAll(async () => {
    root = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-flow-'));
    process.env.REPLAY_SEGMENTS_PATH = root;
    f = await authzFixture('replay-flow', ['owner', 'other']);
    second = await createE2eApp();
    // No worker takes these: the test releases them itself
    jest
      .spyOn(f.app.get<Queue>(getQueueToken(REPLAY_CLIP_QUEUE)), 'add')
      .mockResolvedValue({} as never);
  }, 90_000);

  beforeEach(async () => {
    await f.db.egressSession.updateMany({ data: { status: 'stopped' } });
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
    dir = path.join(root, session.segmentPath);
    await fs.mkdir(dir, { recursive: true });
  });

  afterAll(async () => {
    jest.restoreAllMocks();
    await second.close();
    await f.app.close();
    await fs.rm(root, { recursive: true, force: true });
    if (savedRoot === undefined) delete process.env.REPLAY_SEGMENTS_PATH;
    else process.env.REPLAY_SEGMENTS_PATH = savedRoot;
  });

  const snapshotOf = (id: string): Promise<ReplaySnapshot> =>
    service().getSnapshot(f.id.owner, id);

  it('runs no FFmpeg and writes under 2 MB besides links', async () => {
    await share();
    const run = jest.spyOn(ffmpegExec, 'runFfmpeg');
    const probe = jest.spyOn(ffmpegExec, 'probeVideo');

    const made = await post();

    expect(run).not.toHaveBeenCalled();
    expect(probe).not.toHaveBeenCalled();
    run.mockRestore();
    probe.mockRestore();
    expect(made.durationSeconds).toBeGreaterThan(7.5);
    const snapshot = await snapshotOf(made.snapshotId);
    let own = 0;
    let linked = 0;
    for (const name of await fs.readdir(snapshot.dir)) {
      const stat = await fs.stat(path.join(snapshot.dir, name));
      if (stat.nlink === 1) own += stat.size;
      else linked++;
    }
    expect(linked).toBe(4);
    expect(own).toBeLessThan(2 * 1024 * 1024);
  });

  it('answers ranges, HEAD, 416 and If-Range with the bytes of the whole', async () => {
    await share();
    const { snapshotId: id } = await post();
    const all = await whole(id);
    const snapshot = await snapshotOf(id);
    expect(all.length).toBe(snapshot.previewSize);
    const layout = JSON.parse(
      await fs.readFile(path.join(snapshot.dir, 'preview.json'), 'utf8'),
    ) as { at: number; length: number }[];

    // Single bytes and runs across each join, and some anywhere
    const ranges: [number, number][] = [
      [0, 0],
      [all.length - 1, all.length - 1],
    ];
    for (const { at } of layout) {
      ranges.push([at, at], [at - 1, at - 1], [at - 3, at + 3]);
    }
    let seed = 7;
    const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
    for (let i = 0; i < 20; i++) {
      const start = random(all.length);
      ranges.push([start, start + random(all.length - start)]);
    }
    for (const [start, end] of ranges) {
      const res = await get(id, { Range: `bytes=${start}-${end}` }).expect(206);
      expect(res.headers['content-range']).toBe(
        `bytes ${start}-${end}/${all.length}`,
      );
      expect((res.body as Buffer).equals(all.subarray(start, end + 1))).toBe(
        true,
      );
    }

    const suffix = await get(id, { Range: 'bytes=-100' }).expect(206);
    expect((suffix.body as Buffer).equals(all.subarray(-100))).toBe(true);
    const rest = await get(id, { Range: 'bytes=100-' }).expect(206);
    expect((rest.body as Buffer).equals(all.subarray(100))).toBe(true);
    const beyond = await get(id, { Range: `bytes=${all.length}-` }).expect(416);
    expect(beyond.headers['content-range']).toBe(`bytes */${all.length}`);
    expect((beyond.body as Buffer).length).toBe(0);
    await get(id, { Range: 'bytes=0-1,4-5' }).expect(200);

    const head = await f
      .http()
      .head(url(id))
      .set('Authorization', f.bearer('owner'))
      .expect(200);
    expect(head.headers).toMatchObject({
      'content-length': String(all.length),
      'content-type': 'video/mp4',
      'accept-ranges': 'bytes',
      etag: `"${id}"`,
    });

    await get(id, { Range: 'bytes=0-9', 'If-Range': `"${id}"` }).expect(206);
    const changed = await get(id, {
      Range: 'bytes=0-9',
      'If-Range': '"another"',
    }).expect(200);
    expect((changed.body as Buffer).length).toBe(all.length);
  });

  it("is a 404 for someone else, and another instance's ranges are the same", async () => {
    await share();
    const { snapshotId: id } = await post();
    const all = await whole(id);

    await f
      .http()
      .get(url(id))
      .set('Authorization', f.bearer('other'))
      .set('Range', 'bytes=0-0')
      .expect(404);

    const res = await f
      .http()
      .get(url(id))
      .set('Authorization', f.bearer('owner'))
      .expect(200);
    expect(res.headers['content-length']).toBe(String(all.length));
    const there = await request(second.getHttpServer())
      .get(url(id))
      .set('Authorization', f.bearer('owner'))
      .set('Range', 'bytes=500-4999')
      .buffer(true)
      .parse(binary as never)
      .expect(206);
    expect((there.body as Buffer).equals(all.subarray(500, 5000))).toBe(true);
  });

  it('keeps the same bytes when its chunks are trimmed away', async () => {
    await share();
    const { snapshotId: id } = await post();
    const all = await whole(id);

    await fs.rm(dir, { recursive: true, force: true });

    expect((await whole(id)).equals(all)).toBe(true);
  });

  it.each(['EXDEV', 'EPERM'])(
    'copies where links are refused (%s), and plays the same',
    async (code) => {
      await share();
      const linked = await whole((await post()).snapshotId);
      const link = jest
        .spyOn(fs, 'link')
        .mockRejectedValue(Object.assign(new Error(code), { code }));
      let id: string;
      try {
        id = (await post()).snapshotId;
      } finally {
        link.mockRestore();
      }
      await fs.rm(dir, { recursive: true, force: true });

      expect((await whole(id)).equals(linked)).toBe(true);
    },
  );

  it('two previews asked for at once both succeed, and a capture during one', async () => {
    await share();

    const [a, b, capture] = await Promise.all([
      post(),
      post(),
      service().createSnapshot(f.id.owner, session, { preview: false }),
    ]);

    expect(a.snapshotId).not.toBe(b.snapshotId);
    expect(capture.plan.entries).toHaveLength(4);
  });

  /** The first picture from `input`, as 8-bit gray */
  async function frame(input: string[]): Promise<Buffer> {
    const out = path.join(root, `frame-${Math.random()}.gray`);
    await ffmpegExec.runFfmpeg(
      ['-v', 'error', '-y', ...input, '-map', '0:v:0', '-frames:v', '1'].concat(
        ['-pix_fmt', 'gray', '-f', 'rawvideo', out],
      ),
      { timeoutMs: 60_000 },
    );
    return fs.readFile(out);
  }

  const audioPackets = async (file: string) =>
    (
      await ffmpegExec.runFfmpeg(
        ['-v', 'error', '-select_streams', 'a', '-show_entries'].concat([
          'packet=pts_time',
          '-of',
          'csv=p=0',
          file,
        ]),
        { timeoutMs: 30_000, binary: 'ffprobe' },
      )
    )
      .trim()
      .split('\n').length;

  const durationOf = async (file: string) =>
    Number(
      (
        await ffmpegExec.runFfmpeg(
          [
            '-v',
            'error',
            '-show_entries',
            'format=duration',
            '-of',
            'csv=p=0',
          ].concat(file),
          { timeoutMs: 30_000, binary: 'ffprobe' },
        )
      ).trim(),
    );

  it.each([
    ['across a join', 1.5, 3],
    ['in the chunk without audio', 4.5, 5.5],
    ['in the open chunk', 6.5, 7.5],
  ])(
    "starts a clip on the preview's picture: %s",
    async (_, startSeconds, endSeconds) => {
      await share();
      const { snapshotId } = await post();
      const preview = path.join(root, `preview-${snapshotId}.mp4`);
      await fs.writeFile(preview, await whole(snapshotId));

      const clip = await service().copyClipNow(await snapshotOf(snapshotId), {
        startSeconds,
        endSeconds,
      });

      const expected = await frame([
        '-ss',
        String(startSeconds),
        '-i',
        preview,
      ]);
      const actual = await frame(['-i', clip]);
      expect(actual.length).toBe(320 * 180);
      expect(actual.equals(expected)).toBe(true);
      // ...and that picture tells this time from another
      const later = await frame([
        '-ss',
        String(startSeconds + 0.3),
        '-i',
        preview,
      ]);
      expect(later.equals(expected)).toBe(false);
      expect(await durationOf(clip)).toBeCloseTo(endSeconds - startSeconds, 0);
      // ...with sound all the way, silent or not (1024 samples a packet)
      expect(await audioPackets(clip)).toBeGreaterThan(
        ((endSeconds - startSeconds) * 48000) / 1024 - 4,
      );
      await fs.rm(clip);
    },
  );

  it('keeps its bytes, and the clip its end, when the open chunk grows and is renamed', async () => {
    await finished(0, 0);
    await open(2, 40);
    const made = await post();
    const all = await whole(made.snapshotId);
    const snapshot = await snapshotOf(made.snapshotId);

    // The recorder writes on into the same file, then closes it
    const part = path.join(dir, `${chunkName(5)}.mkv.part`);
    const full = await fs.readFile(
      path.join(FIXTURES, `${chunkName(5)}.mkv.part`),
    );
    await fs.appendFile(part, full.subarray((await fs.stat(part)).size));
    await fs.rename(part, path.join(dir, `${chunkName(5)}.mkv`));

    expect((await whole(made.snapshotId)).equals(all)).toBe(true);
    const clip = await service().copyClipNow(snapshot, {
      startSeconds: 0.5,
      endSeconds: made.durationSeconds,
    });
    const length = await durationOf(clip);
    expect(Math.abs(length - (made.durationSeconds - 0.5))).toBeLessThan(0.15);
    await fs.rm(clip);
  });

  /** Matroska blocks of 6-byte silent audio frames, in a cluster of their own */
  function audioCluster(fromMs: number, frames: number): Buffer {
    const silent = Buffer.from('211004608c1c', 'hex');
    const time = Buffer.alloc(8);
    time.writeBigUInt64BE(BigInt(fromMs));
    const blocks = Array.from({ length: frames }, (_, i) => {
      const at = Buffer.alloc(2);
      at.writeInt16BE(Math.round((i * 1024) / 48));
      return Buffer.concat([
        Buffer.from([0xa3, 0x80 | (4 + silent.length), 0x82]),
        at,
        Buffer.from([0x80]),
        silent,
      ]);
    });
    return Buffer.concat([
      Buffer.from('1f43b67501ffffffffffffff', 'hex'),
      Buffer.from([0xe7, 0x88]),
      time,
      ...blocks,
    ]);
  }

  it.each([
    ['only a header in the index', 0, 0],
    ['an index that stopped early', 20, 0],
    ['video that stops while the audio goes on', 20, 100],
  ])(
    'captures the open chunk to its end with %s',
    async (_, records, moreAudio) => {
      await open(0);
      const part = path.join(dir, `${chunkName(5)}.mkv.part`);
      const index = path.join(dir, `${chunkName(5)}.idx`);
      await fs.truncate(index, HEADER + records * RECORD);
      if (moreAudio) await fs.appendFile(part, audioCluster(2000, moreAudio));
      // What a remux of the file (the capture's old way) makes of it
      const remux = path.join(root, `remux-${Math.random()}.mp4`);
      await ffmpegExec.runFfmpeg(
        [
          '-v',
          'error',
          '-y',
          '-f',
          'matroska',
          '-i',
          part,
          '-c',
          'copy',
          remux,
        ],
        { timeoutMs: 60_000 },
      );
      const expected = await durationOf(remux);

      const capture = await service().createSnapshot(f.id.owner, session, {
        preview: false,
      });
      const clip = await service().copyClipNow(capture, {
        startSeconds: 0,
        endSeconds: capture.plan.durationSeconds,
      });

      expect(expected).toBeGreaterThan(moreAudio ? 3.9 : 1.9);
      expect(Math.abs(capture.plan.durationSeconds - expected)).toBeLessThan(
        0.05,
      );
      expect(Math.abs((await durationOf(clip)) - expected)).toBeLessThan(0.1);
      await fs.rm(clip);
      // A preview still goes by the index alone
      if (records) {
        const preview = await post();
        expect(preview.durationSeconds).toBeLessThan(1);
      }
    },
  );

  /** Make the preview 64 MB long, more than the sockets buffer */
  async function enlarge(id: string): Promise<number> {
    const snapshot = await snapshotOf(id);
    const length = 64 * 1024 * 1024;
    const headLength = (await fs.stat(path.join(snapshot.dir, 'preview.head')))
      .size;
    await fs.writeFile(path.join(snapshot.dir, 'big'), Buffer.alloc(length, 1));
    await fs.writeFile(
      path.join(snapshot.dir, 'preview.json'),
      JSON.stringify([{ at: headLength, length, file: 'big', from: 0 }]),
    );
    const size = headLength + length;
    await redis().set(
      `replay:snapshot:${id}`,
      JSON.stringify({ ...snapshot, previewSize: size }),
      'KEEPTTL',
    );
    return size;
  }

  /** A response that nothing has read yet */
  async function paused(id: string) {
    const server = f.app.getHttpServer() as unknown as http.Server;
    if (!server.listening) {
      await new Promise<void>((resolve) => server.listen(0, resolve));
    }
    const request = http.get({
      port: (server.address() as AddressInfo).port,
      path: url(id),
      headers: { Authorization: f.bearer('owner') },
    });
    const response = await new Promise<http.IncomingMessage>((resolve) =>
      request.on('response', resolve),
    );
    return { request, response };
  }

  it('sends all of it though the preview expires half-way', async () => {
    await share();
    const { snapshotId: id } = await post();
    const size = await enlarge(id);
    const snapshot = await snapshotOf(id);
    const { response } = await paused(id);

    await redis().del(`replay:snapshot:${id}`);
    const past = new Date(Date.now() - 10 * 60 * 1000);
    await fs.utimes(path.join(snapshot.dir, '.used'), past, past);
    await redis().del('replay:work-sweep-lock');
    await service().sweepWork();
    let received = 0;
    response.on('data', (c: Buffer) => (received += c.length));
    await new Promise((resolve) => response.on('end', resolve));

    expect(received).toBe(size);
    await get(id, { Range: 'bytes=0-0' }).expect(404);
  });

  const heldReads = async (id: string) =>
    (await fs.readdir((await snapshotOf(id)).dir)).filter((n) =>
      n.startsWith('ref-live-'),
    ).length;

  /** Wait (bounded) until no read holds the snapshot */
  async function released(id: string) {
    for (let i = 0; i < 500 && (await heldReads(id)) > 0; i++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    expect(await heldReads(id)).toBe(0);
  }

  it('allows 16 reads at once per user; a finished or left one frees its place', async () => {
    await share();
    const { snapshotId: id } = await post();
    // Finished reads don't count
    for (let i = 0; i < 20; i++) {
      await get(id, { Range: 'bytes=0-0' }).expect(206);
    }
    await enlarge(id);

    const readers: Awaited<ReturnType<typeof paused>>[] = [];
    for (let i = 0; i < 16; i++) readers.push(await paused(id));
    await get(id, { Range: 'bytes=0-0' }).expect(429);

    readers.pop()!.request.destroy();
    let status = 429;
    for (let i = 0; i < 300 && status === 429; i++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
      status = (await get(id, { Range: 'bytes=0-0' })).status;
    }
    expect(status).toBe(206);
    for (const reader of readers) reader.request.destroy();
    await released(id);
  });

  it.each(['short', 'gone'])(
    'drops the connection when a file is %s mid-read, and frees the place',
    async (how) => {
      await share();
      const { snapshotId: id } = await post();
      const size = await enlarge(id);
      const snapshot = await snapshotOf(id);
      // Two files, so that the second is opened only once the first is sent
      const big = path.join(snapshot.dir, 'big');
      const next = path.join(snapshot.dir, 'next');
      await fs.copyFile(big, next);
      const head = size - 64 * 1024 * 1024;
      const half = 32 * 1024 * 1024;
      await fs.writeFile(
        path.join(snapshot.dir, 'preview.json'),
        JSON.stringify([
          { at: head, length: half, file: 'big', from: 0 },
          { at: head + half, length: half, file: 'next', from: 0 },
        ]),
      );

      // More failed reads than the user has places
      for (let i = 0; i < 17; i++) {
        const { response } = await paused(id);
        expect(response.statusCode).toBe(200);
        if (how === 'gone') await fs.rename(next, `${next}.away`);
        else await fs.truncate(next, 1000);
        let received = 0;
        response.on('data', (c: Buffer) => (received += c.length));
        response.on('error', () => undefined);
        await new Promise((resolve) => response.on('close', resolve));
        expect(response.complete).toBe(false);
        expect(received).toBeLessThan(size);
        if (how === 'gone') await fs.rename(`${next}.away`, next);
        else await fs.copyFile(big, next);
      }

      await released(id);
      await get(id, { Range: 'bytes=0-0' }).expect(206);
    },
  );

  it('holds little memory for slow readers, and closes their files when they leave', async () => {
    await share();
    const { snapshotId: id } = await post();
    await enlarge(id);
    const snapshot = await snapshotOf(id);
    const openFiles = async () => {
      const links = await Promise.all(
        (await fs.readdir('/proc/self/fd')).map((fd) =>
          fs.readlink(`/proc/self/fd/${fd}`).catch(() => ''),
        ),
      );
      return links.filter((l) => l.startsWith(snapshot.dir)).length;
    };
    const before = process.memoryUsage().arrayBuffers;

    const readers: Awaited<ReturnType<typeof paused>>[] = [];
    for (let i = 0; i < 4; i++) readers.push(await paused(id));
    // Until reading has stalled on the full sockets
    await new Promise((resolve) => setTimeout(resolve, 500));

    expect(await openFiles()).toBeGreaterThan(0);
    expect(process.memoryUsage().arrayBuffers - before).toBeLessThan(
      48 * 1024 * 1024,
    );
    for (const reader of readers) reader.request.destroy();
    for (let i = 0; i < 300 && (await openFiles()) > 0; i++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    expect(await openFiles()).toBe(0);
  });
});

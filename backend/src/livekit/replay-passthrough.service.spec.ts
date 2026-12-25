import {
  BadRequestException,
  HttpException,
  NotFoundException,
  ServiceUnavailableException,
} from '@nestjs/common';
import { Job } from 'bullmq';
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import {
  ClipAbandonedError,
  ReplayPassthroughService,
  ReplaySnapshot,
} from './replay-passthrough.service';
import * as ffmpegExec from './ffmpeg-exec';
import * as chunkIndex from './replay-chunk-index';

jest.mock('./ffmpeg-exec');
// The chunks here are empty files: their indexes are made up (the real reader
// has its own spec, and the e2e specs read real chunks)
jest.mock('./replay-chunk-index', () => ({
  ...jest.requireActual<typeof chunkIndex>('./replay-chunk-index'),
  readChunkIndex: jest.fn(),
  readChunkIndexes: jest.fn(),
}));

/** A preview's head file */
const headOf = (snapshot: { dir: string }) =>
  path.join(snapshot.dir, 'preview.head');

/** Video frame times (ms) by chunk file name; one frame at 0 otherwise */
const frames = new Map<string, number[]>();

async function fakeIndex(file: string): Promise<chunkIndex.ChunkIndex> {
  await fs.stat(file);
  return {
    samples: (frames.get(path.basename(file)) ?? [0]).map((ms, i) => ({
      offset: i,
      size: 1,
      ms,
      track: 1,
      key: i === 0,
    })),
    avcC: Buffer.from([1, 0x42, 0, 0x1f, 0xff, 0xe0, 0]),
    width: 1920,
    height: 1080,
    size: frames.get(path.basename(file))?.length ?? 1,
    walked: false,
  };
}

async function fakeIndexes(chunks: { file: string }[]) {
  return Promise.allSettled(chunks.map((c) => fakeIndex(c.file)));
}

function setup(env: Record<string, string> = {}) {
  const db = {
    egressSession: {
      create: jest.fn(),
      delete: jest.fn().mockResolvedValue(undefined),
      findMany: jest.fn().mockResolvedValue([]),
    },
    replayChunk: {
      findMany: jest.fn().mockResolvedValue([]),
    },
  };
  const storage = {
    resolveSegmentPath: jest.fn((p: string) => `/segments/${p}`),
    ensureDirectory: jest.fn().mockResolvedValue(undefined),
  };
  const redis = {
    set: jest.fn().mockResolvedValue('OK'),
    get: jest.fn().mockResolvedValue(null),
    mget: jest.fn(),
    scan: jest.fn().mockResolvedValue(['0', []]),
    hset: jest.fn().mockResolvedValue(1),
    hdel: jest.fn().mockResolvedValue(1),
    del: jest.fn().mockResolvedValue(1),
    hkeys: jest.fn().mockResolvedValue([]),
    publish: jest.fn().mockResolvedValue(1),
    expire: jest.fn().mockResolvedValue(1),
    exists: jest.fn().mockResolvedValue(1),
    ttl: jest.fn().mockResolvedValue(3600),
    eval: jest.fn().mockResolvedValue(1),
    // No events stream yet
    xinfo: jest.fn().mockRejectedValue(new Error('ERR no such key')),
    xpending: jest.fn().mockResolvedValue([]),
    xrange: jest.fn().mockResolvedValue([]),
    xrevrange: jest.fn().mockResolvedValue([]),
  };
  const clipQueue = { name: 'replay-clip', opts: {}, add: jest.fn() };
  const config = {
    get: jest.fn((key: string) => env[key]),
  };
  const service = new ReplayPassthroughService(
    config as any,
    db as any,
    storage as any,
    redis as any,
    clipQueue as any,
  );
  return { service, db, storage, redis, clipQueue };
}

/** A live recorder with `active` of `capacity` recordings. */
function heartbeat(
  redis: ReturnType<typeof setup>['redis'],
  ...beats: { active: number; capacity: number }[]
) {
  redis.scan.mockResolvedValue([
    '0',
    beats.map((_, i) => `replay:rec:node:rec-${i}`),
  ]);
  redis.mget.mockResolvedValue(beats.map((b) => JSON.stringify(b)));
}

const session = {
  id: 'session-1',
  egressId: 'recorder-session-1',
  userId: 'user-1',
  roomName: 'room-1',
  channelId: 'room-1',
  segmentPath: 'seg-1',
  status: 'active',
} as any;

/** A ReplayChunk row as the events consumer writes it. */
function row(seq: number, over: Record<string, unknown> = {}) {
  return {
    id: `chunk-${seq}`,
    sessionId: 'session-1',
    seq,
    filename: `c-${String(seq).padStart(6, '0')}.mkv`,
    codec: 'h264',
    audioCodec: 'aac',
    spsHash: 'aa11',
    startSeconds: seq * 30,
    durationSeconds: 30,
    width: 1920,
    height: 1080,
    hasAudio: true,
    sync: 'sr',
    epochSync: 'sr',
    recovered: false,
    recorder: 'rec-a',
    createdAt: new Date(),
    ...over,
  };
}

describe('ReplayPassthroughService', () => {
  beforeEach(() => {
    jest.clearAllMocks();
    frames.clear();
    jest.mocked(chunkIndex.readChunkIndex).mockImplementation(fakeIndex);
    jest.mocked(chunkIndex.readChunkIndexes).mockImplementation(fakeIndexes);
  });

  describe('the start lock', () => {
    beforeEach(() => jest.useFakeTimers());
    afterEach(() => jest.useRealTimers());

    it('refuses with 429 when it stays taken', async () => {
      const { service, redis } = setup();
      redis.set.mockResolvedValue(null);
      const make = jest.fn();

      const refused = expect(
        service.withStartLock('user-1', make),
      ).rejects.toMatchObject({ status: 429 });
      await jest.advanceTimersByTimeAsync(16_000);

      await refused;
      expect(make).not.toHaveBeenCalled();
    });

    it('outlives a holder that died', async () => {
      const { service, redis } = setup();
      const diedAt = Date.now();
      // The dead start's lock lasts as long as any: the one asked for
      redis.set.mockImplementation((_k, _v, _px, ttl: number) =>
        Promise.resolve(Date.now() - diedAt >= ttl ? 'OK' : null),
      );

      const started = expect(
        service.withStartLock('user-1', () => Promise.resolve('started')),
      ).resolves.toBe('started');
      await jest.advanceTimersByTimeAsync(16_000);

      await started;
    });

    it('is renewed while the start runs, and no longer', async () => {
      const { service, redis } = setup();
      let finish!: () => void;
      const running = service.withStartLock(
        'user-1',
        () => new Promise<void>((resolve) => (finish = resolve)),
      );
      const renewals = () =>
        redis.eval.mock.calls.filter(([script]) =>
          String(script).includes('PEXPIRE'),
        ).length;

      await jest.advanceTimersByTimeAsync(30_000);
      expect(renewals()).toBe(10);

      finish();
      await running;
      await jest.advanceTimersByTimeAsync(30_000);
      expect(renewals()).toBe(10);
    });

    it('is a 503 when Redis is down', async () => {
      const { service, redis } = setup();
      redis.set.mockRejectedValue(new Error('Connection is closed.'));

      await expect(service.withStartLock('user-1', jest.fn())).rejects.toThrow(
        new ServiceUnavailableException(
          "Replays can't be recorded right now: the replay recorder isn't running.",
        ),
      );
    });
  });

  it('reads the chunk length from the environment', () => {
    expect((setup().service as any).chunkSeconds).toBe(30);
    expect(
      (setup({ REPLAY_CHUNK_SECONDS: '20' }).service as any).chunkSeconds,
    ).toBe(20);
    expect(() => setup({ REPLAY_CHUNK_SECONDS: '5' })).toThrow(
      /REPLAY_CHUNK_SECONDS/,
    );
  });

  describe('start', () => {
    const params = {
      userId: 'user-1',
      channelId: 'room-1',
      roomName: 'room-1',
      videoTrackId: 'TR_v',
      audioTrackId: 'TR_a',
    };

    it('creates the session, then asks the recorder for it', async () => {
      const { service, db, redis } = setup({ REPLAY_CHUNK_SECONDS: '20' });
      heartbeat(redis, { active: 1, capacity: 8 });
      db.egressSession.create.mockImplementation(({ data }) =>
        Promise.resolve(data),
      );

      const result = await service.start(params);

      const data = db.egressSession.create.mock.calls[0][0].data;
      expect(data).toMatchObject({
        egressId: `recorder-${data.id}`,
        segmentPath: data.id,
        status: 'active',
      });
      expect(result.id).toBe(data.id);
      // no codec given: not known yet (the first chunk's)
      expect(data.videoCodec).toBeNull();
      expect(redis.hset).toHaveBeenCalledWith(
        'replay:rec:want',
        data.id,
        expect.any(String),
      );
      expect(JSON.parse(redis.hset.mock.calls[0][2])).toEqual({
        sessionId: data.id,
        room: 'room-1',
        participantIdentity: 'user-1',
        videoTrackSid: 'TR_v',
        audioTrackSid: 'TR_a',
        dir: data.id,
        chunkSeconds: 20,
      });
      expect(redis.publish).toHaveBeenCalledWith('replay:rec:changed', data.id);
    });

    it('stores the codec of the published track', async () => {
      const { service, db, redis } = setup();
      heartbeat(redis, { active: 0, capacity: 8 });
      db.egressSession.create.mockImplementation(({ data }) =>
        Promise.resolve(data),
      );
      await service.start({ ...params, videoCodec: 'video/H264' });
      await service.start({ ...params, videoCodec: '' });
      expect(
        db.egressSession.create.mock.calls.map((c) => c[0].data.videoCodec),
      ).toEqual(['h264', null]);
      for (const codec of ['video/VP8', 'video/AV1']) {
        await expect(
          service.start({ ...params, videoCodec: codec }),
        ).rejects.toThrow(/H\.264/);
      }
    });

    it('is 503 without a live recorder heartbeat, and nothing is created', async () => {
      const { service, db, redis } = setup();
      await expect(service.start(params)).rejects.toThrow(
        ServiceUnavailableException,
      );
      // A heartbeat that expired between the scan and the read
      redis.scan.mockResolvedValue(['0', ['replay:rec:node:gone']]);
      redis.mget.mockResolvedValue([null]);
      await expect(service.start(params)).rejects.toThrow(
        ServiceUnavailableException,
      );
      expect(db.egressSession.create).not.toHaveBeenCalled();
      expect(redis.hset).not.toHaveBeenCalled();
    });

    it('is 503 when every recorder is full', async () => {
      const { service, redis } = setup();
      heartbeat(redis, { active: 8, capacity: 8 }, { active: 2, capacity: 2 });
      await expect(service.start(params)).rejects.toThrow(/busy/);
      heartbeat(redis, { active: 8, capacity: 8 }, { active: 1, capacity: 2 });
      await expect(service.assertRecorderAvailable()).resolves.toBeUndefined();
    });

    it('removes the session again when Redis refuses the request', async () => {
      const { service, db, redis } = setup();
      heartbeat(redis, { active: 0, capacity: 8 });
      db.egressSession.create.mockImplementation(({ data }) =>
        Promise.resolve(data),
      );
      redis.hset.mockRejectedValue(new Error('READONLY'));
      await expect(service.start(params)).rejects.toThrow('READONLY');
      expect(db.egressSession.delete).toHaveBeenCalledWith({
        where: { id: db.egressSession.create.mock.calls[0][0].data.id },
      });
    });
  });

  describe('stopRecording', () => {
    it('removes the session from want and waits for the recorder to let go', async () => {
      const { service, redis } = setup();
      redis.get
        .mockResolvedValueOnce('rec-a')
        .mockResolvedValueOnce('rec-a')
        .mockResolvedValueOnce(null);
      await service.stopRecording('session-1');
      expect(redis.hdel).toHaveBeenCalledWith('replay:rec:want', 'session-1');
      expect(redis.publish).toHaveBeenCalledWith(
        'replay:rec:changed',
        'session-1',
      );
      expect(redis.get).toHaveBeenCalledTimes(3);
      expect(redis.get).toHaveBeenCalledWith('replay:rec:lease:session-1');
    });

    it("doesn't wait for a share that ended by itself", async () => {
      const { service, redis } = setup();
      redis.hdel.mockResolvedValue(0);
      redis.get.mockResolvedValue('ended');
      await service.stopRecording('session-1');
      expect(redis.publish).not.toHaveBeenCalled();
      expect(redis.get).toHaveBeenCalledTimes(1);
    });
  });

  describe('createSnapshot', () => {
    /** REPLAY_SEGMENTS_PATH */
    let root: string;
    /** The session's directory (the recorder's chunks) */
    let dir: string;
    let ffmpeg: string[][];
    beforeEach(async () => {
      root = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-snap-'));
      dir = path.join(root, 'seg-1');
      await fs.mkdir(dir);
      ffmpeg = [];
      jest.mocked(ffmpegExec.runFfmpeg).mockImplementation(async (args) => {
        ffmpeg.push(args);
        // Takes a moment, so concurrent snapshots interleave
        await new Promise((resolve) => setTimeout(resolve, 5));
        await fs.writeFile(args[args.length - 1], 'webm');
        return '';
      });
    });
    afterEach(() => fs.rm(root, { recursive: true, force: true }));

    function snapshotSetup() {
      const t = setup();
      const records = new Set<string>();
      t.redis.set.mockImplementation((key: string) => {
        records.add(key);
        return Promise.resolve('OK');
      });
      t.redis.del.mockImplementation((key: string) =>
        Promise.resolve(Number(records.delete(key))),
      );
      const has = (key: string) => Promise.resolve(Number(records.has(key)));
      t.redis.exists.mockImplementation(has);
      t.redis.expire.mockImplementation(has);
      t.storage.resolveSegmentPath.mockImplementation((p: string) =>
        path.join(root, p),
      );
      t.storage.ensureDirectory.mockImplementation((d: string) =>
        fs.mkdir(d, { recursive: true }).then(() => undefined),
      );
      return t;
    }

    const snapshotsOf = (sessionId: string) =>
      path.join(root, '_replay-work', 'snapshots', sessionId);
    const ago = (ms: number) => new Date(Date.now() - ms);
    async function age(snapshotDir: string, ms: number) {
      await fs.utimes(path.join(snapshotDir, '.used'), ago(ms), ago(ms));
    }

    /** An H.264 chunk row (Matroska, AAC) */
    const h264 = (seq: number, over: Record<string, unknown> = {}) =>
      row(seq, {
        filename: `c-${String(seq).padStart(6, '0')}.mkv`,
        codec: 'h264',
        audioCodec: 'aac',
        spsHash: 'aa11',
        ...over,
      });

    it('H.264: an MP4 index over the chunks, with no FFmpeg; other codecs are left out', async () => {
      const { service, db, redis } = snapshotSetup();
      const rows = [
        row(0, {
          codec: 'vp8',
          filename: 'c-000000.webm',
          audioCodec: 'opus',
          spsHash: null,
        }),
        h264(1, { hasAudio: false }),
        h264(2),
      ];
      for (const r of rows) await fs.writeFile(path.join(dir, r.filename), '');
      db.replayChunk.findMany.mockResolvedValue([...rows].reverse());

      const snapshot = await service.createSnapshot('user-1', session);

      expect(ffmpeg).toEqual([]);
      expect(path.basename(snapshot.path)).toBe('no-single-file');
      const head = await fs.readFile(headOf(snapshot));
      expect(head.toString('latin1', 4, 8)).toBe('ftyp');
      const layout = JSON.parse(
        await fs.readFile(path.join(snapshot.dir, 'preview.json'), 'utf8'),
      ) as { at: number; length: number }[];
      const last = layout.at(-1)!;
      expect(snapshot.previewSize).toBe(last.at + last.length);
      expect(snapshot.concat).toBe(
        [
          'ffconcat version 1.0',
          `file '${path.join(snapshot.dir, 'c-000001.mkv')}'`,
          'duration 30.000000',
          `file '${path.join(snapshot.dir, 'c-000002.mkv')}'`,
          'duration 30.000000',
          '',
        ].join('\n'),
      );
      // The layout stays out of the record
      const stored = redis.set.mock.calls.at(-1)![1] as string;
      expect(stored).not.toContain('"at"');
    });

    /** Snapshot of three chunks, the first and last without audio */
    async function threeChunks(silent: number[]) {
      const t = snapshotSetup();
      const rows = [0, 1, 2].map((seq) =>
        h264(seq, { hasAudio: !silent.includes(seq) }),
      );
      for (const r of rows) await fs.writeFile(path.join(dir, r.filename), '');
      t.db.replayChunk.findMany.mockResolvedValue([...rows].reverse());
      const snapshot = await t.service.createSnapshot('user-1', session);
      const lists: string[] = [];
      jest.mocked(ffmpegExec.runFfmpeg).mockImplementation(async (args) => {
        ffmpeg.push(args);
        if (args.includes('concat')) {
          lists.push(await fs.readFile(args[args.indexOf('-i') + 1], 'utf8'));
        }
        await fs.writeFile(args[args.length - 1], 'mp4');
        return '';
      });
      const names = () =>
        [...lists.at(-1)!.matchAll(/^file '(.*)'$/gm)].map((m) =>
          path.basename(m[1]),
        );
      return { ...t, snapshot, names };
    }

    it('fills silence at clip time, only for chunks in the range and the first', async () => {
      const t = await threeChunks([2]);

      const out = await t.service.copyClipNow(t.snapshot, {
        startSeconds: 0,
        endSeconds: 20,
      });
      expect(ffmpeg).toHaveLength(1);
      expect(t.names()).toEqual([
        'c-000000.mkv',
        'c-000001.mkv',
        'c-000002.mkv',
      ]);

      ffmpeg.length = 0;
      const late = await t.service.copyClipNow(t.snapshot, {
        startSeconds: 62,
        endSeconds: 80,
      });
      expect(ffmpeg).toHaveLength(2);
      expect(ffmpeg[0].join(' ')).toContain('anullsrc');
      expect(t.names()[2]).toBe(`${path.basename(late)}.silent-2.mkv`);
      // Gone with the clip, and nothing added to the snapshot
      expect(await fs.readdir(path.dirname(out))).toEqual(
        [path.basename(out), path.basename(late)].sort(),
      );
      expect(await fs.readdir(t.snapshot.dir)).not.toContain('silent-2.mkv');
    });

    it('fills the first chunk even outside the range: it gives FFmpeg its streams', async () => {
      const t = await threeChunks([0]);

      const out = await t.service.copyClipNow(t.snapshot, {
        startSeconds: 65,
        endSeconds: 80,
      });

      expect(t.names()[0]).toBe(`${path.basename(out)}.silent-0.mkv`);
    });

    it('copies a job queued before the upgrade by its list', async () => {
      const t = await threeChunks([1]);
      const job = t.service['clipJob'](
        t.snapshot,
        { startSeconds: 0, endSeconds: 60 },
        path.join(root, '_replay-work', 'clips', 'old.mp4'),
      );
      job.source.entries = undefined;

      await t.service.copyClip(job, 'old');

      expect(ffmpeg).toHaveLength(1);
      expect(t.names()).toEqual([
        'c-000000.mkv',
        'c-000001.mkv',
        'c-000002.mkv',
      ]);
    });

    const openRecord = {
      seq: 1,
      file: 'c-000001.mkv',
      startSeconds: 30,
      width: 1920,
      height: 1080,
      hasAudio: true,
      sync: 'sr',
      epochSync: 'sr',
      codec: 'h264',
      spsHash: 'aa11',
    };

    /** A share with one finished chunk and an open one of 8 s */
    async function openShare(name: string) {
      const t = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      await fs.writeFile(path.join(dir, name), 'open');
      frames.set(name, [0, 4000]);
      t.db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      t.redis.get.mockImplementation((key: string) =>
        Promise.resolve(
          key === 'replay:rec:open:session-1'
            ? JSON.stringify(openRecord)
            : null,
        ),
      );
      return t;
    }

    it('links the open chunk, with the length its frames give', async () => {
      const { service } = await openShare('c-000001.mkv.part');

      const snapshot = await service.createSnapshot('user-1', session);

      expect(ffmpeg).toEqual([]);
      expect(snapshot.plan.durationSeconds).toBe(38);
      const link = path.join(snapshot.dir, 'c-000001.mkv.part');
      expect((await fs.stat(link)).ino).toBe(
        (await fs.stat(path.join(dir, 'c-000001.mkv.part'))).ino,
      );
      expect(chunkIndex.readChunkIndex).toHaveBeenCalledWith(link, {
        open: true,
        tail: false,
        indexPath: path.join(dir, 'c-000001.idx'),
      });
    });

    it('takes the open chunk by its final name when it has just been closed', async () => {
      const { service } = await openShare('c-000001.mkv');

      const snapshot = await service.createSnapshot('user-1', session);

      expect(snapshot.plan.entries.map((e) => path.basename(e.path))).toEqual([
        'c-000000.mkv',
        'c-000001.mkv',
      ]);
    });

    it.each(['EPERM', 'ENOTSUP', 'EXDEV', 'EMLINK'])(
      'copies where the storage has no hard links (%s), warning once',
      async (code) => {
        const { service } = await openShare('c-000001.mkv.part');
        const warn = jest.spyOn(service['logger'], 'warn');
        const link = jest
          .spyOn(fs, 'link')
          .mockRejectedValue(Object.assign(new Error(code), { code }));
        // The indexed bytes: 'op' of 'open'
        jest
          .mocked(chunkIndex.readChunkIndex)
          .mockImplementation(async (file) => ({
            ...(await fakeIndex(file)),
            size: 2,
          }));
        try {
          const snapshot = await service.createSnapshot('user-1', session);
          await service.createSnapshot('user-1', session);

          await expect(
            fs.readFile(path.join(snapshot.dir, 'c-000001.mkv.part'), 'utf8'),
          ).resolves.toBe('op');
          expect(snapshot.plan.entries).toHaveLength(2);
          expect(warn).toHaveBeenCalledTimes(1);
        } finally {
          link.mockRestore();
        }
      },
    );

    it('leaves out a chunk whose index cannot be read, and reaches further back', async () => {
      const { service, db } = snapshotSetup();
      const rows = Array.from({ length: 22 }, (_, seq) => h264(seq));
      for (const r of rows) await fs.writeFile(path.join(dir, r.filename), '');
      db.replayChunk.findMany.mockResolvedValue([...rows].reverse());
      jest
        .mocked(chunkIndex.readChunkIndexes)
        .mockImplementation((chunks) =>
          Promise.allSettled(
            chunks.map((c) =>
              c.file.endsWith('c-000010.mkv')
                ? Promise.reject(new Error('bad'))
                : fakeIndex(c.file),
            ),
          ),
        );

      const snapshot = await service.createSnapshot('user-1', session);

      const seqs = snapshot.plan.entries.map((e) => e.seq);
      expect(seqs).not.toContain(10);
      // 600 s from the 20 newest that can be read
      expect(seqs).toHaveLength(20);
      expect(seqs[0]).toBe(1);
      expect(await fs.readdir(snapshot.dir)).not.toContain('c-000010.mkv');
      expect(await fs.readdir(snapshot.dir)).not.toContain('c-000000.mkv');
    });

    it('gives a record its full life again when read with under half an hour left', async () => {
      const t = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      t.db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      const snapshot = await t.service.createSnapshot('user-1', session);
      t.redis.get.mockResolvedValue(JSON.stringify(snapshot));
      t.redis.expire.mockClear();

      t.redis.ttl.mockResolvedValue(1801);
      await (
        await t.service.readSnapshot('user-1', snapshot.snapshotId)
      ).release();
      expect(t.redis.expire).not.toHaveBeenCalled();

      t.redis.ttl.mockResolvedValue(1799);
      await (
        await t.service.readSnapshot('user-1', snapshot.snapshotId)
      ).release();
      expect(t.redis.expire).toHaveBeenCalledWith(
        `replay:snapshot:${snapshot.snapshotId}`,
        3600,
      );
    });

    it('a snapshot has a maximum age: reads stop renewing it after 3 hours', async () => {
      const t = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      t.db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      const snapshot = await t.service.createSnapshot('user-1', session);
      t.redis.ttl.mockResolvedValue(60);
      const read = async (age: number) => {
        t.redis.get.mockResolvedValue(
          JSON.stringify({ ...snapshot, createdAt: Date.now() - age }),
        );
        t.redis.expire.mockClear();
        await (
          await t.service.readSnapshot('user-1', snapshot.snapshotId)
        ).release();
        return t.redis.expire.mock.calls.length;
      };

      expect(await read(3 * 3600_000 - 5_000)).toBe(1);
      expect(await read(3 * 3600_000 + 1)).toBe(0);
    });

    it("names no file in the record's path, so an older replica answers 404", async () => {
      const t = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      t.db.replayChunk.findMany.mockResolvedValue([h264(0)]);

      const snapshot = await t.service.createSnapshot('user-1', session);

      expect(path.dirname(snapshot.path)).toBe(snapshot.dir);
      await expect(fs.stat(snapshot.path)).rejects.toMatchObject({
        code: 'ENOENT',
      });
    });

    it('tidies for a read at most once every 30 s per session', async () => {
      const t = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      t.db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      const snapshot = await t.service.createSnapshot('user-1', session);
      t.redis.get.mockResolvedValue(JSON.stringify(snapshot));
      const tidy = jest
        .spyOn(t.service as any, 'tidySnapshots')
        .mockResolvedValue(undefined);
      const start = Date.now();
      const clock = jest.spyOn(Date, 'now');
      const readAt = async (ms: number) => {
        clock.mockReturnValue(start + ms);
        await (
          await t.service.readSnapshot('user-1', snapshot.snapshotId)
        ).release();
        return tidy.mock.calls.length;
      };
      try {
        expect(await readAt(0)).toBe(1);
        expect(await readAt(29_000)).toBe(1);
        expect(await readAt(30_000)).toBe(2);
      } finally {
        clock.mockRestore();
      }
    });

    it('H.264: copyClipNow copies the range in the request and lets go of the snapshot', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      ffmpeg = [];

      const out = await service.copyClipNow(snapshot, {
        startSeconds: 5,
        endSeconds: 25,
      });

      expect(path.dirname(out)).toBe(path.join(root, '_replay-work', 'clips'));
      expect(ffmpeg).toHaveLength(1);
      expect(ffmpeg[0]).toEqual(
        expect.arrayContaining(['-ss', '5.000', '-c', 'copy', '-t', '20.000']),
      );
      expect(ffmpeg[0].at(-1)).toBe(out);
      // no hold on the snapshot and no list left behind
      const files = await fs.readdir(snapshot.dir);
      expect(files.filter((f) => f.startsWith('ref-'))).toEqual([]);
      await expect(fs.access(`${out}.ffconcat`)).rejects.toThrow();
    });

    it('copyClip makes its work folder itself, for a job that runs on another replica', async () => {
      const { service, db, storage } = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      ffmpeg = [];
      // queued elsewhere: this replica never made (or can't yet see) the folder
      const folder = path.join(root, '_replay-work', 'clips-elsewhere');
      const job = service['clipJob'](
        snapshot,
        { startSeconds: 5, endSeconds: 25 },
        path.join(folder, 'clip.mp4'),
      );

      await service.copyClip(job, 'clip');

      expect(storage.ensureDirectory).toHaveBeenCalledWith(folder);
      expect(ffmpeg).toHaveLength(1);
    });

    it('takes the duration of a recovered chunk from its index and skips removed ones', async () => {
      const { service, db } = snapshotSetup();
      const rows = [
        row(0),
        row(1, { durationSeconds: null, recovered: true }),
        row(2, { startSeconds: 64, recorder: 'rec-b' }),
      ];
      // chunk 0 was removed by the segment cleanup
      for (const r of rows.slice(1)) {
        await fs.writeFile(path.join(dir, r.filename), '');
      }
      db.replayChunk.findMany.mockResolvedValue([...rows].reverse());
      frames.set(row(1).filename, [0, 13625]);

      const snapshot = await service.createSnapshot('user-1', session);

      expect(snapshot.plan.entries.map((e) => e.seq)).toEqual([1, 2]);
      expect(snapshot.plan.durationSeconds).toBe(57.25);
      expect(snapshot.plan.segments).toBe(2);
    });

    it('works outside the session directory', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      expect(snapshot.dir).toBe(
        path.join(snapshotsOf('session-1'), snapshot.snapshotId),
      );
      expect(snapshot.path.startsWith(dir + path.sep)).toBe(false);
    });

    it('two snapshots made at once both finish (neither prunes the other)', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const [a, b] = await Promise.all([
        service.createSnapshot('user-1', session),
        service.createSnapshot('user-1', session),
      ]);
      await expect(fs.access(headOf(a))).resolves.toBeUndefined();
      await expect(fs.access(headOf(b))).resolves.toBeUndefined();
    });

    it('keeps at most two previews of five made in a row', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);

      const made: Awaited<ReturnType<typeof service.createSnapshot>>[] = [];
      for (let i = 0; i < 5; i++) {
        made.push(await service.createSnapshot('user-1', session));
        // used at clearly different times
        await age(made[i].dir, (5 - i) * 1000);
      }

      const left = await Promise.all(
        made.map((s) =>
          fs.access(headOf(s)).then(
            () => true,
            () => false,
          ),
        ),
      );
      expect(left).toEqual([false, false, false, true, true]);
    });

    it('keeps the preview a queued clip holds, and its snapshot on discard', async () => {
      const { service, db, redis } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const held = await service.createSnapshot('user-1', session);
      await fs.writeFile(path.join(held.dir, 'ref-job-1'), '');
      await age(held.dir, 60_000);

      for (let i = 0; i < 3; i++) {
        await service.createSnapshot('user-1', session);
      }
      await expect(fs.access(headOf(held))).resolves.toBeUndefined();

      await service.discardSnapshot(held);
      await expect(fs.access(headOf(held))).resolves.toBeUndefined();
      expect(redis.del).not.toHaveBeenCalledWith(
        `replay:snapshot:${held.snapshotId}`,
      );
    });

    it('writes no preview when none will be watched, and can discard it', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);

      const snapshot = await service.createSnapshot('user-1', session, {
        preview: false,
      });

      await expect(fs.access(headOf(snapshot))).rejects.toThrow();
      expect(ffmpeg).toEqual([]);
      await service.discardSnapshot(snapshot);
      await expect(fs.access(snapshot.dir)).rejects.toThrow();
    });

    it('removes unpublished snapshots once idle, and published ones with their share over', async () => {
      const { service, db, redis } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);

      const shown = await service.createSnapshot('user-1', session);
      const idle = await service.createSnapshot('user-1', session, {
        preview: false,
      });
      const recent = await service.createSnapshot('user-1', session, {
        preview: false,
      });
      await age(shown.dir, 10 * 60 * 1000);
      await age(idle.dir, 10 * 60 * 1000);

      db.egressSession.findMany.mockResolvedValue([{ id: 'session-1' }]);
      await service.sweepWork();
      await expect(fs.access(idle.dir)).rejects.toThrow();
      await expect(fs.access(recent.dir)).resolves.toBeUndefined();
      await expect(fs.access(headOf(shown))).resolves.toBeUndefined();

      db.egressSession.findMany.mockResolvedValue([]); // the share ended
      await service.sweepWork();
      await expect(fs.access(shown.dir)).rejects.toThrow();
      expect(redis.del).toHaveBeenCalledWith(
        `replay:snapshot:${shown.snapshotId}`,
      );
    });

    /** One snapshot of a share with one chunk */
    async function oneChunkShare() {
      const t = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      t.db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      t.db.egressSession.findMany.mockResolvedValue([{ id: 'session-1' }]);
      return t;
    }
    const refs = async (snapshotDir: string) =>
      (await fs.readdir(snapshotDir)).filter((f) => f.startsWith('ref-'));
    const MINUTES = 60 * 1000;
    /** Intervals only: file work and waits stay real */
    const fakeIntervals = () =>
      jest.useFakeTimers({
        doNotFake: [
          'Date',
          'hrtime',
          'nextTick',
          'performance',
          'queueMicrotask',
          'setImmediate',
          'clearImmediate',
          'setTimeout',
          'clearTimeout',
        ],
      });
    async function until(condition: () => Promise<boolean>) {
      for (let i = 0; i < 200; i++) {
        if (await condition()) return;
        await new Promise((resolve) => setTimeout(resolve, 5));
      }
      throw new Error('condition not met');
    }
    const freshened = (file: string) =>
      until(async () => Date.now() - (await fs.stat(file)).mtimeMs < MINUTES);

    it('leaves no reference when looking the record up fails', async () => {
      const { service, redis } = await oneChunkShare();
      const snapshot = await service.createSnapshot('user-1', session);
      redis.get.mockImplementation((key: string) =>
        Promise.resolve(
          key.startsWith('replay:snapshot:') ? JSON.stringify(snapshot) : null,
        ),
      );
      redis.exists.mockRejectedValueOnce(new Error('Redis timeout'));
      await expect(
        service.readSnapshot('user-1', snapshot.snapshotId),
      ).rejects.toThrow('Redis timeout');
      redis.exists.mockRejectedValueOnce(new Error('Redis timeout'));
      await expect(
        service.copyClipNow(snapshot, { startSeconds: 0, endSeconds: 1 }),
      ).rejects.toThrow('Redis timeout');
      redis.expire.mockRejectedValueOnce(new Error('Redis timeout'));
      await expect(
        service.enqueueClip({
          snapshot,
          range: { startSeconds: 0, endSeconds: 1 },
          finalize: {} as never,
        }),
      ).rejects.toThrow('Redis timeout');

      await expect(refs(snapshot.dir)).resolves.toEqual([]);
    });

    it('keeps a snapshot however long its build takes, then stops marking it', async () => {
      const { service } = await oneChunkShare();
      fakeIntervals();
      let survived = false;
      jest
        .mocked(chunkIndex.readChunkIndexes)
        .mockImplementation(async (chunks) => {
          const building = path.dirname(chunks[0].file);
          await age(building, 10 * MINUTES);
          jest.advanceTimersByTime(30_000);
          await freshened(path.join(building, '.used'));
          await service.sweepWork();
          survived = true;
          return fakeIndexes(chunks);
        });
      try {
        const snapshot = await service.createSnapshot('user-1', session);

        expect(survived).toBe(true);
        await expect(fs.access(headOf(snapshot))).resolves.toBeUndefined();
        expect(jest.getTimerCount()).toBe(0);

        jest
          .mocked(chunkIndex.readChunkIndexes)
          .mockRejectedValue(new Error('the disk is gone'));
        await expect(service.createSnapshot('user-1', session)).rejects.toThrow(
          'the disk is gone',
        );
        expect(jest.getTimerCount()).toBe(0);
      } finally {
        jest.useRealTimers();
      }
    });

    it("tells idle time by the file system's clock, not this instance's", async () => {
      const { service } = await oneChunkShare();
      const snapshot = await service.createSnapshot('user-1', session, {
        preview: false,
      });
      const ahead = Date.now() + 60 * MINUTES;
      const now = jest.spyOn(Date, 'now').mockReturnValue(ahead);
      try {
        await service.sweepWork();
      } finally {
        now.mockRestore();
      }

      await expect(fs.access(snapshot.dir)).resolves.toBeUndefined();
    });

    it('answers 404 for a folder it cannot find, and leaves the record', async () => {
      const { service, redis } = await oneChunkShare();
      const snapshot = await service.createSnapshot('user-1', session);
      redis.get.mockResolvedValue(JSON.stringify(snapshot));
      await fs.rm(snapshot.dir, { recursive: true });

      await expect(
        service.getSnapshot('user-1', snapshot.snapshotId),
      ).rejects.toThrow(NotFoundException);

      expect(redis.del).not.toHaveBeenCalled();
      await expect(fs.access(snapshot.dir)).rejects.toThrow();
    });

    it('a read holds while it runs; one left by a dead process soon does not', async () => {
      const { service, redis } = await oneChunkShare();
      const snapshot = await service.createSnapshot('user-1', session, {
        preview: false,
      });
      redis.get.mockResolvedValue(JSON.stringify(snapshot));
      const old = async (file: string) =>
        fs.utimes(file, ago(10 * MINUTES), ago(10 * MINUTES));
      fakeIntervals();
      try {
        const reading = await service.readSnapshot(
          'user-1',
          snapshot.snapshotId,
        );
        const [ref] = await refs(snapshot.dir);
        const file = path.join(snapshot.dir, ref);
        await old(file);
        jest.advanceTimersByTime(30_000);
        await freshened(file);
        await service.discardSnapshot(snapshot);
        await expect(refs(snapshot.dir)).resolves.toEqual([ref]);

        await reading.release();
        expect(jest.getTimerCount()).toBe(0);
        await expect(refs(snapshot.dir)).resolves.toEqual([]);

        // As a process killed mid-request leaves it
        await fs.writeFile(file, '');
        await old(file);
        await service.discardSnapshot(snapshot);
        await expect(fs.access(snapshot.dir)).rejects.toThrow();
      } finally {
        jest.useRealTimers();
      }
    });

    it('never removes the newest preview, however recently others were used', async () => {
      const { service, redis } = await oneChunkShare();
      const a = await service.createSnapshot('user-1', session);
      const b = await service.createSnapshot('user-1', session);
      // A clip holds `a` while `c` is made, so all three are there
      await fs.writeFile(path.join(a.dir, 'ref-job-1'), '');
      const c = await service.createSnapshot('user-1', session);
      await fs.rm(path.join(a.dir, 'ref-job-1'));
      await age(c.dir, 60_000);
      redis.get.mockResolvedValue(JSON.stringify(b));
      const reading = await service.readSnapshot('user-1', b.snapshotId);

      await reading.release();

      await expect(fs.access(headOf(c))).resolves.toBeUndefined();
      await expect(fs.access(headOf(b))).resolves.toBeUndefined();
      await expect(fs.access(headOf(a))).rejects.toThrow();
    });

    it("one run of a clip job ending does not let go of another run's files", async () => {
      const { service } = await oneChunkShare();
      const snapshot = await service.createSnapshot('user-1', session, {
        preview: false,
      });
      const data = { snapshotDir: snapshot.dir } as never;
      const jobId = await service.enqueueClip({
        snapshot,
        range: { startSeconds: 0, endSeconds: 1 },
        finalize: {} as never,
      });
      const first = await service.holdClipRun(data);
      const second = await service.holdClipRun(data);

      await first();
      await service.releaseClip(jobId, data);
      await expect(fs.access(snapshot.dir)).resolves.toBeUndefined();

      await second();
      await service.releaseClip(jobId, data);
      await expect(fs.access(snapshot.dir)).rejects.toThrow();
    });

    it('finishes a removal that failed, on a later sweep', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      db.egressSession.findMany.mockResolvedValue([{ id: 'session-1' }]);
      const first = await service.createSnapshot('user-1', session);
      await age(first.dir, 1000);
      await service.createSnapshot('user-1', session);
      const rm = jest
        .spyOn(fs, 'rm')
        .mockRejectedValueOnce(new Error('EBUSY: resource busy'));

      // The snapshot that pushes `first` out is still made
      await expect(
        service.createSnapshot('user-1', session),
      ).resolves.toBeDefined();
      rm.mockRestore();
      await expect(fs.access(first.dir)).resolves.toBeUndefined();

      await age(first.dir, 10 * 60 * 1000);
      await service.sweepWork();
      await expect(fs.access(first.dir)).rejects.toThrow();
    });

    it('getSnapshot marks the snapshot used', async () => {
      const { service, db, redis } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      await age(snapshot.dir, 10 * 60 * 1000);
      redis.get.mockResolvedValue(JSON.stringify(snapshot));
      await service.getSnapshot('user-1', snapshot.snapshotId);
      const used = (await fs.stat(path.join(snapshot.dir, '.used'))).mtimeMs;
      expect(Date.now() - used).toBeLessThan(5_000);
    });

    it('includes chunks the recorder reported that the consumer has not stored yet', async () => {
      const { service, db, redis } = snapshotSetup();
      for (const seq of [0, 1, 2]) {
        await fs.writeFile(path.join(dir, row(seq).filename), '');
      }
      await fs.writeFile(path.join(dir, 'c-000003.mkv.part'), '');
      frames.set('c-000003.mkv.part', [0, 5000]);
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const event = (seq: number, sessionId = 'session-1') => [
        'type',
        'chunk',
        'sessionId',
        sessionId,
        'recorder',
        'rec-a',
        'seq',
        String(seq),
        'file',
        row(seq).filename,
        'startSeconds',
        String(seq * 30),
        'durationSeconds',
        '30',
        'width',
        '1920',
        'height',
        '1080',
        'hasAudio',
        'true',
        'sync',
        'sr',
        'epochSync',
        'sr',
        'recovered',
        'false',
        'codec',
        'h264',
        'audioCodec',
        'aac',
      ];
      redis.xinfo.mockResolvedValue([
        [
          'name',
          'backend',
          'consumers',
          1,
          'pending',
          1,
          'last-delivered-id',
          '5-0',
        ],
      ]);
      // chunk 1: read by a replica that died before storing it
      redis.xpending.mockResolvedValue([['4-0', 'gone-1', 90000, 1]]);
      redis.xrange.mockImplementation((_key: string, start: string) =>
        Promise.resolve(
          start === '4-0'
            ? [['4-0', event(1)]]
            : start === '(5-0'
              ? [
                  // chunk 2: not delivered yet
                  ['6-0', event(2)],
                  ['7-0', event(9, 'other-session')],
                ]
              : [],
        ),
      );
      redis.get.mockImplementation((key: string) =>
        Promise.resolve(
          key === 'replay:rec:open:session-1'
            ? JSON.stringify({
                seq: 3,
                file: 'c-000003.mkv',
                startSeconds: 90,
                codec: 'h264',
                width: 1920,
                height: 1080,
                hasAudio: true,
                sync: 'sr',
                epochSync: 'sr',
              })
            : key === 'replay:rec:lease:session-1'
              ? 'rec-a'
              : null,
        ),
      );
      jest.mocked(ffmpegExec.probeVideo).mockResolvedValue({
        durationSeconds: 10,
        startSeconds: 0,
        width: 1920,
        height: 1080,
      });

      const snapshot = await service.createSnapshot('user-1', session);

      expect(snapshot.plan.entries.map((e) => e.seq)).toEqual([0, 1, 2, 3]);
      expect(snapshot.plan.segments).toBe(1);
      expect(snapshot.plan.durationSeconds).toBe(100);
    });

    it('withSnapshotLock gives up with a 429 after 10 s', async () => {
      const { service, redis } = setup();
      redis.set.mockResolvedValue(null);
      const make = jest.fn();
      jest.useFakeTimers();
      try {
        let refused: unknown;
        const waiting = service
          .withSnapshotLock('user-1', make)
          .catch((error: unknown) => (refused = error));
        await jest.advanceTimersByTimeAsync(9_900);
        expect(refused).toBeUndefined();
        await jest.advanceTimersByTimeAsync(200);
        await waiting;
        expect(refused).toBeInstanceOf(HttpException);
        expect(refused).toMatchObject({
          status: 429,
          message: expect.stringContaining('already being made') as string,
        });
        expect(make).not.toHaveBeenCalled();
      } finally {
        jest.useRealTimers();
      }
    });

    it('the snapshot lock is short, renewed while the build runs, and no longer', async () => {
      const { service, redis } = setup();
      jest.useFakeTimers();
      try {
        let done!: () => void;
        const making = service.withSnapshotLock(
          'user-1',
          () => new Promise<void>((resolve) => (done = resolve)),
        );
        await jest.advanceTimersByTimeAsync(25_000);
        const renewals = () =>
          redis.eval.mock.calls.filter((c) => String(c[0]).includes('PEXPIRE'))
            .length;
        expect(redis.set.mock.calls[0][3]).toBeLessThan(10_000);
        expect(renewals()).toBe(10);
        done();
        await making;
        await jest.advanceTimersByTimeAsync(25_000);
        expect(renewals()).toBe(10);
      } finally {
        jest.useRealTimers();
      }
    });

    it('withSnapshotLock waits for the other preview, then makes this one', async () => {
      const { service, redis } = setup();
      redis.set.mockResolvedValueOnce(null).mockResolvedValueOnce(null);
      const make = jest.fn().mockResolvedValue('made');

      await expect(service.withSnapshotLock('user-1', make)).resolves.toBe(
        'made',
      );

      expect(redis.set).toHaveBeenCalledTimes(3);
      expect(redis.set).toHaveBeenLastCalledWith(
        'replay:snapshot-lock:user-1',
        expect.any(String),
        'PX',
        expect.any(Number),
        'NX',
      );
      // released (only if still ours)
      expect(redis.eval).toHaveBeenCalledWith(
        expect.stringContaining('DEL'),
        1,
        'replay:snapshot-lock:user-1',
        redis.set.mock.calls.at(-1)[1],
      );
    });

    it("a queued clip's files outlive the session's directory (stop right after capture)", async () => {
      const { service, db, clipQueue } = snapshotSetup();
      for (const seq of [0, 1]) {
        await fs.writeFile(path.join(dir, row(seq).filename), '');
      }
      db.replayChunk.findMany.mockResolvedValue([row(1), row(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      const jobId = await service.enqueueClip({
        snapshot,
        range: { startSeconds: 0, endSeconds: 60 },
        finalize: {
          userId: 'user-1',
          sessionId: 'session-1',
          channelId: 'room-1',
          destination: 'channel',
          targetChannelId: 'ch-1',
          requestedDurationSeconds: 60,
          estimatedDurationSeconds: 60,
        },
      });

      // The share ends at once: the stop deletes the session's directory
      await fs.rm(dir, { recursive: true, force: true });
      db.egressSession.findMany.mockResolvedValue([]); // no longer active
      await age(snapshot.dir, 3 * 3600 * 1000);
      await service.sweepWork();

      const [jobName, jobData] = clipQueue.add.mock.calls[0];
      expect(jobName).toBe('clip');
      expect(jobData.copy.outputPath).toBe(
        path.join(root, '_replay-work', 'clips', `${jobId}.mp4`),
      );
      expect(jobData.finalize.snapshotDir).toBe(snapshot.dir);
      // every file the copy reads is still there
      const files = [
        ...jobData.copy.source.concat.matchAll(/^file '(.*)'$/gm),
      ].map((m: RegExpMatchArray) => m[1]);
      expect(files).toHaveLength(2);
      for (const file of files) {
        await expect(fs.access(file)).resolves.toBeUndefined();
      }

      // Once the finalize ran, the next sweep removes the snapshot
      await service.releaseClip(jobId, jobData.finalize);
      await service.sweepWork();
      await expect(fs.access(snapshot.dir)).rejects.toThrow();
      await expect(fs.access(snapshotsOf('session-1'))).rejects.toThrow();
    });

    it('sweepWork removes clip outputs nobody picked up after a day', async () => {
      const { service } = snapshotSetup();
      const clips = path.join(root, '_replay-work', 'clips');
      await fs.mkdir(clips, { recursive: true });
      await fs.writeFile(path.join(clips, 'old.mp4'), '');
      await fs.writeFile(path.join(clips, 'new.mp4'), '');
      const dayAgo = ago(25 * 3600 * 1000);
      await fs.utimes(path.join(clips, 'old.mp4'), dayAgo, dayAgo);
      await service.sweepWork();
      await expect(fs.readdir(clips)).resolves.toEqual(['new.mp4']);
    });

    it('releaseClip only touches the work directory', async () => {
      const { service } = snapshotSetup();
      const outside = path.join(dir, 'ref-job-1');
      await fs.writeFile(outside, '');
      await service.releaseClip('job-1', {
        snapshotDir: dir,
      } as any);
      await expect(fs.access(outside)).resolves.toBeUndefined();
    });

    it('is still warming up before any chunk is written', async () => {
      const { service, db } = snapshotSetup();
      db.replayChunk.findMany.mockResolvedValue([]);
      await expect(service.createSnapshot('user-1', session)).rejects.toThrow(
        BadRequestException,
      );
    });
  });

  it('bufferedSeconds counts the finished chunks and the open one', async () => {
    const { service, db } = setup();
    db.replayChunk.findMany.mockResolvedValue([
      { durationSeconds: 30, createdAt: new Date(Date.now() - 40_000) },
      { durationSeconds: 30, createdAt: new Date(Date.now() - 10_000) },
    ]);
    const buffered = await service.bufferedSeconds('session-1');
    expect(buffered.chunks).toBe(2);
    expect(buffered.seconds).toBeGreaterThanOrEqual(69.9);
    expect(buffered.seconds).toBeLessThan(71);
  });

  describe('clips', () => {
    const fixture: ReplaySnapshot = {
      snapshotId: 'snap-1',
      userId: 'user-1',
      sessionId: 'session-1',
      dir: '/segments/_replay-work/snapshots/session-1/snap-1',
      path: '/segments/_replay-work/snapshots/session-1/snap-1/no-single-file',
      createdAt: 0,
      plan: {
        entries: [],
        durationSeconds: 300,
        hasAudio: true,
        width: 1920,
        height: 1080,
        segments: 1,
        startSeconds: 0,
      },
      concat: 'ffconcat version 1.0\n',
      startWallMs: 1,
    };

    it("getSnapshot hides other people's snapshots", async () => {
      const { service, redis } = setup();
      redis.get.mockResolvedValue(JSON.stringify(fixture));
      // the fixture has no directory on disk
      jest.spyOn(fs, 'open').mockResolvedValueOnce({
        write: jest.fn(),
        close: jest.fn(),
      } as never);
      await expect(service.getSnapshot('user-1', 'snap-1')).resolves.toEqual(
        fixture,
      );
      await expect(service.getSnapshot('user-2', 'snap-1')).rejects.toThrow(
        NotFoundException,
      );
      redis.get.mockResolvedValue(null);
      await expect(service.getSnapshot('user-1', 'snap-1')).rejects.toThrow(
        NotFoundException,
      );
    });

    it('resolveRange clamps a custom range and takes presets from the end', () => {
      const { service } = setup();
      expect(
        service.resolveRange(fixture, { startSeconds: 250, endSeconds: 400 }),
      ).toEqual({ startSeconds: 250, endSeconds: 300 });
      expect(service.resolveRange(fixture, { durationMinutes: 1 })).toEqual({
        startSeconds: 240,
        endSeconds: 300,
      });
      expect(service.resolveRange(fixture, { durationMinutes: 10 })).toEqual({
        startSeconds: 0,
        endSeconds: 300,
      });
      expect(() =>
        service.resolveRange(fixture, { startSeconds: 300, endSeconds: 310 }),
      ).toThrow(BadRequestException);
      expect(() =>
        service.resolveRange(fixture, { startSeconds: 20, endSeconds: 10 }),
      ).toThrow(BadRequestException);
    });

    describe('a request that gives up waiting', () => {
      function waiting(service: ReplayPassthroughService, results: unknown[]) {
        jest.spyOn(service as any, 'eventsOf').mockResolvedValue({});
        const job = {
          waitUntilFinished: jest.fn(),
          isFailed: jest.fn().mockResolvedValue(false),
        };
        for (const r of results) {
          if (r instanceof Error)
            job.waitUntilFinished.mockRejectedValueOnce(r);
          else job.waitUntilFinished.mockResolvedValueOnce(r);
        }
        jest.spyOn(Job, 'fromId').mockResolvedValue(job as any);
        return job;
      }
      afterEach(() => jest.restoreAllMocks());

      it('cancels the clip when the finalize has not started', async () => {
        const { service, redis } = setup();
        waiting(service, [new Error('timed out')]);
        redis.set.mockResolvedValueOnce('OK');
        await expect(service.waitForClip('job-1', 10)).rejects.toThrow(
          ClipAbandonedError,
        );
        expect(redis.set).toHaveBeenCalledWith(
          'replay:clip-outcome:job-1',
          'abandoned',
          'EX',
          expect.any(Number),
          'NX',
        );
        // ...so the finalize, when it runs, discards it
        redis.set.mockResolvedValueOnce(null);
        redis.get.mockResolvedValueOnce('abandoned');
        await expect(service.claimClipOutcome('job-1')).resolves.toBe(false);
      });

      it('waits on when the finalize already has the clip', async () => {
        const { service, redis } = setup();
        const clip = { clipId: 'clip-1' };
        const job = waiting(service, [new Error('timed out'), clip]);
        redis.set.mockResolvedValueOnce(null); // the finalize claimed it
        await expect(service.waitForClip('job-1', 10)).resolves.toBe(clip);
        expect(job.waitUntilFinished).toHaveBeenCalledTimes(2);
      });

      it('passes a failed clip through', async () => {
        const { service, redis } = setup();
        const job = waiting(service, [new Error('could not be encoded')]);
        job.isFailed.mockResolvedValue(true);
        await expect(service.waitForClip('job-1', 10)).rejects.toThrow(
          'could not be encoded',
        );
        expect(redis.set).not.toHaveBeenCalled();
      });

      it('the finalize claims an outcome nobody gave up on', async () => {
        const { service, redis } = setup();
        redis.set.mockResolvedValueOnce('OK');
        await expect(service.claimClipOutcome('job-1')).resolves.toBe(true);
        // a second run of the same finalize (a stalled job) still owns it
        redis.set.mockResolvedValueOnce(null);
        redis.get.mockResolvedValueOnce('finalize');
        await expect(service.claimClipOutcome('job-1')).resolves.toBe(true);
      });
    });

    it('enqueueClip queues an H.264 clip as one replay-clip job (copy, then finalize)', async () => {
      const { service, clipQueue } = setup();
      const snapDir = await fs.mkdtemp(path.join(os.tmpdir(), 'snap-'));
      const snapshot: ReplaySnapshot = {
        ...fixture,
        dir: snapDir,
      };
      const finalize = {
        userId: 'user-1',
        sessionId: 'session-1',
        channelId: 'room-1',
        destination: 'library' as const,
        requestedDurationSeconds: 60,
        estimatedDurationSeconds: 60,
      };
      const jobId = await service.enqueueClip({
        snapshot,
        range: { startSeconds: 240, endSeconds: 300 },
        finalize,
      });
      expect(clipQueue.add).toHaveBeenCalledWith(
        'clip',
        {
          copy: {
            startSeconds: 240,
            endSeconds: 300,
            outputPath: `/segments/_replay-work/clips/${jobId}.mp4`,
            source: {
              concat: fixture.concat,
              entries: [],
              durationSeconds: 300,
              hasAudio: true,
              width: 1920,
              height: 1080,
            },
          },
          finalize: { ...finalize, snapshotDir: snapDir },
        },
        expect.objectContaining({ jobId, attempts: 1 }),
      );
      await expect(
        fs.access(path.join(snapDir, `ref-${jobId}`)),
      ).resolves.toBeUndefined();
      await fs.rm(snapDir, { recursive: true, force: true });
    });

    it('waitForClip finds a clip in the replay-clip queue', async () => {
      const { service } = setup();
      const job = { waitUntilFinished: jest.fn().mockResolvedValue('done') };
      jest.spyOn(Job, 'fromId').mockResolvedValueOnce(job as any);
      const events = jest
        .spyOn(service as any, 'eventsOf')
        .mockResolvedValue({});
      await expect(service.waitForClip('job-1', 10)).resolves.toBe('done');
      expect((events.mock.calls[0][0] as any).name).toBe('replay-clip');
      jest.restoreAllMocks();
    });
  });
});

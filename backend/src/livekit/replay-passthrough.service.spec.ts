import {
  BadRequestException,
  NotFoundException,
  ServiceUnavailableException,
} from '@nestjs/common';
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import {
  ReplayPassthroughService,
  ReplaySnapshot,
} from './replay-passthrough.service';
import * as ffmpegExec from './ffmpeg-exec';

jest.mock('./ffmpeg-exec');

function setup(env: Record<string, string> = {}) {
  const db = {
    egressSession: {
      create: jest.fn(),
      delete: jest.fn().mockResolvedValue(undefined),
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
    hkeys: jest.fn().mockResolvedValue([]),
    publish: jest.fn().mockResolvedValue(1),
    expire: jest.fn(),
  };
  const encodeQueue = { getWorkersCount: jest.fn().mockResolvedValue(1) };
  const finalizeQueue = { opts: {} };
  const flow = { add: jest.fn() };
  const config = {
    get: jest.fn(
      (key: string) =>
        ({
          REPLAY_RECORDING: 'passthrough',
          ...env,
        })[key],
    ),
  };
  const service = new ReplayPassthroughService(
    config as any,
    db as any,
    storage as any,
    redis as any,
    encodeQueue as any,
    finalizeQueue as any,
    flow as any,
  );
  return { service, db, storage, redis, encodeQueue, flow };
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
  recording: 'passthrough',
  status: 'active',
} as any;

/** A ReplayChunk row as the events consumer writes it. */
function row(seq: number, over: Record<string, unknown> = {}) {
  return {
    id: `chunk-${seq}`,
    sessionId: 'session-1',
    seq,
    filename: `c-${String(seq).padStart(6, '0')}.webm`,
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
  beforeEach(() => jest.clearAllMocks());

  it('reads the mode from the environment and refuses a bad value', () => {
    expect(setup().service.recordingMode).toBe('passthrough');
    expect(setup({ REPLAY_RECORDING: '' }).service.recordingMode).toBe(
      'composite',
    );
    expect(() => setup({ REPLAY_RECORDING: 'hls' })).toThrow(
      /REPLAY_RECORDING/,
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
        recording: 'passthrough',
        status: 'active',
      });
      expect(result.id).toBe(data.id);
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
    let dir: string;
    let ffmpeg: string[][];
    beforeEach(async () => {
      dir = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-snap-'));
      ffmpeg = [];
      jest.mocked(ffmpegExec.runFfmpeg).mockImplementation(async (args) => {
        ffmpeg.push(args);
        await fs.writeFile(args[args.length - 1], 'webm');
        return '';
      });
    });
    afterEach(() => fs.rm(dir, { recursive: true, force: true }));

    function snapshotSetup() {
      const t = setup();
      t.storage.resolveSegmentPath.mockReturnValue(dir);
      t.storage.ensureDirectory.mockImplementation((d: string) =>
        fs.mkdir(d, { recursive: true }).then(() => undefined),
      );
      return t;
    }

    it('stream-copies the finished chunks with a plain concat list', async () => {
      const { service, db, redis } = snapshotSetup();
      const rows = [row(0, { hasAudio: false }), row(1), row(3)];
      for (const r of rows) await fs.writeFile(path.join(dir, r.filename), '');
      db.replayChunk.findMany.mockResolvedValue([...rows].reverse());
      redis.get.mockImplementation((key: string) =>
        Promise.resolve(
          key === 'replay:rec:epoch:session-1'
            ? '1700000000000000000 sr'
            : null,
        ),
      );

      const snapshot = await service.createSnapshot('user-1', session);

      const snapDir = path.dirname(snapshot.path);
      // Chunk 0 has no audio: a copy with a silent track takes its place
      expect(ffmpeg[0]).toEqual(
        expect.arrayContaining([
          path.join(snapDir, rows[0].filename),
          'anullsrc=r=48000:cl=stereo',
          path.join(snapDir, 'silent-0.webm'),
        ]),
      );
      expect(snapshot.concat).toBe(
        [
          'ffconcat version 1.0',
          `file '${path.join(snapDir, 'silent-0.webm')}'`,
          'duration 30.000000',
          `file '${path.join(snapDir, rows[1].filename)}'`,
          'duration 30.000000',
          `file '${path.join(snapDir, rows[2].filename)}'`,
          'duration 30.000000',
          '',
        ].join('\n'),
      );
      // seq 2 is missing: chunk 3 starts a new segment
      expect(snapshot.plan.segments).toBe(2);
      expect(snapshot.plan.durationSeconds).toBe(90);
      expect(snapshot.startWallMs).toBe(1_700_000_000_000);
      expect(ffmpeg[1]).toEqual([
        '-v',
        'error',
        '-y',
        '-f',
        'concat',
        '-safe',
        '0',
        '-i',
        path.join(snapDir, 'plan.ffconcat'),
        '-map',
        '0:v:0',
        '-map',
        '0:a:0',
        '-c',
        'copy',
        '-f',
        'webm',
        snapshot.path,
      ]);
      await expect(
        fs.readFile(path.join(snapDir, 'plan.ffconcat'), 'utf8'),
      ).resolves.toBe(snapshot.concat);
      expect(redis.set).toHaveBeenCalledWith(
        'replay:snapshot:' + snapshot.snapshotId,
        JSON.stringify(snapshot),
        'EX',
        3600,
      );
    });

    it('adds what the recorder has written of the open chunk', async () => {
      const { service, db, redis } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      await fs.writeFile(path.join(dir, 'c-000001.webm.part'), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const open = {
        seq: 1,
        file: 'c-000001.webm',
        startSeconds: 30,
        width: 1920,
        height: 1080,
        hasAudio: true,
        sync: 'sr',
        epochSync: 'sr',
      };
      redis.get.mockImplementation((key: string) =>
        Promise.resolve(
          (
            {
              'replay:rec:open:session-1': JSON.stringify(open),
              'replay:rec:lease:session-1': 'rec-a',
            } as Record<string, string>
          )[key] ?? null,
        ),
      );
      jest.mocked(ffmpegExec.probeVideo).mockResolvedValue({
        durationSeconds: 12.5,
        startSeconds: 0,
        width: 1920,
        height: 1080,
      });

      const snapshot = await service.createSnapshot('user-1', session);

      const snapDir = path.dirname(snapshot.path);
      expect(ffmpeg[0]).toEqual(
        expect.arrayContaining([
          path.join(dir, 'c-000001.webm.part'),
          path.join(snapDir, 'open-c-000001.webm'),
        ]),
      );
      expect(snapshot.plan.durationSeconds).toBe(42.5);
      expect(snapshot.plan.segments).toBe(1);
      expect(snapshot.concat).toContain(
        `file '${path.join(snapDir, 'open-c-000001.webm')}'\nduration 12.500000`,
      );
    });

    it('reads the duration of a recovered chunk from its file and skips removed ones', async () => {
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
      jest.mocked(ffmpegExec.probeVideo).mockResolvedValue({
        durationSeconds: 27.25,
        startSeconds: 0,
        width: 1920,
        height: 1080,
      });

      const snapshot = await service.createSnapshot('user-1', session);

      expect(snapshot.plan.entries.map((e) => e.seq)).toEqual([1, 2]);
      expect(snapshot.plan.durationSeconds).toBe(57.25);
      expect(snapshot.plan.segments).toBe(2);
    });

    it("prunes earlier snapshots' previews, and their links once unused", async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);

      const first = await service.createSnapshot('user-1', session);
      const aged = await service.createSnapshot('user-1', session);
      const agedDir = path.dirname(aged.path);
      const longAgo = new Date(Date.now() - 3 * 3600 * 1000);
      await fs.utimes(path.join(agedDir, 'plan.ffconcat'), longAgo, longAgo);
      const latest = await service.createSnapshot('user-1', session);

      const firstDir = path.dirname(first.path);
      await expect(fs.access(first.path)).rejects.toThrow();
      await expect(
        fs.access(path.join(firstDir, row(0).filename)),
      ).resolves.toBeUndefined();
      await expect(fs.access(agedDir)).rejects.toThrow();
      await expect(fs.access(latest.path)).resolves.toBeUndefined();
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
    const snapshot: ReplaySnapshot = {
      snapshotId: 'snap-1',
      userId: 'user-1',
      sessionId: 'session-1',
      sessionDir: '/segments/seg-1',
      path: '/segments/seg-1/snapshots/snap-1/preview.webm',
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
      redis.get.mockResolvedValue(JSON.stringify(snapshot));
      await expect(service.getSnapshot('user-1', 'snap-1')).resolves.toEqual(
        snapshot,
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
        service.resolveRange(snapshot, { startSeconds: 250, endSeconds: 400 }),
      ).toEqual({ startSeconds: 250, endSeconds: 300 });
      expect(service.resolveRange(snapshot, { durationMinutes: 1 })).toEqual({
        startSeconds: 240,
        endSeconds: 300,
      });
      expect(service.resolveRange(snapshot, { durationMinutes: 10 })).toEqual({
        startSeconds: 0,
        endSeconds: 300,
      });
      expect(() =>
        service.resolveRange(snapshot, { startSeconds: 300, endSeconds: 310 }),
      ).toThrow(BadRequestException);
      expect(() =>
        service.resolveRange(snapshot, { startSeconds: 20, endSeconds: 10 }),
      ).toThrow(BadRequestException);
    });

    it('refuses clips while no worker is running', async () => {
      const { service, encodeQueue } = setup();
      encodeQueue.getWorkersCount.mockResolvedValue(0);
      await expect(service.assertWorkerRunning()).rejects.toThrow(
        ServiceUnavailableException,
      );
      encodeQueue.getWorkersCount.mockResolvedValue(2);
      await expect(service.assertWorkerRunning()).resolves.toBeUndefined();
    });

    it('enqueueClip adds a finalize with the encode as its child', async () => {
      const { service, flow } = setup();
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
      const tree = flow.add.mock.calls[0][0];
      expect(tree).toMatchObject({
        queueName: 'replay-clip-finalize',
        data: finalize,
        opts: { jobId },
      });
      expect(tree.children).toHaveLength(1);
      expect(tree.children[0]).toMatchObject({
        queueName: 'replay-clip-encode',
        data: {
          startSeconds: 240,
          endSeconds: 300,
          outputPath: `/segments/seg-1/clips/${jobId}.mp4`,
          source: {
            concat: snapshot.concat,
            durationSeconds: 300,
            hasAudio: true,
            width: 1920,
            height: 1080,
          },
        },
        opts: { ignoreDependencyOnFailure: true, attempts: 2 },
      });
    });
  });
});

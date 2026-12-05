import {
  BadRequestException,
  NotFoundException,
  ServiceUnavailableException,
} from '@nestjs/common';
import { EgressStatus } from 'livekit-server-sdk';
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import {
  ReplayPassthroughService,
  ReplaySnapshot,
  audioChunkFilename,
  chunkFilename,
} from './replay-passthrough.service';
import * as ffmpegExec from './ffmpeg-exec';

jest.mock('./ffmpeg-exec');

const NS = 1_700_000_000_000_000_000n;

function setup(env: Record<string, string> = {}) {
  const egress = {
    startTrackEgress: jest.fn(),
    listEgress: jest.fn(),
    stopEgress: jest.fn().mockResolvedValue(undefined),
  };
  const db = {
    egressSession: {
      create: jest.fn(),
      findUnique: jest.fn(),
      update: jest.fn(),
    },
    replayChunk: {
      create: jest.fn(),
      findFirst: jest.fn(),
      findMany: jest.fn().mockResolvedValue([]),
      findUnique: jest.fn(),
      update: jest.fn(),
      updateMany: jest.fn(),
    },
  };
  const storage = {
    resolveSegmentPath: jest.fn((p: string) => `/segments/${p}`),
    ensureDirectory: jest.fn().mockResolvedValue(undefined),
  };
  const redis = {
    set: jest.fn().mockResolvedValue('OK'),
    get: jest.fn(),
    eval: jest.fn().mockResolvedValue(1),
    exists: jest.fn().mockResolvedValue(0),
    expire: jest.fn(),
  };
  const rolloverQueue = { add: jest.fn() };
  const encodeQueue = { getWorkersCount: jest.fn().mockResolvedValue(1) };
  const finalizeQueue = { opts: {} };
  const flow = { add: jest.fn() };
  const config = {
    get: jest.fn(
      (key: string) =>
        ({
          REPLAY_RECORDING: 'passthrough',
          REPLAY_EGRESS_OUTPUT_PATH: '/out',
          ...env,
        })[key],
    ),
  };
  const service = new ReplayPassthroughService(
    egress as any,
    config as any,
    db as any,
    storage as any,
    redis as any,
    rolloverQueue as any,
    encodeQueue as any,
    finalizeQueue as any,
    flow as any,
  );
  return {
    service,
    egress,
    db,
    storage,
    redis,
    rolloverQueue,
    encodeQueue,
    flow,
  };
}

const active = (egressId: string, startedAt = NS) => ({
  egressId,
  status: EgressStatus.EGRESS_ACTIVE,
  startedAt,
});

const session = {
  id: 'session-1',
  egressId: 'egress-v0',
  userId: 'user-1',
  roomName: 'room-1',
  channelId: 'room-1',
  segmentPath: 'seg-1',
  recording: 'passthrough',
  status: 'active',
} as any;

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
    it('records audio and the first video chunk, then schedules a rollover', async () => {
      const { service, egress, db, rolloverQueue } = setup();
      egress.startTrackEgress
        .mockResolvedValueOnce({ egressId: 'egress-a' })
        .mockResolvedValueOnce({ egressId: 'egress-v0' });
      egress.listEgress.mockImplementation(({ egressId }) =>
        Promise.resolve([
          active(egressId, egressId === 'egress-a' ? NS - 5n : NS),
        ]),
      );
      db.egressSession.create.mockImplementation(({ data }) =>
        Promise.resolve({ id: 'session-1', ...data }),
      );

      const result = await service.start({
        userId: 'user-1',
        channelId: 'room-1',
        roomName: 'room-1',
        videoTrackId: 'TR_v',
        audioTrackId: 'TR_a',
      });

      const [, audioOut, audioTrack] = egress.startTrackEgress.mock.calls[0];
      expect(audioTrack).toBe('TR_a');
      expect(audioOut.filepath).toMatch(/^\/out\/[0-9a-f-]+\/a-000000\.ogg$/);
      const [, videoOut] = egress.startTrackEgress.mock.calls[1];
      expect(videoOut.filepath).toMatch(/\/v-000000\.webm$/);

      const data = db.egressSession.create.mock.calls[0][0].data;
      expect(data).toMatchObject({
        egressId: 'egress-v0',
        recording: 'passthrough',
        status: 'active',
      });
      expect(data.chunks.create).toEqual([
        expect.objectContaining({
          kind: 'video',
          seq: 0,
          egressId: 'egress-v0',
          startedAtNs: NS,
        }),
        expect.objectContaining({
          kind: 'audio',
          egressId: 'egress-a',
          startedAtNs: NS - 5n,
        }),
      ]);
      expect(result.egressId).toBe('egress-v0');
      expect(rolloverQueue.add).toHaveBeenCalledWith(
        'rollover',
        { sessionId: 'session-1', seq: 0 },
        expect.objectContaining({ delay: 30_000 }),
      );
    });

    it('retries a first video chunk that never records', async () => {
      const { service, egress, db, rolloverQueue } = setup();
      egress.startTrackEgress
        .mockResolvedValueOnce({ egressId: 'egress-v0' })
        .mockResolvedValueOnce({ egressId: 'egress-v1' });
      egress.listEgress.mockImplementation(({ egressId }) =>
        Promise.resolve([
          egressId === 'egress-v1'
            ? active('egress-v1')
            : { egressId, status: EgressStatus.EGRESS_ABORTED },
        ]),
      );
      db.egressSession.create.mockImplementation(({ data }) =>
        Promise.resolve({ id: 'session-1', ...data }),
      );

      await service.start({
        userId: 'user-1',
        channelId: 'room-1',
        roomName: 'room-1',
        videoTrackId: 'TR_v',
      });

      expect(egress.stopEgress).toHaveBeenCalledWith('egress-v0');
      expect(egress.startTrackEgress.mock.calls[1][1].filepath).toMatch(
        /\/v-000001\.webm$/,
      );
      const data = db.egressSession.create.mock.calls[0][0].data;
      expect(data.egressId).toBe('egress-v1');
      expect(data.chunks.create).toEqual([
        expect.objectContaining({ seq: 1, filename: chunkFilename(1) }),
      ]);
      expect(rolloverQueue.add).toHaveBeenCalledWith(
        'rollover',
        { sessionId: 'session-1', seq: 1 },
        expect.anything(),
      );
    });

    it('stops what started when the video does not record', async () => {
      const { service, egress, db } = setup();
      egress.startTrackEgress
        .mockResolvedValueOnce({ egressId: 'egress-a' })
        .mockResolvedValue({ egressId: 'egress-v0' });
      egress.listEgress.mockResolvedValue([
        { egressId: 'egress-v0', status: EgressStatus.EGRESS_FAILED },
      ]);

      await expect(
        service.start({
          userId: 'user-1',
          channelId: 'room-1',
          roomName: 'room-1',
          videoTrackId: 'TR_v',
          audioTrackId: 'TR_a',
        }),
      ).rejects.toThrow('video egress did not start');
      expect(egress.startTrackEgress).toHaveBeenCalledTimes(6); // audio + 5 video attempts
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-a');
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-v0');
      expect(db.egressSession.create).not.toHaveBeenCalled();
    });
  });

  describe('rollover', () => {
    const current = {
      id: 'chunk-0',
      kind: 'video',
      seq: 0,
      egressId: 'egress-v0',
      trackId: 'TR_v',
    };
    const currentAudio = {
      id: 'chunk-a0',
      kind: 'audio',
      seq: 0,
      egressId: 'egress-a0',
      trackId: 'TR_a',
    };
    /** findFirst answers by kind: the current video chunk, and the audio one (or none) */
    const chunks = (
      db: ReturnType<typeof setup>['db'],
      video: object,
      audio: object | null = null,
    ) =>
      db.replayChunk.findFirst.mockImplementation(
        ({ where }: { where: { kind: string } }) =>
          Promise.resolve(where.kind === 'audio' ? audio : video),
      );

    it('starts the next chunk, moves the anchor, then stops the old one', async () => {
      const { service, egress, db } = setup();
      db.egressSession.findUnique.mockResolvedValue(session);
      chunks(db, current);
      db.replayChunk.create.mockResolvedValue({ id: 'chunk-1' });
      egress.startTrackEgress.mockResolvedValue({ egressId: 'egress-v1' });
      egress.listEgress.mockImplementation(({ egressId }) =>
        Promise.resolve([
          egressId === 'egress-v1'
            ? active('egress-v1', NS + 30n)
            : { egressId, status: EgressStatus.EGRESS_COMPLETE },
        ]),
      );

      await expect(service.rollover('session-1', 0)).resolves.toBe('rolled');

      expect(egress.startTrackEgress.mock.calls[0][1].filepath).toBe(
        `/out/seg-1/${chunkFilename(1)}`,
      );
      expect(db.replayChunk.update).toHaveBeenCalledWith({
        where: { id: 'chunk-1' },
        data: { status: 'active', startedAtNs: NS + 30n },
      });
      const anchorOrder = db.egressSession.update.mock.invocationCallOrder[0];
      const stopOrder = egress.stopEgress.mock.invocationCallOrder[0];
      expect(db.egressSession.update).toHaveBeenCalledWith({
        where: { id: 'session-1' },
        data: { egressId: 'egress-v1' },
      });
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-v0');
      expect(anchorOrder).toBeLessThan(stopOrder);
      expect(db.replayChunk.update).toHaveBeenCalledWith({
        where: { id: 'chunk-0' },
        data: { status: 'complete', endedAt: expect.any(Date) },
      });
    });

    it('keeps the current chunk when the next one never records', async () => {
      const { service, egress, db } = setup();
      db.egressSession.findUnique.mockResolvedValue(session);
      chunks(db, current);
      db.replayChunk.create.mockResolvedValue({ id: 'chunk-1' });
      egress.startTrackEgress.mockResolvedValue({ egressId: 'egress-v1' });
      egress.listEgress.mockResolvedValue([
        { egressId: 'egress-v1', status: EgressStatus.EGRESS_ABORTED },
      ]);

      await expect(service.rollover('session-1', 0)).resolves.toBe('failed');
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-v1');
      expect(egress.stopEgress).not.toHaveBeenCalledWith('egress-v0');
      expect(db.egressSession.update).not.toHaveBeenCalled();
    });

    it('rolls the audio with the video, overlapping', async () => {
      const { service, egress, db } = setup();
      db.egressSession.findUnique.mockResolvedValue(session);
      chunks(db, current, currentAudio);
      db.replayChunk.create.mockImplementation(({ data }) =>
        Promise.resolve({ ...data, id: `row-${data.kind}` }),
      );
      egress.startTrackEgress.mockImplementation(
        (_room: string, output: { filepath: string }) =>
          Promise.resolve({
            egressId: output.filepath.endsWith('.ogg')
              ? 'egress-a1'
              : 'egress-v1',
          }),
      );
      egress.listEgress.mockImplementation(({ egressId }) =>
        Promise.resolve([
          egressId === 'egress-v1' || egressId === 'egress-a1'
            ? active(egressId, NS + 30n)
            : { egressId, status: EgressStatus.EGRESS_COMPLETE },
        ]),
      );

      await expect(service.rollover('session-1', 0)).resolves.toBe('rolled');

      expect(
        egress.startTrackEgress.mock.calls.map((c) => c[1].filepath),
      ).toEqual([
        `/out/seg-1/${chunkFilename(1)}`,
        `/out/seg-1/${audioChunkFilename(1)}`,
      ]);
      expect(db.replayChunk.create).toHaveBeenCalledWith({
        data: expect.objectContaining({
          kind: 'audio',
          seq: 1,
          trackId: 'TR_a',
        }),
      });
      expect(db.replayChunk.update).toHaveBeenCalledWith({
        where: { id: 'row-audio' },
        data: { status: 'active', startedAtNs: NS + 30n },
      });
      // Both old chunks stop only after both new ones record
      const lastStart = Math.max(
        ...egress.startTrackEgress.mock.invocationCallOrder,
      );
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-v0');
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-a0');
      for (const order of egress.stopEgress.mock.invocationCallOrder) {
        expect(order).toBeGreaterThan(lastStart);
      }
      expect(db.replayChunk.update).toHaveBeenCalledWith({
        where: { id: 'chunk-a0' },
        data: { status: 'complete', endedAt: expect.any(Date) },
      });
    });

    it('keeps the current audio chunk when only the new audio never records', async () => {
      const { service, egress, db } = setup();
      db.egressSession.findUnique.mockResolvedValue(session);
      chunks(db, current, currentAudio);
      db.replayChunk.create.mockImplementation(({ data }) =>
        Promise.resolve({ ...data, id: `row-${data.kind}` }),
      );
      egress.startTrackEgress.mockImplementation(
        (_room: string, output: { filepath: string }) =>
          Promise.resolve({
            egressId: output.filepath.endsWith('.ogg')
              ? 'egress-a1'
              : 'egress-v1',
          }),
      );
      egress.listEgress.mockImplementation(({ egressId }) =>
        Promise.resolve([
          egressId === 'egress-v1'
            ? active(egressId, NS + 30n)
            : egressId === 'egress-a1'
              ? { egressId, status: EgressStatus.EGRESS_ABORTED }
              : { egressId, status: EgressStatus.EGRESS_COMPLETE },
        ]),
      );

      await expect(service.rollover('session-1', 0)).resolves.toBe('rolled');
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-a1');
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-v0');
      expect(egress.stopEgress).not.toHaveBeenCalledWith('egress-a0');
      expect(db.replayChunk.update).toHaveBeenCalledWith({
        where: { id: 'row-audio' },
        data: { status: 'failed', endedAt: expect.any(Date) },
      });
    });

    it('stops the new audio too when the new video never records', async () => {
      const { service, egress, db } = setup();
      db.egressSession.findUnique.mockResolvedValue(session);
      chunks(db, current, currentAudio);
      db.replayChunk.create.mockImplementation(({ data }) =>
        Promise.resolve({ ...data, id: `row-${data.kind}` }),
      );
      egress.startTrackEgress.mockImplementation(
        (_room: string, output: { filepath: string }) =>
          Promise.resolve({
            egressId: output.filepath.endsWith('.ogg')
              ? 'egress-a1'
              : 'egress-v1',
          }),
      );
      egress.listEgress.mockImplementation(({ egressId }) =>
        Promise.resolve([
          egressId === 'egress-a1'
            ? active(egressId, NS + 30n)
            : { egressId, status: EgressStatus.EGRESS_ABORTED },
        ]),
      );

      await expect(service.rollover('session-1', 0)).resolves.toBe('failed');
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-v1');
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-a1');
      expect(egress.stopEgress).not.toHaveBeenCalledWith('egress-v0');
      expect(egress.stopEgress).not.toHaveBeenCalledWith('egress-a0');
    });

    it('is stale when another step already rolled, unless forced', async () => {
      const { service, db, egress } = setup();
      db.egressSession.findUnique.mockResolvedValue(session);
      chunks(db, { ...current, seq: 3 });
      await expect(service.rollover('session-1', 2)).resolves.toBe('stale');
      expect(egress.startTrackEgress).not.toHaveBeenCalled();
    });

    it('is busy while another rollover holds the lock', async () => {
      const { service, redis, db } = setup();
      redis.set.mockResolvedValue(null);
      await expect(service.rollover('session-1', 0)).resolves.toBe('busy');
      expect(db.egressSession.findUnique).not.toHaveBeenCalled();
    });

    it('stops leftover chunks of a session that has ended', async () => {
      const { service, db, egress } = setup();
      db.egressSession.findUnique.mockResolvedValue({
        ...session,
        status: 'stopped',
      });
      db.replayChunk.findMany.mockResolvedValue([
        { id: 'chunk-4', egressId: 'egress-v4' },
      ]);
      await expect(service.rollover('session-1', 4)).resolves.toBe('ended');
      expect(egress.stopEgress).toHaveBeenCalledWith('egress-v4');
    });
  });

  it('runScheduledRollover queues the next step for the current chunk', async () => {
    const { service, rolloverQueue } = setup();
    jest.spyOn(service, 'rollover').mockResolvedValue('rolled');
    const db = (service as any).databaseService;
    db.replayChunk.findFirst.mockResolvedValue({ seq: 5 });
    await service.runScheduledRollover({ sessionId: 'session-1', seq: 4 });
    expect(rolloverQueue.add).toHaveBeenCalledWith(
      'rollover',
      { sessionId: 'session-1', seq: 5 },
      expect.objectContaining({ delay: 30_000 }),
    );

    rolloverQueue.add.mockClear();
    jest.spyOn(service, 'rollover').mockResolvedValue('ended');
    await service.runScheduledRollover({ sessionId: 'session-1', seq: 5 });
    expect(rolloverQueue.add).not.toHaveBeenCalled();
  });

  it('anchorMoved compares the stored anchor with the one read before', async () => {
    const { service, db } = setup();
    db.egressSession.findUnique.mockResolvedValue({ egressId: 'egress-v1' });
    await expect(service.anchorMoved(session)).resolves.toBe(true);
    db.egressSession.findUnique.mockResolvedValue({ egressId: 'egress-v0' });
    await expect(service.anchorMoved(session)).resolves.toBe(false);
  });

  describe('createSnapshot', () => {
    let dir: string;
    beforeEach(async () => {
      dir = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-snap-'));
    });
    afterEach(() => fs.rm(dir, { recursive: true, force: true }));

    it('stream-copies the complete chunks and stores the plan', async () => {
      const { service, db, storage, redis } = setup();
      storage.resolveSegmentPath.mockReturnValue(dir);
      storage.ensureDirectory.mockImplementation((d: string) =>
        fs.mkdir(d, { recursive: true }),
      );
      jest.spyOn(service, 'rollover').mockResolvedValue('rolled');
      for (const name of [
        chunkFilename(0),
        chunkFilename(1),
        audioChunkFilename(0),
        audioChunkFilename(1),
      ]) {
        await fs.writeFile(path.join(dir, name), '');
      }
      db.egressSession.findUnique.mockResolvedValue(session);
      db.replayChunk.findMany.mockImplementation(
        ({ where }: { where: { kind: string } }) =>
          Promise.resolve(
            where.kind === 'audio'
              ? [
                  {
                    seq: 0,
                    egressId: 'EG_a0',
                    filename: audioChunkFilename(0),
                    startedAtNs: NS,
                  },
                  {
                    seq: 1,
                    egressId: 'EG_a1',
                    filename: audioChunkFilename(1),
                    startedAtNs: NS + 30_000_000_000n,
                  },
                ]
              : [
                  {
                    seq: 0,
                    egressId: 'EG_v0',
                    filename: chunkFilename(0),
                    startedAtNs: NS,
                  },
                  {
                    seq: 1,
                    egressId: 'EG_v1',
                    filename: chunkFilename(1),
                    startedAtNs: NS + 30_000_000_000n,
                  },
                ],
          ),
      );
      jest.mocked(ffmpegExec.probeVideo).mockResolvedValue({
        durationSeconds: 30.2,
        startSeconds: 0,
        width: 3440,
        height: 1440,
      });
      jest.mocked(ffmpegExec.runFfmpeg).mockResolvedValue('');
      // The same sound in both audio chunks: chunk 1's 0 is sample 21000 of
      // chunk 0's excerpt
      const sound = (from: number, n: number) =>
        Int16Array.from({ length: n }, (_, i) => {
          const k = from + i;
          let x = Math.imul(k ^ 0x9e3779b9, 0x85ebca6b);
          x = Math.imul(x ^ (x >>> 13), 0xc2b2ae35);
          return (((x ^ (x >>> 16)) >>> 0) % 2001) - 1000;
        });
      jest
        .mocked(ffmpegExec.decodePcm)
        .mockImplementation((file: string, from: number) =>
          Promise.resolve(from > 0 ? sound(0, 62400) : sound(21000, 14400)),
        );
      // Video chunk 1 starts on a keyframe that chunk 0 has at 29.9 s
      jest.mocked(ffmpegExec.probePackets).mockImplementation((file: string) =>
        Promise.resolve(
          file.endsWith(chunkFilename(0))
            ? [
                { ptsSeconds: 0, key: true, hash: 'k0' },
                { ptsSeconds: 29.9, key: true, hash: 'k1' },
                { ptsSeconds: 29.933, key: false, hash: 'p1' },
              ]
            : [
                { ptsSeconds: 0, key: true, hash: 'k1' },
                { ptsSeconds: 0.033, key: false, hash: 'p1' },
              ],
        ),
      );

      const snapshot = await service.createSnapshot('user-1', session);

      expect(snapshot.plan.concat).toContain('outpoint 29.900000');
      expect(snapshot.plan.durationSeconds).toBeCloseTo(60.1, 6);
      expect(snapshot.plan.audioOffsetSeconds).toBeCloseTo(-0.05, 6);
      // Audio chunk 1's start, found in chunk 0's samples (decoded from
      // 29.5 s: the wall-time estimate 30 s less the search margin)
      const own0 = path.join(dir, 'snapshots', snapshot.snapshotId);
      expect(ffmpegExec.decodePcm).toHaveBeenCalledWith(
        path.join(own0, audioChunkFilename(0)),
        29.5,
        expect.any(Number),
      );
      expect(snapshot.plan.audioParts).toEqual([
        {
          path: path.join(own0, audioChunkFilename(0)),
          inSeconds: 0,
          // spliced 0.1 s into the overlap, past the new stream's start
          outSeconds: expect.closeTo(29.5 + 21000 / 48000 + 0.1, 6),
        },
        {
          path: path.join(own0, audioChunkFilename(1)),
          inSeconds: expect.closeTo(0.1, 6),
          outSeconds: null,
        },
      ]);
      expect(snapshot).toMatchObject({ width: 3440, height: 1440 });
      const own = path.join(dir, 'snapshots', snapshot.snapshotId);
      expect(snapshot.path).toBe(path.join(own, 'preview.webm'));
      expect(snapshot.sessionDir).toBe(dir);
      const args = jest.mocked(ffmpegExec.runFfmpeg).mock.calls[0][0];
      expect(args).toContain('copy');
      // The plan reads the snapshot's own links, which outlive the segment
      // cleanup removing the chunks from the session directory.
      expect(snapshot.plan.concat).toContain(path.join(own, chunkFilename(0)));
      await fs.rm(path.join(dir, chunkFilename(0)));
      await expect(
        fs.access(path.join(own, chunkFilename(0))),
      ).resolves.toBeUndefined();
      await expect(
        fs.readFile(path.join(own, 'plan.ffconcat'), 'utf8'),
      ).resolves.toBe(snapshot.plan.concat);
      expect(redis.set).toHaveBeenCalledWith(
        `replay:snapshot:${snapshot.snapshotId}`,
        expect.any(String),
        'EX',
        3600,
      );
    });

    it("prunes earlier snapshots' previews, and their links once unused", async () => {
      const { service, db, storage } = setup();
      storage.resolveSegmentPath.mockReturnValue(dir);
      storage.ensureDirectory.mockImplementation((d: string) =>
        fs.mkdir(d, { recursive: true }),
      );
      jest.spyOn(service, 'rollover').mockResolvedValue('rolled');
      await fs.writeFile(path.join(dir, chunkFilename(0)), '');
      db.egressSession.findUnique.mockResolvedValue(session);
      db.replayChunk.findMany.mockResolvedValue([
        { seq: 0, filename: chunkFilename(0), startedAtNs: NS },
      ]);
      db.replayChunk.findFirst.mockResolvedValue(null);
      jest.mocked(ffmpegExec.probeVideo).mockResolvedValue({
        durationSeconds: 30,
        startSeconds: 0,
        width: 1920,
        height: 1080,
      });
      jest
        .mocked(ffmpegExec.runFfmpeg)
        .mockImplementation((args) =>
          fs.writeFile(args[args.length - 1], 'webm').then(() => ''),
        );

      const first = await service.createSnapshot('user-1', session);
      const aged = await service.createSnapshot('user-1', session);
      const agedDir = path.dirname(aged.path);
      const longAgo = new Date(Date.now() - 3 * 3600 * 1000);
      await fs.utimes(path.join(agedDir, 'plan.ffconcat'), longAgo, longAgo);
      const latest = await service.createSnapshot('user-1', session);

      const firstDir = path.dirname(first.path);
      await expect(fs.access(first.path)).rejects.toThrow();
      await expect(
        fs.access(path.join(firstDir, chunkFilename(0))),
      ).resolves.toBeUndefined();
      await expect(fs.access(agedDir)).rejects.toThrow();
      await expect(fs.access(latest.path)).resolves.toBeUndefined();
    });

    it('is still warming up before any chunk is complete', async () => {
      const { service, db } = setup();
      jest.spyOn(service, 'rollover').mockResolvedValue('failed');
      db.replayChunk.findMany.mockResolvedValue([]);
      await expect(service.createSnapshot('user-1', session)).rejects.toThrow(
        BadRequestException,
      );
    });
  });

  describe('clips', () => {
    const snapshot: ReplaySnapshot = {
      snapshotId: 'snap-1',
      userId: 'user-1',
      sessionId: 'session-1',
      sessionDir: '/segments/seg-1',
      path: '/segments/seg-1/snapshots/snap-1/preview.webm',
      plan: {
        concat: 'ffconcat version 1.0\n',
        durationSeconds: 300,
        startWallMs: 1,
        audioOffsetSeconds: 0.5,
        audioParts: [
          {
            path: '/segments/seg-1/a-000000.ogg',
            inSeconds: 0,
            outSeconds: null,
          },
        ],
      },
      width: 1920,
      height: 1080,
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
            concat: snapshot.plan.concat,
            audioOffsetSeconds: 0.5,
            width: 1920,
            height: 1080,
          },
        },
        opts: { ignoreDependencyOnFailure: true, attempts: 2 },
      });
    });
  });
});

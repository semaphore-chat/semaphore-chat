import { Prisma } from '@prisma/client';
import {
  ReplayRecorderEventsService,
  isConnectivityError,
} from './replay-recorder-events.service';

function setup(mode = 'passthrough') {
  const redis = {
    del: jest.fn().mockResolvedValue(1),
    incr: jest.fn().mockResolvedValue(1),
    expire: jest.fn().mockResolvedValue(1),
    set: jest.fn().mockResolvedValue('OK'),
    duplicate: jest.fn(),
  };
  const db = {
    egressSession: {
      findUnique: jest.fn().mockResolvedValue({
        id: 'session-1',
        status: 'active',
        recording: 'passthrough',
        videoCodec: 'vp8',
        userId: 'user-1',
        channelId: 'channel-1',
      }),
      findMany: jest.fn().mockResolvedValue([]),
      updateMany: jest.fn().mockResolvedValue({ count: 1 }),
    },
    replayChunk: { upsert: jest.fn().mockResolvedValue({}) },
  };
  const passthrough = {
    recordingMode: mode,
    unwant: jest.fn().mockResolvedValue(undefined),
    wantedSessions: jest.fn().mockResolvedValue([]),
    shareEnded: jest.fn().mockResolvedValue(false),
  };
  const replay = {
    endPassthroughSession: jest.fn().mockResolvedValue(undefined),
    notifySegmentsReady: jest.fn(),
  };
  const service = new ReplayRecorderEventsService(
    redis as any,
    db as any,
    passthrough as any,
    replay as any,
  );
  return { service, redis, db, passthrough, replay };
}

const chunkEvent = (over: Record<string, string> = {}) => ({
  type: 'chunk',
  sessionId: 'session-1',
  recorder: 'rec-a',
  seq: '4',
  file: 'c-000004.webm',
  startSeconds: '120.000000',
  durationSeconds: '30.033000',
  width: '3440',
  height: '1440',
  hasAudio: 'true',
  sync: 'sr',
  epochSync: 'sr',
  recovered: 'false',
  ...over,
});

describe('ReplayRecorderEventsService', () => {
  beforeEach(() => jest.clearAllMocks());

  describe('chunk', () => {
    it('stores the chunk, keyed by (session, seq), first report wins', async () => {
      const { service, db, redis } = setup();
      await service.handleEvent(chunkEvent());
      expect(db.replayChunk.upsert).toHaveBeenCalledWith({
        where: { sessionId_seq: { sessionId: 'session-1', seq: 4 } },
        create: {
          sessionId: 'session-1',
          seq: 4,
          filename: 'c-000004.webm',
          startSeconds: 120,
          durationSeconds: 30.033,
          width: 3440,
          height: 1440,
          hasAudio: true,
          sync: 'sr',
          epochSync: 'sr',
          recovered: false,
          recorder: 'rec-a',
          codec: 'vp8',
          audioCodec: 'opus',
          spsHash: null,
        },
        update: {},
      });
      // a chunk resets the failure count
      expect(redis.del).toHaveBeenCalledWith(
        'replay:recorder-failures:session-1',
      );
    });

    it("tells the session's user its buffer has segments as soon as a chunk lands", async () => {
      const { service, replay } = setup();
      await service.handleEvent(chunkEvent());

      expect(replay.notifySegmentsReady).toHaveBeenCalledWith(
        'session-1',
        'user-1',
        'channel-1',
      );
    });

    it('stores an H.264 chunk with its codecs and parameter-set hash', async () => {
      const { service, db } = setup();
      await service.handleEvent(
        chunkEvent({
          file: 'c-000004.mkv',
          codec: 'h264',
          audioCodec: 'aac',
          spsHash: '9f3c',
        }),
      );
      expect(db.replayChunk.upsert).toHaveBeenCalledWith(
        expect.objectContaining({
          create: expect.objectContaining({
            filename: 'c-000004.mkv',
            codec: 'h264',
            audioCodec: 'aac',
            spsHash: '9f3c',
          }),
        }),
      );
    });

    it("takes the share's codec from the first chunk when the start didn't know it", async () => {
      const { service, db } = setup();
      db.egressSession.findUnique.mockResolvedValue({
        id: 'session-1',
        status: 'active',
        recording: 'passthrough',
        videoCodec: null,
      });
      await service.handleEvent(
        chunkEvent({ file: 'c-000004.mkv', codec: 'h264', audioCodec: 'aac' }),
      );
      expect(db.egressSession.updateMany).toHaveBeenCalledWith({
        where: { id: 'session-1', videoCodec: null },
        data: { videoCodec: 'h264' },
      });
    });

    it('leaves a known codec alone', async () => {
      const { service, db } = setup();
      await service.handleEvent(chunkEvent());
      expect(db.egressSession.updateMany).not.toHaveBeenCalled();
    });

    it('is idempotent: the same event twice is the same upsert', async () => {
      const { service, db } = setup();
      await service.handleEvent(chunkEvent());
      await service.handleEvent(chunkEvent());
      expect(db.replayChunk.upsert.mock.calls[0]).toEqual(
        db.replayChunk.upsert.mock.calls[1],
      );
    });

    it('stores a recovered chunk without a duration', async () => {
      const { service, db } = setup();
      const event = chunkEvent({ recovered: 'true', sync: 'arrival' });
      delete (event as Record<string, string>).durationSeconds;
      await service.handleEvent(event);
      expect(db.replayChunk.upsert.mock.calls[0][0].create).toMatchObject({
        durationSeconds: null,
        recovered: true,
        sync: 'arrival',
        epochSync: 'sr',
      });
    });

    it('ignores malformed chunks and file names outside the session directory', async () => {
      const { service, db } = setup();
      const bads: Record<string, string>[] = [
        { file: '../other/c-000001.webm' },
        { file: 'c-000001.part' },
        { seq: 'x' },
        { durationSeconds: '0' },
        { startSeconds: 'NaN' },
      ];
      for (const bad of bads) {
        await service.handleEvent(chunkEvent(bad));
      }
      expect(db.replayChunk.upsert).not.toHaveBeenCalled();
    });

    it('ignores events of sessions that are over or not passthrough', async () => {
      const { service, db } = setup();
      db.egressSession.findUnique.mockResolvedValueOnce(null);
      await service.handleEvent(chunkEvent());
      db.egressSession.findUnique.mockResolvedValueOnce({
        id: 'session-1',
        status: 'stopped_by_user',
        recording: 'passthrough',
      });
      await service.handleEvent(chunkEvent());
      db.egressSession.findUnique.mockResolvedValueOnce({
        id: 'session-1',
        status: 'active',
        recording: 'composite',
      });
      await service.handleEvent(chunkEvent());
      expect(db.replayChunk.upsert).not.toHaveBeenCalled();
    });

    it('lets a database error through, so the entry is retried', async () => {
      const { service, db } = setup();
      db.replayChunk.upsert.mockRejectedValue(new Error('db down'));
      await expect(service.handleEvent(chunkEvent())).rejects.toThrow(
        'db down',
      );
    });
  });

  describe('ended', () => {
    it.each(['unpublished', 'left'])(
      'on %s removes the session from want and ends it',
      async (reason) => {
        const { service, passthrough, replay } = setup();
        await service.handleEvent({
          type: 'ended',
          sessionId: 'session-1',
          recorder: 'rec-a',
          reason,
        });
        expect(passthrough.unwant).toHaveBeenCalledWith('session-1');
        expect(replay.endPassthroughSession).toHaveBeenCalledWith(
          'session-1',
          'stopped',
        );
      },
    );

    it('on stopped does nothing (the backend asked for it)', async () => {
      const { service, passthrough, replay } = setup();
      await service.handleEvent({
        type: 'ended',
        sessionId: 'session-1',
        recorder: 'rec-a',
        reason: 'stopped',
      });
      expect(passthrough.unwant).not.toHaveBeenCalled();
      expect(replay.endPassthroughSession).not.toHaveBeenCalled();
    });
  });

  describe('failed', () => {
    const failed = {
      type: 'failed',
      sessionId: 'session-1',
      recorder: 'rec-a',
      error: 'track TR_v not found',
    };

    it('lets the recorder retry, then gives up after 3 in a row', async () => {
      const { service, redis, passthrough, replay } = setup();
      redis.incr.mockResolvedValueOnce(1).mockResolvedValueOnce(2);
      await service.handleEvent(failed);
      await service.handleEvent(failed);
      expect(replay.endPassthroughSession).not.toHaveBeenCalled();

      redis.incr.mockResolvedValueOnce(3);
      await service.handleEvent(failed);
      expect(passthrough.unwant).toHaveBeenCalledWith('session-1');
      expect(replay.endPassthroughSession).toHaveBeenCalledWith(
        'session-1',
        'failed',
        'track TR_v not found',
      );
    });
  });

  describe('stream entries', () => {
    function withReader(service: ReplayRecorderEventsService) {
      const reader = { xack: jest.fn().mockResolvedValue(1) };
      (service as any).reader = reader;
      return reader;
    }
    const fields = Object.entries({
      type: 'chunk',
      sessionId: 'session-1',
      recorder: 'rec-a',
      seq: '4',
      file: 'c-000004.webm',
      startSeconds: '120',
      durationSeconds: '30',
      width: '3440',
      height: '1440',
    }).flat();

    it('keeps an entry pending, without counting it, while the database is down', async () => {
      const { service, db } = setup();
      const reader = withReader(service);
      db.replayChunk.upsert.mockRejectedValue(
        new Prisma.PrismaClientKnownRequestError("Can't reach database", {
          code: 'P1001',
          clientVersion: 'x',
        }),
      );
      for (let i = 0; i < 10; i++) {
        await expect(
          (service as any).handleEntry('1-0', fields),
        ).rejects.toThrow("Can't reach database");
      }
      // never dropped: the loop backs off and retries it
      expect(reader.xack).not.toHaveBeenCalled();
    });

    it('drops an entry that keeps failing for good, after 5 tries', async () => {
      const { service, db } = setup();
      const reader = withReader(service);
      db.replayChunk.upsert.mockRejectedValue(
        new Prisma.PrismaClientKnownRequestError('Foreign key', {
          code: 'P2003',
          clientVersion: 'x',
        }),
      );
      for (let i = 0; i < 4; i++) {
        await (service as any).handleEntry('1-0', fields);
      }
      expect(reader.xack).not.toHaveBeenCalled();
      await (service as any).handleEntry('1-0', fields);
      expect(reader.xack).toHaveBeenCalledWith(
        'replay:rec:events',
        'backend',
        '1-0',
      );
    });

    it.each([
      [
        'a handler bug',
        new TypeError("Cannot read properties of undefined (reading 'seq')"),
      ],
      [
        'a Redis reply error',
        Object.assign(
          new Error('ERR value is not an integer or out of range'),
          { name: 'ReplyError' },
        ),
      ],
      ['anything unknown', new Error('something odd')],
    ])('drops a poison entry after 5 tries: %s', async (_what, error) => {
      const { service, db } = setup();
      const reader = withReader(service);
      db.replayChunk.upsert.mockRejectedValue(error);
      for (let i = 0; i < 4; i++) {
        // counted, not thrown: the consumer goes on with other entries
        await expect(
          (service as any).handleEntry('1-0', fields),
        ).resolves.toBeUndefined();
      }
      expect(reader.xack).not.toHaveBeenCalled();
      await (service as any).handleEntry('1-0', fields);
      expect(reader.xack).toHaveBeenCalledWith(
        'replay:rec:events',
        'backend',
        '1-0',
      );
    });

    it.each([
      [
        'Prisma P1001',
        new Prisma.PrismaClientKnownRequestError("Can't reach database", {
          code: 'P1001',
          clientVersion: 'x',
        }),
      ],
      [
        'Prisma pool timeout',
        new Prisma.PrismaClientKnownRequestError(
          'Timed out fetching a new connection',
          { code: 'P2024', clientVersion: 'x' },
        ),
      ],
      [
        'Prisma initialization',
        new Prisma.PrismaClientInitializationError(
          "Can't reach database server",
          'x',
        ),
      ],
      [
        'connection refused',
        Object.assign(new Error('connect ECONNREFUSED 10.0.0.1:6379'), {
          code: 'ECONNREFUSED',
        }),
      ],
      [
        'connection reset',
        Object.assign(new Error('read ECONNRESET'), { code: 'ECONNRESET' }),
      ],
      ['ioredis connection closed', new Error('Connection is closed.')],
      [
        'ioredis max retries',
        Object.assign(
          new Error('Reached the max retries per request limit (which is 20).'),
          { name: 'MaxRetriesPerRequestError' },
        ),
      ],
      [
        'a wrapped socket error',
        new Error('query failed', {
          cause: Object.assign(new Error('x'), { code: 'ECONNRESET' }),
        }),
      ],
    ])(
      'keeps an entry pending, never dropped, on a connectivity error: %s',
      async (_what, error) => {
        expect(isConnectivityError(error)).toBe(true);
        const { service, db } = setup();
        const reader = withReader(service);
        db.replayChunk.upsert.mockRejectedValue(error);
        for (let i = 0; i < 10; i++) {
          await expect(
            (service as any).handleEntry('1-0', fields),
          ).rejects.toThrow();
        }
        expect(reader.xack).not.toHaveBeenCalled();
      },
    );

    it('only known connectivity errors count as connectivity errors', () => {
      const known = (code: string) =>
        new Prisma.PrismaClientKnownRequestError('x', {
          code,
          clientVersion: 'x',
        });
      expect(isConnectivityError(known('P2003'))).toBe(false);
      expect(isConnectivityError(known('P2034'))).toBe(false);
      expect(isConnectivityError(new TypeError('x is undefined'))).toBe(false);
      expect(isConnectivityError(new Error('ERR wrong type'))).toBe(false);
      expect(isConnectivityError('a string')).toBe(false);
      expect(isConnectivityError(undefined)).toBe(false);
    });

    it('the pending pass reads each pending entry once, moving past failures', async () => {
      const { service, db } = setup();
      withReader(service);
      (service as any).running = true;
      db.replayChunk.upsert.mockRejectedValue(
        new Prisma.PrismaClientKnownRequestError('Foreign key', {
          code: 'P2003',
          clientVersion: 'x',
        }),
      );
      const reads: string[] = [];
      jest
        .spyOn(service as any, 'xreadgroup')
        .mockImplementation((from: unknown) => {
          reads.push(from as string);
          return Promise.resolve(
            from === '0'
              ? [
                  ['1-0', fields],
                  ['2-0', fields],
                ]
              : [],
          );
        });
      await (service as any).pendingPass();
      expect(reads).toEqual(['0', '2-0']);
    });
  });

  describe('composite recording', () => {
    it('neither reads the stream nor reconciles', async () => {
      const { service, redis, db } = setup('composite');
      service.onApplicationBootstrap();
      expect(redis.duplicate).not.toHaveBeenCalled();
      await service.reconcile();
      expect(redis.set).not.toHaveBeenCalled();
      expect(db.egressSession.findMany).not.toHaveBeenCalled();
    });
  });

  describe('reconcile', () => {
    it('runs on one replica a minute (a lock)', async () => {
      const { service, redis, db } = setup();
      redis.set.mockResolvedValueOnce(null); // another replica has it
      await service.reconcile();
      expect(db.egressSession.findMany).not.toHaveBeenCalled();
      expect(redis.set).toHaveBeenCalledWith(
        'replay:recorder-reconcile-lock',
        expect.any(String),
        'PX',
        expect.any(Number),
        'NX',
      );
    });

    it('drops want entries of sessions that are over', async () => {
      const { service, db, passthrough } = setup();
      passthrough.wantedSessions.mockResolvedValue(['session-1', 'gone']);
      db.egressSession.findMany.mockResolvedValue([
        { id: 'session-1', startedAt: new Date() },
      ]);
      await service.reconcile();
      expect(passthrough.unwant).toHaveBeenCalledTimes(1);
      expect(passthrough.unwant).toHaveBeenCalledWith('gone');
    });

    it('ends sessions whose share ended or that the recorder lost', async () => {
      const { service, db, passthrough, replay } = setup();
      const old = new Date(Date.now() - 120_000);
      passthrough.wantedSessions.mockResolvedValue(['ended', 'fine']);
      db.egressSession.findMany.mockResolvedValue([
        { id: 'ended', startedAt: old },
        { id: 'fine', startedAt: old },
        { id: 'lost', startedAt: old },
        // just created: may not be in want yet
        { id: 'new', startedAt: new Date() },
      ]);
      passthrough.shareEnded.mockImplementation((id: string) =>
        Promise.resolve(id === 'ended'),
      );
      await service.reconcile();
      expect(replay.endPassthroughSession.mock.calls).toEqual([
        ['ended', 'stopped'],
        ['lost', 'failed', 'The replay recorder lost this recording'],
      ]);
    });
  });
});

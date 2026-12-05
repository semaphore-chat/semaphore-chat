import { ReplayRecorderEventsService } from './replay-recorder-events.service';

function setup() {
  const redis = {
    del: jest.fn().mockResolvedValue(1),
    incr: jest.fn().mockResolvedValue(1),
    expire: jest.fn().mockResolvedValue(1),
  };
  const db = {
    egressSession: {
      findUnique: jest.fn().mockResolvedValue({
        id: 'session-1',
        status: 'active',
        recording: 'passthrough',
      }),
      findMany: jest.fn().mockResolvedValue([]),
    },
    replayChunk: { upsert: jest.fn().mockResolvedValue({}) },
  };
  const passthrough = {
    unwant: jest.fn().mockResolvedValue(undefined),
    wantedSessions: jest.fn().mockResolvedValue([]),
    shareEnded: jest.fn().mockResolvedValue(false),
  };
  const replay = {
    endPassthroughSession: jest.fn().mockResolvedValue(undefined),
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
        },
        update: {},
      });
      // a chunk resets the failure count
      expect(redis.del).toHaveBeenCalledWith(
        'replay:recorder-failures:session-1',
      );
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

  describe('reconcile', () => {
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

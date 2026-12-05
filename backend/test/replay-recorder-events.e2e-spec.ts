import { REDIS_CLIENT } from '@/redis/redis.constants';
import type Redis from 'ioredis';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

/**
 * The replay recorder's events reach the database through the backend's
 * consumer group on `replay:rec:events` (ReplayRecorderEventsService), with
 * real Redis: chunks become rows once each (a repeated report changes
 * nothing, a skipped sequence number is fine), entries are acknowledged, and
 * a share that ended removes the session from `want` and ends it.
 */
describe('Replay recorder events (e2e)', () => {
  let f: AuthzFixture<'owner'>;
  let channelId: string;
  const redis = () => f.app.get<Redis>(REDIS_CLIENT);

  /** Bounded poll on a condition the consumer loop makes true. */
  async function waitFor(check: () => Promise<boolean>): Promise<void> {
    for (let attempt = 0; attempt < 150; attempt++) {
      if (await check()) return;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error('condition not met within 15 s');
  }

  async function passthroughSession(): Promise<string> {
    const id = crypto.randomUUID();
    await f.db.egressSession.create({
      data: {
        id,
        egressId: `recorder-${id}`,
        userId: f.id.owner,
        roomName: channelId,
        channelId,
        segmentPath: id,
        recording: 'passthrough',
        status: 'active',
        startedAt: new Date(),
      },
    });
    return id;
  }

  const chunk = (sessionId: string, seq: number) => [
    'type',
    'chunk',
    'sessionId',
    sessionId,
    'recorder',
    'rec-e2e',
    'seq',
    String(seq),
    'file',
    `c-${String(seq).padStart(6, '0')}.webm`,
    'startSeconds',
    (seq * 10).toFixed(6),
    'durationSeconds',
    '10.000000',
    'width',
    '1280',
    'height',
    '720',
    'hasAudio',
    'true',
    'sync',
    'sr',
    'epochSync',
    'sr',
    'recovered',
    'false',
  ];

  const previousMode = process.env.REPLAY_RECORDING;

  beforeAll(async () => {
    // The consumer runs only with passthrough recording
    process.env.REPLAY_RECORDING = 'passthrough';
    f = await authzFixture('recorder-events', ['owner']);
    channelId = (await f.community()).generalChannel;
  });

  afterAll(async () => {
    await f.app.close();
    if (previousMode === undefined) delete process.env.REPLAY_RECORDING;
    else process.env.REPLAY_RECORDING = previousMode;
  });

  it('stores each chunk once, tolerates seq gaps, and acknowledges the entries', async () => {
    const sessionId = await passthroughSession();
    await redis().xadd('replay:rec:events', '*', ...chunk(sessionId, 0));
    await redis().xadd('replay:rec:events', '*', ...chunk(sessionId, 0));
    await redis().xadd('replay:rec:events', '*', ...chunk(sessionId, 2));

    await waitFor(
      async () =>
        (await f.db.replayChunk.count({ where: { sessionId } })) === 2,
    );
    const rows = await f.db.replayChunk.findMany({
      where: { sessionId },
      orderBy: { seq: 'asc' },
    });
    expect(
      rows.map((r) => [r.seq, r.filename, r.startSeconds, r.durationSeconds]),
    ).toEqual([
      [0, 'c-000000.webm', 0, 10],
      [2, 'c-000002.webm', 20, 10],
    ]);
    await waitFor(async () => {
      const [pending] = (await redis().xpending(
        'replay:rec:events',
        'backend',
      )) as [number, ...unknown[]];
      return pending === 0;
    });
  });

  it('ends the session and drops it from want when the share ends', async () => {
    const sessionId = await passthroughSession();
    await redis().hset('replay:rec:want', sessionId, '{}');
    await redis().xadd(
      'replay:rec:events',
      '*',
      'type',
      'ended',
      'sessionId',
      sessionId,
      'recorder',
      'rec-e2e',
      'reason',
      'unpublished',
    );

    await waitFor(async () => {
      const row = await f.db.egressSession.findUnique({
        where: { id: sessionId },
      });
      return row?.status === 'stopped';
    });
    expect(await redis().hexists('replay:rec:want', sessionId)).toBe(0);
  });
});

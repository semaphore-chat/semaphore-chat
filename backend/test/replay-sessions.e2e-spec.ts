/**
 * Replay sessions against a real database and Redis: two starts at once leave
 * one recording, and a session's chunk rows go when it ends.
 */
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import { LivekitReplayService } from '@/livekit/livekit-replay.service';
import { ReplaySegmentsService } from '@/livekit/replay-segments.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import type Redis from 'ioredis';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

describe('Replay sessions (e2e)', () => {
  let f: AuthzFixture<'owner'>;
  let channelId: string;
  let root: string;
  const savedRoot = process.env.REPLAY_SEGMENTS_PATH;
  const redis = () => f.app.get<Redis>(REDIS_CLIENT);
  const replay = () => f.app.get(LivekitReplayService);

  const start = () =>
    replay().startReplayBuffer({
      userId: f.id.owner,
      channelId,
      videoTrackId: 'TR_v',
    });

  const addChunk = (sessionId: string) =>
    f.db.replayChunk.create({
      data: {
        sessionId,
        seq: 0,
        filename: 'c-000000.mkv',
        startSeconds: 0,
        durationSeconds: 30,
        width: 320,
        height: 180,
        hasAudio: false,
        sync: 'sr',
        epochSync: 'sr',
      },
    });

  beforeAll(async () => {
    // The default is a path only our containers have
    root = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-sessions-'));
    process.env.REPLAY_SEGMENTS_PATH = root;
    f = await authzFixture('replay-sessions', ['owner']);
    channelId = (await f.community()).generalChannel;
    // No LiveKit here: the caller has the track they ask for
    jest
      .spyOn(
        replay() as unknown as {
          findOwnTracksParticipant: () => Promise<{ tracks: never[] }>;
        },
        'findOwnTracksParticipant',
      )
      .mockResolvedValue({ tracks: [] });
  });

  beforeEach(async () => {
    // A recorder with room
    await redis().set(
      'replay:rec:node:e2e',
      JSON.stringify({ active: 0, capacity: 8 }),
      'EX',
      60,
    );
  });

  afterAll(async () => {
    jest.restoreAllMocks();
    await redis().del('replay:rec:node:e2e', 'replay:rec:want');
    await f.app.close();
    await fs.rm(root, { recursive: true, force: true });
    if (savedRoot === undefined) delete process.env.REPLAY_SEGMENTS_PATH;
    else process.env.REPLAY_SEGMENTS_PATH = savedRoot;
  });

  it('two starts at once leave one active session', async () => {
    await Promise.all([start(), start()]);

    await expect(
      f.db.egressSession.count({
        where: { userId: f.id.owner, status: 'active' },
      }),
    ).resolves.toBe(1);
  });

  it("deletes a session's chunk rows when it ends, and ones left behind", async () => {
    const { sessionId } = await start();
    await addChunk(sessionId);

    await replay().endPassthroughSession(sessionId, 'stopped');

    await expect(
      f.db.replayChunk.count({ where: { sessionId } }),
    ).resolves.toBe(0);

    await addChunk(sessionId);
    await f.app.get(ReplaySegmentsService).trimActiveSessions();
    await expect(
      f.db.replayChunk.count({ where: { sessionId } }),
    ).resolves.toBe(0);
  });
});

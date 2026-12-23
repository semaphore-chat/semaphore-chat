import { ServerEvents } from '@semaphore-chat/shared';
import type Redis from 'ioredis';
import { PresenceService } from '@/presence/presence.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { WebsocketService } from '@/websocket/websocket.service';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

/** A user whose presence expired (their backend died) is announced offline. */
describe('Expired presence (e2e)', () => {
  const names = ['owner', 'alice'] as const;
  let f: AuthzFixture<(typeof names)[number]>;

  beforeAll(async () => {
    f = await authzFixture('presenceexpiry', names);
    const c = await f.community();
    await f.join(c.id, 'alice');
  });

  afterAll(async () => {
    await f.app.close();
  });

  it('announces offline once with two replicas cleaning up', async () => {
    const presence = f.app.get(PresenceService);
    const redis = f.app.get<Redis>(REDIS_CLIENT);
    const send = jest.spyOn(f.app.get(WebsocketService), 'sendToRooms');
    await presence.addConnection(f.id.alice, 'socket-1');
    await redis.del(`presence:user:${f.id.alice}`);

    await Promise.all([presence.cleanupExpired(), presence.cleanupExpired()]);

    const offline = send.mock.calls.filter(
      ([, event, payload]) =>
        event === ServerEvents.USER_OFFLINE &&
        (payload as { userId: string }).userId === f.id.alice,
    );
    expect(offline).toHaveLength(1);
    expect(await presence.getOnlineUsers()).not.toContain(f.id.alice);
  });
});

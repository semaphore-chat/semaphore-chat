import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ServerEvents } from '@semaphore-chat/shared';
import { FriendRequestNotifyService } from './friend-request-notify.service';
import { DatabaseService } from '@/database/database.service';
import { PresenceService } from '@/presence/presence.service';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { WebsocketService } from '@/websocket/websocket.service';
import {
  createMockDatabase,
  expectNoSensitiveUserFields,
  UserNotificationSettingsFactory,
} from '@/test-utils';

/** The Redis commands the service uses; TTLs are recorded, not enforced. */
class FakeRedis {
  strings = new Map<string, string>();
  ttls = new Map<string, number>();

  set(key: string, value: string, ...args: (string | number)[]) {
    if (args.includes('NX') && this.strings.has(key)) return null;
    this.strings.set(key, value);
    const ex = args.indexOf('EX');
    if (ex !== -1) this.ttls.set(key, Number(args[ex + 1]));
    return 'OK';
  }
  get(key: string) {
    return this.strings.get(key) ?? null;
  }
  del(key: string) {
    return this.strings.delete(key) ? 1 : 0;
  }
  incr(key: string) {
    const next = Number(this.strings.get(key) ?? '0') + 1;
    this.strings.set(key, String(next));
    return next;
  }
  multi() {
    const ops: Array<() => unknown> = [];
    const chain = {
      set: (key: string, value: string, ...args: (string | number)[]) => {
        ops.push(() => this.set(key, value, ...args));
        return chain;
      },
      get: (key: string) => {
        ops.push(() => this.get(key));
        return chain;
      },
      del: (key: string) => {
        ops.push(() => this.del(key));
        return chain;
      },
      incr: (key: string) => {
        ops.push(() => this.incr(key));
        return chain;
      },
      exec: () =>
        Promise.resolve(ops.map((op) => [null, op()] as [null, unknown])),
    };
    return chain;
  }
}

describe('FriendRequestNotifyService', () => {
  let service: FriendRequestNotifyService;
  let redis: FakeRedis;
  let db: ReturnType<typeof createMockDatabase>;
  let push: Mocked<PushNotificationsService>;
  let websocket: Mocked<WebsocketService>;
  let presence: Mocked<PresenceService>;

  const event = (overrides: Record<string, string> = {}) => ({
    friendshipId: 'f-1',
    userAId: 'alice',
    userBId: 'bob',
    actorId: 'alice',
    ...overrides,
  });
  const createdAt = new Date('2026-12-22T10:00:00.000Z');
  const sender = {
    id: 'alice',
    username: 'alice',
    displayName: 'Alice',
    avatarUrl: 'file-1',
  };
  const pending = (userA: Record<string, unknown> = sender) => ({
    status: 'PENDING',
    createdAt,
    userA,
  });

  const pushes = (type: string) =>
    push.sendToUser.mock.calls.filter(
      ([, payload]) => payload.data?.type === type,
    );
  const alerts = () => websocket.sendToRoom.mock.calls;

  beforeEach(async () => {
    redis = new FakeRedis();
    db = createMockDatabase();

    const { unit, unitRef } = await TestBed.solitary(FriendRequestNotifyService)
      .mock(REDIS_CLIENT)
      .final(redis)
      .mock(DatabaseService)
      .final(db)
      .compile();
    service = unit;
    push = unitRef.get(PushNotificationsService);
    websocket = unitRef.get(WebsocketService);
    presence = unitRef.get(PresenceService);

    push.isEnabled.mockReturnValue(true);
    push.sendToUser.mockResolvedValue({ sent: 1, failed: 0 });
    presence.isActive.mockResolvedValue(false);
    db.userNotificationSettings.findUnique.mockResolvedValue(null);
    db.friendship.findUnique.mockResolvedValue(pending());
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('alerts the receiver and pushes, with no settings row counting as on', async () => {
    await service.onRequestSent(event());

    expect(alerts()).toEqual([
      [
        'user:bob',
        ServerEvents.FRIEND_REQUEST_NOTIFY,
        {
          friendshipId: 'f-1',
          sender,
          sentAt: createdAt.toISOString(),
        },
      ],
    ]);
    expect(push.sendToUser.mock.calls).toEqual([
      [
        'bob',
        {
          title: 'Alice',
          body: 'Sent you a friend request',
          tag: 'friend-request:f-1',
          data: {
            type: 'FRIEND_REQUEST',
            v: 1,
            friendshipId: 'f-1',
            senderId: 'alice',
            senderName: 'Alice',
            senderAvatarFileId: 'file-1',
            sentAt: createdAt.getTime(),
          },
        },
        { urgency: 'normal', ttlSeconds: 86_400 },
      ],
    ]);
    expect(redis.ttls.get('friendreq:notified:alice:bob')).toBe(86_400);
    expect(redis.ttls.get('friendreq:sender:alice')).toBe(3600);
    // The record outlives the push: a delivered alert stays on the phone
    expect(redis.ttls.get('friendreq:pushed:f-1')).toBe(30 * 86_400);
  });

  it('sends no sensitive fields and strips bidi controls from names', async () => {
    db.friendship.findUnique.mockResolvedValue(
      pending({
        id: 'alice',
        username: 'al\u202Eice',
        displayName: 'Ali\u2066ce',
        avatarUrl: null,
        role: 'USER',
      }),
    );

    await service.onRequestSent(event());

    const payload = alerts()[0][2] as { sender: object };
    expectNoSensitiveUserFields(payload.sender);
    expect(payload.sender).toEqual({
      id: 'alice',
      username: 'alice',
      displayName: 'Alice',
      avatarUrl: null,
    });
    const [[, pushed]] = pushes('FRIEND_REQUEST');
    expect(pushed.title).toBe('Alice');
    expect(pushed.data).not.toHaveProperty('senderAvatarFileId');
  });

  it('does nothing when the receiver switched friend request alerts off', async () => {
    db.userNotificationSettings.findUnique.mockResolvedValue(
      UserNotificationSettingsFactory.build({
        friendRequestNotifications: false,
      }),
    );

    await service.onRequestSent(event());

    expect(alerts()).toHaveLength(0);
    expect(push.sendToUser).not.toHaveBeenCalled();
    // Nothing is used up: turning it on later alerts normally
    expect(redis.strings.size).toBe(0);
  });

  it('alerts once per sender and receiver within the cooldown', async () => {
    await service.onRequestSent(event());
    await service.onRequestSent(event({ friendshipId: 'f-2' }));

    expect(alerts()).toHaveLength(1);
    expect(pushes('FRIEND_REQUEST')).toHaveLength(1);
  });

  it('stops alerting after ten requests from one sender in an hour', async () => {
    for (let i = 1; i <= 11; i++) {
      await service.onRequestSent(
        event({ friendshipId: `f-${i}`, userBId: `user-${i}` }),
      );
    }

    expect(alerts()).toHaveLength(10);
    expect(pushes('FRIEND_REQUEST')).toHaveLength(10);
    // Over the cap, the pair's cooldown is used up all the same
    expect(redis.strings.has('friendreq:notified:alice:user-11')).toBe(true);
  });

  it.each([null, { status: 'ACCEPTED', createdAt, userA: sender }])(
    'does nothing when the request is no longer pending (%j)',
    async (row) => {
      db.friendship.findUnique.mockResolvedValue(row);

      await service.onRequestSent(event());

      expect(alerts()).toHaveLength(0);
      expect(push.sendToUser).not.toHaveBeenCalled();
    },
  );

  it('still sends the event under Do Not Disturb, but no push', async () => {
    db.userNotificationSettings.findUnique.mockResolvedValue(
      UserNotificationSettingsFactory.build({ doNotDisturb: true }),
    );

    await service.onRequestSent(event());

    expect(alerts()).toHaveLength(1);
    expect(push.sendToUser).not.toHaveBeenCalled();
    expect(redis.strings.has('friendreq:pushed:f-1')).toBe(false);
  });

  it('sends an active user the event but no push', async () => {
    presence.isActive.mockResolvedValue(true);

    await service.onRequestSent(event());

    expect(alerts()).toHaveLength(1);
    expect(push.sendToUser).not.toHaveBeenCalled();
  });

  it('sends the event only when push is not configured', async () => {
    push.isEnabled.mockReturnValue(false);

    await service.onRequestSent(event());
    await service.onRequestEnded(event());

    expect(alerts()).toHaveLength(1);
    expect(push.sendToUser).not.toHaveBeenCalled();
  });

  it('does not throw when Redis fails', async () => {
    jest.spyOn(redis, 'set').mockImplementation(() => {
      throw new Error('redis down');
    });

    await expect(service.onRequestSent(event())).resolves.toBeUndefined();
    expect(alerts()).toHaveLength(0);
    expect(push.sendToUser).not.toHaveBeenCalled();
  });

  it('does not throw when Redis fails on an ended request', async () => {
    jest.spyOn(redis, 'multi').mockImplementation(() => {
      throw new Error('redis down');
    });

    await expect(service.onRequestEnded(event())).resolves.toBeUndefined();
    expect(push.sendToUser).not.toHaveBeenCalled();
  });

  it('withdraws a pushed alert once, on Android only', async () => {
    await service.onRequestSent(event());
    // The actor is the receiver; the withdrawal goes to userB either way
    await service.onRequestEnded(event({ actorId: 'bob' }));
    await service.onRequestEnded(event({ actorId: 'bob' }));

    expect(pushes('FRIEND_REQUEST_WITHDRAWN')).toEqual([
      [
        'bob',
        {
          title: '',
          body: '',
          tag: 'friend-request:f-1',
          data: {
            type: 'FRIEND_REQUEST_WITHDRAWN',
            v: 1,
            friendshipId: 'f-1',
          },
        },
        {
          urgency: 'normal',
          ttlSeconds: 86_400,
          userAgentPrefix: 'Semaphore-Android/',
        },
      ],
    ]);
  });

  it('withdraws nothing for a request that was never pushed', async () => {
    await service.onRequestEnded(event());

    expect(push.sendToUser).not.toHaveBeenCalled();
  });

  it('withdraws a request cancelled while the alert was being sent', async () => {
    db.friendship.findUnique
      .mockResolvedValueOnce(pending())
      .mockResolvedValueOnce(null);
    // The cancel's own handler runs while the alert push is still in flight
    push.sendToUser.mockImplementationOnce(async () => {
      await service.onRequestEnded(event());
      return { sent: 1, failed: 0 };
    });

    await service.onRequestSent(event());

    // Its withdrawal may overtake the alert, so one follows the alert too
    expect(pushes('FRIEND_REQUEST_WITHDRAWN')).toHaveLength(2);
    expect(push.sendToUser.mock.calls.at(-1)?.[1].data?.type).toBe(
      'FRIEND_REQUEST_WITHDRAWN',
    );
    expect(redis.strings.has('friendreq:pushed:f-1')).toBe(false);
  });

  it.each([null, '', '\u202E\u2066'])(
    'names the sender by username when the display name is %j',
    async (displayName) => {
      db.friendship.findUnique.mockResolvedValue(
        pending({ ...sender, displayName }),
      );

      await service.onRequestSent(event());

      const payload = alerts()[0][2] as { sender: { displayName: unknown } };
      expect(payload.sender.displayName).toBeNull();
      const [[, pushed]] = pushes('FRIEND_REQUEST');
      expect(pushed.title).toBe('alice');
      expect(pushed.data).toMatchObject({ senderName: 'alice' });
    },
  );

  describe('a withdrawal that fails', () => {
    beforeEach(async () => {
      await service.onRequestSent(event());
    });

    it.each([
      ['a device refuses it', () => Promise.resolve({ sent: 0, failed: 1 })],
      ['sending throws', () => Promise.reject(new Error('db down'))],
    ])('is retried once when %s', async (_, failure) => {
      push.sendToUser.mockImplementationOnce(failure);

      await service.onRequestEnded(event());

      expect(pushes('FRIEND_REQUEST_WITHDRAWN')).toHaveLength(2);
    });

    it('is not retried a second time, and does not throw', async () => {
      push.sendToUser.mockRejectedValue(new Error('db down'));

      await expect(service.onRequestEnded(event())).resolves.toBeUndefined();

      expect(pushes('FRIEND_REQUEST_WITHDRAWN')).toHaveLength(2);
    });
  });
});

import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { DmCallPushService } from './dm-call-push.service';
import { DatabaseService } from '@/database/database.service';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { createMockDatabase } from '@/test-utils';
import type { DmCallStartedEvent } from '@/common/events/dm-call.events';

/**
 * A small in-memory Redis: the commands DmCallPushService uses, with MULTI
 * running its queued commands in order. TTLs are recorded, not enforced.
 */
class FakeRedis {
  strings = new Map<string, string>();
  sets = new Map<string, Set<string>>();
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
  del(...keys: string[]) {
    let n = 0;
    for (const key of keys) {
      if (this.strings.delete(key)) n++;
      if (this.sets.delete(key)) n++;
    }
    return n;
  }
  incr(key: string) {
    const next = Number(this.strings.get(key) ?? '0') + 1;
    this.strings.set(key, String(next));
    return next;
  }
  expire(key: string, seconds: number) {
    this.ttls.set(key, seconds);
    return 1;
  }
  ttl(key: string) {
    if (!this.strings.has(key) && !this.sets.has(key)) return -2;
    return this.ttls.get(key) ?? -1;
  }
  sadd(key: string, ...members: string[]) {
    const set = this.sets.get(key) ?? new Set<string>();
    const before = set.size;
    members.forEach((m) => set.add(m));
    this.sets.set(key, set);
    return set.size - before;
  }
  srem(key: string, member: string) {
    return this.sets.get(key)?.delete(member) ? 1 : 0;
  }
  smembers(key: string) {
    return [...(this.sets.get(key) ?? [])];
  }
  multi() {
    const ops: Array<() => unknown> = [];
    const chain: Record<string, unknown> = {};
    for (const name of [
      'set',
      'get',
      'del',
      'incr',
      'expire',
      'ttl',
      'sadd',
      'srem',
      'smembers',
    ] as const) {
      chain[name] = (...args: unknown[]) => {
        ops.push(() =>
          (this[name] as (...a: unknown[]) => unknown).apply(this, args),
        );
        return chain;
      };
    }
    chain.exec = () =>
      Promise.resolve(ops.map((op) => [null, op()] as [null, unknown]));
    return chain;
  }
}

describe('DmCallPushService', () => {
  let service: DmCallPushService;
  let redis: FakeRedis;
  let db: ReturnType<typeof createMockDatabase>;
  let push: Mocked<PushNotificationsService>;

  const dmGroupId = 'dm-1';
  const starter = { id: 'alice', username: 'alice', displayName: 'Alice' };
  const started = (
    overrides: Partial<DmCallStartedEvent> = {},
  ): DmCallStartedEvent => ({
    dmGroupId,
    callId: 'call-1',
    startedAt: 1_000_000,
    starter,
    ...overrides,
  });

  const rungUsers = () =>
    push.sendToUser.mock.calls
      .filter(([, payload]) => payload.data?.type === 'DM_CALL_RING')
      .map(([userId]) => userId);
  const cancels = () =>
    push.sendToUser.mock.calls.filter(
      ([, payload]) => payload.data?.type === 'DM_CALL_CANCEL',
    );

  beforeEach(async () => {
    redis = new FakeRedis();
    db = createMockDatabase();

    const { unit, unitRef } = await TestBed.solitary(DmCallPushService)
      .mock(REDIS_CLIENT)
      .final(redis)
      .mock(DatabaseService)
      .final(db)
      .compile();
    service = unit;
    push = unitRef.get(PushNotificationsService);

    push.isEnabled.mockReturnValue(true);
    push.sendToUser.mockResolvedValue({ sent: 1, failed: 0 });
    push.createDmDeclineToken.mockImplementation(
      (userId, group, callId) => `token:${userId}:${group}:${callId}`,
    );
    db.directMessageGroup.findUnique.mockResolvedValue({
      isGroup: false,
      members: [{ userId: 'alice' }, { userId: 'bob' }],
    });
    db.userBlock.findMany.mockResolvedValue([]);
    db.userNotificationSettings.findMany.mockResolvedValue([]);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('ringing', () => {
    it('rings the other member with a high-urgency, 30 s push', async () => {
      await service.onCallStarted(started());

      expect(push.sendToUser).toHaveBeenCalledTimes(1);
      expect(push.sendToUser).toHaveBeenCalledWith(
        'bob',
        {
          title: 'Alice is calling',
          body: 'Incoming voice call',
          tag: 'dm-call:dm-1',
          data: {
            type: 'DM_CALL_RING',
            v: 1,
            directMessageGroupId: dmGroupId,
            callerId: 'alice',
            callerName: 'Alice',
            isGroup: false,
            startedAt: 1_000_000,
            expiresAt: 1_030_000,
            declineToken: 'token:bob:dm-1:call-1',
          },
        },
        { urgency: 'high', ttlSeconds: 30 },
      );
      expect(push.createDmDeclineToken).toHaveBeenCalledWith(
        'bob',
        dmGroupId,
        'call-1',
      );
    });

    it('never carries a notificationId, an avatar or message content', async () => {
      await service.onCallStarted(started());

      const payload = push.sendToUser.mock.calls[0][1];
      const json = JSON.stringify(payload);
      expect(payload.data).not.toHaveProperty('notificationId');
      expect(json).not.toMatch(/avatar/i);
      expect(json.length).toBeLessThan(4096);
    });

    it('rings every other member of a group DM, never the starter', async () => {
      db.directMessageGroup.findUnique.mockResolvedValue({
        isGroup: true,
        members: [{ userId: 'alice' }, { userId: 'bob' }, { userId: 'carol' }],
      });

      await service.onCallStarted(started());

      expect(rungUsers().sort()).toEqual(['bob', 'carol']);
      expect(push.sendToUser.mock.calls[0][1].body).toBe(
        'Incoming group voice call',
      );
    });

    it('falls back to the username and strips bidi controls from the name', async () => {
      await service.onCallStarted(
        started({
          starter: { id: 'alice', username: 'al‮ice', displayName: null },
        }),
      );

      expect(push.sendToUser.mock.calls[0][1].title).toBe('alice is calling');
    });

    it('does not ring a member who blocked the caller', async () => {
      db.directMessageGroup.findUnique.mockResolvedValue({
        isGroup: true,
        members: [{ userId: 'alice' }, { userId: 'bob' }, { userId: 'carol' }],
      });
      db.userBlock.findMany.mockResolvedValue([{ blockerId: 'bob' }]);

      await service.onCallStarted(started());

      expect(rungUsers()).toEqual(['carol']);
      expect(db.userBlock.findMany).toHaveBeenCalledWith({
        where: { blockedId: 'alice', blockerId: { in: ['bob', 'carol'] } },
        select: { blockerId: true },
      });
    });

    it('does not ring a member with DM notifications off or DND on', async () => {
      db.directMessageGroup.findUnique.mockResolvedValue({
        isGroup: true,
        members: [
          { userId: 'alice' },
          { userId: 'bob' },
          { userId: 'carol' },
          { userId: 'dave' },
        ],
      });
      db.userNotificationSettings.findMany.mockResolvedValue([
        {
          userId: 'bob',
          dmNotifications: false,
          doNotDisturb: false,
          dndStartTime: null,
          dndEndTime: null,
          dndTimezone: null,
        },
        {
          userId: 'carol',
          dmNotifications: true,
          doNotDisturb: true,
          dndStartTime: null,
          dndEndTime: null,
          dndTimezone: null,
        },
      ]);

      await service.onCallStarted(started());

      // dave has no settings row: the defaults ring
      expect(rungUsers()).toEqual(['dave']);
    });

    it('sends nothing when push is not configured', async () => {
      push.isEnabled.mockReturnValue(false);

      await service.onCallStarted(started());

      expect(push.sendToUser).not.toHaveBeenCalled();
      expect(db.directMessageGroup.findUnique).not.toHaveBeenCalled();
    });

    it('omits the decline token when none can be signed', async () => {
      push.createDmDeclineToken.mockReturnValue(null);

      await service.onCallStarted(started());

      expect(push.sendToUser.mock.calls[0][1].data).not.toHaveProperty(
        'declineToken',
      );
    });

    it('never throws when the database or the sender fails', async () => {
      db.directMessageGroup.findUnique.mockRejectedValueOnce(new Error('db'));
      await expect(service.onCallStarted(started())).resolves.toBeUndefined();

      push.sendToUser.mockRejectedValueOnce(new Error('push'));
      await expect(
        service.onCallStarted(started({ dmGroupId: 'dm-2' })),
      ).resolves.toBeUndefined();
    });
  });

  describe('rate limiting', () => {
    it('rings a DM at most once per cooldown', async () => {
      await service.onCallStarted(started());
      await service.onCallEnded({ dmGroupId });
      await service.onCallStarted(started({ callId: 'call-2' }));

      expect(rungUsers()).toEqual(['bob']);
      expect(redis.ttls.get('dm_call_push:cooldown:dm-1')).toBe(15);
    });

    it('rings again once the cooldown has passed', async () => {
      await service.onCallStarted(started());
      redis.strings.delete('dm_call_push:cooldown:dm-1');
      await service.onCallStarted(started({ callId: 'call-2' }));

      expect(rungUsers()).toEqual(['bob', 'bob']);
    });

    it('caps one caller at 10 rings per 10 minutes across DMs', async () => {
      for (let i = 0; i < 12; i++) {
        await service.onCallStarted(started({ dmGroupId: `dm-${i}` }));
      }

      expect(rungUsers()).toHaveLength(10);
      expect(redis.ttls.get('dm_call_push:caller_rings:alice')).toBe(600);
    });

    it('gives a counter left without a window one on the next ring', async () => {
      // A crash between INCR and EXPIRE leaves a count with no expiry.
      redis.strings.set('dm_call_push:caller_rings:alice', '10');

      await service.onCallStarted(started());

      expect(redis.ttls.get('dm_call_push:caller_rings:alice')).toBe(600);
    });

    it('a suppressed ring leaves nothing to cancel', async () => {
      await service.onCallStarted(started());
      await service.onCallAnswered({ dmGroupId, userId: 'bob' });
      push.sendToUser.mockClear();

      await service.onCallStarted(started({ callId: 'call-2' }));
      await service.onCallEnded({ dmGroupId });

      expect(push.sendToUser).not.toHaveBeenCalled();
    });
  });

  describe('stopping the ring', () => {
    it('says which call each cancel is about, as the ring did', async () => {
      db.directMessageGroup.findUnique.mockResolvedValue({
        isGroup: true,
        members: [
          { userId: 'alice' },
          { userId: 'bob' },
          { userId: 'carol' },
          { userId: 'dave' },
        ],
      });
      await service.onCallStarted(started());
      const startedAt = 1_000_000;

      await service.onCallAnswered({ dmGroupId, userId: 'bob', startedAt });
      await service.onCallDeclined({ dmGroupId, userId: 'carol', startedAt });
      await service.onCallEnded({ dmGroupId, startedAt });

      expect(
        cancels().map(([userId, payload]) => [userId, payload.data]),
      ).toEqual(
        ['bob', 'carol', 'dave'].map((userId) => [
          userId,
          expect.objectContaining({ startedAt }),
        ]),
      );
    });

    it('sends "Missed call" to everyone still rung when the call ends', async () => {
      db.directMessageGroup.findUnique.mockResolvedValue({
        isGroup: true,
        members: [{ userId: 'alice' }, { userId: 'bob' }, { userId: 'carol' }],
      });
      await service.onCallStarted(started());

      await service.onCallEnded({ dmGroupId });

      expect(
        cancels()
          .map(([userId]) => userId)
          .sort(),
      ).toEqual(['bob', 'carol']);
      expect(cancels()[0][1]).toEqual({
        title: 'Missed call from Alice',
        body: 'Tap to open the conversation',
        tag: 'dm-call:dm-1',
        data: {
          type: 'DM_CALL_CANCEL',
          v: 1,
          directMessageGroupId: dmGroupId,
          reason: 'ended',
          callerName: 'Alice',
        },
      });
      expect(cancels()[0][2]).toEqual({
        urgency: 'high',
        ttlSeconds: 24 * 60 * 60,
      });
    });

    it('tells a member who answered to stop ringing, once, and not "missed" later', async () => {
      await service.onCallStarted(started());

      await service.onCallAnswered({ dmGroupId, userId: 'bob' });
      await service.onCallAnswered({ dmGroupId, userId: 'bob' });
      await service.onCallEnded({ dmGroupId });

      expect(cancels()).toHaveLength(1);
      expect(cancels()[0][0]).toBe('bob');
      expect(cancels()[0][1].data).toMatchObject({ reason: 'answered' });
      expect(cancels()[0][1].title).toBe('Call ended');
      expect(cancels()[0][2]).toEqual({
        urgency: 'high',
        ttlSeconds: 24 * 60 * 60,
        applePayload: {
          title: 'Call answered on another device',
          body: expect.stringMatching(/^Call from .+/) as string,
          tag: cancels()[0][1].tag,
          data: { ...cancels()[0][1].data, type: 'DM_CALL_HANDLED' },
        },
      });
    });

    it('tells a member who declined to stop ringing on their other devices', async () => {
      await service.onCallStarted(started());

      await service.onCallDeclined({ dmGroupId, userId: 'bob' });
      await service.onCallEnded({ dmGroupId });

      expect(cancels()).toHaveLength(1);
      expect(cancels()[0][1].data).toMatchObject({ reason: 'declined' });
      expect(cancels()[0][2]).toEqual({
        urgency: 'high',
        ttlSeconds: 24 * 60 * 60,
        applePayload: {
          title: 'Call declined on another device',
          body: expect.stringMatching(/^Call from .+/) as string,
          tag: cancels()[0][1].tag,
          data: { ...cancels()[0][1].data, type: 'DM_CALL_HANDLED' },
        },
      });
    });

    it('sends no cancel to someone who was never rung', async () => {
      await service.onCallAnswered({ dmGroupId, userId: 'bob' });
      await service.onCallDeclined({ dmGroupId, userId: 'carol' });
      await service.onCallEnded({ dmGroupId });

      expect(push.sendToUser).not.toHaveBeenCalled();
    });

    it('a call that replaces one cancels it only for those it does not ring', async () => {
      db.directMessageGroup.findUnique.mockResolvedValue({
        isGroup: true,
        members: ['alice', 'bob', 'carol'].map((userId) => ({ userId })),
      });
      await service.onCallStarted(started());
      redis.del('dm_call_push:cooldown:dm-1');
      push.sendToUser.mockClear();
      db.userBlock.findMany.mockResolvedValue([{ blockerId: 'carol' }]);

      await service.onCallStarted(
        started({
          callId: 'call-2',
          startedAt: 2_000_000,
          replaced: { startedAt: 1_000_000 },
        }),
      );

      expect(rungUsers()).toEqual(['bob']);
      expect(cancels()).toHaveLength(1);
      expect(cancels()[0][0]).toBe('carol');
      expect(cancels()[0][1].data).toMatchObject({
        reason: 'ended',
        startedAt: 1_000_000,
      });
    });

    it('a rate-limited call still cancels the one it replaces', async () => {
      await service.onCallStarted(started());
      push.sendToUser.mockClear();

      await service.onCallStarted(started({ callId: 'call-2' }));

      expect(rungUsers()).toEqual([]);
      expect(cancels()).toHaveLength(1);
    });

    it('forgets who was rung once the call ends', async () => {
      await service.onCallStarted(started());
      await service.onCallEnded({ dmGroupId });
      await service.onCallEnded({ dmGroupId });

      expect(cancels()).toHaveLength(1);
      expect(redis.sets.has('dm_call_push:rung:dm-1')).toBe(false);
      expect(redis.strings.has('dm_call_push:caller:dm-1')).toBe(false);
    });

    it('never throws when a cancel fails to send', async () => {
      await service.onCallStarted(started());
      push.sendToUser.mockRejectedValue(new Error('push'));

      await expect(service.onCallEnded({ dmGroupId })).resolves.toBeUndefined();
    });
  });
});

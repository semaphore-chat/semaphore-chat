import { describe, it, expect, vi, beforeEach } from 'vitest';
import type {
  DmCallCancelPushPayload,
  DmCallRingPushPayload,
} from '@semaphore-chat/shared';
import {
  getNavigationHash,
  supportsNotificationActions,
  buildNotificationOptions,
  getMarkReadRequest,
  classifyPush,
  isStaleCancel,
  shouldShowRing,
  shouldShowFriendRequest,
  buildFriendRequestOptions,
  buildCallRingOptions,
  buildMissedCallNotification,
  getDeclineRequest,
  DECLINE_TOKEN_TTL_MS,
  handlePush,
} from '../../utils/swPush';

const db = vi.hoisted(() => new Map<string, unknown>());
vi.mock('../../utils/swDb', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../utils/swDb')>()),
  swDbGet: async (key: string) => db.get(key) ?? null,
}));

describe('swPush', () => {
  describe('getNavigationHash', () => {
    it('builds a channel hash when community + channel ids are present', () => {
      expect(
        getNavigationHash({ communityId: 'c1', channelId: 'ch1' }),
      ).toBe('#/community/c1/channel/ch1');
    });

    it("opens a thread reply's thread", () => {
      expect(
        getNavigationHash({ communityId: 'c1', channelId: 'ch1', parentMessageId: 'p1' }),
      ).toBe('#/community/c1/channel/ch1?highlight=p1&thread=p1');
    });

    it('builds a DM hash when only a directMessageGroupId is present', () => {
      expect(getNavigationHash({ directMessageGroupId: 'g1' })).toBe(
        '#/direct-messages/g1',
      );
    });

    it('falls back to the root hash when nothing matches', () => {
      expect(getNavigationHash({})).toBe('#/');
      expect(getNavigationHash({ type: 'other' })).toBe('#/');
    });

    it('falls back to the root hash when data is undefined', () => {
      expect(getNavigationHash(undefined)).toBe('#/');
    });
  });

  describe('supportsNotificationActions', () => {
    it('returns true when maxActions is a positive number', () => {
      expect(supportsNotificationActions({ maxActions: 2 })).toBe(true);
    });

    it('returns true for a constructor function with maxActions (the real Notification global)', () => {
      class FakeNotification {
        static maxActions = 2;
      }
      expect(supportsNotificationActions(FakeNotification)).toBe(true);
    });

    it('returns false when maxActions is 0', () => {
      expect(supportsNotificationActions({ maxActions: 0 })).toBe(false);
    });

    it('returns false when maxActions is missing', () => {
      expect(supportsNotificationActions({})).toBe(false);
    });

    it('returns false when passed undefined', () => {
      expect(supportsNotificationActions(undefined)).toBe(false);
    });
  });

  describe('buildNotificationOptions', () => {
    const baseData = {
      title: 'New message',
      body: 'Hello there',
    };

    it('includes the mark-read action when actions are supported and a token is present', () => {
      const options = buildNotificationOptions(
        { ...baseData, data: { markReadToken: 'tok' } },
        true,
      );
      expect(options.actions).toEqual([
        { action: 'mark-read', title: 'Mark as read' },
      ]);
    });

    it('omits actions when actions are supported but no token is present', () => {
      const options = buildNotificationOptions(
        { ...baseData, data: {} },
        true,
      );
      expect(options.actions).toBeUndefined();
    });

    it('omits actions when a token is present but actions are unsupported', () => {
      const options = buildNotificationOptions(
        { ...baseData, data: { markReadToken: 'tok' } },
        false,
      );
      expect(options.actions).toBeUndefined();
    });

    it('omits actions when neither supported nor a token is present', () => {
      const options = buildNotificationOptions(
        { ...baseData, data: {} },
        false,
      );
      expect(options.actions).toBeUndefined();
    });

    it('falls back to /pwa-192x192.png for icon and badge when not provided', () => {
      const options = buildNotificationOptions(baseData, false);
      expect(options.icon).toBe('/pwa-192x192.png');
      expect(options.badge).toBe('/pwa-192x192.png');
    });

    it('uses provided icon/badge when present', () => {
      const options = buildNotificationOptions(
        { ...baseData, icon: '/custom-icon.png', badge: '/custom-badge.png' },
        false,
      );
      expect(options.icon).toBe('/custom-icon.png');
      expect(options.badge).toBe('/custom-badge.png');
    });

    it('passes through tag and data, and sets vibrate/requireInteraction', () => {
      const data = { notificationId: 'n1' };
      const options = buildNotificationOptions(
        { ...baseData, tag: 'msg-1', data },
        false,
      );
      expect(options.body).toBe('Hello there');
      expect(options.tag).toBe('msg-1');
      expect(options.data).toBe(data);
      expect(options.vibrate).toEqual([200, 100, 200]);
      expect(options.requireInteraction).toBe(false);
    });
  });

  describe('getMarkReadRequest', () => {
    it('returns null when there is no markReadToken', () => {
      expect(getMarkReadRequest(undefined)).toBeNull();
      expect(getMarkReadRequest({})).toBeNull();
    });

    it('builds the mark-read request when a token is present', () => {
      const request = getMarkReadRequest({ markReadToken: 'tok123' });
      expect(request).toEqual({
        url: '/api/notifications/push/mark-read',
        init: {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ token: 'tok123' }),
        },
      });
    });
  });

  describe('DM call pushes', () => {
    const ring: DmCallRingPushPayload = {
      title: 'Alice is calling',
      body: 'Incoming voice call',
      tag: 'dm-call:g1',
      data: {
        type: 'DM_CALL_RING',
        v: 1,
        directMessageGroupId: 'g1',
        callerId: 'alice',
        callerName: 'Alice',
        isGroup: false,
        startedAt: 1_000_000,
        expiresAt: 1_030_000,
        declineToken: 'tok',
      },
    };
    const cancel = (
      reason: DmCallCancelPushPayload['data']['reason'],
    ): DmCallCancelPushPayload => ({
      title: reason === 'ended' ? 'Missed call from Alice' : 'Call ended',
      body: reason === 'ended' ? 'Tap to open the conversation' : '',
      tag: 'dm-call:g1',
      data: {
        type: 'DM_CALL_CANCEL',
        v: 1,
        directMessageGroupId: 'g1',
        reason,
        callerName: 'Alice',
      },
    });

    describe('isStaleCancel', () => {
      const cancelOf = (startedAt?: number): DmCallCancelPushPayload => {
        const payload = cancel('ended');
        return { ...payload, data: { ...payload.data, startedAt } };
      };

      it('is stale only when a later call is shown', () => {
        expect(isStaleCancel(cancelOf(999_999), [ring.data])).toBe(true);
        expect(isStaleCancel(cancelOf(1_000_000), [ring.data])).toBe(false);
        expect(isStaleCancel(cancelOf(1_000_001), [ring.data])).toBe(false);
        expect(isStaleCancel(cancelOf(999_999), [])).toBe(false);
      });

      it('is not stale when either side has no start', () => {
        expect(isStaleCancel(cancelOf(), [ring.data])).toBe(false);
        expect(isStaleCancel(cancelOf(999_999), [undefined, {}])).toBe(false);
      });
    });

    describe('classifyPush', () => {
      it('recognises a ring and a cancel', () => {
        expect(classifyPush(ring)?.kind).toBe('ring');
        expect(classifyPush(cancel('ended'))?.kind).toBe('cancel');
      });

      it('treats a message push (no version) as a notification', () => {
        const message = {
          title: 'Message from Bob',
          body: 'hi',
          data: { notificationId: 'n1', type: 'DIRECT_MESSAGE' },
        };
        expect(classifyPush(message)).toEqual({
          kind: 'notification',
          payload: message,
        });
      });

      it('shows a call push of a newer version as a plain notification', () => {
        const newer = { ...ring, data: { ...ring.data, v: 2 } };
        expect(classifyPush(newer)?.kind).toBe('notification');
      });

      it('treats an unknown type as a notification', () => {
        const odd = { ...ring, data: { ...ring.data, type: 'DM_CALL_SOMETHING' } };
        expect(classifyPush(odd)?.kind).toBe('notification');
      });

      it('needs the DM id to treat a push as a call', () => {
        const noGroup = {
          ...ring,
          data: { ...ring.data, directMessageGroupId: '' },
        };
        expect(classifyPush(noGroup)?.kind).toBe('notification');
      });

      it('rejects what is not a notification at all', () => {
        expect(classifyPush(null)).toBeNull();
        expect(classifyPush('x')).toBeNull();
        expect(classifyPush({ body: 'no title' })).toBeNull();
      });
    });

    describe('shouldShowRing', () => {
      it('rings while no window of the app is visible', () => {
        expect(shouldShowRing(ring, 1_010_000, false)).toBe(true);
      });

      it('leaves the ring to the app when a window is visible', () => {
        expect(shouldShowRing(ring, 1_010_000, true)).toBe(false);
      });

      it('allows for a skewed clock, then drops a ring long past its window', () => {
        expect(shouldShowRing(ring, 1_059_000, false)).toBe(true);
        expect(shouldShowRing(ring, 1_061_000, false)).toBe(false);
      });
    });

    describe('buildCallRingOptions', () => {
      it('keeps ringing until touched, under the per-DM tag, alerting again on a repeat', () => {
        const options = buildCallRingOptions(ring, true);
        expect(options).toMatchObject({
          body: 'Incoming voice call',
          tag: 'dm-call:g1',
          requireInteraction: true,
          renotify: true,
          data: ring.data,
        });
        expect(options.vibrate.length).toBeGreaterThan(3);
      });

      it('offers Join and Decline', () => {
        expect(buildCallRingOptions(ring, true).actions).toEqual([
          { action: 'join', title: 'Join' },
          { action: 'decline', title: 'Decline' },
        ]);
      });

      it('offers only Join without a decline token', () => {
        const noToken: DmCallRingPushPayload = {
          ...ring,
          data: { ...ring.data, declineToken: undefined },
        };
        expect(buildCallRingOptions(noToken, true).actions).toEqual([
          { action: 'join', title: 'Join' },
        ]);
      });

      it('has no actions where the platform has none', () => {
        expect(buildCallRingOptions(ring, false).actions).toBeUndefined();
      });

      it('opens the DM when tapped', () => {
        expect(getNavigationHash(buildCallRingOptions(ring, true).data)).toBe(
          '#/direct-messages/g1',
        );
      });
    });

    describe('buildMissedCallNotification', () => {
      it('leaves "Missed call" in place of the ring when the call ended', () => {
        const missed = buildMissedCallNotification(cancel('ended'));
        expect(missed).toEqual({
          title: 'Missed call from Alice',
          options: expect.objectContaining({
            body: 'Tap to open the conversation',
            tag: 'dm-call:g1',
            requireInteraction: false,
          }),
        });
        expect(getNavigationHash(missed!.options.data)).toBe(
          '#/direct-messages/g1',
        );
      });

      it.each(['declined', 'answered'] as const)(
        'shows nothing when the call was %s',
        (reason) => {
          expect(buildMissedCallNotification(cancel(reason))).toBeNull();
        },
      );
    });

    describe('getDeclineRequest', () => {
      it('posts the token to the decline endpoint, with no credentials of its own', () => {
        expect(
          getDeclineRequest(ring.data, ring.data.startedAt + 1_000),
        ).toEqual({
          url: '/api/voice-presence/push/decline',
          init: {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ token: 'tok' }),
          },
        });
      });

      it('is null once the token has expired (a late press only closes the ring)', () => {
        expect(
          getDeclineRequest(
            ring.data,
            ring.data.startedAt + DECLINE_TOKEN_TTL_MS,
          ),
        ).not.toBeNull();
        expect(
          getDeclineRequest(
            ring.data,
            ring.data.startedAt + DECLINE_TOKEN_TTL_MS + 1,
          ),
        ).toBeNull();
      });

      it('is null without a token', () => {
        expect(getDeclineRequest({})).toBeNull();
        expect(getDeclineRequest(undefined)).toBeNull();
        expect(getDeclineRequest({ declineToken: 5 })).toBeNull();
      });
    });
  });
});

describe('friend request push', () => {
  const push = {
    title: 'Mira',
    body: 'Sent you a friend request',
    tag: 'friend-request:f-1',
    data: { type: 'FRIEND_REQUEST', v: 1, friendshipId: 'f-1', senderId: 'u-2', senderName: 'Mira', sentAt: 1 },
  };
  const classified = classifyPush(push);
  if (classified?.kind !== 'friendRequest') throw new Error('not classified as a friend request');
  const { payload } = classified;

  it('shows silently under the request tag, without vibration', () => {
    const options = buildFriendRequestOptions(payload);
    expect(options).toMatchObject({ body: 'Sent you a friend request', tag: 'friend-request:f-1', silent: true });
    expect(options).not.toHaveProperty('vibrate');
  });

  it('opens the pending requests on a click', () => {
    expect(getNavigationHash(payload.data)).toBe('#/friends?tab=pending');
  });

  it('is skipped with a visible window, or once the request has ended', () => {
    expect(shouldShowFriendRequest(payload, false, null)).toBe(true);
    expect(shouldShowFriendRequest(payload, false, ['f-9'])).toBe(true);
    expect(shouldShowFriendRequest(payload, true, null)).toBe(false);
    expect(shouldShowFriendRequest(payload, false, ['f-1'])).toBe(false);
  });

  it('shows a newer payload version as a plain notification', () => {
    expect(classifyPush({ ...push, data: { ...push.data, v: 2 } })?.kind).toBe('notification');
  });
});

describe('friend request handling', () => {
  const push = {
    title: 'Mira',
    body: 'Sent you a friend request',
    tag: 'friend-request:f-1',
    data: {
      type: 'FRIEND_REQUEST' as const,
      v: 1,
      friendshipId: 'f-1',
      senderId: 'u-2',
      senderName: 'Mira',
      sentAt: 1,
    },
  };
  const worker = (visible = false) => ({
    hasVisibleClient: vi.fn().mockResolvedValue(visible),
    show: vi.fn().mockResolvedValue(undefined),
    setBadge: vi.fn().mockResolvedValue(undefined),
    getNotifications: vi.fn().mockResolvedValue([]),
    isApple: vi.fn().mockResolvedValue(false),
    supportsActions: false,
  });

  beforeEach(() => db.clear());

  it('shows it, silent and tagged, and flags the app icon', async () => {
    const sw = worker();
    await handlePush(push, sw);
    expect(sw.show).toHaveBeenCalledWith(
      'Mira',
      expect.objectContaining({ tag: push.tag, data: push.data, silent: true }),
    );
    expect(sw.setBadge).toHaveBeenCalled();
  });

  it('shows nothing for a request the app saw end', async () => {
    db.set('push:endedFriendRequests', ['f-1']);
    const sw = worker();
    await handlePush(push, sw);
    expect(sw.show).not.toHaveBeenCalled();
    expect(sw.setBadge).not.toHaveBeenCalled();
  });

  it('shows nothing while a window of the app is visible', async () => {
    const sw = worker(true);
    await handlePush(push, sw);
    expect(sw.show).not.toHaveBeenCalled();
  });

});

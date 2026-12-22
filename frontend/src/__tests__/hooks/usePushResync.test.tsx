/**
 * Push comes back by itself for a user who had it on in this browser, after a
 * sign-out or an expired session, and never for someone who didn't turn it on.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';

const db = vi.hoisted(() => new Map<string, unknown>());
vi.mock('../../utils/swDb', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../utils/swDb')>()),
  swDbGet: async (key: string) => db.get(key) ?? null,
  swDbSet: async (key: string, value: unknown) => {
    if (value === null) db.delete(key);
    else db.set(key, value);
  },
  swDbDelete: async (key: string) => {
    db.delete(key);
  },
}));

const api = vi.hoisted(() => ({ subscribe: vi.fn(), vapid: vi.fn() }));
vi.mock('../../api-client/sdk.gen', () => ({
  pushNotificationsControllerSubscribe: api.subscribe,
  pushNotificationsControllerGetVapidPublicKey: api.vapid,
  pushNotificationsControllerUnsubscribe: vi.fn(),
}));

const browser = vi.hoisted(() => ({
  subscription: null as null | { endpoint: string; unsubscribe: () => Promise<boolean> },
  permission: true,
  create: vi.fn(),
}));
vi.mock('../../utils/pushSubscription', () => ({
  isPushSupported: () => true,
  hasNotificationPermission: () => browser.permission,
  getCurrentPushSubscription: async () => browser.subscription,
  subscribeToPush: browser.create,
  extractSubscriptionData: (sub: { endpoint: string }) => ({
    endpoint: sub.endpoint,
    keys: { p256dh: 'p', auth: 'a' },
    userAgent: 'test',
  }),
}));

const session = vi.hoisted(() => ({ userId: 'user-a' as string | null }));
vi.mock('../../utils/tokenService', () => ({
  getAccessTokenUserId: () => session.userId,
}));
vi.mock('../../utils/logger', () => ({
  logger: { warn: vi.fn(), error: vi.fn(), info: vi.fn(), debug: vi.fn() },
}));

import { usePushResync } from '../../hooks/usePushResync';
import { recordPushSync, releasePushSubscription, forgetPushWanted } from '../../utils/pushSession';

let endpoints = 0;
function makeSubscription() {
  const subscription = {
    endpoint: `https://push.example/${++endpoints}`,
    unsubscribe: vi.fn(async () => {
      if (browser.subscription === subscription) browser.subscription = null;
      return true;
    }),
  };
  return subscription;
}

/** user-a has turned push on. */
async function turnedOn() {
  browser.subscription = makeSubscription();
  await recordPushSync(browser.subscription.endpoint, 'user-a');
}

/** The signed-in tree mounts; resolves when its push work is over. */
async function start(userId: string) {
  session.userId = userId;
  const { unmount } = renderHook(() => usePushResync());
  await new Promise((resolve) => setTimeout(resolve, 0));
  unmount();
}

const posted = () => api.subscribe.mock.calls.map(([options]) => options.body.endpoint);

describe('usePushResync', () => {
  beforeEach(() => {
    db.clear();
    browser.subscription = null;
    browser.permission = true;
    browser.create.mockReset().mockImplementation(async () => {
      browser.subscription = makeSubscription();
      return browser.subscription;
    });
    api.subscribe.mockReset().mockResolvedValue({});
    api.vapid.mockReset().mockResolvedValue({ data: { enabled: true, publicKey: 'key' } });
  });

  it('gives push back to the same user after the session ended', async () => {
    await turnedOn();
    await releasePushSubscription(); // sign-out and expiry both end here

    await start('user-a');

    await waitFor(() => expect(api.subscribe).toHaveBeenCalledTimes(1));
    expect(browser.create).toHaveBeenCalledWith('key');
    expect(posted()).toEqual([browser.subscription?.endpoint]);
    expect(db.get('push:lastSyncedUserId')).toBe('user-a');
  });

  it('waits for a release still under way, so it does not post the dying subscription', async () => {
    await turnedOn();
    const old = browser.subscription!.endpoint;
    const released = releasePushSubscription();

    await start('user-a');
    await released;

    await waitFor(() => expect(api.subscribe).toHaveBeenCalledTimes(1));
    expect(posted()).not.toContain(old);
    expect(browser.subscription).not.toBeNull();
  });

  it('posts an unchanged endpoint on every start: the server may have dropped it', async () => {
    await turnedOn();

    await start('user-a');
    await start('user-a');

    await waitFor(() => expect(api.subscribe).toHaveBeenCalledTimes(2));
    expect(browser.create).not.toHaveBeenCalled();
  });

  it('adopts a subscription with no recorded user (from before users were recorded)', async () => {
    browser.subscription = makeSubscription();

    await start('user-a');

    await waitFor(() => expect(api.subscribe).toHaveBeenCalledTimes(1));
    expect(db.get('push:wantedUserIds')).toEqual(['user-a']);
  });

  it('remembers the user even when the post fails', async () => {
    await turnedOn();
    db.delete('push:wantedUserIds');
    api.subscribe.mockRejectedValue(new TypeError('offline'));

    await start('user-a');

    expect(db.get('push:wantedUserIds')).toEqual(['user-a']);
    expect(browser.subscription).not.toBeNull();
  });

  it('another user signing in gets no subscription', async () => {
    await turnedOn();
    await releasePushSubscription();

    await start('user-b');

    expect(browser.create).not.toHaveBeenCalled();
    expect(api.subscribe).not.toHaveBeenCalled();
  });

  it("another user signing in does not take over a subscription that survived", async () => {
    await turnedOn();
    vi.mocked(browser.subscription!.unsubscribe).mockRejectedValue(new Error('no'));
    await releasePushSubscription();

    await start('user-b');

    expect(api.subscribe).not.toHaveBeenCalled();
  });

  it('stays off for a user who turned it off', async () => {
    await turnedOn();
    await forgetPushWanted('user-a');
    await releasePushSubscription();

    await start('user-a');

    expect(browser.create).not.toHaveBeenCalled();
    expect(api.subscribe).not.toHaveBeenCalled();
  });

  it('does nothing when permission was revoked', async () => {
    await turnedOn();
    await releasePushSubscription();
    browser.permission = false;

    await start('user-a');

    expect(browser.create).not.toHaveBeenCalled();
    expect(api.subscribe).not.toHaveBeenCalled();
  });

  it('does nothing when the server has push off', async () => {
    await turnedOn();
    api.vapid.mockResolvedValue({ data: { enabled: false, publicKey: null } });

    await start('user-a');

    expect(api.subscribe).not.toHaveBeenCalled();
  });

  it('drops the new subscription and does not retry when the post is refused', async () => {
    await turnedOn();
    await releasePushSubscription();
    api.subscribe.mockRejectedValue({ statusCode: 401 });

    await start('user-a');

    expect(api.subscribe).toHaveBeenCalledTimes(1);
    expect(browser.subscription).toBeNull();
    expect(db.get('push:wantedUserIds')).toEqual(['user-a']);
  });

  it('leaves no subscription when the session ends while one is being created', async () => {
    await turnedOn();
    await releasePushSubscription();
    browser.create.mockImplementation(async () => {
      await releasePushSubscription();
      browser.subscription = makeSubscription();
      return browser.subscription;
    });

    await start('user-a');

    expect(browser.subscription).toBeNull();
    expect(api.subscribe).not.toHaveBeenCalled();
  });

  it('keeps a short list of users', async () => {
    for (let i = 0; i < 12; i++) await recordPushSync('https://push.example/x', `user-${i}`);

    expect(db.get('push:wantedUserIds')).toHaveLength(10);
    expect(db.get('push:wantedUserIds')).toContain('user-11');
  });
});

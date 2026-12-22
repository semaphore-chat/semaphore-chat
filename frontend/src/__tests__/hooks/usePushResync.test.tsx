/**
 * Push comes back by itself for a user who had it on in this browser, after a
 * sign-out or an expired session, and never for someone who didn't turn it on.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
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

const api = vi.hoisted(() => ({ subscribe: vi.fn(), vapid: vi.fn(), status: vi.fn() }));
vi.mock('../../api-client/sdk.gen', () => ({
  pushNotificationsControllerSubscribe: api.subscribe,
  pushNotificationsControllerGetVapidPublicKey: api.vapid,
  pushNotificationsControllerUnsubscribe: vi.fn(),
  pushNotificationsControllerGetStatus: api.status,
}));

const browser = vi.hoisted(() => ({
  subscription: null as null | {
    endpoint: string;
    unsubscribe: () => Promise<boolean>;
    options?: { applicationServerKey: ArrayBuffer };
  },
  permission: true,
  create: vi.fn(),
}));
vi.mock('../../utils/pushSubscription', async (importOriginal) => ({
  usesServerKey: (await importOriginal<typeof import('../../utils/pushSubscription')>()).usesServerKey,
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
import {
  recordPushSync,
  releasePushSubscription,
  forgetPushWanted,
  rememberPushWanted,
  PUSH_LOCK_NAME,
} from '../../utils/pushSession';

let endpoints = 0;
function makeSubscription() {
  const subscription: NonNullable<typeof browser.subscription> & { endpoint: string } = {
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

/** Notifications on screen (registration.getNotifications()). */
const shown: { close: ReturnType<typeof vi.fn> }[] = [];
function notificationOnScreen() {
  const notification = { close: vi.fn() };
  shown.push(notification);
  return notification;
}

/** A lock that runs one holder at a time, like navigator.locks. */
function fakeLocks() {
  let tail: Promise<unknown> = Promise.resolve();
  const request = vi.fn((_name: string, _options: unknown, work: () => Promise<unknown>) => {
    const result = tail.then(work);
    tail = result.catch(() => {});
    return result;
  });
  Object.defineProperty(navigator, 'locks', { configurable: true, value: { request } });
  return request;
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
    api.status.mockReset().mockResolvedValue({ data: { enabled: true, subscriptionCount: 1 } });
    shown.length = 0;
    Object.defineProperty(navigator, 'serviceWorker', {
      configurable: true,
      value: { getRegistration: async () => ({ getNotifications: async () => shown }) },
    });
  });
  afterEach(() => {
    Reflect.deleteProperty(navigator, 'serviceWorker');
    Reflect.deleteProperty(navigator, 'locks');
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

  describe('a subscription with no recorded user (from before users were recorded)', () => {
    beforeEach(() => {
      browser.subscription = makeSubscription();
    });

    it('is adopted when the server already has a subscription for this user', async () => {
      await start('user-a');

      await waitFor(() => expect(api.subscribe).toHaveBeenCalledTimes(1));
      expect(db.get('push:wantedUserIds')).toEqual(['user-a']);
      expect(db.get('push:lastSyncedUserId')).toBe('user-a');
    });

    it('is dropped when the server has none for this user', async () => {
      const old = browser.subscription!;
      api.status.mockResolvedValue({ data: { enabled: true, subscriptionCount: 0 } });

      await start('user-b');

      expect(old.unsubscribe).toHaveBeenCalled();
      expect(browser.subscription).toBeNull();
      expect(api.subscribe).not.toHaveBeenCalled();
      expect(db.get('push:wantedUserIds')).toBeUndefined();
    });

    it('is left as it is, for the next start, when the server cannot say', async () => {
      const old = browser.subscription!;
      api.status.mockRejectedValue(new TypeError('offline'));

      await start('user-a');

      expect(old.unsubscribe).not.toHaveBeenCalled();
      expect(api.subscribe).not.toHaveBeenCalled();
      expect(browser.subscription).toBe(old);
    });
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

  describe('a subscription left by another user', () => {
    it('is dropped with its notifications, and not posted', async () => {
      await turnedOn(); // user-a never signed out
      const old = browser.subscription!;
      const notification = notificationOnScreen();

      await start('user-b');

      expect(old.unsubscribe).toHaveBeenCalled();
      expect(browser.subscription).toBeNull();
      expect(notification.close).toHaveBeenCalled();
      expect(db.get('push:lastSyncedUserId')).toBeUndefined();
      expect(api.subscribe).not.toHaveBeenCalled();
      expect(db.get('push:wantedUserIds')).toEqual(['user-a']);
    });

    it('is replaced by a fresh one for a user who wants push', async () => {
      await rememberPushWanted('user-b');
      await turnedOn();
      const old = browser.subscription!;

      await start('user-b');

      await waitFor(() => expect(db.get('push:lastSyncedUserId')).toBe('user-b'));
      expect(old.unsubscribe).toHaveBeenCalled();
      expect(posted()).toEqual([browser.subscription!.endpoint]);
      expect(posted()).not.toContain(old.endpoint);
    });

    it('goes even without notification permission', async () => {
      await turnedOn();
      browser.permission = false;

      await start('user-b');

      expect(browser.subscription).toBeNull();
    });

    it('survives the first user signing out in an old tab afterwards', async () => {
      await rememberPushWanted('user-b');
      await turnedOn();
      await start('user-b');
      await waitFor(() => expect(db.get('push:lastSyncedUserId')).toBe('user-b'));
      const theirs = browser.subscription!;
      const notification = notificationOnScreen();

      await releasePushSubscription({ tellServer: true, userId: 'user-a' });

      expect(theirs.unsubscribe).not.toHaveBeenCalled();
      expect(browser.subscription).toBe(theirs);
      expect(notification.close).not.toHaveBeenCalled();
      expect(db.get('push:lastSyncedUserId')).toBe('user-b');
    });
  });

  it("closes what is on screen on its owner's release, or when the owner is unknown", async () => {
    await turnedOn();
    const first = notificationOnScreen();
    await releasePushSubscription({ userId: 'user-a' });
    expect(first.close).toHaveBeenCalled();

    const second = notificationOnScreen();
    await releasePushSubscription({ userId: 'user-b' }); // no owner recorded any more
    expect(second.close).toHaveBeenCalled();
  });

  it("replaces a subscription made for another server key", async () => {
    await turnedOn();
    const old = browser.subscription!;
    old.options = { applicationServerKey: new Uint8Array([1, 2, 3]).buffer };

    await start('user-a');

    await waitFor(() => expect(api.subscribe).toHaveBeenCalledTimes(1));
    expect(old.unsubscribe).toHaveBeenCalled();
    expect(posted()).not.toContain(old.endpoint);
    expect(browser.create).toHaveBeenCalledWith('key');
  });

  it('keeps a subscription made for the current key', async () => {
    await turnedOn();
    // atob('key=') is the two bytes of the VAPID key 'key'
    browser.subscription!.options = {
      applicationServerKey: Uint8Array.from(atob('key='), (c) => c.charCodeAt(0)).buffer,
    };

    await start('user-a');

    await waitFor(() => expect(api.subscribe).toHaveBeenCalledTimes(1));
    expect(browser.create).not.toHaveBeenCalled();
  });

  describe('several tabs', () => {
    it('syncs and releases under one lock, a release waiting for the sync', async () => {
      const request = fakeLocks();
      await turnedOn();
      let answer!: (value: unknown) => void;
      api.subscribe.mockReturnValue(new Promise((resolve) => (answer = resolve)));
      await start('user-a');
      const unsubscribe = browser.subscription!.unsubscribe;

      const released = releasePushSubscription({ userId: 'user-a' });
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(unsubscribe).not.toHaveBeenCalled();
      answer({});
      await released;

      expect(unsubscribe).toHaveBeenCalled();
      expect(request.mock.calls.map(([name]) => name)).toEqual([PUSH_LOCK_NAME, PUSH_LOCK_NAME]);
    });

    it('a release does not wait for a stuck lock', async () => {
      Object.defineProperty(navigator, 'locks', {
        configurable: true,
        value: {
          request: (_name: string, { signal }: { signal: AbortSignal }) =>
            new Promise((_resolve, reject) => signal.addEventListener('abort', () => reject(new Error('aborted')))),
        },
      });
      await turnedOn();

      await releasePushSubscription({ userId: 'user-a' });

      expect(browser.subscription).toBeNull();
    });

    it("does not record a subscription the browser no longer has", async () => {
      await turnedOn();
      db.delete('push:lastSyncedEndpoint');
      api.subscribe.mockImplementation(async () => {
        browser.subscription = null; // another tab dropped it
        return {};
      });

      await start('user-a');

      expect(api.subscribe).toHaveBeenCalledTimes(1);
      expect(db.get('push:lastSyncedEndpoint')).toBeUndefined();
    });

    it('does not turn push back on for a user who turned it off in another tab meanwhile', async () => {
      await turnedOn();
      api.subscribe.mockImplementation(async () => {
        db.set('push:wantedUserIds', []);
        return {};
      });

      await start('user-a');

      expect(api.subscribe).toHaveBeenCalledTimes(1);
      expect(db.get('push:wantedUserIds')).toEqual([]);
    });

    it('a release does not unsubscribe what another user recorded while it ran', async () => {
      await turnedOn();
      const theirs = browser.subscription!;

      // user-b's tab records it while the server removal is under way
      const { pushNotificationsControllerUnsubscribe } = await import('../../api-client/sdk.gen');
      vi.mocked(pushNotificationsControllerUnsubscribe).mockImplementationOnce((async () => {
        db.set('push:lastSyncedUserId', 'user-b');
        return {};
      }) as never);
      await releasePushSubscription({ tellServer: true, userId: 'user-a' });

      expect(theirs.unsubscribe).not.toHaveBeenCalled();
      expect(db.get('push:lastSyncedUserId')).toBe('user-b');
    });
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

// @vitest-environment node
/**
 * Apple's push service withdraws a subscription after three pushes that show
 * nothing, so with it every push has to show a notification.
 */
import { describe, it, expect, vi, beforeAll, beforeEach, afterAll } from 'vitest';
import { handlePush, isApplePushEndpoint } from '../../utils/swPush';

const db = vi.hoisted(() => new Map<string, unknown>());
vi.mock('../../utils/swDb', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../utils/swDb')>()),
  swDbGet: async (key: string) => db.get(key) ?? null,
}));
vi.mock('workbox-precaching', () => ({
  precacheAndRoute: vi.fn(),
  cleanupOutdatedCaches: vi.fn(),
  createHandlerBoundToURL: vi.fn(),
}));
vi.mock('workbox-core', () => ({ clientsClaim: vi.fn() }));
vi.mock('workbox-routing', () => ({ registerRoute: vi.fn(), NavigationRoute: class {} }));
vi.mock('workbox-strategies', () => ({ CacheFirst: class {} }));
vi.mock('workbox-expiration', () => ({ ExpirationPlugin: class {} }));

const NOW = 1_700_000_000_000;
const tag = 'dm-call:g1';

const ring = (startedAt = NOW) => ({
  title: 'Mira is calling',
  body: 'Incoming voice call',
  tag,
  data: {
    type: 'DM_CALL_RING',
    v: 1,
    directMessageGroupId: 'g1',
    callerName: 'Mira',
    startedAt,
    expiresAt: startedAt + 30_000,
  },
});

const cancel = (reason: string, startedAt = NOW) => ({
  title: reason === 'ended' ? 'Missed call from Mira' : 'Call ended',
  body: '',
  tag,
  data: {
    type: 'DM_CALL_CANCEL',
    v: 1,
    directMessageGroupId: 'g1',
    reason,
    callerName: 'Mira',
    startedAt,
  },
});

const friend = {
  title: 'Mira',
  body: 'sent you a friend request',
  tag: 'friend-request:f1',
  data: { type: 'FRIEND_REQUEST', v: 1, friendshipId: 'f1' },
};

const open = (payload: { title: string; body: string; tag: string; data: unknown }) => ({
  ...payload,
  close: vi.fn(),
});

function worker({ apple = true, visible = false, shown = [] as ReturnType<typeof open>[] } = {}) {
  return {
    show: vi.fn().mockResolvedValue(undefined),
    getNotifications: vi.fn().mockResolvedValue(shown),
    hasVisibleClient: vi.fn().mockResolvedValue(visible),
    setBadge: vi.fn().mockResolvedValue(undefined),
    isApple: vi.fn().mockResolvedValue(apple),
    supportsActions: false,
  };
}

/** Exactly one notification, which alerts nobody. */
function quietNotice(w: ReturnType<typeof worker>) {
  expect(w.show).toHaveBeenCalledTimes(1);
  const [title, options] = w.show.mock.calls[0];
  expect(options).toMatchObject({ silent: true, renotify: false, requireInteraction: false });
  expect(options).not.toHaveProperty('vibrate');
  return { title, options };
}

beforeEach(() => {
  db.clear();
  vi.useFakeTimers({ now: NOW });
});
afterAll(() => vi.useRealTimers());

const silentElsewhere: [string, unknown, Parameters<typeof worker>[0]][] = [
  ['a ring while a window is visible', ring(), { visible: true }],
  ['a ring past its expiry', ring(NOW - 120_000), {}],
  ['an answered call', cancel('answered'), {}],
  ['a declined call', cancel('declined'), {}],
  ['a call ended under a newer ring', cancel('ended', NOW - 1000), { shown: [open(ring())] }],
  ['a friend request while a window is visible', friend, { visible: true }],
  ['a kind nothing knows', { nonsense: true }, {}],
  ['no readable data', null, {}],
];

describe('pushes that show nothing elsewhere', () => {
  it.each(silentElsewhere)('%s: one quiet notification for Apple', async (_name, raw, options) => {
    const w = worker(options);
    await handlePush(raw, w);
    quietNotice(w);
    expect(w.setBadge).not.toHaveBeenCalled();
  });

  it.each(silentElsewhere)('%s: still nothing elsewhere', async (_name, raw, options) => {
    const w = worker({ ...options, apple: false });
    await handlePush(raw, w);
    expect(w.show).not.toHaveBeenCalled();
  });

  it('shows an expired ring as a missed call', async () => {
    const w = worker();
    await handlePush(ring(NOW - 120_000), w);
    expect(quietNotice(w)).toMatchObject({ title: 'Missed call from Mira', options: { tag } });
  });

  it('says where the call was answered, under the ring tag, closing the ring', async () => {
    const showing = open(ring());
    const w = worker({ shown: [showing] });
    await handlePush(cancel('answered'), w);
    expect(showing.close).toHaveBeenCalled();
    expect(quietNotice(w)).toMatchObject({
      title: 'Call answered on another device',
      options: { tag, body: 'Call from Mira' },
    });
  });

  it.each([
    ['cancel', cancel('ended', NOW - 1000)],
    ['ring', ring(NOW - 120_000)],
  ])('shows the newer ring again for an earlier %s', async (_name, raw) => {
    const showing = open(ring());
    const w = worker({ shown: [showing] });
    await handlePush(raw, w);
    expect(showing.close).not.toHaveBeenCalled();
    expect(quietNotice(w)).toMatchObject({ title: 'Mira is calling', options: { tag, data: ring().data } });
  });

  it('says a friend request that ended is no longer pending', async () => {
    db.set('push:endedFriendRequests', ['f1']);
    const w = worker();
    await handlePush(friend, w);
    expect(quietNotice(w).options.body).toBe('This friend request is no longer pending');
  });

  it('still shows something when handling fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const w = worker();
    w.getNotifications.mockRejectedValue(new Error('gone'));
    await handlePush(cancel('ended'), w);
    expect(quietNotice(w).title).toBe('Missed call from Mira');
  });
});

describe("the server's replacement for Apple", () => {
  const handled = {
    title: 'Call declined on another device',
    body: 'Call from Mira',
    tag,
    data: { type: 'DM_CALL_HANDLED', v: 1, directMessageGroupId: 'g1', reason: 'declined', startedAt: NOW },
  };

  it('is shown quietly', async () => {
    const w = worker();
    await handlePush(handled, w);
    expect(quietNotice(w).title).toBe('Call declined on another device');
  });

  it('leaves a newer ring in place', async () => {
    const w = worker({ shown: [open(ring(NOW + 1000))] });
    await handlePush(handled, w);
    expect(quietNotice(w).title).toBe('Mira is calling');
  });
});

describe('isApplePushEndpoint', () => {
  it.each([
    ['https://web.push.apple.com/abc', true],
    ['https://push.apple.com/abc', true],
    ['https://push.apple.com.example.org/abc', false],
    ['https://notpush.apple.com/abc', false],
    ['https://fcm.googleapis.com/fcm/send/x', false],
    ['not a url', false],
    [undefined, false],
  ])('%s: %s', (endpoint, expected) => {
    expect(isApplePushEndpoint(endpoint)).toBe(expected);
  });
});

describe('the worker', () => {
  const listeners = new Map<string, (event: unknown) => void>();
  const showNotification = vi.fn().mockResolvedValue(undefined);
  let endpoint = '';

  beforeAll(async () => {
    vi.stubGlobal('self', {
      __WB_MANIFEST: [],
      addEventListener: (type: string, listener: (event: unknown) => void) => listeners.set(type, listener),
      navigator: {},
      clients: { matchAll: async () => [{ visibilityState: 'visible' }] },
      registration: {
        showNotification,
        getNotifications: async () => [],
        pushManager: { getSubscription: async () => ({ endpoint }) },
      },
    });
    vi.stubGlobal('Notification', function Notification() {});
    await import('../../sw-custom');
  });
  afterAll(() => vi.unstubAllGlobals());

  async function push(raw: unknown) {
    let done: Promise<unknown> = Promise.resolve();
    listeners.get('push')!({ data: { json: () => raw }, waitUntil: (work: Promise<unknown>) => (done = work) });
    await done;
  }

  it.each([
    ['https://web.push.apple.com/abc', 1],
    ['https://fcm.googleapis.com/fcm/send/x', 0],
  ])('reads its own subscription: %s', async (url, count) => {
    endpoint = url;
    showNotification.mockClear();
    await push(ring());
    expect(showNotification).toHaveBeenCalledTimes(count);
  });
});

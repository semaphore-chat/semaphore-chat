import { describe, it, expect, vi, beforeAll, beforeEach, afterAll } from 'vitest';

vi.mock('workbox-precaching', () => ({
  precacheAndRoute: vi.fn(),
  cleanupOutdatedCaches: vi.fn(),
  createHandlerBoundToURL: vi.fn(),
}));
vi.mock('workbox-core', () => ({ clientsClaim: vi.fn() }));
vi.mock('workbox-routing', () => ({ registerRoute: vi.fn(), NavigationRoute: class {} }));
vi.mock('workbox-strategies', () => ({ CacheFirst: class {} }));
vi.mock('workbox-expiration', () => ({ ExpirationPlugin: class {} }));

const listeners = new Map<string, (event: unknown) => void>();
const clearAppBadge = vi.fn().mockResolvedValue(undefined);
const openWindow = vi.fn();
/** Whether the page takes the click itself, as one with the listener does. */
let answers = false;
const client = {
  url: 'https://chat.test/#/',
  focus: vi.fn(),
  navigate: vi.fn(),
  postMessage: vi.fn((_message: unknown, ports: MessagePort[]) => {
    if (answers) ports[0].postMessage(true);
  }),
};
let windows: (typeof client)[] = [];

beforeAll(async () => {
  vi.stubGlobal('self', {
    __WB_MANIFEST: [],
    addEventListener: (type: string, listener: (event: unknown) => void) => listeners.set(type, listener),
    navigator: { setAppBadge: vi.fn(), clearAppBadge },
    location: { origin: 'https://chat.test' },
    clients: { matchAll: async () => windows, openWindow },
  });
  await import('../../sw-custom');
});
afterAll(() => vi.unstubAllGlobals());
beforeEach(() => {
  vi.clearAllMocks();
  windows = [];
  answers = false;
});

async function click(data: Record<string, unknown>) {
  let done: Promise<unknown> = Promise.resolve();
  listeners.get('notificationclick')!({
    action: '',
    notification: { data, close: vi.fn() },
    waitUntil: (work: Promise<unknown>) => (done = work),
  });
  await done;
}

describe('service worker notificationclick', () => {
  // #1479: other messages and friend requests may still count
  it.each([
    [{ notificationId: 'n1', communityId: 'c1', channelId: 'ch1' }, '#/community/c1/channel/ch1'],
    [{ notificationId: 'n2', directMessageGroupId: 'g1' }, '#/direct-messages/g1'],
    [{ type: 'FRIEND_REQUEST', friendshipId: 'f1' }, '#/friends?tab=pending'],
  ])('opens the conversation and leaves the app badge: %o', async (data, hash) => {
    await click(data);

    expect(openWindow).toHaveBeenCalledWith(`https://chat.test/${hash}`);
    expect(clearAppBadge).not.toHaveBeenCalled();
  });

  it('asks the open page to go there, and loads nothing when it answers', async () => {
    windows = [client];
    answers = true;

    await click({ directMessageGroupId: 'g1' });

    expect(client.focus).toHaveBeenCalled();
    expect(client.postMessage).toHaveBeenCalledWith(
      { type: 'OPEN_NOTIFICATION', hash: '#/direct-messages/g1' },
      expect.any(Array),
    );
    expect(client.navigate).not.toHaveBeenCalled();
    expect(openWindow).not.toHaveBeenCalled();
  });

  // `url` is what the document loaded with: the app has moved on by hash since
  it('navigates a page that does not answer, whatever URL it loaded with', async () => {
    windows = [{ ...client, url: 'https://chat.test/#/direct-messages/g1' }];

    await click({ directMessageGroupId: 'g1' });

    expect(client.navigate).toHaveBeenCalledWith('https://chat.test/#/direct-messages/g1');
    expect(openWindow).not.toHaveBeenCalled();
  });

  it('opens a window when the page neither answers nor can be navigated', async () => {
    windows = [client];
    client.navigate.mockRejectedValueOnce(new TypeError('not controlled'));

    await click({ directMessageGroupId: 'g1' });

    expect(openWindow).toHaveBeenCalledWith('https://chat.test/#/direct-messages/g1');
  });
});

/**
 * Two people sharing a browser: the composer drafts and the push subscription follow their owner
 * through the real token store, session teardown, draft hook and startup push sync.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { createTestQueryClient } from '../test-utils';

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
const api = vi.hoisted(() => ({ subscribe: vi.fn() }));
vi.mock('../../api-client/sdk.gen', () => ({
  pushNotificationsControllerSubscribe: api.subscribe,
  pushNotificationsControllerGetVapidPublicKey: async () => ({ data: { enabled: true, publicKey: 'key' } }),
  pushNotificationsControllerGetStatus: async () => ({ data: { enabled: true, subscriptionCount: 0 } }),
  pushNotificationsControllerUnsubscribe: async () => ({}),
}));
const browser = vi.hoisted(() => ({ subscription: null as null | { endpoint: string }, count: 0 }));
function newSubscription() {
  const subscription = {
    endpoint: `https://push.example/${++browser.count}`,
    unsubscribe: async () => {
      if (browser.subscription === subscription) browser.subscription = null;
      return true;
    },
  };
  return subscription;
}
vi.mock('../../utils/pushSubscription', () => ({
  isPushSupported: () => true,
  hasNotificationPermission: () => true,
  usesServerKey: () => true,
  getCurrentPushSubscription: async () => browser.subscription,
  subscribeToPush: async () => (browser.subscription = newSubscription()),
  extractSubscriptionData: (sub: { endpoint: string }) => ({ endpoint: sub.endpoint }),
}));
vi.mock('../../utils/socketSingleton', () => ({ disconnectSocket: vi.fn() }));

import { useComposerDraft } from '../../hooks/useComposerDraft';
import { usePushResync } from '../../hooks/usePushResync';
import { endLocalSession } from '../../utils/endLocalSession';
import { pushReleased } from '../../utils/pushSession';
import { clearTokens, setAccessToken } from '../../utils/tokenService';

const token = (sub: string) => `h.${btoa(JSON.stringify({ sub }))}.s`;

/** `userId` signs in (or their session is restored) and the signed-in tree mounts. */
async function signIn(userId: string) {
  setAccessToken(token(userId));
  const { unmount } = renderHook(() => usePushResync());
  await act(() => new Promise<void>((resolve) => setTimeout(resolve, 0)));
  unmount();
}

/** What the composer of channel c1 shows when it mounts. */
function draft() {
  const { result, unmount } = renderHook(() => useComposerDraft('channel:c1'));
  const text = result.current[0];
  unmount();
  return text;
}

function type(text: string) {
  const { result, unmount } = renderHook(() => useComposerDraft('channel:c1'));
  act(() => result.current[1](text));
  unmount();
}

/** Ann has push on and a half-written message. */
async function annAtWork() {
  browser.subscription = newSubscription();
  db.set('push:lastSyncedUserId', 'ann');
  db.set('push:wantedUserIds', ['ann']);
  await signIn('ann');
  await waitFor(() => expect(api.subscribe).toHaveBeenCalled());
  type('for ann only');
  api.subscribe.mockClear();
}

describe('two users in one browser', () => {
  beforeEach(() => {
    db.clear();
    browser.subscription = null;
    api.subscribe.mockReset().mockResolvedValue({});
  });
  afterEach(() => clearTokens());

  it('Ann does not sign out and Bob signs in: he gets neither her draft nor her notifications', async () => {
    await annAtWork();

    await signIn('bob');

    await waitFor(() => expect(browser.subscription).toBeNull());
    expect(api.subscribe).not.toHaveBeenCalled();
    expect(draft()).toBe('');
  });

  it("Ann signs out in an old tab while Bob is signed in: Bob's push stays", async () => {
    await annAtWork();
    db.set('push:wantedUserIds', ['ann', 'bob']);
    // Bob signs in elsewhere (shared storage), and his sync takes over
    await signIn('bob');
    await waitFor(() => expect(db.get('push:lastSyncedUserId')).toBe('bob'));
    const bobs = browser.subscription;

    // Ann's old tab still holds her token
    setAccessToken(token('ann'));
    endLocalSession(createTestQueryClient(), { signedOut: true });
    await pushReleased();

    expect(browser.subscription).toBe(bobs);
    expect(db.get('push:lastSyncedUserId')).toBe('bob');
  });

  it('Ann signs back in after her session expired: her draft and push are back', async () => {
    await annAtWork();

    endLocalSession(createTestQueryClient()); // the server ended it
    await pushReleased();
    expect(browser.subscription).toBeNull();

    await signIn('ann');

    expect(draft()).toBe('for ann only');
    await waitFor(() => expect(api.subscribe).toHaveBeenCalledTimes(1));
    expect(browser.subscription).not.toBeNull();
  });

  it('her draft is gone once she signs out', async () => {
    await annAtWork();

    endLocalSession(createTestQueryClient(), { signedOut: true });
    await signIn('ann');

    expect(draft()).toBe('');
  });

  it('a draft saved without an owner is dropped', () => {
    sessionStorage.setItem('semaphore:composerDraft:channel:c1', 'from before the update');

    setAccessToken(token('ann'));

    expect(draft()).toBe('');
  });
});

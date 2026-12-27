/**
 * This browser's push subscription ends with the session: on a sign-out (removed on the backend
 * while the session still works, then in the browser), and when the session ended some other way.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import axios from 'axios';
import { createTestQueryClient } from '../test-utils';

const calls = vi.hoisted(() => [] as string[]);
const api = vi.hoisted(() => ({ unsubscribe: vi.fn(), logout: vi.fn() }));
vi.mock('../../api-client/sdk.gen', () => ({
  pushNotificationsControllerUnsubscribe: api.unsubscribe,
  authControllerLogout: api.logout,
}));
const browser = vi.hoisted(() => ({ subscription: null as unknown }));
vi.mock('../../utils/pushSubscription', () => ({
  isPushSupported: () => true,
  getCurrentPushSubscription: async () => browser.subscription,
}));
const deleted = vi.hoisted(() => [] as string[]);
vi.mock('../../utils/swDb', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../utils/swDb')>()),
  swDbSet: vi.fn(),
  swDbDelete: vi.fn(async (key: string) => {
    deleted.push(key);
  }),
}));
vi.mock('../../utils/socketSingleton', () => ({ disconnectSocket: vi.fn() }));

import { signOutSession } from '../../utils/signOutSession';
import { endLocalSession } from '../../utils/endLocalSession';
import { PUSH_RELEASE_TIMEOUT_MS } from '../../utils/pushSession';
import { isServerSignOutOwed } from '../../utils/tokenService';

const unsubscribeInBrowser = vi.fn();
const endpoint = 'https://push.example/this-browser';

const signOut = () =>
  signOutSession({
    queryClient: createTestQueryClient(),
    voiceConnected: false,
    leaveVoice: vi.fn(),
    navigate: vi.fn(),
  });

describe('the push subscription when a session ends', () => {
  beforeEach(() => {
    calls.length = 0;
    deleted.length = 0;
    localStorage.clear();
    browser.subscription = { endpoint, unsubscribe: unsubscribeInBrowser };
    unsubscribeInBrowser.mockReset().mockImplementation(async () => {
      calls.push('browser');
      browser.subscription = null;
      return true;
    });
    api.unsubscribe.mockReset().mockImplementation(async () => {
      calls.push('backend');
      return {};
    });
    api.logout.mockReset().mockImplementation(async () => {
      calls.push('logout');
      return { response: { ok: true, status: 201 } };
    });
  });
  afterEach(() => vi.useRealTimers());

  it('sign-out removes it on the backend and in the browser before logging out, and forgets the markers', async () => {
    await signOut();

    expect(calls).toEqual(['backend', 'browser', 'logout']);
    expect(api.unsubscribe).toHaveBeenCalledWith(expect.objectContaining({ body: { endpoint } }));
    expect(deleted).toEqual(
      expect.arrayContaining(['push:lastSyncedEndpoint', 'push:lastSyncedUserId', 'push:pendingEndpoint']),
    );
  });

  it('runs what has to happen first while the session works, and owes the sign-out only after', async () => {
    const owed: boolean[] = [];
    const navigate = vi.fn();
    await signOutSession({
      queryClient: createTestQueryClient(),
      voiceConnected: false,
      leaveVoice: vi.fn(),
      navigate,
      beforeServerLogout: async () => {
        calls.push('before');
        owed.push(isServerSignOutOwed());
      },
    });
    expect(calls).toEqual(['backend', 'browser', 'before', 'logout']);
    expect(owed).toEqual([false]);
    expect(navigate).toHaveBeenCalledWith('/login');
  });

  it('owes the sign-out while the server has not confirmed it, after that too', async () => {
    api.logout.mockRejectedValue(new TypeError('Failed to fetch'));
    await signOutSession({
      queryClient: createTestQueryClient(),
      voiceConnected: false,
      leaveVoice: vi.fn(),
      navigate: vi.fn(),
      beforeServerLogout: async () => {},
    });
    expect(isServerSignOutOwed()).toBe(true);
  });

  it('says on the login page what had to happen first came to', async () => {
    const navigate = vi.fn();
    await signOutSession({
      queryClient: createTestQueryClient(),
      voiceConnected: false,
      leaveVoice: vi.fn(),
      navigate,
      beforeServerLogout: async () => ({ notice: 'Kept.' }),
    });
    expect(navigate).toHaveBeenCalledWith('/login', { state: { notice: 'Kept.' } });
  });

  it('offline, sign-out still removes it in the browser and completes', async () => {
    api.unsubscribe.mockRejectedValue(new TypeError('Failed to fetch'));
    api.logout.mockRejectedValue(new TypeError('Failed to fetch'));

    await signOut();

    expect(unsubscribeInBrowser).toHaveBeenCalledTimes(1);
    expect(deleted).toContain('push:lastSyncedEndpoint');
  });

  it('a backend that never answers holds sign-out up only briefly, and the request is aborted', async () => {
    vi.useFakeTimers();
    api.unsubscribe.mockReturnValue(new Promise(() => {}));

    const done = signOut();
    await vi.advanceTimersByTimeAsync(PUSH_RELEASE_TIMEOUT_MS);
    await done;

    expect(api.unsubscribe.mock.calls[0][0].signal.aborted).toBe(true);
    expect(calls).toEqual(['browser', 'logout']);
  });

  it('owes the server sign-out from before the push release until the logout is confirmed', async () => {
    let owedDuringRelease = false;
    api.unsubscribe.mockImplementation(async () => {
      // Closing the tab here must not leave the session alive
      owedDuringRelease = isServerSignOutOwed();
      return {};
    });

    await signOut();

    expect(owedDuringRelease).toBe(true);
    expect(isServerSignOutOwed()).toBe(false);
  });

  it('with an expired access token, still logs out, with one from the refresh cookie', async () => {
    api.logout
      .mockResolvedValueOnce({ response: { ok: false, status: 401 } })
      .mockResolvedValueOnce({ response: { ok: false, status: 401 } })
      .mockResolvedValue({ response: { ok: true, status: 201 } });
    const post = vi.spyOn(axios, 'post').mockResolvedValue({ data: { accessToken: 'fresh' } });

    await signOut();

    expect(post).toHaveBeenCalledTimes(1);
    expect(api.logout.mock.calls[api.logout.mock.calls.length - 1][0].headers).toEqual({ Authorization: 'Bearer fresh' });
    expect(isServerSignOutOwed()).toBe(false);
    post.mockRestore();
  });

  it('a session ended elsewhere removes it in the browser, with no request', async () => {
    endLocalSession(createTestQueryClient());

    await vi.waitFor(() => expect(deleted).toContain('push:lastSyncedEndpoint'));
    expect(unsubscribeInBrowser).toHaveBeenCalledTimes(1);
    expect(api.unsubscribe).not.toHaveBeenCalled();
  });
});

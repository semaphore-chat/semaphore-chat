import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { AxiosError, type AxiosResponse } from 'axios';

vi.mock('../../utils/logger', () => ({
  logger: { warn: vi.fn(), error: vi.fn(), dev: vi.fn(), info: vi.fn(), debug: vi.fn() },
}));

const mockPost = vi.fn();
const mockIo = vi.hoisted(() => vi.fn(() => ({ active: true })));
vi.mock('socket.io-client', () => ({ io: mockIo }));

vi.mock('axios', async (importOriginal) => {
  const actual = await importOriginal<typeof import('axios')>();
  return {
    ...actual,
    default: { ...actual.default, post: (...args: unknown[]) => mockPost(...args) },
  };
});

import {
  refreshSession,
  refreshSessionWithRetry,
  refreshToken,
  clearTokens,
  getAccessToken,
  setAccessToken,
  markServerSignOutOwed,
  isServerSignOutOwed,
  onTokenRefreshed,
  SERVER_SIGN_OUT_OWED_KEY,
} from '../../utils/tokenService';
import { getSocketSingleton } from '../../utils/socketSingleton';
import { fakeHomeScreenApp } from '../test-utils/fakeHomeScreenApp';

/** An axios error with an HTTP response of `status`. */
function httpError(status: number): AxiosError {
  return new AxiosError(
    `Request failed with status code ${status}`,
    AxiosError.ERR_BAD_RESPONSE,
    undefined,
    undefined,
    { status, data: {}, statusText: '', headers: {}, config: {} } as AxiosResponse,
  );
}

describe('tokenService refresh outcome', () => {
  beforeEach(() => {
    clearTokens();
    localStorage.clear();
    mockPost.mockReset();
  });

  describe('in a Home Screen app on iOS', () => {
    let restore = () => {};
    beforeEach(() => {
      restore = fakeHomeScreenApp();
      mockPost.mockResolvedValue({ data: { accessToken: 'fresh' } });
    });
    afterEach(() => restore());

    it("sends no refresh on the first start, nor on the next: the cookie is Safari's", async () => {
      await expect(refreshSession()).resolves.toEqual({ status: 'rejected' });
      await expect(refreshSessionWithRetry()).resolves.toEqual({ status: 'rejected' });
      expect(mockPost).not.toHaveBeenCalled();
    });

    it('refreshes once it has signed in itself', async () => {
      await refreshSession();
      setAccessToken('from-login');

      await expect(refreshSession()).resolves.toEqual({ status: 'refreshed', token: 'fresh' });
    });

    it('refreshes as before when the app already had an id (its own session)', async () => {
      localStorage.setItem('semaphore:deviceId:/api', 'from-before-the-update');

      await expect(refreshSession()).resolves.toEqual({ status: 'refreshed', token: 'fresh' });
    });
  });

  describe('while a server sign-out is owed (the logout call failed)', () => {
    it('sends no refresh and reports the session as refused', async () => {
      mockPost.mockResolvedValue({ data: { accessToken: 'old-session' } });
      markServerSignOutOwed();

      await expect(refreshSession()).resolves.toEqual({ status: 'rejected' });
      expect(mockPost).not.toHaveBeenCalled();
      expect(getAccessToken()).toBeNull();
      expect(isServerSignOutOwed()).toBe(true);
    });

    it('a deliberate sign-in (a new access token) clears the flag, and refreshes work again', async () => {
      markServerSignOutOwed();
      setAccessToken('from-login');
      expect(isServerSignOutOwed()).toBe(false);

      mockPost.mockResolvedValue({ data: { accessToken: 'fresh' } });
      await expect(refreshSession()).resolves.toEqual({ status: 'refreshed', token: 'fresh' });
    });
  });

  it('a refresh still running when the tokens are cleared does not bring the session back', async () => {
    let answer!: (value: unknown) => void;
    mockPost.mockReturnValue(new Promise((resolve) => { answer = resolve; }));
    const listener = vi.fn();
    const stop = onTokenRefreshed(listener);
    const running = refreshSession();
    await vi.waitFor(() => expect(mockPost).toHaveBeenCalled());

    clearTokens();
    markServerSignOutOwed();
    answer({ data: { accessToken: 'old-session' } });

    await expect(running).resolves.toEqual({ status: 'unavailable' });
    stop();
    expect(getAccessToken()).toBeNull();
    expect(isServerSignOutOwed()).toBe(true);
    expect(listener).not.toHaveBeenCalled();
  });

  describe('signing out while the page is refreshing its session stays signed out', () => {
    let answer!: (value: unknown) => void;

    async function startRefresh() {
      mockPost.mockReturnValue(new Promise((resolve) => { answer = resolve; }));
      const running = refreshSession();
      await vi.waitFor(() => expect(mockPost).toHaveBeenCalled());
      // Wrapped: an async function would otherwise wait for the answer itself
      return { running };
    }

    it('drops the token, also for the next page load', async () => {
      const listener = vi.fn();
      const stop = onTokenRefreshed(listener);
      const { running } = await startRefresh();

      markServerSignOutOwed();
      answer({ data: { accessToken: 'old-session' } });

      await expect(running).resolves.toEqual({ status: 'rejected' });
      stop();
      expect(getAccessToken()).toBeNull();
      expect(listener).not.toHaveBeenCalled();
      expect(isServerSignOutOwed()).toBe(true);

      // The tab closes before the logout is confirmed; the next one loads
      vi.resetModules();
      const nextPage = await import('../../utils/tokenService');
      mockPost.mockClear();
      await expect(nextPage.refreshSession()).resolves.toEqual({ status: 'rejected' });
      expect(mockPost).not.toHaveBeenCalled();
      expect(nextPage.getAccessToken()).toBeNull();
    });

    it('refuses every caller sharing the refresh', async () => {
      const { running: first } = await startRefresh();
      const second = refreshToken();
      const third = refreshSessionWithRetry();

      markServerSignOutOwed();
      answer({ data: { accessToken: 'old-session' } });

      await expect(Promise.all([first, second, third])).resolves.toEqual([
        { status: 'rejected' },
        null,
        { status: 'rejected' },
      ]);
      expect(mockPost).toHaveBeenCalledTimes(1);
      expect(isServerSignOutOwed()).toBe(true);
    });

    it('holds for a sign-out in another tab, and the socket does not reconnect with the dropped token', async () => {
      setAccessToken('this-tab');
      getSocketSingleton();
      const { auth } = (mockIo.mock.calls[0] as unknown[])[1] as {
        auth: (cb: (data: { token: string }) => void) => void;
      };
      const { running } = await startRefresh();

      // Another tab shares only the stored flag
      localStorage.setItem(SERVER_SIGN_OUT_OWED_KEY, '1');
      answer({ data: { accessToken: 'old-session' } });

      await expect(running).resolves.toEqual({ status: 'rejected' });
      const sent = vi.fn();
      auth(sent);
      expect(sent).toHaveBeenCalledWith(expect.objectContaining({ token: 'Bearer this-tab' }));
      expect(isServerSignOutOwed()).toBe(true);
    });

    it('keeps the token of a sign-in made right after the sign-out', async () => {
      const { running } = await startRefresh();

      markServerSignOutOwed();
      clearTokens();
      setAccessToken('from-login');
      answer({ data: { accessToken: 'old-session' } });

      await running;
      expect(getAccessToken()).toBe('from-login');
      expect(isServerSignOutOwed()).toBe(false);
    });
  });

  it('returns the new token', async () => {
    mockPost.mockResolvedValue({ data: { accessToken: 'fresh' } });

    await expect(refreshSession()).resolves.toEqual({
      status: 'refreshed',
      token: 'fresh',
    });
    expect(getAccessToken()).toBe('fresh');
  });

  it.each([401, 403])('is rejected when the server refuses the session (%i)', async (status) => {
    mockPost.mockRejectedValue(httpError(status));

    await expect(refreshSession()).resolves.toEqual({ status: 'rejected' });
  });

  it.each([500, 502, 503, 429])(
    'is unavailable when the server fails (%i): trying again may work',
    async (status) => {
      mockPost.mockRejectedValue(httpError(status));

      await expect(refreshSession()).resolves.toEqual({ status: 'unavailable' });
    },
  );

  it('is unavailable on a network error (no response)', async () => {
    mockPost.mockRejectedValue(new AxiosError('Network Error', AxiosError.ERR_NETWORK));

    await expect(refreshSession()).resolves.toEqual({ status: 'unavailable' });
  });

  it('shares one request between concurrent callers', async () => {
    mockPost.mockResolvedValue({ data: { accessToken: 'fresh' } });

    const [a, b] = await Promise.all([refreshSession(), refreshToken()]);

    expect(mockPost).toHaveBeenCalledTimes(1);
    expect(a).toEqual({ status: 'refreshed', token: 'fresh' });
    expect(b).toBe('fresh');
  });

  it('refreshToken still resolves null for any failure', async () => {
    mockPost.mockRejectedValue(httpError(503));
    await expect(refreshToken()).resolves.toBeNull();

    mockPost.mockRejectedValue(httpError(401));
    await expect(refreshToken()).resolves.toBeNull();
  });
});

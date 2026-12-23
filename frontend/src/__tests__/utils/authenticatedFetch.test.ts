import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { fetchWithSession } from '../../utils/authenticatedFetch';
import { clearTokens, onAuthFailure, refreshSessionWithRetry } from '../../utils/tokenService';
import { setElectronAPIOverride } from '../../utils/electronBridge';
import { createFakeElectronAPI } from '../test-utils/fakeElectronAPI';
import {
  expiringServer,
  refreshIsRefused,
  refreshIsSlow,
  refreshSucceeds,
  signInWithExpiredToken,
} from '../test-utils/sessionFakes';

vi.mock('../../utils/logger', () => ({
  logger: { warn: vi.fn(), error: vi.fn(), dev: vi.fn(), info: vi.fn(), debug: vi.fn() },
}));

const URL_ = 'http://localhost:3000/api/thing';

describe('fetchWithSession', () => {
  beforeEach(() => {
    localStorage.clear();
    signInWithExpiredToken();
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('refreshes once and repeats the same request with the new token', async () => {
    const server = expiringServer();
    const post = refreshSucceeds();
    const signal = new AbortController().signal;
    const response = await fetchWithSession(URL_, {
      method: 'POST',
      body: 'payload',
      headers: { 'Content-Type': 'application/json' },
      signal,
    });
    expect(response.status).toBe(200);
    expect(post).toHaveBeenCalledTimes(1);
    expect(server).toHaveBeenCalledTimes(2);
    expect(server.mock.calls[1][1]).toEqual({
      method: 'POST',
      body: 'payload',
      signal,
      headers: { 'Content-Type': 'application/json', Authorization: 'Bearer fresh' },
    });
  });

  it('shares one refresh between requests failing at once', async () => {
    const server = expiringServer();
    const post = refreshSucceeds();
    const responses = await Promise.all([1, 2, 3].map(() => fetchWithSession(URL_)));
    expect(responses.map((r) => r.status)).toEqual([200, 200, 200]);
    expect(post).toHaveBeenCalledTimes(1);
    expect(server).toHaveBeenCalledTimes(6);
  });

  it('does not loop when the new token is refused too', async () => {
    const server = expiringServer(() => new Response(null, { status: 401 }));
    const post = refreshSucceeds();
    expect((await fetchWithSession(URL_)).status).toBe(401);
    expect(server).toHaveBeenCalledTimes(2);
    expect(post).toHaveBeenCalledTimes(1);
  });

  it('hands back the 401 when the refresh is refused, without signing out itself', async () => {
    const server = expiringServer();
    refreshIsRefused();
    const failed = vi.fn();
    const unsubscribe = onAuthFailure(failed);
    expect((await fetchWithSession(URL_)).status).toBe(401);
    expect(server).toHaveBeenCalledTimes(1);
    expect(failed).not.toHaveBeenCalled();
    unsubscribe();
  });

  it('gives up at once when aborted during the refresh, and sends nothing more', async () => {
    const server = expiringServer();
    const refresh = refreshIsSlow();
    const controller = new AbortController();
    const request = fetchWithSession(URL_, { signal: controller.signal });
    const outcome = expect(request).rejects.toMatchObject({ name: 'AbortError' });
    await vi.waitFor(() => expect(refresh.post).toHaveBeenCalled());
    controller.abort();
    await outcome;
    expect(server).toHaveBeenCalledTimes(1);
    // Let the shared refresh end, so it isn't left for the next test
    refresh.finish();
    await refreshSessionWithRetry();
  });

  it('refreshes with the stored refresh token in Electron', async () => {
    setElectronAPIOverride(createFakeElectronAPI({ getRefreshToken: vi.fn().mockResolvedValue('stored') }));
    expiringServer();
    const post = refreshSucceeds();
    expect((await fetchWithSession(URL_)).status).toBe(200);
    expect(post.mock.calls[0][1]).toEqual({ refreshToken: 'stored' });
  });

  it('does not refresh after a sign-out', async () => {
    clearTokens();
    const server = expiringServer();
    const post = refreshSucceeds();
    expect((await fetchWithSession(URL_)).status).toBe(401);
    expect(server).toHaveBeenCalledTimes(1);
    expect(post).not.toHaveBeenCalled();
  });
});

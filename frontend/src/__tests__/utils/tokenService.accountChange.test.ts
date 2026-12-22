/** A refresh answering for another account: listeners hear who left, and with none the page reloads. */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';

const token = (sub: string) =>
  `h.${btoa(JSON.stringify({ sub, exp: Math.floor(Date.now() / 1000) + 3600 }))}.s`;

describe('the account changed under this tab', () => {
  // A fresh module each time: callers of an account-changed refresh wait forever
  let tokens: typeof import('../../utils/tokenService');
  beforeEach(async () => {
    vi.resetModules();
    tokens = await import('../../utils/tokenService');
  });
  const originalLocation = window.location;
  const reload = vi.fn();
  afterEach(() => {
    reload.mockReset();
    Object.defineProperty(window, 'location', { configurable: true, value: originalLocation });
  });

  function annTabBobCookie() {
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, origin: originalLocation.origin, href: originalLocation.href, reload },
    });
    tokens.setAccessToken(token('ann'));
    server.use(http.post('*/api/auth/refresh', () => HttpResponse.json({ accessToken: token('bob') })));
    void tokens.refreshSession();
  }

  it('reloads by itself when nothing listens (a page outside AuthGate, like /join)', async () => {
    annTabBobCookie();
    await vi.waitFor(() => expect(reload).toHaveBeenCalledTimes(1));
    expect(tokens.getAccessToken()).toBeNull();
  });

  it('leaves it to a listener, telling it who left', async () => {
    const listener = vi.fn();
    const unsubscribe = tokens.onAccountChanged(listener);
    annTabBobCookie();
    await vi.waitFor(() => expect(listener).toHaveBeenCalledWith('ann'));
    expect(reload).not.toHaveBeenCalled();
    unsubscribe();
  });
});

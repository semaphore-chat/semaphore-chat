/**
 * A tab reloads when the account changed: the tabs share the refresh cookie, so after a sign-in
 * as someone else in another tab, this tab's refresh answers for that account.
 */
import { describe, it, expect, vi, afterEach } from 'vitest';
import { screen } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { renderWithProviders, createTestQueryClient } from '../test-utils';
import { AuthGate } from '../../components/AuthGate';
import {
  getAccessToken,
  onTokenRefreshed,
  refreshSession,
  setAccessToken,
} from '../../utils/tokenService';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
const disconnectSocket = vi.hoisted(() => vi.fn());
vi.mock('../../utils/socketSingleton', () => ({ disconnectSocket }));
vi.mock('../../utils/SocketProvider', () => ({ SocketProvider: () => <div data-testid="signed-in" /> }));

const token = (sub: string, n = 0) =>
  `h.${btoa(JSON.stringify({ sub, n, exp: Math.floor(Date.now() / 1000) + 3600 }))}.s`;

const refreshAnswers = (accessToken: string) =>
  server.use(
    http.post('*/api/auth/refresh', () => HttpResponse.json({ accessToken })),
  );

describe('AuthGate: the account changed under this tab', () => {
  const originalLocation = window.location;
  const reload = vi.fn();
  afterEach(() => {
    Object.defineProperty(window, 'location', { configurable: true, value: originalLocation });
  });

  it('keeps going for the same account; clears and reloads for another', async () => {
    server.use(
      http.get('*/api/onboarding/status', () => HttpResponse.json({ needsSetup: false })),
      http.get('*/api/users/profile', () => HttpResponse.json({ id: 'ann' })),
    );
    setAccessToken(token('ann'));
    const queryClient = createTestQueryClient();
    renderWithProviders(<AuthGate />, { queryClient });
    await screen.findByTestId('signed-in');
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: {
        ...originalLocation,
        origin: originalLocation.origin,
        href: originalLocation.href,
        hash: '#/community/anns-only',
        reload,
      },
    });
    const replaceState = vi.spyOn(window.history, 'replaceState').mockImplementation(() => {});
    const listener = vi.fn();
    onTokenRefreshed(listener);
    sessionStorage.setItem('semaphore:composerDraft:channel:c1', 'half a sentence');
    queryClient.setQueryData(['private'], 'ann only');

    refreshAnswers(token('ann', 1));
    await expect(refreshSession()).resolves.toMatchObject({ status: 'refreshed' });
    expect(reload).not.toHaveBeenCalled();
    expect(sessionStorage.getItem('semaphore:composerDraft:channel:c1')).toBe('half a sentence');
    listener.mockClear();

    refreshAnswers(token('bob'));
    const settled = vi.fn();
    void refreshSession().then(settled);
    await vi.waitFor(() => expect(reload).toHaveBeenCalledTimes(1));

    expect(queryClient.getQueryData(['private'])).toBeUndefined();
    expect(disconnectSocket).toHaveBeenCalled();
    expect(sessionStorage.getItem('semaphore:composerDraft:channel:c1')).toBeNull();
    expect(listener).not.toHaveBeenCalled();
    expect(getAccessToken()).toBeNull();
    // Home, not the previous account's page
    expect(replaceState).toHaveBeenCalledWith(null, '', '#/');
    replaceState.mockRestore();
    // Waiting callers stay waiting until the reload
    expect(settled).not.toHaveBeenCalled();
  });
});

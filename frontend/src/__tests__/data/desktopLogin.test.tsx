/**
 * data/desktopLogin: the phase machine and the approve call behind both desktop sign-in screens.
 * An approval mints a code for the link's challenge and hands the browser to the app's loopback
 * listener; a refusal keeps the confirm form and its error; a broken link never asks the server;
 * cancelling tells the app to stop waiting.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router-dom';
import type { ReactNode } from 'react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient } from '../test-utils';
import { useDesktopLogin, type DesktopLoginOptions } from '../../data/desktopLogin';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  // The mock factory is hoisted above the imports: only a dynamic import can reach the client here.
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const mockLogout = vi.fn();
vi.mock('../../hooks/useLogout', () => ({
  useLogout: () => ({ handleLogout: mockLogout, logoutLoading: false }),
}));

const mockUser = vi.fn();
vi.mock('../../hooks/useCurrentUser', () => ({
  useCurrentUser: () => mockUser(),
}));

const challenge = 'c'.repeat(43);
const state = 's'.repeat(43);
const code = 'k'.repeat(43);
const query = `challenge=${challenge}&state=${state}&port=51234`;

function renderDesktopLogin(search = query, options: DesktopLoginOptions = {}) {
  const redirect = vi.fn();
  const queryClient = createTestQueryClient();
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={[`/desktop-login?${search}`]}>{children}</MemoryRouter>
    </QueryClientProvider>
  );
  const hook = renderHook(() => useDesktopLogin({ redirect, ...options }), { wrapper });
  return { ...hook, redirect };
}

async function typePassword(result: { current: { setPassword(value: string): void } }, value = 'hunter2') {
  await act(async () => {
    result.current.setPassword(value);
  });
}

async function approveAndSettle(result: { current: { approve(): Promise<void> } }) {
  await act(async () => {
    await result.current.approve();
  });
}

describe('useDesktopLogin', () => {
  let authorizeBody: unknown;

  beforeEach(() => {
    mockLogout.mockReset();
    mockUser.mockReturnValue({
      user: { username: 'alice', displayName: 'Alice Liddell' },
      isLoading: false,
    });
    authorizeBody = undefined;
    server.use(
      http.post('http://localhost:3000/api/auth/desktop/authorize', async ({ request }) => {
        authorizeBody = await request.json();
        return HttpResponse.json({ code, expiresInSeconds: 60 });
      }),
    );
  });

  it("on approve, mints a code for the challenge and hands the browser to the app", async () => {
    const { result, redirect } = renderDesktopLogin();

    expect(result.current.params).toEqual({ challenge, state, port: 51234 });
    await typePassword(result);
    await approveAndSettle(result);

    expect(authorizeBody).toEqual({
      codeChallenge: challenge,
      codeChallengeMethod: 'S256',
      password: 'hunter2',
    });
    expect(redirect).toHaveBeenCalledWith(
      `http://127.0.0.1:51234/callback?code=${code}&state=${state}`,
    );
    expect(result.current.phase).toBe('handing-over');
    expect(result.current.error).toBeNull();
  });

  it('a refused approve keeps the confirm form and exposes the error', async () => {
    server.use(
      http.post('http://localhost:3000/api/auth/desktop/authorize', () =>
        HttpResponse.json({ statusCode: 403, message: 'Wrong password' }, { status: 403 }),
      ),
    );
    const { result, redirect } = renderDesktopLogin();

    await typePassword(result);
    await approveAndSettle(result);
    // The mutation's error reaches the render after approve() resolves.
    await waitFor(() => expect(result.current.error).toBeTruthy());

    expect(result.current.phase).toBe('confirm');
    expect(result.current.error).toBeTruthy();
    expect(result.current.wrongPassword).toBe(true);
    expect(result.current.serverMessage).toBe('Wrong password');
    expect(result.current.password).toBe('hunter2');
    expect(redirect).not.toHaveBeenCalled();
  });

  it("a refusal that is not the password carries the server's own message", async () => {
    server.use(
      http.post('http://localhost:3000/api/auth/desktop/authorize', () =>
        HttpResponse.json({ message: 'Sign in again to approve this' }, { status: 401 }),
      ),
    );
    const { result } = renderDesktopLogin();

    await typePassword(result);
    await approveAndSettle(result);
    // The mutation's error reaches the render after approve() resolves.
    await waitFor(() => expect(result.current.error).toBeTruthy());

    expect(result.current.wrongPassword).toBe(false);
    expect(result.current.serverMessage).toBe('Sign in again to approve this');
  });

  it('a broken link has nothing to approve and never calls the server', async () => {
    const { result, redirect } = renderDesktopLogin(`challenge=short&state=${state}&port=51234`);

    expect(result.current.params).toBeNull();
    expect(result.current.canApprove).toBe(false);

    await typePassword(result);
    await approveAndSettle(result);

    expect(authorizeBody).toBeUndefined();
    expect(redirect).not.toHaveBeenCalled();
    expect(result.current.phase).toBe('confirm');
  });

  it('cancel tells the app to stop waiting and moves to the cancelled phase', async () => {
    const { result, redirect } = renderDesktopLogin();

    await act(async () => {
      result.current.cancel();
    });

    expect(redirect).toHaveBeenCalledWith(
      `http://127.0.0.1:51234/callback?error=access_denied&state=${state}`,
    );
    expect(result.current.phase).toBe('cancelled');
  });

  it('signing out to approve as someone else comes back to this same link', async () => {
    const { result } = renderDesktopLogin();

    await act(async () => {
      result.current.notMe();
    });

    expect(mockLogout).toHaveBeenCalledWith({ returnTo: `/desktop-login?${query}` });
  });

  it('cannot approve without the password, and waits for the account to load', async () => {
    const { result } = renderDesktopLogin();
    expect(result.current.canApprove).toBe(false);

    await typePassword(result);
    expect(result.current.canApprove).toBe(true);

    mockUser.mockReturnValue({ user: undefined, isLoading: true });
    const loading = renderDesktopLogin();
    expect(loading.result.current.canApprove).toBe(false);
  });

  it('starts in the phase a story asks for, with its password already typed', async () => {
    const { result } = renderDesktopLogin(query, { initialPhase: 'cancelled', initialPassword: 'p' });

    expect(result.current.phase).toBe('cancelled');
    expect(result.current.password).toBe('p');
    await waitFor(() => expect(result.current.params?.port).toBe(51234));
  });
});

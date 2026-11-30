/**
 * What a failed sign-in was, for the screens to say it: credentials (401), too many attempts
 * (429), the request never reached the server (no status), or the server failed (anything else).
 * Plus useSignIn's session set-up: the tokens it stores after the server accepts a sign-in.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper } from '../test-utils';
import { authErrorKind, useSignIn, type SignIn } from '../../data/auth';
import { setAccessToken, storeElectronRefreshToken } from '../../utils/tokenService';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  // vi.mock factories are hoisted above imports, so this module can only be
  // imported dynamically (the project's other API-client mocks do the same).
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

vi.mock('../../utils/tokenService', () => ({
  setAccessToken: vi.fn(),
  storeElectronRefreshToken: vi.fn(async () => {}),
}));

const loginUrl = 'http://localhost:3000/api/auth/login';

function renderSignIn() {
  return renderHook(() => useSignIn(), {
    wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
  });
}

async function submitSignIn(result: { current: SignIn }) {
  let signedIn: boolean | undefined;
  await act(async () => {
    signedIn = await result.current.submit('alice', 'secret');
  });
  return signedIn;
}

describe('authErrorKind', () => {
  it('401 is a wrong username or password', () => {
    expect(authErrorKind({ statusCode: 401, message: 'Unauthorized' })).toBe('credentials');
  });

  it('429 is too many attempts', () => {
    expect(authErrorKind({ statusCode: 429, message: 'Too Many Requests' })).toBe('rateLimited');
  });

  it('an error with no status never reached the server', () => {
    expect(authErrorKind(new TypeError('Failed to fetch'))).toBe('network');
    expect(authErrorKind(undefined)).toBe('network');
  });

  it('500 (and every other status) is the server failing', () => {
    expect(authErrorKind({ statusCode: 500, message: 'Internal server error' })).toBe('server');
    expect(authErrorKind({ status: 503 })).toBe('server');
  });
});

describe('useSignIn', () => {
  beforeEach(() => {
    vi.mocked(setAccessToken).mockClear();
    vi.mocked(storeElectronRefreshToken).mockClear();
  });

  it('stores the access token and the Electron refresh token the server returns', async () => {
    server.use(
      http.post(loginUrl, () => HttpResponse.json({ accessToken: 'at', refreshToken: 'rt' })),
    );
    const { result } = renderSignIn();

    expect(await submitSignIn(result)).toBe(true);
    expect(setAccessToken).toHaveBeenCalledWith('at');
    expect(storeElectronRefreshToken).toHaveBeenCalledWith('rt');
  });

  it('does not store a refresh token when the response has none', async () => {
    server.use(http.post(loginUrl, () => HttpResponse.json({ accessToken: 'at' })));
    const { result } = renderSignIn();

    expect(await submitSignIn(result)).toBe(true);
    expect(setAccessToken).toHaveBeenCalledWith('at');
    expect(storeElectronRefreshToken).not.toHaveBeenCalled();
  });
});

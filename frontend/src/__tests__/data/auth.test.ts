/**
 * What a failed sign-in was, for the screens to say it: credentials (401), too many attempts
 * (429), the request never reached the server (no status), or the server failed (anything else).
 * Plus useSignIn's session set-up: the tokens it stores after the server accepts a sign-in.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { ErrorCode } from '@semaphore-chat/shared';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper } from '../test-utils';
import { authErrorKind, isResetTokenShape, registrationErrorMessage, safeReturnTo, useAcceptInvite, useForgotPassword, useHasSession, useInvite, useRegister, useResetPassword, useSignIn, validatePassword, validateUsername, type AcceptInvite, type ForgotPassword, type Register, type ResetPassword, type SignIn } from '../../data/auth';
import { getAccessToken, refreshSession, setAccessToken, storeElectronRefreshToken } from '../../utils/tokenService';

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
  getAccessToken: vi.fn(() => null),
  refreshSession: vi.fn(async () => ({ status: 'rejected' })),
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

describe('safeReturnTo', () => {
  it.each([
    // A page of this app, with whatever the app itself put in the query.
    ['/settings', '/settings'],
    // Route matching ignores case: the sign-in pages are refused in any case (#962 review).
    ['/LOGIN', null],
    ['/Register', null],
    ['/Desktop-Login?challenge=x', null],
    // Dot segments match a :param but resolve elsewhere.
    ['/community/../edit', null],
    ['/community/.', null],
    ['/profile/%2e%2e', null],
    // The invite page's "Sign in" link carries its way back (#961).
    ['/join/abc_-12', '/join/abc_-12'],
    ['/join/a/b', null],
    ['/settings?x=1', '/settings?x=1'],
    ['/', '/'],
    ['/community/abc', '/community/abc'],
    ['/community/abc/channel/xyz', '/community/abc/channel/xyz'],
    ['/admin/users', '/admin/users'],
    // Another origin, in every spelling the browser would accept.
    ['//evil.com', null],
    ['/\\evil.com', null],
    ['\\\\evil.com', null],
    ['https://evil.com', null],
    ['javascript:alert(1)', null],
    // Encoded slashes are left encoded: no route, so no destination.
    ['/%2F%2Fevil.com', null],
    // The sign-in flow itself would loop.
    ['/login', null],
    ['/login?x', null],
    ['/login/', null],
    ['/register', null],
    ['/forgot-password', null],
    ['/reset-password#t', null],
    ['/onboarding', null],
    ['/desktop-login?code=x', null],
    // Whitespace and control characters: the URL parser strips some, so none at all.
    ['/ settings', null],
    ['/set\ttings', null],
    ['/set\ntings', null],
    ['/settings\u007f', null],
    // Real origin, not a path this app serves.
    ['/nope-not-a-route', null],
    ['', null],
    [undefined, null],
    [{}, null],
  ])('%j is %j', (value, expected) => {
    expect(safeReturnTo(value)).toBe(expected);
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

describe('registrationErrorMessage', () => {
  it('joins the server’s array of rule messages', () => {
    expect(registrationErrorMessage({ message: ['one', 'two'] })).toBe('one, two');
  });

  it('passes a single message through, and falls back without one', () => {
    expect(registrationErrorMessage({ message: 'Registration failed' })).toBe('Registration failed');
    expect(registrationErrorMessage({})).toBe('Registration failed. Please try again.');
    expect(registrationErrorMessage(undefined)).toBeNull();
  });
});

describe('credential rules', () => {
  it.each([
    ['ab', null],
    ['a'.repeat(32), null],
    ['user_name-1', null],
    ['a', 'Username must be at least 2 characters.'],
    ['a'.repeat(33), 'Username must be at most 32 characters.'],
    ['no spaces', 'Usernames can only contain letters, numbers, underscores, and hyphens.'],
    ['bad!', 'Usernames can only contain letters, numbers, underscores, and hyphens.'],
  ])('validateUsername(%s)', (value, expected) => {
    expect(validateUsername(value)).toBe(expected);
  });

  it.each([
    ['12345678', null],
    ['a'.repeat(128), null],
    ['1234567', 'Password must be at least 8 characters.'],
    ['a'.repeat(129), 'Password must be at most 128 characters.'],
  ])('validatePassword(%s)', (value, expected) => {
    expect(validatePassword(value)).toBe(expected);
  });

  it('counts length by code point, as the server does', () => {
    expect(validatePassword('\u{1F600}'.repeat(4))).toBe('Password must be at least 8 characters.');
    // 200 UTF-16 units, but 100 code points: under the server's 128.
    expect(validatePassword('\u{1F600}'.repeat(100))).toBeNull();
  });
});

describe('isResetTokenShape', () => {
  const token = 'a'.repeat(64);

  it('accepts the server’s 32 random bytes as 64 lowercase hex characters', () => {
    expect(isResetTokenShape(token)).toBe(true);
  });

  it('rejects anything else before a request is made', () => {
    expect(isResetTokenShape('')).toBe(false);
    expect(isResetTokenShape('a'.repeat(63))).toBe(false);
    expect(isResetTokenShape('a'.repeat(65))).toBe(false);
    expect(isResetTokenShape('A'.repeat(64))).toBe(false);
    expect(isResetTokenShape('not-a-token')).toBe(false);
  });
});

const usersUrl = 'http://localhost:3000/api/users';
const forgotUrl = 'http://localhost:3000/api/auth/forgot-password';
const resetUrl = 'http://localhost:3000/api/auth/reset-password';

function renderRegister() {
  return renderHook(() => useRegister(), {
    wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
  });
}

async function submitRegister(result: { current: Register }, code?: string) {
  let outcome: string | undefined;
  await act(async () => {
    outcome = await result.current.submit({
      username: 'alice',
      email: 'alice@example.com',
      password: 'secret-password',
      code,
    });
  });
  return outcome;
}

describe('useRegister', () => {
  beforeEach(() => {
    vi.mocked(setAccessToken).mockClear();
    vi.mocked(storeElectronRefreshToken).mockClear();
  });

  it('registers with the trimmed code, then signs in and stores the session', async () => {
    const bodies: Record<string, unknown>[] = [];
    server.use(
      http.post(usersUrl, async ({ request }) => {
        bodies.push((await request.json()) as Record<string, unknown>);
        return HttpResponse.json({ id: 'u1', username: 'alice' });
      }),
      http.post(loginUrl, () => HttpResponse.json({ accessToken: 'at', refreshToken: 'rt' })),
    );
    const { result } = renderRegister();

    expect(await submitRegister(result, '  INVITE  ')).toBe('signedIn');
    expect(bodies[0]).toMatchObject({
      username: 'alice',
      email: 'alice@example.com',
      password: 'secret-password',
      code: 'INVITE',
    });
    expect(setAccessToken).toHaveBeenCalledWith('at');
    expect(storeElectronRefreshToken).toHaveBeenCalledWith('rt');
  });

  it('leaves the code out when there is none', async () => {
    let body: Record<string, unknown> | undefined;
    server.use(
      http.post(usersUrl, async ({ request }) => {
        body = (await request.json()) as Record<string, unknown>;
        return HttpResponse.json({ id: 'u1' });
      }),
    );
    const { result } = renderRegister();

    expect(await submitRegister(result)).toBe('signedIn');
    expect(body).not.toHaveProperty('code');
  });

  it('reports a failed registration, with the server’s message, and stores nothing', async () => {
    server.use(
      http.post(usersUrl, () =>
        HttpResponse.json(
          { statusCode: 400, message: ['Username is taken', 'Choose another'] },
          { status: 400 },
        ),
      ),
    );
    const { result } = renderRegister();

    expect(await submitRegister(result)).toBe('failed');
    await waitFor(() =>
      expect(result.current.error).toBe('Username is taken, Choose another'),
    );
    expect(setAccessToken).not.toHaveBeenCalled();
  });

  it('reports a failed sign-in after the account was created, storing nothing', async () => {
    server.use(
      http.post(usersUrl, () => HttpResponse.json({ id: 'u1' })),
      http.post(loginUrl, () => HttpResponse.json({ message: 'refused' }, { status: 401 })),
    );
    const { result } = renderRegister();

    expect(await submitRegister(result)).toBe('signInFailed');
    expect(setAccessToken).not.toHaveBeenCalled();
  });
});

function renderForgot() {
  return renderHook(() => useForgotPassword(), {
    wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
  });
}

async function submitForgot(result: { current: ForgotPassword }) {
  let accepted: boolean | undefined;
  await act(async () => {
    accepted = await result.current.submit('alice@example.com');
  });
  return accepted;
}

describe('useForgotPassword', () => {
  it('accepts the server’s answer and sends the email', async () => {
    let body: unknown;
    server.use(
      http.post(forgotUrl, async ({ request }) => {
        body = await request.json();
        return HttpResponse.json({ message: 'ok' });
      }),
    );
    const { result } = renderForgot();

    expect(await submitForgot(result)).toBe(true);
    expect(body).toEqual({ email: 'alice@example.com' });
  });

  it('says too many requests for a 429', async () => {
    server.use(http.post(forgotUrl, () =>
      HttpResponse.json({ statusCode: 429, message: 'slow down' }, { status: 429 }),
    ));
    const { result } = renderForgot();

    expect(await submitForgot(result)).toBe(false);
    await waitFor(() => expect(result.current.error).toBe('rateLimited'));
  });

  it('says the request failed for anything else', async () => {
    server.use(http.post(forgotUrl, () => HttpResponse.error()));
    const { result } = renderForgot();

    expect(await submitForgot(result)).toBe(false);
    await waitFor(() => expect(result.current.error).toBe('failed'));
  });
});

function renderReset() {
  return renderHook(() => useResetPassword(), {
    wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
  });
}

async function submitReset(result: { current: ResetPassword }) {
  let accepted: boolean | undefined;
  await act(async () => {
    accepted = await result.current.submit('a'.repeat(64), 'new-password');
  });
  return accepted;
}

describe('useResetPassword', () => {
  it('sends the token and the new password, and accepts the answer', async () => {
    let body: unknown;
    server.use(
      http.post(resetUrl, async ({ request }) => {
        body = await request.json();
        return HttpResponse.json({ message: 'ok' });
      }),
    );
    const { result } = renderReset();

    expect(await submitReset(result)).toBe(true);
    expect(body).toEqual({ token: 'a'.repeat(64), newPassword: 'new-password' });
  });

  it('calls a 400 an expired or used token', async () => {
    server.use(
      http.post(resetUrl, () =>
        HttpResponse.json(
          { statusCode: 400, message: 'Invalid or expired reset token' },
          { status: 400 },
        ),
      ),
    );
    const { result } = renderReset();

    expect(await submitReset(result)).toBe(false);
    await waitFor(() => expect(result.current.error).toBe('expired'));
  });

  it('calls a 400 with the rule messages a refused password, and keeps them', async () => {
    server.use(
      http.post(resetUrl, () =>
        HttpResponse.json(
          {
            statusCode: 400,
            message: ['Password must be at least 8 characters'],
            errorCode: 'VALIDATION_FAILED',
          },
          { status: 400 },
        ),
      ),
    );
    const { result } = renderReset();

    expect(await submitReset(result)).toBe(false);
    await waitFor(() => expect(result.current.error).toBe('invalid'));
    expect(result.current.message).toBe('Password must be at least 8 characters');
  });

  it('calls anything else a failed request', async () => {
    server.use(http.post(resetUrl, () => HttpResponse.error()));
    const { result } = renderReset();

    expect(await submitReset(result)).toBe(false);
    await waitFor(() => expect(result.current.error).toBe('failed'));
  });
});

function renderHasSession() {
  return renderHook(() => useHasSession(), {
    wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
  });
}

describe('useHasSession', () => {
  beforeEach(() => {
    vi.mocked(getAccessToken).mockReturnValue(null);
    vi.mocked(refreshSession).mockResolvedValue({ status: 'rejected' });
  });

  it('is true at once when a token is already in memory', () => {
    vi.mocked(getAccessToken).mockReturnValue('token');
    const { result } = renderHasSession();

    expect(result.current).toBe(true);
    expect(refreshSession).not.toHaveBeenCalled();
  });

  it('asks for a refresh when memory has none, and turns true when the cookie restores a session', async () => {
    vi.mocked(refreshSession).mockResolvedValue({ status: 'refreshed', token: 'token' });
    const { result } = renderHasSession();

    expect(result.current).toBe(false);
    await waitFor(() => expect(result.current).toBe(true));
    expect(refreshSession).toHaveBeenCalledTimes(1);
  });

  it('stays signed out when the refresh is refused', async () => {
    const { result } = renderHasSession();

    await waitFor(() => expect(refreshSession).toHaveBeenCalled());
    expect(result.current).toBe(false);
  });
});

const publicInviteUrl = 'http://localhost:3000/api/invite/public/:code';
const acceptInviteUrl = 'http://localhost:3000/api/invite/:code/accept';

const usableInvite = {
  code: 'abc123',
  uses: 2,
  maxUses: 10,
  validUntil: '2999-01-01T00:00:00.000Z',
  disabled: false,
  createdBy: { username: 'owner' },
};

function renderInvite(code: string | undefined) {
  return renderHook(() => useInvite(code), {
    wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
  });
}

describe('useInvite', () => {
  it('hands back a usable invite, with no reason against it', async () => {
    server.use(http.get(publicInviteUrl, () => HttpResponse.json(usableInvite)));
    const { result } = renderInvite('abc123');

    await waitFor(() => expect(result.current.pending).toBe(false));
    expect(result.current.invite).toMatchObject({ code: 'abc123', uses: 2, maxUses: 10 });
    expect(result.current.unusable).toBe(false);
    expect(result.current.reason).toBeNull();
  });

  it.each([
    [ErrorCode.INVITE_NOT_FOUND, 'This invite link is invalid or has expired.'],
    [ErrorCode.INVITE_EXPIRED, 'This invite has expired.'],
    [ErrorCode.INVITE_EXHAUSTED, 'This invite has reached its maximum number of uses.'],
    [ErrorCode.INVITE_DISABLED, 'This invite has been disabled.'],
  ])('a refused code (%s) is unusable and says why', async (errorCode, reason) => {
    server.use(
      http.get(publicInviteUrl, () =>
        HttpResponse.json({ statusCode: 404, errorCode, message: reason }, { status: 404 }),
      ),
    );
    const { result } = renderInvite('abc123');

    await waitFor(() => expect(result.current.unusable).toBe(true));
    expect(result.current.invite).toBeUndefined();
    expect(result.current.reason).toBe(reason);
  });

  it('an unknown refusal falls back to the generic reason', async () => {
    server.use(
      http.get(publicInviteUrl, () =>
        HttpResponse.json({ statusCode: 404, message: 'Gone.' }, { status: 404 }),
      ),
    );
    const { result } = renderInvite('abc123');

    await waitFor(() => expect(result.current.unusable).toBe(true));
    expect(result.current.reason).toBe('This invite link is invalid or has expired.');
  });

  it.each([
    ['disabled', { disabled: true }, 'This invite has been disabled.'],
    [
      'used up',
      { uses: 10, maxUses: 10 },
      'This invite has reached its maximum number of uses.',
    ],
  ])(
    'an invite that is %s is unusable even when the server still answers',
    async (_label, overrides, reason) => {
      server.use(http.get(publicInviteUrl, () => HttpResponse.json({ ...usableInvite, ...overrides })));
      const { result } = renderInvite('abc123');

      await waitFor(() => expect(result.current.unusable).toBe(true));
      expect(result.current.invite).toBeUndefined();
      expect(result.current.reason).toBe(reason);
    },
  );

  it('no code asks the server nothing and is unusable', () => {
    const { result } = renderInvite(undefined);

    expect(result.current.unusable).toBe(true);
    expect(result.current.pending).toBe(false);
    expect(result.current.reason).toBeNull();
  });
});

function renderAccept() {
  return renderHook(() => useAcceptInvite(), {
    wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
  });
}

async function submitAccept(result: { current: AcceptInvite }, code = 'abc123') {
  let accepted: Awaited<ReturnType<AcceptInvite['accept']>> | undefined;
  await act(async () => {
    accepted = await result.current.accept(code);
  });
  return accepted;
}

describe('useAcceptInvite', () => {
  it('sends the code and hands back the communities joined', async () => {
    server.use(
      http.post(acceptInviteUrl, () =>
        HttpResponse.json({
          joined: [{ id: 'community-1', name: 'One' }],
          skipped: [],
        }),
      ),
    );
    const { result } = renderAccept();

    const accepted = await submitAccept(result);
    expect(accepted?.joined).toEqual([{ id: 'community-1', name: 'One' }]);
  });

  it('keeps the server’s message when it refuses the invite', async () => {
    server.use(
      http.post(acceptInviteUrl, () =>
        HttpResponse.json(
          { statusCode: 404, message: 'No invite found for the provided code.' },
          { status: 404 },
        ),
      ),
    );
    const { result } = renderAccept();

    expect(await submitAccept(result)).toBeNull();
    await waitFor(() =>
      expect(result.current.error).toBe('No invite found for the provided code.'),
    );
  });

  it('falls back when the request never reached the server', async () => {
    server.use(http.post(acceptInviteUrl, () => HttpResponse.error()));
    const { result } = renderAccept();

    expect(await submitAccept(result)).toBeNull();
    await waitFor(() => expect(result.current.error).toBe('Something went wrong. Try again.'));
  });
});

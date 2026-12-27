/**
 * Signing in with the instance's own provider, on the sign-in screens: the provider button and auto
 * launch (and every case where nothing may start by itself), `/#/oidc`, and approving an app sign-in.
 */
import { StrictMode } from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, cleanup } from '@testing-library/react';
import { Route, Routes, useLocation } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { ErrorCode, MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import type { PublicSettingsResponseDto } from '../../../../api-client/types.gen';
import { server } from '../../../msw/server';
import { renderWithProviders } from '../../../test-utils';
import { KitProvider } from '../../../../kit';
import { LoginScreen } from '../../../../shell/lounge/auth/LoginScreen';
import { OidcScreen } from '../../../../shell/lounge/auth/OidcScreen';
import { DesktopLoginScreen } from '../../../../shell/lounge/auth/DesktopLoginScreen';
import { RegisterScreen } from '../../../../shell/lounge/auth/RegisterScreen';
import { JoinInviteScreen } from '../../../../shell/lounge/auth/JoinInviteScreen';
import { readListProof, rememberAttempt, readApproval, saveApproval, autoLaunchBlocked, blockAutoLaunch } from '../../../../data/oidc';
import { signOutSession } from '../../../../utils/signOutSession';
import type { LoginLocationState } from '../../../../data/auth';
import { clearTokens, getAccessToken } from '../../../../utils/tokenService';

const BASE_URL = 'http://localhost:3000';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const leavePage = vi.hoisted(() => vi.fn());
vi.mock('../../../../utils/leavePage', () => ({ leavePage }));
vi.mock('../../../../hooks/useLogout', () => ({
  useLogout: () => ({ handleLogout: vi.fn(), logoutLoading: false }),
}));
const mockUser = vi.fn();
vi.mock('../../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => mockUser() }));
const refreshSession = vi.hoisted(() => vi.fn());
vi.mock('../../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../../utils/tokenService')>()),
  refreshSession,
}));
vi.mock('../../../../utils/serverSignOut', () => ({ requestServerLogout: vi.fn(async () => true) }));
vi.mock('../../../../utils/socketSingleton', () => ({ disconnectSocket: vi.fn() }));

const challenge = 'c'.repeat(43);
const appState = 's'.repeat(43);
const appLink = `/desktop-login?challenge=${challenge}&state=${appState}&port=51234`;
const viaLink = `${appLink}&via=oidc`;
const flow = 'f'.repeat(43);
const PROVIDER_URL = 'https://id.example/authorize';

const PROVIDER = {
  buttonText: 'Sign in with Authentik',
  autoLaunch: false,
  startUrl: `${window.location.origin}/#/login`,
};

const settings = (over: Partial<PublicSettingsResponseDto> = {}): PublicSettingsResponseDto => ({
  name: 'Semaphore Chat',
  registrationMode: 'OPEN',
  maxFileSizeBytes: 524288000,
  attachmentTypeCaps: { imageBytes: 1, videoBytes: 1, audioBytes: 1, documentBytes: 1 },
  maxMessageLength: MAX_MESSAGE_LENGTH,
  gifSearchEnabled: false,
  passwordResetEnabled: true,
  desktopBrowserLogin: true,
  appBrowserLogin: true,
  deviceLinkNotes: true,
  apiLevel: 1,
  passwordSignIn: true,
  deviceLinkSignIn: true,
  encryptedDms: false,
  oidc: PROVIDER,
  ...over,
});

/** The bodies the server got, by route. */
let calls: Record<string, unknown[]>;

function answer(path: string, body: unknown, status = 200) {
  server.use(
    http.post(`${BASE_URL}/api/${path}`, async ({ request }) => {
      (calls[path] ??= []).push(await request.json().catch(() => null));
      return HttpResponse.json(body as object, { status });
    }),
  );
}

const refusal = (path: string, status: number, errorCode?: string) =>
  answer(path, { statusCode: status, message: 'server words', ...(errorCode ? { errorCode } : {}) }, status);

function serveSettings(value: PublicSettingsResponseDto) {
  server.use(http.get(`${BASE_URL}/api/instance/settings/public`, () => HttpResponse.json(value)));
}

function methods(linked: boolean, hasPassword: boolean) {
  server.use(
    http.get(`${BASE_URL}/api/auth/methods`, () => {
      (calls['auth/methods'] ??= []).push(true);
      return HttpResponse.json({
        hasPassword,
        passwordSignIn: true,
        deviceLinkSignIn: true,
        provider: { buttonText: PROVIDER.buttonText, linked, label: 'alice@example.com' },
      });
    }),
  );
}

function Here() {
  const location = useLocation();
  return <div data-testid="here">{`${location.pathname}${location.search}`}</div>;
}

function render(path: string, state?: LoginLocationState, strict = false) {
  const [pathname, search = ''] = path.split('?');
  const tree = (
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/login" element={<LoginScreen />} />
        <Route path="/oidc" element={<OidcScreen />} />
        <Route path="/register" element={<RegisterScreen />} />
        <Route path="/desktop-login" element={<DesktopLoginScreen redirect={vi.fn()} />} />
        <Route path="/join/:inviteCode" element={<JoinInviteScreen />} />
        <Route path="*" element={<Here />} />
      </Routes>
    </KitProvider>
  );
  return renderWithProviders(strict ? <StrictMode>{tree}</StrictMode> : tree, {
    routerProps: { initialEntries: [{ pathname, search: search && `?${search}`, state }] },
  });
}

const providerButton = () => screen.findByRole('button', { name: PROVIDER.buttonText });
/** Settings are in once the provider button is; effects have run by then. */
const settled = async () => {
  await providerButton();
  await new Promise((resolve) => setTimeout(resolve, 30));
};

beforeEach(() => {
  calls = {};
  sessionStorage.clear();
  clearTokens();
  leavePage.mockReset();
  refreshSession.mockReset().mockResolvedValue({ status: 'refreshed', token: 't' });
  mockUser.mockReturnValue({ user: { username: 'alice', displayName: 'Alice' }, isLoading: false });
  serveSettings(settings());
  answer('auth/oidc/start', { url: PROVIDER_URL, flow });
});
afterEach(cleanup);

describe('the sign-in screen', () => {
  it('looks as before with the provider off, and with an older server', async () => {
    const older: Partial<PublicSettingsResponseDto> = settings();
    delete older.oidc;
    delete older.passwordSignIn;
    for (const value of [settings({ oidc: null }), older as PublicSettingsResponseDto]) {
      serveSettings(value);
      render('/login');
      await screen.findByRole('button', { name: 'Forgot your password?' });
      expect(screen.getByLabelText('Password')).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: PROVIDER.buttonText })).toBeNull();
      cleanup();
    }
  });

  it('offers both, and the button starts the attempt and remembers where to return', async () => {
    const { user } = render('/login', { returnTo: '/friends' });
    await settled();
    expect(screen.getByLabelText('Password')).toBeInTheDocument();
    expect(calls['auth/oidc/start']).toBeUndefined();

    await user.click(await providerButton());

    await waitFor(() => expect(leavePage).toHaveBeenCalledWith(PROVIDER_URL));
    expect(calls['auth/oidc/start']).toEqual([{}]);
    expect(JSON.parse(sessionStorage.getItem(`semaphore:oidc:attempt:${flow}`)!)).toEqual({
      purpose: 'signIn',
      returnTo: '/friends',
    });
  });

  it('with password sign-in off there is no password form, register or forgot link', async () => {
    serveSettings(settings({ passwordSignIn: false }));
    render('/login');
    await settled();
    expect(screen.queryByLabelText('Password')).toBeNull();
    expect(screen.queryByRole('button', { name: /Register/ })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Forgot your password?' })).toBeNull();
  });

  describe('auto launch', () => {
    beforeEach(() => serveSettings(settings({ oidc: { ...PROVIDER, autoLaunch: true } })));

    it('starts by itself, once, also in StrictMode', async () => {
      render('/login', undefined, true);
      await waitFor(() => expect(leavePage).toHaveBeenCalledWith(PROVIDER_URL));
      expect(calls['auth/oidc/start']).toHaveLength(1);
      expect(screen.getByRole('status', { name: 'Taking you to sign in' })).toBeInTheDocument();
    });

    const nothingStarts = async () => {
      await settled();
      expect(calls['auth/oidc/start']).toBeUndefined();
      expect(leavePage).not.toHaveBeenCalled();
    };

    it('not after signing out', async () => {
      await signOutSession({
        queryClient: { clear: vi.fn(), removeQueries: vi.fn(), setQueryData: vi.fn(), cancelQueries: vi.fn() } as never,
        voiceConnected: false,
        leaveVoice: vi.fn(),
        navigate: vi.fn(),
      });
      render('/login');
      await nothingStarts();
    });

    it('not after being signed out with a reason, also on the next visit', async () => {
      render('/login', { signOutReason: 'ACCOUNT_BANNED' });
      await nothingStarts();
      cleanup();
      render('/login');
      await nothingStarts();
    });

    it('not after an attempt that was left or failed (Back from the provider)', async () => {
      render('/login');
      await waitFor(() => expect(leavePage).toHaveBeenCalledTimes(1));
      cleanup();
      leavePage.mockReset();
      calls = {};
      render('/login');
      await nothingStarts();
    });

    it('not after a button press on another page that was left with Back', async () => {
      const { user } = render('/register');
      await user.click(await providerButton());
      await waitFor(() => expect(leavePage).toHaveBeenCalledTimes(1));
      cleanup();
      leavePage.mockReset();
      calls = {};
      render('/login');
      await nothingStarts();
    });

    it('not after a failed return', async () => {
      render(`/oidc?error=${ErrorCode.OIDC_PROVIDER_FAILED}`);
      await screen.findByRole('button', { name: 'Back to sign in' });
      cleanup();
      render('/login');
      await nothingStarts();
    });

    it('not with ?autoLaunch=0', async () => {
      render('/login?autoLaunch=0');
      await nothingStarts();
    });

    it('a start the server refuses leaves the screen with why', async () => {
      refusal('auth/oidc/start', 502, ErrorCode.OIDC_PROVIDER_FAILED);
      render('/login');
      expect(await screen.findByText(/didn't finish the sign-in/)).toBeInTheDocument();
      expect(screen.getByLabelText('Password')).toBeInTheDocument();
    });
  });

  it('on another address than the server, goes to the server first', async () => {
    serveSettings(settings({ oidc: { ...PROVIDER, startUrl: 'https://chat.example.com/#/login' } }));
    const { user } = render('/login', { returnTo: appLink });
    await user.click(await providerButton());
    expect(leavePage).toHaveBeenCalledWith(`https://chat.example.com/#${appLink}`);
    expect(calls['auth/oidc/start']).toBeUndefined();
  });

  it('for an app sign-in (via=oidc) starts at once, with the app’s challenge', async () => {
    render('/login', { returnTo: viaLink });
    await waitFor(() => expect(leavePage).toHaveBeenCalledWith(PROVIDER_URL));
    expect(calls['auth/oidc/start']).toEqual([{ codeChallenge: challenge }]);
  });

  it('an invite page passes its code on to the new account', async () => {
    server.use(
      http.get(`${BASE_URL}/api/invite/public/:code`, () =>
        HttpResponse.json({ code: 'abc', uses: 0, maxUses: null, validUntil: null, disabled: false, createdBy: null }),
      ),
    );
    refreshSession.mockResolvedValue({ status: 'rejected' });
    const { user } = render('/join/abc');
    await user.click(await providerButton());
    await waitFor(() => expect(leavePage).toHaveBeenCalled());
    expect(JSON.parse(sessionStorage.getItem(`semaphore:oidc:attempt:${flow}`)!)).toMatchObject({
      returnTo: '/join/abc',
      inviteCode: 'abc',
    });
  });
});

describe('/oidc', () => {
  const resolve = (body: unknown) => answer('auth/oidc/resolve', body);
  const newAccount = (over: object = {}) =>
    resolve({ status: 'newAccount', canCreate: true, suggestedUsername: 'alice', emailInUse: false, ...over });

  it('signs a linked account in and returns where it was going', async () => {
    resolve({ status: 'signedIn', accessToken: 'tok' });
    rememberAttempt(flow, { purpose: 'signIn', returnTo: '/friends' });
    blockAutoLaunch();
    render(`/oidc?flow=${flow}`, undefined, true);
    expect(await screen.findByTestId('here')).toHaveTextContent('/friends');
    expect(getAccessToken()).toBe('tok');
    expect(autoLaunchBlocked()).toBe(false);
    expect(calls['auth/oidc/resolve']).toEqual([{ flow }]);
  });

  it.each(['//evil.com', 'https://evil.com', '/login', '/\\evil.com'])(
    'never returns to %s',
    async (returnTo) => {
      resolve({ status: 'signedIn', accessToken: 'tok' });
      rememberAttempt(flow, { purpose: 'signIn', returnTo });
      render(`/oidc?flow=${flow}`);
      expect((await screen.findByTestId('here')).textContent).toBe('/');
    },
  );

  it.each([
    [ErrorCode.OIDC_FLOW_EXPIRED, /took too long or was already used/],
    [ErrorCode.OIDC_OFF, /has been turned off/],
    [ErrorCode.OIDC_PROVIDER_FAILED, /didn't finish the sign-in/],
    [ErrorCode.ACCOUNT_BANNED, /is banned/],
  ])('says what to do after %s', async (code, message) => {
    refusal('auth/oidc/resolve', 400, code);
    render(`/oidc?flow=${flow}`);
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.queryByText('server words')).toBeNull();
  });

  it('creates an account with the suggested name, and says when it is taken', async () => {
    newAccount({ label: 'alice@example.com' });
    refusal('auth/oidc/create', 409, ErrorCode.USERNAME_TAKEN);
    rememberAttempt(flow, { purpose: 'signIn', returnTo: '/join/abc', inviteCode: 'abc' });
    const { user } = render(`/oidc?flow=${flow}`);
    expect(await screen.findByLabelText('Username')).toHaveValue('alice');
    await user.click(screen.getByRole('button', { name: 'Create account' }));
    expect(await screen.findByText(/That username is taken/)).toBeInTheDocument();

    answer('auth/oidc/create', { accessToken: 'tok' });
    await user.type(screen.getByLabelText('Username'), '2');
    await user.click(screen.getByRole('button', { name: 'Create account' }));
    // Joined by the invite: nothing left to accept.
    expect((await screen.findByTestId('here')).textContent).toBe('/');
    expect(calls['auth/oidc/create']?.[1]).toEqual({ flow, username: 'alice2', inviteCode: 'abc' });
  });

  it('asks for the existing account first when the email is in use, and can still create', async () => {
    newAccount({ emailInUse: true });
    const { user } = render(`/oidc?flow=${flow}`);
    expect(await screen.findByText(/already uses your email address/)).toBeInTheDocument();
    expect(screen.getByLabelText('Password')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Create a new account instead' }));
    expect(screen.getByRole('button', { name: 'Create account' })).toBeInTheDocument();
  });

  it('with no new accounts, only connects an existing one; a wrong password stays on the page', async () => {
    newAccount({ canCreate: false });
    refusal('auth/oidc/link-existing', 401);
    const { user } = render(`/oidc?flow=${flow}`);
    expect(await screen.findByText(/New accounts can't be made this way/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Create/ })).toBeNull();

    await user.type(screen.getByLabelText('Username'), 'bob');
    await user.type(screen.getByLabelText('Password'), 'nope');
    await user.click(screen.getByRole('button', { name: 'Connect and sign in' }));
    expect(await screen.findByText('Wrong username or password.')).toBeInTheDocument();
    expect(refreshSession).not.toHaveBeenCalled();
  });

  it('confirms a link from settings only on a click', async () => {
    resolve({ status: 'confirmLink', label: 'alice@example.com' });
    answer('auth/oidc/confirm-link', { hasPassword: true, passwordSignIn: true, provider: null });
    rememberAttempt(flow, { purpose: 'link', returnTo: '/settings/sessions' });
    const { user } = render(`/oidc?flow=${flow}`);
    expect(await screen.findByText(/Connect alice@example.com to your account/)).toBeInTheDocument();
    expect(calls['auth/oidc/confirm-link']).toBeUndefined();
    await user.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByTestId('here')).toHaveTextContent('/settings/sessions');
  });

  it('keeps a confirmed sign-in for the sign-in code, and goes back to Sessions', async () => {
    resolve({ status: 'confirmed' });
    rememberAttempt(flow, { purpose: 'confirm', returnTo: '/settings/sessions', codeNonce: 'the-nonce' });
    render(`/oidc?flow=${flow}`);
    expect(await screen.findByTestId('here')).toHaveTextContent('/settings/sessions');
    expect(JSON.parse(sessionStorage.getItem('semaphore:oidc:code-proof')!)).toEqual({ flow, nonce: 'the-nonce' });
  });

  it('keeps a confirmed sign-in for starting encrypted chats over apart from the one for a code', async () => {
    resolve({ status: 'confirmed' });
    rememberAttempt(flow, {
      purpose: 'confirm',
      returnTo: '/settings/sessions',
      codeNonce: 'the-nonce',
      proofFor: 'e2eeList',
    });
    render(`/oidc?flow=${flow}`);
    expect(await screen.findByTestId('here')).toHaveTextContent('/settings/sessions');
    expect(readListProof()).toEqual({ flow, nonce: 'the-nonce' });
    expect(sessionStorage.getItem('semaphore:oidc:code-proof')).toBeNull();
  });

  it('keeps a confirmed sign-in for the app that is waiting', async () => {
    resolve({ status: 'confirmed' });
    methods(true, false);
    rememberAttempt(flow, { purpose: 'confirm', returnTo: viaLink, challenge });
    const { user } = render(`/oidc?flow=${flow}`);
    const approve = await screen.findByRole('button', { name: 'Sign in to the desktop app' });
    expect(readApproval(challenge)).toBe(flow);
    expect(screen.queryByLabelText('Password')).toBeNull();

    answer('auth/desktop/authorize', { code: 'k'.repeat(43), expiresInSeconds: 60 });
    await waitFor(() => expect(approve).toBeEnabled());
    await user.click(approve);
    await screen.findByRole('heading', { name: 'Return to the desktop app' });
    expect(calls['auth/desktop/authorize']).toEqual([
      { codeChallenge: challenge, codeChallengeMethod: 'S256', oidcFlow: flow },
    ]);
    expect(calls['auth/oidc/start-linked']).toBeUndefined();
  });
});

describe('approving an app sign-in', () => {
  const startLinked = () => answer('auth/oidc/start-linked', { url: PROVIDER_URL, flow });

  it('with a linked account and via=oidc, goes to the provider once', async () => {
    methods(true, true);
    startLinked();
    render(viaLink, undefined, true);
    await waitFor(() => expect(leavePage).toHaveBeenCalledWith(PROVIDER_URL));
    expect(calls['auth/oidc/start-linked']).toEqual([{ purpose: 'confirm', codeChallenge: challenge }]);
    cleanup();

    // Back from the provider without an answer: both ways are offered, nothing starts.
    leavePage.mockReset();
    render(viaLink);
    await screen.findByRole('button', { name: PROVIDER.buttonText });
    expect(screen.getByLabelText('Password')).toBeInTheDocument();
    expect(leavePage).not.toHaveBeenCalled();
    expect(calls['auth/oidc/start-linked']).toHaveLength(1);
  });

  it('without via=oidc (an older app) waits for a click', async () => {
    methods(true, false);
    startLinked();
    const { user } = render(appLink);
    const button = await providerButton();
    expect(calls['auth/oidc/start-linked']).toBeUndefined();
    expect(screen.queryByLabelText('Password')).toBeNull();
    await user.click(button);
    await waitFor(() => expect(leavePage).toHaveBeenCalledWith(PROVIDER_URL));
  });

  it('an expired check goes back to proving it anew', async () => {
    methods(true, false);
    saveApproval(flow, challenge);
    refusal('auth/desktop/authorize', 400, ErrorCode.OIDC_FLOW_EXPIRED);
    const { user } = render(appLink);
    const approve = await screen.findByRole('button', { name: 'Sign in to the desktop app' });
    await waitFor(() => expect(approve).toBeEnabled());
    await user.click(approve);
    expect(await screen.findByText(/check has expired/)).toBeInTheDocument();
    expect(await providerButton()).toBeInTheDocument();
    expect(readApproval(challenge)).toBeNull();
  });

  it('an account with no password and no connection is told what to do', async () => {
    methods(false, false);
    render(viaLink);
    expect(await screen.findByText(/Ask an administrator to set a password/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Sign in to the desktop app' })).toBeNull();
    expect(leavePage).not.toHaveBeenCalled();
  });

  it.each([true, false])(
    'with password sign-in off never shows a password field (linked: %s)',
    async (linked) => {
      serveSettings(settings({ passwordSignIn: false }));
      methods(linked, true);
      render(appLink);
      if (linked) await providerButton();
      else await screen.findByText(/Password sign-in is turned off/);
      expect(screen.queryByLabelText('Password')).toBeNull();
      expect(screen.queryByRole('button', { name: 'Sign in to the desktop app' })).toBeNull();
    },
  );

  it('with the provider off asks for the password as before, without asking how', async () => {
    serveSettings(settings({ oidc: null }));
    methods(true, false);
    render(viaLink);
    await screen.findByLabelText('Password');
    expect(screen.queryByRole('button', { name: PROVIDER.buttonText })).toBeNull();
    expect(calls['auth/methods']).toBeUndefined();
  });
});

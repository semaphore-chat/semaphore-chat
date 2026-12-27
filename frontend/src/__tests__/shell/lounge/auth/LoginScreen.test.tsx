/**
 * The Lounge's sign-in screen (shell/lounge/auth/LoginScreen.tsx): every sign-out explanation,
 * every failed sign-in's message, the links the public settings allow, the return-to it navigates
 * to, and that a failed password never reaches the console.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { Route, Routes, useLocation } from 'react-router-dom';
import { http, HttpResponse, type HttpHandler } from 'msw';
import type { PublicSettingsResponseDto } from '../../../../api-client/types.gen';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import { server } from '../../../msw/server';
import { renderWithProviders } from '../../../test-utils';
import { KitProvider } from '../../../../kit';
import { LoginScreen } from '../../../../shell/lounge/auth/LoginScreen';
import { SIGN_OUT_MESSAGES, type LoginLocationState } from '../../../../data/auth';

const BASE_URL = 'http://localhost:3000';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const DEFAULT_SETTINGS: PublicSettingsResponseDto = {
  name: 'Semaphore Chat',
  registrationMode: 'OPEN',
  maxFileSizeBytes: 524288000,
  attachmentTypeCaps: {
    imageBytes: 25 * 1024 * 1024,
    videoBytes: 500 * 1024 * 1024,
    audioBytes: 50 * 1024 * 1024,
    documentBytes: 100 * 1024 * 1024,
  },
  maxMessageLength: MAX_MESSAGE_LENGTH,
  gifSearchEnabled: false,
  passwordResetEnabled: false,
  desktopBrowserLogin: true,
  appBrowserLogin: true,
  deviceLinkNotes: true,
  apiLevel: 1,
  passwordSignIn: true,
  deviceLinkSignIn: true,
  encryptedDms: false,
  oidc: null,
};

const loginFailure = (status: number): HttpHandler =>
  http.post(`${BASE_URL}/api/auth/login`, () =>
    HttpResponse.json({ statusCode: status, message: 'refused' }, { status }),
  );

function Here() {
  const location = useLocation();
  return <div data-testid="here">{`${location.pathname}${location.search}`}</div>;
}

interface RenderLoginOptions {
  state?: LoginLocationState;
  settings?: Partial<PublicSettingsResponseDto>;
  login?: HttpHandler;
}

function renderLogin({ state, settings, login }: RenderLoginOptions = {}) {
  if (settings) {
    server.use(
      http.get(`${BASE_URL}/api/instance/settings/public`, () =>
        HttpResponse.json({ ...DEFAULT_SETTINGS, ...settings }),
      ),
    );
  }
  if (login) {
    server.use(login);
  }
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/login" element={<LoginScreen />} />
        <Route path="*" element={<Here />} />
      </Routes>
    </KitProvider>,
    { routerProps: { initialEntries: [{ pathname: '/login', state }] } },
  );
}

async function signIn(user: UserEvent, password: string) {
  await user.type(screen.getByLabelText('Username'), 'testuser');
  await user.type(screen.getByLabelText('Password'), password);
  await user.click(screen.getByRole('button', { name: 'Sign in' }));
}

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('sign-out reasons', () => {
  it.each(['PASSWORD_CHANGED', 'ACCOUNT_BANNED', 'ACCOUNT_DELETED'] as const)(
    'explains %s',
    async (reason) => {
      renderLogin({ state: { signOutReason: reason } });
      expect(await screen.findByText(SIGN_OUT_MESSAGES[reason]!)).toBeInTheDocument();
    },
  );
});

describe('failed sign-ins', () => {
  it('a wrong username or password says so', async () => {
    const { user } = renderLogin({ login: loginFailure(401) });
    await signIn(user, 'not-the-password');
    expect(await screen.findByText('Wrong username or password.')).toBeInTheDocument();
  });

  it('too many attempts says to wait', async () => {
    const { user } = renderLogin({ login: loginFailure(429) });
    await signIn(user, 'not-the-password');
    expect(
      await screen.findByText('Too many attempts. Wait a few minutes and try again.'),
    ).toBeInTheDocument();
  });

  it("a server it cannot reach says to try again", async () => {
    const { user } = renderLogin({ login: http.post(`${BASE_URL}/api/auth/login`, () => HttpResponse.error()) });
    await signIn(user, 'not-the-password');
    expect(await screen.findByText("Couldn't reach the server. Try again.")).toBeInTheDocument();
  });

  it('a 500 says to try again', async () => {
    const { user } = renderLogin({ login: loginFailure(500) });
    await signIn(user, 'not-the-password');
    expect(await screen.findByText("Couldn't reach the server. Try again.")).toBeInTheDocument();
  });

  it('never puts the password in the console', async () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((method) =>
      vi.spyOn(console, method).mockImplementation(() => {}),
    );
    const password = 'correct-horse-battery-staple-42';
    const { user } = renderLogin({ login: loginFailure(401) });
    await signIn(user, password);
    await screen.findByText('Wrong username or password.');
    const printed = spies
      .flatMap((spy) => spy.mock.calls)
      .map((args) =>
        args.map((arg) => (arg instanceof Error ? `${arg.name}: ${arg.message}` : String(arg))).join(' '),
      )
      .join('\n');
    expect(printed).not.toContain(password);
  });
});

describe('the links', () => {
  it('shows password reset and registration when the settings allow both', async () => {
    renderLogin({ settings: { passwordResetEnabled: true, registrationMode: 'OPEN' } });
    expect(await screen.findByRole('button', { name: 'Forgot your password?' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Need an account? Register' })).toBeInTheDocument();
  });

  it('hides registration when it is closed', async () => {
    renderLogin({ settings: { passwordResetEnabled: true, registrationMode: 'CLOSED' } });
    expect(await screen.findByRole('button', { name: 'Forgot your password?' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Need an account? Register' })).toBeNull();
  });

  it('hides password reset when it is off', async () => {
    renderLogin({ settings: { passwordResetEnabled: false, registrationMode: 'OPEN' } });
    expect(await screen.findByRole('button', { name: 'Need an account? Register' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Forgot your password?' })).toBeNull();
  });
});

describe('signing in', () => {
  it('goes where returnTo says, replacing the sign-in page', async () => {
    const { user } = renderLogin({ state: { returnTo: '/desktop-login?challenge=abc' } });
    await signIn(user, 'correct-password');
    expect(await screen.findByTestId('here')).toHaveTextContent('/desktop-login?challenge=abc');
  });

  it('goes to the page the user was on, replacing the sign-in page', async () => {
    const { user } = renderLogin({ state: { returnTo: '/settings?tab=x' } });
    await signIn(user, 'correct-password');
    expect(await screen.findByTestId('here')).toHaveTextContent('/settings?tab=x');
  });

  it('refuses a returnTo that is not a page of this app', async () => {
    const { user } = renderLogin({ state: { returnTo: '//evil.example/settings' } });
    await signIn(user, 'correct-password');
    expect(await screen.findByTestId('here')).toHaveTextContent(/^\/$/);
  });

  it('goes home without a returnTo', async () => {
    const { user } = renderLogin();
    await signIn(user, 'correct-password');
    expect(await screen.findByTestId('here')).toHaveTextContent(/^\/$/);
  });
});

describe('a notice from the previous screen', () => {
  it('shows the account-created line as information', async () => {
    renderLogin({ state: { notice: 'Account created. Sign in to continue.' } });
    expect(await screen.findByText('Account created. Sign in to continue.')).toBeInTheDocument();
  });
});

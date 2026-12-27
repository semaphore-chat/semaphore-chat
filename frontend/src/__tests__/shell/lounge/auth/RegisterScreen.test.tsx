/**
 * The Lounge's registration screen (shell/lounge/auth/RegisterScreen.tsx): every registration mode,
 * the loading and failed settings requests, the field rules on blur, the server's message, and the
 * two ways out (signed in, or account created but its sign-in failed).
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { Route, Routes, useLocation } from 'react-router-dom';
import { http, HttpResponse, type HttpHandler } from 'msw';
import type { PublicSettingsResponseDto } from '../../../../api-client/types.gen';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import { server } from '../../../msw/server';
import { renderWithProviders } from '../../../test-utils';
import { KitProvider } from '../../../../kit';
import { RegisterScreen } from '../../../../shell/lounge/auth/RegisterScreen';
import { getAccessToken, clearTokens } from '../../../../utils/tokenService';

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
  passwordResetEnabled: true,
  desktopBrowserLogin: true,
  appBrowserLogin: true,
  deviceLinkNotes: true,
  apiLevel: 1,
  passwordSignIn: true,
  deviceLinkSignIn: true,
  encryptedDms: false,
  oidc: null,
};

function Here() {
  const location = useLocation();
  const notice = (location.state as { notice?: string } | null)?.notice ?? '';
  return <div data-testid="here">{`${location.pathname}|${notice}`}</div>;
}

function settings(mode: PublicSettingsResponseDto['registrationMode']): HttpHandler {
  return http.get(`${BASE_URL}/api/instance/settings/public`, () =>
    HttpResponse.json({ ...DEFAULT_SETTINGS, registrationMode: mode }),
  );
}

const settingsFailed = http.get(`${BASE_URL}/api/instance/settings/public`, () =>
  HttpResponse.json({ message: 'boom' }, { status: 500 }),
);

const settingsHanging = http.get(
  `${BASE_URL}/api/instance/settings/public`,
  async () => {
    await new Promise(() => {});
  },
);

interface RenderRegisterOptions {
  settings?: HttpHandler;
  register?: HttpHandler;
  login?: HttpHandler;
}

function renderRegister({ settings: settingsHandler, register, login }: RenderRegisterOptions = {}) {
  server.use(settingsHandler ?? settings('OPEN'));
  if (register) server.use(register);
  if (login) server.use(login);
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/register" element={<RegisterScreen />} />
        <Route path="/login" element={<Here />} />
        <Route path="/" element={<Here />} />
        <Route path="*" element={<Here />} />
      </Routes>
    </KitProvider>,
    { routerProps: { initialEntries: ['/register'] } },
  );
}

async function fillRegister(
  user: UserEvent,
  { username = 'newuser', password = 'long-enough-password', code }: { username?: string; password?: string; code?: string } = {},
) {
  await user.type(await screen.findByLabelText('Username'), username);
  await user.type(screen.getByLabelText('Email'), 'new@example.com');
  await user.type(screen.getByLabelText('Password'), password);
  await user.type(screen.getByLabelText('Confirm password'), password);
  if (code) await user.type(screen.getByLabelText(/^Invite code/), code);
  await user.click(screen.getByRole('button', { name: 'Register' }));
}

beforeEach(() => {
  clearTokens();
  localStorage.clear();
});

describe('the settings', () => {
  it('shows a spinner in the card while they load, and no form', () => {
    renderRegister({ settings: settingsHanging });
    expect(screen.getByRole('status', { name: 'Loading registration settings' })).toBeInTheDocument();
    expect(screen.queryByLabelText('Username')).toBeNull();
  });

  it('a failed request is invite-only, as the classic page treats it', async () => {
    renderRegister({ settings: settingsFailed });
    expect(await screen.findByLabelText('Invite code')).toBeRequired();
    expect(screen.getByText('Ask a member for an invite.')).toBeInTheDocument();
  });

  it('CLOSED: shows the closed card and a way to sign in, with no form', async () => {
    renderRegister({ settings: settings('CLOSED') });
    expect(await screen.findByRole('heading', { name: 'Registration is closed' })).toBeInTheDocument();
    expect(
      screen.getByText('Registration is closed on this server. Ask an administrator for an account.'),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Already have an account? Sign in' })).toBeInTheDocument();
    expect(screen.queryByLabelText('Username')).toBeNull();
  });

  it('INVITE_ONLY: the invite code is required, with the helper', async () => {
    renderRegister({ settings: settings('INVITE_ONLY') });
    expect(await screen.findByLabelText('Invite code')).toBeRequired();
    expect(screen.getByText('Ask a member for an invite.')).toBeInTheDocument();
  });

  it('OPEN: the invite code is optional', async () => {
    renderRegister({ settings: settings('OPEN') });
    const field = await screen.findByLabelText('Invite code (optional)');
    expect(field).not.toBeRequired();
    expect(screen.queryByText('Ask a member for an invite.')).toBeNull();
  });
});

describe('the field rules', () => {
  it('checks the username on blur', async () => {
    const { user } = renderRegister({ settings: settings('OPEN') });
    await user.type(await screen.findByLabelText('Username'), 'a');
    await user.click(screen.getByLabelText('Email'));
    expect(await screen.findByText('Username must be at least 2 characters.')).toBeInTheDocument();

    await user.clear(screen.getByLabelText('Username'));
    await user.type(screen.getByLabelText('Username'), 'bad name');
    await user.click(screen.getByLabelText('Email'));
    expect(
      await screen.findByText('Usernames can only contain letters, numbers, underscores, and hyphens.'),
    ).toBeInTheDocument();
  });

  it('checks the password on blur', async () => {
    const { user } = renderRegister({ settings: settings('OPEN') });
    await user.type(await screen.findByLabelText('Password'), 'short');
    await user.click(screen.getByLabelText('Confirm password'));
    expect(await screen.findByText('Password must be at least 8 characters.')).toBeInTheDocument();
  });

  it('says inline when the confirmation does not match', async () => {
    const { user } = renderRegister({ settings: settings('OPEN') });
    await user.type(await screen.findByLabelText('Password'), 'long-enough-password');
    await user.type(screen.getByLabelText('Confirm password'), 'different-password');
    // The field's reveal button is inside the field; the second tab leaves it.
    await user.tab();
    await user.tab();
    expect(await screen.findByText('Passwords do not match.')).toBeInTheDocument();
  });

  it('clears the mismatch when the password is edited to match', async () => {
    const { user } = renderRegister({ settings: settings('OPEN') });
    await user.type(await screen.findByLabelText('Password'), 'long-enough-password');
    await user.type(screen.getByLabelText('Confirm password'), 'different-password');
    await user.tab();
    await user.tab();
    expect(await screen.findByText('Passwords do not match.')).toBeInTheDocument();

    await user.clear(screen.getByLabelText('Password'));
    await user.type(screen.getByLabelText('Password'), 'different-password');
    expect(screen.queryByText('Passwords do not match.')).toBeNull();
  });

  it('posts, as required', async () => {
    renderRegister({ settings: settings('OPEN') });
    const form = (await screen.findByRole('button', { name: 'Register' })).closest('form');
    expect(form).toHaveAttribute('method', 'post');
  });
});

describe('registering', () => {
  it('sends the trimmed invite code when invite-only', async () => {
    const bodies: Record<string, unknown>[] = [];
    const { user } = renderRegister({
      settings: settings('INVITE_ONLY'),
      register: http.post(`${BASE_URL}/api/users`, async ({ request }) => {
        bodies.push((await request.json()) as Record<string, unknown>);
        return HttpResponse.json({ id: 'u1', username: 'newuser' });
      }),
    });
    await fillRegister(user, { code: '  INVITE  ' });
    await waitFor(() => expect(screen.getByTestId('here')).toHaveTextContent('/|'));
    expect(bodies[0]).toMatchObject({ code: 'INVITE' });
  });

  it('signs in and goes home on success', async () => {
    const { user } = renderRegister({ settings: settings('OPEN') });
    await fillRegister(user);
    await waitFor(() => expect(screen.getByTestId('here')).toHaveTextContent('/|'));
    expect(getAccessToken()).toBe('mock-access-token');
  });

  it('an account made but a failed sign-in goes to sign in with the notice, replacing the form', async () => {
    const { user } = renderRegister({
      settings: settings('OPEN'),
      login: http.post(`${BASE_URL}/api/auth/login`, () =>
        HttpResponse.json({ message: 'refused' }, { status: 401 }),
      ),
    });
    await fillRegister(user);
    expect(await screen.findByTestId('here')).toHaveTextContent(
      '/login|Account created. Sign in to continue.',
    );
    expect(getAccessToken()).toBeNull();
  });

  it("shows the server's message when registration fails", async () => {
    const { user } = renderRegister({
      settings: settings('OPEN'),
      register: http.post(`${BASE_URL}/api/users`, () =>
        HttpResponse.json({ message: 'Username is taken' }, { status: 400 }),
      ),
    });
    await fillRegister(user);
    expect(await screen.findByRole('alert')).toHaveTextContent('Username is taken');
    expect(screen.queryByTestId('here')).toBeNull();
  });

  it('never puts the password in the console', async () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((method) =>
      vi.spyOn(console, method).mockImplementation(() => {}),
    );
    const password = 'correct-horse-battery-staple-42';
    const { user } = renderRegister({
      settings: settings('OPEN'),
      register: http.post(`${BASE_URL}/api/users`, () =>
        HttpResponse.json({ message: 'Username is taken' }, { status: 400 }),
      ),
    });
    await fillRegister(user, { password });
    await screen.findByRole('alert');
    const printed = spies
      .flatMap((spy) => spy.mock.calls)
      .map((args) => args.map(String).join(' '))
      .join('\n');
    expect(printed).not.toContain(password);
  });
});

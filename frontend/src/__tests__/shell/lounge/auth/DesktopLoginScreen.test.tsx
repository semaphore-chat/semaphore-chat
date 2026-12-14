/**
 * The Lounge's desktop sign-in screen (shell/lounge/auth/DesktopLoginScreen.tsx), behind the design
 * preview: a link that cannot work, the account still loading, the confirm form with the warning and
 * the password ask, the server's refusals, the hand-over and the cancelled state.
 *
 * The approve stories go through the real form and the real mock server, so each alert is the one
 * the app shows, not a fixture.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../msw/server';
import { renderWithProviders } from '../../../test-utils';
import { KitProvider } from '../../../../kit';
import { DesktopLoginScreen } from '../../../../shell/lounge/auth/DesktopLoginScreen';

const BASE_URL = 'http://localhost:3000';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  // The mock factory is hoisted above the imports: only a dynamic import can reach the client here.
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const mockLogout = vi.fn();
vi.mock('../../../../hooks/useLogout', () => ({
  useLogout: () => ({ handleLogout: mockLogout, logoutLoading: false }),
}));

const mockUser = vi.fn();
vi.mock('../../../../hooks/useCurrentUser', () => ({
  useCurrentUser: () => mockUser(),
}));

const challenge = 'c'.repeat(43);
const state = 's'.repeat(43);
const code = 'k'.repeat(43);
const query = `challenge=${challenge}&state=${state}&port=51234`;

const approveButton = () => screen.getByRole('button', { name: 'Sign in to the desktop app' });

function renderScreen(
  search = query,
  props: { initialPhase?: 'confirm' | 'handing-over' | 'cancelled'; initialPassword?: string } = {},
) {
  const redirect = vi.fn();
  const result = renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <DesktopLoginScreen redirect={redirect} {...props} />
    </KitProvider>,
    { routerProps: { initialEntries: [`/desktop-login?${search}`] } },
  );
  return { ...result, redirect };
}

describe('DesktopLoginScreen', () => {
  let authorizeBody: unknown;

  beforeEach(() => {
    mockLogout.mockReset();
    mockUser.mockReturnValue({
      user: { username: 'alice', displayName: 'Alice Liddell' },
      isLoading: false,
    });
    authorizeBody = undefined;
    server.use(
      http.post(`${BASE_URL}/api/auth/desktop/authorize`, async ({ request }) => {
        authorizeBody = await request.json();
        return HttpResponse.json({ code, expiresInSeconds: 60 });
      }),
    );
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('a broken link says so and offers nothing to approve', () => {
    const { redirect } = renderScreen(`challenge=short&state=${state}&port=51234`);

    expect(
      screen.getByRole('heading', { name: "This sign-in link doesn't work" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Sign in to the desktop app' })).toBeNull();
    expect(redirect).not.toHaveBeenCalled();
  });

  it('while the account loads, names the wait instead of the account', () => {
    mockUser.mockReturnValue({ user: undefined, isLoading: true });
    renderScreen();

    expect(screen.getByRole('heading', { name: 'Sign in to the desktop app?' })).toBeInTheDocument();
    expect(screen.getByRole('status', { name: 'Loading your account' })).toBeInTheDocument();
    expect(screen.queryByText(/will be signed in as/i)).toBeNull();
    expect(approveButton()).toBeDisabled();
  });

  it('asks before signing the app in, naming the account and the password', () => {
    renderScreen();

    expect(screen.getByRole('heading', { name: 'Sign in to the desktop app?' })).toBeInTheDocument();
    expect(screen.getByText(/will be signed in as/i)).toHaveTextContent(
      'The Semaphore Chat app on this computer will be signed in as Alice Liddell (@alice).',
    );
    expect(screen.getByText(/never continue from a link someone sent you/i)).toBeInTheDocument();
    const password = screen.getByLabelText('Password');
    expect(password).toHaveAttribute('name', 'password');
    expect(password).toHaveAttribute('autocomplete', 'current-password');
    expect(approveButton()).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeInTheDocument();
  });

  it('the form posts, and confirms with the account password', async () => {
    const { user, redirect } = renderScreen();

    await user.type(screen.getByLabelText('Password'), 'hunter2');
    expect(approveButton()).toBeEnabled();
    expect(approveButton()).toHaveAttribute('type', 'submit');
    expect(document.querySelector('form')).toHaveAttribute('method', 'post');
    await user.click(approveButton());

    await waitFor(() =>
      expect(redirect).toHaveBeenCalledWith(
        `http://127.0.0.1:51234/callback?code=${code}&state=${state}`,
      ),
    );
    expect(authorizeBody).toEqual({
      codeChallenge: challenge,
      codeChallengeMethod: 'S256',
      password: 'hunter2',
    });
    expect(
      screen.getByRole('heading', { name: 'Return to the desktop app' }),
    ).toBeInTheDocument();
  });

  it("says so when the account password is wrong, and stays put", async () => {
    server.use(
      http.post(`${BASE_URL}/api/auth/desktop/authorize`, () =>
        HttpResponse.json({ statusCode: 403, message: 'Wrong password' }, { status: 403 }),
      ),
    );
    const { user, redirect } = renderScreen();

    await user.type(screen.getByLabelText('Password'), 'not-the-password{Enter}');

    expect(await screen.findByText("That password isn't right. Try again.")).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Sign in to the desktop app?' })).toBeInTheDocument();
    expect(redirect).not.toHaveBeenCalled();
  });

  it('says the session ended when the server refuses for that reason, without echoing its text', async () => {
    server.use(
      http.post(`${BASE_URL}/api/auth/desktop/authorize`, () =>
        HttpResponse.json(
          { statusCode: 401, message: 'Sign in again to approve this' },
          { status: 401 },
        ),
      ),
    );
    const { user } = renderScreen();

    await user.type(screen.getByLabelText('Password'), 'hunter2');
    await user.click(approveButton());

    expect(
      await screen.findByText(
        'Your session has ended. Sign in again, then start over from the desktop app.',
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText('Sign in again to approve this')).toBeNull();
  });

  it('asks the reader to wait a minute when the server rate-limits the attempt', async () => {
    server.use(
      http.post(`${BASE_URL}/api/auth/desktop/authorize`, () =>
        HttpResponse.json({ statusCode: 429, message: 'ThrottlerException' }, { status: 429 }),
      ),
    );
    const { user } = renderScreen();

    await user.type(screen.getByLabelText('Password'), 'hunter2');
    await user.click(approveButton());

    expect(
      await screen.findByText('Too many attempts. Wait a minute, then try again.'),
    ).toBeInTheDocument();
  });

  it('a request that never reaches the server says so', async () => {
    server.use(
      http.post(`${BASE_URL}/api/auth/desktop/authorize`, () => HttpResponse.error()),
    );
    const { user, redirect } = renderScreen();

    await user.type(screen.getByLabelText('Password'), 'hunter2');
    await user.click(approveButton());

    expect(
      await screen.findByText("Couldn't reach the server. Check your connection and try again."),
    ).toBeInTheDocument();
    expect(redirect).not.toHaveBeenCalled();
  });

  it('any other refusal shows the generic line', async () => {
    server.use(
      http.post(`${BASE_URL}/api/auth/desktop/authorize`, () =>
        HttpResponse.json({ statusCode: 500, message: 'Internal server error' }, { status: 500 }),
      ),
    );
    const { user } = renderScreen();

    await user.type(screen.getByLabelText('Password'), 'hunter2');
    await user.click(approveButton());

    expect(
      await screen.findByText(
        "Couldn't approve the sign-in. Try again, or start over from the desktop app.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText('Internal server error')).toBeNull();
  });

  it('cancel tells the app to stop waiting', async () => {
    const { user, redirect } = renderScreen();

    await user.click(screen.getByRole('button', { name: 'Cancel' }));

    expect(redirect).toHaveBeenCalledWith(
      `http://127.0.0.1:51234/callback?error=access_denied&state=${state}`,
    );
    expect(screen.getByRole('heading', { name: 'Sign-in cancelled' })).toBeInTheDocument();
  });

  it('signing out to use another account comes back to this link', async () => {
    const { user } = renderScreen();

    await user.click(
      screen.getByRole('button', { name: 'Not you? Switch account' }),
    );

    expect(mockLogout).toHaveBeenCalledWith({ returnTo: `/desktop-login?${query}` });
  });

  it('handing over tells the reader to return to the app', () => {
    renderScreen(query, { initialPhase: 'handing-over' });

    expect(
      screen.getByRole('heading', { name: 'Return to the desktop app' }),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText('Password')).toBeNull();
  });

  it('cancelled says the app was not signed in', () => {
    renderScreen(query, { initialPhase: 'cancelled' });

    expect(screen.getByRole('heading', { name: 'Sign-in cancelled' })).toBeInTheDocument();
    expect(screen.getByText(/wasn't signed in/i)).toBeInTheDocument();
  });

  it('never puts the password in the console when approving fails', async () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((method) =>
      vi.spyOn(console, method).mockImplementation(() => {}),
    );
    server.use(
      http.post(`${BASE_URL}/api/auth/desktop/authorize`, () =>
        HttpResponse.json({ statusCode: 403, message: 'Wrong password' }, { status: 403 }),
      ),
    );
    const password = 'correct-horse-battery-staple-42';
    const { user } = renderScreen();

    await user.type(screen.getByLabelText('Password'), password);
    await user.click(approveButton());
    await screen.findByText("That password isn't right. Try again.");

    const printed = spies
      .flatMap((spy) => spy.mock.calls)
      .map((args) =>
        args.map((arg) => (arg instanceof Error ? `${arg.name}: ${arg.message}` : String(arg))).join(' '),
      )
      .join('\n');
    expect(printed).not.toContain(password);
  });

  describe('for the Android app', () => {
    const android = `challenge=${challenge}&state=${state}&return=android`;
    const intent = (query: string) =>
      `intent://sign-in?${query}#Intent;scheme=app.semaphorechat.android;package=app.semaphorechat.android;end`;

    it('names the Android app and the phone', () => {
      renderScreen(android);

      expect(screen.getByRole('heading', { name: 'Sign in to the Android app?' })).toBeInTheDocument();
      expect(screen.getByText(/will be signed in as/i)).toHaveTextContent(
        'The Semaphore Chat app on this phone will be signed in as Alice Liddell (@alice).',
      );
      expect(screen.getByText(/in the Android app yourself/i)).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Sign in to the Android app' })).toBeDisabled();
      expect(screen.queryByRole('button', { name: 'Return to the app' })).toBeNull();
    });

    it('asks for the password, hands the code to the app, then offers Return to the app', async () => {
      const { user, redirect } = renderScreen(android);

      await user.type(screen.getByLabelText('Password'), 'hunter2');
      await user.click(screen.getByRole('button', { name: 'Sign in to the Android app' }));

      await waitFor(() => expect(redirect).toHaveBeenCalledWith(intent(`code=${code}&state=${state}`)));
      expect(authorizeBody).toEqual({
        codeChallenge: challenge,
        codeChallengeMethod: 'S256',
        password: 'hunter2',
      });
      expect(screen.getByRole('heading', { name: 'Return to the app' })).toBeInTheDocument();
      // The code is never written into the page.
      expect(document.body.innerHTML).not.toContain(code);
      await user.click(screen.getByRole('button', { name: 'Return to the app' }));
      expect(redirect).toHaveBeenCalledTimes(2);
      expect(redirect).toHaveBeenLastCalledWith(intent(`code=${code}&state=${state}`));
    });

    it('a refusal names the Android app', async () => {
      server.use(
        http.post(`${BASE_URL}/api/auth/desktop/authorize`, () =>
          HttpResponse.json({ statusCode: 500, message: 'boom' }, { status: 500 }),
        ),
      );
      const { user } = renderScreen(android);

      await user.type(screen.getByLabelText('Password'), 'hunter2');
      await user.click(screen.getByRole('button', { name: 'Sign in to the Android app' }));

      expect(
        await screen.findByText(
          "Couldn't approve the sign-in. Try again, or start over from the Android app.",
        ),
      ).toBeInTheDocument();
    });

    it('cancel hands the refusal to the app and offers no way back', async () => {
      const { user, redirect } = renderScreen(android);

      await user.click(screen.getByRole('button', { name: 'Cancel' }));

      expect(redirect).toHaveBeenCalledWith(intent(`error=access_denied&state=${state}`));
      expect(screen.getByRole('heading', { name: 'Sign-in cancelled' })).toBeInTheDocument();
      expect(screen.getByText("The Android app wasn't signed in. You can go back to the app.")).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Return to the app' })).toBeNull();
    });

    it('a story starting at the hand-over has no code, so no button', () => {
      renderScreen(android, { initialPhase: 'handing-over' });

      expect(screen.getByRole('heading', { name: 'Return to the app' })).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Return to the app' })).toBeNull();
    });
  });
});

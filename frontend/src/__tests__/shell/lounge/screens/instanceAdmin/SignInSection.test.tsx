/**
 * Instance admin > Sign-in (shell/lounge/screens/instanceAdmin/SignInSection.tsx): who sees it, what a save sends,
 * the client secret, the connection check, the changed issuer's warning, and password sign-in off and on.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { NO_SETTINGS_CHROME, SettingsChromeContext } from '../../../../../shell/lounge/screen';
import { copyToClipboard } from '../../../../../utils/clipboard';
import { SignInSection } from '../../../../../shell/lounge/screens/instanceAdmin/SignInSection';
import type { OidcSettingsResponseDto } from '../../../../../api-client/types.gen';

vi.mock('../../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../../../utils/clipboard', () => ({ copyToClipboard: vi.fn() }));

const URL_BASE = 'http://localhost:3000/api/instance/oidc';

const SETTINGS: OidcSettingsResponseDto = {
  enabled: true,
  issuerUrl: 'https://auth.example.com',
  issuer: 'https://auth.example.com',
  clientId: 'semaphore',
  scopes: 'openid email profile',
  buttonText: 'Sign in with Authentik',
  autoRegister: true,
  autoLaunch: false,
  adminClaim: null,
  publicUrl: 'https://chat.example.com',
  publicUrlFromEnvironment: false,
  redirectUri: 'https://chat.example.com/api/auth/oidc/callback',
  hasClientSecret: true,
  clientSecretUnreadable: false,
  passwordSignIn: true,
  youAreLinked: true,
  accountsWithoutPassword: 3,
};

let saves: Record<string, unknown>[];
let current: OidcSettingsResponseDto;

function use(over: Partial<OidcSettingsResponseDto> = {}) {
  current = { ...SETTINGS, ...over };
  server.use(
    http.get(URL_BASE, () => HttpResponse.json(current)),
    http.patch(URL_BASE, async ({ request }) => {
      const body = (await request.json()) as Record<string, unknown>;
      saves.push(body);
      const { clientSecret, ...rest } = body;
      current = { ...current, ...rest, ...(clientSecret ? { hasClientSecret: true } : {}) };
      return HttpResponse.json(current);
    }),
  );
}

const refuse = (status: number, message: string, errorCode?: string) =>
  server.use(http.patch(URL_BASE, () => HttpResponse.json({ statusCode: status, message, errorCode }, { status })));

/** The frame's footer slot, where the unsaved-changes bar goes. */
const chrome = { ...NO_SETTINGS_CHROME, footerTarget: document.body };

const render = (read = true, onBack = vi.fn()) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <SettingsChromeContext.Provider value={chrome}>
        <SignInSection rights={{ read }} onBack={onBack} />
      </SettingsChromeContext.Provider>
    </KitProvider>,
  );

const field = (name: RegExp | string) => screen.getByLabelText(name, { selector: 'input' });
const loaded = () => screen.findByLabelText('Issuer URL', { selector: 'input' });

beforeEach(() => {
  server.use(http.get('http://localhost:3000/api/instance/settings', () => HttpResponse.json({ name: 'S', deviceLinkSignIn: true })));
  saves = [];
  vi.mocked(copyToClipboard).mockReset().mockResolvedValue(undefined);
  use();
});

describe('who sees it', () => {
  it('tells anyone but an owner, and asks the server nothing', async () => {
    const asked = vi.fn();
    server.use(http.get(URL_BASE, () => (asked(), HttpResponse.json(SETTINGS))));
    const onBack = vi.fn();
    const { user } = render(false, onBack);
    expect(screen.getByText('Only an instance owner can change how people sign in.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Back to admin' }));
    expect(onBack).toHaveBeenCalled();
    expect(asked).not.toHaveBeenCalled();
  });

  it('shows loading, then an error with a retry that works', async () => {
    server.use(http.get(URL_BASE, () => HttpResponse.json({}, { status: 500 }), { once: true }));
    const { user } = render();
    expect(screen.getByRole('status', { name: 'Loading sign-in settings' })).toBeInTheDocument();
    await user.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await loaded()).toHaveValue('https://auth.example.com');
  });
});

describe('the form', () => {
  it('never shows the saved secret, and offers no save until something changes', async () => {
    render();
    await loaded();
    expect(field('Client secret')).toHaveValue('');
    expect(screen.getByText('A secret is saved. Leave this empty to keep it.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save changes' })).toBeNull();
  });

  it('sends only what changed, then forgets the typed secret', async () => {
    const { user, queryClient } = render();
    await loaded();
    await user.type(field('Client secret'), 's3cret');
    await user.clear(field('Button text'));
    await user.type(field('Button text'), 'Sign in with Home');
    await user.click(screen.getByRole('switch', { name: /Auto launch/ }));
    expect(screen.getByText('3 unsaved changes')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(saves).toEqual([{ clientSecret: 's3cret', buttonText: 'Sign in with Home', autoLaunch: true }]));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Save changes' })).toBeNull());
    expect(field('Client secret')).toHaveValue('');
    expect(await screen.findByText('Sign-in settings saved')).toBeInTheDocument();
    const cached = queryClient.getMutationCache().getAll().map((entry) => entry.state.variables);
    expect(JSON.stringify(cached)).not.toContain('s3cret');
  });

  it('Reset drops the draft', async () => {
    const { user } = render();
    await loaded();
    await user.type(field('Client ID'), 'x');
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    expect(field('Client ID')).toHaveValue('semaphore');
    expect(screen.queryByRole('button', { name: 'Reset' })).toBeNull();
  });

  it('shows saving while the save runs', async () => {
    server.use(http.patch(URL_BASE, async () => (await delay('infinite'), HttpResponse.json({}))));
    const { user } = render();
    await loaded();
    await user.type(field('Client ID'), 'x');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Reset' })).toBeDisabled());
  });

  it.each([
    [400, 'Enter the issuer, client id and client secret first', undefined],
    [400, 'The provider could not be reached: timed out', 'OIDC_PROVIDER_FAILED'],
  ])('shows a %s refusal in the server’s words and keeps the draft', async (status, message, code) => {
    refuse(status, message, code);
    const { user } = render();
    await loaded();
    await user.type(field('Client ID'), 'x');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(field('Client ID')).toHaveValue('semaphorex');
  });

  it('a new issuer warns about accounts without a password and needs the secret again', async () => {
    const { user } = render();
    await loaded();
    await user.type(field('Issuer URL'), '/new');
    expect(screen.getByText('Changing the issuer disconnects every account')).toBeInTheDocument();
    expect(screen.getByText(/3 accounts have no password and need one set/)).toBeInTheDocument();
    expect(screen.getByText('Enter the client secret again for a new issuer.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
    await user.type(field('Client secret'), 'again');
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeEnabled();
  });

  it('says one account in the singular, and does not warn a server with no issuer yet', async () => {
    use({ accountsWithoutPassword: 1 });
    const first = render();
    await loaded();
    await first.user.type(field('Issuer URL'), '/new');
    expect(screen.getByText(/1 account has no password and needs one set/)).toBeInTheDocument();
    first.unmount();
    use({ issuerUrl: '', hasClientSecret: false, enabled: false });
    const second = render();
    await loaded();
    await second.user.type(field('Issuer URL'), 'https://a.example');
    expect(screen.queryByText('Changing the issuer disconnects every account')).toBeNull();
  });

  it('refuses a scope without openid and an empty button text', async () => {
    const { user } = render();
    await loaded();
    await user.clear(field('Scope'));
    await user.type(field('Scope'), 'email');
    expect(screen.getByText('The scope must include openid.')).toBeInTheDocument();
    await user.clear(field('Button text'));
    expect(screen.getByText('Give the button a text.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
  });

  it('copies the redirect URI and the server command', async () => {
    const { user } = render();
    await loaded();
    await user.click(screen.getByRole('button', { name: 'Copy redirect URI' }));
    expect(copyToClipboard).toHaveBeenLastCalledWith(SETTINGS.redirectUri);
    await user.click(screen.getByRole('button', { name: 'Copy Docker command' }));
    expect(copyToClipboard).toHaveBeenLastCalledWith('docker compose exec backend semaphore-admin enable-password-login');
    vi.mocked(copyToClipboard).mockRejectedValueOnce(new Error('denied'));
    await user.click(screen.getByRole('button', { name: 'Copy Kubernetes command' }));
    expect(await screen.findByText(/Couldn't copy the Kubernetes command/)).toBeInTheDocument();
  });

  it('locks the public address the environment sets, and warns of an unreadable secret', async () => {
    use({ publicUrlFromEnvironment: true, clientSecretUnreadable: true, hasClientSecret: false, redirectUri: null });
    render();
    await loaded();
    expect(field('Public address of this server')).toBeDisabled();
    expect(screen.getByText(/JWT_SECRET changed/)).toBeInTheDocument();
    expect(screen.getByText('Save the public address to get it.')).toBeInTheDocument();
  });
});

describe('Check connection', () => {
  const check = (body: object, status = 200) =>
    server.use(http.post(`${URL_BASE}/check`, () => HttpResponse.json(body, { status })));
  const press = async () => {
    const view = render();
    await loaded();
    await view.user.click(screen.getByRole('button', { name: 'Check connection' }));
    return view;
  };

  it('sends the typed issuer and says it answered', async () => {
    let sent: unknown;
    server.use(
      http.post(`${URL_BASE}/check`, async ({ request }) => {
        sent = await request.json();
        return HttpResponse.json({ ok: true, issuer: 'https://auth.example.com', reportsAuthTime: true });
      }),
    );
    await press();
    expect(await screen.findByText('The provider answered')).toBeInTheDocument();
    expect(sent).toEqual({ issuerUrl: 'https://auth.example.com' });
    expect(screen.queryByText(/doesn't say when someone signed in/)).toBeNull();
  });

  it('mentions a provider that reports no sign-in time', async () => {
    check({ ok: true, issuer: 'https://auth.example.com', reportsAuthTime: false });
    await press();
    expect(await screen.findByText(/doesn't say when someone signed in/)).toBeInTheDocument();
  });

  it('shows why it failed, and drops the answer when the issuer changes', async () => {
    check({ ok: false, error: 'The address could not be found' });
    const { user } = await press();
    expect(await screen.findByText('The address could not be found')).toBeInTheDocument();
    await user.type(field('Issuer URL'), 'x');
    expect(screen.queryByText('The address could not be found')).toBeNull();
  });

  it('says when the request itself fails', async () => {
    check({ message: 'Enter the issuer URL first' }, 400);
    await press();
    expect(await screen.findByText('Enter the issuer URL first')).toBeInTheDocument();
  });

  it('shows it is running', async () => {
    server.use(http.post(`${URL_BASE}/check`, async () => (await delay('infinite'), HttpResponse.json({}))));
    await press();
    expect(screen.getByRole('button', { name: /Check connection/ })).toHaveAttribute('aria-busy', 'true');
  });
});

describe('password sign-in', () => {
  const offButton = () => screen.getByRole('button', { name: 'Turn off password sign-in' });

  it('asks first, then turns it off and offers to turn it on again', async () => {
    const { user } = render();
    await loaded();
    await user.click(offButton());
    const dialog = await screen.findByRole('dialog', { name: 'Turn off password sign-in?' });
    expect(saves).toEqual([]);
    await user.click(within(dialog).getByRole('button', { name: 'Turn off password sign-in' }));
    await waitFor(() => expect(saves).toEqual([{ passwordSignIn: false }]));
    await user.click(await screen.findByRole('button', { name: 'Turn on password sign-in' }));
    await waitFor(() => expect(saves).toEqual([{ passwordSignIn: false }, { passwordSignIn: true }]));
    expect(await screen.findByRole('button', { name: 'Turn off password sign-in' })).toBeEnabled();
  });

  it.each([
    ['Enter the issuer, client id and client secret first', undefined],
    ['The provider could not be reached: timed out', 'OIDC_PROVIDER_FAILED'],
  ])('keeps the question open with the refusal "%s"', async (message, code) => {
    refuse(400, message, code);
    const { user } = render();
    await loaded();
    await user.click(offButton());
    const dialog = await screen.findByRole('dialog', { name: 'Turn off password sign-in?' });
    await user.click(within(dialog).getByRole('button', { name: 'Turn off password sign-in' }));
    expect(await within(dialog).findByText(message)).toBeInTheDocument();
  });

  it('says when turning it back on fails', async () => {
    use({ passwordSignIn: false });
    refuse(409, 'The settings changed while you were saving. Try again.');
    const { user } = render();
    await loaded();
    await user.click(screen.getByRole('button', { name: 'Turn on password sign-in' }));
    expect(await screen.findByText('The settings changed while you were saving. Try again.')).toBeInTheDocument();
  });

  it('is blocked until the provider is on', async () => {
    use({ enabled: false });
    render();
    await loaded();
    expect(offButton()).toBeDisabled();
    expect(screen.getByText('Turn on sign-in with your provider and save it first.')).toBeInTheDocument();
  });

  it('is blocked until the owner is connected, with the way there', async () => {
    use({ youAreLinked: false });
    render();
    await loaded();
    expect(offButton()).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Connect your account' })).toBeInTheDocument();
  });

  it('is blocked until the owner has signed in with the settings as they are', async () => {
    use({ youHaveSignedInWithIt: false });
    render();
    await loaded();
    expect(offButton()).toBeDisabled();
    expect(screen.getByText('Sign in once with your provider first, then turn passwords off.')).toBeInTheDocument();
  });

  it('asks before changing the provider while passwords are off', async () => {
    use({ passwordSignIn: false });
    const { user } = render();
    await loaded();
    await user.type(field('Client ID'), 'x');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    const dialog = await screen.findByRole('dialog', { name: 'Change the provider while password sign-in is off?' });
    expect(saves).toEqual([]);
    await user.click(within(dialog).getByRole('button', { name: 'Save the change' }));
    await waitFor(() => expect(saves).toEqual([expect.objectContaining({ confirmProviderChange: true })]));
  });

  it('saves other changes without asking while passwords are off', async () => {
    use({ passwordSignIn: false });
    const { user } = render();
    await loaded();
    await user.type(field('Button text'), '!');
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(saves).toHaveLength(1));
    expect(saves[0]).not.toHaveProperty('confirmProviderChange');
  });

  it('says while unencrypted providers are allowed', async () => {
    use({ insecureHttpAllowed: true });
    render();
    await loaded();
    expect(screen.getByText('Unencrypted providers are allowed')).toBeInTheDocument();
  });

  it('is blocked while there are unsaved changes', async () => {
    const { user } = render();
    await loaded();
    await user.type(field('Client ID'), 'x');
    expect(offButton()).toBeDisabled();
    expect(screen.getByText('Save or reset your changes first.')).toBeInTheDocument();
  });
});

describe('signing in with a code', () => {
  const SETTINGS_URL = 'http://localhost:3000/api/instance/settings';
  const codeSwitch = () => screen.findByRole('switch', { name: 'Sign in with a code' });

  function instance(deviceLinkSignIn: boolean, patchStatus = 200) {
    let on = deviceLinkSignIn;
    const patched: unknown[] = [];
    server.use(
      http.get(SETTINGS_URL, () => HttpResponse.json({ name: 'S', deviceLinkSignIn: on })),
      http.patch(SETTINGS_URL, async ({ request }) => {
        const body = (await request.json()) as { deviceLinkSignIn: boolean };
        patched.push(body);
        if (patchStatus !== 200) return HttpResponse.json({ statusCode: patchStatus }, { status: patchStatus });
        on = body.deviceLinkSignIn;
        return HttpResponse.json({ name: 'S', deviceLinkSignIn: on });
      }),
    );
    return patched;
  }

  it('turns it off at once, without the form', async () => {
    const patched = instance(true);
    use();
    const { user } = render();
    const toggle = await codeSwitch();
    expect(toggle).toBeChecked();
    await user.click(toggle);
    await waitFor(() => expect(toggle).not.toBeChecked());
    expect(patched).toEqual([{ deviceLinkSignIn: false }]);
    expect(saves).toEqual([]);
  });

  it('stays as it was when the save fails', async () => {
    instance(false, 500);
    use();
    const { user } = render();
    const toggle = await codeSwitch();
    await user.click(toggle);
    expect(await screen.findByText(/Couldn't save the setting|Internal/)).toBeInTheDocument();
    expect(toggle).not.toBeChecked();
  });
});

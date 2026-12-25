/** Settings > Sessions > Sign-in methods (shell/lounge/screens/settings/SignInMethods.tsx). */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { SignInMethods } from '../../../../../shell/lounge/screens/settings/SignInMethods';
import { readAttempt } from '../../../../../data/oidc';
import type { AuthMethodsResponseDto, PublicSettingsResponseDto } from '../../../../../api-client/types.gen';

vi.mock('../../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
const leavePage = vi.hoisted(() => vi.fn());
vi.mock('../../../../../utils/leavePage', () => ({ leavePage }));

const BASE = 'http://localhost:3000/api';

function publicSettings(oidc: PublicSettingsResponseDto['oidc']) {
  server.use(
    http.get(`${BASE}/instance/settings/public`, () => HttpResponse.json({ name: 'S', passwordSignIn: true, oidc })),
  );
}

const provider = (startUrl = `${window.location.origin}/#/login`) => ({
  buttonText: 'Sign in with Authentik',
  autoLaunch: false,
  startUrl,
});

function methods(over: Partial<AuthMethodsResponseDto> = {}, linked = false): AuthMethodsResponseDto {
  return {
    hasPassword: true,
    passwordSignIn: true,
    provider: { buttonText: 'Sign in with Authentik', linked, label: linked ? 'ada@example.com' : null },
    ...over,
  };
}

const answer = (body: AuthMethodsResponseDto) => server.use(http.get(`${BASE}/auth/methods`, () => HttpResponse.json(body)));

const render = () =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <SignInMethods />
    </KitProvider>,
  );

beforeEach(() => {
  leavePage.mockReset();
  sessionStorage.clear();
  publicSettings(provider());
});

const submit = async (user: ReturnType<typeof render>['user'], button: string, password = 'hunter22') => {
  const dialog = await screen.findByRole('dialog');
  await user.type(within(dialog).getByLabelText('Password', { selector: 'input' }), password);
  await user.click(within(dialog).getByRole('button', { name: button }));
  return dialog;
};

describe('SignInMethods', () => {
  it('shows nothing, and asks nothing, without a provider', async () => {
    publicSettings(null);
    const asked = vi.fn();
    server.use(http.get(`${BASE}/auth/methods`, () => (asked(), HttpResponse.json(methods()))));
    const { queryClient } = render();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(screen.queryByText('Sign-in methods')).toBeNull();
    expect(asked).not.toHaveBeenCalled();
  });

  it('shows loading and a failed load with a retry', async () => {
    server.use(http.get(`${BASE}/auth/methods`, () => HttpResponse.json({}, { status: 500 }), { once: true }));
    answer(methods());
    server.use(http.get(`${BASE}/auth/methods`, () => HttpResponse.json({}, { status: 500 }), { once: true }));
    const { user } = render();
    expect(await screen.findByRole('status', { name: 'Loading sign-in methods' })).toBeInTheDocument();
    await user.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Not connected')).toBeInTheDocument();
  });

  it('never says OIDC', async () => {
    answer(methods());
    const { container } = render();
    await screen.findByText('Not connected');
    expect(container.textContent).not.toMatch(/oidc|openid/i);
  });

  it('connects: password, then off to the provider, remembering the way back', async () => {
    answer(methods());
    let sent: unknown;
    server.use(
      http.post(`${BASE}/auth/oidc/start-linked`, async ({ request }) => {
        sent = await request.json();
        return HttpResponse.json({ url: 'https://id.example/authorize', flow: 'f1' });
      }),
    );
    const { user } = render();
    await user.click(await screen.findByRole('button', { name: 'Connect' }));
    await submit(user, 'Continue');
    await waitFor(() => expect(leavePage).toHaveBeenCalledWith('https://id.example/authorize'));
    expect(sent).toEqual({ purpose: 'link', password: 'hunter22' });
    expect(readAttempt('f1')).toEqual({ purpose: 'link', returnTo: '/settings/sessions' });
  });

  it.each([
    [403, undefined, 'Wrong password.'],
    [429, undefined, 'Too many attempts. Wait a few minutes and try again.'],
    [403, 'NO_PASSWORD', 'This account has no password. Ask an administrator to set one.'],
  ])('says why connecting was refused (%s %s)', async (status, errorCode, message) => {
    answer(methods());
    server.use(http.post(`${BASE}/auth/oidc/start-linked`, () => HttpResponse.json({ statusCode: status, errorCode }, { status })));
    const { user } = render();
    await user.click(await screen.findByRole('button', { name: 'Connect' }));
    const dialog = await submit(user, 'Continue');
    expect(await within(dialog).findByText(message)).toBeInTheDocument();
    expect(leavePage).not.toHaveBeenCalled();
  });

  it('goes to the server’s own address first', async () => {
    publicSettings(provider('https://chat.example.com/#/login'));
    answer(methods());
    const { user } = render();
    await user.click(await screen.findByRole('button', { name: 'Connect' }));
    expect(leavePage).toHaveBeenCalledWith('https://chat.example.com/#/settings/sessions');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('disconnects with the password', async () => {
    answer(methods({}, true));
    let sent: unknown;
    server.use(
      http.post(`${BASE}/auth/oidc/unlink`, async ({ request }) => {
        sent = await request.json();
        return HttpResponse.json(methods());
      }),
    );
    const { user } = render();
    expect(await screen.findByText('Connected as ada@example.com')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Disconnect' }));
    await submit(user, 'Disconnect');
    expect(await screen.findByText('Sign-in provider disconnected')).toBeInTheDocument();
    expect(await screen.findByText('Not connected')).toBeInTheDocument();
    expect(sent).toEqual({ password: 'hunter22' });
  });

  it('says so when passwords were turned off meanwhile, and Cancel clears the password', async () => {
    answer(methods({}, true));
    server.use(
      http.post(`${BASE}/auth/oidc/unlink`, () => HttpResponse.json({ statusCode: 403, errorCode: 'PASSWORD_SIGN_IN_OFF' }, { status: 403 })),
    );
    const { user } = render();
    await user.click(await screen.findByRole('button', { name: 'Disconnect' }));
    const dialog = await submit(user, 'Disconnect');
    expect(await within(dialog).findByText(/can't be disconnected/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await user.click(screen.getByRole('button', { name: 'Disconnect' }));
    expect(within(await screen.findByRole('dialog')).getByLabelText('Password', { selector: 'input' })).toHaveValue('');
  });

  it.each([
    [methods({ passwordSignIn: false }, true), /can't be disconnected/, null],
    [methods({ hasPassword: false }, true), /To disconnect it, first ask/, null],
    [methods({ hasPassword: false }), /To connect the provider, first ask/, null],
    [methods({ passwordSignIn: false }), null, 'Connect'],
  ])('offers only what the account may do', async (body, note, button) => {
    answer(body);
    render();
    await screen.findByText('Sign-in provider');
    if (note) expect(screen.getByText(note)).toBeInTheDocument();
    if (button) expect(screen.getByRole('button', { name: button })).toBeInTheDocument();
    else expect(screen.queryByRole('button')).toBeNull();
  });
});

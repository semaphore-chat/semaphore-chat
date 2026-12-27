/** Signing out, Settings > Sessions and starting over, with encrypted chats on. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { E2eeSourceContext } from '../../../../../data/e2eeDevices';
import * as words from '../../../../../data/e2eeDeviceWords';
import { SignOutQuestionHost } from '../../../../../shell/lounge/pieces/signOutConfirm';
import { useSignOutRequest } from '../../../../../shell/lounge/pieces/signOutRequest';
import { SessionsSection } from '../../../../../shell/lounge/screens/settings/SessionsSection';
import {
  createFakeE2ee,
  e2eeDevice,
  e2eeSnapshot,
  THIS_DEVICE,
  type FakeE2ee,
} from '../../../../../stories/fixtures/e2ee';
import { OFF_SNAPSHOT } from '../../../../../e2ee/device/snapshot';

vi.mock('../../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const BASE = 'http://localhost:3000/api';
const row = (id: string, deviceName: string, isCurrent = false) => ({
  id,
  deviceName,
  isCurrent,
  ipAddress: null,
  lastUsedAt: new Date().toISOString(),
  createdAt: new Date().toISOString(),
});
let revoked: string[];

beforeEach(() => {
  revoked = [];
  server.use(
    http.get(`${BASE}/auth/sessions`, () =>
      HttpResponse.json([row('s-this', 'Firefox on Linux', true), row('s-desktop', 'Desktop')]),
    ),
    http.delete(`${BASE}/auth/sessions/:id`, ({ params }) => {
      revoked.push(String(params.id));
      return HttpResponse.json({ message: 'ok' });
    }),
    http.delete(`${BASE}/auth/sessions`, () => {
      revoked.push('others');
      return HttpResponse.json({ message: 'Signed out' });
    }),
    http.get(`${BASE}/auth/methods`, () => HttpResponse.json({ hasPassword: true, passwordSignIn: true, provider: null })),
    http.get(`${BASE}/instance/settings/public`, () => HttpResponse.json({ oidc: null })),
  );
});

const show = (source: FakeE2ee, children: React.ReactNode) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <E2eeSourceContext.Provider value={source}>{children}</E2eeSourceContext.Provider>
    </KitProvider>,
    { withTheme: false },
  );

function Ask() {
  const ask = useSignOutRequest();
  return (
    <button type="button" onClick={ask}>
      Sign out…
    </button>
  );
}

const two = () => e2eeSnapshot({ devices: [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d-desktop', 's-desktop')] });

function signOutOn(source: FakeE2ee) {
  const run = vi.fn(async (leave?: () => Promise<unknown>) => {
    await leave?.();
  });
  const rendered = show(
    source,
    <SignOutQuestionHost run={run}>
      <Ask />
    </SignOutQuestionHost>,
  );
  return { ...rendered, run };
}

describe('signing out', () => {
  const confirm = async (user: ReturnType<typeof signOutOn>['user']) => {
    await user.click(screen.getByRole('button', { name: 'Sign out…' }));
    await user.click(within(await screen.findByRole('alertdialog').catch(() => screen.getByRole('dialog'))).getByRole('button', { name: /^Sign out$/ }));
  };

  it('asks nothing of encrypted chats while they are off', async () => {
    const source = createFakeE2ee(OFF_SNAPSHOT);
    const { user, run } = signOutOn(source);
    await confirm(user);
    await waitFor(() => expect(run).toHaveBeenCalledWith());
    expect(source.taps).toEqual([]);
  });

  it('lets the engine remove this browser when other devices are left', async () => {
    const source = createFakeE2ee(two());
    const { user, run } = signOutOn(source);
    await confirm(user);
    await waitFor(() => expect(run).toHaveBeenCalled());
    await waitFor(() => expect(source.taps).toEqual([['signOut', 'ask']]));
  });

  it.each([
    [words.SIGN_OUT_KEEP, []],
    [words.SIGN_OUT_DELETE, [['signOut', 'delete']]],
  ])('on the last device offers "%s"', async (button, taps) => {
    const source = createFakeE2ee(e2eeSnapshot());
    const { user, run } = signOutOn(source);
    await user.click(screen.getByRole('button', { name: 'Sign out…' }));
    const dialog = await screen.findByRole('dialog', { name: 'Sign out?' });
    expect(within(dialog).getByText(words.LAST_DEVICE_WARNING)).toBeTruthy();
    expect(run).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: button }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(run).toHaveBeenCalledTimes(1);
    expect(source.taps).toEqual(taps);
  });
});

describe('Settings, Sessions', () => {
  it('takes a device off the list to sign it out, without ending the session itself', async () => {
    const source = createFakeE2ee(two());
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: 'Sign out of Desktop' }));
    await screen.findByText('Signed out of Desktop');
    expect(source.taps).toEqual([['remove', ['d-desktop']]]);
    expect(revoked).toEqual([]);
  });

  it('only ends the session while encrypted chats are off', async () => {
    const source = createFakeE2ee(OFF_SNAPSHOT);
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: 'Sign out of Desktop' }));
    await screen.findByText('Signed out of Desktop');
    expect([source.taps, revoked]).toEqual([[], ['s-desktop']]);
    expect(screen.queryByText(words.RECOVERY_IN_APPS)).toBeNull();
    expect(screen.queryByRole('button', { name: words.NO_DEVICES })).toBeNull();
  });

  it('removes every other device before signing out of all of them', async () => {
    const source = createFakeE2ee(two());
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: 'Sign out of all other devices' }));
    await user.click(await screen.findByRole('button', { name: 'Sign out others' }));
    await waitFor(() => expect(revoked).toEqual(['others']));
    expect(source.taps).toEqual([['remove', ['d-desktop']]]);
  });

  it('signs out nothing when the removal is refused', async () => {
    const source = createFakeE2ee(two(), { answer: { type: 'refused', status: null, code: null } });
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: 'Sign out of all other devices' }));
    await user.click(await screen.findByRole('button', { name: 'Sign out others' }));
    await screen.findByText("Couldn't sign out the other devices. Try again.");
    expect(revoked).toEqual([]);
  });

  it('shows a listed device without a session, with a way to remove it', async () => {
    const source = createFakeE2ee(
      e2eeSnapshot({ devices: [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d-old', null)] }),
    );
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: `Remove ${words.SIGNED_OUT_DEVICE}` }));
    await waitFor(() => expect(source.taps).toEqual([['remove', ['d-old']]]));
  });

  it('sends older messages to another listed device, and names the recovery key', async () => {
    const source = createFakeE2ee(two());
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: words.sendOlderTo('Desktop') }));
    expect(source.taps).toEqual([['history', 'd-desktop']]);
    expect(screen.getByText(words.RECOVERY_IN_APPS)).toBeTruthy();
  });

  it('starts over from a waiting browser with the password, warning when something is lost', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ phase: 'waiting', devices: [] }), {
      startOver: { type: 'refused', status: 403, code: null },
    });
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: words.NO_DEVICES }));
    const dialog = await screen.findByRole('dialog', { name: 'Start over?' });
    await within(dialog).findByText(words.CANT_BE_BROUGHT_BACK);
    await user.type(within(dialog).getByLabelText('Password'), 'nope');
    await user.click(within(dialog).getByRole('button', { name: 'Start over' }));
    await within(dialog).findByText('Wrong password');
    expect(source.taps).toEqual([['startOver', null], ['startOver', { password: 'nope' }]]);
  });

  it('leaves the warning out when nothing was ever sealed', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ phase: 'waiting', devices: [] }), { warn: false });
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: words.NO_DEVICES }));
    const dialog = await screen.findByRole('dialog', { name: 'Start over?' });
    await within(dialog).findByLabelText('Password');
    expect(within(dialog).queryByText(words.CANT_BE_BROUGHT_BACK)).toBeNull();
  });
});

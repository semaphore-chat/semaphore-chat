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
  e2eeRecovery,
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
    await waitFor(() => expect(source.taps).toEqual([['signOut', 'check'], ['signOut', 'ask']]));
  });

  it.each([
    ['last_device', words.LAST_DEVICE_WARNING],
    ['sending_history', words.OLDER_STILL_SENDING],
  ] as const)('asks what the server’s list says has to be asked: %s', async (type, warning) => {
    const source = createFakeE2ee(two(), { check: { type } });
    const { user, run } = signOutOn(source);
    await confirm(user);
    const dialog = await screen.findByRole('dialog', { name: 'Sign out?' });
    await within(dialog).findByText(warning);
    expect(run).not.toHaveBeenCalled();
    expect(source.taps).toEqual([['signOut', 'check']]);
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(run).not.toHaveBeenCalled();
  });

  it('asks while older messages are being sent, without asking the server first', async () => {
    const source = createFakeE2ee(
      e2eeSnapshot({
        devices: [e2eeDevice(THIS_DEVICE, 's-this', true), { ...e2eeDevice('d-desktop', 's-desktop'), sendingHistory: true }],
      }),
    );
    const { user, run } = signOutOn(source);
    await user.click(screen.getByRole('button', { name: 'Sign out…' }));
    const dialog = await screen.findByRole('dialog', { name: 'Sign out?' });
    within(dialog).getByText(words.OLDER_STILL_SENDING);
    within(dialog).getByRole('button', { name: 'Cancel' });
    await user.click(within(dialog).getByRole('button', { name: words.SIGN_OUT_KEEP }));
    await waitFor(() => expect(run).toHaveBeenCalledWith(undefined));
    expect(source.taps).toEqual([]);
  });

  it('asks on a browser that was stopped by a start over elsewhere', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ phase: 'stopped', why: 'started_over', devices: [] }));
    const { user, run } = signOutOn(source);
    await user.click(screen.getByRole('button', { name: 'Sign out…' }));
    within(await screen.findByRole('dialog', { name: 'Sign out?' })).getByText(words.MAY_HOLD_ONLY_KEYS);
    expect(run).not.toHaveBeenCalled();
  });

  it.each([
    [{ type: 'keys_kept' }, { notice: words.KEYS_NOT_DELETED }],
    [{ type: 'done' }, undefined],
  ] as const)('hands on to the login page what deleting came to: %j', async (answer, left) => {
    const source = createFakeE2ee(e2eeSnapshot(), { answer });
    const said: unknown[] = [];
    const run = vi.fn(async (leave?: () => Promise<unknown>) => {
      said.push(await leave?.());
    });
    const { user } = show(
      source,
      <SignOutQuestionHost run={run}>
        <Ask />
      </SignOutQuestionHost>,
    );
    await user.click(screen.getByRole('button', { name: 'Sign out…' }));
    await user.click(await screen.findByRole('button', { name: words.SIGN_OUT_DELETE }));
    await waitFor(() => expect(said).toEqual([left]));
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

  it.each([
    [{ type: 'refused', status: 400, code: null }],
    [null],
  ] as const)('ends the other sessions and says they are still listed, on %j', async (answer) => {
    const source = createFakeE2ee(two(), { answer });
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: 'Sign out of all other devices' }));
    await user.click(await screen.findByRole('button', { name: 'Sign out others' }));
    await screen.findByText(words.SIGNED_OUT_SOME_LISTED);
    expect(revoked).toEqual(['others']);
  });

  it.each([
    [{ type: 'refused', status: 400, code: null }, ['s-desktop']],
    [null, ['s-desktop']],
    // The engine ended the session itself
    [{ type: 'session_only' }, []],
  ] as const)('signs one device out and says it is still listed, on %j', async (answer, ended) => {
    const source = createFakeE2ee(two(), { answer });
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: 'Sign out of Desktop' }));
    await screen.findByText(words.signedOutStillListed('Desktop'));
    expect(revoked).toEqual(ended);
    expect(screen.queryByText('Signed out of Desktop')).toBeNull();
  });

  it('takes the others off the list also from a browser that is not listed', async () => {
    const source = createFakeE2ee({ ...two(), phase: 'stopped', why: 'forked' }, { answer: { type: 'session_only' } });
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: 'Sign out of all other devices' }));
    await user.click(await screen.findByRole('button', { name: 'Sign out others' }));
    await screen.findByText(words.SIGNED_OUT_SOME_LISTED);
    expect(source.taps).toEqual([['remove', ['d-desktop']]]);
  });

  it('says it could not remove a signed-out device when only a session could end', async () => {
    const source = createFakeE2ee(
      e2eeSnapshot({ devices: [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d-old', null)] }),
      { answer: { type: 'session_only' } },
    );
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: `Remove ${words.SIGNED_OUT_DEVICE}` }));
    await screen.findByText(words.FAILED);
    expect(screen.queryByText(words.removedDevice)).toBeNull();
  });

  it('shows a listed device without a session, with a way to remove it', async () => {
    const source = createFakeE2ee(
      e2eeSnapshot({ devices: [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d-old', null)] }),
    );
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: `Remove ${words.SIGNED_OUT_DEVICE}` }));
    await waitFor(() => expect(source.taps).toEqual([['remove', ['d-old']]]));
  });

  it('says that older messages are being sent, and takes no press then', async () => {
    const source = createFakeE2ee(
      e2eeSnapshot({
        devices: [e2eeDevice(THIS_DEVICE, 's-this', true), { ...e2eeDevice('d-desktop', 's-desktop'), sendingHistory: true }],
      }),
    );
    const { user } = show(source, <SessionsSection />);
    const button = await screen.findByRole('button', { name: words.sendingOlderTo('Desktop') });
    expect(button.textContent).toBe(words.SENDING_OLDER);
    await user.click(button);
    expect(source.taps).toEqual([]);
  });

  it('cannot cancel a start over that was sent', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ phase: 'waiting', devices: [] }), { startOver: 'never' });
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: words.NO_DEVICES }));
    const dialog = await screen.findByRole('dialog', { name: 'Start over?' });
    await user.type(await within(dialog).findByLabelText('Password'), 'right');
    await user.click(within(dialog).getByRole('button', { name: 'Start over' }));
    await waitFor(() => expect(within(dialog).getByRole('button', { name: 'Cancel' })).toBeDisabled());
    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog', { name: 'Start over?' })).toBeTruthy();
  });

  it('closes the question when there turns out to be nothing to start over', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ phase: 'waiting', devices: [] }), { startOver: { type: 'stale' } });
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: words.NO_DEVICES }));
    const dialog = await screen.findByRole('dialog', { name: 'Start over?' });
    await user.type(await within(dialog).findByLabelText('Password'), 'right');
    await user.click(within(dialog).getByRole('button', { name: 'Start over' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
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

describe('starting over with a recovery key', () => {
  const USE_IT = 'Have a recovery key? Use it in the desktop or Android app.';
  const open = async (devices: ReturnType<typeof e2eeRecovery | typeof e2eeDevice>[]) => {
    const source = createFakeE2ee(e2eeSnapshot({ phase: 'waiting', devices }));
    const { user } = show(source, <SessionsSection />);
    await user.click(await screen.findByRole('button', { name: words.NO_DEVICES }));
    return screen.findByRole('dialog', { name: 'Start over?' });
  };

  it('names the apps above Start over', async () => {
    const dialog = await open([e2eeRecovery('r1')]);
    const line = await within(dialog).findByText(USE_IT);
    const button = within(dialog).getByRole('button', { name: 'Start over' });
    expect(line.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // The key comes first, then what starting over costs
    const cost = within(dialog).getByText(words.RECOVERY_LOST_TOO);
    expect(line.compareDocumentPosition(cost) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(within(dialog).queryByText(words.CANT_BE_BROUGHT_BACK)).toBeNull();
  });

  it('says nothing of it without one', async () => {
    const dialog = await open([e2eeDevice('d-desktop', 's-desktop')]);
    await within(dialog).findByLabelText('Password');
    expect(within(dialog).queryByText(/recovery key/)).toBeNull();
  });

  it('names the apps above the button of a sign-in provider too', async () => {
    server.use(
      http.get(`${BASE}/auth/methods`, () =>
        HttpResponse.json({
          hasPassword: false,
          passwordSignIn: false,
          provider: { buttonText: 'Sign in with Authentik', linked: true, label: null },
        }),
      ),
    );
    const dialog = await open([e2eeRecovery('r1')]);
    const line = await within(dialog).findByText(USE_IT);
    const button = within(dialog).getByRole('button', { name: 'Sign in with Authentik' });
    expect(line.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
});

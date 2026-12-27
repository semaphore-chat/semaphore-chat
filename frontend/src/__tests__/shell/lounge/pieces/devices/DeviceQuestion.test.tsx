/** "New sign-in. Is this you?", the notices, and Settings > Sessions about encrypted chats. */
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { renderWithProviders } from '../../../../test-utils';
import { Dialog, KitProvider } from '../../../../../kit';
import { E2eeSourceContext } from '../../../../../data/e2eeDevices';
import { DeviceQuestionHost, PRESS_GUARD_MS } from '../../../../../shell/lounge/pieces/devices/DeviceQuestion';
import { SessionsSection } from '../../../../../shell/lounge/screens/settings/SessionsSection';
import {
  createFakeE2ee,
  e2eeDevice,
  e2eeSnapshot,
  e2eeWaiting,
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
let asked: number;

beforeEach(() => {
  asked = 0;
  server.use(
    http.get(`${BASE}/auth/sessions`, () => {
      asked += 1;
      return HttpResponse.json([row('s-this', 'Firefox on Linux', true), row('s-phone', 'Pixel 9'), row('s-work', 'Chrome on Windows')]);
    }),
    http.get(`${BASE}/auth/methods`, () => HttpResponse.json({ hasPassword: true, passwordSignIn: true, provider: null })),
  );
});

const show = (source: FakeE2ee, extra?: React.ReactNode) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <E2eeSourceContext.Provider value={source}>
        <DeviceQuestionHost />
        {extra}
      </E2eeSourceContext.Provider>
    </KitProvider>,
    { withTheme: false },
  );

const question = () => screen.findByRole('dialog', { name: 'New sign-in. Is this you?' });
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, PRESS_GUARD_MS + 50)));
const two = () => e2eeSnapshot({ waiting: [e2eeWaiting('d1', 's-phone'), e2eeWaiting('d2', 's-work')] });
const one = (ask: 'ask' | 'doubt' | 'full' = 'ask') => e2eeSnapshot({ waiting: [e2eeWaiting('d1', 's-phone', { ask })] });

describe('the question', () => {
  it('draws nothing and asks for nothing while encrypted chats are off', async () => {
    show(createFakeE2ee(OFF_SNAPSHOT));
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(asked).toBe(0);
  });

  it('names the device, takes no press at first, and says it is ready only once it is on the list', async () => {
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    expect(within(dialog).getByText('Pixel 9')).toBeInTheDocument();
    expect(within(dialog).getByText('Signed in just now')).toBeInTheDocument();
    expect(within(dialog).getByRole('switch', { name: /Show older messages too/ })).toBeChecked();
    await user.click(within(dialog).getByRole('button', { name: "Yes, that's me" }));
    expect(source.taps).toEqual([]);
    await settle();
    await user.click(within(dialog).getByRole('button', { name: "Yes, that's me" }));
    expect(source.taps).toEqual([['yes', 'd1', 'consent-d1', true]]);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.queryByText('Pixel 9 is ready')).toBeNull();
    act(() => source.set({ devices: [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d1', 's-phone')] }));
    expect(await screen.findByText('Pixel 9 is ready')).toBeInTheDocument();
  });

  it('sends the switch as it stands', async () => {
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    await user.click(within(dialog).getByRole('switch', { name: /Show older messages too/ }));
    await settle();
    await user.click(within(dialog).getByRole('button', { name: "Yes, that's me" }));
    expect(source.taps).toEqual([['yes', 'd1', 'consent-d1', false]]);
  });

  it('after No says the device got nothing', async () => {
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    await settle();
    await user.click(within(dialog).getByRole('button', { name: 'No, sign it out' }));
    const denied = await screen.findByRole('dialog', { name: 'Signed out' });
    expect(source.taps).toEqual([['no', 'd1']]);
    await user.click(within(denied).getByRole('button', { name: 'Done' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('closed answers nothing, does not come back, and the next one follows', async () => {
    const source = createFakeE2ee(two());
    const { user } = show(source);
    expect(within(await question()).getByText('Pixel 9')).toBeInTheDocument();
    expect(screen.getAllByRole('dialog')).toHaveLength(1);
    await user.keyboard('{Escape}');
    await waitFor(() => expect(within(screen.getByRole('dialog')).getByText('Chrome on Windows')).toBeInTheDocument());
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    act(() => source.set({ waiting: two().waiting.map((entry) => ({ ...entry, lastUsedAt: 'later' })) }));
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(source.taps).toEqual([]);
  });

  it('waits for an open dialog to be closed', async () => {
    const source = createFakeE2ee(one());
    function Other() {
      const [open, setOpen] = useState(true);
      return (
        <Dialog open={open} onClose={() => setOpen(false)} title="A call" actions={<button onClick={() => setOpen(false)}>Hang up</button>}>
          ringing
        </Dialog>
      );
    }
    const { user } = show(source, <Other />);
    await screen.findByRole('dialog', { name: 'A call' });
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(screen.queryByText('New sign-in. Is this you?')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Hang up' }));
    expect(await question()).toBeInTheDocument();
  });

  it('closes by itself when the device goes away', async () => {
    const source = createFakeE2ee(one());
    show(source);
    await question();
    act(() => source.set({ waiting: [] }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.queryByRole('dialog', { name: 'Signed out' })).toBeNull();
  });

  it.each([
    ['doubt', "Your devices don't agree. Check your devices in Settings, Sessions."],
    ['full', 'You already have 10 devices. Sign one out first, in Settings, Sessions.'],
  ] as const)('offers no yes when %s', async (ask, sentence) => {
    show(createFakeE2ee(one(ask)));
    const dialog = await question();
    expect(within(dialog).getByText(sentence)).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: "Yes, that's me" })).toBeNull();
    expect(within(dialog).getByRole('button', { name: 'No, sign it out' })).toBeInTheDocument();
  });

  it.each([
    ['fails', null, "Couldn't do that. Try again."],
    ['is stale', { type: 'stale' as const }, "Couldn't do that. Try again."],
    ['finds the list full', { type: 'list_full' as const }, 'You already have 10 devices. Sign one out first, in Settings, Sessions.'],
    ['finds doubt', { type: 'doubt' as const }, "Your devices don't agree. Check your devices in Settings, Sessions."],
  ])('stays, with a sentence, when a yes %s', async (_name, answer, sentence) => {
    const source = createFakeE2ee(one(), { answer });
    const { user } = show(source);
    const dialog = await question();
    await settle();
    const yes = within(dialog).getByRole('button', { name: "Yes, that's me" });
    await user.click(yes);
    expect(await within(dialog).findByText(sentence)).toBeInTheDocument();
    expect(yes).not.toHaveAttribute('aria-disabled');
    await user.click(yes);
    expect(source.taps).toHaveLength(2);
  });
});

describe('the notices', () => {
  it('says which device another of mine added, once, and dismisses it', async () => {
    const source = createFakeE2ee(
      e2eeSnapshot({
        devices: [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d1', 's-phone')],
        tells: [
          { id: 7, what: { type: 'device_added', device: 'd1', by: 'another' } },
          { id: 8, what: { type: 'own_devices_questioned', by: 'another' } },
        ],
      }),
    );
    show(source);
    expect(await screen.findByText('Pixel 9 can read your encrypted chats now')).toBeInTheDocument();
    act(() => source.set({ lastingStorage: false }));
    expect(source.taps).toEqual([['dismiss', 7]]);
  });
});

describe('Settings > Sessions', () => {
  const encrypted = () =>
    e2eeSnapshot({
      devices: [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d2', 's-work')],
      waiting: [e2eeWaiting('d1', 's-phone')],
    });

  it('marks who can read and who asks, and Answer opens the question again', async () => {
    const source = createFakeE2ee(encrypted());
    source.memory.close('d1');
    const { user } = show(source, <SessionsSection />);
    expect(await screen.findByText(/Is this you\? · Active/)).toBeInTheDocument();
    expect(screen.getAllByText(/Can read your encrypted chats/)).toHaveLength(2);
    expect(screen.queryByRole('dialog')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Answer for Pixel 9' }));
    expect(await question()).toBeInTheDocument();
  });

  it('says nothing of them while they are off', async () => {
    show(createFakeE2ee(OFF_SNAPSHOT), <SessionsSection />);
    expect(await screen.findByText('Pixel 9')).toBeInTheDocument();
    expect(screen.queryByText(/encrypted/)).toBeNull();
    expect(screen.queryByText(/Is this you/)).toBeNull();
  });

  it.each([
    [{ phase: 'waiting' as const }, 'Waiting for your yes on another device'],
    [{ phase: 'stopped' as const, why: 'started_over' as const }, 'Your encrypted chats were started over on another device. Not you? Change your password.'],
    [{ phase: 'stopped' as const, why: 'removed' as const }, 'This device was removed from your encrypted chats.'],
    [{ phase: 'stopped' as const, why: 'no_web_locks' as const }, 'This browser is too old for encrypted chats.'],
    [{ phase: 'unreadable' as const, why: 'too_new' as const }, 'Update Semaphore Chat to use encrypted chats here.'],
    [{ phase: 'unreadable' as const, why: 'damaged' as const }, "This browser can't open its encryption keys."],
    [{ phase: 'unreadable' as const, why: 'unreadable' as const }, "This browser can't open its encryption keys."],
    [{ phase: 'stopped' as const, why: 'forked' as const }, "Your devices don't agree."],
  ])('says what this browser is at: %j', async (state, sentence) => {
    show(createFakeE2ee(e2eeSnapshot({ devices: [], ...state })), <SessionsSection />);
    expect(await screen.findByText(sentence)).toBeInTheDocument();
  });

  it('reads the leading tab in a following one', async () => {
    const leader = e2eeSnapshot({ phase: 'waiting', devices: [] });
    show(createFakeE2ee(e2eeSnapshot({ phase: 'follower', devices: [], leader })), <SessionsSection />);
    expect(await screen.findByText('Waiting for your yes on another device')).toBeInTheDocument();
  });
});

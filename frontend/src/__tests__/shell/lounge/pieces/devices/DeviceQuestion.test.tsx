/** "New sign-in. Is this you?", the notices, and Settings > Sessions about encrypted chats. */
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, renderHook, screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { useLocation } from 'react-router-dom';
import { renderWithProviders } from '../../../../test-utils';
import { AppFrame, Dialog, KitProvider, Menu } from '../../../../../kit';
import { E2eeSourceContext, useE2eeSource } from '../../../../../data/e2eeDevices';
import {
  DeviceQuestionHost,
  NAME_WAIT_MS,
  PRESS_GUARD_MS,
} from '../../../../../shell/lounge/pieces/devices/DeviceQuestion';
import { SessionsSection } from '../../../../../shell/lounge/screens/settings/SessionsSection';
import {
  createFakeE2ee,
  e2eeDevice,
  e2eeRecovery,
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

const account = vi.hoisted(() => ({ id: 'user-a' as string | null }));
vi.mock('../../../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessTokenUserId: () => account.id,
}));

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
/** Sessions that were signed out. */
let ended: Set<string>;

beforeEach(() => {
  asked = 0;
  ended = new Set();
  vi.restoreAllMocks();
  server.use(
    http.get(`${BASE}/auth/sessions`, () => {
      asked += 1;
      const all = [row('s-this', 'Firefox on Linux', true), row('s-phone', 'Pixel 9'), row('s-work', 'Chrome on Windows')];
      return HttpResponse.json(all.filter((session) => !ended.has(session.id)));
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
/** Holds the time in which presses are ignored until the test ends it: a slow machine can't outlast it. */
const holdPressGuard = () => {
  const real = globalThis.setTimeout;
  const held: (() => void)[] = [];
  vi.spyOn(globalThis, 'setTimeout').mockImplementation(((run: () => void, ms?: number, ...rest: unknown[]) => {
    if (ms !== PRESS_GUARD_MS) return real(run, ms, ...(rest as []));
    held.push(run);
    return real(() => {}, 0);
  }) as typeof setTimeout);
  return () => {
    expect(held).not.toHaveLength(0);
    act(() => held.splice(0).forEach((run) => run()));
  };
};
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
    const endPressGuard = holdPressGuard();
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    expect(within(dialog).getByText('Pixel 9')).toBeInTheDocument();
    expect(within(dialog).getByText('Signed in just now')).toBeInTheDocument();
    expect(within(dialog).getByRole('switch', { name: /Show older messages too/ })).toBeChecked();
    await user.click(within(dialog).getByRole('button', { name: "Yes, that's me" }));
    expect(source.taps).toEqual([]);
    endPressGuard();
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
    await settle();
    await user.click(within(dialog).getByRole('switch', { name: /Show older messages too/ }));
    await user.click(within(dialog).getByRole('button', { name: "Yes, that's me" }));
    expect(source.taps).toEqual([['yes', 'd1', 'consent-d1', false]]);
  });

  it.each([
    ['unlisted', /got nothing/],
    ['none', "That device is signed out. If it wasn't you, change your password."],
  ] as const)('after a No answered %s says %s', async (type, body) => {
    const source = createFakeE2ee(one(), { answer: { type } });
    const { user } = show(source);
    const dialog = await question();
    await settle();
    await user.click(within(dialog).getByRole('button', { name: 'No, sign it out' }));
    expect(source.taps).toEqual([['no', 'd1']]);
    // Taken is not done: the device waits until its session has ended
    await pause(50);
    expect(screen.queryByRole('dialog', { name: 'Signed out' })).toBeNull();
    ended.add('s-phone');
    act(() => source.set({ waiting: [] }));
    const denied = await screen.findByRole('dialog', { name: 'Signed out' });
    expect(within(denied).getByText(body)).toBeInTheDocument();
    if (type === 'none') expect(within(denied).queryByText(/got nothing/)).toBeNull();
    await user.click(within(denied).getByRole('button', { name: 'Done' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('after No says at once when the device could only be signed out', async () => {
    const source = createFakeE2ee(one(), { answer: { type: 'session_only' } });
    const { user } = show(source);
    const dialog = await question();
    await settle();
    await user.click(within(dialog).getByRole('button', { name: 'No, sign it out' }));
    const denied = await screen.findByRole('dialog', { name: 'Signed out' });
    expect(within(denied).getByText(/still on your device list/)).toBeInTheDocument();
    expect(screen.queryByText(/got nothing/)).toBeNull();
    expect(screen.queryByText("Couldn't do that. Try again.")).toBeNull();
  });

  it('after a No, a new sign-in of the device is asked about again', async () => {
    const source = createFakeE2ee(one(), { answer: { type: 'none' }, onNo: (_device, set) => set({ waiting: [] }) });
    const { user } = show(source);
    const dialog = await question();
    await settle();
    ended.add('s-phone');
    await user.click(within(dialog).getByRole('button', { name: 'No, sign it out' }));
    const denied = await screen.findByRole('dialog', { name: 'Signed out' });
    await user.click(within(denied).getByRole('button', { name: 'Done' }));
    act(() => source.set({ waiting: [e2eeWaiting('d1', 's-work')] }));
    const again = await question();
    expect(within(again).getByRole('button', { name: "Yes, that's me" })).toBeInTheDocument();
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

  const ten = Array.from({ length: 10 }, (_, n) => e2eeDevice(`t${n}`, null));

  it.each([
    ['my devices do not agree', 'doubt', [], "Your devices don't agree. Check your devices in Settings, Sessions."],
    ['there are 10 devices', 'full', ten, 'You already have 10 devices. Sign one out first, in Settings, Sessions.'],
    ['another limit is reached', 'full', [], "Couldn't do that. Try again."],
  ] as const)('offers no yes when %s', async (_name, ask, devices, sentence) => {
    show(createFakeE2ee({ ...one(ask), devices: [...devices] }));
    const dialog = await question();
    expect(within(dialog).getByText(sentence)).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: "Yes, that's me" })).toBeNull();
    expect(within(dialog).getByRole('button', { name: 'No, sign it out' })).toBeInTheDocument();
  });

  it.each([
    ['fails', null, "Couldn't do that. Try again."],
    ['is stale', { type: 'stale' as const }, "Couldn't do that. Try again."],
    ['finds no room for a device', { type: 'pick_device_to_remove' as const }, 'You already have 10 devices. Sign one out first, in Settings, Sessions.'],
    ['meets another limit', { type: 'list_full' as const }, "Couldn't do that. Try again."],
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

const pause = (ms: number) => act(() => new Promise((resolve) => setTimeout(resolve, ms)));
const yesButton = (dialog: HTMLElement) => within(dialog).getByRole('button', { name: "Yes, that's me" });
const noButton = (dialog: HTMLElement) => within(dialog).getByRole('button', { name: 'No, sign it out' });
const added = () => [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d1', 's-phone')];

describe('a question that changes while it is open', () => {
  it('takes no press at first for a yes that has just appeared', async () => {
    const endPressGuard = holdPressGuard();
    const source = createFakeE2ee(one('doubt'));
    const { user } = show(source);
    const dialog = await question();
    endPressGuard();
    act(() => source.set({ waiting: one('ask').waiting }));
    await user.click(yesButton(dialog));
    expect(source.taps).toEqual([]);
    endPressGuard();
    await user.click(yesButton(dialog));
    expect(source.taps).toEqual([['yes', 'd1', 'consent-d1', true]]);
  });

  it('starts over when what is asked about changes', async () => {
    const endPressGuard = holdPressGuard();
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    endPressGuard();
    act(() => source.set({ waiting: [e2eeWaiting('d1', 's-phone', { consent: 'newer' })] }));
    await user.click(yesButton(dialog));
    expect(source.taps).toEqual([]);
  });

  it('a press that began before the change answers nothing', async () => {
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    await settle();
    await user.pointer({ keys: '[MouseLeft>]', target: noButton(dialog) });
    act(() => source.set({ waiting: [e2eeWaiting('d1', 's-phone', { consent: 'newer' })] }));
    await settle();
    await user.pointer({ keys: '[/MouseLeft]', target: noButton(dialog) });
    expect(source.taps).toEqual([]);
  });
});

describe('presses and focus', () => {
  it('a press that began too early answers nothing, however late it ends', async () => {
    const endPressGuard = holdPressGuard();
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    await user.pointer({ keys: '[MouseLeft>]', target: yesButton(dialog) });
    endPressGuard();
    await user.pointer({ keys: '[/MouseLeft]', target: yesButton(dialog) });
    expect(source.taps).toEqual([]);
    await user.click(yesButton(dialog));
    expect(source.taps).toHaveLength(1);
  });

  it('a Space begun too early answers nothing', async () => {
    const endPressGuard = holdPressGuard();
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    act(() => yesButton(dialog).focus());
    await user.keyboard('[Space>]');
    endPressGuard();
    await user.keyboard('[/Space]');
    expect(source.taps).toEqual([]);
  });

  it.each(['ask', 'doubt'] as const)('starts on no control (%s), so typing changes nothing', async (ask) => {
    const source = createFakeE2ee(one(ask));
    const { user } = show(source);
    const dialog = await question();
    expect(dialog.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).not.toHaveAttribute('type');
    expect(document.activeElement?.tagName).toBe('DIV');
    await user.keyboard(' {Enter}');
    if (ask === 'ask') expect(within(dialog).getByRole('switch')).toBeChecked();
    expect(source.taps).toEqual([]);
  });

  it('the switch takes no press at first either', async () => {
    holdPressGuard();
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    await user.click(within(dialog).getByRole('switch'));
    expect(within(dialog).getByRole('switch')).toBeChecked();
  });
});

describe('what is said after an answer', () => {
  async function saidNo(more: Parameters<typeof createFakeE2ee>[1] = {}, snapshot = one()) {
    const source = createFakeE2ee(snapshot, more);
    const shown = show(source);
    const dialog = await question();
    await settle();
    await shown.user.click(noButton(dialog));
    return { source, ...shown };
  }

  it('closes without "Signed out" when the device was added after all', async () => {
    const { source } = await saidNo();
    act(() => source.set({ waiting: [], devices: added() }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await pause(50);
    expect(screen.queryByText(/got nothing/)).toBeNull();
  });

  it('waits while this tab takes over, then says it once the session is gone', async () => {
    const leader = one();
    const { source } = await saidNo({}, e2eeSnapshot({ phase: 'follower', devices: [], leader }));
    act(() => source.set({ ...OFF_SNAPSHOT, phase: 'starting', leader: null }));
    await pause(50);
    expect(screen.queryByText(/got nothing/)).toBeNull();
    // It leads now, and has not read who waits yet: the session is still there
    act(() => source.set(e2eeSnapshot()));
    await pause(100);
    expect(screen.queryByText(/got nothing/)).toBeNull();
    ended.add('s-phone');
    act(() => source.set({ lastingStorage: false }));
    expect(await screen.findByRole('dialog', { name: 'Signed out' })).toBeInTheDocument();
  });

  const LATER = "That device will be signed out as soon as you're online again.";

  it('offline says it will be signed out later, can be closed, and offers no yes again', async () => {
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const { source, user } = await saidNo();
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText(LATER)).toBeInTheDocument();
    expect(within(dialog).queryByText("Couldn't do that. Try again.")).toBeNull();
    await settle();
    await user.click(within(dialog).getByRole('button', { name: 'Done' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    act(() => source.memory.ask('d1'));
    const again = await question();
    expect(within(again).getByText(LATER)).toBeInTheDocument();
    expect(within(again).queryByRole('button', { name: "Yes, that's me" })).toBeNull();
  });

  it('a no still not carried out after a while is not called a failure', async () => {
    const source = createFakeE2ee(one());
    const { user } = show(source);
    const dialog = await question();
    await settle();
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      await user.click(noButton(dialog));
      await act(() => vi.advanceTimersByTimeAsync(10_500));
      expect(within(dialog).getByText(LATER)).toBeInTheDocument();
      expect(within(dialog).queryByText("Couldn't do that. Try again.")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('when the question opens', () => {
  const slow = (ms: number) =>
    server.use(
      http.get(`${BASE}/auth/sessions`, async () => {
        await new Promise((resolve) => setTimeout(resolve, ms));
        return HttpResponse.json([row('s-new', 'iPad')]);
      }),
    );

  it('waits for the name, with older sessions already read', async () => {
    const source = createFakeE2ee(e2eeSnapshot({ waiting: [e2eeWaiting('d2', 's-work')] }));
    show(source);
    await question();
    act(() => source.set({ waiting: [] }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    slow(150);
    act(() => source.set({ waiting: [e2eeWaiting('d9', 's-new')] }));
    const dialog = await question();
    expect(within(dialog).getByText('iPad')).toBeInTheDocument();
  });

  it('opens without a name after a while, and takes the name that comes later', async () => {
    slow(NAME_WAIT_MS + 600);
    show(createFakeE2ee(e2eeSnapshot({ waiting: [e2eeWaiting('d9', 's-new')] })));
    await pause(NAME_WAIT_MS - 300);
    expect(screen.queryByRole('dialog')).toBeNull();
    const dialog = await question();
    expect(within(dialog).getByText('A new device')).toBeInTheDocument();
    expect(await within(dialog).findByText('iPad', undefined, { timeout: 2000 })).toBeInTheDocument();
  }, 10_000);

  it('waits for an open menu', async () => {
    const source = createFakeE2ee(e2eeSnapshot());
    function Opener() {
      const [anchor, setAnchor] = useState<HTMLElement | null>(null);
      return (
        <>
          <button onClick={(event) => setAnchor(event.currentTarget)}>open</button>
          <Menu
            open={anchor !== null}
            anchor={anchor}
            onClose={() => setAnchor(null)}
            label="Actions"
            items={[{ id: 'one', label: 'One', onSelect: () => {} }]}
          />
        </>
      );
    }
    const { user } = show(source, <Opener />);
    fireEvent.click(screen.getByText('open'));
    await screen.findByRole('menu');
    act(() => source.set({ waiting: one().waiting }));
    await pause(200);
    expect(screen.queryByText('New sign-in. Is this you?')).toBeNull();
    await user.keyboard('{Escape}');
    expect(await question()).toBeInTheDocument();
  });
});

describe('what a tab remembers', () => {
  it('is per account, and forgotten when the account changes', () => {
    const { result, rerender } = renderHook(() => useE2eeSource().memory);
    const sign = e2eeWaiting('d1', 's-phone');
    result.current.close(sign);
    account.id = null;
    rerender();
    expect(result.current.isClosed(sign)).toBe(true);
    account.id = 'user-b';
    rerender();
    expect(result.current.isClosed(sign)).toBe(false);
    account.id = 'user-a';
    rerender();
    expect(result.current.isClosed(sign)).toBe(false);
  });

  it('shows a notice whose number another state had used', async () => {
    const tell = (device: string) => [{ id: 7, what: { type: 'device_added' as const, device, by: 'x' } }];
    const source = createFakeE2ee(e2eeSnapshot({ devices: [e2eeDevice('d1', 's-phone')], tells: tell('d1') }));
    const first = show(source);
    await screen.findByText('Pixel 9 can read your encrypted chats now');
    first.unmount();
    act(() => source.set({ deviceId: 'dB', devices: [e2eeDevice('e1', 's-work')], tells: tell('e1') }));
    show(source);
    expect(await screen.findByText('Chrome on Windows can read your encrypted chats now')).toBeInTheDocument();
  });
});

describe('the notices', () => {
  it('a hidden tab leaves a notice alone until it is looked at', async () => {
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
    const source = createFakeE2ee(
      e2eeSnapshot({ devices: added(), tells: [{ id: 7, what: { type: 'device_added', device: 'd1', by: 'another' } }] }),
    );
    show(source);
    await pause(150);
    expect(screen.queryByText(/can read your encrypted chats now/)).toBeNull();
    expect(source.taps).toEqual([]);
    visibility.mockReturnValue('visible');
    act(() => void document.dispatchEvent(new Event('visibilitychange')));
    expect(await screen.findByText('Pixel 9 can read your encrypted chats now')).toBeInTheDocument();
    expect(source.taps).toEqual([['dismiss', 7]]);
  });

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
    source.memory.close(e2eeWaiting('d1', 's-phone'));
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

const Where = () => <span data-testid="where">{useLocation().pathname}</span>;

describe('a recovery key', () => {
  const app = () => [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d2', 's-work')];
  const withKey = (more: Parameters<typeof e2eeSnapshot>[0] = {}) =>
    e2eeSnapshot({ devices: [...app(), e2eeRecovery('r1')], ...more });
  const ASK =
    "Remove your recovery key? If you lose all your devices, your encrypted messages can't be brought back.";
  const ADDED = 'Recovery key added. Not you? Remove it and change your password.';
  const askToRemove = async (source: FakeE2ee) => {
    const result = show(source, <SessionsSection />);
    await result.user.click(await screen.findByRole('button', { name: 'Remove recovery key' }));
    return { ...result, dialog: await screen.findByRole('dialog', { name: 'Recovery key' }) };
  };
  const confirm = (dialog: HTMLElement) => within(dialog).getByRole('button', { name: 'Remove' });

  it('is announced with its own sentence, not as a device', async () => {
    const tells = [{ id: 3, what: { type: 'device_added' as const, device: 'r1', by: 'd2' } }];
    const source = createFakeE2ee(withKey({ tells }));
    const { user } = show(source, <AppFrame><Where /></AppFrame>);
    expect(await screen.findByText(ADDED)).toBeInTheDocument();
    expect(screen.queryByText(/can read your encrypted chats now/)).toBeNull();
    expect(source.taps).toEqual([['dismiss', 3]]);
    await user.click(screen.getByRole('button', { name: 'See my devices' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/settings/sessions');
  });

  it('is said to be there, and is no row among the devices', async () => {
    show(createFakeE2ee(withKey()), <SessionsSection />);
    expect(await screen.findByText('You have a recovery key.')).toBeInTheDocument();
    expect(await screen.findByText('Chrome on Windows')).toBeInTheDocument();
    expect(screen.getAllByText(/Can read your encrypted chats/)).toHaveLength(2);
    expect(screen.queryByText('Signed-out device')).toBeNull();
    expect(screen.queryByText(/Make a recovery key/)).toBeNull();
  });

  it('without one, says where to make it', async () => {
    show(createFakeE2ee(e2eeSnapshot({ devices: app() })), <SessionsSection />);
    expect(await screen.findByText('Make a recovery key in the desktop or Android app.')).toBeInTheDocument();
    expect(screen.queryByText('You have a recovery key.')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Remove recovery key' })).toBeNull();
  });

  it('is asked about before it is removed, and Cancel removes nothing', async () => {
    const source = createFakeE2ee(withKey());
    const { user, dialog } = await askToRemove(source);
    expect(within(dialog).getByText(ASK)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(source.taps).toEqual([]);
  });

  it('shows that the removal is working', async () => {
    const source = createFakeE2ee(withKey(), { answer: 'never' });
    const { user, dialog } = await askToRemove(source);
    await user.click(confirm(dialog));
    expect(source.taps).toEqual([['remove', ['r1']]]);
    expect(within(dialog).getByRole('button', { name: 'Cancel' })).toHaveAttribute('aria-disabled', 'true');
  });

  it('once removed, the question closes and the line says where to make one', async () => {
    const source = createFakeE2ee(withKey());
    const { user, dialog } = await askToRemove(source);
    await user.click(confirm(dialog));
    act(() => source.set({ devices: app() }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByText('Make a recovery key in the desktop or Android app.')).toBeInTheDocument();
    expect(screen.queryByText('You have a recovery key.')).toBeNull();
  });

  it.each([null, { type: 'session_only' as const }, { type: 'stale' as const }])(
    'says so when it was not removed: %j',
    async (answer) => {
      const source = createFakeE2ee(withKey(), { answer });
      const { user, dialog } = await askToRemove(source);
      await user.click(confirm(dialog));
      expect(await within(dialog).findByText("Couldn't do that. Try again.")).toBeInTheDocument();
    },
  );

  it('removes only the key that was asked about when the list changed meanwhile', async () => {
    const source = createFakeE2ee(withKey());
    const { user, dialog } = await askToRemove(source);
    act(() => source.set({ devices: [...app(), e2eeRecovery('r2')] }));
    await user.click(confirm(dialog));
    expect(source.taps).toEqual([['remove', ['r1']]]);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByText('You have a recovery key.')).toBeInTheDocument();
  });

  it('keeps the question open when the key left the list meanwhile', async () => {
    const source = createFakeE2ee(withKey());
    const { user, dialog } = await askToRemove(source);
    act(() => source.set({ devices: app() }));
    await user.click(confirm(dialog));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByText('Make a recovery key in the desktop or Android app.')).toBeInTheDocument();
  });
});

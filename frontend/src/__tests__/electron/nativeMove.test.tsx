/**
 * The desktop app's move to the native app in the page: when the notice shows (data/nativeMove.ts), the classic
 * shell's banner, dialog and settings card, and nothing for a bridge that lacks it.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, render, renderHook, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { useEffect, type ReactNode } from 'react';
import { ThemeProvider, useTheme } from '../../contexts/ThemeContext';
import { clearShellSessionState } from '../../shell/sessionState';
import { BottomChromeProvider, createBottomChromeStore } from '../../contexts/BottomChromeContext';
import { setElectronAPIOverride } from '../../utils/electronBridge';
import { createFakeElectronAPI } from '../test-utils/fakeElectronAPI';
import type { ElectronAPI } from '../../types/electron-api';

const m = vi.hoisted(() => ({
  voice: { isConnected: false, isConnecting: false },
  ringing: null as object | null,
  connection: 'connected',
  settings: { appBrowserLogin: true } as { appBrowserLogin?: boolean },
}));
vi.mock('../../hooks/useVoiceConnection', () => ({ useVoiceConnection: () => ({ state: m.voice }) }));
vi.mock('../../contexts/IncomingCallContext', () => ({ useIncomingCall: () => ({ incomingCall: m.ringing }) }));
vi.mock('../../data/connection', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../data/connection')>()),
  useConnectionState: () => m.connection,
}));
vi.mock('../../data/pwa', () => ({ useBrowserOnline: () => true, useWebUpdate: () => null }));
vi.mock('../../hooks/useAppearance', () => ({
  useAppearance: () => ({ baseColor: '#8E75FF', mode: 'dark', intensity: 'minimal' }),
}));
vi.mock('../../api-client/@tanstack/react-query.gen', () => ({
  instanceControllerGetPublicSettingsOptions: () => ({
    queryKey: ['public-settings'],
    queryFn: async () => m.settings,
  }),
}));

import { NATIVE_NUDGE_DELAY_MS } from '../../data/nativeAppNudge';
import {
  NATIVE_MOVE_DISMISS_KEY,
  resetNativeMoveMemory,
  useNativeMoveNotice,
} from '../../data/nativeMove';
import { NativeMoveNudge } from '../../components/Electron/NativeMoveNudge';
import NativeAppSettings from '../../components/Settings/NativeAppSettings';

const DAY = 24 * 60 * 60 * 1000;
const OFFER = 'Semaphore Chat has a new desktop app that replaces this one.';
const MOVED = "You're using the new app. You can remove this one.";

function bridge(over: Partial<ElectronAPI> = {}) {
  const api = createFakeElectronAPI({
    getNativeMove: vi.fn().mockResolvedValue({ package: 'deb', moved: false }),
    openNativeAppDownload: vi.fn().mockResolvedValue(undefined),
    saveNativeHandover: vi.fn().mockResolvedValue(undefined),
    ...over,
  });
  setElectronAPIOverride(api);
  return api;
}

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return (
    <QueryClientProvider client={client}>
      <BottomChromeProvider store={createBottomChromeStore()}>{children}</BottomChromeProvider>
    </QueryClientProvider>
  );
}

/** Lets the queries answer, then sits out the delay. */
async function settle(ms = NATIVE_NUDGE_DELAY_MS) {
  await act(() => vi.advanceTimersByTimeAsync(50));
  await act(() => vi.advanceTimersByTimeAsync(ms));
}

async function notice() {
  const hook = renderHook(() => useNativeMoveNotice(), { wrapper });
  await settle();
  return hook;
}

beforeEach(() => {
  localStorage.clear();
  resetNativeMoveMemory();
  Object.assign(m.voice, { isConnected: false, isConnecting: false });
  Object.assign(m, { ringing: null, connection: 'connected', settings: { appBrowserLogin: true } });
  vi.useFakeTimers({ shouldAdvanceTime: true, now: new Date('2026-12-22T12:00:00Z') });
});
afterEach(() => {
  vi.useRealTimers();
});

describe('useNativeMoveNotice', () => {
  it('offers the new app', async () => {
    bridge();
    const { result } = await notice();
    expect(result.current).toMatchObject({ moved: false, text: OFFER, actionLabel: 'Get the new app' });
  });

  it('says nothing in a browser', async () => {
    setElectronAPIOverride(null);
    expect((await notice()).result.current).toBeNull();
  });

  it.each(['getNativeMove', 'openNativeAppDownload', 'saveNativeHandover'] as const)(
    'says nothing with a bridge that lacks %s',
    async (missing) => {
      bridge({ [missing]: undefined });
      expect((await notice()).result.current).toBeNull();
    },
  );

  it('says nothing where the native app is not offered', async () => {
    bridge({ getNativeMove: vi.fn().mockResolvedValue({ package: null, moved: false }) });
    expect((await notice()).result.current).toBeNull();
  });

  it.each([{}, { appBrowserLogin: false }])('says nothing on a server without browser sign-in (%o)', async (settings) => {
    m.settings = settings;
    bridge();
    expect((await notice()).result.current).toBeNull();
  });

  it.each([
    ['in a call', () => (m.voice.isConnected = true)],
    ['joining a call', () => (m.voice.isConnecting = true)],
    ['with a call ringing', () => (m.ringing = {})],
    ['without a server', () => (m.connection = 'reconnecting')],
  ])('not %s', async (_name, arrange) => {
    arrange();
    bridge();
    expect((await notice()).result.current).toBeNull();
  });

  it('goes at once when a call starts', async () => {
    bridge();
    const hook = await notice();
    expect(hook.result.current).not.toBeNull();
    m.voice.isConnecting = true;
    hook.rerender();
    expect(hook.result.current).toBeNull();
  });

  it('Later hides it for 7 days', async () => {
    bridge();
    const first = await notice();
    act(() => first.result.current!.onLater());
    expect(first.result.current).toBeNull();
    first.unmount();

    localStorage.setItem(NATIVE_MOVE_DISMISS_KEY, String(Date.now() - 7 * DAY + 60_000));
    expect((await notice()).result.current).toBeNull();
    localStorage.setItem(NATIVE_MOVE_DISMISS_KEY, String(Date.now() - 7 * DAY - 1));
    expect((await notice()).result.current).not.toBeNull();
  });

  it('says this app can go once the new one has signed in, even after Later on the offer', async () => {
    localStorage.setItem(NATIVE_MOVE_DISMISS_KEY, String(Date.now()));
    m.settings = {};
    bridge({ getNativeMove: vi.fn().mockResolvedValue({ package: 'deb', moved: true }) });
    expect((await notice()).result.current).toMatchObject({
      moved: true,
      text: MOVED,
      actionLabel: 'How to remove it',
    });
  });
});

/** The account has the new design on, as the server's settings say (the desktop app keeps its classic shell). */
function AccountWithNewDesign() {
  const { applyServerSettings } = useTheme();
  useEffect(() => {
    applyServerSettings({ newDesign: true } as Parameters<typeof applyServerSettings>[0]);
  }, [applyServerSettings]);
  const { newDesign } = useTheme();
  return <span>{`new design ${newDesign ? 'on' : 'off'}`}</span>;
}

describe('the classic shell', () => {
  async function shell() {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    render(<NativeMoveNudge />, { wrapper });
    await settle();
    return user;
  }

  it('Get the new app saves the handover, then the dialog opens this install\'s download', async () => {
    const api = bridge();
    const user = await shell();
    expect(await screen.findByText(OFFER)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Get the new app' }));
    expect(api.saveNativeHandover).toHaveBeenCalledTimes(1);
    const dialog = await screen.findByRole('dialog', { name: 'Get the new app' });
    expect(dialog).toHaveTextContent('sudo apt install ./Semaphore-Chat-Linux.deb');
    expect(dialog).toHaveTextContent('Sign in with browser');
    await user.click(screen.getByRole('button', { name: 'Download' }));
    expect(api.openNativeAppDownload).toHaveBeenCalledExactlyOnceWith();
  });

  it('once moved, the dialog says how to remove this app and offers no download', async () => {
    bridge({ getNativeMove: vi.fn().mockResolvedValue({ package: 'rpm', moved: true }) });
    const user = await shell();
    await user.click(await screen.findByRole('button', { name: 'How to remove it' }));
    expect(await screen.findByRole('dialog', { name: 'Remove the old app' })).toHaveTextContent(
      'sudo dnf remove semaphore-chat',
    );
    expect(screen.queryByRole('button', { name: 'Download' })).toBeNull();
  });

  it('on Windows, warns about the unsigned installer and says how to quit this app', async () => {
    bridge({ getNativeMove: vi.fn().mockResolvedValue({ package: 'windows', moved: false }) });
    const user = await shell();
    await user.click(await screen.findByRole('button', { name: 'Get the new app' }));
    const dialog = await screen.findByRole('dialog', { name: 'Get the new app' });
    expect(dialog).toHaveTextContent('choose More info, then Run anyway');
    expect(dialog).toHaveTextContent('icon near the clock');
  });

  it('once moved on Windows, the dialog names this app\'s uninstaller', async () => {
    const uninstaller = 'C:\\Programs\\Semaphore Chat\\Uninstall Semaphore Chat.exe';
    bridge({ getNativeMove: vi.fn().mockResolvedValue({ package: 'windows', moved: true, uninstaller }) });
    const user = await shell();
    await user.click(await screen.findByRole('button', { name: 'How to remove it' }));
    expect(await screen.findByRole('dialog', { name: 'Remove the old app' })).toHaveTextContent(uninstaller);
  });

  it('settings keep a way to the dialog after Later', async () => {
    localStorage.setItem(NATIVE_MOVE_DISMISS_KEY, String(Date.now()));
    const api = bridge();
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    render(
      <>
        <NativeAppSettings />
        <NativeMoveNudge />
      </>,
      { wrapper },
    );
    await settle();
    await user.click(await screen.findByRole('button', { name: 'Get the new app' }));
    expect(api.saveNativeHandover).toHaveBeenCalledTimes(1);
    expect(await screen.findByRole('dialog', { name: 'Get the new app' })).toBeInTheDocument();
  });

  it('shows the notice with the account\'s new design on', async () => {
    bridge();
    render(
      <ThemeProvider>
        <AccountWithNewDesign />
        <NativeMoveNudge />
      </ThemeProvider>,
      { wrapper },
    );
    await settle();
    expect(screen.getByText('new design on')).toBeInTheDocument();
    expect(await screen.findByText(OFFER)).toBeInTheDocument();
  });

  it('hides the banner under its dialog and returns focus to it on close', async () => {
    bridge();
    const user = await shell();
    const opener = await screen.findByRole('button', { name: 'Get the new app' });
    await user.click(opener);
    const dialog = await screen.findByRole('dialog', { name: 'Get the new app' });
    expect(screen.getByTestId('native-move-offer')).toHaveStyle({ opacity: '0', pointerEvents: 'none' });
    await user.click(within(dialog).getByRole('button', { name: 'Close' }));
    await settle(500);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByTestId('native-move-offer')).not.toHaveStyle({ opacity: '0' });
    expect(opener).toHaveFocus();
  });

  it('closes the dialog when the session ends', async () => {
    bridge();
    const user = await shell();
    await user.click(await screen.findByRole('button', { name: 'Get the new app' }));
    await screen.findByRole('dialog', { name: 'Get the new app' });
    act(() => clearShellSessionState(new QueryClient()));
    await settle(500);
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

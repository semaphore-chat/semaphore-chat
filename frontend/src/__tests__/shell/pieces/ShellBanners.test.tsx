/**
 * The new shell's banner row: the view (kit Alerts, most urgent first, as many as fit), the cap rule,
 * the three connection states with their grace period, read-out-once across remounts, and the model
 * fed from the headless state both shells share (data/).
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, renderHook, screen, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { MemoryRouter } from 'react-router-dom';
import { KitProvider } from '../../../kit';
import { renderWithKit } from '../../test-utils/renderWithKit';
import { createFakeElectronAPI, emitOnSubscribe } from '../../test-utils/fakeElectronAPI';
import { ShellBanners } from '../../../shell/lounge/pieces/ShellBanners';
import {
  CONNECTION_GRACE_MS,
  NO_BANNERS,
  useShellBannersModel,
  visibleBanners,
  type ShellBannersModel,
} from '../../../shell/lounge/pieces/shellBannersModel';
import { connectAppUpdates } from '../../../data/appUpdate';
import { dismissDesktopSignInNotice, showDesktopSignInNotice } from '../../../data/signInNotice';
import { forgetAllAnnouncements } from '../../../shell/bannerMemory';

vi.mock('../../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

const navigate = vi.hoisted(() => vi.fn());
vi.mock('react-router-dom', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return { ...actual, useNavigate: () => navigate };
});

const toast = vi.hoisted(() => ({ show: vi.fn(), dismiss: vi.fn() }));
vi.mock('../../../kit', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useToasts: () => toast,
}));

const ring = vi.hoisted(() => ({
  prompt: null as null | {
    dmGroupId: string;
    callerName: string;
    callerAvatarFileId: null;
    groupName: string;
    accept: () => Promise<'joined' | 'busy' | 'cancelled' | 'failed'>;
    decline: () => void;
  },
}));
vi.mock('../../../data/incomingCall', () => ({ useIncomingCallPrompt: () => ring.prompt }));
const connection = vi.hoisted(() => ({ state: 'connected' as 'connected' | 'connecting' | 'reconnecting' }));
vi.mock('../../../data/connection', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../data/connection')>()),
  useConnectionState: () => connection.state,
}));
const pwa = vi.hoisted(() => ({
  online: true,
  webUpdate: null as null | { reload: () => void; reloading: boolean },
  install: null as null | { ios: boolean; install: () => Promise<void>; installing: boolean; dismiss: () => void },
}));
vi.mock('../../../data/pwa', () => ({
  useBrowserOnline: () => pwa.online,
  useWebUpdate: () => pwa.webUpdate,
  useInstallOffer: () => pwa.install,
}));

const native = vi.hoisted(() => ({
  nudge: null as null | {
    download: { title: string; text: string; url: string; otherPackages?: { label: string; url: string } };
    dismiss(): void;
  },
  open: vi.fn(),
  move: null as null | { moved: boolean; text: string; actionLabel: string; onAction(): void; onLater(): void },
}));
vi.mock('../../../data/nativeMove', () => ({ useNativeMoveNotice: () => native.move }));
vi.mock('../../../data/nativeAppNudge', () => ({
  useNativeAppNudge: () => native.nudge,
  openInNewTab: native.open,
}));

const noop = () => undefined;
const nativeApp = { title: 'Get the desktop app', text: 'Download it.', onDownload: noop, onDismiss: noop };
const call = { callerName: 'Priya Diallo', groupName: 'Priya Diallo', onJoin: noop, onDecline: noop };
const SIX: ShellBannersModel = {
  incomingCall: call,
  connection: 'unreachable',
  signIn: { message: 'A desktop app just signed in to your account.', onDismiss: noop },
  update: { state: 'ready', version: '1.4.0', onRestart: noop },
  webUpdate: { onReload: noop },
  install: { ios: false, onInstall: noop, onDismiss: noop },
  nativeApp,
  nativeMove: null,
};

function renderBanners(model: Partial<ShellBannersModel>) {
  return renderWithKit(<ShellBanners {...NO_BANNERS} {...model} />);
}

/** The model hook, under a router at `entries` and the kit host its toasts come from. */
function renderModel(entries: string[] = ['/']) {
  return renderHook(() => useShellBannersModel(), {
    wrapper: ({ children }: { children: ReactNode }) => (
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <MemoryRouter initialEntries={entries}>{children}</MemoryRouter>
      </KitProvider>
    ),
  });
}

/** The polite root live region (kit announcer). */
function politeRegion(): HTMLElement {
  return document.body.querySelector<HTMLElement>('[data-kit-live-slot="root"] [aria-live="polite"]')!;
}

beforeEach(() => {
  forgetAllAnnouncements();
});

describe('ShellBanners (the view)', () => {
  it('incoming call: "… is calling", the group when it differs, Join and Decline (two actions, no dismiss)', async () => {
    const onJoin = vi.fn();
    const onDecline = vi.fn();
    const { user } = renderBanners({ incomingCall: { callerName: 'pri', groupName: 'Weekend Plans', onJoin, onDecline } });
    const alert = screen.getByRole('status');
    expect(alert).toHaveTextContent('pri is calling');
    expect(alert).toHaveTextContent('Voice call in Weekend Plans');
    await user.click(within(alert).getByRole('button', { name: 'Join' }));
    await user.click(within(alert).getByRole('button', { name: 'Decline' }));
    expect(onJoin).toHaveBeenCalledTimes(1);
    expect(onDecline).toHaveBeenCalledTimes(1);
    expect(within(alert).queryByRole('button', { name: 'Dismiss' })).toBeNull();
  });

  it.each([
    ['offline', "You're offline. Semaphore Chat reconnects when your network is back."],
    ['unreachable', "Can't reach the server. Reconnecting…"],
    ['connecting', 'Connecting…'],
  ] as const)('connection %s: its own words, a quiet note said politely once, never an interrupting alert', async (problem, text) => {
    renderBanners({ connection: problem });
    expect(screen.getByRole('note')).toHaveTextContent(text);
    expect(screen.queryByRole('alert')).toBeNull();
    await vi.waitFor(() => expect(politeRegion()).toHaveTextContent(text));
  });

  it('a banner that mounts again (a shell flip) is not read out again', async () => {
    const first = renderBanners({ connection: 'unreachable', signIn: SIX.signIn });
    expect(screen.getByRole('alert')).toHaveTextContent(/desktop app/);
    await vi.waitFor(() => expect(politeRegion()).toHaveTextContent("Can't reach the server"));
    first.unmount();
    renderBanners({ connection: 'unreachable', signIn: SIX.signIn });
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.getAllByRole('note')).toHaveLength(2);
    await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    expect(politeRegion()).toHaveTextContent('');
  });

  it('desktop sign-in: a warning the user dismisses', async () => {
    const onDismiss = vi.fn();
    const { user } = renderBanners({ signIn: { message: 'A desktop app just signed in to your account.', onDismiss } });
    await user.click(within(screen.getByRole('alert')).getByRole('button', { name: 'Dismiss' }));
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it('update: downloading (quiet), ready (Restart now), error (what happens next, no raw message)', async () => {
    const { rerender, user } = renderBanners({ update: { state: 'downloading', progress: 41.6 } });
    expect(screen.getByRole('note')).toHaveTextContent('Downloading an update (42%)');

    const onRestart = vi.fn();
    rerender(<ShellBanners {...NO_BANNERS} update={{ state: 'ready', version: '1.4.0', onRestart }} />);
    expect(screen.getByRole('status')).toHaveTextContent('Version 1.4.0 is ready. The app restarts to install it.');
    await user.click(screen.getByRole('button', { name: 'Restart now' }));
    expect(onRestart).toHaveBeenCalledTimes(1);

    const onDismiss = vi.fn();
    rerender(<ShellBanners {...NO_BANNERS} update={{ state: 'error', onDismiss }} />);
    expect(screen.getByRole('alert')).toHaveTextContent("Couldn't download the update");
    expect(screen.getByRole('alert')).toHaveTextContent('It tries again the next time the app starts.');
    await user.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it('web update: Update available, Reload', async () => {
    const onReload = vi.fn();
    const { user } = renderBanners({ webUpdate: { onReload } });
    expect(screen.getByRole('status')).toHaveTextContent('Update available');
    await user.click(screen.getByRole('button', { name: 'Reload' }));
    expect(onReload).toHaveBeenCalledTimes(1);
  });

  it('install offer: a quiet note with Install and Dismiss; on iOS the steps and no Install', async () => {
    const onInstall = vi.fn();
    const onDismiss = vi.fn();
    const { user, rerender } = renderBanners({ install: { ios: false, onInstall, onDismiss } });
    const note = screen.getByRole('note');
    expect(note).toHaveTextContent('Install Semaphore Chat');
    await user.click(within(note).getByRole('button', { name: 'Install' }));
    await user.click(within(note).getByRole('button', { name: 'Dismiss' }));
    expect(onInstall).toHaveBeenCalledTimes(1);
    expect(onDismiss).toHaveBeenCalledTimes(1);

    rerender(<ShellBanners {...NO_BANNERS} install={{ ios: true, onInstall, onDismiss }} />);
    expect(screen.getByRole('note')).toHaveTextContent('In Safari, tap Share, then Add to Home Screen.');
    expect(screen.queryByRole('button', { name: 'Install' })).toBeNull();
  });

  it('six pending at wide (the default here): the three most urgent, in order', () => {
    const { container } = renderBanners(SIX);
    const texts = [...container.querySelectorAll('[role="status"], [role="alert"], [role="note"]')].map((el) => el.textContent);
    expect(texts).toEqual([
      expect.stringContaining('is calling'),
      expect.stringContaining("Can't reach the server"),
      expect.stringContaining('desktop app'),
    ]);
  });
});

describe('the native app offer', () => {
  it('a quiet note with Download, the other packages and Dismiss', async () => {
    const onDownload = vi.fn();
    const onOpen = vi.fn();
    const onDismiss = vi.fn();
    const { user } = renderBanners({
      nativeApp: { ...nativeApp, onDownload, onDismiss, otherPackages: { label: 'Other packages', onOpen } },
    });
    const note = screen.getByRole('note');
    expect(note).toHaveTextContent('Get the desktop app');
    await user.click(within(note).getByRole('button', { name: 'Download' }));
    await user.click(within(note).getByRole('button', { name: 'Other packages' }));
    await user.click(within(note).getByRole('button', { name: 'Dismiss' }));
    expect([onDownload, onOpen, onDismiss].map((fn) => fn.mock.calls.length)).toEqual([1, 1, 1]);
  });

  it('never stacks: any other banner, loud or quiet, holds it back', () => {
    expect(visibleBanners({ ...NO_BANNERS, nativeApp }, 'wide')).toEqual(['nativeApp']);
    for (const other of [
      { incomingCall: call },
      { connection: 'offline' as const },
      { webUpdate: SIX.webUpdate },
      { install: SIX.install },
      { update: { state: 'downloading' as const, progress: 1 } },
    ]) {
      expect(visibleBanners({ ...NO_BANNERS, ...other, nativeApp }, 'wide')).not.toContain('nativeApp');
    }
  });

  it('the model opens the links in a new tab and dismisses through the shared state', () => {
    const dismiss = vi.fn();
    native.nudge = {
      download: { title: 'T', text: 'x', url: 'https://d', otherPackages: { label: 'Other packages', url: 'https://p' } },
      dismiss,
    };
    const { result } = renderModel();
    result.current.nativeApp?.onDownload();
    result.current.nativeApp?.otherPackages?.onOpen();
    result.current.nativeApp?.onDismiss();
    expect(native.open.mock.calls).toEqual([['https://d'], ['https://p']]);
    expect(dismiss).toHaveBeenCalledTimes(1);
    native.nudge = null;
  });
});

describe('visibleBanners (the cap rule)', () => {
  it('two below wide, three at wide, by priority', () => {
    expect(visibleBanners(SIX, 'phone')).toEqual(['incomingCall', 'connection']);
    expect(visibleBanners(SIX, 'compact')).toEqual(['incomingCall', 'connection']);
    expect(visibleBanners(SIX, 'wide')).toEqual(['incomingCall', 'connection', 'signIn']);
  });

  it('one on a phone while the on-screen keyboard is up (the highest priority); the cap is back when it goes', () => {
    expect(visibleBanners(SIX, 'phone', true)).toEqual(['incomingCall']);
    expect(visibleBanners({ ...SIX, incomingCall: null }, 'phone', true)).toEqual(['connection']);
    expect(visibleBanners(SIX, 'phone', false)).toEqual(['incomingCall', 'connection']);
    // Only a phone: a tablet's keyboard leaves the cap as it is.
    expect(visibleBanners(SIX, 'compact', true)).toEqual(['incomingCall', 'connection']);
  });

  it('the view, keyboard up on a phone: one banner on one line, its actions still there', () => {
    const real = Object.getOwnPropertyDescriptor(window, 'visualViewport');
    const listeners = new Set<() => void>();
    Object.defineProperty(window, 'visualViewport', {
      configurable: true,
      get: () => ({
        height: window.innerHeight - 300,
        offsetTop: 0,
        scale: 1,
        addEventListener: (_: string, l: () => void) => listeners.add(l),
        removeEventListener: (_: string, l: () => void) => listeners.delete(l),
      }),
    });
    // A phone width: neither the wide nor the above-phone query matches.
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: false,
      media: query,
      addEventListener: noop,
      removeEventListener: noop,
    }));
    try {
      renderBanners(SIX);
      const alerts = document.querySelectorAll('[data-kit-alert-one-line]');
      expect(alerts).toHaveLength(1);
      expect(alerts[0]).toHaveTextContent('Priya Diallo is calling');
      expect(within(alerts[0] as HTMLElement).getByRole('button', { name: 'Join' })).toBeInTheDocument();
      expect(within(alerts[0] as HTMLElement).getByRole('button', { name: 'Decline' })).toBeInTheDocument();
      expect(screen.queryByText("Can't reach the server. Reconnecting…")).toBeNull();
    } finally {
      vi.unstubAllGlobals();
      if (real) Object.defineProperty(window, 'visualViewport', real);
      else delete (window as { visualViewport?: unknown }).visualViewport;
    }
  });

  it('the quiet ones (install, download progress) only when nothing else shows', () => {
    const quiet = { ...NO_BANNERS, install: SIX.install, update: { state: 'downloading' as const, progress: 5 } };
    expect(visibleBanners(quiet, 'wide')).toEqual(['install', 'downloading']);
    expect(visibleBanners({ ...quiet, webUpdate: SIX.webUpdate }, 'wide')).toEqual(['webUpdate']);
  });

  it('the update error before the update ready, and the web Reload waits while offline', () => {
    expect(visibleBanners({ ...NO_BANNERS, update: { state: 'error', onDismiss: noop } }, 'wide')).toEqual(['updateError']);
    expect(visibleBanners({ ...NO_BANNERS, webUpdate: SIX.webUpdate, connection: 'offline' }, 'wide')).toEqual(['connection']);
    expect(visibleBanners({ ...NO_BANNERS, webUpdate: SIX.webUpdate, connection: 'unreachable' }, 'wide')).toEqual([
      'connection',
      'webUpdate',
    ]);
  });
});

describe('useShellBannersModel (from the shared state)', () => {
  beforeEach(() => {
    ring.prompt = null;
    navigate.mockReset();
    toast.show.mockReset();
    connection.state = 'connected';
    pwa.online = true;
    pwa.webUpdate = null;
    pwa.install = null;
    dismissDesktopSignInNotice();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('is empty when nothing concerns the whole app', () => {
    const { result } = renderModel();
    expect(result.current).toEqual(NO_BANNERS);
    expect(visibleBanners(result.current, 'wide')).toEqual([]);
  });

  it('the browser offline shows at once, even with the socket still up', () => {
    pwa.online = false;
    expect(renderModel().result.current.connection).toBe('offline');
  });

  it('a first connect or a reconnect shows only once it lasts longer than the grace period', () => {
    vi.useFakeTimers();
    connection.state = 'connecting';
    const { result, rerender } = renderModel();
    expect(result.current.connection).toBeNull();
    act(() => vi.advanceTimersByTime(CONNECTION_GRACE_MS - 1));
    expect(result.current.connection).toBeNull();
    act(() => vi.advanceTimersByTime(1));
    expect(result.current.connection).toBe('connecting');

    // Connected: gone. A drop that recovers within the grace period never shows.
    connection.state = 'connected';
    rerender();
    expect(result.current.connection).toBeNull();
    connection.state = 'reconnecting';
    rerender();
    act(() => vi.advanceTimersByTime(CONNECTION_GRACE_MS / 2));
    connection.state = 'connected';
    rerender();
    act(() => vi.advanceTimersByTime(CONNECTION_GRACE_MS));
    expect(result.current.connection).toBeNull();

    connection.state = 'reconnecting';
    rerender();
    act(() => vi.advanceTimersByTime(CONNECTION_GRACE_MS));
    expect(result.current.connection).toBe('unreachable');
  });

  it('carries the web update and the install offer (Install ignored while one runs)', () => {
    const reload = vi.fn();
    const install = vi.fn(async () => undefined);
    const dismiss = vi.fn();
    pwa.webUpdate = { reload, reloading: false };
    pwa.install = { ios: false, install, installing: true, dismiss };
    const { result } = renderModel();
    result.current.webUpdate?.onReload();
    result.current.install?.onInstall();
    result.current.install?.onDismiss();
    expect(reload).toHaveBeenCalledTimes(1);
    expect(install).not.toHaveBeenCalled();
    expect(dismiss).toHaveBeenCalledTimes(1);
  });

  it('follows the ringing call, the sign-in notice and the update store', () => {
    const accept = vi.fn(async () => 'joined' as const);
    const decline = vi.fn();
    ring.prompt = {
      dmGroupId: 'dm-hangout',
      callerName: 'Priya Diallo',
      callerAvatarFileId: null,
      groupName: 'Hangout',
      accept,
      decline,
    };
    const { result } = renderModel();
    expect(result.current.incomingCall).toMatchObject({ callerName: 'Priya Diallo', groupName: 'Hangout' });
    result.current.incomingCall?.onJoin();
    expect(navigate).toHaveBeenCalledWith('/direct-messages/dm-hangout');
    // The conversation is on screen before the call takes it over.
    expect(navigate.mock.invocationCallOrder[0]).toBeLessThan(accept.mock.invocationCallOrder[0]);
    result.current.incomingCall?.onDecline();
    expect(accept).toHaveBeenCalledTimes(1);
    expect(decline).toHaveBeenCalledTimes(1);
    expect(toast.show).not.toHaveBeenCalled();

    act(() => showDesktopSignInNotice());
    expect(result.current.signIn?.message).toMatch(/desktop app just signed in/i);
    act(() => result.current.signIn?.onDismiss());
    expect(result.current.signIn).toBeNull();

    const quitAndInstall = vi.fn();
    let disconnect = () => undefined as void;
    act(() => {
      disconnect = connectAppUpdates(
        createFakeElectronAPI({
          onUpdateAvailable: emitOnSubscribe({ version: '1.4.0' }),
          onUpdateDownloaded: emitOnSubscribe({ version: '1.4.0' }),
          quitAndInstall,
        }),
      );
    });
    expect(result.current.update).toMatchObject({ state: 'ready', version: '1.4.0' });
    if (result.current.update?.state === 'ready') result.current.update.onRestart();
    expect(quitAndInstall).toHaveBeenCalledTimes(1);
    act(() => disconnect());
  });

  it('a banner Join that loses the race says so and leaves the ring up', async () => {
    const accept = vi.fn(async () => 'busy' as const);
    ring.prompt = {
      dmGroupId: 'dm-hangout',
      callerName: 'Priya Diallo',
      callerAvatarFileId: null,
      groupName: 'Hangout',
      accept,
      decline: vi.fn(),
    };
    const { result } = renderModel();
    await act(async () => {
      result.current.incomingCall?.onJoin();
    });
    expect(navigate).toHaveBeenCalledWith('/direct-messages/dm-hangout');
    expect(toast.show).toHaveBeenCalledWith({ tone: 'danger', message: "Couldn't join the call. Try again." });
  });

  it('a banner Join already on that conversation does not navigate', async () => {
    const accept = vi.fn(async () => 'joined' as const);
    ring.prompt = {
      dmGroupId: 'dm-hangout',
      callerName: 'Priya Diallo',
      callerAvatarFileId: null,
      groupName: 'Hangout',
      accept,
      decline: vi.fn(),
    };
    const { result } = renderModel(['/direct-messages/dm-hangout']);
    await act(async () => {
      result.current.incomingCall?.onJoin();
    });
    expect(navigate).not.toHaveBeenCalled();
    expect(accept).toHaveBeenCalledTimes(1);
  });
});

describe("the desktop app's notice of the native app", () => {
  const move = (over: Partial<NonNullable<ShellBannersModel['nativeMove']>> = {}) => ({
    moved: false,
    text: 'Semaphore Chat has a new desktop app that replaces this one.',
    actionLabel: 'Get the new app',
    onAction: vi.fn(),
    onLater: vi.fn(),
    ...over,
  });

  it('shows its text with its action and Later', async () => {
    const nativeMove = move();
    const { user } = renderBanners({ nativeMove });
    expect(screen.getByText('Semaphore Chat has a new desktop app that replaces this one.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Get the new app' }));
    await user.click(screen.getByRole('button', { name: 'Later' }));
    expect(nativeMove.onAction).toHaveBeenCalledTimes(1);
    expect(nativeMove.onLater).toHaveBeenCalledTimes(1);
  });

  it.each(Object.entries({
    incomingCall: call,
    connection: 'offline' as const,
    signIn: SIX.signIn,
    update: SIX.update,
    downloading: { state: 'downloading' as const, progress: 10 },
    webUpdate: SIX.webUpdate,
    install: SIX.install,
  }))('never stacks on another banner (%s)', (key, value) => {
    const model = { ...NO_BANNERS, nativeMove: move(), [key === 'downloading' ? 'update' : key]: value };
    expect(visibleBanners(model, 'wide')).not.toContain('nativeMove');
  });
});

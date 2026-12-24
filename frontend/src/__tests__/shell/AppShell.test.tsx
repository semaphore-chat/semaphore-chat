/**
 * The signed-in shell (shell/AppShell.tsx): registered routes show the shell, the debug pages show without it,
 * and whatever happens (a navigation, a width change, a crash, a slow or failed chunk) the call underneath is
 * never touched.
 *
 * Real: AppShell, VoiceSessionLayer, TrackSubscriptionProvider, AudioRenderer, VoiceProvider, the app's
 * ThemeProvider and the chooser. Fake: the LiveKit Room, the shell's chunk (a stub whose factory records that
 * it was loaded) and VoiceSessionEffects (mount counters).
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import React, { Suspense } from 'react';
import { act, screen, fireEvent } from '@testing-library/react';
import { Route, Routes, useLocation, useNavigate } from 'react-router-dom';
import type { Room } from 'livekit-client';
import { renderWithProviders } from '../test-utils';
import { BottomChromeProvider } from '../../contexts/BottomChromeContext';
import { VoiceProvider } from '../../contexts/VoiceProvider';
import { RoomContext } from '../../contexts/RoomContextDef';
import { VoiceActionType, VoiceSessionType, useVoiceDispatch, type VoiceAction } from '../../contexts/VoiceContext';
import { ThemeProvider } from '../../contexts/ThemeContext';
import { setRecoveryPending } from '../../data/voiceRecovery';
import { setCachedItem } from '../../utils/storage';
import { FIXTURES_KEY } from '../../shell/fixtureAccess';
import { ErrorBoundary } from '../../components/ErrorBoundary';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

vi.mock('../../hooks/useSocket', () => ({
  useSocket: vi.fn(() => null),
  useSocketConnected: () => false,
}));

const counts = vi.hoisted(() => ({ recoveryMounts: 0, effectsMounts: 0, effectsUnmounts: 0 }));
/** The new shell's chunk: `loaded` counts requests for it; `mode` says what the stub screen does. */
const lounge = vi.hoisted(() => ({
  loaded: 0,
  /** How many of the next loads fail like a chunk that is gone (a deploy) or offline. */
  failLoads: 0,
  /** While set, a load waits on this instead (it then fails or succeeds as the test says). */
  gate: null as Promise<never> | null,
  mode: 'ok' as 'ok' | 'throw' | 'suspend',
  never: new Promise<never>(() => {}),
}));

// The new shell's chunk is reached only through loadLoungeRoot (shell/loungeRootChunk.ts),
// so counting its calls proves the chunk is never even requested. The stub
// suspends by throwing a promise that never settles.
vi.mock('../../shell/loungeRootChunk', () => {
  const StubLoungeRoot = ({ choice }: { choice: { route: { path: string } } }) => {
    if (lounge.mode === 'throw') throw new Error('lounge screen crashed');
    if (lounge.mode === 'suspend') throw lounge.never;
    return <div data-shell="lounge" data-route={choice.route.path} />;
  };
  return {
    loadLoungeRoot: () => {
      lounge.loaded += 1;
      if (lounge.gate) return lounge.gate;
      if (lounge.failLoads > 0) {
        lounge.failLoads -= 1;
        return Promise.reject(new TypeError('Failed to fetch dynamically imported module: /assets/LoungeRoot-x.js'));
      }
      return Promise.resolve({ default: StubLoungeRoot });
    },
  };
});

vi.mock('../../hooks/useVoiceRecovery', async () => {
  const { useEffect: useMountEffect } = await import('react');
  return {
    useVoiceRecovery: () => {
      useMountEffect(() => {
        counts.recoveryMounts += 1;
      }, []);
    },
  };
});
vi.mock('../../components/Voice/VoiceSessionEffects', async () => {
  const { useEffect: useMountEffect } = await import('react');
  const FakeVoiceSessionEffects = () => {
    useMountEffect(() => {
      counts.effectsMounts += 1;
      return () => {
        counts.effectsUnmounts += 1;
      };
    }, []);
    return null;
  };
  return { default: FakeVoiceSessionEffects };
});
vi.mock('../../components/Voice/VoiceBottomBarContent', () => ({
  default: () => <div data-testid="voice-bar-content" />,
}));

// Every join the app starts (a route change must start none). The wrapper calls the real one if it is.
const voiceActions = vi.hoisted(() => ({ joinVoiceChannel: vi.fn() }));
vi.mock('../../features/voice/voiceActions', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../features/voice/voiceActions')>();
  return {
    ...actual,
    joinVoiceChannel: (...args: Parameters<typeof actual.joinVoiceChannel>) => {
      voiceActions.joinVoiceChannel(...args);
      return actual.joinVoiceChannel(...args);
    },
  };
});
vi.mock('../../hooks/useVoiceForegroundResync', () => ({ useVoiceForegroundResync: vi.fn() }));
vi.mock('../../hooks/useThemeSync', () => ({ useThemeSync: vi.fn() }));
vi.mock('../../hooks/useAppBadge', () => ({ useAppBadge: vi.fn() }));
vi.mock('../../hooks/usePushResync', () => ({ usePushResync: vi.fn() }));
vi.mock('../../hooks/useDesktopSignInNotice', () => ({ useDesktopSignInNotice: vi.fn() }));
vi.mock('../../components/LayoutProviders', () => ({
  LayoutProviders: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
import AppShell from '../../shell/AppShell';
import { renewLoungeRoot } from '../../shell/loungeRootLazy';
import { CHANNEL_CHAT_PATH, COMMUNITY_HOME_PATH, DM_CONVERSATION_PATH, LOUNGE_ROUTES, USER_SETTINGS_PATH, NOT_FOUND_PATH } from '../../shell/loungeRoutes';
import { forgetVoiceChannels, noteVoiceChannels } from '../../shell/voiceChannelMemory';
import { readShownShellKind } from '../../shell/shownShellKind';

// --- A viewport whose width can change, with real media-query listeners ------

interface FakeMediaQueryList {
  media: string;
  matches: boolean;
  listeners: Set<(e: { matches: boolean }) => void>;
}

function evaluate(query: string, width: number): boolean {
  if (query.includes('pointer') || query.includes('hover') || query.includes('prefers-')) return false;
  const min = /min-width:\s*(\d+)px/.exec(query);
  const max = /max-width:\s*(\d+)px/.exec(query);
  if (!min && !max) return false;
  return (!min || width >= Number(min[1])) && (!max || width <= Number(max[1]));
}

function createViewport(initialWidth: number) {
  let width = initialWidth;
  const lists: FakeMediaQueryList[] = [];
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => {
      const list: FakeMediaQueryList = { media: query, matches: evaluate(query, width), listeners: new Set() };
      lists.push(list);
      return {
        get matches() {
          return list.matches;
        },
        media: query,
        onchange: null,
        addListener: (l: (e: { matches: boolean }) => void) => list.listeners.add(l),
        removeListener: (l: (e: { matches: boolean }) => void) => list.listeners.delete(l),
        addEventListener: (_: string, l: (e: { matches: boolean }) => void) => list.listeners.add(l),
        removeEventListener: (_: string, l: (e: { matches: boolean }) => void) => list.listeners.delete(l),
        dispatchEvent: vi.fn(),
      };
    }),
  );
  return {
    setWidth(next: number) {
      width = next;
      for (const list of lists) {
        const matches = evaluate(list.media, width);
        if (matches === list.matches) continue;
        list.matches = matches;
        list.listeners.forEach((l) => l({ matches }));
      }
    },
  };
}

// --- A fake Room with one remote participant speaking ------------------------

type Listener = (...args: unknown[]) => void;

class FakeEmitter {
  private listeners = new Map<string, Set<Listener>>();
  on(event: string, l: Listener) {
    if (!this.listeners.has(event)) this.listeners.set(event, new Set());
    this.listeners.get(event)!.add(l);
    return this;
  }
  off(event: string, l: Listener) {
    this.listeners.get(event)?.delete(l);
    return this;
  }
  listenerCount(event: string) {
    return this.listeners.get(event)?.size ?? 0;
  }
}

function createRoom() {
  const track = {
    kind: 'audio',
    mediaStreamTrack: { enabled: true },
    attach: vi.fn((el: HTMLMediaElement) => el),
    detach: vi.fn((el?: HTMLMediaElement) => el),
    setVolume: vi.fn(),
    getVolume: vi.fn(() => 1),
  };
  const micPublication = {
    source: 'microphone',
    trackSid: 'TR_alice_mic',
    trackName: 'microphone',
    kind: 'audio',
    isSubscribed: true,
    isMuted: false,
    track,
    setSubscribed: vi.fn(),
  };
  const alice = Object.assign(new FakeEmitter(), {
    identity: 'alice',
    name: 'Alice',
    trackPublications: new Map([[micPublication.trackSid, micPublication]]),
    audioTrackPublications: new Map([[micPublication.trackSid, micPublication]]),
  });
  const room = Object.assign(new FakeEmitter(), {
    state: 'connected',
    remoteParticipants: new Map([['alice', alice]]),
    disconnect: vi.fn(),
    localParticipant: Object.assign(new FakeEmitter(), {
      identity: 'me',
      trackPublications: new Map(),
      isMicrophoneEnabled: true,
      setMicrophoneEnabled: vi.fn(async () => undefined),
    }),
  });
  return { room, track, micPublication };
}

const IN_A_CALL = {
  isConnected: true,
  contextType: VoiceSessionType.Channel,
  currentChannelId: 'vc-call',
  channelName: 'general',
  communityId: 'c-1',
  isPrivate: false,
  createdAt: '2026-01-01T00:00:00.000Z',
};

/** Handles on the router and the theme from inside the tree. */
const handles: {
  navigate?: ReturnType<typeof useNavigate>;
  dispatch?: (action: VoiceAction) => void;
  pathname?: string;
} = {};

/** App's top-level Suspense fallback: counts how often it is shown (it hides, and cleans up, the whole signed-in tree). */
const appSuspended = { shown: 0 };
function AppSuspended() {
  React.useEffect(() => {
    appSuspended.shown += 1;
  }, []);
  return <div data-testid="app-suspended" />;
}

/** A page without the shell (a debug page) that is still a lazy chunk the first time it renders. */
let slowPage = React.lazy(() => new Promise<{ default: React.FC }>(() => {}));
function renewSlowPage() {
  slowPage = React.lazy(
    () => new Promise<{ default: React.FC }>((resolve) => setTimeout(() => resolve({ default: () => <div data-testid="page" /> }), 30)),
  );
}
function Handles() {
  handles.navigate = useNavigate();
  handles.pathname = useLocation().pathname;
  handles.dispatch = useVoiceDispatch().dispatch;
  return null;
}

interface RenderOptions {
  route?: string;
  inCall?: boolean;
  /** Render AppShell inside real routes (its Outlet then shows the page). */
  withRoutes?: boolean;
  /** With routes: the `*` page is a lazy chunk not loaded yet. */
  slowPageRoute?: boolean;
}

function renderShell({
  route = '/community/c-1/channel/ch-1',
  inCall = true,
  withRoutes = false,
  slowPageRoute = false,
  entries,
}: RenderOptions & { entries?: string[] } = {}) {
  const { room, track, micPublication } = createRoom();
  const setRoom = vi.fn();
  const roomContext = inCall
    ? { room: room as unknown as Room, setRoom, getRoom: () => room as unknown as Room }
    : { room: null, setRoom, getRoom: () => null };
  const shell = withRoutes ? (
    <Routes>
      <Route path="/" element={<AppShell />}>
        <Route index element={slowPageRoute ? React.createElement(slowPage) : <div data-testid="page" />} />
        <Route path="*" element={slowPageRoute ? React.createElement(slowPage) : <div data-testid="page" />} />
      </Route>
    </Routes>
  ) : (
    <AppShell />
  );
  const view = renderWithProviders(
    // Anything reaching these would mean the switch's own boundaries failed.
    <ErrorBoundary fallback={<div data-testid="app-crashed" />}>
      <Suspense fallback={<AppSuspended />}>
        <ThemeProvider>
          <BottomChromeProvider>
            <VoiceProvider initialState={inCall ? IN_A_CALL : undefined}>
              <RoomContext.Provider value={roomContext}>
                <Handles />
                {shell}
              </RoomContext.Provider>
            </VoiceProvider>
          </BottomChromeProvider>
        </ThemeProvider>
      </Suspense>
    </ErrorBoundary>,
    { routerProps: entries ? { initialEntries: entries, initialIndex: entries.length - 1 } : { initialEntries: [route] } },
  );
  return { ...view, room, track, micPublication, setRoom };
}

/** Lets lazy chunks and effects settle. */
async function flush() {
  for (let i = 0; i < 3; i += 1) {
    await act(async () => {
      await Promise.resolve();
    });
  }
}

const loungeShell = (container: HTMLElement) => container.querySelector('[data-shell="lounge"]');
const bare = { default: { template: 'bare' as const, Body: () => null, useTitle: () => null } };

/** A stand-in for real screen modules: they would pull the kit in after the test environment is gone (D8). */
function stubScreens(...paths: string[]) {
  return paths.map((path) => vi.spyOn(LOUNGE_ROUTES.find((route) => route.path === path)!, 'load').mockResolvedValue(bare));
}

const openFixtures = () => sessionStorage.setItem(FIXTURES_KEY, 'lounge');

/** Stubs `location.reload`; returns the spy. */
function stubReload() {
  const reload = vi.fn();
  vi.spyOn(window, 'location', 'get').mockReturnValue({ ...window.location, reload } as Location);
  return reload;
}

let getUserMedia: ReturnType<typeof vi.fn>;

beforeEach(() => {
  voiceActions.joinVoiceChannel.mockClear();
  counts.recoveryMounts = 0;
  counts.effectsMounts = 0;
  counts.effectsUnmounts = 0;
  lounge.mode = 'ok';
  lounge.failLoads = 0;
  lounge.gate = null;
  setRecoveryPending(null);
  appSuspended.shown = 0;
  localStorage.clear();
  sessionStorage.clear();
  getUserMedia = vi.fn(async () => ({}));
  Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia }, configurable: true });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/** The call is the one the test started with: nothing about it was mounted again or torn down. */
function callProbe({ container, track, room, micPublication, setRoom }: ReturnType<typeof renderShell>) {
  const audio = container.querySelector('audio');
  expect(audio).not.toBeNull();
  // The subscription policy was applied once; nothing that follows applies it or listens again.
  const subscribeCalls = micPublication.setSubscribed.mock.calls.length;
  expect(subscribeCalls).toBeGreaterThan(0);
  const publishedListeners = room.listenerCount('trackPublished');
  expect(publishedListeners).toBeGreaterThan(0);
  return (step: string) => {
    expect(container.querySelectorAll('audio'), step).toHaveLength(1);
    expect(container.querySelector('audio'), step).toBe(audio);
    expect(track.attach, step).toHaveBeenCalledTimes(1);
    expect(track.detach, step).not.toHaveBeenCalled();
    expect(room.localParticipant.setMicrophoneEnabled, step).not.toHaveBeenCalled();
    expect(room.disconnect, step).not.toHaveBeenCalled();
    expect(setRoom, step).not.toHaveBeenCalled();
    expect(getUserMedia, step).not.toHaveBeenCalled();
    expect(voiceActions.joinVoiceChannel, step).not.toHaveBeenCalled();
    expect(counts.effectsMounts, step).toBe(1);
    expect(counts.effectsUnmounts, step).toBe(0);
    expect(counts.recoveryMounts, step).toBe(1);
    expect(screen.queryByTestId('app-crashed'), step).toBeNull();
    expect(appSuspended.shown, step).toBe(0);
    expect(micPublication.setSubscribed, step).toHaveBeenCalledTimes(subscribeCalls);
    expect(room.listenerCount('trackPublished'), step).toBe(publishedListeners);
  };
}

describe('which routes show the shell', () => {
  it.each([390, 820, 1440])('a registered route shows it at %d px, whatever an old setting says', async (width) => {
    stubScreens(COMMUNITY_HOME_PATH);
    createViewport(width);
    // Left in storage by an earlier version: ignored.
    localStorage.setItem('semaphore-theme', JSON.stringify({ newDesign: false, newDesignVersion: 2, newDesignKnown: true }));
    sessionStorage.setItem('semaphore-design-preview', 'classic');
    const { container } = renderShell({ route: '/community/c-1?design=classic', inCall: false });
    await flush();
    expect(loungeShell(container)).toHaveAttribute('data-route', COMMUNITY_HOME_PATH);
  });

  it('a debug page shows without the shell, inside the call layer', async () => {
    createViewport(1440);
    const { container } = renderShell({ route: '/debug/notifications', inCall: false, withRoutes: true });
    expect(await screen.findByTestId('page')).toBeInTheDocument();
    expect(loungeShell(container)).toBeNull();
  });

  it('a fixture shows with a ?design=lounge link on its first render, and is not found without one', async () => {
    createViewport(1440);
    stubScreens(NOT_FOUND_PATH);
    const without = renderShell({ route: '/__lounge', inCall: false });
    await flush();
    expect(loungeShell(without.container)).toHaveAttribute('data-route', NOT_FOUND_PATH);
    without.unmount();

    const linked = renderShell({ route: '/__lounge?design=lounge', inCall: false });
    await flush();
    expect(loungeShell(linked.container)).toHaveAttribute('data-route', '/__lounge');
  });

  it("loads the current route's screen ahead of time (M6), only for a route of the shell", async () => {
    createViewport(1440);
    const [load] = stubScreens(COMMUNITY_HOME_PATH);
    const debug = renderShell({ route: '/debug/notifications', inCall: false, withRoutes: true });
    await flush();
    expect(load).not.toHaveBeenCalled();
    act(() => handles.navigate!('/community/c-1'));
    await flush();
    expect(load).toHaveBeenCalled();
    debug.unmount();
  });
});

describe('the call across routes and widths', () => {
  it('keeps the Room, the mic and the same <audio> element, and joins nothing', async () => {
    stubScreens(COMMUNITY_HOME_PATH, CHANNEL_CHAT_PATH, USER_SETTINGS_PATH, DM_CONVERSATION_PATH);
    openFixtures();
    const viewport = createViewport(1440);
    const view = renderShell({ withRoutes: true });
    await flush();
    const expectSameCall = callProbe(view);

    for (const width of [390, 820, 1440]) {
      act(() => viewport.setWidth(width));
      for (const path of [
        '/community/c-1',
        '/community/c-1/channel/vc-1',
        USER_SETTINGS_PATH,
        '/direct-messages/dm-1',
        '/__lounge/settings/notifications',
        '/__lounge/community/c-1/room/vc-1',
        '/debug/notifications',
      ]) {
        act(() => handles.navigate!(path));
        await flush();
        expect(loungeShell(view.container) === null, `${path} at ${width}px`).toBe(path.startsWith('/debug'));
        expectSameCall(`${path} at ${width}px`);
      }
    }
    forgetVoiceChannels();
    noteVoiceChannels([]);
  });

  it('a DM call connecting in its conversation never shows the app loading fallback', async () => {
    stubScreens(DM_CONVERSATION_PATH);
    createViewport(1440);
    const { container } = renderShell({ route: '/direct-messages/dm-1', inCall: false, withRoutes: true });
    await flush();
    act(() =>
      handles.dispatch!({
        type: VoiceActionType.SetDmConnected,
        payload: { dmGroupId: 'dm-1', dmGroupName: 'Aiko' },
      }),
    );
    await flush();
    expect(loungeShell(container)).toHaveAttribute('data-route', DM_CONVERSATION_PATH);
    expect(appSuspended.shown).toBe(0);
  });

  it("Back and forward between a debug page that is still a lazy chunk and the shell never show App's fallback", async () => {
    stubScreens(COMMUNITY_HOME_PATH);
    createViewport(1440);
    renewSlowPage();
    const view = renderShell({ withRoutes: true, slowPageRoute: true, entries: ['/debug/notifications', '/community/c-1'] });
    await flush();
    const expectSameCall = callProbe(view);
    act(() => handles.navigate!(-1));
    expect(await screen.findByTestId('page')).toBeInTheDocument();
    expectSameCall('back to the debug page');
    act(() => handles.navigate!(1));
    await flush();
    expect(loungeShell(view.container)).not.toBeNull();
    expectSameCall('forward to the shell');
  });
});

const FAILED = 'Semaphore Chat could not load';

describe('a shell that cannot be shown', () => {
  beforeEach(() => {
    stubScreens(COMMUNITY_HOME_PATH);
    createViewport(1440);
    vi.spyOn(console, 'error').mockImplementation(() => {});
  });

  it('a crash shows Retry and Reload, and keeps the call up', async () => {
    lounge.mode = 'throw';
    const view = renderShell({ route: '/community/c-1' });
    await flush();
    expect(screen.getByRole('heading', { name: FAILED })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Reload' })).toBeInTheDocument();
    expect(screen.getByRole('alert')).toHaveTextContent('Your call is still connected. Reload ends it.');
    callProbe(view)('crashed');

    lounge.mode = 'ok';
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await flush();
    expect(loungeShell(view.container)).not.toBeNull();
    callProbe(view)('retried');
  });

  it('a chunk that fails once: Retry loads it, with the same call and no reload', async () => {
    const reload = stubReload();
    lounge.failLoads = 1;
    renewLoungeRoot(); // a first load in this page, not the one earlier tests resolved
    const view = renderShell({ route: '/community/c-1' });
    await flush();
    const expectSameCall = callProbe(view);
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await flush();
    expect(loungeShell(view.container)).not.toBeNull();
    expect(screen.queryByText(FAILED)).toBeNull();
    expect(reload).not.toHaveBeenCalled();
    expectSameCall('retried');
  });

  it('a chunk the browser will not load again, in a call: Retry never reloads; Reload does', async () => {
    const reload = stubReload();
    lounge.failLoads = Number.POSITIVE_INFINITY;
    renewLoungeRoot();
    const view = renderShell({ route: '/community/c-1' });
    await flush();
    const expectSameCall = callProbe(view);
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await flush();
    expect(screen.getByRole('alert')).toHaveTextContent('It still could not load.');
    expect(reload).not.toHaveBeenCalled();
    expectSameCall('still failing');
    fireEvent.click(screen.getByRole('button', { name: 'Reload' }));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('a chunk the browser will not load again, out of a call: Retry reloads the page', async () => {
    const reload = stubReload();
    lounge.failLoads = Number.POSITIVE_INFINITY;
    renewLoungeRoot();
    renderShell({ route: '/community/c-1', inCall: false });
    await flush();
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await flush();
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('offline, Retry does not reload into a browser error page', async () => {
    const reload = stubReload();
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    lounge.failLoads = Number.POSITIVE_INFINITY;
    renewLoungeRoot();
    renderShell({ route: '/community/c-1', inCall: false });
    await flush();
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await flush();
    expect(reload).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent('It still could not load.');
  });

  it('a shell still loading shows the spinner and keeps the call up', async () => {
    renewLoungeRoot(); // not the one an earlier test failed to load
    lounge.mode = 'suspend';
    const view = renderShell({ route: '/community/c-1' });
    await flush();
    expect(screen.getByRole('progressbar')).toBeInTheDocument();
    expect(readShownShellKind()).toBe('classic');
    callProbe(view)('loading');
  });
});

/** A Retry that is still loading: `fail()` then rejects it, as a chunk that is gone does. */
function holdLoad() {
  let fail!: () => Promise<void>;
  const gate = new Promise<never>((_resolve, reject) => {
    fail = async () => {
      await act(async () => reject(new TypeError('Failed to fetch dynamically imported module')));
    };
  });
  gate.catch(() => {});
  lounge.gate = gate;
  return () => fail();
}

const WARNING = 'Your call is still connected. Reload ends it.';

describe('a Retry never reloads the page under a call', () => {
  beforeEach(() => {
    stubScreens(COMMUNITY_HOME_PATH);
    createViewport(1440);
    vi.spyOn(console, 'error').mockImplementation(() => {});
    lounge.failLoads = 1;
    renewLoungeRoot();
  });

  /** The failed screen, out of a call. */
  async function failedOutOfCall() {
    const reload = stubReload();
    renderShell({ route: '/community/c-1', inCall: false });
    await flush();
    expect(screen.getByRole('alert')).not.toHaveTextContent(WARNING);
    return reload;
  }

  it.each([
    ['that connects', { type: VoiceActionType.SetDmConnected, payload: { dmGroupId: 'dm-1', dmGroupName: 'Aiko' } }],
    ['that is still joining', { type: VoiceActionType.SetConnecting, payload: true, dmGroupId: 'dm-1' }],
  ] as const)('for a call %s while the load runs', async (_name, action) => {
    const reload = await failedOutOfCall();
    const fail = holdLoad();
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    act(() => handles.dispatch!(action as VoiceAction));
    await fail();
    expect(reload).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent(WARNING);
  });

  it('for a call being recovered', async () => {
    const reload = await failedOutOfCall();
    const fail = holdLoad();
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    act(() => setRecoveryPending('vc-1'));
    await fail();
    expect(reload).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent(WARNING);
  });

  it('for a saved connection whose recovery has not started', async () => {
    setCachedItem('semaphore_voice_connection', { contextType: VoiceSessionType.Channel, timestamp: Date.now() });
    const reload = stubReload();
    renderShell({ route: '/community/c-1', inCall: false });
    await flush();
    expect(screen.getByRole('alert')).toHaveTextContent(WARNING);
    const fail = holdLoad();
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await fail();
    expect(reload).not.toHaveBeenCalled();
  });
});

describe('a debug page that will not load', () => {
  it('keeps the call, offers Reload with its warning, and a way back without one', async () => {
    createViewport(1440);
    stubScreens(COMMUNITY_HOME_PATH, NOT_FOUND_PATH);
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const reload = stubReload();
    slowPage = React.lazy(() => Promise.reject(new TypeError('Failed to fetch dynamically imported module')));
    const view = renderShell({ withRoutes: true, slowPageRoute: true, entries: ['/community/c-1'] });
    await flush();
    const expectSameCall = callProbe(view);
    act(() => handles.navigate!('/debug/notifications'));
    await flush();
    expect(screen.queryByTestId('app-crashed')).toBeNull();
    expectSameCall('the page failed');
    expect(screen.getByText(WARNING)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Reload' }));
    expect(reload).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: 'Back to the app' }));
    await flush();
    expect(handles.pathname).toBe('/');
    expectSameCall('back in the app');
  });
});

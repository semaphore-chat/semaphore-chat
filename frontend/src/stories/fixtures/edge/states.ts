/**
 * Fixture helpers for the "states" edge-case area (network / loading /
 * error / empty states and theming) — used only by
 * `src/stories/edge/states/EdgeStates*.stories.tsx`.
 *
 * Plain `.ts` (no JSX) on purpose: this file exports both components and
 * functions, which `react-refresh/only-export-components` only polices in
 * `.tsx` files.
 *
 * What's here and why:
 *  - `edgeScreen()` — `defineScreen()` plus the app-level chrome the real
 *    app mounts around every authenticated screen but `StoryRoutes` doesn't
 *    (`OfflineBanner`, `UpdateToast`, `PWAInstallPrompt` from `App.tsx`;
 *    `ConnectionStatusBanner` from `AuthGate.tsx`), a socket-connected
 *    toggle, an optional "connected to voice" state (same fake-Room setup as
 *    `screens/VoiceConnected.stories.tsx`), and an optional per-story theme.
 *  - Per-story theme: Ladle's global `Provider` (`.ladle/components.tsx`)
 *    forces the app theme's *mode* to Ladle's own light/dark toggle, so a
 *    story can't choose its own mode through it. `edgeScreen({ theme })`
 *    instead nests a second, real app `ThemeProvider` (+ `CssBaseline`)
 *    around the story and serves the chosen settings from
 *    `GET /api/appearance-settings` — the app's own `useThemeSync()` (in
 *    `Layout.tsx`) then applies them exactly as it does on a real login
 *    ("server wins"). Nothing about the theme is hard-coded in the story.
 *  - Effects that drive browser-level state: being offline
 *    (`navigator.onLine`, which `OfflineBanner` reads on mount),
 *    a waiting service-worker update (`swUpdate.setUpdateAvailable`, what
 *    `main.tsx`'s `registerSW({ onNeedRefresh })` calls), and a captured
 *    `beforeinstallprompt` on an Android user agent (the only case
 *    `PWAInstallPrompt` shows — it's suppressed on desktop browsers).
 */
import React, { useEffect, useState } from 'react';
import { createElement as h, Fragment, type ReactNode } from 'react';
import CssBaseline from '@mui/material/CssBaseline';
import GlobalStyles from '@mui/material/GlobalStyles';
import { http, HttpResponse, delay, type HttpHandler } from 'msw';
import { ACCENT_PRIMARY } from '@semaphore-chat/shared';
import type { AppearanceSettingsResponseDto } from '../../../api-client/types.gen';
import { ThemeProvider } from '../../../contexts/ThemeContext';
import { VoiceSessionType, type VoiceState } from '../../../contexts/VoiceContext';
import { ConnectionStatusBanner } from '../../../components/ConnectionStatusBanner';
import { AppChrome } from '../../../components/PWA/AppChrome';
import { setUpdateAvailable, setUpdateHeld } from '../../../utils/swUpdate';
import { SandboxShell } from '../SandboxShell';
import { StoryRoutes } from '../StoryRoutes';
import { makeHandlers } from '../handlers';
import { createFakeVoiceRoom } from '../fakeRoom';
import { FakeRoomProvider } from '../FakeRoomProvider';
import type { LadleStoryComponent } from '../screenStory';
import type { Scenario, StoryTheme } from '../types';

// ── Handlers ─────────────────────────────────────────────────────────────

type Method = 'get' | 'post' | 'put' | 'patch' | 'delete';

/**
 * A request that never resolves while the story is on screen — the screenshot
 * sweep settles ~2s after load, so this pins a screen in its loading state.
 * Same as `withSlowEndpoint` with a long delay (MSW-served requests don't
 * block Playwright's `networkidle`, so a pending one doesn't stall the sweep).
 */
export function withHangingEndpoint(method: Method, path: string): HttpHandler {
  return http[method](path, async () => {
    await delay(10 * 60_000);
    return HttpResponse.json({});
  });
}

function appearanceHandler(scenario: Scenario, theme: StoryTheme): HttpHandler {
  return http.get('/api/appearance-settings', () =>
    HttpResponse.json({
      id: 'appearance-1',
      userId: scenario.me.id,
      themeMode: theme.mode,
      accentColor: theme.accentColor,
      intensity: theme.intensity,
      baseColor: ACCENT_PRIMARY[theme.accentColor],
      matchSystem: false,
      loadRemoteContent: scenario.loadRemoteContent ?? true,
      createdAt: '2025-01-01T00:00:00Z',
      updatedAt: '2025-01-01T00:00:00Z',
    } satisfies AppearanceSettingsResponseDto),
  );
}

// ── Effect components (render nothing) ───────────────────────────────────

/**
 * Report the browser as offline from the first render. `OfflineBanner`
 * reads `navigator.onLine` for its initial state, so it opens straight away
 * (this component renders before it — see `edgeScreen`).
 *
 * Deliberately NOT dispatching the window `offline` event: TanStack Query's
 * `onlineManager` listens to it and would pause the screen's own fixture
 * queries mid-load, leaving an empty/"?"-avatar screen that isn't the state
 * under test ("connectivity dropped while the app was open, cached data
 * still on screen"). Waiting for the data to load first and then
 * dispatching the event races the screenshot sweep's fixed settle delay
 * (desktop screens only finish loading ~2s after `networkidle`).
 */
export const StartOffline: React.FC = () => {
  useState(() => {
    Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => false });
    return null;
  });
  useEffect(
    () => () => {
      // Drop the own-property shadow so the prototype getter is visible again.
      delete (navigator as unknown as Record<string, unknown>).onLine;
    },
    [],
  );
  return null;
};

/** Signal "a new service worker is waiting" the same way `main.tsx`'s `onNeedRefresh` does. */
export const SignalUpdateAvailable: React.FC<{ held?: boolean }> = ({ held = false }) => {
  useEffect(() => {
    setUpdateAvailable(true);
    setUpdateHeld(held);
    return () => {
      setUpdateAvailable(false);
      setUpdateHeld(false);
    };
  }, [held]);
  return null;
};

// Chrome's reduced agent on a 32-bit ARM phone: the APK does not run there, so the browser's install offer is the one
// made (an arm64 one gets "Get the Android app" instead, stories `native-app-*`).
const ANDROID_CHROME_UA =
  'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36';
const ANDROID_PLATFORM = 'Linux armv7l';

/**
 * Pretend to be Chrome on Android and fire a (fake, never-actually-prompting)
 * `beforeinstallprompt` — `utils/installPrompt.ts` captures it exactly as it
 * would a real one. `PWAInstallPrompt` is deliberately hidden on desktop
 * browsers (`isDesktopBrowser()` is UA-based), so the UA spoof is what makes
 * it eligible; without it no viewport would ever show the snackbar.
 */
export const FireInstallPrompt: React.FC = () => {
  useEffect(() => {
    Object.defineProperty(navigator, 'userAgent', { configurable: true, get: () => ANDROID_CHROME_UA });
    Object.defineProperty(navigator, 'platform', { configurable: true, get: () => ANDROID_PLATFORM });
    const event = new Event('beforeinstallprompt', { cancelable: true });
    Object.assign(event, { prompt: () => Promise.resolve(), userChoice: new Promise(() => {}) });
    window.dispatchEvent(event);
    return () => {
      delete (navigator as unknown as Record<string, unknown>).userAgent;
      delete (navigator as unknown as Record<string, unknown>).platform;
      window.dispatchEvent(new Event('appinstalled'));
    };
  }, []);
  return null;
};

// ── edgeScreen ───────────────────────────────────────────────────────────

export interface EdgeScreenOptions {
  extraHandlers?: HttpHandler[];
  /** Extra overlay nodes (e.g. `ClickOnMount`s). */
  overlay?: ReactNode;
  /** Fake `SocketContext.isConnected` — `false` shows `ConnectionStatusBanner`. */
  isSocketConnected?: boolean;
  /** Connect "me" to the first community's first voice channel (voice bar showing). */
  voice?: boolean;
  /** Serve these appearance settings and apply them via the app's own sync path. */
  theme?: StoryTheme;
  offline?: boolean;
  updateAvailable?: boolean;
  /** With `updateAvailable`: Reload was held back for a call in another tab. */
  updateHeld?: boolean;
  installPrompt?: boolean;
}

function voiceSetup(scenario: Scenario): { voiceState: Partial<VoiceState>; wrap: (children: ReactNode) => ReactNode } {
  const community = scenario.communities[0];
  const channel = community.channels.find((c) => c.type === 'VOICE')!;
  const presence = scenario.voicePresenceByChannel[channel.id] ?? [];
  const room = createFakeVoiceRoom(scenario.me, presence);
  return {
    voiceState: {
      isConnected: true,
      contextType: VoiceSessionType.Channel,
      currentChannelId: channel.id,
      channelName: channel.name,
      communityId: community.id,
      isPrivate: false,
      createdAt: '2026-09-22T12:00:00Z',
    },
    wrap: (children) => h(FakeRoomProvider, { room, children }),
  };
}

/**
 * Like `defineScreen()`, plus the app-level chrome and edge-state toggles
 * described in this file's header.
 */
export function edgeScreen(scenario: Scenario, path: string, options: EdgeScreenOptions = {}): LadleStoryComponent {
  const voice = options.voice ? voiceSetup(scenario) : undefined;
  const Screen: LadleStoryComponent = () => {
    const routes: ReactNode = voice ? voice.wrap(h(StoryRoutes)) : h(StoryRoutes);
    const shell = h(SandboxShell, {
      path,
      voiceState: voice?.voiceState,
      isSocketConnected: options.isSocketConnected ?? true,
      overlay: h(
        Fragment,
        null,
        // App.tsx / AuthGate.tsx chrome, always mounted like in the real app.
        // (StartOffline must render before OfflineBanner reads navigator.onLine.)
        options.offline ? h(StartOffline) : null,
        h(ConnectionStatusBanner),
        // PWAInstallPrompt + UpdateToast + OfflineBanner, each behind its own
        // silent ErrorBoundary, exactly as App.tsx mounts them.
        h(AppChrome),
        options.updateAvailable ? h(SignalUpdateAvailable, { held: options.updateHeld }) : null,
        options.installPrompt ? h(FireInstallPrompt) : null,
        options.overlay ?? null,
      ),
      children: routes,
    });
    if (!options.theme) return shell;
    // Ladle paints its own light/dark `.ladle-background` layer (z-index
    // -1000) behind the story; with a story-chosen mode it shows through the
    // app's transparent panes instead of the app's own `body` background.
    return h(
      ThemeProvider,
      null,
      h(CssBaseline),
      h(GlobalStyles, { styles: { '.ladle-background': { display: 'none' } } }),
      shell,
    );
  };
  const extra = [...(options.extraHandlers ?? [])];
  if (options.theme) extra.push(appearanceHandler(scenario, options.theme));
  Screen.msw = makeHandlers(scenario, { extraHandlers: extra });
  Screen.path = path;
  return Screen;
}

// ── Scenario transforms for empty states ─────────────────────────────────

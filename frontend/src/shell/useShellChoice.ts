import { useDeferredValue, useEffect, useMemo, useState } from 'react';
import { useLocation } from 'react-router-dom';
import { useNewDesignKnown, useNewDesignSetting } from '../contexts/ThemeContext';
import { isElectron } from '../utils/platform';
import { chooseShell, type ShellChoice } from './chooseShell';
import { parseDesignParam, useDesignPreview } from './designPreview';
import { loadLoungeRoot } from './loungeRootChunk';
import { useShellWidthRange } from './widthRange';

/**
 * Whether the new design is on for this tab: a `?design=` parameter still in
 * the URL (App removes it right after the first render), then this tab's
 * preview override, then the account setting.
 */
export function useNewDesignEnabled(search: string): boolean {
  const setting = useNewDesignSetting();
  const preview = useDesignPreview();
  const param = parseDesignParam(search);
  if (param === 'lounge' || param === 'classic') {
    return param === 'lounge';
  }
  if (param === 'reset' || preview === null) {
    return setting;
  }
  return preview === 'lounge';
}

/** What the tab itself says about the design (a `?design=` parameter, else its preview), or null: the account decides. */
function useDesignOverride(search: string): 'lounge' | 'classic' | null {
  const preview = useDesignPreview();
  const param = parseDesignParam(search);
  if (param === 'lounge' || param === 'classic') {
    return param;
  }
  return param === 'reset' ? null : preview;
}

/**
 * The shell for the current location and width, or null while this browser does not yet know the signed-in account's
 * choice (a first sign-in): showing the default there would give someone who turned the new design off the new shell,
 * whose redirects then move them off the page they were on. `settingsUnavailable` (useThemeSync) ends the wait with
 * the default. A tab override and the desktop app never wait.
 *
 * Once the new design is on it preloads the new shell's chunk, and the screen of the registered route matching the
 * current path (M6), so a first entry goes from the old screen straight to the new one, without a blank frame between.
 */
export function useShellChoice(settingsUnavailable = false): ShellChoice | null {
  const { pathname, search } = useLocation();
  const enabled = useNewDesignEnabled(search);
  const override = useDesignOverride(search);
  // The test fixtures (`/__lounge...`) show only to a tab that asked for the new design itself.
  const fixtures = override === 'lounge';
  const width = useShellWidthRange();
  // The desktop app shows only the fixtures in the new shell (real screens are web-only for now).
  const electron = isElectron();

  const known = useNewDesignKnown();
  // One way only: a sign-out forgets the choice while this is still mounted, and must not bring the wait back.
  const [released, setReleased] = useState(false);
  if (!released && (known || settingsUnavailable)) setReleased(true);
  const waiting = !electron && override === null && !released && !known && !settingsUnavailable;

  // The route the current path would show in the new shell at this width, without the deferral.
  const upcoming = useMemo(
    () => chooseShell({ pathname, enabled, width, electron, fixtures }),
    [pathname, enabled, width, electron, fixtures],
  );
  const upcomingRoute = upcoming.kind === 'lounge' ? upcoming.route : null;

  useEffect(() => {
    if (enabled && !electron) {
      // A failure here is retried by the shell's own load, which shows it.
      loadLoungeRoot().catch(() => undefined);
    }
  }, [enabled, electron]);

  useEffect(() => {
    // Likewise: the frame's own load of the screen retries and shows a failure.
    upcomingRoute?.load().catch(() => undefined);
  }, [upcomingRoute]);

  // Deferred: the setting (a plain setState), the preview and the width (useSyncExternalStore) change
  // in synchronous renders. Switching shells mounts the other one, whose page may still be a lazy
  // chunk; in a synchronous render it would suspend up to App's top-level Suspense, which hides and
  // cleans up the whole signed-in tree, a call included. A deferred render that suspends shows no
  // fallback: the current screen stays until the new one is ready, as with a router navigation
  // (pathname changes are transitions already). `waiting` is deferred with them, so the end of the
  // wait and the account's value arrive in the same render.
  const shellEnabled = useDeferredValue(enabled);
  const shellFixtures = useDeferredValue(fixtures);
  const shellWidth = useDeferredValue(width);
  const shellWaiting = useDeferredValue(waiting);
  return useMemo(
    () =>
      shellWaiting
        ? null
        : chooseShell({
            pathname,
            enabled: shellEnabled,
            width: shellWidth,
            electron,
            fixtures: shellFixtures,
          }),
    [pathname, shellEnabled, shellWidth, electron, shellFixtures, shellWaiting],
  );
}

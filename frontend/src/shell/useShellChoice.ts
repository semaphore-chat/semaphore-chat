import { useDeferredValue, useContext, useEffect, useMemo } from 'react';
import { useLocation } from 'react-router-dom';
import { useNewDesignSetting } from '../contexts/ThemeContext';
import { VoiceSessionType, VoiceStateContext } from '../contexts/VoiceContext';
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

/**
 * The shell for the current location and width. Once the new design is on it preloads the new shell's
 * chunk, and the screen of the registered route matching the current path (M6), so a first entry
 * goes from the old screen straight to the new one, without a blank frame between.
 */
export function useShellChoice(): ShellChoice {
  const { pathname, search } = useLocation();
  const enabled = useNewDesignEnabled(search);
  const width = useShellWidthRange();
  // The desktop app shows only the fixtures in the new shell (real screens are web-only for now).
  const electron = isElectron();
  // The call you are in (or joining) when it is a DM's: that conversation stays the old shell's, whose page shows the
  // call's video (the new shell's stage is a channel's room). A join in flight has no `currentDmGroupId` yet, so the
  // reducer's `connectingDmGroupId` stands in. Read straight from the context (not `useVoice`, which throws): the
  // shell choice is rendered outside a VoiceProvider in some of the app's tests.
  const voice = useContext(VoiceStateContext);
  const callDmGroupId =
    voice !== null && (voice.isConnected ? voice.contextType === VoiceSessionType.Dm : voice.isConnecting)
      ? (voice.currentDmGroupId ?? voice.connectingDmGroupId ?? null)
      : null;
  // The route the current path would show in the new shell at this width, without the deferral.
  const upcoming = useMemo(
    () => chooseShell({ pathname, enabled, width, electron, callDmGroupId }),
    [pathname, enabled, width, electron, callDmGroupId],
  );
  const upcomingRoute = upcoming.kind === 'lounge' ? upcoming.route : null;

  useEffect(() => {
    if (enabled) {
      // A failure here is retried by the shell's own load, which shows it.
      loadLoungeRoot().catch(() => undefined);
    }
  }, [enabled]);

  useEffect(() => {
    // The classic page a call in a DM switches to (routes.tsx's lazy DirectMessagesPage): loaded ahead of the
    // shell change, which is the same module's chunk, so the deferred render below has it ready.
    if (callDmGroupId !== null) {
      import('../pages/DirectMessagesPage').catch(() => undefined);
    }
  }, [callDmGroupId]);

  useEffect(() => {
    // Likewise: the frame's own load of the screen retries and shows a failure.
    upcomingRoute?.load().catch(() => undefined);
  }, [upcomingRoute]);

  // Deferred: the setting (a plain setState), the preview and the width (useSyncExternalStore) change
  // in synchronous renders. So does the voice state (a reducer dispatch), which is why the call's DM
  // group is deferred too: switching shells mounts the other one, whose page may still be a lazy
  // chunk; in a synchronous render it would suspend up to App's top-level Suspense, which hides and
  // cleans up the whole signed-in tree, the call included. A deferred render that suspends shows no
  // fallback: the current screen stays until the new one is ready, as with a router navigation
  // (pathname changes are transitions already).
  const shellEnabled = useDeferredValue(enabled);
  const shellWidth = useDeferredValue(width);
  const shellCallDmGroupId = useDeferredValue(callDmGroupId);
  return useMemo(
    () =>
      chooseShell({
        pathname,
        enabled: shellEnabled,
        width: shellWidth,
        electron,
        callDmGroupId: shellCallDmGroupId,
      }),
    [pathname, shellEnabled, shellWidth, electron, shellCallDmGroupId],
  );
}

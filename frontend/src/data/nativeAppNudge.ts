/**
 * The web app's offer of the native app, shared by both shells. Headless.
 *
 * Both places that show it are inside the signed-in app (ClassicShell and the new shell's banner row), so it is
 * never offered before sign-in. Never in Electron. "Not now" hides it for 30 days. Stacking with other banners is
 * each shell's own rule.
 *
 * It does not follow momentary state: it shows only once nothing has stood against it for NATIVE_NUDGE_DELAY_MS
 * (between the two calls of a voice channel switch, or before a reload's rejoin starts, there is no call for a
 * moment). Once shown, a call, a ringing call or the browser going offline hides it at once, a lost socket only
 * after the connection banner's grace period.
 */
import { useCallback, useEffect, useState, useSyncExternalStore } from 'react';
import { useIncomingCall } from '../contexts/IncomingCallContext';
import { useNativeAppPlatform } from '../hooks/useNativeAppPlatform';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { nativeAppDownload, type NativeAppDownload } from '../utils/nativeApps';
import { CONNECTION_GRACE_MS, useConnectionState } from './connection';
import { useBrowserOnline } from './pwa';

export const NATIVE_NUDGE_DISMISS_KEY = 'native-app-nudge-dismissed';
const DISMISS_TTL_MS = 30 * 24 * 60 * 60 * 1000;
export const NATIVE_NUDGE_DELAY_MS = 3000;

/** A "not now" kept in storage for `ttlMs`, shared by every place that shows the same offer. */
export function createDismissal(key: string, ttlMs: number) {
  const listeners = new Set<() => void>();
  /** The dismissal in this page, for when storage cannot be written (a private window). */
  let memoryDismissedAt: number | null = null;

  const read = (): boolean => {
    if (memoryDismissedAt !== null && Date.now() - memoryDismissedAt < ttlMs) return true;
    try {
      const dismissedAt = parseInt(localStorage.getItem(key) ?? '', 10);
      return Number.isFinite(dismissedAt) && Date.now() - dismissedAt < ttlMs;
    } catch {
      return false;
    }
  };

  const subscribe = (listener: () => void): (() => void) => {
    listeners.add(listener);
    const onStorage = (event: StorageEvent) => {
      if (event.key === key) listener();
    };
    window.addEventListener('storage', onStorage);
    return () => {
      listeners.delete(listener);
      window.removeEventListener('storage', onStorage);
    };
  };

  return {
    read,
    subscribe,
    dismiss(): void {
      try {
        localStorage.setItem(key, Date.now().toString());
      } catch {
        memoryDismissedAt = Date.now();
      }
      listeners.forEach((listener) => listener());
    },
    /** For tests. */
    resetMemory(): void {
      memoryDismissedAt = null;
    },
  };
}

const dismissal = createDismissal(NATIVE_NUDGE_DISMISS_KEY, DISMISS_TTL_MS);
export const dismissNativeAppNudge = dismissal.dismiss;
export const resetNativeAppNudgeMemory = dismissal.resetMemory;

/** The download for this device (the settings entry): null in Electron and where there is no native app. */
export function useNativeAppDownload(): NativeAppDownload | null {
  const platform = useNativeAppPlatform();
  return platform && nativeAppDownload(platform);
}

/**
 * Whether an offer that is `wanted` may be on screen now: the waiting rules above. Needs the voice, socket and
 * incoming call providers.
 */
export function useSettledOffer(wanted: boolean): boolean {
  const { state } = useVoiceConnection();
  const online = useBrowserOnline();
  const connection = useConnectionState();
  const ringing = useIncomingCall().incomingCall !== null;
  const blocked = !wanted || state.isConnected || state.isConnecting || ringing || !online;
  const connected = connection === 'connected';
  const [shown, setShown] = useState(false);
  useEffect(() => {
    if (blocked) {
      setShown(false);
      return undefined;
    }
    // Nothing to wait for: shown with the server there, or not shown without it.
    if (shown === connected) return undefined;
    const timer = setTimeout(() => setShown(connected), connected ? NATIVE_NUDGE_DELAY_MS : CONNECTION_GRACE_MS);
    return () => clearTimeout(timer);
  }, [blocked, connected, shown]);
  return shown && !blocked;
}

/** The offer to show now, or null. Needs the voice, socket and incoming call providers. */
export function useNativeAppNudge(): { download: NativeAppDownload; dismiss(): void } | null {
  const download = useNativeAppDownload();
  const dismissed = useSyncExternalStore(dismissal.subscribe, dismissal.read, () => false);
  const shown = useSettledOffer(download !== null && !dismissed);
  const dismiss = useCallback(() => dismissal.dismiss(), []);
  return shown && download ? { download, dismiss } : null;
}

/** Opens a download or release page in a new tab. */
export function openInNewTab(url: string): void {
  window.open(url, '_blank', 'noopener,noreferrer');
}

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
import { useElectronAPI } from '../contexts/ElectronContext';
import { useIncomingCall } from '../contexts/IncomingCallContext';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { detectNativeAppPlatform, nativeAppDownload, type NativeAppDownload } from '../utils/nativeApps';
import { CONNECTION_GRACE_MS, useConnectionState } from './connection';
import { useBrowserOnline } from './pwa';

export const NATIVE_NUDGE_DISMISS_KEY = 'native-app-nudge-dismissed';
const DISMISS_TTL_MS = 30 * 24 * 60 * 60 * 1000;
export const NATIVE_NUDGE_DELAY_MS = 3000;

const listeners = new Set<() => void>();
/** The dismissal in this page, for when storage cannot be written (a private window). */
let memoryDismissedAt: number | null = null;

function readDismissed(): boolean {
  if (memoryDismissedAt !== null && Date.now() - memoryDismissedAt < DISMISS_TTL_MS) return true;
  try {
    const dismissedAt = parseInt(localStorage.getItem(NATIVE_NUDGE_DISMISS_KEY) ?? '', 10);
    return Number.isFinite(dismissedAt) && Date.now() - dismissedAt < DISMISS_TTL_MS;
  } catch {
    return false;
  }
}

function subscribeDismissed(listener: () => void): () => void {
  listeners.add(listener);
  const onStorage = (event: StorageEvent) => {
    if (event.key === NATIVE_NUDGE_DISMISS_KEY) listener();
  };
  window.addEventListener('storage', onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener('storage', onStorage);
  };
}

export function dismissNativeAppNudge(): void {
  try {
    localStorage.setItem(NATIVE_NUDGE_DISMISS_KEY, Date.now().toString());
  } catch {
    memoryDismissedAt = Date.now();
  }
  listeners.forEach((listener) => listener());
}

/** For tests. */
export function resetNativeAppNudgeMemory(): void {
  memoryDismissedAt = null;
}

/** The download for this device (the settings entry): null in Electron and where there is no native app. */
export function useNativeAppDownload(): NativeAppDownload | null {
  const electron = useElectronAPI() !== null;
  if (electron || typeof navigator === 'undefined') return null;
  const platform = detectNativeAppPlatform({ userAgent: navigator.userAgent, platform: navigator.platform });
  return platform && nativeAppDownload(platform);
}

/** The offer to show now, or null. Needs the voice, socket and incoming call providers. */
export function useNativeAppNudge(): { download: NativeAppDownload; dismiss(): void } | null {
  const download = useNativeAppDownload();
  const dismissed = useSyncExternalStore(subscribeDismissed, readDismissed, () => false);
  const { state } = useVoiceConnection();
  const online = useBrowserOnline();
  const connection = useConnectionState();
  const ringing = useIncomingCall().incomingCall !== null;
  const dismiss = useCallback(() => dismissNativeAppNudge(), []);
  const blocked = !download || dismissed || state.isConnected || state.isConnecting || ringing || !online;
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
  return shown && !blocked ? { download, dismiss } : null;
}

/** Opens a download or release page in a new tab. */
export function openInNewTab(url: string): void {
  window.open(url, '_blank', 'noopener,noreferrer');
}

/**
 * The web app's offer of the native app, shared by both shells. Headless.
 *
 * Both places that show it are inside the signed-in app (ClassicShell and the new shell's banner row), so it is
 * never offered before sign-in. Never in Electron. The offer waits while a call is on or the server cannot be
 * reached; "Not now" hides it for 30 days. Stacking with other banners is each shell's own rule.
 */
import { useCallback, useSyncExternalStore } from 'react';
import { useElectronAPI } from '../contexts/ElectronContext';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { detectNativeAppPlatform, nativeAppDownload, type NativeAppDownload } from '../utils/nativeApps';
import { useConnectionState } from './connection';
import { useBrowserOnline } from './pwa';

export const NATIVE_NUDGE_DISMISS_KEY = 'native-app-nudge-dismissed';
const DISMISS_TTL_MS = 30 * 24 * 60 * 60 * 1000;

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

/** The offer to show now, or null. Needs the voice and socket providers. */
export function useNativeAppNudge(): { download: NativeAppDownload; dismiss(): void } | null {
  const download = useNativeAppDownload();
  const dismissed = useSyncExternalStore(subscribeDismissed, readDismissed, () => false);
  const { state } = useVoiceConnection();
  const online = useBrowserOnline();
  const connection = useConnectionState();
  const dismiss = useCallback(() => dismissNativeAppNudge(), []);
  if (!download || dismissed || state.isConnected || state.isConnecting) return null;
  if (!online || connection !== 'connected') return null;
  return { download, dismiss };
}

/** Opens a download or release page in a new tab. */
export function openInNewTab(url: string): void {
  window.open(url, '_blank', 'noopener,noreferrer');
}

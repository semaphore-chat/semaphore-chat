/**
 * The desktop app's notice that the native app replaces it, shared by both shells. Headless.
 *
 * The Electron main process says how this copy was installed (only where the native app can run) and whether
 * the native app has signed in (electron/native-move.ts); the server must let the native app sign in through the
 * browser. Outside Electron, and with a desktop bridge that lacks any of this, there is nothing.
 *
 * The banner waits like the web app's offer (data/nativeAppNudge: never during or while joining a call, and so on).
 * "Later" hides it for 7 days. Both places are inside the signed-in app, so it is never shown before sign-in.
 */
import { useCallback, useSyncExternalStore } from 'react';
import { useQuery } from '@tanstack/react-query';
import { instanceControllerGetPublicSettingsOptions } from '../api-client/@tanstack/react-query.gen';
import { useElectronAPI } from '../contexts/ElectronContext';
import type { ElectronAPI, NativePackage } from '../types/electron-api';
import { logger } from '../utils/logger';
import { collectNativeHandover } from '../utils/nativeHandover';
import { createDismissal, useSettledOffer } from './nativeAppNudge';

export const NATIVE_MOVE_DISMISS_KEY = 'native-move-dismissed';
/** "Later" on the finished notice: its own, so having put the offer off does not hide it. */
export const NATIVE_MOVED_DISMISS_KEY = 'native-moved-dismissed';
const DISMISS_TTL_MS = 7 * 24 * 60 * 60 * 1000;
/** How often to look again for the native app having signed in (also at each window focus). */
const STATUS_REFRESH_MS = 5 * 60 * 1000;

export const NATIVE_MOVE_TEXT = 'Semaphore Chat has a new desktop app that replaces this one.';
export const NATIVE_MOVED_TEXT = "You're using the new app. You can remove this one.";

const offerDismissal = createDismissal(NATIVE_MOVE_DISMISS_KEY, DISMISS_TTL_MS);
const movedDismissal = createDismissal(NATIVE_MOVED_DISMISS_KEY, DISMISS_TTL_MS);

/** For tests. */
export function resetNativeMoveMemory(): void {
  offerDismissal.resetMemory();
  movedDismissal.resetMemory();
  setDialogOpen(false);
}

type MoveAPI = ElectronAPI &
  Required<Pick<ElectronAPI, 'getNativeMove' | 'openNativeAppDownload' | 'saveNativeHandover'>>;

/** The bridge when it has everything this needs. */
function useMoveAPI(): MoveAPI | null {
  const api = useElectronAPI();
  return api?.getNativeMove && api.openNativeAppDownload && api.saveNativeHandover ? (api as MoveAPI) : null;
}

export interface NativeMove {
  package: NativePackage;
  /** The native app has signed in: the notice now says this one can go. */
  moved: boolean;
}

/** What there is to tell this install about the native app, or null. */
export function useNativeMove(): NativeMove | null {
  const api = useMoveAPI();
  const { data: status } = useQuery({
    queryKey: ['electron', 'native-move'],
    queryFn: () => api!.getNativeMove(),
    enabled: api !== null,
    staleTime: 0,
    refetchOnWindowFocus: 'always',
    refetchInterval: STATUS_REFRESH_MS,
    retry: false,
  });
  const { data: settings } = useQuery({ ...instanceControllerGetPublicSettingsOptions(), enabled: api !== null });
  if (!api || !status?.package) return null;
  // Someone already using it needs no server check.
  if (!status.moved && settings?.appBrowserLogin !== true) return null;
  return { package: status.package, moved: status.moved };
}

let dialogOpen = false;
const dialogListeners = new Set<() => void>();

function setDialogOpen(open: boolean): void {
  if (open === dialogOpen) return;
  dialogOpen = open;
  dialogListeners.forEach((listener) => listener());
}

function subscribeDialog(listener: () => void): () => void {
  dialogListeners.add(listener);
  return () => {
    dialogListeners.delete(listener);
  };
}

/** Opens the dialog, after handing the native app the newest server address and settings. */
function useOpenNativeMove(): () => void {
  const api = useMoveAPI();
  return useCallback(() => {
    api?.saveNativeHandover(collectNativeHandover()).catch((error) => {
      logger.warn('[nativeMove] could not save the handover:', error);
    });
    setDialogOpen(true);
  }, [api]);
}

/** For the settings entry. */
export function useNativeMoveEntry(): (NativeMove & { open(): void }) | null {
  const move = useNativeMove();
  const open = useOpenNativeMove();
  return move && { ...move, open };
}

export interface NativeMoveNotice {
  moved: boolean;
  text: string;
  actionLabel: string;
  onAction(): void;
  /** "Later": 7 days. */
  onLater(): void;
}

/** The banner to show now, or null. Needs the voice, socket and incoming call providers. */
export function useNativeMoveNotice(): NativeMoveNotice | null {
  const move = useNativeMove();
  const open = useOpenNativeMove();
  const dismissal = move?.moved ? movedDismissal : offerDismissal;
  const dismissed = useSyncExternalStore(dismissal.subscribe, dismissal.read, () => false);
  const shown = useSettledOffer(move !== null && !dismissed);
  if (!shown || !move) return null;
  return {
    moved: move.moved,
    text: move.moved ? NATIVE_MOVED_TEXT : NATIVE_MOVE_TEXT,
    actionLabel: move.moved ? 'How to remove it' : 'Get the new app',
    onAction: open,
    onLater: dismissal.dismiss,
  };
}

export interface NativeMoveDialogState extends NativeMove {
  open: boolean;
  onClose(): void;
  onDownload(): void;
}

/** The one dialog of a shell. */
export function useNativeMoveDialog(): NativeMoveDialogState | null {
  const api = useMoveAPI();
  const move = useNativeMove();
  const open = useSyncExternalStore(subscribeDialog, () => dialogOpen, () => false);
  if (!api || !move) return null;
  return {
    ...move,
    open,
    onClose: () => setDialogOpen(false),
    onDownload: () => {
      api.openNativeAppDownload().catch((error) => logger.warn('[nativeMove] could not open the download:', error));
    },
  };
}

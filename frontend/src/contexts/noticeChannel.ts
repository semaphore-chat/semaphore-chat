/**
 * The app's one transient notice (`showNotification`), between its owner and its presenter.
 *
 * NotificationProvider (AuthGate, above the shell) owns the notice: the latest one wins. It publishes
 * the notice here, and the shell presents it as a kit toast (shell/lounge/frame/ShellEffects). The
 * notice is put away only once it has been shown for its time, so one asked for while no shell is on
 * screen is not lost.
 */
import { useSyncExternalStore } from 'react';

export type NotificationSeverity = 'success' | 'info' | 'warning' | 'error';

export interface Notice {
  /** Changes with every `showNotification`, even for the same text. */
  readonly key: number;
  readonly message: string;
  readonly severity: NotificationSeverity;
}

interface Owner {
  dismiss(key: number): void;
}

let current: Notice | null = null;
let owner: Owner | null = null;
const listeners = new Set<() => void>();

type NoticeRequester = (message: string, severity?: NotificationSeverity) => void;
let requester: NoticeRequester | null = null;

/** NotificationProvider: register how a new notice is requested from outside React. Returns the unregister. */
export function registerNoticeRequester(next: NoticeRequester): () => void {
  requester = next;
  return () => {
    if (requester === next) requester = null;
  };
}

/** Shows the app's transient notice (the same notice as `useNotification().showNotification`). */
export function showNotice(message: string, severity: NotificationSeverity = 'info'): void {
  requester?.(message, severity);
}

/** NotificationProvider: the notice now (null when none shows) and how to put it away. */
export function publishNotice(notice: Notice | null, by: Owner | null): void {
  owner = by;
  if (notice === current) return;
  current = notice;
  listeners.forEach((listener) => listener());
}

/** The presenter: the notice has had its time. Ignored if a newer one replaced it. */
export function dismissNotice(key: number): void {
  owner?.dismiss(key);
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function readNotice(): Notice | null {
  return current;
}

/** The notice showing now, for the shell's presenter. */
export function useNotice(): Notice | null {
  return useSyncExternalStore(subscribe, readNotice, () => null);
}

/**
 * "Your account was signed in to on another device": a banner that stays until dismissed. Headless.
 *
 * useDesktopSignInNotice (AppShell) hears the server event once and raises it.
 */
import { useSyncExternalStore } from 'react';

export const DESKTOP_SIGN_IN_MESSAGE =
  "Your account was signed in to on another device. If this wasn't you, sign it out in Settings > Sessions. Then change your password if you can.";

let pending = false;
const listeners = new Set<() => void>();

function set(next: boolean): void {
  if (next === pending) return;
  pending = next;
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Whether the notice is pending (for tests and the session teardown). */
export function readDesktopSignInNotice(): boolean {
  return pending;
}

/** Shows the notice (a second sign-in while it shows keeps the one notice). */
export function showDesktopSignInNotice(): void {
  set(true);
}

export function dismissDesktopSignInNotice(): void {
  set(false);
}

/** The notice while it shows, with its dismiss; null otherwise. */
export function useDesktopSignInBanner(): { message: string; dismiss(): void } | null {
  const shown = useSyncExternalStore(subscribe, () => pending, () => false);
  return shown ? { message: DESKTOP_SIGN_IN_MESSAGE, dismiss: dismissDesktopSignInNotice } : null;
}

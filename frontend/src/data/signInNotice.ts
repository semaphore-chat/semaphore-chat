/**
 * "Your account was signed in to on another device", or "a sign-in provider was connected": a
 * banner that stays until dismissed. Headless.
 *
 * useDesktopSignInNotice (AppShell) hears the server event once and raises it.
 */
import { useSyncExternalStore } from 'react';
import type { DesktopSignInPayload } from '@semaphore-chat/shared';

export const DESKTOP_SIGN_IN_MESSAGE =
  "Your account was signed in to on another device. If this wasn't you, sign it out in Settings > Sessions. Then change your password if you can.";
export const PROVIDER_LINKED_MESSAGE =
  "A sign-in provider was connected to your account. If this wasn't you, disconnect it in Settings > Sessions.";

type Kind = NonNullable<DesktopSignInPayload['kind']>;

let pending: Kind | null = null;
const listeners = new Set<() => void>();

function set(next: Kind | null): void {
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
  return pending !== null;
}

/**
 * Shows the notice (a second sign-in while it shows keeps the one notice). A later sign-in doesn't
 * replace the warning about a connected provider.
 */
export function showDesktopSignInNotice(kind: Kind = 'signIn'): void {
  set(pending === 'link' ? pending : kind);
}

export function dismissDesktopSignInNotice(): void {
  set(null);
}

/** The notice while it shows, with its dismiss; null otherwise. */
export function useDesktopSignInBanner(): { message: string; dismiss(): void } | null {
  const shown = useSyncExternalStore(subscribe, () => pending, () => null);
  if (!shown) return null;
  return {
    message: shown === 'link' ? PROVIDER_LINKED_MESSAGE : DESKTOP_SIGN_IN_MESSAGE,
    dismiss: dismissDesktopSignInNotice,
  };
}

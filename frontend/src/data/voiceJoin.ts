import { useSyncExternalStore } from 'react';

export type VoiceJoinMode = 'full' | 'listen-only' | 'none';

/**
 * Pure: which join controls a user gets from their channel capabilities.
 * No CONNECT → no button at all; CONNECT without SPEAK (incl. a community
 * timeout) → a single listen-only join; otherwise "Join voice" + "Join muted".
 */
export function voiceJoinMode(can: { connect: boolean; speak: boolean }): VoiceJoinMode {
  if (!can.connect) return 'none';
  if (!can.speak) return 'listen-only';
  return 'full';
}

/**
 * The call place whose Join button is pressed, from the press until its join
 * settles. One join runs at a time (`voiceActions`' join slot), so one key is
 * enough; a DM uses `dmPlaceKey(dmGroupId)`, a channel its id.
 *
 * A tiny `useSyncExternalStore` store: no timer, no effect; `useDmCall` is the
 * only writer today. It exists so every surface showing the same call shows
 * the press at once, rather than each button holding its own `useState`.
 */
let pendingCallKey: string | null = null;
const listeners = new Set<() => void>();

/** Mark (or clear) the call place whose join is running. */
export function setCallPending(key: string | null): void {
  if (pendingCallKey === key) return;
  pendingCallKey = key;
  for (const listener of listeners) listener();
}

/**
 * Claim the pending marker for `key`. False when a join for another call place
 * is already pending: one join runs at a time, so a second press (A, then B)
 * changes nothing and must not take over A's marker.
 */
export function claimCallPending(key: string): boolean {
  if (pendingCallKey !== null && pendingCallKey !== key) return false;
  setCallPending(key);
  return true;
}

/** Clear the pending marker, but only when it still names `key`. */
export function clearCallPending(key: string): void {
  if (pendingCallKey === key) setCallPending(null);
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** True while a join for this call place is running. */
export function useCallPending(key: string): boolean {
  return useSyncExternalStore(subscribe, () => pendingCallKey === key);
}

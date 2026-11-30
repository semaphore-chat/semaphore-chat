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
 * The channel whose join is running, module-wide (`useJoinVoiceRoom` sets it), or null.
 *
 * One join runs at a time across every caller, so this is one id, not a set. The stage and the room
 * cards read it: while a join for the room on screen runs, the room shows that it is joining instead
 * of an enabled Join — including the gap while a call elsewhere is being left, before the connection
 * reports `isConnecting`.
 */
let pendingJoinChannelId: string | null = null;
const pendingListeners = new Set<() => void>();

function notifyPendingJoin(): void {
  for (const listener of pendingListeners) listener();
}

/** The channel whose join is running, or null. */
export function getPendingVoiceJoin(): string | null {
  return pendingJoinChannelId;
}

/** Marks a join as running for `channelId` (null when it settles). Used by `useJoinVoiceRoom`. */
export function setPendingVoiceJoin(channelId: string | null): void {
  if (pendingJoinChannelId === channelId) return;
  pendingJoinChannelId = channelId;
  notifyPendingJoin();
}

function subscribePendingJoin(listener: () => void): () => void {
  pendingListeners.add(listener);
  return () => {
    pendingListeners.delete(listener);
  };
}

/** The channel whose join is running, or null; re-renders when it changes. */
export function usePendingVoiceJoin(): string | null {
  return useSyncExternalStore(subscribePendingJoin, getPendingVoiceJoin, getPendingVoiceJoin);
}

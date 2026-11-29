/**
 * Whether a saved voice connection is being recovered, and into which channel.
 *
 * The recovery hook (`hooks/useVoiceRecovery`) owns the attempt: it marks the
 * channel when the attempt starts and clears it when the attempt settles
 * (success or failure). The Lounge reads it to tell "rejoining" from "prejoin"
 * headlessly, without the hook returning UI state across the whole tree.
 *
 * A tiny `useSyncExternalStore` store: one value, one subscriber set. No timer,
 * no effect; the recovery hook is the only writer.
 */
import { useSyncExternalStore } from 'react';

let pendingChannelId: string | null = null;
const listeners = new Set<() => void>();

/** Mark (or clear) the channel whose saved connection is being recovered. */
export function setRecoveryPending(channelId: string | null): void {
  if (pendingChannelId === channelId) return;
  pendingChannelId = channelId;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** True while the recovery attempt into `channelId` is running. */
export function useRecoveryPending(channelId: string): boolean {
  return useSyncExternalStore(subscribe, () => pendingChannelId === channelId);
}

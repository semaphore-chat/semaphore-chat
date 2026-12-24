/**
 * Whether a saved voice connection is being recovered, and into which place.
 *
 * A place key is a channel id, or `dm:<dmGroupId>` for a DM call (see
 * `dmPlaceKey`). The recovery hook (`hooks/useVoiceRecovery`) owns the attempt:
 * it marks the place when the attempt starts and clears it when the attempt
 * settles (success or failure). The Lounge reads it to tell "rejoining" from
 * "prejoin" headlessly, without the hook returning UI state across the tree.
 *
 * A tiny `useSyncExternalStore` store: one value, one subscriber set. No timer,
 * no effect; the recovery hook is the only writer.
 */
import { useSyncExternalStore } from 'react';
import { dmPlaceKey } from './callPlace';

let pendingPlaceKey: string | null = null;
const listeners = new Set<() => void>();

/** Mark (or clear) the place whose saved connection is being recovered. */
export function setRecoveryPending(placeKey: string | null): void {
  if (pendingPlaceKey === placeKey) return;
  pendingPlaceKey = placeKey;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** True while any recovery attempt is running. */
export function useAnyRecoveryPending(): boolean {
  return useSyncExternalStore(subscribe, () => pendingPlaceKey !== null);
}

/** True while the recovery attempt into `placeKey` (a channel id) is running. */
export function useRecoveryPending(placeKey: string): boolean {
  return useSyncExternalStore(subscribe, () => pendingPlaceKey === placeKey);
}

/** True while the recovery attempt into this DM's call is running. */
export function useDmRecoveryPending(dmGroupId: string): boolean {
  return useRecoveryPending(dmPlaceKey(dmGroupId));
}

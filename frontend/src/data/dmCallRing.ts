/**
 * The ring of a DM call, as the people in it see it: for 30 s after the server announces a new call
 * (`DM_VOICE_CALL_STARTED`, sent to the whole DM, the starter included), the members who are not in the call
 * read "Calling…" on their absent tiles. A member who declines (`DM_VOICE_CALL_DECLINED`) reads "Not in the call"
 * at once; the call ending (`DM_VOICE_CALL_ENDED`) or the 30 s running out ends the ring for everyone.
 *
 * A module store, fed by `useDmCallRingFeed` (mounted once for the signed-in app, in both shells, so a call
 * started while you were elsewhere still rings on its stage), and read with `useDmCallRing`. A reload forgets the
 * ring: absent members then read "Not in the call".
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useSyncExternalStore } from 'react';
import { ServerEvents } from '@semaphore-chat/shared';
import { useServerEvent } from '../socket-hub/useServerEvent';

/** How long a new DM call rings its members: the callee's banner gives up after the same time. */
export const DM_CALL_RING_MS = 30_000;

export interface DmCallRing {
  /** The call is still ringing its members. */
  ringing: boolean;
  /** Members who declined this ring. */
  declined: ReadonlySet<string>;
}

interface Entry {
  ring: DmCallRing;
  timer: ReturnType<typeof setTimeout>;
}

const NOT_RINGING: DmCallRing = Object.freeze({ ringing: false, declined: new Set<string>() });

const entries = new Map<string, Entry>();
const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** A new call in `dmGroupId`: it rings for `DM_CALL_RING_MS` from now, with no declines yet. */
export function startDmCallRing(dmGroupId: string): void {
  const before = entries.get(dmGroupId);
  if (before) clearTimeout(before.timer);
  const timer = setTimeout(() => endDmCallRing(dmGroupId), DM_CALL_RING_MS);
  entries.set(dmGroupId, { ring: { ringing: true, declined: new Set() }, timer });
  emit();
}

/** `userId` declined the ring: their tile stops ringing. Nothing changes when the call is not ringing. */
export function declineDmCallRing(dmGroupId: string, userId: string): void {
  const entry = entries.get(dmGroupId);
  if (!entry || entry.ring.declined.has(userId)) return;
  entry.ring = { ringing: true, declined: new Set([...entry.ring.declined, userId]) };
  emit();
}

/** The call ended, or its ring ran out. */
export function endDmCallRing(dmGroupId: string): void {
  const entry = entries.get(dmGroupId);
  if (!entry) return;
  clearTimeout(entry.timer);
  entries.delete(dmGroupId);
  emit();
}

/** Tests: forget every ring. */
export function resetDmCallRings(): void {
  for (const entry of entries.values()) clearTimeout(entry.timer);
  entries.clear();
  emit();
}

export function getDmCallRing(dmGroupId: string): DmCallRing {
  return entries.get(dmGroupId)?.ring ?? NOT_RINGING;
}

/** The ring of `dmGroupId`'s call (stable until it changes). */
export function useDmCallRing(dmGroupId: string): DmCallRing {
  return useSyncExternalStore(
    subscribe,
    () => getDmCallRing(dmGroupId),
    () => NOT_RINGING,
  );
}

/** Feeds the store from the server's DM call events. Mount once, inside the socket hub. */
export function useDmCallRingFeed(): void {
  useServerEvent(ServerEvents.DM_VOICE_CALL_STARTED, (payload) => startDmCallRing(payload.dmGroupId));
  useServerEvent(ServerEvents.DM_VOICE_CALL_DECLINED, (payload) => declineDmCallRing(payload.dmGroupId, payload.userId));
  useServerEvent(ServerEvents.DM_VOICE_CALL_ENDED, (payload) => endDmCallRing(payload.dmGroupId));
}

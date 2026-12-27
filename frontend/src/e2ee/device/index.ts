/**
 * This browser's device for encrypted chats: the one engine of this tab, and
 * what the app and its screens may ask of it.
 */
import { useSyncExternalStore } from 'react';
import { logger } from '../../utils/logger';
import type { Answer } from '../rules';
import { deviceApi, tokenSession } from './api';
import { DeviceEngine } from './engine';
import { OFF_SNAPSHOT, type E2eeSnapshot } from './snapshot';
import { DeviceStore } from './store';

export type * from './snapshot';

let engine: DeviceEngine | null = null;
let unsubscribe: (() => void) | null = null;
const listeners = new Set<() => void>();

function changed(): void {
  for (const listener of listeners) listener();
}

async function persist(): Promise<boolean | null> {
  const storage = navigator.storage;
  if (!storage?.persist) return null;
  return (await storage.persisted()) || (await storage.persist());
}

/** Run the engine for this user. Call only while the server has encrypted chats on. */
export function startE2ee(userId: string): () => void {
  try {
    return start(userId);
  } catch (error) {
    // The app around it goes on without encrypted chats
    logger.error('[e2ee] could not start', (error as Error)?.name);
    return () => {};
  }
}

function start(userId: string): () => void {
  const started = new DeviceEngine({
    userId,
    store: new DeviceStore(),
    api: deviceApi(userId),
    session: () => {
      const token = tokenSession();
      return token?.user === userId ? token.session : null;
    },
    locks: navigator.locks ?? null,
    channel: () =>
      typeof BroadcastChannel === 'undefined'
        ? null
        : new BroadcastChannel(`semaphore-e2ee:${userId}`),
    persist,
  });
  engine = started;
  unsubscribe = started.subscribe(changed);
  started.start();
  changed();
  return () => {
    if (engine === started) {
      unsubscribe?.();
      unsubscribe = null;
      engine = null;
      changed();
    }
    void started.stop();
  };
}

export function e2eeNudge(): void {
  engine?.nudge();
}

export function e2eeListChanged(userId: string): void {
  engine?.listChanged(userId);
}

/** Yes to a waiting device, with or without the older messages. Null if this tab can't. */
export function e2eeYes(
  device: string,
  consent: string,
  history: boolean,
): Promise<Answer | null> {
  return engine?.yes(device, consent, history) ?? Promise.resolve(null);
}

/** No to a waiting device: its session ends. */
export function e2eeNo(device: string): Promise<Answer | null> {
  return engine?.no(device) ?? Promise.resolve(null);
}

export function e2eeDismiss(id: number): Promise<Answer | null> {
  return engine?.dismiss(id) ?? Promise.resolve(null);
}

export function getE2eeSnapshot(): E2eeSnapshot {
  return engine?.getSnapshot() ?? OFF_SNAPSHOT;
}

export function subscribeE2ee(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useE2eeSnapshot(): E2eeSnapshot {
  return useSyncExternalStore(subscribeE2ee, getE2eeSnapshot);
}

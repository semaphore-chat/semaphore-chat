/**
 * This browser's device for encrypted chats: the one engine of this tab, and
 * what the app and its screens may ask of it.
 */
import { useSyncExternalStore } from 'react';
import { logger } from '../../utils/logger';
import { deviceApi, tokenSession, type ListProof } from './api';
import { DeviceEngine, type SignOutChoice } from './engine';
import type { DevicesOffer, Point } from '../rules';
import type { SendRequest } from '../chat/outbox';
import { onE2eeNeed } from './need';
import { OFF_SNAPSHOT, type E2eeSnapshot, type TapAnswer } from './snapshot';
import { wasKept } from './remembered';
import { DeviceStore } from './store';

export type * from './snapshot';
export type { DevicesOffer } from '../rules';
export type { ListProof } from './api';
export type { SignOutChoice } from './engine';

/** How long deleting the record may take when no engine did it. */
export const PURGE_MS = 2_000;

let engine: DeviceEngine | null = null;
let unsubscribe: (() => void) | null = null;
const listeners = new Set<() => void>();

function changed(): void {
  for (const listener of listeners) listener();
}

/** Asked of the app's socket when needed: it connects and reconnects beside the engine. */
let socketId: () => string | null = () => null;

export function e2eeSocket(id: () => string | null): void {
  socketId = id;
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
    socket: () => socketId(),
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
): Promise<TapAnswer | null> {
  return engine?.yes(device, consent, history) ?? Promise.resolve(null);
}

/** No to a waiting device: its session ends. */
export function e2eeNo(device: string): Promise<TapAnswer | null> {
  return engine?.no(device) ?? Promise.resolve(null);
}

export function e2eeDismiss(id: number): Promise<TapAnswer | null> {
  return engine?.dismiss(id) ?? Promise.resolve(null);
}

/**
 * Sign-out, before the session ends. `check` says what has to be asked and
 * changes nothing; `ask` leaves unless that is so (`last_device`,
 * `sending_history`). Keys are deleted here, without the engine's answer, only
 * when the person chose `delete`; `keys_kept` if even that failed.
 */
export async function e2eeSignOut(choice: SignOutChoice): Promise<TapAnswer | null> {
  const current = engine;
  if (current === null) return null;
  const answer = await current.signOut(choice);
  if (choice !== 'delete' || answer?.type === 'done') return answer;
  current.halt();
  return (await purged(current.userId)) ? { type: 'done' } : { type: 'keys_kept' };
}

/** Delete the user's record; false if that failed or took too long. */
async function purged(userId: string): Promise<boolean> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<boolean>((resolve) => {
    timer = setTimeout(() => resolve(false), PURGE_MS);
  });
  const done = new DeviceStore().purge(userId).then(
    () => true,
    (error: unknown) => {
      logger.error('[e2ee] could not delete the keys', (error as Error)?.name);
      return false;
    },
  );
  try {
    return await Promise.race([done, late]);
  } finally {
    clearTimeout(timer);
  }
}

/** Take devices off the list, then end their sessions. */
export function e2eeRemove(devices: readonly string[]): Promise<TapAnswer | null> {
  return engine?.remove(devices) ?? Promise.resolve(null);
}

export function e2eeSendHistory(device: string): Promise<TapAnswer | null> {
  return engine?.sendHistory(device) ?? Promise.resolve(null);
}

/** Without a proof: what the question has to say (`needs_proof`). */
export function e2eeStartOver(proof: ListProof | null): Promise<TapAnswer | null> {
  return engine?.startOver(proof) ?? Promise.resolve(null);
}

export function e2eeThatWasMe(): Promise<TapAnswer | null> {
  return engine?.thatWasMe() ?? Promise.resolve(null);
}

/** Turn encryption on or off in a chat. Null if no tab could take it. */
export function e2eeTurn(chat: string, withUser: string, on: boolean): Promise<TapAnswer | null> {
  return engine?.setEncryption(chat, withUser, on) ?? Promise.resolve(null);
}

export function e2eeCancelTurn(chat: string, withUser: string): Promise<TapAnswer | null> {
  return engine?.cancelTurn(chat, withUser) ?? Promise.resolve(null);
}

/**
 * "Write without encryption". `record` is the last one the screen showed, or
 * null while this device is finishing setup. `stale`: decide again.
 */
export function e2eeWriteReadable(
  chat: string,
  withUser: string,
  record: Point | null,
): Promise<TapAnswer | null> {
  return engine?.writeReadable(chat, withUser, record) ?? Promise.resolve(null);
}

/** "Use the devices the server has now", for what was shown. `stale`: look again. */
export function e2eeUseDevices(offer: DevicesOffer, message?: string): Promise<TapAnswer | null> {
  return engine?.useServerDevices(offer, message) ?? Promise.resolve(null);
}

/** "Try again": the device and the chats' records are looked at anew. */
export function e2eeAgain(): void {
  engine?.again();
}

/** A chat is shown: its records are read, once per connection. */
export function e2eeOpenChat(chat: string, withUser: string): void {
  engine?.openChat(chat, withUser);
}

/** Send or edit a message of a DM through the tab that does the work. Null if no tab could. */
export function e2eeSend(request: SendRequest): Promise<TapAnswer | null> {
  return engine?.send(request) ?? Promise.resolve(null);
}

/** Store my set of reactions through the tab that does the work. Null if no tab could. */
export function e2eeReact(request: SendRequest): Promise<TapAnswer | null> {
  return engine?.react(request) ?? Promise.resolve(null);
}

/** An unsent message was deleted. */
export function e2eeDrop(message: string): void {
  void engine?.drop(message);
}

onE2eeNeed(changed);
export { getE2eeNeed, resetE2eeNeed, setE2eeNeed, type E2eeNeed } from './need';

/** DM_ENCRYPTION_CHANGED. */
export function e2eeRecordsChanged(chat: string): void {
  engine?.recordsChanged(chat);
}

/**
 * Bytes of headers a tab read in this chat with `withUser`; the leading tab checks them itself and
 * drops those of another chat or other people. `waiting`: this tab can't check them yet.
 */
export function e2eeHeaders(
  chat: string,
  withUser: string,
  headers: readonly string[],
  waiting = false,
): void {
  engine?.headers(chat, withUser, headers, waiting);
}

/** The seal of a key made for this device does not open; `seal` are its bytes. */
export function e2eeBadSeal(keyRef: string, seal: string): void {
  engine?.badSeal(keyRef, seal);
}

export function e2eeReconnected(): void {
  engine?.reconnected();
}

export function e2eeResume(): void {
  engine?.resume();
}

/** `unknown`: not looked yet. */
export type KeptChats = 'keeps' | 'nothing' | 'unknown';

/** Shorter than a send waits, so that one written meanwhile still goes. */
const LOOK_MS = 5_000;

/**
 * Whether this browser keeps chats of this user, whatever the server's setting says. Only
 * `nothing` lets a chat count as never encrypted here. Where the store can't be looked at, the
 * mark written with what was stored says.
 */
export async function e2eeKeepsChats(userId: string): Promise<'keeps' | 'nothing'> {
  const store = new DeviceStore(undefined, LOOK_MS);
  try {
    return (await store.keepsChats(userId)) ? 'keeps' : 'nothing';
  } catch (error) {
    logger.warn('[e2ee] could not look for stored chats', (error as Error)?.name);
    return wasKept(userId) ? 'keeps' : 'nothing';
  } finally {
    store.close();
  }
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

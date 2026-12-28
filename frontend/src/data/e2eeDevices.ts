/**
 * What the screens read and tap of this browser's encryption device, and what
 * this tab remembers about the question "Is this you?". Stories and tests give
 * another source through `E2eeSourceContext`.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { createContext, useContext, useSyncExternalStore } from 'react';
import {
  e2eeAgain,
  e2eeCancelTurn,
  e2eeUseDevices,
  e2eeDismiss,
  e2eeNo,
  e2eeOpenChat,
  e2eeRemove,
  e2eeSendHistory,
  e2eeSignOut,
  e2eeStartOver,
  e2eeThatWasMe,
  e2eeTurn,
  e2eeWriteReadable,
  e2eeYes,
  getE2eeNeed,
  getE2eeSnapshot,
  subscribeE2ee,
  type E2eeNeed,
  type E2eeSnapshot,
  type E2eeWaiting,
} from '../e2ee/device';
import { allowWithoutEngine, leaveWithoutEngine } from '../e2ee/chat/withoutEngine';
import { removedDevices, subscribeRemovedDevices } from '../e2ee/chat/opener';
import { MAX_ACTIVE_APPS } from '../e2ee/rules';
import { getAccessTokenUserId } from '../utils/tokenService';

export type { ChatView, E2eeSnapshot, E2eeWaiting, ListProof, RecordLine, TapAnswer } from '../e2ee/device';

/** A waiting device and the session it waits with: a new sign-in of the device is asked about again. */
export type SignIn = Pick<E2eeWaiting, 'id' | 'sessionId'>;
const signInKey = ({ id, sessionId }: SignIn) => `${id}|${sessionId ?? ''}`;

/** What this tab remembers about one user until it is reloaded. */
export class QuestionMemory {
  /** Questions closed: they don't open by themselves again. */
  private closed = new Set<string>();
  private asked: string | null = null;
  private listeners = new Set<() => void>();
  private version = 0;
  /** Devices said yes to that are not on the list yet, with their names. */
  readonly yes = new Map<string, string>();
  /** Sign-ins said no to that may still be waiting: no yes is offered for them. */
  private no = new Set<string>();
  /** Notices already shown, by device of this browser and number: the numbers start over. */
  readonly shown = new Set<string>();

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getVersion = (): number => this.version;

  /** The device the person asked to be asked about, if any. */
  wanted(): string | null {
    return this.asked;
  }

  isClosed(sign: SignIn): boolean {
    return this.closed.has(signInKey(sign));
  }

  close(sign: SignIn): void {
    this.closed.add(signInKey(sign));
    if (this.asked === sign.id) this.asked = null;
    this.changed();
  }

  declined(sign: SignIn): boolean {
    return this.no.has(signInKey(sign));
  }

  decline(sign: SignIn): void {
    this.no.add(signInKey(sign));
  }

  /** "Answer" in Settings. */
  ask(device: string): void {
    for (const key of this.closed) if (key.startsWith(`${device}|`)) this.closed.delete(key);
    this.asked = device;
    this.changed();
  }

  private changed(): void {
    this.version += 1;
    for (const listener of this.listeners) listener();
  }
}

export interface E2eeSource {
  subscribe(listener: () => void): () => void;
  getSnapshot(): E2eeSnapshot;
  yes: typeof e2eeYes;
  no: typeof e2eeNo;
  dismiss: typeof e2eeDismiss;
  signOut: typeof e2eeSignOut;
  remove: typeof e2eeRemove;
  sendHistory: typeof e2eeSendHistory;
  startOver: typeof e2eeStartOver;
  thatWasMe: typeof e2eeThatWasMe;
  /** Whether an engine is needed here at all (`e2ee/device/need.ts`). */
  need(): E2eeNeed;
  /** For a browser where no engine can run (`e2ee/chat/withoutEngine.ts`). */
  withoutEngine: typeof leaveWithoutEngine;
  allowWithoutEngine: typeof allowWithoutEngine;
  turn: typeof e2eeTurn;
  cancelTurn: typeof e2eeCancelTurn;
  writeReadable: typeof e2eeWriteReadable;
  openChat: typeof e2eeOpenChat;
  useServerDevices: typeof e2eeUseDevices;
  /** The devices the accepted lists say are removed, as `user device`. */
  removed(): ReadonlySet<string>;
  subscribeRemoved(listener: () => void): () => void;
  /** "Try again": the device and the chats' records are looked at anew. */
  again(): void;
  memory: QuestionMemory;
}

let remembered = new QuestionMemory();
let rememberedFor: string | null = null;

const ENGINE: E2eeSource = {
  subscribe: subscribeE2ee,
  getSnapshot: getE2eeSnapshot,
  yes: e2eeYes,
  no: e2eeNo,
  dismiss: e2eeDismiss,
  signOut: e2eeSignOut,
  remove: e2eeRemove,
  sendHistory: e2eeSendHistory,
  startOver: e2eeStartOver,
  thatWasMe: e2eeThatWasMe,
  need: getE2eeNeed,
  withoutEngine: (...args) => leaveWithoutEngine(...args),
  allowWithoutEngine: (...args) => allowWithoutEngine(...args),
  turn: e2eeTurn,
  cancelTurn: e2eeCancelTurn,
  writeReadable: e2eeWriteReadable,
  openChat: e2eeOpenChat,
  again: e2eeAgain,
  useServerDevices: e2eeUseDevices,
  removed: removedDevices,
  subscribeRemoved: subscribeRemovedDevices,
  get memory() {
    const user = getAccessTokenUserId();
    if (user !== null && user !== rememberedFor) {
      if (rememberedFor !== null) remembered = new QuestionMemory();
      rememberedFor = user;
    }
    return remembered;
  },
};

export const E2eeSourceContext = createContext<E2eeSource>(ENGINE);

export const useE2eeSource = (): E2eeSource => useContext(E2eeSourceContext);

/**
 * This browser's device, the same in every tab: a following tab reads what the
 * tab that does the work last said. `off` while the server has encrypted chats off.
 */
export function useE2eeView(): E2eeSnapshot {
  const source = useE2eeSource();
  const snapshot = useSyncExternalStore(source.subscribe, source.getSnapshot);
  return snapshot.phase === 'follower' && snapshot.leader ? snapshot.leader : snapshot;
}

/** Whether my devices are as many as can be: then one has to go before another is added. */
export function atDeviceLimit(view: E2eeSnapshot): boolean {
  return view.devices.filter((device) => device.role === 'app').length >= MAX_ACTIVE_APPS;
}

/** The other app devices on my list. */
export function otherAppDevices(view: E2eeSnapshot) {
  return view.devices.filter((device) => device.role === 'app' && !device.thisDevice);
}

/** Whether signing out here would leave no device that can read the encrypted chats. */
export function onLastDevice(view: E2eeSnapshot): boolean {
  return view.phase === 'listed' && otherAppDevices(view).length === 0 && view.devices.some((device) => device.thisDevice);
}

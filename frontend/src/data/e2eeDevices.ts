/**
 * What the screens read and tap of this browser's encryption device, and what
 * this tab remembers about the question "Is this you?". Stories and tests give
 * another source through `E2eeSourceContext`.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { createContext, useContext, useSyncExternalStore } from 'react';
import {
  e2eeDismiss,
  e2eeNo,
  e2eeYes,
  getE2eeSnapshot,
  subscribeE2ee,
  type E2eeSnapshot,
} from '../e2ee/device';

export type { E2eeSnapshot, E2eeWaiting } from '../e2ee/device';

/** What this tab remembers until it is reloaded. */
export class QuestionMemory {
  /** Questions closed without an answer: they don't open by themselves again. */
  private closed = new Set<string>();
  private asked: string | null = null;
  private listeners = new Set<() => void>();
  private version = 0;
  /** Devices said yes to that are not on the list yet, with their names. */
  readonly yes = new Map<string, string>();
  /** Notices already shown. */
  readonly shown = new Set<number>();

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getVersion = (): number => this.version;

  /** The device the person asked to be asked about, if any. */
  wanted(): string | null {
    return this.asked;
  }

  isClosed(device: string): boolean {
    return this.closed.has(device);
  }

  close(device: string): void {
    this.closed.add(device);
    if (this.asked === device) this.asked = null;
    this.changed();
  }

  /** "Answer" in Settings. */
  ask(device: string): void {
    this.closed.delete(device);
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
  memory: QuestionMemory;
}

const ENGINE: E2eeSource = {
  subscribe: subscribeE2ee,
  getSnapshot: getE2eeSnapshot,
  yes: e2eeYes,
  no: e2eeNo,
  dismiss: e2eeDismiss,
  memory: new QuestionMemory(),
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

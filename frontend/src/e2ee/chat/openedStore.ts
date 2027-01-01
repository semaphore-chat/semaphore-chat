/** The opened text this tab holds, only in memory: by message, the newest revision that was opened. */
import type { e2ee } from '@semaphore-chat/shared';
import type { OpenedReactions, SealedState, Span } from '../../types/message.type';

export const MAX_OPENED = 1000;

export interface Opened {
  readonly chat: string;
  readonly author: string;
  readonly revision: number;
  /** The bytes it was opened from. */
  readonly sealed: string;
  readonly spans: Span[];
  /** The files its content names, kept so that an edit seals them again. */
  readonly files?: readonly e2ee.MessageFileRef[];
  /** The message it quotes, as its sealed content says. */
  readonly replyTo: string | null;
  readonly editedAt: string | null;
  readonly state: SealedState;
}

const held = new Map<string, Opened>();

export const openedOf = (message: string): Opened | undefined => held.get(message);

export function keepOpened(message: string, opened: Opened): void {
  const before = held.get(message);
  if (before && before.revision > opened.revision) return;
  held.delete(message);
  held.set(message, opened);
  if (held.size > MAX_OPENED) held.delete(held.keys().next().value!);
}

/** A person's sealed set of reactions on a message, as last read. */
export interface OpenedSet extends OpenedReactions {
  readonly chat: string;
  /** The bytes it was read from. */
  readonly sealed: string;
}

/** By message, then by person. */
const sets = new Map<string, Map<string, OpenedSet>>();

export const setOf = (message: string, user: string): OpenedSet | undefined => sets.get(message)?.get(user);

export function keepSet(message: string, set: OpenedSet): void {
  const people = sets.get(message) ?? new Map<string, OpenedSet>();
  const before = people.get(set.userId);
  if (before && before.revision > set.revision) return;
  people.set(set.userId, set);
  sets.delete(message);
  sets.set(message, people);
  if (sets.size > MAX_OPENED) sets.delete(sets.keys().next().value!);
}

/** Forget a person's set at `revision` or below: the server no longer holds it. */
export function dropSet(message: string, user: string, revision: number): void {
  const people = sets.get(message);
  if ((people?.get(user)?.revision ?? Infinity) <= revision) people!.delete(user);
}

/** A removed message keeps no text and no reactions. */
export const dropOpened = (message: string): void => {
  held.delete(message);
  sets.delete(message);
};

export const hasOpened = (): boolean => held.size > 0 || sets.size > 0;

export const clearOpenedStore = (): void => {
  held.clear();
  sets.clear();
};

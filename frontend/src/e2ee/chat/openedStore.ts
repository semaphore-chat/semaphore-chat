/** The opened text this tab holds, only in memory: by message, the newest revision that was opened. */
import type { e2ee } from '@semaphore-chat/shared';
import type { SealedState, Span } from '../../types/message.type';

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

/** A removed message keeps no text. */
export const dropOpened = (message: string): void => void held.delete(message);

export const hasOpened = (): boolean => held.size > 0;

export const clearOpenedStore = (): void => held.clear();

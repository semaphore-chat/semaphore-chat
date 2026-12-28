/**
 * The sending keys this tab has opened, only in memory, and the one request for those it lacks: what a page asks
 * for in one go is one request.
 */
import type { e2ee } from '@semaphore-chat/shared';
import type { EeKeyDto } from '../../api-client/types.gen';
import type { SendingKey } from '../crypto';

export const MAX_KEYS = 500;
/** The most refs in one request (the server's limit). */
export const KEY_REFS_PER_REQUEST = 100;
/** The pause before a request that failed is made once more. */
export const KEY_RETRY_MS = 1000;

export interface OpenKey {
  readonly header: e2ee.Header;
  readonly key: SendingKey;
}

const held = new Map<string, OpenKey>();

export const openKeyOf = (ref: string): OpenKey | undefined => held.get(ref);

export function keepKey(ref: string, key: OpenKey): void {
  held.delete(ref);
  held.set(ref, key);
  if (held.size > MAX_KEYS) held.delete(held.keys().next().value!);
}

/** Null: the server did not answer. */
type Read = (refs: string[]) => Promise<readonly EeKeyDto[] | null>;

const asked = new Map<string, Promise<EeKeyDto | null>>();
let queue: { ref: string; answer: (key: EeKeyDto | null) => void }[] = [];
let epoch = 0;

/** The server's row of a key, or null. Refs under way are shared; nothing is remembered. */
export function fetchKey(ref: string, read: Read): Promise<EeKeyDto | null> {
  const under = asked.get(ref);
  if (under) return under;
  const promise = new Promise<EeKeyDto | null>((answer) => {
    if (queue.length === 0) setTimeout(() => void flush(read), 0);
    queue.push({ ref, answer });
  });
  asked.set(ref, promise);
  return promise;
}

async function flush(read: Read): Promise<void> {
  const all = queue;
  const started = epoch;
  queue = [];
  for (let at = 0; at < all.length; at += KEY_REFS_PER_REQUEST) {
    const part = all.slice(at, at + KEY_REFS_PER_REQUEST);
    let rows: readonly EeKeyDto[] | null = null;
    // Once more after a failure, unless signed out meanwhile
    for (let attempt = 0; attempt < 2 && !rows; attempt++) {
      if (attempt > 0) await new Promise((resolve) => setTimeout(resolve, KEY_RETRY_MS));
      if (started !== epoch) break;
      try {
        rows = await read(part.map((one) => one.ref));
      } catch {
        // As no answer
      }
    }
    for (const { ref, answer } of part) {
      asked.delete(ref);
      answer(rows?.find((row) => row.ref === ref) ?? null);
    }
  }
}

export function clearKeys(): void {
  epoch += 1;
  held.clear();
  for (const { answer } of queue) answer(null);
  queue = [];
  asked.clear();
}

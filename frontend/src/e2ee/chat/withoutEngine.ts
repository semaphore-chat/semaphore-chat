/**
 * Every case in which a DM is sent with no engine to ask, and nowhere else:
 *
 * - the server has encrypted chats off and this browser keeps nothing of the
 *   user: readable, as ever;
 * - the engine can't run here (no Web Locks or Ed25519, storage blocked,
 *   damaged or from a newer version): only on the person's own choice for that
 *   chat, and never where the server shows records of the chat.
 *
 * While neither is known nothing is sent. A message that was ever to go
 * encrypted never gets this leave.
 */
import { e2EeRecordsControllerGetRecords } from '../../api-client/sdk.gen';

const MADE = Symbol('made');

/** The leave to send one readable message without the gate. */
export class ReadableLeave {
  constructor(
    made: symbol,
    readonly message: string,
  ) {
    if (made !== MADE) throw new TypeError('only withoutEngine makes this');
  }
}

/** The server has encrypted chats off and this browser keeps nothing of them. */
export const leaveWhileOff = (message: string): ReadableLeave => new ReadableLeave(MADE, message);

/** A group is never encrypted: its edit needs no gate. */
export const leaveForGroup = (message: string): ReadableLeave => new ReadableLeave(MADE, message);

/** Why the engine can't run: `no_locks` also stands for a browser without Ed25519. */
export type NoEngine = 'no_locks' | 'store';

export type NoEngineAnswer =
  | { readonly leave: ReadableLeave }
  /** `too_old`: the chat is encrypted and this browser can't read it. */
  | { readonly blocked: 'too_old' | 'finishing_setup' | 'no_keys' };

const KEY = 'semaphore-e2ee:write-readable';

const chosen = (): string[] => {
  try {
    const found: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(found) ? (found as string[]) : [];
  } catch {
    return [];
  }
};

/** "Write without encryption", remembered for this person and chat. */
export function allowWithoutEngine(user: string, chat: string): void {
  try {
    localStorage.setItem(KEY, JSON.stringify([...new Set([...chosen(), `${user} ${chat}`])]));
  } catch {
    // Asked again next time
  }
}

async function hasRecords(chat: string): Promise<boolean | null> {
  try {
    const { data, response } = await e2EeRecordsControllerGetRecords({
      path: { id: chat },
      signal: AbortSignal.timeout(10_000),
    });
    // A server without these routes has no records
    if (response?.status === 404) return false;
    return response?.ok && Array.isArray(data?.records) ? data.records.length > 0 : null;
  } catch {
    return null;
  }
}

/** Null: the server did not say, so nothing is known. */
export async function leaveWithoutEngine(
  why: NoEngine,
  user: string,
  chat: string,
  message: string,
): Promise<NoEngineAnswer | null> {
  const allowed = chosen().includes(`${user} ${chat}`);
  if (why === 'store') return allowed ? { leave: new ReadableLeave(MADE, message) } : { blocked: 'no_keys' };
  const records = await hasRecords(chat);
  if (records === null) return null;
  if (records) return { blocked: 'too_old' };
  return allowed ? { leave: new ReadableLeave(MADE, message) } : { blocked: 'finishing_setup' };
}

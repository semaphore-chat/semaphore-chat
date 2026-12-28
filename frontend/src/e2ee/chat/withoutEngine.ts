/**
 * Every case in which a DM is sent with no engine to ask, and nowhere else:
 *
 * - the server has encrypted chats off and this browser keeps nothing of the
 *   user: readable, as ever;
 * - the engine can't run here (no Web Locks or Ed25519, storage blocked,
 *   damaged or from a newer version): only on the person's own choice for that
 *   chat, and never where the server shows records of the chat. Records end
 *   the choice, so that it is asked for afresh.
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
  /** `encrypted`: the server has records of the chat, so no choice lets it go readable. */
  | { readonly blocked: 'too_old' | 'finishing_setup' | 'no_keys'; readonly encrypted?: boolean };

const KEY = 'semaphore-e2ee:write-readable';

const chosen = (): string[] => {
  try {
    const found: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(found) ? (found as string[]) : [];
  } catch {
    return [];
  }
};

const keep = (choices: readonly string[]) => {
  try {
    localStorage.setItem(KEY, JSON.stringify(choices));
  } catch {
    // Asked again next time
  }
};

/** "Write without encryption", remembered for this person and chat. */
export function allowWithoutEngine(user: string, chat: string): void {
  keep([...new Set([...chosen(), `${user} ${chat}`])]);
}

async function hasRecords(chat: string): Promise<boolean | null> {
  try {
    const { data, error, response } = await e2EeRecordsControllerGetRecords({
      path: { id: chat },
      signal: AbortSignal.timeout(10_000),
    });
    // A server without these routes has no records; nor has one with the setting off any for a
    // person who never had a device list, which it answers with E2EE_OFF
    if (response?.status === 404) return false;
    if (response?.status === 403 && (error as { errorCode?: unknown })?.errorCode === 'E2EE_OFF') return false;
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
  const choice = `${user} ${chat}`;
  const records = await hasRecords(chat);
  if (records === null) return null;
  if (records) {
    keep(chosen().filter((one) => one !== choice));
    return { blocked: why === 'store' ? 'no_keys' : 'too_old', encrypted: true };
  }
  if (chosen().includes(choice)) return { leave: new ReadableLeave(MADE, message) };
  return { blocked: why === 'store' ? 'no_keys' : 'finishing_setup' };
}

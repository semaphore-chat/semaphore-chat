/**
 * What this browser keeps of encrypted chats: IndexedDB `semaphore-e2ee`, one
 * record per user, holding the device's private keys and the rules' state, so
 * what belongs together is written in one transaction.
 *
 * Signing out, or a session the server ends, leaves this store alone.
 */
import { e2ee } from '@semaphore-chat/shared';
import { loadDeviceKeys, type DeviceKeys, type StoredDeviceKeys } from '../crypto';
import { load, own, type State } from '../rules';
import { markKept, unmarkKept, wasKept } from './remembered';

const DB_NAME = 'semaphore-e2ee';
const ACCOUNTS = 'accounts';
const DB_VERSION = 1;
const RECORD_FORMAT = 1;
const TIMEOUT_MS = 10_000;

/** The session that last registered the keys, and what it registered them for. */
export interface Registration {
  readonly session: string;
  readonly device: string;
  /** The list consented to (the hash of its entry 1), or null without one. */
  readonly identity: string | null;
}

export interface AccountRecord {
  readonly userId: string;
  readonly format: 1;
  /** The number of the stored state. */
  readonly saves: number;
  readonly state: string;
  /** Null once the keys were deleted on the way out. */
  readonly keys: StoredDeviceKeys | null;
  /** Earlier seal keys, kept for reading, newest first. */
  readonly oldKeys: readonly StoredDeviceKeys[];
  readonly registered: Registration | null;
  /** Whether the browser promised to keep the storage; null if never asked. */
  readonly lasting: boolean | null;
  /** How far the older keys are sealed to each device that gets them. */
  readonly history?: HistoryMarks;
  /** The bytes of the accepted device lists, mine and other people's. Public data. */
  readonly lists?: ListBytes;
}

/** By user id: each accepted list as its own bytes, base64url. */
export type ListBytes = Readonly<
  Record<string, readonly { readonly generation: number; readonly entries: string }[]>
>;

/** By device: the task it is for, and the last key ref done. */
export type HistoryMarks = Readonly<Record<string, { readonly task: number; readonly before: string }>>;

export type RecordPatch = Partial<
  Pick<AccountRecord, 'keys' | 'oldKeys' | 'registered' | 'lasting' | 'history' | 'lists'>
>;

/** Four different answers, plus the good one. */
export type Loaded =
  | { readonly kind: 'none' }
  | { readonly kind: 'damaged' }
  | { readonly kind: 'too_new' }
  | { readonly kind: 'unreadable' }
  | {
      readonly kind: 'ok';
      readonly state: State;
      readonly keys: DeviceKeys | null;
      readonly record: AccountRecord;
    };

/** Somebody else wrote since this state was loaded. */
export class StaleStateError extends Error {
  constructor() {
    super('the stored state has another number');
    this.name = 'StaleStateError';
  }
}

const EMPTY: Omit<AccountRecord, 'userId' | 'saves' | 'state'> = {
  format: RECORD_FORMAT,
  keys: null,
  oldKeys: [],
  registered: null,
  lasting: null,
};

export class DeviceStore {
  private readonly factory: () => IDBFactory;
  private readonly timeoutMs: number;
  private db: Promise<IDBDatabase> | null = null;

  constructor(factory: () => IDBFactory = () => indexedDB, timeoutMs = TIMEOUT_MS) {
    this.factory = factory;
    this.timeoutMs = timeoutMs;
  }

  private open(): Promise<IDBDatabase> {
    if (this.db !== null) return this.db;
    const opening = new Promise<IDBDatabase>((resolve, reject) => {
      let late = false;
      const timer = setTimeout(() => {
        late = true;
        reject(new Error('opening the store timed out'));
      }, this.timeoutMs);
      const request = this.factory().open(DB_NAME, DB_VERSION);
      request.onupgradeneeded = () => {
        request.result.createObjectStore(ACCOUNTS, { keyPath: 'userId' });
      };
      request.onsuccess = () => {
        clearTimeout(timer);
        const db = request.result;
        // Nobody waits anymore, and an open connection would block a later version
        if (late) {
          db.close();
          return;
        }
        // Forgotten, so that the next call opens a new one
        db.onclose = () => this.forget(opening);
        db.onversionchange = () => {
          db.close();
          this.forget(opening);
        };
        resolve(db);
      };
      request.onerror = () => {
        clearTimeout(timer);
        reject(request.error);
      };
    });
    this.db = opening;
    opening.catch(() => {
      if (this.db === opening) this.db = null;
    });
    return opening;
  }

  private forget(opening: Promise<IDBDatabase>): void {
    if (this.db === opening) this.db = null;
  }

  close(): void {
    const db = this.db;
    this.db = null;
    void db?.then((open) => open.close()).catch(() => {});
  }

  /** Run `work` in one transaction; resolves once it has completed. */
  private async transaction<T>(
    mode: IDBTransactionMode,
    work: (store: IDBObjectStore, abort: (reason: Error) => void) => () => T,
  ): Promise<T> {
    const opening = this.open();
    const db = await opening;
    return new Promise<T>((resolve, reject) => {
      let tx: IDBTransaction;
      try {
        tx = db.transaction(ACCOUNTS, mode);
      } catch (error) {
        // A connection the browser closed
        this.forget(opening);
        reject(error);
        return;
      }
      let why: Error | null = null;
      const timer = setTimeout(() => {
        why = new Error('the transaction timed out');
        this.forget(opening);
        try {
          tx.abort();
          db.close();
        } catch {
          // Finished or closed already
        }
        reject(why);
      }, this.timeoutMs);
      const result = work(tx.objectStore(ACCOUNTS), (reason) => {
        why = reason;
        tx.abort();
      });
      tx.oncomplete = () => {
        clearTimeout(timer);
        resolve(result());
      };
      tx.onabort = () => {
        clearTimeout(timer);
        reject(why ?? tx.error ?? new Error('the transaction was aborted'));
      };
    });
  }

  private record(userId: string): Promise<unknown> {
    return this.transaction('readonly', (store) => {
      const request = store.get(userId);
      return () => request.result as unknown;
    });
  }

  /**
   * Whether this browser keeps something of this user that has to hold also
   * while the server says encryption is off: a record other than a device that
   * has neither a list nor a chat. Creates no database where there is none.
   *
   * A device that waits for its yes counts: the server saying "off" does not
   * open it. "Write without encryption" is the way on, chat by chat.
   *
   * Throws where the look fails or gets no answer; the mark (remembered.ts)
   * says then.
   */
  async keepsChats(userId: string): Promise<boolean> {
    const factory = this.factory();
    if (typeof factory.databases === 'function') {
      // A refusal is left to the open below
      const found = await within(
        factory.databases().catch(() => null),
        this.timeoutMs,
      );
      if (found && !found.some((db) => db.name === DB_NAME)) return false;
    }
    const loaded = await this.load(userId);
    if (loaded.kind === 'unreadable') throw new Error('the store could not be read');
    if (loaded.kind === 'none') return false;
    const keeps = loaded.kind !== 'ok' || counts(userId, loaded.state, loaded.record.state);
    if (keeps) markKept(userId);
    return keeps;
  }

  /** Writes the mark with the first state that `keepsChats` would count. */
  private noteKept(userId: string, text: string): void {
    if (wasKept(userId)) return;
    try {
      const loaded = load(JSON.parse(text));
      if (loaded.ok && counts(userId, loaded.state, text)) markKept(userId);
    } catch {
      // Not a state: the look marks what it finds
    }
  }

  async load(userId: string): Promise<Loaded> {
    let found: unknown;
    try {
      found = await this.record(userId);
    } catch (error) {
      // A database of a later version of the app
      if (error instanceof DOMException && error.name === 'VersionError') return { kind: 'too_new' };
      return { kind: 'unreadable' };
    }
    if (found === undefined) return { kind: 'none' };
    return classify(userId, found, this.timeoutMs);
  }

  /**
   * Store the state text if the stored number is still `stored` (0 for no record
   * yet), with whatever else belongs to the same change. Rejects with
   * `StaleStateError` otherwise; resolves when the transaction has completed.
   */
  put(
    userId: string,
    text: string,
    number: number,
    stored: number,
    patch: RecordPatch = {},
  ): Promise<void> {
    return this.transaction('readwrite', (store, abort) => {
      const request = store.get(userId);
      request.onsuccess = () => {
        const current = request.result as AccountRecord | undefined;
        if ((current?.saves ?? 0) !== stored) {
          abort(new StaleStateError());
          return;
        }
        store.put({ ...EMPTY, ...current, ...patch, userId, saves: number, state: text });
      };
      return () => undefined;
    }).then(() => this.noteKept(userId, text));
  }

  /** Change what is beside the state, leaving its number. */
  patch(userId: string, patch: RecordPatch): Promise<void> {
    return this.transaction('readwrite', (store) => {
      const request = store.get(userId);
      request.onsuccess = () => {
        const current = request.result as AccountRecord | undefined;
        if (current !== undefined) store.put({ ...current, ...patch });
      };
      return () => undefined;
    });
  }

  /** Delete the user's record whatever it holds: the way out when no engine can. */
  purge(userId: string): Promise<void> {
    return this.transaction('readwrite', (store) => {
      store.delete(userId);
      return () => undefined;
    }).then(() => unmarkKept(userId));
  }

  /** Delete the user's record, if nobody else wrote since number `stored`. */
  delete(userId: string, stored: number): Promise<void> {
    return this.transaction('readwrite', (store, abort) => {
      const request = store.get(userId);
      request.onsuccess = () => {
        const current = request.result as AccountRecord | undefined;
        if (current !== undefined && current.saves !== stored) {
          abort(new StaleStateError());
          return;
        }
        store.delete(userId);
      };
      return () => undefined;
    }).then(() => unmarkKept(userId));
  }
}

/** Whether a state holds anything that must outlast the setting being off. */
function counts(userId: string, loaded: State, text: string): boolean {
  const state = JSON.parse(text) as {
    people: Record<string, { lists: unknown[] }>;
    chats: object;
  };
  return (
    own(loaded).status !== 'unstarted' ||
    (state.people[userId]?.lists.length ?? 0) > 0 ||
    Object.keys(state.chats).length > 0
  );
}

/** `work`, or a rejection after `ms`. */
async function within<T>(work: Promise<T>, ms: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(() => reject(new Error('the store did not answer')), ms);
  });
  try {
    return await Promise.race([work, late]);
  } finally {
    clearTimeout(timer);
  }
}

class KeysLate extends Error {}

/** `loadDeviceKeys` with its time limit told apart from keys that are damaged. */
async function loadKeys(stored: unknown, timeoutMs: number): Promise<DeviceKeys | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(() => reject(new KeysLate()), timeoutMs);
  });
  try {
    // Its own limit is set where it is never reached
    return await Promise.race([loadDeviceKeys(async () => stored, 2 ** 31 - 1), late]);
  } finally {
    clearTimeout(timer);
  }
}

async function classify(userId: string, found: unknown, timeoutMs: number): Promise<Loaded> {
  const record = found as AccountRecord;
  if (typeof record !== 'object' || record === null) return { kind: 'damaged' };
  const format: unknown = record.format;
  if (typeof format === 'number' && format > RECORD_FORMAT) return { kind: 'too_new' };
  if (format !== RECORD_FORMAT || typeof record.state !== 'string') return { kind: 'damaged' };
  let parsed: unknown;
  try {
    parsed = JSON.parse(record.state);
  } catch {
    return { kind: 'damaged' };
  }
  const loaded = load(parsed);
  if (!loaded.ok) return { kind: loaded.error === 'tooNew' ? 'too_new' : 'damaged' };
  if ((parsed as { saves?: unknown }).saves !== record.saves) return { kind: 'damaged' };
  const mine = own(loaded.state);
  if (mine.user !== userId) return { kind: 'damaged' };
  if (record.keys === null) {
    // Only the way out leaves a state without keys
    return mine.status === 'removed'
      ? { kind: 'ok', state: loaded.state, keys: null, record }
      : { kind: 'damaged' };
  }
  let keys: DeviceKeys | null;
  try {
    keys = await loadKeys(record.keys, timeoutMs);
  } catch (error) {
    // Late says nothing about the keys: tried again
    return { kind: error instanceof KeysLate ? 'unreadable' : 'damaged' };
  }
  if (
    keys === null ||
    e2ee.bytesToUuid(keys.sign.deviceId) !== mine.device ||
    e2ee.bytesToBase64Url(keys.seal.public) !== mine.seal
  ) {
    return { kind: 'damaged' };
  }
  return { kind: 'ok', state: loaded.state, keys, record };
}

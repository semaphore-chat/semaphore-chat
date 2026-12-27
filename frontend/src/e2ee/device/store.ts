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
}

export type RecordPatch = Partial<
  Pick<AccountRecord, 'keys' | 'oldKeys' | 'registered' | 'lasting'>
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
  private db: Promise<IDBDatabase> | null = null;

  constructor(factory: () => IDBFactory = () => indexedDB) {
    this.factory = factory;
  }

  private open(): Promise<IDBDatabase> {
    if (this.db !== null) return this.db;
    const opening = new Promise<IDBDatabase>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('opening the store timed out')), TIMEOUT_MS);
      const request = this.factory().open(DB_NAME, DB_VERSION);
      request.onupgradeneeded = () => {
        request.result.createObjectStore(ACCOUNTS, { keyPath: 'userId' });
      };
      request.onsuccess = () => {
        clearTimeout(timer);
        const db = request.result;
        db.onversionchange = () => this.close();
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
    const db = await this.open();
    return new Promise<T>((resolve, reject) => {
      const tx = db.transaction(ACCOUNTS, mode);
      let why: Error | null = null;
      const result = work(tx.objectStore(ACCOUNTS), (reason) => {
        why = reason;
        tx.abort();
      });
      tx.oncomplete = () => resolve(result());
      tx.onabort = () => reject(why ?? tx.error ?? new Error('the transaction was aborted'));
    });
  }

  private record(userId: string): Promise<unknown> {
    return this.transaction('readonly', (store) => {
      const request = store.get(userId);
      return () => request.result as unknown;
    });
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
    return classify(userId, found);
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
    });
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
    });
  }
}

async function classify(userId: string, found: unknown): Promise<Loaded> {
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
    keys = await loadDeviceKeys(async () => record.keys);
  } catch {
    return { kind: 'damaged' };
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

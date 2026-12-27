/**
 * The device lists this tab has read, and which bytes of them belong in the
 * account record: exactly those the state accepted.
 */
import { e2ee } from '@semaphore-chat/shared';
import type { ListBytes } from './store';

/** The people of a stored state, as far as the bytes are chosen by them. */
export type AcceptedPeople = Record<
  string,
  { lists: { generation: number; entries: { hash: string }[] }[] }
>;

const userBytes = (userId: string) => e2ee.uuidToBytes(userId) as e2ee.UserId | null;

async function read(userId: string, bytes: Uint8Array): Promise<e2ee.DeviceList | null> {
  const user = userBytes(userId);
  if (user === null) return null;
  try {
    const list = await e2ee.readList(user, bytes);
    return 'outcome' in list ? null : list;
  } catch {
    return null;
  }
}

/** The list cut back to its first `count` entries. */
async function cut(userId: string, list: e2ee.DeviceList, count: number): Promise<e2ee.DeviceList | null> {
  if (count === list.entries.length) return list;
  return read(userId, e2ee.concat(...list.entries.slice(0, count).map((entry) => entry.bytes)));
}

type Stored = ListBytes[string][number];

/** A list up to a head: the head's hash covers every entry before it. */
const markOf = (userId: string, generation: number, count: number, head: string) =>
  `${userId}/${generation}/${count}/${head}`;

/** Whether both hold the very same lists: `bytes` gives the same object for the same head. */
export function sameLists(a: ListBytes, b: ListBytes): boolean {
  const users = Object.keys(a);
  return (
    users.length === Object.keys(b).length &&
    users.every(
      (user) => a[user].length === b[user]?.length && a[user].every((list, at) => list === b[user][at]),
    )
  );
}

export class ListBook {
  /** Per user, per generation, the longest branch of each that was read. */
  private byUser = new Map<string, e2ee.DeviceList[]>();
  /** The stored form of what was read or written, by its mark: not encoded again. */
  private stored = new Map<string, Stored>();
  /** What was read from the store: not checked again. */
  private checked = new Set<string>();

  add(userId: string, lists: readonly e2ee.DeviceList[]): void {
    const held = this.byUser.get(userId) ?? [];
    for (const list of lists) {
      const covered = held.findIndex(
        (one) =>
          one.generation === list.generation &&
          (starts(one, list) || starts(list, one)),
      );
      if (covered < 0) held.push(list);
      else if (starts(list, held[covered])) held[covered] = list;
    }
    this.byUser.set(userId, held);
  }

  /** What was stored, as far as it can be read. */
  async addStored(stored: ListBytes): Promise<void> {
    for (const [userId, lists] of Object.entries(stored)) {
      for (const one of lists) {
        const text = `${userId}/${one.entries}`;
        if (this.checked.has(text)) continue;
        const bytes = e2ee.base64UrlToBytes(one.entries);
        const list = bytes && (await read(userId, bytes));
        if (!list) continue;
        this.add(userId, [list]);
        this.checked.add(text);
        const head = e2ee.bytesToBase64Url(list.head.hash);
        this.stored.set(markOf(userId, list.generation, list.entries.length, head), one);
      }
    }
  }

  /** Every list read of a person: for checking what they signed. */
  of(userId: string): readonly e2ee.DeviceList[] {
    return this.byUser.get(userId) ?? [];
  }

  private holding(userId: string, list: AcceptedPeople[string]['lists'][number]): e2ee.DeviceList | undefined {
    const count = list.entries.length;
    const head = list.entries[count - 1]?.hash;
    return this.of(userId).find((one) => {
      const at = one.generation === list.generation ? one.hashAt(count) : undefined;
      return at !== undefined && e2ee.bytesToBase64Url(at) === head;
    });
  }

  /** The accepted lists, cut to what was accepted. A list not read here is left out. */
  async accepted(userId: string, people: AcceptedPeople): Promise<e2ee.DeviceList[]> {
    const found: e2ee.DeviceList[] = [];
    for (const list of people[userId]?.lists ?? []) {
      const source = this.holding(userId, list);
      const one = source && (await cut(userId, source, list.entries.length));
      if (one) found.push(one);
    }
    return found;
  }

  /** What the record keeps beside a state with these people. */
  bytes(people: AcceptedPeople): ListBytes {
    const out: Record<string, Stored[]> = {};
    for (const [userId, person] of Object.entries(people)) {
      for (const list of person.lists) {
        const count = list.entries.length;
        const mark = markOf(userId, list.generation, count, list.entries[count - 1]?.hash ?? '');
        let one = this.stored.get(mark);
        if (!one) {
          const source = this.holding(userId, list);
          if (!source) continue;
          const entries = source.entries.slice(0, count).map((entry) => entry.bytes);
          one = { generation: list.generation, entries: e2ee.bytesToBase64Url(e2ee.concat(...entries)) };
          this.stored.set(mark, one);
        }
        (out[userId] ??= []).push(one);
      }
    }
    return out;
  }

  clear(): void {
    this.byUser.clear();
    this.stored.clear();
    this.checked.clear();
  }
}

/** Whether `list` begins with all of `start`. */
function starts(list: e2ee.DeviceList, start: e2ee.DeviceList): boolean {
  const at = list.hashAt(start.head.number);
  return at !== undefined && e2ee.equal(at, start.head.hash);
}

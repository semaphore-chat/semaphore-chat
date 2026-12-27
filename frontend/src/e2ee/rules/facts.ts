/**
 * What the rules know of a list, a record, a header, the note and a consent:
 * only what their readers passed. A fact is a branded type, made only by the
 * constructors here from accepted formats, and frozen.
 */
import { e2ee } from '@semaphore-chat/shared';
import { cloneRecord, listContains, listHead } from './model';
import {
  mapGet,
  mapSet,
  newStringMap,
  type Head,
  type Id,
  type List,
  type Mark,
  type Point,
  type Record,
  type Rest,
} from './types';
import { readState, type State } from './handle';

export type EntryKind = 'first' | 'add' | 'remove' | 'new_seal_key';

export type Role = 'app' | 'recovery';

/** One entry of a list. */
export interface Entry {
  hash: Mark;
  kind: EntryKind;
  role: Role;
  /** The subject's device id. */
  device: Id;
  /** The subject's seal key. */
  seal: Mark;
  /** The device that signed the entry. */
  by: Id;
}

/** What the handover note says, and what is written into one. */
export interface Note {
  /** Chat, the other person, the newest record. */
  chats: [Id, Id, Point][];
  /** Person, the head gone by, the heads of the other lists. */
  people: [Id, Head, Head[]][];
  /** How many chats did not fit. */
  left_out: number;
}

interface HeaderData {
  chat: Id;
  with: Id;
  user: Id;
  device: Id;
  heads: { [key: string]: Head };
  record: Point;
}

interface Consent {
  device: Id;
  identity: Mark;
}

declare const factBrand: unique symbol;

type FactBrand<T, Name extends string> = T & {
  readonly [factBrand]: Name;
};

/** A list that passed its reader. */
export type ListFact = FactBrand<List, 'ListFact'>;

/** A record that passed its reader, or one the state already holds. */
export type RecordFact = FactBrand<Record, 'RecordFact'>;

/** A header whose signature was checked with a key named on an accepted list. */
export type HeaderFact = FactBrand<HeaderData, 'HeaderFact'>;

/** The handover note, read and checked. */
export type NoteFact = FactBrand<Note, 'NoteFact'>;

/** A consent to join a list, verified. */
export type ConsentFact = FactBrand<Consent, 'ConsentFact'>;

export type FactKind = 'list' | 'record' | 'header' | 'note' | 'consent';

const made = new WeakMap<object, FactKind>();

function deepFreeze(value: unknown): void {
  if (typeof value !== 'object' || value === null) return;
  for (const item of Object.values(value)) deepFreeze(item);
  Object.freeze(value);
}

/** Freeze a value and know it as a fact of this kind. */
export function madeFact<T>(kind: FactKind, value: object): T {
  deepFreeze(value);
  made.set(value, kind);
  return value as T;
}

/** Throws for anything the constructors did not make. */
export function realFact(kind: FactKind, value: object): void {
  if (made.get(value) !== kind) throw new TypeError(`not a ${kind} fact`);
}

/** Where a list entry holds what the list reader gives no field for. */
const ROLE_AT = 4;
const SEAL_AT = 78;
const SEAL_END = 110;
const SIGNER_AT = 110;
const SIGNER_END = 142;

function uuidText(bytes: Uint8Array): string {
  const text = e2ee.bytesToUuid(bytes);
  if (text === null) throw new TypeError('not a 16-byte id');
  return text;
}

function hashText(bytes: Uint8Array): string {
  if (bytes.length !== 32) throw new TypeError('not a 32-byte hash');
  return e2ee.bytesToBase64Url(bytes);
}

function entryKindOf(kind: number): EntryKind {
  switch (kind) {
    case 1:
      return 'first';
    case 2:
      return 'add';
    case 3:
      return 'remove';
    case 4:
      return 'new_seal_key';
    default:
      throw new TypeError(`unknown kind ${kind}`);
  }
}

/** Make a list fact from a list that passed its reader. */
export async function listFactOf(list: e2ee.DeviceList): Promise<ListFact> {
  // Copied before the first wait: the caller may reuse its buffers.
  const generation = list.generation;
  const copied = list.entries.map((entry) => ({
    bytes: e2ee.copyBytes(entry.bytes),
    hash: e2ee.copyBytes(entry.hash),
    subject: e2ee.copyBytes(entry.subject) as e2ee.SignKey,
    kind: entry.kind,
  }));
  const entries: Entry[] = [];
  for (const entry of copied) {
    // The reader checked the entry; it gives no field for these three.
    const raw = entry.bytes;
    const subjectDevice = uuidText(await e2ee.deviceId(entry.subject));
    const signer = e2ee.checkSignKey(raw.subarray(SIGNER_AT, SIGNER_END));
    if (!signer.ok) throw new TypeError('bad signer key');
    const signerDevice = uuidText(await e2ee.deviceId(signer.key));
    entries.push({
      hash: hashText(entry.hash),
      kind: entryKindOf(entry.kind),
      role: raw[ROLE_AT] === 2 ? 'recovery' : 'app',
      device: subjectDevice,
      seal: hashText(raw.subarray(SEAL_AT, SEAL_END)),
      by: signerDevice,
    });
  }
  const fact: List = { generation, entries };
  return madeFact('list', fact);
}

/** The newest entry of an accepted list fact. */
export function listFactHead(fact: ListFact): Head {
  realFact('list', fact);
  return listHead(fact);
}

/** Make a header fact from a header that passed its reader. */
export function headerFactOf(
  header: e2ee.Header,
  withUser: e2ee.UserId,
): HeaderFact {
  const heads = newStringMap<Head>();
  for (const member of header.members) {
    mapSet(heads, uuidText(member.user), {
      generation: member.head.generation,
      number: member.head.number,
      hash: hashText(member.head.hash),
    });
  }
  const data: HeaderData = {
    chat: uuidText(header.chat),
    with: uuidText(withUser),
    user: uuidText(header.user),
    device: uuidText(header.device),
    heads,
    record: {
      number: header.record.number,
      hash: hashText(header.record.hash),
    },
  };
  return madeFact('header', data);
}

/**
 * Make a note fact from a note that was opened. `withUser` names the other
 * person of a chat the note itself does not name; an unknown chat is kept
 * with nobody named. The lists of a person are written newest last.
 */
export function noteFactOf(
  note: e2ee.Handover,
  me: e2ee.UserId,
  withUser: (chat: e2ee.ChatId) => e2ee.UserId | undefined,
): NoteFact {
  const chats: [Id, Id, Point][] = [];
  for (const chat of note.chats) {
    const other = withUser(chat.chat);
    chats.push([
      uuidText(chat.chat),
      other === undefined ? '' : uuidText(other),
      { number: chat.number, hash: hashText(chat.hash) },
    ]);
  }
  const people: [Id, Head, Head[]][] = [];
  for (const person of note.people) {
    if (e2ee.equal(person.user, me)) continue;
    if (person.lists.length === 0) continue;
    const makeHead = (list: e2ee.NoteList): Head => ({
      generation: list.generation,
      number: list.number,
      hash: hashText(list.hash),
    });
    const newest = makeHead(person.lists[person.lists.length - 1]);
    const older = person.lists
      .slice(0, person.lists.length - 1)
      .map(makeHead);
    people.push([uuidText(person.user), newest, older]);
  }
  const data: Note = { chats, people, left_out: note.leftOut };
  return madeFact('note', data);
}

/**
 * Make a consent fact only when its signature fits. The signature is over the
 * list's identity; the fact holds the hash of entry 1, which is how the rules
 * know a list. Null if the list has no entry 1.
 */
export async function consentFactOf(
  list: e2ee.DeviceList,
  role: Role,
  sign: e2ee.SignKey,
  seal: e2ee.SealKey,
  consent: Uint8Array,
): Promise<ConsentFact | null> {
  if (list.entries.length === 0) return null;
  const roleByte = role === 'app' ? 1 : 2;
  // Copied before the first wait: the caller may reuse its buffers.
  const signKey = e2ee.copyBytes(sign) as e2ee.SignKey;
  const first = hashText(list.entries[0].hash);
  const body = e2ee.concat(
    list.user,
    list.identity,
    new Uint8Array([roleByte, 1]),
    signKey,
    seal,
  );
  const signature = e2ee.copyBytes(consent);
  const checked = await e2ee.verifySignature(signKey, 'join', body, signature);
  if (!checked.ok) return null;
  const data: Consent = {
    device: uuidText(await e2ee.deviceId(signKey)),
    identity: first,
  };
  return madeFact('consent', data);
}

function recordFactOf(record: Record): RecordFact {
  return madeFact('record', cloneRecord(record));
}

function syntheticPrevious(
  chat: e2ee.ChatId,
  user: e2ee.UserId,
  number: number,
  hash: e2ee.Hash,
): e2ee.Record {
  return {
    kind: 'other',
    rawKind: 0,
    chat: e2ee.copyBytes(chat) as e2ee.ChatId,
    number,
    user: e2ee.copyBytes(user) as e2ee.UserId,
    device: new Uint8Array(16) as e2ee.DeviceId,
    hash: e2ee.copyBytes(hash) as e2ee.Hash,
    bytes: new Uint8Array(0),
  };
}

type NamedDevices = (list: e2ee.DeviceList) => Promise<Set<string>>;

/** The device ids a served list names, each worked out once. */
function namedDevices(): NamedDevices {
  const ids = new Map<string, Promise<string>>();
  const lists = new Map<e2ee.DeviceList, Promise<Set<string>>>();
  const idOf = (subject: e2ee.SignKey): Promise<string> => {
    const key = e2ee.bytesToBase64Url(subject);
    let id = ids.get(key);
    if (id === undefined) {
      id = e2ee.deviceId(subject).then(uuidText);
      ids.set(key, id);
    }
    return id;
  };
  return (list) => {
    let found = lists.get(list);
    if (found === undefined) {
      found = Promise.all(list.entries.map((entry) => idOf(entry.subject))).then(
        (all) => new Set(all),
      );
      lists.set(list, found);
    }
    return found;
  };
}

async function generationOf(
  record: e2ee.Record,
  served: readonly e2ee.DeviceList[],
  named: NamedDevices,
): Promise<number> {
  let best = 0;
  const device = uuidText(record.device);
  for (const list of served) {
    if (!e2ee.equal(list.user, record.user)) continue;
    if ((await named(list)).has(device)) {
      if (list.generation > best) best = list.generation;
    }
  }
  return best;
}

/**
 * Read the server's records of a chat, from number 1, as far as they can be
 * checked. The second value is null only if that was all of them.
 */
export async function readRecords(
  state: State,
  chat: e2ee.ChatId,
  me: e2ee.UserId,
  withUser: e2ee.UserId,
  records: readonly Uint8Array[],
  served: readonly e2ee.DeviceList[],
): Promise<[RecordFact[], Rest | null]> {
  // Everything is read or copied before the first wait. The lists are the
  // reader's own objects, so only the array of them is copied.
  const data = readState(state);
  const chatId = e2ee.copyBytes(chat) as e2ee.ChatId;
  const meId = e2ee.copyBytes(me) as e2ee.UserId;
  const otherId = e2ee.copyBytes(withUser) as e2ee.UserId;
  const given = records.map((bytes) => e2ee.copyBytes(bytes));
  const lists = served.slice();
  const accepted = (list: e2ee.DeviceList): boolean => {
    const last = list.entries[list.entries.length - 1];
    const head: Head = {
      generation: list.generation,
      number: list.entries.length,
      hash: last === undefined ? '' : hashText(last.hash),
    };
    const person = mapGet(data.people, uuidText(list.user));
    return (
      person !== undefined &&
      person.lists.some((ours) => listContains(ours, head))
    );
  };
  const ordered = lists
    .map((list, index) => ({ list, index, accepted: accepted(list) }))
    .sort((a, b) => Number(b.accepted) - Number(a.accepted) || a.index - b.index)
    .map((item) => item.list);
  const contextBase = {
    chat: chatId,
    people: [meId, otherId] as const,
    lists: ordered,
  };
  const stored = mapGet(data.chats, uuidText(chatId))?.records.map(cloneRecord);
  const named = namedDevices();
  const chain: RecordFact[] = [];
  const zeroHash = new Uint8Array(32) as e2ee.Hash;
  let expected: { number: number; hash: e2ee.Hash } | null = {
    number: 1,
    hash: zeroHash,
  };
  for (const bytes of given) {
    const hash = await e2ee.hash('record hash', bytes);
    const storedRecord = stored?.[chain.length];
    const known =
      storedRecord !== undefined && storedRecord.hash === hashText(hash)
        ? storedRecord
        : undefined;
    let fact: RecordFact;
    if (known !== undefined) {
      fact = recordFactOf(known);
    } else {
      const previous =
        expected === null
          ? syntheticPrevious(chatId, meId, 0xffffffff, zeroHash)
          : syntheticPrevious(
              chatId,
              meId,
              expected.number - 1,
              expected.hash,
            );
      const read = await e2ee.readRecord(bytes, {
        ...contextBase,
        previous,
      });
      if (e2ee.isRefusal(read)) {
        return [
          chain,
          read.outcome === 'tooNew' ? 'too_new' : 'unchecked',
        ];
      }
      const generation = await generationOf(read, lists, named);
      const record: Record = {
        number: read.number,
        hash: hashText(read.hash),
        kind: read.kind,
        user: uuidText(read.user),
        device: uuidText(read.device),
        generation,
        bytes: e2ee.bytesToBase64Url(read.bytes),
      };
      fact = recordFactOf(record);
    }
    if (
      Number.isInteger(fact.number) &&
      fact.number >= 0 &&
      fact.number < 0xffffffff
    ) {
      expected = { number: fact.number + 1, hash };
    } else {
      expected = null;
    }
    chain.push(fact);
  }
  return [chain, null];
}

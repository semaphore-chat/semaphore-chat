/**
 * What a list, a person and a chat hold, as pure helpers over their plain
 * JSON shapes. Lists, claims and heads compare by value.
 */
import type { Entry } from './facts';
import {
  bump,
  cloneNumberMap,
  compareCodePoints,
  mapGet,
  mapKeysSorted,
  mapSet,
  newStringMap,
  type Chat,
  type Claim,
  type Draft,
  type Head,
  type KeyUse,
  type List,
  type Person,
  type Point,
  type Record,
  type Removing,
  type Turning,
} from './types';
import { MAX_LISTS, MAX_OLDER_ENTRIES } from './limits';

export function headAfter(a: Head, b: Head): boolean {
  return (
    a.generation > b.generation ||
    (a.generation === b.generation && a.number > b.number)
  );
}

export function listHead(list: List): Head {
  const entries = list.entries;
  return {
    generation: list.generation,
    number: entries.length,
    hash: entries.length === 0 ? '' : entries[entries.length - 1].hash,
  };
}

export function listContains(list: List, head: Head): boolean {
  if (list.generation !== head.generation) return false;
  if (!Number.isInteger(head.number) || head.number < 1) return false;
  if (head.number > list.entries.length) return false;
  return list.entries[head.number - 1].hash === head.hash;
}

export function listActiveAt(list: List, number: number): Map<string, Entry> {
  const found = new Map<string, Entry>();
  const take = number >= list.entries.length ? list.entries.length : number;
  const count = take < 0 ? 0 : Math.floor(take);
  for (let i = 0; i < count; i++) {
    const entry = list.entries[i];
    if (entry.kind === 'remove') {
      found.delete(entry.device);
    } else {
      found.set(entry.device, entry);
    }
  }
  const keys = Array.from(found.keys()).sort(compareCodePoints);
  const out = new Map<string, Entry>();
  for (const key of keys) {
    const entry = found.get(key);
    if (entry !== undefined) out.set(key, entry);
  }
  return out;
}

export function listActive(list: List): Map<string, Entry> {
  return listActiveAt(list, list.entries.length);
}

export function listNames(list: List, device: string): boolean {
  return list.entries.some((entry) => entry.device === device);
}

export function listAppActive(list: List, device: string): boolean {
  const entry = listActive(list).get(device);
  return entry !== undefined && entry.role === 'app';
}

export function recordPoint(record: Record): Point {
  return { number: record.number, hash: record.hash };
}

export function personNewest(person: Person): List | null {
  return person.lists.length === 0
    ? null
    : person.lists[person.lists.length - 1];
}

export function personClaimed(person: Person): boolean {
  return person.claims.length > 0 || person.claims_over;
}

export function personKnows(person: Person, head: Head): boolean {
  return person.lists.some((list) => listContains(list, head));
}

export function personKeep(person: Person): void {
  const over = Math.max(0, person.lists.length - MAX_LISTS);
  if (over > 0) person.lists.splice(0, over);
  const older = Math.max(0, person.lists.length - 1);
  let entries = 0;
  for (let i = 0; i < older; i++) entries += person.lists[i].entries.length;
  while (entries > MAX_OLDER_ENTRIES) {
    const removed = person.lists.shift();
    if (removed === undefined) break;
    entries -= removed.entries.length;
  }
}

export function personReplace(person: Person, incoming: List): void {
  const incomingHead = listHead(incoming);
  const existing = person.lists.find((ours) => listContains(ours, incomingHead));
  const chosen = cloneList(existing === undefined ? incoming : existing);
  person.lists = person.lists.filter(
    (ours) => !listContains(chosen, listHead(ours)),
  );
  person.lists.push(chosen);
  person.restarts = bump(person.restarts);
  personKeep(person);
}

export function personSettle(
  person: Person,
  mine: boolean,
): { contradicted: Claim[]; older: boolean } {
  const all = person.claims;
  const kept: Claim[] = [];
  const contradicted: Claim[] = [];
  let older = false;
  const newest = personNewest(person);
  for (const claim of all) {
    const head = claim.head;
    if (newest !== null && listContains(newest, head)) continue;
    const earlier =
      newest !== null && head.generation < newest.generation;
    if (earlier && !mine) {
      older = true;
      continue;
    }
    const later =
      newest !== null && head.generation > newest.generation;
    const reached =
      newest !== null && !headAfter(head, listHead(newest));
    if (!later && (personKnows(person, head) || reached)) {
      contradicted.push(claim);
    } else {
      kept.push(claim);
    }
  }
  person.claims = kept;
  return { contradicted, older };
}

export function chatNew(withId: string): Chat {
  return {
    with: withId,
    records: [],
    named: null,
    was_on: false,
    let_go: false,
    rest: null,
    turning: null,
  };
}

export function chatHolds(chat: Chat, point: Point): boolean {
  if (!Number.isInteger(point.number) || point.number < 1) return false;
  if (point.number > chat.records.length) return false;
  return chat.records[point.number - 1].hash === point.hash;
}

export function chatEncrypt(chat: Chat): void {
  chat.was_on = true;
  chat.let_go = false;
}

export function cloneHead(head: Head): Head {
  return { generation: head.generation, number: head.number, hash: head.hash };
}

export function clonePoint(point: Point): Point {
  return { number: point.number, hash: point.hash };
}

export function cloneRemoving(removing: Removing): Removing {
  return { device: removing.device, generation: removing.generation };
}

export function cloneEntry(entry: Entry): Entry {
  return {
    hash: entry.hash,
    kind: entry.kind,
    role: entry.role,
    device: entry.device,
    seal: entry.seal,
    by: entry.by,
  };
}

export function cloneList(list: List): List {
  return {
    generation: list.generation,
    entries: list.entries.map(cloneEntry),
  };
}

export function cloneRecord(record: Record): Record {
  return {
    number: record.number,
    hash: record.hash,
    kind: record.kind,
    user: record.user,
    device: record.device,
    generation: record.generation,
    bytes: record.bytes,
  };
}

export function cloneClaim(claim: Claim): Claim {
  return { head: cloneHead(claim.head), by: claim.by };
}

export function clonePerson(person: Person): Person {
  return {
    lists: person.lists.map(cloneList),
    restarts: person.restarts,
    claims: person.claims.map(cloneClaim),
    claims_over: person.claims_over,
    contradicted: person.contradicted.map(cloneClaim),
    wanted: person.wanted.map(cloneHead),
    offered: person.offered === null ? null : cloneList(person.offered),
    too_new: person.too_new,
    met: person.met,
  };
}

export function cloneTurning(turning: Turning): Turning {
  return {
    on: turning.on,
    after: turning.after === null ? null : clonePoint(turning.after),
    instead: turning.instead,
  };
}

export function cloneChat(chat: Chat): Chat {
  return {
    with: chat.with,
    records: chat.records.map(cloneRecord),
    named: chat.named === null ? null : clonePoint(chat.named),
    was_on: chat.was_on,
    let_go: chat.let_go,
    rest: chat.rest,
    turning: chat.turning === null ? null : cloneTurning(chat.turning),
  };
}

export function cloneDraft(draft: Draft): Draft {
  return {
    chat: draft.chat,
    encrypted: draft.encrypted,
    seen: cloneNumberMap(draft.seen),
    rounds: draft.rounds,
  };
}

export function cloneHeadsMap(heads: { [key: string]: Head }): {
  [key: string]: Head;
} {
  const out = newStringMap<Head>();
  for (const key of mapKeysSorted(heads)) {
    const head = mapGet(heads, key);
    if (head !== undefined) mapSet(out, key, cloneHead(head));
  }
  return out;
}

export function cloneKeyUse(key: KeyUse): KeyUse {
  return {
    key: key.key,
    record: clonePoint(key.record),
    heads: cloneHeadsMap(key.heads),
    uses: key.uses,
    made_at: key.made_at,
    stale: key.stale,
  };
}


/**
 * Test-only constructors for the branded facts and the plain shapes the
 * shared cases write. The module itself exposes no such constructor.
 */
import type {
  ConsentFact,
  Entry,
  Head,
  HeaderFact,
  ListFact,
  NoteFact,
  Point,
  RecordFact,
} from '../../e2ee/rules';
import { factForTest } from '../../e2ee/rules/testing';

export interface ListFactRaw {
  generation: number;
  entries: Entry[];
}

export interface RecordFactRaw {
  number: number;
  hash: string;
  kind: 'on' | 'off' | 'other';
  user: string;
  device: string;
  generation: number;
  bytes: string;
}

export interface HeaderFactRaw {
  chat: string;
  with: string;
  user: string;
  device: string;
  heads: { [key: string]: { generation: number; number: number; hash: string } };
  record: Point;
}

export interface NoteFactRaw {
  chats: [string, string, Point][];
  people: [string, Head, Head[]][];
  left_out?: number;
}

export interface ConsentFactRaw {
  device: string;
  identity: string;
}

export function listFactForTest(value: ListFactRaw): ListFact {
  const entries = value.entries.map((entry) => ({
    hash: entry.hash,
    kind: entry.kind,
    role: entry.role,
    device: entry.device,
    seal: entry.seal,
    by: entry.by,
  }));
  return factForTest('list', { generation: value.generation, entries });
}

export function recordFactForTest(value: RecordFactRaw): RecordFact {
  const record: RecordFactRaw = {
    number: value.number,
    hash: value.hash,
    kind: value.kind,
    user: value.user,
    device: value.device,
    generation: value.generation,
    bytes: value.bytes,
  };
  return factForTest('record', record);
}

export function headerFactForTest(value: HeaderFactRaw): HeaderFact {
  const heads: { [key: string]: Head } = Object.create(null) as {
    [key: string]: Head;
  };
  for (const key of Object.keys(value.heads)) {
    const head = value.heads[key];
    heads[key] = {
      generation: head.generation,
      number: head.number,
      hash: head.hash,
    };
  }
  const data = {
    chat: value.chat,
    with: value.with,
    user: value.user,
    device: value.device,
    heads,
    record: { number: value.record.number, hash: value.record.hash },
  };
  return factForTest('header', data);
}

export function noteFactForTest(value: NoteFactRaw): NoteFact {
  const chats: [string, string, Point][] = value.chats.map(
    ([chat, withId, point]) => [
      chat,
      withId,
      { number: point.number, hash: point.hash },
    ],
  );
  const people: [string, Head, Head[]][] = value.people.map(
    ([user, head, older]) => [
      user,
      { generation: head.generation, number: head.number, hash: head.hash },
      older.map((item) => ({
        generation: item.generation,
        number: item.number,
        hash: item.hash,
      })),
    ],
  );
  return factForTest('note', { chats, people, left_out: value.left_out ?? 0 });
}

export function consentFactForTest(value: ConsentFactRaw): ConsentFact {
  return factForTest('consent', {
    device: value.device,
    identity: value.identity,
  });
}

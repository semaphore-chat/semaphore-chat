/**
 * Fixed lists, headers and note inputs from the vector files, for the
 * round-trip and writer-refusal tests.
 */
import { e2ee } from '@semaphore-chat/shared';
import headerRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/header.json?raw';
import noteRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/note.json?raw';

export interface ListVec {
  user: string;
  bytes: string;
}

export interface HeaderContextVec {
  key_ref: string;
  chat: string;
  people: [string, string];
  me: string;
  lists: string[];
}

export interface HeaderGood {
  name: string;
  in: {
    writer: string;
    user: string;
    chat: string;
    record: { number: number; hash: string };
    members: Array<{ user: string; head: string }>;
    extension: string;
    sending_key: string;
  };
  bytes: string;
  context: HeaderContextVec;
  out: { key_ref: string; key_id: string };
}

export interface HeaderFixture {
  lists: Record<string, ListVec>;
  good: HeaderGood[];
}

export interface NoteGood {
  name: string;
  in?: {
    writer: string;
    list: string;
    receiver: string;
    ikm: string;
  };
  context: {
    user: string;
    own: string;
    secret: string;
    lists: string[];
  };
}

export interface NoteFixture {
  lists: Record<string, ListVec>;
  good: NoteGood[];
}

export const headerVectors = JSON.parse(headerRaw) as HeaderFixture;
export const noteVectors = JSON.parse(noteRaw) as NoteFixture;

export function hexBytes(text: string): Uint8Array {
  const bytes = e2ee.hexToBytes(text);
  if (bytes === null) throw new Error(`bad hex: ${text.slice(0, 32)}`);
  return bytes;
}

export function userIdOf(text: string): e2ee.UserId {
  const id = e2ee.userIdFromBytes(hexBytes(text));
  if (id === null) throw new Error('bad user id');
  return id;
}

export function chatIdOf(text: string): e2ee.ChatId {
  const id = e2ee.chatIdFromBytes(hexBytes(text));
  if (id === null) throw new Error('bad chat id');
  return id;
}

export function messageIdOf(text: string): e2ee.MessageId {
  const id = e2ee.messageIdFromBytes(hexBytes(text));
  if (id === null) throw new Error('bad message id');
  return id;
}

export function hashOf(text: string): e2ee.Hash {
  const bytes = hexBytes(text);
  if (bytes.length !== 32) throw new Error('bad hash');
  return bytes as e2ee.Hash;
}

export function deviceOf(text: string): e2ee.DeviceId {
  const bytes = hexBytes(text);
  if (bytes.length !== 16) throw new Error('bad device id');
  return bytes as e2ee.DeviceId;
}

export function headOf(text: string): e2ee.Head {
  const head = e2ee.readHead(hexBytes(text));
  if (head === null) throw new Error('bad head');
  return head;
}

export async function loadLists(
  doc: { lists: Record<string, ListVec> },
): Promise<Record<string, e2ee.DeviceList>> {
  const out: Record<string, e2ee.DeviceList> = {};
  for (const [name, stored] of Object.entries(doc.lists)) {
    const read = await e2ee.readList(userIdOf(stored.user), hexBytes(stored.bytes));
    if (e2ee.isRefusal(read)) {
      throw new Error(`list ${name} refused: ${read.reason}`);
    }
    out[name] = read;
  }
  return out;
}

export async function readPlainHeader(lists: Record<string, e2ee.DeviceList>): Promise<{
  header: e2ee.Header;
  good: HeaderGood;
}> {
  const good = headerVectors.good[0];
  const context: e2ee.HeaderContext = {
    keyRef: hashOf(good.context.key_ref),
    chat: chatIdOf(good.context.chat),
    people: [userIdOf(good.context.people[0]), userIdOf(good.context.people[1])],
    me: userIdOf(good.context.me),
    lists: good.context.lists.map((name) => lists[name]),
  };
  const read = await e2ee.readHeader(hexBytes(good.bytes), context);
  if (e2ee.isRefusal(read)) throw new Error(`header refused: ${read.reason}`);
  return { header: read, good };
}

export function plainInput(good: HeaderGood): {
  user: e2ee.UserId;
  chat: e2ee.ChatId;
  record: { number: number; hash: e2ee.Hash };
  members: Array<{ user: e2ee.UserId; head: e2ee.Head }>;
  extension: Uint8Array;
} {
  return {
    user: userIdOf(good.in.user),
    chat: chatIdOf(good.in.chat),
    record: { number: good.in.record.number, hash: hashOf(good.in.record.hash) },
    members: good.in.members.map((member) => ({
      user: userIdOf(member.user),
      head: headOf(member.head),
    })),
    extension: hexBytes(good.in.extension),
  };
}

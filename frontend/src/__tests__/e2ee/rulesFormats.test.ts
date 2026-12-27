// @vitest-environment node
/**
 * The facts the rules take, made from the format vectors. What each should hold
 * is read here from the raw vector, not through facts.ts.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../e2ee/crypto';
import { signLabeled } from '../../e2ee/crypto/keys';
import * as rules from '../../e2ee/rules';
import { personEntry } from '../../e2ee/rules/state';
import { stateDataForTest } from '../../e2ee/rules/testing';
import listRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors.json?raw';
import recordRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/record.json?raw';
import {
  chatIdOf,
  headerVectors,
  hexBytes,
  loadLists,
  noteVectors,
  userIdOf,
  type ListVec,
} from './fixtures';

afterEach(() => vi.restoreAllMocks());

const b64 = (bytes: Uint8Array): string => e2ee.bytesToBase64Url(bytes);

/** A 16-byte id as UUID text. */
function uuid(bytes: Uint8Array): string {
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

async function deviceText(sign: Uint8Array): Promise<string> {
  return uuid(await e2ee.deviceId(sign as e2ee.SignKey));
}

/** The entries of a list's bytes: each starts with its own length. */
function rawEntries(bytes: Uint8Array): Uint8Array[] {
  const out: Uint8Array[] = [];
  for (let at = 0; at < bytes.length; ) {
    const length = bytes[at] * 256 + bytes[at + 1];
    out.push(bytes.subarray(at, at + length));
    at += length;
  }
  return out;
}

async function expectedEntry(raw: Uint8Array) {
  return {
    hash: b64(await e2ee.hash('list entry hash', raw)),
    kind: ['first', 'add', 'remove', 'new_seal_key'][raw[3] - 1],
    role: ['app', 'recovery'][raw[4] - 1],
    device: await deviceText(raw.subarray(46, 78)),
    seal: b64(raw.subarray(78, 110)),
    by: await deviceText(raw.subarray(110, 142)),
  };
}

const uint32 = (bytes: Uint8Array, at: number): number =>
  new DataView(bytes.buffer, bytes.byteOffset).getUint32(at);

async function everyKind() {
  const file = JSON.parse(listRaw) as {
    lists: { name: string; bytes: string; in: { user: string } }[];
  };
  const vec = file.lists.find((one) => one.name === 'a list with every entry kind')!;
  const read = await e2ee.readList(userIdOf(vec.in.user), hexBytes(vec.bytes));
  if (e2ee.isRefusal(read)) throw new Error(read.reason);
  return { vec, list: read };
}

describe('list facts', () => {
  it('holds every field of every entry', async () => {
    const { vec, list } = await everyKind();
    const raw = rawEntries(hexBytes(vec.bytes));
    const expected = await Promise.all(raw.map(expectedEntry));
    expect(new Set(expected.map((entry) => entry.kind)).size).toBe(4);
    expect(new Set(expected.map((entry) => entry.role)).size).toBe(2);
    expect(expected.some((entry) => entry.by !== entry.device)).toBe(true);
    const fact = await rules.listFactOf(list);
    expect(fact).toEqual({ generation: uint32(raw[0], 6), entries: expected });
    expect(rules.listFactHead(fact)).toEqual({
      generation: uint32(raw[0], 6),
      number: raw.length,
      hash: expected[expected.length - 1].hash,
    });
  });
});

describe('header facts', () => {
  it('holds every field of every header', async () => {
    const lists = await loadLists(headerVectors);
    for (const good of headerVectors.good) {
      const context = good.context;
      const header = await e2ee.readHeader(hexBytes(good.bytes), {
        keyRef: hexBytes(context.key_ref) as e2ee.Hash,
        chat: chatIdOf(context.chat),
        people: [userIdOf(context.people[0]), userIdOf(context.people[1])],
        me: userIdOf(context.me),
        lists: context.lists.map((name) => lists[name]),
      });
      if (e2ee.isRefusal(header)) throw new Error(header.reason);
      const other = context.people.find((person) => person !== good.in.user)!;
      const writer = await crypto.signingKeyFromSeed(hexBytes(good.in.writer));
      const heads = Object.fromEntries(
        good.in.members.map((member) => {
          const head = hexBytes(member.head);
          return [
            uuid(hexBytes(member.user)),
            {
              generation: uint32(head, 0),
              number: uint32(head, 4),
              hash: b64(head.subarray(8, 40)),
            },
          ];
        }),
      );
      expect(rules.headerFactOf(header, userIdOf(other))).toEqual({
        chat: uuid(hexBytes(good.in.chat)),
        with: uuid(hexBytes(other)),
        user: uuid(hexBytes(good.in.user)),
        device: await deviceText(writer.public),
        heads,
        record: {
          number: good.in.record.number,
          hash: b64(hexBytes(good.in.record.hash)),
        },
      });
    }
  });
});

interface NoteOut {
  chats: { chat: string; number: number; hash: string }[];
  people: { user: string; lists: { generation: number; number: number; hash: string }[] }[];
}

async function openedNote() {
  const good = noteVectors.good[0] as (typeof noteVectors.good)[number] & {
    bytes: string;
    out: { note: NoteOut };
  };
  const lists = await loadLists(noteVectors);
  const own = e2ee.checkSignKey(hexBytes(good.context.own));
  if (!own.ok) throw new Error(own.reason);
  const opened = await crypto.openNote(
    hexBytes(good.bytes),
    { list: lists[good.context.lists[0]], user: userIdOf(good.context.user), own: own.key },
    await crypto.sealingKeyFromSecret(hexBytes(good.context.secret)),
  );
  if ('outcome' in opened) throw new Error(opened.reason);
  return { handover: opened.handover, note: good.out.note };
}

const BOB = 'b2'.repeat(16);

describe('note facts', () => {
  it('holds the chats and people, newest list last, without me', async () => {
    const { handover, note } = await openedNote();
    const [known, unknown] = note.chats;
    const withUser = (chat: e2ee.ChatId) =>
      uuid(chat) === known.chat ? userIdOf(BOB) : undefined;
    const lists = note.people[0].lists;
    expect(lists.length).toBe(2);
    const head = ({ generation, number, hash }: (typeof lists)[number]) => ({
      generation,
      number,
      hash,
    });
    const chats = [
      [known.chat, uuid(hexBytes(BOB)), { number: known.number, hash: known.hash }],
      [unknown.chat, '', { number: unknown.number, hash: unknown.hash }],
    ];
    expect(rules.noteFactOf(handover, userIdOf(BOB), withUser)).toEqual({
      chats,
      people: [[note.people[0].user, head(lists[1]), [head(lists[0])]]],
      left_out: 0,
    });
    const me = handover.people[0].user;
    const nobody = { user: userIdOf(BOB), lists: [] };
    expect(
      rules.noteFactOf(
        { chats: handover.chats, people: [...handover.people, nobody], leftOut: 7 },
        me,
        withUser,
      ),
    ).toEqual({ chats, people: [], left_out: 7 });
  });
});

describe('consent facts', () => {
  it('takes the consent of an add entry, and nothing changed', async () => {
    const { vec, list } = await everyKind();
    const raw = rawEntries(hexBytes(vec.bytes));
    const user = userIdOf(vec.in.user);
    const identity = list.identity;
    const adds = raw.filter((entry) => entry[3] === 2);
    expect(new Set(adds.map((entry) => entry[4])).size).toBe(2);
    for (const entry of adds) {
      const role = entry[4] === 1 ? 'app' : 'recovery';
      const sign = entry.slice(46, 78) as e2ee.SignKey;
      const seal = entry.slice(78, 110) as e2ee.SealKey;
      const consent = entry.slice(142, 206);
      const of = (
        change: Partial<{
          user: e2ee.UserId;
          identity: e2ee.Hash;
          role: rules.Role;
          sign: e2ee.SignKey;
          seal: e2ee.SealKey;
          consent: Uint8Array;
        }> = {},
      ) => {
        const given = { user, identity, role, sign, seal, consent, ...change } as const;
        return rules.consentFactOf(
          { ...list, user: given.user, identity: given.identity },
          given.role,
          given.sign,
          given.seal,
          given.consent,
        );
      };
      // Verified over the identity; held to the hash of entry 1, as the rules know a list.
      expect(await of()).toEqual({
        device: await deviceText(sign),
        identity: b64(list.entries[0].hash),
      });
      const flipped = consent.slice();
      flipped[10] ^= 1;
      const otherKeys = raw[0];
      expect(await of({ user: userIdOf(BOB) })).toBeNull();
      expect(await of({ identity: new Uint8Array(32) as e2ee.Hash })).toBeNull();
      expect(await of({ role: role === 'app' ? 'recovery' : 'app' })).toBeNull();
      expect(await of({ sign: otherKeys.slice(46, 78) as e2ee.SignKey })).toBeNull();
      expect(await of({ seal: otherKeys.slice(78, 110) as e2ee.SealKey })).toBeNull();
      expect(await of({ consent: flipped })).toBeNull();
    }
  });
});

interface RecordFile {
  lists: Record<string, ListVec>;
  good: { name: string; bytes: string; in: { writer: string } }[];
}

const recordFile = JSON.parse(recordRaw) as RecordFile;
const ANNA = 'a1'.repeat(16);
const CHAT = 'c4'.repeat(16);
const ZERO = new Uint8Array(32) as e2ee.Hash;

/** A record signed by the device of `seed`, with any number and previous hash. */
async function signedRecord(seed: string, number: number, previousHash: Uint8Array) {
  const writer = await crypto.signingKeyFromSeed(hexBytes(seed));
  const body = e2ee.encodeRecordBody({
    kind: 2,
    chat: chatIdOf(CHAT),
    number,
    previousHash: previousHash as e2ee.Hash,
    user: userIdOf(ANNA),
    device: await e2ee.deviceId(writer.public),
    members: [],
    extension: new Uint8Array(0),
  });
  const signature = await signLabeled(writer, 'chat change', body);
  return {
    bytes: e2ee.concat(body, signature),
    device: await deviceText(writer.public),
  };
}

const recordHash = (bytes: Uint8Array) => e2ee.hash('record hash', bytes);

async function setup() {
  const lists = await loadLists(recordFile);
  const state = rules.newState(uuid(hexBytes(ANNA)), 'd', 's');
  const read = (records: Uint8Array[], served: e2ee.DeviceList[]) =>
    rules.readRecords(
      state,
      chatIdOf(CHAT),
      userIdOf(ANNA),
      userIdOf(BOB),
      records,
      served,
    );
  const accept = async (list: e2ee.DeviceList) => {
    personEntry(stateDataForTest(state), uuid(list.user)).lists.push(await rules.listFactOf(list));
  };
  const store = (records: rules.Record[]) => {
    stateDataForTest(state).chats[uuid(hexBytes(CHAT))] = {
      with: uuid(hexBytes(BOB)),
      records,
      named: null,
      was_on: true,
      let_go: false,
      rest: null,
      turning: null,
    };
  };
  return { lists, state, read, accept, store };
}

/** The seed of a device that `anna` and `anna_old` both name, and one only `anna` names. */
const SHARED_SEED = '12'.repeat(32);
const ANNA_SEED = '11'.repeat(32);

const first = () => hexBytes(recordFile.good[0].bytes);

function storedRecord(number: number, hash: e2ee.Hash): rules.Record {
  return {
    number,
    hash: b64(hash),
    kind: 'on',
    user: 'nobody',
    device: 'no device',
    generation: 0,
    bytes: 'as stored',
  };
}

describe('readRecords', () => {
  it('holds every field of the first record', async () => {
    const { lists, read } = await setup();
    const bytes = first();
    const [chain, rest] = await read([bytes], [lists.anna, lists.anna_old, lists.bob]);
    expect(rest).toBeNull();
    const writer = await crypto.signingKeyFromSeed(hexBytes(recordFile.good[0].in.writer));
    expect(chain).toEqual([
      {
        number: 1,
        hash: b64(await recordHash(bytes)),
        kind: 'on',
        user: uuid(hexBytes(ANNA)),
        device: await deviceText(writer.public),
        generation: uint32(hexBytes(recordFile.lists.anna.bytes), 6),
        bytes: b64(bytes),
      },
    ]);
  });

  it('gives the chain so far for a wrong number or previous hash', async () => {
    const { lists, read } = await setup();
    const hash = await recordHash(first());
    const served = [lists.anna];
    const good = await signedRecord(ANNA_SEED, 2, hash);
    expect((await read([first(), good.bytes], served))[1]).toBeNull();
    for (const [number, previous] of [
      [3, hash],
      [1, hash],
      [2, ZERO],
    ] as const) {
      const bad = await signedRecord(ANNA_SEED, number, previous);
      const [chain, rest] = await read([first(), bad.bytes], served);
      expect([chain.length, rest]).toEqual([1, 'unchecked']);
    }
    const second = await signedRecord(ANNA_SEED, 2, ZERO);
    expect(await read([second.bytes], served)).toEqual([[], 'unchecked']);
  });

  it('says too new for a later version', async () => {
    const { lists, read } = await setup();
    const later = first().slice();
    later[0] = 2;
    const [chain, rest] = await read([first(), later], [lists.anna]);
    expect([chain.length, rest]).toEqual([1, 'too_new']);
  });

  it('takes a stored record over, whoever signed it', async () => {
    const { read, store } = await setup();
    const stored = storedRecord(1, await recordHash(first()));
    store([stored]);
    const [chain, rest] = await read([first()], []);
    expect(rest).toBeNull();
    expect(chain).toEqual([stored]);
    // A copy, frozen like every fact.
    expect(chain[0]).not.toBe(stored);
    expect(Object.isFrozen(chain[0])).toBe(true);
  });

  it('follows a stored record by its number and the hash of its bytes', async () => {
    const { lists, read, store } = await setup();
    const hash = await recordHash(first());
    store([storedRecord(0xfffffffe, hash)]);
    const last = await signedRecord(ANNA_SEED, 0xffffffff, hash);
    const [chain, rest] = await read([first(), last.bytes], [lists.anna]);
    expect([chain.length, rest]).toEqual([2, null]);
  });

  it('lets nothing follow record number 0xffffffff', async () => {
    const { lists, read, store } = await setup();
    const hash = await recordHash(first());
    store([storedRecord(0xffffffff, hash)]);
    for (const [number, previous] of [
      [0, hash],
      [0xffffffff, hash],
      [1, ZERO],
    ] as const) {
      const next = await signedRecord(ANNA_SEED, number, previous);
      const [chain, rest] = await read([first(), next.bytes], [lists.anna]);
      expect([chain.length, rest]).toEqual([1, 'unchecked']);
    }
    const later = first().slice();
    later[0] = 2;
    expect((await read([first(), later], [lists.anna]))[1]).toBe('too_new');
  });

  it('reads a signer on a served list that is not accepted', async () => {
    const { lists, read, accept } = await setup();
    await accept(lists.anna_old);
    const record = await signedRecord(ANNA_SEED, 1, ZERO);
    expect(await read([record.bytes], [lists.anna_old])).toEqual([[], 'unchecked']);
    const [chain, rest] = await read([record.bytes], [lists.anna_old, lists.anna]);
    expect(rest).toBeNull();
    expect(chain[0].device).toBe(record.device);
  });

  it('asks the accepted lists first', async () => {
    const { lists, read, accept } = await setup();
    await accept(lists.anna_old);
    const spy = vi.spyOn(e2ee, 'readRecord');
    await read([first()], [lists.anna, lists.bob, lists.anna_old]);
    expect(spy.mock.calls[0][1].lists).toEqual([lists.anna_old, lists.anna, lists.bob]);
  });

  it('gives the highest generation that names the device', async () => {
    const { lists, read, accept } = await setup();
    await accept(lists.anna_old);
    const record = await signedRecord(SHARED_SEED, 1, ZERO);
    const generations = [lists.anna, lists.anna_old].map((list) => list.generation);
    for (const served of [
      [lists.anna, lists.anna_old],
      [lists.anna_old, lists.anna],
    ]) {
      const [chain] = await read([record.bytes], served);
      expect(chain[0].generation).toBe(Math.max(...generations));
    }
    const [chain] = await read([record.bytes], [lists.anna_old, lists.bob]);
    expect(chain[0].generation).toBe(lists.anna_old.generation);
  });
});

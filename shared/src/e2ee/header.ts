/**
 * The header of a sending key: who wrote it, for which chat and for whom.
 * Every check that needs no signature runs before the signature of step 7.
 */
import {
  concat,
  copyBytes,
  equal,
  readU16BE,
  readU32BE,
  writeU16BE,
  writeU32BE,
} from './bytes';
import {
  checkSealKey,
  checkSignKey,
  deviceId,
  hash,
  verifySignature,
} from './keys';
import { headBytes, readHead, type DeviceList, type Head } from './list';
import { refused, ReadResult, Refusal } from './refusal';
import type { ChatId, DeviceId, Hash, SignKey, UserId } from './types';

export const MAX_EXTENSION = 2048;
export const PLACE_DM = 1;
export const HEADER_VERSION = 1;

const FIXED = 120;
const MEMBER = 56;
const SIGNATURE = 64;
const MIN_HEADER = 186;

/** Refuse every place but a DM; the reserved ones as too new. */
export function checkPlace(step: number, place: number): Refusal | null {
  if (place === PLACE_DM) return null;
  if (place === 2 || place === 3) {
    return refused('tooNew', step, `reserved place ${place}`);
  }
  return refused('damaged', step, `unknown place ${place}`);
}

/** Compare two byte strings lexicographically, unsigned. */
export function compareBytes(a: Uint8Array, b: Uint8Array): number {
  const length = Math.min(a.length, b.length);
  for (let i = 0; i < length; i++) {
    if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
  }
  return a.length - b.length;
}

/** A person a key is for, with the head of their list as the writer knows it. */
export interface Member {
  readonly user: UserId;
  readonly head: Head;
}

export interface HeaderRecord {
  readonly number: number;
  readonly hash: Hash;
}

/** What the reader knows when it reads a header. */
export interface HeaderContext {
  readonly keyRef: Hash;
  readonly chat: ChatId;
  readonly people: readonly [UserId, UserId];
  readonly me: UserId;
  readonly lists: readonly DeviceList[];
}

/** A header that passed steps 1 to 7. */
export interface Header {
  readonly keyRef: Hash;
  readonly chat: ChatId;
  readonly user: UserId;
  readonly device: DeviceId;
  readonly writer: SignKey;
  readonly keyId: Hash;
  readonly record: HeaderRecord;
  readonly members: readonly [Member, Member];
}

/** The bytes of a header up to, but not including, its signature. */
export interface HeaderBodyInput {
  readonly chat: ChatId;
  readonly user: UserId;
  readonly device: DeviceId;
  readonly keyId: Hash;
  readonly record: HeaderRecord;
  readonly members: readonly Member[];
  readonly extension: Uint8Array;
}

/** `key ref` = `H(header hash; the whole header)`. */
export async function keyRef(header: Uint8Array): Promise<Hash> {
  return hash('header hash', header);
}

/** Build the header bytes before its signature. */
export function encodeHeaderBody(input: HeaderBodyInput): Uint8Array {
  const extension = copyBytes(input.extension);
  if (extension.length > MAX_EXTENSION) {
    throw new RangeError('extension is over the limit');
  }
  if (input.members.length !== 2) throw new RangeError('a header has two members');
  const parts: Uint8Array[] = [
    new Uint8Array([HEADER_VERSION, PLACE_DM]),
    input.chat,
    input.user,
    input.device,
    input.keyId,
    writeU32BE(input.record.number),
    input.record.hash,
    writeU16BE(input.members.length),
  ];
  for (const member of input.members) {
    parts.push(member.user, headBytes(member.head));
  }
  parts.push(writeU16BE(extension.length), extension);
  return concat(...parts);
}

interface SubjectAtHead {
  readonly sign: SignKey;
  readonly role: 'app' | 'recovery';
}

/** The device's subject as it stands after entry `number`, or null if not active then. */
async function subjectAt(
  list: DeviceList,
  number: number,
  device: DeviceId,
): Promise<SubjectAtHead | null> {
  let found: SubjectAtHead | null = null;
  const last = Math.min(number, list.entries.length);
  for (let n = 1; n <= last; n++) {
    const raw = list.entries[n - 1].bytes;
    const sign = checkSignKey(raw.subarray(46, 78));
    if (!sign.ok) continue;
    const id = await deviceId(sign.key);
    if (!equal(id, device)) continue;
    if (raw[3] === 3) {
      found = null;
      continue;
    }
    const seal = checkSealKey(raw.subarray(78, 110));
    if (!seal.ok) {
      found = null;
      continue;
    }
    found = { sign: sign.key, role: raw[4] === 2 ? 'recovery' : 'app' };
  }
  return found;
}

/** Step 1: the shape, or why the bytes have none. */
function readShape(
  data: Uint8Array,
): ReadResult<{ members: Member[]; record: HeaderRecord }> {
  // Step 1: version, size, place, extension, members sorted without repeats.
  if (data.length === 0) return refused('damaged', 1, 'empty');
  if (data[0] !== HEADER_VERSION) {
    return refused('tooNew', 1, `unknown version ${data[0]}`);
  }
  if (data.length < MIN_HEADER) return refused('damaged', 1, 'too short');
  const placeRefusal = checkPlace(1, data[1]);
  if (placeRefusal !== null) return placeRefusal;
  const count = readU16BE(data, 118);
  const extensionAt = FIXED + MEMBER * count;
  if (data.length < extensionAt + 2 + SIGNATURE) {
    return refused('damaged', 1, 'too short');
  }
  const extensionLength = readU16BE(data, extensionAt);
  if (extensionLength > MAX_EXTENSION) {
    return refused('damaged', 1, 'extension is over the limit');
  }
  if (data.length !== extensionAt + 2 + extensionLength + SIGNATURE) {
    return refused('damaged', 1, 'wrong size');
  }
  const members: Member[] = [];
  for (let i = 0; i < count; i++) {
    const at = FIXED + MEMBER * i;
    const head = readHead(data.subarray(at + 16, at + 56));
    if (head === null) return refused('damaged', 1, 'wrong size');
    members.push({
      user: copyBytes(data.subarray(at, at + 16)) as UserId,
      head,
    });
  }
  for (let i = 1; i < members.length; i++) {
    if (compareBytes(members[i - 1].user, members[i].user) >= 0) {
      return refused('damaged', 1, 'members are out of order');
    }
  }
  const recordNumber = readU32BE(data, 82);
  if (recordNumber === 0) {
    return refused('damaged', 1, 'record number is zero');
  }
  const record: HeaderRecord = {
    number: recordNumber,
    hash: copyBytes(data.subarray(86, 118)) as Hash,
  };
  return { members, record };
}

/** What a header's own bytes say, with its key ref. */
export type HeaderOuter = Omit<Header, 'writer'>;

/**
 * The shape of a header and what it names. Nothing about who wrote it is
 * checked; only `readHeader` does that.
 */
export async function readHeaderOuter(
  bytes: Uint8Array,
): Promise<ReadResult<HeaderOuter>> {
  const data = copyBytes(bytes);
  const shape = readShape(data);
  if ('outcome' in shape) return shape;
  const { members, record } = shape;
  if (members.length !== 2) return refused('damaged', 3, 'not two members');
  return {
    keyRef: await hash('header hash', data),
    chat: copyBytes(data.subarray(2, 18)) as ChatId,
    user: copyBytes(data.subarray(18, 34)) as UserId,
    device: copyBytes(data.subarray(34, 50)) as DeviceId,
    keyId: copyBytes(data.subarray(50, 82)) as Hash,
    record,
    members: [members[0], members[1]],
  };
}

/** Read a header in its reader steps. Never throws on bad bytes. */
export async function readHeader(
  bytes: Uint8Array,
  context: HeaderContext,
): Promise<ReadResult<Header>> {
  const data = copyBytes(bytes);

  const shape = readShape(data);
  if ('outcome' in shape) return shape;
  const { members, record } = shape;

  // Step 2: it is the header that was asked for.
  const reference = await hash('header hash', data);
  if (!equal(reference, context.keyRef)) {
    return refused('damaged', 2, 'not the header that was asked for');
  }

  // Step 3: the chat, and for a DM exactly its two people, the reader among them.
  const chat = copyBytes(data.subarray(2, 18)) as ChatId;
  if (!equal(chat, context.chat)) return refused('damaged', 3, 'another chat');
  if (members.length !== 2) return refused('damaged', 3, 'not two members');
  if (!members.every((m) => context.people.some((p) => equal(p, m.user)))) {
    return refused('damaged', 3, 'a member is not in the chat');
  }
  if (!members.some((m) => equal(m.user, context.me))) {
    return refused('damaged', 3, 'the reader is not a member');
  }

  // Step 4: the writer is a member.
  const user = copyBytes(data.subarray(18, 34)) as UserId;
  const own = members.find((m) => equal(m.user, user));
  if (own === undefined) return refused('damaged', 4, 'the writer is not a member');

  // Step 5: the writer's own head is an entry of an accepted list.
  const head = own.head;
  const list = context.lists.find((candidate) => {
    if (!equal(candidate.user, user)) return false;
    if (candidate.generation !== head.generation) return false;
    const at = candidate.hashAt(head.number);
    return at !== undefined && equal(at, head.hash);
  });
  if (list === undefined) {
    return refused('waiting', 5, 'the named head is on no accepted list');
  }

  // Step 6: at that entry the device is active, with the app role.
  const device = copyBytes(data.subarray(34, 50)) as DeviceId;
  const subject = await subjectAt(list, head.number, device);
  if (subject === null || subject.role !== 'app') {
    return refused('damaged', 6, 'the device was not an active app device');
  }

  // Step 7: the signature.
  const signed = data.subarray(0, data.length - SIGNATURE);
  const signature = data.subarray(data.length - SIGNATURE);
  const check = await verifySignature(
    subject.sign,
    'sending key',
    signed,
    signature,
  );
  if (!check.ok) {
    return refused('damaged', 7, `signature: ${check.reason}`);
  }

  return {
    keyRef: reference,
    chat,
    user,
    device,
    writer: subject.sign,
    keyId: copyBytes(data.subarray(50, 82)) as Hash,
    record,
    members: [members[0], members[1]],
  };
}

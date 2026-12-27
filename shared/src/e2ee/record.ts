/**
 * A record that a chat was switched on or off. Every record kind, also a
 * future one, has the same layout; an unknown kind stays in the chain and
 * changes nothing.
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
import { checkPlace, compareBytes, MAX_EXTENSION } from './header';
import { checkSignKey, deviceId, hash, verifySignature } from './keys';
import type { DeviceList } from './list';
import { refused, ReadResult } from './refusal';
import type { ChatId, DeviceId, Hash, SignKey, UserId } from './types';

export const RECORD_VERSION = 1;
const FIXED = 89;
const SIGNATURE = 64;
const MIN_RECORD = 155;

const ZERO_HASH = new Uint8Array(32) as Hash;

export type RecordKind = 'on' | 'off' | 'other';

export interface RecordContext {
  readonly chat: ChatId;
  readonly people: readonly [UserId, UserId];
  readonly previous: Record | null;
  readonly lists: readonly DeviceList[];
}

export interface Record {
  readonly kind: RecordKind;
  readonly rawKind: number;
  readonly chat: ChatId;
  readonly number: number;
  readonly user: UserId;
  readonly device: DeviceId;
  readonly hash: Hash;
  readonly bytes: Uint8Array;
}

export interface RecordBodyInput {
  readonly kind: number;
  readonly chat: ChatId;
  readonly number: number;
  readonly previousHash: Hash;
  readonly user: UserId;
  readonly device: DeviceId;
  readonly members: readonly UserId[];
  readonly extension: Uint8Array;
}

export interface FollowingRecord {
  readonly number: number;
  readonly hash: Hash;
}

/** Number and previous hash of the record after `previous`. */
export function followingRecord(previous: Record | null): FollowingRecord | null {
  if (previous === null) return { number: 1, hash: ZERO_HASH };
  if (previous.number >= 0xffffffff) return null;
  return { number: previous.number + 1, hash: previous.hash };
}

/** Build the record bytes before its signature. */
export function encodeRecordBody(input: RecordBodyInput): Uint8Array {
  const extension = copyBytes(input.extension);
  if (extension.length > MAX_EXTENSION) {
    throw new RangeError('extension is over the limit');
  }
  const parts: Uint8Array[] = [
    new Uint8Array([RECORD_VERSION, input.kind, 1]),
    input.chat,
    writeU32BE(input.number),
    input.previousHash,
    input.user,
    input.device,
    writeU16BE(input.members.length),
  ];
  for (const member of input.members) parts.push(member);
  parts.push(writeU16BE(extension.length), extension);
  return concat(...parts);
}

async function appKeyAt(
  list: DeviceList,
  device: DeviceId,
): Promise<{ key: SignKey | null; named: boolean }> {
  let named = false;
  for (const entry of list.entries) {
    const raw = entry.bytes;
    const sign = checkSignKey(raw.subarray(46, 78));
    if (!sign.ok) continue;
    const id = await deviceId(sign.key);
    if (!equal(id, device)) continue;
    named = true;
    if (raw[4] === 1) return { key: sign.key, named };
  }
  return { key: null, named };
}

/** Read a record in its reader steps. Never throws on bad bytes. */
export async function readRecord(
  bytes: Uint8Array,
  context: RecordContext,
): Promise<ReadResult<Record>> {
  const data = copyBytes(bytes);

  // Step 1: version, size, place, extension, members sorted without repeats.
  if (data.length === 0) return refused('damaged', 1, 'empty');
  if (data[0] !== RECORD_VERSION) {
    return refused('tooNew', 1, `unknown version ${data[0]}`);
  }
  if (data.length < MIN_RECORD) return refused('damaged', 1, 'too short');
  const placeRefusal = checkPlace(1, data[2]);
  if (placeRefusal !== null) return placeRefusal;
  const count = readU16BE(data, 87);
  const extensionAt = FIXED + 16 * count;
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
  const members: Uint8Array[] = [];
  for (let i = 0; i < count; i++) {
    const at = FIXED + 16 * i;
    members.push(data.subarray(at, at + 16));
  }
  for (let i = 1; i < members.length; i++) {
    if (compareBytes(members[i - 1], members[i]) >= 0) {
      return refused('damaged', 1, 'members are out of order');
    }
  }

  // Step 2: this chat, and the next link of its chain.
  const chat = copyBytes(data.subarray(3, 19)) as ChatId;
  if (!equal(chat, context.chat)) return refused('damaged', 2, 'another chat');
  const number = readU32BE(data, 19);
  const expected = followingRecord(context.previous);
  if (
    expected === null ||
    number !== expected.number ||
    !equal(data.subarray(23, 55), expected.hash)
  ) {
    return refused('damaged', 2, 'the chain does not fit');
  }

  // Step 3: the signer is one of the two; kind and members fit.
  const user = copyBytes(data.subarray(55, 71)) as UserId;
  if (!context.people.some((person) => equal(person, user))) {
    return refused('damaged', 3, 'the signer is not in the chat');
  }
  const rawKind = data[1];
  const kind: RecordKind =
    rawKind === 1 ? 'on' : rawKind === 2 ? 'off' : 'other';
  if (kind === 'on') {
    const people = [copyBytes(context.people[0]), copyBytes(context.people[1])];
    people.sort(compareBytes);
    if (
      members.length !== 2 ||
      !equal(members[0], people[0]) ||
      !equal(members[1], people[1])
    ) {
      return refused('damaged', 3, 'the members do not fit an on');
    }
  } else if (kind === 'off') {
    if (members.length !== 0) {
      return refused('damaged', 3, 'an off has no members');
    }
  }

  // Step 4: an app device on some accepted list of the signer.
  const device = copyBytes(data.subarray(71, 87)) as DeviceId;
  let appKey: SignKey | null = null;
  let named = false;
  for (const list of context.lists) {
    if (!equal(list.user, user)) continue;
    const at = await appKeyAt(list, device);
    named = named || at.named;
    if (at.key !== null) {
      appKey = at.key;
      break;
    }
  }
  if (appKey === null) {
    return named
      ? refused('damaged', 4, 'the device has another role')
      : refused('waiting', 4, 'the signing device is on no accepted list');
  }

  // Step 5: the signature.
  const signed = data.subarray(0, data.length - SIGNATURE);
  const signature = data.subarray(data.length - SIGNATURE);
  const check = await verifySignature(appKey, 'chat change', signed, signature);
  if (!check.ok) {
    return refused('damaged', 5, `signature: ${check.reason}`);
  }

  return {
    kind,
    rawKind,
    chat,
    number,
    user,
    device,
    hash: await hash('record hash', data),
    bytes: data,
  };
}

/**
 * Whether a record counts, and what it switches to. An "on" always does; an
 * "off" only if its device is active now on `newest`.
 */
export async function recordSwitch(
  record: Record,
  newest: DeviceList,
): Promise<'on' | 'off' | null> {
  if (record.kind === 'on') return 'on';
  if (record.kind !== 'off') return null;
  if (!equal(newest.user, record.user)) return null;
  for (const active of newest.active) {
    if (active.role !== 'app') continue;
    if (equal(await deviceId(active.sign), record.device)) return 'off';
  }
  return null;
}

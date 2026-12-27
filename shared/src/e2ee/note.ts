/**
 * The handover note: what the device that got the tap tells the new one.
 * The outer checks (steps 1 to 6) need no secret; opening and the JSON are in
 * the crypto half and content.ts.
 */
import { concat, copyBytes, equal } from './bytes';
import {
  checkSealKey,
  checkSignKey,
  deviceId,
  verifySignature,
} from './keys';
import type { DeviceList } from './list';
import { refused, ReadResult } from './refusal';
import type {
  DeviceId,
  Hash,
  SealKey,
  SignKey,
  UserId,
} from './types';

const VERSION = 1;
const SUITE = 1;
const HEAD = 82;
const SIGNATURE = 64;
const OVERHEAD = HEAD + 32 + 16 + SIGNATURE;

export interface NoteContext {
  readonly list: DeviceList;
  readonly user: UserId;
  readonly own: SignKey;
  readonly ownSeal: SealKey;
}

export interface NoteOuter {
  readonly user: UserId;
  readonly receiver: DeviceId;
  readonly signingDevice: DeviceId;
  readonly entry: Hash;
  readonly prefix: Uint8Array;
  readonly enc: Uint8Array;
  readonly ciphertext: Uint8Array;
}

export interface NotePrefixInput {
  readonly user: UserId;
  readonly receiver: DeviceId;
  readonly signingDevice: DeviceId;
  readonly entry: Hash;
}

export interface NoteAddEntry {
  readonly entry: Hash;
  readonly sign: SignKey;
  readonly seal: SealKey;
  readonly role: 'app' | 'recovery';
  readonly signer: SignKey;
}

/** Bytes 0 to 81 of a note, before the sealed content and the signature. */
export function encodeNotePrefix(input: NotePrefixInput): Uint8Array {
  return concat(
    new Uint8Array([VERSION]),
    input.user,
    input.receiver,
    input.signingDevice,
    input.entry,
    new Uint8Array([SUITE]),
  );
}

/** Steps 1 to 6 of the note reader. Never throws on bad bytes. */
export async function readNoteOuter(
  bytes: Uint8Array,
  context: NoteContext,
): Promise<ReadResult<NoteOuter>> {
  const data = copyBytes(bytes);

  // Step 1: version, size, suite.
  if (data.length === 0) return refused('damaged', 1, 'empty');
  if (data[0] !== VERSION) {
    return refused('tooNew', 1, `unknown version ${data[0]}`);
  }
  if (data.length < OVERHEAD || data.length > OVERHEAD + 60000) {
    return refused('damaged', 1, 'wrong size');
  }
  if (data[81] !== SUITE) {
    return refused('tooNew', 1, `unknown suite ${data[81]}`);
  }
  const array16 = (at: number): Uint8Array => data.subarray(at, at + 16);

  // Step 2: it is for this user and this device.
  const user = array16(1);
  if (!equal(user, context.user) || !equal(context.list.user, context.user)) {
    return refused('damaged', 2, 'for another user');
  }
  const ownDevice = await deviceId(context.own);
  const receiver = array16(17);
  if (!equal(receiver, ownDevice)) {
    return refused('damaged', 2, 'for another device');
  }

  // Step 3: the add entry is this device's own, on its own list.
  const entry = copyBytes(data.subarray(49, 81)) as Hash;
  const at = context.list.entries.findIndex((item) =>
    equal(item.hash, entry),
  );
  if (at < 0) return refused('damaged', 3, 'entry is not on the list');
  const raw = context.list.entries[at].bytes;
  if (raw[3] !== 2) return refused('damaged', 3, 'entry is not an add');
  const subjectSignRaw = raw.subarray(46, 78);
  const subjectSealRaw = raw.subarray(78, 110);
  if (
    !equal(subjectSignRaw, context.own) ||
    !equal(subjectSealRaw, context.ownSeal)
  ) {
    return refused('damaged', 3, 'not this device own add entry');
  }
  const signerCheck = checkSignKey(raw.subarray(110, 142));
  if (!signerCheck.ok) return refused('damaged', 4, 'bad signer key');
  const signer = signerCheck.key;

  // Step 4: written by the device that signed that entry.
  const signingDevice = array16(33);
  if (!equal(signingDevice, await deviceId(signer))) {
    return refused('damaged', 4, 'not the device that added this one');
  }

  // Step 5: the signature.
  const signed = data.subarray(0, data.length - SIGNATURE);
  const signature = data.subarray(data.length - SIGNATURE);
  const check = await verifySignature(signer, 'handover', signed, signature);
  if (!check.ok) {
    return refused('damaged', 5, `signature: ${check.reason}`);
  }

  // Step 6: `enc` passes the key rule; opening is step 7.
  const enc = copyBytes(data.subarray(82, 114));
  const encCheck = checkSealKey(enc);
  if (!encCheck.ok) {
    return refused('damaged', 6, `one-time key: ${encCheck.reason}`);
  }

  return {
    user: copyBytes(user) as UserId,
    receiver: copyBytes(receiver) as DeviceId,
    signingDevice: copyBytes(signingDevice) as DeviceId,
    entry,
    prefix: copyBytes(data.subarray(0, HEAD)),
    enc,
    ciphertext: copyBytes(data.subarray(HEAD + 32, data.length - SIGNATURE)),
  };
}

/** The add entry of `receiver` on `list`, with the key that signed it. */
export async function findNoteAddEntry(
  list: DeviceList,
  receiver: DeviceId,
): Promise<NoteAddEntry | null> {
  for (const entry of list.entries) {
    const raw = entry.bytes;
    if (raw[3] !== 2) continue;
    const sign = checkSignKey(raw.subarray(46, 78));
    if (!sign.ok) continue;
    if (!equal(await deviceId(sign.key), receiver)) continue;
    const seal = checkSealKey(raw.subarray(78, 110));
    if (!seal.ok) continue;
    const signer = checkSignKey(raw.subarray(110, 142));
    if (!signer.ok) continue;
    return {
      entry: copyBytes(entry.hash) as Hash,
      sign: sign.key,
      seal: seal.key,
      role: raw[4] === 2 ? 'recovery' : 'app',
      signer: signer.key,
    };
  }
  return null;
}

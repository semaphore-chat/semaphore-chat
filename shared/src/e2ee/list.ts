/**
 * Device lists: signed entries one after another, and how a
 * server's newest list compares with one an app accepted. Every check
 * that needs no signature runs before the signature of its entry.
 */
import {
  concat,
  copyBytes,
  equal,
  readU16BE,
  readU32BE,
  writeU32BE,
} from './bytes';
import {
  checkSealKey,
  checkSignKey,
  deviceId,
  hash,
  verifySignature,
} from './keys';
import type {
  DeviceId,
  Hash,
  SealKey,
  SignKey,
  UserId,
} from './types';

const VERSION = 1;
const SUITE_DEVICE = 1;
const MIN_ENTRY_BYTES = 208;
const MAX_ENTRY_BYTES = 2320;
const MAX_EXTENSION = 2048;
const MAX_ENTRIES = 1024;
const MAX_ACTIVE_APP_DEVICES = 10;
const MAX_ACTIVE_RECOVERY_KEYS = 1;
const ENTRY_FIELDS_LEN = 142;
const ADD_CONSENT_LEN = 64;
const SIGNATURE_LEN = 64;

const ZERO_HASH = new Uint8Array(32) as Hash;

/** One entry as stored in a read list. */
export interface ListEntry {
  readonly number: number;
  readonly bytes: Uint8Array;
  readonly hash: Hash;
  /** 1 first, 2 add, 3 remove, 4 new seal key. */
  readonly kind: number;
  /** The sign key of the device the entry is about. */
  readonly subject: SignKey;
}

/** An active device's keys and role. */
export interface ActiveDevice {
  readonly sign: SignKey;
  readonly seal: SealKey;
  readonly role: 'app' | 'recovery';
}

/** A head, 40 bytes on the wire: generation 4 || number 4 || entry hash 32. */
export interface Head {
  readonly generation: number;
  readonly number: number;
  readonly hash: Hash;
}

/** A checked device list; it exists only after every entry passed the reader. */
export interface DeviceList {
  readonly user: UserId;
  readonly bytes: Uint8Array;
  readonly entries: readonly ListEntry[];
  readonly identity: Hash;
  readonly generation: number;
  readonly head: Head;
  readonly active: readonly ActiveDevice[];
  hashAt(number: number): Hash | undefined;
  entry(number: number): Uint8Array | undefined;
}

/** Why a list was refused, with the reader step that refused it. */
export interface ListRefusal {
  readonly outcome: 'tooNew' | 'damaged';
  readonly step: number;
  readonly reason: string;
}

export type ListReadResult = DeviceList | ListRefusal;

/** How a server's newest list compares with one the app accepted. */
export type ListComparison =
  | { result: 'Same' }
  | { result: 'Longer' }
  | { result: 'Shorter'; missing: Uint8Array[] }
  | { result: 'Fork' }
  | { result: 'StartedOver' }
  | { result: 'Old' }
  | { result: 'DifferentUsers' };

interface InternalState {
  user: UserId;
  bytes: Uint8Array;
  entries: ListEntry[];
  identity: Hash;
  generation: number;
  active: ActiveDevice[];
  everSign: SignKey[];
  everSeal: SealKey[];
  everDevice: DeviceId[];
}

const states = new WeakMap<DeviceList, InternalState>();

function refusal(
  outcome: 'tooNew' | 'damaged',
  step: number,
  reason: string,
): ListRefusal {
  return { outcome, step, reason };
}

function headOf(state: InternalState): Head {
  const last = state.entries.length === 0 ? undefined : state.entries[state.entries.length - 1];
  return {
    generation: state.generation,
    number: state.entries.length,
    hash: last === undefined ? ZERO_HASH : last.hash,
  };
}

function makeList(state: InternalState): DeviceList {
  const head = headOf(state);
  const list: DeviceList = {
    user: state.user,
    bytes: state.bytes,
    entries: Object.freeze(state.entries.map((entry) => Object.freeze({ ...entry }))),
    identity: state.identity,
    generation: state.generation,
    head,
    active: Object.freeze(state.active.map((active) => Object.freeze({ ...active }))),
    hashAt(number: number): Hash | undefined {
      if (!Number.isInteger(number) || number < 1 || number > state.entries.length) {
        return undefined;
      }
      return state.entries[number - 1].hash;
    },
    entry(number: number): Uint8Array | undefined {
      if (!Number.isInteger(number) || number < 1 || number > state.entries.length) {
        return undefined;
      }
      return state.entries[number - 1].bytes;
    },
  };
  states.set(list, state);
  return list;
}

function cloneState(state: InternalState): InternalState {
  return {
    user: state.user,
    bytes: state.bytes,
    entries: state.entries.slice(),
    identity: state.identity,
    generation: state.generation,
    active: state.active.slice(),
    everSign: state.everSign.slice(),
    everSeal: state.everSeal.slice(),
    everDevice: state.everDevice.slice(),
  };
}

/** What a list was read into; only this module's readers make one. */
function stateOf(list: DeviceList): InternalState {
  const state = states.get(list);
  if (state === undefined) throw new TypeError('not a list this reader made');
  return state;
}

type PushResult = { ok: true; used: number } | ListRefusal;

async function pushOne(
  state: InternalState,
  data: Uint8Array,
  start: number,
): Promise<PushResult> {
  // Step 0: at most 1,024 entries, checked before the next entry is read.
  if (state.entries.length >= MAX_ENTRIES) {
    return refusal('damaged', 0, 'too many entries');
  }
  const remaining = data.length - start;
  // Step 1: version first with at least 3 bytes, then size, length, kind, role, suite.
  if (remaining < 3) return refusal('damaged', 1, 'too few bytes for an entry');
  const version = data[start + 2];
  if (version !== VERSION) {
    return refusal('tooNew', 1, `unknown version ${version}`);
  }
  if (remaining < MIN_ENTRY_BYTES) {
    return refusal('damaged', 1, 'fewer than 208 bytes left');
  }
  const length = readU16BE(data, start);
  if (length < MIN_ENTRY_BYTES || length > MAX_ENTRY_BYTES) {
    return refusal('damaged', 1, 'entry length is out of range');
  }
  if (length > remaining) {
    return refusal('damaged', 1, 'entry length is past what is left');
  }
  const raw = data.subarray(start, start + length);
  const kind = raw[3];
  if (kind < 1 || kind > 4) {
    return refusal('tooNew', 1, `unknown kind ${kind}`);
  }
  const role = raw[4];
  if (role !== 1 && role !== 2) {
    return refusal('damaged', 1, `unknown role ${role}`);
  }
  const suite = raw[5];
  if (suite !== SUITE_DEVICE) {
    return refusal('tooNew', 1, `unknown suite ${suite}`);
  }

  // Step 2: the length fits 142 + 64 for an add + 2 + extension + 64; extension at most 2,048.
  const base = ENTRY_FIELDS_LEN + (kind === 2 ? ADD_CONSENT_LEN : 0);
  const extensionLength = readU16BE(raw, base);
  if (extensionLength > MAX_EXTENSION) {
    return refusal('damaged', 2, 'extension is too long');
  }
  if (base + 2 + extensionLength + SIGNATURE_LEN !== length) {
    return refusal('damaged', 2, 'entry length does not fit its fields');
  }
  const generation = readU32BE(raw, 6);
  const number = readU32BE(raw, 10);
  const previous = raw.subarray(14, 46);
  const subjectSignBytes = raw.subarray(46, 78);
  const subjectSealBytes = raw.subarray(78, 110);
  const signerBytes = raw.subarray(110, 142);
  const consent = kind === 2 ? raw.subarray(142, 206) : null;
  const signature = raw.subarray(length - SIGNATURE_LEN, length);

  // Step 3: generation at least 1 and unchanged, number one more than before, previous hash.
  if (generation === 0) return refusal('damaged', 3, 'generation is zero');
  if (state.entries.length > 0 && generation !== state.generation) {
    return refusal('damaged', 3, 'generation changed');
  }
  const expectedNumber = state.entries.length + 1;
  if (number !== expectedNumber) {
    return refusal('damaged', 3, 'wrong entry number');
  }
  const expectedPrevious =
    state.entries.length === 0
      ? ZERO_HASH
      : state.entries[state.entries.length - 1].hash;
  if (!equal(previous, expectedPrevious)) {
    return refusal('damaged', 3, 'previous hash does not match');
  }

  // Step 4: kind 1 if and only if number 1.
  if ((number === 1) !== (kind === 1)) {
    return refusal('damaged', 4, 'first entry does not match number 1');
  }

  // Step 5: subject's and signer's keys pass their rules.
  const subjectSign = checkSignKey(subjectSignBytes);
  if (!subjectSign.ok) {
    return refusal('damaged', 5, `subject sign key: ${subjectSign.reason}`);
  }
  const subjectSeal = checkSealKey(subjectSealBytes);
  if (!subjectSeal.ok) {
    return refusal('damaged', 5, `subject seal key: ${subjectSeal.reason}`);
  }
  const signer = checkSignKey(signerBytes);
  if (!signer.ok) {
    return refusal('damaged', 5, `signer key: ${signer.reason}`);
  }

  // Step 6: the signer is active before this entry and allowed by the table.
  if (number === 1) {
    if (!equal(signer.key, subjectSign.key)) {
      return refusal('damaged', 6, 'first entry is not signed by its subject');
    }
    if (role !== 1) {
      return refusal('damaged', 6, 'first entry role is not app');
    }
  } else {
    const activeSigner = state.active.find((active) => equal(active.sign, signer.key));
    if (activeSigner === undefined) {
      return refusal('damaged', 6, 'signer is not active');
    }
    if (kind === 1 || kind === 4) {
      if (!equal(signer.key, subjectSign.key)) {
        return refusal('damaged', 6, 'entry is not signed by its subject');
      }
      if (role !== 1) {
        return refusal('damaged', 6, 'entry role is not app');
      }
      if (activeSigner !== undefined && activeSigner.role !== 'app') {
        return refusal('damaged', 6, 'entry signer is not an app device');
      }
    } else if (kind === 2) {
      if (role === 2 && (activeSigner === undefined || activeSigner.role !== 'app')) {
        return refusal('damaged', 6, 'recovery key cannot add another recovery key');
      }
    }
  }

  // Step 7: keys never used before, limits, active subject, new seal key.
  let cachedDeviceId: DeviceId | null = null;
  const subjectDeviceId = async (): Promise<DeviceId> => {
    if (cachedDeviceId === null) cachedDeviceId = await deviceId(subjectSign.key);
    return cachedDeviceId;
  };
  if (kind === 2) {
    const device = await subjectDeviceId();
    if (
      state.everSign.some((used) => equal(used, subjectSign.key)) ||
      state.everDevice.some((used) => equal(used, device))
    ) {
      return refusal('damaged', 7, 'subject sign key or device id used before');
    }
    if (state.everSeal.some((used) => equal(used, subjectSeal.key))) {
      return refusal('damaged', 7, 'seal key used before');
    }
    const activeApps =
      state.active.filter((active) => active.role === 'app').length + (role === 1 ? 1 : 0);
    if (activeApps > MAX_ACTIVE_APP_DEVICES) {
      return refusal('damaged', 7, 'too many active app devices');
    }
    const activeRecovery =
      state.active.filter((active) => active.role === 'recovery').length +
      (role === 2 ? 1 : 0);
    if (activeRecovery > MAX_ACTIVE_RECOVERY_KEYS) {
      return refusal('damaged', 7, 'too many active recovery keys');
    }
  } else if (kind === 3) {
    const active = state.active.find((entry) => equal(entry.sign, subjectSign.key));
    if (active === undefined) {
      return refusal('damaged', 7, 'subject is not active');
    }
    if (!equal(active.seal, subjectSeal.key)) {
      return refusal('damaged', 7, 'subject seal key differs');
    }
    if (active.role !== (role === 2 ? 'recovery' : 'app')) {
      return refusal('damaged', 7, 'subject role differs');
    }
  } else if (kind === 4) {
    if (!state.active.some((active) => equal(active.sign, subjectSign.key))) {
      return refusal('damaged', 7, 'subject is not active');
    }
    if (state.everSeal.some((used) => equal(used, subjectSeal.key))) {
      return refusal('damaged', 7, 'new seal key was used before');
    }
  }

  // Step 8: the signature; for an add also the consent against this list's identity.
  const signedBody = concat(state.user, raw.subarray(0, length - SIGNATURE_LEN));
  const signatureCheck = await verifySignature(
    signer.key,
    'list entry',
    signedBody,
    signature,
  );
  if (!signatureCheck.ok) {
    return refusal('damaged', 8, `entry signature: ${signatureCheck.reason}`);
  }
  if (kind === 2) {
    if (consent === null) {
      return refusal('damaged', 8, 'missing consent');
    }
    const consentBody = concat(
      state.user,
      state.identity,
      new Uint8Array([role, suite]),
      subjectSign.key,
      subjectSeal.key,
    );
    const consentCheck = await verifySignature(
      subjectSign.key,
      'join',
      consentBody,
      consent,
    );
    if (!consentCheck.ok) {
      return refusal('damaged', 8, `consent: ${consentCheck.reason}`);
    }
  }

  // Step 9: an add or new seal key only while there is room left to remove every active device.
  if (kind === 2 || kind === 4) {
    const activeAfter = state.active.length + (kind === 2 ? 1 : 0);
    if (MAX_ENTRIES - number < activeAfter) {
      return refusal('damaged', 9, 'no room left to remove every active device');
    }
  }

  // Commit the entry only after every step passed.
  const entryHash = await hash('list entry hash', raw);
  if (state.entries.length === 0) {
    state.identity = await hash('identity', concat(state.user, raw));
    state.generation = generation;
  }
  const device = await subjectDeviceId();
  if (!state.everSign.some((used) => equal(used, subjectSign.key))) {
    state.everSign.push(subjectSign.key);
  }
  if (!state.everSeal.some((used) => equal(used, subjectSeal.key))) {
    state.everSeal.push(subjectSeal.key);
  }
  if (!state.everDevice.some((used) => equal(used, device))) {
    state.everDevice.push(device);
  }
  if (kind === 1 || kind === 2) {
    state.active.push({
      sign: subjectSign.key,
      seal: subjectSeal.key,
      role: role === 2 ? 'recovery' : 'app',
    });
  } else if (kind === 3) {
    state.active = state.active.filter((active) => !equal(active.sign, subjectSign.key));
  } else if (kind === 4) {
    state.active = state.active.map((active) =>
      equal(active.sign, subjectSign.key)
        ? { ...active, seal: subjectSeal.key }
        : active,
    );
  }
  state.entries.push({
    number,
    bytes: raw.subarray(0, length),
    hash: entryHash,
    kind,
    subject: subjectSign.key,
  });
  return { ok: true, used: length };
}

/**
 * Read a whole list for `userId`; one bad entry refuses all of it. Never
 * throws on bad bytes; throws where WebCrypto is missing or fails.
 */
export async function readList(
  userId: UserId,
  bytes: Uint8Array,
): Promise<ListReadResult> {
  const data = copyBytes(bytes);
  if (data.length === 0) return refusal('damaged', 1, 'empty list');
  const state: InternalState = {
    user: copyBytes(userId) as UserId,
    bytes: data,
    entries: [],
    identity: ZERO_HASH,
    generation: 0,
    active: [],
    everSign: [],
    everSeal: [],
    everDevice: [],
  };
  let position = 0;
  while (position < data.length) {
    const pushed = await pushOne(state, data, position);
    if ('outcome' in pushed) return pushed;
    position += pushed.used;
  }
  return makeList(state);
}

/**
 * Continue an already read list with more entries, without checking the old
 * ones again. Returns a new list; the original is left untouched. Throws for
 * a list that `readList` or `continueList` did not make.
 */
export async function continueList(
  list: DeviceList,
  bytes: Uint8Array,
): Promise<ListReadResult> {
  const old = stateOf(list);
  const state = cloneState(old);
  const data = concat(old.bytes, copyBytes(bytes));
  state.bytes = data;
  let position = old.bytes.length;
  while (position < data.length) {
    const pushed = await pushOne(state, data, position);
    if ('outcome' in pushed) return pushed;
    position += pushed.used;
  }
  return makeList(state);
}

/** The 40 bytes of a head: generation 4 || number 4 || entry hash 32. */
export function headBytes(head: Head): Uint8Array {
  return concat(
    writeU32BE(head.generation),
    writeU32BE(head.number),
    head.hash,
  );
}

/** Read a 40-byte head; null for any other length. */
export function readHead(bytes: Uint8Array): Head | null {
  if (bytes.length !== 40) return null;
  return {
    generation: readU32BE(bytes, 0),
    number: readU32BE(bytes, 4),
    hash: copyBytes(bytes.subarray(8, 40)) as Hash,
  };
}

/**
 * The generation for a new first entry: max(highest known + 1, time in whole
 * seconds), or null at the top. Throws for numbers that aren't unsigned 32-bit.
 */
export function nextGeneration(highestKnown: number, now: number): number | null {
  for (const value of [highestKnown, now]) {
    if (!Number.isInteger(value) || value < 0 || value > 0xffffffff) {
      throw new RangeError('not an unsigned 32-bit number');
    }
  }
  if (highestKnown === 0xffffffff) return null;
  return Math.max(highestKnown + 1, now);
}

/**
 * Compare the newest accepted list (`known`) with a newer-looking server list
 * (`server`). Throws for a list this reader did not make.
 */
export function compareLists(known: DeviceList, server: DeviceList): ListComparison {
  stateOf(known);
  stateOf(server);
  if (!equal(known.user, server.user)) {
    return { result: 'DifferentUsers' };
  }
  if (server.generation > known.generation) {
    return { result: 'StartedOver' };
  }
  if (server.generation < known.generation) {
    return { result: 'Old' };
  }
  if (
    server.head.number === known.head.number &&
    equal(server.head.hash, known.head.hash)
  ) {
    return { result: 'Same' };
  }
  if (
    server.head.number > known.head.number &&
    equal(server.hashAt(known.head.number) ?? ZERO_HASH, known.head.hash)
  ) {
    return { result: 'Longer' };
  }
  if (
    known.head.number > server.head.number &&
    equal(known.hashAt(server.head.number) ?? ZERO_HASH, server.head.hash)
  ) {
    const missing: Uint8Array[] = [];
    for (let number = server.head.number + 1; number <= known.head.number; number++) {
      const bytes = known.entry(number);
      if (bytes !== undefined) missing.push(bytes.slice());
    }
    return { result: 'Shorter', missing };
  }
  return { result: 'Fork' };
}

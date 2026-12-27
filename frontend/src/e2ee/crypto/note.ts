/**
 * The handover note: sealing its body to the new device, and opening one.
 */
import { e2ee } from '@semaphore-chat/shared';
import { hpkeOpenSuite1, hpkeSealSuite1 } from './hpke';
import { signLabeled, type SealingDeviceKey, type SigningDeviceKey } from './keys';
import type { RandomSource } from './random';
import { refusedWrite, written, type ReadResult, type WriteResult } from './result';

export interface NoteContext {
  readonly list: e2ee.DeviceList;
  readonly user: e2ee.UserId;
  readonly own: e2ee.SignKey;
}

export interface OpenedNote {
  readonly handover: e2ee.Handover;
  readonly jsonLength: number;
}

/** The note's JSON, or null when a reader would refuse it. */
function readableHandover(handover: e2ee.Handover): Uint8Array | null {
  let json: Uint8Array;
  try {
    json = e2ee.encodeHandoverJson(handover);
  } catch (error) {
    // An id or hash of the wrong length.
    if (error instanceof TypeError) return null;
    throw error;
  }
  return e2ee.isRefusal(e2ee.decodeHandoverJson(json)) ? null : json;
}

/** Write the note to `receiver`, a device that `signer` added to `list`. */
export async function writeNote(
  signer: SigningDeviceKey,
  list: e2ee.DeviceList,
  receiver: e2ee.DeviceId,
  handover: e2ee.Handover,
  random?: RandomSource,
): Promise<WriteResult<Uint8Array>> {
  // Every input is copied or encoded before the first await.
  const user = e2ee.copyBytes(list.user) as e2ee.UserId;
  const wanted = e2ee.copyBytes(receiver) as e2ee.DeviceId;
  const signingDevice = e2ee.copyBytes(signer.deviceId) as e2ee.DeviceId;
  const signerPublic = e2ee.copyBytes(signer.public);
  const entries = list.entries.map((entry) => ({
    ...entry,
    bytes: e2ee.copyBytes(entry.bytes),
    hash: e2ee.copyBytes(entry.hash) as e2ee.Hash,
  }));
  const json = readableHandover(handover);
  const added = await e2ee.findNoteAddEntry({ ...list, entries }, wanted);
  if (added === null || !e2ee.equal(added.signer, signerPublic)) {
    return refusedWrite('NotAdded');
  }
  if (json === null) return refusedWrite('Limits');
  const prefix = e2ee.encodeNotePrefix({
    user,
    receiver: wanted,
    signingDevice,
    entry: added.entry,
  });
  const sealed = await hpkeSealSuite1(
    random,
    added.seal,
    e2ee.labelBytes('handover body'),
    prefix,
    json,
  );
  const body = e2ee.concat(prefix, sealed.enc, sealed.ciphertext);
  const signature = await signLabeled(signer, 'handover', body);
  return written(e2ee.concat(body, signature));
}

/** Read a note; the first good one wins and the caller ignores a later one. */
export async function openNote(
  bytes: Uint8Array,
  context: NoteContext,
  secret: SealingDeviceKey,
): Promise<ReadResult<OpenedNote>> {
  const outer = await e2ee.readNoteOuter(bytes, {
    list: context.list,
    user: context.user,
    own: context.own,
    ownSeal: secret.public,
  });
  if ('outcome' in outer) return outer;
  const content = await hpkeOpenSuite1(
    secret.key,
    secret.public,
    outer.enc,
    e2ee.labelBytes('handover body'),
    outer.prefix,
    outer.ciphertext,
  );
  if (content === null) return e2ee.refused('damaged', 7, 'does not open');
  const parsed = e2ee.decodeHandoverJson(content);
  if ('outcome' in parsed) return parsed;
  return { handover: parsed.handover, jsonLength: parsed.jsonLength };
}

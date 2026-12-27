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

/** Write the note to `receiver`, a device that `signer` added to `list`. */
export async function writeNote(
  signer: SigningDeviceKey,
  list: e2ee.DeviceList,
  receiver: e2ee.DeviceId,
  handover: e2ee.Handover,
  random?: RandomSource,
): Promise<WriteResult<Uint8Array>> {
  const added = await e2ee.findNoteAddEntry(list, receiver);
  if (added === null || !e2ee.equal(added.signer, signer.public)) {
    return refusedWrite('NotAdded');
  }
  const prefix = e2ee.encodeNotePrefix({
    user: list.user,
    receiver,
    signingDevice: signer.deviceId,
    entry: added.entry,
  });
  const json = e2ee.encodeHandoverJson(handover);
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

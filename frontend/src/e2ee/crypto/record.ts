/**
 * Writing on/off records: validation before signing, then the signed bytes.
 */
import { e2ee } from '@semaphore-chat/shared';
import { signLabeled, type SigningDeviceKey } from './keys';
import { refusedWrite, written, type WriteResult } from './result';

export type RecordChange =
  | { readonly kind: 'on'; readonly people: readonly [e2ee.UserId, e2ee.UserId] }
  | { readonly kind: 'off' };

/** Write the record after `previous`. */
export async function writeRecord(
  writer: SigningDeviceKey,
  user: e2ee.UserId,
  chat: e2ee.ChatId,
  previous: e2ee.Record | null,
  change: RecordChange,
  extension: Uint8Array,
): Promise<WriteResult<Uint8Array>> {
  let rawKind: number;
  let members: e2ee.UserId[];
  if (change.kind === 'on') {
    if (change.people.length !== 2) return refusedWrite('Members');
    const people = [...change.people].sort(e2ee.compareBytes);
    if (
      e2ee.equal(people[0], people[1]) ||
      !people.some((person) => e2ee.equal(person, user))
    ) {
      return refusedWrite('Members');
    }
    rawKind = 1;
    members = people;
  } else {
    rawKind = 2;
    members = [];
  }
  if (previous !== null && !e2ee.equal(previous.chat, chat)) {
    return refusedWrite('Chat');
  }
  const ext = e2ee.copyBytes(extension);
  if (ext.length > e2ee.MAX_EXTENSION) return refusedWrite('Extension');
  const following = e2ee.followingRecord(previous);
  if (following === null) return refusedWrite('RecordNumber');
  const body = e2ee.encodeRecordBody({
    kind: rawKind,
    chat,
    number: following.number,
    previousHash: following.hash,
    user,
    device: writer.deviceId,
    members,
    extension: ext,
  });
  const signature = await signLabeled(writer, 'chat change', body);
  return written(e2ee.concat(body, signature));
}

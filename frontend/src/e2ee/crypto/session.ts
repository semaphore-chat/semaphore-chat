/**
 * The proof a device signs with its own key to register in a session.
 */
import { e2ee } from '@semaphore-chat/shared';
import { signLabeled, type SigningDeviceKey } from './keys';
import { refusedWrite, written, type WriteResult } from './result';

/** Sign the proof; `Limits` when the session id is not a UUID in lower case. */
export async function signSession(
  writer: SigningDeviceKey,
  user: e2ee.UserId,
  sessionId: string,
  role: 1 | 2,
  sealKey: e2ee.SealKey,
): Promise<WriteResult<Uint8Array>> {
  const body = e2ee.sessionProofBody(user, sessionId, role, writer.public, sealKey);
  if (body === null) return refusedWrite('Limits');
  return written(await signLabeled(writer, 'session', body));
}

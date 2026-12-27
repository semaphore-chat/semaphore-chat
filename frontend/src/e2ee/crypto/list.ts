/**
 * List entries and the consent to join a list: the bytes a device signs.
 * Version 1 writers write an empty extension.
 */
import { e2ee } from '@semaphore-chat/shared';
import { signLabeled, type SigningDeviceKey } from './keys';

const KINDS = { first: 1, add: 2, remove: 3 } as const;
const SUITE = 1;

export interface EntrySubject {
  readonly sign: e2ee.SignKey;
  readonly seal: e2ee.SealKey;
  /** 1 app, 2 recovery key. */
  readonly role: 1 | 2;
}

export type EntryInput = {
  readonly user: e2ee.UserId;
  readonly generation: number;
  readonly number: number;
  /** The hash of the entry before; zeros for the first. */
  readonly previous: Uint8Array;
  readonly subject: EntrySubject;
} & ({ readonly kind: 'first' | 'remove' } | { readonly kind: 'add'; readonly consent: Uint8Array });

/** One signed list entry. */
export async function writeEntry(signer: SigningDeviceKey, input: EntryInput): Promise<Uint8Array> {
  const consent = input.kind === 'add' ? e2ee.copyBytes(input.consent) : new Uint8Array(0);
  const length = 142 + consent.length + 2 + 64;
  // Everything is copied before the first wait.
  const user = e2ee.copyBytes(input.user);
  const body = e2ee.concat(
    e2ee.writeU16BE(length),
    new Uint8Array([1, KINDS[input.kind], input.subject.role, SUITE]),
    e2ee.writeU32BE(input.generation),
    e2ee.writeU32BE(input.number),
    input.previous,
    input.subject.sign,
    input.subject.seal,
    signer.public,
    consent,
    e2ee.writeU16BE(0),
  );
  const signature = await signLabeled(signer, 'list entry', e2ee.concat(user, body));
  return e2ee.concat(body, signature);
}

/** The first entry of a list: the device starts it with itself. */
export function writeFirstEntry(
  device: SigningDeviceKey,
  user: e2ee.UserId,
  generation: number,
  seal: e2ee.SealKey,
): Promise<Uint8Array> {
  return writeEntry(device, {
    kind: 'first',
    user,
    generation,
    number: 1,
    previous: new Uint8Array(32),
    subject: { sign: device.public, seal, role: 1 },
  });
}

/** A device's consent to join the list of `user` with this identity. */
export async function signConsent(
  subject: SigningDeviceKey,
  user: e2ee.UserId,
  identity: e2ee.Hash,
  role: 1 | 2,
  seal: e2ee.SealKey,
): Promise<Uint8Array> {
  const body = e2ee.concat(user, identity, new Uint8Array([role, SUITE]), subject.public, seal);
  return signLabeled(subject, 'join', body);
}

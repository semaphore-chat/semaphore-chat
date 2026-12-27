import { createPrivateKey, createPublicKey, sign } from 'crypto';
import { e2ee } from '@semaphore-chat/shared';

/**
 * One fixed example of the proof a device signs to register in a session.
 * Every value is hex except the two UUIDs, so that another implementation can
 * copy it: Ed25519 gives the same signature for the same seed and bytes.
 */
const VECTOR = {
  seed: '000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f',
  userId: '11111111-1111-4111-8111-111111111111',
  sessionId: '22222222-2222-4222-8222-222222222222',
  role: 1 as const,
  signKey: '03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8',
  sealKey: '202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f',
  body: '1111111111114111811111111111111122222222222242228222222222222222010103a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f',
  signed:
    '73656d6170686f726520653265652076312073657373696f6e001111111111114111811111111111111122222222222242228222222222222222010103a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f',
  signature:
    '1ad7ab81a6b9ace6b3f90bf7b5a1e4d3ead22e7ee024e61a3022b904a93e0b52e07b01809818209705ffdcf2199e6177894382856113feab45eaeed69b04a20c',
};

/** The PKCS #8 bytes in front of an Ed25519 seed. */
const PKCS8_PREFIX = '302e020100300506032b657004220420';

function hex(text: string): Uint8Array {
  const bytes = e2ee.hexToBytes(text);
  if (bytes === null) throw new Error('bad hex');
  return bytes;
}

describe('session proof', () => {
  const privateKey = createPrivateKey({
    key: Buffer.from(PKCS8_PREFIX + VECTOR.seed, 'hex'),
    format: 'der',
    type: 'pkcs8',
  });
  const publicKey = createPublicKey(privateKey).export({
    format: 'der',
    type: 'spki',
  });
  const user = e2ee.userIdFromUuid(VECTOR.userId)!;
  const signCheck = e2ee.checkSignKey(hex(VECTOR.signKey));
  const sealCheck = e2ee.checkSealKey(hex(VECTOR.sealKey));
  if (!signCheck.ok || !sealCheck.ok) throw new Error('bad vector key');

  const body = () =>
    e2ee.sessionProofBody(
      user,
      VECTOR.sessionId,
      VECTOR.role,
      signCheck.key,
      sealCheck.key,
    )!;

  it('builds the bytes of the fixed example', () => {
    expect(publicKey.subarray(-32).toString('hex')).toBe(VECTOR.signKey);
    expect(e2ee.bytesToHex(body())).toBe(VECTOR.body);
    expect(body()).toHaveLength(98);
    expect(
      e2ee.bytesToHex(e2ee.concat(e2ee.labelBytes('session'), body())),
    ).toBe(VECTOR.signed);
  });

  it('signs and verifies to the fixed signature', async () => {
    const signature = sign(null, Buffer.from(hex(VECTOR.signed)), privateKey);
    expect(signature.toString('hex')).toBe(VECTOR.signature);
    await expect(
      e2ee.verifySignature(signCheck.key, 'session', body(), signature),
    ).resolves.toEqual({ ok: true });
    await expect(
      e2ee.verifySignature(signCheck.key, 'join', body(), signature),
    ).resolves.toMatchObject({ ok: false });
  });

  it('refuses a session id that is not a UUID', () => {
    expect(
      e2ee.sessionProofBody(user, 'session-1', 1, signCheck.key, sealCheck.key),
    ).toBeNull();
  });
});

import { e2ee } from '@semaphore-chat/shared';

describe('e2ee signature check', () => {
  // Passes every rule before WebCrypto's own check, and is no real signature.
  const key = new Uint8Array(32).fill(2);
  const signature = new Uint8Array(64).fill(2);
  const check = () =>
    e2ee.verifySignature(key, 'list entry', new Uint8Array(1), signature);

  afterEach(() => jest.restoreAllMocks());

  it('answers "verify" when the key cannot be used', async () => {
    jest
      .spyOn(globalThis.crypto.subtle, 'importKey')
      .mockRejectedValue(new DOMException('no point', 'DataError'));
    await expect(check()).resolves.toEqual({
      ok: false,
      check: 4,
      reason: 'verify',
    });
  });

  it('throws where the platform has no Ed25519', async () => {
    jest
      .spyOn(globalThis.crypto.subtle, 'importKey')
      .mockRejectedValue(new DOMException('no Ed25519', 'NotSupportedError'));
    await expect(check()).rejects.toThrow('no Ed25519');
  });
});

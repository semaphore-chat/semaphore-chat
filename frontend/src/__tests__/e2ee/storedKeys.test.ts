// @vitest-environment node
/**
 * The storable form of the device keys, under Node's WebCrypto. The real
 * IndexedDB and reload are in browser-tests/e2ee.spec.ts.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../e2ee/crypto';
import { hpkeOpenSuite1, hpkeSealSuite1 } from '../../e2ee/crypto/hpke';
import { signLabeled } from '../../e2ee/crypto/keys';

const FORMS = ['key', 'wrapped'] as const;

/** Whether what was sealed to `public` opens with `key`. */
async function opens(device: crypto.SealingDeviceKey): Promise<boolean> {
  const aad = new Uint8Array(1);
  const sealed = await hpkeSealSuite1(undefined, device.public, aad, aad, aad);
  const open = await hpkeOpenSuite1(
    device.key,
    device.public,
    sealed.enc,
    aad,
    aad,
    sealed.ciphertext,
  );
  return open !== null;
}

afterEach(() => vi.restoreAllMocks());

describe('stored device keys', () => {
  it.each(FORMS)('round-trips the %s form, non-extractable', async (form) => {
    const made = await crypto.generateDeviceKeys({ form });
    expect(made.stored.seal.form).toBe(form);
    expect(made.keys.seal.key.extractable).toBe(false);
    const copy = structuredClone(made.stored);
    const keys = await crypto.loadDeviceKeys(async () => copy);
    expect(keys).not.toBeNull();
    expect(keys!.sign.key.extractable).toBe(false);
    expect(keys!.seal.key.extractable).toBe(false);
    expect(await opens(keys!.seal)).toBe(true);
    const body = e2ee.encodeUtf8('stored');
    const signature = await signLabeled(keys!.sign, 'message', body);
    expect(
      (await e2ee.verifySignature(keys!.sign.public, 'message', body, signature)).ok,
    ).toBe(true);
  });

  it('picks the key form where the key can be cloned', async () => {
    const made = await crypto.generateDeviceKeys();
    expect(made.stored.seal.form).toBe('key');
  });

  it('picks the wrapped form where the engine cannot clone the key', async () => {
    vi.spyOn(globalThis, 'structuredClone').mockImplementation(() => {
      throw new TypeError('cannot clone');
    });
    const made = await crypto.generateDeviceKeys();
    expect(made.stored.seal.form).toBe('wrapped');
  });

  it.each(FORMS)(
    'never has private bytes in JavaScript without a seeded source (%s)',
    async (form) => {
      const subtle = globalThis.crypto.subtle;
      const imported = vi.spyOn(subtle, 'importKey');
      const exported = vi.spyOn(subtle, 'exportKey');
      await crypto.generateDeviceKeys({ form });
      // Only public keys are exported, and nothing private is imported.
      expect(exported.mock.calls.map((call) => call[0])).toEqual(
        exported.mock.calls.map(() => 'raw'),
      );
      expect(exported.mock.calls.map((call) => call[1].type)).toEqual(
        exported.mock.calls.map(() => 'public'),
      );
      expect(imported.mock.calls.filter((call) => call[0] !== 'raw')).toEqual([]);
    },
  );

  it('makes the same keys from a seeded source in both forms', async () => {
    const random = () => {
      let at = 0;
      return (out: Uint8Array) => out.fill(++at);
    };
    const one = await crypto.generateDeviceKeys({ form: 'key', random: random() });
    const two = await crypto.generateDeviceKeys({ form: 'wrapped', random: random() });
    expect(two.keys.sign.public).toEqual(one.keys.sign.public);
    expect(two.keys.seal.public).toEqual(one.keys.seal.public);
  });

  it('returns null when nothing is stored', async () => {
    expect(await crypto.loadDeviceKeys(async () => undefined)).toBeNull();
  });

  it('fails instead of hanging when the store never answers', async () => {
    await expect(
      crypto.loadDeviceKeys(() => new Promise(() => {}), 20),
    ).rejects.toThrow('timed out');
  });
});

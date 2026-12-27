/**
 * The one storable form of a device's private keys, for IndexedDB, and how to
 * make and load it.
 *
 * An engine that can clone an X25519 key stores the non-extractable CryptoKey
 * itself (form `key`). WebKit cannot: there the private key is stored wrapped by
 * a non-extractable AES-GCM key made for it and kept beside it (form
 * `wrapped`), and unwrapped as non-extractable on load. What the second form
 * means: script running in the page could read both and unwrap the private key
 * as extractable, and so copy it. In the first form it can only use the key.
 */
import { e2ee } from '@semaphore-chat/shared';
import {
  generateSealingDeviceKey,
  generateSigningDeviceKey,
  sealingKeyFromSecret,
  signingKeyFromSeed,
  type DeviceKeys,
  type SealingDeviceKey,
} from './keys';
import { drawBytes, type RandomSource } from './random';
import {
  generateWrappingKey,
  unwrapX25519Private,
  wrapPrivateKey,
  x25519KeyPairFromSecret,
} from './webcrypto';

export type SealKeyForm = 'key' | 'wrapped';

export type StoredSealKey =
  | {
      readonly form: 'key';
      readonly public: Uint8Array;
      readonly key: CryptoKey;
    }
  | {
      readonly form: 'wrapped';
      readonly public: Uint8Array;
      readonly wrapper: CryptoKey;
      readonly iv: Uint8Array;
      readonly wrapped: Uint8Array;
    };

/** Everything here survives a structured clone, so IndexedDB can hold it. */
export interface StoredDeviceKeys {
  readonly version: 1;
  readonly sign: { readonly key: CryptoKey; readonly public: Uint8Array };
  readonly seal: StoredSealKey;
}

export interface NewDeviceKeys {
  readonly keys: DeviceKeys;
  readonly stored: StoredDeviceKeys;
}

export interface DeviceKeyOptions {
  /** A seeded source, for tests. Without one the engine generates the keys. */
  readonly random?: RandomSource;
  /** Which form to store. Without one, what this engine needs. */
  readonly form?: SealKeyForm;
}

async function engineSealKeyForm(): Promise<SealKeyForm> {
  const probe = await generateSealingDeviceKey(false);
  try {
    structuredClone(probe.key);
    return 'key';
  } catch {
    return 'wrapped';
  }
}

/** A sealing key that may be extractable when it is about to be wrapped. */
async function newSealingKey(
  secret: Uint8Array | null,
  extractable: boolean,
): Promise<SealingDeviceKey> {
  if (secret === null) return generateSealingDeviceKey(extractable);
  if (!extractable) return sealingKeyFromSecret(secret);
  const pair = await x25519KeyPairFromSecret(secret, true);
  const checked = e2ee.checkSealKey(pair.publicKey);
  if (!checked.ok) throw new Error(`bad X25519 public key: ${checked.reason}`);
  return { key: pair.privateKey, public: checked.key };
}

/** Make a new device's keys, ready to use and to store. */
export async function generateDeviceKeys(
  options: DeviceKeyOptions = {},
): Promise<NewDeviceKeys> {
  const { random } = options;
  const seed = random === undefined ? null : drawBytes(random, 32);
  const secret = random === undefined ? null : drawBytes(random, 32);
  const form = options.form ?? (await engineSealKeyForm());
  const sign =
    seed === null ? await generateSigningDeviceKey() : await signingKeyFromSeed(seed);
  const made = await newSealingKey(secret, form === 'wrapped');

  let seal: SealingDeviceKey = made;
  let stored: StoredSealKey;
  if (form === 'key') {
    stored = { form, public: e2ee.copyBytes(made.public), key: made.key };
  } else {
    const wrapper = await generateWrappingKey();
    // The wrapping key is new and used once; its nonce is never from a seed.
    const iv = drawBytes(undefined, 12);
    const wrapped = await wrapPrivateKey(made.key, wrapper, iv);
    seal = {
      key: await unwrapX25519Private(wrapped, wrapper, iv),
      public: made.public,
    };
    stored = { form, public: e2ee.copyBytes(made.public), wrapper, iv, wrapped };
  }
  return {
    keys: { sign, seal },
    stored: {
      version: 1,
      sign: { key: sign.key, public: e2ee.copyBytes(sign.public) },
      seal: stored,
    },
  };
}

async function openStored(value: unknown): Promise<DeviceKeys | null> {
  if (value === undefined || value === null) return null;
  const stored = value as StoredDeviceKeys;
  if (stored.version !== 1) throw new Error('unknown stored device keys');
  const sign = e2ee.checkSignKey(stored.sign.public);
  const seal = e2ee.checkSealKey(stored.seal.public);
  if (!sign.ok || !seal.ok) throw new Error('bad stored device keys');
  let sealKey: CryptoKey;
  if (stored.seal.form === 'key') {
    sealKey = stored.seal.key;
  } else if (stored.seal.form === 'wrapped') {
    sealKey = await unwrapX25519Private(
      stored.seal.wrapped,
      stored.seal.wrapper,
      stored.seal.iv,
    );
  } else {
    throw new Error('unknown stored device keys');
  }
  if (stored.sign.key.extractable !== false || sealKey.extractable !== false) {
    throw new Error('stored device keys are extractable');
  }
  return {
    sign: {
      key: stored.sign.key,
      public: sign.key,
      deviceId: await e2ee.deviceId(sign.key),
    },
    seal: { key: sealKey, public: seal.key },
  };
}

/**
 * Load the keys that `read` returns, or null when it returns none. The whole
 * load has a time limit: a store that never answers becomes an error.
 */
export async function loadDeviceKeys(
  read: () => Promise<unknown>,
  timeoutMs = 10_000,
): Promise<DeviceKeys | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(
      () => reject(new Error('loading the device keys timed out')),
      timeoutMs,
    );
  });
  try {
    return await Promise.race([read().then(openStored), late]);
  } finally {
    clearTimeout(timer);
  }
}

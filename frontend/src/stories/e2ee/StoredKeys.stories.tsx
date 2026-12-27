import { useEffect, useState } from 'react';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../e2ee/crypto';
import { sendingKeyFromBytes, signLabeled } from '../../e2ee/crypto/keys';
import {
  hexBytes,
  headerVectors,
  readPlainHeader,
  loadLists,
} from '../../__tests__/e2ee/fixtures';
import { KitStage } from '../fixtures/kitStory';
import type { StoredKeysHarness } from './storedKeysHarness';
import { Text } from '../../kit';

function request<T>(made: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    made.onsuccess = () => resolve(made.result);
    made.onerror = () => reject(made.error);
  });
}

async function store(mode: IDBTransactionMode): Promise<IDBObjectStore> {
  const open = indexedDB.open('e2ee-stored-keys', 1);
  open.onupgradeneeded = () => open.result.createObjectStore('keys');
  const db = await request(open);
  return db.transaction('keys', mode).objectStore('keys');
}

const readStored = async () => request((await store('readonly')).get('device'));

/** Which export attempts of this key were not refused. */
async function exported(name: string, key: CryptoKey): Promise<string[]> {
  const out: string[] = [];
  const wrapper = await globalThis.crypto.subtle.generateKey(
    { name: 'AES-GCM', length: 256 },
    false,
    ['wrapKey'],
  );
  for (const format of ['raw', 'pkcs8', 'jwk'] as const) {
    try {
      await globalThis.crypto.subtle.exportKey(format, key);
      out.push(`${name} exportKey ${format}`);
    } catch {
      // refused
    }
    try {
      await globalThis.crypto.subtle.wrapKey(format, key, wrapper, {
        name: 'AES-GCM',
        iv: new Uint8Array(12),
      });
      out.push(`${name} wrapKey ${format}`);
    } catch {
      // refused
    }
  }
  return out;
}

async function plainHeader() {
  return (await readPlainHeader(await loadLists(headerVectors))).header;
}

const harness: StoredKeysHarness = {
  async canCloneSealKey() {
    const { keys } = await crypto.generateDeviceKeys({ form: 'key' });
    try {
      structuredClone(keys.seal.key);
      return true;
    } catch {
      return false;
    }
  },

  async make(form) {
    const made = await crypto.generateDeviceKeys(form === null ? {} : { form });
    const header = await plainHeader();
    const list = {
      user: header.members[0].user,
      active: [{ sign: made.keys.sign.public, seal: made.keys.seal.public }],
    } as unknown as e2ee.DeviceList;
    const key = await sendingKeyFromBytes(
      hexBytes(headerVectors.good[0].in.sending_key),
    );
    const sealed = await crypto.sealKey(header, key, list, made.keys.sign.deviceId);
    if (!sealed.ok) throw new Error(sealed.error);
    await request((await store('readwrite')).put(made.stored, 'device'));
    return { form: made.stored.seal.form, sealed: e2ee.bytesToHex(sealed.value) };
  },

  async use(sealed) {
    const keys = await crypto.loadDeviceKeys(readStored, 5_000);
    if (keys === null) throw new Error('nothing stored');
    const opened = await crypto.openSeal(
      hexBytes(sealed),
      await plainHeader(),
      keys.sign.deviceId,
      keys.seal,
    );
    const body = e2ee.encodeUtf8('after a reload');
    const signature = await signLabeled(keys.sign, 'message', body);
    const verified = await e2ee.verifySignature(
      keys.sign.public,
      'message',
      body,
      signature,
    );
    const stored = (await readStored()) as crypto.StoredDeviceKeys;
    const exports = [
      ...(await exported('sign', keys.sign.key)),
      ...(await exported('seal', keys.seal.key)),
      ...(stored.seal.form === 'wrapped'
        ? await exported('wrapper', stored.seal.wrapper)
        : []),
    ];
    return {
      opened:
        !e2ee.isRefusal(opened) &&
        e2ee.bytesToHex(opened.bytes) === headerVectors.good[0].in.sending_key,
      signed: verified.ok,
      exports,
    };
  },
};

/** Device keys in IndexedDB, for the browser test. */
export const StoredKeys = () => {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    window.storedKeys = harness;
    setReady(true);
    return () => {
      delete window.storedKeys;
    };
  }, []);
  return (
    <KitStage mode="dark">
      <Text variant="title" as="h1">
        E2EE stored device keys
      </Text>
      <Text as="div">{ready ? 'Ready for the browser test.' : 'Starting...'}</Text>
    </KitStage>
  );
};

// @vitest-environment node
/**
 * Writers: nothing unreadable is written, no nonce is used twice, the caller's
 * arrays are copied before the first await, and a sending key has the id of
 * its bytes.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../e2ee/crypto';
import { sendingKeyFromBytes } from '../../e2ee/crypto/keys';
import {
  deviceOf,
  headerVectors,
  hexBytes,
  loadLists,
  messageIdOf,
  noteVectors,
  plainInput,
  readPlainHeader,
  userIdOf,
} from './fixtures';

afterEach(() => vi.restoreAllMocks());

const FILE_ID = '5e551000-0000-4000-8000-000000000001';
const KEY32 = e2ee.bytesToBase64Url(new Uint8Array(32));
const HALF_EMOJI = '\ud83d';

const goodFile = {
  id: FILE_ID,
  key: KEY32,
  hash: KEY32,
  name: 'a.png',
  mime: 'image/png',
  size: 5,
};

const spans = [{ type: 'PLAINTEXT', text: 'x' }];
const withFile = (change: object): e2ee.MessageContent => ({
  kind: 'message',
  body: { spans, files: [{ ...goodFile, ...change }] },
});

const UNREADABLE: Array<[string, e2ee.MessageContent]> = [
  ['half an emoji in text', { kind: 'message', body: { spans: [{ type: 'PLAINTEXT', text: HALF_EMOJI }] } }],
  ['half an emoji in a file name', withFile({ name: HALF_EMOJI })],
  ['half an emoji in a reaction', { kind: 'reactions', emoji: [HALF_EMOJI] }],
  ['a width that is not whole', withFile({ width: 1920.5 })],
  ['a file id in upper case', withFile({ id: FILE_ID.replace('e', 'E') })],
  ['a padded key', withFile({ key: `${KEY32}=` })],
  ['a hash of 31 bytes', withFile({ hash: e2ee.bytesToBase64Url(new Uint8Array(31)) })],
  ['a reply to a temporary id', { kind: 'message', body: { spans, replyTo: 'tmp-1' } }],
];

/** A source that gives the same bytes every run. */
function counting(): crypto.RandomSource {
  let at = 0;
  return (out) => {
    for (let i = 0; i < out.length; i++) out[i] = (at += 7) & 0xff;
  };
}

function expectWrite<T>(result: crypto.WriteResult<T>): T {
  if (!result.ok) throw new Error(`writer refused: ${result.error}`);
  return result.value;
}

async function sealInputs() {
  const { header, good } = await readPlainHeader(await loadLists(headerVectors));
  const writer = await crypto.signingKeyFromSeed(hexBytes(good.in.writer));
  const key = await sendingKeyFromBytes(hexBytes(good.in.sending_key));
  return { header, good, writer, key };
}

async function noteInputs() {
  const lists = await loadLists(noteVectors);
  const good = noteVectors.good.find((one) => one.in !== undefined)!;
  const input = good.in!;
  const writer = await crypto.signingKeyFromSeed(hexBytes(input.writer));
  return { writer, list: lists[input.list], receiver: deviceOf(input.receiver) };
}

const handover = (): e2ee.Handover => ({
  chats: [
    {
      chat: new Uint8Array(16).fill(1) as e2ee.ChatId,
      number: 1,
      hash: new Uint8Array(32).fill(2) as e2ee.Hash,
    },
  ],
  people: [],
  leftOut: 0,
});

describe('writers refuse what their reader refuses', () => {
  it.each(UNREADABLE)('a message with %s', async (_name, content) => {
    const { header, writer, key } = await sealInputs();
    expect(
      await crypto.sealMessage(writer, header, key, messageIdOf('4d'.repeat(8) + '8d'.repeat(8)), 0, content),
    ).toEqual({ ok: false, error: 'Limits' });
  });

  it.each<[string, (note: e2ee.Handover) => object]>([
    ['a number that is not whole', (n) => ({ ...n, chats: [{ ...n.chats[0], number: 1.5 }] })],
    ['a hash of 31 bytes', (n) => ({ ...n, chats: [{ ...n.chats[0], hash: new Uint8Array(31) }] })],
  ])('a handover note with %s', async (_name, change) => {
    const { writer, list, receiver } = await noteInputs();
    const made = await crypto.writeNote(writer, list, receiver, change(handover()) as e2ee.Handover);
    expect(made).toEqual({ ok: false, error: 'Limits' });
  });
});

describe('one nonce, one use', () => {
  const chunk = () => new Uint8Array(crypto.CHUNK_LEN);

  /** The nonces that reach the engine. */
  function nonces() {
    const spy = vi.spyOn(globalThis.crypto.subtle, 'encrypt');
    return () =>
      spy.mock.calls.map((call) =>
        e2ee.bytesToHex((call[0] as AesGcmParams).iv as Uint8Array),
      );
  }

  it('refuses a second chunk while one is being encrypted', async () => {
    const encryptor = await crypto.createFileEncryptor();
    const seen = nonces();
    const results = await Promise.all([encryptor.chunk(chunk()), encryptor.chunk(chunk())]);
    expect(results.map((one) => one.ok)).toEqual([true, false]);
    expect(new Set(seen()).size).toBe(seen().length);
    expect(seen()).toHaveLength(1);
  });

  it('refuses a second last chunk while one is being encrypted', async () => {
    const encryptor = await crypto.createFileEncryptor();
    const seen = nonces();
    const one = new Uint8Array(1);
    const results = await Promise.all([encryptor.last(one), encryptor.last(one)]);
    expect(results.map((made) => made.ok)).toEqual([true, false]);
    expect(seen()).toHaveLength(1);
  });

  it('is unusable after a failed encryption', async () => {
    const encryptor = await crypto.createFileEncryptor();
    vi.spyOn(globalThis.crypto.subtle, 'encrypt').mockRejectedValueOnce(new Error('engine'));
    await expect(encryptor.chunk(chunk())).rejects.toThrow('engine');
    expect((await encryptor.chunk(chunk())).ok).toBe(false);
    expect((await encryptor.last(new Uint8Array(1))).ok).toBe(false);
  });

  it('encrypts a blob once', async () => {
    const made = expectWrite(await crypto.encryptBlob(new Blob([new Uint8Array(crypto.CHUNK_LEN + 1)])));
    const seen = nonces();
    const first = made.chunks();
    expect(() => made.chunks()).toThrow('already called');
    await first.next();
    await first.next();
    expect(new Set(seen()).size).toBe(seen().length);
  });

  it('opens one chunk at a time, and stays failed', async () => {
    const content = new Uint8Array(crypto.CHUNK_LEN + 1);
    const file = expectWrite(await crypto.encryptFile(content));
    const reader = async () => {
      const made = await crypto.createFileDecryptor(
        file.key,
        file.hash,
        file.stored.subarray(0, 16),
        content.length,
        file.stored.length,
      );
      if (e2ee.isRefusal(made)) throw new Error(made.reason);
      return made;
    };
    const first = file.stored.subarray(16, 16 + crypto.CHUNK_LEN + 16);
    const busy = await reader();
    const running = busy.open(first);
    await expect(busy.open(first)).rejects.toThrow('still being opened');
    await expect(busy.finish()).rejects.toThrow('still being opened');
    expect(e2ee.isRefusal(await running)).toBe(false);

    const broken = await reader();
    const flipped = e2ee.copyBytes(first);
    flipped[0] ^= 1;
    expect(e2ee.isRefusal(await broken.open(flipped))).toBe(true);
    expect(e2ee.isRefusal(await broken.open(first))).toBe(true);
  });
});

describe('writers copy their inputs before the first await', () => {
  it('createHeader', async () => {
    const { good, writer } = await sealInputs();
    const make = (change: boolean) => {
      const input = plainInput(good);
      const made = crypto.createHeader(writer, input, counting());
      if (change) {
        for (const bytes of [input.chat, input.user, input.record.hash, input.extension]) bytes.fill(9);
        for (const member of input.members) {
          member.user.fill(9);
          member.head.hash.fill(9);
        }
        input.record.number = 99;
      }
      return made;
    };
    const plain = expectWrite(await make(false));
    const changed = expectWrite(await make(true));
    expect(changed.header).toEqual(plain.header);
  });

  it('sealKey', async () => {
    const { header, key, writer } = await sealInputs();
    const seal = await crypto.sealingKeyFromSecret(new Uint8Array(32).fill(5));
    const make = (change: boolean) => {
      const list = {
        user: header.members[0].user,
        active: [{ sign: e2ee.copyBytes(writer.public), seal: e2ee.copyBytes(seal.public) }],
      } as unknown as e2ee.DeviceList;
      const device = e2ee.copyBytes(writer.deviceId) as e2ee.DeviceId;
      const own = { ...header, keyRef: e2ee.copyBytes(header.keyRef) as e2ee.Hash };
      const made = crypto.sealKey(own, key, list, device, counting());
      if (change) {
        device.fill(9);
        own.keyRef.fill(9);
        list.active[0].seal.fill(9);
        key.bytes.fill(0);
      }
      return made;
    };
    const plain = expectWrite(await make(false));
    expect(expectWrite(await make(true))).toEqual(plain);
    const opened = await crypto.openSeal(plain, header, writer.deviceId, seal);
    expect(!e2ee.isRefusal(opened) && opened.bytes).toEqual(key.bytes);
  });

  it('writeNote', async () => {
    const { writer, list, receiver } = await noteInputs();
    const make = (change: boolean) => {
      const own = e2ee.copyBytes(receiver) as e2ee.DeviceId;
      const given = handover() as { chats: e2ee.NoteChat[]; people: e2ee.NotePerson[]; leftOut: number };
      const user = e2ee.copyBytes(list.user) as e2ee.UserId;
      const made = crypto.writeNote(writer, { ...list, user }, own, given, counting());
      if (change) {
        own.fill(9);
        user.fill(9);
        given.chats.length = 0;
      }
      return made;
    };
    const plain = expectWrite(await make(false));
    expect(expectWrite(await make(true))).toEqual(plain);
  });

  it('deviceKeysFromSecrets and the recovery derivations', async () => {
    const secret = new Uint8Array(32).fill(3);
    const expected = await crypto.sealingKeyFromSecret(secret);
    const made = crypto.deviceKeysFromSecrets(new Uint8Array(32).fill(4), secret);
    secret.fill(9);
    expect((await made).seal.public).toEqual(expected.public);

    const user = userIdOf('aa'.repeat(16));
    for (const derive of [crypto.recoverySignSeed, crypto.recoverySealSecret]) {
      const r = new Uint8Array(16).fill(6) as e2ee.RecoveryKey;
      const plain = await derive(r, user);
      const late = derive(r, user);
      r.fill(9);
      expect(await late).toEqual(plain);
    }
  });
});

describe('a sending key has the id of its bytes', () => {
  it('cannot be changed through what it hands out', async () => {
    const stored = new Uint8Array(32).fill(7);
    const key = await crypto.loadSendingKey(stored);
    expect(key.keyId).toEqual(await e2ee.keyId(stored));
    stored.fill(1);
    key.bytes.fill(2);
    expect(await e2ee.keyId(key.bytes)).toEqual(key.keyId);
  });

  it('leaves the internal functions out of the app surface', () => {
    expect(Object.keys(crypto)).not.toContain('signLabeled');
    expect(Object.keys(crypto)).not.toContain('sendingKeyFromBytes');
  });
});

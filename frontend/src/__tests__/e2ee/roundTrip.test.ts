// @vitest-environment node
/**
 * Round trips through the writers and readers, plus the JSON rules that
 * vectors alone do not isolate.
 */
import { describe, expect, it } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../e2ee/crypto';
import { sendingKeyFromBytes, signLabeled } from '../../e2ee/crypto/keys';
import {
  chatIdOf,
  deviceOf,
  hashOf,
  headerVectors,
  hexBytes,
  loadLists,
  messageIdOf,
  noteVectors,
  plainInput,
  readPlainHeader,
  userIdOf,
} from './fixtures';

function expectWrite<T>(result: crypto.WriteResult<T>): T {
  if (!result.ok) throw new Error(`writer refused: ${result.error}`);
  return result.value;
}

function expectGood<T>(result: e2ee.ReadResult<T>): T {
  if (e2ee.isRefusal(result)) throw new Error(`reader refused: ${result.reason}`);
  return result;
}

function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  return e2ee.bytesToHex(a) === e2ee.bytesToHex(b);
}

async function drainChunks(
  iterator: AsyncGenerator<Uint8Array, e2ee.Hash, unknown>,
): Promise<{ chunks: Uint8Array[]; hash: e2ee.Hash }> {
  const chunks: Uint8Array[] = [];
  for (;;) {
    const step = await iterator.next();
    if (step.done) return { chunks, hash: step.value };
    chunks.push(step.value);
  }
}

describe('e2ee format round trips', () => {
  it('generates non-extractable device keys', async () => {
    const keys = (await crypto.generateDeviceKeys()).keys;
    expect(keys.sign.key.extractable).toBe(false);
    expect(keys.seal.key.extractable).toBe(false);
    expect(e2ee.checkSignKey(keys.sign.public).ok).toBe(true);
    expect(e2ee.checkSealKey(keys.seal.public).ok).toBe(true);
    const expectedDevice = await e2ee.deviceId(keys.sign.public);
    expect(sameBytes(keys.sign.deviceId, expectedDevice)).toBe(true);
    const body = e2ee.encodeUtf8('round trip');
    const signature = await signLabeled(keys.sign, 'message', body);
    const verified = await e2ee.verifySignature(
      keys.sign.public,
      'message',
      body,
      signature,
    );
    expect(verified.ok).toBe(true);
  });

  it('round-trips a header and reads what it says', async () => {
    const lists = await loadLists(headerVectors);
    const good = headerVectors.good[0];
    const writer = await crypto.signingKeyFromSeed(hexBytes(good.in.writer));
    const made = expectWrite(
      await crypto.createHeader(writer, plainInput(good)),
    );
    const context: e2ee.HeaderContext = {
      keyRef: await e2ee.keyRef(made.header),
      chat: chatIdOf(good.context.chat),
      people: [
        userIdOf(good.context.people[0]),
        userIdOf(good.context.people[1]),
      ],
      me: userIdOf(good.context.me),
      lists: good.context.lists.map((name) => lists[name]),
    };
    const read = expectGood(await e2ee.readHeader(made.header, context));
    expect(sameBytes(read.keyRef, await e2ee.keyRef(made.header))).toBe(true);
    expect(sameBytes(read.keyId, made.key.keyId)).toBe(true);
    expect(e2ee.bytesToHex(read.chat)).toBe(good.context.chat);
    expect(e2ee.bytesToHex(read.user)).toBe(good.in.user);
    expect(sameBytes(read.device, writer.deviceId)).toBe(true);
    expect(read.members.map((m) => e2ee.bytesToHex(m.user))).toEqual(
      good.in.members.map((m) => m.user),
    );
    expect(e2ee.bytesToHex(read.record.hash)).toBe(good.in.record.hash);
    expect(read.record.number).toBe(good.in.record.number);
  });

  it('round-trips an on and an off record', async () => {
    const lists = await loadLists(headerVectors);
    const anna = await crypto.signingKeyFromSeed(hexBytes('11'.repeat(32)));
    const bob = await crypto.signingKeyFromSeed(hexBytes('21'.repeat(32)));
    const annaId = userIdOf('a1'.repeat(16));
    const bobId = userIdOf('b2'.repeat(16));
    const chat = chatIdOf('c4'.repeat(16));
    const allLists = [lists.anna, lists.anna_old, lists.bob];
    const on = expectWrite(
      await crypto.writeRecord(
        anna,
        annaId,
        chat,
        null,
        { kind: 'on', people: [annaId, bobId] },
        new Uint8Array(0),
      ),
    );
    const onRead = expectGood(
      await e2ee.readRecord(on, {
        chat,
        people: [annaId, bobId],
        previous: null,
        lists: allLists,
      }),
    );
    expect(onRead.kind).toBe('on');
    expect(sameBytes(onRead.hash, await e2ee.hash('record hash', on))).toBe(true);
    expect(await e2ee.recordSwitch(onRead, lists.anna)).toBe('on');
    const off = expectWrite(
      await crypto.writeRecord(
        bob,
        bobId,
        chat,
        onRead,
        { kind: 'off' },
        new Uint8Array(0),
      ),
    );
    const offRead = expectGood(
      await e2ee.readRecord(off, {
        chat,
        people: [annaId, bobId],
        previous: onRead,
        lists: allLists,
      }),
    );
    expect(offRead.kind).toBe('off');
    expect(offRead.number).toBe(2);
    expect(await e2ee.recordSwitch(offRead, lists.bob)).toBe('off');
  });

  it('round-trips sealing a sending key to a device', async () => {
    const lists = await loadLists(headerVectors);
    const { header, good } = await readPlainHeader(lists);
    const key = await sendingKeyFromBytes(hexBytes(good.in.sending_key));
    const bobDevice = deviceOf('c979020c132eead96f0feb0bcc99b226');
    const bobSecret = await crypto.sealingKeyFromSecret(hexBytes('71'.repeat(32)));
    const sealed = expectWrite(
      await crypto.sealKey(header, key, lists.bob, bobDevice),
    );
    const opened = expectGood(
      await crypto.openSeal(sealed, header, bobDevice, bobSecret),
    );
    expect(sameBytes(opened.bytes, key.bytes)).toBe(true);
    expect(sameBytes(opened.keyId, key.keyId)).toBe(true);
    expect(await crypto.openSeal(sealed, header, bobDevice, await crypto.sealingKeyFromSecret(hexBytes('72'.repeat(32))))).toMatchObject({
      outcome: 'damaged',
      step: 3,
    });
  });

  it('round-trips a message, edit and reactions', async () => {
    const lists = await loadLists(headerVectors);
    const { header, good } = await readPlainHeader(lists);
    const key = await sendingKeyFromBytes(hexBytes(good.in.sending_key));
    const writer = await crypto.signingKeyFromSeed(hexBytes(good.in.writer));
    const content: e2ee.MessageContent = {
      kind: 'message',
      body: {
        spans: [
          { type: 'PLAINTEXT', text: 'hello 👍', bold: true },
          { type: 'USER_MENTION', text: '@bob', userId: 'u1' },
        ],
        replyTo: '0f1e2d3c-4b5a-4978-8796-a5b4c3d2e1f1',
        files: [
          {
            id: '11111111-2222-4333-8444-555555555555',
            key: e2ee.bytesToBase64Url(new Uint8Array(32).fill(0x66)),
            hash: e2ee.bytesToBase64Url(new Uint8Array(32).fill(0x68)),
            name: 'a.png',
            mime: 'image/png',
            size: 3,
            width: 4,
            thumb: {
              id: '22222222-2222-4333-8444-555555555555',
              key: e2ee.bytesToBase64Url(new Uint8Array(32).fill(0x67)),
              hash: e2ee.bytesToBase64Url(new Uint8Array(32).fill(0x69)),
              size: 2,
            },
          },
        ],
      },
    };
    const messageId = messageIdOf('0f1e2d3c4b5a49788796a5b4c3d2e1f0');
    const expected: e2ee.Expected = {
      kind: 'message',
      chat: header.chat,
      message: messageId,
      revision: 0,
      rowAuthor: header.user,
      shownAuthor: null,
    };
    const sealed = expectWrite(
      await crypto.sealMessage(writer, header, key, messageId, 0, content),
    );
    const opened = expectGood(
      await crypto.openMessage(sealed, expected, header, key),
    );
    expect(opened.content).toEqual(content);
    expect(sameBytes(opened.author, header.user)).toBe(true);
    expect(sameBytes(opened.device, header.device)).toBe(true);

    const edit = expectWrite(
      await crypto.sealMessage(writer, header, key, messageId, 1, content),
    );
    expect(e2ee.bytesToHex(edit.subarray(67, 71))).toBe('00000001');
    expect(
      await crypto.openMessage(edit, { ...expected, revision: 0 }, header, key),
    ).toMatchObject({ outcome: 'damaged', step: 2 });
    const editOpened = expectGood(
      await crypto.openMessage(edit, { ...expected, revision: 1 }, header, key),
    );
    expect(editOpened.content).toEqual(content);

    const reactions: e2ee.MessageContent = { kind: 'reactions', emoji: ['👍', '🎉'] };
    const reactionBytes = expectWrite(
      await crypto.sealMessage(writer, header, key, messageId, 0, reactions),
    );
    const reactionOpened = expectGood(
      await crypto.openMessage(
        reactionBytes,
        { ...expected, kind: 'reactions' },
        header,
        key,
      ),
    );
    expect(reactionOpened.content).toEqual(reactions);
  });

  it('round-trips a handover note', async () => {
    const lists = await loadLists(noteVectors);
    const good = noteVectors.good[0];
    if (good.in === undefined) throw new Error('note case has no input');
    const writer = await crypto.signingKeyFromSeed(hexBytes(good.in.writer));
    const receiver = deviceOf(good.in.receiver);
    const handover: e2ee.Handover = {
      chats: [
        {
          chat: chatIdOf('00000001000000010000000100000001'),
          number: 2,
          hash: hashOf('33'.repeat(32)),
        },
      ],
      people: [
        {
          user: userIdOf('a1'.repeat(16)),
          lists: [
            {
              generation: 1000,
              identity: hashOf('44'.repeat(32)),
              number: 1,
              hash: hashOf('55'.repeat(32)),
            },
          ],
        },
      ],
    };
    const bytes = expectWrite(
      await crypto.writeNote(writer, lists.anna, receiver, handover),
    );
    const own = e2ee.checkSignKey(hexBytes(good.context.own));
    if (!own.ok) throw new Error('bad own key');
    const secret = await crypto.sealingKeyFromSecret(hexBytes(good.context.secret));
    const opened = expectGood(
      await crypto.openNote(
        bytes,
        { list: lists.anna, user: userIdOf(good.context.user), own: own.key },
        secret,
      ),
    );
    expect(opened.handover).toEqual(handover);
  });

  it('round-trips files whole, chunk by chunk and from a Blob', async () => {
    const size = crypto.CHUNK_LEN + 137;
    const plain = new Uint8Array(size);
    for (let i = 0; i < size; i++) plain[i] = i % 251;
    const whole = expectWrite(await crypto.encryptFile(plain));
    expect(whole.stored.length).toBe(crypto.fileLen(size));
    const decrypted = expectGood(
      await crypto.decryptFile(whole.key, whole.hash, size, whole.stored),
    );
    expect(sameBytes(decrypted, plain)).toBe(true);

    const encryptor = await crypto.createFileEncryptor();
    const first = expectWrite(
      await encryptor.chunk(plain.subarray(0, crypto.CHUNK_LEN)),
    );
    const last = expectWrite(
      await encryptor.last(plain.subarray(crypto.CHUNK_LEN)),
    );
    const stored = e2ee.concat(encryptor.salt, first, last.ciphertext);
    const reader = expectGood(
      await crypto.createFileDecryptor(
        encryptor.key,
        last.hash,
        encryptor.salt,
        size,
        stored.length,
      ),
    );
    expect(reader.nextLength()).toBe(crypto.CHUNK_LEN + 16);
    const firstPlain = expectGood(await reader.open(first));
    expect(sameBytes(firstPlain, plain.subarray(0, crypto.CHUNK_LEN))).toBe(true);
    expect(reader.nextLength()).toBe(137 + 16);
    const lastPlain = expectGood(await reader.open(last.ciphertext));
    expect(sameBytes(lastPlain, plain.subarray(crypto.CHUNK_LEN))).toBe(true);
    expect(reader.nextLength()).toBeNull();
    expect(await reader.finish()).toEqual({ ok: true });

    const blob = new Blob([plain]);
    const encryptedBlob = expectWrite(await crypto.encryptBlob(blob));
    const drained = await drainChunks(encryptedBlob.chunks());
    const fromBlob = e2ee.concat(encryptedBlob.salt, ...drained.chunks);
    expect(fromBlob.length).toBe(crypto.fileLen(size));
    const blobDecrypted = expectGood(
      await crypto.decryptFile(encryptedBlob.key, drained.hash, size, fromBlob),
    );
    expect(sameBytes(blobDecrypted, plain)).toBe(true);
  });

  it('round-trips a scan note and a recovery key', async () => {
    const keys = (await crypto.generateDeviceKeys()).keys;
    const note: e2ee.DeviceNote = {
      sign: keys.sign.public,
      seal: keys.seal.public,
    };
    const readNote = expectGood(e2ee.readDeviceNote(e2ee.deviceNoteBytes(note)));
    expect(readNote).toEqual(note);
    const readText = expectGood(e2ee.readDeviceNoteText(e2ee.deviceNoteText(note)));
    expect(readText).toEqual(note);
    const made = await crypto.createRecoveryKey();
    const key = expectGood(await e2ee.readRecoveryKey(made.text));
    expect(sameBytes(key, made.key)).toBe(true);
    expect(await e2ee.showRecoveryKey(key)).toBe(made.text);
    const user = userIdOf('a1'.repeat(16));
    const signing = await crypto.recoverySigningKey(key, user);
    const sealing = await crypto.recoverySealingKey(key, user);
    expect(signing.key.extractable).toBe(false);
    expect(sealing.key.extractable).toBe(false);
  });

  it('refuses a replaced field with bad JSON and keeps __proto__ harmless', async () => {
    const good = e2ee.encodeUtf8(
      '{"v":1,"spans":[{"type":"PLAINTEXT","text":"x"}],"__proto__":{"polluted":true}}',
    );
    const content = e2ee.decodeMessageJson('message', good);
    if (e2ee.isRefusal(content)) throw new Error(content.reason);
    expect(content.kind).toBe('message');
    expect(
      Object.getOwnPropertyDescriptor(Object.prototype, 'polluted'),
    ).toBeUndefined();
    const replaced = e2ee.encodeUtf8(
      '{"v":1,"spans":[{"type":"PLAINTEXT","text":"x"}],"later":1e999,"later":1}',
    );
    expect(e2ee.decodeMessageJson('message', replaced)).toMatchObject({
      outcome: 'damaged',
      step: 6,
    });
    const lone = e2ee.encodeUtf8(
      '{"v":1,"spans":[{"type":"PLAINTEXT","text":"x"}],"later":"\\ud800","later":null}',
    );
    expect(e2ee.decodeMessageJson('message', lone)).toMatchObject({
      outcome: 'damaged',
      step: 6,
    });
  });
});

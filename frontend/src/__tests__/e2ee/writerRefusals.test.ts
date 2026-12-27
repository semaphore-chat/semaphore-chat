// @vitest-environment node
/**
 * One test per writer refusal, matching what the Rust writers refuse.
 */
import { describe, expect, it } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../e2ee/crypto';
import { sendingKeyFromBytes } from '../../e2ee/crypto/keys';
import {
  chatIdOf,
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

function fakeList(user: e2ee.UserId): e2ee.DeviceList {
  const zero = new Uint8Array(32) as e2ee.Hash;
  return {
    user,
    bytes: new Uint8Array(0),
    entries: [],
    identity: zero,
    generation: 0,
    head: { generation: 0, number: 0, hash: zero },
    active: [],
    hashAt: () => undefined,
    entry: () => undefined,
  };
}

function fakeRecord(
  chat: e2ee.ChatId,
  number: number,
  user: e2ee.UserId,
  device: e2ee.DeviceId,
): e2ee.Record {
  return {
    kind: 'on',
    rawKind: 1,
    chat,
    number,
    user,
    device,
    hash: new Uint8Array(32) as e2ee.Hash,
    bytes: new Uint8Array(0),
  };
}

const plainMessage: e2ee.MessageContent = {
  kind: 'message',
  body: { spans: [{ type: 'PLAINTEXT', text: 'hello' }] },
};

describe('e2ee writer refusals', () => {
  it('refuses header Members, RecordNumber and Extension', async () => {
    const writer = await crypto.signingKeyFromSeed(hexBytes('11'.repeat(32)));
    const good = headerVectors.good[0];
    const input = plainInput(good);
    const carol = userIdOf('cc'.repeat(16));
    expect(
      await crypto.createHeader(writer, { ...input, user: carol }),
    ).toEqual({ ok: false, error: 'Members' });
    expect(
      await crypto.createHeader(writer, {
        ...input,
        members: [input.members[0], input.members[0]],
      }),
    ).toEqual({ ok: false, error: 'Members' });
    expect(
      await crypto.createHeader(writer, {
        ...input,
        record: { number: 0, hash: input.record.hash },
      }),
    ).toEqual({ ok: false, error: 'RecordNumber' });
    expect(
      await crypto.createHeader(writer, {
        ...input,
        extension: new Uint8Array(2049),
      }),
    ).toEqual({ ok: false, error: 'Extension' });
  });

  it('refuses seal WrongKey, NotAMember and NotActive', async () => {
    const lists = await loadLists(headerVectors);
    const { header, good } = await readPlainHeader(lists);
    const key = await sendingKeyFromBytes(hexBytes(good.in.sending_key));
    const other = await sendingKeyFromBytes(hexBytes('23'.repeat(32)));
    expect(
      await crypto.sealKey(header, other, lists.bob, deviceOf('c979020c132eead96f0feb0bcc99b226')),
    ).toEqual({ ok: false, error: 'WrongKey' });
    expect(
      await crypto.sealKey(
        header,
        key,
        fakeList(userIdOf('cc'.repeat(16))),
        deviceOf('c979020c132eead96f0feb0bcc99b226'),
      ),
    ).toEqual({ ok: false, error: 'NotAMember' });
    expect(
      await crypto.sealKey(
        header,
        key,
        lists.anna,
        deviceOf('c979020c132eead96f0feb0bcc99b226'),
      ),
    ).toEqual({ ok: false, error: 'NotActive' });
  });

  it('refuses message NotTheWriter, WrongKey, MessageId, Limits and TooLong', async () => {
    const lists = await loadLists(headerVectors);
    const { header, good } = await readPlainHeader(lists);
    const key = await sendingKeyFromBytes(hexBytes(good.in.sending_key));
    const anna = await crypto.signingKeyFromSeed(hexBytes(good.in.writer));
    const bob = await crypto.signingKeyFromSeed(hexBytes('21'.repeat(32)));
    const other = await sendingKeyFromBytes(hexBytes('23'.repeat(32)));
    const messageId = messageIdOf('0f1e2d3c4b5a49788796a5b4c3d2e1f0');
    expect(
      await crypto.sealMessage(bob, header, key, messageId, 0, plainMessage),
    ).toEqual({ ok: false, error: 'NotTheWriter' });
    expect(
      await crypto.sealMessage(anna, header, other, messageId, 0, plainMessage),
    ).toEqual({ ok: false, error: 'WrongKey' });
    expect(
      await crypto.sealMessage(
        anna,
        header,
        key,
        messageIdOf('11'.repeat(16)),
        0,
        plainMessage,
      ),
    ).toEqual({ ok: false, error: 'MessageId' });
    const longText: e2ee.MessageContent = {
      kind: 'message',
      body: { spans: [{ type: 'PLAINTEXT', text: 'x'.repeat(4001) }] },
    };
    expect(
      await crypto.sealMessage(anna, header, key, messageId, 0, longText),
    ).toEqual({ ok: false, error: 'Limits' });
    const longJson: e2ee.MessageContent = {
      kind: 'message',
      body: {
        spans: [{ type: 'PLAINTEXT', text: 'x' }],
        files: [
          {
            id: '11111111-2222-4333-8444-555555555555',
            key: e2ee.bytesToBase64Url(new Uint8Array(32).fill(0x66)),
            hash: e2ee.bytesToBase64Url(new Uint8Array(32).fill(0x68)),
            name: 'a',
            mime: 'm'.repeat(49000),
            size: 1,
          },
        ],
      },
    };
    expect(
      await crypto.sealMessage(anna, header, key, messageId, 0, longJson),
    ).toEqual({ ok: false, error: 'TooLong' });
  });

  it('refuses record Members, Chat, Extension and RecordNumber', async () => {
    const writer = await crypto.signingKeyFromSeed(hexBytes('11'.repeat(32)));
    const anna = userIdOf('a1'.repeat(16));
    const bob = userIdOf('b2'.repeat(16));
    const carol = userIdOf('cc'.repeat(16));
    const chat = chatIdOf('c4'.repeat(16));
    const otherChat = chatIdOf('cc'.repeat(16));
    expect(
      await crypto.writeRecord(
        writer,
        carol,
        chat,
        null,
        { kind: 'on', people: [anna, bob] },
        new Uint8Array(0),
      ),
    ).toEqual({ ok: false, error: 'Members' });
    expect(
      await crypto.writeRecord(
        writer,
        anna,
        chat,
        null,
        { kind: 'on', people: [anna, anna] },
        new Uint8Array(0),
      ),
    ).toEqual({ ok: false, error: 'Members' });
    expect(
      await crypto.writeRecord(
        writer,
        anna,
        chat,
        fakeRecord(otherChat, 1, anna, writer.deviceId),
        { kind: 'on', people: [anna, bob] },
        new Uint8Array(0),
      ),
    ).toEqual({ ok: false, error: 'Chat' });
    expect(
      await crypto.writeRecord(
        writer,
        anna,
        chat,
        null,
        { kind: 'on', people: [anna, bob] },
        new Uint8Array(2049),
      ),
    ).toEqual({ ok: false, error: 'Extension' });
    expect(
      await crypto.writeRecord(
        writer,
        anna,
        chat,
        fakeRecord(chat, 0xffffffff, anna, writer.deviceId),
        { kind: 'on', people: [anna, bob] },
        new Uint8Array(0),
      ),
    ).toEqual({ ok: false, error: 'RecordNumber' });
  });

  it('refuses note NotAdded for an unknown device or another signer', async () => {
    const lists = await loadLists(noteVectors);
    const good = noteVectors.good[0];
    if (good.in === undefined) throw new Error('note case has no input');
    const handover: e2ee.Handover = { chats: [], people: [], leftOut: 0 };
    const phone = await crypto.signingKeyFromSeed(hexBytes('11'.repeat(32)));
    const laptop = await crypto.signingKeyFromSeed(hexBytes('12'.repeat(32)));
    expect(
      await crypto.writeNote(
        phone,
        lists.anna,
        deviceOf('00'.repeat(16)),
        handover,
      ),
    ).toEqual({ ok: false, error: 'NotAdded' });
    expect(
      await crypto.writeNote(
        laptop,
        lists.anna,
        deviceOf(good.in.receiver),
        handover,
      ),
    ).toEqual({ ok: false, error: 'NotAdded' });
  });

  it('refuses file Chunk sizes that do not fit', async () => {
    const encryptor = await crypto.createFileEncryptor();
    expect(
      await encryptor.chunk(new Uint8Array(crypto.CHUNK_LEN - 1)),
    ).toEqual({ ok: false, error: 'Chunk' });
    expect(
      await encryptor.last(new Uint8Array(crypto.CHUNK_LEN + 1)),
    ).toEqual({ ok: false, error: 'Chunk' });
    const chunked = await crypto.createFileEncryptor();
    expect((await chunked.chunk(new Uint8Array(crypto.CHUNK_LEN))).ok).toBe(true);
    expect(await chunked.last(new Uint8Array(0))).toEqual({
      ok: false,
      error: 'Chunk',
    });
    expect(crypto.fileLen(-1)).toBeNull();
    expect(crypto.fileLen(Number.NaN)).toBeNull();
    expect(crypto.fileLen(1.5)).toBeNull();
    expect(crypto.fileLen(Number.MAX_SAFE_INTEGER)).toBeNull();
    expect(crypto.fileLen(0x100000000 * crypto.CHUNK_LEN)).toBeNull();
  });
});

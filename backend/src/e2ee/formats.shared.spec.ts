/**
 * The shared format readers against the golden vector files under Node's
 * WebCrypto, with Buffers as the database hands them out. The web app runs
 * the full vectors (shared and crypto halves) in frontend/src/__tests__/e2ee.
 */
import { webcrypto } from 'crypto';
import { readFileSync } from 'fs';
import { join } from 'path';
import { e2ee } from '@semaphore-chat/shared';

interface SubtleLike {
  importKey(
    format: string,
    keyData: Uint8Array,
    algorithm: string,
    extractable: boolean,
    usages: readonly string[],
  ): Promise<CryptoKey>;
  deriveBits(
    algorithm: { name: string; public: CryptoKey },
    baseKey: CryptoKey,
    length: number,
  ): Promise<ArrayBuffer>;
}

const SEAL_PKCS8 = Buffer.from('302e020100300506032b656e04220420', 'hex');

async function x25519Public(secret: Uint8Array): Promise<Uint8Array> {
  const subtle = webcrypto.subtle as unknown as SubtleLike;
  const pkcs8 = Buffer.concat([SEAL_PKCS8, Buffer.from(secret)]);
  const privateKey = await subtle.importKey('pkcs8', pkcs8, 'X25519', false, [
    'deriveBits',
  ]);
  const basepoint = Buffer.from(
    '0900000000000000000000000000000000000000000000000000000000000000',
    'hex',
  );
  const publicKey = await subtle.importKey(
    'raw',
    basepoint,
    'X25519',
    false,
    [],
  );
  const bits = await subtle.deriveBits(
    { name: 'X25519', public: publicKey },
    privateKey,
    256,
  );
  return Buffer.from(bits);
}

type VecBytes = string | { head: string; zeros: number };

interface ListVec {
  user: string;
  bytes: string;
}

interface StoredHeader {
  bytes: string;
  context: {
    key_ref: string;
    chat: string;
    people: [string, string];
    me: string;
    lists: string[];
  };
}

interface HeaderFile {
  lists: Record<string, ListVec>;
  good: Array<{
    name: string;
    bytes: string;
    context: StoredHeader['context'];
    out: { key_ref: string; key_id: string };
  }>;
  bad: Array<{
    name: string;
    bytes: VecBytes;
    context: StoredHeader['context'];
    error: string;
    step: number;
  }>;
}

interface SealFile {
  lists: Record<string, ListVec>;
  headers: Record<string, StoredHeader>;
  good: Array<{
    name: string;
    bytes: string;
    in: unknown;
    context: { header: string };
  }>;
  bad: Array<{
    name: string;
    bytes: VecBytes;
    context: { header: string };
    error: string;
    step: number;
  }>;
}

interface MessageFile {
  lists: Record<string, ListVec>;
  headers: Record<string, StoredHeader>;
  good: Array<{
    name: string;
    bytes?: VecBytes;
    context: {
      header: string;
      expected: {
        kind: number;
        chat: string;
        message: string;
        revision: number;
        row_author: string | null;
        shown_author: string | null;
      };
      key: string;
    };
  }>;
  bad: Array<{
    name: string;
    bytes: VecBytes;
    context: {
      header: string;
      expected: {
        kind: number;
        chat: string;
        message: string;
        revision: number;
        row_author: string | null;
        shown_author: string | null;
      };
      key: string;
    };
    error: string;
    step: number;
  }>;
}

interface RecordFile {
  lists: Record<string, ListVec>;
  good: Array<{
    name: string;
    bytes: string;
    context: {
      chat: string;
      people: [string, string];
      previous: string | null;
      lists: string[];
    };
    out: { hash: string; newest: string; switch: string | null };
  }>;
  bad: Array<{
    name: string;
    bytes: VecBytes;
    context: {
      chat: string;
      people: [string, string];
      previous: string | null;
      lists: string[];
    };
    error: string;
    step: number;
  }>;
}

interface NoteFile {
  lists: Record<string, ListVec>;
  good: Array<{
    name: string;
    bytes?: VecBytes;
    context: {
      user: string;
      own: string;
      secret: string;
      lists: string[];
    };
    out: { chats: number; people: number };
  }>;
  bad: Array<{
    name: string;
    bytes: VecBytes;
    context: {
      user: string;
      own: string;
      secret: string;
      lists: string[];
    };
    error: string;
    step: number;
  }>;
}

interface ScanFile {
  good: Array<{
    name: string;
    in: { sign: string; seal: string };
    bytes: string;
    out: { text: string };
  }>;
  bad: Array<{
    name: string;
    bytes?: VecBytes;
    text?: string;
    error: string;
    step: number;
  }>;
}

interface RecoveryFile {
  good: Array<{
    name: string;
    in?: { r: string; user: string };
    text: string;
    out: { check?: string; r?: string };
  }>;
  bad: Array<{ name: string; text: string; error: string; step: number }>;
}

interface FileCounts {
  good: Array<{ name: string }>;
  bad: Array<{ name: string }>;
}

function load<T>(name: string): T {
  const path = join(
    __dirname,
    '../../../native/crates/semaphore-e2ee/tests/vectors',
    `${name}.json`,
  );
  return JSON.parse(readFileSync(path, 'utf8')) as T;
}

function bytesOf(value: VecBytes): Uint8Array {
  if (typeof value === 'string') return Buffer.from(value, 'hex');
  const head = Buffer.from(value.head, 'hex');
  const out = Buffer.alloc(head.length + value.zeros);
  head.copy(out, 0);
  return out;
}

function hexOf(bytes: Uint8Array): string {
  return Buffer.from(bytes).toString('hex');
}

function userIdOf(text: string): e2ee.UserId {
  const id = e2ee.userIdFromBytes(Buffer.from(text, 'hex'));
  if (id === null) throw new Error('bad user id');
  return id;
}

function chatIdOf(text: string): e2ee.ChatId {
  const id = e2ee.chatIdFromBytes(Buffer.from(text, 'hex'));
  if (id === null) throw new Error('bad chat id');
  return id;
}

function messageIdOf(text: string): e2ee.MessageId {
  const id = e2ee.messageIdFromBytes(Buffer.from(text, 'hex'));
  if (id === null) throw new Error('bad message id');
  return id;
}

function hashOf(text: string): e2ee.Hash {
  const hash = e2ee.hashFromBytes(Buffer.from(text, 'hex'));
  if (hash === null) throw new Error('bad hash');
  return hash;
}

function checkRefusal(
  result: unknown,
  error: string,
  step: number,
  name: string,
): void {
  expect(e2ee.isRefusal(result)).toBe(true);
  if (!e2ee.isRefusal(result)) return;
  expect({
    name,
    outcome: e2ee.outcomeText(result.outcome),
    step: result.step,
  }).toEqual({
    name,
    outcome: error,
    step,
  });
}

async function loadLists(doc: {
  lists: Record<string, ListVec>;
}): Promise<Record<string, e2ee.DeviceList>> {
  const out: Record<string, e2ee.DeviceList> = {};
  for (const [name, stored] of Object.entries(doc.lists)) {
    const read = await e2ee.readList(
      userIdOf(stored.user),
      Buffer.from(stored.bytes, 'hex'),
    );
    if (e2ee.isRefusal(read)) throw new Error(`list ${name}: ${read.reason}`);
    out[name] = read;
  }
  return out;
}

async function readHeaderVec(
  stored: StoredHeader,
  lists: Record<string, e2ee.DeviceList>,
): Promise<e2ee.Header> {
  const read = await e2ee.readHeader(Buffer.from(stored.bytes, 'hex'), {
    keyRef: hashOf(stored.context.key_ref),
    chat: chatIdOf(stored.context.chat),
    people: [
      userIdOf(stored.context.people[0]),
      userIdOf(stored.context.people[1]),
    ],
    me: userIdOf(stored.context.me),
    lists: stored.context.lists.map((name) => lists[name]),
  });
  if (e2ee.isRefusal(read)) throw new Error(`header: ${read.reason}`);
  return read;
}

interface SessionCase {
  name: string;
  bytes: string;
  context: {
    user: string;
    session: string;
    role: 1 | 2;
    sign: string;
    seal: string;
  };
}

interface SessionFile {
  good: Array<SessionCase & { out: { body: string } }>;
  bad: SessionCase[];
}

interface Skip {
  file: string;
  name: string;
  reason: string;
}

const ALLOWED_SKIPS = [
  'writer needs the crypto half',
  'key derivation needs the crypto half',
  'content needs the secret key',
  'opening needs the secret key',
  'decryption and JSON need the sending key',
  'opening and JSON need the secret key',
  'bytes are only a hash',
  'file encryption and decryption need secret keys',
];

describe('shared e2ee format readers', () => {
  const skips: Skip[] = [];

  afterAll(() => {
    for (const skip of skips) {
      expect(ALLOWED_SKIPS).toContain(skip.reason);
    }
    // Good cases with no bytes are read by nobody here: pinned by name.
    expect(
      skips
        .filter((skip) => skip.reason === 'bytes are only a hash')
        .map((skip) => `${skip.file}: ${skip.name}`),
    ).toEqual([
      'message: the longest JSON',
      'note: more chats than fit',
      'note: left out before and cut again',
      'note: left out to the largest number',
      'note: room is kept for the longest count',
    ]);
  });

  it('header vectors: all good and refused cases', async () => {
    const file = load<HeaderFile>('header');
    expect(file.good.length).toBeGreaterThanOrEqual(5);
    expect(file.bad.length).toBeGreaterThanOrEqual(29);
    const lists = await loadLists(file);
    for (const one of file.good) {
      const read = await readHeaderVec(one, lists);
      expect(hexOf(read.keyRef)).toBe(one.out.key_ref);
      expect(hexOf(read.keyId)).toBe(one.out.key_id);
      skips.push({
        file: 'header',
        name: one.name,
        reason: 'writer needs the crypto half',
      });
    }
    for (const one of file.bad) {
      const read = await e2ee.readHeader(bytesOf(one.bytes), {
        keyRef: hashOf(one.context.key_ref),
        chat: chatIdOf(one.context.chat),
        people: [
          userIdOf(one.context.people[0]),
          userIdOf(one.context.people[1]),
        ],
        me: userIdOf(one.context.me),
        lists: one.context.lists.map((name) => lists[name]),
      });
      checkRefusal(read, one.error, one.step, one.name);
    }
  });

  it('seal vectors: outer steps 1 and 2', async () => {
    const file = load<SealFile>('seal');
    expect(file.good.length).toBeGreaterThanOrEqual(3);
    expect(file.bad.length).toBeGreaterThanOrEqual(12);
    const lists = await loadLists(file);
    const headers: Record<string, e2ee.Header> = {};
    for (const [name, stored] of Object.entries(file.headers)) {
      headers[name] = await readHeaderVec(stored, lists);
    }
    for (const one of file.good) {
      const outer = e2ee.readSealOuter(Buffer.from(one.bytes, 'hex'));
      expect(e2ee.isRefusal(outer)).toBe(false);
      skips.push({
        file: 'seal',
        name: one.name,
        reason: 'opening needs the secret key',
      });
    }
    for (const one of file.bad) {
      const outer = e2ee.readSealOuter(bytesOf(one.bytes));
      if (one.step <= 2) {
        checkRefusal(outer, one.error, one.step, one.name);
      } else {
        expect({ name: one.name, refused: e2ee.isRefusal(outer) }).toEqual({
          name: one.name,
          refused: false,
        });
        expect(headers[one.context.header]).toBeDefined();
        skips.push({
          file: 'seal',
          name: one.name,
          reason: 'opening needs the secret key',
        });
      }
    }
  });

  it('message vectors: outer steps 1 to 5', async () => {
    const file = load<MessageFile>('message');
    expect(file.good.length).toBeGreaterThanOrEqual(24);
    expect(file.bad.length).toBeGreaterThanOrEqual(74);
    const lists = await loadLists(file);
    const headers: Record<string, e2ee.Header> = {};
    for (const [name, stored] of Object.entries(file.headers)) {
      headers[name] = await readHeaderVec(stored, lists);
    }
    const expectedOf = (
      context: MessageFile['good'][number]['context'],
    ): e2ee.Expected => ({
      kind: context.expected.kind === 1 ? 'message' : 'reactions',
      chat: chatIdOf(context.expected.chat),
      message: messageIdOf(context.expected.message),
      revision: context.expected.revision,
      rowAuthor:
        context.expected.row_author === null
          ? null
          : userIdOf(context.expected.row_author),
      shownAuthor:
        context.expected.shown_author === null
          ? null
          : userIdOf(context.expected.shown_author),
    });
    for (const one of file.good) {
      if (one.bytes === undefined) {
        skips.push({
          file: 'message',
          name: one.name,
          reason: 'bytes are only a hash',
        });
        continue;
      }
      const outer = e2ee.readMessageOuter(
        bytesOf(one.bytes),
        expectedOf(one.context),
      );
      if (e2ee.isRefusal(outer))
        throw new Error(`${one.name}: ${outer.reason}`);
      const keyId = await e2ee.keyId(Buffer.from(one.context.key, 'hex'));
      const verified = await e2ee.verifyMessageOuter(
        outer,
        headers[one.context.header],
        keyId,
      );
      if (e2ee.isRefusal(verified))
        throw new Error(`${one.name}: ${verified.reason}`);
      skips.push({
        file: 'message',
        name: one.name,
        reason: 'decryption and JSON need the sending key',
      });
    }
    for (const one of file.bad) {
      const outer = e2ee.readMessageOuter(
        bytesOf(one.bytes),
        expectedOf(one.context),
      );
      if (e2ee.isRefusal(outer)) {
        checkRefusal(outer, one.error, one.step, one.name);
        continue;
      }
      const keyId = await e2ee.keyId(Buffer.from(one.context.key, 'hex'));
      const verified = await e2ee.verifyMessageOuter(
        outer,
        headers[one.context.header],
        keyId,
      );
      if (e2ee.isRefusal(verified)) {
        checkRefusal(verified, one.error, one.step, one.name);
      } else {
        expect(one.step).toBeGreaterThan(5);
        skips.push({
          file: 'message',
          name: one.name,
          reason: 'decryption and JSON need the sending key',
        });
      }
    }
  });

  it('record vectors: all good and refused cases', async () => {
    const file = load<RecordFile>('record');
    expect(file.good.length).toBeGreaterThanOrEqual(9);
    expect(file.bad.length).toBeGreaterThanOrEqual(24);
    const lists = await loadLists(file);
    const goodByName = new Map(file.good.map((one) => [one.name, one]));
    const cache = new Map<string, Promise<e2ee.Record>>();
    const readGood = (name: string): Promise<e2ee.Record> => {
      let pending = cache.get(name);
      if (pending === undefined) {
        const one = goodByName.get(name);
        if (one === undefined) throw new Error(`missing record ${name}`);
        pending = (async () => {
          const previous =
            one.context.previous === null
              ? null
              : await readGood(one.context.previous);
          const read = await e2ee.readRecord(Buffer.from(one.bytes, 'hex'), {
            chat: chatIdOf(one.context.chat),
            people: [
              userIdOf(one.context.people[0]),
              userIdOf(one.context.people[1]),
            ],
            previous,
            lists: one.context.lists.map((listName) => lists[listName]),
          });
          if (e2ee.isRefusal(read)) throw new Error(`${name}: ${read.reason}`);
          return read;
        })();
        cache.set(name, pending);
      }
      return pending;
    };
    for (const one of file.good) {
      const record = await readGood(one.name);
      expect(hexOf(record.hash)).toBe(one.out.hash);
      const switched = await e2ee.recordSwitch(record, lists[one.out.newest]);
      expect(switched).toBe(one.out.switch);
      skips.push({
        file: 'record',
        name: one.name,
        reason: 'writer needs the crypto half',
      });
    }
    for (const one of file.bad) {
      const previous =
        one.context.previous === null
          ? null
          : await readGood(one.context.previous);
      const read = await e2ee.readRecord(bytesOf(one.bytes), {
        chat: chatIdOf(one.context.chat),
        people: [
          userIdOf(one.context.people[0]),
          userIdOf(one.context.people[1]),
        ],
        previous,
        lists: one.context.lists.map((listName) => lists[listName]),
      });
      checkRefusal(read, one.error, one.step, one.name);
    }
  });

  it('note vectors: outer steps 1 to 6', async () => {
    const file = load<NoteFile>('note');
    expect(file.good.length).toBeGreaterThanOrEqual(17);
    expect(file.bad.length).toBeGreaterThanOrEqual(45);
    const lists = await loadLists(file);
    const contextOf = async (
      context: NoteFile['good'][number]['context'],
    ): Promise<e2ee.NoteContext> => {
      const own = e2ee.checkSignKey(Buffer.from(context.own, 'hex'));
      if (!own.ok) throw new Error('bad own key');
      const ownSealCheck = e2ee.checkSealKey(
        await x25519Public(Buffer.from(context.secret, 'hex')),
      );
      if (!ownSealCheck.ok) throw new Error('bad own seal key');
      return {
        list: lists[context.lists[0]],
        user: userIdOf(context.user),
        own: own.key,
        ownSeal: ownSealCheck.key,
      };
    };
    for (const one of file.good) {
      if (one.bytes === undefined) {
        skips.push({
          file: 'note',
          name: one.name,
          reason: 'bytes are only a hash',
        });
        continue;
      }
      const outer = await e2ee.readNoteOuter(
        bytesOf(one.bytes),
        await contextOf(one.context),
      );
      if (e2ee.isRefusal(outer))
        throw new Error(`${one.name}: ${outer.reason}`);
      skips.push({
        file: 'note',
        name: one.name,
        reason: 'opening and JSON need the secret key',
      });
    }
    for (const one of file.bad) {
      const outer = await e2ee.readNoteOuter(
        bytesOf(one.bytes),
        await contextOf(one.context),
      );
      if (e2ee.isRefusal(outer)) {
        checkRefusal(outer, one.error, one.step, one.name);
      } else {
        expect(one.step).toBeGreaterThan(6);
        skips.push({
          file: 'note',
          name: one.name,
          reason: 'opening and JSON need the secret key',
        });
      }
    }
  });

  it('scan vectors: readers and writers', () => {
    const file = load<ScanFile>('scan');
    expect(file.good.length).toBeGreaterThanOrEqual(1);
    expect(file.bad.length).toBeGreaterThanOrEqual(9);
    for (const one of file.good) {
      const sign = e2ee.checkSignKey(Buffer.from(one.in.sign, 'hex'));
      const seal = e2ee.checkSealKey(Buffer.from(one.in.seal, 'hex'));
      if (!sign.ok || !seal.ok) throw new Error(`${one.name}: bad key`);
      const note: e2ee.DeviceNote = { sign: sign.key, seal: seal.key };
      expect(hexOf(e2ee.deviceNoteBytes(note))).toBe(one.bytes);
      expect(e2ee.deviceNoteText(note)).toBe(one.out.text);
      const read = e2ee.readDeviceNote(Buffer.from(one.bytes, 'hex'));
      if (e2ee.isRefusal(read)) throw new Error(`${one.name}: ${read.reason}`);
      expect(hexOf(read.sign)).toBe(one.in.sign);
      const readText = e2ee.readDeviceNoteText(one.out.text);
      if (e2ee.isRefusal(readText))
        throw new Error(`${one.name}: ${readText.reason}`);
      expect(hexOf(readText.seal)).toBe(one.in.seal);
    }
    for (const one of file.bad) {
      const read =
        one.text !== undefined
          ? e2ee.readDeviceNoteText(one.text)
          : e2ee.readDeviceNote(bytesOf(one.bytes ?? ''));
      checkRefusal(read, one.error, one.step, one.name);
    }
  });

  it('recovery vectors: reading, showing and checking', async () => {
    const file = load<RecoveryFile>('recovery');
    expect(file.good.length).toBeGreaterThanOrEqual(3);
    expect(file.bad.length).toBeGreaterThanOrEqual(7);
    for (const one of file.good) {
      const key = await e2ee.readRecoveryKey(one.text);
      if (e2ee.isRefusal(key)) throw new Error(`${one.name}: ${key.reason}`);
      const r = one.in?.r ?? one.out.r;
      expect(hexOf(key)).toBe(r);
      const shown = await e2ee.showRecoveryKey(key);
      expect(shown).toBe(one.in === undefined ? file.good[0].text : one.text);
      if (one.in !== undefined) {
        const check = await e2ee.recoveryCheck(key);
        expect(hexOf(check)).toBe(one.out.check);
        skips.push({
          file: 'recovery',
          name: one.name,
          reason: 'key derivation needs the crypto half',
        });
      }
    }
    for (const one of file.bad) {
      checkRefusal(
        await e2ee.readRecoveryKey(one.text),
        one.error,
        one.step,
        one.name,
      );
    }
  });

  it('session vectors: the proof bytes and their signatures', async () => {
    const file = load<SessionFile>('session');
    expect(file.good.length).toBeGreaterThanOrEqual(2);
    expect(file.bad.length).toBeGreaterThanOrEqual(11);
    const proof = async (one: SessionCase) => {
      const context = one.context;
      const sign = e2ee.checkSignKey(Buffer.from(context.sign, 'hex'));
      const seal = e2ee.checkSealKey(Buffer.from(context.seal, 'hex'));
      if (!sign.ok || !seal.ok) throw new Error(`${one.name}: bad key`);
      const body = e2ee.sessionProofBody(
        userIdOf(context.user),
        e2ee.bytesToUuid(Buffer.from(context.session, 'hex'))!,
        context.role,
        sign.key,
        seal.key,
      )!;
      const signature = Buffer.from(one.bytes, 'hex');
      return {
        body,
        read: await e2ee.verifySignature(sign.key, 'session', body, signature),
      };
    };
    for (const one of file.good) {
      const { body, read } = await proof(one);
      expect(hexOf(body)).toBe(one.out.body);
      expect({ name: one.name, ok: read.ok }).toEqual({
        name: one.name,
        ok: true,
      });
    }
    for (const one of file.bad) {
      const { read } = await proof(one);
      expect({ name: one.name, ok: read.ok }).toEqual({
        name: one.name,
        ok: false,
      });
    }
  });

  it('file vectors have no shared reader', () => {
    const file = load<FileCounts>('file');
    expect(file.good.length).toBeGreaterThanOrEqual(6);
    expect(file.bad.length).toBeGreaterThanOrEqual(13);
    for (const one of [...file.good, ...file.bad]) {
      skips.push({
        file: 'file',
        name: one.name,
        reason: 'file encryption and decryption need secret keys',
      });
    }
  });

  it('reads Buffers as they were given and keeps __proto__ harmless', async () => {
    const file = load<HeaderFile>('header');
    const lists = await loadLists(file);
    const one = file.good[0];
    const context: e2ee.HeaderContext = {
      keyRef: hashOf(one.context.key_ref),
      chat: chatIdOf(one.context.chat),
      people: [
        userIdOf(one.context.people[0]),
        userIdOf(one.context.people[1]),
      ],
      me: userIdOf(one.context.me),
      lists: one.context.lists.map((name) => lists[name]),
    };
    const buffer = Buffer.from(one.bytes, 'hex');
    const reading = e2ee.readHeader(buffer, context);
    buffer.fill(0);
    const read = await reading;
    if (e2ee.isRefusal(read)) throw new Error(read.reason);
    expect(hexOf(read.keyRef)).toBe(one.out.key_ref);

    const body = Buffer.from(
      '{"v":1,"spans":[{"type":"PLAINTEXT","text":"x"}],"__proto__":{"polluted":true}}',
    );
    const content = e2ee.decodeMessageJson('message', body);
    expect(e2ee.isRefusal(content)).toBe(false);
    expect(
      Object.getOwnPropertyDescriptor(Object.prototype, 'polluted'),
    ).toBeUndefined();
  });
});

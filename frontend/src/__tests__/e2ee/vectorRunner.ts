/**
 * Replays every format vector through the shared readers and the web crypto
 * writers and readers. Framework-free, so Vitest and the browser story use
 * the same checks.
 */
import { sha256 } from '@noble/hashes/sha256';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../e2ee/crypto';
import { sendingKeyFromBytes } from '../../e2ee/crypto/keys';
import { WRITER_SKIPS } from './writerSkips';

export type VectorError = 'damaged' | 'too new' | 'waiting';

interface ListVec {
  user: string;
  bytes: string;
}

interface HeaderContextVec {
  key_ref: string;
  chat: string;
  people: [string, string];
  me: string;
  lists: string[];
}

interface HeaderIn {
  writer: string;
  user: string;
  chat: string;
  record: { number: number; hash: string };
  members: Array<{ user: string; head: string }>;
  extension: string;
  sending_key: string;
}

interface HeaderFile {
  lists: Record<string, ListVec>;
  good: Array<{
    name: string;
    in: HeaderIn;
    bytes: string;
    context: HeaderContextVec;
    out: { key_ref: string; key_id: string };
  }>;
  bad: Array<{
    name: string;
    bytes: string | { head: string; zeros: number };
    context: HeaderContextVec;
    error: VectorError;
    step: number;
  }>;
}

interface StoredHeader {
  bytes: string;
  context: HeaderContextVec;
}

interface SealFile {
  lists: Record<string, ListVec>;
  headers: Record<string, StoredHeader>;
  good: Array<{
    name: string;
    in: {
      header: string;
      sending_key: string;
      list: string;
      device: string;
      sign: string;
      secret: string;
      ikm: string;
    };
    bytes: string;
    context: { header: string; device: string; secret: string };
    out: Record<string, never>;
  }>;
  bad: Array<{
    name: string;
    bytes: string | { head: string; zeros: number };
    context: { header: string; device: string; secret: string };
    error: VectorError;
    step: number;
  }>;
}

interface ExpectedVec {
  kind: number;
  chat: string;
  message: string;
  revision: number;
  row_author: string | null;
  shown_author: string | null;
}

interface MessageIn {
  header: string;
  writer: string;
  sending_key: string;
  message: string;
  revision: number;
  nonce: string;
  kind: number;
  body: string;
  repeat: number;
}

interface MessageContextVec {
  header: string;
  expected: ExpectedVec;
  key: string;
}

interface MessageFile {
  lists: Record<string, ListVec>;
  headers: Record<string, StoredHeader>;
  good: Array<{
    name: string;
    in?: MessageIn;
    bytes?: string | { head: string; zeros: number };
    sha256?: string;
    context: MessageContextVec;
    out: {
      json_length?: number;
      content?: unknown;
    };
  }>;
  bad: Array<{
    name: string;
    bytes: string | { head: string; zeros: number };
    context: MessageContextVec;
    error: VectorError;
    step: number;
  }>;
}

interface FileContextVec {
  of: number;
  ops: Array<[string, number]>;
  key: string;
  size: number;
  hash: string;
}

interface FileFile {
  good: Array<{
    name: string;
    in: { key: string; salt: string; size: number };
    bytes?: string;
    out: { stored: number; sha256: string };
    context: FileContextVec;
  }>;
  bad: Array<{
    name: string;
    bytes?: string;
    context: FileContextVec;
    error: VectorError;
    step: number;
  }>;
}

interface RecordContextVec {
  chat: string;
  people: [string, string];
  previous: string | null;
  lists: string[];
}

interface RecordIn {
  writer: string;
  user: string;
  chat: string;
  kind: number;
  people: [string, string];
  extension: string;
}

interface RecordFile {
  lists: Record<string, ListVec>;
  good: Array<{
    name: string;
    in: RecordIn;
    bytes: string;
    context: RecordContextVec;
    out: { hash: string; newest: string; switch: string | null };
  }>;
  bad: Array<{
    name: string;
    bytes: string | { head: string; zeros: number };
    context: RecordContextVec;
    error: VectorError;
    step: number;
  }>;
}

interface NoteListVec {
  generation: number;
  number: number;
  hash: string;
}

interface NoteIn {
  writer: string;
  list: string;
  receiver: string;
  ikm: string;
  chats: Array<{ chat: string; place: number; number: number; hash: string }>;
  people: Array<{ user: string; lists: NoteListVec[] }>;
  repeat: number;
  left_out: number;
}

interface NoteContextVec {
  user: string;
  own: string;
  secret: string;
  lists: string[];
}

interface NoteFile {
  lists: Record<string, ListVec>;
  good: Array<{
    name: string;
    in?: NoteIn;
    bytes?: string | { head: string; zeros: number };
    sha256?: string;
    context: NoteContextVec;
    out: {
      chats: number;
      people: number;
      json_length?: number;
      note?: {
        chats: Array<{ chat: string; place: number; number: number; hash: string }>;
        people: Array<{
          user: string;
          lists: Array<{
            generation: number;
            number: number;
            hash: string;
          }>;
        }>;
        left_out: number;
      };
    };
  }>;
  bad: Array<{
    name: string;
    bytes: string | { head: string; zeros: number };
    context: NoteContextVec;
    error: VectorError;
    step: number;
  }>;
}

interface RecoveryFile {
  good: Array<{
    name: string;
    in?: { r: string; user: string };
    text: string;
    out: {
      check?: string;
      sign_seed?: string;
      sign?: string;
      device?: string;
      seal_secret?: string;
      seal?: string;
      r?: string;
    };
  }>;
  bad: Array<{
    name: string;
    text: string;
    context: Record<string, never>;
    error: VectorError;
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
    bytes?: string | { head: string; zeros: number };
    text?: string;
    context: Record<string, never>;
    error: VectorError;
    step: number;
  }>;
}

interface SessionContextVec {
  user: string;
  session: string;
  role: 1 | 2;
  sign: string;
  seal: string;
}

interface SessionFile {
  good: Array<{
    name: string;
    in: { writer: string; user: string; session: string; role: 1 | 2; seal: string };
    bytes: string;
    context: SessionContextVec;
    out: { body: string };
  }>;
  bad: Array<{
    name: string;
    bytes: string;
    context: SessionContextVec;
    error: VectorError;
    step: number;
  }>;
}

export interface FormatVectors {
  header: HeaderFile;
  seal: SealFile;
  message: MessageFile;
  file: FileFile;
  record: RecordFile;
  note: NoteFile;
  recovery: RecoveryFile;
  scan: ScanFile;
  session: SessionFile;
}

export type VectorFile = keyof FormatVectors;

export interface VectorSkip {
  file: VectorFile;
  name: string;
  reason: string;
}

export interface VectorFailure {
  file: VectorFile;
  name: string;
  error: string;
}

export const MINIMUMS: Record<VectorFile, { good: number; bad: number }> = {
  header: { good: 5, bad: 29 },
  seal: { good: 3, bad: 12 },
  message: { good: 24, bad: 74 },
  file: { good: 6, bad: 13 },
  record: { good: 9, bad: 24 },
  note: { good: 17, bad: 45 },
  recovery: { good: 3, bad: 7 },
  scan: { good: 1, bad: 9 },
  session: { good: 2, bad: 11 },
};

export const VECTOR_FILES: VectorFile[] = [
  'header',
  'seal',
  'message',
  'file',
  'record',
  'note',
  'recovery',
  'scan',
  'session',
];

interface FileProgress {
  file: VectorFile;
  passed: number;
  failures: VectorFailure[];
  skipped: VectorSkip[];
}

async function runCase(
  progress: FileProgress,
  name: string,
  body: () => Promise<void>,
): Promise<void> {
  try {
    await body();
    progress.passed++;
  } catch (error) {
    progress.failures.push({
      file: progress.file,
      name,
      error: error instanceof Error ? error.message : String(error),
    });
  }
}

function fail(message: string): never {
  throw new Error(message);
}

function decodeHex(text: string): Uint8Array {
  const bytes = e2ee.hexToBytes(text);
  if (bytes === null) fail(`bad hex: ${text.slice(0, 32)}`);
  return bytes;
}

function decodeBytes(value: string | { head: string; zeros: number }): Uint8Array {
  if (typeof value === 'string') return decodeHex(value);
  const head = decodeHex(value.head);
  const out = new Uint8Array(head.length + value.zeros);
  out.set(head, 0);
  return out;
}

function decode32(text: string): Uint8Array {
  const bytes = decodeHex(text);
  if (bytes.length !== 32) fail(`expected 32 bytes, got ${bytes.length}`);
  return bytes;
}

function asUser(text: string): e2ee.UserId {
  const id = e2ee.userIdFromBytes(decodeHex(text));
  if (id === null) fail(`bad user id: ${text}`);
  return id;
}

function asChat(text: string): e2ee.ChatId {
  const id = e2ee.chatIdFromBytes(decodeHex(text));
  if (id === null) fail(`bad chat id: ${text}`);
  return id;
}

function asMessage(text: string): e2ee.MessageId {
  const id = e2ee.messageIdFromBytes(decodeHex(text));
  if (id === null) fail(`bad message id: ${text}`);
  return id;
}

function asDevice(text: string): e2ee.DeviceId {
  const bytes = decodeHex(text);
  if (bytes.length !== 16) fail(`bad device id: ${text}`);
  return bytes as e2ee.DeviceId;
}

function asHashHex(text: string): e2ee.Hash {
  return decode32(text) as e2ee.Hash;
}

function asHashText(text: string): e2ee.Hash {
  const bytes = e2ee.base64UrlToBytes(text);
  if (bytes === null || bytes.length !== 32) fail(`bad base64url hash: ${text}`);
  return bytes as e2ee.Hash;
}

function asUuid(text: string, what: string): Uint8Array {
  const bytes = e2ee.uuidToBytes(text);
  if (bytes === null) fail(`bad ${what} uuid: ${text}`);
  return bytes;
}

function headFromHex(text: string): e2ee.Head {
  const head = e2ee.readHead(decodeHex(text));
  if (head === null) fail(`bad head: ${text}`);
  return head;
}

function expectRefusal(
  result: unknown,
  expectedError: VectorError,
  expectedStep: number,
  name: string,
): void {
  if (!e2ee.isRefusal(result)) fail(`${name}: accepted, expected ${expectedError} at ${expectedStep}`);
  const outcome = e2ee.outcomeText(result.outcome);
  if (outcome !== expectedError || result.step !== expectedStep) {
    fail(`${name}: refused ${outcome} at step ${result.step}: ${result.reason}; expected ${expectedError} at step ${expectedStep}`);
  }
}

function expectGood<T>(result: e2ee.ReadResult<T>, name: string): T {
  if (e2ee.isRefusal(result)) {
    fail(`${name}: refused ${result.outcome} at step ${result.step}: ${result.reason}`);
  }
  return result;
}

function expectWrite<T>(result: crypto.WriteResult<T>, name: string): T {
  if (!result.ok) fail(`${name}: writer refused ${result.error}`);
  return result.value;
}

function hex(bytes: Uint8Array): string {
  return e2ee.bytesToHex(bytes);
}

function sha256Bytes(bytes: Uint8Array): Uint8Array {
  return new Uint8Array(sha256(bytes));
}

function sha256Hex(bytes: Uint8Array): string {
  return hex(sha256Bytes(bytes));
}

/** A random source that gives out exactly these bytes once. */
function randomOnce(given: Uint8Array): crypto.RandomSource {
  let at = 0;
  return (out: Uint8Array): void => {
    if (at + out.length > given.length) {
      fail('random source ran out of bytes');
    }
    out.set(given.subarray(at, at + out.length));
    at += out.length;
  };
}

function sameJson(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== typeof b || a === null || b === null) return false;
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) {
      return false;
    }
    return a.every((item, index) => sameJson(item, b[index]));
  }
  if (
    typeof a === 'object' &&
    typeof b === 'object' &&
    !Array.isArray(a) &&
    !Array.isArray(b)
  ) {
    const aEntries: Array<[string, unknown]> = Object.entries(a);
    const bEntries: Array<[string, unknown]> = Object.entries(b);
    if (aEntries.length !== bEntries.length) return false;
    const bMap = new Map<string, unknown>(bEntries);
    for (const [key, value] of aEntries) {
      if (!bMap.has(key) || !sameJson(value, bMap.get(key))) return false;
    }
    return true;
  }
  return false;
}

function contentAsJson(content: e2ee.MessageContent): unknown {
  if (content.kind === 'reactions') return { emoji: content.emoji };
  return content.body;
}

function contentFromInput(kind: number, body: string, repeat: number): e2ee.MessageContent {
  const text = body.replace('@PAD@', 'a'.repeat(repeat));
  const parsed = e2ee.decodeMessageJson(
    kind === 1 ? 'message' : 'reactions',
    e2ee.encodeUtf8(text),
  );
  return expectGood(parsed, 'message input body');
}

function headerContext(
  vec: HeaderContextVec,
  lists: (name: string) => Promise<e2ee.DeviceList>,
): Promise<e2ee.HeaderContext> {
  return (async () => {
    const resolved = await Promise.all(vec.lists.map((name) => lists(name)));
    return {
      keyRef: asHashHex(vec.key_ref),
      chat: asChat(vec.chat),
      people: [asUser(vec.people[0]), asUser(vec.people[1])] as const,
      me: asUser(vec.me),
      lists: resolved,
    };
  })();
}

function makeListLoader(doc: { lists: Record<string, ListVec> }) {
  const cache = new Map<string, Promise<e2ee.DeviceList>>();
  const load = (name: string): Promise<e2ee.DeviceList> => {
    let pending = cache.get(name);
    if (pending === undefined) {
      const stored = doc.lists[name];
      if (stored === undefined) fail(`missing list ${name}`);
      pending = (async (): Promise<e2ee.DeviceList> => {
        const result = await e2ee.readList(
          asUser(stored.user),
          decodeHex(stored.bytes),
        );
        if (e2ee.isRefusal(result)) {
          fail(`list ${name}: ${result.reason}`);
        }
        return result;
      })();
      cache.set(name, pending);
    }
    return pending;
  };
  return load;
}

function makeHeaderLoader(
  doc: {
    lists: Record<string, ListVec>;
    headers: Record<string, StoredHeader>;
  },
  lists: (name: string) => Promise<e2ee.DeviceList>,
) {
  const cache = new Map<string, Promise<e2ee.Header>>();
  const load = (name: string): Promise<e2ee.Header> => {
    let pending = cache.get(name);
    if (pending === undefined) {
      const stored = doc.headers[name];
      if (stored === undefined) fail(`missing header ${name}`);
      pending = (async () => {
        const context = await headerContext(stored.context, lists);
        const result = await e2ee.readHeader(decodeHex(stored.bytes), context);
        return expectGood(result, `header ${name}`);
      })();
      cache.set(name, pending);
    }
    return pending;
  };
  return load;
}

async function runHeader(file: HeaderFile, progress: FileProgress): Promise<void> {
  const lists = makeListLoader(file);
  for (const one of file.good) {
    await runCase(progress, one.name, async () => {
      const input = one.in;
      const context = await headerContext(one.context, lists);
      const read = expectGood(
        await e2ee.readHeader(decodeHex(one.bytes), context),
        one.name,
      );
      if (hex(read.keyRef) !== one.out.key_ref) fail(`${one.name}: key_ref differs`);
      if (hex(read.keyId) !== one.out.key_id) fail(`${one.name}: key_id differs`);
      const writer = await crypto.signingKeyFromSeed(decodeHex(input.writer));
      const made = expectWrite(
        await crypto.createHeader(
          writer,
          {
            user: asUser(input.user),
            chat: asChat(input.chat),
            record: {
              number: input.record.number,
              hash: asHashHex(input.record.hash),
            },
            members: input.members.map((member) => ({
              user: asUser(member.user),
              head: headFromHex(member.head),
            })),
            extension: decodeHex(input.extension),
          },
          randomOnce(decodeHex(input.sending_key)),
        ),
        one.name,
      );
      if (hex(made.header) !== one.bytes) fail(`${one.name}: written bytes differ`);
      if (hex(made.key.keyId) !== one.out.key_id) fail(`${one.name}: written key_id differs`);
      if (hex(made.key.bytes) !== input.sending_key) fail(`${one.name}: sending key differs`);
    });
  }
  for (const one of file.bad) {
    await runCase(progress, one.name, async () => {
      const context = await headerContext(one.context, lists);
      const result = await e2ee.readHeader(decodeBytes(one.bytes), context);
      expectRefusal(result, one.error, one.step, one.name);
    });
  }
}

async function runSeal(file: SealFile, progress: FileProgress): Promise<void> {
  const lists = makeListLoader(file);
  const headers = makeHeaderLoader(file, lists);
  for (const one of file.good) {
    await runCase(progress, one.name, async () => {
      const input = one.in;
      const header = await headers(input.header);
      const list = await lists(input.list);
      const key = await sendingKeyFromBytes(decodeHex(input.sending_key));
      const made = expectWrite(
        await crypto.sealKey(
          header,
          key,
          list,
          asDevice(input.device),
          randomOnce(decodeHex(input.ikm)),
        ),
        one.name,
      );
      if (hex(made) !== one.bytes) fail(`${one.name}: sealed bytes differ`);
      const secret = await crypto.sealingKeyFromSecret(decodeHex(one.context.secret));
      const opened = expectGood(
        await crypto.openSeal(
          decodeHex(one.bytes),
          await headers(one.context.header),
          asDevice(one.context.device),
          secret,
        ),
        one.name,
      );
      if (hex(opened.bytes) !== input.sending_key) fail(`${one.name}: opened key differs`);
    });
  }
  for (const one of file.bad) {
    await runCase(progress, one.name, async () => {
      const header = await headers(one.context.header);
      const secret = await crypto.sealingKeyFromSecret(decodeHex(one.context.secret));
      const result = await crypto.openSeal(
        decodeBytes(one.bytes),
        header,
        asDevice(one.context.device),
        secret,
      );
      expectRefusal(result, one.error, one.step, one.name);
    });
  }
}

function expectedFromVec(context: MessageContextVec): e2ee.Expected {
  return {
    kind: context.expected.kind === 1 ? 'message' : 'reactions',
    chat: asChat(context.expected.chat),
    message: asMessage(context.expected.message),
    revision: context.expected.revision,
    rowAuthor:
      context.expected.row_author === null
        ? null
        : asUser(context.expected.row_author),
    shownAuthor:
      context.expected.shown_author === null
        ? null
        : asUser(context.expected.shown_author),
  };
}

async function runMessage(file: MessageFile, progress: FileProgress): Promise<void> {
  const lists = makeListLoader(file);
  const headers = makeHeaderLoader(file, lists);
  for (const one of file.good) {
    await runCase(progress, one.name, async () => {
      const context = one.context;
      const header = await headers(context.header);
      const expected = expectedFromVec(context);
      const key = await sendingKeyFromBytes(decodeHex(context.key));
      let data: Uint8Array;
      if (one.in !== undefined) {
        const input = one.in;
        const content = contentFromInput(input.kind, input.body, input.repeat);
        const writer = await crypto.signingKeyFromSeed(decodeHex(input.writer));
        const sending = await sendingKeyFromBytes(
          decodeHex(input.sending_key),
        );
        const made = expectWrite(
          await crypto.sealMessage(
            writer,
            await headers(input.header),
            sending,
            asMessage(input.message),
            input.revision,
            content,
            randomOnce(decodeHex(input.nonce)),
          ),
          one.name,
        );
        if (one.sha256 !== undefined) {
          if (sha256Hex(made) !== one.sha256) fail(`${one.name}: sha256 differs`);
        } else if (hex(made) !== one.bytes) {
          fail(`${one.name}: written bytes differ`);
        }
        data = made;
      } else {
        progress.skipped.push({ file: 'message', name: one.name, reason: 'no writer input' });
        if (one.bytes === undefined) fail(`${one.name}: missing bytes`);
        data = decodeBytes(one.bytes);
      }
      const opened = expectGood(
        await crypto.openMessage(data, expected, header, key),
        one.name,
      );
      if (one.out.json_length !== undefined && opened.jsonLength !== one.out.json_length) {
        fail(`${one.name}: json_length differs`);
      }
      if (one.out.content !== undefined) {
        if (!sameJson(contentAsJson(opened.content), one.out.content)) {
          fail(`${one.name}: content differs`);
        }
      }
    });
  }
  for (const one of file.bad) {
    await runCase(progress, one.name, async () => {
      const context = one.context;
      const header = await headers(context.header);
      const expected = expectedFromVec(context);
      const key = await sendingKeyFromBytes(decodeHex(context.key));
      const result = await crypto.openMessage(
        decodeBytes(one.bytes),
        expected,
        header,
        key,
      );
      expectRefusal(result, one.error, one.step, one.name);
    });
  }
}

function patternContent(size: number): Uint8Array {
  const pattern = new Uint8Array(251);
  for (let i = 0; i < pattern.length; i++) pattern[i] = i;
  const out = new Uint8Array(size);
  for (let at = 0; at < size; at += pattern.length) {
    out.set(pattern.subarray(0, Math.min(pattern.length, size - at)), at);
  }
  return out;
}

function applyFileOps(stored: Uint8Array, ops: Array<[string, number]>): Uint8Array {
  let data = e2ee.copyBytes(stored);
  for (const [op, at] of ops) {
    if (op === 'cut') {
      data = data.slice(0, at);
    } else if (op === 'zeros') {
      const next = new Uint8Array(data.length + at);
      next.set(data, 0);
      data = next;
    } else if (op === 'flip') {
      data[at] ^= 1;
    } else if (op === 'swap') {
      const chunk = crypto.CHUNK_LEN + 16;
      data = e2ee.concat(
        data.subarray(0, 16),
        data.subarray(16 + chunk, 16 + 2 * chunk),
        data.subarray(16, 16 + chunk),
        data.subarray(16 + 2 * chunk),
      );
    } else {
      fail(`unknown file op ${op}`);
    }
  }
  return data;
}

async function runFile(file: FileFile, progress: FileProgress): Promise<void> {
  const storedBySize = new Map<number, Uint8Array>();
  for (const one of file.good) {
    await runCase(progress, one.name, async () => {
      const input = one.in;
      const content = patternContent(input.size);
      const random = randomOnce(
        e2ee.concat(decodeHex(input.salt), decodeHex(input.key)),
      );
      const encrypted = expectWrite(
        await crypto.encryptFile(content, random),
        one.name,
      );
      if (hex(encrypted.key) !== input.key) fail(`${one.name}: file key differs`);
      if (encrypted.stored.length !== one.out.stored) fail(`${one.name}: stored length differs`);
      if (sha256Hex(encrypted.stored) !== one.out.sha256) fail(`${one.name}: stored sha256 differs`);
      if (hex(encrypted.hash) !== one.context.hash) fail(`${one.name}: hash differs`);
      if (one.bytes !== undefined && hex(encrypted.stored) !== one.bytes) {
        fail(`${one.name}: stored bytes differ`);
      }
      const decrypted = expectGood(
        await crypto.decryptFile(
          encrypted.key,
          encrypted.hash,
          input.size,
          encrypted.stored,
        ),
        one.name,
      );
      if (hex(decrypted) !== hex(content)) fail(`${one.name}: decrypted content differs`);
      storedBySize.set(input.size, encrypted.stored);
    });
  }
  for (const one of file.bad) {
    await runCase(progress, one.name, async () => {
      const context = one.context;
      const base =
        one.bytes !== undefined
          ? decodeBytes(one.bytes)
          : storedBySize.get(context.of);
      if (base === undefined) fail(`${one.name}: no stored file for size ${context.of}`);
      const data = applyFileOps(base, context.ops);
      const key = e2ee.fileKeyFromBytes(decodeHex(context.key));
      if (key === null) fail(`${one.name}: bad file key`);
      const result = await crypto.decryptFile(
        key,
        asHashHex(context.hash),
        context.size,
        data,
      );
      expectRefusal(result, one.error, one.step, one.name);
    });
  }
}

async function runRecord(file: RecordFile, progress: FileProgress): Promise<void> {
  const lists = makeListLoader(file);
  const goodByName = new Map(file.good.map((one) => [one.name, one]));
  const recordCache = new Map<string, Promise<e2ee.Record>>();
  const readGood = (name: string): Promise<e2ee.Record> => {
    let pending = recordCache.get(name);
    if (pending === undefined) {
      const one = goodByName.get(name);
      if (one === undefined) fail(`missing record ${name}`);
      pending = (async () => {
        const previous =
          one.context.previous === null
            ? null
            : await readGood(one.context.previous);
        const resolved = await Promise.all(
          one.context.lists.map((listName) => lists(listName)),
        );
        const result = await e2ee.readRecord(decodeHex(one.bytes), {
          chat: asChat(one.context.chat),
          people: [
            asUser(one.context.people[0]),
            asUser(one.context.people[1]),
          ],
          previous,
          lists: resolved,
        });
        return expectGood(result, name);
      })();
      recordCache.set(name, pending);
    }
    return pending;
  };
  for (const one of file.good) {
    await runCase(progress, one.name, async () => {
      const record = await readGood(one.name);
      if (hex(record.hash) !== one.out.hash) fail(`${one.name}: hash differs`);
      const newest = await lists(one.out.newest);
      const switched = await e2ee.recordSwitch(record, newest);
      if (switched !== one.out.switch) fail(`${one.name}: switch differs`);
      const input = one.in;
      if (input.kind === 1 || input.kind === 2) {
        const writer = await crypto.signingKeyFromSeed(decodeHex(input.writer));
        const previous =
          one.context.previous === null
            ? null
            : await readGood(one.context.previous);
        const change: crypto.RecordChange =
          input.kind === 1
            ? {
                kind: 'on',
                people: [asUser(input.people[0]), asUser(input.people[1])],
              }
            : { kind: 'off' };
        const made = expectWrite(
          await crypto.writeRecord(
            writer,
            asUser(input.user),
            asChat(input.chat),
            previous,
            change,
            decodeHex(input.extension),
          ),
          one.name,
        );
        if (hex(made) !== one.bytes) fail(`${one.name}: written bytes differ`);
      } else {
        progress.skipped.push({
          file: 'record',
          name: one.name,
          reason: `kind ${input.kind} has no writer`,
        });
      }
    });
  }
  for (const one of file.bad) {
    await runCase(progress, one.name, async () => {
      const previous =
        one.context.previous === null
          ? null
          : await readGood(one.context.previous);
      const resolved = await Promise.all(
        one.context.lists.map((listName) => lists(listName)),
      );
      const result = await e2ee.readRecord(decodeBytes(one.bytes), {
        chat: asChat(one.context.chat),
        people: [asUser(one.context.people[0]), asUser(one.context.people[1])],
        previous,
        lists: resolved,
      });
      expectRefusal(result, one.error, one.step, one.name);
    });
  }
}

function noteChatOf(i: number): e2ee.NoteChat {
  const part = e2ee.writeU32BE(i);
  const bytes = new Uint8Array(16);
  for (let at = 0; at < 16; at += 4) bytes.set(part, at);
  const chat = e2ee.chatIdFromBytes(bytes);
  if (chat === null) fail('bad note chat');
  const hash = e2ee.hashFromBytes(sha256Bytes(part));
  if (hash === null) fail('bad note chat hash');
  return { chat, number: i + 1, hash };
}

function handoverFromInput(input: NoteIn): e2ee.Handover {
  const chats: e2ee.NoteChat[] = input.chats.map((chat) => ({
    chat: asUuid(chat.chat, 'chat') as e2ee.ChatId,
    number: chat.number,
    hash: asHashText(chat.hash),
  }));
  for (let i = 0; i < input.repeat; i++) chats.push(noteChatOf(i));
  const people: e2ee.NotePerson[] = input.people.map((person) => ({
    user: asUuid(person.user, 'user') as e2ee.UserId,
    lists: person.lists.map((list) => ({
      generation: list.generation,
      number: list.number,
      hash: asHashText(list.hash),
    })),
  }));
  return { chats, people, leftOut: input.left_out };
}

function handoverAsJson(handover: e2ee.Handover): unknown {
  return {
    chats: handover.chats.map((chat) => ({
      chat: e2ee.bytesToUuid(chat.chat),
      number: chat.number,
      hash: e2ee.bytesToBase64Url(chat.hash),
    })),
    people: handover.people.map((person) => ({
      user: e2ee.bytesToUuid(person.user),
      lists: person.lists.map((list) => ({
        generation: list.generation,
        number: list.number,
        hash: e2ee.bytesToBase64Url(list.hash),
      })),
    })),
    left_out: handover.leftOut,
  };
}

function expectedNoteJson(note: NonNullable<NoteFile['good'][number]['out']['note']>): unknown {
  for (const chat of note.chats) {
    if (chat.place !== 1) fail(`expected note chat place ${chat.place}`);
  }
  return {
    chats: note.chats.map((chat) => ({
      chat: chat.chat,
      number: chat.number,
      hash: chat.hash,
    })),
    people: note.people,
    left_out: note.left_out,
  };
}

async function runNote(file: NoteFile, progress: FileProgress): Promise<void> {
  const lists = makeListLoader(file);
  for (const one of file.good) {
    await runCase(progress, one.name, async () => {
      const context = one.context;
      let data: Uint8Array;
      if (one.in !== undefined) {
        const input = one.in;
        const writer = await crypto.signingKeyFromSeed(decodeHex(input.writer));
        const handover = handoverFromInput(input);
        const made = expectWrite(
          await crypto.writeNote(
            writer,
            await lists(input.list),
            asDevice(input.receiver),
            handover,
            randomOnce(decodeHex(input.ikm)),
          ),
          one.name,
        );
        if (one.sha256 !== undefined) {
          if (sha256Hex(made) !== one.sha256) fail(`${one.name}: sha256 differs`);
        } else if (hex(made) !== one.bytes) {
          fail(`${one.name}: written bytes differ`);
        }
        data = made;
      } else {
        progress.skipped.push({ file: 'note', name: one.name, reason: 'no writer input' });
        if (one.bytes === undefined) fail(`${one.name}: missing bytes`);
        data = decodeBytes(one.bytes);
      }
      const ownCheck = e2ee.checkSignKey(decodeHex(context.own));
      if (!ownCheck.ok) fail(`${one.name}: bad own key`);
      const secret = await crypto.sealingKeyFromSecret(decodeHex(context.secret));
      const opened = expectGood(
        await crypto.openNote(
          data,
          {
            list: await lists(context.lists[0]),
            user: asUser(context.user),
            own: ownCheck.key,
          },
          secret,
        ),
        one.name,
      );
      if (opened.handover.chats.length !== one.out.chats) fail(`${one.name}: chats count differs`);
      if (opened.handover.people.length !== one.out.people) fail(`${one.name}: people count differs`);
      if (one.out.json_length !== undefined && opened.jsonLength !== one.out.json_length) {
        fail(`${one.name}: json_length differs`);
      }
      if (one.out.note !== undefined) {
        if (!sameJson(handoverAsJson(opened.handover), expectedNoteJson(one.out.note))) {
          fail(`${one.name}: note content differs`);
        }
      }
      if (one.in !== undefined) {
        const given = handoverFromInput(one.in);
        const expectedChats = given.chats.slice(0, opened.handover.chats.length);
        const expectedPeople = given.people.slice(0, opened.handover.people.length);
        const leftOut = Math.min(given.leftOut + given.chats.length - expectedChats.length, 0xffffffff);
        if (!sameJson(handoverAsJson(opened.handover), handoverAsJson({ chats: expectedChats, people: expectedPeople, leftOut }))) {
          fail(`${one.name}: kept notes are not the start given`);
        }
      }
    });
  }
  for (const one of file.bad) {
    await runCase(progress, one.name, async () => {
      const context = one.context;
      const ownCheck = e2ee.checkSignKey(decodeHex(context.own));
      if (!ownCheck.ok) fail(`${one.name}: bad own key`);
      const secret = await crypto.sealingKeyFromSecret(decodeHex(context.secret));
      const result = await crypto.openNote(
        decodeBytes(one.bytes),
        {
          list: await lists(context.lists[0]),
          user: asUser(context.user),
          own: ownCheck.key,
        },
        secret,
      );
      expectRefusal(result, one.error, one.step, one.name);
    });
  }
}

async function runRecovery(file: RecoveryFile, progress: FileProgress): Promise<void> {
  for (const one of file.good) {
    await runCase(progress, one.name, async () => {
      const key = expectGood(await e2ee.readRecoveryKey(one.text), one.name);
      if (one.in !== undefined) {
        const input = one.in;
        if (hex(key) !== input.r) fail(`${one.name}: r differs`);
        if ((await e2ee.showRecoveryKey(key)) !== one.text) {
          fail(`${one.name}: shown text differs`);
        }
        const made = await crypto.createRecoveryKey(randomOnce(decodeHex(input.r)));
        if (hex(made.key) !== input.r) fail(`${one.name}: created r differs`);
        if (made.text !== one.text) fail(`${one.name}: created text differs`);
        const user = asUser(input.user);
        const out = one.out;
        if (hex(await e2ee.recoveryCheck(key)) !== out.check) {
          fail(`${one.name}: check differs`);
        }
        if (hex(await crypto.recoverySignSeed(key, user)) !== out.sign_seed) {
          fail(`${one.name}: sign seed differs`);
        }
        const sign = await crypto.recoverySigningKey(key, user);
        if (hex(sign.public) !== out.sign) fail(`${one.name}: sign public differs`);
        if (hex(sign.deviceId) !== out.device) fail(`${one.name}: device id differs`);
        if (hex(await crypto.recoverySealSecret(key, user)) !== out.seal_secret) {
          fail(`${one.name}: seal secret differs`);
        }
        const seal = await crypto.recoverySealingKey(key, user);
        if (hex(seal.public) !== out.seal) fail(`${one.name}: seal public differs`);
      } else {
        const out = one.out;
        if (out.r === undefined) fail(`${one.name}: missing expected r`);
        if (hex(key) !== out.r) fail(`${one.name}: r differs`);
        const made = await crypto.createRecoveryKey(randomOnce(decodeHex(out.r)));
        if (hex(made.key) !== out.r) fail(`${one.name}: created r differs`);
        if (made.text !== (await e2ee.showRecoveryKey(key))) {
          fail(`${one.name}: shown text differs`);
        }
      }
    });
  }
  for (const one of file.bad) {
    await runCase(progress, one.name, async () => {
      const result = await e2ee.readRecoveryKey(one.text);
      expectRefusal(result, one.error, one.step, one.name);
    });
  }
}

async function runScan(file: ScanFile, progress: FileProgress): Promise<void> {
  for (const one of file.good) {
    await runCase(progress, one.name, async () => {
      const sign = e2ee.checkSignKey(decodeHex(one.in.sign));
      if (!sign.ok) fail(`${one.name}: bad sign key`);
      const seal = e2ee.checkSealKey(decodeHex(one.in.seal));
      if (!seal.ok) fail(`${one.name}: bad seal key`);
      const note: e2ee.DeviceNote = { sign: sign.key, seal: seal.key };
      if (hex(e2ee.deviceNoteBytes(note)) !== one.bytes) fail(`${one.name}: bytes differ`);
      if (e2ee.deviceNoteText(note) !== one.out.text) fail(`${one.name}: text differs`);
      const readBytes = expectGood(e2ee.readDeviceNote(decodeHex(one.bytes)), one.name);
      if (hex(readBytes.sign) !== one.in.sign || hex(readBytes.seal) !== one.in.seal) {
        fail(`${one.name}: read bytes differ`);
      }
      const readText = expectGood(e2ee.readDeviceNoteText(one.out.text), one.name);
      if (hex(readText.sign) !== one.in.sign || hex(readText.seal) !== one.in.seal) {
        fail(`${one.name}: read text differs`);
      }
    });
  }
  for (const one of file.bad) {
    await runCase(progress, one.name, async () => {
      const result =
        one.text !== undefined
          ? e2ee.readDeviceNoteText(one.text)
          : e2ee.readDeviceNote(decodeBytes(one.bytes ?? ''));
      expectRefusal(result, one.error, one.step, one.name);
    });
  }
}

function sessionProof(context: SessionContextVec): {
  body: Uint8Array;
  sign: e2ee.SignKey;
  seal: e2ee.SealKey;
} {
  const sign = e2ee.checkSignKey(decodeHex(context.sign));
  if (!sign.ok) fail('bad session sign key');
  const seal = e2ee.checkSealKey(decodeHex(context.seal));
  if (!seal.ok) fail('bad session seal key');
  const sessionId = e2ee.bytesToUuid(decodeHex(context.session));
  if (sessionId === null) fail('bad session id');
  const body = e2ee.sessionProofBody(
    asUser(context.user),
    sessionId,
    context.role,
    sign.key,
    seal.key,
  );
  if (body === null) fail('no session body');
  return { body, sign: sign.key, seal: seal.key };
}

async function runSession(file: SessionFile, progress: FileProgress): Promise<void> {
  for (const one of file.good) {
    await runCase(progress, one.name, async () => {
      const { body, sign } = sessionProof(one.context);
      if (hex(body) !== one.out.body) fail(`${one.name}: body differs`);
      const writer = await crypto.signingKeyFromSeed(decodeHex(one.in.writer));
      const seal = e2ee.checkSealKey(decodeHex(one.in.seal));
      if (!seal.ok) fail(`${one.name}: bad seal key`);
      const made = expectWrite(
        await crypto.signSession(
          writer,
          asUser(one.in.user),
          one.in.session,
          one.in.role,
          seal.key,
        ),
        one.name,
      );
      if (hex(made) !== one.bytes) fail(`${one.name}: written bytes differ`);
      const read = await e2ee.verifySignature(sign, 'session', body, made);
      if (!read.ok) fail(`${one.name}: proof does not verify`);
    });
  }
  for (const one of file.bad) {
    await runCase(progress, one.name, async () => {
      const { body, sign } = sessionProof(one.context);
      const read = await e2ee.verifySignature(
        sign,
        'session',
        body,
        decodeBytes(one.bytes),
      );
      expectRefusal(
        read.ok ? read : e2ee.refused('damaged', 1, read.reason),
        one.error,
        one.step,
        one.name,
      );
    });
  }
}

export interface VectorFileResult {
  file: VectorFile;
  good: number;
  bad: number;
  passed: number;
  failures: VectorFailure[];
  skipped: VectorSkip[];
}

export interface VectorRunResult {
  files: VectorFileResult[];
  totalCases: number;
  passed: number;
  failures: VectorFailure[];
  skipped: VectorSkip[];
}

export async function runFormatVectors(
  vectors: FormatVectors,
): Promise<VectorRunResult> {
  const files: VectorFileResult[] = [];
  for (const file of VECTOR_FILES) {
    const doc = vectors[file];
    const failures: VectorFailure[] = [];
    const min = MINIMUMS[file];
    if (doc.good.length < min.good) {
      failures.push({
        file,
        name: `minimum good cases (${min.good})`,
        error: `only ${doc.good.length} good cases`,
      });
    }
    if (doc.bad.length < min.bad) {
      failures.push({
        file,
        name: `minimum bad cases (${min.bad})`,
        error: `only ${doc.bad.length} bad cases`,
      });
    }
    const progress: FileProgress = {
      file,
      passed: 0,
      failures,
      skipped: [],
    };
    if (file === 'header') await runHeader(doc as HeaderFile, progress);
    else if (file === 'seal') await runSeal(doc as SealFile, progress);
    else if (file === 'message') await runMessage(doc as MessageFile, progress);
    else if (file === 'file') await runFile(doc as FileFile, progress);
    else if (file === 'record') await runRecord(doc as RecordFile, progress);
    else if (file === 'note') await runNote(doc as NoteFile, progress);
    else if (file === 'recovery') await runRecovery(doc as RecoveryFile, progress);
    else if (file === 'scan') await runScan(doc as ScanFile, progress);
    else await runSession(doc as SessionFile, progress);
    const skippedNames = progress.skipped.map((one) => one.name);
    const pinned = WRITER_SKIPS[file] ?? [];
    if (!sameJson(skippedNames, pinned)) {
      failures.push({
        file,
        name: 'skipped writers',
        error: `skipped [${skippedNames.join('; ')}], expected [${pinned.join('; ')}]`,
      });
    }
    files.push({
      file,
      good: doc.good.length,
      bad: doc.bad.length,
      passed: progress.passed,
      failures: progress.failures,
      skipped: progress.skipped,
    });
  }
  const allFailures = files.flatMap((one) => one.failures);
  const allSkipped = files.flatMap((one) => one.skipped);
  return {
    files,
    totalCases: files.reduce((sum, one) => sum + one.good + one.bad, 0),
    passed: files.reduce((sum, one) => sum + one.passed, 0),
    failures: allFailures,
    skipped: allSkipped,
  };
}

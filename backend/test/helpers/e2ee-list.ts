/**
 * Small signing helper for the encrypted-DM e2e tests: real Ed25519 keys and
 * signed device-list entries, built with the shared reader's
 * byte helpers. Test-only; production code never signs.
 */
import {
  createCipheriv,
  createHash,
  generateKeyPairSync,
  randomBytes,
  sign as cryptoSign,
} from 'crypto';
import { e2ee } from '@semaphore-chat/shared';

const SUITE_DEVICE = 1;
const ZERO32 = new Uint8Array(32);

export function b64(bytes: Uint8Array): string {
  return e2ee.bytesToBase64Url(bytes);
}

function decodeB64(text: string): Uint8Array {
  const bytes = e2ee.base64UrlToBytes(text);
  if (bytes === null) throw new Error('bad base64url in test');
  return bytes;
}

function hashLabeled(label: e2ee.Label, ...parts: Uint8Array[]): Uint8Array {
  const input = e2ee.concat(e2ee.labelBytes(label), ...parts);
  return new Uint8Array(createHash('sha256').update(input).digest());
}

function mustUserId(userId: string): e2ee.UserId {
  const user = e2ee.userIdFromUuid(userId);
  if (user === null) throw new Error('bad user id in test');
  return user;
}

function mustUuidBytes(id: string, what: string): Uint8Array {
  const bytes = e2ee.uuidToBytes(id);
  if (bytes === null) throw new Error(`bad ${what} in test`);
  return bytes;
}

function sealKey(): Uint8Array {
  for (;;) {
    const bytes = randomBytes(32);
    if (e2ee.checkSealKey(bytes).ok) return new Uint8Array(bytes);
  }
}

export interface TestDevice {
  readonly signKey: e2ee.SignKey;
  readonly sealKey: e2ee.SealKey;
  readonly id: string;
  readonly signKeyB64: string;
  readonly sealKeyB64: string;
  signLabeled(label: e2ee.Label, message: Uint8Array): Uint8Array;
  consentFor(userId: string, identity: Uint8Array, role?: 1 | 2): Uint8Array;
  /** What POST /e2ee/devices asks for, for the session it is sent in. */
  proofFor(
    userId: string,
    sessionId: string,
    role?: 1 | 2,
    seal?: Uint8Array,
  ): Uint8Array;
}

export function createDevice(): TestDevice {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const jwk = publicKey.export({ format: 'jwk' }) as { x: string };
  const signKeyBytes = decodeB64(jwk.x);
  const signChecked = e2ee.checkSignKey(signKeyBytes);
  if (!signChecked.ok) throw new Error('generated sign key refused');
  const signKey = signChecked.key;
  const seal = sealKey();
  const sealChecked = e2ee.checkSealKey(seal);
  if (!sealChecked.ok) throw new Error('generated seal key refused');
  const id = e2ee.bytesToUuid(
    hashLabeled('device id', signKey).subarray(0, 16),
  );
  if (id === null) throw new Error('device id is not a UUID');

  const device: TestDevice = {
    signKey,
    sealKey: sealChecked.key,
    id,
    signKeyB64: b64(signKey),
    sealKeyB64: b64(sealChecked.key),
    signLabeled(label, message) {
      const signed = e2ee.concat(e2ee.labelBytes(label), message);
      return new Uint8Array(cryptoSign(null, Buffer.from(signed), privateKey));
    },
    consentFor(userId, identity, role = 1) {
      const user = e2ee.userIdFromUuid(userId);
      if (user === null) throw new Error('bad user id');
      const body = e2ee.concat(
        user,
        identity,
        new Uint8Array([role, SUITE_DEVICE]),
        signKey,
        sealChecked.key,
      );
      return device.signLabeled('join', body);
    },
    proofFor(userId, sessionId, role = 1, seal = sealChecked.key) {
      const user = e2ee.userIdFromUuid(userId);
      const session = e2ee.uuidToBytes(sessionId);
      if (user === null || session === null) throw new Error('bad id');
      // Built here on its own, as a check on the shared function
      const body = e2ee.concat(
        user,
        session,
        new Uint8Array([role, SUITE_DEVICE]),
        signKey,
        seal,
      );
      return device.signLabeled('session', body);
    },
  };
  return device;
}

export interface TestList {
  userId: string;
  generation: number;
  entries: Uint8Array[];
  bytes: Uint8Array;
  identity: Uint8Array;
  head: Uint8Array;
  number: number;
}

export interface ActiveEntry {
  device: TestDevice;
  role: 1 | 2;
  seal: Uint8Array;
}

/** A valid 81-byte sealed key for tests; the server stores it without opening. */
export function createSeal(): Uint8Array {
  return e2ee.concat(
    new Uint8Array([1]),
    sealKey(),
    new Uint8Array(randomBytes(48)),
  );
}

export function entryHash(entry: Uint8Array): Uint8Array {
  return hashLabeled('list entry hash', entry);
}

export interface TestHeaderInput {
  readonly dm: string;
  readonly user: string;
  readonly record: { readonly number: number; readonly hash: Uint8Array };
  readonly members: ReadonlyArray<{
    readonly user: string;
    readonly head: Uint8Array;
  }>;
  readonly extension?: Uint8Array;
}

export interface TestHeader {
  readonly bytes: Uint8Array;
  readonly keyRef: Uint8Array;
  readonly keyId: Uint8Array;
  readonly sendingKey: Uint8Array;
}

/** Build and sign a sending-key header for a DM. */
export function createHeader(
  writer: TestDevice,
  input: TestHeaderInput,
): TestHeader {
  const sendingKey = new Uint8Array(randomBytes(32));
  const keyId = hashLabeled('key id', sendingKey);
  const members = input.members
    .map((member) => {
      const head = e2ee.readHead(member.head);
      if (head === null) throw new Error('bad head in test');
      return { user: mustUserId(member.user), head };
    })
    .sort((a, b) => e2ee.compareBytes(a.user, b.user));
  const body = e2ee.encodeHeaderBody({
    chat: mustUuidBytes(input.dm, 'dm') as e2ee.ChatId,
    user: mustUserId(input.user),
    device: mustUuidBytes(writer.id, 'device') as e2ee.DeviceId,
    keyId: e2ee.hashFromBytes(keyId)!,
    record: {
      number: input.record.number,
      hash: e2ee.hashFromBytes(input.record.hash)!,
    },
    members,
    extension: input.extension ?? new Uint8Array(0),
  });
  const bytes = e2ee.concat(body, writer.signLabeled('sending key', body));
  return {
    bytes,
    keyRef: hashLabeled('header hash', bytes),
    keyId,
    sendingKey,
  };
}

export interface TestSealedMessageInput {
  readonly id: string;
  readonly dm: string;
  readonly user: string;
  readonly writer: TestDevice;
  readonly header: TestHeader;
  readonly revision: number;
  readonly body: e2ee.MessageBody;
  readonly nonce?: Uint8Array;
}

/**
 * Real sealed bytes: the content encoded and framed by the shared code, then
 * AES-256-GCM under the sending key and signed by the writing device.
 */
export function createSealedMessage(input: TestSealedMessageInput): Uint8Array {
  const json = e2ee.encodeMessageContent({
    kind: 'message',
    body: input.body,
  });
  const padded = json === null ? null : e2ee.padMessageContent(json);
  if (padded === null) throw new Error('test message is too long');
  const nonce = input.nonce ?? new Uint8Array(randomBytes(12));
  const prefix = e2ee.encodeMessagePrefix({
    kind: 'message',
    chat: mustUuidBytes(input.dm, 'dm') as e2ee.ChatId,
    user: mustUserId(input.user),
    device: mustUuidBytes(input.writer.id, 'device') as e2ee.DeviceId,
    message: mustUuidBytes(input.id, 'message') as e2ee.MessageId,
    revision: input.revision,
    keyRef: e2ee.hashFromBytes(input.header.keyRef)!,
    nonce,
  });
  const cipher = createCipheriv(
    'aes-256-gcm',
    Buffer.from(input.header.sendingKey),
    Buffer.from(nonce),
  );
  cipher.setAAD(Buffer.from(e2ee.messageBodyAad(prefix)));
  const ciphertext = Buffer.concat([
    cipher.update(Buffer.from(padded.padded)),
    cipher.final(),
    cipher.getAuthTag(),
  ]);
  const body = e2ee.concat(prefix, new Uint8Array(ciphertext));
  return e2ee.concat(body, input.writer.signLabeled('message', body));
}

export interface TestSealedReactionInput {
  readonly messageId: string;
  readonly dm: string;
  readonly user: string;
  readonly writer: TestDevice;
  /** Defaults to `writer`; another device makes the signature bad. */
  readonly signer?: TestDevice;
  readonly header: TestHeader;
  readonly revision: number;
  readonly emoji: string[];
  readonly nonce?: Uint8Array;
}

/** Real sealed reaction bytes: a reactions body encrypted and signed. */
export function createSealedReaction(
  input: TestSealedReactionInput,
): Uint8Array {
  const json = e2ee.encodeMessageContent({
    kind: 'reactions',
    emoji: input.emoji,
  });
  const padded = json === null ? null : e2ee.padMessageContent(json);
  if (padded === null) throw new Error('test reactions are too long');
  const nonce = input.nonce ?? new Uint8Array(randomBytes(12));
  const prefix = e2ee.encodeMessagePrefix({
    kind: 'reactions',
    chat: mustUuidBytes(input.dm, 'dm') as e2ee.ChatId,
    user: mustUserId(input.user),
    device: mustUuidBytes(input.writer.id, 'device') as e2ee.DeviceId,
    message: mustUuidBytes(input.messageId, 'message') as e2ee.MessageId,
    revision: input.revision,
    keyRef: e2ee.hashFromBytes(input.header.keyRef)!,
    nonce,
  });
  const cipher = createCipheriv(
    'aes-256-gcm',
    Buffer.from(input.header.sendingKey),
    Buffer.from(nonce),
  );
  cipher.setAAD(Buffer.from(e2ee.messageBodyAad(prefix)));
  const ciphertext = Buffer.concat([
    cipher.update(Buffer.from(padded.padded)),
    cipher.final(),
    cipher.getAuthTag(),
  ]);
  const body = e2ee.concat(prefix, new Uint8Array(ciphertext));
  return e2ee.concat(
    body,
    (input.signer ?? input.writer).signLabeled('message', body),
  );
}

export interface TestRecordInput {
  readonly dm: string;
  readonly user: string;
  readonly number: number;
  readonly previousHash: Uint8Array;
  readonly kind: 1 | 2;
  readonly members?: readonly string[];
  readonly extension?: Uint8Array;
}

/** Build and sign an on/off record for a DM. */
export function createRecord(
  writer: TestDevice,
  input: TestRecordInput,
): { bytes: Uint8Array; hash: Uint8Array } {
  const members = [...(input.members ?? [])]
    .map(mustUserId)
    .sort(e2ee.compareBytes);
  const body = e2ee.encodeRecordBody({
    kind: input.kind,
    chat: mustUuidBytes(input.dm, 'dm') as e2ee.ChatId,
    number: input.number,
    previousHash: e2ee.hashFromBytes(input.previousHash)!,
    user: mustUserId(input.user),
    device: mustUuidBytes(writer.id, 'device') as e2ee.DeviceId,
    members,
    extension: input.extension ?? new Uint8Array(0),
  });
  const bytes = e2ee.concat(body, writer.signLabeled('chat change', body));
  return { bytes, hash: hashLabeled('record hash', bytes) };
}

export interface TestNoteInput {
  readonly user: string;
  readonly receiverDeviceId: string;
  readonly entry: Uint8Array;
  readonly ciphertext?: Uint8Array;
}

/** Build and sign a handover note for `receiverDeviceId`. */
export function createNote(
  signer: TestDevice,
  input: TestNoteInput,
): Uint8Array {
  const prefix = e2ee.encodeNotePrefix({
    user: mustUserId(input.user),
    receiver: mustUuidBytes(
      input.receiverDeviceId,
      'receiver',
    ) as e2ee.DeviceId,
    signingDevice: mustUuidBytes(signer.id, 'signing device') as e2ee.DeviceId,
    entry: e2ee.hashFromBytes(input.entry)!,
  });
  const enc = sealKey();
  const ciphertext = input.ciphertext ?? new Uint8Array(randomBytes(32));
  const body = e2ee.concat(prefix, enc, ciphertext);
  return e2ee.concat(body, signer.signLabeled('handover', body));
}

export class TestListBuilder {
  readonly entries: Uint8Array[] = [];
  readonly active = new Map<string, ActiveEntry>();
  private readonly hashes: Uint8Array[] = [];
  private readonly everSign = new Set<string>();
  private readonly everSeal = new Set<string>();
  private readonly everDevice = new Set<string>();
  private identity: Uint8Array | null = null;

  constructor(
    readonly userId: string,
    readonly generation: number,
  ) {}

  first(device: TestDevice, seal: Uint8Array = device.sealKey): this {
    if (this.entries.length !== 0) throw new Error('first after entries');
    const raw = this.encode({
      kind: 1,
      role: 1,
      subject: device,
      signer: device,
      seal,
      consent: null,
    });
    this.entries.push(raw);
    this.hashes.push(hashLabeled('list entry hash', raw));
    const user = e2ee.userIdFromUuid(this.userId);
    if (user === null) throw new Error('bad user id');
    this.identity = hashLabeled('identity', user, raw);
    this.remember(device, seal);
    this.active.set(device.id, { device, role: 1, seal });
    return this;
  }

  add(
    signer: TestDevice,
    subject: TestDevice,
    role: 1 | 2 = 1,
    seal: Uint8Array = subject.sealKey,
  ): this {
    if (this.identity === null) throw new Error('add before first');
    const consent = subject.consentFor(this.userId, this.identity, role);
    const raw = this.encode({
      kind: 2,
      role,
      subject,
      signer,
      seal,
      consent,
    });
    this.entries.push(raw);
    this.hashes.push(hashLabeled('list entry hash', raw));
    this.remember(subject, seal);
    this.active.set(subject.id, { device: subject, role, seal });
    return this;
  }

  remove(signer: TestDevice, subject: TestDevice): this {
    const current = this.active.get(subject.id);
    if (!current) throw new Error('remove of inactive subject');
    const raw = this.encode({
      kind: 3,
      role: current.role,
      subject,
      signer,
      seal: current.seal,
      consent: null,
    });
    this.entries.push(raw);
    this.hashes.push(hashLabeled('list entry hash', raw));
    this.active.delete(subject.id);
    return this;
  }

  newSeal(device: TestDevice, seal: Uint8Array): this {
    const current = this.active.get(device.id);
    if (!current) throw new Error('new seal of inactive device');
    const raw = this.encode({
      kind: 4,
      role: 1,
      subject: device,
      signer: device,
      seal,
      consent: null,
    });
    this.entries.push(raw);
    this.hashes.push(hashLabeled('list entry hash', raw));
    this.remember(device, seal, true);
    this.active.set(device.id, { ...current, seal });
    return this;
  }

  build(): TestList {
    if (this.identity === null) throw new Error('list has no entries');
    const last =
      this.hashes.length === 0 ? ZERO32 : this.hashes[this.hashes.length - 1];
    return {
      userId: this.userId,
      generation: this.generation,
      entries: [...this.entries],
      bytes: e2ee.concat(...this.entries),
      identity: this.identity,
      head: e2ee.concat(
        e2ee.writeU32BE(this.generation),
        e2ee.writeU32BE(this.entries.length),
        last,
      ),
      number: this.entries.length,
    };
  }

  private remember(
    device: TestDevice,
    seal: Uint8Array,
    allowNewSeal = false,
  ): void {
    this.everSign.add(device.signKeyB64);
    this.everDevice.add(device.id);
    if (!allowNewSeal && this.everSeal.has(b64(seal))) {
      throw new Error('seal key used before');
    }
    this.everSeal.add(b64(seal));
  }

  private encode(fields: {
    kind: 1 | 2 | 3 | 4;
    role: 1 | 2;
    subject: TestDevice;
    signer: TestDevice;
    seal: Uint8Array;
    consent: Uint8Array | null;
  }): Uint8Array {
    const user = e2ee.userIdFromUuid(this.userId);
    if (user === null) throw new Error('bad user id');
    const previous =
      this.hashes.length === 0 ? ZERO32 : this.hashes[this.hashes.length - 1];
    const isAdd = fields.kind === 2;
    const length = (isAdd ? 142 + 64 : 142) + 2 + 64;
    const parts: Uint8Array[] = [
      e2ee.writeU16BE(length),
      new Uint8Array([1, fields.kind, fields.role, SUITE_DEVICE]),
      e2ee.writeU32BE(this.generation),
      e2ee.writeU32BE(this.entries.length + 1),
      previous,
      fields.subject.signKey,
      fields.seal,
      fields.signer.signKey,
    ];
    if (isAdd) {
      if (fields.consent === null) throw new Error('add needs consent');
      parts.push(fields.consent);
    }
    parts.push(e2ee.writeU16BE(0));
    const body = e2ee.concat(...parts);
    const signature = fields.signer.signLabeled(
      'list entry',
      e2ee.concat(user, body),
    );
    return e2ee.concat(body, signature);
  }
}

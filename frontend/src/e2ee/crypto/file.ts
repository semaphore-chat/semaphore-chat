/**
 * Encrypted files: `salt 16 ‖ chunks`, each chunk AES-256-GCM with nonce
 * 7 zero bytes ‖ number u32 ‖ last flag, and the SHA-256 of all stored bytes.
 * One encryption run draws its own file key and salt.
 */
import { sha256 } from '@noble/hashes/sha256';
import { e2ee } from '@semaphore-chat/shared';
import { drawBytes, type RandomSource } from './random';
import { refusedWrite, written, type ReadResult, type WriteResult } from './result';
import {
  aesGcmDecrypt,
  aesGcmEncrypt,
  hkdfSha256,
  importAesGcmKey,
  isDataError,
  isOperationError,
} from './webcrypto';

export const CHUNK_LEN = 1 << 20;
const TAG = 16;
const SALT = 16;
const NO_AAD = new Uint8Array(0);

function chunkNonce(number: number, last: boolean): Uint8Array {
  const out = new Uint8Array(12);
  out.set(e2ee.writeU32BE(number), 7);
  out[11] = last ? 1 : 0;
  return out;
}

/** The size on the server of a file of `size` bytes, or null if it cannot fit. */
export function fileLen(size: number): number | null {
  if (!Number.isSafeInteger(size) || size < 0) return null;
  const chunks = Math.max(1, Math.ceil(size / CHUNK_LEN));
  if (chunks > 0xffffffff) return null;
  const overhead = SALT + TAG * chunks;
  if (size > Number.MAX_SAFE_INTEGER - overhead) return null;
  return size + overhead;
}

async function chunkKey(rawKey: Uint8Array, salt: Uint8Array): Promise<CryptoKey> {
  const derived = await hkdfSha256(
    rawKey,
    salt,
    e2ee.labelBytes('file'),
    32,
  );
  return importAesGcmKey(derived);
}

/**
 * One call at a time: a call made while another runs is refused, and a failed
 * encryption leaves the encryptor unusable.
 */
export interface FileEncryptor {
  readonly key: e2ee.FileKey;
  readonly salt: Uint8Array;
  /** A chunk that is not the last: exactly 1 MiB. */
  chunk(plain: Uint8Array): Promise<WriteResult<Uint8Array>>;
  /** The last chunk, empty only for an empty file, and the hash of all stored bytes. */
  last(plain: Uint8Array): Promise<
    WriteResult<{ readonly ciphertext: Uint8Array; readonly hash: e2ee.Hash }>
  >;
}

/** One encryption run of one file, chunk by chunk. */
export async function createFileEncryptor(
  random?: RandomSource,
): Promise<FileEncryptor> {
  const salt = drawBytes(random, SALT);
  const keyBytes = drawBytes(random, 32);
  const key = e2ee.fileKeyFromBytes(keyBytes);
  if (key === null) throw new Error('bad file key length');
  const cipher = await chunkKey(keyBytes, salt);
  const digest = sha256.create();
  digest.update(salt);
  let number = 0;
  // False while a call runs, after a failed one and after the last chunk.
  let ready = true;

  return {
    key,
    salt,
    async chunk(plain: Uint8Array): Promise<WriteResult<Uint8Array>> {
      if (!ready || plain.length !== CHUNK_LEN || number === 0xfffffffe) {
        return refusedWrite('Chunk');
      }
      ready = false;
      const nonce = chunkNonce(number++, false);
      const out = await aesGcmEncrypt(cipher, nonce, NO_AAD, plain);
      digest.update(out);
      ready = true;
      return written(out);
    },
    async last(plain: Uint8Array): Promise<
      WriteResult<{ readonly ciphertext: Uint8Array; readonly hash: e2ee.Hash }>
    > {
      if (
        !ready ||
        plain.length > CHUNK_LEN ||
        (plain.length === 0 && number > 0)
      ) {
        return refusedWrite('Chunk');
      }
      ready = false;
      const nonce = chunkNonce(number, true);
      const ciphertext = await aesGcmEncrypt(cipher, nonce, NO_AAD, plain);
      digest.update(ciphertext);
      const hashBytes = digest.digest();
      const hash = e2ee.hashFromBytes(new Uint8Array(hashBytes));
      if (hash === null) throw new Error('bad SHA-256 length');
      return written({ ciphertext, hash });
    },
  };
}

export interface EncryptedFile {
  readonly key: e2ee.FileKey;
  readonly stored: Uint8Array;
  readonly hash: e2ee.Hash;
}

/** Encrypt a whole file: its key, the stored bytes and their hash. */
export async function encryptFile(
  content: Uint8Array,
  random?: RandomSource,
): Promise<WriteResult<EncryptedFile>> {
  const data = e2ee.copyBytes(content);
  if (fileLen(data.length) === null) return refusedWrite('Chunk');
  const encryptor = await createFileEncryptor(random);
  const parts: Uint8Array[] = [encryptor.salt];
  let offset = 0;
  while (data.length - offset > CHUNK_LEN) {
    const done = await encryptor.chunk(
      data.subarray(offset, offset + CHUNK_LEN),
    );
    if (!done.ok) return done;
    parts.push(done.value);
    offset += CHUNK_LEN;
  }
  const last = await encryptor.last(data.subarray(offset));
  if (!last.ok) return last;
  parts.push(last.value.ciphertext);
  return written({
    key: encryptor.key,
    stored: e2ee.concat(...parts),
    hash: last.value.hash,
  });
}

export interface EncryptedBlob {
  readonly key: e2ee.FileKey;
  readonly salt: Uint8Array;
  /**
   * The stored chunks in order; the return value is the hash of salt and all
   * chunks. Only once: a retry encrypts again, with a new key and salt.
   */
  chunks(): AsyncGenerator<Uint8Array, e2ee.Hash, unknown>;
}

/** Encrypt a Blob chunk by chunk, never holding the whole file in memory. */
export async function encryptBlob(
  blob: Blob,
  random?: RandomSource,
): Promise<WriteResult<EncryptedBlob>> {
  if (fileLen(blob.size) === null) return refusedWrite('Chunk');
  const encryptor = await createFileEncryptor(random);
  const salt = e2ee.copyBytes(encryptor.salt);
  const key = encryptor.key;
  let started = false;

  async function* encrypted(): AsyncGenerator<Uint8Array, e2ee.Hash, unknown> {
    const size = blob.size;
    if (size === 0) {
      const last = await encryptor.last(new Uint8Array(0));
      if (!last.ok) throw new Error(`file chunk refused: ${last.error}`);
      yield last.value.ciphertext;
      return last.value.hash;
    }
    let offset = 0;
    while (size - offset > CHUNK_LEN) {
      const slice = blob.slice(offset, offset + CHUNK_LEN);
      const plain = new Uint8Array(await slice.arrayBuffer());
      const done = await encryptor.chunk(plain);
      if (!done.ok) throw new Error(`file chunk refused: ${done.error}`);
      yield done.value;
      offset += CHUNK_LEN;
    }
    const slice = blob.slice(offset, size);
    const plain = new Uint8Array(await slice.arrayBuffer());
    const last = await encryptor.last(plain);
    if (!last.ok) throw new Error(`file chunk refused: ${last.error}`);
    yield last.value.ciphertext;
    return last.value.hash;
  }

  return written({
    key,
    salt,
    chunks() {
      if (started) throw new Error('chunks() was already called');
      started = true;
      return encrypted();
    },
  });
}

export interface FileDecryptor {
  /** The length on the server of the next chunk, or null after the last. */
  nextLength(): number | null;
  /** Step 2: the next chunk opens with its number and last flag. */
  open(chunk: Uint8Array): Promise<ReadResult<Uint8Array>>;
  /** Steps 3 and 4: every chunk was there, and they are the bytes the message names. */
  finish(): Promise<ReadResult<{ readonly ok: true }>>;
}

/**
 * Reading one file chunk by chunk. `open` and `finish` throw while another
 * `open` runs; after a chunk that did not open, the reader stays failed.
 */
export async function createFileDecryptor(
  key: e2ee.FileKey,
  hash: e2ee.Hash,
  salt: Uint8Array,
  size: number,
  stored: number,
): Promise<ReadResult<FileDecryptor>> {
  if (salt.length !== SALT || fileLen(size) !== stored) {
    return e2ee.refused('damaged', 1, 'wrong size');
  }
  const keyBytes = e2ee.copyBytes(key);
  const saltBytes = e2ee.copyBytes(salt);
  const expected = e2ee.copyBytes(hash) as e2ee.Hash;
  const cipher = await chunkKey(keyBytes, saltBytes);
  const digest = sha256.create();
  digest.update(saltBytes);
  let number = 0;
  let left = size;
  let done = false;
  let busy = false;
  let failed: e2ee.Refusal | null = null;
  let finishResult: ReadResult<{ readonly ok: true }> | null = null;

  return {
    nextLength(): number | null {
      return done ? null : Math.min(left, CHUNK_LEN) + TAG;
    },
    async open(chunk: Uint8Array): Promise<ReadResult<Uint8Array>> {
      if (busy) throw new Error('a chunk is still being opened');
      if (failed !== null) return failed;
      const wanted = done ? null : Math.min(left, CHUNK_LEN) + TAG;
      if (wanted === null || wanted !== chunk.length) {
        return e2ee.refused('damaged', 3, 'a chunk is missing or extra');
      }
      const last = left <= CHUNK_LEN;
      // What is hashed is what is opened, whatever happens to the buffer.
      const owned = e2ee.copyBytes(chunk);
      busy = true;
      let plain: Uint8Array;
      try {
        plain = await aesGcmDecrypt(
          cipher,
          chunkNonce(number, last),
          NO_AAD,
          owned,
        );
      } catch (error) {
        failed = e2ee.refused('damaged', 2, 'does not open');
        busy = false;
        if (isOperationError(error) || isDataError(error)) return failed;
        throw error;
      }
      busy = false;
      digest.update(owned);
      left -= plain.length;
      done = last;
      if (!last) number++;
      return plain;
    },
    async finish(): Promise<ReadResult<{ readonly ok: true }>> {
      if (busy) throw new Error('a chunk is still being opened');
      if (failed !== null) return failed;
      if (finishResult !== null) return finishResult;
      if (!done) {
        finishResult = e2ee.refused('damaged', 3, 'not every chunk was read');
        return finishResult;
      }
      const actual = new Uint8Array(digest.digest());
      if (!e2ee.equal(actual, expected)) {
        finishResult = e2ee.refused('damaged', 4, 'the file is not the one named');
        return finishResult;
      }
      finishResult = { ok: true };
      return finishResult;
    },
  };
}

/** Decrypt a whole file of `size` bytes with this hash: all of it, or nothing. */
export async function decryptFile(
  key: e2ee.FileKey,
  hash: e2ee.Hash,
  size: number,
  stored: Uint8Array,
): Promise<ReadResult<Uint8Array>> {
  const data = e2ee.copyBytes(stored);
  if (data.length < SALT) return e2ee.refused('damaged', 1, 'wrong size');
  const salt = data.subarray(0, SALT);
  const reader = await createFileDecryptor(
    key,
    hash,
    salt,
    size,
    data.length,
  );
  if ('outcome' in reader) return reader;
  const body = data.subarray(SALT);
  const parts: Uint8Array[] = [];
  let offset = 0;
  while (true) {
    const length = reader.nextLength();
    if (length === null) break;
    if (offset + length > body.length) {
      return e2ee.refused('damaged', 3, 'a chunk is missing or extra');
    }
    const opened = await reader.open(body.subarray(offset, offset + length));
    if ('outcome' in opened) return opened;
    parts.push(opened);
    offset += length;
  }
  const finished = await reader.finish();
  if ('outcome' in finished) return finished;
  return e2ee.concat(...parts);
}

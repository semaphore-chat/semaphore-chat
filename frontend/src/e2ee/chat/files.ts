/**
 * The files of opened encrypted messages: their refs, and the decrypted copies this tab holds, only in memory. A
 * file is read whole, checked against its size and hash, and only then given out, typed by its own bytes
 * (`fileTypes`). In the app it goes by `sealed:<message>:<file>`, which is no address on the server.
 */
import { e2ee } from '@semaphore-chat/shared';
import { getApiUrl } from '../../config/env';
import type { FileMetadata } from '../../types/message.type';
import { fetchWithSession } from '../../utils/authenticatedFetch';
import { stripBidi } from '../../utils/bidi';
import { logger } from '../../utils/logger';
import { dropSharedFile } from '../../utils/saveFile';
import { createFileDecryptor, fileLen, type FileDecryptor } from '../crypto/file';
import {
  claimedKind,
  MAX_SHOWN_PIXELS,
  OCTET_STREAM,
  pixelSize,
  plainType,
  shownKind,
  sniffMedia,
} from './fileTypes';

export type FilePart = 'file' | 'thumb';
export type SealedFileFailure = 'damaged' | 'missing' | 'network';

export class SealedFileError extends Error {
  constructor(readonly why: SealedFileFailure) {
    super(why);
    this.name = 'SealedFileError';
  }
}

export type FileState =
  | { readonly status: 'idle' }
  | { readonly status: 'loading'; readonly progress: number }
  | { readonly status: 'ready'; readonly url: string; readonly type: string }
  | { readonly status: 'failed'; readonly why: SealedFileFailure };

/** What the cache keeps beyond what is held. */
export const MAX_CACHED_BYTES = 100 * 1024 * 1024;
export const MAX_CACHED_FILES = 100;
const MAX_REFS = 5000;
export const MAX_THUMB_BYTES = 1024 * 1024;

const PREFIX = 'sealed:';
export const sealedFileId = (messageId: string, fileId: string): string => `${PREFIX}${messageId}:${fileId}`;
export const isSealedFileId = (id: string): boolean => id.startsWith(PREFIX);

interface Cached {
  readonly blob: Blob;
  readonly state: Extract<FileState, { status: 'ready' }>;
}

interface Job {
  readonly abort: AbortController;
  promise: Promise<Blob>;
}

const IDLE: FileState = { status: 'idle' };
const PARTS: readonly FilePart[] = ['file', 'thumb'];

const refs = new Map<string, e2ee.MessageFileRef>();
const ofMessage = new Map<string, readonly string[]>();
/** Oldest used first. */
const cache = new Map<string, Cached>();
const holds = new Map<string, number>();
const jobs = new Map<string, Job>();
const states = new Map<string, Extract<FileState, { status: 'loading' | 'failed' }>>();
const listeners = new Set<() => void>();

const keyOf = (id: string, part: FilePart) => `${part} ${id}`;
const notify = () => listeners.forEach((listener) => listener());

export function subscribeFiles(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The same object until something changes (`useSyncExternalStore`). */
export function fileState(id: string, part: FilePart): FileState {
  const key = keyOf(id, part);
  return cache.get(key)?.state ?? states.get(key) ?? IDLE;
}

export const refOf = (id: string): e2ee.MessageFileRef | undefined => refs.get(id);

function touch(key: string): Cached | undefined {
  const held = cache.get(key);
  if (held) {
    cache.delete(key);
    cache.set(key, held);
  }
  return held;
}

export const fileUrl = (id: string, part: FilePart): string | null => touch(keyOf(id, part))?.state.url ?? null;

/** Everything decrypted or under way of one file. */
function dropCopies(id: string): void {
  for (const part of PARTS) {
    const key = keyOf(id, part);
    jobs.get(key)?.abort.abort();
    jobs.delete(key);
    states.delete(key);
    const held = cache.get(key);
    if (held) URL.revokeObjectURL(held.state.url);
    cache.delete(key);
  }
  dropSharedFile(id);
}

const sameBytes = (a: e2ee.MessageFileRef, b: e2ee.MessageFileRef) =>
  a.id === b.id && a.key === b.key && a.hash === b.hash && a.size === b.size;

/**
 * What a message's content names, as its row holds it. A file the message no longer has is forgotten, and a file
 * named twice counts once.
 */
export function rememberFiles(messageId: string, files: readonly e2ee.MessageFileRef[]): FileMetadata[] {
  const named = new Map<string, e2ee.MessageFileRef>();
  for (const file of files) {
    const id = sealedFileId(messageId, file.id);
    if (!named.has(id)) named.set(id, file);
  }
  let dropped = false;
  for (const id of ofMessage.get(messageId) ?? []) {
    const next = named.get(id);
    if (next && refs.has(id) && sameBytes(refs.get(id)!, next)) continue;
    refs.delete(id);
    dropCopies(id);
    dropped = true;
  }
  if (named.size > 0) ofMessage.set(messageId, [...named.keys()]);
  else ofMessage.delete(messageId);
  for (const [id, file] of named) {
    refs.delete(id);
    refs.set(id, file);
  }
  while (refs.size > MAX_REFS) refs.delete(refs.keys().next().value!);
  if (dropped) notify();
  return [...named].map(([id, file]) => {
    const kind = claimedKind(file.mime);
    const boxed = kind === 'image' || kind === 'video';
    return {
      id,
      filename: stripBidi(e2ee.cleanFileName(file.name)) || 'File',
      mimeType: plainType(file.mime),
      fileType: kind === 'image' ? 'IMAGE' : kind === 'video' ? 'VIDEO' : kind === 'audio' ? 'AUDIO' : 'OTHER',
      size: file.size,
      width: boxed ? (file.width ?? null) : null,
      height: boxed ? (file.height ?? null) : null,
      hasThumbnail: !!file.thumb,
    };
  });
}

/** A removed message keeps no file. */
export function forgetFiles(messageId: string): void {
  const ids = ofMessage.get(messageId);
  if (!ids) return;
  ofMessage.delete(messageId);
  for (const id of ids) {
    refs.delete(id);
    dropCopies(id);
  }
  notify();
}

/** Sign-out: nothing decrypted stays, and nothing under way is kept. */
export function clearFiles(): void {
  for (const job of jobs.values()) job.abort.abort();
  for (const held of cache.values()) URL.revokeObjectURL(held.state.url);
  refs.clear();
  ofMessage.clear();
  cache.clear();
  jobs.clear();
  states.clear();
  holds.clear();
  dropSharedFile();
  notify();
}

/** On screen, playing or open: not dropped until every holder has released it. */
export function holdFile(id: string, part: FilePart): () => void {
  const key = keyOf(id, part);
  holds.set(key, (holds.get(key) ?? 0) + 1);
  let released = false;
  return () => {
    if (released) return;
    released = true;
    const left = (holds.get(key) ?? 1) - 1;
    if (left > 0) holds.set(key, left);
    else holds.delete(key);
  };
}

/** Oldest out past the budget, never one held, nor `added`, which its caller is about to use. */
function evict(added: string): void {
  const free = [...cache].filter(([key]) => !holds.has(key));
  let count = free.length;
  let bytes = free.reduce((sum, [, held]) => sum + held.blob.size, 0);
  for (const [key, held] of free) {
    if (count <= MAX_CACHED_FILES && bytes <= MAX_CACHED_BYTES) break;
    if (key === added) continue;
    URL.revokeObjectURL(held.state.url);
    cache.delete(key);
    count -= 1;
    bytes -= held.blob.size;
  }
}

interface Target {
  readonly id: string;
  readonly key: string;
  readonly hash: string;
  readonly size: number;
}

/** The decrypted chunks and the first of them. Never reads past what a file of this size is on the server. */
async function read(
  target: Target,
  signal: AbortSignal,
  onProgress: (progress: number) => void,
): Promise<{ parts: Blob[]; head: Uint8Array }> {
  const stored = fileLen(target.size);
  const keyBytes = e2ee.base64UrlToBytes(target.key);
  const hashBytes = e2ee.base64UrlToBytes(target.hash);
  const fileKey = keyBytes && e2ee.fileKeyFromBytes(keyBytes);
  const hash = hashBytes && e2ee.hashFromBytes(hashBytes);
  if (stored === null || !fileKey || !hash) throw new SealedFileError('damaged');

  const response = await fetchWithSession(getApiUrl(`/file/${target.id}`), { signal });
  if (!response.ok || !response.body) {
    void response.body?.cancel().catch(() => undefined);
    throw new SealedFileError([403, 404, 410].includes(response.status) ? 'missing' : 'network');
  }
  const reader = response.body.getReader();
  const parts: Blob[] = [];
  let head: Uint8Array = new Uint8Array(0);
  let decryptor: FileDecryptor | null = null;
  // First the salt, then chunk by chunk
  let block = new Uint8Array(16);
  let filled = 0;
  let total = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.length;
      if (total > stored) throw new SealedFileError('damaged');
      let at = 0;
      while (at < value.length && block.length > 0) {
        const take = Math.min(block.length - filled, value.length - at);
        block.set(value.subarray(at, at + take), filled);
        filled += take;
        at += take;
        if (filled < block.length) continue;
        if (decryptor === null) {
          const made = await createFileDecryptor(fileKey, hash, block, target.size, stored);
          if ('outcome' in made) throw new SealedFileError('damaged');
          decryptor = made;
        } else {
          const plain = await decryptor.open(block);
          if ('outcome' in plain) throw new SealedFileError('damaged');
          if (parts.length === 0) head = plain;
          parts.push(new Blob([plain as Uint8Array<ArrayBuffer>]));
        }
        block = new Uint8Array(decryptor.nextLength() ?? 0);
        filled = 0;
      }
      onProgress(total / stored);
    }
  } finally {
    void reader.cancel().catch(() => undefined);
  }
  if (total !== stored || decryptor === null || 'outcome' in (await decryptor.finish())) {
    throw new SealedFileError('damaged');
  }
  return { parts, head };
}

const drawable = (head: Uint8Array): boolean => {
  const size = pixelSize(head);
  return size !== null && size.width * size.height <= MAX_SHOWN_PIXELS;
};

async function decrypt(
  ref: e2ee.MessageFileRef,
  part: FilePart,
  signal: AbortSignal,
  onProgress: (progress: number) => void,
): Promise<Blob> {
  if (part === 'thumb') {
    const thumb = ref.thumb;
    if (!thumb || thumb.size > MAX_THUMB_BYTES) throw new SealedFileError('missing');
    const { parts, head } = await read(thumb, signal, onProgress);
    const type = sniffMedia(head)?.mime;
    if ((type !== 'image/webp' && type !== 'image/jpeg') || !drawable(head)) throw new SealedFileError('missing');
    return new Blob(parts, { type });
  }
  const { parts, head } = await read(ref, signal, onProgress);
  const { kind, blobType } = shownKind(ref.mime, head);
  return new Blob(parts, { type: kind === 'image' && !drawable(head) ? OCTET_STREAM : blobType });
}

/** The whole file or its thumbnail, decrypted and checked. Rejects with a `SealedFileError`. */
export function openFile(id: string, part: FilePart): Promise<Blob> {
  const key = keyOf(id, part);
  const held = touch(key);
  if (held) return Promise.resolve(held.blob);
  const running = jobs.get(key);
  if (running) return running.promise;
  const ref = refs.get(id);
  if (!ref) {
    states.set(key, { status: 'failed', why: 'missing' });
    notify();
    return Promise.reject(new SealedFileError('missing'));
  }

  const job: Job = { abort: new AbortController(), promise: Promise.resolve(new Blob()) };
  // False once the file was forgotten or everything cleared: nothing is kept then
  const wanted = () => jobs.get(key) === job;
  jobs.set(key, job);
  states.set(key, { status: 'loading', progress: 0 });
  notify();
  job.promise = decrypt(ref, part, job.abort.signal, (progress) => {
    if (!wanted()) return;
    states.set(key, { status: 'loading', progress });
    notify();
  }).then(
    (blob) => {
      if (!wanted()) throw new SealedFileError('missing');
      jobs.delete(key);
      states.delete(key);
      const url = URL.createObjectURL(blob);
      cache.set(key, { blob, state: { status: 'ready', url, type: blob.type } });
      evict(key);
      notify();
      return blob;
    },
    (error: unknown) => {
      const failure = error instanceof SealedFileError ? error : new SealedFileError('network');
      if (wanted()) {
        logger.warn('[e2ee] a file could not be opened', failure.why);
        jobs.delete(key);
        states.set(key, { status: 'failed', why: failure.why });
        notify();
      }
      throw failure;
    },
  );
  return job.promise;
}

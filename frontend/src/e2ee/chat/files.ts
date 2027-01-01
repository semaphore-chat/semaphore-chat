/**
 * The files of opened encrypted messages: their refs, and the decrypted copies this tab holds, only in memory. A
 * file is read whole, checked against its size and hash, and only then given out, typed by its own bytes
 * (`fileTypes`). In the app it goes by `sealed:<message>:<file>`, which is no address on the server.
 *
 * A few whole files load at a time (`atOnce`); the rest wait in order, one pressed by the person first. A load that
 * nobody waits for any more is canceled, and one with no new bytes for `STALL_MS` fails as a network failure.
 * Thumbnails are small and load at once.
 */
import { e2ee } from '@semaphore-chat/shared';
import { getApiUrl } from '../../config/env';
import type { FileMetadata } from '../../types/message.type';
import { fetchWithSession } from '../../utils/authenticatedFetch';
import { stripBidi } from '../../utils/bidi';
import { logger } from '../../utils/logger';
import { dropSharedFile } from '../../utils/saveFile';
import { CHUNK_LEN, createFileDecryptor, fileLen, type FileDecryptor } from '../crypto/file';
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
export const MAX_REFS = 5000;
export const MAX_THUMB_BYTES = 1024 * 1024;
/** How long a load may go without a new byte. */
export const STALL_MS = 30_000;

/** Whole files loading at the same time: one on a touch device. */
const atOnce = (): number =>
  typeof window !== 'undefined' && window.matchMedia?.('(pointer: coarse)').matches ? 1 : 3;

const PREFIX = 'sealed:';
export const sealedFileId = (messageId: string, fileId: string): string => `${PREFIX}${messageId}:${fileId}`;
export const isSealedFileId = (id: string): boolean => id.startsWith(PREFIX);

interface Cached {
  readonly blob: Blob;
  readonly state: Extract<FileState, { status: 'ready' }>;
}

interface Job {
  readonly abort: AbortController;
  readonly promise: Promise<Blob>;
  readonly reject: (error: SealedFileError) => void;
  /** Those who asked and have not given up; one without a signal never does. */
  waiters: number;
  press: boolean;
  /** Starts a load that waits its turn; null once started. */
  start: (() => void) | null;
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
/** Whole files waiting their turn: pressed ones first, each group in the order asked. */
const queue: Job[] = [];
let running = 0;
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

/** Ends the load under way or waiting, if there is one. */
function stop(key: string): void {
  const job = jobs.get(key);
  if (!job) return;
  jobs.delete(key);
  states.delete(key);
  job.abort.abort();
  if (!job.start) return;
  job.start = null;
  queue.splice(queue.indexOf(job), 1);
  job.reject(new SealedFileError('missing'));
}

function enqueue(job: Job): void {
  const behind = job.press ? queue.findIndex((other) => !other.press) : -1;
  if (behind < 0) queue.push(job);
  else queue.splice(behind, 0, job);
}

function pump(): void {
  while (queue.length > 0 && running < atOnce()) {
    const job = queue.shift()!;
    const start = job.start!;
    job.start = null;
    running += 1;
    start();
  }
}

/** The person asked for it: it goes ahead of what loads by itself. */
export function hurryFile(id: string, part: FilePart): void {
  const job = jobs.get(keyOf(id, part));
  if (!job?.start || job.press) return;
  job.press = true;
  queue.splice(queue.indexOf(job), 1);
  enqueue(job);
}

/** Everything decrypted or under way of one file. */
function dropCopies(id: string): void {
  for (const part of PARTS) {
    const key = keyOf(id, part);
    stop(key);
    states.delete(key);
    const held = cache.get(key);
    if (held) URL.revokeObjectURL(held.state.url);
    cache.delete(key);
  }
  dropSharedFile(id);
}

type Bytes = Pick<e2ee.MessageFileRef, 'id' | 'key' | 'hash' | 'size'>;
const sameBytes = (a: Bytes | undefined, b: Bytes | undefined) =>
  a?.id === b?.id && a?.key === b?.key && a?.hash === b?.hash && a?.size === b?.size;

/** Whether what was decrypted of `a` is still right for `b`: its thumbnail and its type are part of it. */
const sameFile = (a: e2ee.MessageFileRef, b: e2ee.MessageFileRef) =>
  sameBytes(a, b) && sameBytes(a.thumb, b.thumb) && plainType(a.mime) === plainType(b.mime);

/** The oldest refs out past the limit, never one of a file that is on screen. */
function trimRefs(): void {
  if (refs.size <= MAX_REFS) return;
  for (const id of refs.keys()) {
    if (PARTS.some((part) => holds.has(keyOf(id, part)))) continue;
    refs.delete(id);
    if (refs.size <= MAX_REFS) return;
  }
}

/** A row that is shown puts back the refs it holds, where the limit has dropped them. */
export function keepFiles(messageId: string, files: readonly e2ee.MessageFileRef[]): void {
  const ids = new Set(ofMessage.get(messageId));
  for (const file of files) {
    const id = sealedFileId(messageId, file.id);
    ids.add(id);
    if (!refs.has(id)) refs.set(id, file);
  }
  if (ids.size > 0) ofMessage.set(messageId, [...ids]);
  trimRefs();
}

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
    if (next && refs.has(id) && sameFile(refs.get(id)!, next)) continue;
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
  trimRefs();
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

/**
 * A file this tab just sent, from its own copy: it is not downloaded again. `plain` is the picked file or the
 * thumbnail made of it. Nothing is kept once the message is forgotten or everything cleared.
 */
export async function keepSent(id: string, part: FilePart, plain: Blob): Promise<void> {
  const ref = refs.get(id);
  if (!ref) return;
  let type = plain.type;
  if (part === 'file') {
    const head = new Uint8Array(await plain.slice(0, CHUNK_LEN).arrayBuffer());
    const { kind, blobType } = shownKind(ref.mime, head);
    type = kind === 'image' && !drawable(head) ? OCTET_STREAM : blobType;
  }
  const key = keyOf(id, part);
  if (refs.get(id) !== ref || cache.has(key) || jobs.has(key)) return;
  const blob = plain.slice(0, plain.size, type);
  states.delete(key);
  cache.set(key, { blob, state: { status: 'ready', url: URL.createObjectURL(blob), type } });
  evict(key);
  notify();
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
  for (const key of [...jobs.keys()]) stop(key);
  for (const held of cache.values()) URL.revokeObjectURL(held.state.url);
  refs.clear();
  ofMessage.clear();
  cache.clear();
  states.clear();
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
    else {
      holds.delete(key);
      // After the commit: a holder that takes its place keeps the file
      queueMicrotask(() => evict());
    }
  };
}

/** Oldest out past the budget, never one held, nor `added`, which its caller is about to use. */
function evict(added?: string): void {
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

/** `work`, unless `signal` aborts first or nothing comes of it for `STALL_MS`. */
function unstalled<T>(work: Promise<T>, signal: AbortSignal): Promise<T> {
  return new Promise((resolve, reject) => {
    const giveUp = () => reject(new SealedFileError('network'));
    const timer = setTimeout(giveUp, STALL_MS);
    signal.addEventListener('abort', giveUp, { once: true });
    if (signal.aborted) giveUp();
    void work.then(resolve, reject).finally(() => {
      clearTimeout(timer);
      signal.removeEventListener('abort', giveUp);
    });
  });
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

  const response = await unstalled(fetchWithSession(getApiUrl(`/file/${target.id}`), { signal }), signal);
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
      const { done, value } = await unstalled(reader.read(), signal);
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

/** One more waiter on `job`; the load is canceled once the last one has given up. */
function join(key: string, job: Job, signal: AbortSignal | undefined): Promise<Blob> {
  job.waiters += 1;
  if (!signal) return job.promise;
  return new Promise((resolve, reject) => {
    const leave = () => {
      reject(new SealedFileError('missing'));
      job.waiters -= 1;
      if (job.waiters > 0 || jobs.get(key) !== job) return;
      stop(key);
      notify();
    };
    signal.addEventListener('abort', leave, { once: true });
    void job.promise.then(resolve, reject).finally(() => signal.removeEventListener('abort', leave));
  });
}

interface OpenOptions {
  /** Aborted when the caller no longer waits. */
  readonly signal?: AbortSignal;
  /** The person asked for it. */
  readonly press?: boolean;
}

/** The whole file or its thumbnail, decrypted and checked. Rejects with a `SealedFileError`. */
export function openFile(id: string, part: FilePart, { signal, press = false }: OpenOptions = {}): Promise<Blob> {
  if (signal?.aborted) return Promise.reject(new SealedFileError('missing'));
  const key = keyOf(id, part);
  const held = touch(key);
  if (held) return Promise.resolve(held.blob);
  const under = jobs.get(key);
  if (under) {
    if (press) hurryFile(id, part);
    return join(key, under, signal);
  }
  const ref = refs.get(id);
  // Nothing is noted down: the file opens once its ref is here again
  if (!ref) return Promise.reject(new SealedFileError('missing'));

  let resolve!: (blob: Blob) => void;
  let reject!: (error: SealedFileError) => void;
  const promise = new Promise<Blob>((done, failed) => {
    resolve = done;
    reject = failed;
  });
  const job: Job = { abort: new AbortController(), promise, reject, waiters: 0, press, start: null };
  // False once the file was forgotten, canceled or everything cleared: nothing is kept then
  const wanted = () => jobs.get(key) === job;
  const load = async () => {
    try {
      const blob = await decrypt(ref, part, job.abort.signal, (progress) => {
        if (!wanted()) return;
        states.set(key, { status: 'loading', progress });
        notify();
      });
      if (!wanted()) throw new SealedFileError('missing');
      jobs.delete(key);
      states.delete(key);
      const url = URL.createObjectURL(blob);
      cache.set(key, { blob, state: { status: 'ready', url, type: blob.type } });
      evict(key);
      // Once the caller has it: one past the budget by itself stays only while held
      queueMicrotask(() => evict());
      notify();
      resolve(blob);
    } catch (error) {
      const failure = error instanceof SealedFileError ? error : new SealedFileError('network');
      if (!wanted()) {
        reject(new SealedFileError('missing'));
        return;
      }
      logger.warn('[e2ee] a file could not be opened', failure.why);
      job.abort.abort();
      jobs.delete(key);
      states.set(key, { status: 'failed', why: failure.why });
      notify();
      reject(failure);
    }
  };
  jobs.set(key, job);
  states.set(key, { status: 'loading', progress: 0 });
  const result = join(key, job, signal);
  if (part === 'thumb') void load();
  else {
    job.start = () =>
      void load().finally(() => {
        running -= 1;
        pump();
      });
    enqueue(job);
    pump();
  }
  notify();
  return result;
}

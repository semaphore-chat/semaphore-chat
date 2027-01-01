/**
 * Sending a file of an encrypted message: it is encrypted in chunks here and only the encrypted bytes are uploaded,
 * under a fixed name and type. What the server can't see (name, type, size, keys) is in the ref this gives back,
 * which goes inside the sealed message. Every run draws new keys and salts, so a retry starts over.
 *
 * Never logged: names, content, keys.
 */
import { e2ee } from '@semaphore-chat/shared';
import { uploadFileWithProgress, UploadAbortedError } from '../../utils/uploadFileWithProgress';
import { CHUNK_LEN, createFileEncryptor, fileLen } from '../crypto/file';
import { MAX_THUMB_BYTES } from './files';
import { claimedKind, OCTET_STREAM } from './fileTypes';

/** The longest side of a thumbnail. */
export const THUMB_SIDE = 640;
/** A picture this small on both counts stands for itself. */
export const SMALL_PICTURE_BYTES = 200 * 1024;
export const THUMB_TIMEOUT_MS = 5_000;
/** Files encrypted and uploaded at the same time. */
export const UPLOADS_AT_ONCE = 2;
/** An upload that makes no progress for this long has failed. */
export const STALL_MS = 60_000;
/** All of it is sent: how long the server may take to store it, as long as the web server waits for that. */
export const STORE_MS = 10 * 60_000;

/** The picked file can't be read here any more (moved, changed or not allowed). */
export class FileReadError extends Error {
  constructor() {
    super('the file could not be read');
    this.name = 'FileReadError';
  }
}

/** Files picked for an encrypted chat: they never go anywhere readable. */
const bound = new WeakSet<File>();
export function bindFiles(files: readonly File[]): void {
  for (const file of files) bound.add(file);
}
export const isBound = (file: File): boolean => bound.has(file);

export interface Thumb {
  readonly blob: Blob;
  readonly width: number;
  readonly height: number;
}

/** A picture's or video's own size, and a thumbnail where one is of use. */
export interface Drawn {
  readonly width: number;
  readonly height: number;
  readonly thumb: Thumb | null;
}

const toBlob = (canvas: HTMLCanvasElement, type: string) =>
  new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, type, 0.8));

async function draw(source: CanvasImageSource, width: number, height: number): Promise<Thumb | null> {
  const scale = Math.min(1, THUMB_SIDE / Math.max(width, height));
  const canvas = document.createElement('canvas');
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  const context = canvas.getContext('2d');
  if (!context) return null;
  context.drawImage(source, 0, 0, canvas.width, canvas.height);
  let blob = await toBlob(canvas, 'image/webp');
  if (blob?.type !== 'image/webp') {
    // No WebP here: JPEG has no see-through parts, so they become white
    context.globalCompositeOperation = 'destination-over';
    context.fillStyle = 'white';
    context.fillRect(0, 0, canvas.width, canvas.height);
    blob = await toBlob(canvas, 'image/jpeg');
    if (blob?.type !== 'image/jpeg') return null;
  }
  return blob.size <= MAX_THUMB_BYTES ? { blob, width: canvas.width, height: canvas.height } : null;
}

async function drawPicture(file: File, url: string): Promise<Drawn | null> {
  const image = new Image();
  image.src = url;
  await image.decode();
  const { naturalWidth: width, naturalHeight: height } = image;
  if (!width || !height) return null;
  const needless = Math.max(width, height) <= THUMB_SIDE && file.size < SMALL_PICTURE_BYTES;
  return { width, height, thumb: needless ? null : await draw(image, width, height) };
}

const once = (video: HTMLVideoElement, name: string) =>
  new Promise<void>((resolve, reject) => {
    video.addEventListener(name, () => resolve(), { once: true });
    video.addEventListener('error', () => reject(new Error('not a video this browser plays')), { once: true });
  });

async function drawVideo(url: string, video: HTMLVideoElement): Promise<Drawn | null> {
  video.muted = true;
  video.playsInline = true;
  video.preload = 'auto';
  const loaded = once(video, 'loadeddata');
  video.src = url;
  video.load();
  await loaded;
  const { videoWidth: width, videoHeight: height } = video;
  if (!width || !height) return null;
  // A little way in: the very first frame is often black
  const at = Number.isFinite(video.duration) ? Math.min(0.5, video.duration / 2) : 0;
  if (at > 0) {
    const sought = once(video, 'seeked');
    video.currentTime = at;
    await sought;
  }
  return { width, height, thumb: await draw(video, width, height) };
}

/** Null where the file is no picture or video, or can't be drawn: it is sent without. */
export async function makeThumb(file: File): Promise<Drawn | null> {
  const kind = claimedKind(file.type);
  if (kind !== 'image' && kind !== 'video') return null;
  let url: string | null = null;
  let video: HTMLVideoElement | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    url = URL.createObjectURL(file);
    const late = new Promise<null>((resolve) => {
      timer = setTimeout(() => resolve(null), THUMB_TIMEOUT_MS);
    });
    if (kind === 'video') video = document.createElement('video');
    const drawn = video ? drawVideo(url, video) : drawPicture(file, url);
    return await Promise.race([drawn.catch(() => null), late]);
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
    // Lets go of the file
    video?.removeAttribute('src');
    video?.load();
    if (url !== null) URL.revokeObjectURL(url);
  }
}

let running = 0;
const waiting: (() => void)[] = [];

/** Waits for one of the places; a canceled wait takes none. */
function take(signal: AbortSignal): Promise<() => void> {
  const release = () => {
    const next = waiting.shift();
    if (next) next();
    else running -= 1;
  };
  if (signal.aborted) return Promise.reject(new UploadAbortedError());
  if (running < UPLOADS_AT_ONCE) {
    running += 1;
    return Promise.resolve(release);
  }
  return new Promise((resolve, reject) => {
    const start = () => {
      signal.removeEventListener('abort', leave);
      resolve(release);
    };
    const leave = () => {
      waiting.splice(waiting.indexOf(start), 1);
      reject(new UploadAbortedError());
    };
    waiting.push(start);
    signal.addEventListener('abort', leave, { once: true });
  });
}

const alive = (signal: AbortSignal) => {
  if (signal.aborted) throw new UploadAbortedError();
};

interface Sealed {
  readonly stored: File;
  readonly key: string;
  readonly hash: string;
}

/** The file as it is stored, one chunk in memory at a time. */
async function encrypt(plain: Blob, signal: AbortSignal): Promise<Sealed> {
  if (fileLen(plain.size) === null) throw new Error('the file is too large');
  const encryptor = await createFileEncryptor();
  const parts: Blob[] = [new Blob([encryptor.salt as Uint8Array<ArrayBuffer>])];
  let offset = 0;
  for (;;) {
    alive(signal);
    const last = plain.size - offset <= CHUNK_LEN;
    let chunk: Uint8Array;
    try {
      chunk = new Uint8Array(await plain.slice(offset, offset + CHUNK_LEN).arrayBuffer());
    } catch {
      throw new FileReadError();
    }
    // A file that became shorter reads as less, without an error
    if (chunk.length !== Math.min(CHUNK_LEN, plain.size - offset)) throw new FileReadError();
    if (!last) {
      const done = await encryptor.chunk(chunk);
      if (!done.ok) throw new Error('a chunk could not be encrypted');
      parts.push(new Blob([done.value as Uint8Array<ArrayBuffer>]));
      offset += CHUNK_LEN;
      continue;
    }
    const done = await encryptor.last(chunk);
    if (!done.ok) throw new Error('a chunk could not be encrypted');
    parts.push(new Blob([done.value.ciphertext as Uint8Array<ArrayBuffer>]));
    alive(signal);
    return {
      stored: new File(parts, 'file', { type: OCTET_STREAM }),
      key: e2ee.bytesToBase64Url(encryptor.key),
      hash: e2ee.bytesToBase64Url(done.value.hash),
    };
  }
}

export interface UploadSealedOptions {
  onState(state: 'encrypting' | 'uploading'): void;
  /** 0..1, over the file and its thumbnail. */
  onProgress(fraction: number): void;
  signal: AbortSignal;
}

export interface SealedUpload {
  readonly ref: e2ee.MessageFileRef;
  /** The thumbnail made, for the sender's own cache. */
  readonly thumb: Blob | null;
}

async function store(sealed: Sealed, signal: AbortSignal, onProgress?: (fraction: number) => void): Promise<string> {
  const stalled = new AbortController();
  const cancel = () => stalled.abort();
  signal.addEventListener('abort', cancel);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const restart = (fraction = 0) => {
    clearTimeout(timer);
    timer = setTimeout(cancel, fraction < 1 ? STALL_MS : STORE_MS);
  };
  try {
    alive(signal);
    restart();
    const { id } = await uploadFileWithProgress(sealed.stored, {
      resourceType: 'ENCRYPTED_ATTACHMENT',
      signal: stalled.signal,
      onProgress: (fraction) => {
        restart(fraction);
        onProgress?.(fraction);
      },
    });
    // The message names it by this: anything but a UUID would only be refused when it is sealed
    if (!e2ee.isUuidText(id)) throw new Error('Network error while uploading');
    return id;
  } catch (error) {
    if (error instanceof UploadAbortedError && !signal.aborted) throw new Error('Network error while uploading', { cause: error });
    throw error;
  } finally {
    clearTimeout(timer);
    signal.removeEventListener('abort', cancel);
  }
}

/** Encrypts and uploads one file and its thumbnail. */
export async function uploadSealed(file: File, { onState, onProgress, signal }: UploadSealedOptions): Promise<SealedUpload> {
  const release = await take(signal);
  try {
    onState('encrypting');
    const drawn = await makeThumb(file);
    alive(signal);
    const thumb = drawn?.thumb ? await encrypt(drawn.thumb.blob, signal) : null;
    const whole = await encrypt(file, signal);
    onState('uploading');
    const thumbId = thumb && (await store(thumb, signal));
    const id = await store(whole, signal, onProgress);
    const ref: e2ee.MessageFileRef = {
      id,
      key: whole.key,
      hash: whole.hash,
      name: e2ee.cleanFileName(file.name),
      mime: file.type || OCTET_STREAM,
      size: file.size,
      ...(drawn ? { width: drawn.width, height: drawn.height } : {}),
      ...(thumb && thumbId
        ? { thumb: { id: thumbId, key: thumb.key, hash: thumb.hash, size: drawn!.thumb!.blob.size } }
        : {}),
    };
    return { ref, thumb: drawn?.thumb?.blob ?? null };
  } finally {
    release();
  }
}

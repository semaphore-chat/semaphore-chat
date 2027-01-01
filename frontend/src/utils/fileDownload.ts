/**
 * A file handed to the browser by its own address, so a large one is never held in memory: the
 * browser's download and media players authorize it with the httpOnly `access_token` cookie (nothing
 * secret goes in the address). Because neither can renew a session or say why it failed, the file is
 * first asked for by one byte, with that same cookie.
 */
import { getApiUrl } from '../config/env';
import { isSealedFileId } from '../e2ee/chat/files';
import { downloadBlob } from './format';
import { refreshSessionWithRetry } from './tokenService';

/** How often a rate-limited ask is repeated, and the longest it waits each time. */
export const MAX_RATE_LIMIT_WAITS = 3;
export const MAX_RATE_LIMIT_WAIT_MS = 60_000;
/**
 * A busy answer (503: the bundled nginx's own rate limit, which names no time) is waited out briefly: half a second,
 * doubled each time, never longer than the cap.
 */
export const MAX_BUSY_WAITS = 3;
export const BUSY_WAIT_MS = 500;
export const MAX_BUSY_WAIT_MS = 5_000;

/** The longest of `Retry-After` and the named throttlers' `Retry-After-<name>`, in ms. */
export function retryAfterMs(headers: Headers): number | null {
  let longest: number | null = null;
  headers.forEach((value, name) => {
    if (name !== 'retry-after' && !name.startsWith('retry-after-')) return;
    const seconds = Number(value.trim());
    if (value.trim() !== '' && Number.isFinite(seconds) && seconds >= 0) {
      longest = Math.max(longest ?? 0, seconds * 1000);
    }
  });
  return longest;
}

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/**
 * Resolves once the browser can read the file by its address: an expired cookie is renewed, a
 * rate limit or a busy server is waited out. Throws when the file cannot be read.
 */
export async function ensureFileReachable(fileId: string): Promise<void> {
  if (isSealedFileId(fileId)) throw new Error('A file of an encrypted message has no address');
  let refreshed = false;
  let waits = 0;
  let busyWaits = 0;
  for (;;) {
    // No Authorization header on purpose: the cookie is what the download will send.
    const response = await fetch(getApiUrl(`/file/${fileId}`), { headers: { Range: 'bytes=0-0' } });
    void response.body?.cancel().catch(() => undefined);
    // 416: an empty file has no first byte; it is there all the same.
    if (response.ok || response.status === 416) return;
    if (response.status === 401 && !refreshed) {
      refreshed = true;
      if ((await refreshSessionWithRetry()).status === 'refreshed') continue;
    }
    if (response.status === 429 && waits < MAX_RATE_LIMIT_WAITS) {
      waits += 1;
      await wait(Math.min(retryAfterMs(response.headers) ?? 1000, MAX_RATE_LIMIT_WAIT_MS));
      continue;
    }
    if (response.status === 503 && busyWaits < MAX_BUSY_WAITS) {
      await wait(Math.min(retryAfterMs(response.headers) ?? BUSY_WAIT_MS * 2 ** busyWaits, MAX_BUSY_WAIT_MS));
      busyWaits += 1;
      continue;
    }
    throw new Error(`Failed to reach file: ${response.status}`);
  }
}

/** Hands the file to the browser's own download, under its name (in its download bar, not memory). */
export async function saveFile(fileId: string, name: string): Promise<void> {
  await ensureFileReachable(fileId);
  downloadBlob(getApiUrl(`/file/${fileId}?download=1`), name);
}

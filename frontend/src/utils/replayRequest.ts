/**
 * Replay request helpers shared by the replay UI (download, clip, preview).
 *
 * - 503 "Replay is busy": the server had no free slot to copy the replay in
 *   time and says when to come back with `Retry-After`. The UI shows the
 *   message and tries once more after that.
 * - 422 `REPLAY_UNSUPPORTED_CODEC`: the share isn't H.264 (an old client
 *   published it, or a browser that can't encode H.264), so replay can't use
 *   it.
 * - The replay's file type follows the response's Content-Type: a preview or
 *   download can be MP4 (H.264 shares) or WebM (VP8 shares).
 */
import { getErrorMessage } from './format';

export const REPLAY_UNSUPPORTED_CODEC = 'REPLAY_UNSUPPORTED_CODEC';
export const REPLAY_UNSUPPORTED_CODEC_MESSAGE =
  'Replay needs an H.264 screen share. Update the app, or use a browser that can send H.264.';
export const REPLAY_BUSY_MESSAGE = 'Replay is busy, try again in a moment.';

const DEFAULT_RETRY_AFTER_MS = 10_000;
const MAX_RETRY_AFTER_MS = 60_000;

/** A replay response that wasn't OK, with its parsed JSON body (if any). */
export class ReplayHttpError extends Error {
  constructor(
    readonly status: number,
    readonly body: unknown,
  ) {
    super(`Replay request failed: ${status}`);
    this.name = 'ReplayHttpError';
  }

  static async from(response: Response): Promise<ReplayHttpError> {
    const body: unknown = await response.json().catch(() => null);
    return new ReplayHttpError(response.status, body);
  }
}

/**
 * `Retry-After` in milliseconds: seconds or an HTTP date, held between 1 s and
 * a minute; 10 s when it is missing or unreadable.
 */
export function retryAfterMs(header: string | null, now = Date.now()): number {
  if (header) {
    const value = header.trim();
    let ms = NaN;
    if (/^\d+$/.test(value)) {
      ms = Number(value) * 1000;
    } else {
      const date = Date.parse(value);
      if (!Number.isNaN(date)) ms = date - now;
    }
    if (Number.isFinite(ms)) return Math.min(MAX_RETRY_AFTER_MS, Math.max(1000, ms));
  }
  return DEFAULT_RETRY_AFTER_MS;
}

function abortError(): DOMException {
  return new DOMException('The replay request was cancelled.', 'AbortError');
}

/** Waits `ms`, or rejects with an AbortError as soon as `signal` aborts. */
export function abortableDelay(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise<void>((resolve, reject) => {
    if (signal?.aborted) {
      reject(abortError());
      return;
    }
    const onAbort = () => {
      clearTimeout(timer);
      reject(abortError());
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

/** Whether `err` is a cancelled request or wait (the dialog was closed). */
export function isAbortError(err: unknown): boolean {
  return !!err && typeof err === 'object' && (err as { name?: unknown }).name === 'AbortError';
}

export interface ReplayRetryOptions {
  /** Cancels the wait and the retry (the dialog closed). */
  signal?: AbortSignal;
  /** For tests: how to wait. */
  wait?: (ms: number, signal?: AbortSignal) => Promise<void>;
}

/**
 * Runs `attempt`; when its response is a 503, calls `onBusy` with the busy
 * message, waits for `Retry-After` and runs it once more. The second result is
 * returned whatever it is. An abort of `signal` during the wait rejects with
 * an AbortError and nothing is retried.
 */
export async function retryOnceIfReplayBusy<R>(
  attempt: () => Promise<R>,
  responseOf: (result: R) => Response | undefined,
  onBusy: (message: string) => void,
  { signal, wait = abortableDelay }: ReplayRetryOptions = {},
): Promise<R> {
  const first = await attempt();
  const response = responseOf(first);
  if (response?.status !== 503) return first;
  if (signal?.aborted) throw abortError();
  onBusy(REPLAY_BUSY_MESSAGE);
  await wait(retryAfterMs(response.headers.get('Retry-After')), signal);
  if (signal?.aborted) throw abortError();
  return attempt();
}

/**
 * A generated-client call (fields response style, not throwing) with the busy
 * retry: resolves with its data, or throws its parsed error body.
 */
export async function callReplayApi<T>(
  call: () => Promise<{ data?: T; error?: unknown; response?: Response }>,
  onBusy: (message: string) => void,
  options?: ReplayRetryOptions,
): Promise<T> {
  const result = await retryOnceIfReplayBusy(call, (r) => r.response, onBusy, options);
  if (!result.response?.ok) {
    throw result.error ?? new ReplayHttpError(result.response?.status ?? 0, null);
  }
  return result.data as T;
}

function errorBody(err: unknown): unknown {
  if (err instanceof ReplayHttpError) return err.body;
  if (err && typeof err === 'object' && 'data' in err) return (err as { data: unknown }).data;
  return err;
}

/** Whether `err` is the server's "this share's codec can't be replayed". */
export function isReplayUnsupportedCodec(err: unknown): boolean {
  const body = errorBody(err) ?? err;
  return (
    !!body &&
    typeof body === 'object' &&
    (body as { errorCode?: unknown }).errorCode === REPLAY_UNSUPPORTED_CODEC
  );
}

/** The message to show for a failed replay request. */
export function replayErrorMessage(err: unknown, fallback: string): string {
  if (isReplayUnsupportedCodec(err)) return REPLAY_UNSUPPORTED_CODEC_MESSAGE;
  if (err instanceof ReplayHttpError) {
    if (err.status === 503) return getErrorMessage(err.body, REPLAY_BUSY_MESSAGE);
    return fallback;
  }
  const status = (errorBody(err) as { statusCode?: unknown } | null)?.statusCode;
  if (status === 503) return getErrorMessage(err, REPLAY_BUSY_MESSAGE);
  return getErrorMessage(err, fallback);
}

const EXTENSIONS: Record<string, string> = {
  'video/mp4': 'mp4',
  'video/webm': 'webm',
  'video/x-matroska': 'mkv',
  'video/quicktime': 'mov',
};

/** The file extension for a replay response's Content-Type (MP4 if unknown). */
export function replayFileExtension(contentType: string | null): string {
  const type = (contentType ?? '').split(';')[0].trim().toLowerCase();
  return EXTENSIONS[type] ?? 'mp4';
}

import { describe, it, expect, vi } from 'vitest';
import {
  abortableDelay,
  callReplayApi,
  isAbortError,
  isReplayUnsupportedCodec,
  REPLAY_BUSY_MESSAGE,
  REPLAY_UNSUPPORTED_CODEC_MESSAGE,
  ReplayHttpError,
  replayErrorMessage,
  replayFileExtension,
  retryAfterMs,
  retryOnceIfReplayBusy,
} from '../../utils/replayRequest';

const busy = (retryAfter?: string) =>
  new Response(JSON.stringify({ statusCode: 503, message: REPLAY_BUSY_MESSAGE }), {
    status: 503,
    headers: retryAfter ? { 'Retry-After': retryAfter } : {},
  });

describe('retryAfterMs', () => {
  it('reads seconds', () => {
    expect(retryAfterMs('10')).toBe(10_000);
    expect(retryAfterMs(' 3 ')).toBe(3_000);
  });
  it('reads an HTTP date', () => {
    const now = Date.parse('2026-12-06T12:00:00Z');
    expect(retryAfterMs('Sun, 06 Dec 2026 12:00:05 GMT', now)).toBe(5_000);
  });
  it('holds it between 1 s and a minute', () => {
    expect(retryAfterMs('0')).toBe(1_000);
    expect(retryAfterMs('3600')).toBe(60_000);
  });
  it('defaults to 10 s', () => {
    expect(retryAfterMs(null)).toBe(10_000);
    expect(retryAfterMs('soon')).toBe(10_000);
  });
});

describe('retryOnceIfReplayBusy', () => {
  it('returns a non-busy response without waiting', async () => {
    const ok = new Response('x');
    const wait = vi.fn(async () => {});
    const onBusy = vi.fn();
    expect(await retryOnceIfReplayBusy(async () => ok, (r) => r, onBusy, { wait })).toBe(ok);
    expect(wait).not.toHaveBeenCalled();
    expect(onBusy).not.toHaveBeenCalled();
  });

  it('on a 503 tells the user, waits Retry-After and tries exactly once more', async () => {
    const ok = new Response('x');
    const attempt = vi.fn().mockResolvedValueOnce(busy('7')).mockResolvedValueOnce(ok);
    const wait = vi.fn(async () => {});
    const onBusy = vi.fn();
    expect(await retryOnceIfReplayBusy(attempt, (r: Response) => r, onBusy, { wait })).toBe(ok);
    expect(onBusy).toHaveBeenCalledWith(REPLAY_BUSY_MESSAGE);
    expect(wait).toHaveBeenCalledWith(7_000, undefined);
    expect(attempt).toHaveBeenCalledTimes(2);
  });

  it('returns the second 503 rather than retrying again', async () => {
    const second = busy('1');
    const attempt = vi.fn().mockResolvedValueOnce(busy('1')).mockResolvedValueOnce(second);
    const result = await retryOnceIfReplayBusy(attempt, (r: Response) => r, vi.fn(), { wait: async () => {} });
    expect(result).toBe(second);
    expect(attempt).toHaveBeenCalledTimes(2);
  });
});

describe('cancelling the busy wait', () => {
  it('rejects with an AbortError and never retries when aborted during the wait', async () => {
    const controller = new AbortController();
    const attempt = vi.fn().mockResolvedValue(busy('30'));
    const pending = retryOnceIfReplayBusy(attempt, (r: Response) => r, vi.fn(), { signal: controller.signal });
    controller.abort();
    const err = await pending.catch((e: unknown) => e);
    expect(isAbortError(err)).toBe(true);
    expect(attempt).toHaveBeenCalledTimes(1);
  });

  it('abortableDelay resolves after the time and rejects at once when already aborted', async () => {
    await expect(abortableDelay(1)).resolves.toBeUndefined();
    const controller = new AbortController();
    controller.abort();
    await expect(abortableDelay(10_000, controller.signal)).rejects.toMatchObject({ name: 'AbortError' });
  });
});

describe('callReplayApi', () => {
  it('resolves with the data of an OK call', async () => {
    const call = async () => ({ data: { jobId: 'j' }, response: new Response(null, { status: 202 }) });
    await expect(callReplayApi(call, vi.fn())).resolves.toEqual({ jobId: 'j' });
  });

  it('throws the parsed error body of a failed call', async () => {
    const body = { statusCode: 422, errorCode: 'REPLAY_UNSUPPORTED_CODEC' };
    const call = async () => ({ error: body, response: new Response(null, { status: 422 }) });
    await expect(callReplayApi(call, vi.fn())).rejects.toBe(body);
  });

  it('retries a busy call once', async () => {
    const call = vi
      .fn()
      .mockResolvedValueOnce({ error: { statusCode: 503 }, response: busy('1') })
      .mockResolvedValueOnce({ data: 'ok', response: new Response(null, { status: 200 }) });
    await expect(callReplayApi(call, vi.fn(), { wait: async () => {} })).resolves.toBe('ok');
    expect(call).toHaveBeenCalledTimes(2);
  });
});

describe('replay error messages', () => {
  const unsupported = { statusCode: 422, message: 'x', errorCode: 'REPLAY_UNSUPPORTED_CODEC' };

  it('recognises REPLAY_UNSUPPORTED_CODEC however the error arrives', () => {
    expect(isReplayUnsupportedCodec(unsupported)).toBe(true);
    expect(isReplayUnsupportedCodec({ data: unsupported })).toBe(true);
    expect(isReplayUnsupportedCodec(new ReplayHttpError(422, unsupported))).toBe(true);
    expect(isReplayUnsupportedCodec({ statusCode: 422, errorCode: 'UNPROCESSABLE' })).toBe(false);
    expect(isReplayUnsupportedCodec(null)).toBe(false);
  });

  it('maps errors to what the user sees', () => {
    expect(replayErrorMessage(unsupported, 'fallback')).toBe(REPLAY_UNSUPPORTED_CODEC_MESSAGE);
    expect(replayErrorMessage(new ReplayHttpError(503, null), 'fallback')).toBe(REPLAY_BUSY_MESSAGE);
    expect(replayErrorMessage(new ReplayHttpError(500, { message: 'boom' }), 'fallback')).toBe('fallback');
    expect(replayErrorMessage({ statusCode: 400, message: 'No replay' }, 'fallback')).toBe('No replay');
    expect(replayErrorMessage(undefined, 'fallback')).toBe('fallback');
  });
});

describe('replayFileExtension', () => {
  it('follows the Content-Type', () => {
    expect(replayFileExtension('video/mp4')).toBe('mp4');
    expect(replayFileExtension('video/webm; codecs="vp8, opus"')).toBe('webm');
    expect(replayFileExtension('VIDEO/MP4')).toBe('mp4');
  });
  it('is mp4 when the type is missing or unknown', () => {
    expect(replayFileExtension(null)).toBe('mp4');
    expect(replayFileExtension('application/octet-stream')).toBe('mp4');
  });
});

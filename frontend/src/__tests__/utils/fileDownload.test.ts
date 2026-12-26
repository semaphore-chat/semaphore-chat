import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const download = vi.hoisted(() => vi.fn());
vi.mock('../../utils/format', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  downloadBlob: download,
}));
const refresh = vi.hoisted(() => vi.fn(async () => ({ status: 'refreshed', token: 't' })));
vi.mock('../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  refreshSessionWithRetry: refresh,
}));

import { BUSY_WAIT_MS, MAX_BUSY_WAITS, MAX_BUSY_WAIT_MS, MAX_RATE_LIMIT_WAITS, MAX_RATE_LIMIT_WAIT_MS, retryAfterMs, saveFile } from '../../utils/fileDownload';

const answer = (status: number, headers: Record<string, string> = {}) => new Response(null, { status, headers });

describe('retryAfterMs', () => {
  it('takes the longest of the plain and the named throttlers’ headers', () => {
    expect(retryAfterMs(new Headers())).toBeNull();
    expect(retryAfterMs(new Headers({ 'Retry-After': '3' }))).toBe(3000);
    expect(retryAfterMs(new Headers({ 'Retry-After-short': '1', 'Retry-After-long': '42' }))).toBe(42_000);
    expect(retryAfterMs(new Headers({ 'Retry-After': 'Wed, 21 Oct 2026 07:28:00 GMT' }))).toBeNull();
  });
});

describe('saveFile', () => {
  const fetcher = vi.fn();
  beforeEach(() => {
    vi.clearAllMocks();
    fetcher.mockReset();
    vi.stubGlobal('fetch', fetcher);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('asks for one byte with the cookie alone, then hands the address to the browser', async () => {
    fetcher.mockResolvedValueOnce(answer(206));
    await saveFile('f-1', 'movie.mp4');
    expect(fetcher).toHaveBeenCalledWith(expect.stringMatching(/\/file\/f-1$/), { headers: { Range: 'bytes=0-0' } });
    // Nothing secret in the address.
    expect(download).toHaveBeenCalledWith(expect.stringMatching(/\/file\/f-1\?download=1$/), 'movie.mp4');
  });

  it('takes an empty file (416) as there', async () => {
    fetcher.mockResolvedValueOnce(answer(416));
    await saveFile('f-0', 'empty.txt');
    expect(download).toHaveBeenCalled();
  });

  it('renews an expired session once, and gives up if it is still refused', async () => {
    fetcher.mockResolvedValueOnce(answer(401)).mockResolvedValueOnce(answer(206));
    await saveFile('f-1', 'a.zip');
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(download).toHaveBeenCalledTimes(1);

    download.mockClear();
    fetcher.mockResolvedValue(answer(401));
    await expect(saveFile('f-1', 'a.zip')).rejects.toThrow('401');
    expect(download).not.toHaveBeenCalled();
  });

  it('waits out a rate limit for as long as the server says, capped, and only so often', async () => {
    vi.useFakeTimers();
    fetcher.mockResolvedValueOnce(answer(429, { 'Retry-After-short': '7' })).mockResolvedValueOnce(answer(206));
    const saved = saveFile('f-1', 'a.zip');
    await vi.advanceTimersByTimeAsync(6999);
    expect(fetcher).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    await saved;
    expect(download).toHaveBeenCalledTimes(1);

    fetcher.mockReset();
    fetcher.mockResolvedValue(answer(429, { 'Retry-After': '3600' }));
    const refused = expect(saveFile('f-1', 'a.zip')).rejects.toThrow('429');
    await vi.advanceTimersByTimeAsync(MAX_RATE_LIMIT_WAIT_MS * MAX_RATE_LIMIT_WAITS);
    await refused;
    expect(fetcher).toHaveBeenCalledTimes(MAX_RATE_LIMIT_WAITS + 1);
  });

  it('waits a short, bounded time for a busy server (nginx’s 503)', async () => {
    vi.useFakeTimers();
    fetcher.mockResolvedValueOnce(answer(503)).mockResolvedValueOnce(answer(206));
    const saved = saveFile('f-1', 'a.zip');
    await vi.advanceTimersByTimeAsync(BUSY_WAIT_MS - 1);
    expect(fetcher).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    await saved;
    expect(download).toHaveBeenCalledTimes(1);

    fetcher.mockReset();
    fetcher.mockResolvedValue(answer(503, { 'Retry-After': '3600' }));
    const refused = expect(saveFile('f-1', 'a.zip')).rejects.toThrow('503');
    await vi.advanceTimersByTimeAsync(MAX_BUSY_WAIT_MS * MAX_BUSY_WAITS);
    await refused;
    expect(fetcher).toHaveBeenCalledTimes(MAX_BUSY_WAITS + 1);
  });

  it('fails for a file the reader may not have', async () => {
    fetcher.mockResolvedValueOnce(answer(403));
    await expect(saveFile('f-1', 'a.zip')).rejects.toThrow('403');
    expect(download).not.toHaveBeenCalled();
  });
});

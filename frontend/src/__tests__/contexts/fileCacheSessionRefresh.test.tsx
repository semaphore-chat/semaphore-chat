/** A file fetched with an expired token is fetched again once the session is refreshed. */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import { FileCacheProvider, useFileCache } from '../../contexts/AvatarCacheContext';
import { clearTokens, setAccessToken } from '../../utils/tokenService';

const post = vi.hoisted(() => vi.fn());
vi.mock('axios', async (importOriginal) => {
  const actual = await importOriginal<typeof import('axios')>();
  return { ...actual, default: { ...actual.default, post } };
});

const fetchMock = vi.fn();
const originalFetch = globalThis.fetch;
const originalCreate = URL.createObjectURL;

const unauthorized = { ok: false, status: 401 };
const picture = { ok: true, status: 200, blob: async () => new Blob(['data']) };

describe('file fetches with an expired token', () => {
  beforeEach(() => {
    globalThis.fetch = fetchMock as unknown as typeof fetch;
    URL.createObjectURL = () => 'blob:picture';
    fetchMock.mockReset();
    post.mockReset();
    setAccessToken('expired');
  });
  afterEach(() => {
    globalThis.fetch = originalFetch;
    URL.createObjectURL = originalCreate;
    clearTokens();
  });

  const load = async () => {
    const { result } = renderHook(() => useFileCache(), { wrapper: FileCacheProvider });
    let url: string | Error = '';
    await act(async () => {
      url = await result.current.fetchBlob('f1').catch((error: Error) => error);
    });
    return url;
  };

  it('loads after one refresh', async () => {
    fetchMock.mockResolvedValueOnce(unauthorized).mockResolvedValueOnce(picture);
    post.mockResolvedValue({ data: { accessToken: 'fresh' } });

    await expect(load()).resolves.toBe('blob:picture');
    expect(post).toHaveBeenCalledTimes(1);
    expect(fetchMock).toHaveBeenLastCalledWith(expect.any(String), {
      headers: { Authorization: 'Bearer fresh' },
    });
  });

  it('retries only once', async () => {
    fetchMock.mockResolvedValue(unauthorized);
    post.mockResolvedValue({ data: { accessToken: 'fresh' } });

    await expect(load()).resolves.toBeInstanceOf(Error);
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });
});

/**
 * For tests of requests made with fetch() and the access token: a server that
 * takes only the token "fresh", and /auth/refresh (the real tokenService over a
 * faked axios.post).
 */
import axios, { type AxiosResponse } from 'axios';
import { vi } from 'vitest';
import { setAccessToken } from '../../utils/tokenService';

/** Sign in with an access token the server no longer takes. */
export function signInWithExpiredToken(): void {
  setAccessToken('expired');
}

/** A fetch() answering 401 to every token but "fresh", and `ok()` to that one. */
export function expiringServer(ok: () => Response = () => new Response('file')) {
  const fetchMock = vi.fn(async (_url: string, init?: RequestInit) => {
    if (init?.signal?.aborted) throw new DOMException('Aborted', 'AbortError');
    const headers = (init?.headers ?? {}) as Record<string, string>;
    return headers.Authorization === 'Bearer fresh'
      ? ok()
      : new Response(JSON.stringify({ statusCode: 401, message: 'Unauthorized' }), { status: 401 });
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

const refreshed = { data: { accessToken: 'fresh', refreshToken: 'next' } } as AxiosResponse;

export function refreshSucceeds() {
  return vi.spyOn(axios, 'post').mockResolvedValue(refreshed);
}

export function refreshIsRefused() {
  return vi.spyOn(axios, 'post').mockRejectedValue({ isAxiosError: true, response: { status: 401 } });
}

/** A refresh that answers only when `finish()` is called. */
export function refreshIsSlow() {
  let finish = () => {};
  const answer = new Promise<AxiosResponse>((resolve) => {
    finish = () => resolve(refreshed);
  });
  const post = vi.spyOn(axios, 'post').mockReturnValue(answer);
  return { post, finish: () => finish() };
}

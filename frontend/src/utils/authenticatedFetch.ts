/**
 * fetch() with the access token, for files and other requests made outside
 * the generated API client. Like the client's interceptor
 * (api-client-config.ts), a 401 gets one more try with a fresh token.
 *
 * The request is then sent a second time, so `body` must be one fetch() can
 * read again (a string, a Blob, FormData; not a stream).
 */
import { getAccessToken, hasSessionEnded, refreshSessionWithRetry } from "./tokenService";

export type SessionRequestInit = Omit<RequestInit, "headers"> & {
  headers?: Record<string, string>;
};

/** `work`, or an AbortError as soon as `signal` aborts (`work` itself goes on: other requests share it). */
function unlessAborted<T>(work: Promise<T>, signal?: AbortSignal | null): Promise<T> {
  if (!signal) return work;
  return new Promise<T>((resolve, reject) => {
    const onAbort = () => reject(new DOMException("The request was cancelled.", "AbortError"));
    if (signal.aborted) {
      onAbort();
      return;
    }
    signal.addEventListener("abort", onAbort, { once: true });
    work.then(resolve, reject).finally(() => signal.removeEventListener("abort", onAbort));
  });
}

export async function fetchWithSession(url: string, init: SessionRequestInit = {}): Promise<Response> {
  const send = (token: string | null) =>
    fetch(url, {
      ...init,
      headers: { ...init.headers, ...(token ? { Authorization: `Bearer ${token}` } : {}) },
    });

  const sent = getAccessToken();
  const response = await send(sent);
  if (response.status !== 401) return response;

  const current = getAccessToken();
  // Signed out meanwhile: nothing to refresh
  if (!current && hasSessionEnded()) return response;
  // Refreshed while the request was in flight
  if (current && current !== sent) return send(current);

  const result = await unlessAborted(refreshSessionWithRetry(), init.signal);
  return result.status === "refreshed" ? send(result.token) : response;
}

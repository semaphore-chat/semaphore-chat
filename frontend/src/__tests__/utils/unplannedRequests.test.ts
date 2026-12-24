/**
 * The guard setup.ts puts around every test: a request with no MSW handler
 * fails the test, even when the code that sent it swallowed the failure.
 */
import { describe, expect, it } from 'vitest';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { expectNoUnplannedRequests } from '../msw/unplannedRequests';

const URL = 'http://localhost:3000/api/nobody-planned-this';

describe('unplanned requests', () => {
  it('fail the test by method, URL and name, though the caller swallowed the error', async () => {
    const answered = await fetch(URL, { method: 'DELETE' }).then(
      (response) => response.ok,
      () => false,
    );
    expect(answered).toBe(false);
    await expect(expectNoUnplannedRequests()).rejects.toThrow(
      `DELETE ${URL}\n    sent by: unplanned requests > fail the test by method, URL and name`,
    );
  });

  it('are counted when the test ends without waiting for them', async () => {
    void fetch(URL).catch(() => undefined);
    await expect(expectNoUnplannedRequests()).rejects.toThrow(`GET ${URL}`);
  });

  it('do not include requests a handler answers, however slowly', async () => {
    server.use(http.get(URL, () => new Promise<never>(() => undefined)));
    const abort = new AbortController();
    void fetch(URL, { signal: abort.signal }).catch(() => undefined);
    await expect(expectNoUnplannedRequests()).resolves.toBeUndefined();
    abort.abort();
    server.use(http.get(URL, () => new HttpResponse(null, { status: 204 })));
    await fetch(URL);
    await expect(expectNoUnplannedRequests()).resolves.toBeUndefined();
  });
});

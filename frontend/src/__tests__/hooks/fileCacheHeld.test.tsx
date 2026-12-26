/**
 * The file cache revokes blob URLs to bound memory, but never one that is on screen (web sweep 2, finding 8): the
 * pictures mounted longest (your own avatar, the community rail) are the least recently read ones.
 */
import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { FileCacheProvider, useFileCache } from '../../contexts/AvatarCacheContext';
import { useAuthenticatedFile } from '../../hooks/useAuthenticatedFile';

vi.mock('../../config/env', () => ({ getApiUrl: (path: string) => `http://localhost:3000/api${path}` }));
vi.mock('../../utils/tokenService', () => ({ getAccessToken: () => 'token' }));
const failing = new Set<string>();
vi.mock('../../utils/authenticatedFetch', () => ({
  fetchWithSession: async (url: string) => ({
    ok: ![...failing].some((part) => url.endsWith(part)),
    status: 404,
    blob: async () => new Blob([url]),
  }),
}));

const revoke = vi.fn();
let made = 0;

beforeEach(() => {
  made = 0;
  failing.clear();
  revoke.mockClear();
  globalThis.URL.createObjectURL = vi.fn(() => `blob:${++made}`);
  globalThis.URL.revokeObjectURL = revoke;
});
afterEach(() => vi.useRealTimers());

const wrapper = ({ children }: { children: React.ReactNode }) => (
  <FileCacheProvider maxCacheSize={3}>{children}</FileCacheProvider>
);

function setup(options?: Parameters<typeof useAuthenticatedFile>[1]) {
  return renderHook(
    ({ fileId }: { fileId: string | null }) => ({
      file: useAuthenticatedFile(fileId, options),
      cache: useFileCache(),
    }),
    { wrapper, initialProps: { fileId: 'shown' as string | null } },
  );
}

/** Enough other files to push the cache over its size several times. */
async function fillUp(fetchBlob: (id: string) => Promise<string>) {
  for (let i = 0; i < 8; i++) await act(async () => void (await fetchBlob(`other-${i}`)));
}

describe('a file on screen', () => {
  it.each([
    ['a whole file', undefined],
    ['a thumbnail', { fetchThumbnail: true }],
  ])('keeps its URL while other files come and go: %s', async (_name, options) => {
    const view = setup(options);
    await waitFor(() => expect(view.result.current.file.blobUrl).not.toBeNull());
    const url = view.result.current.file.blobUrl;

    await fillUp(view.result.current.cache.fetchBlob);

    expect(revoke).toHaveBeenCalled();
    expect(revoke).not.toHaveBeenCalledWith(url);
  });

  it('keeps the whole file it fell back to when there is no thumbnail', async () => {
    failing.add('/thumbnail');
    const view = setup({ fetchThumbnail: true, originalSize: 1000 });
    await waitFor(() => expect(view.result.current.file.blobUrl).not.toBeNull());
    const url = view.result.current.file.blobUrl;

    await fillUp(view.result.current.cache.fetchBlob);

    expect(revoke).not.toHaveBeenCalledWith(url);
  });

  it('can be let go of once nothing shows it', async () => {
    const view = setup();
    await waitFor(() => expect(view.result.current.file.blobUrl).not.toBeNull());
    const url = view.result.current.file.blobUrl;

    view.rerender({ fileId: null });
    await fillUp(view.result.current.cache.fetchBlob);

    expect(revoke).toHaveBeenCalledWith(url);
  });

  it('is kept until its last holder lets go', async () => {
    const view = renderHook(() => useFileCache(), { wrapper });
    const url = await act(() => view.result.current.fetchBlob('shown'));
    const first = view.result.current.hold('shown');
    const second = view.result.current.hold('shown');

    first();
    first();
    await fillUp(view.result.current.fetchBlob);
    expect(revoke).not.toHaveBeenCalledWith(url);

    second();
    await fillUp(view.result.current.fetchBlob);
    expect(revoke).toHaveBeenCalledWith(url);
  });

  it('never gets a revoked URL back for a new fetch, however much else is held', async () => {
    const view = renderHook(() => useFileCache(), { wrapper });
    for (const id of ['a', 'b', 'c']) {
      view.result.current.hold(id);
      await act(async () => void (await view.result.current.fetchBlob(id)));
    }

    const url = await act(() => view.result.current.fetchBlob('new'));

    expect(revoke).not.toHaveBeenCalledWith(url);
  });
});

/**
 * The message search query's request parameters, shared by the chat panel and the channel search screen: the channel
 * or community path, `q` as typed, and the list's `limit` (20). An empty query asks nothing.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper } from '../test-utils';
import { SearchScope, useMessageSearch } from '../../hooks/useMessageSearch';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const requested: string[] = [];

beforeEach(() => {
  requested.length = 0;
  server.use(
    http.get('http://localhost:3000/api/messages/search/channel/:channelId', ({ request }) => {
      const url = new URL(request.url);
      requested.push(`channel:${url.pathname}|q=${url.searchParams.get('q')}|limit=${url.searchParams.get('limit')}`);
      return HttpResponse.json([]);
    }),
    http.get('http://localhost:3000/api/messages/search/community/:communityId', ({ request }) => {
      const url = new URL(request.url);
      requested.push(`community:${url.pathname}|q=${url.searchParams.get('q')}|limit=${url.searchParams.get('limit')}`);
      return HttpResponse.json([]);
    }),
  );
});

function renderSearch(scope: SearchScope, query = 'deploy') {
  const queryClient = createTestQueryClient();
  return renderHook(() => useMessageSearch({ channelId: 'ch-1', communityId: 'c-1', query, scope }), {
    wrapper: createTestWrapper({ queryClient }),
  });
}

describe('useMessageSearch', () => {
  it('asks the channel endpoint with the text and the result limit', async () => {
    renderSearch(SearchScope.Channel);
    await waitFor(() => expect(requested).toEqual(['channel:/api/messages/search/channel/ch-1|q=deploy|limit=20']));
  });

  it('asks the community endpoint in the community scope', async () => {
    renderSearch(SearchScope.Community);
    await waitFor(() => expect(requested).toEqual(['community:/api/messages/search/community/c-1|q=deploy|limit=20']));
  });

  it('asks nothing until there is text', async () => {
    const queryClient = createTestQueryClient();
    const { rerender } = renderHook(
      ({ query }: { query: string }) =>
        useMessageSearch({ channelId: 'ch-1', communityId: 'c-1', query, scope: SearchScope.Channel }),
      // `initialProps` changes only through the rerender below.
      { wrapper: createTestWrapper({ queryClient }), initialProps: { query: '' } },
    );
    // The fetch (had there been one) would start before this settles: the queries, enabled or not, are idle after it.
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    rerender({ query: '   ' });
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(requested).toEqual([]);
    // The control: the endpoints do record a request once there is text, so the empty list above is not a dead handler.
    rerender({ query: 'deploy' });
    await waitFor(() => expect(requested).toEqual(['channel:/api/messages/search/channel/ch-1|q=deploy|limit=20']));
  });
});

import { describe, it, expect, vi } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

import {
  notificationsControllerGetUnreadCountQueryKey,
  readReceiptsControllerGetUnreadCountsQueryKey,
} from '../../api-client/@tanstack/react-query.gen';
import type { UnreadCountDto } from '../../api-client';
import { markCommunityRead } from '../../utils/markCommunityRead';

const URL = 'http://localhost:3000/api/read-receipts/communities/c1/mark-read';
const key = readReceiptsControllerGetUnreadCountsQueryKey();

const entry = (channelId: string, unreadCount: number, extra: Partial<UnreadCountDto> = {}): UnreadCountDto => ({
  channelId,
  communityId: 'c1',
  unreadCount,
  mentionCount: 0,
  ...extra,
});

function setup(entries: UnreadCountDto[]) {
  const queryClient = new QueryClient();
  queryClient.setQueryData(key, entries);
  const invalidate = vi.spyOn(queryClient, 'invalidateQueries');
  const counts = () => queryClient.getQueryData<UnreadCountDto[]>(key)!;
  const bump = (channelId: string) =>
    queryClient.setQueryData<UnreadCountDto[]>(key, (old) =>
      old!.map((c) => (c.channelId === channelId ? { ...c, unreadCount: c.unreadCount + 1 } : c)),
    );
  return { queryClient, invalidate, counts, bump };
}

const positions = (...ids: string[]) =>
  ids.map((id) => ({ channelId: id, lastReadMessageId: `${id}-new`, lastReadAt: '2026-01-01T00:00:00Z' }));

describe('markCommunityRead', () => {
  it('moves the read positions and counts from the answer, and keeps what arrived meanwhile', async () => {
    const { queryClient, invalidate, counts, bump } = setup([
      entry('a', 3, { mentionCount: 1 }),
      entry('b', 2),
      entry('other', 5, { communityId: 'c2' }),
    ]);
    server.use(
      http.post(URL, () => {
        bump('b');
        return HttpResponse.json(positions('a', 'b'));
      }),
    );

    await markCommunityRead(queryClient, 'c1');

    expect(counts()).toMatchObject([
      { channelId: 'a', unreadCount: 0, mentionCount: 0, lastReadMessageId: 'a-new' },
      { channelId: 'b', unreadCount: 1, lastReadMessageId: 'b-new' },
      { channelId: 'other', unreadCount: 5 },
    ]);
    expect(invalidate).toHaveBeenCalledWith({ queryKey: key });
    expect(invalidate).toHaveBeenCalledWith({ queryKey: notificationsControllerGetUnreadCountQueryKey() });
  });

  it('leaves a channel whose read event came first as it is', async () => {
    const { queryClient, counts } = setup([entry('a', 3)]);
    server.use(
      http.post(URL, () => {
        // READ_RECEIPT_UPDATED, then a new message.
        queryClient.setQueryData(key, [entry('a', 1, { lastReadMessageId: 'a-new' })]);
        return HttpResponse.json(positions('a'));
      }),
    );

    await markCommunityRead(queryClient, 'c1');

    expect(counts()[0].unreadCount).toBe(1);
  });

  it('rejects and reads the counts again when the server fails', async () => {
    const { queryClient, invalidate, counts } = setup([entry('a', 3)]);
    server.use(http.post(URL, () => HttpResponse.json({ message: 'no' }, { status: 500 })));

    await expect(markCommunityRead(queryClient, 'c1')).rejects.toBeTruthy();

    expect(counts()[0].unreadCount).toBe(3);
    expect(invalidate).toHaveBeenCalledWith({ queryKey: key });
  });

  describe('on a server without the community request', () => {
    const older = (marked: string[], failing?: string) => {
      server.use(
        http.post(URL, () => HttpResponse.json({ message: 'Not Found' }, { status: 404 })),
        http.get('http://localhost:3000/api/messages/channel/:channelId', ({ params }) =>
          HttpResponse.json({ messages: [{ id: `${String(params.channelId)}-new` }] }),
        ),
        http.post('http://localhost:3000/api/read-receipts/mark-read', async ({ request }) => {
          const { channelId } = (await request.json()) as { channelId: string };
          if (channelId === failing) return HttpResponse.json({}, { status: 500 });
          marked.push(channelId);
          return HttpResponse.json({});
        }),
      );
    };

    it('marks each unread channel of the community', async () => {
      const marked: string[] = [];
      older(marked);
      const { queryClient } = setup([entry('a', 3), entry('read', 0), entry('b', 0, { mentionCount: 2 }), entry('other', 5, { communityId: 'c2' })]);

      await markCommunityRead(queryClient, 'c1');

      expect(marked).toEqual(['a', 'b']);
    });

    it('marks the rest after one fails, then rejects', async () => {
      const marked: string[] = [];
      older(marked, 'a');
      const { queryClient } = setup([entry('a', 3), entry('b', 1)]);

      await expect(markCommunityRead(queryClient, 'c1')).rejects.toBeTruthy();

      expect(marked).toEqual(['b']);
    });
  });
});

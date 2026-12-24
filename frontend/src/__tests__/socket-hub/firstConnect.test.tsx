/**
 * #1475: on the first connection, what was asked before the server joined the rooms is read once more, without
 * cancelling a load that is still on its way.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { InfiniteQueryObserver, QueryClient, QueryObserver } from '@tanstack/react-query';
import { handleFirstConnect } from '../../socket-hub/handlers/reconnectHandlers';
import { fetchMessagesPage } from '../../utils/messagePages';
import { channelMessagesQueryKey } from '../../utils/messageQueryKeys';
import { readReceiptsControllerGetUnreadCountsQueryKey } from '../../api-client/@tanstack/react-query.gen';
import { createMessage } from '../test-utils';

vi.mock('../../utils/messagePages', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../utils/messagePages')>()),
  fetchMessagesPage: vi.fn(),
}));

const page = (...ids: string[]) => ({
  // Dated by their number: the merge goes by when a message was sent, not by when the test made it.
  messages: ids.map((id) => createMessage({ id, channelId: 'c1', sentAt: `2026-09-22T10:00:0${id.slice(1)}.000Z` })),
  continuationToken: '',
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => (resolve = done));
  return { promise, resolve };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('handleFirstConnect', () => {
  let queryClient: QueryClient;
  const key = channelMessagesQueryKey('c1');
  const ids = () =>
    (queryClient.getQueryData(key) as { pages: { messages: { id: string }[] }[] })?.pages.flatMap((p) =>
      p.messages.map((m) => m.id),
    );

  beforeEach(() => {
    vi.mocked(fetchMessagesPage).mockReset();
    queryClient = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  });

  const observe = (queryFn: () => Promise<ReturnType<typeof page>>) =>
    new InfiniteQueryObserver(queryClient, {
      queryKey: key,
      queryFn,
      initialPageParam: '',
      getNextPageParam: () => undefined,
    }).subscribe(() => {});

  it('reads a loaded list on screen again and merges what it missed', async () => {
    observe(async () => page('m1'));
    await flush();
    vi.mocked(fetchMessagesPage).mockResolvedValue(page('m2', 'm1'));

    handleFirstConnect(queryClient);
    await flush();

    expect(ids()).toEqual(['m2', 'm1']);
  });

  it('lets a first load finish, then reads once more', async () => {
    const first = deferred<ReturnType<typeof page>>();
    const load = vi.fn(() => first.promise);
    observe(load);
    vi.mocked(fetchMessagesPage).mockResolvedValue(page('m2', 'm1'));

    handleFirstConnect(queryClient);
    await flush();
    expect(fetchMessagesPage).not.toHaveBeenCalled();

    first.resolve(page('m1'));
    await flush();

    expect(load).toHaveBeenCalledTimes(1);
    expect(fetchMessagesPage).toHaveBeenCalledTimes(1);
    expect(ids()).toEqual(['m2', 'm1']);
  });

  it('reads the unread counts again after a load that was on its way', async () => {
    const first = deferred<unknown[]>();
    const load = vi.fn<() => Promise<unknown[]>>().mockReturnValueOnce(first.promise).mockResolvedValue([]);
    new QueryObserver(queryClient, {
      queryKey: readReceiptsControllerGetUnreadCountsQueryKey(),
      queryFn: load,
    }).subscribe(() => {});

    handleFirstConnect(queryClient);
    await flush();
    expect(load).toHaveBeenCalledTimes(1);

    first.resolve([]);
    await flush();
    expect(load).toHaveBeenCalledTimes(2);
  });

  it('asks for nothing when nothing was loaded', async () => {
    handleFirstConnect(queryClient);
    await flush();

    expect(queryClient.getQueryCache().getAll()).toHaveLength(0);
    expect(fetchMessagesPage).not.toHaveBeenCalled();
  });
});

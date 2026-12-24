import { useCallback, useEffect, useMemo, useRef } from "react";
import { useInfiniteQuery, useQueryClient } from "@tanstack/react-query";
import { fetchMessagesPage } from "../utils/messagePages";
import { resyncIfStale } from "../socket-hub/messageSync";
import { channelMessagesQueryKey, dmMessagesQueryKey, MESSAGE_MAX_PAGES } from "../utils/messageQueryKeys";
import { isDetachedFromLiveEdge, type MessagesInfiniteData } from "../utils/messageCacheUpdaters";
import type { Message } from "../types/message.type";

export const useMessages = (type: 'channel' | 'dm', id: string | undefined) => {
  const queryKey = type === 'channel'
    ? channelMessagesQueryKey(id || '')
    : dmMessagesQueryKey(id || '');

  const {
    data,
    error,
    isLoading,
    fetchNextPage,
    hasNextPage,
    isFetchingNextPage,
    isFetchNextPageError,
  } = useInfiniteQuery({
    queryKey,
    queryFn: ({ pageParam, signal }) => fetchMessagesPage({ type, id: id!, pageParam, signal }),
    initialPageParam: '',
    getNextPageParam: (lastPage) => lastPage.continuationToken || undefined,
    // TanStack never refetches a loaded list, so `invalidateQueries` on one does nothing: to refresh it, use
    // `startResync` (socket-hub/messageSync.ts). Not a plain 'static': `resetQueries` would then never reload.
    staleTime: (query) => (query.state.data === undefined ? Infinity : 'static'),
    maxPages: MESSAGE_MAX_PAGES,
    enabled: !!id,
  });

  const queryClient = useQueryClient();

  const messages: Message[] = useMemo(
    () => data?.pages.flatMap(page => page.messages) ?? [],
    [data],
  );

  // A list that went stale while nobody viewed it is resynced as it opens.
  useEffect(() => {
    if (id) resyncIfStale(queryClient, type === 'channel' ? channelMessagesQueryKey(id) : dmMessagesQueryKey(id));
  }, [queryClient, type, id]);

  const shownId = useRef(id);
  useEffect(() => {
    shownId.current = id;
    // Leaving cancels a page load, which must not be sent again.
    return () => {
      shownId.current = undefined;
    };
  }, [id]);

  const handleLoadMore = useCallback(async () => {
    if (isFetchingNextPage || !hasNextPage || !id) return;
    const key = type === 'channel' ? channelMessagesQueryKey(id) : dmMessagesQueryKey(id);
    const lastToken = () => {
      const pages = queryClient.getQueryData<MessagesInfiniteData>(key)?.pages;
      return pages?.[pages.length - 1]?.continuationToken;
    };
    const token = lastToken();
    const result = await fetchNextPage();
    // Whoever cancelled it writes a few microtasks later. Loading again before that would capture the old pages and
    // write them back over that write.
    await new Promise<void>((resolve) => setTimeout(resolve, 0));
    // Cancelled by an event or a resync, so that it could not write old pages back: load again, once.
    if (!result.isError && shownId.current === id && lastToken() === token) await fetchNextPage();
  }, [queryClient, type, id, isFetchingNextPage, hasNextPage, fetchNextPage]);

  const continuationToken = data?.pages[data.pages.length - 1]?.continuationToken;

  // True when deep scrollback evicted the newest page (MESSAGE_MAX_PAGES cap):
  // the loaded window no longer contains the live edge (#404).
  const isDetachedFromPresent = isDetachedFromLiveEdge(data);

  const resetToPresent = useCallback(async () => {
    if (!id) return;
    const key = type === 'channel' ? channelMessagesQueryKey(id) : dmMessagesQueryKey(id);
    await queryClient.resetQueries({ queryKey: key, exact: true });
  }, [queryClient, type, id]);

  return {
    messages,
    isLoading,
    error,
    continuationToken,
    isLoadingMore: isFetchingNextPage,
    onLoadMore: handleLoadMore,
    olderFailed: isFetchNextPageError,
    isDetachedFromPresent,
    resetToPresent,
  };
};

import { useCallback, useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  threadsControllerGetRepliesOptions,
  threadsControllerGetRepliesQueryKey,
} from "../api-client/@tanstack/react-query.gen";
import { resyncIfStale, startResync } from "../socket-hub/messageSync";
import type { Message } from "../types/message.type";

/** An opened thread older than this is read again: not every change to a reply arrives over the socket. */
const THREAD_MAX_AGE_MS = 30_000;

const repliesQuery = (parentMessageId: string) => ({
  path: { parentMessageId },
  query: { limit: 50, continuationToken: '' },
});

/**
 * Hook wrapping TanStack Query for thread replies.
 * Replaces manual Redux setThreadReplies/appendThreadReplies/loading management.
 */
export function useThreadReplies(parentMessageId: string) {
  const queryClient = useQueryClient();
  const { data, isLoading, isFetched, error, refetch } = useQuery({
    ...threadsControllerGetRepliesOptions(repliesQuery(parentMessageId)),
    // As for message lists (useMessages): TanStack never refetches loaded replies, which would cut a long thread back
    // to its first page. `startResync` (socket-hub/messageSync.ts) does.
    staleTime: (query) => (query.state.data === undefined ? Infinity : 'static'),
  });

  useEffect(() => {
    resyncIfStale(queryClient, threadsControllerGetRepliesQueryKey(repliesQuery(parentMessageId)), THREAD_MAX_AGE_MS);
  }, [queryClient, parentMessageId]);

  const retry = useCallback(async () => {
    const queryKey = threadsControllerGetRepliesQueryKey(repliesQuery(parentMessageId));
    const query = queryClient.getQueryCache().find({ queryKey, exact: true });
    if (query?.state.data !== undefined) startResync(queryClient, query);
    else await refetch();
  }, [queryClient, parentMessageId, refetch]);

  return {
    replies: (data?.replies satisfies Message[] | undefined) ?? [],
    continuationToken: data?.continuationToken,
    isLoading,
    isFetched,
    error,
    refetch: retry,
  };
}

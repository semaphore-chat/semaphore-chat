/**
 * Resolves a #channel mention (a span holding only a channel id) to the
 * channel, from the channel lists already in the query cache: the server
 * only ever returns channels the reader can see, so a channel missing from
 * every cached list is one the reader can't see (or that was deleted), and
 * renders as "#private-channel". It observes the current route's community
 * list (normally already loaded by the sidebar) and re-renders when any
 * cached list changes.
 */
import { type QueryClient } from "@tanstack/react-query";
import type { ChannelDto } from "../api-client/types.gen";
import { byOperation } from '../utils/operationKey';

const CHANNEL_LIST_KEY = byOperation("channelsControllerFindAllForCommunity");

/** The cached (so: visible) channel with this id, outside React. */
export function findCachedChannel(
  queryClient: QueryClient,
  channelId: string | null | undefined,
): ChannelDto | undefined {
  if (!channelId) return undefined;
  for (const [, channels] of queryClient.getQueriesData<ChannelDto[]>({
    queryKey: CHANNEL_LIST_KEY,
  })) {
    const found = channels?.find((c) => c.id === channelId);
    if (found) return found;
  }
  return undefined;
}

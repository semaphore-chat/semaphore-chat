import type { QueryClient } from '@tanstack/react-query';
import { readReceiptsControllerMarkCommunityAsRead } from '../api-client/sdk.gen';
import {
  notificationsControllerGetUnreadCountQueryKey,
  readReceiptsControllerGetUnreadCountsQueryKey,
} from '../api-client/@tanstack/react-query.gen';
import type { ChannelReadPositionDto, UnreadCountDto } from '../api-client/types.gen';
import { markConversationRead } from './markConversationRead';

/** A channel entry of this community with something "Mark all as read" would clear. */
export function isUnreadInCommunity(entry: UnreadCountDto, communityId: string): boolean {
  return (
    !!entry.channelId &&
    entry.communityId === communityId &&
    (entry.unreadCount > 0 || entry.mentionCount > 0)
  );
}

/**
 * The server's answer on top of the cache. A channel whose read position is already the answered one had its
 * READ_RECEIPT_UPDATED event first: whatever it counts now arrived since. Otherwise only what was counted when
 * the request left (`before`) is taken off, so a message that arrived meanwhile stays unread.
 */
function applyPositions(
  current: UnreadCountDto[],
  before: readonly UnreadCountDto[],
  positions: readonly ChannelReadPositionDto[],
): UnreadCountDto[] {
  const moved = new Map(positions.map((position) => [position.channelId, position]));
  const counted = new Map(before.map((entry) => [entry.channelId, entry]));
  return current.map((entry) => {
    const position = entry.channelId ? moved.get(entry.channelId) : undefined;
    if (!position || entry.lastReadMessageId === position.lastReadMessageId) return entry;
    const was = counted.get(entry.channelId);
    return {
      ...entry,
      unreadCount: Math.max(0, entry.unreadCount - (was?.unreadCount ?? 0)),
      mentionCount: Math.max(0, entry.mentionCount - (was?.mentionCount ?? 0)),
      lastReadMessageId: position.lastReadMessageId,
      lastReadAt: position.lastReadAt,
    };
  });
}

/** A server without the community request: each unread channel as the channel menu marks it. */
async function markEachChannel(queryClient: QueryClient, communityId: string, entries: readonly UnreadCountDto[]) {
  let failed: { error: unknown } | undefined;
  for (const entry of entries.filter((e) => isUnreadInCommunity(e, communityId))) {
    try {
      await markConversationRead(queryClient, 'channel', entry.channelId!);
    } catch (error) {
      failed ??= { error };
    }
  }
  if (failed) throw failed.error;
}

/**
 * Mark every channel of a community the user can see as read. Rejects when any of it failed. Either way the
 * counts are read again afterwards, so the unread state ends up as the server has it.
 */
export async function markCommunityRead(queryClient: QueryClient, communityId: string): Promise<void> {
  const unreadKey = readReceiptsControllerGetUnreadCountsQueryKey();
  const before = queryClient.getQueryData<UnreadCountDto[]>(unreadKey) ?? [];
  try {
    const { data, error, response } = await readReceiptsControllerMarkCommunityAsRead({ path: { communityId } });
    if (response?.status === 404) {
      await markEachChannel(queryClient, communityId, before);
    } else if (error !== undefined || !response?.ok) {
      throw error ?? new Error('Marking the community as read failed');
    } else {
      queryClient.setQueryData<UnreadCountDto[]>(unreadKey, (old) => old && applyPositions(old, before, data ?? []));
    }
  } finally {
    // The app badge counts notifications, which the server read too.
    void queryClient.invalidateQueries({ queryKey: notificationsControllerGetUnreadCountQueryKey() });
    void queryClient.invalidateQueries({ queryKey: unreadKey });
  }
}

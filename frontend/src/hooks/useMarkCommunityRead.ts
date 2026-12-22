import { useCallback, useMemo } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { isUnreadInCommunity, markCommunityRead } from '../utils/markCommunityRead';
import { useReadReceipts } from './useReadReceipts';

export const MARK_ALL_READ_LABEL = 'Mark all as read';
export const MARK_ALL_READ_FAILED = "Couldn't mark all channels as read. Try again.";

/** A community menu's "Mark all as read": whether there is anything to mark, and doing it. */
export function useMarkCommunityRead(communityId: string, onFailure: (message: string) => void) {
  const queryClient = useQueryClient();
  const { allUnreadCounts } = useReadReceipts();
  const unread = useMemo(
    () => (allUnreadCounts ?? []).some((entry) => isUnreadInCommunity(entry, communityId)),
    [allUnreadCounts, communityId],
  );
  const markRead = useCallback(() => {
    markCommunityRead(queryClient, communityId).catch(() => onFailure(MARK_ALL_READ_FAILED));
  }, [queryClient, communityId, onFailure]);
  return { unread, markRead };
}

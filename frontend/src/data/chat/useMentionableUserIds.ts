import { useMemo } from 'react';
import { useQuery } from '@tanstack/react-query';
import { channelMembershipControllerFindAllForChannelOptions } from '../../api-client/@tanstack/react-query.gen';
import { useChannelPermissions } from '../../hooks/useChannelPermissions';
import { fetchAllViewerPages } from '../../utils/fetchAllMembershipPages';
import { allChannelViewersQueryKey } from '../../utils/membershipQueryKeys';
import { memberSource } from '../members';

const NOBODY: ReadonlySet<string> = new Set();

/**
 * Who `@` can suggest in a channel. A channel everyone sees (or an unknown
 * one: null) has no filter (`ids: null`). A restricted channel allows only the
 * people who see it (`memberSource`); until that list arrives (or if it fails)
 * the set is empty, so nobody outside the channel is ever suggested.
 */
export function useMentionableUserIds(channel: { id: string; isPrivate: boolean; communityId?: string } | null): {
  ids: ReadonlySet<string> | null;
  loading: boolean;
} {
  const { caps, isLoading } = useChannelPermissions(channel?.communityId, channel?.id);
  const source = channel === null ? 'community' : memberSource(channel, caps?.restricted, isLoading);
  const rows = useQuery({
    ...channelMembershipControllerFindAllForChannelOptions({ path: { channelId: channel?.id ?? '' } }),
    enabled: source === 'rows',
  });
  const viewers = useQuery({
    queryKey: allChannelViewersQueryKey(channel?.id ?? ''),
    queryFn: ({ signal }) => fetchAllViewerPages(channel!.id, { signal }),
    enabled: source === 'viewers',
  });
  const query = source === 'viewers' ? viewers : rows;
  const data = source === 'rows' || source === 'viewers' ? query.data : undefined;
  const ids = useMemo(() => (data ? new Set(data.map((m) => m.userId)) : NOBODY), [data]);

  if (source === 'community') return { ids: null, loading: false };
  if (source === 'pending') return { ids: NOBODY, loading: true };
  return { ids: query.isError ? NOBODY : ids, loading: query.isPending && !query.isError };
}

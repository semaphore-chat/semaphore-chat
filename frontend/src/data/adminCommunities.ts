/**
 * Instance admin > Communities (#848 C4): every community with its counts (`READ_ALL_COMMUNITIES`) and the admin
 * force-delete (`DELETE_COMMUNITY` on the instance), as `community.controller.ts` gates them.
 *
 * Headless: no UI imports.
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  communityControllerFindAllWithStatsOptions,
  communityControllerForceRemoveMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { CommunityStatsDto, CommunityStatsListResponseDto, ErrorResponseDto } from '../api-client/types.gen';
import { invalidateCommunityQueries } from '../utils/queryInvalidation';

export function useAdminCommunities(search: string, enabled = true): {
  communities: CommunityStatsDto[];
  query: UseQueryResult<CommunityStatsListResponseDto, ErrorResponseDto>;
} {
  const query = useQuery({
    ...communityControllerFindAllWithStatsOptions({ query: { search: search.trim() || undefined, limit: 100 } }),
    enabled,
  });
  return { communities: query.data?.communities ?? [], query };
}

export function useForceRemoveCommunity(): { remove(communityId: string): Promise<void>; removing: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...communityControllerForceRemoveMutation(),
    onSuccess: () => invalidateCommunityQueries(queryClient),
  });
  const { mutateAsync } = mutation;
  const remove = useCallback(
    async (communityId: string) => {
      await mutateAsync({ path: { id: communityId } });
    },
    [mutateAsync],
  );
  return { remove, removing: mutation.isPending };
}

/**
 * Instance admin > User storage (#848 C4): every user's use of their quota and the per-user recalculation, both
 * `MANAGE_USER_STORAGE` on the instance (`storage-quota.controller.ts`).
 *
 * Headless: no UI imports.
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  storageQuotaControllerGetUsersStorageListOptions,
  storageQuotaControllerRecalculateUserStorageMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { ErrorResponseDto, UserStorageListResponseDto, UserStorageStatsDto } from '../api-client/types.gen';
import { byOperation } from '../utils/operationKey';

export interface StoragePageInput {
  page: number;
  perPage: number;
  /** Only users at or above this share of their quota; empty: everyone. */
  minPercent: number | null;
}

export function useStorageUsers(input: StoragePageInput, enabled = true): {
  users: UserStorageStatsDto[];
  total: number;
  query: UseQueryResult<UserStorageListResponseDto, ErrorResponseDto>;
} {
  const query = useQuery({
    ...storageQuotaControllerGetUsersStorageListOptions({
      query: {
        skip: input.page * input.perPage,
        take: input.perPage,
        minPercentUsed: input.minPercent ?? undefined,
      },
    }),
    enabled,
  });
  return { users: query.data?.users ?? [], total: query.data?.total ?? 0, query };
}

export type StorageSort = 'desc' | 'asc';

/** Pure: the server answers by percentage, highest first; ascending is that list reversed. */
export function sortStorageUsers(users: readonly UserStorageStatsDto[], order: StorageSort): UserStorageStatsDto[] {
  const copy = [...users];
  return order === 'asc' ? copy.reverse() : copy;
}

/** The usage bar's tone: red over 90%, accent otherwise. */
export function storageTone(percent: number): 'danger' | 'accent' {
  return percent > 90 ? 'danger' : 'accent';
}

export function useRecalculateStorage(): { recalculate(userId: string): Promise<void>; recalculating: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...storageQuotaControllerRecalculateUserStorageMutation(),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: byOperation('storageQuotaControllerGetUsersStorageList') });
      void queryClient.invalidateQueries({ queryKey: byOperation('storageQuotaControllerGetUserStorageStats') });
    },
  });
  const { mutateAsync } = mutation;
  const recalculate = useCallback(
    async (userId: string) => {
      await mutateAsync({ path: { userId } });
    },
    [mutateAsync],
  );
  return { recalculate, recalculating: mutation.isPending };
}

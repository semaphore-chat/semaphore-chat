/**
 * Instance admin > Invites (#848 C4): the instance's invite links, their state and filters, and creating and deleting
 * them through the endpoints the classic page uses (`GET/POST/DELETE /invite`). Viewing needs `READ_INSTANCE_INVITE`;
 * the server decides create (`CREATE_INSTANCE_INVITE`, or `CREATE_INVITE` in every community named) and delete
 * (`DELETE_INSTANCE_INVITE`).
 *
 * Headless: no UI imports.
 */
import { useCallback, useMemo } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  communityControllerFindAllMineOptions,
  inviteControllerCreateInviteMutation,
  inviteControllerDeleteInviteMutation,
  inviteControllerGetInvitesOptions,
} from '../api-client/@tanstack/react-query.gen';
import type { CommunityResponseDto, ErrorResponseDto, InviteResponseDto } from '../api-client/types.gen';
import { useInvitableCommunities } from '../hooks/useInvitableCommunities';
import { invalidateInviteQueries } from '../utils/queryInvalidation';

export type AdminInviteState = 'active' | 'expired' | 'exhausted' | 'disabled';
export type AdminInviteUsage = 'unused' | 'partial' | 'exhausted';

export interface AdminInvite {
  id: string;
  code: string;
  uses: number;
  /** Null: no limit. */
  maxUses: number | null;
  /** Null: never expires. */
  validUntil: Date | null;
  createdAt: Date;
  disabled: boolean;
  creatorName: string | null;
  communityIds: string[];
  state: AdminInviteState;
  usage: AdminInviteUsage;
}

/** Pure: one invite as the admin page shows it. */
export function toAdminInvite(dto: InviteResponseDto, now: number): AdminInvite {
  const validUntil = dto.validUntil ? new Date(dto.validUntil) : null;
  const exhausted = dto.maxUses !== null && dto.uses >= dto.maxUses;
  return {
    id: dto.id,
    code: dto.code,
    uses: dto.uses,
    maxUses: dto.maxUses,
    validUntil,
    createdAt: new Date(dto.createdAt),
    disabled: dto.disabled,
    creatorName: dto.createdBy ? dto.createdBy.displayName || dto.createdBy.username : null,
    communityIds: dto.defaultCommunities.map((entry) => entry.communityId),
    state: dto.disabled
      ? 'disabled'
      : validUntil !== null && validUntil.getTime() <= now
        ? 'expired'
        : exhausted
          ? 'exhausted'
          : 'active',
    usage: dto.uses === 0 ? 'unused' : exhausted ? 'exhausted' : 'partial',
  };
}

export type AdminInviteStatusFilter = 'all' | AdminInviteState;
export type AdminInviteUsageFilter = 'all' | AdminInviteUsage;

export interface AdminInviteFilters {
  status: AdminInviteStatusFilter;
  usage: AdminInviteUsageFilter;
}

/** Pure: whether an invite passes the two filters. */
export function inviteMatches(invite: AdminInvite, filters: AdminInviteFilters): boolean {
  return (
    (filters.status === 'all' || invite.state === filters.status) &&
    (filters.usage === 'all' || invite.usage === filters.usage)
  );
}

const dateFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** When an invite stops working, or was made. */
export function inviteDate(date: Date): string {
  return dateFormat.format(date);
}

export function statusLabel(state: AdminInviteState): string {
  switch (state) {
    case 'active':
      return 'Active';
    case 'expired':
      return 'Expired';
    case 'exhausted':
      return 'Exhausted';
    case 'disabled':
      return 'Disabled';
  }
}

/** "3 uses", "3 of 10 uses". */
export function usesLabel(invite: Pick<AdminInvite, 'uses' | 'maxUses'>): string {
  const noun = (n: number) => (n === 1 ? 'use' : 'uses');
  return invite.maxUses === null ? `${invite.uses} ${noun(invite.uses)}` : `${invite.uses} of ${invite.maxUses} ${noun(invite.maxUses)}`;
}

export function useInstanceInvites(enabled = true): { invites: AdminInvite[]; query: UseQueryResult<InviteResponseDto[], ErrorResponseDto> } {
  const query = useQuery({ ...inviteControllerGetInvitesOptions(), enabled });
  const now = query.dataUpdatedAt || Date.now();
  const invites = useMemo(() => (query.data ?? []).map((dto) => toAdminInvite(dto, now)), [query.data, now]);
  return { invites, query };
}

/** The communities an invite may add someone to, and which the user may invite to (the server refuses the rest). */
export function useInviteTargets(enabled: boolean): {
  communities: CommunityResponseDto[];
  invitable: CommunityResponseDto[];
  loading: boolean;
} {
  const communitiesQuery = useQuery({ ...communityControllerFindAllMineOptions(), enabled });
  const communities = useMemo(() => communitiesQuery.data ?? [], [communitiesQuery.data]);
  const { invitable, isLoading } = useInvitableCommunities(communities, enabled);
  return { communities, invitable, loading: communitiesQuery.isPending || isLoading };
}

export interface CreateAdminInviteInput {
  maxUses: number | null;
  /** How long the invite works; null: never expires. */
  validForMs: number | null;
  communityIds: string[];
}

export function useCreateInstanceInvite(): { create(input: CreateAdminInviteInput): Promise<string>; creating: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...inviteControllerCreateInviteMutation(),
    onSuccess: () => invalidateInviteQueries(queryClient),
  });
  const { mutateAsync } = mutation;
  const create = useCallback(
    async (input: CreateAdminInviteInput) => {
      const invite = await mutateAsync({
        body: {
          communityIds: input.communityIds,
          maxUses: input.maxUses ?? undefined,
          validUntil: input.validForMs === null ? undefined : new Date(Date.now() + input.validForMs).toISOString(),
        },
      });
      return invite.code;
    },
    [mutateAsync],
  );
  return { create, creating: mutation.isPending };
}

export function useDeleteInstanceInvite(): { remove(code: string): Promise<void>; removing: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...inviteControllerDeleteInviteMutation(),
    onSuccess: () => invalidateInviteQueries(queryClient),
  });
  const { mutateAsync } = mutation;
  const remove = useCallback(
    async (code: string) => {
      await mutateAsync({ path: { code } });
    },
    [mutateAsync],
  );
  return { remove, removing: mutation.isPending };
}

export const INVITE_EXPIRY_CHOICES = [
  { value: '86400000', label: '24 hours' },
  { value: '604800000', label: '7 days' },
  { value: '2592000000', label: '30 days' },
  { value: 'never', label: 'Never' },
] as const;

export const INVITE_PRESETS = [
  { id: 'one-day', label: '1 use, 24 hours', maxUses: 1, validForMs: 86_400_000 },
  { id: 'ten-week', label: '10 uses, 1 week', maxUses: 10, validForMs: 604_800_000 },
  { id: 'unlimited', label: 'Unlimited', maxUses: null, validForMs: null },
] as const;

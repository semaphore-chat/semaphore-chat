/**
 * A community's invites as its settings list them (#848 C4, U3a): the server's community-scoped list
 * (`GET /invite?communityId=`, #685: the invites the caller could create, to whoever may invite to the community),
 * creating one for this community, and deleting one (its creator, or `DELETE_INVITE` / `DELETE_INSTANCE_INVITE`, as
 * the server decides).
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useMemo } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  inviteControllerCreateInviteMutation,
  inviteControllerDeleteInviteMutation,
  inviteControllerGetInvitesOptions,
} from '../api-client/@tanstack/react-query.gen';
import type { InviteResponseDto } from '../api-client/types.gen';
import { getInstanceUrl } from '../config/env';
import { invalidateInviteQueries } from '../utils/queryInvalidation';

export type InviteState = 'active' | 'expired' | 'usedUp' | 'disabled';

export interface CommunityInvite {
  code: string;
  uses: number;
  /** Null: no limit. */
  maxUses: number | null;
  /** Null: never expires. */
  expiresAt: Date | null;
  createdAt: Date;
  /** Who made it: their display name or username, or null (a deleted account). */
  creatorName: string | null;
  creatorId: string | null;
  /** Every community the invite adds the joiner to (`defaultCommunities`). */
  communityIds: string[];
  state: InviteState;
}

/** Pure: what the list shows of one invite, at `now`. */
export function toCommunityInvite(dto: InviteResponseDto, now: number): CommunityInvite {
  const expiresAt = dto.validUntil ? new Date(dto.validUntil) : null;
  const state: InviteState = dto.disabled
    ? 'disabled'
    : expiresAt !== null && expiresAt.getTime() <= now
      ? 'expired'
      : dto.maxUses !== null && dto.uses >= dto.maxUses
        ? 'usedUp'
        : 'active';
  return {
    code: dto.code,
    uses: dto.uses,
    maxUses: dto.maxUses,
    expiresAt,
    createdAt: new Date(dto.createdAt),
    creatorName: dto.createdBy ? dto.createdBy.displayName || dto.createdBy.username : null,
    creatorId: dto.createdById,
    communityIds: dto.defaultCommunities.map((community) => community.communityId),
    state,
  };
}

/** The link someone opens to join (the join screen's route, as the classic invite pages copy it). */
export function inviteUrl(code: string): string {
  return `${getInstanceUrl()}/#/join/${code}`;
}

/** What the user may delete: `DELETE_INVITE` in this community, and the instance's `DELETE_INSTANCE_INVITE`. */
export interface InviteDeleteRights {
  community: boolean;
  instance: boolean;
}

/**
 * Pure: whether the user may delete the invite. Its creator may; so may `DELETE_INSTANCE_INVITE`. `DELETE_INVITE`
 * here suffices only when the invite names this community and no other: the server needs it in every community the
 * invite names (invite.service.ts `deleteInvite`), and this screen knows only this community's role.
 */
export function canDeleteInvite(
  invite: Pick<CommunityInvite, 'creatorId' | 'communityIds'>,
  myId: string | null,
  communityId: string,
  rights: InviteDeleteRights,
): boolean {
  if (myId !== null && invite.creatorId === myId) return true;
  if (rights.instance) return true;
  return rights.community && invite.communityIds.length > 0 && invite.communityIds.every((id) => id === communityId);
}

/** Discord's choices for "Expire after", in milliseconds; null is never. */
export const INVITE_EXPIRY_OPTIONS: readonly { label: string; ms: number | null }[] = [
  { label: '30 minutes', ms: 30 * 60_000 },
  { label: '1 hour', ms: 3_600_000 },
  { label: '6 hours', ms: 6 * 3_600_000 },
  { label: '12 hours', ms: 12 * 3_600_000 },
  { label: '1 day', ms: 24 * 3_600_000 },
  { label: '7 days', ms: 7 * 24 * 3_600_000 },
  { label: 'Never', ms: null },
];

/** Discord's default: 7 days. */
export const DEFAULT_INVITE_EXPIRY_MS = 7 * 24 * 3_600_000;

/** Discord's choices for "Max number of uses"; null is no limit. */
export const INVITE_MAX_USES_OPTIONS: readonly (number | null)[] = [null, 1, 5, 10, 25, 50, 100];

export function useCommunityInvites(
  communityId: string,
  { enabled = true }: { enabled?: boolean } = {},
): { invites: CommunityInvite[]; query: UseQueryResult<InviteResponseDto[]> } {
  const query = useQuery({ ...inviteControllerGetInvitesOptions({ query: { communityId } }), enabled });
  const { data } = query;
  // `dataUpdatedAt` is when the list arrived: an invite's state is read at that time, so a render never changes it.
  const at = query.dataUpdatedAt;
  const invites = useMemo(() => (data ?? []).map((dto) => toCommunityInvite(dto, at || Date.now())), [data, at]);
  return { invites, query: query as UseQueryResult<InviteResponseDto[]> };
}

export interface NewInvite {
  /** From now; null never expires. */
  expiresInMs: number | null;
  /** Null: no limit. */
  maxUses: number | null;
}

/** Creates an invite to this community only, and returns its code. */
export function useCreateInvite(communityId: string): { create(input: NewInvite): Promise<string>; creating: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...inviteControllerCreateInviteMutation(),
    onSuccess: () => invalidateInviteQueries(queryClient),
  });
  const { mutateAsync } = mutation;
  const create = useCallback(
    async ({ expiresInMs, maxUses }: NewInvite) => {
      const created = await mutateAsync({
        body: {
          communityIds: [communityId],
          ...(maxUses === null ? {} : { maxUses }),
          ...(expiresInMs === null ? {} : { validUntil: new Date(Date.now() + expiresInMs).toISOString() }),
        },
      });
      return created.code;
    },
    [communityId, mutateAsync],
  );
  return { create, creating: mutation.isPending };
}

export function useDeleteInvite(): { remove(code: string): Promise<void> } {
  const queryClient = useQueryClient();
  const { mutateAsync } = useMutation({
    ...inviteControllerDeleteInviteMutation(),
    onSuccess: () => invalidateInviteQueries(queryClient),
  });
  const remove = useCallback(
    async (code: string) => {
      await mutateAsync({ path: { code } });
    },
    [mutateAsync],
  );
  return { remove };
}

/**
 * A community's mention groups as its settings manage them (#848 C4, M2): the groups with their member counts, one
 * group's members, creating a group, renaming it, changing who it mentions and deleting it. The gates are the classic
 * tab's and the server's: `READ_ALIAS_GROUP` lists, `CREATE_ALIAS_GROUP` makes one, `UPDATE_ALIAS_GROUP` renames it,
 * `UPDATE_ALIAS_GROUP_MEMBER` changes its members, and `DELETE_ALIAS_GROUP` deletes it. The name is 1-50 letters, numbers, hyphens or underscores
 * (`CreateAliasGroupDto`, `UpdateAliasGroupDto`).
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  aliasGroupsControllerCreateAliasGroupMutation,
  aliasGroupsControllerDeleteAliasGroupMutation,
  aliasGroupsControllerGetAliasGroupOptions,
  aliasGroupsControllerGetCommunityAliasGroupsOptions,
  aliasGroupsControllerUpdateAliasGroupMutation,
  aliasGroupsControllerUpdateMembersMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { AliasGroupSummaryDto, AliasGroupWithMembersDto } from '../api-client/types.gen';
import { RBAC_ACTIONS } from '../constants/rbacActions';
import { invalidateAliasGroupQueries } from '../utils/queryInvalidation';
import { getErrorMessage } from '../utils/format';
import { getHttpStatus } from '../utils/httpError';
import type { HeldActions } from './communitySettings';

export interface MentionGroupRights {
  /** See the groups (`READ_ALIAS_GROUP`). */
  read: boolean;
  /** Make one (`CREATE_ALIAS_GROUP`). */
  create: boolean;
  /** Rename it (`UPDATE_ALIAS_GROUP`). */
  update: boolean;
  /** Change its members (`UPDATE_ALIAS_GROUP_MEMBER`). */
  updateMembers: boolean;
  /** Delete it (`DELETE_ALIAS_GROUP`). */
  remove: boolean;
}

const holds = (held: HeldActions, action: string) => held === 'all' || held.has(action);

/** Pure: what the user may do in the Mention groups section, from the actions they hold in the community. */
export function mentionGroupRights(held: HeldActions): MentionGroupRights {
  const A = RBAC_ACTIONS;
  return {
    read: holds(held, A.READ_ALIAS_GROUP),
    create: holds(held, A.CREATE_ALIAS_GROUP),
    update: holds(held, A.UPDATE_ALIAS_GROUP),
    updateMembers: holds(held, A.UPDATE_ALIAS_GROUP_MEMBER),
    remove: holds(held, A.DELETE_ALIAS_GROUP),
  };
}

/** The server's limits and pattern (`CreateAliasGroupDto`). */
export const GROUP_NAME_MAX = 50;
export const GROUP_NAME_PATTERN = /^[a-zA-Z0-9_-]+$/;

/** Pure: what is wrong with a group name, or null. */
export function groupNameError(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed.length === 0) return 'Enter a name for the group.';
  if (trimmed.length > GROUP_NAME_MAX) return `Use at most ${GROUP_NAME_MAX} characters.`;
  if (!GROUP_NAME_PATTERN.test(trimmed)) return 'Use letters, numbers, hyphens and underscores only.';
  return null;
}

/** Pure: words for a failed save (a 409 is the name already taken). */
export function groupSaveMessage(error: unknown): string {
  if (getHttpStatus(error) === 409) return 'A group with that name already exists. Pick another name.';
  if (getHttpStatus(error) === 403) return getErrorMessage(error, "You can't change this group any more.");
  return "Couldn't save the group. Try again.";
}

const NO_GROUPS: AliasGroupSummaryDto[] = [];

export function useCommunityMentionGroups(
  communityId: string,
  { enabled = true }: { enabled?: boolean } = {},
): { groups: AliasGroupSummaryDto[]; query: UseQueryResult<AliasGroupSummaryDto[]> } {
  const query = useQuery({
    ...aliasGroupsControllerGetCommunityAliasGroupsOptions({ path: { communityId } }),
    enabled: enabled && !!communityId,
  });
  return { groups: query.data ?? NO_GROUPS, query: query as UseQueryResult<AliasGroupSummaryDto[]> };
}

export function useMentionGroupDetails(
  groupId: string | null,
  { enabled = true }: { enabled?: boolean } = {},
): { group: AliasGroupWithMembersDto | null; query: UseQueryResult<AliasGroupWithMembersDto> } {
  const query = useQuery({
    ...aliasGroupsControllerGetAliasGroupOptions({ path: { groupId: groupId ?? '' } }),
    enabled: enabled && groupId !== null,
  });
  return { group: query.data ?? null, query: query as UseQueryResult<AliasGroupWithMembersDto> };
}

/** Create, rename, change members, delete. Every change refreshes the lists and any open group. */
export function useMentionGroupAdmin(communityId: string): {
  create(name: string, memberIds: string[]): Promise<void>;
  rename(groupId: string, name: string): Promise<void>;
  setMembers(groupId: string, memberIds: string[]): Promise<void>;
  remove(groupId: string): Promise<void>;
  creating: boolean;
  saving: boolean;
  removing: boolean;
} {
  const queryClient = useQueryClient();
  const onSuccess = () => invalidateAliasGroupQueries(queryClient);
  const createMutation = useMutation({ ...aliasGroupsControllerCreateAliasGroupMutation(), onSuccess });
  const renameMutation = useMutation({ ...aliasGroupsControllerUpdateAliasGroupMutation(), onSuccess });
  const membersMutation = useMutation({ ...aliasGroupsControllerUpdateMembersMutation(), onSuccess });
  const deleteMutation = useMutation({ ...aliasGroupsControllerDeleteAliasGroupMutation(), onSuccess });
  const { mutateAsync: createGroup } = createMutation;
  const { mutateAsync: renameGroup } = renameMutation;
  const { mutateAsync: updateMembers } = membersMutation;
  const { mutateAsync: deleteGroup } = deleteMutation;

  const create = useCallback(
    async (name: string, memberIds: string[]) => {
      await createGroup({ path: { communityId }, body: { name: name.trim(), memberIds } });
    },
    [communityId, createGroup],
  );
  const rename = useCallback(
    async (groupId: string, name: string) => {
      await renameGroup({ path: { groupId }, body: { name: name.trim() } });
    },
    [renameGroup],
  );
  const setMembers = useCallback(
    async (groupId: string, memberIds: string[]) => {
      await updateMembers({ path: { groupId }, body: { memberIds } });
    },
    [updateMembers],
  );
  const remove = useCallback(
    async (groupId: string) => {
      await deleteGroup({ path: { groupId } });
    },
    [deleteGroup],
  );
  return {
    create,
    rename,
    setMembers,
    remove,
    creating: createMutation.isPending,
    saving: renameMutation.isPending || membersMutation.isPending,
    removing: deleteMutation.isPending,
  };
}


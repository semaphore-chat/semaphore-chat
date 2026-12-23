/**
 * Managing a community's people in the new shell (#848 C4, U3b): who may do what, the roles in rank order with their
 * member counts, creating, renaming, editing, deleting and moving a role, the people a role is given to, and a
 * member's roles and moderation (adding, removing, kicking, banning, a timeout).
 *
 * The gates are the classic Roles and Members tabs' and the server's: roles need `READ_ROLE` to be listed and
 * `CREATE_ROLE` / `UPDATE_ROLE` / `DELETE_ROLE` for each action; assigning anyone a role is `UPDATE_MEMBER`; the
 * member list's own actions are `CREATE_MEMBER` (add), `UPDATE_MEMBER` (change roles), `DELETE_MEMBER` (remove),
 * `KICK_USER`, `BAN_USER` and `TIMEOUT_USER`. The instance OWNER passes every check. Rank rules (only roles below
 * yours, never your own or a higher one) are the server's: the UI hides what the actions say it may try and shows the
 * server's refusal in words.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useMemo } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  membershipControllerCreateMutation,
  membershipControllerRemoveMutation,
  moderationControllerBanUserMutation,
  moderationControllerKickUserMutation,
  moderationControllerRemoveTimeoutMutation,
  moderationControllerTimeoutUserMutation,
  rolesControllerAssignRoleToUserMutation,
  rolesControllerCreateCommunityRoleMutation,
  rolesControllerDeleteRoleMutation,
  rolesControllerGetCommunityRolesOptions,
  rolesControllerGetUserRolesForCommunityOptions,
  rolesControllerGetUsersForRoleOptions,
  rolesControllerRemoveRoleFromUserMutation,
  rolesControllerReorderRolesMutation,
  rolesControllerResetDefaultCommunityRolesMutation,
  rolesControllerUpdateRoleMutation,
  userControllerSearchUsersOptions,
} from '../api-client/@tanstack/react-query.gen';
import type {
  CreateRoleDto,
  MembershipResponseDto,
  RoleDto,
  UpdateRoleDto,
} from '../api-client/types.gen';
import { ACTION_DESCRIPTIONS, ACTION_LABELS, PERMISSION_GROUPS, RBAC_ACTIONS, type RbacAction } from '../constants/rbacActions';
import { useAllCommunityMembers } from '../hooks/useAllCommunityMembers';
import { useDebounce } from '../hooks/useDebounce';
import { keptOtherChanges, roleUpdateBody, type RoleDisplay } from '../utils/concurrentEdits';
import { invalidateAllRoleQueries, invalidateMemberQueries, invalidateModerationQueries, invalidateTimeoutQueries } from '../utils/queryInvalidation';
import { getErrorMessage } from '../utils/format';
import { getHttpStatus } from '../utils/httpError';
import type { HeldActions } from './communitySettings';

// ---------------------------------------------------------------------------------------------------------------
// Rights

export interface RoleAdminRights {
  /** See the roles and their permissions (`READ_ROLE`). */
  read: boolean;
  /** Create a role (`CREATE_ROLE`). */
  create: boolean;
  /** Rename a role, change its permissions, move it and reset the default roles (`UPDATE_ROLE`). */
  update: boolean;
  /** Delete a custom role (`DELETE_ROLE`). */
  remove: boolean;
  /** Give a role to a member and take it away (`UPDATE_MEMBER`). */
  assign: boolean;
}

export interface MemberAdminRights {
  /** Add someone to the community (`CREATE_MEMBER`). */
  add: boolean;
  /** Change a member's roles (`UPDATE_MEMBER`). */
  update: boolean;
  /** Remove someone from the community (`DELETE_MEMBER`). */
  remove: boolean;
  /** Kick someone (`KICK_USER`). */
  kick: boolean;
  /** Ban someone (`BAN_USER`). */
  ban: boolean;
  /** Time someone out (`TIMEOUT_USER`). */
  timeout: boolean;
}

const holds = (held: HeldActions, action: string) => held === 'all' || held.has(action);

/** Pure: what the user may do to the community's roles, from the actions they hold in it. */
export function roleAdminRights(held: HeldActions): RoleAdminRights {
  const A = RBAC_ACTIONS;
  return {
    read: holds(held, A.READ_ROLE),
    create: holds(held, A.CREATE_ROLE),
    update: holds(held, A.UPDATE_ROLE),
    remove: holds(held, A.DELETE_ROLE),
    assign: holds(held, A.UPDATE_MEMBER),
  };
}

/** Pure: what the user may do to the community's members, from the actions they hold in it. */
export function memberAdminRights(held: HeldActions): MemberAdminRights {
  const A = RBAC_ACTIONS;
  return {
    add: holds(held, A.CREATE_MEMBER),
    update: holds(held, A.UPDATE_MEMBER),
    remove: holds(held, A.DELETE_MEMBER),
    kick: holds(held, A.KICK_USER),
    ban: holds(held, A.BAN_USER),
    timeout: holds(held, A.TIMEOUT_USER),
  };
}

// ---------------------------------------------------------------------------------------------------------------
// Roles

const NO_ROLES: RoleDto[] = [];

export function useCommunityRoles(communityId: string, { enabled = true }: { enabled?: boolean } = {}) {
  const query = useQuery({ ...rolesControllerGetCommunityRolesOptions({ path: { communityId } }), enabled: enabled && !!communityId });
  return { roles: query.data?.roles ?? NO_ROLES, query };
}

/** The server's limit (`CreateRoleDto`, `UpdateRoleDto`). */
export const ROLE_NAME_MAX = 50;

/** Pure: what is wrong with a role name, or null. */
export function roleNameError(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed.length === 0) return 'Enter a name for the role.';
  if (trimmed.length > ROLE_NAME_MAX) return `Use at most ${ROLE_NAME_MAX} characters.`;
  return null;
}

/** Pure: words for a failed create or save. A 409 is a taken name, or a role that changed meanwhile. */
export function roleSaveMessage(error: unknown, verb: 'create' | 'save'): string {
  if (getHttpStatus(error) === 409) {
    const message = getErrorMessage(error, '');
    return message === '' || message.includes('already exists') ? 'A role with that name already exists. Pick another name.' : message;
  }
  if (getHttpStatus(error) === 403) {
    return verb === 'create'
      ? getErrorMessage(error, "You can't create roles here any more.")
      : getErrorMessage(error, "You can't change this role any more.");
  }
  return verb === 'create' ? "Couldn't create the role. Try again." : "Couldn't save the role. Try again.";
}

/** Pure: whether the server's roles carry a name colour and grouping. An older server leaves both out. */
export const hasRoleDisplayFields = (roles: readonly Partial<Pick<RoleDto, 'colour' | 'hoist'>>[]): boolean =>
  roles.some((role) => role.colour !== undefined || role.hoist !== undefined);

/** Pure: whether a role is the fixed default everyone gets. It stays last, and cannot be renamed or deleted. */
export function isMemberRole(role: Pick<RoleDto, 'isDefault' | 'name'>): boolean {
  return role.isDefault && role.name === 'Member';
}

/** Pure: the role may be deleted. The defaults (Community Admin, Moderator, Member) cannot. */
export function canDeleteRole(role: Pick<RoleDto, 'isDefault'>, rights: Pick<RoleAdminRights, 'remove'>): boolean {
  return rights.remove && !role.isDefault;
}

/** Pure: the roles that can move, in their stored order: everything but Member, which is fixed last. */
export const movableRoles = (roles: readonly RoleDto[]): RoleDto[] => roles.filter((role) => !isMemberRole(role));

/**
 * Pure: the role order after moving a role one place, as the reorder endpoint takes it (Member left out; it stays
 * last), or null when it cannot move. Only roles below the user's rank may move; the server enforces that and says so.
 */
export function moveRoleOrder(roles: readonly RoleDto[], roleId: string, direction: 'up' | 'down'): string[] | null {
  const movable = movableRoles(roles);
  const from = movable.findIndex((role) => role.id === roleId);
  if (from === -1) return null;
  const to = direction === 'up' ? from - 1 : from + 1;
  if (to < 0 || to >= movable.length) return null;
  const ids = movable.map((role) => role.id);
  [ids[from], ids[to]] = [ids[to], ids[from]];
  return ids;
}

/** Pure: how many members hold each role (from the full member list, whose rows carry their roles). */
export function roleMemberCounts(members: readonly MembershipResponseDto[]): ReadonlyMap<string, number> {
  const counts = new Map<string, number>();
  for (const member of members) {
    for (const role of member.roles ?? []) counts.set(role.id, (counts.get(role.id) ?? 0) + 1);
  }
  return counts;
}

/** The roles members hold, for the counts beside each role. */
export function useRoleMemberCounts(
  communityId: string,
  { enabled = true }: { enabled?: boolean } = {},
): { counts: ReadonlyMap<string, number>; status: 'pending' | 'error' | 'success' } {
  const query = useAllCommunityMembers(communityId, { enabled: enabled && !!communityId });
  const counts = useMemo(() => roleMemberCounts(query.data ?? []), [query.data]);
  return { counts, status: query.status };
}

export interface RoleDraft {
  name: string;
  actions: string[];
  /** Left out when the role cannot have one (Member, an older server). */
  colour?: string | null;
  hoist?: boolean;
}

/** Create, rename, edit, delete, move and reset the community's roles. Every change refreshes the roles everywhere. */
export function useRoleAdmin(communityId: string): {
  create(input: RoleDraft): Promise<void>;
  /** `opened` is the role as the editor opened it. Resolves true when someone else's changes were kept too. */
  update(opened: Pick<RoleDto, 'id' | 'name' | 'actions'> & RoleDisplay, input: RoleDraft): Promise<boolean>;
  remove(roleId: string): Promise<void>;
  reorder(roleIds: string[]): Promise<void>;
  resetDefaults(): Promise<void>;
  creating: boolean;
  saving: boolean;
  removing: boolean;
  moving: boolean;
  resetting: boolean;
} {
  const queryClient = useQueryClient();
  const onSuccess = () => invalidateAllRoleQueries(queryClient);
  const createMutation = useMutation({ ...rolesControllerCreateCommunityRoleMutation(), onSuccess });
  const updateMutation = useMutation({ ...rolesControllerUpdateRoleMutation(), onSuccess });
  const deleteMutation = useMutation({ ...rolesControllerDeleteRoleMutation(), onSuccess });
  const reorderMutation = useMutation({ ...rolesControllerReorderRolesMutation(), onSuccess });
  const resetMutation = useMutation({ ...rolesControllerResetDefaultCommunityRolesMutation(), onSuccess });
  const { mutateAsync: createRole } = createMutation;
  const { mutateAsync: updateRole } = updateMutation;
  const { mutateAsync: deleteRole } = deleteMutation;
  const { mutateAsync: reorderRoles } = reorderMutation;
  const { mutateAsync: reset } = resetMutation;

  const create = useCallback(
    async ({ name, actions, colour, hoist }: RoleDraft) => {
      await createRole({
        path: { communityId },
        body: { name: name.trim(), actions: actions as CreateRoleDto['actions'], ...(colour && { colour }), ...(hoist && { hoist }) },
      });
    },
    [communityId, createRole],
  );
  const update = useCallback(
    async (opened: Pick<RoleDto, 'id' | 'name' | 'actions'> & RoleDisplay, { name, actions, colour, hoist }: RoleDraft) => {
      const body: UpdateRoleDto = roleUpdateBody(opened, { name, actions: actions as RoleDto['actions'], colour, hoist });
      const saved = await updateRole({ path: { communityId, roleId: opened.id }, body });
      return (
        keptOtherChanges(actions, saved.actions) ||
        (colour !== undefined && saved.colour !== colour) ||
        (hoist !== undefined && saved.hoist !== hoist)
      );
    },
    [communityId, updateRole],
  );
  const remove = useCallback(
    async (roleId: string) => {
      await deleteRole({ path: { communityId, roleId } });
    },
    [communityId, deleteRole],
  );
  const reorder = useCallback(
    async (roleIds: string[]) => {
      await reorderRoles({ path: { communityId }, body: { roleIds } });
    },
    [communityId, reorderRoles],
  );
  const resetDefaults = useCallback(async () => {
    await reset({ path: { communityId } });
  }, [communityId, reset]);

  return {
    create,
    update,
    remove,
    reorder,
    resetDefaults,
    creating: createMutation.isPending,
    saving: updateMutation.isPending,
    removing: deleteMutation.isPending,
    moving: reorderMutation.isPending,
    resetting: resetMutation.isPending,
  };
}

// ---------------------------------------------------------------------------------------------------------------
// A role's people

export interface CommunityPerson {
  userId: string;
  name: string;
  username: string;
  avatarFileId: string | null;
}

const personName = (person: { username: string; displayName?: string | null }) => person.displayName || person.username;

const byName = (a: CommunityPerson, b: CommunityPerson) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' });

/** Fold a search: case and accents do not matter ("Zoe" finds "Zoë"). */
const fold = (text: string) =>
  text
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLocaleLowerCase();

/** Pure: whether a person matches a search by name or username. */
export function personMatches(person: Pick<CommunityPerson, 'name' | 'username'>, search: string): boolean {
  const needle = fold(search.trim());
  return needle === '' || fold(person.name).includes(needle) || fold(person.username).includes(needle);
}

/** The people a role is given to. */
export function useRoleMembers(communityId: string, roleId: string | null, { enabled = true }: { enabled?: boolean } = {}) {
  const query = useQuery({
    ...rolesControllerGetUsersForRoleOptions({ path: { communityId, roleId: roleId ?? '' } }),
    enabled: enabled && roleId !== null,
  });
  const data = query.data;
  const people = useMemo(
    () =>
      (data ?? [])
        .map((person) => ({
          userId: person.userId,
          name: personName(person),
          username: person.username,
          avatarFileId: null,
        }))
        .sort(byName),
    [data],
  );
  return { people, query };
}

/** Give a role to someone and take it away; both need `UPDATE_MEMBER`. */
export function useRoleMemberChanges(communityId: string): {
  assign(userId: string, roleId: string): Promise<void>;
  unassign(userId: string, roleId: string): Promise<void>;
  saving: boolean;
} {
  const queryClient = useQueryClient();
  const onSuccess = () => invalidateAllRoleQueries(queryClient);
  const assignMutation = useMutation({ ...rolesControllerAssignRoleToUserMutation(), onSuccess });
  const removeMutation = useMutation({ ...rolesControllerRemoveRoleFromUserMutation(), onSuccess });
  const { mutateAsync: assignRole } = assignMutation;
  const { mutateAsync: removeRole } = removeMutation;
  const assign = useCallback(
    async (userId: string, roleId: string) => {
      await assignRole({ path: { communityId }, body: { userId, roleId } });
    },
    [communityId, assignRole],
  );
  const unassign = useCallback(
    async (userId: string, roleId: string) => {
      await removeRole({ path: { communityId, userId, roleId } });
    },
    [communityId, removeRole],
  );
  return { assign, unassign, saving: assignMutation.isPending || removeMutation.isPending };
}

/** The roles one member holds (for Change roles). */
export function useMemberRoles(communityId: string, userId: string | null, { enabled = true }: { enabled?: boolean } = {}) {
  const query = useQuery({
    ...rolesControllerGetUserRolesForCommunityOptions({ path: { communityId, userId: userId ?? '' } }),
    enabled: enabled && userId !== null,
  });
  const data = query.data;
  const roleIds = useMemo(() => (data ? new Set(data.roles.map((role) => role.id)) : null), [data]);
  return { roleIds, query };
}

// ---------------------------------------------------------------------------------------------------------------
// Permission groups for the role editor

export interface PermissionRow {
  action: string;
  label: string;
  description: string;
}

export interface PermissionGroup {
  title: string;
  actions: PermissionRow[];
}

/** Every permission the editor can grant (the grouped ones: the role DTO's action enum). */
export const PERMISSION_ACTIONS: readonly string[] = Object.values(PERMISSION_GROUPS).flat();

/**
 * Pure: the permission groups matching a search by label or description, with plain labels and one-line
 * descriptions. An empty search shows every group. Raw action constants are never shown.
 */
export function permissionGroups(search: string): PermissionGroup[] {
  const needle = fold(search.trim());
  return Object.entries(PERMISSION_GROUPS)
    .map(([title, actions]) => ({
      title,
      actions: actions
        .filter((action) => {
          const label = ACTION_LABELS[action as RbacAction];
          const description = ACTION_DESCRIPTIONS[action as RbacAction];
          return needle === '' || fold(label).includes(needle) || fold(description).includes(needle);
        })
        .map((action) => ({
          action,
          label: ACTION_LABELS[action as RbacAction],
          description: ACTION_DESCRIPTIONS[action as RbacAction],
        })),
    }))
    .filter((group) => group.actions.length > 0);
}

// ---------------------------------------------------------------------------------------------------------------
// Members

const NO_MEMBERS: MembershipResponseDto[] = [];

/** Pure: a member's name as the row shows it (their display name, else their username). */
export function memberName(member: Pick<MembershipResponseDto, 'user'>): string {
  return member.user ? member.user.displayName || member.user.username : 'Deleted user';
}

/** Pure: whether a community member matches a search by name or username. */
export function memberMatches(member: Pick<MembershipResponseDto, 'user'>, search: string): boolean {
  if (!member.user) return false;
  return personMatches({ name: memberName(member), username: member.user.username }, search);
}

/** Pure: a member's roles, highest rank first (their default Member last). */
export function memberRoles(member: Pick<MembershipResponseDto, 'roles'>): RoleDto[] {
  return [...(member.roles ?? [])].sort((a, b) => a.position - b.position || a.name.localeCompare(b.name));
}

export function useCommunityMembers(communityId: string, { enabled = true }: { enabled?: boolean } = {}) {
  const query = useAllCommunityMembers(communityId, { enabled: enabled && !!communityId });
  return { members: query.data ?? NO_MEMBERS, query };
}

const ADD_SEARCH_DELAY_MS = 300;
const ADD_SEARCH_LIMIT = 25;

/**
 * People matching the search who are not in the community yet, for Add member. The server lets a community admin
 * search (the instance's user list needs READ_USER), and answers an empty search with nobody unless you may read it.
 */
export function useAddableUsers(
  communityId: string,
  memberUserIds: ReadonlySet<string>,
  search: string,
  { enabled = true }: { enabled?: boolean } = {},
): { people: CommunityPerson[]; status: 'pending' | 'error' | 'success'; retry(): void } {
  const text = search.trim();
  const debounced = useDebounce(text, ADD_SEARCH_DELAY_MS);
  const query = useQuery({
    ...userControllerSearchUsersOptions({ query: { q: debounced, communityId, limit: ADD_SEARCH_LIMIT } }),
    enabled: enabled && !!communityId,
  });
  const { data, refetch } = query;
  const people = useMemo(
    () =>
      (data ?? [])
        .filter((user) => !memberUserIds.has(user.id))
        .map((user) => ({
          userId: user.id,
          name: personName(user),
          username: user.username,
          avatarFileId: user.avatarUrl ?? null,
        }))
        .sort(byName),
    [data, memberUserIds],
  );
  const retry = useCallback(() => void refetch(), [refetch]);
  return { people, status: text !== debounced ? 'pending' : query.status, retry };
}

export interface KickOptions {
  reason?: string;
}

export interface BanOptions {
  reason?: string;
  /** ISO time the ban ends; left out: permanent. */
  expiresAt?: string;
}

export interface TimeoutOptions {
  durationSeconds: number;
  reason?: string;
}

/** Add, remove, kick, ban and time out members. Every change refreshes the member list. */
export function useMemberAdmin(communityId: string): {
  add(userId: string): Promise<void>;
  remove(userId: string): Promise<void>;
  kick(userId: string, options?: KickOptions): Promise<void>;
  ban(userId: string, options?: BanOptions): Promise<void>;
  timeout(userId: string, options: TimeoutOptions): Promise<void>;
  removeTimeout(userId: string, options?: KickOptions): Promise<void>;
  adding: boolean;
  removing: boolean;
  moderating: boolean;
} {
  const queryClient = useQueryClient();
  const onMemberChange = () => invalidateMemberQueries(queryClient);
  const addMutation = useMutation({ ...membershipControllerCreateMutation(), onSuccess: onMemberChange });
  const removeMutation = useMutation({ ...membershipControllerRemoveMutation(), onSuccess: onMemberChange });
  const kickMutation = useMutation({
    ...moderationControllerKickUserMutation(),
    onSuccess: () => {
      onMemberChange();
      invalidateModerationQueries(queryClient);
    },
  });
  const banMutation = useMutation({
    ...moderationControllerBanUserMutation(),
    onSuccess: () => {
      onMemberChange();
      invalidateModerationQueries(queryClient);
    },
  });
  const timeoutMutation = useMutation({
    ...moderationControllerTimeoutUserMutation(),
    onSuccess: () => {
      invalidateTimeoutQueries(queryClient);
      invalidateModerationQueries(queryClient);
    },
  });
  const removeTimeoutMutation = useMutation({
    ...moderationControllerRemoveTimeoutMutation(),
    onSuccess: () => {
      invalidateTimeoutQueries(queryClient);
      invalidateModerationQueries(queryClient);
    },
  });
  const { mutateAsync: createMembership } = addMutation;
  const { mutateAsync: removeMembership } = removeMutation;
  const { mutateAsync: kickUser } = kickMutation;
  const { mutateAsync: banUser } = banMutation;
  const { mutateAsync: timeoutUser } = timeoutMutation;
  const { mutateAsync: liftTimeout } = removeTimeoutMutation;

  const add = useCallback(
    async (userId: string) => {
      await createMembership({ body: { userId, communityId } });
    },
    [communityId, createMembership],
  );
  const remove = useCallback(
    async (userId: string) => {
      await removeMembership({ path: { userId, communityId } });
    },
    [communityId, removeMembership],
  );
  const kick = useCallback(
    async (userId: string, options: KickOptions = {}) => {
      await kickUser({ path: { communityId, userId }, body: options });
    },
    [communityId, kickUser],
  );
  const ban = useCallback(
    async (userId: string, options: BanOptions = {}) => {
      await banUser({ path: { communityId, userId }, body: options });
    },
    [communityId, banUser],
  );
  const timeout = useCallback(
    async (userId: string, options: TimeoutOptions) => {
      await timeoutUser({ path: { communityId, userId }, body: options });
    },
    [communityId, timeoutUser],
  );
  const removeTimeout = useCallback(
    async (userId: string, options: KickOptions = {}) => {
      await liftTimeout({ path: { communityId, userId }, body: options });
    },
    [communityId, liftTimeout],
  );

  return {
    add,
    remove,
    kick,
    ban,
    timeout,
    removeTimeout,
    adding: addMutation.isPending,
    removing: removeMutation.isPending,
    moderating: kickMutation.isPending || banMutation.isPending || timeoutMutation.isPending || removeTimeoutMutation.isPending,
  };
}

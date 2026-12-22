/**
 * Instance admin > Roles (#848 C4): the instance-level roles and their permissions, as the classic Roles page edits
 * them. The list is `READ_INSTANCE_SETTINGS`; create, update and delete are `UPDATE_INSTANCE_SETTINGS`; a role's users
 * are `READ_USER`; assigning or removing one is `UPDATE_USER` (`roles.controller.ts`).
 *
 * Every permission is shown with the shared human label and description (`constants/rbacActions`), never the raw
 * action constant.
 *
 * Headless: no UI imports.
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  rolesControllerCreateInstanceRoleMutation,
  rolesControllerDeleteInstanceRoleMutation,
  rolesControllerGetInstanceRoleUsersOptions,
  rolesControllerGetInstanceRolesOptions,
  rolesControllerRemoveInstanceRoleMutation,
  rolesControllerUpdateInstanceRoleMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { ErrorResponseDto, RbacAction, RoleDto, RoleUserDto } from '../api-client/types.gen';
import { ACTION_DESCRIPTIONS, ACTION_LABELS, RBAC_ACTIONS } from '../constants/rbacActions';
import { keptOtherChanges, roleUpdateBody } from '../utils/concurrentEdits';
import { invalidateInstanceRoleQueries } from '../utils/queryInvalidation';

export interface InstanceAdminAction {
  action: RbacAction;
  label: string;
  description: string;
  category: string;
}

const CATALOG: readonly { action: RbacAction; category: string }[] = [
  { action: RBAC_ACTIONS.READ_INSTANCE_SETTINGS, category: 'Settings' },
  { action: RBAC_ACTIONS.UPDATE_INSTANCE_SETTINGS, category: 'Settings' },
  { action: RBAC_ACTIONS.READ_INSTANCE_STATS, category: 'Settings' },
  { action: RBAC_ACTIONS.MANAGE_USER_STORAGE, category: 'Storage' },
  { action: RBAC_ACTIONS.READ_USER, category: 'Users' },
  { action: RBAC_ACTIONS.UPDATE_USER, category: 'Users' },
  { action: RBAC_ACTIONS.BAN_USER, category: 'Users' },
  { action: RBAC_ACTIONS.DELETE_USER, category: 'Users' },
  { action: RBAC_ACTIONS.READ_INSTANCE_INVITE, category: 'Invites' },
  { action: RBAC_ACTIONS.CREATE_INSTANCE_INVITE, category: 'Invites' },
  { action: RBAC_ACTIONS.DELETE_INSTANCE_INVITE, category: 'Invites' },
  { action: RBAC_ACTIONS.UPDATE_INSTANCE_INVITE, category: 'Invites' },
];

/** Every instance permission, by the group the role editor shows it in. */
export const INSTANCE_ADMIN_ACTIONS: readonly InstanceAdminAction[] = CATALOG.map(({ action, category }) => ({
  action,
  category,
  label: ACTION_LABELS[action],
  description: ACTION_DESCRIPTIONS[action],
}));

export const INSTANCE_ADMIN_CATEGORIES: readonly string[] = ['Settings', 'Storage', 'Users', 'Invites'];

/** The role the server seeds with every instance permission; its name cannot change and it cannot be deleted. */
export const DEFAULT_INSTANCE_ROLE = 'Instance Admin';

export function isDefaultInstanceRole(role: Pick<RoleDto, 'name'>): boolean {
  return role.name === DEFAULT_INSTANCE_ROLE;
}

export function permissionCount(count: number): string {
  return `${count} ${count === 1 ? 'permission' : 'permissions'}`;
}

export function useInstanceRoles(enabled = true): { roles: RoleDto[]; query: UseQueryResult<RoleDto[], ErrorResponseDto> } {
  const query = useQuery({ ...rolesControllerGetInstanceRolesOptions(), enabled });
  return { roles: query.data ?? [], query };
}

export function useInstanceRoleMembers(roleId: string, enabled: boolean): {
  members: RoleUserDto[];
  query: UseQueryResult<RoleUserDto[], ErrorResponseDto>;
} {
  const query = useQuery({ ...rolesControllerGetInstanceRoleUsersOptions({ path: { roleId } }), enabled });
  return { members: query.data ?? [], query };
}

export function useInstanceRoleEditor(): {
  create(name: string, actions: RbacAction[]): Promise<void>;
  /** `opened` is the role as the editor opened it. Resolves true when someone else's changes were kept too. */
  update(opened: Pick<RoleDto, 'id' | 'name' | 'actions'>, name: string, actions: RbacAction[]): Promise<boolean>;
  remove(roleId: string): Promise<void>;
  saving: boolean;
} {
  const queryClient = useQueryClient();
  const onSuccess = () => invalidateInstanceRoleQueries(queryClient);
  const createMutation = useMutation({ ...rolesControllerCreateInstanceRoleMutation(), onSuccess });
  const updateMutation = useMutation({ ...rolesControllerUpdateInstanceRoleMutation(), onSuccess });
  const deleteMutation = useMutation({ ...rolesControllerDeleteInstanceRoleMutation(), onSuccess });
  const { mutateAsync: createRole } = createMutation;
  const { mutateAsync: updateRole } = updateMutation;
  const { mutateAsync: deleteRole } = deleteMutation;

  const create = useCallback(
    async (name: string, actions: RbacAction[]) => {
      await createRole({ body: { name, actions } });
    },
    [createRole],
  );
  const update = useCallback(
    async (opened: Pick<RoleDto, 'id' | 'name' | 'actions'>, name: string, actions: RbacAction[]) => {
      const saved = await updateRole({ path: { roleId: opened.id }, body: roleUpdateBody(opened, { name, actions }) });
      return keptOtherChanges(actions, saved.actions);
    },
    [updateRole],
  );
  const remove = useCallback(
    async (roleId: string) => {
      await deleteRole({ path: { roleId } });
    },
    [deleteRole],
  );
  return {
    create,
    update,
    remove,
    saving: createMutation.isPending || updateMutation.isPending || deleteMutation.isPending,
  };
}

/** Take one user out of one role, from the role's member list. */
export function useRemoveInstanceRoleMember(roleId: string): {
  remove(userId: string): Promise<void>;
  removing: boolean;
} {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...rolesControllerRemoveInstanceRoleMutation(),
    onSuccess: () => invalidateInstanceRoleQueries(queryClient),
  });
  const { mutateAsync } = mutation;
  const remove = useCallback(
    async (userId: string) => {
      await mutateAsync({ path: { roleId, userId } });
    },
    [roleId, mutateAsync],
  );
  return { remove, removing: mutation.isPending };
}

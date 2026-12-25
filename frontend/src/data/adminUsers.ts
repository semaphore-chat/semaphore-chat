/**
 * Instance admin > Users (#848 C4): the instance's accounts and the admin actions on them, each one the server's own
 * endpoint and gate (`READ_USER`, `UPDATE_USER`, `BAN_USER`, `DELETE_USER`; instance role assignment is
 * `roles/instance`, `UPDATE_USER` with the roles list's `READ_INSTANCE_SETTINGS`).
 *
 * Headless: no UI imports.
 */
import { useCallback, useMemo } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  rolesControllerAssignInstanceRoleMutation,
  rolesControllerGetInstanceRoleUsersOptions,
  rolesControllerGetInstanceRolesOptions,
  rolesControllerRemoveInstanceRoleMutation,
  userControllerDeleteUserMutation,
  userControllerFindAllUsersAdminOptions,
  userControllerRemoveProviderLinkMutation,
  userControllerSetBanStatusMutation,
  userControllerSetUserPasswordMutation,
  userControllerUpdateUserRoleMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { AdminUserEntity, AdminUserListResponseDto, ErrorResponseDto, RoleDto, RoleUserDto } from '../api-client/types.gen';
import { invalidateInstanceRoleQueries } from '../utils/queryInvalidation';
import { byMutation, byOperation } from '../utils/operationKey';

export type AdminUserStatusFilter = 'all' | 'active' | 'banned';
export type AdminUserRoleFilter = 'all' | 'OWNER' | 'USER';

export interface AdminUserFilters {
  search: string;
  status: AdminUserStatusFilter;
  role: AdminUserRoleFilter;
}

/** The instance's accounts, filtered. The first hundred. */
export function useAdminUsers(
  filters: AdminUserFilters,
  enabled = true,
): {
  users: AdminUserEntity[];
  query: UseQueryResult<AdminUserListResponseDto, ErrorResponseDto>;
} {
  const query = useQuery({
    ...userControllerFindAllUsersAdminOptions({
      query: {
        search: filters.search.trim() || undefined,
        banned:
          filters.status === 'all'
            ? undefined
            : filters.status === 'banned'
              ? 'true'
              : 'false',
        role: filters.role === 'all' ? undefined : filters.role,
        limit: 100,
      },
    }),
    enabled,
  });
  return { users: query.data?.users ?? [], query };
}

/** The instance roles a user can be given (the dialog's list). */
export function useInstanceRoleChoices(enabled: boolean): {
  roles: RoleDto[];
  query: UseQueryResult<RoleDto[], ErrorResponseDto>;
} {
  const query = useQuery({ ...rolesControllerGetInstanceRolesOptions(), enabled });
  return { roles: query.data ?? [], query };
}

/** The users assigned to one instance role, for the dialog's on/off switch. */
export function useInstanceRoleUsers(roleId: string, enabled: boolean): {
  userIds: ReadonlySet<string> | null;
  query: UseQueryResult<RoleUserDto[], ErrorResponseDto>;
} {
  const query = useQuery({ ...rolesControllerGetInstanceRoleUsersOptions({ path: { roleId } }), enabled });
  const userIds = useMemo(() => (query.data ? new Set(query.data.map((entry) => entry.userId)) : null), [query.data]);
  return { userIds, query };
}

const PASSWORD_MUTATION_KEY = byMutation('userControllerSetUserPassword');

/** The admin actions on an account, all invalidating the same list. */
export function useAdminUserActions(): {
  ban(userId: string): Promise<void>;
  unban(userId: string): Promise<void>;
  promote(userId: string): Promise<void>;
  demote(userId: string): Promise<void>;
  remove(userId: string): Promise<void>;
  /** Also signs the person out everywhere. */
  removeProviderLink(userId: string): Promise<void>;
  setPassword(userId: string, password: string): Promise<void>;
  /** Forget the last password: its plaintext must not outlive the dialog that set it. */
  resetPassword(): void;
  saving: boolean;
} {
  const queryClient = useQueryClient();
  const invalidate = useCallback(() => {
    void queryClient.invalidateQueries({ queryKey: byOperation('userControllerFindAllUsersAdmin') });
    void queryClient.invalidateQueries({ queryKey: byOperation('userControllerGetUserByIdAdmin') });
  }, [queryClient]);
  // A role change may be the acting admin's own: every page's gates read the profile and the held instance roles.
  const invalidateOwnAccess = useCallback(() => {
    void queryClient.invalidateQueries({ queryKey: byOperation('userControllerGetProfile') });
    void queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyInstanceRoles') });
  }, [queryClient]);
  const banMutation = useMutation({ ...userControllerSetBanStatusMutation(), onSuccess: invalidate });
  const roleMutation = useMutation({
    ...userControllerUpdateUserRoleMutation(),
    onSuccess: () => {
      invalidate();
      invalidateOwnAccess();
    },
  });
  const deleteMutation = useMutation({
    ...userControllerDeleteUserMutation(),
    onSuccess: () => {
      invalidate();
      invalidateInstanceRoleQueries(queryClient);
    },
  });
  const linkMutation = useMutation({ ...userControllerRemoveProviderLinkMutation(), onSuccess: invalidate });
  const passwordMutation = useMutation({
    ...userControllerSetUserPasswordMutation(),
    mutationKey: PASSWORD_MUTATION_KEY,
  });
  const { mutateAsync: setBanStatus } = banMutation;
  const { mutateAsync: updateRole } = roleMutation;
  const { mutateAsync: deleteUser } = deleteMutation;
  const { mutateAsync: removeLink } = linkMutation;
  const { mutateAsync: setUserPassword, reset: resetPasswordMutation } = passwordMutation;
  const resetPassword = useCallback(() => {
    resetPasswordMutation();
    // `reset` clears the hook's state; the cache entry, which holds the plaintext `variables`, goes too.
    for (const entry of queryClient.getMutationCache().findAll({ mutationKey: PASSWORD_MUTATION_KEY })) {
      queryClient.getMutationCache().remove(entry);
    }
  }, [queryClient, resetPasswordMutation]);

  const ban = useCallback(
    async (userId: string) => {
      await setBanStatus({ path: { id: userId }, body: { banned: true } });
    },
    [setBanStatus],
  );
  const unban = useCallback(
    async (userId: string) => {
      await setBanStatus({ path: { id: userId }, body: { banned: false } });
    },
    [setBanStatus],
  );
  const promote = useCallback(
    async (userId: string) => {
      await updateRole({ path: { id: userId }, body: { role: 'OWNER' } });
    },
    [updateRole],
  );
  const demote = useCallback(
    async (userId: string) => {
      await updateRole({ path: { id: userId }, body: { role: 'USER' } });
    },
    [updateRole],
  );
  const remove = useCallback(
    async (userId: string) => {
      await deleteUser({ path: { id: userId } });
    },
    [deleteUser],
  );
  const removeProviderLink = useCallback(
    async (userId: string) => {
      await removeLink({ path: { id: userId } });
    },
    [removeLink],
  );
  const setPassword = useCallback(
    async (userId: string, password: string) => {
      await setUserPassword({ path: { id: userId }, body: { password } });
    },
    [setUserPassword],
  );
  return {
    ban,
    unban,
    promote,
    demote,
    remove,
    removeProviderLink,
    setPassword,
    resetPassword,
    saving: banMutation.isPending || roleMutation.isPending || deleteMutation.isPending || linkMutation.isPending || passwordMutation.isPending,
  };
}

/** Assign or take away one instance role for one user, from the users page's dialog. */
export function useAdminUserRoleAssignment(): {
  assign(userId: string, roleId: string): Promise<void>;
  remove(userId: string, roleId: string): Promise<void>;
  saving: boolean;
} {
  const queryClient = useQueryClient();
  const onSuccess = () => invalidateInstanceRoleQueries(queryClient);
  const assignMutation = useMutation({ ...rolesControllerAssignInstanceRoleMutation(), onSuccess });
  const removeMutation = useMutation({ ...rolesControllerRemoveInstanceRoleMutation(), onSuccess });
  const { mutateAsync: assignRole } = assignMutation;
  const { mutateAsync: removeRole } = removeMutation;
  const assign = useCallback(
    async (userId: string, roleId: string) => {
      await assignRole({ path: { roleId }, body: { userId } });
    },
    [assignRole],
  );
  const remove = useCallback(
    async (userId: string, roleId: string) => {
      await removeRole({ path: { roleId, userId } });
    },
    [removeRole],
  );
  return { assign, remove, saving: assignMutation.isPending || removeMutation.isPending };
}

/** The account's name as the table and dialogs say it. */
export function adminUserName(user: Pick<AdminUserEntity, 'displayName' | 'username'>): string {
  return user.displayName?.trim() || user.username;
}

/** `OWNER` / `USER` as the interface says them. */
export function instanceRoleLabel(role: AdminUserEntity['role']): string {
  return role === 'OWNER' ? 'Owner' : 'User';
}

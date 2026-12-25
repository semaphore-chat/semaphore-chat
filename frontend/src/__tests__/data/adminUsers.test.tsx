/**
 * Instance admin > Users data (data/adminUsers.ts): a role change refreshes the acting admin's own access (profile and
 * instance roles), a delete refreshes the role member lists, and the password mutation forgets its plaintext when the
 * dialog closes.
 */
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider, type QueryClient as QueryClientType } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { useAdminUserActions } from '../../data/adminUsers';

vi.mock('../../api-client/@tanstack/react-query.gen', () => {
  const mutation = () => ({ mutationFn: vi.fn().mockResolvedValue({}) });
  const options = () => ({ queryKey: [{ _id: 'mock' }], queryFn: vi.fn().mockResolvedValue({}) });
  return {
    rolesControllerAssignInstanceRoleMutation: mutation,
    rolesControllerGetInstanceRoleUsersOptions: options,
    rolesControllerGetInstanceRolesOptions: options,
    rolesControllerRemoveInstanceRoleMutation: mutation,
    userControllerDeleteUserMutation: mutation,
    userControllerRemoveProviderLinkMutation: mutation,
    userControllerFindAllUsersAdminOptions: options,
    userControllerSetBanStatusMutation: mutation,
    userControllerSetUserPasswordMutation: () => ({
      mutationKey: [{ _id: 'userControllerSetUserPassword' }],
      mutationFn: vi.fn().mockResolvedValue({}),
    }),
    userControllerUpdateUserRoleMutation: mutation,
  };
});

const wrapperFor = (client: QueryClientType) =>
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  };

const setup = () => {
  const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } });
  const invalidate = vi.spyOn(client, 'invalidateQueries').mockResolvedValue(undefined);
  const { result } = renderHook(() => useAdminUserActions(), { wrapper: wrapperFor(client) });
  return { client, invalidate, result };
};

beforeEach(() => {
  vi.clearAllMocks();
});

describe('useAdminUserActions', () => {
  it("refreshes the acting admin's profile and instance roles after a role change", async () => {
    const { invalidate, result } = setup();
    await act(async () => {
      await result.current.promote('u-1');
      await result.current.demote('u-1');
    });
    expect(invalidate).toHaveBeenCalledWith({ queryKey: [{ _id: 'userControllerGetProfile' }] });
    expect(invalidate).toHaveBeenCalledWith({ queryKey: [{ _id: 'rolesControllerGetMyInstanceRoles' }] });
  });

  it('refreshes the role member lists after a delete', async () => {
    const { invalidate, result } = setup();
    await act(async () => {
      await result.current.remove('u-1');
    });
    expect(invalidate).toHaveBeenCalledWith({ queryKey: [{ _id: 'rolesControllerGetInstanceRoleUsers' }] });
  });

  it('refreshes the account list after a provider link is removed', async () => {
    const { invalidate, result } = setup();
    await act(async () => {
      await result.current.removeProviderLink('u-1');
    });
    expect(invalidate).toHaveBeenCalledWith({ queryKey: [{ _id: 'userControllerFindAllUsersAdmin' }] });
  });

  it('forgets the plaintext password on resetPassword', async () => {
    const { client, result } = setup();
    await act(async () => {
      await result.current.setPassword('u-1', 'supersecret');
    });
    const cached = () => client.getMutationCache().getAll().find((entry) => entry.state.variables !== undefined);
    expect(cached()?.state.variables).toEqual({ path: { id: 'u-1' }, body: { password: 'supersecret' } });
    act(() => result.current.resetPassword());
    expect(cached()).toBeUndefined();
  });
});

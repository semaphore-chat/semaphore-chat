import { describe, it, expect, vi, beforeEach } from 'vitest';
import { getUserInfo } from '../../../features/users/userApiHelpers';
import { queryClient } from '../../../queryClient';
import { userControllerGetUserByIdQueryKey } from '../../../api-client/@tanstack/react-query.gen';
import { handleUserProfileUpdated } from '../../../socket-hub/handlers/presenceHandlers';

const api = vi.hoisted(() => ({ getUserById: vi.fn() }));
vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  userControllerGetUserById: api.getUserById,
}));

const user = {
  id: 'user-1',
  username: 'alice',
  displayName: 'Alice Smith',
  avatarUrl: null,
};

describe('getUserInfo', () => {
  beforeEach(() => {
    localStorage.clear();
    queryClient.clear();
    api.getUserById.mockReset();
  });

  it('fetches a missing user once and keeps it in the query cache only', async () => {
    api.getUserById.mockResolvedValue({ data: user });

    await expect(getUserInfo('user-1')).resolves.toEqual(user);
    await expect(getUserInfo('user-1')).resolves.toEqual(user);

    expect(api.getUserById).toHaveBeenCalledTimes(1);
    expect(localStorage.length).toBe(0);
  });

  it('uses the TanStack Query cache', async () => {
    queryClient.setQueryData(userControllerGetUserByIdQueryKey({ path: { id: 'user-1' } }), user);

    await expect(getUserInfo('user-1')).resolves.toEqual(user);
    expect(api.getUserById).not.toHaveBeenCalled();
  });

  it('returns the new avatar after a profile update', async () => {
    api.getUserById.mockResolvedValueOnce({ data: user });
    await getUserInfo('user-1');
    api.getUserById.mockResolvedValueOnce({ data: { ...user, avatarUrl: 'new-avatar' } });

    handleUserProfileUpdated({ userId: 'user-1' } as never, queryClient);

    await expect(getUserInfo('user-1')).resolves.toEqual({ ...user, avatarUrl: 'new-avatar' });
  });

  it('returns null when the API fails', async () => {
    api.getUserById.mockRejectedValue(new Error('Not Found'));

    await expect(getUserInfo('user-1')).resolves.toBeNull();
  });
});

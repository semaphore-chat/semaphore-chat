/**
 * The invite dialog's community list (hooks/useInvitableCommunities.ts): an owner or a holder of every instance
 * permission may invite to every community — the server's `hasFullInstanceAuthority` — without per-community checks.
 */
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import type { CommunityResponseDto } from '../../api-client/types.gen';
import { INSTANCE_ADMIN_ACTIONS } from '../../data/adminRoles';
import { useInvitableCommunities } from '../../hooks/useInvitableCommunities';

const m = vi.hoisted(() => ({
  user: vi.fn(),
  instanceRoles: vi.fn(),
}));

vi.mock('../../hooks/useCurrentUser', () => ({ useCurrentUser: m.user }));
vi.mock('../../features/roles/useUserPermissions', () => ({ useMyInstanceRoles: m.instanceRoles }));
vi.mock('../../api-client/@tanstack/react-query.gen', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../api-client/@tanstack/react-query.gen')>();
  return {
    ...actual,
    rolesControllerGetMyRolesForCommunityOptions: ({ path }: { path: { communityId: string } }) => ({
      queryKey: [{ _id: 'rolesControllerGetMyRolesForCommunity', communityId: path.communityId }],
      queryFn: vi.fn(),
    }),
  };
});

const community = (id: string, name: string): CommunityResponseDto =>
  ({ id, name, description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00.000Z' }) as CommunityResponseDto;

const wrapper = ({ children }: { children: ReactNode }) => (
  <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>
);

beforeEach(() => {
  vi.clearAllMocks();
});

describe('useInvitableCommunities', () => {
  it('offers every community to the instance owner', () => {
    m.user.mockReturnValue({ user: { id: 'me', role: 'OWNER' }, isLoading: false });
    m.instanceRoles.mockReturnValue({ data: { roles: [] }, isLoading: false });
    const { result } = renderHook(
      () => useInvitableCommunities([community('c-1', 'One'), community('c-2', 'Two')], false),
      { wrapper },
    );
    expect(result.current.invitable.map((entry) => entry.id)).toEqual(['c-1', 'c-2']);
  });

  it('offers every community to a holder of every instance permission, as the server allows', () => {
    m.user.mockReturnValue({ user: { id: 'me', role: 'USER' }, isLoading: false });
    m.instanceRoles.mockReturnValue({
      data: { roles: [{ actions: INSTANCE_ADMIN_ACTIONS.map((entry) => entry.action) }] },
      isLoading: false,
    });
    const { result } = renderHook(
      () => useInvitableCommunities([community('c-1', 'One'), community('c-2', 'Two')], false),
      { wrapper },
    );
    expect(result.current.invitable.map((entry) => entry.id)).toEqual(['c-1', 'c-2']);
  });
});

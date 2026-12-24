import { describe, it, expect, beforeEach, vi, type MockInstance } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import {
  handleRoleCreated,
  handleRoleUpdated,
  handleRoleDeleted,
  handleRoleAssigned,
  handleRoleUnassigned,
  handleInstanceRolesUpdated,
} from '../../../socket-hub/handlers/roleHandlers';
import { userControllerGetProfileQueryKey } from '../../../api-client/@tanstack/react-query.gen';

describe('roleHandlers', () => {
  let queryClient: QueryClient;
  let invalidateSpy: MockInstance<QueryClient['invalidateQueries']>;

  beforeEach(() => {
    queryClient = new QueryClient();
    invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries');
  });

  function queryKeysInvalidated(): string[] {
    return invalidateSpy.mock.calls.map(
      (call) => ((call[0] as { queryKey: [{ _id: string }] }).queryKey[0] as { _id: string })._id,
    );
  }

  describe('handleRoleCreated', () => {
    it('invalidates the community roles list', () => {
      handleRoleCreated({} as never, queryClient);

      expect(queryKeysInvalidated()).toContain('rolesControllerGetCommunityRoles');
    });

    it('does NOT invalidate my roles or legacy members (no assignment change)', () => {
      handleRoleCreated({} as never, queryClient);

      const keys = queryKeysInvalidated();
      expect(keys).not.toContain('rolesControllerGetMyRolesForCommunity');
      expect(keys).not.toContain('membershipControllerGetMembers');
      // Community roles + role styles + membership (roles included in the membership response)
      expect(invalidateSpy).toHaveBeenCalledTimes(5);
    });
  });

  describe('handleRoleUpdated', () => {
    it('invalidates community roles and my roles', () => {
      handleRoleUpdated({} as never, queryClient);

      const keys = queryKeysInvalidated();
      expect(keys).toContain('rolesControllerGetCommunityRoles');
      expect(keys).toContain('rolesControllerGetMyRolesForCommunity');
    });

    it('does NOT invalidate legacy members (permissions may change but no role reassignment)', () => {
      handleRoleUpdated({} as never, queryClient);

      const keys = queryKeysInvalidated();
      expect(keys).not.toContain('membershipControllerGetMembers');
      // Invalidates community roles + role styles + my roles + membership + the 5
      // channel-permission queries (effective permissions depend on roles) + voice presence
      expect(invalidateSpy).toHaveBeenCalledTimes(13);
    });
  });

  describe('handleRoleDeleted', () => {
    it('invalidates community roles and my roles', () => {
      handleRoleDeleted({} as never, queryClient);

      const keys = queryKeysInvalidated();
      expect(keys).toContain('rolesControllerGetCommunityRoles');
      expect(keys).toContain('rolesControllerGetMyRolesForCommunity');
      expect(keys).toContain('membershipControllerFindAllForCommunity');
      expect(invalidateSpy).toHaveBeenCalledTimes(13);
    });
  });

  describe('handleRoleAssigned', () => {
    it('invalidates community roles, my roles, AND members', () => {
      handleRoleAssigned({} as never, queryClient);

      const keys = queryKeysInvalidated();
      expect(keys).toContain('rolesControllerGetCommunityRoles');
      expect(keys).toContain('rolesControllerGetMyRolesForCommunity');
      expect(keys).toContain('membershipControllerFindAllForCommunity');
      expect(invalidateSpy).toHaveBeenCalledTimes(15);
    });
  });

  describe('handleRoleUnassigned', () => {
    it('invalidates community roles, my roles, AND members', () => {
      handleRoleUnassigned({} as never, queryClient);

      const keys = queryKeysInvalidated();
      expect(keys).toContain('rolesControllerGetCommunityRoles');
      expect(keys).toContain('rolesControllerGetMyRolesForCommunity');
      expect(keys).toContain('membershipControllerFindAllForCommunity');
      expect(invalidateSpy).toHaveBeenCalledTimes(15);
    });
  });

  describe("an open profile's roles follow role changes", () => {
    it.each([
      ['updated', handleRoleUpdated],
      ['deleted', handleRoleDeleted],
      ['assigned', handleRoleAssigned],
      ['unassigned', handleRoleUnassigned],
    ] as const)('a role %s invalidates one member’s entry (membershipControllerFindOne)', (_, handler) => {
      handler({} as never, queryClient);
      expect(queryKeysInvalidated()).toContain('membershipControllerFindOne');
    });
  });

  describe('channel permissions follow role changes', () => {
    it.each([
      ['handleRoleUpdated', handleRoleUpdated],
      ['handleRoleDeleted', handleRoleDeleted],
      ['handleRoleAssigned', handleRoleAssigned],
      ['handleRoleUnassigned', handleRoleUnassigned],
    ])('%s invalidates channel roles and effective channel permissions', (_name, handler) => {
      handler({} as never, queryClient);

      const keys = queryKeysInvalidated();
      expect(keys).toContain('rolesControllerGetMyRolesForChannel');
      expect(keys).toContain('channelPermissionsControllerGetMyCommunityChannelPermissions');
      expect(keys).toContain('channelPermissionsControllerGetMyChannelPermissions');
    });
  });

  describe('handleInstanceRolesUpdated', () => {
    it("refetches the user's own instance roles, which gate Admin and community creation", () => {
      handleInstanceRolesUpdated(
        { userId: 'u1', roleId: 'r1' },
        queryClient,
      );

      expect(invalidateSpy.mock.calls).toEqual([
        [{ queryKey: [{ _id: 'rolesControllerGetMyInstanceRoles' }] }],
      ]);
    });

    it('leaves the community role lists alone', () => {
      handleInstanceRolesUpdated(
        { userId: 'u1', roleId: 'r1' },
        queryClient,
      );

      expect(queryKeysInvalidated()).not.toContain(
        'rolesControllerGetCommunityRoles',
      );
    });
  });
});

describe('channel list refetch on a role change', () => {
  const refetched = (handle: typeof handleRoleAssigned | typeof handleRoleUnassigned, userId: string, me?: string) => {
    const queryClient = new QueryClient();
    if (me) queryClient.setQueryData(userControllerGetProfileQueryKey(), { id: me });
    const spy = vi.spyOn(queryClient, 'invalidateQueries');
    handle({ userId } as never, queryClient);
    return spy.mock.calls.some((call) => (call[0] as { queryKey: [{ _id: string }] }).queryKey[0]._id === 'channelsControllerFindAllForCommunity');
  };

  it.each([
    ['assigned', handleRoleAssigned],
    ['unassigned', handleRoleUnassigned],
  ])('a role %s: only the person it is about refetches their channels', (_name, handle) => {
    expect(refetched(handle, 'me', 'me')).toBe(true);
    expect(refetched(handle, 'someone', 'me')).toBe(false);
    // Not known yet who this is: refetch rather than miss a channel
    expect(refetched(handle, 'someone')).toBe(true);
  });
});

describe('voice moderation after a role change (#1274)', () => {
  it.each([
    ['updated', handleRoleUpdated],
    ['deleted', handleRoleDeleted],
    ['assigned', handleRoleAssigned],
    ['unassigned', handleRoleUnassigned],
  ] as const)('role %s reads voice presence again for canModerate', (_name, handle) => {
    const queryClient = new QueryClient();
    const spy = vi.spyOn(queryClient, 'invalidateQueries');
    handle({} as never, queryClient);
    expect(spy).toHaveBeenCalledWith({ queryKey: [{ _id: 'voicePresenceControllerGetChannelPresence' }] });
  });
});

/** The socket events that must reach the role styles and online members caches (#1285). */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { handleUserBanned, handleUserKicked } from '../../../socket-hub/handlers/moderationHandlers';
import { handleUserOffline, handleUserOnline, resetCommunityPresenceThrottle } from '../../../socket-hub/handlers/presenceHandlers';
import { handleReconnect } from '../../../socket-hub/handlers/reconnectHandlers';
import { handleRoleAssigned, handleRoleUnassigned } from '../../../socket-hub/handlers/roleHandlers';
import { handleMemberAddedToCommunity } from '../../../socket-hub/handlers/communityHandlers';
import { resetOnlineRefetch } from '../../../socket-hub/handlers/roleStylesCache';
import {
  membershipControllerFindOnlineQueryKey,
  presenceControllerGetCommunityPresenceQueryKey,
  rolesControllerGetRoleStylesQueryKey,
  userControllerGetProfileQueryKey,
} from '../../../api-client/@tanstack/react-query.gen';
import type { CommunityRoleStylesDto, OnlineMembersDto } from '../../../api-client/types.gen';

const stylesKey = rolesControllerGetRoleStylesQueryKey({ path: { communityId: 'c-1' } });
const onlineKey = membershipControllerFindOnlineQueryKey({ path: { communityId: 'c-1' } });

describe('role styles and online caches: socket wiring', () => {
  let queryClient: QueryClient;
  const holders = () => queryClient.getQueryData<CommunityRoleStylesDto>(stylesKey)!.roles[0].userIds;
  const listed = () => queryClient.getQueryData<OnlineMembersDto>(onlineKey)!.members.map((m) => [m.userId, m.idle]);
  const invalidated = (key: readonly unknown[]) => queryClient.getQueryState(key)!.isInvalidated;

  beforeEach(() => {
    vi.useFakeTimers();
    resetOnlineRefetch();
    resetCommunityPresenceThrottle();
    queryClient = new QueryClient();
    queryClient.setQueryData(userControllerGetProfileQueryKey(), { id: 'me' });
    queryClient.setQueryData(stylesKey, { roles: [{ id: 'red', name: 'red', position: 1, colour: '#ff0000', hoist: true, userIds: ['u1', 'u2'] }] });
    queryClient.setQueryData(onlineKey, {
      total: 2,
      truncated: false,
      members: ['u1', 'u2'].map((userId) => ({ userId, idle: false, joinedAt: '', user: { id: userId } })),
    });
  });
  afterEach(() => vi.useRealTimers());

  it.each([
    ['kick', handleUserKicked],
    ['ban', handleUserBanned],
  ])('a %s drops the person from styles and the online list', (_name, handler) => {
    handler({ communityId: 'c-1', userId: 'u1' } as never, queryClient);
    expect(holders()).toEqual(['u2']);
    expect(listed()).toEqual([['u2', false]]);
  });

  it('USER_ONLINE patches idle, USER_OFFLINE drops', () => {
    handleUserOnline({ userId: 'u1', status: 'idle' } as never, queryClient);
    expect(listed()).toEqual([['u1', true], ['u2', false]]);
    handleUserOffline({ userId: 'u2' } as never, queryClient);
    expect(listed()).toEqual([['u1', true]]);
  });

  it('a reconnect refetches the online list after a delay', async () => {
    handleReconnect(queryClient);
    expect(invalidated(onlineKey)).toBe(false);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(invalidated(onlineKey)).toBe(true);
  });

  it('someone in the community ids who comes online refetches the list', async () => {
    queryClient.setQueryData(presenceControllerGetCommunityPresenceQueryKey({ path: { communityId: 'c-1' } }), {
      onlineUserIds: ['u1', 'u2', 'u3'],
      idleUserIds: [],
      onlineCount: 3,
      memberCount: 3,
    });
    handleUserOnline({ userId: 'u3' } as never, queryClient);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(invalidated(onlineKey)).toBe(true);
  });

  it.each([
    ['assigned', () => handleRoleAssigned({ communityId: 'c-1', userId: 'me', roleId: 'x', roleName: 'x' }, queryClient)],
    ['unassigned', () => handleRoleUnassigned({ communityId: 'c-1', userId: 'me', roleId: 'x' }, queryClient)],
    ['added back', () => handleMemberAddedToCommunity({ communityId: 'c-1', userId: 'me' }, queryClient)],
  ])('the reader %s: both are asked again', (_name, fire) => {
    fire();
    expect([invalidated(stylesKey), invalidated(onlineKey)]).toEqual([true, true]);
  });

  it('someone else assigned a role asks for neither', () => {
    handleRoleAssigned({ communityId: 'c-1', userId: 'u1', roleId: 'x', roleName: 'x' }, queryClient);
    expect([invalidated(stylesKey), invalidated(onlineKey)]).toEqual([false, false]);
  });

  it.each([
    ['styles', stylesKey],
    ['online', onlineKey],
  ])('a refused (403) %s cache off screen is forgotten when the reader gets a role, so it is asked on return', async (_name, key) => {
    queryClient.removeQueries({ queryKey: key });
    await queryClient
      .fetchQuery({ queryKey: key, queryFn: () => Promise.reject(new Error('403')), retry: false })
      .catch(() => undefined);
    expect(queryClient.getQueryState(key)!.status).toBe('error');
    handleRoleAssigned({ communityId: 'c-1', userId: 'me', roleId: 'x', roleName: 'x' }, queryClient);
    expect(queryClient.getQueryState(key)!.status).toBe('pending');
  });
});

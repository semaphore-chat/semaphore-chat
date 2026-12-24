import type { QueryClient } from '@tanstack/react-query';
import type { ServerEvents } from '@semaphore-chat/shared';
import type { SocketEventHandler } from './types';
import { invalidateChannelPermissionQueries } from './communityHandlers';
import { invalidateTimedOutStatuses, invalidateViewerQueries } from '../../utils/queryInvalidation';
import { userControllerGetProfileQueryKey } from '../../api-client/@tanstack/react-query.gen';
import { invalidateRoleStyles, refetchOnlineIfUnknown, refreshForReader, setRoleHolder } from './roleStylesCache';
import { byOperation } from '../../utils/operationKey';

/** Which channels `userId` sees may have changed: only their own client refetches the list. */
function invalidateOwnChannels(queryClient: QueryClient, userId: string) {
  const me = queryClient.getQueryData<{ id: string }>(userControllerGetProfileQueryKey());
  // Not known yet who this is: refetch rather than miss a channel
  if (me && me.id !== userId) return;
  queryClient.invalidateQueries({ queryKey: byOperation('channelsControllerFindAllForCommunity') });
}

/**
 * Invalidate membership queries so the member list re-fetches roles.
 * Membership responses now include user roles, so any role change
 * (create/update/delete/assign/unassign) should refresh membership data.
 */
function invalidateMembershipQueries(queryClient: QueryClient) {
  // A role can decide who sees a channel
  invalidateViewerQueries(queryClient);
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerFindAllForCommunity') });
  // One member's entry carries their roles too (the profile's "Roles").
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerFindOne') });
}

/** Voice presence carries each person's `canModerate`, which a role or rank change can flip. */
function invalidateVoiceModeration(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('voicePresenceControllerGetChannelPresence') });
}

export const handleRoleCreated: SocketEventHandler<typeof ServerEvents.ROLE_CREATED> = (
  _payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetCommunityRoles') });
  invalidateMembershipQueries(queryClient);
  invalidateRoleStyles(queryClient);
};

export const handleRoleUpdated: SocketEventHandler<typeof ServerEvents.ROLE_UPDATED> = (
  payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetCommunityRoles') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForCommunity') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForChannel') });
  invalidateChannelPermissionQueries(queryClient);
  invalidateVoiceModeration(queryClient);
  invalidateMembershipQueries(queryClient);
  invalidateRoleStyles(queryClient);
  invalidateTimedOutStatuses(queryClient, payload.communityId);
};

export const handleRoleDeleted: SocketEventHandler<typeof ServerEvents.ROLE_DELETED> = (
  payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetCommunityRoles') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForCommunity') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForChannel') });
  invalidateChannelPermissionQueries(queryClient);
  invalidateVoiceModeration(queryClient);
  invalidateMembershipQueries(queryClient);
  invalidateRoleStyles(queryClient);
  invalidateTimedOutStatuses(queryClient, payload.communityId);
};

export const handleRoleAssigned: SocketEventHandler<typeof ServerEvents.ROLE_ASSIGNED> = (
  payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetCommunityRoles') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForCommunity') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForChannel') });
  invalidateOwnChannels(queryClient, payload.userId);
  invalidateChannelPermissionQueries(queryClient);
  invalidateVoiceModeration(queryClient);
  invalidateMembershipQueries(queryClient);
  setRoleHolder(queryClient, payload, true);
  refetchOnlineIfUnknown(queryClient, payload.communityId, payload.userId);
  refreshForReader(queryClient, payload.communityId, payload.userId);
  invalidateTimedOutStatuses(queryClient, payload.communityId);
};

export const handleRoleUnassigned: SocketEventHandler<typeof ServerEvents.ROLE_UNASSIGNED> = (
  payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetCommunityRoles') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForCommunity') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForChannel') });
  invalidateOwnChannels(queryClient, payload.userId);
  invalidateChannelPermissionQueries(queryClient);
  invalidateVoiceModeration(queryClient);
  invalidateMembershipQueries(queryClient);
  setRoleHolder(queryClient, payload, false);
  refreshForReader(queryClient, payload.communityId, payload.userId);
  invalidateTimedOutStatuses(queryClient, payload.communityId);
};

/**
 * One of the user's own instance roles was assigned, removed or edited. The
 * instance-role query feeds `useUserPermissions("INSTANCE", ...)`, which is
 * both "may I create a community" and the Admin entry: refetching it re-gates
 * both without a reload.
 */
export const handleInstanceRolesUpdated: SocketEventHandler<
  typeof ServerEvents.INSTANCE_ROLES_UPDATED
> = (_payload, queryClient: QueryClient) => {
  queryClient.invalidateQueries({
    queryKey: byOperation('rolesControllerGetMyInstanceRoles'),
  });
};

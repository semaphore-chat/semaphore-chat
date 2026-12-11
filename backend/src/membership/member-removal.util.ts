import { Prisma } from '@prisma/client';

/**
 * Everything a community membership owns, removed in the caller's transaction.
 *
 * Shared by leaving, DELETE_MEMBER and moderation (kick, ban) so the three
 * paths can't drift: private-channel memberships, thread subscriptions,
 * alias-group entries, read receipts and notification overrides scoped to the
 * community's channels, role assignments, then the membership itself.
 *
 * The caller invalidates the user's cached permissions afterwards (raw
 * `tx.userRoles.deleteMany` bypasses CommunityRolesService, which doesn't
 * self-bump here) and emits the removal events.
 */
export async function removeCommunityMemberData(
  tx: Prisma.TransactionClient,
  userId: string,
  communityId: string,
): Promise<void> {
  // Remove user from all channels in the community
  await tx.channelMembership.deleteMany({
    where: {
      userId,
      channel: {
        communityId,
      },
    },
  });

  // Thread subscriptions must not outlive access
  await tx.threadSubscriber.deleteMany({
    where: { userId, parentMessage: { channel: { communityId } } },
  });

  // Alias groups list the community's members
  await tx.aliasGroupMember.deleteMany({
    where: { userId, aliasGroup: { communityId } },
  });

  // Read state and notification settings are per channel, so they would
  // otherwise survive the membership and apply to a later rejoin
  await tx.readReceipt.deleteMany({
    where: { userId, channel: { communityId } },
  });
  await tx.channelNotificationOverride.deleteMany({
    where: { userId, channel: { communityId } },
  });

  // Remove user roles in the community
  await tx.userRoles.deleteMany({
    where: {
      userId,
      communityId,
    },
  });

  // Remove the membership
  await tx.membership.delete({
    where: {
      userId_communityId: {
        userId,
        communityId,
      },
    },
  });
}

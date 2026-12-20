import { Prisma } from '@prisma/client';
import { lockMembershipForRemoval } from '@/channels/channel-lock.util';

/**
 * Everything a community membership owns, removed in the caller's transaction.
 *
 * Shared by leaving, DELETE_MEMBER and moderation (kick, ban) so the three
 * paths can't drift: private-channel memberships, thread subscriptions,
 * alias-group entries, notification overrides and notifications scoped to the
 * community's channels (read receipts are kept), role assignments, then the membership itself.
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
  // Locked first so a concurrent insert of a member-list row, which checks
  // the membership under a shared lock, either commits before this runs
  // (and is deleted below) or waits and finds the membership gone
  await lockMembershipForRemoval(tx, userId, communityId);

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

  // Notification settings are per channel, so they would otherwise survive
  // the membership and apply to a later rejoin. Read receipts are kept on
  // purpose: a rejoin must not make the whole history unread, and "Seen by"
  // keeps listing former members.
  await tx.channelNotificationOverride.deleteMany({
    where: { userId, channel: { communityId } },
  });
  await tx.notification.deleteMany({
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
